#![forbid(unsafe_code)]

//! Story 5.5b AC1 — OpenAI provider round-trip integration test.
//!
//! Validates the OpenAI driver against fixture JSON files.

use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{
    Effort, InferenceOptions, InferenceRequest, InferenceResponse, ProviderAttribution,
    ReasoningIntent, StopReason, TokenUsage, Unsatisfiable,
};
use maos_domain::ports::io_subsystem::{HttpExchange, IoError};
use maos_domain::ports::{IoSubsystemPort, SecretKey, SecretStore};
use maos_providers::openai::OpenAiProvider;
use maos_providers::{Provider, ProviderError};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

struct MockTransport(Vec<u8>);

impl maos_domain::ports::IoSubsystemPort for MockTransport {
    fn http_get(&self, _url: &str) -> Result<Vec<u8>, maos_domain::ports::io_subsystem::IoError> {
        unimplemented!()
    }
    fn http_post(
        &self,
        _url: &str,
        _body: &[u8],
        _headers: &[(&str, &str)],
    ) -> Result<Vec<u8>, maos_domain::ports::io_subsystem::IoError> {
        Ok(self.0.clone())
    }
}

fn sample_request() -> InferenceRequest {
    InferenceRequest::new(
        1,
        CapabilityToken::new(TokenId::ZERO, 1, 0, [0u8; 64]),
        "Hello, world!".into(),
        InferenceOptions::default(),
        None,
        vec![],
    )
}

#[test]
fn openai_round_trip_with_fixture_response() {
    let fixture_bytes = std::fs::read("tests/fixtures/openai_success_response.json").unwrap();
    let transport = std::sync::Arc::new(MockTransport(fixture_bytes));
    let provider = OpenAiProvider::with_api_key(
        transport,
        "https://api.openai.com".into(),
        "gpt-4o-mini".into(),
        "fake-key".into(),
    )
    .unwrap();
    let resp = provider.complete(&sample_request()).unwrap();
    assert_eq!(resp.text, "Greetings from OpenAI!");
    assert!(matches!(resp.stop_reason, StopReason::StopSequence));
    assert_eq!(resp.usage.input_tokens, 5);
    assert_eq!(resp.usage.output_tokens, 8);
    assert_eq!(resp.provider_attribution.provider_id, "openai");
}

#[test]
fn openai_round_trip_with_max_tokens_fixture() {
    let fixture_bytes = std::fs::read("tests/fixtures/openai_max_tokens_response.json").unwrap();
    let transport = std::sync::Arc::new(MockTransport(fixture_bytes));
    let provider = OpenAiProvider::with_api_key(
        transport,
        "https://api.openai.com".into(),
        "gpt-4o-mini".into(),
        "fake-key".into(),
    )
    .unwrap();
    let resp = provider.complete(&sample_request()).unwrap();
    assert!(matches!(resp.stop_reason, StopReason::MaxTokens));
    assert_eq!(resp.usage.input_tokens, 2);
    assert_eq!(resp.usage.output_tokens, 10);
}

#[test]
fn openai_round_trip_with_error_fixture() {
    let fixture_bytes = std::fs::read("tests/fixtures/openai_error_response.json").unwrap();
    let transport = std::sync::Arc::new(MockTransport(fixture_bytes));
    let provider = OpenAiProvider::with_api_key(
        transport,
        "https://api.openai.com".into(),
        "gpt-4o-mini".into(),
        "fake-key".into(),
    )
    .unwrap();
    let result = provider.complete(&sample_request());
    assert!(
        result.is_err(),
        "error fixture should produce a ProviderError"
    );
}

const ENDPOINT: &str = "https://test.invalid";
const KEY: &str = "openai-secret-key";
const PROMPT: &str = "Answer with one word.";

/// One POST as the transport saw it.
#[derive(Clone, Default)]
struct Sent {
    url: String,
    body: Vec<u8>,
    headers: Vec<(String, String)>,
}

/// Answers every POST with a fixed status and body, counting calls and keeping
/// the last request.
struct Counting {
    calls: AtomicUsize,
    sent: Mutex<Sent>,
    status: u16,
    reply: Vec<u8>,
}

impl Counting {
    fn new(status: u16, reply: Vec<u8>) -> Arc<Self> {
        Arc::new(Self {
            calls: AtomicUsize::new(0),
            sent: Mutex::default(),
            status,
            reply,
        })
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn sent(&self) -> Sent {
        self.sent.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl IoSubsystemPort for Counting {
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
        headers: &[(&str, &str)],
        _: &str,
    ) -> Result<HttpExchange, IoError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        *self.sent.lock().unwrap_or_else(|e| e.into_inner()) = Sent {
            url: url.into(),
            body: body.to_vec(),
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        };
        Ok(HttpExchange {
            status: self.status,
            body: self.reply.clone(),
            header: None,
        })
    }
}

struct Store(SecretKey, String);

impl SecretStore for Store {
    fn get(&self, key: SecretKey) -> Result<Option<String>, maos_domain::ports::SecretStoreError> {
        assert_eq!(key, self.0);
        Ok(Some(self.1.clone()))
    }
    fn put(&self, _: SecretKey, _: &str) -> Result<(), maos_domain::ports::SecretStoreError> {
        panic!("unexpected put")
    }
    fn delete(
        &self,
        _: SecretKey,
    ) -> Result<maos_domain::ports::SecretDeleteStatus, maos_domain::ports::SecretStoreError> {
        panic!("unexpected delete")
    }
    fn is_healthy(&self) -> bool {
        true
    }
}

fn request(
    model: Option<&str>,
    max_tokens: u32,
    temperature: Option<f32>,
    effort: Option<Effort>,
    if_unsatisfiable: Unsatisfiable,
) -> InferenceRequest {
    InferenceRequest::new(
        1,
        CapabilityToken::new(TokenId::ZERO, 1, 0, [0; 64]),
        PROMPT.into(),
        InferenceOptions {
            max_tokens,
            temperature,
            model_id: model.map(str::to_owned),
        },
        None,
        vec![],
    )
    .with_reasoning(ReasoningIntent {
        effort,
        if_unsatisfiable,
    })
}

fn driver(provider: &str, model: &str, io: Arc<dyn IoSubsystemPort>) -> OpenAiProvider {
    match provider {
        "kimi" => OpenAiProvider::compatible(
            "kimi",
            SecretKey::KimiApiKey,
            io,
            ENDPOINT.into(),
            model.into(),
            Some(Arc::new(Store(
                SecretKey::KimiApiKey,
                "kimi-secret-key".into(),
            ))),
        ),
        _ => OpenAiProvider::with_api_key(io, ENDPOINT.into(), model.into(), KEY.into()),
    }
    .expect("driver")
}

fn chat_reply(model: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "model": model,
        "choices": [{ "message": { "content": "ok" }, "finish_reason": "stop" }],
        "usage": { "prompt_tokens": 5, "completion_tokens": 8 }
    }))
    .expect("reply")
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A golden row: provider, model, temperature label, effort label, cap, path,
/// body.
struct Row<'a> {
    provider: &'a str,
    model: &'a str,
    temperature: &'a str,
    effort: &'a str,
    cap: u32,
    path: &'a str,
    body: &'a str,
}

fn rows(text: &str) -> Vec<Row<'_>> {
    text.lines()
        .skip(1)
        .map(|line| {
            let mut parts = line.splitn(7, '\t');
            let mut next = || parts.next().expect("seven columns");
            Row {
                provider: next(),
                model: next(),
                temperature: next(),
                effort: next(),
                cap: next().parse().expect("cap"),
                path: next(),
                body: next(),
            }
        })
        .collect()
}

fn case_temperature(label: &str) -> Option<f32> {
    match label {
        "none" => None,
        other => Some(other.parse().expect("temperature")),
    }
}

fn case_effort(label: &str) -> Option<Effort> {
    match label {
        "default" => None,
        "off" => Some(Effort::Off),
        "high" => Some(Effort::High),
        other => panic!("effort label {other}"),
    }
}

const BEFORE: &str = "tests/fixtures/openai_wire_before_33_1.txt";

/// SHA-256 of the before-cutover golden file exactly as committed (header
/// included).
const BEFORE_SHA256: &str = "73ca1a4af17dc6dd2794f506a621ef86293730a387c6660c9a2449a2129cb26f";

/// The before goldens are the bytes captured on the unchanged driver: held to
/// their committed digest, each row equals the shape the old driver built (for
/// every model, including the Sol ids whose old builder no longer serves them),
/// and the models that keep Chat are sent exactly those bytes by the live
/// driver.
#[test]
fn responses_prior_bodies_are_pinned() {
    let bytes = std::fs::read(BEFORE).expect("before goldens");
    assert_eq!(sha256_hex(&bytes), BEFORE_SHA256, "a before golden changed");
    let text = String::from_utf8(bytes).expect("utf-8");
    let header = text.lines().next().expect("header");
    assert!(header.contains("capture revision 405d5384ea15294321e3332b16567d4654b03d62"));
    let all = rows(&text);
    assert_eq!(all.len(), 162);
    let mut live = 0usize;
    for row in &all {
        let temperature = case_temperature(row.temperature);
        let kimi = row.provider == "kimi";
        let mut old = serde_json::json!({
            "messages": [{ "role": "user", "content": PROMPT }],
            "model": row.model,
        });
        if kimi {
            old["max_completion_tokens"] = serde_json::json!(row.cap);
            if row.effort == "high" {
                old["reasoning_effort"] = serde_json::json!("high");
            }
        } else {
            old["max_tokens"] = serde_json::json!(row.cap);
            if let Some(t) = temperature {
                old["temperature"] = serde_json::json!(t);
            }
        }
        assert_eq!(row.path, "/v1/chat/completions", "{}", row.model);
        assert_eq!(
            row.body,
            old.to_string(),
            "{} {:?}",
            row.model,
            row.temperature
        );

        if row.model.ends_with("-sol") {
            continue;
        }
        let transport = Counting::new(200, chat_reply(row.model));
        let req = request(
            None,
            row.cap,
            temperature,
            case_effort(row.effort),
            Unsatisfiable::DegradeAndRecord,
        );
        driver(row.provider, row.model, transport.clone())
            .complete(&req)
            .expect("served");
        assert_eq!(transport.calls(), 1, "{}", row.model);
        let sent = transport.sent();
        assert_eq!(sent.url, format!("{ENDPOINT}{}", row.path));
        assert_eq!(
            String::from_utf8(sent.body).expect("utf-8"),
            row.body,
            "{} {} {} {}: the Chat body changed",
            row.model,
            row.temperature,
            row.effort,
            row.cap
        );
        live += 1;
    }
    assert_eq!(live, 81);
}
