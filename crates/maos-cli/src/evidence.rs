//! Story 36.2-D — `maosctl audit checkpoint`, `resume` and `new-origin`, and the Host's evidence
//! signer.
//!
//! All three commands run offline: each takes `tlog.cycle.lock` itself, so with a Host running they
//! answer `checkpoint_cycle_busy` (a running Host's door serves export and checkpoint from story
//! 36.3 on). A head is verified through `maos_audit::note::verify_head` with
//! `SignaturePolicy::from_env()`: `maosctl` reads its own environment, so a policy set only in the
//! Host file must be exported here too.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use maos_audit::host_signer::{pins_from_state, HostEvidenceSigner};
use maos_audit::signature::{KeyUse, PinnedKey, SignaturePolicy};
use maos_audit::trust_file::TrustFile;
use maos_iac::adapter::transparency_log::{
    signer_state, EvidenceError, EvidenceMode, EvidenceStart, ResumeHead, Stop,
    TransparencyLogAdapter,
};

/// The Host's evidence signer over the operator audit key (`MAOS_AUDIT_KEY`, then the default
/// location), with the region derivation when the Host has a region. The key is read at every
/// signature, so a key that goes away is an unavailable key, not a stale one.
pub fn host_evidence_signer(audit_dir: &Path) -> Result<HostEvidenceSigner, String> {
    let region = crate::subcommands::resolve_region_home()
        .map_err(|error| format!("invalid region config: {error}"))?
        .map(|region| region.as_str().to_owned());
    Ok(HostEvidenceSigner::new(
        audit_dir.to_path_buf(),
        region,
        Box::new(|| {
            maos_domain::audit_key::load_audit_key_seed(&None)
                .map_err(|error| format!("operator audit key unavailable: {error}"))
        }),
    ))
}

/// The retired keys the signer state of this Host records, as trust-file pins under `origin`
/// (E36-REQ-184), for keys not already among `have`.
pub(crate) fn recorded_pins(origin: &str, have: &[PinnedKey]) -> Vec<PinnedKey> {
    let Some(dir) = crate::subcommands::default_transparency_log_path()
        .parent()
        .map(Path::to_path_buf)
    else {
        return Vec::new();
    };
    match signer_state::read(&dir) {
        signer_state::ReadOutcome::State(state) => pins_from_state(origin, &state)
            .unwrap_or_default()
            .into_iter()
            .filter(|pin| !have.iter().any(|h| h.public_key == pin.public_key))
            .collect(),
        _ => Vec::new(),
    }
}

fn fail(command: &str, why: impl std::fmt::Display, status: u8) -> ExitCode {
    eprintln!("maosctl: audit {command} — {why}");
    ExitCode::from(status)
}

fn open_log(command: &str) -> Result<(TransparencyLogAdapter, PathBuf), ExitCode> {
    let path = crate::subcommands::default_transparency_log_path();
    if !path.is_file() {
        return Err(fail(
            command,
            format!("no Transparency Log at {}", path.display()),
            2,
        ));
    }
    let tl = TransparencyLogAdapter::open(&path, 0).map_err(|error| {
        fail(
            command,
            format!("cannot open {}: {error}", path.display()),
            2,
        )
    })?;
    let dir = path
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| fail(command, "the log has no directory", 2))?;
    Ok((tl, dir))
}

fn signer_for(command: &str, dir: &Path) -> Result<Arc<HostEvidenceSigner>, ExitCode> {
    host_evidence_signer(dir)
        .map(Arc::new)
        .map_err(|why| fail(command, why, 2))
}

fn refuse(command: &str, error: &EvidenceError) -> ExitCode {
    fail(command, format!("{}: {error}", error.code()), 1)
}

/// `maosctl audit checkpoint`: sign a head over everything leafed, now.
pub(crate) fn checkpoint() -> ExitCode {
    let (tl, dir) = match open_log("checkpoint") {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let signer = match signer_for("checkpoint", &dir) {
        Ok(signer) => signer,
        Err(code) => return code,
    };
    let recorder = Arc::clone(&signer);
    match tl.start_evidence(EvidenceMode::Attach, signer, &move || {
        recorder.record_keys()
    }) {
        Ok(EvidenceStart::Running { .. }) => {}
        Ok(EvidenceStart::NotActive | EvidenceStart::Waiting(_)) => return fail(
            "checkpoint",
            "evidence_not_active: the evidence store was never activated (`maos serve` does it)",
            1,
        ),
        Ok(EvidenceStart::Broken(broken)) => return fail("checkpoint", broken, 1),
        Err(error) => return refuse("checkpoint", &error),
    }
    match tl.force_checkpoint() {
        Ok(Some(head)) => {
            println!(
                "{}",
                serde_json::json!({
                    "size": head.size,
                    "root": maos_tlog_hex(&head.root),
                })
            );
            ExitCode::SUCCESS
        }
        Ok(None) => {
            println!("{}", serde_json::json!({ "size": null }));
            ExitCode::SUCCESS
        }
        Err(error) => refuse("checkpoint", &error),
    }
}

/// `maosctl audit resume --head <note> [--abandon-later-heads]`.
pub(crate) fn resume(head: &Path, abandon: bool) -> ExitCode {
    let bytes = match std::fs::read(head) {
        Ok(bytes) => bytes,
        Err(error) => {
            return fail(
                "resume",
                format!("cannot read {}: {error}", head.display()),
                2,
            )
        }
    };
    let Ok(text) = String::from_utf8(bytes.clone()) else {
        return fail("resume", "the note is not text", 2);
    };
    let note = match maos_audit::note::Note::parse(&bytes) {
        Ok(note) => note,
        Err(error) => return fail("resume", format!("the note is refused: {error}"), 2),
    };
    let origin = note.origin().to_owned();
    let (tl, dir) = match open_log("resume") {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let signer = match signer_for("resume", &dir) {
        Ok(signer) => signer,
        Err(code) => return code,
    };
    let verified = (|| -> Result<_, String> {
        let evidence = PinnedKey::new(
            &origin,
            signer.evidence_public_key()?,
            vec![KeyUse::Checkpoint, KeyUse::Receipt],
        )
        .map_err(|e| e.to_string())?;
        let mut pins = recorded_pins(&origin, &[]);
        if !pins.iter().any(|p| p.public_key == evidence.public_key) {
            pins.push(evidence);
        }
        let policy = SignaturePolicy::from_env()?;
        let trust = TrustFile::for_host(&origin, pins, &policy).map_err(|e| e.to_string())?;
        maos_audit::note::verify_head(&bytes, &trust, &policy).map_err(|e| e.to_string())
    })();
    let verified = match verified {
        Ok(verified) => verified,
        Err(why) => return fail("resume", format!("the head is refused: {why}"), 2),
    };
    let Some(log_id) = origin.strip_prefix("maos/tlog/v1/").and_then(log_id_of) else {
        return fail(
            "resume",
            "the note's origin is not maos/tlog/v1/<log id>",
            2,
        );
    };
    let head = ResumeHead {
        log_id,
        size: verified.size,
        root: verified.root,
        note: &text,
    };
    match tl.resume_evidence(&head, abandon, &*signer) {
        Ok(done) => {
            // The key list of the rewritten file; a missing key is reported by the next start.
            let _ = signer.record_keys();
            println!(
                "resumed at size {}; {} later head(s) abandoned{}",
                done.resumed_size,
                done.abandoned,
                done.last_abandoned
                    .map(|(size, _)| format!(" (last abandoned size {size})"))
                    .unwrap_or_default()
            );
            if done.keys_lost {
                eprintln!(
                    "maosctl: audit resume — the signer state file could not be read, so the list \
                     of keys it recorded is lost; the current key is recorded again at the next \
                     start. Keep the trust files you issued earlier."
                );
            }
            println!(
                "auditors holding an abandoned head will see `inconsistent_head`; the signed \
                 resume receipt (receipt {}) is shipped in every later bundle",
                done.receipt_seq
            );
            ExitCode::SUCCESS
        }
        Err(error) => refuse("resume", &error),
    }
}

/// `maosctl audit new-origin`: end continuity with every earlier head, start a new `log_id` and
/// run the backfill under it (it continues from where it stops if this command is interrupted:
/// the Host finishes it at its next start).
pub(crate) fn new_origin() -> ExitCode {
    let (tl, dir) = match open_log("new-origin") {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let signer = match signer_for("new-origin", &dir) {
        Ok(signer) => signer,
        Err(code) => return code,
    };
    let origin = match tl.new_origin_evidence() {
        Ok(origin) => origin,
        Err(error) => return refuse("new-origin", &error),
    };
    eprintln!(
        "maosctl: audit new-origin — continuity with every earlier head has ended; the new origin \
         is maos/tlog/v1/{}",
        maos_tlog_hex(&origin.activation.log_id)
    );
    let recorder = Arc::clone(&signer);
    match tl.start_evidence(EvidenceMode::Attach, signer, &move || {
        recorder.record_keys()
    }) {
        Ok(EvidenceStart::Running { .. }) => {}
        Ok(other) => return fail("new-origin", format!("{other:?}"), 1),
        Err(error) => return refuse("new-origin", &error),
    }
    loop {
        match tl.run_cycle(&|| false) {
            Ok(report) if matches!(report.stop, Stop::AttemptsExhausted | Stop::Interrupted) => {}
            Ok(report) => {
                eprintln!(
                    "maosctl: audit new-origin — backfill {}, {} head(s) signed",
                    if report.stop == Stop::CaughtUp {
                        "finished"
                    } else {
                        "stopped"
                    },
                    report.heads.len()
                );
                return ExitCode::SUCCESS;
            }
            Err(error) => return refuse("new-origin", &error),
        }
    }
}

/// The 16 bytes of 32 lowercase hex characters.
fn log_id_of(text: &str) -> Option<[u8; 16]> {
    if text.len() != 32 || !text.is_ascii() {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

fn maos_tlog_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
