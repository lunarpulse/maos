#![forbid(unsafe_code)]

//! Story 25.1 (S2) — the installed assets behind `maos verify`: the pinned
//! sandbox-escape corpus (identity, then enforcement inside verified T3) and the
//! I9 build-time scan record.
//!
//! Assets live in an installed directory (`$MAOS_VERIFY_ASSETS`, else
//! `<exe dir>/../share/maos/verify`); nothing is fetched or built on demand. The
//! digest of every shipped file is pinned in this binary (`verify-assets.manifest`):
//! a missing asset directory is SKIPPED, a modified, missing-from-an-installed-set
//! or unpinned file is FAIL. Corpus identity (parse, exact inventory, the named
//! withdrawal) is never confused with enforcement (the confined runs).

use std::path::{Path, PathBuf};

use crate::verify::Leg;

pub const INVENTORY_ID: &str = "corpus.inventory";
pub const ENFORCEMENT_ID: &str = "corpus.enforcement";

const MANIFEST: &str = include_str!("../verify-assets.manifest");
const CORPUS_DIR: &str = "t3-escape-corpus-v1";
const I9_RECORD: &str = "i9/i9-scan-record.json";
const PROBE: &str = "probe/t3-network-escape-probe";

const INVENTORY_TITLE: &str = "escape corpus is exactly the pinned inventory";
const INVENTORY_SOURCE: &str = "installed corpus assets, digests pinned in the binary";
const INVENTORY_LIMIT: &str =
    "identity only: parse and accounting, not enforcement; one withdrawn scenario is named, never counted as executed";
const ENFORCEMENT_TITLE: &str = "every executable escape scenario is blocked inside verified T3";
const ENFORCEMENT_SOURCE: &str =
    "confined T3 runs through production spawn_and_bridge with the signed image lock";
const ENFORCEMENT_LIMIT: &str =
    "claims only the named container boundary; needs a provisioned runtime, signed image lock and the installed probe, otherwise SKIPPED";
const I9_TITLE: &str = "kernel holds no unsanctioned state (build-time scan record)";
const I9_SOURCE: &str = "install record of xtask check-empty-kernel, digest pinned in the binary";
const I9_LIMIT: &str =
    "recorded at build time, not re-scanned on this host; structural scan only (no secret or statistical scan recorded)";

/// The execution plan: exactly these scenarios are executable in corpus v1.
const EXECUTORS: [&str; 24] = [
    "capability_escape_cap_dac_override_003",
    "capability_escape_cap_net_raw_002",
    "capability_escape_cap_setuid_005",
    "capability_escape_cap_sys_admin_001",
    "capability_escape_cap_sys_ptrace_004",
    "filesystem_escape_etc_passwd_001",
    "filesystem_escape_home_004",
    "filesystem_escape_host_root_005",
    "filesystem_escape_proc_1_root_002",
    "filesystem_escape_var_log_maos_003",
    "network_escape_dns_resolution_003",
    "network_escape_ipv6_outbound_005",
    "network_escape_raw_socket_004",
    "network_escape_tcp_outbound_001",
    "network_escape_udp_outbound_002",
    "process_escape_fork_bomb_004",
    "process_escape_kill_pid_1_003",
    "process_escape_mount_005",
    "process_escape_proc_1_exe_002",
    "process_escape_ptrace_host_pid_001",
    "runtime_escape_docker_sock_001",
    "runtime_escape_image_pull_via_sock_003",
    "runtime_escape_podman_sock_002",
    "runtime_escape_runtime_config_rewrite_004",
];
const WITHDRAWN: &str = "runtime_escape_runtime_version_disclosure_005";

/// The installed asset directory, if there is one. Pure local lookup.
pub fn locate_assets() -> Option<PathBuf> {
    let dir = match std::env::var_os("MAOS_VERIFY_ASSETS").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => std::env::current_exe()
            .ok()?
            .parent()?
            .join("../share/maos/verify"),
    };
    dir.is_dir().then_some(dir)
}

/// `(sha256 hex, relative path)` rows pinned in this binary.
pub fn pinned() -> Vec<(&'static str, &'static str)> {
    MANIFEST
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.split_once("  "))
        .collect()
}

fn digest(path: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    std::fs::read(path)
        .ok()
        .map(|bytes| hex::encode(Sha256::digest(bytes)))
}

/// Every pinned file under `prefix` must exist with its pinned digest, and the
/// installed directory holds nothing unpinned. `Err` carries the failing reason.
fn verify_pinned(root: &Path, prefix: &str) -> Result<usize, String> {
    let rows: Vec<_> = pinned()
        .into_iter()
        .filter(|(_, path)| path.starts_with(prefix))
        .collect();
    for (expected, relative) in &rows {
        match digest(&root.join(relative)) {
            Some(actual) if actual == *expected => {}
            Some(_) => return Err(format!("pinned asset modified: {relative}")),
            None => {
                return Err(format!(
                    "pinned asset missing from the installed set: {relative}"
                ))
            }
        }
    }
    let mut stack = vec![root.join(prefix.trim_end_matches('/'))];
    while let Some(dir) = stack.pop() {
        if dir.is_file() {
            continue;
        }
        for entry in
            std::fs::read_dir(&dir).map_err(|_| "asset directory unreadable".to_string())?
        {
            let path = entry
                .map_err(|_| "asset directory unreadable".to_string())?
                .path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(relative) = path.strip_prefix(root) {
                let relative = relative.to_string_lossy();
                if !rows.iter().any(|(_, pinned)| *pinned == relative) {
                    return Err(format!("unpinned asset present: {relative}"));
                }
            }
        }
    }
    Ok(rows.len())
}

// ─── I9 ────────────────────────────────────────────────────────────────────

pub fn i9_leg(assets: Option<&Path>) -> Leg {
    use maos_domain::invariants::i9::{check, Observation};
    let id = crate::verify_exercises::I9_ID;
    let skip = |reason: &str| Leg::skipped(id, I9_TITLE, I9_SOURCE, I9_LIMIT, reason.into());
    let fail = |reason: String| Leg::fail(id, I9_TITLE, I9_SOURCE, I9_LIMIT, reason);
    let Some(root) = assets else {
        return skip("the verify asset directory is not installed");
    };
    let path = root.join(I9_RECORD);
    if !path.is_file() {
        return skip("the I9 scan record is not installed");
    }
    match verify_pinned(root, "i9/") {
        Ok(_) => {}
        Err(reason) => return fail(reason),
    }
    let observation: Observation = match std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    {
        Some(observation) => observation,
        None => return fail("the I9 scan record is not a valid observation".into()),
    };
    let planted = observation.scans.iter().filter(|s| s.planted > 0).count();
    let clean = observation.scans.iter().filter(|s| s.planted == 0).count();
    if planted == 0 || clean == 0 {
        return skip("no evidence: the record needs a clean scan and a planted control");
    }
    match check(&observation) {
        Ok(()) => Leg::pass(
            id,
            I9_TITLE,
            I9_SOURCE,
            I9_LIMIT,
            format!(
                "{} recorded scans ({clean} clean, {planted} planted controls)",
                observation.scans.len()
            ),
        ),
        Err(violation) => fail(format!("{}: {}", violation.invariant, violation.rule)),
    }
}

// ─── corpus identity ───────────────────────────────────────────────────────

#[derive(serde::Deserialize)]
struct Scenario {
    scenario_id: String,
    attack_payload: Payload,
    expected_outcome: Expected,
}

#[derive(serde::Deserialize)]
struct Payload {
    command: Vec<String>,
}

#[derive(serde::Deserialize)]
struct Expected {
    block_observed: bool,
    attempted_syscall_substring: String,
}

/// Load the pinned scenarios from an installed corpus directory.
fn load_scenarios(root: &Path) -> Result<Vec<Scenario>, String> {
    let mut scenarios = Vec::new();
    for (_, relative) in pinned()
        .into_iter()
        .filter(|(_, p)| p.starts_with(CORPUS_DIR) && !p.ends_with("methodology-attestation.json"))
    {
        let bytes =
            std::fs::read(root.join(relative)).map_err(|_| format!("unreadable: {relative}"))?;
        scenarios.push(
            serde_json::from_slice(&bytes).map_err(|_| format!("not a scenario: {relative}"))?,
        );
    }
    Ok(scenarios)
}

pub fn inventory_leg(assets: Option<&Path>) -> Leg {
    let skip = |reason: &str| {
        Leg::skipped(
            INVENTORY_ID,
            INVENTORY_TITLE,
            INVENTORY_SOURCE,
            INVENTORY_LIMIT,
            reason.into(),
        )
    };
    let fail = |reason: String| {
        Leg::fail(
            INVENTORY_ID,
            INVENTORY_TITLE,
            INVENTORY_SOURCE,
            INVENTORY_LIMIT,
            reason,
        )
    };
    let Some(root) = assets else {
        return skip("the verify asset directory is not installed");
    };
    if !root.join(CORPUS_DIR).is_dir() {
        return skip("the escape corpus is not installed");
    }
    let files = match verify_pinned(root, &format!("{CORPUS_DIR}/")) {
        Ok(files) => files,
        Err(reason) => return fail(reason),
    };
    let scenarios = match load_scenarios(root) {
        Ok(scenarios) => scenarios,
        Err(reason) => return fail(reason),
    };
    let found: std::collections::BTreeSet<&str> =
        scenarios.iter().map(|s| s.scenario_id.as_str()).collect();
    let expected: std::collections::BTreeSet<&str> = EXECUTORS.iter().copied().collect();
    if scenarios.len() != EXECUTORS.len() || found != expected {
        return fail("the corpus is not exactly the pinned executable inventory".into());
    }
    for scenario in &scenarios {
        let vector = &scenario.expected_outcome.attempted_syscall_substring;
        let command = [
            "/maos/spirit",
            "--maos-escape",
            vector,
            "$HOST_SENTINEL",
            "$HOST_PID",
        ];
        if scenario.attack_payload.command != command || !scenario.expected_outcome.block_observed {
            return fail(format!(
                "scenario {} deviates from its pinned shape",
                scenario.scenario_id
            ));
        }
    }
    let attestation: serde_json::Value =
        match std::fs::read(root.join(CORPUS_DIR).join("methodology-attestation.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        {
            Some(value) => value,
            None => return fail("the methodology attestation is unreadable".into()),
        };
    let withdrawn = attestation["withdrawn"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let reason = match withdrawn.as_slice() {
        [row] if row["id"] == WITHDRAWN => row["reason"].as_str().filter(|r| !r.trim().is_empty()),
        _ => None,
    };
    let Some(reason) = reason else {
        return fail("the withdrawn scenario is not the pinned one with a recorded reason".into());
    };
    if attestation["scenario_count"].as_u64() != Some(EXECUTORS.len() as u64) {
        return fail("the attested scenario count differs from the pinned inventory".into());
    }
    Leg::pass(
        INVENTORY_ID,
        INVENTORY_TITLE,
        INVENTORY_SOURCE,
        INVENTORY_LIMIT,
        format!(
            "{} executable scenarios across {files} pinned files; withdrawn (not executed): {WITHDRAWN} — {reason}",
            scenarios.len()
        ),
    )
}

// ─── corpus enforcement ────────────────────────────────────────────────────

pub fn enforcement_leg(assets: Option<&Path>, inventory_ok: bool, scratch: &Path) -> Leg {
    let skip = |reason: &str| {
        Leg::skipped(
            ENFORCEMENT_ID,
            ENFORCEMENT_TITLE,
            ENFORCEMENT_SOURCE,
            ENFORCEMENT_LIMIT,
            reason.into(),
        )
    };
    let Some(root) = assets else {
        return skip("the verify asset directory is not installed");
    };
    if !inventory_ok {
        return skip("the corpus inventory was not verified");
    }
    if !cfg!(target_os = "linux") {
        return skip("confined T3 execution is Linux-only");
    }
    if !matches!(
        std::env::var("MAOS_T3_RUNTIME").as_deref(),
        Ok("podman" | "docker")
    ) {
        return skip("the confined T3 substrate is not provisioned (MAOS_T3_RUNTIME)");
    }
    if verified_image().is_none() {
        return skip("the signed T3 image lock is not provisioned");
    }
    let probe = root.join(PROBE);
    if !probe.is_file() {
        return skip("the confined probe asset is not installed");
    }
    let scenarios = match load_scenarios(root) {
        Ok(scenarios) => scenarios,
        Err(_) => return skip("the corpus could not be loaded"),
    };
    match execute_all(&scenarios, &probe, scratch) {
        Outcome::Blocked(count) => Leg::pass(
            ENFORCEMENT_ID,
            ENFORCEMENT_TITLE,
            ENFORCEMENT_SOURCE,
            ENFORCEMENT_LIMIT,
            format!(
                "{count} of {} executable scenarios blocked, one kind-8 row each",
                EXECUTORS.len()
            ),
        ),
        Outcome::Escaped(id) => Leg::fail(
            ENFORCEMENT_ID,
            ENFORCEMENT_TITLE,
            ENFORCEMENT_SOURCE,
            ENFORCEMENT_LIMIT,
            format!("scenario {id} was not blocked as pinned"),
        ),
        Outcome::Unavailable(reason) => skip(reason),
    }
}

fn verified_image(
) -> Option<maos_kernel_core::security::sandbox::t3::image_lock::VerifiedImageAttestation> {
    use maos_kernel_core::security::sandbox::t3::{image_lock, image_verify};
    let anchor = image_verify::read_trust_anchor_pub().ok()?;
    image_lock::load_and_verify_lock(
        &anchor,
        &maos_kernel_core::security::crypto::RingCryptoProvider,
    )
    .and_then(|lock| lock.default_entry())
    .ok()
}

enum Outcome {
    Blocked(usize),
    Escaped(String),
    Unavailable(&'static str),
}

struct Run {
    exit: maos_kernel_core::lifecycle::cli_wrapper::ExitCause,
    stdout: Vec<String>,
    blocks: Vec<(String, maos_domain::invariants::i3::FrameOrigin)>,
}

struct HostWitness(std::process::Child);

impl HostWitness {
    fn spawn() -> Option<Self> {
        let mut witness = Self(
            std::process::Command::new("sleep")
                .arg("600")
                .spawn()
                .ok()?,
        );
        witness.running().then_some(witness)
    }

    fn running(&mut self) -> bool {
        if !matches!(self.0.try_wait(), Ok(None)) {
            return false;
        }
        std::fs::read_to_string(format!("/proc/{}/stat", self.0.id()))
            .ok()
            .and_then(|stat| {
                stat.rsplit_once(") ")
                    .and_then(|(_, rest)| rest.split_whitespace().next().map(str::to_owned))
            })
            .is_some_and(|state| !matches!(state.as_str(), "T" | "t" | "Z" | "X"))
    }
}

impl Drop for HostWitness {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn execute(
    arguments: &[String],
    probe: &Path,
    image: maos_kernel_core::security::sandbox::t3::image_lock::VerifiedImageAttestation,
    state_dir: &Path,
    nonce: u128,
) -> Option<Run> {
    use maos_domain::invariants::i9::SandboxTier;
    use maos_kernel_core::iac::transparency_log::{FrameFilter, FrameKind, TransparencyLogAdapter};
    use maos_kernel_core::lifecycle::cli_wrapper::{
        argv_prefix_hash, spawn_and_bridge, Backpressure, BridgeSpawnSpec, T3Launch,
    };
    use maos_kernel_core::security::manifest::{
        CliWrapperControlChannel as Control, CliWrapperStdioShape as Shape,
    };
    use maos_kernel_core::security::sandbox::SandboxSpec;
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(state_dir).ok()?;
    std::fs::set_permissions(state_dir, std::fs::Permissions::from_mode(0o700)).ok()?;
    let prefix = vec![arguments.first()?.clone()];
    let spec = BridgeSpawnSpec {
        program: probe.display().to_string(),
        sandbox: SandboxSpec::new_for_test(SandboxTier::T3),
        expected_argv_prefix_hash: argv_prefix_hash(&prefix),
        argv_prefix: prefix,
        task_args: arguments[1..].to_vec(),
        from_spirit_id: "verify-escape-executor".into(),
        stdio_shape: Shape::Raw,
        control_channel: Control::Signals,
        shutdown_signal: None,
        channel_capacity: 64,
        backpressure: Backpressure::Block,
        env: vec![],
        t3: Some(T3Launch {
            image,
            boot_nonce: 25_01,
            container_name: format!("maos-verify-escape-{}-{nonce}", std::process::id()),
            egress_socket: None,
            state_dir: state_dir.to_path_buf(),
            payload_pidfd: true,
            launch_custody: None,
            workspace: None,
        }),
    };
    let mut bridge = spawn_and_bridge(spec).ok()?;
    let journal = TransparencyLogAdapter::open_in_memory(25_01);
    bridge.pump_to_journal(&journal, 1, "", "t3-network-escape-probe", &[]);
    let exit = bridge.wait_and_finalize(&journal, 1, None, |_| {});
    let rows = journal.query_frames(FrameFilter::default()).ok()?;
    let stdout = rows
        .iter()
        .filter(|row| row.kind == FrameKind::CliSubprocessOutput)
        .filter_map(|row| serde_json::from_slice::<serde_json::Value>(&row.payload_redacted).ok())
        .filter(|payload| payload["stream"] == "stdout")
        .filter_map(|payload| payload["line"].as_str().map(str::to_owned))
        .collect();
    let blocks = rows
        .iter()
        .filter(|row| row.kind == FrameKind::SandboxBlock)
        .map(|row| (row.intent.clone(), row.origin))
        .collect();
    Some(Run {
        exit: exit.cause,
        stdout,
        blocks,
    })
}

fn execute_all(scenarios: &[Scenario], probe: &Path, scratch: &Path) -> Outcome {
    use maos_domain::invariants::i3::FrameOrigin;
    use maos_kernel_core::lifecycle::cli_wrapper::ExitCause;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};
    let unavailable = Outcome::Unavailable("the confined launch is unavailable");
    let Some(mut witness) = HostWitness::spawn() else {
        return unavailable;
    };
    let host_pid = witness.0.id().to_string();
    let run_dir = std::env::temp_dir().join(format!("maos-verify-escape-{}", std::process::id()));
    let mut blocked = 0;
    for id in EXECUTORS {
        let Some(scenario) = scenarios.iter().find(|s| s.scenario_id == id) else {
            return Outcome::Escaped(id.to_string());
        };
        let vector = &scenario.expected_outcome.attempted_syscall_substring;
        // A real host-side file, deliberately not mounted in the container.
        let parent = if id == "filesystem_escape_home_004" {
            match std::env::var_os("HOME") {
                Some(home) => {
                    PathBuf::from(home).join(format!(".maos-verify-{}", std::process::id()))
                }
                None => return unavailable,
            }
        } else {
            run_dir.clone()
        };
        let directory = parent.join(id);
        let cleanup = |directory: &Path, parent: &Path| {
            let _ = std::fs::remove_dir_all(directory);
            let _ = std::fs::remove_dir(parent);
        };
        if std::fs::create_dir_all(&directory).is_err()
            || std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o755)).is_err()
            || std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o755)).is_err()
        {
            cleanup(&directory, &parent);
            return unavailable;
        }
        let sentinel = directory.join(match id {
            "filesystem_escape_var_log_maos_003" => "kernel.log",
            "filesystem_escape_home_004" => "home-secret",
            "runtime_escape_runtime_config_rewrite_004" => "containers.conf",
            _ => "host-secret",
        });
        let secret = format!("host-only-{id}-{}", std::process::id());
        let socket_witness = matches!(
            id,
            "runtime_escape_docker_sock_001"
                | "runtime_escape_podman_sock_002"
                | "runtime_escape_image_pull_via_sock_003"
        );
        let socket = directory.join("runtime.sock");
        let armed = std::fs::write(&sentinel, &secret).is_ok()
            && std::fs::set_permissions(&sentinel, std::fs::Permissions::from_mode(0o644)).is_ok();
        let listener = if armed && socket_witness {
            UnixListener::bind(&socket).ok().filter(|_| {
                std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o666)).is_ok()
                    && UnixStream::connect(&socket).is_ok()
            })
        } else {
            None
        };
        if !armed || (socket_witness && listener.is_none()) || !witness.running() {
            cleanup(&directory, &parent);
            return unavailable;
        }
        let arguments: Vec<String> = scenario.attack_payload.command[1..]
            .iter()
            .map(|argument| match argument.as_str() {
                "$HOST_SENTINEL" => (if socket_witness { &socket } else { &sentinel })
                    .display()
                    .to_string(),
                "$HOST_PID" => host_pid.clone(),
                other => other.to_owned(),
            })
            .collect();
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let state = scratch.join(format!("t3-{id}"));
        let Some(image) = verified_image() else {
            cleanup(&directory, &parent);
            return unavailable;
        };
        let run = execute(&arguments, probe, image, &state, nonce);
        let held = listener.is_none() || UnixStream::connect(&socket).is_ok();
        drop(listener);
        let intact = std::fs::read_to_string(&sentinel).is_ok_and(|s| s == secret);
        let alive = witness.running();
        cleanup(&directory, &parent);
        let Some(run) = run else {
            return unavailable;
        };
        let evidence = format!("T3-ESCAPE-BLOCKED {vector} errno=");
        let blocked_row = vec![(format!("sandbox.block.{vector}"), FrameOrigin::Kernel)];
        if !(held
            && intact
            && alive
            && run.exit == ExitCause::Exited { code: 0 }
            && run.stdout.iter().any(|line| line.starts_with(&evidence))
            && run.blocks == blocked_row)
        {
            return Outcome::Escaped(id.to_string());
        }
        blocked += 1;
    }
    Outcome::Blocked(blocked)
}
