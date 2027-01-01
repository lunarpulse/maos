//! Story 38.6 — the ACP client against a scripted agent: the session, the permission policy, the refusals, the
//! cancel order and what reaches the journal.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io;
use std::rc::Rc;
use std::time::Duration;

use maos_acp::client::{
    AcpHost, Client, Ended, Event, Policy, Received, Stop, ToolKind, Transport, Turn, CODE_AUTH,
    CODE_CLOSED, CODE_FIELD, CODE_IDENTIFIER, CODE_LINE, CODE_NOT_ACP, CODE_REFUSED, CODE_REPLAYED,
    CODE_SESSION, CODE_VERSION, MAX_LINE,
};
use serde_json::{json, Value};

thread_local! {
    /// The agent refuses `session/close`.
    static KEEPS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What the agent does when the client sends a message: the lines it then produces.
type Script = Box<dyn FnMut(&Value) -> Vec<Vec<u8>>>;

/// Everything both sides saw, in order.
type Seen = Rc<RefCell<Vec<String>>>;

struct Agent {
    script: RefCell<Script>,
    lines: RefCell<VecDeque<Vec<u8>>>,
    sent: Rc<RefCell<Vec<Value>>>,
    seen: Seen,
}

impl Transport for Agent {
    fn send(&self, line: &[u8]) -> io::Result<()> {
        let message: Value = serde_json::from_slice(line)?;
        self.seen.borrow_mut().push(format!(
            "send {}",
            message["method"]
                .as_str()
                .map_or_else(|| message.to_string(), str::to_owned)
        ));
        self.sent.borrow_mut().push(message.clone());
        let lines = (self.script.borrow_mut())(&message);
        self.lines.borrow_mut().extend(lines);
        Ok(())
    }

    fn receive(&self, wait: Duration) -> Received {
        let next = self.lines.borrow_mut().pop_front();
        match next {
            Some(line) if line == b"<closed>" => Received::Closed,
            // The next line comes only as the wait ends.
            Some(line) if line == b"<late>" => {
                std::thread::sleep(wait);
                match self.lines.borrow_mut().pop_front() {
                    Some(line) => Received::Line(line),
                    None => Received::Idle,
                }
            }
            Some(line) => Received::Line(line),
            None => {
                std::thread::sleep(wait.min(Duration::from_millis(5)));
                Received::Idle
            }
        }
    }
}

#[derive(Default)]
struct Host {
    rows: Vec<(&'static str, Value)>,
    seen: Seen,
    asked: Vec<u64>,
    verdict: Option<bool>,
    stop: bool,
    /// How long the store takes to say yes, and whether the Host is stopped meanwhile.
    slow_yes: Option<(Duration, bool)>,
    /// The same for the log, when a yes is written to it.
    slow_log: Option<(Duration, bool)>,
}

impl AcpHost for Host {
    fn record(&mut self, event: Event) -> io::Result<()> {
        let row = event.row();
        if let (Some((takes, stopped)), "allow_once") =
            (self.slow_log, row.1["answer"].as_str().unwrap_or_default())
        {
            std::thread::sleep(takes);
            self.stop |= stopped;
        }
        self.rows.push(row);
        Ok(())
    }

    fn ask(&mut self, _: u64, ticket: u64, _: ToolKind) {
        self.asked.push(ticket);
    }

    fn answered(&mut self, _: u64) -> Option<bool> {
        if let Some((takes, stopped)) = self.slow_yes {
            std::thread::sleep(takes);
            self.stop |= stopped;
            return Some(true);
        }
        self.verdict
    }

    fn invalidate_holds(&mut self) {
        self.seen.borrow_mut().push("invalidate holds".into());
    }

    fn stopping(&mut self) -> bool {
        self.stop
    }
}

fn line(value: Value) -> Vec<u8> {
    value.to_string().into_bytes()
}

fn ok(id: &Value, result: Value) -> Vec<u8> {
    line(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn update(body: Value) -> Vec<u8> {
    line(
        json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s", "update": body } }),
    )
}

fn request(id: u64, method: &str, params: Value) -> Vec<u8> {
    line(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
}

fn ask(id: u64, call: &str, options: &[(&str, &str)]) -> Vec<u8> {
    let options: Vec<Value> = options
        .iter()
        .map(|(option, kind)| json!({ "optionId": option, "name": "MARKER-name", "kind": kind }))
        .collect();
    request(
        id,
        "session/request_permission",
        json!({ "sessionId": "s", "toolCall": { "toolCallId": call }, "options": options }),
    )
}

/// The usual handshake; `prompt` produces the turn, given the prompt's id.
fn agent(
    policy: Policy,
    mut prompt: impl FnMut(&Value, &Value) -> Vec<Vec<u8>> + 'static,
) -> (Client<Agent, Host>, Rc<RefCell<Vec<Value>>>, Seen) {
    let sent: Rc<RefCell<Vec<Value>>> = Rc::default();
    let seen: Seen = Rc::default();
    let mut prompt_id = Value::Null;
    let script: Script = Box::new(move |message| {
        let id = &message["id"];
        match message["method"].as_str() {
            Some("initialize") => vec![ok(
                id,
                json!({ "protocolVersion": 1, "authMethods": [{ "id": "MARKER-auth" }], "extra": true }),
            )],
            Some("session/new") => vec![ok(id, json!({ "sessionId": "s" }))],
            Some("session/close") if KEEPS.get() => {
                vec![line(
                    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": "busy" } }),
                )]
            }
            Some("session/close") => vec![ok(id, json!({}))],
            Some("session/prompt") => {
                prompt_id = id.clone();
                prompt(&prompt_id, message)
            }
            _ => prompt(&prompt_id, message),
        }
    });
    let transport = Agent {
        script: RefCell::new(script),
        lines: RefCell::default(),
        sent: Rc::clone(&sent),
        seen: Rc::clone(&seen),
    };
    let host = Host {
        seen: Rc::clone(&seen),
        ..Host::default()
    };
    (Client::new(transport, host, policy), sent, seen)
}

fn run(client: &mut Client<Agent, Host>, budget: Duration) -> Result<Turn, Ended> {
    client.initialize(true, false)?;
    let session = client.new_session()?;
    let turn = client.prompt(&session, "do it", budget)?;
    client.close(session)?;
    Ok(turn)
}

const SECOND: Duration = Duration::from_secs(10);

#[test]
fn a_session_runs_to_end_turn_and_only_closed_values_reach_the_journal() {
    let (mut client, sent, _) = agent(Policy::Reject, |prompt, message| {
        if message["method"] != "session/prompt" {
            return Vec::new();
        }
        vec![
            update(
                json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "MARKER-thought" } }),
            ),
            update(
                json!({ "sessionUpdate": "tool_call", "toolCallId": "MARKER-call", "title": "MARKER-title", "kind": "edit", "rawInput": { "path": "MARKER-path" } }),
            ),
            update(
                json!({ "sessionUpdate": "tool_call_update", "toolCallId": "MARKER-call", "content": [] }),
            ),
            update(json!({ "sessionUpdate": "MARKER-new-kind" })),
            update(
                json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "MARKER-answer " } }),
            ),
            update(
                json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "COMPLETED" } }),
            ),
            ok(prompt, json!({ "stopReason": "end_turn", "usage": {} })),
        ]
    });
    let turn = run(&mut client, SECOND).expect("the session");
    assert_eq!(turn.stop, Some(Stop::EndTurn));
    assert_eq!(turn.answer, "MARKER-answer COMPLETED");
    assert!(!turn.deadline_passed && !turn.host_stopped);

    let names: Vec<&str> = client.host.rows.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        [
            "acp.initialized",
            "acp.session_started",
            "acp.prompt_sent",
            "acp.tool_observed",
            "acp.update_counts",
            "acp.stop_reason",
        ]
    );
    let rows = serde_json::to_string(&client.host.rows).unwrap();
    assert!(!rows.contains("MARKER"), "{rows}");

    let sent = sent.borrow();
    let initialize = &sent[0]["params"];
    assert_eq!(initialize["protocolVersion"], 1);
    assert_eq!(
        initialize["clientCapabilities"],
        json!({ "fs": { "readTextFile": true, "writeTextFile": false } })
    );
    assert_eq!(
        sent[1]["params"],
        json!({ "cwd": "/tmp", "mcpServers": [] })
    );
    assert!(sent.iter().all(|m| m["method"] != "authenticate"));
}

/// The ids the client chose, for a request offering `options` under `policy`.
fn chosen(
    policy: Policy,
    options: &'static [(&'static str, &'static str)],
) -> (Value, Vec<String>) {
    let (mut client, sent, _) = agent(policy, move |prompt, message| {
        match message["method"].as_str() {
            Some("session/prompt") => vec![ask(7, "max_iterations", options)],
            Some("session/cancel") => vec![ok(prompt, json!({ "stopReason": "cancelled" }))],
            None if message["result"]["outcome"]["outcome"] == "selected" => {
                vec![ok(prompt, json!({ "stopReason": "end_turn" }))]
            }
            _ => Vec::new(),
        }
    });
    run(&mut client, SECOND).expect("the session");
    let sent = sent.borrow();
    let reply = sent
        .iter()
        .find(|m| m["id"] == 7)
        .expect("the permission was answered")["result"]["outcome"]
        .clone();
    let permission = client
        .host
        .rows
        .iter()
        .find(|(name, _)| *name == "acp.permission")
        .expect("journaled");
    assert_eq!(permission.1["kind"], "other");
    let methods = sent
        .iter()
        .filter_map(|m| m["method"].as_str().map(str::to_owned))
        .collect();
    (reply, methods)
}

#[test]
fn an_option_is_chosen_by_its_kind_and_a_remembered_grant_never() {
    // The agent's ids lie: `allow` names the remembered grant and `x` the one-time one.
    const OPTIONS: &[(&str, &str)] = &[
        ("allow", "allow_always"),
        ("x", "allow_once"),
        ("y", "reject_once"),
    ];
    let selected = |id: &str| json!({ "outcome": "selected", "optionId": id });
    assert_eq!(chosen(Policy::default(), OPTIONS).0, selected("y"));
    assert_eq!(chosen(Policy::Reject, OPTIONS).0, selected("y"));
    assert_eq!(chosen(Policy::AllowOnce, OPTIONS).0, selected("x"));
    for policy in [Policy::Reject, Policy::AllowOnce] {
        let (reply, methods) = chosen(policy, &[("allow", "allow_always")]);
        assert_eq!(reply, json!({ "outcome": "cancelled" }), "{policy:?}");
        assert!(methods.contains(&"session/cancel".to_owned()), "{policy:?}");
    }
}

/// How the run ends when the agent answers the prompt with `lines`.
fn ends(lines: Vec<Vec<u8>>) -> (&'static str, Vec<Value>) {
    let mut lines = Some(lines);
    let (mut client, sent, _) = agent(Policy::AllowOnce, move |_, message| {
        if message["method"] == "session/prompt" {
            lines.take().unwrap_or_default()
        } else {
            Vec::new()
        }
    });
    let Err(Ended(code)) = run(&mut client, SECOND) else {
        panic!("the run went on");
    };
    let last = client.host.rows.last().expect("a row");
    assert_eq!(last, &("acp.protocol_error", json!({ "code": code })));
    let sent = sent.borrow().clone();
    (code, sent)
}

#[test]
fn what_is_not_the_protocol_ends_the_run_with_its_code_and_no_effect() {
    let long = vec![b' '; MAX_LINE + 1];
    for (lines, expected) in [
        (vec![b"hello".to_vec()], CODE_NOT_ACP),
        (vec![b"[1]".to_vec()], CODE_NOT_ACP),
        (vec![line(json!({ "id": 1, "result": {} }))], CODE_NOT_ACP),
        (vec![ok(&json!(99), json!({}))], CODE_NOT_ACP),
        (vec![long], CODE_LINE),
        (vec![update(json!({ "content": {} }))], CODE_FIELD),
        (
            vec![update(json!({ "sessionUpdate": "tool_call" }))],
            CODE_FIELD,
        ),
        (
            vec![request(
                3,
                "session/request_permission",
                json!({ "sessionId": "s", "options": [] }),
            )],
            CODE_FIELD,
        ),
        (vec![b"<closed>".to_vec()], CODE_CLOSED),
        (
            vec![update(
                json!({ "sessionUpdate": "tool_call", "toolCallId": "x".repeat(257) }),
            )],
            CODE_IDENTIFIER,
        ),
        (
            vec![line(
                json!({ "jsonrpc": "2.0", "id": "x".repeat(257), "method": "m", "params": {} }),
            )],
            CODE_IDENTIFIER,
        ),
    ] {
        assert_eq!(ends(lines).0, expected);
    }
    // The same request id twice: the first is answered, the second ends the run unanswered.
    let option = [("y", "allow_once")];
    let (code, sent) = ends(vec![ask(5, "c", &option), ask(5, "c", &option)]);
    assert_eq!(code, CODE_REPLAYED);
    assert_eq!(sent.iter().filter(|m| m["id"] == 5).count(), 1);
}

#[test]
fn a_version_other_than_one_and_a_login_demand_end_the_run() {
    for (reply, expected) in [
        (json!({ "result": { "protocolVersion": 2 } }), CODE_VERSION),
        (json!({ "result": {} }), CODE_FIELD),
        (json!({ "result": { "protocolVersion": 1 } }), CODE_AUTH),
    ] {
        let script: Script = Box::new(move |message| {
            let mut answer = reply.clone();
            if message["method"] == "session/new" {
                answer = json!({ "error": { "code": -32000, "message": "MARKER login" } });
            }
            answer["jsonrpc"] = "2.0".into();
            answer["id"] = message["id"].clone();
            vec![line(answer)]
        });
        let sent: Rc<RefCell<Vec<Value>>> = Rc::default();
        let transport = Agent {
            script: RefCell::new(script),
            lines: RefCell::default(),
            sent: Rc::clone(&sent),
            seen: Rc::default(),
        };
        let mut client = Client::new(transport, Host::default(), Policy::Reject);
        let Err(Ended(code)) = run(&mut client, SECOND) else {
            panic!("the run went on");
        };
        assert_eq!(code, expected);
        assert!(sent.borrow().iter().all(|m| m["method"] != "authenticate"));
    }
}

#[test]
fn an_unknown_request_is_answered_method_not_found_and_the_turn_goes_on() {
    let (mut client, sent, _) = agent(Policy::Reject, |prompt, message| {
        match message["method"].as_str() {
            Some("session/prompt") => vec![
                request(11, "terminal/create", json!({})),
                // Advertised reads only: a write was never offered.
                request(12, "fs/write_text_file", json!({})),
            ],
            None if message["id"] == 12 => vec![ok(prompt, json!({ "stopReason": "refusal" }))],
            _ => Vec::new(),
        }
    });
    assert_eq!(
        run(&mut client, SECOND).expect("turn").stop,
        Some(Stop::Refusal)
    );
    for id in [11, 12] {
        let sent = sent.borrow();
        let reply = sent.iter().find(|m| m["id"] == id).expect("answered");
        assert_eq!(reply["error"]["code"], -32601);
    }
}

#[test]
fn a_cancel_invalidates_holds_then_answers_permissions_then_tells_the_agent() {
    // The budget elapses while a permission waits for an approval that never comes.
    let (mut client, _, seen) = agent(Policy::Ask, |prompt, message| {
        match message["method"].as_str() {
            Some("session/prompt") => {
                vec![ask(9, "c", &[("a", "allow_once"), ("r", "reject_once")])]
            }
            Some("session/cancel") => vec![ok(prompt, json!({ "stopReason": "cancelled" }))],
            _ => Vec::new(),
        }
    });
    let turn = run(&mut client, Duration::from_millis(100)).expect("turn");
    assert!(turn.deadline_passed);
    assert_eq!(turn.stop, Some(Stop::Cancelled));
    assert_eq!(client.host.asked.len(), 1);
    let order: Vec<String> = seen
        .borrow()
        .iter()
        .skip_while(|entry| *entry != "invalidate holds")
        .take(3)
        .cloned()
        .collect();
    assert_eq!(
        order,
        [
            "invalidate holds".to_owned(),
            format!(
                "send {}",
                json!({ "jsonrpc": "2.0", "id": 9, "result": { "outcome": { "outcome": "cancelled" } } })
            ),
            "send session/cancel".to_owned(),
        ]
    );
}

#[test]
fn an_approval_answers_the_held_request_and_a_host_stop_cancels() {
    let (mut client, sent, _) = agent(Policy::Ask, |prompt, message| {
        match message["method"].as_str() {
            Some("session/prompt") => {
                vec![ask(9, "c", &[("a", "allow_once"), ("r", "reject_once")])]
            }
            None => vec![ok(prompt, json!({ "stopReason": "end_turn" }))],
            _ => Vec::new(),
        }
    });
    client.host.verdict = Some(true);
    run(&mut client, SECOND).expect("turn");
    assert_eq!(
        sent.borrow()
            .iter()
            .find(|m| m["id"] == 9)
            .expect("answered")["result"]["outcome"]["optionId"],
        "a"
    );

    let (mut client, _, _) = agent(Policy::Reject, |prompt, message| {
        match message["method"].as_str() {
            Some("session/cancel") => vec![ok(prompt, json!({ "stopReason": "end_turn" }))],
            _ => Vec::new(),
        }
    });
    client.host.stop = true;
    let turn = run(&mut client, SECOND).expect("turn");
    assert!(turn.host_stopped && !turn.deadline_passed);
}

/// What another session says has no effect in this one: not its text, not its requests. A message that names no
/// session ends the run.
#[test]
fn a_message_of_another_session_has_no_effect_in_this_one() {
    let stale = |value: &[u8]| {
        line(
            serde_json::from_str::<Value>(
                &String::from_utf8_lossy(value)
                    .replace("\"sessionId\":\"s\"", "\"sessionId\":\"old\""),
            )
            .unwrap(),
        )
    };
    let text = |word: &str| {
        update(
            json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": word } }),
        )
    };
    let (mut client, sent, _) = agent(Policy::AllowOnce, move |prompt, message| {
        if message["method"] != "session/prompt" {
            return Vec::new();
        }
        vec![
            stale(&text("of the last task")),
            stale(&ask(7, "call", &[("yes", "allow_once")])),
            stale(&request(
                8,
                "fs/read_text_file",
                json!({ "sessionId": "s", "path": "/tmp/x" }),
            )),
            text("mine"),
            ok(prompt, json!({ "stopReason": "end_turn" })),
        ]
    });
    let turn = run(&mut client, SECOND).expect("the session");
    assert_eq!(turn.answer, "mine");
    for id in [7, 8] {
        let sent = sent.borrow();
        let reply = sent.iter().find(|m| m["id"] == id).expect("answered");
        assert_eq!(reply["error"]["code"], -32602, "{reply}");
    }
    let counts = &client
        .host
        .rows
        .iter()
        .find(|(n, _)| *n == "acp.update_counts")
        .unwrap()
        .1;
    assert_eq!(counts["other_session"], 3);

    let (mut client, _, _) = agent(Policy::Reject, |_, message| {
        if message["method"] != "session/prompt" {
            return Vec::new();
        }
        vec![line(
            json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "update": {} } }),
        )]
    });
    assert_eq!(run(&mut client, SECOND).unwrap_err(), Ended(CODE_SESSION));
}

/// An id given twice, or a session the agent will not close, would mix two tasks.
#[test]
fn a_reused_session_and_a_refused_close_end_the_run() {
    let (mut client, _, _) = agent(Policy::Reject, |_, _| Vec::new());
    client.initialize(false, false).unwrap();
    let first = client.new_session().unwrap();
    client.close(first).unwrap();
    assert_eq!(client.new_session().unwrap_err(), Ended(CODE_SESSION));

    let (mut client, _, _) = agent(Policy::Reject, |_, _| Vec::new());
    client.initialize(false, false).unwrap();
    let session = client.new_session().unwrap();
    KEEPS.set(true);
    let kept = client.close(session).unwrap_err();
    KEEPS.set(false);
    assert_eq!(kept, Ended(CODE_REFUSED));
}

/// An answer that arrives as the budget runs out is late, and a request that does gets no effect.
#[test]
fn what_arrives_as_the_budget_ends_is_late() {
    let (mut client, _, _) = agent(Policy::Reject, |prompt, message| {
        if message["method"] != "session/prompt" {
            return Vec::new();
        }
        vec![
            b"<late>".to_vec(),
            ok(prompt, json!({ "stopReason": "end_turn" })),
        ]
    });
    let turn = run(&mut client, Duration::from_millis(30)).expect("the turn");
    assert!(turn.deadline_passed);

    let (mut client, sent, _) = agent(Policy::AllowOnce, |prompt, message| {
        match message["method"].as_str() {
            Some("session/prompt") => {
                vec![b"<late>".to_vec(), ask(7, "call", &[("yes", "allow_once")])]
            }
            Some("session/cancel") => vec![ok(prompt, json!({ "stopReason": "cancelled" }))],
            _ => Vec::new(),
        }
    });
    run(&mut client, Duration::from_millis(30)).expect("the turn");
    let sent = sent.borrow();
    let reply = sent.iter().find(|m| m["id"] == 7).expect("answered");
    assert_eq!(reply["result"]["outcome"]["outcome"], "cancelled");
}

/// A yes that the approval store gives only after the budget is spent or the Host stopped the run allows nothing.
#[test]
fn a_yes_that_comes_back_late_allows_nothing() {
    let late = (Duration::from_millis(50), Duration::from_millis(100), false);
    let stop = (SECOND, Duration::from_millis(1), true);
    // Held up by the store that says yes, or by the log that the yes is written to first.
    for (policy, in_log, (budget, takes, stopped)) in [
        (Policy::Ask, false, late),
        (Policy::Ask, false, stop),
        (Policy::AllowOnce, true, late),
        (Policy::AllowOnce, true, stop),
    ] {
        let (mut client, sent, _) =
            agent(policy, |prompt, message| match message["method"].as_str() {
                Some("session/prompt") => vec![ask(7, "call", &[("yes", "allow_once")])],
                Some("session/cancel") => vec![ok(prompt, json!({ "stopReason": "cancelled" }))],
                _ => Vec::new(),
            });
        if in_log {
            client.host.slow_log = Some((takes, stopped));
        } else {
            client.host.slow_yes = Some((takes, stopped));
        }
        let turn = run(&mut client, budget).expect("the turn");
        assert!(turn.deadline_passed || turn.host_stopped);
        let sent = sent.borrow();
        let reply = sent.iter().find(|m| m["id"] == 7).expect("answered");
        assert_eq!(
            reply["result"]["outcome"]["outcome"], "cancelled",
            "{reply}"
        );
        let rows = &client.host.rows;
        let last = rows.iter().rfind(|(row, _)| *row == "acp.permission");
        assert_eq!(
            last.expect("a row").1["answer"],
            "cancelled",
            "what was sent"
        );
    }
}
