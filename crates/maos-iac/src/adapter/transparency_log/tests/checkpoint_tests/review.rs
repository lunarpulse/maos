//! Review of 36.2-D: what a command leaves for the next one, what a scrub asks of the cycle, how a
//! window reads sealed files, and what a full disk does to a failure episode.

use super::*;
use std::time::Duration;

fn running(start: EvidenceStart) -> bool {
    matches!(start, EvidenceStart::Running { .. })
}

#[test]
fn new_origin_then_attach_backfills_to_a_signed_head_without_a_second_command() {
    let fx = Fx::new();
    fx.append(30);
    assert!(running(fx.start(EvidenceMode::Activate)));
    fx.log.run_cycle(&|| false).expect("first head");
    let old = fx.state().log_id;
    fx.log.release_cycle_lock();

    // What `maosctl audit new-origin` does, on an adapter of its own.
    let cli = TransparencyLogAdapter::open(&fx.db, 3).expect("cli adapter");
    let origin = cli.new_origin_evidence().expect("new origin");
    assert_ne!(origin.activation.log_id, old);
    let start = cli
        .start_evidence(EvidenceMode::Attach, Arc::clone(&fx.key) as _, &|| Ok(()))
        .expect("attach");
    assert!(
        matches!(start, EvidenceStart::Running { .. }),
        "an unsigned store of the new origin is attached, not refused: {start:?}"
    );
    let begun = std::time::Instant::now();
    while !fx.state().backfill_done {
        cli.run_cycle(&|| false).expect("backfill");
        assert!(begun.elapsed() < Duration::from_secs(30));
    }
    let state = fx.state();
    assert_eq!(state.log_id, origin.activation.log_id);
    assert_eq!(state.signed_size, Some(state.leaf_count));
    assert_eq!(
        fx.count("SELECT count(*) FROM tlog_receipt WHERE kind = 'backfill'"),
        1
    );
    let file = fx.file();
    assert_eq!((file.phase, file.log_id), (Phase::Active, state.log_id));
    let kept = fx
        .audit
        .join(maos_tlog::retired_store::retired_store_name(&old));
    assert!(kept.is_file(), "the store of the ended origin is kept");
}

#[test]
fn a_restart_after_a_killed_new_origin_continues_the_new_store_and_never_signs_the_old_id_again() {
    let fx = Fx::new();
    fx.append(30);
    assert!(running(fx.start(EvidenceMode::Activate)));
    fx.log.run_cycle(&|| false).expect("first head");
    let old = fx.state().log_id;
    fx.log.release_cycle_lock();
    let cli = TransparencyLogAdapter::open(&fx.db, 3).expect("cli adapter");
    let origin = cli.new_origin_evidence().expect("new origin");
    cli.release_cycle_lock();
    drop(cli);

    // `maos serve` starts next: it continues the new store, under the new id.
    let host = TransparencyLogAdapter::open(&fx.db, 4).expect("host adapter");
    let start = host
        .start_evidence(EvidenceMode::Activate, Arc::clone(&fx.key) as _, &|| Ok(()))
        .expect("start");
    assert!(
        matches!(start, EvidenceStart::Running { log_id, .. } if log_id == origin.activation.log_id)
    );
    host.run_cycle(&|| false).expect("backfill");
    assert_eq!(fx.state().log_id, origin.activation.log_id);
    assert_ne!(fx.state().log_id, old);
    assert_eq!(
        fx.count("SELECT count(*) FROM tlog_receipt WHERE kind = 'backfill'"),
        1
    );
}

#[test]
fn a_stale_bootstrap_marker_beside_a_signed_store_is_a_break_and_nothing_is_dropped() {
    let fx = Fx::new();
    fx.append(30);
    assert!(running(fx.start(EvidenceMode::Activate)));
    fx.log.run_cycle(&|| false).expect("first head");
    let old = fx.state().log_id;
    let nodes = fx.count("SELECT count(*) FROM tlog_checkpoint");
    fx.log.release_cycle_lock();
    signer_state::write(&fx.audit, &signer_state::SignerState::bootstrap([0x42; 16]))
        .expect("a marker of another origin");

    let host = TransparencyLogAdapter::open(&fx.db, 4).expect("host adapter");
    let start = host
        .start_evidence(EvidenceMode::Activate, Arc::clone(&fx.key) as _, &|| Ok(()))
        .expect("start");
    assert!(
        matches!(&start, EvidenceStart::Broken(b) if b.case.as_str() == "log_id_mismatch"),
        "{start:?}"
    );
    assert_eq!(fx.state().log_id, old);
    assert_eq!(fx.count("SELECT count(*) FROM tlog_checkpoint"), nodes);
}

#[test]
fn a_finished_scrub_forces_a_checkpoint_over_what_is_committed() {
    let fx = Fx::new();
    fx.log.bind_main_legal_holds().expect("hold authority");
    fx.append(20);
    assert!(running(fx.start(EvidenceMode::Activate)));
    fx.log.run_cycle(&|| false).expect("first head");
    assert_eq!(fx.count("SELECT count(*) FROM tlog_checkpoint"), 1);
    fx.append(3);

    let (frame_id, kind): (Vec<u8>, i64) = fx
        .reader()
        .query_row(
            "SELECT frame_id, kind FROM transparency_log WHERE rowid = 2",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("a row");
    fx.log
        .scrub_frame_body(
            frame_id.as_slice().try_into().expect("16 bytes"),
            kind,
            "gdpr-forget",
        )
        .expect("scrub");
    assert_eq!(
        fx.count("SELECT count(*) FROM tlog_checkpoint"),
        2,
        "the scrub asked for a head"
    );
    // The head covers every committed row, the scrub's own marker included.
    let committed = fx.count("SELECT max(rowid) FROM transparency_log");
    assert_eq!(fx.state().signed_size, u64::try_from(committed).ok());
    assert!(committed >= 23);
}

#[test]
fn a_window_opens_one_sealed_file_and_ends_with_it() {
    let fx = Fx::new();
    fx.append(35);
    fx.rotate(10);
    fx.rotate(20);
    fx.rotate(30);
    let ids = |window: &maos_tlog::RawWindow| -> Vec<i64> {
        window.rows.iter().map(RawRow::insertion_id).collect()
    };
    let mut after = 0;
    let mut seen = Vec::new();
    while after < 35 {
        let window = fx
            .log
            .read_range(after, 35, 1024, usize::MAX, true)
            .expect("window");
        assert!(window.last_id > after, "a window always moves on");
        seen.push((ids(&window).first().copied(), window.last_id));
        after = window.last_id;
    }
    assert_eq!(
        seen,
        vec![
            (Some(1), 10),
            (Some(11), 20),
            (Some(21), 30),
            (Some(31), 35)
        ],
        "one file per window, then the live log"
    );
}

#[test]
fn a_full_disk_writes_no_failed_row_and_so_no_lone_recovered_row() {
    let fx = Fx::new();
    fx.append(20);
    assert!(running(fx.start(EvidenceMode::Activate)));
    fx.log.run_cycle(&|| false).expect("first head");
    fx.append(200);

    // Fill the file to its limit through the adapter's own connection, as a full disk does.
    let pages: i64 = {
        let inner = fx.log.inner.lock();
        inner
            .conn
            .query_row("PRAGMA page_count", [], |r| r.get(0))
            .expect("pages")
    };
    fx.log
        .inner
        .lock()
        .conn
        .execute_batch(&format!("PRAGMA max_page_count = {pages}"))
        .expect("limit");
    // The panic of a refused append is the kernel's policy for frames; here it marks the point
    // where the file is full.
    for _ in 0..100_000 {
        let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            fx.append(1);
        }));
        if refused.is_err() {
            break;
        }
    }
    let error = fx.log.run_cycle(&|| false);
    assert!(error.is_err(), "a window cannot be written on a full disk");
    assert_eq!(
        fx.count("SELECT count(*) FROM transparency_log WHERE intent = 'checkpoint.failed'"),
        0,
        "the row could not be written"
    );

    fx.log
        .inner
        .lock()
        .conn
        .execute_batch("PRAGMA max_page_count = 1073741823")
        .expect("room again");
    fx.log.run_cycle(&|| false).expect("signs again");
    assert_eq!(
        fx.count("SELECT count(*) FROM transparency_log WHERE intent = 'checkpoint.recovered'"),
        0,
        "an episode that never announced its start does not announce its end"
    );
    assert!(fx.log.evidence_state().expect("state").failing.is_none());
}

/// The lines the loop reports while it runs `body` on a thread of its own, until `until` holds.
fn lines_of_the_loop(
    log: &TransparencyLogAdapter,
    key: &Arc<Key>,
    until: impl Fn(&[String]) -> bool,
) -> Vec<String> {
    let lines = std::sync::Mutex::new(Vec::<String>::new());
    let shutdown = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            log.run_checkpoint_loop(
                CheckpointInterval::Every(Duration::from_secs(10)),
                Arc::clone(key) as _,
                &|| Ok(()),
                &shutdown,
                &|line| lines.lock().expect("lines").push(line.to_owned()),
            );
        });
        let begun = std::time::Instant::now();
        while !until(&lines.lock().expect("lines")) && begun.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(20));
        }
        shutdown.store(true, Ordering::SeqCst);
        log.request_checkpoint_stop();
    });
    let collected = lines.lock().expect("lines").clone();
    collected
}

#[test]
fn the_loop_says_when_a_backfill_starts_and_ends_and_when_it_signed_a_hole() {
    let fx = Fx::new();
    fx.append(30);
    fx.log
        .inner
        .lock()
        .conn
        .execute("DELETE FROM transparency_log WHERE rowid = 15", [])
        .expect("a hole");
    let lines = lines_of_the_loop(&fx.log, &fx.key, |lines| {
        lines.iter().any(|l| l.starts_with("backfill finished"))
    });
    assert!(
        lines.iter().any(|l| l.starts_with("backfill starts")),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("gap_unexplained")),
        "{lines:?}"
    );
}

#[test]
fn the_loop_states_a_missing_segment_file_when_it_starts() {
    let fx = Fx::new();
    fx.append(30);
    fx.rotate(10);
    assert!(running(fx.start(EvidenceMode::Activate)));
    fx.log.run_cycle(&|| false).expect("backfill");
    fx.log.release_cycle_lock();
    let segment = fx.log.segment_registry().expect("registry")[0].clone();
    std::fs::remove_file(
        fx.log
            .segments_dir()
            .expect("dir")
            .join(segment.file_name()),
    )
    .expect("lose the file");

    let again = TransparencyLogAdapter::open(&fx.db, 5).expect("a restarted Host");
    let lines = lines_of_the_loop(&again, &fx.key, |lines| {
        lines
            .iter()
            .any(|l| l.starts_with("degraded_segment_files"))
    });
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("degraded_segment_files") && l.contains("missing")),
        "{lines:?}"
    );
}

#[test]
fn a_scrub_with_a_long_backlog_signs_over_what_is_leafed_and_leaves_the_catch_up_to_the_loop() {
    let fx = Fx::new();
    fx.log.bind_main_legal_holds().expect("hold authority");
    fx.append(20);
    assert!(running(fx.start(EvidenceMode::Activate)));
    fx.log.run_cycle(&|| false).expect("first head");
    let leafed = fx.state().leafed_through_id;
    fx.bulk(20_000);

    let (frame_id, kind): (Vec<u8>, i64) = fx
        .reader()
        .query_row(
            "SELECT frame_id, kind FROM transparency_log WHERE rowid = 2",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("a row");
    let begun = std::time::Instant::now();
    fx.log
        .scrub_frame_body(
            frame_id.as_slice().try_into().expect("16 bytes"),
            kind,
            "gdpr-forget",
        )
        .expect("scrub");
    assert!(
        begun.elapsed() < Duration::from_secs(3),
        "the scrub did not wait for a catch-up of twenty windows"
    );
    assert!(
        fx.state().leafed_through_id < leafed + 100,
        "no window was read on the scrub's thread"
    );
}

/// 36.2-D with 43.4: a rebuild of the evidence store (`new-origin`) resets the byte counter but keeps the claim table.
/// The claims it kept were charged before, so the rebuild charges them again: their retirement then releases bytes the
/// counter holds (it falls to zero and never goes below), and rotation is not asked for early.
#[test]
fn a_rebuilt_evidence_store_keeps_the_claim_table_and_charges_the_claims_again() {
    use crate::adapter::transparency_log::{task_claim_charge, TaskEvent, TaskEventKind};
    const TASKS: [&str; 2] = ["01REBUILDAAAAAAAAAAAAAAAAA", "01REBUILDBBBBBBBBBBBBBBBBB"];
    let fx = Fx::new();
    fx.append(5);
    assert!(running(fx.start(EvidenceMode::Activate)));
    let counter = |log_db: &std::path::Path| -> i64 {
        let conn = rusqlite::Connection::open(log_db).expect("reader");
        conn.query_row(
            "SELECT store_bytes FROM tlog_state WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .expect("the counter")
    };
    let claims = |log_db: &std::path::Path| -> i64 {
        let conn = rusqlite::Connection::open(log_db).expect("reader");
        conn.query_row(
            "SELECT COUNT(*) FROM transparency_log_task_events",
            [],
            |row| row.get(0),
        )
        .expect("the claims")
    };
    for task in TASKS {
        let intent = format!("task.{task}:accepted");
        let correlation = format!("maos.task/{task}");
        fx.log
            .append_task_event(&TaskEvent {
                task_id: task,
                kind: TaskEventKind::Accepted,
                spirit_pid: 7,
                intent: &intent,
                correlation_id: &correlation,
                payload: br#"{"task_id":"x"}"#,
                claimed: true,
            })
            .expect("claim");
    }
    let charge: i64 = TASKS
        .iter()
        .map(|task| task_claim_charge(task, TaskEventKind::Accepted))
        .sum();
    fx.log.release_cycle_lock();

    // What `maosctl audit new-origin` does: the tree store is dropped and built again, the counter starts over.
    let cli = TransparencyLogAdapter::open(&fx.db, 3).expect("cli adapter");
    cli.new_origin_evidence().expect("new origin");
    assert_eq!(claims(&fx.db), 2, "the rebuild keeps the claim table");
    assert_eq!(
        counter(&fx.db),
        charge,
        "the rebuilt counter holds the claims that were charged before it"
    );

    // Retirement releases exactly what the rebuild charged: never below zero, back to zero when both are gone.
    cli.retire_task_claims(TASKS[0], 7)
        .expect("retire the first");
    assert_eq!(
        counter(&fx.db),
        task_claim_charge(TASKS[1], TaskEventKind::Accepted)
    );
    cli.retire_task_claims(TASKS[1], 7)
        .expect("retire the second");
    assert_eq!(counter(&fx.db), 0);
}
