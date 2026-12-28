#![forbid(unsafe_code)]
#![cfg(feature = "network")]

//! E36 story 36.2-A — dormancy. After the dormant evidence infrastructure lands (the tree crate, the
//! table definitions, the one log-connection opener, the store counter) and before activation
//! (36.2-D), a Host's audit store holds no evidence store: no `tlog_*` table, no writer-interlock
//! trigger, no `tlog-signer.state`, no lock file of the evidence writers and no checkpoint row.
//! Rotation, scrub and expiry behave exactly as before.
//!
//! The Host's audit store is composed here the way the Host composes it (`main.rs` opens the log
//! with `open_with_global_legal_holds` and installs the daemon sealer) and driven through the same
//! entry points the policy task uses: `rotate_once` for rotation and expiry, `scrub_forget_frames`
//! for a forget. The test claims "no evidence head issued"; it does not claim any offline check.
//!
//! PROVEN RED: creating a `tlog_state` table through a raw connection after the expiry (or any
//! code that installs the interlock trigger or writes `tlog-signer.state`) fails the final test.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use maos_cli::audit_rotation::{rotate_once, DaemonSealer, RotationPolicy};
use maos_domain::invariants::i3::FrameOrigin;
use maos_iac::adapter::transparency_log::{
    FrameKind, FrameRowWrite, RotationOutcome, TransparencyLogAdapter, KEEP_FLOOR_DAYS,
};

const SEED: [u8; 32] = [0x36; 32];
const NONCE: u64 = 0x36_2a;
const ALL: i64 = i64::MAX;
const DAY_NS: i64 = 86_400 * 1_000_000_000;

fn put(tl: &TransparencyLogAdapter, n: u32, body: &str) {
    let mut id = [0xEE; 16];
    id[..4].copy_from_slice(&n.to_be_bytes());
    let written = tl
        .insert_frame_event_with_id(
            Some(id),
            FrameKind::TaskAssign,
            7,
            "",
            "",
            None,
            &format!("test.frame.{n}"),
            body.as_bytes(),
            FrameOrigin::HumanAuthored,
        )
        .into_inner();
    assert_eq!(written, FrameRowWrite::Written, "frame {n}");
}

fn now_ns() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as i64
}

fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files_under(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// Table and trigger names of one database file that belong to the evidence store or its interlock.
/// `tlog_op` is the one table a dormant Host may hold (the first sealed scrub creates it, contract
/// v1.6.0 `r2_dormant_tlog_op`); every other `tlog_` table and every interlock trigger is absent.
/// The evidence store's tables and triggers. The task claim table's own trigger (story 43.4: only the retirement path
/// deletes a claim) calls `maos_tlog_writer()` too, but it is the claim table's, present on every Host, and no evidence.
fn evidence_objects(db: &Path) -> Vec<String> {
    let conn =
        rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let mut statement = conn
        .prepare(
            "SELECT type || ' ' || name FROM sqlite_master \
             WHERE (type = 'table' AND name LIKE 'tlog\\_%' ESCAPE '\\' AND name <> 'tlog_op') \
                OR (type = 'trigger' AND sql LIKE '%maos_tlog_writer%' \
                    AND name <> 'transparency_log_task_events_retire_only')",
        )
        .unwrap();
    let rows = statement.query_map([], |row| row.get(0)).unwrap();
    rows.map(|row| row.unwrap()).collect()
}

#[test]
fn a_host_that_rotates_scrubs_and_expires_creates_no_evidence_store() {
    let root = tempfile::tempdir().unwrap();
    let audit = root.path().join("audit");
    std::fs::create_dir_all(&audit).unwrap();
    let db = audit.join("transparency.sqlite");
    let tl = Arc::new(
        TransparencyLogAdapter::open_with_global_legal_holds(&db, &db, NONCE).expect("open log"),
    );
    tl.install_segment_sealer(Arc::new(DaemonSealer::new(SEED, None, None)))
        .expect("one sealer");

    put(&tl, 1, r#"{"principal_id":"user:alice","note":"secret-1"}"#);
    put(&tl, 2, "plain");
    put(&tl, 3, "newest, stays live");
    let aged = now_ns() - 200 * DAY_NS;
    {
        let raw = rusqlite::Connection::open(&db).unwrap();
        raw.execute(
            "UPDATE transparency_log SET timestamp_ns = ?1 WHERE rowid IN (1, 2)",
            [aged],
        )
        .unwrap();
    }

    // Rotation: a one-byte limit makes the byte trigger fire, so `rotation_due` (which now reads
    // the evidence counter) decides, exactly as before.
    let rotate = RotationPolicy {
        rotate_bytes: 1,
        rotate_days: 36_500,
        keep_days: None,
    };
    let report = rotate_once(&tl, &rotate, ALL, false, false).expect("rotation");
    match report.outcome {
        Some(RotationOutcome::Sealed(segment)) => {
            assert_eq!(segment.seq, 1);
            assert_eq!(segment.row_count, 2);
        }
        other => panic!("expected a sealed segment, got {other:?}"),
    }

    // Scrub: a forget reaches the sealed row and re-seals the segment.
    let (_, frames, _, held, malformed) = tl.scrub_forget_frames("user:alice").expect("forget");
    assert_eq!(
        frames.len(),
        1,
        "the sealed row of the principal: {frames:?}"
    );
    assert!(held.is_empty() && malformed.is_empty());

    // Expiry: the aged segment (200 days) goes at the 184-day floor.
    let expire = RotationPolicy {
        rotate_bytes: u64::MAX,
        rotate_days: 36_500,
        keep_days: Some(KEEP_FLOOR_DAYS),
    };
    let report = rotate_once(&tl, &expire, ALL, false, true).expect("expiry");
    assert_eq!(report.expired, vec![1]);

    // Dormancy: nothing of the evidence store exists anywhere under the Host's root.
    let mut files = Vec::new();
    files_under(root.path(), &mut files);
    let names: Vec<String> = files
        .iter()
        .map(|file| file.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    // `tlog.erasure.lock` is not evidence: every scrub takes that flock first, dormant or not
    // (story 36.2-B, one lock order), so the empty lock file is allowed and nothing else is.
    for forbidden in ["tlog-signer.state", "tlog.cycle.lock"] {
        assert!(
            !names.iter().any(|name| name == forbidden),
            "{forbidden} exists: {names:?}"
        );
    }
    assert!(
        !names.iter().any(|name| name.ends_with(".note")),
        "a checkpoint note exists: {names:?}"
    );
    for file in &files {
        if file.extension().is_some_and(|ext| ext == "sqlite") {
            assert_eq!(evidence_objects(file), Vec::<String>::new(), "{file:?}");
        }
    }
    let raw =
        rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let checkpoint_rows: i64 = raw
        .query_row(
            "SELECT count(*) FROM transparency_log WHERE intent LIKE 'checkpoint.%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(checkpoint_rows, 0, "no checkpoint row was written");
}
