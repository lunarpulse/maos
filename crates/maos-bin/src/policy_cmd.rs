#![forbid(unsafe_code)]

//! `maos policy approve --policy <file> --matrix <file> [--accept-matrix-change <sha256>] [--solver <cvc5>]`
//! (story 43.13, R14): the local offline command that analyses an operator policy against the
//! approval matrix and, only if the analysis passes, records the approved snapshot the Host boots from.
//!
//! It is not a door verb, needs no Cedar action, opens no store, no socket and no Host: it reads
//! two owner-only files, runs the out-of-process `policy-check` tool (found beside `maos`, or at
//! `POLICY_CHECK_BIN`) and writes the snapshot under the MAOS home, so it cannot enable any
//! ordinary command before the first approval. The workflow is: edit the file, run this command,
//! restart the Host. It refuses to run when the MAOS home is not the caller's.
//!
//! A matrix that differs from the approved one is the change that decides what a policy may
//! allow, so it is never taken silently: the refusal prints both digests, and the command is rerun
//! with `--accept-matrix-change <sha256 of the new matrix>` after the new matrix was reviewed.
//!
//! Exit codes: `0` approved; `2` usage; `10..=18` the tool's refusal classes
//! (`counterexample`, `invalid_schema`, `unsupported_construct`, `timeout`, `solver_unknown`,
//! `solver_unavailable`, `inconclusive`, `schema_mismatch`, `matrix_missing`); the other codes of
//! [`crate::policy_gate::Refusal`] otherwise. One JSON line on stdout names the result (and, on
//! success, the policy, matrix and analyser digests); stderr carries the same code and a detail that
//! names no policy text.

use std::path::PathBuf;

use crate::policy_gate::{approve, Analyser, ApproveInputs, Refusal, APPROVE_ANALYSIS_TIMEOUT};

pub const USAGE: &str = "usage: maos policy approve --policy <file> --matrix <file> [--accept-matrix-change <sha256>] [--solver <cvc5>]";

/// The usage exit code.
pub const EXIT_USAGE: i32 = 2;

/// Parsed arguments of `maos policy approve`.
#[derive(Debug, PartialEq, Eq)]
pub struct Args {
    pub policy: PathBuf,
    pub matrix: PathBuf,
    pub accept_matrix_change: Option<String>,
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
    let (mut policy, mut matrix, mut solver) = (None, None, None);
    let mut accept: Option<String> = None;
    while let Some(flag) = it.next() {
        let value = |it: &mut std::slice::Iter<'_, String>| {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        let repeated = || format!("{flag} is given twice");
        match flag.as_str() {
            "--policy" => {
                if policy.replace(PathBuf::from(value(&mut it)?)).is_some() {
                    return Err(repeated());
                }
            }
            "--matrix" => {
                if matrix.replace(PathBuf::from(value(&mut it)?)).is_some() {
                    return Err(repeated());
                }
            }
            "--solver" => {
                if solver.replace(PathBuf::from(value(&mut it)?)).is_some() {
                    return Err(repeated());
                }
            }
            "--accept-matrix-change" => {
                if accept.replace(value(&mut it)?).is_some() {
                    return Err(repeated());
                }
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(Args {
        policy: policy.ok_or("--policy is required")?,
        matrix: matrix.ok_or("--matrix is required")?,
        accept_matrix_change: accept,
        solver,
    })
}

fn refuse(refusal: &Refusal) -> i32 {
    let line = serde_json::json!({ "result": refusal.code(), "detail": refusal.detail() });
    println!("{line}");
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
    if let Some(path) = args.solver {
        analyser.solver = Some(path);
    }
    let inputs = ApproveInputs {
        home: &home,
        policy: &args.policy,
        matrix: &args.matrix,
        analyser: &analyser,
        accept_matrix_change: args.accept_matrix_change.as_deref(),
    };
    match approve(&inputs, &mut |_| true) {
        Ok(approved) => {
            let line = serde_json::json!({
                "result": "approved",
                "policy_sha256": approved.policy_sha256,
                "matrix_sha256": approved.matrix_sha256,
                "previous_matrix_sha256": approved.previous_matrix_sha256,
                "analyser_path": approved.analyser_path,
                "analyser_sha256": approved.analyser_sha256,
                "analyser_version": approved.analyser_version,
                "warnings": approved.warnings,
            });
            println!("{line}");
            for warning in &approved.warnings {
                eprintln!("maos policy approve: warning: {warning}");
            }
            0
        }
        Err(refusal) => refuse(&refusal),
    }
}
