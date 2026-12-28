//! Story 22-8 (D-22-8-02/03/06 A) — the native directed leg: `maosctl ask mira "<incident>"`.
//!
//! Mira is a native, in-process class: no mailbox turn answers a task frame. This module is the
//! host-side wiring only. [`MiraRunner`] is the [`TaskRunner`] the registry's pump calls; it
//! hands the text to Mira's own task handler (`spirits/mira`: prompt adapter, deterministic
//! diagnosis, memory record, advisory), journals the answer as the `TaskComplete` reply row
//! (`maos.task-reply/<hex>`, as a component's reply is) before it returns, so `task show` reads
//! the same bytes after a restart. Nash stays a bare class object: it is not directable.

use crate::directed_task::{RunFailure, TaskRunner};
use crate::task_attempt::{
    AttemptContext, ClassDecl, Effect, CLASS_MIRA_OPERATOR_TURN, CLASS_MIRA_PEER_FREE_TEXT,
    CLASS_MIRA_PEER_SIGNAL,
};
use maos_domain::invariants::i1::CapabilityToken;
use maos_domain::memory::{MemoryNamespace, MemoryTier, MemoryValue};
use maos_domain::ports::inference::{
    InferenceError, InferencePort, InferenceRequest, InferenceResponse,
};
use maos_iac::adapter::mailbox::{reply_correlation, ReplyLabel};
use maos_kernel_core::iac::transparency_log::FrameKind;
use maos_kernel_core::iac::TransparencyLogAdapter;
use maos_kernel_core::memory::MemoryManagerAdapter;
use std::sync::{Arc, Weak};

/// The Spirit's admitted pid, once the scheduler assigned one.
pub type PidSource = Arc<dyn Fn() -> Option<u32> + Send + Sync>;

/// A [`PidSource`] over the scheduler, resolving `spirit_id` at each call (an upgrade successor
/// or a restart keeps the binding honest). Weak: a source a Spirit retains cannot hold the
/// root's audit senders open past its drain.
pub fn scheduler_pid_source(
    scheduler: &Arc<maos_kernel_core::scheduler::SpiritSchedulerAdapter>,
    spirit_id: &str,
) -> PidSource {
    let (scheduler, spirit_id) = (Arc::downgrade(scheduler), spirit_id.to_owned());
    Arc::new(move || {
        scheduler
            .upgrade()?
            .resolve_pid(&spirit_id)
            .filter(|pid| *pid != 0)
    })
}

/// D-22-8-04 A — the Inference Port of a native Spirit's manifest-declared provider. `None`
/// under the Deterministic mode (the seam carries no port, ADR-064); a declared provider the
/// host router does not register is a typed boot refusal naming every declared provider.
pub fn bind_inference(
    seam: &butler::ButlerSeam,
    declared: &[String],
    pid_of: PidSource,
) -> Result<Option<Arc<dyn InferencePort + Send + Sync>>, String> {
    let Some((build, registered)) = seam.inference.as_ref() else {
        return Ok(None);
    };
    let providers: Vec<String> = declared
        .iter()
        .map(|entry| maos_manifest::split_provider_pin(entry).0.to_owned())
        .collect();
    let provider = researcher::declared_provider(&providers, registered)?;
    let model = maos_manifest::pinned_model(declared, &provider);
    Ok(Some(Arc::new(MintedInference::new(
        seam,
        Arc::clone(build),
        pid_of,
        provider,
        model,
    ))))
}

/// The host's Inference Port for one native Spirit (D-22-8-04 A): every request is re-bound to
/// the Spirit's admitted pid, a freshly minted `ProviderInfer` token and its declared provider
/// and pinned model; the Spirit supplies none of them. The port itself is built per call by
/// the seam's builder, which holds the router and the capability registry weakly, so a native
/// Spirit never keeps the root's audit senders open past its drain.
pub struct MintedInference {
    build: butler::PortBuilder,
    mint: butler::ProviderMint,
    pid_of: PidSource,
    provider: String,
    model: Option<String>,
}

impl MintedInference {
    pub fn new(
        seam: &butler::ButlerSeam,
        build: butler::PortBuilder,
        pid_of: PidSource,
        provider: String,
        model: Option<String>,
    ) -> Self {
        Self {
            build,
            mint: Arc::clone(&seam.mint),
            pid_of,
            provider,
            model,
        }
    }
}

impl InferencePort for MintedInference {
    fn complete(&self, mut request: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        let port = (self.build)().ok_or(InferenceError::Unconfigured)?;
        let pid = (self.pid_of)().ok_or(InferenceError::CapabilityDenied)?;
        let token: CapabilityToken =
            (self.mint)(pid, &self.provider).map_err(|_| InferenceError::CapabilityDenied)?;
        request.spirit_pid = pid;
        request.capability_token = token;
        request.provider_id = Some(self.provider.clone());
        request.options.model_id.clone_from(&self.model);
        port.complete(request)
    }
}

/// Mira's durable per-subject memory: the Private tier, the Default namespace, Markdown (always
/// spilled, so it survives the process), written as Mira's own pid through the kernel's
/// memory manager. The adapter is held weakly: the root's teardown drops it before the drain.
pub struct PidBoundDiagnosisMemory {
    memory: Weak<MemoryManagerAdapter>,
    pid_of: PidSource,
}

impl PidBoundDiagnosisMemory {
    pub fn new(memory: Weak<MemoryManagerAdapter>, pid_of: PidSource) -> Self {
        Self { memory, pid_of }
    }

    fn bound(&self) -> Result<(Arc<MemoryManagerAdapter>, u32), String> {
        let memory = self
            .memory
            .upgrade()
            .ok_or("diagnosis memory: the host shut down")?;
        let pid = (self.pid_of)().ok_or("diagnosis memory: the Spirit has no admitted pid")?;
        Ok((memory, pid))
    }
}

impl mira::DiagnosisMemory for PidBoundDiagnosisMemory {
    fn read(&self, key: &str) -> Result<Option<String>, String> {
        let (memory, pid) = self.bound()?;
        match memory
            .for_spirit(pid)
            .read(MemoryTier::Private, &MemoryNamespace::Default, key)
            .map_err(|e| format!("diagnosis memory read (pid {pid}): {e}"))?
        {
            None => Ok(None),
            Some(MemoryValue::Markdown(markdown)) => Ok(Some(markdown)),
            Some(other) => Err(format!(
                "diagnosis memory read (pid {pid}): `{key}` holds {:?}, not Markdown",
                other.kind()
            )),
        }
    }

    fn write(&self, key: &str, markdown: &str) -> Result<(), String> {
        let (memory, pid) = self.bound()?;
        memory
            .for_spirit(pid)
            .write(
                MemoryTier::Private,
                &MemoryNamespace::Default,
                key,
                MemoryValue::Markdown(markdown.into()),
            )
            .map_err(|e| format!("diagnosis memory write (pid {pid}): {e}"))
    }
}

/// Mira's door-task runner (registered with the directed-task registry beside the installed
/// components': the same bounds, accept row, idempotency key and halt correlation apply).
pub struct MiraRunner {
    mira: mira::Mira,
    /// The same Spirit without a scalar port: a peer's turn never raises a halt.
    peer_mira: mira::Mira,
    inference: Option<Arc<dyn InferencePort + Send + Sync>>,
    memory: PidBoundDiagnosisMemory,
    route: Option<Arc<dyn mira::AdvisoryRoute>>,
    log: Arc<TransparencyLogAdapter>,
    pid_of: PidSource,
    /// One Mira turn at a time (Story 23-2 F2c): the assertion scope is keyed by Mira's pid, so
    /// two overlapping turns would either be refused or mix principals. A second caller waits.
    serial: std::sync::Mutex<()>,
    /// How many callers found the turn already taken and waited for it (Story 23-2 round 3, P1-11).
    /// Counted at the lock itself, so a test can observe a second caller blocked behind the first.
    contended: std::sync::atomic::AtomicUsize,
}

impl MiraRunner {
    /// `mira` is the operator's instance (with her scalar port, so a severe task halts);
    /// `peer_mira` is the same Spirit WITHOUT the scalar port, the only instance a peer's
    /// turn ever runs on.
    pub fn new(
        mira: mira::Mira,
        peer_mira: mira::Mira,
        inference: Option<Arc<dyn InferencePort + Send + Sync>>,
        memory: PidBoundDiagnosisMemory,
        route: Option<Arc<dyn mira::AdvisoryRoute>>,
        log: Arc<TransparencyLogAdapter>,
        pid_of: PidSource,
    ) -> Self {
        Self {
            mira,
            peer_mira,
            inference,
            memory,
            route,
            log,
            pid_of,
            serial: std::sync::Mutex::new(()),
            contended: std::sync::atomic::AtomicUsize::new(0),
        }
    }
}

impl MiraRunner {
    /// Callers that found Mira's turn taken and waited for it so far (a diagnostic, read by the
    /// overlap proof in `native_task_22_8.rs`).
    pub fn contended_turns(&self) -> usize {
        self.contended.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl MiraRunner {
    /// One turn of Mira's task handler on `mira`. `mira`, `memory` and `route` are the state a
    /// caller may touch: the operator's turn gets Mira's own (scalar port included), a peer's
    /// turn gets the peer instance (no scalar port), no memory and no route.
    #[allow(clippy::too_many_arguments)]
    fn turn(
        &self,
        task_id: [u8; 16],
        text: &str,
        assertion: Option<&maos_control::Assertion>,
        mira: &mira::Mira,
        memory: &dyn mira::DiagnosisMemory,
        route: Option<&dyn mira::AdvisoryRoute>,
        allow_inference: bool,
    ) -> Result<String, RunFailure> {
        let _serial = match self.serial.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                self.contended
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                self.serial
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
            }
        };
        let pid = (self.pid_of)().ok_or_else(|| RunFailure {
            reason: "dispatch_refused",
            detail: "Mira has no admitted pid".into(),
        })?;
        // The task's assertion governs the mints for Mira's pid for this turn (Story 23-2).
        let _scope = crate::assertion_supply::enter(pid, assertion).map_err(|_| RunFailure {
            reason: "dispatch_refused",
            detail: "an assertion scope is already active for this Spirit".into(),
        })?;
        // The turn is under way: Mira's answer is the one effect, and it is not yet journaled.
        #[cfg(feature = "crash-points")]
        {
            // The native delivery, counted by the graded harness as the installed session loop's is.
            crate::crash_points::announce_delivery(task_id);
            crate::crash_points::kill_point(crate::crash_points::RUNNER_MID_TURN);
        }
        let answer = mira
            .handle_task(
                text,
                // A re-run of a signal gets no inference port at all: it cannot call one.
                self.inference
                    .as_deref()
                    .filter(|_| allow_inference)
                    .map(|port| port as &dyn InferencePort),
                memory,
                route,
            )
            .map_err(|error| RunFailure {
                reason: error.code(),
                detail: error.detail().to_owned(),
            })?
            .to_json();
        // The reply row precedes `completed` (log before deliver).
        // The row holds the answer's length only (story 43.7); the answer goes to the pump alone.
        let payload = serde_json::json!({ "TaskComplete": { "len": answer.len() } });
        self.log
            .insert_frame_event_with_correlation(
                FrameKind::TaskComplete,
                pid,
                None,
                &reply_correlation(ReplyLabel::Task, task_id),
                "task.reply",
                payload.to_string().as_bytes(),
                maos_domain::invariants::i3::FrameOrigin::Kernel,
            )
            .into_inner();
        Ok(answer)
    }
}

/// The diagnosis memory of a peer turn: none. A remote peer holds none of the operator's
/// authority over Mira's records: it reads no count of earlier diagnoses and overwrites none.
struct PeerDiagnosisMemory;

impl mira::DiagnosisMemory for PeerDiagnosisMemory {
    fn read(&self, _key: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn write(&self, _key: &str, _markdown: &str) -> Result<(), String> {
        Ok(())
    }
}

impl TaskRunner for MiraRunner {
    /// Story 43.5 — the class stored with the task, decided from the input at accept. Mira's operator turn writes
    /// diagnosis memory and may raise a halt scalar and an advisory: `unknown`. A peer's text that parses as a valid
    /// `AnomalySignal` before any inference is considered is answered with no inference, memory, halt or advisory:
    /// `side_effect_free`. Any other peer text may call inference: `unknown`, never re-run.
    fn class_for(&self, spirit_id: &str, peer: bool, input: &str) -> ClassDecl {
        let _ = spirit_id;
        let id = if !peer {
            CLASS_MIRA_OPERATOR_TURN
        } else if mira::is_signal_text(input) {
            CLASS_MIRA_PEER_SIGNAL
        } else {
            CLASS_MIRA_PEER_FREE_TEXT
        };
        ClassDecl {
            id: id.to_owned(),
            effect: self.effect_of_class(id),
        }
    }

    fn effect_of_class(&self, class_id: &str) -> Effect {
        if class_id == CLASS_MIRA_PEER_SIGNAL {
            Effect::SideEffectFree
        } else {
            Effect::Unknown
        }
    }

    fn run(
        &self,
        task_id: [u8; 16],
        text: &str,
        assertion: Option<&maos_control::Assertion>,
    ) -> Result<String, RunFailure> {
        self.turn(
            task_id,
            text,
            assertion,
            &self.mira,
            &self.memory,
            self.route.as_deref(),
            true,
        )
    }

    /// The attempt-aware peer turn: a re-run of a `peer_signal` task is handed no inference port.
    fn run_peer_attempt(
        &self,
        attempt: &AttemptContext<'_>,
        text: &str,
        peer: &crate::directed_task::PeerTask<'_>,
    ) -> Result<String, RunFailure> {
        let _ = peer;
        let allow_inference = !(attempt.is_rerun() && attempt.class.id == CLASS_MIRA_PEER_SIGNAL);
        self.turn(
            attempt.attempt_id,
            text,
            None,
            &self.peer_mira,
            &PeerDiagnosisMemory,
            None,
            allow_inference,
        )
    }

    /// Story 23-5 (D-23-5-05 A, D-23-5-11 A; provisional until the operator rules): a peer never
    /// holds human authority. Mira's turn is native (no frame crosses a session), so the claim
    /// is made here: a peer task is her diagnosis of the submitted text and nothing else. It
    /// carries no assertion (a peer's bearer never governs mints), reads and writes no
    /// diagnosis memory, routes no advisory under her identity, reports no internal denial
    /// code, and RAISES NO KERNEL HALT: it runs on the peer instance, which has no scalar
    /// port, so a severe diagnosis is answered but never written as a halt scalar under
    /// Mira's identity. The peer's identity is the task's actor on the accept row.
    fn run_peer(
        &self,
        task_id: [u8; 16],
        text: &str,
        peer: &crate::directed_task::PeerTask<'_>,
    ) -> Result<String, RunFailure> {
        let _ = peer;
        self.turn(
            task_id,
            text,
            None,
            &self.peer_mira,
            &PeerDiagnosisMemory,
            None,
            true,
        )
    }
}
