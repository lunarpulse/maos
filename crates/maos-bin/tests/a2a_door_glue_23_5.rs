#![cfg(all(feature = "online-adapters", unix))]
#![forbid(unsafe_code)]

//! Story 23-5 (D-23-5-25 A, AC3) — the door verb joined end to end: the REAL operator door
//! routes (`POST /v1/a2a/send`, `GET /v1/a2a/send/<peer>/<task_id>`) over a real socket, behind
//! the door bearer read from `control.json`, into the production glue (`a2a_send_command`, the
//! verdict sink `a2a_verdict_sink`), the real `A2aOutbound` over the real policed transport, a
//! thread-served loopback peer, and a REAL `TransparencyLogAdapter` whose rows are read back.
//!
//! The route is tested with a scripted port in `maos-control`, and the client in isolation in
//! `a2a_outbound_23_5.rs`; this file proves nothing between them was left unjoined: the
//! `a2a.card.<peer>:<verdict>` rows, the bearer, the refusals, and fail-closed journaling.

#[path = "support/shell_world_16_2.rs"]
#[allow(dead_code)]
mod shell_world;

use maos_a2a_http::CardSigner;
use maos_bin::a2a_outbound::{outbound_port, A2aOutbound, OutboundPeer};
use maos_bin::operator_door::{A2aCardVerdict, A2aOutboundPort, OperatorDoor};
use maos_control::{
    OperatorCommandPort, OperatorHttpConfig, OperatorHttpServer, SandboxReportSource,
};
use maos_domain::operator_door::{control_file_path, ControlFile};
use maos_domain::sandbox::SandboxInspectReport;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use shell_world::{kernel_world, regression_door, scheduler_with_hello, KernelWorld};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const BOOT: u64 = 0x23_05;
const DOOR_TOKEN: &str = "5a0c22b41f6d9e7380c1d4a2f5b6e7d8091a2b3c4d5e6f708192a3b4c5d6e7f8";
const PEER_BEARER: &str = "peer-bearer-credential-0042";
/// Text only the peer's replies carry: it may reach the operator's HTTP answer to a poll, and
/// must never reach a journal row.
const REPLY_CANARY: &str = "PEER-REPLY-CANARY-7f3a91";

struct NoSandbox;

impl SandboxReportSource for NoSandbox {
    fn sandbox_report(&self, _spirit_id: &str) -> Option<SandboxInspectReport> {
        None
    }
}

// ── the loopback peer ────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
struct Seen {
    line: String,
    method: Option<String>,
    authorization: Option<String>,
}

/// A v1.0 peer on 127.0.0.1: serves one card (signed by `served_by`), answers `SendMessage`
/// with the `SendMessageResponse` wrapper and `GetTask` with the bare task, and records every
/// request it receives.
struct Peer {
    port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Peer {
    fn start(served_by: &CardSigner) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let interface = format!("http://127.0.0.1:{port}/a2a/mira");
        let card = json!({
            "name": "mira",
            "description": "fixture",
            "supportedInterfaces": [{
                "url": interface,
                "protocolBinding": "JSONRPC",
                "protocolVersion": "1.0",
            }],
            "version": "1",
            "capabilities": {},
            "defaultInputModes": ["text/plain"],
            "defaultOutputModes": ["text/plain"],
            "skills": [],
        });
        let card_body = serde_json::to_string(&served_by.sign_card(card).unwrap()).unwrap();
        let working = json!({
            "id": "t-9",
            "contextId": "c-9",
            "status": {
                "state": "TASK_STATE_WORKING",
                "message": { "role": "ROLE_AGENT", "parts": [{ "text": REPLY_CANARY }] },
            },
        });
        let done = json!({
            "id": "t-9",
            "contextId": "c-9",
            "status": { "state": "TASK_STATE_COMPLETED" },
            "artifacts": [{ "artifactId": "a", "parts": [{ "text": REPLY_CANARY }] }],
        });
        let send_body = serde_json::to_string(
            &json!({ "jsonrpc": "2.0", "id": 1, "result": { "task": working } }),
        )
        .unwrap();
        let get_body =
            serde_json::to_string(&json!({ "jsonrpc": "2.0", "id": 1, "result": done })).unwrap();

        let seen = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let join = {
            let seen = Arc::clone(&seen);
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                while !stop.load(Ordering::Acquire) {
                    let Ok((stream, _)) = listener.accept() else {
                        std::thread::sleep(Duration::from_millis(10));
                        continue;
                    };
                    stream.set_nonblocking(false).unwrap();
                    let request = read_request(&stream);
                    let method = request
                        .split_once("\r\n\r\n")
                        .and_then(|(_, body)| serde_json::from_str::<Value>(body).ok())
                        .and_then(|call| call["method"].as_str().map(str::to_owned));
                    let authorization = request.lines().find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("authorization")
                            .then(|| value.trim().to_owned())
                    });
                    let line = request.lines().next().unwrap_or_default().to_owned();
                    let response = if line.starts_with("GET /.well-known/agent-card.json") {
                        http("200 OK", &card_body)
                    } else if method.as_deref() == Some("SendMessage") {
                        http("200 OK", &send_body)
                    } else if method.as_deref() == Some("GetTask") {
                        http("200 OK", &get_body)
                    } else {
                        http("404 Not Found", "{}")
                    };
                    seen.lock().unwrap().push(Seen {
                        line,
                        method,
                        authorization,
                    });
                    let mut stream = stream;
                    let _ = stream.write_all(response.as_bytes());
                }
            })
        };
        Self {
            port,
            seen,
            stop,
            join: Some(join),
        }
    }

    fn card_url(&self) -> String {
        format!("http://127.0.0.1:{}/.well-known/agent-card.json", self.port)
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    fn card_fetches(&self) -> usize {
        self.seen()
            .iter()
            .filter(|s| s.line.starts_with("GET "))
            .count()
    }

    fn rpc_methods(&self) -> Vec<String> {
        self.seen().into_iter().filter_map(|s| s.method).collect()
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn read_request(mut stream: &TcpStream) -> String {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut data = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        let n = stream.read(&mut buf).unwrap_or(0);
        data.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&data).into_owned();
        if let Some(split) = text.find("\r\n\r\n") {
            let length = text[..split]
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse::<usize>().unwrap())
                })
                .unwrap_or(0);
            if data.len() >= split + 4 + length {
                return text;
            }
        }
        if n == 0 {
            return text;
        }
    }
}

fn http(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

fn signer() -> CardSigner {
    CardSigner::from_pkcs8(&CardSigner::generate_pkcs8().unwrap()).unwrap()
}

/// The fixture's origin (`http://127.0.0.1:<port>`) as an `a2a` declaration: plain http to a
/// literal loopback address needs one.
fn declared_origin(card_url: &str) -> maos_domain::outbound_declaration::Declarations {
    let origin: String = card_url
        .splitn(4, '/')
        .take(3)
        .collect::<Vec<_>>()
        .join("/");
    maos_domain::outbound_declaration::Declarations::parse(&format!("a2a={origin}")).unwrap()
}

// ── the real door ────────────────────────────────────────────────────────────────────────────

/// A real scheduler, Transparency Log and `OperatorDoor` behind a real `OperatorHttpServer`;
/// the door's endpoint and bearer are read back from a `control.json` the way a client does.
#[allow(dead_code)]
struct Rig {
    world: KernelWorld,
    door: Arc<OperatorDoor>,
    control: ControlFile,
    db: PathBuf,
    _server: OperatorHttpServer,
    _home: tempfile::TempDir,
    _scheduler: Arc<maos_kernel_core::scheduler::SpiritSchedulerAdapter>,
    _rt: tokio::runtime::Runtime,
}

impl Rig {
    /// `outbound`: the pinned key and card URL to install the production client with, or `None`
    /// to leave the door with no outbound peers.
    fn new(outbound: Option<(&CardSigner, &str)>) -> Self {
        let world = kernel_world(BOOT);
        let scheduler = scheduler_with_hello(&world, BOOT);
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let door = regression_door(&world, &scheduler, &rt, BOOT);
        let db = world.dir.path().join("transparency.sqlite");
        door.set_audit_store_path(db.clone());
        if let Some((pinned, card_url)) = outbound {
            let peer = OutboundPeer::new(
                "partner",
                card_url,
                &pinned.public_jwk(),
                Some(PEER_BEARER.to_owned()),
            )
            .unwrap();
            let client = A2aOutbound::new(
                vec![peer],
                outbound_port(false, &declared_origin(card_url)),
                door.a2a_verdict_sink(),
                world.dir.path().join("card-floor"),
            )
            .unwrap();
            door.set_a2a_outbound(Arc::new(client) as Arc<dyn A2aOutboundPort>);
        }
        let server = OperatorHttpServer::bind_with_commands(
            OperatorHttpConfig::loopback(DOOR_TOKEN.into()),
            Arc::new(NoSandbox),
            None,
            None,
            None,
            Some(Arc::clone(&door) as Arc<dyn OperatorCommandPort>),
        )
        .expect("bind the door");
        let home = tempfile::tempdir().unwrap();
        ControlFile {
            version: maos_domain::operator_door::CONTROL_FILE_VERSION,
            endpoint: format!(
                "{}{}",
                maos_domain::operator_door::ENDPOINT_SCHEME,
                server.local_addr()
            ),
            token: DOOR_TOKEN.to_owned(),
        }
        .write_atomic(&control_file_path(home.path()))
        .expect("write control.json");
        let control = ControlFile::load(&control_file_path(home.path())).expect("load control");
        Self {
            world,
            door,
            control,
            db,
            _server: server,
            _home: home,
            _scheduler: scheduler,
            _rt: rt,
        }
    }

    /// One raw HTTP exchange with the door; `bearer` is sent verbatim when `Some`.
    fn call(&self, method: &str, path: &str, bearer: Option<&str>, body: &str) -> (u16, Value) {
        let address = self
            .control
            .endpoint
            .strip_prefix(maos_domain::operator_door::ENDPOINT_SCHEME)
            .expect("tcp endpoint");
        let mut stream = TcpStream::connect(address).expect("connect to the door");
        let auth = bearer
            .map(|token| format!("Authorization: Bearer {token}\r\n"))
            .unwrap_or_default();
        stream
            .write_all(
                format!(
                    "{method} {path} HTTP/1.1\r\nHost: {address}\r\n{auth}\
                     Content-Type: application/json\r\nContent-Length: {}\r\n\
                     Connection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .expect("write");
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        let mut response = String::new();
        let _ = stream.read_to_string(&mut response);
        let status = response
            .split_whitespace()
            .nth(1)
            .and_then(|code| code.parse().ok())
            .unwrap_or_else(|| panic!("no status line in {response:?}"));
        let body = response.split_once("\r\n\r\n").map_or("", |(_, body)| body);
        (status, serde_json::from_str(body).unwrap_or(Value::Null))
    }

    /// The door verb with the bearer the control file carries.
    fn send(&self, body: &str) -> (u16, Value) {
        self.call(
            "POST",
            "/v1/a2a/send",
            Some(&self.control.token.clone()),
            body,
        )
    }

    fn poll(&self, peer: &str, task_id: &str) -> (u16, Value) {
        self.call(
            "GET",
            &format!("/v1/a2a/send/{peer}/{task_id}"),
            Some(&self.control.token.clone()),
            "",
        )
    }

    /// Every row of the real log as `(intent, payload)`.
    fn rows(&self) -> Vec<(String, String)> {
        let conn = Connection::open_with_flags(
            &self.db,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .unwrap();
        conn.busy_timeout(Duration::from_secs(5)).unwrap();
        let mut statement = conn
            .prepare("SELECT intent, payload_redacted FROM transparency_log ORDER BY rowid")
            .unwrap();
        let rows = statement
            .query_map([], |row| {
                let payload: Option<Vec<u8>> = row.get(1)?;
                Ok((
                    row.get::<_, String>(0)?,
                    String::from_utf8_lossy(&payload.unwrap_or_default()).into_owned(),
                ))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        rows
    }

    fn rows_with(&self, prefix: &str) -> Vec<(String, String)> {
        self.rows()
            .into_iter()
            .filter(|(intent, _)| intent.starts_with(prefix))
            .collect()
    }

    /// Make every `a2a.card.*` journal write fail, as a full or broken log would.
    fn break_card_journal(&self) {
        let conn = Connection::open(&self.db).unwrap();
        conn.busy_timeout(Duration::from_secs(5)).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER a2a_card_journal_down BEFORE INSERT ON transparency_log \
             WHEN NEW.intent LIKE 'a2a.card.%' \
             BEGIN SELECT RAISE(ABORT, 'journal down'); END;",
        )
        .unwrap();
    }
}

fn payload(row: &(String, String)) -> Value {
    serde_json::from_str(&row.1).unwrap_or_else(|e| panic!("row payload not JSON ({e}): {row:?}"))
}

/// No row's intent or payload carries `needle`.
fn assert_never_journaled(rig: &Rig, needle: &str) {
    for (intent, payload) in rig.rows() {
        assert!(
            !intent.contains(needle) && !payload.contains(needle),
            "{needle:?} reached the log: {intent} {payload}"
        );
    }
}

// ── tests ────────────────────────────────────────────────────────────────────────────────────

#[test]
fn send_and_poll_through_the_real_door_journal_a_verified_verdict_per_card_fetch() {
    let pinned = signer();
    let peer = Peer::start(&pinned);
    let rig = Rig::new(Some((&pinned, &peer.card_url())));

    let (status, report) = rig.send(r#"{"peer":"partner","text":"hello there"}"#);
    assert_eq!(status, 200, "{report}");
    assert_eq!(report["task_id"], "t-9");
    assert_eq!(report["state"], "TASK_STATE_WORKING");
    assert_eq!(report["kid"], pinned.kid());
    assert!(!report.to_string().contains(REPLY_CANARY));

    let verdicts = rig.rows_with("a2a.card.");
    assert_eq!(verdicts.len(), 1, "one verdict row per card fetch");
    assert_eq!(verdicts[0].0, "a2a.card.partner:verified");
    let receipt = payload(&verdicts[0]);
    assert_eq!(receipt["peer"], "partner");
    assert_eq!(receipt["kid"], pinned.kid());
    assert_eq!(receipt["verdict"], "verified");

    // The card was fetched and verified before the one SendMessage, with the peer's bearer.
    let seen = peer.seen();
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert!(seen[0].line.starts_with("GET /.well-known/agent-card.json"));
    assert_eq!(seen[1].method.as_deref(), Some("SendMessage"));
    assert_eq!(
        seen[1].authorization.as_deref(),
        Some(&format!("Bearer {PEER_BEARER}")[..])
    );
    assert_eq!(seen[0].authorization, None, "the card fetch is anonymous");

    // The poll fetches and verifies the card AGAIN, then reads the bare task.
    let (status, polled) = rig.poll("partner", "t-9");
    assert_eq!(status, 200, "{polled}");
    assert_eq!(polled["state"], "TASK_STATE_COMPLETED");
    assert_eq!(polled["text"], REPLY_CANARY, "the operator gets the reply");
    let verdicts = rig.rows_with("a2a.card.");
    assert_eq!(verdicts.len(), 2, "the poll journals its own verdict");
    assert!(verdicts
        .iter()
        .all(|row| row.0 == "a2a.card.partner:verified" && payload(row)["kid"] == pinned.kid()));
    assert_eq!(peer.card_fetches(), 2);
    assert_eq!(peer.rpc_methods(), ["SendMessage", "GetTask"]);

    // One completion row for the one mutating command; the poll is a read.
    let completions = rig.rows_with("operator.a2a-send.");
    assert_eq!(completions.len(), 1, "{completions:?}");
    assert!(completions[0].0.ends_with(":completed"), "{completions:?}");
    assert_eq!(payload(&completions[0])["verb"], "a2a-send");

    // No row anywhere carries the peer's reply text, the peer credential or the door bearer.
    assert_never_journaled(&rig, REPLY_CANARY);
    assert_never_journaled(&rig, PEER_BEARER);
    assert_never_journaled(&rig, DOOR_TOKEN);
}

#[test]
fn a_card_signed_by_an_unpinned_key_is_refused_with_a_verdict_row_and_no_send_message() {
    let pinned = signer();
    let imposter = signer();
    let peer = Peer::start(&imposter);
    let rig = Rig::new(Some((&pinned, &peer.card_url())));

    let (status, body) = rig.send(r#"{"peer":"partner","text":"hello"}"#);
    assert_eq!(status, 409, "{body}");
    let code = body["error"].as_str().unwrap_or_default();
    assert!(code.starts_with("a2a_card_"), "{body}");
    assert_eq!(code, "a2a_card_key_unknown");

    let verdicts = rig.rows_with("a2a.card.");
    assert_eq!(verdicts.len(), 1, "{verdicts:?}");
    assert_eq!(verdicts[0].0, "a2a.card.partner:card_key_unknown");
    let receipt = payload(&verdicts[0]);
    assert_eq!(receipt["peer"], "partner");
    assert_eq!(receipt["kid"], Value::Null, "no key verified");
    assert_eq!(
        peer.rpc_methods(),
        Vec::<String>::new(),
        "nothing may be sent to a peer whose card did not verify"
    );
    assert_eq!(peer.card_fetches(), 1);

    // The completion row says the send was refused, by its typed code.
    let completions = rig.rows_with("operator.a2a-send.");
    assert_eq!(completions.len(), 1, "{completions:?}");
    assert!(
        completions[0].0.ends_with(":a2a_card_key_unknown"),
        "{completions:?}"
    );

    // A poll names a task THIS operator's send created. The refused send created none, so the
    // poll is the same typed not-found as an absent task: no card fetch, no verdict, no RPC.
    let (status, body) = rig.poll("partner", "t-9");
    assert_eq!(status, 404, "{body}");
    assert_eq!(body["error"], "not_found");
    assert_eq!(rig.rows_with("a2a.card.").len(), 1);
    assert_eq!(peer.card_fetches(), 1);
    assert!(peer.rpc_methods().is_empty());
    assert_never_journaled(&rig, PEER_BEARER);
}

#[test]
fn the_door_bearer_gates_the_verb_and_a_refused_request_never_reaches_the_peer() {
    let pinned = signer();
    let peer = Peer::start(&pinned);
    let rig = Rig::new(Some((&pinned, &peer.card_url())));
    let body = r#"{"peer":"partner","text":"hello"}"#;

    assert_eq!(rig.call("POST", "/v1/a2a/send", None, body).0, 401);
    assert_eq!(
        rig.call("POST", "/v1/a2a/send", Some("not-the-token"), body)
            .0,
        401
    );
    assert_eq!(rig.call("GET", "/v1/a2a/send/partner/t-9", None, "").0, 401);
    assert_eq!(
        rig.call("GET", "/v1/a2a/send/partner/t-9", Some("wrong"), "")
            .0,
        401
    );
    assert!(peer.seen().is_empty(), "no card fetch without the bearer");
    assert!(rig.rows_with("a2a.card.").is_empty());
    assert!(rig.rows_with("operator.a2a-send.").is_empty());

    // Authenticated but malformed: refused before the port, so nothing is fetched or journaled.
    for bad in [
        r#"{"peer":"partner","text":"x","url":"http://127.0.0.1:1/"}"#,
        r#"{"peer":"partner","text":"x","jku":"http://127.0.0.1:1/"}"#,
        r#"{"peer":"partner","text":"x","bearer":"leak"}"#,
        r#"{"peer":"partner"}"#,
        r#"{"peer":"partner","text":7}"#,
        r#"{"peer":"http://127.0.0.1:1/","text":"x"}"#,
    ] {
        let (status, answer) = rig.send(bad);
        assert_eq!(status, 400, "{bad}: {answer}");
    }
    assert!(peer.seen().is_empty(), "a refused body never fetches");
    assert!(rig.rows_with("a2a.card.").is_empty());
    assert!(rig.rows_with("operator.a2a-send.").is_empty());
}

#[test]
fn an_unconfigured_peer_and_an_invalid_text_are_typed_and_send_nothing() {
    let pinned = signer();
    let peer = Peer::start(&pinned);
    let rig = Rig::new(Some((&pinned, &peer.card_url())));

    let (status, body) = rig.send(r#"{"peer":"stranger","text":"hello"}"#);
    assert_eq!(status, 404, "{body}");
    assert_eq!(body["error"], "a2a_peer_not_configured");

    let (status, body) = rig.send(r#"{"peer":"partner","text":"   "}"#);
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"], "a2a_text_invalid");

    // The poll route refuses a peer/task this operator never sent before any card fetch.
    let (status, body) = rig.poll("stranger", "t-9");
    assert_eq!(status, 404, "{body}");
    assert_eq!(body["error"], "not_found");

    assert!(peer.seen().is_empty());
    assert!(
        rig.rows_with("a2a.card.").is_empty(),
        "no fetch, no verdict"
    );
}

#[test]
fn a_door_without_outbound_peers_answers_typed_not_found() {
    let rig = Rig::new(None);
    let (status, body) = rig.send(r#"{"peer":"partner","text":"hello"}"#);
    assert_eq!(status, 404, "{body}");
    assert_eq!(body["error"], "a2a_outbound_unconfigured");
    assert_eq!(rig.poll("partner", "t-9").0, 404);
    assert!(rig.rows_with("a2a.card.").is_empty());
}

/// Fail-closed: when the verdict row cannot be written, the card is NOT trusted for the send,
/// and nothing is posted to the peer.
#[test]
fn a_failing_journal_refuses_the_send_and_posts_nothing() {
    let pinned = signer();
    let peer = Peer::start(&pinned);
    let rig = Rig::new(Some((&pinned, &peer.card_url())));
    rig.break_card_journal();

    let (status, body) = rig.send(r#"{"peer":"partner","text":"hello"}"#);
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["error"], "a2a_card_verdict_not_recorded");
    assert_eq!(
        peer.rpc_methods(),
        Vec::<String>::new(),
        "no SendMessage without a journaled verdict"
    );
    assert!(rig.rows_with("a2a.card.").is_empty());

    // The door still says what happened: the completion row carries the refusal code.
    let completions = rig.rows_with("operator.a2a-send.");
    assert_eq!(completions.len(), 1, "{completions:?}");
    assert!(
        completions[0].0.ends_with(":a2a_card_verdict_not_recorded"),
        "{completions:?}"
    );

    // The poll path fails closed the same way for a task this operator really sent: a second
    // rig sends while the journal works, then the journal breaks.
    let peer = Peer::start(&pinned);
    let rig = Rig::new(Some((&pinned, &peer.card_url())));
    let (status, body) = rig.send(r#"{"peer":"partner","text":"hello"}"#);
    assert_eq!(status, 200, "{body}");
    let task_id = body["task_id"].as_str().expect("task_id").to_owned();
    rig.break_card_journal();
    let (status, body) = rig.poll("partner", &task_id);
    assert_eq!(status, 409, "{body}");
    assert_eq!(body["error"], "a2a_card_verdict_not_recorded");
    assert_eq!(peer.rpc_methods(), ["SendMessage"], "no GetTask either");
}

/// The production sink itself: `true` only when the row is durable.
#[test]
fn the_verdict_sink_reports_false_when_the_journal_write_fails() {
    let rig = Rig::new(None);
    let sink = rig.door.a2a_verdict_sink();
    let verdict = A2aCardVerdict {
        changed_card_sha256: None,
        peer: "partner".into(),
        kid: Some("kid-1".into()),
        verdict: "verified",
    };
    assert!(sink(&verdict), "a healthy log records the verdict");
    let rows = rig.rows_with("a2a.card.");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "a2a.card.partner:verified");
    assert_eq!(payload(&rows[0])["kid"], "kid-1");

    rig.break_card_journal();
    assert!(!sink(&verdict), "a failed write must report false");
    assert!(!sink(&A2aCardVerdict {
        changed_card_sha256: None,
        peer: "partner".into(),
        kid: None,
        verdict: "card_signature_invalid",
    }));
    assert_eq!(
        rig.rows_with("a2a.card.").len(),
        1,
        "nothing new was written"
    );
}

/// Story 39.3 — a changed card writes `a2a.card_change` before its verdict row; if it cannot be written there is no
/// verdict, so nothing is sent.
#[test]
fn a_changed_card_is_journaled_before_its_verdict() {
    let rig = Rig::new(None);
    let sink = rig.door.a2a_verdict_sink();
    let changed = A2aCardVerdict {
        peer: "partner".into(),
        kid: Some("kid-1".into()),
        verdict: "verified",
        changed_card_sha256: Some("n4bQgYhMfWWaL-qgxVrQFaO_TxsrC4Is0V1sFbDwCgg".into()),
    };
    assert!(sink(&changed));
    let rows = rig.rows_with("a2a.card");
    assert_eq!(
        rows.iter().map(|row| row.0.as_str()).collect::<Vec<_>>(),
        ["a2a.card_change", "a2a.card.partner:verified"]
    );
    assert_eq!(
        payload(&rows[0])["card_sha256"],
        "n4bQgYhMfWWaL-qgxVrQFaO_TxsrC4Is0V1sFbDwCgg",
        "the digest survives the log's redaction"
    );
    assert_eq!(payload(&rows[0])["peer"], "partner");

    let conn = Connection::open(&rig.db).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER a2a_card_change_down BEFORE INSERT ON transparency_log \
         WHEN NEW.intent = 'a2a.card_change' \
         BEGIN SELECT RAISE(ABORT, 'journal down'); END;",
    )
    .unwrap();
    assert!(!sink(&changed));
    assert_eq!(rig.rows_with("a2a.card").len(), 2, "no verdict either");
}
