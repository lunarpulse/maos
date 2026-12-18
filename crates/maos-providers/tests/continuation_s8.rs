#![forbid(unsafe_code)]
//! The Anthropic client-tool turn through the real driver and a counting
//! transport: the two request bodies against byte goldens, the artifact sent
//! back unchanged and in order, malformed turns refused before the wire, and
//! every part of the binding independently discarding the artifact.
//!
//! The replies are documented-shape synthetics (`tests/fixtures/continuation/
//! README.md`): they prove how the driver treats such a reply, not that a model
//! emits it, and no live validation is claimed.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::continuation::{
    AuthenticatedScope, ContinuationOutcome, ContinuationRefusal, ContinuationRequest,
    HeldContinuation, OwnerAuthority, ToolCall, ToolDefinition, ToolResult,
};
use maos_domain::ports::inference::{
    Effort, InferenceOptions, InferenceRequest, ReasoningIntent, StopReason, Unsatisfiable,
};
use maos_domain::ports::io_subsystem::{HttpExchange, IoError};
use maos_domain::ports::IoSubsystemPort;
use maos_providers::{AnthropicProvider, GeminiProvider, OllamaProvider, OpenAiProvider, Provider};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const KEY: &str = "sk-ant-api03-CONTINUATION-TEST-KEY-0123456789";
const ENDPOINT: &str = "https://test.invalid";
const MODEL: &str = "claude-haiku-5-5";
const MARKER: &str = "ARTIFACT-MARKER-7f3a";

const FIRST_REPLY: &str = include_str!("fixtures/continuation/first_reply.json");
const FIRST_REPLY_NO_THINKING: &str =
    include_str!("fixtures/continuation/first_reply_no_thinking.json");
const FINAL_REPLY: &str = include_str!("fixtures/continuation/final_reply.json");
const FIRST_BODY: &str = include_str!("fixtures/continuation/first_request_body.json");
const SECOND_BODY: &str = include_str!("fixtures/continuation/second_request_body.json");
const SECOND_BODY_ERROR: &str =
    include_str!("fixtures/continuation/second_request_body_error.json");
const SECOND_BODY_NO_THINKING: &str =
    include_str!("fixtures/continuation/second_request_body_no_thinking.json");

const BEFORE_GOLDENS: &str = include_str!("fixtures/anthropic_wire_before_34_1.txt");
/// SHA-256 of the before-goldens file exactly as committed.
const BEFORE_GOLDENS_SHA256: &str =
    "6a37d36703c2519b7a97aafea8deff34c67b361bbd84461b9d35807dd6f6db66";

/// Answers each POST with the next canned reply and records what was sent.
struct Counting {
    replies: Mutex<std::collections::VecDeque<String>>,
    sent: Mutex<Vec<(String, Vec<u8>)>>,
    posts: AtomicUsize,
}

impl Counting {
    fn with(replies: &[&str]) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies.iter().map(|r| (*r).to_owned()).collect()),
            sent: Mutex::default(),
            posts: AtomicUsize::new(0),
        })
    }

    fn posts(&self) -> usize {
        self.posts.load(Ordering::SeqCst)
    }

    fn body(&self, index: usize) -> String {
        String::from_utf8(self.sent.lock().unwrap()[index].1.clone()).expect("utf-8 body")
    }

    fn version(&self, index: usize) -> String {
        self.sent.lock().unwrap()[index].0.clone()
    }
}

impl IoSubsystemPort for Counting {
    fn http_get(&self, _: &str) -> Result<Vec<u8>, IoError> {
        panic!("unexpected GET")
    }
    fn http_post(&self, _: &str, _: &[u8], _: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
        panic!("the driver posts through the exchange")
    }
    fn http_post_exchange(
        &self,
        _: &str,
        body: &[u8],
        headers: &[(&str, &str)],
        _: &str,
    ) -> Result<HttpExchange, IoError> {
        self.posts.fetch_add(1, Ordering::SeqCst);
        let version = headers
            .iter()
            .find(|(name, _)| *name == "anthropic-version")
            .map(|(_, value)| (*value).to_owned())
            .expect("the version header is always sent");
        self.sent.lock().unwrap().push((version, body.to_vec()));
        let reply = self
            .replies
            .lock()
            .unwrap()
            .pop_front()
            .expect("a canned reply for every POST");
        Ok(HttpExchange {
            status: 200,
            body: reply.into_bytes(),
            header: None,
        })
    }
}

fn driver(transport: &Arc<Counting>) -> AnthropicProvider {
    driver_at(transport, ENDPOINT, KEY)
}

fn driver_at(transport: &Arc<Counting>, endpoint: &str, key: &str) -> AnthropicProvider {
    AnthropicProvider::with_api_key(transport.clone(), endpoint.into(), MODEL.into(), key.into())
        .expect("driver")
}

fn token(id: u8, pid: u32) -> CapabilityToken {
    CapabilityToken::new(TokenId([id; 16]), pid, 0, [0; 64])
}

fn authority(principal: &'static str, task: &'static str) -> OwnerAuthority {
    OwnerAuthority::new(move |_| {
        Some(AuthenticatedScope {
            principal: principal.into(),
            task: task.into(),
        })
    })
}

fn list_events() -> ToolDefinition {
    ToolDefinition {
        name: "list_events".into(),
        description: "List the calendar events between two times. Read only.".into(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "start": { "type": "string", "description": "Inclusive start, RFC 3339." },
                "end": { "type": "string", "description": "Exclusive end, RFC 3339." }
            },
            "required": ["start", "end"]
        }),
    }
}

fn other_tool() -> ToolDefinition {
    ToolDefinition {
        name: "list_tasks".into(),
        description: "List open tasks.".into(),
        input_schema: json!({ "type": "object", "properties": {} }),
    }
}

/// Everything a request of the turn is built from; a test changes one field.
#[derive(Clone)]
struct Turn {
    prompt: String,
    system: Option<String>,
    tools: Vec<ToolDefinition>,
    model: Option<String>,
    effort: Option<Effort>,
    token: CapabilityToken,
    principal: &'static str,
    task: &'static str,
}

impl Turn {
    fn new() -> Self {
        Self {
            prompt: "What is on my calendar for 2026-12-19?".into(),
            system: Some(
                "You are a calendar assistant. Read the calendar with list_events and never \
                 invent events."
                    .into(),
            ),
            tools: vec![list_events()],
            model: None,
            effort: None,
            token: token(1, 7),
            principal: "alice",
            task: "task-1",
        }
    }

    fn owner(&self) -> Option<maos_domain::ports::continuation::ContinuationOwner> {
        authority(self.principal, self.task).owner_of(&self.token)
    }

    fn base(&self) -> InferenceRequest {
        InferenceRequest::new(
            self.token.spirit_pid,
            self.token.clone(),
            self.prompt.clone(),
            InferenceOptions {
                max_tokens: 1024,
                temperature: None,
                model_id: self.model.clone(),
            },
            None,
            vec![],
        )
        .with_reasoning(ReasoningIntent {
            effort: self.effort,
            if_unsatisfiable: Unsatisfiable::DegradeAndRecord,
        })
    }

    fn first(&self) -> InferenceRequest {
        self.base()
            .with_continuation(ContinuationRequest::first_turn(
                self.owner(),
                self.system.clone(),
                self.tools.clone(),
            ))
    }

    fn resumed(&self, held: &HeldContinuation, results: Vec<ToolResult>) -> InferenceRequest {
        self.base().with_continuation(ContinuationRequest::resumed(
            self.owner(),
            self.system.clone(),
            self.tools.clone(),
            held.clone(),
            results,
        ))
    }
}

fn outcome(req: &InferenceRequest) -> &ContinuationOutcome {
    req.continuation()
        .and_then(ContinuationRequest::outcome)
        .expect("the driver published an outcome")
}

fn calls_and_held(req: &InferenceRequest) -> (Vec<ToolCall>, HeldContinuation) {
    match outcome(req) {
        ContinuationOutcome::ToolUse { calls, held } => (calls.clone(), held.clone()),
        other => panic!("expected a tool use, got {other:?}"),
    }
}

fn events_result(call: &ToolCall) -> ToolResult {
    ToolResult {
        tool_use_id: call.id.clone(),
        content: json!({"events":[{"start":"2026-12-19T09:30:00Z","end":"2026-12-19T10:00:00Z","title":"Standup"}]}).to_string(),
        is_error: false,
    }
}

/// The first request of `turn` answered by `reply`, giving the held artifact.
fn first_turn(
    turn: &Turn,
    transport: &Arc<Counting>,
    provider: &AnthropicProvider,
) -> (Vec<ToolCall>, HeldContinuation) {
    let first = turn.first();
    provider.complete(&first).expect("first turn");
    assert_eq!(transport.posts(), 1);
    calls_and_held(&first)
}

fn refusal_of(result: Result<(), maos_providers::ProviderError>) -> String {
    match result {
        Err(maos_providers::ProviderError::Serde(message)) => message,
        other => panic!("expected the fixed continuation refusal, got {other:?}"),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[test]
fn tool_turn_round_trip_sends_the_goldens_and_returns_the_final_answer() {
    let transport = Counting::with(&[FIRST_REPLY, FINAL_REPLY]);
    let provider = driver(&transport);
    let turn = Turn::new();

    let first = turn.first();
    let reply = provider.complete(&first).expect("first turn");
    assert_eq!(transport.body(0), FIRST_BODY, "first request bytes");
    assert_eq!(transport.version(0), "2026-10-21");
    assert_eq!(
        reply.stop_reason,
        StopReason::ProviderStop("tool_use".into())
    );
    assert_eq!(reply.text, "I will read your calendar for that day.");
    assert_eq!(reply.usage.input_tokens, 120);
    let (calls, held) = calls_and_held(&first);
    assert_eq!(
        calls,
        vec![ToolCall {
            id: "toolu_synthetic_01".into(),
            name: "list_events".into(),
            input: json!({"start":"2026-12-19T00:00:00Z","end":"2026-12-20T00:00:00Z"}),
        }]
    );
    // The artifact is exactly the reply's content, in its order.
    let sent: Value = serde_json::from_str(FIRST_REPLY).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(held.bytes()).unwrap(),
        sent["content"]
    );
    assert!(!held.is_replay_only());

    let second = turn.resumed(&held, vec![events_result(&calls[0])]);
    let reply = provider.complete(&second).expect("second turn");
    assert_eq!(transport.posts(), 2);
    assert_eq!(transport.body(1), SECOND_BODY, "second request bytes");
    assert_eq!(transport.version(1), "2026-10-21");
    assert_eq!(
        reply.text,
        "You have one event on 2026-12-19: Standup at 09:30."
    );
    assert_eq!(reply.stop_reason, StopReason::StopSequence);
    assert!(matches!(outcome(&second), ContinuationOutcome::Completed));
    // The tools of the second request are the first request's, unchanged.
    let a: Value = serde_json::from_str(&transport.body(0)).unwrap();
    let b: Value = serde_json::from_str(&transport.body(1)).unwrap();
    assert_eq!(a["tools"], b["tools"]);
    assert_eq!(a["tool_choice"], json!({"type": "auto"}));
    for key in ["temperature", "top_p", "top_k"] {
        assert!(a.get(key).is_none() && b.get(key).is_none(), "{key}");
    }
    // The tool result is the first block of the user message that follows the
    // assistant content immediately.
    let messages = b["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[1]["role"], "assistant");
    assert_eq!(messages[2]["role"], "user");
    assert_eq!(messages[2]["content"][0]["type"], "tool_result");
}

#[test]
fn tool_turn_round_trip_without_thinking_is_a_valid_turn() {
    let transport = Counting::with(&[FIRST_REPLY_NO_THINKING, FINAL_REPLY]);
    let provider = driver(&transport);
    let turn = Turn::new();
    let (calls, held) = first_turn(&turn, &transport, &provider);
    let second = turn.resumed(&held, vec![events_result(&calls[0])]);
    provider.complete(&second).expect("second turn");
    assert_eq!(transport.body(1), SECOND_BODY_NO_THINKING);
}

#[test]
fn tool_turn_round_trip_a_failed_operation_is_an_error_result() {
    let transport = Counting::with(&[FIRST_REPLY, FINAL_REPLY]);
    let provider = driver(&transport);
    let turn = Turn::new();
    let (calls, held) = first_turn(&turn, &transport, &provider);
    let failed = ToolResult {
        tool_use_id: calls[0].id.clone(),
        content: "calendar unavailable".into(),
        is_error: true,
    };
    provider
        .complete(&turn.resumed(&held, vec![failed]))
        .expect("an error result still completes the turn");
    assert_eq!(transport.body(1), SECOND_BODY_ERROR);
}

#[test]
fn tool_turn_round_trip_keeps_the_model_thinking_unless_off_is_asked() {
    // No effort: the single-turn `disabled` switch is not sent, so the shape is the
    // omitted one. An explicit request for no thinking still sends the switch.
    for (effort, expected) in [
        (None, None),
        (Some(Effort::Off), Some(json!({"type": "disabled"}))),
    ] {
        let transport = Counting::with(&[FIRST_REPLY]);
        let mut turn = Turn::new();
        turn.effort = effort;
        driver(&transport)
            .complete(&turn.first())
            .expect("first turn");
        let body: Value = serde_json::from_str(&transport.body(0)).unwrap();
        assert_eq!(body.get("thinking"), expected.as_ref(), "{effort:?}");
    }
    // The single-turn default for the same model is unchanged.
    let transport = Counting::with(&[FINAL_REPLY]);
    driver(&transport)
        .complete(&Turn::new().base())
        .expect("single turn");
    let body: Value = serde_json::from_str(&transport.body(0)).unwrap();
    assert_eq!(body["thinking"], json!({"type": "disabled"}));
}

/// A reply with two tool calls, for the result-matching cases.
fn two_calls_reply() -> String {
    let mut reply: Value = serde_json::from_str(FIRST_REPLY).unwrap();
    reply["content"].as_array_mut().unwrap().push(json!({
        "type": "tool_use", "id": "toolu_synthetic_02", "name": "list_events",
        "input": {"start": "2026-12-20T00:00:00Z", "end": "2026-12-21T00:00:00Z"}
    }));
    reply.to_string()
}

#[test]
fn tool_turn_round_trip_results_must_answer_exactly_the_calls_in_order() {
    let two = two_calls_reply();
    let transport = Counting::with(&[&two, FINAL_REPLY]);
    let provider = driver(&transport);
    let turn = Turn::new();
    let (calls, held) = first_turn(&turn, &transport, &provider);
    assert_eq!(calls.len(), 2);
    let (a, b) = (events_result(&calls[0]), events_result(&calls[1]));
    let stranger = ToolResult {
        tool_use_id: "toolu_unknown".into(),
        ..a.clone()
    };
    let cases: [(&str, Vec<ToolResult>); 6] = [
        ("missing", vec![a.clone()]),
        ("duplicated", vec![a.clone(), a.clone()]),
        ("unmatched", vec![a.clone(), stranger]),
        ("reordered", vec![b.clone(), a.clone()]),
        ("extra", vec![a.clone(), b.clone(), b.clone()]),
        ("none", vec![]),
    ];
    for (label, results) in cases {
        let req = turn.resumed(&held, results);
        let message = refusal_of(provider.check_intent(&req));
        assert_eq!(
            message, "request refused: continuation result_mismatch",
            "{label}"
        );
        assert!(
            matches!(
                outcome(&req),
                ContinuationOutcome::Refused(ContinuationRefusal::ResultMismatch)
            ),
            "{label}"
        );
        assert!(provider.complete(&req).is_err(), "{label}");
    }
    assert_eq!(transport.posts(), 1, "no refused turn reached the wire");
    // The control: the same artifact with the exact results is sent.
    provider
        .complete(&turn.resumed(&held, vec![a, b]))
        .expect("matched results");
    assert_eq!(transport.posts(), 2);
}

#[test]
fn tool_turn_round_trip_refuses_replies_it_cannot_keep_whole() {
    let mut cases: Vec<(&str, String, ContinuationRefusal)> = Vec::new();
    let mutate = |edit: &dyn Fn(&mut Value)| {
        let mut reply: Value = serde_json::from_str(FIRST_REPLY).unwrap();
        edit(&mut reply);
        reply.to_string()
    };
    cases.push((
        "unknown block",
        mutate(&|r| r["content"][2]["type"] = json!("server_tool_use")),
        ContinuationRefusal::Malformed,
    ));
    cases.push((
        "thinking without a signature",
        mutate(&|r| {
            r["content"][0].as_object_mut().unwrap().remove("signature");
        }),
        ContinuationRefusal::Malformed,
    ));
    cases.push((
        "redacted without data",
        mutate(&|r| {
            r["content"][1].as_object_mut().unwrap().remove("data");
        }),
        ContinuationRefusal::Malformed,
    ));
    cases.push((
        "duplicate tool id",
        mutate(&|r| {
            let call = r["content"][3].clone();
            r["content"].as_array_mut().unwrap().push(call);
        }),
        ContinuationRefusal::Malformed,
    ));
    cases.push((
        "tool use with end_turn",
        mutate(&|r| r["stop_reason"] = json!("end_turn")),
        ContinuationRefusal::Malformed,
    ));
    cases.push((
        "tool_use stop with no call",
        mutate(&|r| {
            r["content"].as_array_mut().unwrap().truncate(3);
        }),
        ContinuationRefusal::Malformed,
    ));
    cases.push((
        "empty content",
        mutate(&|r| r["content"] = json!([])),
        ContinuationRefusal::Malformed,
    ));
    for (label, reply, expected) in cases {
        let transport = Counting::with(&[&reply]);
        let first = Turn::new().first();
        let result = driver(&transport).complete(&first);
        assert!(result.is_err(), "{label}: {result:?}");
        assert!(
            matches!(outcome(&first), ContinuationOutcome::Refused(why) if *why == expected),
            "{label}: {:?}",
            outcome(&first)
        );
    }
    // A reply cut off at the output cap is returned with its usage and is not a
    // completed tool turn.
    let capped = mutate(&|r| r["stop_reason"] = json!("max_tokens"));
    let transport = Counting::with(&[&capped]);
    let first = Turn::new().first();
    let reply = driver(&transport).complete(&first).expect("billable reply");
    assert_eq!(reply.stop_reason, StopReason::MaxTokens);
    assert_eq!(reply.usage.output_tokens, 64);
    assert!(matches!(
        outcome(&first),
        ContinuationOutcome::Refused(ContinuationRefusal::OutputCapped)
    ));
    // A second round of tool use after the results were sent is refused.
    let transport = Counting::with(&[FIRST_REPLY, FIRST_REPLY]);
    let provider = driver(&transport);
    let turn = Turn::new();
    let (calls, held) = first_turn(&turn, &transport, &provider);
    let second = turn.resumed(&held, vec![events_result(&calls[0])]);
    provider.complete(&second).expect("billable reply");
    assert!(matches!(
        outcome(&second),
        ContinuationOutcome::Refused(ContinuationRefusal::ToolLoop)
    ));
}

/// Each way of changing one component of the turn, with its label.
type Change = Box<dyn Fn(&mut Turn)>;

fn changed_turns() -> Vec<(&'static str, Change)> {
    vec![
        ("prompt", Box::new(|t| t.prompt.push_str(" and tomorrow"))),
        (
            "system changed",
            Box::new(|t| t.system = Some("another system".into())),
        ),
        ("system removed", Box::new(|t| t.system = None)),
        (
            "tool schema",
            Box::new(|t| t.tools[0].input_schema = json!({"type": "object"})),
        ),
        (
            "tool description",
            Box::new(|t| t.tools[0].description.push('!')),
        ),
        ("tool added", Box::new(|t| t.tools.push(other_tool()))),
        (
            "tool order",
            Box::new(|t| {
                t.tools.push(other_tool());
                t.tools.reverse();
            }),
        ),
        (
            "model",
            Box::new(|t| t.model = Some("claude-sonnet-5-5".into())),
        ),
        (
            "thinking setting",
            Box::new(|t| t.effort = Some(Effort::Off)),
        ),
        ("principal", Box::new(|t| t.principal = "bob")),
        ("task", Box::new(|t| t.task = "task-2")),
        ("spirit pid", Box::new(|t| t.token = token(1, 8))),
    ]
}

#[test]
fn binding_mismatch_is_recorded_for_every_component_before_any_transport() {
    let transport = Counting::with(&[FIRST_REPLY]);
    let provider = driver(&transport);
    let turn = Turn::new();
    let (calls, held) = first_turn(&turn, &transport, &provider);
    let results = || vec![events_result(&calls[0])];

    // The unchanged turn is accepted by the same check.
    provider
        .check_intent(&turn.resumed(&held, results()))
        .expect("an unchanged context is accepted");

    for (label, change) in changed_turns() {
        let mut changed = turn.clone();
        change(&mut changed);
        let req = changed.resumed(&held, results());
        let message = refusal_of(provider.check_intent(&req));
        assert_eq!(
            message, "request refused: continuation binding_mismatch",
            "{label}"
        );
        assert!(
            matches!(
                outcome(&req),
                ContinuationOutcome::Dropped(ContinuationRefusal::BindingMismatch)
            ),
            "{label}: {:?}",
            outcome(&req)
        );
        // The same refusal from the direct entry point, still before the wire.
        let direct = changed.resumed(&held, results());
        let message = refusal_of(provider.complete(&direct).map(drop));
        assert_eq!(
            message, "request refused: continuation binding_mismatch",
            "{label}"
        );
        for fixed in [MODEL, "claude-sonnet-5-5", KEY, "alice", "bob", "task-1"] {
            assert!(!message.contains(fixed), "{label}: {message}");
        }
    }
    assert_eq!(transport.posts(), 1, "no changed context reached the wire");
}

#[test]
fn binding_mismatch_is_recorded_for_a_changed_endpoint_and_a_reloaded_credential() {
    let transport = Counting::with(&[FIRST_REPLY]);
    let provider = driver(&transport);
    let turn = Turn::new();
    let (calls, held) = first_turn(&turn, &transport, &provider);
    let resumed = || turn.resumed(&held, vec![events_result(&calls[0])]);

    // The same credential bytes, model and endpoint on a new driver instance:
    // the rate-bucket fingerprint collides, the generation does not.
    let reloaded = driver(&transport);
    assert_eq!(
        reloaded.credential_fingerprint(),
        provider.credential_fingerprint()
    );
    let other_endpoint = driver_at(&transport, "https://other.invalid", KEY);
    let rotated = driver_at(
        &transport,
        ENDPOINT,
        "sk-ant-api03-ROTATED-KEY-0123456789abcdef",
    );
    for (label, other) in [
        ("reloaded", &reloaded),
        ("endpoint", &other_endpoint),
        ("rotated", &rotated),
    ] {
        let req = resumed();
        assert_eq!(
            refusal_of(other.check_intent(&req)),
            "request refused: continuation binding_mismatch",
            "{label}"
        );
        assert!(matches!(
            outcome(&req),
            ContinuationOutcome::Dropped(ContinuationRefusal::BindingMismatch)
        ));
        assert!(other.complete(&resumed()).is_err(), "{label}");
    }
    assert_eq!(transport.posts(), 1);
    provider
        .check_intent(&resumed())
        .expect("the issuing driver accepts it");
}

#[test]
fn binding_mismatch_is_recorded_without_an_authenticated_owner_of_this_request() {
    let transport = Counting::with(&[FIRST_REPLY]);
    let provider = driver(&transport);
    let turn = Turn::new();
    let (calls, held) = first_turn(&turn, &transport, &provider);

    // No owner at all, on the first and the resumed request.
    for build in [
        Box::new(|t: &Turn| {
            t.base().with_continuation(ContinuationRequest::first_turn(
                None,
                None,
                vec![list_events()],
            ))
        }) as Box<dyn Fn(&Turn) -> InferenceRequest>,
        Box::new(|t: &Turn| {
            t.base().with_continuation(ContinuationRequest::resumed(
                None,
                None,
                vec![list_events()],
                HeldContinuation::replay_only(maos_domain::ports::continuation::ContinuationEvidence::of(
                    maos_domain::ports::continuation::ContinuationKind::AnthropicAssistantContent,
                    b"x",
                )),
                vec![],
            ))
        }),
    ] {
        let req = build(&turn);
        assert_eq!(
            refusal_of(provider.check_intent(&req)),
            "request refused: continuation owner_missing"
        );
        assert!(matches!(
            outcome(&req),
            ContinuationOutcome::Refused(ContinuationRefusal::OwnerMissing)
        ));
    }
    // An owner derived from another token is not the owner of this request.
    let foreign = authority("alice", "task-1")
        .owner_of(&token(9, 7))
        .expect("owner of another token");
    let req = turn.base().with_continuation(ContinuationRequest::resumed(
        Some(foreign),
        turn.system.clone(),
        turn.tools.clone(),
        held.clone(),
        vec![events_result(&calls[0])],
    ));
    assert_eq!(
        refusal_of(provider.check_intent(&req)),
        "request refused: continuation owner_missing"
    );
    assert_eq!(transport.posts(), 1);
}

#[test]
fn binding_mismatch_is_recorded_for_a_replay_stand_in_and_a_tampered_artifact() {
    let transport = Counting::with(&[FIRST_REPLY]);
    let provider = driver(&transport);
    let turn = Turn::new();
    let (calls, held) = first_turn(&turn, &transport, &provider);

    let stand_in = HeldContinuation::replay_only(held.evidence());
    let req = turn.resumed(&stand_in, vec![events_result(&calls[0])]);
    assert_eq!(
        refusal_of(provider.check_intent(&req)),
        "request refused: continuation replay_only"
    );
    assert!(matches!(
        outcome(&req),
        ContinuationOutcome::Dropped(ContinuationRefusal::ReplayOnly)
    ));
    assert!(provider.complete(&req).is_err());

    // The issuer's binding on other bytes: reordered blocks, or one changed.
    let mut blocks: Vec<Value> = serde_json::from_slice(held.bytes()).unwrap();
    blocks.swap(0, 1);
    let reordered = HeldContinuation::new(
        held.kind(),
        serde_json::to_vec(&blocks).unwrap(),
        *held.binding(),
    );
    blocks.swap(0, 1);
    blocks[0]["signature"] = json!("SYNTHETIC-PLACEHOLDER-SIGNATURE-CHANGED");
    let edited = HeldContinuation::new(
        held.kind(),
        serde_json::to_vec(&blocks).unwrap(),
        *held.binding(),
    );
    for (label, tampered) in [("reordered", reordered), ("edited", edited)] {
        let req = turn.resumed(&tampered, vec![events_result(&calls[0])]);
        assert_eq!(
            refusal_of(provider.check_intent(&req)),
            "request refused: continuation binding_mismatch",
            "{label}"
        );
    }
    assert_eq!(transport.posts(), 1);
}

#[test]
fn binding_mismatch_is_recorded_and_a_recording_cannot_keep_a_continuation() {
    let transport = Counting::with(&[FIRST_REPLY]);
    let provider = driver(&transport);
    let turn = Turn::new();
    let (calls, held) = first_turn(&turn, &transport, &provider);
    for req in [
        turn.first(),
        turn.resumed(&held, vec![events_result(&calls[0])]),
    ] {
        assert_eq!(
            refusal_of(provider.check_recording(&req)),
            "request refused: continuation recording_unsupported"
        );
        assert_eq!(
            refusal_of(provider.complete_recorded(&req).map(drop)),
            "request refused: continuation recording_unsupported"
        );
        assert!(matches!(
            outcome(&req),
            ContinuationOutcome::Refused(ContinuationRefusal::RecordingUnsupported)
        ));
    }
    assert_eq!(transport.posts(), 1);
}

#[test]
fn binding_mismatch_is_recorded_by_every_driver_that_cannot_carry_a_continuation() {
    let transport = Counting::with(&[]);
    let turn = Turn::new();
    let drivers: Vec<(&str, Box<dyn Provider>)> = vec![
        (
            "openai",
            Box::new(
                OpenAiProvider::with_api_key(
                    transport.clone(),
                    ENDPOINT.into(),
                    "gpt-4o-mini".into(),
                    "sk-test-0123456789".into(),
                )
                .unwrap(),
            ),
        ),
        (
            "gemini",
            Box::new(
                GeminiProvider::with_api_key(
                    transport.clone(),
                    ENDPOINT.into(),
                    "gemini-3.5-flash-lite".into(),
                    "AIza-test-0123456789".into(),
                )
                .unwrap(),
            ),
        ),
        (
            "ollama",
            Box::new(
                OllamaProvider::new(transport.clone(), ENDPOINT.into(), "llama3.1:8b".into())
                    .unwrap(),
            ),
        ),
    ];
    for (label, provider) in drivers {
        let req = turn.first();
        for (entry, result) in [
            ("complete", provider.complete(&req).map(drop)),
            (
                "complete_recorded",
                provider.complete_recorded(&req).map(drop),
            ),
            ("check_intent", provider.check_intent(&req)),
            ("check_recording", provider.check_recording(&req)),
        ] {
            assert_eq!(
                refusal_of(result),
                "request refused: continuation provider_unsupported",
                "{label} {entry}"
            );
        }
        assert!(matches!(
            outcome(&req),
            ContinuationOutcome::Refused(ContinuationRefusal::ProviderUnsupported)
        ));
    }
    assert_eq!(transport.posts(), 0, "no fresh turn was started");
}

#[test]
fn binding_mismatch_is_recorded_and_a_refusal_never_echoes_the_artifact() {
    let mut reply: Value = serde_json::from_str(FIRST_REPLY).unwrap();
    reply["content"][0]["signature"] = json!(MARKER);
    reply["content"][1]["data"] = json!(MARKER);
    reply["content"][0]["thinking"] = json!(MARKER);
    let transport = Counting::with(&[&reply.to_string()]);
    let provider = driver(&transport);
    let turn = Turn::new();
    let (calls, held) = first_turn(&turn, &transport, &provider);
    let mut changed = turn.clone();
    changed.prompt.push('!');
    let req = changed.resumed(&held, vec![events_result(&calls[0])]);
    let result = provider.complete(&req);
    let mut shown = format!("{:?}{:?}{:?}", result, outcome(&req), req);
    shown.push_str(&format!("{held:?}"));
    assert!(!shown.contains(MARKER), "{shown}");
    assert!(held
        .bytes()
        .windows(MARKER.len())
        .any(|w| w == MARKER.as_bytes()));
}

#[test]
fn tool_turn_round_trip_leaves_every_request_without_a_continuation_byte_identical() {
    assert_eq!(sha256_hex(BEFORE_GOLDENS.as_bytes()), BEFORE_GOLDENS_SHA256);
    let mut checked = 0usize;
    for line in BEFORE_GOLDENS.lines().skip(1) {
        let mut parts = line.splitn(6, '\t');
        let [id, temperature, effort, cap, version, body] =
            [(); 6].map(|()| parts.next().expect("six columns"));
        let t = match temperature {
            "none" => None,
            other => Some(other.parse::<f32>().unwrap()),
        };
        let e = match effort {
            "default" => None,
            "off" => Some(Effort::Off),
            "high" => Some(Effort::High),
            other => panic!("effort {other}"),
        };
        let reply = json!({
            "id": "msg_01", "model": id,
            "content": [{ "type": "text", "text": "faithful" }],
            "stop_reason": "end_turn",
            "usage": { "input_tokens": 11, "output_tokens": 7 }
        })
        .to_string();
        let transport = Counting::with(&[&reply]);
        let provider = AnthropicProvider::with_api_key(
            transport.clone(),
            "https://test.invalid".into(),
            "claude-haiku-4-5".into(),
            "sk-ant-api03-ECHOED-SECRET-VALUE".into(),
        )
        .unwrap();
        let req = InferenceRequest::new(
            1,
            token(0, 1),
            "Answer with one word.".into(),
            InferenceOptions {
                max_tokens: cap.parse().unwrap(),
                temperature: t,
                model_id: Some(id.into()),
            },
            None,
            vec![],
        )
        .with_reasoning(ReasoningIntent {
            effort: e,
            if_unsatisfiable: Unsatisfiable::DegradeAndRecord,
        });
        provider
            .complete(&req)
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        assert_eq!(transport.version(0), version, "{id}");
        assert_eq!(transport.body(0), body, "{id} {temperature} {effort} {cap}");
        checked += 1;
    }
    assert_eq!(checked, 324);
}
