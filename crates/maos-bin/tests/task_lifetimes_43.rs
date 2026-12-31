//! Epic 43 retrospective F1 to F3 — a task's whole life across two starts of the Host: past result retention, and with
//! the task store alone put back to an earlier point.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use maos_bin::directed_task::{erase_offline, TaskLog, TaskRecord, TaskState, TaskStoreState};
use maos_bin::host_tasks::TasksSettings;
use maos_bin::task_boot::{open_and_import, TaskStoreBoot};
use maos_kernel_core::iac::transparency_log::TransparencyLogAdapter;
use maos_task_store::{
    AcceptRequest, Clock, Ended, Limits, Proposal, StoreError, StoredState, SystemClock, TaskStore,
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
        let store = self.retire_claims(ids);
        assert_eq!(store.sweep_expired().expect("sweep").tasks, ids.len());
    }

    /// The Host runs on past the replay window: the claims of `ids` retire.
    fn retire_claims(&self, ids: &[&str]) -> TaskStore {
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
        store
    }
}

fn copy_tree(from: &Path, to: &Path) {
    let _ = std::fs::remove_dir_all(to);
    std::fs::create_dir_all(to).expect("directory");
    std::fs::set_permissions(to, std::fs::metadata(from).expect("mode").permissions())
        .expect("directory mode");
    for entry in std::fs::read_dir(from).expect("read").map(Result::unwrap) {
        std::fs::copy(entry.path(), to.join(entry.file_name())).expect("copy");
    }
}

/// The start is refused because the store is older than the log.
fn assert_older(boot: TaskStoreBoot) {
    match boot.state {
        TaskStoreState::Refused(StoreError::OutOfStep(why)) => {
            assert!(why.contains("older than the log"), "{why}");
        }
        TaskStoreState::Refused(error) => panic!("refused for another reason: {error}"),
        TaskStoreState::Open(_) => panic!("the older store started"),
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

/// F2: the log knows the task was delivered, the store put back does not. The pump records the generation between the
/// marker and the delivery (`task_log_43_4.rs::the_log_knows_the_stores_generation_before_the_delivery`).
#[test]
fn a_store_put_back_to_before_a_dispatch_does_not_start() {
    let home = Home::new();
    let store = home.open();
    let id = home.accept(&store, "effect");
    let attempt = store
        .begin_attempt(&id)
        .expect("begin")
        .expect("an attempt");
    drop(store);
    // The narrowest case: the copy is taken between the attempt and its marker.
    let earlier = home.dir.path().join("earlier");
    copy_tree(&home.store_dir(), &earlier);

    let store = TaskStore::open(
        TasksSettings::default().store_config(&home.store_dir()),
        None,
        Arc::new(SystemClock),
    )
    .expect("open");
    assert!(store
        .mark_dispatching(&id, &attempt.attempt_id)
        .expect("marker"));
    home.log()
        .raise_store_generation(store.store_id(), store.commit_seq().expect("read"))
        .expect("record");
    drop(store);
    drop(home.open());

    copy_tree(&earlier, &home.store_dir());
    assert_older(home.boot());
}

/// F3: `forget` erased the answer, the store put back still holds it with its key. The task's claims have retired, so
/// they no longer say anything about it.
#[test]
fn a_store_put_back_to_before_a_forget_does_not_start() {
    let home = Home::new();
    let store = home.open();
    let id = home.accept(&store, "private");
    home.complete(&store, &id, "the forgotten answer");
    drop(store);
    let earlier = home.dir.path().join("earlier");
    copy_tree(&home.store_dir(), &earlier);

    let report = erase_offline(&home.home(), ACTOR, &home.log()).expect("forget");
    assert_eq!(report.erased, vec![id.clone()]);
    let store = home.open();
    assert_eq!(store.result_text(&id).ok().flatten(), None);
    drop(store);
    drop(home.retire_claims(&[&id]));
    drop(home.open());

    copy_tree(&earlier, &home.store_dir());
    assert_older(home.boot());
}

/// F3, the offline `forget`: it writes to the store, so an older store would catch up with the log by it and start.
#[test]
fn an_offline_forget_refuses_an_older_store() {
    let home = Home::new();
    let store = home.open();
    for text in ["first", "second"] {
        let id = home.accept(&store, text);
        home.complete(&store, &id, "an answer");
    }
    drop(store);
    let earlier = home.dir.path().join("earlier");
    copy_tree(&home.store_dir(), &earlier);
    erase_offline(&home.home(), ACTOR, &home.log()).expect("forget");

    copy_tree(&earlier, &home.store_dir());
    let again = erase_offline(&home.home(), ACTOR, &home.log());
    assert!(matches!(again, Err(StoreError::OutOfStep(_))), "{again:?}");
    assert_older(home.boot());
}

/// A root without the Host file writes no `store_opened` claim, and its tasks' claims retire. The log still knows the
/// store: neither a new one nor another one takes its place.
#[test]
fn a_store_the_log_knows_only_by_its_generation_is_not_replaced() {
    let home = Home::new();
    let store = home.open();
    home.log()
        .raise_store_generation(store.store_id(), 0)
        .expect("record");
    drop(store);
    std::fs::remove_dir_all(home.store_dir()).expect("remove");
    let refused = |boot: TaskStoreBoot, what: &str| match boot.state {
        TaskStoreState::Refused(StoreError::OutOfStep(why)) => {
            assert!(why.contains(what), "{why}");
        }
        TaskStoreState::Refused(error) => panic!("refused for another reason: {error}"),
        TaskStoreState::Open(_) => panic!("the store was replaced"),
    };
    refused(home.boot(), "there is none");

    // Another store, sealed under the same key: only its identity differs.
    let other = Home::new();
    std::fs::create_dir_all(other.home()).expect("directory");
    copy_tree(&home.home().join("secrets"), &other.home().join("secrets"));
    drop(other.open());
    copy_tree(&other.store_dir(), &home.store_dir());
    refused(home.boot(), "the log names task store");
}

/// F4: the log alone is put back to before the task's end. The store holds the end as logged, so the missing row would
/// never be written again.
#[test]
fn a_log_put_back_to_before_an_end_does_not_start() {
    let home = Home::new();
    let store = home.open();
    let id = home.accept(&store, "ended");
    drop(store);
    let earlier = home.dir.path().join("earlier");
    copy_tree(&home.home().join("audit"), &earlier);
    let store = home.open();
    home.complete(&store, &id, "an answer");
    drop(store);
    drop(home.open());

    copy_tree(&earlier, &home.home().join("audit"));
    match home.boot().state {
        TaskStoreState::Refused(StoreError::OutOfStep(why)) => {
            assert!(
                why.contains("the log is older") && why.contains("the end"),
                "{why}"
            );
        }
        TaskStoreState::Refused(error) => panic!("refused for another reason: {error}"),
        TaskStoreState::Open(_) => panic!("the log without the end started"),
    }
}

/// F10: the database is gone and its marker, or the log, still names it: what the tasks hold is somewhere else, and a
/// `forget` must not say that nothing is left. A home that never had a store has nothing to erase.
#[test]
fn an_offline_forget_does_not_call_a_missing_store_empty() {
    let fresh = Home::new();
    let report = erase_offline(&fresh.home(), ACTOR, &fresh.log()).expect("nothing to erase");
    assert!(report.erased.is_empty() && report.pending.is_empty());

    let home = Home::new();
    let store = home.open();
    home.accept(&store, "somewhere");
    drop(store);
    std::fs::remove_file(home.store_dir().join(maos_task_store::DB_FILE)).expect("lose it");
    let refused = erase_offline(&home.home(), ACTOR, &home.log());
    assert!(
        matches!(refused, Err(StoreError::OutOfStep(_))),
        "{refused:?}"
    );
    std::fs::remove_dir_all(home.store_dir()).expect("lose the marker too");
    let refused = erase_offline(&home.home(), ACTOR, &home.log());
    assert!(
        matches!(refused, Err(StoreError::OutOfStep(_))),
        "{refused:?}"
    );
}
