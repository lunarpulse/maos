#![forbid(unsafe_code)]
//! 28.4 — `complete_recorded` binds a completion to the vendor's own receipt:
//! body id (`id` / `responseId`) or a genuine `x-request-id` response header,
//! with the body's served model equal to the requested pin. Fake local
//! transport only; no network.
use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{
    InferenceOptions, InferenceRequest, InferenceResponse, StopReason,
};
use maos_domain::ports::io_subsystem::{HttpExchange, IoError};
use maos_domain::ports::{IoSubsystemPort, SecretKey, SecretStore};
use maos_providers::{
    AdmittedModels, AnthropicProvider, GeminiProvider, OllamaProvider, OpenAiProvider, Provider,
    ProviderError,
};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const ANTHROPIC_MODEL: &str = "claude-haiku-5-5";
const OPENAI_MODEL: &str = "gpt-4o-mini";
const KIMI_MODEL: &str = "kimi-k3.1-pro";
const GEMINI_MODEL: &str = "gemini-3.5-flash-lite";
const OLLAMA_MODEL: &str = "llama3.1:8b";

/// Serves one canned 200 reply; the receipt header is returned only when the
/// driver asks for exactly `x-request-id` and the fake was given a value.
struct Wire {
    calls: AtomicUsize,
    reply: Vec<u8>,
    request_id: Option<&'static str>,
    sent: std::sync::Mutex<Vec<Vec<u8>>>,
}

impl Wire {
    fn new(reply: &Value, request_id: Option<&'static str>) -> Arc<Self> {
        Arc::new(Self {
            calls: AtomicUsize::new(0),
            reply: serde_json::to_vec(reply).unwrap(),
            request_id,
            sent: std::sync::Mutex::new(Vec::new()),
        })
    }
    /// Serves `reply` verbatim, so a body may repeat a member name.
    fn raw(reply: Vec<u8>, request_id: Option<&'static str>) -> Arc<Self> {
        Arc::new(Self {
            calls: AtomicUsize::new(0),
            reply,
            request_id,
            sent: std::sync::Mutex::new(Vec::new()),
        })
    }
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
    fn sent_models(&self) -> Vec<String> {
        self.sent
            .lock()
            .unwrap()
            .iter()
            .map(|b| {
                let v: Value = serde_json::from_slice(b).unwrap();
                v["model"].as_str().unwrap().to_owned()
            })
            .collect()
    }
}

impl IoSubsystemPort for Wire {
    fn http_get(&self, _: &str) -> Result<Vec<u8>, IoError> {
        panic!("unexpected GET")
    }
    fn http_post(&self, _: &str, _: &[u8], _: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
        panic!("drivers post through the exchange")
    }
    fn http_post_exchange(
        &self,
        _: &str,
        body: &[u8],
        _: &[(&str, &str)],
        header: &str,
    ) -> Result<HttpExchange, IoError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.sent.lock().unwrap().push(body.to_vec());
        Ok(HttpExchange {
            status: 200,
            body: self.reply.clone(),
            header: (header == "x-request-id")
                .then_some(self.request_id)
                .flatten()
                .map(str::to_owned),
        })
    }
}

struct Store(SecretKey);
impl SecretStore for Store {
    fn get(&self, key: SecretKey) -> Result<Option<String>, maos_domain::ports::SecretStoreError> {
        assert_eq!(key, self.0);
        Ok(Some("test-key".into()))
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

fn request(model: Option<&str>) -> InferenceRequest {
    InferenceRequest::new(
        1,
        CapabilityToken::new(TokenId::ZERO, 1, 0, [0; 64]),
        "Hello".into(),
        InferenceOptions {
            max_tokens: 42,
            temperature: None,
            model_id: model.map(str::to_owned),
        },
        None,
        vec![],
    )
}

fn anthropic_body(id: Option<&str>, model: Option<&str>) -> Value {
    let mut v = json!({"content":[{"type":"text","text":"ok"}],"stop_reason":"end_turn",
        "usage":{"input_tokens":1,"output_tokens":2}});
    if let Some(id) = id {
        v["id"] = json!(id);
    }
    if let Some(model) = model {
        v["model"] = json!(model);
    }
    v
}

fn openai_body(id: Option<&str>, model: Option<&str>) -> Value {
    let mut v = json!({"choices":[{"message":{"content":"ok"},"finish_reason":"stop"}],
        "usage":{"prompt_tokens":1,"completion_tokens":2}});
    if let Some(id) = id {
        v["id"] = json!(id);
    }
    if let Some(model) = model {
        v["model"] = json!(model);
    }
    v
}

fn gemini_body(id: Option<&str>, model: Option<&str>) -> Value {
    let mut v = json!({"candidates":[{"content":{"parts":[{"text":"ok"}]},"finishReason":"STOP"}],
        "usageMetadata":{"promptTokenCount":1,"candidatesTokenCount":2}});
    if let Some(id) = id {
        v["responseId"] = json!(id);
    }
    if let Some(model) = model {
        v["modelVersion"] = json!(model);
    }
    v
}

fn ollama_body(model: Option<&str>) -> Value {
    let mut v = json!({"message":{"content":"ok"},"done_reason":"stop",
        "prompt_eval_count":1,"eval_count":2,"created_at":"2026-01-01T00:00:00Z"});
    if let Some(model) = model {
        v["model"] = json!(model);
    }
    v
}

fn url() -> String {
    "https://test.invalid".into()
}

fn anthropic(wire: &Arc<Wire>) -> AnthropicProvider {
    AnthropicProvider::with_api_key(
        maos_domain::outbound::fixture::policed(wire.clone()),
        url(),
        ANTHROPIC_MODEL.into(),
        "test-key".into(),
    )
    .unwrap()
}
fn openai(wire: &Arc<Wire>, kimi: bool) -> OpenAiProvider {
    if kimi {
        OpenAiProvider::compatible(
            "kimi",
            SecretKey::KimiApiKey,
            maos_domain::outbound::fixture::policed(wire.clone()),
            url(),
            KIMI_MODEL.into(),
            Some(Arc::new(Store(SecretKey::KimiApiKey))),
        )
        .unwrap()
    } else {
        OpenAiProvider::with_api_key(
            maos_domain::outbound::fixture::policed(wire.clone()),
            url(),
            OPENAI_MODEL.into(),
            "test-key".into(),
        )
        .unwrap()
    }
}
fn gemini(wire: &Arc<Wire>) -> GeminiProvider {
    GeminiProvider::with_api_key(
        maos_domain::outbound::fixture::policed(wire.clone()),
        url(),
        GEMINI_MODEL.into(),
        "test-key".into(),
    )
    .unwrap()
}
fn ollama(wire: &Arc<Wire>) -> OllamaProvider {
    OllamaProvider::new(
        maos_domain::outbound::fixture::policed(wire.clone()),
        url(),
        OLLAMA_MODEL.into(),
    )
    .unwrap()
}

#[test]
fn body_ids_and_exact_served_model_are_recorded() {
    let w = Wire::new(
        &anthropic_body(Some("msg_01A"), Some(ANTHROPIC_MODEL)),
        None,
    );
    let r = anthropic(&w).complete_recorded(&request(None)).unwrap();
    assert_eq!(r.receipt_id, "msg_01A");
    assert_eq!(
        r.response.provider_attribution.model_id.as_deref(),
        Some(ANTHROPIC_MODEL)
    );
    assert_eq!(r.response.text, "ok");
    assert_eq!(r.response.stop_reason, StopReason::StopSequence);
    assert_eq!(w.calls(), 1);

    for (kimi, provider_id, model) in [(false, "openai", OPENAI_MODEL), (true, "kimi", KIMI_MODEL)]
    {
        let w = Wire::new(&openai_body(Some("chatcmpl-9"), Some(model)), None);
        let r = openai(&w, kimi).complete_recorded(&request(None)).unwrap();
        assert_eq!(r.receipt_id, "chatcmpl-9");
        assert_eq!(r.response.provider_attribution.provider_id, provider_id);
        assert_eq!(w.calls(), 1);
    }

    let w = Wire::new(&gemini_body(Some("resp-Z_1"), Some(GEMINI_MODEL)), None);
    let r = gemini(&w).complete_recorded(&request(None)).unwrap();
    assert_eq!(r.receipt_id, "resp-Z_1");
    assert_eq!(w.calls(), 1);
}

#[test]
fn ollama_records_only_a_genuine_request_id_header() {
    let w = Wire::new(&ollama_body(Some(OLLAMA_MODEL)), Some("req-7f3a"));
    let r = ollama(&w).complete_recorded(&request(None)).unwrap();
    assert_eq!(r.receipt_id, "req-7f3a");

    // A plain Ollama sends no receipt: refused, never derived from the body.
    let w = Wire::new(&ollama_body(Some(OLLAMA_MODEL)), None);
    assert!(matches!(
        ollama(&w).complete_recorded(&request(None)),
        Err(ProviderError::Serde(_))
    ));
    // Legacy path is unchanged for the same plain endpoint.
    assert_eq!(ollama(&w).complete(&request(None)).unwrap().text, "ok");
}

#[test]
fn ollama_refuses_repeated_or_empty_request_id_headers() {
    // The transport comma-joins a repeated `x-request-id`; none may record.
    for header in ["req-1,req-2", "req-1,req-1", ",", ""] {
        let w = Wire::new(&ollama_body(Some(OLLAMA_MODEL)), Some(header));
        let err = ollama(&w).complete_recorded(&request(None)).unwrap_err();
        assert!(matches!(err, ProviderError::Serde(_)));
        assert!(!err.to_string().contains("req-"));
    }
}

#[test]
fn missing_receipt_or_substituted_model_is_refused() {
    let bad_ids = [None, Some(""), Some("has space"), Some("wild*card")];
    for id in bad_ids {
        let w = Wire::new(&openai_body(id, Some(OPENAI_MODEL)), None);
        assert!(openai(&w, false).complete_recorded(&request(None)).is_err());
        let w = Wire::new(&anthropic_body(id, Some(ANTHROPIC_MODEL)), None);
        assert!(anthropic(&w).complete_recorded(&request(None)).is_err());
        let w = Wire::new(&gemini_body(id, Some(GEMINI_MODEL)), None);
        assert!(gemini(&w).complete_recorded(&request(None)).is_err());
    }
    // The dated extension is built from each driver's own requested id, so it
    // is the exact-equality check (not an unrelated name) that refuses it.
    let served_for = |requested: &str| {
        [
            None,
            Some(format!("{requested}-20250101")),
            Some("other".to_owned()),
            Some(String::new()),
        ]
    };
    for served in served_for(ANTHROPIC_MODEL) {
        let w = Wire::new(&anthropic_body(Some("a"), served.as_deref()), None);
        assert!(anthropic(&w).complete_recorded(&request(None)).is_err());
    }
    for served in served_for(KIMI_MODEL) {
        let w = Wire::new(&openai_body(Some("a"), served.as_deref()), None);
        assert!(openai(&w, true).complete_recorded(&request(None)).is_err());
    }
    for served in served_for(GEMINI_MODEL) {
        let w = Wire::new(&gemini_body(Some("a"), served.as_deref()), None);
        assert!(gemini(&w).complete_recorded(&request(None)).is_err());
    }
    for served in served_for(OLLAMA_MODEL) {
        let w = Wire::new(&ollama_body(served.as_deref()), Some("r"));
        assert!(ollama(&w).complete_recorded(&request(None)).is_err());
    }
    for served in served_for(OPENAI_MODEL) {
        let w = Wire::new(&openai_body(Some("a"), served.as_deref()), None);
        assert!(openai(&w, false).complete_recorded(&request(None)).is_err());
    }
    // Ordinary completion does not require a receipt, but does require the model.
    let w = Wire::new(&openai_body(None, Some(OPENAI_MODEL)), None);
    assert_eq!(
        openai(&w, false).complete(&request(None)).unwrap().text,
        "ok"
    );
}

#[test]
fn admitted_models_gates_the_recorded_path_too() {
    let w = Wire::new(&openai_body(Some("id-1"), Some(OPENAI_MODEL)), None);
    let driver = AdmittedModels::new(openai(&w, false), vec![OPENAI_MODEL.into()]);
    // Known to the profile but outside the admitted set.
    let refused = driver.complete_recorded(&request(Some("gpt-4o-mini-2024-07-18")));
    assert!(matches!(refused, Err(ProviderError::ModelPinRefused)));
    assert_eq!(w.calls(), 0, "refused before any transport call");
    let r = driver
        .complete_recorded(&request(Some(OPENAI_MODEL)))
        .unwrap();
    assert_eq!(r.receipt_id, "id-1");
    assert_eq!(w.calls(), 1);
}

#[test]
fn dated_openai_snapshot_is_sent_literally_and_alias_served_is_refused() {
    const DATED: &str = "gpt-4o-mini-2024-07-18";
    let driver = |w: &Arc<Wire>| {
        OpenAiProvider::with_api_key(
            maos_domain::outbound::fixture::policed(w.clone()),
            url(),
            DATED.into(),
            "test-key".into(),
        )
        .unwrap()
    };
    let w = Wire::new(&openai_body(Some("chatcmpl-real_1"), Some(DATED)), None);
    let r = driver(&w).complete_recorded(&request(None)).unwrap();
    assert_eq!(r.receipt_id, "chatcmpl-real_1");
    assert_eq!(
        r.response.provider_attribution.model_id.as_deref(),
        Some(DATED)
    );
    assert_eq!(w.sent_models(), [DATED]);

    let w = Wire::new(
        &openai_body(Some("chatcmpl-real_1"), Some("gpt-4o-mini")),
        None,
    );
    assert!(driver(&w).complete_recorded(&request(None)).is_err());
    assert_eq!(w.calls(), 1);
    assert_eq!(w.sent_models(), [DATED], "request stayed the dated pin");
}

#[test]
fn default_complete_recorded_refuses_without_calling_complete() {
    struct Plain(AtomicUsize);
    impl Provider for Plain {
        fn complete(&self, _: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(ProviderError::Unconfigured)
        }
    }
    let plain = Plain(AtomicUsize::new(0));
    assert!(plain.complete_recorded(&request(None)).is_err());
    assert_eq!(plain.0.load(Ordering::SeqCst), 0);
}

#[test]
fn unsafe_endpoint_or_request_is_refused_before_any_call() {
    let reply = json!({});
    for bad in [
        "https://test.invalid?key=secret",
        "https://test.invalid/p#frag",
        "https://user:pw@test.invalid",
        "https://",
        "https://:443",
        "https://test.invalid /x",
        "https://test.invalid/\n",
        "ftp://test.invalid",
        "https://fixture.example",
        "https://api*.example",
        "test.invalid",
    ] {
        let w = Wire::new(&reply, Some("r"));
        let drivers: [Box<dyn Provider>; 4] = [
            Box::new(
                AnthropicProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(w.clone()),
                    bad.into(),
                    ANTHROPIC_MODEL.into(),
                    "k".into(),
                )
                .unwrap(),
            ),
            Box::new(
                OpenAiProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(w.clone()),
                    bad.into(),
                    OPENAI_MODEL.into(),
                    "k".into(),
                )
                .unwrap(),
            ),
            Box::new(
                GeminiProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(w.clone()),
                    bad.into(),
                    GEMINI_MODEL.into(),
                    "k".into(),
                )
                .unwrap(),
            ),
            Box::new(
                OllamaProvider::new(
                    maos_domain::outbound::fixture::policed(w.clone()),
                    bad.into(),
                    OLLAMA_MODEL.into(),
                )
                .unwrap(),
            ),
        ];
        for d in &drivers {
            assert!(d.check_recording(&request(None)).is_err(), "{bad}");
            assert!(d.complete_recorded(&request(None)).is_err(), "{bad}");
        }
        assert_eq!(w.calls(), 0, "{bad}: no transport call");
    }
    // Safe endpoints (with port and path) pass the check.
    let w = Wire::new(&reply, None);
    let url = "http://localhost:11434/base".to_string();
    let ok = OllamaProvider::new(
        maos_domain::outbound::fixture::policed(w.clone()),
        url,
        OLLAMA_MODEL.into(),
    )
    .unwrap();
    assert!(ok.check_recording(&request(None)).is_ok());
    // Gemini records only its configured model.
    let w = Wire::new(&gemini_body(Some("a"), Some("other")), None);
    let g = gemini(&w);
    assert!(g.check_recording(&request(None)).is_ok());
    assert!(g.check_recording(&request(Some("other"))).is_err());
    assert!(g.complete_recorded(&request(Some("other"))).is_err());
    assert_eq!(w.calls(), 0);
    // Admitted gate runs first in `check_recording`.
    let admitted = AdmittedModels::new(anthropic(&w), vec!["claude-opus-5-5".into()]);
    assert!(admitted
        .check_recording(&request(Some(ANTHROPIC_MODEL)))
        .is_err());
    assert!(admitted
        .check_recording(&request(Some("claude-opus-5-5")))
        .is_ok());
}

#[test]
fn default_check_recording_refuses() {
    struct Plain;
    impl Provider for Plain {
        fn complete(&self, _: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
            panic!("never called")
        }
    }
    assert!(Plain.check_recording(&request(None)).is_err());
}

/// `body` with `member` prepended, so the original member that follows is the
/// last duplicate (the one a `Value` keeps).
fn with_leading_duplicate(body: &Value, member: &str) -> Vec<u8> {
    let text = serde_json::to_string(body).unwrap();
    format!("{{{member},{}", &text[1..]).into_bytes()
}

#[test]
fn duplicate_attribution_members_are_refused_before_recording() {
    let conflicts = [
        r#""model":"other-model""#,
        r#""modelVersion":"other-model""#,
        r#""id":"msg_conflict""#,
        r#""responseId":"resp_conflict""#,
    ];
    for dup in conflicts {
        let cases: [(&str, Value, Option<&'static str>); 4] = [
            (
                "anthropic",
                anthropic_body(Some("msg_01A"), Some(ANTHROPIC_MODEL)),
                None,
            ),
            (
                "openai",
                openai_body(Some("chatcmpl-9"), Some(OPENAI_MODEL)),
                None,
            ),
            (
                "gemini",
                gemini_body(Some("resp-Z_1"), Some(GEMINI_MODEL)),
                None,
            ),
            ("ollama", ollama_body(Some(OLLAMA_MODEL)), Some("req-7f3a")),
        ];
        for (name, body, header) in cases {
            let key = dup.split('"').nth(1).unwrap();
            if body.get(key).is_none() {
                continue;
            }
            let w = Wire::raw(with_leading_duplicate(&body, dup), header);
            let result = match name {
                "anthropic" => anthropic(&w).complete_recorded(&request(None)),
                "openai" => openai(&w, false).complete_recorded(&request(None)),
                "gemini" => gemini(&w).complete_recorded(&request(None)),
                _ => ollama(&w).complete_recorded(&request(None)),
            };
            assert!(result.is_err(), "{name} accepted duplicate {dup}");
        }
    }
    // Nested duplicates are refused too; a clean body still records.
    let w = Wire::raw(
        format!(
            r#"{{"id":"a","model":"{ANTHROPIC_MODEL}","content":[{{"type":"text","text":"ok","text":"no"}}],"stop_reason":"end_turn","usage":{{"input_tokens":1,"output_tokens":2}}}}"#
        )
        .into_bytes(),
        None,
    );
    assert!(anthropic(&w).complete_recorded(&request(None)).is_err());
}

const SOL_MODELS: [&str; 3] = ["gpt-5.6-sol", "gpt-6-sol", "gpt-6.1-sol"];

/// A valid Responses reply: completed, or cut off at the output cap, with the
/// receipt and the served model as given (`None` leaves the member out).
fn responses_body(cut_off: bool, id: Option<&str>, model: Option<&str>) -> Value {
    let mut v = json!({
        "status": if cut_off { "incomplete" } else { "completed" },
        "output": [
            {"type": "reasoning", "summary": []},
            {"type": "message", "role": "assistant",
             "content": [{"type": "output_text", "text": "ok"}]}
        ],
        "usage": {"input_tokens": 1, "output_tokens": 2}
    });
    if cut_off {
        v["incomplete_details"] = json!({"reason": "max_output_tokens"});
    }
    if let Some(id) = id {
        v["id"] = json!(id);
    }
    if let Some(model) = model {
        v["model"] = json!(model);
    }
    v
}

fn sol(wire: &Arc<Wire>, model: &str) -> OpenAiProvider {
    OpenAiProvider::with_api_key(
        maos_domain::outbound::fixture::policed(wire.clone()),
        url(),
        model.into(),
        "test-key".into(),
    )
    .unwrap()
}

/// A Responses completion is recorded under its body `id`, which needs no
/// `resp_` prefix, and a served model equal to the requested pin; the cut-off
/// outcome records too, with its stop reason.
#[test]
fn responses_recorded_body_id_and_exact_served_model() {
    for model in SOL_MODELS {
        for (cut_off, id) in [
            (false, "resp_68af4030"),
            (false, "rcpt-7"),
            (true, "A_b.c-9"),
        ] {
            let w = Wire::new(&responses_body(cut_off, Some(id), Some(model)), None);
            let r = sol(&w, model).complete_recorded(&request(None)).unwrap();
            assert_eq!(r.receipt_id, id);
            assert_eq!(r.response.text, "ok");
            assert_eq!(
                r.response.stop_reason,
                if cut_off {
                    StopReason::MaxTokens
                } else {
                    StopReason::StopSequence
                }
            );
            assert_eq!(
                r.response.provider_attribution.model_id.as_deref(),
                Some(model)
            );
            assert_eq!(w.calls(), 1);
            assert_eq!(w.sent_models(), [model]);
        }
    }
}

/// Each guard is checked alone: the rest of the reply is valid, so only the
/// guard under test can refuse it, and the reply is still an answer to
/// `complete` where the guard is recording-only.
#[test]
fn responses_recorded_each_negative_guard_refuses_alone() {
    let long = "x".repeat(257);
    for model in SOL_MODELS {
        let receipts: [(&str, Value); 8] = [
            ("empty", json!("")),
            ("space", json!("has space")),
            ("wildcard", json!("wild*card")),
            ("fixture marker", json!("fixture-resp-1")),
            ("seed marker", json!("seed-resp-1")),
            ("too long", json!(long)),
            ("number", json!(7)),
            ("null", Value::Null),
        ];
        for (name, id) in receipts {
            let mut body = responses_body(false, Some("ok"), Some(model));
            body["id"] = id;
            let w = Wire::new(&body, None);
            assert!(
                matches!(
                    sol(&w, model).complete_recorded(&request(None)),
                    Err(ProviderError::Serde(_))
                ),
                "{model}: {name} receipt accepted"
            );
            assert_eq!(w.calls(), 1);
            assert_eq!(sol(&w, model).complete(&request(None)).unwrap().text, "ok");
        }
        let w = Wire::new(&responses_body(false, None, Some(model)), None);
        assert!(sol(&w, model).complete_recorded(&request(None)).is_err());

        let served = [
            None,
            Some(format!("{model}-20250101")),
            Some("gpt-5.6".to_owned()),
            Some("gpt-4o-mini".to_owned()),
            Some(String::new()),
            Some(model.to_uppercase()),
        ];
        for served in served {
            for cut_off in [false, true] {
                let w = Wire::new(&responses_body(cut_off, Some("a"), served.as_deref()), None);
                assert!(
                    sol(&w, model).complete_recorded(&request(None)).is_err(),
                    "{model}: served {served:?} accepted"
                );
                assert_eq!(w.calls(), 1);
                assert_eq!(w.sent_models(), [model], "the request kept the pin");
            }
        }
    }
}

#[test]
fn responses_recorded_duplicate_members_are_refused() {
    for model in SOL_MODELS {
        for dup in [r#""model":"other-model""#, r#""id":"conflict""#] {
            let body = responses_body(false, Some("resp-1"), Some(model));
            let w = Wire::raw(with_leading_duplicate(&body, dup), None);
            assert!(
                sol(&w, model).complete_recorded(&request(None)).is_err(),
                "{model}: accepted duplicate {dup}"
            );
        }
        // A duplicate anywhere else in the reply is refused as well.
        let text = serde_json::to_string(&responses_body(false, Some("resp-1"), Some(model)))
            .unwrap()
            .replace(r#""text":"ok""#, r#""text":"ok","text":"no""#);
        let w = Wire::raw(text.into_bytes(), None);
        assert!(sol(&w, model).complete_recorded(&request(None)).is_err());
    }
}

/// The recording preflight refuses an unsafe endpoint, an unreviewed Sol
/// version and an id outside the admitted set before any request.
#[test]
fn responses_recorded_preflight_refuses_before_any_call() {
    let reply = responses_body(false, Some("a"), Some("gpt-6-sol"));
    for bad in [
        "https://test.invalid?key=secret",
        "ftp://test.invalid",
        "https://fixture.example",
    ] {
        let w = Wire::new(&reply, None);
        let driver = OpenAiProvider::with_api_key(
            maos_domain::outbound::fixture::policed(w.clone()),
            bad.into(),
            "gpt-6-sol".into(),
            "k".into(),
        )
        .unwrap();
        assert!(driver.check_recording(&request(None)).is_err(), "{bad}");
        assert!(driver.complete_recorded(&request(None)).is_err(), "{bad}");
        assert_eq!(w.calls(), 0, "{bad}");
    }
    let w = Wire::new(&reply, None);
    let driver = sol(&w, "gpt-6-sol");
    for refused in ["gpt-6.2-sol", "gpt-6.0-sol"] {
        assert!(matches!(
            driver.check_recording(&request(Some(refused))),
            Err(ProviderError::ModelPinRefused)
        ));
        assert!(matches!(
            driver.complete_recorded(&request(Some(refused))),
            Err(ProviderError::ModelPinRefused)
        ));
    }
    let admitted = AdmittedModels::new(sol(&w, "gpt-6-sol"), vec!["gpt-6-sol".into()]);
    assert!(matches!(
        admitted.complete_recorded(&request(Some("gpt-5.6-sol"))),
        Err(ProviderError::ModelPinRefused)
    ));
    assert_eq!(w.calls(), 0);
    assert!(admitted.complete_recorded(&request(None)).is_ok());
}
