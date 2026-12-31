/// The `maos run` **worker-spawn surface** — `[cli_wrapper]` admission, the
/// host-grant allowlist, the enterprise-governed capability mint, and the real
/// subprocess bridge.
///
/// In the library, not `main.rs`, for the reason `worker_cli` moved in
/// j1-crosshost-2a (`lib.rs:18-25`) and `topology` moved in 1a (`lib.rs:27-30`):
/// **in-process item visibility**. `crates/maos-bin/tests/` cannot NAME a private
/// item of the binary crate, so a host-B proof could not make a typed
/// `WorkerCompletion` assertion or inject a port — it could only drive the whole
/// binary by subprocess (which `worker_completion_2a.rs:871` already does).
/// Subprocess coverage is not the gap; typed in-process coverage is.
///
/// This module is a RELOCATION, not a rewrite (j1-crosshost-2b AC1.1): every item
/// below is byte-identical to its `main.rs` original apart from visibility
/// (`fn` → `pub fn`) and crate-internal path rewrites (`maos_bin::` → `crate::`).
/// The `cohort-a2a-daemon` region deliberately did NOT move — two suites assert
/// its literal text inside `include_str!("../src/main.rs")` (Trap 9).
use std::sync::Arc;

use crate::{enterprise_identity, enterprise_pdp_runtime, worker_cli};
use maos_domain::invariants::i1::{CapabilityToken, IntentClass, Scope};
use maos_domain::ports::{scope_action_key, CollectiveDecision, PolicyVerdict};
use maos_kernel_core::api::CapabilityRegistryAdapter;
use maos_kernel_core::iac::transparency_log::{FrameFilter, FrameKind};

// Bound concurrent OCI runtime handshakes, not the number of running Workers.
#[cfg(feature = "network")]
const MAX_CONCURRENT_LAUNCHES: usize = 4;

#[cfg(feature = "network")]
struct LaunchGate {
    active: std::sync::Mutex<usize>,
    ready: std::sync::Condvar,
}

#[cfg(feature = "network")]
impl LaunchGate {
    const fn new() -> Self {
        Self {
            active: std::sync::Mutex::new(0),
            ready: std::sync::Condvar::new(),
        }
    }

    fn acquire(&self, stopped: impl Fn() -> bool) -> Option<LaunchPermit<'_>> {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if stopped() {
                return None;
            }
            if *active < MAX_CONCURRENT_LAUNCHES {
                *active += 1;
                return Some(LaunchPermit(self));
            }
            // Shutdown and unload are independent of this condition variable.
            active = self
                .ready
                .wait_timeout(active, std::time::Duration::from_millis(50))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

#[cfg(feature = "network")]
struct LaunchPermit<'a>(&'a LaunchGate);

#[cfg(feature = "network")]
impl Drop for LaunchPermit<'_> {
    fn drop(&mut self) {
        let mut active = self.0.active.lock().unwrap_or_else(|e| e.into_inner());
        *active -= 1;
        self.0.ready.notify_one();
    }
}

#[cfg(feature = "network")]
static LAUNCH_GATE: LaunchGate = LaunchGate::new();

/// A closed, non-sensitive classification for failures on the Worker run path.
#[cfg(feature = "network")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkerFailureReason {
    Admission,
    ImageTrust,
    Workspace,
    WorkspaceSnapshot,
    StateDirectory,
    BridgeSpawn,
    SpawnReport,
    /// Story 35.4 — refused `budget_absent`: no budget entry for this Worker's class name.
    BudgetAbsent,
    Other,
}

#[cfg(feature = "network")]
impl WorkerFailureReason {
    pub fn code(self) -> &'static str {
        match self {
            Self::Admission => "admission",
            Self::ImageTrust => "image_trust",
            Self::Workspace => "workspace",
            Self::WorkspaceSnapshot => "workspace_snapshot",
            Self::StateDirectory => "state_directory",
            Self::BridgeSpawn => "bridge_spawn",
            Self::SpawnReport => "spawn_report",
            Self::BudgetAbsent => crate::budget_gate::CODE_ABSENT,
            Self::Other => "other",
        }
    }

    pub fn from_error(error: &(dyn std::error::Error + 'static)) -> Self {
        error
            .downcast_ref::<ClassifiedWorkerError>()
            .map_or(Self::Other, |classified| classified.reason)
    }

    /// Only bridge errors have a diagnostic suitable for fleet output.
    pub fn detail_from_error<'a>(error: &'a (dyn std::error::Error + 'static)) -> Option<&'a str> {
        error
            .downcast_ref::<ClassifiedWorkerError>()?
            .public_detail
            .as_deref()
    }
}

#[cfg(feature = "network")]
#[derive(Debug)]
struct ClassifiedWorkerError {
    reason: WorkerFailureReason,
    detail: String,
    public_detail: Option<String>,
}

#[cfg(feature = "network")]
impl std::fmt::Display for ClassifiedWorkerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.detail)
    }
}

#[cfg(feature = "network")]
impl std::error::Error for ClassifiedWorkerError {}

#[cfg(feature = "network")]
fn classified(
    reason: WorkerFailureReason,
    detail: impl std::fmt::Display,
) -> ClassifiedWorkerError {
    ClassifiedWorkerError {
        reason,
        public_detail: None,
        detail: detail.to_string(),
    }
}

#[cfg(feature = "network")]
fn classified_bridge(
    error: maos_kernel_core::lifecycle::cli_wrapper::BridgeError,
) -> ClassifiedWorkerError {
    use maos_kernel_core::lifecycle::cli_wrapper::BridgeError;
    // This variant can wrap runtime stderr and paths. Publish only fixed
    // launch-stage prefixes, never any of the dynamic suffix.
    let public_detail = match &error {
        BridgeError::SandboxRefused(message) => {
            let cause = message.split_once(": ").map_or("", |(_, cause)| cause);
            const PREFIXES: &[&str] = &[
                "sandbox setup failed: T3 creation ownership unknown at create",
                "sandbox setup failed: T3 launch refused at create",
                "sandbox setup failed: T3 launch refused at init",
                "sandbox setup failed: T3 launch refused at start",
                "sandbox setup failed: T3 state directory refused",
                "sandbox setup failed: T3 launch cancelled before create",
                "T3 container runtime unavailable",
                "T3 registry manifest inspection failed",
                "T3 image SHA mismatch",
            ];
            match PREFIXES.iter().find(|prefix| cause.starts_with(**prefix)) {
                Some(prefix) => format!("SandboxRefused: {prefix}"),
                None => "SandboxRefused".to_string(),
            }
        }
        BridgeError::Spawn(_) => "Spawn".to_string(),
        BridgeError::ControlUnsupported(..) => "ControlUnsupported".to_string(),
        BridgeError::HeldComponent(_) => "HeldComponent".to_string(),
        BridgeError::WasmTransportUnsupported(_) => "WasmTransportUnsupported".to_string(),
        BridgeError::CapBindingMismatch => format!("CapBindingMismatch: {error}"),
        BridgeError::RespawnWithContextUnsupported => {
            format!("RespawnWithContextUnsupported: {error}")
        }
        // At spawn_and_bridge this is only a reader-thread creation OS error.
        BridgeError::Io(_) => format!("Io: {error}"),
        _ => "BridgeError".to_string(),
    };

    let public_detail: String = public_detail
        .split('\n')
        .next()
        .unwrap_or("")
        .chars()
        .filter(|ch| !ch.is_ascii_control())
        .take(240)
        .collect();
    ClassifiedWorkerError {
        reason: WorkerFailureReason::BridgeSpawn,
        detail: error.to_string(),
        public_detail: Some(public_detail),
    }
}

/// Map a finalized bridge result to the worker CLI's completion input.
///
/// The binding's lifecycle decision takes precedence over retained exit facts;
/// unavailable T3 facts never become a successful completion marker.
pub fn worker_exit_from_finalized_bridge(
    may_complete: bool,
    exit: &maos_kernel_core::lifecycle::cli_wrapper::runtime::BridgeExit,
) -> worker_cli::WorkerExit {
    if !may_complete {
        worker_cli::WorkerExit::Crashed
    } else if let Some((facts, _)) = exit.container.as_ref() {
        facts
            .completion_exit_code()
            .map(worker_cli::WorkerExit::Exited)
            .unwrap_or(worker_cli::WorkerExit::Crashed)
    } else {
        match exit.cause.exit_code() {
            Some(code) => worker_cli::WorkerExit::Exited(code),
            None => worker_cli::WorkerExit::Crashed,
        }
    }
}

#[cfg(feature = "network")]
/// Parsed `maos run` invocation. `None` (from [`parse_run_args`]) means no `run`
/// subcommand was given → preserve the existing `MAOS_ONE_SHOT` / Spirit-less
/// serving behavior.
#[cfg(feature = "network")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunArgs {
    pub manifest_path: String,
    /// `--live` → real Inference provider; absent → deterministic replay/stub.
    pub live: bool,
    /// `--once` → single `on_idle` pass + graceful drain (headless tests).
    pub once: bool,
    /// Story 18-4 (CR-2) — `--clock compressed:<n>d --acceptance <path>`: a
    /// compressed Butler scene, one `on_idle` per simulated day.
    pub scene: Option<SceneArgs>,
    /// Story 19-1 (AC1.2) — `--epic <file>`: the epic whose `### Story`
    /// sections are the loopback Workers' goals, one per host-bearing entry.
    pub epic: Option<String>,
    /// Story 26.1 (AC1) — `--parallel N`: at most N Workers live at once on the
    /// `--epic` path (default 1: the file-order serial run). Only sections the
    /// epic declares independent overlap; see `orchestrator::INDEPENDENT_MARKER`.
    pub parallel: usize,
}

/// The largest `--parallel` a run accepts.
pub const MAX_PARALLEL: usize = 256;

/// Story 18-4 (CR-2) — the compressed scene's clock and acceptance fixture.
#[cfg(feature = "network")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneArgs {
    pub clock: maos_spirit_sdk::clock::ClockSpec,
    pub acceptance: String,
}

#[cfg(feature = "network")]
const RUN_USAGE: &str = "<manifest> [--live] [--once] [--epic <file>] [--parallel <n>] \
     [--clock compressed:<n>d --acceptance <path>]";

#[cfg(feature = "network")]
/// Parse `run <manifest-path> [--live] [--once] [--epic <file>] [--clock <spec>
/// --acceptance <path>]` from the process args (the args AFTER the binary
/// name). Manual parsing — the binary has no clap dependency. Returns `None`
/// when the first arg is not `run` (the env-gated paths win). Story 18-4
/// (CR-2): the scene flags come as a pair, never with `--once` or `--live`.
/// Story 19-1 (AC1.2): `--epic` takes one value and never drives a scene.
/// Story 26.1: `--parallel <n>` (1..=[`MAX_PARALLEL`], once, only with `--epic`).
pub fn parse_run_args<I: IntoIterator<Item = String>>(args: I) -> Result<Option<RunArgs>, String> {
    let mut it = args.into_iter();
    if it.next().as_deref() != Some("run") {
        return Ok(None);
    }
    let mut manifest_path: Option<String> = None;
    let (mut live, mut once) = (false, false);
    let (mut clock, mut acceptance): (Option<String>, Option<String>) = (None, None);
    let mut epic: Option<String> = None;
    let mut parallel: Option<usize> = None;
    while let Some(a) = it.next() {
        match a.as_str() {
            "--live" => live = true,
            "--once" => once = true,
            "--epic" => {
                let value = it.next().filter(|v| !v.starts_with("--")).ok_or_else(|| {
                    format!("maos run: --epic needs a file — expected: {RUN_USAGE}")
                })?;
                if epic.replace(value).is_some() {
                    return Err("maos run: --epic is given twice; one epic per run".into());
                }
            }
            "--parallel" => {
                let value = it.next().filter(|v| !v.starts_with("--")).ok_or_else(|| {
                    format!("maos run: --parallel needs a count — expected: {RUN_USAGE}")
                })?;
                let count = value
                    .parse::<usize>()
                    .ok()
                    .filter(|count| (1..=MAX_PARALLEL).contains(count))
                    .ok_or_else(|| {
                        format!(
                            "maos run: --parallel takes a whole number from 1 to {MAX_PARALLEL}"
                        )
                    })?;
                if parallel.replace(count).is_some() {
                    return Err("maos run: --parallel is given twice; one count per run".into());
                }
            }
            "--clock" | "--acceptance" => {
                let value = it.next().ok_or_else(|| {
                    format!("maos run: {a} needs a value — expected: {RUN_USAGE}")
                })?;
                *(if a == "--clock" {
                    &mut clock
                } else {
                    &mut acceptance
                }) = Some(value);
            }
            other if !other.starts_with("--") && manifest_path.is_none() => {
                manifest_path = Some(other.to_string());
            }
            other => {
                return Err(format!(
                    "maos run: unknown argument '{other}' — expected: {RUN_USAGE}"
                ));
            }
        }
    }
    if parallel.is_some() && epic.is_none() {
        return Err(
            "maos run: --parallel bounds the Workers an --epic dispatches; pass --epic <file>"
                .into(),
        );
    }
    if epic.is_some() && (clock.is_some() || acceptance.is_some()) {
        return Err(
            "maos run: --epic dispatches a topology's Workers; it cannot be combined with \
             --clock/--acceptance (a Butler scene)"
                .into(),
        );
    }
    let scene = match (clock, acceptance) {
        (None, None) => None,
        (Some(_), None) => return Err("maos run: --clock requires --acceptance <path>".into()),
        (None, Some(_)) => return Err("maos run: --acceptance requires --clock <spec>".into()),
        (Some(_), Some(_)) if once => {
            return Err(
                "maos run: --clock/--acceptance run a scene; they cannot be combined with --once"
                    .into(),
            )
        }
        (Some(_), Some(_)) if live => return Err(
            "maos run: --clock/--acceptance replay a scene; they cannot be combined with --live"
                .into(),
        ),
        (Some(clock), Some(acceptance)) => Some(SceneArgs {
            clock: maos_spirit_sdk::clock::ClockSpec::parse(&clock)
                .map_err(|e| format!("maos run: --clock: {e}"))?,
            acceptance,
        }),
    };
    match manifest_path {
        Some(manifest_path) => Ok(Some(RunArgs {
            manifest_path,
            live,
            once,
            scene,
            epic,
            parallel: parallel.unwrap_or(1),
        })),
        None => Err(format!(
            "maos run: missing manifest path — expected: maos run {RUN_USAGE}"
        )),
    }
}

/// Story 8.12 — map a `[sandbox] tier = "T3"` string to the operational tier.
#[cfg(feature = "network")]
pub fn parse_sandbox_tier(s: &str) -> Result<maos_domain::invariants::i9::SandboxTier, String> {
    use maos_domain::invariants::i9::SandboxTier;
    match s.trim().to_ascii_uppercase().as_str() {
        "T0" => Ok(SandboxTier::T0),
        "T1" => Ok(SandboxTier::T1),
        "T2" => Ok(SandboxTier::T2),
        "T3" => Ok(SandboxTier::T3),
        "T4" => Ok(SandboxTier::T4),
        other => Err(format!("maos run: unknown sandbox tier '{other}'")),
    }
}

/// Story 8.12 — resolve a CliWrapper `command` to a runnable path. The fixture
/// binaries are built in the daemon's Cargo target directory; integration tests
/// run from `target/debug/deps/`, so the target directory parent is checked too.
#[cfg(feature = "network")]
pub fn resolve_cli_binary(command: &str) -> Result<String, String> {
    let p = std::path::Path::new(command);
    if p.is_absolute() {
        return if p.exists() {
            Ok(command.to_string())
        } else {
            Err(format!(
                "maos run: cli_wrapper command not found at absolute path '{command}'"
            ))
        };
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let cand = dir.join(command);
            if cand.is_file() {
                return Ok(cand.to_string_lossy().into_owned());
            }
            if let Some(up) = dir.parent() {
                let cand2 = up.join(command);
                if cand2.is_file() {
                    return Ok(cand2.to_string_lossy().into_owned());
                }
            }
        }
    }
    if let Some(pathv) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&pathv) {
            let c = d.join(command);
            if c.is_file() {
                return Ok(c.to_string_lossy().into_owned());
            }
        }
    }
    Err(format!(
        "maos run: cli_wrapper command '{command}' not found (checked daemon-sibling, deps/ parent, and $PATH)"
    ))
}

/// The built-in HOST grant for the hermetic fixture Worker.
#[cfg(feature = "network")]
pub fn builtin_fixture_grant() -> maos_domain::host_grant::HostGrant {
    maos_domain::host_grant::HostGrant {
        attested_image: "worker-cli-fixture".to_string(),
        signing_key_id: "MAOS Project".to_string(),
        permitted_tier: maos_domain::invariants::i9::SandboxTier::T3,
        permitted_egress_destinations: vec![],
    }
}

/// The probe receives the same T3 admission authority with no host-granted
/// egress permission.
#[cfg(feature = "network")]
pub fn builtin_probe_grant() -> maos_domain::host_grant::HostGrant {
    maos_domain::host_grant::HostGrant {
        attested_image: worker_cli::PROBE_CLI_NAME.to_string(),
        signing_key_id: "MAOS Project".to_string(),
        permitted_tier: maos_domain::invariants::i9::SandboxTier::T3,
        permitted_egress_destinations: vec![],
    }
}

/// Parse an operator `MAOS_HOST_GRANTS` TOML file into host grants. Schema:
/// ```toml
/// [[grant]]
/// attested_image = "codex"
/// signing_key_id = "OpenAI"
/// permitted_tier = "T3"
/// permitted_egress_destinations = ["api.openai.com"]
/// ```
/// A grant missing a required field is an ERROR — never a silent admit.
#[cfg(feature = "network")]
pub fn parse_host_grants_toml(
    text: &str,
) -> Result<Vec<maos_domain::host_grant::HostGrant>, String> {
    let root: toml::Value = toml::from_str(text).map_err(|e| {
        // A fixed reason and a position only: the parser's own text quotes the offending source
        // line, which may be a credential-valued value.
        match e.span() {
            Some(span) => {
                let before = &text.as_bytes()[..span.start.min(text.len())];
                let line = before.iter().filter(|&&b| b == b'\n').count() + 1;
                let column = before.iter().rev().take_while(|&&b| b != b'\n').count() + 1;
                format!("toml parse failed at line {line}, column {column}")
            }
            None => "toml parse failed".to_owned(),
        }
    })?;
    let Some(arr) = root.get("grant").and_then(|g| g.as_array()) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::with_capacity(arr.len());
    for (i, g) in arr.iter().enumerate() {
        let attested_image = g
            .get("attested_image")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("grant[{i}]: missing attested_image"))?
            .to_string();
        let signing_key_id = g
            .get("signing_key_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("grant[{i}]: missing signing_key_id"))?
            .to_string();
        let permitted_tier = match g.get("permitted_tier").and_then(|v| v.as_str()) {
            // The location only: the refused value may be anything the operator typed.
            Some(s) => parse_sandbox_tier(s)
                .map_err(|_| format!("grant[{i}].permitted_tier: not a sandbox tier"))?,
            None => maos_domain::invariants::i9::SandboxTier::T3,
        };
        let mut permitted_egress_destinations = Vec::new();
        if let Some(value) = g.get("permitted_egress_destinations") {
            let entries = value.as_array().ok_or_else(|| {
                format!("grant[{i}].permitted_egress_destinations: expected an array")
            })?;
            for (j, entry) in entries.iter().enumerate() {
                let field = format!("grant[{i}].permitted_egress_destinations[{j}]");
                let value = entry
                    .as_str()
                    .ok_or_else(|| format!("{field}: expected a string"))?;
                permitted_egress_destinations.push(
                    maos_domain::host_grant::EgressDestination::parse_granted(value)
                        .map_err(|error| format!("{field}: {error}"))?,
                );
            }
        }
        out.push(maos_domain::host_grant::HostGrant {
            attested_image,
            signing_key_id,
            permitted_tier,
            permitted_egress_destinations,
        });
    }
    Ok(out)
}

/// Load the HOST-MANAGED grant allowlist (replaces the v0.9 self-grant). Built-in
/// grants cover only the hermetic fixture and its security probe; the operator
/// adds real agent-CLI grants (codex/claude + egress) via `MAOS_HOST_GRANTS`.
/// A manifest whose (image, author) matches no grant fails CLOSED at
/// `resolve_cli_wrapper_tier` — never self-granted.
///
/// **Disposition of the unreadable/unparseable branch, stated rather than
/// inherited (j1-crosshost-2a AC2.4).** A `MAOS_HOST_GRANTS` file that cannot be
/// read or parsed does NOT abort the run: it warns and continues with built-in
/// grants only. The result is safe: real agent CLIs then fail closed at
/// `resolve_cli_wrapper_tier`. It remains a warning because tightening it to a
/// hard refusal changes the failure mode of every hermetic run that happens to
/// have a stale variable exported.
#[cfg(feature = "network")]
pub fn load_host_grant_allowlist() -> maos_domain::host_grant::StaticHostGrantAllowlist {
    read_host_grants().0
}

/// The cap on the host-grant file: a larger file is refused (typed, fail closed to the built-in
/// grants), never read whole into memory.
#[cfg(feature = "network")]
const MAX_GRANTS_FILE: u64 = 1024 * 1024;

#[cfg(feature = "network")]
fn read_bounded_grants(path: &std::path::Path) -> std::io::Result<String> {
    use std::io::Read as _;
    let mut text = String::new();
    std::fs::File::open(path)?
        .take(MAX_GRANTS_FILE + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > MAX_GRANTS_FILE {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "larger than the 1 MiB cap",
        ));
    }
    Ok(text)
}

/// A `MAOS_HOST_GRANTS` file that could not be used: what failed, the path, and why.
#[cfg(feature = "network")]
#[derive(Debug)]
pub struct GrantsProblem {
    /// `parse error` or `unreadable`.
    pub what: &'static str,
    pub display: String,
    pub detail: String,
}

/// The grants and the exact text they were parsed from (`Some` only when it parsed), from ONE read
/// of `MAOS_HOST_GRANTS`; the built-in grants when the variable is unset.
///
/// # Errors
/// The file is unreadable, over the cap or does not parse.
#[cfg(feature = "network")]
pub fn try_read_host_grants() -> Result<
    (
        maos_domain::host_grant::StaticHostGrantAllowlist,
        Option<String>,
    ),
    GrantsProblem,
> {
    let mut grants = vec![builtin_fixture_grant(), builtin_probe_grant()];
    let mut parsed_text = None;
    if let Some(path) = std::env::var_os("MAOS_HOST_GRANTS") {
        let display = std::path::Path::new(&path).display().to_string();
        let text = read_bounded_grants(std::path::Path::new(&path)).map_err(|e| GrantsProblem {
            what: "unreadable",
            display: display.clone(),
            detail: e.to_string(),
        })?;
        let mut extra = parse_host_grants_toml(&text).map_err(|detail| GrantsProblem {
            what: "parse error",
            display,
            detail,
        })?;
        grants.append(&mut extra);
        parsed_text = Some(text);
    }
    Ok((
        maos_domain::host_grant::StaticHostGrantAllowlist::new(grants),
        parsed_text,
    ))
}

/// The grants and the exact text they were parsed from (`Some` only when it parsed), from ONE read
/// of `MAOS_HOST_GRANTS`: a model binding is taken from the same bytes as its grant.
#[cfg(feature = "network")]
pub fn read_host_grants() -> (
    maos_domain::host_grant::StaticHostGrantAllowlist,
    Option<String>,
) {
    try_read_host_grants().unwrap_or_else(|problem| {
        eprintln!(
            "maos run: MAOS_HOST_GRANTS {} ({}): {}; \
             using built-in grants only (real agent CLIs will fail closed)",
            problem.what, problem.display, problem.detail
        );
        (
            maos_domain::host_grant::StaticHostGrantAllowlist::new(vec![
                builtin_fixture_grant(),
                builtin_probe_grant(),
            ]),
            None,
        )
    })
}

/// The provider/model bindings of the admitted grant, from `grants_text` (the text the grants were
/// parsed from: one read, never reopened). A binding applies only when the grant exists in the
/// allowlist AND the VERIFIED launch (the resolved binary's adapter, `verified_cli`) is the grant's
/// attested image and exactly one grant names that command: a manifest naming another command or
/// publisher cannot borrow a rate. The
/// request, reply, Worker environment and manifest body never reach it.
#[cfg(all(feature = "network", unix))]
pub fn bound_models(
    allowlist: &maos_domain::host_grant::StaticHostGrantAllowlist,
    grants_text: Option<&str>,
    attested_image: &str,
    signing_key_id: &str,
    verified_cli: &str,
) -> Vec<(crate::egress_usage::ProviderKind, String)> {
    use maos_domain::host_grant::HostGrantAllowlist as _;
    // Pricing needs a verified publisher identity, which is not reachable outside the kernel. So a
    // rate is bound only when exactly ONE grant (built-in or operator) names the resolved command:
    // with two or more candidates the manifest's author would select the grant and its model, and
    // the row stays unpriced.
    let candidates = [builtin_fixture_grant(), builtin_probe_grant()]
        .into_iter()
        .chain(
            grants_text
                .and_then(|text| parse_host_grants_toml(text).ok())
                .unwrap_or_default(),
        )
        .filter(|grant| grant.attested_image == verified_cli)
        .count();
    allowlist
        .lookup(attested_image, signing_key_id)
        .filter(|_| verified_cli == attested_image && candidates == 1)
        .zip(grants_text)
        .map(|(_, text)| {
            crate::egress_usage::ModelBindings::parse_or_unbound(text)
                .resolve(attested_image, signing_key_id)
        })
        .unwrap_or_default()
}

/// The providers a budgeted Worker can reach whose model its grant does not bind: every call to
/// one is refused `budget_model_unbound` (Story 35.5). Empty for an unbudgeted Worker.
#[cfg(all(feature = "network", unix))]
pub fn unbound_providers(
    subject: Option<&str>,
    requested: &[maos_domain::host_grant::EgressDestination],
    granted: &[maos_domain::host_grant::EgressDestination],
    models: &[(crate::egress_usage::ProviderKind, String)],
) -> Vec<&'static str> {
    if subject.is_none() {
        return Vec::new();
    }
    crate::egress_usage::default_providers()
        .into_iter()
        .filter(|(destination, _)| requested.contains(destination) && granted.contains(destination))
        .filter(|(_, kind)| !models.iter().any(|(bound, _)| bound == kind))
        .map(|(_, kind)| kind.name())
        .collect()
}

/// The `[cli_wrapper]` section of a Worker manifest with its schema version and, for a schema-2
/// Worker, its `(class_name, version)` identity taken out (the strict config parse needs both
/// gone). One function for launch and for the upgrade report.
///
/// # Errors
/// A message without the `maos run:` prefix.
#[cfg(feature = "network")]
pub fn take_worker_section(
    manifest_root: &toml::Value,
) -> Result<(toml::Value, Option<(String, String)>), String> {
    use maos_kernel_core::security::manifest::CliWrapperConfig;
    let mut section = manifest_root
        .get("cli_wrapper")
        .ok_or("missing [cli_wrapper] section")?
        .clone();
    let schema = CliWrapperConfig::take_schema_version(&mut section).map_err(|e| e.to_string())?;
    // D-LRQC-04 A: the schema-2 Worker identity a CRL can name (removed before the strict parse).
    let identity =
        CliWrapperConfig::take_worker_identity(&mut section, schema).map_err(|e| e.to_string())?;
    // Story 38.1 — a schema-3 ACP declaration is checked here and not yet launched: its command is inside an image
    // and is never run from the Host's PATH.
    if maos_manifest::AcpSection::take(&mut section, schema)
        .map_err(|e| e.to_string())?
        .is_some()
    {
        return Err(
            "[cli_wrapper] protocol = \"acp\": this Host cannot launch a foreign agent yet"
                .to_owned(),
        );
    }
    Ok((section, identity))
}

/// The strict `[cli_wrapper]` parse of a section [`take_worker_section`] returned.
///
/// # Errors
/// A message without the `maos run:` prefix.
#[cfg(feature = "network")]
pub fn parse_worker_config(
    section: &toml::Value,
) -> Result<maos_kernel_core::security::manifest::CliWrapperConfig, String> {
    let text = toml::to_string(section).map_err(|e| format!("serialize [cli_wrapper]: {e}"))?;
    maos_kernel_core::security::manifest::CliWrapperConfig::from_toml_str(&text)
        .map_err(|e| format!("[cli_wrapper] parse: {e}"))
}

/// The signing-key identity a host grant is keyed by: the manifest's `author.name` (a manifest
/// supplies only the request; the allowlist is host-managed).
#[cfg(feature = "network")]
#[must_use]
pub fn grant_signing_key(manifest_root: &toml::Value) -> String {
    manifest_root
        .get("author")
        .and_then(|a| a.get("name"))
        .and_then(|n| n.as_str())
        .unwrap_or("unknown")
        .to_string()
}

/// What a Worker manifest gets from the Host's grants: the subject it is budgeted under, the
/// providers it asks for and is granted, and the models its grant binds.
#[cfg(all(feature = "network", unix))]
#[derive(Debug)]
pub struct WorkerView {
    /// The schema-2 class name; `None` for a schema-1 Worker (no identity, never budgeted).
    pub subject: Option<String>,
    pub requested: Vec<maos_domain::host_grant::EgressDestination>,
    pub granted: Vec<maos_domain::host_grant::EgressDestination>,
    pub models: Vec<(crate::egress_usage::ProviderKind, String)>,
}

/// Why a Worker manifest cannot be launched, as a fixed reason: never a parser's own text, which
/// can quote a value from the manifest.
#[cfg(all(feature = "network", unix))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerProblem {
    /// No `[cli_wrapper]` section, or its schema version or identity is refused.
    Section,
    /// The strict `[cli_wrapper]` parse refuses it.
    Config,
    /// The command resolves to no executable.
    CommandNotFound,
    /// The command is not a supported worker CLI.
    Unsupported,
}

#[cfg(all(feature = "network", unix))]
impl std::fmt::Display for WorkerProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Section => "its [cli_wrapper] section or schema version is refused",
            Self::Config => "its [cli_wrapper] section does not parse",
            Self::CommandNotFound => "its command resolves to no executable",
            Self::Unsupported => "its command is not a supported worker CLI",
        })
    }
}

/// The view launch builds of a Worker manifest (identity, grant lookup, CLI resolution,
/// [`bound_models`]), without starting anything: the upgrade report's reader of Worker price rows
/// (story 35.8, D-35.8-07 A).
///
/// # Errors
/// The manifest does not parse, or its command cannot be resolved to a supported worker CLI.
#[cfg(all(feature = "network", unix))]
pub fn worker_view(
    manifest_root: &toml::Value,
    allowlist: &maos_domain::host_grant::StaticHostGrantAllowlist,
    grants_text: Option<&str>,
) -> Result<WorkerView, WorkerProblem> {
    use maos_domain::host_grant::HostGrantAllowlist as _;
    let (section, identity) =
        take_worker_section(manifest_root).map_err(|_| WorkerProblem::Section)?;
    let config = parse_worker_config(&section).map_err(|_| WorkerProblem::Config)?;
    let attested_image = config.command.clone();
    let signing_key_id = grant_signing_key(manifest_root);
    let granted = allowlist
        .lookup(&attested_image, &signing_key_id)
        .map(|g| g.permitted_egress_destinations.clone())
        .unwrap_or_default();
    let resolved =
        resolve_cli_binary(&config.command).map_err(|_| WorkerProblem::CommandNotFound)?;
    let worker_cli = worker_cli::select_worker_cli(&resolved).ok_or(WorkerProblem::Unsupported)?;
    let models = bound_models(
        allowlist,
        grants_text,
        &attested_image,
        &signing_key_id,
        worker_cli.name(),
    );
    Ok(WorkerView {
        subject: identity.map(|(name, _)| name),
        requested: config.egress.clone(),
        granted,
        models,
    })
}

/// One stderr line per such provider (Story 35.5, Question 5 B): no row, no code, no Host key.
#[cfg(all(feature = "network", unix))]
fn warn_unbound_models(
    subject: Option<&str>,
    requested: &[maos_domain::host_grant::EgressDestination],
    granted: &[maos_domain::host_grant::EgressDestination],
    models: &[(crate::egress_usage::ProviderKind, String)],
) {
    for provider in unbound_providers(subject, requested, granted, models) {
        eprintln!(
            "maos: warn: Worker class '{}' has a budget but its grant binds no model for {provider}: \
             every {provider} call will be refused (budget_model_unbound); bind one in [grant.egress_models]",
            subject.unwrap_or_default()
        );
    }
}

#[cfg(feature = "network")]
fn principal_attributes_for_pdp(
    principal: &maos_domain::ports::AuthenticatedPrincipal,
) -> std::collections::HashMap<String, String> {
    let mut attrs = principal.attributes.clone();
    attrs
        .entry("sub".to_string())
        .or_insert_with(|| principal.subject.clone());
    attrs
        .entry("iss".to_string())
        .or_insert_with(|| principal.issuer.clone());
    attrs
        .entry("aud".to_string())
        .or_insert_with(|| principal.audience.clone());
    attrs
}

/// §A6 review P16 (decision D1, ratified 2026-08-17) — WHY the governed mint
/// failed. The remote-requested (host B) spawn path must distinguish a
/// GOVERNANCE DENIAL (PDP refused, or SSO configured-but-absent) from the
/// kernel-policy grant simply not existing yet (`proc.exec` is Epic 9 surface;
/// the AC5 host grant is the ratified stronger authority there). A denial is a
/// REFUSAL on the receiving path; a missing kernel policy grant is 2a's FORK B
/// loud-proceed on both paths.
#[cfg(feature = "network")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GovernedMintError {
    /// `MAOS_SSO_ASSERTION` absent while SSO is configured.
    SsoAssertionMissing(String),
    /// The enterprise PDP returned `PolicyVerdict::Deny`.
    PdpDenied(String),
    /// The kernel policy evaluated the requested scope and denied issuance.
    KernelPolicyDenied,
    /// Story 17-9 — the Spirit's capability issuance quota for the current
    /// window is exhausted (`CapError::IssuanceQuotaExhausted`).
    QuotaExhausted,
    /// Story 18-5 — the Spirit's context is exhausted (`CapError::ContextExhausted`).
    ContextExhausted,
    /// Other mediation or identity-persistence failure.
    Mediation(String),
}

#[cfg(feature = "network")]
impl GovernedMintError {
    /// Whether this mint outcome refuses the spawn rather than proceeding under host-grant
    /// authority. A spent quota or context always refuses; an explicit PDP denial or a missing
    /// required SSO assertion refuses when `refuse_governance_denial` (a `--parallel` fleet
    /// admission or a remote-requested spawn), and so does any unknown mediation or identity
    /// persistence failure (the Worker would otherwise run under the host grant with no
    /// verified-identity row); only the absent kernel `proc.exec` policy grant proceeds.
    #[must_use]
    pub fn refuses_spawn(&self, refuse_governance_denial: bool) -> bool {
        match self {
            Self::QuotaExhausted | Self::ContextExhausted => true,
            Self::SsoAssertionMissing(_) | Self::PdpDenied(_) | Self::Mediation(_) => {
                refuse_governance_denial
            }
            Self::KernelPolicyDenied => false,
        }
    }
}

#[cfg(feature = "network")]
impl std::fmt::Display for GovernedMintError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::KernelPolicyDenied => write!(f, "kernel policy denied capability issuance"),
            Self::QuotaExhausted => write!(f, "kernel capability issuance quota exhausted"),
            Self::ContextExhausted => write!(f, "kernel refused issuance: context exhausted"),
            Self::SsoAssertionMissing(m) | Self::PdpDenied(m) | Self::Mediation(m) => {
                write!(f, "{m}")
            }
        }
    }
}

#[cfg(feature = "network")]
impl From<GovernedMintError> for String {
    fn from(error: GovernedMintError) -> Self {
        error.to_string()
    }
}

/// Whether the SSO verification step of a governed mint may wait on key discovery.
#[cfg(feature = "network")]
#[derive(Clone, Copy)]
enum IdentityWait {
    /// The verifier may wait for a refresh, bounded by its own `verify_wait` (every caller that
    /// holds no lock).
    Bounded,
    /// Never wait: an unknown `kid` or a stale key set is refused at once and a non-blocking
    /// refresh nudge is fired (a caller inside a cohort critical section, Story 23-2).
    Never,
}

#[cfg(feature = "network")]
pub fn issue_enterprise_governed_capability(
    capability: &CapabilityRegistryAdapter,
    enterprise_runtime: Option<&enterprise_identity::EnterpriseRuntime>,
    enterprise_pdp_runtime: Option<&enterprise_pdp_runtime::EnterprisePdpRuntime>,
    spirit_pid: u32,
    scope: Scope,
    ttl_secs: u32,
    posture_hash: [u8; 32],
    intent_class: IntentClass,
) -> Result<CapabilityToken, GovernedMintError> {
    issue_governed_capability(
        capability,
        enterprise_runtime,
        enterprise_pdp_runtime,
        spirit_pid,
        scope,
        ttl_secs,
        posture_hash,
        intent_class,
        IdentityWait::Bounded,
        None,
    )
}

/// [`issue_enterprise_governed_capability`] for a caller that holds a lock across the mint
/// (the daemon's cohort digest-admission guard): the SSO verification NEVER waits on key
/// discovery. An unknown `kid` or a stale/expired key set is refused, fail-closed and with the
/// same generic denial, and fires a non-blocking refresh nudge so that a retry after the
/// refresher finished succeeds. Everything else is identical.
#[cfg(feature = "network")]
pub fn issue_enterprise_governed_capability_no_wait(
    capability: &CapabilityRegistryAdapter,
    enterprise_runtime: Option<&enterprise_identity::EnterpriseRuntime>,
    enterprise_pdp_runtime: Option<&enterprise_pdp_runtime::EnterprisePdpRuntime>,
    spirit_pid: u32,
    scope: Scope,
    ttl_secs: u32,
    posture_hash: [u8; 32],
    intent_class: IntentClass,
) -> Result<CapabilityToken, GovernedMintError> {
    issue_governed_capability(
        capability,
        enterprise_runtime,
        enterprise_pdp_runtime,
        spirit_pid,
        scope,
        ttl_secs,
        posture_hash,
        intent_class,
        IdentityWait::Never,
        None,
    )
}

/// Story 24.5 — [`issue_enterprise_governed_capability_no_wait`] for a governed collective
/// read. `spirit_pid` is the LOCAL mint owner (assertion lookup, kernel mediation, identity
/// persistence: the daemon's control Spirit, unchanged); `collective` is the attested remote
/// origin and verified operator the Cedar request is evaluated for. The two are never merged:
/// the policy subject is the namespaced collective entity, the grant holder stays local.
#[cfg(feature = "network")]
#[allow(clippy::too_many_arguments)]
pub fn issue_enterprise_governed_collective_capability_no_wait(
    capability: &CapabilityRegistryAdapter,
    enterprise_runtime: Option<&enterprise_identity::EnterpriseRuntime>,
    enterprise_pdp_runtime: Option<&enterprise_pdp_runtime::EnterprisePdpRuntime>,
    spirit_pid: u32,
    collective: &CollectiveDecision,
    scope: Scope,
    ttl_secs: u32,
    posture_hash: [u8; 32],
    intent_class: IntentClass,
) -> Result<CapabilityToken, GovernedMintError> {
    issue_governed_capability(
        capability,
        enterprise_runtime,
        enterprise_pdp_runtime,
        spirit_pid,
        scope,
        ttl_secs,
        posture_hash,
        intent_class,
        IdentityWait::Never,
        Some(collective),
    )
}

#[cfg(feature = "network")]
#[allow(clippy::too_many_arguments)]
fn issue_governed_capability(
    capability: &CapabilityRegistryAdapter,
    enterprise_runtime: Option<&enterprise_identity::EnterpriseRuntime>,
    enterprise_pdp_runtime: Option<&enterprise_pdp_runtime::EnterprisePdpRuntime>,
    spirit_pid: u32,
    scope: Scope,
    ttl_secs: u32,
    posture_hash: [u8; 32],
    intent_class: IntentClass,
    wait: IdentityWait,
    collective: Option<&CollectiveDecision>,
) -> Result<CapabilityToken, GovernedMintError> {
    let capability_key = scope_action_key(&scope).to_string();
    let verified = match enterprise_runtime {
        Some(runtime) if runtime.sso_configured() => {
            let assertion = crate::assertion_supply::supply(spirit_pid).ok_or_else(|| {
                GovernedMintError::SsoAssertionMissing(format!(
                    "enterprise SSO is configured but MAOS_SSO_ASSERTION is absent for {capability_key}"
                ))
            })?;
            runtime
                .verify_principal_with_freshness(
                    spirit_pid,
                    &assertion,
                    matches!(wait, IdentityWait::Bounded),
                )
                .map_err(|e| GovernedMintError::SsoAssertionMissing(e.to_string()))?
        }
        _ => None,
    };
    let (principal, freshness) = match verified {
        Some((principal, freshness)) => (Some(principal), freshness),
        None => (None, None),
    };
    if let Some(pdp) = enterprise_pdp_runtime {
        let principal_attributes = principal.as_ref().map(principal_attributes_for_pdp);
        let verdict = match collective {
            Some(collective) => pdp.evaluate_collective_issuance(
                spirit_pid,
                &capability_key,
                principal_attributes,
                collective.clone(),
            ),
            None => pdp.evaluate_issuance(spirit_pid, &capability_key, principal_attributes),
        };
        match verdict.map_err(|e| {
            GovernedMintError::PdpDenied(format!("enterprise PDP issuance evaluation failed: {e}"))
        })? {
            PolicyVerdict::Allow => {}
            PolicyVerdict::Deny => {
                return Err(GovernedMintError::PdpDenied(format!(
                    "enterprise PDP denied capability issuance for {capability_key}"
                )));
            }
        }
    }

    // Story 23-2 (round 5): the discovered key the verification used must still be published and
    // unexpired AT the authorization point, after PDP and immediately before the mint. Never
    // waits for discovery and holds no discovery lock across PDP, sealing or audit; both the
    // bounded-wait callers and the no-wait caller (the digest admission guard) pass through here.
    // Residual (item I, accepted by the operator 2026-11-26 as a documented limit): the token is inserted inside the kernel capability registry,
    // so a key retired after this check and before the insert is not detected. That window is
    // the duration of `issue_with_mediation` (policy, context, quota-shard wait, store), not a
    // fixed small time; it is small against the revocation semantics (a withdrawn key verifies
    // until the next successful refresh, up to the TTL) and the token's own lifetime does not
    // depend on the key's later retirement.
    if let (Some(runtime), Some(proof)) = (enterprise_runtime, freshness.as_ref()) {
        runtime
            .ensure_key_fresh(spirit_pid, proof)
            .map_err(|e| GovernedMintError::SsoAssertionMissing(e.to_string()))?;
    }
    let token = capability
        .issue_with_mediation(spirit_pid, scope, ttl_secs, posture_hash, intent_class)
        .map_err(|e| match e {
            maos_domain::ports::capability::CapError::PolicyDenied => {
                GovernedMintError::KernelPolicyDenied
            }
            maos_domain::ports::capability::CapError::IssuanceQuotaExhausted { .. } => {
                GovernedMintError::QuotaExhausted
            }
            maos_domain::ports::capability::CapError::ContextExhausted { .. } => {
                GovernedMintError::ContextExhausted
            }
            _ => GovernedMintError::Mediation(format!("kernel capability mediation failed: {e}")),
        })?;

    if let (Some(runtime), Some(principal)) = (enterprise_runtime, principal.as_ref()) {
        if let Err(error) =
            runtime.persist_identity_asserted(spirit_pid, principal, &capability_key)
        {
            maos_domain::ports::capability::CapabilityRegistryPort::revoke(
                capability,
                token.token_id,
            )
            .map_err(|revoke_error| {
                GovernedMintError::Mediation(format!(
                    "identity assertion persistence failed: {error}; token rollback failed: {revoke_error}"
                ))
            })?;
            return Err(GovernedMintError::Mediation(error.to_string()));
        }
    }

    Ok(token)
}

/// Story 17-9 CR-5 — the governed mint of one `McpCall` token for a Spirit's
/// MCP call. On ANY governed refusal (SSO, PDP, kernel policy, issuance/context
/// exhaustion, identity-persistence rollback) it writes exactly one kind-28
/// `mcp.call.refused:<code>` receipt at the Spirit's pid and
/// trusted id before returning the typed error; a success writes no receipt.
/// Callers return before `McpClientPort::call` on `Err`. Receipts are kind 28,
/// outside the Spirit-disclosable raw kinds, so a Spirit never recalls them.
#[cfg(feature = "network")]
#[allow(clippy::too_many_arguments)]
pub fn issue_governed_mcp_capability(
    capability: &CapabilityRegistryAdapter,
    enterprise_runtime: Option<&enterprise_identity::EnterpriseRuntime>,
    enterprise_pdp_runtime: Option<&enterprise_pdp_runtime::EnterprisePdpRuntime>,
    journal: &maos_kernel_core::iac::transparency_log::TransparencyLogAdapter,
    spirit_pid: u32,
    spirit_id: &str,
    server: &str,
    tool: &str,
    posture_hash: [u8; 32],
) -> Result<CapabilityToken, GovernedMintError> {
    let result = issue_enterprise_governed_capability(
        capability,
        enterprise_runtime,
        enterprise_pdp_runtime,
        spirit_pid,
        Scope::McpCall {
            server: server.into(),
            tool: tool.into(),
        },
        60,
        posture_hash,
        IntentClass::Standard,
    );
    if let Err(error) = &result {
        let code = match error {
            GovernedMintError::ContextExhausted => "context-exhausted",
            _ => "capability-denied",
        };
        journal.record_mcp_refusal(spirit_pid, Some(spirit_id), server, tool, code);
    }
    result
}

#[cfg(feature = "network")]
fn resolve_worker_caps(
    manifest_root: &toml::Value,
    policy: &maos_kernel_core::capability::cap_policy::PolicyTable,
) -> Result<maos_manifest::ResolvedCaps, String> {
    let manifest_caps = match manifest_root.get("resources") {
        Some(resources) => {
            let text = toml::to_string(resources)
                .map_err(|error| format!("maos run: serialize [resources]: {error}"))?;
            maos_manifest::ResourceCaps::from_toml_str(&text)
                .map_err(|error| format!("maos run: [resources] parse: {error}"))?
        }
        None => maos_manifest::ResourceCaps::default(),
    };

    // Read the live copy-on-write policy for every Worker launch. Passing the
    // existing authority here keeps admission resource-only; the existing full
    // capability admission remains the sole admission system.
    let snapshot = policy.inner().load_full();
    let empty_operator_caps = maos_manifest::ResourceCaps::default();
    let operator_caps = snapshot
        .operator_policy
        .resource_cap_floor
        .as_ref()
        .unwrap_or(&empty_operator_caps);
    Ok(maos_manifest::resolve_caps(&manifest_caps, operator_caps))
}

/// The budget start gate of one CLI Worker. The subject is the schema-2 `[cli_wrapper] class_name`
/// (never the launch ordinal `bind` assigns later); a schema-1 Worker has no identity and is the
/// fixed subject `cli_wrapper.schema1`. A refusal leaves the vetter-key rejection row every other
/// admission refusal leaves, keyed by class name and version.
///
/// Returns the budget subject the Worker's egress proxy is bound to (Story 35.5): the class name
/// of a schema-2 Worker that has a budget entry, `None` for a `warn`-unbudgeted Worker and for
/// every schema-1 Worker (their provider spend is metered, never held).
#[cfg(feature = "network")]
fn gate_cli_worker(
    budget: &crate::budget_gate::BudgetGate,
    identity: Option<&(String, String)>,
    log: &maos_kernel_core::iac::transparency_log::TransparencyLogAdapter,
) -> Result<Option<String>, ClassifiedWorkerError> {
    use crate::budget_gate::{warn_unbudgeted, Standing, CODE_ABSENT, SCHEMA1_WORKER_SUBJECT};
    let subject = identity.map_or(SCHEMA1_WORKER_SUBJECT, |(name, _)| name.as_str());
    // A schema-1 Worker never consults the policy: an entry that happens to be named
    // `cli_wrapper.schema1` does not budget it.
    let standing = match identity {
        Some(_) => budget.standing(subject),
        None => budget.without_entry(),
    };
    match standing {
        // `without_entry` never answers `Budgeted`, so a `Some(identity)` is the schema-2 case.
        Standing::Budgeted => Ok(identity.map(|(name, _)| name.clone())),
        Standing::Unbudgeted => {
            warn_unbudgeted(log, subject);
            Ok(None)
        }
        Standing::Refused => {
            crate::admission::emit_vetter_key_event(
                log,
                subject,
                identity.map_or("N/A", |(_, version)| version.as_str()),
                false,
                "N/A",
                &format!("admission rejected: {CODE_ABSENT}"),
            );
            Err(classified(
                WorkerFailureReason::BudgetAbsent,
                format!("maos run: {CODE_ABSENT}: Worker '{subject}' has no budget entry"),
            ))
        }
    }
}

/// j1-crosshost-1a AC1.6 — `DEFAULT_WORKER_TASK` and the `MAOS_WORKER_TASK` read
/// are DELETED. The Worker's task is frame-borne: `delegated_task` carries the
/// `goal` drained from the delegation `task.assign` payload, and `None` means
/// there was no delegation (the standalone `[cli_wrapper]` path), not a default.
///
/// Returns a [`WorkerRun`]: the adapter-parsed completion the caller journals as
/// a real `FrameKind::TaskComplete` frame (AC3.10), plus the Worker's pid and
/// its stdout row ids an `--epic` distillate cites (Story 19-1, D-19-1-07 A).
///
/// # Story 16-3 — the Worker is SUPERVISED (D-16-3-C, D-16-3-D)
///
/// `supervision` is the port ([`crate::supervision::WorkerSupervision`]); `task`
/// says WHERE this run came from so `bind` can derive the in-flight task
/// record without inventing a task id. Between them the Worker gets a real SCB
/// at a real pid: every row this function writes moves off pid 0, a SIGKILL
/// reaches `handle_crash` through the exit observer instead of waiting for the
/// last pipe holder, and a stopped or crashed Worker's task is dispositioned.
///
/// This function STAYS SYNC (19-3 AC3 relies on it): the port does the
/// `block_on`ing, which is why paths (a)/(b) call it inside
/// `tokio::task::block_in_place` and path (c) already runs inside
/// `spawn_blocking`.
///
/// **Every return between `bind` and `finish` is covered by the guard's
/// `Drop`** — it signals the child, dispositions the record and unloads the
/// SCB. That is structural, not a convention: a `?` added here later cannot
/// leak a bound Worker.
#[cfg(feature = "network")]
#[allow(clippy::too_many_arguments)]
pub fn run_cli_wrapper_manifest(
    manifest_root: &toml::Value,
    run: &RunArgs,
    transparency_log: Arc<maos_kernel_core::iac::transparency_log::TransparencyLogAdapter>,
    capability: Arc<maos_kernel_core::capability::CapabilityRegistryAdapter>,
    policy: Arc<maos_kernel_core::capability::cap_policy::PolicyTable>,
    spirit_host: Option<Arc<dyn maos_host::SpiritHostPort>>,
    enterprise_runtime: Option<Arc<enterprise_identity::EnterpriseRuntime>>,
    enterprise_pdp_runtime: Option<&enterprise_pdp_runtime::EnterprisePdpRuntime>,
    delegated_task: Option<&str>,
    refuse_governance_denial: bool,
    supervision: &dyn crate::supervision::WorkerSupervision,
    task: crate::supervision::WorkerTask,
    crypto: &dyn maos_domain::ports::CryptoProvider,
    budget: &crate::budget_gate::BudgetGate,
    #[cfg(unix)] egress: Option<&crate::egress::EgressHandle>,
) -> Result<WorkerRun, Box<dyn std::error::Error>> {
    use maos_domain::host_grant::HostGrantAllowlist;
    use maos_domain::invariants::i9::SandboxTier;
    use maos_kernel_core::lifecycle::cli_wrapper::{
        admit_cli_wrapper_journaled, argv_prefix_hash, reject_respawn_with_context,
        resolve_cli_wrapper_tier, spawn_and_bridge, Backpressure, BridgeSpawnSpec,
    };
    // Story 20-5 — a Worker manifest's schema version is read and checked FIRST, before
    // any other parse, so a manifest from a newer schema is refused as too new rather
    // than as an unknown key in whichever section it extended.
    let (cw_section, worker_identity) =
        take_worker_section(manifest_root).map_err(|e| format!("maos run: {e}"))?;
    // Story 35.4 (AD-19) — the budget start gate, keyed by class name before anything loads: a
    // refused Worker has no control block, no `lifecycle.load` row and no child.
    #[cfg_attr(not(unix), allow(unused_variables))]
    let budget_subject = gate_cli_worker(budget, worker_identity.as_ref(), &transparency_log)?;
    // Parse and resolve resources before probes, host binding, or token minting.
    let resolved_caps = resolve_worker_caps(manifest_root, policy.as_ref())?;

    // 1. Parse [cli_wrapper].
    let mut config = parse_worker_config(&cw_section).map_err(|e| format!("maos run: {e}"))?;

    // 1b. Story 16-3 (D-16-3-D) — `[on_crash]` (FR50) and `[supervision]`
    //     (the ProgressWatchdog's threshold) are parsed HERE, at pid 0, with
    //     every other admission gate and BEFORE any load: a malformed or
    //     out-of-bounds section REFUSES the run rather than being clamped to a
    //     default. The kernel's own loader (`lifecycle/upgrade.rs`) is
    //     `pub(crate)`, so this repeats its extract-then-parse shape rather
    //     than calling it.
    //
    //     Absent sections are not an error: `None` means the kernel's
    //     documented defaults (`Nack`, 30 000 ms — the NFR's ">30s").
    let on_crash_section = match manifest_root.get("on_crash") {
        Some(value) => {
            let text = toml::to_string(value)
                .map_err(|e| format!("maos run: serialize [on_crash]: {e}"))?;
            Some(
                maos_kernel_core::security::manifest::OnCrashSection::from_toml_str(&text)
                    .map_err(|e| format!("maos run: [on_crash] parse: {e}"))?,
            )
        }
        None => None,
    };
    let supervision_section = match manifest_root.get("supervision") {
        Some(value) => {
            let text = toml::to_string(value)
                .map_err(|e| format!("maos run: serialize [supervision]: {e}"))?;
            Some(
                maos_kernel_core::security::manifest::SupervisionSection::from_toml_str(&text)
                    .map_err(|e| format!("maos run: [supervision] parse: {e}"))?,
            )
        }
        None => None,
    };
    // D-LRQC-05 A: a Worker's `[on_revocation]` is parsed by the shared parser; the default
    // stays `TerminateImmediately`.
    let on_revocation_section = match manifest_root.get("on_revocation") {
        Some(value) => {
            let text = toml::to_string(value)
                .map_err(|e| format!("maos run: serialize [on_revocation]: {e}"))?;
            Some(
                maos_kernel_core::security::manifest::OnRevocationSection::from_toml_str(&text)
                    .map_err(|e| format!("maos run: [on_revocation] parse: {e}"))?,
            )
        }
        None => None,
    };

    // 2. Requested sandbox tier (defaults to the T3 CliWrapper floor).
    let requested_tier = match manifest_root
        .get("sandbox")
        .and_then(|s| s.get("tier"))
        .and_then(|t| t.as_str())
    {
        Some(s) => parse_sandbox_tier(s)?,
        None => SandboxTier::T3,
    };

    // 3. AC1 FORK C — fail loud at load on the deferred respawn_with_context.
    reject_respawn_with_context(&config).map_err(|e| format!("maos run: {e}"))?;
    if requested_tier == SandboxTier::T3 {
        maos_kernel_core::lifecycle::cli_wrapper::admission::reject_t3_stdin_posture(&config)?;
    }

    // 4. AC5 FORK A — host-grant tier gate (T3: self-grant KILLED). The manifest
    //    supplies only the REQUEST (its claimed image + author); the allowlist is
    //    HOST-MANAGED (built-in hermetic fixture/probe grants + operator
    //    `MAOS_HOST_GRANTS` file), never populated from manifest fields.
    //    A (image, author) that matches no host grant fails CLOSED at
    //    `resolve_cli_wrapper_tier` (ECliWrapperTierNotGranted) — the artifact
    //    can no longer decide its own tier.
    let attested_image = config.command.clone();
    let signing_key_id = grant_signing_key(manifest_root);
    let (allowlist, grants_text) = read_host_grants();
    let granted_tier =
        resolve_cli_wrapper_tier(requested_tier, &attested_image, &signing_key_id, &allowlist)
            .map_err(|e| format!("maos run: {e}"))?;

    // The host grant bounds admission; the proxy enforces exact destinations
    // after the verified container launch. Emit the disposition only after its
    // confirmed spawn report, never for a refused or failed launch.
    let permitted_egress = allowlist
        .lookup(&attested_image, &signing_key_id)
        .map(|g| g.permitted_egress_destinations.as_slice())
        .unwrap_or_default();
    // 5. Resolve the CLI binary path; pin it into the config for the probe.
    let resolved = resolve_cli_binary(&config.command)?;
    config.command = resolved.clone();

    // Story 11.1a AC1 — invoke the SpiritHostPort at the exact point the
    // kernel's BridgeSpawnSpec.program is computed. `[cli_wrapper]` manifests
    // declare no authoring form field (schema extension is out of 11.1a's
    // scope — see story "Explicitly NOT in 11.1a"), so every request here is
    // `NativeSubprocess`; when `spirit_host` is `Some`, this is a REAL,
    // non-inert call (identity resolution) rather than dead code. Absent a
    // port (native-only default build), `resolved` is used directly —
    // byte-identical to pre-11.1a behavior.
    let resolved = match &spirit_host {
        Some(host) => {
            host.resolve_launch(&maos_host::SpiritLaunchRequest {
                form: maos_host::SpiritForm::NativeSubprocess,
                artifact: resolved,
                form_config: vec![],
            })
            .map_err(|e| format!("maos run: spirit host resolve_launch: {e}"))?
            .program
        }
        None => resolved,
    };

    // T2/T1 — select the swappable Worker-CLI adapter by resolved binary and
    // route the typed task into its argv. An unsupported wrapper fails CLOSED
    // here, before the admission probe or any spawn (spec: "refuse before
    // probe/spawn"; "fail closed on ... unsupported wrappers").
    let worker_cli = worker_cli::select_worker_cli(&resolved).ok_or_else(|| {
        format!(
            "maos run: unsupported cli_wrapper command '{resolved}'; supported worker CLIs: {:?}",
            worker_cli::SUPPORTED_WORKER_CLIS
        )
    })?;
    // Story 29.3: the models the daemon bound to the admitted grant (see `bound_models`).
    #[cfg(unix)]
    let egress_models = bound_models(
        &allowlist,
        grants_text.as_deref(),
        &attested_image,
        &signing_key_id,
        worker_cli.name(),
    );
    // T5 — CI/local split: real agent CLIs need MAOS_LIVE_AGENT (local opt-in);
    // hermetic fixtures always run. CI never sets the flag, so no paid agent
    // spawns on the hermetic path. Fails closed before spawn.
    let live_agent = std::env::var_os("MAOS_LIVE_AGENT").is_some_and(|v| !v.is_empty());
    worker_cli::live_agent_gate(worker_cli.name(), live_agent)
        .map_err(|e| format!("maos run: {e}"))?;
    // T5 — clean-home invariant on the live path: refuse the CLI's ambient auth
    // file. Child environments are cleared; HOME is explicitly restored from
    // this runtime environment, so it determines the credential-file lookup.
    //
    // j1-crosshost-2a AC2.4 — an UNSET `HOME` used to skip the check entirely,
    // which is a fail-OPEN: the CLI's own home resolution does not necessarily
    // give up when the variable is missing, so "we could not look" was silently
    // treated as "there is nothing there". On the live path an unverifiable
    // clean-home invariant is a REFUSAL. The hermetic path is untouched — this
    // whole block is `live_agent`-gated and CI never sets that flag.
    if live_agent {
        // Review 2a-P7 — EMPTY is as unverifiable as UNSET: an empty `HOME`
        // yields RELATIVE `.codex/auth.json` paths that scan the daemon's cwd
        // while the child may apply its own empty-HOME fallback, so the
        // invariant would read "satisfied" while proving nothing.
        let home = match std::env::var_os("HOME") {
            Some(h) if !h.is_empty() => h,
            _ => {
                return Err(
                    "maos run: HOME is unset or empty on the live path, so the clean-home \
                            invariant cannot be checked — refusing. An unverifiable credential \
                            control is not a satisfied one: set HOME to the run's sandbox home."
                        .into(),
                );
            }
        };
        if let Err(p) =
            worker_cli::refuse_ambient_auth(worker_cli.as_ref(), std::path::Path::new(&home))
        {
            return Err(format!(
                "maos run: ambient auth file {} present in the sandbox home — refusing the \
                 live run. It lets the worker use a credential MAOS never holds, so redaction \
                 is unattestable (a failed Tier-2). Wipe it or use a clean sandbox home. Note \
                 this is a FILENAME control: renaming the file satisfies it without removing \
                 the credential. Provider keys are not copied into the child environment.",
                p.display()
            )
            .into());
        }
    }
    // j1-crosshost-1a AC1.6 / AC3.5 — the task is FRAME-BORNE. It arrives as a
    // parameter drained from the delegation `task.assign` payload; the
    // `MAOS_WORKER_TASK` env read and its `DEFAULT_WORKER_TASK` fallback are
    // DELETED, not bypassed.
    //
    // `None` is the absence of a delegation, NOT a default: the standalone
    // `[cli_wrapper]` path has no delegating Orchestrator, so the worker runs with
    // no trailing task argv (the fixture falls back to its canned first line —
    // see `spirits/worker/src/bin/worker-cli-fixture.rs`). Reintroducing a default
    // string here would recreate exactly the shortcut this story removed.
    let task_args = match delegated_task {
        Some(task) => worker_cli.argv(task),
        None => Vec::new(),
    };
    let probe_home = if worker_cli.name() == worker_cli::PROBE_CLI_NAME {
        Some(
            maos_domain::operator_door::maos_home()
                .map_err(|error| format!("maos run: cannot resolve MAOS home: {error}"))?
                .ok_or_else(|| {
                    "maos run: the worker probe requires a resolved MAOS_HOME for its control-file check"
                        .to_string()
                })?,
        )
    } else {
        None
    };
    let mut worker_env = worker_cli.nonsecret_env();
    if let Some(home) = probe_home.as_deref() {
        worker_env.extend(worker_cli.control_path_env(home));
    }
    let mut proxy_args = Vec::new();

    // 6. Admission — adapter-aware. The hermetic fixture speaks the kernel's
    //    Story 7.4 `--maos-bridge-probe` output-shape handshake, so it uses the
    //    journaled kernel path (probe + shape assert + T3 floor). A real
    //    adapter-backed CLI (codex/claude) does NOT implement that handshake —
    //    it exits non-zero on the probe flag, which is why the fixture was the
    //    only worker that ever admitted. For real CLIs the WorkerCli adapter's
    //    `parse_completion` IS the output-shape contract (verified at COMPLETION)
    //    and the T3 spawn is the invokability check: no real agent CLI executes
    //    on the host (19-3 D-19-3-07 A). Admission checks egress and re-asserts
    //    the T3 floor here.
    #[cfg(unix)]
    let proxy_configured = egress.is_some_and(crate::egress::EgressHandle::is_available);
    #[cfg(not(unix))]
    let proxy_configured = false;
    match worker_cli.probe_strategy() {
        worker_cli::ProbeStrategy::BridgeHandshake => {
            admit_cli_wrapper_journaled(
                &config,
                granted_tier,
                0,
                &transparency_log,
                proxy_configured,
                &permitted_egress,
            )
            .map_err(|e| {
                classified(
                    WorkerFailureReason::Admission,
                    format!("maos run: cli_wrapper admission failed: {e}"),
                )
            })?;
        }
        worker_cli::ProbeStrategy::SpawnIsProbe => {
            maos_kernel_core::lifecycle::cli_wrapper::admission::check_egress(
                &config,
                proxy_configured,
                &permitted_egress,
            )
            .map_err(|e| format!("maos run: cli_wrapper admission failed: {e}"))?;
            // AC6 floor — a CliWrapperSpirit requires T3 (the kernel probe asserts
            // this; preserve it on the real-CLI path, typed — Story 17-6 D-17-6-C).
            if !matches!(granted_tier, SandboxTier::T3) {
                let e = maos_domain::cli_wrapper::CliWrapperAdmissionError::ECliWrapperRequiresT3 {
                    observed_tier: format!("{granted_tier:?}"),
                };
                return Err(format!("maos run: cli_wrapper admission failed: {e}").into());
            }
        }
    }

    // 7. Issue the Scope::CliSubprocessSpawn cap-token (binds argv_prefix_hash).
    //    Mediation requires the operator policy to grant `proc.exec` for the CLI
    //    binary — the operator-facing capability grant is Epic 9 surface (FORK B /
    //    Cross-Impact #2). When the policy has not (yet) granted it, the spawn
    //    proceeds under the AC5 host-grant authority (attested-image + tier grant,
    //    a STRONGER operator authorization than the cap-token policy) with a LOUD
    //    audit note — never a silent bypass. The CapabilityInvocation exit row is
    //    journaled regardless. The full cap-token issue→bind→revoke lifecycle is
    //    proven in `maos-capability::cap_tokens::tests::cli_subprocess_exit_revoke`.
    // Story 11.4c AC2 — SSO/PDP governance happens at the composition root,
    // before the kernel's frozen `CapabilityToken` is minted. Enterprise SSO
    // verifies `MAOS_SSO_ASSERTION`; Enterprise PDP receives the verified
    // principal attributes; only then does the kernel issue the token.
    // AC1.3 — the adapter's completion oracle depends on argv flags the adapter
    // itself cannot see: flags live only in the manifest and are hashed into the
    // cap-token. Refuse HERE, where `config.argv_prefix` is in scope and before
    // the hash is bound and the child is spawned, so a manifest that ships prose
    // to a JSON oracle fails loud instead of journaling a real success as a
    // non-completion (F4's inversion). For claude this also enforces `--bare`,
    // which is a REPRODUCIBILITY precondition, not only credential hygiene (F21).
    worker_cli::refuse_missing_argv_flags(worker_cli.as_ref(), &config.argv_prefix)
        .map_err(|e| format!("maos run: {e}"))?;
    // Review 2a-P2 — a bypass or repeated isolation flag makes the HASHED
    // posture a lie the sealed capture would then repeat: adapters re-parse
    // repeated flags last-wins, so the run can execute without the jail the
    // manifest declares, and claude's bypass modes also suppress the
    // `permission_denials` signal the oracle's verdict rests on. Same seam,
    // still before the hash is bound and the child spawned.
    worker_cli::refuse_unsafe_argv(worker_cli.as_ref(), &config.argv_prefix)
        .map_err(|e| format!("maos run: {e}"))?;
    // T3 launch requires a production trust anchor and verified image
    // attestation before binding or minting; there is no development fallback.
    let trust_anchor =
        maos_kernel_core::security::sandbox::t3::image_verify::read_trust_anchor_pub()
            .map_err(|error| classified(WorkerFailureReason::ImageTrust, error))?;
    let lock = maos_kernel_core::security::sandbox::t3::image_lock::load_and_verify_lock(
        &trust_anchor,
        crypto,
    )
    .map_err(|error| classified(WorkerFailureReason::ImageTrust, error))?;
    let image = lock
        .default_entry()
        .map_err(|error| classified(WorkerFailureReason::ImageTrust, error))?;
    let aph = argv_prefix_hash(&config.argv_prefix);

    // 7a. Story 16-3 (D-16-3-D) — BIND. Every gate above ran at pid 0 and is
    //     unchanged: a refused manifest must never leave `lifecycle.load` rows
    //     behind. From here on the Worker HAS an SCB, and the guard's `Drop`
    //     owns every exit path.
    #[cfg(unix)]
    let egress_policy = egress.map(|handle| {
        let ceiling_ms = supervision_section.as_ref().map_or_else(
            || maos_manifest::SupervisionSection::default().silent_failure_threshold_ms,
            |section| section.silent_failure_threshold_ms,
        );
        (
            handle,
            std::time::Duration::from_millis(u64::from(ceiling_ms))
                .min(std::time::Duration::from_secs(300)),
        )
    });
    let bundle = maos_kernel_core::scheduler::control_block::SpiritManifestBundle {
        on_crash: on_crash_section,
        supervision: supervision_section,
        class: worker_identity
            .map(|(name, version)| maos_manifest::ClassSection::for_worker(name, version)),
        on_revocation: on_revocation_section,
        ..Default::default()
    };
    let binding = supervision.bind(&task, bundle).map_err(|e| e.to_string())?;
    let spirit_pid = binding.spirit_pid();
    let worker_spirit_id = binding.spirit_id().to_string();
    let mut egress_socket = None;
    #[cfg(unix)]
    let binding = {
        let mut binding = binding;
        if let Some((handle, ttl)) = egress_policy {
            let credential = if config.egress.is_empty() {
                maos_egress::Credential::None
            } else if let Some(name) = worker_cli.credential_env_var() {
                // Do not format VarError: its non-Unicode variant owns the key.
                let raw = std::env::var(name)
                    .map_err(|_| format!("maos run: egress credential {name} is unavailable"))?;
                if worker_cli.proxy_uses_api_key() {
                    maos_egress::Credential::ApiKey(raw)
                } else {
                    maos_egress::Credential::Bearer(raw)
                }
            } else {
                maos_egress::Credential::None
            };
            warn_unbound_models(
                budget_subject.as_deref(),
                &config.egress,
                &permitted_egress,
                &egress_models,
            );
            let lease = handle
                .spawn(
                    spirit_pid,
                    &worker_spirit_id,
                    &config.egress,
                    &permitted_egress,
                    credential,
                    ttl,
                    Some(task.record_ids(&worker_spirit_id).0),
                    egress_models,
                    budget_subject,
                )
                .map_err(|error| format!("maos run: Worker egress: {error}"))?;
            egress_socket = Some(lease.socket_path().to_owned());
            let proxy_root = "http://127.0.0.1:18080";
            worker_env.extend(worker_cli.proxy_env(proxy_root, lease.bearer()));
            proxy_args.extend(worker_cli.proxy_args(proxy_root));
            binding.attach_egress(lease);
        }
        binding
    };
    #[cfg(not(unix))]
    let binding = binding;

    // 7b. The mint moves to the REAL pid. Its revoke row, its
    //     `identity.asserted` row under an enterprise posture, and the token
    //     the in-flight record carries all belong to the Worker, not to pid 0.
    let token_id = match issue_enterprise_governed_capability(
        capability.as_ref(),
        enterprise_runtime.as_deref(),
        enterprise_pdp_runtime,
        spirit_pid,
        Scope::CliSubprocessSpawn {
            cli_binary_path: resolved.clone(),
            argv_prefix_hash: aph,
            output_shape_version: config.output_shape_version.clone(),
        },
        300,
        [0u8; 32],
        IntentClass::Standard,
    ) {
        Ok(t) => Some(t.token_id),
        Err(e) => {
            // §A6 review P16 (decision D1, ratified 2026-08-17). A GOVERNANCE
            // DENIAL — PDP `Deny`, or SSO configured while MAOS_SSO_ASSERTION
            // is absent — is a REFUSAL on the REMOTE-requested path (host B
            // serving a frame another Host sent): 2a's FORK B let the LOCAL
            // `maos run` path proceed under AC5 host-grant authority with a
            // loud note, but carrying that posture onto the receiving side
            // would make host B the weaker endpoint exactly at the trust
            // boundary the enterprise threading exists to guard. The inbound
            // frame is already journaled (I2), so the refusal is durable
            // evidence, not a silent drop. A `KernelPolicyDenied`/`Mediation`
            // failure — the kernel `proc.exec` policy grant not existing yet —
            // keeps 2a's posture on BOTH paths: the AC5 host grant is the
            // ratified stronger authority there (Epic 9 surface), and hermetic
            // deployments legitimately run without a policy table.
            //
            // Story 16-3: this refusal is now AFTER `bind`, so it leaves
            // through the guard — `lifecycle.unload`, a PlannedUnload receipt
            // and the stop disposition, never a bound Worker with no process.
            //
            // Story 17-9 (D-17-9-FW-06 A): D1's proceed posture is for the
            // ABSENT `proc.exec` grant only. `QuotaExhausted` means the kernel
            // evaluated and allowed the scope but this Worker's issuance window
            // is spent — proceeding would make exhaustion a tokenless fallback,
            // so it refuses on BOTH paths, through the same guard.
            match &e {
                GovernedMintError::QuotaExhausted | GovernedMintError::ContextExhausted => {
                    return Err(format!(
                        "maos run: cli_wrapper spawn REFUSED: {e}; a quota refusal never \
                         proceeds without a kernel token (Story 17-9 FW-06)"
                    )
                    .into());
                }
                GovernedMintError::SsoAssertionMissing(_)
                | GovernedMintError::PdpDenied(_)
                | GovernedMintError::Mediation(_)
                    if e.refuses_spawn(refuse_governance_denial) =>
                {
                    return Err(format!(
                        "host B REFUSES the remote-requested spawn: governance denial or \
                         mediation/identity failure ({e}). On the receiving path and in a \
                         `--parallel` fleet admission this is a refusal, never a downgrade to \
                         host-grant authority (§A6 review D1; Story 26.1)"
                    )
                    .into());
                }
                GovernedMintError::SsoAssertionMissing(_)
                | GovernedMintError::PdpDenied(_)
                | GovernedMintError::KernelPolicyDenied
                | GovernedMintError::Mediation(_) => {}
            }
            eprintln!(
                "maos run: cli_wrapper cap-token mediation not granted ({e}); proceeding under \
                 AC5 host-grant authority (operator policy `proc.exec` grant is Epic 9 surface). \
                 The CapabilityInvocation exit row is still journaled."
            );
            None
        }
    };
    // The record was pushed at bind with a zero token and no deadline; patch it
    // now that the real one exists. A refused mediation leaves `TokenId([0;16])`
    // — stated as "no kernel token", never an invented one.
    if let Some(tid) = token_id {
        let ttl_deadline_ns = maos_kernel_core::capability::cap_tokens::monotonic_now_ns()
            .saturating_add(300u64.saturating_mul(1_000_000_000));
        supervision.bind_token(binding.core(), tid, ttl_deadline_ns);
    }

    // 7c. A stop that landed DURING the mint must not spawn a child. The phase
    //     and the supervisor-wide latch are read here (lock → decide → release,
    //     inside the port), and a refusal leaves through the guard.
    supervision.after_mint();
    if supervision.is_stopping()
        || binding.core().phase() != crate::supervision::BindingPhase::Running
    {
        return Err(
            crate::supervision::WorkerSupervisionError::StoppedBeforeSpawn
                .to_string()
                .into(),
        );
    }

    let boot_nonce = maos_kernel_core::capability::cap_tokens::monotonic_now_ns();
    let container_name = format!("maos-{worker_spirit_id}-{boot_nonce}");
    // Story 19-3 (D-19-3-02 A) — a fresh workspace per Worker run, retained
    // after exit; the kernel mounts it at `/workspace` as the Worker's cwd. The
    // pre-spawn snapshot is empty by construction (D-19-3-03 A). Blind19x3
    // P3-2: a spawn that fails before the Worker runs removes it again.
    // Story 26.4 — the slot lock lives in this scope, through the Worker and
    // its custody, so a concurrent purge skips the live slot.
    let (workspace, _workspace_slot_lock) = crate::worker_workspace::create(&container_name)
        .map_err(|e| classified(WorkerFailureReason::Workspace, format!("maos run: {e}")))?;
    let pre_spawn =
        crate::worker_workspace::snapshot(&workspace, crate::worker_workspace::WALK_ENTRY_CAP);
    let workspace_before = match pre_spawn {
        Ok(before) => before,
        Err(error) => {
            crate::worker_workspace::remove_unused(&workspace);
            return Err(classified(WorkerFailureReason::WorkspaceSnapshot, error).into());
        }
    };
    let state_dir = match supervision.create_t3_state_dir() {
        Ok(state_dir) => state_dir,
        Err(error) => {
            crate::worker_workspace::remove_unused(&workspace);
            return Err(classified(
                WorkerFailureReason::StateDirectory,
                crate::supervision::WorkerSupervisionError::Start(error),
            )
            .into());
        }
    };
    let payload_pidfd = supervision.payload_pidfd();
    let core = Arc::downgrade(binding.core());
    let launch_custody = maos_kernel_core::lifecycle::cli_wrapper::ContainerLaunchCustody::new(
        state_dir.clone(),
        move |terminal| {
            if let Some(core) = core.upgrade() {
                core.attach_container(terminal);
            }
        },
    );
    binding
        .core()
        .attach_launch_custody(Arc::clone(&launch_custody));
    proxy_args.extend(task_args);
    let spec = BridgeSpawnSpec {
        program: resolved,
        sandbox: maos_kernel_core::security::sandbox::SandboxSpec {
            tier: granted_tier,
            resolved_caps,
            declared_scopes: vec![],
            spirit_id: worker_spirit_id.clone(),
            output_shape_predicate: None,
        },
        argv_prefix: config.argv_prefix.clone(),
        task_args: proxy_args,
        expected_argv_prefix_hash: aph,
        from_spirit_id: worker_spirit_id.clone(),
        stdio_shape: config.posture.stdio_shape,
        control_channel: config.posture.control_channel,
        shutdown_signal: config.posture.shutdown_signal.clone(),
        channel_capacity: 256,
        backpressure: Backpressure::Block,
        env: worker_env,
        t3: Some(maos_kernel_core::lifecycle::cli_wrapper::T3Launch {
            image,
            boot_nonce,
            container_name,
            egress_socket,
            state_dir: state_dir.clone(),
            payload_pidfd,
            launch_custody: Some(Arc::clone(&launch_custody)),
            workspace: Some(workspace.clone()),
        }),
    };
    // Bound the completion read-back to THIS run's journaled CliSubprocessOutput
    // rows (the adapter's oracle reads the persisted evidence, not the raw exit).
    let worker_run_since_ns = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let permit = LAUNCH_GATE.acquire(|| {
        supervision.is_stopping()
            || binding.core().phase() != crate::supervision::BindingPhase::Running
    });
    let bridge_result = match permit {
        Some(permit) => {
            let result = spawn_and_bridge(spec);
            drop(permit);
            result
        }
        None => {
            launch_custody.remove_state_dir_if_unowned();
            crate::worker_workspace::remove_unused(&workspace);
            return Err(crate::supervision::WorkerSupervisionError::StoppedBeforeSpawn.into());
        }
    };
    if bridge_result.is_err() {
        launch_custody.remove_state_dir_if_unowned();
        crate::worker_workspace::remove_unused(&workspace);
    }
    let bridge = bridge_result.map_err(classified_bridge)?;
    // Story 16-3 (D-16-3-Q (6)) — guard FIRST. `SpawnedBridge::drop` kills and
    // reaps the child, and struct fields drop in declaration order, so two
    // separate locals would let the bridge kill the child before the guard
    // acted: the guard's signal would prove nothing, and the bridge's SIGKILL
    // landing in `Running` could race the observer into a spurious crash path.
    let mut live = crate::supervision::LiveWorker { binding, bridge };
    let (child, image) = live.bridge.container().ok_or_else(|| {
        maos_kernel_core::lifecycle::cli_wrapper::BridgeError::SandboxRefused(
            "Worker spawn did not produce a T3 container".into(),
        )
    })?;
    let terminal = live.bridge.container_terminal().ok_or_else(|| {
        maos_kernel_core::lifecycle::cli_wrapper::BridgeError::SandboxRefused(
            "Worker spawn did not produce a T3 terminal handle".into(),
        )
    })?;
    let container_id = terminal.container_id().to_owned();
    live.binding.core().attach_container(terminal);
    supervision
        .commit_container_spawn(live.binding.core(), child, image)
        .map_err(|error| classified(WorkerFailureReason::SpawnReport, error))?;
    println!(
        "{}",
        serde_json::json!({
            "event": "host_grant_disposition",
            "attested_image": attested_image,
            "signing_key_id": signing_key_id,
            "granted_tier": format!("{granted_tier:?}"),
            "egress": "enforced",
            "egress_enforced": true,
            "permitted_egress": permitted_egress,
        })
    );
    let child_pid = live.bridge.child_pid();
    println!(
        "{}",
        serde_json::json!({
            "event": "cli_wrapper_loaded",
            "spirit_id": worker_spirit_id,
            "spirit_pid": spirit_pid,
            "granted_tier": format!("{granted_tier:?}"),
            "child_pid": child_pid,
            "container_id": container_id,
            "live": run.live,
            "workspace": workspace.display().to_string(),
        })
    );

    // 8b. The exit observer — on THIS thread, BEFORE the pump. After the pump
    //     starts, the only signal available is EOF on both streams, which the
    //     last pipe holder controls, not the death.
    supervision.watch(live.binding.core(), child_pid);
    // AC3's injected-`?` point, pinned HERE: after the child handle is stored
    // and the observer is running, before the pump. A `?` at this position is
    // the honest test of the RAII guard — the guard must signal the live child,
    // disposition the record and unload the SCB with no explicit `abandon` call
    // anywhere on this path.
    supervision.error_after_watch()?;

    let pump = live.bridge.pump_to_journal(
        &transparency_log,
        spirit_pid,
        "kernel",
        &config.command,
        &["cli-wrapper-run".to_string()],
    );

    let cap_for_revoke = Arc::clone(&capability);
    // D-16-1-V — the revoke closure stays UNCONDITIONAL, at the Worker's real
    // pid: its `CliSubprocessExit` row is kept even when an unload already
    // revoked. The closure is `FnOnce` and is called exactly once.
    let exit = live.bridge.wait_and_finalize(
        &transparency_log,
        spirit_pid,
        Some(capability.audit_sender()),
        move |exit_code| {
            if let Some(tid) = token_id {
                let _ = cap_for_revoke.revoke_cli_subprocess_exit(tid, spirit_pid, exit_code);
            }
        },
    );

    // 8c. Both the completion oracle and classifier consume this finalized
    // bridge exit. T3 completion follows the payload's retained terminal facts:
    // only an available, voluntary payload exit (including exit 0) completes;
    // an intentional PlannedStop cannot complete even if the client exits 0.
    // T2/T1/native completion keeps its historical runtime-client exit mapping.
    // Eligibility is decided under the binding lock by `finish`, so an
    // unload/root stop racing this point can never yield a completion.
    let may_complete = live.binding.finish(&exit);
    let worker_exit = worker_exit_from_finalized_bridge(may_complete, &exit);
    // Story 19-3 (AC2.2, D-19-3-03 A) — the workspace diffed after the exit.
    let workspace_effect =
        crate::worker_workspace::snapshot(&workspace, crate::worker_workspace::WALK_ENTRY_CAP)
            .map(|after| crate::worker_workspace::diff(&workspace_before, &after));
    let workspace_path = workspace.display().to_string();
    let workspace_effect_json = crate::worker_workspace::effect_json(&workspace_effect);

    println!(
        "{}",
        serde_json::json!({
            "event": "cli_wrapper_exit",
            "child_pid": child_pid,
            "stdout_lines": pump.stdout_lines,
            "stderr_lines": pump.stderr_lines,
            "exit_cause": format!("{:?}", exit.cause),
            "is_crash": exit.cause.is_crash(),
        })
    );
    eprintln!(
        "maos run: cli_wrapper '{}' exited ({:?}); {} CliSubprocessOutput row(s) journaled to the Transparency Log",
        config.command,
        exit.cause,
        pump.stdout_lines + pump.stderr_lines
    );
    let mut wc_stdout: Vec<String> = Vec::new();
    let mut wc_stderr: Vec<String> = Vec::new();
    // j1-crosshost-2a AC1.6 — NAMED for what it is. This is the last stdout
    // `CliSubprocessOutput` frame_id, assigned on EVERY stdout row and causally
    // unrelated to the oracle's verdict (which is computed below, at `:1281`).
    // The old name `completion_tl_ref` implied the oracle produced it, so the
    // demo's P4 beat conjoined two unrelated facts and the `tl_ref` half was a
    // null control that was true whenever the worker printed anything at all.
    //
    // It stays UNCONDITIONAL on purpose: the run you most need a citable TL
    // reference for is the one that FAILED. Gating emission on `Completed` would
    // delete the evidence pointer at exactly the moment someone asks what the
    // worker actually printed.
    let mut last_stdout_tl_ref: Option<[u8; 16]> = None;
    // Story 19-1 (D-19-1-07 A) — every stdout row's id, in journal order: the
    // sources an `--epic` distillate cites at this Worker's pid (I11).
    let mut stdout_frame_ids: Vec<[u8; 16]> = Vec::new();
    // Story 16-3 — the read-back filters on the Worker's OWN pid. Every Worker
    // of a root shares `from_spirit_id == "worker"` (the bridge's sender
    // identity), so with two concurrent Workers the old sender filter mixed
    // their output and each verdict was computed partly from the other's rows.
    match transparency_log.query_frames(FrameFilter {
        kind: Some(FrameKind::CliSubprocessOutput),
        spirit_pid: Some(spirit_pid),
        since_ns: Some(worker_run_since_ns),
        ..Default::default()
    }) {
        Ok(rows) => {
            for row in &rows {
                let Ok(v) = serde_json::from_slice::<serde_json::Value>(&row.payload_redacted)
                else {
                    continue;
                };
                let line = v
                    .get("line")
                    .and_then(|s| s.as_str())
                    .unwrap_or("")
                    .to_string();
                match v.get("stream").and_then(|s| s.as_str()) {
                    Some("stdout") => {
                        last_stdout_tl_ref = Some(row.frame_id);
                        stdout_frame_ids.push(row.frame_id);
                        wc_stdout.push(line);
                    }
                    Some("stderr") => wc_stderr.push(line),
                    _ => {}
                }
            }
        }
        Err(e) => {
            eprintln!("maos run: could not read worker output rows for completion: {e}")
        }
    }
    let completion = worker_cli.parse_completion(&wc_stdout, &wc_stderr, worker_exit);
    // Story 19-3 (AC2.3, D-19-3-05 A) — the effect gate, right after the oracle.
    let completion =
        worker_cli::gate_workspace_effect(worker_cli.as_ref(), completion, &workspace_effect);
    println!(
        "{}",
        serde_json::json!({
            "event": "worker_completion",
            "worker_cli": worker_cli.name(),
            "completion": completion.label(),
            "completed": completion.is_completed(),
            "workspace": workspace_path,
            "workspace_effect": workspace_effect_json,
            // Non-secret: the last stdout CliSubprocessOutput frame_id (hex) — the
            // Worker-produced TL reference a digest cites. `null` if none captured.
            // NOT a completion witness: see the declaration above.
            "last_stdout_tl_ref":
                last_stdout_tl_ref.map(|id| id.iter().map(|b| format!("{b:02x}")).collect::<String>()),
        })
    );

    // ── j1-crosshost-2b AC3.4(b) — JOURNAL THE VERDICT ───────────────────────
    //
    // `deferred-work.md` names this story as owner: *"the sealed capture's
    // completion claim cites `last_stdout_tl_ref` (documented in-code as NOT a
    // completion witness) and the oracle verdict itself is println-only, never
    // journaled"*. The `println!` above is the ONLY place the verdict existed, and
    // stdout is not evidence: it is not append-only, not redacted at insert, not
    // in the sealed bundle, and not queryable. So a signed capture could cite a
    // TL reference that is true (a stdout row exists) for a claim it does not
    // support (the oracle's decision), while the decision itself left no trace.
    //
    // This row is that trace. Deliberately narrow:
    //   * `TelemetryEvent` on an EXISTING `FrameKind` — a new kind would be
    //     write-only, which is the defect `journal_completion`'s doc already
    //     records (`maos-audit::kind_to_string` did not map `CliSubprocessOutput`,
    //     so most rows in the signed Tier-2 bundle rendered `unknown`).
    //   * `label()`, never a literal: the SIX-value vocabulary, so a
    //     `not_completed:permission_denied` is journaled as itself.
    //   * `last_stdout_tl_ref` is carried NEXT TO the verdict rather than as it,
    //     with the distinction written into the payload, so a reader joining the
    //     two cannot mistake one for the other again.
    //   * `insert_frame_event` mints its own kernel-side `frame_id` (no
    //     caller-supplied id), so this write cannot collide with a peer-supplied
    //     one and keeps its halt-on-duplicate semantics.
    //   * UNCONDITIONAL, exactly like `last_stdout_tl_ref`: the run you most need
    //     the verdict for is the one that FAILED.
    //   * Story 16-3: at the Worker's REAL pid, so `maos audit query --spirit
    //     worker` resolves it and the verdict sits in the same pid's row set as
    //     the output it judges.
    let verdict_payload = serde_json::json!({
        "event": "worker_completion_verdict",
        "worker_cli": worker_cli.name(),
        "spirit_id": worker_spirit_id,
        "verdict": completion.label(),
        "completed": completion.is_completed(),
        // Story 19-3 (AC2.3) — the effect, journaled beside the verdict it gates.
        "workspace": workspace_path,
        "workspace_effect": workspace_effect_json,
        "last_stdout_tl_ref_is_not_a_completion_witness": true,
        "last_stdout_tl_ref":
            last_stdout_tl_ref.map(|id| id.iter().map(|b| format!("{b:02x}")).collect::<String>()),
    });
    let _logged = transparency_log.insert_frame_event(
        FrameKind::TelemetryEvent,
        spirit_pid,
        None,
        "worker.completion-verdict",
        verdict_payload.to_string().as_bytes(),
        maos_domain::invariants::i3::FrameOrigin::Kernel,
    );

    // AC3.10 — return the typed oracle outcome. The topology caller emits
    // `TaskComplete` only for `WorkerCompletion::Completed`; a crash or missing
    // marker must leave the delegation in flight and fail the run. Story 19-1
    // (D-19-1-07 A) — with the Worker's pid and the stdout rows it journaled.
    Ok(WorkerRun {
        completion,
        spirit_pid,
        stdout_frame_ids,
        stderr_lines: wc_stderr.len(),
        last_stdout_tl_ref,
    })
}

/// Story 19-1 (D-19-1-07 A) — what one [`run_cli_wrapper_manifest`] produced:
/// the oracle's verdict, the Worker's real SCB pid and the ids of the stdout
/// `CliSubprocessOutput` rows journaled at that pid during this run. The
/// `--epic` loop distils those rows at that pid (I11 citer authorization).
#[cfg(feature = "network")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerRun {
    pub completion: worker_cli::WorkerCompletion,
    pub spirit_pid: u32,
    pub stdout_frame_ids: Vec<[u8; 16]>,
    pub stderr_lines: usize,
    pub last_stdout_tl_ref: Option<[u8; 16]>,
}

#[cfg(all(test, feature = "network"))]
mod resource_policy_tests {
    use super::resolve_worker_caps;
    use maos_kernel_core::capability::cap_policy::PolicyTable;
    use maos_manifest::{ResolvedCaps, ResourceCaps};
    use std::sync::Arc;

    #[test]
    fn classified_failure_exposes_only_a_fixed_code() {
        let error = super::classified(super::WorkerFailureReason::Workspace, "secret path");
        let reason = super::WorkerFailureReason::from_error(&error);
        assert_eq!(reason.code(), "workspace");
        assert!(!reason.code().contains("secret"));
        assert_eq!(
            super::WorkerFailureReason::from_error(&std::io::Error::other("secret")).code(),
            "other"
        );
    }

    #[test]
    fn bridge_detail_does_not_disclose_runtime_output() {
        use maos_kernel_core::lifecycle::cli_wrapper::BridgeError;
        let known = super::classified_bridge(BridgeError::SandboxRefused(
            "/fixture: sandbox setup failed: T3 launch refused at init for container secret: init failed".into(),
        ));
        assert_eq!(
            super::WorkerFailureReason::detail_from_error(&known),
            Some("SandboxRefused: sandbox setup failed: T3 launch refused at init")
        );
        let unknown = super::classified_bridge(BridgeError::SandboxRefused(
            "/fixture: T3 registry manifest inspection failed unexpectedly: secret".into(),
        ));
        assert_eq!(
            super::WorkerFailureReason::detail_from_error(&unknown),
            Some("SandboxRefused: T3 registry manifest inspection failed")
        );
        let unknown = super::classified_bridge(BridgeError::SandboxRefused("secret".into()));
        assert_eq!(
            super::WorkerFailureReason::detail_from_error(&unknown),
            Some("SandboxRefused")
        );
        let io =
            super::classified_bridge(BridgeError::Io(format!("{}\t\nsecret", "x".repeat(300))));
        let detail = super::WorkerFailureReason::detail_from_error(&io).unwrap();
        assert_eq!(detail.chars().count(), 240);
        assert!(!detail.contains("secret"));
        assert!(!detail.chars().any(|c| c.is_ascii_control()));
    }

    #[test]
    fn launch_gate_bounds_and_releases_permits() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let gate = super::LaunchGate::new();
        let start = std::sync::Barrier::new(16);
        let active = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..16 {
                scope.spawn(|| {
                    start.wait();
                    let _permit = gate.acquire(|| false).unwrap();
                    let count = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(count, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    active.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        assert!(peak.load(Ordering::SeqCst) <= super::MAX_CONCURRENT_LAUNCHES);
        assert_eq!(active.load(Ordering::SeqCst), 0);

        let failure = || -> Result<(), ()> {
            let _permit = gate.acquire(|| false).unwrap();
            Err(())
        };
        assert!(failure().is_err());
        assert!(std::panic::catch_unwind(|| {
            let _permit = gate.acquire(|| false).unwrap();
            panic!("launch failed");
        })
        .is_err());
        let permits: Vec<_> = (0..super::MAX_CONCURRENT_LAUNCHES)
            .map(|_| gate.acquire(|| false).unwrap())
            .collect();
        assert!(gate.acquire(|| true).is_none());
        drop(permits);
        assert!(gate.acquire(|| false).is_some());
    }

    fn set_resource_floor(policy: &PolicyTable, floor: ResourceCaps) {
        let mut snapshot = (*policy.inner().load_full()).clone();
        snapshot.operator_policy.resource_cap_floor = Some(floor);
        policy.inner().store(Arc::new(snapshot));
    }

    #[test]
    fn worker_caps_resolve_each_dimension_from_the_live_policy_snapshot() {
        let manifest: toml::Value = toml::from_str(
            "[resources]\ncpu_max_pct = 20\nmemory_max_mb = 256\nfd_max = 32\npids_max = 80\n",
        )
        .expect("parse resource manifest");
        let policy = PolicyTable::new();

        set_resource_floor(
            &policy,
            ResourceCaps {
                cpu_max_pct: Some(10),
                memory_max_mb: Some(512),
                fd_max: Some(64),
                pids_max: Some(40),
            },
        );

        assert_eq!(
            resolve_worker_caps(&manifest, &policy).expect("resolve current policy"),
            ResolvedCaps {
                cpu_max_pct: Some(10),
                memory_max_mb: Some(256),
                fd_max: Some(32),
                pids_max: Some(40),
            },
            "operator and manifest caps must win independently across all dimensions"
        );

        set_resource_floor(
            &policy,
            ResourceCaps {
                cpu_max_pct: Some(30),
                memory_max_mb: Some(128),
                fd_max: Some(16),
                pids_max: Some(100),
            },
        );
        assert_eq!(
            resolve_worker_caps(&manifest, &policy).expect("resolve updated policy"),
            ResolvedCaps {
                cpu_max_pct: Some(20),
                memory_max_mb: Some(128),
                fd_max: Some(16),
                pids_max: Some(80),
            },
            "each launch must read the latest policy snapshot rather than a frozen boot value"
        );
    }
}

#[cfg(all(test, feature = "network", unix))]
mod budget_subject_tests {
    use super::{gate_cli_worker, unbound_providers};
    use crate::budget_gate::{BudgetGate, RefusalMode, UNCONFIGURED};
    use crate::budget_policy::BudgetPolicy;
    use crate::egress_usage::ProviderKind;
    use maos_domain::host_grant::EgressDestination;
    use maos_kernel_core::iac::transparency_log::TransparencyLogAdapter;
    use std::sync::Arc;

    fn gate(mode: RefusalMode) -> BudgetGate {
        let policy = BudgetPolicy::parse(
            &serde_json::json!({
                "version": 1, "delta_ms": 1000, "max_admissions": 10, "max_outstanding": 10,
                "max_attempt_micro_usd": 100,
                "prices": [{"provider": "anthropic", "model": "m", "in_micro_per_1k": 1,
                            "out_micro_per_1k": 1, "max_input_tokens": 1000, "default": true}],
                "budgets": [{"spirit": "reviewer-cli", "limit_micro_usd": 5}],
            })
            .to_string(),
        )
        .unwrap();
        BudgetGate::new(Some(Arc::new(policy)), mode)
    }

    fn identity(name: &str) -> (String, String) {
        (name.to_owned(), "1.0.0".to_owned())
    }

    /// AC2: only a schema-2 Worker whose class name has an entry carries a budget subject.
    #[test]
    fn the_gate_returns_the_subject_only_for_a_budgeted_schema_2_worker() {
        let log = TransparencyLogAdapter::open_in_memory(0x3557);
        let refuse = gate(RefusalMode::Refuse);
        assert_eq!(
            gate_cli_worker(&refuse, Some(&identity("reviewer-cli")), &log).unwrap(),
            Some("reviewer-cli".to_owned())
        );
        let warn = gate(RefusalMode::Warn);
        assert_eq!(
            gate_cli_worker(&warn, Some(&identity("unlisted-cli")), &log).unwrap(),
            None,
            "a warn-unbudgeted Worker has no subject"
        );
        assert_eq!(gate_cli_worker(&warn, None, &log).unwrap(), None);
        assert_eq!(gate_cli_worker(&UNCONFIGURED, None, &log).unwrap(), None);
        assert!(
            gate_cli_worker(&refuse, Some(&identity("unlisted-cli")), &log).is_err(),
            "a refusal is still a refusal"
        );
        // A schema-1 Worker never consults the policy, even for an entry spelled like its subject.
        assert_eq!(gate_cli_worker(&refuse, None, &log).ok().flatten(), None);
    }

    fn destination(host: &str) -> EgressDestination {
        format!("{host}:443").try_into().unwrap()
    }

    /// Question 5 B: a budgeted Worker is warned about each reachable provider its grant binds no
    /// model for; an unbudgeted Worker, an unreachable provider and a bound one are not.
    #[test]
    fn a_budgeted_worker_is_warned_about_a_reachable_provider_with_no_bound_model() {
        let both = [
            destination("api.anthropic.com"),
            destination("api.openai.com"),
        ];
        let anthropic_only = [destination("api.anthropic.com")];
        let bound = vec![(ProviderKind::Anthropic, "m".to_owned())];
        assert_eq!(
            unbound_providers(Some("reviewer-cli"), &both, &both, &bound),
            ["openai"]
        );
        assert_eq!(
            unbound_providers(Some("reviewer-cli"), &both, &both, &[]),
            ["anthropic", "openai"]
        );
        assert!(unbound_providers(Some("reviewer-cli"), &anthropic_only, &both, &bound).is_empty());
        assert!(
            unbound_providers(Some("reviewer-cli"), &both, &anthropic_only, &bound).is_empty(),
            "a destination the grant does not permit is unreachable"
        );
        assert!(unbound_providers(None, &both, &both, &[]).is_empty());
    }
}
