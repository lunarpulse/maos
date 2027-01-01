//! Story 39.7 — `tasks/get`, `tasks/update` and `tasks/cancel` over real TLS, the real registry and store. The
//! Spirit's turn and its halt are scripted; a held task is released by the operator's decision alone.
#![cfg(feature = "online-adapters")]
#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use maos_bin::directed_task::{
    DirectedTasks, HistoryUnreadable, PeerTask, RowError, RowWrite, RunFailure, SpiritRunState,
    TaskHalt, TaskHost, TaskLimits, TaskRecord, TaskRunner,
};
use maos_bin::host_config::HostConfig;
use maos_bin::mcp_listener::{authenticator, start, ListenerDeps, McpListener};
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
use rustls::pki_types::{CertificateDer, ServerName};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

#[path = "support/task_store_kit.rs"]
mod task_store_kit;

const ISSUER: &str = "https://idp.acme.example";

/// The kernel's side, scripted: the halt a turn ended at, whether it still waits, and the operator's decision.
#[derive(Default)]
struct Scripted {
    halted: Mutex<Option<String>>,
    pending: Mutex<bool>,
    decision: Mutex<Option<&'static str>>,
    gate: (Mutex<bool>, Condvar),
}

struct Rows(Arc<Scripted>, Mutex<HashMap<String, TaskRecord>>);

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
        self.1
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
        self.0
            .halted
            .lock()
            .unwrap()
            .take()
            .map(|halt_id| TaskHalt {
                halt_id,
                state: "PendingResolution".to_owned(),
            })
    }
    fn halt_history(&self, _: &str) -> Result<Option<&'static str>, HistoryUnreadable> {
        Ok(*self.0.decision.lock().unwrap())
    }
    fn halt_pending_since(&self, _: &str) -> Option<u64> {
        self.0.pending.lock().unwrap().then_some(3_000_000_000)
    }
    /// The halt of any task is pending on the one Spirit, as in the kernel's registry.
    fn pending_halt(&self, _: &str) -> Option<u64> {
        self.0.pending.lock().unwrap().then_some(3_000_000_000)
    }
}

/// The turn does what the text says.
struct Turns(Arc<Scripted>);

impl Turns {
    fn turn(&self, text: &str) -> Result<String, RunFailure> {
        let failure = |reason: &'static str| {
            Err(RunFailure {
                reason,
                detail: "scripted".into(),
            })
        };
        match text {
            "abnormal" => failure("no_answer"),
            "refuse" => failure("peer_origin_unsupported"),
            "halt" => {
                *self.0.halted.lock().unwrap() = Some("halt-under-test".to_owned());
                *self.0.pending.lock().unwrap() = true;
                Ok("an answer the halt overtook".into())
            }
            "hold" => {
                let mut open = self.0.gate.0.lock().unwrap();
                while !*open {
                    open = self.0.gate.1.wait(open).unwrap();
                }
                Ok("done".into())
            }
            _ => Ok("the answer".into()),
        }
    }
}

impl TaskRunner for Turns {
    fn run(
        &self,
        _: [u8; 16],
        text: &str,
        _: Option<&maos_control::Assertion>,
    ) -> Result<String, RunFailure> {
        self.turn(text)
    }

    fn run_peer(&self, _: [u8; 16], text: &str, _: &PeerTask<'_>) -> Result<String, RunFailure> {
        self.turn(text)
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
    script: Arc<Scripted>,
    ruptures: Arc<Ruptures>,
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

/// `acme` and `globex` may run and read on `writer`; `blind` may run but not read, `watcher` read but not run.
fn host_file(port: u16) -> String {
    let client = |name: &str, intents: &str| {
        format!(
            "[[host.mcp.client]]\nname = \"{name}\"\nissuer = \"{ISSUER}\"\nsubject = \"{name}-subject\"\n\
             aliases = [\"writer\"]\nintents = [{intents}]\n\n"
        )
    };
    format!(
        "[host.mcp]\nbind = \"127.0.0.1:{port}\"\npublic_url = \"https://localhost:{port}\"\n\
         tls_cert = \"server.pem\"\ntls_key = \"server.key\"\n\n\
         [[host.mcp.expose]]\nalias = \"writer\"\nspirit = \"writer-spirit\"\n\n{}{}{}{}\
         [host.mcp.jwks]\n\"{ISSUER}\" = \"acme.jwks.json\"\n\n\
         [host.mcp.limits]\nrate_per_sec = 1000\nrate_burst = 1000\ncaller_queued = 16\n",
        client("acme", "\"mcp-task:run\", \"mcp-task:read\""),
        client("globex", "\"mcp-task:run\", \"mcp-task:read\""),
        client("blind", "\"mcp-task:run\""),
        client("watcher", "\"mcp-task:read\""),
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
        std::fs::write(dir.path().join("acme.jwks.json"), issuer.jwks()).unwrap();
        std::fs::write(dir.path().join("host.toml"), host_file(port)).unwrap();
        Self {
            dir,
            port,
            cert_der: made.cert.der().to_vec(),
            issuer,
            script: Arc::default(),
            ruptures: Arc::default(),
        }
    }

    async fn boot(&self) -> Running {
        let host = HostConfig::load(&self.dir.path().join("host.toml")).expect("a valid Host file");
        let config = Arc::new(host.mcp().expect("the mcp table").clone());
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
            Arc::new(Rows(Arc::clone(&self.script), Mutex::default())),
            state,
            config.limits.task_limits(TaskLimits {
                orphan_grace: Duration::ZERO,
                ..TaskLimits::default()
            }),
        );
        tasks.recover(&Default::default(), false).expect("recover");
        tasks.register("writer-spirit", Arc::new(Turns(Arc::clone(&self.script))));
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

    /// One request of `caller`, with its token and the protocol headers.
    async fn call(
        &self,
        running: &Running,
        caller: &str,
        method: &str,
        mut params: Value,
        capabilities: Value,
    ) -> (u16, Value) {
        let meta = params["_meta"].as_object().cloned().unwrap_or_default();
        params["_meta"] = Value::Object(meta);
        params["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!("2026-07-28");
        params["_meta"]["io.modelcontextprotocol/clientCapabilities"] = capabilities;
        let token = self.issuer.token(
            &format!("{caller}-subject"),
            &running.audience,
            &json!({ "scope": "maos.task.run maos.task.read" }),
        );
        let mut headers = vec![
            ("Content-Type".to_owned(), "application/json".to_owned()),
            (
                "Accept".to_owned(),
                "application/json, text/event-stream".to_owned(),
            ),
            ("Authorization".to_owned(), format!("Bearer {token}")),
            ("MCP-Protocol-Version".to_owned(), "2026-07-28".to_owned()),
            ("Mcp-Method".to_owned(), method.to_owned()),
        ];
        if let Some(name) = params["name"]
            .as_str()
            .or_else(|| params["taskId"].as_str())
        {
            headers.push(("Mcp-Name".to_owned(), name.to_owned()));
        }
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let (status, _, body) = self
            .exchange(
                "POST",
                "/mcp",
                &headers,
                &serde_json::to_vec(&body).unwrap(),
            )
            .await;
        (status, body)
    }

    /// The result of `maos.run_task`.
    async fn called(&self, running: &Running, caller: &str, text: &str, key: &str) -> Value {
        let (_, body) = self
            .call(
                running,
                caller,
                "tools/call",
                json!({
                    "name": "maos.run_task",
                    "arguments": { "agent": "writer", "text": text },
                    "_meta": { "maos.reach/idempotency-key": key },
                }),
                tasks_capability(),
            )
            .await;
        body["result"].clone()
    }

    async fn run(&self, running: &Running, caller: &str, text: &str, key: &str) -> String {
        let result = self.called(running, caller, text, key).await;
        result["taskId"]
            .as_str()
            .unwrap_or_else(|| panic!("no task: {result}"))
            .to_owned()
    }

    /// The same call until it answers `wanted`, for a caller that may not read.
    async fn reads_status(
        &self,
        running: &Running,
        caller: &str,
        text: &str,
        key: &str,
        wanted: &str,
    ) {
        let until = Instant::now() + Duration::from_secs(10);
        while self.called(running, caller, text, key).await["status"] != wanted {
            assert!(Instant::now() < until, "never {wanted}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    async fn get(
        &self,
        running: &Running,
        caller: &str,
        task_id: &str,
        capabilities: Value,
    ) -> Value {
        self.call(
            running,
            caller,
            "tasks/get",
            json!({ "taskId": task_id }),
            capabilities,
        )
        .await
        .1
    }

    /// `tasks/get` until the status is `wanted`.
    async fn reads(&self, running: &Running, task_id: &str, wanted: &str) -> Value {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let body = self.get(running, "acme", task_id, tasks_capability()).await;
            if body["result"]["status"] == wanted {
                return body["result"].clone();
            }
            assert!(Instant::now() < until, "never {wanted}: {body}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// How many rows of this intent the log holds.
    fn rows(&self, intent: &str) -> i64 {
        rusqlite::Connection::open(self.dir.path().join("audit.db"))
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM transparency_log WHERE intent = ?1",
                [intent],
                |row| row.get(0),
            )
            .unwrap()
    }
}

fn tasks_capability() -> Value {
    json!({ "extensions": { "io.modelcontextprotocol/tasks": {} } })
}

fn elicits() -> Value {
    json!({ "elicitation": { "form": {} }, "extensions": { "io.modelcontextprotocol/tasks": {} } })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_task_is_released_by_the_operator_alone() {
    let world = World::new();
    let running = world.boot().await;
    let id = world
        .run(&running, "acme", "halt", "test-key-000000001")
        .await;
    let held = world.reads(&running, &id, "input_required").await;
    assert_eq!(
        held["inputRequests"],
        json!({}),
        "nothing is elicited unasked"
    );
    assert_eq!(held["ttlMs"], 2_592_000_000_u64);
    assert_eq!(
        held["_meta"]["maos.reach/needs-operator"]["resolver"],
        "operator"
    );
    let asked = world.get(&running, "acme", &id, elicits()).await;
    let requests = asked["result"]["inputRequests"].as_object().unwrap();
    assert_eq!(requests.len(), 1, "{asked}");
    let request = requests.values().next().unwrap();
    assert_eq!(request["method"], "elicitation/create");
    assert_eq!(
        request["params"]["requestedSchema"],
        json!({ "type": "object", "properties": {} })
    );
    // A reply and a cancel are acknowledged, change nothing and leave one row each.
    for method in [
        "tasks/update",
        "tasks/update",
        "tasks/cancel",
        "tasks/cancel",
    ] {
        let params = json!({
            "taskId": id,
            "inputResponses": { "halt-1": { "action": "accept", "content": {} } },
        });
        let (status, body) = world
            .call(&running, "acme", method, params, elicits())
            .await;
        assert_eq!(status, 200);
        assert_eq!(
            body["result"],
            json!({ "resultType": "complete" }),
            "{method}"
        );
        assert_eq!(
            world.reads(&running, &id, "input_required").await["taskId"],
            id.as_str()
        );
    }
    assert_eq!(
        *world.script.decision.lock().unwrap(),
        None,
        "a reply resolved the halt"
    );
    assert!(*world.script.pending.lock().unwrap());
    assert_eq!(world.rows(&format!("task.{id}:caller_input_ignored")), 1);
    assert_eq!(world.rows(&format!("task.{id}:cancel_ignored")), 1);
    // The halt of `acme`'s task holds nobody else: another caller's task runs meanwhile, and is told so.
    let other = world
        .run(&running, "globex", "hold", "test-key-000000002")
        .await;
    for _ in 0..10 {
        let told = world
            .get(&running, "globex", &other, tasks_capability())
            .await;
        assert_eq!(told["result"]["status"], "working", "{told}");
        assert!(
            told["result"]["_meta"]["maos.reach/needs-operator"].is_null(),
            "{told}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    *world.script.gate.0.lock().unwrap() = true;
    world.script.gate.1.notify_all();
    let until = Instant::now() + Duration::from_secs(10);
    while world
        .get(&running, "globex", &other, tasks_capability())
        .await["result"]["status"]
        != "completed"
    {
        assert!(Instant::now() < until, "never completed");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // The operator's decision is the only thing that moves it.
    *world.script.decision.lock().unwrap() = Some("terminated");
    *world.script.pending.lock().unwrap() = false;
    let ended = world.reads(&running, &id, "completed").await;
    assert_eq!(ended["result"]["isError"], true);
    assert_eq!(
        ended["result"]["structuredContent"]["reason"],
        "halt_accepted"
    );
    // The word is settled: a later history that says otherwise is not read.
    *world.script.decision.lock().unwrap() = None;
    *world.script.pending.lock().unwrap() = true;
    assert_eq!(
        world.reads(&running, &id, "completed").await["result"],
        ended["result"]
    );
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_end_reads_as_its_status_and_a_retry_names_the_same_task() {
    let world = World::new();
    let running = world.boot().await;
    let done = world
        .run(&running, "acme", "answer", "test-key-000000002")
        .await;
    let completed = world.reads(&running, &done, "completed").await;
    assert_eq!(completed["result"]["isError"], false);
    assert_eq!(
        completed["result"]["content"],
        json!([{ "type": "text", "text": "the answer" }])
    );
    assert!(
        completed["_meta"]["maos.reach/replay-until"].is_string(),
        "{completed}"
    );

    let abnormal = world
        .run(&running, "acme", "abnormal", "test-key-000000003")
        .await;
    let abnormal = world.reads(&running, &abnormal, "completed").await;
    assert_eq!(abnormal["result"]["isError"], true);
    assert_eq!(
        abnormal["result"]["structuredContent"]["reason"],
        "no_answer"
    );
    assert!(abnormal.get("error").is_none());

    let refused = world
        .run(&running, "acme", "refuse", "test-key-000000004")
        .await;
    let refused = world.reads(&running, &refused, "failed").await;
    assert_eq!(refused["error"]["code"], -32603);
    assert_eq!(
        refused["error"]["data"]["reason"],
        "peer_origin_unsupported"
    );
    assert!(refused.get("result").is_none());

    // After a restart the same key names the same task, with the same word.
    running.stop().await;
    let running = world.boot().await;
    let again = world
        .run(&running, "acme", "answer", "test-key-000000002")
        .await;
    assert_eq!(again, done);
    let after = world.reads(&running, &done, "completed").await;
    assert_eq!(after["result"], completed["result"]);
    let (status, listed) = world
        .call(
            &running,
            "acme",
            "tasks/list",
            json!({}),
            tasks_capability(),
        )
        .await;
    assert_eq!((status, &listed["error"]["code"]), (404, &json!(-32601)));
    let (status, plain) = world
        .call(
            &running,
            "acme",
            "tasks/get",
            json!({ "taskId": done }),
            json!({}),
        )
        .await;
    assert_eq!((status, &plain["error"]["code"]), (400, &json!(-32021)));
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_the_owner_with_a_read_grant_reads_a_task() {
    let world = World::new();
    let running = world.boot().await;
    let id = world
        .run(&running, "acme", "answer", "test-key-000000005")
        .await;
    world.reads(&running, &id, "completed").await;
    let absent = world
        .get(
            &running,
            "globex",
            "01ARZ3NDEKTSV4RRFFQ69G5FAV",
            tasks_capability(),
        )
        .await;
    assert_eq!(absent["error"]["code"], -32602);
    // Another caller's id, and a task of the A2A face under the same name, answer as an absent id does.
    assert_eq!(
        world.get(&running, "globex", &id, tasks_capability()).await,
        absent
    );
    let peer = running
        .tasks
        .accept_peer("acme", "writer-spirit", "answer", Some("m-1"))
        .unwrap();
    assert_eq!(
        world
            .get(&running, "acme", &peer.task_id, tasks_capability())
            .await,
        absent
    );
    // A result that does not open is the owner's trouble alone: to anyone else the task still is not there.
    let sealed = rusqlite::Connection::open(
        world
            .dir
            .path()
            .join("tasks")
            .join(maos_task_store::DB_FILE),
    )
    .unwrap();
    let broken = world
        .run(&running, "acme", "answer", "test-key-broken-0001")
        .await;
    world.reads(&running, &broken, "completed").await;
    let spoiled = sealed
        .execute(
            "UPDATE task SET sealed_result = X'00' WHERE task_id = ?1",
            [&broken],
        )
        .unwrap();
    assert_eq!(spoiled, 1);
    assert_eq!(
        world
            .get(&running, "globex", &broken, tasks_capability())
            .await,
        absent
    );
    assert_ne!(
        world
            .get(&running, "acme", &broken, tasks_capability())
            .await,
        absent
    );
    for method in ["tasks/update", "tasks/cancel"] {
        let (_, body) = world
            .call(
                &running,
                "globex",
                method,
                json!({ "taskId": id }),
                tasks_capability(),
            )
            .await;
        assert_eq!(body, absent, "{method}");
    }
    assert_eq!(world.rows(&format!("task.{id}:cancel_ignored")), 0);
    // A caller granted to run and not to read is answered the same way, and the denial leaves its row.
    let own = world
        .run(&running, "blind", "answer", "test-key-000000006")
        .await;
    assert_eq!(*world.ruptures.0.lock().unwrap(), 0);
    assert_eq!(
        world.get(&running, "blind", &own, tasks_capability()).await,
        absent
    );
    assert_eq!(*world.ruptures.0.lock().unwrap(), 1);
    // The tool is offered only to a caller that may use it.
    for (caller, offered) in [("blind", 1), ("watcher", 0)] {
        let (_, body) = world
            .call(
                &running,
                caller,
                "tools/list",
                json!({}),
                tasks_capability(),
            )
            .await;
        let tools = body["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), offered, "{caller}: {body}");
    }
    assert_eq!(
        *world.ruptures.0.lock().unwrap(),
        1,
        "asking for the list denies nothing"
    );
    // A retry of the call answers where the task stands, and nothing about what holds it.
    let held = world
        .run(&running, "blind", "halt", "test-key-000000007")
        .await;
    world
        .reads_status(
            &running,
            "blind",
            "halt",
            "test-key-000000007",
            "input_required",
        )
        .await;
    let again = world
        .called(&running, "blind", "halt", "test-key-000000007")
        .await;
    assert_eq!(again["taskId"], held.as_str());
    assert!(
        again["_meta"].get("maos.reach/needs-operator").is_none(),
        "{again}"
    );
    assert_eq!(again["statusMessage"], "held", "no word on what holds it");
    // Nor how the operator decided, nor why a task ended or was refused.
    *world.script.decision.lock().unwrap() = Some("terminated");
    *world.script.pending.lock().unwrap() = false;
    for (text, key, status, message) in [
        ("halt", "test-key-000000007", "completed", "ended"),
        ("abnormal", "test-key-000000008", "completed", "ended"),
        ("refuse", "test-key-000000009", "failed", "not performed"),
    ] {
        world.run(&running, "blind", text, key).await;
        world
            .reads_status(&running, "blind", text, key, status)
            .await;
        let told = world.called(&running, "blind", text, key).await;
        assert_eq!(told["statusMessage"], message, "{told}");
        for member in ["result", "error"] {
            assert!(told.get(member).is_none(), "{told}");
        }
    }
    running.stop().await;
}

/// The frozen `tasks/*` cases: the set-up task is made in the state the case names and takes the case's id.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_frozen_task_case_answers_as_recorded() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../maos-eval/fixtures/reach-v1");
    let read = |path: std::path::PathBuf| -> Value {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    };
    let mut ran = 0;
    for entry in std::fs::read_dir(fixtures.join("wire/mcp")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if !name.starts_with("tasks_") {
            continue;
        }
        ran += 1;
        let case = read(fixtures.join("wire/mcp").join(&name));
        let expected = read(fixtures.join("expected/wire/mcp").join(&name));
        let world = World::new();
        let running = world.boot().await;
        let mut request = serde_json::to_string(&case["request"]["body"]["params"]).unwrap();
        for (index, task) in case["setup"]["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let owner = task["owner"].as_str().unwrap();
            let state = task["state"].as_str().unwrap();
            let text = match state {
                "working" => "hold",
                "input_required" => "halt",
                other => panic!("no set-up for state {other}"),
            };
            let id = world
                .run(&running, owner, text, &format!("fixture-setup-{index:04}"))
                .await;
            if state == "input_required" {
                world.reads(&running, &id, "input_required").await;
            }
            request = request.replace(task["taskId"].as_str().unwrap(), &id);
        }
        let mut params: Value = serde_json::from_str(&request).unwrap();
        let capabilities = params["_meta"]["io.modelcontextprotocol/clientCapabilities"].clone();
        let method = case["request"]["body"]["method"].as_str().unwrap();
        let caller = case["caller"]["name"].as_str().unwrap();
        params["_meta"].as_object_mut().unwrap().clear();
        let (status, body) = world
            .call(&running, caller, method, params, capabilities)
            .await;
        assert_eq!(
            u64::from(status),
            expected["status"].as_u64().unwrap(),
            "{name}: {body}"
        );
        let mut wanted = expected["body_subset"].clone();
        if let Some(id) = wanted["result"]["taskId"].as_str().map(str::to_owned) {
            assert_eq!(id, "task-fixture-0001");
            wanted["result"].as_object_mut().unwrap().remove("taskId");
        }
        assert!(subset(&wanted, &body), "{name}: {body}");
        for absent in expected["body_absent"].as_array().unwrap() {
            let found = absent
                .as_str()
                .unwrap()
                .split('.')
                .try_fold(&body, |at, part| at.get(part));
            assert!(found.is_none(), "{name}: {absent} in {body}");
        }
        *world.script.gate.0.lock().unwrap() = true;
        world.script.gate.1.notify_all();
        running.stop().await;
    }
    assert!(ran >= 6, "the frozen set shrank: {ran}");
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

/// A caller may cancel an ended task it can still read, long after the log dropped the task's claims. The row is written
/// once and without a claim: nothing would retire one, and when the task expired it would refuse the next start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cancel_after_the_claims_retired_leaves_no_claim() {
    let world = World::new();
    let running = world.boot().await;
    let id = world
        .called(&running, "acme", "hello", "test-key-000000009")
        .await["taskId"]
        .as_str()
        .expect("a task")
        .to_owned();
    world.reads(&running, &id, "completed").await;
    let store = rusqlite::Connection::open(
        world
            .dir
            .path()
            .join("tasks")
            .join(maos_task_store::DB_FILE),
    )
    .unwrap();
    let retired = store
        .execute(
            "UPDATE task SET claims_retiring = 1, claims_retired = 1 WHERE task_id = ?1",
            [&id],
        )
        .unwrap();
    assert_eq!(retired, 1);
    for _ in 0..2 {
        let (_, body) = world
            .call(
                &running,
                "acme",
                "tasks/cancel",
                json!({ "taskId": id }),
                elicits(),
            )
            .await;
        assert_eq!(body["result"], json!({ "resultType": "complete" }));
    }
    assert_eq!(world.rows(&format!("task.{id}:cancel_ignored")), 1);
    let claims: i64 = rusqlite::Connection::open(world.dir.path().join("audit.db"))
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM transparency_log_task_events WHERE task_id = ?1",
            [&id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(claims, 0);
    running.stop().await;
}
