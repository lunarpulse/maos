//! Story 22-4 / AC2 — the `ask` route and `GET /v1/tasks/{id}` over a real TCP socket against a
//! real `OperatorHttpServer` (the `pins_surface_21_3.rs` pattern). The port is scripted; the real
//! registry behind it is driven in `maos-bin`.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::AtomicU8;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use maos_control::{
    DaemonStatusRow, OperatorCommand, OperatorCommandPort, OperatorHttpConfig, OperatorHttpServer,
    OperatorOutcome, OperatorSubmission, OrchestratorStatusRow, RevocationRow, SandboxReportSource,
    SpiritStatusRow, TaskHaltRow, TaskStatusRow, COMMAND_STARTED, METHOD_NOT_ALLOWED_BODY,
};
use maos_domain::sandbox::SandboxInspectReport;

const TOKEN: &str = "ask-door-token";
const TASK_ID: &str = "01J9ZZZZZZZZZZZZZZZZZZZZZZ";

struct NoSandbox;

impl SandboxReportSource for NoSandbox {
    fn sandbox_report(&self, _spirit_id: &str) -> Option<SandboxInspectReport> {
        None
    }
}

/// A task id the fake port cannot read (a fenced store).
const UNREADABLE_TASK: &str = "01J9UNREADABLEUNREADABLEUR";

/// Records every submitted command and answers each with `outcome`.
struct AskPort {
    submitted: Mutex<Vec<OperatorCommand>>,
    outcome: OperatorOutcome,
    task: Option<TaskStatusRow>,
    /// The principal key every task read arrived with.
    task_readers: Mutex<Vec<String>>,
}

impl OperatorCommandPort for AskPort {
    fn authenticate(
        &self,
        bearer: maos_domain::ports::BearerAdmission,
        _assertion: Option<&maos_control::Assertion>,
    ) -> Result<maos_domain::ports::OperatorPrincipal, maos_control::AuthnFailure> {
        Ok(maos_domain::ports::OperatorPrincipal::single_bearer(bearer))
    }

    fn admit(
        &self,
        principal: &maos_domain::ports::OperatorPrincipal,
        command: &OperatorCommand,
    ) -> maos_control::CommandAdmission {
        fixture_admit(principal, command)
    }

    fn submit(
        &self,
        _admitted: maos_control::AdmittedCommand,
        command: OperatorCommand,
        _deadline: Duration,
    ) -> OperatorSubmission {
        self.submitted.lock().unwrap().push(command);
        let (sender, completion) = std::sync::mpsc::channel();
        sender.send(self.outcome.clone()).unwrap();
        OperatorSubmission {
            operation_id: "op-ask".into(),
            state: Arc::new(AtomicU8::new(COMMAND_STARTED)),
            completion,
        }
    }

    fn spirit_status(&self, _spirit_id: &str) -> Option<SpiritStatusRow> {
        None
    }

    fn daemon_status(&self) -> DaemonStatusRow {
        DaemonStatusRow {
            pid: 1,
            boot_nonce: "1".into(),
            version: "0.0.0".into(),
            spirit_ids: Vec::new(),
            lifecycle_states: Vec::new(),
            audit_degraded: false,
            audit_drop_count: 0,
            audit_store_writable: true,
        }
    }

    fn orchestrator_status(&self, _spirit_id: &str) -> Option<OrchestratorStatusRow> {
        None
    }

    fn applied_revocations(&self) -> Vec<RevocationRow> {
        Vec::new()
    }

    fn skills_status(&self, _entry: Option<&str>, _roots: &[String]) -> OperatorOutcome {
        OperatorOutcome::NotFound {
            code: "not_found".into(),
            detail: "no skills here".into(),
        }
    }

    fn task_status(
        &self,
        principal: &maos_domain::ports::OperatorPrincipal,
        task_id: &str,
    ) -> Result<Option<TaskStatusRow>, String> {
        self.task_readers.lock().unwrap().push(principal.key());
        if task_id == UNREADABLE_TASK {
            return Err("task_store_fenced".to_owned());
        }
        Ok(self.task.clone().filter(|row| row.task_id == task_id))
    }
}

fn accepted() -> OperatorOutcome {
    OperatorOutcome::Completed(serde_json::json!({
        "task_id": TASK_ID,
        "spirit_id": "probe",
        "state": "queued",
        "replayed": false,
    }))
}

fn serve(
    outcome: OperatorOutcome,
    task: Option<TaskStatusRow>,
) -> (OperatorHttpServer, Arc<AskPort>) {
    let port = Arc::new(AskPort {
        submitted: Mutex::new(Vec::new()),
        outcome,
        task,
        task_readers: Mutex::new(Vec::new()),
    });
    let server = OperatorHttpServer::bind_with_commands(
        OperatorHttpConfig::loopback(TOKEN.into()),
        Arc::new(NoSandbox),
        None,
        None,
        None,
        Some(Arc::clone(&port) as Arc<dyn OperatorCommandPort>),
    )
    .expect("bind");
    (server, port)
}

fn exchange(server: &OperatorHttpServer, raw: &str) -> String {
    let mut stream = TcpStream::connect(server.local_addr()).expect("connect");
    stream.write_all(raw.as_bytes()).expect("write");
    stream.flush().expect("flush");
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .expect("read timeout");
    let mut response = String::new();
    let _ = stream.read_to_string(&mut response);
    response
}

fn request(
    server: &OperatorHttpServer,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: &str,
) -> String {
    let auth = token
        .map(|token| format!("Authorization: Bearer {token}\r\n"))
        .unwrap_or_default();
    exchange(
        server,
        &format!(
            "{method} {path} HTTP/1.1\r\n{auth}Content-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    )
}

fn status_of(response: &str) -> u16 {
    response
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("no status line in {response:?}"))
}

fn body_of(response: &str) -> &str {
    response
        .split_once("\r\n\r\n")
        .map(|(_, body)| body)
        .unwrap_or_else(|| panic!("no body in {response:?}"))
}

fn json_of(response: &str) -> serde_json::Value {
    let body = body_of(response);
    serde_json::from_str(body).unwrap_or_else(|error| panic!("not JSON ({error}): {body:?}"))
}

fn row(state: &str) -> TaskStatusRow {
    TaskStatusRow {
        task_id: TASK_ID.into(),
        spirit_id: "probe".into(),
        origin: "door".into(),
        state: state.into(),
        result: None,
        halt: None,
        reason: None,
        accepted_ns: 7,
        ended_ns: None,
        operation_id: None,
        replay_until_ns: None,
    }
}

#[test]
fn ask_parses_into_one_ask_command_keyed_on_the_spirit() {
    let (server, port) = serve(accepted(), None);
    let response = request(
        &server,
        "POST",
        "/v1/spirits/probe/ask",
        Some(TOKEN),
        r#"{"text":"summarise the queue","idempotency_key":"retry-1.a_b"}"#,
    );
    assert_eq!(status_of(&response), 200, "{response}");
    assert_eq!(json_of(&response)["task_id"], TASK_ID);
    assert_eq!(json_of(&response)["state"], "queued");
    let submitted = port.submitted.lock().unwrap();
    assert_eq!(submitted.len(), 1);
    assert_eq!(
        submitted[0],
        OperatorCommand::Ask {
            spirit_id: "probe".into(),
            text: "summarise the queue".into(),
            idempotency_key: Some("retry-1.a_b".into()),
            assertion: None,
        }
    );
    // The per-Spirit serialization key, and an explicit (never inherited) route budget.
    assert_eq!(submitted[0].spirit_key(), Some("probe"));
    assert_eq!(submitted[0].route_budget(), Duration::from_secs(10));
}

#[test]
fn ask_without_a_key_carries_none_and_a_blank_text_reaches_the_handler_typed() {
    let (server, port) = serve(
        OperatorOutcome::Invalid {
            code: "invalid_task".into(),
            detail: "task text must not be empty".into(),
        },
        None,
    );
    let response = request(
        &server,
        "POST",
        "/v1/spirits/probe/ask",
        Some(TOKEN),
        r#"{"text":"   "}"#,
    );
    // The handler, not the body parser, refuses blank text: a typed `invalid_task`.
    assert_eq!(status_of(&response), 400, "{response}");
    assert_eq!(json_of(&response)["error"], "invalid_task");
    assert_eq!(
        port.submitted.lock().unwrap().as_slice(),
        [OperatorCommand::Ask {
            spirit_id: "probe".into(),
            text: "   ".into(),
            idempotency_key: None,
            assertion: None,
        }]
    );
}

#[test]
fn a_malformed_ask_body_never_reaches_the_port() {
    let (server, port) = serve(accepted(), None);
    for body in [
        r#"{}"#,
        r#"{"text":7}"#,
        r#"{"text":"x","idempotency_key":"has space"}"#,
        r#"{"text":"x","idempotency_key":""}"#,
        r#"{"text":"x","idempotency_key":3}"#,
    ] {
        let response = request(&server, "POST", "/v1/spirits/probe/ask", Some(TOKEN), body);
        assert_eq!(status_of(&response), 400, "{body}: {response}");
    }
    let too_long = format!(r#"{{"text":"x","idempotency_key":"{}"}}"#, "k".repeat(129));
    let response = request(
        &server,
        "POST",
        "/v1/spirits/probe/ask",
        Some(TOKEN),
        &too_long,
    );
    assert_eq!(status_of(&response), 400, "{response}");
    assert!(port.submitted.lock().unwrap().is_empty());
}

/// Story 23-2 (D-23-2-01 A): the optional `assertion` rides in the body, reaches the port as a
/// redacting wrapper, and never appears in a `Debug` rendering of the command.
#[test]
fn ask_carries_an_assertion_that_debug_never_prints() {
    const CANARY: &str = "canary-header.canary-claims.canary-signature";
    let (server, port) = serve(accepted(), None);
    let body = format!(r#"{{"text":"x","assertion":"{CANARY}"}}"#);
    // Story 24.1: the body's assertion must be the very one the request authenticated with.
    let response = exchange(
        &server,
        &format!(
            "POST /v1/spirits/probe/ask HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\n\
             X-Maos-Operator-Assertion: {CANARY}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    );
    assert_eq!(status_of(&response), 200, "{response}");
    let submitted = port.submitted.lock().unwrap();
    assert_eq!(submitted.len(), 1);
    let OperatorCommand::Ask { assertion, .. } = &submitted[0] else {
        panic!("not an ask");
    };
    assert_eq!(
        assertion.as_ref().map(maos_control::Assertion::expose),
        Some(CANARY)
    );
    let rendered = format!("{:?} {:#?}", submitted[0], submitted[0]);
    assert!(rendered.contains("<redacted>"), "{rendered}");
    assert!(!rendered.contains("canary"), "{rendered}");
}

/// An assertion outside the compact-JWT alphabet, empty, oversize or not a string is a 400 that
/// never reaches the port and never echoes the value.
#[test]
fn a_malformed_assertion_is_refused_without_echo() {
    let (server, port) = serve(accepted(), None);
    let oversize = "a".repeat(maos_control::Assertion::MAX_BYTES + 1);
    for value in [
        r#""has space""#.to_owned(),
        r#""line\nbreak""#.to_owned(),
        r#""caf\u00e9.x.y""#.to_owned(),
        r#""bad/slash""#.to_owned(),
        r#""""#.to_owned(),
        r#""   ""#.to_owned(),
        "7".to_owned(),
        "true".to_owned(),
        "[]".to_owned(),
        r#"{"a":"b"}"#.to_owned(),
        format!("\"{oversize}\""),
    ] {
        let body = format!(r#"{{"text":"x","assertion":{value}}}"#);
        let response = request(&server, "POST", "/v1/spirits/probe/ask", Some(TOKEN), &body);
        // Story 23-2 F14: the same typed refusal a failed verification is, never `bad_request`.
        assert_eq!(status_of(&response), 400, "{response}");
        assert_eq!(
            json_of(&response)["error"],
            "sso_assertion_invalid",
            "{response}"
        );
        assert!(
            !response.contains("has space")
                && !response.contains("bad/slash")
                && !response.contains("aaaaaaaa"),
            "{response}"
        );
    }
    assert!(port.submitted.lock().unwrap().is_empty());
    // An absent or `null` assertion is no assertion: the ask is accepted.
    for body in [r#"{"text":"x"}"#, r#"{"text":"x","assertion":null}"#] {
        let response = request(&server, "POST", "/v1/spirits/probe/ask", Some(TOKEN), body);
        assert_eq!(status_of(&response), 200, "{body}: {response}");
    }
}

#[test]
fn a_refusal_is_the_typed_status_and_ask_over_get_is_405() {
    let (server, _port) = serve(
        OperatorOutcome::Conflict {
            code: "task_queue_full".into(),
            detail: "full".into(),
        },
        None,
    );
    let response = request(
        &server,
        "POST",
        "/v1/spirits/probe/ask",
        Some(TOKEN),
        r#"{"text":"x"}"#,
    );
    assert_eq!(status_of(&response), 409, "{response}");
    assert_eq!(json_of(&response)["error"], "task_queue_full");
    let response = request(&server, "GET", "/v1/spirits/probe/ask", Some(TOKEN), "");
    assert_eq!(status_of(&response), 405, "{response}");
}

#[test]
fn task_show_is_get_only_with_the_fixed_405_body_and_writes_no_row() {
    let (server, port) = serve(accepted(), Some(row("running")));
    for method in ["POST", "PUT", "DELETE", "PATCH"] {
        let response = request(
            &server,
            method,
            &format!("/v1/tasks/{TASK_ID}"),
            Some(TOKEN),
            "{}",
        );
        assert_eq!(status_of(&response), 405, "{method}: {response}");
        assert_eq!(body_of(&response).as_bytes(), METHOD_NOT_ALLOWED_BODY);
    }
    let response = request(
        &server,
        "GET",
        &format!("/v1/tasks/{TASK_ID}"),
        Some(TOKEN),
        "",
    );
    assert_eq!(status_of(&response), 200, "{response}");
    // A read goes through `task_status`, never through `submit`: no command, so no completion row.
    assert!(port.submitted.lock().unwrap().is_empty());
}

#[test]
fn task_show_renders_every_field_and_omits_the_absent_ones() {
    let mut finished = row("halted");
    finished.halt = Some(TaskHaltRow {
        halt_id: "halt-1".into(),
        state: "PendingResolution".into(),
    });
    finished.reason = Some("deadline_exceeded".into());
    finished.result = Some("the answer".into());
    finished.ended_ns = Some(99);
    let (server, _port) = serve(accepted(), Some(finished));
    let body = json_of(&request(
        &server,
        "GET",
        &format!("/v1/tasks/{TASK_ID}"),
        Some(TOKEN),
        "",
    ));
    assert_eq!(
        body,
        serde_json::json!({
            "task_id": TASK_ID,
            "spirit_id": "probe",
            "origin": "door",
            "state": "halted",
            "result": "the answer",
            "halt": {"halt_id": "halt-1", "state": "PendingResolution"},
            "reason": "deadline_exceeded",
            "accepted_ns": 7,
            "ended_ns": 99,
        })
    );

    let (server, _port) = serve(accepted(), Some(row("queued")));
    let body = json_of(&request(
        &server,
        "GET",
        &format!("/v1/tasks/{TASK_ID}"),
        Some(TOKEN),
        "",
    ));
    // Sorted: the key order of a `serde_json::Map` is alphabetical only without the
    // `preserve_order` feature, which `cedar-policy-core` turns on for a workspace build.
    let mut keys: Vec<&str> = body
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        ["accepted_ns", "origin", "spirit_id", "state", "task_id"],
        "result/halt/reason/ended_ns are omitted, not null"
    );
}

#[test]
fn an_unknown_task_is_404_task_not_found_and_a_bad_id_is_400() {
    let (server, _port) = serve(accepted(), None);
    let response = request(
        &server,
        "GET",
        "/v1/tasks/01J9ZZZZZZZZZZZZZZZZZZZZZY",
        Some(TOKEN),
        "",
    );
    assert_eq!(status_of(&response), 404, "{response}");
    assert_eq!(json_of(&response)["error"], "task_not_found");
    let response = request(&server, "GET", "/v1/tasks/has%20space", Some(TOKEN), "");
    assert_eq!(status_of(&response), 400, "{response}");
}

#[test]
fn no_or_wrong_bearer_is_401_before_the_route_and_nothing_is_submitted() {
    let (server, port) = serve(accepted(), Some(row("queued")));
    for token in [None, Some("wrong")] {
        for (method, path, body) in [
            ("POST", "/v1/spirits/probe/ask", r#"{"text":"x"}"#),
            ("GET", "/v1/spirits/probe/ask", ""),
            ("GET", &format!("/v1/tasks/{TASK_ID}") as &str, ""),
            ("POST", &format!("/v1/tasks/{TASK_ID}") as &str, "{}"),
        ] {
            let response = request(&server, method, path, token, body);
            assert_eq!(status_of(&response), 401, "{method} {path}: {response}");
            assert_eq!(body_of(&response), r#"{"error":"unauthorized"}"#);
        }
    }
    assert!(port.submitted.lock().unwrap().is_empty());
}

#[test]
fn a_door_without_a_command_port_answers_404_for_both_routes() {
    let server = OperatorHttpServer::bind_with_commands(
        OperatorHttpConfig::loopback(TOKEN.into()),
        Arc::new(NoSandbox),
        None,
        None,
        None,
        None,
    )
    .expect("bind");
    let response = request(
        &server,
        "POST",
        "/v1/spirits/probe/ask",
        Some(TOKEN),
        r#"{"text":"x"}"#,
    );
    assert_eq!(status_of(&response), 404, "{response}");
    let response = request(
        &server,
        "GET",
        &format!("/v1/tasks/{TASK_ID}"),
        Some(TOKEN),
        "",
    );
    assert_eq!(status_of(&response), 404, "{response}");
}

/// Story 24.1 — the SSO-off, permit-all admission these route fixtures run under: they exercise
/// routing and framing, not authorization (that is `operator_door_24_1.rs`). The correlation is
/// the fixed fixture operation id.
fn fixture_admit(
    principal: &maos_domain::ports::OperatorPrincipal,
    command: &OperatorCommand,
) -> maos_control::CommandAdmission {
    match command.operator_request() {
        Ok((action, target)) => {
            let permit = maos_control::Admission::Permit {
                action,
                target,
                correlation: "op-fixture".to_owned(),
            };
            match maos_control::AdmittedCommand::new(principal.clone(), permit) {
                Some(admitted) => maos_control::CommandAdmission::Admitted(admitted),
                None => maos_control::CommandAdmission::Refused(
                    maos_control::AdmissionRefusal::Unavailable,
                ),
            }
        }
        Err(_) => {
            maos_control::CommandAdmission::Refused(maos_control::AdmissionRefusal::Malformed)
        }
    }
}

/// The task read is made AS the authenticated principal: the port is handed it, so ownership is
/// decidable there (a read of another operator's task is the port's 404, never a bare lookup).
#[test]
fn a_task_read_carries_the_authenticated_principal_to_the_port() {
    let (server, port) = serve(accepted(), Some(row("completed")));
    let response = request(
        &server,
        "GET",
        &format!("/v1/tasks/{TASK_ID}"),
        Some(TOKEN),
        "",
    );
    assert_eq!(status_of(&response), 200, "{response}");
    let expected = maos_domain::ports::OperatorPrincipal::single_bearer(
        maos_domain::ports::BearerAdmission::after_constant_time_match(),
    )
    .key();
    assert_eq!(*port.task_readers.lock().unwrap(), vec![expected]);
}

/// A header-only ask carries the header's assertion; the body copy only has to agree.
#[test]
fn a_header_only_ask_carries_the_authenticated_header_assertion() {
    const HEADER: &str = "header-head.header-claims.header-signature";
    let (server, port) = serve(accepted(), None);
    let body = r#"{"text":"x"}"#;
    let response = exchange(
        &server,
        &format!(
            "POST /v1/spirits/probe/ask HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\n\
             X-Maos-Operator-Assertion: {HEADER}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    );
    assert_eq!(status_of(&response), 200, "{response}");
    let submitted = port.submitted.lock().unwrap();
    let OperatorCommand::Ask { assertion, .. } = &submitted[0] else {
        panic!("not an ask");
    };
    assert_eq!(
        assertion.as_ref().map(maos_control::Assertion::expose),
        Some(HEADER),
        "the verified header, not nothing, is what the command carries"
    );
}

/// A rejected request field is never echoed: the unknown upgrade policy is a fixed message.
#[test]
fn an_unknown_upgrade_policy_is_refused_without_echoing_the_value() {
    let (server, port) = serve(accepted(), None);
    let canary = "sk-credential-canary-8d41";
    let body = format!(r#"{{"target_manifest":"m.toml","policy":"{canary}"}}"#);
    let response = request(
        &server,
        "POST",
        "/v1/spirits/probe/upgrade",
        Some(TOKEN),
        &body,
    );
    assert_eq!(status_of(&response), 400, "{response}");
    assert!(!response.contains(canary), "{response}");
    assert!(port.submitted.lock().unwrap().is_empty());
    // The escaped spelling decodes to the same canary and is not echoed either.
    let escaped = body.replace("sk-cred", "sk\\u002dcred");
    let response = request(
        &server,
        "POST",
        "/v1/spirits/probe/upgrade",
        Some(TOKEN),
        &escaped,
    );
    assert_eq!(status_of(&response), 400, "{response}");
    assert!(!response.contains("credential-canary"), "{response}");
}

/// Framing ambiguity and malformed field names are refused in the HEAD, for a GET as for a POST.
#[test]
fn an_ambiguous_head_is_refused_before_route_dispatch_for_every_method() {
    let (server, port) = serve(accepted(), Some(row("completed")));
    let path = format!("/v1/tasks/{TASK_ID}");
    let cases: &[(&str, &str)] = &[
        (
            "duplicate length",
            "Content-Length: 0\r\nContent-Length: 0\r\n",
        ),
        (
            "conflicting length",
            "Content-Length: 0\r\ncontent-length: 5\r\n",
        ),
        (
            "length beside chunked",
            "Content-Length: 0\r\nTransfer-Encoding: chunked\r\n",
        ),
        ("non-numeric length", "Content-Length: 0x10\r\n"),
        ("signed length", "Content-Length: +5\r\n"),
        ("folded continuation", "X-Folded: a\r\n  b: c\r\n"),
        ("space before colon", "X-Name : value\r\n"),
        ("whitespace-prefixed field", "\tX-Tab: value\r\n"),
    ];
    for (label, extra) in cases {
        let response = exchange(
            &server,
            &format!(
                "GET {path} HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\n{extra}\
                 Connection: close\r\n\r\n"
            ),
        );
        assert_eq!(status_of(&response), 400, "{label}: {response}");
    }
    // A credential field with leading whitespace is not a credential.
    let response = exchange(
        &server,
        &format!(
            "GET {path} HTTP/1.1\r\n Authorization: Bearer {TOKEN}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_ne!(status_of(&response), 200, "{response}");
    assert!(port.task_readers.lock().unwrap().is_empty());
    // The well-formed twin still works.
    let response = exchange(
        &server,
        &format!(
            "GET {path} HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\nConnection: close\r\n\r\n"
        ),
    );
    assert_eq!(status_of(&response), 200, "{response}");
}

#[test]
fn a_store_that_cannot_be_read_is_503_with_its_code_never_404() {
    let (server, _port) = serve(accepted(), None);
    let response = request(
        &server,
        "GET",
        &format!("/v1/tasks/{UNREADABLE_TASK}"),
        Some(TOKEN),
        "",
    );
    assert_eq!(status_of(&response), 503, "{response}");
    assert_eq!(json_of(&response)["error"], "task_store_fenced");
}
