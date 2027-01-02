//! Story 39.7 — one stored task on both wires: every frozen word, as the A2A view serialises it and as the MCP face
//! answers `tasks/get`, through the code each listener runs.
#![cfg(feature = "online-adapters")]

use std::sync::{Arc, Mutex};

use maos_bin::a2a_view::{task_view, NEEDS_OPERATOR_EXTENSION};
use maos_bin::directed_task::{Outside, TaskRecord, TaskState};
use maos_bin::mcp_listener::shown;
use maos_mcp_server::{
    AuthFailure, Authenticator, Backend, Caller, Face, FaceConfig, Ignored, Limits, Refusal, Task,
};
use maos_reach::{outside_word, A2aState, Block, Halt, Stored};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

struct Anyone;

#[async_trait::async_trait]
impl Authenticator for Anyone {
    async fn authenticate(&self, _: Option<&str>) -> Result<Caller, AuthFailure> {
        Ok(Caller {
            name: "acme".to_owned(),
            scopes: vec!["maos.task.read".to_owned()],
        })
    }
}

/// Answers the one task it holds.
struct Holds(Mutex<Option<Task>>);

#[async_trait::async_trait]
impl Backend for Holds {
    fn may_run(&self, _: &str) -> bool {
        false
    }

    async fn run_task(&self, _: &str, _: &str, _: &str, _: &str) -> Result<Task, Refusal> {
        Err(Refusal::NotGranted)
    }

    async fn task(&self, _: &str, _: &str) -> Result<Option<Task>, Refusal> {
        Ok(self.0.lock().unwrap().clone())
    }

    async fn ignore(&self, _: &str, _: &str, _: Ignored) -> Result<bool, Refusal> {
        Ok(false)
    }
}

/// The body of `tasks/get`, off the wire.
async fn mcp(face: &Arc<Face>) -> Value {
    let body = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tasks/get",
        "params": { "taskId": "task-1", "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {
                "extensions": { "io.modelcontextprotocol/tasks": {} }
            },
        } },
    })
    .to_string();
    let (mut client, server) = tokio::io::duplex(64 * 1024);
    let served = tokio::spawn(Arc::clone(face).serve(server));
    let request = format!(
        "POST /mcp HTTP/1.1\r\nHost: h\r\nConnection: close\r\nAuthorization: Bearer t\r\n\
         Content-Type: application/json\r\nAccept: application/json, text/event-stream\r\n\
         MCP-Protocol-Version: 2026-07-28\r\nMcp-Method: tasks/get\r\nMcp-Name: task-1\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    );
    client.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    client.read_to_string(&mut answer).await.unwrap();
    served.await.unwrap();
    let (_, body) = answer.split_once("\r\n\r\n").unwrap();
    let body: Value = serde_json::from_str(body).unwrap_or_else(|_| panic!("{answer}"));
    body["result"].clone()
}

fn outside(input: &Value) -> Outside {
    let word = outside_word(
        Stored {
            state: input["state"].as_str().unwrap(),
            reason: input["reason"].as_str(),
            terminal_logged: input["terminal_logged"].as_bool().unwrap(),
            dispatches_possible: u32::try_from(input["dispatches_possible"].as_u64().unwrap())
                .unwrap(),
        },
        input["settled"].as_str(),
        match input["halt"].as_str().unwrap() {
            "none" => Halt::None,
            "pending" => Halt::Pending,
            "terminated" => Halt::Terminated,
            "resumed" => Halt::Resumed,
            "overridden" => Halt::Overridden,
            "undecided_absent" => Halt::UndecidedAbsent,
            other => panic!("unknown halt {other}"),
        },
        match input["spirit_block"].as_str().unwrap() {
            "none" => None,
            "halt" => Some(Block::Halt),
            "approval" => Some(Block::Approval),
            other => panic!("unknown block {other}"),
        },
    );
    Outside {
        held_since_ns: (word.a2a == A2aState::InputRequired).then_some(3_000_000_000),
        word,
    }
}

#[tokio::test]
async fn every_frozen_word_reads_alike_on_both_wires() {
    let cases: Value = serde_json::from_str(include_str!(
        "../../maos-eval/fixtures/reach-words-v1/cases.json"
    ))
    .unwrap();
    let backend = Arc::new(Holds(Mutex::new(None)));
    let face = Arc::new(Face::new(
        FaceConfig {
            path: "/mcp".into(),
            allowed_origins: Vec::new(),
            max_body_bytes: 64 * 1024,
            max_text_bytes: 1024,
            limits: Limits {
                in_flight: 4,
                rate_per_sec: 100_000,
                rate_burst: 100_000,
            },
            metadata: None,
        },
        Arc::new(Anyone),
        backend.clone(),
    ));
    let record = TaskRecord {
        task_id: "task-1".to_owned(),
        spirit_id: "mira-internal".to_owned(),
        origin: "mcp".to_owned(),
        actor: "acme".to_owned(),
        // Neither renderer reads it: the word is what it shows.
        state: TaskState::Running,
        result: Some("the answer".to_owned()),
        halt: None,
        reason: None,
        accepted_ns: 1_000_000_000,
        ended_ns: None,
        operation_id: None,
        replay_until_ns: None,
    };
    let cases = cases["cases"].as_array().unwrap();
    assert!(cases.len() >= 400, "the frozen set shrank: {}", cases.len());
    for case in cases {
        let (id, expected) = (&case["id"], &case["expected"]);
        let outside = outside(&case["input"]);
        let a2a = task_view(&record, &outside, true, true).to_value();
        *backend.0.lock().unwrap() = Some(shown(record.clone(), &outside, 1_000));
        let mcp = mcp(&face).await;

        assert_eq!(a2a["status"]["state"], expected["a2a_state"], "{id}: {a2a}");
        assert_eq!(mcp["status"], expected["mcp_status"], "{id}: {mcp}");
        let is_error = mcp["result"].get("isError").unwrap_or(&Value::Null);
        let code = mcp["error"].get("code").unwrap_or(&Value::Null);
        assert_eq!(is_error, &expected["mcp_is_error"], "{id}: {mcp}");
        assert_eq!(code, &expected["mcp_error_code"], "{id}: {mcp}");

        // Beside the state, a reader of either wire is told the same words, codes and answer.
        assert_eq!(
            a2a["status"]["message"]["parts"][0]["text"], mcp["statusMessage"],
            "{id}"
        );
        let described = a2a["metadata"].get(NEEDS_OPERATOR_EXTENSION);
        assert_eq!(
            described,
            mcp["_meta"].get("maos.reach/needs-operator"),
            "{id}"
        );
        let told = |name: &str| {
            described
                .and_then(|described| described.get(name))
                .unwrap_or(&Value::Null)
        };
        assert_eq!(told("reason"), &expected["reason"], "{id}");
        assert_eq!(told("retry"), &expected["retry"], "{id}");
        let ended = if code.is_null() {
            &mcp["result"]["structuredContent"]
        } else {
            &mcp["error"]["data"]
        };
        if !ended.is_null() {
            assert_eq!(
                (&ended["reason"], &ended["retry"]),
                (told("reason"), told("retry")),
                "{id}"
            );
        }
        let answer = (a2a["status"]["state"] == "TASK_STATE_COMPLETED").then_some("the answer");
        assert_eq!(
            a2a["artifacts"][0]["parts"][0]["text"].as_str(),
            answer,
            "{id}"
        );
        if is_error == &json!(false) {
            assert_eq!(mcp["result"]["content"][0]["text"].as_str(), answer, "{id}");
        }
    }
}
