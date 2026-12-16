#![forbid(unsafe_code)]
//! S3b resolver cutover: the bytes the real Anthropic driver puts on the wire
//! (fake transport) for resolved, future, unresolved and below-baseline ids.
#[allow(dead_code)]
#[path = "support/wire204.rs"]
mod support;
use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{InferenceOptions, InferenceRequest};
use maos_providers::{AnthropicProvider, Provider, ProviderError};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use support::MockTransport;

const KEY: &str = "sk-ant-api03-RESOLVER-TEST-KEY";
const DEFAULT: &str = "claude-haiku-4-5-20251001";

fn request(model: Option<&str>, max_tokens: u32, temperature: Option<f32>) -> InferenceRequest {
    InferenceRequest::new(
        1,
        CapabilityToken::new(TokenId::ZERO, 1, 0, [0; 64]),
        "Answer with one word.".into(),
        InferenceOptions {
            max_tokens,
            temperature,
            model_id: model.map(Into::into),
        },
        None,
        vec![],
    )
}

/// The exact body bytes the driver sent for `req`, configured default `default`.
fn raw(default: &str, req: &InferenceRequest) -> Vec<u8> {
    let served = req.options.model_id.as_deref().unwrap_or(default);
    let reply = json!({
        "model": served,
        "content": [{ "type": "text", "text": "ok" }],
        "stop_reason": "end_turn",
        "usage": { "input_tokens": 1, "output_tokens": 1 }
    });
    let io = Arc::new(MockTransport {
        recorded: Mutex::default(),
        body: serde_json::to_vec(&reply).unwrap(),
        status: 200,
    });
    AnthropicProvider::with_api_key(
        io.clone(),
        "https://test.invalid".into(),
        default.into(),
        KEY.into(),
    )
    .expect("construct provider")
    .complete(req)
    .expect("complete");
    let body = io.recorded.lock().unwrap().body.clone();
    body
}

fn wire(model: &str, max_tokens: u32, temperature: Option<f32>) -> Value {
    serde_json::from_slice(&raw(
        DEFAULT,
        &request(Some(model), max_tokens, temperature),
    ))
    .expect("JSON body")
}

fn expected(model: &str, max_tokens: u32, extra: Value) -> Value {
    let mut body = json!({
        "model": model,
        "max_tokens": max_tokens,
        "messages": [{ "role": "user", "content": "Answer with one word." }]
    });
    for (k, v) in extra.as_object().unwrap() {
        body[k] = v.clone();
    }
    body
}

#[test]
fn haiku_and_sonnet_turn_thinking_off_and_drop_sampling() {
    for (model, kind) in [
        ("claude-haiku-5-5", "disabled"),
        ("claude-sonnet-5-5", "between_tools"),
    ] {
        for max in [8, 256] {
            assert_eq!(
                wire(model, max, Some(0.0)),
                expected(model, max, json!({ "thinking": { "type": kind } })),
                "{model} max {max}"
            );
        }
        // Absent temperature gives the same bytes.
        assert_eq!(
            wire(model, 256, None),
            wire(model, 256, Some(0.7)),
            "{model}"
        );
    }
}

#[test]
fn future_family_ids_inherit_the_latest_facts() {
    for (model, thinking) in [
        ("claude-sonnet-5-6", Some("between_tools")),
        ("claude-sonnet-5-50", Some("between_tools")),
        ("claude-haiku-5-6", Some("disabled")),
        ("claude-opus-5-6", None),
        ("claude-fable-6", None),
    ] {
        let extra = thinking.map_or(json!({}), |k| json!({ "thinking": { "type": k } }));
        assert_eq!(
            wire(model, 256, Some(0.25)),
            expected(model, 256, extra),
            "{model}"
        );
    }
}

#[test]
fn dated_ids_resolve_by_exact_id_without_touching_neighbours() {
    for (model, thinking) in [
        ("claude-sonnet-5-5-20261001", Some("between_tools")),
        ("claude-haiku-5-5-20261001", Some("disabled")),
        ("claude-sonnet-5-6-20270101", Some("between_tools")),
        ("claude-haiku-5-6-20270101", Some("disabled")),
        ("claude-opus-4-7-20260416", None),
        // The four Mythos bases keep their compatibility behaviour dated.
        ("claude-mythos-5-2-20261001", None),
        ("claude-mythos-5-20261001", None),
    ] {
        let extra = thinking.map_or(json!({}), |k| json!({ "thinking": { "type": k } }));
        assert_eq!(
            wire(model, 256, Some(0.25)),
            expected(model, 256, extra),
            "{model}"
        );
    }
    // A dated sibling of a pass-through model stays pass-through.
    assert_eq!(
        wire("claude-opus-4-6-20260101", 256, Some(0.25)),
        expected(
            "claude-opus-4-6-20260101",
            256,
            json!({ "temperature": 0.25 })
        )
    );
}

#[test]
fn unresolved_ids_keep_the_requested_temperature_and_no_thinking() {
    for model in [
        "some-unknown-model",
        "sonnet-5-5",
        "claude-sonnet",
        "claude-sonnet-20261001",
        "claude-sonnet-5-5-preview",
        "claude-sonnet-5-5-2026100",
        "claude-haiku-5-5-2026100x",
        "claude-mythos-5-3",
        "claude-mythos-5-3-20261001",
        "claude-newfamily-9-9",
    ] {
        assert_eq!(
            wire(model, 256, Some(0.25)),
            expected(model, 256, json!({ "temperature": 0.25 })),
            "{model}"
        );
        assert_eq!(
            wire(model, 256, None),
            expected(model, 256, json!({})),
            "{model}"
        );
    }
}

/// These ids RESOLVE (declared rows of `xtask/model-profiles.toml`); their
/// facts happen to be `accepted-unless-thinking` with no `emit_off`, so the
/// bytes have the same shape as an unresolved pass-through: temperature kept,
/// no `thinking` member. This pins the shape, not unresolvedness.
#[test]
fn resolved_older_declared_models_have_the_same_shape_as_pass_through() {
    for model in [
        "claude-haiku-4-5",
        "claude-haiku-4-5-20251001",
        "claude-sonnet-4-6",
        "claude-opus-4-6",
        "claude-opus-4-5-20251101",
    ] {
        assert_eq!(
            wire(model, 256, Some(0.25)),
            expected(model, 256, json!({ "temperature": 0.25 })),
            "{model}"
        );
        assert_eq!(
            wire(model, 256, None),
            expected(model, 256, json!({})),
            "{model}"
        );
    }
}

/// Ids that match a family grammar but sit semantically below that family's
/// baseline (`baseline_version`) select no row, so they are unresolved and
/// pass through with the requested temperature and no `thinking`.
#[test]
fn ids_below_the_family_baseline_are_unresolved_pass_through() {
    for model in [
        // haiku baseline 4.5
        "claude-haiku-4-4",
        "claude-haiku-3-5-20241022",
        // sonnet baseline 4.6
        "claude-sonnet-4-5",
        "claude-sonnet-4-5-20250929",
        // opus baseline 4.5
        "claude-opus-4-4",
        "claude-opus-4-1-20250805",
        // fable baseline 5.0
        "claude-fable-4-9",
        // grammar mismatch (no family at all)
        "claude-3-haiku-20240307",
    ] {
        assert_eq!(
            wire(model, 256, Some(0.25)),
            expected(model, 256, json!({ "temperature": 0.25 })),
            "{model}"
        );
        assert_eq!(
            wire(model, 256, None),
            expected(model, 256, json!({})),
            "{model}"
        );
    }
}

/// A future id inherits the newest boundary at or below its version and never
/// a later row's `emit_off` or sampling claim.
#[test]
fn future_ids_inherit_only_the_boundary_at_or_below_them() {
    for (model, extra) in [
        // Haiku 5.5 emits `disabled`; 4.9 and 5.4 sit below it (baseline 4.5).
        ("claude-haiku-4-9", json!({ "temperature": 0.25 })),
        ("claude-haiku-5-4", json!({ "temperature": 0.25 })),
        // Sonnet 5.5 emits `between_tools`; 4.9 inherits 4.6, 5.4 inherits 5.0.
        ("claude-sonnet-4-9", json!({ "temperature": 0.25 })),
        ("claude-sonnet-5-4", json!({})),
        // Opus 4.9 inherits 4.7 (non-default sampling rejected); 5.x never emit.
        ("claude-opus-4-9", json!({})),
        ("claude-opus-5-1", json!({})),
        ("claude-opus-5-9", json!({})),
    ] {
        assert_eq!(
            wire(model, 256, Some(0.25)),
            expected(model, 256, extra),
            "{model}"
        );
    }
}

#[test]
fn max_tokens_is_never_capped_and_an_explicit_pin_beats_the_default() {
    for max in [1, 8, 4096, 1_000_000] {
        assert_eq!(
            wire("claude-sonnet-5-6", max, Some(0.0)),
            expected(
                "claude-sonnet-5-6",
                max,
                json!({ "thinking": { "type": "between_tools" } })
            ),
            "max {max}"
        );
    }
    // The pin decides the facts, not the configured default.
    let pinned: Value = serde_json::from_slice(&raw(
        "claude-haiku-5-5",
        &request(Some("claude-opus-4-6"), 256, Some(0.25)),
    ))
    .unwrap();
    assert_eq!(
        pinned,
        expected("claude-opus-4-6", 256, json!({ "temperature": 0.25 }))
    );
    // No pin: the configured default decides.
    let unpinned: Value =
        serde_json::from_slice(&raw("claude-haiku-5-6", &request(None, 256, Some(0.25)))).unwrap();
    assert_eq!(
        unpinned,
        expected(
            "claude-haiku-5-6",
            256,
            json!({ "thinking": { "type": "disabled" } })
        )
    );
}

#[test]
fn an_unsafe_pin_is_refused_before_any_request() {
    let io = Arc::new(MockTransport {
        recorded: Mutex::default(),
        body: b"{}".to_vec(),
        status: 200,
    });
    let driver = AnthropicProvider::with_api_key(
        io.clone(),
        "https://test.invalid".into(),
        DEFAULT.into(),
        KEY.into(),
    )
    .unwrap();
    let error = driver
        .complete(&request(Some("claude-sonnet-5-5\n"), 8, None))
        .expect_err("unsafe pin");
    assert!(matches!(error, ProviderError::ModelPinRefused), "{error:?}");
    assert!(io.recorded.lock().unwrap().body.is_empty());
}

#[test]
fn the_body_options_helper_agrees_with_the_wire_temperature() {
    for model in [
        "claude-sonnet-5-6",
        "claude-haiku-5-5-20261001",
        "claude-mythos-5-2",
        "claude-opus-4-6",
        "claude-mythos-5-3",
        "some-unknown-model",
    ] {
        let on_wire = wire(model, 256, Some(0.25))
            .get("temperature")
            .map(|t| t.as_f64().unwrap());
        let helper = maos_providers::anthropic::resolve_body_options(model, Some(0.25))
            .temperature
            .map(f64::from);
        assert_eq!(helper, on_wire, "{model}");
    }
}
