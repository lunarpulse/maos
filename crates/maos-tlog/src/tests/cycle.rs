use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use rusqlite::Connection;

use crate::proof::mth;
use crate::testkit::{expected_root, Event, FakeSigner, SeqSalts, TestHost, LOG_ID};
use crate::{
    empty_root, mark_backfill_done, note_text, origin_of, ClearColumns, CommittedColumns,
    CycleError, CycleReport, Cycler, ExpiredRange, Gap, GapReason, Hash, Mode, RawRow, RawWindow,
    Stop, Value, ATTEMPTS_PER_TICK, BACKFILL_HEAD_EVERY_WINDOWS, BACKFILL_WINDOW_GAP,
    STEADY_WINDOW_GAP, WINDOW_ROWS,
};

fn run(
    host: &mut TestHost,
    cycler: &mut Cycler,
    salts: &mut SeqSalts,
    signer: &FakeSigner,
) -> Result<CycleReport, CycleError> {
    let clock = host.clock.clone();
    cycler.run(host, signer, &*clock, salts)
}

/// One full run with fresh helpers; returns the report and the helpers' violation counts.
fn run_fresh(host: &mut TestHost, window_rows: usize) -> CycleReport {
    let mut cycler = Cycler::with_window_rows(window_rows);
    let mut salts = SeqSalts::new(0, host);
    let signer = FakeSigner::new(host);
    let report = run(host, &mut cycler, &mut salts, &signer).expect("cycle");
    assert_eq!(
        salts.violations.get(),
        0,
        "a salt was drawn inside the write mutex"
    );
    assert_eq!(signer.violations.get(), 0, "signing broke the lock rule");
    report
}

fn read_starts(host: &TestHost) -> Vec<Duration> {
    host.events
        .iter()
        .filter_map(|e| match e {
            Event::ReadStart(at) => Some(*at),
            Event::WriteEnd(_) => None,
        })
        .collect()
}

/// The end of the window attempt that precedes the read at `start`.
fn end_before(host: &TestHost, start: Duration) -> Duration {
    host.events
        .iter()
        .take_while(|e| **e != Event::ReadStart(start))
        .filter_map(|e| match e {
            Event::WriteEnd(at) => Some(*at),
            Event::ReadStart(_) => None,
        })
        .last()
        .expect("a window ended before this read")
}

fn row(id: i64) -> RawRow {
    let mut frame_id = [0u8; 16];
    frame_id[8..].copy_from_slice(&id.to_be_bytes());
    RawRow::encode(
        id,
        &ClearColumns {
            frame_id: Value::Blob(&frame_id),
            timestamp_ns: Value::Integer(1),
            spirit_pid: Value::Integer(1),
            boot_nonce: Value::Integer(1),
            kind: Value::Integer(1),
            origin: Value::Integer(1),
        },
        &CommittedColumns {
            from_spirit_id: Value::Text(b""),
            to_spirit_id: Value::Text(b""),
            capability_token: Value::Null,
            intent: Value::Text(b"x"),
            correlation_id: Value::Null,
            payload_redacted: Value::Blob(b"{}"),
        },
    )
    .expect("row")
}

// ── constants ───────────────────────────────────────────────────────────────

#[test]
fn production_constants_are_the_committed_figures() {
    assert_eq!(BACKFILL_WINDOW_GAP, Duration::from_millis(200));
    assert_eq!(STEADY_WINDOW_GAP, Duration::from_millis(20));
    assert_eq!(WINDOW_ROWS, 1024);
    assert_eq!(ATTEMPTS_PER_TICK, 3);
    assert_eq!(BACKFILL_HEAD_EVERY_WINDOWS, 100);
    assert_eq!(Cycler::new().window_rows(), 1024);
}

// ── pace ────────────────────────────────────────────────────────────────────

#[test]
fn a_backfill_window_starts_200ms_after_the_previous_one_ended() {
    let mut host = TestHost::active(8, 8);
    // A window that takes half a second: the gap counts from its end, not its start.
    host.read_cost = Duration::from_millis(500);
    host.write_cost = Duration::from_millis(30);
    let report = run_fresh(&mut host, 2);
    assert_eq!((report.mode, report.windows), (Mode::Backfill, 4));
    let starts = read_starts(&host);
    assert_eq!(starts.len(), 4);
    for start in &starts[1..] {
        let waited = *start - end_before(&host, *start);
        assert!(waited >= BACKFILL_WINDOW_GAP, "waited only {waited:?}");
        assert_eq!(
            waited, BACKFILL_WINDOW_GAP,
            "waited longer than the rule asks"
        );
    }
}

#[test]
fn a_discarded_attempt_counts_as_a_window_for_the_backfill_gap() {
    let mut host = TestHost::active(4, 4);
    host.read_cost = Duration::from_millis(40);
    let discards = Rc::new(Cell::new(0));
    let seen = discards.clone();
    host.after_read = Some(Box::new(move |writer: &Connection| {
        if seen.get() < 2 {
            seen.set(seen.get() + 1);
            writer
                .execute(
                    "UPDATE tlog_state SET mutation_epoch = mutation_epoch + 1",
                    [],
                )
                .expect("bump");
        }
    }));
    let report = run_fresh(&mut host, 4);
    assert_eq!((report.discarded, report.windows), (2, 1));
    let starts = read_starts(&host);
    assert_eq!(starts.len(), 3);
    for start in &starts[1..] {
        assert_eq!(*start - end_before(&host, *start), BACKFILL_WINDOW_GAP);
    }
}

#[test]
fn steady_windows_start_20ms_apart_from_start_to_start() {
    let mut host = TestHost::active(6, 0);
    mark_backfill_done(&host.writer).expect("done");
    host.read_cost = Duration::from_millis(5);
    let report = run_fresh(&mut host, 2);
    assert_eq!((report.mode, report.windows), (Mode::Steady, 3));
    let starts = read_starts(&host);
    for pair in starts.windows(2) {
        assert_eq!(pair[1] - pair[0], STEADY_WINDOW_GAP);
    }
}

#[test]
fn a_slow_steady_window_adds_no_wait() {
    let mut host = TestHost::active(6, 0);
    mark_backfill_done(&host.writer).expect("done");
    host.read_cost = Duration::from_millis(50);
    run_fresh(&mut host, 2);
    assert!(host.clock.sleeps.borrow().is_empty());
}

#[test]
fn a_backfill_cycle_waits_the_backfill_gap_between_every_window() {
    let mut host = TestHost::active(6, 6);
    host.read_cost = Duration::from_millis(5);
    run_fresh(&mut host, 2);
    let backfill: Vec<Duration> = host.clock.sleeps.borrow().clone();
    assert_eq!(backfill, vec![BACKFILL_WINDOW_GAP; 2]);
}

#[test]
fn the_gap_does_not_shrink_when_appenders_are_idle_or_busy() {
    let starts_of = |busy: bool| {
        let mut host = TestHost::active(8, 8);
        host.read_cost = Duration::from_millis(10);
        if busy {
            let next = Rc::new(Cell::new(1000));
            host.after_read = Some(Box::new(move |writer: &Connection| {
                writer
                    .execute(
                        "INSERT INTO transparency_log (rowid, frame_id, timestamp_ns, spirit_pid,
                             boot_nonce, kind, intent, payload_redacted, origin)
                         VALUES (?1, randomblob(16), 1, 1, 1, 1, 'x', X'00', 1)",
                        [next.get()],
                    )
                    .expect("append");
                next.set(next.get() + 1);
            }));
        }
        run_fresh(&mut host, 2);
        let origin = read_starts(&host)[0];
        read_starts(&host)
            .into_iter()
            .map(|s| s - origin)
            .collect::<Vec<_>>()
    };
    assert_eq!(starts_of(false), starts_of(true));
}

// ── heads ───────────────────────────────────────────────────────────────────

fn sizes(report: &CycleReport) -> Vec<u64> {
    report.heads.iter().map(|h| h.size).collect()
}

#[test]
fn a_backfill_signs_an_intermediate_head_after_exactly_100_windows_and_at_the_target() {
    let mut host = TestHost::active(250, 250);
    let report = run_fresh(&mut host, 1);
    assert_eq!(report.windows, 250);
    assert_eq!(sizes(&report), vec![100, 200, 250]);
    assert_eq!(host.checkpoint_sizes(), vec![100, 200, 250]);
}

#[test]
fn the_first_head_is_at_the_target_when_that_comes_before_100_windows() {
    let mut host = TestHost::active(30, 30);
    let report = run_fresh(&mut host, 1);
    assert_eq!(sizes(&report), vec![30]);
}

#[test]
fn a_fresh_host_signs_an_empty_head_in_its_first_cycle() {
    let mut host = TestHost::active(0, 0);
    let report = run_fresh(&mut host, 1024);
    assert_eq!((report.windows, sizes(&report)), (0, vec![0]));
    assert_eq!(report.heads[0].root, empty_root());
    let state = host.state();
    assert_eq!(
        (state.signed_size, state.signed_root),
        (Some(0), Some(empty_root()))
    );
}

#[test]
fn a_steady_cycle_signs_one_head_at_its_end_and_none_when_nothing_is_new() {
    let mut host = TestHost::active(150, 0);
    mark_backfill_done(&host.writer).expect("done");
    let mut cycler = Cycler::with_window_rows(1);
    let mut salts = SeqSalts::new(0, &host);
    let signer = FakeSigner::new(&host);
    let first = run(&mut host, &mut cycler, &mut salts, &signer).expect("cycle");
    assert_eq!((first.windows, sizes(&first)), (150, vec![150]));
    let second = run(&mut host, &mut cycler, &mut salts, &signer).expect("cycle");
    assert_eq!((second.windows, second.heads.len()), (0, 0));
    host.insert_row("transparency_log", 151, "late");
    let third = run(&mut host, &mut cycler, &mut salts, &signer).expect("cycle");
    assert_eq!(sizes(&third), vec![151]);
}

#[test]
fn a_stored_head_is_the_note_of_the_frontier_and_the_signer_file_follows_the_commit() {
    let mut host = TestHost::active(5, 5);
    let mut cycler = Cycler::with_window_rows(2);
    let mut salts = SeqSalts::new(0, &host);
    let signer = FakeSigner::new(&host);
    run(&mut host, &mut cycler, &mut salts, &signer).expect("cycle");
    let root = expected_root(&host);
    let note: String = host
        .writer
        .query_row("SELECT note FROM tlog_checkpoint WHERE size = 5", [], |r| {
            r.get(0)
        })
        .expect("note");
    let text = note_text(&origin_of(&LOG_ID), 5, &root);
    assert!(note.starts_with(&format!("{text}\n\u{2014} {} ", origin_of(&LOG_ID))));
    assert_eq!(
        note.lines().count(),
        5,
        "message, blank line, one signature"
    );
    assert_eq!(signer.messages.borrow().as_slice(), [text]);
    assert_eq!(signer.persisted.borrow().as_slice(), [(5, root)]);
    assert_eq!(signer.violations.get(), 0);
    let state = host.state();
    assert_eq!(
        (state.signed_size, state.signed_root),
        (Some(5), Some(root))
    );
}

// ── the sequence ────────────────────────────────────────────────────────────

#[test]
fn expired_ids_1_to_100_and_live_id_101_give_two_leaves_and_size_two() {
    let host = TestHost::dormant();
    host.insert_row("transparency_log", 101, "live");
    host.activate(101);
    let mut host = host;
    host.expired = vec![ExpiredRange {
        first_id: 1,
        last_id: 100,
        manifest_sha256: [0xab; 32],
    }];
    let report = run_fresh(&mut host, 1024);
    assert_eq!(sizes(&report), vec![2], "the head size is the leaf count");
    let state = host.state();
    assert_eq!((state.leaf_count, state.leafed_through_id), (2, 101));
    let gap = Gap::new(0, 100, GapReason::ExpiredBeforeTree, [0xab; 32]).expect("gap");
    let (live, salt) = host.rows_with_salts().remove(0);
    let live_leaf = live.leaf(&live.commitment(&salt.expect("salt")));
    assert_eq!(state.frontier.root(), mth(&[gap.leaf(), live_leaf]));
    let stored: (i64, i64, i64, i64, Vec<u8>) = host
        .writer
        .query_row(
            "SELECT leaf_index, after_id, last_id, reason, evidence FROM tlog_gap",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .expect("gap row");
    assert_eq!(stored, (0, 0, 100, 1, vec![0xab; 32]));
    let note: String = host
        .writer
        .query_row("SELECT note FROM tlog_checkpoint", [], |r| r.get(0))
        .expect("note");
    assert_eq!(note.lines().nth(1), Some("2"));
}

#[test]
fn sealed_rows_and_live_rows_are_one_sequence_by_insertion_id() {
    let mut split = TestHost::dormant();
    split.insert_rows("sealed_log", 1..=5);
    split.insert_rows("transparency_log", 6..=10);
    split.activate(10);
    run_fresh(&mut split, 4);
    let mut whole = TestHost::dormant();
    whole.insert_rows("transparency_log", 1..=10);
    whole.activate(10);
    run_fresh(&mut whole, 1024);
    let (a, b) = (split.state(), whole.state());
    assert_eq!(a.leaf_count, 10);
    assert_eq!(a.frontier.root(), b.frontier.root());
    assert_eq!(a.frontier.root(), expected_root(&split));
}

#[test]
fn an_id_hole_with_no_registry_row_is_an_unexplained_gap_leaf() {
    let mut host = TestHost::dormant();
    for id in [1, 2, 5] {
        host.insert_row("transparency_log", id, "x");
    }
    host.activate(5);
    run_fresh(&mut host, 1024);
    let state = host.state();
    assert_eq!((state.leaf_count, state.leafed_through_id), (4, 5));
    let stored: (i64, i64, i64, i64, Vec<u8>) = host
        .writer
        .query_row(
            "SELECT leaf_index, after_id, last_id, reason, evidence FROM tlog_gap",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .expect("gap row");
    assert_eq!(stored, (2, 2, 4, 2, vec![0; 32]));
}

#[test]
fn a_window_that_breaks_the_sequence_is_refused() {
    let window = |rows: Vec<RawRow>, expired: Vec<ExpiredRange>, last_id| RawWindow {
        rows,
        expired,
        last_id,
    };
    let plan = |after, w: &RawWindow| crate::window::plan(after, w).map(|steps| steps.len());
    // Not above the cursor, descending, overlapping a range, or ending before its last leaf.
    assert!(plan(5, &window(vec![row(5)], vec![], 5)).is_err());
    assert!(plan(0, &window(vec![row(3), row(2)], vec![], 3)).is_err());
    let range = ExpiredRange {
        first_id: 2,
        last_id: 4,
        manifest_sha256: [1; 32],
    };
    assert!(plan(0, &window(vec![row(3)], vec![range], 4)).is_err());
    assert!(plan(0, &window(vec![row(7)], vec![], 6)).is_err());
    // A trailing hole is a gap leaf; contiguous rows are not.
    assert_eq!(
        plan(0, &window(vec![row(1), row(2)], vec![], 2)).ok(),
        Some(2)
    );
    assert_eq!(
        plan(0, &window(vec![row(1), row(2)], vec![], 4)).ok(),
        Some(3)
    );
}

// ── backfill target and resume ──────────────────────────────────────────────

#[test]
fn a_backfill_ends_at_its_target_and_later_rows_wait_for_backfill_done() {
    let mut host = TestHost::active(10, 6);
    let report = run_fresh(&mut host, 4);
    assert_eq!((report.windows, report.stop), (2, Stop::CaughtUp));
    assert_eq!(host.state().leafed_through_id, 6);
    assert_eq!(sizes(&report), vec![6]);
    // The backfill's own receipt marks it done in the transaction that stores it, and the rows
    // above its target were not leafed before that.
    assert!(report.backfill_receipt);
    assert!(host.state().backfill_done);
    let steady = run_fresh(&mut host, 4);
    assert_eq!((steady.mode, steady.windows), (Mode::Steady, 1));
    assert_eq!(host.state().leaf_count, 10);
}

#[test]
fn a_backfill_killed_after_any_window_resumes_at_leafed_through_id_up_to_the_target() {
    let reference = {
        let mut host = TestHost::active(20, 20);
        run_fresh(&mut host, 4);
        host.state().frontier.root()
    };
    for killed_after in 0..=5 {
        let mut host = TestHost::active(20, 20);
        let mut salts = SeqSalts::new(0, &host);
        let signer = FakeSigner::new(&host);
        host.fail_reads_after = Some(killed_after);
        let first = run(
            &mut host,
            &mut Cycler::with_window_rows(4),
            &mut salts,
            &signer,
        );
        assert_eq!(first.is_err(), killed_after < 5);
        let reached = host.state().leafed_through_id;
        assert_eq!(reached, 4 * killed_after as i64);
        // The Host restarts: a new cycler, nothing remembered but the database.
        host.fail_reads_after = None;
        host.reads.clear();
        // Rows appended while it was down are past the target and stay unleafed.
        host.insert_row("transparency_log", 21, "appended while down");
        let resumed = run(
            &mut host,
            &mut Cycler::with_window_rows(4),
            &mut salts,
            &signer,
        )
        .expect("resume");
        if killed_after < 5 {
            assert_eq!(
                host.reads.first().copied(),
                Some(reached),
                "nothing below it is re-read"
            );
        }
        let state = host.state();
        // A backfill that finished before the kill is done: the row appended while down is leafed
        // by the steady cycle that follows. Otherwise the resumed backfill ends at its target.
        let through = if killed_after == 5 { 21 } else { 20 };
        assert_eq!(
            (state.leafed_through_id, state.leaf_count),
            (through, through as u64),
            "{resumed:?}"
        );
        if killed_after < 5 {
            assert_eq!(
                state.frontier.root(),
                reference,
                "killed after {killed_after} windows"
            );
            assert!(resumed.backfill_receipt);
        }
    }
}

#[test]
fn windows_leafed_after_the_last_head_reuse_their_stored_salts() {
    let mut host = TestHost::active(12, 12);
    let signer = FakeSigner::new(&host);
    let mut salts = SeqSalts::new(0, &host);
    host.fail_reads_after = Some(1);
    assert!(run(
        &mut host,
        &mut Cycler::with_window_rows(4),
        &mut salts,
        &signer
    )
    .is_err());
    let snapshot = host.state();
    host.fail_reads_after = None;
    run(
        &mut host,
        &mut Cycler::with_window_rows(4),
        &mut salts,
        &signer,
    )
    .expect("finish");
    let finished = host.state();
    assert_eq!(host.count("tlog_salt"), 12);

    // Rewind the way a resume would: state back to the snapshot, the rows above it removed from
    // the tables that are indexed by position; the salts stay.
    host.writer
        .execute(
            "UPDATE tlog_state SET leafed_through_id = ?1, leaf_count = ?2, frontier = ?3,
                 signed_size = NULL, signed_root = NULL, signed_frontier = NULL",
            rusqlite::params![
                snapshot.leafed_through_id,
                snapshot.leaf_count as i64,
                snapshot.frontier.to_bytes()
            ],
        )
        .expect("rewind");
    host.writer
        .execute_batch("DELETE FROM tlog_checkpoint")
        .expect("heads");
    let mut other = SeqSalts::new(1000, &host);
    run(
        &mut host,
        &mut Cycler::with_window_rows(4),
        &mut other,
        &signer,
    )
    .expect("redo");
    assert_eq!(
        other.next, 1000,
        "a fresh salt was drawn for a row that already had one"
    );
    assert_eq!(host.count("tlog_salt"), 12);
    assert_eq!(host.state().frontier.root(), finished.frontier.root());
}

#[test]
fn a_leafed_row_that_was_scrubbed_keeps_its_leaf_through_its_shredded_commitment() {
    let mut host = TestHost::active(8, 8);
    let signer = FakeSigner::new(&host);
    let mut salts = SeqSalts::new(0, &host);
    run(
        &mut host,
        &mut Cycler::with_window_rows(4),
        &mut salts,
        &signer,
    )
    .expect("cycle");
    let finished = host.state();
    // The scrub: commitment recorded, salt deleted, body rewritten.
    let (scrubbed, salt) = host.rows_with_salts().remove(5);
    let pc: Hash = scrubbed.commitment(&salt.expect("salt"));
    host.writer
        .execute(
            "INSERT INTO tlog_shred (insertion_id, payload_commitment, shredded_at_ns)
             VALUES (6, ?1, 1)",
            [&pc[..]],
        )
        .expect("shred");
    host.writer
        .execute("DELETE FROM tlog_salt WHERE insertion_id = 6", [])
        .expect("salt");
    host.writer
        .execute(
            "UPDATE transparency_log SET payload_redacted = X'7b7d', intent = 'frame.scrubbed',
                 from_spirit_id = '', to_spirit_id = '' WHERE rowid = 6",
            [],
        )
        .expect("rewrite");
    host.writer
        .execute(
            "UPDATE tlog_state SET leafed_through_id = 0, leaf_count = 0, frontier = X'',
                 signed_size = NULL, signed_root = NULL, signed_frontier = NULL",
            [],
        )
        .expect("rewind");
    host.writer
        .execute_batch("DELETE FROM tlog_checkpoint")
        .expect("heads");
    let mut other = SeqSalts::new(1000, &host);
    run(
        &mut host,
        &mut Cycler::with_window_rows(4),
        &mut other,
        &signer,
    )
    .expect("redo");
    assert_eq!(other.next, 1000);
    assert_eq!(host.count("tlog_salt"), 7);
    assert_eq!(host.state().frontier.root(), finished.frontier.root());
}

#[test]
fn a_window_blocked_by_a_tlog_op_stops_later_windows_and_heads_not_earlier_ones() {
    let mut host = TestHost::active(12, 12);
    host.writer
        .execute(
            "INSERT INTO tlog_op (op_id, kind, seq, first_id, last_id, phase)
             VALUES (1, 'scrub', 1, 6, 7, 'shredded')",
            [],
        )
        .expect("op");
    let mut cycler = Cycler::with_window_rows(4);
    let mut salts = SeqSalts::new(0, &host);
    let signer = FakeSigner::new(&host);
    let report = run(&mut host, &mut cycler, &mut salts, &signer).expect("cycle");
    assert_eq!(
        (report.stop, report.windows, report.discarded),
        (Stop::Stalled, 1, 0)
    );
    assert_eq!(
        host.state().leafed_through_id,
        4,
        "ids 1 to 4 are before the operation"
    );
    assert_eq!(
        sizes(&report),
        vec![4],
        "a head up to the stall, none beyond"
    );
    // The operation finishes: the stalled window and everything after it follow.
    host.writer
        .execute("DELETE FROM tlog_op", [])
        .expect("op done");
    let report = run(&mut host, &mut cycler, &mut salts, &signer).expect("cycle");
    assert_eq!((report.stop, sizes(&report)), (Stop::CaughtUp, vec![12]));
    assert_eq!(host.checkpoint_sizes(), vec![4, 12]);
}

// ── discard and redo ────────────────────────────────────────────────────────

#[test]
fn rows_changing_between_read_and_write_are_discarded_and_read_again() {
    let mut host = TestHost::active(4, 4);
    let fired = Rc::new(Cell::new(false));
    let once = fired.clone();
    host.after_read = Some(Box::new(move |writer: &Connection| {
        if !once.replace(true) {
            // A scrub's two effects: the row's body and the epoch.
            writer
                .execute(
                    "UPDATE transparency_log SET payload_redacted = X'ff' WHERE rowid = 2",
                    [],
                )
                .expect("rewrite");
            writer
                .execute(
                    "UPDATE tlog_state SET mutation_epoch = mutation_epoch + 1",
                    [],
                )
                .expect("epoch");
        }
    }));
    let report = run_fresh(&mut host, 4);
    assert_eq!((report.discarded, report.windows), (1, 1));
    // The leaves are those of the rows as they are now, under the salts of the second attempt:
    // the first attempt's four salts were never stored.
    assert_eq!(host.state().frontier.root(), expected_root(&host));
    let first_salt: Vec<u8> = host
        .writer
        .query_row(
            "SELECT salt FROM tlog_salt WHERE insertion_id = 1",
            [],
            |r| r.get(0),
        )
        .expect("salt");
    assert_eq!(first_salt[..8], 4u64.to_be_bytes());
}

#[test]
fn a_registry_change_between_read_and_write_discards_the_window() {
    let mut host = TestHost::active(4, 4);
    let fired = Rc::new(Cell::new(false));
    let once = fired.clone();
    host.after_read = Some(Box::new(move |writer: &Connection| {
        if !once.replace(true) {
            writer
                .execute(
                    "UPDATE tlog_state SET registry_generation = registry_generation + 1",
                    [],
                )
                .expect("generation");
        }
    }));
    let report = run_fresh(&mut host, 4);
    assert_eq!((report.discarded, report.windows), (1, 1));
    assert_eq!(host.state().registry_generation, 1);
}

#[test]
fn three_discarded_attempts_end_the_tick_and_install_nothing() {
    let mut host = TestHost::active(4, 4);
    host.after_read = Some(Box::new(|writer: &Connection| {
        writer
            .execute(
                "UPDATE tlog_state SET mutation_epoch = mutation_epoch + 1",
                [],
            )
            .expect("epoch");
    }));
    let report = run_fresh(&mut host, 4);
    assert_eq!(
        (report.discarded, report.windows, report.stop),
        (ATTEMPTS_PER_TICK, 0, Stop::AttemptsExhausted)
    );
    assert_eq!(
        (host.count("tlog_salt"), host.count("tlog_checkpoint")),
        (0, 0)
    );
    assert_eq!(host.state().leaf_count, 0);
}

// ── dormancy and lock discipline ────────────────────────────────────────────

#[test]
fn a_dormant_database_gets_no_tables_from_the_cycle() {
    let mut host = TestHost::dormant();
    host.insert_rows("transparency_log", 1..=3);
    let mut cycler = Cycler::new();
    let mut salts = SeqSalts::new(0, &host);
    let signer = FakeSigner::new(&host);
    let outcome = run(&mut host, &mut cycler, &mut salts, &signer);
    assert!(matches!(outcome, Err(CycleError::StateAbsent)));
    let tlog_tables: i64 = host
        .writer
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name LIKE 'tlog%'",
            [],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(tlog_tables, 0);
    assert!(signer.messages.borrow().is_empty());
}

/// A signer that moves the signed head of the store while it signs, as a second runner would.
struct MovingSigner(std::path::PathBuf);

impl crate::Signer for MovingSigner {
    fn sign(
        &self,
        purpose: crate::Purpose<'_>,
        _message: &[u8],
    ) -> Result<Vec<crate::KeySignature>, String> {
        // The backfill receipt of the cycle is signed first; only the head is moved under.
        if !matches!(purpose, crate::Purpose::Note { .. }) {
            return Ok(vec![crate::KeySignature {
                public_key: [1; 32],
                signature: [2; 64],
            }]);
        }
        Connection::open(&self.0)
            .and_then(|conn| {
                conn.execute(
                    "UPDATE tlog_state SET signed_size = 1, signed_root = zeroblob(32)",
                    [],
                )
            })
            .map_err(|e| e.to_string())?;
        Ok(vec![crate::KeySignature {
            public_key: [1; 32],
            signature: [2; 64],
        }])
    }

    fn persist_state(&self, _head: &crate::SignedHead<'_>) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn a_head_signed_while_the_store_moved_is_not_stored() {
    let mut host = TestHost::active(4, 4);
    let signer = MovingSigner(host.path());
    let clock = host.clock.clone();
    let mut salts = SeqSalts::new(0, &host);
    let outcome = Cycler::with_window_rows(4).run(&mut host, &signer, &*clock, &mut salts);
    assert!(
        matches!(outcome, Err(CycleError::Continuity(_))),
        "{outcome:?}"
    );
    assert_eq!(host.count("tlog_checkpoint"), 0);
}

// ── review fixes: stop, continuity, snapshot order, stop values ─────────────

#[test]
fn a_stop_callback_ends_a_backfill_between_windows_and_the_head_covers_what_was_leafed() {
    let mut host = TestHost::active(20, 20);
    let calls = Cell::new(0);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() > 3
    };
    let mut cycler = Cycler::with_window_rows(2);
    let mut salts = SeqSalts::new(0, &host);
    let signer = FakeSigner::new(&host);
    let clock = host.clock.clone();
    let report = cycler
        .run_until(&mut host, &signer, &*clock, &mut salts, &stop)
        .expect("cycle");
    assert_eq!((report.stop, report.windows), (Stop::Interrupted, 3));
    assert_eq!(
        sizes(&report),
        vec![6],
        "a head up to the last installed window"
    );
    // The next tick carries on from there.
    let report = run(&mut host, &mut cycler, &mut salts, &signer).expect("cycle");
    assert_eq!((report.stop, host.state().leaf_count), (Stop::CaughtUp, 20));
    // A stop before any window signs no empty head.
    let mut fresh = TestHost::active(20, 20);
    let mut salts = SeqSalts::new(0, &fresh);
    let signer = FakeSigner::new(&fresh);
    let clock = fresh.clock.clone();
    let report = Cycler::with_window_rows(2)
        .run_until(&mut fresh, &signer, &*clock, &mut salts, &|| true)
        .expect("cycle");
    assert_eq!((report.stop, report.heads.len()), (Stop::Interrupted, 0));
}

#[test]
fn a_leaf_count_below_the_signed_size_or_another_root_at_the_same_size_is_refused() {
    let setup = || {
        let mut host = TestHost::active(6, 6);
        run_fresh(&mut host, 6);
        host
    };
    let publish = |host: &mut TestHost| {
        let signer = FakeSigner::new(host);
        let clock = host.clock.clone();
        let outcome = Cycler::new().publish_head(host, &signer, &*clock);
        let signed = signer.messages.borrow().len();
        (outcome, signed)
    };
    // Equal size, equal root: the idempotent re-sign signs nothing new.
    let mut host = setup();
    assert!(matches!(publish(&mut host), (Ok(None), 0)));
    // A restored or rewound store below the signed size.
    let mut host = setup();
    host.writer
        .execute(
            "UPDATE tlog_state SET signed_size = 9, signed_frontier = zeroblob(64)",
            [],
        )
        .expect("tamper");
    assert!(matches!(
        publish(&mut host),
        (Err(CycleError::Continuity(_)), 0)
    ));
    // The signed size reached again under another root: a fork.
    let mut host = setup();
    host.writer
        .execute("UPDATE tlog_state SET signed_root = zeroblob(32)", [])
        .expect("tamper");
    assert!(matches!(
        publish(&mut host),
        (Err(CycleError::Continuity(_)), 0)
    ));
    // The frontier at the signed size is exposed for the signer-state comparison.
    let host = setup();
    let state = host.state();
    assert_eq!(
        state.signed_frontier.map(|f| f.root()),
        state.signed_root,
        "signed_frontier reproduces signed_root"
    );
}

#[test]
fn a_failed_signer_state_write_after_the_commit_names_the_stored_head() {
    struct Failing(FakeSigner);
    impl crate::Signer for Failing {
        fn sign(
            &self,
            purpose: crate::Purpose<'_>,
            message: &[u8],
        ) -> Result<Vec<crate::KeySignature>, String> {
            self.0.sign(purpose, message)
        }
        fn persist_state(&self, _head: &crate::SignedHead<'_>) -> Result<(), String> {
            Err("disk full".into())
        }
    }
    let mut host = TestHost::active(3, 3);
    let signer = Failing(FakeSigner::new(&host));
    let mut salts = SeqSalts::new(0, &host);
    let clock = host.clock.clone();
    let outcome = Cycler::with_window_rows(3).run(&mut host, &signer, &*clock, &mut salts);
    match outcome {
        Err(CycleError::SignerStatePending { head, message }) => {
            assert_eq!((head.size, message.as_str()), (3, "disk full"));
            assert_eq!(host.state().signed_size, Some(3), "the head is stored");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_empty_read_below_the_target_signs_no_head_and_is_not_caught_up() {
    let mut host = TestHost::active(0, 5);
    let report = run_fresh(&mut host, 4);
    assert_eq!((report.stop, report.heads.len()), (Stop::Empty, 0));
    assert_eq!(
        host.count("tlog_checkpoint"),
        0,
        "no size-0 head under a target of 5"
    );
}

#[test]
fn a_steady_tick_that_gave_up_signs_no_head() {
    let mut host = TestHost::active(4, 0);
    mark_backfill_done(&host.writer).expect("done");
    host.after_read = Some(Box::new(|writer: &Connection| {
        writer
            .execute(
                "UPDATE tlog_state SET mutation_epoch = mutation_epoch + 1",
                [],
            )
            .expect("epoch");
    }));
    let report = run_fresh(&mut host, 4);
    assert_eq!(
        (report.stop, report.heads.len()),
        (Stop::AttemptsExhausted, 0)
    );
}

#[test]
fn counters_are_read_before_the_rows_so_a_scrub_in_between_discards_the_window() {
    // The hook plays a scrub that commits after the rows were read. The cycle's own counter
    // read happened earlier, so the commit guard sees the bump.
    let mut host = TestHost::active(4, 4);
    let fired = Rc::new(Cell::new(false));
    let once = fired.clone();
    host.after_read = Some(Box::new(move |writer: &Connection| {
        if !once.replace(true) {
            crate::bump_mutation_epoch(writer).expect("bump");
        }
    }));
    let report = run_fresh(&mut host, 4);
    assert_eq!((report.discarded, report.windows), (1, 1));
}

#[test]
fn a_steady_cycle_reads_again_before_it_commits_an_unexplained_gap() {
    // Ids 1, 2 and 4 are visible at the first read, id 3 appears before the second (a rotation
    // moving it between the registry and the live log).
    let mut host = TestHost::dormant();
    for id in [1, 2, 4] {
        host.insert_row("transparency_log", id, "x");
    }
    host.activate(0);
    mark_backfill_done(&host.writer).expect("done");
    let fired = Rc::new(Cell::new(false));
    let once = fired.clone();
    host.after_read = Some(Box::new(move |writer: &Connection| {
        if !once.replace(true) {
            writer
                .execute(
                    "INSERT INTO sealed_log (rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce,
                         kind, intent, payload_redacted, origin)
                     VALUES (3, randomblob(16), 1, 1, 1, 1, 'x', X'00', 1)",
                    [],
                )
                .expect("move");
        }
    }));
    run_fresh(&mut host, 1024);
    let state = host.state();
    assert_eq!(
        (state.leaf_count, host.count("tlog_gap")),
        (4, 0),
        "no gap leaf was committed"
    );
    // A hole that is still there at the second read is committed (and a backfill does not
    // re-read: it has already read what it will read).
    let mut host = TestHost::dormant();
    for id in [1, 2, 4] {
        host.insert_row("transparency_log", id, "x");
    }
    host.activate(0);
    mark_backfill_done(&host.writer).expect("done");
    run_fresh(&mut host, 1024);
    assert_eq!(host.count("tlog_gap"), 1);
    assert_eq!(host.reads.len(), 2, "the hole was read twice");
}

#[test]
fn an_operation_row_without_ids_cannot_be_stored() {
    let host = TestHost::active(1, 1);
    let outcome = host.writer.execute(
        "INSERT INTO tlog_op (op_id, kind, seq, first_id, last_id, phase)
         VALUES (1, 'scrub', 1, NULL, NULL, 'shredded')",
        [],
    );
    assert!(
        outcome.is_err(),
        "a NULL id range would never block a window"
    );
}

#[test]
fn a_moved_store_is_discarded_before_a_blocking_operation_is_reported() {
    // The hook moves the store and plants an operation over the window in the same breath. The
    // first attempt sees a moved store and is discarded; only the redo reports the stall.
    let mut host = TestHost::active(4, 4);
    let fired = Rc::new(Cell::new(false));
    let once = fired.clone();
    host.after_read = Some(Box::new(move |writer: &Connection| {
        if !once.replace(true) {
            crate::bump_mutation_epoch(writer).expect("bump");
            writer
                .execute(
                    "INSERT INTO tlog_op (op_id, kind, seq, first_id, last_id, phase)
                     VALUES (1, 'scrub', 1, 1, 4, 'shredded')",
                    [],
                )
                .expect("op");
        }
    }));
    let report = run_fresh(&mut host, 4);
    assert_eq!((report.discarded, report.stop), (1, Stop::Stalled));
}
