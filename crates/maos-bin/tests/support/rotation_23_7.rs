//! Story 23-7 — hermetic production-path fixtures for W1–W4 and the own-leaf legs.
//!
//! Every host here is a REAL `maos` child in `MAOS_ONE_SHOT=cohort-a2a-daemon` mode with its
//! own `HOME` (so its own pin file, single writer), its own audit database and a fixed
//! `MAOS_TEST_BOOT_NONCE` (a debug-build seam of the composition root: the nonce is a
//! production value chosen by the test, never a fake outcome). Daemons talk to each other
//! over real mTLS on loopback. Ports are not guessed: each host gets a test-owned [`Relay`]
//! front port that is written into every peer's config before any daemon boots and is pointed
//! at the daemon's announced ephemeral port afterwards, so no port is reserved-then-released.
//!
//! Operator consent goes through the existing authenticated operator door only
//! (`GET /v1/a2a/repins`, `POST /v1/a2a/repins/<peer>`); no new verb, no pin-file edits while a
//! daemon runs. Durable state is read back through `FilePinStore` after a controlled SIGTERM.
#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ed25519_dalek::SigningKey;
use maos_a2a_core::router::A2APeerRouter;
use maos_a2a_core::tofu::{DurableManifest, PinPersistence, PinRecord};
use maos_a2a_core::{A2ATransport, PeerCertFingerprint};
use maos_cohort::{
    CohortAuthority, CohortDistributor, CohortManifest, CohortManifestState, CohortMember,
    ConsentMatrix, ConsentTuple, InMemoryCohortAuditSink, ManifestSignature, PinnedAuthorityKeys,
    COHORT_SCHEMA_V1, RESERVED_INTENT_HALT_RECEIPT, RESERVED_INTENT_REISSUE,
};
use maos_persistence::FilePinStore;
use maos_spirit_abi::identity::{HostId, SpiritId};
use serde_json::Value;

use super::rotation_daemon::{
    mint_identity, Identity, LISTENING_MARKER, LISTEN_TIMEOUT, OPERATOR_TOKEN,
};

const OPERATOR_MARKER: &str = "maos: operator HTTP listening on ";

/// Signed lease for every fixture manifest: the code-owned minimum (`T_STALE_MIN`), so the
/// existing confirmation interval is `(30 + 1) / 2 = 15 s` and "the next existing Pull" is
/// reachable in a bounded poll. It is a signed value, never shortened by a test hook.
pub const LEASE_SECS: u64 = 30;
/// One confirmation interval plus generous scheduling margin: the bound a poll for "the next
/// existing Pull" may spend. It is a deadline, never an assertion about elapsed time.
pub const TICK_BUDGET: Duration = Duration::from_secs(15 + 60);
pub const POLL: Duration = Duration::from_millis(200);

pub fn authority() -> SigningKey {
    SigningKey::from_bytes(&[0x23; 32])
}

pub fn authority_hex() -> String {
    hex::encode(authority().verifying_key().to_bytes())
}

/// One signed cohort manifest naming `members` (host → declared leaf); every member consents
/// to every other for `readonly`. `lease` is the signed `t_stale_secs`.
pub fn manifest(version: u64, lease: u64, members: &[(&str, &PeerCertFingerprint)]) -> String {
    manifest_with_intents(version, lease, members, &["readonly"])
}

/// [`manifest`] with every member consenting to every other for each of `intents`.
pub fn manifest_with_intents(
    version: u64,
    lease: u64,
    members: &[(&str, &PeerCertFingerprint)],
    intents: &[&str],
) -> String {
    let tuples = |_: ()| -> Vec<ConsentTuple> {
        members
            .iter()
            .flat_map(|(host, _)| {
                intents.iter().map(move |intent| ConsentTuple {
                    peer: (*host).to_string(),
                    role: "worker".to_string(),
                    intent: (*intent).to_string(),
                })
            })
            .collect()
    };
    let signed = CohortManifest {
        schema_version: COHORT_SCHEMA_V1,
        cohort_id: "story-23-7".to_string(),
        version,
        authority: CohortAuthority {
            threshold: 1,
            keys: vec![authority_hex()],
        },
        members: members
            .iter()
            .map(|(host, fingerprint)| CohortMember {
                host_id: (*host).to_string(),
                fingerprint: fingerprint.wire(),
                roles: vec!["worker".to_string()],
                team: None,
            })
            .collect(),
        consent: ConsentMatrix {
            send: tuples(()),
            accept: tuples(()),
        },
        reserved_intents: vec![
            RESERVED_INTENT_REISSUE.to_string(),
            RESERVED_INTENT_HALT_RECEIPT.to_string(),
        ],
        t_stale_secs: lease,
        teams: None,
        signature: ManifestSignature { sig: String::new() },
        cross_team_consent: Vec::new(),
    }
    .signed_with(&authority());
    toml::to_string(&signed).expect("manifest serializes")
}

/// The exact floor tuple a signed manifest text must produce: `(version, canonical hash, schema)`.
pub fn expected_floor(manifest_toml: &str) -> (u64, [u8; 32], u64) {
    let parsed: CohortManifest = toml::from_str(manifest_toml).expect("fixture manifest parses");
    (
        parsed.version,
        parsed.canonical_hash(),
        parsed.schema_version,
    )
}

// ── relay ───────────────────────────────────────────────────────────────────────────────

/// A test-owned loopback forwarder: a stable front port whose target is set once the real
/// daemon has announced its ephemeral port. Bytes are forwarded untouched, so mTLS is end to
/// end between the two daemons. `sever` makes new connections close at once (an unreachable
/// route) without touching either daemon.
pub struct Relay {
    pub port: u16,
    target: Arc<AtomicU16>,
    severed: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    accepted: Arc<AtomicUsize>,
}

/// How long a connection that arrives before the relay has a target is held before it is dropped:
/// a daemon's first dial can race the test's `point_at` (announcement poll), and dropping it would
/// lose a one-shot job that is only retried a full confirmation interval later.
const RELAY_TARGET_GRACE: Duration = Duration::from_millis(1500);

impl Relay {
    pub fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind relay front port");
        let port = listener.local_addr().expect("relay addr").port();
        let target = Arc::new(AtomicU16::new(0));
        let severed = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let accepted = Arc::new(AtomicUsize::new(0));
        let (t, sv, st, count) = (
            Arc::clone(&target),
            Arc::clone(&severed),
            Arc::clone(&stop),
            Arc::clone(&accepted),
        );
        thread::spawn(move || {
            for incoming in listener.incoming() {
                if st.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(client) = incoming else { continue };
                count.fetch_add(1, Ordering::SeqCst);
                let (t, sv) = (Arc::clone(&t), Arc::clone(&sv));
                thread::spawn(move || {
                    let held = Instant::now();
                    let mut to = t.load(Ordering::SeqCst);
                    while to == 0 && held.elapsed() < RELAY_TARGET_GRACE {
                        thread::sleep(Duration::from_millis(20));
                        to = t.load(Ordering::SeqCst);
                    }
                    if to == 0 || sv.load(Ordering::SeqCst) {
                        return; // dropped: the dialer sees an immediate close
                    }
                    let Ok(upstream) = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], to)))
                    else {
                        return;
                    };
                    for (mut from, mut into) in [
                        (
                            client.try_clone().expect("clone client"),
                            upstream.try_clone().expect("clone upstream"),
                        ),
                        (upstream, client),
                    ] {
                        thread::spawn(move || {
                            let mut buf = [0u8; 16 * 1024];
                            loop {
                                match from.read(&mut buf) {
                                    Ok(0) | Err(_) => break,
                                    Ok(n) => {
                                        if into.write_all(&buf[..n]).is_err() {
                                            break;
                                        }
                                    }
                                }
                            }
                            let _ = into.shutdown(std::net::Shutdown::Both);
                            let _ = from.shutdown(std::net::Shutdown::Both);
                        });
                    }
                });
            }
        });
        Self {
            port,
            target,
            severed,
            stop,
            accepted,
        }
    }

    pub fn point_at(&self, daemon_port: u16) {
        self.target.store(daemon_port, Ordering::SeqCst);
    }

    /// Connections the relay has accepted so far, forwarded or dropped.
    pub fn accepted(&self) -> usize {
        self.accepted.load(Ordering::SeqCst)
    }

    pub fn sever(&self, severed: bool) {
        self.severed.store(severed, Ordering::SeqCst);
    }

    pub fn endpoint(&self) -> String {
        format!("tls://127.0.0.1:{}", self.port)
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], self.port)));
    }
}

// ── host config ─────────────────────────────────────────────────────────────────────────

/// One peer as the operator writes it, on BOTH configuration surfaces: `[[peers]]` (plane A:
/// `declared`) and `[[tcp.peer_pins]]` (plane B: `pinned` + `nonce`). They are separate fields
/// precisely so a W2 control can omit exactly one surface.
pub struct PeerCfg<'a> {
    pub name: &'a str,
    pub endpoint: String,
    pub declared: &'a PeerCertFingerprint,
    pub pinned: &'a PeerCertFingerprint,
    pub nonce: u64,
}

pub struct HostCfg<'a> {
    pub name: &'a str,
    pub dir: &'a Path,
    pub own: &'a Identity,
    pub manifest: &'a str,
    pub peers: Vec<PeerCfg<'a>>,
}

/// Writes `<dir>/manifest.toml` and `<dir>/daemon.toml`; returns the config path.
pub fn write_host(cfg: &HostCfg<'_>) -> PathBuf {
    write_host_with_intents(cfg, &["readonly"])
}

/// [`write_host`] with `intents` on every peer's send and accept allowlists.
pub fn write_host_with_intents(cfg: &HostCfg<'_>, intents: &[&str]) -> PathBuf {
    let allow = intents
        .iter()
        .map(|intent| format!("'{intent}'"))
        .collect::<Vec<_>>()
        .join(", ");
    std::fs::create_dir_all(cfg.dir).expect("host dir");
    let manifest_path = cfg.dir.join("manifest.toml");
    std::fs::write(&manifest_path, cfg.manifest).expect("write manifest");
    let mut config = format!(
        "manifest_path = '{}'\nauthority_keys = ['{}']\nlocal_host = '{}'\ncontrol_spirit = 'orchestrator'\n\n",
        manifest_path.display(),
        authority_hex(),
        cfg.name
    );
    for peer in &cfg.peers {
        config.push_str(&format!(
            "[[peers]]\npeer_id = '{}'\nendpoint = '{}'\ncert_fingerprint = {{ algo = 'sha256', hex = '{}' }}\nsend_allowlist = [{allow}]\naccept_allowlist = [{allow}]\n\n",
            peer.name, peer.endpoint, peer.declared.hex
        ));
    }
    let pins: Vec<String> = cfg
        .peers
        .iter()
        .map(|peer| {
            format!(
                "{{ peer_id = '{}', fingerprint = {{ algo = 'sha256', hex = '{}' }}, boot_nonce = {} }}",
                peer.name, peer.pinned.hex, peer.nonce
            )
        })
        .collect();
    config.push_str(&format!(
        "[tcp]\nlisten_addr = '127.0.0.1:0'\nown_cert_chain = '{}'\nown_private_key = '{}'\npeer_pins = [{}]\n\n[digest_summary]\nframes = 0\nhalts = 0\nconflicts = 0\n",
        cfg.own.cert_path.display(),
        cfg.own.key_path.display(),
        pins.join(", ")
    ));
    let path = cfg.dir.join("daemon.toml");
    std::fs::write(&path, config).expect("write daemon config");
    path
}

/// The daemon's pin file for `host`, exactly where the composition root opens it.
pub fn pin_file(dir: &Path, host: &str) -> PathBuf {
    dir.join(".maos")
        .join(format!("a2a-pins-{}.json", hex::encode(host)))
}

// ── daemon ──────────────────────────────────────────────────────────────────────────────

pub struct Daemon {
    pub name: String,
    pub dir: PathBuf,
    pub nonce: u64,
    pub a2a_port: u16,
    pub operator_port: u16,
    pub audit_db: PathBuf,
    child: Child,
    log: Arc<Mutex<String>>,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Ok(mut live) = LIVE_LOGS.lock() {
            live.retain(|(_, log)| !Arc::ptr_eq(log, &self.log));
        }
    }
}

/// Captured stderr of every daemon still alive in this process, so a timed-out poll can say what
/// the daemons were doing instead of only naming the label.
static LIVE_LOGS: Mutex<Vec<(String, Arc<Mutex<String>>)>> = Mutex::new(Vec::new());

/// The last `LOG_TAIL_LINES` lines of each live daemon's stderr.
pub fn daemon_log_tails() -> String {
    const LOG_TAIL_LINES: usize = 25;
    let Ok(live) = LIVE_LOGS.lock() else {
        return String::new();
    };
    let mut out = String::new();
    for (name, log) in live.iter() {
        let text = log.lock().map(|text| text.clone()).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        let tail = &lines[lines.len().saturating_sub(LOG_TAIL_LINES)..];
        out.push_str(&format!("--- {name} (last {} lines) ---\n", tail.len()));
        for line in tail {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Boots one daemon and waits for BOTH announcements. `Err` carries the daemon's stderr, so a
/// boot refusal can be asserted on its text.
pub fn boot(name: &str, dir: &Path, config: &Path, nonce: u64) -> Result<Daemon, String> {
    let audit_db = dir.join("transparency.sqlite");
    let mut child = Command::new(env!("CARGO_BIN_EXE_maos"))
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .env("MAOS_AUDIT_DB", &audit_db)
        .env("HOME", dir)
        .env("MAOS_OLLAMA_URL", "skip")
        .env("MAOS_ONE_SHOT", "cohort-a2a-daemon")
        .envs(maos_bin::outbound_io::cohort_declaration_env(&config))
        .env("MAOS_COHORT_DAEMON_CONFIG", config)
        .env("MAOS_OPERATOR_BEARER_TOKEN", OPERATOR_TOKEN)
        .env("MAOS_OPERATOR_HTTP_BIND", "127.0.0.1:0")
        .env(
            "MAOS_OPERATOR_POLICY_FILE",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/operator-permit-all.cedar"
            ),
        )
        .env("MAOS_TEST_BOOT_NONCE", nonce.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn maos daemon");
    let stderr = child.stderr.take().expect("piped stderr");
    let log = Arc::new(Mutex::new(String::new()));
    let sink = Arc::clone(&log);
    thread::spawn(move || {
        let mut reader = BufReader::new(stderr);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) => sink.lock().expect("log lock").push_str(&line),
            }
        }
    });
    let port_after = |text: &str, marker: &str| -> Option<u16> {
        text.find(marker).and_then(|at| {
            text[at + marker.len()..]
                .lines()
                .next()?
                .trim()
                .rsplit(':')
                .next()?
                .trim()
                .parse()
                .ok()
        })
    };
    let deadline = Instant::now() + LISTEN_TIMEOUT;
    loop {
        let seen = log.lock().expect("log lock").clone();
        if let (Some(operator_port), Some(a2a_port)) = (
            port_after(&seen, OPERATOR_MARKER),
            port_after(&seen, LISTENING_MARKER),
        ) {
            if let Ok(mut live) = LIVE_LOGS.lock() {
                live.push((format!("{name} @ {}", dir.display()), Arc::clone(&log)));
            }
            return Ok(Daemon {
                name: name.to_string(),
                dir: dir.to_path_buf(),
                nonce,
                a2a_port,
                operator_port,
                audit_db,
                child,
                log,
            });
        }
        if let Ok(Some(status)) = child.try_wait() {
            thread::sleep(Duration::from_millis(200));
            let seen = log.lock().expect("log lock").clone();
            return Err(format!("{name} exited early ({status}).\nstderr:\n{seen}"));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let seen = log.lock().expect("log lock").clone();
            return Err(format!(
                "{name} never announced both listeners.\nstderr:\n{seen}"
            ));
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// `boot`, panicking with the stderr on refusal.
pub fn boot_ok(name: &str, dir: &Path, config: &Path, nonce: u64) -> Daemon {
    boot(name, dir, config, nonce).unwrap_or_else(|error| panic!("{error}"))
}

fn http_once(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<(u16, String), (bool, String)> {
    // `Err((sent, why))`: `sent` is whether any request byte may have reached the daemon.
    let address: SocketAddr = ([127, 0, 0, 1], port).into();
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(2))
        .map_err(|error| (false, format!("connect operator: {error}")))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|error| (false, format!("read timeout: {error}")))?;
    let payload = body.unwrap_or("");
    let framing = if body.is_some() {
        format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            payload.len()
        )
    } else {
        String::new()
    };
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {OPERATOR_TOKEN}\r\n{framing}Connection: close\r\n\r\n{payload}"
    )
    .map_err(|error| (true, format!("write request: {error}")))?;
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .map_err(|error| (true, format!("read response: {error}")))?;
    let status = response
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    let body = response
        .split_once("\r\n\r\n")
        .map(|(_, rest)| rest.to_string())
        .unwrap_or_default();
    Ok((status, body))
}

/// One operator-door call, with a bounded retry so a momentarily slow door is "not yet", not a
/// failed test. A connect failure sent nothing and is always retried; a failure after the request
/// went out is retried only for a read-only GET, never for a mutating POST.
fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
    const ATTEMPTS: u32 = 5;
    let mut last = String::new();
    for attempt in 1..=ATTEMPTS {
        match http_once(port, method, path, body) {
            Ok(done) => return done,
            Err((sent, why)) => {
                last = why;
                if (sent && method != "GET") || attempt == ATTEMPTS {
                    break;
                }
                thread::sleep(Duration::from_millis(250));
            }
        }
    }
    panic!(
        "operator door on port {port} did not answer {method} {path}: {last}\n{}",
        daemon_log_tails()
    );
}

impl Daemon {
    /// False once the process has exited: the survival control.
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn log(&self) -> String {
        self.log.lock().expect("log lock").clone()
    }

    pub fn get(&self, path: &str) -> (u16, Value) {
        let (status, body) = http(self.operator_port, "GET", path, None);
        (
            status,
            serde_json::from_str(&body).unwrap_or(Value::String(body)),
        )
    }

    /// `GET /v1/a2a/repins`: the receiver-side pending detections `maosctl a2a repin list` shows.
    pub fn repins(&self) -> Vec<Value> {
        match self.get("/v1/a2a/repins") {
            (200, Value::Array(rows)) => rows,
            other => panic!("{}: repin list: {other:?}\n{}", self.name, self.log()),
        }
    }

    pub fn pending_for(&self, peer: &str) -> Option<Value> {
        self.repins().into_iter().find(|row| row["peer"] == peer)
    }

    /// `POST /v1/a2a/repins/<peer>` — exactly `maosctl a2a repin approve <peer> --boot-nonce N`.
    /// Returns the HTTP status and decoded body; the caller decides whether a refusal is the
    /// expected branch.
    pub fn approve_response(&self, peer: &str, observed_nonce: u64) -> (u16, Value) {
        let body = format!(
            r#"{{"approve":true,"boot_nonce":"{observed_nonce}","actor":"story-23-7-operator"}}"#
        );
        let (status, text) = http(
            self.operator_port,
            "POST",
            &format!("/v1/a2a/repins/{peer}"),
            Some(&body),
        );
        (
            status,
            serde_json::from_str(&text).unwrap_or(Value::String(text)),
        )
    }

    /// [`Daemon::approve_response`], status only.
    pub fn approve(&self, peer: &str, observed_nonce: u64) -> u16 {
        self.approve_response(peer, observed_nonce).0
    }

    pub fn pins(&self) -> Vec<Value> {
        match self.get("/v1/a2a/pins") {
            (200, Value::Array(rows)) => rows,
            other => panic!("{}: pins: {other:?}\n{}", self.name, self.log()),
        }
    }

    pub fn pin_row(&self, peer: &str) -> Value {
        self.pins()
            .into_iter()
            .find(|row| row["peer"] == peer)
            .unwrap_or_else(|| panic!("{}: no pin row for {peer}", self.name))
    }

    pub fn windows(&self) -> Vec<Value> {
        match self.get("/v1/a2a/rotation-windows") {
            (200, value) => value["open_windows"]
                .as_array()
                .expect("rotation status rows")
                .iter()
                .filter(|row| row["state"] == "open")
                .cloned()
                .collect(),
            other => panic!("{}: rotation windows: {other:?}", self.name),
        }
    }

    pub fn window_for(&self, peer: &str) -> Option<Value> {
        self.windows().into_iter().find(|row| row["peer"] == peer)
    }

    /// What peers have declared to this host over the wire (`GET /v1/cohort/peer-versions`).
    pub fn peer_version(&self, peer: &str) -> Option<Value> {
        match self.get("/v1/cohort/peer-versions") {
            (200, value) => value["peer_versions"]
                .as_array()
                .and_then(|rows| rows.iter().find(|row| row["peer"] == peer).cloned()),
            other => panic!("{}: peer versions: {other:?}", self.name),
        }
    }

    pub fn self_identity(&self) -> Value {
        match self.get("/v1/cohort/self-identity") {
            (200, value) => value["self_identity"].clone(),
            other => panic!("{}: self identity: {other:?}", self.name),
        }
    }

    /// Controlled shutdown (SIGTERM, as `maosctl`-managed deployments stop daemons), so the
    /// pin file's lock is released and its image can be reopened.
    pub fn stop(&mut self) {
        let status = Command::new("kill")
            .arg("-TERM")
            .arg(self.child.id().to_string())
            .status()
            .expect("kill(1)");
        assert!(status.success(), "kill -TERM failed");
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if self.child.try_wait().expect("try_wait").is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
        panic!("{} did not exit within 30 s of SIGTERM", self.name);
    }

    /// Rows of the daemon's own Transparency Log whose intent contains `needle`.
    pub fn audit_rows(&self, needle: &str) -> Vec<String> {
        use maos_iac::adapter::transparency_log::{FrameFilter, FrameKind};
        let log = maos_iac::adapter::TransparencyLogAdapter::open(&self.audit_db, 0)
            .expect("open the daemon's audit log for reading");
        log.query_frames(FrameFilter {
            kind: Some(FrameKind::TelemetryEvent),
            ..Default::default()
        })
        .expect("audit query")
        .into_iter()
        .filter(|row| row.intent.contains(needle))
        .map(|row| String::from_utf8_lossy(&row.payload_redacted).to_string())
        .collect()
    }

    /// `(intent, direction, payload)` of every `ConsentRupture` row (kind 22) in the daemon's own
    /// Transparency Log — the per-attempt peer-identity refusals the dial seam journals.
    pub fn rupture_rows(&self) -> Vec<(String, String, String)> {
        use maos_iac::adapter::transparency_log::{FrameFilter, FrameKind};
        let log = maos_iac::adapter::TransparencyLogAdapter::open(&self.audit_db, 0)
            .expect("open the daemon's audit log for reading");
        log.query_frames(FrameFilter {
            kind: Some(FrameKind::ConsentRupture),
            ..Default::default()
        })
        .expect("audit query")
        .into_iter()
        .map(|row| {
            (
                row.intent,
                row.to_spirit_id,
                String::from_utf8_lossy(&row.payload_redacted).into_owned(),
            )
        })
        .collect()
    }

    /// Boot nonce on the most recently committed startup row, using SQLite
    /// insertion order so retained rows from previous boots cannot win.
    pub fn latest_boot_nonce(&self) -> Option<u64> {
        use maos_iac::adapter::transparency_log::{FrameFilter, FrameKind};
        let log = maos_iac::adapter::TransparencyLogAdapter::open(&self.audit_db, 0)
            .expect("open the daemon's audit log for reading");
        log.query_frames(FrameFilter {
            kind: Some(FrameKind::TelemetryEvent),
            ..Default::default()
        })
        .expect("audit query")
        .into_iter()
        .filter(|row| row.intent.contains("cohort:daemon-started"))
        .max_by_key(|row| row.insertion_id)
        .map(|row| row.boot_nonce)
    }

    /// The persisted image, after [`Daemon::stop`]. Reads through the real `FilePinStore`.
    pub fn durable_image(&self) -> DurableImage {
        read_image(&self.dir, &self.name)
    }
}

pub struct DurableImage {
    pub records: Vec<PinRecord>,
    pub manifest: Option<DurableManifest>,
}

impl DurableImage {
    pub fn record(&self, peer: &str) -> &PinRecord {
        self.records
            .iter()
            .find(|record| record.pin.peer.as_str() == peer)
            .unwrap_or_else(|| panic!("no durable pin record for {peer}"))
    }

    /// The exact `(version, canonical hash, schema)` floor tuple, `None` for a store without one.
    pub fn floor(&self) -> Option<(u64, [u8; 32], u64)> {
        self.manifest
            .as_ref()
            .map(|m| (m.floor.version, m.floor.canonical_hash, m.floor.schema))
    }
}

/// Opens the pin file of `host` under `dir` with the production store. The previous daemon must
/// have exited (the file lock is the daemon's single-writer guard); a short bounded wait covers
/// the lock's release on a loaded runner, and any other open error fails loudly.
pub fn read_image(dir: &Path, host: &str) -> DurableImage {
    let file = pin_file(dir, host);
    let deadline = Instant::now() + Duration::from_secs(10);
    let store = loop {
        match FilePinStore::open(&file) {
            Ok(store) => break store,
            Err(error) if format!("{error:?}").starts_with("Held") && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(25));
            }
            Err(error) => panic!("open {}: {error:?}", file.display()),
        }
    };
    DurableImage {
        records: store.load(),
        manifest: store.load_manifest(),
    }
}

/// Bounded poll for an observation; the deadline is a budget, never an assertion on elapsed time.
pub async fn eventually<T>(
    what: &str,
    budget: Duration,
    mut probe: impl FnMut() -> Option<T>,
) -> T {
    let deadline = Instant::now() + budget;
    let mut probes = 0u64;
    loop {
        if let Some(found) = probe() {
            return found;
        }
        probes += 1;
        if Instant::now() >= deadline {
            panic!(
                "timed out ({budget:?}, {probes} probes) waiting for: {what}\n{}",
                daemon_log_tails()
            );
        }
        tokio::time::sleep(POLL).await;
    }
}

/// A negative observation: `probe` must stay `None` for the whole `window`.
pub async fn never<T: std::fmt::Debug>(
    what: &str,
    window: Duration,
    mut probe: impl FnMut() -> Option<T>,
) {
    let deadline = Instant::now() + window;
    while Instant::now() < deadline {
        if let Some(found) = probe() {
            panic!("observed forbidden: {what}: {found:?}");
        }
        tokio::time::sleep(POLL).await;
    }
}

/// [`never`], plus a branch-entry witness: `route` must have accepted at least one new connection
/// during the window, so the negative was observed while the route under test was actually in use
/// (a window in which nobody dialed would pass vacuously). The relay counts every dialer of that
/// host, so this proves "the route was exercised", not which peer dialed.
pub async fn never_dialed<T: std::fmt::Debug>(
    what: &str,
    window: Duration,
    route: &Relay,
    probe: impl FnMut() -> Option<T>,
) {
    let before = route.accepted();
    never(what, window, probe).await;
    let dialed = route.accepted() - before;
    assert!(
        dialed > 0,
        "{what}: nobody dialed the route during the {window:?} window, so the negative proves nothing\n{}",
        daemon_log_tails()
    );
}

pub fn nonce_of(row: &Value, key: &str) -> u64 {
    row[key]
        .as_str()
        .unwrap_or_else(|| panic!("{key} missing in {row}"))
        .parse()
        .expect("decimal nonce")
}

// ── fresh TLS witness ───────────────────────────────────────────────────────────────────

#[derive(Debug)]
struct AcceptAnyServer(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for AcceptAnyServer {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// A fresh mTLS handshake against `port`, presenting `client` (a cohort member's real
/// material), returning the fingerprint of the leaf the listener ACTUALLY served. The server
/// verdict on our client certificate is irrelevant here; only the served leaf is read.
pub fn served_leaf(port: u16, client: &Identity) -> Result<PeerCertFingerprint, String> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let certs = maos_a2a_tcp::load_certs(&client.cert_path).map_err(|e| e.to_string())?;
    let key = maos_a2a_tcp::load_private_key(&client.key_path).map_err(|e| e.to_string())?;
    let config = rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AcceptAnyServer(provider)))
        .with_client_auth_cert(certs, key)
        .map_err(|e| e.to_string())?;
    let name =
        rustls::pki_types::ServerName::IpAddress(std::net::IpAddr::from([127, 0, 0, 1]).into());
    let mut connection =
        rustls::ClientConnection::new(Arc::new(config), name).map_err(|e| e.to_string())?;
    let mut tcp =
        TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
    tcp.set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    while connection.is_handshaking() {
        connection
            .complete_io(&mut tcp)
            .map_err(|e| e.to_string())?;
    }
    connection
        .peer_certificates()
        .and_then(|chain| chain.first())
        .map(|leaf| PeerCertFingerprint::from_cert_der(leaf.as_ref()))
        .ok_or_else(|| "the listener presented no certificate".to_string())
}

/// Copies `source`'s material over `target`'s configured paths (write-then-rename, key first),
/// the operator's "install the matching PEM/key at X".
pub fn install_material(source: &Identity, target: &Identity) {
    for (from, to) in [
        (&source.key_path, &target.key_path),
        (&source.cert_path, &target.cert_path),
    ] {
        let staged = to.with_extension("staged");
        std::fs::copy(from, &staged).expect("stage material");
        std::fs::rename(&staged, to).expect("install material");
    }
}

pub fn new_identity(dir: &Path, tag: &str) -> Identity {
    mint_identity(dir, tag)
}

// ── in-process authority endpoint (signed Push at a time the test chooses) ──────────────

/// A real mTLS endpoint in the test process that holds the signed cohort state and delivers a
/// signed reissue with the shipped courier (`CohortDistributor::push_to`), exactly as the 14-2a
/// fixture does, but for any local host. The daemon's own state is untouched by it.
pub struct Authority {
    pub name: String,
    pub identity: Identity,
    pub nonce: u64,
    transport: Arc<maos_a2a_tcp::TcpA2ATransport>,
}

impl Authority {
    /// Binds `name` pinning `target` (the daemon it will push to) at `target_fingerprint` /
    /// `target_nonce`, dialing `target_endpoint`.
    pub async fn bind(
        name: &str,
        identity: Identity,
        nonce: u64,
        target: &str,
        target_endpoint: &str,
        target_fingerprint: &PeerCertFingerprint,
        target_nonce: u64,
    ) -> Self {
        let config: maos_a2a_tcp::TcpA2AConfig = toml::from_str(&format!(
            "listen_addr = '127.0.0.1:0'\nown_cert_chain = '{}'\nown_private_key = '{}'\nhandshake_timeout = 5\npeer_pins = [{{ peer_id = '{target}', fingerprint = {{ algo = 'sha256', hex = '{}' }}, boot_nonce = {target_nonce} }}]\n",
            identity.cert_path.display(),
            identity.key_path.display(),
            target_fingerprint.hex
        ))
        .expect("authority endpoint config");
        let transport = maos_a2a_tcp::TcpA2ATransport::bind(
            config,
            vec![super::rotation_daemon::peer_config(
                target,
                target_endpoint,
                target_fingerprint,
            )],
            nonce,
            maos_a2a_tcp::TcpTimeouts::production(Duration::from_secs(5)),
            maos_a2a_core::HandshakeRetryPolicy::default(),
            None,
            None,
        )
        .await
        .map(|transport| {
            transport.with_outbound(maos_domain::outbound::fixture::private_stream_policy())
        })
        .expect("authority endpoint binds");
        Self {
            name: name.to_string(),
            identity,
            nonce,
            transport: Arc::new(transport),
        }
    }

    pub fn port(&self) -> u16 {
        self.transport.local_addr().expect("listening").port()
    }

    /// Loads `manifest_toml` as this authority's own signed state and pushes that exact signed
    /// artifact to `to` over real mTLS.
    pub async fn push(&self, manifest_toml: &str, to: &str) -> Result<(), String> {
        let state = Arc::new(
            CohortManifestState::load(
                HostId(self.name.clone()),
                manifest_toml,
                PinnedAuthorityKeys::from_keys(vec![authority().verifying_key()])
                    .expect("pinned authority key"),
                Arc::new(InMemoryCohortAuditSink::default()),
            )
            .map_err(|e| e.to_string())?,
        );
        let router: Arc<dyn A2APeerRouter> = Arc::clone(&self.transport) as Arc<dyn A2APeerRouter>;
        CohortDistributor::new(
            state,
            router,
            maos_domain::frame::FrameAddress {
                spirit_id: SpiritId::from("orchestrator"),
                host_id: Some(HostId(self.name.clone())),
                role: None,
            },
        )
        .push_to(&HostId(to.to_string()))
        .await
        .map_err(|e| e.to_string())
    }
}

// ── ordinary application-frame driver ───────────────────────────────────────────────────
//
// PROOF BOUNDARY. No daemon-origin verb sends an ordinary application frame on demand, and none
// is added. The driver is a fixture SENDER built on the production transport
// (`TcpA2ATransport` over real mTLS on loopback, the production cohort send seam): it presents
// the leaf currently installed for a live daemon and that daemon's boot nonce, so the RECIPIENT
// daemon's authenticated admission (TLS pin, nonce, phase, accept consent) is the real
// production decision. `send` does NOT prove the sending daemon's own egress: a driver "from P"
// is a second client with P's credentials, not P's process. The one ordinary dial a running
// daemon originates without a live Postgres store is the correlated digest-read REPLY;
// `request_digest` provokes it and the sender witness observes it at the sending daemon.

use maos_a2a_core::error::A2AError;
use maos_domain::frame::{ConsentEnvelope, FramePayload, IacFrame, TelemetryEventPayload};
use maos_domain::invariants::i1::IntentClass;
use maos_domain::invariants::i13::IntentLineage;
use maos_domain::invariants::i3::FrameOrigin;
use maos_domain::invariants::i8::A2AIntent;
use maos_spirit_abi::identity::FrameKind;

static NEXT_ORDINARY_FRAME: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Where a driver dials: the recipient's listener plus the leaf/nonce the sender is configured
/// to expect there.
pub struct Wire<'a> {
    pub name: String,
    pub endpoint: String,
    pub fingerprint: &'a PeerCertFingerprint,
    pub nonce: u64,
}

impl<'a> Wire<'a> {
    pub fn of(daemon: &Daemon, fingerprint: &'a PeerCertFingerprint, nonce: u64) -> Self {
        Self {
            name: daemon.name.clone(),
            endpoint: format!("tls://127.0.0.1:{}", daemon.a2a_port),
            fingerprint,
            nonce,
        }
    }
}

/// A sender speaking with the credentials of a live daemon: its installed leaf, its boot nonce,
/// and the signed manifest that host currently holds.
pub struct AppDriver<'a> {
    host: String,
    identity: &'a Identity,
    nonce: u64,
    manifest: &'a str,
}

impl<'a> AppDriver<'a> {
    /// Panics unless the files at `identity`'s paths really hold the leaf `identity` names.
    pub fn speaking_for(daemon: &Daemon, identity: &'a Identity, manifest: &'a str) -> Self {
        Self::for_host(&daemon.name, daemon.nonce, identity, manifest)
    }

    /// The same driver for a host that has no daemon process (a plain listener is the target).
    pub fn for_host(host: &str, nonce: u64, identity: &'a Identity, manifest: &'a str) -> Self {
        let installed = maos_a2a_tcp::load_certs(&identity.cert_path).expect("installed chain");
        let leaf = installed.first().expect("installed leaf");
        assert_eq!(
            PeerCertFingerprint::from_cert_der(leaf.as_ref()),
            identity.fingerprint,
            "the driver must present the currently installed leaf"
        );
        Self {
            host: host.to_string(),
            identity,
            nonce,
            manifest,
        }
    }

    /// The production transport this driver dials with: its installed leaf, its boot nonce and a
    /// gate over the manifest its host holds. One instance owns ONE dial budget.
    pub async fn transport_for(&self, to: &Wire<'_>) -> maos_a2a_tcp::TcpA2ATransport {
        let config: maos_a2a_tcp::TcpA2AConfig = toml::from_str(&format!(
            "listen_addr = '127.0.0.1:0'\nown_cert_chain = '{}'\nown_private_key = '{}'\nhandshake_timeout = 5\npeer_pins = [{{ peer_id = '{}', fingerprint = {{ algo = 'sha256', hex = '{}' }}, boot_nonce = {} }}]\n",
            self.identity.cert_path.display(),
            self.identity.key_path.display(),
            to.name,
            to.fingerprint.hex,
            to.nonce
        ))
        .expect("driver endpoint config");
        let state = Arc::new(
            CohortManifestState::load(
                HostId(self.host.clone()),
                self.manifest,
                PinnedAuthorityKeys::from_keys(vec![authority().verifying_key()])
                    .expect("pinned authority key"),
                Arc::new(InMemoryCohortAuditSink::default()),
            )
            .expect("the driver loads the manifest its host holds"),
        );
        let gate: Arc<dyn maos_a2a_core::CohortManifestGate> = state;
        let transport = maos_a2a_tcp::TcpA2ATransport::bind_with_cohort_manifest_gate(
            config,
            vec![super::rotation_daemon::peer_config(
                &to.name,
                &to.endpoint,
                to.fingerprint,
            )],
            self.nonce,
            maos_a2a_tcp::TcpTimeouts::production(Duration::from_secs(5)),
            maos_a2a_core::HandshakeRetryPolicy {
                backoff_ms: Vec::new(),
                jitter_pct: 0,
                max_attempts: 1,
            },
            None,
            None,
            Some(gate),
        )
        .await
        .map(|transport| {
            transport.with_outbound(maos_domain::outbound::fixture::private_stream_policy())
        })
        .expect("driver endpoint binds");
        transport
    }

    pub fn ordinary_frame(&self, to: &Wire<'_>) -> IacFrame {
        let from = maos_domain::frame::FrameAddress {
            spirit_id: SpiritId::from("orchestrator"),
            host_id: Some(HostId(self.host.clone())),
            role: None,
        };
        let mut frame_id = [0u8; 16];
        frame_id[8..].copy_from_slice(
            &NEXT_ORDINARY_FRAME
                .fetch_add(1, Ordering::Relaxed)
                .to_be_bytes(),
        );
        let frame = IacFrame {
            frame_id,
            timestamp_ns: 0,
            logical_clock: 0,
            from: from.clone(),
            to: smallvec::smallvec![maos_domain::frame::FrameAddress {
                spirit_id: SpiritId::from("orchestrator"),
                host_id: Some(HostId(to.name.clone())),
                role: None,
            }],
            kind: FrameKind::TelemetryEvent,
            intent: IntentClass::Readonly,
            payload: FramePayload::TelemetryEvent(TelemetryEventPayload {
                event_type: "story-23-7:ordinary".to_string(),
                data: "{}".to_string(),
            }),
            auto_marker: FrameOrigin::SpiritAuto,
            consent_envelope: Some(ConsentEnvelope::with_fine_grained_intent(
                from,
                A2AIntent::new("readonly"),
            )),
            intent_lineage: IntentLineage::default(),
        };
        frame
    }

    /// One ordinary `readonly` telemetry frame, one attempt, no retry. `Ok` is the recipient
    /// daemon's decoded ACK; `Err` is the typed refusal (handshake, pin, nonce, phase, consent).
    pub async fn send(&self, to: &Wire<'_>) -> Result<(), A2AError> {
        let transport = self.transport_for(to).await;
        let frame = self.ordinary_frame(to);
        let (result, _decoded) = transport
            .route_outbound_observed(frame, &HostId(to.name.clone()))
            .await;
        result
    }

    /// `count` ordinary frames through ONE transport, so they share its per-destination dial
    /// budget. Each result is that attempt's typed outcome.
    pub async fn send_many(&self, to: &Wire<'_>, count: usize) -> Vec<Result<(), A2AError>> {
        let transport = self.transport_for(to).await;
        let mut outcomes = Vec::with_capacity(count);
        for _ in 0..count {
            let frame = self.ordinary_frame(to);
            let (result, _decoded) = transport
                .route_outbound_observed(frame, &HostId(to.name.clone()))
                .await;
            outcomes.push(result);
        }
        outcomes
    }

    /// The production REQUESTER of a cohort digest read (`CohortDigestDistributor::request_read`
    /// over the production transport), speaking with this driver's credentials. `Ok` carries the
    /// request id once the recipient daemon ADMITTED the request (a decoded ACK); the recipient
    /// then owes a correlated reply that ITS OWN service loop dials back to the requester's
    /// configured route as an ordinary outbound frame.
    pub async fn request_digest(&self, to: &Wire<'_>) -> Result<String, maos_cohort::CohortError> {
        let config: maos_a2a_tcp::TcpA2AConfig = toml::from_str(&format!(
            "listen_addr = '127.0.0.1:0'\nown_cert_chain = '{}'\nown_private_key = '{}'\nhandshake_timeout = 5\npeer_pins = [{{ peer_id = '{}', fingerprint = {{ algo = 'sha256', hex = '{}' }}, boot_nonce = {} }}]\n",
            self.identity.cert_path.display(),
            self.identity.key_path.display(),
            to.name,
            to.fingerprint.hex,
            to.nonce
        ))
        .expect("driver endpoint config");
        let state = Arc::new(
            CohortManifestState::load(
                HostId(self.host.clone()),
                self.manifest,
                PinnedAuthorityKeys::from_keys(vec![authority().verifying_key()])
                    .expect("pinned authority key"),
                Arc::new(InMemoryCohortAuditSink::default()),
            )
            .expect("the driver loads the manifest its host holds"),
        );
        let gate: Arc<dyn maos_a2a_core::CohortManifestGate> = state.clone();
        let mut peer = super::rotation_daemon::peer_config(&to.name, &to.endpoint, to.fingerprint);
        for list in [
            &mut peer.allowlists.send_allowlist,
            &mut peer.allowlists.accept_allowlist,
        ] {
            list.push(A2AIntent::new(maos_a2a_core::COHORT_INTENT_DIGEST_READ));
        }
        let transport = maos_a2a_tcp::TcpA2ATransport::bind_with_cohort_manifest_gate(
            config,
            vec![peer],
            self.nonce,
            maos_a2a_tcp::TcpTimeouts::production(Duration::from_secs(5)),
            maos_a2a_core::HandshakeRetryPolicy {
                backoff_ms: Vec::new(),
                jitter_pct: 0,
                max_attempts: 1,
            },
            None,
            None,
            Some(gate),
        )
        .await
        .map(|transport| {
            transport.with_outbound(maos_domain::outbound::fixture::private_stream_policy())
        })
        .expect("driver endpoint binds");
        let router: Arc<dyn A2APeerRouter> = Arc::new(transport);
        let from = maos_domain::frame::FrameAddress {
            spirit_id: SpiritId::from("orchestrator"),
            host_id: Some(HostId(self.host.clone())),
            role: None,
        };
        maos_cohort::CohortDigestDistributor::new(state, router, from)
            .request_read(&HostId(to.name.clone()), maos_cohort::DIGEST_DAILY_SCOPE)
            .await
    }
}

/// Positive: the recipient admits an ordinary frame within `budget` (retries only absorb the
/// recipient's lease/phase settling).
pub async fn admitted(label: &str, budget: Duration, driver: &AppDriver<'_>, to: &Wire<'_>) {
    let deadline = Instant::now() + budget;
    loop {
        match driver.send(to).await {
            Ok(()) => return,
            Err(error) if Instant::now() >= deadline => {
                panic!("{label}: no ordinary admission within {budget:?}; last refusal: {error}")
            }
            Err(_) => tokio::time::sleep(Duration::from_secs(1)).await,
        }
    }
}

/// Negative: exactly one attempt that must be refused; returns the typed refusal.
pub async fn refused(label: &str, driver: &AppDriver<'_>, to: &Wire<'_>) -> A2AError {
    match driver.send(to).await {
        Ok(()) => panic!("{label}: the ordinary frame was admitted but must be refused"),
        Err(error) => error,
    }
}

/// The refusal came from the TLS/wire layer, before any frame-level decision.
pub fn is_wire_refusal(error: &A2AError) -> bool {
    matches!(
        error,
        A2AError::Io(_) | A2AError::HandshakeFailed { .. } | A2AError::TransportFailed(_)
    )
}
