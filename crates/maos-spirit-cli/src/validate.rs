//! `maos-spirit validate --manifest <m> --artifact <a> [--json]` (Story 22-7): what would the Host refuse?
//! The package is signed in memory with a per-call ephemeral key (no registry, daemon or key file; nothing is
//! written); the checks are `maos_registry::validate`. Exit 0 admissible, 1 refused, 2 unreadable input or policy.
//! That result does not guarantee launch on a Host: the text output says so and names `--host`.
//!
//! `maos-spirit validate --host <host.toml> --package <signed package>` (Story 35.7) gives the verdict
//! the Host gives: it runs `maos preflight --config <host.toml> --package <signed package>` from the same
//! installation (the `maos` named by `MAOS_BIN_PATH`, else the sibling of this executable, never `PATH`),
//! prints its JSON and exits with its exit code (0 accepted, 1 held or refused, 2 unreadable input).

use std::path::PathBuf;

use clap::Parser;
use maos_domain::ports::registry::{SignedPackage, SpiritId};
use maos_registry::client::RegistryClientConfig;
use maos_registry::validate::ValidationReport;
use ring::rand::{SecureRandom, SystemRandom};

use crate::errors::CliError;
use crate::{publish, signing};

/// Arguments of the `validate` subcommand.
#[derive(Parser, Debug, Clone)]
pub struct ValidateArgs {
    /// Path to the Spirit manifest TOML.
    #[arg(long, required_unless_present_any = ["host", "package"], requires = "artifact")]
    manifest: Option<PathBuf>,
    /// Path to the built component (`dist/spirit.wasm`).
    #[arg(long, required_unless_present_any = ["host", "package"], requires = "manifest")]
    artifact: Option<PathBuf>,
    /// Print the report as JSON.
    #[arg(long, default_value_t = false)]
    json: bool,
    /// Judge a signed package against this Host file, as `maos serve` would at boot (runs
    /// `maos preflight --config <host.toml> --package <signed package>`).
    #[arg(long)]
    host: Option<PathBuf>,
    /// The signed package JSON to judge (`maos-spirit publish --dry-run --output <file>` writes one).
    #[arg(long)]
    package: Option<PathBuf>,
}

/// What `--host` with an unsigned manifest/artifact pair says: the Host's first launch gates need a
/// publisher, and the pair has none.
const UNSIGNED_PAIR: &str = "--host judges a signed package: the publisher pin is a launch gate, \
and an unsigned --manifest/--artifact pair has no publisher; build one with `maos-spirit publish \
--dry-run --output <file>` and pass it as --package";

/// The `maos` this installation runs: `MAOS_BIN_PATH`, else the sibling of this executable. `PATH`
/// is never searched: it can name another version of the Host.
fn maos_binary() -> Result<PathBuf, String> {
    if let Some(explicit) = std::env::var_os("MAOS_BIN_PATH") {
        let explicit = PathBuf::from(explicit);
        // A bare name would make `Command::new` search `PATH`, which can name another version.
        if !explicit.is_absolute() {
            return Err(format!(
                "MAOS_BIN_PATH must be an absolute path (got {}): a bare name would be searched on PATH",
                explicit.display()
            ));
        }
        return Ok(explicit);
    }
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this executable: {e}"))?;
    let sibling = exe.parent().map(|dir| dir.join("maos"));
    sibling.filter(|path| path.exists()).ok_or_else(|| {
        "cannot find `maos`: set MAOS_BIN_PATH, or install maos-spirit beside maos (PATH is never searched)"
            .to_owned()
    })
}

/// Relay `maos preflight` and give its output and exit code through.
fn relay_preflight(host: &std::path::Path, package: &std::path::Path) -> Result<i32, String> {
    use std::io::Write;
    let maos = maos_binary()?;
    // Captured and written back, so neither side blocks on a full pipe under a capturing harness.
    let output = std::process::Command::new(&maos)
        .arg("preflight")
        .arg("--config")
        .arg(host)
        .arg("--package")
        .arg(package)
        .output()
        .map_err(|e| format!("cannot run {}: {e}", maos.display()))?;
    std::io::stdout()
        .write_all(&output.stdout)
        .map_err(|e| e.to_string())?;
    std::io::stderr()
        .write_all(&output.stderr)
        .map_err(|e| e.to_string())?;
    // A child that ended on a signal gave no verdict: unreadable, never accepted.
    Ok(output.status.code().unwrap_or(2))
}

/// The in-memory package `validate` checks, signed with a key generated for this call only.
pub fn ephemeral_package(manifest: Vec<u8>, artifact: Vec<u8>) -> Result<SignedPackage, CliError> {
    let mut seed = [0u8; 32];
    SystemRandom::new()
        .fill(&mut seed)
        .map_err(|_| CliError::SigningKeyDerive("system RNG unavailable".into()))?;
    let (pubkey, pair) = signing::derive_keypair(&seed)?;
    // A manifest with no readable identity still gets a package: the checks report why.
    let (id, version) = signing::extract_spirit_id_and_version(&manifest).unwrap_or_default();
    publish::sign_package(
        &pair,
        pubkey,
        manifest,
        artifact,
        SpiritId(id),
        version,
        None,
    )
}

/// Signs the in-memory package and runs every check.
pub fn validate_bytes(
    manifest: Vec<u8>,
    artifact: Vec<u8>,
    cfg: Option<&RegistryClientConfig>,
) -> Result<ValidationReport, CliError> {
    let pkg = ephemeral_package(manifest, artifact)?;
    Ok(maos_registry::validate::validate(&pkg, cfg))
}

fn render(report: &ValidationReport) -> String {
    let show = |value: Option<&str>| value.unwrap_or("-").to_owned();
    let mut out = format!(
        "spirit: {} {}\nform: {}\neffective tier: {}\nsandbox tier floor: {}\n",
        report.spirit_id,
        report.version,
        report.form,
        show(report.effective_tier),
        show(report.sandbox_tier_floor),
    );
    out.push_str(if report.admissible() {
        "result: admissible (install gate, boot gate and component shape)\n"
    } else {
        "result: refused\n"
    });
    out.push_str(
        "note: this result does not guarantee launch on a Host; use --host <host.toml> --package <signed package> for the Host's verdict\n",
    );
    for finding in &report.findings {
        out += &format!(
            "  [{}] {}: {}\n",
            finding.check, finding.code, finding.detail
        );
    }
    out
}

fn try_run(args: &ValidateArgs) -> Result<i32, String> {
    if args.host.is_some() || args.package.is_some() {
        if args.manifest.is_some() || args.artifact.is_some() {
            return Err(UNSIGNED_PAIR.into());
        }
        let (Some(host), Some(package)) = (&args.host, &args.package) else {
            return Err("--host and --package go together".into());
        };
        return relay_preflight(host, package);
    }
    let (Some(manifest), Some(artifact)) = (&args.manifest, &args.artifact) else {
        unreachable!("clap requires --manifest and --artifact without --host");
    };
    let (manifest, artifact) =
        publish::read_inputs(manifest, artifact).map_err(|e| e.to_string())?;
    let cfg =
        maos_registry::install::operator_config().map_err(|e| format!("operator policy: {e}"))?;
    let report = validate_bytes(manifest, artifact, Some(&cfg)).map_err(|e| e.to_string())?;
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
        );
    } else {
        print!("{}", render(&report));
    }
    Ok(i32::from(!report.admissible()))
}

/// Runs the verb and returns its exit code.
pub fn run(args: ValidateArgs) -> i32 {
    try_run(&args).unwrap_or_else(|error| {
        eprintln!("maos-spirit validate: {error}");
        2
    })
}
