//! Story 38.9 — the hooks that stop one foreign run, over primitives that already exist. The sequence and its
//! timing are E42's; `stop_foreign_run` is what it calls, and what an operator's revocation calls until then.
//!
//! The process end is the container custody kill. No hook waits on `SIGTERM` or on the agent's answer to
//! `session/cancel`, and `foreign.<run>:stopped` is written only once the container is verified gone.
// maos-control: foreign_stop_hooks

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use maos_kernel_core::capability::cap_policy::PolicyTable;
use maos_kernel_core::iac::transparency_log::{FrameKind, TransparencyLogAdapter};
use maos_kernel_core::security::sandbox::t3::child::ContainerTerminal;

use super::operation_gate::HostGate;

/// The longest the kill and the teardown may each take before the run is reported unconfirmed.
pub(super) const CUSTODY_BUDGET: Duration = Duration::from_secs(10);
/// The longest the cancel hook gives the Host's own client to write `session/cancel` before the kill. It is not a
/// wait for the agent.
const CANCEL_WRITE: Duration = Duration::from_millis(250);

/// How often and how far apart an outcome row the log refused is tried again within one stop.
const RECORD_TRIES: u32 = 3;
const RECORD_PAUSE: Duration = Duration::from_millis(100);

/// What the run's protocol client and its stop hooks tell each other.
#[derive(Debug, Default)]
pub struct TurnSignals {
    /// Set by a stop; the client cancels its turn.
    pub stop: AtomicBool,
    /// A prompt is in flight.
    pub in_turn: AtomicBool,
    /// The client has written `session/cancel`.
    pub cancel_sent: AtomicBool,
    /// Held while the Host performs an effect for the agent (a file write).
    pub effects: parking_lot::Mutex<()>,
}

/// Everything a stop of one run acts on, shared with whoever may stop it.
pub struct RunControl {
    pub run_id: String,
    pub(super) spirit_pid: u32,
    pub(super) log: Arc<TransparencyLogAdapter>,
    pub(super) live: Arc<AtomicBool>,
    pub(super) turn: Arc<AtomicU64>,
    pub signals: Arc<TurnSignals>,
    pub(super) gate: Arc<HostGate>,
    pub(super) policy: Arc<PolicyTable>,
    /// Revokes the proxy bearer and marks the lease the Host's to clean up.
    pub(super) revoke_bearer: Arc<dyn Fn() + Send + Sync>,
    /// Shuts every connection of the run's proxy and lets no write start, without waiting.
    pub(super) latch_proxy: Arc<dyn Fn() + Send + Sync>,
    /// Ends the run's proxy and waits for its threads.
    pub(super) stop_proxy: Arc<dyn Fn() + Send + Sync>,
    pub(super) terminal: Arc<ContainerTerminal>,
    /// One stop at a time. Read nothing under it: it is held across the kill and the teardown.
    stopping: Mutex<()>,
    /// Custody agreed the container is gone. An unconfirmed stop is tried again by the next caller.
    gone: AtomicBool,
    /// The `stopped` row is in the log. Until then the next caller writes it, and only that.
    recorded: AtomicBool,
    /// No last row of an operation waits for the log.
    said: AtomicBool,
    /// Why the run was first stopped.
    reason: OnceLock<&'static str>,
}

impl RunControl {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        run_id: String,
        spirit_pid: u32,
        log: Arc<TransparencyLogAdapter>,
        live: Arc<AtomicBool>,
        turn: Arc<AtomicU64>,
        gate: Arc<HostGate>,
        policy: Arc<PolicyTable>,
        revoke_bearer: Arc<dyn Fn() + Send + Sync>,
        latch_proxy: Arc<dyn Fn() + Send + Sync>,
        stop_proxy: Arc<dyn Fn() + Send + Sync>,
        terminal: Arc<ContainerTerminal>,
    ) -> Self {
        Self {
            run_id,
            spirit_pid,
            log,
            live,
            turn,
            signals: Arc::default(),
            gate,
            policy,
            revoke_bearer,
            latch_proxy,
            stop_proxy,
            terminal,
            stopping: Mutex::default(),
            gone: AtomicBool::new(false),
            recorded: AtomicBool::new(false),
            said: AtomicBool::new(false),
            reason: OnceLock::new(),
        }
    }

    /// New, held and permitted-but-unsent operations refuse from here on, and no byte of any leaves afterwards: the
    /// send reads the liveness after its socket is registered, and the latch shuts every registered socket after the
    /// liveness is gone.
    pub fn fence_gate(&self) {
        self.live.store(false, Ordering::Release);
        (self.latch_proxy)();
    }

    pub(super) fn gate(&self) -> Arc<HostGate> {
        Arc::clone(&self.gate)
    }

    /// The run's scopes and its proxy bearer are gone. A foreign run holds no capability token.
    pub fn revoke_run_authority(&self) {
        let pid = self.spirit_pid;
        self.policy.mutate(|next| {
            next.manifest_scopes.remove(&pid);
        });
        (self.revoke_bearer)();
    }

    /// The turn is cancelled and its holds die; operations that had left are recorded ambiguous; the proxy closes
    /// its connections. `false`: a Host effect of the run is still being performed.
    #[must_use]
    pub fn cancel_inflight(&self) -> bool {
        self.turn.fetch_add(1, Ordering::AcqRel);
        self.signals.stop.store(true, Ordering::Release);
        let by = Instant::now() + CANCEL_WRITE;
        while self.signals.in_turn.load(Ordering::Acquire)
            && !self.signals.cancel_sent.load(Ordering::Acquire)
            && Instant::now() < by
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        // The proxy's threads first: each says how its own operation ended, which only it knows. What is open after
        // them is ambiguous. An outcome the log refuses now is tried again once the container is gone.
        (self.stop_proxy)();
        let _ = self.gate.abandon();
        self.signals.effects.try_lock_for(CUSTODY_BUDGET).is_some()
    }

    /// Kill the container's process tree through its custody.
    pub fn terminate_process_tree(&self) {
        self.terminal.kill(Instant::now() + CUSTODY_BUDGET);
    }

    /// Whether custody agrees the container is gone: the kill, the payload's end and the runtime's own answer.
    #[must_use]
    pub fn verify_terminated(&self) -> bool {
        self.terminal
            .teardown(Instant::now() + CUSTODY_BUDGET)
            .is_ok()
    }

    /// The container was found gone after custody had given up on it.
    pub(super) fn confirmed_gone(&self) {
        self.gone.store(true, Ordering::Release);
    }

    /// Whether the container is confirmed gone.
    pub(super) fn is_gone(&self) -> bool {
        self.gone.load(Ordering::Acquire)
    }

    /// What the stop that follows is for, when whoever fences the run knows and its own thread will stop it.
    pub(super) fn intend(&self, reason: &'static str) {
        let _ = self.reason.set(reason);
    }

    /// Why the run was stopped, once it was.
    #[must_use]
    pub fn reason(&self) -> &'static str {
        self.reason.get().copied().unwrap_or("running")
    }

    /// The run is over: its container is gone and the log says how its operations ended. Never waits for a stop in
    /// progress.
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.gone.load(Ordering::Acquire)
            && self.recorded.load(Ordering::Acquire)
            && self.said.load(Ordering::Acquire)
    }

    /// Run the five hooks and say whether the container is verified gone. Once it is, later callers are only told
    /// so, after another try at any outcome row the log refused before.
    pub fn stop(&self, reason: &'static str) -> bool {
        let _one = self.stopping.lock().unwrap_or_else(PoisonError::into_inner);
        // What the gate ended the run for, else what the first caller says: a later caller repeats neither.
        let reason = self
            .reason
            .get_or_init(|| self.gate.cause().unwrap_or(reason));
        if !self.gone.load(Ordering::Acquire) {
            self.fence_gate();
            self.revoke_run_authority();
            // A file being written when the stop came is finished before the run is called stopped.
            let quiet = self.cancel_inflight();
            self.terminate_process_tree();
            if !(self.verify_terminated() && quiet) {
                eprintln!(
                    "maos: foreign run {}: its container is not verified gone",
                    self.run_id
                );
                return false;
            }
            self.gone.store(true, Ordering::Release);
        }
        // Also once `stopped` is written: the run's own thread may have had one more row that the log refused. Until
        // every row is in, the run stays with whoever holds it, to be asked again.
        let said = (0..RECORD_TRIES).any(|attempt| {
            if attempt > 0 {
                std::thread::sleep(RECORD_PAUSE);
            }
            // The operations first: `stopped` says that nothing known of the run is unsaid.
            self.gate.abandon()
                && (self.recorded.load(Ordering::Acquire) || {
                    let recorded = self.record_stopped(reason);
                    self.recorded.store(recorded, Ordering::Release);
                    recorded
                })
        });
        self.said.store(said, Ordering::Release);
        if !said {
            eprintln!(
                "maos: foreign run {}: stopped, but the log refused its outcome rows",
                self.run_id
            );
        }
        true
    }

    fn record_stopped(&self, reason: &str) -> bool {
        self.log
            .try_insert_kernel_event_returning_id(
                self.spirit_pid,
                FrameKind::TelemetryEvent,
                None,
                &format!("foreign.{}:stopped", self.run_id),
                serde_json::json!({ "run_id": self.run_id, "reason": reason })
                    .to_string()
                    .as_bytes(),
            )
            .is_ok()
    }
}

/// How long an unload waits for the start it found in progress to take itself back.
const START_BUDGET: Duration = Duration::from_secs(30);

/// The running foreign runs of this Host and those that are being started.
#[derive(Default)]
pub struct ForeignRuns {
    running: Mutex<BTreeMap<String, Arc<RunControl>>>,
    starting: Mutex<Vec<Arc<Starting>>>,
}

impl ForeignRuns {
    fn starting(&self) -> std::sync::MutexGuard<'_, Vec<Arc<Starting>>> {
        self.starting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Announce a start, before its Spirit has a pid anyone could unload.
    pub fn begin(&self, tie: Arc<SpiritTie>) -> StartGuard<'_> {
        let entry = Arc::new(Starting {
            tie,
            pid: OnceLock::new(),
            settled: Mutex::default(),
            end: Condvar::new(),
        });
        self.starting().push(Arc::clone(&entry));
        StartGuard { runs: self, entry }
    }

    /// Wait for the start of the Spirit at `pid`, unloaded meanwhile: `None` when there is none, else whether it is known
    /// to have left no container. One that does not know its pid yet may be it.
    fn unloaded_start(&self, pid: u32) -> Option<bool> {
        let withdrawn: Vec<Arc<Starting>> = self
            .starting()
            .iter()
            .filter(|entry| {
                entry.tie.is_unloaded() && entry.pid.get().is_none_or(|known| *known == pid)
            })
            .cloned()
            .collect();
        let by = Instant::now() + START_BUDGET;
        withdrawn
            .iter()
            .map(|entry| {
                let settled = entry.settled.lock().unwrap_or_else(PoisonError::into_inner);
                let left = by.saturating_duration_since(Instant::now());
                let (settled, _) = entry
                    .end
                    .wait_timeout_while(settled, left, |settled| settled.is_none())
                    .unwrap_or_else(PoisonError::into_inner);
                settled.unwrap_or(false)
            })
            .reduce(|all, gone| all && gone)
    }

    pub fn register(&self, control: Arc<RunControl>) {
        let mut runs = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        // A run that ended by itself took the same stop path and needs no entry.
        runs.retain(|_, known| !known.is_stopped());
        runs.insert(control.run_id.clone(), control);
    }

    /// Stop `run_id`: `None` when no such run is registered, else whether its container is verified gone.
    pub fn stop_foreign_run(&self, run_id: &str, reason: &'static str) -> Option<bool> {
        self.stop(reason, |control| control.run_id == run_id)
    }

    /// [`Self::stop_foreign_run`] for the run of the Spirit at `pid`: what the operator's unload calls, after the Spirit
    /// was unloaded. A start that the unload overtook is waited for.
    pub fn stop_pid(&self, pid: u32, reason: &'static str) -> Option<bool> {
        self.stop(reason, |control| control.spirit_pid == pid)
            .or_else(|| self.unloaded_start(pid))
    }

    fn stop(&self, reason: &'static str, named: impl Fn(&RunControl) -> bool) -> Option<bool> {
        let runs = || self.running.lock().unwrap_or_else(PoisonError::into_inner);
        let control = runs().values().find(|control| named(control)).cloned()?;
        let gone = control.stop(reason);
        if control.is_stopped() {
            runs().remove(&control.run_id);
        }
        Some(gone)
    }
}

/// What ties a foreign run to the Spirit that stands for it in the scheduler, from before the Spirit has a pid.
#[derive(Default)]
pub struct SpiritTie {
    control: OnceLock<Arc<RunControl>>,
    /// The frame stream of a start whose agent has not answered yet.
    stream: Mutex<Option<std::os::unix::net::UnixStream>>,
    unloaded: AtomicBool,
}

impl SpiritTie {
    /// The run exists. A Spirit unloaded before is caught here.
    pub fn bind(&self, control: Arc<RunControl>) {
        let _ = self.control.set(control);
        if self.is_unloaded() {
            self.unloaded();
        }
    }

    /// The Spirit was unloaded, by whatever route: nothing more is sent for its run, and the run's own thread ends
    /// it. A start in progress goes no further.
    pub fn unloaded(&self) {
        self.unloaded.store(true, Ordering::SeqCst);
        self.cut();
        if let Some(control) = self.control.get() {
            control.intend("spirit_unloaded");
            control.fence_gate();
        }
    }

    /// Wait for the agent on `stream` no longer than the Spirit stays loaded.
    pub(super) fn waits_on(&self, stream: &std::os::unix::net::UnixStream) {
        *self.stream.lock().unwrap_or_else(PoisonError::into_inner) = stream.try_clone().ok();
        if self.is_unloaded() {
            self.cut();
        }
    }

    /// The agent answered: from here on the stop of the run ends its stream.
    pub(super) fn answered(&self) {
        *self.stream.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn cut(&self) {
        let stream = self.stream.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(stream) = stream.as_ref() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    }

    #[must_use]
    pub fn is_unloaded(&self) -> bool {
        self.unloaded.load(Ordering::SeqCst)
    }
}

/// A start in progress, for an unload that comes meanwhile. Dropped without a word, it counts as unconfirmed.
struct Starting {
    tie: Arc<SpiritTie>,
    /// Known once the Spirit has one.
    pid: OnceLock<u32>,
    /// Whether nothing of the run is left, or the run is registered: set once, at the end of the start.
    settled: Mutex<Option<bool>>,
    end: Condvar,
}

/// Held for the whole of one start.
pub struct StartGuard<'a> {
    runs: &'a ForeignRuns,
    entry: Arc<Starting>,
}

impl StartGuard<'_> {
    pub fn admitted(&self, pid: u32) {
        let _ = self.entry.pid.set(pid);
    }

    /// The start is over: `gone` when no container of it is left.
    pub fn settle(&self, gone: bool) {
        *self
            .entry
            .settled
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(gone);
        self.entry.end.notify_all();
    }
}

impl Drop for StartGuard<'_> {
    fn drop(&mut self) {
        self.entry
            .settled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert(false);
        self.entry.end.notify_all();
        self.runs
            .starting()
            .retain(|entry| !Arc::ptr_eq(entry, &self.entry));
    }
}
