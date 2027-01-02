//! Story 23-5 (AC1 e, AC6 b/c, AC7 d/g, D-23-5-17 A, D-23-5-24 A) — the real listener over
//! real TLS, the real bearer verifiers (23-2 static and discovering), the real authority and
//! directed-task registry. Everything is loopback; the Spirit's turn is a scripted runner.
//!
//! The blocking-bound tests do not sleep for a fixed time and do not pause the clock (the
//! server's socket timeouts and its `spawn_blocking` registry calls share the runtime, and a
//! paused clock auto-advances whenever those are the only things pending, which would fire
//! the server's read and keep-alive timers spuriously): the bound is injected through
//! `start_with_blocking_wait`, and the turn is held by a gate.
#![cfg(all(feature = "network", feature = "online-adapters"))]
#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use maos_a2a_core::cohort::ConsentRuptureSink;
use maos_a2a_http::{Counters, TrustedKey};
use maos_bin::a2a_listener::{
    start, start_with_blocking_wait, A2aListener, AuthRefusalCounts, CardText, DiscoveryParts,
    ListenerDeps, RefusalReporter, REFUSAL_REPORT_INTERVAL,
};
use maos_bin::directed_task::{
    DirectedTasks, HistoryUnreadable, PeerTask, RowError, RowWrite, RunFailure, SpiritRunState,
    TaskHalt, TaskHost, TaskLimits, TaskRecord, TaskRunner,
};
use maos_bin::host_config::{HostConfig, HostConfigError, HostConfigKind};
use maos_domain::frame::IacFrame;
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

const WAIT: Duration = Duration::from_secs(20);
const ISSUER: &str = "https://idp.acme.example";
const SUBJECT: &str = "agent-7";
const DOOR_AUDIENCE: &str = "https://door.example/sso";

#[path = "support/task_store_kit.rs"]
mod task_store_kit;

// ------------------------------------------------------------------ scripted host

struct FakeHost {
    accepted: Mutex<HashMap<String, TaskRecord>>,
    terminals: Mutex<HashMap<String, TaskRecord>>,
    /// The turn ends at this halt.
    halt: Mutex<Option<String>>,
    /// The durable decision of that halt; `Err` is a history that cannot be read.
    decision: Mutex<Result<Option<&'static str>, ()>>,
    /// Whether the registry still holds the halt pending.
    pending: Mutex<bool>,
    /// A halt or an approval of the Spirit is open, and whether the Spirit is paused.
    halt_open: AtomicBool,
    approval_open: AtomicBool,
    paused: AtomicBool,
}

impl Default for FakeHost {
    fn default() -> Self {
        Self {
            accepted: Mutex::default(),
            terminals: Mutex::default(),
            halt: Mutex::default(),
            decision: Mutex::new(Ok(None)),
            pending: Mutex::default(),
            halt_open: AtomicBool::default(),
            approval_open: AtomicBool::default(),
            paused: AtomicBool::default(),
        }
    }
}

impl TaskHost for FakeHost {
    fn spirit_state(&self, _spirit_id: &str) -> SpiritRunState {
        if self.paused.load(Ordering::SeqCst) {
            SpiritRunState::NotRunning("Paused")
        } else {
            SpiritRunState::Running
        }
    }
    fn now_ns(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos() as u64
    }
    fn write_accepted(&self, record: &TaskRecord) -> Result<RowWrite, RowError> {
        self.accepted
            .lock()
            .unwrap()
            .insert(record.task_id.clone(), record.clone());
        Ok(RowWrite::Written)
    }
    fn write_terminal(&self, record: &TaskRecord) -> Result<RowWrite, RowError> {
        self.terminals
            .lock()
            .unwrap()
            .insert(record.task_id.clone(), record.clone());
        Ok(RowWrite::Written)
    }
    fn write_store_opened(&self, _store_id: &str) -> Result<RowWrite, RowError> {
        Ok(RowWrite::Written)
    }
    fn raise_store_generation(&self, _: &str, _: i64) -> Result<(), RowError> {
        Ok(())
    }
    fn retire_claims(&self, _task_id: &str, _spirit_id: &str) -> Result<usize, RowError> {
        Ok(0)
    }
    fn write_halt_resolved(
        &self,
        _task_id: &str,
        _spirit_id: &str,
        _resolution: &str,
        _: bool,
    ) -> Result<RowWrite, RowError> {
        Ok(RowWrite::Written)
    }
    fn orphan_row(&self, _task_id: &str) -> bool {
        false
    }
    fn halt_since(&self, _spirit_id: &str, _since_ns: u64) -> Option<TaskHalt> {
        self.halt.lock().unwrap().clone().map(|halt_id| TaskHalt {
            halt_id,
            state: "PendingResolution".to_owned(),
        })
    }
    fn halt_history(&self, _halt_id: &str) -> Result<Option<&'static str>, HistoryUnreadable> {
        self.decision
            .lock()
            .unwrap()
            .map_err(|()| HistoryUnreadable)
    }
    fn halt_pending_since(&self, _halt_id: &str) -> Option<u64> {
        self.pending.lock().unwrap().then_some(3_000_000_000)
    }
    fn pending_halt(&self, _spirit_id: &str) -> Option<u64> {
        self.halt_open
            .load(Ordering::SeqCst)
            .then_some(3_000_000_000)
    }
    fn approval_pending(&self, _spirit_id: &str) -> bool {
        self.approval_open.load(Ordering::SeqCst)
    }
}

/// Holds every turn until the test releases it.
#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
    runs: AtomicUsize,
}

impl Gate {
    fn release(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }
    fn hold(&self) {
        let mut open = self.open.lock().unwrap();
        let until = Instant::now() + WAIT;
        while !*open {
            let left = until.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "the gate was never released");
            open = self.changed.wait_timeout(open, left).unwrap().0;
        }
    }
}

/// A production runner journals the reply row before it returns (`MiraRunner::turn`): the
/// registry reads the answer back from that row, never from the runner's return value.
struct GatedRunner(Arc<Gate>, Arc<maos_iac::TransparencyLogAdapter>);

impl GatedRunner {
    fn journal_reply(&self, task_id: [u8; 16], answer: &str) {
        let payload = json!({ "TaskComplete": { "result": answer } });
        self.1
            .insert_frame_event_with_correlation(
                maos_kernel_core::iac::transparency_log::FrameKind::TaskComplete,
                0x23_05,
                None,
                &maos_iac::adapter::mailbox::reply_correlation(
                    maos_iac::adapter::mailbox::ReplyLabel::Task,
                    task_id,
                ),
                "task.reply",
                payload.to_string().as_bytes(),
                maos_domain::invariants::i3::FrameOrigin::Kernel,
            )
            .into_inner();
    }
}

impl TaskRunner for GatedRunner {
    fn run(
        &self,
        task_id: [u8; 16],
        _text: &str,
        _assertion: Option<&maos_control::Assertion>,
    ) -> Result<String, RunFailure> {
        self.0.hold();
        let answer = "door answer".to_owned();
        self.journal_reply(task_id, &answer);
        Ok(answer)
    }

    fn run_peer(
        &self,
        task_id: [u8; 16],
        text: &str,
        _peer: &PeerTask<'_>,
    ) -> Result<String, RunFailure> {
        self.0.runs.fetch_add(1, Ordering::SeqCst);
        self.0.hold();
        let answer = format!("peer answer to {text}");
        self.journal_reply(task_id, &answer);
        Ok(answer)
    }
}

#[derive(Default)]
struct Ruptures(Mutex<Vec<IacFrame>>);

impl ConsentRuptureSink for Ruptures {
    fn append(&self, frame: &IacFrame) -> Result<(), String> {
        self.0.lock().unwrap().push(frame.clone());
        Ok(())
    }
}

// ------------------------------------------------------------------ identities, tokens

struct Identity {
    cert_der: Vec<u8>,
    key_der: Vec<u8>,
    cert_pem: String,
    key_pem: String,
}

impl Identity {
    fn new(name: &str) -> Self {
        let made = rcgen::generate_simple_self_signed(vec![name.to_owned()]).unwrap();
        Self {
            cert_der: made.cert.der().to_vec(),
            key_der: made.key_pair.serialize_der(),
            cert_pem: made.cert.pem(),
            key_pem: made.key_pair.serialize_pem(),
        }
    }

    fn fingerprint(&self) -> String {
        format!(
            "sha256:{}",
            maos_a2a_http::cert_fingerprint_hex(&self.cert_der)
        )
    }
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// An ES256 token issuer with one key.
struct Issuer {
    pair: EcdsaKeyPair,
    kid: String,
}

impl Issuer {
    fn new(kid: &str) -> Self {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        Self {
            pair: EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
                .unwrap(),
            kid: kid.to_owned(),
        }
    }

    fn jwks(&self) -> String {
        let point = self.pair.public_key().as_ref();
        json!({ "keys": [{
            "kty": "EC", "crv": "P-256", "alg": "ES256", "use": "sig", "kid": self.kid,
            "x": b64(&point[1..33]), "y": b64(&point[33..65]),
        }]})
        .to_string()
    }

    /// A compact JWT under header `kid` (which may differ from the key's own).
    fn token(&self, kid: &str, claims: &Value) -> String {
        let header = json!({ "alg": "ES256", "typ": "JWT", "kid": kid });
        let input = format!(
            "{}.{}",
            b64(header.to_string().as_bytes()),
            b64(claims.to_string().as_bytes())
        );
        let sig = self
            .pair
            .sign(&SystemRandom::new(), input.as_bytes())
            .unwrap();
        format!("{input}.{}", b64(sig.as_ref()))
    }

    fn good(&self, audience: &str) -> String {
        self.token(&self.kid, &claims(ISSUER, SUBJECT, audience, 600, None))
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

/// Claims with `exp` and `nbf` given as seconds from now.
fn claims(iss: &str, sub: &str, aud: &str, exp: i64, nbf: Option<i64>) -> Value {
    let now = unix_now();
    let mut claims = json!({ "iss": iss, "sub": sub, "aud": aud, "iat": now, "exp": now + exp });
    if let Some(nbf) = nbf {
        claims["nbf"] = json!(now + nbf);
    }
    claims
}

// ------------------------------------------------------------------------ client

async fn raw(
    addr: SocketAddr,
    server: &Identity,
    client: Option<&Identity>,
    request: Vec<u8>,
) -> (u16, String) {
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(CertificateDer::from(server.cert_der.clone()))
        .unwrap();
    let builder = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])
    .unwrap()
    .with_root_certificates(roots);
    let config = match client {
        Some(identity) => builder
            .with_client_auth_cert(
                vec![CertificateDer::from(identity.cert_der.clone())],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(identity.key_der.clone())),
            )
            .unwrap(),
        None => builder.with_no_client_auth(),
    };
    let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
    let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
    let mut tls = connector
        .connect(ServerName::try_from("localhost").unwrap(), tcp)
        .await
        .unwrap();
    tls.write_all(&request).await.unwrap();
    tls.flush().await.unwrap();
    let mut bytes = Vec::new();
    // A close without close_notify is an error after the data: the data is the answer.
    let _ = tokio::time::timeout(WAIT, tls.read_to_end(&mut bytes)).await;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let status = text
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("no HTTP status in {text:?}"));
    let body = text
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_owned())
        .unwrap_or_default();
    (status, body)
}

fn request(method: &str, path: &str, bearer: Option<&str>, body: &str) -> Vec<u8> {
    let auth = bearer
        .map(|token| format!("Authorization: Bearer {token}\r\n"))
        .unwrap_or_default();
    format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nA2A-Version: 1.0\r\n\
         Content-Type: application/json\r\n{auth}Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

fn rpc_body(id: u32, method: &str, params: &Value) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string()
}

fn send_params(message_id: &str, return_immediately: bool) -> Value {
    json!({
        "message": { "messageId": message_id, "role": "ROLE_USER", "parts": [{ "text": "hello" }] },
        "configuration": { "returnImmediately": return_immediately },
    })
}

// ------------------------------------------------------------------------ fixture

struct Opts {
    audience: Option<String>,
    limits: &'static str,
    static_jwks: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            audience: None,
            limits: "",
            static_jwks: true,
        }
    }
}

const HOST_TOML: &str = r#"
[host.a2a]
bind = "127.0.0.1:@PORT@"
public_url = "https://localhost:@PORT@"
tls_cert = "server.pem"
tls_key = "server.key"
@AUDIENCE@

[[host.a2a.expose]]
spirit = "mira-spirit"
alias = "mira"

[[host.a2a.peer]]
name = "acme"
issuer = "https://idp.acme.example"
subject = "agent-7"
intents = { mira = ["a2a-task:send", "a2a-task:read", "a2a-task:cancel"] }

[[host.a2a.peer]]
name = "certpeer"
cert_fingerprint = "@FP@"
intents = { mira = ["a2a-task:read"] }
@JWKS@
[host.a2a.limits]
@LIMITS@
"#;

struct Fixture {
    dir: tempfile::TempDir,
    port: u16,
    server: Identity,
    cert_peer: Identity,
    issuer: Issuer,
    config: Arc<maos_bin::host_a2a::A2aHostConfig>,
    tasks: Arc<DirectedTasks>,
    host: Arc<FakeHost>,
    ruptures: Arc<Ruptures>,
    log: Arc<maos_iac::TransparencyLogAdapter>,
    log_path: PathBuf,
    gate: Arc<Gate>,
}

impl Fixture {
    fn new(opts: &Opts) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let server = Identity::new("localhost");
        let cert_peer = Identity::new("cert-peer");
        let issuer = Issuer::new("idp-key-1");
        std::fs::write(dir.path().join("server.pem"), &server.cert_pem).unwrap();
        std::fs::write(dir.path().join("server.key"), &server.key_pem).unwrap();
        let jwks_table = if opts.static_jwks {
            std::fs::write(dir.path().join("acme.jwks.json"), issuer.jwks()).unwrap();
            "\n[host.a2a.jwks]\n\"https://idp.acme.example\" = \"acme.jwks.json\"\n"
        } else {
            ""
        };
        let toml = HOST_TOML
            .replace("@PORT@", &port.to_string())
            .replace(
                "@AUDIENCE@",
                &opts
                    .audience
                    .as_ref()
                    .map(|a| format!("audience = \"{a}\""))
                    .unwrap_or_default(),
            )
            .replace("@FP@", &cert_peer.fingerprint())
            .replace("@JWKS@", jwks_table)
            .replace("@LIMITS@", opts.limits);
        let path = dir.path().join("host.toml");
        std::fs::write(&path, toml).unwrap();
        let config = HostConfig::load(&path).expect("a valid Host file");
        let config = Arc::new(config.a2a().expect("the a2a table").clone());

        let log_path = dir.path().join("audit.db");
        let log = Arc::new(maos_iac::TransparencyLogAdapter::open(&log_path, 0x23_05).unwrap());
        let host = Arc::new(FakeHost::default());
        let tasks = DirectedTasks::new(
            Arc::clone(&host) as Arc<dyn TaskHost>,
            task_store_kit::task_store_state_traced(
                dir.path(),
                Some(&dir.path().join("task-trace.jsonl")),
            ),
            maos_bin::host_a2a::task_limits(
                Some(&config),
                TaskLimits {
                    orphan_grace: Duration::ZERO,
                    ..TaskLimits::default()
                },
            ),
        );
        let gate = Arc::new(Gate::default());
        // The face binds only after the boot is complete (E39).
        tasks.recover(&Default::default(), false).expect("recover");
        tasks.register(
            "mira-spirit",
            Arc::new(GatedRunner(Arc::clone(&gate), Arc::clone(&log))),
        );
        tasks.boot_complete(false);
        Self {
            dir,
            port,
            server,
            cert_peer,
            issuer,
            config,
            tasks,
            host,
            ruptures: Arc::new(Ruptures::default()),
            log,
            log_path,
            gate,
        }
    }

    fn addr(&self) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], self.port))
    }

    fn key_dir(&self) -> PathBuf {
        self.dir.path().join("a2a")
    }

    fn interface(&self) -> String {
        self.config.interface_url("mira")
    }

    async fn start(
        &self,
        door_audience: Option<&str>,
        discovery: Option<DiscoveryParts>,
    ) -> Result<A2aListener, HostConfigError> {
        self.start_waiting(None, door_audience, discovery).await
    }

    /// `wait` replaces the blocking bound (see `start_with_blocking_wait`). The port was
    /// chosen by binding port 0 and releasing it, so another process may take it in between:
    /// a refusal to bind is retried a few times before it is reported.
    async fn start_waiting(
        &self,
        wait: Option<Duration>,
        door_audience: Option<&str>,
        discovery: Option<DiscoveryParts>,
    ) -> Result<A2aListener, HostConfigError> {
        let mut attempt = 1;
        loop {
            let deps = ListenerDeps {
                config: Arc::clone(&self.config),
                tasks: Arc::clone(&self.tasks),
                rupture: Arc::clone(&self.ruptures) as Arc<dyn ConsentRuptureSink>,
                log: Arc::clone(&self.log),
                key_dir: self.key_dir(),
                card_text: Box::new(|_| {
                    Some(CardText {
                        description: "a scripted Spirit".into(),
                        version: "1.0.0".into(),
                    })
                }),
                discovery: discovery.as_ref().map(|d| DiscoveryParts {
                    fetcher: Arc::clone(&d.fetcher),
                    clock: Arc::clone(&d.clock),
                }),
                declarations: maos_domain::outbound_declaration::Declarations::default(),
                door_audience: door_audience.map(str::to_owned),
            };
            let started = match wait {
                Some(wait) => start_with_blocking_wait(deps, wait).await,
                None => start(deps).await,
            };
            match started {
                Err(error) if attempt < 5 && error.detail.contains("bind ") => {
                    attempt += 1;
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                other => return other,
            }
        }
    }

    /// `POST /a2a/<alias>` with `bearer` or the certificate of `cert`.
    async fn call(
        &self,
        alias: &str,
        bearer: Option<&str>,
        cert: Option<&Identity>,
        method: &str,
        params: &Value,
    ) -> (u16, String) {
        raw(
            self.addr(),
            &self.server,
            cert,
            request(
                "POST",
                &format!("/a2a/{alias}"),
                bearer,
                &rpc_body(1, method, params),
            ),
        )
        .await
    }

    fn rows(&self, intent: Option<&str>) -> i64 {
        let conn = rusqlite::Connection::open(&self.log_path).unwrap();
        conn.busy_timeout(Duration::from_secs(5)).unwrap();
        match intent {
            Some(intent) => conn.query_row(
                "SELECT COUNT(*) FROM transparency_log WHERE intent = ?1",
                [intent],
                |row| row.get(0),
            ),
            None => conn.query_row("SELECT COUNT(*) FROM transparency_log", [], |row| {
                row.get(0)
            }),
        }
        .unwrap()
    }
}

fn refused(result: Result<A2aListener, HostConfigError>) -> HostConfigError {
    match result {
        Err(error) => error,
        Ok(_) => panic!("the listener started; a refusal was expected"),
    }
}

fn count(counter: &std::sync::atomic::AtomicU64) -> u64 {
    Counters::get(counter)
}

// ------------------------------------------------------------------- AC6 b / c

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bearer_that_is_not_the_admitted_one_is_refused_401_with_no_row() {
    let fx = Fixture::new(&Opts::default());
    let listener = fx
        .start(None, None)
        .await
        .map_err(|e| e.to_string())
        .unwrap();
    let interface = fx.interface();
    let ours = &fx.issuer;
    let wrong_key_issuer = Issuer::new("idp-key-1");

    // A control: the admitted bearer is served.
    let (status, body) = fx
        .call(
            "mira",
            Some(&ours.good(&interface)),
            None,
            "ListTasks",
            &json!({}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"result\""), "{body}");
    let rows_before = fx.rows(None);
    let rpc_before = count(&listener.counters().rpc_requests);

    let cases: Vec<(&str, String)> = vec![
        (
            "the door's SSO audience",
            ours.token(
                &ours.kid,
                &claims(ISSUER, SUBJECT, DOOR_AUDIENCE, 600, None),
            ),
        ),
        (
            "a different audience",
            ours.token(
                &ours.kid,
                &claims(ISSUER, SUBJECT, "https://elsewhere.example/a2a", 600, None),
            ),
        ),
        (
            "the wrong issuer",
            ours.token(
                &ours.kid,
                &claims("https://evil.example", SUBJECT, &interface, 600, None),
            ),
        ),
        (
            "an expired token",
            ours.token(&ours.kid, &claims(ISSUER, SUBJECT, &interface, -3600, None)),
        ),
        (
            "nbf in the future",
            ours.token(
                &ours.kid,
                &claims(ISSUER, SUBJECT, &interface, 7200, Some(3600)),
            ),
        ),
        (
            "an unknown kid",
            ours.token(
                "no-such-kid",
                &claims(ISSUER, SUBJECT, &interface, 600, None),
            ),
        ),
        (
            "a signature by another key under the right kid",
            wrong_key_issuer.good(&interface),
        ),
        ("not a JWT", "not-a-token".to_owned()),
    ];
    for (name, token) in &cases {
        let (status, body) = fx
            .call(
                "mira",
                Some(token),
                None,
                "SendMessage",
                &send_params(name, true),
            )
            .await;
        assert_eq!(status, 401, "{name}: {body}");
        assert!(!body.contains("\"result\""), "{name}: {body}");
        assert!(
            !body.contains(token.as_str()),
            "{name}: the token is echoed"
        );
    }
    assert_eq!(
        count(&listener.counters().rpc_requests),
        rpc_before,
        "no refused request reached JSON-RPC processing"
    );
    assert_eq!(fx.rows(None), rows_before, "a refusal writes no TL row");
    assert!(fx.ruptures.0.lock().unwrap().is_empty());
    assert_eq!(
        fx.gate.runs.load(Ordering::SeqCst),
        0,
        "no task was started"
    );
    listener.shutdown().await;
    fx.gate.release();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_authenticated_identity_absent_from_the_peer_table_is_refused_401() {
    let fx = Fixture::new(&Opts::default());
    let listener = fx
        .start(None, None)
        .await
        .map_err(|e| e.to_string())
        .unwrap();
    let rows_before = fx.rows(None);

    // A valid token of the admitted issuer for a subject nobody listed.
    let stranger = fx.issuer.token(
        &fx.issuer.kid,
        &claims(ISSUER, "stranger", &fx.interface(), 600, None),
    );
    let (status, body) = fx
        .call("mira", Some(&stranger), None, "ListTasks", &json!({}))
        .await;
    assert_eq!(status, 401, "{body}");
    // A certificate nobody listed.
    let unlisted = Identity::new("unlisted");
    let (status, body) = fx
        .call("mira", None, Some(&unlisted), "ListTasks", &json!({}))
        .await;
    assert_eq!(status, 401, "{body}");

    assert_eq!(count(&listener.counters().auth_not_admitted), 2);
    assert_eq!(count(&listener.counters().rpc_requests), 0);
    assert_eq!(fx.rows(None), rows_before, "no TL row");
    assert!(fx.ruptures.0.lock().unwrap().is_empty(), "no rupture row");
    listener.shutdown().await;
    fx.gate.release();
}

/// F3: a bearer on an alias that is not exposed has no audience and is refused 401 without a
/// row; a certificate peer needs no audience, so its request reaches the authority, which
/// journals one rupture row and refuses typed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_alias_that_is_not_exposed_is_a_401_for_a_bearer_and_one_rupture_for_a_certificate() {
    let fx = Fixture::new(&Opts::default());
    let listener = fx
        .start(None, None)
        .await
        .map_err(|e| e.to_string())
        .unwrap();

    let token = fx.issuer.good(&fx.config.interface_url("ghost"));
    let (status, body) = fx
        .call("ghost", Some(&token), None, "ListTasks", &json!({}))
        .await;
    assert_eq!(status, 401, "{body}");
    // The token is unverified on an alias without audience: it is a rejection, never an
    // admission verdict (guards `identity_not_admitted` being driven by anonymous callers).
    assert_eq!(count(&listener.counters().auth_not_admitted), 0);
    assert_eq!(count(&listener.counters().auth_rejected), 1);
    assert_eq!(count(&listener.counters().auth_bearer_refused), 1);
    assert!(
        fx.ruptures.0.lock().unwrap().is_empty(),
        "a bearer writes no row"
    );

    let (_, body) = fx
        .call("ghost", None, Some(&fx.cert_peer), "ListTasks", &json!({}))
        .await;
    assert!(!body.contains("\"result\""), "{body}");
    assert!(body.contains("-31001"), "typed refusal: {body}");
    assert_eq!(
        fx.ruptures.0.lock().unwrap().len(),
        1,
        "exactly one rupture row"
    );
    listener.shutdown().await;
    fx.gate.release();
}

// ------------------------------------------------------------- door audience

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_audience_equal_to_the_doors_sso_audience_is_refused_at_start() {
    let fx = Fixture::new(&Opts {
        audience: Some("https://agents.example/a2a".into()),
        ..Opts::default()
    });
    let error = refused(fx.start(Some("https://agents.example/a2a"), None).await);
    assert_eq!(error.kind, HostConfigKind::A2a);
    assert!(error.detail.contains("SSO audience"), "{}", error.detail);
    assert!(
        !fx.key_dir().exists(),
        "nothing was created before the refusal"
    );

    // A different door audience starts it; so does no door audience at all.
    let listener = fx
        .start(Some(DOOR_AUDIENCE), None)
        .await
        .map_err(|e| e.to_string())
        .unwrap();
    listener.shutdown().await;
    let listener = fx
        .start(None, None)
        .await
        .map_err(|e| e.to_string())
        .unwrap();
    listener.shutdown().await;
    fx.gate.release();
}

/// Guards R2: with NO configured `audience` the listener compares the door's SSO audience with
/// every exposed interface URL. Reverting `start_inner` to the configured-audience-only check
/// lets this table start, so the first assertion fails.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_door_audience_equal_to_an_exposed_interface_url_is_refused_with_no_configured_audience()
{
    let fx = Fixture::new(&Opts::default());
    assert!(fx.config.audience.is_none());
    let error = refused(fx.start(Some(&fx.interface()), None).await);
    assert_eq!(error.kind, HostConfigKind::A2a);
    assert!(error.detail.contains("SSO audience"), "{}", error.detail);
    assert!(
        !fx.key_dir().exists(),
        "nothing was created before the refusal"
    );

    // The same table with a different door audience starts.
    let listener = fx
        .start(Some(DOOR_AUDIENCE), None)
        .await
        .map_err(|e| e.to_string())
        .unwrap();
    listener.shutdown().await;
    fx.gate.release();
}

// ------------------------------------------------------------------- AC1 e

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_card_key_is_private_reused_across_restarts_and_refused_when_readable() {
    use std::os::unix::fs::{symlink, PermissionsExt as _};
    let fx = Fixture::new(&Opts::default());
    let key_dir = fx.key_dir();
    let key_file = key_dir.join(maos_bin::a2a_listener::KEY_FILE);
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o7777;
    let card_key = |bytes: &[u8]| -> TrustedKey {
        maos_a2a_http::CardSigner::from_pkcs8(bytes)
            .unwrap()
            .trusted_key()
    };

    let listener = fx
        .start(None, None)
        .await
        .map_err(|e| e.to_string())
        .unwrap();
    assert_eq!(mode(&key_dir), 0o700, "the key directory is private");
    assert_eq!(mode(&key_file), 0o600, "the key file is 0600");
    let first = std::fs::read(&key_file).unwrap();
    served_card_verifies(card_key(&first), &fx).await;
    let kid = maos_a2a_http::CardSigner::from_pkcs8(&first)
        .unwrap()
        .kid()
        .to_owned();
    assert!(
        std::fs::read_dir(&key_dir).unwrap().all(|entry| !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".tmp")),
        "no temporary file is left behind"
    );
    listener.shutdown().await;

    // A restart reuses the key: same bytes, same kid, the card still verifies.
    let listener = fx
        .start(None, None)
        .await
        .map_err(|e| e.to_string())
        .unwrap();
    let second = std::fs::read(&key_file).unwrap();
    assert_eq!(first, second, "the key is reused, not regenerated");
    assert_eq!(
        maos_a2a_http::CardSigner::from_pkcs8(&second)
            .unwrap()
            .kid(),
        kid
    );
    served_card_verifies(card_key(&second), &fx).await;
    listener.shutdown().await;

    // A key others could read is refused, group or world.
    for readable in [0o640, 0o644, 0o604] {
        std::fs::set_permissions(&key_file, std::fs::Permissions::from_mode(readable)).unwrap();
        let error = refused(fx.start(None, None).await);
        assert_eq!(error.kind, HostConfigKind::A2a);
        assert!(
            error.detail.contains("lets others read"),
            "{readable:o}: {}",
            error.detail
        );
    }
    std::fs::set_permissions(&key_file, std::fs::Permissions::from_mode(0o600)).unwrap();

    // A symlink in place of the key is refused.
    let moved = key_dir.join("moved.p8");
    std::fs::rename(&key_file, &moved).unwrap();
    symlink(&moved, &key_file).unwrap();
    let error = refused(fx.start(None, None).await);
    assert!(
        error.detail.contains("not a regular file"),
        "{}",
        error.detail
    );
    std::fs::remove_file(&key_file).unwrap();
    std::fs::rename(&moved, &key_file).unwrap();

    // A key directory others could enter is refused.
    std::fs::set_permissions(&key_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let error = refused(fx.start(None, None).await);
    assert!(error.detail.contains("0700 directory"), "{}", error.detail);
    std::fs::set_permissions(&key_dir, std::fs::Permissions::from_mode(0o700)).unwrap();

    // Restored, it starts again with the same key.
    let listener = fx
        .start(None, None)
        .await
        .map_err(|e| e.to_string())
        .unwrap();
    assert_eq!(std::fs::read(&key_file).unwrap(), first);
    listener.shutdown().await;
    fx.gate.release();
}

// ------------------------------------------------------------------- AC7 d

/// The bound is injected (`start_with_blocking_wait`), so nothing here sleeps for a fixed time:
/// every ordering is forced by the gate that holds the scripted turn. A `ZERO` bound has
/// already elapsed when the wait begins (the first look at the task is still pending), so it
/// fires while the turn is held by construction.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_bound_fires_while_the_turn_is_held_and_the_late_completion_is_journaled() {
    let fx = Arc::new(Fixture::new(&Opts {
        limits: "peer_blocking = 2\n",
        ..Opts::default()
    }));
    let listener = fx
        .start_waiting(Some(Duration::ZERO), None, None)
        .await
        .map_err(|e| e.to_string())
        .unwrap();
    let token = fx.issuer.good(&fx.interface());

    let (status, body) = fx
        .call(
            "mira",
            Some(&token),
            None,
            "SendMessage",
            &send_params("blocking-1", false),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let reply: Value = serde_json::from_str(&body).unwrap();
    let id = reply["result"]["task"]["id"].as_str().unwrap().to_owned();
    let state = reply["result"]["task"]["status"]["state"].as_str().unwrap();
    assert!(
        state == "TASK_STATE_WORKING" || state == "TASK_STATE_SUBMITTED",
        "the bound answers with the task still unfinished: {state}"
    );
    // The turn is still held: nothing was journaled as its answer, and the bound row exists.
    assert_eq!(fx.rows(Some("task.reply")), 0, "the turn has not finished");
    assert_eq!(
        fx.rows(Some("a2a.send.blocking_bound")),
        1,
        "the bound that elapsed is journaled"
    );

    // Liveness bound only: the turn starts and the task reads WORKING while still held.
    let until = Instant::now() + WAIT;
    loop {
        let (_, body) = fx
            .call("mira", Some(&token), None, "GetTask", &json!({ "id": id }))
            .await;
        let reply: Value = serde_json::from_str(&body).unwrap();
        if reply["result"]["status"]["state"] == "TASK_STATE_WORKING" {
            break;
        }
        assert!(Instant::now() < until, "never reached WORKING: {body}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // The gate opens: the late completion is journaled and readable.
    fx.gate.release();
    let until = Instant::now() + WAIT;
    loop {
        let (_, body) = fx
            .call("mira", Some(&token), None, "GetTask", &json!({ "id": id }))
            .await;
        let reply: Value = serde_json::from_str(&body).unwrap();
        if reply["result"]["status"]["state"] == "TASK_STATE_COMPLETED" {
            // The reply row is journaled before `completed` is published: the state is read
            // only once the row exists, and the artifact is that row's answer.
            assert!(fx.rows(Some("task.reply")) >= 1, "the reply row exists");
            assert_eq!(
                reply["result"]["artifacts"][0]["parts"][0]["text"], "peer answer to hello",
                "the completed task carries the journaled answer: {body}"
            );
            break;
        }
        assert!(Instant::now() < until, "never completed: {body}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    listener.shutdown().await;
}

/// Guards R3: the configured `blocking_wait_secs` reaches the listener as the blocking bound
/// (`Duration::from_secs`). Started through the production entry point with a bound of one
/// second and the turn held by the gate, the send answers with the task still unfinished,
/// not before the one second has passed (a timer never fires early), and journals the bound
/// row. A table value that is ignored or scaled up (the default is 60 s) outlasts the
/// liveness bound `WAIT`, which fails the assertion instead of hanging; one scaled down
/// (milliseconds) answers before a second has passed. Nothing sleeps for a fixed time.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_configured_blocking_bound_fires_while_the_turn_is_held() {
    let fx = Fixture::new(&Opts {
        limits: "blocking_wait_secs = 1\n",
        ..Opts::default()
    });
    assert_eq!(fx.config.limits.blocking_wait_secs, 1);
    let listener = fx
        .start(None, None)
        .await
        .map_err(|e| e.to_string())
        .unwrap();
    let token = fx.issuer.good(&fx.interface());

    let started = Instant::now();
    let (status, body) = tokio::time::timeout(
        WAIT,
        fx.call(
            "mira",
            Some(&token),
            None,
            "SendMessage",
            &send_params("configured-bound-1", false),
        ),
    )
    .await
    .expect("the configured bound never fired within the liveness bound");
    assert!(
        started.elapsed() >= Duration::from_secs(1),
        "the one-second bound fired early: {:?}",
        started.elapsed()
    );
    assert_eq!(status, 200, "{body}");
    let reply: Value = serde_json::from_str(&body).unwrap();
    let state = reply["result"]["task"]["status"]["state"].as_str().unwrap();
    assert!(
        state == "TASK_STATE_WORKING" || state == "TASK_STATE_SUBMITTED",
        "the bound answers with the task still unfinished: {state}"
    );
    assert_eq!(fx.rows(Some("task.reply")), 0, "the turn has not finished");
    assert_eq!(
        fx.rows(Some("a2a.send.blocking_bound")),
        1,
        "the configured bound elapsed and is journaled"
    );
    fx.gate.release();
    listener.shutdown().await;
}

/// The peer is acknowledged after the commit: the trace of a send holds the request, the commit and then the
/// acknowledgement of that task, and a retry of the same message is a replay followed by its own acknowledgement.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_send_is_acknowledged_after_its_commit_and_a_retry_is_a_replay() {
    let fx = Fixture::new(&Opts::default());
    let listener = fx
        .start(None, None)
        .await
        .map_err(|e| e.to_string())
        .unwrap();
    let token = fx.issuer.good(&fx.interface());
    for _ in 0..2 {
        let (status, body) = fx
            .call(
                "mira",
                Some(&token),
                None,
                "SendMessage",
                &send_params("ack-1", true),
            )
            .await;
        assert_eq!(status, 200, "{body}");
    }
    let trace = std::fs::read_to_string(fx.dir.path().join("task-trace.jsonl")).unwrap();
    let events: Vec<&str> = trace
        .lines()
        .map(|line| {
            let start = line.find("\"event\":\"").unwrap() + 9;
            &line[start..start + line[start..].find('"').unwrap()]
        })
        // The pump's own events (the attempt and its marker) interleave with the second request: not this test's order.
        .filter(|event| !matches!(*event, "begin_attempt" | "dispatch_marker"))
        .collect();
    assert_eq!(
        events,
        [
            // The rig's boot, which the face waits for.
            "boot",
            "boot_complete",
            "client_request",
            "store_commit",
            "acceptance_append",
            "acceptance_marker",
            "enqueue",
            "acknowledge",
            "client_request",
            "replay",
            "acknowledge"
        ],
        "{trace}"
    );
    fx.gate.release();
    listener.shutdown().await;
}

/// The same `messageId` with another body is the peer's mistake: JSON-RPC `InvalidParams` (-32602), never an `Internal`
/// error, and it mints no second task; the identical message is a replay of the first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_same_message_id_with_another_body_is_invalid_params() {
    let fx = Fixture::new(&Opts::default());
    let listener = fx
        .start(None, None)
        .await
        .map_err(|e| e.to_string())
        .unwrap();
    let token = fx.issuer.good(&fx.interface());
    let (status, body) = fx
        .call(
            "mira",
            Some(&token),
            None,
            "SendMessage",
            &send_params("conflict-1", true),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let first: Value = serde_json::from_str(&body).unwrap();
    let task_id = first["result"]["task"]["id"].as_str().unwrap().to_owned();

    let mut changed = send_params("conflict-1", true);
    changed["message"]["parts"][0]["text"] = json!("hello, changed");
    let (_, body) = fx
        .call("mira", Some(&token), None, "SendMessage", &changed)
        .await;
    let refused: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(refused["error"]["code"], -32602, "{body}");
    assert!(refused.get("result").is_none(), "{body}");

    let (_, body) = fx
        .call(
            "mira",
            Some(&token),
            None,
            "SendMessage",
            &send_params("conflict-1", true),
        )
        .await;
    let again: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(again["result"]["task"]["id"], task_id.as_str(), "{body}");
    fx.gate.release();
    listener.shutdown().await;
}

/// With a bound that cannot elapse during the test, two blocking sends hold both slots and a
/// third is refused typed; nothing is waited for by the clock.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_third_blocking_send_is_refused_while_two_hold_their_slots() {
    let fx = Arc::new(Fixture::new(&Opts {
        limits: "peer_blocking = 2\n",
        ..Opts::default()
    }));
    let listener = fx
        .start_waiting(Some(Duration::from_secs(3600)), None, None)
        .await
        .map_err(|e| e.to_string())
        .unwrap();
    let token = fx.issuer.good(&fx.interface());

    let mut blocked = Vec::new();
    for id in ["blocking-1", "blocking-2"] {
        let (fx, token) = (Arc::clone(&fx), token.clone());
        blocked.push(tokio::spawn(async move {
            let (status, body) = fx
                .call(
                    "mira",
                    Some(&token),
                    None,
                    "SendMessage",
                    &send_params(id, false),
                )
                .await;
            assert_eq!(status, 200, "{body}");
            serde_json::from_str::<Value>(&body).unwrap()
        }));
    }
    // A task exists only after its blocking slot was taken: two tasks mean two held slots.
    // (Liveness bound only.)
    let until = Instant::now() + WAIT;
    loop {
        let (_, body) = fx
            .call("mira", Some(&token), None, "ListTasks", &json!({}))
            .await;
        let reply: Value = serde_json::from_str(&body).unwrap();
        if reply["result"]["tasks"].as_array().map_or(0, Vec::len) >= 2 {
            break;
        }
        assert!(Instant::now() < until, "two sends never started: {body}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let (_, third) = fx
        .call(
            "mira",
            Some(&token),
            None,
            "SendMessage",
            &send_params("blocking-3", false),
        )
        .await;
    assert!(
        third.contains("-31002"),
        "a third blocking call is refused: {third}"
    );
    assert!(!third.contains("\"task\""), "{third}");
    assert_eq!(fx.rows(Some("a2a.send.blocking_bound")), 0);

    fx.gate.release();
    for handle in blocked {
        let reply = handle.await.unwrap();
        assert_eq!(
            reply["result"]["task"]["status"]["state"], "TASK_STATE_COMPLETED",
            "{reply}"
        );
    }
    listener.shutdown().await;
}

// ------------------------------------------------------------------- AC7 g

struct CountingFetcher {
    document: Vec<u8>,
    jwks: Vec<u8>,
    document_gets: AtomicUsize,
    jwks_gets: AtomicUsize,
}

impl maos_sso::discovery::Fetcher for CountingFetcher {
    fn get(&self, url: &str) -> Result<Vec<u8>, maos_sso::discovery::FetchError> {
        if url == format!("{ISSUER}/.well-known/openid-configuration") {
            self.document_gets.fetch_add(1, Ordering::SeqCst);
            Ok(self.document.clone())
        } else if url == format!("{ISSUER}/jwks.json") {
            self.jwks_gets.fetch_add(1, Ordering::SeqCst);
            Ok(self.jwks.clone())
        } else {
            Err(maos_sso::discovery::FetchError::Unavailable)
        }
    }
}

fn counting_fetcher(issuer: &Issuer) -> Arc<CountingFetcher> {
    Arc::new(CountingFetcher {
        document: json!({ "issuer": ISSUER, "jwks_uri": format!("{ISSUER}/jwks.json") })
            .to_string()
            .into_bytes(),
        jwks: issuer.jwks().into_bytes(),
        document_gets: AtomicUsize::new(0),
        jwks_gets: AtomicUsize::new(0),
    })
}

async fn hundred_random_kids(fx: &Fixture) {
    let interface = fx.interface();
    for i in 0..100 {
        let token = fx.issuer.token(
            &format!("random-kid-{i}-{}", unix_now()),
            &claims(ISSUER, SUBJECT, &interface, 600, None),
        );
        let (status, body) = fx
            .call("mira", Some(&token), None, "ListTasks", &json!({}))
            .await;
        assert_eq!(status, 401, "{i}: {body}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hundred_unknown_kids_cause_no_fetch_with_a_static_jwks() {
    let fx = Fixture::new(&Opts::default());
    let fetcher = counting_fetcher(&fx.issuer);
    let listener = fx
        .start(
            None,
            Some(DiscoveryParts {
                fetcher: fetcher.clone(),
                clock: Arc::new(maos_sso::discovery::MonotonicClock::new()),
            }),
        )
        .await
        .map_err(|e| e.to_string())
        .unwrap();
    hundred_random_kids(&fx).await;
    let (status, body) = fx
        .call(
            "mira",
            Some(&fx.issuer.good(&fx.interface())),
            None,
            "ListTasks",
            &json!({}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(fetcher.jwks_gets.load(Ordering::SeqCst), 0);
    assert_eq!(fetcher.document_gets.load(Ordering::SeqCst), 0);
    assert_eq!(count(&listener.counters().auth_bearer_refused), 100);
    listener.shutdown().await;
    fx.gate.release();
}

/// The discovering verifier's own fetch limiter bounds the fetches: a hundred unknown `kid`s
/// do not become a hundred fetches. The fetcher is the verifier's injected seam, so the
/// outbound policy is never touched.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hundred_unknown_kids_cause_a_bounded_number_of_fetches_with_discovery() {
    let fx = Fixture::new(&Opts {
        static_jwks: false,
        ..Opts::default()
    });
    let fetcher = counting_fetcher(&fx.issuer);
    let listener = fx
        .start(
            None,
            Some(DiscoveryParts {
                fetcher: fetcher.clone(),
                clock: Arc::new(maos_sso::discovery::MonotonicClock::new()),
            }),
        )
        .await
        .map_err(|e| e.to_string())
        .unwrap();
    let good = fx.issuer.good(&fx.interface());
    let (status, body) = fx
        .call("mira", Some(&good), None, "ListTasks", &json!({}))
        .await;
    assert_eq!(status, 200, "the discovered key verifies: {body}");
    hundred_random_kids(&fx).await;
    let (status, body) = fx
        .call("mira", Some(&good), None, "ListTasks", &json!({}))
        .await;
    assert_eq!(status, 200, "{body}");
    let gets = fetcher.jwks_gets.load(Ordering::SeqCst);
    assert!(
        (1..=2).contains(&gets),
        "100 unknown kids caused {gets} key fetches; the limiter allows at most one refresh"
    );
    listener.shutdown().await;
    fx.gate.release();
}

// ------------------------------------------------------------------- F7

#[test]
fn the_refusal_line_carries_counts_only() {
    let counts = AuthRefusalCounts {
        no_credential: 1,
        refused_certificate: 2,
        refused_bearer: 3,
        identity_not_admitted: 4,
        rate_limited: 5,
        door_credential: 6,
    };
    assert_eq!(
        counts.line(),
        "maos: a2a auth refusals: no_credential=1 refused_certificate=2 refused_bearer=3 \
         identity_not_admitted=4 rate_limited=5 door_credential=6"
    );
}

#[test]
fn the_refusal_report_is_rate_limited_and_only_for_new_refusals() {
    let base = Instant::now();
    let mut reporter = RefusalReporter::default();
    let none = AuthRefusalCounts::default();
    let one = AuthRefusalCounts {
        refused_bearer: 1,
        ..none
    };
    let two = AuthRefusalCounts {
        refused_bearer: 2,
        ..none
    };
    assert_eq!(
        reporter.poll(base, none),
        None,
        "nothing refused, nothing said"
    );
    assert_eq!(
        reporter.poll(base, one),
        Some(one.line()),
        "the first goes out at once"
    );
    assert_eq!(
        reporter.poll(base + REFUSAL_REPORT_INTERVAL / 2, two),
        None,
        "at most one line per interval"
    );
    assert_eq!(
        reporter.poll(base + REFUSAL_REPORT_INTERVAL, two),
        Some(two.line()),
        "the next interval reports the new totals"
    );
    assert_eq!(
        reporter.poll(base + REFUSAL_REPORT_INTERVAL * 3, two),
        None,
        "unchanged counts are not repeated"
    );
    assert_eq!(REFUSAL_REPORT_INTERVAL, Duration::from_secs(30));
}

#[test]
fn the_door_audience_comparison_is_pure() {
    use maos_bin::host_a2a::refuse_door_audience as check;
    assert!(check(None, None).is_ok());
    assert!(
        check(None, Some("https://a.example")).is_ok(),
        "no configured audience, no change"
    );
    assert!(check(Some("https://a.example"), None).is_ok());
    assert!(check(Some("https://a.example/a2a"), Some("https://door.example")).is_ok());
    let error = check(Some("https://a.example"), Some("https://a.example")).unwrap_err();
    assert_eq!(error.kind, HostConfigKind::A2a);
    assert!(check(Some("https://a.example"), Some("https://a.example/")).is_err());
    assert!(check(Some("https://a.example/"), Some(" https://a.example ")).is_err());
}

/// The served card verifies under `key` (the card key is unauthenticated, public material).
async fn served_card_verifies(key: TrustedKey, fx: &Fixture) {
    let (status, body) = raw(
        fx.addr(),
        &fx.server,
        None,
        request("GET", "/.well-known/agent-card.json", None, ""),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    maos_a2a_http::verify_card_json(body.as_bytes(), &[key]).expect("card signed by the key");
}

// ------------------------------------------------------------------ outside words (story 39.2)

const NEEDS_OPERATOR: &str = "urn:maos:a2a:ext:needs-operator:v1";

impl Fixture {
    /// One call as `acme`, activating `extension`; the JSON-RPC answer.
    async fn ask(&self, method: &str, params: &Value, extension: Option<&str>) -> Value {
        let mut bytes = request(
            "POST",
            "/a2a/mira",
            Some(&self.issuer.token(
                &self.issuer.kid,
                &claims(ISSUER, SUBJECT, &self.interface(), 600, None),
            )),
            &rpc_body(1, method, params),
        );
        if let Some(extension) = extension {
            let at = bytes
                .windows(16)
                .position(|window| window == b"Content-Length: ")
                .expect("a length header");
            bytes.splice(
                at..at,
                format!("A2A-Extensions: {extension}\r\n").into_bytes(),
            );
        }
        let (status, body) = raw(self.addr(), &self.server, None, bytes).await;
        assert_eq!(status, 200, "{body}");
        serde_json::from_str(&body).unwrap()
    }
}

fn state(task: &Value) -> &str {
    task["status"]["state"].as_str().unwrap()
}

fn phrase(task: &Value) -> &str {
    task["status"]["message"]["parts"][0]["text"]
        .as_str()
        .unwrap()
}

/// A halted turn reads as needing the operator; a reply and a cancel change nothing; the metadata is served only when
/// activated; the operator's decision makes the word terminal, and it then never changes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_halted_task_needs_the_operator_and_its_terminal_word_is_settled() {
    let fx = Fixture::new(&Opts::default());
    let listener = fx.start(None, None).await.expect("start");
    *fx.host.halt.lock().unwrap() = Some("halt-canary".to_owned());
    *fx.host.pending.lock().unwrap() = true;
    fx.gate.release();

    let sent = fx
        .ask("SendMessage", &send_params("m-1", false), None)
        .await;
    let task = &sent["result"]["task"];
    assert_eq!(state(task), "TASK_STATE_INPUT_REQUIRED", "{sent}");
    assert_eq!(
        phrase(task),
        "held for a decision by the Host's operator; a reply cannot release it"
    );
    assert!(
        task["metadata"][NEEDS_OPERATOR].is_null(),
        "not activated: {task}"
    );
    assert!(!sent.to_string().contains("halt-canary"), "{sent}");
    let id = task["id"].as_str().unwrap().to_owned();

    let described = fx
        .ask("GetTask", &json!({ "id": id }), Some(NEEDS_OPERATOR))
        .await;
    assert_eq!(
        described["result"]["metadata"][NEEDS_OPERATOR],
        json!({ "kind": "halt", "resolver": "operator", "callerInput": "not_accepted",
                "heldSince": "1970-01-01T00:00:03.000Z" })
    );

    let reply = json!({ "message": { "messageId": "m-2", "taskId": id, "role": "ROLE_USER",
                                     "parts": [{ "text": "go on" }] } });
    let refused = fx.ask("SendMessage", &reply, None).await;
    assert_eq!(refused["error"]["code"], -32004);
    assert_eq!(
        refused["error"]["message"],
        "this task is held for the Host's operator; a reply cannot release it"
    );
    assert_eq!(
        fx.ask("CancelTask", &json!({ "id": id }), None).await["error"]["code"],
        -32002
    );
    let listed = fx
        .ask(
            "ListTasks",
            &json!({ "status": "TASK_STATE_INPUT_REQUIRED" }),
            None,
        )
        .await;
    assert_eq!(
        listed["result"]["totalSize"], 1,
        "the filter reads the word: {listed}"
    );

    // A history that cannot be read is an error, never a word.
    *fx.host.decision.lock().unwrap() = Err(());
    let unreadable = fx.ask("GetTask", &json!({ "id": id }), None).await;
    assert_eq!(unreadable["error"]["code"], -32603, "{unreadable}");

    // The durable decision wins over a registry that still holds the halt pending; while the word cannot be settled
    // it is not told.
    *fx.host.decision.lock().unwrap() = Ok(Some("terminated"));
    let store =
        rusqlite::Connection::open(fx.dir.path().join("tasks").join(maos_task_store::DB_FILE))
            .unwrap();
    store
        .execute_batch(
            "CREATE TRIGGER word_down BEFORE INSERT ON task_outside_word BEGIN SELECT RAISE(ABORT, 'down'); END;",
        )
        .unwrap();
    let unsettled = fx.ask("GetTask", &json!({ "id": id }), None).await;
    assert_eq!(unsettled["error"]["code"], -32603, "{unsettled}");
    store.execute_batch("DROP TRIGGER word_down;").unwrap();
    let ended = fx
        .ask("GetTask", &json!({ "id": id }), Some(NEEDS_OPERATOR))
        .await;
    assert_eq!(state(&ended["result"]), "TASK_STATE_FAILED");
    assert_eq!(
        phrase(&ended["result"]),
        "the operator accepted the halt as final"
    );
    assert_eq!(
        ended["result"]["metadata"][NEEDS_OPERATOR]["reason"],
        "halt_accepted"
    );

    // Settled: another history and a halt carried back do not change what was told.
    *fx.host.decision.lock().unwrap() = Ok(Some("resumed"));
    let again = fx.ask("GetTask", &json!({ "id": id }), None).await;
    assert_eq!(
        phrase(&again["result"]),
        "the operator accepted the halt as final"
    );
    listener.shutdown().await;
}

/// A held Spirit: its running task needs the operator, the task queued behind it says it is blocked, and a blocking
/// send answers although no task ended.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_blocking_send_answers_when_a_hold_is_raised_under_it() {
    let fx = Arc::new(Fixture::new(&Opts::default()));
    let listener = fx.start(None, None).await.expect("start");
    let waiting = {
        let fx = Arc::clone(&fx);
        tokio::spawn(async move {
            fx.ask("SendMessage", &send_params("m-1", false), None)
                .await
        })
    };
    let until = Instant::now() + WAIT;
    while fx.gate.runs.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < until, "the turn never started");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    fx.host.approval_open.store(true, Ordering::SeqCst);
    // The hold wakes nobody: the send finds it at its next recheck (250 ms), long before the blocking bound (60 s).
    let held = tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .expect("answered at a recheck")
        .unwrap();
    assert_eq!(
        state(&held["result"]["task"]),
        "TASK_STATE_INPUT_REQUIRED",
        "{held}"
    );

    let queued = fx
        .ask(
            "SendMessage",
            &send_params("m-2", false),
            Some(NEEDS_OPERATOR),
        )
        .await;
    let task = &queued["result"]["task"];
    assert_eq!(state(task), "TASK_STATE_SUBMITTED", "{queued}");
    assert_eq!(task["metadata"][NEEDS_OPERATOR]["blockedBy"], "approval");
    assert!(task["metadata"][NEEDS_OPERATOR]["kind"].is_null());
    fx.gate.release();
    listener.shutdown().await;
}

/// An open halt is told only where it makes the task wait. While the Spirit takes work, a caller is told that its task
/// runs, and its blocking send waits for the answer. A task queued at a paused Spirit is told the halt. A halt that
/// holds nothing never hides an open approval.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_halt_is_told_only_where_the_task_waits() {
    let fx = Arc::new(Fixture::new(&Opts::default()));
    let listener = fx.start(None, None).await.expect("start");
    fx.ask("SendMessage", &send_params("m-1", true), None).await;
    let until = Instant::now() + WAIT;
    while fx.gate.runs.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < until, "the turn never started");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    fx.ask("SendMessage", &send_params("m-2", true), None).await;
    // The word of the running task and of the one queued behind it, each with what it is said to wait for.
    let told = || async {
        let listed = fx.ask("ListTasks", &json!({}), Some(NEEDS_OPERATOR)).await;
        let mut words: Vec<(String, Value, Value)> = listed["result"]["tasks"]
            .as_array()
            .unwrap_or_else(|| panic!("{listed}"))
            .iter()
            .map(|task| {
                let described = &task["metadata"][NEEDS_OPERATOR];
                (
                    state(task).to_owned(),
                    described["kind"].clone(),
                    described["blockedBy"].clone(),
                )
            })
            .collect();
        words.sort_by(|a, b| b.0.cmp(&a.0));
        words
    };
    let none = Value::Null;
    let running = ("TASK_STATE_WORKING".to_owned(), none.clone(), none.clone());
    let queued = |blocked: &Value| {
        (
            "TASK_STATE_SUBMITTED".to_owned(),
            none.clone(),
            blocked.clone(),
        )
    };

    fx.host.halt_open.store(true, Ordering::SeqCst);
    assert_eq!(told().await, [running.clone(), queued(&none)]);

    fx.host.paused.store(true, Ordering::SeqCst);
    assert_eq!(told().await, [running, queued(&json!("halt"))]);
    fx.host.paused.store(false, Ordering::SeqCst);

    fx.host.approval_open.store(true, Ordering::SeqCst);
    assert_eq!(told().await[0], queued(&json!("approval")));
    fx.host.approval_open.store(false, Ordering::SeqCst);

    // The same message again, now waiting for its answer: two rechecks (250 ms each) find no hold.
    let waiting = {
        let fx = Arc::clone(&fx);
        tokio::spawn(async move {
            fx.ask("SendMessage", &send_params("m-1", false), None)
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(!waiting.is_finished(), "a halt that holds nothing ended it");
    fx.gate.release();
    let served = tokio::time::timeout(WAIT, waiting).await.unwrap().unwrap();
    assert_eq!(
        state(&served["result"]["task"]),
        "TASK_STATE_COMPLETED",
        "{served}"
    );
    listener.shutdown().await;
}

/// No word is told before boot recovery and the halt carry-over, which ends with `boot_complete`: the face does not
/// bind.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_face_is_not_bound_before_recovery() {
    let mut fx = Fixture::new(&Opts::default());
    std::fs::create_dir(fx.dir.path().join("unrecovered")).unwrap();
    fx.tasks = DirectedTasks::new(
        Arc::clone(&fx.host) as Arc<dyn TaskHost>,
        task_store_kit::task_store_state_traced(&fx.dir.path().join("unrecovered"), None),
        TaskLimits::default(),
    );
    fx.tasks.register(
        "mira-spirit",
        Arc::new(GatedRunner(Arc::clone(&fx.gate), Arc::clone(&fx.log))),
    );
    for recovered in [false, true] {
        if recovered {
            fx.tasks.recover(&Default::default(), false).unwrap();
        }
        let refused = fx.start(None, None).await.err().expect("refused");
        assert!(refused.detail.contains("recovery"), "{}", refused.detail);
    }
    fx.tasks.boot_complete(false);
    fx.start(None, None).await.expect("start").shutdown().await;
}

/// Every start journals what it signed each card with, before it serves one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_start_journals_the_card_it_signed() {
    let fx = Fixture::new(&Opts::default());
    let listener = fx.start(None, None).await.expect("start");
    listener.shutdown().await;
    let conn = rusqlite::Connection::open(&fx.log_path).unwrap();
    let mut query = conn
        .prepare("SELECT payload_redacted FROM transparency_log WHERE intent = 'a2a.card_key'")
        .unwrap();
    let rows: Vec<Value> = query
        .query_map([], |row| row.get::<_, Vec<u8>>(0))
        .unwrap()
        .map(|bytes| serde_json::from_slice(&bytes.unwrap()).unwrap())
        .collect();
    assert_eq!(rows.len(), 1, "one served alias, one row: {rows:?}");
    assert_eq!(rows[0]["alias"], "mira");
    assert!(rows[0]["epoch"].as_u64().unwrap() > 0);
    assert_eq!(rows[0]["kids"].as_array().unwrap().len(), 1);
    // The log redacts a run of hex as a possible token: the digest must be readable.
    let digest = rows[0]["card_sha256"].as_str().unwrap();
    assert_eq!(digest.len(), 43, "{digest}");
    assert!(!digest.contains("REDACTED"), "{digest}");

    // With a staged key the row names both, and its epoch and digest are the served card's.
    let staged = maos_bin::a2a_card_issue::stage(&fx.key_dir()).unwrap();
    let listener = fx.start(None, None).await.expect("start");
    let (_, body) = raw(
        fx.addr(),
        &fx.server,
        None,
        request("GET", "/.well-known/agent-card.json", None, ""),
    )
    .await;
    listener.shutdown().await;
    let card: Value = serde_json::from_str(&body).unwrap();
    let last: Vec<u8> = conn
        .query_row(
            "SELECT payload_redacted FROM transparency_log WHERE intent = 'a2a.card_key' \
             ORDER BY rowid DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let last: Value = serde_json::from_slice(&last).unwrap();
    assert_eq!(last["kids"], json!([rows[0]["kids"][0], staged]));
    let extensions = card["capabilities"]["extensions"].as_array().unwrap();
    let epoch = extensions
        .iter()
        .find_map(|entry| entry["params"].get("epoch"))
        .unwrap();
    assert_eq!(&last["epoch"], epoch);
    assert!(last["epoch"].as_u64() > rows[0]["epoch"].as_u64());
    let signed = maos_a2a_http::signing_payload(&card).unwrap();
    let digest = ring::digest::digest(&ring::digest::SHA256, &signed);
    assert_eq!(last["card_sha256"], b64(digest.as_ref()).as_str());
}

/// Story 39.6 — the frozen `door_assertion_header_a2a`: the operator door's credential header is refused by name,
/// before any credential of this face is read, and counted without a row.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_door_assertion_header_is_refused_by_name_and_counted() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../maos-eval/fixtures/reach-v1");
    let read = |name: &str| -> Value {
        serde_json::from_slice(&std::fs::read(dir.join(name)).unwrap()).unwrap()
    };
    let case = read("authority/door_assertion_header_a2a.json");
    let expected = read("expected/authority/door_assertion_header_a2a.json");
    let fx = Fixture::new(&Opts::default());
    let listener = fx.start(None, None).await.expect("start");
    let wire = &case["request"];
    let mut request = format!(
        "{} {} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: 0\r\nAuthorization: Bearer {}\r\n",
        wire["method"].as_str().unwrap(),
        wire["path"].as_str().unwrap(),
        fx.issuer.good(&fx.interface()),
    );
    for (name, value) in wire["headers"].as_object().unwrap() {
        request.push_str(&format!("{name}: {}\r\n", value.as_str().unwrap()));
    }
    request.push_str("\r\n");
    let (status, answer) = raw(fx.addr(), &fx.server, None, request.into_bytes()).await;
    assert_eq!(
        u64::from(status),
        expected["status"].as_u64().unwrap(),
        "{answer}"
    );
    assert!(answer.contains("door_credential_on_reach_face"), "{answer}");
    let counters = listener.counters();
    assert_eq!(Counters::get(&counters.door_credential_refused), 1);
    listener.shutdown().await;
}
