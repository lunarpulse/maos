#![forbid(unsafe_code)]

use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{InferenceOptions, InferenceRequest, StopReason};
use maos_domain::ports::io_subsystem::{HttpExchange, IoError};
use maos_domain::ports::IoSubsystemPort;
use maos_providers::{
    AdmittedModels, AnthropicProvider, GeminiProvider, OllamaProvider, OpenAiProvider, Provider,
    ProviderError,
};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const MODEL: &str = "claude-haiku-5-5";
const GEMINI_MODEL: &str = "gemini-3.5-flash-lite";
const OLLAMA_MODEL: &str = "llama3.1:8b";
const KEY: &str = "syntheticcredential123456789";
const BODY: &str = "rate limit: retry in 999 seconds";

struct Wire {
    calls: AtomicUsize,
    requested_headers: Mutex<Vec<String>>,
    status: u16,
    body: Vec<u8>,
    retry_after: Option<String>,
    request_id: Option<String>,
}

impl Wire {
    fn new(
        status: u16,
        body: Vec<u8>,
        retry_after: Option<&str>,
        request_id: Option<&str>,
    ) -> Arc<Self> {
        Arc::new(Self {
            calls: AtomicUsize::new(0),
            requested_headers: Mutex::new(Vec::new()),
            status,
            body,
            retry_after: retry_after.map(str::to_owned),
            request_id: request_id.map(str::to_owned),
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
        panic!("expected exchange")
    }
    fn http_post_exchange(
        &self,
        _: &str,
        _: &[u8],
        _: &[(&str, &str)],
        header: &str,
    ) -> Result<HttpExchange, IoError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.requested_headers
            .lock()
            .unwrap()
            .push(header.to_owned());
        let value = match header {
            "retry-after" => &self.retry_after,
            "x-request-id" => &self.request_id,
            _ => panic!("unexpected requested header: {header}"),
        };
        Ok(HttpExchange {
            status: self.status,
            body: self.body.clone(),
            header: value.clone(),
        })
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
fn anthropic(wire: &Arc<Wire>) -> AnthropicProvider {
    AnthropicProvider::with_api_key(
        maos_domain::outbound::fixture::policed(wire.clone()),
        "https://test.invalid".into(),
        MODEL.into(),
        KEY.into(),
    )
    .unwrap()
}
fn gemini(wire: &Arc<Wire>) -> GeminiProvider {
    GeminiProvider::with_api_key(
        maos_domain::outbound::fixture::policed(wire.clone()),
        "https://test.invalid".into(),
        GEMINI_MODEL.into(),
        KEY.into(),
    )
    .unwrap()
}
fn anthropic_body(content: Value) -> Vec<u8> {
    serde_json::to_vec(
        &json!({"id":"response-123", "model":MODEL, "content":content,
        "stop_reason":"end_turn", "usage":{"input_tokens":3,"output_tokens":5}}),
    )
    .unwrap()
}
fn assert_pin(error: ProviderError, pin: &str) {
    assert!(
        matches!(&error, ProviderError::ModelPinRefused),
        "{error:?}"
    );
    assert!(!error.to_string().contains(pin));
    assert!(!format!("{error:?}").contains(pin));
}

#[test]
fn admitted_gate_refuses_every_entry_point_before_transport() {
    let wire = Wire::new(
        200,
        anthropic_body(json!([{"type":"text","text":"ok"}])),
        None,
        None,
    );
    let driver = AdmittedModels::new(anthropic(&wire), vec![MODEL.into()]);
    // A model the profile knows but the admitted list omits, so only the
    // admission gate can refuse it.
    let pin = "claude-sonnet-5-5";
    let req = request(Some(pin));
    assert_pin(driver.complete(&req).unwrap_err(), pin);
    assert_pin(driver.check_recording(&req).unwrap_err(), pin);
    assert_pin(driver.complete_recorded(&req).unwrap_err(), pin);
    assert_eq!(wire.calls(), 0);
    let accepted = driver.complete_recorded(&request(Some(MODEL))).unwrap();
    assert_eq!(accepted.response.text, "ok");
    assert_eq!(accepted.receipt_id, "response-123");
    assert_eq!(wire.calls(), 1);
}

#[test]
fn gemini_direct_pin_refusal_and_matching_controls() {
    let body = serde_json::to_vec(
        &json!({"responseId":"response-123", "modelVersion":GEMINI_MODEL,
        "candidates":[{"finishReason":"STOP","content":{"parts":[{"text":"ok"}]}}],
        "usageMetadata":{"promptTokenCount":3,"candidatesTokenCount":5}}),
    )
    .unwrap();
    let wire = Wire::new(200, body, None, None);
    let driver = gemini(&wire);
    // A known model other than the configured one: only the configured-model
    // equality can refuse it.
    for pin in ["gemini-3.6-flash-lite", "bad pin"] {
        let req = request(Some(pin));
        assert_pin(driver.complete(&req).unwrap_err(), pin);
        assert_pin(driver.check_recording(&req).unwrap_err(), pin);
        assert_pin(driver.complete_recorded(&req).unwrap_err(), pin);
    }
    assert_eq!(wire.calls(), 0);
    let req = request(Some(GEMINI_MODEL));
    assert!(driver.check_recording(&req).is_ok());
    assert_eq!(driver.complete(&req).unwrap().text, "ok");
    assert_eq!(
        driver.complete_recorded(&req).unwrap().receipt_id,
        "response-123"
    );
    assert_eq!(wire.calls(), 2);
}

#[test]
fn malformed_configured_defaults_and_explicit_pins_have_distinct_errors() {
    let malformed = "bad private model";
    let wire = Wire::new(200, Vec::new(), None, None);
    let drivers: Vec<Box<dyn Provider>> = vec![
        Box::new(
            OpenAiProvider::with_api_key(
                maos_domain::outbound::fixture::policed(wire.clone()),
                "https://test.invalid".into(),
                malformed.into(),
                KEY.into(),
            )
            .unwrap(),
        ),
        Box::new(
            OllamaProvider::new(
                maos_domain::outbound::fixture::policed(wire.clone()),
                "https://test.invalid".into(),
                malformed.into(),
            )
            .unwrap(),
        ),
    ];
    for driver in drivers {
        let default_request = request(None);
        for error in [
            driver.complete(&default_request).unwrap_err(),
            driver.check_recording(&default_request).unwrap_err(),
            driver.complete_recorded(&default_request).unwrap_err(),
        ] {
            assert!(matches!(error, ProviderError::Unconfigured), "{error:?}");
        }
        assert_eq!(wire.calls(), 0);

        let pinned_request = request(Some(malformed));
        assert_pin(driver.complete(&pinned_request).unwrap_err(), malformed);
        assert_pin(
            driver.check_recording(&pinned_request).unwrap_err(),
            malformed,
        );
        assert_pin(
            driver.complete_recorded(&pinned_request).unwrap_err(),
            malformed,
        );
        assert_eq!(wire.calls(), 0);
    }
}

#[test]
fn anthropic_text_blocks_are_atomic_in_both_paths() {
    for malformed in [
        json!({"type":"text"}),
        json!({"type":"text","text":null}),
        json!({"type":"text","text":42}),
    ] {
        let wire = Wire::new(
            200,
            anthropic_body(json!([
                {"type":"text","text":"before"}, malformed, {"type":"text","text":"after"}
            ])),
            None,
            None,
        );
        let driver = anthropic(&wire);
        let req = request(Some(MODEL));
        assert!(matches!(
            driver.complete(&req),
            Err(ProviderError::Serde(_))
        ));
        assert!(matches!(
            driver.complete_recorded(&req),
            Err(ProviderError::Serde(_))
        ));
        assert_eq!(wire.calls(), 2);
    }
    let wire = Wire::new(
        200,
        anthropic_body(json!([
            {"type":"thinking","thinking":"hidden"}, {"type":"text","text":"before"},
            {"type":"text","text":""}, {"type":"tool_use","id":"tool-1"}, {"type":"text","text":"after"}
        ])),
        None,
        None,
    );
    let driver = anthropic(&wire);
    let req = request(Some(MODEL));
    let ordinary = driver.complete(&req).unwrap();
    let recorded = driver.complete_recorded(&req).unwrap();
    assert_eq!(ordinary.text, "beforeafter");
    assert_eq!(ordinary.stop_reason, StopReason::StopSequence);
    assert_eq!(ordinary.usage.input_tokens, 3);
    assert_eq!(ordinary.usage.output_tokens, 5);
    assert_eq!(recorded.response, ordinary);
    assert_eq!(recorded.receipt_id, "response-123");
}

fn assert_rejection(error: ProviderError, status: u16, expected: Option<u64>) {
    match error {
        ProviderError::ProviderRejected {
            status: actual,
            body,
            retry_after_ms,
        } => {
            assert_eq!(actual, status);
            assert_eq!(body, BODY);
            assert_eq!(retry_after_ms, expected);
        }
        other => panic!("expected provider rejection, got {other:?}"),
    }
}

#[test]
fn retry_after_is_header_derived_and_body_is_unchanged() {
    for (status, header, expected) in [
        (429, Some("2"), Some(2000)),
        (429, Some(" \t1.2349\t "), Some(1234)),
        (429, Some("0"), Some(0)),
        (429, Some("0.0009"), Some(0)),
        (429, None, None),
        (429, Some("invalid"), None),
        (429, Some("Wed, 21 Oct 2015 07:28:00 GMT"), None),
        (429, Some("-1"), None),
        (429, Some("1."), None),
        (429, Some("18446744073709552"), None),
        (503, Some("2"), None),
    ] {
        let wire = Wire::new(status, BODY.as_bytes().to_vec(), header, None);
        let driver = anthropic(&wire);
        let req = request(Some(MODEL));
        assert_rejection(driver.complete(&req).unwrap_err(), status, expected);
        assert_rejection(
            driver.complete_recorded(&req).unwrap_err(),
            status,
            expected,
        );
        assert_eq!(
            &*wire.requested_headers.lock().unwrap(),
            &["retry-after", "retry-after"]
        );
    }
}

#[test]
fn recorded_ollama_request_id_is_never_a_retry_hint() {
    let wire = Wire::new(429, BODY.as_bytes().to_vec(), Some("2"), Some("123"));
    let driver = OllamaProvider::new(
        maos_domain::outbound::fixture::policed(wire.clone()),
        "https://test.invalid".into(),
        OLLAMA_MODEL.into(),
    )
    .unwrap();
    let req = request(Some(OLLAMA_MODEL));
    assert_rejection(driver.complete(&req).unwrap_err(), 429, Some(2000));
    assert_rejection(driver.complete_recorded(&req).unwrap_err(), 429, None);
    assert_eq!(
        &*wire.requested_headers.lock().unwrap(),
        &["retry-after", "x-request-id"]
    );
}
