//! Story 39.5 — the MCP face on real TLS over the real directed-task registry, with a fake authenticator (the token
//! check is Story 39.6's): the task is committed before it is answered, and a retried key names it across a restart.
#![cfg(feature = "online-adapters")]
#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use maos_bin::directed_task::{
    DirectedTasks, HistoryUnreadable, PeerTask, RowError, RowWrite, RunFailure, SpiritHold,
    SpiritRunState, TaskHalt, TaskHost, TaskLimits, TaskRecord, TaskRunner,
};
use maos_bin::host_config::HostConfig;
use maos_bin::mcp_listener::{start, ListenerDeps, McpListener};
use maos_mcp_server::{AuthFailure, Authenticator, Caller};
use rustls::pki_types::{CertificateDer, ServerName};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

#[path = "support/task_store_kit.rs"]
mod task_store_kit;

#[derive(Default)]
struct Ruptures(Mutex<u32>);

impl maos_a2a_core::cohort::ConsentRuptureSink for Ruptures {
    fn append(&self, _: &maos_domain::frame::IacFrame) -> Result<(), String> {
        *self.0.lock().unwrap() += 1;
        Ok(())
    }
}

/// Rows in memory: the store is the real one.
#[derive(Default)]
struct Rows(Mutex<HashMap<String, TaskRecord>>);

impl TaskHost for Rows {
    fn spirit_state(&self, _: &str) -> SpiritRunState {
        SpiritRunState::Running
    }
    fn now_ns(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos() as u64
    }
    fn write_accepted(&self, record: &TaskRecord) -> Result<RowWrite, RowError> {
        self.0
            .lock()
            .unwrap()
            .insert(record.task_id.clone(), record.clone());
        Ok(RowWrite::Written)
    }
    fn write_terminal(&self, _: &TaskRecord) -> Result<RowWrite, RowError> {
        Ok(RowWrite::Written)
    }
    fn write_store_opened(&self, _: &str) -> Result<RowWrite, RowError> {
        Ok(RowWrite::Written)
    }
    fn retire_claims(&self, _: &str, _: &str) -> Result<usize, RowError> {
        Ok(0)
    }
    fn raise_store_generation(&self, _: &str, _: i64) -> Result<(), RowError> {
        Ok(())
    }
    fn write_halt_resolved(
        &self,
        _: &str,
        _: &str,
        _: &str,
        _: bool,
    ) -> Result<RowWrite, RowError> {
        Ok(RowWrite::Written)
    }
    fn orphan_row(&self, _: &str) -> bool {
        false
    }
    fn halt_since(&self, _: &str, _: u64) -> Option<TaskHalt> {
        None
    }
    fn halt_history(&self, _: &str) -> Result<Option<&'static str>, HistoryUnreadable> {
        Ok(None)
    }
    fn halt_pending_since(&self, _: &str) -> Option<u64> {
        None
    }
    fn spirit_hold(&self, _: &str) -> Option<SpiritHold> {
        None
    }
}

/// Holds its turn until the test lets go.
#[derive(Default)]
struct Held(Mutex<bool>, std::sync::Condvar);

impl Held {
    fn wait(&self) -> Result<String, RunFailure> {
        let mut open = self.0.lock().unwrap();
        while !*open {
            open = self.1.wait(open).unwrap();
        }
        Ok("done".into())
    }
}

impl TaskRunner for Held {
    fn run(
        &self,
        _: [u8; 16],
        _: &str,
        _: Option<&maos_control::Assertion>,
    ) -> Result<String, RunFailure> {
        self.wait()
    }

    /// A task from outside is a peer's turn: without this it would end at once, refused.
    fn run_peer(&self, _: [u8; 16], _: &str, _: &PeerTask<'_>) -> Result<String, RunFailure> {
        self.wait()
    }
}

struct Answers;

impl TaskRunner for Answers {
    fn run(
        &self,
        _: [u8; 16],
        _: &str,
        _: Option<&maos_control::Assertion>,
    ) -> Result<String, RunFailure> {
        Ok("done".into())
    }

    /// A task from outside is a peer's turn.
    fn run_peer(&self, _: [u8; 16], _: &str, _: &PeerTask<'_>) -> Result<String, RunFailure> {
        Ok("done".into())
    }
}

/// Two fixed tokens. The Host file grants `acme` `writer` and `other` `reader`.
struct Fake;

#[async_trait::async_trait]
impl Authenticator for Fake {
    async fn authenticate(&self, bearer: Option<&str>) -> Result<Caller, AuthFailure> {
        let caller = |name: &str| Caller {
            name: name.into(),
            scopes: vec!["maos.task.run".into()],
        };
        match bearer {
            Some("acme-token") => Ok(caller("acme")),
            Some("other-token") => Ok(caller("other")),
            None => Err(AuthFailure::Missing),
            Some(_) => Err(AuthFailure::Rejected),
        }
    }
}

struct World {
    dir: tempfile::TempDir,
    port: u16,
    cert_der: Vec<u8>,
    config: Arc<maos_bin::host_mcp::McpHostConfig>,
    ruptures: Arc<Ruptures>,
}

impl World {
    fn new() -> Self {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let made = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
        std::fs::write(dir.path().join("server.pem"), made.cert.pem()).unwrap();
        let key = dir.path().join("server.key");
        std::fs::write(&key, made.key_pair.serialize_pem()).unwrap();
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        let toml = format!(
            r#"
[host.mcp]
bind = "127.0.0.1:{port}"
public_url = "https://localhost:{port}"
tls_cert = "server.pem"
tls_key = "server.key"

[[host.mcp.expose]]
alias = "writer"
spirit = "writer-spirit"

[[host.mcp.expose]]
alias = "reader"
spirit = "reader-spirit"

[[host.mcp.client]]
name = "acme"
issuer = "https://idp.example"
subject = "acme-subject"
aliases = ["writer"]
intents = ["mcp-task:run"]

[[host.mcp.client]]
name = "other"
issuer = "https://idp.example"
subject = "other-subject"
aliases = ["reader"]
intents = ["mcp-task:run"]

[host.mcp.limits]
rate_per_sec = 1000
rate_burst = 1000
caller_queued = 1
"#
        );
        let path = dir.path().join("host.toml");
        std::fs::write(&path, toml).unwrap();
        let host = HostConfig::load(&path).expect("a valid Host file");
        let config = Arc::new(host.mcp().expect("the mcp table").clone());
        Self {
            dir,
            port,
            cert_der: made.cert.der().to_vec(),
            config,
            ruptures: Arc::new(Ruptures::default()),
        }
    }

    /// One life of the Host: the registry over the same store directory, and the face.
    async fn boot(&self) -> (Arc<DirectedTasks>, McpListener) {
        // The earlier life releases the store when its pumps have let go.
        let until = Instant::now() + Duration::from_secs(10);
        let state = loop {
            match std::panic::catch_unwind(|| task_store_kit::task_store_state(self.dir.path())) {
                Ok(state) => break state,
                Err(_) if Instant::now() < until => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Err(panic) => std::panic::resume_unwind(panic),
            }
        };
        let tasks = DirectedTasks::new(
            Arc::new(Rows::default()),
            state,
            self.config.limits.task_limits(TaskLimits {
                orphan_grace: Duration::ZERO,
                ..TaskLimits::default()
            }),
        );
        tasks.recover(&Default::default(), false).expect("recover");
        tasks.register("writer-spirit", Arc::new(Answers));
        tasks.register("reader-spirit", Arc::new(Answers));
        tasks.boot_complete(false);
        let listener = start(ListenerDeps {
            config: Arc::clone(&self.config),
            tasks: Arc::clone(&tasks),
            authenticator: Arc::new(Fake),
            rupture: Arc::clone(&self.ruptures) as _,
            log: Arc::new(
                maos_iac::TransparencyLogAdapter::open(&self.dir.path().join("audit.db"), 0x39_07)
                    .unwrap(),
            ),
            retention_ms: 2_592_000_000,
        })
        .await
        .expect("the face binds");
        (tasks, listener)
    }

    /// One request over its own TLS connection: status, headers text, body.
    async fn exchange(&self, headers: &[(&str, &str)], body: &Value) -> (u16, String, Value) {
        let mut roots = rustls::RootCertStore::empty();
        roots
            .add(CertificateDer::from(self.cert_der.clone()))
            .unwrap();
        let config = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
        let address = SocketAddr::from(([127, 0, 0, 1], self.port));
        let stream = tokio::net::TcpStream::connect(address).await.unwrap();
        let mut tls = tokio_rustls::TlsConnector::from(Arc::new(config))
            .connect(ServerName::try_from("localhost").unwrap(), stream)
            .await
            .unwrap();
        let body = serde_json::to_vec(body).unwrap();
        let mut request = format!(
            "POST /mcp HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: {}\r\n",
            body.len()
        );
        for (name, value) in headers {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
        request.push_str("\r\n");
        tls.write_all(request.as_bytes()).await.unwrap();
        tls.write_all(&body).await.unwrap();
        let mut answer = Vec::new();
        let _ = tls.read_to_end(&mut answer).await;
        let text = String::from_utf8_lossy(&answer).into_owned();
        let (head, body) = text.split_once("\r\n\r\n").expect("a response");
        let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
        (
            status,
            head.to_ascii_lowercase(),
            serde_json::from_str(body).unwrap_or(Value::Null),
        )
    }

    async fn call(&self, token: &str, method: &str, params: Value) -> (u16, Value) {
        let mut params = params;
        let meta = params["_meta"].as_object().cloned().unwrap_or_default();
        let mut meta = Value::Object(meta);
        meta["io.modelcontextprotocol/protocolVersion"] = json!("2026-07-28");
        if meta
            .get("io.modelcontextprotocol/clientCapabilities")
            .is_none()
        {
            meta["io.modelcontextprotocol/clientCapabilities"] =
                json!({ "extensions": { "io.modelcontextprotocol/tasks": {} } });
        }
        params["_meta"] = meta;
        let name = params["name"].as_str().map(str::to_owned);
        let authorization = format!("Bearer {token}");
        let mut headers = vec![
            ("Content-Type", "application/json"),
            ("Accept", "application/json, text/event-stream"),
            ("Authorization", authorization.as_str()),
            ("MCP-Protocol-Version", "2026-07-28"),
            ("Mcp-Method", method),
        ];
        if let Some(name) = name.as_deref() {
            headers.push(("Mcp-Name", name));
        }
        let (status, head, body) = self
            .exchange(
                &headers,
                &json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params }),
            )
            .await;
        assert!(!head.contains("text/event-stream"), "no stream: {head}");
        (status, body)
    }

    async fn run_task(&self, token: &str, agent: &str, text: &str, key: &str) -> Value {
        let (status, body) = self
            .call(
                token,
                "tools/call",
                json!({
                    "name": "maos.run_task",
                    "arguments": { "agent": agent, "text": text },
                    "_meta": { "maos.reach/idempotency-key": key },
                }),
            )
            .await;
        assert_eq!(status, 200, "{body}");
        body
    }
}

fn store_holds(dir: &Path, task_id: &str) -> bool {
    let db = dir.join("tasks").join("task-store.sqlite3");
    let conn = rusqlite::Connection::open(db).unwrap();
    conn.query_row(
        "SELECT COUNT(*) FROM task WHERE task_id = ?1 AND origin = 'mcp' AND actor = 'acme'",
        [task_id],
        |row| row.get::<_, i64>(0),
    )
    .unwrap()
        == 1
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_granted_call_is_a_committed_task_and_its_key_names_it_after_a_restart() {
    let world = World::new();
    let (tasks, listener) = world.boot().await;

    let (status, discover) = world.call("acme-token", "server/discover", json!({})).await;
    assert_eq!(status, 200);
    assert_eq!(
        discover["result"]["supportedVersions"],
        json!(["2026-07-28"])
    );
    assert!(
        discover["result"]["capabilities"]["extensions"]["io.modelcontextprotocol/tasks"]
            .is_object()
    );

    let key = "test-key-000000001";
    let made = world
        .run_task("acme-token", "writer", "one task", key)
        .await;
    assert_eq!(made["result"]["resultType"], "task", "{made}");
    let task_id = made["result"]["taskId"].as_str().unwrap().to_owned();
    assert!(
        store_holds(world.dir.path(), &task_id),
        "answered before the store committed it"
    );
    // The same key with another text is another request.
    let changed = world
        .run_task("acme-token", "writer", "another task", key)
        .await;
    assert_eq!(changed["error"]["code"], -32602, "{changed}");

    listener.shutdown().await;
    tasks.shutdown();
    drop(tasks);
    let (tasks, listener) = world.boot().await;
    let again = world
        .run_task("acme-token", "writer", "one task", key)
        .await;
    assert_eq!(again["result"]["taskId"], task_id.as_str(), "{again}");
    // The key is scoped to its caller: the same words from another caller are another task.
    let other = world
        .run_task("other-token", "reader", "one task", key)
        .await;
    assert_ne!(other["result"]["taskId"], task_id.as_str(), "{other}");
    listener.shutdown().await;
    tasks.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn refusals_make_no_task() {
    let world = World::new();
    let (tasks, listener) = world.boot().await;
    let key = "test-key-000000002";
    let reason = |body: &Value| {
        body["result"]["structuredContent"]["reason"]
            .as_str()
            .unwrap_or("none")
            .to_owned()
    };

    let short = world.run_task("acme-token", "writer", "t", "short").await;
    assert_eq!(reason(&short), "idempotency_key_required");
    let foreign = world.run_task("acme-token", "reader", "t", key).await;
    assert_eq!(reason(&foreign), "alias_not_granted");
    assert_eq!(
        *world.ruptures.0.lock().unwrap(),
        1,
        "a denial leaves its row"
    );
    let (status, plain) = world
        .call(
            "acme-token",
            "tools/call",
            json!({
                "name": "maos.run_task",
                "arguments": { "agent": "writer", "text": "t" },
                "_meta": {
                    "maos.reach/idempotency-key": key,
                    "io.modelcontextprotocol/clientCapabilities": {},
                },
            }),
        )
        .await;
    assert_eq!((status, &plain["error"]["code"]), (400, &json!(-32021)));
    let (status, _, _) = world
        .exchange(
            &[
                ("Content-Type", "application/json"),
                ("Accept", "application/json, text/event-stream"),
                ("Origin", "https://evil.example"),
                ("Authorization", "Bearer acme-token"),
            ],
            &json!({}),
        )
        .await;
    assert_eq!(status, 403);
    let (status, head, _) = world
        .exchange(&[("Content-Type", "application/json")], &json!({}))
        .await;
    assert_eq!(status, 401);
    assert!(head.contains("www-authenticate: bearer"), "{head}");
    let (status, missing) = world.call("acme-token", "resources/list", json!({})).await;
    assert_eq!((status, &missing["error"]["code"]), (404, &json!(-32601)));

    let count: i64 =
        rusqlite::Connection::open(world.dir.path().join("tasks").join("task-store.sqlite3"))
            .unwrap()
            .query_row("SELECT COUNT(*) FROM task", [], |row| row.get(0))
            .unwrap();
    assert_eq!(count, 0, "a refused call made a task");
    listener.shutdown().await;
    tasks.shutdown();
}

/// `caller_queued = 1`: a second unfinished task is refused, the first one's retry is not, and the door header is
/// counted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_caller_at_its_quota_gets_no_new_task() {
    let world = World::new();
    let (tasks, listener) = world.boot().await;
    let held = Arc::new(Held::default());
    tasks.register("writer-spirit", held.clone());
    let first = world
        .run_task("acme-token", "writer", "first", "test-key-000000003")
        .await;
    let task_id = first["result"]["taskId"].as_str().unwrap().to_owned();
    let second = world
        .run_task("acme-token", "writer", "second", "test-key-000000004")
        .await;
    assert_eq!(
        second["result"]["structuredContent"]["reason"], "task_quota_exceeded",
        "{second}"
    );
    let again = world
        .run_task("acme-token", "writer", "first", "test-key-000000003")
        .await;
    assert_eq!(again["result"]["taskId"], task_id.as_str(), "{again}");

    assert_eq!(listener.door_credential_refusals(), 0);
    world
        .exchange(&[("X-Maos-Operator-Assertion", "x")], &json!({}))
        .await;
    assert_eq!(listener.door_credential_refusals(), 1);

    *held.0.lock().unwrap() = true;
    held.1.notify_all();
    listener.shutdown().await;
    tasks.shutdown();
}
