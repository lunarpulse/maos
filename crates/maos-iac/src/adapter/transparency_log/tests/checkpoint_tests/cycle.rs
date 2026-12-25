use super::*;
use std::time::{Duration, Instant};

fn running(start: EvidenceStart) -> bool {
    matches!(start, EvidenceStart::Running { .. })
}

#[test]
fn a_started_adapter_signs_heads_over_sealed_segments_and_the_live_log() {
    let fx = Fx::new();
    fx.append(30);
    fx.rotate(15);
    fx.append(10);

    // Activation: the marker, the store with its backfill target, the triggers.
    let start = fx.start(EvidenceMode::Activate);
    assert!(matches!(
        start,
        EvidenceStart::Running {
            activated: true,
            ..
        }
    ));
    assert_eq!(fx.file().phase, Phase::Bootstrap);
    let target = fx.log.max_insertion_id().expect("high water");
    assert_eq!(fx.state().backfill_target_id, target);
    assert!(maos_tlog::activate::missing_triggers(&fx.reader())
        .expect("triggers")
        .is_empty());

    // The first cycle backfills across the segment and the live file, signs the one receipt and
    // the first head, and the file follows the database.
    let report = fx.log.run_cycle(&|| false).expect("cycle");
    assert!(report.backfill_receipt);
    assert_eq!(report.heads.len(), 1);
    let state = fx.state();
    assert!(state.backfill_done);
    assert_eq!(state.signed_size, Some(state.leaf_count));
    assert_eq!(state.leaf_count, u64::try_from(target).expect("id"));
    assert_eq!(state.frontier.root(), fx.independent_root());
    assert_eq!(report.heads[0].root, state.frontier.root());
    let file = fx.file();
    assert_eq!(
        (file.phase, file.last.map(|h| h.size)),
        (Phase::Active, Some(state.leaf_count))
    );
    let recomputed = fx
        .log
        .recompute_signed_root()
        .expect("recompute")
        .expect("a head");
    assert_eq!(recomputed.signed_root, recomputed.recomputed_root);

    // An old binary has no `maos_tlog_writer()`: it can read and append, and cannot mutate.
    let old = rusqlite::Connection::open(&fx.db).expect("old binary");
    assert!(old
        .execute("UPDATE transparency_log SET kind = kind", [])
        .is_err());

    // A second process wanting the cycle gets `checkpoint_cycle_busy`.
    let second = TransparencyLogAdapter::open(&fx.db, 2).expect("second adapter");
    let busy = second.start_evidence(EvidenceMode::Attach, Arc::clone(&fx.key) as _, &|| Ok(()));
    assert!(matches!(busy, Err(EvidenceError::CycleBusy)), "{busy:?}");

    // Later rows are signed by the next tick, at the leaf count.
    fx.append(5);
    let next = fx.log.run_cycle(&|| false).expect("cycle");
    assert!(!next.backfill_receipt);
    assert_eq!(fx.state().signed_size, Some(fx.state().leaf_count));
    assert_eq!(fx.state().frontier.root(), fx.independent_root());
}

#[test]
fn a_key_removed_mid_run_keeps_appending_and_writes_one_failed_row_and_one_recovered_row() {
    let fx = Fx::new();
    fx.append(20);
    assert!(running(fx.start(EvidenceMode::Activate)));
    fx.log.run_cycle(&|| false).expect("first head");
    let head = fx.state().signed_size;

    fx.key.available.store(false, Ordering::SeqCst);
    fx.append(5);
    for _ in 0..2 {
        let error = fx.log.run_cycle(&|| false).expect_err("no key, no head");
        assert_eq!(error.code(), "checkpoint_key_unavailable");
    }
    // Appends went on, the head did not move, and the episode wrote one row.
    fx.append(5);
    assert_eq!(fx.state().signed_size, head);
    assert_eq!(
        fx.count("SELECT count(*) FROM transparency_log WHERE intent = 'checkpoint.failed'"),
        1
    );
    let state = fx.log.evidence_state().expect("state");
    assert_eq!(
        state.failing.map(|f| f.code),
        Some("checkpoint_key_unavailable")
    );

    fx.key.available.store(true, Ordering::SeqCst);
    let report = fx.log.run_cycle(&|| false).expect("signs again");
    assert!(!report.heads.is_empty());
    assert_eq!(
        fx.count("SELECT count(*) FROM transparency_log WHERE intent = 'checkpoint.recovered'"),
        1
    );
    assert_eq!(
        fx.count("SELECT count(*) FROM transparency_log WHERE intent = 'checkpoint.failed'"),
        1
    );
    assert!(fx.log.evidence_state().expect("state").failing.is_none());
}

#[test]
fn a_missing_or_resized_segment_file_is_degraded_segment_files_and_not_a_break() {
    let fx = Fx::new();
    fx.append(20);
    fx.rotate(10);
    assert!(fx.log.check_segment_files().expect("check").is_empty());
    let segment = fx.log.segment_registry().expect("registry")[0].clone();
    let path = fx
        .log
        .segments_dir()
        .expect("dir")
        .join(segment.file_name());

    // A resized file: its header records another size than its length.
    let len = std::fs::metadata(&path).expect("meta").len();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("open")
        .set_len(len - 1)
        .expect("truncate");
    let faults = fx.log.check_segment_files().expect("check");
    assert_eq!(faults.len(), 1);
    assert_eq!(faults[0].seq, segment.seq);

    // A missing file.
    std::fs::remove_file(&path).expect("remove");
    let faults = fx.log.check_segment_files().expect("check");
    assert_eq!(faults[0].problem, "the file is missing");

    // The status shows it and continuity stands: the next start still activates and signs.
    let started = fx.start(EvidenceMode::Activate);
    assert!(running(started));
    let state = fx.log.evidence_state().expect("state");
    assert!(state.degraded_segment_files.is_some());
    assert!(state.degraded_continuity.is_none());
}

#[test]
fn a_segment_a_pending_operation_is_replacing_raises_no_segment_status() {
    let fx = Fx::new();
    fx.append(20);
    fx.rotate(10);
    let segment = fx.log.segment_registry().expect("registry")[0].clone();
    let path = fx
        .log
        .segments_dir()
        .expect("dir")
        .join(segment.file_name());
    std::fs::remove_file(&path).expect("a half-finished reseal moved the file");
    let conn = open_log_connection(&fx.db, LogRole::Segment).expect("writer");
    maos_tlog::op::insert_op(
        &conn,
        &maos_tlog::op::NewOp {
            seq: i64::try_from(segment.seq).expect("seq"),
            first_id: segment.first_rowid,
            last_id: segment.last_rowid,
            intent_id: None,
            replacements: b"x",
            staged_names: "a\nb\nc",
            started_ns: 0,
        },
    )
    .expect("pending operation");
    assert!(fx.log.check_segment_files().expect("check").is_empty());
}

/// Wait until the backfill of `fx` has leafed something, so a request meets a tick in flight.
fn wait_for_progress(fx: &Fx) {
    let begun = Instant::now();
    while fx.state().leafed_through_id == 0 {
        assert!(
            begun.elapsed() < Duration::from_secs(20),
            "no window ever ran"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_forced_checkpoint_waits_for_neither_the_erasure_flock_nor_a_backfill() {
    let fx = Fx::new();
    fx.bulk(4000);
    assert!(running(fx.start(EvidenceMode::Activate)));

    // The erasure flock is not the cycle's lock: a scrub holds it exclusively and the forced
    // checkpoint after it neither waits for it nor needs it.
    let _scrub =
        maos_tlog::erasure_lock::acquire(&fx.audit, maos_tlog::erasure_lock::Mode::Exclusive)
            .expect("erasure flock");
    std::thread::scope(|scope| {
        let tick = scope.spawn(|| fx.log.run_cycle(&|| false));
        wait_for_progress(&fx);
        // A backfill tick of seconds is in flight; the forced checkpoint yields it between two
        // windows and signs over what is leafed, with no window of its own.
        let forced = fx.log.force_checkpoint().expect("forced checkpoint");
        if let Some(head) = &forced {
            assert!(head.size > 0);
            // The yielding tick may have signed a later head of its own since.
            assert!(head.size <= fx.state().signed_size.expect("signed"));
        }
        let ended = tick.join().expect("tick thread").expect("tick");
        assert!(matches!(
            ended.stop,
            maos_tlog::Stop::Interrupted | maos_tlog::Stop::CaughtUp
        ));
    });
    // The interrupted backfill carries on and ends with one receipt and a head at the leaf count.
    while !fx.state().backfill_done {
        fx.log.run_cycle(&|| false).expect("tick");
    }
    let state = fx.state();
    assert_eq!(
        fx.count("SELECT count(*) FROM tlog_receipt WHERE kind = 'backfill'"),
        1
    );
    assert_eq!(state.signed_size, Some(state.leaf_count));
    assert_eq!(state.frontier.root(), fx.independent_root());
}

#[test]
fn a_stop_request_ends_a_backfill_within_one_window() {
    let fx = Fx::new();
    fx.bulk(12_000);
    assert!(running(fx.start(EvidenceMode::Activate)));
    let target = fx.state().backfill_target_id;
    std::thread::scope(|scope| {
        let tick = scope.spawn(|| fx.log.run_cycle(&|| false));
        wait_for_progress(&fx);
        fx.log.request_checkpoint_stop();
        let begun = Instant::now();
        let report = tick.join().expect("tick thread").expect("tick");
        // Twelve windows at 200 ms apart would take over two seconds: the tick ended early.
        assert_eq!(report.stop, maos_tlog::Stop::Interrupted);
        assert!(
            begun.elapsed() < Duration::from_secs(2),
            "{:?}",
            begun.elapsed()
        );
    });
    assert!(fx.state().leafed_through_id < target);
}

/// Used pages less the free list, in bytes: what the byte trigger counted before the evidence store.
fn raw_used_bytes(fx: &Fx) -> u64 {
    let conn = fx.reader();
    let pragma = |name: &str| -> i64 {
        conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get(0))
            .expect("pragma")
    };
    u64::try_from((pragma("page_count") - pragma("freelist_count")) * pragma("page_size"))
        .expect("bytes")
}

#[test]
fn a_small_tail_above_a_large_store_does_not_rotate_and_a_large_tail_still_does() {
    let fx = Fx::new();
    fx.bulk_payload(6000, 64);
    assert!(running(fx.start(EvidenceMode::Activate)));
    while !fx.state().backfill_done {
        fx.log.run_cycle(&|| false).expect("backfill");
    }
    // Seal everything but the newest row: the live file keeps the evidence store (salts, nodes,
    // heads), the ids of the sealed frames and a tail of one row.
    fx.rotate(i64::MAX);
    let counted = maos_tlog::counted_used_bytes(&fx.reader()).expect("counted");
    let raw = raw_used_bytes(&fx);
    assert!(
        raw > counted + 64 * 1024,
        "the store is large ({raw} used, {counted} counted), so a byte trigger that counted it would fire"
    );
    let limit = counted + 16 * 1024;
    assert_eq!(
        fx.log.rotation_due(Some(limit), None, 0).expect("due"),
        None
    );

    // A tail that is itself above the limit still rotates, with the store as large as before.
    fx.bulk_payload(200, 4000);
    assert!(fx
        .log
        .rotation_due(Some(limit), None, 0)
        .expect("due")
        .is_some());
}

/// The entry of the child process of the test below: it does nothing unless that test started it.
/// It activates the evidence store on the log it is given and runs the cycle until it is killed.
#[test]
fn backfill_child() {
    let Ok(db) = std::env::var("CHECKPOINT_CHILD_DB") else {
        return;
    };
    let db = PathBuf::from(db);
    let audit = db.parent().expect("audit dir").to_path_buf();
    let log = TransparencyLogAdapter::open(&db, 7).expect("child log");
    let key = Arc::new(Key {
        pair: ring::signature::Ed25519KeyPair::from_seed_unchecked(&[0x36; 32]).expect("seed"),
        available: AtomicBool::new(true),
        dir: audit,
    });
    log.start_evidence(EvidenceMode::Activate, key, &|| Ok(()))
        .expect("child start");
    loop {
        let _ = log.run_cycle(&|| false);
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_real_kill_during_a_backfill_is_continued_with_the_same_log_id_and_one_receipt() {
    let fx = Fx::new();
    fx.bulk(6000);
    let name = format!(
        "{}::backfill_child",
        module_path!().trim_start_matches("maos_iac::")
    );
    let mut child = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", name.as_str(), "--nocapture", "--test-threads=1"])
        .env("CHECKPOINT_CHILD_DB", &fx.db)
        .spawn()
        .expect("child");
    let begun = Instant::now();
    loop {
        let leafed: i64 = fx
            .reader()
            .query_row("SELECT leafed_through_id FROM tlog_state", [], |r| r.get(0))
            .unwrap_or(0);
        if leafed > 0 {
            break;
        }
        assert!(
            begun.elapsed() < Duration::from_secs(30),
            "the child never leafed a window"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    child.kill().expect("kill");
    child.wait().expect("reaped");

    // The kill came before the first head: the marker is all the signer has, and the store is
    // half built.
    let marker = fx.file();
    assert_eq!(marker.phase, Phase::Bootstrap);
    assert!(fx.state().leafed_through_id < fx.state().backfill_target_id);
    assert_eq!(fx.count("SELECT count(*) FROM tlog_checkpoint"), 0);

    // The restart continues the activation under the recorded id and backfills once.
    match fx.start(EvidenceMode::Activate) {
        EvidenceStart::Running { log_id, .. } => assert_eq!(log_id, marker.log_id),
        other => panic!("{other:?}"),
    }
    while !fx.state().backfill_done {
        fx.log.run_cycle(&|| false).expect("backfill");
    }
    let state = fx.state();
    assert_eq!(state.log_id, marker.log_id);
    assert_eq!(
        fx.count("SELECT count(*) FROM tlog_receipt WHERE kind = 'backfill'"),
        1
    );
    assert_eq!(state.signed_size, Some(state.leaf_count));
    assert_eq!(state.frontier.root(), fx.independent_root());
}
