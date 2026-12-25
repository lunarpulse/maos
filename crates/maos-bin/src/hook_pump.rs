//! Story 17-4 — the host's two telemetry hook callers.
//!
//! [`HookPump`] is the first production caller of `fire_on_telemetry_event`.
//! It holds exactly one receiver on the root's broad `scalar.tap` channel
//! (`TelemetryStreamAdapter::subscribe_all`) and one delivery task drains it in
//! arrival order, so one emitting thread's writes reach a subscriber in that
//! thread's program order across tags. No per-topic forwarders, no reorder
//! buffer, no tag declarations.
//!
//! [`ConsolidationWatchdog`] is the first production caller of
//! `fire_on_consolidate`: every registered compiled-in Spirit, once per its own
//! idle window while it is `Running` and inbound-quiescent.
//!
//! ## Who receives telemetry
//!
//! `load_admit_start` registers a pid after the granted admission of a
//! compiled-in class and before `start`. Eligibility is decided at every
//! delivery from live state: the SCB is present, `Running`, its CURRENT manifest carries a
//! validated `[lifecycle.telemetry]` declaration, and the form/class policy holds (class
//! `observer`, or a spawned form that lists the hook). Each delivery is held to the
//! declaration's wall, `min(declared cap, 95% of the overall cap)` ([`telemetry_wall`]).
//! A hot-swap that changes the class or declaration under a pid
//! therefore stops (or starts) delivery at the next event. The right to receive
//! comes from the operator admitting the compiled-in class; each grant and
//! revoke is a `governance:telemetry-subscription:*` row at the subscriber's
//! pid. The check and the dispatch are not atomic: a pause in between does
//! not interrupt the hook's computation; 19-2's capability fence refuses the
//! paused Spirit's next issue or verify. IdleWatchdog shares this.
//!
//! ## Accounting
//!
//! Nothing is lost silently: lag is summed from `RecvError::Lagged(n)`, and
//! every registered pid an event did not reach is `ineligible`,
//! `skipped_manifest` or `failed`. A subscriber whose hook panics
//! [`QUARANTINE_AFTER_CONSECUTIVE_PANICS`] times in a row, or exceeds its
//! budget once, is quarantined for that runtime object — a hot-swapped
//! successor starts clean, `resume` does not lift it.
//!
//! ## Handles
//!
//! Both callers hold the scheduler's SCB map and dispatcher WEAKLY. The
//! dispatcher pins the capability registry and through it the audit channel,
//! so a strong handle would make every root's audit drain wait for its
//! timeout. Strong scheduler/dispatcher handles exist only during a dispatch,
//! bounded by its hook budget. Each registered runtime may also have a cached
//! dispatch-only SCB pinning its Spirit snapshot; unregister/shutdown releases
//! it. Hook callers join without a detaching timeout. Only the output-only
//! thread may detach after its bounded drain, with none of these handles.

use std::collections::BTreeMap;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::{Duration, Instant};

use crate::invocation;
use maos_domain::invariants::i7::ScalarTapEvent;
use maos_domain::memory::{
    ForgetNotice, ForgetOutcome, RedistillOutcome, RedistillPendingReason as Pending,
};
use maos_kernel_core::capability::cap_tokens::monotonic_now_ns;
use maos_kernel_core::iac::TransparencyLogAdapter;
use maos_kernel_core::scheduler::control_block::{
    AnySpiritObj, ScbLifecycleState, ScbRuntimeSnapshot, SpiritControlBlock,
};
use maos_kernel_core::scheduler::{HookDispatcher, HookOutcome, SpiritSchedulerAdapter};
use maos_kernel_core::telemetry::TelemetryStreamAdapter;
use observer::{ActivitySink, ObservedActivity};
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

/// The class whose Spirits receive every `scalar.tap` write in the root.
pub const OBSERVER_CLASS: &str = "observer";
/// What a telemetry-subscription grant covers.
pub const SUBSCRIPTION_SCOPE: &str = "scalar.tap.*";
/// Intent of the grant row.
pub const SUBSCRIPTION_GRANTED: &str = "governance:telemetry-subscription:granted";
/// Intent of the revoke row.
pub const SUBSCRIPTION_REVOKED: &str = "governance:telemetry-subscription:revoked";
/// Consecutive hook panics after which a runtime object is quarantined.
pub const QUARANTINE_AFTER_CONSECUTIVE_PANICS: u32 = 3;
/// Slow telemetry deliveries (over 80% of the budget) among a subscriber's last five after which
/// it is quarantined. Counted over telemetry only, and a fast delivery does not erase them.
pub const QUARANTINE_AFTER_SLOW_OF_LAST_FIVE: u32 = 3;
const SLOW_MASK: u8 = 0b1_1111;
// The manifest schema caps `[lifecycle.telemetry].time_cap_seconds` at 5, so no declared
// telemetry wall (`telemetry_wall`) exceeds 5 s: a notification not handled within the
// snapshot's declared wall is an overrun, so one subscriber can never stall the pump for its
// whole overall cap. There is no default wall: a manifest without a validated declaration
// receives no telemetry.
/// The same bound for one subscriber's `on_consolidate` (the watchdog's pass and the privacy
/// notices of a forget): a subscriber cannot stall either for its whole manifest budget.
pub const CONSOLIDATE_WALL: Duration = Duration::from_secs(30);
/// Records the activity sink queues ahead of the writer before it counts
/// overflow.
pub const ACTIVITY_QUEUE_CAPACITY: usize = 4096;

type ScbMap = RwLock<BTreeMap<u32, Arc<SpiritControlBlock>>>;

/// The pump's counters; `in_flight` is the number of dispatches running now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PumpStats {
    /// Dispatches that returned `Fired` or `BudgetWarning80`.
    pub delivered: u64,
    /// Events the broad receiver skipped (`RecvError::Lagged`).
    pub lagged_skipped: u64,
    /// Unread broadcast positions abandoned at the cancellation boundary,
    /// including lag not yet observed by the receiver.
    pub shutdown_skipped: u64,
    /// Event × registered pid pairs not dispatched: SCB absent, not
    /// `Running`, not Observer-class, or quarantined.
    pub ineligible: u64,
    /// Dispatches the manifest's `enabled_hooks` refused.
    pub skipped_manifest: u64,
    /// Dispatches that panicked, exceeded the budget or could not be encoded.
    pub failed: u64,
    /// Dispatches running at the time of the read.
    pub in_flight: u64,
}

/// The pump stopped before the request was served.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PumpStopped;

impl std::fmt::Display for PumpStopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the telemetry hook pump has stopped")
    }
}

impl std::error::Error for PumpStopped {}

/// One stderr line for a panicking hook. Every Spirit-controlled string is
/// `escape_debug`-ed, so no raw control or bidi character reaches a terminal.
pub fn hook_panic_line(
    hook: &str,
    pid: u32,
    spirit_id: &str,
    tag: Option<&str>,
    preview: &str,
) -> String {
    let on_tag = tag
        .map(|tag| format!(" on tag \"{}\"", tag.escape_debug()))
        .unwrap_or_default();
    format!(
        "maos: telemetry pump: {hook} panicked in subscriber pid {pid} (\"{}\"){on_tag}: \"{}\"",
        spirit_id.escape_debug(),
        preview.escape_debug()
    )
}

#[derive(Default)]
struct Counters {
    delivered: AtomicU64,
    lagged_skipped: AtomicU64,
    shutdown_skipped: AtomicU64,
    ineligible: AtomicU64,
    skipped_manifest: AtomicU64,
    failed: AtomicU64,
    in_flight: AtomicU64,
}

/// One registered compiled-in pid.
struct Subscriber {
    spirit_id: String,
    /// The runtime object the strikes and quarantine refer to. `Weak` keeps
    /// the allocation's address unique without keeping the Spirit alive.
    object: Option<Weak<dyn AnySpiritObj>>,
    strikes: u32,
    /// The last five telemetry deliveries, newest in bit 0: 1 = over 80% of the budget.
    slow_history: u8,
    quarantined: bool,
    /// A grant row is outstanding for this pid.
    granted: bool,
    /// The class the outstanding grant was issued under.
    class: String,
    /// The effective telemetry wall the outstanding grant was issued under (`None` when no
    /// grant is outstanding): `min(declared cap, 95% of the overall cap)`.
    wall: Option<Duration>,
    /// Monotonic ns of the last consolidation that was not `SkippedManifest`
    /// (seeded at registration).
    last_consolidate_ns: u64,
}

impl Subscriber {
    /// A dispatch-only SCB over exactly the runtime snapshot the dispatch was checked against,
    /// never installed in the scheduler. It is built per dispatch and kept by nothing but the
    /// dispatch, so a runtime object a swap installed and then undid is not kept alive (and its
    /// session link not held) by a cache.
    fn dispatch_target(
        &self,
        scb: &SpiritControlBlock,
        snapshot: ScbRuntimeSnapshot,
    ) -> Arc<SpiritControlBlock> {
        let target = SpiritControlBlock::new(
            scb.pid,
            scb.spirit_id.clone(),
            Default::default(),
            Arc::clone(&snapshot.spirit_obj),
            scb.boot_nonce,
        );
        // Move the already-read manifest into the view. Eligibility uses the real SCB.
        target.replace_runtime(snapshot);
        Arc::new(target)
    }
}

#[derive(Clone, Copy)]
enum Hook {
    Telemetry,
    Consolidate,
}

impl Hook {
    fn name(self) -> &'static str {
        match self {
            Hook::Telemetry => "on_telemetry_event",
            Hook::Consolidate => "on_consolidate",
        }
    }
}

struct RedistillSlot {
    outcome: Option<RedistillOutcome>,
    principal: String,
    since: u64,
    waiting: bool,
}

struct Shared {
    scbs: Weak<ScbMap>,
    dispatcher: Weak<HookDispatcher>,
    tl: Arc<TransparencyLogAdapter>,
    registry: Mutex<BTreeMap<u32, Subscriber>>,
    counters: Counters,
    stopped: AtomicBool,
    redistill_results: Mutex<BTreeMap<String, RedistillSlot>>,
    /// Hooks that outran their wall and still run: the wall ends their accounting, never their
    /// execution (dropping a dispatch would detach its blocking hook), so shutdown joins them.
    parked: Mutex<tokio::task::JoinSet<()>>,
    /// Story 24.4 — the containment intake: told of every scalar write the moment the pump
    /// receives it, BEFORE any hook runs, so the subject's incarnation is attributed at receipt
    /// and not whenever a later hook happens to emit. Set once; absent without containment.
    containment: std::sync::OnceLock<Arc<crate::policy_containment::ContainmentIntake>>,
}

fn same_object(weak: &Weak<dyn AnySpiritObj>, live: &Arc<dyn AnySpiritObj>) -> bool {
    std::ptr::addr_eq(weak.as_ptr(), Arc::as_ptr(live))
}

fn class_of(snapshot: &ScbRuntimeSnapshot) -> &str {
    class_name(&snapshot.manifest)
}

fn class_name(manifest: &maos_kernel_core::scheduler::control_block::SpiritManifestBundle) -> &str {
    manifest
        .class
        .as_ref()
        .map_or("", |class| class.name.as_str())
}

/// The validated declaration a snapshot's telemetry delivery is held to: the overall hook cap
/// in whole seconds and the declared `[lifecycle.telemetry]` wall (D-21-9-02 A).
struct TelemetryBudget {
    overall_secs: u64,
    declared: Duration,
}

impl TelemetryBudget {
    /// `min(declared, 95% of the overall cap)`, exactly as [`fire_walled`] applies it
    /// (unrounded, to the millisecond).
    fn wall(&self) -> Duration {
        bounded_hook_wall(self.overall_secs, self.declared)
    }
}

fn bounded_hook_wall(overall_secs: u64, limit: Duration) -> Duration {
    Duration::from_millis(overall_secs.saturating_mul(950)).min(limit)
}

/// Who receives `scalar.tap` writes, and under what bound. Authority is the validated typed
/// declaration carried in the snapshot (`LifecycleSection::telemetry`, set only by
/// admission or the successor loader) AND the existing form/class policy: an Observer-class
/// compiled-in Spirit, or (Story 20-9, D-20-9-07) a spawned form whose manifest also lists
/// `on_telemetry_event` explicitly. A declaration confers nothing on any other compiled-in
/// class, and a component's class NAME confers nothing (only the operator admitting the
/// compiled-in class grants the Observer right). No declaration, no delivery: a manifest that
/// merely lists the hook, or an empty `enabled_hooks`, subscribes nothing here.
fn telemetry_budget(
    manifest: &maos_kernel_core::scheduler::control_block::SpiritManifestBundle,
) -> Option<TelemetryBudget> {
    let declared = manifest.lifecycle.telemetry?.time_cap();
    let spawned = manifest
        .class
        .as_ref()
        .is_some_and(|class| class.forms == ["wasm-component"]);
    let eligible = if spawned {
        manifest
            .lifecycle
            .enabled_hooks
            .iter()
            .any(|hook| hook.as_str() == "on_telemetry_event")
    } else {
        class_name(manifest) == OBSERVER_CLASS
    };
    let overall_secs = manifest.budget.as_ref().map_or(
        u64::from(maos_manifest::DEFAULT_OVERALL_TIME_CAP_SECONDS),
        |budget| u64::from(budget.time_cap_seconds),
    );
    eligible.then_some(TelemetryBudget {
        overall_secs,
        declared,
    })
}

/// The effective telemetry wall of a manifest (`None` when it receives no telemetry): the one
/// value every telemetry reader (pump, spawned link) must hold a delivery to.
pub fn telemetry_wall(
    manifest: &maos_kernel_core::scheduler::control_block::SpiritManifestBundle,
) -> Option<Duration> {
    telemetry_budget(manifest).map(|budget| budget.wall())
}

impl Shared {
    /// Keep an overrun's execution until it ends. Finished ones are reaped on every parking,
    /// so what is held is what still runs, never the count of overruns so far.
    fn park(&self, run: JoinHandle<HookOutcome>) {
        let mut parked = self
            .parked
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        while parked.try_join_next().is_some() {}
        parked.spawn(async move {
            let _ = run.await;
        });
    }

    /// Join every parked hook, including any parked while joining.
    async fn drain_parked(&self) {
        loop {
            let mut parked = std::mem::take(
                &mut *self
                    .parked
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()),
            );
            if parked.is_empty() {
                break;
            }
            while parked.join_next().await.is_some() {}
        }
    }

    fn registry(&self) -> std::sync::MutexGuard<'_, BTreeMap<u32, Subscriber>> {
        self.registry
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    fn scb(&self, pid: u32) -> Option<Arc<SpiritControlBlock>> {
        let scbs = self.scbs.upgrade()?;
        let map = scbs.read().unwrap_or_else(|error| error.into_inner());
        map.get(&pid).cloned()
    }

    fn subscription_row(
        &self,
        pid: u32,
        spirit_id: &str,
        class: &str,
        grant_wall: Option<Duration>,
        reason: &str,
    ) {
        let granted = grant_wall.is_some();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
        let payload = maos_domain::governance::GovernanceEventPayload {
            recorded_at_ns: now,
            effective_at_ns: now,
            event: maos_domain::governance::GovernanceEventKind::TelemetrySubscription(
                maos_domain::governance::TelemetrySubscriptionPayload {
                    subscriber_pid: pid,
                    spirit_id: spirit_id.to_owned(),
                    class: class.to_owned(),
                    scope: SUBSCRIPTION_SCOPE.to_owned(),
                    granted,
                    effective_wall_ms: grant_wall.map(|wall| wall.as_millis() as u64),
                    reason: reason.to_owned(),
                },
            ),
        };
        let Ok(bytes) = serde_json::to_vec(&payload) else {
            return;
        };
        let intent = if granted {
            SUBSCRIPTION_GRANTED
        } else {
            SUBSCRIPTION_REVOKED
        };
        let _ = self.tl.insert_frame_event(
            maos_kernel_core::iac::transparency_log::FrameKind::GovernanceEvent,
            pid,
            None,
            intent,
            &bytes,
            maos_domain::invariants::i3::FrameOrigin::Kernel,
        );
    }

    /// Bring one entry in line with the pid's live runtime: a new object
    /// starts with no strikes and no quarantine, and the grant follows the
    /// current class.
    fn sync(&self, pid: u32, entry: &mut Subscriber, snapshot: &ScbRuntimeSnapshot) {
        if !entry
            .object
            .as_ref()
            .is_some_and(|weak| same_object(weak, &snapshot.spirit_obj))
        {
            entry.object = Some(Arc::downgrade(&snapshot.spirit_obj));
            entry.strikes = 0;
            entry.slow_history = 0;
            entry.quarantined = false;
        }
        let class = class_of(snapshot);
        let live = if entry.quarantined {
            None
        } else {
            telemetry_wall(&snapshot.manifest)
        };
        match (live, entry.granted) {
            (Some(wall), false) => {
                entry.granted = true;
                entry.wall = Some(wall);
                entry.class = class.to_owned();
                self.subscription_row(pid, &entry.spirit_id, class, Some(wall), "eligible");
            }
            (None, true) => {
                entry.granted = false;
                entry.wall = None;
                self.subscription_row(pid, &entry.spirit_id, class, None, "class-changed");
            }
            (Some(wall), true) if entry.wall != Some(wall) => {
                // A committed change of the declared or overall budget: the old grant ends and
                // the new one is the one published (never a silent change of the wall).
                let held = entry.class.clone();
                self.subscription_row(pid, &entry.spirit_id, &held, None, "wall-changed");
                entry.wall = Some(wall);
                entry.class = class.to_owned();
                self.subscription_row(pid, &entry.spirit_id, class, Some(wall), "eligible");
            }
            _ => {}
        }
    }

    fn unregister(&self, pid: u32, reason: &str) {
        let Some(entry) = self.registry().remove(&pid) else {
            return;
        };
        if entry.granted {
            self.subscription_row(pid, &entry.spirit_id, &entry.class, None, reason);
        }
    }

    fn quarantine(&self, pid: u32, entry: &mut Subscriber, class: &str, why: &str) {
        entry.quarantined = true;
        eprintln!(
            "maos: telemetry pump: quarantined subscriber pid {pid} (\"{}\"): {why}",
            entry.spirit_id.escape_debug()
        );
        if entry.granted {
            entry.granted = false;
            self.subscription_row(
                pid,
                &entry.spirit_id,
                class,
                None,
                &format!("quarantined: {why}"),
            );
        }
    }

    /// Strikes and quarantine for one outcome, against the object that was
    /// dispatched to (a successor swapped in meanwhile is not charged).
    fn account(
        &self,
        pid: u32,
        object: &Arc<dyn AnySpiritObj>,
        // Only Observer grants can be revoked by quarantine.
        hook: Hook,
        tag: Option<&str>,
        outcome: &HookOutcome,
    ) {
        let mut registry = self.registry();
        let Some(entry) = registry.get_mut(&pid) else {
            return;
        };
        if !entry
            .object
            .as_ref()
            .is_some_and(|weak| same_object(weak, object))
        {
            return;
        }
        match outcome {
            HookOutcome::Fired { .. } => {
                entry.strikes = 0;
                if matches!(hook, Hook::Telemetry) {
                    entry.slow_history = (entry.slow_history << 1) & SLOW_MASK;
                }
            }
            HookOutcome::BudgetWarning80 { .. } => {
                entry.strikes = 0;
                if matches!(hook, Hook::Telemetry) {
                    entry.slow_history = ((entry.slow_history << 1) | 1) & SLOW_MASK;
                    let slow = entry.slow_history.count_ones();
                    if slow >= QUARANTINE_AFTER_SLOW_OF_LAST_FIVE {
                        let why = format!(
                            "{} used over 80% of its budget in {slow} of its last 5 deliveries",
                            hook.name()
                        );
                        let class = entry.class.clone();
                        self.quarantine(pid, entry, &class, &why);
                    }
                }
            }
            HookOutcome::Panicked {
                panic_payload_preview,
            } => {
                eprintln!(
                    "{}",
                    hook_panic_line(
                        hook.name(),
                        pid,
                        &entry.spirit_id,
                        tag,
                        panic_payload_preview
                    )
                );
                entry.strikes += 1;
                if entry.strikes >= QUARANTINE_AFTER_CONSECUTIVE_PANICS {
                    let why = format!("{} panicked {} times in a row", hook.name(), entry.strikes);
                    let class = entry.class.clone();
                    self.quarantine(pid, entry, &class, &why);
                }
            }
            HookOutcome::BudgetExceeded { cap_seconds, .. } => {
                let why = format!("{} exceeded its {cap_seconds} s budget", hook.name());
                let class = entry.class.clone();
                self.quarantine(pid, entry, &class, &why);
            }
            HookOutcome::SkippedManifest
            | HookOutcome::SkippedQuarantined
            | HookOutcome::SkippedStale
            | HookOutcome::DeferredToNextStory
            | HookOutcome::HaltPending => {}
        }
    }

    /// Deliver one event to every eligible subscriber. The dispatches run side by side, each
    /// held to its manifest's effective wall ([`telemetry_wall`]); an overrun is
    /// accounted as the budget overrun it is, so a slow subscriber stalls neither the others
    /// nor the events behind this one.
    async fn deliver(self: &Arc<Self>, event: &ScalarTapEvent) {
        if let Some(intake) = self.containment.get() {
            intake.note_emission(event);
        }
        let pids: Vec<u32> = self.registry().keys().copied().collect();
        if pids.is_empty() {
            return;
        }
        let payload: Arc<[u8]> = match serde_json::to_vec(event) {
            Ok(payload) => payload.into(),
            Err(error) => {
                eprintln!("maos: telemetry pump: event encode failed: {error}");
                self.counters
                    .failed
                    .fetch_add(pids.len() as u64, Ordering::Relaxed);
                return;
            }
        };
        let mut deliveries = tokio::task::JoinSet::new();
        for pid in pids {
            let Some(scb) = self.scb(pid) else {
                self.unregister(pid, "unloaded");
                self.counters.ineligible.fetch_add(1, Ordering::Relaxed);
                continue;
            };
            let snapshot = scb.runtime_snapshot();
            let object = Arc::clone(&snapshot.spirit_obj);
            let budget = telemetry_budget(&snapshot.manifest);
            let target = {
                let mut registry = self.registry();
                let Some(entry) = registry.get_mut(&pid) else {
                    continue;
                };
                self.sync(pid, entry, &snapshot);
                (entry.granted && scb.current_state() == ScbLifecycleState::Running)
                    .then_some(budget.as_ref())
                    .flatten()
                    .map(|budget| (entry.dispatch_target(&scb, snapshot), budget))
            };
            let Some((target, budget)) = target else {
                self.counters.ineligible.fetch_add(1, Ordering::Relaxed);
                continue;
            };
            let Some(dispatcher) = self.dispatcher.upgrade() else {
                self.counters.ineligible.fetch_add(1, Ordering::Relaxed);
                continue;
            };
            let wall = budget.wall();
            let (shared, payload, tag) =
                (Arc::clone(self), Arc::clone(&payload), event.tag.clone());
            let seq = event.seq;
            deliveries.spawn(async move {
                shared.counters.in_flight.fetch_add(1, Ordering::Relaxed);
                let (outcome, busy) = fire_walled(
                    &shared,
                    dispatcher,
                    target,
                    pid,
                    payload,
                    Dispatch {
                        hook: Hook::Telemetry,
                        seq,
                        wall,
                    },
                )
                .await;
                shared.counters.in_flight.fetch_sub(1, Ordering::Relaxed);
                if busy {
                    // Dropped for contention: not delivered, and neither a strike nor a clean run.
                    shared.counters.ineligible.fetch_add(1, Ordering::Relaxed);
                    return;
                }
                let counter = match &outcome {
                    HookOutcome::Fired { .. } | HookOutcome::BudgetWarning80 { .. } => {
                        &shared.counters.delivered
                    }
                    HookOutcome::SkippedManifest => &shared.counters.skipped_manifest,
                    HookOutcome::SkippedQuarantined => &shared.counters.ineligible,
                    _ => &shared.counters.failed,
                };
                counter.fetch_add(1, Ordering::Relaxed);
                shared.account(pid, &object, Hook::Telemetry, Some(&tag), &outcome);
            });
        }
        while let Some(joined) = deliveries.join_next().await {
            if let Err(error) = joined {
                eprintln!("maos: telemetry pump: a delivery task failed: {error}");
            }
        }
    }

    fn lagged(&self, skipped: u64) {
        self.counters
            .lagged_skipped
            .fetch_add(skipped, Ordering::Relaxed);
        eprintln!("maos: telemetry pump lagged: {skipped} event(s) skipped");
    }
}

/// The telemetry pump of one composition root. See the module docs.
pub struct HookPump {
    shared: Arc<Shared>,
    flush_tx: mpsc::UnboundedSender<oneshot::Sender<()>>,
    cancel: CancellationToken,
    task: Mutex<Option<JoinHandle<()>>>,
    writer: ActivityWriter,
}

impl HookPump {
    /// Build the pump over the root's OWN telemetry adapter (never a second
    /// one) and take its one broad receiver. Call after the scheduler's
    /// exclusive wiring and before any root admission; Observer activity is
    /// written to stdout.
    pub fn new(
        scheduler: &SpiritSchedulerAdapter,
        telemetry: &TelemetryStreamAdapter,
        tl: Arc<TransparencyLogAdapter>,
    ) -> Self {
        Self::with_writer(scheduler, telemetry, tl, ActivityWriter::stdout())
    }

    /// As [`HookPump::new`], with the activity writer supplied.
    pub fn with_writer(
        scheduler: &SpiritSchedulerAdapter,
        telemetry: &TelemetryStreamAdapter,
        tl: Arc<TransparencyLogAdapter>,
        writer: ActivityWriter,
    ) -> Self {
        let shared = Arc::new(Shared {
            scbs: Arc::downgrade(&scheduler.scbs()),
            dispatcher: Arc::downgrade(&scheduler.dispatcher_arc()),
            tl,
            registry: Mutex::new(BTreeMap::new()),
            counters: Counters::default(),
            stopped: AtomicBool::new(false),
            redistill_results: Mutex::default(),
            parked: Mutex::default(),
            containment: std::sync::OnceLock::new(),
        });
        let (flush_tx, flush_rx) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let task = tokio::spawn(delivery_loop(
            Arc::clone(&shared),
            telemetry.subscribe_all(),
            flush_rx,
            cancel.clone(),
        ));
        Self {
            shared,
            flush_tx,
            cancel,
            task: Mutex::new(Some(task)),
            writer,
        }
    }

    /// Story 24.4 — install the containment intake. Call before any [`Self::activity_sink`].
    pub fn set_containment(&self, intake: Arc<crate::policy_containment::ContainmentIntake>) {
        let _ = self.shared.containment.set(intake);
    }

    /// The sink every compiled-in Observer is constructed with. With containment configured it
    /// forks each typed anomaly into the containment intake before the lossy rendering.
    pub fn activity_sink(&self) -> Arc<dyn ActivitySink> {
        let sink = self.writer.sink();
        match self.shared.containment.get() {
            Some(intake) => intake.tap(sink),
            None => sink,
        }
    }

    pub fn redistill_sink(&self) -> researcher::RedistillSink {
        let shared = Arc::downgrade(&self.shared);
        Arc::new(move |request, outcome| {
            if let Some(shared) = shared.upgrade() {
                let mut results = shared
                    .redistill_results
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if let Some(slot) = results.get_mut(&request.redacted_distillate_frame_id) {
                    if slot.waiting {
                        slot.outcome = Some(outcome);
                    } else {
                        let slot = results
                            .remove(&request.redacted_distillate_frame_id)
                            .expect("slot exists");
                        let outcome = Self::check_redistilled(
                            &shared.tl,
                            request,
                            outcome,
                            &slot.principal,
                            slot.since,
                        );
                        if let Err(error) = shared.tl.insert_redistill_outcome(request, &outcome) {
                            eprintln!("maos: late re-distillation outcome not journaled: {error}");
                        }
                    }
                }
            }
        })
    }

    fn check_redistilled(
        tl: &TransparencyLogAdapter,
        request: &maos_domain::memory::RedistillRequest,
        outcome: RedistillOutcome,
        principal: &str,
        since: u64,
    ) -> RedistillOutcome {
        let RedistillOutcome::Redistilled {
            new_distillate_frame_id,
        } = &outcome
        else {
            return outcome;
        };
        let row = researcher::decode_frame_id_hex(new_distillate_frame_id)
            .ok()
            .and_then(|id| tl.query_frame_by_id(id).ok().flatten());
        let reason = match row {
            Some(row)
                if row.spirit_pid == request.writer_spirit_pid
                    && row.boot_nonce == tl.boot_nonce()
                    && row.kind
                        == maos_kernel_core::iac::transparency_log::FrameKind::Distillate
                    && row.timestamp_ns > since
                    && hex::encode(row.frame_id) != request.redacted_distillate_frame_id =>
            {
                if maos_domain::memory::principal_id_occurs(&row.payload_redacted, principal) {
                    match tl.list_legal_holds() {
                        Ok(holds)
                            if holds.iter().any(|h| {
                                h.principal_id != principal
                                    && maos_domain::memory::principal_id_occurs(
                                        &row.payload_redacted,
                                        &h.principal_id,
                                    )
                            }) =>
                        {
                            "legal-hold"
                        }
                        Ok(_) => match tl.scrub_distillate_unless_held(row.frame_id, "gdpr-forget")
                        {
                            Ok(true) => "principal-resurrected",
                            Ok(false) => "legal-hold",
                            Err(_) => "scrub-failed",
                        },
                        Err(_) => "hold-check-failed",
                    }
                } else if TransparencyLogAdapter::distillate_source_refs(&row.payload_redacted)
                    .is_ok_and(|refs| {
                        !refs.is_empty()
                            && refs
                                .iter()
                                .all(|id| request.surviving_source_log_ref.contains(id))
                    })
                {
                    return outcome;
                } else {
                    "invalid-sources"
                }
            }
            _ => "writer-mismatch",
        };
        RedistillOutcome::Pending {
            reason: Pending::Refused(reason.into()),
        }
    }

    /// Erasure has committed: completion errors are pending, never failed erasure.
    pub async fn finish_forget(
        tl: &TransparencyLogAdapter,
        forget: &ForgetOutcome,
        pump: Option<&Self>,
    ) -> serde_json::Value {
        match Self::complete_forget(tl, forget, pump).await {
            Ok(report) => report,
            Err(detail) => {
                let mut rows = vec![
                    serde_json::json!({"outcome":{"status":"pending","reason":{"refused":"completion-error"}},"detail":detail}),
                ];
                if let ForgetOutcome::Erased { redistill, .. } = forget {
                    for request in redistill {
                        let outcome = RedistillOutcome::Pending {
                            reason: Pending::Refused("completion-error".into()),
                        };
                        let journal_error = tl
                            .insert_redistill_outcome(request, &outcome)
                            .err()
                            .map(|e| e.to_string());
                        rows.push(serde_json::json!({"request":request,"outcome":outcome,"journal_error":journal_error}));
                    }
                }
                serde_json::json!({"redistill_outcomes":rows,"redistilled_count":0,"pending_count":rows.len(),"redistill_error":{"status":"pending","reason":"completion-error","detail":detail}})
            }
        }
    }

    async fn complete_forget(
        tl: &TransparencyLogAdapter,
        forget: &ForgetOutcome,
        pump: Option<&Self>,
    ) -> Result<serde_json::Value, String> {
        let ForgetOutcome::Erased {
            receipt,
            redacted_distillate_frame_ids,
            redacted_principal_frame_ids,
            redistill,
            ..
        } = forget
        else {
            return Ok(serde_json::json!({}));
        };
        let mut redistill = redistill.clone();
        for request in tokio::task::block_in_place(|| tl.outstanding_redistill_requests())
            .map_err(|e| e.to_string())?
        {
            if !redistill
                .iter()
                .any(|r| r.redacted_distillate_frame_id == request.redacted_distillate_frame_id)
            {
                tl.insert_redistill_request(&request)
                    .map_err(|e| e.to_string())?;
                redistill.push(request);
            }
        }
        let mut scrubbed_frame_ids: Vec<_> = redacted_distillate_frame_ids
            .iter()
            .chain(redacted_principal_frame_ids)
            .cloned()
            .collect();
        scrubbed_frame_ids.extend(
            redistill
                .iter()
                .map(|r| r.redacted_distillate_frame_id.clone()),
        );
        let mut outcomes = BTreeMap::new();
        let mut undelivered = Vec::new();
        if let Some(pump) = pump {
            let pids: Vec<_> = pump.shared.registry().keys().copied().collect();
            let mut jobs = Vec::new();
            for pid in pids {
                let Some(scb) = pump.shared.scb(pid) else {
                    undelivered.push(pid);
                    continue;
                };
                let snapshot = scb.runtime_snapshot();
                let cap = cap_of(&snapshot, CONSOLIDATE_WALL);
                let target = {
                    let mut registry = pump.shared.registry();
                    let Some(entry) = registry.get_mut(&pid) else {
                        undelivered.push(pid);
                        continue;
                    };
                    pump.shared.sync(pid, entry, &snapshot);
                    entry.dispatch_target(&scb, snapshot)
                };
                let addressed: Vec<_> = redistill
                    .iter()
                    .filter(|r| {
                        r.writer_spirit_pid == pid
                            && r.writer_boot_nonce == (scb.boot_nonce as u128).to_le_bytes()
                    })
                    .cloned()
                    .collect();
                for request in &addressed {
                    pump.shared
                        .redistill_results
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(
                            request.redacted_distillate_frame_id.clone(),
                            RedistillSlot {
                                outcome: None,
                                principal: receipt.principal_id.clone(),
                                since: receipt.timestamp_ns,
                                waiting: true,
                            },
                        );
                }
                let bytes = serde_json::to_vec(&ForgetNotice {
                    scrubbed_frame_ids: scrubbed_frame_ids.clone(),
                    redistill: addressed.clone(),
                })
                .map_err(|e| e.to_string())?;
                jobs.push((pid, addressed, target, cap, bytes));
            }
            // Side by side, each inside its own wall. A subscriber that never answers (a
            // quarantined one still gets the notice, deliberately) holds the erasure's completion
            // for the wall, not for its manifest budget; a notice it did not take is undelivered.
            let mut notices = tokio::task::JoinSet::new();
            if let Some(dispatcher) = pump.shared.dispatcher.upgrade() {
                for (pid, _, target, cap, bytes) in &jobs {
                    let (shared, dispatcher) = (Arc::clone(&pump.shared), Arc::clone(&dispatcher));
                    let (pid, cap, target) = (*pid, *cap, Arc::clone(target));
                    let bytes: Arc<[u8]> = Arc::from(bytes.as_slice());
                    notices.spawn(async move {
                        let hook = fire_walled(
                            &shared,
                            dispatcher,
                            target,
                            pid,
                            bytes,
                            Dispatch {
                                hook: Hook::Consolidate,
                                seq: 0,
                                wall: bounded_hook_wall(cap, CONSOLIDATE_WALL),
                            },
                        )
                        .await;
                        (pid, hook)
                    });
                }
            }
            let mut fired = BTreeMap::new();
            while let Some(done) = notices.join_next().await {
                if let Ok((pid, hook)) = done {
                    fired.insert(pid, hook);
                }
            }
            for (pid, addressed, ..) in jobs {
                let completed = matches!(
                    fired.get(&pid),
                    Some((
                        HookOutcome::Fired { .. }
                            | HookOutcome::BudgetWarning80 { fired: true, .. },
                        false
                    ))
                );
                // Privacy purges bypass ordinary consolidation quarantine accounting.
                if !completed {
                    undelivered.push(pid);
                }
                for request in addressed {
                    let mut results = pump
                        .shared
                        .redistill_results
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    let outcome = if completed
                        || results
                            .get(&request.redacted_distillate_frame_id)
                            .is_some_and(|slot| slot.outcome.is_some())
                    {
                        results
                            .remove(&request.redacted_distillate_frame_id)
                            .and_then(|slot| slot.outcome)
                            .unwrap_or(RedistillOutcome::Pending {
                                reason: Pending::FormUnsupported,
                            })
                    } else {
                        if let Some(slot) = results.get_mut(&request.redacted_distillate_frame_id) {
                            slot.waiting = false;
                        }
                        RedistillOutcome::Pending {
                            reason: Pending::Refused("consolidate-hook".into()),
                        }
                    };
                    outcomes.insert(request.redacted_distillate_frame_id, outcome);
                }
            }
        }
        let mut rows = Vec::new();
        let mut redistilled_count = 0;
        for request in &redistill {
            let outcome = Self::check_redistilled(
                tl,
                request,
                outcomes
                    .remove(&request.redacted_distillate_frame_id)
                    .unwrap_or(RedistillOutcome::Pending {
                        reason: Pending::WriterNotLive,
                    }),
                &receipt.principal_id,
                receipt.timestamp_ns,
            );
            tl.insert_redistill_outcome(request, &outcome)
                .map_err(|e| e.to_string())?;
            redistilled_count +=
                usize::from(matches!(outcome, RedistillOutcome::Redistilled { .. }));
            rows.push(serde_json::json!({"request":request,"outcome":outcome}));
        }
        // The final marker follows all hook work. A bounded tail that cannot be
        // certified remains pending; already performed removals stay reported.
        let mut sweep = maos_iac::adapter::transparency_log::ErasureSweep::new(
            vec![receipt.principal_id.clone()],
            None,
        );
        sweep.include_sources(
            redacted_distillate_frame_ids
                .iter()
                .chain(redacted_principal_frame_ids)
                .cloned(),
        );
        let (mut notified_distillates, mut notified_frames, mut dispatched) = (0, 0, 0);
        let mut pending = None;
        for _ in 0..8 {
            if let Err(error) = tokio::task::block_in_place(|| tl.sweep_erasure(&mut sweep)) {
                pending = Some(error.to_string());
                break;
            }
            for request in &sweep.requests[dispatched..] {
                let outcome = RedistillOutcome::Pending {
                    reason: Pending::Refused("late-frame".into()),
                };
                tl.insert_redistill_outcome(request, &outcome)
                    .map_err(|error| error.to_string())?;
                rows.push(serde_json::json!({"request":request,"outcome":outcome}));
            }
            dispatched = sweep.requests.len();
            let late_ids: Vec<_> = sweep.distillates[notified_distillates..]
                .iter()
                .chain(&sweep.principal_frames[notified_frames..])
                .map(|(_, id)| id.clone())
                .collect();
            notified_distillates = sweep.distillates.len();
            notified_frames = sweep.principal_frames.len();
            if let Some(pump) = pump.filter(|_| !late_ids.is_empty()) {
                let bytes = serde_json::to_vec(&ForgetNotice {
                    scrubbed_frame_ids: late_ids,
                    redistill: Vec::new(),
                })
                .map_err(|error| error.to_string())?;
                let dispatcher = pump.shared.dispatcher.upgrade();
                let pids: Vec<_> = pump.shared.registry().keys().copied().collect();
                let mut notices = tokio::task::JoinSet::new();
                let mut asked = Vec::new();
                for pid in pids {
                    match (pump.shared.scb(pid), &dispatcher) {
                        (Some(scb), Some(dispatcher)) => {
                            asked.push(pid);
                            let cap = cap_of(&scb.runtime_snapshot(), CONSOLIDATE_WALL);
                            let (shared, dispatcher) =
                                (Arc::clone(&pump.shared), Arc::clone(dispatcher));
                            let bytes: Arc<[u8]> = Arc::from(bytes.as_slice());
                            notices.spawn(async move {
                                let hook = fire_walled(
                                    &shared,
                                    dispatcher,
                                    scb,
                                    pid,
                                    bytes,
                                    Dispatch {
                                        hook: Hook::Consolidate,
                                        seq: 0,
                                        wall: bounded_hook_wall(cap, CONSOLIDATE_WALL),
                                    },
                                )
                                .await;
                                (pid, hook)
                            });
                        }
                        _ => undelivered.push(pid),
                    }
                }
                let mut taken = Vec::new();
                while let Some(done) = notices.join_next().await {
                    if let Ok((
                        pid,
                        (
                            HookOutcome::Fired { .. }
                            | HookOutcome::BudgetWarning80 { fired: true, .. },
                            false,
                        ),
                    )) = done
                    {
                        taken.push(pid);
                    }
                }
                undelivered.extend(asked.into_iter().filter(|pid| !taken.contains(pid)));
            }
            match tokio::task::block_in_place(|| tl.certify_erasure(&mut sweep)) {
                Ok(true) => break,
                Ok(false) if sweep.blocked() => {
                    pending = Some("held/malformed frame coverage retained".into());
                    break;
                }
                Ok(false) => {}
                Err(error) => {
                    pending = Some(error.to_string());
                    break;
                }
            }
        }
        if sweep.completion.is_none() && pending.is_none() {
            pending = Some("matching writer pass cap; completion pending".into());
        }
        undelivered.sort_unstable();
        undelivered.dedup();
        for pid in &undelivered {
            tl.insert_frame_event(
                maos_kernel_core::iac::transparency_log::FrameKind::TaskComplete,
                *pid,
                None,
                "forget.purge.undelivered",
                serde_json::json!({"spirit_pid":pid,"reason":"consolidate-hook"})
                    .to_string()
                    .as_bytes(),
                maos_domain::invariants::i3::FrameOrigin::Kernel,
            );
        }
        sweep.distillates.sort_unstable();
        sweep.principal_frames.sort_unstable();
        sweep.held.sort_unstable();
        sweep.malformed.sort_unstable();
        let sweep_unreceipted: Vec<String> = sweep
            .scrub_unreceipted
            .iter()
            .map(|(_, id)| id.clone())
            .collect();
        Ok(serde_json::json!({
            "redistill_outcomes":rows,"redistilled_count":redistilled_count,
            "pending_count":rows.len()-redistilled_count,"purge_undelivered":undelivered,
            "late_redacted_distillate_frame_ids":sweep.distillates.into_iter().map(|(_,id)|id).collect::<Vec<_>>(),
            "late_redacted_principal_frame_ids":sweep.principal_frames.into_iter().map(|(_,id)|id).collect::<Vec<_>>(),
            "held_frame_ids":sweep.held.into_iter().map(|(_,id)|id).collect::<Vec<_>>(),
            "malformed_frame_ids":sweep.malformed.into_iter().map(|(_,id)|id).collect::<Vec<_>>(),
            "held_principal_ids":sweep.held_principals,
            "frame_sweep_status":if sweep.completion.is_some() {"complete"} else {"pending"},
            "completion_boundary":"durable_transactional_marker",
            "frame_sweep_completion":sweep.completion.map(|marker|serde_json::json!({
                "frame_id":hex::encode(marker.frame_id),"through_rowid":marker.through_rowid
            })),
            "frame_sweep_pending":pending,
            "scrub_unreceipted":sweep_unreceipted,
            "scrub_wal_pending":sweep.scrub_wal_pending,
        }))
    }

    /// Register an admitted compiled-in pid (`load_admit_start`, after the
    /// granted admission and before `start`). An Observer-class pid gets its
    /// grant row now.
    pub fn register(&self, pid: u32, spirit_id: &str) {
        if self.shared.stopped.load(Ordering::Acquire) {
            return;
        }
        let mut entry = Subscriber {
            spirit_id: spirit_id.to_owned(),
            object: None,
            strikes: 0,
            slow_history: 0,
            quarantined: false,
            granted: false,
            wall: None,
            class: String::new(),
            last_consolidate_ns: monotonic_now_ns(),
        };
        let snapshot = self.shared.scb(pid).map(|scb| scb.runtime_snapshot());
        if let Some(snapshot) = &snapshot {
            entry.object = Some(Arc::downgrade(&snapshot.spirit_obj));
            if let Some(wall) = telemetry_wall(&snapshot.manifest) {
                entry.granted = true;
                entry.wall = Some(wall);
                entry.class = class_of(snapshot).to_owned();
                self.shared.subscription_row(
                    pid,
                    spirit_id,
                    class_of(snapshot),
                    Some(wall),
                    "admitted",
                );
            }
        }
        self.shared.registry().insert(pid, entry);
    }

    /// Withdraw a registration (a failed `start` rolls back here). An
    /// outstanding grant is revoked with `reason`.
    pub fn unregister(&self, pid: u32, reason: &str) {
        self.shared.unregister(pid, reason);
    }

    /// Overrun hooks the pump still holds: running ones, and finished ones not yet reaped.
    pub fn parked(&self) -> usize {
        self.shared
            .parked
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .len()
    }

    /// The counters, with `in_flight` read now.
    pub fn stats(&self) -> PumpStats {
        let c = &self.shared.counters;
        PumpStats {
            delivered: c.delivered.load(Ordering::Relaxed),
            lagged_skipped: c.lagged_skipped.load(Ordering::Relaxed),
            shutdown_skipped: c.shutdown_skipped.load(Ordering::Relaxed),
            ineligible: c.ineligible.load(Ordering::Relaxed),
            skipped_manifest: c.skipped_manifest.load(Ordering::Relaxed),
            failed: c.failed.load(Ordering::Relaxed),
            in_flight: c.in_flight.load(Ordering::Relaxed),
        }
    }

    /// Output accounting, including whether the output-only thread detached.
    pub fn activity_stats(&self) -> WriterStats {
        self.writer.stats()
    }

    /// Resolve once every event published before this call has been
    /// dispatched or accounted. The barrier is the delivery task's own
    /// acknowledgement, never a reading of the counters.
    pub async fn flush(&self) -> Result<(), PumpStopped> {
        let (ack_tx, ack_rx) = oneshot::channel();
        self.flush_tx.send(ack_tx).map_err(|_| PumpStopped)?;
        ack_rx.await.map_err(|_| PumpStopped)
    }

    /// Stop delivering: cancel, join the delivery task without a detaching
    /// timeout (an in-flight dispatch is bounded by its budget), revoke every
    /// outstanding grant (`root-shutdown`), then close the activity writer.
    /// Only that output-only thread may detach after its bounded drain.
    /// Idempotent.
    pub async fn shutdown(&self) {
        self.cancel.cancel();
        let task = self
            .task
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        if let Some(task) = task {
            if let Err(error) = task.await {
                eprintln!("maos: telemetry pump task failed during shutdown: {error}");
            }
        }
        // An overrun's hook still runs after its wall: it finishes before any grant is revoked.
        self.shared.drain_parked().await;
        if !self.shared.stopped.swap(true, Ordering::AcqRel) {
            let pids: Vec<u32> = self.shared.registry().keys().copied().collect();
            for pid in pids {
                self.shared.unregister(pid, "root-shutdown");
            }
        }
        self.writer.close().await;
    }
}

async fn delivery_loop(
    shared: Arc<Shared>,
    mut rx: broadcast::Receiver<ScalarTapEvent>,
    mut flush_rx: mpsc::UnboundedReceiver<oneshot::Sender<()>>,
    cancel: CancellationToken,
) {
    let mut closed = false;
    'delivery: loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => break,
            Some(ack) = flush_rx.recv() => {
                // Snapshot a finite receive boundary. Lag consumes positions
                // too; publications after this boundary never extend it.
                let mut remaining = rx.len() as u64;
                while remaining != 0 {
                    if cancel.is_cancelled() {
                        break 'delivery;
                    }
                    match rx.try_recv() {
                        Ok(event) => {
                            shared.deliver(&event).await;
                            remaining -= 1;
                        }
                        Err(TryRecvError::Lagged(skipped)) => {
                            shared.lagged(skipped);
                            remaining = remaining.saturating_sub(skipped);
                        }
                        Err(TryRecvError::Empty | TryRecvError::Closed) => break,
                    }
                }
                let _ = ack.send(());
            }
            received = rx.recv(), if !closed => match received {
                Ok(event) => shared.deliver(&event).await,
                Err(RecvError::Lagged(skipped)) => shared.lagged(skipped),
                Err(RecvError::Closed) => closed = true,
            },
        }
    }
    shared
        .counters
        .shutdown_skipped
        .fetch_add(rx.len() as u64, Ordering::Relaxed);
}

/// How often [`ConsolidationWatchdog`] polls and how idle windows scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConsolidationCadence {
    /// Poll interval.
    pub poll: Duration,
    /// Each Spirit's `[scheduling].idle_window_ms` is divided by this.
    pub window_divisor: u64,
}

impl ConsolidationCadence {
    /// IdleWatchdog's cadence: 3 000 ms, or 40 ms with windows ÷100 under
    /// `MAOS_IDLE_FAST`.
    pub fn from_env() -> Self {
        if std::env::var_os("MAOS_IDLE_FAST").is_some() {
            Self {
                poll: Duration::from_millis(40),
                window_divisor: 100,
            }
        } else {
            Self {
                poll: Duration::from_millis(3_000),
                window_divisor: 1,
            }
        }
    }
}

/// Fires `on_consolidate` (empty payload: *curate now*) for every registered
/// compiled-in pid that is `Running`, has had no inbound frame for one idle
/// window, and has not consolidated for one idle window. Quarantine is the
/// pump's, shared.
pub struct ConsolidationWatchdog {
    cancel: CancellationToken,
    task: Mutex<Option<JoinHandle<()>>>,
}

impl ConsolidationWatchdog {
    /// Spawn over `pump`'s registrations.
    pub fn spawn(pump: &HookPump, cadence: ConsolidationCadence) -> Self {
        let cancel = CancellationToken::new();
        let shared = Arc::clone(&pump.shared);
        let token = cancel.clone();
        let task = tokio::spawn(async move {
            let mut interval = tokio::time::interval(cadence.poll);
            // A subscriber's pass runs under its own wall and may outlast a tick; its pid is
            // skipped until it ends, so one slow subscriber never holds the others' passes.
            let mut passes = tokio::task::JoinSet::new();
            let mut inflight = std::collections::BTreeSet::new();
            loop {
                tokio::select! {
                    biased;
                    _ = token.cancelled() => break,
                    Some(done) = passes.join_next() => match done {
                        Ok(pid) => {
                            inflight.remove(&pid);
                        }
                        Err(error) => {
                            eprintln!("maos: consolidation pass task failed: {error}");
                            inflight.clear();
                        }
                    },
                    _ = interval.tick() => {
                        consolidate_once(&shared, cadence, &mut passes, &mut inflight).await
                    }
                }
            }
            // Shutdown joins every in-flight pass (each is bounded by its wall) and every
            // overrun the walls parked: nothing is unloaded under a hook that still runs.
            while passes.join_next().await.is_some() {}
            shared.drain_parked().await;
        });
        Self {
            cancel,
            task: Mutex::new(Some(task)),
        }
    }

    /// Cancel and join without a detaching timeout: an in-flight
    /// consolidation finishes (its budget bounds it) before this returns.
    pub async fn shutdown(&self) {
        self.cancel.cancel();
        let task = self
            .task
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        if let Some(task) = task {
            if let Err(error) = task.await {
                eprintln!("maos: ConsolidationWatchdog task failed during shutdown: {error}");
            }
        }
    }
}

/// Dropped without `shutdown` (a panic or early return), the loop still stops.
impl Drop for ConsolidationWatchdog {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

async fn consolidate_once(
    shared: &Arc<Shared>,
    cadence: ConsolidationCadence,
    passes: &mut tokio::task::JoinSet<u32>,
    inflight: &mut std::collections::BTreeSet<u32>,
) {
    let pids: Vec<u32> = shared.registry().keys().copied().collect();
    for pid in pids {
        if inflight.contains(&pid) {
            continue;
        }
        let Some(scb) = shared.scb(pid) else {
            shared.unregister(pid, "unloaded");
            continue;
        };
        if scb.current_state() != ScbLifecycleState::Running {
            continue;
        }
        let snapshot = scb.runtime_snapshot();
        let window_ns = (u64::from(snapshot.manifest.scheduling.idle_window_ms)
            / cadence.window_divisor.max(1))
        .saturating_mul(1_000_000);
        let now = monotonic_now_ns();
        let last_inbound = scb.last_inbound_frame_ns.load(Ordering::Relaxed);
        if now.saturating_sub(last_inbound) < window_ns {
            continue;
        }
        let object = Arc::clone(&snapshot.spirit_obj);
        let cap = cap_of(&snapshot, CONSOLIDATE_WALL);
        let target = {
            let mut registry = shared.registry();
            let Some(entry) = registry.get_mut(&pid) else {
                continue;
            };
            shared.sync(pid, entry, &snapshot);
            if entry.quarantined || now.saturating_sub(entry.last_consolidate_ns) < window_ns {
                continue;
            }
            entry.dispatch_target(&scb, snapshot)
        };
        let Some(dispatcher) = shared.dispatcher.upgrade() else {
            return;
        };
        // Side by side, each inside its own wall: one subscriber cannot hold the others' pass.
        let shared = Arc::clone(shared);
        inflight.insert(pid);
        passes.spawn(async move {
            let (outcome, busy) = fire_walled(
                &shared,
                dispatcher,
                target,
                pid,
                Arc::from([]),
                Dispatch {
                    hook: Hook::Consolidate,
                    seq: 0,
                    wall: bounded_hook_wall(cap, CONSOLIDATE_WALL),
                },
            )
            .await;
            if busy {
                return pid;
            }
            if !matches!(
                outcome,
                HookOutcome::SkippedManifest | HookOutcome::SkippedQuarantined
            ) {
                if let Some(entry) = shared.registry().get_mut(&pid) {
                    if entry
                        .object
                        .as_ref()
                        .is_some_and(|weak| same_object(weak, &object))
                    {
                        entry.last_consolidate_ns = monotonic_now_ns();
                    }
                }
            }
            shared.account(pid, &object, Hook::Consolidate, None, &outcome);
            pid
        });
    }
}

/// The hook budget (`time_cap_seconds`) of the runtime a snapshot was taken of.
fn cap_of(snapshot: &ScbRuntimeSnapshot, default: Duration) -> u64 {
    snapshot
        .manifest
        .budget
        .as_ref()
        .map_or(default.as_secs(), |budget| {
            u64::from(budget.time_cap_seconds)
        })
}

/// One walled dispatch: hook, event sequence (or batch), and the already
/// resolved delivery wall used by admission receipts and the spawned link.
struct Dispatch {
    hook: Hook,
    seq: u64,
    wall: Duration,
}

/// How often a walled dispatch looks at its clock.
const WALL_POLL: Duration = Duration::from_millis(20);

/// One hook dispatch held to a wall strictly inside the hook's own cap (and `limit`), counted
/// from when its export starts, not from when it queued behind another. An overrun is the budget
/// overrun it is; a dispatch a busy session dropped before the hook ever started is reported as
/// such (`true`), and the caller charges nothing for it. The dispatch runs as its own task, so
/// the wall ends the accounting and never the execution: an overrun's task is parked in
/// `shared`, which drains it before anything is unloaded.
async fn fire_walled(
    shared: &Shared,
    dispatcher: Arc<HookDispatcher>,
    target: Arc<SpiritControlBlock>,
    pid: u32,
    payload: Arc<[u8]>,
    dispatch: Dispatch,
) -> (HookOutcome, bool) {
    let Dispatch { hook, seq, wall } = dispatch;
    let (kind, tag) = match hook {
        Hook::Telemetry => (invocation::TELEMETRY, seq),
        Hook::Consolidate => (invocation::CONSOLIDATE, invocation::digest(&payload)),
    };
    let record = invocation::Registered::open(pid, kind, tag).await;
    let began = Instant::now();
    let mut run = tokio::spawn(async move {
        match hook {
            Hook::Telemetry => dispatcher.fire_on_telemetry_event(&target, &payload).await,
            Hook::Consolidate => dispatcher.fire_on_consolidate(&target, &payload).await,
        }
    });
    let finished = loop {
        let nap = match record.invocation().deadline(began, wall) {
            Some(at) => match at.checked_duration_since(Instant::now()) {
                Some(left) if !left.is_zero() => left.min(WALL_POLL),
                _ => break None,
            },
            None => WALL_POLL,
        };
        tokio::select! {
            joined = &mut run => break Some(joined),
            _ = tokio::time::sleep(nap) => {}
        }
    };
    let outcome = match finished {
        Some(Ok(outcome)) => outcome,
        Some(Err(error)) => HookOutcome::Panicked {
            panic_payload_preview: error.to_string(),
        },
        None => {
            shared.park(run);
            HookOutcome::BudgetExceeded {
                wall_ns: u64::try_from(wall.as_nanos()).unwrap_or(u64::MAX),
                cap_seconds: wall.as_secs().max(1),
            }
        }
    };
    let busy = matches!(outcome, HookOutcome::Fired { .. }) && record.invocation().was_dropped();
    (outcome, busy)
}

/// What the activity writer has done so far.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WriterStats {
    pub written: u64,
    pub overflowed: u64,
    pub write_errors: u64,
    /// Records still unconfirmed when a blocked writer was detached. An
    /// in-flight write may finish later; this is not a claim of definite loss.
    pub shutdown_abandoned: u64,
    pub detached: bool,
}

#[derive(Default)]
struct WriterCounters {
    written: AtomicU64,
    overflowed: AtomicU64,
    write_errors: AtomicU64,
    pending: AtomicU64,
    shutdown_abandoned: AtomicU64,
    detached: AtomicBool,
}

/// One bounded output queue. Only its writer performs I/O, including diagnostics.
pub struct ActivityWriter {
    tx: mpsc::Sender<ObservedActivity>,
    counters: Arc<WriterCounters>,
    stopping: Arc<AtomicBool>,
    abandon: Arc<AtomicBool>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

#[derive(Clone)]
struct QueueSink {
    tx: mpsc::Sender<ObservedActivity>,
    counters: Arc<WriterCounters>,
    stopping: Arc<AtomicBool>,
}

impl std::fmt::Debug for QueueSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QueueSink").finish_non_exhaustive()
    }
}

impl ActivitySink for QueueSink {
    fn emit(&self, activity: ObservedActivity) {
        if self.stopping.load(Ordering::Acquire) {
            self.counters.overflowed.fetch_add(1, Ordering::Relaxed);
            return;
        }
        self.counters.pending.fetch_add(1, Ordering::Relaxed);
        if self.tx.try_send(activity).is_err() {
            self.counters.pending.fetch_sub(1, Ordering::Relaxed);
            self.counters.overflowed.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Operator-ratified review amendment: only the output thread may detach.
/// It owns records and output handles, never scheduler, Spirit or audit handles.
const ACTIVITY_DRAIN_GRACE: Duration = Duration::from_millis(250);

impl ActivityWriter {
    /// Write each complete JSON line under the ordinary stdout lock. Never
    /// mutate shared descriptor flags, including when stdout/stderr alias.
    pub fn stdout() -> Self {
        Self::start(
            |line| {
                let stdout = std::io::stdout();
                let mut output = stdout.lock();
                output.write_all(line)?;
                output.flush()
            },
            ACTIVITY_QUEUE_CAPACITY,
        )
    }

    /// Inject an output. Blocking is confined to the output-only thread.
    pub fn spawn(mut out: Box<dyn Write + Send>, capacity: usize) -> Self {
        Self::start(
            move |line| {
                out.write_all(line)?;
                out.flush()
            },
            capacity,
        )
    }

    fn start(
        mut output: impl FnMut(&[u8]) -> std::io::Result<()> + Send + 'static,
        capacity: usize,
    ) -> Self {
        let (tx, mut rx) = mpsc::channel::<ObservedActivity>(capacity);
        let counters = Arc::new(WriterCounters::default());
        let thread_counters = Arc::clone(&counters);
        let stopping = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&stopping);
        let abandon = Arc::new(AtomicBool::new(false));
        let abandoned = Arc::clone(&abandon);
        let thread = std::thread::Builder::new()
            .name("maos-observer-activity".into())
            .spawn(move || {
                let mut overflow_reported = false;
                let mut error_reported = false;
                while !abandoned.load(Ordering::Acquire) {
                    if stop.load(Ordering::Acquire) {
                        rx.close();
                    }
                    if !overflow_reported
                        && thread_counters.overflowed.load(Ordering::Relaxed) != 0
                    {
                        overflow_reported = true;
                        eprintln!("maos: observer activity queue full or closed: records are being dropped and counted");
                    }
                    if !error_reported
                        && thread_counters.write_errors.load(Ordering::Relaxed) != 0
                    {
                        error_reported = true;
                        eprintln!("maos: observer activity write failed; failures are counted");
                    }
                    match rx.try_recv() {
                        Ok(activity) => {
                            let result = serde_json::to_vec(&activity)
                                .map_err(std::io::Error::other)
                                .and_then(|mut line| {
                                    line.push(b'\n');
                                    output(&line)
                                });
                            let counter = match result {
                                Ok(()) => &thread_counters.written,
                                Err(_) => &thread_counters.write_errors,
                            };
                            counter.fetch_add(1, Ordering::Relaxed);
                            thread_counters.pending.fetch_sub(1, Ordering::Relaxed);
                        }
                        Err(mpsc::error::TryRecvError::Disconnected) => break,
                        Err(mpsc::error::TryRecvError::Empty) => {
                            std::thread::park_timeout(Duration::from_millis(10));
                        }
                    }
                }
            })
            .expect("spawn the observer activity writer thread");
        Self {
            tx,
            counters,
            stopping,
            abandon,
            thread: Mutex::new(Some(thread)),
        }
    }

    pub fn sink(&self) -> Arc<dyn ActivitySink> {
        Arc::new(QueueSink {
            tx: self.tx.clone(),
            counters: Arc::clone(&self.counters),
            stopping: Arc::clone(&self.stopping),
        })
    }

    pub fn stats(&self) -> WriterStats {
        WriterStats {
            written: self.counters.written.load(Ordering::Relaxed),
            overflowed: self.counters.overflowed.load(Ordering::Relaxed),
            write_errors: self.counters.write_errors.load(Ordering::Relaxed),
            shutdown_abandoned: self.counters.shutdown_abandoned.load(Ordering::Relaxed),
            detached: self.counters.detached.load(Ordering::Relaxed),
        }
    }

    /// Stop accepting records and allow a bounded output-only drain. Join a
    /// finished thread; detach a stalled one without blocking root teardown.
    /// Telemetry and consolidation dispatch tasks are always joined separately.
    pub async fn close(&self) {
        self.stopping.store(true, Ordering::Release);
        let thread = self
            .thread
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        if let Some(thread) = thread {
            thread.thread().unpark();
            let deadline = tokio::time::Instant::now() + ACTIVITY_DRAIN_GRACE;
            while !thread.is_finished() && tokio::time::Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            if thread.is_finished() {
                if thread.join().is_err() {
                    self.counters.write_errors.fetch_add(1, Ordering::Relaxed);
                }
            } else {
                self.abandon.store(true, Ordering::Release);
                self.counters.shutdown_abandoned.store(
                    self.counters.pending.load(Ordering::Relaxed),
                    Ordering::Relaxed,
                );
                self.counters.detached.store(true, Ordering::Release);
                // No join task enters Tokio's blocking pool: runtime shutdown
                // must not inherit the same unbounded wait under another name.
            }
        }
    }
}
