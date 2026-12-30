//! Epic 43 retrospective F1 — a task's whole life across two starts of the Host, past result retention: the next start
//! does not take the Host's own expired tasks for tasks an older binary accepted.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use maos_bin::directed_task::{TaskLog, TaskRecord, TaskState, TaskStoreState};
use maos_bin::host_tasks::TasksSettings;
use maos_bin::task_boot::{open_and_import, TaskStoreBoot};
use maos_kernel_core::iac::transparency_log::TransparencyLogAdapter;
use maos_task_store::{
    AcceptRequest, Clock, Ended, Limits, Proposal, StoredState, SystemClock, TaskStore,
};

const ACTOR: &str = "op:alice";
const DAY_NS: i64 = 24 * 3600 * 1_000_000_000;

/// The system clock, `days` later.
struct Later {
    days: i64,
}

impl Clock for Later {
    fn now_ns(&self) -> i64 {
        SystemClock.now_ns() + self.days * DAY_NS
    }
}

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("temp dir"),
        }
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("maos")
    }

    fn store_dir(&self) -> PathBuf {
        self.home().join(maos_task_store::STORE_DIR)
    }

    fn log(&self) -> TaskLog {
        let audit = self.home().join("audit");
        std::fs::create_dir_all(&audit).expect("audit directory");
        TaskLog::new(Arc::new(
            TransparencyLogAdapter::open(&audit.join("transparency.sqlite"), 0x43_16)
                .expect("the log"),
        ))
    }

    /// What a start of the Host does with this home's store and log.
    fn boot(&self) -> TaskStoreBoot {
        let log = self.log();
        open_and_import(
            Some(&self.home()),
            &TasksSettings::default(),
            None,
            Arc::new(maos_kernel_core::security::RingCryptoProvider),
            Some(&log),
            Duration::ZERO,
        )
    }

    fn open(&self) -> Arc<TaskStore> {
        match self.boot().state {
            TaskStoreState::Open(store) => store,
            TaskStoreState::Refused(error) => panic!("a healthy home opens: {error}"),
        }
    }

    /// A task committed, with its acceptance row and claim in the log and its marker set: it waits for its Spirit.
    fn accept(&self, store: &TaskStore, text: &str) -> String {
        let id = store
            .accept(&AcceptRequest {
                origin: "door",
                actor: ACTOR,
                spirit_id: "probe",
                text,
                requires_assertion: false,
                class_id: "installed.probe",
                operation_id: &format!("op-{text}"),
                key: None,
                limits: Limits::default(),
            })
            .expect("commit")
            .task_id;
        assert!(self
            .log()
            .write_accepted(&row(&id, TaskState::Queued), 0)
            .is_ok());
        store.mark_acceptance_logged(&id).expect("marker");
        id
    }

    /// The task is dispatched and answered, and its terminal row and claim are in the log.
    fn complete(&self, store: &TaskStore, id: &str, answer: &str) {
        let attempt = store.begin_attempt(id).expect("begin").expect("an attempt");
        assert!(store
            .mark_dispatching(id, &attempt.attempt_id)
            .expect("marker"));
        let ended = store
            .terminalize(
                id,
                &attempt.attempt_id,
                &Proposal {
                    state: StoredState::Completed,
                    reason: None,
                    halt: None,
                    result: Some(answer.to_owned()),
                },
            )
            .expect("end");
        assert!(matches!(ended, Ended::Won(_)));
        assert!(self
            .log()
            .write_terminal(&row(id, TaskState::Completed), 0)
            .is_ok());
        store.mark_terminal_logged(id).expect("marker");
    }

    /// The Host runs on past result retention: claims retire, then the sweep removes what is due.
    fn run_past_retention(&self, ids: &[&str]) {
        let store = TaskStore::open(
            TasksSettings::default().store_config(&self.store_dir()),
            None,
            Arc::new(Later { days: 31 }),
        )
        .expect("open");
        for id in ids {
            store.begin_claim_retirement(id).expect("step 1");
            self.log().retire_claims(id, 0).expect("step 2");
            store.finish_claim_retirement(id).expect("step 3");
        }
        assert_eq!(store.sweep_expired().expect("sweep").tasks, ids.len());
    }
}

fn row(id: &str, state: TaskState) -> TaskRecord {
    let now = u64::try_from(SystemClock.now_ns()).expect("after 1970");
    TaskRecord {
        task_id: id.to_owned(),
        spirit_id: "probe".to_owned(),
        origin: "door".to_owned(),
        actor: ACTOR.to_owned(),
        state,
        result: None,
        halt: None,
        reason: None,
        accepted_ns: now,
        ended_ns: (state == TaskState::Completed).then_some(now),
        operation_id: Some("op".to_owned()),
        replay_until_ns: None,
    }
}

/// F1, the newest task: retention keeps its ledger row, because the commit sequence must not go back.
#[test]
fn a_start_after_the_newest_task_expired_opens_the_store() {
    let home = Home::new();
    let store = home.open();
    let id = home.accept(&store, "only");
    home.complete(&store, &id, "answer");
    drop(store);
    home.run_past_retention(&[&id]);

    let boot = home.boot();
    if let TaskStoreState::Refused(error) = &boot.state {
        panic!("the store is refused at every start: {error}");
    }
    assert!(boot.import.legacy_writer_detected.is_empty());
}

/// F1, an older task: retention removes its ledger row too.
#[test]
fn a_start_after_retention_does_not_take_this_hosts_tasks_for_an_older_binarys() {
    let home = Home::new();
    let store = home.open();
    let old = home.accept(&store, "old");
    home.complete(&store, &old, "answer");
    let newest = home.accept(&store, "newest");
    drop(store);
    home.run_past_retention(&[&old]);

    let boot = home.boot();
    let TaskStoreState::Open(store) = &boot.state else {
        panic!("the store opens");
    };
    assert_eq!(
        boot.import.legacy_writer_detected,
        Vec::<String>::new(),
        "no older binary ran"
    );
    assert!(store.task(&old).expect("read").is_none(), "it expired");
    assert!(store.task(&newest).expect("read").is_some());
}
