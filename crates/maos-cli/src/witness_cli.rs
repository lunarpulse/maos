//! Story 37.5 — `maosctl audit witness export-request | import | status`: a witness carried by hand. No socket,
//! in every build.

use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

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

/// Set what counts as a witness in this process: the configured list, none of them the Host. `Err` says why the
/// list is not usable; nothing is set then.
pub(crate) fn configure(
    tl: &TransparencyLogAdapter,
    dir: &Path,
    config: Option<&Path>,
) -> Result<Vec<Witness>, String> {
    let list = configured(config)?;
    if !list.is_empty() {
        // The Host's keys: the ones its signer state records (every key it ever signed with), and the ones the
        // audit key derives now. A state file that is torn or unreadable refuses: the check cannot be made.
        let mut host_keys: Vec<Vec<u8>> = Vec::new();
        let mut origin = None;
        match maos_tlog::signer_state::read(dir) {
            maos_tlog::signer_state::ReadOutcome::State(state) => {
                origin = Some(maos_tlog::origin_of(&state.log_id));
                host_keys.extend(state.keys.iter().map(|key| key.public_key.to_vec()));
            }
            maos_tlog::signer_state::ReadOutcome::Absent => {}
            maos_tlog::signer_state::ReadOutcome::Torn(why)
            | maos_tlog::signer_state::ReadOutcome::Corrupt(why) => {
                return Err(format!(
                    "the signer state cannot be read ({why}), so no witness can be checked against this Host's keys"
                ));
            }
        }
        if let Ok(keys) =
            crate::evidence::host_evidence_signer(dir).and_then(|signer| signer.current_keys())
        {
            host_keys.extend(keys.iter().map(|key| key.public_key.to_vec()));
        }
        maos_tlog::exchange::refuse_self(&list, &host_keys, origin.as_deref())?;
    }
    tl.set_witnesses(list.clone(), Arc::new(CosignatureVerifier));
    Ok(list)
}

/// A read command: a witness list that cannot be used is warned of and nothing counts as witnessed.
pub(crate) fn configure_for_reading(
    tl: &TransparencyLogAdapter,
    dir: &Path,
    config: Option<&Path>,
    command: &str,
) {
    if let Err(why) = configure(tl, dir, config) {
        eprintln!(
            "maosctl: audit {command} — warning: {why}; no head is counted as externally witnessed"
        );
    }
}

/// The adapter and the witnesses of a witness verb. Exit 2 when the list is not usable.
fn open(config: Option<&Path>) -> Result<(TransparencyLogAdapter, Vec<Witness>), ExitCode> {
    let (tl, dir) = crate::evidence::open_log("witness")?;
    let list = configure(&tl, &dir, config).map_err(|why| fail(why, 2))?;
    Ok((tl, list))
}

fn one(list: Vec<Witness>, name: &str) -> Result<Witness, ExitCode> {
    list.into_iter().find(|w| w.name == name).ok_or_else(|| {
        fail(
            format!("no witness `{name}` is configured ({ENV_WITNESSES} or --config)"),
            2,
        )
    })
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
            let (tl, list) = open(config.as_deref())?;
            let witness = one(list, witness)?;
            let body = tl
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
            let (tl, list) = open(config.as_deref())?;
            let witness = one(list, witness)?;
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
            let added = tl
                .witness_import(&witness, &answer, of, &CosignatureVerifier)
                .map_err(|e| refused(&e))?;
            println!(
                "{}",
                serde_json::json!({ "witness": witness.name, "lines_added": added.len() })
            );
        }
        AuditWitnessOp::Status { config } => {
            let (tl, _) = open(config.as_deref())?;
            let (status, lines) = tl.witness_status().map_err(|error| fail(error, 2))?;
            println!("{status}");
            for line in lines {
                eprintln!("maosctl: audit witness — {line}");
            }
        }
    }
    Ok(())
}
