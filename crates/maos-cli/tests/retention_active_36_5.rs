#![forbid(unsafe_code)]

//! Story 36.5 over an ACTIVE evidence store: expiry at the configured age on a simulated clock, a
//! hold and a hole in the middle of the history, erasure inside the floor, and the audit status in
//! every evidence condition, read by the Host that runs the store and by a process that only reads
//! the files. The log, the sealer and the signer are the production ones (`evidence_rig`); the
//! verifier is the unchanged `tools/verify-evidence/verify.py`.
//!
//! Each test names its planted red; the reds are run in the cargo session of the story.

mod evidence_rig;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use evidence_rig::{Rig, DAY_NS};
use maos_domain::invariants::i3::FrameOrigin;
use maos_iac::adapter::transparency_log::{
    FrameKind, RetentionStatus, RotationError, StatusInputs, TransparencyLogAdapter,
    KEEP_FLOOR_DAYS,
};

const PRINCIPAL: &str = "user:retention-active-36-5";

fn append_body(rig: &Rig, count: usize, body: &str) {
    for _ in 0..count {
        let _ = rig.tl.insert_frame_event(
            FrameKind::TelemetryEvent,
            7,
            None,
            "test.row",
            body.as_bytes(),
            FrameOrigin::Kernel,
        );
    }
}

/// Settle, then seal everything below the newest row into the next segment; returns its seq.
fn seal(rig: &Rig) -> u64 {
    rig.settle();
    let high = rig.tl.max_insertion_id().expect("high water");
    rig.tl.rotate_through(high - 1, i64::MAX).expect("seal");
    rig.settle();
    rig.tl
        .segment_registry()
        .expect("registry")
        .iter()
        .map(|s| s.seq)
        .max()
        .expect("a segment")
}

fn started() -> Rig {
    let rig = Rig::new();
    rig.start();
    rig.settle();
    rig
}

fn inputs(tl: &TransparencyLogAdapter, keep: Option<u64>, now_ns: u64) -> StatusInputs {
    StatusInputs {
        keep_days: Ok(keep),
        policy_unknown: None,
        rotate_bytes: u64::MAX,
        rotate_days: 30,
        due_gate_secs: 3600,
        now_ns,
        key: Ok(()),
        // An adapter that only reads the files has no hold authority bound; this world has no holds.
        legal_holds: tl.legal_hold_principals().or_else(|_| Ok(Vec::new())),
        rotation_refusal: None,
    }
}

fn status(tl: &TransparencyLogAdapter, keep: Option<u64>) -> RetentionStatus {
    tl.retention_status(&inputs(tl, keep, evidence_rig::now_ns()))
}

/// E36-REQ-37, -79: a segment expires when its newest row is older than the larger of the setting
/// and the floor. Under a 365-day setting nothing expires at the floor plus one day or at 365
/// days; the segment expires after 365 days; a value below the floor is refused by the library.
///
/// PLANTED RED: expire at the floor instead of the setting (`threshold` from `KEEP_FLOOR_DAYS`):
/// the day-185 call expires the segment and the first assertion fails.
#[test]
fn expiry_waits_for_the_setting_and_never_for_the_floor() {
    let rig = started();
    append_body(&rig, 3, "plain");
    append_body(&rig, 1, "newest of the batch");
    let seq = seal(&rig);
    let newest = rig.tl.segment_registry().unwrap()[0].max_timestamp_ns as u64;
    let at = |days: u64| newest + days * DAY_NS;

    assert_eq!(
        rig.tl
            .expire_segments(365, at(KEEP_FLOOR_DAYS + 1))
            .unwrap(),
        Vec::<u64>::new()
    );
    assert_eq!(
        rig.tl.expire_segments(365, at(365)).unwrap(),
        Vec::<u64>::new(),
        "day 365"
    );
    let early = status(&rig.tl, Some(365));
    assert_eq!(early.retention_state, "bounded", "{:?}", early.degraded);
    match rig.tl.expire_segments(KEEP_FLOOR_DAYS - 1, at(400)) {
        Err(RotationError::KeepBelowFloor(183)) => {}
        other => panic!("{other:?}"),
    }
    assert!(
        rig.tl.segment_registry().unwrap()[0]
            .expired_at_ns
            .is_none(),
        "the refused call deleted nothing"
    );
    assert_eq!(
        rig.tl.expire_segments(365, at(366)).unwrap(),
        vec![seq],
        "day 366"
    );
    assert!(rig.tl.segment_registry().unwrap()[0]
        .expired_at_ns
        .is_some());
}

/// E36-REQ-80: a segment that holds a frame of a principal under legal hold stays whatever its
/// age; an eligible whole segment next to it expires; the history that remains verifies, with an
/// expired range in the middle.
///
/// PLANTED RED: leave the hold check out of `eligible`: segment 1 expires too and the first
/// assertion fails.
#[test]
fn a_held_segment_stays_and_a_hole_in_the_middle_of_the_history_verifies() {
    let rig = started();
    append_body(&rig, 2, &format!(r#"{{"principal_id":"{PRINCIPAL}"}}"#));
    append_body(&rig, 1, "boundary");
    let held = seal(&rig);
    append_body(&rig, 3, "plain");
    let middle = seal(&rig);
    append_body(&rig, 3, "plain, newer");
    let young = seal(&rig);
    assert_eq!((held, middle, young), (1, 2, 3));
    rig.tl
        .place_legal_hold(PRINCIPAL, "litigation", None, 1)
        .expect("hold");

    let middle_newest = rig.tl.segment_registry().unwrap()[1].max_timestamp_ns as u64;
    // Segment 2 is the only one that is both due and unheld; segment 3's newest row is later.
    let now = middle_newest + 365 * DAY_NS + 1;
    assert_eq!(rig.tl.expire_segments(365, now).unwrap(), vec![middle]);
    let registry = rig.tl.segment_registry().unwrap();
    assert!(
        registry[0].expired_at_ns.is_none(),
        "the held segment stays"
    );
    assert!(registry[1].expired_at_ns.is_some());
    assert!(
        registry[2].expired_at_ns.is_none(),
        "the young segment stays"
    );

    // The status says what keeps segment 1, and the segment list the hole.
    let held_status = rig.tl.retention_status(&inputs(&rig.tl, Some(365), now));
    assert_eq!(held_status.retention_state, "degraded_hold");
    assert_eq!(held_status.degraded[0].span, Some((1, 1)));

    append_body(&rig, 2, "after the expiry");
    rig.settle();
    let bundle = rig.export("hole", None);
    let (exit, verdict, shown) = rig.verify(&bundle, None, false);
    assert_eq!(exit, 0, "{shown}");
    assert_eq!(verdict["counts"]["failed"], 0, "{shown}");
    assert!(
        verdict["counts"]["expired"].as_u64().unwrap() > 0,
        "{shown}"
    );
}

/// E36-REQ-60 (OD-9 A): a forget names rows younger than the floor and scrubs them, live and in a
/// sealed segment, with signed receipts; no segment expires and the floor changes nothing.
///
/// PLANTED RED: make the scrub refuse rows younger than the floor: the frames stay readable and
/// the payload assertions fail.
#[test]
fn a_forget_inside_the_floor_scrubs_live_and_sealed_rows_and_expires_nothing() {
    let rig = started();
    append_body(
        &rig,
        2,
        &format!(r#"{{"principal_id":"{PRINCIPAL}","note":"secret"}}"#),
    );
    append_body(&rig, 1, "boundary");
    let seq = seal(&rig);
    append_body(
        &rig,
        2,
        &format!(r#"{{"principal_id":"{PRINCIPAL}","note":"live"}}"#),
    );
    append_body(&rig, 1, "newest");
    rig.settle();
    let receipts_before: i64 = rig
        .writer()
        .query_row("SELECT count(*) FROM tlog_receipt", [], |r| r.get(0))
        .unwrap();

    let (_, frames, _, held, malformed) = rig.tl.scrub_forget_frames(PRINCIPAL).expect("forget");
    assert!(frames.len() >= 4, "live and sealed rows: {frames:?}");
    assert!(held.is_empty() && malformed.is_empty());
    rig.settle();

    let mentions = |conn: &rusqlite::Connection| -> i64 {
        conn.query_row(
            "SELECT count(*) FROM transparency_log WHERE instr(CAST(payload_redacted AS TEXT), ?1) > 0",
            [PRINCIPAL],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(mentions(&rig.writer()), 0, "the live rows are scrubbed");
    let sealed = rusqlite::Connection::open_with_flags(
        rig.audit.join("segments").join(format!("{seq:010}.sqlite")),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    assert_eq!(mentions(&sealed), 0, "the sealed rows are scrubbed");
    let receipts_after: i64 = rig
        .writer()
        .query_row("SELECT count(*) FROM tlog_receipt", [], |r| r.get(0))
        .unwrap();
    assert!(
        receipts_after > receipts_before,
        "signed scrub receipts were written"
    );
    assert_eq!(rig.tl.erasure_state().unwrap().scrub_unreceipted, 0);
    // The floor limits expiry only: nothing is due at the floor and nothing expired.
    assert!(rig
        .tl
        .expire_segments(KEEP_FLOOR_DAYS, evidence_rig::now_ns() + DAY_NS)
        .unwrap()
        .is_empty());
    assert!(rig
        .tl
        .segment_registry()
        .unwrap()
        .iter()
        .all(|s| s.expired_at_ns.is_none()));
}

/// E36-REQ-76, -128 with a backfill running, then done; and a Host with no evidence key whose
/// backfill never ends says in plain words that nothing expires.
///
/// PLANTED RED: leave the backfill out of `degraded`: the state reads `bounded` while the backfill
/// runs and the first assertion fails.
#[test]
fn an_unfinished_backfill_reads_degraded_and_a_host_without_a_key_says_nothing_expires() {
    let rig = Rig::new();
    append_body(&rig, 5, "history before activation");
    rig.start(); // activated, not yet backfilled
    let running = status(&rig.tl, Some(KEEP_FLOOR_DAYS));
    assert_eq!(
        running.retention_state, "degraded_backfill",
        "{:?}",
        running.degraded
    );
    assert!(running.backfill_progress.is_some());
    assert!(running.degraded[0].cause.contains("backfill"));
    assert!(running.to_json()["backfill_progress"]["backfill_target_id"].is_number());

    let mut no_key = inputs(&rig.tl, Some(KEEP_FLOOR_DAYS), evidence_rig::now_ns());
    no_key.key = Err("operator audit key unavailable: no key file".into());
    let blind = rig.tl.retention_status(&no_key);
    assert_eq!(blind.retention_state, "degraded_key_missing");
    let words = blind.summary.join("\n");
    assert!(
        words.contains("Nothing expires") && words.contains("no evidence key"),
        "{words}"
    );
    assert!(words.contains("backfill"), "{words}");

    rig.settle();
    let done = status(&rig.tl, Some(KEEP_FLOOR_DAYS));
    assert_eq!(done.retention_state, "bounded", "{:?}", done.degraded);
    assert!(done.latest_checkpoint_size.unwrap() >= 5);
    assert!(done.latest_checkpoint_signed_at.is_some());
    assert!(done.tail_size.is_some());
    assert!(done.bytes_tree_store.is_some());
}

/// A process that only reads the files (the Host is stopped) reads the same conditions: a clear
/// store reads `bounded`; a lost signer file reads `degraded_continuity`; a missing segment file
/// reads `degraded_segment_files` with its span.
///
/// PLANTED RED: skip `inspect` in the offline read: the broken store reads `bounded` and the
/// continuity assertion fails.
#[test]
fn a_status_of_a_stopped_host_reads_continuity_and_segment_files_from_the_files() {
    let rig = started();
    append_body(&rig, 3, "plain");
    append_body(&rig, 1, "boundary");
    let seq = seal(&rig);
    rig.writer()
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
        .ok();

    let offline = || TransparencyLogAdapter::open_read_only(&rig.db).expect("read-only open");
    let clear = status(&offline(), Some(KEEP_FLOOR_DAYS));
    assert_eq!(
        clear.retention_state, "bounded",
        "{:?} {:?}",
        clear.degraded, clear.unreadable
    );
    assert!(!clear.running);

    let segment = rig.audit.join("segments").join(format!("{seq:010}.sqlite"));
    let kept = std::fs::read(&segment).unwrap();
    std::fs::remove_file(&segment).unwrap();
    let files = status(&offline(), Some(KEEP_FLOOR_DAYS));
    assert_ne!(files.retention_state, "bounded");
    let fault = files
        .degraded
        .iter()
        .find(|d| d.state == "degraded_segment_files")
        .expect("the missing file is named");
    assert_eq!(fault.span, Some((seq, seq)));
    std::fs::write(&segment, kept).unwrap();

    let signer = rig.audit.join("tlog-signer.state");
    let bytes = std::fs::read(&signer).unwrap();
    std::fs::remove_file(&signer).unwrap();
    let broken = status(&offline(), Some(KEEP_FLOOR_DAYS));
    assert_eq!(
        broken.retention_state, "degraded_continuity",
        "{:?}",
        broken.degraded
    );
    assert!(
        broken.degraded[0].cause.contains("signer"),
        "{}",
        broken.degraded[0].cause
    );
    std::fs::write(&signer, bytes).unwrap();
}

/// A status called while a rotation runs always answers with a known state and never panics or
/// waits for the rotation.
#[test]
fn a_status_during_a_rotation_always_answers() {
    let rig = started();
    let known = [
        "bounded",
        "unbounded_unset",
        "degraded_hold",
        "degraded_open_erasure",
        "degraded_key_missing",
        "degraded_rotation_blocked",
        "degraded_backfill",
        "degraded_continuity",
        "degraded_segment_files",
        "degraded_erasure_recovery",
        "scrub_wal_pending",
        "degraded_unreadable",
    ];
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            for round in 0..5 {
                append_body(&rig, 6, &format!("round {round}"));
                let high = rig.tl.max_insertion_id().unwrap();
                let _ = rig.tl.rotate_through(high - 1, i64::MAX);
            }
        });
        for _ in 0..25 {
            let state = status(&rig.tl, Some(KEEP_FLOOR_DAYS));
            assert!(
                known.contains(&state.retention_state),
                "{}",
                state.retention_state
            );
            if state.retention_state == "bounded" {
                assert!(state.unreadable.is_empty());
            }
        }
        worker.join().expect("the rotation thread");
    });
}

/// The status verb writes nothing (review of 36.5, finding 9): a dead exporter's partial and its
/// marker are still there after it, and it answers on a read-only disk.
///
/// PLANTED RED: call `remove_stale_export_partials` from `compose`: the partial is gone and the
/// first assertion fails.
#[test]
fn the_status_removes_nothing_and_answers_on_a_read_only_disk() {
    let rig = started();
    append_body(&rig, 2, "plain");
    rig.settle();
    let partial = rig.dir.path().join("bundle.partial");
    std::fs::write(&partial, b"a payload a scrub has since erased").unwrap();
    let exports = rig.audit.join("exports");
    std::fs::create_dir_all(&exports).unwrap();
    let marker = exports.join("dead-1.marker");
    std::fs::write(&marker, format!("{}\n", partial.display())).unwrap();
    let body = maos_cli::audit_status::compose(
        &rig.tl,
        &inputs(&rig.tl, Some(KEEP_FLOOR_DAYS), evidence_rig::now_ns()),
    );
    assert!(
        partial.exists() && marker.exists(),
        "a read verb deletes nothing"
    );
    assert!(body.get("export_partials").is_none(), "{body}");
    assert_eq!(body["retention_state"], "bounded", "{body}");

    // A read-only copy of the store: the status either cannot open it (the command then exits 2,
    // never a healthy-looking answer) or reads it without writing.
    rig.writer()
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
        .ok();
    let copy = tempfile::tempdir().unwrap();
    let audit = copy.path().join("audit");
    copy_tree(&rig.audit, &audit);
    for name in ["transparency.sqlite-wal", "transparency.sqlite-shm"] {
        let _ = std::fs::remove_file(audit.join(name));
    }
    set_readonly(&audit);
    let probe = std::fs::write(audit.join("probe"), b"x");
    if probe.is_ok() {
        eprintln!("SKIP: the process can write a read-only directory (privileged)");
        let _ = std::fs::remove_file(audit.join("probe"));
        make_writable(&audit);
        return;
    }
    match TransparencyLogAdapter::open_read_only(&audit.join("transparency.sqlite")) {
        Err(_) => {}
        Ok(tl) => {
            let state = status(&tl, Some(KEEP_FLOOR_DAYS));
            // A WAL database on read-only media may not be readable without its -shm file: then
            // the status says what it could not read, and never `bounded` over it.
            match state.retention_state {
                "bounded" => {}
                "degraded_unreadable" => assert!(!state.unreadable.is_empty()),
                other => panic!("{other}: {:?}", state.degraded),
            }
        }
    }
    make_writable(&audit);
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else if entry.file_name() != "tlog.cycle.lock" {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn walk(dir: &Path, mode_dir: u32, mode_file: u32) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            walk(&entry.path(), mode_dir, mode_file);
            std::fs::set_permissions(entry.path(), std::fs::Permissions::from_mode(mode_dir))
                .unwrap();
        } else {
            std::fs::set_permissions(entry.path(), std::fs::Permissions::from_mode(mode_file))
                .unwrap();
        }
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode_dir)).unwrap();
}

fn set_readonly(dir: &Path) {
    walk(dir, 0o555, 0o444);
}

fn make_writable(dir: &Path) {
    walk(dir, 0o755, 0o644);
}

/// Finding 4: a process that answers for a stopped Host reads the policy from the Host file (a set
/// variable winning), and with no file says the policy is not known: never `unbounded_unset` and
/// never `bounded`.
///
/// PLANTED RED: read the policy from the environment alone: a file that sets 365 days reads
/// `unbounded_unset` and the first assertion fails.
#[test]
fn an_offline_status_reads_the_policy_from_the_host_file_and_never_guesses() {
    use maos_cli::audit_status::{policy_from_file, status_inputs, PolicySource};
    let rig = started();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("host.toml");
    std::fs::write(
        &file,
        "[host]\naudit_keep_days = 365\naudit_rotate_days = '7'\n",
    )
    .unwrap();
    let none = |_: &str| None::<String>;
    let policy = policy_from_file(&file, &none).expect("a file that sets 365");
    assert_eq!((policy.keep_days, policy.rotate_days), (Some(365), 7));
    let held = |name: &str| (name == "MAOS_AUDIT_KEEP_DAYS").then(|| "200".to_string());
    assert_eq!(policy_from_file(&file, &held).unwrap().keep_days, Some(200));
    std::fs::write(&file, "[host]\naudit_keep_days = 90\n").unwrap();
    assert!(policy_from_file(&file, &none).unwrap_err().contains("184"));
    std::fs::write(&file, "[host]\n").unwrap();
    assert_eq!(policy_from_file(&file, &none).unwrap().keep_days, None);

    // With a file the state is the file's: unset reads unbounded_unset.
    let holds: Result<Vec<String>, String> = Ok(Vec::new());
    let inputs = status_inputs(holds.clone(), None, PolicySource::HostFile(&file));
    assert!(inputs.policy_unknown.is_none());
    // With no file the policy is not known, whatever else is clear.
    let unknown = status_inputs(holds, None, PolicySource::Unknown);
    let status = rig.tl.retention_status(&StatusInputs {
        key: Ok(()),
        ..unknown
    });
    assert_eq!(
        status.retention_state, "degraded_unreadable",
        "{:?}",
        status.degraded
    );
    assert!(status
        .unreadable
        .iter()
        .any(|u| u.contains("audit_keep_days is not known")));
}
