//! Paths every `maos` root resolves the same way, shared by the composition root and the
//! read-only `maos preflight` (story 35.7), so neither can open a different file than the other.

use std::path::PathBuf;

/// The path of the Host's Transparency Log: the tenant-mode path when a team and a collective are
/// configured, else the default under the MAOS home.
///
/// # Errors
/// The tenant mode names an invalid or unsafe path.
pub fn transparency_log_path() -> Result<PathBuf, String> {
    let home_team = std::env::var("MAOS_LOOM_HOME_TEAM").ok();
    let path = maos_audit::transparency_log_path_for_tenant_mode(
        std::env::var_os("MAOS_LOOM_POSTGRES").is_some(),
        home_team.as_deref(),
    )
    .map_err(|error| format!("invalid tenant Transparency Log path: {error}"))?;
    maos_audit::validate_transparency_log_path(&path)
        .map_err(|error| format!("unsafe tenant Transparency Log path: {error}"))?;
    Ok(path)
}
