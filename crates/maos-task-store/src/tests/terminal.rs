//! Story 43.6 — the terminal rule's attempt condition and the annotations outside it.

use super::kit::{request, Fixture};
use crate::{decide, Annotated, Ended, Evidence, StoredState};

fn answer() -> crate::Proposal {
    decide(&Evidence {
        answer: Some("an answer"),
        ..Evidence::default()
    })
}

#[test]
fn a_proposal_of_an_earlier_attempt_cannot_end_the_task() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let task = store.accept(&request("q", None)).expect("accept").task_id;
    store.mark_acceptance_logged(&task).expect("marker");
    let first = store.begin_attempt(&task).expect("begin").expect("attempt");
    assert!(store
        .abandon_attempt(&task, &first.attempt_id, "abandoned")
        .expect("abandon"));
    let second = store.begin_attempt(&task).expect("begin").expect("attempt");

    assert_eq!(
        store
            .terminalize(&task, &first.attempt_id, &answer())
            .expect("stale"),
        Ended::StaleAttempt
    );
    assert_eq!(
        store.task(&task).unwrap().unwrap().state,
        StoredState::Running
    );
    assert!(matches!(
        store.terminalize(&task, &second.attempt_id, &answer()),
        Ok(Ended::Won(_))
    ));
    let view = store.task(&task).unwrap().unwrap();
    assert_eq!((view.attempts_started, view.dispatches_possible), (2, 0));
}

#[test]
fn a_resolution_and_a_settled_word_are_first_writer_wins_and_change_no_outcome() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let task = store.accept(&request("q", None)).expect("accept").task_id;
    store.mark_acceptance_logged(&task).expect("marker");
    let attempt = store.begin_attempt(&task).expect("begin").expect("attempt");
    let halted = decide(&Evidence {
        halt: Some(("halt-1", "Pending")),
        answer: Some("never exposed"),
        ..Evidence::default()
    });
    assert!(
        store.settle_outside_word(&task, "completed").is_err(),
        "a live task has no word"
    );
    store
        .terminalize(&task, &attempt.attempt_id, &halted)
        .expect("end");
    assert!(
        store.settle_outside_word(&task, "completed").is_err(),
        "the terminal row is not logged yet"
    );
    let ended = store.task(&task).unwrap().unwrap();
    assert!(!ended.terminal_logged);

    assert_eq!(
        store.record_halt_resolution("halt-1", "resumed").unwrap(),
        Annotated::Won(vec![task.clone()])
    );
    assert_eq!(
        store
            .record_halt_resolution("halt-1", "terminated")
            .unwrap(),
        Annotated::Existing(Vec::new())
    );
    assert!(store.record_halt_resolution("halt-1", "ignored").is_err());
    assert!(store.mark_terminal_logged(&task).expect("logged"));
    assert!(store.settle_outside_word(&task, "failed:made_up").is_err());
    assert_eq!(
        store
            .settle_outside_word(&task, "failed:halt_released_task_ended")
            .unwrap(),
        Annotated::Won("failed:halt_released_task_ended".to_owned())
    );
    assert_eq!(
        store.settle_outside_word(&task, "completed").unwrap(),
        Annotated::Existing("failed:halt_released_task_ended".to_owned())
    );

    let view = store.task(&task).unwrap().unwrap();
    assert_eq!(view.state, StoredState::Halted, "halted stays terminal");
    assert_eq!(view.halt_resolution.as_deref(), Some("resumed"));
    assert_eq!(
        view.outside_word.as_deref(),
        Some("failed:halt_released_task_ended")
    );
    assert!(!view.has_result);
    assert_eq!(store.unlogged_halt_resolutions().unwrap().len(), 1);
    store.mark_halt_resolution_logged(&task).unwrap();
    assert!(store.unlogged_halt_resolutions().unwrap().is_empty());
}
