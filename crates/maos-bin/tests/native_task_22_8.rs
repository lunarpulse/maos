//! Story 22-8 — the native directed leg, in-process: the real `DirectedTasks`, the real Mira,
//! a fake Inference Port, the real `HaltRegistry` (through the kernel's own `invoke_halt`), a
//! real Transparency Log and a real pid-bound memory. A keyless boot of the default cast
//! (Nash with a declared provider, the mode unset) is the one process witness.
#![cfg(all(feature = "network", target_os = "linux"))]
#![forbid(unsafe_code)]

#[path = "support/task_store_kit.rs"]
mod task_store_kit;

use maos_bin::directed_task::{
    halt_for_task, AcceptError, DirectedTasks, RowError, RowWrite, SpiritRunState, TaskHalt,
    TaskHost, TaskLimits, TaskLog, TaskRecord, TaskState,
};
use maos_bin::native_task::{MiraRunner, PidBoundDiagnosisMemory, PidSource};
use maos_domain::halt::HaltReceipt;
use maos_domain::ports::epistemic_scalar::ScalarPortError;
use maos_domain::ports::inference::{
    InferenceError, InferencePort, InferenceRequest, InferenceResponse, ProviderAttribution,
    StopReason, TokenUsage,
};
use maos_domain::ports::EpistemicScalarPort;
use maos_kernel_core::halt::{invoke_halt, HaltRegistry};
use maos_kernel_core::iac::transparency_log::TransparencyLogAdapter;
use maos_kernel_core::journal::JournalAdapter;
use maos_kernel_core::memory::{
    MemoryManagerAdapter, PrincipalNamespaceIndex, PrivateMemoryStore, SharedMemoryStore,
};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PID: u32 = 7;
/// The pid of the scope-attribution test's own Mira: the scope registry is process-wide.
const SCOPE_PID: u32 = 8;
const WAIT: Duration = Duration::from_secs(20);
const KNOWN: &str =
    r#"{"subject":"payments-api","metric":"error_rate","observed":0.42,"baseline":0.02}"#;
/// The strict six-key reply a model gives for [`KNOWN`].
const MODEL_KNOWN: &str = r#"{"subject":"payments-api","metric":"error_rate","observed":0.42,"baseline":0.02,"detail":"42% errors","source_log_ref":"tl:1"}"#;
const SEVERE_UNKNOWN: &str =
    r#"{"subject":"ledger-sync","metric":"queue_skew","observed":9.0,"baseline":1.0}"#;

/// The kernel's own halt path behind the scalar port: what `ButlerOrchestratorAdapter` reaches
/// through the orchestrator, minus the policy evaluation (Mira's handler decides the boundary).
struct HaltingScalar {
    tl: Arc<TransparencyLogAdapter>,
    journal: Arc<JournalAdapter>,
    registry: Arc<HaltRegistry>,
}

impl EpistemicScalarPort for HaltingScalar {
    fn write_scalar(
        &self,
        _pid: u32,
        spirit_id: &str,
        tag: &str,
        value: f64,
        derived_from: &str,
    ) -> Result<Option<HaltReceipt>, ScalarPortError> {
        let payload = maos_domain::frame::EpistemicHaltPayload::new(
            ulid::Ulid::new().to_string(),
            tag.to_owned(),
            value as f32,
            Some(0.5),
            "mira.diagnostic_confidence".to_owned(),
            derived_from.to_owned(),
        )
        .map_err(|e| ScalarPortError::Backend(e.to_string()))?;
        invoke_halt(
            &self.tl,
            &self.journal,
            &self.registry,
            payload,
            PID,
            spirit_id,
            1,
        )
        .map(Some)
        .map_err(|e| ScalarPortError::Backend(e.to_string()))
    }
}

struct FakeInference {
    reply: String,
    calls: Mutex<u32>,
}

impl InferencePort for FakeInference {
    fn complete(&self, _request: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        *self.calls.lock().unwrap() += 1;
        Ok(InferenceResponse {
            text: self.reply.clone(),
            stop_reason: StopReason::StopSequence,
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            provider_attribution: ProviderAttribution {
                provider_id: "fake".into(),
                endpoint_url: "fake://".into(),
                model_id: None,
            },
        })
    }
}

/// The registry's kernel seam over a real Transparency Log: every row a real `TaskLog` writes,
/// a Spirit that is always Running, and the real halt correlation.
struct LogHost {
    log: TaskLog,
    registry: Arc<HaltRegistry>,
}

impl TaskHost for LogHost {
    fn spirit_state(&self, _spirit_id: &str) -> SpiritRunState {
        SpiritRunState::Running
    }

    fn now_ns(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos() as u64
    }

    fn write_accepted(&self, record: &TaskRecord) -> Result<RowWrite, RowError> {
        self.log.write_accepted(record, PID)
    }

    fn write_terminal(&self, record: &TaskRecord) -> Result<RowWrite, RowError> {
        self.log.write_terminal(record, PID)
    }

    fn write_store_opened(&self, store_id: &str) -> Result<RowWrite, RowError> {
        self.log.write_store_opened(store_id)
    }
    fn raise_store_generation(&self, store_id: &str, commit_seq: i64) -> Result<(), RowError> {
        self.log.raise_store_generation(store_id, commit_seq)
    }

    fn retire_claims(&self, task_id: &str, _spirit_id: &str) -> Result<usize, RowError> {
        self.log.retire_claims(task_id, PID)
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

    fn orphan_row(&self, task_id: &str) -> bool {
        self.log.orphan_row(task_id)
    }

    fn halt_since(&self, _spirit_id: &str, since_ns: u64) -> Option<TaskHalt> {
        halt_for_task(&self.registry, PID, since_ns)
    }
}

struct Kernel {
    _dir: tempfile::TempDir,
    store: maos_bin::directed_task::TaskStoreState,
    tl: Arc<TransparencyLogAdapter>,
    journal: Arc<JournalAdapter>,
    registry: Arc<HaltRegistry>,
    memory: Arc<MemoryManagerAdapter>,
}

impl Kernel {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("audit.sqlite");
        let tl =
            Arc::new(TransparencyLogAdapter::open_with_global_legal_holds(&db, &db, 1).unwrap());
        let memory = Arc::new(MemoryManagerAdapter::new(
            Arc::new(PrivateMemoryStore::new(dir.path().join("memory"), 4 * 1024)),
            Arc::new(SharedMemoryStore::open(&db).unwrap()),
            Arc::new(PrincipalNamespaceIndex::open(&db).unwrap()),
            Arc::clone(&tl),
        ));
        let journal = Arc::new(JournalAdapter::open(&dir.path().join("lifecycle.ndjson")).unwrap());
        let store = task_store_kit::task_store_state(dir.path());
        Self {
            _dir: dir,
            store,
            tl,
            journal,
            registry: Arc::new(HaltRegistry::new()),
            memory,
        }
    }

    fn pid_of() -> PidSource {
        Arc::new(|| Some(PID))
    }

    fn mira_runner(&self, inference: Option<Arc<dyn InferencePort + Send + Sync>>) -> MiraRunner {
        self.mira_runner_at(PID, inference)
    }

    /// Mira's runner whose turns are scoped (and logged) under `pid`. The assertion scope is a
    /// process-wide registry keyed by pid, and a turn without an assertion is refused while
    /// another scope holds its pid: tests that hold scopes in parallel need their own pid.
    fn mira_runner_at(
        &self,
        pid: u32,
        inference: Option<Arc<dyn InferencePort + Send + Sync>>,
    ) -> MiraRunner {
        let mira = mira::Mira::default()
            .with_id("mira")
            .with_scalar_port(Arc::new(HaltingScalar {
                tl: Arc::clone(&self.tl),
                journal: Arc::clone(&self.journal),
                registry: Arc::clone(&self.registry),
            }));
        MiraRunner::new(
            mira,
            mira::Mira::default().with_id("mira"),
            inference,
            PidBoundDiagnosisMemory::new(Arc::downgrade(&self.memory), Self::pid_of()),
            None,
            Arc::clone(&self.tl),
            Arc::new(move || Some(pid)),
        )
    }

    /// A fresh registry over the same log: what a restarted Host reads.
    fn tasks(&self) -> Arc<DirectedTasks> {
        DirectedTasks::new(
            Arc::new(LogHost {
                log: TaskLog::new(Arc::clone(&self.tl)),
                registry: Arc::clone(&self.registry),
            }),
            self.store.clone(),
            TaskLimits::default(),
        )
    }
}

fn finished(tasks: &DirectedTasks, id: &str) -> TaskRecord {
    let until = Instant::now() + WAIT;
    loop {
        if let Some(record) = tasks.get(id).unwrap() {
            if !matches!(record.state, TaskState::Queued | TaskState::Running) {
                return record;
            }
        }
        assert!(Instant::now() < until, "task {id} never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The answer length the journaled reply row correlated to `id` holds, read from the log itself.
fn reply_len(log: &TransparencyLogAdapter, id: &str) -> Option<usize> {
    let id = ulid::Ulid::from_string(id).expect("a ULID");
    let row = log
        .query_frames(maos_kernel_core::iac::transparency_log::FrameFilter {
            correlation_id: Some(maos_iac::adapter::mailbox::reply_correlation(
                maos_iac::adapter::mailbox::ReplyLabel::Task,
                id.to_bytes(),
            )),
            ..Default::default()
        })
        .expect("the log reads")
        .pop()?;
    let body: serde_json::Value = serde_json::from_slice(&row.payload_redacted).expect("JSON");
    let len = body["TaskComplete"]["len"].as_u64()?;
    usize::try_from(len).ok()
}

#[test]
fn mira_answers_a_directed_task_and_its_reply_row_is_journaled() {
    let kernel = Kernel::new();
    let fake = Arc::new(FakeInference {
        reply: MODEL_KNOWN.into(),
        calls: Mutex::new(0),
    });
    let tasks = kernel.tasks();
    tasks.register("mira", Arc::new(kernel.mira_runner(Some(fake.clone()))));

    // Free text goes through the fake provider once; the answer carries the deterministic
    // diagnosis, the memory count and the (unrouted) advisory verdict.
    let accepted = tasks
        .accept(
            &operator_actor(),
            "mira",
            "payments-api is throwing errors since the deploy",
            None,
            None,
        )
        .expect("mira is directable");
    let record = finished(&tasks, &accepted.task_id);
    assert_eq!(record.state, TaskState::Completed, "{record:?}");
    let answer: serde_json::Value =
        serde_json::from_str(record.result.as_deref().unwrap()).unwrap();
    assert_eq!(answer["subject"], "payments-api");
    assert_eq!(answer["advisory"], "not_routed");
    assert_eq!(answer["prior_diagnoses"], 0);
    for field in ["finding", "severity", "confidence"] {
        assert!(answer.get(field).is_some(), "{field} in {answer}");
    }
    assert_eq!(*fake.calls.lock().unwrap(), 1);

    // The reply row is in the log before `completed`, and a registry that never ran the task
    // (a restarted Host) reads the same bytes back from it.
    // The reply row is correlated to the attempt (its id is the frame id), not to the task.
    let attempt = match &kernel.store {
        maos_bin::directed_task::TaskStoreState::Open(store) => store
            .attempts(&accepted.task_id)
            .expect("read the attempts")
            .first()
            .expect("the task ran once")
            .attempt_id
            .clone(),
        maos_bin::directed_task::TaskStoreState::Refused(error) => panic!("{error}"),
    };
    assert_ne!(attempt, accepted.task_id, "each dispatch has its own id");
    assert!(
        reply_len(&kernel.tl, &accepted.task_id).is_none(),
        "no reply row is keyed by the task id"
    );
    let len = reply_len(&kernel.tl, &attempt).expect("the reply row precedes the answer");
    assert_eq!(Some(len), record.result.as_deref().map(str::len));
    let restarted = kernel.tasks();
    let again = restarted
        .get(&accepted.task_id)
        .unwrap()
        .expect("read back");
    assert_eq!(again.state, TaskState::Completed);
    assert_eq!(again.result, record.result);

    // The second diagnosis of the subject counts the first (her own pid-bound memory).
    let second = tasks
        .accept(&operator_actor(), "mira", KNOWN, None, None)
        .unwrap();
    let second = finished(&tasks, &second.task_id);
    let answer: serde_json::Value =
        serde_json::from_str(second.result.as_deref().unwrap()).unwrap();
    assert_eq!(answer["prior_diagnoses"], 1);
    assert_eq!(
        *fake.calls.lock().unwrap(),
        1,
        "a JSON signal asks no provider"
    );
}

/// Story 23-5 — a peer task is Mira's diagnosis of the submitted text and nothing else. It
/// reads no count of the operator's earlier diagnoses, writes no record, routes no advisory
/// under Mira's identity and reports no internal denial code; the operator's turn keeps all
/// of that.
#[test]
fn a_peer_task_holds_none_of_the_operators_authority_over_miras_state() {
    use maos_bin::directed_task::{PeerTask, RunFailure, TaskRunner};

    let kernel = Kernel::new();
    let runner = kernel.mira_runner(None);
    let answer = |turn: Result<String, RunFailure>| {
        serde_json::from_str::<serde_json::Value>(&turn.unwrap()).unwrap()
    };

    // The operator's turns accumulate the subject's record.
    assert_eq!(
        answer(runner.run([0; 16], KNOWN, None))["prior_diagnoses"],
        0
    );
    assert_eq!(
        answer(runner.run([0; 16], KNOWN, None))["prior_diagnoses"],
        1
    );

    let peer = PeerTask {
        peer: "partner",
        intent: "a2a-task:send",
    };
    let from_peer = answer(runner.run_peer([0; 16], KNOWN, &peer));
    assert_eq!(
        from_peer["subject"], "payments-api",
        "the peer still gets the diagnosis"
    );
    assert_eq!(
        from_peer["prior_diagnoses"], 0,
        "no count of the operator's diagnoses is read"
    );
    assert_eq!(from_peer["advisory"], "not_routed");
    assert_eq!(
        answer(runner.run([0; 16], KNOWN, None))["prior_diagnoses"],
        2,
        "the record still counts the operator's two diagnoses (a peer write would make it 3)"
    );

    // An advisory route that refuses reports its code to the operator, never to a peer.
    struct Refusing;
    impl mira::AdvisoryRoute for Refusing {
        fn deliver(&self, _: &mira::DiagnosticAdvisory) -> Result<(), String> {
            Err("consent_internal_code".into())
        }
    }
    let routed = MiraRunner::new(
        mira::Mira::default().with_id("mira"),
        mira::Mira::default().with_id("mira"),
        None,
        PidBoundDiagnosisMemory::new(Arc::downgrade(&kernel.memory), Kernel::pid_of()),
        Some(Arc::new(Refusing) as Arc<dyn mira::AdvisoryRoute>),
        Arc::clone(&kernel.tl),
        Kernel::pid_of(),
    );
    assert_eq!(
        answer(routed.run([0; 16], KNOWN, None))["advisory"],
        "denied:consent_internal_code"
    );
    assert_eq!(
        answer(routed.run_peer([0; 16], KNOWN, &peer))["advisory"],
        "not_routed",
        "no internal code reaches a peer"
    );
}

/// A scalar port that only counts its writes.
#[derive(Default)]
struct RecordingScalar(Mutex<Vec<(String, String)>>);

impl EpistemicScalarPort for RecordingScalar {
    fn write_scalar(
        &self,
        _pid: u32,
        spirit_id: &str,
        tag: &str,
        _value: f64,
        _derived_from: &str,
    ) -> Result<Option<HaltReceipt>, ScalarPortError> {
        self.0
            .lock()
            .unwrap()
            .push((spirit_id.to_owned(), tag.to_owned()));
        Ok(None)
    }
}

/// Guards N2: a peer's message must never raise Mira's kernel halt. The operator's instance
/// carries the scalar port and writes it once for a severe signal; the peer's instance has no
/// port, so the SAME signal from a peer writes nothing (a peer turn that ran on the
/// operator's instance would make the second count 2) and still journals its reply row.
#[test]
fn a_peer_task_never_raises_miras_halt_while_the_operators_does() {
    use maos_bin::directed_task::{PeerTask, TaskRunner};

    let kernel = Kernel::new();
    let scalar = Arc::new(RecordingScalar::default());
    let runner = MiraRunner::new(
        mira::Mira::default()
            .with_id("mira")
            .with_scalar_port(Arc::clone(&scalar) as Arc<dyn EpistemicScalarPort>),
        mira::Mira::default().with_id("mira"),
        None,
        PidBoundDiagnosisMemory::new(Arc::downgrade(&kernel.memory), Kernel::pid_of()),
        None,
        Arc::clone(&kernel.tl),
        Kernel::pid_of(),
    );

    runner
        .run([1; 16], SEVERE_UNKNOWN, None)
        .expect("the operator's turn answers");
    assert_eq!(
        scalar.0.lock().unwrap().len(),
        1,
        "the operator's severe turn writes the halt scalar once"
    );

    let peer = PeerTask {
        peer: "partner",
        intent: "a2a-task:send",
    };
    let peer_id = [2; 16];
    let answer = runner
        .run_peer(peer_id, SEVERE_UNKNOWN, &peer)
        .expect("the peer's turn still answers");
    assert_eq!(
        scalar.0.lock().unwrap().len(),
        1,
        "the peer's turn on the same signal writes no scalar"
    );
    let len = reply_len(&kernel.tl, &ulid::Ulid::from_bytes(peer_id).to_string())
        .expect("the peer's reply is journaled");
    assert_eq!(len, answer.len());
}

#[test]
fn a_low_confidence_task_ends_halted() {
    let kernel = Kernel::new();
    let tasks = kernel.tasks();
    tasks.register("mira", Arc::new(kernel.mira_runner(None)));
    let accepted = tasks
        .accept(&operator_actor(), "mira", SEVERE_UNKNOWN, None, None)
        .unwrap();
    let record = finished(&tasks, &accepted.task_id);
    assert_eq!(record.state, TaskState::Halted, "{record:?}");
    let halt = record.halt.expect("the task names its halt");
    assert_eq!(halt.state, "PendingResolution");
    assert!(
        kernel
            .registry
            .pending_halt_ids()
            .iter()
            .any(|id| id.as_str() == halt.halt_id),
        "the halt is pending in the real registry"
    );
    // A restarted registry reads the terminal row, not the answer.
    let again = kernel.tasks().get(&accepted.task_id).unwrap().unwrap();
    assert_eq!(again.state, TaskState::Halted);
}

#[test]
fn the_registry_exists_without_installed_members() {
    // No installed component anywhere: one native runner is all the registry needs.
    let kernel = Kernel::new();
    let tasks = kernel.tasks();
    assert!(!tasks.is_directable("mira"));
    tasks.register("mira", Arc::new(kernel.mira_runner(None)));
    assert!(tasks.is_directable("mira"));
    let accepted = tasks
        .accept(&operator_actor(), "mira", KNOWN, Some("idem-1"), None)
        .unwrap();
    assert!(!accepted.replayed);
    let replayed = tasks
        .accept(&operator_actor(), "mira", KNOWN, Some("idem-1"), None)
        .unwrap();
    assert!(
        replayed.replayed,
        "22-4's idempotency key applies unchanged"
    );
    assert_eq!(replayed.task_id, accepted.task_id);
    finished(&tasks, &accepted.task_id);
}

#[test]
fn a_task_that_is_not_a_signal_ends_failed_with_a_typed_reason() {
    let kernel = Kernel::new();
    let tasks = kernel.tasks();
    tasks.register("mira", Arc::new(kernel.mira_runner(None)));
    let accepted = tasks
        .accept(
            &operator_actor(),
            "mira",
            "the database is slow",
            None,
            None,
        )
        .unwrap();
    let record = finished(&tasks, &accepted.task_id);
    assert_eq!(record.state, TaskState::Failed);
    assert_eq!(record.reason.as_deref(), Some("invalid_task"));
}

#[test]
fn nash_stays_not_directable() {
    let kernel = Kernel::new();
    let tasks = kernel.tasks();
    tasks.register("mira", Arc::new(kernel.mira_runner(None)));
    assert!(!tasks.is_directable("nash"));
    assert_eq!(
        tasks.accept(&operator_actor(), "nash", "architect something", None, None),
        Err(AcceptError::NotDirectable)
    );
}

// ── the keyless default boot (process witness) ──────────────────────────────

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("crates/<crate> has a workspace root")
        .to_path_buf()
}

#[test]
fn the_default_cast_boots_keyless_in_deterministic_mode() {
    let dir = std::env::temp_dir().join(format!("maos-native-22-8-{}", std::process::id()));
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let maos = PathBuf::from(env!("CARGO_BIN_EXE_maos"));
    let maosctl = maos.with_file_name("maosctl");
    let command = |program: &Path| {
        let mut command = Command::new(program);
        command
            .env("HOME", &dir)
            .env("MAOS_HOME", &home)
            .env("XDG_DATA_HOME", dir.join("xdg"))
            .env("MAOS_NOTIFY_DISABLE", "1")
            .env(
                "MAOS_OPERATOR_POLICY_FILE",
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/tests/fixtures/operator-permit-all.cedar"
                ),
            )
            .env_remove("MAOS_INFERENCE_MODE")
            .env_remove("MAOS_REPLAY_CASSETTE")
            .env_remove("MAOS_ANTHROPIC_API_KEY")
            .current_dir(workspace_root());
        command
    };
    let init = command(&maos).arg("init").output().unwrap();
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );
    // The image's default cast: Nash (a declared provider now) and Observer, no inference mode.
    let config = dir.join("host.toml");
    std::fs::write(
        &config,
        format!(
            "[host]\n\n[[host.spirits]]\nmanifest = '{}'\n\n[[host.spirits]]\nmanifest = '{}'\n",
            workspace_root()
                .join("spirits/nash/manifest.toml")
                .display(),
            workspace_root()
                .join("spirits/observer/manifest.toml")
                .display(),
        ),
    )
    .unwrap();
    let mut child = command(&maos)
        .args(["serve", "--config"])
        .arg(&config)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let until = Instant::now() + Duration::from_secs(60);
    let mut running = false;
    while Instant::now() < until {
        let agents = command(&maosctl).arg("agents").output().unwrap();
        let listing = String::from_utf8_lossy(&agents.stdout);
        if agents.status.success()
            && ["nash", "observer"].iter().all(|id| {
                listing
                    .lines()
                    .any(|line| line.starts_with(&format!("{id}\t")) && line.contains("Running"))
            })
        {
            running = true;
            break;
        }
        if child.try_wait().unwrap().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = child.kill();
    let output = child.wait_with_output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        running,
        "the default cast must boot with no key and no mode; stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Story 23-2 F2c (round 2, C1; round 3, P1-11): Mira's turns are serialised AND each caller's
/// mints see its own assertion. Overlapping callers of one runner each wait for the turn before
/// them; none is refused with a busy scope, none mints under another's assertion (the probe
/// records, per invocation, which caller it served and the principal its supply resolved), and no
/// scope outlives its turn.
///
/// The overlap is synchronised at Mira's serialisation point, not before it. The first invocation
/// is HELD at a gate that opens only when `MiraRunner::contended_turns()` shows that every OTHER
/// caller found the turn taken and is waiting for it (the counter is incremented at the lock,
/// `try_lock` failing while the first call owns the turn). Without the serial lock nobody ever
/// finds the turn taken, the gate never opens and the test fails by its own deadline: no
/// scheduling decides the verdict.
struct ScopeProbe {
    /// (caller index parsed from the prompt, the principal the supply resolved) per invocation.
    seen: Mutex<Vec<(usize, Option<String>)>>,
    /// The runner under test, set once it exists (weak: the runner owns this probe).
    runner: std::sync::OnceLock<std::sync::Weak<maos_bin::native_task::MiraRunner>>,
    /// How many other callers must be observed waiting for the turn before the first is released.
    others: usize,
    /// The first invocation takes the gate; later ones pass straight through.
    held: std::sync::atomic::AtomicBool,
    in_flight: std::sync::atomic::AtomicUsize,
    max_in_flight: std::sync::atomic::AtomicUsize,
}

impl InferencePort for ScopeProbe {
    fn complete(&self, request: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        use std::sync::atomic::Ordering::SeqCst;
        let caller: usize = request
            .prompt
            .split("(caller ")
            .nth(1)
            .and_then(|tail| tail.split(')').next())
            .and_then(|digits| digits.parse().ok())
            .expect("the prompt carries the caller index");
        let inside = self.in_flight.fetch_add(1, SeqCst) + 1;
        self.max_in_flight.fetch_max(inside, SeqCst);
        let seen = maos_bin::assertion_supply::supply(SCOPE_PID);
        if !self.held.swap(true, SeqCst) {
            // Hold the first turn open until every other caller is observed blocked at Mira's
            // serial lock while this turn owns it; a gate that never opens fails the test.
            let runner = self
                .runner
                .get()
                .and_then(std::sync::Weak::upgrade)
                .expect("the runner is registered with its probe");
            let until = Instant::now() + WAIT;
            while runner.contended_turns() < self.others {
                assert!(
                    Instant::now() < until,
                    "the other callers never found Mira's turn taken ({} of {}): \
                     the turns are not serialised",
                    runner.contended_turns(),
                    self.others
                );
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        self.seen.lock().unwrap().push((caller, seen));
        self.in_flight.fetch_sub(1, SeqCst);
        Ok(InferenceResponse {
            text: MODEL_KNOWN.into(),
            stop_reason: StopReason::StopSequence,
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            provider_attribution: ProviderAttribution {
                provider_id: "fake".into(),
                endpoint_url: "fake://".into(),
                model_id: None,
            },
        })
    }
}

#[test]
fn overlapping_mira_turns_are_serialised_and_never_share_a_scope() {
    use maos_bin::directed_task::TaskRunner;
    use std::sync::atomic::Ordering::SeqCst;
    let kernel = Kernel::new();
    let tokens: Vec<String> = (0..6)
        .map(|n| format!("t{n}-head.t{n}-claims.t{n}-sig"))
        .collect();
    let probe = Arc::new(ScopeProbe {
        seen: Mutex::new(Vec::new()),
        runner: std::sync::OnceLock::new(),
        others: tokens.len() - 1,
        held: std::sync::atomic::AtomicBool::new(false),
        in_flight: std::sync::atomic::AtomicUsize::new(0),
        max_in_flight: std::sync::atomic::AtomicUsize::new(0),
    });
    let runner = Arc::new(kernel.mira_runner_at(SCOPE_PID, Some(probe.clone())));
    probe.runner.set(Arc::downgrade(&runner)).unwrap();
    let results: Vec<Result<String, &'static str>> = std::thread::scope(|scope| {
        let workers: Vec<_> = tokens
            .iter()
            .enumerate()
            .map(|(n, token)| {
                let runner = &runner;
                scope.spawn(move || {
                    let assertion = maos_control::Assertion::parse(token).unwrap();
                    runner
                        .run(
                            [n as u8 + 1; 16],
                            &format!(
                                "payments-api is throwing errors since the deploy (caller {n})"
                            ),
                            Some(&assertion),
                        )
                        .map_err(|failure| failure.reason)
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap()).collect()
    });
    assert_eq!(
        runner.contended_turns(),
        tokens.len() - 1,
        "every caller but the first found the turn taken and waited for it"
    );
    for result in &results {
        assert!(
            result.is_ok(),
            "no overlapping turn is refused: {results:?}"
        );
    }
    assert_eq!(
        probe.max_in_flight.load(SeqCst),
        1,
        "two Mira turns never ran at once"
    );
    let mut seen = probe.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), tokens.len(), "every caller was served once");
    seen.sort_by_key(|(caller, _)| *caller);
    for (position, (caller, supplied)) in seen.iter().enumerate() {
        assert_eq!(*caller, position, "each caller was served exactly once");
        assert_eq!(
            supplied.as_deref(),
            Some(tokens[*caller].as_str()),
            "caller {caller} minted under its own assertion, not another caller's"
        );
    }
    assert!(
        !maos_bin::assertion_supply::is_scoped(SCOPE_PID),
        "no scope outlives its turns"
    );
}

/// The authenticated operator a door-submitted task is accepted for (Story 24.1): the shared
/// bearer's principal, which these fixtures use wherever they previously had the `director`
/// default.
fn operator_actor() -> maos_domain::ports::OperatorPrincipal {
    maos_domain::ports::OperatorPrincipal::single_bearer(
        maos_domain::ports::BearerAdmission::after_constant_time_match(),
    )
}
