//! Story 36.5 — `maosctl audit status` (E36-REQ-42, -76, -128): a door verb (`GET
//! /v1/audit/status`, a read: no operation id, no completion row) with an offline fallback that
//! reads the files and writes nothing but the stale export partials of dead exporters.
//!
//! The composition itself is `TransparencyLogAdapter::retention_status` in `maos-iac`; this module
//! gathers what the log does not know (the policy as this process resolves it, the audit key, the
//! legal holds) and prints. A status that could not read something says so and does not read
//! `bounded`: the exit code is 0 for `bounded` and `unbounded_unset`, 1 for every other state, and
//! 2 when the log itself cannot be opened.

use std::process::ExitCode;
use std::sync::Arc;

use maos_iac::adapter::transparency_log::{StatusInputs, TransparencyLogAdapter};

use crate::audit_rotation::{RotationPolicy, DEFAULT_ROTATE_BYTES, DEFAULT_ROTATE_DAYS};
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

/// The inputs of a status in this process: the policy from the environment (the Host file's keys
/// reach it as the same names), the key probe and the holds the caller read.
#[must_use]
pub fn status_inputs(
    legal_holds: Result<Vec<String>, String>,
    rotation_refusal: Option<String>,
) -> StatusInputs {
    let (keep_days, rotate_bytes, rotate_days) = match RotationPolicy::from_env() {
        Ok(policy) => (Ok(policy.keep_days), policy.rotate_bytes, policy.rotate_days),
        Err(why) => (Err(why), DEFAULT_ROTATE_BYTES, DEFAULT_ROTATE_DAYS),
    };
    StatusInputs {
        keep_days,
        rotate_bytes,
        rotate_days,
        now_ns: now_ns(),
        key: key_probe(),
        legal_holds,
        rotation_refusal,
    }
}

/// The status of `tl` as the body the door answers and the command prints, after the stale
/// partials of dead exporters were removed (left to this story by 36.3): a removal that fails is
/// named in the body and changes nothing else (a read-only disk still answers).
#[must_use]
pub fn compose(tl: &TransparencyLogAdapter, inputs: &StatusInputs) -> serde_json::Value {
    let partials = match tl.remove_stale_export_partials() {
        Ok(removed) => serde_json::json!({ "removed_exporters": removed }),
        Err(error) => serde_json::json!({ "removed_exporters": 0, "error": error.to_string() }),
    };
    let mut body = tl.retention_status(inputs).to_json();
    body["export_partials"] = partials;
    body
}

/// Whether a state is one the operator may leave alone.
fn state_is_clear(state: &str) -> bool {
    matches!(state, "bounded" | "unbounded_unset")
}

/// Print a status body: the JSON on standard output, the plain-words summary on standard error.
/// The exit code follows the state.
#[must_use]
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

/// `maosctl audit status`.
pub(crate) fn status() -> ExitCode {
    match door_client::resolve_door() {
        Ok(config) => match door_client::exchange(
            &config,
            "GET",
            "/v1/audit/status",
            None,
            DEFAULT_ROUTE_BUDGET,
        ) {
            Ok(response) if response.status == 200 => print_body(&response.body_json()),
            Ok(response) => door_client::map_response("audit status", response),
            Err(DoorError::ConnectRefused) => offline(),
            Err(error) => door_client::map_error("audit status", error),
        },
        Err(DoorError::NotInitialized(_)) => offline(),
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

fn offline() -> ExitCode {
    let path = crate::subcommands::default_transparency_log_path();
    if !path.is_file() {
        return fail(format!("no Transparency Log at {}", path.display()));
    }
    // Read-only: a status must answer on a read-only disk and must not initialise anything.
    let tl = match TransparencyLogAdapter::open_read_only(&path) {
        Ok(tl) => tl,
        Err(error) => return fail(format!("cannot open {}: {error}", path.display())),
    };
    let inputs = status_inputs(holds_offline(), None);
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
