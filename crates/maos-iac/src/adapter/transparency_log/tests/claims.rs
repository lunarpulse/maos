//! Story 43.4: the append-once row of a task and the claim that makes it once, through the real adapter over real files.
//! Every claim is read back from the database, never from what the call reported.

use super::*;

const TASK: &str = "01TASKAAAAAAAAAAAAAAAAAAAA";

fn append(
    log: &TransparencyLogAdapter,
    task: &str,
    kind: TaskEventKind,
) -> Result<TaskAppend, TaskLogError> {
    let intent = format!("task.{task}:{}", kind.as_str());
    let correlation = format!("maos.task/{task}");
    log.append_task_event(&TaskEvent {
        task_id: task,
        kind,
        spirit_pid: 7,
        intent: &intent,
        correlation_id: &correlation,
        payload: br#"{"task_id":"x"}"#,
        claimed: true,
    })
}

/// Live rows whose intent starts `task.<task>:`.
fn rows_of(fx: &Fx, task: &str) -> i64 {
    let inner = fx.log.inner.lock();
    inner
        .conn
        .query_row(
            "SELECT COUNT(*) FROM transparency_log WHERE intent LIKE ?1",
            [format!("task.{task}:%")],
            |row| row.get(0),
        )
        .expect("count rows")
}

fn claims_of(fx: &Fx, task: &str) -> i64 {
    let inner = fx.log.inner.lock();
    inner
        .conn
        .query_row(
            "SELECT COUNT(*) FROM transparency_log_task_events WHERE task_id = ?1",
            [task],
            |row| row.get(0),
        )
        .expect("count claims")
}

fn store_bytes(fx: &Fx) -> i64 {
    let inner = fx.log.inner.lock();
    inner
        .conn
        .query_row(
            "SELECT store_bytes FROM tlog_state WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .expect("the counter")
}

/// R5 (once): a second call returns the first call's frame id and inserts neither a row nor a claim.
#[test]
fn a_second_append_returns_the_original_frame_id_and_inserts_nothing() {
    let fx = Fx::dormant();
    let first = append(&fx.log, TASK, TaskEventKind::Accepted).expect("first");
    let TaskAppend::Written(id) = first else {
        panic!("the first call writes: {first:?}");
    };
    assert_eq!(id, task_event_frame_id(TASK, TaskEventKind::Accepted));
    let second = append(&fx.log, TASK, TaskEventKind::Accepted).expect("second");
    assert_eq!(second, TaskAppend::AlreadyExists(id));
    assert_eq!(rows_of(&fx, TASK), 1);
    assert_eq!(claims_of(&fx, TASK), 1);
    assert_eq!(
        fx.log
            .task_claim(TASK, TaskEventKind::Accepted)
            .expect("claim"),
        Some(id)
    );
}

/// The frame id depends on the task and the kind, so the log's own primary key refuses a second row.
#[test]
fn the_frame_id_is_a_function_of_the_task_and_the_kind() {
    let accepted = task_event_frame_id(TASK, TaskEventKind::Accepted);
    assert_eq!(accepted, task_event_frame_id(TASK, TaskEventKind::Accepted));
    assert_ne!(accepted, task_event_frame_id(TASK, TaskEventKind::Terminal));
    assert_ne!(
        accepted,
        task_event_frame_id("01TASKBBBBBBBBBBBBBBBBBBBB", TaskEventKind::Accepted)
    );
}

/// R5 (once, two threads): one row, one claim, and exactly one caller is told `Written`.
#[test]
fn two_threads_appending_the_same_row_write_it_once() {
    let fx = Fx::dormant();
    let outcomes: Vec<TaskAppend> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| append(&fx.log, TASK, TaskEventKind::Accepted).expect("append"))
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().expect("worker"))
            .collect()
    });
    assert_eq!(outcomes.iter().filter(|o| o.is_written()).count(), 1);
    assert!(outcomes
        .iter()
        .all(|o| o.frame_id() == task_event_frame_id(TASK, TaskEventKind::Accepted)));
    assert_eq!(rows_of(&fx, TASK), 1);
    assert_eq!(claims_of(&fx, TASK), 1);
}

/// R5 (K19): after rotation sealed the row and expiry removed its segment and sealed ids, the claim still answers
/// `AlreadyExists` with the original frame id, and no second row appears. The test never reads the expired row.
#[test]
fn rotation_and_expiry_leave_the_claim_and_no_second_row_appears() {
    let fx = Fx::dormant();
    let TaskAppend::Written(id) = append(&fx.log, TASK, TaskEventKind::Accepted).expect("append")
    else {
        panic!("written");
    };
    // Rows after it, so the rotation floor (below the newest row) lets the acceptance row be sealed.
    fx.put(&Row::numbered(1));
    fx.put(&Row::numbered(2));
    let rowid: i64 = {
        let inner = fx.log.inner.lock();
        inner
            .conn
            .query_row(
                "SELECT rowid FROM transparency_log WHERE frame_id = ?1",
                [&id[..]],
                |row| row.get(0),
            )
            .expect("the row's insertion id")
    };
    fx.rotate(rowid);
    assert_eq!(rows_of(&fx, TASK), 0, "the live row is gone after the seal");
    let expired = fx
        .log
        .expire_segments(KEEP_FLOOR_DAYS, u64::MAX / 2)
        .expect("expiry");
    assert_eq!(expired.len(), 1, "the segment holding the row expired");
    {
        let inner = fx.log.inner.lock();
        let sealed: i64 = inner
            .conn
            .query_row(
                "SELECT COUNT(*) FROM transparency_log_sealed_ids WHERE frame_id = ?1",
                [&id[..]],
                |row| row.get(0),
            )
            .expect("sealed ids");
        assert_eq!(sealed, 0, "expiry removed the frame-id lookup too");
    }
    let again = append(&fx.log, TASK, TaskEventKind::Accepted).expect("append after expiry");
    assert_eq!(again, TaskAppend::AlreadyExists(id));
    assert_eq!(rows_of(&fx, TASK), 0, "no second row appeared");
    assert_eq!(claims_of(&fx, TASK), 1);
}

/// An uncertain claim table inserts nothing: the answer is `ClaimsUnreadable` and the row count does not move.
#[test]
fn an_unreadable_claim_table_inserts_nothing_and_says_so() {
    let fx = Fx::dormant();
    {
        let inner = fx.log.inner.lock();
        inner
            .conn
            .execute_batch("ALTER TABLE transparency_log_task_events RENAME TO moved_away")
            .expect("rename");
    }
    let refused = append(&fx.log, TASK, TaskEventKind::Accepted);
    assert_eq!(refused, Err(TaskLogError::ClaimsUnreadable));
    assert_eq!(rows_of(&fx, TASK), 0, "nothing was inserted");
}

/// A log an earlier build wrote refuses the newer claim kind by its `CHECK`. Opening it widens the table and keeps the
/// claims it holds, immutable as before.
#[test]
fn an_older_claim_table_is_widened_on_open_and_keeps_its_claims() {
    // The first shape, and the one with `halt_resolved` that a released build writes.
    for kinds in [
        "'accepted', 'terminal', 'store_opened'",
        "'accepted', 'terminal', 'store_opened', 'halt_resolved'",
    ] {
        widened_from(kinds);
    }
}

fn widened_from(kinds: &str) {
    let fx = Fx::dormant();
    append(&fx.log, TASK, TaskEventKind::Accepted).expect("accepted");
    let held = claims_of(&fx, TASK);
    {
        let inner = fx.log.inner.lock();
        inner
            .conn
            .execute_batch(&format!(
                "CREATE TABLE narrow (task_id TEXT NOT NULL,
                     event_kind TEXT NOT NULL CHECK (event_kind IN ({kinds})),
                     frame_id BLOB NOT NULL, committed_ns INTEGER NOT NULL,
                     counted_bytes INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (task_id, event_kind)) WITHOUT ROWID;
                 INSERT INTO narrow SELECT * FROM transparency_log_task_events;
                 DROP TABLE transparency_log_task_events;
                 ALTER TABLE narrow RENAME TO transparency_log_task_events;",
            ))
            .expect("the earlier shape");
        task_claims::ensure_claims(&inner.conn).expect("open the older log");
    }
    assert_eq!(claims_of(&fx, TASK), held, "the claim survived");
    for kind in [
        TaskEventKind::HaltResolved,
        TaskEventKind::CallerInputIgnored,
        TaskEventKind::CancelIgnored,
    ] {
        append(&fx.log, TASK, kind).expect("a newer kind is accepted");
    }
    assert_eq!(claims_of(&fx, TASK), held + 3);
    let inner = fx.log.inner.lock();
    assert!(
        inner
            .conn
            .execute(
                "UPDATE transparency_log_task_events SET committed_ns = 0",
                []
            )
            .is_err(),
        "claims are still immutable"
    );
}

/// A claim is immutable, and only the retirement path deletes it: a connection that is not an opener connection
/// (no `maos_tlog_writer()`) cannot delete one.
#[test]
fn claims_are_immutable_and_only_the_retirement_path_deletes() {
    let fx = Fx::dormant();
    append(&fx.log, TASK, TaskEventKind::Accepted).expect("append");
    {
        let inner = fx.log.inner.lock();
        let update = inner.conn.execute(
            "UPDATE transparency_log_task_events SET frame_id = zeroblob(16) WHERE task_id = ?1",
            [TASK],
        );
        assert!(update.is_err(), "a claim is never updated");
    }
    let plain = rusqlite::Connection::open(&fx.db).expect("a connection that is not the opener's");
    plain
        .busy_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    let delete = plain.execute(
        "DELETE FROM transparency_log_task_events WHERE task_id = ?1",
        [TASK],
    );
    assert!(
        delete.is_err(),
        "a connection without the writer function cannot delete"
    );
    assert_eq!(claims_of(&fx, TASK), 1);
    let retired = fx.log.retire_task_claims(TASK, 7).expect("retire");
    assert_eq!(retired.claims, 1);
    assert_eq!(claims_of(&fx, TASK), 0);
}

/// R5 (retirement, accounting): the claim is charged in the inserting transaction and released exactly by the
/// retiring one; a repeat changes nothing and writes no second metadata row.
#[test]
fn a_claim_is_charged_at_insert_and_released_exactly_once_at_retirement() {
    let fx = Fx::active();
    // Another task's claim is already counted: a release that took off more than was charged would show, where
    // a counter at zero would hide it (it stops at zero).
    append(
        &fx.log,
        "01OTHERAAAAAAAAAAAAAAAAAAA",
        TaskEventKind::Accepted,
    )
    .expect("another task");
    let before = store_bytes(&fx);
    assert!(before > 0);
    append(&fx.log, TASK, TaskEventKind::Accepted).expect("accepted");
    append(&fx.log, TASK, TaskEventKind::Terminal).expect("terminal");
    let charged = task_claim_charge(TASK, TaskEventKind::Accepted)
        + task_claim_charge(TASK, TaskEventKind::Terminal);
    assert_eq!(
        store_bytes(&fx) - before,
        charged,
        "both claims are counted from insert"
    );
    // A repeat append is charged nothing.
    append(&fx.log, TASK, TaskEventKind::Accepted).expect("again");
    assert_eq!(store_bytes(&fx) - before, charged);

    let retired = fx.log.retire_task_claims(TASK, 7).expect("retire");
    assert_eq!(retired.claims, 2);
    assert_eq!(retired.released_bytes, charged);
    assert_eq!(
        store_bytes(&fx),
        before,
        "the counter fell once, by what was charged"
    );
    let metadata = format!("task.{TASK}:claims_retired");
    let count_metadata = || -> i64 {
        let inner = fx.log.inner.lock();
        inner
            .conn
            .query_row(
                "SELECT COUNT(*) FROM transparency_log WHERE intent = ?1",
                [&metadata],
                |row| row.get(0),
            )
            .expect("count")
    };
    assert_eq!(count_metadata(), 1);

    let repeat = fx.log.retire_task_claims(TASK, 7).expect("repeat");
    assert_eq!((repeat.claims, repeat.released_bytes), (0, 0));
    assert_eq!(store_bytes(&fx), before, "a repeat never double-releases");
    assert_eq!(count_metadata(), 1, "no second metadata row");
}

/// Where the Host has no evidence counter nothing is charged and nothing is released, and the claim still works.
#[test]
fn without_an_evidence_counter_nothing_is_charged_or_released() {
    let fx = Fx::dormant();
    append(&fx.log, TASK, TaskEventKind::Accepted).expect("append");
    let counted: i64 = {
        let inner = fx.log.inner.lock();
        inner
            .conn
            .query_row(
                "SELECT counted_bytes FROM transparency_log_task_events WHERE task_id = ?1",
                [TASK],
                |row| row.get(0),
            )
            .expect("counted")
    };
    assert_eq!(counted, 0, "no counter, no charge");
    let retired = fx.log.retire_task_claims(TASK, 7).expect("retire");
    assert_eq!((retired.claims, retired.released_bytes), (1, 0));
}

/// R5 (budget, reduced): a run of tasks leaves the claim table and the counter where they started once each task's
/// claims are retired; the claim table is bounded by the tasks inside their window.
#[test]
fn a_long_run_leaves_the_claim_table_and_the_counter_where_they_started() {
    let fx = Fx::active();
    let before = store_bytes(&fx);
    let tasks: Vec<String> = (0..300).map(|n| format!("01TASK{n:020}")).collect();
    for task in &tasks {
        append(&fx.log, task, TaskEventKind::Accepted).expect("accepted");
        append(&fx.log, task, TaskEventKind::Terminal).expect("terminal");
    }
    assert_eq!(fx.log.task_claim_count().expect("count"), 600);
    assert!(store_bytes(&fx) > before);
    for task in &tasks {
        fx.log.retire_task_claims(task, 7).expect("retire");
    }
    assert_eq!(fx.log.task_claim_count().expect("count"), 0);
    assert_eq!(store_bytes(&fx), before);
}

/// The `store_opened` claim is one per store: a second call (a second open) inserts nothing.
#[test]
fn the_store_opened_claim_is_written_once() {
    let fx = Fx::dormant();
    let store = "store:01STOREAAAAAAAAAAAAAAAAAAA";
    assert!(append(&fx.log, store, TaskEventKind::StoreOpened)
        .expect("first open")
        .is_written());
    assert_eq!(
        append(&fx.log, store, TaskEventKind::StoreOpened).expect("second open"),
        TaskAppend::AlreadyExists(task_event_frame_id(store, TaskEventKind::StoreOpened))
    );
    assert_eq!(claims_of(&fx, store), 1);
}

/// Lock order (`writer_interlock.lock_order`): the erasure flock, the rotation gate, `erasure_holds`, the adapter
/// mutex, a SQLite write. Append and retirement take the gate and the adapter mutex in that order, so they run with
/// the flock already held (taking it after them would panic in a test build), and release both: no rank is still
/// held when they return, so a scrub that takes the flock next does not meet a leaked lock.
#[test]
fn append_and_retirement_follow_the_lock_order_and_release_every_lock() {
    use maos_tlog::erasure_lock::{self, Mode};
    let fx = Fx::dormant();
    let dir = fx.db.parent().expect("dir").to_path_buf();
    {
        let _flock = erasure_lock::acquire(&dir, Mode::Exclusive).expect("the flock first");
        append(&fx.log, TASK, TaskEventKind::Accepted).expect("append under the flock");
        assert!(
            !erasure_lock::holds_later_lock(),
            "append released its locks"
        );
        fx.log
            .retire_task_claims(TASK, 7)
            .expect("retire under the flock");
        assert!(
            !erasure_lock::holds_later_lock(),
            "retirement released its locks"
        );
    }
    // The flock is free again: a scrub-style acquire after the calls succeeds with nothing held.
    let _again = erasure_lock::acquire(&dir, Mode::Exclusive).expect("the flock after the calls");
}
