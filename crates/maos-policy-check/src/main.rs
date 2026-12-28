#![forbid(unsafe_code)]

//! `policy-check analyse --policy FILE --matrix FILE --matrix-sha256 HEX [--solver FILE]
//! [--schema FILE] [--timeout-ms N]`
//!
//! Prints one JSON report on stdout and exits with the exit code of its `result`
//! (`maos_policy_check::Class::exit_code`): `0` only for `safe`. A usage error exits `2`.
//! Beside the report it prints `policy_sha256`, the SHA-256 of the policy bytes this run read, and
//! `analyser_version`: the Host (Story 43.13) activates only the bytes whose digest the report names.
//!
//! The solver comes from `--solver` or `POLICY_CHECK_CVC5`, as an ABSOLUTE path. Its expected
//! digest is the pin of this platform in `pins.json`; there is no flag to change it.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use serde::Serialize;

use maos_policy_check::pins::{pins, sha256_hex};
use maos_policy_check::{analyse, Class, Config, Inputs, MatrixFile, Report};

const SOLVER_ENV: &str = "POLICY_CHECK_CVC5";
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Default)]
struct Args {
    command: String,
    policy: Option<PathBuf>,
    matrix: Option<PathBuf>,
    matrix_sha256: Option<String>,
    solver: Option<PathBuf>,
    schema: Option<PathBuf>,
    timeout_ms: Option<u64>,
}

fn parse_args() -> Result<Args, String> {
    let mut args = std::env::args().skip(1);
    let mut parsed = Args {
        command: args.next().ok_or("missing command: analyse")?,
        ..Args::default()
    };
    while let Some(flag) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match flag.as_str() {
            "--policy" => parsed.policy = Some(value("--policy")?.into()),
            "--matrix" => parsed.matrix = Some(value("--matrix")?.into()),
            "--matrix-sha256" => parsed.matrix_sha256 = Some(value("--matrix-sha256")?),
            "--solver" => parsed.solver = Some(value("--solver")?.into()),
            "--schema" => parsed.schema = Some(value("--schema")?.into()),
            "--timeout-ms" => {
                parsed.timeout_ms = Some(
                    value("--timeout-ms")?
                        .parse()
                        .map_err(|_| "--timeout-ms is not a number".to_owned())?,
                );
            }
            other => return Err(format!("unknown flag {other}")),
        }
    }
    Ok(parsed)
}

/// What is printed: the report, the digest of the policy bytes it is about and the analyser's version.
#[derive(Serialize)]
struct Printed<'a> {
    #[serde(flatten)]
    report: &'a Report,
    policy_sha256: &'a str,
    analyser_version: &'a str,
}

fn print(report: &Report, policy_sha256: &str, analyser_version: &str) -> ExitCode {
    let printed = Printed {
        report,
        policy_sha256,
        analyser_version,
    };
    match serde_json::to_string(&printed) {
        Ok(json) => println!("{json}"),
        // A report that cannot be written is not a pass.
        Err(_) => return ExitCode::from(Class::Inconclusive.exit_code()),
    }
    ExitCode::from(report.result.exit_code())
}

fn solver_path(args: &Args) -> Option<PathBuf> {
    args.solver
        .clone()
        .or_else(|| std::env::var_os(SOLVER_ENV).map(PathBuf::from))
}

fn run() -> Result<ExitCode, String> {
    let args = parse_args()?;
    let pins = pins()?;
    match args.command.as_str() {
        "analyse" => {
            let policy_path = args.policy.as_ref().ok_or("--policy is required")?;
            let policy_text = std::fs::read_to_string(policy_path)
                .map_err(|error| format!("cannot read the policy: {error}"))?;
            let schema_text = match &args.schema {
                Some(path) => Some(
                    std::fs::read_to_string(path)
                        .map_err(|error| format!("cannot read the schema: {error}"))?,
                ),
                None => None,
            };
            let solver = match (solver_path(&args), pins.solver_sha256()) {
                (Some(path), Ok(sha)) => Some((path, sha.to_owned())),
                _ => None,
            };
            let matrix = match (&args.matrix, &args.matrix_sha256) {
                (Some(path), Some(sha256)) => Some(MatrixFile { path, sha256 }),
                _ => None,
            };
            let policy_sha256 = sha256_hex(policy_text.as_bytes());
            let version = format!(
                "policy-check {} cedar-policy 4.16.0 cvc5 {}",
                env!("CARGO_PKG_VERSION"),
                pins.cvc5.version
            );
            let inputs = Inputs {
                policy_text: &policy_text,
                matrix,
                schema_text: schema_text.as_deref(),
            };
            let Some((solver, solver_sha256)) = solver else {
                // No solver to name, so the solver-independent refusals are still reported
                // first by running the analysis with a path that cannot exist.
                let config = Config {
                    solver: PathBuf::from("/nonexistent/cvc5"),
                    solver_sha256: String::new(),
                    timeout: DEFAULT_TIMEOUT,
                };
                return Ok(print(&analyse(&config, &inputs), &policy_sha256, &version));
            };
            let config = Config {
                solver,
                solver_sha256,
                timeout: args
                    .timeout_ms
                    .map_or(DEFAULT_TIMEOUT, Duration::from_millis),
            };
            Ok(print(&analyse(&config, &inputs), &policy_sha256, &version))
        }
        other => Err(format!("unknown command {other}")),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(message) => {
            eprintln!("policy-check: {message}");
            ExitCode::from(2)
        }
    }
}
