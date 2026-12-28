//! Story 43.3 — task intake through the sealed task store, in-process: the one accept path, the
//! typed conflict, the original task and operation id on a retry, the replay window on both sides,
//! the refusals of a store that cannot open, log before deliver, and the interim boot rule.
//!
//! The real Host boot (open once, legacy import, the graded crash cases) is `tests/task_crash/`.

#![forbid(unsafe_code)]

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use maos_bin::directed_task::{
    AcceptError, DirectedTasks, RowError, RowWrite, RunFailure, SpiritRunState, TaskHalt, TaskHost,
    TaskLimits, TaskRecord, TaskRunner, TaskState, TaskStoreState,
};
use maos_task_store::{Clock, SealKeys, StoreConfig, StoreError, StoredState, TaskStore};

const DAY_NS: i64 = 86_400_000_000_000;

fn operator() -> maos_domain::ports::OperatorPrincipal {
    maos_domain::ports::OperatorPrincipal::single_bearer(
        maos_domain::ports::BearerAdmission::after_constant_time_match(),
    )
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The kernel stand-in: it keeps the rows it is asked to write and fails the accept row on demand.
#[derive(Default)]
struct Host {
    rows: Mutex<Vec<String>>,
    replies: Mutex<std::collections::HashMap<String, String>>,
    fail_accept: AtomicBool,
}

impl Host {
    fn rows(&self) -> Vec<String> {
        self.rows.lock().unwrap().clone()
    }
}

impl TaskHost for Host {
    fn spirit_state(&self, _spirit_id: &str) -> SpiritRunState {
        SpiritRunState::Running
    }
    fn now_ns(&self) -> u64 {
        1
    }
    /// Append once, as the log's claim does: a second call for the same task is `AlreadyExists`.
    fn write_accepted(&self, record: &TaskRecord) -> Result<RowWrite, RowError> {
        if self.fail_accept.load(Ordering::SeqCst) {
            return Err(RowError::Unavailable("injected accept row failure".into()));
        }
        let row = format!("accepted {}", record.task_id);
        let mut rows = self.rows.lock().unwrap();
        if rows.contains(&row) {
            return Ok(RowWrite::AlreadyExists);
        }
        rows.push(row);
        Ok(RowWrite::Written)
    }
    fn write_terminal(&self, record: &TaskRecord) -> Result<RowWrite, RowError> {
        let row = format!("terminal {} {}", record.task_id, record.state.as_str());
        let mut rows = self.rows.lock().unwrap();
        if rows.contains(&row) {
            return Ok(RowWrite::AlreadyExists);
        }
        rows.push(row);
        Ok(RowWrite::Written)
    }
    fn write_store_opened(&self, _store_id: &str) -> Result<RowWrite, RowError> {
        Ok(RowWrite::Written)
    }
    fn retire_claims(&self, _task_id: &str, _spirit_id: &str) -> Result<usize, RowError> {
        Ok(0)
    }
    fn reply_result(&self, attempt_id: &str) -> Option<(String, u64)> {
        Some((self.replies.lock().unwrap().get(attempt_id)?.clone(), 2))
    }
    fn orphan_row(&self, _attempt_id: &str) -> bool {
        false
    }
    fn halt_since(&self, _spirit_id: &str, _since_ns: u64) -> Option<TaskHalt> {
        None
    }
}

/// Answers at once, or holds the turn until released; counts turns.
struct Turns {
    host: Arc<Host>,
    runs: AtomicUsize,
    hold: AtomicBool,
}

impl TaskRunner for Turns {
    fn run(
        &self,
        task_id: [u8; 16],
        text: &str,
        _assertion: Option<&maos_control::Assertion>,
    ) -> Result<String, RunFailure> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        while self.hold.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let answer = format!("answer to {text}");
        self.host
            .replies
            .lock()
            .unwrap()
            .insert(ulid::Ulid::from_bytes(task_id).to_string(), answer.clone());
        Ok(answer)
    }
}

struct ManualClock(AtomicI64);

impl Clock for ManualClock {
    fn now_ns(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

fn keys() -> SealKeys {
    let kms = maos_secrets::LocalMasterKeyKms::from_master_key(&[5u8; 32]).expect("master key");
    SealKeys::new(
        Arc::new(kms),
        Arc::new(maos_kernel_core::security::RingCryptoProvider),
        "test:intake",
    )
}

fn open_store(dir: &std::path::Path, clock: &Arc<ManualClock>) -> Arc<TaskStore> {
    Arc::new(
        TaskStore::open(
            StoreConfig::new(dir.join("tasks")),
            Some(keys()),
            Arc::clone(clock) as Arc<dyn Clock>,
        )
        .expect("open the store"),
    )
}

struct World {
    _dir: tempfile::TempDir,
    clock: Arc<ManualClock>,
    store: Arc<TaskStore>,
    host: Arc<Host>,
    turns: Arc<Turns>,
    tasks: Arc<DirectedTasks>,
}

fn world(hold: bool) -> World {
    let dir = tempfile::tempdir().expect("temp dir");
    let clock = Arc::new(ManualClock(AtomicI64::new(1_000 * DAY_NS)));
    let store = open_store(dir.path(), &clock);
    let host = Arc::new(Host::default());
    let turns = Arc::new(Turns {
        host: Arc::clone(&host),
        runs: AtomicUsize::new(0),
        hold: AtomicBool::new(hold),
    });
    let tasks = DirectedTasks::new(
        host.clone(),
        TaskStoreState::Open(Arc::clone(&store)),
        TaskLimits {
            orphan_grace: Duration::ZERO,
            ..TaskLimits::default()
        },
    );
    tasks.register("probe", turns.clone());
    World {
        _dir: dir,
        clock,
        store,
        host,
        turns,
        tasks,
    }
}

fn finished(tasks: &Arc<DirectedTasks>, id: &str) -> TaskRecord {
    wait_until("the task to end", || {
        tasks
            .get(id)
            .unwrap()
            .is_some_and(|record| !matches!(record.state, TaskState::Queued | TaskState::Running))
    });
    tasks.get(id).unwrap().unwrap()
}

/// R4: a changed request under a known key is a typed conflict and is never answered with the earlier
/// task's result; an unreadable or fenced store refuses the ask and queues nothing.
#[test]
fn changed_request_conflicts_and_unreadable_refuses() {
    let w = world(false);
    let first = w
        .tasks
        .accept(&operator(), "probe", "text A", Some("K"), None)
        .expect("accept");
    let conflict = w
        .tasks
        .accept(&operator(), "probe", "text B", Some("K"), None)
        .expect_err("a changed request under the same key");
    assert_eq!(conflict, AcceptError::Conflict);
    assert_eq!(
        finished(&w.tasks, &first.task_id).result.as_deref(),
        Some("answer to text A")
    );
    assert_eq!(
        w.store.ledger().unwrap().len(),
        1,
        "the conflict created no task"
    );

    // A2A: the same message id with another body is the same conflict (the listener maps it to InvalidParams).
    let peer = w
        .tasks
        .accept_peer("acme", "probe", "hello", Some("msg-1"))
        .expect("peer accept");
    assert_eq!(
        w.tasks
            .accept_peer("acme", "probe", "hello, changed", Some("msg-1")),
        Err(AcceptError::Conflict)
    );
    assert!(
        w.tasks
            .accept_peer("acme", "probe", "hello", Some("msg-1"))
            .expect("retry")
            .replayed
    );
    assert_eq!(
        w.tasks.get_for_peer("other-peer", &peer.task_id).unwrap(),
        None,
        "another peer cannot read it"
    );

    // A store that is not open refuses with its typed code, whichever way it failed, and queues nothing.
    for (error, code) in [
        (
            StoreError::Unavailable("unreadable".into()),
            "task_store_unavailable",
        ),
        (
            StoreError::Fenced {
                reason: "planted".into(),
            },
            "task_store_fenced",
        ),
        (
            StoreError::SealUnavailable("no key".into()),
            "task_seal_unavailable",
        ),
    ] {
        let refused = DirectedTasks::new(
            Arc::new(Host::default()),
            TaskStoreState::Refused(error),
            TaskLimits::default(),
        );
        refused.register(
            "probe",
            Arc::new(Turns {
                host: Arc::new(Host::default()),
                runs: AtomicUsize::new(0),
                hold: AtomicBool::new(false),
            }),
        );
        assert_eq!(
            refused.accept(&operator(), "probe", "never queued", Some("K"), None),
            Err(AcceptError::Store { code })
        );
        assert_eq!(refused.counts().queued, 0);
        assert!(
            refused.get("any").is_err(),
            "an unreadable store never reads as 'no such task'"
        );
    }
}

#[test]
fn an_identical_retry_returns_the_original_task_operation_id_and_window() {
    let w = world(false);
    let first = w
        .tasks
        .accept_admitted(
            &operator(),
            "probe",
            "the question",
            Some("K"),
            None,
            "op-first",
        )
        .expect("accept");
    assert!(!first.replayed);
    assert_eq!(first.operation_id, "op-first");
    w.tasks.release(&first.task_id);
    let done = finished(&w.tasks, &first.task_id);
    assert_eq!(done.operation_id.as_deref(), Some("op-first"));
    let window = done
        .replay_until_ns
        .expect("an ended task publishes its window");
    assert_eq!(
        window,
        done.ended_ns.unwrap() + 7 * DAY_NS as u64,
        "the default window is seven days"
    );

    let retry = w
        .tasks
        .accept_admitted(
            &operator(),
            "probe",
            "the question",
            Some("K"),
            None,
            "op-retry",
        )
        .expect("retry");
    assert!(retry.replayed);
    assert_eq!(
        (retry.task_id.as_str(), retry.operation_id.as_str()),
        (first.task_id.as_str(), "op-first")
    );
    assert_eq!(
        (retry.state, retry.replay_until_ns),
        (TaskState::Completed, Some(window))
    );
    assert_eq!(
        w.turns.runs.load(Ordering::SeqCst),
        1,
        "a retry delivers nothing"
    );

    // Past the window the key is a new request by design.
    w.clock.0.fetch_add(7 * DAY_NS + 1, Ordering::SeqCst);
    let late = w
        .tasks
        .accept_admitted(
            &operator(),
            "probe",
            "the question",
            Some("K"),
            None,
            "op-late",
        )
        .expect("late retry");
    assert!(!late.replayed);
    assert_ne!(late.task_id, first.task_id);
}

#[test]
fn a_live_task_keeps_its_key_past_the_window() {
    let w = world(true);
    let first = w
        .tasks
        .accept(&operator(), "probe", "slow", Some("K"), None)
        .expect("accept");
    wait_until("the turn to start", || {
        w.turns.runs.load(Ordering::SeqCst) == 1
    });
    w.clock.0.fetch_add(8 * DAY_NS, Ordering::SeqCst);
    let retry = w
        .tasks
        .accept(&operator(), "probe", "slow", Some("K"), None)
        .expect("day eight");
    assert!(
        retry.replayed,
        "a running task is the original, not a second task"
    );
    assert_eq!(retry.task_id, first.task_id);
    assert_eq!(retry.state, TaskState::Running);
    assert_eq!(
        retry.replay_until_ns, None,
        "a live task publishes no window"
    );
    assert_eq!(w.store.ledger().unwrap().len(), 1);
    w.turns.hold.store(false, Ordering::SeqCst);
    assert_eq!(
        finished(&w.tasks, &first.task_id).state,
        TaskState::Completed
    );
}

/// Log before deliver (I2): the accept row follows the store commit and precedes the turn; a task whose
/// accept row cannot be written is ended `accept_audit_unavailable` and never delivered.
#[test]
fn the_accept_row_precedes_delivery_and_a_failed_row_ends_the_task_undelivered() {
    let w = world(false);
    let ok = w
        .tasks
        .accept(&operator(), "probe", "fine", None, None)
        .expect("accept");
    finished(&w.tasks, &ok.task_id);
    let rows = w.host.rows();
    assert_eq!(
        rows.first().map(String::as_str),
        Some(format!("accepted {}", ok.task_id).as_str())
    );

    w.host.fail_accept.store(true, Ordering::SeqCst);
    let refused = w
        .tasks
        .accept(&operator(), "probe", "never delivered", Some("K2"), None);
    assert!(matches!(refused, Err(AcceptError::Log(_))), "{refused:?}");
    let view = w.store.non_terminal().expect("read").len();
    assert_eq!(view, 0, "nothing stays queued");
    let ended = w
        .store
        .ledger()
        .unwrap()
        .into_iter()
        .find(|row| row.terminal_code.as_deref() == Some("failed:accept_audit_unavailable"));
    assert!(ended.is_some(), "the task was ended with its typed reason");
    assert_eq!(
        w.turns.runs.load(Ordering::SeqCst),
        1,
        "only the first task was delivered"
    );
}

/// The interim boot rule (until story 43.8): a task left running is failed `interrupted_effect_unknown`
/// and never redelivered; a task that never started runs once.
#[test]
fn the_interim_boot_rule_fails_running_and_runs_accepted_once() {
    let dir = tempfile::tempdir().expect("temp dir");
    let clock = Arc::new(ManualClock(AtomicI64::new(1_000 * DAY_NS)));
    let (running_id, queued_id) = {
        let store = open_store(dir.path(), &clock);
        let request = |text: &'static str| maos_task_store::AcceptRequest {
            origin: "door",
            actor: "op:alice",
            spirit_id: "probe",
            text,
            requires_assertion: false,
            class_id: "installed.probe",
            operation_id: "op",
            key: None,
            limits: maos_task_store::Limits::default(),
        };
        let running = store.accept(&request("was running")).expect("accept");
        let queued = store.accept(&request("never started")).expect("accept");
        store
            .mark_acceptance_logged(&running.task_id)
            .expect("mark");
        assert!(store
            .begin_attempt(&running.task_id)
            .expect("begin")
            .is_some());
        (running.task_id, queued.task_id)
        // The first Host dies here: the store handle drops, the lock is released.
    };

    let store = open_store(dir.path(), &clock);
    let host = Arc::new(Host::default());
    let tasks = DirectedTasks::new(
        host.clone(),
        TaskStoreState::Open(Arc::clone(&store)),
        TaskLimits::default(),
    );
    tasks.reconcile_acceptance();
    let report = tasks.recover_interim().expect("recover");
    assert_eq!(report.interrupted, vec![running_id.clone()]);
    let turns = Arc::new(Turns {
        host: Arc::clone(&host),
        runs: AtomicUsize::new(0),
        hold: AtomicBool::new(false),
    });
    // Registering only registers: the accepted task joins its Spirit's queue and runs.
    tasks.register("probe", turns.clone());
    assert_eq!(
        finished(&tasks, &queued_id).result.as_deref(),
        Some("answer to never started")
    );
    let interrupted = tasks.get(&running_id).unwrap().expect("present");
    assert_eq!(
        (interrupted.state, interrupted.reason.as_deref()),
        (TaskState::Failed, Some("interrupted_effect_unknown"))
    );
    assert_eq!(
        turns.runs.load(Ordering::SeqCst),
        1,
        "the running task was never redelivered"
    );
    assert_eq!(
        store.task(&running_id).unwrap().unwrap().state,
        StoredState::Failed
    );
    assert!(host
        .rows()
        .iter()
        .any(|row| row == &format!("terminal {running_id} failed")));
}

/// Commit a task straight into the store, as an earlier boot's door did before it was killed.
fn commit(store: &TaskStore, spirit: &str, text: &str, requires_assertion: bool) -> String {
    store
        .accept(&maos_task_store::AcceptRequest {
            origin: "door",
            actor: "op:alice",
            spirit_id: spirit,
            text,
            requires_assertion,
            class_id: "installed.probe",
            operation_id: "op",
            key: None,
            limits: maos_task_store::Limits::default(),
        })
        .expect("commit")
        .task_id
}

/// A registry over `store` and a quiet host, as a restarted Host builds it.
fn restarted(store: &Arc<TaskStore>, host: &Arc<Host>) -> Arc<DirectedTasks> {
    DirectedTasks::new(
        host.clone(),
        TaskStoreState::Open(Arc::clone(store)),
        TaskLimits::default(),
    )
}

fn quiet_turns(host: &Arc<Host>) -> Arc<Turns> {
    Arc::new(Turns {
        host: Arc::clone(host),
        runs: AtomicUsize::new(0),
        hold: AtomicBool::new(false),
    })
}

/// An accepted task whose Spirit no registration claims (uninstalled, revoked, failed admission) can never run:
/// once every Spirit has registered it ends `failed/spirit_unloaded`, and a task of a registered Spirit is left alone.
#[test]
fn an_accepted_task_whose_spirit_never_registers_ends_spirit_unloaded() {
    let dir = tempfile::tempdir().expect("temp dir");
    let clock = Arc::new(ManualClock(AtomicI64::new(1_000 * DAY_NS)));
    let store = open_store(dir.path(), &clock);
    let gone = commit(&store, "uninstalled", "orphaned by an uninstall", false);
    let kept = commit(&store, "probe", "still has a Spirit", false);
    let host = Arc::new(Host::default());
    let tasks = restarted(&store, &host);
    tasks.reconcile_acceptance();
    tasks.recover_interim().expect("recover");
    let turns = quiet_turns(&host);
    tasks.register("probe", turns.clone());
    assert_eq!(tasks.end_slotless().expect("settle"), vec![gone.clone()]);
    let ended = tasks.get(&gone).unwrap().expect("present");
    assert_eq!(
        (ended.state, ended.reason.as_deref()),
        (TaskState::Failed, Some("spirit_unloaded"))
    );
    assert!(
        host.rows().contains(&format!("terminal {gone} failed")),
        "the terminal row is journaled"
    );
    assert_eq!(
        finished(&tasks, &kept).result.as_deref(),
        Some("answer to still has a Spirit")
    );
}

/// I2 in the kill window: a task committed by a boot that died before it wrote the accept row gets the row at the
/// next boot's reconciliation, before its Spirit registers and before the task can run; a task whose row exists
/// gets no second one and only its marker.
#[test]
fn boot_reconciliation_writes_the_accept_row_a_killed_ask_never_wrote() {
    let dir = tempfile::tempdir().expect("temp dir");
    let clock = Arc::new(ManualClock(AtomicI64::new(1_000 * DAY_NS)));
    let store = open_store(dir.path(), &clock);
    let unlogged = commit(&store, "probe", "killed before its row", false);
    let logged = commit(&store, "probe", "row written", false);
    let host = Arc::new(Host::default());
    host.rows.lock().unwrap().push(format!("accepted {logged}"));
    let tasks = restarted(&store, &host);
    let reconciled = tasks.reconcile_acceptance();
    assert_eq!(reconciled.appended, vec![unlogged.clone()]);
    assert_eq!(reconciled.already, vec![logged.clone()]);
    assert!(store.unlogged_acceptance().unwrap().is_empty());
    tasks.recover_interim().expect("recover");
    tasks.register("probe", quiet_turns(&host));
    finished(&tasks, &unlogged);
    finished(&tasks, &logged);
    let rows = host.rows();
    let accepted = |id: &str| {
        rows.iter()
            .filter(|row| **row == format!("accepted {id}"))
            .count()
    };
    assert_eq!(
        accepted(&unlogged),
        1,
        "the missing row is written: {rows:?}"
    );
    assert_eq!(
        accepted(&logged),
        1,
        "an existing row is not repeated: {rows:?}"
    );
}

/// A recovery that cannot read or write the store refuses intake for the run: clearing the cause later does not
/// reopen it, and nothing it could not classify is queued.
#[test]
fn a_failed_recovery_refuses_intake_for_the_run() {
    let dir = tempfile::tempdir().expect("temp dir");
    let clock = Arc::new(ManualClock(AtomicI64::new(1_000 * DAY_NS)));
    let store = open_store(dir.path(), &clock);
    commit(&store, "probe", "waits", false);
    let host = Arc::new(Host::default());
    let tasks = restarted(&store, &host);
    let fence = dir.path().join("tasks/task-store.fence");
    let clear = std::fs::read(&fence).expect("the fence file");
    let mut raised = b"maos.task-store.fence.v1\nstate=raised\nreason=planted\n".to_vec();
    raised.resize(clear.len(), 0);
    std::fs::write(&fence, raised).expect("raise");
    assert!(matches!(
        tasks.recover_interim(),
        Err(StoreError::Fenced { .. })
    ));
    std::fs::write(&fence, clear).expect("clear");
    let turns = quiet_turns(&host);
    tasks.register("probe", turns.clone());
    assert_eq!(
        tasks.accept(&operator(), "probe", "after the failure", None, None),
        Err(AcceptError::Store {
            code: "task_store_fenced"
        })
    );
    assert!(tasks.get("any").is_err(), "reads refuse too");
    assert_eq!(tasks.counts().queued, 0, "nothing was requeued");
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(turns.runs.load(Ordering::SeqCst), 0, "nothing ran");
}

/// A task that needs an assertion this process does not hold must not run without it, whichever way it got
/// queued (here: a recovery that did not run).
#[test]
fn a_task_that_needs_an_assertion_and_has_none_ends_assertion_not_replayable() {
    let dir = tempfile::tempdir().expect("temp dir");
    let clock = Arc::new(ManualClock(AtomicI64::new(1_000 * DAY_NS)));
    let store = open_store(dir.path(), &clock);
    let needs = commit(&store, "probe", "needs the caller's assertion", true);
    let host = Arc::new(Host::default());
    let tasks = restarted(&store, &host);
    tasks.reconcile_acceptance();
    let turns = quiet_turns(&host);
    tasks.register("probe", turns.clone());
    let ended = finished(&tasks, &needs);
    assert_eq!(
        (ended.state, ended.reason.as_deref()),
        (TaskState::Failed, Some("assertion_not_replayable"))
    );
    assert_eq!(
        turns.runs.load(Ordering::SeqCst),
        0,
        "it was never delivered"
    );
}

/// A task whose sealed request never opens is permanent: it ends with a closed reason and the Spirit's queue moves on.
#[test]
fn a_task_whose_request_never_opens_ends_and_does_not_hold_the_queue() {
    let dir = tempfile::tempdir().expect("temp dir");
    let clock = Arc::new(ManualClock(AtomicI64::new(1_000 * DAY_NS)));
    let store = open_store(dir.path(), &clock);
    let damaged = commit(&store, "probe", "will be damaged", false);
    let behind = commit(&store, "probe", "waits behind it", false);
    {
        let conn = rusqlite::Connection::open(dir.path().join("tasks/task-store.sqlite3"))
            .expect("second connection");
        conn.busy_timeout(Duration::from_secs(5)).unwrap();
        conn.execute(
            "UPDATE task SET sealed_request = zeroblob(64) WHERE task_id = ?1",
            [&damaged],
        )
        .expect("damage");
    }
    let host = Arc::new(Host::default());
    let tasks = restarted(&store, &host);
    tasks.reconcile_acceptance();
    tasks.recover_interim().expect("recover");
    tasks.register("probe", quiet_turns(&host));
    let ended = finished(&tasks, &damaged);
    assert_eq!(
        (ended.state, ended.reason.as_deref()),
        (TaskState::Failed, Some("dispatch_refused"))
    );
    assert_eq!(
        finished(&tasks, &behind).result.as_deref(),
        Some("answer to waits behind it")
    );
}

/// A hold that lasts is said once per change, not once per tick.
#[test]
fn a_hold_that_lasts_is_logged_once_per_change() {
    let log = maos_bin::directed_task::HoldLog::default();
    assert!(log.first_time("t1", "is not readable yet (a); it stays queued"));
    assert!(!log.first_time("t1", "is not readable yet (a); it stays queued"));
    assert!(log.first_time("t1", "is not readable yet (b); it stays queued"));
    assert!(log.first_time("t2", "is not readable yet (b); it stays queued"));
    log.forget("t1");
    assert!(log.first_time("t1", "is not readable yet (b); it stays queued"));
}

/// Events of a store handle, in order, as `name:task`.
#[derive(Default)]
struct Events(Mutex<Vec<String>>);

impl maos_task_store::trace::TraceSink for Events {
    fn event(&self, event: &'static str, task: Option<&str>, _attempt: Option<&str>) {
        self.0
            .lock()
            .unwrap()
            .push(format!("{event}:{}", task.unwrap_or("")));
    }
}

/// The retry answered before any state check (`replay_admitted`): the original task, the typed conflict for another
/// request, nothing for a key nobody used, and the registry's trace of it: `client_request`, then `replay`, then
/// `acknowledge` of the task the caller was told of.
#[test]
fn a_retry_is_answered_from_the_store_and_traced() {
    let dir = tempfile::tempdir().expect("temp dir");
    let clock = Arc::new(ManualClock(AtomicI64::new(1_000 * DAY_NS)));
    let events = Arc::new(Events::default());
    let store = Arc::new(
        TaskStore::open(
            StoreConfig::new(dir.path().join("tasks")),
            Some(keys()),
            Arc::clone(&clock) as Arc<dyn Clock>,
        )
        .expect("open")
        .with_trace(events.clone()),
    );
    let host = Arc::new(Host::default());
    let tasks = restarted(&store, &host);
    tasks.register("probe", quiet_turns(&host));
    let first = tasks
        .accept_admitted(&operator(), "probe", "the ask", Some("K"), None, "op-1")
        .expect("accept");
    tasks.acknowledged(&first.task_id);
    tasks.release(&first.task_id);
    finished(&tasks, &first.task_id);

    let retry = tasks
        .replay_admitted(&operator(), "probe", "the ask", Some("K"), None)
        .expect("replay")
        .expect("the key names the task");
    assert!(retry.replayed);
    assert_eq!(
        (retry.task_id.as_str(), retry.operation_id.as_str()),
        (first.task_id.as_str(), "op-1")
    );
    tasks.acknowledged(&retry.task_id);
    assert_eq!(
        tasks.replay_admitted(&operator(), "probe", "another ask", Some("K"), None),
        Err(AcceptError::Conflict)
    );
    assert_eq!(
        tasks.replay_admitted(&operator(), "probe", "the ask", Some("unused"), None),
        Ok(None)
    );
    assert_eq!(
        tasks.replay_admitted(&operator(), "probe", "the ask", None, None),
        Ok(None),
        "an ask with no key has nothing to replay"
    );
    assert_eq!(
        tasks.replay_admitted(&operator(), "probe-2", "the ask", Some("K"), None),
        Ok(None),
        "the key is scoped to its Spirit"
    );

    let id = &first.task_id;
    let seen = events.0.lock().unwrap().clone();
    let mut expected = vec![
        "client_request:".to_owned(),
        format!("store_commit:{id}"),
        format!("acceptance_append:{id}"),
        format!("acceptance_marker:{id}"),
        format!("acknowledge:{id}"),
        format!("enqueue:{id}"),
        format!("begin_attempt:{id}"),
        format!("dispatch_marker:{id}"),
        "client_request:".to_owned(),
        format!("replay:{id}"),
        format!("acknowledge:{id}"),
    ];
    // The conflict, the unused key and the scoped miss each reached intake and emitted nothing more.
    expected.extend(["client_request:", "client_request:", "client_request:"].map(str::to_owned));
    assert_eq!(seen, expected);
}
