//! Story 36.5 — `maosctl audit status` (E36-REQ-42, -76, -128): a door verb (`GET
//! /v1/audit/status`, a read: no operation id, no completion row) with an offline fallback that
//! reads the files and writes nothing at all.
//!
//! The composition itself is `TransparencyLogAdapter::retention_status` in `maos-iac`; this module
//! gathers what the log does not know (the policy, the audit key, the legal holds) and prints. A
//! status that could not read something says so and does not read `bounded`: the exit code is 0
//! for `bounded` and `unbounded_unset`, 1 for every other state, and 2 when the log itself cannot
//! be opened.
//!
//! **Where the policy comes from.** The Host copies the keys of its file into its environment at
//! boot, so the Host's own status reads its environment. A process that answers for a stopped Host
//! has not: it reads the Host file given with `--config` (under any `MAOS_AUDIT_*` variable that
//! is set, as boot does), and with no file it says the policy is not known.

use std::path::Path;
// maos-control: audit_retention

use std::process::ExitCode;
use std::sync::Arc;

use maos_iac::adapter::transparency_log::{StatusInputs, TransparencyLogAdapter};

use crate::audit_rotation::{
    RotationPolicy, DEFAULT_ROTATE_BYTES, DEFAULT_ROTATE_DAYS, DUE_GATE_MIN_GAP, ENV_KEEP_DAYS,
    ENV_ROTATE_BYTES, ENV_ROTATE_DAYS,
};
use crate::door_client::{self, DoorError, DEFAULT_ROUTE_BUDGET};

fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos() as u64)
}

/// Whether the audit key can be read now (`MAOS_AUDIT_KEY`, then the default location).
///
/// # Errors
/// The text `DaemonSealer::from_host` refuses with.
pub fn key_probe() -> Result<(), String> {
    maos_domain::audit_key::load_audit_key_seed(&None)
        .map(|_seed| ())
        .map_err(|error| format!("operator audit key unavailable: {error}"))
}

/// Where a status reads the retention policy from.
#[derive(Debug, Clone, Copy)]
pub enum PolicySource<'a> {
    /// This process's environment (the Host, which applied its file at boot).
    Environment,
    /// The `[host]` table of this Host file, under a set variable.
    HostFile(&'a Path),
    /// No Host file was found: the policy is not known.
    Unknown,
}

/// The policy a Host file sets, a set `MAOS_AUDIT_*` variable winning over its key, as at boot.
///
/// # Errors
/// The file cannot be read or parsed, or a value is refused (below the floor, not a number).
pub fn policy_from_file(
    file: &Path,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<RotationPolicy, String> {
    let text =
        std::fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))?;
    let root: toml::Value = toml::from_str(&text)
        .map_err(|error| format!("{}: not a Host file: {error}", file.display()))?;
    let host = root.get("host");
    let key = |name: &str| -> Option<String> {
        let value = host?.get(name)?;
        match value {
            toml::Value::Integer(number) => Some(number.to_string()),
            toml::Value::String(text) => Some(text.clone()),
            _ => None,
        }
    };
    let lookup = |name: &str| -> Option<String> {
        env(name).filter(|v| !v.is_empty()).or_else(|| match name {
            ENV_ROTATE_BYTES => key("audit_rotate_bytes"),
            ENV_ROTATE_DAYS => key("audit_rotate_days"),
            ENV_KEEP_DAYS => key("audit_keep_days"),
            _ => None,
        })
    };
    RotationPolicy::from_lookup(&lookup)
}

/// The inputs of a status in this process.
#[must_use]
pub fn status_inputs(
    legal_holds: Result<Vec<String>, String>,
    rotation_refusal: Option<String>,
    source: PolicySource<'_>,
) -> StatusInputs {
    let (policy, unknown) = match source {
        PolicySource::Environment => (RotationPolicy::from_env(), None),
        PolicySource::HostFile(file) => {
            (policy_from_file(file, &|name| std::env::var(name).ok()), None)
        }
        PolicySource::Unknown => (
            Ok(RotationPolicy::default()),
            Some(
                "no Host answered and no Host file was given (--config <host.toml>): audit_keep_days is not known, so the status cannot say whether anything expires"
                    .to_owned(),
            ),
        ),
    };
    let (keep_days, rotate_bytes, rotate_days) = match policy {
        Ok(policy) => (
            Ok(policy.keep_days),
            policy.rotate_bytes,
            policy.rotate_days,
        ),
        Err(why) => (Err(why), DEFAULT_ROTATE_BYTES, DEFAULT_ROTATE_DAYS),
    };
    StatusInputs {
        keep_days,
        policy_unknown: unknown,
        rotate_bytes,
        rotate_days,
        due_gate_secs: DUE_GATE_MIN_GAP.as_secs(),
        now_ns: now_ns(),
        key: key_probe(),
        legal_holds,
        rotation_refusal,
    }
}

/// The status of `tl` as the body the door answers and the command prints. It writes nothing:
/// removing the partial exports of dead exporters is left to the Host (at its start and at every
/// scrub) and to the next export; a read verb does not delete.
#[must_use]
pub fn compose(tl: &TransparencyLogAdapter, inputs: &StatusInputs) -> serde_json::Value {
    let mut body = tl.retention_status(inputs).to_json();
    // Story 37.4: what outside witnesses have seen. It never changes the retention state.
    let (witness, lines) = tl.witness_status().unwrap_or_else(|error| {
        (
            serde_json::json!({ "witness_status": "unreadable" }),
            vec![format!("the witness state cannot be read: {error}")],
        )
    });
    body["witness"] = witness;
    if let Some(summary) = body["summary"].as_array_mut() {
        summary.extend(lines.into_iter().map(serde_json::Value::String));
    }
    body
}

/// Whether a state is one the operator may leave alone.
fn state_is_clear(state: &str) -> bool {
    matches!(state, "bounded" | "unbounded_unset")
}

/// Print a status body: the JSON on standard output, the plain-words summary on standard error.
/// The exit code follows the state.
pub fn print_body(body: &serde_json::Value) -> ExitCode {
    println!("{body}");
    for line in body["summary"].as_array().into_iter().flatten() {
        if let Some(text) = line.as_str() {
            eprintln!("maosctl: audit status — {text}");
        }
    }
    match body["retention_state"].as_str() {
        Some(state) if state_is_clear(state) => ExitCode::SUCCESS,
        _ => ExitCode::from(1),
    }
}

/// `maosctl audit status [--config <host.toml>]`.
pub(crate) fn status(config: Option<&Path>) -> ExitCode {
    match door_client::resolve_door() {
        Ok(door) => match door_client::exchange(
            &door,
            "GET",
            "/v1/audit/status",
            None,
            DEFAULT_ROUTE_BUDGET,
        ) {
            Ok(response) if response.status == 200 => print_body(&response.body_json()),
            Ok(response) => door_client::map_response("audit status", response),
            Err(DoorError::ConnectRefused) => offline(config),
            Err(error) => door_client::map_error("audit status", error),
        },
        Err(DoorError::NotInitialized(_)) => offline(config),
        Err(error) => door_client::map_error("audit status", error),
    }
}

fn fail(why: impl std::fmt::Display) -> ExitCode {
    eprintln!("maosctl: audit status — {why}");
    ExitCode::from(2)
}

/// The legal holds, read read-only from the resolved log and the Host-global one.
fn holds_offline() -> Result<Vec<String>, String> {
    let resolved = crate::subcommands::default_transparency_log_path();
    let global = maos_audit::default_transparency_log_path();
    let mut paths = vec![resolved];
    if global != paths[0] {
        paths.push(global);
    }
    let mut principals = Vec::new();
    for path in &paths {
        let rows = maos_audit::list_legal_holds_readonly(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        principals.extend(rows.into_iter().map(|row| row.principal_id));
    }
    principals.sort();
    principals.dedup();
    Ok(principals)
}

fn offline(config: Option<&Path>) -> ExitCode {
    let path = crate::subcommands::default_transparency_log_path();
    if !path.is_file() {
        return fail(format!("no Transparency Log at {}", path.display()));
    }
    // Read-only: a status must answer on a read-only disk and must not initialise anything.
    let tl = match TransparencyLogAdapter::open_read_only(&path) {
        Ok(tl) => tl,
        Err(error) => return fail(format!("cannot open {}: {error}", path.display())),
    };
    if let Some(dir) = path.parent() {
        crate::witness_cli::configure_for_reading(&tl, dir, config, "status");
    }
    let source = config.map_or(PolicySource::Unknown, PolicySource::HostFile);
    let inputs = status_inputs(holds_offline(), None, source);
    if inputs.key.is_ok() {
        // So the expiry outlook judges the key as a Host that holds it would.
        let _ = crate::audit_rotation::install_sealer(&tl);
        if let Some(dir) = path.parent() {
            if let Ok(signer) = crate::evidence::host_evidence_signer(dir) {
                let _ = tl.install_evidence_signer(Arc::new(signer) as _);
            }
        }
    }
    eprintln!("maosctl: audit status — no Host answered; reading the files");
    print_body(&compose(&tl, &inputs))
}
