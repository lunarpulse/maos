//! Story 23-5 / AC3 (D-23-5-25 A) — `POST /v1/a2a/send` and `GET /v1/a2a/send/{peer}/{task_id}`
//! over a real TCP socket against a real `OperatorHttpServer` (the `ask_route_22_4.rs` pattern).
//! The port is scripted; the real client behind it is driven in `maos-bin`.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::AtomicU8;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use maos_control::{
    DaemonStatusRow, OperatorCommand, OperatorCommandPort, OperatorHttpConfig, OperatorHttpServer,
    OperatorOutcome, OperatorSubmission, OrchestratorStatusRow, RevocationRow, SandboxReportSource,
    SpiritStatusRow, COMMAND_STARTED, METHOD_NOT_ALLOWED_BODY,
};
use maos_domain::sandbox::SandboxInspectReport;

const TOKEN: &str = "a2a-send-door-token";

struct NoSandbox;

impl SandboxReportSource for NoSandbox {
    fn sandbox_report(&self, _spirit_id: &str) -> Option<SandboxInspectReport> {
        None
    }
}

/// Records every submitted command and answers each with `outcome`.
struct SendPort {
    submitted: Mutex<Vec<OperatorCommand>>,
    outcome: OperatorOutcome,
    polls: Mutex<Vec<(String, String)>>,
}

impl OperatorCommandPort for SendPort {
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
            operation_id: "op-a2a-send".into(),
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

    fn a2a_poll(
        &self,
        _principal: &maos_domain::ports::OperatorPrincipal,
        peer: &str,
        task_id: &str,
    ) -> Option<OperatorOutcome> {
        self.polls
            .lock()
            .unwrap()
            .push((peer.into(), task_id.into()));
        Some(self.outcome.clone())
    }
}

fn serve(outcome: OperatorOutcome) -> (OperatorHttpServer, Arc<SendPort>) {
    let port = Arc::new(SendPort {
        submitted: Mutex::new(Vec::new()),
        outcome,
        polls: Mutex::new(Vec::new()),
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

fn sent() -> OperatorOutcome {
    OperatorOutcome::Completed(serde_json::json!({
        "peer": "partner",
        "task_id": "t-1",
        "state": "TASK_STATE_SUBMITTED",
        "kid": "abc",
    }))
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

#[test]
fn send_parses_into_one_a2a_send_command_with_a_long_budget_and_no_spirit_key() {
    let (server, port) = serve(sent());
    let response = request(
        &server,
        "POST",
        "/v1/a2a/send",
        Some(TOKEN),
        r#"{"peer":"partner","text":"hello"}"#,
    );
    assert_eq!(status_of(&response), 200, "{response}");
    assert_eq!(json_of(&response)["task_id"], "t-1");
    let submitted = port.submitted.lock().unwrap();
    assert_eq!(
        submitted.as_slice(),
        &[OperatorCommand::A2aSend {
            peer: "partner".into(),
            text: "hello".into(),
        }]
    );
    assert_eq!(submitted[0].spirit_key(), None);
    assert_eq!(submitted[0].route_budget(), Duration::from_secs(30));
}

#[test]
fn send_refuses_a_url_a_key_unknown_fields_bad_types_and_bad_ids_before_the_port() {
    let (server, port) = serve(sent());
    for body in [
        r#"{"peer":"partner","text":"x","url":"http://169.254.169.254/"}"#,
        r#"{"peer":"partner","text":"x","jku":"http://x/"}"#,
        r#"{"peer":"partner"}"#,
        r#"{"text":"x"}"#,
        r#"{"peer":"partner","text":7}"#,
        r#"{"peer":"https://evil.example/","text":"x"}"#,
        r#"{"peer":"","text":"x"}"#,
        r#"[]"#,
    ] {
        let response = request(&server, "POST", "/v1/a2a/send", Some(TOKEN), body);
        assert_eq!(status_of(&response), 400, "{body}: {response}");
    }
    assert!(port.submitted.lock().unwrap().is_empty());
}

#[test]
fn send_needs_the_door_bearer_and_post() {
    let (server, port) = serve(sent());
    let body = r#"{"peer":"partner","text":"x"}"#;
    assert_eq!(
        status_of(&request(&server, "POST", "/v1/a2a/send", None, body)),
        401
    );
    assert_eq!(
        status_of(&request(
            &server,
            "POST",
            "/v1/a2a/send",
            Some("wrong"),
            body
        )),
        401
    );
    let response = request(&server, "GET", "/v1/a2a/send", Some(TOKEN), "");
    assert_eq!(status_of(&response), 405, "{response}");
    assert_eq!(body_of(&response).as_bytes(), METHOD_NOT_ALLOWED_BODY);
    assert!(port.submitted.lock().unwrap().is_empty());
}

#[test]
fn typed_outcomes_map_to_their_statuses() {
    for (outcome, status, code) in [
        (
            OperatorOutcome::Conflict {
                code: "a2a_card_signature_invalid".into(),
                detail: "d".into(),
            },
            409,
            "a2a_card_signature_invalid",
        ),
        (
            OperatorOutcome::NotFound {
                code: "a2a_peer_not_configured".into(),
                detail: "d".into(),
            },
            404,
            "a2a_peer_not_configured",
        ),
        (
            OperatorOutcome::Failed {
                code: "a2a_peer_unreachable".into(),
                detail: "d".into(),
            },
            500,
            "a2a_peer_unreachable",
        ),
        (
            OperatorOutcome::Invalid {
                code: "a2a_text_invalid".into(),
                detail: "d".into(),
            },
            400,
            "a2a_text_invalid",
        ),
    ] {
        let (server, _port) = serve(outcome);
        let response = request(
            &server,
            "POST",
            "/v1/a2a/send",
            Some(TOKEN),
            r#"{"peer":"p","text":"x"}"#,
        );
        assert_eq!(status_of(&response), status, "{response}");
        assert_eq!(json_of(&response)["error"], code);
    }
}

/// The poll answers through the same typed mapping as the send, including a refused card (409),
/// an invalid task id (400) and a peer failure (500): never a bare 200 or an empty 404.
#[test]
fn poll_outcomes_map_to_their_statuses() {
    for (outcome, status, code) in [
        (
            OperatorOutcome::Conflict {
                code: "a2a_card_key_unknown".into(),
                detail: "d".into(),
            },
            409,
            "a2a_card_key_unknown",
        ),
        (
            OperatorOutcome::Invalid {
                code: "a2a_task_id_invalid".into(),
                detail: "d".into(),
            },
            400,
            "a2a_task_id_invalid",
        ),
        (
            OperatorOutcome::Failed {
                code: "a2a_peer_status".into(),
                detail: "d".into(),
            },
            500,
            "a2a_peer_status",
        ),
        (
            OperatorOutcome::NotFound {
                code: "a2a_peer_not_configured".into(),
                detail: "d".into(),
            },
            404,
            "a2a_peer_not_configured",
        ),
    ] {
        let (server, port) = serve(outcome);
        let response = request(&server, "GET", "/v1/a2a/send/partner/t-1", Some(TOKEN), "");
        assert_eq!(status_of(&response), status, "{response}");
        assert_eq!(json_of(&response)["error"], code);
        assert_eq!(port.polls.lock().unwrap().len(), 1);
    }
}

#[test]
fn poll_reaches_the_port_with_validated_segments_and_is_get_only() {
    let (server, port) = serve(OperatorOutcome::Completed(
        serde_json::json!({ "state": "TASK_STATE_WORKING" }),
    ));
    let response = request(&server, "GET", "/v1/a2a/send/partner/t-1", Some(TOKEN), "");
    assert_eq!(status_of(&response), 200, "{response}");
    assert_eq!(json_of(&response)["state"], "TASK_STATE_WORKING");
    assert_eq!(
        port.polls.lock().unwrap().as_slice(),
        &[("partner".to_owned(), "t-1".to_owned())]
    );
    // A peer-minted id (`:` and `~` are in the A2A id grammar) reaches the port unchanged:
    // an operator can poll the id a send reported.
    let response = request(
        &server,
        "GET",
        "/v1/a2a/send/partner/urn:task~1",
        Some(TOKEN),
        "",
    );
    assert_eq!(status_of(&response), 200, "{response}");
    assert_eq!(
        port.polls.lock().unwrap().as_slice(),
        &[
            ("partner".to_owned(), "t-1".to_owned()),
            ("partner".to_owned(), "urn:task~1".to_owned()),
        ]
    );
    assert_eq!(
        status_of(&request(
            &server,
            "POST",
            "/v1/a2a/send/partner/t-1",
            Some(TOKEN),
            "{}"
        )),
        405
    );
    assert_eq!(
        status_of(&request(
            &server,
            "GET",
            "/v1/a2a/send/partner/t-1",
            None,
            ""
        )),
        401
    );
    // A task id outside the grammar (`%2F` is `/`) never reaches the port.
    assert_eq!(
        status_of(&request(
            &server,
            "GET",
            "/v1/a2a/send/partner/a%2Fb",
            Some(TOKEN),
            ""
        )),
        400
    );
    assert_eq!(
        status_of(&request(
            &server,
            "GET",
            "/v1/a2a/send/pa%20rtner/t-1",
            Some(TOKEN),
            ""
        )),
        400
    );
    assert_eq!(
        port.polls.lock().unwrap().len(),
        2,
        "a bad segment never reaches the port"
    );
}

/// A process that installed no outbound peers (the trait default) answers 404, not an empty body.
#[test]
fn poll_without_outbound_peers_is_a_404() {
    struct Bare(SendPort);
    impl OperatorCommandPort for Bare {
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
            admitted: maos_control::AdmittedCommand,
            c: OperatorCommand,
            d: Duration,
        ) -> OperatorSubmission {
            self.0.submit(admitted, c, d)
        }
        fn spirit_status(&self, id: &str) -> Option<SpiritStatusRow> {
            self.0.spirit_status(id)
        }
        fn daemon_status(&self) -> DaemonStatusRow {
            self.0.daemon_status()
        }
        fn orchestrator_status(&self, id: &str) -> Option<OrchestratorStatusRow> {
            self.0.orchestrator_status(id)
        }
        fn applied_revocations(&self) -> Vec<RevocationRow> {
            Vec::new()
        }
        fn skills_status(&self, e: Option<&str>, r: &[String]) -> OperatorOutcome {
            self.0.skills_status(e, r)
        }
    }
    let server = OperatorHttpServer::bind_with_commands(
        OperatorHttpConfig::loopback(TOKEN.into()),
        Arc::new(NoSandbox),
        None,
        None,
        None,
        Some(Arc::new(Bare(SendPort {
            submitted: Mutex::new(Vec::new()),
            outcome: sent(),
            polls: Mutex::new(Vec::new()),
        })) as Arc<dyn OperatorCommandPort>),
    )
    .expect("bind");
    assert_eq!(
        status_of(&request(
            &server,
            "GET",
            "/v1/a2a/send/partner/t-1",
            Some(TOKEN),
            ""
        )),
        404
    );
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
