//! Story 24.1 review R2, group A — a keyed ask is never replayed as a success before its own
//! outcome is known, and an unreadable journal is never "no earlier ask".
//!
//! Real pieces: the production `OperatorDoor` over a real scheduler and stores, the real
//! `OperatorAdmission` with a REAL Cedar policy file, a directed-task registry over the REAL
//! Transparency Log (`ask_task_host_24_1`). Scripted (the only ones): the assertion verifier,
//! the door probe's completion-append barrier/fault, and the registry host's accept-row barrier
//! and journal-read fault.
//!
//! **Plants (one site each; each is red against its test below; not run here):**
//! * `directed_task.rs`, `replay_of`: `if live.as_ref().is_some_and(|(_, _, accepted)| !accepted) {`
//!   → `if false {` — red: `a_retry_during_a_blocked_accept_write_is_never_a_success_and_a_failed_write_rolls_back`.
//! * `operator_door.rs`, `replayed_ask`: `                if writing {` → `                if false {`
//!   — red: `a_retry_while_the_completion_append_is_in_flight_is_pending_and_then_agrees_with_the_first_caller`.
//! * `directed_task.rs`, `TaskLog::try_rows`: `.map_err(|error| error.to_string())` →
//!   `.or_else(|_| Ok(Vec::new()))` — red:
//!   `an_unreadable_journal_after_restart_refuses_admission_and_enqueues_no_second_task`.
//! * `operator_door.rs`, `a2a_task_owned_by`: `row["actor"] == actor_key` → `true` — red:
//!   `an_outbound_task_stays_pollable_by_its_sender_alone_beyond_any_in_memory_window`.

#[cfg(all(feature = "network", unix))]
#[path = "support/operator_trust_fixture_24_1.rs"]
mod operator_trust_fixture_24_1;
#[path = "support/shell_world_16_2.rs"]
mod shell_world;

use std::sync::atomic::Ordering;
use std::sync::Arc;

use maos_bin::directed_task::AcceptError;
use maos_bin::operator_door::A2aOutboundPort;
use maos_control::{
    CommandAdmission, OperatorCommand, OperatorCommandPort, OperatorOutcome, SubmitOutcome,
};

#[path = "support/operator_plane_support_24.rs"]
mod operator_plane_support_24;
use operator_plane_support_24::*;
#[path = "support/ask_task_host_24_1.rs"]
mod ask_task_host_24_1;
use ask_task_host_24_1::*;

fn ask(key: &str) -> OperatorCommand {
    OperatorCommand::Ask {
        spirit_id: SPIRIT.into(),
        text: "do it".into(),
        idempotency_key: Some(key.into()),
        assertion: None,
    }
}

fn ask_rig() -> Rig {
    sso_rig(permit(&alice(), "task.ask", &format!("spirit:{SPIRIT}")))
}

fn code_of(outcome: &OperatorOutcome) -> &str {
    match outcome {
        OperatorOutcome::Conflict { code, .. } | OperatorOutcome::Failed { code, .. } => code,
        other => panic!("not a typed refusal: {other:?}"),
    }
}

#[test]
fn a_retry_during_a_blocked_accept_write_is_never_a_success_and_a_failed_write_rolls_back() {
    let rig = ask_rig();
    let (_tasks, turns, faults) = install_gated_tasks(&rig);
    faults.accept.arm();
    faults.fail_accept.store(true, Ordering::SeqCst);

    let port = Arc::clone(&rig.port);
    let first =
        std::thread::spawn(move || maos_control::submit_and_wait(&*port, &alice(), ask("k-r2-1")));
    // Barrier AT the first ask's accept-row write: its task is provisional in memory only.
    faults.accept.wait_entered();

    let CommandAdmission::Replayed(retry) = rig.door.admit(&alice(), &ask("k-r2-1")) else {
        panic!("a retry meeting a provisional accept is answered at admission");
    };
    assert!(
        !matches!(retry, OperatorOutcome::Completed(_)),
        "a provisional accept is never a replayed success: {retry:?}"
    );
    assert_eq!(code_of(&retry), "ask_in_progress");

    // The write now fails: the first caller gets the typed log failure and nothing was queued.
    faults.accept.release();
    let SubmitOutcome::Completed(failed) = first.join().expect("first caller") else {
        panic!("the first ask finishes");
    };
    assert_eq!(code_of(&failed), "task_log_failed", "{failed:?}");
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(turns.runs.load(Ordering::SeqCst), 0, "rolled back: no turn");

    // Rollback is consistent: the same key is a clean first request now, and a real one.
    faults.fail_accept.store(false, Ordering::SeqCst);
    let SubmitOutcome::Completed(OperatorOutcome::Completed(second)) =
        maos_control::submit_and_wait(&*rig.port, &alice(), ask("k-r2-1"))
    else {
        panic!("the retry after a rolled-back accept is a fresh accept");
    };
    assert_eq!(second["replayed"], false, "{second}");
    wait_for("the one task's turn", || {
        turns.runs.load(Ordering::SeqCst) == 1
    });
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(turns.runs.load(Ordering::SeqCst), 1, "exactly one task");
}

#[test]
fn a_retry_while_the_completion_append_is_in_flight_is_pending_and_then_agrees_with_the_first_caller(
) {
    let rig = ask_rig();
    let (_tasks, turns) = install_log_tasks(&rig);
    rig.probe.completion.arm();
    rig.probe.fail_completion.store(true, Ordering::SeqCst);

    let port = Arc::clone(&rig.port);
    let first =
        std::thread::spawn(move || maos_control::submit_and_wait(&*port, &alice(), ask("k-r2-2")));
    // Barrier before the completion append: accepted, key row durable, receipt not.
    rig.probe.completion.wait_entered();

    let CommandAdmission::Replayed(during) = rig.door.admit(&alice(), &ask("k-r2-2")) else {
        panic!("a retry is answered at admission");
    };
    assert!(
        !matches!(during, OperatorOutcome::Completed(_)),
        "never Completed before the append outcome is known: {during:?}"
    );
    assert_eq!(code_of(&during), "ask_receipt_pending");

    // The append fails: the first caller's incomplete-receipt failure and the retry agree.
    rig.probe.completion.release();
    let SubmitOutcome::Completed(missing) = first.join().expect("first caller") else {
        panic!("the first ask finishes");
    };
    let OperatorOutcome::ReceiptMissing { operation_id, .. } = &missing else {
        panic!("typed incomplete receipt, got {missing:?}");
    };
    let CommandAdmission::Replayed(after) = rig.door.admit(&alice(), &ask("k-r2-2")) else {
        panic!("a retry is answered at admission");
    };
    assert_eq!(after, missing, "the retry names the first call's operation");
    assert!(
        matches!(&after, OperatorOutcome::ReceiptMissing { operation_id: id, .. } if id == operation_id)
    );
    wait_for("the one task's turn", || {
        turns.runs.load(Ordering::SeqCst) == 1
    });
    rig.drain();
    assert_eq!(turns.runs.load(Ordering::SeqCst), 1, "never a second task");
}

#[test]
fn an_unreadable_journal_after_restart_refuses_admission_and_enqueues_no_second_task() {
    let rig = ask_rig();
    let (first_tasks, first_turns, _) = install_gated_tasks(&rig);
    let SubmitOutcome::Completed(OperatorOutcome::Completed(first)) =
        maos_control::submit_and_wait(&*rig.port, &alice(), ask("k-r2-3"))
    else {
        panic!("the first ask is accepted");
    };
    let task_id = first["task_id"].as_str().expect("task id").to_owned();
    wait_for("the turn", || first_turns.runs.load(Ordering::SeqCst) == 1);
    rig.drain();

    // Restart: a registry with no memory; the journal cannot be read.
    first_tasks.shutdown();
    let (second_tasks, second_turns, faults) = install_gated_tasks(&rig);
    faults.fail_key_read.store(true, Ordering::SeqCst);

    // Admission refuses: unknown state is not a first request.
    let CommandAdmission::Replayed(refused) = rig.door.admit(&alice(), &ask("k-r2-3")) else {
        panic!("an unreadable journal is refused at admission");
    };
    assert_eq!(code_of(&refused), "task_log_unreadable", "{refused:?}");
    // The registry's own accept path refuses too (the door's lookup is not the only guard).
    assert_eq!(
        second_tasks
            .accept_admitted(&alice(), SPIRIT, "do it", Some("k-r2-3"), None, "op-x")
            .map(|accepted| accepted.task_id),
        Err(AcceptError::KeyUnreadable)
    );
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(
        second_turns.runs.load(Ordering::SeqCst),
        0,
        "no second task"
    );

    // 'Not found' is reserved for a successful read: once readable, the key finds its task.
    faults.fail_key_read.store(false, Ordering::SeqCst);
    let CommandAdmission::Replayed(OperatorOutcome::Completed(replayed)) =
        rig.door.admit(&alice(), &ask("k-r2-3"))
    else {
        panic!("a readable journal replays the earlier task");
    };
    assert_eq!(replayed["task_id"], task_id.as_str());
    assert_eq!(replayed["replayed"], true);
    assert_eq!(second_turns.runs.load(Ordering::SeqCst), 0);
}

/// The same refusal when the REAL `TaskLog` query fails (no wrapper fault): the journal's
/// table is unreadable after the restart, so the failure surfaces from inside `try_rows`.
#[test]
fn a_journal_whose_real_query_fails_after_restart_refuses_admission_and_enqueues_no_second_task() {
    let rig = ask_rig();
    let (first_tasks, first_turns) = install_log_tasks(&rig);
    let SubmitOutcome::Completed(OperatorOutcome::Completed(_)) =
        maos_control::submit_and_wait(&*rig.port, &alice(), ask("k-r2-4"))
    else {
        panic!("the first ask is accepted");
    };
    wait_for("the turn", || first_turns.runs.load(Ordering::SeqCst) == 1);
    rig.drain();

    first_tasks.shutdown();
    let (second_tasks, second_turns) = install_log_tasks(&rig);
    rig.db()
        .execute_batch("ALTER TABLE transparency_log RENAME TO transparency_log_unreadable")
        .expect("make the journal table unreadable");

    let CommandAdmission::Replayed(refused) = rig.door.admit(&alice(), &ask("k-r2-4")) else {
        panic!("an unreadable journal is refused at admission");
    };
    assert_eq!(code_of(&refused), "task_log_unreadable", "{refused:?}");
    assert_eq!(
        second_tasks
            .accept_admitted(&alice(), SPIRIT, "do it", Some("k-r2-4"), None, "op-y")
            .map(|accepted| accepted.task_id),
        Err(AcceptError::KeyUnreadable)
    );
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(
        second_turns.runs.load(Ordering::SeqCst),
        0,
        "no second task"
    );
}

/// Hands out a distinct task id per send; polling echoes the id.
struct Numbered(std::sync::atomic::AtomicUsize);

impl A2aOutboundPort for Numbered {
    fn send(&self, _peer: &str, _text: &str) -> OperatorOutcome {
        let n = self.0.fetch_add(1, Ordering::SeqCst);
        OperatorOutcome::Completed(serde_json::json!({"task_id": format!("peer-task-{n}")}))
    }
    fn poll(&self, peer: &str, task_id: &str) -> OperatorOutcome {
        OperatorOutcome::Completed(serde_json::json!({"peer": peer, "task_id": task_id}))
    }
}

#[test]
fn an_outbound_task_stays_pollable_by_its_sender_alone_beyond_any_in_memory_window() {
    let rig = sso_rig(
        [
            permit(&alice(), "a2a.send", "peer:p1"),
            permit(&bob(), "a2a.send", "peer:p1"),
        ]
        .concat(),
    );
    rig.door
        .set_a2a_outbound(Arc::new(Numbered(Default::default())));
    let send = |who: &maos_domain::ports::OperatorPrincipal| {
        let SubmitOutcome::Completed(OperatorOutcome::Completed(report)) =
            maos_control::submit_and_wait(
                &*rig.port,
                who,
                OperatorCommand::A2aSend {
                    peer: "p1".into(),
                    text: "hello".into(),
                },
            )
        else {
            panic!("the send completes");
        };
        report["task_id"].as_str().expect("task id").to_owned()
    };
    let alices = send(&alice());
    // Far more later sends than a process-local window could remember.
    let mut bobs = String::new();
    for _ in 0..1100 {
        bobs = send(&bob());
    }
    let polled = |who: &maos_domain::ports::OperatorPrincipal, task: &str| {
        rig.port.a2a_poll(who, "p1", task)
    };
    assert!(
        polled(&alice(), &alices).is_some(),
        "the sender still polls"
    );
    assert!(polled(&bob(), &bobs).is_some());
    assert!(polled(&bob(), &alices).is_none(), "another operator's task");
    assert!(polled(&alice(), &bobs).is_none(), "another operator's task");
    assert!(polled(&alice(), "never-sent").is_none());
}
