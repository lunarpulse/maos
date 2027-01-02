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
use std::time::Duration;

use maos_audit::host_signer::{pins_from_state, HostEvidenceSigner};
use maos_audit::signature::{KeyUse, PinnedKey, SignaturePolicy};
use maos_audit::trust_file::TrustFile;
use maos_iac::adapter::transparency_log::{
    signer_state, EvidenceError, EvidenceMode, EvidenceStart, ExportError, ExportOutcome,
    ExportRequest, ResumeHead, RowSelector, Stop, TransparencyLogAdapter, EXPORT_WARNING,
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
    recorded_pins_in(&dir, origin, have)
}

/// [`recorded_pins`] for the audit directory `dir`.
fn recorded_pins_in(dir: &Path, origin: &str, have: &[PinnedKey]) -> Vec<PinnedKey> {
    match signer_state::read(dir) {
        signer_state::ReadOutcome::State(state) => pins_from_state(origin, &state)
            .unwrap_or_default()
            .into_iter()
            .filter(|pin| !have.iter().any(|h| h.public_key == pin.public_key))
            .collect(),
        _ => Vec::new(),
    }
}

/// The Host's own check of a head note (`verify_head`, which verifies strictly) under the keys
/// this Host signs with and the policy of this process's environment. Returns the verified size
/// and root: what an export compares with the head it is about to ship.
///
/// # Errors
/// The note is refused, the key is unavailable or the head does not verify; the text says which.
pub fn check_own_head(
    signer: &HostEvidenceSigner,
    audit_dir: &Path,
    note: &[u8],
) -> Result<(u64, [u8; 32]), String> {
    let parsed = maos_audit::note::Note::parse(note).map_err(|e| e.to_string())?;
    let origin = parsed.origin().to_owned();
    let evidence = PinnedKey::new(
        &origin,
        signer.evidence_public_key()?,
        vec![KeyUse::Checkpoint, KeyUse::Receipt],
    )
    .map_err(|e| e.to_string())?;
    let mut pins = recorded_pins_in(audit_dir, &origin, &[]);
    if !pins.iter().any(|p| p.public_key == evidence.public_key) {
        pins.push(evidence);
    }
    let policy = SignaturePolicy::from_env()?;
    let trust = TrustFile::for_host(&origin, pins, &policy).map_err(|e| e.to_string())?;
    let verified =
        maos_audit::note::verify_head(note, &trust, &policy).map_err(|e| e.to_string())?;
    Ok((verified.size, verified.root))
}

/// Export an evidence bundle from `tl`, an adapter whose evidence store is started (the Host's,
/// or one an offline command attached). Used by the door verb and by the offline command.
///
/// # Errors
/// The refusal, with its code: [`ExportError::code`].
///
/// `since` is the note of an earlier head the auditor holds (`--since`): the bundle then carries
/// `earlier.note` and the proof that its head extends that one (story 36.4).
pub fn export_evidence_on(
    tl: &TransparencyLogAdapter,
    audit_dir: &Path,
    out: &Path,
    audit_bundle: Option<&Path>,
    since: Option<&Path>,
    wait: Duration,
) -> Result<ExportOutcome, ExportError> {
    let signer = host_evidence_signer(audit_dir).map_err(ExportError::KeyUnavailable)?;
    let check = |note: &[u8]| check_own_head(&signer, audit_dir, note);
    let mut request = ExportRequest::new(out.to_path_buf(), &check);
    request.audit_bundle = audit_bundle.map(Path::to_path_buf);
    request.since = since
        .map(maos_iac::adapter::transparency_log::read_earlier_note)
        .transpose()?;
    request.wait = wait;
    tl.export_evidence(&request)
}

/// The JSON an export reports (stdout of the command, body of the door's answer).
pub fn export_report(outcome: &ExportOutcome) -> serde_json::Value {
    serde_json::json!({
        "path": outcome.path.to_string_lossy(),
        "form": format!("{:?}", outcome.form).to_ascii_lowercase(),
        "head_size": outcome.head_size,
        "head_root": hex::encode(outcome.head_root),
        "members": outcome.members,
        "attempts": outcome.attempts,
        "witness": if outcome.witnesses.iter().any(|w| w.on_head) {
            "externally witnessed"
        } else {
            "not externally witnessed"
        },
        "witnesses": outcome
            .witnesses
            .iter()
            .map(|w| serde_json::json!({ "witness": w.name, "on_head": w.on_head, "refresh": w.answer }))
            .collect::<Vec<_>>(),
        "warning": EXPORT_WARNING,
    })
}

fn fail(command: &str, why: impl std::fmt::Display, status: u8) -> ExitCode {
    eprintln!("maosctl: audit {command} — {why}");
    ExitCode::from(status)
}

pub(crate) fn open_log(command: &str) -> Result<(TransparencyLogAdapter, PathBuf), ExitCode> {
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
                    "root": hex::encode(head.root),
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

/// `maosctl audit resume --head <note> [--abandon-later-heads] [--abandon-witnessed]`.
pub(crate) fn resume(head: &Path, abandon: bool, abandon_witnessed: bool) -> ExitCode {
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
    match tl.resume_evidence(
        &head,
        maos_tlog::resume::Abandon {
            later_heads: abandon,
            witnessed: abandon_witnessed,
        },
        &*signer,
    ) {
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
                "no proof will ever be issued from an abandoned head (`--since` answers \
                 `evidence_since_unavailable`, the verifier cannot decide it); the signed resume \
                 receipt (receipt {}) names it and is shipped in every later bundle",
                done.receipt_seq
            );
            if let Some((witness, size)) = &done.witnessed_abandoned {
                println!(
                    "witness `{witness}` cosigned size {size}, which this resume gave up: it will never \
                     cosign this origin again; run `maosctl audit new-origin` to be witnessed again"
                );
            }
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
        hex::encode(origin.activation.log_id)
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

/// `maosctl audit export-evidence --out <dir|tar|tar.gz> [--audit-bundle <file>] [--since <note>]`:
/// the door verb with an offline fallback that takes `tlog.cycle.lock` itself.
pub(crate) fn export_evidence(
    out: &Path,
    audit_bundle: Option<&Path>,
    since: Option<&Path>,
) -> ExitCode {
    // The daemon resolves a name in ITS working directory, which is not the operator's.
    let absolute = |label: &str, path: &Path| {
        std::path::absolute(path).map_err(|e| {
            fail(
                "export-evidence",
                format!("cannot resolve {label} `{}`: {e}", path.display()),
                2,
            )
        })
    };
    let out = match absolute("--out", out) {
        Ok(path) => path,
        Err(code) => return code,
    };
    if std::fs::symlink_metadata(&out).is_ok() {
        return fail(
            "export-evidence",
            format!(
                "`{}` exists; an export never replaces a file",
                out.display()
            ),
            2,
        );
    }
    let audit_bundle = match audit_bundle
        .map(|path| absolute("--audit-bundle", path))
        .transpose()
    {
        Ok(path) => path,
        Err(code) => return code,
    };
    if let Some(path) = audit_bundle.as_deref().filter(|p| !p.is_file()) {
        return fail(
            "export-evidence",
            format!("--audit-bundle `{}` is not a file", path.display()),
            2,
        );
    }
    let since = match since.map(|path| absolute("--since", path)).transpose() {
        Ok(path) => path,
        Err(code) => return code,
    };
    if let Some(path) = since.as_deref().filter(|p| !p.is_file()) {
        return fail(
            "export-evidence",
            format!("--since `{}` is not a file", path.display()),
            2,
        );
    }
    let body = serde_json::json!({
        "out": out.to_string_lossy(),
        "audit_bundle": audit_bundle.as_deref().map(|p| p.to_string_lossy().into_owned()),
        "since": since.as_deref().map(|p| p.to_string_lossy().into_owned()),
    })
    .to_string()
    .into_bytes();
    crate::subcommands::durable_verb(
        "audit export-evidence",
        |config| {
            crate::door_client::exchange(
                config,
                "POST",
                "/v1/audit/export-evidence",
                Some(("application/json", &body)),
                crate::door_client::LONG_ROUTE_BUDGET,
            )
        },
        || export_offline(&out, audit_bundle.as_deref(), since.as_deref()),
    )
}

/// The body of an inclusion proof, the door's answer and the offline command's source. `frame_id` is 32 hex
/// characters.
pub fn inclusion_proof_on(
    tl: &TransparencyLogAdapter,
    frame_id: Option<&str>,
    insertion_id: Option<i64>,
) -> Result<serde_json::Value, ExportError> {
    let row = match (frame_id, insertion_id) {
        (None, Some(id)) => RowSelector::InsertionId(id),
        (Some(text), None) => {
            let mut frame = [0u8; 16];
            hex::decode_to_slice(text, &mut frame).map_err(|_| ExportError::NotProvable {
                reason: "unknown_row",
                detail: "a frame id is 32 hex characters".into(),
            })?;
            RowSelector::FrameId(frame)
        }
        _ => {
            return Err(ExportError::NotProvable {
                reason: "unknown_row",
                detail: "give a frame id or an insertion id".into(),
            })
        }
    };
    let proof = tl.inclusion_proof(row)?;
    Ok(serde_json::json!({
        "proof": proof.file,
        "insertion_id": proof.insertion_id,
        "leaf_index": proof.leaf_index,
        "head_size": proof.head_size,
        "witness": if proof.witnessed { "externally witnessed" } else { "not externally witnessed" },
        "warning": EXPORT_WARNING,
    }))
}

/// Write the proof where asked (a new file, mode 0600) or to standard output, and say what it rests on.
fn deliver_proof(body: &serde_json::Value, out: Option<&Path>) -> ExitCode {
    let Some(proof) = body["proof"].as_str() else {
        return fail("inclusion-proof", "the answer holds no proof", 1);
    };
    match out {
        None => print!("{proof}"),
        Some(path) => {
            let mut options = std::fs::File::options();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let written = options
                .open(path)
                .and_then(|mut file| std::io::Write::write_all(&mut file, proof.as_bytes()));
            if let Err(error) = written {
                return fail("inclusion-proof", format!("{}: {error}", path.display()), 2);
            }
        }
    }
    eprintln!(
        "maosctl: audit inclusion-proof — leaf {} under the head of size {}, {}",
        body["leaf_index"],
        body["head_size"],
        body["witness"].as_str().unwrap_or_default()
    );
    eprintln!("maosctl: audit inclusion-proof — warning: the file holds the row's content; keep it private");
    ExitCode::SUCCESS
}

/// `maosctl audit inclusion-proof (--frame-id <hex32> | --insertion-id <n>) [--out FILE]`.
pub(crate) fn inclusion_proof(
    frame_id: Option<&str>,
    insertion_id: Option<i64>,
    out: Option<&Path>,
) -> ExitCode {
    let offline = || {
        let (tl, dir) = match open_log("inclusion-proof") {
            Ok(opened) => opened,
            Err(code) => return code,
        };
        crate::witness_cli::configure_for_reading(&tl, &dir, None, "inclusion-proof");
        match inclusion_proof_on(&tl, frame_id, insertion_id) {
            Ok(body) => deliver_proof(&body, out),
            Err(error) => fail("inclusion-proof", format!("{}: {error}", error.code()), 1),
        }
    };
    let body = serde_json::json!({ "frame_id": frame_id, "insertion_id": insertion_id })
        .to_string()
        .into_bytes();
    let config = match crate::door_client::resolve_door() {
        Ok(config) => config,
        Err(crate::door_client::DoorError::NotInitialized(_)) => return offline(),
        Err(error) => return crate::door_client::map_error("audit inclusion-proof", error),
    };
    match crate::door_client::exchange(
        &config,
        "POST",
        "/v1/audit/inclusion-proof",
        Some(("application/json", &body)),
        crate::door_client::LONG_ROUTE_BUDGET,
    ) {
        Ok(response) if response.status == 200 => deliver_proof(&response.body_json(), out),
        Ok(response) => crate::door_client::map_response("audit inclusion-proof", response),
        Err(crate::door_client::DoorError::ConnectRefused) => offline(),
        Err(error) => crate::door_client::map_error("audit inclusion-proof", error),
    }
}

fn export_offline(out: &Path, audit_bundle: Option<&Path>, since: Option<&Path>) -> ExitCode {
    let (tl, dir) = match open_log("export-evidence") {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    crate::witness_cli::configure_for_reading(&tl, &dir, None, "export-evidence");
    let signer = match signer_for("export-evidence", &dir) {
        Ok(signer) => signer,
        Err(code) => return code,
    };
    let recorder = Arc::clone(&signer);
    match tl.start_evidence(EvidenceMode::Attach, signer, &move || {
        recorder.record_keys()
    }) {
        Ok(EvidenceStart::Running { .. }) => {}
        Ok(EvidenceStart::NotActive | EvidenceStart::Waiting(_)) => return fail(
            "export-evidence",
            "evidence_not_active: the evidence store was never activated (`maos serve` does it)",
            1,
        ),
        Ok(EvidenceStart::Broken(broken)) => return fail("export-evidence", broken, 1),
        Err(error) => return refuse("export-evidence", &error),
    }
    eprintln!("maosctl: audit export-evidence — no Host answered; exporting offline");
    // An offline run cannot advance a backfill: it names the progress at once.
    match export_evidence_on(&tl, &dir, out, audit_bundle, since, Duration::ZERO) {
        Ok(outcome) => {
            println!("{}", export_report(&outcome));
            eprintln!("maosctl: audit export-evidence — warning: {EXPORT_WARNING}");
            ExitCode::SUCCESS
        }
        Err(error) => fail("export-evidence", format!("{}: {error}", error.code()), 1),
    }
}
