#![forbid(unsafe_code)]

//! v0.3-β Mailbox — per-Spirit bounded channel routing.
//!
//! Replaces the v0.1-β `mailbox_stub.rs` placeholder for production use.
//! The stub stays in-tree (referenced by Story 6.1 scaffolding), but the
//! production path calls `Mailbox::deliver`.
//!
//! Architecture §7.1.1 + §7.1.2 + Invariant I2 (log-before-deliver) are
//! enforced as a single pipeline: the adapter's `deliver_typed` performs
//! the Transparency Log write, then `Mailbox::deliver` routes to the
//! per-Spirit MPSC or broadcast sender.
//!
//! # I9 status
//!
//! The `DashMap<(String, FrameKind), mpsc::Sender<IacFrame>>` is transient
//! per-process state, not persistent — no I9 exemption needed.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use dashmap::DashMap;
use tokio::sync::{broadcast, mpsc, oneshot};

use maos_domain::frame::{
    ConsentRupturePayload, FrameAddress, FramePayload, IacFrame, RuptureReason, RuptureRejection,
    TaskCompletePayload,
};
use maos_domain::iac_bus_types::IacBusError;
use maos_domain::invariants::i1::TokenId;
use maos_domain::invariants::i2::LogBeforeDeliver;
use maos_domain::invariants::i3::FrameOrigin;
use maos_domain::ports::a2a::A2ARouter; // Story 6.3
use maos_domain::ports::IacBusPort;
use maos_spirit_abi::identity::{FrameKind, SpiritId};

use super::channels::{channel_class_for, ChannelClass};
use super::metrics::IacRtMetrics;
use super::transparency_log::{FrameRecipient, RecipientResolver, TransparencyLogAdapter};

/// Story 6.5 — trait abstraction for updating Spirit activity timestamps
/// without coupling the mailbox to kernel-core's `SpiritControlBlock`.
pub trait SpiritActivityTracker: Send + Sync {
    /// Update the last inbound frame timestamp for the given spirit.
    fn update_last_inbound_frame(&self, spirit_id: &str, timestamp_ns: u64);
    /// Update the last progress IAC timestamp for the given spirit
    /// (Story 5.3 — sender's last_progress_iac_ns for spirit-origin frames).
    fn update_last_progress_iac(&self, spirit_id: &str, timestamp_ns: u64);
}

/// Story 6.4 / ADR-034 binding-v0.9 — per-recipient consent gate hook.
///
/// Returns `Err(RuptureReason)` to reject a recipient (its slice quarantined);
/// returns `Ok(())` to accept. Default implementation is "accept all" so
/// existing flows are unchanged. Tests + production wiring install custom
/// gates via `Mailbox::with_consent_gate`.
pub trait ConsentGate: Send + Sync {
    fn evaluate(&self, frame: &IacFrame, recipient: &FrameAddress) -> Result<(), RuptureReason>;
}

/// Kernel-internal sender identity for ConsentRupture emission. Reserved
/// so that a recipient's "ConsentRupture from kernel" frame is exempt from
/// the per-recipient consent check (recursion floor).
pub const KERNEL_SENDER_SPIRIT_ID: &str = "__kernel";

/// Generate a 16-byte correlation ID suitable for in-memory frame
/// correlation. Uses monotonic time + thread-local counter + PID to
/// avoid collisions on rapid consecutive calls (Story 6.4 review fix).
/// Not cryptographically random; the kernel never persists these
/// beyond a session.
fn generate_correlation_id() -> [u8; 16] {
    use std::cell::Cell;
    thread_local! {
        static COUNTER: Cell<u64> = const { Cell::new(0) };
    }
    let now_ns = maos_capability::cap_tokens::monotonic_now_ns();
    let pid = std::process::id() as u64;
    let seq = COUNTER.with(|c| {
        let n = c.get().wrapping_add(1);
        c.set(n);
        n
    });
    let mut out = [0u8; 16];
    out[..8].copy_from_slice(&now_ns.to_le_bytes());
    out[8..12].copy_from_slice(&(pid as u32).to_le_bytes());
    out[12..].copy_from_slice(&(seq as u32).to_le_bytes());
    out
}

/// Generate a ULID-like 16-byte identifier for ConsentRupture frames.
/// 48 bits = timestamp (ms since Unix epoch), 80 bits = counter+pid entropy.
/// Lexicographically sortable by time; sufficient for correlation.
fn generate_rupture_id() -> [u8; 16] {
    use std::cell::Cell;
    thread_local! {
        static COUNTER: Cell<u64> = const { Cell::new(0) };
    }
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let pid = std::process::id() as u64;
    let seq = COUNTER.with(|c| {
        let n = c.get().wrapping_add(1);
        c.set(n);
        n
    });
    let mut out = [0u8; 16];
    // 48 bits timestamp (truncated to fit)
    out[..6].copy_from_slice(&(now_ms & 0xFFFFFFFFFFFF).to_be_bytes()[2..]);
    // 80 bits of counter + pid
    out[6..14].copy_from_slice(&pid.to_be_bytes());
    out[14..].copy_from_slice(&(seq as u16).to_be_bytes());
    out
}

/// Story 17-8 AC2.4 — one prepared delivery, computed ONCE before the journal
/// write: the consent-gate verdict per address and the resolved local recipient
/// incarnations (one resolver read). The routed writer persists `recipients`;
/// the mailbox consumes the verdicts instead of evaluating the gate again.
#[derive(Debug, Clone, Default)]
pub struct PreparedDelivery {
    accepted: smallvec::SmallVec<[FrameAddress; 1]>,
    rejected: Vec<RuptureRejection>,
    recipients: Vec<FrameRecipient>,
    rejected_pids: Vec<u32>,
}

impl PreparedDelivery {
    /// Accepted local addressees that resolved to an admitted incarnation,
    /// deduped by pid; each keeps the first non-`None` role in address order.
    pub fn recipients(&self) -> &[FrameRecipient] {
        &self.recipients
    }

    /// Whether this one prepared consent decision accepted exactly `addr` and
    /// nothing else (no rejection). The accepted list, not the resolved
    /// incarnations, is the authority: an unloaded addressee is still accepted.
    pub fn accepts_sole_destination(&self, addr: &FrameAddress) -> bool {
        self.rejected.is_empty() && matches!(self.accepted.as_slice(), [only] if only == addr)
    }
}

/// The one local destination the scoped shell reply route can address.
///
/// `@maos-shell` is a host-only pseudo-address, not a SpiritId: it carries an
/// `@` and so can never satisfy the `[class].name` lowercase/digit/hyphen
/// grammar of a real Spirit. It rides the existing guest ABI as an ordinary
/// SpiritId string. It is never a registered mailbox: [`Mailbox::register_spirit`]
/// refuses it, and an ordinary (non-route) send to it is refused as
/// `UnknownSpirit` before any journal write. A real Spirit named `operator`
/// is an ordinary Spirit with ordinary routing and is unaffected.
pub const SHELL_REPLY_DESTINATION: &str = "@maos-shell";

/// Whether `spirit_id` is the host-only shell reply pseudo-address.
pub(super) fn is_shell_reply_destination(spirit_id: &str) -> bool {
    spirit_id == SHELL_REPLY_DESTINATION
}

/// Why a scoped shell reply was refused before it touched the journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellReplyRefusal {
    /// The route was already used (or is being used by another delivery).
    Spent,
    /// The route's deadline has passed.
    Expired,
    /// The shell turn that owns the receiver has closed it.
    Closed,
    /// The claimed correlation is not the one this route was armed with.
    CorrelationMismatch,
    /// The frame is not a `TaskComplete` with the matching payload variant.
    PayloadMismatch,
    /// The frame is not addressed to exactly one local, role-less `@maos-shell`.
    DestinationMismatch,
    /// The frame sender or runtime PID is not the one the route was armed for.
    SenderMismatch,
    /// The reply is not a Spirit-originated (`SpiritAuto`) frame.
    OriginMismatch,
    /// No real (non-zero) mediating `iac.send` token was supplied.
    TokenMissing,
}

/// Failure of [`super::IacBusAdapter::deliver_shell_reply`].
#[derive(Debug)]
pub enum ShellReplyError {
    /// Refused by the route's own binding; nothing was logged or delivered.
    Refused(ShellReplyRefusal),
    /// Refused or failed by the ordinary typed delivery pipeline.
    Bus(IacBusError),
}

enum RouteState {
    Armed(oneshot::Sender<TaskCompletePayload>),
    Spent,
}

/// Ephemeral, private, one-shot capability owned by the active shell turn.
///
/// Not registered in the mailbox map (the pseudo-address cannot be registered
/// at all), so no mailbox exists for it, no Spirit is ever a recipient, and a
/// real Spirit named `operator` is never shadowed. At most
/// one accepted, journaled `TaskComplete` ever reaches the paired
/// [`ShellReplyReceiver`]; every attempt that reaches the journal spends it.
pub struct ShellReplyRoute {
    label: ReplyLabel,
    correlation: [u8; 16],
    sender: maos_spirit_abi::identity::SpiritId,
    sender_pid: u32,
    deadline: Instant,
    state: Mutex<RouteState>,
}

impl std::fmt::Debug for ShellReplyRoute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShellReplyRoute")
            .field("sender", &self.sender)
            .field("sender_pid", &self.sender_pid)
            .finish_non_exhaustive()
    }
}

/// Receiving half of a [`ShellReplyRoute`], held by the shell turn.
#[derive(Debug)]
pub struct ShellReplyReceiver {
    rx: oneshot::Receiver<TaskCompletePayload>,
}

/// Arm one reply route for an active shell turn. `correlation`, `sender`
/// (admitted Spirit) and `sender_pid` come from the trusted host, never from
/// frame claims; the route expires at `deadline`.
pub fn shell_reply_route(
    correlation: [u8; 16],
    sender: maos_spirit_abi::identity::SpiritId,
    sender_pid: u32,
    deadline: Instant,
) -> (ShellReplyRoute, ShellReplyReceiver) {
    labelled_reply_route(ReplyLabel::Shell, correlation, sender, sender_pid, deadline)
}

/// Story 43.8 (K34) — whether the reply route of attempt `current` refuses a late wire reply of attempt `stale`.
/// Only the graded crash harness asks.
#[cfg(feature = "crash-points")]
pub fn late_reply_is_refused(current: [u8; 16], stale: [u8; 16]) -> bool {
    let sender = maos_spirit_abi::identity::SpiritId::from("late-reply-probe");
    let (route, _answer) = labelled_reply_route(
        ReplyLabel::Task,
        current,
        sender.clone(),
        0,
        Instant::now() + std::time::Duration::from_secs(60),
    );
    let address = |spirit_id| FrameAddress {
        spirit_id,
        host_id: None,
        role: None,
    };
    let reply = IacFrame {
        frame_id: stale,
        timestamp_ns: 0,
        logical_clock: 0,
        from: address(sender),
        to: smallvec::smallvec![address(SHELL_REPLY_DESTINATION.into())],
        kind: FrameKind::TaskComplete,
        intent: maos_domain::invariants::i1::IntentClass::Standard,
        payload: FramePayload::TaskComplete(TaskCompletePayload {
            result: "late".to_owned(),
        }),
        auto_marker: maos_domain::invariants::i3::FrameOrigin::SpiritAuto,
        consent_envelope: None,
        intent_lineage: maos_domain::invariants::i13::IntentLineage::new(vec![]),
    };
    matches!(
        route.validate(&reply, 0, None, stale),
        Err(ShellReplyRefusal::CorrelationMismatch)
    )
}

/// [`shell_reply_route`] for a caller that labels its reply rows (Story 22-4).
pub fn labelled_reply_route(
    label: ReplyLabel,
    correlation: [u8; 16],
    sender: maos_spirit_abi::identity::SpiritId,
    sender_pid: u32,
    deadline: Instant,
) -> (ShellReplyRoute, ShellReplyReceiver) {
    let (tx, rx) = oneshot::channel();
    (
        ShellReplyRoute {
            label,
            correlation,
            sender,
            sender_pid,
            deadline,
            state: Mutex::new(RouteState::Armed(tx)),
        },
        ShellReplyReceiver { rx },
    )
}

impl ShellReplyReceiver {
    /// Take the accepted, journaled answer at most once, without waiting.
    pub fn try_recv(&mut self) -> Option<TaskCompletePayload> {
        self.rx.try_recv().ok()
    }

    /// Retire the route: later or additional completions can no longer land.
    /// A reply already accepted stays readable through [`Self::try_recv`].
    pub fn close(&mut self) {
        self.rx.close();
    }
}

impl ShellReplyRoute {
    fn lock(&self) -> std::sync::MutexGuard<'_, RouteState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Non-consuming binding check, run before any journal write.
    pub(super) fn validate(
        &self,
        frame: &IacFrame,
        spirit_pid: u32,
        capability_token: Option<TokenId>,
        correlation: [u8; 16],
    ) -> Result<(), ShellReplyRefusal> {
        match &*self.lock() {
            RouteState::Spent => return Err(ShellReplyRefusal::Spent),
            RouteState::Armed(tx) if tx.is_closed() => return Err(ShellReplyRefusal::Closed),
            RouteState::Armed(_) => {}
        }
        if Instant::now() >= self.deadline {
            return Err(ShellReplyRefusal::Expired);
        }
        if correlation != self.correlation {
            return Err(ShellReplyRefusal::CorrelationMismatch);
        }
        if frame.kind != FrameKind::TaskComplete
            || !matches!(&frame.payload, FramePayload::TaskComplete(_))
        {
            return Err(ShellReplyRefusal::PayloadMismatch);
        }
        let one_shell_destination = frame.to.len() == 1
            && frame.to.iter().all(|a| {
                is_shell_reply_destination(a.spirit_id.as_str())
                    && a.host_id.is_none()
                    && a.role.is_none()
            });
        if !one_shell_destination {
            return Err(ShellReplyRefusal::DestinationMismatch);
        }
        if spirit_pid == 0
            || spirit_pid != self.sender_pid
            || frame.from.spirit_id != self.sender
            || frame.from.host_id.is_some()
            || frame.from.role.is_some()
        {
            return Err(ShellReplyRefusal::SenderMismatch);
        }
        if frame.auto_marker != FrameOrigin::SpiritAuto {
            return Err(ShellReplyRefusal::OriginMismatch);
        }
        match capability_token {
            Some(token) if token != TokenId::ZERO => Ok(()),
            _ => Err(ShellReplyRefusal::TokenMissing),
        }
    }

    /// Spend the route for one delivery attempt; called once the frame has
    /// passed every policy check and is about to be journaled.
    pub(super) fn reserve(&self) -> Result<ShellReplyDelivery, ShellReplyRefusal> {
        let mut state = self.lock();
        match std::mem::replace(&mut *state, RouteState::Spent) {
            RouteState::Spent => Err(ShellReplyRefusal::Spent),
            RouteState::Armed(tx) if tx.is_closed() => Err(ShellReplyRefusal::Closed),
            RouteState::Armed(_) if Instant::now() >= self.deadline => {
                Err(ShellReplyRefusal::Expired)
            }
            RouteState::Armed(tx) => Ok(ShellReplyDelivery {
                tx,
                deadline: self.deadline,
            }),
        }
    }

    /// Durable correlation recorded on the journaled reply row (and on any
    /// retract of it). It is derived only from the host-armed route, never from
    /// guest data, and is written only by the scoped reply path, so it tells the
    /// shell-only row apart from a frame to a real Spirit named `operator`.
    pub(super) fn label(&self) -> ReplyLabel {
        self.label
    }

    pub(super) fn journal_correlation(&self) -> String {
        reply_correlation(self.label, self.correlation)
    }
}

/// Story 22-4 (D-22-4-04 A) — which host-owned caller armed a scoped reply route. The guest
/// sees the same `@maos-shell` reply shape either way; only the durable correlation differs,
/// so the audit trail tells a door task from a shell turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyLabel {
    /// The interactive shell: `maos.shell-reply/<hex>`.
    Shell,
    /// The operator door's directed task: `maos.task-reply/<hex>`.
    Task,
}

/// Journal `correlation_id` prefix of a scoped shell reply row.
const SHELL_REPLY_CORRELATION_PREFIX: &str = "maos.shell-reply/";
/// Journal `correlation_id` prefix of a scoped directed-task reply row.
const TASK_REPLY_CORRELATION_PREFIX: &str = "maos.task-reply/";

/// The durable correlation of the reply row of the route armed with `correlation` (the
/// host-minted frame id of the request) under `label`.
pub fn reply_correlation(label: ReplyLabel, correlation: [u8; 16]) -> String {
    use std::fmt::Write as _;
    let prefix = match label {
        ReplyLabel::Shell => SHELL_REPLY_CORRELATION_PREFIX,
        ReplyLabel::Task => TASK_REPLY_CORRELATION_PREFIX,
    };
    let mut out = String::with_capacity(prefix.len() + 32);
    out.push_str(prefix);
    for byte in correlation {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Whether a journaled row's `correlation_id` marks a scoped reply (shell or task).
pub(super) fn is_shell_reply_correlation(correlation_id: Option<&str>) -> bool {
    correlation_id.is_some_and(|c| {
        c.starts_with(SHELL_REPLY_CORRELATION_PREFIX)
            || c.starts_with(TASK_REPLY_CORRELATION_PREFIX)
    })
}

/// A spent route's sender, carried through the shared delivery pipeline.
pub(super) struct ShellReplyDelivery {
    tx: oneshot::Sender<TaskCompletePayload>,
    deadline: Instant,
}

impl ShellReplyDelivery {
    /// Publish to the private receiver, re-checking the route wall (deadline
    /// and receiver still open) after the asynchronous journal write. The
    /// result is moved out of the already journaled frame, not copied.
    fn publish(self, frame: IacFrame) -> Result<(), ()> {
        if Instant::now() >= self.deadline || self.tx.is_closed() {
            return Err(());
        }
        let FramePayload::TaskComplete(answer) = frame.payload else {
            return Err(());
        };
        self.tx.send(answer).map_err(|_| ())
    }
}

impl PreparedDelivery {
    /// The reply destination is a host-only pseudo-address, not an admitted
    /// incarnation: journal no recipient PID (even for a real Spirit whose
    /// name merely resembles it, e.g. `operator`).
    pub(super) fn without_recipients(mut self) -> Self {
        self.recipients.clear();
        self.rejected_pids.clear();
        self
    }
}

/// Per-Host Mailbox — the same-Host IAC router.
#[maos_attrs::i9_exempt(
    reason = "per-Spirit mailbox router; DashMap holds transient per-process mpsc senders, not persistent state"
)]
pub struct Mailbox {
    mpsc_senders: DashMap<(String, FrameKind), mpsc::Sender<IacFrame>>,
    broadcast_sender: broadcast::Sender<IacFrame>,
    metrics: Arc<IacRtMetrics>,
    scbs: Mutex<Option<Arc<dyn SpiritActivityTracker>>>,
    /// Story 6.3 — A2A router installed at composition root. Unset means no
    /// peer is configured; cross-host frames fire `CrossHostNotConfigured`.
    ///
    /// j1-crosshost-1a AC2.1 — `OnceLock`, not `Option`, so the router can be
    /// installed on an already-`Arc`'d mailbox (`&self`, see
    /// [`Mailbox::install_a2a_router`]) AND so it is **set-once**: nothing can
    /// swap the cross-host router after boot. Set-once is the security property;
    /// the `&self` ergonomics are the side effect.
    a2a_router: std::sync::OnceLock<Arc<dyn A2ARouter>>,
    /// Story 6.4 — per-recipient consent gate (Phase 1.5). `OnceLock` allows
    /// post-construction injection from the composition root since the gate
    /// may need types built later in the wiring sequence.
    consent_gate: std::sync::OnceLock<Arc<dyn ConsentGate>>,
    /// Story 6.4 — TL adapter for the quarantine row written BEFORE the
    /// ConsentRupture frame is emitted (I2 log-before-deliver). `OnceLock`
    /// for the same post-construction injection reason.
    transparency_log: std::sync::OnceLock<Arc<TransparencyLogAdapter>>,
}

impl std::fmt::Debug for Mailbox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mailbox")
            .field("mpsc_senders", &self.mpsc_senders)
            .field("broadcast_sender", &self.broadcast_sender)
            .field("metrics", &self.metrics)
            .field(
                "tracker_present",
                &self.scbs.lock().map(|g| g.is_some()).unwrap_or(false),
            )
            .field("a2a_router_present", &self.a2a_router.get().is_some())
            .field("consent_gate_present", &self.consent_gate.get().is_some())
            .field(
                "transparency_log_present",
                &self.transparency_log.get().is_some(),
            )
            .finish()
    }
}

impl Mailbox {
    pub fn new(metrics: Arc<IacRtMetrics>) -> Self {
        let (broadcast_sender, _) = broadcast::channel(256);
        Self {
            mpsc_senders: DashMap::new(),
            broadcast_sender,
            metrics,
            scbs: Mutex::new(None),
            a2a_router: std::sync::OnceLock::new(),
            consent_gate: std::sync::OnceLock::new(),
            transparency_log: std::sync::OnceLock::new(),
        }
    }

    pub fn new_with_tracker(
        metrics: Arc<IacRtMetrics>,
        tracker: Arc<dyn SpiritActivityTracker>,
    ) -> Self {
        let (broadcast_sender, _) = broadcast::channel(256);
        Self {
            mpsc_senders: DashMap::new(),
            broadcast_sender,
            metrics,
            scbs: Mutex::new(Some(tracker)),
            a2a_router: std::sync::OnceLock::new(),
            consent_gate: std::sync::OnceLock::new(),
            transparency_log: std::sync::OnceLock::new(),
        }
    }

    /// Story 6.3 — install the A2A router at composition root. Returns
    /// `self` to allow chained builders. Retained for the pre-`Arc` builder
    /// callers; the production composition root uses
    /// [`Mailbox::install_a2a_router`] because it wires the mailbox behind an
    /// `Arc` before the router exists.
    pub fn with_a2a_router(self, router: Arc<dyn A2ARouter>) -> Self {
        let _ = self.a2a_router.set(router);
        self
    }

    /// Story 6.4 — install the consent gate for Phase 1.5 per-recipient
    /// evaluation. By default no gate is installed and all recipients accept
    /// (existing behavior preserved).
    pub fn with_consent_gate(self, gate: Arc<dyn ConsentGate>) -> Self {
        let _ = self.consent_gate.set(gate);
        self
    }

    /// Story 6.4 — install the Transparency Log adapter so the Phase 1.5
    /// quarantine row can be written before the ConsentRupture frame is
    /// emitted. When unset, the quarantine row write is skipped (I2 still
    /// honored because the existing TL write in `IacBusAdapter::deliver_typed`
    /// already wrote the original frame's row).
    pub fn with_transparency_log(self, tl: Arc<TransparencyLogAdapter>) -> Self {
        let _ = self.transparency_log.set(tl);
        self
    }

    /// Story 6.4 — post-construction installer for the consent gate. Returns
    /// `Ok(())` if the gate was set for the first time, `Err` if already set.
    pub fn install_consent_gate(&self, gate: Arc<dyn ConsentGate>) -> Result<(), ()> {
        self.consent_gate.set(gate).map_err(|_| ())
    }

    /// Story 6.4 — post-construction installer for the transparency log
    /// adapter. Returns `Ok(())` if set for the first time, `Err` if already set.
    pub fn install_transparency_log(&self, tl: Arc<TransparencyLogAdapter>) -> Result<(), ()> {
        self.transparency_log.set(tl).map_err(|_| ())
    }

    /// j1-crosshost-1a AC2.1 — post-construction installer for the A2A router,
    /// mirroring [`Mailbox::install_consent_gate`] /
    /// [`Mailbox::install_transparency_log`]. Returns `Ok(())` if set for the
    /// first time, `Err` if already set.
    ///
    /// Required because the production composition root wraps the mailbox in an
    /// `Arc` before the router's peer configs and TOFU store exist, so
    /// [`Mailbox::with_a2a_router`] (which consumes `self`) can never be reached
    /// there. The set-once refusal is a security property, not an ergonomic: a
    /// cross-host router cannot be swapped after boot.
    pub fn install_a2a_router(&self, router: Arc<dyn A2ARouter>) -> Result<(), ()> {
        self.a2a_router.set(router).map_err(|_| ())
    }

    /// Whether a cross-host transport is installed (set-once, so stable once true).
    pub(crate) fn a2a_router_installed(&self) -> bool {
        self.a2a_router.get().is_some()
    }

    /// Register a Spirit mailbox. The host-only `@maos-shell` pseudo-address is
    /// refused with `IacBusError::AlreadyRegistered` (it is permanently
    /// occupied by the scoped shell reply route) and creates no sender.
    pub fn register_spirit(&self, spirit_id: &str) -> Result<SpiritMailboxHandle, IacBusError> {
        if is_shell_reply_destination(spirit_id) {
            return Err(IacBusError::AlreadyRegistered(spirit_id.to_string()));
        }
        // Guard against double-registration (F14)
        if self
            .mpsc_senders
            .contains_key(&(spirit_id.to_string(), FrameKind::TaskAssign))
        {
            return Err(IacBusError::AlreadyRegistered(spirit_id.to_string()));
        }
        let mut receivers = Vec::with_capacity(11);
        let kinds: &[FrameKind] = &[
            FrameKind::TaskAssign,
            FrameKind::TaskComplete,
            FrameKind::DecisionDispatch,
            FrameKind::EpistemicHalt,
            FrameKind::ConsentRequest,
            FrameKind::Retract,
            // Story 5.1 — per-invocation lifecycle budget frames are direct
            // MPSC-32 deliveries, never broadcast telemetry.
            FrameKind::BudgetWarning,
            FrameKind::BudgetExceeded,
            // Story 6.4 — ConsentRupture + RateLimited delivered to sender
            // via 1:1 mpsc with capacity 32 (§7.1.1 cardinality).
            FrameKind::ConsentRupture,
            FrameKind::RateLimited,
            // Both context kinds share one ordered MPSC-32 stream.
            FrameKind::ContextPressure,
        ];
        for &kind in kinds {
            let (class, capacity) =
                channel_class_for(kind).expect("IAC frame kind must be routable");
            assert_eq!(class, ChannelClass::Mpsc, "all 1:1 kinds must use mpsc");
            let (tx, rx) = mpsc::channel(capacity);
            if kind == FrameKind::ContextPressure {
                self.mpsc_senders
                    .insert((spirit_id.to_string(), FrameKind::ContextLimit), tx.clone());
            }
            self.mpsc_senders.insert((spirit_id.to_string(), kind), tx);
            receivers.push((kind, rx));
        }
        Ok(SpiritMailboxHandle {
            spirit_id: spirit_id.to_string(),
            receivers,
            metrics: Arc::clone(&self.metrics),
        })
    }

    /// Remove a recipient so the same Spirit id can be registered again.
    /// Deliveries that reach it afterwards fail with `IacBusError::UnknownSpirit`.
    pub fn unregister_spirit(&self, spirit_id: &str) {
        self.mpsc_senders
            .retain(|(id, _), _| id.as_str() != spirit_id);
    }

    /// Story 17-8 AC2.4 — prepare a routed frame's delivery once: gate verdicts
    /// (telemetry, kernel-sent and depth ≥ 2 frames are exempt, as in delivery)
    /// and recipients resolved under one `resolver` read. Only a local
    /// (`host_id = None`) address the gate accepted can become a recipient;
    /// `role` never confers anything. No resolver ⇒ no recipients (fail-closed).
    pub fn prepare(
        &self,
        frame: &IacFrame,
        resolver: Option<&dyn RecipientResolver>,
    ) -> PreparedDelivery {
        self.prepare_at(frame, 0, resolver)
    }

    fn prepare_at(
        &self,
        frame: &IacFrame,
        rupture_depth: u8,
        resolver: Option<&dyn RecipientResolver>,
    ) -> PreparedDelivery {
        // Phase 1.5 — Story 6.4 / ADR-034 binding-v0.9: per-recipient consent
        // gate. The kernel-internal sender (KERNEL_SENDER_SPIRIT_ID) is exempt
        // so ConsentRupture/RateLimited frames the kernel emits don't enter
        // the gate (recursion floor). The gate is also bypassed at
        // `rupture_depth ≥ 2` to prevent rupture-on-rupture cycles per
        // Story 6.4 AC3 test 3.8. Telemetry is broadcast and never gated. Story 21-7: a
        // kernel-minted Retract goes only to recorded recipients, so a policy change between
        // send and retract can never silence it.
        let is_kernel_sender = frame.from.spirit_id.as_str() == KERNEL_SENDER_SPIRIT_ID;
        let kernel_retract =
            frame.kind == FrameKind::Retract && frame.auto_marker == FrameOrigin::Kernel;
        let gate_enabled = frame.kind != FrameKind::TelemetryEvent
            && !is_kernel_sender
            && !kernel_retract
            && rupture_depth < 2;
        let mut prepared = PreparedDelivery::default();
        match (self.consent_gate.get(), gate_enabled) {
            (Some(gate), true) => {
                for addr in frame.to.iter() {
                    match gate.evaluate(frame, addr) {
                        Ok(()) => prepared.accepted.push(addr.clone()),
                        Err(reason) => prepared.rejected.push(RuptureRejection {
                            address: addr.clone(),
                            reason,
                        }),
                    }
                }
            }
            _ => prepared.accepted = frame.to.iter().cloned().collect(),
        }
        // Story 21-7 — telemetry is broadcast and ungated, so it never creates directed
        // participant records: a gate-exempt frame cannot make an uncovered addressee a recipient.
        let resolver = resolver.filter(|_| frame.kind != FrameKind::TelemetryEvent);
        let Some(resolver) = resolver else {
            return prepared;
        };
        let accepted = prepared.accepted.iter().filter(|a| a.host_id.is_none());
        let rejected = prepared.rejected.iter().map(|r| &r.address);
        let rejected = rejected.filter(|a| a.host_id.is_none());
        let ids: Vec<&str> = accepted
            .clone()
            .chain(rejected)
            .map(|a| a.spirit_id.as_str())
            .collect();
        let pids = resolver.resolve(&ids);
        assert_eq!(pids.len(), ids.len(), "resolver: one Option per spirit id");
        let accepted_count = accepted.clone().count();
        for (addr, pid) in accepted.zip(&pids) {
            let Some(pid) = *pid else { continue };
            match prepared.recipients.iter_mut().find(|r| r.pid == pid) {
                Some(recorded) => recorded.role = recorded.role.or(addr.role),
                None => prepared.recipients.push(FrameRecipient {
                    pid,
                    spirit_id: addr.spirit_id.as_str().to_string(),
                    role: addr.role,
                }),
            }
        }
        for pid in pids[accepted_count..].iter().flatten() {
            if !prepared.rejected_pids.contains(pid) {
                prepared.rejected_pids.push(*pid);
            }
        }
        prepared
    }

    /// Deliver a frame through the per-Spirit MPSC or broadcast sender.
    ///
    /// The I2 log-before-deliver guarantee is satisfied by the caller
    /// (`IacBusAdapter::deliver_typed`) BEFORE calling this method. A
    /// standalone call prepares its delivery internally, exactly as before.
    pub async fn deliver(&self, frame: IacFrame) -> Result<LogBeforeDeliver<()>, IacBusError> {
        self.deliver_inner(frame, 0, None, None)
            .await
            .map_err(|error| error.into_send_stage().0)
    }

    /// Story 17-8 AC2.4 — deliver a frame whose delivery was prepared (and
    /// journaled) by the routed writer; the consent gate is not consulted again.
    pub async fn deliver_prepared(
        &self,
        frame: IacFrame,
        prepared: PreparedDelivery,
    ) -> Result<LogBeforeDeliver<()>, IacBusError> {
        self.deliver_prepared_staged(frame, prepared)
            .await
            .map_err(|error| error.into_send_stage().0)
    }

    /// As [`Self::deliver_prepared`], but a router refusal raised before any attempt that could
    /// have written keeps its `CrossHostNotTransmitted` send-stage marker, so the adapter can
    /// retract write-ahead dispatch evidence for a send that never happened.
    pub(super) async fn deliver_prepared_staged(
        &self,
        frame: IacFrame,
        prepared: PreparedDelivery,
    ) -> Result<LogBeforeDeliver<()>, IacBusError> {
        self.deliver_inner(frame, 0, Some(prepared), None).await
    }

    /// Scoped shell reply delivery: like [`Self::deliver_prepared`], but the
    /// single `@maos-shell` address is served by the spent route's private
    /// receiver instead of a registered mailbox.
    pub(super) async fn deliver_prepared_shell_reply(
        &self,
        frame: IacFrame,
        prepared: PreparedDelivery,
        reply: ShellReplyDelivery,
    ) -> Result<LogBeforeDeliver<()>, IacBusError> {
        self.deliver_inner(frame, 0, Some(prepared), Some(reply))
            .await
    }

    /// Recursive deliver entry point with rupture-depth tracking. ConsentRupture
    /// frames emitted to the sender re-enter `deliver_inner` with `depth+1`;
    /// the cycle breaks at depth ≥ 2 (per Story 6.4 AC3 test 3.8 — second-level
    /// rupture is logged as a Critical telemetry event and NOT re-emitted).
    fn deliver_inner<'a>(
        &'a self,
        frame: IacFrame,
        rupture_depth: u8,
        prepared: Option<PreparedDelivery>,
        mut reply: Option<ShellReplyDelivery>,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<LogBeforeDeliver<()>, IacBusError>> + Send + 'a,
        >,
    > {
        Box::pin(async move {
            let kind = frame.kind;

            if kind == FrameKind::TelemetryEvent {
                // F12: track broadcast telemetry in pending gauge
                self.metrics.inc_pending("broadcast", kind);
                // TODO: broadcast receiver drain does not call dec_pending —
                // pending gauge for "broadcast" is monotonic (append-only) until
                // a future story wires per-subscriber ACK tracking.
                let _ = self.broadcast_sender.send(frame);
                return Ok(LogBeforeDeliver::new(()));
            }

            let resolver = self
                .transparency_log
                .get()
                .and_then(|tl| tl.recipient_resolver());
            let PreparedDelivery {
                accepted: accepted_recipients,
                rejected: rejected_recipients,
                rejected_pids,
                recipients,
            } = prepared.unwrap_or_else(|| self.prepare_at(&frame, rupture_depth, resolver));

            if !rejected_recipients.is_empty() {
                // Quarantine TL row BEFORE rupture emission (I2 log-before-deliver).
                // Story 17-8 AC3.5: when the frame's envelope was granted by its
                // sender, the same transaction records the grant-scoped rupture
                // naming each rejected local recipient incarnation.
                if let Some(tl) = self.transparency_log.get() {
                    let payload = serde_json::json!({
                        "original_frame_id": frame.frame_id,
                        "quarantined_recipients": rejected_recipients
                            .iter()
                            .map(|r| r.address.spirit_id.as_str())
                            .collect::<Vec<_>>(),
                        "reasons": rejected_recipients
                            .iter()
                            .map(|r| match serde_json::to_value(&r.reason) {
                                Ok(v) => v,
                                Err(_) => serde_json::Value::String("serialization_error".into()),
                            })
                            .collect::<Vec<_>>(),
                        "ruptured_at_ns": maos_capability::cap_tokens::monotonic_now_ns(),
                    });
                    let grant = frame
                        .consent_envelope
                        .as_ref()
                        .filter(|envelope| envelope.granted_by(&frame.from))
                        .map(|envelope| (envelope, rejected_pids.as_slice()));
                    let _ = tl.insert_consent_rupture(
                        None,
                        frame.from.spirit_id.as_str(),
                        "",
                        "consent.rupture.quarantine",
                        payload.to_string().as_bytes(),
                        FrameOrigin::Kernel,
                        grant,
                    );
                }

                // Build the ConsentRupture payload and recursively emit to sender.
                let rupture_payload = ConsentRupturePayload {
                    rupture_id: generate_rupture_id(),
                    original_frame_id: frame.frame_id,
                    original_kind: frame.kind,
                    accepted: accepted_recipients.to_vec(),
                    rejected: rejected_recipients,
                    ruptured_at_ns: maos_capability::cap_tokens::monotonic_now_ns(),
                };
                let rupture_to: Vec<FrameAddress> = vec![frame.from.clone()];
                let rupture_frame = IacFrame {
                    frame_id: generate_correlation_id(),
                    timestamp_ns: maos_capability::cap_tokens::monotonic_now_ns(),
                    logical_clock: 0,
                    from: FrameAddress {
                        spirit_id: SpiritId::from(KERNEL_SENDER_SPIRIT_ID),
                        host_id: None,
                        role: None,
                    },
                    to: rupture_to.into(),
                    kind: FrameKind::ConsentRupture,
                    intent: frame.intent,
                    payload: FramePayload::ConsentRupture(rupture_payload),
                    auto_marker: FrameOrigin::Kernel,
                    consent_envelope: None,
                    // I13 — rupture inherits original lineage (derived emission).
                    intent_lineage: frame.intent_lineage.clone(),
                };

                if rupture_depth >= 2 {
                    // Cycle break — second-level rupture is logged but not emitted.
                    eprintln!(
                        "maos: WARN consent-rupture recursion depth={} exceeded; cycle broken",
                        rupture_depth + 1
                    );
                } else {
                    // Best-effort delivery of the rupture frame. The sender's
                    // mailbox may also have been torn down (depth-2 scenario);
                    // we tolerate that with the depth gate above.
                    if self.mpsc_senders.contains_key(&(
                        frame.from.spirit_id.as_str().to_string(),
                        FrameKind::ConsentRupture,
                    )) {
                        let _ = self
                            .deliver_inner(rupture_frame, rupture_depth + 1, None, None)
                            .await;
                    }
                }

                // If NO recipients accepted, the entire frame is quarantined.
                if accepted_recipients.is_empty() {
                    return Ok(LogBeforeDeliver::new(()));
                }
            }

            // Only an ACCEPTED destination must be a registered mailbox: a gate-rejected or
            // unloaded addressee never suppresses the quarantine row or the typed rupture above.
            // The shell reply pseudo-address is never an ordinary recipient: without a spent
            // route it is refused like an unregistered Spirit; with one, the private receiver
            // serves it and no mailbox is required.
            let unknown = accepted_recipients.iter().find(|a| {
                if a.host_id.is_some() || reply.is_some() {
                    return false;
                }
                let key = (a.spirit_id.as_str().to_string(), kind);
                is_shell_reply_destination(a.spirit_id.as_str())
                    || !self.mpsc_senders.contains_key(&key)
            });
            if let Some(unknown) = unknown {
                return Err(IacBusError::UnknownSpirit(
                    unknown.spirit_id.as_str().to_string(),
                ));
            }

            // Replace the frame's `to` slice with the accepted set so Phase 2/3
            // delivery only fires for accepted recipients.
            let mut frame = frame;
            frame.to = accepted_recipients.into_iter().collect();
            // Recompute cross_host_targets after consent gate pruning.
            let cross_host_targets: Vec<maos_spirit_abi::identity::HostId> =
                frame.to.iter().filter_map(|a| a.host_id.clone()).collect();

            // Phase 2: Deliver to same-host recipients FIRST (independent from
            // cross-host). Per D3: cross-host failures MUST NOT block same-host
            // delivery — these are separate concerns.
            let now_ns = maos_capability::cap_tokens::monotonic_now_ns();

            // Story 5.3 — update sender's last_progress_iac_ns for spirit-origin frames.
            if frame.auto_marker.is_spirit_origin() {
                // Lexical block scopes the std::sync::MutexGuard so the future
                // remains `Send` (the guard does NOT cross any await point).
                let scbs_handle = {
                    let guard = self
                        .scbs
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner());
                    guard.as_ref().map(Arc::clone)
                };
                if let Some(tracker) = scbs_handle {
                    let sender_spirit_id = frame.from.spirit_id.as_str();
                    tracker.update_last_progress_iac(sender_spirit_id, now_ns);
                }
            }

            // Scoped shell reply: the single validated local `@maos-shell`
            // address is served only by the private receiver, never a mailbox.
            // The frame is moved (no copy) once the route wall still holds.
            if let Some(delivery) = reply.take() {
                return delivery
                    .publish(frame)
                    .map(|()| LogBeforeDeliver::new(()))
                    .map_err(|()| {
                        IacBusError::ChannelClosed(SHELL_REPLY_DESTINATION.to_owned(), kind)
                    });
            }

            let mut same_host_err: Option<IacBusError> = None;
            for addr in &frame.to {
                // Story 6.3 — cross-host addresses are routed in Phase 3; skip
                // the same-host mailbox path for those.
                if addr.host_id.is_some() {
                    continue;
                }
                let spirit_id = addr.spirit_id.as_str().to_string();
                // Story 21-7 — the incarnation the journal recorded must still be the admitted
                // one at the enqueue: a reload since the verdict never reaches the replacement.
                let recorded = recipients.iter().find(|r| r.spirit_id == spirit_id);
                let sender = match self.mpsc_senders.get(&(spirit_id.clone(), kind)) {
                    Some(entry) => entry.value().clone(),
                    None => {
                        same_host_err.get_or_insert(IacBusError::UnknownSpirit(spirit_id));
                        continue;
                    }
                };
                // The channel is taken first, then the incarnation is rechecked: a replacement
                // registered after this lookup can never receive on the old incarnation's
                // channel. A kernel Retract with no recorded recipient has no incarnation to
                // notify, so it is never enqueued by name alone.
                if let Some(live) = resolver {
                    let admitted = match recorded {
                        Some(recorded) => {
                            live.resolve(&[spirit_id.as_str()])[0] == Some(recorded.pid)
                        }
                        None => kind != FrameKind::Retract,
                    };
                    if !admitted {
                        continue;
                    }
                }

                // Update last_inbound_frame_ns for the recipient via the activity
                // tracker trait. Mutex guard is scoped to this block so the future
                // remains `Send`.
                let tracker_handle = {
                    let guard = self
                        .scbs
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner());
                    guard.as_ref().map(Arc::clone)
                };
                if let Some(tracker) = tracker_handle {
                    tracker.update_last_inbound_frame(&spirit_id, now_ns);
                }

                match sender.send(frame.clone()).await {
                    Ok(()) => {
                        self.metrics.inc_pending(&spirit_id, kind);
                    }
                    Err(_) => {
                        // One closed recipient never strands the later ones (all eligible
                        // recipients are attempted; the first failure is reported after).
                        same_host_err.get_or_insert(if kind == FrameKind::EpistemicHalt {
                            IacBusError::HaltQueueOverflow(spirit_id)
                        } else {
                            IacBusError::ChannelClosed(spirit_id, kind)
                        });
                    }
                }
            }

            // Phase 3: Route cross-host frames through the A2A router.
            // Per-architecture §7.2 + AC2/AC3: cross-host delivery is independent
            // from same-host; same-host recipients already got their copy above.
            // Per-target error collection: deliver to all reachable peers, return
            // the first error (or Ok if all succeed).
            if !cross_host_targets.is_empty() {
                let router =
                    self.a2a_router
                        .get()
                        .ok_or_else(|| IacBusError::CrossHostNotConfigured {
                            host_id: cross_host_targets
                                .iter()
                                .map(|h| h.as_str().to_string())
                                .collect::<Vec<_>>()
                                .join(", "),
                        })?;
                let mut first_err: Option<IacBusError> = None;
                for host_id in &cross_host_targets {
                    if let Err(e) = router.route_outbound(frame.clone(), host_id).await {
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    }
                }
                if let Some(e) = first_err {
                    return Err(e);
                }
            }

            if let Some(e) = same_host_err {
                return Err(e);
            }
            Ok(LogBeforeDeliver::new(()))
        }) // close Box::pin async move
    }

    pub fn subscribe_telemetry(&self) -> broadcast::Receiver<IacFrame> {
        self.broadcast_sender.subscribe()
    }

    /// Story 6.1 — deliver a retract frame with in-queue overtake.
    ///
    /// NOTE: True in-queue overtake (scanning the recipient's channel and
    /// dropping the original frame before delivery) is not implementable
    /// with tokio::sync::mpsc from the sender side. The practical v0.5
    /// semantics are:
    ///   1. Mark the original frame as retracted in the Transparency Log.
    ///   2. Deliver the Retract frame through the normal pipeline.
    ///   3. If the original frame is still in the recipient's channel, it
    ///      will be delivered post-hoc; the recipient checks the TL retraction
    ///      marker and handles it appropriately (per ADR-022).
    ///
    /// Story 17-8 AC2.4 — the retract's delivery was prepared (and journaled)
    /// by the routed writer; its gate verdicts are consumed, never re-evaluated.
    pub async fn deliver_with_overtake(
        &self,
        retract_frame: IacFrame,
        _original_frame_id: [u8; 16],
        prepared: PreparedDelivery,
    ) -> Result<LogBeforeDeliver<()>, IacBusError> {
        // Deliver the retract frame normally
        self.deliver_prepared(retract_frame, prepared).await
    }

    pub fn metrics(&self) -> &Arc<IacRtMetrics> {
        &self.metrics
    }

    pub fn set_tracker(&self, tracker: Arc<dyn SpiritActivityTracker>) {
        let mut guard = self
            .scbs
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *guard = Some(tracker);
    }
}

/// Handle returned by `Mailbox::register_spirit`.
#[maos_attrs::i9_exempt(
    reason = "per-Spirit mailbox handle; Vec<mpsc::Receiver> is transient per-process state"
)]
pub struct SpiritMailboxHandle {
    pub spirit_id: String,
    receivers: Vec<(FrameKind, mpsc::Receiver<IacFrame>)>,
    metrics: Arc<IacRtMetrics>,
}

impl std::fmt::Debug for SpiritMailboxHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpiritMailboxHandle")
            .field("spirit_id", &self.spirit_id)
            .finish()
    }
}

impl SpiritMailboxHandle {
    pub async fn recv(&mut self) -> Option<(FrameKind, IacFrame)> {
        if self.receivers.is_empty() {
            return None;
        }
        loop {
            // Fair non-blocking drain: try all receivers in round-robin order
            for (_, rx) in &mut self.receivers {
                match rx.try_recv() {
                    Ok(frame) => {
                        self.metrics.dec_pending(&self.spirit_id, frame.kind);
                        return Some((frame.kind, frame));
                    }
                    Err(mpsc::error::TryRecvError::Empty) => continue,
                    Err(mpsc::error::TryRecvError::Disconnected) => {
                        // F20: drain remaining receivers before returning None
                        for (_, rx2) in &mut self.receivers {
                            if let Ok(f) = rx2.try_recv() {
                                self.metrics.dec_pending(&self.spirit_id, f.kind);
                                return Some((f.kind, f));
                            }
                        }
                        return None;
                    }
                }
            }
            // All empty — yield to let producers make progress, then retry
            tokio::task::yield_now().await;
        }
    }

    pub fn try_recv(&mut self) -> Result<Option<(FrameKind, IacFrame)>, mpsc::error::TryRecvError> {
        for (_, rx) in &mut self.receivers {
            match rx.try_recv() {
                Ok(frame) => {
                    self.metrics.dec_pending(&self.spirit_id, frame.kind);
                    return Ok(Some((frame.kind, frame)));
                }
                Err(mpsc::error::TryRecvError::Empty) => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }
}

// Implement IacBusPort for IacBusAdapter
impl IacBusPort for super::IacBusAdapter {
    type MailboxHandle = SpiritMailboxHandle;

    fn enqueue_frame(&self, frame_bytes: &[u8], origin: FrameOrigin) -> LogBeforeDeliver<()> {
        // TODO(F5): raw-byte path always logs FrameKind::TaskAssign — legacy callers
        // only. Use deliver() for typed frames. Story 6.1 owns the raw-byte path.
        self.enqueue_frame_bytes(frame_bytes, origin)
    }

    fn broadcast_frame(&self, frame_bytes: &[u8], origin: FrameOrigin) -> LogBeforeDeliver<()> {
        // TODO(F5): raw-byte path always logs FrameKind::TaskAssign — legacy callers
        // only. Use deliver() for typed frames. Story 6.1 owns the raw-byte path.
        self.broadcast_frame_bytes(frame_bytes, origin)
    }

    async fn deliver(&self, frame: IacFrame) -> Result<LogBeforeDeliver<()>, IacBusError> {
        // The `IacBusPort` trait lives in `maos-domain` and its signature is frozen
        // (ADR-010 / the ABI pin), so the j1-crosshost-2b AC3.2 `FrameRowWrite`
        // discriminant is dropped HERE and nowhere else. Port callers keep the
        // pre-existing `LogBeforeDeliver<()>` contract; the cross-host receiver
        // (host B's intake consumer) calls `deliver_typed` directly precisely
        // because it is the one caller that must act on a peer replay.
        //
        // §A6 review P6 — SEMANTICS CHANGE, STATED: through this wrapper a
        // duplicate `frame_id` now returns `Ok` WITHOUT delivering to the
        // mailbox, where pre-2b code PANICKED (the plain INSERT halted). Legacy
        // port callers therefore no longer halt on a same-id redelivery — the
        // row is present (I2 holds) and nothing is re-delivered, but any caller
        // that depended on the halt as its duplicate signal must move to
        // `deliver_typed`. Kernel-minted-id writers keep their halt via
        // `halt_on_duplicate` inside the TL adapter.
        //
        // Story 21-7 (D-21-7-04 C) — pid 0 is the root's. Only the kernel's own frames may take
        // this path; compiled-in Spirits have no bus-send primitive at GA, so a Spirit's frame
        // is refused typed rather than journaled as the root.
        if frame.from.spirit_id.as_str() != KERNEL_SENDER_SPIRIT_ID {
            return Err(IacBusError::UnattributedSender(
                frame.from.spirit_id.as_str().to_owned(),
            ));
        }
        self.deliver_typed(frame, 0, None).await.map(|logged| {
            let _ = logged.into_inner();
            LogBeforeDeliver::new(())
        })
    }

    fn register_spirit(&self, spirit_id: &SpiritId) -> Result<Self::MailboxHandle, IacBusError> {
        self.register_spirit_typed(spirit_id)
    }

    async fn retract(
        &self,
        original_frame_id: [u8; 16],
        reason: String,
        retracting_spirit: &SpiritId,
    ) -> Result<maos_domain::iac_bus_types::RetractOutcome, IacBusError> {
        self.retract(original_frame_id, reason, retracting_spirit, None)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maos_domain::frame::{
        FrameAddress, FramePayload, TaskAssignPayload, TelemetryEventPayload,
    };
    use maos_domain::invariants::i1::IntentClass;
    use maos_spirit_abi::identity::{HostId, SpiritId, SpiritRole};
    use smallvec::smallvec;

    fn make_test_frame() -> IacFrame {
        IacFrame {
            frame_id: [0u8; 16],
            timestamp_ns: 0,
            logical_clock: 0,
            from: FrameAddress {
                spirit_id: SpiritId::from("director"),
                host_id: None,
                role: Some(SpiritRole::Director),
            },
            to: smallvec![FrameAddress {
                spirit_id: SpiritId::from("test-spirit"),
                host_id: None,
                role: None,
            }],
            kind: FrameKind::TaskAssign,
            intent: IntentClass::Standard,
            payload: FramePayload::TaskAssign(TaskAssignPayload {
                goal: "do something".into(),
                scope: vec![],
                success_criteria: "done".into(),
                posture_preferences: Default::default(),
                prior_distillate_ref: None,
            }),
            auto_marker: FrameOrigin::HumanAuthored,
            consent_envelope: None,
            intent_lineage: maos_domain::invariants::i13::IntentLineage::default(),
        }
    }

    #[tokio::test]
    async fn register_spirit_creates_channels() {
        let metrics = Arc::new(IacRtMetrics::new());
        let mailbox = Mailbox::new(metrics);
        let handle = mailbox.register_spirit("test-spirit").unwrap();
        assert_eq!(handle.spirit_id, "test-spirit");
        // Eleven streams: the two context kinds share one ordered stream.
        assert_eq!(handle.receivers.len(), 11);
    }

    #[tokio::test]
    async fn register_spirit_rejects_double_registration() {
        let metrics = Arc::new(IacRtMetrics::new());
        let mailbox = Mailbox::new(metrics);
        let _handle = mailbox.register_spirit("dup-spirit").unwrap();
        let result = mailbox.register_spirit("dup-spirit");
        assert!(matches!(result, Err(IacBusError::AlreadyRegistered(_))));
    }

    #[tokio::test]
    async fn deliver_to_unregistered_spirit_fails() {
        maos_capability::cap_tokens::init_monotonic_base();
        let metrics = Arc::new(IacRtMetrics::new());
        let mailbox = Mailbox::new(metrics);
        let frame = make_test_frame();
        let result = mailbox.deliver(frame).await;
        assert!(matches!(result, Err(IacBusError::UnknownSpirit(_))));
    }

    #[tokio::test]
    async fn deliver_and_receive_round_trip() {
        maos_capability::cap_tokens::init_monotonic_base();
        let metrics = Arc::new(IacRtMetrics::new());
        let mailbox = Mailbox::new(metrics);
        let mut handle = mailbox.register_spirit("test-spirit").unwrap();
        let frame = make_test_frame();
        mailbox.deliver(frame).await.unwrap();
        let (kind, received) = handle.try_recv().unwrap().unwrap();
        assert_eq!(kind, FrameKind::TaskAssign);
        assert_eq!(received.to[0].spirit_id.as_str(), "test-spirit");
    }

    #[tokio::test]
    async fn telemetry_event_uses_broadcast() {
        maos_capability::cap_tokens::init_monotonic_base();
        let metrics = Arc::new(IacRtMetrics::new());
        let mailbox = Mailbox::new(metrics);
        let mut sub = mailbox.subscribe_telemetry();
        let mut frame = make_test_frame();
        frame.kind = FrameKind::TelemetryEvent;
        frame.payload = FramePayload::TelemetryEvent(TelemetryEventPayload {
            event_type: "test".into(),
            data: "data".into(),
        });
        mailbox.deliver(frame).await.unwrap();
        let received = sub.try_recv().unwrap();
        assert_eq!(received.kind, FrameKind::TelemetryEvent);
    }

    #[tokio::test]
    async fn broadcast_slow_subscriber_sees_lagged() {
        maos_capability::cap_tokens::init_monotonic_base();
        let metrics = Arc::new(IacRtMetrics::new());
        let mailbox = Mailbox::new(metrics);
        let mut sub = mailbox.subscribe_telemetry();
        for i in 0..300u64 {
            let mut frame = make_test_frame();
            frame.kind = FrameKind::TelemetryEvent;
            frame.timestamp_ns = i;
            frame.payload = FramePayload::TelemetryEvent(TelemetryEventPayload {
                event_type: "flood".into(),
                data: i.to_string(),
            });
            let _ = mailbox.deliver(frame).await;
        }
        // After flooding 300 frames into a 256-capacity broadcast channel,
        // the slow subscriber should see evidence of lagging or receive
        // an available frame. Either outcome is acceptable per §7.1.1.
        match sub.try_recv() {
            Ok(frame) => {
                assert_eq!(frame.kind, FrameKind::TelemetryEvent);
            }
            Err(tokio::sync::broadcast::error::TryRecvError::Lagged(n)) => {
                assert!(n > 0, "lagged count must be positive");
            }
            Err(tokio::sync::broadcast::error::TryRecvError::Empty) => {
                panic!("channel should not be empty after 300 sends");
            }
            Err(tokio::sync::broadcast::error::TryRecvError::Closed) => {
                panic!("channel should not be closed");
            }
        }
    }

    #[tokio::test]
    async fn cross_host_addressing_rejected_when_no_router_configured() {
        maos_capability::cap_tokens::init_monotonic_base();
        // Story 6.3 AC2 — replaces `CrossHostUnsupported` blanket reject with
        // `CrossHostNotConfigured` for the operator-not-configured case.
        let metrics = Arc::new(IacRtMetrics::new());
        let mailbox = Mailbox::new(metrics);
        let _handle = mailbox.register_spirit("test-spirit").unwrap();
        let mut frame = make_test_frame();
        frame.to[0].host_id = Some(HostId("remote".into()));
        let result = mailbox.deliver(frame).await;
        assert!(
            matches!(
                result,
                Err(IacBusError::CrossHostNotConfigured { ref host_id }) if host_id == "remote"
            ),
            "expected CrossHostNotConfigured, got {result:?}"
        );
    }

    /// Story 6.3 AC2 — when the A2A router IS installed, cross-host frames
    /// route through it. The test fixture's router is a stub that records the
    /// outbound call and returns `Ok`; verify the router is consulted and
    /// no `CrossHostNotConfigured` error fires.
    #[tokio::test]
    async fn cross_host_routes_through_installed_a2a_router() {
        use async_trait::async_trait;
        use maos_domain::ports::a2a::A2ARouter;

        // Initialize the monotonic clock base (kernel-core's runtime
        // invariant; the production path initializes at composition root).
        maos_capability::cap_tokens::init_monotonic_base();

        struct StubRouter {
            calls: tokio::sync::Mutex<Vec<String>>,
        }
        #[async_trait]
        impl A2ARouter for StubRouter {
            async fn route_outbound(
                &self,
                _frame: IacFrame,
                peer: &HostId,
            ) -> Result<(), IacBusError> {
                let mut g = self.calls.lock().await;
                g.push(peer.as_str().to_string());
                Ok(())
            }
        }

        let metrics = Arc::new(IacRtMetrics::new());
        let stub = Arc::new(StubRouter {
            calls: tokio::sync::Mutex::new(Vec::new()),
        });
        let mailbox = Mailbox::new(metrics).with_a2a_router(stub.clone());
        let _handle = mailbox.register_spirit("test-spirit").unwrap();
        let mut frame = make_test_frame();
        frame.to[0].host_id = Some(HostId("remote-peer".into()));
        let result = mailbox.deliver(frame).await;
        assert!(result.is_ok(), "expected Ok, got {result:?}");
        let calls = stub.calls.lock().await;
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0], "remote-peer");
    }
}
