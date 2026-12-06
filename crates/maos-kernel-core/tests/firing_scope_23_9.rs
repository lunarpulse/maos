#![forbid(unsafe_code)]

//! Story 23.9 S1 — the firing scope and the claimed-transition activation epoch (AC-N1).
//!
//! Every wait is a bounded barrier or a bounded yield loop; nothing asserts elapsed time.
//! Run: `cargo nextest run -p maos-kernel-core --test firing_scope_23_9`

use std::any::Any;
use std::collections::BTreeMap;
use std::future::Future;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex, RwLock};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

use maos_kernel_core::scheduler::control_block::{
    make_spirit_obj, make_spirit_obj_with_scoped_idle, AnySpiritObj, FiringScope, LiveScoped,
    Phase, ReadPhase, ScbLifecycleState as S, ScopeRefusal, ScopedIdleHooks, SpiritControlBlock,
    SpiritManifestBundle, StateTransitionError,
};
use maos_kernel_core::scheduler::hook_dispatch::{HookDispatcher, HookOutcome};
use maos_kernel_core::scheduler::idle_watchdog::IdleWatchdog;
use maos_kernel_core::security::manifest::{LifecycleSection, SchedulingSection};
use maos_kernel_core::telemetry::iac_rt::IacRtMetrics;

const WAIT: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------- fixtures

struct Gate {
    entered: Mutex<mpsc::Sender<()>>,
    release: Mutex<mpsc::Receiver<()>>,
}

/// A scoped-idle spirit. `slot` keeps the scope its body ran under.
struct Idler {
    name: &'static str,
    scoped: Arc<AtomicUsize>,
    plain: Arc<AtomicUsize>,
    slot: Arc<Mutex<Option<Arc<FiringScope>>>>,
    gate: Option<Gate>,
    cancel_in_body: bool,
}

impl maos_spirit_abi::lifecycle::Spirit for Idler {
    fn on_idle(&self, _ctx: &mut maos_spirit_abi::ctx::Ctx) {
        self.plain.fetch_add(1, Ordering::SeqCst);
    }
}

fn idler_body(s: &Idler, _ctx: &mut maos_spirit_abi::ctx::Ctx, scope: &Arc<FiringScope>) {
    s.scoped.fetch_add(1, Ordering::SeqCst);
    *s.slot.lock().unwrap() = Some(Arc::clone(scope));
    if s.cancel_in_body {
        scope.cancel();
    }
    if let Some(g) = &s.gate {
        let _ = g.entered.lock().unwrap().send(());
        let _ = g.release.lock().unwrap().recv_timeout(WAIT);
    }
}

fn idler_handle(s: &Idler) -> Arc<dyn Any + Send + Sync> {
    Arc::new(s.name)
}

struct Probe {
    scoped: Arc<AtomicUsize>,
    plain: Arc<AtomicUsize>,
    slot: Arc<Mutex<Option<Arc<FiringScope>>>>,
}

impl Probe {
    fn scope(&self) -> Arc<FiringScope> {
        self.slot.lock().unwrap().clone().expect("body ran")
    }
}

fn idler(
    name: &'static str,
    gate: Option<Gate>,
    cancel_in_body: bool,
) -> (Arc<dyn AnySpiritObj>, Probe) {
    let probe = Probe {
        scoped: Arc::default(),
        plain: Arc::default(),
        slot: Arc::default(),
    };
    let obj = make_spirit_obj_with_scoped_idle(
        Idler {
            name,
            scoped: Arc::clone(&probe.scoped),
            plain: Arc::clone(&probe.plain),
            slot: Arc::clone(&probe.slot),
            gate,
            cancel_in_body,
        },
        ScopedIdleHooks {
            idle: idler_body,
            handle: idler_handle,
        },
    );
    (obj, probe)
}

/// `(gate, entered receiver, release sender)`.
fn gate() -> (Gate, mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    (
        Gate {
            entered: Mutex::new(entered_tx),
            release: Mutex::new(release_rx),
        },
        entered_rx,
        release_tx,
    )
}

fn scb_with(pid: u32, obj: Arc<dyn AnySpiritObj>) -> Arc<SpiritControlBlock> {
    // The monotonic clock must be initialised before any capability or scheduler time read.
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let manifest = SpiritManifestBundle {
        scheduling: SchedulingSection {
            priority_weight: 100,
            yield_every_polls: 64,
            idle_window_ms: 0, // due on the first poll regardless of the monotonic base
        },
        lifecycle: LifecycleSection {
            enabled_hooks: vec!["on_idle".into()],
            telemetry: None,
        },
        ..Default::default()
    };
    let scb = SpiritControlBlock::new(pid, format!("idler-{pid}"), manifest, obj, 0);
    // Fixture: set up before any scope exists.
    scb.state.store(S::Running as u8, Ordering::Release);
    Arc::new(scb)
}

fn dispatcher() -> HookDispatcher {
    let tl = Arc::new(
        maos_kernel_core::iac::transparency_log::TransparencyLogAdapter::open_in_memory(0),
    );
    HookDispatcher::new(tl, Arc::new(IacRtMetrics::new()))
}

fn plain_scb() -> Arc<SpiritControlBlock> {
    scb_with(7, idler("plain", None, false).0)
}

fn live_of(scb: &SpiritControlBlock) -> LiveScoped {
    HookDispatcher::live_scoped_identity(scb).expect("a live identity")
}

/// A leaving writer parked at `at` until `release()`.
struct Parked {
    release: mpsc::Sender<()>,
    join: thread::JoinHandle<Result<S, StateTransitionError>>,
}

fn park_leave(scb: &Arc<SpiritControlBlock>, next: S, at: Phase) -> Parked {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let scb = Arc::clone(scb);
    let join = thread::spawn(move || {
        scb.try_transition_observed(S::Running, next, &|p| {
            if p == at {
                let _ = entered_tx.send(());
                let _ = release_rx.recv_timeout(WAIT);
            }
        })
    });
    entered_rx.recv_timeout(WAIT).expect("writer parked");
    Parked {
        release: release_tx,
        join,
    }
}

impl Parked {
    fn release(self) -> Result<S, StateTransitionError> {
        let _ = self.release.send(());
        self.join.join().expect("writer thread")
    }
}

async fn wait_entered(rx: &mpsc::Receiver<()>) {
    for _ in 0..1_000_000 {
        if rx.try_recv().is_ok() {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("the hook body never entered");
}

// ------------------------------------------------------- AC-N1 T1 .. T6

/// T1. Bug: admission accepts while a leaving writer is between claim and release (odd epoch).
/// Plant 6a (skip only the odd check) reddens this.
#[test]
fn t1_admission_refused_while_leave_is_in_flight() {
    let scb = plain_scb();
    let d = dispatcher();
    let live = live_of(&scb);
    let e = scb.activation_epoch();
    let parked = park_leave(&scb, S::Paused, Phase::AfterClaim);
    assert_eq!(scb.activation_epoch(), e + 1, "the claim makes it odd");
    assert_eq!(
        d.admit_operation_scope(&scb, &live).unwrap_err(),
        ScopeRefusal::Unstable
    );
    assert_eq!(
        HookDispatcher::live_scoped_identity(&scb).unwrap_err(),
        ScopeRefusal::Unstable
    );
    parked.release().expect("the leave completes");
    assert_eq!(scb.activation_epoch(), e + 2);
}

/// T2. Bug: a pause then a resume revives an earlier scope (release stores `e`, or resume
/// bumps nothing and the leave bumped nothing). Plant 4 reddens this.
#[test]
fn t2_pause_then_resume_between_polls_kills_earlier_scope() {
    let scb = plain_scb();
    let d = dispatcher();
    let live = live_of(&scb);
    let e = scb.activation_epoch();
    let scope = d.admit_operation_scope(&scb, &live).expect("admitted");
    assert!(scope.is_live());

    let parked = park_leave(&scb, S::Paused, Phase::AfterCas);
    assert!(!scope.is_live(), "paused");
    scb.try_transition(S::Paused, S::Running).expect("resume");
    assert_eq!(
        scb.activation_epoch(),
        e + 1,
        "a resume never touches the epoch"
    );
    assert!(!scope.is_live(), "running again but the epoch is odd");
    assert_eq!(
        d.admit_operation_scope(&scb, &live).unwrap_err(),
        ScopeRefusal::Unstable
    );
    parked.release().expect("the leave completes");

    assert!(!scope.is_live(), "the earlier scope is dead for good");
    let fresh = live_of(&scb);
    assert_eq!(fresh.epoch, e + 2);
    assert_eq!(
        d.admit_operation_scope(&scb, &live).unwrap_err(),
        ScopeRefusal::Stale,
        "the old identity no longer admits"
    );
    let fresh_scope = d
        .admit_operation_scope(&scb, &fresh)
        .expect("fresh admission");
    assert!(fresh_scope.is_live());
}

/// T3. Bug: the claim is a bare increment, so two overlapping leaving writers make the epoch
/// even again while one is still in flight. Plant 3 reddens this.
#[test]
fn t3_overlapping_leaving_writers_are_serialized() {
    let scb = plain_scb();
    let d = dispatcher();
    let live = live_of(&scb);
    let e = scb.activation_epoch();
    let scope = d.admit_operation_scope(&scb, &live).expect("admitted");

    let a = park_leave(&scb, S::Paused, Phase::AfterClaim);

    let saw_claim = Arc::new(AtomicBool::new(false));
    let spun = Arc::new(AtomicBool::new(false));
    let (spin_tx, spin_rx) = mpsc::channel();
    let b = {
        let (scb, saw_claim, spun) = (Arc::clone(&scb), Arc::clone(&saw_claim), Arc::clone(&spun));
        thread::spawn(move || {
            scb.try_transition_observed(S::Running, S::Paused, &|p| match p {
                Phase::Spinning => {
                    if !spun.swap(true, Ordering::SeqCst) {
                        let _ = spin_tx.send(());
                    }
                }
                Phase::AfterClaim | Phase::AfterCas => saw_claim.store(true, Ordering::SeqCst),
            })
        })
    };
    spin_rx.recv_timeout(WAIT).expect("B reports Spinning");
    assert!(
        !saw_claim.load(Ordering::SeqCst),
        "B never claims while A holds"
    );
    assert_eq!(scb.activation_epoch(), e + 1, "exactly A's claim");
    assert_eq!(
        d.admit_operation_scope(&scb, &live).unwrap_err(),
        ScopeRefusal::Unstable
    );

    a.release().expect("A leaves");
    assert_eq!(
        b.join().expect("B thread"),
        Err(StateTransitionError::RaceLost {
            expected: S::Running,
            actual: S::Paused
        }),
        "B finds Paused and loses without a bump"
    );
    assert!(!saw_claim.load(Ordering::SeqCst));
    scb.try_transition(S::Paused, S::Running).expect("resume");
    assert!(!scope.is_live());
    let fresh = live_of(&scb);
    assert_eq!(fresh.epoch, e + 2, "exactly two increments in total");
}

/// T4. Bug: the claim is not released when the writer panics (the epoch stays odd and every
/// admission is refused forever), or it is restored to the pre-claim value (a scope revives).
/// Plant 5 reddens this.
#[test]
fn t4_writer_panic_releases_the_claim_conservatively() {
    for at in [Phase::AfterClaim, Phase::AfterCas] {
        let scb = plain_scb();
        let d = dispatcher();
        let live = live_of(&scb);
        let e = scb.activation_epoch();
        let scope = d.admit_operation_scope(&scb, &live).expect("admitted");

        let r = catch_unwind(AssertUnwindSafe(|| {
            scb.try_transition_observed(S::Running, S::Paused, &|p| {
                if p == at {
                    panic!("observer boom");
                }
            })
        }));
        assert!(r.is_err());
        assert_eq!(
            scb.activation_epoch(),
            e + 2,
            "even after a panic at {at:?}"
        );
        assert!(
            !scope.is_live(),
            "conservative: the scope is dead at {at:?}"
        );
        if scb.current_state() == S::Paused {
            scb.try_transition(S::Paused, S::Running).expect("resume");
        }
        let fresh = live_of(&scb);
        d.admit_operation_scope(&scb, &fresh)
            .expect("a fresh admission works");
    }
}

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read dir") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            rs_files(&path, out);
        } else if path.extension().is_some_and(|x| x == "rs") {
            out.push(path);
        }
    }
}

/// T5 (structural). Bug: a production writer stores the public `state` directly and so
/// bypasses the claim. The scan reads non-test source (up to the first `#[cfg(test)]`); its
/// control: `control_block.rs` itself must be seen to contain the pattern.
#[test]
fn t5_no_unmediated_state_write_outside_control_block() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rs_files(&root.join("src"), &mut files);
    rs_files(&root.join("../maos-bin/src"), &mut files);
    let (mut control_seen, mut offenders) = (false, Vec::new());
    for file in files {
        let text = std::fs::read_to_string(&file).expect("read source");
        let body = text.split("#[cfg(test)]").next().unwrap_or("");
        let hit = body.contains("state.store") || body.contains("state.compare_exchange");
        if file.ends_with("scheduler/control_block.rs") {
            assert!(
                hit,
                "scan control: the claimed transition's own CAS must be found"
            );
            control_seen = true;
        } else if hit {
            offenders.push(file);
        }
    }
    assert!(control_seen, "the scan reached control_block.rs");
    assert!(
        offenders.is_empty(),
        "unmediated state writes: {offenders:?}"
    );
}

/// T6. Bug: a reader accepts a stale first epoch observation after a complete pause then
/// resume ran between its two reads. Plant 6b (skip only the second read) reddens each half.
#[test]
fn t6_coherent_read_rejects_stale_first_observation() {
    let scb = plain_scb();
    let d = dispatcher();
    let cycle = |p: ReadPhase| {
        assert_eq!(p, ReadPhase::AfterFirstEpochRead);
        scb.try_transition(S::Running, S::Paused).expect("pause");
        scb.try_transition(S::Paused, S::Running).expect("resume");
    };

    // admission
    let live = live_of(&scb);
    let c = scb.activation_epoch();
    assert_eq!(
        d.admit_operation_scope_observed(&scb, &live, &cycle)
            .unwrap_err(),
        ScopeRefusal::Unstable
    );
    assert_eq!(scb.activation_epoch(), c + 2);

    // is_live
    let live = live_of(&scb);
    let scope = d.admit_operation_scope(&scb, &live).expect("admitted");
    assert!(scope.is_live_observed(&|_| {}));
    assert!(
        !scope.is_live_observed(&cycle),
        "the stale first observation is rejected"
    );
}

/// T6b. Bug: cancellation is read before the epoch/state reads, so a cancel landing after
/// it but before admission completes is missed. Plant: move the `is_cancelled()` check back
/// ahead of the first epoch read.
#[test]
fn t6b_cancel_before_the_last_read_is_not_live() {
    let scb = plain_scb();
    let live = live_of(&scb);
    let scope = dispatcher()
        .admit_operation_scope(&scb, &live)
        .expect("admitted");
    assert!(scope.is_live());
    assert!(!scope.is_live_observed(&|_| scope.cancel()));
}

// ------------------------------------------------- dispatcher and scope

/// Bug: the closure resolves the runtime at execution time (or skips the pre-body check) and
/// so runs the replaced predecessor's body; or `SkippedStale` is treated as a firing.
/// Plant 1 (remove the pre-body `is_live()` check) reddens this.
#[test]
fn queued_scoped_firing_skips_replaced_predecessor_then_successor_runs_once() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    rt.block_on(async {
        let (pred, pp) = idler("pred", None, false);
        let (succ, sp) = idler("succ", None, false);
        let scb = scb_with(7, pred);
        let d = dispatcher();

        // Hold the only blocking thread, so the admitted firing queues behind it.
        let (hold_in_tx, hold_in_rx) = mpsc::channel();
        let (hold_rel_tx, hold_rel_rx) = mpsc::channel::<()>();
        let pool_hold = tokio::task::spawn_blocking(move || {
            let _ = hold_in_tx.send(());
            let _ = hold_rel_rx.recv_timeout(WAIT);
        });
        wait_entered(&hold_in_rx).await;

        let mut firing = Box::pin(d.fire_on_idle_scoped(&scb));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(
            matches!(firing.as_mut().poll(&mut cx), Poll::Pending),
            "admitted and queued"
        );

        let mut snapshot = scb.runtime_snapshot();
        snapshot.spirit_obj = succ;
        scb.replace_runtime(snapshot);
        hold_rel_tx.send(()).unwrap();

        assert_eq!(firing.await, HookOutcome::SkippedStale);
        pool_hold.await.unwrap();
        assert_eq!(
            pp.scoped.load(Ordering::SeqCst),
            0,
            "predecessor body never ran"
        );
        assert_eq!(sp.scoped.load(Ordering::SeqCst), 0);
        assert_eq!(scb.last_idle_fire_ns.load(Ordering::Relaxed), 0);

        assert!(matches!(
            d.fire_on_idle_scoped(&scb).await,
            HookOutcome::Fired { .. }
        ));
        assert_eq!(
            sp.scoped.load(Ordering::SeqCst),
            1,
            "a fresh admission runs the successor once"
        );
        assert_eq!(pp.scoped.load(Ordering::SeqCst), 0);
    });
}

/// Bug: the dispatcher's timeout branch does not cancel the scope, or waits on the gate holder.
#[tokio::test(start_paused = true)]
async fn dispatcher_timeout_cancels_scope_while_gate_is_held() {
    let (g, entered, release) = gate();
    let (obj, probe) = idler("t", Some(g), false);
    let scb = scb_with(7, obj);
    let mut d = dispatcher();
    d.firing_ceiling_seconds = 1;
    let d = Arc::new(d);
    let task = {
        let (d, scb) = (Arc::clone(&d), Arc::clone(&scb));
        tokio::spawn(async move { d.fire_on_idle_scoped(&scb).await })
    };
    wait_entered(&entered).await;
    tokio::time::advance(Duration::from_secs(2)).await;
    let outcome = task.await.unwrap();
    assert!(matches!(
        outcome,
        HookOutcome::BudgetExceeded { cap_seconds: 1, .. }
    ));
    let scope = probe.scope();
    assert!(
        scope.is_cancelled(),
        "cancelled while the body is still held"
    );
    assert!(!scope.is_live());
    let _ = release.send(());
}

/// Bug: a dropped dispatch future (the `--once` root) leaves the scope live. Plant: drop the
/// drop-guard `cancel()`. Control: a completed firing leaves its scope uncancelled.
#[tokio::test]
async fn dropped_dispatch_future_cancels_scope_and_completion_does_not() {
    let (g, entered, release) = gate();
    let (obj, probe) = idler("drop", Some(g), false);
    let scb = scb_with(7, obj);
    let d = Arc::new(dispatcher());
    let task = {
        let (d, scb) = (Arc::clone(&d), Arc::clone(&scb));
        tokio::spawn(async move { d.fire_on_idle_scoped(&scb).await })
    };
    wait_entered(&entered).await;
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(probe.scope().is_cancelled());
    let _ = release.send(());

    let (obj, probe) = idler("done", None, false);
    let scb = scb_with(8, obj);
    assert!(matches!(
        d.fire_on_idle_scoped(&scb).await,
        HookOutcome::Fired { .. }
    ));
    assert!(!probe.scope().is_cancelled());
}

/// Bug: a cooperative return after the cancel (or the wall) reports `Fired`.
#[tokio::test]
async fn cooperative_return_after_cancel_is_budget_exceeded() {
    let (obj, probe) = idler("coop", None, true);
    let scb = scb_with(7, obj);
    let outcome = dispatcher().fire_on_idle_scoped(&scb).await;
    assert!(
        matches!(outcome, HookOutcome::BudgetExceeded { .. }),
        "{outcome:?}"
    );
    assert_eq!(probe.scoped.load(Ordering::SeqCst), 1);
}

/// Bug: the scoped-opt-in rule leaks: the unscoped entry runs the scoped body, or the scoped
/// entry changes an object that never opted in.
#[tokio::test]
async fn opt_in_rule_unscoped_entry_and_plain_objects() {
    let (obj, probe) = idler("both", None, false);
    let scb = scb_with(7, obj);
    let d = dispatcher();
    assert!(matches!(
        d.fire_on_idle(&scb).await,
        HookOutcome::Fired { .. }
    ));
    assert_eq!(probe.plain.load(Ordering::SeqCst), 1);
    assert_eq!(probe.scoped.load(Ordering::SeqCst), 0);

    let plain_obj = make_spirit_obj(Idler {
        name: "p",
        scoped: Arc::default(),
        plain: Arc::default(),
        slot: Arc::default(),
        gate: None,
        cancel_in_body: false,
    });
    let plain = scb_with(9, plain_obj);
    assert!(matches!(
        d.fire_on_idle_scoped(&plain).await,
        HookOutcome::Fired { .. }
    ));
    assert_eq!(
        HookDispatcher::live_scoped_identity(&plain).unwrap_err(),
        ScopeRefusal::NotScoped
    );
}

/// Bug: the identity or the admission uses a stale object, a wrong wall, or ignores the state.
#[test]
fn identity_and_admission_bind_object_generation_and_firing_ceiling() {
    let (pred, _) = idler("pred", None, false);
    let (succ, _) = idler("succ", None, false);
    let scb = scb_with(7, pred);
    let mut d = dispatcher();
    d.firing_ceiling_seconds = 5;

    let live = live_of(&scb);
    assert_eq!(live.handle.downcast_ref::<&str>(), Some(&"pred"));
    let before = Instant::now();
    let scope = d.admit_operation_scope(&scb, &live).expect("admitted");
    let after = Instant::now();
    assert_eq!(scope.pid(), 7);
    assert_eq!(scope.generation(), live.generation);
    assert_eq!(scope.epoch(), live.epoch);
    assert!(scope.deadline() >= before + Duration::from_secs(5));
    assert!(
        scope.deadline() <= after + Duration::from_secs(5),
        "the ceiling is the wall"
    );

    let mut snapshot = scb.runtime_snapshot();
    snapshot.spirit_obj = succ;
    scb.replace_runtime(snapshot);
    assert!(!scope.is_live(), "replacement kills the scope");
    assert_eq!(
        d.admit_operation_scope(&scb, &live).unwrap_err(),
        ScopeRefusal::Stale
    );
    let fresh = live_of(&scb);
    assert_eq!(fresh.handle.downcast_ref::<&str>(), Some(&"succ"));
    assert!(fresh.generation > live.generation);

    scb.try_transition(S::Running, S::Paused).unwrap();
    assert_eq!(
        d.admit_operation_scope(&scb, &fresh).unwrap_err(),
        ScopeRefusal::NotRunning
    );
}

/// Swap-versus-gate-holder structural control: a body parked while holding "the gate" never
/// makes replacement, pause, resume, cancel or `is_live()` wait (no lifecycle fence).
#[tokio::test]
async fn transitions_and_cancel_never_wait_on_a_gate_holder() {
    let (g, entered, release) = gate();
    let (obj, probe) = idler("gate", Some(g), false);
    let scb = scb_with(7, obj);
    let d = Arc::new(dispatcher());
    let task = {
        let (d, scb) = (Arc::clone(&d), Arc::clone(&scb));
        tokio::spawn(async move { d.fire_on_idle_scoped(&scb).await })
    };
    wait_entered(&entered).await;
    let scope = probe.scope();
    assert!(scope.is_live());

    let (done_tx, done_rx) = mpsc::channel();
    {
        let (scb, scope) = (Arc::clone(&scb), Arc::clone(&scope));
        thread::spawn(move || {
            scope.cancel();
            let snapshot = scb.runtime_snapshot();
            scb.replace_runtime(snapshot);
            scb.try_transition(S::Running, S::Paused).unwrap();
            scb.try_transition(S::Paused, S::Running).unwrap();
            let _ = done_tx.send(scope.is_live());
        });
    }
    let live = done_rx
        .recv_timeout(WAIT)
        .expect("kernel transitions completed while the gate was held");
    assert!(!live);
    let _ = release.send(());
    assert!(matches!(
        task.await.unwrap(),
        HookOutcome::BudgetExceeded { .. }
    ));
}

fn watchdog_over(
    scbs: &[&Arc<SpiritControlBlock>],
) -> (
    Arc<IdleWatchdog>,
    Arc<RwLock<BTreeMap<u32, Arc<SpiritControlBlock>>>>,
) {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let map = Arc::new(RwLock::new(BTreeMap::new()));
    for scb in scbs {
        scb.last_inbound_frame_ns.store(1, Ordering::Relaxed);
        map.write().unwrap().insert(scb.pid, Arc::clone(scb));
    }
    (
        Arc::new(IdleWatchdog::new(Arc::clone(&map), Arc::new(dispatcher()))),
        map,
    )
}

/// Bug: the idle watchdog still calls the unscoped entry (the scoped body never runs, the
/// plain `on_idle` does). Plant: call `fire_on_idle_guarded` from the watchdog.
#[tokio::test]
async fn watchdog_uses_the_scoped_entry() {
    let (g, entered, release) = gate();
    let (obj, probe) = idler("wd", Some(g), false);
    let scb = scb_with(7, obj);
    let (watchdog, _map) = watchdog_over(&[&scb]);
    let cancel = tokio_util::sync::CancellationToken::new();
    let handle = watchdog.spawn(cancel.child_token());
    wait_entered(&entered).await;
    let _ = release.send(());
    cancel.cancel();
    tokio::time::timeout(WAIT, handle)
        .await
        .expect("watchdog stops")
        .unwrap();
    assert_eq!(probe.scoped.load(Ordering::SeqCst), 1);
    assert_eq!(probe.plain.load(Ordering::SeqCst), 0);
    assert!(scb.last_idle_fire_ns.load(Ordering::Relaxed) > 0);
}

/// Bug: `SkippedStale` is stamped as a fired idle (the Spirit would never be retried).
/// Plant 2 (add `SkippedStale` to the stamped set) reddens this. A leaving writer parked at
/// `AfterClaim` keeps pid 1's epoch odd, so its admission is refused; pid 2 proves the poll ran.
#[tokio::test]
async fn watchdog_does_not_stamp_a_stale_refusal() {
    let (stale_obj, stale_probe) = idler("stale", None, false);
    let stale = scb_with(1, stale_obj);
    let (g, entered, release) = gate();
    let (live_obj, live_probe) = idler("live", Some(g), false);
    let live = scb_with(2, live_obj);

    let parked = park_leave(&stale, S::Paused, Phase::AfterClaim);
    let (watchdog, _map) = watchdog_over(&[&stale, &live]);
    let cancel = tokio_util::sync::CancellationToken::new();
    let handle = watchdog.spawn(cancel.child_token());
    wait_entered(&entered).await;
    let _ = release.send(());
    cancel.cancel();
    tokio::time::timeout(WAIT, handle)
        .await
        .expect("watchdog stops")
        .unwrap();

    assert_eq!(live_probe.scoped.load(Ordering::SeqCst), 1);
    assert!(live.last_idle_fire_ns.load(Ordering::Relaxed) > 0);
    assert_eq!(stale_probe.scoped.load(Ordering::SeqCst), 0);
    assert_eq!(
        stale.last_idle_fire_ns.load(Ordering::Relaxed),
        0,
        "never stamped"
    );
    parked.release().expect("the leave completes");
}
