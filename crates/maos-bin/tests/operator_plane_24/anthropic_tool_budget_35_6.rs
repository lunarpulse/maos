//! A malformed Anthropic tool reply (documented-shape synthetic, never a capture) behind the real
//! budget guard, router, adapter and ledger.
//!
//! A reply with valid usage and the exact model is billed: the host reads its usage once from the
//! capture slot, the tool turn is refused with no handle, and the ledger settles the one attempt
//! at the cost of that usage. A reply without trustworthy usage is the same refusal with nothing
//! billed: no observation, and the attempt stays charged at its reservation. An intent the driver
//! refuses is stopped before the guard reserves, so the ledger writes no attempt and the
//! transport sees no POST.

use super::*;

use maos_domain::ports::continuation::{
    AuthenticatedScope, ContinuationOutcome, ContinuationRefusal, ContinuationRequest,
    OwnerAuthority, ToolDefinition,
};
use maos_domain::ports::inference::{ModelObservation, ReasoningIntent, StopReason, Unsatisfiable};

const KEY: &str = "sk-ant-api03-BUDGET-WITNESS-KEY-0123456789";

const DEFAULT_MODEL: &str = "claude-haiku-5-5";

/// A policy pricing the default model and `extra` explicitly, admitting `admissions` attempts.
fn policy_for(extra: &[&str], admissions: u32) -> String {
    let prices: Vec<serde_json::Value> = std::iter::once(DEFAULT_MODEL)
        .chain(extra.iter().copied())
        .map(|model| {
            json!({"provider":"local","model":model,"in_micro_per_1k":100,
                   "out_micro_per_1k":300,"max_input_tokens":1000,
                   "default": model == DEFAULT_MODEL})
        })
        .collect();
    json!({
        "version": 1, "delta_ms": 1000, "max_admissions": admissions, "max_outstanding": 1,
        "max_attempt_micro_usd": 50_000,
        "prices": prices,
        "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 100_000}],
    })
    .to_string()
}

fn policy() -> String {
    policy_for(&[], 1)
}

fn reply_of(model: &str, usage: serde_json::Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "id": "msg_synthetic", "model": model,
        "content": [],
        "stop_reason": "tool_use",
        "usage": usage,
    }))
    .unwrap()
}

fn reply(usage: serde_json::Value) -> Vec<u8> {
    reply_of(DEFAULT_MODEL, usage)
}

/// A guarded Anthropic driver holding `key` over a counting transport answering with `bytes`,
/// under `policy_text`.
fn rig_with(bytes: Vec<u8>, key: &str, policy_text: &str) -> (Bud, Arc<Wire>) {
    let wire = Arc::new(Wire {
        posts: AtomicUsize::new(0),
        reply: StdMutex::new(bytes),
    });
    let transport = Arc::clone(&wire);
    let key = key.to_owned();
    let h = Bud::with_driver(
        Plane::sso(override_permit(&alice())),
        policy_text,
        move |_| {
            Arc::new(
                maos_providers::AnthropicProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(transport),
                    "https://api.anthropic.com".into(),
                    DEFAULT_MODEL.into(),
                    key,
                )
                .unwrap(),
            )
        },
    );
    h.ctl.tick().unwrap();
    (h, wire)
}

/// A guarded Anthropic driver over a counting transport answering with `bytes`.
fn rig(bytes: Vec<u8>) -> (Bud, Arc<Wire>) {
    rig_with(bytes, KEY, &policy())
}

/// A first tool turn of 64 output tokens owned by the bearer of the harness token.
fn tool_turn(
    h: &Bud,
    pin: Option<&str>,
    slot: Option<&Arc<std::sync::OnceLock<ModelObservation>>>,
) -> InferenceRequest {
    shaped_turn(h, 64, None, pin, slot)
}

/// A first tool turn with an explicit output cap and sampling temperature.
fn shaped_turn(
    h: &Bud,
    max_tokens: u32,
    temperature: Option<f32>,
    pin: Option<&str>,
    slot: Option<&Arc<std::sync::OnceLock<ModelObservation>>>,
) -> InferenceRequest {
    let owner = OwnerAuthority::new(|_| {
        Some(AuthenticatedScope {
            principal: "alice".into(),
            task: "task-1".into(),
        })
    })
    .owner_of(&h.token);
    let req = InferenceRequest::new(
        h.pid,
        h.token.clone(),
        "hello".into(),
        InferenceOptions {
            max_tokens,
            temperature,
            model_id: pin.map(str::to_owned),
        },
        Some("local".into()),
        vec![],
    )
    .with_continuation(ContinuationRequest::first_turn(
        owner,
        None,
        vec![ToolDefinition {
            name: "list_events".into(),
            description: "d".into(),
            input_schema: json!({"type": "object"}),
        }],
    ));
    match slot {
        Some(slot) => req.with_model_observation(Arc::clone(slot)),
        None => req,
    }
}

fn published(req: &InferenceRequest) -> Option<&ContinuationOutcome> {
    req.continuation().and_then(ContinuationRequest::outcome)
}

/// One 64-token request reserves 1000 * 100 + 64 * 300 per price unit; 11 input and 30 output
/// tokens settle at 11 * 100 + 30 * 300.
const RESERVED: i64 = 100_000 + 64 * 300;
const ACTUAL: i64 = 11 * 100 + 30 * 300;

#[test]
fn anthropic_malformed_tool_reply_usage_is_billed_once_and_leaves_no_handle() {
    let (h, wire) = rig(reply(json!({"input_tokens": 11, "output_tokens": 30})));
    let slot = Arc::new(std::sync::OnceLock::new());
    let sent = tool_turn(&h, None, Some(&slot));
    let response = h.port.complete(sent.clone()).expect("a billed reply");
    assert!(response.text.is_empty());
    assert_eq!(
        response.stop_reason,
        StopReason::ProviderStop("continuation_refused".into())
    );
    assert_eq!(wire.posts.load(Ordering::SeqCst), 1);
    let seen = slot.get().expect("the billed usage reaches the host");
    assert_eq!(
        (
            seen.usage.input_tokens,
            seen.usage.output_tokens,
            seen.matches()
        ),
        (11, 30, true)
    );
    assert!(
        matches!(
            published(&sent),
            Some(ContinuationOutcome::Refused(ContinuationRefusal::Malformed))
        ),
        "{:?}",
        published(&sent)
    );
    let attempts = h.attempts();
    assert_eq!(attempts.len(), 1);
    let (_, held, settled) = &attempts[0];
    assert_eq!(*held, RESERVED);
    assert_eq!(*settled, Some(ACTUAL), "billed for exactly its usage");
}

#[test]
fn anthropic_malformed_tool_reply_without_usage_bills_nothing_and_stays_reserved() {
    for usage in [json!({}), json!({"input_tokens": 11})] {
        let (h, wire) = rig(reply(usage));
        let slot = Arc::new(std::sync::OnceLock::new());
        let sent = tool_turn(&h, None, Some(&slot));
        let result = h.port.complete(sent.clone());
        assert!(
            matches!(result, Err(InferenceError::MalformedResponse(_))),
            "{result:?}"
        );
        assert_eq!(wire.posts.load(Ordering::SeqCst), 1);
        assert!(slot.get().is_none(), "no usage was trustworthy");
        assert!(matches!(
            published(&sent),
            Some(ContinuationOutcome::Refused(ContinuationRefusal::Malformed))
        ));
        let attempts = h.attempts();
        assert_eq!(attempts.len(), 1);
        let (_, held, settled) = &attempts[0];
        assert_eq!((*held, *settled), (RESERVED, None));
    }
}

/// A pin that is the driver's own credential is refused by the driver behind the real guard,
/// although it is a known model with an explicit price (so the budget resolves it and only the
/// driver's credential check can refuse): the driver's typed refusal, no attempt row, no POST,
/// and no admission consumed, so the epoch's one admission still serves the sendable control.
#[test]
fn anthropic_malformed_tool_reply_credential_pins_are_refused_before_a_reservation() {
    // (case, tool turn?, credential the driver holds, pin the request carries, priced models).
    // A tool turn is carried only by the served models, so the containment case is a single turn.
    let cases: [(&str, bool, &str, &str, &[&str]); 2] = [
        (
            "pin equals credential",
            true,
            "claude-sonnet-5-5",
            "claude-sonnet-5-5",
            &["claude-sonnet-5-5"],
        ),
        (
            "pin contains credential",
            false,
            "claude-haiku-4-5",
            "claude-haiku-4-5-20251001",
            &["claude-haiku-4-5", "claude-haiku-4-5-20251001"],
        ),
    ];
    for (case, tool, credential, pin, priced) in cases {
        let (h, wire) = rig_with(
            reply(json!({"input_tokens": 11, "output_tokens": 30})),
            credential,
            &policy_for(priced, 1),
        );
        let turn = |pin: Option<&str>| {
            if tool {
                tool_turn(&h, pin, None)
            } else {
                InferenceRequest::new(
                    h.pid,
                    h.token.clone(),
                    "hello".into(),
                    InferenceOptions {
                        max_tokens: 64,
                        temperature: None,
                        model_id: pin.map(str::to_owned),
                    },
                    Some("local".into()),
                    vec![],
                )
            }
        };
        for _ in 0..3 {
            let result = h.port.complete(turn(Some(pin)));
            assert!(
                matches!(result, Err(InferenceError::ModelPinRefused)),
                "{case}: {result:?}"
            );
        }
        assert_eq!(
            wire.posts.load(Ordering::SeqCst),
            0,
            "{case}: no transport call"
        );
        assert_eq!(
            h.attempts(),
            vec![],
            "{case}: a refused pin writes no reservation"
        );

        // The sendable control reaches the wire (the stub's tool-use reply is only an answer to
        // a tool turn).
        let control = h.port.complete(turn(None));
        assert!(!tool || control.is_ok(), "{case}: {control:?}");
        assert_eq!(wire.posts.load(Ordering::SeqCst), 1, "{case}");
        assert_eq!(h.attempts().len(), 1, "{case}");
    }
}

/// The driver's intent refusals are judged BEFORE the guard reserves, through the real guard
/// with a priced, within-budget request: no attempt row and no POST for each, and the one
/// admission still serves the sendable control. A guard that reserved first would leave a row.
#[test]
fn anthropic_malformed_tool_reply_intent_refusals_precede_the_real_guards_reservation() {
    for (case, max_tokens, temperature) in [
        ("sampling fixed", 64, Some(0.5)),
        ("cap below the range", 0, None),
    ] {
        let (h, wire) = rig(reply(json!({"input_tokens": 11, "output_tokens": 30})));
        for _ in 0..3 {
            let sent = shaped_turn(&h, max_tokens, temperature, None, None).with_reasoning(
                ReasoningIntent {
                    effort: None,
                    if_unsatisfiable: Unsatisfiable::Refuse,
                },
            );
            assert!(h.port.complete(sent).is_err(), "{case}");
        }
        assert_eq!(
            wire.posts.load(Ordering::SeqCst),
            0,
            "{case}: no transport call"
        );
        assert_eq!(h.attempts(), vec![], "{case}: refused before a reservation");
        h.port
            .complete(tool_turn(&h, None, None))
            .unwrap_or_else(|_| panic!("{case}: the control is sent"));
        assert_eq!(wire.posts.load(Ordering::SeqCst), 1, "{case}");
        assert_eq!(h.attempts().len(), 1, "{case}");
    }

    // A tool turn presented to an origin that is not the vendor's.
    let wire = Arc::new(Wire {
        posts: AtomicUsize::new(0),
        reply: StdMutex::new(reply(json!({"input_tokens": 11, "output_tokens": 30}))),
    });
    let transport = Arc::clone(&wire);
    let h = Bud::with_driver(
        Plane::sso(override_permit(&alice())),
        &policy(),
        move |_| {
            Arc::new(
                maos_providers::AnthropicProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(transport),
                    "https://llm.example.test".into(),
                    DEFAULT_MODEL.into(),
                    KEY.into(),
                )
                .unwrap(),
            )
        },
    );
    h.ctl.tick().unwrap();
    for _ in 0..3 {
        assert!(h.port.complete(tool_turn(&h, None, None)).is_err());
    }
    assert_eq!(
        wire.posts.load(Ordering::SeqCst),
        0,
        "foreign origin: no POST"
    );
    assert_eq!(h.attempts(), vec![], "foreign origin: no reservation");
}

/// Two dispatches that share one observation slot are each settled by their OWN reply: a cheap
/// first reply fills the slot, then a second reply that errors without publishing is charged at
/// its full reservation and never at the first reply's cost; a reply from another model stays at
/// its reservation too, and a request carrying no slot is passed through unchanged.
#[test]
fn anthropic_malformed_tool_reply_each_dispatch_settles_on_its_own_observation() {
    let valid = || reply(json!({"input_tokens": 11, "output_tokens": 30}));
    let policy_text = policy_for(&[], 2);

    // Billed first, then an unusable second reply on the same slot.
    let (h, wire) = rig_with(valid(), KEY, &policy_text);
    let slot = Arc::new(std::sync::OnceLock::new());
    h.port
        .complete(tool_turn(&h, None, Some(&slot)))
        .expect("a billed reply");
    *wire.reply.lock().unwrap() = reply(json!({}));
    let second = h.port.complete(tool_turn(&h, None, Some(&slot)));
    assert!(
        matches!(second, Err(InferenceError::MalformedResponse(_))),
        "{second:?}"
    );
    let attempts = h.attempts();
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0].2, Some(ACTUAL), "the first reply's own usage");
    assert_eq!(
        (attempts[1].1, attempts[1].2),
        (RESERVED, None),
        "the second attempt stays at its reservation"
    );

    // A reply from another model than the priced one stays at the reservation.
    let (h, _wire) = rig_with(
        reply_of(
            "claude-haiku-4-5",
            json!({"input_tokens": 11, "output_tokens": 30}),
        ),
        KEY,
        &policy_text,
    );
    let slot = Arc::new(std::sync::OnceLock::new());
    let _ = h.port.complete(tool_turn(&h, None, Some(&slot)));
    let attempts = h.attempts();
    assert_eq!(attempts.len(), 1);
    assert_eq!(
        attempts[0].2.unwrap_or(attempts[0].1),
        RESERVED,
        "a mismatched receipt is not priced as the request"
    );

    // No slot installed (a replay passes the request on unchanged): the driver sees no capture,
    // no observation exists, and the reply is billed for the usage it carries.
    let (h, wire) = rig_with(valid(), KEY, &policy_text);
    let sent = tool_turn(&h, None, None);
    assert!(!sent.captures_model_observation());
    h.port.complete(sent.clone()).expect("a billed reply");
    assert_eq!(wire.posts.load(Ordering::SeqCst), 1);
    assert!(sent.model_observation().is_none());
    let attempts = h.attempts();
    assert_eq!(attempts.len(), 1);
    assert_eq!((attempts[0].1, attempts[0].2), (RESERVED, Some(ACTUAL)));
}

/// A caller slot that already holds an earlier receipt cannot take a later one. When that later
/// reply names another model, the dispatch is refused with the driver's model-mismatch error, as
/// it was before the guard kept a private slot, and the attempt stays at its reservation.
#[test]
fn anthropic_malformed_tool_reply_a_reused_slot_still_refuses_a_wrong_model_reply() {
    let valid = || reply(json!({"input_tokens": 11, "output_tokens": 30}));
    let (h, wire) = rig_with(valid(), KEY, &policy_for(&[], 2));
    let slot = Arc::new(std::sync::OnceLock::new());
    h.port
        .complete(tool_turn(&h, None, Some(&slot)))
        .expect("a billed reply");
    let first_receipt = slot.get().cloned().expect("the first receipt");

    *wire.reply.lock().unwrap() = reply_of(
        "claude-haiku-4-5",
        json!({"input_tokens": 11, "output_tokens": 30}),
    );
    let second = h.port.complete(tool_turn(&h, None, Some(&slot)));
    match second {
        Err(InferenceError::MalformedResponse(message)) => assert_eq!(
            message,
            "response model is missing or is not the requested model"
        ),
        other => panic!("expected the model-mismatch refusal, got {other:?}"),
    }
    assert_eq!(wire.posts.load(Ordering::SeqCst), 2);
    assert_eq!(
        slot.get(),
        Some(&first_receipt),
        "the earlier receipt stays"
    );
    let attempts = h.attempts();
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0].2, Some(ACTUAL));
    assert_eq!(
        (attempts[1].1, attempts[1].2),
        (RESERVED, None),
        "the mismatched attempt keeps its reservation"
    );
}

/// A recording wrapped around the Anthropic driver cannot keep a tool turn, so it refuses one
/// before the guard reserves: no POST, no attempt row, no admission consumed, and the turn is
/// published as refused with no handle.
#[test]
fn anthropic_malformed_tool_reply_a_recording_refuses_the_turn_before_a_reservation() {
    use maos_bin::cassette_replay::{CassetteRecordProvider, CassetteRecorder};
    let wire = Arc::new(Wire {
        posts: AtomicUsize::new(0),
        reply: StdMutex::new(reply(json!({"input_tokens": 11, "output_tokens": 30}))),
    });
    let transport = Arc::clone(&wire);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recording.json");
    let h = Bud::with_driver(
        Plane::sso(override_permit(&alice())),
        &policy(),
        move |_| {
            let inner = Arc::new(
                maos_providers::AnthropicProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(transport),
                    "https://api.anthropic.com".into(),
                    "claude-haiku-5-5".into(),
                    KEY.into(),
                )
                .unwrap(),
            );
            let recorder = Arc::new(CassetteRecorder::new(path, "spirit".into(), "s".into()));
            Arc::new(CassetteRecordProvider::new(inner, recorder)) as Arc<dyn Provider>
        },
    );
    h.ctl.tick().unwrap();
    for _ in 0..3 {
        let sent = tool_turn(&h, None, None);
        let result = h.port.complete(sent.clone());
        let refusal = ContinuationRefusal::RecordingUnsupported.as_str();
        assert!(
            matches!(&result, Err(error) if format!("{error:?}").contains(refusal)),
            "the refusal names the recording, not another check: {}",
            result.is_ok()
        );
        assert!(matches!(
            published(&sent),
            Some(ContinuationOutcome::Refused(
                ContinuationRefusal::RecordingUnsupported
            ))
        ));
    }
    assert_eq!(wire.posts.load(Ordering::SeqCst), 0, "no transport call");
    assert_eq!(h.attempts(), vec![], "a refused turn writes no reservation");
}
