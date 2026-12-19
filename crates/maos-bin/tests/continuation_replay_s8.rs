#![cfg(feature = "network")]
#![forbid(unsafe_code)]
//! Digest-only, offline replay of a tool turn. The evidence a recording keeps is
//! kind, digest and byte length; replay serves it back strictly and offline; a
//! changed digest or bound plan fails without advancing the cursor; and the
//! stand-in handle replay produces is refused by every live path before a
//! reservation or a transport call.
//!
//! No cassette file is read or written by the harness: it is in memory. The
//! committed v1 and v2 cassettes and their plan digests are untouched.

#[path = "support/continuation_world.rs"]
mod world;

use std::sync::Arc;

use maos_bin::cassette_replay::{CassetteRecordProvider, CassetteRecorder, CassetteReplayProvider};
use maos_bin::continuation_replay::{
    ContinuationRecorder, ContinuationReplayPort, RecordIncomplete, ReplayEntry,
};
use maos_bin::continuation_tracer::{registry_authority, Tracer};
use maos_domain::ports::continuation::{
    ContinuationEvidence, ContinuationKind, ContinuationOutcome, ContinuationRefusal,
    ContinuationRequest, HeldContinuation, OwnerAuthority, ToolResult,
};
use maos_domain::ports::inference::{InferenceError, InferencePort, InferenceRequest};
use maos_providers::{Provider, ProviderError};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use world::*;

#[path = "continuation_replay_s8/vendors.rs"]
mod vendors;

/// A live turn recorded as evidence, with the marker planted in the artifact.
struct Recorded {
    entries: Vec<ReplayEntry>,
    report: maos_bin::continuation_tracer::TurnReport,
    artifact: Vec<u8>,
}

fn record_a_live_turn() -> Recorded {
    let world = World::new();
    let mut reply: Value = serde_json::from_str(FIRST_REPLY).unwrap();
    reply["content"][0]["signature"] = json!(MARKER);
    reply["content"][1]["data"] = json!(MARKER);
    let transport = Counting::with(&[&reply.to_string(), FINAL_REPLY]);
    let recorder = Arc::new(ContinuationRecorder::new(world.port(driver(&transport))));
    let tracer = Tracer::new(
        recorder.clone(),
        registry_authority(Arc::clone(&world.registry)),
        Calendar::new(false),
    );
    let token = world.owned_token("alice", "task-1");
    let report = tracer.run(&spec(), &token).expect("the live turn");
    let sent: Value = serde_json::from_str(&reply.to_string()).unwrap();
    Recorded {
        entries: recorder.finish().expect("a whole record"),
        report,
        artifact: serde_json::to_vec(&sent["content"]).unwrap(),
    }
}

fn offline_tracer(port: Arc<ContinuationReplayPort>) -> Tracer {
    offline_tracer_for(port, "alice", "task-1")
}

/// An authority that names `(principal, task)` for any token the host presents.
fn replay_authority(principal: &'static str, task: &'static str) -> OwnerAuthority {
    OwnerAuthority::new(move |_| {
        Some(maos_domain::ports::continuation::AuthenticatedScope {
            principal: principal.into(),
            task: task.into(),
        })
    })
}

/// A replay port that authenticates owners as `(principal, task)`.
fn replay_port_for(
    entries: Vec<ReplayEntry>,
    principal: &'static str,
    task: &'static str,
) -> Arc<ContinuationReplayPort> {
    Arc::new(ContinuationReplayPort::new(
        entries,
        replay_authority(principal, task),
    ))
}

fn replay_port(entries: Vec<ReplayEntry>) -> Arc<ContinuationReplayPort> {
    replay_port_for(entries, "alice", "task-1")
}

/// A replay tracer whose authority names `(principal, task)`: a recording is released only to the
/// owner it was recorded for.
fn offline_tracer_for(
    port: Arc<ContinuationReplayPort>,
    principal: &'static str,
    task: &'static str,
) -> Tracer {
    Tracer::new(
        port,
        replay_authority(principal, task),
        Calendar::new(false),
    )
}

#[test]
fn replay_serves_the_recorded_turn_offline_and_matches_the_live_report() {
    let recorded = record_a_live_turn();
    assert_eq!(recorded.entries.len(), 2);
    let port = replay_port(recorded.entries.clone());
    let token = maos_domain::invariants::i1::CapabilityToken::new(
        maos_domain::invariants::i1::TokenId([3; 16]),
        PID,
        0,
        [0; 64],
    );
    let report = offline_tracer(Arc::clone(&port))
        .run(&spec(), &token)
        .expect("the replayed turn");
    assert_eq!(report, recorded.report, "replay reproduces the live turn");
    assert_eq!(port.served(), 2);
}

#[test]
fn replay_evidence_is_kind_digest_and_length_only() {
    let recorded = record_a_live_turn();
    let digest: String = Sha256::digest(&recorded.artifact)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let first = recorded.entries[0].evidence_json();
    assert_eq!(first["outcome"], "tool_use");
    assert_eq!(
        first["produced"],
        json!({
            "kind": "anthropic_assistant_content",
            "sha256": digest,
            "len": recorded.artifact.len(),
        })
    );
    assert_eq!(first["sent"], Value::Null);
    let second = recorded.entries[1].evidence_json();
    assert_eq!(
        second["sent"], first["produced"],
        "the second turn names the first"
    );
    for entry in &recorded.entries {
        let shown = format!("{:?} {}", entry, entry.evidence_json());
        for secret in [MARKER, "SYNTHETIC-PLACEHOLDER", KEY, "toolu_synthetic"] {
            assert!(!shown.contains(secret), "evidence carries {secret}");
        }
    }
}

fn first_of(entries: &[ReplayEntry]) -> (Arc<ContinuationReplayPort>, Tracer, InferenceRequest) {
    let port = replay_port(entries.to_vec());
    let tracer = offline_tracer(Arc::clone(&port));
    let token = maos_domain::invariants::i1::CapabilityToken::new(
        maos_domain::invariants::i1::TokenId([3; 16]),
        PID,
        0,
        [0; 64],
    );
    let first = tracer.first_request(&spec(), &token).unwrap();
    (port, tracer, first)
}

fn drift_of(
    result: Result<maos_domain::ports::inference::InferenceResponse, InferenceError>,
) -> String {
    match result {
        Err(InferenceError::MalformedResponse(message)) => message,
        other => panic!("expected a strict replay refusal, got {other:?}"),
    }
}

#[test]
fn replay_a_changed_digest_or_bound_plan_fails_strictly_without_advancing() {
    let recorded = record_a_live_turn();
    let (port, _tracer, first) = first_of(&recorded.entries);

    // The first exchange: the prompt, the plan digest and the tools are each bound.
    let mut other_prompt = first.clone();
    other_prompt.prompt.push('!');
    assert_eq!(
        drift_of(port.complete(other_prompt)),
        "continuation replay drift at seq 0: prompt"
    );
    let mut other_plan = first.clone();
    other_plan.options.max_tokens = 2048;
    assert_eq!(
        drift_of(port.complete(other_plan)),
        "continuation replay drift at seq 0: plan"
    );
    let mut other_model = first.clone();
    other_model.options.model_id = Some("claude-sonnet-5-5".into());
    assert_eq!(
        drift_of(port.complete(other_model)),
        "continuation replay drift at seq 0: plan"
    );
    let mut tool = first.continuation().unwrap().tools()[0].clone();
    tool.description.push('!');
    let other_tools = InferenceRequest::new(
        PID,
        first.capability_token.clone(),
        first.prompt.clone(),
        first.options.clone(),
        first.provider_id.clone(),
        vec![],
    )
    .with_continuation(ContinuationRequest::first_turn(
        first.continuation().unwrap().owner().cloned(),
        first.continuation().unwrap().system().map(str::to_owned),
        vec![tool],
    ));
    assert_eq!(
        drift_of(port.complete(other_tools)),
        "continuation replay drift at seq 0: context"
    );
    assert_eq!(port.served(), 0, "no refusal advanced the cursor");
    port.complete(first.clone())
        .expect("the exact request is still served first");
    assert_eq!(port.served(), 1);

    // The second exchange: the evidence of the artifact sent back is bound.
    let ContinuationOutcome::ToolUse { calls, held } = first
        .continuation()
        .and_then(ContinuationRequest::outcome)
        .cloned()
        .expect("the replay published the tool use")
    else {
        panic!("expected a tool use");
    };
    assert!(held.is_replay_only());
    let build = |held: HeldContinuation, content: &str| {
        let ctx = first.continuation().unwrap();
        InferenceRequest::new(
            PID,
            first.capability_token.clone(),
            first.prompt.clone(),
            first.options.clone(),
            first.provider_id.clone(),
            vec![],
        )
        .with_continuation(ContinuationRequest::resumed(
            ctx.owner().cloned(),
            ctx.system().map(str::to_owned),
            ctx.tools().to_vec(),
            held,
            vec![ToolResult {
                tool_use_id: calls[0].id.clone(),
                content: content.into(),
                is_error: false,
            }],
        ))
    };
    // The recorded results, so only the evidence of the artifact can differ.
    let recorded_results = r#"{"events":[{"end":"2026-12-19T10:00:00Z","start":"2026-12-19T09:30:00Z","title":"Standup"}]}"#;
    let evidence = held.evidence();
    let mut other_digest = evidence;
    other_digest.digest[0] ^= 1;
    let mut other_len = evidence;
    other_len.len += 1;
    for (label, stand_in) in [
        ("digest", HeldContinuation::replay_only(other_digest)),
        ("length", HeldContinuation::replay_only(other_len)),
    ] {
        let message = drift_of(port.complete(build(stand_in, recorded_results)));
        assert_eq!(
            message, "continuation replay drift at seq 1: continuation evidence",
            "{label}"
        );
    }
    // Other results are a different bound context.
    let message = drift_of(port.complete(build(held.clone(), "{}")));
    assert_eq!(message, "continuation replay drift at seq 1: context");
    assert_eq!(port.served(), 1, "no refusal advanced the cursor");
    port.complete(build(held, recorded_results))
        .expect("the recorded evidence and results are served");
    assert_eq!(port.served(), 2);
}

#[test]
fn replay_only_stand_ins_are_refused_by_every_live_path_before_the_wire() {
    let recorded = record_a_live_turn();
    let (port, _tracer, first) = first_of(&recorded.entries);
    port.complete(first.clone())
        .expect("replayed first exchange");
    let ContinuationOutcome::ToolUse { calls, held } = first
        .continuation()
        .and_then(ContinuationRequest::outcome)
        .cloned()
        .unwrap()
    else {
        panic!("expected a tool use");
    };
    assert!(held.is_replay_only());
    assert!(held.bytes().is_empty(), "a stand-in has no bytes");

    // The same stand-in offered to the real driver, directly and through the
    // kernel port, is refused and nothing is sent.
    let world = World::new();
    let transport = Counting::with(&[]);
    let live = driver(&transport);
    let token = world.owned_token("alice", "task-1");
    let owner = registry_authority(Arc::clone(&world.registry)).owner_of(&token);
    let ctx = first.continuation().unwrap();
    let build = || {
        InferenceRequest::new(
            PID,
            token.clone(),
            spec().prompt,
            maos_domain::ports::inference::InferenceOptions {
                max_tokens: 1024,
                ..Default::default()
            },
            Some("anthropic".into()),
            vec![],
        )
        .with_continuation(ContinuationRequest::resumed(
            owner.clone(),
            ctx.system().map(str::to_owned),
            ctx.tools().to_vec(),
            held.clone(),
            vec![ToolResult {
                tool_use_id: calls[0].id.clone(),
                content: "{}".into(),
                is_error: false,
            }],
        ))
    };
    let req = build();
    match live.check_intent(&req) {
        Err(ProviderError::Serde(message)) => {
            assert_eq!(message, "request refused: continuation replay_only")
        }
        other => panic!("expected the replay-only refusal, got {other:?}"),
    }
    assert!(matches!(
        req.continuation().and_then(ContinuationRequest::outcome),
        Some(ContinuationOutcome::Dropped(
            ContinuationRefusal::ReplayOnly
        ))
    ));
    let port = world.port(live);
    let error = port.complete(build()).expect_err("refused at the port");
    assert!(
        matches!(&error, InferenceError::MalformedResponse(m) if m == "request refused: continuation replay_only"),
        "{error:?}"
    );
    assert_eq!(transport.posts(), 0, "nothing was sent");
}

#[test]
fn a_cassette_cannot_record_or_replay_a_continuation_and_stays_untouched() {
    let world = World::new();
    let token = world.owned_token("alice", "task-1");
    let tracer = world.tracer(
        world.port(driver(&Counting::with(&[]))),
        Calendar::new(false),
    );
    let req = tracer.first_request(&spec(), &token).unwrap();

    // Recording: the inner driver is never reached and no entry is written.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recording.json");
    let recorder = Arc::new(CassetteRecorder::new(
        path.clone(),
        "spirit".into(),
        "s".into(),
    ));
    let transport = Counting::with(&[FIRST_REPLY]);
    let provider = CassetteRecordProvider::new(driver(&transport), Arc::clone(&recorder));
    match provider.complete(&req) {
        Err(ProviderError::Serde(m)) => {
            assert_eq!(m, "cassette refused: continuation recording_unsupported")
        }
        other => panic!("expected the recording refusal, got {other:?}"),
    }
    assert!(provider.check_recording(&req).is_err());
    assert_eq!(transport.posts(), 0);
    assert!(
        recorder.flush().is_err() && !path.exists(),
        "nothing was recorded, so nothing is written"
    );

    // Replay: a committed cassette is opened read-only and never consumed.
    let committed = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../maos-journey-test/cassettes/j0/shell-intro.json");
    let before = std::fs::read(&committed).unwrap();
    let replay = CassetteReplayProvider::from_file(&committed, true).unwrap();
    match replay.complete(&req) {
        Err(ProviderError::Serde(m)) => {
            assert_eq!(m, "cassette refused: continuation provider_unsupported")
        }
        other => panic!("expected the replay refusal, got {other:?}"),
    }
    let served = replay.served_plan_coverage();
    assert_eq!(
        (served.recorded, served.unrecorded_v1, served.seed),
        (0, 0, 0),
        "the refusal consumed no recorded exchange"
    );
    assert_eq!(std::fs::read(&committed).unwrap(), before);
}

#[test]
fn replay_evidence_names_the_kinds_it_knows_and_nothing_else() {
    // A kind added later must be named here and in every consumer's table.
    let evidence = ContinuationEvidence::of(ContinuationKind::AnthropicAssistantContent, b"[]");
    assert_eq!(evidence.kind.as_str(), "anthropic_assistant_content");
    assert_eq!(evidence.len, 2);
    let all = [
        ContinuationRefusal::BindingMismatch,
        ContinuationRefusal::ReplayOnly,
        ContinuationRefusal::OwnerMissing,
        ContinuationRefusal::GenerationUnavailable,
        ContinuationRefusal::Malformed,
        ContinuationRefusal::ResultMismatch,
        ContinuationRefusal::ToolLoop,
        ContinuationRefusal::OutputCapped,
        ContinuationRefusal::RecordingUnsupported,
        ContinuationRefusal::ProviderUnsupported,
        ContinuationRefusal::ReturnedModelMissing,
        ContinuationRefusal::ReturnedModelMismatch,
    ];
    let names: Vec<&str> = all.iter().map(|why| why.as_str()).collect();
    let mut unique = names.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), all.len(), "{names:?}");
}

fn replay_token() -> maos_domain::invariants::i1::CapabilityToken {
    maos_domain::invariants::i1::CapabilityToken::new(
        maos_domain::invariants::i1::TokenId([3; 16]),
        PID,
        0,
        [0; 64],
    )
}

#[test]
fn replay_releases_a_recording_only_to_the_owner_and_provider_it_belongs_to() {
    let recorded = record_a_live_turn();
    for (label, principal, task) in [
        ("another principal", "bob", "task-1"),
        ("another task", "alice", "task-2"),
    ] {
        let port = replay_port_for(recorded.entries.clone(), principal, task);
        let error = offline_tracer_for(Arc::clone(&port), principal, task)
            .run(&spec(), &replay_token())
            .expect_err(label);
        assert!(
            matches!(&error, maos_bin::continuation_tracer::TracerError::Port(InferenceError::MalformedResponse(m))
                if m == "continuation replay drift at seq 0: owner"),
            "{label}: {error:?}"
        );
        assert_eq!(port.served(), 0, "{label}");
    }
    // Another provider key is another recording; so is another Spirit.
    let port = replay_port(recorded.entries.clone());
    let tracer = offline_tracer(Arc::clone(&port));
    let mut other_provider = spec();
    other_provider.provider_id = Some("another".into());
    let request = tracer
        .first_request(&other_provider, &replay_token())
        .unwrap();
    assert_eq!(
        drift_of(port.complete(request)),
        "continuation replay drift at seq 0: owner"
    );
    let mut other_pid = tracer.first_request(&spec(), &replay_token()).unwrap();
    other_pid.spirit_pid = PID + 1;
    assert_eq!(
        drift_of(port.complete(other_pid)),
        "continuation replay: the request's owner is not authenticated"
    );
    assert_eq!(port.served(), 0);
    // A request with no authenticated owner is never served.
    let anonymous = InferenceRequest::new(
        PID,
        replay_token(),
        spec().prompt,
        maos_domain::ports::inference::InferenceOptions {
            max_tokens: spec().max_tokens,
            ..Default::default()
        },
        spec().provider_id,
        vec![],
    )
    .with_continuation(ContinuationRequest::first_turn(None, spec().system, vec![]));
    assert!(port.complete(anonymous).is_err());
    assert_eq!(port.served(), 0);
}

#[test]
fn replay_a_refused_but_billable_exchange_is_recorded_and_reproduced() {
    let world = World::new();
    let mut capped: Value = serde_json::from_str(FIRST_REPLY).unwrap();
    capped["stop_reason"] = json!("max_tokens");
    // Cut off at the output cap, and a second round of tool use: both are billable
    // replies the driver returns with a typed refusal.
    for (label, replies, expected, count) in [
        (
            "output cap",
            vec![capped.to_string()],
            ContinuationRefusal::OutputCapped,
            1usize,
        ),
        (
            "second round",
            vec![FIRST_REPLY.to_owned(), FIRST_REPLY.to_owned()],
            ContinuationRefusal::ToolLoop,
            2usize,
        ),
    ] {
        let refs: Vec<&str> = replies.iter().map(String::as_str).collect();
        let transport = Counting::with(&refs);
        let recorder = Arc::new(ContinuationRecorder::new(world.port(driver(&transport))));
        let tracer = Tracer::new(
            recorder.clone(),
            registry_authority(Arc::clone(&world.registry)),
            Calendar::new(false),
        );
        let token = world.owned_token("alice", "task-1");
        let live = tracer.run(&spec(), &token).expect_err(label);
        assert!(
            matches!(&live, maos_bin::continuation_tracer::TracerError::Refused(why) if *why == expected),
            "{label}: {live:?}"
        );
        let entries = recorder.finish().expect("a whole record");
        assert_eq!(entries.len(), count, "{label}");
        let last = entries.last().unwrap().evidence_json();
        assert_eq!(last["outcome"], "refused", "{label}");
        assert_eq!(last["refusal"], expected.as_str(), "{label}");

        let port = replay_port(entries);
        let replayed = offline_tracer(Arc::clone(&port))
            .run(&spec(), &replay_token())
            .expect_err(label);
        assert!(
            matches!(&replayed, maos_bin::continuation_tracer::TracerError::Refused(why) if *why == expected),
            "{label}: {replayed:?}"
        );
        assert_eq!(
            port.served(),
            count,
            "{label}: the refused exchange was served"
        );
    }
}

#[test]
fn replay_never_advances_for_an_outcome_that_was_not_delivered() {
    let recorded = record_a_live_turn();
    let (port, tracer, first) = first_of(&recorded.entries);
    // A request whose context was already answered (here by a live exchange) is not
    // served again, and the cursor stays where it was.
    let answered = first.clone();
    assert!(answered
        .continuation()
        .unwrap()
        .publish(ContinuationOutcome::Completed));
    assert_eq!(
        drift_of(port.complete(answered.clone())),
        "continuation replay drift at seq 0: context already answered"
    );
    assert_eq!(port.served(), 0);
    assert!(
        matches!(
            answered
                .continuation()
                .and_then(ContinuationRequest::outcome),
            Some(ContinuationOutcome::Completed)
        ),
        "the earlier outcome stands"
    );
    // A fresh context is still served from the start.
    let fresh = tracer.first_request(&spec(), &replay_token()).unwrap();
    port.complete(fresh).expect("served first");
    assert_eq!(port.served(), 1);
}

#[test]
fn replay_a_recorder_is_bounded_and_hands_its_record_over() {
    let world = World::new();
    // A turn is two exchanges; a third is refused before it is sent.
    let transport = Counting::with(&[FIRST_REPLY, FINAL_REPLY, FINAL_REPLY]);
    let recorder = Arc::new(ContinuationRecorder::new(world.port(driver(&transport))));
    let tracer = Tracer::new(
        recorder.clone(),
        registry_authority(Arc::clone(&world.registry)),
        Calendar::new(false),
    );
    let token = world.owned_token("alice", "task-1");
    tracer.run(&spec(), &token).expect("the turn");
    let third = tracer.first_request(&spec(), &token).unwrap();
    assert!(recorder.complete(third).is_err());
    assert_eq!(
        transport.posts(),
        2,
        "the full record refused before sending"
    );
    let entries = recorder.finish().expect("whole");
    assert_eq!(entries.len(), 2);
    assert!(recorder.finish().unwrap().is_empty(), "ownership moved out");

    // An exchange too large to keep whole makes the record incomplete, never quietly short.
    let mut big: Value = serde_json::from_str(FINAL_REPLY).unwrap();
    big["content"][0]["text"] = json!("a".repeat(300 * 1024));
    let transport = Counting::with(&[FIRST_REPLY, &big.to_string()]);
    let recorder = Arc::new(ContinuationRecorder::new(world.port(driver(&transport))));
    let tracer = Tracer::new(
        recorder.clone(),
        registry_authority(Arc::clone(&world.registry)),
        Calendar::new(false),
    );
    tracer
        .run(&spec(), &token)
        .expect("the live turn still completes");
    assert!(matches!(recorder.finish(), Err(RecordIncomplete)));
}

const NOT_AUTHENTICATED: &str = "continuation replay: the request's owner is not authenticated";

#[test]
fn replay_authenticates_the_presented_token_and_refuses_an_impersonated_pid() {
    let recorded = record_a_live_turn();
    let port = replay_port(recorded.entries.clone());
    let tracer = offline_tracer(Arc::clone(&port));
    // A valid owner of the same principal and task with another pid, whose request names the
    // recorded pid: neither the cursor nor the context moves.
    let other = maos_domain::invariants::i1::CapabilityToken::new(
        maos_domain::invariants::i1::TokenId([4; 16]),
        PID + 1,
        0,
        [0; 64],
    );
    let mut impersonating = tracer.first_request(&spec(), &other).unwrap();
    impersonating.spirit_pid = PID;
    assert_eq!(
        drift_of(port.complete(impersonating.clone())),
        NOT_AUTHENTICATED
    );
    assert!(impersonating
        .continuation()
        .and_then(ContinuationRequest::outcome)
        .is_none());
    // An owner that is not the bearer of the token the request presents.
    let mut swapped = tracer.first_request(&spec(), &replay_token()).unwrap();
    swapped.capability_token = other;
    assert_eq!(drift_of(port.complete(swapped.clone())), NOT_AUTHENTICATED);
    assert!(swapped
        .continuation()
        .and_then(ContinuationRequest::outcome)
        .is_none());
    assert_eq!(port.served(), 0);
    // The owner the host authenticates is still served.
    let genuine = tracer.first_request(&spec(), &replay_token()).unwrap();
    port.complete(genuine).expect("the recorded owner");
    assert_eq!(port.served(), 1);
}

/// A port that holds every exchange in flight until released.
#[derive(Default)]
struct Gated {
    entered: std::sync::atomic::AtomicUsize,
    release: std::sync::atomic::AtomicBool,
}

impl Gated {
    fn entered(&self) -> usize {
        self.entered.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn release(&self) {
        self.release
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

impl InferencePort for Gated {
    fn complete(
        &self,
        _: InferenceRequest,
    ) -> Result<maos_domain::ports::inference::InferenceResponse, InferenceError> {
        self.entered
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        while !self.release.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        Ok(maos_domain::ports::inference::InferenceResponse {
            text: "answer".into(),
            stop_reason: maos_domain::ports::inference::StopReason::StopSequence,
            usage: maos_domain::ports::inference::TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            provider_attribution: maos_domain::ports::inference::ProviderAttribution {
                provider_id: "test".into(),
                endpoint_url: "https://example.test".into(),
                model_id: Some("m".into()),
            },
        })
    }
}

fn plain_request() -> InferenceRequest {
    InferenceRequest::new(
        PID,
        replay_token(),
        "question".into(),
        maos_domain::ports::inference::InferenceOptions {
            max_tokens: 16,
            ..Default::default()
        },
        None,
        vec![],
    )
}

fn wait_until(what: &str, condition: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !condition() {
        assert!(std::time::Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn replay_a_recorder_reserves_its_entries_before_the_exchange_is_spent() {
    let gate = Arc::new(Gated::default());
    let recorder = Arc::new(ContinuationRecorder::new(gate.clone()));
    let (sender, receiver) = std::sync::mpsc::channel();
    let mut workers = Vec::new();
    for _ in 0..5 {
        let (recorder, sender) = (Arc::clone(&recorder), sender.clone());
        workers.push(std::thread::spawn(move || {
            let outcome = recorder.complete(plain_request());
            sender.send(outcome.is_err()).unwrap();
        }));
    }
    // While two exchanges are in flight, the other three are refused at once.
    for _ in 0..3 {
        assert!(receiver
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("a refusal"));
    }
    wait_until("two exchanges in flight", || gate.entered() == 2);
    assert_eq!(gate.entered(), 2, "no third exchange was spent");
    gate.release();
    for worker in workers {
        worker.join().unwrap();
    }
    assert_eq!(gate.entered(), 2);
}

#[test]
fn replay_a_record_is_not_handed_over_while_an_exchange_is_in_flight() {
    let gate = Arc::new(Gated::default());
    let recorder = Arc::new(ContinuationRecorder::new(gate.clone()));
    let worker = {
        let recorder = Arc::clone(&recorder);
        std::thread::spawn(move || recorder.complete(plain_request()).is_ok())
    };
    wait_until("one exchange in flight", || gate.entered() == 1);
    // The record it belongs to is handed over incomplete, never as a whole turn.
    assert!(matches!(recorder.finish(), Err(RecordIncomplete)));
    gate.release();
    assert!(worker.join().unwrap(), "the exchange itself is not failed");
    // It does not land in the record that began after the hand-over.
    assert!(recorder.finish().expect("a clean record").is_empty());
}
