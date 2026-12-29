//! Story 43.10 — the erase protocol: what each step removes, what survives it, and what a late writer is refused.

use super::kit::{count, door_key, keys_over, request, Fixture, DAY_NS};
use crate::{decide, Ended, Evidence, StoreError, StoredState, TaskStore};

const ALICE: &str = "op:alice";

fn answer(text: &str) -> crate::Proposal {
    decide(&Evidence {
        answer: Some(text),
        ..Evidence::default()
    })
}

/// A completed task of `key` with both sealed columns, logged.
fn completed(store: &TaskStore, key: &str) -> String {
    let task = store
        .accept(&request("the secret request", Some(door_key(key))))
        .expect("accept")
        .task_id;
    store.mark_acceptance_logged(&task).expect("marker");
    let attempt = store.begin_attempt(&task).expect("begin").expect("attempt");
    store
        .terminalize(&task, &attempt.attempt_id, &answer("the secret answer"))
        .expect("end");
    store.mark_terminal_logged(&task).expect("marker");
    task
}

fn sealed(store: &TaskStore, task: &str) -> Vec<Vec<u8>> {
    let conn = store.lock();
    let columns: (Vec<u8>, Vec<u8>) = conn
        .query_row(
            "SELECT sealed_result, wrapped_data_key FROM task JOIN task_key USING (task_id) WHERE task_id = ?1",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("the sealed bytes");
    vec![columns.0, columns.1]
}

fn on_disk(fixture: &Fixture, needle: &[u8]) -> bool {
    std::fs::read_dir(fixture.dir())
        .expect("the store directory")
        .filter_map(Result::ok)
        .filter_map(|entry| std::fs::read(entry.path()).ok())
        .any(|bytes| bytes.windows(needle.len()).any(|window| window == needle))
}

fn erase(store: &TaskStore, actor: &str) -> Vec<String> {
    let intent = store.begin_erasure(actor).expect("intent");
    for task in &intent.tasks {
        store.erase_content(task).expect("content");
        store.erase_mapping(task).expect("mapping");
    }
    store.truncate_wal().expect("truncate");
    for task in &intent.tasks {
        assert!(store.complete_erasure(task).expect("complete"), "{task}");
    }
    intent.tasks
}

#[test]
fn nothing_sealed_survives_in_the_store_files_and_another_actor_is_untouched() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let task = completed(&store, "k1");
    let mut other = request("kept", Some(door_key("k2")));
    other.actor = "op:bob";
    let kept = store.accept(&other).expect("accept").task_id;
    let bytes = sealed(&store, &task);
    assert!(
        bytes.iter().all(|needle| on_disk(&fixture, needle)),
        "the scan sees the sealed bytes while they exist"
    );

    assert_eq!(erase(&store, ALICE), vec![task.clone()]);

    assert!(bytes.iter().all(|needle| !on_disk(&fixture, needle)));
    let view = store.task(&task).unwrap().unwrap();
    assert_eq!((view.state, view.erasing), (StoredState::Completed, true));
    assert_eq!(count(&store, "task_key"), 1);
    assert_eq!(count(&store, "idem"), 1);
    assert_eq!(
        store.task(&kept).unwrap().unwrap().state,
        StoredState::Accepted
    );
    assert!(store.pending_erasures().unwrap().is_empty());
    assert!(
        store.begin_erasure(ALICE).unwrap().tasks.is_empty(),
        "a completed erasure is final"
    );
}

#[test]
fn a_live_task_ends_erased_and_its_late_result_is_refused_and_stored_nowhere() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let task = store
        .accept(&request("the secret request", Some(door_key("live"))))
        .expect("accept")
        .task_id;
    store.mark_acceptance_logged(&task).expect("marker");
    let attempt = store.begin_attempt(&task).expect("begin").expect("attempt");

    let intent = store.begin_erasure(ALICE).expect("intent");
    assert_eq!(intent.ended_live, vec![task.clone()]);
    let late = store
        .terminalize(&task, &attempt.attempt_id, &answer("a late answer"))
        .expect("late");
    assert!(matches!(late, Ended::AlreadyTerminal(_)), "{late:?}");
    let view = store.task(&task).unwrap().unwrap();
    assert_eq!(
        (view.state, view.reason.as_deref()),
        (StoredState::Failed, Some("erased"))
    );
    assert!(
        view.replay_until_ns.is_some(),
        "the tombstone needs a deadline"
    );
    assert_eq!(store.pending_erasures().unwrap(), vec![task.clone()]);
    assert!(store.begin_attempt(&task).expect("no attempt").is_none());
}

#[test]
fn a_retry_under_the_tombstone_creates_no_task_until_the_tasks_deadline() {
    let fixture = Fixture::new();
    let store = fixture.open();
    completed(&store, "k1");
    erase(&store, ALICE);
    fixture.clock.advance(6 * DAY_NS);
    assert!(matches!(
        store.accept(&request("the secret request", Some(door_key("k1")))),
        Err(StoreError::KeyErased { .. })
    ));
    assert_eq!(count(&store, "task"), 1);
    fixture.clock.advance(2 * DAY_NS);
    let again = store
        .accept(&request("the secret request", Some(door_key("k1"))))
        .expect("past the window the key is free");
    assert!(!again.replayed);
    assert_eq!(count(&store, "task"), 2);
}

#[test]
fn a_reader_that_keeps_the_log_from_truncating_leaves_the_erasure_pending() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let task = completed(&store, "k1");
    let reader = rusqlite::Connection::open(fixture.dir().join(crate::DB_FILE)).expect("reader");
    reader
        .execute_batch("BEGIN; SELECT COUNT(*) FROM task;")
        .expect("a held snapshot");
    store.begin_erasure(ALICE).expect("intent");
    store.erase_content(&task).expect("content");
    store.erase_mapping(&task).expect("mapping");
    assert!(store.truncate_wal().is_err(), "the log was not truncated");
    assert_eq!(store.pending_erasures().unwrap(), vec![task.clone()]);
    reader.execute_batch("COMMIT").expect("release");
    store.truncate_wal().expect("truncate");
    assert!(store.complete_erasure(&task).expect("complete"));
}

#[test]
fn retention_removes_a_retired_task_folds_its_ledger_row_and_keeps_the_newest() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let old = completed(&store, "old");
    let newest = completed(&store, "newest");
    fixture.clock.advance(31 * DAY_NS);
    let early = store.sweep_expired().expect("sweep");
    assert_eq!(
        (early.mappings, early.tasks),
        (2, 0),
        "claims are not retired yet"
    );
    for task in [&old, &newest] {
        store.begin_claim_retirement(task).expect("retire");
        store.finish_claim_retirement(task).expect("retire");
    }
    let swept = store.sweep_expired().expect("sweep");
    assert_eq!((swept.tasks, swept.ledger_rows), (2, 1));
    assert_eq!(count(&store, "task"), 0);
    let ledger = store.ledger().expect("ledger");
    assert_eq!(ledger.len(), 1);
    assert_eq!(ledger[0].task_id, newest);
    let pruned: i64 = store
        .lock()
        .query_row("SELECT pruned FROM ledger_summary", [], |row| row.get(0))
        .expect("summary");
    assert_eq!(pruned, 1);
    drop(store);
    fixture
        .try_open(fixture.config(), Some(keys_over(&fixture.kms)))
        .expect("the store opens again");
}

#[test]
fn an_erasure_without_the_host_file_keeps_the_window_the_host_published() {
    let fixture = Fixture::new();
    let mut config = fixture.config();
    config.replay_window_ns = 20 * DAY_NS;
    let store = fixture
        .try_open(config, Some(keys_over(&fixture.kms)))
        .expect("the Host's opener");
    store
        .accept(&request("waiting", Some(door_key("w"))))
        .expect("accept");
    drop(store);
    let offline = fixture
        .try_open(fixture.config(), None)
        .expect("a keyless opener with default settings");
    let intent = offline.begin_erasure(ALICE).expect("intent");
    let view = offline.task(&intent.ended_live[0]).unwrap().unwrap();
    assert_eq!(
        view.replay_until_ns,
        Some(fixture.clock.now() + 20 * DAY_NS)
    );
}

#[test]
fn a_sweep_leaves_a_pending_erasure_and_no_annotation_is_written_for_an_erased_task() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let task = completed(&store, "old");
    let _newest = store
        .accept(&{
            let mut other = request("kept", Some(door_key("k2")));
            other.actor = "op:bob";
            other
        })
        .expect("accept");
    store.begin_claim_retirement(&task).expect("retire");
    store.finish_claim_retirement(&task).expect("retire");
    store
        .lock()
        .execute(
            "UPDATE task SET state = 'halted', halt_id = 'halt-1' WHERE task_id = ?1",
            [&task],
        )
        .expect("a halted task");
    store.begin_erasure(ALICE).expect("intent");
    store
        .record_halt_resolution("halt-1", "resumed")
        .expect("no task takes it");
    assert_eq!(count(&store, "task_halt_resolution"), 0);
    assert!(store.halted_without_resolution().unwrap().is_empty());

    fixture.clock.advance(31 * DAY_NS);
    assert_eq!(
        store.sweep_expired().expect("sweep").tasks,
        0,
        "not finished yet"
    );
    assert_eq!(store.pending_erasures().unwrap(), vec![task.clone()]);
    erase(&store, ALICE);
    assert_eq!(store.sweep_expired().expect("sweep").tasks, 1);
}

#[test]
fn a_store_no_host_recorded_a_window_in_keeps_the_window_its_ended_tasks_show() {
    let fixture = Fixture::new();
    let mut config = fixture.config();
    config.replay_window_ns = 20 * DAY_NS;
    let store = fixture
        .try_open(config, Some(keys_over(&fixture.kms)))
        .expect("the Host's opener");
    let mut other = request("ended", Some(door_key("e")));
    other.actor = "op:bob";
    let ended = store.accept(&other).expect("accept").task_id;
    store.mark_acceptance_logged(&ended).expect("marker");
    let attempt = store
        .begin_attempt(&ended)
        .expect("begin")
        .expect("attempt");
    store
        .terminalize(&ended, &attempt.attempt_id, &answer("x"))
        .expect("end");
    store
        .accept(&request("waiting", Some(door_key("w"))))
        .expect("accept");
    store
        .lock()
        .execute("DELETE FROM published_window", [])
        .expect("never recorded");
    drop(store);
    let offline = fixture
        .try_open(fixture.config(), None)
        .expect("a keyless opener");
    let intent = offline.begin_erasure(ALICE).expect("intent");
    let view = offline.task(&intent.ended_live[0]).unwrap().unwrap();
    assert_eq!(
        view.replay_until_ns,
        Some(fixture.clock.now() + 20 * DAY_NS)
    );
}
