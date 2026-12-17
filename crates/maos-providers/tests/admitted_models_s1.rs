#![forbid(unsafe_code)]
//! S1 (operator ruling Q6) — a driver serves the requested admitted model, and
//! a model outside the admitted set is refused before any transport call.
//!
//! Fake local transport only: it counts calls and keeps the last wire body.
use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{InferenceOptions, InferenceRequest};
use maos_domain::ports::io_subsystem::{HttpExchange, IoError};
use maos_domain::ports::IoSubsystemPort;
use maos_domain::ports::{SecretDeleteStatus, SecretKey, SecretStore, SecretStoreError};
use maos_providers::{
    AdmittedModels, AnthropicProvider, GeminiProvider, OllamaProvider, OpenAiProvider, Provider,
    ProviderError,
};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

struct Wire {
    calls: AtomicUsize,
    last: Mutex<(String, Vec<u8>)>,
    reply: Vec<u8>,
}

impl Wire {
    fn new(reply: Value) -> Arc<Self> {
        Arc::new(Self {
            calls: AtomicUsize::new(0),
            last: Mutex::default(),
            reply: serde_json::to_vec(&reply).unwrap(),
        })
    }
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
    fn body(&self) -> Value {
        serde_json::from_slice(&self.last.lock().unwrap().1).expect("a JSON request body")
    }
    fn url(&self) -> String {
        self.last.lock().unwrap().0.clone()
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
        url: &str,
        body: &[u8],
        _: &[(&str, &str)],
        _: &str,
    ) -> Result<HttpExchange, IoError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        *self.last.lock().unwrap() = (url.into(), body.into());
        // `"$echo"` in a canned reply stands for the model the request named,
        // as the Messages API echoes the model that served the call.
        let served = serde_json::from_slice::<Value>(body)
            .ok()
            .and_then(|b| b["model"].as_str().map(str::to_owned));
        let reply = match served {
            Some(model) => String::from_utf8_lossy(&self.reply)
                .replace("$echo", &model)
                .into_bytes(),
            None => self.reply.clone(),
        };
        Ok(HttpExchange {
            status: 200,
            body: reply,
            header: None,
        })
    }
}

fn request(model: Option<&str>) -> InferenceRequest {
    InferenceRequest::new(
        1,
        CapabilityToken::new(TokenId::ZERO, 1, 0, [0; 64]),
        "Answer with one word.".into(),
        InferenceOptions {
            max_tokens: 64,
            temperature: None,
            model_id: model.map(Into::into),
            ..Default::default()
        },
        None,
        vec![],
    )
}

fn anthropic_reply() -> Value {
    json!({
        "model": "$echo",
        "content": [{ "type": "text", "text": "ok" }],
        "stop_reason": "end_turn",
        "usage": { "input_tokens": 1, "output_tokens": 1 }
    })
}

fn anthropic(wire: &Arc<Wire>) -> AnthropicProvider {
    AnthropicProvider::with_api_key(
        wire.clone(),
        "https://test.invalid".into(),
        "claude-haiku-5-5".into(),
        "sk-ant-api03-fixture".into(),
    )
    .unwrap()
}

#[test]
fn openai_serves_and_attributes_the_requested_model_else_its_configured_one() {
    let reply = json!({
        "model": "$echo",
        "choices": [{ "message": { "content": "ok" }, "finish_reason": "stop" }],
        "usage": { "prompt_tokens": 1, "completion_tokens": 1 }
    });
    let wire = Wire::new(reply);
    let driver = OpenAiProvider::with_api_key(
        wire.clone(),
        "https://test.invalid".into(),
        "gpt-4o-mini".into(),
        "sk-openai-fixture".into(),
    )
    .unwrap();
    let pinned = driver.complete(&request(Some("gpt-5.6-luna"))).unwrap();
    assert_eq!(wire.body()["model"], "gpt-5.6-luna");
    assert_eq!(
        pinned.provider_attribution.model_id.as_deref(),
        Some("gpt-5.6-luna")
    );
    let default = driver.complete(&request(None)).unwrap();
    assert_eq!(wire.body()["model"], "gpt-4o-mini");
    assert_eq!(
        default.provider_attribution.model_id.as_deref(),
        Some("gpt-4o-mini")
    );
}

#[test]
fn ollama_serves_and_attributes_the_requested_model_else_its_configured_one() {
    let wire = Wire::new(json!({
        "model": "$echo",
        "message": { "content": "ok" },
        "done_reason": "stop",
        "prompt_eval_count": 1,
        "eval_count": 1
    }));
    // `llama3.1:8b` is the only catalogued Ollama id, so the configured default
    // is an unusable one: a pin is served by the pin, the default never is.
    let driver = OllamaProvider::new(
        wire.clone(),
        "http://ollama.invalid".into(),
        "qwen3:8b".into(),
    )
    .unwrap();
    let pinned = driver.complete(&request(Some("llama3.1:8b"))).unwrap();
    assert_eq!(wire.body()["model"], "llama3.1:8b");
    assert_eq!(
        pinned.provider_attribution.model_id.as_deref(),
        Some("llama3.1:8b")
    );
    let error = driver
        .complete(&request(None))
        .expect_err("unusable default");
    assert!(matches!(error, ProviderError::Unconfigured), "{error:?}");
    assert_eq!(wire.calls(), 1);
    // And the reverse: a usable default serves; an uncatalogued pin is refused.
    let driver = OllamaProvider::new(
        wire.clone(),
        "http://ollama.invalid".into(),
        "llama3.1:8b".into(),
    )
    .unwrap();
    driver.complete(&request(None)).unwrap();
    assert_eq!(wire.body()["model"], "llama3.1:8b");
    let error = driver
        .complete(&request(Some("qwen3:8b")))
        .expect_err("uncatalogued pin");
    assert!(matches!(error, ProviderError::ModelPinRefused), "{error:?}");
    assert_eq!(wire.calls(), 2);
}

#[test]
fn anthropic_serves_the_requested_model_else_its_configured_one() {
    let wire = Wire::new(anthropic_reply());
    let driver = anthropic(&wire);
    let pinned = driver
        .complete(&request(Some("claude-sonnet-5-5")))
        .unwrap();
    assert_eq!(wire.body()["model"], "claude-sonnet-5-5");
    assert_eq!(
        pinned.provider_attribution.model_id.as_deref(),
        Some("claude-sonnet-5-5")
    );
    driver.complete(&request(None)).unwrap();
    assert_eq!(wire.body()["model"], "claude-haiku-5-5");
}

#[test]
fn one_configured_anthropic_provider_serves_the_workflow_default_and_the_pinned_judge() {
    let wire = Wire::new(anthropic_reply());
    let admitted = ["claude-haiku-5-5", "claude-sonnet-5-5"]
        .map(String::from)
        .to_vec();
    let driver = AdmittedModels::new(anthropic(&wire), admitted);
    let workflow = driver.complete(&request(None)).unwrap();
    assert_eq!(wire.body()["model"], "claude-haiku-5-5");
    assert_eq!(
        workflow.provider_attribution.model_id.as_deref(),
        Some("claude-haiku-5-5")
    );
    let judge = driver
        .complete(&request(Some("claude-sonnet-5-5")))
        .unwrap();
    assert_eq!(wire.body()["model"], "claude-sonnet-5-5");
    assert_eq!(
        judge.provider_attribution.model_id.as_deref(),
        Some("claude-sonnet-5-5")
    );
    assert_eq!(wire.calls(), 2);
}

#[test]
fn a_model_outside_the_admitted_set_is_refused_before_any_transport_call() {
    let wire = Wire::new(anthropic_reply());
    let driver = AdmittedModels::new(
        anthropic(&wire),
        ["claude-haiku-5-5", "claude-sonnet-5-5"]
            .map(String::from)
            .to_vec(),
    );
    let refusal = driver
        .complete(&request(Some("claude-3-haiku-20240307")))
        .expect_err("a retired model is not admitted");
    assert!(
        matches!(&refusal, ProviderError::ModelPinRefused),
        "{refusal:?}"
    );
    assert_eq!(wire.calls(), 0, "no byte reached the transport");
}

#[test]
fn gemini_keeps_its_single_model_rule_so_a_pin_must_equal_the_configured_model() {
    let wire = Wire::new(json!({
        "modelVersion": "gemini-3.5-flash-lite",
        "candidates": [{
            "finishReason": "STOP",
            "content": { "parts": [{ "text": "ok" }] }
        }],
        "usageMetadata": { "promptTokenCount": 1, "candidatesTokenCount": 1 }
    }));
    let driver = GeminiProvider::with_api_key(
        wire.clone(),
        "https://test.invalid".into(),
        "gemini-3.5-flash-lite".into(),
        "gemini-fixture-key".into(),
    )
    .unwrap();
    let equal = driver
        .complete(&request(Some("gemini-3.5-flash-lite")))
        .unwrap();
    assert!(wire
        .url()
        .contains("/models/gemini-3.5-flash-lite:generateContent"));
    assert_eq!(
        equal.provider_attribution.model_id.as_deref(),
        Some("gemini-3.5-flash-lite")
    );
    let other = driver
        .complete(&request(Some("gemini-3.8-flash")))
        .expect_err("a different Gemini model is refused");
    assert!(matches!(other, ProviderError::ModelPinRefused), "{other:?}");
    assert_eq!(
        wire.calls(),
        1,
        "the refused request never reached the wire"
    );
}

// ---- S3c: strict model resolution across the five real driver identities ----

struct Store(SecretKey, String);

impl SecretStore for Store {
    fn get(&self, key: SecretKey) -> Result<Option<String>, SecretStoreError> {
        assert_eq!(key, self.0);
        Ok(Some(self.1.clone()))
    }
    fn put(&self, _: SecretKey, _: &str) -> Result<(), SecretStoreError> {
        panic!("unexpected put")
    }
    fn delete(&self, _: SecretKey) -> Result<SecretDeleteStatus, SecretStoreError> {
        panic!("unexpected delete")
    }
    fn is_healthy(&self) -> bool {
        true
    }
}

/// `(driver identity, catalog default)` for every real driver. Kimi is the
/// OpenAI wire under its own identity.
const DRIVERS: [(&str, &str); 5] = [
    ("anthropic", "claude-haiku-5-5"),
    ("openai", "gpt-4o-mini"),
    ("gemini", "gemini-3.5-flash-lite"),
    ("kimi", "kimi-k3.1-pro"),
    ("ollama", "llama3.1:8b"),
];

/// Audit-safe ids no catalog entry covers, below a family baseline, or both.
const UNLISTED: [(&str, &str); 5] = [
    ("anthropic", "claude-mythos-5-2"),
    ("openai", "gpt-5.5-luna"),
    ("gemini", "gemini-3.4-flash-lite"),
    ("kimi", "kimi-k3-pro"),
    ("ollama", "qwen3:8b"),
];

fn reply(identity: &str, default: &str) -> Value {
    match identity {
        "anthropic" => anthropic_reply(),
        "openai" | "kimi" => json!({
            "model": "$echo",
            "choices": [{ "message": { "content": "ok" }, "finish_reason": "stop" }],
            "usage": { "prompt_tokens": 1, "completion_tokens": 1 }
        }),
        "gemini" => json!({
            "modelVersion": default,
            "candidates": [{
                "finishReason": "STOP",
                "content": { "parts": [{ "text": "ok" }] }
            }],
            "usageMetadata": { "promptTokenCount": 1, "candidatesTokenCount": 1 }
        }),
        "ollama" => json!({
            "model": "$echo",
            "message": { "content": "ok" },
            "done_reason": "stop",
            "prompt_eval_count": 1,
            "eval_count": 1
        }),
        other => panic!("unknown identity {other}"),
    }
}

/// The real driver for `identity` configured with `default`, over a counting
/// fake transport (no network).
fn driver(identity: &str, default: &str) -> (Arc<Wire>, Box<dyn Provider>) {
    let wire = Wire::new(reply(identity, default));
    let url = String::from("https://test.invalid");
    let default = String::from(default);
    let provider: Box<dyn Provider> = match identity {
        "anthropic" => Box::new(
            AnthropicProvider::with_api_key(
                wire.clone(),
                url,
                default,
                "sk-ant-api03-fixture".into(),
            )
            .unwrap(),
        ),
        "openai" => Box::new(
            OpenAiProvider::with_api_key(wire.clone(), url, default, "sk-openai-fixture".into())
                .unwrap(),
        ),
        "gemini" => Box::new(
            GeminiProvider::with_api_key(wire.clone(), url, default, "gemini-fixture-key".into())
                .unwrap(),
        ),
        "kimi" => Box::new(
            OpenAiProvider::compatible(
                "kimi",
                SecretKey::KimiApiKey,
                wire.clone(),
                url,
                default,
                Some(Arc::new(Store(SecretKey::KimiApiKey, "kimi-secret".into()))),
            )
            .unwrap(),
        ),
        "ollama" => Box::new(OllamaProvider::new(wire.clone(), url, default).unwrap()),
        other => panic!("unknown identity {other}"),
    };
    (wire, provider)
}

/// All three methods refuse `req` — `ModelPinRefused` for a pin,
/// `Unconfigured` for an unusable configured default — with no transport call.
fn assert_refused(wire: &Wire, provider: &dyn Provider, req: &InferenceRequest, label: &str) {
    let pinned = req.options.model_id.is_some();
    let before = wire.calls();
    for result in [
        provider.complete(req).map(drop),
        provider.check_recording(req),
        provider.complete_recorded(req).map(drop),
    ] {
        match result {
            Err(ProviderError::ModelPinRefused) if pinned => {}
            Err(ProviderError::Unconfigured) if !pinned => {}
            other => panic!("{label}: unexpected {other:?}"),
        }
    }
    assert_eq!(wire.calls(), before, "{label}: a refusal reached the wire");
}

#[test]
fn every_driver_serves_its_catalog_default_under_its_own_identity() {
    for (identity, default) in DRIVERS {
        let (wire, provider) = driver(identity, default);
        let response = provider.complete(&request(None)).unwrap();
        assert_eq!(response.provider_attribution.provider_id, identity);
        assert_eq!(
            response.provider_attribution.model_id.as_deref(),
            Some(default),
            "{identity}"
        );
        provider.check_recording(&request(None)).unwrap();
        assert_eq!(wire.calls(), 1, "{identity}: check_recording never posts");
    }
}

#[test]
fn an_uncatalogued_or_below_baseline_pin_is_refused_by_every_driver_with_zero_io() {
    for ((identity, default), (_, unlisted)) in DRIVERS.into_iter().zip(UNLISTED) {
        let (wire, provider) = driver(identity, default);
        for pin in [unlisted, "unlisted-model-9", "claude-3-haiku-20240307"] {
            assert_refused(&wire, &*provider, &request(Some(pin)), identity);
        }
        assert_eq!(wire.calls(), 0, "{identity}");
        // A refusal does not poison the driver: the default is still served.
        provider.complete(&request(None)).unwrap();
        assert_eq!(wire.calls(), 1, "{identity}");
    }
}

#[test]
fn an_unusable_configured_default_is_unconfigured_for_every_driver_with_zero_io() {
    for (identity, unlisted) in UNLISTED {
        let (wire, provider) = driver(identity, unlisted);
        assert_refused(&wire, &*provider, &request(None), identity);
        // For Gemini this also proves catalog refusal after its pin matches
        // the configured selector, rather than failing the equality check.
        assert_refused(&wire, &*provider, &request(Some(unlisted)), identity);
        assert_eq!(wire.calls(), 0, "{identity}");
    }
}

#[test]
fn forward_and_exact_only_ids_are_accepted_but_are_not_implicitly_admitted() {
    // Valid forward family ids (above the family baseline, not declared) and an
    // exact-only id are served by the bare driver, under the pin.
    for (identity, default, pin) in [
        ("anthropic", "claude-haiku-5-5", "claude-sonnet-5-6"),
        ("openai", "gpt-4o-mini", "gpt-5.7-luna"),
        ("openai", "gpt-4o-mini", "gpt-4o-mini-2024-07-18"),
        ("kimi", "kimi-k3.1-pro", "kimi-k3.2-pro"),
        ("ollama", "llama3.1:8b", "llama3.1:8b"),
    ] {
        let (wire, provider) = driver(identity, default);
        let served = provider.complete(&request(Some(pin))).unwrap();
        assert_eq!(wire.body()["model"], pin, "{identity} {pin}");
        assert_eq!(
            served.provider_attribution.model_id.as_deref(),
            Some(pin),
            "{identity} {pin}"
        );
    }
    // Gemini keeps one model: a forward configured model is served when pinned
    // to itself, and a different valid forward id is not.
    let (wire, provider) = driver("gemini", "gemini-3.6-flash-lite");
    provider
        .complete(&request(Some("gemini-3.6-flash-lite")))
        .unwrap();
    assert_refused(
        &wire,
        &*provider,
        &request(Some("gemini-3.7-flash-lite")),
        "gemini",
    );

    // The Host manifest allowlist is separate: a valid forward id outside it is
    // refused before the driver, with no transport call; admitting it serves it.
    let admitted = ["claude-haiku-5-5", "claude-sonnet-5-5"]
        .map(String::from)
        .to_vec();
    let wire = Wire::new(anthropic_reply());
    let host = AdmittedModels::new(anthropic(&wire), admitted.clone());
    assert_refused(&wire, &host, &request(Some("claude-sonnet-5-6")), "forward");
    let mut with_forward = admitted;
    with_forward.push("claude-sonnet-5-6".into());
    let host = AdmittedModels::new(anthropic(&wire), with_forward);
    host.complete(&request(Some("claude-sonnet-5-6"))).unwrap();
    assert_eq!(wire.body()["model"], "claude-sonnet-5-6");
    assert_eq!(wire.calls(), 1);
}

#[test]
fn the_driver_refuses_an_admitted_id_it_cannot_resolve() {
    // Admission is necessary, not sufficient: an id the manifest allows but no
    // profile covers (below baseline, or never catalogued) is still refused.
    let wire = Wire::new(anthropic_reply());
    let host = AdmittedModels::new(
        anthropic(&wire),
        ["claude-haiku-4-4", "claude-mythos-5-2", "claude-haiku-5-5"]
            .map(String::from)
            .to_vec(),
    );
    for pin in ["claude-haiku-4-4", "claude-mythos-5-2"] {
        assert_refused(&wire, &host, &request(Some(pin)), pin);
    }
    host.complete(&request(Some("claude-haiku-5-5"))).unwrap();
    assert_eq!(wire.calls(), 1);
}

#[test]
fn a_provider_only_serves_the_models_of_its_own_provider() {
    // The same wire (OpenAI) under two identities: a Kimi id is no OpenAI model
    // and an OpenAI id is no Kimi model.
    for (identity, default, foreign) in [
        ("openai", "gpt-4o-mini", "kimi-k3.1-pro"),
        ("kimi", "kimi-k3.1-pro", "gpt-5.6-luna"),
        ("anthropic", "claude-haiku-5-5", "gpt-5.6-luna"),
    ] {
        let (wire, provider) = driver(identity, default);
        assert_refused(&wire, &*provider, &request(Some(foreign)), identity);
        assert_eq!(wire.calls(), 0, "{identity}");
    }
}
