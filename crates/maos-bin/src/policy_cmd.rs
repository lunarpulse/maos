#![forbid(unsafe_code)]

//! `maos policy approve --policy <file> --matrix <file> [--analyser <policy-check>] [--solver <cvc5>]`
//! (story 43.13, R14): the local offline command that analyses an operator policy against the
//! approval matrix and, only if the analysis passes, records the approved snapshot the Host boots from.
//!
//! It is not a door verb, needs no Cedar action, opens no store, no socket and no Host: it reads
//! two owner-only files, runs the out-of-process `policy-check` tool and writes the snapshot under
//! the MAOS home, so it cannot enable any ordinary command before the first approval. The workflow
//! is: edit the file, run this command, restart the Host.
//!
//! Exit codes: `0` approved; `2` usage; `10..=18` the tool's refusal classes
//! (`counterexample`, `invalid_schema`, `unsupported_construct`, `timeout`, `solver_unknown`,
//! `solver_unavailable`, `inconclusive`, `schema_mismatch`, `matrix_missing`); the other codes of
//! [`crate::policy_gate::Refusal`] otherwise. One JSON line on stdout names the result; stderr
//! carries the same code and a detail that names no policy text.

use std::path::PathBuf;

use crate::policy_gate::{approve, Analyser, ApproveInputs, Refusal, APPROVE_ANALYSIS_TIMEOUT};

pub const USAGE: &str = "usage: maos policy approve --policy <file> --matrix <file> [--analyser <policy-check>] [--solver <cvc5>]";

/// The usage exit code.
pub const EXIT_USAGE: i32 = 2;

/// Parsed arguments of `maos policy approve`.
#[derive(Debug, PartialEq, Eq)]
pub struct Args {
    pub policy: PathBuf,
    pub matrix: PathBuf,
    pub analyser: Option<PathBuf>,
    pub solver: Option<PathBuf>,
}

/// Parse argv after the verb.
///
/// # Errors
/// An unknown verb, an unknown or repeated flag, a missing value or a missing required flag.
pub fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut it = args.iter();
    match it.next().map(String::as_str) {
        Some("approve") => {}
        Some(other) => return Err(format!("unknown policy command {other}")),
        None => return Err("missing policy command".to_owned()),
    }
    let (mut policy, mut matrix, mut analyser, mut solver) = (None, None, None, None);
    while let Some(flag) = it.next() {
        let slot = match flag.as_str() {
            "--policy" => &mut policy,
            "--matrix" => &mut matrix,
            "--analyser" => &mut analyser,
            "--solver" => &mut solver,
            other => return Err(format!("unknown argument {other}")),
        };
        let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
        if slot.replace(PathBuf::from(value)).is_some() {
            return Err(format!("{flag} is given twice"));
        }
    }
    Ok(Args {
        policy: policy.ok_or("--policy is required")?,
        matrix: matrix.ok_or("--matrix is required")?,
        analyser,
        solver,
    })
}

fn report(result: &str, detail: &str) {
    let line = serde_json::json!({ "result": result, "detail": detail });
    println!("{line}");
}

fn refuse(refusal: &Refusal) -> i32 {
    report(refusal.code(), refusal.detail());
    eprintln!("maos policy approve: {refusal}");
    refusal.exit_code()
}

/// Run the command; returns the process exit code.
#[must_use]
pub fn run_main(args: &[String]) -> i32 {
    let args = match parse_args(args) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("maos policy: {message}\n{USAGE}");
            return EXIT_USAGE;
        }
    };
    let home = match maos_domain::operator_door::maos_home() {
        Ok(Some(home)) => home,
        Ok(None) => {
            return refuse(&Refusal::home_unavailable(
                "neither MAOS_HOME nor HOME names a MAOS home",
            ))
        }
        Err(error) => return refuse(&Refusal::home_unavailable(&error.to_string())),
    };
    let mut analyser = Analyser::from_environment(APPROVE_ANALYSIS_TIMEOUT);
    if let Some(path) = args.analyser {
        analyser.binary = Some(path);
    }
    if let Some(path) = args.solver {
        analyser.solver = Some(path);
    }
    let inputs = ApproveInputs {
        home: &home,
        policy: &args.policy,
        matrix: &args.matrix,
        analyser: &analyser,
    };
    match approve(&inputs, &mut |_| true) {
        Ok(approved) => {
            let line = serde_json::json!({
                "result": "approved",
                "policy_sha256": approved.policy_sha256,
                "matrix_sha256": approved.matrix_sha256,
                "analyser_version": approved.analyser_version,
            });
            println!("{line}");
            0
        }
        Err(refusal) => refuse(&refusal),
    }
}
