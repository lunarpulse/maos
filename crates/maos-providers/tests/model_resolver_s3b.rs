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
use maos_providers::request_plan::{anthropic, served_output_cap, RequestPlan};
use maos_providers::{AnthropicProvider, Provider, ProviderError};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use support::MockTransport;

/// `(id, served, thinking_off)` for every admitted id and the neighboring
/// spellings the profile resolves: whether the id is served on the API version
/// the driver sends, and the off switch the driver sends by default.
const RESOLVED: &[(&str, bool, Option<&str>)] = &[
    // Admitted (`xtask/model-currency.toml`).
    ("claude-fable-5-1", true, None),
    ("claude-fable-5", true, None),
    ("claude-opus-5-5", true, None),
    ("claude-opus-5", true, None),
    ("claude-opus-4-8", true, None),
    ("claude-opus-4-7", true, None),
    ("claude-opus-4-6", true, None),
    ("claude-opus-4-5-20251101", false, None),
    ("claude-sonnet-5-5", true, Some("between_tools")),
    ("claude-sonnet-5", true, None),
    ("claude-sonnet-4-6", true, None),
    ("claude-haiku-5-5", true, Some("disabled")),
    ("claude-haiku-4-5-20251001", false, None),
    ("claude-haiku-4-5", true, None),
    // Named by the reviewed evidence but outside the bounded served inventory.
    ("claude-fable-5-2", false, None),
    ("claude-opus-4-5", false, None),
    // Snapshot spellings.
    ("claude-sonnet-5-5-20261001", false, Some("between_tools")),
    ("claude-haiku-5-5-20261001", false, Some("disabled")),
    ("claude-opus-4-7-20260416", false, None),
    ("claude-opus-5-20261001", false, None),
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

fn plan(thinking_off: Option<&'static str>) -> RequestPlan {
    RequestPlan {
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
        maos_domain::outbound::fixture::policed(io.clone()),
        "https://test.invalid".into(),
        "claude-haiku-4-5".into(),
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
fn profile_facts_decide_service_and_the_off_switch() {
    for &(id, served, switch) in RESOLVED {
        assert_eq!(sent(id), Some(plan(switch)), "{id}");
        assert_eq!(served_output_cap(id).is_some(), served, "{id}");
    }
}

#[test]
fn unresolved_ids_have_no_plan_and_the_driver_refuses_them_before_the_wire() {
    for id in UNRESOLVED {
        assert_eq!(anthropic(id), None, "{id:?}");
        assert_eq!(served_output_cap(id), None, "{id:?}");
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
fn the_wire_body_and_the_service_decision_come_from_one_resolution() {
    for &(id, served, switch) in RESOLVED {
        if !served {
            // Resolved by the profile but not served on the sent version.
            let (io, answer) = complete(id, Some(0.25));
            assert!(
                matches!(answer, Err(ProviderError::ModelPinRefused)),
                "{id}: {answer:?}"
            );
            assert!(io.recorded.lock().unwrap().url.is_empty(), "{id}");
            continue;
        }
        for temperature in [Some(0.25), Some(0.0), None] {
            let body = wire_body(id, temperature);
            for key in ["temperature", "top_p", "top_k"] {
                assert!(body.get(key).is_none(), "{id}: {key}");
            }
            assert_eq!(
                body.get("thinking"),
                switch.map(|kind| json!({ "type": kind })).as_ref(),
                "{id}"
            );
        }
    }
}

#[test]
fn a_family_version_boundary_flips_exactly_at_its_step() {
    // sonnet: the off switch from 5.5.
    assert_eq!(sent("claude-sonnet-4-6"), Some(plan(None)));
    assert_eq!(sent("claude-sonnet-4-99"), Some(plan(None)));
    assert_eq!(sent("claude-sonnet-5-0"), Some(plan(None)));
    assert_eq!(sent("claude-sonnet-5-4"), Some(plan(None)));
    assert_eq!(sent("claude-sonnet-5-5"), Some(plan(Some("between_tools"))));
    assert_eq!(sent("claude-sonnet-6"), Some(plan(Some("between_tools"))));
    // opus never sends one by default.
    assert_eq!(sent("claude-opus-4-6"), Some(plan(None)));
    assert_eq!(sent("claude-opus-5-5"), Some(plan(None)));
    // haiku: switch from 5.5; 5.0-5.4 still the 4.5 facts.
    assert_eq!(sent("claude-haiku-5-4"), Some(plan(None)));
    assert_eq!(sent("claude-haiku-5-5"), Some(plan(Some("disabled"))));
    // A boundary the evidence does not name is resolved but not served.
    for id in ["claude-sonnet-5-6", "claude-haiku-5-6", "claude-opus-5-6"] {
        assert!(anthropic(id).is_some(), "{id}");
        assert_eq!(served_output_cap(id), None, "{id}");
    }
}
