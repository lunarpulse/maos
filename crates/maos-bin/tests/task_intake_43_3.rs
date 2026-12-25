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
    AcceptError, DirectedTasks, RunFailure, SpiritRunState, TaskHalt, TaskHost, TaskLimits,
    TaskRecord, TaskRunner, TaskState, TaskStoreState,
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
    fn write_accepted(&self, record: &TaskRecord) -> Result<(), String> {
        if self.fail_accept.load(Ordering::SeqCst) {
            return Err("injected accept row failure".into());
        }
        self.rows
            .lock()
            .unwrap()
            .push(format!("accepted {}", record.task_id));
        Ok(())
    }
    fn write_terminal(&self, record: &TaskRecord) -> Result<(), String> {
        self.rows.lock().unwrap().push(format!(
            "terminal {} {}",
            record.task_id,
            record.state.as_str()
        ));
        Ok(())
    }
    fn reply_result(&self, task_id: &str) -> Option<(String, u64)> {
        Some((self.replies.lock().unwrap().get(task_id)?.clone(), 2))
    }
    fn orphan_row(&self, _task_id: &str) -> bool {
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
    let view = w.store.non_terminal().expect("read").into_iter().count();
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
        assert!(store.start(&running.task_id).expect("start"));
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
