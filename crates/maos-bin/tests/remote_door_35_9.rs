//! Story 35.9 (S6; AC9-12, 14-17, 19, 20, 22, 25; hole 2's witness) — the remote operator door
//! through the listener `maos serve` builds from `[host.remote_door]`.
//!
//! Real pieces: a real `maos serve` Host over a scratch home (Nash standing in the cast), the
//! real `OperatorDoor` with a real Cedar policy file, the real SSO verifier over a static ES256
//! key set generated NOW, and a real rustls client that trusts exactly the scratch certificate.
//! Scripted pieces: none. The Host's own audit store is read back read-only, by capability and
//! actor, never by response text alone.
//!
//! Every wait is a poll with a bound that fails closed; no fixed sleep decides an outcome.
//!
//! The hole-2 witness named in `docs/controls/failure-modes.toml` is
//! [`a_bearer_and_no_assertion_is_refused_400`]. It fails when the remote face admits a request
//! carrying an `Authorization` header (the shared door bearer travelling off-host).
#![cfg(all(feature = "network", target_os = "linux"))]
#![forbid(unsafe_code)]
#![allow(dead_code, unused_imports)]

#[path = "support/tls_door_35_9.rs"]
mod tls_door;

use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};
use tls_door::{connect, get, roundtrip, status_and_body, try_connect, Identity, BOTH};

const NASH_MANIFEST: &str = "spirits/nash/manifest.toml";
const CASSETTE: &str = "crates/maos-journey-test/cassettes/j-butler/on-idle-halt.json";
const ISSUER: &str = "https://idp.remote-door.example";
const OTHER_ISSUER: &str = "https://idp.other.example";
const AUD: &str = "https://door.remote-door.example/operator";
const FAR: u64 = 4_000_000_000;
const LONG_PAST: u64 = 1_700_000_100;
const READY: Duration = Duration::from_secs(90);
/// The Host's own exit bound after SIGTERM: the audit drain times out at 10 s, so a clean stop is
/// well inside it.
const STOP_BOUND: Duration = Duration::from_secs(8);

// ── identity provider ───────────────────────────────────────────────────────────────────────

fn b64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 2);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(char::from(ALPHABET[(n >> 18 & 63) as usize]));
        out.push(char::from(ALPHABET[(n >> 12 & 63) as usize]));
        if chunk.len() > 1 {
            out.push(char::from(ALPHABET[(n >> 6 & 63) as usize]));
        }
        if chunk.len() > 2 {
            out.push(char::from(ALPHABET[(n & 63) as usize]));
        }
    }
    out
}

/// One ES256 identity provider: a P-256 key generated now.
struct Idp {
    pair: EcdsaKeyPair,
    rng: SystemRandom,
    kid: &'static str,
}

impl Idp {
    fn new(kid: &'static str) -> Self {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
            .expect("generate a P-256 key");
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
            .expect("load the generated key");
        Self { pair, rng, kid }
    }

    fn jwks(&self) -> String {
        let point = self.pair.public_key().as_ref();
        json!({ "keys": [{ "kty": "EC", "crv": "P-256", "kid": self.kid, "alg": "ES256",
                           "use": "sig", "x": b64url(&point[1..33]), "y": b64url(&point[33..65]) }] })
        .to_string()
    }

    fn token_with(&self, issuer: &str, sub: &str, aud: &str, exp: u64) -> String {
        let header = json!({ "alg": "ES256", "typ": "JWT", "kid": self.kid });
        let claims =
            json!({ "iss": issuer, "sub": sub, "aud": aud, "exp": exp, "iat": 1_700_000_000u64 });
        let input = format!(
            "{}.{}",
            b64url(header.to_string().as_bytes()),
            b64url(claims.to_string().as_bytes())
        );
        let signature = self.pair.sign(&self.rng, input.as_bytes()).expect("sign");
        format!("{input}.{}", b64url(signature.as_ref()))
    }

    fn token(&self, sub: &str) -> String {
        self.token_with(ISSUER, sub, AUD, FAR)
    }
}

/// The Cedar actor key of a verified SSO human: what the provisioned policy names.
fn actor_key(subject: &str) -> String {
    use maos_domain::ports::{
        identity_assertion::AuthenticatedPrincipal, OperatorPrincipal, UtcNumericDate,
        VerifiedOperatorValidity,
    };
    let validity = VerifiedOperatorValidity::from_verified_claims(
        ISSUER,
        AUD,
        subject,
        None,
        None,
        UtcNumericDate::from_secs(FAR).expect("date"),
    )
    .expect("validity");
    let verified = AuthenticatedPrincipal {
        subject: subject.into(),
        issuer: ISSUER.into(),
        audience: AUD.into(),
        attributes: HashMap::new(),
        validity: Some(validity),
    };
    OperatorPrincipal::human_sso(&verified, &[])
        .expect("human principal")
        .key()
}

fn permit(subject: &str, action: &str, resource: &str) -> String {
    format!(
        "permit(principal == Operator::Actor::\"{}\", action == Operator::Action::\"{action}\", \
         resource == Operator::Resource::\"{resource}\");\n",
        actor_key(subject)
    )
}

// ── the Host ────────────────────────────────────────────────────────────────────────────────

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("crates/<crate> has a workspace root")
        .to_path_buf()
}

fn maos() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_maos"))
}

fn scratch(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "maos-remote-door-35-9-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("create scratch");
    dir
}

/// A loopback port for a listener the Host binds a moment later. It lies below the kernel's ephemeral range, where no
/// `bind` to port 0 and no outgoing connection can take it meanwhile, and each call starts from an offset of its own.
fn free_port() -> u16 {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let nth = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let seed = (std::process::id() as usize)
        .wrapping_mul(613)
        .wrapping_add(nth.wrapping_mul(7_919));
    (0..4_096)
        .map(|step| 20_480 + ((seed + step) % 12_288) as u16)
        .find(|port| TcpListener::bind(("127.0.0.1", *port)).is_ok())
        .expect("a free loopback port below the ephemeral range")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sso {
    /// Static ES256 key set, issuer and audience: assertions verify.
    Healthy,
    /// SSO is configured (`MAOS_SSO_*` names are set) but the issuer list is missing: it is down.
    Down,
}

struct Spec {
    sso: Sso,
    /// `[host.remote_door.limits]` body, or empty.
    limits: &'static str,
    /// Extra Host-file tables appended after the door's.
    tail: String,
    /// The Cedar policy text provisioned for the operator.
    policy: String,
    /// Whether `[host.remote_door]` is written at all.
    table: bool,
}

impl Spec {
    fn new() -> Self {
        Self {
            sso: Sso::Healthy,
            limits: "",
            tail: String::new(),
            policy: [
                permit("alice", "spirit.pause", "spirit:nash"),
                permit("alice", "spirit.status", "spirit:nash"),
            ]
            .concat(),
            table: true,
        }
    }
}

struct World {
    dir: PathBuf,
    home: PathBuf,
    config: PathBuf,
    stderr: PathBuf,
    identity: Identity,
    idp: Idp,
    door: SocketAddr,
    spec: Spec,
    child: Option<Child>,
}

impl World {
    /// A Host directory with `maos init` run and the Host file written; not yet booted.
    fn new(label: &str, spec: Spec) -> Self {
        let dir = scratch(label);
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let identity = Identity::new();
        identity.write(&dir);
        let idp = Idp::new("remote-door-key");
        let door: SocketAddr = format!("127.0.0.1:{}", free_port()).parse().unwrap();
        let mut world = Self {
            stderr: dir.join("serve.stderr"),
            config: dir.join("host.toml"),
            dir,
            home,
            identity,
            idp,
            door,
            spec,
            child: None,
        };
        let init = world
            .command(maos())
            .arg("init")
            .output()
            .expect("run maos init");
        assert!(
            init.status.success(),
            "init: {}",
            String::from_utf8_lossy(&init.stderr)
        );
        world.write_config();
        world
    }

    fn write_config(&mut self) {
        let nash = workspace_root().join(NASH_MANIFEST);
        let table = if self.spec.table {
            format!(
                "[host.remote_door]\nbind = '{}'\ntls_cert = 'door.pem'\ntls_key = 'door.key'\n{}\n",
                self.door, self.spec.limits
            )
        } else {
            String::new()
        };
        std::fs::write(
            &self.config,
            format!(
                "[host]\ninference_mode = 'replay'\n\n[[host.spirits]]\nmanifest = '{}'\n\n{table}{}",
                nash.display(),
                self.spec.tail
            ),
        )
        .unwrap();
        std::fs::write(self.dir.join("operator.cedar"), &self.spec.policy).unwrap();
    }

    fn command(&self, program: PathBuf) -> Command {
        let mut command = Command::new(program);
        command
            .env("HOME", &self.dir)
            .env("MAOS_HOME", &self.home)
            .env("XDG_DATA_HOME", self.dir.join("xdg"))
            .env("MAOS_NOTIFY_DISABLE", "1")
            .env("MAOS_OPERATOR_POLICY_FILE", self.dir.join("operator.cedar"))
            .env_remove("MAOS_INFERENCE_MODE")
            .env_remove("MAOS_OPERATOR_HTTP_BIND")
            .env_remove("MAOS_OPERATOR_BEARER_TOKEN")
            .env_remove("MAOS_OPERATOR_HTTP_ENDPOINT")
            .env_remove("MAOS_SSO_JWKS")
            .env_remove("MAOS_SSO_ISSUERS")
            .env_remove("MAOS_SSO_AUDIENCE")
            .env_remove("MAOS_SSO_ALGS")
            .env_remove("MAOS_SSO_DISCOVERY_ISSUER")
            .current_dir(workspace_root());
        command
    }

    fn serve_command(&self) -> Command {
        self.verb_command("serve")
    }

    /// `maos <verb> --config <host.toml>` in the environment `serve` runs in.
    fn verb_command(&self, verb: &str) -> Command {
        let mut command = self.command(maos());
        command
            .args([verb, "--config"])
            .arg(&self.config)
            .env("MAOS_REPLAY_CASSETTE", CASSETTE)
            .env("MAOS_SSO_JWKS", self.idp.jwks())
            .env("MAOS_SSO_AUDIENCE", AUD)
            .env("MAOS_SSO_ALGS", "ES256");
        if self.spec.sso == Sso::Healthy {
            command.env("MAOS_SSO_ISSUERS", ISSUER);
        }
        command
    }

    /// Boot `maos serve` and wait for `ready` in its stderr (or for it to exit).
    fn boot_until(&mut self, ready: &str) {
        let stderr = std::fs::File::create(&self.stderr).unwrap();
        let child = self
            .serve_command()
            .stdout(Stdio::null())
            .stderr(stderr)
            .spawn()
            .expect("spawn maos serve");
        self.child = Some(child);
        let until = Instant::now() + READY;
        while Instant::now() < until {
            if self.stderr_text().contains(ready) {
                return;
            }
            if let Some(status) = self.child.as_mut().unwrap().try_wait().unwrap() {
                panic!("maos serve exited early ({status}): {}", self.stderr_text());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("never saw {ready:?}: {}", self.stderr_text());
    }

    /// Boot with the remote door and wait until it is serving.
    fn boot(&mut self) {
        self.boot_until("remote operator door serving on");
    }

    fn stderr_text(&self) -> String {
        std::fs::read_to_string(&self.stderr).unwrap_or_default()
    }

    /// Keep the door's port taken while a Host that must refuse its boot runs. A Host that binds before it refuses
    /// then fails on the port instead, with another message. Probing the port afterwards cannot tell this Host from
    /// a parallel test that was given the same free port.
    fn hold_door(&self) -> Option<TcpListener> {
        TcpListener::bind(self.door).ok()
    }

    /// Run `maos serve` to its exit (a refused boot): the status and the stderr.
    fn serve_to_exit(&self) -> (ExitStatus, String) {
        let out = self
            .serve_command()
            .stdout(Stdio::null())
            .output()
            .expect("run maos serve");
        (
            out.status,
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    fn pid(&self) -> u32 {
        self.child.as_ref().expect("a running host").id()
    }

    /// SIGTERM, then the status and how long the Host took to exit.
    fn stop(&mut self) -> (ExitStatus, Duration) {
        let mut child = self.child.take().expect("a running host");
        Command::new("kill")
            .args(["-TERM", &child.id().to_string()])
            .status()
            .unwrap();
        let started = Instant::now();
        let until = started + Duration::from_secs(30);
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                return (status, started.elapsed());
            }
            if Instant::now() > until {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the Host did not stop on SIGTERM: {}", self.stderr_text());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    // ── the remote face, through a real rustls client ──

    fn tls(&self) -> tls_door::Tls {
        connect(self.door, &self.identity)
    }

    /// One request on a fresh TLS connection: `(status, body, raw reply)`.
    fn remote(&self, method: &str, path: &str, headers: &[String]) -> (u16, String, String) {
        let mut tls = self.tls();
        let raw = roundtrip(&mut tls, &request(method, path, headers));
        let (status, body) = status_and_body(&raw);
        (status, body, raw)
    }

    fn assertion(token: &str) -> String {
        format!("X-Maos-Operator-Assertion: {token}")
    }

    // ── the loopback door beside it ──

    fn control(&self) -> (SocketAddr, String) {
        let text = std::fs::read_to_string(self.home.join("control.json")).expect("control.json");
        let json: Value = serde_json::from_str(&text).unwrap();
        let endpoint = json["endpoint"]
            .as_str()
            .unwrap()
            .trim_start_matches("tcp://");
        (
            endpoint.parse().unwrap(),
            json["token"].as_str().unwrap().to_owned(),
        )
    }

    fn loopback(&self, method: &str, path: &str, headers: &[String]) -> (u16, String, String) {
        let (addr, _) = self.control();
        let mut tcp = TcpStream::connect(addr).expect("loopback door");
        tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        tcp.write_all(&request(method, path, headers)).unwrap();
        let mut bytes = Vec::new();
        let _ = tcp.read_to_end(&mut bytes);
        let raw = String::from_utf8_lossy(&bytes).into_owned();
        let (status, body) = status_and_body(&raw);
        (status, body, raw)
    }

    // ── the audit store, read-only ──

    fn db(&self) -> rusqlite::Connection {
        let mut found = Vec::new();
        find_named(&self.home, "transparency.sqlite", &mut found);
        let path = found
            .first()
            .expect("the Host's audit store exists")
            .clone();
        let conn = rusqlite::Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .expect("the audit store opens read-only");
        conn.busy_timeout(Duration::from_secs(5)).unwrap();
        conn
    }

    /// Operator decision rows as `(actor, capability, allowed)`, oldest first.
    fn decisions(&self) -> Vec<(String, String, bool)> {
        let db = self.db();
        let mut statement = db
            .prepare(
                "SELECT actor, capability, decision FROM approval_decision_log \
                 WHERE intent LIKE 'operator.%' ORDER BY decision_id",
            )
            .unwrap();
        statement
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get::<_, i64>(2)? != 0))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn operator_rows(&self) -> i64 {
        self.db()
            .query_row(
                "SELECT (SELECT count(*) FROM approval_decision_log) + \
                 (SELECT count(*) FROM transparency_log WHERE intent LIKE 'operator.%')",
                [],
                |row| row.get(0),
            )
            .unwrap()
    }

    /// The TCP ports this Host's process listens on.
    fn listening_ports(&self) -> Vec<u16> {
        listening_ports(self.pid())
    }
}

impl Drop for World {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn find_named(dir: &Path, name: &str, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            find_named(&path, name, found);
        } else if path.file_name().is_some_and(|n| n == name) {
            found.push(path);
        }
    }
}

/// `(inode, port)` of every LISTEN socket in `/proc/net/tcp{,6}`.
fn listen_table() -> HashMap<u64, u16> {
    let mut table = HashMap::new();
    for file in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        for line in text.lines().skip(1) {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() > 9 && fields[3] == "0A" {
                let port = fields[1]
                    .rsplit(':')
                    .next()
                    .and_then(|p| u16::from_str_radix(p, 16).ok());
                if let (Some(port), Ok(inode)) = (port, fields[9].parse::<u64>()) {
                    table.insert(inode, port);
                }
            }
        }
    }
    table
}

fn listening_ports(pid: u32) -> Vec<u16> {
    let table = listen_table();
    let mut ports: Vec<u16> = std::fs::read_dir(format!("/proc/{pid}/fd"))
        .map(|dir| {
            dir.flatten()
                .filter_map(|fd| std::fs::read_link(fd.path()).ok())
                .filter_map(|link| {
                    let text = link.to_string_lossy().into_owned();
                    let inode = text.strip_prefix("socket:[")?.strip_suffix(']')?;
                    table.get(&inode.parse::<u64>().ok()?).copied()
                })
                .collect()
        })
        .unwrap_or_default();
    ports.sort_unstable();
    ports.dedup();
    ports
}

fn request(method: &str, path: &str, headers: &[String]) -> Vec<u8> {
    let mut text = format!("{method} {path} HTTP/1.1\r\nHost: door\r\nContent-Length: 0\r\n");
    for header in headers {
        text.push_str(header);
        text.push_str("\r\n");
    }
    text.push_str("\r\n");
    text.into_bytes()
}

fn header_of(raw: &str, name: &str) -> Option<String> {
    let head = raw.split_once("\r\n\r\n").map_or(raw, |(head, _)| head);
    head.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name)
            .then(|| value.trim().to_owned())
    })
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// The hole-2 witness and the credential rules (AC14-17)
// ═════════════════════════════════════════════════════════════════════════════════════════════

/// **Hole 2's witness (AC14, R2-13).** The shared door bearer, with or without an assertion, in
/// any spelling and any number of copies, is refused 400 `operator_bearer_offhost` at the remote
/// face: no verifier is consulted, no route runs, nothing is decided. The real bearer from
/// `control.json` is the one tried, so the refusal is about where it travelled, not what it was.
///
/// **Plant (one site):** `crates/maos-control/src/lib.rs`, `read_head`'s `RemoteAssertion` branch:
/// let a request with an `Authorization` header and no assertion through to the bearer path. Red:
/// this test and `remote_face_35_9::any_authorization_header_is_400_before_a_verifier_is_consulted`.
#[cfg(feature = "online-adapters")]
#[test]
fn a_bearer_and_no_assertion_is_refused_400() {
    let mut world = World::new("bearer", Spec::new());
    world.boot();
    let (_, bearer) = world.control();
    let valid = World::assertion(&world.idp.token("alice"));
    let before = world.operator_rows();
    let auth = format!("Authorization: Bearer {bearer}");
    let cases: Vec<Vec<String>> = vec![
        vec![auth.clone()],
        vec![auth.clone(), valid.clone()],
        vec![format!("authorization: Bearer {bearer}")],
        vec![format!("AUTHORIZATION: Bearer {bearer}"), valid.clone()],
        vec![auth.clone(), auth.clone()],
        vec!["Authorization: Bearer not-the-bearer".to_owned()],
        vec!["Authorization: ".to_owned()],
        vec![
            "Authorization: Basic dXNlcjpwYXNz".to_owned(),
            valid.clone(),
        ],
    ];
    for headers in cases {
        for (method, path) in [("GET", "/v1/daemon"), ("POST", "/v1/spirits/nash/pause")] {
            let (status, body, raw) = world.remote(method, path, &headers);
            assert_eq!(status, 400, "{method} {path} {headers:?}: {raw}");
            assert!(
                body.contains("operator_bearer_offhost"),
                "{headers:?}: {body}"
            );
            assert!(!raw.contains(&bearer), "the bearer is never echoed: {raw}");
        }
    }
    assert_eq!(
        world.operator_rows(),
        before,
        "no decision, no command, no row"
    );
    assert_eq!(
        world.loopback("GET", "/v1/daemon", &[auth, valid]).0,
        200,
        "the same Host's loopback door still takes its bearer with an assertion"
    );
    let line = world.stderr_text();
    assert!(
        line.contains("remote door refusals") && line.contains("refused_bearer="),
        "the refusal is a counter and a stderr line: {line}"
    );
}

#[cfg(feature = "online-adapters")]
#[test]
fn a_missing_assertion_is_401_required_and_a_bad_one_is_401_unauthorized() {
    let mut world = World::new("credentials", Spec::new());
    world.boot();
    let before = world.operator_rows();

    let (status, body, _) = world.remote("GET", "/v1/daemon", &[]);
    assert_eq!(status, 401, "{body}");
    assert!(body.contains("operator_assertion_required"), "{body}");

    let rogue = Idp::new("remote-door-key"); // same kid, a key nobody trusts
    let good = world.idp.token("alice");
    let bad: Vec<(&str, String)> = vec![
        ("signature of an untrusted key", rogue.token("alice")),
        (
            "expired",
            world.idp.token_with(ISSUER, "alice", AUD, LONG_PAST),
        ),
        (
            "wrong audience",
            world.idp.token_with(ISSUER, "alice", "elsewhere", FAR),
        ),
        (
            "wrong issuer",
            world.idp.token_with(OTHER_ISSUER, "alice", AUD, FAR),
        ),
        ("unparsable", "not-a-jwt".to_owned()),
        ("truncated", good[..good.len() - 8].to_owned()),
    ];
    for (what, token) in bad {
        let (status, body, raw) = world.remote(
            "POST",
            "/v1/spirits/nash/pause",
            &[World::assertion(&token)],
        );
        assert_eq!(status, 401, "{what}: {raw}");
        assert!(body.contains("unauthorized"), "{what}: {body}");
        assert!(!body.contains("alice"), "{what}: no identity in a refusal");
    }
    // A repeated assertion header is refused even when each copy is valid.
    let (status, _, raw) = world.remote(
        "GET",
        "/v1/daemon",
        &[World::assertion(&good), World::assertion(&good)],
    );
    assert_eq!(status, 401, "{raw}");

    assert_eq!(
        world.operator_rows(),
        before,
        "an unauthenticated flood writes no row"
    );
    assert!(
        world
            .decisions()
            .iter()
            .all(|(_, capability, _)| capability != "spirit.pause"),
        "no refused request reached a route"
    );
    let line = world.stderr_text();
    assert!(
        line.contains("refused_unauthenticated="),
        "counter and rate-limited line: {line}"
    );
}

#[cfg(feature = "online-adapters")]
#[test]
fn a_verifier_that_is_configured_but_down_binds_and_answers_503() {
    let mut spec = Spec::new();
    spec.sso = Sso::Down;
    let mut world = World::new("sso-down", spec);
    world.boot();
    let before = world.operator_rows();
    let token = world.idp.token("alice");
    for (method, path) in [("GET", "/v1/daemon"), ("POST", "/v1/spirits/nash/pause")] {
        let (status, body, raw) = world.remote(method, path, &[World::assertion(&token)]);
        assert_eq!(status, 503, "{method} {path}: {raw}");
        assert!(body.contains("operator_unavailable"), "{body}");
    }
    assert_eq!(
        world.remote("GET", "/v1/daemon", &[]).0,
        401,
        "no assertion is still refused before the verifier is asked"
    );
    assert_eq!(world.operator_rows(), before, "no route ran");
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// Cedar on the asserted principal (AC19)
// ═════════════════════════════════════════════════════════════════════════════════════════════

#[cfg(feature = "online-adapters")]
#[test]
fn a_valid_assertion_gets_the_same_cedar_decision_on_its_principal() {
    let mut world = World::new("cedar", Spec::new());
    world.boot();
    let alice = World::assertion(&world.idp.token("alice"));
    let bob = World::assertion(&world.idp.token("bob"));

    // Permitted verb: runs, and the reply names the principal.
    let (status, body, raw) = world.remote("POST", "/v1/spirits/nash/pause", &[alice.clone()]);
    assert_eq!(status, 200, "{raw}");
    let label = header_of(&raw, "X-Maos-Operator").expect("the reply names the operator");
    assert!(label.contains("alice"), "{label}");
    assert!(!label.contains("single-bearer"), "{label}");
    let (_, status_body, _) = world.remote("GET", "/v1/spirits/nash", &[alice.clone()]);
    assert!(
        status_body.to_ascii_lowercase().contains("paus"),
        "the permitted verb took effect: {status_body} (pause reply: {body})"
    );

    // A verb Cedar does not permit for the same principal: 403, a decision row, no effect.
    let (status, body, raw) = world.remote("POST", "/v1/spirits/nash/resume", &[alice.clone()]);
    assert_eq!(status, 403, "{raw}");
    assert!(body.contains("operator_forbidden"), "{body}");
    // Another verified principal with no permit at all.
    let (status, body, _) = world.remote("POST", "/v1/spirits/nash/pause", &[bob.clone()]);
    assert_eq!(status, 403, "{body}");

    let rows = world.decisions();
    let alice_key = actor_key("alice");
    let bob_key = actor_key("bob");
    assert!(
        rows.contains(&(alice_key.clone(), "spirit.pause".to_owned(), true)),
        "the permitted decision is journaled on the asserted principal: {rows:?}"
    );
    assert!(
        rows.contains(&(alice_key, "spirit.resume".to_owned(), false)),
        "the denial is journaled: {rows:?}"
    );
    assert!(
        rows.contains(&(bob_key, "spirit.pause".to_owned(), false)),
        "the other principal's denial is journaled: {rows:?}"
    );
    assert!(
        rows.iter()
            .all(|(actor, _, _)| !actor.contains("single-bearer")),
        "no remote request is the shared-bearer principal: {rows:?}"
    );
    let (_, still_paused, _) = world.remote("GET", "/v1/spirits/nash", &[alice]);
    assert!(
        still_paused.to_ascii_lowercase().contains("paus"),
        "a denied resume had no effect: {still_paused}"
    );
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// Transport rules: plaintext, cap, deadlines (AC9-12)
// ═════════════════════════════════════════════════════════════════════════════════════════════

#[cfg(feature = "online-adapters")]
#[test]
fn a_plaintext_request_never_reaches_a_route_and_submits_nothing() {
    let mut world = World::new("plaintext", Spec::new());
    world.boot();
    let alice = World::assertion(&world.idp.token("alice"));
    let before = world.operator_rows();

    let mut tcp = TcpStream::connect(world.door).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    tcp.write_all(&request("POST", "/v1/spirits/nash/pause", &[alice.clone()]))
        .unwrap();
    let mut bytes = Vec::new();
    let _ = tcp.read_to_end(&mut bytes);
    assert!(
        !String::from_utf8_lossy(&bytes).contains("HTTP/1.1"),
        "no HTTP response is written to a plaintext client: {bytes:?}"
    );
    assert_eq!(
        world.operator_rows(),
        before,
        "nothing was decided or submitted"
    );
    let (status, body, _) = world.remote("GET", "/v1/spirits/nash", &[alice]);
    assert_eq!(status, 200, "{body}");
    assert!(
        !body.to_ascii_lowercase().contains("paus"),
        "the plaintext pause never ran: {body}"
    );
    assert!(
        world.stderr_text().contains("handshake_failed="),
        "a failed handshake is a counter: {}",
        world.stderr_text()
    );
}

#[cfg(feature = "online-adapters")]
#[test]
fn the_cap_closes_an_extra_connection_before_the_handshake_and_a_drop_frees_the_slot() {
    let mut spec = Spec::new();
    spec.limits = "[host.remote_door.limits]\nconnections = 2\nrequest_secs = 30\n";
    let mut world = World::new("cap", spec);
    world.boot();
    let alice = World::assertion(&world.idp.token("alice"));

    let held_a = world.tls();
    let held_b = world.tls();
    // The third is accepted by the kernel and closed by the Host before any handshake work.
    let extra = try_connect(world.door, world.identity.client_config(BOTH));
    assert!(
        extra.is_err(),
        "an over-cap connection never completes a handshake"
    );

    drop(held_a);
    let until = Instant::now() + Duration::from_secs(10);
    let mut served = None;
    while Instant::now() < until {
        if let Ok(mut tls) = try_connect(world.door, world.identity.client_config(BOTH)) {
            let raw = roundtrip(&mut tls, &request("GET", "/v1/daemon", &[alice.clone()]));
            served = Some(status_and_body(&raw).0);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        served,
        Some(200),
        "after a drop the next connection is served"
    );
    drop(held_b);
    assert!(
        world.stderr_text().contains("over_cap="),
        "{}",
        world.stderr_text()
    );
}

#[cfg(feature = "online-adapters")]
#[test]
fn a_stalled_handshake_is_dropped_at_the_deadline_while_a_second_client_is_served() {
    let mut spec = Spec::new();
    spec.limits = "[host.remote_door.limits]\nconnections = 2\nhandshake_secs = 1\n";
    let mut world = World::new("handshake", spec);
    world.boot();
    let alice = World::assertion(&world.idp.token("alice"));

    let mut stalled = TcpStream::connect(world.door).unwrap();
    stalled
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let started = Instant::now();
    // Meanwhile a second client completes handshake and request without waiting for the first.
    let (status, _, _) = world.remote("GET", "/v1/daemon", &[alice.clone()]);
    assert_eq!(status, 200);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "the second client did not wait for the stalled one"
    );
    // The stalled connection is closed by the Host at `handshake_secs`.
    let mut byte = [0u8; 1];
    let end = stalled.read(&mut byte);
    assert!(
        matches!(end, Ok(0))
            || end
                .as_ref()
                .is_err_and(|e| e.kind() != std::io::ErrorKind::WouldBlock),
        "the stalled handshake was dropped: {end:?}"
    );
    assert!(
        started.elapsed() >= Duration::from_millis(900),
        "not before the deadline"
    );
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "within a bounded time"
    );
    // Its slot is free again: both slots serve. The Host closes a socket before it releases the permit, so a
    // reconnect right after that close, or after an answered request, can still be refused as over-cap.
    let until = Instant::now() + Duration::from_secs(5);
    let reconnect = || loop {
        match try_connect(world.door, world.identity.client_config(BOTH)) {
            Ok(tls) => break tls,
            Err(error) => assert!(Instant::now() < until, "a freed slot serves: {error}"),
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let both = (reconnect(), reconnect());
    drop(both);
    assert!(
        world.stderr_text().contains("handshake_timeout="),
        "{}",
        world.stderr_text()
    );
}

#[cfg(feature = "online-adapters")]
#[test]
fn an_idle_and_a_slow_drip_request_are_dropped_at_the_request_deadline_and_the_next_request_succeeds(
) {
    let mut spec = Spec::new();
    spec.limits = "[host.remote_door.limits]\nconnections = 4\nrequest_secs = 2\n";
    let mut world = World::new("deadline", spec);
    world.boot();
    let alice = World::assertion(&world.idp.token("alice"));
    let before = world.operator_rows();

    // Idle after the handshake: the Host ends the connection at `request_secs`.
    let mut idle = world.tls();
    let started = Instant::now();
    let mut sink = Vec::new();
    let _ = idle.read_to_end(&mut sink);
    let waited = started.elapsed();
    assert!(
        waited >= Duration::from_millis(1500),
        "not before the deadline: {waited:?}"
    );
    assert!(
        waited < Duration::from_secs(8),
        "dropped at the deadline: {waited:?}"
    );
    let text = String::from_utf8_lossy(&sink);
    assert!(
        text.is_empty() || text.starts_with("HTTP/1.1 408"),
        "the idle connection is answered 408 or closed, never routed: {text}"
    );

    // Slow drip: one byte per read, each well inside any per-read timeout, never completing the
    // head. The deadline is one absolute bound over the whole request.
    let mut drip = world.tls();
    let started = Instant::now();
    let head = b"POST /v1/spirits/nash/pause HTTP/1.1\r\nHost: door\r\nX-Pad: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let mut cut = false;
    for byte in head {
        if drip
            .write_all(&[*byte])
            .and_then(|()| drip.flush())
            .is_err()
        {
            cut = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        if started.elapsed() > Duration::from_secs(10) {
            break;
        }
    }
    if !cut {
        let mut sink = Vec::new();
        let _ = drip.read_to_end(&mut sink);
        cut = true;
    }
    assert!(cut);
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "a slow-drip client was cut at the deadline, not allowed to trickle on: {:?}",
        started.elapsed()
    );
    assert_eq!(world.operator_rows(), before, "no route ran for either");

    let (status, body, _) = world.remote("GET", "/v1/daemon", &[alice]);
    assert_eq!(status, 200, "the next valid request succeeds: {body}");
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// Boot: absent table, refusals, order, the loopback door beside it, shutdown (AC2, 4, 21, 22)
// ═════════════════════════════════════════════════════════════════════════════════════════════

#[cfg(feature = "online-adapters")]
#[test]
fn an_absent_table_binds_nothing_and_a_present_one_binds_exactly_its_address() {
    let mut spec = Spec::new();
    spec.table = false;
    let mut world = World::new("absent", spec);
    world.boot_until("entering continuous serving loop");
    let (loopback, _) = world.control();
    let ports = world.listening_ports();
    assert!(
        ports.contains(&loopback.port()) && !ports.contains(&world.door.port()),
        "an absent table opens no off-host socket: {ports:?}"
    );
    assert!(!world.stderr_text().contains("remote operator door"));
    world.stop();

    let mut world = World::new("present", Spec::new());
    world.boot();
    let ports = world.listening_ports();
    assert!(
        ports.contains(&world.door.port()),
        "the table's address: {ports:?}"
    );
    let (loopback, _) = world.control();
    assert!(
        ports.contains(&loopback.port()),
        "the loopback door too: {ports:?}"
    );
}

#[cfg(feature = "online-adapters")]
#[test]
fn the_loopback_door_is_unchanged_beside_the_remote_one() {
    let mut world = World::new("loopback", Spec::new());
    world.boot();
    let (_, bearer) = world.control();
    let alice = World::assertion(&world.idp.token("alice"));
    let with = |token: &str| format!("Authorization: Bearer {token}");

    // The loopback door keeps its bearer rule: wrong or no bearer is 401 before anything else.
    assert_eq!(world.loopback("GET", "/v1/daemon", &[alice.clone()]).0, 401);
    assert_eq!(
        world
            .loopback(
                "GET",
                "/v1/daemon",
                &[with("not-the-bearer"), alice.clone()]
            )
            .0,
        401
    );
    // With SSO configured it takes the bearer AND one valid assertion, on loopback only.
    let (status, _, raw) = world.loopback("GET", "/v1/daemon", &[with(&bearer), alice.clone()]);
    assert_eq!(status, 200, "{raw}");
    assert_eq!(
        world.loopback("GET", "/v1/daemon", &[with(&bearer)]).0,
        401,
        "SSO on: a bearer alone is no credential on loopback either"
    );
    // The same request shape at the remote face is refused by where it came from.
    assert_eq!(
        world
            .remote("GET", "/v1/daemon", &[with(&bearer), alice.clone()])
            .0,
        400
    );
    assert_eq!(world.remote("GET", "/v1/daemon", &[alice]).0, 200);
}

#[cfg(feature = "online-adapters")]
#[test]
fn sigterm_stops_the_door_and_the_host_exits_clean_inside_the_drain_bound() {
    let mut world = World::new("sigterm", Spec::new());
    world.boot();
    let alice = World::assertion(&world.idp.token("alice"));
    assert_eq!(world.remote("GET", "/v1/daemon", &[alice]).0, 200);
    // A connection that is mid-request when the signal lands must not hold the exit.
    let mut open = world.tls();
    open.write_all(b"GET /v1/daemon HTTP/1.1\r\nHost: door\r\n")
        .unwrap();
    open.flush().unwrap();

    let addr = world.door;
    let (status, took) = world.stop();
    assert!(status.success(), "a clean exit: {status}");
    assert!(took < STOP_BOUND, "stopped in {took:?}");
    let stderr = std::fs::read_to_string(world_stderr_path(&world)).unwrap();
    assert!(!stderr.contains("drain timed out"), "{stderr}");
    assert!(
        TcpStream::connect_timeout(&addr, Duration::from_secs(1)).is_err(),
        "the remote door's port is closed after the Host exits"
    );
    drop(open);
}

fn world_stderr_path(world: &World) -> PathBuf {
    world.stderr.clone()
}

#[cfg(feature = "online-adapters")]
#[test]
fn the_table_without_sso_refuses_the_boot_exit_78_before_any_store() {
    let mut spec = Spec::new();
    spec.sso = Sso::Healthy;
    let world = World::new("no-sso", spec);
    let _held = world.hold_door();
    let mut command = world.serve_command();
    for name in [
        "MAOS_SSO_JWKS",
        "MAOS_SSO_ISSUERS",
        "MAOS_SSO_AUDIENCE",
        "MAOS_SSO_ALGS",
    ] {
        command.env_remove(name);
    }
    let out = command.stdout(Stdio::null()).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{stderr}");
    assert!(stderr.contains("host_config_remote_door_sso"), "{stderr}");
    assert!(
        !stderr.contains("remote operator door serving"),
        "nothing bound: {stderr}"
    );
}

#[cfg(feature = "online-adapters")]
#[test]
fn a_refused_operator_admission_exits_78_and_binds_no_remote_socket() {
    let mut spec = Spec::new();
    spec.policy = "this is not a cedar policy".to_owned();
    let world = World::new("bad-policy", spec);
    let _held = world.hold_door();
    let (status, stderr) = world.serve_to_exit();
    assert_eq!(status.code(), Some(78), "{stderr}");
    assert!(stderr.contains("not a valid Cedar policy set"), "{stderr}");
    assert!(
        !stderr.contains("remote operator door serving"),
        "the door binds only after the admission is installed: {stderr}"
    );
}

#[cfg(feature = "online-adapters")]
#[test]
fn a_malformed_table_refuses_the_boot_through_the_binary() {
    let mut spec = Spec::new();
    spec.limits = "[host.remote_door.limits]\nconnections = 0\n";
    let world = World::new("malformed", spec);
    let (status, stderr) = world.serve_to_exit();
    assert_eq!(status.code(), Some(78), "{stderr}");
    assert!(stderr.contains("host_config_remote_door"), "{stderr}");
    assert!(!stderr.contains("remote operator door serving"), "{stderr}");
}

#[cfg(feature = "online-adapters")]
#[test]
fn equal_audiences_refuse_the_boot_exit_78_before_either_listener_binds() {
    // The A2A listener's explicit audience equals the door's `sso_audience`, a trailing `/`
    // ignored: the registry refuses with the A2A code and neither face binds (both ports are held).
    let a2a_held = TcpListener::bind("127.0.0.1:0").unwrap();
    let a2a_port = a2a_held.local_addr().unwrap().port();
    let tail = format!(
        "\n[host.a2a]\nbind = '127.0.0.1:{a2a_port}'\npublic_url = 'https://127.0.0.1:{a2a_port}'\n\
         tls_cert = 'door.pem'\ntls_key = 'door.key'\naudience = '{AUD}/'\n\n\
         [[host.a2a.expose]]\nspirit = 'nash'\nalias = 'nash'\n\n\
         [[host.a2a.peer]]\nname = 'partner'\ncert_fingerprint = 'sha256:{}'\n\
         intents = {{ nash = ['a2a-task:send'] }}\n",
        "0".repeat(64)
    );
    let mut spec = Spec::new();
    spec.tail = tail;
    let world = World::new("audience", spec);
    let _held = world.hold_door();
    let (status, stderr) = world.serve_to_exit();
    assert_eq!(status.code(), Some(78), "{stderr}");
    assert!(stderr.contains("host_config_a2a"), "{stderr}");
    assert!(
        stderr.contains("audience equals the operator door's SSO audience"),
        "refused by the audience registry, not by the table's own admission: {stderr}"
    );
    assert!(!stderr.contains("remote operator door serving"), "{stderr}");
    assert!(!stderr.contains("A2A v1.0 listener serving"), "{stderr}");
}

/// The upgrade report runs the check boot runs (`tls_listener::claim_face_audiences`): the same
/// Host file that exits 78 `host_config_a2a` under `serve` is a failure with that code in the
/// report, and the report's fix names the way out.
#[cfg(feature = "online-adapters")]
#[test]
fn the_upgrade_report_refuses_equal_audiences_as_boot_does() {
    let a2a_port = free_port();
    let tail = format!(
        "\n[host.a2a]\nbind = '127.0.0.1:{a2a_port}'\npublic_url = 'https://127.0.0.1:{a2a_port}'\n\
         tls_cert = 'door.pem'\ntls_key = 'door.key'\naudience = '{AUD}/'\n\n\
         [[host.a2a.expose]]\nspirit = 'nash'\nalias = 'nash'\n\n\
         [[host.a2a.peer]]\nname = 'partner'\ncert_fingerprint = 'sha256:{}'\n\
         intents = {{ nash = ['a2a-task:send'] }}\n",
        "0".repeat(64)
    );
    let mut spec = Spec::new();
    spec.tail = tail;
    let world = World::new("audience-report", spec);
    let report = world
        .verb_command("preflight")
        .arg("--upgrade")
        .output()
        .expect("maos preflight --upgrade");
    let doc: serde_json::Value = serde_json::from_slice(&report.stdout).unwrap_or_else(|error| {
        panic!(
            "no document ({error}): {}",
            String::from_utf8_lossy(&report.stderr)
        )
    });
    let finding = doc["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|finding| finding["code"] == "host_config_a2a")
        .unwrap_or_else(|| panic!("no host_config_a2a finding: {}", doc["findings"]));
    assert_eq!(finding["severity"], "failure");
    assert!(
        finding["fix"]
            .as_str()
            .unwrap()
            .contains("audience equals the operator door's SSO audience"),
        "{finding}"
    );
    assert_eq!(report.status.code(), Some(1));
    let (status, stderr) = world.serve_to_exit();
    assert_eq!(status.code(), Some(78), "{stderr}");
    assert!(stderr.contains("host_config_a2a"), "{stderr}");
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// The serving loop ends with the door (AC22, Q6) and the build matrix (AC5)
// ═════════════════════════════════════════════════════════════════════════════════════════════

/// The root's select arm is `server.exited()`; this drives that very future over an injected
/// accept function that fails fatally, in the select's shape. A listening socket cannot be made
/// to fail on demand in safe Rust (Q6), so the wiring of the arm itself is the one thing this
/// does not execute.
#[cfg(feature = "online-adapters")]
#[tokio::test]
async fn an_accept_loop_that_ends_on_its_own_ends_the_serving_loop() {
    use maos_bin::host_remote_door::RemoteDoorLimits;
    use maos_bin::tls_listener::{door_server_config, load_pem, SyncDriver};
    let dir = scratch("select");
    let identity = Identity::new();
    let (cert, key) = identity.write(&dir);
    let (chain, key) = load_pem(&cert, &key).unwrap();
    let tls = door_server_config(chain, key).unwrap();
    let mut calls = 0;
    let server = SyncDriver::start_with_acceptor(
        tls,
        "127.0.0.1:1".parse().unwrap(),
        RemoteDoorLimits::default(),
        std::sync::Arc::new(|_, _| {}),
        Box::new(move || {
            calls += 1;
            if calls < 3 {
                Err(std::io::Error::from(std::io::ErrorKind::WouldBlock))
            } else {
                Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
            }
        }),
    );
    let reason: &str = tokio::select! {
        () = tokio::time::sleep(Duration::from_secs(10)) => "the serving loop kept serving",
        () = server.exited() => "remote-door-exited",
    };
    assert_eq!(reason, "remote-door-exited");
    let _ = std::fs::remove_dir_all(dir);
}

/// AC5: a build without online adapters refuses the table at load, before any store, exit 78.
#[cfg(not(feature = "online-adapters"))]
#[test]
fn a_build_without_online_adapters_refuses_the_table_remote_door_unsupported_build() {
    let world = World::new("unsupported", Spec::new());
    let (status, stderr) = world.serve_to_exit();
    assert_eq!(status.code(), Some(78), "{stderr}");
    assert!(stderr.contains("remote_door_unsupported_build"), "{stderr}");
}
