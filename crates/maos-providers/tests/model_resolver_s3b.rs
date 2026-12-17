#![forbid(unsafe_code)]
//! One resolver decides the Anthropic sampling and
//! thinking-off wire shape. Facts under test are the reviewed profile data
//! (`xtask/model-profiles.toml`); `maos-bin`'s `request_plan_parity_31_4` checks
//! the compact projection under test here against the full resolver.
#[allow(dead_code)]
#[path = "support/wire204.rs"]
mod support;
use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{InferenceOptions, InferenceRequest};
use maos_providers::anthropic::temperature_applied;
use maos_providers::request_plan::{anthropic, RequestPlan};
use maos_providers::{AnthropicProvider, Provider, ProviderError};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use support::MockTransport;

/// `(id, omit_temperature, thinking_off)` for every admitted id and every id of
/// the earlier exact-id no-sampling list the profile covers (profile facts:
/// `sampling` `non-default-rejected` omits, `accepted` and
/// `accepted-unless-thinking` keep; the switch is what the driver sends by
/// default).
const RESOLVED: &[(&str, bool, Option<&str>)] = &[
    // Admitted (`xtask/model-currency.toml`).
    ("claude-fable-5-1", true, None),
    ("claude-fable-5", true, None),
    ("claude-opus-5-5", true, None),
    ("claude-opus-5", true, None),
    ("claude-opus-4-8", true, None),
    ("claude-opus-4-7", true, None),
    ("claude-opus-4-6", false, None),
    ("claude-opus-4-5-20251101", false, None),
    ("claude-sonnet-5-5", true, Some("between_tools")),
    ("claude-sonnet-5", true, None),
    ("claude-sonnet-4-6", false, None),
    ("claude-haiku-5-5", true, Some("disabled")),
    ("claude-haiku-4-5-20251001", false, None),
    ("claude-haiku-4-5", false, None),
    // Documented in the old stop-gap list but not admitted.
    ("claude-fable-5-2", true, None),
    // Snapshot spellings.
    ("claude-sonnet-5-5-20261001", true, Some("between_tools")),
    ("claude-haiku-5-5-20261001", true, Some("disabled")),
    ("claude-opus-4-7-20260416", true, None),
    ("claude-opus-5-20261001", true, None),
];

/// No family covers these, or they fall below the family baseline: there is no
/// plan, and the driver refuses them before any request is built.
const UNRESOLVED: &[&str] = &[
    "some-unknown-model",
    "sonnet-5-5",
    "claude-sonnet-5-5-preview",
    "claude-sonnet-5-5-2026100",
    "claude-sonnet-5-5-20261001-x",
    "claude-sonnet-5-100",
    "claude-sonnet-5-5-",
    "claude-Sonnet-5-5",
    "claude-sonnet-5-5 ",
    "claude-sonnet-",
    "claude-",
    "",
    // Below the family baselines (opus and haiku 4.5, sonnet 4.6).
    "claude-sonnet-4-5-20250929",
    "claude-opus-4-4",
    "claude-haiku-4-0",
    "claude-3-haiku-20240307",
    "claude-3-5-haiku-20241022",
    // No reviewed family, so none is served.
    "claude-mythos-5-2",
    "claude-mythos-5-1",
    "claude-mythos-5",
    "claude-mythos-preview",
    "claude-mythos-5-3",
];

fn plan(omit_temperature: bool, thinking_off: Option<&'static str>) -> RequestPlan {
    RequestPlan {
        omit_temperature,
        thinking_off,
        thinking_off_accepted: None,
    }
}

/// The projection restricted to what the driver sends by default.
fn sent(id: &str) -> Option<RequestPlan> {
    anthropic(id).map(|plan| RequestPlan {
        thinking_off_accepted: None,
        ..plan
    })
}

/// Run one pinned `complete`: the transport it used and the driver's answer.
fn complete(
    model: &str,
    temperature: Option<f32>,
) -> (Arc<MockTransport>, Result<(), ProviderError>) {
    let body = json!({
        "model": model,
        "content": [{ "type": "text", "text": "ok" }],
        "stop_reason": "end_turn",
        "usage": { "input_tokens": 1, "output_tokens": 1 }
    });
    let io = Arc::new(MockTransport {
        recorded: Mutex::default(),
        body: serde_json::to_vec(&body).unwrap(),
        status: 200,
    });
    let driver = AnthropicProvider::with_api_key(
        io.clone(),
        "https://test.invalid".into(),
        "claude-haiku-4-5-20251001".into(),
        "sk-ant-api03-RESOLVER-S3B-KEY".into(),
    )
    .expect("driver");
    let req = InferenceRequest::new(
        1,
        CapabilityToken::new(TokenId::ZERO, 1, 0, [0; 64]),
        "Answer with one word.".into(),
        InferenceOptions {
            max_tokens: 8,
            temperature,
            model_id: Some(model.into()),
        },
        None,
        vec![],
    );
    let answer = driver.complete(&req).map(|_| ());
    (io, answer)
}

fn wire_body(model: &str, temperature: Option<f32>) -> Value {
    let (io, answer) = complete(model, temperature);
    answer.expect("complete");
    let recorded = io.recorded.lock().unwrap();
    serde_json::from_slice(&recorded.body).expect("JSON body")
}

#[test]
fn profile_facts_decide_sampling_and_the_off_switch() {
    for &(id, omit, switch) in RESOLVED {
        assert_eq!(sent(id), Some(plan(omit, switch)), "{id}");
    }
}

#[test]
fn unresolved_ids_have_no_plan_and_the_driver_refuses_them_before_the_wire() {
    for id in UNRESOLVED {
        assert_eq!(anthropic(id), None, "{id:?}");
        let (io, answer) = complete(id, Some(0.25));
        assert!(
            matches!(answer, Err(ProviderError::ModelPinRefused)),
            "{id:?}: {answer:?}"
        );
        assert!(
            io.recorded.lock().unwrap().url.is_empty(),
            "{id:?} must not reach the transport"
        );
    }
}

#[test]
fn the_provenance_bool_and_the_wire_body_come_from_one_resolution() {
    for &(id, omit, switch) in RESOLVED {
        assert_eq!(temperature_applied(id), !omit, "{id}");
        let body = wire_body(id, Some(0.25));
        assert_eq!(body.get("temperature").is_some(), !omit, "{id}");
        assert_eq!(
            body.get("thinking"),
            switch.map(|kind| json!({ "type": kind })).as_ref(),
            "{id}"
        );
        // Nothing requested, nothing sent, on every id.
        assert!(wire_body(id, None).get("temperature").is_none(), "{id}");
    }
}

#[test]
fn a_family_version_boundary_flips_exactly_at_its_step() {
    // sonnet: keep below 5.0, omit from 5.0, switch from 5.5.
    assert_eq!(sent("claude-sonnet-4-6"), Some(plan(false, None)));
    assert_eq!(sent("claude-sonnet-4-99"), Some(plan(false, None)));
    assert_eq!(sent("claude-sonnet-5-0"), Some(plan(true, None)));
    assert_eq!(sent("claude-sonnet-5-4"), Some(plan(true, None)));
    assert_eq!(
        sent("claude-sonnet-5-5"),
        Some(plan(true, Some("between_tools")))
    );
    assert_eq!(
        sent("claude-sonnet-6"),
        Some(plan(true, Some("between_tools")))
    );
    // opus: keep until 4.7.
    assert_eq!(sent("claude-opus-4-6"), Some(plan(false, None)));
    assert_eq!(sent("claude-opus-4-7"), Some(plan(true, None)));
    // haiku: switch from 5.5; 5.0-5.4 still the 4.5 facts.
    assert_eq!(sent("claude-haiku-5-4"), Some(plan(false, None)));
    assert_eq!(sent("claude-haiku-5-5"), Some(plan(true, Some("disabled"))));
}
