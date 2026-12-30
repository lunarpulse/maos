#![cfg(feature = "network")]
#![forbid(unsafe_code)]

//! Story 23.9 slice S4 (bin layer) — the witnesses of the Butler MCP execution redesign that
//! drive the production `maos_bin::butler_lanes` types: AC-N2, N2b, N3c, N4 (lease leg), N5
//! (integration), N6b, N6d, and the N7 branch table, race and crash legs through `door_pick`.
//!
//! What is production and what is scripted (stated, not hidden):
//!
//! * PRODUCTION: `LaneTable`/`Lane` (worker threads, lease, state), `LiveButlerMcpPort`
//!   (waiter, terminal protocol, helper append), `door_pick` (D1..D6), `butler_spirit_obj`, the
//!   real `HookDispatcher`, real `FiringScope`/`try_transition`/`replace_runtime`, the real
//!   `McpClientAdapter` (`call`, `call_write`), the real `maos-mcp` scoped client over a real
//!   `StreamableHttpTransport`, the real capability registry (Ring crypto, real mint through
//!   `issue_governed_mcp_capability`) and a FILE-backed Transparency Log.
//! * SCRIPTED (labelled control where it matters): the I/O ports handed to the scoped client
//!   (`LaneHooks::scoped_io`, a `Fake` that runs `check_write`/`begin_write` like the real
//!   scoped port), the Butler acceptance record (an in-memory principal port), and the
//!   bodies the crash witnesses replace (`LaneHooks::write_body`; marked `SCRIPTED BODY`).
//!   The late-resolver witness (`n3c_*_late_scoped_resolver_*`) uses NO scripted I/O: the real
//!   `ScopedResolver`, the real `PolicedIo` and the real timed HTTP dial a loopback listener.
//! * Audit failures are real: a second SQLite connection installs a trigger that refuses one
//!   row kind (`#intent`, `#not_dispatched`, the success row) or holds the write lock (a
//!   barrier inside an append).
//!
//! Every wait is a bounded barrier or a bounded poll; nothing asserts elapsed time. The
//! `Graces` are inputs (short where the worker is parked on purpose, long where it must answer).
//!
//! Run: `cargo test -p maos-bin --test butler_mcp_execution_23_9`

use std::collections::{BTreeMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use butler::{
    Butler, ButlerMcpError, ButlerMcpPort as _, ButlerSeam, FiringHandle, UnscopedFiring,
};
use maos_bin::bounded_resolver::BoundedResolver;
use maos_bin::butler_lanes::{
    butler_spirit_obj, door_pick, Graces, LaneHooks, LaneRefused, LaneState, LaneTable,
    LiveButlerMcpPort, PickReply, ReadBody, ServerEndpoint, WriteBody,
};
use maos_bin::mcp_oauth::ServerPolicy;
use maos_domain::invariants::i1::{Scope, TokenId};
use maos_domain::invariants::i3::FrameOrigin;
use maos_domain::invariants::i9::SandboxTier;
use maos_domain::outbound::OutboundPolicy;
use maos_domain::ports::io_subsystem::{HttpExchange, IoError, IoSubsystemPort};
use maos_domain::ports::mcp::{
    CallId, CallScope, Channel, ClaimStage, IntentState, McpCallResponse, McpError,
    NotDispatchedReason, SocketCloser, TerminalKind, WritePermit,
};
use maos_kernel_core::api::RingCryptoProvider;
use maos_kernel_core::capability::cap_audit::{self, CapAuditEvent};
use maos_kernel_core::capability::cap_policy::{
    decision::TrustTier, ManifestCapabilityScope, PolicyTable, PolicyTableInner,
};
use maos_kernel_core::capability::cap_quota::{CapQuotaTracker, IssuanceQuota};
use maos_kernel_core::capability::cap_tokens::{init_monotonic_base, Ed25519SigningKey};
use maos_kernel_core::capability::{CapabilityRegistryAdapter, WorkingMemoryStore};
use maos_kernel_core::iac::TransparencyLogAdapter;
use maos_kernel_core::scheduler::control_block::{
    make_spirit_obj, AnySpiritObj, ScbLifecycleState as S, SpiritControlBlock, SpiritManifestBundle,
};
use maos_kernel_core::scheduler::{HookDispatcher, HookOutcome};
use maos_kernel_core::security::manifest::{LifecycleSection, SchedulingSection};
use maos_kernel_core::telemetry::iac_rt::IacRtMetrics;
use maos_kernel_core::telemetry::TelemetryStreamAdapter;
use maos_mcp::transport::streamable_http::StreamableHttpTransport;
use maos_mcp::transport::McpTransport;
use maos_mcp::{McpClient, McpClientImpl, McpServerEntry, PreparedWrite, ScopedIo};
use maos_spirit_sdk::principal::PrincipalMemoryPort;
use serde_json::{json, Value};

const PID: u32 = 7;
const NONCE: u64 = 0x23_09;
const WAIT: Duration = Duration::from_secs(30);
const LINEAR_ROW: &str = "mcp:linear/create_issue";
const CREATED: &str = r#"{"jsonrpc":"2.0","id":1,"result":{"name":"create_issue","identifier":"LIN-1","content":[{"type":"text","text":"created"}]}}"#;
const ISSUER: &str = "https://as.test";
const TOKEN_URL: &str = "https://as.test/token";

// ================================================================= bounded waits

fn until(what: &str, mut cond: impl FnMut() -> bool) {
    let end = Instant::now() + WAIT;
    while !cond() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(1));
    }
}

async fn until_async(what: &str, mut cond: impl FnMut() -> bool) {
    let end = Instant::now() + WAIT;
    while !cond() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        tokio::task::yield_now().await;
        thread::sleep(Duration::from_millis(1));
    }
}

/// A reply received from a thread, bounded.
struct Handle<T>(mpsc::Receiver<T>);

impl<T: Send + 'static> Handle<T> {
    fn spawn(f: impl FnOnce() -> T + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(f());
        });
        Self(rx)
    }

    fn wait(self) -> T {
        self.0.recv_timeout(WAIT).expect("the thread answered")
    }
}

// ============================================================ gates (barriers)

#[derive(Default)]
struct GateState {
    arrived: usize,
    released: bool,
    closed: HashSet<u64>,
}

/// A barrier: parked callers wait until `release()` (an interruptible one also ends when its
/// scope closes the registered socket).
#[derive(Default)]
struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}

struct GateCloser {
    gate: Arc<Gate>,
    id: u64,
}

impl SocketCloser for GateCloser {
    fn close(&mut self) {
        let mut state = self.gate.state.lock().unwrap();
        state.closed.insert(self.id);
        self.gate.changed.notify_all();
    }
}

impl Gate {
    fn park(gate: &Arc<Gate>, scope: &CallScope, interruptible: bool) -> Result<(), IoError> {
        let registration = if interruptible {
            // Registered before the gate lock is taken: a cancelled scope closes it at once
            // and the closer takes the gate lock.
            Some(
                scope
                    .register_socket(Box::new(GateCloser {
                        gate: Arc::clone(gate),
                        id: scope.id(),
                    }))
                    .map_err(|_| IoError::Transport("cancelled".into()))?,
            )
        } else {
            None
        };
        let mut state = gate.state.lock().unwrap();
        state.arrived += 1;
        gate.changed.notify_all();
        let end = Instant::now() + WAIT;
        loop {
            if state.closed.contains(&scope.id()) {
                return Err(IoError::Transport("closed".into()));
            }
            if state.released {
                break;
            }
            let left = end.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "a parked exchange was never released");
            state = gate.changed.wait_timeout(state, left).unwrap().0;
        }
        drop(state);
        drop(registration);
        Ok(())
    }

    /// A worker parked at the production hook (no scope, uninterruptible).
    fn park_worker(&self) {
        let mut state = self.state.lock().unwrap();
        state.arrived += 1;
        self.changed.notify_all();
        let end = Instant::now() + WAIT;
        while !state.released {
            let left = end.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "a parked worker was never released");
            state = self.changed.wait_timeout(state, left).unwrap().0;
        }
    }

    fn arrived(&self) -> usize {
        self.state.lock().unwrap().arrived
    }

    fn wait_arrived(&self, count: usize) {
        until("a parked caller", || self.arrived() >= count);
    }

    fn release(&self) {
        let mut state = self.state.lock().unwrap();
        state.released = true;
        self.changed.notify_all();
    }

    fn closed(&self, id: u64) -> bool {
        self.state.lock().unwrap().closed.contains(&id)
    }

    /// Releases on drop, so a failed assertion never leaves a worker (and the runtime that
    /// joins it) parked.
    fn guard(gate: &Arc<Gate>) -> Releasing {
        Releasing(Arc::clone(gate))
    }
}

struct Releasing(Arc<Gate>);

impl Drop for Releasing {
    fn drop(&mut self) {
        self.0.release();
    }
}

// ======================================================== the scripted server

#[derive(Clone)]
enum Reply {
    Json(u16, String),
    /// The request reached the server, the connection failed after it (post-marker).
    Fail,
    /// The connect failed before the marker (nothing was sent).
    ConnectFail,
}

#[derive(Clone, Copy, PartialEq)]
enum Probe {
    Ok,
    NotFound,
    Down,
}

/// One-shot holds of the server: consumed by the first matching arrival.
#[derive(Clone, Copy, PartialEq)]
enum Hold {
    Never,
    /// The token exchange parks; its scope's cancel closes the socket.
    Token,
    /// A `tools/call` parks AFTER the marker; its scope's cancel closes the socket.
    CallInterruptible,
    /// A `tools/call` parks AFTER the marker and ignores the cancel (a hung peer).
    CallHungAfterMarker,
    /// A `tools/call` parks BEFORE the marker and ignores the cancel (a hung connect).
    CallHungBeforeMarker,
}

#[derive(Clone)]
struct Cfg {
    oauth: bool,
    list: Probe,
    ping: Probe,
    call: Reply,
    read: Value,
}

impl Cfg {
    fn new(oauth: bool) -> Self {
        Self {
            oauth,
            list: Probe::Ok,
            ping: Probe::Ok,
            call: Reply::Json(200, CREATED.into()),
            read: json!([]),
        }
    }
}

#[derive(Clone, Debug)]
struct Seen {
    scope: u64,
    channel: Channel,
    url: String,
    get: bool,
    body: String,
    auth: Option<String>,
    thread: ThreadId,
}

impl Seen {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }

    fn method(&self) -> String {
        self.json()["method"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    fn tool(&self) -> String {
        self.json()["params"]["name"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    fn is_call(&self) -> bool {
        !self.get && self.method() == "tools/call"
    }

    fn is_create_issue(&self) -> bool {
        self.is_call() && self.tool() == "create_issue"
    }
}

struct Server {
    name: &'static str,
    resource: String,
    cfg: Mutex<Cfg>,
    log: Mutex<Vec<Seen>>,
    valid: Mutex<HashSet<String>>,
    mints: AtomicUsize,
    hold: Mutex<Hold>,
    gate: Arc<Gate>,
    /// Runs on the serving thread after the marker and before the answer of a `tools/call`.
    on_call: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

fn answer(status: u16, body: &str, header: Option<String>) -> HttpExchange {
    HttpExchange {
        status,
        body: body.as_bytes().to_vec(),
        header,
    }
}

impl Server {
    fn new(name: &'static str, cfg: Cfg) -> Arc<Server> {
        Arc::new(Server {
            name,
            resource: format!("https://{name}.test/mcp"),
            cfg: Mutex::new(cfg),
            log: Mutex::new(Vec::new()),
            valid: Mutex::new(HashSet::new()),
            mints: AtomicUsize::new(0),
            hold: Mutex::new(Hold::Never),
            gate: Arc::new(Gate::default()),
            on_call: Mutex::new(None),
        })
    }

    fn set(&self, change: impl FnOnce(&mut Cfg)) {
        change(&mut self.cfg.lock().unwrap());
    }

    fn cfg(&self) -> Cfg {
        self.cfg.lock().unwrap().clone()
    }

    fn set_hold(&self, hold: Hold) {
        *self.hold.lock().unwrap() = hold;
    }

    fn log(&self) -> Vec<Seen> {
        self.log.lock().unwrap().clone()
    }

    /// Every request the server received, for any method.
    fn requests(&self) -> usize {
        self.log().len()
    }

    /// Requests carrying a `tools/call` of the write tool: "create_issue-bodied" requests.
    fn create_issues(&self) -> usize {
        self.log()
            .iter()
            .filter(|seen| seen.is_create_issue())
            .count()
    }

    /// `tools/call` requests of any tool.
    fn calls(&self) -> usize {
        self.log().iter().filter(|seen| seen.is_call()).count()
    }

    fn mints(&self) -> usize {
        self.mints.load(Ordering::SeqCst)
    }

    fn call_threads(&self) -> Vec<ThreadId> {
        self.log()
            .iter()
            .filter(|seen| seen.is_call())
            .map(|seen| seen.thread)
            .collect()
    }

    fn challenge(&self) -> String {
        format!(
            "Bearer resource_metadata=\"https://{}.test/.well-known/oauth-protected-resource/mcp\"",
            self.name
        )
    }

    fn take_hold(&self, call: bool) -> Option<Hold> {
        let mut hold = self.hold.lock().unwrap();
        let matches = if call {
            matches!(
                *hold,
                Hold::CallInterruptible | Hold::CallHungAfterMarker | Hold::CallHungBeforeMarker
            )
        } else {
            *hold == Hold::Token
        };
        matches.then(|| std::mem::replace(&mut *hold, Hold::Never))
    }

    fn serve_get(&self, seen: &Seen) -> Result<Vec<u8>, IoError> {
        if seen.url.contains("oauth-protected-resource") {
            Ok(
                json!({"resource": self.resource, "authorization_servers": [ISSUER]})
                    .to_string()
                    .into_bytes(),
            )
        } else if seen.url.contains("oauth-authorization-server") {
            Ok(json!({
                "issuer": ISSUER,
                "token_endpoint": TOKEN_URL,
                "token_endpoint_auth_methods_supported": ["client_secret_basic"],
            })
            .to_string()
            .into_bytes())
        } else {
            Err(IoError::Transport("status 404".into()))
        }
    }

    fn serve_post(&self, seen: &Seen, response_header: &str) -> HttpExchange {
        let cfg = self.cfg();
        if seen.url == TOKEN_URL {
            let number = self.mints.fetch_add(1, Ordering::SeqCst) + 1;
            let token = format!("tok-{number}");
            self.valid.lock().unwrap().insert(token.clone());
            return answer(
                200,
                &json!({"access_token": token, "token_type": "Bearer", "expires_in": 3600})
                    .to_string(),
                None,
            );
        }
        let request = seen.json();
        let method = request["method"].as_str().unwrap_or_default().to_owned();
        let id = request["id"].clone();
        if cfg.oauth {
            let accepted = seen
                .auth
                .as_deref()
                .and_then(|value| value.strip_prefix("Bearer "))
                .is_some_and(|token| self.valid.lock().unwrap().contains(token));
            if !accepted {
                return answer(
                    401,
                    "",
                    (response_header == "WWW-Authenticate").then(|| self.challenge()),
                );
            }
        }
        let result =
            |value: Value| json!({"jsonrpc": "2.0", "id": id, "result": value}).to_string();
        let probe = |mode: Probe| match mode {
            Probe::Ok => answer(200, &result(json!({})), None),
            Probe::NotFound => answer(
                200,
                &json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "no"}})
                    .to_string(),
                None,
            ),
            Probe::Down => answer(500, "", None),
        };
        match method.as_str() {
            "initialize" => answer(
                200,
                &result(json!({"protocolVersion": "2025-11-25", "capabilities": {}})),
                (response_header == "Mcp-Session-Id").then(|| "sess-1".to_owned()),
            ),
            "notifications/initialized" => answer(202, "", None),
            "tools/list" => probe(cfg.list),
            "ping" => probe(cfg.ping),
            "tools/call" if seen.tool() == "create_issue" => match cfg.call {
                Reply::Json(status, body) => answer(status, &body, None),
                Reply::Fail | Reply::ConnectFail => {
                    unreachable!("a failed call is decided before it is served")
                }
            },
            "tools/call" => answer(200, &result(cfg.read), None),
            _ => answer(404, "", None),
        }
    }
}

/// The scoped port of one call: the real contract (`check_write`, then `begin_write`, then the
/// request), so the may-send marker is set exactly when a permit is armed and a resource
/// request is attempted.
struct Port {
    fake: Arc<Server>,
    scope: CallScope,
    channel: Channel,
}

impl Port {
    fn enter(
        &self,
        get: bool,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
    ) -> Result<Seen, IoError> {
        self.scope
            .check_write(self.channel)
            .map_err(|_| IoError::Transport("cancelled".into()))?;
        self.scope
            .begin_write(self.channel)
            .map_err(|_| IoError::Transport("cancelled".into()))?;
        let auth = headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("Authorization"))
            .map(|(_, value)| (*value).to_owned());
        let seen = Seen {
            scope: self.scope.id(),
            channel: self.channel,
            url: url.to_owned(),
            get,
            body: String::from_utf8_lossy(body).into_owned(),
            auth,
            thread: thread::current().id(),
        };
        self.fake.log.lock().unwrap().push(seen.clone());
        Ok(seen)
    }
}

impl IoSubsystemPort for Port {
    fn http_get(&self, url: &str) -> Result<Vec<u8>, IoError> {
        let seen = self.enter(true, url, b"", &[])?;
        self.fake.serve_get(&seen)
    }

    fn http_post(&self, _: &str, _: &[u8], _: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
        Err(IoError::Transport("unused".into()))
    }

    fn http_post_exchange(
        &self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
        response_header: &str,
    ) -> Result<HttpExchange, IoError> {
        let text = std::str::from_utf8(body).unwrap_or_default();
        let is_call = text.contains("\"tools/call\"");
        let is_create = is_call && text.contains("\"create_issue\"");
        let cfg = self.fake.cfg();
        let hold = if is_call {
            self.fake.take_hold(true)
        } else if url == TOKEN_URL {
            self.fake.take_hold(false)
        } else {
            None
        };
        if hold == Some(Hold::CallHungBeforeMarker) {
            Gate::park(&self.fake.gate, &self.scope, false)?;
        }
        if is_create && matches!(cfg.call, Reply::ConnectFail) {
            // Before any write attempt: the marker stays false.
            return Err(IoError::Transport("connect".into()));
        }
        let seen = self.enter(false, url, body, headers)?;
        if is_call {
            let hook = self.fake.on_call.lock().unwrap().clone();
            if let Some(hook) = hook {
                hook();
            }
        }
        if is_create && matches!(cfg.call, Reply::Fail) {
            return Err(IoError::Transport("reset after the request".into()));
        }
        match hold {
            Some(Hold::CallInterruptible | Hold::Token) => {
                Gate::park(&self.fake.gate, &self.scope, true)?;
            }
            Some(Hold::CallHungAfterMarker) => Gate::park(&self.fake.gate, &self.scope, false)?,
            _ => {}
        }
        Ok(self.fake.serve_post(&seen, response_header))
    }

    fn never_follows_redirects(&self) -> bool {
        true
    }
}

/// The unscoped port: a scoped call must never fall back to it.
struct Dead;

impl IoSubsystemPort for Dead {
    fn http_get(&self, _: &str) -> Result<Vec<u8>, IoError> {
        Err(IoError::Transport("the unscoped port was used".into()))
    }

    fn http_post(&self, _: &str, _: &[u8], _: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
        Err(IoError::Transport("the unscoped port was used".into()))
    }

    fn never_follows_redirects(&self) -> bool {
        true
    }
}

#[cfg(feature = "online-adapters")]
struct WallClock(Instant);

#[cfg(feature = "online-adapters")]
impl maos_mcp::oauth::Clock for WallClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}

/// The long-lived client of one server (era and token state live in it).
fn client_for(name: &'static str, url: &str, oauth: bool) -> McpClientImpl {
    let dead = maos_domain::outbound::fixture::policed(Dead);
    #[cfg(feature = "online-adapters")]
    let http = if oauth {
        let client = maos_mcp::oauth::OAuthClient::new(
            maos_mcp::oauth::OAuthConfig::new(
                url.into(),
                ISSUER.into(),
                "client-id".into(),
                "client-secret".into(),
            ),
            dead.clone(),
            Arc::new(WallClock(Instant::now())),
            Duration::from_secs(10),
        )
        .unwrap();
        StreamableHttpTransport::with_oauth(dead, client).unwrap()
    } else {
        StreamableHttpTransport::new(dead, url.into(), Some("static-bearer".into()))
    };
    #[cfg(not(feature = "online-adapters"))]
    let http = {
        assert!(
            !oauth,
            "an OAuth server needs the `online-adapters` feature"
        );
        StreamableHttpTransport::new(dead, url.into(), Some("static-bearer".into()))
    };
    let mut transports: BTreeMap<_, Arc<dyn McpTransport>> = BTreeMap::new();
    transports.insert(
        maos_domain::ports::mcp::McpTransportId::StreamableHttp,
        Arc::new(http),
    );
    let servers = BTreeMap::from([(
        name.to_owned(),
        McpServerEntry {
            name: name.into(),
            transport: maos_domain::ports::mcp::McpTransportId::StreamableHttp,
            fallback_transport: None,
        },
    )]);
    McpClientImpl::new(
        transports,
        maos_domain::ports::mcp::McpTransportId::StreamableHttp,
        servers,
    )
    .unwrap()
}

// ============================================================ the world (kernel)

#[derive(Debug, Clone, PartialEq)]
struct Row {
    intent: String,
    call_id: Option<String>,
    payload: Vec<u8>,
}

/// Capability registry (Ring crypto), file-backed Transparency Log and the audit receiver the
/// mint rows are counted from.
struct World {
    _dir: tempfile::TempDir,
    path: PathBuf,
    tl: Arc<TransparencyLogAdapter>,
    registry: Arc<CapabilityRegistryAdapter>,
    audit: Mutex<tokio::sync::mpsc::Receiver<CapAuditEvent>>,
    issued: Mutex<Vec<(TokenId, Scope)>>,
}

impl World {
    fn new(grant_linear: bool) -> Arc<World> {
        init_monotonic_base();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.db");
        let tl = Arc::new(TransparencyLogAdapter::open(&path, NONCE).unwrap());
        let policy = Arc::new(PolicyTable::new());
        let mut scopes = vec![
            Scope::McpCall {
                server: "calendar".into(),
                tool: "list_events".into(),
            },
            Scope::McpCall {
                server: "slack".into(),
                tool: "list_messages".into(),
            },
        ];
        if grant_linear {
            scopes.push(Scope::McpCall {
                server: "linear".into(),
                tool: "create_issue".into(),
            });
        }
        let mut inner = PolicyTableInner::default();
        inner.manifest_scopes.insert(
            PID,
            ManifestCapabilityScope {
                scopes,
                declared_tier: SandboxTier(0),
                trust_tier: TrustTier::Verified,
            },
        );
        policy.update(inner);
        let (tx, rx) = cap_audit::channel();
        let registry = Arc::new(CapabilityRegistryAdapter::new(
            Arc::new(RingCryptoProvider),
            Ed25519SigningKey::new([17; 32]),
            NONCE,
            policy,
            tx,
            CapQuotaTracker::with_quota(IssuanceQuota {
                budget_per_window: 100_000,
                window: Duration::from_secs(3600),
            }),
            Arc::new(WorkingMemoryStore::new()),
            Arc::new(TelemetryStreamAdapter::default()),
        ));
        Arc::new(World {
            _dir: dir,
            path,
            tl,
            registry,
            audit: Mutex::new(rx),
            issued: Mutex::new(Vec::new()),
        })
    }

    /// Capability issuances so far (the "mint rows").
    fn mints(&self) -> usize {
        self.drain();
        self.issued.lock().unwrap().len()
    }

    fn drain(&self) {
        let mut rx = self.audit.lock().unwrap();
        while let Ok(event) = rx.try_recv() {
            if let CapAuditEvent::Issue {
                token_id, scope, ..
            } = event
            {
                self.issued.lock().unwrap().push((token_id, scope));
            }
        }
    }

    /// The token most recently issued for `server`/`tool`.
    fn latest_token(&self, server: &str, tool: &str) -> Option<TokenId> {
        self.drain();
        self.issued
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(_, scope)| {
                matches!(scope, Scope::McpCall { server: s, tool: t } if s == server && t == tool)
            })
            .map(|(id, _)| *id)
    }

    fn connection(&self) -> rusqlite::Connection {
        let conn = rusqlite::Connection::open(&self.path).unwrap();
        conn.busy_timeout(WAIT).unwrap();
        conn
    }

    /// Every row in insertion order, read through its own connection (the adapter's mutex is
    /// never taken, so a read cannot wait behind a parked append).
    fn rows(&self) -> Vec<Row> {
        let conn = self.connection();
        let mut statement = conn
            .prepare(
                "SELECT intent, correlation_id, payload_redacted FROM transparency_log \
                 ORDER BY rowid",
            )
            .unwrap();
        statement
            .query_map([], |row| {
                Ok(Row {
                    intent: row.get(0)?,
                    call_id: row.get(1)?,
                    payload: row.get(2)?,
                })
            })
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn linear_rows(&self) -> Vec<Row> {
        self.rows()
            .into_iter()
            .filter(|row| row.intent.starts_with(LINEAR_ROW))
            .collect()
    }

    fn linear_intents(&self) -> Vec<String> {
        self.linear_rows()
            .into_iter()
            .map(|row| row.intent)
            .collect()
    }

    /// A trigger that refuses the insert of one row kind (a failing append).
    fn refuse_rows(&self, name: &str, condition: &str) {
        self.connection()
            .execute_batch(&format!(
                "CREATE TRIGGER {name} BEFORE INSERT ON transparency_log WHEN {condition} \
                 BEGIN SELECT RAISE(ABORT, 'refused'); END;"
            ))
            .unwrap();
    }

    fn refuse_intent(&self) {
        self.refuse_rows("no_intent", &format!("NEW.intent = '{LINEAR_ROW}#intent'"));
    }

    fn refuse_closing(&self) {
        self.refuse_rows(
            "no_closing",
            &format!("NEW.intent = '{LINEAR_ROW}#not_dispatched'"),
        );
    }

    fn refuse_success(&self) {
        self.refuse_rows("no_success", &format!("NEW.intent = '{LINEAR_ROW}'"));
    }
}

/// The write lock held from a second connection: an append blocks until `release()`.
struct WriteLock(rusqlite::Connection);

impl WriteLock {
    fn take(world: &World) -> Self {
        let conn = world.connection();
        conn.execute_batch("BEGIN IMMEDIATE;").unwrap();
        Self(conn)
    }

    fn release(self) {
        self.0.execute_batch("COMMIT;").unwrap();
    }
}

/// Reconciliation of the write rows of one id: one intent with one outcome reads as the
/// outcome, one intent alone or more than one intent reads as unknown.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Read {
    Outcome(String),
    Unknown,
}

fn reconcile(rows: &[Row]) -> BTreeMap<String, Read> {
    let mut groups: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for row in rows.iter().filter(|row| row.intent.starts_with(LINEAR_ROW)) {
        if let Some(id) = &row.call_id {
            groups.entry(id.clone()).or_default().push(&row.intent);
        }
    }
    groups
        .into_iter()
        .map(|(id, intents)| {
            let intent_rows = intents.iter().filter(|i| i.ends_with("#intent")).count();
            let outcomes: Vec<&&str> = intents.iter().filter(|i| !i.ends_with("#intent")).collect();
            let read = match (intent_rows, outcomes.as_slice()) {
                (1, [outcome]) => Read::Outcome(outcome.trim_start_matches(LINEAR_ROW).to_owned()),
                _ => Read::Unknown,
            };
            (id, read)
        })
        .collect()
}

// =============================================================== lane hooks

type ClientWrap = Arc<
    dyn Fn(&str, Arc<dyn McpClient + Send + Sync>) -> Arc<dyn McpClient + Send + Sync>
        + Send
        + Sync,
>;
type WriteOverride = Box<dyn FnOnce(CallScope, WriteBody) -> WriteBody + Send>;

/// The bin test seams: parks before the liveness check, scripted I/O, a client wrapper, scope
/// and thread recorders and a one-shot write-body override.
#[derive(Default)]
struct Hooks {
    parks: Mutex<BTreeMap<String, Arc<Gate>>>,
    fakes: Mutex<BTreeMap<String, Arc<Server>>>,
    scopes: Mutex<Vec<(String, CallScope)>>,
    body_threads: Arc<Mutex<Vec<(String, ThreadId)>>>,
    wrap: Mutex<Option<ClientWrap>>,
    write_override: Mutex<Option<WriteOverride>>,
    /// Parks the waiter after it owns a terminal claim, before its helper begins.
    claimed: Mutex<Option<Arc<Gate>>>,
}

impl Hooks {
    fn park(&self, server: &str) -> Arc<Gate> {
        let gate = Arc::new(Gate::default());
        self.parks
            .lock()
            .unwrap()
            .insert(server.to_owned(), Arc::clone(&gate));
        gate
    }

    fn scopes_of(&self, server: &str) -> Vec<CallScope> {
        self.scopes
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, _)| name == server)
            .map(|(_, scope)| scope.clone())
            .collect()
    }

    fn last_write_scope(&self) -> Option<CallScope> {
        self.scopes_of("linear").pop()
    }

    fn body_thread(&self, server: &str) -> Option<ThreadId> {
        self.body_threads
            .lock()
            .unwrap()
            .iter()
            .find(|(name, _)| name == server)
            .map(|(_, id)| *id)
    }

    fn cancelled(&self, count: usize) -> bool {
        let scopes = self.scopes.lock().unwrap();
        scopes.len() == count && scopes.iter().all(|(_, scope)| scope.is_cancelled())
    }
}

impl LaneHooks for Hooks {
    fn before_liveness(&self, server: &str) {
        let gate = self.parks.lock().unwrap().get(server).cloned();
        if let Some(gate) = gate {
            gate.park_worker();
        }
    }

    fn waiter_claimed(&self) {
        let gate = self.claimed.lock().unwrap().clone();
        if let Some(gate) = gate {
            gate.park_worker();
        }
    }

    fn scoped_io(&self, server: &str, scope: &CallScope) -> Option<ScopedIo> {
        let fake = self.fakes.lock().unwrap().get(server).cloned()?;
        let oauth = fake.cfg().oauth;
        let port = |channel| -> maos_domain::outbound::PolicedPort {
            maos_domain::outbound::fixture::policed(Port {
                fake: Arc::clone(&fake),
                scope: scope.clone(),
                channel,
            })
        };
        Some(ScopedIo {
            scope: scope.clone(),
            resource: port(Channel::Resource),
            oauth: oauth.then(|| port(Channel::Auth)),
        })
    }

    fn wrap_client(
        &self,
        server: &str,
        client: Arc<dyn McpClient + Send + Sync>,
    ) -> Arc<dyn McpClient + Send + Sync> {
        let wrap = self.wrap.lock().unwrap().clone();
        match wrap {
            Some(wrap) => wrap(server, client),
            None => client,
        }
    }

    fn read_body(&self, server: &str, scope: &CallScope, production: ReadBody) -> ReadBody {
        self.scopes
            .lock()
            .unwrap()
            .push((server.to_owned(), scope.clone()));
        let record = self.recorder(server);
        Box::new(move || {
            record();
            production()
        })
    }

    fn write_body(&self, scope: &CallScope, production: WriteBody) -> WriteBody {
        self.scopes
            .lock()
            .unwrap()
            .push(("linear".to_owned(), scope.clone()));
        let override_with = self.write_override.lock().unwrap().take();
        match override_with {
            Some(replace) => replace(scope.clone(), production),
            None => {
                let record = self.recorder("linear");
                Box::new(move || {
                    record();
                    production()
                })
            }
        }
    }
}

impl Hooks {
    /// A closure that records the calling thread (a lane worker) under `server`.
    fn recorder(&self, server: &str) -> impl FnOnce() + Send + 'static {
        let sink = Arc::clone(&self.body_threads);
        let server = server.to_owned();
        move || {
            sink.lock().unwrap().push((server, thread::current().id()));
        }
    }
}

// =================================================================== the rig

/// Short bounds for tests that park a worker on purpose (the parked state is deterministic).
fn quick() -> Graces {
    Graces {
        ack: Duration::from_millis(60),
        intent: Duration::from_millis(60),
        finalize: Duration::from_millis(60),
        append_report: Duration::from_millis(60),
        poll: Duration::from_millis(10),
    }
}

/// Long bounds for tests where the worker must answer after the cancel (the bound is only
/// ever spent by a failure).
fn patient() -> Graces {
    Graces {
        ack: WAIT,
        intent: WAIT,
        finalize: WAIT,
        append_report: WAIT,
        poll: Duration::from_millis(10),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// A Butler with a pending conflict scenario and a principal: the Director's pick.
    Door,
    /// A Butler wired to the live port: the reads of a pass.
    Reads,
}

#[derive(Clone)]
struct Opts {
    kind: Kind,
    graces: Graces,
    grant_linear: bool,
    acceptance: bool,
    /// The calendar answers two overlapping events (a live pass publishes a notification).
    conflicts: bool,
    oauth_calendar: bool,
}

impl Opts {
    fn door() -> Self {
        Self {
            kind: Kind::Door,
            graces: quick(),
            grant_linear: true,
            acceptance: true,
            conflicts: false,
            oauth_calendar: false,
        }
    }

    fn reads() -> Self {
        Self {
            kind: Kind::Reads,
            conflicts: true,
            ..Self::door()
        }
    }
}

fn overlapping_events() -> Value {
    json!([
        {"id": "evt-a", "title": "evt-a", "start_min": 540, "end_min": 600, "status": "confirmed"},
        {"id": "evt-b", "title": "evt-b", "start_min": 570, "end_min": 630, "status": "confirmed"},
    ])
}

/// The Butler acceptance record, held in memory (the host's real binder is 18-4's witness).
struct Memory(Mutex<BTreeMap<String, String>>);

impl PrincipalMemoryPort for Memory {
    fn pid(&self) -> u32 {
        PID
    }

    fn write(
        &self,
        principal: &str,
        schema: &str,
        key: &str,
        markdown: &str,
    ) -> Result<(), String> {
        self.0
            .lock()
            .unwrap()
            .insert(format!("{principal}/{schema}/{key}"), markdown.to_owned());
        Ok(())
    }

    fn read(&self, principal: &str, schema: &str, key: &str) -> Result<Option<String>, String> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .get(&format!("{principal}/{schema}/{key}"))
            .cloned())
    }
}

/// A Butler whose pending scenario is two overlapping events with these names; the names
/// reach the Linear write's title, so they say which Butler a pick ran on.
fn conflicted_named(names: (&str, &str)) -> Butler {
    let event = |id: &str, start, end| butler::CalendarEvent {
        id: id.into(),
        title: id.into(),
        start_min: start,
        end_min: end,
        status: butler::EventStatus::Confirmed,
    };
    Butler::with_scenario(butler::ScenarioInput {
        calendar: vec![event(names.0, 540, 600), event(names.1, 570, 630)],
        ..Default::default()
    })
}

fn door_butler(acceptance: bool) -> Butler {
    door_butler_named(acceptance, ("evt-a", "evt-b"))
}

fn door_butler_named(acceptance: bool, names: (&str, &str)) -> Butler {
    let clock: Arc<dyn maos_spirit_sdk::clock::Clock> = Arc::new(
        maos_spirit_sdk::clock::ScenarioClock::new(1_700_000_000_000_000_000, 0),
    );
    let memory = Arc::new(Memory(Mutex::default()));
    let binder: butler::AcceptanceBinder = Arc::new(move |_pid_of| butler::AcceptanceSeam {
        principal: "director-ada".into(),
        port_for: {
            let memory = Arc::clone(&memory);
            Arc::new(move || Ok(Arc::clone(&memory) as Arc<dyn PrincipalMemoryPort>))
        },
        attest: Arc::new(|_| Ok(())),
    });
    let seam = ButlerSeam {
        inference: None,
        mint: Arc::new(|_, _| Err("no inference mint in this witness".into())),
        digest: Arc::new(butler::MorningDigestRenderer::new(
            PathBuf::new(),
            PathBuf::new(),
            Arc::new(|_, _| {}),
            Arc::clone(&clock),
        )),
        rollover: false,
        clock,
        acceptance: acceptance.then_some(binder),
        scene_butler: Arc::default(),
        context: None,
        gates: Arc::default(),
    };
    seam.attach(
        "butler",
        conflicted_named(names),
        || None,
        Arc::new(|| Some(PID)),
    )
    .expect("the seam attaches")
}

fn scb_with(pid: u32, obj: Arc<dyn AnySpiritObj>) -> Arc<SpiritControlBlock> {
    init_monotonic_base();
    let manifest = SpiritManifestBundle {
        scheduling: SchedulingSection {
            priority_weight: 100,
            yield_every_polls: 64,
            idle_window_ms: 0,
        },
        lifecycle: LifecycleSection {
            enabled_hooks: ["on_idle", "snapshot", "on_swap_out", "on_swap_in"]
                .map(String::from)
                .to_vec(),
            telemetry: None,
        },
        class: Some(maos_manifest::ClassSection::for_worker(
            "butler".into(),
            "1.0.0".into(),
        )),
        ..Default::default()
    };
    let scb = SpiritControlBlock::new(pid, format!("spirit-{pid}"), manifest, obj, 0);
    // Fixture: set up before any scope exists.
    scb.state.store(S::Running as u8, Ordering::Release);
    Arc::new(scb)
}

struct Plain(Arc<AtomicUsize>);

impl maos_spirit_abi::lifecycle::Spirit for Plain {
    fn on_idle(&self, _ctx: &mut maos_spirit_abi::ctx::Ctx) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

fn plain_spirit() -> (Arc<dyn AnySpiritObj>, Arc<AtomicUsize>) {
    let count = Arc::new(AtomicUsize::new(0));
    (make_spirit_obj(Plain(Arc::clone(&count))), count)
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
}

/// A paused clock: only an explicit `advance` fires the dispatcher's timeout. Never `await` an
/// idle runtime before the advance (it would auto-advance).
fn paused_rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap()
}

struct Rig {
    world: Arc<World>,
    hooks: Arc<Hooks>,
    port: LiveButlerMcpPort,
    calendar: Arc<Server>,
    slack: Arc<Server>,
    linear: Arc<Server>,
    butler: Butler,
    scb: Arc<SpiritControlBlock>,
    dispatcher: HookDispatcher,
}

impl Rig {
    /// Scripted I/O for all three servers.
    fn new(opts: Opts) -> Rig {
        Self::build(opts, true, |servers, _| {
            servers
                .iter()
                .map(|server| {
                    let oauth = server.cfg().oauth;
                    ServerEndpoint::new(
                        server.name,
                        client_for(server.name, &server.resource, oauth),
                        ServerPolicy {
                            resource: OutboundPolicy::strict(),
                            oauth: oauth.then(OutboundPolicy::strict),
                            declarations: Default::default(),
                        },
                        maos_bin::bounded_resolver::system(),
                    )
                })
                .collect()
        })
    }

    /// `scripted`: register the `Fake` as the call's I/O. Without it the production views
    /// (`PolicedIo<TimedHttp, ScopedResolver>`) are built.
    fn build(
        opts: Opts,
        scripted: bool,
        endpoints: impl FnOnce(&[Arc<Server>], &Hooks) -> Vec<ServerEndpoint>,
    ) -> Rig {
        let world = World::new(opts.grant_linear);
        let hooks = Arc::new(Hooks::default());
        let mut calendar_cfg = Cfg::new(opts.oauth_calendar);
        if opts.conflicts {
            calendar_cfg.read = overlapping_events();
        }
        let calendar = Server::new("calendar", calendar_cfg);
        let slack = Server::new("slack", Cfg::new(false));
        let linear = Server::new("linear", Cfg::new(false));
        let servers = [
            Arc::clone(&calendar),
            Arc::clone(&slack),
            Arc::clone(&linear),
        ];
        if scripted {
            for server in &servers {
                hooks
                    .fakes
                    .lock()
                    .unwrap()
                    .insert(server.name.to_owned(), Arc::clone(server));
            }
        }
        let endpoints = endpoints(&servers, &hooks);
        let port = LiveButlerMcpPort::new(
            Arc::new(LaneTable::with_graces(opts.graces)),
            endpoints,
            Arc::clone(&world.registry),
            None,
            None,
            Arc::clone(&world.tl),
            Arc::new(IacRtMetrics::new()),
            "butler",
        )
        .with_hooks(hooks.clone());
        let butler = match opts.kind {
            Kind::Door => door_butler(opts.acceptance),
            Kind::Reads => Butler::new().with_mcp_port(Arc::new(port.clone())),
        };
        let scb = scb_with(PID, butler_spirit_obj(butler.clone()));
        let dispatcher = HookDispatcher::new(
            Arc::new(TransparencyLogAdapter::open_in_memory(0)),
            Arc::new(IacRtMetrics::new()),
        );
        Rig {
            world,
            hooks,
            port,
            calendar,
            slack,
            linear,
            butler,
            scb,
            dispatcher,
        }
    }

    fn lane(&self, server: &str) -> &maos_bin::butler_lanes::Lane {
        self.port.lanes().lane(server).expect("a lane")
    }

    fn lane_state(&self, server: &str) -> LaneState {
        self.lane(server).state()
    }

    fn fire(&self) -> HookOutcome {
        let (dispatcher, scb) = (self.dispatcher.clone(), Arc::clone(&self.scb));
        rt().block_on(async move { dispatcher.fire_on_idle_scoped(&scb).await })
    }

    /// One real scoped firing; the Butler publishes a pending notification.
    fn publish(&self) {
        let outcome = self.fire();
        assert!(matches!(outcome, HookOutcome::Fired { .. }), "{outcome:?}");
        assert!(
            self.butler.last_notification().is_some(),
            "nothing published"
        );
    }

    fn pick(&self, n: usize) -> PickReply {
        door_pick(Some(&self.port), &self.dispatcher, &self.scb, n, "deep")
    }

    fn pick_later(&self, n: usize) -> Handle<PickReply> {
        let (port, dispatcher, scb) = (
            self.port.clone(),
            self.dispatcher.clone(),
            Arc::clone(&self.scb),
        );
        Handle::spawn(move || door_pick(Some(&port), &dispatcher, &scb, n, "deep"))
    }

    /// The linear lane is acked and open again.
    fn linear_reopened(&self) {
        until("the linear lane to reopen", || {
            let lane = self.lane("linear");
            !lane.is_leased() && lane.state() == LaneState::Open
        });
    }

    fn pause(&self) {
        self.scb.try_transition(S::Running, S::Paused).unwrap();
    }

    fn resume(&self) {
        self.scb.try_transition(S::Paused, S::Running).unwrap();
    }

    fn expect_intents(&self, suffixes: &[&str]) {
        let want: Vec<String> = suffixes
            .iter()
            .map(|s| format!("{LINEAR_ROW}{s}"))
            .collect();
        assert_eq!(self.world.linear_intents(), want);
    }
}

fn tag(reply: &PickReply) -> String {
    match reply {
        PickReply::Completed(outcome) => format!("completed|{}", outcome.effect.label()),
        PickReply::Consumed { code, outcome } => format!("{code}|{}", outcome.effect.label()),
        PickReply::Finalizing { .. } => "pick_outcome_finalizing".to_owned(),
        PickReply::Refused(refusal) => refusal.code.to_owned(),
    }
}

/// What a `Script` body leaves behind before it panics (SCRIPTED BODY: the production job body
/// is replaced; the lane guard, the waiter and the door are production).
#[derive(Clone, Copy)]
enum Script {
    /// The intent row is committed, the worker dies before `intent_committed`.
    PanicBeforeCommitted,
    /// A claim is held (`Unknown`) when the worker dies.
    PanicHoldingClaim,
    /// Committed and armed with the marker set, no claim, when the worker dies.
    PanicMarkerSet,
    /// Committed, nothing sent, no claim, when the worker dies.
    PanicMarkerClear,
}

fn script_write(rig: &Rig, script: Script) {
    let world = Arc::clone(&rig.world);
    *rig.hooks.write_override.lock().unwrap() = Some(Box::new(move |scope, _production| {
        Box::new(move || -> maos_bin::butler_lanes::WriteResult {
            scope.begin_intent().expect("begin_intent");
            // The args of an earlier write of this world when there is one (identical args).
            let payload = world
                .linear_rows()
                .first()
                .map_or_else(|| br#"{"title":"t"}"#.to_vec(), |row| row.payload.clone());
            let appended = world.tl.try_append_mcp_write_row(
                PID,
                Some(&[0u8; 32]),
                scope.call_id().as_str(),
                &format!("{LINEAR_ROW}#intent"),
                &payload,
                FrameOrigin::SpiritAuto,
            );
            assert!(appended.is_ok(), "the scripted intent row");
            if !matches!(script, Script::PanicBeforeCommitted) {
                scope.intent_committed();
            }
            if matches!(script, Script::PanicHoldingClaim | Script::PanicMarkerSet) {
                let _permit = scope.arm_write().expect("arm");
                scope.begin_write(Channel::Resource).expect("marker");
                if matches!(script, Script::PanicHoldingClaim) {
                    let _held = scope.claim(TerminalKind::Unknown).expect("claim");
                }
            }
            panic!("scripted worker panic");
        })
    }));
}

/// `FiringHandle` for the read waiter tests: killed by a flag, bounded by a wall.
struct TestFiring {
    live: AtomicBool,
    deadline: Instant,
}

impl TestFiring {
    fn new(wall: Duration) -> Arc<Self> {
        Arc::new(Self {
            live: AtomicBool::new(true),
            deadline: Instant::now() + wall,
        })
    }

    fn kill(&self) {
        self.live.store(false, Ordering::SeqCst);
    }
}

impl FiringHandle for TestFiring {
    fn pid(&self) -> u32 {
        PID
    }

    fn deadline(&self) -> Instant {
        self.deadline
    }

    fn is_current(&self) -> bool {
        self.live.load(Ordering::SeqCst) && Instant::now() < self.deadline
    }
}

fn is_lane_refused(result: &Result<Vec<butler::CalendarEvent>, ButlerMcpError>) -> bool {
    matches!(
        result,
        Err(ButlerMcpError::CallFailed {
            cause: McpError::NotDispatched(NotDispatchedReason::LaneRefused),
            ..
        })
    )
}

/// Revokes the very token the call used, after the wire returned and before the recheck.
struct Revoking {
    inner: Arc<dyn McpClient + Send + Sync>,
    world: Arc<World>,
}

fn revoke_scope(world: &World, server: &str, tool: &str) {
    use maos_domain::ports::capability::CapabilityRegistryPort as _;
    let id = world
        .latest_token(server, tool)
        .expect("the call minted a token");
    world.registry.revoke(id).expect("the token is revocable");
}

impl McpClient for Revoking {
    fn call(&self, server: &str, tool: &str, args: Value) -> Result<McpCallResponse, McpError> {
        let result = self.inner.call(server, tool, args);
        revoke_scope(&self.world, server, tool);
        result
    }

    fn prepare_write(
        &self,
        server: &str,
        tool: &str,
        args: Value,
    ) -> Result<Box<dyn PreparedWrite>, McpError> {
        let prepared = self.inner.prepare_write(server, tool, args)?;
        Ok(Box::new(RevokingSend {
            inner: prepared,
            world: Arc::clone(&self.world),
            server: server.to_owned(),
            tool: tool.to_owned(),
        }))
    }
}

struct RevokingSend {
    inner: Box<dyn PreparedWrite>,
    world: Arc<World>,
    server: String,
    tool: String,
}

impl PreparedWrite for RevokingSend {
    fn send(self: Box<Self>, permit: WritePermit) -> Result<McpCallResponse, McpError> {
        let this = *self;
        let result = this.inner.send(permit);
        revoke_scope(&this.world, &this.server, &this.tool);
        result
    }
}

/// Sends under another scope's permit: the prepared write must refuse before any I/O.
struct Mismatch(Arc<dyn McpClient + Send + Sync>);

struct MismatchSend(Box<dyn PreparedWrite>);

impl McpClient for Mismatch {
    fn call(&self, server: &str, tool: &str, args: Value) -> Result<McpCallResponse, McpError> {
        self.0.call(server, tool, args)
    }

    fn prepare_write(
        &self,
        server: &str,
        tool: &str,
        args: Value,
    ) -> Result<Box<dyn PreparedWrite>, McpError> {
        Ok(Box::new(MismatchSend(
            self.0.prepare_write(server, tool, args)?,
        )))
    }
}

impl PreparedWrite for MismatchSend {
    fn send(self: Box<Self>, _own: WritePermit) -> Result<McpCallResponse, McpError> {
        let other = CallScope::new(Instant::now() + WAIT, true, CallId::generate());
        other.begin_intent().unwrap();
        other.intent_committed();
        let foreign = other.arm_write().unwrap();
        self.0.send(foreign)
    }
}

struct Noop;

impl SocketCloser for Noop {
    fn close(&mut self) {}
}

/// A loopback listener that counts the connections made to it (a marker connection settles
/// the count: accept order is FIFO, so everything dialed before it is counted first).
struct Listener {
    addr: SocketAddr,
    counted: Arc<AtomicUsize>,
    marker: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl Listener {
    fn start() -> Listener {
        use std::io::Read as _;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let (counted, marker, stop) = (
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        let (c, m, s) = (Arc::clone(&counted), Arc::clone(&marker), Arc::clone(&stop));
        thread::spawn(move || {
            while let Ok((mut stream, _)) = listener.accept() {
                if s.load(Ordering::SeqCst) {
                    break;
                }
                let _ = stream.set_read_timeout(Some(Duration::from_millis(20)));
                let mut first = [0u8; 1];
                match stream.read(&mut first) {
                    Ok(1) if first[0] == b'M' => m.store(true, Ordering::SeqCst),
                    _ => {
                        c.fetch_add(1, Ordering::SeqCst);
                    }
                }
            }
        });
        Listener {
            addr,
            counted,
            marker,
            stop,
        }
    }

    /// Connections other than the marker, once the marker was seen.
    fn settled(&self) -> usize {
        use std::io::Write as _;
        self.marker.store(false, Ordering::SeqCst);
        let mut marker = TcpStream::connect(self.addr).unwrap();
        marker.write_all(b"M").unwrap();
        until("the marker connection", || {
            self.marker.load(Ordering::SeqCst)
        });
        self.counted.load(Ordering::SeqCst)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
    }
}

// ===================================================================== AC-N2, AC-N2b

// AC-N2. CONTROL (green at baseline, not proof that lanes release the blocking pool): a second
// Spirit's `on_idle` completes while the first Spirit's Calendar read is held. Driven through
// the real dispatcher (the idle watchdog is not driven: its 3 s poll is not reachable without
// `MAOS_IDLE_FAST`, a process-global).
#[test]
fn n2_control_a_second_spirit_fires_while_the_calendar_lane_is_held() {
    let rig = Rig::new(Opts::reads());
    rig.calendar.set_hold(Hold::CallInterruptible);
    let _release = Gate::guard(&rig.calendar.gate);
    let (other_obj, other_count) = plain_spirit();
    let other = scb_with(PID + 1, other_obj);
    rt().block_on(async {
        let (dispatcher, scb) = (rig.dispatcher.clone(), Arc::clone(&rig.scb));
        let held = tokio::spawn(async move { dispatcher.fire_on_idle_scoped(&scb).await });
        until_async("the calendar read to be held", || {
            rig.calendar.gate.arrived() >= 1
        })
        .await;
        let outcome = rig.dispatcher.fire_on_idle_scoped(&other).await;
        assert!(matches!(outcome, HookOutcome::Fired { .. }), "{outcome:?}");
        assert_eq!(other_count.load(Ordering::SeqCst), 1);
        assert!(!held.is_finished(), "the first Spirit is still held");
        rig.calendar.gate.release();
        let outcome = held.await.unwrap();
        assert!(matches!(outcome, HookOutcome::Fired { .. }), "{outcome:?}");
    });
}

// AC-N2b. Plant: `Lane::submit` runs the job inline, so the job's thread is the caller's and
// not the lane worker's; the thread-identity assertions redden (and the held Calendar job would
// block the caller, so Slack could not answer).
#[test]
fn n2b_gated_calls_run_on_their_lane_workers_and_slack_completes_while_calendar_is_held() {
    let rig = Rig::new(Opts::reads());
    rig.calendar.set_hold(Hold::CallInterruptible);
    let _release = Gate::guard(&rig.calendar.gate);
    let finished = Arc::new(AtomicBool::new(false));
    let read = {
        let (port, finished) = (rig.port.clone(), Arc::clone(&finished));
        Handle::spawn(move || {
            let read = port.paired_read(&UnscopedFiring::new(PID));
            finished.store(true, Ordering::SeqCst);
            (read, thread::current().id())
        })
    };
    rig.calendar.gate.wait_arrived(1);
    until("Slack to answer while Calendar is held", || {
        rig.slack.calls() == 1 && !rig.lane("slack").is_leased()
    });
    assert!(!finished.load(Ordering::SeqCst), "Calendar is still held");
    assert!(rig.lane("calendar").is_leased());
    assert_eq!(rig.calendar.calls(), 1);

    let calendar_worker = rig.lane("calendar").worker_thread_id().expect("a worker");
    let slack_worker = rig.lane("slack").worker_thread_id().expect("a worker");
    assert_ne!(calendar_worker, slack_worker, "one worker per lane");
    assert_eq!(rig.calendar.call_threads(), [calendar_worker]);
    assert_eq!(rig.slack.call_threads(), [slack_worker]);
    assert_eq!(rig.hooks.body_thread("slack"), Some(slack_worker));

    rig.calendar.gate.release();
    let (read, caller) = read.wait();
    assert!(read.calendar.is_ok() && read.comms.is_ok());
    assert_eq!(rig.hooks.body_thread("calendar"), Some(calendar_worker));
    for worker in [calendar_worker, slack_worker] {
        assert_ne!(worker, caller, "the job did not run on the caller's thread");
        assert_ne!(worker, thread::current().id());
    }
}

// ===================================================================== AC-N3c

// AC-N3c (queue, mint, dispatcher outcome) and AC-N6b (the wall passes while the worker is
// parked BEFORE its liveness check). Both workers are parked at `before_liveness`; the
// dispatcher's timeout cancels the firing scope; the waiter cancels the call scopes and
// returns while the lanes are still leased; the workers resume and find a dead firing.
// Observed: `BudgetExceeded`, one admission (two call scopes), ZERO mint rows, ZERO requests,
// nothing published. Plant (N3c c / N6b b): mint before the scope check, or remove the
// liveness check at the top of the worker body: the mint rows appear.
#[test]
fn n3c_n6b_the_wall_while_queued_mints_nothing_requests_nothing_and_publishes_nothing() {
    let mut opts = Opts::reads();
    opts.graces = quick();
    let rig = Rig::new(opts);
    let (calendar_park, slack_park) = (rig.hooks.park("calendar"), rig.hooks.park("slack"));
    let _release = (Gate::guard(&calendar_park), Gate::guard(&slack_park));
    paused_rt().block_on(async {
        let (dispatcher, scb) = (rig.dispatcher.clone(), Arc::clone(&rig.scb));
        let task = tokio::spawn(async move { dispatcher.fire_on_idle_scoped(&scb).await });
        until_async("both workers parked", || {
            calendar_park.arrived() >= 1 && slack_park.arrived() >= 1
        })
        .await;
        tokio::time::advance(Duration::from_secs(3600)).await;
        let outcome = task.await.unwrap();
        assert!(
            matches!(outcome, HookOutcome::BudgetExceeded { .. }),
            "{outcome:?}"
        );
        until_async("the waiter to cancel both call scopes", || {
            rig.hooks.cancelled(2)
        })
        .await;
        // The waiter returned; the workers still hold their leases.
        assert!(rig.lane("calendar").is_leased() && rig.lane("slack").is_leased());
        calendar_park.release();
        slack_park.release();
        until_async("both workers to ack", || {
            !rig.lane("calendar").is_leased() && !rig.lane("slack").is_leased()
        })
        .await;
    });
    assert_eq!(rig.world.mints(), 0, "no mint row after the wall");
    assert_eq!(rig.calendar.requests() + rig.slack.requests(), 0);
    assert!(rig.butler.last_assessment().is_none(), "nothing published");
    assert!(rig.butler.last_notification().is_none());
}

/// The real `ScopedResolver`, `PolicedIo` and timed HTTP over a loopback listener: a name
/// whose lookup is parked until the wall has been enforced must not be dialed.
fn late_resolver(oauth: bool, cancelled: bool) {
    let listener = Listener::start();
    let lookups = Arc::new(Gate::default());
    let resolver = {
        let lookups = Arc::clone(&lookups);
        BoundedResolver::with_lookup(
            Arc::new(move |_host: &str, _port: u16| {
                lookups.park_worker();
                Ok(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)])
            }),
            maos_bin::bounded_resolver::RESOLVE_DEADLINE,
        )
    };
    let port_number = listener.addr.port();
    let mut opts = Opts::reads();
    opts.oauth_calendar = oauth;
    opts.conflicts = false;
    opts.graces = quick();
    let rig = Rig::build(opts, false, |servers, _| {
        servers
            .iter()
            .filter(|server| server.name != "linear")
            .map(|server| {
                let url = format!("https://{}.test:{port_number}/mcp", server.name);
                let policy = OutboundPolicy::strict().allow_private();
                let oauth = server.cfg().oauth;
                ServerEndpoint::new(
                    server.name,
                    client_for(server.name, &url, oauth),
                    ServerPolicy {
                        resource: policy,
                        oauth: oauth.then_some(policy),
                        declarations: Default::default(),
                    },
                    resolver.clone(),
                )
            })
            .collect()
    });
    let _release = Gate::guard(&lookups);
    if cancelled {
        paused_rt().block_on(async {
            let (dispatcher, scb) = (rig.dispatcher.clone(), Arc::clone(&rig.scb));
            let task = tokio::spawn(async move { dispatcher.fire_on_idle_scoped(&scb).await });
            // Both workers must have minted before the wall: one parked lookup says nothing
            // about the other worker, which the wall would then stop before its mint.
            until_async(
                "a lookup to be parked and both workers to have minted",
                || lookups.arrived() >= 1 && rig.world.mints() >= 2,
            )
            .await;
            tokio::time::advance(Duration::from_secs(3600)).await;
            let outcome = task.await.unwrap();
            assert!(
                matches!(outcome, HookOutcome::BudgetExceeded { .. }),
                "{outcome:?}"
            );
            until_async("the waiter to cancel both call scopes", || {
                rig.hooks.cancelled(2)
            })
            .await;
            // The late answer arrives only now, after the scope was cancelled.
            lookups.release();
            until_async("both workers to ack", || {
                !rig.lane("calendar").is_leased() && !rig.lane("slack").is_leased()
            })
            .await;
        });
        assert_eq!(
            rig.world.mints(),
            2,
            "both workers passed liveness and minted"
        );
        assert_eq!(listener.settled(), 0, "a late answer was dialed");
    } else {
        lookups.release();
        let read = rig.port.paired_read(&UnscopedFiring::new(PID));
        // The listener is not a TLS server: the reads fail, but the dial happened.
        assert!(read.calendar.is_err() && read.comms.is_err());
        until("both workers to ack", || {
            !rig.lane("calendar").is_leased() && !rig.lane("slack").is_leased()
        });
        assert!(
            listener.settled() >= 1,
            "control: an answered name is dialed"
        );
    }
}

// AC-N3c (real `ScopedResolver`, static server). Plant c2: `ScopedResolver` skips its
// post-answer scope check: the late answer is bound and dialed (the listener counts it).
#[test]
fn n3c_static_late_scoped_resolver_answer_dials_nothing() {
    late_resolver(false, true);
}

// Control of the above: the same wiring with no wall dials the listener, so the zero above is
// the scope check and not a broken fixture.
#[test]
fn n3c_control_static_resolver_answer_without_a_wall_dials() {
    late_resolver(false, false);
}

#[cfg(feature = "online-adapters")]
#[test]
fn n3c_oauth_late_scoped_resolver_answer_dials_nothing() {
    late_resolver(true, true);
}

#[cfg(feature = "online-adapters")]
#[test]
fn n3c_control_oauth_resolver_answer_without_a_wall_dials() {
    late_resolver(true, false);
}

// AC-N3c (OAuth): the token exchange is held (scripted I/O) when the wall passes. The waiter's
// cancel closes the registered socket, no token is published by the cancelled leader, no
// authenticated request follows, and a fresh call acquires its own token.
#[cfg(feature = "online-adapters")]
#[test]
fn n3c_oauth_token_exchange_held_at_the_wall_publishes_no_token() {
    let mut opts = Opts::reads();
    opts.oauth_calendar = true;
    opts.graces = quick();
    let rig = Rig::new(opts);
    rig.calendar.set_hold(Hold::Token);
    let _release = Gate::guard(&rig.calendar.gate);
    paused_rt().block_on(async {
        let (dispatcher, scb) = (rig.dispatcher.clone(), Arc::clone(&rig.scb));
        let task = tokio::spawn(async move { dispatcher.fire_on_idle_scoped(&scb).await });
        until_async("the token exchange to be held", || {
            rig.calendar.gate.arrived() >= 1
        })
        .await;
        tokio::time::advance(Duration::from_secs(3600)).await;
        let outcome = task.await.unwrap();
        assert!(
            matches!(outcome, HookOutcome::BudgetExceeded { .. }),
            "{outcome:?}"
        );
        let scope = rig.hooks.scopes_of("calendar").pop().expect("a scope");
        until_async("the registered socket to be closed", || {
            rig.calendar.gate.closed(scope.id())
        })
        .await;
        until_async("the workers to ack", || {
            !rig.lane("calendar").is_leased() && !rig.lane("slack").is_leased()
        })
        .await;
    });
    let before = rig.calendar.log();
    let scope_id = rig.hooks.scopes_of("calendar")[0].id();
    for seen in &before {
        let want = if seen.get || seen.url == TOKEN_URL {
            Channel::Auth
        } else {
            Channel::Resource
        };
        assert_eq!(seen.channel, want, "discovery and token are Auth traffic");
        assert_eq!(
            seen.scope, scope_id,
            "every request ran under the call's scope"
        );
    }
    assert_eq!(rig.calendar.mints(), 0, "the held exchange never answered");
    assert_eq!(
        rig.calendar.calls(),
        1,
        "only the unauthenticated first call"
    );
    assert!(
        before.iter().all(|seen| !seen
            .auth
            .as_deref()
            .is_some_and(|a| a.starts_with("Bearer tok-"))),
        "no authenticated request after the cancel"
    );
    assert!(rig.butler.last_assessment().is_none(), "nothing published");

    // A fresh live call leads its own acquisition and uses its own token.
    let read = rig.port.paired_read(&UnscopedFiring::new(PID));
    assert!(read.calendar.is_ok() && read.comms.is_ok());
    assert_eq!(rig.calendar.mints(), 1);
    assert!(rig
        .calendar
        .log()
        .iter()
        .any(|seen| seen.auth.as_deref() == Some("Bearer tok-1")));
}

// ===================================================================== AC-N4 (lease leg)

// AC-N4. The lane stays leased until the worker acks, not until the waiter returns; a newer
// firing gets `LaneBusy` and, once the old worker acked, succeeds. The old worker (parked
// before its liveness check) sends nothing. Plant: the lease released at the waiter's return:
// the newer firing's job queues behind the parked worker instead of being refused.
#[test]
fn n4_the_lane_lease_stays_until_the_worker_acks_then_a_newer_firing_succeeds() {
    let rig = Rig::new(Opts::reads());
    let park = rig.hooks.park("calendar");
    let _release = Gate::guard(&park);
    let older = TestFiring::new(WAIT);
    let read_older = {
        let (port, older) = (rig.port.clone(), Arc::clone(&older));
        Handle::spawn(move || port.paired_read(&*older))
    };
    park.wait_arrived(1);
    until("Slack to finish", || {
        rig.slack.calls() == 1 && !rig.lane("slack").is_leased()
    });
    older.kill();
    let read_older = read_older.wait();
    assert!(
        read_older.calendar.is_err(),
        "the waiter gave up on Calendar"
    );
    assert!(read_older.comms.is_ok());
    assert!(
        rig.lane("calendar").is_leased(),
        "the waiter returned but the worker has not acked"
    );
    assert_eq!(
        rig.lane("calendar").lease().err(),
        Some(LaneRefused::Busy),
        "the lane is busy"
    );

    // A newer firing is refused on Calendar (LaneBusy) and reads Slack.
    let newer = TestFiring::new(Duration::from_secs(3));
    let read_newer = rig.port.paired_read(&*newer);
    assert!(
        is_lane_refused(&read_newer.calendar),
        "{:?}",
        read_newer.calendar
    );
    assert!(read_newer.comms.is_ok());
    assert_eq!(rig.calendar.requests(), 0);

    // The old worker acks: it asks whether it is live, finds the waiter gone and sends nothing.
    park.release();
    until("the old worker to ack", || {
        !rig.lane("calendar").is_leased()
    });
    assert_eq!(rig.calendar.requests(), 0, "the stale worker sent nothing");

    let newest = TestFiring::new(WAIT);
    let read_newest = rig.port.paired_read(&*newest);
    assert!(
        read_newest.calendar.is_ok() && read_newest.comms.is_ok(),
        "the newer firing succeeds once the lease was released"
    );
    assert_eq!(rig.calendar.calls(), 1);
}

// AC-N4. A waiter's cancel closes the registered socket (the held exchange ends and nothing
// is sent after it), and a socket registered after the cancel is refused. Plant (S2a, bin
// view): register after the first write.
#[test]
fn n4_the_waiter_cancel_closes_the_registered_socket_and_a_late_registration_is_refused() {
    let rig = Rig::new(Opts::reads());
    rig.calendar.set_hold(Hold::CallInterruptible);
    let _release = Gate::guard(&rig.calendar.gate);
    let firing = TestFiring::new(WAIT);
    let read = {
        let (port, firing) = (rig.port.clone(), Arc::clone(&firing));
        Handle::spawn(move || port.paired_read(&*firing))
    };
    rig.calendar.gate.wait_arrived(1);
    firing.kill();
    let read = read.wait();
    assert!(read.calendar.is_err());
    let scope = rig.hooks.scopes_of("calendar").pop().expect("a scope");
    assert!(scope.is_cancelled());
    until("the registered socket to be closed", || {
        rig.calendar.gate.closed(scope.id())
    });
    until("the calendar worker to ack", || {
        !rig.lane("calendar").is_leased()
    });
    assert_eq!(rig.calendar.calls(), 1, "nothing was sent after the close");
    assert!(
        scope.register_socket(Box::new(Noop)).is_err(),
        "a late registration never writes"
    );
    assert!(scope.check_write(Channel::Resource).is_err());
}

// ===================================================================== AC-N5, AC-N6b

#[derive(Clone, Copy)]
enum Kill {
    Nothing,
    /// `try_transition` pause then resume: state `Running` again at every poll.
    PauseThenResume,
    /// `replace_runtime`: a new generation.
    Replace,
}

/// A real dispatcher firing of a real Butler whose two workers are parked before their
/// liveness check, with the firing killed (or not) while they are parked. The waiter's poll is
/// 30 s, so no poll falls between the pause and the resume: only the workers' own question
/// (asked after the release) observes the firing.
fn parked_firing(kill: Kill) -> Rig {
    let mut opts = Opts::reads();
    opts.graces = Graces {
        poll: Duration::from_secs(30),
        ..quick()
    };
    let rig = Rig::new(opts);
    let (calendar_park, slack_park) = (rig.hooks.park("calendar"), rig.hooks.park("slack"));
    let _release = (Gate::guard(&calendar_park), Gate::guard(&slack_park));
    rt().block_on(async {
        let (dispatcher, scb) = (rig.dispatcher.clone(), Arc::clone(&rig.scb));
        let task = tokio::spawn(async move { dispatcher.fire_on_idle_scoped(&scb).await });
        until_async("both workers parked", || {
            calendar_park.arrived() >= 1 && slack_park.arrived() >= 1
        })
        .await;
        match kill {
            Kill::Nothing => {}
            Kill::PauseThenResume => {
                rig.scb.try_transition(S::Running, S::Paused).unwrap();
                rig.scb.try_transition(S::Paused, S::Running).unwrap();
            }
            Kill::Replace => {
                let snapshot = rig.scb.runtime_snapshot();
                rig.scb.replace_runtime(snapshot);
            }
        }
        calendar_park.release();
        slack_park.release();
        let outcome = task.await.unwrap();
        assert!(
            !matches!(outcome, HookOutcome::Panicked { .. }),
            "{outcome:?}"
        );
    });
    until("both workers to ack", || {
        !rig.lane("calendar").is_leased() && !rig.lane("slack").is_leased()
    });
    rig
}

// AC-N5 control: nothing kills the firing, so both workers mint, both reads go out and the
// pass publishes: the assertions below are about a branch that otherwise happens.
#[test]
fn n5_control_a_live_firing_mints_sends_and_publishes() {
    let rig = parked_firing(Kill::Nothing);
    assert_eq!(rig.world.mints(), 2);
    assert_eq!((rig.calendar.calls(), rig.slack.calls()), (1, 1));
    assert!(rig.butler.last_assessment().is_some());
    assert!(rig.butler.last_notification().is_some());
}

// AC-N5 (integration). A real dispatcher, a real `FiringScope`, `try_transition` pause then
// resume between two polls: the old firing's workers mint ZERO rows, send zero requests and
// publish nothing. Plant: drop the epoch comparison in `is_live()`: the mint rows appear.
#[test]
fn n5_pause_then_resume_between_two_polls_mints_nothing_sends_nothing_publishes_nothing() {
    let rig = parked_firing(Kill::PauseThenResume);
    assert_eq!(
        rig.scb.current_state(),
        S::Running,
        "only the epoch differs"
    );
    assert_eq!(rig.world.mints(), 0, "no mint row for the stale firing");
    assert_eq!(rig.calendar.requests() + rig.slack.requests(), 0);
    assert!(rig.butler.last_assessment().is_none(), "nothing published");
    assert!(rig.butler.last_notification().is_none());
}

// AC-N6b (replaced runtime). Plant: remove the liveness check at the top of the worker body:
// the mint rows appear (the request count is not asserted).
#[test]
fn n6b_a_replaced_runtime_before_the_liveness_check_mints_nothing() {
    let rig = parked_firing(Kill::Replace);
    assert_eq!(rig.world.mints(), 0, "no mint row for the replaced firing");
    assert_eq!(rig.calendar.requests() + rig.slack.requests(), 0);
    assert!(rig.butler.last_assessment().is_none(), "nothing published");
}

// ===================================================================== AC-N6d

fn revoking(rig: &Rig, only: &'static str) {
    let world = Arc::clone(&rig.world);
    let wrap: ClientWrap = Arc::new(
        move |server: &str,
              client: Arc<dyn McpClient + Send + Sync>|
              -> Arc<dyn McpClient + Send + Sync> {
            if server == only {
                Arc::new(Revoking {
                    inner: client,
                    world: Arc::clone(&world),
                })
            } else {
                client
            }
        },
    );
    *rig.hooks.wrap.lock().unwrap() = Some(wrap);
}

// AC-N6d (read class). The token is revoked after the wire returned and before the recheck
// (an injected client wrapper): the read is `Unauthorized` and delivers nothing.
#[test]
fn n6d_a_read_revoked_after_return_is_unauthorized_and_delivers_nothing() {
    let rig = Rig::new(Opts::reads());
    revoking(&rig, "calendar");
    let read = rig.port.paired_read(&UnscopedFiring::new(PID));
    assert!(
        matches!(read.calendar, Err(ButlerMcpError::Unauthorized)),
        "{:?}",
        read.calendar
    );
    assert_eq!(
        rig.calendar.calls(),
        1,
        "the request went out before the revoke"
    );
    assert!(read.comms.is_ok(), "an unrevoked sibling is delivered");
}

// AC-N6d (write class). Plant: skip the post-return recheck for class `Write`: the reply is
// the success. The write class is unknown, with its intent row and its `#unknown` outcome.
#[test]
fn n6d_a_write_revoked_after_return_is_unknown_with_its_intent_row() {
    let mut opts = Opts::door();
    opts.graces = patient();
    let rig = Rig::new(opts);
    revoking(&rig, "linear");
    rig.publish();
    let reply = rig.pick(1);
    assert_eq!(
        tag(&reply),
        "pick_outcome_unknown|remote_outcome_unknown:recorded"
    );
    rig.expect_intents(&["#intent", "#unknown"]);
    assert_eq!(rig.linear.create_issues(), 1, "exactly one request");
    let read = reconcile(&rig.world.rows());
    assert_eq!(read.len(), 1);
    assert_eq!(
        read.into_values().next(),
        Some(Read::Outcome("#unknown".into()))
    );
}

// ===================================================================== AC-N7 branch table

struct Want {
    tag: &'static str,
    rows: &'static [&'static str],
    creates: usize,
    lane: LaneState,
}

/// One row of the branch table through `door_pick`: the reply code, the rows of the write, the
/// `create_issue`-bodied requests the server received, the lane state, and the O5 rule (the
/// decision is consumed in every case that got past D5).
fn run_case(mut opts: Opts, setup: impl FnOnce(&Rig), want: Want) -> Rig {
    opts.graces = patient();
    let rig = Rig::new(opts);
    setup(&rig);
    rig.publish();
    let reply = rig.pick(1);
    assert_eq!(tag(&reply), want.tag);
    until("the lane to ack", || !rig.lane("linear").is_leased());
    rig.expect_intents(want.rows);
    assert_eq!(rig.linear.create_issues(), want.creates);
    assert_eq!(rig.lane_state("linear"), want.lane);
    assert!(
        rig.butler.last_notification().is_none(),
        "the decision is consumed"
    );
    rig
}

const OPEN: LaneState = LaneState::Open;

// Row: P0 capability or mint error. No row, no request, `CapabilityUnavailable`.
#[test]
fn n7_row_p0_a_denied_mint_is_not_dispatched_with_no_row_and_no_request() {
    let mut opts = Opts::door();
    opts.grant_linear = false;
    let rig = run_case(
        opts,
        |_| {},
        Want {
            tag: "pick_not_dispatched|not_dispatched:capability_unavailable",
            rows: &[],
            creates: 0,
            lane: OPEN,
        },
    );
    assert_eq!(rig.linear.requests(), 0, "nothing reached the server");
    assert_eq!(rig.world.mints(), 0);
}

// Row: prepare failure (the probe).
#[test]
fn n7_row_prepare_failure_a_down_probe_is_not_dispatched_with_no_row() {
    run_case(
        Opts::door(),
        |rig| rig.linear.set(|cfg| cfg.list = Probe::Down),
        Want {
            tag: "pick_not_dispatched|not_dispatched:probe_failed",
            rows: &[],
            creates: 0,
            lane: OPEN,
        },
    );
}

#[test]
fn n7_row_prepare_failure_an_unsupported_probe_is_not_dispatched_with_no_row() {
    run_case(
        Opts::door(),
        |rig| {
            rig.linear.set(|cfg| {
                cfg.list = Probe::NotFound;
                cfg.ping = Probe::NotFound;
            })
        },
        Want {
            tag: "pick_not_dispatched|not_dispatched:probe_unsupported",
            rows: &[],
            creates: 0,
            lane: OPEN,
        },
    );
}

// Row: intent failure (P3). No row, nothing sent, state `Failed`, lane open.
#[test]
fn n7_row_intent_failure_is_not_dispatched_audit_unavailable_with_nothing_sent() {
    run_case(
        Opts::door(),
        |rig| rig.world.refuse_intent(),
        Want {
            tag: "pick_not_dispatched|not_dispatched:audit_unavailable",
            rows: &[],
            creates: 0,
            lane: OPEN,
        },
    );
}

// Row: `PermitMismatch`. The worker claims `NotDispatched`; the intent row and the
// `#not_dispatched` row are written; zero bodies. Plant: skip the permit-to-scope validation.
#[test]
fn n7_row_permit_mismatch_sends_nothing_and_closes_not_dispatched() {
    run_case(
        Opts::door(),
        |rig| {
            let wrap: ClientWrap = Arc::new(
                |server: &str,
                 client: Arc<dyn McpClient + Send + Sync>|
                 -> Arc<dyn McpClient + Send + Sync> {
                    if server == "linear" {
                        Arc::new(Mismatch(client))
                    } else {
                        client
                    }
                },
            );
            *rig.hooks.wrap.lock().unwrap() = Some(wrap);
        },
        Want {
            tag: "pick_not_dispatched|not_dispatched:permit_mismatch",
            rows: &["#intent", "#not_dispatched"],
            creates: 0,
            lane: OPEN,
        },
    );
}

// Row: `send` fails before the marker. Intent row, `#not_dispatched`, zero bodies.
#[test]
fn n7_row_a_pre_marker_send_failure_is_not_dispatched_with_a_closing_row() {
    run_case(
        Opts::door(),
        |rig| rig.linear.set(|cfg| cfg.call = Reply::ConnectFail),
        Want {
            tag: "pick_not_dispatched|not_dispatched:probe_failed",
            rows: &["#intent", "#not_dispatched"],
            creates: 0,
            lane: OPEN,
        },
    );
}

// Row: an answer and `extract` succeed. One body, intent then the success row, same call id.
#[test]
fn n7_row_an_answer_is_written_with_one_body_and_one_success_row() {
    let rig = run_case(
        Opts::door(),
        |_| {},
        Want {
            tag: "completed|written",
            rows: &["#intent", ""],
            creates: 1,
            lane: OPEN,
        },
    );
    let rows = rig.world.linear_rows();
    assert_eq!(rows[0].call_id, rows[1].call_id, "one call id");
    let id = rows[0].call_id.clone().expect("a correlation id");
    assert!(CallId::parse(&id).is_ok(), "canonical ULID text: {id}");
    assert_eq!(
        reconcile(&rows).into_values().collect::<Vec<_>>(),
        [Read::Outcome(String::new())]
    );
}

// Row: an answer whose tool reported an error. Butler's extractor refuses it, so the write is
// unknown (never "written"), recorded as `#unknown`, one body.
#[test]
fn n7_row_a_tool_error_answer_is_unknown_recorded() {
    run_case(
        Opts::door(),
        |rig| {
            rig.linear.set(|cfg| {
                cfg.call = Reply::Json(
                    200,
                    r#"{"jsonrpc":"2.0","id":1,"result":{"isError":true,"content":[]}}"#.into(),
                )
            })
        },
        Want {
            tag: "pick_outcome_unknown|remote_outcome_unknown:recorded",
            rows: &["#intent", "#unknown"],
            creates: 1,
            lane: OPEN,
        },
    );
}

// Row: a well-formed answer that carries no content (a text block with no text). Butler's
// extractor refuses it, so the write is unknown (never `written`), `#unknown` recorded, one body.
// Plant: in `parse_linear_note_response` drop the `texts.is_empty() && structured.is_none()`
// refusal (a contentless result is then `written`).
#[test]
fn n7_row_a_contentless_answer_is_unknown_recorded_never_written() {
    run_case(
        Opts::door(),
        |rig| {
            rig.linear.set(|cfg| {
                cfg.call = Reply::Json(
                    200,
                    r#"{"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text"}]}}"#.into(),
                )
            })
        },
        Want {
            tag: "pick_outcome_unknown|remote_outcome_unknown:recorded",
            rows: &["#intent", "#unknown"],
            creates: 1,
            lane: OPEN,
        },
    );
}

// Row: one good text block beside a malformed one (no `text`). Butler validates EVERY block, so
// the write is unknown (never `written`), `#unknown` recorded, one body.
// Plant: in `parse_linear_note_response` replace the `.ok_or(LinearExtractError)?` on the
// block's `text` with a skip (`let Some(text) = … else { continue }`).
#[test]
fn n7_row_a_good_block_beside_a_malformed_one_is_unknown_recorded_never_written() {
    run_case(
        Opts::door(),
        |rig| {
            rig.linear.set(|cfg| {
                cfg.call = Reply::Json(
                    200,
                    r#"{"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"created"},{"type":"text"}]}}"#.into(),
                )
            })
        },
        Want {
            tag: "pick_outcome_unknown|remote_outcome_unknown:recorded",
            rows: &["#intent", "#unknown"],
            creates: 1,
            lane: OPEN,
        },
    );
}

// Row: a matching JSON-RPC error. `Returned` with a `#server_error` row; the door reply is the
// consumed typed failure `pick_write_failed` (never a completion), one body.
#[test]
fn n7_row_a_json_rpc_error_is_a_server_error_row_and_a_failed_pick() {
    run_case(
        Opts::door(),
        |rig| {
            rig.linear.set(|cfg| {
                cfg.call = Reply::Json(
                    200,
                    r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"bad"}}"#.into(),
                )
            })
        },
        Want {
            tag: "pick_write_failed|failed",
            rows: &["#intent", "#server_error"],
            creates: 1,
            lane: OPEN,
        },
    );
}

// H4 at the door-reply level: the root's mapping of the same definitive error answer is a 500
// `Failed` with the typed code (`maos_control` answers every `Failed` but `mcp_failed` 500), the
// `#server_error` row stays, and the decision is consumed (a second pick finds none).
// Plant: drop the `PickEffect::Failed` arm of `classify` (the reply becomes `Completed`).
#[test]
fn n7_h4_a_definitive_error_answer_is_a_typed_500_with_the_decision_consumed() {
    let mut opts = Opts::door();
    opts.graces = patient();
    let rig = Rig::new(opts);
    rig.linear.set(|cfg| {
        cfg.call = Reply::Json(
            200,
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"bad"}}"#.into(),
        )
    });
    rig.publish();
    let outcome = maos_bin::butler_lanes::pick_outcome(rig.pick(1), "spirit-7", 1);
    match outcome {
        maos_control::OperatorOutcome::Failed { code, detail } => {
            assert_eq!(code, "pick_write_failed");
            let body: Value = serde_json::from_str(&detail).expect("the typed body");
            assert_eq!(body["effect"], "failed", "{body}");
        }
        _ => panic!("a definitive error answer must not be a completion or a 4xx"),
    }
    assert!(rig.butler.last_notification().is_none(), "consumed");
    rig.expect_intents(&["#intent", "#server_error"]);
    assert_eq!(rig.linear.create_issues(), 1);
    assert_eq!(tag(&rig.pick(1)), "no_pending_notification");
}

const SERVER_ECHO_CANARY: &str = "CANARY-ENTITY-ZX81-issue-body-echo";
const SERVER_ECHO_TEST: &str =
    "n7_h4_a_server_error_message_never_reaches_the_reply_stderr_or_rows";
const SERVER_ECHO_CHILD: &str = "MAOS_H4_SERVER_ECHO_CHILD";

// H4 (r5): a matching JSON-RPC error's server-provided `message` is untrusted remote text (it can
// echo the issue title/body). Only the numeric code reaches the door reply, the typed outcome and
// every stderr line; the `#intent` + `#server_error` rows stay and the decision is consumed. The
// test file forbids `unsafe`, so stderr is captured by re-running this very test in a child
// process (`--nocapture`, real fd 2) and scanning its stderr and stdout.
// Plant: in `Butler::finish_pick` replace the `McpError::ServerError { code, .. }` arm by the
// catch-all (`Err(other) => ... format!("... {other}")`).
#[test]
fn n7_h4_a_server_error_message_never_reaches_the_reply_stderr_or_rows() {
    if std::env::var_os(SERVER_ECHO_CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                SERVER_ECHO_TEST,
                "--nocapture",
                "--test-threads=1",
            ])
            .env(SERVER_ECHO_CHILD, "1")
            .output()
            .expect("re-run this test in a child process");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "child failed:\n{stdout}\n{stderr}");
        assert!(
            stdout.contains("1 passed"),
            "the child must run the test:\n{stdout}"
        );
        assert!(
            !stdout.contains(SERVER_ECHO_CANARY),
            "stdout leaked the canary"
        );
        assert!(
            !stderr.contains(SERVER_ECHO_CANARY),
            "stderr leaked the canary:\n{stderr}"
        );
        return;
    }
    let mut opts = Opts::door();
    opts.graces = patient();
    let rig = Rig::new(opts);
    rig.linear.set(|cfg| {
        cfg.call = Reply::Json(
            200,
            format!(
                r#"{{"jsonrpc":"2.0","id":1,"error":{{"code":-32602,"message":"invalid issue {SERVER_ECHO_CANARY}"}}}}"#
            ),
        )
    });
    rig.publish();
    let reply = rig.pick(1);
    match &reply {
        PickReply::Consumed { code, outcome } => {
            assert_eq!(*code, "pick_write_failed");
            assert!(outcome.message.contains("-32602"), "{}", outcome.message);
            for field in [
                outcome.message.clone(),
                format!("{:?}", outcome.effect),
                outcome.effect.label().to_owned(),
            ] {
                assert!(
                    !field.contains(SERVER_ECHO_CANARY),
                    "outcome leaked: {field}"
                );
            }
        }
        _ => panic!("a definitive error answer is a consumed typed failure"),
    }
    let outcome = maos_bin::butler_lanes::pick_outcome(reply, "spirit-7", 1);
    match outcome {
        maos_control::OperatorOutcome::Failed { code, detail } => {
            assert_eq!(code, "pick_write_failed");
            assert!(detail.contains("-32602"), "{detail}");
            assert!(!code.contains(SERVER_ECHO_CANARY));
            assert!(
                !detail.contains(SERVER_ECHO_CANARY),
                "door body leaked: {detail}"
            );
        }
        _ => panic!("a definitive error answer must be a typed failure"),
    }
    assert!(rig.butler.last_notification().is_none(), "consumed");
    rig.expect_intents(&["#intent", "#server_error"]);
    for row in rig.world.rows() {
        let payload = String::from_utf8_lossy(&row.payload);
        assert!(
            !payload.contains(SERVER_ECHO_CANARY) && !row.intent.contains(SERVER_ECHO_CANARY),
            "a row leaked the server message"
        );
    }
    assert_eq!(rig.linear.create_issues(), 1);
}

// Row: `send` returns a post-marker failure. `#unknown`, recorded, one body (never resent).
#[test]
fn n7_row_a_post_marker_failure_is_unknown_recorded_with_one_body() {
    run_case(
        Opts::door(),
        |rig| rig.linear.set(|cfg| cfg.call = Reply::Fail),
        Want {
            tag: "pick_outcome_unknown|remote_outcome_unknown:recorded",
            rows: &["#intent", "#unknown"],
            creates: 1,
            lane: OPEN,
        },
    );
}

// Row: closing-row failure on the WORKER path. The reply stays `NotDispatched` (true about
// sending), the lane is `Quarantined`, and the log reads UNKNOWN (asserted, not hidden: the
// conservative asymmetry of D-23-9-46). Reminder still passes; a Linear pick is refused.
#[test]
fn n7_row_a_failed_closing_row_on_the_worker_quarantines_and_the_log_reads_unknown() {
    let rig = run_case(
        Opts::door(),
        |rig| {
            rig.world.refuse_closing();
            rig.linear.set(|cfg| cfg.call = Reply::ConnectFail);
        },
        Want {
            tag: "pick_not_dispatched|not_dispatched:probe_failed",
            rows: &["#intent"],
            creates: 0,
            lane: LaneState::Quarantined,
        },
    );
    assert_eq!(
        reconcile(&rig.world.rows())
            .into_values()
            .collect::<Vec<_>>(),
        [Read::Unknown]
    );
    rig.publish();
    match rig.pick(1) {
        PickReply::Refused(refusal) => {
            assert_eq!(refusal.code, "pick_lane_quarantined");
            assert!(refusal.conflict);
        }
        other => panic!("{}", tag(&other)),
    }
    assert!(rig.butler.last_notification().is_some(), "nothing consumed");
    assert_eq!(
        tag(&rig.pick(2)),
        "completed|stub (live send v0.4)",
        "Reminder passes a quarantined lane"
    );
}

// Row: the success (or outcome) row cannot be appended on the worker path: the reply is
// unknown with `IntentOnly`, never `Recorded`, never a success; the lane is `Quarantined`.
#[test]
fn n7_row_a_failed_outcome_row_on_the_worker_is_unknown_intent_only() {
    let rig = run_case(
        Opts::door(),
        |rig| rig.world.refuse_success(),
        Want {
            tag: "pick_outcome_unknown|remote_outcome_unknown:intent_only",
            rows: &["#intent"],
            creates: 1,
            lane: LaneState::Quarantined,
        },
    );
    assert_eq!(
        reconcile(&rig.world.rows())
            .into_values()
            .collect::<Vec<_>>(),
        [Read::Unknown]
    );
}

// ===================================================================== AC-N3/N7 door codes

fn refusal(reply: PickReply) -> butler_lanes_refusal::Refusal {
    match reply {
        PickReply::Refused(refusal) => refusal,
        other => panic!("not a refusal: {}", tag(&other)),
    }
}

mod butler_lanes_refusal {
    pub use maos_bin::butler_lanes::PickRefusal as Refusal;
}

// AC-N3/N7 door codes: `pick_scope_refused`, `pick_out_of_range`, `pick_lane_busy` (all
// `Conflict`, nothing consumed), Reminder and Snooze succeeding while the Linear lane is busy,
// `no_pending_notification`. Plant: consume without the `seq` check / refusal after D5.
#[test]
fn n7_door_refusals_consume_nothing_and_local_picks_pass_a_busy_lane() {
    let mut opts = Opts::door();
    opts.graces = patient();
    let rig = Rig::new(opts);
    let park = rig.hooks.park("linear");
    let _release = Gate::guard(&park);
    rig.publish();

    rig.pause();
    let scope_refused = refusal(rig.pick(1));
    assert_eq!(scope_refused.code, "pick_scope_refused");
    assert!(scope_refused.conflict);
    assert!(rig.butler.last_notification().is_some(), "nothing consumed");
    rig.resume();

    assert_eq!(refusal(rig.pick(9)).code, "pick_out_of_range");
    assert!(rig.butler.last_notification().is_some(), "nothing consumed");

    // The first Linear pick parks its worker before the liveness check: the lane is busy.
    let first = rig.pick_later(1);
    park.wait_arrived(1);
    assert!(
        rig.butler.last_notification().is_none(),
        "the first pick consumed"
    );
    rig.publish();
    let busy = refusal(rig.pick(1));
    assert_eq!(busy.code, "pick_lane_busy");
    assert!(busy.conflict);
    assert!(
        rig.butler.last_notification().is_some(),
        "busy consumes nothing"
    );
    assert_eq!(rig.linear.requests(), 0);

    // Reminder and Snooze run locally and succeed while the Linear lane is busy.
    assert_eq!(tag(&rig.pick(2)), "completed|stub (live send v0.4)");
    rig.publish();
    assert_eq!(tag(&rig.pick(3)), "completed|snoozed");

    park.release();
    assert_eq!(tag(&first.wait()), "completed|written");
    rig.linear_reopened();
    assert_eq!(tag(&rig.pick(1)), "no_pending_notification");
    assert_eq!(rig.linear.create_issues(), 1);
}

#[test]
fn n7_door_an_unbound_principal_is_refused_before_anything_is_consumed() {
    let mut opts = Opts::door();
    opts.acceptance = false;
    let rig = Rig::new(opts);
    rig.publish();
    assert_eq!(tag(&rig.pick(1)), "principal_unbound");
    assert!(rig.butler.last_notification().is_some());
    assert_eq!(rig.linear.requests(), 0);
}

// ===================================================================== AC-N7 race and crash legs

// (i) A barrier inside the intent commit with the waiter at the wall. The reply is
// `pick_outcome_finalizing` (never `NotDispatched`), the lane is `Settling`, zero bodies are
// sent, the next admission is refused `pick_lane_settling`, and when the worker resumes it
// records the intent and then the closing `#not_dispatched` row, the lane reopening only
// after the lease acked. Plants: claim `NotDispatched` while the intent is `Pending`; set the
// lane `Settling` after the report.
#[test]
fn n7_i_a_barrier_inside_the_intent_commit_is_finalizing_then_closes_not_dispatched() {
    let rig = Rig::new(Opts::door());
    rig.publish();
    let lock = WriteLock::take(&rig.world);
    let pick = rig.pick_later(1);
    until("the worker to be inside the intent commit", || {
        rig.hooks
            .last_write_scope()
            .is_some_and(|scope| scope.intent_state() == IntentState::Pending)
    });
    rig.pause();
    let reply = pick.wait();
    assert_eq!(tag(&reply), "pick_outcome_finalizing");
    let scope = rig.hooks.last_write_scope().unwrap();
    assert_eq!(scope.claim_stage(), ClaimStage::Open, "no claim was made");
    assert!(!scope.may_have_sent());
    assert_eq!(rig.lane_state("linear"), LaneState::Settling);
    assert_eq!(rig.linear.create_issues(), 0, "zero bodies");
    assert!(
        rig.butler.last_notification().is_none(),
        "the decision is consumed"
    );

    // The next admission falls in the barrier window: refused, nothing consumed.
    rig.resume();
    rig.publish();
    assert_eq!(refusal(rig.pick(1)).code, "pick_lane_settling");
    assert!(rig.butler.last_notification().is_some());
    assert_eq!(rig.linear.create_issues(), 0);

    lock.release();
    rig.linear_reopened();
    rig.expect_intents(&["#intent", "#not_dispatched"]);
    assert_eq!(rig.linear.create_issues(), 0, "still zero bodies");
    assert_eq!(
        reconcile(&rig.world.rows())
            .into_values()
            .collect::<Vec<_>>(),
        [Read::Outcome("#not_dispatched".into())]
    );
    // The lane is open again and writes.
    assert_eq!(tag(&rig.pick(1)), "completed|written");
}

fn crash(script: Script) -> (Rig, PickReply) {
    let rig = Rig::new(Opts::door());
    script_write(&rig, script);
    rig.publish();
    let reply = rig.pick(1);
    (rig, reply)
}

fn assert_unknown_log(rig: &Rig) {
    assert_eq!(
        reconcile(&rig.world.rows())
            .into_values()
            .collect::<Vec<_>>(),
        [Read::Unknown],
        "an intent row without a closing row reads as unknown"
    );
}

// (ii) SCRIPTED BODY. The intent row is committed, the worker panics before `intent_committed`:
// the lane guard quarantines the lane, no claim is made, the reply is
// `pick_outcome_finalizing`, zero bodies, and the committed intent row reads unknown.
// Plant: remove the lane-guard `Drop` finalization (the case never resolves).
#[test]
fn n7_ii_a_worker_panic_before_intent_committed_quarantines_and_is_finalizing() {
    let (rig, reply) = crash(Script::PanicBeforeCommitted);
    assert_eq!(tag(&reply), "pick_outcome_finalizing");
    let scope = rig.hooks.last_write_scope().unwrap();
    assert_eq!(scope.intent_state(), IntentState::Pending);
    assert_eq!(scope.claim_stage(), ClaimStage::Open, "no claim");
    assert_eq!(rig.lane_state("linear"), LaneState::Quarantined);
    assert!(!rig.lane("linear").is_leased());
    assert_eq!(rig.linear.create_issues(), 0);
    rig.expect_intents(&["#intent"]);
    assert_unknown_log(&rig);
    // A quarantined lane refuses the next Linear write.
    rig.publish();
    assert_eq!(refusal(rig.pick(1)).code, "pick_lane_quarantined");
}

// SCRIPTED BODY. A worker panic holding a claim: the guard finalizes state-only, `Unknown`
// with `IntentOnly` (the marker is set), no I/O in `Drop`, the lane is quarantined.
#[test]
fn n7_a_worker_panic_holding_a_claim_is_unknown_intent_only() {
    let (rig, reply) = crash(Script::PanicHoldingClaim);
    assert_eq!(
        tag(&reply),
        "pick_outcome_unknown|remote_outcome_unknown:intent_only"
    );
    assert_eq!(rig.lane_state("linear"), LaneState::Quarantined);
    rig.expect_intents(&["#intent"]);
    assert_unknown_log(&rig);
}

// SCRIPTED BODY. A panic with no claim: `Unknown(IntentOnly)` only when `may_have_sent()`.
#[test]
fn n7_a_worker_panic_unclaimed_is_unknown_only_when_the_marker_is_set() {
    let (rig, reply) = crash(Script::PanicMarkerSet);
    assert_eq!(
        tag(&reply),
        "pick_outcome_unknown|remote_outcome_unknown:intent_only"
    );
    assert_eq!(rig.lane_state("linear"), LaneState::Quarantined);

    let (rig, reply) = crash(Script::PanicMarkerClear);
    assert_eq!(
        tag(&reply),
        "pick_not_dispatched|not_dispatched:cancelled",
        "the marker is clear: not dispatched"
    );
    assert_eq!(rig.lane_state("linear"), LaneState::Quarantined);
    rig.expect_intents(&["#intent"]);
    assert_unknown_log(&rig);
}

// The wall passes before the worker reaches P1 (intent `NotStarted`): the waiter claims
// `NotDispatched` with no row; the lane stays busy until the parked worker acks.
#[test]
fn n7_the_wall_before_any_intent_is_not_dispatched_with_no_row() {
    let rig = Rig::new(Opts::door());
    let park = rig.hooks.park("linear");
    let _release = Gate::guard(&park);
    rig.publish();
    let pick = rig.pick_later(1);
    park.wait_arrived(1);
    rig.pause();
    assert_eq!(
        tag(&pick.wait()),
        "pick_not_dispatched|not_dispatched:cancelled"
    );
    rig.expect_intents(&[]);
    assert_eq!(rig.linear.requests(), 0);
    assert!(rig.lane("linear").is_leased(), "the worker has not acked");
    park.release();
    rig.linear_reopened();
    assert_eq!(
        rig.linear.requests(),
        0,
        "the late worker loses and sends nothing"
    );
    assert_eq!(rig.world.mints(), 0);
}

// (iii) The intent is `Committed`, nothing was sent, the worker is hung before the marker:
// the waiter claims `NotDispatched` and its helper appends `#not_dispatched`. The lane is
// `Settling` until the hung worker acks; the late worker loses the claim and sends nothing.
#[test]
fn n7_iii_the_waiter_claims_not_dispatched_when_the_marker_is_clear() {
    let rig = Rig::new(Opts::door());
    rig.linear.set_hold(Hold::CallHungBeforeMarker);
    let _release = Gate::guard(&rig.linear.gate);
    rig.publish();
    let pick = rig.pick_later(1);
    rig.linear.gate.wait_arrived(1);
    let scope = rig.hooks.last_write_scope().unwrap();
    assert_eq!(scope.intent_state(), IntentState::Committed);
    assert!(!scope.may_have_sent());
    rig.pause();
    assert_eq!(
        tag(&pick.wait()),
        "pick_not_dispatched|not_dispatched:cancelled"
    );
    rig.expect_intents(&["#intent", "#not_dispatched"]);
    assert_eq!(rig.lane_state("linear"), LaneState::Settling);
    rig.resume();
    rig.publish();
    assert_eq!(refusal(rig.pick(1)).code, "pick_lane_settling");
    rig.linear.gate.release();
    rig.linear_reopened();
    rig.expect_intents(&["#intent", "#not_dispatched"]);
    assert_eq!(
        rig.linear.create_issues(),
        0,
        "no delivery after a lost claim"
    );
    assert_eq!(tag(&rig.pick(1)), "completed|written");
}

// (iii) the waiter's closing append FAILS: the reply stays `NotDispatched`, the lane is
// `Quarantined` (stderr `write-closing-unrecorded`), the log reads unknown, the late worker
// sends nothing and writes no second row. Plant: remove the waiter's claim.
#[test]
fn n7_iii_a_failed_closing_append_on_the_waiter_quarantines_and_the_log_reads_unknown() {
    let rig = Rig::new(Opts::door());
    rig.world.refuse_closing();
    rig.linear.set_hold(Hold::CallHungBeforeMarker);
    let _release = Gate::guard(&rig.linear.gate);
    rig.publish();
    let pick = rig.pick_later(1);
    rig.linear.gate.wait_arrived(1);
    rig.pause();
    assert_eq!(
        tag(&pick.wait()),
        "pick_not_dispatched|not_dispatched:cancelled"
    );
    assert_eq!(rig.lane_state("linear"), LaneState::Quarantined);
    rig.expect_intents(&["#intent"]);
    assert_unknown_log(&rig);
    // The next admission: quarantined, nothing consumed.
    rig.resume();
    rig.publish();
    assert_eq!(refusal(rig.pick(1)).code, "pick_lane_quarantined");
    assert!(rig.butler.last_notification().is_some());
    rig.linear.gate.release();
    until("the hung worker to ack", || !rig.lane("linear").is_leased());
    rig.expect_intents(&["#intent"]);
    assert_eq!(rig.linear.create_issues(), 0);
    assert_eq!(rig.lane_state("linear"), LaneState::Quarantined);
}

// (iii) The marker is SET and the peer hangs (ignores the close): the waiter claims `Unknown`,
// its helper appends `#unknown` (recorded); the late answer is discarded: one outcome row,
// one body. Plant: remove the waiter's `claim`/`begin_append` revocation (two rows).
#[test]
fn n7_iii_the_waiter_claims_unknown_when_the_marker_is_set_and_the_late_answer_is_discarded() {
    let rig = Rig::new(Opts::door());
    rig.linear.set_hold(Hold::CallHungAfterMarker);
    let _release = Gate::guard(&rig.linear.gate);
    rig.publish();
    let pick = rig.pick_later(1);
    rig.linear.gate.wait_arrived(1);
    assert!(rig.hooks.last_write_scope().unwrap().may_have_sent());
    rig.pause();
    assert_eq!(
        tag(&pick.wait()),
        "pick_outcome_unknown|remote_outcome_unknown:recorded"
    );
    rig.expect_intents(&["#intent", "#unknown"]);
    assert_eq!(rig.lane_state("linear"), LaneState::Settling);
    rig.linear.gate.release();
    rig.linear_reopened();
    rig.expect_intents(&["#intent", "#unknown"]);
    assert_eq!(rig.linear.create_issues(), 1, "exactly one body");
    assert_eq!(
        reconcile(&rig.world.rows())
            .into_values()
            .collect::<Vec<_>>(),
        [Read::Outcome("#unknown".into())]
    );
}

// A worker blocked in its outcome append (`Appending`) is never revoked: the waiter stops
// waiting (`pick_outcome_finalizing`, lane `Settling`) and the worker finalizes later.
// Plant: remove the `begin_append` revocation: the waiter would write a second row.
#[test]
fn n7_a_worker_blocked_in_its_outcome_append_is_finalizing_and_finishes_later() {
    let rig = Rig::new(Opts::door());
    let slot: Arc<Mutex<Option<WriteLock>>> = Arc::default();
    {
        let (world, slot) = (Arc::clone(&rig.world), Arc::clone(&slot));
        // Runs after the marker, before the answer: the intent row is long committed, the
        // outcome append will wait for the lock.
        *rig.linear.on_call.lock().unwrap() = Some(Arc::new(move || {
            *slot.lock().unwrap() = Some(WriteLock::take(&world));
        }));
    }
    rig.publish();
    let pick = rig.pick_later(1);
    until("the worker to block in the outcome append", || {
        rig.hooks
            .last_write_scope()
            .is_some_and(|scope| scope.claim_stage() == ClaimStage::Appending)
    });
    rig.pause();
    assert_eq!(tag(&pick.wait()), "pick_outcome_finalizing");
    assert_eq!(rig.lane_state("linear"), LaneState::Settling);
    rig.expect_intents(&["#intent"]);
    assert_eq!(rig.linear.create_issues(), 1);
    slot.lock().unwrap().take().expect("a lock").release();
    rig.linear_reopened();
    rig.expect_intents(&["#intent", ""]);
    assert_eq!(
        reconcile(&rig.world.rows())
            .into_values()
            .collect::<Vec<_>>(),
        [Read::Outcome(String::new())],
        "one outcome row, the worker's"
    );
}

// (v) Report, then the next admission, then an append HANG: the report is the conservative
// one, the lane is `Settling` before the report returned (the next write is refused, no body),
// and it reopens only after the append resolved AND the hung worker acked.
// Plant: set the lane `Settling` after the report.
#[test]
fn n7_v_report_then_next_admission_then_append_hang_keeps_the_lane_settling() {
    let rig = Rig::new(Opts::door());
    rig.linear.set_hold(Hold::CallHungBeforeMarker);
    let _release = Gate::guard(&rig.linear.gate);
    rig.publish();
    let pick = rig.pick_later(1);
    rig.linear.gate.wait_arrived(1);
    // The helper's closing append will block on the write lock.
    let lock = WriteLock::take(&rig.world);
    rig.pause();
    assert_eq!(
        tag(&pick.wait()),
        "pick_not_dispatched|not_dispatched:cancelled",
        "the report after the bound is the conservative one"
    );
    assert_eq!(rig.lane_state("linear"), LaneState::Settling);
    rig.expect_intents(&["#intent"]);
    rig.resume();
    rig.publish();
    assert_eq!(refusal(rig.pick(1)).code, "pick_lane_settling");
    assert_eq!(rig.linear.create_issues(), 0, "no new write started");
    // The hung worker acks while the append is still pending: the lane stays `Settling` and
    // a second pick still sends nothing.
    rig.linear.gate.release();
    until("the worker to ack", || !rig.lane("linear").is_leased());
    assert_eq!(rig.lane_state("linear"), LaneState::Settling);
    assert_eq!(refusal(rig.pick(1)).code, "pick_lane_settling");
    assert_eq!(rig.linear.create_issues(), 0, "no new write started");
    lock.release();
    until("the helper's closing row", || {
        rig.world.linear_intents().len() == 2
    });
    rig.linear_reopened();
    rig.expect_intents(&["#intent", "#not_dispatched"]);
    assert_eq!(tag(&rig.pick(1)), "completed|written");
}

// (a) H1 barrier. The waiter owns a claimed `Unknown` and is descheduled before its helper
// begins; the hung worker then returns (it loses the claim) and its lease is dropped. The lane
// must still refuse a second REAL pick (settling, nothing consumed, no request) until the
// waiter's append is recorded. Plant: take the lane's `reserve()` out of `settle` (the lane
// then reopens at the lease drop and the second pick sends a second `create_issue`).
#[test]
fn n7_h1_a_claimed_waiter_descheduled_before_its_helper_keeps_the_lane_settling() {
    let rig = Rig::new(Opts::door());
    rig.linear.set_hold(Hold::CallHungAfterMarker);
    let _release = Gate::guard(&rig.linear.gate);
    let claimed = Arc::new(Gate::default());
    let _claimed_release = Gate::guard(&claimed);
    *rig.hooks.claimed.lock().unwrap() = Some(Arc::clone(&claimed));
    rig.publish();
    let pick = rig.pick_later(1);
    rig.linear.gate.wait_arrived(1);
    assert!(rig.hooks.last_write_scope().unwrap().may_have_sent());
    rig.pause();
    claimed.wait_arrived(1);
    assert_eq!(
        rig.hooks.last_write_scope().unwrap().claim_stage(),
        ClaimStage::Held,
        "the waiter owns the claim and has not begun its helper"
    );
    // The worker returns and drops its lease while the waiter is parked.
    rig.linear.gate.release();
    until("the worker to ack", || !rig.lane("linear").is_leased());
    assert_eq!(rig.lane_state("linear"), LaneState::Settling);
    rig.resume();
    rig.publish();
    assert_eq!(refusal(rig.pick(1)).code, "pick_lane_settling");
    assert!(rig.butler.last_notification().is_some(), "nothing consumed");
    assert_eq!(rig.linear.create_issues(), 1, "no second write was sent");
    claimed.release();
    assert_eq!(
        tag(&pick.wait()),
        "pick_outcome_unknown|remote_outcome_unknown:recorded"
    );
    rig.linear_reopened();
    rig.expect_intents(&["#intent", "#unknown"]);
    assert_eq!(rig.linear.create_issues(), 1, "exactly one body");
}

// (b)/(c) H1: the reopen decision and the settlement are one locked state. The waiter's helper
// append is PENDING (a write lock) when the hung worker acks: the lane stays `Settling`, the
// second pick sends nothing, and the lane reopens only when the row is recorded. (There is no
// predicate-read/CAS window to place a barrier in: `try_reopen` runs under the lock that
// `reserve` takes; (a) places the barrier at the only interleaving that remains, a reservation
// held at the lease drop.) Plant: let `release` skip `try_reopen`'s `holds == 0` test.
#[test]
fn n7_h1_a_pending_helper_append_keeps_the_lane_settling_after_the_worker_acks() {
    let rig = Rig::new(Opts::door());
    rig.linear.set_hold(Hold::CallHungAfterMarker);
    let _release = Gate::guard(&rig.linear.gate);
    rig.publish();
    let pick = rig.pick_later(1);
    rig.linear.gate.wait_arrived(1);
    let lock = WriteLock::take(&rig.world);
    rig.pause();
    assert_eq!(
        tag(&pick.wait()),
        "pick_outcome_unknown|remote_outcome_unknown:intent_only",
        "the append did not resolve in the bound"
    );
    rig.linear.gate.release();
    until("the worker to ack", || !rig.lane("linear").is_leased());
    assert_eq!(rig.lane_state("linear"), LaneState::Settling);
    rig.resume();
    rig.publish();
    assert_eq!(refusal(rig.pick(1)).code, "pick_lane_settling");
    assert_eq!(rig.linear.create_issues(), 1, "no second write was sent");
    lock.release();
    rig.linear_reopened();
    rig.expect_intents(&["#intent", "#unknown"]);
    assert_eq!(rig.linear.create_issues(), 1);
}

// (iv) Repeated identical args, a crash between the second write's intent and its outcome:
// reconciliation pairs the rows by the canonical call id text, so the first write reads as its
// outcome and the second as unknown, though both carry the same payload. A second intent under
// one id is refused by the log (and would read unknown).
#[test]
fn n7_iv_identical_args_are_paired_by_call_id_and_the_crash_reads_unknown() {
    let rig = Rig::new(Opts::door());
    rig.publish();
    assert_eq!(tag(&rig.pick(1)), "completed|written");
    rig.publish();
    script_write(&rig, Script::PanicBeforeCommitted);
    assert_eq!(tag(&rig.pick(1)), "pick_outcome_finalizing");

    let rows = rig.world.linear_rows();
    assert_eq!(
        rows.iter()
            .map(|row| row.intent.as_str())
            .collect::<Vec<_>>(),
        [
            "mcp:linear/create_issue#intent",
            "mcp:linear/create_issue",
            "mcp:linear/create_issue#intent"
        ]
    );
    let (first, second) = (
        rows[0].call_id.clone().unwrap(),
        rows[2].call_id.clone().unwrap(),
    );
    assert_ne!(first, second, "one call id per write");
    assert!(CallId::parse(&first).is_ok() && CallId::parse(&second).is_ok());
    let read = reconcile(&rows);
    assert_eq!(read[&first], Read::Outcome(String::new()));
    assert_eq!(read[&second], Read::Unknown);
    // The second write's args are the first's: the same pick of the same notification.
    assert_eq!(rows[0].payload, rows[2].payload, "identical args");

    // A second intent under one id: whether the log takes it or refuses it, reconciliation
    // never reads that id as a clean outcome.
    let again = rig.world.tl.try_append_mcp_write_row(
        PID,
        Some(&[0u8; 32]),
        &first,
        "mcp:linear/create_issue#intent",
        &rows[0].payload,
        FrameOrigin::SpiritAuto,
    );
    let read = reconcile(&rig.world.linear_rows());
    if again.is_ok() {
        assert_eq!(read[&first], Read::Unknown, "two intents under one id");
    } else {
        assert_eq!(read[&first], Read::Outcome(String::new()));
    }
}

/// A client whose prepared write panics in `send`, before or after the inner send returned:
/// a worker panic inside the PRODUCTION job body (the adapter, the intent row, the permit and
/// the filled job cell are real).
struct PanicClient(Arc<dyn McpClient + Send + Sync>, bool);

struct PanicSend {
    inner: Box<dyn PreparedWrite>,
    after_send: bool,
}

impl McpClient for PanicClient {
    fn call(&self, server: &str, tool: &str, args: Value) -> Result<McpCallResponse, McpError> {
        self.0.call(server, tool, args)
    }

    fn prepare_write(
        &self,
        server: &str,
        tool: &str,
        args: Value,
    ) -> Result<Box<dyn PreparedWrite>, McpError> {
        Ok(Box::new(PanicSend {
            inner: self.0.prepare_write(server, tool, args)?,
            after_send: self.1,
        }))
    }
}

impl PreparedWrite for PanicSend {
    fn send(self: Box<Self>, permit: WritePermit) -> Result<McpCallResponse, McpError> {
        if self.after_send {
            let _ = self.inner.send(permit);
        }
        panic!("worker panic inside the production body");
    }
}

fn panicking_send(after_send: bool) -> (Rig, PickReply) {
    let rig = Rig::new(Opts::door());
    let wrap: ClientWrap = Arc::new(
        move |server: &str,
              client: Arc<dyn McpClient + Send + Sync>|
              -> Arc<dyn McpClient + Send + Sync> {
            if server == "linear" {
                Arc::new(PanicClient(client, after_send))
            } else {
                client
            }
        },
    );
    *rig.hooks.wrap.lock().unwrap() = Some(wrap);
    rig.publish();
    let reply = rig.pick(1);
    (rig, reply)
}

// A worker panic in the production body BEFORE the marker: the lane guard finalizes state-only
// (`NotDispatched`) with no I/O in `Drop`: the closing row is NOT written (the waiter has a
// filled job cell and WOULD append it if the guard had left the claim to it), the lane is
// quarantined and the log reads unknown. Plant: remove the lane-guard `Drop` finalization
// (the waiter then claims and appends `#not_dispatched`: the rows differ).
#[test]
fn n7_a_worker_panic_in_the_production_body_before_the_marker_is_closed_state_only() {
    let (rig, reply) = panicking_send(false);
    assert_eq!(tag(&reply), "pick_not_dispatched|not_dispatched:cancelled");
    assert_eq!(rig.lane_state("linear"), LaneState::Quarantined);
    assert!(!rig.lane("linear").is_leased());
    rig.expect_intents(&["#intent"]);
    assert_eq!(rig.linear.create_issues(), 0);
    assert_unknown_log(&rig);
}

// The same panic AFTER the request was sent: `Unknown(IntentOnly)` (the marker is set), still
// no row from `Drop`: the log reads unknown; the reply says `intent_only`, never `recorded`.
#[test]
fn n7_a_worker_panic_in_the_production_body_after_the_marker_is_unknown_intent_only() {
    let (rig, reply) = panicking_send(true);
    assert_eq!(
        tag(&reply),
        "pick_outcome_unknown|remote_outcome_unknown:intent_only"
    );
    assert_eq!(rig.lane_state("linear"), LaneState::Quarantined);
    rig.expect_intents(&["#intent"]);
    assert_eq!(rig.linear.create_issues(), 1, "the request was sent once");
    assert_unknown_log(&rig);
}

// ================================================== O4: published-object histories
//
// The door reads the Butler from the kernel's runtime cell (`live_scoped_identity` ->
// `Butler::from_runtime_handle`), never from a clone retained when a Butler was built or
// attached. Every history below swaps the SCB's runtime through the REAL
// `HotSwapCoordinator` (staging, swap-in on the candidate, commit under the map lock,
// auto-revert). The predecessor A and the successor B are told apart by their gate (each is
// attached through its own seam) and by the event names in their pending scenario, which reach
// the Linear write's title.
//
// Plant (retained clone), single file `butler_lanes.rs`: in `butler_spirit_obj` retain
// `butler.clone()` in a `static RETAINED: Mutex<Option<Butler>>` (the newest object built, as
// a seam keeping the last attached Butler would), and in `door_pick` replace
// `let Some(butler) = butler::Butler::from_runtime_handle(&*live.handle) else {` by reading
// `RETAINED` instead. The failed-stage test (B is built, never committed), the revert test and
// the swap-in-failure test redden; the commit test stays green (the newest object is live).

use maos_domain::hot_swap::{HotSwapError, PostSwapInvariantViolation};
use maos_kernel_core::halt::HaltRegistry;
use maos_kernel_core::hot_swap::HotSwapCoordinator;
use maos_kernel_core::iac::{IacBusAdapter, Mailbox};
use maos_kernel_core::journal::JournalAdapter;
use maos_kernel_core::scheduler::control_block::{
    make_spirit_obj_with_scoped_idle, ScopeRefusal, ScopedIdleHooks,
};
use maos_kernel_core::security::manifest::HotSwapManifestSection;

struct Swap {
    coordinator: HotSwapCoordinator,
    _tmp: tempfile::TempDir,
}

impl std::ops::Deref for Swap {
    type Target = HotSwapCoordinator;

    fn deref(&self) -> &HotSwapCoordinator {
        &self.coordinator
    }
}

fn swap_rig(rig: &Rig) -> Swap {
    init_monotonic_base();
    let tmp = tempfile::tempdir().unwrap();
    let tl = Arc::new(TransparencyLogAdapter::open_in_memory(NONCE));
    let journal = Arc::new(JournalAdapter::open(&tmp.path().join("journal.ndjson")).unwrap());
    let metrics = Arc::new(IacRtMetrics::new());
    let policy = Arc::new(PolicyTable::new());
    policy.mutate(|policy| {
        policy.manifest_scopes.insert(PID, Default::default());
    });
    let capability = Arc::new(CapabilityRegistryAdapter::new(
        Arc::new(RingCryptoProvider),
        Ed25519SigningKey::new([0; 32]),
        NONCE,
        policy,
        cap_audit::channel().0,
        CapQuotaTracker::new(),
        Arc::new(WorkingMemoryStore::new()),
        Arc::new(TelemetryStreamAdapter::default()),
    ));
    let iac = Arc::new(IacBusAdapter::new(
        Arc::new(Mailbox::new(Arc::clone(&metrics))),
        Arc::clone(&tl),
    ));
    let spirits = Arc::new(std::sync::RwLock::new(BTreeMap::from([(
        PID,
        Arc::clone(&rig.scb),
    )])));
    Swap {
        coordinator: HotSwapCoordinator::new(
            spirits,
            journal,
            tl,
            Arc::new(HaltRegistry::new()),
            capability,
            iac,
            Arc::new(rig.dispatcher.clone()),
            metrics,
            tmp.path().join("archives"),
        ),
        _tmp: tmp,
    }
}

fn successor_manifest(schema_version: Option<u32>) -> SpiritManifestBundle {
    SpiritManifestBundle {
        scheduling: SchedulingSection {
            priority_weight: 100,
            yield_every_polls: 64,
            idle_window_ms: 0,
        },
        lifecycle: LifecycleSection {
            enabled_hooks: ["on_idle", "snapshot", "on_swap_out", "on_swap_in"]
                .map(String::from)
                .to_vec(),
            telemetry: None,
        },
        hot_swap: schema_version.map(|state_schema_version| HotSwapManifestSection {
            state_schema_version,
            ..Default::default()
        }),
        class: Some(maos_manifest::ClassSection::for_worker(
            "butler".into(),
            "1.0.0".into(),
        )),
        ..Default::default()
    }
}

/// A successor built exactly as every Butler builder builds it.
fn successor(names: (&str, &str)) -> (Butler, Arc<dyn AnySpiritObj>) {
    let butler = door_butler_named(true, names);
    let obj = butler_spirit_obj(butler.clone());
    (butler, obj)
}

/// A scoped-idle Butler whose `on_swap_in` panics: a staged candidate that fails.
struct FailsSwapIn(Butler);

impl maos_spirit_abi::lifecycle::Spirit for FailsSwapIn {
    fn on_swap_in<'a>(
        &self,
        _ctx: &mut maos_spirit_abi::ctx::Ctx,
        _payload: &maos_spirit_abi::lifecycle::SwapInPayload<'a>,
    ) {
        panic!("swap-in refused by the candidate");
    }
}

fn failing_successor(names: (&str, &str)) -> (Butler, Arc<dyn AnySpiritObj>) {
    let butler = door_butler_named(true, names);
    let obj = make_spirit_obj_with_scoped_idle(
        FailsSwapIn(butler.clone()),
        ScopedIdleHooks {
            idle: |this, ctx, scope| {
                this.0.on_idle_scoped(
                    ctx,
                    &maos_bin::butler_lanes::ScopeFiring::new(Arc::clone(scope)),
                );
            },
            handle: |this| this.0.runtime_handle(),
        },
    );
    (butler, obj)
}

/// The Butler the door would act on now: from the kernel's runtime cell, as `door_pick` does.
fn door_identity(rig: &Rig) -> Butler {
    let live = HookDispatcher::live_scoped_identity(&rig.scb).expect("a live identity");
    Butler::from_runtime_handle(&*live.handle)
        .expect("a Butler")
        .clone()
}

fn is_butler(candidate: &Butler, expected: &Butler) -> bool {
    Arc::ptr_eq(candidate.gate(), expected.gate())
}

/// The title of the newest `create_issue` body the Linear server received.
fn last_title(rig: &Rig) -> String {
    let seen = rig
        .linear
        .log()
        .into_iter()
        .rfind(Seen::is_create_issue)
        .expect("a create_issue request");
    seen.json()["params"]["arguments"]["title"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn commit(rig: &Rig, swap: &Swap, rt: &tokio::runtime::Runtime, obj: Arc<dyn AnySpiritObj>) {
    let result = rt.block_on(swap.initiate_swap("spirit-7", &successor_manifest(None), obj));
    assert!(result.is_ok(), "the swap commits: {result:?}");
    assert!(generation(rig) > 0);
}

// (1) commit. After a committed swap the door acts on the NEW Butler: its gate, its pending
// notification; the predecessor's pending notification is untouched.
#[test]
fn o4_commit_the_door_acts_on_the_new_butler() {
    let mut opts = Opts::door();
    opts.graces = patient();
    let rig = Rig::new(opts);
    rig.publish();
    let swap = swap_rig(&rig);
    let rt = rt();
    let (b, obj) = successor(("succ-a", "succ-b"));
    commit(&rig, &swap, &rt, obj);

    let door = door_identity(&rig);
    assert!(is_butler(&door, &b), "the door's handle is the successor");
    assert!(!is_butler(&door, &rig.butler));
    assert!(door.last_notification().is_none(), "B has not fired yet");
    assert_eq!(tag(&rig.pick(1)), "no_pending_notification");

    let outcome = rig.fire();
    assert!(matches!(outcome, HookOutcome::Fired { .. }), "{outcome:?}");
    assert!(b.last_notification().is_some(), "B published");
    assert_eq!(tag(&rig.pick(1)), "completed|written");
    assert!(last_title(&rig).contains("succ-a"), "{}", last_title(&rig));
    assert!(b.last_notification().is_none(), "B's decision is consumed");
    assert!(
        rig.butler.last_notification().is_some(),
        "A's pending notification was never touched"
    );
}

// (2) failed stages. A successor that is built and attached but never committed is never
// returned: the door still acts on A, after two different failed stages (a cross-major
// schema with no migrator, then a staged candidate whose swap-in panics) while A stays live.
#[test]
fn o4_failed_stages_never_reach_the_door() {
    let mut opts = Opts::door();
    opts.graces = patient();
    let rig = Rig::new(opts);
    rig.publish();
    let swap = swap_rig(&rig);
    let rt = rt();

    let (b1, obj1) = successor(("fail-one-a", "fail-one-b"));
    let first =
        rt.block_on(swap.initiate_swap("spirit-7", &successor_manifest(Some(0x1_0001)), obj1));
    assert!(
        first.is_err(),
        "the cross-major swap with no migrator fails"
    );
    assert!(
        is_butler(&door_identity(&rig), &rig.butler),
        "A after stage 1"
    );
    assert!(!is_butler(&door_identity(&rig), &b1));

    let (b2, obj2) = failing_successor(("fail-two-a", "fail-two-b"));
    let second = rt.block_on(swap.initiate_swap("spirit-7", &successor_manifest(None), obj2));
    assert!(
        matches!(second, Err(HotSwapError::SwapInFailed { .. })),
        "{second:?}"
    );
    assert!(
        is_butler(&door_identity(&rig), &rig.butler),
        "A after stage 2"
    );
    assert!(!is_butler(&door_identity(&rig), &b2));
    assert_eq!(generation(&rig), 0, "nothing was published");

    // The door still picks on A: A's notification, A's names.
    assert_eq!(tag(&rig.pick(1)), "completed|written");
    assert!(last_title(&rig).contains("evt-a"), "{}", last_title(&rig));
    assert!(rig.butler.last_notification().is_none());
    assert!(b1.last_notification().is_none() && b2.last_notification().is_none());
}

// (3) revert. After a committed swap is reverted the door acts on the predecessor again.
#[test]
fn o4_revert_returns_the_predecessor_to_the_door() {
    let mut opts = Opts::door();
    opts.graces = patient();
    let rig = Rig::new(opts);
    rig.publish();
    let swap = swap_rig(&rig);
    let rt = rt();
    let (b, obj) = successor(("succ-a", "succ-b"));
    commit(&rig, &swap, &rt, obj);
    assert!(is_butler(&door_identity(&rig), &b));

    let violation = PostSwapInvariantViolation::halt_set_loss(vec!["lost-halt".into()])
        .expect("a nonempty halt id list");
    let reverted = rt.block_on(swap.auto_revert(PID, violation));
    assert!(reverted.is_ok(), "{reverted:?}");

    assert!(
        is_butler(&door_identity(&rig), &rig.butler),
        "after the revert the cell holds the predecessor"
    );
    assert_eq!(tag(&rig.pick(1)), "completed|written");
    assert!(last_title(&rig).contains("evt-a"), "{}", last_title(&rig));
    assert!(b.last_notification().is_none());
}

// M2. The operator door's precheck and its pick read the kernel's PUBLISHED runtime, never the
// last-attached seam Butler (a staged or failed successor can be it). A live, differently named
// successor staged and failed, then a committed successor reverted: the door still reaches A,
// and the pick consumes A's decision through the door's own reply mapping. Plant: gate
// `is_live_butler` (main.rs) on `seam.live_butler(pid)` again (witnessed by the daemon journey
// tests; this file has no seam to attach).
#[test]
fn o4_m2_the_door_precheck_follows_the_published_runtime_through_failed_stages_and_a_revert() {
    let mut opts = Opts::door();
    opts.graces = patient();
    let rig = Rig::new(opts);
    rig.publish();
    let swap = swap_rig(&rig);
    let rt = rt();
    let butler_class = |name: &str| name == "butler";
    assert!(maos_bin::butler_lanes::is_butler_scb(
        &rig.scb,
        butler_class
    ));

    let (b1, obj1) = failing_successor(("stage-fail-a", "stage-fail-b"));
    let failed = rt.block_on(swap.initiate_swap("spirit-7", &successor_manifest(None), obj1));
    assert!(failed.is_err(), "{failed:?}");
    assert!(maos_bin::butler_lanes::is_butler_scb(
        &rig.scb,
        butler_class
    ));
    assert!(is_butler(&door_identity(&rig), &rig.butler));

    let (b2, obj2) = successor(("succ-a", "succ-b"));
    commit(&rig, &swap, &rt, obj2);
    let violation = PostSwapInvariantViolation::halt_set_loss(vec!["lost-halt".into()])
        .expect("a nonempty halt id list");
    assert!(rt.block_on(swap.auto_revert(PID, violation)).is_ok());
    assert!(maos_bin::butler_lanes::is_butler_scb(
        &rig.scb,
        butler_class
    ));

    let outcome = maos_bin::butler_lanes::pick_outcome(rig.pick(1), "spirit-7", 1);
    match outcome {
        maos_control::OperatorOutcome::Completed(body) => {
            assert_eq!(body["effect"], "written", "{body}");
        }
        _ => panic!("A stays reachable through the door"),
    }
    assert!(last_title(&rig).contains("evt-a"), "{}", last_title(&rig));
    assert!(rig.butler.last_notification().is_none(), "A consumed");
    assert!(b1.last_notification().is_none() && b2.last_notification().is_none());
}

// (4) a swap between the identity read and the admission. `door_pick` has no seam between D1
// and D3, so this is witnessed at the two real calls it makes: the identity read before the
// swap is refused `Stale` at admission after it, and the door's NEXT pick (a fresh identity)
// acts on B. NOT witnessed: a swap landing between D1 and D3 INSIDE one `door_pick` call (no
// production seam there), so the `pick_scope_refused` reply for that interleaving is covered
// only by the refusal code test (`n7_door_refusals_…`, pause) and by this admission check.
#[test]
fn o4_a_swap_after_the_identity_read_is_refused_at_admission_and_consumes_nothing() {
    let mut opts = Opts::door();
    opts.graces = patient();
    let rig = Rig::new(opts);
    rig.publish();
    let stale = HookDispatcher::live_scoped_identity(&rig.scb).expect("identity");
    let swap = swap_rig(&rig);
    let rt = rt();
    let (b, obj) = successor(("succ-a", "succ-b"));
    commit(&rig, &swap, &rt, obj);

    let refused = rig.dispatcher.admit_operation_scope(&rig.scb, &stale);
    assert!(
        matches!(refused, Err(ScopeRefusal::Stale)),
        "the old identity no longer admits"
    );
    assert!(rig.butler.last_notification().is_some(), "nothing consumed");
    assert_eq!(rig.linear.requests(), 0);
    // A fresh read admits, and it is B's.
    let fresh = HookDispatcher::live_scoped_identity(&rig.scb).expect("identity");
    assert!(rig
        .dispatcher
        .admit_operation_scope(&rig.scb, &fresh)
        .is_ok());
    assert!(is_butler(
        Butler::from_runtime_handle(&*fresh.handle).unwrap(),
        &b
    ));
}

// H3. D3 admits the predecessor's scope, the Butler gate is held, the runtime is replaced and
// the successor publishes; when the gate is released the predecessor's `commit_pick` sees its
// dead firing INSIDE the gate: `pick_scope_refused`, no decision, no consume, no mint, no I/O,
// the successor's notification intact, the lane released. Plant: in `door_pick` D5 pass
// `&butler::UnscopedFiring::new(PID)` instead of `&ScopeFiring::new(Arc::clone(&firing))` to
// `commit_pick` (the predecessor then consumes and sends).
#[test]
fn o4_h3_a_scope_killed_between_admission_and_the_gate_consumes_nothing() {
    let mut opts = Opts::door();
    opts.graces = patient();
    let rig = Rig::new(opts);
    rig.publish();
    let swap = swap_rig(&rig);
    let rt = rt();
    let (b, obj) = successor(("succ-a", "succ-b"));

    let gate = Arc::clone(rig.butler.gate());
    let (held_tx, held_rx) = mpsc::channel::<()>();
    let (free_tx, free_rx) = mpsc::channel::<()>();
    let holder = thread::spawn(move || {
        gate.serialized(|| {
            held_tx.send(()).unwrap();
            let _ = free_rx.recv_timeout(WAIT);
        });
    });
    held_rx.recv_timeout(WAIT).expect("the gate is held");

    // The pick passes D3 and the lane lease, then waits at the gate in D5.
    let pick = rig.pick_later(1);
    until("the pick to take the lane", || {
        rig.lane("linear").is_leased()
    });
    commit(&rig, &swap, &rt, obj);
    let outcome = rig.fire();
    assert!(matches!(outcome, HookOutcome::Fired { .. }), "{outcome:?}");
    assert!(b.last_notification().is_some(), "the successor published");

    free_tx.send(()).unwrap();
    holder.join().unwrap();
    let reply = pick.wait();
    assert_eq!(refusal(reply).code, "pick_scope_refused");
    assert!(rig.butler.last_notification().is_some(), "A not consumed");
    assert!(b.last_notification().is_some(), "B's notification intact");
    assert_eq!(rig.linear.requests(), 0, "no I/O");
    assert_eq!(rig.world.mints(), 0, "no mint");
    rig.expect_intents(&[]);
    rig.linear_reopened();
}

// M1 (pinned contract, unchanged). A Linear pick with no Linear server configured is a local
// effect: `PickEffect::Refused`, the decision consumed, and the door reply is a COMPLETED
// operator outcome whose effect is `refused (mcp unconfigured)`. Nothing is sent.
#[test]
fn n7_m1_an_unconfigured_linear_pick_is_a_completed_door_reply_with_effect_refused() {
    let rig = Rig::new(Opts::door());
    rig.publish();
    let reply = door_pick(None, &rig.dispatcher, &rig.scb, 1, "deep");
    assert_eq!(tag(&reply), "completed|refused (mcp unconfigured)");
    match maos_bin::butler_lanes::pick_outcome(reply, "spirit-7", 1) {
        maos_control::OperatorOutcome::Completed(body) => {
            assert_eq!(body["effect"], "refused (mcp unconfigured)", "{body}");
            assert_eq!(body["action"], "linear_note", "{body}");
        }
        _ => panic!("the unconfigured Linear pick is a completed reply"),
    }
    assert!(rig.butler.last_notification().is_none(), "consumed");
    assert_eq!(rig.linear.requests(), 0);
}

// (5) unload. An unloaded runtime yields no identity and the door refuses the pick, consuming
// nothing.
#[test]
fn o4_an_unloaded_runtime_yields_no_identity_and_the_door_refuses() {
    let mut opts = Opts::door();
    opts.graces = patient();
    let rig = Rig::new(opts);
    rig.publish();
    rig.scb.try_transition(S::Running, S::Unloaded).unwrap();
    assert!(HookDispatcher::live_scoped_identity(&rig.scb).is_err());
    let refusal = refusal(rig.pick(1));
    assert_eq!(refusal.code, "pick_scope_refused");
    assert!(refusal.conflict);
    assert!(rig.butler.last_notification().is_some(), "nothing consumed");
    assert_eq!(rig.linear.requests(), 0);
}

fn generation(rig: &Rig) -> u64 {
    HookDispatcher::live_scoped_identity(&rig.scb)
        .expect("identity")
        .generation
}
