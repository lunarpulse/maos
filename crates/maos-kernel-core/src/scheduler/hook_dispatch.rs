#![forbid(unsafe_code)]

//! Per-hook dispatch — kernel calls each lifecycle hook through the
//! type-erased `AnySpiritObj` after checking (a) manifest `[lifecycle]`
//! declares it AND (b) the per-hook budget envelope. Emits
//! `BudgetWarning` at 80% of `time_cap_seconds` per NFR-Perf-6.
//!
//! Architecture §4.1 + Story 5.1 Task 5.

use std::sync::Arc;
use std::time::Duration;

use tokio::time::timeout;

use crate::iac::transparency_log::{FrameKind, TransparencyLogAdapter};
use crate::scheduler::control_block::{
    FiringScope, LiveScoped, ReadPhase, ScopeRefusal, SpiritControlBlock,
};
use crate::scheduler::kernel_ctx::KernelCtx;
use crate::telemetry::iac_rt::IacRtMetrics;
use maos_domain::invariants::i3::FrameOrigin;
use std::collections::BTreeMap;
use std::sync::RwLock;

/// FR13 (D-LRQC-07 A): the event-driven hooks a quarantined pid is refused. Operator lifecycle
/// hooks (load/start/pause/resume/unload/snapshot/swap) still fire.
const FENCED_HOOKS: [&str; 5] = [
    "on_frame",
    "on_telemetry_event",
    "on_schedule",
    "on_idle",
    "on_consolidate",
];

/// Outcome of a hook fire.
#[derive(Debug, Clone, PartialEq)]
pub enum HookOutcome {
    Fired {
        wall_ns: u64,
    },
    SkippedManifest,
    /// FR13: the pid is quarantined; an event-driven hook was refused. Never a strike or crash.
    SkippedQuarantined,
    /// A scoped `on_idle` firing was refused before its body: the runtime, generation or
    /// epoch it bound is no longer live, or its wall had passed. Never stamped as fired.
    SkippedStale,
    BudgetExceeded {
        wall_ns: u64,
        cap_seconds: u64,
    },
    BudgetWarning80 {
        wall_ns: u64,
        cap_seconds: u64,
        fired: bool,
    },
    Panicked {
        panic_payload_preview: String,
    },
    DeferredToNextStory,
    /// The Spirit has a pending epistemic halt; the idle pass did not run.
    HaltPending,
}

/// Dispatches lifecycle hooks through the Spirit's AnySpiritObj,
/// enforcing manifest gates and budget envelopes.
#[derive(Clone)]
#[maos_attrs::i9_exempt(
    reason = "lifecycle-hook dispatcher holding Arc handles to the already-exempt transparency-log adapter + iac-rt metrics; supervised composite per I9 (Story 7.1.7 baseline-reset)"
)]
pub struct HookDispatcher {
    tl: Arc<TransparencyLogAdapter>,
    pub metrics: Arc<IacRtMetrics>,
    memory_manager: Option<Arc<crate::memory::MemoryManagerAdapter>>,
    capability: Option<Arc<crate::capability::CapabilityRegistryAdapter>>,
    working_memory_orchestrator:
        Option<Arc<crate::capability::working_memory::orchestrator::WorkingMemoryOrchestrator>>,
    iac: Option<Arc<crate::iac::IacBusAdapter>>,
    halt_registry: Option<Arc<crate::halt::HaltRegistry>>,
    distillate_writer: Option<Arc<crate::iac::distillate::DistillateWriter>>,
    self_telemetry: Option<Arc<crate::memory::self_telemetry::SelfTelemetryAggregator>>,
    /// Story 5.3 — shared SCB map for wiring KernelCtx::heartbeat
    spirits: Option<Arc<RwLock<BTreeMap<u32, Arc<SpiritControlBlock>>>>>,
    /// Injectable time cap for testing (default = 30s).
    pub time_cap_seconds: u64,
    /// Narrowing-only override of the wall of a kernel-triggered `on_idle` / `on_schedule`
    /// firing (Story 21-9 AC8). The dispatcher enforces a fixed 30 s ceiling
    /// (`DEFAULT_TIME_CAP_SECONDS`): a value above it is ignored; a lower one shortens the
    /// wall (for testing a short absolute deadline under a long manifest cap).
    pub firing_ceiling_seconds: u64,
}

impl HookDispatcher {
    pub fn new(tl: Arc<TransparencyLogAdapter>, metrics: Arc<IacRtMetrics>) -> Self {
        Self {
            tl,
            metrics,
            memory_manager: None,
            capability: None,
            working_memory_orchestrator: None,
            iac: None,
            halt_registry: None,
            distillate_writer: None,
            self_telemetry: None,
            spirits: None,
            time_cap_seconds: Self::DEFAULT_TIME_CAP_SECONDS,
            firing_ceiling_seconds: Self::DEFAULT_TIME_CAP_SECONDS,
        }
    }

    pub const DEFAULT_TIME_CAP_SECONDS: u64 = 30;

    pub fn with_memory_manager(mut self, m: Arc<crate::memory::MemoryManagerAdapter>) -> Self {
        self.memory_manager = Some(m);
        self
    }

    pub fn with_capability(mut self, c: Arc<crate::capability::CapabilityRegistryAdapter>) -> Self {
        self.capability = Some(c);
        self
    }

    pub fn with_working_memory_orchestrator(
        mut self,
        o: Arc<crate::capability::working_memory::orchestrator::WorkingMemoryOrchestrator>,
    ) -> Self {
        self.working_memory_orchestrator = Some(o);
        self
    }

    pub fn with_iac(mut self, i: Arc<crate::iac::IacBusAdapter>) -> Self {
        self.iac = Some(i);
        self
    }

    pub fn with_halt_registry(mut self, h: Arc<crate::halt::HaltRegistry>) -> Self {
        self.halt_registry = Some(h);
        self
    }

    pub fn with_distillate_writer(
        mut self,
        d: Arc<crate::iac::distillate::DistillateWriter>,
    ) -> Self {
        self.distillate_writer = Some(d);
        self
    }

    pub fn with_self_telemetry(
        mut self,
        s: Arc<crate::memory::self_telemetry::SelfTelemetryAggregator>,
    ) -> Self {
        self.self_telemetry = Some(s);
        self
    }

    pub fn with_spirits(
        mut self,
        spirits: Arc<RwLock<BTreeMap<u32, Arc<SpiritControlBlock>>>>,
    ) -> Self {
        self.spirits = Some(spirits);
        self
    }

    fn build_kernel_ctx<'a>(
        &self,
        ctx: &'a mut maos_spirit_abi::ctx::Ctx,
        spirit_pid: u32,
    ) -> KernelCtx<'a> {
        let mut kctx = KernelCtx::new(ctx).with_spirit_pid(spirit_pid);
        if let Some(ref m) = self.memory_manager {
            kctx = kctx.with_memory_manager(Arc::clone(m));
        }
        if let Some(ref c) = self.capability {
            kctx = kctx.with_capability(Arc::clone(c));
        }
        if let Some(ref o) = self.working_memory_orchestrator {
            kctx = kctx.with_working_memory_orchestrator(Arc::clone(o));
        }
        if let Some(ref i) = self.iac {
            kctx = kctx.with_iac(Arc::clone(i));
        }
        if let Some(ref h) = self.halt_registry {
            kctx = kctx.with_halt_registry(Arc::clone(h));
        }
        if let Some(ref d) = self.distillate_writer {
            kctx = kctx.with_distillate_writer(Arc::clone(d));
        }
        if let Some(ref s) = self.self_telemetry {
            kctx = kctx.with_self_telemetry(Arc::clone(s));
        }
        if let Some(ref spirits) = self.spirits {
            kctx = kctx.with_spirits(Arc::clone(spirits));
        }
        kctx
    }

    fn hook_allowed(scb: &SpiritControlBlock, hook_name: &str) -> bool {
        let runtime = scb.runtime_snapshot();
        let enabled: Vec<&str> = runtime
            .manifest
            .lifecycle
            .enabled_hooks
            .iter()
            .map(|hook| hook.as_str())
            .collect();
        maos_spirit_abi::lifecycle::kernel_invocation_allowed(&enabled, hook_name)
    }

    async fn emit_budget_frame(
        &self,
        scb: &SpiritControlBlock,
        hook_name: &str,
        wall_ns: u64,
        cap_seconds: u64,
        kind: FrameKind,
    ) {
        let payload = maos_domain::frame::BudgetEnvelope {
            spirit_pid: scb.pid,
            hook_name: hook_name.to_owned(),
            wall_ns,
            cap_seconds,
        };

        if let Some(iac) = &self.iac {
            let mut frame_id = [0_u8; 16];
            frame_id[..4].copy_from_slice(&scb.pid.to_le_bytes());
            frame_id[4..12].copy_from_slice(&wall_ns.to_le_bytes());
            frame_id[12..].copy_from_slice(&(kind as u32).to_le_bytes());
            let frame = maos_domain::frame::IacFrame {
                frame_id,
                timestamp_ns: crate::capability::cap_tokens::monotonic_now_ns(),
                logical_clock: 0,
                from: maos_domain::frame::FrameAddress {
                    spirit_id: maos_spirit_abi::identity::SpiritId::from("kernel"),
                    host_id: None,
                    role: None,
                },
                to: vec![maos_domain::frame::FrameAddress {
                    spirit_id: maos_spirit_abi::identity::SpiritId::from(scb.spirit_id.clone()),
                    host_id: None,
                    role: None,
                }]
                .into(),
                kind: match kind {
                    FrameKind::BudgetWarning => maos_spirit_abi::identity::FrameKind::BudgetWarning,
                    FrameKind::BudgetExceeded => {
                        maos_spirit_abi::identity::FrameKind::BudgetExceeded
                    }
                    _ => return,
                },
                intent: maos_domain::invariants::i1::IntentClass::Standard,
                payload: match kind {
                    FrameKind::BudgetWarning => {
                        maos_domain::frame::FramePayload::BudgetWarning(payload)
                    }
                    FrameKind::BudgetExceeded => {
                        maos_domain::frame::FramePayload::BudgetExceeded(payload)
                    }
                    _ => return,
                },
                auto_marker: FrameOrigin::Kernel,
                consent_envelope: None,
                intent_lineage: Default::default(),
            };
            if iac.deliver_typed(frame, 0, None).await.is_ok() {
                return;
            }
        }

        // Keep the event auditable even when the invoking Spirit's mailbox has
        // already disappeared; delivery failure must not erase budget evidence.
        let ratio = if cap_seconds > 0 {
            (wall_ns as f64) / (cap_seconds as f64 * 1_000_000_000.0)
        } else {
            1.0
        };
        let payload = serde_json::json!({
            "spirit_pid": scb.pid,
            "hook_name": hook_name,
            "wall_ns": wall_ns,
            "cap_seconds": cap_seconds,
            "ratio_breached": ratio,
        });
        let _ = self.tl.insert_frame_event(
            kind,
            scb.pid,
            None,
            &format!("hook.budget.{}", hook_name),
            payload.to_string().as_bytes(),
            FrameOrigin::SpiritAuto,
        );
    }

    pub async fn fire_on_load(&self, scb: &SpiritControlBlock) -> HookOutcome {
        self.fire_no_payload_hook(scb, "on_load", |obj, ctx| obj.on_load(ctx))
            .await
    }

    pub async fn fire_on_start(&self, scb: &SpiritControlBlock) -> HookOutcome {
        self.fire_no_payload_hook(scb, "on_start", |obj, ctx| obj.on_start(ctx))
            .await
    }

    pub async fn fire_on_idle(&self, scb: &SpiritControlBlock) -> HookOutcome {
        self.fire_on_idle_guarded(scb, ()).await
    }

    /// `on_idle` for an object that declares scoped-idle hooks: the object, publication
    /// generation and activation epoch are bound **before queueing**, the body runs that bound
    /// object under a [`FiringScope`] (refused with `SkippedStale` if the scope is no longer
    /// live when the body would start), the dispatcher's timeout calls `cancel()`, and a
    /// return at or after the wall or a cancel reports `BudgetExceeded`. An object without
    /// the capability fires exactly as [`Self::fire_on_idle`].
    pub async fn fire_on_idle_scoped(&self, scb: &Arc<SpiritControlBlock>) -> HookOutcome {
        self.fire_on_idle_scoped_guarded(scb, ()).await
    }

    /// `fire_on_idle` with an execution guard. `guard` moves into the
    /// blocking closure and drops only when the native hook actually returns
    /// (or immediately when the hook is not dispatched). The dispatch wait is
    /// still bounded by the hook wall; the guard is not released by it.
    pub(crate) async fn fire_on_idle_guarded<G: Send + 'static>(
        &self,
        scb: &SpiritControlBlock,
        guard: G,
    ) -> HookOutcome {
        self.fire_idle(scb, None, guard).await
    }

    /// `fire_on_idle_scoped` with an execution guard; see `fire_on_idle_guarded`.
    pub(crate) async fn fire_on_idle_scoped_guarded<G: Send + 'static>(
        &self,
        scb: &Arc<SpiritControlBlock>,
        guard: G,
    ) -> HookOutcome {
        self.fire_idle(scb, Some(scb), guard).await
    }

    async fn fire_idle<G: Send + 'static>(
        &self,
        scb: &SpiritControlBlock,
        scoped: Option<&Arc<SpiritControlBlock>>,
        guard: G,
    ) -> HookOutcome {
        if let Some(halts) = &self.halt_registry {
            if !halts.drain_for_spirit_dry_run(scb.pid).is_empty() {
                return HookOutcome::HaltPending;
            }
        }
        self.fire_payload_hook_guarded(
            scb,
            "on_idle",
            &[],
            guard,
            scoped,
            |obj, ctx, _, deadline| obj.on_idle_until(ctx, deadline),
        )
        .await
    }

    /// The runtime-owned handle, generation and stable epoch of the live object, read from one
    /// runtime snapshot. The door downcasts `handle` to the Spirit; a staged object that did
    /// not commit is not in the cell and is never returned. Refused for an object without the
    /// scoped-idle capability, a non-`Running` SCB and an in-flight leaving transition.
    pub fn live_scoped_identity(scb: &SpiritControlBlock) -> Result<LiveScoped, ScopeRefusal> {
        let (runtime, generation) = scb.runtime_snapshot_with_generation();
        let handle = runtime
            .spirit_obj
            .scoped_idle()
            .ok_or(ScopeRefusal::NotScoped)?
            .handle();
        let epoch = scb.stable_epoch()?;
        Ok(LiveScoped {
            handle,
            generation,
            epoch,
        })
    }

    /// A scope for a non-hook operation (O3): wall = the `on_idle` firing ceiling
    /// ([`Self::hook_cap_seconds`]). Refuses a non-running SCB, an odd or unstable epoch, and a
    /// generation or epoch different from `live`; creates no task, timer or lease. A scope is an
    /// execution bound, never an authorization.
    pub fn admit_operation_scope(
        &self,
        scb: &Arc<SpiritControlBlock>,
        live: &LiveScoped,
    ) -> Result<Arc<FiringScope>, ScopeRefusal> {
        self.admit_operation_scope_observed(scb, live, &|_| {})
    }

    #[doc(hidden)]
    pub fn admit_operation_scope_observed(
        &self,
        scb: &Arc<SpiritControlBlock>,
        live: &LiveScoped,
        observe: &dyn Fn(ReadPhase),
    ) -> Result<Arc<FiringScope>, ScopeRefusal> {
        let epoch = scb.stable_epoch_observed(observe)?;
        let generation = scb.runtime_generation();
        if epoch != live.epoch || generation != live.generation {
            return Err(ScopeRefusal::Stale);
        }
        let wall = Duration::from_secs(self.hook_cap_seconds(scb, "on_idle"));
        Ok(FiringScope::new(
            scb,
            generation,
            epoch,
            std::time::Instant::now() + wall,
        ))
    }

    pub async fn fire_on_pause(&self, scb: &SpiritControlBlock) -> HookOutcome {
        self.fire_no_payload_hook(scb, "on_pause", |obj, ctx| obj.on_pause(ctx))
            .await
    }

    pub async fn fire_on_resume(&self, scb: &SpiritControlBlock) -> HookOutcome {
        self.fire_no_payload_hook(scb, "on_resume", |obj, ctx| obj.on_resume(ctx))
            .await
    }

    pub async fn fire_on_unload(&self, scb: &SpiritControlBlock) -> HookOutcome {
        self.fire_no_payload_hook(scb, "on_unload", |obj, ctx| obj.on_unload(ctx))
            .await
    }

    pub async fn fire_on_frame(&self, scb: &SpiritControlBlock, payload: &[u8]) -> HookOutcome {
        self.fire_payload_hook(scb, "on_frame", payload, |obj, ctx, p| obj.on_frame(ctx, p))
            .await
    }

    pub async fn fire_on_telemetry_event(
        &self,
        scb: &SpiritControlBlock,
        payload: &[u8],
    ) -> HookOutcome {
        self.fire_payload_hook(scb, "on_telemetry_event", payload, |obj, ctx, p| {
            obj.on_telemetry_event(ctx, p)
        })
        .await
    }

    pub async fn fire_on_schedule(&self, scb: &SpiritControlBlock, payload: &[u8]) -> HookOutcome {
        self.fire_on_schedule_guarded(scb, payload, ()).await
    }

    /// `fire_on_schedule` with an execution guard; see `fire_on_idle_guarded`.
    pub(crate) async fn fire_on_schedule_guarded<G: Send + 'static>(
        &self,
        scb: &SpiritControlBlock,
        payload: &[u8],
        guard: G,
    ) -> HookOutcome {
        self.fire_payload_hook_guarded(
            scb,
            "on_schedule",
            payload,
            guard,
            None,
            |obj, ctx, p, deadline| obj.on_schedule_until(ctx, p, deadline),
        )
        .await
    }

    pub async fn fire_on_swap_in(&self, scb: &SpiritControlBlock, payload: &[u8]) -> HookOutcome {
        self.fire_payload_hook(scb, "on_swap_in", payload, |obj, ctx, p| {
            obj.on_swap_in(ctx, p)
        })
        .await
    }

    pub async fn fire_on_consolidate(
        &self,
        scb: &SpiritControlBlock,
        payload: &[u8],
    ) -> HookOutcome {
        self.fire_payload_hook(scb, "on_consolidate", payload, |obj, ctx, p| {
            obj.on_consolidate(ctx, p)
        })
        .await
    }

    /// Story 5.2 — Fire the on_swap_out hook on the predecessor.
    pub async fn fire_on_swap_out(&self, scb: &SpiritControlBlock) -> HookOutcome {
        self.fire_no_payload_hook(scb, "on_swap_out", |obj, ctx| obj.on_swap_out(ctx))
            .await
    }

    /// Auto-revert's on_swap_out: delivered only if the runtime still is exactly the
    /// publication `(expected, generation)` when the blocking task reads it; otherwise
    /// nothing runs and the outcome is `SkippedManifest`, never a counted firing.
    pub(crate) async fn fire_on_swap_out_exact(
        &self,
        scb: &Arc<SpiritControlBlock>,
        expected: &Arc<dyn crate::scheduler::control_block::AnySpiritObj>,
        generation: u64,
    ) -> HookOutcome {
        let (expected, live) = (Arc::clone(expected), Arc::clone(scb));
        let ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ran_in = Arc::clone(&ran);
        let outcome = self
            .fire_no_payload_hook(scb, "on_swap_out", move |obj, ctx| {
                if std::ptr::addr_eq(Arc::as_ptr(obj), Arc::as_ptr(&expected))
                    && live.runtime_generation() == generation
                {
                    ran_in.store(true, std::sync::atomic::Ordering::Release);
                    obj.on_swap_out(ctx);
                }
            })
            .await;
        match outcome {
            HookOutcome::Fired { .. } | HookOutcome::BudgetWarning80 { .. }
                if !ran.load(std::sync::atomic::Ordering::Acquire) =>
            {
                HookOutcome::SkippedManifest
            }
            other => other,
        }
    }

    /// Story 8.11 / AC3 — the effective hook time cap for a Spirit: its declared
    /// `[budget].time_cap_seconds` when present, else the dispatcher default
    /// (`DEFAULT_TIME_CAP_SECONDS`). The kernel never learns what the budget
    /// bounds — only that this Spirit's hooks must finish within it.
    fn effective_cap_seconds(&self, scb: &SpiritControlBlock) -> u64 {
        scb.runtime_snapshot()
            .manifest
            .budget
            .as_ref()
            .map(|budget| budget.time_cap_seconds as u64)
            .unwrap_or(self.time_cap_seconds)
    }

    /// Story 21-9 AC8 — the wall a hook runs under. The kernel-triggered
    /// `on_schedule` / `on_idle` firings are held to
    /// `min(effective cap, firing_ceiling_seconds)` (30 s by default)
    /// so a long declared `[budget].time_cap_seconds` cannot keep one in
    /// flight past the ceiling; every other hook keeps its effective cap.
    fn hook_cap_seconds(&self, scb: &SpiritControlBlock, hook_name: &str) -> u64 {
        let cap_seconds = self.effective_cap_seconds(scb);
        if matches!(hook_name, "on_schedule" | "on_idle") {
            // The public override only narrows; the 30 s ceiling is never raised.
            cap_seconds.min(
                self.firing_ceiling_seconds
                    .min(Self::DEFAULT_TIME_CAP_SECONDS),
            )
        } else {
            cap_seconds
        }
    }

    /// Story 5.2 — Fire the snapshot hook on the predecessor.
    /// Returns the CBOR-encoded state blob on success.
    pub async fn fire_snapshot(&self, scb: &SpiritControlBlock) -> Result<Vec<u8>, HookOutcome> {
        if !Self::hook_allowed(scb, "snapshot") {
            return Err(HookOutcome::SkippedManifest);
        }
        let cap_seconds = self.effective_cap_seconds(scb);
        let wall_start = crate::capability::cap_tokens::monotonic_now_ns();
        let runtime = scb.runtime_cell();

        let spirit_pid = scb.pid;
        let spirits = self.spirits.clone();
        let snapshot_future = timeout(
            Duration::from_secs(cap_seconds),
            tokio::task::spawn_blocking(move || {
                let mut ctx = maos_spirit_abi::ctx::Ctx::for_rust_inproc_hook(
                    maos_spirit_abi::ctx::CapabilityHandle(0),
                    maos_spirit_abi::ctx::MailboxHandle(0),
                );
                let mut kernel_ctx = KernelCtx::new(&mut ctx).with_spirit_pid(spirit_pid);
                if let Some(ref s) = spirits {
                    kernel_ctx = kernel_ctx.with_spirits(Arc::clone(s));
                }
                let spirit_obj = runtime.read().spirit_obj.clone();
                spirit_obj.snapshot(&mut kernel_ctx)
            }),
        );

        let result = snapshot_future.await;
        let wall_ns = crate::capability::cap_tokens::monotonic_now_ns() - wall_start;

        // Determine telemetry outcome from the inner result, not the outer timeout.
        let telemetry_outcome = match &result {
            Ok(Ok(_)) => crate::telemetry::iac_rt::Outcome::Ok,
            Ok(Err(_)) => crate::telemetry::iac_rt::Outcome::Err,
            Err(_) => crate::telemetry::iac_rt::Outcome::Timeout,
        };
        self.metrics.record_iac_rt(
            crate::telemetry::iac_rt::Service::SpiritScheduler,
            telemetry_outcome,
            wall_ns / 1000,
        );

        match result {
            Ok(Ok(state_blob)) => Ok(state_blob),
            Ok(Err(join_err)) => {
                let msg = if let Ok(panic_msg) = join_err.try_into_panic() {
                    if let Some(s) = panic_msg.downcast_ref::<String>() {
                        s.clone()
                    } else if let Some(s) = panic_msg.downcast_ref::<&str>() {
                        s.to_string()
                    } else {
                        "unknown panic payload".into()
                    }
                } else {
                    "spawn_blocking cancelled".into()
                };
                Err(HookOutcome::Panicked {
                    panic_payload_preview: msg,
                })
            }
            Err(_elapsed) => {
                self.emit_budget_frame(
                    scb,
                    "snapshot",
                    wall_ns,
                    cap_seconds,
                    crate::iac::transparency_log::FrameKind::BudgetExceeded,
                )
                .await;
                Err(HookOutcome::BudgetExceeded {
                    wall_ns,
                    cap_seconds,
                })
            }
        }
    }

    /// Story 5.2 — Fire the migrate hook on the successor.
    /// Returns the migrated state blob on success.
    pub async fn fire_migrate(
        &self,
        scb: &SpiritControlBlock,
        predecessor_state: &[u8],
    ) -> Result<Vec<u8>, maos_spirit_abi::lifecycle::MigratorError> {
        if !Self::hook_allowed(scb, "migrate") {
            return Err(maos_spirit_abi::lifecycle::MigratorError::new_internal(
                "manifest does not permit migrate hook",
            ));
        }
        let cap_seconds = self.effective_cap_seconds(scb);
        let wall_start = crate::capability::cap_tokens::monotonic_now_ns();
        let runtime = scb.runtime_cell();
        let predecessor_state = predecessor_state.to_vec();

        let spirit_pid = scb.pid;
        let spirits = self.spirits.clone();
        let migrate_future = timeout(
            Duration::from_secs(cap_seconds),
            tokio::task::spawn_blocking(move || {
                let mut ctx = maos_spirit_abi::ctx::Ctx::for_rust_inproc_hook(
                    maos_spirit_abi::ctx::CapabilityHandle(0),
                    maos_spirit_abi::ctx::MailboxHandle(0),
                );
                let mut kernel_ctx = KernelCtx::new(&mut ctx).with_spirit_pid(spirit_pid);
                if let Some(ref s) = spirits {
                    kernel_ctx = kernel_ctx.with_spirits(Arc::clone(s));
                }
                let spirit_obj = runtime.read().spirit_obj.clone();
                spirit_obj.migrate(&mut kernel_ctx, &predecessor_state)
            }),
        );

        let result = migrate_future.await;
        let wall_ns = crate::capability::cap_tokens::monotonic_now_ns() - wall_start;

        // Determine telemetry outcome from the inner result, not the outer timeout.
        let telemetry_outcome = match &result {
            Ok(Ok(Ok(_))) => crate::telemetry::iac_rt::Outcome::Ok,
            Ok(Ok(Err(_))) => crate::telemetry::iac_rt::Outcome::Err,
            Ok(Err(_)) => crate::telemetry::iac_rt::Outcome::Err,
            Err(_) => crate::telemetry::iac_rt::Outcome::Timeout,
        };
        self.metrics.record_iac_rt(
            crate::telemetry::iac_rt::Service::SpiritScheduler,
            telemetry_outcome,
            wall_ns / 1000,
        );

        match result {
            Ok(Ok(Ok(migrated_blob))) => Ok(migrated_blob),
            Ok(Ok(Err(migrator_err))) => Err(migrator_err),
            Ok(Err(join_err)) => {
                let msg = if let Ok(panic_msg) = join_err.try_into_panic() {
                    if let Some(s) = panic_msg.downcast_ref::<String>() {
                        s.clone()
                    } else if let Some(s) = panic_msg.downcast_ref::<&str>() {
                        s.to_string()
                    } else {
                        "unknown panic payload".into()
                    }
                } else {
                    "spawn_blocking cancelled".into()
                };
                Err(maos_spirit_abi::lifecycle::MigratorError::new_internal(
                    format!("hook panicked: {msg}"),
                ))
            }
            Err(_elapsed) => {
                self.emit_budget_frame(
                    scb,
                    "migrate",
                    wall_ns,
                    cap_seconds,
                    crate::iac::transparency_log::FrameKind::BudgetExceeded,
                )
                .await;
                Err(maos_spirit_abi::lifecycle::MigratorError::new_internal(
                    "migrate hook timed out",
                ))
            }
        }
    }

    async fn fire_no_payload_hook<F>(
        &self,
        scb: &SpiritControlBlock,
        hook_name: &'static str,
        fire_fn: F,
    ) -> HookOutcome
    where
        F: Fn(&Arc<dyn crate::scheduler::control_block::AnySpiritObj>, &mut KernelCtx)
            + Send
            + Sync
            + 'static,
    {
        self.fire_payload_hook(scb, hook_name, &[], move |obj, ctx, _| fire_fn(obj, ctx))
            .await
    }

    async fn fire_payload_hook<F>(
        &self,
        scb: &SpiritControlBlock,
        hook_name: &'static str,
        payload: &[u8],
        fire_fn: F,
    ) -> HookOutcome
    where
        F: Fn(&Arc<dyn crate::scheduler::control_block::AnySpiritObj>, &mut KernelCtx, &[u8])
            + Send
            + Sync
            + 'static,
    {
        self.fire_payload_hook_guarded(scb, hook_name, payload, (), None, move |obj, ctx, p, _| {
            fire_fn(obj, ctx, p)
        })
        .await
    }

    /// `guard` is owned by the blocking closure: it drops when the native
    /// callable returns or unwinds, not when the dispatch wait times out
    /// (a timed-out native call is detached, not preempted). Paths that do
    /// not dispatch drop it on return. `scoped` is `Some` only for
    /// `fire_on_idle_scoped`: an object that declares the scoped-idle capability is then
    /// bound (object, generation, epoch) before queueing and run under a [`FiringScope`].
    async fn fire_payload_hook_guarded<G, F>(
        &self,
        scb: &SpiritControlBlock,
        hook_name: &'static str,
        payload: &[u8],
        guard: G,
        scoped: Option<&Arc<SpiritControlBlock>>,
        fire_fn: F,
    ) -> HookOutcome
    where
        G: Send + 'static,
        F: Fn(
                &Arc<dyn crate::scheduler::control_block::AnySpiritObj>,
                &mut KernelCtx,
                &[u8],
                std::time::Instant,
            ) + Send
            + Sync
            + 'static,
    {
        if !Self::hook_allowed(scb, hook_name) {
            return HookOutcome::SkippedManifest;
        }
        if FENCED_HOOKS.contains(&hook_name)
            && self
                .capability
                .as_ref()
                .is_some_and(|caps| caps.is_quarantined(scb.pid))
        {
            return HookOutcome::SkippedQuarantined;
        }

        let cap_seconds = self.hook_cap_seconds(scb, hook_name);
        let wall_start = crate::capability::cap_tokens::monotonic_now_ns();
        // The one absolute wall of this firing, captured before it is queued. The async
        // dispatch wait runs on Tokio's clock (so a paused/advanced test clock moves it
        // consistently with the warning timer); the real monotonic twin, captured at the
        // same moment, is handed only to the host callbacks of the kernel-triggered
        // `on_idle` / `on_schedule` firings so the owning spawned session ends its export
        // at the same computed wall, never at a relative cap recomputed after queuing.
        let cap = Duration::from_secs(cap_seconds);
        let async_deadline = tokio::time::Instant::now() + cap;
        let real_deadline = std::time::Instant::now() + cap;

        // The scoped-idle binding: one runtime snapshot (object + generation) and a stable
        // epoch, taken before queueing. The closure runs this object, never the cell's later one.
        let bound = match scoped.filter(|_| hook_name == "on_idle") {
            Some(arc) => {
                let (snapshot, generation) = arc.runtime_snapshot_with_generation();
                if snapshot.spirit_obj.scoped_idle().is_some() {
                    let Ok(epoch) = arc.stable_epoch() else {
                        return HookOutcome::SkippedStale;
                    };
                    let scope = FiringScope::new(arc, generation, epoch, real_deadline);
                    Some((snapshot.spirit_obj, scope))
                } else {
                    None
                }
            }
            None => None,
        };
        let scope = bound.as_ref().map(|(_, scope)| Arc::clone(scope));
        // A dropped dispatch future (the `--once` root) cancels the scope.
        let mut cancel_on_drop = CancelOnDrop(scope.clone());

        let runtime = scb.runtime_cell();
        let payload = payload.to_vec(); // clone for 'static closure

        let spirit_pid = scb.pid;
        let spirits = self.spirits.clone();
        let hook_future = tokio::time::timeout_at(
            async_deadline,
            tokio::task::spawn_blocking(move || {
                // Held until the hook returns or unwinds.
                let _guard = guard;
                // A scoped body starts only while its scope is live; `false` = refused.
                if bound.as_ref().is_some_and(|(_, scope)| !scope.is_live()) {
                    return false;
                }
                let mut ctx = maos_spirit_abi::ctx::Ctx::for_rust_inproc_hook(
                    maos_spirit_abi::ctx::CapabilityHandle(0),
                    maos_spirit_abi::ctx::MailboxHandle(0),
                );
                let mut kernel_ctx = KernelCtx::new(&mut ctx).with_spirit_pid(spirit_pid);
                if let Some(s) = &spirits {
                    kernel_ctx = kernel_ctx.with_spirits(Arc::clone(s));
                }
                match &bound {
                    Some((obj, scope)) => {
                        if let Some(idle) = obj.scoped_idle() {
                            idle.run_idle(&mut kernel_ctx, scope);
                        }
                    }
                    None => {
                        let spirit_obj = runtime.read().spirit_obj.clone();
                        fire_fn(&spirit_obj, &mut kernel_ctx, &payload, real_deadline);
                    }
                }
                true
            }),
        );

        // Preserve the 80% boundary below one second: whole-second rounding
        // would turn a one-second cap into a 100%-time warning.
        let warn_sleep = tokio::time::sleep(Duration::from_millis(cap_seconds.saturating_mul(800)));
        tokio::pin!(hook_future);
        tokio::pin!(warn_sleep);

        let mut warned = false;

        let result = tokio::select! {
            biased;
            result = &mut hook_future => {
                result
            }
            _ = &mut warn_sleep => {
                warned = true;
                self.emit_budget_frame(
                    scb,
                    hook_name,
                    crate::capability::cap_tokens::monotonic_now_ns() - wall_start,
                    cap_seconds,
                    FrameKind::BudgetWarning,
                )
                .await;
                // Continue waiting for the hook future to complete or time out.
                hook_future.await
            }
        };

        let wall_ns = crate::capability::cap_tokens::monotonic_now_ns() - wall_start;

        // Record iac_rt_duration_us metric.
        let outcome_label = match &result {
            Ok(Ok(_)) => "ok",
            Ok(Err(_)) => "err",
            Err(_) => "timeout",
        };
        self.metrics.record_iac_rt(
            crate::telemetry::iac_rt::Service::SpiritScheduler,
            match outcome_label {
                "ok" => crate::telemetry::iac_rt::Outcome::Ok,
                "err" => crate::telemetry::iac_rt::Outcome::Err,
                _ => crate::telemetry::iac_rt::Outcome::Timeout,
            },
            wall_ns / 1000,
        );

        // A hook the session ended at its own wall (the spawned session kills its export at
        // the same computed deadline) can have its join result ready before the dispatcher's
        // `timeout_at` is polled; such a firing exceeded its budget however it ended.
        let over_wall =
            matches!(result, Ok(Err(_))) && tokio::time::Instant::now() >= async_deadline;
        // A scoped body that returned after its wall or its cancel did not finish in budget.
        let scoped_over = matches!(result, Ok(Ok(true)))
            && scope
                .as_ref()
                .is_some_and(|s| s.is_cancelled() || std::time::Instant::now() >= s.deadline());

        let outcome = match result {
            Ok(Ok(false)) => HookOutcome::SkippedStale,
            Ok(Ok(true)) if !scoped_over => {
                if warned {
                    HookOutcome::BudgetWarning80 {
                        wall_ns,
                        cap_seconds,
                        fired: true,
                    }
                } else {
                    HookOutcome::Fired { wall_ns }
                }
            }
            Ok(Err(join_err)) if !over_wall => {
                let msg = if let Ok(panic_msg) = join_err.try_into_panic() {
                    if let Some(s) = panic_msg.downcast_ref::<String>() {
                        s.clone()
                    } else if let Some(s) = panic_msg.downcast_ref::<&str>() {
                        s.to_string()
                    } else {
                        "unknown panic payload".into()
                    }
                } else {
                    "spawn_blocking cancelled".into()
                };
                HookOutcome::Panicked {
                    panic_payload_preview: msg,
                }
            }
            _ => {
                // The wall passed: cancel the scope (an atomic store) before anything else; the
                // dispatcher never waits on a gate holder or any Butler lock.
                if let Some(scope) = &scope {
                    scope.cancel();
                }
                if !warned {
                    // Emit BudgetWarning if we haven't already.
                    self.emit_budget_frame(
                        scb,
                        hook_name,
                        wall_ns,
                        cap_seconds,
                        FrameKind::BudgetWarning,
                    )
                    .await;
                }
                self.emit_budget_frame(
                    scb,
                    hook_name,
                    wall_ns,
                    cap_seconds,
                    FrameKind::BudgetExceeded,
                )
                .await;
                HookOutcome::BudgetExceeded {
                    wall_ns,
                    cap_seconds,
                }
            }
        };
        // Completed normally: the drop guard must not cancel a scope whose body already returned.
        cancel_on_drop.0 = None;
        outcome
    }
}

/// Cancels its scope when dropped while still armed: the dispatch future was dropped before
/// it completed (the `--once` root, a task abort). An atomic store; never blocks.
struct CancelOnDrop(Option<Arc<FiringScope>>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if let Some(scope) = &self.0 {
            scope.cancel();
        }
    }
}
