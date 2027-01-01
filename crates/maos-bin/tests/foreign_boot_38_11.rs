#![cfg(all(target_os = "linux", feature = "network"))]

//! Story 38.5 / 38.11 — installed boot starts an accepted ACP member: a pid, its run, its task runner. A directed
//! task reaches the agent as one session and ends in the task store; a run that cannot start leaves no pid. The
//! container runtime is a stub whose `start` runs the real shim.

#[path = "support/foreign_38_2.rs"]
mod foreign;
#[path = "support/foreign_host_38.rs"]
mod rig;

#[path = "support/foreign_root_38.rs"]
mod root;

use std::sync::Arc;

use maos_bin::directed_task::{DirectedTasks, TaskLimits, TaskState};
use maos_bin::launch_preflight::Outcome;
use maos_kernel_core::security::sandbox::SpawnError;

use root::{finished, operator_actor, stub_spawn, task_store, Journal, Root};

#[tokio::test(flavor = "multi_thread")]
async fn boot_starts_an_accepted_agent_and_a_directed_task_completes_on_it() {
    let root = Root::new();
    let host = root.host(stub_spawn(&root.rig.path("")));
    let (_store, store) = task_store();
    let tasks = DirectedTasks::new(Arc::new(Journal::default()), store, TaskLimits::default());
    let spirits = root.boot(&host, &tasks).await;

    assert_eq!(spirits.refusal_code("agent"), None);
    assert_eq!(spirits.dispositions()["agent"].outcome, Outcome::Accepted);
    let pid = root.world.scheduler.resolve_pid("agent").expect("a pid");
    assert_eq!(root.world.pids.read().unwrap().get("agent"), Some(&pid));
    assert!(tasks.is_directable("agent"));

    let registry = Arc::clone(&tasks);
    let record = tokio::task::spawn_blocking(move || {
        let accepted = registry
            .accept(&operator_actor(), "agent", "say it", None, None)
            .unwrap();
        finished(&registry, &accepted.task_id)
    })
    .await
    .unwrap();
    assert_eq!(record.state, TaskState::Completed, "{record:?}");

    spirits.join().await;
    let calls = std::fs::read_to_string(root.rig.path("container/calls")).unwrap();
    assert!(
        calls.contains("rm "),
        "the run's container is removed:\n{calls}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_that_cannot_start_refuses_the_member_and_leaves_no_pid() {
    let root = Root::new();
    let host = root.host(Arc::new(|_, _, _, _| {
        Err(SpawnError::SandboxSetup("the runtime refused".into()))
    }));
    let (_store, store) = task_store();
    let tasks = DirectedTasks::new(Arc::new(Journal::default()), store, TaskLimits::default());
    let spirits = root.boot(&host, &tasks).await;

    assert!(spirits.refusal_code("agent").is_some());
    assert_eq!(spirits.dispositions()["agent"].outcome, Outcome::Refused);
    assert_eq!(root.world.scheduler.resolve_pid("agent"), None);
    assert!(root.world.pids.read().unwrap().is_empty());
    assert!(!tasks.is_directable("agent"));
    spirits.join().await;
}

/// A Host without a component engine that admits no foreign agent starts nothing for its installed members that it did
/// not start before.
#[test]
fn the_installed_root_is_armed_for_an_engine_or_for_foreign_agents_only() {
    use maos_bin::supervision::installed_root_needed;
    assert!(!installed_root_needed(true, false, false));
    assert!(installed_root_needed(true, false, true));
    assert!(installed_root_needed(true, true, false));
    assert!(!installed_root_needed(false, true, true));
}
