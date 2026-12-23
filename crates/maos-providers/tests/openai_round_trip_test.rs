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
        maos_domain::outbound::fixture::policed(transport),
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
        maos_domain::outbound::fixture::policed(transport),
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
        maos_domain::outbound::fixture::policed(transport),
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
            maos_domain::outbound::fixture::policed(io),
            ENDPOINT.into(),
            model.into(),
            Some(Arc::new(Store(
                SecretKey::KimiApiKey,
                "kimi-secret-key".into(),
            ))),
        ),
        _ => OpenAiProvider::with_api_key(
            maos_domain::outbound::fixture::policed(io),
            ENDPOINT.into(),
            model.into(),
            KEY.into(),
        ),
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
        old.sort_all_objects();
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

const SOL: [&str; 3] = ["gpt-5.6-sol", "gpt-6-sol", "gpt-6.1-sol"];
/// Every id the driver sends through Responses.
const RESPONSES_IDS: [&str; 4] = ["gpt-5.6-sol", "gpt-6-sol", "gpt-6.1-sol", "gpt-6-luna"];
const AFTER: &str = "tests/fixtures/openai_wire_after_33_1.txt";

/// A completed Responses reply: a reasoning item, then the answer.
fn completed(model: &str, id: &str, text: &str) -> serde_json::Value {
    serde_json::json!({
        "id": id,
        "model": model,
        "status": "completed",
        "output": [
            { "type": "reasoning", "summary": [] },
            { "type": "message", "role": "assistant",
              "content": [{ "type": "output_text", "text": text }] }
        ],
        "usage": {
            "input_tokens": 11,
            "output_tokens": 30,
            "output_tokens_details": { "reasoning_tokens": 20 }
        }
    })
}

fn bytes(value: &serde_json::Value) -> Vec<u8> {
    serde_json::to_vec(value).expect("reply")
}

/// The Responses body the stated delta makes of a Chat body: the one prompt as
/// `input`, the cap as `max_output_tokens`, no sampling, `store:false`, and
/// the effort the model takes, spelled as on the wire.
fn responses_body_of(chat: &str, effort: Option<&str>) -> String {
    let before: serde_json::Value = serde_json::from_str(chat).expect("body");
    let mut body = serde_json::json!({
        "input": before["messages"][0]["content"],
        "max_output_tokens": before["max_tokens"],
        "model": before["model"],
        "store": false,
    });
    if let Some(level) = effort {
        body["reasoning"] = serde_json::json!({ "effort": level });
    }
    body.sort_all_objects();
    body.to_string()
}

fn sol_effort(model: &str, label: &str) -> Option<&'static str> {
    match label {
        "high" => Some("high"),
        "off" if model != "gpt-6.1-sol" => Some("none"),
        _ => None,
    }
}

/// The after file is the before file with the Responses delta applied and
/// nothing else; the live driver sends exactly those bytes to the Responses
/// path for each Sol row over exactly one POST, on both completion paths, and a
/// cap under 16 is refused with no request. Rows of every other model have no
/// after line and keep their before bytes (see `responses_prior_bodies_are_pinned`).
#[test]
fn responses_store_false_after_bytes_follow_the_stated_delta() {
    let before = std::fs::read_to_string(BEFORE).expect("before goldens");
    let after = std::fs::read_to_string(AFTER).expect("after goldens");
    let mut expected = after.lines();
    let header = expected.next().expect("header");
    assert!(
        header.contains(BEFORE_SHA256),
        "the after file names its source"
    );
    let (mut sent_cases, mut refused_cases) = (0usize, 0usize);
    for row in rows(&before) {
        if !SOL.contains(&row.model) {
            continue;
        }
        let req = |slot: bool| {
            let req = request(
                None,
                row.cap,
                case_temperature(row.temperature),
                case_effort(row.effort),
                Unsatisfiable::DegradeAndRecord,
            );
            if slot {
                req.with_model_observation(Arc::default())
            } else {
                req
            }
        };
        if row.cap < 16 {
            for path in [
                "complete",
                "check_intent",
                "check_recording",
                "complete_recorded",
            ] {
                let transport = Counting::new(200, bytes(&completed(row.model, "resp-a", "ok")));
                let provider = driver("openai", row.model, transport.clone());
                let refused = match path {
                    "complete" => provider.complete(&req(false)).map(drop),
                    "check_intent" => provider.check_intent(&req(false)),
                    "check_recording" => provider.check_recording(&req(false)),
                    _ => provider.complete_recorded(&req(false)).map(drop),
                };
                assert!(
                    matches!(refused, Err(ProviderError::Serde(_))),
                    "{} cap {} {path}: {refused:?}",
                    row.model,
                    row.cap
                );
                assert_eq!(transport.calls(), 0, "{path} reached the transport");
            }
            refused_cases += 1;
            continue;
        }
        let derived = [
            row.provider,
            row.model,
            row.temperature,
            row.effort,
            &row.cap.to_string(),
            "/v1/responses",
            &responses_body_of(row.body, sol_effort(row.model, row.effort)),
        ]
        .join("\t");
        assert_eq!(expected.next(), Some(derived.as_str()), "{}", row.model);
        for recorded in [false, true] {
            let transport = Counting::new(200, bytes(&completed(row.model, "resp-a", "ok")));
            let provider = driver("openai", row.model, transport.clone());
            if recorded {
                provider.complete_recorded(&req(false)).expect("recorded");
            } else {
                provider.complete(&req(true)).expect("served");
            }
            assert_eq!(transport.calls(), 1, "{}", row.model);
            let sent = transport.sent();
            let live = [
                row.provider,
                row.model,
                row.temperature,
                row.effort,
                &row.cap.to_string(),
                sent.url.strip_prefix(ENDPOINT).expect("endpoint"),
                &String::from_utf8(sent.body).expect("utf-8"),
            ]
            .join("\t");
            assert_eq!(live, derived, "recorded={recorded}");
        }
        sent_cases += 1;
    }
    assert_eq!(expected.next(), None, "the after file has extra lines");
    assert_eq!((sent_cases, refused_cases), (54, 27));
}

fn applied_of(
    slot: &Arc<std::sync::OnceLock<maos_domain::ports::inference::ModelObservation>>,
) -> maos_domain::ports::inference::AppliedParams {
    match &slot.get().expect("published").applied {
        maos_domain::ports::inference::Applied::Recorded(params) => params.clone(),
        other => panic!("not recorded: {other:?}"),
    }
}

/// An effort is sent as asked or recorded as not carried; it is never mapped
/// to a neighbor. `none` is the wire spelling of an explicit off and exists on
/// 5.6 and 6 only. Under `Refuse` an unrepresentable effort is refused before
/// the wire by every entry point.
#[test]
fn responses_store_false_effort_is_exact_per_version() {
    use maos_domain::ports::inference::{Degradation, ThinkingApplied};
    let efforts = [
        Effort::Off,
        Effort::Minimal,
        Effort::Low,
        Effort::Medium,
        Effort::High,
        Effort::XHigh,
        Effort::Max,
    ];
    let (mut sent, mut refused) = (0usize, 0usize);
    for (model, has_none) in [
        ("gpt-5.6-sol", true),
        ("gpt-6-sol", true),
        ("gpt-6.1-sol", false),
        ("gpt-6-luna", true),
    ] {
        for effort in efforts {
            let wire = match effort {
                Effort::Off => "none",
                other => other.as_str(),
            };
            let carried = wire != "minimal" && (wire != "none" || has_none);
            let asked =
                |if_unsatisfiable| request(None, 64, Some(0.25), Some(effort), if_unsatisfiable);

            let transport = Counting::new(200, bytes(&completed(model, "resp-a", "ok")));
            let slot = Arc::default();
            driver("openai", model, transport.clone())
                .complete(
                    &asked(Unsatisfiable::DegradeAndRecord)
                        .with_model_observation(Arc::clone(&slot)),
                )
                .expect("served");
            assert_eq!(transport.calls(), 1);
            let body: serde_json::Value =
                serde_json::from_slice(&transport.sent().body).expect("json");
            let applied = applied_of(&slot);
            let mut degradations = Vec::new();
            if carried {
                assert_eq!(
                    body["reasoning"],
                    serde_json::json!({ "effort": wire }),
                    "{model} {wire}"
                );
                assert_eq!(applied.effort, Some(effort));
                assert_eq!(
                    applied.thinking,
                    if effort == Effort::Off {
                        ThinkingApplied::Off
                    } else {
                        ThinkingApplied::On
                    }
                );
            } else {
                assert!(
                    body.get("reasoning").is_none(),
                    "{model} {wire}: a neighbor was sent"
                );
                assert_eq!(applied.effort, None);
                assert_eq!(applied.thinking, ThinkingApplied::On);
                degradations.push(if effort == Effort::Off {
                    Degradation::ThinkingOffUnavailable
                } else {
                    Degradation::EffortNotCarried
                });
            }
            degradations.push(Degradation::SamplingNotSent);
            assert_eq!(applied.degradations, degradations, "{model} {wire}");
            assert!(body.get("temperature").is_none() && body.get("top_p").is_none());
            assert!(!applied.greedy_applied);
            assert_eq!(applied.wire_output_cap, 64);
            assert_eq!(applied.profile_source, "xtask/model-profiles.toml");
            assert_eq!(applied.profile_verified.as_deref(), Some("2026-12-18"));
            assert_eq!(applied.model, model);
            sent += 1;

            // Sampling is refused under `Refuse` whatever the effort, so the
            // effort is asked without a temperature to isolate its own refusal.
            let strict = request(None, 64, None, Some(effort), Unsatisfiable::Refuse);
            let transport = Counting::new(200, bytes(&completed(model, "resp-a", "ok")));
            let provider = driver("openai", model, transport.clone());
            let results = [
                provider.complete(&strict).map(drop),
                provider.check_intent(&strict),
                provider.check_recording(&strict),
                provider.complete_recorded(&strict).map(drop),
            ];
            if carried {
                assert!(
                    results.iter().all(Result::is_ok),
                    "{model} {wire}: {results:?}"
                );
                assert_eq!(transport.calls(), 2);
            } else {
                let name = if effort == Effort::Off {
                    "thinking_off_unavailable"
                } else {
                    "effort_not_carried"
                };
                for result in results {
                    let Err(ProviderError::Serde(message)) = result else {
                        panic!("{model} {wire}: not refused");
                    };
                    assert!(message.contains(name), "{message}");
                    assert!(
                        !message.contains(model) && !message.contains(PROMPT),
                        "{message}"
                    );
                }
                assert_eq!(transport.calls(), 0, "{model} {wire} reached the transport");
                refused += 1;
            }
        }
    }
    assert_eq!((sent, refused), (28, 5));
}

/// No sampling parameter is ever sent, whatever the temperature and effort;
/// the asked value is recorded as not sent, or refused before the wire under
/// `Refuse`. Nothing to degrade when none was asked.
#[test]
fn responses_store_false_sampling_is_never_sent() {
    use maos_domain::ports::inference::Degradation;
    for model in RESPONSES_IDS {
        for temperature in [None, Some(0.0), Some(0.25), Some(1.0)] {
            for effort in [None, Some(Effort::Off), Some(Effort::High)] {
                let transport = Counting::new(200, bytes(&completed(model, "resp-a", "ok")));
                let slot = Arc::default();
                let relaxed = request(
                    None,
                    64,
                    temperature,
                    effort,
                    Unsatisfiable::DegradeAndRecord,
                )
                .with_model_observation(Arc::clone(&slot));
                driver("openai", model, transport.clone())
                    .complete(&relaxed)
                    .expect("served");
                let body: serde_json::Value =
                    serde_json::from_slice(&transport.sent().body).expect("json");
                for key in ["temperature", "top_p", "top_logprobs"] {
                    assert!(body.get(key).is_none(), "{model}: {key} was sent");
                }
                let applied = applied_of(&slot);
                assert_eq!(
                    applied.degradations.contains(&Degradation::SamplingNotSent),
                    temperature.is_some(),
                    "{model} {temperature:?}"
                );
                assert!(!applied.greedy_applied, "an omitted 0.0 is not greedy");

                let strict = request(None, 64, temperature, None, Unsatisfiable::Refuse);
                let transport = Counting::new(200, bytes(&completed(model, "resp-a", "ok")));
                let provider = driver("openai", model, transport.clone());
                let results = [
                    provider.complete(&strict).map(drop),
                    provider.check_intent(&strict),
                    provider.check_recording(&strict),
                    provider.complete_recorded(&strict).map(drop),
                ];
                if temperature.is_some() {
                    for result in results {
                        let Err(ProviderError::Serde(message)) = result else {
                            panic!("{model}: sampling must be refused");
                        };
                        assert!(message.contains("sampling_not_sent"), "{message}");
                        assert!(!message.contains(model), "{message}");
                    }
                    assert_eq!(transport.calls(), 0);
                } else {
                    assert!(results.iter().all(Result::is_ok));
                    assert_eq!(transport.calls(), 2);
                }
            }
        }
    }
}

/// The reference minimum is 16: 15 is refused by every entry point before the
/// wire, never raised, and 16 is sent as it is; the same holds under `Refuse`.
#[test]
fn responses_store_false_cap_boundary() {
    for model in RESPONSES_IDS {
        for if_unsatisfiable in [Unsatisfiable::DegradeAndRecord, Unsatisfiable::Refuse] {
            let transport = Counting::new(200, bytes(&completed(model, "resp-a", "ok")));
            let provider = driver("openai", model, transport.clone());
            let low = request(None, 15, None, None, if_unsatisfiable);
            let results = [
                provider.complete(&low).map(drop),
                provider.check_intent(&low),
                provider.check_recording(&low),
                provider.complete_recorded(&low).map(drop),
            ];
            for result in results {
                let Err(ProviderError::Serde(message)) = result else {
                    panic!("{model}: cap 15 must be refused");
                };
                assert!(
                    !message.contains(model) && !message.contains(PROMPT),
                    "{message}"
                );
            }
            assert_eq!(transport.calls(), 0, "{model}: cap 15 reached the wire");
            provider
                .complete(&request(None, 16, None, None, if_unsatisfiable))
                .expect("cap 16");
            let body: serde_json::Value =
                serde_json::from_slice(&transport.sent().body).expect("json");
            assert_eq!(body["max_output_tokens"], 16);
        }
    }
}

/// A Sol version the profile does not select, or a spelling of one it does,
/// is neither sent through Responses nor promoted to Chat: every entry point
/// refuses it before the wire, for a pinned and for a configured model.
#[test]
fn responses_store_false_unselected_sol_ids_are_refused_before_the_wire() {
    let ids = [
        "gpt-6.2-sol",
        "gpt-7-sol",
        "gpt-6.0-sol",
        "gpt-5.6.0-sol",
        "gpt-5.5-sol",
        "gpt-5.7-sol",
        "gpt-06-sol",
    ];
    for id in ids {
        let transport = Counting::new(200, bytes(&completed(id, "resp-a", "ok")));
        let provider = driver("openai", "gpt-4o-mini", transport.clone());
        let pinned = request(Some(id), 64, None, None, Unsatisfiable::DegradeAndRecord);
        let results = [
            provider.complete(&pinned).map(drop),
            provider.check_intent(&pinned),
            provider.check_recording(&pinned),
            provider.complete_recorded(&pinned).map(drop),
        ];
        for result in results {
            assert!(
                matches!(result, Err(ProviderError::ModelPinRefused)),
                "{id}: {result:?}"
            );
        }
        let configured = driver("openai", id, transport.clone());
        let unpinned = request(None, 64, None, None, Unsatisfiable::DegradeAndRecord);
        for result in [
            configured.complete(&unpinned).map(drop),
            configured.check_intent(&unpinned),
            configured.check_recording(&unpinned),
            configured.complete_recorded(&unpinned).map(drop),
        ] {
            assert!(
                matches!(result, Err(ProviderError::Unconfigured)),
                "{id}: {result:?}"
            );
        }
        assert_eq!(transport.calls(), 0, "{id} reached the wire");
    }
}

/// A credential that equals a model id is refused as a pin by every entry
/// point before the wire, with no id or credential in the refusal, for a
/// selected Sol id and for one the profile does not select.
#[test]
fn responses_store_false_credential_equal_to_a_model_id_is_refused_first() {
    for model in ["gpt-5.6-sol", "gpt-6.2-sol", "gpt-6-luna"] {
        let transport = Counting::new(200, bytes(&completed(model, "resp-a", "ok")));
        let provider = OpenAiProvider::with_api_key(
            maos_domain::outbound::fixture::policed(transport.clone()),
            ENDPOINT.into(),
            "gpt-4o-mini".into(),
            model.into(),
        )
        .expect("driver");
        let pinned = request(Some(model), 64, None, None, Unsatisfiable::DegradeAndRecord);
        let results = [
            provider.complete(&pinned).map(drop),
            provider.check_intent(&pinned),
            provider.check_recording(&pinned),
            provider.complete_recorded(&pinned).map(drop),
        ];
        for result in results {
            let error = result.expect_err("refused");
            assert!(matches!(error, ProviderError::ModelPinRefused), "{error:?}");
            assert!(!format!("{error} {error:?}").contains(model));
        }
        assert_eq!(transport.calls(), 0);
    }
}

/// One POST per request to the Responses path under the configured endpoint,
/// bearer credential in the header only.
#[test]
fn responses_store_false_request_shape() {
    for model in RESPONSES_IDS {
        let transport = Counting::new(200, bytes(&completed(model, "resp-a", "ok")));
        let provider = OpenAiProvider::with_api_key(
            maos_domain::outbound::fixture::policed(transport.clone()),
            "https://gateway.invalid/openai".into(),
            model.into(),
            KEY.into(),
        )
        .expect("driver");
        let response = provider
            .complete(&request(
                None,
                64,
                None,
                None,
                Unsatisfiable::DegradeAndRecord,
            ))
            .expect("served");
        assert_eq!(response.text, "ok");
        assert_eq!(transport.calls(), 1);
        let sent = transport.sent();
        assert_eq!(sent.url, "https://gateway.invalid/openai/v1/responses");
        assert!(sent
            .headers
            .contains(&("Authorization".into(), format!("Bearer {KEY}"))));
        assert!(!sent.url.contains(KEY));
        assert!(!String::from_utf8(sent.body).expect("utf-8").contains(KEY));
    }
}

fn incomplete(
    model: &str,
    output: serde_json::Value,
    usage: serde_json::Value,
) -> serde_json::Value {
    let mut reply = serde_json::json!({
        "id": "resp-cut",
        "model": model,
        "status": "incomplete",
        "incomplete_details": { "reason": "max_output_tokens" },
        "usage": usage,
    });
    if !output.is_null() {
        reply["output"] = output;
    }
    reply
}

fn usage(input: u64, output: u64, reasoning: Option<u64>) -> serde_json::Value {
    let mut usage = serde_json::json!({ "input_tokens": input, "output_tokens": output });
    if let Some(reasoning) = reasoning {
        usage["output_tokens_details"] = serde_json::json!({ "reasoning_tokens": reasoning });
    }
    usage
}

fn message(text: &str) -> serde_json::Value {
    serde_json::json!({ "type": "message", "role": "assistant",
        "content": [{ "type": "output_text", "text": text }] })
}

/// What a driver returns for one reply on both completion paths: the outcome of
/// `complete` with the reasoning tokens it published, and of `complete_recorded`.
fn answers(
    model: &str,
    reply: &serde_json::Value,
) -> (
    Result<InferenceResponse, ProviderError>,
    Option<u32>,
    Result<InferenceResponse, ProviderError>,
) {
    let transport = Counting::new(200, bytes(reply));
    let provider = driver("openai", model, transport.clone());
    let slot = Arc::default();
    let live = provider.complete(
        &request(None, 64, None, None, Unsatisfiable::DegradeAndRecord)
            .with_model_observation(Arc::clone(&slot)),
    );
    let reasoning = slot.get().and_then(
        |observation: &maos_domain::ports::inference::ModelObservation| {
            observation.reasoning_tokens
        },
    );
    let recorded = provider
        .complete_recorded(&request(
            None,
            64,
            None,
            None,
            Unsatisfiable::DegradeAndRecord,
        ))
        .map(|recorded| recorded.response);
    (live, reasoning, recorded)
}

/// Cap exhaustion returns what was produced, with its exact inclusive usage:
/// partial text, or none, whichever way the reply spells an empty answer, and
/// with the items in any order. Reasoning content is never returned and its
/// token count is carried once, inside the output total.
#[test]
fn responses_incomplete_keeps_usage_and_partial_or_empty_text() {
    let secret = serde_json::json!({ "type": "reasoning", "summary": [{ "type": "summary_text", "text": "REASONING-MARKER" }],
        "encrypted_content": "ENCRYPTED-MARKER" });
    let cases: [(&str, serde_json::Value, &str); 8] = [
        (
            "partial after reasoning",
            serde_json::json!([secret.clone(), message("Hel")]),
            "Hel",
        ),
        (
            "partial before reasoning",
            serde_json::json!([message("Hel"), secret.clone()]),
            "Hel",
        ),
        (
            "two text parts",
            serde_json::json!([{ "type": "message", "content": [
            { "type": "output_text", "text": "Hel" }, { "type": "output_text", "text": "lo" }] }]),
            "Hello",
        ),
        ("reasoning only", serde_json::json!([secret.clone()]), ""),
        ("empty output", serde_json::json!([]), ""),
        ("absent output", serde_json::Value::Null, ""),
        (
            "message with no content",
            serde_json::json!([{ "type": "message", "role": "assistant" }]),
            "",
        ),
        (
            "message with empty content",
            serde_json::json!([{ "type": "message", "content": [] }]),
            "",
        ),
    ];
    for model in RESPONSES_IDS {
        for (name, output, text) in &cases {
            let reply = incomplete(model, output.clone(), usage(9, 64, Some(60)));
            let (live, reasoning, recorded) = answers(model, &reply);
            for response in [live.expect(name), recorded.expect(name)] {
                assert_eq!(&response.text, text, "{name}");
                assert_eq!(response.stop_reason, StopReason::MaxTokens, "{name}");
                assert_eq!(
                    (response.usage.input_tokens, response.usage.output_tokens),
                    (9, 64),
                    "{name}"
                );
                assert_eq!(
                    response.incomplete().map(|c| c.has_text),
                    Some(!text.is_empty())
                );
                assert!(!response.text.contains("MARKER"));
            }
            assert_eq!(reasoning, Some(60), "{name}: carried, not added");
        }
    }
    // A completed reply is the same shape with a natural stop.
    let (live, reasoning, _) = answers("gpt-6-sol", &completed("gpt-6-sol", "resp-a", "Hello"));
    let live = live.expect("completed");
    assert_eq!(live.stop_reason, StopReason::StopSequence);
    assert_eq!(
        (live.usage.input_tokens, live.usage.output_tokens),
        (11, 30)
    );
    assert_eq!(reasoning, Some(20));
    assert_eq!(
        live.provider_attribution.model_id.as_deref(),
        Some("gpt-6-sol")
    );
}

/// Usage is required, never presumed zero: an absent or null `usage`, a missing
/// or non-integer count, a count over `u32` and a reasoning breakdown larger
/// than the output are all refusals, for cut-off and completed replies alike.
#[test]
fn responses_incomplete_without_valid_usage_is_malformed() {
    let model = "gpt-5.6-sol";
    let bad_usages = [
        serde_json::Value::Null,
        serde_json::json!({}),
        serde_json::json!({ "output_tokens": 4 }),
        serde_json::json!({ "input_tokens": 4 }),
        serde_json::json!({ "input_tokens": "4", "output_tokens": 4 }),
        serde_json::json!({ "input_tokens": -1, "output_tokens": 4 }),
        serde_json::json!({ "input_tokens": 1.5, "output_tokens": 4 }),
        serde_json::json!({ "input_tokens": 4_294_967_296u64, "output_tokens": 4 }),
        usage(4, 4, Some(5)),
        serde_json::json!({ "input_tokens": 4, "output_tokens": 4,
            "output_tokens_details": { "reasoning_tokens": "2" } }),
        serde_json::json!({ "input_tokens": 4, "output_tokens": 4,
            "output_tokens_details": "invalid" }),
        serde_json::json!({ "input_tokens": 4, "output_tokens": 4,
            "output_tokens_details": 7 }),
        serde_json::json!({ "input_tokens": 4, "output_tokens": 4,
            "output_tokens_details": [] }),
    ];
    for (index, bad) in bad_usages.iter().enumerate() {
        let mut cut = incomplete(model, serde_json::json!([message("Hel")]), bad.clone());
        let mut done = completed(model, "resp-a", "Hello");
        if bad.is_null() {
            cut.as_object_mut().map(|o| o.remove("usage"));
            done.as_object_mut().map(|o| o.remove("usage"));
            let (live, _, recorded) = answers(model, &cut);
            assert!(matches!(live, Err(ProviderError::Serde(_))), "absent usage");
            assert!(matches!(recorded, Err(ProviderError::Serde(_))));
            cut["usage"] = serde_json::Value::Null;
            done["usage"] = serde_json::Value::Null;
        } else {
            done["usage"] = bad.clone();
        }
        for reply in [&cut, &done] {
            let (live, _, recorded) = answers(model, reply);
            for result in [live, recorded] {
                let Err(ProviderError::Serde(message)) = result else {
                    panic!("usage case {index} accepted");
                };
                assert!(!message.contains(model), "{message}");
            }
        }
    }
}

/// The largest cap is the profile's maximum: 128,000 is sent as it is and 128,001 is refused by
/// every entry point before the wire, never lowered.
#[test]
fn responses_store_false_cap_ceiling() {
    for model in RESPONSES_IDS {
        for if_unsatisfiable in [Unsatisfiable::DegradeAndRecord, Unsatisfiable::Refuse] {
            let transport = Counting::new(200, bytes(&completed(model, "resp-a", "ok")));
            let provider = driver("openai", model, transport.clone());
            let high = request(None, 128_001, None, None, if_unsatisfiable);
            let results = [
                provider.complete(&high).map(drop),
                provider.check_intent(&high),
                provider.check_recording(&high),
                provider.complete_recorded(&high).map(drop),
            ];
            for result in results {
                let Err(ProviderError::Serde(message)) = result else {
                    panic!("{model}: cap 128001 must be refused");
                };
                assert!(
                    !message.contains(model) && !message.contains(PROMPT),
                    "{message}"
                );
            }
            assert_eq!(transport.calls(), 0, "{model}: cap 128001 reached the wire");
            provider
                .complete(&request(None, 128_000, None, None, if_unsatisfiable))
                .expect("cap 128000");
            let body: serde_json::Value =
                serde_json::from_slice(&transport.sent().body).expect("json");
            assert_eq!(body["max_output_tokens"], 128_000);
        }
    }
}

/// Only `completed`, and `incomplete` for the output cap, are answers; every
/// other or missing status, any other or missing incomplete reason, a malformed
/// output or text part, and a completed reply with no visible text are refused
/// with a fixed message that carries none of the vendor's words.
#[test]
fn responses_incomplete_other_outcomes_are_malformed_replies() {
    let model = "gpt-6.1-sol";
    let base = completed(model, "resp-a", "Hello");
    let with = |key: &str, value: serde_json::Value| {
        let mut reply = base.clone();
        if value.is_null() && key != "status" {
            reply.as_object_mut().map(|o| o.remove(key));
        } else {
            reply[key] = value;
        }
        reply
    };
    let drop_status = {
        let mut reply = base.clone();
        reply.as_object_mut().map(|o| o.remove("status"));
        reply
    };
    let marker = "VENDOR-PROSE-MARKER";
    let mut cases: Vec<(String, serde_json::Value)> = vec![
        ("missing status".into(), drop_status),
        (
            "null status".into(),
            with("status", serde_json::Value::Null),
        ),
        ("failed".into(), with("status", marker.into())),
        ("in_progress".into(), with("status", "in_progress".into())),
        ("queued".into(), with("status", "queued".into())),
        ("cancelled".into(), with("status", "cancelled".into())),
        ("numeric status".into(), with("status", 1.into())),
        (
            "completed without output".into(),
            with("output", serde_json::Value::Null),
        ),
        ("string output".into(), with("output", marker.into())),
        (
            "completed with no message".into(),
            with("output", serde_json::json!([{ "type": "reasoning" }])),
        ),
        (
            "completed with a refusal only".into(),
            with(
                "output",
                serde_json::json!([
            { "type": "message", "content": [{ "type": "refusal", "refusal": marker }] }]),
            ),
        ),
        (
            "text part without text".into(),
            with(
                "output",
                serde_json::json!([
            { "type": "message", "content": [{ "type": "output_text", "text": 7 }] }]),
            ),
        ),
        (
            "string message content".into(),
            with(
                "output",
                serde_json::json!([
            { "type": "message", "content": marker }]),
            ),
        ),
    ];
    for reason in [
        serde_json::json!("content_filter"),
        serde_json::json!(marker),
        serde_json::json!(null),
        serde_json::json!(3),
    ] {
        let mut reply = incomplete(model, serde_json::json!([message("x")]), usage(1, 2, None));
        reply["incomplete_details"]["reason"] = reason.clone();
        cases.push((format!("incomplete reason {reason}"), reply));
    }
    let mut no_details = incomplete(model, serde_json::json!([message("x")]), usage(1, 2, None));
    no_details
        .as_object_mut()
        .map(|o| o.remove("incomplete_details"));
    cases.push(("incomplete without details".into(), no_details));
    let mut null_details = incomplete(model, serde_json::json!([message("x")]), usage(1, 2, None));
    null_details["incomplete_details"] = serde_json::Value::Null;
    cases.push(("incomplete with null details".into(), null_details));
    let mut cut_with_bad_output = incomplete(
        model,
        serde_json::json!([{ "type": "message", "content": [
        { "type": "output_text", "text": 7 }] }]),
        usage(1, 2, None),
    );
    cut_with_bad_output["output"][0]["content"][0]["text"] = serde_json::json!({ "a": marker });
    cases.push((
        "incomplete with a malformed text part".into(),
        cut_with_bad_output,
    ));
    cases.push((
        "incomplete with a string output".into(),
        incomplete(model, marker.into(), usage(1, 2, None)),
    ));

    for (name, reply) in &cases {
        let (live, _, recorded) = answers(model, reply);
        for result in [live, recorded] {
            let Err(ProviderError::Serde(message)) = result else {
                panic!("{name}: accepted");
            };
            assert!(
                !message.contains(marker) && !message.contains(model),
                "{name}: {message}"
            );
        }
    }
}

const LUNA_BEFORE: &str = "tests/fixtures/openai_luna_wire_before_31_7.txt";
const LUNA_AFTER: &str = "tests/fixtures/openai_luna_wire_after_31_7.txt";

/// SHA-256 of the default-route before-goldens exactly as committed (header
/// included).
const LUNA_BEFORE_SHA256: &str = "a1c32296db0f086ca99288658ad8f89427f690d2d5b297e563f5bb463dbc8134";

const LUNA: &str = "gpt-6-luna";

fn luna_request(row: &Row<'_>, slot: bool) -> InferenceRequest {
    let req = request(
        None,
        row.cap,
        case_temperature(row.temperature),
        case_effort(row.effort),
        Unsatisfiable::DegradeAndRecord,
    );
    if slot {
        req.with_model_observation(Arc::default())
    } else {
        req
    }
}

/// The before goldens are held to their committed digest and equal the Chat
/// shape the unchanged driver built; every id that is not selected for Responses
/// (the retiring default, the Luna 5.6 and 6.1 ids) is sent exactly those
/// bytes by the live driver, and the Luna 6.0 id is no longer.
#[test]
fn luna_default_route_prior_bodies_are_pinned_and_unselected_ids_keep_them() {
    let bytes = std::fs::read(LUNA_BEFORE).expect("before goldens");
    assert_eq!(
        sha256_hex(&bytes),
        LUNA_BEFORE_SHA256,
        "a before golden changed"
    );
    let text = String::from_utf8(bytes).expect("utf-8");
    assert!(text
        .lines()
        .next()
        .expect("header")
        .contains("capture revision ebd11ca519aaed3af34203d5c6c772a1172960a3"));
    let all = rows(&text);
    assert_eq!(all.len(), 216);
    let (mut kept, mut moved) = (0usize, 0usize);
    for row in &all {
        let mut old = serde_json::json!({
            "messages": [{ "role": "user", "content": PROMPT }],
            "model": row.model,
            "max_tokens": row.cap,
        });
        if let Some(t) = case_temperature(row.temperature) {
            old["temperature"] = serde_json::json!(t);
        }
        old.sort_all_objects();
        assert_eq!(row.path, "/v1/chat/completions", "{}", row.model);
        assert_eq!(row.body, old.to_string(), "{} {}", row.model, row.cap);
        let transport = Counting::new(200, chat_reply(row.model));
        let result =
            driver("openai", row.model, transport.clone()).complete(&luna_request(row, false));
        if row.model == LUNA {
            // Selected for Responses now: its Chat bytes are gone.
            if result.is_ok() {
                assert_ne!(transport.sent().url, format!("{ENDPOINT}{}", row.path));
            }
            moved += 1;
            continue;
        }
        result.expect("served");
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
        kept += 1;
    }
    assert_eq!((kept, moved), (162, 54));
}

/// The after file is the before file with the Responses delta applied to the
/// Luna 6.0 id and nothing else; the live driver sends exactly those bytes over
/// one POST on both completion paths, and a cap outside 16..=128000 is refused
/// by every entry point with no request.
#[test]
fn luna_default_route_after_bytes_follow_the_stated_delta() {
    let before = std::fs::read_to_string(LUNA_BEFORE).expect("before goldens");
    let after = std::fs::read_to_string(LUNA_AFTER).expect("after goldens");
    let mut expected = after.lines();
    assert!(
        expected
            .next()
            .expect("header")
            .contains(LUNA_BEFORE_SHA256),
        "the after file names its source"
    );
    let (mut sent_cases, mut refused_cases) = (0usize, 0usize);
    for row in rows(&before) {
        if row.model != LUNA {
            continue;
        }
        if !(16..=128_000).contains(&row.cap) {
            for path in [
                "complete",
                "check_intent",
                "check_recording",
                "complete_recorded",
            ] {
                let transport = Counting::new(200, bytes(&completed(LUNA, "resp-a", "ok")));
                let provider = driver("openai", LUNA, transport.clone());
                let req = luna_request(&row, false);
                let refused = match path {
                    "complete" => provider.complete(&req).map(drop),
                    "check_intent" => provider.check_intent(&req),
                    "check_recording" => provider.check_recording(&req),
                    _ => provider.complete_recorded(&req).map(drop),
                };
                assert!(
                    matches!(refused, Err(ProviderError::Serde(_))),
                    "cap {} {path}: {refused:?}",
                    row.cap
                );
                assert_eq!(transport.calls(), 0, "{path} reached the transport");
            }
            refused_cases += 1;
            continue;
        }
        let effort = match row.effort {
            "high" => Some("high"),
            "off" => Some("none"),
            _ => None,
        };
        let derived = [
            row.provider,
            row.model,
            row.temperature,
            row.effort,
            &row.cap.to_string(),
            "/v1/responses",
            &responses_body_of(row.body, effort),
        ]
        .join("\t");
        assert_eq!(expected.next(), Some(derived.as_str()), "cap {}", row.cap);
        for recorded in [false, true] {
            let transport = Counting::new(200, bytes(&completed(LUNA, "resp-a", "ok")));
            let provider = driver("openai", LUNA, transport.clone());
            if recorded {
                provider
                    .complete_recorded(&luna_request(&row, false))
                    .expect("recorded");
            } else {
                provider
                    .complete(&luna_request(&row, true))
                    .expect("served");
            }
            assert_eq!(transport.calls(), 1);
            let sent = transport.sent();
            let live = [
                row.provider,
                row.model,
                row.temperature,
                row.effort,
                &row.cap.to_string(),
                sent.url.strip_prefix(ENDPOINT).expect("endpoint"),
                &String::from_utf8(sent.body).expect("utf-8"),
            ]
            .join("\t");
            assert_eq!(live, derived, "recorded={recorded}");
        }
        sent_cases += 1;
    }
    assert_eq!(expected.next(), None, "the after file has extra lines");
    assert_eq!((sent_cases, refused_cases), (27, 27));
}

/// The observation reports the requested id and what the reply itself
/// returned, never an echo the reply did not carry: a reply that names another
/// model or none is published as that, for the guard to settle.
#[test]
fn luna_observation_reports_requested_and_returned_models_as_observed() {
    for (reply_model, returned) in [("gpt-6-sol", Some("gpt-6-sol")), (LUNA, Some(LUNA))] {
        let transport = Counting::new(200, bytes(&completed(reply_model, "resp-a", "ok")));
        let slot = Arc::default();
        driver("openai", LUNA, transport.clone())
            .complete(
                &request(None, 64, None, None, Unsatisfiable::DegradeAndRecord)
                    .with_model_observation(Arc::clone(&slot)),
            )
            .expect("served");
        let seen = slot.get().expect("published");
        assert_eq!(seen.requested_model, LUNA);
        assert_eq!(seen.returned_model.as_deref(), returned);
    }
    let mut unnamed = completed(LUNA, "resp-a", "ok");
    unnamed.as_object_mut().expect("object").remove("model");
    let transport = Counting::new(200, bytes(&unnamed));
    let slot = Arc::default();
    let served = driver("openai", LUNA, transport).complete(
        &request(None, 64, None, None, Unsatisfiable::DegradeAndRecord)
            .with_model_observation(Arc::clone(&slot)),
    );
    if served.is_ok() {
        assert_eq!(slot.get().expect("published").returned_model, None);
    }
}
