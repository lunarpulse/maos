#![forbid(unsafe_code)]

//! Story 43.13 (R14, INV-5) — an operator policy is activated only after out-of-process analysis
//! passes, and a rejection survives a restart.
//!
//! The Host links no solver. `maos policy approve` ([`crate::policy_cmd`]) reads the candidate
//! policy and the approval matrix once each from owner-only files, stages exactly those bytes for
//! the `policy-check` tool (Story 43.12), and only if the tool answers `safe` for the digest of
//! those same bytes records the approved snapshot: policy text, its digest, the matrix text and
//! digest and the analyser version, by temp file, `fsync`, atomic rename and directory `fsync`.
//! Boot ([`resolve_boot`]) loads the snapshot, never the configured file:
//!
//! | configured file | snapshot | boot serves | notice |
//! |---|---|---|---|
//! | none | none | nothing: every command `operator_unavailable` | — |
//! | some | none | the file, as before this story | `policy_unapproved` |
//! | none | some | the snapshot | — |
//! | same digest | some | the snapshot | — |
//! | differs | some | the snapshot | `policy_rejected` (analysis refused it) or `policy_change_pending` (analysis passed; run the command) |
//!
//! A configured file is never activated by a restart once a snapshot exists, so a rejected
//! replacement cannot be activated by one, and the notice is derived again at every boot from the
//! file that is still there. There is no door verb and no live reload.

// maos-control: operator_policy_analysis

use std::io::{Read as _, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use maos_pdp::OperatorPolicy;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::operator_wiring::POLICY_FILE_ENV;

/// Largest policy or matrix file read, and the cap on the configured file at boot.
pub const MAX_POLICY_BYTES: u64 = 1 << 20;
/// The directory of the approved snapshot inside the MAOS home.
pub const SNAPSHOT_DIR: &str = "operator-policy";
/// The snapshot file inside [`SNAPSHOT_DIR`].
pub const SNAPSHOT_FILE: &str = "approved.json";
/// The append-only metadata rows of approvals inside [`SNAPSHOT_DIR`]: matrix digests, never text.
pub const AUDIT_FILE: &str = "approvals.jsonl";
const LOCK_FILE: &str = ".lock";
const SNAPSHOT_SCHEMA: &str = "maos.operator-policy-snapshot.v1";
/// Snapshot file cap: a policy and a matrix at their caps, plus the JSON framing.
const MAX_SNAPSHOT_BYTES: u64 = 3 * MAX_POLICY_BYTES;
/// Most the analyser may print: a report is one short JSON line.
const MAX_REPORT_BYTES: u64 = 64 * 1024;

/// The verified-attribute names the Host admits into operator policy: none. The tool's every
/// `safe` assumes it, so a report that assumes anything else is refused.
pub const HOST_ATTRIBUTE_ALLOWLIST: &[&str] = &[];

/// The wall-clock limit of the candidate analysis at boot.
pub const BOOT_ANALYSIS_TIMEOUT: Duration = Duration::from_secs(30);
/// The wall-clock limit of `maos policy approve`'s analysis (the tool's own default is 300 s).
pub const APPROVE_ANALYSIS_TIMEOUT: Duration = Duration::from_secs(330);

// Typed results. Each is its own code; no two are ever collapsed.
pub const CODE_UNAPPROVED: &str = "policy_unapproved";
pub const CODE_REJECTED: &str = "policy_rejected";
pub const CODE_CHANGE_PENDING: &str = "policy_change_pending";
pub const CODE_SNAPSHOT_INVALID: &str = "policy_snapshot_invalid";
pub const CODE_FILE_UNPROTECTED: &str = "policy_file_unprotected";
pub const CODE_FILE_UNREADABLE: &str = "policy_file_unreadable";
pub const CODE_INVALID: &str = "policy_invalid";
pub const CODE_ANALYSER_UNAVAILABLE: &str = "analyser_unavailable";
pub const CODE_ANALYSER_FAILED: &str = "analyser_failed";
pub const CODE_REPORT_INVALID: &str = "analyser_report_invalid";
pub const CODE_BUSY: &str = "policy_approval_busy";
pub const CODE_WRITE_FAILED: &str = "policy_snapshot_write_failed";
pub const CODE_AUDIT_FAILED: &str = "policy_audit_failed";
pub const CODE_INTERRUPTED: &str = "policy_approval_interrupted";
pub const CODE_HOME_UNAVAILABLE: &str = "policy_home_unavailable";

/// The tool's refusal classes, by its exit code (`maos_policy_check::Class::exit_code`). A report
/// whose `result` disagrees with its exit code is refused, never trusted.
const TOOL_CLASSES: &[(i32, &str)] = &[
    (10, "counterexample"),
    (11, "invalid_schema"),
    (12, "unsupported_construct"),
    (13, "timeout"),
    (14, "solver_unknown"),
    (15, "solver_unavailable"),
    (16, "inconclusive"),
    (17, "schema_mismatch"),
    (18, "matrix_missing"),
];

/// One typed refusal: a stable code, the process exit code for it, and a detail that names no
/// policy text and no secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    code: String,
    exit: i32,
    detail: String,
}

impl Refusal {
    fn new(code: &str, exit: i32, detail: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            exit,
            detail: detail.into(),
        }
    }

    /// The stable code: a tool class (`counterexample`, `timeout`, `solver_unavailable`,
    /// `matrix_missing`, ...) or one of this module's `CODE_*`.
    #[must_use]
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The exit code `maos policy approve` leaves with.
    #[must_use]
    pub const fn exit_code(&self) -> i32 {
        self.exit
    }

    /// The MAOS home cannot be resolved, so there is no place for a snapshot.
    #[must_use]
    pub fn home_unavailable(detail: &str) -> Self {
        Self::new(CODE_HOME_UNAVAILABLE, 28, detail)
    }

    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.detail)
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

// ---------------------------------------------------------------------------------------------
// Files

/// Why an owner-only read failed.
#[derive(Debug, PartialEq, Eq)]
enum FileFault {
    Unreadable(std::io::ErrorKind),
    Unprotected(&'static str),
}

/// Read `path` once, through one descriptor, only if it is a regular file (never a symlink) owned by
/// the effective user, with no group or other permission bit, of at most `limit` bytes.
fn read_owner_only(path: &Path, limit: u64) -> Result<Vec<u8>, FileFault> {
    let unreadable = |error: std::io::Error| FileFault::Unreadable(error.kind());
    let walked = std::fs::symlink_metadata(path).map_err(unreadable)?;
    if walked.file_type().is_symlink() {
        return Err(FileFault::Unprotected("it is a symbolic link"));
    }
    if !walked.is_file() {
        return Err(FileFault::Unprotected("it is not a regular file"));
    }
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::CLOEXEC).bits() as i32)
        .open(path)
        .map_err(unreadable)?;
    let opened = file.metadata().map_err(unreadable)?;
    if (opened.dev(), opened.ino()) != (walked.dev(), walked.ino()) {
        return Err(FileFault::Unprotected(
            "it was replaced while it was opened",
        ));
    }
    if opened.uid() != rustix::process::geteuid().as_raw() {
        return Err(FileFault::Unprotected("it is not owned by the Host's user"));
    }
    if opened.mode() & 0o077 != 0 {
        return Err(FileFault::Unprotected(
            "a group or other permission bit is set (use mode 0600)",
        ));
    }
    if opened.len() > limit {
        return Err(FileFault::Unprotected("it is over the size cap"));
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if bytes.len() as u64 > limit {
        return Err(FileFault::Unprotected("it is over the size cap"));
    }
    Ok(bytes)
}

/// The configured file as boot read it before this story: a regular file of at most
/// [`MAX_POLICY_BYTES`], read as UTF-8, no mode demanded (the operator already enabled it).
///
/// # Errors
/// A typed message naming [`POLICY_FILE_ENV`] and never the text.
pub fn read_configured(path: &Path) -> Result<String, String> {
    let unreadable = |error: std::io::Error| {
        format!(
            "{POLICY_FILE_ENV}: cannot read the operator policy file: {}",
            error.kind()
        )
    };
    let file = std::fs::File::open(path).map_err(unreadable)?;
    let meta = file.metadata().map_err(unreadable)?;
    if !meta.is_file() || meta.len() > MAX_POLICY_BYTES {
        return Err(format!(
            "{POLICY_FILE_ENV}: the operator policy must be a regular file of at most {MAX_POLICY_BYTES} bytes"
        ));
    }
    let mut text = String::new();
    file.take(MAX_POLICY_BYTES)
        .read_to_string(&mut text)
        .map_err(unreadable)?;
    Ok(text)
}

/// A private scratch directory (`0700`) holding the staged inputs of one analysis. Removed on drop.
struct Staging {
    dir: PathBuf,
}

impl Staging {
    fn new() -> Result<Self, Refusal> {
        let unavailable = |error: std::io::Error| {
            Refusal::new(
                CODE_ANALYSER_UNAVAILABLE,
                22,
                format!("cannot stage the analysis inputs: {}", error.kind()),
            )
        };
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        for attempt in 0_u32..32 {
            let dir = std::env::temp_dir().join(format!(
                "maos-policy-stage-{}-{nanos:x}-{attempt}",
                std::process::id()
            ));
            match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => return Ok(Self { dir }),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(unavailable(error)),
            }
        }
        Err(unavailable(std::io::ErrorKind::AlreadyExists.into()))
    }

    fn put(&self, name: &str, bytes: &[u8]) -> Result<PathBuf, Refusal> {
        let path = self.dir.join(name);
        let failed = |error: std::io::Error| {
            Refusal::new(
                CODE_ANALYSER_UNAVAILABLE,
                22,
                format!("cannot stage the analysis inputs: {}", error.kind()),
            )
        };
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(failed)?;
        file.write_all(bytes).map_err(failed)?;
        file.sync_all().map_err(failed)?;
        Ok(path)
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

// ---------------------------------------------------------------------------------------------
// The analyser

/// Where the out-of-process analyser and its solver are, and how long the Host waits for them.
#[derive(Debug, Clone)]
pub struct Analyser {
    /// The `policy-check` executable, as an absolute path. `None`, a relative path or a missing
    /// file is `analyser_unavailable`: the Host never searches `PATH` for it.
    pub binary: Option<PathBuf>,
    /// The cvc5 executable handed to the tool (`--solver`); `None` leaves the tool to its own
    /// `POLICY_CHECK_CVC5`, which the Host does not forward.
    pub solver: Option<PathBuf>,
    /// Wall-clock limit of one analysis. The tool gets 80% of it as its own limit.
    pub timeout: Duration,
}

impl Analyser {
    /// The analyser of this installation: `POLICY_CHECK_BIN`, else a `policy-check` beside the
    /// running `maos`; the solver from `POLICY_CHECK_CVC5` when set.
    #[must_use]
    pub fn from_environment(timeout: Duration) -> Self {
        let binary = std::env::var_os("POLICY_CHECK_BIN")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                let exe = std::env::current_exe().ok()?;
                Some(exe.parent()?.join("policy-check"))
            });
        let solver = std::env::var_os("POLICY_CHECK_CVC5")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        Self {
            binary,
            solver,
            timeout,
        }
    }
}

/// What the tool proved, for the bytes it was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Analysed {
    pub analyser_version: String,
    pub environments: usize,
}

#[derive(Debug, Deserialize)]
struct ToolReport {
    result: String,
    #[serde(default)]
    detail: String,
    #[serde(default)]
    check: Option<String>,
    #[serde(default)]
    request: Option<serde_json::Value>,
    #[serde(default)]
    environments: usize,
    #[serde(default)]
    assumed_attribute_allowlist: Option<Vec<String>>,
    #[serde(default)]
    policy_sha256: Option<String>,
    #[serde(default)]
    analyser_version: Option<String>,
}

fn analyser_failed(detail: impl Into<String>) -> Refusal {
    Refusal::new(CODE_ANALYSER_FAILED, 23, detail)
}

fn report_invalid(detail: impl Into<String>) -> Refusal {
    Refusal::new(CODE_REPORT_INVALID, 24, detail)
}

/// Run the tool over exactly `policy` and `matrix`. Only `safe`, for the digest of these policy
/// bytes, under the Host's attribute assumption, is `Ok`; everything else is a typed refusal.
///
/// # Errors
/// The tool's refusal classes by their own code, or `analyser_unavailable`, `analyser_failed` (it
/// crashed or was killed) or `analyser_report_invalid`.
pub fn analyse(analyser: &Analyser, policy: &[u8], matrix: &[u8]) -> Result<Analysed, Refusal> {
    let binary =
        match &analyser.binary {
            Some(path) if path.is_absolute() && path.is_file() => path,
            _ => return Err(Refusal::new(
                CODE_ANALYSER_UNAVAILABLE,
                22,
                "no policy-check executable is installed (an absolute path to an existing file)",
            )),
        };
    let policy_sha256 = sha256_hex(policy);
    let staging = Staging::new()?;
    let policy_path = staging.put("policy.cedar", policy)?;
    let matrix_path = staging.put("matrix.cedar", matrix)?;
    let tool_ms = u64::try_from(analyser.timeout.mul_f32(0.8).as_millis()).unwrap_or(u64::MAX);
    let mut command = Command::new(binary);
    command
        .arg("analyse")
        .arg("--policy")
        .arg(&policy_path)
        .arg("--matrix")
        .arg(&matrix_path)
        .arg("--matrix-sha256")
        .arg(sha256_hex(matrix))
        .arg("--timeout-ms")
        .arg(tool_ms.to_string());
    if let Some(solver) = &analyser.solver {
        command.arg("--solver").arg(solver);
    }
    command
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // Its own process group: a timeout kills the tool and the solver it started.
        .process_group(0);
    let mut child = command.spawn().map_err(|error| {
        Refusal::new(
            CODE_ANALYSER_UNAVAILABLE,
            22,
            format!("cannot start policy-check: {}", error.kind()),
        )
    })?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(analyser_failed("no output pipe"));
    };
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .take(MAX_REPORT_BYTES)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let deadline = Instant::now() + analyser.timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                kill_group(&child);
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return Err(Refusal::new(
                    "timeout",
                    13,
                    "the analysis outlived the Host's time limit and was killed",
                ));
            }
            Err(error) => {
                kill_group(&child);
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return Err(analyser_failed(format!(
                    "cannot wait for policy-check: {}",
                    error.kind()
                )));
            }
        }
    };
    // The tool's solver child may outlive a tool that crashed.
    kill_group(&child);
    let printed = reader
        .join()
        .map_err(|_| analyser_failed("the report reader failed"))?
        .map_err(|error| analyser_failed(format!("cannot read the report: {}", error.kind())))?;
    interpret(status.code(), &printed, &policy_sha256)
}

fn kill_group(child: &std::process::Child) {
    if let Some(pid) = i32::try_from(child.id())
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    {
        let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
    }
}

/// The decision, from the tool's exit code and its printed report. Only exit `0` with a `safe`
/// report about these policy bytes passes.
fn interpret(code: Option<i32>, printed: &[u8], policy_sha256: &str) -> Result<Analysed, Refusal> {
    let Some(code) = code else {
        return Err(analyser_failed("policy-check was killed by a signal"));
    };
    let report: Option<ToolReport> = serde_json::from_slice(printed).ok();
    if code == 0 {
        let report = report.ok_or_else(|| report_invalid("the report is not JSON"))?;
        if report.result != "safe" {
            return Err(report_invalid("exit 0 with a result that is not safe"));
        }
        if report.policy_sha256.as_deref() != Some(policy_sha256) {
            return Err(report_invalid(
                "the report is about other policy bytes than were given",
            ));
        }
        let assumed = report.assumed_attribute_allowlist.unwrap_or_default();
        if assumed
            .iter()
            .map(String::as_str)
            .ne(HOST_ATTRIBUTE_ALLOWLIST.iter().copied())
        {
            return Err(report_invalid(
                "the proof assumes an attribute allowlist the Host does not use",
            ));
        }
        let analyser_version = report
            .analyser_version
            .filter(|version| !version.is_empty())
            .ok_or_else(|| report_invalid("the report names no analyser version"))?;
        return Ok(Analysed {
            analyser_version,
            environments: report.environments,
        });
    }
    let Some((_, class)) = TOOL_CLASSES.iter().find(|(exit, _)| *exit == code) else {
        return Err(analyser_failed(format!("policy-check exited {code}")));
    };
    let report = report.ok_or_else(|| report_invalid("the report is not JSON"))?;
    if report.result != *class {
        return Err(report_invalid(
            "the report's result disagrees with the exit code",
        ));
    }
    let mut detail = report.detail;
    if let Some(check) = &report.check {
        detail = format!("check {check}");
    }
    if let Some(request) = &report.request {
        detail = format!("{detail}; request {request}");
    }
    Err(Refusal::new(class, code, detail))
}

// ---------------------------------------------------------------------------------------------
// The snapshot

/// The approved snapshot: what the Host serves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub schema: String,
    pub policy_sha256: String,
    pub policy_text: String,
    pub matrix_sha256: String,
    pub matrix_text: String,
    pub analyser_version: String,
}

fn snapshot_invalid(detail: impl AsRef<str>) -> String {
    format!(
        "{CODE_SNAPSHOT_INVALID}: {} (run `maos policy approve` to replace the snapshot)",
        detail.as_ref()
    )
}

/// The directory of the snapshot under `home`.
#[must_use]
pub fn snapshot_dir(home: &Path) -> PathBuf {
    home.join(SNAPSHOT_DIR)
}

/// The snapshot in `dir`: `Ok(None)` when there is none.
///
/// # Errors
/// `policy_snapshot_invalid` for a snapshot that is unreadable, unprotected, not this schema or whose
/// text does not match its digests. The Host does not fall back to the configured file then.
pub fn load_snapshot(dir: &Path) -> Result<Option<Snapshot>, String> {
    match std::fs::symlink_metadata(dir) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(snapshot_invalid(format!("the directory: {}", error.kind()))),
        Ok(meta) => {
            if !meta.is_dir()
                || meta.uid() != rustix::process::geteuid().as_raw()
                || meta.mode() & 0o077 != 0
            {
                return Err(snapshot_invalid(
                    "the snapshot directory must be a real directory of the Host's user, mode 0700",
                ));
            }
        }
    }
    let bytes = match read_owner_only(&dir.join(SNAPSHOT_FILE), MAX_SNAPSHOT_BYTES) {
        Err(FileFault::Unreadable(std::io::ErrorKind::NotFound)) => return Ok(None),
        Err(FileFault::Unreadable(kind)) => {
            return Err(snapshot_invalid(format!("unreadable: {kind}")))
        }
        Err(FileFault::Unprotected(why)) => {
            return Err(snapshot_invalid(format!(
                "the snapshot file is unprotected: {why}"
            )))
        }
        Ok(bytes) => bytes,
    };
    let snapshot: Snapshot = serde_json::from_slice(&bytes)
        .map_err(|_| snapshot_invalid("the snapshot is not a snapshot of this schema"))?;
    if snapshot.schema != SNAPSHOT_SCHEMA {
        return Err(snapshot_invalid("the snapshot schema is not known"));
    }
    if !sha256_hex(snapshot.policy_text.as_bytes()).eq_ignore_ascii_case(&snapshot.policy_sha256) {
        return Err(snapshot_invalid(
            "the policy text does not match its digest",
        ));
    }
    if !sha256_hex(snapshot.matrix_text.as_bytes()).eq_ignore_ascii_case(&snapshot.matrix_sha256) {
        return Err(snapshot_invalid(
            "the matrix text does not match its digest",
        ));
    }
    Ok(Some(snapshot))
}

fn fsync_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::File::open(dir)?.sync_all()
}

fn ensure_private_dir(dir: &Path) -> Result<(), Refusal> {
    let failed = |error: std::io::Error| {
        Refusal::new(
            CODE_WRITE_FAILED,
            26,
            format!("the snapshot directory: {}", error.kind()),
        )
    };
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {
            if let Some(parent) = dir.parent() {
                fsync_dir(parent).map_err(failed)?;
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(failed(error)),
    }
    let meta = std::fs::symlink_metadata(dir).map_err(failed)?;
    if !meta.is_dir()
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o077 != 0
    {
        return Err(Refusal::new(
            CODE_WRITE_FAILED,
            26,
            "the snapshot directory must be a real directory of the Host's user, mode 0700",
        ));
    }
    Ok(())
}

/// The points of an approval a test may stop at, to prove what a kill there leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Analysis passed; nothing is written yet.
    Analysed,
    /// The new snapshot is complete in its temp file; the old one is still in place.
    TempWritten,
}

/// A successful approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approved {
    pub policy_sha256: String,
    pub matrix_sha256: String,
    pub analyser_version: String,
}

/// What `maos policy approve` is given.
#[derive(Debug, Clone, Copy)]
pub struct ApproveInputs<'a> {
    pub home: &'a Path,
    pub policy: &'a Path,
    pub matrix: &'a Path,
    pub analyser: &'a Analyser,
}

fn read_input(
    path: &Path,
    what: &str,
    missing_code: &str,
    missing_exit: i32,
) -> Result<Vec<u8>, Refusal> {
    read_owner_only(path, MAX_POLICY_BYTES).map_err(|fault| match fault {
        FileFault::Unreadable(kind) => Refusal::new(
            missing_code,
            missing_exit,
            format!("the {what} file is not readable: {kind}"),
        ),
        FileFault::Unprotected(why) => Refusal::new(
            CODE_FILE_UNPROTECTED,
            20,
            format!("the {what} file is refused before analysis: {why}"),
        ),
    })
}

/// Analyse the policy against the matrix and, only if the analysis passes, record the approved
/// snapshot. A refusal records nothing and leaves the previous snapshot as it was. `stage_hook`
/// is called at each [`Stage`]; returning `false` stops the approval there as a kill would
/// (production passes a hook that always returns `true`).
///
/// The bytes analysed are the bytes recorded: each file is read once, the digest is taken over
/// those bytes, those bytes are staged for the tool, and the tool's report must name that digest.
///
/// # Errors
/// A typed [`Refusal`].
pub fn approve(
    inputs: &ApproveInputs<'_>,
    stage_hook: &mut dyn FnMut(Stage) -> bool,
) -> Result<Approved, Refusal> {
    let policy_bytes = read_input(inputs.policy, "policy", CODE_FILE_UNREADABLE, 21)?;
    let matrix_bytes = read_input(inputs.matrix, "matrix", "matrix_missing", 18)?;
    let policy_text = String::from_utf8(policy_bytes)
        .map_err(|_| Refusal::new(CODE_INVALID, 19, "the policy is not UTF-8 text"))?;
    // The runtime loader must accept exactly these bytes: a snapshot the Host then refuses to
    // load would lock the operator out of the next boot.
    OperatorPolicy::new()
        .load_policy(&policy_text)
        .map_err(|_| {
            Refusal::new(
                CODE_INVALID,
                19,
                "the Host's policy loader refuses the policy (not a valid Cedar policy set)",
            )
        })?;
    let matrix_text = String::from_utf8(matrix_bytes)
        .map_err(|_| Refusal::new("matrix_missing", 18, "the matrix is not UTF-8 text"))?;

    let dir = snapshot_dir(inputs.home);
    ensure_private_dir(&dir)?;
    let _lock = lock_dir(&dir)?;
    let previous = load_snapshot(&dir).ok().flatten();

    let analysed = analyse(
        inputs.analyser,
        policy_text.as_bytes(),
        matrix_text.as_bytes(),
    )?;
    if !stage_hook(Stage::Analysed) {
        return Err(interrupted());
    }

    let snapshot = Snapshot {
        schema: SNAPSHOT_SCHEMA.to_owned(),
        policy_sha256: sha256_hex(policy_text.as_bytes()),
        policy_text,
        matrix_sha256: sha256_hex(matrix_text.as_bytes()),
        matrix_text,
        analyser_version: analysed.analyser_version,
    };
    append_audit_row(
        &dir,
        &snapshot,
        previous.as_ref().map(|p| p.matrix_sha256.as_str()),
    )?;
    replace_snapshot(&dir, &snapshot, stage_hook)?;
    Ok(Approved {
        policy_sha256: snapshot.policy_sha256,
        matrix_sha256: snapshot.matrix_sha256,
        analyser_version: snapshot.analyser_version,
    })
}

fn interrupted() -> Refusal {
    Refusal::new(
        CODE_INTERRUPTED,
        29,
        "the approval was stopped before the snapshot was replaced",
    )
}

/// The exclusive lock of one approval. Two changes at once: the second is refused, not queued.
fn lock_dir(dir: &Path) -> Result<std::fs::File, Refusal> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(dir.join(LOCK_FILE))
        .map_err(|error| {
            Refusal::new(
                CODE_WRITE_FAILED,
                26,
                format!("the approval lock: {}", error.kind()),
            )
        })?;
    rustix::fs::flock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive).map_err(
        |_| {
            Refusal::new(
                CODE_BUSY,
                25,
                "another `maos policy approve` holds the approval lock; nothing was changed",
            )
        },
    )?;
    Ok(file)
}

/// One metadata row per approval, naming the matrix digests (this one and the previous
/// snapshot's) and never any policy or matrix text. It is durable before the snapshot is replaced:
/// an approval that cannot be audited does not activate.
fn append_audit_row(
    dir: &Path,
    snapshot: &Snapshot,
    previous_matrix: Option<&str>,
) -> Result<(), Refusal> {
    let failed = |error: std::io::Error| {
        Refusal::new(
            CODE_AUDIT_FAILED,
            27,
            format!("the approval row: {}", error.kind()),
        )
    };
    let at_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let row = serde_json::json!({
        "event": "operator_policy_approved",
        "at_unix": at_unix,
        "policy_sha256": snapshot.policy_sha256,
        "matrix_sha256": snapshot.matrix_sha256,
        "previous_matrix_sha256": previous_matrix,
        "matrix_changed": previous_matrix != Some(snapshot.matrix_sha256.as_str()),
        "analyser_version": snapshot.analyser_version,
    });
    let mut line = serde_json::to_vec(&row)
        .map_err(|_| Refusal::new(CODE_AUDIT_FAILED, 27, "the approval row cannot be encoded"))?;
    line.push(b'\n');
    let path = dir.join(AUDIT_FILE);
    let created = !path.exists();
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(&path)
        .map_err(failed)?;
    file.write_all(&line).map_err(failed)?;
    file.sync_all().map_err(failed)?;
    if created {
        fsync_dir(dir).map_err(failed)?;
    }
    Ok(())
}

/// Temp file, `fsync`, atomic rename, directory `fsync`: the previous snapshot is whole until the
/// rename, and the new one is whole after it.
fn replace_snapshot(
    dir: &Path,
    snapshot: &Snapshot,
    stage_hook: &mut dyn FnMut(Stage) -> bool,
) -> Result<(), Refusal> {
    let failed = |error: std::io::Error| {
        Refusal::new(
            CODE_WRITE_FAILED,
            26,
            format!("the snapshot: {}", error.kind()),
        )
    };
    let encoded = serde_json::to_vec_pretty(snapshot)
        .map_err(|_| Refusal::new(CODE_WRITE_FAILED, 26, "the snapshot cannot be encoded"))?;
    let temp = dir.join(format!("{SNAPSHOT_FILE}.tmp-{}", std::process::id()));
    match std::fs::remove_file(&temp) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(failed(error)),
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)
        .map_err(failed)?;
    file.write_all(&encoded).map_err(failed)?;
    file.sync_all().map_err(failed)?;
    drop(file);
    if !stage_hook(Stage::TempWritten) {
        return Err(interrupted());
    }
    std::fs::rename(&temp, dir.join(SNAPSHOT_FILE)).map_err(failed)?;
    fsync_dir(dir).map_err(failed)
}

// ---------------------------------------------------------------------------------------------
// Boot

/// Which policy a boot serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicySource {
    /// No file and no snapshot: every command is refused `operator_unavailable`.
    Unprovisioned,
    /// The approved snapshot.
    Snapshot,
    /// A configured file no snapshot has approved: today's behaviour, for a Host upgraded with one.
    UnapprovedFile,
}

/// A typed warning boot reports and keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub code: &'static str,
    pub detail: String,
}

/// What one boot decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootPolicy {
    /// The policy text to load; `None` leaves the Host unprovisioned.
    pub text: Option<String>,
    pub source: PolicySource,
    pub notices: Vec<Notice>,
}

/// What boot is given.
#[derive(Debug, Clone, Copy)]
pub struct BootInputs<'a> {
    /// The MAOS home; `None` when the environment names none (no snapshot can exist).
    pub home: Option<&'a Path>,
    /// The configured file ([`POLICY_FILE_ENV`]).
    pub configured: Option<&'a Path>,
    pub analyser: &'a Analyser,
}

fn short(digest: &str) -> &str {
    digest.get(..12).unwrap_or(digest)
}

/// Decide which policy this boot serves (see the module table).
///
/// # Errors
/// A typed message when boot must be refused: the snapshot is invalid, or no snapshot exists and the
/// configured file cannot be read (as before this story).
pub fn resolve_boot(inputs: &BootInputs<'_>) -> Result<BootPolicy, String> {
    let snapshot = match inputs.home {
        Some(home) => load_snapshot(&snapshot_dir(home))?,
        None => None,
    };
    let configured = inputs.configured;
    let Some(snapshot) = snapshot else {
        return Ok(match configured {
            None => BootPolicy {
                text: None,
                source: PolicySource::Unprovisioned,
                notices: Vec::new(),
            },
            Some(path) => BootPolicy {
                text: Some(read_configured(path)?),
                source: PolicySource::UnapprovedFile,
                notices: vec![Notice {
                    code: CODE_UNAPPROVED,
                    detail: "the configured operator policy was never analysed; it stays in use \
                             until `maos policy approve --policy <file> --matrix <file>` records an \
                             approved snapshot"
                        .to_owned(),
                }],
            },
        });
    };
    let mut notices = Vec::new();
    if let Some(path) = configured {
        let bytes = match read_configured(path) {
            Ok(text) => Some(text.into_bytes()),
            Err(error) => {
                notices.push(Notice {
                    code: CODE_REJECTED,
                    detail: format!(
                        "the configured file cannot be read ({error}); the approved snapshot {} stays active",
                        short(&snapshot.policy_sha256)
                    ),
                });
                None
            }
        };
        if let Some(candidate) = bytes {
            let digest = sha256_hex(&candidate);
            if !digest.eq_ignore_ascii_case(&snapshot.policy_sha256) {
                match analyse(inputs.analyser, &candidate, snapshot.matrix_text.as_bytes()) {
                    Ok(_) => notices.push(Notice {
                        code: CODE_CHANGE_PENDING,
                        detail: format!(
                            "the configured file {} passes analysis but is not approved; the approved \
                             snapshot {} stays active until `maos policy approve` records it",
                            short(&digest),
                            short(&snapshot.policy_sha256)
                        ),
                    }),
                    Err(refusal) => notices.push(Notice {
                        code: CODE_REJECTED,
                        detail: format!(
                            "the configured file {} was refused by analysis ({refusal}); the approved \
                             snapshot {} stays active",
                            short(&digest),
                            short(&snapshot.policy_sha256)
                        ),
                    }),
                }
            }
        }
    }
    Ok(BootPolicy {
        text: Some(snapshot.policy_text),
        source: PolicySource::Snapshot,
        notices,
    })
}
