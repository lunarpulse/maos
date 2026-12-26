//! The state machine: what stops an expiry, what a kill at each step leaves, and what the holds do.

use super::*;
use maos_tlog::op::{insert_op, pending_ops, NewOp, Phase};

const STEPS: [Step; 8] = [
    Step::AfterPrepared,
    Step::BeforeAuthorising,
    Step::InsideAuthorising,
    Step::AfterReceipted,
    Step::AfterUnlinkingState,
    Step::BetweenUnlinks,
    Step::AfterUnlinks,
    Step::AfterDone,
];

pub(super) fn nothing_was_touched(fx: &Fx) {
    assert!(fx.segment_file_exists(1), "the segment file stays");
    assert!(fx.source_manifest(1).exists(), "the manifest stays");
    assert!(!fx.archive(1).exists(), "no archived copy is left");
    if fx.count("SELECT count(*) FROM sqlite_master WHERE name = 'tlog_expired'") == 1 {
        assert_eq!(fx.count("SELECT count(*) FROM tlog_expired"), 0);
    }
    assert_eq!(fx.journal_rows(), 0);
    assert_eq!(
        fx.count("SELECT count(*) FROM transparency_log_segments WHERE expired_at_ns IS NOT NULL"),
        0
    );
}

/// What a finished expiry of segment 1 leaves, whichever way it got there.
pub(super) fn assert_expired(fx: &Fx) {
    assert!(!fx.segment_file_exists(1));
    assert!(!fx.source_manifest(1).exists());
    assert_eq!(fx.state_of(1).as_deref(), Some("done"));
    assert_eq!(
        fx.journal_rows(),
        1,
        "exactly one audit.segment.expired row"
    );
    assert_eq!(
        fx.count("SELECT count(*) FROM transparency_log_segments WHERE seq = 1 AND expired_at_ns IS NOT NULL"),
        1
    );
    assert_eq!(
        fx.count("SELECT count(*) FROM transparency_log_sealed_ids WHERE segment_seq = 1"),
        0
    );
    assert_eq!(
        fx.count("SELECT count(*) FROM tlog_salt WHERE insertion_id BETWEEN 1 AND 10"),
        0
    );
    let line: Vec<u8> = fx
        .reader()
        .query_row("SELECT receipt FROM tlog_expired WHERE seq = 1", [], |r| {
            r.get(0)
        })
        .expect("receipt");
    let line = String::from_utf8(line).expect("text");
    let body = maos_tlog::receipt::body_of_line(&line).expect("body");
    let signed = body
        .lines()
        .find_map(|l| l.strip_prefix("manifest_sha256="))
        .expect("manifest digest");
    assert_eq!(
        sha256_hex(&std::fs::read(fx.archive(1)).expect("the archived manifest")),
        signed
    );
}

#[test]
fn a_dormant_host_expires_as_before_and_creates_no_tree_table() {
    let fx = Fx::dormant();
    fx.plain(10);
    fx.rotate(10);
    fx.plain(2);
    assert_eq!(fx.expire().expect("expiry"), vec![1]);
    assert!(!fx.segment_file_exists(1));
    assert!(!fx.source_manifest(1).exists());
    assert_eq!(fx.journal_rows(), 1);
    assert_eq!(
        fx.count("SELECT count(*) FROM transparency_log_sealed_ids"),
        0
    );
    assert_eq!(
        fx.count("SELECT count(*) FROM sqlite_master WHERE name LIKE 'tlog\\_%' ESCAPE '\\'"),
        0,
        "no tree table on a dormant Host"
    );
    assert!(
        !fx.segments_dir().join("expired").exists(),
        "a dormant Host archives nothing"
    );
}

#[test]
fn a_synchronous_pragma_below_full_refuses_and_touches_nothing_on_both_paths() {
    for active in [false, true] {
        let fx = if active { small() } else { Fx::dormant() };
        if !active {
            fx.plain(10);
            fx.rotate(10);
        }
        fx.log
            .inner
            .lock()
            .conn
            .execute_batch("PRAGMA synchronous = NORMAL")
            .expect("pragma");
        match fx.expire() {
            Err(RotationError::Retention { code, .. }) => assert_eq!(code, "retention_durability"),
            other => panic!("expected retention_durability, got {other:?}"),
        }
        nothing_was_touched(&fx);
        fx.log
            .inner
            .lock()
            .conn
            .execute_batch("PRAGMA synchronous = FULL")
            .expect("pragma");
        assert_eq!(fx.expire().expect("at FULL the expiry proceeds"), vec![1]);
    }
}

#[test]
fn a_segment_waits_for_a_covering_head_the_backfill_the_key_and_a_continuous_tree() {
    // No covering head: the rows are not leafed at all.
    let fx = Fx::active();
    fx.plain(10);
    fx.rotate(10);
    assert_eq!(fx.report().skipped, vec![(1, ExpirySkip::NoCoveringHead)]);
    nothing_was_touched(&fx);

    // Leafed, but no signed head is left to cover the segment.
    let fx = Fx::active();
    fx.plain(10);
    fx.cycle();
    fx.rotate(10);
    fx.log
        .inner
        .lock()
        .conn
        .execute("DELETE FROM tlog_checkpoint", [])
        .expect("drop heads");
    assert_eq!(fx.report().skipped, vec![(1, ExpirySkip::NoCoveringHead)]);
    nothing_was_touched(&fx);

    // The backfill is not done (E36-REQ-122).
    let fx = Fx::active();
    fx.plain(10);
    fx.cycle();
    fx.rotate(10);
    fx.log
        .inner
        .lock()
        .conn
        .execute("UPDATE tlog_state SET backfill_done = 0", [])
        .expect("state");
    assert_eq!(
        fx.report().skipped,
        vec![(1, ExpirySkip::BackfillIncomplete)]
    );
    nothing_was_touched(&fx);

    // No evidence key is installed: `retention_key_missing`.
    let fx = Fx::dormant();
    fx.activate();
    fx.plain(10);
    fx.cycle();
    fx.rotate(10);
    let report = fx.report();
    assert_eq!(report.skipped, vec![(1, ExpirySkip::KeyMissing)]);
    assert_eq!(report.skipped[0].1.code(), Some("retention_key_missing"));
    nothing_was_touched(&fx);

    // A continuity break: the same count under another root than the last head signed.
    let fx = Fx::active();
    fx.plain(10);
    fx.cycle();
    fx.rotate(10);
    fx.log
        .inner
        .lock()
        .conn
        .execute("UPDATE tlog_state SET signed_root = zeroblob(32)", [])
        .expect("state");
    assert_eq!(fx.report().skipped, vec![(1, ExpirySkip::ContinuityBroken)]);
    nothing_was_touched(&fx);
}

#[test]
fn a_key_that_fails_inside_the_authorising_transaction_leaves_the_segment_whole() {
    let fx = small();
    fx.signer.available.store(false, Ordering::SeqCst);
    let report = fx.report();
    assert_eq!(report.skipped, vec![(1, ExpirySkip::KeyMissing)]);
    nothing_was_touched(&fx);
    fx.signer.available.store(true, Ordering::SeqCst);
    assert_eq!(fx.expire().expect("with the key back"), vec![1]);
    assert_expired(&fx);
}

#[test]
fn a_kill_at_every_step_resumes_without_a_broken_range_and_one_journal_row() {
    for step in STEPS {
        let fx = small();
        let hook = HookGuard::stop_at(step);
        assert!(fx.expire().is_err(), "the pass stops at {step:?}");
        drop(hook);
        fx.assert_range_unbroken(1);
        let state = fx.state_of(1);
        // The authorising transaction is the one durable authorisation.
        let authorised = matches!(state.as_deref(), Some("receipted" | "unlinking" | "done"));
        assert_eq!(
            authorised,
            !matches!(
                step,
                Step::AfterPrepared | Step::BeforeAuthorising | Step::InsideAuthorising
            ),
            "state {state:?} after {step:?}"
        );
        if !authorised {
            assert!(
                fx.segment_file_exists(1),
                "nothing was unlinked before the receipt: {step:?}"
            );
            assert_eq!(fx.journal_rows(), 0);
        }
        let fx = fx.restart();
        let expired = fx.expire().expect("recovery finishes the expiry");
        assert_eq!(
            expired,
            if step == Step::AfterDone {
                vec![]
            } else {
                vec![1]
            },
            "{step:?}"
        );
        assert_expired(&fx);
        fx.assert_range_unbroken(1);
        // A second pass has nothing to do.
        assert!(fx.expire().expect("again").is_empty());
        assert_eq!(fx.journal_rows(), 1);
    }
}

#[test]
fn the_registry_the_sealed_ids_and_the_files_agree_before_and_after_the_done_transaction() {
    let fx = small();
    fx.plain(11);
    fx.rotate(21);
    let ids_before =
        fx.count("SELECT count(*) FROM transparency_log_sealed_ids WHERE segment_seq = 1");
    assert_eq!(ids_before, 10);
    let hook = HookGuard::stop_at(Step::AfterUnlinks);
    assert!(fx.expire().is_err());
    drop(hook);
    // The files are gone, the transaction has not run: registry and ids still say "retained".
    assert!(!fx.segment_file_exists(1));
    assert_eq!(
        fx.count("SELECT count(*) FROM transparency_log_segments WHERE seq = 1 AND expired_at_ns IS NULL"),
        1
    );
    assert_eq!(
        fx.count("SELECT count(*) FROM transparency_log_sealed_ids WHERE segment_seq = 1"),
        10
    );
    let fx = fx.restart();
    fx.log.expire_segments(KEEP, NOW).expect("finish");
    assert_eq!(
        fx.count("SELECT count(*) FROM transparency_log_sealed_ids WHERE segment_seq = 1"),
        0
    );
    assert_eq!(
        fx.count("SELECT count(*) FROM transparency_log_sealed_ids WHERE segment_seq = 2"),
        11,
        "another segment's ids stay"
    );
    assert!(fx.segment_file_exists(2));
}

#[test]
fn a_hold_placed_before_the_authorising_transaction_stops_the_expiry_and_one_after_it_does_not() {
    for global in [false, true] {
        // Before: the segment names a principal nobody held when the pass began.
        let fx = Fx::active_with(global);
        fx.put(10, |n| n == 5);
        fx.cycle();
        fx.plain(5);
        fx.rotate(10);
        fx.cycle();
        let hook = HookGuard::on(|log, step| {
            if step == Step::BeforeAuthorising {
                log.place_legal_hold(PRINCIPAL, "litigation", None, 1)
                    .expect("hold");
            }
            false
        });
        let report = fx.report();
        drop(hook);
        assert_eq!(
            report.skipped,
            vec![(1, ExpirySkip::Held)],
            "global store: {global}"
        );
        assert!(report.expired.is_empty());
        nothing_was_touched(&fx);
        // The hold is released: the same segment expires.
        assert!(fx.log.release_legal_hold(PRINCIPAL).expect("release"));
        assert_eq!(fx.expire().expect("expiry"), vec![1]);

        // After: a hold placed once the receipt is committed does not stop recovery.
        let fx = Fx::active_with(global);
        fx.put(10, |n| n == 5);
        fx.cycle();
        fx.plain(5);
        fx.rotate(10);
        fx.cycle();
        let hook = HookGuard::on(|log, step| {
            if step == Step::AfterReceipted {
                log.place_legal_hold(PRINCIPAL, "litigation", None, 1)
                    .expect("hold");
            }
            false
        });
        assert_eq!(
            fx.expire().expect("expiry"),
            vec![1],
            "global store: {global}"
        );
        drop(hook);
        assert!(!fx.segment_file_exists(1));
        assert_eq!(fx.state_of(1).as_deref(), Some("done"));
    }
}

#[test]
fn a_hold_acquired_while_an_expiry_is_pending_does_not_stop_its_recovery() {
    let fx = Fx::active();
    fx.put(10, |n| n == 5);
    fx.cycle();
    fx.plain(5);
    fx.rotate(10);
    fx.cycle();
    let hook = HookGuard::stop_at(Step::AfterReceipted);
    assert!(fx.expire().is_err());
    drop(hook);
    fx.log
        .place_legal_hold(PRINCIPAL, "litigation", None, 1)
        .expect("hold");
    let fx = fx.restart();
    assert_eq!(fx.expire().expect("recovery"), vec![1]);
    assert_eq!(fx.state_of(1).as_deref(), Some("done"));
}

#[test]
fn a_hold_cannot_be_placed_from_another_connection_while_the_authorising_transaction_is_open() {
    for global in [false, true] {
        let fx = Fx::active_with(global);
        fx.plain(10);
        fx.cycle();
        fx.rotate(10);
        fx.plain(2);
        fx.cycle();
        let holds_file = fx.global.clone().unwrap_or_else(|| fx.db.clone());
        let busy = std::rc::Rc::new(std::cell::Cell::new(None));
        let seen = busy.clone();
        let hook = HookGuard::on(move |_, step| {
            if step == Step::InsideAuthorising {
                // A writable open that does not switch the journal mode, which would wait on the held lock.
                let other = open_log_connection(&holds_file, LogRole::Segment).expect("open");
                other
                    .busy_timeout(std::time::Duration::ZERO)
                    .expect("timeout");
                let outcome = other.execute(
                    "INSERT OR REPLACE INTO legal_holds (principal_id, reason, case_ref, requested_at_ns)
                     VALUES ('p', 'r', NULL, 1)",
                    [],
                );
                seen.set(Some(matches!(
                    outcome,
                    Err(rusqlite::Error::SqliteFailure(e, _))
                        if e.code == rusqlite::ErrorCode::DatabaseBusy
                )));
            }
            false
        });
        assert_eq!(fx.expire().expect("expiry"), vec![1]);
        drop(hook);
        assert_eq!(busy.get(), Some(true), "global store: {global}");
    }
}

#[test]
fn holds_that_cannot_be_read_expire_nothing() {
    let fx = small();
    let other = open_log_connection(&fx.db, LogRole::Live).expect("open");
    other
        .execute_batch("ALTER TABLE legal_holds RENAME TO legal_holds_gone")
        .expect("rename");
    assert!(fx.expire().is_err());
    nothing_was_touched(&fx);
}

#[test]
fn a_sealed_scrub_in_any_phase_keeps_its_segment_and_the_expiry_resumes_after_it() {
    for phase in [
        Phase::Shredded,
        Phase::Staged,
        Phase::ManifestStaged,
        Phase::Renamed,
    ] {
        let fx = small();
        let op = {
            let inner = fx.log.inner.lock();
            insert_op(
                &inner.conn,
                &NewOp {
                    seq: 1,
                    first_id: 1,
                    last_id: 1024,
                    intent_id: None,
                    replacements: b"{}",
                    staged_names: "{}",
                    started_ns: 1,
                },
            )
            .expect("op")
        };
        {
            let inner = fx.log.inner.lock();
            maos_tlog::op::set_phase(&inner.conn, op, phase, None, None).expect("phase");
        }
        assert_eq!(
            pending_ops(&fx.log.inner.lock().conn).expect("ops").len(),
            1
        );
        assert_eq!(
            fx.report().skipped,
            vec![(1, ExpirySkip::ScrubPending)],
            "{phase:?}"
        );
        nothing_was_touched(&fx);
        {
            let inner = fx.log.inner.lock();
            assert!(maos_tlog::op::delete_op(&inner.conn, op).expect("delete"));
        }
        assert_eq!(fx.expire().expect("expiry"), vec![1]);
    }
}

#[test]
fn a_dormant_host_with_a_tree_free_log_finds_the_same_files_after_a_refused_expiry() {
    // A hold on a principal the segment names keeps it, on the dormant path as before.
    let fx = Fx::dormant();
    fx.put(10, |n| n == 3);
    fx.rotate(10);
    fx.plain(2);
    fx.log
        .place_legal_hold(PRINCIPAL, "litigation", None, 1)
        .expect("hold");
    assert!(fx.expire().expect("a pass").is_empty());
    assert!(fx.segment_file_exists(1));
    assert!(fx.source_manifest(1).exists());
    assert_eq!(fx.journal_rows(), 0);
}

/// Review of 36.5 (finding 5): a library call under the floor authorises nothing, not even a row
/// a kill left `prepared`: the row is undone and no receipt names a keep under the floor.
///
/// PLANTED RED: run the unfinished rows with the caller's threshold before the floor check (the
/// old order): the `prepared` row becomes `receipted` and the first assertion fails.
#[test]
fn a_call_under_the_floor_undoes_a_prepared_row_and_authorises_nothing() {
    let fx = small();
    let hook = HookGuard::stop_at(Step::AfterPrepared);
    assert!(fx.expire().is_err(), "the pass is killed after `prepared`");
    drop(hook);
    assert_eq!(fx.state_of(1).as_deref(), Some("prepared"));
    let fx = fx.restart();
    match fx.log.expire_segments(KEEP_FLOOR_DAYS - 1, NOW) {
        Err(RotationError::KeepBelowFloor(refused)) => assert_eq!(refused, KEEP_FLOOR_DAYS - 1),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        fx.state_of(1),
        None,
        "the prepared row is undone, not authorised"
    );
    assert!(fx.segment_file_exists(1) && fx.source_manifest(1).exists());
    assert_eq!(fx.journal_rows(), 0);
    // At the floor the segment expires as before.
    assert_eq!(fx.expire().expect("expiry"), vec![1]);
}
