//! Story 37.5 — `maosctl audit witness export-request | import | status`: a witness carried by hand. No socket,
//! in every build.

use std::path::Path;
use std::process::ExitCode;

use maos_audit::cosignature::CosignatureVerifier;
use maos_iac::adapter::transparency_log::{AnswerFor, OfflineError, TransparencyLogAdapter};
use maos_tlog::exchange::Witness;

use crate::cli::AuditWitnessOp;

/// The Host's witness list variable (`audit_witnesses` of the Host file).
const ENV_WITNESSES: &str = "MAOS_AUDIT_WITNESSES";

fn fail(why: impl std::fmt::Display, status: u8) -> ExitCode {
    eprintln!("maosctl: audit witness — {why}");
    ExitCode::from(status)
}

/// The configured witnesses: the variable wins over the Host file, as at boot.
fn configured(config: Option<&Path>) -> Result<Vec<Witness>, String> {
    let mut list = std::env::var(ENV_WITNESSES).unwrap_or_default();
    if let (true, Some(file)) = (list.is_empty(), config) {
        let text = std::fs::read_to_string(file)
            .map_err(|error| format!("{}: {error}", file.display()))?;
        let root: toml::Value = toml::from_str(&text)
            .map_err(|error| format!("{}: not a Host file: {error}", file.display()))?;
        if let Some(value) = root.get("host").and_then(|h| h.get("audit_witnesses")) {
            let entries = value
                .as_array()
                .and_then(|a| {
                    a.iter()
                        .map(toml::Value::as_str)
                        .collect::<Option<Vec<_>>>()
                })
                .ok_or_else(|| "audit_witnesses must be an array of strings".to_owned())?;
            list = entries.join(",");
        }
    }
    Witness::parse_list(&list, 300).map_err(|why| format!("audit_witnesses: {why}"))
}

fn one(config: Option<&Path>, name: &str) -> Result<Witness, ExitCode> {
    configured(config)
        .map_err(|why| fail(why, 2))?
        .into_iter()
        .find(|w| w.name == name)
        .ok_or_else(|| {
            fail(
                format!("no witness `{name}` is configured ({ENV_WITNESSES} or --config)"),
                2,
            )
        })
}

fn log() -> Result<TransparencyLogAdapter, ExitCode> {
    crate::evidence::open_log("witness").map(|(tl, _)| tl)
}

fn refused(error: &OfflineError) -> ExitCode {
    let status = if matches!(error, OfflineError::Store(_)) {
        2
    } else {
        1
    };
    fail(error, status)
}

pub(crate) fn run(op: &AuditWitnessOp) -> ExitCode {
    match run_op(op) {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => code,
    }
}

fn run_op(op: &AuditWitnessOp) -> Result<(), ExitCode> {
    match op {
        AuditWitnessOp::ExportRequest {
            witness,
            old,
            out,
            config,
        } => {
            let witness = one(config.as_deref(), witness)?;
            let body = log()?
                .witness_request(&witness.name, *old)
                .map_err(|e| refused(&e))?;
            match out {
                None => print!("{body}"),
                Some(path) => {
                    use std::io::Write;
                    std::fs::File::options()
                        .write(true)
                        .create_new(true)
                        .open(path)
                        .and_then(|mut file| file.write_all(body.as_bytes()))
                        .map_err(|error| fail(format!("{}: {error}", path.display()), 2))?;
                }
            }
            eprintln!(
                "maosctl: audit witness — post this to {}/add-checkpoint and import the body of the answer",
                witness.url.trim_end_matches('/')
            );
        }
        AuditWitnessOp::Import {
            witness,
            response,
            request,
            size,
            config,
        } => {
            let witness = one(config.as_deref(), witness)?;
            let read = |path: &Path| {
                std::fs::read(path).map_err(|error| fail(format!("{}: {error}", path.display()), 2))
            };
            let answer = read(response)?;
            let request = request
                .as_deref()
                .map(read)
                .transpose()?
                .map(String::from_utf8)
                .transpose()
                .map_err(|_| fail("the request file is not text", 2))?;
            let of = match (&request, size) {
                (Some(text), _) => AnswerFor::Request(text),
                (None, Some(size)) => AnswerFor::Size(*size),
                (None, None) => return Err(fail("--request or --size is needed", 2)),
            };
            let added = log()?
                .witness_import(&witness, &answer, of, &CosignatureVerifier)
                .map_err(|e| refused(&e))?;
            println!(
                "{}",
                serde_json::json!({ "witness": witness.name, "lines_added": added.len() })
            );
        }
        AuditWitnessOp::Status { config } => {
            let named = configured(config.as_deref()).map_err(|why| fail(why, 2))?;
            let (mut status, lines) = log()?.witness_status().map_err(|error| fail(error, 2))?;
            // A configured witness the store has no row for has never been asked or imported.
            if let Some(list) = status["witnesses"].as_array_mut() {
                let known: Vec<String> = list
                    .iter()
                    .filter_map(|w| w["witness"].as_str().map(str::to_owned))
                    .collect();
                for witness in named.iter().filter(|w| !known.contains(&w.name)) {
                    list.push(serde_json::json!({ "witness": witness.name, "state": "never" }));
                }
            }
            if !named.is_empty() && status["witness_status"] == "none_configured" {
                status["witness_status"] = "not externally witnessed".into();
            }
            println!("{status}");
            for line in lines {
                eprintln!("maosctl: audit witness — {line}");
            }
        }
    }
    Ok(())
}
