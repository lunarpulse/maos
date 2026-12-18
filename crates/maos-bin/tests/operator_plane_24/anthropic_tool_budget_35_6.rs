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
use maos_domain::ports::inference::{ModelObservation, StopReason};

const KEY: &str = "sk-ant-api03-BUDGET-WITNESS-KEY-0123456789";

fn policy() -> String {
    json!({
        "version": 1, "delta_ms": 1000, "max_admissions": 1, "max_outstanding": 1,
        "max_attempt_micro_usd": 50_000,
        "prices": [{"provider":"local","model":"claude-haiku-5-5","in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000,"default":true}],
        "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 100_000}],
    })
    .to_string()
}

fn reply(usage: serde_json::Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "id": "msg_synthetic", "model": "claude-haiku-5-5",
        "content": [],
        "stop_reason": "tool_use",
        "usage": usage,
    }))
    .unwrap()
}

/// A guarded Anthropic driver over a counting transport answering with `bytes`.
fn rig(bytes: Vec<u8>) -> (Bud, Arc<Wire>) {
    let wire = Arc::new(Wire {
        posts: AtomicUsize::new(0),
        reply: StdMutex::new(bytes),
    });
    let transport = Arc::clone(&wire);
    let h = Bud::with_driver(
        Plane::sso(override_permit(&alice())),
        &policy(),
        move |_| {
            Arc::new(
                maos_providers::AnthropicProvider::with_api_key(
                    transport,
                    "https://api.anthropic.com".into(),
                    "claude-haiku-5-5".into(),
                    KEY.into(),
                )
                .unwrap(),
            )
        },
    );
    h.ctl.tick().unwrap();
    (h, wire)
}

/// A first tool turn of 64 output tokens owned by the bearer of the harness token.
fn tool_turn(
    h: &Bud,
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
            max_tokens: 64,
            temperature: None,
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

/// A pin that is the driver's own credential is refused by the driver behind the guard: no
/// attempt row, no POST, and no admission consumed, so the epoch's one admission still serves the
/// sendable control.
#[test]
fn anthropic_malformed_tool_reply_credential_pins_are_refused_before_a_reservation() {
    let (h, wire) = rig(reply(json!({"input_tokens": 11, "output_tokens": 30})));
    for pin in [
        KEY,
        "claude-haiku-5-5-sk-ant-api03-BUDGET-WITNESS-KEY-0123456789",
    ] {
        for _ in 0..3 {
            let sent = tool_turn(&h, Some(pin), None);
            assert!(h.port.complete(sent).is_err(), "{pin}");
        }
    }
    assert_eq!(wire.posts.load(Ordering::SeqCst), 0, "no transport call");
    assert_eq!(h.attempts(), vec![], "a refused pin writes no reservation");

    let sent = tool_turn(&h, None, None);
    h.port
        .complete(sent)
        .expect("the control is sent and billed");
    assert_eq!(wire.posts.load(Ordering::SeqCst), 1);
    assert_eq!(h.attempts().len(), 1);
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
                    transport,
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
        assert!(h.port.complete(sent.clone()).is_err());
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
