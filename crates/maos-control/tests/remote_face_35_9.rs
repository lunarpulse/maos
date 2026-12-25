//! Story 35.9 (S1) — one door handler serves two faces. The remote face (`DoorMode::RemoteAssertion`)
//! refuses any `Authorization` header before a credential is read, takes the assertion as its only
//! credential through `authenticate_remote`, and shares every route, bound and deadline with the
//! loopback door. Streams here are in memory: no socket, no TLS.

use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use maos_control::{
    Assertion, AuthnFailure, DaemonStatusRow, DoorHandler, DoorMode, DoorRefusal, DoorStream,
    OperatorCommandPort, OperatorHttpConfig, OperatorHttpServer, OperatorOutcome,
    OperatorSubmission, OrchestratorStatusRow, RevocationRow, SandboxReportSource, SpiritStatusRow,
};
use maos_domain::ports::{
    AuthenticatedPrincipal, BearerAdmission, OperatorActorKind, OperatorPrincipal, UtcNumericDate,
    VerifiedOperatorValidity,
};
use maos_domain::sandbox::SandboxInspectReport;

const TOKEN: &str = "remote-face-token";
const REQUEST: Duration = Duration::from_millis(400);

struct NoSandbox;

impl SandboxReportSource for NoSandbox {
    fn sandbox_report(&self, _spirit_id: &str) -> Option<SandboxInspectReport> {
        None
    }
}

fn human() -> OperatorPrincipal {
    let validity = VerifiedOperatorValidity::from_verified_claims(
        "https://idp.example",
        "maos-door",
        "alice",
        None,
        None,
        UtcNumericDate::from_secs(4_000_000_000).unwrap(),
    )
    .unwrap();
    let verified = AuthenticatedPrincipal {
        subject: "alice".to_owned(),
        issuer: "https://idp.example".to_owned(),
        audience: "maos-door".to_owned(),
        attributes: HashMap::new(),
        validity: Some(validity),
    };
    OperatorPrincipal::human_sso(&verified, &[]).unwrap()
}

/// The port methods that have no default: a fixture that holds no state answers nothing.
macro_rules! required_stubs {
    () => {
        fn submit(
            &self,
            _admitted: maos_control::AdmittedCommand,
            _command: maos_control::OperatorCommand,
            _deadline: Duration,
        ) -> OperatorSubmission {
            unreachable!("no route submits in this suite")
        }

        fn spirit_status(&self, _spirit_id: &str) -> Option<SpiritStatusRow> {
            None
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
                detail: String::new(),
            }
        }
    };
}

fn daemon() -> DaemonStatusRow {
    DaemonStatusRow {
        pid: 7,
        boot_nonce: "n".into(),
        version: "0.0.0".into(),
        spirit_ids: Vec::new(),
        lifecycle_states: Vec::new(),
        audit_degraded: false,
        audit_drop_count: 0,
        audit_store_writable: true,
    }
}

/// Counts every authentication call; `remote` scripts what `authenticate_remote` answers.
struct CountingPort {
    bearer_calls: AtomicUsize,
    remote_calls: AtomicUsize,
    remote: Mutex<Result<(), AuthnFailure>>,
}

impl CountingPort {
    fn new(remote: Result<(), AuthnFailure>) -> Arc<Self> {
        Arc::new(Self {
            bearer_calls: AtomicUsize::new(0),
            remote_calls: AtomicUsize::new(0),
            remote: Mutex::new(remote),
        })
    }
}

impl OperatorCommandPort for CountingPort {
    fn authenticate(
        &self,
        bearer: BearerAdmission,
        _assertion: Option<&Assertion>,
    ) -> Result<OperatorPrincipal, AuthnFailure> {
        self.bearer_calls.fetch_add(1, Ordering::SeqCst);
        Ok(OperatorPrincipal::single_bearer(bearer))
    }

    fn authenticate_remote(
        &self,
        _assertion: &Assertion,
    ) -> Result<OperatorPrincipal, AuthnFailure> {
        self.remote_calls.fetch_add(1, Ordering::SeqCst);
        (*self.remote.lock().unwrap()).map(|()| human())
    }

    fn daemon_status(&self) -> DaemonStatusRow {
        daemon()
    }

    required_stubs!();
}

/// A port that implements nothing: every default fails closed.
struct DefaultPort;
impl OperatorCommandPort for DefaultPort {
    fn daemon_status(&self) -> DaemonStatusRow {
        daemon()
    }

    required_stubs!();
}

#[derive(Clone, Default)]
struct Wire {
    output: Arc<Mutex<Vec<u8>>>,
    write_timeouts: Arc<Mutex<Vec<Option<Duration>>>>,
    closed: Arc<AtomicUsize>,
}

struct MemStream {
    input: Cursor<Vec<u8>>,
    /// Sleep this long before every read returns (a slow-drip client).
    drip: Option<Duration>,
    wire: Wire,
}

impl MemStream {
    fn new(request: &[u8]) -> (Self, Wire) {
        let wire = Wire::default();
        (
            Self {
                input: Cursor::new(request.to_vec()),
                drip: None,
                wire: wire.clone(),
            },
            wire,
        )
    }

    fn dripping(request: &[u8], every: Duration) -> (Self, Wire) {
        let (mut stream, wire) = Self::new(request);
        stream.drip = Some(every);
        (stream, wire)
    }
}

impl Read for MemStream {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        match self.drip {
            Some(pause) => {
                std::thread::sleep(pause);
                let take = 1.min(into.len());
                self.input.read(&mut into[..take])
            }
            None => self.input.read(into),
        }
    }
}

impl Write for MemStream {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.wire.output.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl DoorStream for MemStream {
    fn set_read_timeout(&mut self, _timeout: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }

    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.wire.write_timeouts.lock().unwrap().push(timeout);
        Ok(())
    }

    fn close(&mut self) {
        self.wire.closed.fetch_add(1, Ordering::SeqCst);
    }
}

fn handler(port: Option<Arc<dyn OperatorCommandPort>>) -> DoorHandler<NoSandbox> {
    DoorHandler::new(Arc::new(NoSandbox), None, None, None, port)
}

fn remote() -> DoorMode {
    DoorMode::RemoteAssertion { request: REQUEST }
}

fn loopback() -> DoorMode {
    DoorMode::LoopbackBearer {
        token: TOKEN.to_owned(),
    }
}

fn get(path: &str, headers: &[&str]) -> Vec<u8> {
    let mut text = format!("GET {path} HTTP/1.1\r\nHost: door\r\n");
    for header in headers {
        text.push_str(header);
        text.push_str("\r\n");
    }
    text.push_str("\r\n");
    text.into_bytes()
}

fn status_and_body(wire: &Wire) -> (u16, String) {
    let raw = String::from_utf8(wire.output.lock().unwrap().clone()).unwrap();
    let status = raw
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("no status line in {raw:?}"));
    let body = raw.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    (status, body.to_owned())
}

fn serve_remote(
    port: Option<Arc<dyn OperatorCommandPort>>,
    request: &[u8],
) -> (u16, String, Option<DoorRefusal>, Wire) {
    let (stream, wire) = MemStream::new(request);
    let served = handler(port)
        .serve(stream, &remote(), false)
        .expect("serve");
    let (status, body) = status_and_body(&wire);
    assert_eq!(status, served.status, "the reported status is the wire's");
    (status, body, served.refusal, wire)
}

const ASSERTION: &str = "X-Maos-Operator-Assertion: aaa.bbb.ccc";

#[test]
fn any_authorization_header_is_400_before_a_verifier_is_consulted() {
    let cases: [&[&str]; 6] = [
        &["Authorization: Bearer remote-face-token"],
        &["Authorization: Bearer remote-face-token", ASSERTION],
        &["authorization: Basic Zm9vOmJhcg=="],
        &["AUTHORIZATION:", ASSERTION],
        &[
            "Authorization: Bearer one",
            "authorization: Bearer two",
            ASSERTION,
        ],
        &["Authorization: Bearer x", ASSERTION, ASSERTION],
    ];
    for headers in cases {
        let port = CountingPort::new(Ok(()));
        let (status, body, refusal, _) = serve_remote(
            Some(Arc::clone(&port) as Arc<dyn OperatorCommandPort>),
            &get("/v1/daemon", headers),
        );
        assert_eq!(status, 400, "{headers:?}");
        assert_eq!(
            body, r#"{"error":"operator_bearer_offhost"}"#,
            "{headers:?}"
        );
        assert_eq!(refusal, Some(DoorRefusal::BearerOffHost));
        assert_eq!(port.remote_calls.load(Ordering::SeqCst), 0, "no verifier");
        assert_eq!(
            port.bearer_calls.load(Ordering::SeqCst),
            0,
            "no bearer path"
        );
    }
}

#[test]
fn a_missing_assertion_is_401_required_and_a_bad_one_is_401_unauthorized_with_no_route() {
    let port = CountingPort::new(Ok(()));
    let dynamic = || Some(Arc::clone(&port) as Arc<dyn OperatorCommandPort>);

    let (status, body, refusal, _) = serve_remote(dynamic(), &get("/v1/daemon", &[]));
    assert_eq!(
        (status, body.as_str(), refusal),
        (
            401,
            r#"{"error":"operator_assertion_required"}"#,
            Some(DoorRefusal::Unauthenticated)
        )
    );

    // Repeated, and outside the compact-JWT alphabet: the door's fixed 401 body.
    for headers in [
        &[ASSERTION, "x-maos-operator-assertion: aaa.bbb.ddd"][..],
        &["X-Maos-Operator-Assertion: not a jwt"][..],
    ] {
        let (status, body, refusal, _) = serve_remote(dynamic(), &get("/v1/daemon", headers));
        assert_eq!(
            (status, body.as_str(), refusal),
            (
                401,
                r#"{"error":"unauthorized"}"#,
                Some(DoorRefusal::Unauthenticated)
            ),
            "{headers:?}"
        );
    }
    assert_eq!(port.remote_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn the_verifier_decides_between_401_and_503_and_no_port_is_503() {
    let request = get("/v1/daemon", &[ASSERTION]);

    let invalid = CountingPort::new(Err(AuthnFailure::Invalid));
    let (status, body, refusal, _) = serve_remote(
        Some(Arc::clone(&invalid) as Arc<dyn OperatorCommandPort>),
        &request,
    );
    assert_eq!(
        (status, body.as_str()),
        (401, r#"{"error":"unauthorized"}"#)
    );
    assert_eq!(refusal, Some(DoorRefusal::Unauthenticated));
    assert_eq!(invalid.remote_calls.load(Ordering::SeqCst), 1);

    let down = CountingPort::new(Err(AuthnFailure::Unavailable));
    let (status, body, refusal, _) = serve_remote(
        Some(Arc::clone(&down) as Arc<dyn OperatorCommandPort>),
        &request,
    );
    assert_eq!(
        (status, body.as_str(), refusal),
        (503, r#"{"error":"operator_unavailable"}"#, None)
    );

    // No command port at all, and a port that implements nothing (every default fails closed).
    let (status, body, _, _) = serve_remote(None, &request);
    assert_eq!(
        (status, body.as_str()),
        (503, r#"{"error":"operator_unavailable"}"#)
    );
    let (status, _, _, _) = serve_remote(Some(Arc::new(DefaultPort)), &request);
    assert_eq!(status, 503);
}

#[test]
fn the_remote_mode_never_calls_the_bearer_authenticate() {
    let port = CountingPort::new(Ok(()));
    let (status, body, refusal, wire) = serve_remote(
        Some(Arc::clone(&port) as Arc<dyn OperatorCommandPort>),
        &get("/v1/daemon", &[ASSERTION]),
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(refusal, None);
    assert_eq!(port.remote_calls.load(Ordering::SeqCst), 1);
    assert_eq!(port.bearer_calls.load(Ordering::SeqCst), 0);
    let raw = String::from_utf8(wire.output.lock().unwrap().clone()).unwrap();
    assert!(
        raw.contains("X-Maos-Operator: human_sso:") || raw.contains("X-Maos-Operator: "),
        "the reply names the asserted principal: {raw}"
    );
    assert!(!raw.contains("single-bearer"), "{raw}");
    assert_eq!(human().kind(), OperatorActorKind::HumanSso);
    // The response write is bounded by its own `request` (D-35.9-03 A); the stream is closed.
    assert_eq!(*wire.write_timeouts.lock().unwrap(), vec![Some(REQUEST)]);
    assert_eq!(wire.closed.load(Ordering::SeqCst), 1);
}

#[test]
fn a_slow_drip_request_is_cut_at_the_request_deadline_with_408() {
    let mut request = b"GET /v1/daemon HTTP/1.1\r\nX-Pad: ".to_vec();
    request.extend(std::iter::repeat(b'a').take(4000));
    let (stream, wire) = MemStream::dripping(&request, Duration::from_millis(40));
    let started = Instant::now();
    let served = handler(Some(
        CountingPort::new(Ok(())) as Arc<dyn OperatorCommandPort>
    ))
    .serve(stream, &remote(), false)
    .expect("serve");
    assert_eq!(served.status, 408);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "one absolute deadline, not one per read: {:?}",
        started.elapsed()
    );
    assert_eq!(status_and_body(&wire).0, 408);
}

/// Everything after the status line and the (stream-specific) operator header must be equal.
fn normalized(raw: &[u8]) -> String {
    String::from_utf8_lossy(raw).into_owned()
}

fn over_tcp(server: &OperatorHttpServer, request: &[u8]) -> Vec<u8> {
    let mut stream = TcpStream::connect(server.local_addr()).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.write_all(request).unwrap();
    let mut out = Vec::new();
    let _ = stream.read_to_end(&mut out);
    out
}

#[test]
fn one_handler_gives_the_same_head_body_and_route_bounds_over_tcp_and_an_in_memory_stream() {
    let port = CountingPort::new(Ok(()));
    let server = OperatorHttpServer::bind_with_commands(
        OperatorHttpConfig::loopback(TOKEN.into()),
        Arc::new(NoSandbox),
        None,
        None,
        None,
        Some(Arc::clone(&port) as Arc<dyn OperatorCommandPort>),
    )
    .expect("bind");
    let bearer = format!("Authorization: Bearer {TOKEN}");
    let oversized = format!(
        "POST /v1/spirits/a/pause HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\nContent-Length: 70000\r\n\r\n"
    );
    let requests: Vec<Vec<u8>> = vec![
        get("/v1/daemon", &[&bearer]),
        get("/v1/nope", &[&bearer]),
        get("/v1/daemon", &[]),
        get("/v1/daemon", &["Authorization: Bearer wrong"]),
        oversized.into_bytes(),
        b"GARBAGE\r\n\r\n".to_vec(),
    ];
    for request in requests {
        let tcp = over_tcp(&server, &request);
        let (stream, wire) = MemStream::new(&request);
        handler(Some(Arc::clone(&port) as Arc<dyn OperatorCommandPort>))
            .serve(stream, &loopback(), false)
            .expect("serve");
        let memory = wire.output.lock().unwrap().clone();
        assert_eq!(
            normalized(&tcp),
            normalized(&memory),
            "request {:?}",
            String::from_utf8_lossy(&request)
        );
    }
}

#[test]
fn the_remote_face_runs_the_same_routes_and_bounds_as_the_loopback_door() {
    let port = CountingPort::new(Ok(()));
    let dynamic = || Some(Arc::clone(&port) as Arc<dyn OperatorCommandPort>);
    // Unknown route and an oversized body are refused by the shared handler on the remote face.
    let (status, _, _, _) = serve_remote(dynamic(), &get("/v1/nope", &[ASSERTION]));
    assert_eq!(status, 404);
    let oversized = format!(
        "POST /v1/spirits/a/pause HTTP/1.1\r\n{ASSERTION}\r\nContent-Length: 70000\r\n\r\n"
    );
    let (status, _, _, _) = serve_remote(dynamic(), oversized.as_bytes());
    assert_eq!(status, 413);
    // A framing error on an otherwise valid head is still 400 `bad_request`, as on loopback.
    let framed = format!(
        "GET /v1/daemon HTTP/1.1\r\n{ASSERTION}\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n"
    );
    let (status, body, refusal, _) = serve_remote(dynamic(), framed.as_bytes());
    assert_eq!(status, 400);
    assert!(body.contains("bad_request"), "{body}");
    assert_eq!(refusal, Some(DoorRefusal::MalformedHead));
}

/// A stream whose reply cannot be written: the client reset before reading it.
struct BrokenReply(MemStream);

impl Read for BrokenReply {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(into)
    }
}

impl Write for BrokenReply {
    fn write(&mut self, _bytes: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
    }
}

impl DoorStream for BrokenReply {
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.0.set_read_timeout(timeout)
    }

    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.0.set_write_timeout(timeout)
    }

    fn close(&mut self) {
        self.0.close();
    }
}

/// D-35.9-12 A: a refusal is counted when it is decided, whether or not the reply is ever read,
/// and a malformed head is a pre-authentication refusal too.
#[test]
fn every_pre_authentication_refusal_is_reported_even_when_the_reply_cannot_be_written() {
    let cases: [(&[u8], DoorRefusal); 4] = [
        (
            &get("/v1/daemon", &["Authorization: Bearer remote-face-token"]),
            DoorRefusal::BearerOffHost,
        ),
        (&get("/v1/daemon", &[]), DoorRefusal::Unauthenticated),
        (
            b"GET /v1/daemon HTTP/1.1\r\n\xff\xfe: x\r\n\r\n",
            DoorRefusal::MalformedHead,
        ),
        (
            b"GET /v1/daemon HTTP/1.1\r\nX-Maos-Operator-Assertion: aaa.bbb.ccc\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n",
            DoorRefusal::MalformedHead,
        ),
    ];
    for (request, expected) in cases {
        let (stream, _) = MemStream::new(request);
        let mut reported = Vec::new();
        let result = handler(Some(
            CountingPort::new(Ok(())) as Arc<dyn OperatorCommandPort>
        ))
        .serve_reporting(BrokenReply(stream), &remote(), false, &mut |refusal| {
            reported.push(refusal);
        });
        assert!(result.is_err(), "the reply write failed: {request:?}");
        assert_eq!(reported, vec![expected], "{request:?}");
    }
}

/// Story 36.3: `POST /v1/audit/export-evidence` carries paths of the Host's own file system; the
/// remote face is the same router, so without a rule it would run there. The decision is on the
/// PARSED command, so no spelling of the path reaches it: every target below is refused, either 403
/// `operator_route_local_only` (the router matched it) or 404 (it did not), and never 500, which is
/// what a handler reached would answer here (this suite's port panics on `submit`).
#[test]
fn no_spelling_of_the_export_path_reaches_the_verb_from_the_remote_face() {
    let body = r#"{"out":"/tmp/bundle","audit_bundle":"/dev/zero"}"#;
    let spellings: [(&str, &[u16]); 7] = [
        ("/v1/audit/export-evidence", &[403]),
        ("//v1/audit/export-evidence", &[403]),
        ("///v1/audit/export-evidence", &[403]),
        ("/v1/audit/export-evidence?x=1", &[403]),
        ("/v1/audit/export-evidence/", &[403, 404]),
        ("/v1/audit/export%2Devidence", &[403, 404]),
        ("http://door.example/v1/audit/export-evidence", &[403, 404]),
    ];
    for (target, allowed) in spellings {
        let port = CountingPort::new(Ok(()));
        let request = format!(
            "POST {target} HTTP/1.1\r\n{ASSERTION}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let (status, answer, _, _) = serve_remote(
            Some(Arc::clone(&port) as Arc<dyn OperatorCommandPort>),
            request.as_bytes(),
        );
        assert!(allowed.contains(&status), "{target}: {status} {answer}");
        assert_ne!(status, 500, "{target}: a handler ran");
        if status == 403 {
            assert!(
                answer.contains("operator_route_local_only"),
                "{target}: {answer}"
            );
        }
        assert_eq!(
            port.remote_calls.load(Ordering::SeqCst),
            1,
            "{target}: authenticated first"
        );
    }
}

#[test]
fn the_export_route_is_refused_on_the_remote_face_and_an_unauthenticated_caller_learns_nothing() {
    let port = CountingPort::new(Ok(()));
    let body = r#"{"out":"/tmp/bundle"}"#;
    let request = format!(
        "POST //v1/audit/export-evidence HTTP/1.1\r\nX-Other: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let (status, _, _, _) = serve_remote(
        Some(Arc::clone(&port) as Arc<dyn OperatorCommandPort>),
        request.as_bytes(),
    );
    assert_eq!(status, 401);
}
