#![cfg(feature = "network")]
#![forbid(unsafe_code)]

//! Story 13.5c — the first-ever machine execution of the `cohort-a2a-daemon`
//! mode (D9: before this story the mode occurred exactly twice in the repo, both
//! in `main.rs`, and `main.rs` admitted in-source that "no cohort daemon smoke
//! exists to prove it here").
//!
//! Two legs, per K7/K9:
//!   * hermetic (`Blocking`) — the daemon boots, binds a real listener, and
//!     reconciles to ONE Transparency Log + ONE per-boot nonce, with NO Postgres.
//!     Also proves per-boot nonce variance across two boots of the SAME config
//!     (the NFR-Rel-6 repair, D21) and the non-daemon `refreshable_source`
//!     refusal (AC3/D8), and that a config-less daemon preserves the pre-13.5c
//!     typed error.
//!   * live (`AdvisorySubstrate`, `#[ignore]`) — with a real Postgres whose
//!     `datname` matches the manifest, `MAOS_LOOM_HOME_TEAM` BOOTS where it
//!     previously hard-failed. The first production construction of
//!     `TenantMapAdapter` (D10) is reachable ONLY here (D18): the hermetic leg
//!     cannot construct it because `tenant_map_for_store` sits inside the
//!     `MAOS_LOOM_POSTGRES` arm.
//!
//! Termination (D20/K4): the daemon awaits `ctrl_c()` (SIGINT) and never exits.
//! `libc`/`nix` are unavailable to `maos-bin` and `#![forbid(unsafe_code)]`
//! applies, so the only kill idiom in the repo — `Child::kill()` (SIGKILL) —
//! is used. This SKIPS `runtime.shutdown()`; the smoke does NOT claim graceful
//! shutdown. `.output()`/`wait_with_output()` DEADLOCK on this never-exiting
//! child, so stderr is streamed by a watchdog thread: a child that never prints
//! the listening line FAILS rather than hanging CI.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};
#[path = "../../../tests/harness/doorless_home.rs"]
mod doorless_home;

use ed25519_dalek::SigningKey;
use maos_a2a_core::PeerCertFingerprint;
use maos_bin::tenant_map::TenantMapAdapter;
use maos_cohort::{
    CohortAuthority, CohortClock, CohortManifest, CohortManifestState, CohortMember, ConsentMatrix,
    InMemoryCohortAuditSink, ManifestSignature, PinnedAuthorityKeys, TeamEntry, COHORT_SCHEMA_V4,
    RESERVED_INTENT_HALT_RECEIPT, RESERVED_INTENT_REISSUE,
};
use maos_domain::ports::registry::SpiritId;
use maos_domain::region::Region;
use maos_domain::team::TeamId;
use maos_loom_lite::tenant::{TenantMapError, TenantMapPort};
use maos_spirit_abi::identity::HostId;

// Story 13.6e (AC3) — the harness signs its own transcript record; the gate
// only verifies. Shared signer, no new crate and no new dependency.
#[path = "../../../tests/harness/evidence_record.rs"]
mod evidence_record;

/// A watchdog budget generous enough to absorb the ~2 200 lines of primary
/// composition root a cohort-daemon process runs before the dispatch (D24),
/// yet short enough that a hang FAILS rather than stalls CI.
const LISTEN_TIMEOUT: Duration = Duration::from_secs(90);
const LISTENING_MARKER: &str = "cohort-a2a-daemon listening on ";

// ─────────────────────────────────────────────────────────────────────────
// Fixtures — a ≥2-member, signed, schema-v4, teams-bearing, unexpired manifest
// naming the local host (D5/D16/D19). Mirrors `tenant_map_13_1.rs::signed_manifest`
// (the proven 13.1 idiom); `datname` values are the ones the live Postgres must
// carry so `connection_assignment_guard` matches (D16).
// ─────────────────────────────────────────────────────────────────────────

fn signing_key() -> SigningKey {
    SigningKey::from_bytes(&[13; 32])
}

fn authority_key_hex(key: &SigningKey) -> String {
    hex::encode(key.verifying_key().to_bytes())
}

/// A settable clock so the in-process refresh-liveness test can drive the lease
/// past `t_stale_secs` and back (the `tenant_map_13_1.rs` idiom).
#[derive(Default)]
struct TestClock(AtomicU64);

impl TestClock {
    fn set(&self, now_secs: u64) {
        self.0.store(now_secs, Ordering::SeqCst);
    }
}

impl CohortClock for TestClock {
    fn now_secs(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// The placeholder fingerprint for member rows that no daemon ever presents
/// (host-b in every fixture, and BOTH rows in the in-process tenant-map legs,
/// which never boot a transport). The daemon-booting legs MUST declare the
/// real minted leaf for host-a: Story 13.6a's bootstrap identity
/// reconciliation (review P1) fails the boot when the signed manifest names a
/// certificate the daemon does not present.
fn placeholder_fp() -> String {
    format!("sha256:{}", "11".repeat(32))
}

fn signed_manifest(key: &SigningKey, version: u64, local_fingerprint: &str) -> String {
    let members = vec![
        CohortMember {
            host_id: "host-a".to_string(),
            fingerprint: local_fingerprint.to_string(),
            roles: vec!["worker".to_string()],
            team: Some(TeamId::new("team-a").unwrap()),
        },
        CohortMember {
            host_id: "host-b".to_string(),
            fingerprint: placeholder_fp(),
            roles: vec!["worker".to_string()],
            team: Some(TeamId::new("team-b").unwrap()),
        },
    ];
    let teams = Some(vec![
        TeamEntry {
            team_id: TeamId::new("team-a").unwrap(),
            region: Region::canonicalize("region-a").unwrap(),
            datname: "maos_team_a".to_string(),
            members: vec![SpiritId::from("spirit-a"), SpiritId::from("researcher")],
        },
        TeamEntry {
            team_id: TeamId::new("team-b").unwrap(),
            region: Region::canonicalize("region-b").unwrap(),
            datname: "maos_team_b".to_string(),
            members: vec![SpiritId::from("spirit-b")],
        },
    ]);
    let manifest = CohortManifest {
        schema_version: COHORT_SCHEMA_V4,
        cohort_id: "cohort-tenant".to_string(),
        version,
        authority: CohortAuthority {
            threshold: 1,
            keys: vec![authority_key_hex(key)],
        },
        members,
        consent: ConsentMatrix::default(),
        reserved_intents: vec![
            RESERVED_INTENT_REISSUE.to_string(),
            RESERVED_INTENT_HALT_RECEIPT.to_string(),
        ],
        t_stale_secs: 120,
        teams,
        signature: ManifestSignature { sig: String::new() },
        cross_team_consent: Vec::new(),
    }
    .signed_with(key);
    toml::to_string(&manifest).unwrap()
}

/// Mint a self-signed leaf cert + PKCS#8 key with `rcgen` (a `network`-gated
/// `maos-bin` dep, D19; precedent: the `smoke-a2a-tcp-8-6` arm in `main.rs`).
/// `TcpA2AConfig` requires `own_cert_chain` + `own_private_key` as on-disk PEM
/// paths or the daemon will not bind.
fn mint_pems(dir: &Path) -> (PathBuf, PathBuf, String) {
    let key = rcgen::KeyPair::generate().expect("rcgen keypair");
    let params =
        rcgen::CertificateParams::new(vec!["127.0.0.1".to_string()]).expect("rcgen params");
    let cert = params.self_signed(&key).expect("rcgen self-signed");
    // The signed manifest must name THIS leaf for the local host — the 13.6a
    // bootstrap reconciliation compares them and refuses the boot on drift.
    let fingerprint = PeerCertFingerprint::from_cert_der(cert.der().as_ref()).to_string();
    let cert_path = dir.join("own.cert.pem");
    let key_path = dir.join("own.key.pem");
    std::fs::write(&cert_path, cert.pem()).expect("write cert pem");
    std::fs::write(&key_path, key.serialize_pem()).expect("write key pem");
    (cert_path, key_path, fingerprint)
}

/// Write the `MAOS_COHORT_DAEMON_CONFIG` TOML. `listen_addr = 127.0.0.1:0` — the
/// real port is scraped from the listening line, never pre-bound in the parent
/// (TOCTOU). `peers = []` keeps the leg hermetic (no bilateral pull attempts).
fn write_daemon_config(
    dir: &Path,
    manifest_path: &Path,
    key: &SigningKey,
    cert: &Path,
    private_key: &Path,
) -> PathBuf {
    let config = format!(
        "manifest_path = '{manifest}'\n\
         authority_keys = ['{authority}']\n\
         local_host = 'host-a'\n\
         control_spirit = 'spirit-a'\n\
         peers = []\n\
         \n\
         [tcp]\n\
         listen_addr = '127.0.0.1:0'\n\
         own_cert_chain = '{cert}'\n\
         own_private_key = '{private_key}'\n\
         peer_pins = []\n\
         \n\
         [digest_summary]\n\
         frames = 0\n\
         halts = 0\n\
         conflicts = 0\n",
        manifest = manifest_path.display(),
        authority = authority_key_hex(key),
        cert = cert.display(),
        private_key = private_key.display(),
    );
    let config_path = dir.join("daemon.toml");
    std::fs::write(&config_path, config).expect("write daemon config");
    config_path
}

struct Fixture {
    dir: PathBuf,
    config_path: PathBuf,
    audit_db: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn fixture(tag: &str) -> Fixture {
    let dir = std::env::temp_dir().join(format!(
        "maos-cohort-daemon-smoke-13-5c-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create smoke dir");
    let key = signing_key();
    // Mint the identity FIRST: the signed manifest must declare the real leaf
    // fingerprint for the local host, or the 13.6a bootstrap identity
    // reconciliation refuses the boot (review P1 — the pre-review fixture
    // exercised exactly the bypass the review flagged: a placeholder
    // fingerprint no real cert hashes to).
    let (cert, private_key, local_fingerprint) = mint_pems(&dir);
    let manifest_path = dir.join("manifest.toml");
    std::fs::write(&manifest_path, signed_manifest(&key, 1, &local_fingerprint))
        .expect("write manifest");
    let config_path = write_daemon_config(&dir, &manifest_path, &key, &cert, &private_key);
    Fixture {
        audit_db: dir.join("transparency.sqlite"),
        dir,
        config_path,
    }
}

// ─────────────────────────────────────────────────────────────────────────
// Subprocess control — stream stderr with a watchdog (D20). `.output()` would
// deadlock on a child that never exits.
// ─────────────────────────────────────────────────────────────────────────

fn maos_command(fixture: &Fixture) -> Command {
    let workspace_root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    // Story 16-1 (D-16-1-Q) — the daemon is a door ROOT: isolate it from the
    // developer's home so a real `<home>/control.json` cannot make a second
    // root here bind (and collide with a live daemon, `EndpointInUse`). HOME,
    // never MAOS_HOME — the Transparency Log under assertion is routed by
    // MAOS_AUDIT_DB below and must not move.
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_maos"));
    cmd.current_dir(workspace_root)
        // Story 21-3 — a per-fixture HOME: the daemon's `$HOME/.maos/a2a-pins.json` is
        // single-writer, and legs in this binary run concurrently.
        .env("HOME", &fixture.dir)
        .env("XDG_DATA_HOME", doorless_home::doorless_xdg_data_home())
        .env("MAOS_AUDIT_DB", &fixture.audit_db)
        // The daemon runs the full primary root (D24); skip the live LLM probe
        // exactly as `smoke_mira_nash_tcp_8_13.rs` does.
        .env("MAOS_OLLAMA_URL", "skip")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

/// Spawn the daemon and block until it prints the listening line or the
/// watchdog fires. On success returns the running child + scraped port + the
/// stderr captured so far. On failure the child is reaped and all stderr is
/// surfaced.
fn boot_until_listening(mut cmd: Command) -> Result<(Child, u16, String), String> {
    let mut child = cmd.spawn().expect("spawn maos daemon");
    let stderr = child.stderr.take().expect("piped stderr");
    let (tx, rx) = mpsc::channel::<String>();
    let reader = thread::spawn(move || {
        let mut buf = BufReader::new(stderr);
        let mut collected = String::new();
        let mut line = String::new();
        loop {
            line.clear();
            match buf.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    collected.push_str(&line);
                    if tx.send(line.clone()).is_err() {
                        // Receiver gone; keep draining so the pipe never blocks
                        // the child, but stop cloning.
                    }
                }
            }
        }
        collected
    });

    let deadline = Instant::now() + LISTEN_TIMEOUT;
    let mut port: Option<u16> = None;
    let mut seen = String::new();
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(line) => {
                seen.push_str(&line);
                if let Some(rest) = line
                    .find(LISTENING_MARKER)
                    .map(|i| &line[i + LISTENING_MARKER.len()..])
                {
                    let addr = rest.trim();
                    if let Some(p) = addr
                        .rsplit(':')
                        .next()
                        .and_then(|p| p.trim().parse::<u16>().ok())
                    {
                        port = Some(p);
                        break;
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Ok(Some(status)) = child.try_wait() {
                    // Child exited before listening — drain the rest and fail.
                    drop(rx);
                    let full = reader.join().unwrap_or_default();
                    return Err(format!(
                        "daemon exited early (status {status}) before printing the listening line.\nstderr:\n{full}"
                    ));
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                let status = match child.try_wait() {
                    Ok(Some(status)) => status,
                    Ok(None) => {
                        let _ = child.kill();
                        let status = child
                            .wait()
                            .map_err(|e| format!("failed to reap daemon: {e}"))?;
                        drop(rx);
                        let full = reader.join().unwrap_or_default();
                        return Err(format!(
                            "daemon stderr disconnected before listening while the process was still running; \
                             terminated with status {status}.\nstderr:\n{full}"
                        ));
                    }
                    Err(error) => {
                        let _ = child.kill();
                        let _ = child.wait();
                        drop(rx);
                        let full = reader.join().unwrap_or_default();
                        return Err(format!(
                            "failed to inspect daemon after stderr disconnected: {error}\nstderr:\n{full}"
                        ));
                    }
                };
                drop(rx);
                let full = reader.join().unwrap_or_default();
                return Err(format!(
                    "daemon exited early (status {status}) before printing the listening line.\nstderr:\n{full}"
                ));
            }
        }
    }

    match port {
        Some(port) => Ok((child, port, seen)),
        None => {
            let _ = child.kill();
            let _ = child.wait();
            drop(rx);
            let full = reader.join().unwrap_or_default();
            Err(format!(
                "daemon never printed the listening line within {LISTEN_TIMEOUT:?} (watchdog fired).\nstderr:\n{full}"
            ))
        }
    }
}
/// Reap a still-running daemon with `Child::kill()` (SIGKILL, D20). This skips
/// `runtime.shutdown()` — the smoke never claims graceful shutdown.
fn reap(mut child: Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// The DISTINCT `boot_nonce` values recorded in the Transparency Log rows
/// (`transparency_log.rs:646,1049` write the column per row). Returns an empty
/// vec when the TL has no rows.
fn tl_distinct_boot_nonces(db: &Path) -> Vec<i64> {
    let conn = rusqlite::Connection::open(db).expect("open transparency log");
    let mut stmt = conn
        .prepare("SELECT DISTINCT boot_nonce FROM transparency_log ORDER BY boot_nonce")
        .expect("prepare boot_nonce query");
    let rows = stmt
        .query_map([], |row| row.get::<_, i64>(0))
        .expect("query boot_nonce")
        .map(|r| r.expect("boot_nonce row"))
        .collect();
    rows
}

fn tl_collective_invocation(db: &Path) -> (i64, Vec<u8>, Vec<u8>) {
    let conn = rusqlite::Connection::open(db).expect("open transparency log");
    conn.query_row(
        "SELECT spirit_pid, capability_token, payload_redacted \
         FROM transparency_log WHERE intent = 'collective.write' \
         ORDER BY timestamp_ns DESC LIMIT 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .expect("persisted collective.write invocation")
}

/// Number of distinct on-disk Transparency Log files the run produced under the
/// fixture dir — the `open()` at `main.rs:2254` is the ONLY one after 13.5c
/// deleted TL #2, so this is exactly one. A regression that reintroduced a
/// second `TransparencyLogAdapter::open` on a different path would land a second
/// `transparency*.sqlite` here and red the assertion (the planted-second-TL
/// negative, expressed structurally: the config no longer carries a
/// `transparency_log_path` field to plant one).
fn transparency_log_files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).expect("read fixture dir") {
        let path = entry.expect("dir entry").path();
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if name.starts_with("transparency") && name.ends_with(".sqlite") {
                found.push(path);
            }
        }
    }
    found
}

// ─────────────────────────────────────────────────────────────────────────
// Hermetic leg (`Blocking`) — cohort-daemon-boots-and-serves.
// ─────────────────────────────────────────────────────────────────────────

fn boot_hermetic_daemon(fixture: &Fixture) -> Result<(Child, u16, String), String> {
    let mut cmd = maos_command(fixture);
    cmd.env("MAOS_ONE_SHOT", "cohort-a2a-daemon")
        .envs(maos_bin::outbound_io::cohort_declaration_env(
            &fixture.config_path,
        ))
        .env("MAOS_COHORT_DAEMON_CONFIG", &fixture.config_path);
    boot_until_listening(cmd)
}

#[test]
fn cohort_daemon_boots_and_serves() {
    let fixture = fixture("boots");
    let (child, port, stderr) = boot_hermetic_daemon(&fixture).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        port > 0,
        "listener bound an ephemeral port; stderr:\n{stderr}"
    );
    reap(child);

    // ── ONE Transparency Log (TL #2 deleted): exactly one on-disk TL file.
    let tl_files = transparency_log_files(&fixture.dir);
    assert_eq!(
        tl_files.len(),
        1,
        "expected exactly one Transparency Log file, found {tl_files:?}"
    );
    assert!(
        fixture.audit_db.exists(),
        "the single TL is the primary root's audit DB at {}",
        fixture.audit_db.display()
    );

    // A real daemon boot appends one bounded `cohort:daemon-started` lifecycle
    // row through the primary root's live TransparencyLogAdapter. This is
    // deliberately non-vacuous: the row's boot_nonce is the nonce with which
    // production opened the log before threading that value into the transport.
    let nonces = tl_distinct_boot_nonces(&fixture.audit_db);
    assert_eq!(
        nonces.len(),
        1,
        "one daemon boot must persist exactly one production boot_nonce; found {nonces:?}"
    );
}

// ─────────────────────────────────────────────────────────────────────────
// NFR-Rel-6 repair (AC1/D3/D21) — production-wired, not reconstructed in the
// test. Boot the real daemon twice from the SAME config and audit database.
// `run_cohort_a2a_daemon` writes one lifecycle row only after the real transport
// has bound with the primary root's boot_nonce, and the live TL stamps that row
// with its open nonce. Two distinct row values therefore prove per-boot
// variance at the shipped composition root without a test-owned nonce generator.
// ─────────────────────────────────────────────────────────────────────────

#[test]
fn daemon_boot_rows_prove_per_boot_nonce_variance() {
    let fixture = fixture("nonce-variance");

    for expected_distinct_nonces in 1..=2 {
        let (child, port, stderr) =
            boot_hermetic_daemon(&fixture).unwrap_or_else(|e| panic!("{e}"));
        assert!(
            port > 0,
            "daemon boot {expected_distinct_nonces} did not bind; stderr:\n{stderr}"
        );
        reap(child);

        let nonces = tl_distinct_boot_nonces(&fixture.audit_db);
        assert_eq!(
            nonces.len(),
            expected_distinct_nonces,
            "boot {expected_distinct_nonces} must add a distinct production boot_nonce; \
             found {nonces:?}"
        );
    }

    let tl_files = transparency_log_files(&fixture.dir);
    assert_eq!(
        tl_files.len(),
        1,
        "two boots of one config must still use one Transparency Log; found {tl_files:?}"
    );
}

#[test]
fn tenant_map_freshness_recovers_after_reissue() {
    // AC3 — the refresh loop mutates the SAME Arc<CohortManifestState> the tenant
    // map holds. Proven by observation: drive the lease stale, land a reissue
    // through the state, and show the tenant map's own freshness view recovers.
    // Same object or the test proves nothing.
    let key = signing_key();
    let pinned = PinnedAuthorityKeys::from_keys(vec![key.verifying_key()]).unwrap();
    let clock = std::sync::Arc::new(TestClock::default());
    clock.set(100);
    let audit = std::sync::Arc::new(InMemoryCohortAuditSink::default());
    let state = std::sync::Arc::new(
        CohortManifestState::load_with_clock(
            HostId("host-a".to_string()),
            &signed_manifest(&key, 1, &placeholder_fp()),
            pinned,
            audit,
            clock.clone(),
        )
        .expect("load v1 state"),
    );
    let map = TenantMapAdapter::new(std::sync::Arc::clone(&state), "host-a", true)
        .expect("tenant map from refreshable daemon state");
    let team_a = TeamId::new("team-a").unwrap();

    // Fresh at load (D6: confirmed_at = now).
    assert!(
        map.datname_for(&team_a).is_ok(),
        "tenant map resolves while the lease is fresh"
    );

    // Advance past t_stale_secs (120) — the tenant map fails closed.
    clock.set(100 + 121);
    assert!(
        matches!(map.datname_for(&team_a), Err(TenantMapError::Stale { .. })),
        "an expired lease must fail closed"
    );

    // A reissue landed through the state refreshes confirmed_at; the SAME map
    // recovers without being rebuilt.
    state
        .apply_reissue(&signed_manifest(&key, 2, &placeholder_fp()))
        .expect("apply v2 reissue");
    assert!(
        map.datname_for(&team_a).is_ok(),
        "the tenant map observes the shared state's refresh (same Arc)"
    );
}

// ─────────────────────────────────────────────────────────────────────────
// Negative (`Blocking`) — a non-daemon process must REFUSE, not silently
// disable the tenant map (AC3/D8/K3). The refusal lives inside the
// MAOS_LOOM_POSTGRES arm (K9); a bogus connection string is never reached
// because `TenantMapAdapter::new`/`tenant_map_for_store` fail first.
// ─────────────────────────────────────────────────────────────────────────

fn run_to_completion(mut cmd: Command) -> (bool, String) {
    // These invocations are expected to FAIL fast at the tenant-map construction
    // (before any Postgres connection), so `.output()` is safe here — the child
    // exits on its own.
    let output = cmd.output().expect("run maos");
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    (output.status.success(), stderr)
}

#[test]
fn non_daemon_process_with_config_refuses_unrefreshable() {
    let fixture = fixture("neg-unrefreshable");
    let mut cmd = maos_command(&fixture);
    // Config present, home team + postgres set, but NOT in cohort-a2a-daemon
    // mode → refreshable_source == false → SourceUnrefreshable.
    cmd.envs(maos_bin::outbound_io::cohort_declaration_env(
        &fixture.config_path,
    ))
    .env("MAOS_COHORT_DAEMON_CONFIG", &fixture.config_path)
    .env("MAOS_LOOM_POSTGRES", "postgresql://unreached")
    .env("MAOS_LOOM_HOME_TEAM", "team-a")
    .env_remove("MAOS_ONE_SHOT");
    let (ok, stderr) = run_to_completion(cmd);
    assert!(
        !ok,
        "a non-daemon process must REFUSE to boot tenant mode; stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("not refreshable") || stderr.contains("SourceUnrefreshable"),
        "refusal must be the typed SourceUnrefreshable, not silent None; stderr:\n{stderr}"
    );
}

#[test]
fn non_daemon_process_without_config_refuses_source_unavailable() {
    let fixture = fixture("neg-unavailable");
    let mut cmd = maos_command(&fixture);
    // No daemon config at all → SourceUnavailable (13.1's original refusal,
    // preserved: the function is unchanged, only main.rs:2286's argument moved).
    cmd.env_remove("MAOS_COHORT_DAEMON_CONFIG")
        .env("MAOS_LOOM_POSTGRES", "postgresql://unreached")
        .env("MAOS_LOOM_HOME_TEAM", "team-a")
        .env_remove("MAOS_ONE_SHOT");
    let (ok, stderr) = run_to_completion(cmd);
    assert!(
        !ok,
        "tenant mode with no manifest source must REFUSE; stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("verified tenant-map source") || stderr.contains("SourceUnavailable"),
        "refusal must be the typed SourceUnavailable; stderr:\n{stderr}"
    );
}

#[test]
fn daemon_mode_without_config_preserves_typed_error() {
    let fixture = fixture("neg-noconfig");
    let mut cmd = maos_command(&fixture);
    cmd.env("MAOS_ONE_SHOT", "cohort-a2a-daemon")
        .env_remove("MAOS_COHORT_DAEMON_CONFIG");
    let (ok, stderr) = run_to_completion(cmd);
    assert!(
        !ok,
        "cohort-a2a-daemon mode with no config must fail; stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("MAOS_COHORT_DAEMON_CONFIG must name the daemon TOML"),
        "the pre-13.5c typed error must be preserved; stderr:\n{stderr}"
    );
}

#[test]
fn daemon_config_rejects_removed_own_boot_nonce() {
    // AC1 — `own_boot_nonce` and `transparency_log_path` were removed from
    // CohortDaemonFileConfig; `#[serde(deny_unknown_fields)]` makes a stale
    // config carrying them fail to PARSE — a typed error, not a panic. This is
    // the fail-closed core of the NFR-Rel-6 repair: an operator can no longer
    // pin a static A2A boot nonce (D3/K2). Surfaced only in daemon mode (K1).
    let fixture = fixture("neg-static-nonce");
    let valid = std::fs::read_to_string(&fixture.config_path).unwrap();
    let stale = format!("own_boot_nonce = 123\n{valid}");
    let stale_path = fixture.dir.join("stale-daemon.toml");
    std::fs::write(&stale_path, stale).unwrap();
    let mut cmd = maos_command(&fixture);
    cmd.env("MAOS_ONE_SHOT", "cohort-a2a-daemon")
        .envs(maos_bin::outbound_io::cohort_declaration_env(&stale_path))
        .env("MAOS_COHORT_DAEMON_CONFIG", &stale_path);
    let (ok, stderr) = run_to_completion(cmd);
    assert!(
        !ok,
        "a config carrying own_boot_nonce must fail to boot; stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("own_boot_nonce"),
        "the parse failure must name the removed field; stderr:\n{stderr}"
    );
}

// ─────────────────────────────────────────────────────────────────────────
// Live leg (`AdvisorySubstrate`, #[ignore]) — tenant route boots and serves.
// The daemon must drive Researcher's production `on_idle` hook through the
// mediated collective port and leave the readiness row in team A only.
// Serialized behind PG_LOCK; panics if either substrate env is unset.
// ─────────────────────────────────────────────────────────────────────────

static PG_LOCK: Mutex<()> = Mutex::new(());

fn psql_scalar(conn: &str, sql: &str) -> Result<String, String> {
    let output = Command::new("psql")
        .arg(conn)
        .args(["-Atc", sql])
        .output()
        .map_err(|error| format!("spawn psql: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "psql failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[test]
#[ignore = "AdvisorySubstrate: requires MAOS_TEST_POSTGRES_TEAM_A (live Postgres, datname maos_team_a)"]
fn tenant_mode_boots_on_live_substrate() {
    let _evidence = evidence_record::attest("tenant_mode_boots_on_live_substrate");
    let _guard = PG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let conn = std::env::var("MAOS_TEST_POSTGRES_TEAM_A")
        .expect("MAOS_TEST_POSTGRES_TEAM_A must be set for the live tenant-boot leg");
    let wrong_conn = std::env::var("MAOS_TEST_POSTGRES_TEAM_B")
        .expect("MAOS_TEST_POSTGRES_TEAM_B must be set for the live refusal control");
    // Team B must carry the real schema before the leak assertion below means
    // anything. Booting the daemon against team A installs the schema there,
    // but nothing installs it in team B — and a `SELECT count(*)` against a
    // table that does not exist cannot observe a leak: on a fresh CI database
    // it errors, and "no table" would otherwise read as "no leak" forever.
    // Install it from the production DDL so team B is a database that COULD
    // receive the row and demonstrably does not.
    let schema_sql =
        maos_loom_lite::schema::create_schema_sql(maos_loom_lite::schema::DEFAULT_VECTOR_DIM);
    psql_scalar(&wrong_conn, &schema_sql).expect("install team B schema");
    let clear_probe = "DO $$ BEGIN IF to_regclass('public.collective_memory') IS NOT NULL THEN DELETE FROM collective_memory WHERE key = 'researcher/collective-route-ready'; END IF; END $$;";
    psql_scalar(&conn, clear_probe).expect("clear team A readiness row");
    psql_scalar(&wrong_conn, clear_probe).expect("clear team B readiness row");

    let fixture = fixture("live");
    let tenant_audit_db = fixture.dir.join("teams/team-a/transparency.sqlite");
    let mut cmd = maos_command(&fixture);
    cmd.env("MAOS_ONE_SHOT", "cohort-a2a-daemon")
        .envs(maos_bin::outbound_io::declaration_env(
            Some(&fixture.config_path),
            Some(&conn),
        ))
        .env("MAOS_COHORT_DAEMON_CONFIG", &fixture.config_path)
        .env("MAOS_LOOM_POSTGRES", &conn)
        .env("MAOS_LOOM_HOME_TEAM", "team-a");
    let (child, port, stderr) =
        boot_until_listening(cmd).unwrap_or_else(|e| panic!("live tenant boot failed: {e}"));
    assert!(
        port > 0,
        "tenant-mode daemon bound no listener; stderr:\n{stderr}"
    );
    reap(child);

    let mut route_cmd = maos_command(&fixture);
    route_cmd
        .args(["run", "spirits/researcher/manifest.toml", "--once"])
        .envs(maos_bin::outbound_io::declaration_env(
            Some(&fixture.config_path),
            Some(&conn),
        ))
        .env("MAOS_COHORT_DAEMON_CONFIG", &fixture.config_path)
        .env("MAOS_LOOM_POSTGRES", &conn)
        .env("MAOS_LOOM_HOME_TEAM", "team-a");
    let (route_ok, route_stderr) = run_to_completion(route_cmd);
    assert!(
        route_ok,
        "real Researcher --once route failed:\n{route_stderr}"
    );
    let (audit_pid, audit_token, audit_payload) = tl_collective_invocation(&tenant_audit_db);
    assert_eq!(
        audit_token.len(),
        32,
        "audit reference is the capability token id"
    );
    assert!(
        String::from_utf8_lossy(&audit_payload).contains("researcher/collective-route-ready"),
        "audit payload must carry the physical store-row key"
    );
    let team_a_count = psql_scalar(
        &conn,
        "SELECT count(*) FROM collective_memory WHERE key = 'researcher/collective-route-ready'",
    )
    .expect("query team A readiness row")
    .parse::<i64>()
    .expect("team A count");
    let team_b_count = psql_scalar(
        &wrong_conn,
        "SELECT count(*) FROM collective_memory WHERE key = 'researcher/collective-route-ready'",
    )
    .expect("query team B readiness row")
    .parse::<i64>()
    .expect("team B count");
    assert_eq!(
        team_a_count, 1,
        "Researcher on_idle never served team A; stderr:\n{route_stderr}"
    );
    assert_eq!(team_b_count, 0, "team A readiness row leaked into team B");
    // ⚠ THIS ASSERTION PINNED A DEFECT. It demanded `audit_pid == 0` while its
    // own message demanded "the loaded Researcher pid" — and those are opposites.
    // `NEXT_SPIRIT_PID` is `AtomicU32::new(1)` (scheduler_loop.rs:29), so a
    // loaded Spirit can NEVER hold pid 0; pid 0 is the placeholder that
    // `spirit_pid: 0` defaults use, and admission.rs:24-27 states the rule
    // outright: "the pid does not exist until `allocate_pid()` inside `load`.
    // Admitting a placeholder pid would make every live port fail closed."
    // So the green state this test used to require was an audit row recording
    // an UNASSIGNED requester — a transparency-log entry that named nobody.
    // Story 16-6's `provenance -> load -> admit -> start` re-ordering made the
    // row carry the real pid, and this test went red for doing the right thing.
    //
    // Corrected to the contract rather than re-pinned to the new literal: `1`
    // is merely today's allocation order and would break the moment anything
    // loads a Spirit before the Researcher. What must hold is that the audit
    // requester is a REAL allocated pid, never the placeholder.
    // Measured RED before this change on two independent substrates (CI job
    // 106339757344 and a local postgresql-17 + pgvector provisioning), both
    // `left: 1, right: 0`.
    assert_ne!(
        audit_pid, 0,
        "audit requester must be the REAL pid allocated to the loaded \
         Researcher, never the 0 placeholder; a collective.write row naming pid \
         0 is an audit row that names nobody. stderr:\n{route_stderr}"
    );

    // The same signed manifest declares team-a -> maos_team_a. Pointing the
    // daemon at team B must fail at the tenant connection-assignment guard.
    let mut wrong_cmd = maos_command(&fixture);
    wrong_cmd
        .env("MAOS_ONE_SHOT", "cohort-a2a-daemon")
        .envs(maos_bin::outbound_io::declaration_env(
            Some(&fixture.config_path),
            Some(&wrong_conn),
        ))
        .env("MAOS_COHORT_DAEMON_CONFIG", &fixture.config_path)
        .env("MAOS_LOOM_POSTGRES", wrong_conn)
        .env("MAOS_LOOM_HOME_TEAM", "team-a");
    let refusal = match boot_until_listening(wrong_cmd) {
        Ok((child, _, stderr)) => {
            reap(child);
            panic!("wrong tenant database unexpectedly booted; stderr:\n{stderr}");
        }
        Err(error) => error,
    };
    assert!(
        (refusal.contains("TenantConnectionMismatch")
            || refusal.contains("tenant connection mismatch"))
            && refusal.contains("expected database"),
        "wrong-database refusal must identify the tenant boundary; error:\n{refusal}"
    );
}

#[test]
fn production_collective_calls_share_one_atomic_pid_binding() {
    // ⚠ Story 16-6 — the whole test read `../src/main.rs` and had been a
    // NULL CONTROL since the three `collective_*` methods were relocated to
    // `cross_team_crossing.rs`: `find("fn collective_write(")` was `None`,
    // so it panicked on its first iteration and asserted NOTHING about the
    // shared binding it exists to protect. Measured at HEAD:
    // `fn collective_write(` occurs 0 times in main.rs and 3 times
    // (write/read/scan) in cross_team_crossing.rs, and
    // `CapabilityRegistryPort::record_invocation` is 0 / 3 the same way.
    //
    // The invariant genuinely spans TWO files, so each half now reads the
    // file that owns it: the cap-gated collective calls and their
    // correlation audits live in `cross_team_crossing.rs`, while the tenant
    // registration that must reuse the same reloaded pid is in `main.rs`'s
    // composition root.
    const COLLECTIVE: &str = include_str!("../src/cross_team_crossing.rs");
    const MAIN: &str = include_str!("../src/main.rs");
    for method in ["write", "read", "scan"] {
        let signature = format!("fn collective_{method}(");
        let start = COLLECTIVE
            .find(&signature)
            .unwrap_or_else(|| panic!("missing production {signature}"));
        let tail = &COLLECTIVE[start..];
        let end = tail
            .find("\n    }\n")
            .unwrap_or_else(|| panic!("unterminated production {signature}"));
        let body = &tail[..end];
        assert_eq!(
            COLLECTIVE
                .matches(&format!(".collective_{method}("))
                .count(),
            1,
            "collective_{method} must have exactly one production kernel call site"
        );
        assert_eq!(
            body.matches("let spirit_pid = self.spirit_pid.load(")
                .count(),
            1,
            "collective_{method} must load the shared AtomicU32 exactly once"
        );
        assert!(
            body.contains("self.issue(spirit_pid,"),
            "collective_{method} token issuance must use the loaded binding"
        );
        assert!(
            body.contains(&format!(
                ".collective_{method}(\n                spirit_pid,"
            )),
            "collective_{method} kernel call must use the same loaded binding"
        );
        assert_eq!(
            body.matches("CapabilityRegistryPort::record_invocation")
                .count(),
            1,
            "collective_{method} must persist exactly one correlation audit"
        );
        assert!(
            body.contains(&format!("\"collective.{method}\""))
                && body.contains("payload.as_bytes()"),
            "collective_{method} correlation audit must bind its own intent to the row-identity payload"
        );
    }

    let registration = MAIN
        .split_once("TenantMapPort::register_spirit(")
        .expect("production tenant registration call")
        .1;
    assert!(
        registration.contains("bound_pid,"),
        "registration must use the pid reloaded from the shared AtomicU32"
    );
    assert_eq!(
        COLLECTIVE
            .matches("CapabilityRegistryPort::record_invocation")
            .count(),
        3,
        "production collective write, read, and scan must each persist one correlation audit"
    );
}

#[test]
fn composition_root_does_not_seed_manifest_scopes() {
    // Story 15-3 (F13) — the verb table lands in its own `src/verbs.rs`, so
    // the roster grows 17 → 18 DELIBERATELY: this assertion is a doorbell,
    // not a wall, and the sanctioned move is to ring it. The negative below
    // (no `manifest_scopes`) applies to `verbs.rs` like every other file: it
    // is a pure argv table and must never seed the manifest-derived policy
    // table.
    // Story 16-2 (D-16-2-B) — 20 → 21: `shell_host.rs` joins the roster (the
    // production ShellHost). Story 16-3 — 21 → 22: `supervision.rs` joins it.
    // Story 16-4 — 22 → 23: `purge.rs` joins it.
    // Story 16-6 — 23 → 24: `admission.rs` joins it.
    // Story 17-3c — 24 → 25: `spirit_session.rs` joins it (CI repair
    // 2026-10-06: 17-3c added the file without ringing this doorbell).
    // Story 17-4 — 27 → 28: `hook_pump.rs` joins it.
    // Story 18-1 — 28 → 29: `butler_root.rs` joins it.
    // Story 18-3 — 29 → 30: `researcher_root.rs` joins it.
    // Story 19-7 — 31 → 32: `repin_door.rs` joins it.
    // Story 19-1 — 32 → 33: `orchestrator_root.rs` joins it.
    // Story 19-3 — 33 → 34: `worker_workspace.rs` joins it.
    // Story 19-6 — 34 → 35: `replica_resolver.rs` joins it.
    // Story 20-13 — 38 → 39: `crypto_provider.rs` joins the scanned roster.
    // Story 20-9 — 39 → 40: `spawned_lifecycle.rs` joins it.
    // Story 20-9 (round 4) — 40 → 41: `invocation.rs` joins it.
    // Story 24.4 — 66 → 67: `policy_containment.rs` joins it.
    // Story 24.5 — 63 → 66: `collective_digest_producer.rs`, `collective_governance.rs` and
    // `collective_read_port.rs` join it.
    // Story 28.4 — 77 → 78: `spirit_eval.rs` joins it (its `spirit_eval/collect.rs` submodule is,
    // like `worker_workspace/quota.rs`, not a top-level file and is not counted).
    // Epic 35 — 83 → 99: sixteen new files join the roster (listed at its end).
    // Story 43.9 — 107 → 108: `verify_intake.rs` joins it (the hole 6 and 7 claim legs).
    // Ring the doorbell, do not widen the wall.
    const SCANNED_SOURCE_FILES: [(&str, &str); 117] = [
        ("main.rs", include_str!("../src/main.rs")),
        ("verify_intake.rs", include_str!("../src/verify_intake.rs")),
        ("workflow.rs", include_str!("../src/workflow.rs")),
        ("invocation.rs", include_str!("../src/invocation.rs")),
        (
            "spawned_lifecycle.rs",
            include_str!("../src/spawned_lifecycle.rs"),
        ),
        (
            "crypto_provider.rs",
            include_str!("../src/crypto_provider.rs"),
        ),
        (
            "skill_authoring.rs",
            include_str!("../src/skill_authoring.rs"),
        ),
        ("egress.rs", include_str!("../src/egress.rs")),
        // Story 16-6 — the extracted `load → admit → start` path. Enrolled
        // deliberately and NOT whitelisted below: the door's load must never
        // seed or consume `manifest_scopes` — that table is `admit_spirit`'s
        // to write — and this negative is what says so.
        ("admission.rs", include_str!("../src/admission.rs")),
        // Story 24.2 — the inbox projection reads producers through their own read-only views.
        ("inbox_door.rs", include_str!("../src/inbox_door.rs")),
        // Story 24.6 — the budget modules resolve Spirits through the live scheduler only.
        (
            "budget_control.rs",
            include_str!("../src/budget_control.rs"),
        ),
        ("budget_deny.rs", include_str!("../src/budget_deny.rs")),
        ("budget_policy.rs", include_str!("../src/budget_policy.rs")),
        // Story 24.3 — the approval hold resolves instances from live control blocks only.
        ("approval_hold.rs", include_str!("../src/approval_hold.rs")),
        ("tenant_map.rs", include_str!("../src/tenant_map.rs")),
        (
            "cross_team_consent.rs",
            include_str!("../src/cross_team_consent.rs"),
        ),
        ("env_contract.rs", include_str!("../src/env_contract.rs")),
        ("task_attempt.rs", include_str!("../src/task_attempt.rs")),
        ("policy_cmd.rs", include_str!("../src/policy_cmd.rs")),
        ("policy_gate.rs", include_str!("../src/policy_gate.rs")),
        (
            "evidence_cycle.rs",
            include_str!("../src/evidence_cycle.rs"),
        ),
        ("otel_wiring.rs", include_str!("../src/otel_wiring.rs")),
        ("a2a_authority.rs", include_str!("../src/a2a_authority.rs")),
        ("a2a_card.rs", include_str!("../src/a2a_card.rs")),
        (
            "a2a_card_issue.rs",
            include_str!("../src/a2a_card_issue.rs"),
        ),
        ("a2a_cmd.rs", include_str!("../src/a2a_cmd.rs")),
        ("host_mcp.rs", include_str!("../src/host_mcp.rs")),
        ("mcp_listener.rs", include_str!("../src/mcp_listener.rs")),
        (
            "reach_authority.rs",
            include_str!("../src/reach_authority.rs"),
        ),
        ("a2a_listener.rs", include_str!("../src/a2a_listener.rs")),
        ("a2a_outbound.rs", include_str!("../src/a2a_outbound.rs")),
        ("a2a_view.rs", include_str!("../src/a2a_view.rs")),
        ("host_a2a.rs", include_str!("../src/host_a2a.rs")),
        ("lib.rs", include_str!("../src/lib.rs")),
        ("worker_cli.rs", include_str!("../src/worker_cli.rs")),
        (
            "migration_plan.rs",
            include_str!("../src/migration_plan.rs"),
        ),
        (
            "escape_detector_consumer.rs",
            include_str!("../src/escape_detector_consumer.rs"),
        ),
        (
            "enterprise_identity.rs",
            include_str!("../src/enterprise_identity.rs"),
        ),
        (
            "enterprise_pdp_runtime.rs",
            include_str!("../src/enterprise_pdp_runtime.rs"),
        ),
        (
            "cassette_replay.rs",
            include_str!("../src/cassette_replay.rs"),
        ),
        // Story 13.6b — the cross-team crossing emitter/applier. Listed here so
        // the 13.5d manifest-scope negative covers it: the crossing reads the
        // verified manifest only through the shipped consent/tenant adapters and
        // must never seed scopes at the composition root.
        (
            "cross_team_crossing.rs",
            include_str!("../src/cross_team_crossing.rs"),
        ),
        // Story 13.6d — read-only foreign artifact adapter. It must consume the
        // verified consent decision, never seed manifest scopes itself.
        (
            "cross_wall_log_read.rs",
            include_str!("../src/cross_wall_log_read.rs"),
        ),
        // j1-crosshost-1a — the frame-borne delegation leg and the topology parser.
        // Listed so the 13.5d negative covers them: the delegation consumer receives
        // a consent-bearing frame and spawns a worker, and it must never seed the
        // manifest-derived policy table at the composition root.
        ("delegation.rs", include_str!("../src/delegation.rs")),
        ("topology.rs", include_str!("../src/topology.rs")),
        // j1-crosshost-2b AC1.1 — the relocated `maos run` worker-spawn surface
        // (`[cli_wrapper]` admission, host grants, the enterprise-governed mint,
        // the subprocess bridge). Listed so the 13.5d negative covers it: the
        // worker-spawn path receives a host-granted tier and a cap-token and must
        // never seed the manifest-derived policy table.
        ("worker_spawn.rs", include_str!("../src/worker_spawn.rs")),
        // Story 14-2a — the production peer-certificate rotation trigger's
        // wiring (the real `T_grace` deadline + the operator read seam). Listed
        // so the 13.5d negative covers it: the rotation control receives its
        // trust planes from the running transport and must never seed the
        // manifest-derived policy table.
        ("cert_rotation.rs", include_str!("../src/cert_rotation.rs")),
        // Story 15-3 (F13) — the single verb table (`VERBS`,
        // `MAOS_ONE_SHOT_MODES`, `verbs::dispatch`). Listed so the 13.5d
        // negative covers it: the table resolves argv tokens only and must
        // never seed the manifest-derived policy table.
        ("verbs.rs", include_str!("../src/verbs.rs")),
        // Story 28.4 — the offline Spirit evaluation verbs: they replay and score recorded
        // completions and must never seed the manifest-derived policy table.
        ("spirit_eval.rs", include_str!("../src/spirit_eval.rs")),
        // Story 15-6 — authoritative inference-mode resolution. Listed so its
        // composition-root inputs cannot become a manifest-scope back-channel.
        (
            "inference_mode.rs",
            include_str!("../src/inference_mode.rs"),
        ),
        // Story 16-1 (D-16-1-N) — the operator door's port implementation and
        // the store lock set. Listed so the 13.5d negative covers it: the
        // door reaches the daemon's kernel objects through typed commands and
        // must never seed the manifest-derived policy table.
        ("operator_door.rs", include_str!("../src/operator_door.rs")),
        // Story 25.1 — `maos verify`: observation exercises, corpus legs and the signed
        // report. Listed so the negative covers them: they check and attest and must never
        // seed the manifest-derived policy table.
        ("verify.rs", include_str!("../src/verify.rs")),
        ("verify_corpus.rs", include_str!("../src/verify_corpus.rs")),
        (
            "verify_exercises.rs",
            include_str!("../src/verify_exercises.rs"),
        ),
        // Story 24.5 — the collective digest producer, the receiver's delegation check and
        // the door seam. Listed so the negative covers them: they attest and verify a read
        // and must never seed the manifest-derived policy table.
        (
            "collective_digest_producer.rs",
            include_str!("../src/collective_digest_producer.rs"),
        ),
        (
            "collective_governance.rs",
            include_str!("../src/collective_governance.rs"),
        ),
        (
            "collective_read_port.rs",
            include_str!("../src/collective_read_port.rs"),
        ),
        // Story 24.4 — containment rules, intake and reconciler: they submit door commands
        // and must never seed the manifest-derived policy table.
        (
            "policy_containment.rs",
            include_str!("../src/policy_containment.rs"),
        ),
        ("shell_host.rs", include_str!("../src/shell_host.rs")),
        (
            "installed_spirits.rs",
            include_str!("../src/installed_spirits.rs"),
        ),
        ("yank_policy.rs", include_str!("../src/yank_policy.rs")),
        // Story 16-3 (D-16-3-C/M) — Worker supervision and root shutdown.
        // Listed so the 13.5d negative covers it: the supervisor receives
        // already-constructed kernel handles and a host-granted tier, and must
        // never seed the manifest-derived policy table.
        ("supervision.rs", include_str!("../src/supervision.rs")),
        // Story 16-4 — authoritative typed MAOS-footprint enumeration and
        // offline purge. It must not seed manifest-derived policy scopes.
        ("purge.rs", include_str!("../src/purge.rs")),
        ("purge_runtime.rs", include_str!("../src/purge_runtime.rs")),
        // Story 17-3c — governed sessions over the subprocess frame bridge.
        // The session adopts one admitted SCB and reads its declared
        // `iac.send` peer classes from that admission result, never from the
        // manifest-derived policy table.
        (
            "spirit_session.rs",
            include_str!("../src/spirit_session.rs"),
        ),
        // Story 17-3d — the one governed recall path (native port and in-band
        // WASM service). It mints through the enterprise-governed issuer at the
        // bound pid and must never seed the manifest-derived policy table.
        (
            "recall_mediation.rs",
            include_str!("../src/recall_mediation.rs"),
        ),
        // Story 17-4 — the telemetry hook pump and consolidation watchdog.
        // Delivery eligibility is read from the live SCB and the admission
        // that registered the pid, never from the manifest-derived policy
        // table.
        ("hook_pump.rs", include_str!("../src/hook_pump.rs")),
        // Story 18-1 — Butler's composition-root seam (morning-digest rollover,
        // the pass outcome). It must never seed the manifest-derived policy table.
        ("butler_root.rs", include_str!("../src/butler_root.rs")),
        // Story 18-3 — the Researcher's composition-root seam (provider rule,
        // per-pass mint, seed journal, the pass verdict). It must never seed
        // the manifest-derived policy table.
        (
            "researcher_root.rs",
            include_str!("../src/researcher_root.rs"),
        ),
        // Story 19-7 — the re-pin consent door. It reaches only the live
        // transport's pin store and the Approval Decision Log, and must never
        // seed the manifest-derived policy table.
        ("repin_door.rs", include_str!("../src/repin_door.rs")),
        // Story 19-1 — the Orchestrator's one construction, the `--epic` load
        // and the per-section distillate. It must never seed the
        // manifest-derived policy table.
        (
            "orchestrator_root.rs",
            include_str!("../src/orchestrator_root.rs"),
        ),
        // Story 19-3 — the per-Worker T3 workspace (create, snapshot, diff).
        // It reads only the Worker's own workspace and must never seed the
        // manifest-derived policy table.
        (
            "worker_workspace.rs",
            include_str!("../src/worker_workspace.rs"),
        ),
        // Story 19-6 — the root's FR50 replica resolver. It reads only the
        // root's armed state and must never seed the manifest-derived policy
        // table.
        (
            "replica_resolver.rs",
            include_str!("../src/replica_resolver.rs"),
        ),
        // Later-registry-quarantine closure — the durable hold store. It reads and writes only
        // its own hold file and never seeds the manifest-derived policy table.
        ("quarantine.rs", include_str!("../src/quarantine.rs")),
        // Story 22-1 — the Host file loader. It reads only its own file and the cast
        // manifests and never seeds the manifest-derived policy table.
        ("host_config.rs", include_str!("../src/host_config.rs")),
        // Story 22-4 — the directed-task registry and its Transparency-Log read-back. It
        // reads only audit rows and never seeds the manifest-derived policy table.
        ("directed_task.rs", include_str!("../src/directed_task.rs")),
        // Story 22-6 — the audit-store rotation task and cursor-floor registry. It reads only the
        // Transparency Log and the escape tail's cursors and never seeds the manifest-derived
        // policy table.
        (
            "audit_rotation.rs",
            include_str!("../src/audit_rotation.rs"),
        ),
        ("audit_status.rs", include_str!("../src/audit_status.rs")),
        // Story 22-8 — the native directed leg (Mira's runner, her pid-bound memory, the minted
        // Inference Port). It reads only its own pid-bound memory and never seeds the
        // manifest-derived policy table.
        ("native_task.rs", include_str!("../src/native_task.rs")),
        // Story 23-2 — the per-pid assertion scope registry. It reads only the process
        // environment and never seeds the manifest-derived policy table.
        (
            "assertion_supply.rs",
            include_str!("../src/assertion_supply.rs"),
        ),
        // Story 23-2 — the bounded name resolver. It reads only DNS answers and never seeds the
        // manifest-derived policy table.
        (
            "bounded_resolver.rs",
            include_str!("../src/bounded_resolver.rs"),
        ),
        // Story 23-1 — the MCP OAuth wiring; it never seeds the manifest-derived policy table.
        ("mcp_oauth.rs", include_str!("../src/mcp_oauth.rs")),
        // Story 23-2 — the governed digest-read decorator. It runs the governance chain around
        // the cohort state; it never seeds the manifest-derived policy table.
        (
            "governed_digest_read.rs",
            include_str!("../src/governed_digest_read.rs"),
        ),
        // Story 22-8 — the in-process A2A cast. It reads only declared peers and journals only
        // the advisory rows; it never seeds the manifest-derived policy table.
        ("loopback_cast.rs", include_str!("../src/loopback_cast.rs")),
        // Story 22-8 — the boot-time halt carry-over. It reads only audit rows and never seeds
        // the manifest-derived policy table.
        ("halt_carry.rs", include_str!("../src/halt_carry.rs")),
        // Story 23-6 — the air-gap lane table. It never seeds the manifest-derived policy table.
        ("butler_lanes.rs", include_str!("../src/butler_lanes.rs")),
        // Story 24-1 — the operator principal: trust roots, one-shot replay guard and the
        // daemon wiring. None seeds the manifest-derived policy table.
        (
            "operator_trust.rs",
            include_str!("../src/operator_trust.rs"),
        ),
        (
            "operator_oneshot.rs",
            include_str!("../src/operator_oneshot.rs"),
        ),
        (
            "operator_wiring.rs",
            include_str!("../src/operator_wiring.rs"),
        ),
        // Story 26.1 — the `--parallel` slot bookkeeping. Pure state; it never seeds the
        // manifest-derived policy table.
        ("fleet.rs", include_str!("../src/fleet.rs")),
        // Story 26.3 — the Worker egress usage meter. It writes cost frames and never seeds the
        // manifest-derived policy table.
        ("egress_usage.rs", include_str!("../src/egress_usage.rs")),
        // The request's plan shapes and digest. Pure functions of the request; they never seed
        // the manifest-derived policy table.
        (
            "inference_plan.rs",
            include_str!("../src/inference_plan.rs"),
        ),
        // The tool-turn tracer reads the capability registry's verified scope for ownership and
        // the digest-only replay keeps evidence; neither seeds the manifest-derived policy table.
        (
            "continuation_replay.rs",
            include_str!("../src/continuation_replay.rs"),
        ),
        (
            "continuation_tracer.rs",
            include_str!("../src/continuation_tracer.rs"),
        ),
        (
            "model_attribution.rs",
            include_str!("../src/model_attribution.rs"),
        ),
        (
            "model_profiles.rs",
            include_str!("../src/model_profiles.rs"),
        ),
        // Epic 35 — 83 → 98: every file below was checked to hold no `manifest_scopes`; none
        // seeds or consumes the manifest-derived policy table.
        ("budget_gate.rs", include_str!("../src/budget_gate.rs")),
        (
            "effective_settings.rs",
            include_str!("../src/effective_settings.rs"),
        ),
        ("egress_budget.rs", include_str!("../src/egress_budget.rs")),
        ("host_paths.rs", include_str!("../src/host_paths.rs")),
        (
            "host_remote_door.rs",
            include_str!("../src/host_remote_door.rs"),
        ),
        (
            "launch_compile.rs",
            include_str!("../src/launch_compile.rs"),
        ),
        (
            "launch_preflight.rs",
            include_str!("../src/launch_preflight.rs"),
        ),
        ("crash_points.rs", include_str!("../src/crash_points.rs")),
        ("host_tasks.rs", include_str!("../src/host_tasks.rs")),
        ("mcp_live.rs", include_str!("../src/mcp_live.rs")),
        ("outbound_io.rs", include_str!("../src/outbound_io.rs")),
        ("preflight_cmd.rs", include_str!("../src/preflight_cmd.rs")),
        (
            "provider_catalog.rs",
            include_str!("../src/provider_catalog.rs"),
        ),
        ("provider_kind.rs", include_str!("../src/provider_kind.rs")),
        // Story 38.8; holds no `manifest_scopes`.
        ("guest_imports.rs", include_str!("../src/guest_imports.rs")),
        (
            "publisher_trust.rs",
            include_str!("../src/publisher_trust.rs"),
        ),
        ("task_boot.rs", include_str!("../src/task_boot.rs")),
        ("tls_listener.rs", include_str!("../src/tls_listener.rs")),
        ("toml_reason.rs", include_str!("../src/toml_reason.rs")),
        (
            "upgrade_report.rs",
            include_str!("../src/upgrade_report.rs"),
        ),
        ("verify_hole2.rs", include_str!("../src/verify_hole2.rs")),
        // Epic 37 — story 37.4; holds no `manifest_scopes`.
        ("witness_host.rs", include_str!("../src/witness_host.rs")),
    ];
    let source_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let source_file_count = std::fs::read_dir(&source_dir)
        .expect("maos-bin source directory")
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "rs")
        })
        .count();
    assert_eq!(
        SCANNED_SOURCE_FILES.len(),
        source_file_count,
        "every maos-bin src/*.rs file must be listed so new files cannot evade this negative"
    );

    for (file_name, source) in SCANNED_SOURCE_FILES {
        if file_name == "enterprise_pdp_runtime.rs" {
            // Whitelisted: read-only roster derivation in `known_spirit_pids` plus test helpers.
            continue;
        }
        if file_name == "verify_exercises.rs" {
            // Whitelisted (Story 25.1): `maos verify` builds throwaway in-memory policy tables
            // inside its isolated exercise state (I1/I9/I14 observations); they are never the
            // daemon's table and never reach a daemon.
            continue;
        }
        assert_eq!(
            source.matches("manifest_scopes").count(),
            0,
            "{file_name} must never seed or consume the manifest-derived policy table"
        );
    }
}
