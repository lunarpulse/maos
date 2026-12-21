//! Story 29.1 — the standalone collector's ordinary Ollama driver admits a
//! receipt only when the wire carries `x-request-id` exactly once.
//!
//! The driver comes from the production dispatch match (`drivers::build`,
//! compiled from `src/spirit_eval/collect/drivers.rs`), over an in-process
//! listener bound to `127.0.0.1:0` below endpoint validation. No Ollama, no
//! provider, no credential, no DNS: the one fixture server is local and joined.

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{
    InferenceOptions, InferenceRequest, InferenceResponse, ProviderAttribution, StopReason,
    TokenUsage,
};
use maos_domain::outbound_declaration::Declarations;
use maos_domain::ports::SecretStore;
use maos_providers::{Provider, ProviderError, RecordedCompletion};

// The collaborator the factory reaches through `super::` (mirrors the binary's `main.rs`; the
// model admission wrapper is the same shared function).
fn admitted_driver(
    provider: &str,
    default_model: Option<&str>,
    driver: impl Provider + 'static,
) -> Arc<dyn Provider> {
    let admitted = maos_bin::admission::admitted_models(provider, default_model);
    Arc::new(maos_providers::AdmittedModels::new(driver, admitted))
}

#[path = "../../src/spirit_eval/collect/drivers.rs"]
mod drivers;

const PIN: &str = "llama3.1:8b";

// ───────────────────────────── local fixture ─────────────────────────────

struct Seen {
    method: String,
    path: String,
    body: Vec<u8>,
}

/// One-connection-at-a-time HTTP/1.1 listener. `script(n, model)` returns the
/// raw receipt-bearing header lines (bytes, verbatim) for the n-th exchange.
struct Listener {
    addr: SocketAddr,
    seen: Arc<Mutex<Vec<Seen>>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Listener {
    fn start(script: impl Fn(usize) -> Vec<u8> + Send + 'static) -> Self {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = socket.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (log, halt) = (Arc::clone(&seen), Arc::clone(&stop));
        let thread = std::thread::spawn(move || {
            for stream in socket.incoming() {
                if halt.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(mut stream) = stream else { continue };
                let Some(request) = read_request(&mut stream) else {
                    continue;
                };
                let model = serde_json::from_slice::<serde_json::Value>(&request.body)
                    .ok()
                    .and_then(|v| v["model"].as_str().map(str::to_owned))
                    .unwrap_or_default();
                let n = {
                    let mut log = log.lock().unwrap();
                    log.push(request);
                    log.len() - 1
                };
                let body = serde_json::json!({
                    "model": model,
                    "message": {"role": "assistant", "content": "{\"dispatch_ambiguity\":0.75}"},
                    "done_reason": "stop",
                    "prompt_eval_count": 9,
                    "eval_count": 3,
                })
                .to_string();
                let mut reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                    body.len()
                )
                .into_bytes();
                reply.extend(script(n));
                reply.extend(b"\r\n");
                reply.extend(body.as_bytes());
                let _ = stream.write_all(&reply);
            }
        });
        Self {
            addr,
            seen,
            stop,
            thread: Some(thread),
        }
    }

    fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn exchanges(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_secs(1));
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

/// Bounded read of one request: headers up to 16 KiB, body up to 64 KiB.
fn read_request(stream: &mut TcpStream) -> Option<Seen> {
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut raw = Vec::new();
    let mut chunk = [0u8; 1024];
    let end = loop {
        if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        if raw.len() > 16 * 1024 {
            return None;
        }
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        raw.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&raw[..end]).into_owned();
    let mut lines = head.lines();
    let mut start = lines.next()?.split(' ');
    let (method, path) = (start.next()?.to_owned(), start.next()?.to_owned());
    let length = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse::<usize>().ok())
        .unwrap_or(0)
        .min(64 * 1024);
    while raw.len() < end + length {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        raw.extend_from_slice(&chunk[..n]);
    }
    Some(Seen {
        method,
        path,
        body: raw[end..end + length].to_vec(),
    })
}

fn field(name: &str, value: &str) -> Vec<u8> {
    format!("{name}: {value}\r\n").into_bytes()
}

// ───────────────────────────── production route ─────────────────────────────

/// The ordinary Ollama driver, from the production dispatch match.
fn ollama_driver(url: &str) -> Arc<dyn Provider> {
    let secrets: Arc<dyn SecretStore> = Arc::new(maos_secrets::EnvSecretStore::new(Vec::new()));
    // The collector declares the fixture's loopback endpoint exactly as an operator would (D-35.2-12).
    let declarations =
        Declarations::parse(&format!("provider={url}")).expect("a literal loopback http endpoint");
    drivers::build(
        BTreeSet::from(["ollama"]),
        false,
        &secrets,
        Some(url),
        &declarations,
    )
    .unwrap()
    .remove("ollama")
    .unwrap()
}

fn request(model: &str) -> InferenceRequest {
    InferenceRequest::new(
        1,
        CapabilityToken::new(TokenId::ZERO, 0, 0, [0u8; 64]),
        "synthetic prompt".into(),
        InferenceOptions {
            max_tokens: 64,
            temperature: None,
            model_id: Some(model.into()),
        },
        Some("ollama".into()),
        Vec::new(),
    )
}

fn record_once(driver: &Arc<dyn Provider>) -> Result<RecordedCompletion, ProviderError> {
    driver.complete_recorded(&request(PIN))
}

const ALPHA: &str = "tok-alpha-77";
const BETA: &str = "tok-beta-88";

#[test]
fn ollama_endpoint_validation_refuses_everything_but_the_literal_default() {
    assert_eq!(
        drivers::ollama_endpoint(Some("http://127.0.0.1:11434")).unwrap(),
        "http://127.0.0.1:11434"
    );
    for configured in [
        None,
        Some(""),
        Some("skip"),
        Some("http://localhost:11434"),
        Some("http://127.0.0.1:11435"),
        Some("http://127.0.0.1:11434/"),
        Some("https://127.0.0.1:11434"),
        Some("http://127.0.0.1:11434@example.invalid"),
    ] {
        assert!(
            drivers::ollama_endpoint(configured).is_err(),
            "{configured:?} must be refused"
        );
    }
}

#[test]
fn collector_ollama_default_is_the_reviewed_profile_model_on_the_wire() {
    assert_eq!(
        maos_bin::model_profiles::default_model("ollama").unwrap(),
        PIN
    );
    let listener = Listener::start(|_| field("x-request-id", ALPHA));
    let driver = ollama_driver(&listener.url());
    let mut unpinned = request(PIN);
    unpinned.options.model_id = None;
    driver.complete_recorded(&unpinned).unwrap();
    let seen = listener.seen.lock().unwrap();
    let body: serde_json::Value = serde_json::from_slice(&seen[0].body).unwrap();
    assert_eq!(body["model"], PIN);
}

#[test]
fn ollama_receipt_single() {
    let listener = Listener::start(|n| field("X-Request-Id", &format!("{ALPHA}-{n}")));
    let driver = ollama_driver(&listener.url());

    let first = record_once(&driver).unwrap();
    let second = record_once(&driver).unwrap();
    // The private retained id is exactly each exchange's wire value.
    assert_eq!(first.receipt_id, format!("{ALPHA}-0"));
    assert_eq!(second.receipt_id, format!("{ALPHA}-1"));
    assert_eq!(first.response.provider_attribution.provider_id, "ollama");
    assert_eq!(
        first.response.provider_attribution.model_id.as_deref(),
        Some(PIN)
    );

    let seen = listener.seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    for exchange in seen.iter() {
        assert_eq!(
            (exchange.method.as_str(), exchange.path.as_str()),
            ("POST", "/api/chat")
        );
        let body: serde_json::Value = serde_json::from_slice(&exchange.body).unwrap();
        assert_eq!(body["model"], PIN);
        assert_eq!(body["stream"], false);
    }
}

#[test]
fn ollama_receipt_refusals() {
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("absent", Vec::new()),
        ("empty", field("x-request-id", "")),
        ("ows only", field("x-request-id", "   ")),
        (
            "control octet",
            b"x-request-id: tok-alpha\x01-77\r\n".to_vec(),
        ),
        (
            "non-utf8 octet",
            b"x-request-id: tok-alpha\xff-77\r\n".to_vec(),
        ),
        (
            "repeated equal",
            [field("x-request-id", ALPHA), field("x-request-id", ALPHA)].concat(),
        ),
        (
            "repeated unequal",
            [field("x-request-id", ALPHA), field("x-request-id", BETA)].concat(),
        ),
        (
            "mixed-case equal",
            [field("X-Request-Id", ALPHA), field("X-REQUEST-ID", ALPHA)].concat(),
        ),
        (
            "unreadable plus readable",
            [
                b"x-request-id: \xff\xfe\r\n".to_vec(),
                field("x-request-id", BETA),
            ]
            .concat(),
        ),
        (
            "single comma list",
            field("x-request-id", &format!("{ALPHA}, {BETA}")),
        ),
    ];
    for (name, wire) in cases {
        let listener = Listener::start(move |_| wire.clone());
        let driver = ollama_driver(&listener.url());
        let error = record_once(&driver)
            .err()
            .unwrap_or_else(|| panic!("{name}: admitted"));
        // The exchange happened (not a connect or admission failure) ...
        assert_eq!(listener.exchanges(), 1, "{name}: dispatched exactly once");
        // ... and nothing of the raw header reaches the error.
        let text = format!("{error} {error:?}");
        for leaked in [ALPHA, BETA, "tok-alpha"] {
            assert!(!text.contains(leaked), "{name}: header text echoed: {text}");
        }
    }

    // Success, then a reply with no receipt, on the same driver: the earlier
    // id is not supplied again.
    let listener = Listener::start(|n| {
        if n == 0 {
            field("x-request-id", ALPHA)
        } else {
            Vec::new()
        }
    });
    let driver = ollama_driver(&listener.url());
    assert_eq!(record_once(&driver).unwrap().receipt_id, ALPHA);
    assert!(matches!(record_once(&driver), Err(ProviderError::Serde(_))));
    assert_eq!(listener.exchanges(), 2);
}

#[test]
fn ollama_receipt_cardinality() {
    let one = Listener::start(|_| field("X-Request-Id", ALPHA));
    let two =
        Listener::start(|_| [field("X-Request-Id", ALPHA), field("x-request-id", ALPHA)].concat());
    let accepted = record_once(&ollama_driver(&one.url())).unwrap();
    assert_eq!(accepted.receipt_id, ALPHA);
    // Same body, same value, a second physical field: refused, never the first.
    assert!(record_once(&ollama_driver(&two.url())).is_err());
    assert_eq!((one.exchanges(), two.exchanges()), (1, 1));
}

// ───────────────────── the same route, through a collection ─────────────────────

/// A synthetic non-Ollama vendor.
struct Halt(&'static str, &'static str);

fn halted(id: &str, model: &str, endpoint: String, receipt: String) -> RecordedCompletion {
    RecordedCompletion {
        receipt_id: receipt,
        response: InferenceResponse {
            text: r#"{"dispatch_ambiguity":0.75}"#.into(),
            stop_reason: StopReason::StopSequence,
            usage: TokenUsage {
                input_tokens: 9,
                output_tokens: 3,
            },
            provider_attribution: ProviderAttribution {
                provider_id: id.into(),
                endpoint_url: endpoint,
                model_id: Some(model.into()),
            },
        },
    }
}

impl Provider for Halt {
    fn complete(&self, _: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
        unreachable!("collection records through complete_recorded")
    }

    fn check_recording(&self, _: &InferenceRequest) -> Result<(), ProviderError> {
        Ok(())
    }

    fn complete_recorded(
        &self,
        req: &InferenceRequest,
    ) -> Result<RecordedCompletion, ProviderError> {
        // A unique receipt per request, from the prompt-independent counter.
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        assert_eq!(req.provider_id.as_deref(), Some(self.0));
        Ok(halted(
            self.0,
            self.1,
            format!("https://{}.invalid", self.0),
            format!("synthetic-{n}"),
        ))
    }
}

/// The Orchestrator matrix has no Ollama cell, so the real Ollama driver
/// stands in for the `anthropic` pin: the request is retargeted to the Ollama
/// pin before the driver, and only the success attribution is relabelled.
struct StandIn(Arc<dyn Provider>);

impl StandIn {
    fn retarget(req: &InferenceRequest) -> InferenceRequest {
        let mut req = req.clone();
        req.options.model_id = Some(PIN.into());
        req
    }
}

impl Provider for StandIn {
    fn complete(&self, _: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
        unreachable!("collection records through complete_recorded")
    }

    fn check_recording(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        self.0.check_recording(&Self::retarget(req))
    }

    fn complete_recorded(
        &self,
        req: &InferenceRequest,
    ) -> Result<RecordedCompletion, ProviderError> {
        let mut rec = self.0.complete_recorded(&Self::retarget(req))?;
        let a = &mut rec.response.provider_attribution;
        a.provider_id = "anthropic".into();
        a.model_id = Some("claude-haiku-5-5".into());
        Ok(rec)
    }
}

struct Run {
    dir: tempfile::TempDir,
    digest: String,
}

/// A synthetic Orchestrator admission and its one-shot grant, in a private
/// directory outside the worktree.
fn admit() -> Run {
    use serde_json::{json, Value};
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    const PACKET: &str =
        include_str!("../../../../tests/fixtures/spirit-eval-28-4/orchestrator-v3.json");
    // The frozen pin is the digest of these exact staged bytes: derived, not copied.
    let packet_sha256 = format!("{:x}", Sha256::digest(PACKET.as_bytes()));
    let corpus: Value = serde_json::from_str(PACKET).unwrap();
    let cells: Vec<_> = corpus["records"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|row| {
            [("anthropic", "claude-haiku-5-5"), ("openai", "gpt-4o-mini-2024-07-18")].map(|(p, m)| {
                json!({"row_id": row["id"], "family": row["family"], "provider_id": p, "model_id": m})
            })
        })
        .collect();
    let decision = json!({
        "schema": "maos.spirit-collection-admission.v1",
        "class": "orchestrator",
        "run_id": "offline-cli-test",
        "corpus_version": "spirit-eval-28-4-orchestrator-holdout-v3",
        "corpus_sha256": packet_sha256,
        "label_version": "oracle-witness-v1",
        "prompt_version": "orchestrator-ambiguity/v3",
        "template_sha256": "d672b3f1aa1b9eff61a035786acb26a333d1214b35a93ed31633ae82c959706c",
        "reviewer": "synthetic control",
        "label_evidence": "synthetic test only",
        "exposure_evidence": "synthetic test only",
        "predecessors": [],
        "cells": cells
    });
    let bytes = serde_json::to_vec(&decision).unwrap();
    let digest = format!("{:x}", Sha256::digest(&bytes));
    std::fs::write(dir.path().join("review.json"), &bytes).unwrap();
    let grant = dir.path().join(format!("authorize-{digest}.json"));
    std::fs::write(
        &grant,
        serde_json::to_vec(&json!({
            "schema": "maos.spirit-collection-authorization.v1",
            "run_id": "offline-cli-test",
            "admission_sha256": digest,
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::set_permissions(&grant, std::fs::Permissions::from_mode(0o600)).unwrap();
    Run { dir, digest }
}

impl Run {
    fn record(
        &self,
        url: &str,
    ) -> Result<
        maos_bench::spirit_replay::CollectionReceipt,
        maos_bench::spirit_replay::CollectionError,
    > {
        let collection = maos_bench::spirit_replay::admit_collection(
            "orchestrator",
            &self.dir.path().join("review.json"),
            &self.digest,
        )
        .unwrap();
        collection.record(
            |ids| {
                assert_eq!(ids, BTreeSet::from(["anthropic", "openai"]));
                Ok(std::collections::BTreeMap::from([
                    // The production Ollama arm, standing in for one pin.
                    (
                        "anthropic".to_owned(),
                        Arc::new(StandIn(ollama_driver(url))) as Arc<dyn Provider>,
                    ),
                    (
                        "openai".to_owned(),
                        Arc::new(Halt("openai", "gpt-4o-mini-2024-07-18")) as Arc<dyn Provider>,
                    ),
                ]))
            },
            self.dir.path(),
            "new.archive",
        )
    }
}

#[test]
fn ollama_receipt_collection_retains_wire_ids_and_refuses_ambiguity() {
    use maos_bench::spirit_replay::{AuthorizationError, CollectionError};

    // Success: the private archive retains each exchange's wire id; the public
    // summary does not carry any of them.
    let run = admit();
    let listener = Listener::start(|n| field("X-Request-Id", &format!("wire-{n}-end")));
    let receipt = run.record(&listener.url()).unwrap();
    let archive = std::fs::read_to_string(run.dir.path().join("new.archive")).unwrap();
    let exchanges = listener.exchanges();
    assert!(exchanges > 1);
    for n in 0..exchanges {
        assert!(
            archive.contains(&format!("wire-{n}-end")),
            "retained id {n}"
        );
    }
    assert!(!serde_json::to_string(&receipt).unwrap().contains("wire-"));
    drop(listener);

    // Ambiguity at the fourth exchange: refusal after dispatch, nothing
    // published, the grant spent and not reusable.
    let run = admit();
    let listener = Listener::start(|n| {
        let one = field("x-request-id", &format!("wire-{n}-end"));
        if n == 3 {
            [one.clone(), one].concat()
        } else {
            one
        }
    });
    let error = run.record(&listener.url()).unwrap_err();
    let CollectionError::Refused(message) = &error else {
        panic!("expected a refusal after dispatch, got {error:?}");
    };
    assert!(message.contains("provider call failed"), "{message}");
    assert!(!message.contains("wire-"), "{message}");
    assert_eq!(listener.exchanges(), 4);
    assert!(!run.dir.path().join("new.archive").exists());
    assert!(run
        .dir
        .path()
        .join(format!("authorize-{}.consumed", run.digest))
        .exists());
    let again = run.record(&listener.url()).unwrap_err();
    assert!(matches!(
        again,
        CollectionError::Unauthorized(AuthorizationError::AlreadyConsumed)
    ));
    assert_eq!(
        listener.exchanges(),
        4,
        "no exchange after the grant was spent"
    );
}

/// In-memory HTTPS transport: the production factory and driver still build
/// the request, but no external connection or credential is used.
#[derive(Default)]
struct OpenAiWire(Mutex<Vec<serde_json::Value>>);

impl maos_domain::ports::IoSubsystemPort for OpenAiWire {
    fn http_get(&self, _: &str) -> Result<Vec<u8>, maos_domain::ports::io_subsystem::IoError> {
        panic!("unexpected GET")
    }

    fn http_post(
        &self,
        _: &str,
        _: &[u8],
        _: &[(&str, &str)],
    ) -> Result<Vec<u8>, maos_domain::ports::io_subsystem::IoError> {
        panic!("expected an exchange")
    }

    fn http_post_exchange(
        &self,
        url: &str,
        body: &[u8],
        _: &[(&str, &str)],
        _: &str,
    ) -> Result<
        maos_domain::ports::io_subsystem::HttpExchange,
        maos_domain::ports::io_subsystem::IoError,
    > {
        let request: serde_json::Value = serde_json::from_slice(body).unwrap();
        let model = request["model"].as_str().unwrap().to_owned();
        // The reviewed default goes through Responses; the dated holdout pin keeps Chat.
        let reply = match url {
            "https://api.openai.com/v1/responses" => serde_json::json!({
                "id": "resp_run_01",
                "model": model,
                "status": "completed",
                "output": [{"type": "message", "role": "assistant",
                            "content": [{"type": "output_text", "text": "ok"}]}],
                "usage": {"input_tokens": 1, "output_tokens": 2}
            }),
            "https://api.openai.com/v1/chat/completions" => serde_json::json!({
                "id": "chatcmpl-run_01",
                "model": model,
                "choices": [{"message": {"content": "ok"}, "finish_reason": "stop"}],
                "usage": {"prompt_tokens": 1, "completion_tokens": 2}
            }),
            other => panic!("unexpected endpoint {other}"),
        };
        self.0.lock().unwrap().push(request);
        Ok(maos_domain::ports::io_subsystem::HttpExchange {
            status: 200,
            body: serde_json::to_vec(&reply).unwrap(),
            header: None,
        })
    }
}

struct OpenAiSecret;
impl SecretStore for OpenAiSecret {
    fn get(
        &self,
        key: maos_domain::ports::SecretKey,
    ) -> Result<Option<String>, maos_domain::ports::SecretStoreError> {
        assert_eq!(key, maos_domain::ports::SecretKey::OpenAiApiKey);
        Ok(Some("fixture-key".into()))
    }
    fn put(
        &self,
        _: maos_domain::ports::SecretKey,
        _: &str,
    ) -> Result<(), maos_domain::ports::SecretStoreError> {
        panic!("unexpected put")
    }
    fn delete(
        &self,
        _: maos_domain::ports::SecretKey,
    ) -> Result<maos_domain::ports::SecretDeleteStatus, maos_domain::ports::SecretStoreError> {
        panic!("unexpected delete")
    }
    fn is_healthy(&self) -> bool {
        true
    }
}

#[test]
fn openai_collector_uses_dated_orchestrator_override_only_for_that_class() {
    let wire = Arc::new(OpenAiWire::default());
    let secrets: Arc<dyn SecretStore> = Arc::new(OpenAiSecret);
    let default = maos_bin::model_profiles::default_model("openai").unwrap();
    assert_eq!(default, "gpt-6-luna");
    for (orchestrator, expected) in [(true, "gpt-4o-mini-2024-07-18"), (false, default)] {
        let hosted = maos_domain::outbound::fixture::policed(wire.clone());
        let driver = drivers::build_with_io(
            BTreeSet::from(["openai"]),
            orchestrator,
            &secrets,
            None,
            &Declarations::default(),
            hosted,
        )
        .unwrap()
                .remove("openai")
                .unwrap();
        let mut unpinned = request(PIN);
        unpinned.provider_id = Some("openai".into());
        unpinned.options.model_id = None;
        let reply = driver.complete_recorded(&unpinned).unwrap();
        assert_eq!(
            reply.response.provider_attribution.model_id.as_deref(),
            Some(expected)
        );
    }
    let seen = wire.0.lock().unwrap();
    assert_eq!(
        seen.iter()
            .map(|body| body["model"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["gpt-4o-mini-2024-07-18", "gpt-6-luna"]
    );
}
