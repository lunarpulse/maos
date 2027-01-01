#![forbid(unsafe_code)]
#![cfg(target_os = "linux")]

//! Epic 39 on a real Host: `maos serve` with native Mira and both outside faces, A2A (stories 39.2 to 39.4) and MCP
//! (39.5 to 39.7), called over TLS. What a scripted Spirit in one process cannot show is shown here: a killed
//! process, the operator's real door, and the two faces over one log. Inference is replayed; nothing leaves
//! 127.0.0.1.

#[path = "support/a2a_fixture.rs"]
mod a2a;
#[path = "support/binaries.rs"]
mod binaries;

use a2a::*;
use maos_journey_test::host::{workspace_root, Binaries, Host};
use maos_journey_test::wait_until;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::PathBuf;

const IDP: &str = "https://idp.fixture.example";
const ALIAS: &str = "front";
/// A metric Mira knows: she answers without inference.
const SIGNAL: &str =
    r#"{"subject":"orders-api","metric":"error_rate","observed":0.42,"baseline":0.02}"#;
const YEAR_2100: u64 = 4_102_444_800;
const TASKS: &str = "io.modelcontextprotocol/tasks";

/// Two ports the Host binds a moment later, below the kernel's ephemeral range. Another process can still take one
/// first: [`World::start`] then picks two others.
fn two_ports() -> (u16, u16) {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let nth = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let seed = (std::process::id() as usize)
        .wrapping_mul(677)
        .wrapping_add(nth.wrapping_mul(7_919));
    let mut free = (0..4_096).filter_map(|step| {
        let port = (20_480 + ((seed + step) % 12_288)) as u16;
        std::net::TcpListener::bind(("127.0.0.1", port))
            .ok()
            .map(|_| port)
    });
    (free.next().unwrap(), free.next().unwrap())
}

struct World {
    host: Host,
    server: Identity,
    acme: Identity,
    watcher: Identity,
    idp: Issuer,
    a2a: SocketAddr,
    mcp: SocketAddr,
    boots: usize,
}

impl World {
    fn start() -> Self {
        for _ in 0..3 {
            let mut world = Self::configured();
            if world.up() {
                return world;
            }
            let stderr = world.host.stderr();
            assert!(
                stderr.contains("Address already in use"),
                "the faces never came up:\n{stderr}"
            );
        }
        panic!("three pairs of ports were taken before the Host bound them");
    }

    fn configured() -> Self {
        let (a2a, mcp) = two_ports();
        let server = Identity::new(&["localhost", "127.0.0.1"]);
        let (acme, watcher) = (Identity::new(&["acme"]), Identity::new(&["watcher"]));
        let idp = Issuer::new("idp-key-1");
        let cassette =
            workspace_root().join("crates/maos-journey-test/cassettes/j5/always-on.json");
        let binaries = Binaries {
            maos: PathBuf::from(binaries::resolve("maos", option_env!("CARGO_BIN_EXE_maos"))),
            maosctl: PathBuf::from(binaries::resolve("maosctl", None)),
        };
        let mut host = Host::new(binaries, cassette, "");
        std::fs::write(host.dir.join("server.pem"), &server.cert_pem).unwrap();
        std::fs::write(host.dir.join("server.key"), &server.key_pem).unwrap();
        std::fs::write(host.dir.join("idp.jwks.json"), idp.jwks()).unwrap();
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(
                host.dir.join("server.key"),
                std::fs::Permissions::from_mode(0o600),
            )
            .unwrap();
        }
        let peer = |name: &str, identity: &Identity, intents: &str| {
            format!(
                "[[host.a2a.peer]]\nname = '{name}'\ncert_fingerprint = '{}'\n\
                 intents = {{ {ALIAS} = [{intents}] }}\n\n",
                identity.fingerprint()
            )
        };
        let client = |name: &str, intents: &str| {
            format!(
                "[[host.mcp.client]]\nname = '{name}'\nissuer = '{IDP}'\nsubject = '{name}'\n\
                 aliases = ['{ALIAS}']\nintents = [{intents}]\n\n"
            )
        };
        host.write_config(&format!(
            "[host.a2a]\nbind = '127.0.0.1:{a2a}'\npublic_url = 'https://localhost:{a2a}'\n\
             tls_cert = 'server.pem'\ntls_key = 'server.key'\n\n\
             [[host.a2a.expose]]\nspirit = 'mira'\nalias = '{ALIAS}'\n\n{}{}\
             [host.mcp]\nbind = '127.0.0.1:{mcp}'\npublic_url = 'https://localhost:{mcp}'\n\
             tls_cert = 'server.pem'\ntls_key = 'server.key'\n\n\
             [[host.mcp.expose]]\nspirit = 'mira'\nalias = '{ALIAS}'\n\n{}{}\
             [host.mcp.jwks]\n'{IDP}' = 'idp.jwks.json'\n",
            peer("acme", &acme, "'a2a-task:send', 'a2a-task:read'"),
            peer("watcher", &watcher, "'a2a-task:read'"),
            client("desk", "'mcp-task:run', 'mcp-task:read'"),
            client("viewer", "'mcp-task:read'"),
        ));
        Self {
            host,
            server,
            acme,
            watcher,
            idp,
            a2a: ([127, 0, 0, 1], a2a).into(),
            mcp: ([127, 0, 0, 1], mcp).into(),
            boots: 0,
        }
    }

    /// Boot, and whether both faces serve; `false` once the Host has exited.
    fn up(&mut self) -> bool {
        self.host.boot();
        self.boots += 1;
        let (host, boots) = (&mut self.host, self.boots);
        let mut serving = false;
        wait_until(90, "both faces", || {
            let stderr = host.stderr();
            serving = ["A2A v1.0 listener serving on", "MCP face serving on"]
                .iter()
                .all(|line| stderr.matches(line).count() >= boots);
            serving || host.exited().is_some()
        });
        serving
    }

    fn a2a(&self, peer: &Identity, method: &str, params: Value) -> Value {
        let body = rpc_body(json!(1), method, params);
        let response = Conn::open(self.a2a, &self.server, Some(peer))
            .exchange(&rpc_post(ALIAS, Some("1.0"), None, &body))
            .expect("an HTTP response");
        assert_eq!(response.status, 200, "{method}: {}", response.text());
        response.json()
    }

    fn token(&self, subject: &str) -> String {
        self.idp.token(
            &self.idp.kid,
            &json!({
                "iss": IDP, "sub": subject, "aud": format!("https://localhost:{}/mcp", self.mcp.port()),
                "exp": YEAR_2100, "iat": 1_700_000_000u64, "scope": "maos.task.run maos.task.read",
            }),
        )
    }

    fn mcp_raw(&self, bearer: &str, method: &str, mut params: Value) -> Response {
        params["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!("2026-07-28");
        params["_meta"]["io.modelcontextprotocol/clientCapabilities"] =
            json!({ "extensions": { TASKS: {} } });
        let authorization = format!("Bearer {bearer}");
        let mut headers = vec![
            ("Content-Type", "application/json"),
            ("Accept", "application/json, text/event-stream"),
            ("Authorization", authorization.as_str()),
            ("MCP-Protocol-Version", "2026-07-28"),
            ("Mcp-Method", method),
        ];
        let named = params["name"].as_str().or(params["taskId"].as_str());
        let named = named.map(str::to_owned);
        if let Some(named) = &named {
            headers.push(("Mcp-Name", named));
        }
        let body = rpc_body(json!(1), method, params);
        Conn::open(self.mcp, &self.server, None)
            .exchange(&http_request("POST", "/mcp", &headers, &body))
            .expect("an HTTP response")
    }

    fn mcp(&self, subject: &str, method: &str, params: Value) -> Value {
        let response = self.mcp_raw(&self.token(subject), method, params);
        assert_eq!(response.status, 200, "{method}: {}", response.text());
        response.json()["result"].clone()
    }

    fn run_task(&self, subject: &str, text: &str, key: &str) -> Value {
        self.mcp(
            subject,
            "tools/call",
            json!({
                "name": "maos.run_task",
                "arguments": { "agent": ALIAS, "text": text },
                "_meta": { "maos.reach/idempotency-key": key },
            }),
        )
    }

    fn a2a_reads(&self, id: &str, wanted: &str) -> Value {
        let mut task = Value::Null;
        assert!(
            wait_until(60, "the A2A word", || {
                task = self.a2a(&self.acme, "GetTask", json!({ "id": id }))["result"].clone();
                task["status"]["state"] == wanted
            }),
            "never {wanted}: {task}"
        );
        task
    }

    fn mcp_reads(&self, id: &str, wanted: &str) -> Value {
        let mut task = Value::Null;
        assert!(
            wait_until(60, "the MCP status", || {
                task = self.mcp("desk", "tasks/get", json!({ "taskId": id }));
                task["status"] == wanted
            }),
            "never {wanted}: {task}"
        );
        task
    }

    fn log(&self) -> Connection {
        let conn = Connection::open_with_flags(
            self.host.journal_path(),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .unwrap();
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        conn
    }

    /// How many rows the log holds of `intent`.
    fn rows(&self, intent: &str) -> i64 {
        self.log()
            .query_row(
                "SELECT COUNT(*) FROM transparency_log WHERE intent = ?1",
                [intent],
                |row| row.get(0),
            )
            .unwrap()
    }

    /// The attempts at task `id` that may have reached its Spirit. One begun and cut before that is not among them: the
    /// Host marks an attempt before it hands the text over.
    fn dispatches(&self, id: &str) -> Vec<(i64, String, Option<String>)> {
        let store = self.host.home.join("tasks/task-store.sqlite3");
        let store = Connection::open_with_flags(
            store,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .unwrap();
        store
            .busy_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        let found = store
            .prepare(
                "SELECT n, class_id, ended FROM attempt \
                 WHERE task_id = ?1 AND dispatch_possible = 1 ORDER BY n",
            )
            .unwrap()
            .query_map([id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        found
    }
}

/// A killed process keeps every task it acknowledged: the same key names the same task, with the word it ended in,
/// and runs nothing twice. One task of each face has ended before the kill, one is killed right after its answer.
#[test]
fn a_retry_after_a_kill_names_the_one_task_on_both_faces() {
    let mut world = World::start();
    let send = |world: &World, id: &str| {
        world.a2a(&world.acme, "SendMessage", send_params(id, &[SIGNAL], true))["result"]["task"]
            .clone()
    };
    let ended_a2a = send(&world, "m-ended")["id"].as_str().unwrap().to_owned();
    let ended_mcp = world.run_task("desk", SIGNAL, "ended-key-00000001")["taskId"]
        .as_str()
        .unwrap()
        .to_owned();
    let a2a_answer = world.a2a_reads(&ended_a2a, "TASK_STATE_COMPLETED")["artifacts"].clone();
    let mcp_answer = world.mcp_reads(&ended_mcp, "completed")["result"].clone();
    assert!(!a2a_answer.is_null() && !mcp_answer.is_null());

    let cut_a2a = send(&world, "m-cut")["id"].as_str().unwrap().to_owned();
    let cut_mcp = world.run_task("desk", SIGNAL, "cut-key-0000000001")["taskId"]
        .as_str()
        .unwrap()
        .to_owned();
    world.host.kill();
    assert!(
        world.up(),
        "the faces never came back:\n{}",
        world.host.stderr()
    );

    // The first answer to each retry already holds the word.
    let again = send(&world, "m-ended");
    assert_eq!(again["id"], ended_a2a.as_str());
    assert_eq!(again["status"]["state"], "TASK_STATE_COMPLETED", "{again}");
    let again = world.run_task("desk", SIGNAL, "ended-key-00000001");
    assert_eq!(again["taskId"], ended_mcp.as_str());
    assert_eq!(again["status"], "completed", "{again}");
    assert_eq!(
        world.a2a_reads(&ended_a2a, "TASK_STATE_COMPLETED")["artifacts"],
        a2a_answer
    );
    assert_eq!(
        world.mcp_reads(&ended_mcp, "completed")["result"],
        mcp_answer
    );
    assert_eq!(send(&world, "m-cut")["id"], cut_a2a.as_str());
    assert_eq!(
        world.run_task("desk", SIGNAL, "cut-key-0000000001")["taskId"],
        cut_mcp.as_str()
    );

    // One accept row per task, whatever was retried, and no second run: the kill may have come before a cut task ran.
    for (id, ended) in [
        (&ended_a2a, true),
        (&ended_mcp, true),
        (&cut_a2a, false),
        (&cut_mcp, false),
    ] {
        assert_eq!(world.rows(&format!("task.{id}:accepted")), 1, "{id}");
        let dispatches = world.dispatches(id);
        assert!(
            dispatches.len() == 1 || (dispatches.is_empty() && !ended),
            "{id}: {dispatches:?}"
        );
    }
}

/// The bearer that opens the operator's door gets the bytes that noise gets, and neither leaves a row: this face never
/// confirms a door credential.
#[test]
fn the_door_bearer_is_noise_to_the_mcp_face() {
    let world = World::start();
    let control = maos_domain::operator_door::ControlFile::load(
        &maos_domain::operator_door::control_file_path(&world.host.home),
    )
    .expect("control.json");
    // What the Host writes by itself while the test runs is of kinds it wrote at its start.
    let kinds = || -> std::collections::BTreeSet<(i64, String)> {
        world
            .log()
            .prepare("SELECT DISTINCT kind, intent FROM transparency_log")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let before = kinds();
    let answer = |bearer: &str| {
        let response = world.mcp_raw(bearer, "tools/list", json!({}));
        assert_eq!(response.status, 401);
        let mut headers = response.headers;
        headers.retain(|(name, _)| !name.eq_ignore_ascii_case("date"));
        (headers, response.body)
    };
    let noise: String = control.token.chars().rev().collect();
    assert_ne!(noise, control.token);
    assert_eq!(answer(&control.token), answer(&noise));
    assert_eq!(answer(&control.token), answer("x"));
    assert_eq!(kinds(), before, "a refused credential leaves no row");
}

/// A caller that may read and not run is refused on both faces by the one consent entry, and the two denials leave
/// rows of one shape: each names its caller, the public alias and the intent.
#[test]
fn a_denial_leaves_the_same_row_on_both_faces() {
    let world = World::start();
    let denied = world.a2a(
        &world.watcher,
        "SendMessage",
        send_params("m-1", &[SIGNAL], true),
    );
    assert!(denied["error"].is_object(), "{denied}");
    let refused = world.run_task("viewer", SIGNAL, "denied-key-0000001");
    assert_eq!(
        refused["structuredContent"]["reason"], "alias_not_granted",
        "{refused}"
    );
    let conn = world.log();
    let denials: Vec<[String; 4]> = conn
        .prepare(
            "SELECT from_spirit_id, to_spirit_id, intent, \
             json_extract(CAST(payload_redacted AS TEXT), '$.ConsentRupture.rejected') \
             FROM transparency_log WHERE CAST(payload_redacted AS TEXT) LIKE '{\"ConsentRupture\"%' \
             ORDER BY rowid",
        )
        .unwrap()
        .query_map([], |row| {
            Ok([row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?])
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let denial = |caller: &str, intent: &str| {
        [
            ALIAS.to_owned(),
            caller.to_owned(),
            intent.to_owned(),
            denials[0][3].clone(),
        ]
    };
    assert_eq!(
        denials,
        [
            denial("watcher", "a2a-task:send"),
            denial("viewer", "mcp-task:run")
        ]
    );
    assert!(
        denials[0][3].contains("intent_allowlist_mismatch"),
        "{denials:?}"
    );
}
