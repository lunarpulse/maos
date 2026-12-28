//! Story 43.11 — the out-of-step judgement, claim by claim. Each rule with the healthy state that must not fence.

use super::kit::{request, Fixture};
use crate::{decide, Evidence, TaskStore};

fn claims(task: &str, kinds: &[&str]) -> Vec<(String, String)> {
    kinds
        .iter()
        .map(|kind| (task.to_owned(), (*kind).to_owned()))
        .collect()
}

/// A halted task with its acceptance logged.
fn halted(store: &TaskStore) -> String {
    let task = store.accept(&request("q", None)).expect("accept").task_id;
    store.mark_acceptance_logged(&task).expect("marker");
    let attempt = store.begin_attempt(&task).expect("begin").expect("attempt");
    let end = decide(&Evidence {
        halt: Some(("halt-1", "Pending")),
        ..Evidence::default()
    });
    store
        .terminalize(&task, &attempt.attempt_id, &end)
        .expect("end");
    task
}

fn judged(store: &TaskStore, held: &[(String, String)]) -> Option<String> {
    store.out_of_step(held).expect("readable")
}

#[test]
fn a_claim_the_store_cannot_account_for_is_an_older_store() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let task = store.accept(&request("q", None)).expect("accept").task_id;
    assert_eq!(judged(&store, &claims(&task, &["accepted"])), None);
    for (held, what) in [
        (claims("01UNKNOWN", &["accepted"]), "the acceptance"),
        (claims(&task, &["terminal"]), "the end"),
        (claims(&task, &["halt_resolved"]), "the halt resolution"),
    ] {
        let why = judged(&store, &held).expect("older than the log");
        assert!(
            why.contains("older than the log") && why.contains(what),
            "{why}"
        );
    }
    let other = [("store:other".to_owned(), "store_opened".to_owned())];
    assert!(judged(&store, &other).is_some(), "a replaced store");
}

#[test]
fn a_marker_with_no_claim_is_an_older_log_unless_the_task_is_retiring() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let task = halted(&store);
    assert!(judged(&store, &[]).is_some_and(|why| why.contains("the acceptance")));
    assert_eq!(judged(&store, &claims(&task, &["accepted"])), None);

    store
        .record_halt_resolution("halt-1", "resumed")
        .expect("resolve");
    assert_eq!(
        judged(&store, &claims(&task, &["accepted"])),
        None,
        "a resolution not yet logged owes no claim"
    );
    store.mark_halt_resolution_logged(&task).expect("logged");
    assert!(judged(&store, &claims(&task, &["accepted"]))
        .is_some_and(|why| why.contains("the halt resolution")));

    store.mark_terminal_logged(&task).expect("marker");
    store.begin_claim_retirement(&task).expect("retire");
    assert_eq!(judged(&store, &[]), None, "its claims are being retired");
}

#[test]
fn an_erased_task_keeps_its_resolution_claim_without_a_row_and_is_in_step() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let task = halted(&store);
    store
        .record_halt_resolution("halt-1", "resumed")
        .expect("resolve");
    store.begin_erasure("op:alice").expect("intent");
    assert_eq!(
        judged(&store, &claims(&task, &["accepted", "halt_resolved"])),
        None
    );
}
