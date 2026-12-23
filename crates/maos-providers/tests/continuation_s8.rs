#![forbid(unsafe_code)]
//! The Anthropic client-tool turn through the real driver and a counting
//! transport: the two request bodies against byte goldens, the artifact sent
//! back unchanged and in order, malformed turns refused before the wire, and
//! every part of the binding independently discarding the artifact.
//!
//! The replies are documented-shape synthetics (`tests/fixtures/continuation/
//! README.md`): they prove how the driver treats such a reply, not that a model
//! emits it, and no live validation is claimed.

#[path = "continuation_s8/vendor_artifacts.rs"]
mod vendor_artifacts;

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
const ENDPOINT: &str = "https://api.anthropic.com";
const MODEL: &str = "claude-haiku-5-5";
const MARKER: &str = "ARTIFACT-MARKER-7f3a";

const FIRST_REPLY: &str = include_str!("fixtures/continuation/first_reply.json");
const FIRST_REPLY_NO_THINKING: &str =
    include_str!("fixtures/continuation/first_reply_no_thinking.json");
const FIRST_REPLY_VISIBLE: &str =
    include_str!("fixtures/continuation/first_reply_visible_thinking.json");
const FIRST_REPLY_NONCANONICAL: &str =
    include_str!("fixtures/continuation/first_reply_noncanonical.json");
const FINAL_REPLY: &str = include_str!("fixtures/continuation/final_reply.json");
const FIRST_BODY: &str = include_str!("fixtures/continuation/first_request_body.json");
const SECOND_BODY: &str = include_str!("fixtures/continuation/second_request_body.json");
const SECOND_BODY_ERROR: &str =
    include_str!("fixtures/continuation/second_request_body_error.json");
const SECOND_BODY_NO_THINKING: &str =
    include_str!("fixtures/continuation/second_request_body_no_thinking.json");
const SECOND_BODY_VISIBLE: &str =
    include_str!("fixtures/continuation/second_request_body_visible_thinking.json");
const SECOND_BODY_NONCANONICAL: &str =
    include_str!("fixtures/continuation/second_request_body_noncanonical.json");

/// SHA-256 of the visible-thinking stress pair exactly as committed; the selected-model pair is
/// derived from it by replacing the visible `thinking` string with an empty one.
const VISIBLE_REPLY_SHA256: &str =
    "fea3af5fe9f76d9d36e7e62739b11885586648eb7986723e3f522c186976e2ce";
const VISIBLE_BODY_SHA256: &str =
    "0d49040af9d1a01002dc9d1bdb25aeb245dddc50205cb531683863083913c697";
const VISIBLE_THINKING: &str =
    "The user wants the 19th, so I should read the calendar for that day.";
/// The `content` array of the non-canonical reply, byte for byte.
const RAW_CONTENT: &str = "[ {\"type\" : \"thinking\", \"thinking\":\"\", \"signature\":\"SYNTHETIC-PLACEHOLDER-SIGNATURE-NOT-A-VENDOR-VALUE\"},\n  {\"text\":\"I will read your \\u0063alendar \\u00e9\\u2603 for that day.\",\"type\":\"text\"}, {\"input\":{\"start\":\"2026-12-19T00:00:00Z\",\"big\":18446744073709551617,\"end\":\"2026-12-20T00:00:00Z\",\"ratio\":1.0e0},\"id\":\"toolu_synthetic_01\",\"type\":\"tool_use\",\"name\":\"list_events\"} ]";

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
    AnthropicProvider::with_api_key(
        maos_domain::outbound::fixture::policed(transport.clone()),
        endpoint.into(),
        MODEL.into(),
        key.into(),
    )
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
    let mut content = json!({"events":[{"start":"2026-12-19T09:30:00Z","end":"2026-12-19T10:00:00Z","title":"Standup"}]});
    content.sort_all_objects();
    ToolResult {
        tool_use_id: call.id.clone(),
        content: content.to_string(),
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
        // The reply was billed: it comes back with its usage, no text, no calls and no
        // handle, and says why it was refused.
        let reply = driver(&transport)
            .complete(&first)
            .unwrap_or_else(|e| panic!("{label}: not billable: {e}"));
        assert_eq!(reply.usage.input_tokens, 120, "{label}");
        assert_eq!(reply.usage.output_tokens, 64, "{label}");
        assert!(reply.text.is_empty(), "{label}");
        assert_eq!(
            reply.stop_reason,
            StopReason::ProviderStop("continuation_refused".into()),
            "{label}"
        );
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
    let other_endpoint = driver_at(&transport, "https://api.anthropic.com/", KEY);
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
        // A presented artifact is dropped, not merely left unused.
        let presented = req
            .continuation()
            .and_then(ContinuationRequest::held)
            .is_some();
        match (presented, outcome(&req)) {
            (false, ContinuationOutcome::Refused(ContinuationRefusal::OwnerMissing))
            | (true, ContinuationOutcome::Dropped(ContinuationRefusal::OwnerMissing)) => {}
            (presented, other) => panic!("presented={presented}: {other:?}"),
        }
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
                    maos_domain::outbound::fixture::policed(transport.clone()),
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
                    maos_domain::outbound::fixture::policed(transport.clone()),
                    ENDPOINT.into(),
                    "gemini-3.5-flash".into(),
                    "AIza-test-0123456789".into(),
                )
                .unwrap(),
            ),
        ),
        (
            "ollama",
            Box::new(
                OllamaProvider::new(
                    maos_domain::outbound::fixture::policed(transport.clone()),
                    ENDPOINT.into(),
                    "llama3.1:8b".into(),
                )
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
            maos_domain::outbound::fixture::policed(transport.clone()),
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

/// Answers each POST with a canned `(status, body, retry-after)`.
struct Scripted {
    replies: Mutex<std::collections::VecDeque<(u16, String, Option<String>)>>,
    posts: AtomicUsize,
}

impl Scripted {
    fn with(replies: Vec<(u16, String, Option<String>)>) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies.into()),
            posts: AtomicUsize::new(0),
        })
    }
}

impl IoSubsystemPort for Scripted {
    fn http_get(&self, _: &str) -> Result<Vec<u8>, IoError> {
        panic!("unexpected GET")
    }
    fn http_post(&self, _: &str, _: &[u8], _: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
        panic!("the driver posts through the exchange")
    }
    fn http_post_exchange(
        &self,
        _: &str,
        _: &[u8],
        _: &[(&str, &str)],
        _: &str,
    ) -> Result<HttpExchange, IoError> {
        self.posts.fetch_add(1, Ordering::SeqCst);
        let (status, body, header) = self.replies.lock().unwrap().pop_front().expect("a reply");
        Ok(HttpExchange {
            status,
            body: body.into_bytes(),
            header,
        })
    }
}

#[test]
fn tool_turn_round_trip_keeps_the_reply_content_bytes_exactly() {
    // The held artifact and the second request carry the `content` array as the
    // vendor sent it: whitespace, member order, escape spelling and an integer
    // beyond u64 are not normalized.
    assert!(FIRST_REPLY_NONCANONICAL.contains(RAW_CONTENT));
    let transport = Counting::with(&[FIRST_REPLY_NONCANONICAL, FINAL_REPLY]);
    let provider = driver(&transport);
    let turn = Turn::new();
    let (calls, held) = first_turn(&turn, &transport, &provider);
    assert_eq!(held.bytes(), RAW_CONTENT.as_bytes());
    assert_eq!(calls.len(), 1, "the parsed view still serves dispatch");
    assert_eq!(calls[0].input["start"], "2026-12-19T00:00:00Z");

    let second = turn.resumed(&held, vec![events_result(&calls[0])]);
    provider.complete(&second).expect("second turn");
    assert_eq!(transport.body(1), SECOND_BODY_NONCANONICAL);
    assert!(transport.body(1).contains(RAW_CONTENT));
    assert!(transport.body(1).contains("18446744073709551617"));
}

#[test]
fn tool_turn_round_trip_the_selected_model_fixture_shows_no_thinking_text() {
    // The selected model returns an empty `thinking` string with its signature;
    // visible thinking is kept as a separate parser stress pair. Both pairs are
    // served exactly, and the selected one is the stress pair with the visible
    // string emptied.
    assert_eq!(
        sha256_hex(FIRST_REPLY_VISIBLE.as_bytes()),
        VISIBLE_REPLY_SHA256
    );
    assert_eq!(
        sha256_hex(SECOND_BODY_VISIBLE.as_bytes()),
        VISIBLE_BODY_SHA256
    );
    let emptied = |text: &str| {
        text.replace(
            &format!("\"thinking\":\"{VISIBLE_THINKING}\""),
            "\"thinking\":\"\"",
        )
    };
    assert_eq!(FIRST_REPLY, emptied(FIRST_REPLY_VISIBLE));
    assert_eq!(SECOND_BODY, emptied(SECOND_BODY_VISIBLE));
    let error_prefix = |body: &str| {
        body.split("\"role\":\"assistant\"")
            .next()
            .unwrap()
            .to_owned()
    };
    assert_eq!(error_prefix(SECOND_BODY_ERROR), error_prefix(SECOND_BODY));
    assert!(FIRST_REPLY.contains("\"thinking\":\"\""));
    assert!(!SECOND_BODY.contains(VISIBLE_THINKING));

    let transport = Counting::with(&[FIRST_REPLY_VISIBLE, FINAL_REPLY]);
    let provider = driver(&transport);
    let turn = Turn::new();
    let (calls, held) = first_turn(&turn, &transport, &provider);
    provider
        .complete(&turn.resumed(&held, vec![events_result(&calls[0])]))
        .expect("visible thinking is carried unchanged");
    assert_eq!(transport.body(1), SECOND_BODY_VISIBLE);
}

#[test]
fn tool_turn_round_trip_refuses_a_reply_over_the_turn_limits_before_any_call() {
    let call = |id: usize| {
        json!({
            "type": "tool_use", "id": format!("toolu_{id}"), "name": "list_events",
            "input": {"start": "a", "end": "b"}
        })
    };
    let reply_of = |content: Vec<Value>| {
        json!({
            "id": "msg_1", "model": MODEL, "content": content, "stop_reason": "tool_use",
            "usage": {"input_tokens": 1, "output_tokens": 1}
        })
        .to_string()
    };
    let text = |n: usize| {
        (0..n)
            .map(|_| json!({"type": "text", "text": "x"}))
            .collect::<Vec<_>>()
    };
    let mut cases: Vec<(&str, String)> = Vec::new();
    cases.push(("too many calls", reply_of((0..=8).map(call).collect())));
    cases.push((
        "too many blocks",
        reply_of(text(64).into_iter().chain([call(1)]).collect()),
    ));
    let mut big = call(1);
    big["input"] = json!({ "start": "s".repeat(17 * 1024) });
    cases.push(("an argument over the limit", reply_of(vec![big])));
    cases.push((
        "a duplicate id past the first call",
        reply_of((0..4).map(call).chain([call(2)]).collect()),
    ));
    for (label, reply) in cases {
        let transport = Counting::with(&[&reply]);
        let first = Turn::new().first();
        let billed = driver(&transport)
            .complete(&first)
            .unwrap_or_else(|e| panic!("{label}: not billable: {e}"));
        assert_eq!(billed.usage.input_tokens, 1, "{label}");
        assert!(billed.text.is_empty(), "{label}");
        assert!(
            matches!(
                outcome(&first),
                ContinuationOutcome::Refused(ContinuationRefusal::Malformed)
            ),
            "{label}: {:?}",
            outcome(&first)
        );
    }
    // At the limits the same reply is a turn.
    let transport = Counting::with(&[&reply_of(
        text(56).into_iter().chain((0..8).map(call)).collect(),
    )]);
    let first = Turn::new().first();
    driver(&transport)
        .complete(&first)
        .expect("a reply at the limits");
    assert_eq!(calls_and_held(&first).0.len(), 8);

    // The results of a turn are bounded as well, ids included, before the wire.
    let transport = Counting::with(&[FIRST_REPLY]);
    let provider = driver(&transport);
    let turn = Turn::new();
    let (calls, held) = first_turn(&turn, &transport, &provider);
    let huge = ToolResult {
        content: "r".repeat(maos_domain::ports::continuation::MAX_TURN_RESULT_BYTES + 1),
        ..events_result(&calls[0])
    };
    let req = turn.resumed(&held, vec![huge]);
    assert_eq!(
        refusal_of(provider.check_intent(&req)),
        "request refused: continuation malformed"
    );
    assert_eq!(transport.posts(), 1);
}

#[test]
fn tool_turn_round_trip_a_rejection_of_a_resumed_request_keeps_no_vendor_text() {
    // The vendor's message quotes the system prompt, a tool argument, a result
    // and a signature; none of it is kept, whatever the status.
    let canaries = [
        "CANARY-SYSTEM-1a",
        "CANARY-INPUT-2b",
        "CANARY-RESULT-3c",
        "CANARY-SIGNATURE-4d",
    ];
    let mut first_reply: Value = serde_json::from_str(FIRST_REPLY).unwrap();
    first_reply["content"][0]["signature"] = json!(canaries[3]);
    first_reply["content"][3]["input"]["start"] = json!(canaries[1]);
    let quoted = json!({"type": "error", "error": {"type": "invalid_request_error",
        "message": format!("messages.1: {} {} {} {}", canaries[0], canaries[1], canaries[2], canaries[3])}})
    .to_string();
    for (status, header, expected_retry) in [
        (400, None, None),
        (429, Some("2".to_owned()), Some(2000)),
        (429, Some("soon".to_owned()), None),
        (529, None, None),
    ] {
        let transport = Scripted::with(vec![
            (200, first_reply.to_string(), None),
            (status, quoted.clone(), header),
        ]);
        let provider = AnthropicProvider::with_api_key(
            maos_domain::outbound::fixture::policed(transport.clone()),
            ENDPOINT.into(),
            MODEL.into(),
            KEY.into(),
        )
        .unwrap();
        let mut turn = Turn::new();
        turn.system = Some(canaries[0].into());
        let first = turn.first();
        provider.complete(&first).expect("first turn");
        let (calls, held) = calls_and_held(&first);
        let result = ToolResult {
            content: canaries[2].into(),
            ..events_result(&calls[0])
        };
        let error = provider
            .complete(&turn.resumed(&held, vec![result]))
            .expect_err("rejected");
        let shown = format!("{error:?} {error}");
        for canary in canaries {
            assert!(!shown.contains(canary), "{status}: {shown}");
        }
        match error {
            maos_providers::ProviderError::ProviderRejected {
                status: seen,
                body,
                retry_after_ms,
            } => {
                assert_eq!(seen, status);
                assert!(body.starts_with("[body withheld"), "{body}");
                assert_eq!(retry_after_ms, expected_retry, "{status}");
            }
            other => panic!("expected a rejection, got {other:?}"),
        }
        assert_eq!(transport.posts.load(Ordering::SeqCst), 2);
    }
    // A request without a continuation keeps its bounded excerpt.
    let transport = Scripted::with(vec![(400, quoted.clone(), None)]);
    let plain = AnthropicProvider::with_api_key(
        maos_domain::outbound::fixture::policed(transport),
        ENDPOINT.into(),
        MODEL.into(),
        KEY.into(),
    )
    .unwrap()
    .complete(&Turn::new().base());
    match plain {
        Err(maos_providers::ProviderError::ProviderRejected { body, .. }) => {
            assert!(body.contains("invalid_request_error"), "{body}");
        }
        other => panic!("expected a rejection, got {other:?}"),
    }
}

#[test]
fn tool_turn_round_trip_a_served_model_other_than_the_requested_publishes_no_handle() {
    use maos_domain::ports::inference::ModelObservation;
    // The returned `model` is vendor text: unless it is exactly the model asked
    // for, the staged outcome (and any handle in it) is never published.
    let model_of = |value: Option<&str>| {
        let mut reply: Value = serde_json::from_str(FIRST_REPLY).unwrap();
        match value {
            Some(model) => reply["model"] = json!(model),
            None => {
                reply.as_object_mut().unwrap().remove("model");
            }
        }
        reply.to_string()
    };
    let cases = [
        (
            "another model",
            model_of(Some("claude-sonnet-5-5")),
            ContinuationRefusal::ReturnedModelMismatch,
        ),
        (
            "an echoed input",
            model_of(Some("echo-CANARY-INPUT-9f")),
            ContinuationRefusal::ReturnedModelMismatch,
        ),
        (
            "an echoed credential",
            model_of(Some(KEY)),
            ContinuationRefusal::ReturnedModelMissing,
        ),
        (
            "no model",
            model_of(None),
            ContinuationRefusal::ReturnedModelMissing,
        ),
        (
            "an unusable model",
            model_of(Some("not a token")),
            ContinuationRefusal::ReturnedModelMissing,
        ),
    ];
    for (label, reply, expected) in cases {
        // Without a capture slot the exchange fails and no handle exists.
        let transport = Counting::with(&[&reply]);
        let first = Turn::new().first();
        assert!(driver(&transport).complete(&first).is_err(), "{label}");
        assert!(
            matches!(outcome(&first), ContinuationOutcome::Refused(why) if *why == expected),
            "{label}: {:?}",
            outcome(&first)
        );
        // With the host's capture slot the reply is returned for accounting: its
        // usage is kept, its text withheld, and the observation names no returned model.
        let transport = Counting::with(&[&reply]);
        let slot = Arc::new(std::sync::OnceLock::<ModelObservation>::new());
        let first = Turn::new()
            .first()
            .with_model_observation(Arc::clone(&slot));
        let response = driver(&transport)
            .complete(&first)
            .expect("accounted reply");
        assert!(response.text.is_empty(), "{label}");
        assert_eq!(response.usage.input_tokens, 120, "{label}");
        let seen = slot.get().expect("observation");
        assert_eq!(seen.requested_model, MODEL);
        assert_eq!(seen.returned_model, None, "{label}");
        assert_eq!(response.provider_attribution.model_id, None, "{label}");
        assert!(
            matches!(outcome(&first), ContinuationOutcome::Refused(why) if *why == expected),
            "{label}"
        );
        let shown = format!("{response:?} {seen:?} {:?}", outcome(&first));
        assert!(
            !shown.contains("CANARY") && !shown.contains(KEY),
            "{label}: {shown}"
        );
    }
    // The control: the requested model publishes the handle.
    let transport = Counting::with(&[FIRST_REPLY]);
    let first = Turn::new().first();
    driver(&transport).complete(&first).expect("matching model");
    assert!(matches!(
        outcome(&first),
        ContinuationOutcome::ToolUse { .. }
    ));

    // A final answer from another model is not a completed turn either.
    let mut other: Value = serde_json::from_str(FINAL_REPLY).unwrap();
    other["model"] = json!("claude-sonnet-5-5");
    let transport = Counting::with(&[FIRST_REPLY, &other.to_string()]);
    let provider = driver(&transport);
    let turn = Turn::new();
    let (calls, held) = first_turn(&turn, &transport, &provider);
    let second = turn.resumed(&held, vec![events_result(&calls[0])]);
    assert!(provider.complete(&second).is_err());
    assert!(matches!(
        outcome(&second),
        ContinuationOutcome::Refused(ContinuationRefusal::ReturnedModelMismatch)
    ));
}

#[test]
fn binding_mismatch_is_recorded_for_an_answered_context_and_a_foreign_pid() {
    let transport = Counting::with(&[FIRST_REPLY, FIRST_REPLY]);
    let provider = driver(&transport);
    let turn = Turn::new();
    // One exchange per context: the request that was answered is never sent again.
    let first = turn.first();
    provider.complete(&first).expect("first turn");
    for entry in ["check_intent", "complete"] {
        let result = match entry {
            "check_intent" => provider.check_intent(&first),
            _ => provider.complete(&first).map(drop),
        };
        assert_eq!(
            refusal_of(result),
            "request refused: continuation already answered",
            "{entry}"
        );
    }
    assert_eq!(transport.posts(), 1);
    assert!(matches!(
        outcome(&first),
        ContinuationOutcome::ToolUse { .. }
    ));

    // The pid a request names is its token's: an owner of this token does not
    // cover a request journaled under another Spirit.
    let (calls, held) = calls_and_held(&first);
    let mut foreign = turn.resumed(&held, vec![events_result(&calls[0])]);
    foreign.spirit_pid = 99;
    assert_eq!(
        refusal_of(provider.check_intent(&foreign)),
        "request refused: continuation owner_missing"
    );
    assert!(matches!(
        outcome(&foreign),
        ContinuationOutcome::Dropped(ContinuationRefusal::OwnerMissing)
    ));
    assert_eq!(transport.posts(), 1);
}

#[test]
fn binding_mismatch_is_recorded_when_a_resumed_binding_component_cannot_resolve() {
    let transport = Counting::with(&[FIRST_REPLY]);
    let provider = driver(&transport);
    let turn = Turn::new();
    let (calls, held) = first_turn(&turn, &transport, &provider);
    let results = || vec![events_result(&calls[0])];
    let changes: Vec<(&str, Box<dyn Fn(&mut Turn)>)> = vec![
        (
            "an unknown model",
            Box::new(|t| t.model = Some("no-such-model-9".into())),
        ),
        (
            "a refused thinking setting",
            Box::new(|t| t.effort = Some(Effort::High)),
        ),
    ];
    for (label, change) in changes {
        let mut changed = turn.clone();
        change(&mut changed);
        for entry in ["check_intent", "complete"] {
            let mut req = changed.resumed(&held, results());
            if label == "a refused thinking setting" {
                req = req.with_reasoning(ReasoningIntent {
                    effort: Some(Effort::High),
                    if_unsatisfiable: Unsatisfiable::Refuse,
                });
            }
            let result = match entry {
                "check_intent" => provider.check_intent(&req),
                _ => provider.complete(&req).map(drop),
            };
            assert!(result.is_err(), "{label} {entry}");
            assert!(
                matches!(
                    outcome(&req),
                    ContinuationOutcome::Dropped(ContinuationRefusal::BindingMismatch)
                ),
                "{label} {entry}: {:?}",
                outcome(&req)
            );
            let shown = format!("{:?}", result);
            assert!(!shown.contains("no-such-model"), "{shown}");
        }
    }
    assert_eq!(transport.posts(), 1);
}
