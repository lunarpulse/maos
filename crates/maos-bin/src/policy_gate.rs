#![forbid(unsafe_code)]

//! Story 43.13 (R14, INV-5) — an operator policy is served only after out-of-process analysis
//! passed and the Host's user approved it, and an analysis refusal survives a restart.
//!
//! The Host links no solver. `maos policy approve` ([`crate::policy_cmd`]) reads the candidate
//! policy and the approval matrix once each from owner-only files, stages exactly those bytes for
//! the `policy-check` tool (Story 43.12), and only if the tool answers `safe` for the digest of
//! those same bytes records the approved snapshot: policy text and digest, matrix text and digest,
//! and the analyser's version, path and sha256, by temp file, `fsync`, atomic rename and directory
//! `fsync`. A refusal that judged the policy (a counterexample, an unsupported construct) is
//! recorded by policy digest and code. Boot ([`resolve_boot`]) decides from these files:
//!
//! | configured file | snapshot | boot serves | notice |
//! |---|---|---|---|
//! | none | none, never adopted | nothing: every command `operator_unavailable` | — |
//! | some | none, never adopted | the file, as before this story | `policy_unapproved` |
//! | some, digest with a recorded refusal | none, never adopted | nothing | `policy_rejected` |
//! | any | none, but a policy was once approved | boot refused | `policy_snapshot_invalid` |
//! | none | some | the snapshot | `policy_file_not_configured` |
//! | same digest | some | the snapshot | — |
//! | differs | some | the snapshot | `policy_rejected` (recorded or just judged), `policy_change_pending`, or the code of whatever stopped the analysis |
//!
//! A configured file is never activated once a snapshot exists. The only unapproved policy ever
//! served is the upgrade case: a file the operator enabled before this story, whose digest no
//! analysis has refused. There is no door verb and no live reload.
//!
//! Integrity rests on file ownership: the snapshot, the analyser and the solver must be owned by
//! root or by the Host's user and writable by no one else. A process running as the Host's user can
//! replace them; this gate does not defend against that user.

// maos-control: operator_policy_analysis

use std::io::{Read as _, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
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
/// The append-only metadata rows of approvals inside [`SNAPSHOT_DIR`]: digests and the approver,
/// never policy or matrix text.
pub const AUDIT_FILE: &str = "approvals.jsonl";
/// The refusals recorded by policy digest and code inside [`SNAPSHOT_DIR`].
pub const REFUSALS_FILE: &str = "refused.json";
/// Written by the first successful approval: a snapshot missing after it is an invalid boot, not
/// the unadopted upgrade state.
pub const ADOPTED_FILE: &str = "adopted";
const LOCK_FILE: &str = ".lock";
const SNAPSHOT_SCHEMA: &str = "maos.operator-policy-snapshot.v1";
const REFUSALS_SCHEMA: &str = "maos.operator-policy-refusals.v1";
/// Snapshot file cap: a policy and a matrix at their caps, plus the JSON framing.
const MAX_SNAPSHOT_BYTES: u64 = 3 * MAX_POLICY_BYTES;
/// Most the analyser may print: a report is one short JSON line.
const MAX_REPORT_BYTES: u64 = 64 * 1024;
/// Most of the analyser's stderr kept for the reason of a failure.
const MAX_STDERR_BYTES: u64 = 4 * 1024;
/// Refusals kept (the newest win).
const MAX_REFUSALS: usize = 64;

/// The verified-attribute names the Host admits into operator policy: none. The tool's every
/// `safe` assumes it, so a report that assumes anything else, or says nothing, is refused.
pub const HOST_ATTRIBUTE_ALLOWLIST: &[&str] = &[];

/// The wall-clock limit of the candidate analysis at boot.
pub const BOOT_ANALYSIS_TIMEOUT: Duration = Duration::from_secs(30);
/// The wall-clock limit of `maos policy approve`'s analysis (the tool's own default is 300 s).
pub const APPROVE_ANALYSIS_TIMEOUT: Duration = Duration::from_secs(330);

// Typed results. Each is its own code; no two are ever collapsed.
pub const CODE_UNAPPROVED: &str = "policy_unapproved";
pub const CODE_REJECTED: &str = "policy_rejected";
pub const CODE_CHANGE_PENDING: &str = "policy_change_pending";
pub const CODE_NO_FILE: &str = "policy_file_not_configured";
pub const CODE_SNAPSHOT_INVALID: &str = "policy_snapshot_invalid";
pub const CODE_FILE_UNPROTECTED: &str = "policy_file_unprotected";
pub const CODE_FILE_UNREADABLE: &str = "policy_file_unreadable";
pub const CODE_INVALID: &str = "policy_invalid";
pub const CODE_ANALYSER_UNAVAILABLE: &str = "analyser_unavailable";
pub const CODE_ANALYSER_UNTRUSTED: &str = "analyser_untrusted";
pub const CODE_ANALYSER_FAILED: &str = "analyser_failed";
pub const CODE_REPORT_INVALID: &str = "analyser_report_invalid";
pub const CODE_BUSY: &str = "policy_approval_busy";
pub const CODE_WRITE_FAILED: &str = "policy_snapshot_write_failed";
pub const CODE_AUDIT_FAILED: &str = "policy_audit_failed";
pub const CODE_INTERRUPTED: &str = "policy_approval_interrupted";
pub const CODE_HOME_UNAVAILABLE: &str = "policy_home_unavailable";
pub const CODE_HOME_NOT_YOURS: &str = "policy_home_not_yours";
pub const CODE_MATRIX_UNACCEPTED: &str = "policy_matrix_change_unaccepted";
pub const CODE_REFUSALS_INVALID: &str = "policy_refusals_invalid";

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

/// The refusals in which the analysis judged the policy itself. Only these are recorded and only
/// these are reported as `policy_rejected`: every other outcome (a timeout, an unavailable solver,
/// a crash) says nothing about the policy and is reported under its own code.
const JUDGED: &[&str] = &["counterexample", "unsupported_construct"];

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

    /// Whether the analysis judged the policy (see [`JUDGED`]).
    #[must_use]
    pub fn judged_the_policy(&self) -> bool {
        JUDGED.contains(&self.code.as_str())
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

fn short(digest: &str) -> &str {
    digest.get(..12).unwrap_or(digest)
}

fn euid() -> u32 {
    rustix::process::geteuid().as_raw()
}

/// The login name of `uid`, from `/etc/passwd`; `None` when it has none there.
fn user_name(uid: u32) -> Option<String> {
    let passwd = std::fs::read_to_string("/etc/passwd").ok()?;
    passwd.lines().find_map(|line| {
        let mut fields = line.split(':');
        let name = fields.next()?;
        let _password = fields.next()?;
        let id = fields.next()?;
        (id.parse::<u32>().ok() == Some(uid)).then(|| name.to_owned())
    })
}

// ---------------------------------------------------------------------------------------------
// Files

/// Who may own a file the Host trusts, and what may be set on it.
#[derive(Debug, Clone, Copy)]
enum Trust {
    /// An input the caller hands `approve`: owned by the Host's user, no group or other bit at all.
    Caller,
    /// A file the Host serves or runs: owned by root or the Host's user, writable by no one else.
    Served,
}

fn trusted(meta: &std::fs::Metadata, trust: Trust) -> Result<(), &'static str> {
    match trust {
        Trust::Caller => {
            if meta.uid() != euid() {
                return Err("it is not owned by the Host's user");
            }
            if meta.mode() & 0o077 != 0 {
                return Err("a group or other permission bit is set (use mode 0600)");
            }
        }
        Trust::Served => {
            if meta.uid() != euid() && meta.uid() != 0 {
                return Err("it is owned by neither root nor the Host's user");
            }
            if meta.mode() & 0o022 != 0 {
                return Err("group or other can write it");
            }
        }
    }
    Ok(())
}

/// Why a trusted read failed.
#[derive(Debug, PartialEq, Eq)]
enum FileFault {
    Unreadable(std::io::ErrorKind),
    Unprotected(&'static str),
}

/// Read `path` once, through one descriptor, only if it is a regular file (never a symlink)
/// trusted as `trust` asks, of at most `limit` bytes.
fn read_trusted(path: &Path, limit: u64, trust: Trust) -> Result<Vec<u8>, FileFault> {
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
    trusted(&opened, trust).map_err(FileFault::Unprotected)?;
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
    /// The `policy-check` executable, as an absolute path owned by root or the Host's user and
    /// writable by no one else. `None`, a relative path or a missing file is
    /// `analyser_unavailable`: the Host never searches `PATH` for it.
    pub binary: Option<PathBuf>,
    /// The cvc5 executable handed to the tool (`--solver`), held to the same ownership rule;
    /// `None` leaves the tool without one (`solver_unavailable`).
    pub solver: Option<PathBuf>,
    /// Wall-clock limit of one analysis. The tool gets 80% of it as its own limit.
    pub timeout: Duration,
}

impl Analyser {
    /// The analyser of this installation: `POLICY_CHECK_BIN`, else the packaged `maos-policy-check` beside the
    /// running `maos` (a source build names it `policy-check`); the solver from `POLICY_CHECK_CVC5`, else the
    /// packaged one under `libexec/maos` beside the binary directory.
    #[must_use]
    pub fn from_environment(timeout: Duration) -> Self {
        let beside = std::env::current_exe()
            .ok()
            .and_then(|exe| Some(exe.parent()?.to_path_buf()));
        let binary = std::env::var_os("POLICY_CHECK_BIN")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                let dir = beside.as_ref()?;
                let packaged = dir.join(PACKAGED_TOOL);
                Some(if packaged.is_file() {
                    packaged
                } else {
                    dir.join("policy-check")
                })
            });
        let solver = std::env::var_os("POLICY_CHECK_CVC5")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| beside.as_deref().and_then(packaged_solver));
        Self {
            binary,
            solver,
            timeout,
        }
    }
}

/// The tool's name as a package installs it.
pub const PACKAGED_TOOL: &str = "maos-policy-check";

/// The solver a package installs: `<prefix>/libexec/maos/cvc5` for binaries in `<prefix>/bin`.
fn packaged_solver(bin_dir: &Path) -> Option<PathBuf> {
    let solver = bin_dir.parent()?.join("libexec/maos/cvc5");
    solver.is_file().then_some(solver)
}

/// The pin file the policy tool is built with; the Host reads the same bytes and links nothing of the tool.
const SOLVER_PINS: &str = include_str!("../../maos-policy-check/pins.json");

/// What `maos preflight` says about an installation that cannot analyse a policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallationFinding {
    pub code: &'static str,
    /// A wrong solver fails preflight; an absent tool or platform only warns.
    pub failure: bool,
    pub subject: String,
    pub fix: String,
}

/// The finding for `analyser` on `platform` (`<os>-<arch>`), or `None` when the tool is there and the solver is the
/// pinned one. Read-only: nothing is run.
#[must_use]
pub fn installation_finding(analyser: &Analyser, platform: &str) -> Option<InstallationFinding> {
    let keeps = "`maos policy approve` will refuse and the Host keeps its approved policy";
    // A pin file that does not parse pins nothing; the finding test reads all three platforms from it.
    let pinned = match serde_json::from_str::<serde_json::Value>(SOLVER_PINS) {
        Ok(pins) => pins["cvc5"]["platforms"][platform]["executable_sha256"]
            .as_str()
            .map(str::to_owned),
        Err(_) => None,
    };
    let Some(pinned) = pinned else {
        return Some(InstallationFinding {
            code: "policy_check_platform_unsupported",
            failure: false,
            subject: platform.to_owned(),
            fix: format!("no cvc5 is pinned for this platform; {keeps}"),
        });
    };
    let present = |path: &Option<PathBuf>| path.as_ref().filter(|path| path.is_file()).cloned();
    let (Some(_), Some(solver)) = (present(&analyser.binary), present(&analyser.solver)) else {
        let named = |path: &Option<PathBuf>, default: &str| {
            path.as_ref()
                .map_or_else(|| default.to_owned(), |path| path.display().to_string())
        };
        return Some(InstallationFinding {
            code: "policy_check_unavailable",
            failure: false,
            subject: format!(
                "{} and {}",
                named(&analyser.binary, PACKAGED_TOOL),
                named(&analyser.solver, "<prefix>/libexec/maos/cvc5")
            ),
            fix: format!("install the maos package for this platform; until then {keeps}"),
        });
    };
    match std::fs::read(&solver) {
        Ok(bytes) if sha256_hex(&bytes) == pinned => None,
        Ok(_) | Err(_) => Some(InstallationFinding {
            code: "policy_check_digest_mismatch",
            failure: true,
            subject: solver.display().to_string(),
            fix: "replace it with the cvc5 of this release's package".to_owned(),
        }),
    }
}

/// The `<os>-<arch>` key of this machine in the pin file.
#[must_use]
pub fn platform_key() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// What the tool proved, for the bytes it was given, and which tool said so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Analysed {
    pub analyser_version: String,
    pub analyser_path: String,
    pub analyser_sha256: String,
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

fn untrusted(what: &str, why: &str) -> Refusal {
    Refusal::new(
        CODE_ANALYSER_UNTRUSTED,
        31,
        format!("the {what} is not trusted: {why}"),
    )
}

/// The sha256 of the analyser executable, taken from one descriptor after its owner and mode were
/// checked on that descriptor.
fn fingerprint_analyser(path: &Path) -> Result<String, Refusal> {
    let unavailable = |error: std::io::Error| {
        Refusal::new(
            CODE_ANALYSER_UNAVAILABLE,
            22,
            format!("cannot read policy-check: {}", error.kind()),
        )
    };
    let mut file = std::fs::File::open(path).map_err(unavailable)?;
    let meta = file.metadata().map_err(unavailable)?;
    if !meta.is_file() {
        return Err(untrusted("analyser", "it is not a regular file"));
    }
    trusted(&meta, Trust::Served).map_err(|why| untrusted("analyser", why))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(unavailable)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn check_solver(path: &Path) -> Result<(), Refusal> {
    let meta = std::fs::metadata(path).map_err(|error| {
        Refusal::new(
            "solver_unavailable",
            15,
            format!("cannot stat the solver: {}", error.kind()),
        )
    })?;
    trusted(&meta, Trust::Served).map_err(|why| untrusted("solver", why))
}

fn signal_group(child: &std::process::Child, signal: rustix::process::Signal) {
    if let Some(pid) = i32::try_from(child.id())
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    {
        let _ = rustix::process::kill_process_group(pid, signal);
    }
}

/// Ask the tool's process group to stop, then end it.
fn terminate(child: &mut std::process::Child) {
    signal_group(child, rustix::process::Signal::TERM);
    std::thread::sleep(Duration::from_millis(200));
    signal_group(child, rustix::process::Signal::KILL);
    let _ = child.kill();
    let _ = child.wait();
}

fn spawn_reader<R: std::io::Read + Send + 'static>(
    pipe: Option<R>,
    limit: u64,
) -> mpsc::Receiver<std::io::Result<Vec<u8>>> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = match pipe {
            // What is over the cap is drained: a closed pipe would fail the tool's next write.
            Some(mut pipe) => (&mut pipe)
                .take(limit)
                .read_to_end(&mut bytes)
                .and_then(|_| std::io::copy(&mut pipe, &mut std::io::sink()))
                .map(|_| bytes),
            None => Ok(bytes),
        };
        let _ = sender.send(result);
    });
    receiver
}

/// Run the tool over exactly `policy` and `matrix`. Only `safe`, for the digest of these policy
/// bytes, under the Host's attribute assumption, from a trusted executable, is `Ok`; everything
/// else is a typed refusal.
///
/// # Errors
/// The tool's refusal classes by their own code, or `analyser_unavailable`, `analyser_untrusted`,
/// `analyser_failed` (it crashed or was killed) or `analyser_report_invalid`.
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
    let analyser_sha256 = fingerprint_analyser(binary)?;
    if let Some(solver) = &analyser.solver {
        check_solver(solver)?;
    }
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
        .stderr(Stdio::piped())
        // Its own process group: a timeout ends the tool and the solver it started.
        .process_group(0);
    // The tool stages the solver where `TMPDIR` says: that variable alone is forwarded.
    if let Some(tmpdir) = std::env::var_os("TMPDIR") {
        command.env("TMPDIR", tmpdir);
    }
    let mut child = command.spawn().map_err(|error| {
        Refusal::new(
            CODE_ANALYSER_UNAVAILABLE,
            22,
            format!("cannot start policy-check: {}", error.kind()),
        )
    })?;
    let stdout = spawn_reader(child.stdout.take(), MAX_REPORT_BYTES);
    let stderr = spawn_reader(child.stderr.take(), MAX_STDERR_BYTES);
    let deadline = Instant::now() + analyser.timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                terminate(&mut child);
                return Err(Refusal::new(
                    "timeout",
                    13,
                    "the analysis outlived the Host's time limit and was ended",
                ));
            }
            Err(error) => {
                terminate(&mut child);
                return Err(analyser_failed(format!(
                    "cannot wait for policy-check: {}",
                    error.kind()
                )));
            }
        }
    };
    // The tool's solver child may outlive a tool that crashed.
    signal_group(&child, rustix::process::Signal::KILL);
    let printed = stdout
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| analyser_failed("the report pipe was held open after the tool ended"))?
        .map_err(|error| analyser_failed(format!("cannot read the report: {}", error.kind())))?;
    let note = stderr
        .recv_timeout(Duration::from_millis(500))
        .ok()
        .and_then(Result::ok)
        .map(|bytes| {
            String::from_utf8_lossy(&bytes)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    let analyser_version = interpret(status.code(), &printed, &policy_sha256, &note)?;
    Ok(Analysed {
        analyser_version,
        analyser_path: binary.display().to_string(),
        analyser_sha256,
    })
}

/// The decision, from the tool's exit code and its printed report. Only exit `0` with a `safe`
/// report about these policy bytes, that names its assumed allowlist, passes.
fn interpret(
    code: Option<i32>,
    printed: &[u8],
    policy_sha256: &str,
    note: &str,
) -> Result<String, Refusal> {
    let reason = |text: String| {
        if note.is_empty() {
            text
        } else {
            format!("{text}: {note}")
        }
    };
    let Some(code) = code else {
        return Err(analyser_failed(reason(
            "policy-check was killed by a signal".to_owned(),
        )));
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
        let assumed = report.assumed_attribute_allowlist.ok_or_else(|| {
            report_invalid("the report does not state the attribute allowlist it assumes")
        })?;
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
        return Ok(analyser_version);
    }
    let Some((_, class)) = TOOL_CLASSES.iter().find(|(exit, _)| *exit == code) else {
        return Err(analyser_failed(reason(format!(
            "policy-check exited {code}"
        ))));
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
    pub analyser_path: String,
    pub analyser_sha256: String,
}

fn snapshot_invalid(detail: impl AsRef<str>) -> String {
    format!(
        "{CODE_SNAPSHOT_INVALID}: {}. Way back: as the Host's user, run `maos policy approve --policy <file> \
         --matrix <file>` (with \
         `--accept-matrix-change <sha256>` when it asks); it needs both files owner-only (mode 0600), a `policy-check` executable beside \
         `maos` (or POLICY_CHECK_BIN), the pinned cvc5 (POLICY_CHECK_CVC5) and a TMPDIR (default /tmp) that \
         allows executables, with 40 MB free. To drop the approved policy instead, remove \
         `operator-policy/approved.json` and `operator-policy/adopted` from the MAOS home",
        detail.as_ref()
    )
}

/// The directory of the snapshot under `home`.
#[must_use]
pub fn snapshot_dir(home: &Path) -> PathBuf {
    home.join(SNAPSHOT_DIR)
}

fn parse_snapshot(bytes: &[u8]) -> Result<Snapshot, String> {
    let snapshot: Snapshot = serde_json::from_slice(bytes)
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
    Ok(snapshot)
}

fn check_dir(dir: &Path) -> Result<bool, String> {
    match std::fs::symlink_metadata(dir) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(snapshot_invalid(format!(
            "the snapshot directory: {}",
            error.kind()
        ))),
        Ok(meta) => {
            if !meta.is_dir() {
                return Err(snapshot_invalid(
                    "the snapshot directory is not a real directory",
                ));
            }
            trusted(&meta, Trust::Served)
                .map_err(|why| snapshot_invalid(format!("the snapshot directory: {why}")))?;
            Ok(true)
        }
    }
}

/// The snapshot in `dir`: `Ok(None)` when there is none.
///
/// # Errors
/// `policy_snapshot_invalid` for a snapshot that is unreadable, not owned by root or the Host's
/// user, writable by others, not this schema or whose text does not match its digests. The Host
/// does not fall back to the configured file then.
pub fn load_snapshot(dir: &Path) -> Result<Option<Snapshot>, String> {
    if !check_dir(dir)? {
        return Ok(None);
    }
    let bytes = match read_trusted(&dir.join(SNAPSHOT_FILE), MAX_SNAPSHOT_BYTES, Trust::Served) {
        Err(FileFault::Unreadable(std::io::ErrorKind::NotFound)) => return Ok(None),
        Err(FileFault::Unreadable(kind)) => {
            return Err(snapshot_invalid(format!("unreadable: {kind}")))
        }
        Err(FileFault::Unprotected(why)) => {
            return Err(snapshot_invalid(format!(
                "the snapshot file is untrusted: {why}"
            )))
        }
        Ok(bytes) => bytes,
    };
    parse_snapshot(&bytes).map(Some)
}

fn fsync_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::File::open(dir)?.sync_all()
}

fn write_failed(detail: impl Into<String>) -> Refusal {
    Refusal::new(CODE_WRITE_FAILED, 26, detail)
}

fn ensure_private_dir(dir: &Path) -> Result<(), Refusal> {
    let failed =
        |error: std::io::Error| write_failed(format!("the snapshot directory: {}", error.kind()));
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
        let home = std::fs::metadata(parent).map_err(failed)?;
        if home.uid() != euid() {
            return Err(Refusal::new(
                CODE_HOME_NOT_YOURS,
                32,
                "the MAOS home is not owned by the user running this command: run it as the Host's user",
            ));
        }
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
    if !meta.is_dir() || trusted(&meta, Trust::Caller).is_err() {
        return Err(write_failed(
            "the snapshot directory must be a real directory of the Host's user, mode 0700",
        ));
    }
    Ok(())
}

/// Temp file, `fsync`, atomic rename, directory `fsync` for a small file of the snapshot directory.
fn write_small(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), Refusal> {
    let failed = |error: std::io::Error| write_failed(format!("{name}: {}", error.kind()));
    let temp = dir.join(format!("{name}.tmp-{}", std::process::id()));
    match std::fs::remove_file(&temp) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(failed(error)),
    }
    let written = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()
    })();
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(failed(error));
    }
    if let Err(error) = std::fs::rename(&temp, dir.join(name)) {
        let _ = std::fs::remove_file(&temp);
        return Err(failed(error));
    }
    fsync_dir(dir).map_err(failed)
}

// ---------------------------------------------------------------------------------------------
// Recorded refusals

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RefusalEntry {
    policy_sha256: String,
    code: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RefusalFile {
    schema: String,
    entries: Vec<RefusalEntry>,
}

fn refusals_invalid(detail: &str) -> String {
    format!(
        "{CODE_REFUSALS_INVALID}: the record of refused policies is damaged ({detail}). Run a passing \
         `maos policy approve`, which rewrites it. Removing `operator-policy/refused.json` from the MAOS home forgets \
         every refusal: with no approved snapshot, a refused configured file is then served as policy_unapproved"
    )
}

/// The refusals recorded in `dir`.
fn load_refusals(dir: &Path) -> Result<Vec<RefusalEntry>, String> {
    let bytes = match read_trusted(&dir.join(REFUSALS_FILE), 64 * 1024, Trust::Served) {
        Err(FileFault::Unreadable(std::io::ErrorKind::NotFound)) => return Ok(Vec::new()),
        Err(FileFault::Unreadable(kind)) => {
            return Err(refusals_invalid(&format!("unreadable: {kind}")))
        }
        Err(FileFault::Unprotected(why)) => return Err(refusals_invalid(why)),
        Ok(bytes) => bytes,
    };
    let file: RefusalFile = serde_json::from_slice(&bytes)
        .map_err(|_| refusals_invalid("not a record of this schema"))?;
    if file.schema != REFUSALS_SCHEMA {
        return Err(refusals_invalid("the schema is not known"));
    }
    Ok(file.entries)
}

fn store_refusals(dir: &Path, entries: Vec<RefusalEntry>) -> Result<(), Refusal> {
    let file = RefusalFile {
        schema: REFUSALS_SCHEMA.to_owned(),
        entries,
    };
    let encoded = serde_json::to_vec(&file)
        .map_err(|_| write_failed("the record of refused policies cannot be encoded"))?;
    write_small(dir, REFUSALS_FILE, &encoded)
}

/// Record that the analysis judged the policy `digest` with `code` (the newest [`MAX_REFUSALS`] are
/// kept). An unreadable earlier record is replaced: a fresh one is no weaker than a damaged one.
fn record_refusal(dir: &Path, digest: &str, code: &str) -> Result<(), Refusal> {
    // A damaged record blocks a boot with no snapshot; rewriting it with this entry alone would
    // lift that block and forget every earlier refusal.
    let mut entries = load_refusals(dir).map_err(write_failed)?;
    entries.retain(|entry| entry.policy_sha256 != digest);
    entries.push(RefusalEntry {
        policy_sha256: digest.to_owned(),
        code: code.to_owned(),
    });
    if entries.len() > MAX_REFUSALS {
        let excess = entries.len() - MAX_REFUSALS;
        entries.drain(..excess);
    }
    store_refusals(dir, entries)
}

/// Forget a refusal of `digest`: it was analysed again and passed.
fn clear_refusal(dir: &Path, digest: &str) -> Result<(), Refusal> {
    // A damaged record is rewritten (empty): a passing approval is the way back from it.
    let Ok(mut entries) = load_refusals(dir) else {
        return store_refusals(dir, Vec::new());
    };
    let before = entries.len();
    entries.retain(|entry| entry.policy_sha256 != digest);
    if entries.len() == before {
        return Ok(());
    }
    store_refusals(dir, entries)
}

// ---------------------------------------------------------------------------------------------
// Approval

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
    /// The matrix digest of the snapshot this one replaced, if there was a readable one.
    pub previous_matrix_sha256: Option<String>,
    pub analyser_version: String,
    pub analyser_path: String,
    pub analyser_sha256: String,
    /// Steps after the snapshot was replaced that failed; the snapshot is active regardless.
    pub warnings: Vec<String>,
}

/// What `maos policy approve` is given.
#[derive(Debug, Clone, Copy)]
pub struct ApproveInputs<'a> {
    pub home: &'a Path,
    pub policy: &'a Path,
    pub matrix: &'a Path,
    pub analyser: &'a Analyser,
    /// `--accept-matrix-change <sha256>`: required when the matrix differs from the approved one,
    /// and must equal the digest of the matrix given.
    pub accept_matrix_change: Option<&'a str>,
}

fn read_input(
    path: &Path,
    what: &str,
    missing_code: &str,
    missing_exit: i32,
) -> Result<Vec<u8>, Refusal> {
    read_trusted(path, MAX_POLICY_BYTES, Trust::Caller).map_err(|fault| match fault {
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
/// snapshot. A refusal records no snapshot and leaves the previous one as it was; a refusal that
/// judged the policy is recorded by its digest. `stage_hook` is called at each [`Stage`];
/// returning `false` stops the approval there as a kill would (production passes a hook that
/// always returns `true`).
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
    let policy_sha256 = sha256_hex(policy_text.as_bytes());
    let matrix_sha256 = sha256_hex(matrix_text.as_bytes());

    let dir = snapshot_dir(inputs.home);
    ensure_private_dir(&dir)?;
    let _lock = lock_dir(&dir)?;
    let (previous, unreadable) = match load_snapshot(&dir) {
        Ok(None) if std::fs::symlink_metadata(dir.join(ADOPTED_FILE)).is_ok() => {
            (None, Some("its approved snapshot is missing".to_owned()))
        }
        Ok(previous) => (previous, None),
        Err(message) => (None, Some(message)),
    };
    let previous_matrix = previous.as_ref().map(|p| p.matrix_sha256.clone());
    // An approved matrix that cannot be read cannot be compared: the new one is accepted by digest.
    if let Some(why) = unreadable {
        if inputs.accept_matrix_change != Some(matrix_sha256.as_str()) {
            return Err(Refusal::new(
                CODE_MATRIX_UNACCEPTED,
                30,
                format!(
                    "the approved matrix cannot be compared with this one ({why}); review it, then rerun \
                     with --accept-matrix-change {matrix_sha256}"
                ),
            ));
        }
    }

    // The matrix is what the analysis is measured against: a changed one is read and accepted by
    // its digest before it can widen anything.
    if let Some(approved) = &previous_matrix {
        if !approved.eq_ignore_ascii_case(&matrix_sha256)
            && inputs.accept_matrix_change != Some(matrix_sha256.as_str())
        {
            return Err(Refusal::new(
                CODE_MATRIX_UNACCEPTED,
                30,
                format!(
                    "the matrix differs from the approved one (approved sha256 {approved}, given sha256 \
                     {matrix_sha256}); review it, then rerun with --accept-matrix-change {matrix_sha256}"
                ),
            ));
        }
    }

    let analysed = match analyse(
        inputs.analyser,
        policy_text.as_bytes(),
        matrix_text.as_bytes(),
    ) {
        Ok(analysed) => analysed,
        Err(mut refusal) => {
            if refusal.judged_the_policy() {
                match record_refusal(&dir, &policy_sha256, refusal.code()) {
                    Ok(()) => {
                        let consequence = if previous.is_some() {
                            "the Host keeps serving the approved snapshot and reports this file as policy_rejected at boot"
                        } else {
                            "no policy is approved yet, so a restarted Host will not serve this file: every door command is operator_unavailable until another file is approved, or this one after the matrix or the analyser changed"
                        };
                        refusal.detail = format!("{}; recorded: {consequence}", refusal.detail);
                    }
                    Err(error) => {
                        refusal.detail = format!(
                            "{}; the refusal could not be recorded ({})",
                            refusal.detail, error.detail
                        );
                    }
                }
            }
            return Err(refusal);
        }
    };
    if !stage_hook(Stage::Analysed) {
        return Err(interrupted());
    }

    let snapshot = Snapshot {
        schema: SNAPSHOT_SCHEMA.to_owned(),
        policy_sha256,
        policy_text,
        matrix_sha256,
        matrix_text,
        analyser_version: analysed.analyser_version,
        analyser_path: analysed.analyser_path,
        analyser_sha256: analysed.analyser_sha256,
    };
    append_audit_row(&dir, "approving", &snapshot, previous_matrix.as_deref())?;
    replace_snapshot(&dir, &snapshot, stage_hook)?;
    // The snapshot is active from here on: what fails below is reported, never turned into a failure.
    let mut warnings = Vec::new();
    if let Err(error) = clear_refusal(&dir, &snapshot.policy_sha256) {
        warnings.push(format!(
            "the record of refused policies was not cleared ({})",
            error.detail
        ));
    }
    if let Err(error) = write_small(&dir, ADOPTED_FILE, b"adopted\n") {
        warnings.push(format!(
            "the adopted marker was not written ({}); rerun approve to write it",
            error.detail
        ));
    }
    if let Err(error) = append_audit_row(&dir, "approved", &snapshot, previous_matrix.as_deref()) {
        warnings.push(format!(
            "the closing approval row was not written ({})",
            error.detail
        ));
    }
    Ok(Approved {
        policy_sha256: snapshot.policy_sha256,
        matrix_sha256: snapshot.matrix_sha256,
        previous_matrix_sha256: previous_matrix,
        analyser_version: snapshot.analyser_version,
        analyser_path: snapshot.analyser_path,
        analyser_sha256: snapshot.analyser_sha256,
        warnings,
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
        .map_err(|error| write_failed(format!("the approval lock: {}", error.kind())))?;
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

/// One metadata row per step of an approval (`approving` before the snapshot is replaced,
/// `approved` after it was), naming who ran it, both matrix digests and the analyser, and never any
/// policy or matrix text. The `approving` row is durable before the snapshot is replaced: an
/// approval that cannot be audited does not activate.
fn append_audit_row(
    dir: &Path,
    event: &str,
    snapshot: &Snapshot,
    previous_matrix: Option<&str>,
) -> Result<(), Refusal> {
    let failed = |error: std::io::Error| {
        Refusal::new(
            CODE_AUDIT_FAILED,
            27,
            format!("the {event} row: {}", error.kind()),
        )
    };
    let at_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let uid = euid();
    let row = serde_json::json!({
        "event": format!("operator_policy_{event}"),
        "at_unix": at_unix,
        "uid": uid,
        "user": user_name(uid),
        "policy_sha256": snapshot.policy_sha256,
        "matrix_sha256": snapshot.matrix_sha256,
        "previous_matrix_sha256": previous_matrix,
        "matrix_changed": previous_matrix != Some(snapshot.matrix_sha256.as_str()),
        "analyser_path": snapshot.analyser_path,
        "analyser_sha256": snapshot.analyser_sha256,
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

/// Remove every temp file a killed approval left behind (the caller holds the approval lock).
fn sweep_temps(dir: &Path) {
    let prefix = format!("{SNAPSHOT_FILE}.tmp-");
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// Temp file, `fsync`, a read-back of the temp file through the boot's own checks, atomic rename,
/// directory `fsync`: the previous snapshot is whole until the rename, the new one is whole after
/// it, and a snapshot boot would refuse is never renamed into place.
fn replace_snapshot(
    dir: &Path,
    snapshot: &Snapshot,
    stage_hook: &mut dyn FnMut(Stage) -> bool,
) -> Result<(), Refusal> {
    let failed = |error: std::io::Error| write_failed(format!("the snapshot: {}", error.kind()));
    let encoded = serde_json::to_vec_pretty(snapshot)
        .map_err(|_| write_failed("the snapshot cannot be encoded"))?;
    if encoded.len() as u64 > MAX_SNAPSHOT_BYTES {
        return Err(write_failed(
            "the snapshot would be larger than the Host reads: shorten the policy or the matrix",
        ));
    }
    sweep_temps(dir);
    let temp = dir.join(format!("{SNAPSHOT_FILE}.tmp-{}", std::process::id()));
    let written = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        file.write_all(&encoded)?;
        file.sync_all()
    })();
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(failed(error));
    }
    let verified = read_trusted(&temp, MAX_SNAPSHOT_BYTES, Trust::Served)
        .map_err(|_| "the new snapshot cannot be read back".to_owned())
        .and_then(|bytes| {
            parse_snapshot(&bytes)
                .map_err(|_| "the new snapshot does not pass the boot's checks".to_owned())
        })
        .and_then(|read| {
            if read == *snapshot {
                Ok(())
            } else {
                Err("the new snapshot differs from what was approved".to_owned())
            }
        });
    if let Err(why) = verified {
        let _ = std::fs::remove_file(&temp);
        return Err(write_failed(why));
    }
    if !stage_hook(Stage::TempWritten) {
        return Err(interrupted());
    }
    if let Err(error) = std::fs::rename(&temp, dir.join(SNAPSHOT_FILE)) {
        let _ = std::fs::remove_file(&temp);
        return Err(failed(error));
    }
    fsync_dir(dir).map_err(failed)
}

// ---------------------------------------------------------------------------------------------
// Boot

/// Which policy a boot serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicySource {
    /// No policy is served: every command is refused `operator_unavailable`.
    Unprovisioned,
    /// The approved snapshot.
    Snapshot,
    /// A configured file no snapshot has approved: today's behaviour, for a Host upgraded with one.
    UnapprovedFile,
}

impl PolicySource {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unprovisioned => "unprovisioned",
            Self::Snapshot => "snapshot",
            Self::UnapprovedFile => "unapproved_file",
        }
    }
}

/// A typed warning boot reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub code: String,
    pub detail: String,
}

impl Notice {
    fn new(code: &str, detail: String) -> Self {
        Self {
            code: code.to_owned(),
            detail,
        }
    }
}

/// What the served policy is, for the boot row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Served {
    pub policy_sha256: String,
    pub matrix_sha256: Option<String>,
    pub analyser_version: Option<String>,
}

/// What one boot decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootPolicy {
    /// The policy text to load; `None` leaves the Host unprovisioned.
    pub text: Option<String>,
    pub source: PolicySource,
    pub notices: Vec<Notice>,
    pub served: Option<Served>,
}

/// The one Transparency Log row of a boot: which source was served, and the digests and analyser
/// that approved it.
#[must_use]
pub fn boot_row(boot: &BootPolicy, candidate: Option<&Candidate>) -> serde_json::Value {
    serde_json::json!({
        "event": "operator_policy_boot",
        "source": boot.source.as_str(),
        "policy_sha256": boot.served.as_ref().map(|s| s.policy_sha256.as_str()),
        "matrix_sha256": boot.served.as_ref().and_then(|s| s.matrix_sha256.as_deref()),
        "analyser_version": boot.served.as_ref().and_then(|s| s.analyser_version.as_deref()),
        "notices": boot.notices.iter().map(|n| n.code.as_str()).collect::<Vec<_>>(),
        "candidate_sha256": candidate.map(Candidate::digest),
    })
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

/// A configured file that differs from the snapshot and whose digest has no recorded refusal: the
/// analysis of it is left to [`judge_candidate`], which a caller may run off its main path.
#[derive(Debug, Clone)]
pub struct Candidate {
    bytes: Vec<u8>,
    digest: String,
    matrix_text: String,
    snapshot_sha256: String,
    dir: PathBuf,
}

impl Candidate {
    /// The sha256 of the configured file this candidate is.
    #[must_use]
    pub fn digest(&self) -> &str {
        &self.digest
    }
}

/// The notice for one candidate, from one analysis against the snapshot's matrix.
#[must_use]
pub fn judge_candidate(analyser: &Analyser, candidate: &Candidate) -> Notice {
    match analyse(analyser, &candidate.bytes, candidate.matrix_text.as_bytes()) {
        Ok(_) => Notice::new(
            CODE_CHANGE_PENDING,
            format!(
                "the configured file {} passes analysis but is not approved; the approved snapshot {} \
                 stays active until `maos policy approve` records it",
                short(&candidate.digest),
                short(&candidate.snapshot_sha256)
            ),
        ),
        Err(refusal) if refusal.judged_the_policy() => {
            // Recorded, so the file stays refused if the approved snapshot is later removed.
            let unrecorded = lock_dir(&candidate.dir)
                .and_then(|_lock| {
                    record_refusal(&candidate.dir, &candidate.digest, refusal.code())
                })
                .err()
                .map(|error| format!("; the refusal could not be recorded ({})", error.detail))
                .unwrap_or_default();
            Notice::new(
                CODE_REJECTED,
                format!(
                    "the configured file {} was refused by analysis ({refusal}); the approved snapshot {} \
                     stays active{unrecorded}",
                    short(&candidate.digest),
                    short(&candidate.snapshot_sha256)
                ),
            )
        }
        // Nothing judged the policy: the analysis did not finish, and says why under its own code.
        Err(refusal) => Notice::new(
            refusal.code(),
            format!(
                "the configured file {} could not be analysed ({refusal}); the approved snapshot {} stays active",
                short(&candidate.digest),
                short(&candidate.snapshot_sha256)
            ),
        ),
    }
}

fn rejected_without_snapshot(digest: &str, code: &str) -> Notice {
    Notice::new(
        CODE_REJECTED,
        format!(
            "the configured operator policy {} was refused by analysis ({code}); no policy is active and \
             every door command is operator_unavailable. Ways back: run `maos policy approve --policy \
             <another file> --matrix <file>`, or approve this file again after the matrix or the \
             analyser changed",
            short(digest)
        ),
    )
}

/// Decide which policy this boot serves (see the module table), leaving the analysis of a new
/// candidate to the caller ([`judge_candidate`]).
///
/// # Errors
/// A typed message when boot must be refused: the snapshot or the record of refusals is invalid, a
/// policy was approved before and its snapshot is gone, or no snapshot exists and the configured
/// file cannot be read (as before this story).
pub fn resolve_boot_deferred(
    inputs: &BootInputs<'_>,
) -> Result<(BootPolicy, Option<Candidate>), String> {
    let dir = inputs.home.map(snapshot_dir);
    let (snapshot, refusals, adopted) = match &dir {
        Some(dir) => {
            // The marker before the snapshot: a first approval writes them in the other order, so
            // one that lands between these reads is not mistaken for a missing snapshot.
            let adopted = std::fs::symlink_metadata(dir.join(ADOPTED_FILE)).is_ok();
            let snapshot = load_snapshot(dir)?;
            let refusals = if check_dir(dir)? {
                load_refusals(dir)
            } else {
                Ok(Vec::new())
            };
            (snapshot, refusals, adopted)
        }
        None => (None, Ok(Vec::new()), false),
    };
    let configured = inputs.configured;
    let Some(snapshot) = snapshot else {
        if adopted {
            return Err(snapshot_invalid(
                "a policy was approved on this Host but its approved snapshot is missing",
            ));
        }
        let refusals = refusals?;
        let Some(path) = configured else {
            return Ok((
                BootPolicy {
                    text: None,
                    source: PolicySource::Unprovisioned,
                    notices: Vec::new(),
                    served: None,
                },
                None,
            ));
        };
        let text = read_configured(path)?;
        let digest = sha256_hex(text.as_bytes());
        if let Some(entry) = refusals.iter().find(|entry| entry.policy_sha256 == digest) {
            return Ok((
                BootPolicy {
                    text: None,
                    source: PolicySource::Unprovisioned,
                    notices: vec![rejected_without_snapshot(&digest, &entry.code)],
                    served: None,
                },
                None,
            ));
        }
        return Ok((
            BootPolicy {
                text: Some(text),
                source: PolicySource::UnapprovedFile,
                notices: vec![Notice::new(
                    CODE_UNAPPROVED,
                    format!(
                        "the configured operator policy {} has not been approved: no approved snapshot \
                         exists, and no analysis has refused it. It stays in use until `maos policy \
                         approve --policy <file> --matrix <file>` records an approved snapshot",
                        short(&digest)
                    ),
                )],
                served: Some(Served {
                    policy_sha256: digest,
                    matrix_sha256: None,
                    analyser_version: None,
                }),
            },
            None,
        ));
    };

    let mut notices = Vec::new();
    let refusals = match refusals {
        Ok(entries) => entries,
        Err(message) => {
            notices.push(Notice::new(CODE_REFUSALS_INVALID, message));
            Vec::new()
        }
    };
    let mut candidate = None;
    match configured {
        None => notices.push(Notice::new(
            CODE_NO_FILE,
            format!(
                "serving the approved snapshot {}; {POLICY_FILE_ENV} is not set, and unsetting it does \
                 not disable commands (to drop the approved policy, remove operator-policy/approved.json \
                 and operator-policy/adopted from the MAOS home)",
                short(&snapshot.policy_sha256)
            ),
        )),
        Some(path) => match read_configured(path) {
            Err(error) => notices.push(Notice::new(
                CODE_FILE_UNREADABLE,
                format!(
                    "the configured file cannot be read ({error}); the approved snapshot {} stays active",
                    short(&snapshot.policy_sha256)
                ),
            )),
            Ok(text) => {
                let digest = sha256_hex(text.as_bytes());
                if !digest.eq_ignore_ascii_case(&snapshot.policy_sha256) {
                    if let Some(entry) = refusals.iter().find(|entry| entry.policy_sha256 == digest) {
                        notices.push(Notice::new(
                            CODE_REJECTED,
                            format!(
                                "the configured file {} was refused by analysis ({}); the approved \
                                 snapshot {} stays active",
                                short(&digest),
                                entry.code,
                                short(&snapshot.policy_sha256)
                            ),
                        ));
                    } else {
                        candidate = Some(Candidate {
                            bytes: text.into_bytes(),
                            digest,
                            matrix_text: snapshot.matrix_text.clone(),
                            snapshot_sha256: snapshot.policy_sha256.clone(),
                            dir: dir.clone().unwrap_or_default(),
                        });
                    }
                }
            }
        },
    }
    let served = Served {
        policy_sha256: snapshot.policy_sha256.clone(),
        matrix_sha256: Some(snapshot.matrix_sha256.clone()),
        analyser_version: Some(snapshot.analyser_version.clone()),
    };
    Ok((
        BootPolicy {
            text: Some(snapshot.policy_text),
            source: PolicySource::Snapshot,
            notices,
            served: Some(served),
        },
        candidate,
    ))
}

/// [`resolve_boot_deferred`] and, for a candidate, its analysis in line.
///
/// # Errors
/// As [`resolve_boot_deferred`].
pub fn resolve_boot(inputs: &BootInputs<'_>) -> Result<BootPolicy, String> {
    let (mut boot, candidate) = resolve_boot_deferred(inputs)?;
    if let Some(candidate) = candidate {
        boot.notices
            .push(judge_candidate(inputs.analyser, &candidate));
    }
    Ok(boot)
}
