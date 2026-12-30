//! Story 43.4 — one acceptance row before any delivery, repaired at boot, and claims that retire safely: the registry
//! over the real task store and a real Transparency Log (the append-once operation and its claim table), with the
//! Spirit's turn scripted. The graded kills at each step are `tests/task_crash/` (K03 to K06, K19 and K40).

#![forbid(unsafe_code)]

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use maos_bin::directed_task::{
    AcceptError, DirectedTasks, RowError, RowWrite, RunFailure, SpiritRunState, TaskHalt, TaskHost,
    TaskLimits, TaskLog, TaskRecord, TaskRunner, TaskState, TaskStoreState,
};
use maos_kernel_core::iac::transparency_log::{FrameFilter, TransparencyLogAdapter};
use maos_task_store::{AcceptRequest, Clock, Limits, SealKeys, StoreConfig, TaskStore};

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

struct ManualClock(AtomicI64);

impl Clock for ManualClock {
    fn now_ns(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

fn keys() -> SealKeys {
    let kms = maos_secrets::LocalMasterKeyKms::from_master_key(&[6u8; 32]).expect("master key");
    SealKeys::new(
        Arc::new(kms),
        Arc::new(maos_kernel_core::security::RingCryptoProvider),
        "test:log",
    )
}

/// The kernel stand-in over a real adapter: every row goes through the append-once operation, and a test can make
/// the acceptance append fail, or the claim table unreadable, on demand. The Host clock is the store's.
struct LogHost {
    adapter: Arc<TransparencyLogAdapter>,
    log: TaskLog,
    clock: Arc<ManualClock>,
    fail_accepted: AtomicBool,
    uncertain_accepted: AtomicBool,
    fail_terminal: AtomicBool,
    fail_generation: AtomicBool,
    paused: AtomicBool,
    /// The halt the kernel recorded on the Spirit during the turn.
    halt: Mutex<Option<TaskHalt>>,
    /// The resolution the decision log holds for any halt.
    decision: Mutex<Option<&'static str>>,
}

impl LogHost {
    fn new(adapter: Arc<TransparencyLogAdapter>, clock: Arc<ManualClock>) -> Arc<Self> {
        Arc::new(Self {
            log: TaskLog::new(Arc::clone(&adapter)),
            adapter,
            clock,
            fail_accepted: AtomicBool::new(false),
            uncertain_accepted: AtomicBool::new(false),
            fail_terminal: AtomicBool::new(false),
            fail_generation: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            halt: Mutex::new(None),
            decision: Mutex::new(None),
        })
    }

    /// Live rows whose intent is exactly `intent`.
    fn rows(&self, intent: &str) -> usize {
        self.adapter
            .query_frames(FrameFilter {
                intent: Some(intent.to_owned()),
                ..Default::default()
            })
            .expect("read the log")
            .len()
    }

    fn accepted_rows(&self, task_id: &str) -> usize {
        self.rows(&format!("task.{task_id}:accepted"))
    }
}

impl TaskHost for LogHost {
    fn spirit_state(&self, _spirit_id: &str) -> SpiritRunState {
        if self.paused.load(Ordering::SeqCst) {
            return SpiritRunState::NotRunning("Paused");
        }
        SpiritRunState::Running
    }
    fn now_ns(&self) -> u64 {
        u64::try_from(self.clock.now_ns()).unwrap_or_default()
    }
    fn write_accepted(&self, record: &TaskRecord) -> Result<RowWrite, RowError> {
        if self.fail_accepted.load(Ordering::SeqCst) {
            return Err(RowError::Unavailable("the log refused the row".into()));
        }
        if self.uncertain_accepted.load(Ordering::SeqCst) {
            return Err(RowError::Uncertain("the claim table is unreadable".into()));
        }
        self.log.write_accepted(record, 0)
    }
    fn write_terminal(&self, record: &TaskRecord) -> Result<RowWrite, RowError> {
        if self.fail_terminal.load(Ordering::SeqCst) {
            return Err(RowError::Unavailable("the log refused the row".into()));
        }
        self.log.write_terminal(record, 0)
    }
    fn write_store_opened(&self, store_id: &str) -> Result<RowWrite, RowError> {
        self.log.write_store_opened(store_id)
    }
    fn raise_store_generation(&self, store_id: &str, commit_seq: i64) -> Result<(), RowError> {
        if self.fail_generation.load(Ordering::SeqCst) {
            return Err(RowError::Unavailable("the log refused the record".into()));
        }
        self.log.raise_store_generation(store_id, commit_seq)
    }
    fn retire_claims(&self, task_id: &str, _spirit_id: &str) -> Result<usize, RowError> {
        self.log.retire_claims(task_id, 0)
    }
    fn write_halt_resolved(
        &self,
        task_id: &str,
        _spirit_id: &str,
        resolution: &str,
        claims_retired: bool,
    ) -> Result<RowWrite, RowError> {
        self.log
            .write_halt_resolved(task_id, resolution, 0, claims_retired)
    }
    fn orphan_row(&self, _attempt_id: &str) -> bool {
        false
    }
    fn halt_since(&self, _spirit_id: &str, _since_ns: u64) -> Option<TaskHalt> {
        self.halt.lock().unwrap().clone()
    }
    fn halt_decision(&self, _halt_id: &str) -> Option<&'static str> {
        *self.decision.lock().unwrap()
    }
}

/// Answers at once and, at the moment of the delivery, records whether the task's acceptance row was in the log.
struct Turns {
    host: Arc<LogHost>,
    runs: AtomicUsize,
    row_present_at_delivery: Mutex<Vec<bool>>,
}

impl TaskRunner for Turns {
    fn run(
        &self,
        _attempt_id: [u8; 16],
        text: &str,
        _assertion: Option<&maos_control::Assertion>,
    ) -> Result<String, RunFailure> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        Ok(format!("answer to {text}"))
    }

    fn run_attempt(
        &self,
        attempt: &maos_bin::task_attempt::AttemptContext<'_>,
        text: &str,
        assertion: Option<&maos_control::Assertion>,
    ) -> Result<String, RunFailure> {
        let present = self.host.accepted_rows(attempt.task_id) == 1;
        self.row_present_at_delivery.lock().unwrap().push(present);
        self.run(attempt.attempt_id, text, assertion)
    }
}

struct World {
    _dir: tempfile::TempDir,
    clock: Arc<ManualClock>,
    adapter: Arc<TransparencyLogAdapter>,
    store: Arc<TaskStore>,
}

impl World {
    fn new() -> Self {
        Self::build(None)
    }

    /// A world whose store writes its ordering trace (`maos.task-trace.v1`) to `trace`.
    fn traced(trace: &std::path::Path) -> Self {
        Self::build(Some(trace))
    }

    fn build(trace: Option<&std::path::Path>) -> Self {
        Self::sealed_with(keys(), trace)
    }

    fn sealed_with(keys: SealKeys, trace: Option<&std::path::Path>) -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let clock = Arc::new(ManualClock(AtomicI64::new(1_000 * DAY_NS)));
        let store = TaskStore::open(
            StoreConfig::new(dir.path().join("tasks")),
            Some(keys),
            Arc::clone(&clock) as Arc<dyn Clock>,
        )
        .expect("open the store");
        let store = Arc::new(match trace {
            Some(path) => store.with_trace(Arc::new(
                maos_task_store::trace::JsonLinesTrace::append(path).expect("the trace file"),
            )),
            None => store,
        });
        Self {
            _dir: dir,
            clock,
            adapter: Arc::new(TransparencyLogAdapter::open_in_memory(0x43_04)),
            store,
        }
    }

    fn host(&self) -> Arc<LogHost> {
        LogHost::new(Arc::clone(&self.adapter), Arc::clone(&self.clock))
    }

    /// A registry as a boot builds it: over the store, with the log reconciled before the Spirit registers.
    fn boot(&self, host: &Arc<LogHost>) -> (Arc<DirectedTasks>, Arc<Turns>) {
        let tasks = DirectedTasks::new(
            host.clone(),
            TaskStoreState::Open(Arc::clone(&self.store)),
            TaskLimits {
                orphan_grace: Duration::ZERO,
                ..TaskLimits::default()
            },
        );
        tasks.reconcile_acceptance();
        tasks.recover(&Default::default(), false).expect("recover");
        tasks.reconcile_terminal();
        let turns = Arc::new(Turns {
            host: Arc::clone(host),
            runs: AtomicUsize::new(0),
            row_present_at_delivery: Mutex::new(Vec::new()),
        });
        tasks.register("probe", turns.clone());
        (tasks, turns)
    }

    /// Commit a task straight into the store, as an earlier boot did before it was killed.
    fn commit(&self, text: &str) -> String {
        self.commit_class(text, "installed.probe")
    }

    fn commit_class(&self, text: &str, class_id: &str) -> String {
        self.store
            .accept(&AcceptRequest {
                origin: "door",
                actor: "op:alice",
                spirit_id: "probe",
                text,
                requires_assertion: false,
                class_id,
                operation_id: "op",
                key: None,
                limits: Limits::default(),
            })
            .expect("commit")
            .task_id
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

/// R5: a committed task has exactly one acceptance row, and it is in the log at the moment of the delivery.
#[test]
fn one_acceptance_row_exists_before_the_delivery_and_never_a_second() {
    let world = World::new();
    let host = world.host();
    let (tasks, turns) = world.boot(&host);
    let accepted = tasks
        .accept(&operator(), "probe", "hello", None, None)
        .expect("accept");
    finished(&tasks, &accepted.task_id);
    assert_eq!(
        *turns.row_present_at_delivery.lock().unwrap(),
        vec![true],
        "the row was in the log when the turn was delivered"
    );
    assert_eq!(host.accepted_rows(&accepted.task_id), 1);
    // The marker is what let it be queued.
    assert!(
        world
            .store
            .task(&accepted.task_id)
            .unwrap()
            .unwrap()
            .acceptance_logged
    );
}

/// R5 (K40): an append error at the acceptance row ends the task `accept_audit_unavailable`, delivers nothing, and
/// reads the same after one clean restart, which also writes the rows the failed task is owed.
#[test]
fn append_error_fails_task_and_never_delivers() {
    let world = World::new();
    let host = world.host();
    let (tasks, turns) = world.boot(&host);
    host.fail_accepted.store(true, Ordering::SeqCst);
    let refused = tasks.accept(&operator(), "probe", "never delivered", Some("K"), None);
    assert!(matches!(refused, Err(AcceptError::Log(_))), "{refused:?}");
    let ledger = world.store.ledger().unwrap();
    assert_eq!(ledger.len(), 1);
    assert_eq!(
        ledger[0].terminal_code.as_deref(),
        Some("failed:accept_audit_unavailable")
    );
    let id = ledger[0].task_id.clone();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(
        turns.runs.load(Ordering::SeqCst),
        0,
        "nothing was delivered"
    );
    assert_eq!(host.accepted_rows(&id), 0, "no row was written");

    // One clean restart: the same registry state, a healthy log.
    drop(tasks);
    let healthy = world.host();
    let (restarted, again) = world.boot(&healthy);
    let record = restarted.get(&id).unwrap().expect("present");
    assert_eq!(
        (record.state, record.reason.as_deref()),
        (TaskState::Failed, Some("accept_audit_unavailable")),
        "the outcome does not change across the restart"
    );
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(
        again.runs.load(Ordering::SeqCst),
        0,
        "still nothing delivered"
    );
    assert_eq!(
        healthy.accepted_rows(&id),
        1,
        "the owed acceptance row is written once"
    );
    assert_eq!(healthy.rows(&format!("task.{id}:failed")), 1);
}

/// Epic 43 retrospective A2: at the moment of the delivery the log knows the store as it is with the dispatch marker,
/// so the store put back to before the marker is refused at the next start.
#[test]
fn the_log_knows_the_stores_generation_before_the_delivery() {
    struct Seen {
        store: Arc<TaskStore>,
        adapter: Arc<TransparencyLogAdapter>,
        at_delivery: Mutex<Option<(i64, Vec<(String, i64)>)>>,
    }
    impl TaskRunner for Seen {
        fn run(
            &self,
            _: [u8; 16],
            text: &str,
            _: Option<&maos_control::Assertion>,
        ) -> Result<String, RunFailure> {
            *self.at_delivery.lock().unwrap() = Some((
                self.store.commit_seq().unwrap(),
                self.adapter.task_stores().unwrap(),
            ));
            Ok(text.to_owned())
        }
    }
    let world = World::new();
    let host = world.host();
    let tasks = DirectedTasks::new(
        host.clone(),
        TaskStoreState::Open(Arc::clone(&world.store)),
        TaskLimits::default(),
    );
    let seen = Arc::new(Seen {
        store: Arc::clone(&world.store),
        adapter: Arc::clone(&world.adapter),
        at_delivery: Mutex::new(None),
    });
    tasks.register("probe", seen.clone());
    let accepted = tasks
        .accept(&operator(), "probe", "hello", None, None)
        .expect("accept");
    finished(&tasks, &accepted.task_id);
    let (commit, known) = seen.at_delivery.lock().unwrap().clone().expect("delivered");
    assert_eq!(known, vec![(world.store.store_id().to_owned(), commit)]);
}

/// Epic 43 retrospective A2: a log that cannot record the store's generation stops the delivery, and keeps an erasure
/// pending, because a later start could not recognise the older store.
#[test]
fn a_generation_that_cannot_be_recorded_delivers_nothing_and_completes_no_erasure() {
    let world = World::new();
    let host = world.host();
    let (tasks, turns) = world.boot(&host);
    host.fail_generation.store(true, Ordering::SeqCst);
    let accepted = tasks
        .accept(&operator(), "probe", "never delivered", None, None)
        .expect("accept");
    let record = finished(&tasks, &accepted.task_id);
    assert_eq!(record.state, TaskState::Failed);
    assert_eq!(turns.runs.load(Ordering::SeqCst), 0);

    let actor = record.actor;
    let report = tasks.erase_actor(&actor).expect("the intent commits");
    assert_eq!(report.pending, vec![accepted.task_id.clone()]);
    assert!(report.erased.is_empty());
    host.fail_generation.store(false, Ordering::SeqCst);
    let report = tasks.erase_actor(&actor).expect("the retry");
    assert_eq!(report.erased, vec![accepted.task_id]);
}

/// R5 (uncertain claim table): whether the row exists is not known, so nothing is inserted and the task is never
/// delivered; the caller is told the truth (the task is ended `accept_audit_unavailable`, not "nothing was queued"),
/// and a release cannot queue it.
#[test]
fn an_uncertain_claim_table_fences_delivery_and_inserts_nothing() {
    let world = World::new();
    let host = world.host();
    let (tasks, turns) = world.boot(&host);
    host.uncertain_accepted.store(true, Ordering::SeqCst);
    let refused = tasks.accept(&operator(), "probe", "fenced", None, None);
    assert!(matches!(refused, Err(AcceptError::Log(_))), "{refused:?}");
    let ledger = world.store.ledger().unwrap();
    assert_eq!(ledger.len(), 1);
    assert_eq!(
        ledger[0].terminal_code.as_deref(),
        Some("failed:accept_audit_unavailable"),
        "the committed task is ended, so the refusal is true"
    );
    let id = ledger[0].task_id.clone();
    tasks.release(&id);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(turns.runs.load(Ordering::SeqCst), 0);
    assert_eq!(host.accepted_rows(&id), 0, "nothing was inserted");
}

/// A marker that cannot be set after the row was written ends the task as a failed append does: the caller is
/// refused and the task never runs.
#[test]
fn a_marker_that_cannot_be_set_ends_the_task_and_it_never_runs() {
    let world = World::new();
    let host = world.host();
    let (tasks, turns) = world.boot(&host);
    // Make the marker update fail: drop the column's table privileges by renaming the store's `task` table is not
    // possible through the handle, so raise the fence after the row: the store refuses every later write.
    struct FenceAfterRow(Arc<LogHost>, Arc<TaskStore>, std::path::PathBuf);
    impl TaskHost for FenceAfterRow {
        fn spirit_state(&self, s: &str) -> SpiritRunState {
            self.0.spirit_state(s)
        }
        fn now_ns(&self) -> u64 {
            self.0.now_ns()
        }
        fn write_accepted(&self, r: &TaskRecord) -> Result<RowWrite, RowError> {
            let written = self.0.write_accepted(r);
            let fence = self.2.join("tasks/task-store.fence");
            let clear = std::fs::read(&fence).expect("fence file");
            let mut raised = b"maos.task-store.fence.v1\nstate=raised\nreason=planted\n".to_vec();
            raised.resize(clear.len(), 0);
            std::fs::write(&fence, raised).expect("raise");
            let _ = &self.1;
            written
        }
        fn write_terminal(&self, r: &TaskRecord) -> Result<RowWrite, RowError> {
            self.0.write_terminal(r)
        }
        fn write_store_opened(&self, s: &str) -> Result<RowWrite, RowError> {
            self.0.write_store_opened(s)
        }
        fn raise_store_generation(&self, store_id: &str, commit_seq: i64) -> Result<(), RowError> {
            self.0.raise_store_generation(store_id, commit_seq)
        }
        fn retire_claims(&self, t: &str, s: &str) -> Result<usize, RowError> {
            self.0.retire_claims(t, s)
        }
        fn write_halt_resolved(
            &self,
            _task_id: &str,
            _spirit_id: &str,
            _resolution: &str,
            _: bool,
        ) -> Result<RowWrite, RowError> {
            Ok(RowWrite::Written)
        }
        fn orphan_row(&self, a: &str) -> bool {
            self.0.orphan_row(a)
        }
        fn halt_since(&self, s: &str, n: u64) -> Option<TaskHalt> {
            self.0.halt_since(s, n)
        }
    }
    let _ = (host, tasks);
    let healthy = world.host();
    let fenced = DirectedTasks::new(
        Arc::new(FenceAfterRow(
            healthy,
            Arc::clone(&world.store),
            world._dir.path().to_path_buf(),
        )),
        TaskStoreState::Open(Arc::clone(&world.store)),
        TaskLimits::default(),
    );
    fenced.register("probe", turns.clone());
    let refused = fenced.accept(&operator(), "probe", "x", None, None);
    let Err(AcceptError::Log(detail)) = refused else {
        panic!("{refused:?}");
    };
    assert!(
        detail.contains("settled by the next start"),
        "a task that cannot be ended is not reported as never queued: {detail}"
    );
    assert_eq!(turns.runs.load(Ordering::SeqCst), 0);
}

/// R5 (K05): the row and its claim committed and the marker did not. The boot finds the claim, writes no second row
/// and sets the marker; a second boot changes nothing.
#[test]
fn a_kill_between_the_row_and_the_marker_is_repaired_without_a_second_row() {
    let world = World::new();
    let host = world.host();
    let id = world.commit("killed before the marker");
    let record = TaskRecord {
        task_id: id.clone(),
        spirit_id: "probe".into(),
        origin: "door".into(),
        actor: "op:alice".into(),
        state: TaskState::Queued,
        result: None,
        halt: None,
        reason: None,
        accepted_ns: 1,
        ended_ns: None,
        operation_id: Some("op".into()),
        replay_until_ns: None,
    };
    assert_eq!(host.log.write_accepted(&record, 0), Ok(RowWrite::Written));

    let tasks = DirectedTasks::new(
        host.clone(),
        TaskStoreState::Open(Arc::clone(&world.store)),
        TaskLimits::default(),
    );
    let first = tasks.reconcile_acceptance();
    assert_eq!((first.appended.len(), first.already), (0, vec![id.clone()]));
    assert_eq!(host.accepted_rows(&id), 1, "no second row");
    assert!(world.store.task(&id).unwrap().unwrap().acceptance_logged);
    let second = tasks.reconcile_acceptance();
    assert!(second.appended.is_empty() && second.already.is_empty());
    assert_eq!(host.accepted_rows(&id), 1);
}

/// R5 (boot reconciliation): a store with tasks missing their acceptance and terminal rows gets each once, markers
/// set, the acceptance row before the terminal row; a second boot changes nothing.
#[test]
fn boot_writes_every_missing_row_once_and_a_second_boot_changes_nothing() {
    let world = World::new();
    let host = world.host();
    let waiting = world.commit("waits");
    let gone = world.commit("its Spirit is gone");
    world
        .store
        .fail_unstarted(&gone, "spirit_unloaded")
        .expect("end");

    let tasks = DirectedTasks::new(
        host.clone(),
        TaskStoreState::Open(Arc::clone(&world.store)),
        TaskLimits::default(),
    );
    let acceptance = tasks.reconcile_acceptance();
    assert_eq!(acceptance.appended, vec![waiting.clone(), gone.clone()]);
    let terminal = tasks.reconcile_terminal();
    assert_eq!(terminal.appended, vec![gone.clone()]);
    for id in [&waiting, &gone] {
        assert_eq!(host.accepted_rows(id), 1);
    }
    assert_eq!(host.rows(&format!("task.{gone}:failed")), 1);
    assert!(world.store.unlogged_acceptance().unwrap().is_empty());
    assert!(world.store.unlogged_terminal().unwrap().is_empty());

    let again = tasks.reconcile_acceptance();
    let again_terminal = tasks.reconcile_terminal();
    assert!(again.appended.is_empty() && again.already.is_empty());
    assert!(again_terminal.appended.is_empty());
    for id in [&waiting, &gone] {
        assert_eq!(host.accepted_rows(id), 1, "a second boot wrote nothing");
    }
}

/// R5 (`store_opened`): the claim naming the store exists once however many times the store is opened.
#[test]
fn the_store_opened_claim_exists_once_with_the_store_id() {
    let world = World::new();
    let host = world.host();
    let tasks = DirectedTasks::new(
        host.clone(),
        TaskStoreState::Open(Arc::clone(&world.store)),
        TaskLimits::default(),
    );
    tasks.reconcile_acceptance();
    tasks.reconcile_acceptance();
    let rows = world
        .adapter
        .query_frames(FrameFilter {
            intent: Some("task.store:opened".to_owned()),
            ..Default::default()
        })
        .expect("read the log");
    assert_eq!(rows.len(), 1);
    let payload = String::from_utf8_lossy(&rows[0].payload_redacted).into_owned();
    assert!(payload.contains(world.store.store_id()), "{payload}");
}

/// The marker is the only thing that lets a task be queued: a committed task whose marker is 0 is not queued by a
/// release, and is queued once the marker is set.
#[test]
fn the_marker_alone_lets_a_task_be_queued() {
    let world = World::new();
    let host = world.host();
    let (tasks, turns) = world.boot(&host);
    let id = world.commit("committed, not yet logged");
    tasks.release(&id);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(
        (tasks.counts().queued, turns.runs.load(Ordering::SeqCst)),
        (0, 0)
    );
    tasks.reconcile_acceptance();
    tasks.release(&id);
    finished(&tasks, &id);
    assert_eq!(turns.runs.load(Ordering::SeqCst), 1);
    assert_eq!(host.accepted_rows(&id), 1);
}

/// R5 (retirement): claims go only after the terminal row is logged and the replay window has passed, in three
/// steps; a kill after any step leaves a state the next boot finishes, with the claim and its metadata row written
/// once, and a task retired that way never fences: a day-eight reboot finds nothing to repair.
#[test]
fn retirement_killed_between_steps_never_fences_a_healthy_task() {
    for killed_after in [1_u8, 2, 3] {
        let world = World::new();
        let host = world.host();
        let (tasks, _turns) = world.boot(&host);
        // The Host's own sweep would finish the retirement behind the test's back: the kill is simulated by hand.
        tasks.set_sweeps(false);
        let accepted = tasks
            .accept(&operator(), "probe", "retire me", None, None)
            .expect("accept");
        let id = accepted.task_id;
        finished(&tasks, &id);
        wait_until("the terminal marker", || {
            world.store.task(&id).unwrap().unwrap().terminal_logged
        });
        // The task's accepted and terminal claims, and the store's own `store_opened` claim, which never retires.
        assert_eq!(world.adapter.task_claim_count().unwrap(), 3);
        let until = world
            .store
            .task(&id)
            .unwrap()
            .unwrap()
            .replay_until_ns
            .unwrap();

        // Inside the window nothing is retired.
        assert!(tasks.sweep_claims().is_empty());
        assert_eq!(world.adapter.task_claim_count().unwrap(), 3);

        // The kill: the steps up to `killed_after` ran, and the process is gone.
        world.clock.0.store(until + 1, Ordering::SeqCst);
        world.store.begin_claim_retirement(&id).unwrap();
        if killed_after >= 2 {
            assert_eq!(host.retire_claims(&id, "probe"), Ok(2));
        }
        if killed_after >= 3 {
            world.store.finish_claim_retirement(&id).unwrap();
        }

        // The next boot, on day eight.
        drop(tasks);
        let reboot = world.host();
        let (rebooted, turns) = world.boot(&reboot);
        let view = world.store.task(&id).unwrap().unwrap();
        assert!(
            view.claims_retiring && view.claims_retired,
            "step {killed_after}: finished at boot"
        );
        assert_eq!(
            world.adapter.task_claim_count().unwrap(),
            1,
            "only the store_opened claim is left"
        );
        assert_eq!(
            reboot.rows(&format!("task.{id}:claims_retired")),
            1,
            "the metadata row exists once"
        );
        // A retired task is healthy: nothing to repair, nothing queued, never delivered again.
        let repair = rebooted.reconcile_acceptance();
        assert!(
            repair.appended.is_empty() && repair.already.is_empty() && repair.deferred.is_empty()
        );
        assert!(rebooted.reconcile_terminal().appended.is_empty());
        assert_eq!(turns.runs.load(Ordering::SeqCst), 0);
        assert_eq!(
            rebooted.get(&id).unwrap().unwrap().state,
            TaskState::Completed
        );
    }
}

/// A root that does not adopt the daemon's backlog (`maos run <topology>`, `maos shell`) still takes tasks and writes
/// their claims, so its pump retires them once the window has passed: the sweep follows open intake, not the backlog.
#[test]
fn a_root_that_does_not_adopt_the_backlog_still_retires_its_own_claims() {
    let world = World::new();
    let host = world.host();
    let tasks = DirectedTasks::new(
        host.clone(),
        TaskStoreState::Open(Arc::clone(&world.store)),
        TaskLimits {
            orphan_grace: Duration::ZERO,
            ..TaskLimits::default()
        },
    );
    tasks.set_adopts_backlog(false);
    tasks.reconcile_acceptance();
    let turns = Arc::new(Turns {
        host: Arc::clone(&host),
        runs: AtomicUsize::new(0),
        row_present_at_delivery: Mutex::new(Vec::new()),
    });
    tasks.register("probe", turns.clone());
    let id = tasks
        .accept(&operator(), "probe", "mine", None, None)
        .expect("accept")
        .task_id;
    finished(&tasks, &id);
    wait_until("the terminal marker", || {
        world.store.task(&id).unwrap().unwrap().terminal_logged
    });
    let until = world
        .store
        .task(&id)
        .unwrap()
        .unwrap()
        .replay_until_ns
        .unwrap();
    world.clock.0.store(until + 1, Ordering::SeqCst);
    // The Host's own sweep, with no call from the test, retires the claims.
    wait_until("the sweep to retire the claims", || {
        world.store.task(&id).unwrap().unwrap().claims_retired
    });
    assert_eq!(
        world.adapter.task_claim_count().unwrap(),
        1,
        "only the store_opened claim is left"
    );
}

/// A kill between the row's commit and the event leaves a row (and its claim) the trace never heard of: the boot that
/// finds the claim records `acceptance_append` once, so the marker that follows has its edge. A second boot adds none.
#[test]
fn the_acceptance_event_is_recorded_for_a_row_found_by_its_claim() {
    let dir = tempfile::tempdir().expect("temp dir");
    let trace = dir.path().join("trace.jsonl");
    let world = World::traced(&trace);
    let host = world.host();
    let id = world.commit("row written, event lost");
    // The earlier life appended the row and its claim, and died before the event and the marker.
    host.log
        .write_accepted(
            &TaskRecord {
                task_id: id.clone(),
                spirit_id: "probe".to_owned(),
                origin: "door".to_owned(),
                actor: "op:alice".to_owned(),
                state: TaskState::Queued,
                result: None,
                halt: None,
                reason: None,
                accepted_ns: 1,
                ended_ns: None,
                operation_id: Some("op".to_owned()),
                replay_until_ns: None,
            },
            0,
        )
        .expect("the earlier life's row");
    let appends = || {
        std::fs::read_to_string(&trace)
            .unwrap_or_default()
            .lines()
            .filter(|line| line.contains("\"acceptance_append\""))
            .count()
    };
    assert_eq!(appends(), 0);
    for boot in 1..=2 {
        let _ = world.boot(&world.host());
        assert_eq!(appends(), 1, "boot {boot}");
    }
    assert!(world.store.task(&id).unwrap().unwrap().acceptance_logged);
}

/// Story 43.6 — a task ends once, and its end is published once.
mod task_terminal {
    use super::*;
    use maos_task_store::{Ended, Proposal};

    fn terminal_rows(host: &LogHost, id: &str) -> usize {
        ["completed", "failed", "halted", "orphaned"]
            .iter()
            .map(|state| host.rows(&format!("task.{id}:{state}")))
            .sum()
    }

    #[test]
    fn second_terminal_is_refused_and_published_once() {
        let world = World::new();
        let host = world.host();
        let (tasks, _turns) = world.boot(&host);
        let id = tasks
            .accept(&operator(), "probe", "once", None, None)
            .unwrap()
            .task_id;
        let record = finished(&tasks, &id);
        assert_eq!(record.state, TaskState::Completed);
        wait_until("the terminal row", || terminal_rows(&host, &id) == 1);
        let attempt = world.store.attempts(&id).unwrap()[0].attempt_id.clone();

        let second = world
            .store
            .terminalize(&id, &attempt, &Proposal::failed("dispatch_refused"))
            .unwrap();
        assert!(matches!(second, Ended::AlreadyTerminal(_)), "{second:?}");
        assert!(matches!(
            world.store.fail_unstarted(&id, "spirit_unloaded").unwrap(),
            Ended::AlreadyTerminal(_)
        ));
        tasks.publish(&id);
        assert_eq!(terminal_rows(&host, &id), 1);
        assert_eq!(tasks.get(&id).unwrap().unwrap(), record);
    }

    #[test]
    fn a_halt_in_the_turn_wins_over_the_answer_and_its_resolution_is_logged_once() {
        let world = World::new();
        let host = world.host();
        *host.halt.lock().unwrap() = Some(TaskHalt {
            halt_id: "halt-1".into(),
            state: "PendingResolution".into(),
        });
        let (tasks, _turns) = world.boot(&host);
        let id = tasks
            .accept(&operator(), "probe", "halted", None, None)
            .unwrap()
            .task_id;
        let record = finished(&tasks, &id);
        assert_eq!(record.state, TaskState::Halted);
        assert_eq!(
            record.result, None,
            "the answer of a halted turn is not exposed"
        );

        tasks.record_halt_resolution("halt-1", "resumed").unwrap();
        tasks
            .record_halt_resolution("halt-1", "terminated")
            .unwrap();
        assert_eq!(host.rows(&format!("task.{id}:halt_resolved")), 1);
        let view = world.store.task(&id).unwrap().unwrap();
        assert_eq!(view.halt_resolution.as_deref(), Some("resumed"));
        assert_eq!(view.state, maos_task_store::StoredState::Halted);
    }

    /// The operator may resolve a halt while the turn still runs, before any task names it.
    #[test]
    fn a_halt_resolved_before_its_task_ended_is_recorded_at_the_end() {
        let world = World::new();
        let host = world.host();
        *host.halt.lock().unwrap() = Some(TaskHalt {
            halt_id: "halt-early".into(),
            state: "Resumed".into(),
        });
        *host.decision.lock().unwrap() = Some("resumed");
        let (tasks, _turns) = world.boot(&host);
        let id = tasks
            .accept(&operator(), "probe", "halted", None, None)
            .unwrap()
            .task_id;
        assert_eq!(finished(&tasks, &id).state, TaskState::Halted);
        wait_until("the resolution row", || {
            host.rows(&format!("task.{id}:halt_resolved")) == 1
        });
        let view = world.store.task(&id).unwrap().unwrap();
        assert_eq!(view.halt_resolution.as_deref(), Some("resumed"));
    }

    #[test]
    fn a_terminal_row_that_could_not_be_written_is_written_later() {
        let world = World::new();
        let host = world.host();
        host.fail_terminal.store(true, Ordering::SeqCst);
        let (tasks, _turns) = world.boot(&host);
        let id = tasks
            .accept(&operator(), "probe", "owed", None, None)
            .unwrap()
            .task_id;
        finished(&tasks, &id);
        assert!(!world.store.task(&id).unwrap().unwrap().terminal_logged);
        host.fail_terminal.store(false, Ordering::SeqCst);
        wait_until("the owed row", || {
            world.store.task(&id).unwrap().unwrap().terminal_logged
        });
        assert_eq!(terminal_rows(&host, &id), 1);
    }
}

/// Story 43.8 — boot recovery decides every task an earlier process left, from the store alone.
mod task_recovery {
    use super::*;
    use maos_bin::directed_task::{RecoveryRules, RecoveryState};

    /// A task an earlier process accepted and whose row is logged, of `class_id`.
    fn accepted(world: &World, class_id: &str, requires_assertion: bool) -> String {
        let id = world
            .store
            .accept(&AcceptRequest {
                origin: "door",
                actor: "op:alice",
                spirit_id: "probe",
                text: "left behind",
                requires_assertion,
                class_id,
                operation_id: "op",
                key: None,
                limits: Limits::default(),
            })
            .expect("commit")
            .task_id;
        world.store.mark_acceptance_logged(&id).expect("marker");
        id
    }

    /// The task left `running` with one attempt, dispatched or not.
    fn running(world: &World, class_id: &str, marked: bool) -> String {
        let id = accepted(world, class_id, false);
        let attempt = world.store.begin_attempt(&id).unwrap().expect("attempt");
        if marked {
            assert!(world
                .store
                .mark_dispatching(&id, &attempt.attempt_id)
                .unwrap());
        }
        id
    }

    fn registry(world: &World, host: &Arc<LogHost>) -> Arc<DirectedTasks> {
        DirectedTasks::new(
            host.clone(),
            TaskStoreState::Open(Arc::clone(&world.store)),
            TaskLimits::default(),
        )
    }

    fn code(world: &World, id: &str) -> (maos_task_store::StoredState, Option<String>) {
        let view = world.store.task(id).unwrap().unwrap();
        (view.state, view.reason)
    }

    fn safe(max_dispatches: u32) -> RecoveryRules {
        RecoveryRules {
            replay_safe_classes: vec!["native.mira.peer_signal".into()],
            max_dispatches,
        }
    }

    #[test]
    fn no_runner_still_terminalizes() {
        use maos_task_store::StoredState::Failed;
        let world = World::new();
        let host = world.host();
        let waiting = accepted(&world, "installed.probe", false);
        let unsent = running(&world, "installed.probe", false);
        let tasks = registry(&world, &host);
        assert_eq!(tasks.recovery_state(), RecoveryState::Booting);
        let report = tasks.recover(&RecoveryRules::default(), true).unwrap();
        assert_eq!(report.abandoned, vec![unsent.clone()]);
        assert_eq!(tasks.recovery_state(), RecoveryState::Pass1Done);
        tasks.boot_complete(true);
        assert_eq!(tasks.recovery_state(), RecoveryState::BootComplete);
        for id in [waiting, unsent] {
            assert_eq!(code(&world, &id), (Failed, Some("spirit_unloaded".into())));
            assert_eq!(host.rows(&format!("task.{id}:failed")), 1);
        }
    }

    #[test]
    fn requires_assertion_never_dispatches() {
        use maos_task_store::StoredState::Failed;
        let world = World::new();
        let host = world.host();
        let id = accepted(&world, "installed.probe", true);
        let tasks = registry(&world, &host);
        let report = tasks.recover(&RecoveryRules::default(), true).unwrap();
        assert_eq!(report.assertion_not_replayable, vec![id.clone()]);
        let turns = Arc::new(Turns {
            host: Arc::clone(&host),
            runs: AtomicUsize::new(0),
            row_present_at_delivery: Mutex::new(Vec::new()),
        });
        tasks.register("probe", turns.clone());
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(turns.runs.load(Ordering::SeqCst), 0);
        assert_eq!(
            code(&world, &id),
            (Failed, Some("assertion_not_replayable".into()))
        );
    }

    #[test]
    fn a_dispatched_attempt_runs_again_only_for_a_listed_safe_class_below_the_limit() {
        use maos_task_store::StoredState::{Accepted, Failed};
        let world = World::new();
        let host = world.host();
        let safe_task = running(&world, "native.mira.peer_signal", true);
        let unsafe_task = running(&world, "installed.probe", true);
        let free_text = running(&world, "native.mira.peer_free_text", true);
        let report = registry(&world, &host).recover(&safe(2), true).unwrap();
        assert_eq!(report.rerun, vec![safe_task.clone()]);
        assert_eq!(report.interrupted, vec![unsafe_task, free_text]);
        assert_eq!(code(&world, &safe_task), (Accepted, None));

        // Its second attempt is dispatched and lost too: the limit is reached.
        let second = world.store.begin_attempt(&safe_task).unwrap().unwrap();
        world
            .store
            .mark_dispatching(&safe_task, &second.attempt_id)
            .unwrap();
        let report = registry(&world, &host).recover(&safe(2), true).unwrap();
        assert_eq!(report.retry_exhausted, vec![safe_task.clone()]);
        assert_eq!(
            code(&world, &safe_task),
            (Failed, Some("retry_exhausted".into()))
        );
    }

    #[test]
    fn a_second_recovery_changes_nothing_and_an_unlisted_safe_class_is_not_run_again() {
        let world = World::new();
        let host = world.host();
        let id = running(&world, "native.mira.peer_signal", true);
        let first = registry(&world, &host)
            .recover(&RecoveryRules::default(), true)
            .unwrap();
        assert_eq!(first.interrupted, vec![id.clone()]);
        let before = world.store.task(&id).unwrap();
        let second = registry(&world, &host)
            .recover(&RecoveryRules::default(), true)
            .unwrap();
        assert!(second.interrupted.is_empty() && second.terminal.appended.is_empty());
        assert_eq!(world.store.task(&id).unwrap(), before);
        assert_eq!(host.rows(&format!("task.{id}:failed")), 1);
    }

    #[test]
    fn a_missing_halt_resolution_is_restored_from_its_decision() {
        let world = World::new();
        let host = world.host();
        let id = running(&world, "installed.probe", true);
        let attempt = world.store.attempts(&id).unwrap()[0].attempt_id.clone();
        world
            .store
            .terminalize(
                &id,
                &attempt,
                &maos_task_store::decide(&maos_task_store::Evidence {
                    halt: Some(("halt-9", "Pending")),
                    ..Default::default()
                }),
            )
            .unwrap();
        *host.decision.lock().unwrap() = Some("terminated");
        let report = registry(&world, &host)
            .recover(&RecoveryRules::default(), true)
            .unwrap();
        assert_eq!(report.halt_resolutions_repaired, 1);
        assert_eq!(
            world.store.task(&id).unwrap().unwrap().halt_resolution,
            Some("terminated".into())
        );
        assert_eq!(host.rows(&format!("task.{id}:halt_resolved")), 1);
    }
}

/// Story 43.10 — an erasure is reported complete only once it is verified, and a boot finishes one a kill cut short.
mod task_erasure {
    use super::*;

    const ACTOR: &str = "operator:single-bearer";

    fn asked(tasks: &Arc<DirectedTasks>, text: &str) -> String {
        let id = tasks
            .accept(&operator(), "probe", text, Some(text), None)
            .unwrap()
            .task_id;
        tasks.release(&id);
        finished(tasks, &id);
        id
    }

    #[test]
    fn unverifiable_completion_is_refused() {
        let world = World::new();
        let host = world.host();
        let (tasks, _turns) = world.boot(&host);
        let id = asked(&tasks, "erasable");
        // A reader holding a snapshot keeps the write-ahead log from being truncated.
        let reader = rusqlite::Connection::open(
            world
                ._dir
                .path()
                .join("tasks")
                .join(maos_task_store::DB_FILE),
        )
        .expect("a reader");
        reader
            .execute_batch("BEGIN; SELECT COUNT(*) FROM task;")
            .expect("a held snapshot");

        let report = tasks.erase_actor(ACTOR).expect("the intent");
        assert_eq!(report.pending, vec![id.clone()]);
        assert!(report.erased.is_empty());
        assert_eq!(world.store.pending_erasures().unwrap(), vec![id.clone()]);

        reader.execute_batch("COMMIT").expect("release");
        let report = tasks.erase_actor(ACTOR).expect("the intent again");
        assert_eq!(report.erased, vec![id]);
        assert!(world.store.pending_erasures().unwrap().is_empty());
    }

    #[test]
    fn a_boot_finishes_an_erasure_before_intake_and_journals_a_task_it_ended() {
        let world = World::new();
        let waiting = world.commit("never dispatched");
        let host = world.host();
        host.log
            .write_accepted(
                &TaskRecord {
                    task_id: waiting.clone(),
                    spirit_id: "probe".to_owned(),
                    origin: "door".to_owned(),
                    actor: "op:alice".to_owned(),
                    state: TaskState::Queued,
                    result: None,
                    halt: None,
                    reason: None,
                    accepted_ns: 1,
                    ended_ns: None,
                    operation_id: Some("op".to_owned()),
                    replay_until_ns: None,
                },
                0,
            )
            .expect("its acceptance row");
        world.store.mark_acceptance_logged(&waiting).unwrap();
        world.store.begin_erasure("op:alice").expect("the intent");

        let (tasks, turns) = world.boot(&world.host());
        assert!(world.store.pending_erasures().unwrap().is_empty());
        assert_eq!(host.rows(&format!("task.{waiting}:failed")), 1);
        let record = tasks.get(&waiting).unwrap().unwrap();
        assert_eq!(record.reason.as_deref(), Some("erased"));
        assert_eq!(turns.runs.load(Ordering::SeqCst), 0, "no delivery");
    }
}

/// Epic 43 retrospective A3 — work that failed once, or had to wait, is still done.
mod deferred_work {
    use super::*;
    use maos_bin::directed_task::RecoveryRules;
    use maos_domain::ports::key_management::{KeyManagementPort, KmsError};
    use maos_task_store::StoredState;

    const SAFE: &str = "native.mira.peer_signal";

    /// Run `during` while no read of the store's `table` succeeds.
    fn unreadable<T>(world: &World, table: &str, during: impl FnOnce() -> T) -> T {
        let other = rusqlite::Connection::open(
            world
                ._dir
                .path()
                .join("tasks")
                .join(maos_task_store::DB_FILE),
        )
        .expect("a second connection");
        other
            .execute_batch("PRAGMA foreign_keys = OFF; PRAGMA legacy_alter_table = ON;")
            .expect("pragmas");
        let rename = |from: &str, to: &str| {
            other
                .execute_batch(&format!("ALTER TABLE {from} RENAME TO {to}"))
                .expect("rename");
        };
        rename(table, "away");
        let result = during();
        rename("away", table);
        result
    }

    fn accept(tasks: &Arc<DirectedTasks>, text: &str) -> String {
        tasks
            .accept(&operator(), "probe", text, None, None)
            .expect("accept")
            .task_id
    }

    /// F5: a safe task goes back to waiting under one life's rules; the next life's Host file no longer lets it run.
    #[test]
    fn a_waiting_task_dispatched_before_is_judged_by_the_rules_of_this_start() {
        let listed = |max_dispatches| RecoveryRules {
            replay_safe_classes: vec![SAFE.into()],
            max_dispatches,
        };
        for (now, runs, end) in [
            (listed(2), 1, (StoredState::Completed, None)),
            (
                RecoveryRules::default(),
                0,
                (StoredState::Failed, Some("interrupted_effect_unknown")),
            ),
            (listed(1), 0, (StoredState::Failed, Some("retry_exhausted"))),
        ] {
            let world = World::new();
            let host = world.host();
            let id = world.commit_class("left behind", SAFE);
            world.store.mark_acceptance_logged(&id).unwrap();
            let attempt = world.store.begin_attempt(&id).unwrap().expect("attempt");
            assert!(world
                .store
                .mark_dispatching(&id, &attempt.attempt_id)
                .unwrap());
            let start = |rules: &RecoveryRules| {
                let tasks = DirectedTasks::new(
                    host.clone(),
                    TaskStoreState::Open(Arc::clone(&world.store)),
                    TaskLimits::default(),
                );
                tasks.recover(rules, true).expect("recover");
                tasks
            };
            // The first start puts it back; the Host stops before its Spirit registers.
            drop(start(&listed(2)));
            assert_eq!(
                world.store.task(&id).unwrap().unwrap().state,
                StoredState::Accepted
            );

            let tasks = start(&now);
            let turns = Arc::new(Turns {
                host: Arc::clone(&host),
                runs: AtomicUsize::new(0),
                row_present_at_delivery: Mutex::new(Vec::new()),
            });
            tasks.register("probe", turns.clone());
            finished(&tasks, &id);
            let view = world.store.task(&id).unwrap().unwrap();
            assert_eq!((view.state, view.reason.as_deref()), end, "{now:?}");
            assert_eq!(turns.runs.load(Ordering::SeqCst), runs, "{now:?}");
        }
    }

    /// F6: the caller has its answer; one failed read of the store must not leave the task waiting for a restart.
    #[test]
    fn a_task_whose_release_could_not_read_the_store_still_runs() {
        let world = World::new();
        let host = world.host();
        let (tasks, turns) = world.boot(&host);
        let id = tasks
            .accept_admitted(&operator(), "probe", "acknowledged", None, None, "op")
            .expect("accept")
            .task_id;
        unreadable(&world, "task", || tasks.release(&id));
        assert_eq!(finished(&tasks, &id).state, TaskState::Completed);
        assert_eq!(turns.runs.load(Ordering::SeqCst), 1);
    }

    /// F7 (b): a paused Spirit's waiting task does not hold back the row an ended task is owed.
    #[test]
    fn an_owed_row_is_written_while_a_paused_spirit_has_a_task_waiting() {
        let world = World::new();
        let host = world.host();
        host.fail_terminal.store(true, Ordering::SeqCst);
        let (tasks, _turns) = world.boot(&host);
        let ended = accept(&tasks, "ended");
        finished(&tasks, &ended);
        host.paused.store(true, Ordering::SeqCst);
        let waiting = accept(&tasks, "waiting");
        host.fail_terminal.store(false, Ordering::SeqCst);
        wait_until("the owed row", || {
            world.store.task(&ended).unwrap().unwrap().terminal_logged
        });
        assert_eq!(
            world.store.task(&waiting).unwrap().unwrap().state,
            StoredState::Accepted
        );
    }

    /// F7 (a): a resolution row stays owed when the owed rows cannot be read.
    #[test]
    fn a_halt_resolution_row_stays_owed_when_the_store_cannot_be_read() {
        let world = World::new();
        let host = world.host();
        *host.halt.lock().unwrap() = Some(TaskHalt {
            halt_id: "halt-1".into(),
            state: "PendingResolution".into(),
        });
        let (tasks, _turns) = world.boot(&host);
        let id = accept(&tasks, "halted");
        finished(&tasks, &id);
        assert!(world
            .store
            .record_halt_resolution("halt-1", "resumed")
            .is_ok());
        unreadable(&world, "task_halt_resolution", || {
            assert!(tasks.record_halt_resolution("halt-1", "resumed").is_err());
            tasks.reconcile_terminal();
        });
        wait_until("the resolution row", || {
            host.rows(&format!("task.{id}:halt_resolved")) == 1
        });
    }

    /// F7 (c): an operator may resolve a halt after the task's claims have retired. The row is written once and its
    /// claim goes with the others.
    #[test]
    fn a_halt_resolved_after_the_claims_retired_is_logged_and_leaves_no_claim() {
        let world = World::new();
        let host = world.host();
        *host.halt.lock().unwrap() = Some(TaskHalt {
            halt_id: "halt-late".into(),
            state: "PendingResolution".into(),
        });
        let (tasks, _turns) = world.boot(&host);
        let id = accept(&tasks, "halted");
        finished(&tasks, &id);
        wait_until("the terminal marker", || {
            world.store.task(&id).unwrap().unwrap().terminal_logged
        });
        let until = world.store.task(&id).unwrap().unwrap().replay_until_ns;
        world.clock.0.store(until.unwrap() + 1, Ordering::SeqCst);
        wait_until("the claims to retire", || {
            world.store.task(&id).unwrap().unwrap().claims_retired
        });

        tasks
            .record_halt_resolution("halt-late", "resumed")
            .unwrap();
        tasks
            .record_halt_resolution("halt-late", "resumed")
            .unwrap();
        assert_eq!(host.rows(&format!("task.{id}:halt_resolved")), 1);
        assert!(world.store.unlogged_halt_resolutions().unwrap().is_empty());
        assert_eq!(
            world.adapter.task_claim_count().unwrap(),
            1,
            "only the store_opened claim is left"
        );
    }

    /// F7 (c): the resolution arrives while the task's claims are half retired. It waits for the last step and is then
    /// logged, without a claim.
    #[test]
    fn a_halt_resolved_while_the_claims_retire_is_logged_after_the_last_step() {
        let world = World::new();
        let host = world.host();
        *host.halt.lock().unwrap() = Some(TaskHalt {
            halt_id: "halt-between".into(),
            state: "PendingResolution".into(),
        });
        let (tasks, _turns) = world.boot(&host);
        tasks.set_sweeps(false);
        let id = accept(&tasks, "halted");
        finished(&tasks, &id);
        wait_until("the terminal marker", || {
            world.store.task(&id).unwrap().unwrap().terminal_logged
        });
        let until = world.store.task(&id).unwrap().unwrap().replay_until_ns;
        world.clock.0.store(until.unwrap() + 1, Ordering::SeqCst);
        world.store.begin_claim_retirement(&id).unwrap();
        tasks
            .record_halt_resolution("halt-between", "resumed")
            .unwrap();
        assert_eq!(host.rows(&format!("task.{id}:halt_resolved")), 0);

        assert_eq!(tasks.sweep_claims(), vec![id.clone()]);
        assert_eq!(host.rows(&format!("task.{id}:halt_resolved")), 1);
        assert_eq!(world.adapter.task_claim_count().unwrap(), 1);
    }

    /// F5 and F6 at a start: the store cannot answer for a waiting task when its Spirit registers, or cannot take the
    /// end the rules ask for. Both are settled without another start.
    #[test]
    fn a_waiting_task_the_store_could_not_settle_at_registration_is_settled_later() {
        for table in ["attempt", "ledger"] {
            let world = World::new();
            let host = world.host();
            let id = world.commit_class("left behind", SAFE);
            world.store.mark_acceptance_logged(&id).unwrap();
            let attempt = world.store.begin_attempt(&id).unwrap().expect("attempt");
            world
                .store
                .mark_dispatching(&id, &attempt.attempt_id)
                .unwrap();
            world
                .store
                .abandon_attempt(&id, &attempt.attempt_id, "interrupted")
                .unwrap();
            let tasks = DirectedTasks::new(
                host.clone(),
                TaskStoreState::Open(Arc::clone(&world.store)),
                TaskLimits::default(),
            );
            tasks.recover(&RecoveryRules::default(), true).unwrap();
            let turns = Arc::new(Turns {
                host: Arc::clone(&host),
                runs: AtomicUsize::new(0),
                row_present_at_delivery: Mutex::new(Vec::new()),
            });
            unreadable(&world, table, || {
                tasks.register("probe", turns.clone());
            });
            let record = finished(&tasks, &id);
            assert_eq!(
                record.reason.as_deref(),
                Some("interrupted_effect_unknown"),
                "{table}"
            );
            assert_eq!(turns.runs.load(Ordering::SeqCst), 0, "{table}");
        }
    }

    /// A Spirit's waiting tasks are listed late, when a new task is accepted and its caller has no answer yet: only the
    /// release queues that one.
    #[test]
    fn a_late_listing_does_not_run_a_task_that_is_not_released() {
        let world = World::new();
        let host = world.host();
        let old = world.commit("left behind");
        world.store.mark_acceptance_logged(&old).unwrap();
        let tasks = DirectedTasks::new(
            host.clone(),
            TaskStoreState::Open(Arc::clone(&world.store)),
            TaskLimits::default(),
        );
        let turns = Arc::new(Turns {
            host: Arc::clone(&host),
            runs: AtomicUsize::new(0),
            row_present_at_delivery: Mutex::new(Vec::new()),
        });
        let new = unreadable(&world, "attempt", || {
            tasks.register("probe", turns.clone());
            tasks
                .accept_admitted(&operator(), "probe", "new", None, None, "op-new")
                .expect("accept")
                .task_id
        });
        finished(&tasks, &old);
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(
            turns.runs.load(Ordering::SeqCst),
            1,
            "only the old task ran"
        );
        tasks.release(&new);
        assert_eq!(finished(&tasks, &new).state, TaskState::Completed);
        assert_eq!(turns.runs.load(Ordering::SeqCst), 2);
    }

    /// A key service that records a halt on the Spirit while it seals the answer.
    struct HaltDuringSeal {
        inner: maos_secrets::LocalMasterKeyKms,
        host: Mutex<Option<Arc<LogHost>>>,
    }

    impl KeyManagementPort for HaltDuringSeal {
        fn wrap_data_key(&self, data_key: &[u8]) -> Result<Vec<u8>, KmsError> {
            self.inner.wrap_data_key(data_key)
        }
        fn unwrap_data_key(&self, wrapped: &[u8]) -> Result<Vec<u8>, KmsError> {
            if let Some(host) = self.host.lock().unwrap().as_ref() {
                *host.halt.lock().unwrap() = Some(TaskHalt {
                    halt_id: "halt-in-seal".into(),
                    state: "PendingResolution".into(),
                });
            }
            self.inner.unwrap_data_key(wrapped)
        }
        fn is_healthy(&self) -> bool {
            self.inner.is_healthy()
        }
    }

    /// F8: the answer is ready and being sealed when the kernel records the halt. The halt wins.
    #[test]
    fn a_halt_recorded_while_the_answer_is_sealed_wins() {
        struct Arming {
            kms: Arc<HaltDuringSeal>,
            host: Arc<LogHost>,
        }
        impl TaskRunner for Arming {
            fn run(
                &self,
                _: [u8; 16],
                text: &str,
                _: Option<&maos_control::Assertion>,
            ) -> Result<String, RunFailure> {
                *self.kms.host.lock().unwrap() = Some(Arc::clone(&self.host));
                Ok(text.to_owned())
            }
        }
        let kms = Arc::new(HaltDuringSeal {
            inner: maos_secrets::LocalMasterKeyKms::from_master_key(&[6u8; 32]).expect("key"),
            host: Mutex::new(None),
        });
        let world = World::sealed_with(
            SealKeys::new(
                Arc::clone(&kms) as Arc<dyn KeyManagementPort>,
                Arc::new(maos_kernel_core::security::RingCryptoProvider),
                "test:log",
            ),
            None,
        );
        let host = world.host();
        let tasks = DirectedTasks::new(
            host.clone(),
            TaskStoreState::Open(Arc::clone(&world.store)),
            TaskLimits::default(),
        );
        tasks.register("probe", Arc::new(Arming { kms, host }));
        let id = accept(&tasks, "answer");
        let record = finished(&tasks, &id);
        assert_eq!(record.state, TaskState::Halted);
        assert_eq!(record.result, None);
        assert_eq!(
            record.halt.map(|halt| halt.halt_id),
            Some("halt-in-seal".into())
        );
    }
}
