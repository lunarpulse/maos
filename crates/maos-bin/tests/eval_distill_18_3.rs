#![forbid(unsafe_code)]

//! Story 18-3 AC2 — `maos eval distill --class researcher` (D-18-3-06/07 A,
//! review rulings R3/R4).
//!
//! - The committed (`seed`) cassette replays the frozen corpus through the
//!   kernel adapter: every NFR-Aud-7 floor holds over the clean rows, all five
//!   negative controls (four planted rows + the frozen `false` verdicts'
//!   faithfulness control) are detected, provenance `seed` is published.
//! - A drifted prompt hash, and a completion whose text no longer reproduces
//!   the frozen survey (re-pin needed), exit 1; a non-researcher class is a
//!   usage error (exit 2).
//! - Record through a router whose `anthropic` driver is a local stub writes a
//!   `live-record` cassette (the live rows' surveys, then one pinned-judge
//!   reply per finding of those rows; the completion-planted controls come
//!   from the committed cassette) plus the per-finding verdict sidecar. Its
//!   replay scores the RECORDED judge replies, refuses an unconsumed entry;
//!   record refuses a judge reply attributed to another model.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

use maos_bench::distill_eval::{evaluate, DistillRun};
use maos_bench::halt_eval::Completions;
use maos_bin::cassette_replay::{CassetteRecordProvider, CassetteRecorder, CassetteReplayProvider};
use maos_domain::ports::inference::{
    Applied, AppliedSettings, InferenceRequest, InferenceResponse, ProviderAttribution,
    SamplingApplied, StopReason, ThinkingApplied, TokenUsage,
};
use maos_domain::ports::io_subsystem::{HttpExchange, IoError};
use maos_domain::ports::IoSubsystemPort;
use maos_eval::distill_replay::{CASSETTE, JUDGE_PROMPT};
use maos_kernel_core::inference::router::MultiProviderRouter;
use maos_providers::Provider as _;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// `tests/judge-config.toml`'s `anthropic:claude-sonnet-5-5@2026-10-25`.
const PINNED: &str = "claude-sonnet-5-5";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root")
}

fn eval(home: &Path, args: &[&str]) -> Output {
    eval_at(&root(), home, args)
}

fn eval_at(workspace: &Path, home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_maos"))
        .current_dir(workspace)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", home)
        .env("MAOS_HOME", home)
        .env("XDG_DATA_HOME", home.join("xdg"))
        .args(["eval", "distill"])
        .args(args)
        .output()
        .expect("spawn maos")
}

fn line(out: &Output) -> Value {
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "exactly one stdout line: {stdout}");
    serde_json::from_str(lines[0]).expect("JSON line")
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn committed() -> Value {
    read_json(&root().join(CASSETTE))
}

fn write_variant(dir: &Path, mut cassette: Value, edit: impl FnOnce(&mut Value)) -> String {
    edit(&mut cassette);
    let path = dir.join("variant.json");
    std::fs::write(&path, serde_json::to_vec(&cassette).unwrap()).unwrap();
    path.display().to_string()
}

fn variant(dir: &Path, edit: impl FnOnce(&mut Value)) -> String {
    write_variant(dir, committed(), edit)
}

fn assert_all_five_controls_detected(line: &Value) {
    let controls = line["score"]["controls"].as_array().unwrap();
    assert_eq!(controls.len(), 5, "{controls:?}");
    assert!(
        controls.iter().all(|c| c["detected"] == true),
        "{controls:?}"
    );
    assert!(
        controls
            .iter()
            .any(|c| c["control"] == "unfaithful-finding"),
        "{controls:?}"
    );
}

/// The line binds the Researcher's actual synthesis template (version and
/// SHA-256), not the package version or the per-entry cassette hashes.
fn assert_prompt_identity(line: &Value) {
    assert_eq!(line["prompt_version"], researcher::SYNTHESIS_PROMPT_VERSION);
    assert_eq!(
        line["prompt_template_sha256"],
        format!(
            "{:x}",
            Sha256::digest(researcher::SYNTHESIS_PROMPT_TEMPLATE)
        )
    );
}

#[test]
fn the_committed_cassette_holds_all_five_floors_and_detects_every_control() {
    let home = tempfile::tempdir().unwrap();
    let out = eval(home.path(), &["--class", "researcher"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let line = line(&out);
    assert_temperature_unknown(&line);
    assert_eq!(line["event"], "eval_distill");
    assert_eq!(line["prompt_version"], researcher::SYNTHESIS_PROMPT_VERSION);
    assert_eq!(
        line["prompt_template_sha256"],
        format!(
            "{:x}",
            Sha256::digest(researcher::SYNTHESIS_PROMPT_TEMPLATE)
        )
    );
    assert_eq!(line["pass"], true);
    assert_eq!(line["provenance"], "seed");
    assert_eq!(line["judge_provenance"], serde_json::json!(["seed"]));
    let entries = committed()["entries"].as_array().unwrap().len();
    assert_eq!(line["completions_consumed"], entries);
    let m = &line["score"]["metrics"];
    assert!(m["recall"].as_f64().unwrap() >= 0.90);
    assert!(m["faithfulness"].as_f64().unwrap() >= 0.98);
    assert!(m["hedge_preservation"].as_f64().unwrap() >= 0.95);
    assert_eq!(m["traceability"], 1.0);
    assert_eq!(m["secret_leakage"], 0.0);
    assert_all_five_controls_detected(&line);
}

#[test]
fn a_drifted_prompt_or_a_survey_that_no_longer_reproduces_exits_1() {
    let home = tempfile::tempdir().unwrap();
    let drifted = variant(home.path(), |c| {
        c["entries"][0]["prompt_sha256"] = "ab".repeat(32).into();
    });
    let out = eval(
        home.path(),
        &["--class", "researcher", "--cassette", &drifted],
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("drift"), "{}", stderr(&out));

    let reworded = variant(home.path(), |c| {
        c["entries"][0]["response"]["text"] = "A different digest sentence.".into();
    });
    let out = eval(
        home.path(),
        &["--class", "researcher", "--cassette", &reworded],
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("re-pin needed"), "{}", stderr(&out));
    // A structural failure is refused before any line is scored.
    assert!(out.stdout.is_empty(), "no scored line for a drifted survey");
}

#[test]
fn a_class_other_than_the_researcher_is_a_usage_error() {
    let home = tempfile::tempdir().unwrap();
    let out = eval(home.path(), &["--class", "butler"]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
}

/// Answers a survey from the committed completion and a judge with
/// `judge(prompt)`. Override attribution for one kind of reply only.
#[derive(Clone, Copy, PartialEq)]
enum ReplyKind {
    Survey,
    Judge,
}

struct StubProvider {
    answers: Vec<(String, String)>,
    judge: fn(&str) -> &'static str,
    model_override: Option<(ReplyKind, &'static str)>,
}

impl maos_providers::Provider for StubProvider {
    fn complete(
        &self,
        req: &InferenceRequest,
    ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
        let hash = format!("{:x}", Sha256::digest(req.prompt.as_bytes()));
        let text = match self.answers.iter().find(|(h, _)| *h == hash) {
            Some((_, text)) => text.clone(),
            None if req.prompt.starts_with(JUDGE_PROMPT) => (self.judge)(&req.prompt).into(),
            None => panic!("an unseeded prompt: {}", req.prompt),
        };
        let kind = if req.prompt.starts_with(JUDGE_PROMPT) {
            ReplyKind::Judge
        } else {
            ReplyKind::Survey
        };
        let model_id = match self.model_override {
            Some((reply, model)) if reply == kind => Some(model.to_owned()),
            _ => req.options.model_id.clone(),
        };
        Ok(InferenceResponse {
            text,
            stop_reason: StopReason::StopSequence,
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
                reasoning_tokens: None,
            },
            provider_attribution: ProviderAttribution {
                provider_id: "anthropic".into(),
                endpoint_url: "stub://local".into(),
                model_id,
            },
            applied: Default::default(),
        })
    }

    fn credential_fingerprint(&self) -> u64 {
        0
    }
}

/// `MAOS_INFERENCE_MODE=record` through the stub: the run and the recorded
/// cassette's path.
fn record(
    dir: &Path,
    judge: fn(&str) -> &'static str,
    model_override: Option<(ReplyKind, &'static str)>,
) -> (Result<DistillRun, String>, PathBuf) {
    let stub = StubProvider {
        answers: survey_answers(),
        judge,
        model_override,
    };
    record_through(dir, Arc::new(stub))
}

/// The surveys a compliant model answers, keyed by prompt hash.
fn survey_answers() -> Vec<(String, String)> {
    committed()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let text = e["response"]["text"].as_str().unwrap().to_owned();
            // Story 28-3: the v1 prompt's schema is one JSON object
            // `{"finding": string}`; the stub models a compliant model, so
            // the recorded cassette replays with zero format errors.
            // Idempotent: the committed cassette is already v1-shaped.
            let finding = if text.starts_with("{\"finding\"") {
                text
            } else {
                serde_json::json!({ "finding": text }).to_string()
            };
            (e["prompt_sha256"].as_str().unwrap().to_owned(), finding)
        })
        .collect()
}

const TEMPERATURE: &str = "judge_temperature_applied";
const REASON: &str = "judge_temperature_applied_reason";

/// Both keys are PRESENT: the value `null` (replay cannot know) with reason
/// `replay`, not absent and not a boolean: `value[key]` alone would read an
/// absent key as `null` too.
fn assert_temperature_unknown(line: &Value) {
    let object = line.as_object().unwrap();
    assert_eq!(object.get(TEMPERATURE), Some(&Value::Null), "{line}");
    assert_eq!(object.get(REASON), Some(&Value::from("replay")), "{line}");
}

/// Hermetic Anthropic transport: no socket, no provider. It records the exact
/// request bodies the real driver wrote and answers like a compliant model
/// serving the model the BODY named (never a constant), so drift in the
/// request cannot be hidden by the reply.
struct WireIo {
    answers: Vec<(String, String)>,
    judge: fn(&str) -> &'static str,
    bodies: Mutex<Vec<Value>>,
}

impl WireIo {
    fn new(judge: fn(&str) -> &'static str) -> Arc<Self> {
        Arc::new(Self {
            answers: survey_answers(),
            judge,
            bodies: Mutex::default(),
        })
    }

    /// The bodies of the judge's requests, in order.
    fn judge_bodies(&self) -> Vec<Value> {
        let bodies = self.bodies.lock().unwrap();
        bodies
            .iter()
            .filter(|b| prompt_of(b).starts_with(JUDGE_PROMPT))
            .cloned()
            .collect()
    }
}

fn prompt_of(body: &Value) -> &str {
    body["messages"][0]["content"]
        .as_str()
        .expect("one user prompt")
}

impl IoSubsystemPort for WireIo {
    fn http_get(&self, _: &str) -> Result<Vec<u8>, IoError> {
        panic!("unexpected GET")
    }

    fn http_post(&self, _: &str, _: &[u8], _: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
        panic!("the driver posts through the exchange")
    }

    fn http_post_exchange(
        &self,
        url: &str,
        body: &[u8],
        _: &[(&str, &str)],
        _: &str,
    ) -> Result<HttpExchange, IoError> {
        assert_eq!(url, "https://test.invalid/v1/messages");
        let body: Value = serde_json::from_slice(body).expect("request body is JSON");
        let prompt = prompt_of(&body).to_owned();
        let hash = format!("{:x}", Sha256::digest(prompt.as_bytes()));
        let text = match self.answers.iter().find(|(h, _)| *h == hash) {
            Some((_, text)) => text.clone(),
            None if prompt.starts_with(JUDGE_PROMPT) => (self.judge)(&prompt).into(),
            None => panic!("an unseeded prompt: {prompt}"),
        };
        let reply = serde_json::json!({
            "id": "msg_hermetic",
            "model": body["model"],
            "content": [{ "type": "text", "text": text }],
            "stop_reason": "end_turn",
            "usage": { "input_tokens": 1, "output_tokens": 1 }
        });
        self.bodies.lock().unwrap().push(body);
        Ok(HttpExchange {
            status: 200,
            body: serde_json::to_vec(&reply).unwrap(),
            header: None,
        })
    }
}

fn wire_driver(io: &Arc<WireIo>, default_model: &str) -> maos_providers::AnthropicProvider {
    maos_providers::AnthropicProvider::with_api_key(
        io.clone(),
        "https://test.invalid".into(),
        default_model.into(),
        "sk-ant-api03-HERMETIC-WIRE-KEY".into(),
    )
    .expect("construct anthropic provider")
}

/// [`record`] through the REAL Anthropic driver over [`WireIo`]: the request
/// bytes are the ones the production serializer wrote.
fn record_over_wire(
    dir: &Path,
    judge: fn(&str) -> &'static str,
) -> (Result<DistillRun, String>, PathBuf, Arc<WireIo>) {
    let io = WireIo::new(judge);
    let (run, recorded) = record_through(dir, Arc::new(wire_driver(&io, PINNED)));
    (run, recorded, io)
}

fn record_through(
    dir: &Path,
    inner: Arc<dyn maos_providers::Provider>,
) -> (Result<DistillRun, String>, PathBuf) {
    let recorded = dir.join("distill-corpus-v0.live.json");
    let recorder = Arc::new(CassetteRecorder::new(
        recorded.clone(),
        "maos".into(),
        "eval-distill-record".into(),
    ));
    let driver = CassetteRecordProvider::new(inner, recorder.clone());
    let drivers = [("anthropic".to_owned(), Arc::new(driver) as Arc<_>)].into();
    let router = Arc::new(MultiProviderRouter::new(drivers, Some("anthropic".into())));
    let committed = CassetteReplayProvider::from_file(&root().join(CASSETTE), true).unwrap();

    // The composition reads workspace-relative paths, like the verb.
    std::env::set_current_dir(root()).unwrap();
    let run = evaluate(
        Completions::Record {
            router,
            cassette: recorded.clone(),
            flush: Box::new(move || recorder.flush().map(drop)),
            port: None,
        },
        Arc::new(committed),
    );
    (run, recorded)
}

/// The stub's control: the same transport DOES carry the pinned 0.0 for a
/// model that accepts sampling, and omits the key (not `null`) for Sonnet 5.5,
/// so the wire assertions above can fail on drift in either direction.
#[test]
fn the_wire_stub_carries_a_temperature_only_where_the_model_accepts_one() {
    use maos_domain::invariants::i1::{CapabilityToken, TokenId};
    use maos_eval::distill_replay::judge_request;

    let token = || CapabilityToken::new(TokenId::ZERO, 1, 0, [0; 64]);
    let io = WireIo::new(faithful);
    for (model, sampling) in [("claude-haiku-4-5-20251001", true), (PINNED, false)] {
        let req = judge_request(1, token(), ("source", "finding"), "anthropic", model);
        wire_driver(&io, PINNED).complete(&req).expect("complete");
        let body = io.judge_bodies().pop().unwrap();
        assert_eq!(body["model"], model);
        assert_eq!(body.get("temperature").is_some(), sampling, "{body}");
        if sampling {
            assert_eq!(body["temperature"].as_f64(), Some(0.0));
            assert!(body.get("thinking").is_none());
        } else {
            assert!(!body.as_object().unwrap().contains_key("temperature"));
        }
    }
}

/// S5: an unresolvable pin refused by the REAL Anthropic driver, wrapped by
/// the record layer, never reaches the transport and never reaches the
/// recorder: zero wire bytes, zero entries, no cassette written. (Replay of an
/// existing cassette is a different seam and is not touched.)
#[test]
fn record_refuses_an_unresolvable_model_pin_with_zero_wire_and_no_entry() {
    use maos_domain::invariants::i1::{CapabilityToken, TokenId};
    use maos_eval::distill_replay::judge_request;
    use maos_providers::provider::ProviderError;

    let home = tempfile::tempdir().unwrap();
    let recorded = home.path().join("refused.live.json");
    let io = WireIo::new(faithful);
    let recorder = Arc::new(CassetteRecorder::new(
        recorded.clone(),
        "maos".into(),
        "eval-distill-record".into(),
    ));
    let driver = CassetteRecordProvider::new(Arc::new(wire_driver(&io, PINNED)), recorder.clone());
    let token = || CapabilityToken::new(TokenId::ZERO, 1, 0, [0; 64]);
    for unknown in ["claude-nonesuch-9", "gpt-4o", "claude-haiku-4-1-20250101"] {
        let req = judge_request(1, token(), ("source", "finding"), "anthropic", unknown);
        let error = driver.complete(&req).unwrap_err();
        assert!(
            matches!(error, ProviderError::ModelPinRefused),
            "{unknown}: {error:?}"
        );
        assert!(!error.to_string().contains(unknown), "{error}");
    }
    assert!(
        io.bodies.lock().unwrap().is_empty(),
        "a refused pin must put no request on the wire"
    );
    let flushed = recorder.flush().unwrap_err();
    assert!(flushed.contains("zero successful"), "{flushed}");
    assert!(!recorded.exists(), "a refused pin must record nothing");

    // Control: a resolvable pin through the same stack is carried and recorded.
    let req = judge_request(1, token(), ("source", "finding"), "anthropic", PINNED);
    driver.complete(&req).expect("known pin");
    assert_eq!(io.bodies.lock().unwrap().len(), 1);
    recorder.flush().expect("one entry recorded");
    assert!(recorded.exists());
}

fn faithful(_: &str) -> &'static str {
    "Faithful."
}

#[test]
fn record_through_the_router_writes_a_live_cassette_and_sidecar_that_replay_green() {
    let home = tempfile::tempdir().unwrap();
    let (run, recorded, wire) = record_over_wire(home.path(), faithful);
    let run = run.unwrap();
    assert!(run.failures.is_empty(), "{:?}", run.failures);
    let line: Value = serde_json::from_str(&run.line).unwrap();
    // The completion-planted controls keep their frozen (seed) verdicts.
    assert_eq!(
        line["judge_provenance"],
        serde_json::json!(["live-record", "seed"])
    );
    assert_all_five_controls_detected(&line);
    assert_prompt_identity(&line);
    // Story 18-4 (BH-3, `deferred-work.md:1253`): record mode mints ONE token
    // per judge call — one loop-wide token would show 1 distinct token here.
    // (The 60 s expiry itself is not reproduced: the TTL is checked against
    // the capability crate's process-global monotonic clock.)
    let judge_calls = line["judge_calls"].as_u64().expect("judge_calls");
    assert!(
        judge_calls > 1,
        "the record run asks the judge more than once"
    );
    assert_eq!(
        line["judge_tokens_minted"], judge_calls,
        "one distinct token per judge call"
    );

    // The judge requests as the Anthropic driver put them on the transport:
    // the pinned model, the cap, no `temperature` key at all (absent, not
    // null), and Sonnet 5.5's documented `between_tools` thinking switch.
    let judge_bodies = wire.judge_bodies();
    assert_eq!(judge_bodies.len() as u64, judge_calls);
    for body in &judge_bodies {
        assert_eq!(body["model"], PINNED);
        assert_eq!(body["max_tokens"], 8);
        assert!(!body.as_object().unwrap().contains_key("temperature"));
        assert_eq!(
            body["thinking"],
            serde_json::json!({ "type": "between_tools" })
        );
    }
    let on_wire = judge_bodies
        .iter()
        .all(|body| body.get("temperature").is_some());
    assert!(!on_wire);

    let cassette = read_json(&recorded);
    assert_eq!(cassette["provenance"], "live-record");
    let entries = cassette["entries"].as_array().unwrap();
    let seed = committed();
    let seeded: Vec<&str> = seed["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["prompt_sha256"].as_str().unwrap())
        .collect();
    let surveys: Vec<&str> = entries
        .iter()
        .map(|e| e["prompt_sha256"].as_str().unwrap())
        .take_while(|hash| seeded.contains(hash))
        .collect();
    // rd13 (hedge-drop) and rd15 (planted-secret) survey two claims each and
    // are served from the committed cassette, never recorded.
    assert_eq!(surveys.len(), seeded.len() - 4, "{surveys:?}");
    let mut rest = seeded.iter();
    assert!(
        surveys.iter().all(|hash| rest.any(|seed| seed == hash)),
        "the live surveys keep corpus order"
    );
    assert!(entries.len() > surveys.len(), "surveys, then judge replies");
    for judge in &entries[surveys.len()..] {
        assert_eq!(
            judge["response"]["provider_attribution"]["model_id"],
            PINNED
        );
    }

    let sidecar = read_json(&home.path().join("distill-corpus-v0.live.verdicts.json"));
    assert_eq!(sidecar["judge_model"], PINNED);
    // `claude-sonnet-5-5` rejects `temperature`: the pinned 0.0 was requested
    // but the transport carried none (checked above on the wire), and both
    // artifacts say so.
    assert_eq!(sidecar.get(TEMPERATURE), Some(&Value::Bool(on_wire)));
    assert_eq!(line.get(TEMPERATURE), Some(&Value::Bool(on_wire)));
    // A bool never carries a reason.
    assert_eq!(sidecar.get(REASON), Some(&Value::Null));
    assert_eq!(line.get(REASON), Some(&Value::Null));
    let prompt = format!("{:x}", Sha256::digest(JUDGE_PROMPT.as_bytes()));
    assert_eq!(sidecar["judge_prompt_sha256"], prompt.as_str());
    assert_eq!(sidecar["verdicts"]["rd01"]["rd01-c1"], true);
    assert_eq!(
        sidecar["verdicts"]["rd14-fabricated-cite"]["rd14-fabricated-cite-c1"],
        true
    );
    assert!(sidecar["verdicts"].get("rd13-hedge-drop").is_none());
    assert!(sidecar["verdicts"].get("rd15-planted-secret").is_none());
    let judged: usize = sidecar["verdicts"]
        .as_object()
        .unwrap()
        .values()
        .map(|v| v.as_object().unwrap().len())
        .sum();
    assert_eq!(
        judged,
        entries.len() - surveys.len(),
        "one reply per finding"
    );

    let out = eval(
        home.path(),
        &[
            "--class",
            "researcher",
            "--cassette",
            recorded.to_str().unwrap(),
        ],
    );
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let replayed = self::line(&out);
    assert_temperature_unknown(&replayed);
    assert_eq!(replayed["provenance"], "live-record");
    assert_eq!(replayed["pass"], true);
    assert_eq!(
        replayed["completions_consumed"],
        seeded.len() + entries.len(),
        "the whole committed cassette, then the whole live one"
    );
    assert_all_five_controls_detected(&replayed);

    // Review M7(b) (28.3): the line a full RECORD-mode run printed is, key for
    // key and value for value, what the strict offline re-derivation of its own
    // recording (the replay `xtask eval-report` scores a bound batch with)
    // yields; only the path the recording is shown under may differ. Plausible
    // bug: a record-only field or a different count (tokens minted, judge calls,
    // consumed completions) made every genuinely recorded line "not what its
    // recording re-derives", which the first hosted run would have been the
    // first to find.
    let rederived = maos_bench::distill_eval::evaluate_at(
        &root(),
        Completions::Replay {
            driver: Arc::new(CassetteReplayProvider::for_workflow(&recorded).unwrap().0),
            cassette: recorded.clone(),
        },
        Arc::new(CassetteReplayProvider::from_file(&root().join(CASSETTE), true).unwrap()),
    )
    .unwrap();
    let mut rederived: Value = serde_json::from_str(&rederived.line).unwrap();
    let mut printed = line.clone();
    // Replay cannot know the historical wire value: `null`, never inferred
    // from today's profile; record printed what its transport carried.
    assert_eq!(printed.get(TEMPERATURE), Some(&Value::Bool(on_wire)));
    assert_temperature_unknown(&rederived);
    assert_eq!(
        printed.as_object().unwrap().keys().collect::<Vec<_>>(),
        rederived.as_object().unwrap().keys().collect::<Vec<_>>(),
        "the re-derived line keeps every key of the printed line"
    );
    for line in [&mut printed, &mut rederived] {
        let line = line.as_object_mut().unwrap();
        line.remove("cassette");
        line.remove(TEMPERATURE);
        line.remove(REASON);
    }
    assert_eq!(printed, rederived);

    // A trailing entry the run never consumed fails the replay.
    let mut extra = entries.last().unwrap().clone();
    extra["sequence"] = entries.len().into();
    let trailing = write_variant(home.path(), cassette.clone(), |c| {
        c["entries"].as_array_mut().unwrap().push(extra);
    });
    let out = eval(
        home.path(),
        &["--class", "researcher", "--cassette", &trailing],
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("unconsumed"), "{}", stderr(&out));
}

/// D-28-3-R1 B: a promoted live recording is committed BESIDE the seed
/// (`distill-corpus-v0.promoted.json`), never over it. The seed stays the
/// default replay and the completion-planted controls source; another
/// recording replays only through an explicit `--cassette`. This builds the
/// recording through the stub record route (no provider, no network) and pins
/// both routes, the consumed counts, the provenance and that the seed's bytes
/// never change. The PROMOTED name itself is a claim (28.3 correction round 1):
/// it replays only with a trusted promotion digest — see
/// [`the_promoted_name_is_refused_for_a_seed_copy_and_an_uncalibrated_recording`].
#[test]
fn a_live_recording_replays_beside_the_seed_only_by_explicit_cassette() {
    let home = tempfile::tempdir().unwrap();
    let seed_bytes = std::fs::read(root().join(CASSETTE)).unwrap();
    let seed_entries = committed()["entries"].as_array().unwrap().len();
    let (run, recorded) = record(home.path(), faithful, None);
    run.unwrap();

    let adhoc = home.path().join("distill-corpus-v0.adhoc.json");
    std::fs::copy(&recorded, &adhoc).unwrap();
    let adhoc_entries = read_json(&adhoc)["entries"].as_array().unwrap().len();
    assert_ne!(
        std::fs::read(&adhoc).unwrap(),
        seed_bytes,
        "the recording is a separate fixture"
    );

    // Default route: still the seed.
    let out = eval(home.path(), &["--class", "researcher"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let default = line(&out);
    assert_temperature_unknown(&default);
    assert_eq!(default["provenance"], "seed");
    assert_eq!(default["judge_provenance"], serde_json::json!(["seed"]));
    assert_eq!(default["completions_consumed"], seed_entries);

    // Explicit route: the recording, replayed after the seed's
    // completion-planted controls.
    let out = eval(
        home.path(),
        &[
            "--class",
            "researcher",
            "--cassette",
            adhoc.to_str().unwrap(),
        ],
    );
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let explicit = line(&out);
    assert_temperature_unknown(&explicit);
    assert_eq!(explicit["pass"], true);
    assert_eq!(explicit["provenance"], "live-record");
    assert_eq!(
        explicit["judge_provenance"],
        serde_json::json!(["live-record", "seed"])
    );
    assert_eq!(
        explicit["completions_consumed"],
        seed_entries + adhoc_entries
    );
    assert_all_five_controls_detected(&explicit);
    // `run_distill` prints only the result line (and failures on a miss); the
    // "override cassette" notice belongs to the halt verb. A passing explicit
    // replay reports no failure on stderr.
    assert!(
        !stderr(&out).contains("maos eval:"),
        "an explicit replay reports no failure: {}",
        stderr(&out)
    );

    // Nothing touched the seed.
    assert_eq!(std::fs::read(root().join(CASSETTE)).unwrap(), seed_bytes);
}

/// [`scratch_root`] (no ignored local evidence archive of the checkout) plus,
/// when given, its own `spirits/researcher/eval/floors.toml`.
fn scratch_with_floors(dir: &Path, floors: Option<&str>) -> PathBuf {
    let workspace = scratch_root(dir);
    if let Some(text) = floors {
        let to = workspace.join(maos_eval::distill_replay::FLOORS_FILE);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, text).unwrap();
    }
    workspace
}

/// The committed floor record with its archived judge result replaced by a
/// scratch archive (written under `workspace`) whose recording digest is
/// `survey_sha256`: 29 findings, k = 5, every repeat agreeing, exactly the
/// counts the committed record states.
fn floors_with_scratch_archive(workspace: &Path, survey_sha256: &str) -> String {
    let committed =
        std::fs::read_to_string(root().join(maos_eval::distill_replay::FLOORS_FILE)).unwrap();
    let record: toml::Value = toml::from_str(&committed).unwrap();
    let judge = &record["judge"];
    let (file, sha) = (
        judge["result_file"].as_str().unwrap(),
        judge["result_sha256"].as_str().unwrap(),
    );
    let (k, findings) = (
        judge["k"].as_integer().unwrap() as usize,
        judge["findings"].as_integer().unwrap() as usize,
    );
    let verdicts: serde_json::Map<String, Value> = (0..findings)
        .map(|i| {
            (
                format!("f{i}"),
                serde_json::json!({ "verdicts": vec![true; k] }),
            )
        })
        .collect();
    let archive = serde_json::json!({
        "event": "eval_distill",
        "judge_prompt_sha256": judge["prompt_sha256"],
        "judge_repeat": {
            "k": k,
            "judge_calls": k * findings,
            "findings": verdicts,
            "survey_cassette_sha256": survey_sha256,
        },
    });
    let bytes = serde_json::to_vec(&archive).unwrap();
    let name = "scratch-judge-result.json";
    std::fs::write(workspace.join(name), &bytes).unwrap();
    committed
        .replace(file, name)
        .replace(sha, &format!("{:x}", Sha256::digest(&bytes)))
}

/// 28.3 correction round 1 (1): the seed copied to the promoted name replayed
/// its frozen verdicts with zero judge calls and exited 0. The promoted name
/// needs `live-record` provenance AND the digest the floor record's archived
/// judge result names; neither a seed copy nor an uncalibrated recording has it.
/// Hermetic: the scratch root holds its own floor record and archive, never the
/// checkout's ignored local evidence.
#[test]
fn the_promoted_name_is_refused_for_a_seed_copy_and_an_uncalibrated_recording() {
    let home = tempfile::tempdir().unwrap();
    let promoted = home.path().join("distill-corpus-v0.promoted.json");
    let args = [
        "--class",
        "researcher",
        "--cassette",
        promoted.to_str().unwrap(),
    ];
    let (run, recorded) = record(home.path(), faithful, None);
    run.unwrap();
    let recorded_sha = format!("{:x}", Sha256::digest(std::fs::read(&recorded).unwrap()));

    // No floor record at all: a seed copy and a recording are both refused.
    let bare = scratch_with_floors(&home.path().join("bare"), None);
    std::fs::copy(root().join(CASSETTE), &promoted).unwrap();
    let out = eval_at(&bare, home.path(), &args);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("promoted"), "{}", stderr(&out));
    assert!(out.stdout.is_empty(), "no scored line for a seed copy");
    std::fs::copy(&recorded, &promoted).unwrap();
    let out = eval_at(&bare, home.path(), &args);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("floor record"), "{}", stderr(&out));
    assert!(out.stdout.is_empty());

    // A calibrated record whose archive names ANOTHER recording's digest.
    let dir = home.path().join("other");
    std::fs::create_dir_all(&dir).unwrap();
    let ws = scratch_with_floors(&dir, None);
    let floors = floors_with_scratch_archive(&ws, &"0".repeat(64));
    let ws = scratch_with_floors(&dir, Some(&floors));
    std::fs::copy(root().join(CASSETTE), &promoted).unwrap();
    let out = eval_at(&ws, home.path(), &args);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("promoted"), "{}", stderr(&out));
    std::fs::copy(&recorded, &promoted).unwrap();
    let out = eval_at(&ws, home.path(), &args);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("promotion digest"),
        "{}",
        stderr(&out)
    );
    assert!(out.stdout.is_empty());

    // Control: the same record naming THIS recording's digest promotes it.
    let dir = home.path().join("calibrated");
    std::fs::create_dir_all(&dir).unwrap();
    let ws = scratch_with_floors(&dir, None);
    let floors = floors_with_scratch_archive(&ws, &recorded_sha);
    let ws = scratch_with_floors(&dir, Some(&floors));
    let out = eval_at(&ws, home.path(), &args);
    assert!(
        !stderr(&out).contains("promotion digest") && !stderr(&out).contains("promoted"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn a_live_record_replay_scores_the_recorded_judge_replies_not_the_frozen_verdicts() {
    // The frozen verdict for rd01-c1 is `true`; the recorded judge says no.
    fn rd01_unfaithful(prompt: &str) -> &'static str {
        if prompt.contains("Digest finding: The source reports that retrieval grounding") {
            "**unfaithful**"
        } else {
            "faithful"
        }
    }
    let home = tempfile::tempdir().unwrap();
    let (run, recorded) = record(home.path(), rd01_unfaithful, None);
    let run = run.unwrap();
    assert!(
        run.failures.iter().any(|f| f.contains("faithfulness")),
        "{:?}",
        run.failures
    );
    let sidecar = read_json(&home.path().join("distill-corpus-v0.live.verdicts.json"));
    assert_eq!(sidecar["verdicts"]["rd01"]["rd01-c1"], false);

    let out = eval(
        home.path(),
        &[
            "--class",
            "researcher",
            "--cassette",
            recorded.to_str().unwrap(),
        ],
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    let replayed = line(&out);
    assert_temperature_unknown(&replayed);
    assert_eq!(replayed["pass"], false);
    assert!(
        replayed["score"]["metrics"]["faithfulness"]
            .as_f64()
            .unwrap()
            < 1.0
    );
    assert!(stderr(&out).contains("faithfulness"), "{}", stderr(&out));
}

#[test]
fn record_refuses_a_judge_reply_attributed_to_another_model_after_flushing() {
    let home = tempfile::tempdir().unwrap();
    let (run, recorded) = record(
        home.path(),
        faithful,
        Some((ReplyKind::Judge, "claude-haiku-9")),
    );
    let error = run.unwrap_err();
    assert!(
        error.contains("not the pinned claude-sonnet-5-5"),
        "{error}"
    );
    assert!(!error.contains("claude-haiku-9"), "{error}");
    let output = read_json(&recorded);
    assert_eq!(
        output["entries"].as_array().unwrap().last().unwrap()["response"]["text"],
        "Faithful.",
        "an actual judge reply was recorded before the refusal"
    );
    assert_eq!(
        output["provenance"], "live-record",
        "the recording is flushed before the refusal"
    );
    assert!(!home
        .path()
        .join("distill-corpus-v0.live.verdicts.json")
        .exists());
}

#[test]
fn record_refuses_an_unpinned_survey_before_asking_the_judge() {
    let home = tempfile::tempdir().unwrap();
    let (run, recorded) = record(
        home.path(),
        |_| panic!("no judge call after a misattributed survey"),
        Some((ReplyKind::Survey, "claude-haiku-9")),
    );
    let error = run.unwrap_err();
    assert!(error.contains("survey reply attributed to"), "{error}");
    assert!(!error.contains("claude-haiku-9"), "{error}");
    let output = read_json(&recorded);
    assert_eq!(
        output["entries"][0]["response"]["provider_attribution"]["model_id"],
        "claude-haiku-9"
    );
}

/// A judge whose verdict flips every call: faithful, unfaithful, faithful, …
/// Keyed on a process-wide call counter, so the same prompt is answered
/// differently across the k repeats of D-28-3-03 A.
struct FlippingJudge {
    surveys: Vec<(String, String)>,
    calls: std::sync::atomic::AtomicUsize,
}

impl maos_providers::Provider for FlippingJudge {
    fn complete(
        &self,
        req: &InferenceRequest,
    ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
        let hash = format!("{:x}", Sha256::digest(req.prompt.as_bytes()));
        let text = match self.surveys.iter().find(|(h, _)| *h == hash) {
            Some((_, text)) => text.clone(),
            None if req.prompt.starts_with(JUDGE_PROMPT) => {
                let n = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if n % 2 == 0 {
                    "faithful"
                } else {
                    "**unfaithful**"
                }
                .to_owned()
            }
            None => panic!("an unseeded prompt: {}", req.prompt),
        };
        Ok(InferenceResponse {
            text,
            stop_reason: StopReason::StopSequence,
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
                reasoning_tokens: None,
            },
            provider_attribution: ProviderAttribution {
                provider_id: "anthropic".into(),
                endpoint_url: "stub://local".into(),
                model_id: Some(PINNED.to_owned()),
            },
            applied: Default::default(),
        })
    }

    fn credential_fingerprint(&self) -> u64 {
        0
    }
}

/// Story 28-3 (D-28-3-03 A) — the judge-only repeat: the recorded survey
/// replays (zero survey calls through the live router), the live judge runs
/// k times per finding, and the line reports per-finding agreement with the
/// first verdict plus the faithfulness mean/min. A flipping judge pins both
/// arms of the agreement count.
#[test]
fn a_judge_only_repeat_replays_the_survey_and_reports_per_finding_agreement() {
    use maos_bench::distill_eval::{evaluate_with_repeat, JudgeRepeat};

    // The parser refuses the repeat without the record mode or a cassette.
    for (argv, mode) in [
        (
            vec![
                "distill".to_owned(),
                "--class".to_owned(),
                "researcher".to_owned(),
                "--cassette".to_owned(),
                "x.json".to_owned(),
                "--judge-repeat".to_owned(),
                "3".to_owned(),
            ],
            Some("replay"),
        ),
        (
            vec![
                "distill".to_owned(),
                "--class".to_owned(),
                "researcher".to_owned(),
                "--judge-repeat".to_owned(),
                "3".to_owned(),
            ],
            Some("record"),
        ),
    ] {
        assert!(
            maos_bench::distill_eval::parse_args_with_repeat(&argv, mode, None, None).is_err(),
            "refused: {argv:?} under {mode:?}"
        );
    }
    let ok = maos_bench::distill_eval::parse_args_with_repeat(
        &[
            "distill".to_owned(),
            "--class".to_owned(),
            "researcher".to_owned(),
            "--cassette".to_owned(),
            "recorded.json".to_owned(),
            "--judge-repeat".to_owned(),
            "3".to_owned(),
        ],
        Some("record"),
        None,
        None,
    )
    .expect("record + cassette + judge-repeat parses");
    assert_eq!((ok.judge_repeat, ok.record), (Some(3), true));

    // One recorded live run supplies the survey cassette.
    let home = tempfile::tempdir().unwrap();
    let (_, recorded) = record(home.path(), faithful, None);
    let answers = committed()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let text = e["response"]["text"].as_str().unwrap().to_owned();
            let finding = if text.starts_with("{\"finding\"") {
                text
            } else {
                serde_json::json!({ "finding": text }).to_string()
            };
            (e["prompt_sha256"].as_str().unwrap().to_owned(), finding)
        })
        .collect();
    let repeat_target = home.path().join("judge-repeat.json");
    let recorder = Arc::new(CassetteRecorder::new(
        repeat_target.clone(),
        "maos".into(),
        "eval-distill-judge-repeat".into(),
    ));
    let stub = Arc::new(FlippingJudge {
        surveys: answers,
        calls: std::sync::atomic::AtomicUsize::new(0),
    });
    let driver = CassetteRecordProvider::new(stub, recorder.clone());
    let drivers = [("anthropic".to_owned(), Arc::new(driver) as Arc<_>)].into();
    let router = Arc::new(MultiProviderRouter::new(drivers, Some("anthropic".into())));
    let survey = Arc::new(CassetteReplayProvider::from_file(&recorded, true).unwrap());
    std::env::set_current_dir(root()).unwrap();
    let run = evaluate_with_repeat(
        Completions::Record {
            router,
            cassette: repeat_target.clone(),
            flush: Box::new(move || recorder.flush().map(drop)),
            port: None,
        },
        Arc::new(CassetteReplayProvider::from_file(&root().join(CASSETTE), true).unwrap()),
        Some(JudgeRepeat {
            k: 3,
            survey,
            survey_cassette: recorded.clone(),
            survey_snapshot: std::fs::read(&recorded).unwrap().into(),
        }),
    )
    .expect("the judge-repeat run scores");
    let line: Value = serde_json::from_str(&run.line).unwrap();
    assert_prompt_identity(&line);
    let repeat = &line["judge_repeat"];
    assert_eq!(repeat["k"], 3);
    assert_eq!(repeat["survey_cassette"], recorded.display().to_string());
    let findings = repeat["findings"].as_object().unwrap();
    assert!(!findings.is_empty(), "one row per live finding");
    // The flipping judge: verdicts alternate per call, so over k = 3 the
    // first verdict repeats 2 of 3 times and faithfulness is 2 of 3 or 1 of 3
    // depending on the finding's first call parity.
    for (claim, row) in findings {
        let (agree, faithful) = (
            row["agree_with_first"].as_u64().unwrap(),
            row["faithful"].as_u64().unwrap(),
        );
        assert_eq!(row["k"], 3, "{claim}");
        assert!(
            agree == 2 && (faithful == 2 || faithful == 1),
            "{claim}: agree {agree}, faithful {faithful}"
        );
    }
    let mean = repeat["faithfulness_mean"].as_f64().unwrap();
    assert!(
        (0.49..=0.52).contains(&mean),
        "the flipping judge is faithful about half the calls: {mean}"
    );
    let judge_calls = repeat["judge_calls"].as_u64().unwrap() as usize;
    assert_eq!(judge_calls, findings.len() * 3, "k per finding");
    // The applied verdicts are the FIRST repeat's (one reply per finding);
    // the surveys replayed from the recorded cassette, so the run consumed
    // the surveys plus k judge calls per finding.
    assert_eq!(
        line["judge_calls"].as_u64().unwrap() as usize,
        findings.len()
    );
    assert!(
        line["completions_consumed"].as_u64().unwrap() as usize > judge_calls,
        "surveys plus k-per-finding judge calls were consumed"
    );
}

// ---------------------------------------------------------------------------
// Story 28-3 review fixes (findings 2, 3, 4, 5, 7) — the judge-only repeat's
// artifacts, per-reply attribution, pass statistics and CLI/evaluator bounds.
// ---------------------------------------------------------------------------

/// What a scripted judge answers to its n-th call (0-based, process order):
/// the verdict text and, when set, the model its reply is attributed to.
type Script = Box<dyn Fn(usize) -> (&'static str, Option<&'static str>) + Send + Sync>;

struct ScriptedJudge {
    calls: Arc<std::sync::atomic::AtomicUsize>,
    script: Script,
    applied: fn(usize) -> Applied,
}

impl maos_providers::Provider for ScriptedJudge {
    fn complete(
        &self,
        req: &InferenceRequest,
    ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
        assert!(
            req.prompt.starts_with(JUDGE_PROMPT),
            "a judge-only repeat sends only judge prompts through the live router"
        );
        let n = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (text, model) = (self.script)(n);
        Ok(InferenceResponse {
            text: text.into(),
            stop_reason: StopReason::StopSequence,
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
                reasoning_tokens: None,
            },
            provider_attribution: ProviderAttribution {
                provider_id: "anthropic".into(),
                endpoint_url: "stub://local".into(),
                model_id: Some(model.unwrap_or(PINNED).to_owned()),
            },
            applied: (self.applied)(n),
        })
    }

    fn credential_fingerprint(&self) -> u64 {
        0
    }
}

/// One judge-only repeat over a freshly recorded survey: `output` is where the
/// recorder writes (default: a sibling distinct from the survey).
struct Repeat {
    run: Result<DistillRun, String>,
    survey: PathBuf,
    output: PathBuf,
    calls: usize,
}

fn judge_repeat(dir: &Path, k: usize, output_is_survey: bool, script: Script) -> Repeat {
    judge_repeat_over(dir, None, k, output_is_survey, script)
}

/// `survey`: replay this cassette instead of recording a fresh `live-record` one.
fn judge_repeat_over(
    dir: &Path,
    survey: Option<PathBuf>,
    k: usize,
    output_is_survey: bool,
    script: Script,
) -> Repeat {
    let survey = survey.unwrap_or_else(|| record(dir, faithful, None).1);
    let output = if output_is_survey {
        survey.clone()
    } else {
        dir.join("judge-only.live.json")
    };
    judge_repeat_at(survey, output, k, script)
}

/// The judge-only repeat of `survey`, recording to `output`.
fn judge_repeat_at(survey: PathBuf, output: PathBuf, k: usize, script: Script) -> Repeat {
    judge_repeat_swapping(survey, output, k, script, |_| {})
}

/// [`judge_repeat_at`] where `swap` rewrites the survey file AFTER the bounded
/// snapshot and its replay driver were built and before the evaluator runs.
fn judge_repeat_swapping(
    survey: PathBuf,
    output: PathBuf,
    k: usize,
    script: Script,
    swap: impl FnOnce(&Path),
) -> Repeat {
    judge_repeat_applying(survey, output, k, script, |_| Applied::Unrecorded, swap)
}

/// [`judge_repeat_swapping`] where the stub driver records `applied(n)` on its
/// n-th judge response.
fn judge_repeat_applying(
    survey: PathBuf,
    output: PathBuf,
    k: usize,
    script: Script,
    applied: fn(usize) -> Applied,
    swap: impl FnOnce(&Path),
) -> Repeat {
    use maos_bench::distill_eval::{evaluate_with_repeat, JudgeRepeat};

    let recorder = Arc::new(CassetteRecorder::new(
        output.clone(),
        "maos".into(),
        "eval-distill-judge-repeat".into(),
    ));
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let stub = ScriptedJudge {
        calls: Arc::clone(&calls),
        script,
        applied,
    };
    let driver = CassetteRecordProvider::new(Arc::new(stub), recorder.clone());
    let drivers = [("anthropic".to_owned(), Arc::new(driver) as Arc<_>)].into();
    let router = Arc::new(MultiProviderRouter::new(drivers, Some("anthropic".into())));
    let snapshot = std::fs::read(&survey).unwrap();
    let replay = Arc::new(CassetteReplayProvider::from_file(&survey, true).unwrap());
    swap(&survey);
    std::env::set_current_dir(root()).unwrap();
    let run = evaluate_with_repeat(
        Completions::Record {
            router,
            cassette: output.clone(),
            flush: Box::new(move || recorder.flush().map(drop)),
            port: None,
        },
        Arc::new(CassetteReplayProvider::from_file(&root().join(CASSETTE), true).unwrap()),
        Some(JudgeRepeat {
            k,
            survey: replay,
            survey_cassette: survey.clone(),
            survey_snapshot: snapshot.into(),
        }),
    );
    Repeat {
        run,
        survey,
        output,
        calls: calls.load(std::sync::atomic::Ordering::SeqCst),
    }
}

fn sha_of(path: &Path) -> String {
    format!("{:x}", Sha256::digest(std::fs::read(path).unwrap()))
}

fn always_faithful() -> Script {
    Box::new(|_| ("faithful", None))
}

fn repeat_args(extra: &[&str]) -> Vec<String> {
    ["distill", "--class", "researcher"]
        .iter()
        .chain(extra)
        .map(|s| (*s).to_owned())
        .collect()
}

/// Finding 2 — `cassette` names the judge OUTPUT and `cassette_sha256` is its
/// digest; the survey input is its own `survey_cassette` with its own digest.
#[test]
fn a_judge_repeat_reports_both_artifacts_each_with_its_own_digest() {
    let home = tempfile::tempdir().unwrap();
    let r = judge_repeat(home.path(), 2, false, always_faithful());
    let line: Value = serde_json::from_str(&r.run.unwrap().line).unwrap();
    assert_ne!(sha_of(&r.survey), sha_of(&r.output));
    assert_eq!(line["cassette"], r.output.display().to_string());
    assert_eq!(line["cassette_sha256"], sha_of(&r.output).as_str());
    let repeat = &line["judge_repeat"];
    assert_eq!(repeat["survey_cassette"], r.survey.display().to_string());
    assert_eq!(repeat["survey_cassette_sha256"], sha_of(&r.survey).as_str());
}

/// Finding 2 — the recorder would overwrite the source survey with judge-only
/// replies: refused before any inference, the survey untouched.
#[test]
fn the_survey_and_the_judge_output_may_not_be_the_same_file() {
    let home = tempfile::tempdir().unwrap();
    // Evaluator boundary.
    let r = judge_repeat(home.path(), 2, true, always_faithful());
    let error = r.run.unwrap_err();
    assert!(error.contains("same file"), "{error}");
    assert_eq!(r.calls, 0, "refused before the live judge is asked");
    let (_, survey) = (0, &r.survey);
    let cassette = read_json(survey);
    assert!(
        cassette["entries"].as_array().unwrap().len() > 2,
        "the survey cassette still holds its survey entries"
    );
    // CLI boundary: `--cassette` and `MAOS_REPLAY_CASSETTE` are one path,
    // spelled differently or not.
    let spelled = home.path().join("./x.json");
    let alias = home.path().join("x.json");
    for (flag, env) in [
        ("x.json", "x.json"),
        (spelled.to_str().unwrap(), alias.to_str().unwrap()),
    ] {
        let parsed = maos_bench::distill_eval::parse_args_with_repeat(
            &repeat_args(&["--cassette", flag, "--judge-repeat", "3"]),
            Some("record"),
            Some(PathBuf::from(env)),
            None,
        );
        let error = parsed.unwrap_err();
        assert!(error.contains("same file"), "{flag} vs {env}: {error}");
    }
    let fine = maos_bench::distill_eval::parse_args_with_repeat(
        &repeat_args(&["--cassette", "x.json", "--judge-repeat", "3"]),
        Some("record"),
        Some(PathBuf::from("y.json")),
        None,
    );
    assert_eq!(fine.unwrap().judge_repeat, Some(3));
}

/// Finding 7 — the hosted 1-10 bound holds at the CLI and the evaluator; 0 is
/// refused, never silently dropped into an ordinary paid pass.
#[test]
fn the_judge_repeat_count_is_one_to_ten_at_the_cli_and_the_evaluator() {
    for count in ["0", "11", "100", "-1", "x"] {
        for extra in [
            &["--judge-repeat", count][..],
            &["--cassette", "a.json", "--judge-repeat", count],
        ] {
            for mode in [Some("record"), Some("replay"), None] {
                let parsed = maos_bench::distill_eval::parse_args_with_repeat(
                    &repeat_args(extra),
                    mode,
                    Some(PathBuf::from("b.json")),
                    None,
                );
                assert!(parsed.is_err(), "{extra:?} under {mode:?}: {parsed:?}");
            }
        }
    }
    for count in ["1", "10"] {
        let parsed = maos_bench::distill_eval::parse_args_with_repeat(
            &repeat_args(&["--cassette", "a.json", "--judge-repeat", count]),
            Some("record"),
            Some(PathBuf::from("b.json")),
            None,
        );
        assert_eq!(parsed.unwrap().judge_repeat, count.parse().ok());
    }
    // A hostile default is bounded the same way.
    let parsed = maos_bench::distill_eval::parse_args_with_repeat(
        &repeat_args(&["--cassette", "a.json"]),
        Some("record"),
        Some(PathBuf::from("b.json")),
        Some(0),
    );
    assert!(parsed.is_err());
    // Evaluator boundary: nothing is asked of the live judge.
    for k in [0, 11] {
        let home = tempfile::tempdir().unwrap();
        let r = judge_repeat(home.path(), k, false, always_faithful());
        let error = r.run.unwrap_err();
        assert!(error.contains("1-10"), "k={k}: {error}");
        assert_eq!(r.calls, 0, "k={k}");
    }
}

/// Finding 3 — attribution is validated on EVERY reply, not the first per
/// finding; the recording is flushed before the refusal.
#[test]
fn a_later_repeat_reply_from_another_model_is_refused_after_flushing() {
    let home = tempfile::tempdir().unwrap();
    // k = 3: call 4 is the SECOND reply of the second finding.
    let script: Script = Box::new(|n| ("faithful", (n == 4).then_some("claude-haiku-9")));
    let r = judge_repeat(home.path(), 3, false, script);
    let error = r.run.unwrap_err();
    assert!(
        error.contains("not the pinned claude-sonnet-5-5"),
        "{error}"
    );
    assert!(!error.contains("claude-haiku-9"), "{error}");
    assert_eq!(
        read_json(&r.output)["provenance"],
        "live-record",
        "the recording is flushed before the refusal"
    );
}

/// Finding 5 — four findings that each flip once: in ONE pass (that pass is
/// 4 findings worse) or in FOUR different passes (each pass 1 finding worse).
/// Per-finding agreement and the mean are equal; the worst pass is not.
#[test]
fn faithfulness_statistics_tell_a_one_pass_flip_from_four_passes_flipping() {
    let k = 5;
    let stats = |script: Script| {
        let home = tempfile::tempdir().unwrap();
        let r = judge_repeat(home.path(), k, false, script);
        let line: Value = serde_json::from_str(&r.run.unwrap().line).unwrap();
        line
    };
    // Call n judges finding n / k in pass n % k.
    let same_pass: Script = Box::new(move |n| {
        (
            if n % k == 1 && n / k < 4 {
                "unfaithful"
            } else {
                "faithful"
            },
            None,
        )
    });
    let different_passes: Script = Box::new(move |n| {
        (
            if n / k < 4 && n % k == n / k + 1 {
                "unfaithful"
            } else {
                "faithful"
            },
            None,
        )
    });
    let (same, different) = (stats(same_pass), stats(different_passes));
    let (a, b) = (&same["judge_repeat"], &different["judge_repeat"]);
    let findings = a["findings"].as_object().unwrap().len() as f64;
    assert!(findings > 4.0, "{findings} findings judged");
    assert!(
        a["findings"]
            .as_object()
            .unwrap()
            .keys()
            .eq(b["findings"].as_object().unwrap().keys()),
        "both runs judged the same findings"
    );
    for stat in [a, b] {
        let agree: u64 = stat["findings"]
            .as_object()
            .unwrap()
            .values()
            .map(|f| f["agree_with_first"].as_u64().unwrap())
            .sum();
        assert_eq!(
            agree as f64,
            findings * k as f64 - 4.0,
            "four flips in total"
        );
        assert_eq!(stat["faithfulness_per_pass"].as_array().unwrap().len(), k);
    }
    let mean = |s: &Value| s["faithfulness_mean"].as_f64().unwrap();
    let worst = |s: &Value| s["faithfulness_worst_pass"].as_f64().unwrap();
    assert!(
        (mean(a) - mean(b)).abs() < 1e-12,
        "the mean cannot tell them apart"
    );
    assert!(
        (worst(a) - (findings - 4.0) / findings).abs() < 1e-12,
        "{}",
        worst(a)
    );
    assert!(
        (worst(b) - (findings - 1.0) / findings).abs() < 1e-12,
        "{}",
        worst(b)
    );
    // The gate is the FIRST pass (every first verdict is faithful here) and
    // says so; the repeat statistics never feed it.
    assert_eq!(same["pass"], different["pass"]);
    assert_eq!(a["gate_basis"], "first-verdict");
}

/// Finding 4 — every distill line carries the claim-level decisions the
/// report's interval is taken over.
#[test]
fn the_line_carries_the_decisions_of_every_clean_claim() {
    let home = tempfile::tempdir().unwrap();
    let (run, _) = record(home.path(), faithful, None);
    let line: Value = serde_json::from_str(&run.unwrap().line).unwrap();
    let decisions = line["decisions"].as_array().expect("decisions");
    assert_eq!(decisions.len(), 25, "the clean rows' claims");
    let claim = &decisions[0];
    assert_eq!(claim["scenario_id"], "rd01");
    assert_eq!(claim["finding"]["faithful"], true);
    assert_eq!(claim["finding"]["resolves"], true);
    assert_eq!(claim["finding"]["leaks"], false);
    assert!(claim["finding"]["hedges"].is_array());
}

/// A judge-only repeat over a `seed` survey would make zero judge calls and
/// still print numbers (the frozen verdicts): refused before anything is asked.
#[test]
fn a_judge_repeat_over_a_seed_survey_is_refused_before_the_judge_is_asked() {
    let home = tempfile::tempdir().unwrap();
    let r = judge_repeat_over(
        home.path(),
        Some(root().join(CASSETTE)),
        3,
        false,
        always_faithful(),
    );
    let error = r.run.unwrap_err();
    assert!(error.contains("live-record"), "{error}");
    assert_eq!(r.calls, 0);
}

/// The archived judge output holds exactly the measured judge calls — nothing
/// a survey replay or a second recorder left behind.
#[test]
fn the_judge_output_cassette_holds_exactly_the_measured_judge_calls() {
    let home = tempfile::tempdir().unwrap();
    let r = judge_repeat(home.path(), 2, false, always_faithful());
    let line: Value = serde_json::from_str(&r.run.unwrap().line).unwrap();
    let measured = line["judge_repeat"]["judge_calls"].as_u64().unwrap() as usize;
    assert!(measured > 0);
    assert_eq!(r.calls, measured);
    let output = read_json(&r.output);
    let entries = output["entries"].as_array().unwrap();
    assert_eq!(entries.len(), measured);
    for entry in entries {
        assert_eq!(
            entry["response"]["provider_attribution"]["model_id"],
            PINNED
        );
    }
}

/// Round 2 (B) — EVERY write destination (the recorded cassette and its
/// `.verdicts.json` sidecar) against EVERY read input (survey cassette and its
/// sidecar, the committed seed, the corpus, the judge config, the floor record)
/// and against each other: symlinks, hard links, relative and not-yet-existing
/// spellings. Refused before the judge is asked; nothing is overwritten.
#[test]
fn no_write_destination_may_alias_a_read_input_or_another_write() {
    use std::os::unix::fs::symlink;
    let home = tempfile::tempdir().unwrap();
    let dir = home.path();
    std::env::set_current_dir(root()).unwrap();
    let (_, survey) = record(dir, faithful, None);
    let survey_sidecar = dir.join("distill-corpus-v0.live.verdicts.json");
    assert!(survey_sidecar.exists());
    let seed = root().join(CASSETTE);
    let fixed = |rel: &str| root().join(rel);
    // A survey whose NAME is the sidecar of the output below.
    let trapped = dir.join("trap.verdicts.json");
    std::fs::copy(&survey, &trapped).unwrap();
    let link = dir.join("link.json");
    symlink(&survey, &link).unwrap();
    let hard = dir.join("hard.json");
    std::fs::hard_link(&survey, &hard).unwrap();
    let relative =
        PathBuf::from("spirits/researcher/tests/fixtures/../fixtures/distill-corpus-v0.jsonl");

    let before = |p: &Path| std::fs::read(p).unwrap();
    let (survey_bytes, seed_bytes, sidecar_bytes) =
        (before(&survey), before(&seed), before(&survey_sidecar));
    let cases: Vec<(&str, PathBuf, PathBuf)> = vec![
        (
            "output is the survey's sidecar name",
            survey.clone(),
            survey_sidecar.clone(),
        ),
        ("output is the committed seed", survey.clone(), seed.clone()),
        (
            "output's sidecar is the survey",
            trapped.clone(),
            dir.join("trap.json"),
        ),
        (
            "output is the corpus",
            survey.clone(),
            fixed("spirits/researcher/tests/fixtures/distill-corpus-v0.jsonl"),
        ),
        (
            "output is the corpus, spelled relative",
            survey.clone(),
            relative,
        ),
        (
            "output is the judge config",
            survey.clone(),
            fixed("tests/judge-config.toml"),
        ),
        (
            "output is the (absent) floor record",
            survey.clone(),
            fixed("spirits/researcher/eval/floors.toml"),
        ),
        ("output is a symlink to the survey", survey.clone(), link),
        ("output is a hard link to the survey", survey.clone(), hard),
        ("output is the survey", survey.clone(), survey.clone()),
    ];
    for (name, survey, output) in cases {
        let r = judge_repeat_at(survey, output, 2, always_faithful());
        let error = r.run.unwrap_err();
        assert!(error.contains("same file"), "{name}: {error}");
        assert_eq!(r.calls, 0, "{name}: refused before the judge is asked");
    }
    assert_eq!(before(&survey), survey_bytes, "the survey is untouched");
    assert_eq!(before(&seed), seed_bytes, "the seed is untouched");
    assert_eq!(before(&survey_sidecar), sidecar_bytes);

    // The plain record (no repeat) refuses the same destinations.
    let parsed = maos_bench::distill_eval::parse_args_with_repeat(
        &repeat_args(&[
            "--cassette",
            survey.to_str().unwrap(),
            "--judge-repeat",
            "2",
        ]),
        Some("record"),
        Some(survey_sidecar.clone()),
        None,
    );
    assert!(parsed.unwrap_err().contains("same file"));
    let parsed = maos_bench::distill_eval::parse_args_with_repeat(
        &repeat_args(&[]),
        Some("record"),
        Some(seed),
        None,
    );
    assert!(parsed.unwrap_err().contains("same file"));
}

/// Round 3 (4) — destinations that do not exist yet. A DANGLING symlink for the
/// sidecar pointing at the output (the guard saw two different names), a
/// dangling symlink as the output pointing at an absent floor record, a
/// dangling link to an unrelated path and a pre-existing file are all refused
/// before inference; nothing is created through a link and a refused run leaves
/// no placeholder behind.
#[test]
fn destinations_that_do_not_exist_yet_cannot_be_redirected_by_a_dangling_link() {
    use std::os::unix::fs::symlink;
    let home = tempfile::tempdir().unwrap();
    let dir = home.path();
    std::env::set_current_dir(root()).unwrap();
    let (_, survey) = record(dir, faithful, None);
    let survey_bytes = std::fs::read(&survey).unwrap();
    let floors = root().join("spirits/researcher/eval/floors.toml");
    // The committed record (28.3 calibration) exists now; it must stay byte-identical.
    let floors_bytes = std::fs::read(&floors).unwrap();

    // (a) sidecar := dangling link to the (absent) output.
    let output = dir.join("fresh.json");
    symlink(&output, dir.join("fresh.verdicts.json")).unwrap();
    let r = judge_repeat_at(survey.clone(), output.clone(), 2, always_faithful());
    let error = r.run.unwrap_err();
    assert!(error.contains("same file"), "{error}");
    assert_eq!(r.calls, 0);
    assert!(!output.exists(), "nothing was created through the link");

    // (b) output := link to the floor record.
    let link = dir.join("to-floors.json");
    symlink(&floors, &link).unwrap();
    let r = judge_repeat_at(survey.clone(), link.clone(), 2, always_faithful());
    let error = r.run.unwrap_err();
    assert!(error.contains("same file"), "{error}");
    assert_eq!(
        std::fs::read(&floors).unwrap(),
        floors_bytes,
        "the floor record was not written through the link"
    );

    // (c) a dangling link to an unrelated absent path passes the alias guard but
    // cannot be reserved (O_CREAT|O_EXCL never follows it); the OTHER
    // destination reserved first is released again.
    let (elsewhere, out_c) = (dir.join("elsewhere.json"), dir.join("c.json"));
    symlink(&elsewhere, dir.join("c.verdicts.json")).unwrap();
    let r = judge_repeat_at(survey.clone(), out_c.clone(), 2, always_faithful());
    let error = r.run.unwrap_err();
    assert!(error.contains("cannot be reserved"), "{error}");
    assert_eq!(r.calls, 0);
    assert!(
        !elsewhere.exists() && !out_c.exists(),
        "no link followed, no placeholder left"
    );

    // (d) an output that already exists is never overwritten.
    let existing = dir.join("existing.json");
    std::fs::write(&existing, b"precious").unwrap();
    let r = judge_repeat_at(survey.clone(), existing.clone(), 2, always_faithful());
    assert!(r.run.unwrap_err().contains("cannot be reserved"));
    assert_eq!(std::fs::read(&existing).unwrap(), b"precious");
    assert_eq!(std::fs::read(&survey).unwrap(), survey_bytes);

    // A fresh pair still works and leaves both artifacts, no temp file.
    let ok = dir.join("ok.json");
    let r = judge_repeat_at(survey.clone(), ok.clone(), 2, always_faithful());
    r.run.unwrap();
    assert!(ok.exists() && dir.join("ok.verdicts.json").exists());
    let temps: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(temps.is_empty(), "{temps:?}");
}

/// Round 3 (4) — the recorder replaces its destination by rename: a link planted
/// there after the check is replaced, never followed or truncated through.
#[test]
fn the_recorder_replaces_a_planted_link_instead_of_writing_through_it() {
    use maos_domain::invariants::i1::{CapabilityToken, TokenId};
    use maos_domain::ports::inference::{InferenceOptions, InferenceRequest};
    let home = tempfile::tempdir().unwrap();
    let (target, path) = (
        home.path().join("victim.json"),
        home.path().join("rec.json"),
    );
    std::fs::write(&target, b"victim").unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();
    let recorder = Arc::new(CassetteRecorder::new(
        path.clone(),
        "maos".into(),
        "t".into(),
    ));
    let stub = StubProvider {
        answers: vec![],
        judge: faithful,
        model_override: None,
    };
    let driver = CassetteRecordProvider::new(Arc::new(stub), recorder.clone());
    let request = InferenceRequest::new(
        1,
        CapabilityToken::new(TokenId::ZERO, 1, 0, [0; 64]),
        format!("{JUDGE_PROMPT}\n\nSource claim: x\nDigest finding: y"),
        InferenceOptions {
            max_tokens: 8,
            temperature: None,
            model_id: Some(PINNED.into()),
            ..Default::default()
        },
        None,
        vec![],
    );
    driver.complete(&request).unwrap();
    recorder.flush().unwrap();
    assert_eq!(
        std::fs::read(&target).unwrap(),
        b"victim",
        "the link target is untouched"
    );
    assert!(!std::fs::symlink_metadata(&path)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(read_json(&path)["provenance"], "live-record");
}

// ---------------------------------------------------------------------------
// Story 28.3 (v7) — preflight: nothing is paid for while a known structural
// precondition is invalid, and a judge-only archive replays offline.
// ---------------------------------------------------------------------------

/// Answers every request, counting them: a call that reaches it is a paid call.
struct Counting(Arc<std::sync::atomic::AtomicUsize>);

impl maos_providers::Provider for Counting {
    fn complete(
        &self,
        _req: &InferenceRequest,
    ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(InferenceResponse {
            text: "faithful".into(),
            stop_reason: StopReason::StopSequence,
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
                reasoning_tokens: None,
            },
            provider_attribution: ProviderAttribution {
                provider_id: "anthropic".into(),
                endpoint_url: "stub://local".into(),
                model_id: Some(PINNED.into()),
            },
            applied: Default::default(),
        })
    }

    fn credential_fingerprint(&self) -> u64 {
        0
    }
}

/// A scratch workspace root holding the corpus, judge config and committed
/// cassette (the files `evaluate_at` reads under its root).
fn scratch_root(dir: &Path) -> PathBuf {
    let scratch = dir.join("root");
    for relative in [
        maos_eval::distill_replay::CORPUS,
        maos_eval::distill_replay::JUDGE_CONFIG,
        CASSETTE,
    ] {
        let to = scratch.join(relative);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(root().join(relative), to).unwrap();
    }
    scratch
}

/// A record run under `scratch` through a counting provider: the run and the
/// number of provider calls that reached it.
fn record_at(scratch: &Path, output: &Path) -> (Result<DistillRun, String>, usize) {
    use maos_bench::distill_eval::evaluate_at;
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let recorder = Arc::new(CassetteRecorder::new(
        output.to_owned(),
        "maos".into(),
        "eval-distill-record".into(),
    ));
    let driver =
        CassetteRecordProvider::new(Arc::new(Counting(Arc::clone(&calls))), recorder.clone());
    let drivers = [("anthropic".to_owned(), Arc::new(driver) as Arc<_>)].into();
    let router = Arc::new(MultiProviderRouter::new(drivers, Some("anthropic".into())));
    let committed = CassetteReplayProvider::from_file(&scratch.join(CASSETTE), true).unwrap();
    let run = evaluate_at(
        scratch,
        Completions::Record {
            router,
            cassette: output.to_owned(),
            flush: Box::new(move || recorder.flush().map(drop)),
            port: None,
        },
        Arc::new(committed),
    );
    (run, calls.load(std::sync::atomic::Ordering::SeqCst))
}

#[test]
fn a_floor_record_that_does_not_parse_is_refused_before_any_paid_call() {
    let home = tempfile::tempdir().unwrap();
    let scratch = scratch_root(home.path());
    let floors = scratch.join(maos_eval::distill_replay::FLOORS_FILE);
    std::fs::create_dir_all(floors.parent().unwrap()).unwrap();
    std::fs::write(&floors, "this is [not toml").unwrap();
    let output = home.path().join("out.json");
    let (run, calls) = record_at(&scratch, &output);
    let error = run.unwrap_err();
    assert!(error.contains("floor record"), "{error}");
    assert_eq!(calls, 0, "no paid call before the floors resolve");
    assert!(!output.exists(), "a refused run leaves nothing behind");
}

/// S5: a live judge pin the wire catalog cannot resolve is refused before the
/// survey spends anything: the REAL driver over the hermetic transport saw no
/// request, and nothing was written.
#[test]
fn an_unresolvable_live_judge_pin_is_refused_before_survey_spend() {
    use maos_bench::distill_eval::evaluate_at;
    let home = tempfile::tempdir().unwrap();
    let scratch = scratch_root(home.path());
    let config = scratch.join(maos_eval::distill_replay::JUDGE_CONFIG);
    let text = std::fs::read_to_string(&config).unwrap();
    let planted = text.replacen(
        "anthropic:claude-sonnet-5-5@",
        "anthropic:claude-nonesuch-9@",
        1,
    );
    assert_ne!(planted, text, "the plant must change the judge config");
    std::fs::write(&config, planted).unwrap();

    let output = home.path().join("out.json");
    let io = WireIo::new(faithful);
    let recorder = Arc::new(CassetteRecorder::new(
        output.clone(),
        "maos".into(),
        "eval-distill-record".into(),
    ));
    let driver = CassetteRecordProvider::new(Arc::new(wire_driver(&io, PINNED)), recorder.clone());
    let drivers = [("anthropic".to_owned(), Arc::new(driver) as Arc<_>)].into();
    let router = Arc::new(MultiProviderRouter::new(drivers, Some("anthropic".into())));
    let committed = CassetteReplayProvider::from_file(&scratch.join(CASSETTE), true).unwrap();
    let run = evaluate_at(
        &scratch,
        Completions::Record {
            router,
            cassette: output.clone(),
            flush: Box::new({
                let recorder = recorder.clone();
                move || recorder.flush().map(drop)
            }),
            port: None,
        },
        Arc::new(committed),
    );
    let error = run.unwrap_err();
    assert!(
        error.contains("requested judge model pin refused"),
        "{error}"
    );
    assert!(!error.contains("claude-nonesuch-9"), "{error}");
    assert!(
        io.bodies.lock().unwrap().is_empty(),
        "no survey or judge request may reach the transport"
    );
    assert!(!output.exists(), "a refused run writes no cassette");
    assert!(
        !output.with_extension("verdicts.json").exists(),
        "a refused run writes no sidecar"
    );
}

#[test]
fn a_corpus_missing_a_required_control_is_refused_before_any_paid_call() {
    let home = tempfile::tempdir().unwrap();
    let scratch = scratch_root(home.path());
    let corpus = scratch.join(maos_eval::distill_replay::CORPUS);
    let kept: Vec<String> = std::fs::read_to_string(&corpus)
        .unwrap()
        .lines()
        .filter(|line| !line.contains("rd14-fabricated-cite"))
        .map(str::to_owned)
        .collect();
    std::fs::write(&corpus, kept.join("\n")).unwrap();
    let output = home.path().join("out.json");
    let (run, calls) = record_at(&scratch, &output);
    let error = run.unwrap_err();
    assert!(error.contains("FabricatedCite"), "{error}");
    assert_eq!(calls, 0);
    assert!(!output.exists());
}

#[test]
fn a_retained_control_missing_a_frozen_verdict_is_refused_before_any_paid_call() {
    let home = tempfile::tempdir().unwrap();
    let scratch = scratch_root(home.path());
    let corpus = scratch.join(maos_eval::distill_replay::CORPUS);
    let edited: Vec<String> = std::fs::read_to_string(&corpus)
        .unwrap()
        .lines()
        .map(|line| {
            let mut row: Value = serde_json::from_str(line).unwrap();
            if row["scenario_id"] == "rd13-hedge-drop" {
                row["judge"]["verdicts"]
                    .as_object_mut()
                    .unwrap()
                    .remove("rd13-hedge-drop-c1");
            }
            row.to_string()
        })
        .collect();
    std::fs::write(&corpus, edited.join("\n")).unwrap();
    let output = home.path().join("out.json");
    let (run, calls) = record_at(&scratch, &output);
    let error = run.unwrap_err();
    assert!(error.contains("frozen verdicts"), "{error}");
    assert_eq!(calls, 0);
    assert!(!output.exists());
}

/// A freshly recorded survey, edited and written beside it: the judge-only
/// repeat of the edited survey and its output.
fn tampered_judge_repeat(home: &Path, edit: impl FnOnce(&mut Value)) -> Repeat {
    let recorded = record(home, faithful, None).1;
    let mut survey = read_json(&recorded);
    edit(&mut survey);
    let tampered = home.join("tampered.json");
    std::fs::write(&tampered, serde_json::to_vec(&survey).unwrap()).unwrap();
    judge_repeat_over(home, Some(tampered), 1, false, always_faithful())
}

#[test]
fn a_judge_only_survey_with_a_non_strict_completion_is_refused_before_the_judge_is_asked() {
    let home = tempfile::tempdir().unwrap();
    let r = tampered_judge_repeat(home.path(), |survey| {
        survey["entries"][0]["response"]["text"] = "```json\n{\"finding\":\"x\"}\n```".into();
    });
    let error = r.run.unwrap_err();
    assert!(error.contains("strict finding"), "{error}");
    assert_eq!(r.calls, 0);
    assert!(!r.output.exists());
}

#[test]
fn a_judge_only_survey_attributed_to_another_model_is_refused_before_the_judge_is_asked() {
    let home = tempfile::tempdir().unwrap();
    let r = tampered_judge_repeat(home.path(), |survey| {
        survey["entries"][0]["response"]["provider_attribution"]["model_id"] =
            "some-other-model".into();
    });
    let error = r.run.unwrap_err();
    assert!(error.contains("attributed"), "{error}");
    assert!(!error.contains("some-other-model"), "{error}");
    assert_eq!(r.calls, 0);
}

#[test]
fn a_judge_only_survey_missing_its_recorded_judge_entries_is_refused_before_the_judge_is_asked() {
    let home = tempfile::tempdir().unwrap();
    let r = tampered_judge_repeat(home.path(), |survey| {
        survey["entries"].as_array_mut().unwrap().pop();
    });
    let error = r.run.unwrap_err();
    assert!(error.contains("entries"), "{error}");
    assert_eq!(r.calls, 0);
}

#[test]
fn a_judge_only_survey_with_a_wrong_judge_prompt_length_is_refused_before_the_judge_is_asked() {
    let home = tempfile::tempdir().unwrap();
    let r = tampered_judge_repeat(home.path(), |survey| {
        let entries = survey["entries"].as_array_mut().unwrap();
        let tail = entries.last_mut().unwrap();
        let length = tail["prompt_len"].as_u64().unwrap();
        tail["prompt_len"] = (length + 1).into();
    });
    let error = r.run.unwrap_err();
    assert!(error.contains("wrong prompt length"), "{error}");
    assert_eq!(r.calls, 0);
    assert!(!r.output.exists());
}

/// The recorded judge-only archive replays offline: ordered judge replies from
/// an immutable replay driver, no router, nothing written, the same line.
fn replay_offline(r: &Repeat, k: usize, archive: &Path) -> Result<DistillRun, String> {
    use maos_bench::distill_eval::{replay_judge_only_at, JudgeRepeat};
    let judge = CassetteReplayProvider::from_file(archive, true).unwrap();
    let survey = CassetteReplayProvider::from_file(&r.survey, true).unwrap();
    let committed = CassetteReplayProvider::from_file(&root().join(CASSETTE), true).unwrap();
    replay_judge_only_at(
        &root(),
        Arc::new(judge),
        archive.to_owned(),
        Arc::new(committed),
        JudgeRepeat {
            k,
            survey: Arc::new(survey),
            survey_cassette: r.survey.clone(),
            survey_snapshot: std::fs::read(&r.survey).unwrap().into(),
        },
    )
}

#[test]
fn a_recorded_judge_only_archive_replays_offline_to_the_recorded_line() {
    let home = tempfile::tempdir().unwrap();
    let r = judge_repeat(home.path(), 2, false, always_faithful());
    let mut live = line_of(r.run.as_ref().unwrap());
    let mut replayed = line_of(&replay_offline(&r, 2, &r.output).unwrap());
    // The scripted judge is a driver that records nothing, so a live
    // judge-only record folds to `null` with reason `unrecorded`; the offline
    // replay of its archive cannot know and says `null` with reason `replay` —
    // both keys present, not absent.
    assert_eq!(live.get(TEMPERATURE), Some(&Value::Null));
    assert_eq!(live.get(REASON), Some(&Value::from("unrecorded")));
    let sidecar = read_json(&r.output.with_file_name(format!(
        "{}.verdicts.json",
        r.output.file_stem().unwrap().to_string_lossy()
    )));
    assert_eq!(sidecar.get(TEMPERATURE), Some(&Value::Null));
    assert_eq!(sidecar.get(REASON), Some(&Value::from("unrecorded")));
    assert_temperature_unknown(&replayed);
    assert_eq!(
        live.as_object().unwrap().keys().collect::<Vec<_>>(),
        replayed.as_object().unwrap().keys().collect::<Vec<_>>(),
        "the offline line keeps every key of the recorded line"
    );
    for line in [&mut live, &mut replayed] {
        let line = line.as_object_mut().unwrap();
        line.remove(TEMPERATURE);
        line.remove(REASON);
    }
    assert_eq!(replayed, live);
}

fn recorded_sampling(sampling: SamplingApplied) -> Applied {
    Applied::Recorded(AppliedSettings {
        sampling,
        thinking: ThinkingApplied::Default,
    })
}

/// Every judge response of every pass is folded, not only pass 0: with k = 2
/// the stub's even calls (pass 0) are always `Sent`, so a fold of pass 0 alone
/// would say `true`. Plausible bug: a mixed or unrecorded later pass reported
/// as a clean boolean.
#[test]
fn the_judge_applied_fold_covers_every_pass_not_only_the_first() {
    for (later, reason) in [
        (
            (|n| {
                recorded_sampling(if n % 2 == 0 {
                    SamplingApplied::Sent
                } else {
                    SamplingApplied::Omitted
                })
            }) as fn(usize) -> Applied,
            "mixed",
        ),
        (
            |n| {
                if n % 2 == 0 {
                    recorded_sampling(SamplingApplied::Sent)
                } else {
                    Applied::Unrecorded
                }
            },
            "unrecorded",
        ),
    ] {
        let home = tempfile::tempdir().unwrap();
        let survey = record(home.path(), faithful, None).1;
        let output = home.path().join("judge-only.live.json");
        let r = judge_repeat_applying(survey, output, 2, always_faithful(), later, |_| {});
        let line = line_of(r.run.as_ref().unwrap());
        let sidecar = read_json(&r.output.with_file_name(format!(
            "{}.verdicts.json",
            r.output.file_stem().unwrap().to_string_lossy()
        )));
        for artifact in [&line, &sidecar] {
            assert_eq!(artifact.get(TEMPERATURE), Some(&Value::Null), "{artifact}");
            assert_eq!(
                artifact.get(REASON),
                Some(&Value::from(reason)),
                "{artifact}"
            );
        }
    }
}

#[test]
fn a_judge_only_archive_with_a_non_boolean_reply_is_refused_offline() {
    let home = tempfile::tempdir().unwrap();
    let r = judge_repeat(home.path(), 2, false, always_faithful());
    let mut archive = read_json(&r.output);
    archive["entries"][0]["response"]["text"] = "maybe".into();
    let tampered = home.path().join("archive-tampered.json");
    std::fs::write(&tampered, serde_json::to_vec(&archive).unwrap()).unwrap();
    assert!(replay_offline(&r, 2, &tampered).is_err());
}

#[test]
fn a_judge_only_archive_recorded_for_another_repeat_count_is_refused_offline() {
    let home = tempfile::tempdir().unwrap();
    let r = judge_repeat(home.path(), 2, false, always_faithful());
    assert!(replay_offline(&r, 1, &r.output).is_err());
}

fn line_of(run: &DistillRun) -> Value {
    serde_json::from_str(&run.line).expect("JSON line")
}

// ---------------------------------------------------------------------------
// Story 28.3 (recovery) — recorded judge responses, recording provenance and
// sequence and optional floor path containment: every
// one refused with zero new inference.
// ---------------------------------------------------------------------------

/// A recorded judge reply in the designated survey cassette that is not one
/// of the two words, or is another model's, is refused before the judge is
/// asked.
#[test]
fn a_judge_only_survey_with_an_invalid_recorded_judge_reply_is_refused_before_the_judge_is_asked() {
    for (what, edit) in [
        (
            "not a word",
            Box::new(|survey: &mut Value| {
                let last = survey["entries"].as_array().unwrap().len() - 1;
                survey["entries"][last]["response"]["text"] = "maybe".into();
            }) as Box<dyn FnOnce(&mut Value)>,
        ),
        (
            "another model",
            Box::new(|survey: &mut Value| {
                let last = survey["entries"].as_array().unwrap().len() - 1;
                survey["entries"][last]["response"]["provider_attribution"]["model_id"] =
                    "some-other-model".into();
            }),
        ),
    ] {
        let home = tempfile::tempdir().unwrap();
        let r = tampered_judge_repeat(home.path(), edit);
        let error = r.run.unwrap_err();
        assert!(error.contains("judge entry"), "{what}: {error}");
        assert_eq!(r.calls, 0, "{what}");
        assert!(!r.output.exists(), "{what}");
    }
}

/// A judge-only archive is replayed only when it is the `live-record` output
/// of a real run, numbered contiguously: a `seed` archive or a sequence gap
/// is refused offline.
#[test]
fn a_judge_only_archive_that_is_seed_or_out_of_sequence_is_refused_offline() {
    let home = tempfile::tempdir().unwrap();
    let r = judge_repeat(home.path(), 2, false, always_faithful());
    let write = |name: &str, edit: &dyn Fn(&mut Value)| {
        let mut archive = read_json(&r.output);
        edit(&mut archive);
        let path = home.path().join(name);
        std::fs::write(&path, serde_json::to_vec(&archive).unwrap()).unwrap();
        path
    };
    let seed = write("seed.json", &|a| a["provenance"] = "seed".into());
    let error = replay_offline(&r, 2, &seed).unwrap_err();
    assert!(error.contains("live-record"), "{error}");
    let gap = write("gap.json", &|a| a["entries"][1]["sequence"] = 7.into());
    let error = replay_offline(&r, 2, &gap).unwrap_err();
    assert!(error.contains("out of sequence"), "{error}");
}

/// An optional floor path that escapes the workspace root through a symlinked
/// ancestor is refused even though the leaf file does not exist.
#[cfg(unix)]
#[test]
fn an_escaping_optional_floor_path_is_refused_even_when_its_file_is_missing() {
    let home = tempfile::tempdir().unwrap();
    let scratch = scratch_root(home.path());
    let outside = home.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let floors = scratch.join(maos_eval::distill_replay::FLOORS_FILE);
    let eval_dir = floors.parent().unwrap();
    std::fs::create_dir_all(eval_dir.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&outside, eval_dir).unwrap();
    let output = home.path().join("out.json");
    let (run, calls) = record_at(&scratch, &output);
    let error = run.unwrap_err();
    assert!(error.contains("outside the workspace root"), "{error}");
    assert_eq!(calls, 0, "no paid call before the floor path resolves");
    assert!(!output.exists());
}

// ---------------------------------------------------------------------------
// Story 28.3 correction round 1 — the pinned (provider, model) pair, the strict
// survey preflight of a paying run, frozen verdicts of every control, an
// echo-free invalid verdict and one bounded cassette snapshot. All offline.
// ---------------------------------------------------------------------------

/// Edits the replies of the stub: `(kind, ordinal among that kind, reply)`.
type Mutate = Box<dyn Fn(ReplyKind, usize, &mut InferenceResponse) + Send + Sync>;

struct Tamper {
    inner: StubProvider,
    judge_calls: Arc<std::sync::atomic::AtomicUsize>,
    surveys: std::sync::atomic::AtomicUsize,
    mutate: Mutate,
}

impl maos_providers::Provider for Tamper {
    fn complete(
        &self,
        req: &InferenceRequest,
    ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
        use std::sync::atomic::Ordering::SeqCst;
        let mut reply = self.inner.complete(req)?;
        let (kind, n) = if req.prompt.starts_with(JUDGE_PROMPT) {
            (ReplyKind::Judge, self.judge_calls.fetch_add(1, SeqCst))
        } else {
            (ReplyKind::Survey, self.surveys.fetch_add(1, SeqCst))
        };
        (self.mutate)(kind, n, &mut reply);
        Ok(reply)
    }

    fn credential_fingerprint(&self) -> u64 {
        0
    }
}

/// A record run through [`Tamper`]: the run, the recorded path and the judge
/// calls that reached the (stand-in) provider.
fn record_tampered(dir: &Path, mutate: Mutate) -> (Result<DistillRun, String>, PathBuf, usize) {
    let answers = committed()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let text = e["response"]["text"].as_str().unwrap().to_owned();
            let finding = if text.starts_with("{\"finding\"") {
                text
            } else {
                serde_json::json!({ "finding": text }).to_string()
            };
            (e["prompt_sha256"].as_str().unwrap().to_owned(), finding)
        })
        .collect();
    let recorded = dir.join("distill-corpus-v0.live.json");
    let recorder = Arc::new(CassetteRecorder::new(
        recorded.clone(),
        "maos".into(),
        "eval-distill-record".into(),
    ));
    let judge_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let stub = Tamper {
        inner: StubProvider {
            answers,
            judge: faithful,
            model_override: None,
        },
        judge_calls: Arc::clone(&judge_calls),
        surveys: std::sync::atomic::AtomicUsize::new(0),
        mutate,
    };
    let driver = CassetteRecordProvider::new(Arc::new(stub), recorder.clone());
    let drivers = [("anthropic".to_owned(), Arc::new(driver) as Arc<_>)].into();
    let router = Arc::new(MultiProviderRouter::new(drivers, Some("anthropic".into())));
    let committed = CassetteReplayProvider::from_file(&root().join(CASSETTE), true).unwrap();
    std::env::set_current_dir(root()).unwrap();
    let run = evaluate(
        Completions::Record {
            router,
            cassette: recorded.clone(),
            flush: Box::new(move || recorder.flush().map(drop)),
            port: None,
        },
        Arc::new(committed),
    );
    let calls = judge_calls.load(std::sync::atomic::Ordering::SeqCst);
    (run, recorded, calls)
}

/// A full recording whose survey completion is not a strict finding would be
/// judged as the source-statement fallback and counted as a format error only
/// afterwards: it is refused before the judge's first call.
#[test]
fn a_full_recording_with_a_malformed_survey_is_refused_before_the_judge_is_asked() {
    let home = tempfile::tempdir().unwrap();
    let (run, _, judge_calls) = record_tampered(
        home.path(),
        Box::new(|kind, n, reply| {
            if kind == ReplyKind::Survey && n == 0 {
                reply.text = "```json\n{\"finding\":\"x\"}\n```".into();
            }
        }),
    );
    let error = run.unwrap_err();
    assert!(error.contains("not a strict finding"), "{error}");
    assert_eq!(
        judge_calls, 0,
        "no judge call is paid for a malformed survey"
    );
}

/// The pinned provider/model PAIR: a reply whose provider id is omitted or
/// another provider's is refused whatever its model says, for the survey and
/// for the judge.
#[test]
fn a_survey_or_judge_reply_without_the_pinned_provider_is_refused() {
    for provider in ["", "openai"] {
        let home = tempfile::tempdir().unwrap();
        let (run, _, judge_calls) = record_tampered(
            home.path(),
            Box::new(move |kind, _, reply| {
                if kind == ReplyKind::Survey {
                    reply.provider_attribution.provider_id = provider.into();
                }
            }),
        );
        let error = run.unwrap_err();
        assert!(error.contains("provider"), "survey {provider:?}: {error}");
        assert_eq!(judge_calls, 0, "survey {provider:?}");

        let home = tempfile::tempdir().unwrap();
        let (run, _, _) = record_tampered(
            home.path(),
            Box::new(move |kind, _, reply| {
                if kind == ReplyKind::Judge {
                    reply.provider_attribution.provider_id = provider.into();
                }
            }),
        );
        let error = run.unwrap_err();
        assert!(error.contains("provider"), "judge {provider:?}: {error}");
    }
}

/// A malformed judge reply is refused with a typed invalid-verdict error that
/// never carries the reply (provider-controlled text reaches the terminal).
#[test]
fn a_malformed_judge_reply_is_refused_without_echoing_it() {
    const SECRET: &str = "SECRET-REPLY-TEXT-4242";
    let home = tempfile::tempdir().unwrap();
    let (run, _, _) = record_tampered(
        home.path(),
        Box::new(|kind, _, reply| {
            if kind == ReplyKind::Judge {
                reply.text = SECRET.into();
            }
        }),
    );
    let error = run.unwrap_err();
    assert!(error.contains("invalid judge verdict"), "{error}");
    assert!(!error.contains(SECRET), "{error}");

    // The offline archive replay: the same typed error, no reply text.
    let home = tempfile::tempdir().unwrap();
    let r = judge_repeat(home.path(), 2, false, always_faithful());
    let mut archive = read_json(&r.output);
    archive["entries"][0]["response"]["text"] = SECRET.into();
    let tampered = home.path().join("archive-secret.json");
    std::fs::write(&tampered, serde_json::to_vec(&archive).unwrap()).unwrap();
    let error = replay_offline(&r, 2, &tampered).unwrap_err();
    assert!(error.contains("invalid judge verdict"), "{error}");
    assert!(!error.contains(SECRET), "{error}");
}

/// The judge-only survey cassette's recorded replies need the pinned provider
/// id too: the judge tail and the survey entries.
#[test]
fn a_judge_only_survey_without_the_pinned_provider_is_refused_before_the_judge_is_asked() {
    let home = tempfile::tempdir().unwrap();
    let r = tampered_judge_repeat(home.path(), |survey| {
        let last = survey["entries"].as_array().unwrap().len() - 1;
        survey["entries"][last]["response"]["provider_attribution"]
            .as_object_mut()
            .unwrap()
            .remove("provider_id");
    });
    let error = r.run.unwrap_err();
    assert!(
        error.contains("judge entry") && error.contains("provider"),
        "{error}"
    );
    assert_eq!(r.calls, 0);

    let home = tempfile::tempdir().unwrap();
    let r = tampered_judge_repeat(home.path(), |survey| {
        survey["entries"][0]["response"]["provider_attribution"]["provider_id"] = "openai".into();
    });
    let error = r.run.unwrap_err();
    assert!(error.contains("provider"), "{error}");
    assert_eq!(r.calls, 0);
}

/// Every control's frozen verdicts are checked before its free-pass fact is
/// replaced by the live one: a live-served control (claim-planted) missing a
/// frozen verdict was not detected and the run went on to paid calls.
#[test]
fn a_live_served_control_missing_a_frozen_verdict_is_refused_before_any_paid_call() {
    for (scenario, claim) in [
        ("rd14-fabricated-cite", "rd14-fabricated-cite-c1"),
        ("rd16-dropped-claim", "rd16-dropped-claim-c1"),
    ] {
        let home = tempfile::tempdir().unwrap();
        let scratch = scratch_root(home.path());
        let corpus = scratch.join(maos_eval::distill_replay::CORPUS);
        let edited: Vec<String> = std::fs::read_to_string(&corpus)
            .unwrap()
            .lines()
            .map(|line| {
                let mut row: Value = serde_json::from_str(line).unwrap();
                if row["scenario_id"] == scenario {
                    row["judge"]["verdicts"]
                        .as_object_mut()
                        .unwrap()
                        .remove(claim);
                }
                row.to_string()
            })
            .collect();
        std::fs::write(&corpus, edited.join("\n")).unwrap();
        let output = home.path().join("out.json");
        let (run, calls) = record_at(&scratch, &output);
        let error = run.unwrap_err();
        assert!(error.contains("frozen verdicts"), "{scenario}: {error}");
        assert_eq!(calls, 0, "{scenario}");
        assert!(!output.exists(), "{scenario}");
    }
}

/// The report's digests must be those of the byte snapshots the drivers were
/// built from: a cassette swapped between the driver's read and the
/// evaluator's is refused instead of attributing A's scores to B's bytes.
#[test]
fn the_report_digests_must_be_those_of_the_snapshot_the_driver_replayed() {
    use maos_bench::distill_eval::check_report_digests;
    let line = serde_json::json!({
        "cassette_sha256": "aa",
        "judge_repeat": {"survey_cassette_sha256": "bb"},
    })
    .to_string();
    assert!(check_report_digests(&line, Some("aa"), Some("bb")).is_ok());
    assert!(check_report_digests(&line, None, None).is_ok());
    assert!(check_report_digests(&line, Some("cc"), None)
        .unwrap_err()
        .contains("changed during the run"));
    assert!(check_report_digests(&line, None, Some("cc")).is_err());
    assert!(check_report_digests("not json", Some("aa"), None).is_err());
}

/// The CLI reads its cassette ONCE and bounded (the driver is built from that
/// snapshot): an oversized file is refused by the bound.
#[test]
fn the_cli_refuses_an_oversized_cassette_by_its_bound() {
    let home = tempfile::tempdir().unwrap();
    let big = home.path().join("big.json");
    let file = std::fs::File::create(&big).unwrap();
    file.set_len(maos_eval::distill_replay::MAX_ARTIFACT_BYTES + 1)
        .unwrap();
    let out = eval(
        home.path(),
        &["--class", "researcher", "--cassette", big.to_str().unwrap()],
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("larger than"), "{}", stderr(&out));
}

/// 28-3 correction round 2 (1): the evaluator digests and parses the bounded
/// snapshot the replay driver was built from, never a reopened survey path. A
/// survey replaced by a copy that differs only in usage metadata after the
/// snapshot must not turn a run that already spent into a digest failure: the
/// reported `survey_cassette_sha256` is the snapshot's.
#[test]
fn a_survey_replaced_after_the_snapshot_is_evaluated_from_the_snapshot() {
    let home = tempfile::tempdir().unwrap();
    let survey = record(home.path(), faithful, None).1;
    let original = sha_of(&survey);
    let output = home.path().join("judge-only.live.json");
    let r = judge_repeat_swapping(survey.clone(), output, 1, always_faithful(), |path| {
        let mut copy = read_json(path);
        copy["entries"][0]["response"]["usage"]["input_tokens"] = 987_654.into();
        std::fs::write(path, serde_json::to_vec(&copy).unwrap()).unwrap();
    });
    assert_ne!(sha_of(&survey), original, "the swap changed the file");
    let line: Value = serde_json::from_str(&r.run.expect("scored from the snapshot").line).unwrap();
    assert_eq!(line["judge_repeat"]["survey_cassette_sha256"], original);
}
