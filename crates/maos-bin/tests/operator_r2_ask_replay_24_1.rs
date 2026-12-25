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
//! * `operator_door.rs`, `replayed_ask`: `        if writing {` → `        if false {` — red:
//!   `a_failed_accept_row_ends_the_committed_task_once_and_the_key_replays_it` and
//!   `a_retry_after_a_failed_completion_append_succeeds_by_its_own_row`.
//! * `directed_task.rs`, `AcceptError::from_store`: map `Fenced` to `Conflict` — red:
//!   `a_store_that_is_not_open_refuses_the_ask_and_queues_nothing`.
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
fn a_failed_accept_row_ends_the_committed_task_once_and_the_key_replays_it() {
    let rig = ask_rig();
    let (_tasks, turns, faults) = install_gated_tasks(&rig);
    faults.accept.arm();
    faults.fail_accept.store(true, Ordering::SeqCst);

    let port = Arc::clone(&rig.port);
    let first =
        std::thread::spawn(move || maos_control::submit_and_wait(&*port, &alice(), ask("k-r2-1")));
    // Barrier AT the first ask's accept-row write: the task is already committed in the store.
    faults.accept.wait_entered();

    // The row write now fails: the first caller gets the typed log failure and the task is ended
    // `accept_audit_unavailable` without a turn.
    faults.accept.release();
    let SubmitOutcome::Completed(failed) = first.join().expect("first caller") else {
        panic!("the first ask finishes");
    };
    assert_eq!(code_of(&failed), "task_log_failed", "{failed:?}");
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(turns.runs.load(Ordering::SeqCst), 0, "never delivered");

    // Design change (Story 43.3): the committed task is not rolled back. The same key within the
    // window is that ended task, not a second one.
    faults.fail_accept.store(false, Ordering::SeqCst);
    let SubmitOutcome::Completed(OperatorOutcome::Completed(second)) =
        maos_control::submit_and_wait(&*rig.port, &alice(), ask("k-r2-1"))
    else {
        panic!("the retry of an ended task is a replay");
    };
    assert_eq!(second["replayed"], true, "{second}");
    assert_eq!(second["state"], "failed", "{second}");
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(turns.runs.load(Ordering::SeqCst), 0, "still no turn");
}

#[test]
fn a_retry_after_a_failed_completion_append_succeeds_by_its_own_row() {
    let rig = ask_rig();
    let (_tasks, turns) = install_log_tasks(&rig);
    rig.probe.completion.arm();
    rig.probe.fail_completion.store(true, Ordering::SeqCst);

    let port = Arc::clone(&rig.port);
    let first =
        std::thread::spawn(move || maos_control::submit_and_wait(&*port, &alice(), ask("k-r2-2")));
    // Barrier before the completion append: accepted, receipt not durable. A concurrent retry
    // cannot be dispatched here: commands for one Spirit are serialised by the door.
    rig.probe.completion.wait_entered();
    // The append fails: the first caller gets the typed incomplete-receipt failure.
    rig.probe.completion.release();
    let SubmitOutcome::Completed(missing) = first.join().expect("first caller") else {
        panic!("the first ask finishes");
    };
    let OperatorOutcome::ReceiptMissing { operation_id, .. } = &missing else {
        panic!("typed incomplete receipt, got {missing:?}");
    };
    // Design change (Story 43.3): the original never wrote its row and is no longer pending, so
    // the retry succeeds through its OWN completion row, which names the original operation.
    rig.probe.fail_completion.store(false, Ordering::SeqCst);
    let SubmitOutcome::Completed(OperatorOutcome::Completed(retry)) =
        maos_control::submit_and_wait(&*rig.port, &alice(), ask("k-r2-2"))
    else {
        panic!("the retry succeeds");
    };
    assert_eq!(retry["replayed"], true, "{retry}");
    assert_eq!(retry["operation_id"], operation_id.as_str(), "{retry}");
    wait_for("the one task's turn", || {
        turns.runs.load(Ordering::SeqCst) == 1
    });
    rig.drain();
    assert_eq!(turns.runs.load(Ordering::SeqCst), 1, "never a second task");
}

/// A store that is not open (fenced, unreadable) refuses the ask with its typed code and queues
/// nothing; absence of a key is never inferred from it.
#[test]
fn a_store_that_is_not_open_refuses_the_ask_and_queues_nothing() {
    use maos_bin::directed_task::{DirectedTasks, TaskLimits, TaskStoreState};
    use maos_task_store::StoreError;
    for (error, code) in [
        (
            StoreError::Fenced {
                reason: "planted".into(),
            },
            "task_store_fenced",
        ),
        (
            StoreError::Unavailable("unreadable".into()),
            "task_store_unavailable",
        ),
    ] {
        let rig = ask_rig();
        let host = Arc::new(LogHost {
            log: maos_bin::directed_task::TaskLog::new(Arc::clone(&rig.world.transparency_log)),
        });
        let tasks = DirectedTasks::new(host, TaskStoreState::Refused(error), TaskLimits::default());
        let turns = Arc::new(Turns::default());
        tasks.register(SPIRIT, turns.clone());
        rig.door.set_directed_tasks(Arc::clone(&tasks));

        let SubmitOutcome::Completed(refused) =
            maos_control::submit_and_wait(&*rig.port, &alice(), ask("k-r2-3"))
        else {
            panic!("the ask finishes");
        };
        assert_eq!(code_of(&refused), code, "{refused:?}");
        if code == "task_store_fenced" {
            // A fence raised after the commit can leave the task committed: the refusal does not claim otherwise.
            let OperatorOutcome::Failed { detail, .. } = &refused else {
                panic!("a typed failure, got {refused:?}");
            };
            assert!(detail.contains("may exist"), "{detail}");
            assert!(!detail.contains("nothing was queued"), "{detail}");
        }
        assert_eq!(
            tasks
                .accept_admitted(&alice(), SPIRIT, "do it", Some("k-r2-3"), None, "op-x")
                .map(|accepted| accepted.task_id),
            Err(AcceptError::Store { code })
        );
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(turns.runs.load(Ordering::SeqCst), 0, "nothing was queued");
    }
}

/// An identical retry of a committed ask is answered with its original task whatever the Spirit's state is now (paused, unloaded), for
/// the same actor only: another actor's key lookup never sees it, and a new key on a paused Spirit is still refused.
#[test]
fn an_identical_retry_is_answered_while_the_spirit_is_paused_for_its_own_actor_only() {
    let rig = sso_rig(
        [
            permit(&alice(), "task.ask", &format!("spirit:{SPIRIT}")),
            permit(&bob(), "task.ask", &format!("spirit:{SPIRIT}")),
            permit(&alice(), "spirit.pause", &format!("spirit:{SPIRIT}")),
            permit(&alice(), "spirit.unload", &format!("spirit:{SPIRIT}")),
        ]
        .concat(),
    );
    let (_tasks, turns) = install_log_tasks(&rig);
    let SubmitOutcome::Completed(OperatorOutcome::Completed(first)) =
        maos_control::submit_and_wait(&*rig.port, &alice(), ask("k-paused"))
    else {
        panic!("the first ask is accepted");
    };
    wait_for("the one turn", || turns.runs.load(Ordering::SeqCst) == 1);
    let SubmitOutcome::Completed(OperatorOutcome::Completed(_)) = maos_control::submit_and_wait(
        &*rig.port,
        &alice(),
        OperatorCommand::Pause {
            spirit_id: SPIRIT.into(),
        },
    ) else {
        panic!("the Spirit pauses");
    };

    let SubmitOutcome::Completed(OperatorOutcome::Completed(retry)) =
        maos_control::submit_and_wait(&*rig.port, &alice(), ask("k-paused"))
    else {
        panic!("the retry is answered although the Spirit is paused");
    };
    assert_eq!(retry["replayed"], true, "{retry}");
    assert_eq!(retry["task_id"], first["task_id"], "{retry}");
    assert_eq!(retry["operation_id"], first["operation_id"], "{retry}");

    // A key nobody used is a new ask and meets the paused Spirit; another actor's own key does not see alice's task.
    for (who, key) in [(alice(), "k-new"), (bob(), "k-paused")] {
        let SubmitOutcome::Completed(refused) =
            maos_control::submit_and_wait(&*rig.port, &who, ask(key))
        else {
            panic!("the ask finishes");
        };
        assert_eq!(code_of(&refused), "spirit_not_running", "{refused:?}");
    }

    // Unloaded, the retry is still its task: the key is formed from the Spirit's name, not from a loaded Spirit.
    let SubmitOutcome::Completed(OperatorOutcome::Completed(_)) = maos_control::submit_and_wait(
        &*rig.port,
        &alice(),
        OperatorCommand::Unload {
            spirit_id: SPIRIT.into(),
        },
    ) else {
        panic!("the Spirit unloads");
    };
    let SubmitOutcome::Completed(OperatorOutcome::Completed(gone)) =
        maos_control::submit_and_wait(&*rig.port, &alice(), ask("k-paused"))
    else {
        panic!("the retry is answered although the Spirit is unloaded");
    };
    assert_eq!(gone["task_id"], first["task_id"], "{gone}");
    assert_eq!(turns.runs.load(Ordering::SeqCst), 1, "no second turn");
}

/// A task read on a store that cannot be read is the store's typed code, never "no such task": a poller must not
/// conclude the task is gone.
#[test]
fn a_task_read_on_an_unreadable_store_is_the_stores_code_not_not_found() {
    use maos_bin::directed_task::{DirectedTasks, TaskLimits, TaskStoreState};
    use maos_task_store::StoreError;
    let rig = ask_rig();
    let host = Arc::new(LogHost {
        log: maos_bin::directed_task::TaskLog::new(Arc::clone(&rig.world.transparency_log)),
    });
    let tasks = DirectedTasks::new(
        host,
        TaskStoreState::Refused(StoreError::Fenced {
            reason: "planted".into(),
        }),
        TaskLimits::default(),
    );
    rig.door.set_directed_tasks(Arc::clone(&tasks));
    assert_eq!(
        rig.port.task_status(&alice(), "01JANYTASK0000000000000000"),
        Err("task_store_fenced".to_owned())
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
