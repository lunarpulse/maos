//! Story 43.3's store side: the interim transitions, the precedence function, the legacy import.

use super::kit::{count, door_key, request, BeginLogged, Fixture, DAY_NS};
use crate::{
    decide, Ended, Evidence, Imported, LegacyTask, Proposal, Scope, ScopedKey, StoreError,
    StoredState,
};

#[test]
fn precedence_is_halted_over_completed_over_orphaned_over_failed() {
    let all = Evidence {
        halt: Some(("h1", "Resolved")),
        answer: Some("a"),
        orphaned: true,
        failure: Some("f"),
    };
    let halted = decide(&all);
    assert_eq!(halted.state, StoredState::Halted);
    assert_eq!(halted.halt, Some(("h1".to_owned(), "Resolved".to_owned())));
    assert_eq!(halted.result, None, "with a halt the answer is not exposed");
    let completed = decide(&Evidence { halt: None, ..all });
    assert_eq!(
        (completed.state, completed.result.as_deref()),
        (StoredState::Completed, Some("a"))
    );
    let orphaned = decide(&Evidence {
        halt: None,
        answer: None,
        ..all
    });
    assert_eq!(
        (orphaned.state, orphaned.reason.as_deref()),
        (StoredState::Orphaned, Some("session_ended"))
    );
    let failed = decide(&Evidence {
        halt: None,
        answer: None,
        orphaned: false,
        failure: Some("dispatch_refused"),
    });
    assert_eq!(
        (failed.state, failed.reason.as_deref()),
        (StoredState::Failed, Some("dispatch_refused"))
    );
    assert_eq!(
        decide(&Evidence::default()).reason.as_deref(),
        Some("reply_unavailable")
    );
}

/// The two conditional updates and nothing else end a task, once: the first wins, a later caller is handed the
/// stored outcome, the request text is gone and the sealed result is the caller-facing text.
#[test]
fn a_task_ends_once_and_a_second_ender_gets_the_stored_outcome() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let accepted = store
        .accept(&request("the question", Some(door_key("K"))))
        .expect("accept");
    assert!(
        matches!(
            store.terminalize(
                &accepted.task_id,
                &store.attempt_of(&accepted.task_id),
                &Proposal::failed("dispatch_refused")
            ),
            Ok(Ended::Lost(_))
        ),
        "not running yet"
    );
    assert!(store
        .begin_logged(&accepted.task_id)
        .expect("begin")
        .is_some());
    assert!(
        store
            .begin_logged(&accepted.task_id)
            .expect("second begin")
            .is_none(),
        "only one starter wins"
    );
    assert!(
        matches!(
            store.fail_unstarted(&accepted.task_id, "spirit_unloaded"),
            Ok(Ended::Lost(_))
        ),
        "it started"
    );

    let answer = decide(&Evidence {
        answer: Some("the redacted answer"),
        ..Evidence::default()
    });
    let Ended::Won(done) = store
        .terminalize(
            &accepted.task_id,
            &store.attempt_of(&accepted.task_id),
            &answer,
        )
        .expect("end")
    else {
        panic!("the first ender wins");
    };
    assert_eq!(done.state, StoredState::Completed);
    assert!(
        done.has_result && !done.has_request,
        "the request text is nulled in the terminal transaction"
    );
    assert_eq!(
        done.replay_until_ns,
        done.ended_ns
            .map(|ended| ended + store.config.replay_window_ns)
    );
    assert_eq!(
        store
            .result_text(&accepted.task_id)
            .expect("open")
            .as_deref(),
        Some("the redacted answer")
    );
    assert_eq!(store.request_text(&accepted.task_id).expect("read"), None);

    let late = decide(&Evidence {
        failure: Some("retry_exhausted"),
        ..Evidence::default()
    });
    let Ended::AlreadyTerminal(existing) = store
        .terminalize(
            &accepted.task_id,
            &store.attempt_of(&accepted.task_id),
            &late,
        )
        .expect("second")
    else {
        panic!("the second ender loses");
    };
    assert_eq!(existing.state, StoredState::Completed);
    let ledger = store.ledger().expect("ledger");
    assert_eq!(ledger.len(), 1);
    assert_eq!(ledger[0].terminal_code.as_deref(), Some("completed"));

    // The key still maps to the task, with its state and window.
    let retry = store
        .accept(&request("the question", Some(door_key("K"))))
        .expect("retry");
    assert!(retry.replayed);
    assert_eq!(
        (retry.state, retry.replay_until_ns),
        (StoredState::Completed, done.replay_until_ns)
    );
    assert_eq!(
        store
            .terminalize("no-such-task", "no-attempt", &late)
            .expect("unknown"),
        Ended::Unknown
    );
}

#[test]
fn a_task_being_erased_cannot_be_ended_and_a_never_started_task_fails_with_its_reason() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let erasing = store.accept(&request("a", None)).expect("accept");
    store.begin_logged(&erasing.task_id).expect("begin");
    store
        .lock()
        .execute(
            "UPDATE task SET erasing = 1 WHERE task_id = ?1",
            [&erasing.task_id],
        )
        .expect("erase");
    let proposal = decide(&Evidence {
        answer: Some("late result"),
        ..Evidence::default()
    });
    assert!(
        matches!(
            store.terminalize(
                &erasing.task_id,
                &store.attempt_of(&erasing.task_id),
                &proposal
            ),
            Ok(Ended::Lost(_))
        ),
        "a late runner's result is refused"
    );
    assert_eq!(
        store.result_text(&erasing.task_id).expect("read"),
        None,
        "the result was never stored"
    );

    let unstarted = store.accept(&request("b", None)).expect("accept");
    let Ended::Won(view) = store
        .fail_unstarted(&unstarted.task_id, "accept_audit_unavailable")
        .expect("fail")
    else {
        panic!("won");
    };
    assert_eq!(
        (view.state, view.reason.as_deref()),
        (StoredState::Failed, Some("accept_audit_unavailable"))
    );
    assert_eq!(
        store
            .ledger()
            .expect("ledger")
            .iter()
            .find(|row| row.task_id == unstarted.task_id)
            .and_then(|row| row.terminal_code.clone()),
        Some("failed:accept_audit_unavailable".to_owned())
    );
    assert!(
        store
            .begin_logged(&unstarted.task_id)
            .expect("begin")
            .is_none(),
        "an ended task never starts"
    );
}

/// Importing is keyed by task id: a repeat (after a kill mid-import) writes nothing twice, a legacy key replays
/// without a fingerprint, and a retained result is sealed and readable.
#[test]
fn a_legacy_import_repeats_safely_and_its_key_replays_unchecked() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let digest = [5u8; 32];
    let keys: [&[u8]; 1] = [&digest];
    let task = LegacyTask {
        task_id: "01LEGACYDONE",
        spirit_id: "worker",
        origin: "door",
        actor: "op:alice",
        state: StoredState::Completed,
        reason: None,
        halt: None,
        accepted_ns: 10,
        ended_ns: Some(20),
        result: Some("the old answer"),
        operation_id: Some("old-op"),
        class_id: "installed.worker",
        legacy_keys: &keys,
    };
    assert_eq!(store.import_legacy(&task).expect("first"), Imported::New);
    assert_eq!(
        store.import_legacy(&task).expect("repeat"),
        Imported::Present
    );
    let interrupted = LegacyTask {
        task_id: "01LEGACYLOST",
        state: StoredState::Failed,
        reason: Some("legacy_interrupted"),
        result: None,
        operation_id: None,
        legacy_keys: &[],
        ..task.clone()
    };
    assert_eq!(
        store.import_legacy(&interrupted).expect("second task"),
        Imported::New
    );
    assert_eq!(count(&store, "task"), 2);
    assert_eq!(count(&store, "idem"), 1);
    assert_eq!(count(&store, "ledger"), 2);

    assert_eq!(
        store.result_text("01LEGACYDONE").expect("open").as_deref(),
        Some("the old answer")
    );
    let view = store.task("01LEGACYLOST").expect("read").expect("present");
    assert_eq!(
        (view.state, view.reason.as_deref()),
        (StoredState::Failed, Some("legacy_interrupted"))
    );
    assert_eq!(view.operation_id, "legacy:01LEGACYLOST");

    let key = ScopedKey {
        scope: Scope::Door,
        principal: "op:alice",
        key: "K",
        legacy_digest: Some(&digest[..]),
    };
    let retry = store
        .accept(&request("any text at all", Some(key)))
        .expect("retry");
    assert!(retry.replayed && retry.fingerprint_unchecked);
    assert_eq!(
        (retry.task_id.as_str(), retry.operation_id.as_str()),
        ("01LEGACYDONE", "old-op")
    );
    // After cutover plus the window the imported key is a new request.
    fixture.clock.advance(7 * DAY_NS + 1);
    assert!(
        !store
            .accept(&request("any text at all", Some(key)))
            .expect("after the window")
            .replayed
    );
}

#[test]
fn the_log_high_water_mark_only_moves_forward_and_peers_see_only_their_own_tasks() {
    let fixture = Fixture::new();
    let store = fixture.open();
    assert_eq!(store.log_high_water().expect("mark"), 0);
    store.set_log_high_water(40).expect("set");
    store.set_log_high_water(25).expect("lower");
    assert_eq!(store.log_high_water().expect("mark"), 40);

    let peer = |name: &'static str, text: &'static str| crate::AcceptRequest {
        origin: "a2a",
        actor: name,
        ..request(text, None)
    };
    let a = store.accept(&peer("acme", "one")).expect("acme");
    store.accept(&peer("partner", "two")).expect("partner");
    store.accept(&request("door task", None)).expect("door");
    let mine = store.list_for_peer("acme").expect("list");
    assert_eq!(
        mine.iter().map(|t| t.task_id.as_str()).collect::<Vec<_>>(),
        vec![a.task_id.as_str()]
    );
    assert!(
        matches!(
            store.import_legacy(&LegacyTask {
                task_id: "x",
                spirit_id: "s",
                origin: "door",
                actor: "a",
                state: StoredState::Running,
                reason: None,
                halt: None,
                accepted_ns: 0,
                ended_ns: None,
                result: None,
                operation_id: None,
                class_id: "c",
                legacy_keys: &[],
            }),
            Err(StoreError::Unavailable(_))
        ),
        "only a terminal state is imported"
    );
}
