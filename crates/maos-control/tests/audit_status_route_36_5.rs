//! Story 36.5 — `GET /v1/audit/status` over a real TCP socket against a real `OperatorHttpServer`
//! (the `agents_session_surface_22_5.rs` pattern). It is a read: authenticated like every request,
//! never submitted as a command, and a status the port could not compose is a 503, not a 200.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

use maos_control::{
    DaemonStatusRow, OperatorCommand, OperatorCommandPort, OperatorHttpConfig, OperatorHttpServer,
    OperatorOutcome, OperatorSubmission, OrchestratorStatusRow, RevocationRow, SandboxReportSource,
    SpiritStatusRow,
};
use maos_domain::sandbox::SandboxInspectReport;

const TOKEN: &str = "audit-status-token";

struct NoSandbox;

impl SandboxReportSource for NoSandbox {
    fn sandbox_report(&self, _spirit_id: &str) -> Option<SandboxInspectReport> {
        None
    }
}

#[derive(Clone, Copy)]
enum Answer {
    Body,
    Failure,
    NoVerb,
}

struct StatusPort(Answer);

impl OperatorCommandPort for StatusPort {
    fn authenticate(
        &self,
        bearer: maos_domain::ports::BearerAdmission,
        _assertion: Option<&maos_control::Assertion>,
    ) -> Result<maos_domain::ports::OperatorPrincipal, maos_control::AuthnFailure> {
        Ok(maos_domain::ports::OperatorPrincipal::single_bearer(bearer))
    }

    fn submit(
        &self,
        _admitted: maos_control::AdmittedCommand,
        _command: OperatorCommand,
        _deadline: Duration,
    ) -> OperatorSubmission {
        unreachable!("a read is never submitted as a command")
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

    fn audit_status(&self) -> Option<Result<serde_json::Value, String>> {
        match self.0 {
            Answer::Body => Some(Ok(serde_json::json!({
                "retention_state": "degraded_hold",
                "degraded": [{"state": "degraded_hold", "segments": [1]}],
            }))),
            Answer::Failure => Some(Err("the log cannot be read".into())),
            Answer::NoVerb => None,
        }
    }
}

fn serve(answer: Answer) -> OperatorHttpServer {
    OperatorHttpServer::bind_with_commands(
        OperatorHttpConfig::loopback(TOKEN.into()),
        Arc::new(NoSandbox),
        None,
        None,
        None,
        Some(Arc::new(StatusPort(answer)) as Arc<dyn OperatorCommandPort>),
    )
    .expect("bind")
}

fn request(server: &OperatorHttpServer, method: &str, token: Option<&str>) -> String {
    let auth = token
        .map(|token| format!("Authorization: Bearer {token}\r\n"))
        .unwrap_or_default();
    let raw = format!(
        "{method} /v1/audit/status HTTP/1.1\r\n{auth}Content-Length: 0\r\nConnection: close\r\n\r\n"
    );
    let mut stream = TcpStream::connect(server.local_addr()).expect("connect");
    stream.write_all(raw.as_bytes()).expect("write");
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .expect("timeout");
    let mut response = String::new();
    let _ = stream.read_to_string(&mut response);
    response
}

fn status_of(response: &str) -> u16 {
    response
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("no status line in {response:?}"))
}

/// PLANTED RED: route the verb as a POST command, or answer 200 for an `Err`: the method and the
/// failure assertions fail.
#[test]
fn the_audit_status_is_an_authenticated_read_and_a_failed_status_is_not_a_200() {
    let server = serve(Answer::Body);
    let ok = request(&server, "GET", Some(TOKEN));
    assert_eq!(status_of(&ok), 200, "{ok}");
    let body: serde_json::Value =
        serde_json::from_str(ok.split_once("\r\n\r\n").expect("body").1).expect("JSON");
    assert_eq!(body["retention_state"], "degraded_hold");
    assert_eq!(status_of(&request(&server, "GET", None)), 401);
    assert_eq!(status_of(&request(&server, "POST", Some(TOKEN))), 405);

    let failing = serve(Answer::Failure);
    assert_eq!(status_of(&request(&failing, "GET", Some(TOKEN))), 503);

    let older = serve(Answer::NoVerb);
    assert_eq!(status_of(&request(&older, "GET", Some(TOKEN))), 404);
}
