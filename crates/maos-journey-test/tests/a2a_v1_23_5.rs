#![forbid(unsafe_code)]
#![cfg(target_os = "linux")]

//! Story 23-5 (T6; AC1–AC4, AC6–AC8) — the journey-level witnesses of the A2A v1.0 listener and
//! the operator's outbound send, against a REAL `maos serve` Host booted by the shared helper
//! (`maos_journey_test::host::Host`, D-23-5-29 A).
//!
//! The fixture peer (`support/a2a_fixture.rs`) is an mTLS or bearer client of the Host's
//! listener, and a plain loopback agent the Host sends to. Every Host runs under `replay`
//! inference with no network beyond 127.0.0.1. Nothing here reads a clock: waits are
//! `wait_until` bounds, and the held states are held sockets and a held card gate.
//!
//! Clauses with no HTTP oracle here, each for its stated reason (a lower level proves them):
//! * AC1 d, the root card's 404 with two exposed Spirits, and AC2 c, "a peer admitted for `b`
//!   only": both need a second exposed Spirit. The Host helper's cast is Mira and Nash and only
//!   Mira is directable (a Host file that exposes Nash refuses to boot, `its Spirit is not
//!   directable`), and no registry fixture exists to add another. The proof of the second kind
//!   stays at authority level; over HTTP the neighbours are proven here: a peer without the
//!   send intent for the alias (one rupture row) and an alias that is not exposed (one rupture
//!   row for a certificate peer; a bearer peer cannot authenticate on it and writes no row).
//! * AC2 e, the `a2a` caps full (per peer 8, Host-wide 128) while the door still accepts, and
//!   AC7 d, the blocking bound: no Spirit turn can be held in this harness. Mira answers a task
//!   as soon as her pump reaches it, the replay cassette has no gate and a halting operator
//!   task still ends `halted` at once, so the queue is never full while a request is in flight.
//! * AC8, the MCP server name and the host id: no configuration surface reaches them under
//!   `serve` (no Spirit of the Host file calls an MCP server; the host id is derived by the
//!   cohort daemon), so they are skipped, not planted. The region, the manifest path, the SSO
//!   assertion and the door and peer bearers ARE planted, in every world (`World::assert_clean`).

#[path = "support/binaries.rs"]
mod binaries;
#[path = "support/a2a_fixture.rs"]
mod fixture;

use fixture::*;
use maos_journey_test::host::{workspace_root, Binaries, Host};
use maos_journey_test::wait_until;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;

const CASSETTE: &str = "crates/maos-journey-test/cassettes/j5/always-on.json";
const ADMIT_INTENT: &str = "diagnosis-handoff:read-only-evidence";
const IDP: &str = "https://idp.fixture.example";
const ALIAS: &str = "front";
/// A known metric: Mira diagnoses it deterministically, no completion needed for the signal.
const SIGNAL: &str =
    r#"{"subject":"orders-api","metric":"error_rate","observed":0.42,"baseline":0.02}"#;
/// A severe anomaly on a metric Mira has no pattern for: she halts.
const SEVERE: &str =
    r#"{"subject":"ledger-sync","metric":"queue_skew","observed":9.0,"baseline":1.0}"#;
/// Far-future and far-past `exp`/`nbf` values: the Host reads the real clock, the tests do not.
const YEAR_2100: u64 = 4_102_444_800;
const YEAR_2020: u64 = 1_600_000_000;
/// The v1.0 error codes this binding serves.
const NOT_FOUND: i64 = -32001;
const NOT_CANCELABLE: i64 = -32002;
const PUSH_UNSUPPORTED: i64 = -32003;
const UNSUPPORTED: i64 = -32004;
const CONTENT_TYPE: i64 = -32005;
const VERSION: i64 = -32009;
const DENIED: i64 = -31001;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const PARSE_ERROR: i64 = -32700;
/// What no response may carry: the cohort wire's vocabulary and the rupture reason.
const INTERNAL_WIRE: [&str; 9] = [
    "iac.deliver",
    "intent_allowlist_mismatch",
    "boot_nonce",
    "cohort",
    "-32008",
    "-32010",
    "-32011",
    "-32012",
    "-32099",
];

fn bins() -> Binaries {
    Binaries {
        maos: PathBuf::from(binaries::resolve("maos", option_env!("CARGO_BIN_EXE_maos"))),
        maosctl: PathBuf::from(binaries::resolve("maosctl", None)),
    }
}

/// A loopback port for a listener the daemon binds a moment later. Chosen below the kernel's
/// ephemeral range, where no outgoing connection of another process can take it meanwhile; a
/// port another listener holds is skipped. Each call starts from its own offset, so the
/// Hosts of parallel witnesses do not race for one port.
fn free_port() -> u16 {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let nth = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let seed = (std::process::id() as usize)
        .wrapping_mul(613)
        .wrapping_add(nth.wrapping_mul(7_919));
    (0..4_096)
        .find_map(|step| {
            let port = 20_480 + ((seed + step) % 12_288);
            std::net::TcpListener::bind(("127.0.0.1", port as u16))
                .ok()
                .map(|_| port as u16)
        })
        .expect("a free loopback port below the ephemeral range")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256_b64(bytes: &[u8]) -> String {
    b64url(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

/// Planted canaries (D-23-5-24, AC8): unique values the Host must never repeat on the wire, on
/// stderr or in the Transparency Log. The region is a `[host]` key, the manifest path is the
/// directory Mira's manifest is read from, the SSO assertion is the content of the file
/// `MAOS_OPERATOR_ASSERTION_FILE` names in the Host's environment (any `MAOS_SSO_*` variable
/// would make the door's SSO configured, and the Host's door is SSO off). The MCP server name and the host id have no configuration surface
/// under `serve` (no Spirit of the Host file reaches an MCP server; the host id is derived by
/// the cohort daemon): they are named in the module doc and not planted.
const REGION: &str = "canary-region-7f3a";
const MANIFEST_DIR: &str = "canary-manifest-5d2e";
const SSO_ASSERTION: &str = "canary-sso-assertion-b81c";

impl World {
    /// No internal wire vocabulary in any response, and no planted canary (region, manifest
    /// path, SSO assertion, the door bearer from `control.json`, every bearer this world
    /// minted) in any response, on any stderr line of the Host, or in any Transparency Log row
    /// written so far. The region is scanned on the wire and stderr only: it stamps every row by
    /// design. Catches a card, error body, log line or row that repeats a value the operator
    /// configured or a credential a peer presented.
    fn assert_clean(&self) {
        no_internal_wire(&self.seen.borrow());
        let mut secrets: Vec<(&str, String)> = vec![
            ("the region", REGION.to_owned()),
            ("the manifest path", MANIFEST_DIR.to_owned()),
            ("the SSO assertion", SSO_ASSERTION.to_owned()),
            ("the door bearer", self.door_token()),
        ];
        secrets.extend(
            self.tokens
                .borrow()
                .iter()
                .map(|token| ("a peer bearer", token.clone())),
        );
        for response in self.seen.borrow().iter() {
            for (label, secret) in &secrets {
                assert!(
                    !response.contains(secret.as_str()),
                    "{label} leaked into a response: {response}"
                );
            }
        }
        let stderr = self.host.stderr();
        for (label, secret) in &secrets {
            assert!(!stderr.contains(secret.as_str()), "{label} on stderr");
        }
        let log = self.log_text();
        for (label, secret) in secrets.iter().filter(|(label, _)| *label != "the region") {
            assert!(
                !log.contains(secret.as_str()),
                "{label} in the Transparency Log"
            );
        }
    }
}

// ------------------------------------------------------------------------- world

/// What a Host of one witness is made of.
#[derive(Default)]
struct Spec {
    /// `[[host.a2a_peers]]` between Mira and Nash (the cohort consent of 22-8): the advisory of
    /// an operator's task is then delivered, which spends one cassette completion per task.
    cohort: bool,
    /// Extra `[host.a2a.limits]` lines.
    limits: &'static str,
    /// Extra `[[host.a2a.outbound]]` tables, verbatim.
    outbound: String,
    /// `MAOS_OUTBOUND_PRIVATE` for the Host (empty: nothing declared). A loopback fixture peer is
    /// reached only when declared (story 35.2, D-35.2-07).
    private: String,
}

struct World {
    host: Host,
    server: Identity,
    acme: Identity,
    reader: Identity,
    stranger: Identity,
    idp: Issuer,
    port: u16,
    addr: SocketAddr,
    /// Every response any call of this world received, for the leak scans.
    seen: RefCell<Vec<String>>,
    /// How many times the Host has booted with its listener (stderr keeps every boot's lines).
    boots: Cell<usize>,
    /// Every bearer this world minted (`World::token`): none may leave on any other channel.
    tokens: RefCell<Vec<String>>,
}

impl World {
    fn start(spec: Spec) -> Self {
        let port = free_port();
        let server = Identity::new(&["localhost", "127.0.0.1"]);
        let acme = Identity::new(&["acme"]);
        let reader = Identity::new(&["reader"]);
        let stranger = Identity::new(&["stranger"]);
        let idp = Issuer::new("idp-key-1");
        let mut host = Host::new(bins(), workspace_root().join(CASSETTE), "");
        std::fs::write(host.dir.join("server.pem"), &server.cert_pem).unwrap();
        std::fs::write(host.dir.join("server.key"), &server.key_pem).unwrap();
        std::fs::write(host.dir.join("idp.jwks.json"), idp.jwks()).unwrap();
        // The canaries the Host could leak: Mira's manifest at a path of its own (a copy, so the
        // card text is the real one) and the SSO assertion in a file the Host's environment names, where the
        // operator's assertion supply would read it. The region is a `[host]` key (below).
        let manifest_dir = host.dir.join(MANIFEST_DIR);
        std::fs::create_dir_all(&manifest_dir).unwrap();
        let manifest = manifest_dir.join("manifest.toml");
        std::fs::copy(
            workspace_root().join("spirits/mira/manifest.toml"),
            &manifest,
        )
        .unwrap();
        let assertion_file = host.dir.join("operator-assertion");
        std::fs::write(&assertion_file, SSO_ASSERTION).unwrap();
        if !spec.private.is_empty() {
            host.set_boot_env("MAOS_OUTBOUND_PRIVATE", &spec.private);
        }
        host.set_boot_env(
            "MAOS_OPERATOR_ASSERTION_FILE",
            &assertion_file.to_string_lossy(),
        );
        let cohort = if spec.cohort {
            format!(
                "[[host.a2a_peers]]\nspirit = 'mira'\nsend_allowlist = ['{ADMIT_INTENT}']\n\n\
                 [[host.a2a_peers]]\nspirit = 'nash'\naccept_allowlist = ['{ADMIT_INTENT}']\n\n"
            )
        } else {
            String::new()
        };
        host.write_config_at(
            &format!("region = '{REGION}'\n"),
            Some(&manifest),
            &format!(
                "{cohort}[host.a2a]\nbind = '127.0.0.1:{port}'\npublic_url = 'https://localhost:{port}'\n\
                 tls_cert = 'server.pem'\ntls_key = 'server.key'\n\n\
                 [[host.a2a.expose]]\nspirit = 'mira'\nalias = '{ALIAS}'\n\n\
                 [[host.a2a.peer]]\nname = 'acme'\ncert_fingerprint = '{acme}'\n\
                 intents = {{ {ALIAS} = ['a2a-task:send', 'a2a-task:read', 'a2a-task:cancel'] }}\n\n\
                 [[host.a2a.peer]]\nname = 'reader'\ncert_fingerprint = '{reader}'\n\
                 intents = {{ {ALIAS} = ['a2a-task:read'] }}\n\n\
                 [[host.a2a.peer]]\nname = 'bearer-agent'\nissuer = '{IDP}'\nsubject = 'agent-7'\n\
                 intents = {{ {ALIAS} = ['a2a-task:send', 'a2a-task:read'] }}\n\n\
                 [host.a2a.jwks]\n'{IDP}' = 'idp.jwks.json'\n\n\
                 [host.a2a.limits]\n{limits}\n\n{outbound}",
                acme = acme.fingerprint(),
                reader = reader.fingerprint(),
                limits = spec.limits,
                outbound = spec.outbound,
            ),
        );
        host.boot();
        let world = Self {
            host,
            server,
            acme,
            reader,
            stranger,
            idp,
            port,
            addr: ([127, 0, 0, 1], port).into(),
            seen: RefCell::new(Vec::new()),
            boots: Cell::new(1),
            tokens: RefCell::new(Vec::new()),
        };
        world.await_listener();
        world
    }

    fn await_listener(&self) {
        let want = self.boots.get();
        let serving = |host: &Host| {
            host.stderr()
                .matches("A2A v1.0 listener serving on")
                .count()
        };
        assert!(
            wait_until(60, "the A2A listener", || serving(&self.host) >= want),
            "the listener never came up:\n{}",
            self.host.stderr()
        );
    }

    /// SIGTERM the Host and boot the same Host file again.
    fn restart(&mut self) {
        self.host.stop();
        self.host.boot();
        self.boots.set(self.boots.get() + 1);
        self.await_listener();
    }

    fn interface(&self) -> String {
        format!("https://localhost:{}/a2a/{ALIAS}", self.port)
    }

    fn conn(&self, client: Option<&Identity>) -> Conn {
        Conn::open(self.addr, &self.server, client)
    }

    fn record(&self, response: &Response) {
        self.seen.borrow_mut().push(response.everything());
    }

    /// One request on a fresh connection.
    fn call(&self, client: Option<&Identity>, raw: &[u8]) -> Response {
        let response = self.conn(client).exchange(raw).expect("an HTTP response");
        self.record(&response);
        response
    }

    /// One JSON-RPC call under `A2A-Version: 1.0`, as `client` (an mTLS peer).
    fn rpc(&self, client: &Identity, method: &str, params: Value) -> Value {
        let body = rpc_body(json!(1), method, params);
        let response = self.call(Some(client), &rpc_post(ALIAS, Some("1.0"), None, &body));
        assert_eq!(response.status, 200, "{method}: {}", response.text());
        response.json()
    }

    fn rpc_bearer(&self, token: &str, method: &str, params: Value) -> Response {
        let body = rpc_body(json!(1), method, params);
        self.call(None, &rpc_post(ALIAS, Some("1.0"), Some(token), &body))
    }

    fn token(&self, edit: impl FnOnce(&mut Value)) -> String {
        let mut claims = json!({
            "iss": IDP, "sub": "agent-7", "aud": self.interface(),
            "exp": YEAR_2100, "iat": 1_700_000_000u64,
        });
        edit(&mut claims);
        let token = self.idp.token(&self.idp.kid, &claims);
        self.tokens.borrow_mut().push(token.clone());
        token
    }

    /// `SendMessage` returning at once; the task's id.
    fn send(&self, client: &Identity, message_id: &str, text: &str) -> String {
        let reply = self.rpc(
            client,
            "SendMessage",
            send_params(message_id, &[text], true),
        );
        reply["result"]["task"]["id"]
            .as_str()
            .unwrap_or_else(|| panic!("a task: {reply}"))
            .to_owned()
    }

    fn task_state(&self, client: &Identity, id: &str) -> String {
        let reply = self.rpc(client, "GetTask", json!({ "id": id }));
        reply["result"]["status"]["state"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    fn await_state(&self, client: &Identity, id: &str, state: &str) {
        assert!(
            wait_until(90, "the task state", || self.task_state(client, id)
                == state),
            "task {id} never reached {state}\n{}",
            self.host.stderr()
        );
    }

    fn journal(&self) -> Connection {
        let conn = Connection::open_with_flags(
            self.host.journal_path(),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .expect("the audit store opens read-only");
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        conn
    }

    fn count(&self, sql: &str) -> i64 {
        self.journal().query_row(sql, [], |row| row.get(0)).unwrap()
    }

    fn rows(&self) -> i64 {
        self.count("SELECT COUNT(*) FROM transparency_log")
    }

    /// Every row of the Transparency Log as text (intent, correlation, both ids, payload).
    fn log_text(&self) -> String {
        let conn = self.journal();
        let mut statement = conn
            .prepare(
                "SELECT intent || ' ' || COALESCE(correlation_id, '') || ' ' || from_spirit_id \
                 || ' ' || to_spirit_id || ' ' || CAST(payload_redacted AS TEXT) \
                 FROM transparency_log ORDER BY rowid",
            )
            .unwrap();
        let lines: Vec<String> = statement
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        lines.join("\n")
    }

    fn accepted_rows(&self) -> i64 {
        self.count("SELECT COUNT(*) FROM transparency_log WHERE intent LIKE 'task.%:accepted'")
    }

    fn ruptures(&self) -> i64 {
        self.count(
            "SELECT COUNT(*) FROM transparency_log WHERE payload_redacted LIKE '%ConsentRupture%'",
        )
    }

    fn door_token(&self) -> String {
        let control = maos_domain::operator_door::ControlFile::load(
            &maos_domain::operator_door::control_file_path(&self.host.home),
        )
        .expect("control.json");
        control.token
    }

    /// Blocks until every Mira row of a settled task is in the log: the turn's tail (Nash's
    /// proposal) when the cohort consent is configured.
    fn quiesce(&self, expect_proposals: i64) {
        assert!(
            wait_until(60, "Nash's proposals", || self.count(
                "SELECT COUNT(*) FROM transparency_log WHERE intent = 'nash.proposal'"
            ) >= expect_proposals),
            "{}",
            self.host.stderr()
        );
    }
}

/// A request to the operator's door: `(status, body JSON)`.
fn door(host: &Host, method: &str, path: &str, body: &str) -> (u16, Value) {
    let control = maos_domain::operator_door::ControlFile::load(
        &maos_domain::operator_door::control_file_path(&host.home),
    )
    .expect("control.json");
    let mut stream = TcpStream::connect(control.endpoint_addr().unwrap()).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(60)))
        .unwrap();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: door\r\nAuthorization: Bearer {}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        control.token,
        body.len()
    )
    .unwrap();
    let mut raw = String::new();
    let _ = stream.read_to_string(&mut raw);
    let status = raw
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("no status in the door's answer ({} bytes)", raw.len()));
    let body = raw.split_once("\r\n\r\n").map_or("", |(_, b)| b);
    (status, serde_json::from_str(body).unwrap_or(Value::Null))
}

fn error_code(reply: &Value) -> i64 {
    reply["error"]["code"]
        .as_i64()
        .unwrap_or_else(|| panic!("a JSON-RPC error: {reply}"))
}

fn manifest_field(spirit: &str, key: &str) -> String {
    let text =
        std::fs::read_to_string(workspace_root().join(format!("spirits/{spirit}/manifest.toml")))
            .unwrap();
    let line = text
        .lines()
        .find(|l| l.starts_with(&format!("{key} = \"")))
        .unwrap_or_else(|| panic!("{key} in the {spirit} manifest"));
    line.split_once(" = \"")
        .unwrap()
        .1
        .trim_end_matches('"')
        .to_owned()
}

/// The TCP ports `pid` listens on, from `/proc` (no tool, no network).
fn listening_ports(pid: u32) -> BTreeSet<u16> {
    let mut inodes = BTreeSet::new();
    for entry in std::fs::read_dir(format!("/proc/{pid}/fd"))
        .unwrap()
        .flatten()
    {
        if let Ok(target) = std::fs::read_link(entry.path()) {
            if let Some(inode) = target
                .to_string_lossy()
                .strip_prefix("socket:[")
                .and_then(|s| s.strip_suffix(']'))
            {
                inodes.insert(inode.to_owned());
            }
        }
    }
    let mut ports = BTreeSet::new();
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        for line in std::fs::read_to_string(table)
            .unwrap_or_default()
            .lines()
            .skip(1)
        {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() > 9 && f[3] == "0A" && inodes.contains(f[9]) {
                if let Some(port) = f[1].rsplit(':').next() {
                    ports.insert(u16::from_str_radix(port, 16).unwrap());
                }
            }
        }
    }
    ports
}

fn no_internal_wire(seen: &[String]) {
    for text in seen {
        for needle in INTERNAL_WIRE {
            assert!(
                !text.contains(needle),
                "the cohort wire's {needle:?} appeared in a response: {text}"
            );
        }
    }
}

// ---------------------------------------------------------------------- AC1

#[test]
fn ac1_the_card_is_signed_public_built_from_the_manifest_and_its_key_is_kept() {
    let mut world = World::start(Spec::default());
    let path = format!("/a2a/{ALIAS}/.well-known/agent-card.json");
    // Public: no credential, and a client certificate changes nothing.
    let anonymous = world.call(None, &http_request("GET", &path, &[], b""));
    let with_cert = world.call(Some(&world.acme), &http_request("GET", &path, &[], b""));
    assert_eq!((anonymous.status, with_cert.status), (200, 200));
    assert_eq!(anonymous.body, with_cert.body);
    let card = anonymous.json();

    // (a) the v1.0.1 field set, camelCase, nothing outside it.
    let object = card.as_object().unwrap();
    for required in [
        "name",
        "description",
        "supportedInterfaces",
        "version",
        "capabilities",
        "defaultInputModes",
        "defaultOutputModes",
        "skills",
        "signatures",
    ] {
        assert!(object.contains_key(required), "{required} in {card}");
    }
    let proto = [
        "name",
        "description",
        "supportedInterfaces",
        "provider",
        "version",
        "documentationUrl",
        "capabilities",
        "securitySchemes",
        "securityRequirements",
        "defaultInputModes",
        "defaultOutputModes",
        "skills",
        "signatures",
        "iconUrl",
    ];
    for key in object.keys() {
        assert!(
            proto.contains(&key.as_str()),
            "{key} is not an AgentCard field"
        );
        assert!(
            key.chars().next().unwrap().is_ascii_lowercase() && !key.contains('_'),
            "{key} is not camelCase"
        );
    }
    assert!(
        !card.to_string().contains("null"),
        "no unset optional is serialized"
    );
    assert_eq!(card["name"], ALIAS, "the public alias, not the Spirit id");
    assert_eq!(card["description"], manifest_field("mira", "description"));
    assert_eq!(card["version"], manifest_field("mira", "version"));
    assert_eq!(
        card["supportedInterfaces"],
        json!([{
            "url": world.interface(),
            "protocolBinding": "JSONRPC",
            "protocolVersion": "1.0",
        }])
    );
    assert_eq!(
        (
            &card["capabilities"]["streaming"],
            &card["capabilities"]["pushNotifications"],
            &card["capabilities"]["extendedAgentCard"],
        ),
        (&json!(false), &json!(false), &json!(false))
    );
    assert_eq!(
        card["capabilities"]["extensions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|extension| extension["uri"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "urn:maos:a2a:ext:needs-operator:v1",
            "urn:maos:a2a:ext:card-epoch:v1"
        ]
    );
    assert!(
        card.get("securityRequirements").is_none(),
        "no requirement is declared (OD-3 B)"
    );
    assert_eq!(card["defaultInputModes"], json!(["text/plain"]));
    assert_eq!(card["defaultOutputModes"], json!(["text/plain"]));
    assert_eq!(
        card["skills"][0]["id"], ALIAS,
        "one skill named by the alias: {card}"
    );
    // Both configured credential kinds are advertised, and only those.
    let schemes = card["securitySchemes"].as_object().unwrap();
    assert_eq!(
        schemes.keys().map(String::as_str).collect::<BTreeSet<_>>(),
        BTreeSet::from(["bearer", "mtls"])
    );
    assert_eq!(
        schemes["bearer"]["httpAuthSecurityScheme"],
        json!({ "scheme": "Bearer", "bearerFormat": "JWT" })
    );

    // (b) one ES256 signature over JCS(card without signatures), kid = the key's RFC 7638
    // thumbprint, no jku; verified here with ring and with the crate's own verifier.
    let jwk: Value = serde_json::from_slice(
        &std::fs::read(world.host.home.join("a2a/card-signing-key.pub.jwk")).unwrap(),
    )
    .unwrap();
    let (x, y) = (jwk["x"].as_str().unwrap(), jwk["y"].as_str().unwrap());
    let thumbprint =
        sha256_b64(format!(r#"{{"crv":"P-256","kty":"EC","x":"{x}","y":"{y}"}}"#).as_bytes());
    let signatures = card["signatures"].as_array().unwrap();
    assert_eq!(signatures.len(), 1);
    let protected = signatures[0]["protected"].as_str().unwrap();
    let header: Value = serde_json::from_slice(&b64url_decode(protected)).unwrap();
    assert_eq!(
        header,
        json!({ "alg": "ES256", "typ": "JOSE", "kid": thumbprint }),
        "exactly alg, typ and the thumbprint kid; no jku"
    );
    let mut unsigned = card.clone();
    unsigned.as_object_mut().unwrap().remove("signatures");
    // The card holds no empty value and no default plain field, so its signed form is the card itself (Story 39.4).
    let payload = maos_a2a_http::jcs::canonicalize(&unsigned).unwrap();
    let mut point = vec![4u8];
    point.extend(b64url_decode(x));
    point.extend(b64url_decode(y));
    ring::signature::UnparsedPublicKey::new(&ring::signature::ECDSA_P256_SHA256_FIXED, &point)
        .verify(
            format!("{protected}.{}", b64url(&payload)).as_bytes(),
            &b64url_decode(signatures[0]["signature"].as_str().unwrap()),
        )
        .expect("the signature verifies under the published key");
    let pinned = maos_a2a_http::TrustedKey::from_jwk(&jwk).unwrap();
    let (_, verified_kid) = maos_a2a_http::verify_card_json(&anonymous.body, &[pinned]).unwrap();
    assert_eq!(verified_kid, thumbprint);

    // (d) the cache headers; the ETag is the card's hash and revalidates.
    let cache = anonymous.header("cache-control").unwrap();
    assert!(cache.contains("max-age="), "{cache}");
    let etag = anonymous.header("etag").unwrap().to_owned();
    assert_eq!(etag, format!("\"{}\"", sha256_b64(&anonymous.body)));
    let revalidated = world.call(
        None,
        &http_request("GET", &path, &[("If-None-Match", &etag)], b""),
    );
    assert_eq!(revalidated.status, 304);
    // The sole exposed Spirit: the root URI serves its card (the two-Spirit 404 is lower-level).
    let root = world.call(
        None,
        &http_request("GET", "/.well-known/agent-card.json", &[], b""),
    );
    assert_eq!(
        (root.status, root.body.clone()),
        (200, anonymous.body.clone())
    );

    // (e) the key file: 0600, created once and reused (same bytes, same kid) after a restart.
    use std::os::unix::fs::PermissionsExt;
    let key_file = world.host.home.join("a2a/card-signing-key.p8");
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&key_file), 0o600);
    let key_before = std::fs::read(&key_file).unwrap();
    world.restart();
    assert_eq!(
        std::fs::read(&key_file).unwrap(),
        key_before,
        "reused, not regenerated"
    );
    assert_eq!(mode(&key_file), 0o600);
    let again = world.call(None, &http_request("GET", &path, &[], b""));
    let again_kid: Value = serde_json::from_slice(&b64url_decode(
        again.json()["signatures"][0]["protected"].as_str().unwrap(),
    ))
    .unwrap();
    assert_eq!(
        again_kid["kid"],
        json!(thumbprint),
        "the same kid after the restart"
    );
    world.assert_clean();
    // `maos purge` names the key directory (a dry run lists it; it deletes nothing).
    world.host.stop();
    let purge = world
        .host
        .command(&bins().maos)
        .args(["purge", "--dry-run"])
        .output()
        .unwrap();
    let listing = String::from_utf8_lossy(&purge.stdout).into_owned()
        + &String::from_utf8_lossy(&purge.stderr);
    assert!(
        listing.contains("A2A card signing key"),
        "purge --dry-run names the card key: {listing}"
    );
    assert!(key_file.exists(), "a dry run removes nothing");
}

// ---------------------------------------------------------------------- AC2, AC4

#[test]
fn ac2_ac4_an_admitted_send_is_an_a2a_task_journaled_first_and_the_cohort_path_is_untouched() {
    let world = World::start(Spec {
        cohort: true,
        ..Spec::default()
    });
    let nash_pid = world.host.pid_of("nash");
    // (AC2b) the first answer to a `returnImmediately` send is a task that carries its id.
    let first = world.rpc(
        &world.acme,
        "SendMessage",
        send_params("m-1", &[SIGNAL], true),
    );
    // Deterministic content of the first answer: a task with its id. Its state is not asserted
    // beyond "not a failure": Mira's pump races the listener's registry read, so SUBMITTED,
    // WORKING and COMPLETED are all correct and none can be required here. The ordering
    // "answer before the turn ends" has no gate to hold Mira's turn in this harness.
    let first_state = first["result"]["task"]["status"]["state"]
        .as_str()
        .unwrap_or_default();
    assert!(
        [
            "TASK_STATE_SUBMITTED",
            "TASK_STATE_WORKING",
            "TASK_STATE_COMPLETED"
        ]
        .contains(&first_state),
        "the first answer is a task that did not fail: {first}"
    );
    let id = first["result"]["task"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("a task: {first}"))
        .to_owned();
    let sent = world.rpc(
        &world.acme,
        "SendMessage",
        send_params("m-1", &[SIGNAL], true),
    );
    // (AC7e) the same messageId is the same task and no second accept row.
    assert_eq!(sent["result"]["task"]["id"], json!(id));
    let state = world.task_state(&world.acme, &id);
    assert!(
        [
            "TASK_STATE_SUBMITTED",
            "TASK_STATE_WORKING",
            "TASK_STATE_COMPLETED"
        ]
        .contains(&state.as_str()),
        "{state}"
    );
    // (AC2b) read back to COMPLETED with the result artifact.
    world.await_state(&world.acme, &id, "TASK_STATE_COMPLETED");
    let done = world.rpc(&world.acme, "GetTask", json!({ "id": id }));
    let task = &done["result"];
    assert_eq!(task["contextId"], json!(format!("ctx-{id}")));
    assert!(
        task.get("history").is_none(),
        "the inbound text is not echoed"
    );
    assert_eq!(task["artifacts"][0]["artifactId"], "result");
    let answer: Value =
        serde_json::from_str(task["artifacts"][0]["parts"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(answer["subject"], "orders-api");
    assert_eq!(answer["advisory"], "not_routed", "{answer}");
    assert_eq!(answer["prior_diagnoses"], 0, "{answer}");
    // Story 24.1: the door shows an operator only the tasks that operator accepted. A peer's
    // task is the same 404 as an unknown id, by its own route and through maosctl.
    let (status, at_door) = door(&world.host, "GET", &format!("/v1/tasks/{id}"), "");
    assert_eq!(status, 404, "{at_door}");
    assert_eq!(at_door["error"], "task_not_found", "{at_door}");
    let shown = world.host.ctl(&["task", "show", &id]);
    assert!(
        !shown.status.success(),
        "maosctl task show answered a peer's task: {}",
        String::from_utf8_lossy(&shown.stdout)
    );

    // (AC2a) origin a2a, actor = the peer's name, the accept row before every delivery row;
    // the order is the log's own (rowid), never timing.
    // A peer task has no tail: it routes no advisory, so Nash writes no proposal for it.
    world.quiesce(0);
    let accepted = format!("task.{id}:accepted");
    let (row, frame_origin, payload): (i64, i64, String) = world
        .journal()
        .query_row(
            "SELECT rowid, origin, CAST(payload_redacted AS TEXT) FROM transparency_log \
             WHERE intent = ?1",
            [&accepted],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    let payload: Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(payload["origin"], "a2a");
    assert_eq!(payload["actor"], "acme");
    assert_eq!(
        world.count(&format!(
            "SELECT COUNT(*) FROM transparency_log WHERE intent = '{accepted}'"
        )),
        1,
        "one accept row for the task, despite the repeated messageId"
    );
    // The reply is correlated by the attempt id (story 43.5); this is the only task so far.
    let first_delivery: i64 = world
        .journal()
        .query_row(
            "SELECT MIN(rowid) FROM transparency_log WHERE correlation_id LIKE 'maos.task-reply/%' \
             OR intent = 'a2a.advisory.admitted'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        row < first_delivery,
        "accept row {row} precedes delivery row {first_delivery}"
    );

    // (AC4) A peer task delivers no advisory: it holds no authority to speak to the cast under
    // Mira's identity. The operator's task below still does.
    let admitted = |expect: i64| {
        world.count(&format!(
            "SELECT COUNT(*) FROM transparency_log a \
             JOIN transparency_log_consent c ON c.frame_id = a.frame_id \
             WHERE a.intent = 'a2a.advisory.admitted' AND a.spirit_pid = {nash_pid} \
             AND c.intent_class = '{ADMIT_INTENT}'"
        )) == expect
    };
    assert!(
        admitted(0),
        "a peer task must not reach the cohort path: {}",
        world.host.stderr()
    );

    // (AC2d) the door's ask path is unchanged. "No `a2a` task is ever HumanAuthored" is proven
    // where a delivery frame exists: the installed-Spirit scan in `directed_task_22_4.rs`
    // (the task's `TaskAssign` rows, never origin 0). Mira's turn is native (no frame crosses
    // a session), so this journey writes no `TaskAssign` row for the peer task and cannot show
    // the lineage; it asserts the accept row below instead.
    let (code, asked) = world.host.ask_waited(SIGNAL);
    assert_eq!(code, Some(0), "{asked}");
    let door_id = asked["task_id"].as_str().unwrap().to_owned();
    assert_eq!(world.host.show(&door_id)["origin"], "door");
    assert_eq!(
        frame_origin, 3,
        "the accept row is a kernel frame, never human-authored"
    );
    let door_rows = world.count(&format!(
        "SELECT COUNT(*) FROM transparency_log WHERE intent = 'task.{door_id}:accepted' \
         AND payload_redacted LIKE '%\"origin\":\"door\"%'"
    ));
    assert_eq!(door_rows, 1);

    // (AC4) with the listener serving, the in-process cohort consent still admits Mira's
    // advisory at Nash under its declared intent: one admitted row, for the operator's task;
    // and nothing the listener received reached the cohort intake.
    assert!(
        wait_until(60, "the operator's advisory", || admitted(1)),
        "{}",
        world.host.stderr()
    );
    // That advisory is the turn's tail Nash records; the peer's task produced none.
    world.quiesce(1);
    // A cohort frame (4-byte length prefix, `iac.deliver`) sent to the A2A port by an ADMITTED
    // peer is not a request: no result comes back and the cohort intake sees nothing.
    let frame = br#"{"jsonrpc":"2.0","id":1,"method":"iac.deliver","params":{}}"#;
    let mut raw = (frame.len() as u32).to_be_bytes().to_vec();
    raw.extend_from_slice(frame);
    let mut conn = world.conn(Some(&world.acme));
    conn.send_only(&raw).unwrap();
    match conn.read_response() {
        Err(_) => {}
        Ok(response) => assert!(response.status >= 400, "{}", response.text()),
    }
    assert!(
        admitted(1),
        "the cohort intake received no frame from the listener"
    );
    world.assert_clean();
}

#[test]
fn ac2_a_denial_mints_nothing_and_earns_one_rupture_while_reads_stay_scoped_to_the_owner() {
    let world = World::start(Spec::default());
    let owned = world.send(&world.acme, "own-1", SIGNAL);
    world.await_state(&world.acme, &owned, "TASK_STATE_COMPLETED");
    let accepted_before = world.accepted_rows();
    let ruptures_before = world.ruptures();

    // (AC2c) a peer without the send intent: refused, no task id, no accept row, one rupture
    // row naming the public alias and the denied intent.
    let denied = world.rpc(
        &world.reader,
        "SendMessage",
        send_params("r-1", &[SIGNAL], true),
    );
    assert_eq!(error_code(&denied), DENIED, "{denied}");
    assert!(denied.get("result").is_none());
    assert_eq!(world.accepted_rows(), accepted_before, "no task was minted");
    assert_eq!(world.ruptures(), ruptures_before + 1);
    let (intent, payload): (String, String) = world
        .journal()
        .query_row(
            "SELECT intent, CAST(payload_redacted AS TEXT) FROM transparency_log \
             WHERE payload_redacted LIKE '%ConsentRupture%' ORDER BY rowid DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(intent, "a2a-task:send");
    assert!(
        payload.contains(&format!("\"spirit_id\":\"{ALIAS}\"")),
        "{payload}"
    );
    assert!(
        !payload.contains("\"mira\""),
        "never the Spirit id: {payload}"
    );
    // The same denial again is a second row (one per denial).
    let again = world.rpc(
        &world.reader,
        "SendMessage",
        send_params("r-2", &[SIGNAL], true),
    );
    assert_eq!(error_code(&again), DENIED);
    assert_eq!(world.ruptures(), ruptures_before + 2);
    // An alias that is not exposed, asked by a certificate-authenticated (admitted) peer: the
    // same typed denial as any other (no id, no task), and ONE rupture row, because the peer is
    // admitted. Catches a listener that answers 404 before consent (the denial then leaves no
    // audit row), or one that mints for an alias with no Spirit.
    let ghost = world.call(
        Some(&world.acme),
        &rpc_post(
            "ghost",
            Some("1.0"),
            None,
            &rpc_body(json!(1), "SendMessage", send_params("g-1", &[SIGNAL], true)),
        ),
    );
    assert_eq!(ghost.status, 200, "{}", ghost.text());
    assert_eq!(error_code(&ghost.json()), DENIED, "{}", ghost.text());
    assert!(ghost.json().get("result").is_none());
    assert_eq!(world.accepted_rows(), accepted_before);
    assert_eq!(world.ruptures(), ruptures_before + 3);
    // A BEARER peer on an alias that is not exposed cannot be authenticated: the token's
    // audience is an interface this Host serves, and `ghost` has none. The refusal is the fixed
    // 401 and writes no row (D-23-5-24 A). Catches a bearer path that authenticates by issuer
    // and subject alone, or that audits an unauthenticated request.
    let bearer_ghost = world.call(
        None,
        &rpc_post(
            "ghost",
            Some("1.0"),
            Some(&world.token(|_| {})),
            &rpc_body(json!(1), "SendMessage", send_params("g-2", &[SIGNAL], true)),
        ),
    );
    assert_eq!(bearer_ghost.status, 401, "{}", bearer_ghost.text());
    assert_eq!(world.accepted_rows(), accepted_before);
    assert_eq!(world.ruptures(), ruptures_before + 3);

    // Ownership: another peer's task, and an unknown id, are the same `not found`.
    let theirs = world.send_bearer(&world.token(|_| {}), "b-1", SIGNAL);
    for foreign in [theirs.as_str(), "01ARZ3NDEKTSV4RRFFQ69G5FAV"] {
        let reply = world.rpc(&world.acme, "GetTask", json!({ "id": foreign }));
        assert_eq!(error_code(&reply), NOT_FOUND, "{reply}");
        let cancel = world.rpc(&world.acme, "CancelTask", json!({ "id": foreign }));
        assert_eq!(error_code(&cancel), NOT_FOUND, "{cancel}");
    }
    // The read-only peer sees none of acme's tasks and cannot read one by id.
    let listed = world.rpc(&world.reader, "ListTasks", json!({}));
    assert_eq!(listed["result"]["tasks"], json!([]));
    assert_eq!(listed["result"]["nextPageToken"], json!(""));
    assert_eq!(
        error_code(&world.rpc(&world.reader, "GetTask", json!({ "id": owned }))),
        NOT_FOUND
    );
    // (AC7b) CancelTask on an owned task is `not cancelable`.
    let cancel = world.rpc(&world.acme, "CancelTask", json!({ "id": owned }));
    assert_eq!(error_code(&cancel), NOT_CANCELABLE, "{cancel}");
    // (AC7f) ListTasks: only the caller's tasks, newest first, `nextPageToken` always present.
    let second = world.send(&world.acme, "own-2", SIGNAL);
    let third = world.send(&world.acme, "own-3", SIGNAL);
    for id in [&second, &third] {
        world.await_state(&world.acme, id, "TASK_STATE_COMPLETED");
    }
    let listed = world.rpc(&world.acme, "ListTasks", json!({ "pageSize": 1000 }));
    let tasks = listed["result"]["tasks"].as_array().unwrap();
    let ids: BTreeSet<&str> = tasks.iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        BTreeSet::from([owned.as_str(), second.as_str(), third.as_str()]),
        "acme's three tasks and none of bearer-agent's"
    );
    let stamps: Vec<&str> = tasks
        .iter()
        .map(|t| t["status"]["timestamp"].as_str().unwrap())
        .collect();
    assert!(
        stamps.windows(2).all(|w| w[0] >= w[1]),
        "newest first: {stamps:?}"
    );
    assert_eq!(listed["result"]["nextPageToken"], json!(""));
    let page = world.rpc(&world.acme, "ListTasks", json!({ "pageSize": 1 }));
    assert_eq!(page["result"]["tasks"].as_array().unwrap().len(), 1);
    let token = page["result"]["nextPageToken"].as_str().unwrap();
    assert!(!token.is_empty(), "more tasks follow the first page");
    let rest = world.rpc(
        &world.acme,
        "ListTasks",
        json!({ "pageSize": 100, "pageToken": token }),
    );
    assert_eq!(rest["result"]["tasks"].as_array().unwrap().len(), 2);
    assert_eq!(rest["result"]["nextPageToken"], json!(""));
    world.assert_clean();
}

impl World {
    /// `SendMessage` by a bearer peer; the task's id.
    fn send_bearer(&self, token: &str, message_id: &str, text: &str) -> String {
        let response =
            self.rpc_bearer(token, "SendMessage", send_params(message_id, &[text], true));
        assert_eq!(response.status, 200, "{}", response.text());
        response.json()["result"]["task"]["id"]
            .as_str()
            .unwrap_or_else(|| panic!("a task: {}", response.text()))
            .to_owned()
    }
}

// ---------------------------------------------------------------------- AC6

#[test]
fn ac6_only_admitted_identities_pass_and_a_refusal_writes_nothing() {
    let world = World::start(Spec::default());
    let good = world.token(|_| {});
    let list = || rpc_body(json!(7), "ListTasks", json!({}));

    // (d) a TLS client with no certificate and a valid bearer is served; so is an admitted
    // certificate; an admitted bearer peer's call carries the same consent as a certificate's.
    let served = world.rpc_bearer(&good, "ListTasks", json!({}));
    assert_eq!(served.status, 200, "{}", served.text());
    assert_eq!(served.json()["result"]["tasks"], json!([]));
    assert_eq!(
        world.rpc(&world.acme, "ListTasks", json!({}))["result"]["nextPageToken"],
        json!("")
    );

    // (b, c) every refusal is the same fixed 401: no JSON-RPC processing (the request id is not
    // echoed, though the body is a valid request), and `WWW-Authenticate`.
    let other_key = Issuer::new("idp-key-1");
    let claims = |edit: &dyn Fn(&mut Value)| {
        let mut c = json!({
            "iss": IDP, "sub": "agent-7", "aud": world.interface(),
            "exp": YEAR_2100, "iat": 1_700_000_000u64,
        });
        edit(&mut c);
        c
    };
    let refused: Vec<(&str, Option<String>, Option<&Identity>)> = vec![
        ("no credential", None, None),
        ("garbage bearer", Some("not.a.jwt".to_owned()), None),
        (
            "the door's SSO audience",
            Some(world.token(|c| c["aud"] = json!("https://door.fixture.example/sso"))),
            None,
        ),
        (
            "another interface's audience",
            Some(world.token(|c| c["aud"] = json!("https://localhost:1/a2a/other"))),
            None,
        ),
        (
            "wrong issuer",
            Some(world.token(|c| c["iss"] = json!("https://evil.example"))),
            None,
        ),
        (
            "expired",
            Some(world.token(|c| c["exp"] = json!(YEAR_2020))),
            None,
        ),
        (
            "not yet valid (nbf)",
            Some(world.token(|c| c["nbf"] = json!(YEAR_2100 - 1))),
            None,
        ),
        (
            "unknown kid",
            Some(world.idp.token("no-such-kid", &claims(&|_| {}))),
            None,
        ),
        (
            "signed by another key",
            Some(other_key.token("idp-key-1", &claims(&|_| {}))),
            None,
        ),
        (
            "an identity absent from the peer table",
            Some(world.token(|c| c["sub"] = json!("agent-9"))),
            None,
        ),
        ("an unadmitted certificate", None, Some(&world.stranger)),
        (
            "an unadmitted certificate with a valid bearer (the certificate decides alone)",
            Some(good.clone()),
            Some(&world.stranger),
        ),
    ];
    for (label, bearer, client) in &refused {
        let response = world.call(
            *client,
            &rpc_post(ALIAS, Some("1.0"), bearer.as_deref(), &list()),
        );
        assert_eq!(response.status, 401, "{label}: {}", response.text());
        assert_eq!(
            response.json(),
            json!({ "jsonrpc": "2.0", "id": null,
                    "error": { "code": -31000, "message": "authentication required" } }),
            "{label}: the fixed body, request not processed"
        );
        assert_eq!(
            response.header("www-authenticate"),
            Some("Bearer realm=\"maos-a2a\""),
            "{label}"
        );
    }
    // Plain HTTP to the TLS port is never answered as HTTP.
    let mut plain = TcpStream::connect(world.addr).unwrap();
    plain
        .set_read_timeout(Some(std::time::Duration::from_secs(30)))
        .unwrap();
    let _ = plain.write_all(
        b"GET /a2a/front/.well-known/agent-card.json HTTP/1.1\r\nHost: localhost\r\n\r\n",
    );
    let mut answer = Vec::new();
    let _ = plain.read_to_end(&mut answer);
    assert!(
        !answer.starts_with(b"HTTP/"),
        "answered as HTTP: {answer:?}"
    );

    // Unauthenticated requests write no row: 1,000 refusals, one log.
    assert!(world.rows() > 0);
    let before = world.rows();
    let bodies = [
        rpc_post(ALIAS, Some("1.0"), None, &list()),
        rpc_post(ALIAS, Some("1.0"), Some("a.b.c"), &list()),
        rpc_post(
            ALIAS,
            Some("1.0"),
            Some(&world.token(|c| c["sub"] = json!("x"))),
            &list(),
        ),
    ];
    let mut conn = world.conn(None);
    for n in 0..1000usize {
        let raw = &bodies[n % bodies.len()];
        let response = match conn.exchange(raw) {
            Ok(r) => r,
            Err(_) => {
                conn = world.conn(None);
                conn.exchange(raw).expect("a refusal")
            }
        };
        assert_eq!(response.status, 401);
    }
    assert_eq!(world.rows(), before, "1,000 refused requests wrote no row");
    world.assert_clean();
}

#[test]
fn ac6_an_invalid_table_refuses_the_boot_typed_and_an_absent_table_opens_no_listener() {
    let mut world = World::start(Spec::default());
    // With the table: the Host listens on the door and on the A2A port, nothing else.
    let pid = world.host.pid();
    let door_port = {
        let control = maos_domain::operator_door::ControlFile::load(
            &maos_domain::operator_door::control_file_path(&world.host.home),
        )
        .unwrap();
        control.endpoint_addr().unwrap().port()
    };
    assert_eq!(
        listening_ports(pid),
        BTreeSet::from([door_port, world.port]),
        "the door and the configured listener"
    );
    world.host.stop();

    // Every invalid shape: the Host exits non-zero with the typed refusal, listens nowhere.
    let good = std::fs::read_to_string(&world.host.config).unwrap();
    let tail_at = good.find("[host.a2a]").unwrap();
    let (head, a2a) = good.split_at(tail_at);
    let cases: Vec<(&str, String)> = vec![
        (
            "missing tls_cert",
            a2a.replace("tls_cert = 'server.pem'\n", ""),
        ),
        (
            "missing tls_key",
            a2a.replace("tls_key = 'server.key'\n", ""),
        ),
        (
            "tls_key not a file",
            a2a.replace("server.key", "absent.key"),
        ),
        (
            "public_url http to a non-loopback host",
            a2a.replace(
                &format!("https://localhost:{}", world.port),
                "http://agents.example.com",
            ),
        ),
        (
            "no peer with a credential",
            a2a.split("[[host.a2a.peer]]").next().unwrap().to_owned(),
        ),
        (
            "bind is not an address",
            a2a.replace(&format!("127.0.0.1:{}", world.port), "everywhere"),
        ),
    ];
    for (label, table) in cases {
        std::fs::write(&world.host.config, format!("{head}{table}")).unwrap();
        let mark = world.host.stderr().len();
        world.host.boot();
        assert!(
            wait_until(60, "the refusal", || world.host.exited().is_some()),
            "{label}: the Host kept running"
        );
        let status = world.host.exited().unwrap();
        let stderr = world.host.stderr();
        assert!(!status.success(), "{label}: {status}");
        assert!(
            stderr[mark..].contains("host_config_a2a"),
            "{label}: the typed refusal: {}",
            &stderr[mark..]
        );
        assert!(
            std::net::TcpStream::connect(world.addr).is_err(),
            "{label}: nothing listens"
        );
    }

    // No `[host.a2a]` at all: the same Host opens the door only, and writes no card key.
    std::fs::write(&world.host.config, head).unwrap();
    std::fs::remove_dir_all(world.host.home.join("a2a")).unwrap();
    world.host.boot();
    world.host.await_cast();
    assert_eq!(
        listening_ports(world.host.pid()),
        BTreeSet::from([door_port]),
        "no listener without the table"
    );
    assert!(!world.host.home.join("a2a").exists(), "no key file either");
}

// ---------------------------------------------------------------------- AC7

#[test]
fn ac7_the_protocol_surface_answers_each_case_with_its_own_typed_error() {
    let world = World::start(Spec {
        limits: "rate_burst = 1000\nrate_per_sec = 1000",
        ..Spec::default()
    });
    let call = |version: Option<&str>, body: &[u8]| -> Value {
        let response = world.call(Some(&world.acme), &rpc_post(ALIAS, version, None, body));
        assert_eq!(response.status, 200, "{}", response.text());
        response.json()
    };
    let list = rpc_body(json!(1), "ListTasks", json!({}));

    // (a) version negotiation: absent (= 0.3), 0.3 and 2.0 refused; 1.0 and 1.0.1 served.
    for version in [None, Some("0.3"), Some("2.0")] {
        assert_eq!(error_code(&call(version, &list)), VERSION, "{version:?}");
    }
    for version in ["1.0", "1.0.1"] {
        assert!(
            call(Some(version), &list).get("result").is_some(),
            "{version}"
        );
    }

    // (b) methods and envelopes.
    let method = |name: &str| rpc_body(json!(1), name, json!({}));
    for name in [
        "SendStreamingMessage",
        "SubscribeToTask",
        "GetExtendedAgentCard",
    ] {
        assert_eq!(
            error_code(&call(Some("1.0"), &method(name))),
            UNSUPPORTED,
            "{name}"
        );
    }
    for name in [
        "CreateTaskPushNotificationConfig",
        "GetTaskPushNotificationConfig",
        "ListTaskPushNotificationConfigs",
        "DeleteTaskPushNotificationConfig",
    ] {
        assert_eq!(
            error_code(&call(Some("1.0"), &method(name))),
            PUSH_UNSUPPORTED,
            "{name}"
        );
    }
    assert_eq!(
        error_code(&call(Some("1.0"), &method("Frobnicate"))),
        METHOD_NOT_FOUND
    );
    assert_eq!(
        error_code(&call(Some("1.0"), b"this is not json")),
        PARSE_ERROR
    );
    for (label, body) in [
        ("a batch", format!("[{}]", String::from_utf8_lossy(&list))),
        (
            "no id",
            r#"{"jsonrpc":"2.0","method":"ListTasks"}"#.to_owned(),
        ),
        (
            "jsonrpc 1.0",
            r#"{"jsonrpc":"1.0","id":1,"method":"ListTasks"}"#.to_owned(),
        ),
    ] {
        assert_eq!(
            error_code(&call(Some("1.0"), body.as_bytes())),
            INVALID_REQUEST,
            "{label}"
        );
    }
    let send = |message: Value| rpc_body(json!(1), "SendMessage", json!({ "message": message }));
    let base = |extra: Value| {
        let mut message = json!({
            "messageId": "p-1", "role": "ROLE_USER", "parts": [{ "text": "hi" }],
        });
        for (k, v) in extra.as_object().unwrap() {
            message[k] = v.clone();
        }
        message
    };
    assert_eq!(
        error_code(&call(
            Some("1.0"),
            &send(base(
                json!({ "parts": [{ "url": "https://example.test/x" }] })
            ))
        )),
        CONTENT_TYPE
    );
    for key in ["contextId", "taskId"] {
        let mut extra = serde_json::Map::new();
        extra.insert(key.to_owned(), json!("client-chosen"));
        assert_eq!(
            error_code(&call(Some("1.0"), &send(base(Value::Object(extra))))),
            UNSUPPORTED,
            "{key}"
        );
    }
    // The wire's own limits that need no held state: more than 8 parts, text over 32 KiB.
    let parts = |n: usize| json!((0..n).map(|_| json!({ "text": "x" })).collect::<Vec<_>>());
    assert_eq!(
        error_code(&call(
            Some("1.0"),
            &send(base(json!({ "parts": parts(9) })))
        )),
        INVALID_PARAMS
    );
    let long = "x".repeat(32 * 1024 + 1);
    assert_eq!(
        error_code(&call(
            Some("1.0"),
            &send(base(json!({ "parts": [{ "text": long }] })))
        )),
        INVALID_PARAMS
    );
    // None of the refusals above minted a task.
    assert_eq!(world.accepted_rows(), 0);
    // `SendMessage` is blocking by default (§3.2.2): a quick turn answers the finished task.
    let blocking = world.rpc(
        &world.acme,
        "SendMessage",
        send_params("blocking-1", &["{\"subject\":\"orders-api\",\"metric\":\"error_rate\",\"observed\":0.42,\"baseline\":0.02}"], false),
    );
    assert_eq!(
        blocking["result"]["task"]["status"]["state"], "TASK_STATE_COMPLETED",
        "{blocking}"
    );
    assert_eq!(
        blocking["result"]["task"]["artifacts"][0]["artifactId"],
        "result"
    );
    world.assert_clean();
}

#[test]
fn ac7_limits_are_enforced_at_the_wire() {
    let world = World::start(Spec {
        // A bucket of 200 at 1 per second per peer: the in-flight case spends well under 40
        // tokens of the peer `acme`, so a refusal there can only be the in-flight cap and never
        // the bucket; the reader's burst loop of 400 then empties its own bucket.
        limits: "connections = 6\npeer_in_flight = 2\nrate_per_sec = 1\nrate_burst = 200",
        ..Spec::default()
    });
    let list = rpc_body(json!(1), "ListTasks", json!({}));

    // Request size, each refused typed: a header over 16 KiB, a body declared over 64 KiB.
    let pad = "a".repeat(20 * 1024);
    let mut conn = world.conn(Some(&world.acme));
    let oversize = conn.exchange(&http_request(
        "GET",
        "/a2a/front/.well-known/agent-card.json",
        &[("X-Pad", &pad)],
        b"",
    ));
    let oversize = oversize.expect("an answer to the oversize header");
    assert_eq!(oversize.status, 431, "{}", oversize.text());
    let mut conn = world.conn(Some(&world.acme));
    let declared = http_request(
        "POST",
        "/a2a/front",
        &[("Content-Type", "application/json"), ("A2A-Version", "1.0")],
        b"",
    );
    let declared = String::from_utf8(declared).unwrap().replace(
        "Content-Length: 0",
        &format!("Content-Length: {}", 64 * 1024 + 1),
    );
    conn.send_only(declared.as_bytes()).unwrap();
    assert_eq!(conn.read_response().unwrap().status, 413);

    // Connections: `connections = 6` raw sockets held without a handshake use every permit, so
    // a seventh full request cannot even complete its handshake; the handshake deadline then
    // closes the held sockets, and the permits are free again. The listener's handshake
    // deadline has no Host-file key, so it cannot be raised for this case; instead the refusal
    // counts only when every held socket is STILL OPEN after the seventh attempt (a
    // non-blocking peek: neither data nor EOF), which proves all six permits were held for the
    // whole attempt. A machine so loaded that the deadline closed a held socket first makes the
    // attempt inconclusive, and the case is replayed on fresh sockets (bounded, fail closed).
    let mut held_through_refusal = None;
    for _ in 0..8 {
        let held: Vec<TcpStream> = (0..6)
            .map(|_| TcpStream::connect(world.addr).unwrap())
            .collect();
        let refused =
            world
                .conn(Some(&world.acme))
                .exchange(&rpc_post(ALIAS, Some("1.0"), None, &list));
        let all_open = held.iter().all(|socket| {
            socket.set_nonblocking(true).unwrap();
            let mut byte = [0u8; 1];
            let open = matches!(
                &socket.peek(&mut byte),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock
            );
            socket.set_nonblocking(false).unwrap();
            open
        });
        if all_open {
            assert!(
                refused.is_err(),
                "a seventh connection is refused while six are held"
            );
            held_through_refusal = Some(held);
            break;
        }
        // The listener frees a permit when its task sees the socket close, so a permit of an earlier
        // connection can still be taken here. Without a pause all eight tries end within milliseconds.
        drop(held);
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let held = held_through_refusal
        .expect("six sockets stayed open through one refused attempt within eight tries");
    for mut socket in held {
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(60)))
            .unwrap();
        let mut byte = [0u8; 1];
        assert!(
            matches!(socket.read(&mut byte), Ok(0) | Err(_)),
            "the handshake deadline closed the held socket"
        );
    }
    assert!(
        wait_until(30, "a free connection", || world
            .conn(Some(&world.acme))
            .exchange(&rpc_post(ALIAS, Some("1.0"), None, &list))
            .is_ok_and(|r| r.status == 200 || r.status == 429)),
        "the permits came back"
    );

    // In-flight: two authenticated requests whose bodies never arrive hold both slots; a third
    // from the same peer is refused at once (429, -31002); a header-only connection is closed
    // by the request-read deadline; the held requests end 408 and the slots return.
    let hold = |client: &Identity| {
        let mut held = world.conn(Some(client));
        let headers = http_request(
            "POST",
            "/a2a/front",
            &[("Content-Type", "application/json"), ("A2A-Version", "1.0")],
            b"",
        );
        let headers = String::from_utf8(headers)
            .unwrap()
            .replace("Content-Length: 0", "Content-Length: 100");
        held.send_only(headers.as_bytes()).unwrap();
        held
    };
    let (mut first, mut second) = (hold(&world.acme), hold(&world.acme));
    let mut half_open = world.conn(Some(&world.acme));
    half_open
        .send_only(b"POST /a2a/front HTTP/1.1\r\nHost: localhost\r\n")
        .unwrap();
    // The held headers are written asynchronously, so the listener may not have taken both
    // slots when the first probe lands: only a 200 (a slot still free) is retried. The first
    // answer that is not a 200 must be the in-flight refusal, asserted exactly. Bounded to 30
    // probes, far under the 200-token bucket, so the rate limiter cannot be the answer. With
    // the per-peer in-flight cap removed every probe is a 200 and this fails.
    let mut capped = None;
    for _ in 0..30 {
        let response = world
            .conn(Some(&world.acme))
            .exchange(&rpc_post(ALIAS, Some("1.0"), None, &list))
            .unwrap();
        if response.status != 200 {
            capped = Some(response);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let capped = capped.expect("a third request while two are held was never refused");
    assert_eq!(capped.status, 429, "{}", capped.text());
    assert_eq!(
        capped.json()["error"]["code"],
        json!(-31002),
        "{}",
        capped.text()
    );
    assert_eq!(capped.header("retry-after"), Some("1"));
    assert_eq!(
        first.read_response().unwrap().status,
        408,
        "the body-read deadline"
    );
    assert_eq!(second.read_response().unwrap().status, 408);
    assert!(
        half_open.closed_by_peer(),
        "the header-read deadline closes the connection"
    );

    // The per-peer token bucket: within 400 rapid calls, some are refused 429.
    let mut statuses = Vec::new();
    let mut conn = world.conn(Some(&world.reader));
    for _ in 0..400 {
        let response = match conn.exchange(&rpc_post(ALIAS, Some("1.0"), None, &list)) {
            Ok(r) => r,
            Err(_) => {
                conn = world.conn(Some(&world.reader));
                conn.exchange(&rpc_post(ALIAS, Some("1.0"), None, &list))
                    .unwrap()
            }
        };
        statuses.push(response.status);
    }
    assert_eq!(statuses[0], 200, "{statuses:?}");
    assert!(
        statuses.contains(&429),
        "a bucket of 200 is exhausted by 400 calls: {statuses:?}"
    );
    world.assert_clean();
}

// ---------------------------------------------------------------------- AC3

#[test]
fn ac3_the_door_sends_only_after_the_peers_card_verifies() {
    let peer = PeerFixture::start(true);
    let key = peer.pinned_jwk();
    let entry = |name: &str, url: &str| {
        format!(
            "[[host.a2a.outbound]]\nname = '{name}'\ncard_url = '{url}'\n\
             key = {{ kty = 'EC', crv = 'P-256', x = '{}', y = '{}' }}\n\n",
            key["x"].as_str().unwrap(),
            key["y"].as_str().unwrap()
        )
    };
    let mut outbound = String::new();
    for mode in [
        "hold", "wrongkey", "tampered", "jku", "es384", "unsigned", "redirect",
    ] {
        outbound.push_str(&entry(mode, &peer.card_url(mode)));
    }
    // Refused by the outbound policy before any connection: plain http to a non-loopback host,
    // a link-local address, a private address.
    outbound.push_str(&entry("plain-http", "http://192.0.2.7/card.json"));
    outbound.push_str(&entry("link-local", "https://169.254.169.254/card.json"));
    outbound.push_str(&entry("private", "https://10.0.0.5/card.json"));
    let world = World::start(Spec {
        outbound,
        // The loopback fixture peer serves every card and the A2A call; the policy admits it only
        // as a declared `a2a` endpoint.
        private: maos_journey_test::loopback_declaration_in("a2a", &peer.card_url("hold")),
        ..Spec::default()
    });
    let send = |name: &str| {
        door(
            &world.host,
            "POST",
            "/v1/a2a/send",
            &format!(r#"{{"peer":"{name}","text":"hello from the host"}}"#),
        )
    };

    // The happy path with the card held: the call is parked on the card, and the peer has seen
    // no SendMessage while it is held. Released, exactly one SendMessage follows.
    let host_ref = &world.host;
    let (status, sent) = std::thread::scope(|scope| {
        let call = scope.spawn(|| {
            door(
                host_ref,
                "POST",
                "/v1/a2a/send",
                r#"{"peer":"hold","text":"hello from the host"}"#,
            )
        });
        assert!(peer.await_requests(1), "the card was never fetched");
        assert_eq!(
            peer.send_messages(),
            0,
            "no SendMessage before the card verified"
        );
        assert_eq!(peer.requests()[0].method, "GET");
        peer.release();
        call.join().unwrap()
    });
    assert_eq!(status, 200, "{sent}");
    assert_eq!(sent["task_id"], "peer-task-1");
    assert_eq!(sent["state"], "TASK_STATE_SUBMITTED");
    assert_eq!(sent["kid"], peer.kid());
    let requests = peer.requests();
    assert_eq!(
        requests.len(),
        2,
        "one card fetch and one SendMessage: {requests:?}"
    );
    let post = &requests[1];
    assert_eq!(
        (post.method.as_str(), post.path.as_str()),
        ("POST", "/a2a/peer")
    );
    assert_eq!(post.header("A2A-Version"), Some("1.0"));
    let call: Value = serde_json::from_str(&post.body).unwrap();
    assert_eq!(call["method"], "SendMessage");
    assert_eq!(call["params"]["configuration"]["returnImmediately"], true);
    assert_eq!(
        call["params"]["message"]["parts"][0]["text"],
        "hello from the host"
    );
    assert_eq!(peer.send_messages(), 1);

    // Every refused card: typed, nothing sent, `jku` and the redirect target never fetched.
    for (name, code) in [
        ("wrongkey", "a2a_card_key_unknown"),
        ("tampered", "a2a_card_signature_invalid"),
        ("jku", "a2a_card_header_untrusted"),
        ("es384", "a2a_card_algorithm_refused"),
        ("unsigned", "a2a_card_unsigned"),
        ("redirect", "a2a_outbound_redirect_refused"),
        ("plain-http", "a2a_outbound_http_refused"),
        ("link-local", "a2a_outbound_link_local_refused"),
        ("private", "a2a_outbound_private_refused"),
    ] {
        let (status, body) = send(name);
        assert_eq!(
            (status, body["error"].as_str()),
            (409, Some(code)),
            "{name}: {body}"
        );
        assert_eq!(peer.send_messages(), 1, "{name}: no SendMessage followed");
    }
    let paths: Vec<String> = peer.requests().iter().map(|r| r.path.clone()).collect();
    assert!(
        !paths.iter().any(|p| p.contains("keys.json")),
        "jku was fetched: {paths:?}"
    );
    assert!(
        !paths.iter().any(|p| p.starts_with("/redirected")),
        "a redirect was followed"
    );
    // An unknown peer name is typed too.
    let (status, body) = send("nobody");
    assert_eq!(
        (status, body["error"].as_str()),
        (404, Some("a2a_peer_not_configured"))
    );

    // A poll verifies the card again, then reads the peer's task (text sanitized by the Host).
    let before = peer.requests().len();
    let (status, polled) = door(&world.host, "GET", "/v1/a2a/send/hold/peer-task-1", "");
    assert_eq!(status, 200, "{polled}");
    assert_eq!(polled["state"], "TASK_STATE_COMPLETED");
    assert_eq!(polled["text"], "the peer says hello");
    let after = peer.requests();
    assert_eq!(
        after[before..]
            .iter()
            .map(|r| r.method.as_str())
            .collect::<Vec<_>>(),
        ["GET", "POST"],
        "each operation verifies the card before its one request"
    );
    // One verdict row per card fetch, named by peer and verdict; the verified ones carry the kid.
    assert_eq!(
        world
            .count("SELECT COUNT(*) FROM transparency_log WHERE intent = 'a2a.card.hold:verified'"),
        2
    );
    assert_eq!(
        world
            .count("SELECT COUNT(*) FROM transparency_log WHERE intent LIKE 'a2a.card.wrongkey:%'"),
        1
    );
}

// ---------------------------------------------------------------------- AC8

#[test]
fn ac8_nothing_internal_leaves_the_host_and_credentials_are_never_journaled() {
    // Every World plants the canaries (see `World::assert_clean`); this witness adds the traffic
    // of every kind and the Spirit id, the halt id and Nash's real manifest path on the wire.
    let world = World::start(Spec::default());
    let bearer = world.token(|_| {});

    // Traffic of every kind: the card, sends, reads, denials, refusals, a halting task.
    let path = format!("/a2a/{ALIAS}/.well-known/agent-card.json");
    world.call(None, &http_request("GET", &path, &[], b""));
    let fine = world.send(&world.acme, "c-1", SIGNAL);
    world.await_state(&world.acme, &fine, "TASK_STATE_COMPLETED");
    world.send_bearer(&bearer, "c-2", SIGNAL);
    let denied = world.rpc(
        &world.reader,
        "SendMessage",
        send_params("c-3", &[SIGNAL], true),
    );
    assert_eq!(error_code(&denied), DENIED);
    world.call(None, &rpc_post(ALIAS, Some("1.0"), Some("a.b.c"), b"{}"));
    // Refused bearers that are canaries too: one validly signed for a subject the Host does
    // not admit, one long expired. Each answers 401, and the token must appear in no answer.
    let unadmitted = world.token(|claims| claims["sub"] = json!("nobody-7"));
    let expired = world.token(|claims| claims["exp"] = json!(YEAR_2020));
    for token in [&unadmitted, &expired] {
        let refused = world.rpc_bearer(token, "ListTasks", json!({}));
        assert_eq!(
            refused.status,
            401,
            "{}",
            String::from_utf8_lossy(&refused.body)
        );
    }
    world.call(
        Some(&world.acme),
        &rpc_post(ALIAS, Some("1.0"), None, b"not json"),
    );
    // PROVISIONAL contract (pending the operator's ruling on the least-authority native peer
    // turn): a peer's task can never raise Mira's kernel halt, because the peer's Mira has no
    // scalar port. A peer's SEVERE send therefore COMPLETES with a diagnosis and raises nothing.
    // Run first, so the listing below cannot be confused with the operator's halt.
    let severe_peer = world.send(&world.acme, "c-4", SEVERE);
    world.await_state(&world.acme, &severe_peer, "TASK_STATE_COMPLETED");
    let peer_answer = world.rpc(&world.acme, "GetTask", json!({ "id": severe_peer }));
    assert_ne!(
        peer_answer["result"]["status"]["message"]["parts"][0]["text"], "halted",
        "a peer task never halts Mira: {peer_answer}"
    );
    let diagnosis = peer_answer["result"]["artifacts"][0]["parts"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("a diagnosis artifact: {peer_answer}"));
    assert!(diagnosis.contains("ledger-sync"), "{diagnosis}");
    let halt_rows = |host: &Host| -> Vec<String> {
        let listed = host.ctl(&["halt", "list", "--spirit", "mira"]);
        String::from_utf8_lossy(&listed.stdout)
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter_map(|row| row["halt_id"].as_str().map(str::to_owned))
            .collect()
    };
    assert!(
        halt_rows(&world.host).is_empty(),
        "a peer's severe send left a pending halt for Mira"
    );
    // The halting task is the OPERATOR's, through the door: the same path as the AC2 d ask.
    let (code, halted) = world.host.ask_waited(SEVERE);
    assert_eq!(code, Some(1), "{halted}\n{}", world.host.stderr());
    assert_eq!(halted["state"], "halted", "{halted}");
    world.rpc(&world.acme, "ListTasks", json!({}));
    // The halt id the operator sees at the door.
    let ids = halt_rows(&world.host);
    assert_eq!(ids.len(), 1, "the operator's one halt: {ids:?}");
    let halt_id = ids[0].clone();
    assert_eq!(halted["halt"]["halt_id"], json!(halt_id), "{halted}");
    assert_eq!(halt_id.len(), 26, "a ULID halt id: {halt_id}");

    // Canaries that must never leave on the wire (cards, bodies, errors, headers): the Spirit
    // id (the alias differs), the halt id, and the real path of the Nash manifest (the Mira
    // manifest path is the planted one `assert_clean` scans). Catches a card, a status message
    // or an error that names the Spirit, the halt or a file of the Host.
    let nash_manifest = workspace_root()
        .canonicalize()
        .unwrap()
        .join("spirits/nash/manifest.toml")
        .display()
        .to_string();
    let wire_canaries = [
        ("the Spirit id", "mira".to_owned()),
        ("a manifest path", nash_manifest),
        ("the halt id", halt_id),
    ];
    for response in world.seen.borrow().iter() {
        for (label, needle) in &wire_canaries {
            assert!(
                !response.contains(needle.as_str()),
                "{label} leaked into a response: {response}"
            );
        }
    }
    // The planted canaries (region, manifest path, SSO assertion, door bearer, every bearer
    // this world minted) on the wire, on stderr and in every Transparency Log row. The bearer
    // of this test is among them (else the scan would prove nothing about it).
    assert!(world.tokens.borrow().contains(&bearer));
    world.assert_clean();
    // One rupture row for the one denial of an admitted peer; the refusals above wrote none.
    assert_eq!(world.ruptures(), 1);
}
