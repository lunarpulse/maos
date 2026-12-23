#![cfg(feature = "oauth")]
//! Story 23.9 slice S2b — the scoped call protocol of `maos-mcp` (AC-N3b, AC-N7 protocol leg).
//!
//! LABELLED CONTROL: every port here is a scripted fake (`Port` over `Fake`), not the real
//! resolver, the real timed HTTP or the real adapter graph; those are exercised in S3. The fake
//! port models only what the real scoped port promises: it runs `check_write` and `begin_write`
//! before it records a request (so the may-send marker is set exactly when a permit is armed and
//! a resource request is attempted), and a held exchange registers a socket the scope closes.
//! Every wait is bounded; there are no sleeps and no elapsed-time assertions.
//!
//! Plant map (each plant is one mutation at one anchor; the test named reaches the branch and
//! turns red):
//! (a) oauth `flight wait clamp`      -> `a_flight_waiter_past_its_wall_does_not_wait_for_the_leader` (in-crate)
//! (b) R1 guard                        -> `r1_a_modern_400_at_the_write_ends_the_call`
//! (c) R2 guard                        -> `r2_a_modern_rejection_on_a_cached_legacy_origin_ends_the_write`
//! (d) R3 guard                        -> `r3_an_expired_session_at_the_write_ends_the_call`
//! (e) R4 guard                        -> `r4_a_401_at_the_write_is_unknown_and_mints_nothing`
//! (f) R5 guard                        -> `r5_a_mutating_scope_never_walks_to_the_fallback_transport`
//! (g) post-marker classification      -> `every_post_marker_end_state_is_unknown_except_the_definitive_answers`
//! (h) `send` asks for a token         -> `send_uses_the_lease_it_was_prepared_with`
//! (i) no acquisition charge           -> `a_second_acquisition_in_one_scope_is_refused`
//! (j) no permit-to-scope validation   -> `a_permit_of_another_scope_sends_nothing`

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use maos_domain::ports::io_subsystem::{HttpExchange, IoError, IoSubsystemPort};
use maos_domain::ports::mcp::{
    CallId, CallScope, Channel, McpAttribution, McpError, McpRequest, McpResponse, McpTransportId,
    NotDispatchedReason, SocketCloser, WritePermit,
};
use maos_mcp::oauth::{Clock, OAuthClient, OAuthConfig};
use maos_mcp::transport::streamable_http::StreamableHttpTransport;
use maos_mcp::transport::{McpTransport, McpTransportError};
use maos_mcp::{McpClientImpl, McpServerEntry, PreparedWrite, ScopedIo};
use serde_json::{json, Value};

const RESOURCE: &str = "https://mcp.test/mcp";
const ISSUER: &str = "https://as.test";
const TOKEN: &str = "https://as.test/token";
const CHALLENGE: &str =
    "Bearer resource_metadata=\"https://mcp.test/.well-known/oauth-protected-resource/mcp\"";
const OK_CALL: &str = r#"{"jsonrpc":"2.0","id":1,"result":{"name":"create_issue","content":[{"type":"text","text":"created"}]}}"#;
const RESERVED: &str = r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32021,"message":"modern"}}"#;

// ------------------------------------------------------------------ the scripted server

#[derive(Clone, Debug)]
struct Seen {
    scope: u64,
    channel: Channel,
    url: String,
    get: bool,
    body: String,
    auth: Option<String>,
    headers: Vec<(String, String)>,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn method(&self) -> String {
        serde_json::from_str::<Value>(&self.body)
            .ok()
            .and_then(|value| value["method"].as_str().map(str::to_owned))
            .unwrap_or_default()
    }

    fn is_call(&self) -> bool {
        !self.get && self.url == RESOURCE && self.method() == "tools/call"
    }

    fn label(&self) -> String {
        if self.get {
            return if self.url.contains("protected-resource") {
                "GET prm".into()
            } else {
                "GET as".into()
            };
        }
        if self.url == TOKEN {
            return "POST token".into();
        }
        let era = if self.header("Mcp-Method").is_some() {
            "modern"
        } else {
            "legacy"
        };
        let auth = self
            .auth
            .as_deref()
            .and_then(|value| value.strip_prefix("Bearer "))
            .unwrap_or("none");
        format!("POST {} {era} {auth}", self.method())
    }
}

#[derive(Clone)]
enum Probe {
    Ok,
    NotFound,
    Reserved,
    Down,
}

#[derive(Clone)]
enum Reply {
    Json(u16, String),
    Typed403,
    /// A well-formed answer whose response header carries this value.
    Headed(String),
    /// A transport failure after the request was written.
    Fail,
    /// A transport failure after the marker, before any byte reached the server.
    FailBeforeBytes,
}

#[derive(Clone)]
struct Cfg {
    oauth: bool,
    legacy: bool,
    list: Probe,
    ping: Probe,
    expires_in: Option<u64>,
    call: Reply,
    expire_once: bool,
    connect_fail: bool,
    reject_call: bool,
    fail_probe_auth_once: bool,
}

impl Cfg {
    fn new(oauth: bool) -> Self {
        Self {
            oauth,
            legacy: false,
            list: Probe::Ok,
            ping: Probe::Ok,
            expires_in: Some(3600),
            call: Reply::Json(200, OK_CALL.into()),
            expire_once: false,
            connect_fail: false,
            reject_call: false,
            fail_probe_auth_once: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Probe,
    Discovery,
    Token,
    Initialize,
}

#[derive(Default)]
struct GateState {
    arrived: usize,
    released: bool,
    closed: HashSet<u64>,
}

/// A held exchange: parks until released, or until its scope closes the registered socket.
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
    fn hold(gate: &Arc<Gate>, scope: &CallScope) -> Result<(), IoError> {
        // Registered before the gate lock is taken: a cancelled scope closes the socket at
        // once, and the closer takes the gate lock.
        let registration = scope
            .register_socket(Box::new(GateCloser {
                gate: Arc::clone(gate),
                id: scope.id(),
            }))
            .map_err(|_| IoError::Transport("cancelled".into()))?;
        let mut state = gate.state.lock().unwrap();
        state.arrived += 1;
        gate.changed.notify_all();
        let limit = Instant::now() + Duration::from_secs(10);
        loop {
            if state.closed.contains(&scope.id()) {
                return Err(IoError::Transport("closed".into()));
            }
            if state.released {
                break;
            }
            let left = limit.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "a held exchange was never released");
            state = gate.changed.wait_timeout(state, left).unwrap().0;
        }
        drop(state);
        drop(registration);
        Ok(())
    }

    fn wait_arrived(&self, count: usize) {
        let limit = Instant::now() + Duration::from_secs(10);
        let mut state = self.state.lock().unwrap();
        while state.arrived < count {
            let left = limit.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "no exchange was held");
            state = self.changed.wait_timeout(state, left).unwrap().0;
        }
    }

    fn closed(&self, id: u64) -> bool {
        self.state.lock().unwrap().closed.contains(&id)
    }
}

struct Fake {
    cfg: Mutex<Cfg>,
    log: Mutex<Vec<Seen>>,
    valid: Mutex<HashSet<String>>,
    mints: AtomicUsize,
    hold: Mutex<Option<Stage>>,
    gate: Arc<Gate>,
}

fn answer(status: u16, body: &str, header: Option<String>) -> HttpExchange {
    HttpExchange {
        status,
        body: body.as_bytes().to_vec(),
        header,
    }
}

impl Fake {
    fn new(cfg: Cfg) -> Arc<Fake> {
        Arc::new(Fake {
            cfg: Mutex::new(cfg),
            log: Mutex::new(Vec::new()),
            valid: Mutex::new(HashSet::new()),
            mints: AtomicUsize::new(0),
            hold: Mutex::new(None),
            gate: Arc::new(Gate::default()),
        })
    }

    fn set(&self, change: impl FnOnce(&mut Cfg)) {
        change(&mut self.cfg.lock().unwrap());
    }

    fn cfg(&self) -> Cfg {
        self.cfg.lock().unwrap().clone()
    }

    fn log(&self) -> Vec<Seen> {
        self.log.lock().unwrap().clone()
    }

    fn labels(&self) -> Vec<String> {
        self.log().iter().map(Seen::label).collect()
    }

    fn calls(&self) -> usize {
        self.log().iter().filter(|seen| seen.is_call()).count()
    }

    fn mints(&self) -> usize {
        self.mints.load(Ordering::SeqCst)
    }

    fn count(&self, label: &str) -> usize {
        self.labels().iter().filter(|seen| *seen == label).count()
    }

    fn record(&self, seen: Seen) -> Seen {
        self.log.lock().unwrap().push(seen.clone());
        seen
    }

    /// The one-shot hold: parks the first request of `stage`.
    fn hold_if(&self, seen: &Seen, scope: &CallScope) -> Result<(), IoError> {
        let stage = if seen.get {
            Stage::Discovery
        } else if seen.url == TOKEN {
            Stage::Token
        } else if seen.method() == "initialize" {
            Stage::Initialize
        } else if seen.method() == "tools/list" {
            Stage::Probe
        } else {
            return Ok(());
        };
        let mut hold = self.hold.lock().unwrap();
        if *hold != Some(stage) {
            return Ok(());
        }
        *hold = None;
        drop(hold);
        Gate::hold(&self.gate, scope)
    }

    fn serve_get(&self, seen: &Seen) -> Result<Vec<u8>, IoError> {
        if seen.url.contains("oauth-protected-resource") {
            Ok(
                json!({"resource": RESOURCE, "authorization_servers": [ISSUER]})
                    .to_string()
                    .into_bytes(),
            )
        } else if seen.url.contains("oauth-authorization-server") {
            Ok(json!({
                "issuer": ISSUER,
                "token_endpoint": TOKEN,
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
        if seen.url == TOKEN {
            let number = self.mints.fetch_add(1, Ordering::SeqCst) + 1;
            let token = format!("tok-{number}");
            self.valid.lock().unwrap().insert(token.clone());
            let mut grant = json!({"access_token": token, "token_type": "Bearer"});
            if let Some(seconds) = cfg.expires_in {
                grant["expires_in"] = json!(seconds);
            }
            return answer(200, &grant.to_string(), None);
        }
        let request: Value = serde_json::from_str(&seen.body).unwrap_or(Value::Null);
        let method = request["method"].as_str().unwrap_or_default().to_owned();
        let id = request["id"].clone();
        let challenge = (response_header == "WWW-Authenticate").then(|| CHALLENGE.to_owned());
        if cfg.oauth {
            let accepted = seen
                .auth
                .as_deref()
                .and_then(|value| value.strip_prefix("Bearer "))
                .is_some_and(|token| self.valid.lock().unwrap().contains(token));
            let mut refused = !accepted || (cfg.reject_call && method == "tools/call");
            if method == "tools/list" && seen.auth.is_some() && cfg.fail_probe_auth_once {
                self.set(|cfg| cfg.fail_probe_auth_once = false);
                refused = true;
            }
            if refused {
                return answer(401, "", challenge);
            }
        }
        let modern = seen.header("Mcp-Method").is_some();
        if cfg.legacy && modern {
            return answer(400, "legacy only", None);
        }
        if method != "initialize" && seen.header("Mcp-Session-Id").is_some() && cfg.expire_once {
            self.set(|cfg| cfg.expire_once = false);
            return answer(404, "session expired", None);
        }
        let result =
            |value: Value| json!({"jsonrpc": "2.0", "id": id, "result": value}).to_string();
        let probe = |mode: &Probe| match mode {
            Probe::Ok => answer(200, &result(json!({})), None),
            Probe::NotFound => answer(
                200,
                &json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "no"}})
                    .to_string(),
                None,
            ),
            Probe::Reserved => answer(400, RESERVED, None),
            Probe::Down => answer(500, "", None),
        };
        match method.as_str() {
            "initialize" => answer(
                200,
                &result(json!({"protocolVersion": "2025-11-25", "capabilities": {}})),
                (response_header == "Mcp-Session-Id").then(|| "sess-1".to_owned()),
            ),
            "notifications/initialized" => answer(202, "", None),
            "tools/list" => probe(&cfg.list),
            "ping" => probe(&cfg.ping),
            "tools/call" => match &cfg.call {
                Reply::Json(status, body) => answer(*status, body, None),
                Reply::Typed403 => answer(
                    403,
                    "",
                    challenge.map(|_| "Bearer error=\"insufficient_scope\"".to_owned()),
                ),
                Reply::Headed(value) => answer(200, OK_CALL, Some(value.clone())),
                Reply::Fail | Reply::FailBeforeBytes => {
                    unreachable!("a failed call is decided before it is served")
                }
            },
            _ => answer(404, "", None),
        }
    }
}

/// The scoped port: the real contract (`check_write`, then `begin_write`, then the request).
struct Port {
    fake: Arc<Fake>,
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
        Ok(self.fake.record(Seen {
            scope: self.scope.id(),
            channel: self.channel,
            url: url.to_owned(),
            get,
            body: String::from_utf8_lossy(body).into_owned(),
            auth,
            headers: headers
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
        }))
    }
}

impl IoSubsystemPort for Port {
    fn http_get(&self, url: &str) -> Result<Vec<u8>, IoError> {
        let seen = self.enter(true, url, b"", &[])?;
        self.fake.hold_if(&seen, &self.scope)?;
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
        let cfg = self.fake.cfg();
        let is_call = std::str::from_utf8(body).is_ok_and(|text| text.contains("\"tools/call\""));
        if self.channel == Channel::Resource && cfg.connect_fail {
            // Before any write attempt: the marker stays false.
            return Err(IoError::Transport("connect".into()));
        }
        if is_call && matches!(cfg.call, Reply::FailBeforeBytes) {
            self.scope
                .check_write(self.channel)
                .map_err(|_| IoError::Transport("cancelled".into()))?;
            self.scope
                .begin_write(self.channel)
                .map_err(|_| IoError::Transport("cancelled".into()))?;
            return Err(IoError::Transport("reset before the first byte".into()));
        }
        let seen = self.enter(false, url, body, headers)?;
        if is_call && matches!(cfg.call, Reply::Fail) {
            return Err(IoError::Transport("reset after the request".into()));
        }
        self.fake.hold_if(&seen, &self.scope)?;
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

#[derive(Default)]
struct ManualClock(AtomicU64);

impl ManualClock {
    fn advance(&self, seconds: u64) {
        self.0.fetch_add(seconds, Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Duration {
        Duration::from_secs(self.0.load(Ordering::SeqCst))
    }
}

/// A non-HTTP transport with a scoped form that counts the requests it is given.
struct Stub {
    calls: Arc<AtomicUsize>,
}

impl McpTransport for Stub {
    fn invoke(&self, request: McpRequest) -> Result<McpResponse, McpTransportError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(McpResponse::new(
            json!({"content": []}),
            false,
            McpAttribution::new(request.server, McpTransportId::Sse, request.tool),
        ))
    }

    fn id(&self) -> McpTransportId {
        McpTransportId::Sse
    }

    fn scoped(&self, _: &ScopedIo) -> Option<Arc<dyn McpTransport>> {
        Some(Arc::new(Stub {
            calls: Arc::clone(&self.calls),
        }))
    }
}

/// A transport with no scoped form.
struct Plain;

impl McpTransport for Plain {
    fn invoke(&self, _: McpRequest) -> Result<McpResponse, McpTransportError> {
        Err(McpTransportError::Transport("plain".into()))
    }

    fn id(&self) -> McpTransportId {
        McpTransportId::Stdio
    }
}

struct Env {
    fake: Arc<Fake>,
    client: McpClientImpl,
    clock: Arc<ManualClock>,
    fallback_calls: Arc<AtomicUsize>,
    oauth: bool,
}

fn port(
    fake: &Arc<Fake>,
    scope: &CallScope,
    channel: Channel,
) -> maos_domain::outbound::PolicedPort {
    maos_domain::outbound::fixture::policed(Port {
        fake: Arc::clone(fake),
        scope: scope.clone(),
        channel,
    })
}

impl Env {
    fn new(cfg: Cfg) -> Env {
        Env::build(cfg, false)
    }

    fn with_fallback(cfg: Cfg) -> Env {
        Env::build(cfg, true)
    }

    fn build(cfg: Cfg, fallback: bool) -> Env {
        let oauth = cfg.oauth;
        let fake = Fake::new(cfg);
        let clock = Arc::new(ManualClock::default());
        let dead = maos_domain::outbound::fixture::policed(Dead);
        let http = if oauth {
            let client = OAuthClient::new(
                OAuthConfig::new(
                    RESOURCE.into(),
                    ISSUER.into(),
                    "client-id".into(),
                    "client-secret".into(),
                ),
                dead.clone(),
                Arc::clone(&clock) as Arc<dyn Clock>,
                Duration::from_secs(10),
            )
            .unwrap();
            StreamableHttpTransport::with_oauth(dead, client).unwrap()
        } else {
            StreamableHttpTransport::new(dead, RESOURCE.into(), Some("static-bearer".into()))
        };
        let fallback_calls = Arc::new(AtomicUsize::new(0));
        let mut transports: BTreeMap<McpTransportId, Arc<dyn McpTransport>> = BTreeMap::new();
        transports.insert(McpTransportId::StreamableHttp, Arc::new(http));
        if fallback {
            transports.insert(
                McpTransportId::Sse,
                Arc::new(Stub {
                    calls: Arc::clone(&fallback_calls),
                }),
            );
        }
        let servers = BTreeMap::from([(
            "linear".to_owned(),
            McpServerEntry {
                name: "linear".into(),
                transport: McpTransportId::StreamableHttp,
                fallback_transport: fallback.then_some(McpTransportId::Sse),
            },
        )]);
        let client =
            McpClientImpl::new(transports, McpTransportId::StreamableHttp, servers).unwrap();
        Env {
            fake,
            client,
            clock,
            fallback_calls,
            oauth,
        }
    }

    fn view(&self, scope: &CallScope) -> ScopedIo {
        ScopedIo {
            scope: scope.clone(),
            resource: port(&self.fake, scope, Channel::Resource),
            oauth: self.oauth.then(|| port(&self.fake, scope, Channel::Auth)),
        }
    }

    fn prepare(&self, scope: &CallScope) -> Result<Box<dyn PreparedWrite>, McpError> {
        self.client.scoped(self.view(scope)).prepare_write(
            "linear",
            "create_issue",
            json!({"title": "t"}),
        )
    }

    /// What the adapter does: prepare, intent row, permit, the one send.
    fn write(&self, scope: &CallScope) -> Result<McpResponse, McpError> {
        let prepared = self.prepare(scope)?;
        prepared.send(arm(scope))
    }
}

fn scope(seconds: u64) -> CallScope {
    CallScope::new(
        Instant::now() + Duration::from_secs(seconds),
        true,
        CallId::generate(),
    )
}

fn read_scope() -> CallScope {
    CallScope::new(
        Instant::now() + Duration::from_secs(30),
        false,
        CallId::generate(),
    )
}

/// The adapter's P2 to P5: the intent row is committed, then the permit is armed.
fn arm(scope: &CallScope) -> WritePermit {
    scope.begin_intent().unwrap();
    scope.intent_committed();
    scope.arm_write().unwrap()
}

fn prepared(result: Result<Box<dyn PreparedWrite>, McpError>) -> Box<dyn PreparedWrite> {
    match result {
        Ok(prepared) => prepared,
        Err(error) => panic!("prepare refused: {error:?}"),
    }
}

fn refused(result: Result<Box<dyn PreparedWrite>, McpError>) -> NotDispatchedReason {
    match result {
        Err(McpError::NotDispatched(reason)) => reason,
        Err(other) => panic!("not a NotDispatched refusal: {other:?}"),
        Ok(_) => panic!("prepare was expected to refuse"),
    }
}

fn not_dispatched(result: Result<McpResponse, McpError>) -> NotDispatchedReason {
    match result {
        Err(McpError::NotDispatched(reason)) => reason,
        other => panic!("not a NotDispatched reply: {other:?}"),
    }
}

// ------------------------------------------------------------------ the cold sequences

// Catches: a probe that sends the mutating body early, mints twice, or skips the 401 round.
#[test]
fn cold_modern_oauth_probes_once_mints_once_and_sends_one_mutating_post() {
    let env = Env::new(Cfg::new(true));
    let scope = scope(30);
    let prepared = prepared(env.prepare(&scope));
    assert_eq!(
        env.fake.labels(),
        [
            "POST tools/list modern none",
            "GET prm",
            "GET as",
            "POST token",
            "POST tools/list modern tok-1",
        ]
    );
    assert_eq!(env.fake.calls(), 0, "no mutating body before the permit");
    assert!(!scope.may_have_sent());
    let response = prepared.send(arm(&scope)).expect("answered");
    assert!(!response.is_error);
    assert_eq!(
        env.fake.labels().last().unwrap(),
        "POST tools/call modern tok-1"
    );
    assert_eq!((env.fake.calls(), env.fake.mints()), (1, 1));
    assert!(scope.may_have_sent());
    let log = env.fake.log();
    for seen in &log {
        let want = if seen.get || seen.url == TOKEN {
            Channel::Auth
        } else {
            Channel::Resource
        };
        assert_eq!(seen.channel, want, "{}", seen.label());
    }
    assert!(log.last().unwrap().body.contains("create_issue"));
}

// Catches: the legacy fallback of the probe skipping `initialize`, or the write using the
// modern shape on a legacy origin.
#[test]
fn cold_legacy_oauth_probes_through_initialize_and_sends_one_legacy_post() {
    let mut cfg = Cfg::new(true);
    cfg.legacy = true;
    let env = Env::new(cfg);
    let scope = scope(30);
    let prepared = prepared(env.prepare(&scope));
    assert_eq!(
        env.fake.labels(),
        [
            "POST tools/list modern none",
            "GET prm",
            "GET as",
            "POST token",
            "POST tools/list modern tok-1",
            "POST initialize legacy tok-1",
            "POST notifications/initialized legacy tok-1",
            "POST tools/list legacy tok-1",
        ]
    );
    assert_eq!(env.fake.calls(), 0);
    prepared.send(arm(&scope)).expect("answered");
    assert_eq!(
        env.fake.labels().last().unwrap(),
        "POST tools/call legacy tok-1"
    );
    assert_eq!((env.fake.calls(), env.fake.mints()), (1, 1));
    let call = env.fake.log().pop().unwrap();
    assert_eq!(call.header("Mcp-Session-Id"), Some("sess-1"));
}

// Catches: a warm call (era and token known) probing anyway, or the probe being skipped cold.
#[test]
fn a_warm_write_sends_nothing_before_the_permit() {
    let env = Env::new(Cfg::new(true));
    env.write(&scope(30)).expect("cold write");
    let before = env.fake.log().len();
    let second = scope(30);
    let prepared = prepared(env.prepare(&second));
    assert_eq!(env.fake.log().len(), before, "era and token were known");
    prepared.send(arm(&second)).expect("warm write");
    assert_eq!(
        env.fake.labels()[before..],
        ["POST tools/call modern tok-1"]
    );
    assert_eq!(env.fake.mints(), 1);
}

// ---------------------------------------------------------------- cancelled cold probes

fn cancelled_cold_probe(stage: Stage, legacy: bool) {
    let mut cfg = Cfg::new(true);
    cfg.legacy = legacy;
    let env = Arc::new(Env::new(cfg));
    *env.fake.hold.lock().unwrap() = Some(stage);
    let scope = scope(30);
    let worker = {
        let env = Arc::clone(&env);
        let scope = scope.clone();
        std::thread::spawn(move || env.prepare(&scope))
    };
    env.fake.gate.wait_arrived(1);
    scope.cancel();
    let result = worker.join().unwrap();
    assert_eq!(refused(result), NotDispatchedReason::Cancelled);
    assert!(!scope.may_have_sent());
    assert_eq!(env.fake.calls(), 0, "no mutating byte");
    assert!(
        env.fake.gate.closed(scope.id()),
        "cancel closed the held socket"
    );
}

// Catches: a probe that ignores cancel while its 401 is in flight.
#[test]
fn a_cancel_during_the_first_probe_leaves_the_write_undispatched() {
    cancelled_cold_probe(Stage::Probe, false);
}

// Catches: discovery that keeps a held GET alive past cancel.
#[test]
fn a_cancel_during_discovery_leaves_the_write_undispatched() {
    cancelled_cold_probe(Stage::Discovery, false);
}

// Catches: a token exchange socket the scope cannot close.
#[test]
fn a_cancel_during_the_token_exchange_leaves_the_write_undispatched() {
    cancelled_cold_probe(Stage::Token, false);
}

// Catches: `initialize` ignoring cancel on the legacy leg of the probe.
#[test]
fn a_cancel_during_initialize_leaves_the_write_undispatched() {
    cancelled_cold_probe(Stage::Initialize, true);
}

// Catches: a deadline that is not checked before the probe starts.
#[test]
fn a_wall_already_passed_sends_nothing() {
    let env = Env::new(Cfg::new(true));
    let expired = CallScope::new(Instant::now(), true, CallId::generate());
    assert_eq!(
        refused(env.prepare(&expired)),
        NotDispatchedReason::WallPassed
    );
    assert!(env.fake.log().is_empty());
}

// Catches: a cancelled leader publishing a token, a waiter that cannot lead after it, or a
// scope charged twice. Either interleaving of the two scopes satisfies every assertion (the
// in-crate test pins the waiter path deterministically).
#[test]
fn two_scopes_with_one_cancelled_leader_each_acquire_at_most_once() {
    let env = Arc::new(Env::new(Cfg::new(true)));
    *env.fake.hold.lock().unwrap() = Some(Stage::Token);
    let (a, b) = (scope(30), scope(30));
    let first = {
        let (env, a) = (Arc::clone(&env), a.clone());
        std::thread::spawn(move || env.prepare(&a))
    };
    env.fake.gate.wait_arrived(1);
    let second = {
        let (env, b) = (Arc::clone(&env), b.clone());
        std::thread::spawn(move || env.prepare(&b))
    };
    a.cancel();
    assert_eq!(
        refused(first.join().unwrap()),
        NotDispatchedReason::Cancelled
    );
    let prepared_b = prepared(second.join().unwrap());
    let token_posts = |id: u64| {
        env.fake
            .log()
            .iter()
            .filter(|seen| seen.url == TOKEN && seen.scope == id)
            .count()
    };
    assert_eq!(token_posts(a.id()), 1, "the cancelled leader tried once");
    assert_eq!(
        token_posts(b.id()),
        1,
        "the waiter led one, charged to itself"
    );
    assert_eq!(
        env.fake.mints(),
        1,
        "the cancelled leader published nothing"
    );
    assert!(a.try_charge_acquisition().is_err());
    assert!(b.try_charge_acquisition().is_err());
    prepared_b.send(arm(&b)).expect("the waiter's write");
    assert!(!a.may_have_sent());
}

// ------------------------------------------------------------------ replay sites R1 to R5

// R1 (plant b). Catches: a modern 400 at the write falling back to `initialize` and resending.
#[test]
fn r1_a_modern_400_at_the_write_ends_the_call() {
    let env = Env::new(Cfg::new(false));
    env.write(&scope(30)).expect("the first write answers");
    env.fake
        .set(|cfg| cfg.call = Reply::Json(400, "plain bad request".into()));
    let before = env.fake.log().len();
    let result = env.write(&scope(30));
    assert!(
        matches!(result, Err(McpError::RemoteOutcomeUnknown(_))),
        "{result:?}"
    );
    assert_eq!(
        env.fake.labels()[before..],
        ["POST tools/call modern static-bearer"],
        "the 400 ended the call: no initialize, no resend"
    );
    // The stale era is forgotten: the next write probes afresh.
    let third = scope(30);
    prepared(env.prepare(&third));
    assert_eq!(
        env.fake.labels().last().unwrap(),
        "POST tools/list modern static-bearer"
    );
}

// R2 (plant c). Catches: a modern rejection on a cached-legacy origin re-sending the call
// as a modern one.
#[test]
fn r2_a_modern_rejection_on_a_cached_legacy_origin_ends_the_write() {
    let mut cfg = Cfg::new(false);
    cfg.legacy = true;
    let env = Env::new(cfg);
    env.write(&scope(30)).expect("the first write answers");
    env.fake
        .set(|cfg| cfg.call = Reply::Json(400, RESERVED.into()));
    let before = env.fake.log().len();
    let result = env.write(&scope(30));
    assert!(
        matches!(result, Err(McpError::RemoteOutcomeUnknown(_))),
        "{result:?}"
    );
    assert_eq!(
        env.fake.labels()[before..],
        ["POST tools/call legacy static-bearer"],
        "one legacy request, no modern resend"
    );
}

// R3 (plant d). Catches: a 404 for an expired session at the write re-initializing and resending.
#[test]
fn r3_an_expired_session_at_the_write_ends_the_call() {
    let mut cfg = Cfg::new(false);
    cfg.legacy = true;
    let env = Env::new(cfg);
    let scope = scope(30);
    let prepared = prepared(env.prepare(&scope));
    assert_eq!(env.fake.count("POST initialize legacy static-bearer"), 1);
    env.fake.set(|cfg| cfg.expire_once = true);
    let result = prepared.send(arm(&scope));
    assert!(
        matches!(result, Err(McpError::RemoteOutcomeUnknown(_))),
        "{result:?}"
    );
    assert_eq!(env.fake.calls(), 1, "the one mutating request");
    assert_eq!(
        env.fake.count("POST initialize legacy static-bearer"),
        1,
        "no second session"
    );
}

// R4 (plant e). Catches: a 401 at the write being retried with a second token.
#[test]
fn r4_a_401_at_the_write_is_unknown_and_mints_nothing() {
    let env = Env::new(Cfg::new(true));
    env.write(&scope(30)).expect("the first write answers");
    env.fake.set(|cfg| cfg.reject_call = true);
    let before = env.fake.log().len();
    let result = env.write(&scope(30));
    assert!(
        matches!(result, Err(McpError::RemoteOutcomeUnknown(_))),
        "{result:?}"
    );
    assert_eq!(
        env.fake.labels()[before..],
        ["POST tools/call modern tok-1"],
        "one request, no token request, no resend"
    );
    assert_eq!(env.fake.mints(), 1);
}

// R5 (plant f). Catches: a mutating call walking to the fallback transport; and, as the read
// control, a guard that disables the fallback for reads too.
#[test]
fn r5_a_mutating_scope_never_walks_to_the_fallback_transport() {
    let env = Env::with_fallback(Cfg::new(false));
    let write_scope = scope(30);
    let client = env.client.scoped(env.view(&write_scope));
    // The primary transport sends nothing without `prepare_write`; it fails, and the
    // fallback is configured.
    let result = client.call("linear", "create_issue", json!({"title": "t"}));
    assert!(matches!(result, Err(McpError::Transport(_))), "{result:?}");
    assert_eq!(env.fallback_calls.load(Ordering::SeqCst), 0);
    assert_eq!(env.fake.calls(), 0);
    // `prepare_write` never walks either: the primary's probe fails, the fallback sees nothing.
    let probe_scope = scope(30);
    env.fake.set(|cfg| cfg.list = Probe::Down);
    assert_eq!(
        refused(env.prepare(&probe_scope)),
        NotDispatchedReason::ProbeFailed
    );
    assert_eq!(env.fallback_calls.load(Ordering::SeqCst), 0);
    // Control: a read whose primary fails walks to the fallback as before.
    env.fake.set(|cfg| cfg.connect_fail = true);
    let reader = env.client.scoped(env.view(&read_scope()));
    reader
        .call("linear", "list_issues", json!({}))
        .expect("the read falls back");
    assert_eq!(env.fallback_calls.load(Ordering::SeqCst), 1);
}

// Reads keep today's replays (R1 and R3 for a read).
#[test]
fn reads_keep_their_replays() {
    let mut cfg = Cfg::new(false);
    cfg.legacy = true;
    let env = Env::new(cfg);
    let reader = env.client.scoped(env.view(&read_scope()));
    reader
        .call("linear", "list_issues", json!({}))
        .expect("modern 400 -> initialize -> legacy call");
    assert_eq!(
        env.fake.labels(),
        [
            "POST tools/call modern static-bearer",
            "POST initialize legacy static-bearer",
            "POST notifications/initialized legacy static-bearer",
            "POST tools/call legacy static-bearer",
        ]
    );
    env.fake.set(|cfg| cfg.expire_once = true);
    let before = env.fake.log().len();
    env.client
        .scoped(env.view(&read_scope()))
        .call("linear", "list_issues", json!({}))
        .expect("a 404 re-initializes and resends a read");
    assert_eq!(
        env.fake.labels()[before..],
        [
            "POST tools/call legacy static-bearer",
            "POST initialize legacy static-bearer",
            "POST notifications/initialized legacy static-bearer",
            "POST tools/call legacy static-bearer",
        ]
    );
}

// ------------------------------------------------------------- the classification table

enum Want {
    Answered,
    IsError,
    ServerError(i32),
    Unknown,
}

fn assert_class(name: &str, want: &Want, result: &Result<McpResponse, McpError>) {
    let ok = match (want, result) {
        (Want::Answered, Ok(response)) => !response.is_error,
        (Want::IsError, Ok(response)) => response.is_error,
        (Want::ServerError(code), Err(McpError::ServerError { code: got, .. })) => got == code,
        (Want::Unknown, Err(McpError::RemoteOutcomeUnknown(_))) => true,
        _ => false,
    };
    assert!(ok, "{name}: {result:?}");
}

fn status(code: u16) -> Reply {
    Reply::Json(code, String::new())
}

// (plant g) Catches: a post-marker end state classified as definitive or as not dispatched:
// the table is closed, everything not listed definitive is unknown.
#[test]
fn every_post_marker_end_state_is_unknown_except_the_definitive_answers() {
    let is_error = r#"{"jsonrpc":"2.0","id":1,"result":{"isError":true,"content":[]}}"#;
    let rpc_error = r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"bad"}}"#;
    let rows: Vec<(&str, Reply, Want)> = vec![
        (
            "200 answer",
            Reply::Json(200, OK_CALL.into()),
            Want::Answered,
        ),
        (
            "200 isError",
            Reply::Json(200, is_error.into()),
            Want::IsError,
        ),
        (
            "JSON-RPC error",
            Reply::Json(200, rpc_error.into()),
            Want::ServerError(-32602),
        ),
        ("1xx", status(100), Want::Unknown),
        ("202 empty", status(202), Want::Unknown),
        ("302", status(302), Want::Unknown),
        ("400 generic", Reply::Json(400, "bad".into()), Want::Unknown),
        (
            "400 reserved",
            Reply::Json(400, RESERVED.into()),
            Want::Unknown,
        ),
        ("401", status(401), Want::Unknown),
        ("403", status(403), Want::Unknown),
        ("404", status(404), Want::Unknown),
        ("409", status(409), Want::Unknown),
        ("422", status(422), Want::Unknown),
        ("500", status(500), Want::Unknown),
        ("503", status(503), Want::Unknown),
        (
            "undecodable",
            Reply::Json(200, "not json".into()),
            Want::Unknown,
        ),
        (
            "mismatched id",
            Reply::Json(
                200,
                r#"{"jsonrpc":"2.0","id":99,"result":{"content":[]}}"#.into(),
            ),
            Want::Unknown,
        ),
        (
            "unexpected envelope",
            Reply::Json(200, "[1,2]".into()),
            Want::Unknown,
        ),
        (
            "result is not an object",
            Reply::Json(200, r#"{"jsonrpc":"2.0","id":1,"result":5}"#.into()),
            Want::Unknown,
        ),
        (
            "error without a code",
            Reply::Json(
                200,
                r#"{"jsonrpc":"2.0","id":1,"error":{"message":"x"}}"#.into(),
            ),
            Want::Unknown,
        ),
        ("disconnect after the request", Reply::Fail, Want::Unknown),
        (
            "failure after the marker, before any byte",
            Reply::FailBeforeBytes,
            Want::Unknown,
        ),
    ];
    for (name, reply, want) in rows {
        let env = Env::new(Cfg::new(false));
        let scope = scope(30);
        let prepared = prepared(env.prepare(&scope));
        env.fake.set(|cfg| cfg.call = reply.clone());
        let result = prepared.send(arm(&scope));
        assert_class(name, &want, &result);
        assert!(scope.may_have_sent(), "{name}: the marker was set");
        let attempted = usize::from(!matches!(reply, Reply::FailBeforeBytes));
        assert_eq!(env.fake.calls(), attempted, "{name}: one request at most");
    }
}

// Catches: a typed 403, a credential-reflecting body or a 401 on an OAuth server being
// narrowed to a definitive refusal.
#[test]
fn oauth_post_marker_rows_are_unknown() {
    let rows = [
        ("typed 403", Reply::Typed403),
        ("generic 403", status(403)),
        ("401", status(401)),
        (
            "credential-reflecting body",
            Reply::Json(
                200,
                r#"{"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"tok-1"}]}}"#
                    .into(),
            ),
        ),
    ];
    for (name, reply) in rows {
        let env = Env::new(Cfg::new(true));
        let scope = scope(30);
        let prepared = prepared(env.prepare(&scope));
        env.fake.set(|cfg| cfg.call = reply);
        let result = prepared.send(arm(&scope));
        assert_class(name, &Want::Unknown, &result);
        assert!(scope.may_have_sent(), "{name}");
        assert_eq!(env.fake.calls(), 1, "{name}: no resend");
        assert_eq!(env.fake.mints(), 1, "{name}: no second token");
    }
}

const BEARER: &str = "static-bearer";

/// One static-bearer write whose call answers `reply`: the typed outcome, one body sent,
/// the marker set, and no diagnostic of the error naming the bearer.
fn static_write_is_unknown(name: &str, reply: Reply) {
    let env = Env::new(Cfg::new(false));
    let scope = scope(30);
    let prepared = prepared(env.prepare(&scope));
    env.fake.set(|cfg| cfg.call = reply);
    let result = prepared.send(arm(&scope));
    assert_class(name, &Want::Unknown, &result);
    assert!(scope.may_have_sent(), "{name}: the marker was set");
    assert_eq!(env.fake.calls(), 1, "{name}: one body sent");
    let error = result.unwrap_err();
    assert!(
        !format!("{error:?} {error}").contains(BEARER),
        "{name}: the bearer reached a diagnostic"
    );
}

// (plant i) Catches: an answer without the 2.0 version, with both or neither of result and
// error, or with a malformed error object, accepted as definitive.
#[test]
fn a_malformed_jsonrpc_envelope_after_the_marker_is_unknown() {
    let sse = |data: &str| format!("data: {data}\n\n");
    let rows = [
        (
            "missing version",
            r#"{"id":1,"result":{"content":[{"type":"text","text":"created"}]}}"#.to_owned(),
        ),
        (
            "wrong version",
            r#"{"jsonrpc":"1.0","id":1,"result":{"content":[]}}"#.to_owned(),
        ),
        (
            "both result and error",
            r#"{"jsonrpc":"2.0","id":1,"result":{"content":[]},"error":{"code":-32602,"message":"bad"}}"#
                .to_owned(),
        ),
        ("neither result nor error", r#"{"jsonrpc":"2.0","id":1}"#.to_owned()),
        (
            "error is not an object",
            r#"{"jsonrpc":"2.0","id":1,"error":"bad"}"#.to_owned(),
        ),
        (
            "error code is not an integer",
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":"x","message":"bad"}}"#.to_owned(),
        ),
        (
            "error message is not a string",
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":7}}"#.to_owned(),
        ),
        (
            "event without the version",
            sse(r#"{"id":1,"result":{"content":[]}}"#),
        ),
        (
            "event with both keys",
            sse(r#"{"jsonrpc":"2.0","id":1,"result":{},"error":{"code":1,"message":"m"}}"#),
        ),
        (
            "malformed event before a well-formed one",
            format!("{}{}", sse(r#"{"id":1,"result":{"content":[]}}"#), sse(OK_CALL)),
        ),
    ];
    for (name, body) in rows {
        static_write_is_unknown(name, Reply::Json(200, body));
    }
}

// A read has no marker: the malformed matching event is the transport error, not an answer.
#[test]
fn a_malformed_matching_event_at_a_read_is_a_transport_error() {
    let env = Env::new(Cfg::new(false));
    env.fake.set(|cfg| {
        cfg.call = Reply::Json(
            200,
            r#"data: {"id":1,"result":{"content":[]}}"#.to_owned() + "\n\n",
        );
    });
    let result =
        env.client
            .scoped(env.view(&read_scope()))
            .call("linear", "list_issues", json!({}));
    assert!(matches!(result, Err(McpError::Transport(_))), "{result:?}");
}

// (plant j) Catches: the static-bearer POST path parsing or exposing a response that carries
// the configured bearer (decoded JSON-RPC message, success content, SSE data, a header, an
// error status body).
#[test]
fn a_static_bearer_reflected_after_the_marker_is_unknown_without_the_credential() {
    let rpc = |message: &str| {
        json!({"jsonrpc": "2.0", "id": 1, "error": {"code": -32602, "message": message}})
            .to_string()
    };
    let rows = [
        (
            "matching JSON-RPC error message",
            Reply::Json(200, rpc(&format!("rejected {BEARER}"))),
        ),
        (
            "escaped spelling in the error message",
            Reply::Json(
                200,
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"\u0073tatic-bearer"}}"#
                    .to_owned(),
            ),
        ),
        (
            "success content",
            Reply::Json(
                200,
                format!(
                    r#"{{"jsonrpc":"2.0","id":1,"result":{{"content":[{{"type":"text","text":"{BEARER}"}}]}}}}"#
                ),
            ),
        ),
        (
            "event data",
            Reply::Json(200, format!("data: {}\n\n", rpc(BEARER))),
        ),
        ("response header", Reply::Headed(format!("Bearer {BEARER}"))),
        (
            "error status body",
            Reply::Json(500, format!("echo {BEARER}")),
        ),
    ];
    for (name, reply) in rows {
        static_write_is_unknown(name, reply);
    }
}

// A read says what happened: the typed reflection, never the credential.
#[test]
fn a_static_bearer_reflected_at_a_read_is_credential_reflected() {
    let env = Env::new(Cfg::new(false));
    env.fake.set(|cfg| {
        cfg.call = Reply::Json(
            200,
            json!({"jsonrpc": "2.0", "id": 1, "error": {"code": 1, "message": BEARER}}).to_string(),
        );
    });
    let result =
        env.client
            .scoped(env.view(&read_scope()))
            .call("linear", "list_issues", json!({}));
    assert!(
        matches!(result, Err(McpError::CredentialReflected)),
        "{result:?}"
    );
    assert!(!format!("{result:?}").contains(BEARER));
}

// Catches: a pre-marker failure reported as unknown (the lane would stay unresolved) and a
// cancelled permit holder that still sends.
#[test]
fn a_failure_before_the_marker_is_not_dispatched() {
    let env = Env::new(Cfg::new(false));
    let cancelled = scope(30);
    let prepared_cancelled = prepared(env.prepare(&cancelled));
    let permit = arm(&cancelled);
    cancelled.cancel();
    assert_eq!(
        not_dispatched(prepared_cancelled.send(permit)),
        NotDispatchedReason::Cancelled
    );
    assert!(!cancelled.may_have_sent());
    let refused_connect = scope(30);
    let prepared_connect = prepared(env.prepare(&refused_connect));
    env.fake.set(|cfg| cfg.connect_fail = true);
    assert_eq!(
        not_dispatched(prepared_connect.send(arm(&refused_connect))),
        NotDispatchedReason::ProbeFailed
    );
    assert!(!refused_connect.may_have_sent());
    assert_eq!(env.fake.calls(), 0);
}

// -------------------------------------------------------------------- permit binding

// (plant j) Catches: `send` accepting a permit minted for another scope.
#[test]
fn a_permit_of_another_scope_sends_nothing() {
    let env = Env::new(Cfg::new(false));
    let (a, b) = (scope(30), scope(30));
    let prepared_a = prepared(env.prepare(&a));
    let foreign = arm(&b);
    let before = env.fake.log().len();
    assert_eq!(
        not_dispatched(prepared_a.send(foreign)),
        NotDispatchedReason::PermitMismatch
    );
    assert_eq!(env.fake.log().len(), before, "zero bytes");
    assert!(!a.may_have_sent() && !b.may_have_sent());
    // A prepared write sent under its own scope's permit does send.
    let own = scope(30);
    let prepared_own = prepared(env.prepare(&own));
    prepared_own
        .send(arm(&own))
        .expect("the matching permit sends");
    assert!(own.may_have_sent());
}

// ------------------------------------------------------------------ probe contract

fn labels_since(env: &Env, before: usize) -> Vec<String> {
    env.fake.labels()[before..].to_vec()
}

// Catches: a probe that stops at "method not found", or that tries a third method.
#[test]
fn tools_list_unsupported_falls_back_to_one_ping() {
    for list in [Probe::NotFound, Probe::Reserved] {
        let mut cfg = Cfg::new(false);
        cfg.list = list;
        let env = Env::new(cfg);
        let scope = scope(30);
        let prepared = prepared(env.prepare(&scope));
        assert_eq!(
            env.fake.labels(),
            [
                "POST tools/list modern static-bearer",
                "POST ping modern static-bearer"
            ]
        );
        prepared.send(arm(&scope)).expect("answered");
    }
    let mut cfg = Cfg::new(false);
    cfg.legacy = true;
    cfg.list = Probe::NotFound;
    let env = Env::new(cfg);
    prepared(env.prepare(&scope(30)));
    assert_eq!(
        labels_since(&env, 0),
        [
            "POST tools/list modern static-bearer",
            "POST initialize legacy static-bearer",
            "POST notifications/initialized legacy static-bearer",
            "POST tools/list legacy static-bearer",
            "POST ping legacy static-bearer",
        ]
    );
}

// Catches: both probe methods failing still dispatching, or a hard failure trying `ping`.
#[test]
fn both_probe_methods_unsupported_is_not_dispatched() {
    for (list, ping) in [
        (Probe::NotFound, Probe::NotFound),
        (Probe::Reserved, Probe::Reserved),
        (Probe::NotFound, Probe::Reserved),
    ] {
        let mut cfg = Cfg::new(false);
        cfg.list = list;
        cfg.ping = ping;
        let env = Env::new(cfg);
        assert_eq!(
            refused(env.prepare(&scope(30))),
            NotDispatchedReason::ProbeUnsupported
        );
        assert_eq!(env.fake.labels().len(), 2, "two logical probes at most");
        assert_eq!(env.fake.calls(), 0);
    }
    let mut cfg = Cfg::new(false);
    cfg.list = Probe::Down;
    let env = Env::new(cfg);
    assert_eq!(
        refused(env.prepare(&scope(30))),
        NotDispatchedReason::ProbeFailed
    );
    assert_eq!(
        env.fake.labels().len(),
        1,
        "a server failure is no cue for ping"
    );
}

// ----------------------------------------------------------------- token lifetime (D-35)

// Catches: a known short lifetime accepted, an absent one refused, or a long one refused.
#[test]
fn token_lifetime_short_absent_and_long() {
    let short = {
        let mut cfg = Cfg::new(true);
        cfg.expires_in = Some(20);
        Env::new(cfg)
    };
    let short_scope = scope(30);
    assert_eq!(
        refused(short.prepare(&short_scope)),
        NotDispatchedReason::TokenLifetimeInsufficient
    );
    assert_eq!(short.fake.calls(), 0);
    assert!(!short_scope.may_have_sent());

    for expires_in in [None, Some(3600)] {
        let mut cfg = Cfg::new(true);
        cfg.expires_in = expires_in;
        let env = Env::new(cfg);
        env.write(&scope(30))
            .unwrap_or_else(|error| panic!("{expires_in:?}: {error:?}"));
    }

    // A cached short token is replaced by exactly one fresh acquisition for the next write.
    short.fake.set(|cfg| cfg.expires_in = Some(3600));
    let next = scope(30);
    short
        .prepare(&next)
        .ok()
        .expect("a fresh token is acquired");
    assert_eq!(short.fake.mints(), 2);
    assert_eq!(
        short.fake.log().last().unwrap().label(),
        "POST token",
        "no probe: the era was settled by the first call"
    );
}

// (plant h) Catches: `send` asking the client for a token (a second mint appears when the
// cached one is past its renewal point by the time of the send).
#[test]
fn send_uses_the_lease_it_was_prepared_with() {
    let env = Env::new(Cfg::new(true));
    env.write(&scope(30)).expect("warm the era and the token");
    let second = scope(30);
    let prepared = prepared(env.prepare(&second));
    // The cached token is now past its renewal point; the server still accepts it.
    env.clock.advance(4000);
    prepared
        .send(arm(&second))
        .expect("sent with the held lease");
    assert_eq!(env.fake.mints(), 1, "send never asks for a token");
    assert_eq!(
        env.fake.labels().last().unwrap(),
        "POST tools/call modern tok-1"
    );
}

// (plant i) Catches: the acquisition budget not being charged (a second mint in one scope).
#[test]
fn a_second_acquisition_in_one_scope_is_refused() {
    let env = Env::new(Cfg::new(true));
    env.write(&scope(30)).expect("cold write");
    // A 400 at a write forgets the era, so the next prepare probes.
    env.fake
        .set(|cfg| cfg.call = Reply::Json(400, "plain bad request".into()));
    let _ = env.write(&scope(30));
    // The cached token is past its renewal point: this scope's prepare leads one acquisition,
    // then the probe is challenged once more.
    env.clock.advance(4000);
    env.fake.set(|cfg| {
        cfg.call = Reply::Json(200, OK_CALL.into());
        cfg.fail_probe_auth_once = true;
    });
    let third = scope(30);
    assert_eq!(
        refused(env.prepare(&third)),
        NotDispatchedReason::TokenBudget
    );
    assert_eq!(
        env.fake.mints(),
        2,
        "one acquisition for this scope, no more"
    );
    assert!(!third.may_have_sent());
}

// -------------------------------------------------------------- scoped graph refusals

// Catches: a transport with no scoped form being used for a scoped call, an OAuth server
// scoped without its OAuth view, and a read scope preparing a write.
#[test]
fn a_transport_without_a_scoped_form_is_refused() {
    let fake = Fake::new(Cfg::new(false));
    let scope = scope(30);
    let io = ScopedIo {
        scope: scope.clone(),
        resource: port(&fake, &scope, Channel::Resource),
        oauth: None,
    };
    let plain = McpClientImpl::new(
        BTreeMap::from([(
            McpTransportId::Stdio,
            Arc::new(Plain) as Arc<dyn McpTransport>,
        )]),
        McpTransportId::Stdio,
        BTreeMap::from([(
            "linear".to_owned(),
            McpServerEntry {
                name: "linear".into(),
                transport: McpTransportId::Stdio,
                fallback_transport: None,
            },
        )]),
    )
    .unwrap();
    let scoped = plain.scoped(io.clone());
    assert_eq!(
        refused(scoped.prepare_write("linear", "create_issue", json!({}))),
        NotDispatchedReason::NoScopedTransport
    );
    assert!(matches!(
        scoped.call("linear", "list_issues", json!({})),
        Err(McpError::NotDispatched(
            NotDispatchedReason::NoScopedTransport
        ))
    ));

    let oauth = Env::new(Cfg::new(true));
    let mut without_oauth = oauth.view(&scope);
    without_oauth.oauth = None;
    assert_eq!(
        refused(oauth.client.scoped(without_oauth).prepare_write(
            "linear",
            "create_issue",
            json!({})
        )),
        NotDispatchedReason::NoScopedTransport
    );

    let plain_http = Env::new(Cfg::new(false));
    let reader = read_scope();
    assert_eq!(
        refused(
            plain_http
                .client
                .scoped(plain_http.view(&reader))
                .prepare_write("linear", "create_issue", json!({}))
        ),
        NotDispatchedReason::ScopeRefused
    );
    assert!(fake.log().is_empty() && plain_http.fake.log().is_empty());
}
