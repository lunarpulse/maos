//! Story 36.2-D: a Host that starts the evidence store through the cycle task signs a head the
//! standalone verifier accepts, and no code but the two entry points verifies a head.
//!
//! The task is the one `maos serve` runs (`TransparencyLogAdapter::run_checkpoint_loop`) with the
//! Host's own signer over a fixed seed; the bundle is assembled by hand from the stored head, the
//! stored backfill receipt and the rows, as the exporter of story 36.3 will.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use maos_audit::host_signer::{pins_from_state, HostEvidenceSigner};
use maos_audit::signature::SignaturePolicy;
use maos_audit::trust_file::TrustFile;
use maos_domain::invariants::i3::FrameOrigin;
use maos_iac::adapter::transparency_log::{
    open_log_connection, signer_state, CheckpointInterval, FrameKind, LogRole,
    TransparencyLogAdapter,
};
use maos_tlog::receipt::{hex, key_id};
use maos_tlog::{origin_of, Purpose, Signer};
use rusqlite::Connection;
use sha2::{Digest, Sha256};

const SEED: [u8; 32] = [0x36; 32];
const ROW_COLUMNS: &str = "rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, kind, origin, \
    from_spirit_id, to_spirit_id, capability_token, intent, correlation_id, payload_redacted";

fn sha256_hex(bytes: &[u8]) -> String {
    hex(Sha256::digest(bytes).as_ref())
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let word = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, b)| acc | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(word >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The bundle record of the row with id `id`: its columns as JSON, its leaf and its salt.
fn row_record(conn: &Connection, index: u64, id: i64) -> String {
    use rusqlite::types::ValueRef::{Blob, Integer, Null, Real, Text};
    let json = |v: rusqlite::types::ValueRef<'_>, payload: bool| -> String {
        match v {
            Null => "null".into(),
            Integer(n) => n.to_string(),
            Real(_) => panic!("a real column"),
            Text(t) => match std::str::from_utf8(t) {
                Ok(s) if !payload => serde_json::to_string(s).expect("json"),
                _ => format!("{{\"text_hex\":\"{}\"}}", hex(t)),
            },
            Blob(b) if payload => format!("\"{}\"", base64(b)),
            Blob(b) => format!("{{\"hex\":\"{}\"}}", hex(b)),
        }
    };
    let (fields, raw) = conn
        .query_row(
            &format!("SELECT {ROW_COLUMNS} FROM transparency_log WHERE rowid = ?1"),
            [id],
            |row| {
                let fields: Vec<String> = (1..13)
                    .map(|i| json(row.get_ref(i).expect("column"), i == 12))
                    .collect();
                let value = |i: usize| row.get_ref(i).map(maos_tlog::Value::from);
                let clear = maos_tlog::ClearColumns {
                    frame_id: value(1)?,
                    timestamp_ns: value(2)?,
                    spirit_pid: value(3)?,
                    boot_nonce: value(4)?,
                    kind: value(5)?,
                    origin: value(6)?,
                };
                let committed = maos_tlog::CommittedColumns {
                    from_spirit_id: value(7)?,
                    to_spirit_id: value(8)?,
                    capability_token: value(9)?,
                    intent: value(10)?,
                    correlation_id: value(11)?,
                    payload_redacted: value(12)?,
                };
                Ok((
                    fields,
                    maos_tlog::RawRow::encode(row.get(0)?, &clear, &committed).expect("encode"),
                ))
            },
        )
        .expect("the row");
    let salt: Vec<u8> = conn
        .query_row(
            "SELECT salt FROM tlog_salt WHERE insertion_id = ?1",
            [id],
            |r| r.get(0),
        )
        .expect("a salt");
    let leaf = raw.leaf(&raw.commitment(&salt.as_slice().try_into().expect("16 bytes")));
    let names = [
        "frame_id",
        "timestamp_ns",
        "spirit_pid",
        "boot_nonce",
        "kind",
        "origin",
        "from_spirit_id",
        "to_spirit_id",
        "capability_token",
        "intent",
        "correlation_id",
        "payload",
    ];
    let body: String = names
        .iter()
        .zip(&fields)
        .map(|(name, value)| format!(",\"{name}\":{value}"))
        .collect();
    format!(
        "{{\"t\":\"row\",\"index\":{index},\"id\":{id}{body},\"leaf\":\"{}\",\"salt\":\"{}\"}}",
        hex(&leaf),
        hex(&salt)
    )
}

fn write_all(dir: &Path, files: &[(&str, Vec<u8>)]) {
    for (name, bytes) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        std::fs::write(path, bytes).expect("write");
    }
}

fn verify(trust: &Path, bundle: &Path) -> (i32, serde_json::Value, String) {
    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/verify-evidence/verify.py");
    let out = Command::new("python3")
        .arg(script)
        .arg("--trust")
        .arg(trust)
        .arg("--json")
        .arg(bundle)
        .output()
        .expect("python3 runs");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let verdict = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
    (out.status.code().expect("an exit status"), verdict, text)
}

#[test]
fn a_real_start_signs_a_head_that_the_standalone_verifier_accepts() {
    let dir = tempfile::tempdir().expect("dir");
    let audit = dir.path().join("audit");
    std::fs::create_dir_all(&audit).expect("audit dir");
    let db = audit.join("transparency.sqlite");
    let log = Arc::new(TransparencyLogAdapter::open(&db, 1).expect("log"));
    let signer = Arc::new(HostEvidenceSigner::new(
        audit.clone(),
        None,
        Box::new(|| Ok(SEED)),
    ));

    // The cycle task: it activates the store on a fresh Host and signs the backfill receipt and a
    // first head in its first cycle.
    let shutdown = Arc::new(AtomicBool::new(false));
    let task = {
        let (log, signer, shutdown) =
            (Arc::clone(&log), Arc::clone(&signer), Arc::clone(&shutdown));
        std::thread::spawn(move || {
            let recorder = Arc::clone(&signer);
            log.run_checkpoint_loop(
                CheckpointInterval::Every(Duration::from_secs(10)),
                signer,
                &move || recorder.record_keys(),
                &shutdown,
                &|_| {},
            );
        })
    };
    let reader = open_log_connection(&db, LogRole::ReadOnly).expect("reader");
    let begun = Instant::now();
    loop {
        let heads: i64 = reader
            .query_row("SELECT count(*) FROM tlog_checkpoint", [], |r| r.get(0))
            .unwrap_or(0);
        if heads > 0 {
            break;
        }
        assert!(
            begun.elapsed() < Duration::from_secs(30),
            "no head was signed"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // Rows, then a forced checkpoint, which the running task yields to.
    for i in 0..6 {
        let _ = log.insert_frame_event(
            FrameKind::TelemetryEvent,
            0,
            None,
            "test.row",
            format!("row {i}").as_bytes(),
            FrameOrigin::Kernel,
        );
    }
    let forced = log
        .force_checkpoint()
        .expect("forced checkpoint")
        .expect("a head over the new rows");
    shutdown.store(true, Ordering::SeqCst);
    log.request_checkpoint_stop();
    task.join().expect("task");

    let head_size = i64::try_from(forced.size).expect("size");
    let (root, note, signed_at_ns): (Vec<u8>, String, i64) = reader
        .query_row(
            "SELECT root, note, signed_at_ns FROM tlog_checkpoint WHERE size = ?1",
            [head_size],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("the stored head");
    let state = match signer_state::read(&audit) {
        signer_state::ReadOutcome::State(state) => state,
        other => panic!("{other:?}"),
    };
    assert_eq!(state.last.as_ref().map(|h| h.size), Some(forced.size));
    let origin = origin_of(&state.log_id);

    // The bundle: every row, the stored backfill receipt, the head's note and a signed index.
    let rows: String = (0..head_size)
        .map(|index| format!("{}\n", row_record(&reader, index as u64, index + 1)))
        .collect();
    let backfill: String = reader
        .query_row(
            "SELECT body FROM tlog_receipt WHERE kind = 'backfill'",
            [],
            |r| r.get(0),
        )
        .expect("the one backfill receipt");
    let members: Vec<(&str, Vec<u8>)> = vec![
        ("checkpoint.note", note.into_bytes()),
        ("receipts.jsonl", format!("{backfill}\n").into_bytes()),
        ("rows.jsonl", rows.into_bytes()),
    ];
    let files: Vec<String> = members
        .iter()
        .map(|(name, bytes)| {
            format!(
                "{{\"path\":\"{name}\",\"sha256\":\"{}\",\"bytes\":{}}}",
                sha256_hex(bytes),
                bytes.len()
            )
        })
        .collect();
    let index = format!(
        "{{\"schema\":\"maos.evidence-bundle.v1\",\"origin\":\"{origin}\",\"head_size\":{head_size},\
         \"head_root\":\"{}\",\"head_signed_at_ns\":{signed_at_ns},\"files\":[{}],\
         \"checkpoint_required\":true,\"witness\":[{{\"note\":\"checkpoint.note\",\
         \"status\":\"not externally witnessed\"}}],\"backfill\":{{\"leaf_count_at_backfill\":0}},\
         \"created_at\":\"2026-12-25T00:00:00Z\",\"producer_version\":\"36.2-d-test\"}}\n",
        hex(&root),
        files.join(",")
    );
    let signature = signer
        .sign(Purpose::Index, index.as_bytes())
        .expect("index signature")
        .remove(0);
    let sig = format!(
        "{{\"key_id\":\"{}\",\"signature\":\"{}\"}}\n",
        key_id(&signature.public_key),
        hex(&signature.signature)
    );
    let bundle = dir.path().join("bundle");
    write_all(&bundle, &members);
    write_all(
        &bundle,
        &[
            ("evidence.json", index.into_bytes()),
            ("evidence.json.sig", sig.into_bytes()),
        ],
    );

    // The trust file comes from the signer state the Host kept: both keys, no retired one.
    let pins = pins_from_state(&origin, &state).expect("pins");
    assert_eq!(pins.len(), 2);
    let trust = TrustFile::for_host(&origin, pins, &SignaturePolicy::default())
        .expect("trust file")
        .render()
        .expect("render");
    let outside = dir.path().join("auditor");
    std::fs::create_dir_all(&outside).expect("auditor dir");
    std::fs::write(outside.join("trust.json"), trust).expect("trust");

    let (exit, verdict, text) = verify(&outside.join("trust.json"), &bundle);
    assert_eq!(exit, 0, "the verifier refused the bundle: {text}");
    assert_eq!(verdict["classes"], serde_json::json!([]), "{text}");
    assert_eq!(verdict["counts"]["failed"], 0, "{text}");
}

/// `HostConfig::verify_head` (the Host) and `maos_audit::note::verify_head` (`maosctl`) are the only
/// places that check a head's signatures: no other production file counts signature lines.
#[test]
fn only_the_two_entry_points_verify_a_head() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut offenders = Vec::new();
    for entry in std::fs::read_dir(&root).expect("crates") {
        let crate_dir = entry.expect("entry").path();
        if crate_dir.file_name().is_some_and(|n| n == "maos-audit") {
            continue;
        }
        let mut stack = vec![crate_dir.join("src")];
        while let Some(path) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&path) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if path.file_name().is_some_and(|n| n == "tests") {
                        continue;
                    }
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap_or_default();
                    if text.contains(".valid_signers(") || text.contains(".count_valid(") {
                        offenders.push(path);
                    }
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "head verification outside the entry points: {offenders:?}"
    );
}

/// A Host whose policy needs two signatures, with one key, activates nothing: no signer file, no
/// tree store, no trigger and no head; and a Host with the cycle off activates nothing either.
#[test]
fn activation_refuses_a_policy_the_host_cannot_meet_and_the_off_value_activates_nothing() {
    let dir = tempfile::tempdir().expect("dir");
    let audit = dir.path().join("audit");
    std::fs::create_dir_all(&audit).expect("audit dir");
    let db = audit.join("transparency.sqlite");
    let log = Arc::new(TransparencyLogAdapter::open(&db, 1).expect("log"));
    let signer = Arc::new(HostEvidenceSigner::new(
        audit.clone(),
        None,
        Box::new(|| Ok(SEED)),
    ));
    let two = SignaturePolicy {
        required_signatures: 2,
        required_algorithms: Vec::new(),
        ..SignaturePolicy::default()
    };
    let every = CheckpointInterval::Every(Duration::from_secs(10));
    assert!(maos_bin::evidence_cycle::spawn_with(
        Arc::clone(&log),
        &two,
        every,
        Arc::clone(&signer)
    )
    .is_none());
    assert!(maos_bin::evidence_cycle::spawn_with(
        Arc::clone(&log),
        &SignaturePolicy::default(),
        CheckpointInterval::Off,
        signer
    )
    .is_none());
    std::thread::sleep(Duration::from_millis(300));
    assert!(!audit.join(signer_state::SIGNER_STATE_NAME).exists());
    let reader = open_log_connection(&db, LogRole::ReadOnly).expect("reader");
    let tables: i64 = reader
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name LIKE 'tlog_%' AND name != 'tlog_op'",
            [],
            |r| r.get(0),
        )
        .expect("count");
    let triggers: i64 = reader
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'trigger' AND name LIKE 'maos_tlog_%'",
            [],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!((tables, triggers), (0, 0));
}

/// A Host that serves holds `tlog.cycle.lock` whenever the evidence store exists, also when its
/// cycle is off: an offline `resume` or `new-origin` would otherwise rewrite the store under it.
#[test]
fn a_host_with_the_cycle_off_still_holds_the_lock_of_an_existing_store() {
    use maos_iac::adapter::transparency_log::EvidenceMode;
    let dir = tempfile::tempdir().expect("dir");
    let audit = dir.path().join("audit");
    std::fs::create_dir_all(&audit).expect("audit dir");
    let db = audit.join("transparency.sqlite");
    let signer = Arc::new(HostEvidenceSigner::new(
        audit.clone(),
        None,
        Box::new(|| Ok(SEED)),
    ));

    // No store yet: the Host with the cycle off holds nothing.
    let bare = Arc::new(TransparencyLogAdapter::open(&db, 1).expect("log"));
    assert!(maos_bin::evidence_cycle::spawn_with(
        Arc::clone(&bare),
        &SignaturePolicy::default(),
        CheckpointInterval::Off,
        Arc::clone(&signer)
    )
    .is_none());
    assert!(maos_tlog::cycle_lock::try_acquire(&audit)
        .expect("lock")
        .is_some());
    drop(bare);

    // A store that an earlier run activated.
    let first = TransparencyLogAdapter::open(&db, 1).expect("log");
    let recorder = Arc::clone(&signer);
    first
        .start_evidence(
            EvidenceMode::Activate,
            Arc::clone(&signer) as _,
            &move || recorder.record_keys(),
        )
        .expect("activate");
    first.release_cycle_lock();
    drop(first);

    let served = Arc::new(TransparencyLogAdapter::open(&db, 2).expect("log"));
    assert!(maos_bin::evidence_cycle::spawn_with(
        Arc::clone(&served),
        &SignaturePolicy::default(),
        CheckpointInterval::Off,
        signer
    )
    .is_none());
    assert!(
        maos_tlog::cycle_lock::try_acquire(&audit)
            .expect("lock")
            .is_none(),
        "the Host holds the lock of the store it serves"
    );
    drop(served);
}
