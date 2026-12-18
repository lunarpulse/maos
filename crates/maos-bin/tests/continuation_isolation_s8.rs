#![cfg(feature = "network")]
#![forbid(unsafe_code)]
//! The native tool-turn tracer through the real kernel Inference Port, the real
//! Anthropic driver and a counting transport; who may use a continuation; and
//! that its bytes reach no sink but the wire.
//!
//! The replies are documented-shape synthetics (see
//! `crates/maos-providers/tests/fixtures/continuation/README.md`); no live
//! vendor validation is claimed.

#[path = "support/continuation_world.rs"]
mod world;

use std::sync::Arc;

use maos_bin::continuation_tracer::{registry_authority, Tracer, TracerError, LIST_EVENTS};
use maos_domain::cost::CostScope;
use maos_domain::invariants::i1::{CapabilityToken, IntentClass, Scope};
use maos_domain::ports::continuation::{
    ContinuationOutcome, ContinuationRefusal, ContinuationRequest, ToolResult,
};
use maos_domain::ports::inference::{InferenceError, InferencePort, InferenceRequest};
use maos_kernel_core::inference::router::MultiProviderRouter;
use maos_kernel_core::inference::InferencePortAdapter;
use maos_providers::{OllamaProvider, Provider, ProviderError};
use serde_json::{json, Value};
use world::*;

#[test]
fn tracer_completes_a_tool_turn_and_runs_the_real_operation() {
    let world = World::new();
    let transport = Counting::with(&[FIRST_REPLY, FINAL_REPLY]);
    let calendar = Calendar::new(false);
    let tracer = world.tracer(world.port(driver(&transport)), Arc::clone(&calendar));
    let token = world.owned_token("alice", "task-1");

    let report = tracer
        .run(&spec(), PID, &token)
        .expect("the turn completes");

    assert_eq!(
        report.answer,
        "You have one event on 2026-12-19: Standup at 09:30."
    );
    assert_eq!(report.calls, [LIST_EVENTS]);
    assert_eq!(transport.posts(), 2);
    assert_same_json(&transport.body(0), FIRST_BODY);
    assert_same_json(&transport.body(1), SECOND_BODY);
    // The operation ran once, with the model's own input.
    assert_eq!(
        calendar.queries(),
        [json!({"start": "2026-12-19T00:00:00Z", "end": "2026-12-20T00:00:00Z"})]
    );
    // What the kernel journals is the question alone.
    let journaled = world.log_bytes();
    assert!(
        contains(&journaled, &spec().prompt),
        "the prompt is journaled"
    );
    assert!(!contains(&journaled, "SYNTHETIC-PLACEHOLDER"));
    assert_eq!(report.held.len, {
        let sent: Value = serde_json::from_str(FIRST_REPLY).unwrap();
        serde_json::to_vec(&sent["content"]).unwrap().len()
    });
}

#[test]
fn tracer_reports_a_failed_operation_to_the_model_and_still_completes() {
    let world = World::new();
    let transport = Counting::with(&[FIRST_REPLY, FINAL_REPLY]);
    let calendar = Calendar::new(true);
    let tracer = world.tracer(world.port(driver(&transport)), Arc::clone(&calendar));
    let token = world.owned_token("alice", "task-1");
    tracer
        .run(&spec(), PID, &token)
        .expect("the turn completes");
    assert_eq!(calendar.queries().len(), 1);
    assert_same_json(&transport.body(1), SECOND_BODY_ERROR);
}

#[test]
fn tracer_accepts_a_reply_without_thinking_and_answers_an_unknown_tool_with_an_error() {
    let world = World::new();
    let transport = Counting::with(&[FIRST_REPLY_NO_THINKING, FINAL_REPLY]);
    let tracer = world.tracer(world.port(driver(&transport)), Calendar::new(false));
    let token = world.owned_token("alice", "task-1");
    tracer
        .run(&spec(), PID, &token)
        .expect("the turn completes");
    assert_same_json(&transport.body(1), SECOND_BODY_NO_THINKING);

    let mut unknown: Value = serde_json::from_str(FIRST_REPLY_NO_THINKING).unwrap();
    unknown["content"][1]["name"] = json!("delete_events");
    let transport = Counting::with(&[&unknown.to_string(), FINAL_REPLY]);
    let calendar = Calendar::new(false);
    let tracer = world.tracer(world.port(driver(&transport)), Arc::clone(&calendar));
    tracer
        .run(&spec(), PID, &token)
        .expect("the turn completes");
    assert!(
        calendar.queries().is_empty(),
        "an unknown tool runs nothing"
    );
    let second: Value = serde_json::from_str(&transport.body(1)).unwrap();
    let result = &second["messages"][2]["content"][0];
    assert_eq!(result["is_error"], true);
    assert_eq!(result["content"], "unknown tool");
}

#[test]
fn tracer_never_reports_a_cut_off_or_unanswered_turn_as_complete() {
    let world = World::new();
    let token = world.owned_token("alice", "task-1");
    let mut capped: Value = serde_json::from_str(FIRST_REPLY).unwrap();
    capped["stop_reason"] = json!("max_tokens");
    let mut answered: Value = serde_json::from_str(FINAL_REPLY).unwrap();
    answered["content"][0]["text"] = json!("   ");
    type Case = (&'static str, Vec<String>, fn(&TracerError) -> bool);
    let cases: [Case; 4] = [
        ("cut off", vec![capped.to_string()], |e| {
            matches!(e, TracerError::Refused(ContinuationRefusal::OutputCapped))
        }),
        ("no tool call", vec![FINAL_REPLY.to_owned()], |e| {
            matches!(e, TracerError::NoToolCall)
        }),
        (
            "second round",
            vec![FIRST_REPLY.to_owned(), FIRST_REPLY.to_owned()],
            |e| matches!(e, TracerError::Refused(ContinuationRefusal::ToolLoop)),
        ),
        (
            "blank answer",
            vec![FIRST_REPLY.to_owned(), answered.to_string()],
            |e| matches!(e, TracerError::EmptyAnswer),
        ),
    ];
    for (label, replies, expected) in cases {
        let refs: Vec<&str> = replies.iter().map(String::as_str).collect();
        let transport = Counting::with(&refs);
        let tracer = world.tracer(world.port(driver(&transport)), Calendar::new(false));
        let error = tracer.run(&spec(), PID, &token).expect_err(label);
        assert!(expected(&error), "{label}: {error:?}");
    }
}

/// The request that sends `held` back with one result per call, owned by whoever
/// the registry authenticates `token` as.
fn resumed_request(
    world: &World,
    token: &CapabilityToken,
    prompt: &str,
    sent: &InferenceRequest,
    outcome: &ContinuationOutcome,
) -> InferenceRequest {
    let ContinuationOutcome::ToolUse { calls, held } = outcome else {
        panic!("expected a tool use");
    };
    let owner = registry_authority(Arc::clone(&world.registry)).owner_of(token);
    let ctx = sent.continuation().expect("a continuation");
    InferenceRequest::new(
        PID,
        token.clone(),
        prompt.into(),
        maos_domain::ports::inference::InferenceOptions {
            max_tokens: 1024,
            temperature: None,
            model_id: None,
        },
        Some("anthropic".into()),
        vec![],
    )
    .with_continuation(ContinuationRequest::resumed(
        owner,
        ctx.system().map(str::to_owned),
        ctx.tools().to_vec(),
        held.clone(),
        calls
            .iter()
            .map(|call| ToolResult {
                tool_use_id: call.id.clone(),
                content: "{}".into(),
                is_error: false,
            })
            .collect(),
    ))
}

/// A first request answered by `port`, with what the driver published for it.
fn first_turn(
    port: &InferencePortAdapter,
    tracer: &Tracer,
    token: &CapabilityToken,
) -> (InferenceRequest, ContinuationOutcome) {
    let first = tracer.first_request(&spec(), PID, token).unwrap();
    let sent = first.clone();
    port.complete(first).expect("first turn");
    let outcome = sent
        .continuation()
        .and_then(ContinuationRequest::outcome)
        .cloned()
        .expect("outcome");
    (sent, outcome)
}

fn assert_dropped(port: &InferencePortAdapter, req: InferenceRequest, label: &str) {
    let sent = req.clone();
    let error = port.complete(req).expect_err(label);
    assert!(
        matches!(&error, InferenceError::MalformedResponse(m) if m == "request refused: continuation binding_mismatch"),
        "{label}: {error:?}"
    );
    assert!(
        matches!(
            sent.continuation().and_then(ContinuationRequest::outcome),
            Some(ContinuationOutcome::Dropped(
                ContinuationRefusal::BindingMismatch
            ))
        ),
        "{label}"
    );
}

/// Two drivers over the same credential bytes, model and endpoint: their
/// rate-bucket fingerprints collide.
#[test]
fn isolation_a_credential_reload_with_a_colliding_fingerprint_cannot_use_the_state() {
    let world = World::new();
    let transport_a = Counting::with(&[FIRST_REPLY, FINAL_REPLY]);
    let transport_b = Counting::with(&[]);
    let (a, b) = (driver(&transport_a), driver(&transport_b));
    assert_eq!(a.credential_fingerprint(), b.credential_fingerprint());
    let (port_a, port_b) = (world.port(a), world.port(b));
    let token = world.owned_token("alice", "task-1");
    let tracer = world.tracer(Arc::clone(&port_a), Calendar::new(false));

    let (sent, outcome) = first_turn(&port_a, &tracer, &token);
    // The reloaded driver refuses it before any transport call.
    let req = resumed_request(&world, &token, &spec().prompt, &sent, &outcome);
    assert_dropped(&port_b, req, "reloaded credential");
    assert_eq!(transport_b.posts(), 0);
    // The issuing driver takes it back.
    let req = resumed_request(&world, &token, &spec().prompt, &sent, &outcome);
    port_a.complete(req).expect("the issuing driver");
    assert_eq!(transport_a.posts(), 2);
}

/// A driver that reports a chosen rate-bucket fingerprint, whatever its credential.
struct ForcedFingerprint(Arc<dyn Provider>, u64);

impl Provider for ForcedFingerprint {
    fn complete(
        &self,
        req: &InferenceRequest,
    ) -> Result<maos_domain::ports::inference::InferenceResponse, ProviderError> {
        self.0.complete(req)
    }

    fn check_intent(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        self.0.check_intent(req)
    }

    fn credential_fingerprint(&self) -> u64 {
        self.1
    }
}

#[test]
fn isolation_a_rotated_credential_with_a_forced_fingerprint_collision_cannot_use_the_state() {
    let world = World::new();
    let transport_a = Counting::with(&[FIRST_REPLY]);
    let transport_b = Counting::with(&[]);
    let rotated = Arc::new(
        maos_providers::AnthropicProvider::with_api_key(
            transport_b.clone(),
            ENDPOINT.into(),
            "claude-haiku-5-5".into(),
            "sk-ant-api03-ROTATED-0123456789abcdefghij".into(),
        )
        .unwrap(),
    );
    let (a, b) = (driver(&transport_a), rotated);
    assert_ne!(a.credential_fingerprint(), b.credential_fingerprint());
    let forced = 0x34_01;
    let a = Arc::new(ForcedFingerprint(a, forced));
    let b = Arc::new(ForcedFingerprint(b, forced));
    assert_eq!(a.credential_fingerprint(), b.credential_fingerprint());
    let (port_a, port_b) = (world.port(a), world.port(b));
    let token = world.owned_token("alice", "task-1");
    let tracer = world.tracer(Arc::clone(&port_a), Calendar::new(false));
    let (sent, outcome) = first_turn(&port_a, &tracer, &token);
    let req = resumed_request(&world, &token, &spec().prompt, &sent, &outcome);
    assert_dropped(&port_b, req, "rotated credential");
    assert_eq!(transport_b.posts(), 0);
}

#[test]
fn isolation_a_mismatch_in_a_fallback_chain_is_refused_once_and_never_retried() {
    let world = World::new();
    let transport = Counting::with(&[FIRST_REPLY]);
    let provider = driver(&transport);
    let port = world.port(provider.clone());
    let token = world.owned_token("alice", "task-1");
    let tracer = world.tracer(Arc::clone(&port), Calendar::new(false));
    let (sent, outcome) = first_turn(&port, &tracer, &token);
    let router = MultiProviderRouter::new(
        [("anthropic".to_owned(), provider as Arc<dyn Provider>)]
            .into_iter()
            .collect(),
        Some("anthropic".into()),
    );
    let req = resumed_request(&world, &token, "another question", &sent, &outcome);
    let error = router
        .dispatch_with_fallback("anthropic", &["anthropic".to_owned()], &req)
        .expect_err("a changed context is refused");
    assert!(
        matches!(&error, ProviderError::Serde(m) if m == "request refused: continuation binding_mismatch"),
        "{error:?}"
    );
    assert_eq!(
        transport.posts(),
        1,
        "the refusal is not a retriable failure"
    );
}

#[test]
fn isolation_another_principal_or_task_cannot_use_the_state() {
    let world = World::new();
    let transport = Counting::with(&[FIRST_REPLY]);
    let port = world.port(driver(&transport));
    let alice = world.owned_token("alice", "task-1");
    let tracer = world.tracer(Arc::clone(&port), Calendar::new(false));
    let (sent, outcome) = first_turn(&port, &tracer, &alice);
    for (label, token) in [
        ("another principal", world.owned_token("bob", "task-1")),
        ("another task", world.owned_token("alice", "task-2")),
        (
            "another principal and task",
            world.owned_token("bob", "task-2"),
        ),
    ] {
        let req = resumed_request(&world, &token, &spec().prompt, &sent, &outcome);
        assert_dropped(&port, req, label);
    }
    assert_eq!(transport.posts(), 1, "no other owner reached the wire");
}

#[test]
fn isolation_ownership_comes_only_from_the_verified_token_and_its_bound_scope() {
    let world = World::new();
    let authority = registry_authority(Arc::clone(&world.registry));
    let alice = world.owned_token("alice", "task-1");
    assert!(authority.owner_of(&alice).is_some());

    // No bound scope: nothing to authenticate, whatever the cost frame would infer.
    let unbound = world
        .registry
        .issue_with_mediation(
            PID,
            Scope::ProviderInfer {
                provider: "anthropic".into(),
            },
            300,
            [0u8; 32],
            IntentClass::Standard,
        )
        .unwrap();
    assert!(authority.owner_of(&unbound).is_none());
    // A scope with only half of the identity is not an owner either.
    let half = |scope: CostScope| world.token(scope);
    assert!(authority
        .owner_of(&half(CostScope {
            session_principal: Some("alice".into()),
            task_ref: None
        }))
        .is_none());
    assert!(authority
        .owner_of(&half(CostScope {
            session_principal: None,
            task_ref: Some("task-1".into())
        }))
        .is_none());
    // A token the registry does not know is not verified, whatever its fields say.
    let forged = CapabilityToken::new(alice.token_id, PID, alice.expiry_ns, [7; 64]);
    assert!(authority.owner_of(&forged).is_none());

    // The tracer refuses to start without an owner: nothing is sent.
    let transport = Counting::with(&[]);
    let tracer = world.tracer(world.port(driver(&transport)), Calendar::new(false));
    assert!(matches!(
        tracer.run(&spec(), PID, &unbound),
        Err(TracerError::Unauthenticated)
    ));
    assert_eq!(transport.posts(), 0);

    // A revoked pid has no owner afterwards.
    world.registry.revoke_all_for_pid(PID);
    assert!(authority.owner_of(&alice).is_none());
}

#[test]
fn isolation_a_fallback_walk_cannot_start_a_fresh_turn_on_another_driver() {
    let world = World::new();
    let transport = Counting::with(&[]);
    transport
        .replies
        .lock()
        .unwrap()
        .push_back((503, r#"{"type":"error"}"#.into()));
    let other = Counting::with(&[]);
    let router = MultiProviderRouter::new(
        [
            (
                "anthropic".to_owned(),
                driver(&transport) as Arc<dyn Provider>,
            ),
            (
                "ollama".to_owned(),
                Arc::new(
                    OllamaProvider::new(other.clone(), ENDPOINT.into(), "llama3.1:8b".into())
                        .unwrap(),
                ) as Arc<dyn Provider>,
            ),
        ]
        .into_iter()
        .collect(),
        Some("anthropic".into()),
    );
    let port = world.port(driver(&Counting::with(&[])));
    let tracer = world.tracer(port, Calendar::new(false));
    let token = world.owned_token("alice", "task-1");
    let req = tracer.first_request(&spec(), PID, &token).unwrap();
    let error = router
        .dispatch_with_fallback("anthropic", &["ollama".to_owned()], &req)
        .expect_err("the fallback refuses a continuation");
    assert!(
        matches!(&error, ProviderError::Serde(m) if m == "request refused: continuation provider_unsupported"),
        "{error:?}"
    );
    assert_eq!(transport.posts(), 1, "the primary was tried once");
    assert_eq!(
        other.posts(),
        0,
        "no fresh turn was started on the fallback"
    );
}

/// The artifact's bytes reach the wire and the held state only: not the prompt
/// the kernel journals, the transparency log, an error, a `Debug` rendering, the
/// attribution frame or a replay record.
#[test]
fn secrecy_the_artifact_reaches_no_sink_but_the_wire() {
    let world = World::new();
    let mut reply: Value = serde_json::from_str(FIRST_REPLY).unwrap();
    reply["content"][0]["thinking"] = json!(MARKER);
    reply["content"][0]["signature"] = json!(MARKER);
    reply["content"][1]["data"] = json!(MARKER);
    let transport = Counting::with(&[
        &reply.to_string(),
        FINAL_REPLY,
        &reply.to_string(),
        FINAL_REPLY,
    ]);
    let port = world.port(driver(&transport));
    let tracer = world.tracer(Arc::clone(&port), Calendar::new(false));
    let token = world.owned_token("alice", "task-1");

    // The whole turn through the tracer, whose report is a sink too.
    let report = tracer.run(&spec(), PID, &token).expect("the whole turn");
    assert_eq!(transport.posts(), 2);

    // The turn, then a refused one over the same held state.
    let (sent, outcome) = first_turn(&port, &tracer, &token);
    let ContinuationOutcome::ToolUse { calls, held } = outcome.clone() else {
        panic!("expected a tool use");
    };
    let refused = resumed_request(&world, &token, "a different question", &sent, &outcome);
    let refusal = port
        .complete(refused.clone())
        .expect_err("binding mismatch");
    let accepted = resumed_request(&world, &token, &spec().prompt, &sent, &outcome);
    let completed = port.complete(accepted.clone()).expect("second turn");
    let response = &completed;
    assert_eq!(transport.posts(), 4);

    // Positive controls: the marker is in the held bytes and on the second wire
    // request, and the scan below does read the journaled prompt.
    assert!(contains(held.bytes(), MARKER));
    assert!(contains(transport.body(1).as_bytes(), MARKER));
    let journal = world.log_bytes();
    assert!(contains(&journal, &spec().prompt));

    let sinks: Vec<(&str, String)> = vec![
        (
            "transparency log and attribution frames",
            String::from_utf8_lossy(&journal).into_owned(),
        ),
        ("kernel-logged prompt", spec().prompt),
        ("first response", format!("{response:?}")),
        ("second response", format!("{completed:?}")),
        ("refusal error", format!("{refusal:?} {refusal}")),
        (
            "request debug",
            format!("{:?} {:?} {:?}", sent, refused, accepted),
        ),
        ("outcome debug", format!("{outcome:?}")),
        ("held debug", format!("{held:?}")),
        (
            "continuation debug",
            format!("{:?} {:?}", sent.continuation(), accepted.continuation()),
        ),
        ("calls", format!("{calls:?}")),
        ("tracer report", format!("{report:?}")),
    ];
    for (name, text) in sinks {
        assert!(!text.contains(MARKER), "the artifact reached {name}");
        assert!(!text.contains(KEY), "the credential reached {name}");
    }
}

/// The journal scan is not blind: a marker in the prompt, the one text the
/// kernel journals, is found by it.
#[test]
fn secrecy_the_journal_scan_sees_a_marker_in_the_logged_prompt() {
    let world = World::new();
    let transport = Counting::with(&[FINAL_REPLY]);
    let port = world.port(driver(&transport));
    let token = world.owned_token("alice", "task-1");
    let req = InferenceRequest::new(
        PID,
        token,
        format!("a question carrying {MARKER}"),
        Default::default(),
        Some("anthropic".into()),
        vec![],
    );
    port.complete(req).expect("an ordinary request");
    assert!(contains(&world.log_bytes(), MARKER));
}
