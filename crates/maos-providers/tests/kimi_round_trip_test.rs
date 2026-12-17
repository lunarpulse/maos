#![forbid(unsafe_code)]
#[allow(dead_code)]
#[path = "support/wire204.rs"]
mod support;
use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{
    Effort, InferenceOptions, InferenceRequest, ReasoningIntent, StopReason,
};
use maos_domain::ports::{IoSubsystemPort, SecretKey};
use maos_providers::{OpenAiProvider, Provider};
use std::sync::{Arc, Mutex};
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
            io,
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
        assert_eq!(body["max_tokens"], 42);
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
        io,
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

fn chat_driver(provider: &str, transport: Arc<MockTransport>) -> Res<OpenAiProvider> {
    let io: Arc<dyn IoSubsystemPort> = transport;
    Ok(match provider {
        "kimi" => OpenAiProvider::compatible(
            "kimi",
            SecretKey::KimiApiKey,
            io,
            "https://test.invalid".into(),
            KIMI_MODEL.into(),
            Some(Arc::new(Store(SecretKey::KimiApiKey, "kimi-secret".into()))),
        )?,
        _ => OpenAiProvider::with_api_key(
            io,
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

/// The exact bytes the driver sends for one case.
fn live_body(provider: &str, temperature: Option<f32>, effort: Option<Effort>) -> Res<Vec<u8>> {
    let model = if provider == "kimi" {
        KIMI_MODEL
    } else {
        OPENAI_MODEL
    };
    let transport = Arc::new(MockTransport {
        recorded: Mutex::default(),
        body: chat_reply(model),
        status: 200,
    });
    let driver = chat_driver(provider, transport.clone())?;
    driver.complete(&chat_request(temperature, effort))?;
    let sent = transport
        .recorded
        .lock()
        .map_err(|_| "recording poisoned")?;
    Ok(sent.body.clone())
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
