//! Story 43.5 — each dispatch has its own id and a store marker. The registry over the real task store with a scripted
//! Spirit and a router stand-in that applies the router's own rule over the real Transparency Log (a row is delivered
//! only when its write returns `Written`; a repeated frame id is a `Duplicate` that delivers nothing), the re-run gate
//! as a table, the input classes, and the `[host.tasks]` keys. The graded kill and fault at the dispatch is
//! `tests/task_crash/` (K41).

#![forbid(unsafe_code)]

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use maos_bin::directed_task::{
    DirectedTasks, RowError, RowWrite, RunFailure, SpiritRunState, TaskHalt, TaskHost, TaskLimits,
    TaskRecord, TaskRunner, TaskState, TaskStoreState,
};
use maos_bin::task_attempt::{
    effect_key, is_listable_class, may_rerun, AttemptContext, ClassDecl, Effect, RerunInput,
    RerunRefusal, CLASS_MIRA_OPERATOR_TURN, CLASS_MIRA_PEER_FREE_TEXT, CLASS_MIRA_PEER_SIGNAL,
};
use maos_domain::invariants::i3::FrameOrigin;
use maos_iac::adapter::mailbox::{reply_correlation, ReplyLabel};
use maos_kernel_core::iac::transparency_log::{FrameKind, FrameRowWrite, TransparencyLogAdapter};
use maos_task_store::{AcceptRequest, Clock, Limits, SealKeys, StoreConfig, TaskStore};

const DAY_NS: i64 = 86_400_000_000_000;
const SIGNAL: &str =
    r#"{"subject":"payments-api","metric":"error_rate","observed":0.42,"baseline":0.02}"#;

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

fn open_store(dir: &std::path::Path) -> Arc<TaskStore> {
    let kms = maos_secrets::LocalMasterKeyKms::from_master_key(&[8u8; 32]).expect("master key");
    let keys = SealKeys::new(
        Arc::new(kms),
        Arc::new(maos_kernel_core::security::RingCryptoProvider),
        "test:attempt",
    );
    Arc::new(
        TaskStore::open(
            StoreConfig::new(dir.join("tasks")),
            Some(keys),
            Arc::new(ManualClock(AtomicI64::new(1_000 * DAY_NS))),
        )
        .expect("open the store"),
    )
}

/// A kernel stand-in that keeps no log of its own: rows are not the subject here.
#[derive(Default)]
struct QuietHost {
    replies: Mutex<HashMap<String, String>>,
}

impl TaskHost for QuietHost {
    fn spirit_state(&self, _spirit_id: &str) -> SpiritRunState {
        SpiritRunState::Running
    }
    fn now_ns(&self) -> u64 {
        1
    }
    fn write_accepted(&self, _: &TaskRecord) -> Result<RowWrite, RowError> {
        Ok(RowWrite::Written)
    }
    fn write_terminal(&self, _: &TaskRecord) -> Result<RowWrite, RowError> {
        Ok(RowWrite::Written)
    }
    fn write_store_opened(&self, _: &str) -> Result<RowWrite, RowError> {
        Ok(RowWrite::Written)
    }
    fn retire_claims(&self, _: &str, _: &str) -> Result<usize, RowError> {
        Ok(0)
    }
    fn reply_result(&self, attempt_id: &str) -> Option<(String, u64)> {
        Some((self.replies.lock().unwrap().get(attempt_id)?.clone(), 2))
    }
    fn orphan_row(&self, _: &str) -> bool {
        false
    }
    fn halt_since(&self, _: &str, _: u64) -> Option<TaskHalt> {
        None
    }
}

/// A Spirit that, when its turn is delivered, reads what the store says about the attempt it was handed.
struct Probe {
    store: Arc<TaskStore>,
    host: Arc<QuietHost>,
    seen: Mutex<Vec<(String, String, u32, bool, bool)>>,
    /// `(effect key handed to the runner, the key of its task and class)`.
    keys: Mutex<Vec<(String, String)>>,
}

impl TaskRunner for Probe {
    fn run(
        &self,
        attempt_id: [u8; 16],
        text: &str,
        _assertion: Option<&maos_control::Assertion>,
    ) -> Result<String, RunFailure> {
        let attempt = ulid::Ulid::from_bytes(attempt_id).to_string();
        self.host
            .replies
            .lock()
            .unwrap()
            .insert(attempt, format!("answer to {text}"));
        Ok(format!("answer to {text}"))
    }

    fn run_attempt(
        &self,
        attempt: &AttemptContext<'_>,
        text: &str,
        assertion: Option<&maos_control::Assertion>,
    ) -> Result<String, RunFailure> {
        let id = ulid::Ulid::from_bytes(attempt.attempt_id).to_string();
        self.keys.lock().unwrap().push((
            attempt.effect_key.clone(),
            effect_key(attempt.task_id, &attempt.class.id),
        ));
        let stored = self.store.attempt(&id).unwrap().expect("the attempt row");
        let view = self.store.task(attempt.task_id).unwrap().unwrap();
        self.seen.lock().unwrap().push((
            attempt.task_id.to_owned(),
            id.clone(),
            attempt.attempt_n,
            // The marker was committed before the runner was called, and the task names this attempt.
            stored.dispatch_possible,
            view.current_attempt.as_deref() == Some(id.as_str()),
        ));
        self.run(attempt.attempt_id, text, assertion)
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

/// R6 (marker before the call; attempt id is the wire id): the runner sees a committed marker, the attempt id is its
/// own ULID, and it is neither the task's id nor the one another task got.
#[test]
fn the_marker_is_committed_before_the_runner_is_called_and_the_attempt_has_its_own_id() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = open_store(dir.path());
    let host = Arc::new(QuietHost::default());
    let tasks = DirectedTasks::new(
        host.clone(),
        TaskStoreState::Open(Arc::clone(&store)),
        TaskLimits::default(),
    );
    let probe = Arc::new(Probe {
        store: Arc::clone(&store),
        host: Arc::clone(&host),
        seen: Mutex::new(Vec::new()),
        keys: Mutex::new(Vec::new()),
    });
    tasks.register("probe", probe.clone());
    let first = tasks
        .accept(&operator(), "probe", "one", None, None)
        .expect("accept");
    let second = tasks
        .accept(&operator(), "probe", "two", None, None)
        .expect("accept");
    finished(&tasks, &first.task_id);
    finished(&tasks, &second.task_id);

    let seen = probe.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    for (task, attempt, n, marker_at_call, current) in &seen {
        assert_ne!(task, attempt, "the wire id is not the task id");
        assert_eq!(*n, 1);
        assert!(
            *marker_at_call,
            "dispatch_possible was committed before the call"
        );
        assert!(*current, "the task names the attempt as its current one");
    }
    assert_ne!(seen[0].1, seen[1].1);
    // The effect key the pump hands a runner is the task's and the class's, never the attempt's.
    let keys = probe.keys.lock().unwrap().clone();
    assert_eq!(keys.len(), 2);
    for (handed, expected) in &keys {
        assert_eq!(handed, expected);
    }
    let ended = store.attempt(&seen[0].1).unwrap().unwrap();
    assert_eq!(ended.ended.as_deref(), Some("completed"));
}

/// R6 (own id, delivery): the first attempt's marker and assignment row committed and nothing was delivered. The
/// second attempt has a new frame id, the router writes and delivers it, the Spirit sees exactly one assignment. The
/// router's own rule is applied to the real log: a repeated frame id is a `Duplicate` that delivers nothing, which is
/// what reusing the task id as the retry's frame id would meet.
#[test]
fn duplicate_frame_id_is_never_reused_on_retry() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = open_store(dir.path());
    let log = TransparencyLogAdapter::open_in_memory(0x43_05);
    let task = store
        .accept(&AcceptRequest {
            origin: "door",
            actor: "op:alice",
            spirit_id: "probe",
            text: "retry me",
            requires_assertion: false,
            class_id: "installed.probe",
            operation_id: "op",
            key: None,
            limits: Limits::default(),
        })
        .expect("accept")
        .task_id;
    store.mark_acceptance_logged(&task).unwrap();

    // The router: write the assignment row under the frame id; deliver only if the write returned `Written`.
    let delivered = AtomicUsize::new(0);
    let route = |frame_id: [u8; 16]| -> FrameRowWrite {
        let write = log
            .insert_frame_event_with_id(
                Some(frame_id),
                FrameKind::TaskAssign,
                7,
                "@maos-shell",
                "probe",
                None,
                "standard",
                b"assignment",
                FrameOrigin::Kernel,
            )
            .into_inner();
        if write == FrameRowWrite::Written {
            delivered.fetch_add(1, Ordering::SeqCst);
        }
        write
    };

    // Attempt 1: the marker and the assignment row committed, then the delivery never happened (the row is there,
    // the counter is rolled back for the test's purposes: what the Spirit received is what is asserted below).
    store.mark_acceptance_logged(&task).unwrap();
    let first = store.begin_attempt(&task).unwrap().expect("attempt 1");
    assert!(store.mark_dispatching(&task, &first.attempt_id).unwrap());
    let first_id = ulid::Ulid::from_string(&first.attempt_id)
        .unwrap()
        .to_bytes();
    assert_eq!(route(first_id), FrameRowWrite::Written);
    delivered.store(0, Ordering::SeqCst);
    assert!(store
        .abandon_attempt(&task, &first.attempt_id, "abandoned")
        .unwrap());

    // Attempt 2: a new id, so the router writes and delivers it, once.
    let second = store.begin_attempt(&task).unwrap().expect("attempt 2");
    assert_ne!(second.attempt_id, first.attempt_id);
    assert!(store.mark_dispatching(&task, &second.attempt_id).unwrap());
    let second_id = ulid::Ulid::from_string(&second.attempt_id)
        .unwrap()
        .to_bytes();
    assert_eq!(route(second_id), FrameRowWrite::Written);
    assert_eq!(
        delivered.load(Ordering::SeqCst),
        1,
        "the Spirit received one assignment"
    );

    // The mutant: the task id as the frame id of the retry is a duplicate of the first, and delivers nothing.
    let task_bytes = ulid::Ulid::from_string(&task).unwrap().to_bytes();
    assert_eq!(
        route(task_bytes),
        FrameRowWrite::Written,
        "first use of that id"
    );
    assert_eq!(
        route(task_bytes),
        FrameRowWrite::Duplicate,
        "a reused id is refused"
    );
    assert_eq!(
        delivered.load(Ordering::SeqCst),
        2,
        "the duplicate delivered nothing"
    );

    // The reply correlates to the second attempt, never to the first attempt or the task.
    assert_ne!(
        reply_correlation(ReplyLabel::Task, first_id),
        reply_correlation(ReplyLabel::Task, second_id)
    );
    assert_ne!(
        reply_correlation(ReplyLabel::Task, task_bytes),
        reply_correlation(ReplyLabel::Task, second_id)
    );
}

/// R6 (reply correlation): a reply row written for attempt 2 is read as attempt 2's answer and as nobody else's.
#[test]
fn a_reply_row_belongs_to_its_attempt_alone() {
    let log = Arc::new(TransparencyLogAdapter::open_in_memory(0x43_06));
    let reader = maos_bin::directed_task::TaskLog::new(Arc::clone(&log));
    let (task, first, second) = (ulid::Ulid::new(), ulid::Ulid::new(), ulid::Ulid::new());
    let body = serde_json::to_vec(&maos_domain::frame::FramePayload::TaskComplete(
        maos_domain::frame::TaskCompletePayload {
            result: "attempt two answered".into(),
        },
    ))
    .unwrap();
    let _ = log.insert_frame_event_with_correlation(
        FrameKind::TaskComplete,
        7,
        None,
        &reply_correlation(ReplyLabel::Task, second.to_bytes()),
        "standard",
        &body,
        FrameOrigin::SpiritAuto,
    );
    assert_eq!(
        reader.reply_result(&second.to_string()).map(|row| row.0),
        Some("attempt two answered".to_owned())
    );
    assert!(reader.reply_result(&first.to_string()).is_none());
    assert!(reader.reply_result(&task.to_string()).is_none());
}

/// R6 (gate): unlisted class, `unknown` effect, `requires_assertion`, a count at `max_dispatches` refuse; all
/// satisfied allows. The inputs are the store's and the Host file's, never the log's.
#[test]
fn the_rerun_gate_refuses_each_unsafe_input_and_allows_one_safe_one() {
    let listed = vec![CLASS_MIRA_PEER_SIGNAL.to_owned()];
    let ok = RerunInput {
        class_id: CLASS_MIRA_PEER_SIGNAL,
        effect: Effect::SideEffectFree,
        replay_safe_classes: &listed,
        dispatches_possible: 1,
        max_dispatches: 2,
        requires_assertion: false,
    };
    assert_eq!(may_rerun(&ok), Ok(()));
    assert_eq!(
        may_rerun(&RerunInput {
            effect: Effect::EffectKeyed,
            ..ok
        }),
        Ok(()),
        "an effect-keyed class qualifies too"
    );
    assert_eq!(
        may_rerun(&RerunInput {
            replay_safe_classes: &[],
            ..ok
        }),
        Err(RerunRefusal::ClassNotListed),
        "the default list is empty: nothing is re-run"
    );
    assert_eq!(
        may_rerun(&RerunInput {
            effect: Effect::Unknown,
            ..ok
        }),
        Err(RerunRefusal::EffectUnknown)
    );
    assert_eq!(
        may_rerun(&RerunInput {
            requires_assertion: true,
            ..ok
        }),
        Err(RerunRefusal::RequiresAssertion)
    );
    assert_eq!(
        may_rerun(&RerunInput {
            dispatches_possible: 2,
            ..ok
        }),
        Err(RerunRefusal::DispatchLimit)
    );
}

/// Story 38.11: a `foreign.<spirit>` class is accepted by the Host file and always effect `unknown`: no operator list
/// and no count makes it re-runnable.
#[test]
fn a_foreign_class_is_never_rerunnable_whatever_the_operator_lists() {
    let foreign = ClassDecl::unknown("foreign.docker-agent");
    assert_eq!(foreign.effect, Effect::Unknown);
    let listed = vec![
        "foreign.docker-agent".to_owned(),
        CLASS_MIRA_PEER_SIGNAL.to_owned(),
    ];
    for dispatches in 0..2 {
        assert_eq!(
            may_rerun(&RerunInput {
                class_id: &foreign.id,
                effect: foreign.effect,
                replay_safe_classes: &listed,
                dispatches_possible: dispatches,
                max_dispatches: 16,
                requires_assertion: false,
            }),
            Err(RerunRefusal::EffectUnknown)
        );
    }
}

/// R6 (expiry, log restored alone): the gate reads the dispatch count from the store. Losing every assignment row
/// from the log (an expiry, a restore to before the row) leaves the decision as it was, and an unsafe class never
/// re-runs.
#[test]
fn the_decision_reads_the_store_and_the_loss_of_the_log_does_not_change_it() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = open_store(dir.path());
    let db = dir.path().join("audit.sqlite");
    let log =
        TransparencyLogAdapter::open_with_global_legal_holds(&db, &db, 1).expect("open the log");
    let task = store
        .accept(&AcceptRequest {
            origin: "a2a",
            actor: "peer",
            spirit_id: "mira",
            text: SIGNAL,
            requires_assertion: false,
            class_id: CLASS_MIRA_PEER_SIGNAL,
            operation_id: "op",
            key: None,
            limits: Limits::default(),
        })
        .expect("accept")
        .task_id;
    store.mark_acceptance_logged(&task).unwrap();
    let attempt = store.begin_attempt(&task).unwrap().unwrap();
    store.mark_dispatching(&task, &attempt.attempt_id).unwrap();
    let id = ulid::Ulid::from_string(&attempt.attempt_id)
        .unwrap()
        .to_bytes();
    assert_eq!(
        log.insert_frame_event_with_id(
            Some(id),
            FrameKind::TaskAssign,
            7,
            "@maos-shell",
            "mira",
            None,
            "standard",
            b"assignment",
            FrameOrigin::Kernel,
        )
        .into_inner(),
        FrameRowWrite::Written
    );

    let listed = vec![CLASS_MIRA_PEER_SIGNAL.to_owned()];
    let decide = |class: &str, effect: Effect| {
        may_rerun(&RerunInput {
            class_id: class,
            effect,
            replay_safe_classes: &listed,
            dispatches_possible: store.dispatches_possible(&task).unwrap(),
            max_dispatches: 2,
            requires_assertion: false,
        })
    };
    let before = (
        decide(CLASS_MIRA_PEER_SIGNAL, Effect::SideEffectFree),
        decide(CLASS_MIRA_PEER_FREE_TEXT, Effect::Unknown),
    );
    assert_eq!(before.0, Ok(()));
    assert_eq!(before.1, Err(RerunRefusal::EffectUnknown));

    // The log loses the assignment row and every sealed id, as an expiry or a restore to an earlier point does.
    {
        let other = rusqlite::Connection::open(&db).expect("a second connection");
        other.busy_timeout(Duration::from_secs(5)).unwrap();
        other
            .execute("DELETE FROM transparency_log", [])
            .expect("lose the rows");
        other
            .execute("DELETE FROM transparency_log_sealed_ids", [])
            .expect("lose the sealed ids");
    }
    let gone = log
        .query_frames(maos_kernel_core::iac::transparency_log::FrameFilter::default())
        .expect("read");
    assert!(gone.is_empty(), "the log no longer holds the row");
    let after = (
        decide(CLASS_MIRA_PEER_SIGNAL, Effect::SideEffectFree),
        decide(CLASS_MIRA_PEER_FREE_TEXT, Effect::Unknown),
    );
    assert_eq!(before, after, "the decision never read the log");
    assert_eq!(
        store.dispatches_possible(&task).unwrap(),
        1,
        "the marked attempt is counted from the store after the log lost its row"
    );
    assert!(
        store
            .attempt(&attempt.attempt_id)
            .unwrap()
            .unwrap()
            .dispatch_possible
    );
}

/// R6 (classes): the class of an input is decided from the input. A valid signal from a peer is side-effect-free;
/// free peer text, the operator's turn and an installed Spirit are `unknown`, so none can be re-run.
#[test]
fn a_class_is_decided_from_the_input() {
    let log = Arc::new(TransparencyLogAdapter::open_in_memory(0x43_09));
    let runner = maos_bin::native_task::MiraRunner::new(
        mira::Mira::default().with_id("mira"),
        mira::Mira::default().with_id("mira"),
        None,
        maos_bin::native_task::PidBoundDiagnosisMemory::new(
            std::sync::Weak::new(),
            Arc::new(|| Some(0x4309_u32)),
        ),
        None,
        log,
        Arc::new(|| Some(0x4309_u32)),
    );
    let class = |peer: bool, text: &str| runner.class_for("mira", peer, text);
    assert_eq!(
        class(true, SIGNAL),
        ClassDecl {
            id: CLASS_MIRA_PEER_SIGNAL.to_owned(),
            effect: Effect::SideEffectFree
        }
    );
    for (peer, text) in [
        (true, "payments-api is throwing errors since the deploy"),
        (
            true,
            r#"{"subject":"","metric":"m","observed":1,"baseline":1}"#,
        ),
        (true, r#"{"subject":"s","metric":"m","observed":1}"#),
    ] {
        assert_eq!(
            class(peer, text),
            ClassDecl {
                id: CLASS_MIRA_PEER_FREE_TEXT.to_owned(),
                effect: Effect::Unknown
            },
            "{text}"
        );
    }
    assert_eq!(
        class(false, SIGNAL),
        ClassDecl {
            id: CLASS_MIRA_OPERATOR_TURN.to_owned(),
            effect: Effect::Unknown
        },
        "the operator's turn is never a signal class"
    );

    struct Installed;
    impl TaskRunner for Installed {
        fn run(
            &self,
            _: [u8; 16],
            _: &str,
            _: Option<&maos_control::Assertion>,
        ) -> Result<String, RunFailure> {
            Ok(String::new())
        }
    }
    assert_eq!(
        Installed.class_for("probe", true, SIGNAL),
        ClassDecl::unknown("installed.probe"),
        "an installed Spirit has no field for an effect key: never effect-keyed"
    );
    assert!(is_listable_class(CLASS_MIRA_PEER_SIGNAL) && is_listable_class("foreign.docker-agent"));
    for never in [
        "installed.probe",
        CLASS_MIRA_OPERATOR_TURN,
        CLASS_MIRA_PEER_FREE_TEXT,
        "native.mira.peer_sign",
        "foreign.",
    ] {
        assert!(!is_listable_class(never), "{never}");
    }
}

/// R6 (no inference port on a re-run): a re-run of a signal attempt completes without the port, which is never
/// called; the first attempt of free text is given it. A port that fails when called proves the re-run is not.
#[test]
fn a_rerun_of_a_signal_gets_no_inference_port() {
    use maos_domain::ports::inference::{
        InferenceError, InferencePort, InferenceRequest, InferenceResponse,
    };
    struct FailingPort(AtomicUsize);
    impl InferencePort for FailingPort {
        fn complete(&self, _: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(InferenceError::Unconfigured)
        }
    }
    let port = Arc::new(FailingPort(AtomicUsize::new(0)));
    let runner = maos_bin::native_task::MiraRunner::new(
        mira::Mira::default().with_id("mira"),
        mira::Mira::default().with_id("mira"),
        Some(Arc::clone(&port) as Arc<dyn InferencePort + Send + Sync>),
        maos_bin::native_task::PidBoundDiagnosisMemory::new(
            std::sync::Weak::new(),
            Arc::new(|| Some(0x430A_u32)),
        ),
        None,
        Arc::new(TransparencyLogAdapter::open_in_memory(0x43_0A)),
        Arc::new(|| Some(0x430A_u32)),
    );
    let signal_class = ClassDecl {
        id: CLASS_MIRA_PEER_SIGNAL.to_owned(),
        effect: Effect::SideEffectFree,
    };
    let peer = maos_bin::directed_task::PeerTask {
        peer: "acme",
        intent: "a2a-task:send",
    };

    // The re-run of a signal completes and never touches the port.
    let answer = runner
        .run_peer_attempt(&attempt_of(2, &signal_class), SIGNAL, &peer)
        .expect("the re-run completes");
    assert!(answer.contains("payments-api"), "{answer}");
    assert_eq!(port.0.load(Ordering::SeqCst), 0);

    // A re-run that would need inference is refused for want of a port; the port is not called.
    let refused = runner.run_peer_attempt(
        &attempt_of(2, &signal_class),
        "free text, not a signal",
        &peer,
    );
    assert!(refused.is_err());
    assert_eq!(
        port.0.load(Ordering::SeqCst),
        0,
        "no port was handed to a re-run"
    );

    // The first attempt of free text is handed the port, so the port above was not withheld by accident.
    let free_class = ClassDecl {
        id: CLASS_MIRA_PEER_FREE_TEXT.to_owned(),
        effect: Effect::Unknown,
    };
    let _ = runner.run_peer_attempt(
        &attempt_of(1, &free_class),
        "free text, not a signal",
        &peer,
    );
    assert_eq!(
        port.0.load(Ordering::SeqCst),
        1,
        "a first attempt may call inference"
    );
}

fn attempt_of(n: u32, class: &ClassDecl) -> AttemptContext<'_> {
    AttemptContext {
        task_id: "01TASKAAAAAAAAAAAAAAAAAAAA",
        attempt_id: ulid::Ulid::new().to_bytes(),
        attempt_n: n,
        class,
        effect_key: effect_key("01TASKAAAAAAAAAAAAAAAAAAAA", &class.id),
    }
}

/// R6 (effect key): the key is the task id and the class id, the same for every attempt, so a receiver that applies
/// one key once applies the effect of two attempts once.
#[test]
fn the_effect_key_is_stable_across_attempts_and_a_receiver_applies_it_once() {
    let class = ClassDecl {
        id: CLASS_MIRA_PEER_SIGNAL.to_owned(),
        effect: Effect::EffectKeyed,
    };
    let receiver = Mutex::new(HashSet::<String>::new());
    let effects = AtomicUsize::new(0);
    let deliver = |attempt: &AttemptContext<'_>| {
        if receiver.lock().unwrap().insert(attempt.effect_key.clone()) {
            effects.fetch_add(1, Ordering::SeqCst);
        }
    };
    let task = "01TASKAAAAAAAAAAAAAAAAAAAA";
    for n in 1..=2 {
        deliver(&AttemptContext {
            task_id: task,
            attempt_id: ulid::Ulid::new().to_bytes(),
            attempt_n: n,
            class: &class,
            effect_key: effect_key(task, &class.id),
        });
    }
    assert_eq!(
        effects.load(Ordering::SeqCst),
        1,
        "two attempts, one effect"
    );
    assert_ne!(
        effect_key(task, &class.id),
        effect_key("01TASKBBBBBBBBBBBBBBBBBBBB", &class.id)
    );
}

#[cfg(feature = "network")]
mod host_keys {
    use maos_bin::host_tasks::TasksSettings;

    fn admit(text: &str) -> Result<TasksSettings, maos_bin::host_config::HostConfigError> {
        TasksSettings::admit(toml::from_str(text).expect("toml"))
    }

    /// R6 (keys): absent and empty mean no class is re-run; an unknown class and zero dispatches are refused at boot
    /// with `host_config_setting`.
    #[test]
    fn replay_safe_classes_default_to_none_and_a_bad_class_or_zero_dispatches_are_refused() {
        for text in ["", "replay_safe_classes = []\n"] {
            let settings = admit(text).expect(text);
            assert!(settings.replay_safe_classes.is_empty(), "{text:?}");
            assert_eq!(settings.max_dispatches, 2);
        }
        let listed =
            admit("replay_safe_classes = [\"native.mira.peer_signal\"]\nmax_dispatches = 3\n")
                .expect("a known class");
        assert_eq!(listed.replay_safe_classes, ["native.mira.peer_signal"]);
        assert_eq!(listed.max_dispatches, 3);
        let foreign =
            admit("replay_safe_classes = [\"foreign.docker-agent\"]\n").expect("accepted, inert");
        assert_eq!(foreign.replay_safe_classes, ["foreign.docker-agent"]);
        for text in [
            "replay_safe_classes = [\"installed.probe\"]\n",
            "replay_safe_classes = [\"native.mira.peer_free_text\"]\n",
            "replay_safe_classes = [\"native.mira.peer_sign\"]\n",
            "replay_safe_classes = [\"\"]\n",
            "max_dispatches = 0\n",
            "max_dispatches = 17\n",
        ] {
            let refused = admit(text).expect_err(text);
            assert_eq!(refused.kind.as_str(), "host_config_setting", "{text}");
        }
    }
}
