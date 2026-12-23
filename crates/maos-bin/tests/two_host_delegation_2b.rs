#![cfg(feature = "network")]
#![forbid(unsafe_code)]

//! j1-crosshost-2b — a hermetic two-daemon proof that a verified delegation is
//! recorded independently on the sending and receiving Hosts, and that Host B
//! runs the operator-selected fixture worker.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ed25519_dalek::SigningKey;
use maos_a2a_core::PeerCertFingerprint;
use maos_bin::delegation::{self, DelegationLeg, HostBOutcome, HostBWorkerContext};
use maos_domain::invariants::i8::A2AIntent;
use maos_iac::adapter::metrics::IacRtMetrics;
use maos_kernel_core::iac::{IacBusAdapter, Mailbox, TransparencyLogAdapter};
use maos_spirit_abi::identity::SpiritRole;
use orchestrator::{Orchestrator, DELEGATION_CONSENT_INTENT};

#[path = "../../../tests/harness/fixtures.rs"]
mod fixtures;
#[path = "../../../tests/harness/t3_substrate.rs"]
mod t3_substrate;

fn add_t3_environment(command: &mut Command) {
    for key in [
        "MAOS_T3_RUNTIME",
        "MAOS_T3_IMAGE_LOCK_PATH",
        "MAOS_T3_IMAGE_TRUST_ANCHOR_PUB_HEX",
        "XDG_RUNTIME_DIR",
        "DBUS_SESSION_BUS_ADDRESS",
    ] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
}
#[path = "../../../tests/harness/doorless_home.rs"]
mod doorless_home;

const LISTEN_TIMEOUT: Duration = Duration::from_secs(90);
const LISTENING_MARKER: &str = "cohort-a2a-daemon listening on ";
const NONCE_A: u64 = 0x2B_A;
const NONCE_B: u64 = 0x2B_B;
const OUTCOME_LABELS: [&str; 6] = [
    "completed",
    "not_completed:process_crash",
    "not_completed:no_completion_marker",
    "not_completed:turn_failed",
    "not_completed:no_effect_evidence",
    "not_completed:permission_denied",
];

struct Fixture {
    dir: PathBuf,
    manifest: PathBuf,
    manifest_b: PathBuf,
    authority: SigningKey,
    a_cert: PathBuf,
    a_key: PathBuf,
    a_fingerprint: String,
    b_cert: PathBuf,
    b_key: PathBuf,
    b_fingerprint: String,
    worker_manifest: PathBuf,
    host_a_log: PathBuf,
    host_b_log: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A daemon has no graceful one-shot exit. Dropping the guard reaps it even when
/// an assertion before the explicit teardown unwinds the test.
struct RunningDaemon(Child, Option<std::rc::Rc<FixtureBoot>>);

impl RunningDaemon {
    fn kill_and_reap(&mut self) -> std::io::Result<std::process::ExitStatus> {
        let _ = self.0.kill();
        if let Some(boot) = &self.1 {
            // Child::wait is the first point where this PID can be reused.
            boot.frozen.get_or_init(|| boot.scan());
        }
        self.0.wait()
    }
}

impl Drop for RunningDaemon {
    fn drop(&mut self) {
        let _ = self.kill_and_reap();
    }
}

fn signing_key() -> SigningKey {
    SigningKey::from_bytes(&[0x2B; 32])
}

fn authority_key_hex(key: &SigningKey) -> String {
    hex::encode(key.verifying_key().to_bytes())
}

/// Each identity needs its own directory: `mint_pems` deliberately uses stable
/// file names, while the two listeners must present different real leaves.
fn mint_pems(dir: &Path) -> (PathBuf, PathBuf, String) {
    std::fs::create_dir_all(dir).expect("create identity directory");
    let key = rcgen::KeyPair::generate().expect("rcgen keypair");
    let params =
        rcgen::CertificateParams::new(vec!["127.0.0.1".to_string()]).expect("rcgen parameters");
    let cert = params
        .self_signed(&key)
        .expect("rcgen self-signed certificate");
    let fingerprint = PeerCertFingerprint::from_cert_der(cert.der().as_ref()).to_string();
    let cert_path = dir.join("own.cert.pem");
    let key_path = dir.join("own.key.pem");
    std::fs::write(&cert_path, cert.pem()).expect("write certificate pem");
    std::fs::write(&key_path, key.serialize_pem()).expect("write private key pem");
    (cert_path, key_path, fingerprint)
}

/// Each daemon's manifest declares only its OWN host (boot admission requires
/// the local host to be a declared member) and its real leaf. The OTHER host's
/// id intentionally does NOT appear in a daemon's manifest: it is the ADR-012
/// bilateral J1 peer declared only in the operator's A2APeerConfig, so the
/// cohort gate defers rather than demanding a manifest-version stamp from it.
fn signed_manifest(
    key: &SigningKey,
    own_host: &str,
    a_fingerprint: &str,
    b_fingerprint: &str,
) -> String {
    use maos_cohort::{
        CohortAuthority, CohortManifest, CohortMember, ConsentMatrix, ManifestSignature, TeamEntry,
        COHORT_SCHEMA_V4, RESERVED_INTENT_HALT_RECEIPT, RESERVED_INTENT_REISSUE,
    };
    use maos_domain::ports::registry::SpiritId;
    use maos_domain::region::Region;
    use maos_domain::team::TeamId;

    toml::to_string(
        &CohortManifest {
            schema_version: COHORT_SCHEMA_V4,
            cohort_id: "j1-crosshost-2b".to_string(),
            version: 1,
            authority: CohortAuthority {
                threshold: 1,
                keys: vec![authority_key_hex(key)],
            },
            members: [
                CohortMember {
                    host_id: delegation::FROM_HOST.to_string(),
                    fingerprint: a_fingerprint.to_string(),
                    roles: vec!["worker".to_string()],
                    team: Some(TeamId::new("team-a").expect("valid team id")),
                },
                CohortMember {
                    host_id: delegation::TO_HOST.to_string(),
                    fingerprint: b_fingerprint.to_string(),
                    roles: vec!["worker".to_string()],
                    team: Some(TeamId::new("team-b").expect("valid team id")),
                },
            ]
            .into_iter()
            .filter(|member| member.host_id == own_host)
            .collect(),
            consent: ConsentMatrix::default(),
            reserved_intents: vec![
                RESERVED_INTENT_REISSUE.to_string(),
                RESERVED_INTENT_HALT_RECEIPT.to_string(),
            ],
            t_stale_secs: 120,
            teams: Some(vec![
                TeamEntry {
                    team_id: TeamId::new("team-a").expect("valid team id"),
                    region: Region::canonicalize("region-a").expect("valid region"),
                    datname: "maos_team_a".to_string(),
                    members: vec![SpiritId::from("spirit-a")],
                },
                TeamEntry {
                    team_id: TeamId::new("team-b").expect("valid team id"),
                    region: Region::canonicalize("region-b").expect("valid region"),
                    datname: "maos_team_b".to_string(),
                    members: vec![SpiritId::from("spirit-b")],
                },
            ]),
            signature: ManifestSignature { sig: String::new() },
            cross_team_consent: Vec::new(),
        }
        .signed_with(key),
    )
    .expect("serialize signed cohort manifest")
}

fn write_worker_manifest(dir: &Path) -> PathBuf {
    let path = dir.join("host-b-worker.toml");
    // The built-in host grant names this fixture image exactly, so this proof
    // cannot accidentally depend on a machine-local MAOS_HOST_GRANTS file.
    std::fs::write(
        &path,
        "[cli_wrapper]\ncommand = \"worker-cli-fixture\"\nargv_prefix = [\"--maos-worker\"]\n\
         output_shape_version = \"1.0.0\"\nskill_bundle = [\"maos-bridge\"]\n\
         recovery_policy = \"respawn_fresh\"\n\n[cli_wrapper.posture]\n\
         stdio_shape = \"ndjson_over_stdio\"\ncontrol_channel = \"signals\"\n\
         shutdown_signal = \"SIGTERM\"\n\n[sandbox]\ntier = \"T3\"\n\n\
         [author]\nname = \"MAOS Project\"\n",
    )
    .expect("write worker manifest");
    path
}

fn fixture(tag: &str) -> Fixture {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("maos-two-host-2b-{tag}-{nonce}"));
    std::fs::create_dir_all(&dir).expect("create fixture directory");
    let (a_cert, a_key, a_fingerprint) = mint_pems(&dir.join("host-a"));
    let (b_cert, b_key, b_fingerprint) = mint_pems(&dir.join("host-b"));
    let authority = signing_key();
    let manifest = dir.join("cohort.toml");
    std::fs::write(
        &manifest,
        signed_manifest(
            &authority,
            delegation::FROM_HOST,
            &a_fingerprint,
            &b_fingerprint,
        ),
    )
    .expect("write cohort manifest");
    let manifest_b = dir.join("cohort-b.toml");
    std::fs::write(
        &manifest_b,
        signed_manifest(
            &authority,
            delegation::TO_HOST,
            &a_fingerprint,
            &b_fingerprint,
        ),
    )
    .expect("write host B cohort manifest");
    let worker_manifest = write_worker_manifest(&dir);
    Fixture {
        host_a_log: dir.join("host-a.transparency.sqlite"),
        host_b_log: dir.join("host-b.transparency.sqlite"),
        dir,
        manifest,
        manifest_b,
        authority,
        a_cert,
        a_key,
        a_fingerprint,
        b_cert,
        b_key,
        b_fingerprint,
        worker_manifest,
    }
}

fn fingerprint_toml(fingerprint: &str) -> String {
    let hex = fingerprint
        .strip_prefix("sha256:")
        .expect("minted fingerprint has sha256 prefix");
    format!("{{ algo = 'sha256', hex = '{hex}' }}")
}

/// The daemon config uses a real pin in both directions. Host B never dials A
/// in this proof, but its peer entry is still required so verified intake can
/// select A's accept allowlist by the TLS-bound source identity.
fn write_daemon_config(
    fixture: &Fixture,
    host: &str,
    cert: &Path,
    private_key: &Path,
    peer_id: &str,
    peer_fingerprint: &str,
    peer_nonce: u64,
    peer_endpoint: &str,
    include_worker_manifest: bool,
) -> PathBuf {
    let worker_manifest = include_worker_manifest
        .then(|| {
            format!(
                "worker_manifest = '{}'\n",
                fixture.worker_manifest.display()
            )
        })
        .unwrap_or_default();

    let peer_fingerprint = fingerprint_toml(peer_fingerprint);
    let config = format!(
        "manifest_path = '{manifest}'\nauthority_keys = ['{authority}']\n\
         local_host = '{host}'\ncontrol_spirit = 'orchestrator'\n{worker_manifest}\n\
         [[peers]]\npeer_id = '{peer_id}'\nendpoint = '{peer_endpoint}'\n\
         cert_fingerprint = {peer_fingerprint}\nsend_allowlist = ['{intent}']\n\
         accept_allowlist = ['{intent}']\n\n[tcp]\nlisten_addr = '127.0.0.1:0'\n\
         own_cert_chain = '{cert}'\nown_private_key = '{private_key}'\n\
         peer_pins = [{{ peer_id = '{peer_id}', fingerprint = {peer_fingerprint}, boot_nonce = {peer_nonce} }}]\n\n\
         [digest_summary]\nframes = 0\nhalts = 0\nconflicts = 0\n",
        manifest = if host == delegation::TO_HOST {
            fixture.manifest_b.display()
        } else {
            fixture.manifest.display()
        },
        authority = authority_key_hex(&fixture.authority),
        intent = DELEGATION_CONSENT_INTENT,
        cert = cert.display(),
        private_key = private_key.display(),
    );
    let path = fixture.dir.join(format!("{host}.daemon.toml"));
    std::fs::write(&path, config).expect("write daemon config");
    path
}

fn target_debug_path() -> std::ffi::OsString {
    fixtures::path_with_profile()
}

/// `maos` resolves `worker-cli-fixture` beside its own executable, and the
/// in-process host-B tests resolve it beside THIS test executable; the prebuilt
/// fixture must already sit in this test's profile directory and is linked
/// beside the test executable.
static WORKER_FIXTURE_PRESENT: LazyLock<()> = LazyLock::new(|| {
    fixtures::profile_binary_beside_test("worker-cli-fixture");
});

fn ensure_fixture_binary() {
    LazyLock::force(&WORKER_FIXTURE_PRESENT);
}

/// A daemon boot that claims no Worker quota pool: originators and
/// manifest-less (no intake sink) hosts never spawn a Worker.
fn daemon_command(config: &Path, audit_db: &Path, boot_nonce: u64) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_maos"));
    command
        .env_clear()
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .env("MAOS_ONE_SHOT", "cohort-a2a-daemon")
        .envs(maos_bin::outbound_io::cohort_declaration_env(&config))
        .env("MAOS_COHORT_DAEMON_CONFIG", config)
        .env("MAOS_AUDIT_DB", audit_db)
        .env("MAOS_OLLAMA_URL", "skip")
        .env("MAOS_TEST_BOOT_NONCE", boot_nonce.to_string())
        .env(
            "HOME",
            t3_substrate::isolated_runtime_home(&doorless_home::fresh_home()),
        )
        .env("PATH", target_debug_path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    add_t3_environment(&mut command);
    command
}

/// A daemon boot for host B with a Worker manifest: only this variant claims
/// the quota pool keyed by `audit_db`, so a restart over the same audit path
/// reuses the same claim.
fn worker_daemon_command(config: &Path, audit_db: &Path, boot_nonce: u64) -> Command {
    let mut command = daemon_command(config, audit_db, boot_nonce);
    t3_substrate::configure_workspace(&mut command, audit_db);
    command
}

/// A booted daemon plus the reader-completion flags of its two captured pipes,
/// so a caller can reap the process and then know its output is complete.
struct BootedDaemon {
    daemon: RunningDaemon,
    port: u16,
    stdout: Arc<Mutex<String>>,
    stderr: Arc<Mutex<String>>,
    stdout_eof: Arc<AtomicBool>,
    stderr_eof: Arc<AtomicBool>,
}

impl BootedDaemon {
    /// Kill and reap the daemon, then wait until both readers reached EOF. A
    /// grandchild may keep a pipe open past the daemon's death, so after a
    /// bounded wait the output must at least be quiescent (unchanged across a
    /// settle window) before it is treated as complete.
    fn terminate_and_drain(&mut self) {
        self.daemon
            .kill_and_reap()
            .expect("reap the terminated daemon");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !(self.stdout_eof.load(Ordering::SeqCst) && self.stderr_eof.load(Ordering::SeqCst)) {
            if Instant::now() >= deadline {
                let length = || {
                    (
                        self.stdout.lock().expect("stdout capture lock").len(),
                        self.stderr.lock().expect("stderr capture lock").len(),
                    )
                };
                let before = length();
                thread::sleep(Duration::from_millis(500));
                assert_eq!(
                    before,
                    length(),
                    "daemon output was still arriving after the daemon was reaped"
                );
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Spawn and scrape only the daemon's stderr readiness line. The readers keep
/// both pipes draining after readiness so a later worker event cannot block B.
fn boot_until_listening(
    command: Command,
) -> Result<(RunningDaemon, u16, Arc<Mutex<String>>, Arc<Mutex<String>>), String> {
    let booted = boot_daemon(command)?;
    Ok((booted.daemon, booted.port, booted.stdout, booted.stderr))
}

fn boot_daemon(mut command: Command) -> Result<BootedDaemon, String> {
    let mut child = command
        .spawn()
        .map_err(|error| format!("spawn daemon: {error}"))?;
    let stderr = child.stderr.take().ok_or("daemon stderr is not piped")?;
    let stdout = child.stdout.take().ok_or("daemon stdout is not piped")?;
    let stderr_text = Arc::new(Mutex::new(String::new()));
    let stdout_text = Arc::new(Mutex::new(String::new()));
    let stderr_eof = Arc::new(AtomicBool::new(false));
    let stdout_eof = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<String>();
    let stderr_capture = Arc::clone(&stderr_text);
    let stderr_done = Arc::clone(&stderr_eof);
    thread::spawn(move || {
        let mut reader = BufReader::new(stderr);
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap_or_default() != 0 {
            stderr_capture
                .lock()
                .expect("stderr capture lock")
                .push_str(&line);
            let _ = tx.send(std::mem::take(&mut line));
        }
        stderr_done.store(true, Ordering::SeqCst);
    });
    let stdout_capture = Arc::clone(&stdout_text);
    let stdout_done = Arc::clone(&stdout_eof);
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap_or_default() != 0 {
            stdout_capture
                .lock()
                .expect("stdout capture lock")
                .push_str(&line);
            line.clear();
        }
        stdout_done.store(true, Ordering::SeqCst);
    });

    let deadline = Instant::now() + LISTEN_TIMEOUT;
    let mut seen = String::new();
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(line) => {
                seen.push_str(&line);
                if let Some(port) = line
                    .split_once(LISTENING_MARKER)
                    .and_then(|(_, address)| address.trim().rsplit(':').next())
                    .and_then(|port| port.parse::<u16>().ok())
                {
                    return Ok(BootedDaemon {
                        daemon: RunningDaemon(child, None),
                        port,
                        stdout: stdout_text,
                        stderr: stderr_text,
                        stdout_eof,
                        stderr_eof,
                    });
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                    return Err(format!(
                        "daemon exited before listening ({status}); stderr:\n{seen}"
                    ));
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(format!(
        "daemon never printed the listening line within {LISTEN_TIMEOUT:?}; stderr:\n{seen}"
    ))
}

fn wait_for_output(
    stdout: &Arc<Mutex<String>>,
    stderr: &Arc<Mutex<String>>,
    needle: &str,
) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let combined = format!(
            "{}{}",
            stdout.lock().expect("stdout capture lock"),
            stderr.lock().expect("stderr capture lock")
        );
        if combined.contains(needle) || Instant::now() >= deadline {
            return combined;
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn event_frame_id(output: &str, event: Option<&str>) -> [u8; 16] {
    let value = output
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .find(|value| {
            event.is_none_or(|expected| {
                value.get("event").and_then(|v| v.as_str()) == Some(expected)
            }) && value.get("frame_id").and_then(|v| v.as_str()).is_some()
        })
        .unwrap_or_else(|| panic!("missing frame-id event {event:?}; output:\n{output}"));
    let hex_id = value["frame_id"].as_str().expect("frame_id string");
    let bytes = hex::decode(hex_id).expect("frame_id hex");
    bytes.try_into().expect("frame_id must be sixteen bytes")
}

fn log_has_frame(db: &Path, frame_id: [u8; 16]) -> bool {
    let connection = rusqlite::Connection::open(db).expect("open transparency log");
    connection
        .query_row(
            "SELECT frame_id FROM transparency_log WHERE frame_id = ?1",
            rusqlite::params![&frame_id[..]],
            |_| Ok(()),
        )
        .is_ok()
}

fn log_frame_count(db: &Path, frame_id: [u8; 16]) -> i64 {
    let connection = rusqlite::Connection::open(db).expect("open transparency log");
    connection
        .query_row(
            "SELECT count(*) FROM transparency_log WHERE frame_id = ?1",
            rusqlite::params![&frame_id[..]],
            |row| row.get(0),
        )
        .expect("count transparency rows")
}

/// The `spirit_pid` a journaled row carries (20-3c AC6).
fn log_spirit_pid(db: &Path, frame_id: [u8; 16]) -> i64 {
    let connection = rusqlite::Connection::open(db).expect("open transparency log");
    connection
        .query_row(
            "SELECT spirit_pid FROM transparency_log WHERE frame_id = ?1",
            rusqlite::params![&frame_id[..]],
            |row| row.get(0),
        )
        .expect("read the row's spirit pid")
}

/// §A6 review P9 — prove the OPERATOR-SELECTED fixture worker actually ran.
/// Keyed on the fixture's deterministic stdout marker in a journaled
/// `CliSubprocessOutput` payload, never on `kind` (H9: kind is a contaminated
/// oracle) and never on a log line the daemon itself printed.
fn log_count_payloads_containing(db: &Path, needle: &str) -> i64 {
    let connection = rusqlite::Connection::open(db).expect("open transparency log");
    connection
        .query_row(
            "SELECT count(*) FROM transparency_log WHERE payload_redacted LIKE '%' || ?1 || '%'",
            rusqlite::params![needle],
            |row| row.get(0),
        )
        .expect("count payload rows")
}

fn log_payload(db: &Path, frame_id: [u8; 16]) -> Vec<u8> {
    let connection = rusqlite::Connection::open(db).expect("open transparency log");
    connection
        .query_row(
            "SELECT payload_redacted FROM transparency_log WHERE frame_id = ?1",
            rusqlite::params![&frame_id[..]],
            |row| row.get(0),
        )
        .expect("outcome row payload")
}

fn run_host_a(config: &Path, audit_db: &Path) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_maos"));
    command
        .env_clear()
        .args([
            "run",
            "spirits/topologies/j1-founder-loop-crosshost.toml",
            "--once",
        ])
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .envs(maos_bin::outbound_io::cohort_declaration_env(&config))
        .env("MAOS_COHORT_DAEMON_CONFIG", config)
        .env("MAOS_AUDIT_DB", audit_db)
        .env("MAOS_OLLAMA_URL", "skip")
        .env("MAOS_TEST_BOOT_NONCE", NONCE_A.to_string())
        .env(
            "HOME",
            t3_substrate::isolated_runtime_home(&doorless_home::fresh_home()),
        )
        .env(
            "MAOS_DELEGATED_GOAL",
            "hermetic mechanism probe — the delegation recording is the assertion, not this goal",
        )
        .env("PATH", target_debug_path());
    add_t3_environment(&mut command);
    command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn host A")
        .wait_with_output()
        .expect("wait for host A")
}

fn host_a_config(fixture: &Fixture, port_b: u16) -> PathBuf {
    write_daemon_config(
        fixture,
        delegation::FROM_HOST,
        &fixture.a_cert,
        &fixture.a_key,
        delegation::TO_HOST,
        &fixture.b_fingerprint,
        NONCE_B,
        &format!("tls://127.0.0.1:{port_b}"),
        false,
    )
}

fn host_b_config(fixture: &Fixture, worker_manifest: bool) -> PathBuf {
    write_daemon_config(
        fixture,
        delegation::TO_HOST,
        &fixture.b_cert,
        &fixture.b_key,
        delegation::FROM_HOST,
        &fixture.a_fingerprint,
        NONCE_A,
        "tls://127.0.0.1:1",
        worker_manifest,
    )
}

#[test]
fn two_daemon_delegation_is_joined_on_the_same_sixteen_bytes() {
    if !t3_substrate::require_t3("two-host delegation Worker") {
        return;
    }
    ensure_fixture_binary();
    let fixture = fixture("crossing");
    let b_config = host_b_config(&fixture, true);
    let (host_b, port_b, b_stdout, b_stderr) = boot_until_listening(worker_daemon_command(
        &b_config,
        &fixture.host_b_log,
        NONCE_B,
    ))
    .unwrap_or_else(|error| panic!("host B failed to boot: {error}"));
    let output = run_host_a(&host_a_config(&fixture, port_b), &fixture.host_a_log);
    let host_a_stdout = String::from_utf8_lossy(&output.stdout);
    let host_a_stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "host A failed: {host_a_stderr}");
    assert!(
        host_a_stdout.contains("\"transport\":\"cross-host-tcp-mtls\""),
        "host A must report verified TCP routing; stdout:\n{host_a_stdout}"
    );
    assert!(
        host_a_stdout.contains("topology_worker_delegated_offhost")
            && host_a_stdout.contains("\"local_worker_spawned\":false"),
        "host A must not also spawn the worker; stdout:\n{host_a_stdout}"
    );
    let host_a_frame_id = event_frame_id(&host_a_stdout, Some("delegation_routed"));
    let host_b_output = wait_for_output(&b_stdout, &b_stderr, "host_b_delegation_served");
    assert!(
        host_b_output.contains("host_b_delegation_served"),
        "host B never served the received delegation; output:\n{host_b_output}"
    );
    let host_b_frame_id = event_frame_id(&host_b_output, Some("host_b_delegation_served"));
    assert_eq!(
        host_a_frame_id, host_b_frame_id,
        "the crossing is proven in two logs only when both Hosts retain the same sixteen-byte id"
    );
    assert!(log_has_frame(&fixture.host_a_log, host_a_frame_id));
    assert!(log_has_frame(&fixture.host_b_log, host_b_frame_id));

    let outcome_id = DelegationLeg::outcome_frame_id(host_b_frame_id);
    let payload = String::from_utf8(log_payload(&fixture.host_b_log, outcome_id))
        .expect("outcome payload is UTF-8 JSON");
    assert!(
        OUTCOME_LABELS.iter().any(|label| payload.contains(label)),
        "host B outcome must carry a WorkerCompletion label; payload: {payload}"
    );
    // 20-3c AC6 — host A's emit row names the admitted Orchestrator that emitted
    // it; host B's verified-peer intake and root-minted outcome rows stay pid 0
    // (never a fabricated local pid for a remote sender).
    assert_ne!(
        log_spirit_pid(&fixture.host_a_log, host_a_frame_id),
        0,
        "host A's emit row must name its admitted emitter"
    );
    assert_eq!(log_spirit_pid(&fixture.host_b_log, host_b_frame_id), 0);
    assert_eq!(log_spirit_pid(&fixture.host_b_log, outcome_id), 0);
    // §A6 review P9 — the worker must be THE fixture this manifest selects.
    // A different host-granted worker that happens to emit a valid completion
    // label would otherwise keep AC1.6 green; only the fixture's deterministic
    // marker in a journaled output row pins the operator's choice.
    assert!(
        log_count_payloads_containing(&fixture.host_b_log, "worker: task complete") >= 1,
        "host B must have journaled the fixture worker's completion marker — some other \
         worker answered the delegation"
    );
    drop(host_b);
}

#[test]
fn sink_uninstalled_acks_but_does_not_admit_or_serve_the_frame() {
    let fixture = fixture("sink-uninstalled");
    let b_config = host_b_config(&fixture, false);
    let (mut host_b, port_b, b_stdout, b_stderr) =
        boot_until_listening(daemon_command(&b_config, &fixture.host_b_log, NONCE_B))
            .unwrap_or_else(|error| panic!("host B failed to boot: {error}"));
    let output = run_host_a(&host_a_config(&fixture, port_b), &fixture.host_a_log);
    let host_a_stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && host_a_stdout.contains("\"transport\":\"cross-host-tcp-mtls\""),
        "without an intake sink the receiver still ACKs; stderr:\n{}\nstdout:\n{host_a_stdout}",
        String::from_utf8_lossy(&output.stderr)
    );
    let frame_id = event_frame_id(&host_a_stdout, Some("delegation_routed"));
    let host_b_output = wait_for_output(&b_stdout, &b_stderr, "never-present-marker");
    assert!(
        !host_b_output.contains("host_b_delegation_served"),
        "an uninstalled sink must not claim it served a frame; output:\n{host_b_output}"
    );
    assert!(
        !log_has_frame(&fixture.host_b_log, frame_id),
        "the ACK-and-drop control must leave no received frame row"
    );
    // §A6 review P14 — the control's "no served event" reading must not be
    // satisfiable by a DEAD daemon. A crashed host B also produces no event;
    // only a live one proves the sink's absence is why nothing was served.
    assert!(
        host_b.0.try_wait().expect("poll host B liveness").is_none(),
        "host B must still be alive — an ACK-and-drop receiver, not a crash"
    );
    drop(host_b);
}

/// Zero Worker starts for the daemon with this pid: no private spawn directory
/// or creation receipt, no durable `SandboxApplied` in B's lifecycle journal,
/// and no `cli_wrapper_loaded` in its output.
fn assert_no_start(
    custody: &ExactContainerCustody,
    lifecycle: &Path,
    pid: u32,
    stdout: &Arc<Mutex<String>>,
) {
    assert!(
        custody.spawn_dirs(pid).is_empty(),
        "B created a Worker spawn directory"
    );
    assert!(
        custody.private_cids(pid).is_empty(),
        "B holds a container creation receipt"
    );
    assert!(
        sandbox_applied_container_ids(lifecycle).is_empty(),
        "B's durable lifecycle journal records a Worker sandbox"
    );
    assert!(!stdout
        .lock()
        .expect("stdout capture lock")
        .contains("\"event\":\"cli_wrapper_loaded\""));
}

/// Signed-OCI T3 pre-launch witness (AC1). Host B is a REAL mTLS daemon fed by
/// the real Host A emitter. B's debug-only cut hook
/// (`MAOS_TEST_J1_CUT_AFTER_WRITTEN=1`) parks it after the assignment is durably
/// written and before any Worker launch; the test kills that B, restarts it with
/// fresh boot nonces over the same owned MAOS_HOME while A is offline (a genuine
/// non-success: the orphan stays owed and unsettled), lets the audit retention
/// path expire the payload rows, and only then brings A back. The orphan receipt
/// is settled, a replayed notice dedupes to the same receipt id, and a wrong
/// peer is refused. Zero Worker starts are proven from B's durable lifecycle
/// journal and from B's private container-custody state.
#[test]
fn j1_committed_assignment_survives_receiver_kill_without_a_worker_launch() {
    if !t3_substrate::require_t3("two-host pre-launch crash witness") {
        return;
    }
    assert!(
        cfg!(debug_assertions),
        "the MAOS_TEST_J1_CUT_AFTER_WRITTEN hook exists only in debug builds; run this witness unoptimized"
    );
    ensure_fixture_binary();
    let mut fixture = fixture("j1-crash-reconcile");
    fixture.host_a_log = fixture.dir.join("host-a/transparency.sqlite");
    // B's owned MAOS_HOME is shared by every B boot and distinct from A's.
    let b_home = fixture.dir.join("host-b-maos-home");
    std::fs::create_dir_all(b_home.join("audit")).expect("create B's audit directory");
    std::fs::create_dir_all(b_home.join("journal")).expect("create B's lifecycle directory");
    fixture.host_b_log = b_home.join("audit/transparency.sqlite");
    let b_lifecycle = b_home.join("journal/lifecycle.ndjson");

    let mut first_command =
        worker_daemon_command(&host_b_config(&fixture, true), &fixture.host_b_log, NONCE_B);
    first_command
        .env("MAOS_HOME", &b_home)
        .env("MAOS_TEST_J1_CUT_AFTER_WRITTEN", "1");
    // Declared before every daemon so it drops last: daemons are reaped first,
    // then exactly the CIDs found in their private state are removed.
    let mut custody = ExactContainerCustody::new(&first_command);
    let b_runtime_home = custody.home.clone();
    let mut first_b = custody
        .boot_b(first_command)
        .unwrap_or_else(|error| panic!("host B failed to boot: {error}"));
    let first_pid = first_b.daemon.0.id();

    let emit = run_host_a(&host_a_config(&fixture, first_b.port), &fixture.host_a_log);
    let emit_stdout = String::from_utf8_lossy(&emit.stdout);
    assert!(
        emit.status.success()
            && emit_stdout.contains("\"transport\":\"cross-host-tcp-mtls\"")
            && emit_stdout.contains("\"local_worker_spawned\":false"),
        "A must emit the assignment over real TLS without spawning locally; stderr:\n{}\nstdout:\n{emit_stdout}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let id = event_frame_id(&emit_stdout, Some("delegation_routed"));

    // The hook fires only after `accept_inbound` returned the written
    // assignment, and names that exact frame.
    let hook_deadline = Instant::now() + LISTEN_TIMEOUT;
    let cut_output = loop {
        let output = wait_for_output(
            &first_b.stdout,
            &first_b.stderr,
            "\"event\":\"j1_test_after_written\"",
        );
        if output.contains("\"event\":\"j1_test_after_written\"") {
            break output;
        }
        assert!(
            Instant::now() < hook_deadline,
            "B never reached the after-written cut; output:\n{output}"
        );
        assert!(
            first_b.daemon.0.try_wait().expect("poll host B").is_none(),
            "host B exited before the cut; output:\n{output}"
        );
    };
    assert_eq!(
        event_frame_id(&cut_output, Some("j1_test_after_written")),
        id
    );
    assert!(log_has_frame(&fixture.host_b_log, id));
    assert_eq!(log_frame_count(&fixture.host_b_log, id), 1);
    let outcome_id = DelegationLeg::outcome_frame_id(id);
    assert_eq!(log_frame_count(&fixture.host_b_log, outcome_id), 0);

    for _ in 0..10 {
        assert!(
            first_b.daemon.0.try_wait().expect("poll host B").is_none(),
            "B must stay parked at the cut, not exit"
        );
        assert_no_start(&custody, &b_lifecycle, first_pid, &first_b.stdout);
        thread::sleep(Duration::from_millis(100));
    }
    assert!(
        sandbox_applied_container_ids(&b_lifecycle).is_empty(),
        "no durable SandboxApplied may exist in B's lifecycle journal"
    );

    first_b.terminate_and_drain();
    assert_eq!(
        first_b
            .stdout
            .lock()
            .unwrap()
            .matches("\"event\":\"j1_test_after_written\"")
            .count(),
        1
    );
    assert_no_start(&custody, &b_lifecycle, first_pid, &first_b.stdout);
    assert_eq!(log_frame_count(&fixture.host_b_log, id), 1);
    assert_eq!(log_frame_count(&fixture.host_b_log, outcome_id), 0);

    // Reserve a local endpoint that cannot complete TLS; no unrelated process
    // can take the port while B is exercising the unavailable-origin path.
    let unavailable =
        std::net::TcpListener::bind("127.0.0.1:0").expect("reserve offline origin port");
    let offline_endpoint = format!(
        "tls://{}",
        unavailable.local_addr().expect("offline address")
    );
    let b_config = |endpoint: &str, peer_nonce: u64| {
        write_daemon_config(
            &fixture,
            delegation::TO_HOST,
            &fixture.b_cert,
            &fixture.b_key,
            delegation::FROM_HOST,
            &fixture.a_fingerprint,
            peer_nonce,
            endpoint,
            true,
        )
    };
    let restart_command = |config: &Path, boot_nonce: u64| {
        let mut command = worker_daemon_command(config, &fixture.host_b_log, boot_nonce);
        command
            .env("MAOS_HOME", &b_home)
            .env("HOME", &b_runtime_home);
        command
    };
    let mut offline_b = custody
        .boot_b(restart_command(
            &b_config(&offline_endpoint, NONCE_A),
            NONCE_B + 1,
        ))
        .expect("restart B with a fresh nonce while A is offline");
    let offline_pid = offline_b.daemon.0.id();
    wait_for_frame(&fixture.host_b_log, delegation::orphan_owed_frame_id(id));
    // Non-success control: with the origin unreachable the obligation stays
    // owed and is never settled, and the restart starts no Worker.
    for _ in 0..10 {
        assert_eq!(
            log_frame_count(&fixture.host_b_log, delegation::orphan_settled_frame_id(id)),
            0
        );
        assert_no_start(&custody, &b_lifecycle, offline_pid, &offline_b.stdout);
        thread::sleep(Duration::from_millis(100));
    }
    offline_b.terminate_and_drain();
    drop(unavailable);
    assert_no_start(&custody, &b_lifecycle, offline_pid, &offline_b.stdout);
    assert!(!offline_b
        .stdout
        .lock()
        .unwrap()
        .contains("host_b_delegation_served"));
    assert_eq!(log_frame_count(&fixture.host_b_log, id), 1);
    assert_eq!(log_frame_count(&fixture.host_b_log, outcome_id), 0);
    assert_eq!(
        log_frame_count(&fixture.host_b_log, delegation::orphan_settled_frame_id(id)),
        0
    );
    assert_eq!(
        log_frame_count(
            &fixture.host_a_log,
            delegation::orphan_recorded_frame_id(id)
        ),
        0
    );

    // Exercise the real rotation/expiry path on two private databases. Routing
    // obligations and receipts are control state, not retained payloads.
    expire_j1_fixture_audit(&fixture.host_a_log, NONCE_A);
    expire_j1_fixture_audit(&fixture.host_b_log, NONCE_B + 1);
    assert_eq!(log_frame_count(&fixture.host_a_log, id), 0);
    assert_eq!(log_frame_count(&fixture.host_b_log, id), 0);

    let a_config = write_daemon_config(
        &fixture,
        delegation::FROM_HOST,
        &fixture.a_cert,
        &fixture.a_key,
        delegation::TO_HOST,
        &fixture.b_fingerprint,
        NONCE_B + 2,
        "tls://127.0.0.1:1",
        false,
    );
    let a_config_text = std::fs::read_to_string(&a_config).expect("read A's daemon config");
    std::fs::write(
        &a_config,
        a_config_text.replace(
            "control_spirit = 'orchestrator'",
            "control_spirit = 'control'",
        ),
    )
    .expect("keep the daemon control identity distinct from the original J1 sender");
    let mut origin = boot_daemon(daemon_command(&a_config, &fixture.host_a_log, NONCE_A))
        .expect("boot A against its existing journal");
    let mut receiver = custody
        .boot_b(restart_command(
            &b_config(&format!("tls://127.0.0.1:{}", origin.port), NONCE_A),
            NONCE_B + 2,
        ))
        .expect("boot B with the original origin reachable");
    let receiver_pid = receiver.daemon.0.id();
    let receipt = delegation::orphan_recorded_frame_id(id);
    wait_for_frame(&fixture.host_b_log, delegation::orphan_settled_frame_id(id));
    assert_eq!(log_frame_count(&fixture.host_a_log, receipt), 1);
    assert!(
        String::from_utf8_lossy(&log_payload(&fixture.host_a_log, receipt)).contains("orphaned")
    );
    let published = wait_for_output(
        &origin.stdout,
        &origin.stderr,
        "\"event\":\"task.orphaned\"",
    );
    assert_eq!(event_frame_id(&published, Some("task.orphaned")), id);
    for _ in 0..10 {
        assert_no_start(&custody, &b_lifecycle, receiver_pid, &receiver.stdout);
        thread::sleep(Duration::from_millis(100));
    }
    receiver.terminate_and_drain();
    origin.terminate_and_drain();
    assert_no_start(&custody, &b_lifecycle, receiver_pid, &receiver.stdout);
    assert_eq!(log_frame_count(&fixture.host_b_log, id), 0);
    assert_eq!(log_frame_count(&fixture.host_b_log, outcome_id), 0);
    assert!(
        sandbox_applied_container_ids(&b_lifecycle).is_empty(),
        "no durable SandboxApplied may exist in B's lifecycle journal"
    );
    assert!(!receiver
        .stdout
        .lock()
        .unwrap()
        .contains("host_b_delegation_served"));
    assert!(!receiver
        .stderr
        .lock()
        .unwrap()
        .contains("host B intake refused"));

    // The same notice can be retried after A commits but B loses the response.
    // A's real receipt implementation, over the reopened database, returns the
    // exact persisted record id both for the retry and for a further duplicate.
    {
        use maos_a2a_core::router::DelegationOrphanPort as _;
        use maos_spirit_abi::identity::HostId;
        maos_kernel_core::capability::cap_tokens::init_monotonic_base();
        let log = Arc::new(
            TransparencyLogAdapter::open(&fixture.host_a_log, NONCE_A + 1).expect("reopen A state"),
        );
        let outgoing = log
            .query_delegation_recovery_by_id(id)
            .expect("read persisted route")
            .expect("original assigned route survived audit expiry");
        let (_, route) = maos_iac::DelegationRoute::parse(&outgoing.correlation_id)
            .expect("parse original route");
        let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
        let iac = Arc::new(IacBusAdapter::new(mailbox, Arc::clone(&log)));
        let port =
            delegation::DelegationOrphanReceiver::new(&iac, HostId(delegation::FROM_HOST.into()));
        let notice = delegation::orphan_notice_frame(id, &route);
        let sender = HostId(delegation::TO_HOST.into());
        assert_eq!(
            port.record(&sender, &notice)
                .expect("accept retry of the same committed notice"),
            receipt,
            "the retry must return the exact persisted receipt id"
        );
        assert_eq!(
            port.record(&sender, &notice)
                .expect("accept a second duplicate"),
            receipt
        );
        // Non-success control on the real receiver: a notice from a peer other
        // than the assignment's destination is refused and writes nothing.
        assert!(port
            .record(&HostId("host-impostor".into()), &notice)
            .is_err());
        // Non-success control: a receiver constructed for an unrelated local
        // origin refuses the otherwise-valid notice and records no receipt.
        let unrelated =
            delegation::DelegationOrphanReceiver::new(&iac, HostId("host-unrelated-origin".into()));
        assert!(unrelated.record(&sender, &notice).is_err());
        assert_eq!(log_frame_count(&fixture.host_a_log, receipt), 1);
        let mut wrong_host_visits = Vec::new();
        delegation::visit_originator_orphan_receipts(
            &iac,
            &HostId("host-not-the-origin".into()),
            delegation::FROM_SPIRIT,
            |assignment_id| wrong_host_visits.push(assignment_id),
        )
        .expect("scan A's inbox as a different local host");
        assert!(
            wrong_host_visits.is_empty(),
            "a different local host must visit no orphan receipt"
        );
        let mut visited = Vec::new();
        delegation::visit_originator_orphan_receipts(
            &iac,
            &HostId(delegation::FROM_HOST.into()),
            delegation::FROM_SPIRIT,
            |assignment_id| visited.push(assignment_id),
        )
        .expect("scan A's originator inbox");
        assert_eq!(visited, vec![id]);
    }
    assert_eq!(log_frame_count(&fixture.host_a_log, receipt), 1);
    let (_reopened, _, reopened_stdout, reopened_stderr) =
        boot_until_listening(daemon_command(&a_config, &fixture.host_a_log, NONCE_A + 1))
            .expect("reopen A's originator inbox without emitting another assignment");
    let inbox = wait_for_output(
        &reopened_stdout,
        &reopened_stderr,
        "\"event\":\"j1_orphan_inbox\"",
    );
    assert_eq!(event_frame_id(&inbox, Some("j1_orphan_inbox")), id);
    eprintln!(
        "J1 crash witness: assignment={}, origin_receipt={}, confirmed_worker_launches=0",
        hex::encode(id),
        hex::encode(receipt)
    );
}

/// Host B's Worker for the post-launch witness: the existing fixture CLI's
/// `line-then-hang` mode prints its one acknowledgement line, flushes it, and
/// parks. Nothing is written or executed beyond that benign fixture scene.
fn write_parked_worker_manifest(dir: &Path) -> PathBuf {
    let path = dir.join("host-b-worker-parked.toml");
    std::fs::write(
        &path,
        "[cli_wrapper]\ncommand = \"worker-cli-fixture\"\n\
         argv_prefix = [\"--maos-worker\", \"--maos-fixture-mode=line-then-hang\"]\n\
         output_shape_version = \"1.0.0\"\nskill_bundle = [\"maos-bridge\"]\n\
         recovery_policy = \"respawn_fresh\"\n\n[cli_wrapper.posture]\n\
         stdio_shape = \"ndjson_over_stdio\"\ncontrol_channel = \"signals\"\n\
         shutdown_signal = \"SIGTERM\"\n\n[sandbox]\ntier = \"T3\"\n\n\
         [author]\nname = \"MAOS Project\"\n",
    )
    .expect("write parked worker manifest");
    path
}

fn valid_container_id(candidate: &str) -> bool {
    candidate.len() == 64 && candidate.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Custody for exactly the containers THIS test's Host B daemons created. The
/// authority is the per-spawn `--cidfile` the kernel's T3 `create` argv writes
/// into the daemon's own private worker state tree
/// (`egress::create_worker_state_root`: `<root>/process-<daemon pid>-<nonce>/
/// <spawn>/cid`), found by the daemon's exact pid and pre-boot root snapshot.
/// Stdout, labels and names are never authority for removal.
struct ExactContainerCustody {
    runtime: String,
    path: std::ffi::OsString,
    home: std::ffi::OsString,
    state_parents: std::rc::Rc<[PathBuf]>,
    boots: Vec<std::rc::Rc<FixtureBoot>>,
}

struct FixtureBoot {
    pid: u32,
    parents: std::rc::Rc<[PathBuf]>,
    before: std::collections::HashSet<PathBuf>,
    frozen: std::cell::OnceCell<CustodyEvidence>,
}

struct CustodyEvidence {
    dirs: Vec<PathBuf>,
    cids: Vec<String>,
}

impl ExactContainerCustody {
    fn new(daemon: &Command) -> Self {
        use std::os::unix::fs::MetadataExt as _;

        let env = |key: &str| {
            daemon
                .get_envs()
                .find(|(name, _)| *name == std::ffi::OsStr::new(key))
                .and_then(|(_, value)| value.map(std::ffi::OsStr::to_os_string))
                .unwrap_or_else(|| panic!("daemon command must carry {key}"))
        };
        // The daemon runs with a cleared environment, so its temp fallback is
        // `/tmp`; its preferred root is below the passed-through runtime dir.
        let mut state_parents = Vec::new();
        if let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR") {
            if !runtime_dir.is_empty() {
                state_parents.push(PathBuf::from(runtime_dir).join("maos-worker-state"));
            }
        }
        let euid = std::fs::metadata("/proc/self")
            .expect("read the effective uid")
            .uid();
        state_parents.push(PathBuf::from(format!("/tmp/maos-worker-state-{euid}")));
        Self {
            runtime: std::env::var("MAOS_T3_RUNTIME").expect("T3 runtime is provisioned"),
            path: env("PATH"),
            home: env("HOME"),
            state_parents: state_parents.into(),
            boots: Vec::new(),
        }
    }

    fn process_roots(&self) -> std::collections::HashSet<PathBuf> {
        let mut found = std::collections::HashSet::new();
        for parent in self.state_parents.iter() {
            let Ok(roots) = std::fs::read_dir(parent) else {
                continue;
            };
            found.extend(roots.flatten().map(|root| root.path()));
        }
        found
    }

    /// Snapshot the process roots, then launch this fixture B daemon and take
    /// custody of its effective pid with that snapshot as its exclusion set.
    /// Every fixture B launch MUST go through here.
    fn boot_b(&mut self, command: Command) -> Result<BootedDaemon, String> {
        let before = self.process_roots();
        let mut booted = boot_daemon(command)?;
        let boot = std::rc::Rc::new(FixtureBoot {
            pid: booted.daemon.0.id(),
            parents: self.state_parents.clone(),
            before,
            frozen: std::cell::OnceCell::new(),
        });
        booted.daemon.1 = Some(boot.clone());
        self.boots.push(boot);
        Ok(booted)
    }

    /// Bounded runtime client call; `None` means it could not run or timed out.
    fn run(&self, args: &[&str]) -> Option<(Option<i32>, String)> {
        let mut command = Command::new(&self.runtime);
        command
            .env_clear()
            .env("PATH", &self.path)
            .env("HOME", &self.home)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for key in ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"] {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }
        let mut child = command.spawn().ok()?;
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let mut text = String::new();
                    if let Some(mut out) = child.stdout.take() {
                        let _ = std::io::Read::read_to_string(&mut out, &mut text);
                    }
                    return Some((status.code(), text));
                }
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(25)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        }
    }

    fn is_running(&self, cid: &str) -> bool {
        assert!(valid_container_id(cid));
        matches!(
            self.run(&["inspect", "--format", "{{.State.Running}}", cid]),
            Some((Some(0), text)) if text.trim() == "true"
        )
    }

    /// Conservative: only an explicit absence counts as gone. Podman: exit 1 of
    /// `container exists`. Docker: a successful read-only listing filtered by
    /// this exact CID that contains no line equal to it. Transport errors,
    /// timeouts and any other exit are unknown, i.e. present.
    fn exists(&self, cid: &str) -> bool {
        assert!(valid_container_id(cid));
        if self.is_docker() {
            let filter = format!("id={cid}");
            return match self.run(&["ps", "-a", "-q", "--no-trunc", "--filter", &filter]) {
                // Explicitly missing only after a successful empty answer;
                // any line at all (expected or not) is present/unknown.
                Some((Some(0), text)) => text.lines().any(|line| !line.trim().is_empty()),
                _ => true,
            };
        }
        !matches!(self.run(&["container", "exists", cid]), Some((Some(1), _)))
    }

    fn is_docker(&self) -> bool {
        Path::new(&self.runtime)
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains("docker"))
    }

    fn spawn_dirs(&self, pid: u32) -> Vec<PathBuf> {
        self.boots
            .iter()
            .rfind(|boot| boot.pid == pid)
            .map_or_else(Vec::new, |boot| {
                boot.frozen
                    .get()
                    .map_or_else(|| boot.scan().dirs, |frozen| frozen.dirs.clone())
            })
    }

    fn private_cids(&self, pid: u32) -> Vec<String> {
        self.boots
            .iter()
            .rfind(|boot| boot.pid == pid)
            .map_or_else(Vec::new, |boot| {
                boot.frozen
                    .get()
                    .map_or_else(|| boot.scan().cids, |frozen| frozen.cids.clone())
            })
    }
}

impl FixtureBoot {
    fn scan(&self) -> CustodyEvidence {
        let prefix = format!("process-{}-", self.pid);
        let is_dir = |path: &Path| {
            std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_dir())
        };
        let mut dirs = Vec::new();
        for parent in self.parents.iter() {
            let Ok(roots) = std::fs::read_dir(parent) else {
                continue;
            };
            for root in roots.flatten() {
                let name = root.file_name();
                let Some(suffix) = name.to_str().and_then(|name| name.strip_prefix(&prefix)) else {
                    continue;
                };
                if suffix.len() != 8 || !suffix.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                    continue;
                }
                let root = root.path();
                if self.before.contains(&root) || !is_dir(&root) {
                    continue;
                }
                let Ok(children) = std::fs::read_dir(&root) else {
                    continue;
                };
                dirs.extend(
                    children
                        .flatten()
                        .map(|child| child.path())
                        .filter(|p| is_dir(p)),
                );
            }
        }
        let cids = dirs
            .iter()
            .filter_map(|dir| {
                let path = dir.join("cid");
                let metadata = std::fs::symlink_metadata(&path).ok()?;
                if !metadata.file_type().is_file() || metadata.len() > 65 {
                    return None;
                }
                let file = std::fs::File::open(&path).ok()?;
                let mut text = String::new();
                std::io::Read::read_to_string(&mut std::io::Read::take(file, 66), &mut text)
                    .ok()?;
                let cid = text.strip_suffix('\n').unwrap_or(&text);
                valid_container_id(cid).then(|| cid.to_owned())
            })
            .collect();
        CustodyEvidence { dirs, cids }
    }
}

impl ExactContainerCustody {
    /// Remove exactly this CID and prove it is gone.
    fn remove_exact(&self, cid: &str) -> Result<(), String> {
        assert!(valid_container_id(cid));
        if !self.exists(cid) {
            return Ok(());
        }
        let _ = if self.is_docker() {
            self.run(&["rm", "--force", "--volumes", cid])
        } else {
            self.run(&["rm", "--force", "--volumes", "--time=0", cid])
        };
        if self.exists(cid) {
            Err(format!("container {cid} could not be removed"))
        } else {
            Ok(())
        }
    }

    /// Remove every CID found in the watched daemons' private state; returns
    /// the failures.
    fn reclaim(&self) -> Vec<String> {
        self.boots
            .iter()
            .filter_map(|boot| boot.frozen.get())
            .flat_map(|evidence| evidence.cids.iter())
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .filter_map(|cid| self.remove_exact(cid).err())
            .collect()
    }
}

impl Drop for ExactContainerCustody {
    fn drop(&mut self) {
        // Daemons are reaped before this guard drops; the second pass catches a
        // `create` client that finished only after its daemon died.
        for pass in 0..2 {
            if pass == 1 {
                thread::sleep(Duration::from_millis(500));
            }
            for failure in self.reclaim() {
                eprintln!("container custody cleanup failed: {failure}");
            }
        }
    }
}

fn wait_for_worker_loaded(
    daemon: &mut RunningDaemon,
    stdout: &Arc<Mutex<String>>,
    stderr: &Arc<Mutex<String>>,
) -> serde_json::Value {
    let deadline = Instant::now() + LISTEN_TIMEOUT;
    loop {
        let text = stdout.lock().expect("stdout capture lock").clone();
        if let Some(event) = text
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .find(|value| value["event"] == "cli_wrapper_loaded")
        {
            return event;
        }
        assert!(
            daemon.0.try_wait().expect("poll host B").is_none(),
            "host B exited before its Worker launched; stdout:\n{text}\nstderr:\n{}",
            stderr.lock().expect("stderr capture lock")
        );
        assert!(
            Instant::now() < deadline,
            "host B never launched its Worker; stdout:\n{text}\nstderr:\n{}",
            stderr.lock().expect("stderr capture lock")
        );
        thread::sleep(Duration::from_millis(50));
    }
}

/// Container ids of every durable `SandboxApplied` entry in B's lifecycle
/// journal (`$MAOS_HOME/journal/lifecycle.ndjson`); an entry whose report cannot
/// be decoded yields a marker that no real CID equals.
fn sandbox_applied_container_ids(journal: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(journal) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter_map(|entry| {
            let lifecycle = entry.get("Lifecycle").unwrap_or(&entry);
            if lifecycle["lifecycle_event"] != "SandboxApplied" {
                return None;
            }
            let report = match &lifecycle["payload"] {
                serde_json::Value::Array(_) => {
                    serde_json::from_value::<Vec<u8>>(lifecycle["payload"].clone())
                        .ok()
                        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
                }
                other => Some(other.clone()),
            };
            Some(
                report
                    .and_then(|report| report["container_id"].as_str().map(str::to_owned))
                    .unwrap_or_else(|| "<undecodable>".to_owned()),
            )
        })
        .collect()
}

/// Signed-OCI T3 post-launch witness. The cut is AFTER a real Worker container
/// is live and BEFORE any verdict: B's daemon is killed (only that private
/// receiver; the Worker's container stays under this test's exact-CID custody),
/// then restarted over the same owned MAOS_HOME/journal with A reachable. The
/// restart must owe and settle one `task.orphaned` at A, launch no second
/// Worker, and write no outcome.
#[test]
fn j1_post_launch_t3_receiver_kill_before_verdict_is_orphaned_without_second_launch() {
    if !t3_substrate::require_t3("two-host post-launch crash witness") {
        return;
    }
    ensure_fixture_binary();
    let mut fixture = fixture("j1-post-launch");
    fixture.host_a_log = fixture.dir.join("host-a/transparency.sqlite");
    // B's owned MAOS_HOME, shared by its first and restarted daemons and
    // distinct from A's: it places B's journal, lifecycle journal and pin file.
    let b_home = fixture.dir.join("host-b-maos-home");
    std::fs::create_dir_all(b_home.join("audit")).expect("create B's audit directory");
    std::fs::create_dir_all(b_home.join("journal")).expect("create B's lifecycle directory");
    fixture.host_b_log = b_home.join("audit/transparency.sqlite");
    let b_lifecycle = b_home.join("journal/lifecycle.ndjson");
    fixture.worker_manifest = write_parked_worker_manifest(&fixture.dir);

    let mut first_command =
        worker_daemon_command(&host_b_config(&fixture, true), &fixture.host_b_log, NONCE_B);
    first_command.env("MAOS_HOME", &b_home);
    // Declared before every daemon so it drops last: daemons are reaped first,
    // then exactly the CIDs found in their private state are removed, on every path.
    let mut custody = ExactContainerCustody::new(&first_command);
    // The restarted B shares the first B's runtime HOME (container storage).
    let b_runtime_home = custody.home.clone();
    let mut first_b = custody
        .boot_b(first_command)
        .unwrap_or_else(|error| panic!("host B failed to boot: {error}"));
    let first_pid = first_b.daemon.0.id();
    let port_b = first_b.port;

    let emit = run_host_a(&host_a_config(&fixture, port_b), &fixture.host_a_log);
    let emit_stdout = String::from_utf8_lossy(&emit.stdout);
    assert!(
        emit.status.success()
            && emit_stdout.contains("\"transport\":\"cross-host-tcp-mtls\"")
            && emit_stdout.contains("\"local_worker_spawned\":false"),
        "A must emit the assignment over real TLS without spawning locally; stderr:\n{}\nstdout:\n{emit_stdout}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let id = event_frame_id(&emit_stdout, Some("delegation_routed"));

    // A live Worker: B printed its own container-custody event, B's private
    // state holds exactly that creation receipt, the CID is running, and the
    // fixture's distinct start marker reached B's journal.
    let loaded = wait_for_worker_loaded(&mut first_b.daemon, &first_b.stdout, &first_b.stderr);
    let cid = loaded["container_id"]
        .as_str()
        .expect("loaded Worker names its container")
        .to_owned();
    assert!(valid_container_id(&cid), "container id was {cid:?}");
    assert_eq!(
        custody.private_cids(first_pid),
        vec![cid.clone()],
        "B's private creation receipt must name exactly the announced container"
    );
    assert_eq!(custody.spawn_dirs(first_pid).len(), 1);
    let marker_deadline = Instant::now() + Duration::from_secs(30);
    while log_count_payloads_containing(&fixture.host_b_log, "worker: received task assignment")
        == 0
    {
        assert!(
            Instant::now() < marker_deadline,
            "the fixture's start marker was never journaled"
        );
        thread::sleep(Duration::from_millis(50));
    }
    let applied_deadline = Instant::now() + Duration::from_secs(30);
    while sandbox_applied_container_ids(&b_lifecycle).is_empty() {
        assert!(
            Instant::now() < applied_deadline,
            "the launch's SandboxApplied entry never became durable in {b_lifecycle:?}"
        );
        thread::sleep(Duration::from_millis(50));
    }
    // Check the live container only after the payload's own start marker and
    // durable launch evidence have both arrived, immediately before the cut.
    assert!(
        custody.is_running(&cid),
        "the acknowledged Worker must still be running before the crash cut"
    );
    assert_eq!(log_frame_count(&fixture.host_b_log, id), 1);
    let outcome_id = DelegationLeg::outcome_frame_id(id);
    assert_eq!(log_frame_count(&fixture.host_b_log, outcome_id), 0);
    assert_eq!(
        log_count_payloads_containing(&fixture.host_b_log, "worker: task complete"),
        0
    );

    // Kill only the private receiver, before any verdict, and wait until its
    // captured output is complete.
    first_b.terminate_and_drain();
    assert_eq!(
        first_b
            .stdout
            .lock()
            .unwrap()
            .matches("\"event\":\"cli_wrapper_loaded\"")
            .count(),
        1
    );
    assert_eq!(custody.private_cids(first_pid), vec![cid.clone()]);
    assert_eq!(
        sandbox_applied_container_ids(&b_lifecycle),
        vec![cid.clone()],
        "the first boot's launch is the one durable SandboxApplied"
    );
    assert_eq!(log_frame_count(&fixture.host_b_log, outcome_id), 0);

    // Restart over the same owned MAOS_HOME and journal with the originator
    // reachable.
    let restart_nonce = NONCE_B + 1;
    let a_config = write_daemon_config(
        &fixture,
        delegation::FROM_HOST,
        &fixture.a_cert,
        &fixture.a_key,
        delegation::TO_HOST,
        &fixture.b_fingerprint,
        restart_nonce,
        "tls://127.0.0.1:1",
        false,
    );
    let a_config_text = std::fs::read_to_string(&a_config).expect("read A's daemon config");
    std::fs::write(
        &a_config,
        a_config_text.replace(
            "control_spirit = 'orchestrator'",
            "control_spirit = 'control'",
        ),
    )
    .expect("keep the daemon control identity distinct from the original J1 sender");
    let mut origin = boot_daemon(daemon_command(&a_config, &fixture.host_a_log, NONCE_A))
        .expect("boot A against its existing journal");
    let mut second_command = worker_daemon_command(
        &write_daemon_config(
            &fixture,
            delegation::TO_HOST,
            &fixture.b_cert,
            &fixture.b_key,
            delegation::FROM_HOST,
            &fixture.a_fingerprint,
            NONCE_A,
            &format!("tls://127.0.0.1:{}", origin.port),
            true,
        ),
        &fixture.host_b_log,
        restart_nonce,
    );
    second_command
        .env("MAOS_HOME", &b_home)
        .env("HOME", &b_runtime_home);
    let mut second_b = custody
        .boot_b(second_command)
        .expect("restart B with the original origin reachable");
    let second_pid = second_b.daemon.0.id();

    let receipt = delegation::orphan_recorded_frame_id(id);
    wait_for_frame(&fixture.host_b_log, delegation::orphan_settled_frame_id(id));
    assert_eq!(log_frame_count(&fixture.host_a_log, receipt), 1);
    assert!(
        String::from_utf8_lossy(&log_payload(&fixture.host_a_log, receipt)).contains("orphaned")
    );
    let published = wait_for_output(
        &origin.stdout,
        &origin.stderr,
        "\"event\":\"task.orphaned\"",
    );
    assert_eq!(event_frame_id(&published, Some("task.orphaned")), id);

    // The orphan is settled. Observe a window past that boundary: a late or
    // short-lived erroneous relaunch would create a private spawn directory or a
    // second SandboxApplied while B is still running.
    for _ in 0..20 {
        assert!(
            custody.spawn_dirs(second_pid).is_empty(),
            "the restarted B created a Worker spawn directory"
        );
        assert_eq!(
            sandbox_applied_container_ids(&b_lifecycle),
            vec![cid.clone()]
        );
        thread::sleep(Duration::from_millis(100));
    }

    // Terminate the restart and the origin, drain every captured byte, then
    // assert over the whole restart interval.
    second_b.terminate_and_drain();
    origin.terminate_and_drain();
    let second_stdout = second_b.stdout.lock().unwrap().clone();
    assert!(!second_stdout.contains("\"event\":\"cli_wrapper_loaded\""));
    assert!(!second_stdout.contains("host_b_delegation_served"));
    assert!(!second_b
        .stderr
        .lock()
        .unwrap()
        .contains("host B intake refused"));
    assert!(
        custody.spawn_dirs(second_pid).is_empty(),
        "the restarted B created a Worker spawn directory"
    );
    assert_eq!(
        sandbox_applied_container_ids(&b_lifecycle),
        vec![cid.clone()],
        "the restart must add no SandboxApplied; only the first boot's launch is durable"
    );
    assert_eq!(log_frame_count(&fixture.host_b_log, id), 1);
    assert_eq!(log_frame_count(&fixture.host_b_log, outcome_id), 0);
    assert_eq!(
        log_count_payloads_containing(&fixture.host_b_log, "worker: task complete"),
        0
    );

    // Remove only the exact private-state CIDs and prove they are gone.
    let failures = custody.reclaim();
    assert!(
        failures.is_empty(),
        "container cleanup failed: {failures:?}"
    );
    assert!(!custody.exists(&cid), "the exact Worker container remains");
    eprintln!(
        "J1 post-launch witness: assignment={}, origin_receipt={}, worker_container={}, \
         worker_launches=1",
        hex::encode(id),
        hex::encode(receipt),
        cid
    );
}

/// Host B's Worker for the non-success verdict witness: the existing fixture
/// CLI's `exit-nonzero` mode exits with status 3, a normal `ProcessCrash`
/// verdict. The test asserts the label the real Worker produced; it never
/// writes or fabricates an outcome.
fn write_exit_nonzero_worker_manifest(dir: &Path) -> PathBuf {
    let path = dir.join("host-b-worker-exit-nonzero.toml");
    std::fs::write(
        &path,
        "[cli_wrapper]\ncommand = \"worker-cli-fixture\"\n\
         argv_prefix = [\"--maos-worker\", \"--maos-fixture-mode=exit-nonzero\"]\n\
         output_shape_version = \"1.0.0\"\nskill_bundle = [\"maos-bridge\"]\n\
         recovery_policy = \"respawn_fresh\"\n\n[cli_wrapper.posture]\n\
         stdio_shape = \"ndjson_over_stdio\"\ncontrol_channel = \"signals\"\n\
         shutdown_signal = \"SIGTERM\"\n\n[sandbox]\ntier = \"T3\"\n\n\
         [author]\nname = \"MAOS Project\"\n",
    )
    .expect("write exit-nonzero worker manifest");
    path
}

/// `(kind, origin, from_spirit_id, to_spirit_id, payload)` of one journaled row.
fn log_row_identity(db: &Path, frame_id: [u8; 16]) -> (i64, i64, String, String, Vec<u8>) {
    let connection = rusqlite::Connection::open(db).expect("open transparency log");
    connection
        .query_row(
            "SELECT kind, origin, from_spirit_id, to_spirit_id, payload_redacted \
             FROM transparency_log WHERE frame_id = ?1",
            rusqlite::params![&frame_id[..]],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .expect("read the outcome row")
}

/// Signed-OCI T3 non-success verdict witness. REAL evidence: a real mTLS Host B
/// daemon receives a real Host A assignment and launches ONE real Worker
/// container whose fixture CLI exits non-zero; B itself seals the Worker's
/// genuine `not_completed:process_crash` verdict as the outcome row. B is then
/// killed and restarted over the same owned MAOS_HOME and fixture log with a
/// fresh boot nonce and A unreachable. The sealed verdict must survive
/// byte-for-byte (same kind, origin, spirits, label payload), the boot scan
/// must count it as a real outcome rather than owing an orphan, and no second
/// Worker may start.
#[test]
fn j1_sealed_non_success_verdict_survives_receiver_restart_without_orphan_or_relaunch() {
    if !t3_substrate::require_t3("two-host non-success verdict restart witness") {
        return;
    }
    ensure_fixture_binary();
    let mut fixture = fixture("j1-non-success");
    let b_home = fixture.dir.join("host-b-maos-home");
    std::fs::create_dir_all(b_home.join("audit")).expect("create B's audit directory");
    std::fs::create_dir_all(b_home.join("journal")).expect("create B's lifecycle directory");
    fixture.host_b_log = b_home.join("audit/transparency.sqlite");
    let b_lifecycle = b_home.join("journal/lifecycle.ndjson");
    fixture.worker_manifest = write_exit_nonzero_worker_manifest(&fixture.dir);

    let mut first_command =
        worker_daemon_command(&host_b_config(&fixture, true), &fixture.host_b_log, NONCE_B);
    first_command.env("MAOS_HOME", &b_home);
    // Declared before every daemon so it drops last; reclaims exactly the CIDs
    // found in the watched daemons' private state.
    let mut custody = ExactContainerCustody::new(&first_command);
    let b_runtime_home = custody.home.clone();
    let mut first_b = custody
        .boot_b(first_command)
        .unwrap_or_else(|error| panic!("host B failed to boot: {error}"));
    let first_pid = first_b.daemon.0.id();

    let emit = run_host_a(&host_a_config(&fixture, first_b.port), &fixture.host_a_log);
    let emit_stdout = String::from_utf8_lossy(&emit.stdout);
    assert!(
        emit.status.success()
            && emit_stdout.contains("\"transport\":\"cross-host-tcp-mtls\"")
            && emit_stdout.contains("\"local_worker_spawned\":false"),
        "A must emit the assignment over real TLS without spawning locally; stderr:\n{}\nstdout:\n{emit_stdout}",
        String::from_utf8_lossy(&emit.stderr)
    );
    let id = event_frame_id(&emit_stdout, Some("delegation_routed"));
    let outcome_id = DelegationLeg::outcome_frame_id(id);

    // One real Worker launch, then B's own verdict row for it.
    let loaded = wait_for_worker_loaded(&mut first_b.daemon, &first_b.stdout, &first_b.stderr);
    let cid = loaded["container_id"]
        .as_str()
        .expect("loaded Worker names its container")
        .to_owned();
    assert!(valid_container_id(&cid), "container id was {cid:?}");
    wait_for_frame(&fixture.host_b_log, outcome_id);
    let applied_deadline = Instant::now() + Duration::from_secs(30);
    while sandbox_applied_container_ids(&b_lifecycle).is_empty() {
        assert!(
            Instant::now() < applied_deadline,
            "the launch's SandboxApplied entry never became durable in {b_lifecycle:?}"
        );
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        sandbox_applied_container_ids(&b_lifecycle),
        vec![cid.clone()]
    );
    // The finished non-success Worker has returned, so its volatile creation
    // receipt and runtime container are gone for this exact CID.
    let cleanup_deadline = Instant::now() + Duration::from_secs(30);
    while !custody.private_cids(first_pid).is_empty()
        || !custody.spawn_dirs(first_pid).is_empty()
        || custody.exists(&cid)
    {
        assert!(
            Instant::now() < cleanup_deadline,
            "the returned Worker left private/runtime residue for {cid}"
        );
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(log_frame_count(&fixture.host_b_log, id), 1);
    assert_eq!(log_frame_count(&fixture.host_b_log, outcome_id), 1);

    let sealed = log_row_identity(&fixture.host_b_log, outcome_id);
    assert!(
        matches!(
            maos_iac::adapter::transparency_log::FrameKind::from_i64(sealed.0),
            Some(maos_iac::adapter::transparency_log::FrameKind::TaskComplete)
        ),
        "the verdict row must be a TaskComplete, kind column was {}",
        sealed.0
    );
    let sealed_text = String::from_utf8(sealed.4.clone()).expect("outcome payload is UTF-8 JSON");
    assert!(
        sealed_text.contains("not_completed:process_crash"),
        "the real exit-nonzero Worker must be sealed as a process crash; payload: {sealed_text}"
    );
    assert_eq!(
        log_count_payloads_containing(&fixture.host_b_log, "worker: task complete"),
        0,
        "the fixture must not have reached its success marker"
    );
    for orphan_id in [
        delegation::orphan_owed_frame_id(id),
        delegation::orphan_settled_frame_id(id),
    ] {
        assert_eq!(log_frame_count(&fixture.host_b_log, orphan_id), 0);
    }

    first_b.terminate_and_drain();
    assert_eq!(
        first_b
            .stdout
            .lock()
            .unwrap()
            .matches("\"event\":\"cli_wrapper_loaded\"")
            .count(),
        1
    );

    // Restart over the same owned MAOS_HOME and log, fresh boot nonce, with the
    // originator unreachable: no delivery can mask a wrongly owed orphan.
    let restart_nonce = NONCE_B + 1;
    let mut second_command = worker_daemon_command(
        &host_b_config(&fixture, true),
        &fixture.host_b_log,
        restart_nonce,
    );
    second_command
        .env("MAOS_HOME", &b_home)
        .env("HOME", &b_runtime_home);
    let mut second_b = custody
        .boot_b(second_command)
        .expect("restart B over the same log with a fresh nonce");
    let second_pid = second_b.daemon.0.id();

    // The boot scan runs before the listener, so its event is already printed
    // once the daemon is listening; wait only for capture-pipe delivery.
    let boot_output = wait_for_output(
        &second_b.stdout,
        &second_b.stderr,
        "\"event\":\"host_b_orphan_reconcile\"",
    );
    let reconcile = boot_output
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .find(|value| value["event"] == "host_b_orphan_reconcile")
        .unwrap_or_else(|| panic!("restart printed no boot reconcile; output:\n{boot_output}"));
    assert_eq!(reconcile["real_outcomes"], 1, "{reconcile}");
    assert_eq!(reconcile["newly_owed"], 0, "{reconcile}");
    assert_eq!(reconcile["pending"], 0, "{reconcile}");
    assert_eq!(reconcile["settled"], 0, "{reconcile}");
    assert_eq!(reconcile["unresolved"], 0, "{reconcile}");

    // Observe a window after the boot scan: a late relaunch or orphan write
    // would show up as a spawn directory, a second SandboxApplied or an orphan row.
    for _ in 0..10 {
        assert!(
            custody.spawn_dirs(second_pid).is_empty(),
            "the restarted B created a Worker spawn directory"
        );
        assert_eq!(
            sandbox_applied_container_ids(&b_lifecycle),
            vec![cid.clone()]
        );
        for orphan_id in [
            delegation::orphan_owed_frame_id(id),
            delegation::orphan_settled_frame_id(id),
        ] {
            assert_eq!(log_frame_count(&fixture.host_b_log, orphan_id), 0);
        }
        thread::sleep(Duration::from_millis(100));
    }
    second_b.terminate_and_drain();
    let second_stdout = second_b.stdout.lock().unwrap().clone();
    assert!(!second_stdout.contains("\"event\":\"cli_wrapper_loaded\""));
    assert!(!second_stdout.contains("host_b_delegation_served"));

    // The original verdict is untouched: same kind, origin, spirits and payload.
    assert_eq!(log_frame_count(&fixture.host_b_log, id), 1);
    assert_eq!(log_frame_count(&fixture.host_b_log, outcome_id), 1);
    assert_eq!(log_row_identity(&fixture.host_b_log, outcome_id), sealed);
    assert_eq!(
        sandbox_applied_container_ids(&b_lifecycle),
        vec![cid.clone()]
    );
    assert!(custody.private_cids(first_pid).is_empty());
    assert!(custody.spawn_dirs(first_pid).is_empty());
    assert!(custody.private_cids(second_pid).is_empty());

    let failures = custody.reclaim();
    assert!(
        failures.is_empty(),
        "container cleanup failed: {failures:?}"
    );
    assert!(!custody.exists(&cid), "the exact Worker container remains");
    eprintln!(
        "J1 non-success witness: assignment={}, outcome={}, label=not_completed:process_crash, \
         worker_launches=1, orphan_rows=0",
        hex::encode(id),
        hex::encode(outcome_id)
    );
}

fn expire_j1_fixture_audit(db: &Path, nonce: u64) {
    use maos_iac::adapter::transparency_log::{RotationOutcome, KEEP_FLOOR_DAYS};
    let log = TransparencyLogAdapter::open_with_global_legal_holds(db, db, nonce)
        .expect("open isolated fixture log for rotation");
    log.install_segment_sealer(Arc::new(maos_cli::audit_rotation::DaemonSealer::new(
        [0x26; 32], None, None,
    )))
    .expect("install a fixture-only sealer");
    let RotationOutcome::Sealed(segment) = log
        .rotate_through(i64::MAX, i64::MAX)
        .expect("rotate the fixture log")
    else {
        panic!("fixture audit segment was not sealed")
    };
    let expiry_ns = segment.max_timestamp_ns as u64 + (KEEP_FLOOR_DAYS + 1) * 86_400_000_000_000;
    assert_eq!(
        log.expire_segments(KEEP_FLOOR_DAYS, expiry_ns)
            .expect("expire the sealed fixture audit segment"),
        vec![segment.seq]
    );
}

fn wait_for_frame(db: &Path, id: [u8; 16]) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !log_has_frame(db, id) {
        assert!(
            Instant::now() < deadline,
            "missing {} in {db:?}",
            hex::encode(id),
        );
        thread::sleep(Duration::from_millis(20));
    }
}

fn inbound_frame(prior: maos_domain::frame::PriorDistillateRef) -> maos_domain::frame::IacFrame {
    let emitter = Orchestrator::new(delegation::FROM_SPIRIT);
    let intent = A2AIntent::new(DELEGATION_CONSENT_INTENT);
    emitter
        .assign_frame_remote(
            7,
            0x2B_C,
            delegation::RECIPIENT_SPIRIT,
            SpiritRole::Worker,
            emitter.build_task_assign("prove duplicate survives", "exit 0", Some(prior)),
            maos_domain::invariants::i13::IntentLineage::new(vec![intent.clone()]),
            delegation::TO_HOST,
            delegation::FROM_HOST,
            intent,
        )
        .expect("construct canonical delegation frame")
}

fn install_prior_distillate(db: &Path, frame_id: [u8; 16]) {
    // I11 deliberately reserves production Distillate writes to its writer.
    // This fixture supplies the already-valid predecessor that FR21 requires,
    // isolating the replay branch from an unrelated follow-up-dispatch guard.
    rusqlite::Connection::open(db)
        .expect("open host B log for predecessor")
        .execute(
            "INSERT INTO transparency_log \
             (frame_id, timestamp_ns, spirit_pid, from_spirit_id, to_spirit_id, boot_nonce, \
              capability_token, kind, intent, correlation_id, payload_redacted, origin) \
             VALUES (?1, 0, 0, 'distiller', 'orchestrator', ?2, NULL, 11, 'distill:write', NULL, ?3, 1)",
            rusqlite::params![&frame_id[..], NONCE_B as i64, b"test distillate"],
        )
        .expect("install prior distillate");
}

/// Story 16-3 (D-16-3-I) — host B's Workers are supervised, so this harness
/// builds a REAL `WorkerSupervisor` over a real in-process kernel world (the
/// same shape `crash_detector_in_process_panic.rs` uses) rather than a stub.
/// Without it the context would not compile, and with a stub the AC3(c)
/// assertions would be about the stub.
fn in_process_context(fixture: &Fixture, log: Arc<TransparencyLogAdapter>) -> HostBWorkerContext {
    let manifest_root = toml::from_str(
        &std::fs::read_to_string(&fixture.worker_manifest).expect("read worker manifest"),
    )
    .expect("parse worker manifest");
    let (audit_tx, _audit_rx) = maos_kernel_core::capability::cap_audit::channel();
    let policy = Arc::new(maos_kernel_core::capability::cap_policy::PolicyTable::new());
    let capability = Arc::new(
        maos_kernel_core::capability::CapabilityRegistryAdapter::new(
            Arc::new(maos_kernel_core::api::RingCryptoProvider),
            maos_kernel_core::capability::cap_tokens::Ed25519SigningKey::new([0x2B; 32]),
            NONCE_B,
            Arc::clone(&policy),
            audit_tx,
            maos_kernel_core::capability::cap_quota::CapQuotaTracker::new(),
            Arc::new(maos_kernel_core::capability::WorkingMemoryStore::new()),
            Arc::new(maos_kernel_core::telemetry::TelemetryStreamAdapter::new(10)),
        ),
    );
    let metrics = Arc::new(IacRtMetrics::new());
    let memory_db = fixture.dir.join("host-b-memory.sqlite");
    let memory = Arc::new(maos_kernel_core::memory::MemoryManagerAdapter::new(
        Arc::new(maos_kernel_core::memory::private::PrivateMemoryStore::new(
            fixture.dir.join("host-b-private"),
            4,
        )),
        Arc::new(
            maos_kernel_core::memory::shared::SharedMemoryStore::open(&memory_db)
                .expect("open host B shared memory"),
        ),
        Arc::new(
            maos_kernel_core::memory::principal::PrincipalNamespaceIndex::open(&memory_db)
                .expect("open host B principal index"),
        ),
        Arc::clone(&log),
    ));
    let iac = Arc::new(IacBusAdapter::new(
        Arc::new(Mailbox::new(Arc::clone(&metrics))),
        Arc::clone(&log),
    ));
    let halt_registry = Arc::new(maos_kernel_core::halt::HaltRegistry::new());
    let mut scheduler = Arc::new(maos_kernel_core::scheduler::SpiritSchedulerAdapter::new(
        Arc::clone(&log),
        Arc::clone(&capability),
        memory,
        Arc::clone(&iac),
        Arc::clone(&halt_registry),
        Arc::clone(&metrics),
        None,
        None,
        None,
        None,
        None,
        None,
    ));
    let journal = Arc::new(
        maos_kernel_core::journal::JournalAdapter::open(&fixture.dir.join("host-b.journal.ndjson"))
            .expect("open host B lifecycle journal"),
    );
    let crash_detector = Arc::new(maos_kernel_core::supervision::CrashDetector::new(
        scheduler.scbs(),
        Arc::clone(&log),
        Arc::clone(&halt_registry),
        Arc::clone(&capability),
        Arc::clone(&iac),
        Arc::clone(&metrics),
        Arc::clone(&journal),
    ));
    // Before any clone: `set_crash_detector` needs strong count 1.
    Arc::get_mut(&mut scheduler)
        .expect("scheduler Arc strong_count == 1")
        .set_crash_detector(Arc::clone(&crash_detector));
    let supervision = Arc::new(maos_bin::supervision::WorkerSupervisor::new(
        Arc::clone(&scheduler),
        crash_detector,
        Arc::clone(&log),
        journal,
        Arc::clone(&halt_registry),
        Arc::clone(&iac),
        tokio::runtime::Handle::current(),
        NONCE_B,
        tokio_util::sync::CancellationToken::new(),
    ));
    HostBWorkerContext {
        local_host: maos_spirit_abi::identity::HostId(delegation::TO_HOST.into()),
        manifest_root,
        remote_requested: true,
        run: maos_bin::worker_spawn::RunArgs {
            manifest_path: fixture.worker_manifest.display().to_string(),
            live: false,
            once: true,
            scene: None,
            epic: None,
            parallel: 1,
        },
        transparency_log: log,
        capability,
        policy,
        spirit_host: None,
        enterprise_runtime: None,
        enterprise_pdp_runtime: None,
        supervision,
        crypto: Arc::new(maos_kernel_core::security::crypto::RingCryptoProvider),
        budget: maos_bin::budget_gate::UNCONFIGURED.clone(),
        #[cfg(unix)]
        egress: None,
    }
}

#[tokio::test]
async fn malformed_worker_resources_refuse_before_cli_probe_or_binding() {
    let fixture = fixture("malformed-resources");
    let log = Arc::new(
        TransparencyLogAdapter::open(&fixture.host_b_log, NONCE_B).expect("open host B log"),
    );
    let mut context = in_process_context(&fixture, Arc::clone(&log));
    context
        .manifest_root
        .as_table_mut()
        .expect("manifest table")
        .insert(
            "resources".into(),
            toml::Value::Table(toml::toml! { memory_max_mb = 0 }),
        );
    // If resource parsing is deferred, binary resolution reaches this deliberately
    // invalid command instead; if it is skipped entirely, that error masks the
    // malformed resource and the precedence assertion below fails.
    context
        .manifest_root
        .get_mut("cli_wrapper")
        .and_then(toml::Value::as_table_mut)
        .expect("cli_wrapper table")
        .insert(
            "command".into(),
            toml::Value::String("maos-nonexistent-cli-probe".into()),
        );

    let error = maos_bin::worker_spawn::run_cli_wrapper_manifest(
        &context.manifest_root,
        &context.run,
        Arc::clone(&context.transparency_log),
        Arc::clone(&context.capability),
        Arc::clone(&context.policy),
        context.spirit_host.clone(),
        context.enterprise_runtime.clone(),
        context.enterprise_pdp_runtime.as_deref(),
        None,
        context.remote_requested,
        context.supervision.as_ref(),
        maos_bin::supervision::WorkerTask::Standalone,
        context.crypto.as_ref(),
        &context.budget,
        #[cfg(unix)]
        context.egress.as_ref(),
    )
    .expect_err("malformed resources must refuse the Worker");
    assert!(
        error
            .to_string()
            .contains("[resources] parse: resource cap out of range: memory_max_mb = 0"),
        "resource CapOutOfRange parsing must win over the deliberately invalid CLI path: {error}"
    );
    assert!(
        context.supervision.bindings().is_empty(),
        "malformed resources must fail before Worker binding"
    );
}

const REPLAY_CHILD_ENV: &str = "MAOS_2B_REPLAY_CHILD";
const REPLAY_TEST: &str = "replayed_inbound_frame_returns_duplicate_without_halting_host_b";

/// The in-process Worker resolves its quota workspace from the process
/// environment, which a test cannot mutate (`forbid(unsafe_code)`) without
/// leaking it to sibling tests. The test therefore re-runs itself in a child
/// test process whose environment alone carries this fixture's claimed pool.
#[test]
fn replayed_inbound_frame_returns_duplicate_without_halting_host_b() {
    if !t3_substrate::require_t3("replayed inbound delegation Worker") {
        return;
    }
    if std::env::var_os(REPLAY_CHILD_ENV).is_some() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build replay runtime")
            .block_on(replayed_inbound_frame_body());
        return;
    }
    let pool_owner = fixture("replay-pool");
    let mut command = Command::new(std::env::current_exe().expect("current test executable"));
    command
        .args(["--exact", REPLAY_TEST, "--test-threads=1", "--nocapture"])
        .env(REPLAY_CHILD_ENV, "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    t3_substrate::configure_workspace(&mut command, &pool_owner.host_b_log);
    let output = command.output().expect("run replay child test process");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.status.success() && text.contains("1 passed"),
        "replay child test process failed ({}):\n{text}",
        output.status
    );
}

async fn replayed_inbound_frame_body() {
    ensure_fixture_binary();
    let fixture = fixture("replay");
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let log = Arc::new(
        TransparencyLogAdapter::open(&fixture.host_b_log, NONCE_B).expect("open host B log"),
    );
    let prior_id = [0xD1; 16];
    // FR21 considers a TaskComplete inside its window a follow-up. Supply a
    // real prior-distillate row first, so the second receipt reaches AC3.2's
    // duplicate writer rather than failing at that independent predecessor gate.
    install_prior_distillate(&fixture.host_b_log, prior_id);
    let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
    let mut leg = DelegationLeg::install(
        Arc::clone(&mailbox),
        &A2AIntent::new(DELEGATION_CONSENT_INTENT),
    )
    .await
    .expect("install loopback delegation leg");
    let iac = IacBusAdapter::new(mailbox, Arc::clone(&log));
    let context = in_process_context(&fixture, Arc::clone(&log));
    let frame = inbound_frame(maos_domain::frame::PriorDistillateRef {
        digest_frame_id: prior_id,
        distillation_depth: 1,
        intent_lineage: maos_domain::invariants::i13::IntentLineage::new(vec![A2AIntent::new(
            DELEGATION_CONSENT_INTENT,
        )]),
    });
    let frame_id = frame.frame_id;

    let first = delegation::handle_one_inbound(&mut leg, &iac, &context, frame.clone())
        .await
        .expect("first inbound frame runs host B worker");
    assert!(matches!(first, HostBOutcome::Ran { frame_id: actual, .. } if actual == frame_id));
    let bindings = context.supervision.bindings();
    assert_eq!(
        bindings.len(),
        1,
        "host B must route the inbound delegation through one Worker binding"
    );
    let binding = &bindings[0];
    assert_ne!(
        binding.spirit_pid, 0,
        "host B's Worker must receive a real SCB pid"
    );
    assert!(
        binding.child_pid.is_some(),
        "host B's supervised path must record the real child pid"
    );
    assert_eq!(
        binding.phase,
        maos_bin::supervision::BindingPhase::ExitedClean,
        "the completed host-B Worker must reach the clean terminal phase"
    );
    let second = delegation::handle_one_inbound(&mut leg, &iac, &context, frame)
        .await
        .expect("duplicate must return instead of halting host B");
    assert!(matches!(second, HostBOutcome::Duplicate { frame_id: actual } if actual == frame_id));
    assert_eq!(
        log_frame_count(&fixture.host_b_log, frame_id),
        1,
        "a replay must not create a second received-frame row"
    );
}
