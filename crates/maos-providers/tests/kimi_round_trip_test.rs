#![forbid(unsafe_code)]
#[allow(dead_code)]
#[path = "support/wire204.rs"]
mod support;
use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{
    Applied, AppliedParams, Degradation, Effort, InferenceOptions, InferenceRequest,
    ModelObservation, ReasoningIntent, StopReason, ThinkingApplied, Unsatisfiable,
};
use maos_domain::ports::io_subsystem::{HttpExchange, IoError};
use maos_domain::ports::{IoSubsystemPort, SecretKey};
use maos_providers::{OpenAiProvider, Provider, ProviderError};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use support::*;
type Res<T> = Result<T, Box<dyn std::error::Error>>;
type TestResult = Res<()>;
#[test]
fn compatible_wire_uses_kimi_key_and_attribution() -> TestResult {
    for (name, stop) in [
        ("success", StopReason::StopSequence),
        ("max_tokens", StopReason::MaxTokens),
    ] {
        let transport = Arc::new(MockTransport {
            recorded: Mutex::default(),
            body: std::fs::read(format!("tests/fixtures/kimi_{name}_response.json"))?,
            status: 200,
        });
        let io: Arc<dyn IoSubsystemPort> = transport.clone();
        let provider = OpenAiProvider::compatible(
            "kimi",
            SecretKey::KimiApiKey,
            maos_domain::outbound::fixture::policed(io),
            "https://api.moonshot.ai".into(),
            "kimi-k3.1-pro".into(),
            Some(Arc::new(Store(SecretKey::KimiApiKey, "kimi-secret".into()))),
        )?;
        let response = provider.complete(&request())?;
        assert_eq!(response.text, "Hello Kimi");
        assert_eq!(response.stop_reason, stop);
        assert_eq!(
            (response.usage.input_tokens, response.usage.output_tokens),
            (5, 8)
        );
        assert_eq!(response.provider_attribution.provider_id, "kimi");
        assert_eq!(
            response.provider_attribution.endpoint_url,
            "https://api.moonshot.ai"
        );
        assert_eq!(
            response.provider_attribution.model_id.as_deref(),
            Some("kimi-k3.1-pro")
        );
        let sent = transport
            .recorded
            .lock()
            .map_err(|_| "recording poisoned")?;
        assert_eq!(sent.url, "https://api.moonshot.ai/v1/chat/completions");
        assert!(sent
            .headers
            .contains(&("Authorization".into(), "Bearer kimi-secret".into())));
        assert!(!sent.url.contains("kimi-secret"));
        let body: serde_json::Value = serde_json::from_slice(&sent.body)?;
        assert_eq!(body["model"], "kimi-k3.1-pro");
        assert_eq!(body["max_completion_tokens"], 42);
        assert!(body.get("max_tokens").is_none());
    }
    Ok(())
}
#[test]
fn compatible_bad_key_refuses_before_transport() {
    let io = Arc::new(MockTransport {
        recorded: Mutex::default(),
        body: vec![],
        status: 200,
    });
    match OpenAiProvider::compatible(
        "kimi",
        SecretKey::KimiApiKey,
        maos_domain::outbound::fixture::policed(io),
        "https://test.invalid".into(),
        "model".into(),
        Some(Arc::new(Store(
            SecretKey::KimiApiKey,
            "never-echo\u{1}".into(),
        ))),
    ) {
        Ok(_) => panic!("invalid key admitted"),
        Err(error) => {
            assert!(error.to_string().contains("kimi-api-key"));
            assert!(!error.to_string().contains("never-echo"));
        }
    }
}

const CAPTURED_AT: &str = "c9ee0f630f41";
const KIMI_MODEL: &str = "kimi-k3.1-pro";
const OPENAI_MODEL: &str = "gpt-4o-mini";

/// The four reviewed request cases: file stem, temperature, effort.
const CASES: [(&str, Option<f32>, Option<Effort>); 4] = [
    ("a_default_no_temperature", None, None),
    ("b_default_temperature_0_25", Some(0.25), None),
    ("c_default_temperature_0_0", Some(0.0), None),
    ("d_effort_high_no_temperature", None, Some(Effort::High)),
];

fn chat_request(temperature: Option<f32>, effort: Option<Effort>) -> InferenceRequest {
    InferenceRequest::new(
        1,
        CapabilityToken::new(TokenId::ZERO, 1, 0, [0; 64]),
        "Hello".into(),
        InferenceOptions {
            max_tokens: 42,
            temperature,
            ..Default::default()
        },
        None,
        vec![],
    )
    .with_reasoning(ReasoningIntent {
        effort,
        ..Default::default()
    })
}

fn chat_driver(provider: &str, io: Arc<dyn IoSubsystemPort>) -> Res<OpenAiProvider> {
    Ok(match provider {
        "kimi" => OpenAiProvider::compatible(
            "kimi",
            SecretKey::KimiApiKey,
            maos_domain::outbound::fixture::policed(io),
            "https://test.invalid".into(),
            KIMI_MODEL.into(),
            Some(Arc::new(Store(SecretKey::KimiApiKey, "kimi-secret".into()))),
        )?,
        _ => OpenAiProvider::with_api_key(
            maos_domain::outbound::fixture::policed(io),
            "https://test.invalid".into(),
            OPENAI_MODEL.into(),
            "openai-secret".into(),
        )?,
    })
}

fn chat_reply(model: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "model": model,
        "choices": [{ "message": { "content": "ok" }, "finish_reason": "stop" }],
        "usage": { "prompt_tokens": 5, "completion_tokens": 8 }
    }))
    .unwrap_or_default()
}

/// The exact bytes the driver sends for one case, over exactly one POST.
fn live_body(provider: &str, temperature: Option<f32>, effort: Option<Effort>) -> Res<Vec<u8>> {
    let model = if provider == "kimi" {
        KIMI_MODEL
    } else {
        OPENAI_MODEL
    };
    let transport = Counting::new(chat_reply(model));
    let driver = chat_driver(provider, transport.clone())?;
    driver.complete(&chat_request(temperature, effort))?;
    assert_eq!(transport.calls(), 1, "one POST per case");
    let sent = transport.body.lock().map_err(|_| "recording poisoned")?;
    Ok(sent.clone())
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// SHA-256 of each before-cutover golden file exactly as committed with the
/// goldens (header line included), keyed by `<provider>_<case>`.
const BEFORE_SHA256: [(&str, &str); 8] = [
    (
        "kimi_a_default_no_temperature",
        "96fb95e03b63b391007734b7155945633e6f2fecce6981919460def34b3ec7d8",
    ),
    (
        "kimi_b_default_temperature_0_25",
        "d9bb9cffe8df1a5102340dc455013f1e742b605a458edca61c3ad2e1b428cf04",
    ),
    (
        "kimi_c_default_temperature_0_0",
        "c901886d8c979abc9a6ca1709b74ffe50eda8a8a748b59ca4c27ac70baf4216a",
    ),
    (
        "kimi_d_effort_high_no_temperature",
        "54a0194ebcc5bf98bc8076a4840d874bb23fa825d9eae78a2a851d3bc91a0212",
    ),
    (
        "openai_a_default_no_temperature",
        "dfffb4e17cb569046841eac23fe5b69dfb85a063420bf7bafd24c39ca40acb0f",
    ),
    (
        "openai_b_default_temperature_0_25",
        "43409d6913b01bcb9e91b000d8bc7d83dce7ba1c22bcc6b900070480f008b874",
    ),
    (
        "openai_c_default_temperature_0_0",
        "5e322cedd9ddcb7fd857725c89212758fd6572bc08440dd7080d5739f90ea312",
    ),
    (
        "openai_d_effort_high_no_temperature",
        "25c273d7f9c75c7ee519d64a24b78a7f7b4fb1fbc8268d811788042310f6a48e",
    ),
];

/// The before-cutover builder no longer exists, so the before goldens are
/// held to the bytes committed before the cutover by digest.
#[test]
fn before_goldens_are_the_committed_bytes() -> TestResult {
    for (stem, digest) in BEFORE_SHA256 {
        let bytes = std::fs::read(format!("tests/fixtures/kimi_chat_bodies/{stem}.txt"))?;
        assert_eq!(
            sha256_hex(&bytes),
            digest,
            "{stem}: a before golden changed"
        );
    }
    Ok(())
}

/// A reviewed golden: its one header line and the body bytes after it.
fn golden(set: &str, provider: &str, case: &str) -> Res<(String, Vec<u8>)> {
    let path = format!("tests/fixtures/kimi_chat_bodies/{set}{provider}_{case}.txt");
    let bytes = std::fs::read(path)?;
    let at = bytes
        .iter()
        .position(|b| *b == b'\n')
        .ok_or("golden has no header line")?;
    Ok((
        String::from_utf8(bytes[..at].to_vec())?,
        bytes[at + 1..].to_vec(),
    ))
}

#[test]
fn kimi_prior_bodies_are_pinned() -> TestResult {
    for (case, temperature, _) in CASES {
        let (header, bytes) = golden("", "kimi", case)?;
        assert_eq!(
            header,
            format!("# case={case} provider=kimi model={KIMI_MODEL} captured-at={CAPTURED_AT}")
        );
        let temperature = temperature
            .map(|t| format!(",\"temperature\":{}", serde_json::json!(t)))
            .unwrap_or_default();
        let old_shape = format!(
            "{{\"max_tokens\":42,\"messages\":[{{\"content\":\"Hello\",\"role\":\"user\"}}],\"model\":\"{KIMI_MODEL}\"{temperature}}}"
        );
        assert_eq!(String::from_utf8(bytes)?, old_shape, "{case}");
    }
    Ok(())
}

#[test]
fn kimi_other_providers_keep_chat_bodies() -> TestResult {
    for (case, temperature, effort) in CASES {
        let (header, bytes) = golden("", "openai", case)?;
        assert_eq!(
            header,
            format!("# case={case} provider=openai model={OPENAI_MODEL} captured-at={CAPTURED_AT}")
        );
        assert_eq!(
            live_body("openai", temperature, effort)?,
            bytes,
            "{case}: the OpenAI Chat body changed"
        );
    }
    Ok(())
}

/// Answers every POST with `reply`, counting calls and keeping the body.
struct Counting {
    calls: AtomicUsize,
    body: Mutex<Vec<u8>>,
    reply: Vec<u8>,
}

impl Counting {
    fn new(reply: Vec<u8>) -> Arc<Self> {
        Arc::new(Self {
            calls: AtomicUsize::new(0),
            body: Mutex::default(),
            reply,
        })
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn sent(&self) -> serde_json::Value {
        let body = self.body.lock().unwrap_or_else(|e| e.into_inner());
        serde_json::from_slice(&body).unwrap_or_default()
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
        _: &str,
        body: &[u8],
        _: &[(&str, &str)],
        _: &str,
    ) -> Result<HttpExchange, IoError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        *self.body.lock().unwrap_or_else(|e| e.into_inner()) = body.to_vec();
        Ok(HttpExchange {
            status: 200,
            body: self.reply.clone(),
            header: None,
        })
    }
}

const PROMPT: &str = "PROMPT-TEXT-MARKER";

fn kimi_request(
    temperature: Option<f32>,
    effort: Option<Effort>,
    if_unsatisfiable: Unsatisfiable,
    pin: Option<&str>,
) -> InferenceRequest {
    InferenceRequest::new(
        1,
        CapabilityToken::new(TokenId::ZERO, 1, 0, [0; 64]),
        PROMPT.into(),
        InferenceOptions {
            max_tokens: 42,
            temperature,
            model_id: pin.map(str::to_owned),
        },
        None,
        vec![],
    )
    .with_reasoning(ReasoningIntent {
        effort,
        if_unsatisfiable,
    })
}

fn kimi_on(transport: &Arc<Counting>) -> Res<OpenAiProvider> {
    chat_driver("kimi", transport.clone())
}

/// One Kimi call: the wire body it sent and what it recorded as applied.
fn kimi_call(
    temperature: Option<f32>,
    effort: Option<Effort>,
) -> Res<(serde_json::Value, AppliedParams)> {
    let transport = Counting::new(chat_reply(KIMI_MODEL));
    let slot: Arc<OnceLock<ModelObservation>> = Arc::default();
    let req = kimi_request(temperature, effort, Unsatisfiable::DegradeAndRecord, None)
        .with_model_observation(Arc::clone(&slot));
    kimi_on(&transport)?.complete(&req)?;
    assert_eq!(transport.calls(), 1);
    let observation = slot.get().ok_or("the driver published nothing")?;
    let Applied::Recorded(applied) = &observation.applied else {
        return Err("not recorded".into());
    };
    Ok((transport.sent(), applied.clone()))
}

fn keys(body: &serde_json::Value) -> Vec<&str> {
    let mut keys: Vec<&str> = body
        .as_object()
        .map(|map| map.keys().map(String::as_str).collect())
        .unwrap_or_default();
    keys.sort_unstable();
    keys
}

#[test]
fn kimi_reasoning_wire_supported_effort_is_sent() -> TestResult {
    for (effort, level) in [
        (Effort::Low, "low"),
        (Effort::High, "high"),
        (Effort::Max, "max"),
    ] {
        let (body, applied) = kimi_call(None, Some(effort))?;
        assert_eq!(body["reasoning_effort"], level);
        assert_eq!(body["max_completion_tokens"], 42);
        assert_eq!(
            keys(&body),
            [
                "max_completion_tokens",
                "messages",
                "model",
                "reasoning_effort"
            ],
            "{level}: no max_tokens, temperature, top_p, n, presence_penalty, frequency_penalty"
        );
        assert_eq!(applied.effort, Some(effort));
        assert!(applied.degradations.is_empty(), "{level}");
        assert_eq!(applied.thinking, ThinkingApplied::On);
        assert_eq!(applied.wire_output_cap, 42);
        assert_eq!(applied.profile_source, "xtask/model-profiles.toml");
        assert_eq!(applied.profile_verified.as_deref(), Some("2026-12-15"));
    }
    Ok(())
}

#[test]
fn kimi_reasoning_wire_default_intent_sends_no_effort() -> TestResult {
    let (body, applied) = kimi_call(None, None)?;
    assert_eq!(keys(&body), ["max_completion_tokens", "messages", "model"]);
    assert_eq!(applied.effort, None);
    assert!(applied.degradations.is_empty());
    assert_eq!(applied.thinking, ThinkingApplied::On);
    Ok(())
}

#[test]
fn kimi_reasoning_wire_unsupported_effort_is_not_mapped() -> TestResult {
    for effort in [Effort::Minimal, Effort::Medium, Effort::XHigh] {
        let (body, applied) = kimi_call(None, Some(effort))?;
        assert!(body.get("reasoning_effort").is_none(), "{effort:?}");
        assert_eq!(applied.degradations, [Degradation::EffortNotCarried]);
        assert_eq!(applied.effort, None, "{effort:?}");
    }
    let (body, applied) = kimi_call(None, Some(Effort::Off))?;
    assert!(body.get("reasoning_effort").is_none());
    assert_eq!(applied.degradations, [Degradation::ThinkingOffUnavailable]);
    assert_eq!(applied.effort, None);
    assert_eq!(applied.thinking, ThinkingApplied::On);
    Ok(())
}

#[test]
fn kimi_reasoning_wire_refuse_makes_zero_calls() -> TestResult {
    let cases = [
        (None, Some(Effort::Minimal), "effort_not_carried"),
        (None, Some(Effort::Medium), "effort_not_carried"),
        (None, Some(Effort::XHigh), "effort_not_carried"),
        (None, Some(Effort::Off), "thinking_off_unavailable"),
        (Some(0.25), None, "sampling_not_sent"),
        (Some(0.0), Some(Effort::High), "sampling_not_sent"),
    ];
    for (temperature, effort, reason) in cases {
        let refused = kimi_request(temperature, effort, Unsatisfiable::Refuse, None);
        let transport = Counting::new(chat_reply(KIMI_MODEL));
        let driver = kimi_on(&transport)?;
        for result in [
            driver.complete(&refused).map(drop),
            driver.complete_recorded(&refused).map(drop),
            driver.check_intent(&refused),
            driver.check_recording(&refused),
        ] {
            let Err(ProviderError::Serde(message)) = result else {
                return Err(format!("{effort:?}/{temperature:?} was not refused").into());
            };
            assert!(
                !message.contains(KIMI_MODEL) && message.contains(reason),
                "{message}"
            );
            assert!(!message.contains("kimi-secret") && !message.contains(PROMPT));
        }
        assert_eq!(transport.calls(), 0, "{effort:?}/{temperature:?}");

        // The same request is otherwise valid: it goes out when it may degrade.
        let allowed = kimi_request(temperature, effort, Unsatisfiable::DegradeAndRecord, None);
        driver.check_intent(&allowed)?;
        driver.complete(&allowed)?;
        assert_eq!(transport.calls(), 1, "{effort:?}/{temperature:?}");
    }
    // Refuse costs nothing when the intent is honored.
    let honored = kimi_request(None, Some(Effort::High), Unsatisfiable::Refuse, None);
    let transport = Counting::new(chat_reply(KIMI_MODEL));
    let driver = kimi_on(&transport)?;
    driver.check_intent(&honored)?;
    driver.complete(&honored)?;
    assert_eq!(transport.calls(), 1);
    Ok(())
}

#[test]
fn kimi_reasoning_wire_temperature_is_omitted_and_recorded() -> TestResult {
    for temperature in [0.0, 0.25] {
        let (body, applied) = kimi_call(Some(temperature), None)?;
        assert!(body.get("temperature").is_none(), "{temperature}");
        assert_eq!(applied.degradations, [Degradation::SamplingNotSent]);
        assert!(!applied.greedy_applied, "{temperature}");
    }
    // Thinking is resolved before sampling.
    let (_, applied) = kimi_call(Some(0.25), Some(Effort::Medium))?;
    assert_eq!(
        applied.degradations,
        [Degradation::EffortNotCarried, Degradation::SamplingNotSent]
    );
    Ok(())
}

#[test]
fn kimi_reasoning_wire_unresolved_model_is_refused_before_any_call() -> TestResult {
    let transport = Counting::new(chat_reply(KIMI_MODEL));
    let driver = kimi_on(&transport)?;
    let pinned = kimi_request(
        None,
        Some(Effort::High),
        Unsatisfiable::DegradeAndRecord,
        Some("kimi-k3-pro"),
    );
    assert!(matches!(
        driver.complete(&pinned),
        Err(ProviderError::ModelPinRefused)
    ));
    assert!(matches!(
        driver.check_intent(&pinned),
        Err(ProviderError::ModelPinRefused)
    ));
    assert_eq!(transport.calls(), 0);
    Ok(())
}

#[test]
fn kimi_reasoning_wire_reasoning_content_is_never_the_answer() -> TestResult {
    let transport = Counting::new(std::fs::read(
        "tests/fixtures/kimi_reasoning_response.json",
    )?);
    let slot: Arc<OnceLock<ModelObservation>> = Arc::default();
    let req = kimi_request(
        None,
        Some(Effort::High),
        Unsatisfiable::DegradeAndRecord,
        None,
    )
    .with_model_observation(Arc::clone(&slot));
    let response = kimi_on(&transport)?.complete(&req)?;
    assert_eq!(response.text, "Hello Kimi");
    assert_eq!(
        (response.usage.input_tokens, response.usage.output_tokens),
        (5, 8)
    );
    assert_eq!(slot.get().and_then(|o| o.reasoning_tokens), Some(5));

    // A reply without the breakdown reports none.
    let transport = Counting::new(std::fs::read("tests/fixtures/kimi_success_response.json")?);
    let slot: Arc<OnceLock<ModelObservation>> = Arc::default();
    let req = kimi_request(None, None, Unsatisfiable::DegradeAndRecord, None)
        .with_model_observation(Arc::clone(&slot));
    kimi_on(&transport)?.complete(&req)?;
    assert_eq!(slot.get().map(|o| o.reasoning_tokens), Some(None));
    Ok(())
}

#[test]
fn kimi_body_delta_is_exactly_the_stated_one() -> TestResult {
    for (case, temperature, effort) in CASES {
        let (_, before) = golden("", "kimi", case)?;
        let mut expected: serde_json::Value = serde_json::from_slice(&before)?;
        let map = expected.as_object_mut().ok_or("body is an object")?;
        let cap = map.remove("max_tokens").ok_or("before has max_tokens")?;
        map.insert("max_completion_tokens".into(), cap);
        map.remove("temperature");
        if let Some(effort) = effort {
            map.insert("reasoning_effort".into(), effort.as_str().into());
        }
        let live = live_body("kimi", temperature, effort)?;
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&live)?,
            expected,
            "{case}: the body differs from the before body by more than the stated delta"
        );
        let (header, after) = golden("after_", "kimi", case)?;
        assert_eq!(
            header,
            format!("# case={case} provider=kimi model={KIMI_MODEL} cutover-base=a62c755c")
        );
        assert_eq!(live, after, "{case}: the reviewed after golden");
    }
    Ok(())
}

/// A credential that equals the configured model id with a request that
/// would also be refused for its sampling or reasoning intent: every entry
/// point gives the one model refusal, never echoes the credential, and never
/// reaches the transport.
#[test]
fn a_credential_equal_to_the_model_is_refused_identically_without_transport() -> TestResult {
    fn refusals(provider: &dyn Provider, req: &InferenceRequest) -> [String; 4] {
        let text =
            |r: Result<(), ProviderError>| r.err().map(|e| e.to_string()).unwrap_or_default();
        [
            text(provider.complete(req).map(drop)),
            text(provider.check_intent(req)),
            text(provider.check_recording(req)),
            text(provider.complete_recorded(req).map(drop)),
        ]
    }

    let kimi_transport = Counting::new(chat_reply(KIMI_MODEL));
    let kimi = OpenAiProvider::compatible(
        "kimi",
        SecretKey::KimiApiKey,
        maos_domain::outbound::fixture::policed(kimi_transport.clone()),
        "https://test.invalid".into(),
        KIMI_MODEL.into(),
        Some(Arc::new(Store(SecretKey::KimiApiKey, KIMI_MODEL.into()))),
    )?;
    let kimi_req = kimi_request(Some(0.25), None, Unsatisfiable::Refuse, None);

    let gemini_model = "gemini-3.5-flash-lite";
    let gemini_transport = Counting::new(Vec::new());
    let gemini = maos_providers::GeminiProvider::with_api_key(
        maos_domain::outbound::fixture::policed(gemini_transport.clone()),
        "https://test.invalid".into(),
        gemini_model.into(),
        gemini_model.into(),
    )?;
    let gemini_req = kimi_request(None, Some(Effort::High), Unsatisfiable::Refuse, None);

    for (name, provider, req, credential, calls) in [
        (
            "kimi",
            &kimi as &dyn Provider,
            &kimi_req,
            KIMI_MODEL,
            &kimi_transport,
        ),
        (
            "gemini",
            &gemini as &dyn Provider,
            &gemini_req,
            gemini_model,
            &gemini_transport,
        ),
    ] {
        let all = refusals(provider, req);
        assert!(!all[0].is_empty(), "{name}: the request was admitted");
        assert!(all.iter().all(|r| *r == all[0]), "{name}: {all:?}");
        assert!(all.iter().all(|r| !r.contains(credential)), "{name}");
        assert_eq!(calls.calls(), 0, "{name}: the transport was reached");
    }
    Ok(())
}
