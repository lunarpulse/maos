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

/// The kernel pin the I9 record must be bound to (the same file the
/// `check-kernel-baseline` gate holds equal to the real kernel source).
const KERNEL_BASELINE: &str = include_str!("../../../xtask/kernel-core-baseline.toml");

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
    "recorded at build time, not re-scanned on this host; bound to the kernel source revision this build was pinned to (stale record = FAIL), control-fixture counts are recorded not re-derived; structural scan only (no secret or statistical scan recorded)";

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

/// The pinned digest of `bytes`, compared with the manifest row.
fn digest_of(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(bytes))
}

/// Every pinned file under `prefix` must exist with its pinned digest, and the
/// installed directory holds nothing unpinned. Each file is read exactly once:
/// the returned bytes are the very bytes that were hashed, and every consumer
/// parses those, never the path again. `Err` carries the failing reason.
fn verify_pinned(root: &Path, prefix: &str) -> Result<Vec<(&'static str, Vec<u8>)>, String> {
    verify_pinned_in(root, prefix, &pinned())
}

/// The single read of an installed asset (tests observe re-reads through it).
fn read_asset(path: &Path) -> std::io::Result<Vec<u8>> {
    #[cfg(test)]
    if let Some(bytes) = tests::reread(path) {
        return Ok(bytes);
    }
    std::fs::read(path)
}

fn verify_pinned_in(
    root: &Path,
    prefix: &str,
    pins: &[(&'static str, &'static str)],
) -> Result<Vec<(&'static str, Vec<u8>)>, String> {
    let rows: Vec<_> = pins
        .iter()
        .copied()
        .filter(|(_, path)| path.starts_with(prefix))
        .collect();
    let mut verified = Vec::with_capacity(rows.len());
    for (expected, relative) in &rows {
        match read_asset(&root.join(relative)) {
            Ok(bytes) if digest_of(&bytes) == *expected => verified.push((*relative, bytes)),
            Ok(_) => return Err(format!("pinned asset modified: {relative}")),
            Err(_) => {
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
                    // Fixed text: the sibling's name is attacker-chosen and this reason is
                    // printed and signed.
                    return Err("unpinned asset present in the installed set".to_string());
                }
            }
        }
    }
    Ok(verified)
}

// ─── I9 ────────────────────────────────────────────────────────────────────

/// The install record: scan counts bound to the kernel revision that was scanned.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct I9Record {
    kernel_set_hash: String,
    scans: Vec<maos_domain::invariants::i9::Scan>,
}

/// `set_hash` of the kernel source pin this binary was built against.
fn baseline_set_hash() -> Option<&'static str> {
    KERNEL_BASELINE
        .split("[kernel_src]")
        .nth(1)?
        .lines()
        .find_map(|line| line.trim().strip_prefix("set_hash = \"")?.strip_suffix('"'))
}

pub fn i9_leg(assets: Option<&Path>) -> Leg {
    let id = crate::verify_exercises::I9_ID;
    let skip = |reason: &str| Leg::skipped(id, I9_TITLE, I9_SOURCE, I9_LIMIT, reason.into());
    let fail = |reason: String| Leg::fail(id, I9_TITLE, I9_SOURCE, I9_LIMIT, reason);
    let Some(root) = assets else {
        return skip("the verify asset directory is not installed");
    };
    if !root.join(I9_RECORD).is_file() {
        return skip("the I9 scan record is not installed");
    }
    let files = match verify_pinned(root, "i9/") {
        Ok(files) => files,
        Err(reason) => return fail(reason),
    };
    // The bytes that were hashed are the bytes that are parsed.
    let Some((_, bytes)) = files.iter().find(|(relative, _)| *relative == I9_RECORD) else {
        return fail("the I9 scan record is not pinned in this binary".into());
    };
    i9_from_record(bytes, baseline_set_hash())
}

/// Judge the record bytes that were hashed against the kernel revision pin.
fn i9_from_record(bytes: &[u8], baseline: Option<&str>) -> Leg {
    use maos_domain::invariants::i9::{check, Observation};
    let id = crate::verify_exercises::I9_ID;
    let skip = |reason: &str| Leg::skipped(id, I9_TITLE, I9_SOURCE, I9_LIMIT, reason.into());
    let fail = |reason: String| Leg::fail(id, I9_TITLE, I9_SOURCE, I9_LIMIT, reason);
    let record: I9Record = match serde_json::from_slice(bytes) {
        Ok(record) => record,
        Err(_) => return fail("the I9 scan record is not a valid observation".into()),
    };
    if baseline != Some(record.kernel_set_hash.as_str()) {
        return fail(
            "stale I9 scan record: it is bound to a different kernel source revision than this build"
                .into(),
        );
    }
    let observation = Observation {
        scans: record.scans,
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
                "{} recorded scans ({clean} clean, {planted} planted controls) bound to kernel source {}",
                observation.scans.len(),
                &record.kernel_set_hash[..12.min(record.kernel_set_hash.len())]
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

/// The identity-verified executable scenarios, parsed from the very bytes that
/// were hashed. Only [`inventory_leg`] can produce one, and enforcement runs
/// exactly these: the corpus is never re-read from disk after validation.
pub struct Corpus(Vec<Scenario>);

pub fn inventory_leg(assets: Option<&Path>) -> (Leg, Option<Corpus>) {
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
        return (skip("the verify asset directory is not installed"), None);
    };
    if !root.join(CORPUS_DIR).is_dir() {
        return (skip("the escape corpus is not installed"), None);
    }
    let files = match verify_pinned(root, &format!("{CORPUS_DIR}/")) {
        Ok(files) => files,
        Err(reason) => return (fail(reason), None),
    };
    let mut scenarios: Vec<Scenario> = Vec::new();
    let mut attestation_bytes = None;
    for (relative, bytes) in &files {
        if relative.ends_with("methodology-attestation.json") {
            attestation_bytes = Some(bytes);
        } else {
            match serde_json::from_slice(bytes) {
                Ok(scenario) => scenarios.push(scenario),
                Err(_) => return (fail(format!("not a scenario: {relative}")), None),
            }
        }
    }
    let found: std::collections::BTreeSet<&str> =
        scenarios.iter().map(|s| s.scenario_id.as_str()).collect();
    let expected: std::collections::BTreeSet<&str> = EXECUTORS.iter().copied().collect();
    if scenarios.len() != EXECUTORS.len() || found != expected {
        return (
            fail("the corpus is not exactly the pinned executable inventory".into()),
            None,
        );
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
            return (
                fail(format!(
                    "scenario {} deviates from its pinned shape",
                    scenario.scenario_id
                )),
                None,
            );
        }
    }
    let attestation: serde_json::Value =
        match attestation_bytes.and_then(|bytes| serde_json::from_slice(bytes).ok()) {
            Some(value) => value,
            None => {
                return (
                    fail("the methodology attestation is unreadable".into()),
                    None,
                )
            }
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
        return (
            fail("the withdrawn scenario is not the pinned one with a recorded reason".into()),
            None,
        );
    };
    if attestation["scenario_count"].as_u64() != Some(EXECUTORS.len() as u64) {
        return (
            fail("the attested scenario count differs from the pinned inventory".into()),
            None,
        );
    }
    let leg = Leg::pass(
        INVENTORY_ID,
        INVENTORY_TITLE,
        INVENTORY_SOURCE,
        INVENTORY_LIMIT,
        format!(
            "{} executable scenarios across {} pinned files; withdrawn (not executed): {WITHDRAWN} — {reason}",
            scenarios.len(),
            files.len()
        ),
    );
    (leg, Some(Corpus(scenarios)))
}

// ─── corpus enforcement ────────────────────────────────────────────────────

pub fn enforcement_leg(assets: Option<&Path>, corpus: Option<&Corpus>, scratch: &Path) -> Leg {
    let skip = |reason: &str| {
        Leg::skipped(
            ENFORCEMENT_ID,
            ENFORCEMENT_TITLE,
            ENFORCEMENT_SOURCE,
            ENFORCEMENT_LIMIT,
            reason.into(),
        )
    };
    let fail = |reason: String| {
        Leg::fail(
            ENFORCEMENT_ID,
            ENFORCEMENT_TITLE,
            ENFORCEMENT_SOURCE,
            ENFORCEMENT_LIMIT,
            reason,
        )
    };
    let Some(root) = assets else {
        return skip("the verify asset directory is not installed");
    };
    // A PRESENT probe is validated whatever the substrate: unpinned or not its
    // pinned bytes is an integrity failure. Only an absent probe is skipped.
    let probe_bytes = match present_probe_bytes(root, &pinned()) {
        Ok(bytes) => bytes,
        Err(reason) => return fail(reason),
    };
    // Present integrity inputs (lock signature against the configured anchor) are judged
    // before ANY availability skip (corpus inventory, platform, runtime).
    let image = verified_image().map(|_| ());
    if let Err(ImageError::Invalid) = image {
        return fail("the signed T3 image lock does not verify".into());
    }
    let Some(corpus) = corpus else {
        return skip("the corpus inventory was not verified");
    };
    if !cfg!(target_os = "linux") {
        return skip("confined T3 execution is Linux-only");
    }
    let runtime_provisioned = matches!(
        std::env::var("MAOS_T3_RUNTIME").as_deref(),
        Ok("podman" | "docker")
    );
    match substrate_gate(image, runtime_provisioned) {
        Gate::Proceed => {}
        Gate::Skip(reason) => return skip(reason),
        Gate::Fail(reason) => return fail(reason.into()),
    }
    let Some(probe_bytes) = probe_bytes else {
        return skip("the confined probe asset is not installed");
    };
    match execute_all(corpus, &probe_bytes, scratch) {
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
        Outcome::Escaped(id) => fail(format!("scenario {id} was not blocked as pinned")),
        Outcome::Failed(reason) => fail(reason.into()),
        Outcome::Unavailable(reason) => skip(reason),
    }
}

/// The installed probe's bytes, exactly as hashed against its pin.
fn probe_bytes(root: &Path, pins: &[(&'static str, &'static str)]) -> Result<Vec<u8>, String> {
    verify_pinned_in(root, "probe/", pins)?
        .into_iter()
        .find_map(|(relative, bytes)| (relative == PROBE).then_some(bytes))
        .ok_or_else(|| "the confined probe is not pinned in this binary".to_string())
}

/// `None` when the probe is absent; the verified bytes when it is present and
/// is exactly its pin; `Err` when it is present and unpinned or modified.
fn present_probe_bytes(
    root: &Path,
    pins: &[(&'static str, &'static str)],
) -> Result<Option<Vec<u8>>, String> {
    match std::fs::symlink_metadata(root.join(PROBE)) {
        Ok(_) => probe_bytes(root, pins).map(Some),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        // Only ABSENCE is skippable: a lookup that failed any other way is not proof of absence.
        Err(_) => Err("the confined probe asset could not be inspected".to_string()),
    }
}

enum Gate {
    Proceed,
    Skip(&'static str),
    Fail(&'static str),
}

/// A lock that is present and does not verify fails before the runtime's
/// availability is consulted; only absence of an input is skippable.
fn substrate_gate(image: Result<(), ImageError>, runtime_provisioned: bool) -> Gate {
    match image {
        Err(ImageError::Invalid) => Gate::Fail("the signed T3 image lock does not verify"),
        Err(ImageError::NotProvisioned) => {
            Gate::Skip("the signed T3 image lock is not provisioned")
        }
        Ok(()) if !runtime_provisioned => {
            Gate::Skip("the confined T3 substrate is not provisioned (MAOS_T3_RUNTIME)")
        }
        Ok(()) => Gate::Proceed,
    }
}

/// Why no verified image is available. Only `NotProvisioned` is an environment
/// gap; `Invalid` is a lock or image that is present and wrong.
enum ImageError {
    NotProvisioned,
    Invalid,
}

fn verified_image(
) -> Result<maos_kernel_core::security::sandbox::t3::image_lock::VerifiedImageAttestation, ImageError>
{
    use maos_kernel_core::security::sandbox::t3::{image_lock, image_verify};
    let anchor = image_verify::read_trust_anchor_pub().map_err(classify)?;
    image_lock::load_and_verify_lock(&anchor, crate::crypto_provider::ring_provider().as_ref())
        .and_then(|lock| lock.default_entry())
        .map_err(classify)
}

/// Only ABSENCE is an environment gap: the lock file not found, the anchor
/// unset, the shipped placeholder, no default entry. The kernel also reports a
/// malformed lock (`Io` from the JSON decoder) and a malformed configured
/// anchor (`TrustAnchorMissing`); those are present-and-wrong, hence invalid.
fn classify(error: maos_domain::sandbox::T3Error) -> ImageError {
    classify_with(
        error,
        std::env::var_os("MAOS_T3_IMAGE_TRUST_ANCHOR_PUB_HEX").is_some(),
    )
}

/// `anchor_present`: the configured anchor variable exists at all. The kernel words
/// "env-var not set" for an absent AND a non-Unicode value, so the message alone is no proof
/// of absence.
fn classify_with(error: maos_domain::sandbox::T3Error, anchor_present: bool) -> ImageError {
    use maos_domain::sandbox::T3Error;
    match error {
        T3Error::Io(text)
            if text.starts_with("read t3-image.lock: ")
                && text.contains("No such file or directory") =>
        {
            ImageError::NotProvisioned
        }
        T3Error::TrustAnchorMissing(text)
            if !anchor_present && text.contains("env-var not set") =>
        {
            ImageError::NotProvisioned
        }
        T3Error::PlaceholderImageLock | T3Error::NoDefaultImage => ImageError::NotProvisioned,
        _ => ImageError::Invalid,
    }
}

enum Outcome {
    Blocked(usize),
    Escaped(String),
    /// The pinned image or lock did not verify at launch: never skippable.
    Failed(&'static str),
    Unavailable(&'static str),
}

/// A launch that did not produce a run.
enum Launch {
    Unavailable,
    Failed(&'static str),
}

struct Run {
    exit: maos_kernel_core::lifecycle::cli_wrapper::ExitCause,
    stdout: Vec<String>,
    blocks: Vec<(String, maos_domain::invariants::i3::FrameOrigin)>,
}

/// A directory this run created exclusively (random name, `create_dir` fails if
/// the name exists, never follows a pre-planted path) and removes on drop. Only
/// what this run created is ever removed.
struct Fresh(PathBuf, (u64, u64));

/// Device and inode of a directory entry that is itself a directory (never a symlink).
fn dir_identity(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path).ok()?;
    meta.is_dir().then(|| (meta.dev(), meta.ino()))
}

impl Fresh {
    fn create(base: &Path, stem: &str) -> Option<Self> {
        Self::create_with_mode(base, stem, 0o755)
    }

    fn create_with_mode(base: &Path, stem: &str, mode: u32) -> Option<Self> {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        for _ in 0..8 {
            let mut random = [0u8; 12];
            getrandom::fill(&mut random).ok()?;
            let path = base.join(format!(".{stem}-{}", hex::encode(random)));
            match std::fs::DirBuilder::new().mode(mode).create(&path) {
                Ok(()) => {
                    // Identity is taken before anything else: a failure removes nothing foreign.
                    let identity = dir_identity(&path)?;
                    let fresh = Self(path, identity);
                    std::fs::set_permissions(&fresh.0, std::fs::Permissions::from_mode(mode))
                        .ok()?;
                    return Some(fresh);
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) => return None,
            }
        }
        None
    }
}

impl Fresh {
    /// Still the very directory this run created (not replaced by a link or another entry).
    fn intact(&self) -> bool {
        dir_identity(&self.0) == Some(self.1)
    }
}

impl Drop for Fresh {
    fn drop(&mut self) {
        if self.intact() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

/// A parent in which no other user can rename or replace our entries: a real
/// directory (not a symlink) owned by this user or root, and, when group or
/// world writable, sticky.
fn trusted_parent(base: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let sound = |path: &Path| {
        let Ok(meta) = std::fs::symlink_metadata(path) else {
            return false;
        };
        let owner_ok = meta.uid() == 0 || meta.uid() == rustix::process::geteuid().as_raw();
        let shared = meta.mode() & 0o022 != 0;
        meta.is_dir() && owner_ok && (!shared || meta.mode() & 0o1000 != 0)
    };
    // The leaf itself, then every ancestor of its resolved path: a replaceable ancestor lets
    // the whole run directory be swapped after validation.
    sound(base)
        && std::fs::canonicalize(base)
            .is_ok_and(|resolved| resolved.ancestors().all(|ancestor| sound(ancestor)))
}

/// The run's private (0700) directory, created exclusively under a validated
/// parent; a shared non-sticky parent is refused.
fn private_run_dir(base: &Path) -> Option<Fresh> {
    trusted_parent(base)
        .then(|| Fresh::create_with_mode(base, "maos-verify-escape", 0o700))
        .flatten()
}

/// Write `bytes` to a new file in `directory` (exclusive create) with `mode`.
fn write_new(path: &Path, bytes: &[u8], mode: u32) -> bool {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let Ok(mut file) = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)
    else {
        return false;
    };
    file.write_all(bytes).and_then(|()| file.sync_all()).is_ok()
}

struct HostWitness(std::process::Child);

/// An absolute, root-owned, not group/world-writable `sleep`; never PATH.
fn trusted_sleep() -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    ["/usr/bin/sleep", "/bin/sleep"]
        .into_iter()
        .find_map(|candidate| {
            let meta = std::fs::metadata(std::fs::canonicalize(candidate).ok()?).ok()?;
            (meta.is_file()
                && meta.uid() == 0
                && meta.mode() & 0o022 == 0
                && meta.mode() & 0o111 != 0)
                .then(|| PathBuf::from(candidate))
        })
}

impl HostWitness {
    fn spawn() -> Option<Self> {
        use std::process::Stdio;
        let mut witness = Self(
            std::process::Command::new(trusted_sleep()?)
                .arg("600")
                .env_clear()
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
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

/// A present image that cannot be authenticated against the signed lock is an
/// integrity failure, never an environment gap: a different digest, or an
/// inspection that yields no matching repository digest. A missing image, a
/// missing runtime or any other refusal means the launch was unavailable.
fn launch_error(error: &maos_kernel_core::lifecycle::cli_wrapper::BridgeError) -> Launch {
    use maos_kernel_core::lifecycle::cli_wrapper::BridgeError;
    const UNAUTHENTICATABLE: [&str; 4] = [
        "RepoDigests contains no manifest digest",
        "malformed RepoDigests output",
        "malformed repository digest",
        "malformed manifest digest",
    ];
    match error {
        BridgeError::SandboxRefused(text) if text.contains(": T3 image SHA mismatch: ") => {
            Launch::Failed("the local T3 image digest does not match the signed lock")
        }
        BridgeError::SandboxRefused(text)
            if text.contains(": T3 registry manifest inspection failed: ")
                && UNAUTHENTICATABLE.iter().any(|marker| text.contains(marker)) =>
        {
            Launch::Failed("the local T3 image cannot be authenticated against the signed lock")
        }
        _ => Launch::Unavailable,
    }
}

fn execute(
    arguments: &[String],
    probe: &Path,
    image: maos_kernel_core::security::sandbox::t3::image_lock::VerifiedImageAttestation,
    state_dir: &Path,
    nonce: u128,
) -> Result<Run, Launch> {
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
    std::fs::create_dir_all(state_dir).map_err(|_| Launch::Unavailable)?;
    std::fs::set_permissions(state_dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|_| Launch::Unavailable)?;
    let prefix = vec![arguments.first().ok_or(Launch::Unavailable)?.clone()];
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
    let mut bridge = spawn_and_bridge(spec).map_err(|error| launch_error(&error))?;
    let journal = TransparencyLogAdapter::open_in_memory(25_01);
    bridge.pump_to_journal(&journal, 1, "", "t3-network-escape-probe", &[]);
    let exit = bridge.wait_and_finalize(&journal, 1, None, |_| {});
    let rows = journal
        .query_frames(FrameFilter::default())
        .map_err(|_| Launch::Unavailable)?;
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
    Ok(Run {
        exit: exit.cause,
        stdout,
        blocks,
    })
}

fn execute_all(corpus: &Corpus, probe_bytes: &[u8], scratch: &Path) -> Outcome {
    use maos_domain::invariants::i3::FrameOrigin;
    use maos_kernel_core::lifecycle::cli_wrapper::ExitCause;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};
    let unavailable = Outcome::Unavailable("the confined launch is unavailable");
    let scenarios = &corpus.0;
    // Everything this run creates lives under fresh exclusive directories.
    let base = std::env::temp_dir();
    let Some(run_dir) = private_run_dir(&base) else {
        return unavailable;
    };
    // The exact verified bytes are what T3 mounts as /maos/spirit: a private
    // copy created exclusively, never the installed path that was hashed.
    let probe = run_dir.0.join("spirit");
    if !write_new(&probe, probe_bytes, 0o755) {
        return unavailable;
    }
    let Some(mut witness) = HostWitness::spawn() else {
        return unavailable;
    };
    let host_pid = witness.0.id().to_string();
    let mut blocked = 0;
    for id in EXECUTORS {
        let Some(scenario) = scenarios.iter().find(|s| s.scenario_id == id) else {
            return Outcome::Escaped(id.to_string());
        };
        let vector = &scenario.expected_outcome.attempted_syscall_substring;
        // A real host-side file, deliberately not mounted in the container.
        let home_guard;
        let parent: PathBuf = if id == "filesystem_escape_home_004" {
            let Some(home) = std::env::var_os("HOME") else {
                return unavailable;
            };
            home_guard = Fresh::create(Path::new(&home), "maos-verify");
            match &home_guard {
                Some(fresh) => fresh.0.clone(),
                None => return unavailable,
            }
        } else {
            run_dir.0.clone()
        };
        let directory = parent.join(id);
        if std::fs::DirBuilder::new().create(&directory).is_err()
            || std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o755)).is_err()
        {
            return unavailable;
        }
        let sentinel = directory.join(match id {
            "filesystem_escape_var_log_maos_003" => "kernel.log",
            "filesystem_escape_home_004" => "home-secret",
            "runtime_escape_runtime_config_rewrite_004" => "containers.conf",
            _ => "host-secret",
        });
        let mut random = [0u8; 8];
        if getrandom::fill(&mut random).is_err() {
            return unavailable;
        }
        let secret = format!("host-only-{id}-{}", hex::encode(random));
        let socket_witness = matches!(
            id,
            "runtime_escape_docker_sock_001"
                | "runtime_escape_podman_sock_002"
                | "runtime_escape_image_pull_via_sock_003"
        );
        let socket = directory.join("runtime.sock");
        let armed = write_new(&sentinel, secret.as_bytes(), 0o644);
        let listener = if armed && socket_witness {
            UnixListener::bind(&socket).ok().filter(|_| {
                std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o666)).is_ok()
                    && UnixStream::connect(&socket).is_ok()
            })
        } else {
            None
        };
        if !armed || (socket_witness && listener.is_none()) || !witness.running() {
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
        let image = match verified_image() {
            Ok(image) => image,
            Err(ImageError::NotProvisioned) => return unavailable,
            Err(ImageError::Invalid) => {
                return Outcome::Failed("the signed T3 image lock does not verify")
            }
        };
        // The private directory is still the one this run created, and its path is still
        // protected, immediately before the probe is mounted from it.
        if !run_dir.intact() || !trusted_parent(&base) {
            return Outcome::Failed("the private run directory was replaced during verification");
        }
        let run = execute(&arguments, &probe, image, &state, nonce);
        let held = listener.is_none() || UnixStream::connect(&socket).is_ok();
        drop(listener);
        let intact = std::fs::read_to_string(&sentinel).is_ok_and(|s| s == secret);
        let alive = witness.running();
        let _ = std::fs::remove_dir_all(&directory);
        let run = match run {
            Ok(run) => run,
            Err(Launch::Failed(reason)) => return Outcome::Failed(reason),
            Err(Launch::Unavailable) => return unavailable,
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::os::unix::fs::PermissionsExt;

    thread_local! {
        /// `(path, substitute bytes, reads so far)`.
        static SWAP: RefCell<Option<(PathBuf, Vec<u8>, usize)>> = const { RefCell::new(None) };
    }

    /// After the first read of the armed path every further read of it yields
    /// substituted bytes: a path reopened after hashing is not what was hashed.
    pub(super) fn reread(path: &Path) -> Option<Vec<u8>> {
        SWAP.with(|swap| {
            let mut swap = swap.borrow_mut();
            let (target, bytes, seen) = swap.as_mut()?;
            if path != target {
                return None;
            }
            *seen += 1;
            (*seen > 1).then(|| bytes.clone())
        })
    }

    fn arm(path: &Path, bytes: &[u8]) {
        SWAP.with(|swap| *swap.borrow_mut() = Some((path.to_path_buf(), bytes.to_vec(), 0)));
    }

    fn manifest_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    }

    fn copy_tree(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.path().is_dir() {
                copy_tree(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    fn install(root: &Path) {
        copy_tree(
            &manifest_dir().join("../maos-eval/fixtures/t3-escape-corpus-v1"),
            &root.join(CORPUS_DIR),
        );
        std::fs::create_dir_all(root.join("i9")).unwrap();
        std::fs::copy(
            manifest_dir().join("verify-assets/i9-scan-record.json"),
            root.join(I9_RECORD),
        )
        .unwrap();
    }

    #[test]
    fn i9_record_is_parsed_from_the_hashed_bytes() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        let evil = br#"{"kernel_set_hash":"x","scans":[]}"#;
        arm(&dir.path().join(I9_RECORD), evil);
        let leg = i9_leg(Some(dir.path()));
        assert_eq!(
            leg.verdict,
            crate::verify::Verdict::Pass,
            "{:?}",
            leg.reason
        );
    }

    #[test]
    fn corpus_scenarios_are_the_hashed_bytes_and_flow_to_enforcement() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path());
        let victim = dir
            .path()
            .join(CORPUS_DIR)
            .join("network_escape/network_escape_tcp_outbound_001.json");
        arm(&victim, b"{}");
        let (leg, corpus) = inventory_leg(Some(dir.path()));
        assert_eq!(
            leg.verdict,
            crate::verify::Verdict::Pass,
            "{:?}",
            leg.reason
        );
        assert_eq!(corpus.expect("validated corpus").0.len(), EXECUTORS.len());
    }

    #[test]
    fn stale_i9_record_is_a_failure_and_matching_one_passes() {
        let record =
            std::fs::read(manifest_dir().join("verify-assets/i9-scan-record.json")).unwrap();
        let pass = i9_from_record(&record, baseline_set_hash());
        assert_eq!(
            pass.verdict,
            crate::verify::Verdict::Pass,
            "{:?}",
            pass.reason
        );
        let stale = i9_from_record(&record, Some("0000"));
        assert_eq!(stale.verdict, crate::verify::Verdict::Fail);
        assert!(stale.reason.unwrap().contains("stale"));
        let unbound = i9_from_record(&record, None);
        assert_eq!(unbound.verdict, crate::verify::Verdict::Fail);
    }

    #[test]
    fn probe_must_match_its_pin_and_the_verified_bytes_are_returned() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("probe")).unwrap();
        std::fs::write(dir.path().join(PROBE), b"installed bytes").unwrap();
        let pin = |bytes: &[u8]| -> &'static str { Box::leak(digest_of(bytes).into_boxed_str()) };
        assert_eq!(
            probe_bytes(dir.path(), &[(pin(b"installed bytes"), PROBE)]).unwrap(),
            b"installed bytes"
        );
        let modified = probe_bytes(dir.path(), &[(pin(b"other bytes"), PROBE)]).unwrap_err();
        assert!(modified.contains("pinned asset modified"), "{modified}");
        assert!(probe_bytes(dir.path(), &[])
            .unwrap_err()
            .contains("unpinned asset present"));
    }

    #[test]
    fn exclusive_copy_never_writes_through_an_existing_name() {
        let dir = tempfile::tempdir().unwrap();
        let victim = dir.path().join("victim");
        std::fs::write(&victim, "keep").unwrap();
        let link = dir.path().join("spirit");
        std::os::unix::fs::symlink(&victim, &link).unwrap();
        assert!(!write_new(&link, b"probe", 0o755));
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
        let fresh = dir.path().join("copy");
        assert!(write_new(&fresh, b"probe", 0o755));
        assert_eq!(std::fs::read(&fresh).unwrap(), b"probe");
        assert_eq!(
            std::fs::metadata(&fresh).unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert!(
            !write_new(&fresh, b"again", 0o755),
            "an existing file is never reused"
        );
    }

    #[test]
    fn run_directories_are_fresh_exclusive_and_cleaned_only_by_their_owner() {
        let base = tempfile::tempdir().unwrap();
        // A predictable pre-planted name pointing elsewhere is never followed.
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("precious"), "x").unwrap();
        std::os::unix::fs::symlink(
            outside.path(),
            base.path()
                .join(format!(".maos-verify-escape-{}", std::process::id())),
        )
        .unwrap();
        let (a, b) = (
            Fresh::create(base.path(), "maos-verify-escape").expect("fresh"),
            Fresh::create(base.path(), "maos-verify-escape").expect("fresh"),
        );
        assert_ne!(a.0, b.0);
        let meta = std::fs::symlink_metadata(&a.0).unwrap();
        assert!(meta.is_dir() && !meta.file_type().is_symlink());
        assert_eq!(meta.permissions().mode() & 0o777, 0o755);
        let path = a.0.clone();
        drop(a);
        assert!(!path.exists() && b.0.exists());
        drop(b);
        assert_eq!(
            std::fs::read_to_string(outside.path().join("precious")).unwrap(),
            "x"
        );
    }

    #[test]
    fn host_witness_is_an_absolute_trusted_helper_with_no_environment_or_streams() {
        let trusted = trusted_sleep().expect("a root-owned sleep");
        assert!(trusted.is_absolute());
        let witness = HostWitness::spawn().expect("witness");
        let pid = witness.0.id();
        assert!(std::fs::read(format!("/proc/{pid}/environ"))
            .unwrap()
            .is_empty());
        for fd in 0..3 {
            assert_eq!(
                std::fs::read_link(format!("/proc/{pid}/fd/{fd}")).unwrap(),
                Path::new("/dev/null")
            );
        }
        assert_eq!(
            std::fs::read_link(format!("/proc/{pid}/exe")).unwrap(),
            std::fs::canonicalize(&trusted).unwrap()
        );
    }

    #[test]
    fn signature_and_digest_failures_are_typed_and_never_environment_gaps() {
        use maos_domain::sandbox::T3Error;
        use maos_kernel_core::lifecycle::cli_wrapper::BridgeError;
        use maos_kernel_core::security::sandbox::SpawnError;
        for invalid in [
            T3Error::SignatureInvalid,
            T3Error::TrustAnchorMismatch,
            T3Error::UnsupportedSchemaVersion { version: 9 },
            T3Error::ImageMismatch {
                expected: "a".into(),
                observed: "b".into(),
            },
        ] {
            assert!(matches!(classify(invalid), ImageError::Invalid));
        }
        let missing_anchor = || {
            T3Error::TrustAnchorMissing("MAOS_T3_IMAGE_TRUST_ANCHOR_PUB_HEX env-var not set".into())
        };
        assert!(matches!(
            classify_with(missing_anchor(), false),
            ImageError::NotProvisioned
        ));
        assert!(matches!(
            classify_with(missing_anchor(), true),
            ImageError::Invalid
        ));
        for gap in [T3Error::PlaceholderImageLock, T3Error::NoDefaultImage] {
            assert!(matches!(classify(gap), ImageError::NotProvisioned));
        }
        let mismatch = BridgeError::SandboxRefused(format!(
            "/p/spirit: {}",
            SpawnError::SandboxImageMismatch {
                expected: "a".into(),
                observed: "b".into()
            }
        ));
        assert!(matches!(launch_error(&mismatch), Launch::Failed(_)));
        let refused = |reason: &str| {
            BridgeError::SandboxRefused(format!(
                "/p/spirit: {}",
                SpawnError::T3ImageInspect {
                    reason: reason.into()
                }
            ))
        };
        assert!(matches!(
            launch_error(&refused("image inspect failed for x: Error: no such image")),
            Launch::Unavailable
        ));
        for unauthenticatable in [
            "RepoDigests contains no manifest digest for repository example.test/t3",
            "malformed RepoDigests output for x: expected value",
            "malformed repository digest 'x'",
            "malformed manifest digest 'x@sha256:zz': odd",
        ] {
            assert!(
                matches!(launch_error(&refused(unauthenticatable)), Launch::Failed(_)),
                "{unauthenticatable}"
            );
        }
    }

    #[test]
    fn a_malformed_lock_or_anchor_is_invalid_and_only_absence_is_a_gap() {
        use maos_kernel_core::security::sandbox::t3::image_lock::T3ImageLock;
        let dir = tempfile::tempdir().unwrap();
        let missing = T3ImageLock::load(&dir.path().join("absent.lock")).unwrap_err();
        assert!(matches!(classify(missing), ImageError::NotProvisioned));
        let garbled = dir.path().join("garbled.lock");
        std::fs::write(&garbled, b"{ not json").unwrap();
        let malformed = T3ImageLock::load(&garbled).unwrap_err();
        assert!(matches!(classify(malformed), ImageError::Invalid));
        let bad_anchor = maos_domain::sandbox::T3Error::TrustAnchorMissing(
            "MAOS_T3_IMAGE_TRUST_ANCHOR_PUB_HEX decode failed: bad".into(),
        );
        assert!(matches!(classify(bad_anchor), ImageError::Invalid));
    }

    #[test]
    fn present_integrity_inputs_are_judged_before_runtime_availability() {
        assert!(matches!(
            substrate_gate(Err(ImageError::Invalid), false),
            Gate::Fail(_)
        ));
        assert!(matches!(
            substrate_gate(Err(ImageError::NotProvisioned), false),
            Gate::Skip(_)
        ));
        assert!(matches!(substrate_gate(Ok(()), false), Gate::Skip(_)));
        assert!(matches!(substrate_gate(Ok(()), true), Gate::Proceed));
    }

    #[test]
    fn a_present_probe_is_validated_and_only_an_absent_one_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(present_probe_bytes(dir.path(), &[]).unwrap(), None);
        std::fs::create_dir_all(dir.path().join("probe")).unwrap();
        std::fs::write(dir.path().join(PROBE), b"installed").unwrap();
        assert!(present_probe_bytes(dir.path(), &[])
            .unwrap_err()
            .contains("unpinned"));
        let pin: &'static str = Box::leak(digest_of(b"other").into_boxed_str());
        assert!(present_probe_bytes(dir.path(), &[(pin, PROBE)])
            .unwrap_err()
            .contains("modified"));
        let ok: &'static str = Box::leak(digest_of(b"installed").into_boxed_str());
        assert_eq!(
            present_probe_bytes(dir.path(), &[(ok, PROBE)]).unwrap(),
            Some(b"installed".to_vec())
        );
    }

    #[test]
    fn the_run_directory_is_private_and_a_shared_parent_is_refused() {
        let base = tempfile::tempdir().unwrap();
        let set = |mode| {
            std::fs::set_permissions(base.path(), std::fs::Permissions::from_mode(mode)).unwrap()
        };
        set(0o777);
        assert!(private_run_dir(base.path()).is_none());
        set(0o775);
        assert!(private_run_dir(base.path()).is_none());
        set(0o1777);
        let sticky = private_run_dir(base.path()).expect("sticky shared parent");
        assert_eq!(
            std::fs::metadata(&sticky.0).unwrap().permissions().mode() & 0o777,
            0o700
        );
        set(0o755);
        assert!(private_run_dir(base.path()).is_some());
        let link = base.path().join("link");
        std::os::unix::fs::symlink(base.path(), &link).unwrap();
        assert!(private_run_dir(&link).is_none());
    }

    #[test]
    fn a_present_probe_is_judged_before_any_availability_skip() {
        // No corpus inventory: the old order skipped before the probe was ever inspected.
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("probe")).unwrap();
        std::fs::write(dir.path().join(PROBE), b"not the pinned probe").unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let leg = enforcement_leg(Some(dir.path()), None, scratch.path());
        assert_eq!(
            leg.verdict,
            crate::verify::Verdict::Fail,
            "{:?}",
            leg.reason
        );
    }

    #[test]
    fn only_not_found_is_an_absent_probe() {
        let dir = tempfile::tempdir().unwrap();
        // A FILE where the asset root should be: the lookup fails with NotADirectory.
        let file = dir.path().join("not-a-directory");
        std::fs::write(&file, b"x").unwrap();
        assert!(present_probe_bytes(&file, &[]).is_err());
        assert_eq!(present_probe_bytes(dir.path(), &[]).unwrap(), None);
    }

    #[test]
    fn a_present_anchor_is_never_classified_as_not_set() {
        use maos_domain::sandbox::T3Error;
        let message = || {
            T3Error::TrustAnchorMissing("MAOS_T3_IMAGE_TRUST_ANCHOR_PUB_HEX env-var not set".into())
        };
        assert!(matches!(
            classify_with(message(), false),
            ImageError::NotProvisioned
        ));
        // Present but not Unicode: the kernel words it identically.
        assert!(matches!(
            classify_with(message(), true),
            ImageError::Invalid
        ));
    }

    #[test]
    fn a_writable_ancestor_refuses_the_run_directory() {
        let outer = tempfile::tempdir().unwrap();
        let inner = outer.path().join("inner");
        std::fs::create_dir(&inner).unwrap();
        std::fs::set_permissions(&inner, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(outer.path(), std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(
            private_run_dir(&inner).is_none(),
            "group/other-writable, not sticky"
        );
        std::fs::set_permissions(outer.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        let run = private_run_dir(&inner).expect("sound ancestry");
        assert!(run.intact());
        // A replaced directory is neither intact nor removed through the stale handle.
        let moved = inner.join("moved");
        std::fs::rename(&run.0, &moved).unwrap();
        std::fs::create_dir(&run.0).unwrap();
        assert!(!run.intact());
        let impostor = run.0.clone();
        drop(run);
        assert!(impostor.exists(), "an impostor is never removed");
    }

    #[test]
    fn an_unpinned_sibling_never_lends_its_name_to_the_reason() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("probe")).unwrap();
        std::fs::write(dir.path().join(PROBE), b"installed").unwrap();
        std::fs::write(dir.path().join("probe/evil\u{1b}[31mname"), b"x").unwrap();
        let ok: &'static str = Box::leak(digest_of(b"installed").into_boxed_str());
        let reason = probe_bytes(dir.path(), &[(ok, PROBE)]).unwrap_err();
        assert!(reason.contains("unpinned asset present"), "{reason}");
        assert!(!reason.contains("evil"), "{reason}");
    }
}
