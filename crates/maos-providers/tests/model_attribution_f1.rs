#![forbid(unsafe_code)]
//! Model identity is evidence from one wire exchange, not a request-side guess.
//! The transport is entirely local and returns only the canned reply.
#[allow(dead_code)]
#[path = "support/wire204.rs"]
mod support;

use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{
    Applied, InferenceOptions, InferenceRequest, ModelObservation, TokenUsage,
};
use maos_domain::ports::io_subsystem::{HttpExchange, IoError};
use maos_domain::ports::{IoSubsystemPort, SecretKey};
use maos_providers::{
    AnthropicProvider, GeminiProvider, OllamaProvider, OpenAiProvider, Provider, ProviderError,
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, OnceLock};
use support::Store;

const API_KEY: &str = "syntheticfixturecredential123456";

#[derive(Clone, Copy, Debug)]
enum Kind {
    Anthropic,
    OpenAi,
    Kimi,
    Gemini,
    Ollama,
}

const KINDS: [Kind; 5] = [
    Kind::Anthropic,
    Kind::OpenAi,
    Kind::Kimi,
    Kind::Gemini,
    Kind::Ollama,
];

impl Kind {
    fn id(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
            Self::Kimi => "kimi",
            Self::Gemini => "gemini",
            Self::Ollama => "ollama",
        }
    }
    /// A model the reviewed profile knows for this provider.
    fn default_model(self) -> &'static str {
        match self {
            Self::Anthropic => "claude-haiku-5-5",
            Self::OpenAi => "gpt-4o-mini",
            Self::Kimi => "kimi-k3.1-pro",
            Self::Gemini => "gemini-3.5-flash-lite",
            Self::Ollama => "llama3.1:8b",
        }
    }
    /// A known model other than [`Self::default_model`], where the profile
    /// knows two (Gemini only serves its configured model, and the profile
    /// lists one Ollama model).
    fn pin_model(self) -> &'static str {
        match self {
            Self::Anthropic => "claude-sonnet-5-5",
            Self::OpenAi => "gpt-4o-mini-2024-07-18",
            Self::Kimi => "kimi-k3.2-pro",
            Self::Gemini | Self::Ollama => self.default_model(),
        }
    }
    fn field(self) -> &'static str {
        if matches!(self, Self::Gemini) {
            "modelVersion"
        } else {
            "model"
        }
    }
    fn reply(self) -> Value {
        match self {
            Self::Anthropic => {
                json!({"content":[{"type":"text","text":"answer"}],"stop_reason":"end_turn","usage":{"input_tokens":11,"output_tokens":7}})
            }
            Self::OpenAi | Self::Kimi => {
                json!({"choices":[{"message":{"content":"answer"},"finish_reason":"stop"}],"usage":{"prompt_tokens":11,"completion_tokens":7}})
            }
            Self::Gemini => {
                json!({"candidates":[{"content":{"parts":[{"text":"answer"}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":11,"candidatesTokenCount":4,"thoughtsTokenCount":3}})
            }
            Self::Ollama => {
                json!({"message":{"content":"answer"},"done_reason":"stop","prompt_eval_count":11,"eval_count":7})
            }
        }
    }
    fn driver(self, wire: Arc<Wire>, default: &str) -> Box<dyn Provider> {
        self.keyed_driver(wire, default, API_KEY)
    }
    fn keyed_driver(self, wire: Arc<Wire>, default: &str, key: &str) -> Box<dyn Provider> {
        let url = "https://test.invalid".to_owned();
        match self {
            Self::Anthropic => Box::new(
                AnthropicProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(wire),
                    url,
                    default.into(),
                    key.into(),
                )
                .unwrap(),
            ),
            Self::OpenAi => Box::new(
                OpenAiProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(wire),
                    url,
                    default.into(),
                    key.into(),
                )
                .unwrap(),
            ),
            Self::Kimi => Box::new(
                OpenAiProvider::compatible(
                    "kimi",
                    SecretKey::KimiApiKey,
                    maos_domain::outbound::fixture::policed(wire),
                    url,
                    default.into(),
                    Some(Arc::new(Store(SecretKey::KimiApiKey, key.into()))),
                )
                .unwrap(),
            ),
            Self::Gemini => Box::new(
                GeminiProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(wire),
                    url,
                    default.into(),
                    key.into(),
                )
                .unwrap(),
            ),
            Self::Ollama => Box::new(
                OllamaProvider::new(
                    maos_domain::outbound::fixture::policed(wire),
                    url,
                    default.into(),
                )
                .unwrap(),
            ),
        }
    }
}

struct Wire {
    reply: Vec<u8>,
    exchanges: Mutex<Vec<(String, Value)>>,
}
impl Wire {
    fn new(reply: &Value) -> Arc<Self> {
        Arc::new(Self {
            reply: serde_json::to_vec(reply).unwrap(),
            exchanges: Mutex::new(Vec::new()),
        })
    }
    fn assert_sent(&self, kind: Kind, model: &str) {
        let exchanges = self.exchanges.lock().unwrap();
        assert_eq!(exchanges.len(), 1, "{kind:?}: one exchange only");
        let (url, body) = &exchanges[0];
        if matches!(kind, Kind::Gemini) {
            assert!(
                url.contains(&format!("/models/{model}:generateContent")),
                "{url}"
            );
        } else {
            assert_eq!(body["model"], model, "{kind:?}");
        }
    }
}
impl IoSubsystemPort for Wire {
    fn http_get(&self, _: &str) -> Result<Vec<u8>, IoError> {
        panic!("unexpected GET")
    }
    fn http_post(&self, _: &str, _: &[u8], _: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
        panic!("unexpected POST")
    }
    fn http_post_exchange(
        &self,
        url: &str,
        body: &[u8],
        _: &[(&str, &str)],
        _: &str,
    ) -> Result<HttpExchange, IoError> {
        self.exchanges
            .lock()
            .unwrap()
            .push((url.into(), serde_json::from_slice(body).unwrap()));
        Ok(HttpExchange {
            status: 200,
            body: self.reply.clone(),
            header: None,
        })
    }
}

fn request(pin: Option<&str>) -> InferenceRequest {
    InferenceRequest::new(
        1,
        CapabilityToken::new(TokenId::ZERO, 1, 0, [0; 64]),
        "Hello".into(),
        InferenceOptions {
            max_tokens: 42,
            temperature: None,
            model_id: pin.map(str::to_owned),
        },
        None,
        vec![],
    )
}

#[test]
fn exact_wire_identity_is_observed_for_defaults_and_pins() {
    for kind in KINDS {
        for pin in [None, Some(kind.pin_model())] {
            // Gemini only permits a pin equal to its configured model; the
            // profile lists one Ollama model, so its pin is served over a
            // configured default the profile does not know.
            let default = match (kind, pin) {
                (Kind::Gemini, Some(pin)) => pin,
                (Kind::Ollama, Some(_)) => "qwen3:8b",
                _ => kind.default_model(),
            };
            let requested = pin.unwrap_or(default);
            let mut reply = kind.reply();
            reply[kind.field()] = json!(requested);
            let wire = Wire::new(&reply);
            let slot = Arc::new(OnceLock::<ModelObservation>::new());
            let req = request(pin).with_model_observation(slot.clone());
            let response = kind.driver(wire.clone(), default).complete(&req).unwrap();
            assert_eq!(response.text, "answer", "{kind:?}");
            assert_eq!(
                (response.usage.input_tokens, response.usage.output_tokens),
                (11, 7),
                "{kind:?}"
            );
            assert_eq!(response.provider_attribution.provider_id, kind.id());
            assert_eq!(
                response.provider_attribution.model_id.as_deref(),
                Some(requested)
            );
            let observation = slot.get().expect("wire observation");
            assert_eq!(observation.provider_id, kind.id());
            assert_eq!(observation.requested_model, requested);
            assert_eq!(observation.returned_model.as_deref(), Some(requested));
            assert_eq!(
                (
                    observation.usage.input_tokens,
                    observation.usage.output_tokens
                ),
                (11, 7),
                "{kind:?}"
            );
            assert!(observation.matches());
            wire.assert_sent(kind, requested);
        }
    }
}

#[test]
fn substituted_or_unusable_identity_refuses_without_capture_but_keeps_wire_usage_for_accounting() {
    for kind in KINDS {
        for returned in [
            Some(json!("other-model")),
            None,
            Some(json!(null)),
            Some(json!(42)),
            Some(json!("")),
            Some(json!("bad model")),
            Some(json!("bad\nmodel")),
            Some(json!("*")),
            Some(json!("x".repeat(257))),
            Some(json!(API_KEY)),
            Some(json!("https://user:password@host.invalid/model")),
        ] {
            let expected = match returned.as_ref().and_then(Value::as_str) {
                Some("other-model") => Some("other-model"),
                Some(value) if value == API_KEY && matches!(kind, Kind::Ollama) => Some(API_KEY),
                _ => None,
            };
            let mut reply = kind.reply();
            if let Some(value) = returned {
                reply[kind.field()] = value;
            }
            let wire = Wire::new(&reply);
            let error = kind
                .driver(wire.clone(), kind.default_model())
                .complete(&request(None))
                .unwrap_err();
            assert!(
                matches!(error, ProviderError::Serde(_)),
                "{kind:?}: {error:?}"
            );
            wire.assert_sent(kind, kind.default_model());

            let wire = Wire::new(&reply);
            let slot = Arc::new(OnceLock::<ModelObservation>::new());
            let req = request(None).with_model_observation(slot.clone());
            let response = kind
                .driver(wire.clone(), kind.default_model())
                .complete(&req)
                .expect("accounting-only response");
            assert_eq!(response.text, "", "{kind:?}: answer must not leak");
            assert_eq!(
                (response.usage.input_tokens, response.usage.output_tokens),
                (11, 7),
                "{kind:?}"
            );
            assert_eq!(response.provider_attribution.provider_id, kind.id());
            assert_eq!(
                response.provider_attribution.model_id.as_deref(),
                expected,
                "{kind:?}"
            );
            let observation = slot.get().expect("wire observation");
            assert_eq!(observation.provider_id, kind.id());
            assert_eq!(observation.requested_model, kind.default_model());
            assert_eq!(observation.returned_model.as_deref(), expected, "{kind:?}");
            assert_eq!(
                (
                    observation.usage.input_tokens,
                    observation.usage.output_tokens
                ),
                (11, 7),
                "{kind:?}"
            );
            assert!(!observation.matches());
            wire.assert_sent(kind, kind.default_model());
        }
    }
}

#[test]
fn an_already_filled_slot_cannot_turn_a_mismatch_into_success() {
    for kind in KINDS {
        let mut reply = kind.reply();
        reply[kind.field()] = json!("other-model");
        let wire = Wire::new(&reply);
        let slot = Arc::new(OnceLock::new());
        slot.set(ModelObservation {
            provider_id: "prior".into(),
            requested_model: "prior-request".into(),
            returned_model: Some("prior-return".into()),
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 2,
            },
            applied: Applied::NOT_CAPTURED,
            reasoning_tokens: None,
        })
        .unwrap();
        let req = request(None).with_model_observation(slot.clone());
        let error = kind
            .driver(wire.clone(), kind.default_model())
            .complete(&req)
            .unwrap_err();
        assert!(
            matches!(error, ProviderError::Serde(_)),
            "{kind:?}: {error:?}"
        );
        let prior = slot.get().unwrap();
        assert_eq!(prior.provider_id, "prior");
        assert_eq!(prior.requested_model, "prior-request");
        assert_eq!(prior.returned_model.as_deref(), Some("prior-return"));
        wire.assert_sent(kind, kind.default_model());
    }
}

#[test]
fn requested_credential_echo_is_refused_before_exchange() {
    for kind in [Kind::Anthropic, Kind::OpenAi, Kind::Kimi, Kind::Gemini] {
        let wire = Wire::new(&kind.reply());
        // The credential is a model the profile knows and the driver serves, so
        // only the credential comparison can refuse the pin.
        let credential = kind.default_model();
        let driver = kind.keyed_driver(wire.clone(), credential, credential);
        let slot = Arc::new(OnceLock::<ModelObservation>::new());
        let req = request(Some(credential)).with_model_observation(slot.clone());
        let error = driver.complete(&req).unwrap_err();
        assert!(matches!(error, ProviderError::ModelPinRefused), "{kind:?}");
        assert!(!error.to_string().contains(credential), "{kind:?}");
        assert!(slot.get().is_none(), "{kind:?}");
        assert!(wire.exchanges.lock().unwrap().is_empty(), "{kind:?}");
    }
}

#[test]
fn malformed_requested_model_is_refused_before_exchange() {
    for kind in KINDS {
        let wire = Wire::new(&kind.reply());
        let driver = kind.driver(wire.clone(), kind.default_model());
        let slot = Arc::new(OnceLock::<ModelObservation>::new());
        let req = request(Some("bad model")).with_model_observation(slot.clone());
        assert!(
            matches!(driver.complete(&req), Err(ProviderError::ModelPinRefused)),
            "{kind:?}"
        );
        assert!(slot.get().is_none(), "{kind:?}");
        assert!(wire.exchanges.lock().unwrap().is_empty(), "{kind:?}");
    }
}
