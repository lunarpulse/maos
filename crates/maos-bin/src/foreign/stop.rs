//! Story 38.9 — the hooks that stop one foreign run, over primitives that already exist. The sequence and its
//! timing are E42's; `stop_foreign_run` is what it calls, and what an operator's revocation calls until then.
//!
//! The process end is the container custody kill. No hook waits on `SIGTERM` or on the agent's answer to
//! `session/cancel`, and `foreign.<run>:stopped` is written only once the container is verified gone.
// maos-control: foreign_stop_hooks

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use maos_kernel_core::capability::cap_policy::PolicyTable;
use maos_kernel_core::iac::transparency_log::{FrameKind, TransparencyLogAdapter};
use maos_kernel_core::security::sandbox::t3::child::ContainerTerminal;

use super::operation_gate::HostGate;

/// The longest the kill and the teardown may each take before the run is reported unconfirmed.
const CUSTODY_BUDGET: Duration = Duration::from_secs(10);
/// The longest the cancel hook gives the Host's own client to write `session/cancel` before the kill. It is not a
/// wait for the agent.
const CANCEL_WRITE: Duration = Duration::from_millis(250);

/// What the run's protocol client and its stop hooks tell each other.
#[derive(Debug, Default)]
pub struct TurnSignals {
    /// Set by a stop; the client cancels its turn.
    pub stop: AtomicBool,
    /// A prompt is in flight.
    pub in_turn: AtomicBool,
    /// The client has written `session/cancel`.
    pub cancel_sent: AtomicBool,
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
    /// Closes the run's proxy and every connection it holds.
    pub(super) stop_proxy: Arc<dyn Fn() + Send + Sync>,
    pub(super) terminal: Arc<ContainerTerminal>,
    /// The verdict, once the hooks have run.
    stopped: Mutex<Option<bool>>,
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
            stop_proxy,
            terminal,
            stopped: Mutex::new(None),
        }
    }

    /// New, held and permitted-but-unsent operations refuse from here on.
    pub fn fence_gate(&self) {
        self.live.store(false, Ordering::Release);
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
    /// its connections.
    pub fn cancel_inflight(&self) {
        self.turn.fetch_add(1, Ordering::AcqRel);
        self.signals.stop.store(true, Ordering::Release);
        let by = Instant::now() + CANCEL_WRITE;
        while self.signals.in_turn.load(Ordering::Acquire)
            && !self.signals.cancel_sent.load(Ordering::Acquire)
            && Instant::now() < by
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.gate.abandon();
        (self.stop_proxy)();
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

    /// Run the five hooks once and say whether the container is verified gone. A second caller gets the first
    /// verdict.
    pub fn stop(&self, reason: &'static str) -> bool {
        let mut stopped = self.stopped.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(verdict) = *stopped {
            return verdict;
        }
        self.fence_gate();
        self.revoke_run_authority();
        self.cancel_inflight();
        self.terminate_process_tree();
        let gone = self.verify_terminated();
        if gone {
            let _ = self.log.try_insert_kernel_event_returning_id(
                self.spirit_pid,
                FrameKind::TelemetryEvent,
                None,
                &format!("foreign.{}:stopped", self.run_id),
                serde_json::json!({ "run_id": self.run_id, "reason": reason })
                    .to_string()
                    .as_bytes(),
            );
        } else {
            eprintln!(
                "maos: foreign run {}: its container is not verified gone",
                self.run_id
            );
        }
        *stopped = Some(gone);
        gone
    }
}

/// The running foreign runs of this Host.
#[derive(Default)]
pub struct ForeignRuns(Mutex<BTreeMap<String, Arc<RunControl>>>);

impl ForeignRuns {
    pub fn register(&self, control: Arc<RunControl>) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(control.run_id.clone(), control);
    }

    /// Stop `run_id`: `None` when no such run is registered, else whether its container is verified gone.
    pub fn stop_foreign_run(&self, run_id: &str, reason: &'static str) -> Option<bool> {
        let control = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(run_id)
            .cloned()?;
        let gone = control.stop(reason);
        if gone {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(run_id);
        }
        Some(gone)
    }
}
