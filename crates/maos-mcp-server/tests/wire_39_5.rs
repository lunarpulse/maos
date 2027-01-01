//! Story 39.5 — the frozen MCP wire cases of `reach-v1` this story serves, against the face with a fake
//! authenticator and a backend that records what it was asked. The `tasks/*` answers are Story 39.7's; their header
//! rules are the transport's and run here.

use std::path::Path;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use maos_mcp_server::{
    AuthFailure, Authenticator, Backend, Caller, Face, FaceConfig, Ignored, Limits, Refusal, Task,
};
use maos_reach::McpStatus;
use serde_json::Value;

struct Fake(Option<Caller>);

#[async_trait]
impl Authenticator for Fake {
    async fn authenticate(&self, bearer: Option<&str>) -> Result<Caller, AuthFailure> {
        match (&self.0, bearer) {
            (Some(caller), Some(token)) if token == format!("fixture-token-{}", caller.name) => {
                Ok(caller.clone())
            }
            (_, None) => Err(AuthFailure::Missing),
            _ => Err(AuthFailure::Rejected),
        }
    }
}

/// The grants are the backend's to check, as on the Host.
#[derive(Default)]
struct Recording {
    granted: Vec<String>,
    created: Mutex<Vec<String>>,
}

#[async_trait]
impl Backend for Recording {
    fn may_run(&self, _caller: &str) -> bool {
        !self.granted.is_empty()
    }

    async fn run_task(
        &self,
        _caller: &str,
        alias: &str,
        _text: &str,
        key: &str,
    ) -> Result<Task, Refusal> {
        if !self.granted.iter().any(|granted| granted == alias) {
            return Err(Refusal::NotGranted);
        }
        self.created.lock().unwrap().push(key.to_owned());
        Ok(Task {
            task_id: "task-1".into(),
            status: McpStatus::Working,
            status_message: "working",
            created_at: "2026-12-29T00:00:00.000Z".into(),
            last_updated_at: "2026-12-29T00:00:00.000Z".into(),
            ttl_ms: 2_592_000_000,
            answer: None,
            reason: None,
            retry: None,
            held_since: None,
            meta: Default::default(),
        })
    }

    async fn task(&self, _caller: &str, _task_id: &str) -> Result<Option<Task>, Refusal> {
        Ok(None)
    }

    async fn ignore(&self, _caller: &str, _id: &str, _what: Ignored) -> Result<bool, Refusal> {
        Ok(false)
    }
}

fn fixtures() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../maos-eval/fixtures/reach-v1")
}

fn json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn member<'a>(value: &'a Value, dotted: &str) -> Option<&'a Value> {
    dotted.split('.').try_fold(value, |at, name| at.get(name))
}

/// Every member of `wanted` is in `got` with its value; arrays have the same length.
fn subset(wanted: &Value, got: &Value) -> bool {
    match (wanted, got) {
        (Value::Object(wanted), Value::Object(got)) => wanted
            .iter()
            .all(|(name, value)| got.get(name).is_some_and(|g| subset(value, g))),
        (Value::Array(wanted), Value::Array(got)) => {
            wanted.len() == got.len() && wanted.iter().zip(got).all(|(w, g)| subset(w, g))
        }
        _ => wanted == got,
    }
}

async fn run(case: &Value) -> (u16, hyper::HeaderMap, Value, usize) {
    let (answer, _) = counted(case).await;
    answer
}

/// The answer, and how many requests were refused for the door's credential header. A string body is sent as it is.
async fn counted(case: &Value) -> ((u16, hyper::HeaderMap, Value, usize), u64) {
    let server = &case["server"];
    let caller = case["caller"].as_object().map(|caller| Caller {
        name: caller["name"].as_str().unwrap().to_owned(),
        scopes: serde_json::from_value(caller["scopes"].clone()).unwrap(),
    });
    let backend = Arc::new(Recording {
        granted: serde_json::from_value(case["caller"]["grants"].clone()).unwrap_or_default(),
        created: Mutex::default(),
    });
    let face = Face::new(
        FaceConfig {
            path: "/mcp".into(),
            allowed_origins: serde_json::from_value(server["origin_allow"].clone()).unwrap(),
            max_body_bytes: 256 * 1024,
            max_text_bytes: 32 * 1024,
            limits: Limits::default(),
            metadata: None,
        },
        Arc::new(Fake(caller)),
        backend.clone(),
    );
    let wire = &case["request"];
    let mut request = Request::builder()
        .method(wire["method"].as_str().unwrap())
        .uri(wire["path"].as_str().unwrap());
    for (name, value) in wire["headers"].as_object().unwrap() {
        request = request.header(name, value.as_str().unwrap());
    }
    let body = if wire["body"].is_null() {
        Vec::new()
    } else if let Some(raw) = wire["body"].as_str() {
        raw.as_bytes().to_vec()
    } else {
        serde_json::to_vec(&wire["body"]).unwrap()
    };
    let response = face
        .handle(request.body(Full::new(Bytes::from(body))).unwrap())
        .await;
    let status = response.status().as_u16();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let created = backend.created.lock().unwrap().len();
    (
        (status, headers, body, created),
        face.door_credential_refusals(),
    )
}

#[tokio::test]
async fn every_frozen_wire_case_of_this_story_answers_as_recorded() {
    let mut names: Vec<String> = std::fs::read_dir(fixtures().join("wire/mcp"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| !name.starts_with("tasks_"))
        .collect();
    names.sort();
    assert!(names.len() >= 14, "the frozen set shrank: {names:?}");
    let mut wrong = Vec::new();
    for name in &names {
        let case = json(&fixtures().join("wire/mcp").join(name));
        let expected = json(&fixtures().join("expected/wire/mcp").join(name));
        let (status, headers, body, created) = run(&case).await;
        let mut differs = Vec::new();
        if u64::from(status) != expected["status"].as_u64().unwrap() {
            differs.push(format!("status {status}"));
        }
        for (header, wanted) in expected["headers"].as_object().unwrap() {
            let got = headers.get(header.as_str()).and_then(|v| v.to_str().ok());
            let fine = match wanted.as_str().unwrap() {
                "present" => got.is_some(),
                "absent" => got.is_none(),
                value => got == Some(value),
            };
            if !fine {
                differs.push(format!("header {header}: {got:?}"));
            }
        }
        if !expected["body_subset"].is_null() && !subset(&expected["body_subset"], &body) {
            differs.push(format!("body {body}"));
        }
        for absent in expected["body_absent"].as_array().unwrap() {
            if member(&body, absent.as_str().unwrap()).is_some() {
                differs.push(format!("{absent} is present"));
            }
        }
        if created as u64 != expected["tasks_created"].as_u64().unwrap() {
            differs.push(format!("tasks created {created}"));
        }
        if !differs.is_empty() {
            wrong.push(format!("{name}: {differs:?}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} differ: {wrong:#?}",
        wrong.len(),
        names.len()
    );
}

/// A caller that may run nothing is offered no tool, whether the operator granted nothing or its token lacks the scope.
#[tokio::test]
async fn a_caller_with_nothing_to_run_is_offered_no_tool() {
    let granted = json(&fixtures().join("wire/mcp/tools_list_granted_caller.json"));
    let mut no_grant = granted.clone();
    no_grant["caller"]["grants"] = serde_json::json!([]);
    let mut read_token = granted.clone();
    read_token["caller"]["scopes"] = serde_json::json!(["maos.task.read"]);
    for (case, offered) in [(granted, 1), (no_grant, 0), (read_token, 0)] {
        let (status, _, body, _) = run(&case).await;
        assert_eq!(status, 200);
        let tools = body["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), offered, "{}: {body}", case["caller"]);
    }
}

/// Of two members of one name a caller may mean the first and this face would run the last: the request is refused.
#[tokio::test]
async fn a_member_named_twice_is_refused() {
    let case = json(&fixtures().join("wire/mcp/run_task_with_tasks_extension.json"));
    let body = case["request"]["body"].to_string();
    let (_, _, _, created) = run(&case).await;
    assert_eq!(created, 1);
    for name in ["text", "maos.reach/idempotency-key", "method", "id"] {
        let member = format!("\"{name}\":");
        assert!(body.contains(&member), "{name} in {body}");
        let mut twice = case.clone();
        twice["request"]["body"] = body
            .replacen(&member, &format!("{member}\"other\",{member}"), 1)
            .into();
        let (status, _, answer, created) = run(&twice).await;
        assert_eq!((status, created), (400, 0), "{name}: {answer}");
        assert_eq!(answer["error"]["code"], -32700, "{name}: {answer}");
    }
}

/// The door's credential header is counted and refused on every path and method, and before the origin is looked at.
#[tokio::test]
async fn the_door_credential_header_is_counted_wherever_it_is_sent() {
    let mut case = json(&fixtures().join("wire/mcp/tools_list_granted_caller.json"));
    assert_eq!(counted(&case).await.1, 0);
    case["request"]["headers"][maos_mcp_server::DOOR_ASSERTION_HEADER] = "unread".into();
    for (method, path, origin) in [
        ("POST", "/mcp", None),
        ("POST", "/elsewhere", None),
        ("GET", "/mcp", None),
        ("POST", "/mcp", Some("https://evil.example")),
    ] {
        case["request"]["method"] = method.into();
        case["request"]["path"] = path.into();
        if let Some(origin) = origin {
            case["request"]["headers"]["Origin"] = origin.into();
        }
        let ((status, _, body, _), refusals) = counted(&case).await;
        assert_eq!((status, refusals), (403, 1), "{method} {path} {origin:?}");
        assert_eq!(body["code"], "door_credential_on_reach_face");
    }
}

/// A notification names the protocol version as every POST does; a header that contradicts its body is refused, and
/// a header the pinned revision does not require of it may be absent.
#[tokio::test]
async fn a_notification_whose_headers_contradict_it_is_refused() {
    let notification = || {
        let mut case = json(&fixtures().join("wire/mcp/tools_list_granted_caller.json"));
        let body = case["request"]["body"].as_object_mut().unwrap();
        body.remove("id");
        body.insert("method".into(), "notifications/example".into());
        case["request"]["headers"]["Mcp-Method"] = "notifications/example".into();
        case
    };
    let (status, _, body, _) = run(&notification()).await;
    assert_eq!((status, body), (202, Value::Null));

    let mut bare = notification();
    let headers = bare["request"]["headers"].as_object_mut().unwrap();
    headers.remove("Mcp-Method");
    bare["request"]["body"]["params"] = serde_json::json!({});
    assert_eq!(run(&bare).await.0, 202, "no method header, no _meta");

    for (header, value, code) in [
        ("Mcp-Method", Some("tools/list"), -32020),
        ("MCP-Protocol-Version", Some("2025-06-18"), -32020),
        ("MCP-Protocol-Version", None, -32020),
    ] {
        let mut case = notification();
        let headers = case["request"]["headers"].as_object_mut().unwrap();
        match value {
            Some(value) => headers.insert(header.to_owned(), value.into()),
            None => headers.remove(header),
        };
        let (status, _, body, _) = run(&case).await;
        assert_eq!(status, 400, "{header} {value:?}");
        assert_eq!(body["error"]["code"], code, "{header} {value:?}");
    }
    for stated in [Value::Null, 20_260_728.into()] {
        let mut case = notification();
        case["request"]["body"]["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"] =
            stated.clone();
        let (status, _, body, _) = run(&case).await;
        assert_eq!(
            (status, &body["error"]["code"]),
            (400, &(-32020).into()),
            "{stated}"
        );
    }
    let mut old = bare;
    old["request"]["headers"]["MCP-Protocol-Version"] = "2025-06-18".into();
    let (status, _, body, _) = run(&old).await;
    assert_eq!((status, &body["error"]["code"]), (400, &(-32022).into()));
}

/// The key is read from `_meta` only: the same words as a tool argument make no task.
#[tokio::test]
async fn a_key_given_as_a_tool_argument_is_no_key() {
    let mut case = json(&fixtures().join("wire/mcp/run_task_without_key.json"));
    case["request"]["body"]["params"]["arguments"]["maos.reach/idempotency-key"] =
        Value::String("fixture-key-0001".into());
    let (status, _, body, created) = run(&case).await;
    assert_eq!((status, created), (200, 0), "{body}");
    assert_eq!(
        body["result"]["structuredContent"]["reason"],
        "idempotency_key_required"
    );
}

/// An admitted `Origin` passes; only the listed one does.
#[tokio::test]
async fn only_a_listed_origin_is_admitted() {
    let mut case = json(&fixtures().join("wire/mcp/bad_origin.json"));
    case["server"]["origin_allow"] = serde_json::json!(["https://app.example"]);
    case["request"]["headers"]["Origin"] = Value::String("https://app.example".into());
    assert_eq!(run(&case).await.0, 200);
    case["request"]["headers"]["Origin"] = Value::String("https://app.example.evil".into());
    assert_eq!(run(&case).await.0, 403);
}

/// The list is one tool, and no verb that resolves, overrides or accepts a halt, revokes, or changes a budget.
#[test]
fn the_tool_list_holds_one_name_and_no_operator_verb() {
    let structure = json(&fixtures().join("structure/tool_list_has_no_halt_or_budget_verb.json"));
    let names = maos_mcp_server::tool_names();
    assert_eq!(names, ["maos.run_task"]);
    for forbidden in structure["names"].as_array().unwrap() {
        assert!(!names
            .iter()
            .any(|name| name.contains(forbidden.as_str().unwrap())));
    }
}

/// Requests closer together than the clock's step still refill the bucket: a hot loop is slowed, not locked out.
#[tokio::test]
async fn a_hot_loop_keeps_its_configured_rate() {
    let face = Face::new(
        FaceConfig {
            path: "/mcp".into(),
            allowed_origins: Vec::new(),
            max_body_bytes: 1024,
            max_text_bytes: 1024,
            limits: Limits {
                in_flight: 4,
                rate_per_sec: 1000,
                rate_burst: 1,
            },
            metadata: None,
        },
        Arc::new(Fake(Some(Caller {
            name: "acme".into(),
            scopes: Vec::new(),
        }))),
        Arc::new(Recording::default()),
    );
    let started = std::time::Instant::now();
    let mut admitted = 0;
    while started.elapsed() < std::time::Duration::from_millis(100) {
        let request = Request::builder()
            .method("POST")
            .uri("/mcp")
            .header("Authorization", "Bearer fixture-token-acme")
            .body(Full::new(Bytes::new()))
            .unwrap();
        // 415 is a request past the limit (it names no content type); 429 is one refused by it.
        if face.handle(request).await.status() != 429 {
            admitted += 1;
        }
    }
    assert!(admitted > 10, "a hot loop got {admitted} requests through");
}
