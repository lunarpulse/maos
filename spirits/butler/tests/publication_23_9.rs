#![forbid(unsafe_code)]

//! Story 23.9, slice S2c — Butler's side of the MCP execution redesign
//! (AC-N5 unit part).
//!
//! A fake [`FiringHandle`] and barrier-controlled scalar and read ports prove:
//! the publication gate (a dead firing publishes nothing and its `refuse` wipes
//! nothing; the liveness check is evaluated inside the gate; two firings never
//! interleave; a cancel after the check lets the admitted publication finish;
//! the pick's consume is serialized with publication), the admitted pid (the
//! digest hook and the scalar-PID refusal), the unscoped `on_idle` of a Butler
//! with a live port (no network call), `inspect_pick` / `commit_pick` /
//! `finish_pick`, the typed pick effect, lane-busy handling and the
//! runtime-owned handle.
//!
//! It does NOT claim to prove the kernel epoch, mint rows or real I/O
//! cancellation: those are the kernel's N1 and the bin's integration witnesses.
//!
//! ## Plants (one site each, each must turn a named test red)
//! - the per-effect check without the common lock: `a_firing_that_dies_during_its_reads_publishes_nothing`
//! - `refuse` outside the gate: `a_dead_firings_refusal_wipes_nothing`
//! - the liveness check outside the gate: `the_liveness_check_runs_inside_the_gate`
//! - the unscoped `on_idle` performing a network call:
//!   `the_unscoped_on_idle_of_a_butler_with_a_live_port_makes_no_network_call`
//! - consume without the `seq` comparison: `a_replaced_notification_is_not_consumed`
//! - `commit_pick` calling the port: `commit_pick_sends_nothing_and_touches_no_port`

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use butler::__maos_spirit_vtable_Butler;
use butler::{
    parse_linear_note_response, Butler, ButlerError, ButlerInferenceBinding, ButlerMcpError,
    ButlerMcpPort, ButlerSeam, CalendarEvent, EventStatus, FiringHandle, LinearExtractError,
    LinearNoteWritten, MorningDigestRenderer, OptionAction, PairedRead, PickCommit, PickEffect,
    PublicationGate, UnscopedFiring,
};
use maos_domain::halt::HaltReceipt;
use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{
    InferenceError, InferenceRequest, InferenceResponse, ProviderAttribution, StopReason,
    TokenUsage,
};
use maos_domain::ports::mcp::{
    AuditState, McpAttribution, McpError, McpResponse, McpTransportId, NotDispatchedReason,
    UnknownDetail,
};
use maos_domain::ports::{EpistemicScalarPort, InferencePort, ScalarPortError};
use maos_spirit_sdk::clock::{Clock, ScenarioClock, SystemClock, NANOS_PER_DAY};
use maos_spirit_sdk::spirit_test::SpiritTest;

const GOOD: &str = r#"{"pattern":"calendar-conflict","confidence":0.82,"evidence":"Board review overlaps Investor call","options":["linear_note: Track the clash","reminder: remind","snooze: snooze"],"user_preference_drift":0.9}"#;

/// A bounded probe for "this thread is parked on the gate": only the green
/// path ever waits the full bound; a regression is detected, never masked.
const BLOCKED_PROBE: Duration = Duration::from_millis(200);

// ── the fake firing ─────────────────────────────────────────────────────────

struct Firing {
    pid: u32,
    live: AtomicBool,
    gate: OnceLock<Arc<PublicationGate>>,
    armed: AtomicBool,
}

impl Firing {
    fn new(pid: u32) -> Arc<Self> {
        Arc::new(Self {
            pid,
            live: AtomicBool::new(true),
            gate: OnceLock::new(),
            armed: AtomicBool::new(false),
        })
    }

    fn kill(&self) {
        self.live.store(false, Ordering::SeqCst);
    }

    /// From now on `is_current` asserts the gate is held by the caller.
    fn arm(&self, gate: &Arc<PublicationGate>) {
        let _ = self.gate.set(Arc::clone(gate));
        self.armed.store(true, Ordering::SeqCst);
    }
}

impl FiringHandle for Firing {
    fn pid(&self) -> u32 {
        self.pid
    }
    fn deadline(&self) -> Instant {
        Instant::now() + Duration::from_secs(60)
    }
    fn is_current(&self) -> bool {
        if self.armed.load(Ordering::SeqCst) {
            let gate = self.gate.get().expect("armed with a gate");
            assert!(gate.is_held(), "the liveness check ran outside the gate");
        }
        self.live.load(Ordering::SeqCst)
    }
}

// ── the fake ports ──────────────────────────────────────────────────────────

type ReadHook = Arc<dyn Fn(&dyn FiringHandle) + Send + Sync>;
type WriteHook = Arc<dyn Fn(usize) + Send + Sync>;

fn conflict_events() -> Vec<CalendarEvent> {
    let event = |id: &str, start, end| CalendarEvent {
        id: id.into(),
        title: id.into(),
        start_min: start,
        end_min: end,
        status: EventStatus::Confirmed,
    };
    vec![event("evt-a", 540, 600), event("evt-b", 570, 630)]
}

fn lane_busy(server: &str) -> ButlerMcpError {
    ButlerMcpError::CallFailed {
        server: server.into(),
        tool: "t".into(),
        cause: McpError::NotDispatched(NotDispatchedReason::LaneRefused),
    }
}

/// The paired read: counts calls, runs a hook (barrier or kill), and answers a
/// conflict scenario, or lane-busy on both reads when `fail` is set.
#[derive(Default)]
struct HookPort {
    reads: AtomicUsize,
    fail: AtomicBool,
    on_read: Mutex<Option<ReadHook>>,
}

impl HookPort {
    fn set_on_read(&self, hook: impl Fn(&dyn FiringHandle) + Send + Sync + 'static) {
        *self.on_read.lock().unwrap() = Some(Arc::new(hook));
    }
}

#[async_trait::async_trait]
impl ButlerMcpPort for HookPort {
    fn paired_read(&self, firing: &dyn FiringHandle) -> PairedRead {
        self.reads.fetch_add(1, Ordering::SeqCst);
        let hook = self.on_read.lock().unwrap().clone();
        if let Some(hook) = hook {
            hook(firing);
        }
        if self.fail.load(Ordering::SeqCst) {
            return PairedRead {
                calendar: Err(lane_busy("calendar")),
                comms: Err(lane_busy("slack")),
            };
        }
        PairedRead {
            calendar: Ok(conflict_events()),
            comms: Ok(Vec::new()),
        }
    }
    async fn fetch_figma_summary(
        &self,
        _firing: &dyn FiringHandle,
    ) -> Result<serde_json::Value, ButlerMcpError> {
        Ok(serde_json::json!({}))
    }
}

/// The scalar write: logs `start:n` / `end:n` around an optional hook, never
/// halts. The hook is where a test parks the writer (it holds the gate).
#[derive(Default)]
struct GatedScalar {
    log: Mutex<Vec<String>>,
    calls: AtomicUsize,
    on_write: Mutex<Option<WriteHook>>,
}

impl GatedScalar {
    fn set_on_write(&self, hook: impl Fn(usize) + Send + Sync + 'static) {
        *self.on_write.lock().unwrap() = Some(Arc::new(hook));
    }
    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
    fn writes(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl EpistemicScalarPort for GatedScalar {
    fn write_scalar(
        &self,
        _spirit_pid: u32,
        _spirit_id: &str,
        _tag: &str,
        _value: f64,
        _derived_from: &str,
    ) -> Result<Option<HaltReceipt>, ScalarPortError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        self.log.lock().unwrap().push(format!("start:{n}"));
        let hook = self.on_write.lock().unwrap().clone();
        if let Some(hook) = hook {
            hook(n);
        }
        self.log.lock().unwrap().push(format!("end:{n}"));
        Ok(None)
    }
}

/// A model port that answers a queue of replies (then `fallback`), counting
/// calls and running an optional hook first.
struct ScriptedInference {
    replies: Mutex<VecDeque<String>>,
    fallback: String,
    calls: AtomicUsize,
    on_call: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl ScriptedInference {
    fn new(replies: &[&str], fallback: &str) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies.iter().map(|r| (*r).to_owned()).collect()),
            fallback: fallback.to_owned(),
            calls: AtomicUsize::new(0),
            on_call: Mutex::new(None),
        })
    }
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
    fn set_on_call(&self, hook: impl Fn() + Send + Sync + 'static) {
        *self.on_call.lock().unwrap() = Some(Arc::new(hook));
    }
}

impl InferencePort for ScriptedInference {
    fn complete(&self, _req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let hook = self.on_call.lock().unwrap().clone();
        if let Some(hook) = hook {
            hook();
        }
        let text = self
            .replies
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| self.fallback.clone());
        Ok(InferenceResponse {
            text,
            stop_reason: StopReason::StopSequence,
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
                reasoning_tokens: None,
            },
            provider_attribution: ProviderAttribution {
                provider_id: "anthropic".into(),
                endpoint_url: "test://scripted".into(),
                model_id: None,
            },
            applied: Default::default(),
        })
    }
}

// ── the rig ─────────────────────────────────────────────────────────────────

fn seam() -> ButlerSeam {
    ButlerSeam {
        inference: None,
        mint: Arc::new(|pid, _: &str| Ok(CapabilityToken::new(TokenId::ZERO, pid, 0, [0u8; 64]))),
        digest: Arc::new(MorningDigestRenderer::new(
            "unused".into(),
            "unused".into(),
            Arc::new(|_, _| {}),
            Arc::new(SystemClock::UTC),
        )),
        rollover: false,
        clock: Arc::new(SystemClock::UTC),
        acceptance: None,
        scene_butler: Arc::default(),
        context: None,
        gates: Arc::default(),
    }
}

struct Rig {
    butler: Butler,
    port: Arc<HookPort>,
    scalar: Arc<GatedScalar>,
    channel: Arc<Mutex<Option<serde_json::Value>>>,
    hook_pids: Arc<Mutex<Vec<u32>>>,
    clock: Arc<ScenarioClock>,
}

/// A Butler over the fake read port, the fake scalar port and an output
/// channel, with a recording post-pass hook. `model` binds an inference port;
/// `attached_pid` attaches it through a seam whose pid source resolves to it.
fn rig(model: Option<&Arc<ScriptedInference>>, attached_pid: Option<u32>) -> Rig {
    let port = Arc::new(HookPort::default());
    let scalar = Arc::new(GatedScalar::default());
    let channel = Arc::new(Mutex::new(None));
    let hook_pids = Arc::new(Mutex::new(Vec::new()));
    let clock = Arc::new(ScenarioClock::new(20_514 * NANOS_PER_DAY, 0));
    let mut butler = Butler::new()
        .with_clock(Arc::clone(&clock) as Arc<dyn Clock>)
        .with_output_channel(Arc::clone(&channel))
        .with_scalar_port(Arc::clone(&scalar) as Arc<dyn EpistemicScalarPort>)
        .with_mcp_port(Arc::clone(&port) as Arc<dyn ButlerMcpPort>);
    if let Some(model) = model {
        let binding = Arc::new(Mutex::new(Some(ButlerInferenceBinding {
            provider_id: "anthropic".into(),
            model_id: None,
            mint: Arc::new(|| Ok((CapabilityToken::new(TokenId::ZERO, 41, 0, [0u8; 64]), 41))),
        })));
        let port = Arc::clone(model) as Arc<dyn InferencePort + Send + Sync>;
        butler = butler.with_deferred_inference_port(port, binding);
    }
    if let Some(pid) = attached_pid {
        butler = seam()
            .attach("butler", butler, || None, Arc::new(move || Some(pid)))
            .unwrap();
    }
    let pids = Arc::clone(&hook_pids);
    butler = butler.with_post_pass_hook(Arc::new(move |pid| pids.lock().unwrap().push(pid)));
    Rig {
        butler,
        port,
        scalar,
        channel,
        hook_pids,
        clock,
    }
}

/// One live pass of a fresh always-live firing at pid 1.
fn live_pass(rig: &Rig) {
    rig.butler.idle_pass_scoped(&*Firing::new(1));
}

fn decisions_recorded(rig: &Rig) -> usize {
    rig.clock.set_ns(rig.clock.now_ns() + NANOS_PER_DAY);
    rig.butler.acceptance_window().offers
}

// ── the publication gate ────────────────────────────────────────────────────

/// Catches: a pass that publishes (notification, output, scalar write,
/// assessment, hook) for a firing that died during its reads — the stale
/// firing landing after cancellation.
#[test]
fn a_firing_that_dies_during_its_reads_publishes_nothing() {
    let rig = rig(None, None);
    let firing = Firing::new(7);
    let dying = Arc::clone(&firing);
    rig.port.set_on_read(move |_| dying.kill());

    rig.butler.idle_pass_scoped(&*firing);

    assert!(rig.butler.last_notification().is_none(), "no notification");
    assert!(rig.butler.last_assessment().is_none(), "no assessment");
    assert!(rig.channel.lock().unwrap().is_none(), "no output");
    assert_eq!(rig.scalar.writes(), 0, "no scalar write");
    assert!(
        rig.hook_pids.lock().unwrap().is_empty(),
        "no post-pass hook"
    );
    assert!(rig.butler.take_pass_error().is_none(), "no refusal either");
}

/// Structural control for the test above: the same pass with a live firing
/// publishes the whole set, numbers the notification and runs the hook at the
/// firing's pid. Not a counted plant.
#[test]
fn a_live_firing_publishes_the_whole_set() {
    let rig = rig(None, None);
    let first = Firing::new(7);
    rig.butler.idle_pass_scoped(&*first);
    let n1 = rig.butler.last_notification().expect("a notification");
    assert!(n1.seq > 0, "a stored notification carries its sequence");
    assert!(rig.channel.lock().unwrap().is_some());
    assert_eq!(rig.scalar.writes(), 1);
    assert!(rig.butler.last_assessment().is_some());
    assert_eq!(*rig.hook_pids.lock().unwrap(), vec![7]);
    rig.butler.idle_pass_scoped(&*Firing::new(7));
    let n2 = rig.butler.last_notification().expect("a notification");
    assert!(n2.seq > n1.seq, "the sequence strictly increases");
}

/// Catches: `refuse` outside the gate (or without the liveness check) — a
/// dead firing's refusal wiping the notification a newer firing published.
#[test]
fn a_dead_firings_refusal_wipes_nothing() {
    let model = ScriptedInference::new(&[GOOD, "not json"], "not json");
    let rig = rig(Some(&model), None);
    live_pass(&rig);
    let kept = rig.butler.last_notification().expect("published by pass 1");

    let firing = Firing::new(7);
    let dying = Arc::clone(&firing);
    model.set_on_call(move || dying.kill());
    rig.butler.idle_pass_scoped(&*firing);

    assert_eq!(model.calls(), 2, "the second firing reached the model");
    let now = rig.butler.last_notification().expect("not wiped");
    assert_eq!(now.seq, kept.seq, "the newer publication stands");
    assert!(rig.channel.lock().unwrap().is_some(), "output not wiped");
    assert!(rig.butler.take_pass_error().is_none(), "no stale refusal");
}

/// Structural control: a LIVE firing's malformed completion refuses typed and
/// clears the previous notification (the existing review BH-3 behaviour).
#[test]
fn a_live_firings_refusal_still_clears_the_previous_notification() {
    let model = ScriptedInference::new(&[GOOD, "not json"], "not json");
    let rig = rig(Some(&model), None);
    live_pass(&rig);
    assert!(rig.butler.last_notification().is_some());
    live_pass(&rig);
    assert!(rig.butler.last_notification().is_none(), "cleared");
    assert!(rig.channel.lock().unwrap().is_none(), "output cleared");
    assert!(matches!(
        rig.butler.take_pass_error(),
        Some(ButlerError::Proposal(_))
    ));
}

/// Catches: removing the check immediately before `infer_proposal` — a dead
/// firing still paying for a model call (a cancel AFTER the check may waste
/// one call; a firing dead BEFORE it must not).
#[test]
fn a_dead_firing_never_reaches_the_model() {
    let model = ScriptedInference::new(&[], GOOD);
    let rig = rig(Some(&model), None);
    let firing = Firing::new(7);
    let dying = Arc::clone(&firing);
    rig.port.set_on_read(move |_| dying.kill());

    rig.butler.idle_pass_scoped(&*firing);

    assert_eq!(model.calls(), 0, "no inference for a dead firing");
    assert!(rig.butler.last_notification().is_none());
}

/// Catches: the liveness check evaluated outside the gate (before taking it),
/// where a newer firing can still publish between the check and the effects.
#[test]
fn the_liveness_check_runs_inside_the_gate() {
    let rig = rig(None, None);
    let firing = Firing::new(7);
    let armed = Arc::clone(&firing);
    let gate = Arc::clone(rig.butler.gate());
    // After the reads, the only `is_current` left is the publication's: it
    // asserts the gate is held by the caller.
    rig.port.set_on_read(move |_| armed.arm(&gate));

    rig.butler.idle_pass_scoped(&*firing);

    assert!(
        rig.butler.last_assessment().is_some(),
        "the check was reached"
    );
}

/// Catches: a publication without the common lock — two firings' effects
/// interleaving (A's scalar write still parked when B's begins).
#[test]
fn two_firings_never_interleave_their_publications() {
    let rig = rig(None, None);
    let (entered_tx, entered_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (entered_tx, release_rx) = (Mutex::new(entered_tx), Mutex::new(release_rx));
    rig.scalar.set_on_write(move |call| {
        if call == 0 {
            entered_tx.lock().unwrap().send(()).unwrap();
            release_rx.lock().unwrap().recv().unwrap();
        }
    });
    let (read_tx, read_rx) = mpsc::channel::<u32>();
    let read_tx = Mutex::new(read_tx);
    rig.port
        .set_on_read(move |firing| read_tx.lock().unwrap().send(firing.pid()).unwrap());

    let (a, b) = (Firing::new(1), Firing::new(2));
    let butler_a = rig.butler.clone();
    let first = thread::spawn(move || butler_a.idle_pass_scoped(&*a));
    assert_eq!(read_rx.recv().unwrap(), 1);
    entered_rx.recv().unwrap(); // A holds the gate, parked in its scalar write

    let butler_b = rig.butler.clone();
    let (b_done_tx, b_done_rx) = mpsc::channel::<()>();
    let second = thread::spawn(move || {
        butler_b.idle_pass_scoped(&*b);
        b_done_tx.send(()).unwrap();
    });
    assert_eq!(read_rx.recv().unwrap(), 2, "B finished its reads");
    assert!(
        b_done_rx.recv_timeout(BLOCKED_PROBE).is_err(),
        "B must wait at the gate while A publishes"
    );
    assert_eq!(rig.scalar.log(), vec!["start:0"], "B wrote nothing yet");

    release_tx.send(()).unwrap();
    first.join().unwrap();
    second.join().unwrap();
    assert_eq!(
        rig.scalar.log(),
        vec!["start:0", "end:0", "start:1", "end:1"],
        "all-or-none, one firing after the other"
    );
}

/// Catches: a pick's consume outside the gate — it must not complete while a
/// firing is mid-publication, and it must then see the firing's notification
/// (`NotificationChanged`), never consume the replaced one.
#[test]
fn a_pick_commit_is_serialized_with_publication() {
    let rig = rig(None, None);
    live_pass(&rig);
    let plan = rig.butler.inspect_pick(1).expect("a plan");

    let (entered_tx, entered_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (entered_tx, release_rx) = (Mutex::new(entered_tx), Mutex::new(release_rx));
    rig.scalar.set_on_write(move |call| {
        if call == 1 {
            entered_tx.lock().unwrap().send(()).unwrap();
            release_rx.lock().unwrap().recv().unwrap();
        }
    });
    let publisher = rig.butler.clone();
    let firing = Firing::new(1);
    let publishing = thread::spawn(move || publisher.idle_pass_scoped(&*firing));
    entered_rx.recv().unwrap(); // the second firing holds the gate mid-publication

    let picker = rig.butler.clone();
    let (done_tx, done_rx) = mpsc::channel();
    let committing = thread::spawn(move || {
        done_tx
            .send(picker.commit_pick(plan, "deep", &UnscopedFiring::new(1)))
            .unwrap();
    });
    assert!(
        done_rx.recv_timeout(BLOCKED_PROBE).is_err(),
        "the consume must wait for the publication"
    );

    release_tx.send(()).unwrap();
    publishing.join().unwrap();
    committing.join().unwrap();
    assert!(matches!(
        done_rx.recv().unwrap(),
        Err(ButlerMcpError::NotificationChanged)
    ));
}

/// Catches: a second liveness check between effects (D-23-9-09 `finish`): a
/// firing cancelled after its admission still finishes the whole publication,
/// never half of it.
#[test]
fn a_cancel_after_the_check_finishes_the_publication() {
    let rig = rig(None, None);
    let firing = Firing::new(7);
    let dying = Arc::clone(&firing);
    // The kill lands inside the scalar write: after the admission, before the
    // last effect (the assessment).
    rig.scalar.set_on_write(move |_| dying.kill());

    rig.butler.idle_pass_scoped(&*firing);

    assert!(rig.butler.last_notification().is_some());
    assert!(rig.channel.lock().unwrap().is_some());
    assert_eq!(rig.scalar.writes(), 1);
    assert!(
        rig.butler.last_assessment().is_some(),
        "the effect after the scalar write still ran"
    );
    assert_eq!(*rig.hook_pids.lock().unwrap(), vec![7]);
}

// ── the admitted pid ────────────────────────────────────────────────────────

/// Catches: the post-pass hook taking its pid from the seam's pid source
/// instead of the admitted pid on the handle, or running for a dead firing.
#[test]
fn the_post_pass_hook_runs_at_the_admitted_pid_only_for_a_live_firing() {
    let rig = rig(None, Some(5));
    // The firing is admitted at the pid the seam binds (5): the scalar write
    // and the hook both go out at it.
    rig.butler.idle_pass_scoped(&*Firing::new(5));
    assert_eq!(*rig.hook_pids.lock().unwrap(), vec![5]);

    let dead = Firing::new(9);
    dead.kill();
    rig.butler.idle_pass_scoped(&*dead);
    assert_eq!(
        *rig.hook_pids.lock().unwrap(),
        vec![5],
        "a dead firing runs no hook"
    );
}

/// Catches: the scalar write going out for a firing admitted at another pid
/// than the scalar port's bound pid (a replaced SCB's firing).
#[test]
fn a_scalar_write_at_another_pid_is_refused() {
    let rig = rig(None, Some(5));

    rig.butler.idle_pass_scoped(&*Firing::new(6));

    assert_eq!(rig.scalar.writes(), 0, "the scalar port is never called");
    assert!(
        matches!(
            rig.butler.take_pass_error(),
            Some(ButlerError::ScalarPidMismatch {
                firing: 6,
                bound: Some(5)
            })
        ),
        "typed refusal"
    );
    assert!(
        rig.butler.last_notification().is_none(),
        "nothing published"
    );
    assert!(rig.butler.last_assessment().is_none());
    assert!(rig.hook_pids.lock().unwrap().is_empty(), "no hook");

    rig.butler.idle_pass_scoped(&*Firing::new(5));
    assert_eq!(rig.scalar.writes(), 1, "the bound pid writes");
}

// ── the unscoped on_idle ────────────────────────────────────────────────────

/// Catches: the unscoped `on_idle` of a Butler with a live port reading over
/// the network (no wall, no cancellation) instead of refusing typed.
#[test]
fn the_unscoped_on_idle_of_a_butler_with_a_live_port_makes_no_network_call() {
    let rig = rig(None, None);
    let vtable = __maos_spirit_vtable_Butler();
    let mut harness = SpiritTest::new(&rig.butler, &vtable);
    harness.fixture_mut().invoke_on_idle = true;
    harness.run();

    assert_eq!(rig.port.reads.load(Ordering::SeqCst), 0, "no read at all");
    let error = rig.butler.take_pass_error().expect("refused typed");
    assert!(
        matches!(error, ButlerError::ScopedFiringRequired),
        "{error:?}"
    );
    assert_eq!(error.to_string(), "scoped firing required");
    assert!(rig.butler.last_notification().is_none());
    assert!(rig.butler.last_assessment().is_none());
}

// ── lane-busy (L8) ──────────────────────────────────────────────────────────

/// Both reads refused by their busy lanes, inference bound: a LIVE firing
/// refuses typed and clears the pending option; a dead firing clears nothing.
/// Catches: the refusal not reaching `refuse` (a stale option stays
/// actionable), or reaching it for a dead firing.
#[test]
fn lane_busy_on_both_reads_refuses_and_clears_only_for_a_live_firing() {
    let model = ScriptedInference::new(&[], GOOD);
    let rig = rig(Some(&model), None);

    live_pass(&rig);
    assert!(rig.butler.last_notification().is_some());
    rig.port.fail.store(true, Ordering::SeqCst);
    let dead = Firing::new(7);
    let dying = Arc::clone(&dead);
    rig.port.set_on_read(move |_| dying.kill());
    rig.butler.idle_pass_scoped(&*dead);
    assert!(
        rig.butler.last_notification().is_some(),
        "a dead firing clears nothing"
    );
    assert!(rig.butler.take_pass_error().is_none());

    *rig.port.on_read.lock().unwrap() = None;
    rig.butler.idle_pass_scoped(&*Firing::new(8));
    assert!(
        rig.butler.last_notification().is_none(),
        "a live firing's refusal clears the pending option"
    );
    assert!(matches!(
        rig.butler.take_pass_error(),
        Some(ButlerError::McpUnavailable { .. })
    ));
    assert_eq!(model.calls(), 1, "the refused pass made no model call");
}

// ── inspect, commit, finish ─────────────────────────────────────────────────

/// Catches: `inspect_pick` consuming, mis-ranging or naming the wrong action.
#[test]
fn inspect_pick_validates_and_consumes_nothing() {
    let rig = rig(None, None);
    live_pass(&rig);
    let seq = rig.butler.last_notification().unwrap().seq;

    let plan = rig.butler.inspect_pick(3).expect("a plan");
    assert_eq!(plan.action, OptionAction::Snooze);
    assert_eq!(plan.notification_seq, seq);
    for bad in [0, 4] {
        assert!(matches!(
            rig.butler.inspect_pick(bad),
            Err(ButlerMcpError::PickOutOfRange { options: 3, .. })
        ));
    }
    assert_eq!(
        rig.butler.last_notification().unwrap().seq,
        seq,
        "still pending"
    );
    assert_eq!(decisions_recorded(&rig), 0, "no decision recorded");
}

/// Catches: consuming without the `seq` comparison — a pick answered against
/// a notification the director never saw, consuming the replacement.
#[test]
fn a_replaced_notification_is_not_consumed() {
    let rig = rig(None, None);
    live_pass(&rig);
    let plan = rig.butler.inspect_pick(1).expect("a plan");
    live_pass(&rig); // replaces the notification between inspect and commit
    let replacement = rig.butler.last_notification().unwrap().seq;
    assert_ne!(replacement, plan.notification_seq);

    let result = rig
        .butler
        .commit_pick(plan, "deep", &UnscopedFiring::new(1));

    assert!(
        matches!(result, Err(ButlerMcpError::NotificationChanged)),
        "{result:?}"
    );
    assert_eq!(
        rig.butler.last_notification().map(|n| n.seq),
        Some(replacement),
        "the replacement is untouched"
    );
    assert_eq!(decisions_recorded(&rig), 0, "nothing recorded or attested");
}

/// Catches (H3): `commit_pick` consuming for a firing that died after its admission — it must
/// check `is_current` INSIDE the gate and record, attest and consume nothing.
#[test]
fn commit_pick_with_a_dead_firing_consumes_nothing_and_checks_inside_the_gate() {
    let rig = rig(None, None);
    live_pass(&rig);
    let plan = rig.butler.inspect_pick(1).unwrap();
    let seq = plan.notification_seq;
    let firing = Firing::new(1);
    firing.arm(rig.butler.gate());
    firing.kill();

    let result = rig.butler.commit_pick(plan, "deep", &*firing);

    assert!(
        matches!(result, Err(ButlerMcpError::FiringNotCurrent)),
        "{result:?}"
    );
    assert_eq!(rig.butler.last_notification().map(|n| n.seq), Some(seq));
    assert_eq!(decisions_recorded(&rig), 0, "nothing recorded or attested");
}

/// Catches: `commit_pick` calling the port (or the network) — it must send
/// nothing; a LinearNote returns owned args, and the decision is recorded and
/// the exact notification consumed.
#[test]
fn commit_pick_sends_nothing_and_touches_no_port() {
    let rig = rig(None, None);
    live_pass(&rig);
    let reads_before = rig.port.reads.load(Ordering::SeqCst);
    let plan = rig.butler.inspect_pick(1).unwrap();
    assert_eq!(plan.action, OptionAction::LinearNote);

    let commit = rig
        .butler
        .commit_pick(plan, "deep", &UnscopedFiring::new(1))
        .expect("committed");

    let args = commit.linear_write().expect("owned write arguments");
    assert_eq!(args.title, "Calendar conflict — evt-a ↔ evt-b");
    assert_eq!(
        args.content,
        "Create a Linear issue to track the conflict resolution"
    );
    assert!(commit.finished().is_none(), "the write is the host's");
    assert_eq!(
        rig.port.reads.load(Ordering::SeqCst),
        reads_before,
        "no port call"
    );
    assert!(rig.butler.last_notification().is_none(), "consumed");
    assert_eq!(decisions_recorded(&rig), 1, "the decision was recorded");
}

/// Catches: Reminder or Snooze depending on any write path: both finish at
/// commit with their local effect, with no Linear arguments.
#[test]
fn reminder_and_snooze_succeed_independent_of_any_lane() {
    let rig = rig(None, None);
    let start = rig.clock.now_ns();
    live_pass(&rig);
    let reminder = rig
        .butler
        .commit_pick(
            rig.butler.inspect_pick(2).unwrap(),
            "deep",
            &UnscopedFiring::new(1),
        )
        .unwrap();
    assert!(reminder.linear_write().is_none());
    let outcome = reminder.finished().expect("finished at commit");
    assert_eq!(outcome.effect, PickEffect::ReminderStub);
    assert!(outcome.reminder_set && outcome.accepted);

    live_pass(&rig);
    let snooze = rig
        .butler
        .commit_pick(
            rig.butler.inspect_pick(3).unwrap(),
            "deep",
            &UnscopedFiring::new(1),
        )
        .unwrap();
    let outcome = snooze.finished().expect("finished at commit");
    assert_eq!(outcome.effect, PickEffect::Snoozed);
    assert!(outcome.snoozed && !outcome.accepted);
    assert_eq!(
        outcome.snooze_until_ns,
        Some(start + 15 * 60 * 1_000_000_000)
    );
}

fn linear_commit(rig: &Rig) -> PickCommit {
    live_pass(rig);
    rig.butler
        .commit_pick(
            rig.butler.inspect_pick(1).unwrap(),
            "deep",
            &UnscopedFiring::new(1),
        )
        .unwrap()
}

/// Catches: `finish_pick` reporting `written` for a write that was not
/// dispatched or whose outcome is unknown, or losing the typed reason.
#[test]
fn finish_pick_maps_the_typed_result_and_never_writes_on_failure() {
    let unknown = UnknownDetail {
        audit: AuditState::IntentOnly,
    };
    let cases: Vec<(Result<LinearNoteWritten, McpError>, PickEffect, bool)> = vec![
        (
            Ok(LinearNoteWritten {
                reference: Some("ENG-1".into()),
            }),
            PickEffect::LinearNoteWritten,
            true,
        ),
        (
            Err(McpError::NotDispatched(NotDispatchedReason::Cancelled)),
            PickEffect::NotDispatched(NotDispatchedReason::Cancelled),
            false,
        ),
        (
            Err(McpError::RemoteOutcomeUnknown(unknown)),
            PickEffect::RemoteOutcomeUnknown(unknown),
            false,
        ),
        (Err(McpError::Unconfigured), PickEffect::Refused, false),
        (
            Err(McpError::Transport("boom".into())),
            PickEffect::Failed(McpError::Transport("boom".into()).to_string()),
            false,
        ),
    ];
    // H4: a server error's message is untrusted remote text; only the code is rendered.
    let canary = "CANARY-ENTITY-ZX81-issue-body-echo";
    let echo_rig = rig(None, None);
    let outcome = Butler::finish_pick(
        linear_commit(&echo_rig),
        Err(McpError::ServerError {
            code: -32602,
            message: format!("invalid issue {canary}"),
        }),
    );
    assert_eq!(
        outcome.effect,
        PickEffect::Failed("server error -32602".into())
    );
    assert!(outcome.message.contains("-32602"), "{}", outcome.message);
    assert!(!outcome.linear_note_written);
    assert!(outcome.accepted);
    assert!(!outcome.message.contains(canary), "{}", outcome.message);
    assert!(!format!("{outcome:?}").contains(canary), "{outcome:?}");
    let rig = rig(None, None);
    for (result, effect, written) in cases {
        let outcome = Butler::finish_pick(linear_commit(&rig), result);
        assert_eq!(outcome.action, OptionAction::LinearNote);
        assert_eq!(outcome.effect, effect);
        assert_eq!(outcome.linear_note_written, written, "{effect:?}");
        assert!(outcome.accepted, "the decision stands in every case");
    }
    // A finished Reminder ignores any result.
    live_pass(&rig);
    let reminder = rig
        .butler
        .commit_pick(
            rig.butler.inspect_pick(2).unwrap(),
            "deep",
            &UnscopedFiring::new(1),
        )
        .unwrap();
    let outcome = Butler::finish_pick(reminder, Err(McpError::Unconfigured));
    assert_eq!(outcome.effect, PickEffect::ReminderStub);
}

/// O5: a not-dispatched or unknown write is an OUTCOME (`Ok`), because the
/// decision was recorded and the option consumed either way.
#[test]
fn a_planned_pick_returns_ok_for_not_dispatched_and_unknown_and_consumes_the_option() {
    let rig = rig(None, None);
    live_pass(&rig);
    let plan = rig.butler.inspect_pick(1).unwrap();
    let write = |_: butler::LinearWriteArgs| -> Result<LinearNoteWritten, McpError> {
        Err(McpError::NotDispatched(NotDispatchedReason::LaneRefused))
    };

    let outcome = rig
        .butler
        .handle_option_pick_planned(plan, "deep", Some(&write))
        .expect("an outcome, not an error");

    assert_eq!(
        outcome.effect,
        PickEffect::NotDispatched(NotDispatchedReason::LaneRefused)
    );
    assert!(!outcome.linear_note_written);
    assert!(rig.butler.last_notification().is_none(), "consumed");
    assert_eq!(outcome.effect.label(), "not_dispatched:lane_refused");
}

fn response(content: serde_json::Value, is_error: bool) -> McpResponse {
    McpResponse::new(
        content,
        is_error,
        McpAttribution::new(
            "linear".into(),
            McpTransportId::Stdio,
            "create_issue".into(),
        ),
    )
}

/// Catches: an extractor that accepts a tool error, a contentless answer (no content, empty or
/// null text, unknown block types only, an empty `structuredContent`, a bare object or
/// string), or drops the issue reference.
#[test]
fn parse_linear_note_response_accepts_and_rejects_the_documented_shapes() {
    use serde_json::json;
    let written = |content| parse_linear_note_response(&response(content, false));
    let ok = |reference: Option<&str>| {
        Ok(LinearNoteWritten {
            reference: reference.map(str::to_owned),
        })
    };
    assert_eq!(
        written(
            json!({"identifier": "ENG-7", "id": "u", "content": [{"type": "text", "text": "created"}]})
        ),
        ok(Some("ENG-7"))
    );
    assert_eq!(
        written(json!({"id": "uuid", "content": [{"type": "text", "text": "created"}]})),
        ok(Some("uuid"))
    );
    assert_eq!(
        written(json!({"content": [{"type": "text", "text": "created"}]})),
        ok(None)
    );
    assert_eq!(
        written(json!({"content": [{"type": "text", "text": r#"{"identifier":"ENG-9"}"#}]})),
        ok(Some("ENG-9")),
        "a JSON text block names the reference"
    );
    assert_eq!(
        written(json!({"structuredContent": {"identifier": "ENG-3"}})),
        ok(Some("ENG-3"))
    );
    for contentless in [
        json!({"content": [{"type": "text"}]}),
        json!({"content": []}),
        json!({"content": [{"type": "text", "text": null}]}),
        json!({"content": [{"type": "text", "text": ""}]}),
        json!({"content": [{"type": "text", "text": "  \n"}]}),
        json!({"content": [{"type": "image", "data": "x"}, {"type": "resource"}]}),
        json!({"structuredContent": {}}),
        json!({"structuredContent": []}),
        json!({"content": [{"type": "text", "text": "created"}, {"type": "text"}]}),
        json!({"content": [{"type": "text", "text": "created"}, {}]}),
        json!({"content": [{"type": "text", "text": "created"}, {"type": 1}]}),
        json!({"content": [{"type": "text", "text": "created"}, {"type": "text", "text": 5}]}),
        json!({"content": [{"type": "text", "text": "created"}], "structuredContent": 5}),
        json!({"content": [{"type": "text", "text": "created"}], "structuredContent": []}),
        json!({"content": "created"}),
        json!({"content": {"type": "text", "text": "created"}}),
        json!({"content": [{"type": "text"}], "structuredContent": {"identifier": "ENG-3"}}),
        json!({"identifier": "ENG-7"}),
        json!({"id": "uuid"}),
        json!([{"type": "text", "text": "created"}]),
        json!("created"),
        serde_json::Value::Null,
        json!({}),
        json!([]),
    ] {
        assert_eq!(
            written(contentless.clone()),
            Err(LinearExtractError),
            "{contentless}"
        );
    }
    assert_eq!(
        parse_linear_note_response(&response(
            json!({"id": "x", "content": [{"type": "text", "text": "e"}]}),
            true
        )),
        Err(LinearExtractError),
        "a tool error is never a written note"
    );
}

// ── the runtime-owned handle and the seam ───────────────────────────────────

/// Catches: a handle that clones into independent state — the door would
/// consume a copy's notification while the firing's Butler keeps its own.
#[test]
fn the_runtime_handle_shares_the_butlers_state() {
    let rig = rig(None, None);
    let handle = rig.butler.runtime_handle();
    let carried = Butler::from_runtime_handle(&*handle).expect("a Butler");

    carried.idle_pass_scoped(&*Firing::new(1));

    assert!(
        rig.butler.last_notification().is_some(),
        "the original sees the handle's publication"
    );
    assert!(Arc::ptr_eq(rig.butler.gate(), carried.gate()));
    let not_a_butler: Arc<dyn std::any::Any + Send + Sync> = Arc::new(5u32);
    assert!(Butler::from_runtime_handle(&*not_a_butler).is_none());
}

/// Catches: gates keyed by anything but the exact Spirit id (an upgrade
/// successor must share its predecessor's gate; another Spirit must not).
#[test]
fn the_seam_keys_one_gate_per_exact_spirit_id_and_retains_no_butler() {
    let seam = seam();
    let attach = |id: &str| {
        seam.attach(id, Butler::new(), || None, Arc::new(|| Some(1)))
            .unwrap()
    };
    let (first, successor, other) = (attach("butler"), attach("butler"), attach("butler-2"));

    assert!(Arc::ptr_eq(first.gate(), successor.gate()));
    assert!(!Arc::ptr_eq(first.gate(), other.gate()));
    assert!(Arc::ptr_eq(&seam.gate_for("butler"), first.gate()));
    assert!(
        seam.scene_butler().is_none(),
        "an unbound Butler is never retained by the seam"
    );
}
