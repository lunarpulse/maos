#![forbid(unsafe_code)]

//! `maos-journey-test` — the MAOS journey-acceptance test harness.
//!
//! ## Coverage boundary
//!
//! This harness proves MAOS orchestration / audit / halt / budget / MCP / render
//! correctness given recorded inputs. It does NOT prove LLM reasoning quality
//! (see the eval corpora and NFR-Aud gates) or live-API non-drift (see Tier-2
//! nightly).
//!
//! ## Journey grades
//!
//! - **Grade A** (production entry surface): J0, J-Butler, J-Researcher —
//!   full PTY beat-by-beat suites via `maos run`.
//! - **Grade B** (orchestrated smoke wrap with receiver-side oracles): J1, J4 —
//!   until the 8.12 founder-class gap closes.
//!
//! ## Architecture
//!
//! Each journey test builds a [`JourneyWorld`] (mock MCPs, replay cassette,
//! isolated audit dir, pinned clock) then spawns the real `maos run` daemon in a
//! [`Pty`]. The daemon uses env seams (`MAOS_REPLAY_CASSETTE`, `MAOS_MCP_*_URI`,
//! `MAOS_HOME`, `XDG_DATA_HOME`) to consume harness-controlled inputs. Assertions
//! hit three surfaces: PTY screen render ([`Screen::contains`]), MockMcp request
//! log ([`MockMcp::writes`]), and the transparency log via `maos_audit::query`.
//!
//! ## What 8.11 made real vs. stubs
//! - [`Screen::contains`] is REAL (a byte search) — it is the assertion surface.
//! - [`Pty::screen`] returns a real `vt100` render of the PTY output.
//! - [`MockMcp`] is a real HTTP MCP server returning fixture-seeded responses.
//! - [`ReplayProvider`] writes a cassette file the daemon-side replay port reads.

use std::collections::BTreeMap;
use std::io::Read as IoRead;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};
use std::time::Duration;

#[path = "../../../tests/harness/doorless_home.rs"]
mod doorless_home;

pub mod host;

/// The world a journey test drives: a pinned clock, mock MCP endpoints, a replay
/// LLM provider, and a temp audit DB. Construct via [`JourneyWorld::builder`].
pub struct JourneyWorld {
    _clock: TestClock,
    _mcp: BTreeMap<String, MockMcp>,
    llm: ReplayProvider,
    _audit: AuditDb,
    env: BTreeMap<String, String>,
}

impl JourneyWorld {
    pub fn builder() -> JourneyWorldBuilder {
        JourneyWorldBuilder::default()
    }

    pub fn env(&self) -> &BTreeMap<String, String> {
        &self.env
    }

    /// Access a named MockMcp endpoint for post-spawn write-oracle assertions.
    pub fn mcp(&self, name: &str) -> Option<&MockMcp> {
        self._mcp.get(name)
    }
}

/// Fluent builder for [`JourneyWorld`] (the JB-* shared construction surface).
#[derive(Default)]
pub struct JourneyWorldBuilder {
    clock: Option<TestClock>,
    mcp: BTreeMap<String, MockMcp>,
    llm: Option<ReplayProvider>,
    audit: Option<AuditDb>,
    /// Story 16-2 / D-16-2-K — generic env additions. `Pty::spawn` splits
    /// its command on whitespace and execs it, so env can never ride the
    /// command string; J0 sets `MAOS_INFERENCE_MODE=replay` here (which also
    /// overrides a job-wide record mode — J0's seed cassette is not a
    /// re-record target).
    extra_env: BTreeMap<String, String>,
}

impl JourneyWorldBuilder {
    pub fn clock(mut self, clock: TestClock) -> Self {
        self.clock = Some(clock);
        self
    }

    pub fn mcp(mut self, server: &str, mock: MockMcp) -> Self {
        self.mcp.insert(server.to_string(), mock);
        self
    }

    pub fn llm(mut self, provider: ReplayProvider) -> Self {
        self.llm = Some(provider);
        self
    }

    pub fn audit(mut self, audit: AuditDb) -> Self {
        self.audit = Some(audit);
        self
    }

    /// Story 16-2 / D-16-2-K — set one environment variable on every child
    /// the world spawns (generic: no per-journey endpoint on the builder).
    pub fn env(mut self, key: &str, value: &str) -> Self {
        self.extra_env.insert(key.to_string(), value.to_string());
        self
    }

    pub fn cassette(mut self, path: &str) -> Self {
        self.llm = Some(ReplayProvider::cassette(path));
        self
    }

    pub fn build(self) -> JourneyWorld {
        let audit = self.audit.unwrap_or_default();
        let llm = self.llm.unwrap_or_default();
        let mcp = self.mcp;

        let mut env = BTreeMap::new();
        env.insert(
            "MAOS_HOME".into(),
            audit.path().to_string_lossy().into_owned(),
        );
        env.insert(
            "XDG_DATA_HOME".into(),
            audit.path().join("xdg").to_string_lossy().into_owned(),
        );
        // Story 16-1 / D-16-1-Q: every Pty child gets an empty scratch "HOME" —
        // no control.json, so journey roots cannot collide on one endpoint.
        env.insert(
            "HOME".into(),
            doorless_home::doorless_home()
                .to_string_lossy()
                .into_owned(),
        );
        // The CHILD's effective mode decides source-vs-copy, not this test
        // process's: a world that forces `replay` on its child (J0) must read
        // its own live copy even when the job exports `record`.
        let child_mode = self
            .extra_env
            .get("MAOS_INFERENCE_MODE")
            .cloned()
            .or_else(|| std::env::var("MAOS_INFERENCE_MODE").ok());
        if let Some(cassette_path) = llm.cassette_path(child_mode.as_deref()) {
            env.insert(
                "MAOS_REPLAY_CASSETTE".into(),
                cassette_path.to_string_lossy().into_owned(),
            );
        }
        // Epic 24.1: the door refuses every operator command (`operator_unavailable`) until an
        // operator policy is provisioned. The journeys drive the door as the shared-bearer
        // operator, so they provision the same permit-all fixture the Host helper does.
        env.insert(
            "MAOS_OPERATOR_POLICY_FILE".into(),
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../maos-bin/tests/fixtures/operator-permit-all.cedar"
            )
            .into(),
        );
        for (key, value) in &self.extra_env {
            env.insert(key.clone(), value.clone());
        }
        let mut declared: Vec<String> = Vec::new();
        for (server_name, mock) in &mcp {
            let env_key = match server_name.as_str() {
                "calendar" => "MAOS_MCP_CALENDAR_URI",
                "slack" => "MAOS_MCP_SLACK_URI",
                "linear" => "MAOS_MCP_LINEAR_URI",
                "figma" => "MAOS_MCP_FIGMA_URI",
                "web" => "MAOS_MCP_WEB_URI",
                "arxiv" => "MAOS_MCP_ARXIV_URI",
                "github" => "MAOS_MCP_GITHUB_URI",
                "citation-graph" | "citation_graph" => "MAOS_MCP_CITATION_GRAPH_URI",
                _ => continue,
            };
            env.insert(env_key.into(), mock.url().to_string());
            declared.push(loopback_declaration(mock.url()));
        }
        // Story 35.2: the mocks are loopback endpoints; each is declared in class `mcp`.
        if !declared.is_empty() {
            env.entry("MAOS_OUTBOUND_PRIVATE".into())
                .and_modify(|existing| {
                    existing.push(',');
                    existing.push_str(&declared.join(","));
                })
                .or_insert_with(|| declared.join(","));
        }

        JourneyWorld {
            _clock: self.clock.unwrap_or_default(),
            _mcp: mcp,
            llm,
            _audit: audit,
            env,
        }
    }
}

/// The `MAOS_OUTBOUND_PRIVATE` element (`mcp=scheme://host:port`) that declares the loopback
/// fixture served at `url` (Story 35.2: an undeclared loopback endpoint is refused).
#[must_use]
pub fn loopback_declaration(url: &str) -> String {
    loopback_declaration_in("mcp", url)
}

/// [`loopback_declaration`] in outbound class `class` (`provider` for a fake Ollama).
#[must_use]
pub fn loopback_declaration_in(class: &str, url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("http", url));
    let authority = rest.split('/').next().unwrap_or(rest);
    format!("{class}={scheme}://{authority}")
}

/// A pinned virtual clock (H2 guard: one T0 governs the whole world).
#[derive(Default)]
pub struct TestClock {
    _t0_min_of_day: u32,
}

impl TestClock {
    /// Tuesday 1:00pm — the J-Butler scenario T0.
    pub fn tuesday_1pm() -> Self {
        Self {
            _t0_min_of_day: 13 * 60,
        }
    }
}

/// A captured request from a [`MockMcp`] or [`ConformantMcp`] server.
/// Header names are lowercased (Story 18-8 CR-4).
#[derive(Debug, Clone)]
pub struct McpRequestCapture {
    /// A shared sequence across all HTTP fixture captures in this process.
    pub sequence: u64,
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl McpRequestCapture {
    /// The value of header `name` (case-insensitive), if sent.
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The JSON-RPC body, or `Null` when it is not JSON (a non-JSON body is a
    /// legitimate probe the fixture answers, not an error to propagate).
    pub fn json(&self) -> serde_json::Value {
        match serde_json::from_slice(&self.body) {
            Ok(value) => value,
            Err(_) => serde_json::Value::Null,
        }
    }
}

/// What a server does with a request once its headers are parsed (Story 23-9 fixtures).
enum ReadPlan {
    Full,
    /// Read the headers only, then drop the connection (the named tool's call).
    HeadersOnly(String),
    /// Read half the body, then drop the connection.
    HalfBody(String),
}

/// One request read in stages.
enum Staged {
    Complete(McpRequestCapture),
    /// The request was cut on purpose by a [`ReadPlan`] other than `Full`.
    Cut(String),
    Gone,
}

/// Read one HTTP/1.1 request: request line, headers, `Content-Length` body.
fn read_http_request(stream: &mut std::net::TcpStream) -> Option<McpRequestCapture> {
    match read_http_request_planned(stream, &|_| ReadPlan::Full) {
        Staged::Complete(request) => Some(request),
        Staged::Cut(_) | Staged::Gone => None,
    }
}

/// [`read_http_request`] with a decision taken once the headers are known.
fn read_http_request_planned(
    stream: &mut std::net::TcpStream,
    plan: &dyn Fn(&[(String, String)]) -> ReadPlan,
) -> Staged {
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut bytes = Vec::new();
    let mut buf = [0u8; 4096];
    let header_end = loop {
        if let Some(pos) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        let Some(n) = stream.read(&mut buf).ok().filter(|n| *n > 0) else {
            return Staged::Gone;
        };
        bytes.extend_from_slice(&buf[..n]);
    };
    let head = String::from_utf8_lossy(&bytes[..header_end]).into_owned();
    let mut lines = head.lines();
    let Some(first) = lines.next() else {
        return Staged::Gone;
    };
    let mut request_line = first.split_whitespace();
    let method = request_line.next().unwrap_or("").to_string();
    let path = request_line.next().unwrap_or("").to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))
        .collect();
    let length: usize = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse().ok())
        .unwrap_or(0);
    match plan(&headers) {
        ReadPlan::Full => {}
        ReadPlan::HeadersOnly(tool) => return Staged::Cut(tool),
        ReadPlan::HalfBody(tool) => {
            while bytes.len() < header_end + length / 2 {
                let Some(n) = stream.read(&mut buf).ok().filter(|n| *n > 0) else {
                    return Staged::Gone;
                };
                bytes.extend_from_slice(&buf[..n]);
            }
            return Staged::Cut(tool);
        }
    }
    while bytes.len() < header_end + length {
        let Some(n) = stream.read(&mut buf).ok().filter(|n| *n > 0) else {
            return Staged::Gone;
        };
        bytes.extend_from_slice(&buf[..n]);
    }
    let body = bytes[header_end..header_end + length].to_vec();
    Staged::Complete(McpRequestCapture {
        sequence: SEQUENCE.fetch_add(1, Ordering::Relaxed),
        method,
        path,
        headers,
        body,
    })
}

/// Accept one connection, polling `shutdown`; `None` once it is set.
fn accept_until(listener: &TcpListener, shutdown: &AtomicBool) -> Option<std::net::TcpStream> {
    loop {
        if shutdown.load(Ordering::Relaxed) {
            return None;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).ok()?;
                return Some(stream);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(_) => return None,
        }
    }
}

/// A mock MCP endpoint seeded from fixture JSON responses.
///
/// Implements H3 (ephemeral port + readback) and H4 (readiness handshake via
/// immediate bind). Modeled on `spawn_mock_mcp_server` (`butler_8_14b.rs:149`).
pub struct MockMcp {
    _fixture: String,
    url: String,
    writes_rx: Mutex<mpsc::Receiver<McpRequestCapture>>,
    /// Shared shutdown flag — set to `true` on drop so the server thread exits.
    shutdown: Arc<AtomicBool>,
    /// Handle to the server thread so we can join on drop.
    _server_handle: Option<std::thread::JoinHandle<()>>,
}

impl Default for MockMcp {
    fn default() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (_tx, rx) = mpsc::channel();
        drop(listener);
        Self {
            _fixture: String::new(),
            url: format!("http://{addr}"),
            writes_rx: Mutex::new(rx),
            shutdown: Arc::new(AtomicBool::new(false)),
            _server_handle: None,
        }
    }
}

impl MockMcp {
    pub fn calendar(fixture_path: &str) -> Self {
        Self::from_fixture(fixture_path)
    }

    pub fn from_fixture(fixture_path: &str) -> Self {
        let content = std::fs::read_to_string(fixture_path)
            .unwrap_or_else(|e| panic!("MockMcp: failed to read fixture {fixture_path}: {e}"));
        Self::from_responses(vec![content])
    }

    pub fn from_responses(responses: Vec<String>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener
            .set_nonblocking(true)
            .expect("MockMcp: set_nonblocking failed");
        let (tx, rx) = mpsc::channel();
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_clone = Arc::clone(&shutdown);

        let handle = std::thread::spawn(move || {
            for resp_body in responses {
                // Poll accept; the shutdown flag breaks the loop.
                let Some(mut stream) = accept_until(&listener, &shutdown_clone) else {
                    return;
                };
                let Some(capture) = read_http_request(&mut stream) else {
                    break;
                };
                let http_response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                    resp_body.len(),
                    resp_body
                );
                let _ = std::io::Write::write_all(&mut stream, http_response.as_bytes());
                let _ = tx.send(capture);
            }
        });
        Self {
            _fixture: String::new(),
            url: format!("http://{addr}"),
            writes_rx: Mutex::new(rx),
            shutdown,
            _server_handle: Some(handle),
        }
    }

    /// Serve request-dependent answers until dropped. A fixture can remove a
    /// subject after its first fetch, without reconnect failures or re-ingestion.
    pub fn from_handler(
        mut answer: impl FnMut(&McpRequestCapture) -> String + Send + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).expect("MockMcp nonblocking");
        let (tx, rx) = mpsc::channel();
        let shutdown = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&shutdown);
        let handle = std::thread::spawn(move || {
            while let Some(mut stream) = accept_until(&listener, &flag) {
                let Some(capture) = read_http_request(&mut stream) else {
                    continue;
                };
                let body = answer(&capture);
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(), body
                );
                let _ = std::io::Write::write_all(&mut stream, response.as_bytes());
                let _ = tx.send(capture);
            }
        });
        Self {
            _fixture: String::new(),
            url: format!("http://{addr}"),
            writes_rx: Mutex::new(rx),
            shutdown,
            _server_handle: Some(handle),
        }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn writes(&self) -> Vec<McpRequestCapture> {
        let rx = self.writes_rx.lock().unwrap();
        let mut captures = Vec::new();
        while let Ok(cap) = rx.try_recv() {
            captures.push(cap);
        }
        captures
    }
}

impl Drop for MockMcp {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(handle) = self._server_handle.take() {
            let _ = handle.join();
        }
    }
}

/// The MCP protocol era a [`ConformantMcp`] speaks (Story 18-8 CR-4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpEra {
    /// 2026-07-28: no handshake, no session; versioned headers + `_meta`.
    Modern,
    /// 2025-11-25: `initialize` first, then the issued `Mcp-Session-Id`.
    Legacy,
    /// Serves both: a request with a session (or the handshake) is legacy.
    DualEra,
}

/// The legacy version a [`ConformantMcp`] negotiates.
pub const CONFORMANT_LEGACY_VERSION: &str = "2025-11-25";

struct ConformantState {
    era: McpEra,
    bearer: Option<String>,
    modern_version: String,
    supported: Option<Vec<String>>,
    required_capability: bool,
    error_padding: usize,
    issue_sessions: bool,
    sse: bool,
    forced: Option<(&'static str, String)>,
    sessions: Vec<String>,
    issued: usize,
    sessions_expire: bool,
    requests: Vec<McpRequestCapture>,
    /// Story 23-1 — OAuth protected-resource mode (replaces the static bearer).
    oauth: Option<OAuthRule>,
    /// Story 23-1 — answers to `GET <path>` (protected-resource metadata).
    documents: Vec<(String, Answer)>,
    /// Story 23-9 — the `result` a `tools/call` of a tool answers, by tool name.
    tool_results: BTreeMap<String, serde_json::Value>,
    /// Story 23-9 — a scripted fault of one tool's `tools/call`, by tool name.
    faults: BTreeMap<String, ToolFault>,
    /// Story 23-9 — per-tool request accounting.
    counts: BTreeMap<String, ToolCounts>,
    /// The tool whose answer waits at the fixture's gate.
    hold: Option<String>,
    /// Set by `answer` when the request reached the tool handler.
    handled_now: Option<String>,
    /// Set by `answer` when the connection must close without a response.
    suppress: bool,
}

/// One answer: status line, extra headers, body.
type Answer = (&'static str, Vec<(&'static str, String)>, String);

/// Story 23-9 — a scripted fault of one tool's `tools/call` on a [`ConformantMcp`].
#[derive(Debug, Clone)]
pub enum ToolFault {
    /// Header failure: the request's headers are read (the modern `Mcp-Method` and `Mcp-Name`
    /// name the call), then the connection closes before the body is read. The handler never
    /// runs.
    HeaderFailure,
    /// Partial body: the headers and half of the body are read, then the connection closes.
    /// The handler never runs.
    TruncatedBody,
    /// The request is read in full and the handler runs; the connection closes unanswered.
    NoAnswerAfterHandler,
    /// The handler runs and the answer is a `200` JSON-RPC error object.
    RpcError { code: i64, message: String },
    /// This status and body answer the call BEFORE the handler: the handler never runs.
    Status(&'static str, String),
    /// This call, though authorized, is answered `401` with the OAuth challenge BEFORE the
    /// handler: a token the server rejects at the write. The handler never runs.
    Unauthorized,
}

/// Story 23-9 — what a [`ConformantMcp`] counted of one tool's `tools/call`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ToolCounts {
    /// Every request that began (a cut request counts here only).
    pub started: usize,
    /// Requests whose whole body arrived: the `tools/call`-bodied requests.
    pub complete: usize,
    /// Requests that reached the tool handler (era, header and auth checks all passed).
    pub handled: usize,
    /// Answers fully written to the client.
    pub answered: usize,
}

impl ConformantState {
    fn answer(&mut self, request: &McpRequestCapture) -> Answer {
        if request.method == "GET" {
            return match self
                .documents
                .iter()
                .find(|(path, _)| *path == request.path)
            {
                Some((_, answer)) => answer.clone(),
                None => ("404 Not Found", Vec::new(), String::new()),
            };
        }
        let body = request.json();
        let id = body.get("id").cloned().unwrap_or(serde_json::Value::Null);
        let padding = "x".repeat(self.error_padding);
        let error = |status, code: i64, message: &str, mut data: serde_json::Value| -> Answer {
            if !padding.is_empty() {
                data["padding"] = padding.clone().into();
            }
            let rpc = serde_json::json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message, "data": data}});
            (status, Vec::new(), rpc.to_string())
        };
        let none = serde_json::Value::Null;
        // A legacy server may answer an unauthenticated modern-shaped probe with its era
        // error before it asks for a token (`leave_the_era_probe_open`).
        let open_probe = self.era == McpEra::Legacy
            && body["method"] == "tools/call"
            && request.header("mcp-session-id").is_none()
            && self.oauth.as_ref().is_some_and(|rule| rule.open_probe);
        if let Some(rule) = self.oauth.as_ref().filter(|_| !open_probe) {
            let authorized = request
                .header("authorization")
                .and_then(|value| value.strip_prefix("Bearer "))
                .is_some_and(|token| rule.accepts(token));
            if !authorized || (rule.reject_initialize && body["method"] == "initialize") {
                let (status, _, body) = error(
                    "401 Unauthorized",
                    -32001,
                    "missing or invalid token",
                    none.clone(),
                );
                let headers = rule
                    .challenge
                    .header()
                    .map(|value| vec![("WWW-Authenticate", value)])
                    .unwrap_or_default();
                return (status, headers, body);
            }
            if rule.insufficient_scope {
                let (status, _, body) =
                    error("403 Forbidden", -32001, "insufficient scope", none.clone());
                let challenge = r#"Bearer error= insufficient_scope, scope = "files:write""#;
                return (status, vec![("WWW-Authenticate", challenge.into())], body);
            }
            if let Some(refusal) = rule
                .forbid_initialize
                .filter(|_| body["method"] == "initialize")
            {
                let (status, _, body) = error(
                    "403 Forbidden",
                    -32001,
                    "initialize forbidden",
                    none.clone(),
                );
                return (status, refusal.headers(), body);
            }
        }
        if let Some(bearer) = &self.bearer {
            if request.header("authorization") != Some(format!("Bearer {bearer}").as_str()) {
                let (status, _, body) = error(
                    "401 Unauthorized",
                    -32001,
                    "missing or invalid bearer",
                    none,
                );
                return (status, vec![("WWW-Authenticate", "Bearer".into())], body);
            }
        }
        if let Some((status, body)) = &self.forced {
            return (*status, Vec::new(), body.clone());
        }
        let method = body["method"].as_str().unwrap_or_default();
        let legacy_shaped = request.header("mcp-session-id").is_some()
            || matches!(method, "initialize" | "notifications/initialized");
        let modern = match self.era {
            McpEra::Modern => true,
            McpEra::Legacy => false,
            McpEra::DualEra => !legacy_shaped,
        };
        if modern {
            let version = request.header("mcp-protocol-version");
            if version.is_none()
                || version
                    != body["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"].as_str()
            {
                return error(
                    "400 Bad Request",
                    -32020,
                    "HeaderMismatch: MCP-Protocol-Version",
                    none,
                );
            }
            if version != Some(self.modern_version.as_str()) {
                // The spec's MUST: the server lists what it supports.
                let supported =
                    (self.supported.clone()).unwrap_or_else(|| vec![self.modern_version.clone()]);
                let data = serde_json::json!({"supported": supported, "requested": version});
                return error(
                    "400 Bad Request",
                    -32022,
                    "UnsupportedProtocolVersion",
                    data,
                );
            }
            if request.header("mcp-method") != Some(method)
                || request.header("mcp-name") != body["params"]["name"].as_str()
            {
                return error(
                    "400 Bad Request",
                    -32020,
                    "HeaderMismatch: Mcp-Method/Mcp-Name",
                    none,
                );
            }
            if self.required_capability {
                let data = serde_json::json!({"requiredCapabilities": {"elicitation": {}}});
                return error(
                    "400 Bad Request",
                    -32021,
                    "MissingRequiredClientCapability",
                    data,
                );
            }
        } else if method == "initialize" {
            self.issued += 1;
            let session = format!("legacy-session-{}", self.issued);
            self.sessions.push(session.clone());
            let result = serde_json::json!({"jsonrpc": "2.0", "id": id, "result": {
                "protocolVersion": CONFORMANT_LEGACY_VERSION,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "conformant-mcp", "version": "18.8"},
            }});
            let issued = vec![("Mcp-Session-Id", session)];
            let headers = if self.issue_sessions {
                issued
            } else {
                Vec::new()
            };
            return ("200 OK", headers, result.to_string());
        } else {
            let session = request.header("mcp-session-id");
            if self.issue_sessions && session.is_none() {
                return error(
                    "400 Bad Request",
                    -32600,
                    "Bad Request: no session, initialize first",
                    none,
                );
            }
            let unknown = session.is_some_and(|s| !self.sessions.iter().any(|known| known == s));
            if unknown || (self.sessions_expire && method == "tools/call") {
                return error("404 Not Found", -32600, "Session not found", none);
            }
            if request.header("mcp-protocol-version") != Some(CONFORMANT_LEGACY_VERSION) {
                return error(
                    "400 Bad Request",
                    -32600,
                    "Bad Request: MCP-Protocol-Version",
                    none,
                );
            }
            if method == "notifications/initialized" {
                return ("202 Accepted", Vec::new(), String::new());
            }
        }
        let tool = body["params"]["name"].as_str().unwrap_or_default();
        if method == "tools/call" {
            let fault = self.faults.get(tool).cloned();
            if let Some(ToolFault::Status(status, text)) = &fault {
                return (*status, Vec::new(), text.clone());
            }
            if matches!(fault, Some(ToolFault::Unauthorized)) {
                let (status, _, body) = error(
                    "401 Unauthorized",
                    -32001,
                    "missing or invalid token",
                    none.clone(),
                );
                let challenge = self.oauth.as_ref().and_then(|rule| rule.challenge.header());
                let headers = challenge
                    .map(|value| vec![("WWW-Authenticate", value)])
                    .unwrap_or_default();
                return (status, headers, body);
            }
            self.counts.entry(tool.to_owned()).or_default().handled += 1;
            self.handled_now = Some(tool.to_owned());
            match fault {
                Some(ToolFault::RpcError { code, message }) => {
                    return error("200 OK", code, &message, none);
                }
                Some(ToolFault::NoAnswerAfterHandler) => self.suppress = true,
                _ => {}
            }
            if let Some(result) = self.tool_results.get(tool) {
                let rpc = serde_json::json!({"jsonrpc": "2.0", "id": id, "result": result});
                return ("200 OK", Vec::new(), rpc.to_string());
            }
        }
        let result = serde_json::json!({"jsonrpc": "2.0", "id": id, "result": {
            "name": tool, "content": [{"type": "text", "text": "ok"}], "isError": false,
        }});
        ("200 OK", Vec::new(), result.to_string())
    }
}

/// Frame one JSON-RPC response as a `text/event-stream` (review TIA-7c): a
/// priming event with an empty `data`, a progress notification, a
/// server-to-client request reusing the id, then the response split across
/// several `data:` lines.
fn sse_frame(response: &str) -> Result<String, serde_json::Error> {
    let value: serde_json::Value = serde_json::from_str(response)?;
    let pretty = serde_json::to_string_pretty(&value)?;
    let data: String = pretty
        .lines()
        .map(|line| format!("data: {line}\n"))
        .collect();
    let progress = r#"{"jsonrpc":"2.0","method":"notifications/progress","params":{"progressToken":1,"progress":1}}"#;
    let ping = serde_json::json!({"jsonrpc": "2.0", "id": value["id"], "method": "ping"});
    Ok(format!("id: prime-1\ndata:\n\nevent: message\ndata: {progress}\n\ndata: {ping}\n\nevent: message\n{data}\n"))
}

/// A strict MCP Streamable-HTTP server (Story 18-8 CR-4): it enforces the
/// era's headers, handshake, session and bearer, answering 400/401/404 with
/// JSON-RPC error bodies. Existing [`MockMcp`] users keep the permissive mock.
pub struct ConformantMcp {
    url: String,
    state: Arc<Mutex<ConformantState>>,
    shutdown: Arc<AtomicBool>,
    server_handle: Option<std::thread::JoinHandle<()>>,
    changed: Arc<std::sync::Condvar>,
    gate: Arc<Gate>,
}

impl ConformantMcp {
    /// Serve `era`; with `bearer`, every request must carry
    /// `Authorization: Bearer <bearer>` or is answered 401.
    pub fn start(era: McpEra, bearer: Option<&str>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("ConformantMcp: bind");
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        listener
            .set_nonblocking(true)
            .expect("ConformantMcp: set_nonblocking");
        let state = Arc::new(Mutex::new(ConformantState {
            era,
            bearer: bearer.map(str::to_owned),
            modern_version: "2026-07-28".to_string(),
            supported: None,
            required_capability: false,
            error_padding: 0,
            issue_sessions: true,
            sse: false,
            forced: None,
            sessions: Vec::new(),
            issued: 0,
            sessions_expire: false,
            requests: Vec::new(),
            oauth: None,
            documents: Vec::new(),
            tool_results: BTreeMap::new(),
            faults: BTreeMap::new(),
            counts: BTreeMap::new(),
            hold: None,
            handled_now: None,
            suppress: false,
        }));
        let shutdown = Arc::new(AtomicBool::new(false));
        let changed = Arc::new(std::sync::Condvar::new());
        let gate = Arc::new(Gate::open());
        let (server_state, server_shutdown) = (Arc::clone(&state), Arc::clone(&shutdown));
        let (server_changed, server_gate) = (Arc::clone(&changed), Arc::clone(&gate));
        let server_handle = std::thread::spawn(move || {
            while let Some(mut stream) = accept_until(&listener, &server_shutdown) {
                let plan = |headers: &[(String, String)]| -> ReadPlan {
                    let header = |name: &str| {
                        headers
                            .iter()
                            .find(|(key, _)| key == name)
                            .map(|(_, value)| value.as_str())
                    };
                    let (Some("tools/call"), Some(tool)) =
                        (header("mcp-method"), header("mcp-name"))
                    else {
                        return ReadPlan::Full;
                    };
                    match server_state.lock().unwrap().faults.get(tool) {
                        Some(ToolFault::HeaderFailure) => ReadPlan::HeadersOnly(tool.to_owned()),
                        Some(ToolFault::TruncatedBody) => ReadPlan::HalfBody(tool.to_owned()),
                        _ => ReadPlan::Full,
                    }
                };
                let request = match read_http_request_planned(&mut stream, &plan) {
                    Staged::Complete(request) => request,
                    Staged::Cut(tool) => {
                        server_state
                            .lock()
                            .unwrap()
                            .counts
                            .entry(tool)
                            .or_default()
                            .started += 1;
                        server_changed.notify_all();
                        // Dropping the stream closes the connection mid-request.
                        continue;
                    }
                    Staged::Gone => continue,
                };
                let call_tool = {
                    let body = request.json();
                    (body["method"] == "tools/call").then(|| {
                        body["params"]["name"]
                            .as_str()
                            .unwrap_or_default()
                            .to_owned()
                    })
                };
                let mut state = server_state.lock().unwrap();
                let (status, headers, body) = state.answer(&request);
                let handled = state.handled_now.take();
                let suppress = std::mem::take(&mut state.suppress);
                let held = handled.is_some() && handled == state.hold;
                if let Some(tool) = &call_tool {
                    let counts = state.counts.entry(tool.clone()).or_default();
                    counts.started += 1;
                    counts.complete += 1;
                }
                let sse = state.sse && status.starts_with("200");
                state.requests.push(request);
                drop(state);
                server_changed.notify_all();
                if suppress || (held && !server_gate.pass()) {
                    continue;
                }
                let (status, content_type, body) = match sse {
                    true => match sse_frame(&body) {
                        Ok(framed) => (status, "text/event-stream", framed),
                        // A fixture that cannot frame its own answer fails the
                        // client loudly rather than switching content type.
                        Err(error) => (
                            "500 Internal Server Error",
                            "text/plain",
                            format!("fixture could not SSE-frame its response: {error}"),
                        ),
                    },
                    false => (status, "application/json", body),
                };
                let extra: String = headers
                    .iter()
                    .map(|(k, v)| format!("{k}: {v}\r\n"))
                    .collect();
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nConnection: close\r\nContent-Length: {}\r\n{extra}\r\n{body}",
                    body.len()
                );
                let _ = std::io::Write::write_all(&mut stream, response.as_bytes());
                if let Some(tool) = call_tool {
                    server_state
                        .lock()
                        .unwrap()
                        .counts
                        .entry(tool)
                        .or_default()
                        .answered += 1;
                    server_changed.notify_all();
                }
            }
        });
        Self {
            url,
            state,
            shutdown,
            server_handle: Some(server_handle),
            changed,
            gate,
        }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// Every request served so far, in arrival order.
    pub fn requests(&self) -> Vec<McpRequestCapture> {
        self.state.lock().unwrap().requests.clone()
    }

    /// Switch the era (an upgraded or downgraded server).
    pub fn set_era(&self, era: McpEra) {
        self.state.lock().unwrap().era = era;
    }

    /// The only modern version accepted (default `2026-07-28`).
    pub fn set_modern_version(&self, version: &str) {
        self.state.lock().unwrap().modern_version = version.to_string();
    }

    /// The `data.supported` list of an `UnsupportedProtocolVersion` answer
    /// (default: the one modern version accepted).
    pub fn set_supported(&self, versions: &[&str]) {
        let versions = versions.iter().map(|v| v.to_string()).collect();
        self.state.lock().unwrap().supported = Some(versions);
    }

    /// When set, a modern request is answered 400
    /// `MissingRequiredClientCapability` (−32021).
    pub fn set_required_capability(&self, required: bool) {
        self.state.lock().unwrap().required_capability = required;
    }

    /// Pad every JSON-RPC error body's `data` with `bytes` of filler.
    pub fn set_error_padding(&self, bytes: usize) {
        self.state.lock().unwrap().error_padding = bytes;
    }

    /// When unset, a legacy `initialize` issues no `Mcp-Session-Id` (the
    /// spec's MAY) and sessionless legacy requests are served.
    pub fn set_issue_sessions(&self, issue: bool) {
        self.state.lock().unwrap().issue_sessions = issue;
    }

    /// When set, every `200` answer is framed as `text/event-stream`.
    pub fn set_sse(&self, sse: bool) {
        self.state.lock().unwrap().sse = sse;
    }

    /// Answer every authorized request with `status` and `body` verbatim.
    pub fn set_forced(&self, answer: Option<(&'static str, String)>) {
        self.state.lock().unwrap().forced = answer;
    }

    /// Forget every issued session: the next session request is 404.
    pub fn forget_sessions(&self) {
        self.state.lock().unwrap().sessions.clear();
    }

    /// When set, every session-carrying `tools/call` is 404 (the session
    /// expired); the handshake itself still succeeds.
    pub fn set_sessions_expire(&self, expire: bool) {
        self.state.lock().unwrap().sessions_expire = expire;
    }

    /// Story 23-1 — protect the endpoint as an OAuth resource: a request is authorized
    /// when it carries `Authorization: Bearer <t>` with `t` starting with `token_prefix`
    /// (and not revoked); otherwise it is answered 401 with `challenge`.
    pub fn require_oauth(&self, token_prefix: &str, challenge: ChallengeStyle) {
        self.state.lock().unwrap().oauth = Some(OAuthRule {
            prefix: token_prefix.to_owned(),
            revoked: Vec::new(),
            reject_all: false,
            insufficient_scope: false,
            forbid_initialize: None,
            open_probe: false,
            reject_initialize: false,
            challenge,
        });
    }

    /// The authorization server revoked `token`: it is answered 401 from now on.
    pub fn revoke_token(&self, token: &str) {
        if let Some(rule) = self.state.lock().unwrap().oauth.as_mut() {
            rule.revoked.push(token.to_owned());
        }
    }

    /// Answer 401 to every token (an MCP server that rejects whatever it is given).
    pub fn reject_every_token(&self, reject: bool) {
        if let Some(rule) = self.state.lock().unwrap().oauth.as_mut() {
            rule.reject_all = reject;
        }
    }

    /// A 401 during the handshake even if the preceding era probe accepted the token.
    pub fn reject_initialize(&self) {
        self.state
            .lock()
            .unwrap()
            .oauth
            .as_mut()
            .unwrap()
            .reject_initialize = true;
    }

    /// Answer 403 `insufficient_scope` to every authorized request.
    pub fn require_scope_step_up(&self, on: bool) {
        if let Some(rule) = self.state.lock().unwrap().oauth.as_mut() {
            rule.insufficient_scope = on;
        }
    }

    /// Answer an authorized `initialize` with a 403 worded as `refusal` (`None` stops it).
    pub fn forbid_initialize(&self, refusal: Option<InitializeRefusal>) {
        if let Some(rule) = self.state.lock().unwrap().oauth.as_mut() {
            rule.forbid_initialize = refusal;
        }
    }

    /// A legacy server answers the client's modern-shaped first request with its era error
    /// BEFORE it asks for a token, so the client's first 401 is the one on `initialize`.
    pub fn leave_the_era_probe_open(&self, open: bool) {
        if let Some(rule) = self.state.lock().unwrap().oauth.as_mut() {
            rule.open_probe = open;
        }
    }

    /// Serve `body` with `status` for `GET path` (`404` for every other GET).
    pub fn set_document(&self, path: &str, status: &'static str, body: &str) {
        let answer = (status, Vec::new(), body.to_owned());
        let mut state = self.state.lock().unwrap();
        state.documents.retain(|(known, _)| known != path);
        state.documents.push((path.to_owned(), answer));
    }

    /// Answer `GET path` with a 302 to `location`.
    pub fn set_redirect(&self, path: &str, location: &str) {
        let answer = (
            "302 Found",
            vec![("Location", location.to_owned())],
            String::new(),
        );
        let mut state = self.state.lock().unwrap();
        state.documents.retain(|(known, _)| known != path);
        state.documents.push((path.to_owned(), answer));
    }

    /// Story 23-9 — `tools/call` of `tool` answers `result` (the JSON-RPC `result` value as is).
    pub fn set_tool_result(&self, tool: &str, result: serde_json::Value) {
        self.state
            .lock()
            .unwrap()
            .tool_results
            .insert(tool.to_owned(), result);
    }

    /// Story 23-9 — script (`Some`) or clear (`None`) a fault of `tool`'s `tools/call`.
    pub fn set_tool_fault(&self, tool: &str, fault: Option<ToolFault>) {
        let mut state = self.state.lock().unwrap();
        match fault {
            Some(fault) => {
                state.faults.insert(tool.to_owned(), fault);
            }
            None => {
                state.faults.remove(tool);
            }
        }
    }

    /// Story 23-9 — hold the answer of `tool`'s `tools/call` at the gate, AFTER the handler ran,
    /// until [`Self::release_tool_response`]. A held answer FAILS CLOSED when the fixture drops
    /// or [`FIXTURE_DEADLINE`] passes: the connection closes unanswered.
    pub fn hold_tool_response(&self, tool: &str) {
        self.state.lock().unwrap().hold = Some(tool.to_owned());
        *self.gate.held.lock().unwrap() = true;
    }

    /// Open the gate of [`Self::hold_tool_response`].
    pub fn release_tool_response(&self) {
        *self.gate.held.lock().unwrap() = false;
        self.gate.opened.notify_all();
    }

    /// What was counted of `tool`'s `tools/call` so far.
    pub fn tool_counts(&self, tool: &str) -> ToolCounts {
        self.state
            .lock()
            .unwrap()
            .counts
            .get(tool)
            .copied()
            .unwrap_or_default()
    }

    /// Block up to `secs` until `ready(counts of tool)` holds; `false` on timeout. A bounded
    /// wait on a state change, never a sleep.
    pub fn wait_tool_counts(
        &self,
        tool: &str,
        secs: u64,
        ready: impl Fn(ToolCounts) -> bool,
    ) -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(secs);
        let mut state = self.state.lock().unwrap();
        loop {
            let counts = state.counts.get(tool).copied().unwrap_or_default();
            if ready(counts) {
                return true;
            }
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return false;
            }
            state = self.changed.wait_timeout(state, left).unwrap().0;
        }
    }
}

impl Drop for ConformantMcp {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        // A held answer must not keep the server thread alive: it fails closed.
        self.gate.closed.store(true, Ordering::SeqCst);
        self.gate.opened.notify_all();
        if let Some(handle) = self.server_handle.take() {
            let _ = handle.join();
        }
    }
}

/// How a protected [`ConformantMcp`] words its 401 (Story 23-1).
#[derive(Debug, Clone)]
pub enum ChallengeStyle {
    /// `Bearer resource_metadata="<url>"` and, when given, `scope="<scope>"`.
    Metadata { url: String, scope: Option<String> },
    /// `Bearer` and nothing else: discovery falls back to the well-known URIs.
    Bare,
    /// No `WWW-Authenticate` header at all.
    Absent,
}

/// How a protected legacy [`ConformantMcp`] words a 403 to an authorized `initialize`
/// (Story 23-1). It mints no token and is never replayed by the fixture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitializeRefusal {
    /// `WWW-Authenticate: Bearer error="insufficient_scope"` (RFC 6750 §3.1).
    InsufficientScope,
    /// The same words in a header that is not `WWW-Authenticate`.
    UnrelatedHeader,
    /// No challenge header at all.
    NoChallenge,
}

impl InitializeRefusal {
    fn headers(self) -> Vec<(&'static str, String)> {
        const CHALLENGE: &str = r#"Bearer error="insufficient_scope", scope="files:write""#;
        match self {
            Self::InsufficientScope => vec![("WWW-Authenticate", CHALLENGE.into())],
            Self::UnrelatedHeader => vec![("X-Auth-Detail", CHALLENGE.into())],
            Self::NoChallenge => Vec::new(),
        }
    }
}

impl ChallengeStyle {
    fn header(&self) -> Option<String> {
        match self {
            Self::Metadata { url, scope } => Some(match scope {
                Some(scope) => format!(r#"Bearer resource_metadata="{url}", scope="{scope}""#),
                None => format!(r#"Bearer resource_metadata="{url}""#),
            }),
            Self::Bare => Some("Bearer".to_owned()),
            Self::Absent => None,
        }
    }
}

struct OAuthRule {
    prefix: String,
    revoked: Vec<String>,
    reject_all: bool,
    insufficient_scope: bool,
    forbid_initialize: Option<InitializeRefusal>,
    open_probe: bool,
    reject_initialize: bool,
    challenge: ChallengeStyle,
}

impl OAuthRule {
    fn accepts(&self, token: &str) -> bool {
        !self.reject_all
            && token.starts_with(&self.prefix)
            && !self.revoked.iter().any(|t| t == token)
    }
}

/// The longest a held gate or an arrival wait lasts. Past it the fixture FAILS CLOSED: a gate
/// drops the connection (the held request is never answered) and a wait panics, so a test can
/// never turn green because a gate was released for it.
const FIXTURE_DEADLINE: Duration = Duration::from_secs(30);

/// A canned HTTP answer of [`OAuthFixture`].
#[derive(Debug, Clone)]
pub struct HttpAnswer {
    status: &'static str,
    headers: Vec<(String, String)>,
    body: String,
    hold_body: bool,
}

impl HttpAnswer {
    pub fn new(status: &'static str, body: &str) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: body.to_owned(),
            hold_body: false,
        }
    }

    /// A 302 to `location`.
    pub fn redirect(location: &str) -> Self {
        Self::new("302 Found", "").with_header("Location", location)
    }

    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    /// For a held token endpoint, send headers then hold its nonempty body.
    pub fn with_held_body(mut self) -> Self {
        assert!(!self.body.is_empty());
        self.hold_body = true;
        self
    }
}

fn write_answer(stream: &mut std::net::TcpStream, answer: &HttpAnswer, gate: Option<&Gate>) {
    use std::io::Write as _;
    if !answer.hold_body && gate.is_some_and(|gate| !gate.pass()) {
        return;
    }
    let extra: String = answer
        .headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect();
    let head = format!(
        "HTTP/1.1 {}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n{extra}\r\n",
        answer.status, answer.body.len(),
    );
    if stream.write_all(head.as_bytes()).is_err() {
        return;
    }
    if let Some(gate) = gate.filter(|_| answer.hold_body) {
        gate.body_started.store(true, Ordering::SeqCst);
        if !gate.pass() {
            return;
        }
    }
    let _ = stream.write_all(answer.body.as_bytes());
}

/// A gate a request waits at until the test opens it; closing the fixture releases nobody
/// into an answer (they are dropped).
struct Gate {
    held: Mutex<bool>,
    closed: AtomicBool,
    body_started: AtomicBool,
    opened: std::sync::Condvar,
}

impl Gate {
    fn open() -> Self {
        Self {
            held: Mutex::new(false),
            closed: AtomicBool::new(false),
            body_started: AtomicBool::new(false),
            opened: std::sync::Condvar::new(),
        }
    }

    /// True when the request may be answered: the gate is open and the fixture is alive.
    fn pass(&self) -> bool {
        let deadline = std::time::Instant::now() + FIXTURE_DEADLINE;
        let mut held = self.held.lock().unwrap();
        while *held && !self.closed.load(Ordering::SeqCst) {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return false;
            }
            held = self.opened.wait_timeout(held, left).unwrap().0;
        }
        !self.closed.load(Ordering::SeqCst)
    }
}

/// What the token endpoint of an [`OAuthFixture`] answers.
#[derive(Debug, Clone)]
pub enum TokenMode {
    /// 200 with a fresh token `<prefix><n>`, `token_type` `Bearer` and `expires_in`.
    Issue { expires_in: Option<u64> },
    /// Anything else, verbatim.
    Answer(HttpAnswer),
}

struct AuthState {
    token_path: String,
    documents: Vec<(String, HttpAnswer)>,
    mode: TokenMode,
    issued: usize,
    prefix: String,
    requests: Vec<McpRequestCapture>,
    token_arrivals: usize,
}

/// Story 23-1 — a fixture authorization server: RFC 8414 metadata, a token endpoint with a
/// gate and failure switches, and the capture of every request in arrival order. Plain
/// `http://127.0.0.1:P` (no test root store, D-23-0b-05 a). One thread per connection, so
/// a held token request blocks nothing else.
pub struct OAuthFixture {
    base: String,
    issuer: String,
    state: Arc<Mutex<AuthState>>,
    arrivals: Arc<std::sync::Condvar>,
    gate: Arc<Gate>,
    shutdown: Arc<AtomicBool>,
    accept: Option<std::thread::JoinHandle<()>>,
    workers: Arc<Mutex<Vec<std::thread::JoinHandle<()>>>>,
}

impl OAuthFixture {
    /// Issuer `http://127.0.0.1:P`; tokens are `<token_prefix>1`, `<token_prefix>2`, …
    pub fn start(token_prefix: &str) -> Self {
        Self::start_at(token_prefix, "")
    }

    /// Issuer `http://127.0.0.1:P<issuer_path>` (metadata at the path-inserted RFC 8414 URI).
    pub fn start_at(token_prefix: &str, issuer_path: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("OAuthFixture: bind");
        let base = format!("http://{}", listener.local_addr().unwrap());
        listener
            .set_nonblocking(true)
            .expect("OAuthFixture: set_nonblocking");
        let issuer = format!("{base}{issuer_path}");
        let state = Arc::new(Mutex::new(AuthState {
            token_path: "/token".to_owned(),
            documents: Vec::new(),
            mode: TokenMode::Issue { expires_in: None },
            issued: 0,
            prefix: token_prefix.to_owned(),
            requests: Vec::new(),
            token_arrivals: 0,
        }));
        let fixture_documents = [(
            format!("/.well-known/oauth-authorization-server{issuer_path}"),
            HttpAnswer::new(
                "200 OK",
                &serde_json::json!({
                    "issuer": issuer,
                    "token_endpoint": format!("{base}/token"),
                    "token_endpoint_auth_methods_supported": ["client_secret_basic"],
                })
                .to_string(),
            ),
        )];
        state.lock().unwrap().documents.extend(fixture_documents);
        let arrivals = Arc::new(std::sync::Condvar::new());
        let gate = Arc::new(Gate::open());
        let shutdown = Arc::new(AtomicBool::new(false));
        let workers = Arc::new(Mutex::new(Vec::new()));
        let accept = {
            let (state, arrivals, gate) =
                (Arc::clone(&state), Arc::clone(&arrivals), Arc::clone(&gate));
            let (shutdown, workers) = (Arc::clone(&shutdown), Arc::clone(&workers));
            std::thread::spawn(move || {
                while let Some(mut stream) = accept_until(&listener, &shutdown) {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                    let (state, arrivals, gate) =
                        (Arc::clone(&state), Arc::clone(&arrivals), Arc::clone(&gate));
                    let worker = std::thread::spawn(move || {
                        let Some(request) = read_http_request(&mut stream) else {
                            return;
                        };
                        let (answer, is_token) = auth_answer(&state, &arrivals, request);
                        write_answer(&mut stream, &answer, is_token.then_some(&*gate));
                    });
                    workers.lock().unwrap().push(worker);
                }
            })
        };
        Self {
            base,
            issuer,
            state,
            arrivals,
            gate,
            shutdown,
            accept: Some(accept),
            workers,
        }
    }

    /// The pinned issuer: `http://127.0.0.1:P[<path>]`.
    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    /// `http://127.0.0.1:P` (no path).
    pub fn base(&self) -> &str {
        &self.base
    }

    /// The token endpoint the default metadata names.
    pub fn token_endpoint(&self) -> String {
        format!("{}/token", self.base)
    }

    /// Serve `answer` for `GET path`, replacing what is there.
    pub fn set_document(&self, path: &str, answer: HttpAnswer) {
        let mut state = self.state.lock().unwrap();
        state.documents.retain(|(known, _)| known != path);
        state.documents.push((path.to_owned(), answer));
    }

    /// Stop serving `GET path` (it answers 404).
    pub fn remove_document(&self, path: &str) {
        self.state
            .lock()
            .unwrap()
            .documents
            .retain(|(known, _)| known != path);
    }

    pub fn set_token_mode(&self, mode: TokenMode) {
        self.state.lock().unwrap().mode = mode;
    }

    /// Hold every token request at the gate (counted on arrival) until [`Self::release_token_endpoint`].
    pub fn hold_token_endpoint(&self) {
        *self.gate.held.lock().unwrap() = true;
    }

    pub fn release_token_endpoint(&self) {
        *self.gate.held.lock().unwrap() = false;
        self.gate.opened.notify_all();
    }

    pub fn token_body_was_held(&self) -> bool {
        self.gate.body_started.load(Ordering::SeqCst)
    }

    /// Block until `count` token requests have ARRIVED (answered or held). Panics past the
    /// fixture deadline: a missing arrival is a failed test, never a skipped assertion.
    pub fn wait_token_requests(&self, count: usize) {
        let deadline = std::time::Instant::now() + FIXTURE_DEADLINE;
        let mut state = self.state.lock().unwrap();
        while state.token_arrivals < count {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(
                !left.is_zero(),
                "OAuthFixture: {count} token requests never arrived (saw {})",
                state.token_arrivals
            );
            state = self.arrivals.wait_timeout(state, left).unwrap().0;
        }
    }

    /// Every request served so far, in arrival order (a held one counts from its arrival).
    pub fn requests(&self) -> Vec<McpRequestCapture> {
        self.state.lock().unwrap().requests.clone()
    }

    /// The token-endpoint requests (`POST /token`) in arrival order.
    pub fn token_requests(&self) -> Vec<McpRequestCapture> {
        self.requests()
            .into_iter()
            .filter(|request| request.method == "POST" && request.path == "/token")
            .collect()
    }
}

/// One request of the fixture authorization server.
fn auth_answer(
    state: &Mutex<AuthState>,
    arrivals: &std::sync::Condvar,
    request: McpRequestCapture,
) -> (HttpAnswer, bool) {
    let mut state = state.lock().unwrap();
    let is_token = request.method == "POST" && request.path == state.token_path;
    let answer = if is_token {
        state.token_arrivals += 1;
        arrivals.notify_all();
        match &state.mode {
            TokenMode::Answer(answer) => answer.clone(),
            TokenMode::Issue { expires_in } => {
                let expires_in = *expires_in;
                state.issued += 1;
                let mut body = serde_json::json!({
                    "access_token": format!("{}{}", state.prefix, state.issued),
                    "token_type": "Bearer",
                });
                if let Some(seconds) = expires_in {
                    body["expires_in"] = seconds.into();
                }
                HttpAnswer::new("200 OK", &body.to_string())
            }
        }
    } else {
        state
            .documents
            .iter()
            .find(|(path, _)| *path == request.path && request.method == "GET")
            .map(|(_, answer)| answer.clone())
            .unwrap_or_else(|| HttpAnswer::new("404 Not Found", ""))
    };
    state.requests.push(request);
    (answer, is_token)
}

impl Drop for OAuthFixture {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.gate.closed.store(true, Ordering::SeqCst);
        self.gate.opened.notify_all();
        if let Some(accept) = self.accept.take() {
            let _ = accept.join();
        }
        let workers = std::mem::take(&mut *self.workers.lock().unwrap());
        for worker in workers {
            let _ = worker.join();
        }
    }
}

/// A replay/record LLM provider keyed by a cassette file.
#[derive(Default)]
pub struct ReplayProvider {
    cassette_source: Option<PathBuf>,
    cassette_file: Option<PathBuf>,
}

impl ReplayProvider {
    pub fn cassette(path: &str) -> Self {
        let src = Path::new(path);
        let tmp = tempfile::Builder::new()
            .prefix("maos-cassette-")
            .suffix(".json")
            .tempfile()
            .expect("ReplayProvider: failed to create temp cassette file");
        let dest = tmp.into_temp_path().to_path_buf();
        if src.exists() {
            std::fs::copy(src, &dest)
                .unwrap_or_else(|e| panic!("ReplayProvider: failed to copy cassette {path}: {e}"));
        }
        Self {
            cassette_source: Some(src.to_path_buf()),
            cassette_file: Some(dest),
        }
    }

    /// Queue a computed scalar the Spirit emits this turn (e.g.
    /// `(butler::SCALAR_TAG_BELIEF_VARIANCE, 0.78)`).
    ///
    /// Placeholder for future cassette-injection use (no callers yet).
    /// TODO: inject queued scalars into the cassette JSON when a consumer exists.
    pub fn queue_scalar(&self, _tag: &str, _value: f64) {}

    /// The cassette path the child reads (`replay`) or writes (`record`).
    /// `child_mode` is the child's EFFECTIVE `MAOS_INFERENCE_MODE`.
    pub fn cassette_path(&self, child_mode: Option<&str>) -> Option<&Path> {
        if child_mode == Some("record") {
            self.cassette_source.as_deref()
        } else {
            self.cassette_file.as_deref()
        }
    }
}

/// A temp-dir audit DB. The test subprocess writes its journal/audit here via
/// `MAOS_HOME` env seam. After the subprocess exits, use `maos_audit::query` on
/// `self.transparency_log_path()` to assert journaled rows.
pub struct AuditDb {
    _temp: (),
    dir: PathBuf,
    _tempdir_handle: Option<tempfile::TempDir>,
}

impl Default for AuditDb {
    fn default() -> Self {
        Self::temp()
    }
}

impl AuditDb {
    pub fn temp() -> Self {
        let td = tempfile::Builder::new()
            .prefix("maos-journey-audit-")
            .tempdir()
            .expect("AuditDb::temp(): failed to create tempdir");
        std::fs::create_dir_all(td.path().join("audit")).ok();
        std::fs::create_dir_all(td.path().join("journal")).ok();
        std::fs::create_dir_all(td.path().join("xdg").join("maos").join("audit")).ok();
        let path = td.path().to_path_buf();
        Self {
            _temp: (),
            dir: path,
            _tempdir_handle: Some(td),
        }
    }

    pub fn path(&self) -> &Path {
        &self.dir
    }

    pub fn transparency_log_path(&self) -> PathBuf {
        self.dir.join("audit").join("transparency.sqlite")
    }
}

/// A pseudo-terminal driving a `maos run ...` subprocess against a [`JourneyWorld`].
pub struct Pty {
    _command: String,
    child: Mutex<Option<Box<dyn portable_pty::Child + Send>>>,
    reader_handle: Mutex<Option<std::thread::JoinHandle<()>>>,
    screen_buf: Arc<Mutex<Vec<u8>>>,
    master: Mutex<Option<Box<dyn portable_pty::MasterPty + Send>>>,
    /// Story 16-2 / D-16-2-K — the master's writer, taken ONCE at spawn
    /// (`take_writer` yields the only handle). `send_line` and `send_eof`
    /// write through it; before 16-2 the harness could only READ a PTY.
    writer: parking_lot::Mutex<Option<Box<dyn std::io::Write + Send>>>,
}

impl Pty {
    /// Spawn the given `maos run ...` command against the world's seams.
    pub fn spawn(command: &str, world: &JourneyWorld) -> Self {
        let pty_system = portable_pty::native_pty_system();
        let pair = pty_system
            .openpty(portable_pty::PtySize {
                rows: 50,
                cols: 240,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("Pty::spawn: failed to open PTY");

        let parts: Vec<&str> = command.split_whitespace().collect();
        let (prog, args) = if parts.is_empty() {
            panic!("Pty::spawn: empty command");
        } else {
            (parts[0], &parts[1..])
        };

        let workspace_root = std::env::var("CARGO_MANIFEST_DIR")
            .map(|d| PathBuf::from(d).join("..").join(".."))
            .unwrap_or_else(|_| PathBuf::from("."));

        let mut cmd = portable_pty::CommandBuilder::new(prog);
        cmd.args(args);
        cmd.cwd(&workspace_root);
        for (k, v) in world.env() {
            cmd.env(k, v);
        }

        // 15-6 §A6 review P1: a cassette-free world must not inherit an
        // outer MAOS_INFERENCE_MODE — the nightly rerecord leg exports
        // `record` job-wide, and the selector would refuse a cassette-free
        // child before the journey runs. Cassette-bearing worlds keep it:
        // they are that leg's re-record targets.
        if !world.env().contains_key("MAOS_REPLAY_CASSETTE") {
            cmd.env_remove("MAOS_INFERENCE_MODE");
        }
        let pty_writer = pair
            .master
            .take_writer()
            .expect("Pty::spawn: failed to take master writer");

        let child = pair
            .slave
            .spawn_command(cmd)
            .expect("Pty::spawn: failed to spawn command");

        let screen_buf = Arc::new(Mutex::new(Vec::new()));
        let buf_clone = Arc::clone(&screen_buf);
        let mut reader = pair
            .master
            .try_clone_reader()
            .expect("Pty::spawn: failed to clone PTY reader");

        let reader_handle = std::thread::spawn(move || {
            let mut tmp = [0u8; 4096];
            loop {
                match reader.read(&mut tmp) {
                    Ok(0) => break,
                    Ok(n) => {
                        buf_clone.lock().unwrap().extend_from_slice(&tmp[..n]);
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            _command: command.to_string(),
            child: Mutex::new(Some(child)),
            reader_handle: Mutex::new(Some(reader_handle)),
            screen_buf,
            master: Mutex::new(Some(pair.master)),
            writer: parking_lot::Mutex::new(Some(pty_writer)),
        }
    }

    /// Story 16-2 / D-16-2-K — type a line into the child's stdin:
    /// CR-terminated (a PTY line ends at CR; LF alone does not submit in
    /// canonical mode).
    pub fn send_line(&self, line: &str) {
        let mut writer = self.writer.lock();
        let writer = writer
            .as_mut()
            .expect("Pty::send_line: writer taken (Pty dropped?)");
        writer
            .write_all(format!("{line}\r").as_bytes())
            .expect("Pty::send_line: write failed");
        writer.flush().expect("Pty::send_line: flush failed");
    }

    /// Story 16-2 / D-16-2-K — end the REPL: `0x04` (Ctrl-D) in canonical
    /// mode delivers EOF. `send_line` cannot end the session.
    pub fn send_eof(&self) {
        let mut writer = self.writer.lock();
        let writer = writer
            .as_mut()
            .expect("Pty::send_eof: writer taken (Pty dropped?)");
        writer
            .write_all(&[0x04])
            .expect("Pty::send_eof: write failed");
        writer.flush().expect("Pty::send_eof: flush failed");
    }

    /// The current rendered screen via `vt100::Parser`.
    pub fn screen(&self) -> Screen {
        let buf = self.screen_buf.lock().unwrap();
        let mut parser = vt100::Parser::new(50, 240, 0);
        parser.process(&buf);
        let text = parser.screen().contents();
        Screen(text)
    }

    /// Poll the rendered screen until it contains ANY of `needles`, or
    /// `timeout` elapses. Returns `true` if one appeared in time.
    ///
    /// The bounded wall-clock poll lives here in the harness (not in test
    /// bodies) so `tests/journey_*.rs` stay clean under the JB-7 / H4
    /// no-wallclock guard ([`guards::assert_no_wallclock_or_fixed_sleep`]).
    pub fn wait_for_screen(&self, needles: &[&str], timeout: Duration) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let screen = self.screen();
            if needles.iter().any(|n| screen.contains(n)) {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Wait for the child process to exit with a 30 s timeout.
    ///
    /// Returns `Some(status)` if the child exited within the deadline,
    /// or `None` if it is still running (or was already reaped).
    pub fn wait(&self) -> Option<portable_pty::ExitStatus> {
        self.wait_with_timeout(Duration::from_secs(30))
    }

    /// Poll `try_wait()` at 100 ms intervals until `timeout` elapses.
    ///
    /// If the child hasn't exited by the deadline, kills it and returns `None`.
    pub fn wait_with_timeout(&self, timeout: Duration) -> Option<portable_pty::ExitStatus> {
        let mut child_lock = self.child.lock().unwrap();
        let child = match child_lock.as_mut() {
            Some(c) => c,
            None => return None,
        };
        let deadline = std::time::Instant::now() + timeout;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) => {} // still running
                Err(_) => return None,
            }
            if std::time::Instant::now() >= deadline {
                let _ = child.kill();
                return None;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let _ = child.kill();
            // Bounded wait: poll try_wait for up to 5 s, then give up.
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            loop {
                match child.try_wait() {
                    Ok(Some(_)) | Err(_) => break,
                    Ok(None) if std::time::Instant::now() >= deadline => break,
                    Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                }
            }
        }
        drop(self.master.lock().unwrap().take());
        if let Some(handle) = self.reader_handle.lock().unwrap().take() {
            let _ = handle.join();
        }
    }
}

/// A rendered terminal screen. [`Screen::contains`] is REAL (the assertion
/// surface); the rendering that fills it is `vt100`-based.
pub struct Screen(String);

impl Screen {
    pub fn contains(&self, needle: &str) -> bool {
        self.0.contains(needle)
    }

    /// The raw rendered text (for richer assertions).
    pub fn text(&self) -> &str {
        &self.0
    }
}

/// The world's replay LLM provider (the sketch's `world_llm` free-fn — bound
/// here so JB-3's `world_llm(&world).queue_scalar(...)` resolves).
pub fn world_llm(world: &JourneyWorld) -> &ReplayProvider {
    &world.llm
}

/// H1–H6 hermeticity guards.
pub mod guards {
    /// JB-7 — assert a test source reads no wall-clock and uses no fixed `sleep`.
    pub fn assert_no_wallclock_or_fixed_sleep(test_source_path: &str) {
        let content = std::fs::read_to_string(test_source_path)
            .unwrap_or_else(|e| panic!("guards: failed to read {test_source_path}: {e}"));

        let forbidden = [
            "Instant::now()",
            "SystemTime::now()",
            "thread::sleep(",
            "std::thread::sleep(",
            "tokio::time::sleep(",
            "sleep(Duration",
        ];

        for (line_no, line) in content.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            for pat in &forbidden {
                if line.contains(pat) {
                    panic!(
                        "guards: H4 violation in {}:{}: forbidden pattern '{}' found in: {}",
                        test_source_path,
                        line_no + 1,
                        pat,
                        trimmed
                    );
                }
            }
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Story 16-2 / D-16-2-K — bounded subprocess helpers (the no-wallclock
// guard's rule: bounded waits live HERE, never in a test body)
// ─────────────────────────────────────────────────────────────────────────────

/// One bounded child run with the WORLD's env only — never the runner's
/// `HOME` (16-1's decoy door holds the runner's real `control.json`
/// endpoint inside the workspace suite, so any inherited home collides).
#[derive(Debug, Clone)]
pub struct BoundedRun {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Per-stream diagnostic capture ceiling. Readers continue draining after the
/// ceiling so a noisy child cannot block on a full pipe or grow the harness
/// without bound.
const CAPTURE_LIMIT_BYTES: usize = 8 * 1024 * 1024;

fn drain_bounded(mut pipe: impl std::io::Read) -> Vec<u8> {
    let mut captured = Vec::with_capacity(CAPTURE_LIMIT_BYTES);
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let Ok(read) = pipe.read(&mut chunk) else {
            break;
        };
        if read == 0 {
            break;
        }
        let remaining = CAPTURE_LIMIT_BYTES.saturating_sub(captured.len());
        captured.extend_from_slice(&chunk[..read.min(remaining)]);
    }
    captured
}

/// Run `program args` against the world's env, bounded by `timeout_secs`.
/// `extra_env` rides ALONGSIDE the world env (e.g. a cassette copy).
/// The pipes drain on two threads WHILE the bounded loop runs (D-16-3-O), so
/// a child that fills either pipe buffer still exits inside the bound.
pub fn run_bounded(
    world: &JourneyWorld,
    program: &str,
    args: &[&str],
    extra_env: &[(&str, &str)],
    timeout_secs: u64,
    label: &str,
) -> BoundedRun {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default());
    for (k, v) in world.env() {
        cmd.env(k, v);
    }
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    let mut child = cmd
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("{label}: spawn failed: {e}"));
    // D-16-3-O — drain BOTH pipes WHILE the bounded loop runs, not after it:
    // a child writing past the OS pipe buffer (~64 KiB) blocks on write
    // forever when nobody reads, so the old drain-after-exit shape
    // (`wait_with_output` only once `try_wait` yielded `Some`) never reached
    // its drain, the deadline fired, and a full-pipe hang was misreported as
    // a timeout (`deferred-work.md:938`, closed by Story 16-3).
    let stdout_pipe = child.stdout.take().expect("stdout was piped");
    let stderr_pipe = child.stderr.take().expect("stderr was piped");
    let stdout_drain = std::thread::spawn(move || drain_bounded(stdout_pipe));
    let stderr_drain = std::thread::spawn(move || drain_bounded(stderr_pipe));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                // The child is reaped, so both write ends are closed and the
                // drainers see EOF; the joins carry the whole capture.
                let out = stdout_drain.join().expect("stdout drain thread panicked");
                let err = stderr_drain.join().expect("stderr drain thread panicked");
                return BoundedRun {
                    code: status.code(),
                    stdout: String::from_utf8_lossy(&out).into_owned(),
                    stderr: String::from_utf8_lossy(&err).into_owned(),
                };
            }
            Ok(None) if std::time::Instant::now() >= deadline => {
                // The drainers are deliberately NOT joined on this path: the
                // kill closes the child's write ends so they reach EOF on
                // their own, and a descendant still holding a pipe is 17-1
                // AC4's tree teardown, not this helper's bound.
                let _ = child.kill();
                let _ = child.wait();
                panic!("{label}: did not exit within {timeout_secs}s");
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(e) => panic!("{label}: wait failed: {e}"),
        }
    }
}

/// Poll a condition at 50 ms until it holds or `timeout_secs` elapses.
/// Returns `true` when it held; `false` on timeout (the caller asserts).
pub fn wait_until(timeout_secs: u64, label: &str, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);
    loop {
        if cond() {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            eprintln!("{label}: condition not met within {timeout_secs}s");
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Story 23.9 — production-daemon journeys (`maos run … --live`, with or without `--once`)
// ─────────────────────────────────────────────────────────────────────────────

/// An isolated `maos` home for a daemon journey: the home, a fixed benign 0600 audit signing
/// seed (a keyed daemon journals), and the minimal environment every child of it gets (nothing
/// of the runner's `HOME`, so no decoy door or developer endpoint is found).
pub struct DaemonHome {
    home: tempfile::TempDir,
    logs: tempfile::TempDir,
    key: PathBuf,
}

impl Default for DaemonHome {
    fn default() -> Self {
        Self::new()
    }
}

impl DaemonHome {
    pub fn new() -> Self {
        let logs = tempfile::tempdir().expect("DaemonHome: logs dir");
        let key = logs.path().join("audit-signing.key");
        std::fs::write(&key, "23".repeat(32)).expect("DaemonHome: write the signing seed");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600))
                .expect("DaemonHome: chmod the signing seed");
        }
        Self {
            home: tempfile::tempdir().expect("DaemonHome: home dir"),
            logs,
            key,
        }
    }

    /// The `MAOS_HOME` of the daemon.
    pub fn path(&self) -> &Path {
        self.home.path()
    }

    /// Where the daemon's transparency journal lives once it ran.
    pub fn journal_path(&self) -> PathBuf {
        self.home.path().join("audit/transparency.sqlite")
    }

    fn command(&self, program: &str, extra_env: &[(String, String)]) -> std::process::Command {
        let mut cmd = std::process::Command::new(program);
        cmd.current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.home.path())
            .env("MAOS_HOME", self.home.path())
            .env("XDG_DATA_HOME", self.home.path().join("xdg"))
            .env("MAOS_AUDIT_KEY", &self.key)
            .env("MAOS_SECRETS_BACKEND", "env")
            .env("MAOS_OLLAMA_URL", "skip")
            // Epic 24.1: no operator policy, no operator commands (`operator_unavailable`).
            .env(
                "MAOS_OPERATOR_POLICY_FILE",
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../maos-bin/tests/fixtures/operator-permit-all.cedar"
                ),
            );
        for (name, value) in extra_env {
            cmd.env(name, value);
        }
        cmd
    }

    /// One bounded child run in this home (`maos init`, `maosctl …`).
    pub fn run(
        &self,
        program: &str,
        args: &[&str],
        extra_env: &[(String, String)],
        timeout_secs: u64,
        label: &str,
    ) -> BoundedRun {
        let mut cmd = self.command(program, extra_env);
        cmd.args(args);
        bounded_command(cmd, timeout_secs, label)
    }

    /// Start `maos <args>` as a daemon whose stdout and stderr go to files (read any time,
    /// never a full pipe).
    pub fn spawn(&self, maos: &str, args: &[&str], extra_env: &[(String, String)]) -> Daemon {
        let stdout = self.logs.path().join("daemon.stdout");
        let stderr = self.logs.path().join("daemon.stderr");
        let child = self
            .command(maos, extra_env)
            .args(args)
            .stdout(std::process::Stdio::from(
                std::fs::File::create(&stdout).expect("Daemon: stdout file"),
            ))
            .stderr(std::process::Stdio::from(
                std::fs::File::create(&stderr).expect("Daemon: stderr file"),
            ))
            .spawn()
            .expect("Daemon: spawn the daemon");
        Daemon {
            child: Some(child),
            stdout,
            stderr,
        }
    }
}

/// A running `maos` daemon child of a [`DaemonHome`]; killed when dropped.
pub struct Daemon {
    child: Option<std::process::Child>,
    stdout: PathBuf,
    stderr: PathBuf,
}

impl Daemon {
    /// Everything the daemon wrote to stdout so far.
    pub fn stdout(&self) -> String {
        std::fs::read_to_string(&self.stdout).unwrap_or_default()
    }

    /// Everything the daemon wrote to stderr so far.
    pub fn stderr(&self) -> String {
        std::fs::read_to_string(&self.stderr).unwrap_or_default()
    }

    /// Whether the daemon already exited.
    pub fn has_exited(&mut self) -> bool {
        match self.child.as_mut() {
            Some(child) => !matches!(child.try_wait(), Ok(None)),
            None => true,
        }
    }

    /// Wait up to `timeout_secs` for the daemon to exit; a child still running then is killed
    /// and the wait panics with its stderr.
    pub fn wait_exit(&mut self, timeout_secs: u64, label: &str) -> std::process::ExitStatus {
        let deadline = std::time::Instant::now() + Duration::from_secs(timeout_secs);
        loop {
            let child = self.child.as_mut().expect("Daemon: already reaped");
            match child.try_wait() {
                Ok(Some(status)) => {
                    self.child = None;
                    return status;
                }
                Ok(None) if std::time::Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    self.child = None;
                    panic!(
                        "{label}: the daemon did not exit within {timeout_secs}s; stderr:\n{}",
                        self.stderr()
                    );
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                Err(error) => panic!("{label}: wait failed: {error}"),
            }
        }
    }

    /// SIGTERM the daemon (its root drains and exits) and wait up to `timeout_secs`.
    pub fn terminate(&mut self, timeout_secs: u64, label: &str) -> std::process::ExitStatus {
        let pid = self.child.as_ref().expect("Daemon: already reaped").id();
        let signalled = std::process::Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status()
            .expect("Daemon: run kill");
        assert!(signalled.success(), "{label}: could not signal pid {pid}");
        self.wait_exit(timeout_secs, label)
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            if matches!(child.try_wait(), Ok(None)) {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
    }
}

/// [`run_bounded`] for a prepared command (its env is the caller's).
fn bounded_command(mut cmd: std::process::Command, timeout_secs: u64, label: &str) -> BoundedRun {
    let mut child = cmd
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("{label}: spawn failed: {e}"));
    let stdout_pipe = child.stdout.take().expect("stdout was piped");
    let stderr_pipe = child.stderr.take().expect("stderr was piped");
    let stdout_drain = std::thread::spawn(move || drain_bounded(stdout_pipe));
    let stderr_drain = std::thread::spawn(move || drain_bounded(stderr_pipe));
    let deadline = std::time::Instant::now() + Duration::from_secs(timeout_secs);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let out = stdout_drain.join().expect("stdout drain thread panicked");
                let err = stderr_drain.join().expect("stderr drain thread panicked");
                return BoundedRun {
                    code: status.code(),
                    stdout: String::from_utf8_lossy(&out).into_owned(),
                    stderr: String::from_utf8_lossy(&err).into_owned(),
                };
            }
            Ok(None) if std::time::Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{label}: did not exit within {timeout_secs}s");
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => panic!("{label}: wait failed: {e}"),
        }
    }
}
