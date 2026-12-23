#![forbid(unsafe_code)]
//! An id the reviewed profile cannot resolve never reaches a transport, from
//! any entry point of any driver family. A counting transport proves the
//! refusal happened before the wire and that the counter is live: a known id on
//! the same driver is counted.

use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{InferenceOptions, InferenceRequest};
use maos_domain::ports::io_subsystem::{HttpExchange, IoError};
use maos_domain::ports::{IoSubsystemPort, SecretKey};
use maos_providers::{
    AnthropicProvider, GeminiProvider, OllamaProvider, OpenAiProvider, Provider, ProviderError,
};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use support::Store;

#[allow(dead_code)]
#[path = "support/wire204.rs"]
mod support;

const KEY: &str = "known-models-fixture-credential-0123456789";

#[derive(Clone, Copy, Debug)]
enum Family {
    Anthropic,
    OpenAi,
    Kimi,
    Gemini,
    Ollama,
}

const FAMILIES: [Family; 5] = [
    Family::Anthropic,
    Family::OpenAi,
    Family::Kimi,
    Family::Gemini,
    Family::Ollama,
];

#[derive(Clone, Copy, Debug)]
enum Entry {
    Complete,
    CheckRecording,
    CompleteRecorded,
}

const ENTRIES: [Entry; 3] = [
    Entry::Complete,
    Entry::CheckRecording,
    Entry::CompleteRecorded,
];

impl Family {
    /// A model the reviewed profile knows for this provider.
    fn known(self) -> &'static str {
        match self {
            Self::Anthropic => "claude-haiku-5-5",
            Self::OpenAi => "gpt-4o-mini",
            Self::Kimi => "kimi-k3.1-pro",
            Self::Gemini => "gemini-3.5-flash-lite",
            Self::Ollama => "llama3.1:8b",
        }
    }

    /// An id no grammar of this provider covers and no exact entry names.
    fn unknown(self) -> &'static str {
        match self {
            Self::Anthropic => "claude-3-haiku-20240307",
            Self::OpenAi => "gpt-4",
            Self::Kimi => "kimi-k2-pro",
            Self::Gemini => "gemini-2.5-flash-lite",
            Self::Ollama => "qwen3:8b",
        }
    }

    /// An id on the family grammar but below its baseline.
    fn below_baseline(self) -> &'static str {
        match self {
            Self::Anthropic => "claude-sonnet-4-5-20250929",
            Self::OpenAi => "gpt-5.5-sol",
            Self::Kimi => "kimi-k3-pro",
            Self::Gemini => "gemini-3.4-flash-lite",
            Self::Ollama => "llama3.1:70b",
        }
    }

    fn reply(self, model: &str) -> Value {
        match self {
            Self::Anthropic => json!({
                "id": "msg_01A", "model": model,
                "content": [{"type": "text", "text": "ok"}],
                "stop_reason": "end_turn",
                "usage": {"input_tokens": 1, "output_tokens": 1}
            }),
            Self::OpenAi | Self::Kimi => json!({
                "id": "chatcmpl-9", "model": model,
                "choices": [{"message": {"content": "ok"}, "finish_reason": "stop"}],
                "usage": {"prompt_tokens": 1, "completion_tokens": 1}
            }),
            Self::Gemini => json!({
                "responseId": "resp-Z_1", "modelVersion": model,
                "candidates": [{"content": {"parts": [{"text": "ok"}]}, "finishReason": "STOP"}],
                "usageMetadata": {"promptTokenCount": 1, "candidatesTokenCount": 1}
            }),
            Self::Ollama => json!({
                "model": model,
                "message": {"content": "ok"},
                "done_reason": "stop",
                "prompt_eval_count": 1,
                "eval_count": 1
            }),
        }
    }

    fn driver(self, wire: &Arc<Wire>, configured: &str) -> Box<dyn Provider> {
        let url = "https://test.invalid".to_owned();
        match self {
            Self::Anthropic => Box::new(
                AnthropicProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(wire.clone()),
                    url,
                    configured.into(),
                    KEY.into(),
                )
                .unwrap(),
            ),
            Self::OpenAi => Box::new(
                OpenAiProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(wire.clone()),
                    url,
                    configured.into(),
                    KEY.into(),
                )
                .unwrap(),
            ),
            Self::Kimi => Box::new(
                OpenAiProvider::compatible(
                    "kimi",
                    SecretKey::KimiApiKey,
                    maos_domain::outbound::fixture::policed(wire.clone()),
                    url,
                    configured.into(),
                    Some(Arc::new(Store(SecretKey::KimiApiKey, KEY.into()))),
                )
                .unwrap(),
            ),
            Self::Gemini => Box::new(
                GeminiProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(wire.clone()),
                    url,
                    configured.into(),
                    KEY.into(),
                )
                .unwrap(),
            ),
            Self::Ollama => Box::new(
                OllamaProvider::new(
                    maos_domain::outbound::fixture::policed(wire.clone()),
                    url,
                    configured.into(),
                )
                .unwrap(),
            ),
        }
    }
}

/// Counts every exchange and answers each with the family's canned reply for
/// whatever model the request names, so a served known id is accepted.
struct Wire {
    family: Family,
    calls: AtomicUsize,
}

impl Wire {
    fn new(family: Family) -> Arc<Self> {
        Arc::new(Self {
            family,
            calls: AtomicUsize::new(0),
        })
    }
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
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
        header: &str,
    ) -> Result<HttpExchange, IoError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let model = match self.family {
            Family::Gemini => url
                .split("/models/")
                .nth(1)
                .and_then(|rest| rest.split(':').next())
                .expect("gemini url names the model")
                .to_owned(),
            _ => serde_json::from_slice::<Value>(body).unwrap()["model"]
                .as_str()
                .expect("body names the model")
                .to_owned(),
        };
        Ok(HttpExchange {
            status: 200,
            body: serde_json::to_vec(&self.family.reply(&model)).unwrap(),
            header: (header == "x-request-id").then(|| "req-7f3a".to_owned()),
        })
    }
}

fn request(pin: Option<&str>) -> InferenceRequest {
    InferenceRequest::new(
        1,
        CapabilityToken::new(TokenId::ZERO, 1, 0, [0; 64]),
        "Hello".into(),
        InferenceOptions {
            max_tokens: 16,
            temperature: None,
            model_id: pin.map(str::to_owned),
        },
        None,
        vec![],
    )
}

fn call(driver: &dyn Provider, entry: Entry, req: &InferenceRequest) -> Result<(), ProviderError> {
    match entry {
        Entry::Complete => driver.complete(req).map(|_| ()),
        Entry::CheckRecording => driver.check_recording(req),
        Entry::CompleteRecorded => driver.complete_recorded(req).map(|_| ()),
    }
}

#[test]
fn an_unknown_pin_is_refused_by_every_entry_point_before_the_wire() {
    for family in FAMILIES {
        for entry in ENTRIES {
            for pin in [
                family.unknown(),
                family.below_baseline(),
                "not even close",
                "",
            ] {
                let wire = Wire::new(family);
                // Gemini serves only its configured model, so for it the
                // default is the unknown id: the profile, not the equality
                // rule, must be what refuses it.
                let profile_is_the_gate = pin == family.unknown() || pin == family.below_baseline();
                let configured = if matches!(family, Family::Gemini) && profile_is_the_gate {
                    pin
                } else {
                    family.known()
                };
                let driver = family.driver(&wire, configured);
                let refused = call(&*driver, entry, &request(Some(pin)));
                assert!(
                    matches!(refused, Err(ProviderError::ModelPinRefused)),
                    "{family:?} {entry:?} pin {pin:?}: {refused:?}"
                );
                assert_eq!(wire.calls(), 0, "{family:?} {entry:?} pin {pin:?}");
            }
        }
    }
}

#[test]
fn an_unknown_configured_default_is_refused_by_every_entry_point_before_the_wire() {
    for family in FAMILIES {
        for entry in ENTRIES {
            for configured in [family.unknown(), family.below_baseline()] {
                let wire = Wire::new(family);
                let driver = family.driver(&wire, configured);
                let refused = call(&*driver, entry, &request(None));
                assert!(
                    matches!(refused, Err(ProviderError::Unconfigured)),
                    "{family:?} {entry:?} default {configured:?}: {refused:?}"
                );
                assert_eq!(
                    wire.calls(),
                    0,
                    "{family:?} {entry:?} default {configured:?}"
                );
            }
        }
    }
}

#[test]
fn a_known_id_reaches_the_transport_so_the_counter_is_live() {
    for family in FAMILIES {
        let known = family.known();
        let wire = Wire::new(family);
        let driver = family.driver(&wire, known);
        for (pin, label) in [(None, "default"), (Some(known), "pin")] {
            let before = wire.calls();
            call(&*driver, Entry::CheckRecording, &request(pin))
                .unwrap_or_else(|e| panic!("{family:?} {label} check_recording: {e:?}"));
            assert_eq!(wire.calls(), before, "{family:?} {label}: a preflight");
            call(&*driver, Entry::Complete, &request(pin))
                .unwrap_or_else(|e| panic!("{family:?} {label} complete: {e:?}"));
            assert_eq!(wire.calls(), before + 1, "{family:?} {label} complete");
            call(&*driver, Entry::CompleteRecorded, &request(pin))
                .unwrap_or_else(|e| panic!("{family:?} {label} complete_recorded: {e:?}"));
            assert_eq!(
                wire.calls(),
                before + 2,
                "{family:?} {label} complete_recorded"
            );
        }
    }
}

#[test]
fn a_pin_the_profile_knows_is_served_over_a_default_it_does_not() {
    // The check is on the resolved model, so an unknown configured default
    // does not refuse a request that pins a known id.
    let wire = Wire::new(Family::Ollama);
    let driver = Family::Ollama.driver(&wire, "qwen3:8b");
    call(&*driver, Entry::Complete, &request(Some("llama3.1:8b"))).unwrap();
    assert_eq!(wire.calls(), 1);
}

#[test]
fn ids_on_a_family_grammar_above_the_baseline_are_served() {
    // The Anthropic driver serves only the exact ids its API version covers;
    // `anthropic_version_2026_10_21_*` refuses the rest of the grammar.
    for (family, id) in [
        (Family::OpenAi, "gpt-6.2-luna"),
        (Family::Kimi, "kimi-k3.2-pro"),
        (Family::Gemini, "gemini-3.6-flash-lite"),
    ] {
        let wire = Wire::new(family);
        let driver = family.driver(&wire, id);
        call(&*driver, Entry::Complete, &request(Some(id)))
            .unwrap_or_else(|e| panic!("{family:?} {id}: {e:?}"));
        assert_eq!(wire.calls(), 1, "{family:?} {id}");
    }
}

#[test]
fn mythos_is_refused_by_every_driver_family_before_the_wire() {
    for family in FAMILIES {
        for id in [
            "claude-mythos-5",
            "claude-mythos-5-1",
            "claude-mythos-5-2",
            "claude-mythos-5-3",
            "claude-mythos-preview",
        ] {
            let wire = Wire::new(family);
            let driver = family.driver(&wire, family.known());
            let refused = driver.complete(&request(Some(id)));
            assert!(
                matches!(refused, Err(ProviderError::ModelPinRefused)),
                "{family:?} {id}: {refused:?}"
            );
            assert_eq!(wire.calls(), 0, "{family:?} {id}");
        }
    }
}

#[test]
fn the_admitted_models_wrapper_adds_no_gap_in_front_of_the_driver_check() {
    // The wrapper admits an id its list names; the driver behind it still
    // refuses one the profile cannot resolve, before the wire.
    for family in FAMILIES {
        for entry in ENTRIES {
            let wire = Wire::new(family);
            let unknown = family.unknown();
            let driver = maos_providers::AdmittedModels::new(
                Boxed(family.driver(&wire, family.known())),
                vec![unknown.to_owned(), family.known().to_owned()],
            );
            let refused = call(&driver, entry, &request(Some(unknown)));
            assert!(
                matches!(refused, Err(ProviderError::ModelPinRefused)),
                "{family:?} {entry:?}: {refused:?}"
            );
            assert_eq!(wire.calls(), 0, "{family:?} {entry:?}");
        }
    }
}

struct Boxed(Box<dyn Provider>);

impl Provider for Boxed {
    fn complete(
        &self,
        req: &InferenceRequest,
    ) -> Result<maos_domain::ports::inference::InferenceResponse, ProviderError> {
        self.0.complete(req)
    }
    fn check_recording(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        self.0.check_recording(req)
    }
    fn complete_recorded(
        &self,
        req: &InferenceRequest,
    ) -> Result<maos_providers::RecordedCompletion, ProviderError> {
        self.0.complete_recorded(req)
    }
    fn credential_fingerprint(&self) -> u64 {
        self.0.credential_fingerprint()
    }
}
