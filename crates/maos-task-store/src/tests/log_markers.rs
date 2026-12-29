//! Story 43.4's store side: the two markers, the reads boot reconciliation makes and the two store transactions of
//! claim retirement.

use super::kit::{request, BeginLogged, Fixture, DAY_NS};
use crate::Proposal;

/// A marker is set by one call and only that call reports it; a task the store does not hold is never marked.
#[test]
fn a_marker_is_set_once_and_never_for_a_task_that_does_not_exist() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let task = store.accept(&request("a", None)).expect("accept");
    assert!(
        !store
            .task(&task.task_id)
            .unwrap()
            .unwrap()
            .acceptance_logged
    );
    assert!(store.mark_acceptance_logged(&task.task_id).expect("mark"));
    assert!(
        !store.mark_acceptance_logged(&task.task_id).expect("again"),
        "a second call changes nothing"
    );
    assert!(
        store
            .task(&task.task_id)
            .unwrap()
            .unwrap()
            .acceptance_logged
    );
    assert!(!store.mark_acceptance_logged("01NOSUCHTASK").expect("none"));
}

/// The terminal marker belongs to a terminal task only: a task still accepted or running never takes it.
#[test]
fn the_terminal_marker_is_taken_only_by_a_terminal_task() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let task = store.accept(&request("a", None)).expect("accept");
    assert!(
        !store.mark_terminal_logged(&task.task_id).expect("accepted"),
        "an accepted task has no terminal row"
    );
    store.begin_logged(&task.task_id).expect("begin");
    assert!(!store.mark_terminal_logged(&task.task_id).expect("running"));
    store
        .terminalize(
            &task.task_id,
            &store.attempt_of(&task.task_id),
            &Proposal::failed("dispatch_refused"),
        )
        .expect("end");
    assert!(store.mark_terminal_logged(&task.task_id).expect("ended"));
    assert!(!store.mark_terminal_logged(&task.task_id).expect("again"));
}

/// What boot repairs is read in commit order, and a terminal row is never listed before its acceptance row.
#[test]
fn reconciliation_reads_the_missing_rows_in_commit_order_and_the_acceptance_row_goes_first() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let first = store.accept(&request("first", None)).expect("accept");
    let second = store.accept(&request("second", None)).expect("accept");
    let third = store.accept(&request("third", None)).expect("accept");
    assert_eq!(
        store
            .unlogged_acceptance()
            .unwrap()
            .into_iter()
            .map(|task| task.task_id)
            .collect::<Vec<_>>(),
        vec![
            first.task_id.clone(),
            second.task_id.clone(),
            third.task_id.clone()
        ]
    );
    store.mark_acceptance_logged(&second.task_id).unwrap();
    assert_eq!(
        store
            .unlogged_acceptance()
            .unwrap()
            .into_iter()
            .map(|task| task.task_id)
            .collect::<Vec<_>>(),
        vec![first.task_id.clone(), third.task_id.clone()]
    );

    // `first` ends before its acceptance row is logged: its terminal row waits for the acceptance row.
    store
        .fail_unstarted(&first.task_id, "accept_audit_unavailable")
        .expect("end");
    store
        .fail_unstarted(&second.task_id, "spirit_unloaded")
        .expect("end");
    assert_eq!(
        store
            .unlogged_terminal()
            .unwrap()
            .into_iter()
            .map(|task| task.task_id)
            .collect::<Vec<_>>(),
        vec![second.task_id.clone()],
        "only a task whose acceptance row is logged is listed"
    );
    store.mark_acceptance_logged(&first.task_id).unwrap();
    assert_eq!(store.unlogged_terminal().unwrap().len(), 2);
    store.mark_terminal_logged(&second.task_id).unwrap();
    assert_eq!(store.unlogged_terminal().unwrap().len(), 1);
}

/// A task is due for claim retirement when it is terminal, its terminal row is logged and its replay window has passed
/// (the window is measured on the store's clock); never before, and never twice.
#[test]
fn claims_are_due_after_the_terminal_row_and_the_replay_window_and_not_again_once_retired() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let task = store.accept(&request("a", None)).expect("accept");
    store.mark_acceptance_logged(&task.task_id).unwrap();
    store.begin_logged(&task.task_id).unwrap();
    store
        .terminalize(
            &task.task_id,
            &store.attempt_of(&task.task_id),
            &Proposal::failed("dispatch_refused"),
        )
        .unwrap();
    let ended = store.task(&task.task_id).unwrap().unwrap();
    let until = ended.replay_until_ns.expect("a window");
    assert!(
        store.claims_due(until + DAY_NS).unwrap().is_empty(),
        "the terminal row is not logged yet"
    );
    store.mark_terminal_logged(&task.task_id).unwrap();
    assert!(
        store.claims_due(until - 1).unwrap().is_empty(),
        "the window has not passed"
    );
    assert_eq!(store.claims_due(until).unwrap().len(), 1, "day eight");

    store.begin_claim_retirement(&task.task_id).unwrap();
    // Half done: the task stays due whatever the clock says, so boot repeats the pending step.
    assert_eq!(store.claims_due(0).unwrap().len(), 1);
    store.finish_claim_retirement(&task.task_id).unwrap();
    let retired = store.task(&task.task_id).unwrap().unwrap();
    assert!(retired.claims_retiring && retired.claims_retired);
    assert!(store.claims_due(until + DAY_NS).unwrap().is_empty());
}

/// The steps are idempotent and ordered: a repeat changes nothing, and `claims_retired` cannot be set for a task
/// whose step 1 was not taken. A live task never retires.
#[test]
fn retirement_steps_repeat_safely_and_cannot_skip_the_first() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let live = store.accept(&request("live", None)).expect("accept");
    store.mark_acceptance_logged(&live.task_id).unwrap();
    store.begin_claim_retirement(&live.task_id).unwrap();
    assert!(
        !store.task(&live.task_id).unwrap().unwrap().claims_retiring,
        "a task that is not terminal and logged never begins retiring"
    );

    let task = store.accept(&request("done", None)).expect("accept");
    store.mark_acceptance_logged(&task.task_id).unwrap();
    store
        .fail_unstarted(&task.task_id, "spirit_unloaded")
        .unwrap();
    store.mark_terminal_logged(&task.task_id).unwrap();
    store.finish_claim_retirement(&task.task_id).unwrap();
    assert!(
        !store.task(&task.task_id).unwrap().unwrap().claims_retired,
        "step 3 without step 1 changes nothing"
    );
    store.begin_claim_retirement(&task.task_id).unwrap();
    store.begin_claim_retirement(&task.task_id).unwrap();
    store.finish_claim_retirement(&task.task_id).unwrap();
    store.finish_claim_retirement(&task.task_id).unwrap();
    let view = store.task(&task.task_id).unwrap().unwrap();
    assert!(view.claims_retiring && view.claims_retired);
}

/// A kill between the append's commit and its event leaves a row with no event: the boot that finds the row records the
/// event once, a second boot adds nothing, and a task whose event is not recorded is still absent from the file
/// (the checker, which reads the file, still fails a trace with a marker and no append).
#[test]
fn the_acceptance_event_is_recorded_once_even_when_a_kill_cut_it_off() {
    use std::sync::Arc;
    let fixture = Fixture::new();
    let path = fixture.root.path().join("trace.jsonl");
    let lines = |path: &std::path::Path| {
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .filter(|line| line.contains("\"acceptance_append\""))
            .count()
    };
    let task = {
        let store = fixture.open().with_trace(Arc::new(
            crate::trace::JsonLinesTrace::append(&path).unwrap(),
        ));
        let task = store.accept(&request("a", None)).expect("accept");
        // The Host died after the row's commit and before the event: nothing recorded.
        assert_eq!(lines(&path), 0);
        task.task_id
    };
    for boot in 1..=2 {
        let store = fixture.open().with_trace(Arc::new(
            crate::trace::JsonLinesTrace::append(&path).unwrap(),
        ));
        store.trace_event_once("acceptance_append", &task, None);
        store.trace_event_once("acceptance_append", &task, None);
        assert_eq!(lines(&path), 1, "boot {boot}");
    }
}
