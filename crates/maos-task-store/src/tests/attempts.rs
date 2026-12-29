//! Story 43.5's store side: attempts with their own ids and the dispatch marker.

use super::kit::{count, request, BeginLogged, Fixture};
use crate::{Ended, Proposal, StoredState};

/// Each attempt has an id of its own: never the task's, never one an earlier attempt had, and the task reads
/// `running` on the current one.
#[test]
fn each_attempt_has_its_own_id_and_a_retry_never_reuses_one() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let task = store.accept(&request("a", None)).expect("accept");
    let first = store
        .begin_logged(&task.task_id)
        .expect("begin")
        .expect("the first attempt");
    assert_eq!(first.n, 1);
    assert_ne!(
        first.attempt_id, task.task_id,
        "the wire id is not the task id"
    );
    let view = store.task(&task.task_id).unwrap().unwrap();
    assert_eq!(view.state, StoredState::Running);
    assert_eq!(
        view.current_attempt.as_deref(),
        Some(first.attempt_id.as_str())
    );
    assert!(!first.dispatch_possible);

    assert!(
        store.begin_logged(&task.task_id).expect("begin").is_none(),
        "an attempt in flight blocks another"
    );
    assert!(store
        .abandon_attempt(&task.task_id, &first.attempt_id, "abandoned")
        .expect("abandon"));
    let second = store
        .begin_logged(&task.task_id)
        .expect("begin")
        .expect("the second attempt");
    assert_eq!(second.n, 2);
    assert_ne!(second.attempt_id, first.attempt_id);
    assert_ne!(second.attempt_id, task.task_id);
    assert_eq!(count(&store, "attempt"), 2, "the first attempt's row stays");
    assert_eq!(
        store
            .attempts(&task.task_id)
            .unwrap()
            .iter()
            .map(|attempt| attempt.ended.clone())
            .collect::<Vec<_>>(),
        vec![Some("abandoned".to_owned()), None]
    );
}

/// An ended task and a task that does not exist begin nothing, and the attempt copies the class stored at accept.
#[test]
fn only_an_accepted_task_begins_an_attempt_and_it_copies_the_class() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let task = store.accept(&request("a", None)).expect("accept");
    store
        .fail_unstarted(&task.task_id, "spirit_unloaded")
        .expect("end");
    assert!(store.begin_logged(&task.task_id).unwrap().is_none());
    assert!(store.begin_logged("01NOSUCHTASK").unwrap().is_none());
    assert_eq!(count(&store, "attempt"), 0);

    let live = store.accept(&request("b", None)).expect("accept");
    let attempt = store.begin_logged(&live.task_id).unwrap().unwrap();
    assert_eq!(attempt.class_id, "installed.worker");
}

/// The dispatch marker is its own commit, set for the current unended attempt only; a stale attempt, an ended one
/// and one of another task never take it, and the store's count is what the re-run gate reads.
#[test]
fn the_dispatch_marker_is_a_store_commit_for_the_current_attempt_only() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let task = store.accept(&request("a", None)).expect("accept");
    let other = store.accept(&request("b", None)).expect("accept");
    let first = store.begin_logged(&task.task_id).unwrap().unwrap();
    assert_eq!(store.dispatches_possible(&task.task_id).unwrap(), 0);
    assert!(
        !store
            .mark_dispatching(&other.task_id, &first.attempt_id)
            .unwrap(),
        "another task's attempt id does not take it"
    );
    assert!(store
        .mark_dispatching(&task.task_id, &first.attempt_id)
        .unwrap());
    assert!(
        store
            .attempt(&first.attempt_id)
            .unwrap()
            .unwrap()
            .dispatch_possible
    );
    assert_eq!(store.dispatches_possible(&task.task_id).unwrap(), 1);

    store
        .abandon_attempt(&task.task_id, &first.attempt_id, "interrupted")
        .unwrap();
    assert!(
        !store
            .mark_dispatching(&task.task_id, &first.attempt_id)
            .unwrap(),
        "an ended attempt takes no marker"
    );
    let second = store.begin_logged(&task.task_id).unwrap().unwrap();
    assert!(store
        .mark_dispatching(&task.task_id, &second.attempt_id)
        .unwrap());
    assert_eq!(store.dispatches_possible(&task.task_id).unwrap(), 2);
    assert!(
        store
            .attempt(&first.attempt_id)
            .unwrap()
            .unwrap()
            .dispatch_possible,
        "the marker of an earlier attempt is the record that it may have been dispatched"
    );
}

/// The terminal commit ends the attempt in flight with the task, and a stale attempt cannot be abandoned after it.
#[test]
fn the_terminal_commit_ends_the_attempt_in_flight() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let task = store.accept(&request("a", None)).expect("accept");
    let attempt = store.begin_logged(&task.task_id).unwrap().unwrap();
    store
        .mark_dispatching(&task.task_id, &attempt.attempt_id)
        .unwrap();
    let ended = store
        .terminalize(
            &task.task_id,
            &store.attempt_of(&task.task_id),
            &Proposal::failed("dispatch_refused"),
        )
        .expect("end");
    assert!(matches!(ended, Ended::Won(_)));
    assert_eq!(
        store
            .attempt(&attempt.attempt_id)
            .unwrap()
            .unwrap()
            .ended
            .as_deref(),
        Some("failed")
    );
    assert!(!store
        .abandon_attempt(&task.task_id, &attempt.attempt_id, "abandoned")
        .unwrap());
    assert!(store.begin_logged(&task.task_id).unwrap().is_none());
}

/// The marker rule is the store's: a task whose acceptance row is not logged begins no attempt, whoever asks.
#[test]
fn a_task_without_its_acceptance_marker_begins_no_attempt() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let task = store.accept(&request("a", None)).expect("accept");
    assert!(store.begin_attempt(&task.task_id).unwrap().is_none());
    assert_eq!(count(&store, "attempt"), 0);
    store.mark_acceptance_logged(&task.task_id).unwrap();
    assert!(store.begin_attempt(&task.task_id).unwrap().is_some());
}
