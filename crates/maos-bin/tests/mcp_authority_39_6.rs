//! Story 39.6 — who may use the MCP face: real tokens over real TLS, the real verifiers, consent entry and task
//! registry. The frozen authority cases of `reach-v1` run here (the A2A one is in `a2a_listener_23_5.rs`).
#![cfg(feature = "online-adapters")]
#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use maos_bin::directed_task::{
    DirectedTasks, HistoryUnreadable, PeerTask, RowError, RowWrite, RunFailure, SpiritHold,
    SpiritRunState, TaskHalt, TaskHost, TaskLimits, TaskRecord, TaskRunner,
};
use maos_bin::host_config::{HostConfig, HostConfigKind};
use maos_bin::mcp_listener::{authenticator, start, ListenerDeps, McpListener, METADATA_PATH};
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
use rustls::pki_types::{CertificateDer, ServerName};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

#[path = "support/task_store_kit.rs"]
mod task_store_kit;

const ISSUER: &str = "https://idp.acme.example";
const OTHER_ISSUER: &str = "https://idp.other.example";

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

/// Answers at once, unless the case holds it: a task that ended before its first answer was built would be
/// reported `completed` where a frozen case records `working`.
struct Answers(Arc<AtomicBool>);

impl Answers {
    fn answer(&self) -> Result<String, RunFailure> {
        // Bounded, so a failed assertion cannot leave the pump waiting for ever.
        let by = std::time::Instant::now() + Duration::from_secs(30);
        while self.0.load(Ordering::Acquire) && std::time::Instant::now() < by {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok("done".into())
    }
}

impl TaskRunner for Answers {
    fn run(
        &self,
        _: [u8; 16],
        _: &str,
        _: Option<&maos_control::Assertion>,
    ) -> Result<String, RunFailure> {
        self.answer()
    }

    /// A task from outside is a peer's turn.
    fn run_peer(&self, _: [u8; 16], _: &str, _: &PeerTask<'_>) -> Result<String, RunFailure> {
        self.answer()
    }
}

#[derive(Default)]
struct Ruptures(Mutex<u32>);

impl maos_a2a_core::cohort::ConsentRuptureSink for Ruptures {
    fn append(&self, _: &maos_domain::frame::IacFrame) -> Result<(), String> {
        *self.0.lock().unwrap() += 1;
        Ok(())
    }
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// An ES256 token issuer with one key.
struct Issuer {
    name: &'static str,
    pair: EcdsaKeyPair,
}

impl Issuer {
    fn new(name: &'static str) -> Self {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        Self {
            name,
            pair: EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
                .unwrap(),
        }
    }

    fn jwks(&self) -> String {
        let point = self.pair.public_key().as_ref();
        json!({ "keys": [{
            "kty": "EC", "crv": "P-256", "alg": "ES256", "use": "sig", "kid": "k1",
            "x": b64(&point[1..33]), "y": b64(&point[33..65]),
        }]})
        .to_string()
    }

    /// A token for `subject` at `audience`; `extra` members are added or replace a default.
    fn token(&self, subject: &str, audience: &str, extra: &Value) -> String {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let mut claims = json!({
            "iss": self.name, "sub": subject, "aud": audience, "iat": now, "exp": now + 600,
        });
        for (name, value) in extra.as_object().into_iter().flatten() {
            claims[name] = value.clone();
        }
        let header = json!({ "alg": "ES256", "typ": "JWT", "kid": "k1" });
        let input = format!(
            "{}.{}",
            b64(header.to_string().as_bytes()),
            b64(claims.to_string().as_bytes())
        );
        let signature = self
            .pair
            .sign(&SystemRandom::new(), input.as_bytes())
            .unwrap();
        format!("{input}.{}", b64(signature.as_ref()))
    }
}

struct World {
    dir: tempfile::TempDir,
    port: u16,
    cert_der: Vec<u8>,
    issuer: Issuer,
    other: Issuer,
    ruptures: Arc<Ruptures>,
    /// Set: every runner waits.
    held: Arc<AtomicBool>,
}

struct Running {
    tasks: Arc<DirectedTasks>,
    listener: McpListener,
    audience: String,
}

impl Running {
    async fn stop(self) {
        self.listener.shutdown().await;
        self.tasks.shutdown();
    }
}

/// `acme` may use `writer`; `pinned` too, only as client `cli-1`; `reader` is granted to nobody.
fn host_file(port: u16) -> String {
    format!(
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
issuer = "{ISSUER}"
subject = "acme-subject"
aliases = ["writer"]
intents = ["mcp-task:run", "mcp-task:read"]

[[host.mcp.client]]
name = "pinned"
issuer = "{ISSUER}"
subject = "pinned-subject"
client_id = "cli-1"
aliases = ["writer"]
intents = ["mcp-task:run"]

[[host.mcp.client]]
name = "elsewhere"
issuer = "{OTHER_ISSUER}"
subject = "elsewhere-subject"
aliases = ["writer"]
intents = ["mcp-task:run"]

[host.mcp.jwks]
"{ISSUER}" = "acme.jwks.json"
"{OTHER_ISSUER}" = "other.jwks.json"

[host.mcp.limits]
rate_per_sec = 1000
rate_burst = 1000
"#
    )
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
        let issuer = Issuer::new(ISSUER);
        let other = Issuer::new(OTHER_ISSUER);
        std::fs::write(dir.path().join("acme.jwks.json"), issuer.jwks()).unwrap();
        std::fs::write(dir.path().join("other.jwks.json"), other.jwks()).unwrap();
        std::fs::write(dir.path().join("host.toml"), host_file(port)).unwrap();
        Self {
            dir,
            port,
            cert_der: made.cert.der().to_vec(),
            issuer,
            other,
            ruptures: Arc::new(Ruptures::default()),
            held: Arc::default(),
        }
    }

    async fn boot(&self) -> Running {
        let host = HostConfig::load(&self.dir.path().join("host.toml")).expect("a valid Host file");
        let config = Arc::new(host.mcp().expect("the mcp table").clone());
        let tasks = DirectedTasks::new(
            Arc::new(Rows::default()),
            task_store_kit::task_store_state(self.dir.path()),
            config.limits.task_limits(TaskLimits {
                orphan_grace: Duration::ZERO,
                ..TaskLimits::default()
            }),
        );
        tasks.recover(&Default::default(), false).expect("recover");
        tasks.register("writer-spirit", Arc::new(Answers(Arc::clone(&self.held))));
        tasks.register("reader-spirit", Arc::new(Answers(Arc::clone(&self.held))));
        tasks.boot_complete(false);
        let listener = start(ListenerDeps {
            authenticator: authenticator(&config, None, &Default::default()).expect("verifiers"),
            config: Arc::clone(&config),
            tasks: Arc::clone(&tasks),
            rupture: Arc::clone(&self.ruptures) as _,
            log: Arc::new(
                maos_iac::TransparencyLogAdapter::open(&self.dir.path().join("audit.db"), 0x39_07)
                    .unwrap(),
            ),
            retention_ms: 2_592_000_000,
        })
        .await
        .expect("the face binds");
        Running {
            tasks,
            listener,
            audience: config.audience.clone(),
        }
    }

    /// Status, header block in lower case, body.
    async fn exchange(
        &self,
        method: &str,
        path: &str,
        headers: &[(String, String)],
        body: &[u8],
    ) -> (u16, String, Value) {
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
        let mut request = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: {}\r\n",
            body.len()
        );
        for (name, value) in headers {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
        request.push_str("\r\n");
        tls.write_all(request.as_bytes()).await.unwrap();
        tls.write_all(body).await.unwrap();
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

    /// A `tools/call` of `maos.run_task` for `agent`, with `token` if any.
    async fn run_task(&self, token: Option<&str>, agent: &str) -> (u16, String, Value) {
        let body = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {
                "name": "maos.run_task",
                "arguments": { "agent": agent, "text": "one task" },
                "_meta": {
                    "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                    "io.modelcontextprotocol/clientCapabilities": {
                        "extensions": { "io.modelcontextprotocol/tasks": {} }
                    },
                    "maos.reach/idempotency-key": "test-key-000000001",
                },
            },
        });
        let mut headers = vec![
            ("Content-Type".to_owned(), "application/json".to_owned()),
            (
                "Accept".to_owned(),
                "application/json, text/event-stream".to_owned(),
            ),
            ("MCP-Protocol-Version".to_owned(), "2026-07-28".to_owned()),
            ("Mcp-Method".to_owned(), "tools/call".to_owned()),
            ("Mcp-Name".to_owned(), "maos.run_task".to_owned()),
        ];
        if let Some(token) = token {
            headers.push(("Authorization".to_owned(), format!("Bearer {token}")));
        }
        self.exchange(
            "POST",
            "/mcp",
            &headers,
            &serde_json::to_vec(&body).unwrap(),
        )
        .await
    }

    fn tasks_stored(&self) -> i64 {
        rusqlite::Connection::open(self.dir.path().join("tasks").join("task-store.sqlite3"))
            .unwrap()
            .query_row("SELECT COUNT(*) FROM task", [], |row| row.get(0))
            .unwrap()
    }
}

fn scopes() -> Value {
    json!({ "scope": "maos.task.run maos.task.read" })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_an_enrolled_token_for_this_server_is_admitted() {
    let world = World::new();
    let running = world.boot().await;
    let audience = running.audience.clone();

    // The metadata needs no token, and the challenge names it.
    let (status, _, metadata) = world.exchange("GET", METADATA_PATH, &[], b"").await;
    assert_eq!(status, 200);
    assert_eq!(metadata["resource"], audience.as_str());
    assert_eq!(
        metadata["authorization_servers"],
        json!([ISSUER, OTHER_ISSUER])
    );

    let (status, head, _) = world.run_task(None, "writer").await;
    assert_eq!(status, 401);
    assert!(
        head.contains(&format!(
            "www-authenticate: bearer resource_metadata=\"https://localhost:{}{METADATA_PATH}\"",
            world.port
        )),
        "{head}"
    );
    let stranger = Issuer::new(ISSUER);
    for (what, token) in [
        // The door's audience, and a token the door would take: refused like noise.
        (
            "door audience",
            world
                .issuer
                .token("acme-subject", "https://door.example/sso", &scopes()),
        ),
        (
            "no audience of ours",
            world
                .issuer
                .token("acme-subject", "https://localhost/mcp", &scopes()),
        ),
        (
            "not enrolled",
            world.issuer.token("somebody", &audience, &scopes()),
        ),
        (
            "another key",
            stranger.token("acme-subject", &audience, &scopes()),
        ),
        // Signed by one enrolled issuer and claiming the other: the claim picks the verifier, which refuses it.
        (
            "borrowed issuer",
            world.other.token(
                "acme-subject",
                &audience,
                &json!({
                    "iss": ISSUER, "scope": "maos.task.run",
                }),
            ),
        ),
        (
            "unpinned client",
            world.issuer.token("pinned-subject", &audience, &scopes()),
        ),
        (
            "wrong client",
            world.issuer.token(
                "pinned-subject",
                &audience,
                &json!({
                    "scope": "maos.task.run", "azp": "cli-2",
                }),
            ),
        ),
        ("garbage", "not.a.token".to_owned()),
    ] {
        let (status, head, body) = world.run_task(Some(&token), "writer").await;
        assert_eq!(status, 401, "{what}: {body}");
        assert!(head.contains("www-authenticate: bearer"), "{what}");
        assert_eq!(body, Value::Null, "{what}: a refusal says nothing");
    }
    assert_eq!(world.tasks_stored(), 0);

    let pinned = world.issuer.token(
        "pinned-subject",
        &audience,
        &json!({ "scope": "maos.task.run", "client_id": "cli-1" }),
    );
    let (status, _, body) = world.run_task(Some(&pinned), "writer").await;
    assert_eq!(status, 200);
    assert_eq!(body["result"]["resultType"], "task", "{body}");
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_right_needs_the_scope_and_the_grant() {
    let world = World::new();
    let running = world.boot().await;
    let audience = running.audience.clone();

    // The grant without the scope.
    let read_only = world.issuer.token(
        "acme-subject",
        &audience,
        &json!({ "scope": "maos.task.read" }),
    );
    let (status, head, _) = world.run_task(Some(&read_only), "writer").await;
    assert_eq!(status, 403);
    assert!(
        head.contains("error=\"insufficient_scope\", scope=\"maos.task.run\""),
        "{head}"
    );
    // The scope without the grant, on an alias another could have and on one nobody exposes.
    let full = world.issuer.token("acme-subject", &audience, &scopes());
    for alias in ["reader", "nobody"] {
        let (status, _, body) = world.run_task(Some(&full), alias).await;
        assert_eq!(status, 200);
        assert_eq!(
            body["result"]["structuredContent"]["reason"], "alias_not_granted",
            "{alias}: {body}"
        );
    }
    assert_eq!(
        *world.ruptures.0.lock().unwrap(),
        2,
        "each denial leaves its row"
    );
    assert_eq!(world.tasks_stored(), 0);
    // An array `scp` that is not all scope words grants nothing.
    let mixed = world.issuer.token(
        "acme-subject",
        &audience,
        &json!({ "scp": ["maos.task.run", 1] }),
    );
    assert_eq!(world.run_task(Some(&mixed), "writer").await.0, 403);
    running.stop().await;
}

/// The frozen MCP authority cases: each caller's token is minted from the case's claims.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_frozen_mcp_authority_case_answers_as_recorded() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../maos-eval/fixtures/reach-v1");
    let read =
        |path: PathBuf| -> Value { serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap() };
    let mut ran = 0;
    for entry in std::fs::read_dir(fixtures.join("authority")).unwrap() {
        let name = entry.unwrap().file_name();
        let case = read(fixtures.join("authority").join(&name));
        let expected = read(fixtures.join("expected/authority").join(&name));
        if case["face"] != "mcp" {
            continue;
        }
        ran += 1;
        let id = case["case"].as_str().unwrap();
        let world = World::new();
        if let Some(config) = case.get("config").filter(|config| !config.is_null()) {
            // A boot case: the same name enrolled on both faces.
            assert_eq!(expected["boot"], "refused", "{id}");
            let name = config["a2a"]["callers"][0]["name"].as_str().unwrap();
            assert_eq!(config["mcp"]["callers"][0]["name"], name, "{id}");
            let port = world.port;
            let both = format!(
                "{}\n[host.a2a]\nbind = \"127.0.0.1:{}\"\npublic_url = \"https://localhost:{port}\"\n\
                 tls_cert = \"server.pem\"\ntls_key = \"server.key\"\n[[host.a2a.expose]]\nalias = \"writer\"\n\
                 spirit = \"writer-spirit\"\n[[host.a2a.peer]]\nname = \"{name}\"\n\
                 cert_fingerprint = \"sha256:{}\"\nintents = {{ writer = [\"a2a-task:send\"] }}\n",
                host_file(port),
                port - 1,
                "ab".repeat(32),
            );
            std::fs::write(world.dir.path().join("host.toml"), both).unwrap();
            let refused = HostConfig::load(&world.dir.path().join("host.toml"))
                .expect_err("a shared name boots");
            assert_eq!(refused.kind, HostConfigKind::Mcp, "{id}: {refused}");
            assert_eq!(refused.kind.as_str(), expected["code"].as_str().unwrap());
            assert!(refused.detail.contains(name), "{id}: {refused}");
            continue;
        }
        world.held.store(true, Ordering::Release);
        let running = world.boot().await;
        let wire = &case["request"];
        let mut headers: Vec<(String, String)> = wire["headers"]
            .as_object()
            .unwrap()
            .iter()
            .filter(|(name, _)| name.as_str() != "Authorization")
            .map(|(name, value)| (name.clone(), value.as_str().unwrap().to_owned()))
            .collect();
        if let Some(caller) = case["caller"].as_object() {
            let claims = caller.get("token_claims").cloned().unwrap_or_else(|| {
                let scopes: Vec<&str> = caller["scopes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|scope| scope.as_str().unwrap())
                    .collect();
                json!({ "scope": scopes.join(" ") })
            });
            let subject = format!("{}-subject", caller["name"].as_str().unwrap());
            let token = world.issuer.token(&subject, &running.audience, &claims);
            headers.push(("Authorization".to_owned(), format!("Bearer {token}")));
        }
        let body = if wire["body"].is_null() {
            Vec::new()
        } else {
            serde_json::to_vec(&wire["body"]).unwrap()
        };
        let (status, head, body) = world
            .exchange(
                wire["method"].as_str().unwrap(),
                wire["path"].as_str().unwrap(),
                &headers,
                &body,
            )
            .await;
        assert_eq!(
            u64::from(status),
            expected["status"].as_u64().unwrap(),
            "{id}: {body}"
        );
        for (header, wanted) in expected["headers"].as_object().unwrap() {
            let line = format!(
                "{}: {}",
                header.to_ascii_lowercase(),
                wanted.as_str().unwrap().to_ascii_lowercase()
            );
            assert!(head.contains(&line), "{id}: {head}");
        }
        if !expected["body_subset"].is_null() {
            assert!(subset(&expected["body_subset"], &body), "{id}: {body}");
        }
        for absent in expected["body_absent"].as_array().unwrap() {
            let path = absent.as_str().unwrap();
            let found = path.split('.').try_fold(&body, |at, name| at.get(name));
            assert!(found.is_none(), "{id}: {path} in {body}");
        }
        assert_eq!(
            world.tasks_stored(),
            expected["tasks_created"].as_i64().unwrap(),
            "{id}"
        );
        world.held.store(false, Ordering::Release);
        running.stop().await;
    }
    assert!(ran >= 5, "the frozen set shrank: {ran}");
}

/// Every member of `wanted` is in `got` with its value.
fn subset(wanted: &Value, got: &Value) -> bool {
    match (wanted, got) {
        (Value::Object(wanted), Value::Object(got)) => wanted
            .iter()
            .all(|(name, value)| got.get(name).is_some_and(|g| subset(value, g))),
        _ => wanted == got,
    }
}
