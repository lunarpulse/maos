#![cfg(feature = "network")]
#![forbid(unsafe_code)]
//! The native tool-turn tracer through the real kernel Inference Port, the real
//! Anthropic driver and a counting transport; who may use a continuation; and
//! that its bytes reach no sink but the wire.
//!
//! The replies are documented-shape synthetics (see
//! `crates/maos-providers/tests/fixtures/continuation/README.md`); no live
//! vendor validation is claimed.

#[path = "../src/model_attribution.rs"]
#[allow(dead_code)]
mod model_attribution;
#[path = "support/continuation_world.rs"]
mod world;

use std::sync::Arc;

use maos_bin::continuation_tracer::{
    registry_authority, EventSourceError, Tracer, TracerError, TurnSpec, LIST_EVENTS,
};
use maos_domain::cost::CostScope;
use maos_domain::invariants::i1::{CapabilityToken, IntentClass, Scope};
use maos_domain::ports::continuation::{
    ContinuationOutcome, ContinuationRefusal, ContinuationRequest, ToolResult,
};
use maos_domain::ports::inference::{
    InferenceError, InferencePort, InferenceRequest, InferenceResponse,
};
use maos_kernel_core::iac::transparency_log::{FrameFilter, FrameKind};
use maos_kernel_core::inference::router::MultiProviderRouter;
use maos_kernel_core::inference::InferencePortAdapter;
use maos_providers::{OllamaProvider, Provider, ProviderError};
use serde_json::{json, Value};
use world::*;

#[path = "continuation_isolation_s8/vendors.rs"]
mod vendors;

#[test]
fn tracer_completes_a_tool_turn_and_runs_the_real_operation() {
    let world = World::new();
    let transport = Counting::with(&[FIRST_REPLY, FINAL_REPLY]);
    let calendar = Calendar::new(false);
    let tracer = world.tracer(world.port(driver(&transport)), Arc::clone(&calendar));
    let token = world.owned_token("alice", "task-1");

    let report = tracer.run(&spec(), &token).expect("the turn completes");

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
    tracer.run(&spec(), &token).expect("the turn completes");
    assert_eq!(calendar.queries().len(), 1);
    assert_same_json(&transport.body(1), SECOND_BODY_ERROR);
}

#[test]
fn tracer_accepts_a_reply_without_thinking_and_answers_an_unknown_tool_with_an_error() {
    let world = World::new();
    let transport = Counting::with(&[FIRST_REPLY_NO_THINKING, FINAL_REPLY]);
    let tracer = world.tracer(world.port(driver(&transport)), Calendar::new(false));
    let token = world.owned_token("alice", "task-1");
    tracer.run(&spec(), &token).expect("the turn completes");
    assert_same_json(&transport.body(1), SECOND_BODY_NO_THINKING);

    let mut unknown: Value = serde_json::from_str(FIRST_REPLY_NO_THINKING).unwrap();
    unknown["content"][1]["name"] = json!("delete_events");
    let transport = Counting::with(&[&unknown.to_string(), FINAL_REPLY]);
    let calendar = Calendar::new(false);
    let tracer = world.tracer(world.port(driver(&transport)), Arc::clone(&calendar));
    let report = tracer.run(&spec(), &token).expect("the turn completes");
    assert_eq!(
        report.calls,
        ["unknown"],
        "a name the model chose is never reported"
    );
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
        let error = tracer.run(&spec(), &token).expect_err(label);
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
    let first = tracer.first_request(&spec(), token).unwrap();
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

/// A fixed clock inside one price-book window.
struct FixedClock;

impl maos_domain::approval_hold::HoldClock for FixedClock {
    fn mono_ns(&self) -> u64 {
        0
    }
    fn wall_ns(&self) -> u64 {
        // 2023-11 (UTC).
        1_700_000_000_000_000_000
    }
}

const BUDGET_SPIRIT: &str = "budgeted-spirit";
const BUDGET_WINDOW: &str = "2023-11";

/// `driver` behind the production budget guard of a Spirit with a roomy budget, over this
/// world's ledger. Returns the guarded driver and the window's spend.
fn budget_guarded(
    world: &World,
    driver: Arc<dyn Provider>,
) -> (Arc<dyn Provider>, impl Fn() -> i64 + '_) {
    use maos_bin::budget_control::{guard_providers, BudgetControl, Resolver};
    use maos_bin::budget_deny::DenyPublisher;
    use maos_bin::budget_policy::BudgetPolicy;
    let policy = Arc::new(
        BudgetPolicy::parse(
            &json!({
                "version": 1, "delta_ms": 1000, "max_admissions": 1, "max_outstanding": 1,
                "max_attempt_micro_usd": 1_000_000,
                "prices": [{"provider": "anthropic", "model": "claude-haiku-5-5",
                            "in_micro_per_1k": 100, "out_micro_per_1k": 300,
                            "max_input_tokens": 20_000, "default": true}],
                "budgets": [{"spirit": BUDGET_SPIRIT, "limit_micro_usd": 100_000_000}],
            })
            .to_string(),
        )
        .expect("a valid policy"),
    );
    let control = BudgetControl::open(
        policy,
        Arc::clone(&world.log),
        Arc::new(FixedClock),
        1,
        Arc::new(maos_kernel_core::capability::cap_policy::PolicyTable::new()),
        Arc::new(DenyPublisher::default()),
    )
    .expect("open the ledger");
    control.set_resolver(Resolver {
        instance_of: Box::new(|pid| (pid == PID).then(|| (BUDGET_SPIRIT.to_owned(), 1))),
        pid_of: Box::new(|spirit| (spirit == BUDGET_SPIRIT).then_some(PID)),
    });
    control.tick().expect("open the epoch");
    let mut drivers = std::collections::BTreeMap::from([("anthropic".to_owned(), driver)]);
    guard_providers(&mut drivers, &control);
    let guarded = drivers.remove("anthropic").unwrap();
    let log = Arc::clone(&world.log);
    (guarded, move || {
        i64::try_from(log.budget_spend(BUDGET_SPIRIT, BUDGET_WINDOW).unwrap()).unwrap()
    })
}

#[test]
fn isolation_a_rotated_credential_with_a_forced_fingerprint_collision_cannot_use_the_state() {
    let world = World::new();
    let transport_a = Counting::with(&[FIRST_REPLY]);
    let transport_b = Counting::with(&[FINAL_REPLY]);
    let rotated = Arc::new(
        maos_providers::AnthropicProvider::with_api_key(
            maos_domain::outbound::fixture::policed(transport_b.clone()),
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
    let (guarded_b, spend) = budget_guarded(&world, b);
    let (port_a, port_b) = (world.port(a), world.port(guarded_b));
    let token = world.owned_token("alice", "task-1");
    let tracer = world.tracer(Arc::clone(&port_a), Calendar::new(false));
    let (sent, outcome) = first_turn(&port_a, &tracer, &token);
    let req = resumed_request(&world, &token, &spec().prompt, &sent, &outcome);
    assert_dropped(&port_b, req, "rotated credential");
    assert_eq!(transport_b.posts(), 0);
    assert_eq!(spend(), 0, "a dropped continuation writes no reservation");

    // Control: the guard reserves and dispatches a request the driver can send.
    let plain = InferenceRequest::new(
        PID,
        token.clone(),
        "a plain question".into(),
        maos_domain::ports::inference::InferenceOptions {
            max_tokens: 64,
            temperature: None,
            model_id: None,
        },
        Some("anthropic".into()),
        vec![],
    );
    port_b.complete(plain).expect("a sendable request");
    assert_eq!(transport_b.posts(), 1);
    assert!(spend() > 0, "the dispatched request is reserved");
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
        tracer.run(&spec(), &unbound),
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
                    OllamaProvider::new(
                        maos_domain::outbound::fixture::policed(other.clone()),
                        ENDPOINT.into(),
                        "llama3.1:8b".into(),
                    )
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
    let req = tracer.first_request(&spec(), &token).unwrap();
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
/// attribution frame or a replay record. A second marker sits in a tool-call
/// argument, which `Debug` of a call or an outcome would otherwise print.
#[test]
fn secrecy_the_artifact_reaches_no_sink_but_the_wire() {
    const CALL_MARKER: &str = "CALL-ARGUMENT-MARKER-8e04";
    let world = World::new();
    let mut reply: Value = serde_json::from_str(FIRST_REPLY).unwrap();
    reply["content"][0]["thinking"] = json!(MARKER);
    reply["content"][0]["signature"] = json!(MARKER);
    reply["content"][1]["data"] = json!(MARKER);
    reply["content"][3]["input"]["start"] = json!(CALL_MARKER);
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
    let report = tracer.run(&spec(), &token).expect("the whole turn");
    assert_eq!(transport.posts(), 2);

    // The turn, then a refused one over the same held state. The first response
    // is kept: it is a sink of its own.
    let first = tracer.first_request(&spec(), &token).unwrap();
    let sent = first.clone();
    let first_response = port.complete(first).expect("first turn");
    let outcome = sent
        .continuation()
        .and_then(ContinuationRequest::outcome)
        .cloned()
        .expect("outcome");
    let ContinuationOutcome::ToolUse { calls, held } = outcome.clone() else {
        panic!("expected a tool use");
    };
    let refused = resumed_request(&world, &token, "a different question", &sent, &outcome);
    let refusal = port
        .complete(refused.clone())
        .expect_err("binding mismatch");
    let accepted = resumed_request(&world, &token, &spec().prompt, &sent, &outcome);
    let completed = port.complete(accepted.clone()).expect("second turn");
    assert_eq!(transport.posts(), 4);

    // Positive controls: both markers are in the held bytes and on the second wire
    // request, the marker in the call is in the parsed call, and the scan below does
    // read the journaled prompt.
    assert!(contains(held.bytes(), MARKER));
    assert!(contains(held.bytes(), CALL_MARKER));
    assert!(contains(transport.body(1).as_bytes(), MARKER));
    assert!(contains(transport.body(1).as_bytes(), CALL_MARKER));
    assert_eq!(calls[0].input["start"], CALL_MARKER);
    assert!(first_response.text.contains("calendar"));
    let journal = world.log_bytes();
    assert!(contains(&journal, &spec().prompt));

    let sinks: Vec<(&str, String)> = vec![
        (
            "transparency log and attribution frames",
            String::from_utf8_lossy(&journal).into_owned(),
        ),
        ("kernel-logged prompt", spec().prompt),
        ("first response", format!("{first_response:?}")),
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
        ("a call", format!("{:?}", calls[0])),
        (
            "results",
            format!("{:?}", accepted.continuation().unwrap().results()),
        ),
        (
            "tools",
            format!("{:?}", accepted.continuation().unwrap().tools()),
        ),
        ("turn spec", format!("{:?}", spec())),
        ("tracer report", format!("{report:?}")),
    ];
    for (name, text) in sinks {
        for secret in [MARKER, CALL_MARKER, KEY] {
            assert!(!text.contains(secret), "{secret} reached {name}");
        }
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

/// An inference port after which the token is revoked, as when its Spirit is paused or its
/// token expires while the model is answering.
struct RevokingPort {
    inner: Arc<InferencePortAdapter>,
    registry: Arc<maos_kernel_core::capability::CapabilityRegistryAdapter>,
    after: usize,
    calls: std::sync::atomic::AtomicUsize,
}

impl InferencePort for RevokingPort {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        let response = self.inner.complete(req)?;
        if self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 == self.after {
            self.registry.revoke_all_for_pid(PID);
        }
        Ok(response)
    }
}

#[test]
fn isolation_a_token_revoked_while_the_model_answers_runs_no_operation() {
    let world = World::new();
    let transport = Counting::with(&[FIRST_REPLY, FINAL_REPLY]);
    let calendar = Calendar::new(false);
    let port = Arc::new(RevokingPort {
        inner: world.port(driver(&transport)),
        registry: Arc::clone(&world.registry),
        after: 1,
        calls: Default::default(),
    });
    let tracer = Tracer::new(
        port,
        registry_authority(Arc::clone(&world.registry)),
        Arc::clone(&calendar) as Arc<dyn maos_bin::continuation_tracer::EventSource>,
    );
    let token = world.owned_token("alice", "task-1");
    let error = tracer.run(&spec(), &token).expect_err("revoked");
    assert!(matches!(error, TracerError::Revoked), "{error:?}");
    assert!(calendar.queries().is_empty(), "no operation ran");
    assert_eq!(transport.posts(), 1, "no result was sent");
}

#[test]
fn isolation_the_owner_is_checked_before_each_operation_and_handed_to_the_source() {
    use maos_bin::continuation_tracer::EventSource;
    use maos_domain::ports::continuation::ContinuationOwner;
    // Two calls; the registry loses the token while the first operation runs.
    struct Revoking {
        registry: Arc<maos_kernel_core::capability::CapabilityRegistryAdapter>,
        seen: std::sync::Mutex<Vec<(String, String)>>,
    }
    impl EventSource for Revoking {
        fn list_events_as(
            &self,
            owner: &ContinuationOwner,
            _: &Value,
        ) -> Result<Value, EventSourceError> {
            if !is_calendar_owner(owner) {
                return Err(EventSourceError::NotAuthorized);
            }
            self.seen
                .lock()
                .unwrap()
                .push((owner.principal().to_owned(), owner.task().to_owned()));
            self.registry.revoke_all_for_pid(PID);
            Ok(json!({"events": []}))
        }
    }
    let world = World::new();
    let mut two: Value = serde_json::from_str(FIRST_REPLY).unwrap();
    let mut second_call = two["content"][3].clone();
    second_call["id"] = json!("toolu_synthetic_02");
    two["content"].as_array_mut().unwrap().push(second_call);
    let transport = Counting::with(&[&two.to_string(), FINAL_REPLY]);
    let source = Arc::new(Revoking {
        registry: Arc::clone(&world.registry),
        seen: Default::default(),
    });
    let tracer = Tracer::new(
        world.port(driver(&transport)),
        registry_authority(Arc::clone(&world.registry)),
        Arc::clone(&source) as Arc<dyn EventSource>,
    );
    let token = world.owned_token("alice", "task-1");
    let error = tracer.run(&spec(), &token).expect_err("revoked mid-turn");
    assert!(matches!(error, TracerError::Revoked), "{error:?}");
    assert_eq!(
        *source.seen.lock().unwrap(),
        [("alice".to_owned(), "task-1".to_owned())],
        "one operation, as the authenticated owner; the second never ran"
    );
    assert_eq!(transport.posts(), 1);
}

/// A source holding the events of several owners. It authorizes the owner at each read against
/// its own grants, which it can withdraw; it reads nothing for an owner it does not recognize.
struct OwnerEvents {
    events: Vec<((&'static str, &'static str), &'static str, &'static str)>,
    grants: std::sync::Mutex<Vec<(String, String)>>,
    /// Withdraw the first owner's grant once its first read has been served.
    withdraw_after_first_read: bool,
    reads: std::sync::Mutex<Vec<(String, String, bool)>>,
}

const ALICE_EVENT: &str = "ALICE-ONLY-EVENT-5a1f";
const BOB_EVENT: &str = "BOB-ONLY-EVENT-93c2";

impl OwnerEvents {
    fn new(granted: &[(&str, &str)], withdraw_after_first_read: bool) -> Arc<Self> {
        Arc::new(Self {
            events: vec![
                (("alice", "task-1"), "2026-12-19T09:30:00Z", ALICE_EVENT),
                (("bob", "task-1"), "2026-12-19T14:00:00Z", BOB_EVENT),
            ],
            grants: std::sync::Mutex::new(
                granted
                    .iter()
                    .map(|(p, t)| ((*p).to_owned(), (*t).to_owned()))
                    .collect(),
            ),
            withdraw_after_first_read,
            reads: Default::default(),
        })
    }

    /// (principal, task, served) for each read, in order.
    fn reads(&self) -> Vec<(String, String, bool)> {
        self.reads.lock().unwrap().clone()
    }
}

impl maos_bin::continuation_tracer::EventSource for OwnerEvents {
    fn list_events_as(
        &self,
        owner: &maos_domain::ports::continuation::ContinuationOwner,
        query: &Value,
    ) -> Result<Value, EventSourceError> {
        let (principal, task) = (owner.principal().to_owned(), owner.task().to_owned());
        let mut grants = self.grants.lock().unwrap();
        let granted = grants.contains(&(principal.clone(), task.clone()));
        self.reads
            .lock()
            .unwrap()
            .push((principal.clone(), task.clone(), granted));
        if !granted {
            return Err(EventSourceError::NotAuthorized);
        }
        let (Some(start), Some(end)) = (query["start"].as_str(), query["end"].as_str()) else {
            return Err(EventSourceError::InvalidQuery);
        };
        let mine: Vec<Value> = self
            .events
            .iter()
            .filter(|((p, t), s, _)| *p == principal && *t == task && *s >= start && *s < end)
            .map(|(_, s, title)| json!({ "start": s, "title": title }))
            .collect();
        if self.withdraw_after_first_read {
            grants.clear();
        }
        Ok(json!({ "events": mine }))
    }
}

fn two_call_reply() -> String {
    let mut two: Value = serde_json::from_str(FIRST_REPLY).unwrap();
    let mut second_call = two["content"][3].clone();
    second_call["id"] = json!("toolu_synthetic_02");
    two["content"].as_array_mut().unwrap().push(second_call);
    two.to_string()
}

#[test]
fn owner_source_authorization_two_owners_each_reach_the_model_with_only_their_events() {
    let world = World::new();
    let source = OwnerEvents::new(&[("alice", "task-1"), ("bob", "task-1")], false);
    for (principal, own, other) in [
        ("alice", ALICE_EVENT, BOB_EVENT),
        ("bob", BOB_EVENT, ALICE_EVENT),
    ] {
        let transport = Counting::with(&[FIRST_REPLY, FINAL_REPLY]);
        let tracer = Tracer::new(
            world.port(driver(&transport)),
            registry_authority(Arc::clone(&world.registry)),
            Arc::clone(&source) as Arc<dyn maos_bin::continuation_tracer::EventSource>,
        );
        let token = world.owned_token(principal, "task-1");
        tracer.run(&spec(), &token).expect("the turn completes");
        assert_eq!(transport.posts(), 2, "{principal}");
        let second = transport.body(1);
        assert!(
            second.contains(own),
            "{principal}: own event reached the model"
        );
        assert!(
            !second.contains(other),
            "{principal}: another owner's event reached the model"
        );
        assert!(!transport.body(0).contains(other), "{principal}");
    }
    assert_eq!(
        source.reads(),
        [
            ("alice".to_owned(), "task-1".to_owned(), true),
            ("bob".to_owned(), "task-1".to_owned(), true)
        ],
        "one read per owner, each as that owner"
    );
}

#[test]
fn owner_source_authorization_an_owner_the_source_does_not_recognize_gets_nothing() {
    let world = World::new();
    let source = OwnerEvents::new(&[("alice", "task-1"), ("bob", "task-1")], false);
    let transport = Counting::with(&[FIRST_REPLY, FINAL_REPLY]);
    let tracer = Tracer::new(
        world.port(driver(&transport)),
        registry_authority(Arc::clone(&world.registry)),
        Arc::clone(&source) as Arc<dyn maos_bin::continuation_tracer::EventSource>,
    );
    // Authenticated by the registry, but unknown to the source.
    let token = world.owned_token("carol", "task-1");
    tracer
        .run(&spec(), &token)
        .expect("the model is told the read failed");
    let second = transport.body(1);
    assert!(!second.contains(ALICE_EVENT) && !second.contains(BOB_EVENT));
    let second: Value = serde_json::from_str(&second).unwrap();
    let result = &second["messages"][2]["content"][0];
    assert_eq!(result["is_error"], true);
    assert_eq!(result["content"], "not authorized");
    assert_eq!(
        source.reads(),
        [("carol".to_owned(), "task-1".to_owned(), false)]
    );

    // An owner whose registry token is unknown reaches neither the source nor the wire.
    let transport = Counting::with(&[FIRST_REPLY, FINAL_REPLY]);
    let tracer = Tracer::new(
        world.port(driver(&transport)),
        registry_authority(Arc::clone(&world.registry)),
        Arc::clone(&source) as Arc<dyn maos_bin::continuation_tracer::EventSource>,
    );
    let unbound = world.token(CostScope::default());
    let error = tracer.run(&spec(), &unbound).expect_err("no owner");
    assert!(matches!(error, TracerError::Unauthenticated), "{error:?}");
    assert_eq!(transport.posts(), 0);
    assert_eq!(source.reads().len(), 1, "the source was not read");
}

#[test]
fn owner_source_authorization_a_source_failure_reaches_the_model_only_as_its_fixed_text() {
    // The wire text is a function of the kind alone (an exhaustive match: a new kind must be
    // listed here), and equals the text the model has always been told.
    for (kind, text) in [
        (EventSourceError::NotAuthorized, "not authorized"),
        (EventSourceError::Unavailable, "calendar unavailable"),
        (EventSourceError::InvalidQuery, "start and end are required"),
    ] {
        match kind {
            EventSourceError::NotAuthorized
            | EventSourceError::Unavailable
            | EventSourceError::InvalidQuery => {}
        }
        assert_eq!(kind.wire_text(), text);
    }

    // Through the real tracer, driver and transport: each kind arrives as exactly its text,
    // beside the owner's marker nowhere.
    struct Failing(EventSourceError);
    impl maos_bin::continuation_tracer::EventSource for Failing {
        fn list_events_as(
            &self,
            _: &maos_domain::ports::continuation::ContinuationOwner,
            _: &Value,
        ) -> Result<Value, EventSourceError> {
            Err(self.0)
        }
    }
    for kind in [
        EventSourceError::NotAuthorized,
        EventSourceError::Unavailable,
        EventSourceError::InvalidQuery,
    ] {
        let world = World::new();
        let transport = Counting::with(&[FIRST_REPLY, FINAL_REPLY]);
        let tracer = Tracer::new(
            world.port(driver(&transport)),
            registry_authority(Arc::clone(&world.registry)),
            Arc::new(Failing(kind)),
        );
        let token = world.owned_token("alice", "task-1");
        tracer
            .run(&spec(), &token)
            .expect("the model is told the read failed");
        let second: Value = serde_json::from_str(&transport.body(1)).unwrap();
        let result = &second["messages"][2]["content"][0];
        assert_eq!(result["is_error"], true);
        assert_eq!(result["content"], kind.wire_text());
    }
}

#[test]
fn owner_source_authorization_a_grant_withdrawn_at_the_source_refuses_the_next_read() {
    let world = World::new();
    let source = OwnerEvents::new(&[("alice", "task-1"), ("bob", "task-1")], true);
    let transport = Counting::with(&[&two_call_reply(), FINAL_REPLY]);
    let tracer = Tracer::new(
        world.port(driver(&transport)),
        registry_authority(Arc::clone(&world.registry)),
        Arc::clone(&source) as Arc<dyn maos_bin::continuation_tracer::EventSource>,
    );
    // The registry still authenticates alice for both calls; only the source decides.
    let token = world.owned_token("alice", "task-1");
    tracer.run(&spec(), &token).expect("the turn completes");
    let second = transport.body(1);
    assert!(!second.contains(BOB_EVENT));
    assert_eq!(
        second.matches(ALICE_EVENT).count(),
        1,
        "served once, then refused"
    );
    let second: Value = serde_json::from_str(&second).unwrap();
    let results = &second["messages"][2]["content"];
    assert_ne!(results[0]["is_error"], true, "the first read was served");
    assert_eq!(results[1]["is_error"], true);
    assert_eq!(results[1]["content"], "not authorized");
    assert_eq!(
        source.reads(),
        [
            ("alice".to_owned(), "task-1".to_owned(), true),
            ("alice".to_owned(), "task-1".to_owned(), false)
        ]
    );
}

#[test]
fn owner_source_authorization_a_single_owner_source_checks_its_configured_owner() {
    let world = World::new();
    let transport = Counting::with(&[FIRST_REPLY, FINAL_REPLY]);
    let calendar = Calendar::new(false);
    let tracer = world.tracer(world.port(driver(&transport)), Arc::clone(&calendar));
    let token = world.owned_token("bob", "task-1");
    tracer
        .run(&spec(), &token)
        .expect("the model is told the read failed");
    let second: Value = serde_json::from_str(&transport.body(1)).unwrap();
    let result = &second["messages"][2]["content"][0];
    assert_eq!(result["is_error"], true);
    assert_eq!(result["content"], "not authorized");
    assert!(
        calendar.queries().is_empty(),
        "nothing was read for another owner"
    );
}

#[test]
fn tracer_refuses_a_reply_that_asks_for_too_many_operations_before_running_any() {
    let world = World::new();
    let mut many: Value = serde_json::from_str(FIRST_REPLY).unwrap();
    for n in 0..8 {
        let mut call = many["content"][3].clone();
        call["id"] = json!(format!("toolu_extra_{n}"));
        many["content"].as_array_mut().unwrap().push(call);
    }
    let transport = Counting::with(&[&many.to_string()]);
    let calendar = Calendar::new(false);
    let tracer = world.tracer(world.port(driver(&transport)), Arc::clone(&calendar));
    let token = world.owned_token("alice", "task-1");
    let error = tracer.run(&spec(), &token).expect_err("over the limit");
    assert!(
        matches!(error, TracerError::Refused(ContinuationRefusal::Malformed)),
        "{error:?}"
    );
    assert!(calendar.queries().is_empty(), "no operation ran");
    assert_eq!(transport.posts(), 1);
}

#[test]
fn tracer_tells_the_model_an_oversized_result_failed_and_never_sends_it() {
    use maos_bin::continuation_tracer::EventSource;
    use maos_domain::ports::continuation::ContinuationOwner;
    struct Huge;
    impl EventSource for Huge {
        fn list_events_as(
            &self,
            owner: &ContinuationOwner,
            _: &Value,
        ) -> Result<Value, EventSourceError> {
            if !is_calendar_owner(owner) {
                return Err(EventSourceError::NotAuthorized);
            }
            Ok(json!({ "events": "e".repeat(maos_domain::ports::continuation::MAX_RESULT_BYTES) }))
        }
    }
    let world = World::new();
    let transport = Counting::with(&[FIRST_REPLY, FINAL_REPLY]);
    let tracer = Tracer::new(
        world.port(driver(&transport)),
        registry_authority(Arc::clone(&world.registry)),
        Arc::new(Huge),
    );
    let token = world.owned_token("alice", "task-1");
    tracer.run(&spec(), &token).expect("the turn completes");
    let second: Value = serde_json::from_str(&transport.body(1)).unwrap();
    let result = &second["messages"][2]["content"][0];
    assert_eq!(result["is_error"], true);
    assert_eq!(result["content"], "result too large");
}

#[test]
fn isolation_the_pid_of_a_tool_turn_is_the_tokens_and_a_mismatch_reaches_no_wire() {
    let world = World::new();
    let transport = Counting::with(&[FIRST_REPLY]);
    let tracer = world.tracer(world.port(driver(&transport)), Calendar::new(false));
    let token = world.owned_token("alice", "task-1");
    let req = tracer.first_request(&spec(), &token).unwrap();
    assert_eq!(req.spirit_pid, token.spirit_pid);
    // A direct caller naming another Spirit than its token's is refused at admission.
    let mut foreign = tracer.first_request(&spec(), &token).unwrap();
    foreign.spirit_pid = PID + 1;
    let sent = foreign.clone();
    assert!(world.port(driver(&transport)).complete(foreign).is_err());
    assert!(
        !matches!(
            sent.continuation().and_then(ContinuationRequest::outcome),
            Some(ContinuationOutcome::ToolUse { .. })
        ),
        "no handle was issued under another pid"
    );
    assert_eq!(transport.posts(), 0, "nothing was sent");
}

/// The kernel port, shared.
struct Shared(Arc<InferencePortAdapter>);

impl InferencePort for Shared {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        self.0.complete(req)
    }
}

/// The attribution frame of a tool turn whose reply came from another model, or named none,
/// carries the trusted requested model and a fixed classification, never the returned text, and
/// no handle was published.
#[test]
fn isolation_a_returned_model_reaches_no_frame_and_mints_no_handle() {
    let canary = "echo-CANARY-MODEL-6b21";
    for (label, model, class) in [
        ("mismatch", Some(canary), "mismatch"),
        ("missing", None, "missing"),
    ] {
        let world = World::new();
        let mut reply: Value = serde_json::from_str(FIRST_REPLY).unwrap();
        match model {
            Some(model) => reply["model"] = json!(model),
            None => {
                reply.as_object_mut().unwrap().remove("model");
            }
        }
        let transport = Counting::with(&[&reply.to_string()]);
        let host = Arc::new(model_attribution::ModelAttributionPort::new(
            Shared(world.port(driver(&transport))),
            Arc::clone(&world.log),
        ));
        let tracer = Tracer::new(
            host.clone(),
            registry_authority(Arc::clone(&world.registry)),
            Calendar::new(false),
        );
        let token = world.owned_token("alice", "task-1");
        let first = tracer.first_request(&spec(), &token).unwrap();
        let sent = first.clone();
        let error = host.complete(first).expect_err(label);
        assert!(!format!("{error:?}").contains(canary), "{label}: {error:?}");
        assert!(
            matches!(
                sent.continuation().and_then(ContinuationRequest::outcome),
                Some(ContinuationOutcome::Refused(
                    ContinuationRefusal::ReturnedModelMismatch
                        | ContinuationRefusal::ReturnedModelMissing
                ))
            ),
            "{label}: no handle may be published"
        );
        let frames = world
            .log
            .query_frames(FrameFilter {
                kind: Some(FrameKind::TelemetryEvent),
                ..Default::default()
            })
            .unwrap();
        let ours: Vec<_> = frames
            .iter()
            .filter(|f| f.intent == "inference:model-attribution:v1")
            .collect();
        assert_eq!(ours.len(), 1, "{label}");
        let frame: Value = serde_json::from_slice(&ours[0].payload_redacted).unwrap();
        assert_eq!(frame["requested_model"], "claude-haiku-5-5", "{label}");
        assert_eq!(frame["returned_model"], Value::Null, "{label}");
        assert_eq!(frame["matches"], false, "{label}");
        assert_eq!(frame["continuation_model"], class, "{label}");
        assert_eq!(
            frame["input_tokens"], 120,
            "usage is still accounted: {label}"
        );
        assert!(!contains(&world.log_bytes(), canary), "{label}");
    }
}
