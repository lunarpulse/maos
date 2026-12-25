//! Story 36.5 — the Host's `audit status` door verb (`GET /v1/audit/status`).
//!
//! The composition is `maos_cli::audit_status` over `TransparencyLogAdapter::retention_status`;
//! this module adds what only the running Host knows: the refusal its rotation task is in right
//! now (the audit key is probed on its own, so a missing key is not named twice).

use maos_iac::adapter::transparency_log::TransparencyLogAdapter;

/// The status body of `tl`, read while the Host runs. A condition that cannot be read is inside
/// the body (`unreadable`, state `degraded_unreadable`); nothing here reads healthy by default.
///
/// # Errors
/// Never today: every failed read is part of the body. The `Result` is the door's shape.
pub fn door_status(tl: &TransparencyLogAdapter) -> Result<serde_json::Value, String> {
    let refusal = crate::audit_rotation::current_refusal()
        .filter(|reason| !reason.starts_with(crate::audit_rotation::KEY_REFUSAL_PREFIX));
    let inputs = maos_cli::audit_status::status_inputs(tl.legal_hold_principals(), refusal);
    Ok(maos_cli::audit_status::compose(tl, &inputs))
}
