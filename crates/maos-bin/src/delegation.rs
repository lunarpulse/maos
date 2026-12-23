#![forbid(unsafe_code)]

//! Frame-borne `developer-remote` delegation — the loopback A2A leg of J1
//! (story `j1-crosshost-1a`).
//!
//! ## Why this module exists
//!
//! Before this story the founder loop handed its Worker a task by reading
//! `MAOS_WORKER_TASK` from the environment. Nothing about the delegation touched
//! A2A, the Orchestrator, or a frame. This module replaces that shortcut with the
//! real wire: the Orchestrator emits a `task.assign` carrying a
//! [`orchestrator::DELEGATION_CONSENT_INTENT`] consent envelope, the frame routes
//! through the loopback A2A router, and an **in-process consumer** receives it and
//! hands the payload's `goal` to the Worker spawn.
//!
//! ## There was no consumer precedent
//!
//! Nothing in MAOS had ever drained a mailbox handle and acted on the frame. The
//! production `maos run` path built the mailbox, gave it a Transparency Log and a
//! tracker, and never called `register_spirit` or `deliver`. The closest template,
//! `smoke_orchestrator_fanout_6_2`, binds **every** handle to `_` — it proves
//! frames are *delivered and journaled*, never that one is *received and acted
//! on*. [`DelegationLeg::recipient`] is the first real binding.
//!
//! ## Why a translator is required at all
//!
//! The Worker is a **subprocess, not a mailbox peer**. `"worker"` is a plain
//! string in `BridgeSpawnSpec::from_spirit_id`; it has no mailbox, no handle, and
//! cannot be a delivery target. "Deliver the frame to the worker" is a category
//! error. The frame is delivered to this consumer, which then *spawns* the worker
//! with the payload's goal.
//!
//! ## Ordering is decided, not open
//!
//! emit → route → pump → drain, all completed **before** the worker admit.
//! `run_cli_wrapper_manifest` stays synchronous and 7+1-arg; it is called with the
//! already-drained goal string. Restructuring the topology loop to `await`
//! mid-call would ripple through every `[cli_wrapper]` admission path for no gain
//! at a rung where the whole exchange is in-process anyway.

use std::sync::Arc;
use std::time::Duration;

use maos_a2a::pairing::LoopbackEndpoint;
use maos_a2a::LoopbackA2ARouter;
use maos_a2a_core::tofu::REPIN_REQUEST_TTL;
use maos_a2a_core::{map_a2a_error_to_iac_bus, A2AError};
use maos_domain::frame::{FramePayload, IacFrame, TaskCompletePayload};
use maos_domain::iac_bus_types::IacBusError;
use maos_domain::invariants::i8::A2AIntent;
use maos_domain::ports::a2a::A2ARouter;
use maos_kernel_core::iac::mailbox::SpiritMailboxHandle;
use maos_kernel_core::iac::{FrameRowWrite, IacBusAdapter, Mailbox};
use maos_spirit_abi::identity::FrameKind;

/// The registered recipient of the delegation frame — a real mailbox identity,
/// distinct from the `"worker"` subprocess label.
pub const RECIPIENT_SPIRIT: &str = "developer-remote";
/// The emitting Spirit. Matches the `Orchestrator::new(...)` id the composition
/// root constructs, because the consent envelope's granter must equal
/// `frame.from` on both `spirit_id` and `host_id`.
pub const FROM_SPIRIT: &str = "orchestrator";
/// The topology `host` on the worker entry, AND the destination `peer_id`
/// (selects `send_allowlist` at `prepare_outbound`).
pub const TO_HOST: &str = "developer-remote-host";
/// The sender's host, AND the `peer_id` whose `accept_allowlist` intake applies:
/// on loopback the peer is resolved from `frame.from.host_id`
/// (`maos-a2a-core/src/router.rs:1087-1090`), so the accept side is keyed by the
/// SOURCE host, not the destination.
pub const FROM_HOST: &str = "founder-loop-host";
/// Story 19-6 (D-19-6-02 A) — the `TaskComplete` result of the kernel-sent
/// orphan a crashed delegation's originator receives.
pub const ORPHANED_RESULT: &str = "orphaned";

/// The largest accepted `MAOS_CROSSHOST_PAIRING_TIMEOUT_SECS` value (one day), so
/// `Instant + Duration` can never overflow (j1-crosshost-2e §A6 P4).
const PAIRING_TIMEOUT_MAX_SECS: u64 = 86_400;
/// How long the re-pin hold waits before its first re-send of the refused frame;
/// each held re-send doubles the wait, up to [`REPIN_HOLD_RESEND_MAX_INTERVAL`].
pub const REPIN_HOLD_RESEND_INTERVAL: Duration = Duration::from_secs(1);
/// The longest wait between two re-sends of the re-pin hold's backoff. Every
/// held re-send is refused at host B's TLS layer and journals one
/// `ConsentRupture` row there, so the re-sends are kept sparse.
pub const REPIN_HOLD_RESEND_MAX_INTERVAL: Duration = Duration::from_secs(16);

/// Parse `MAOS_CROSSHOST_PAIRING_TIMEOUT_SECS` (registered in `env_contract.rs`):
/// `Ok(None)` when unset, `Ok(Some(secs))` for an integer in `1..=86400`, and a
/// refusal for anything else — a non-UTF-8 or garbage bound is never folded into
/// "unset" or a default.
///
/// The single parser for the variable: the pairing rendezvous applies its own
/// default (300 s) to `None`, while story 19-7's re-pin hold (D-19-7-09 A) treats
/// `None` as "not armed".
pub fn pairing_timeout_secs_from_env() -> Result<Option<u64>, String> {
    match std::env::var("MAOS_CROSSHOST_PAIRING_TIMEOUT_SECS") {
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(raw)) => Err(format!(
            "maos run: MAOS_CROSSHOST_PAIRING_TIMEOUT_SECS is not valid UTF-8 ({raw:?}); \
             refusing rather than guessing a hold bound."
        )),
        Ok(raw) => match raw.parse::<u64>() {
            Ok(secs) if (1..=PAIRING_TIMEOUT_MAX_SECS).contains(&secs) => Ok(Some(secs)),
            _ => Err(format!(
                "maos run: MAOS_CROSSHOST_PAIRING_TIMEOUT_SECS must be an integer in \
                 1..={PAIRING_TIMEOUT_MAX_SECS} seconds, got {raw:?}; refusing rather than \
                 holding on a garbage bound."
            )),
        },
    }
}

/// The sender's re-pin hold (story 19-7, D-19-7-09 A).
///
/// When host B NACKs the delegation as a Spirit restart (`-32004`, surfaced as
/// `PinInvalidated { awaiting_repin: true }`), B's operator can consent to this
/// sender's new boot nonce. A `--once` sender that exits on the refusal never
/// delivers that frame, even once B consents; and host B detects no further
/// restart of it until B itself restarts — unless B's operator approves the
/// still-pending request inside its [`REPIN_REQUEST_TTL`] lifetime, which
/// re-activates the pin so the sender's next run is detected (and can be
/// approved) again. With a hold armed the sender prints what B's operator must
/// approve and re-sends the SAME, already-journaled frame with exponential
/// backoff until it is ACKed, refused differently, or the hold expires. The hold
/// ends after `min(timeout, REPIN_REQUEST_TTL)`: past B's request lifetime no
/// consent can be recorded and nothing over TCP re-detects this sender, so
/// holding longer is futile. Opt-in: no hold ⇒ today's immediate exit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepinHold {
    own_boot_nonce: u64,
    timeout: Duration,
    resend_interval: Duration,
}

impl RepinHold {
    /// `own_boot_nonce` is this process's wire boot nonce (the value B's operator
    /// echoes). `timeout` bounds the whole hold and must lie in `(0, 86400 s]`
    /// (the hold itself stops earlier, at [`REPIN_REQUEST_TTL`]);
    /// `resend_interval` is the first backoff step and must lie in
    /// `(0, REPIN_HOLD_RESEND_MAX_INTERVAL]` so the hold can never spin.
    pub fn new(
        own_boot_nonce: u64,
        timeout: Duration,
        resend_interval: Duration,
    ) -> Result<Self, String> {
        if timeout.is_zero() || timeout > Duration::from_secs(PAIRING_TIMEOUT_MAX_SECS) {
            return Err(format!(
                "delegation: re-pin hold timeout {timeout:?} is outside (0, \
                 {PAIRING_TIMEOUT_MAX_SECS}s]"
            ));
        }
        if resend_interval.is_zero() || resend_interval > REPIN_HOLD_RESEND_MAX_INTERVAL {
            return Err(format!(
                "delegation: re-pin hold resend interval {resend_interval:?} is outside (0, \
                 {REPIN_HOLD_RESEND_MAX_INTERVAL:?}]"
            ));
        }
        Ok(Self {
            own_boot_nonce,
            timeout,
            resend_interval,
        })
    }

    /// The hold's real bound: `timeout`, capped at host B's re-pin request
    /// lifetime ([`REPIN_REQUEST_TTL`]), both measured from the first refusal.
    fn effective_timeout(&self) -> Duration {
        self.timeout.min(REPIN_REQUEST_TTL)
    }
}

/// How a re-pin hold ended.
enum RepinHoldOutcome {
    /// A re-send was ACKed: the frame is delivered.
    Delivered,
    /// A re-send was refused with anything [`keeps_holding`] does not hold on.
    Refused { resends: u32, error: IacBusError },
    /// The bound elapsed while the peer still awaited consent.
    TimedOut { resends: u32, last: IacBusError },
}

/// `Some(peer)` iff `error` is the sender-side rendering of
/// `A2AError::PinInvalidated { awaiting_repin: true }` — host B's `-32004`
/// restart NACK, or its `-32002` refusal while the pin stays invalidated.
///
/// `IacBusError::CrossHostPinMismatch` also carries a TLS fingerprint mismatch,
/// so the variant alone is not enough; the detail is compared against the core
/// mapper's own rendering of `PinInvalidated` rather than a literal copied here.
fn awaiting_repin_peer(error: &IacBusError) -> Option<&str> {
    let IacBusError::CrossHostPinMismatch { peer, detail } = error else {
        return None;
    };
    let canonical = map_a2a_error_to_iac_bus(
        A2AError::PinInvalidated {
            peer: peer.clone(),
            awaiting_repin: true,
        },
        peer,
    );
    match canonical {
        IacBusError::CrossHostPinMismatch {
            detail: canonical_detail,
            ..
        } if canonical_detail == *detail => Some(peer.as_str()),
        _ => None,
    }
}

/// Whether a re-send's `error` keeps the hold on `peer` going: the awaiting-re-pin
/// refusal again, or a transport/handshake failure to `peer` — once host B has
/// invalidated this sender's pin, B's TLS verifier refuses every handshake from it
/// (`find_active_pin_by_fingerprint`), so re-sends fail before intake until B's
/// operator approves.
fn keeps_holding(error: &IacBusError, peer: &str) -> bool {
    awaiting_repin_peer(error) == Some(peer)
        || matches!(error, IacBusError::CrossHostTransportFailure { peer: p, .. } if p == peer)
}

/// What host B's intake consumer found in one inbound frame
/// (j1-crosshost-2b AC1.3/AC3.2).
///
/// A typed outcome, not a bool and not a log line: the two-daemon proof asserts
/// on this, and the `Duplicate` arm is the observable that proves a peer replay
/// no longer halts the receiving Host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InboundDelegation {
    /// A first-delivery `TaskAssign`: journaled, delivered, drained.
    TaskAssign {
        /// The RECEIVED `frame_id` — the 16 bytes both Hosts' logs now share, and
        /// the key `j1-crosshost-2c` reconciles on. Deterministic
        /// `seq ‖ run_nonce`, minted by host A (`spirits/orchestrator/src/lib.rs`,
        /// `delegation.rs` `journal_completion`), never re-minted here.
        frame_id: [u8; 16],
        /// The delegated goal, drained from the typed payload.
        goal: String,
        /// Carried, deliberately unused, and DISPOSED OF IN THE RECORD rather than
        /// silently dropped (j1-crosshost-2b AC3.4(c), handed over by `2a`'s F15):
        /// `TaskAssignPayload::success_criteria` is circular — the Orchestrator
        /// writes criteria that nothing evaluates, so treating it as a contract
        /// here would invent an oracle the sender never agreed to. Host B's verdict
        /// comes from the worker CLI's own machine-readable output
        /// (`WorkerCli::parse_completion`), which IS a real contract. Surfacing it
        /// keeps it observable to the test that records the disposition.
        success_criteria: String,
    },
    /// The Transparency Log already held this `frame_id`: a peer replay. The row
    /// is present, nothing was delivered, no worker was spawned, and — the point —
    /// the process is still alive.
    Duplicate { frame_id: [u8; 16] },
}

/// Which A2A router the J1 composition root installs on the mailbox
/// (j1-crosshost-2b AC2.1).
///
/// **Both arms ship, and the loopback one is not dead.** It is the in-process
/// rehearsal rung 1 proved refusals on, it is what `demo-j1` drives, and it is
/// what the `loopback-from-host-unverified` gate leg reports a permanent, honest
/// `true` about: on loopback there is nothing to bind `frame.from.host_id` to, so
/// the frame selects its own `accept_allowlist`. Adding the cross-host arm does not
/// change that fact about the loopback arm — it adds a *different* path beside it.
pub enum DelegationRouter {
    /// The in-process loopback pair. No socket exists: `LoopbackEndpoint::config`
    /// emits `tls://127.0.0.1:7451`/`7452` as strings, and `LoopbackA2ARouter` calls
    /// `handle_intake` DIRECTLY — never `handle_intake_verified` — so no wire
    /// identity is bound and the boot-nonce restart check is skipped via the
    /// `boot_nonce = 0` sentinel.
    LoopbackRehearsal,
    /// A live cross-host transport, TLS-verified end to end. Pass
    /// `Arc<TcpA2ATransport>`: it already implements
    /// `maos_domain::ports::a2a::A2ARouter`, so this costs **zero** new adapter code
    /// and the trait's single `route_outbound` method needs no change.
    ///
    /// On this arm the receiver reaches `handle_intake_verified`, which binds
    /// `frame.from.host_id` to the TLS-verified peer before any trust-bearing work,
    /// and a real per-process boot nonce makes restart detection reachable for the
    /// first time (see the `CODE_SPIRIT_RESTART_DETECTED` arm in
    /// `A2ARouterCore::interpret_response`).
    CrossHostVerified(Arc<dyn maos_domain::ports::a2a::A2ARouter>),
}

/// Where a delegation ended up (j1-crosshost-2b AC2.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DelegationOutcome {
    /// Loopback rehearsal: the frame never left the process, so THIS Host runs the
    /// worker with the drained goal.
    RehearsedLocally { goal: String },
    /// The frame left over mTLS. The far Host runs the worker; this Host holds one
    /// journaled emit row whose sixteen bytes are the cross-log join key.
    ///
    /// Deliberately carries **no goal**: returning one would imply this Host still
    /// has work to do, which is exactly the confusion a "round trip" claim would
    /// create. There is no return hop in this story — that is `j1-crosshost-2c`.
    SentCrossHost { frame_id: [u8; 16] },
}

/// The installed loopback delegation leg: router, intake pump, and the consumer's
/// own mailbox handles.
///
/// Held by the composition root for the lifetime of the run. Dropping it drops
/// the `developer-remote` handle, which would make the mailbox's mpsc sender
/// disconnect — so it must outlive the delegation.
pub struct DelegationLeg {
    mailbox: Arc<Mailbox>,
    /// The delegation recipient's handle — bound to a real name, **never** `_`.
    /// A `_`-bound `SpiritMailboxHandle` is dropped at the end of the statement
    /// and the frame is silently discarded; that is the 6.2 smoke's mistake.
    recipient: SpiritMailboxHandle,
    /// The Orchestrator's own handle, so the `TaskComplete` reply has a
    /// registered recipient (Phase 1 errors `UnknownSpirit` otherwise).
    orchestrator: SpiritMailboxHandle,
    /// The loopback router's intake sink. `None` on the cross-host arm: there is
    /// no local sink to pump from, because the frame genuinely leaves the process.
    intake_rx: Option<tokio::sync::mpsc::Receiver<IacFrame>>,
    /// Retained so the set-once router install cannot be garbage-collected out
    /// from under the mailbox, and so tests can assert against it. `None` on the
    /// cross-host arm — the transport is owned by the composition root there.
    _router: Option<Arc<LoopbackA2ARouter>>,
    /// The installed cross-host router, retained so the re-pin hold re-sends the
    /// already-journaled frame through the SAME set-once router without a second
    /// `deliver_typed` (which would journal — or dedupe — instead of routing).
    /// `None` on the loopback arm.
    cross_host: Option<Arc<dyn A2ARouter>>,
    /// Story 19-7 (D-19-7-09 A) — the opt-in re-pin hold. `None` ⇒ an
    /// awaiting-re-pin refusal fails the delegation immediately, as before.
    repin_hold: Option<RepinHold>,
}

impl DelegationLeg {
    /// Build the delegation leg and install its A2A router on the
    /// **already-`Arc`'d** mailbox, choosing between the loopback rehearsal pair
    /// and a live cross-host transport.
    ///
    /// The peer/TOFU prologue lives in [`maos_a2a::pairing`] because it is pure
    /// A2A surface — and because the send/accept asymmetry it encodes (accept is
    /// keyed by the SOURCE host on loopback) is the thing every hand-rolled copy
    /// gets wrong.
    ///
    /// `intent` is passed in rather than hard-coded so `j1-crosshost-1b` can drive
    /// refusal legs through this same production path instead of a hand-built
    /// router.
    ///
    /// **j1-crosshost-2b AC2.1 — the fork is HERE, not at the call site.**
    /// `Mailbox::install_a2a_router` is a bare `OnceLock::set` with exactly ONE
    /// production caller (the line below), and `main.rs`'s call to this function is
    /// ~5,000 lines BEFORE the `MAOS_ONE_SHOT` dispatch — so by the time any
    /// daemon arm runs, the mailbox's single router slot is already spent. Moving
    /// the call past the dispatch puts it after the daemon arm returns: a dead end.
    /// One caller means the cheap correct shape is to let `install` decide.
    ///
    /// Host A's cross-host arm needs **zero new adapter code**:
    /// `impl maos_domain::ports::a2a::A2ARouter for TcpA2ATransport` already exists,
    /// and the trait has exactly one method (`route_outbound`) — it is outbound-only,
    /// so an inbound pump needs no domain or kernel trait change.
    pub async fn install(mailbox: Arc<Mailbox>, intent: &A2AIntent) -> Result<Self, String> {
        Self::install_with_router(mailbox, intent, DelegationRouter::LoopbackRehearsal).await
    }

    /// [`Self::install`] with the router choice made explicit.
    ///
    /// Kept as a separate entry point so every j1-crosshost-1a/1b caller and
    /// control — including `mailbox_a2a_router_installer_1a.rs`'s set-once contract
    /// — keeps its exact shape, which is the same no-caller-churn discipline 12.3
    /// and 13.6b applied when they added transport seams.
    pub async fn install_with_router(
        mailbox: Arc<Mailbox>,
        intent: &A2AIntent,
        router: DelegationRouter,
    ) -> Result<Self, String> {
        let (installable, loopback_router, intake_rx, cross_host) = match router {
            DelegationRouter::LoopbackRehearsal => {
                let (router, intake_rx) = maos_a2a::pairing::paired_loopback_router(&[
                    LoopbackEndpoint::sender_of(TO_HOST, 7451, intent),
                    LoopbackEndpoint::acceptor_of(FROM_HOST, 7452, intent),
                ])
                .await
                .map_err(|e| format!("delegation: loopback pairing failed: {e}"))?;
                (
                    Arc::clone(&router) as Arc<dyn maos_domain::ports::a2a::A2ARouter>,
                    Some(router),
                    Some(intake_rx),
                    None,
                )
            }
            DelegationRouter::CrossHostVerified(router) => {
                (Arc::clone(&router), None, None, Some(router))
            }
        };
        mailbox.install_a2a_router(installable).map_err(|()| {
            "delegation: an A2A router is already installed — the OnceLock is set-once so the \
                 cross-host router cannot be swapped after boot"
                .to_string()
        })?;

        let recipient = mailbox
            .register_spirit(RECIPIENT_SPIRIT)
            .map_err(|e| format!("delegation: register {RECIPIENT_SPIRIT}: {e}"))?;
        let orchestrator = mailbox
            .register_spirit(FROM_SPIRIT)
            .map_err(|e| format!("delegation: register {FROM_SPIRIT}: {e}"))?;

        Ok(Self {
            mailbox,
            recipient,
            orchestrator,
            intake_rx,
            _router: loopback_router,
            cross_host,
            repin_hold: None,
        })
    }

    /// Arm (or leave disarmed) the story 19-7 re-pin hold on the cross-host arm.
    ///
    /// `None` keeps today's behaviour byte-identical: an awaiting-re-pin refusal
    /// fails [`Self::delegate`] at once. On the loopback arm a hold is inert — no
    /// frame leaves the process, so no peer can refuse it as a restart.
    pub fn with_repin_hold(mut self, hold: Option<RepinHold>) -> Self {
        self.repin_hold = hold;
        self
    }

    /// Emit the delegation, and — on the loopback arm only — pump and drain it.
    ///
    /// The emit goes through [`IacBusAdapter::deliver_typed`] so the frame is
    /// journaled before delivery (I2). Phase 3 of `Mailbox::deliver` hands it to
    /// the installed router because every recipient carries a `host_id`; without
    /// a router that same branch fails closed with `CrossHostNotConfigured`.
    ///
    /// **The two arms end in different places, and that is the point
    /// (j1-crosshost-2b AC2.1).**
    ///
    /// * [`DelegationRouter::LoopbackRehearsal`] — the frame never leaves the
    ///   process. The pump re-delivers it with `to[..].host_id` **stripped**;
    ///   without the strip it re-enters the cross-host branch forever. The pump
    ///   deliberately does NOT re-journal: the emit already wrote this `frame_id`'s
    ///   row, and a second row for the same frame would be a duplicate claim, not
    ///   extra evidence. THIS Host then runs the worker with the drained goal.
    /// * [`DelegationRouter::CrossHostVerified`] — `route_outbound` puts the frame
    ///   on a real mTLS socket and the far Host runs the worker. There is no local
    ///   intake sink to pump from and no goal to return; what this Host keeps is one
    ///   journaled emit row whose sixteen `frame_id` bytes are the join key for the
    ///   receiver's own row (AC3.1/AC3.3).
    ///
    /// `emitter_pid` is the admitted local Orchestrator that emits the frame: the
    /// journaled `spirit_pid`, which participant recall selects on (20-3c AC6).
    pub async fn delegate(
        &mut self,
        iac: &IacBusAdapter,
        frame: IacFrame,
        emitter_pid: u32,
    ) -> Result<DelegationOutcome, String> {
        self.delegate_inner(iac, frame, emitter_pid, None).await
    }

    /// Deliver a host-authorized independent epic root through the same route.
    pub async fn delegate_independent(
        &mut self,
        iac: &IacBusAdapter,
        frame: IacFrame,
        emitter_pid: u32,
        permit: &maos_iac::adapter::orchestrator_dispatch::IndependentRootPermit<'_>,
    ) -> Result<DelegationOutcome, String> {
        self.delegate_inner(iac, frame, emitter_pid, Some(permit))
            .await
    }

    async fn delegate_inner(
        &mut self,
        iac: &IacBusAdapter,
        frame: IacFrame,
        emitter_pid: u32,
        permit: Option<&maos_iac::adapter::orchestrator_dispatch::IndependentRootPermit<'_>>,
    ) -> Result<DelegationOutcome, String> {
        let frame_id = frame.frame_id;
        // Story 19-7 (D-19-7-09 A) — keep a copy for the re-pin hold ONLY when a hold
        // is armed on the cross-host arm (no clone otherwise). It is the frame the
        // emit below journals and routes: `deliver_typed` rewrites only a
        // `DecisionDispatch` payload (I12 decoration) or an EMPTY lineage, and the
        // delegation `TaskAssign` carries a non-empty lineage (`assign_frame_remote`
        // refuses an empty one).
        let held = (self.repin_hold.is_some() && self.cross_host.is_some()).then(|| frame.clone());
        // Durable Outgoing recovery evidence exists only for a genuinely
        // cross-host send; a loopback rehearsal never leaves the process and is
        // never eligible for remote orphan-receipt matching.
        let route_bound = self.cross_host.is_some() && held_route_bindable(&frame);
        let emitted = if let Some(permit) = permit {
            if self.cross_host.is_some() {
                return Err("independent epic roots cannot be delegated cross-host".into());
            }
            iac.deliver_independent_root(frame, emitter_pid, permit)
                .await
        } else if route_bound {
            iac.deliver_delegation_emit(frame, emitter_pid, None).await
        } else {
            iac.deliver_typed(frame, emitter_pid, None).await
        };
        let route_error = match emitted.map(|written| written.into_inner()) {
            Ok(FrameRowWrite::Duplicate) => {
                return Err(format!(
                    "delegation {} was already journaled; no new send was attempted",
                    hex16(frame_id),
                ));
            }
            Ok(_) => None,
            Err(error) => Some(error),
        };
        if let Some(error) = route_error {
            let hold = match (self.repin_hold, self.cross_host.as_ref(), held) {
                (Some(hold), Some(router), Some(held)) => awaiting_repin_peer(&error)
                    .and_then(|peer| {
                        held.to
                            .iter()
                            .filter_map(|addr| addr.host_id.as_ref())
                            .find(|host| host.as_str() == peer)
                            .cloned()
                    })
                    .map(|peer| (hold, router, held, peer)),
                _ => None,
            };
            let Some((hold, router, held, peer)) = hold else {
                return Err(emit_failure(error));
            };
            return match hold_for_repin(&**router, held, &peer, hold, error).await {
                RepinHoldOutcome::Delivered => Ok(DelegationOutcome::SentCrossHost { frame_id }),
                RepinHoldOutcome::Refused { resends, error } => Err(format!(
                    "delegation re-pin hold ended on a different refusal after {resends} \
                     re-send(s) of frame {}: {error}",
                    hex16(frame_id)
                )),
                RepinHoldOutcome::TimedOut { resends, last } => Err(format!(
                    "delegation re-pin hold expired after {:?} and {resends} re-send(s); frame {} \
                     was never delivered. Last refusal: {last}. Inside a hold window, host {peer} \
                     approves the nonce this sender printed: `maosctl a2a repin approve \
                     {FROM_HOST} --boot-nonce {}`. After an expiry or a reject, or once this \
                     sender exits, host {peer} will not detect a restart of {FROM_HOST} again \
                     until it restarts — unless host {peer}'s operator approves the still-pending \
                     request inside its {REPIN_REQUEST_TTL:?} lifetime (counted from the first \
                     refusal), which re-activates the pin so a re-run of this sender is detected \
                     again and can be approved under its new nonce. Otherwise recover by correcting \
                     {FROM_HOST}'s `[[tcp.peer_pins]] boot_nonce` on host {peer} and restarting \
                     host {peer}.",
                    hold.effective_timeout(),
                    hex16(frame_id),
                    hold.own_boot_nonce,
                    peer = peer.as_str()
                )),
            };
        }

        // The cross-host arm ends HERE. `route_outbound` has put the frame on a
        // real mTLS socket; there is no local intake sink to pump from and no goal
        // to drain, because the far Host is the one that runs the worker. What this
        // Host keeps is the journaled emit row above, whose `frame_id` is the join
        // key for the receiver's own row.
        let Some(intake_rx) = self.intake_rx.as_mut() else {
            return Ok(DelegationOutcome::SentCrossHost { frame_id });
        };

        let mut routed = intake_rx.try_recv().map_err(|e| {
            format!(
                "delegation did not reach the peer's intake sink ({e}) — the frame was accepted by \
                 the mailbox but never admitted by the router"
            )
        })?;
        for addr in routed.to.iter_mut() {
            addr.host_id = None;
        }
        self.mailbox
            .deliver(routed)
            .await
            .map_err(|e| format!("delegation local re-delivery failed: {e}"))?;

        // Recursion guard, asserted directly: the strip must make the routed
        // frame terminal. A frame still carrying `host_id` would have re-entered
        // Phase 3 and pushed a second copy onto the intake sink.
        if self
            .intake_rx
            .as_mut()
            .is_some_and(|rx| rx.try_recv().is_ok())
        {
            return Err(
                "delegation pump re-emitted a routed frame — the `to[..].host_id` strip \
                        failed and the frame is looping"
                    .to_string(),
            );
        }

        // Drain the consumer's OWN handle and extract the goal. This is the piece
        // with no precedent in the repo.
        match self
            .recipient
            .try_recv()
            .map_err(|e| format!("delegation recipient channel closed: {e}"))?
        {
            Some((FrameKind::TaskAssign, delivered)) => match delivered.payload {
                FramePayload::TaskAssign(p) => {
                    Ok(DelegationOutcome::RehearsedLocally { goal: p.goal })
                }
                other => Err(format!(
                    "delegation frame carried {other:?}, not a TaskAssign payload"
                )),
            },
            Some((kind, _)) => Err(format!(
                "delegation recipient received {kind:?}, not TaskAssign"
            )),
            None => Err(format!(
                "delegation frame never reached {RECIPIENT_SPIRIT}'s handle — a `_`-bound handle \
                 silently drops the frame"
            )),
        }
    }

    /// Journal the Worker's completion as the **existing** `TaskComplete` frame,
    /// delivered from the delegation recipient back to the Orchestrator.
    ///
    /// Not a new audit kind: a freshly minted kind would be write-only (nothing
    /// reads it), and the raw-`INSERT` precedent already shipped that defect —
    /// `maos-audit::kind_to_string` did not map `CliSubprocessOutput` (21), which
    /// is why most rows in the signed Tier-2 bundle rendered `unknown`.
    /// `FrameKind::TaskComplete` is a real frame kind, so it renders for free.
    ///
    /// `seq` must be reserved (never reused) by the caller before this call: a
    /// `Duplicate` journal row is an error, not a success.
    ///
    /// Returns the number of frames the Orchestrator actually drained, so the
    /// caller can prove the loop closed rather than assume it. Only a confirmed
    /// completion can be emitted: the payload is fixed to `"completed"` rather
    /// than accepting an arbitrary adapter outcome label. `worker_pid` is the
    /// admitted Worker whose completion this is (the frame's `from` names it).
    pub async fn journal_completion(
        &mut self,
        iac: &IacBusAdapter,
        seq: u64,
        run_nonce: u64,
        worker_pid: u32,
    ) -> Result<usize, String> {
        let mut frame_id = [0u8; 16];
        frame_id[0..8].copy_from_slice(&seq.to_le_bytes());
        frame_id[8..16].copy_from_slice(&run_nonce.to_le_bytes());
        let frame = completion_frame(frame_id, seq, "completed".to_string());
        match iac
            .deliver_typed(frame, worker_pid, None)
            .await
            .map_err(|e| format!("completion journal failed: {e}"))?
            .into_inner()
        {
            FrameRowWrite::Written => {}
            // A row already holds this frame id: nothing was delivered now, so the completion
            // is not reported (a reused id must never read as a closed delegation).
            FrameRowWrite::Duplicate => {
                return Err("completion journal failed: frame id already journaled".into());
            }
        }
        let mut drained = 0usize;
        while let Ok(Some(_)) = self.orchestrator.try_recv() {
            drained += 1;
        }
        Ok(drained)
    }

    /// Story 19-6 (D-19-6-03 A, CR-1) — drain the Orchestrator's handle after a
    /// crashed delegation. `Ok(true)` iff it held exactly the kernel-sent
    /// [`orphan_frame`] for `delegation_frame_id`; `Ok(false)` if it was empty.
    /// Anything else fails closed: a dead Worker sent no completion, so any
    /// other frame here is a protocol fault, never something to skip.
    pub fn take_orphaned(&mut self, delegation_frame_id: [u8; 16]) -> Result<bool, String> {
        let mut orphaned = false;
        while let Some((kind, frame)) = self
            .orchestrator
            .try_recv()
            .map_err(|e| format!("delegation: {FROM_SPIRIT} channel closed: {e}"))?
        {
            let is_orphan = matches!(kind, FrameKind::TaskComplete)
                && frame.frame_id == orphan_frame_id(delegation_frame_id)
                && frame.from.spirit_id.as_str()
                    == maos_kernel_core::iac::mailbox::KERNEL_SENDER_SPIRIT_ID
                && matches!(&frame.payload, FramePayload::TaskComplete(p) if p.result == ORPHANED_RESULT);
            if orphaned || !is_orphan {
                return Err(format!(
                    "delegation: {FROM_SPIRIT} received {kind:?} from {} after a crashed \
                     delegation, not the one kernel orphan",
                    frame.from.spirit_id.as_str()
                ));
            }
            orphaned = true;
        }
        Ok(orphaned)
    }

    /// **HOST B** — act on a frame another Host sent (j1-crosshost-2b AC1.3/AC1.4).
    ///
    /// This is the first production code path in MAOS that consumes a frame off a
    /// verified wire. Everything upstream already ran on the receiving side before
    /// the frame got here: mTLS peer authentication, `frame.from.host_id` binding to
    /// the TLS-verified peer, TOFU, the boot-nonce restart check, consent
    /// granter/expiry, the accept-allowlist and the Lamport advance
    /// (`crates/maos-a2a-core/src/router.rs:1494` onward). What was missing was
    /// only this: a sink to push into and a consumer behind it (G1).
    ///
    /// Steps, and why each is not optional:
    ///
    /// 1. **Strip `to[..].host_id`** — the same strip
    ///    [`Self::delegate`] applies on the sending side. Without it the frame
    ///    re-enters `Mailbox::deliver`'s cross-host branch and loops.
    /// 2. **Journal through [`IacBusAdapter::deliver_typed`]** — the typed path, so
    ///    the row carries the RECEIVED `frame_id` (`crates/maos-iac/src/adapter.rs`
    ///    writes `Some(frame.frame_id)`). Not a raw TL insert, and never the
    ///    raw-byte `enqueue_frame`/`broadcast_frame`, which mislabels every row
    ///    `TaskAssign` regardless of the real kind (`mailbox.rs` `TODO(F5)`).
    ///    Those 16 bytes are what AC3.1/AC3.3 join host A's log to host B's — no
    ///    new frame field, no `correlation_id` wiring.
    /// 3. **Honour the typed [`FrameRowWrite::Duplicate`]** — a peer that re-sends
    ///    one frame used to HALT this Host (deterministic `seq ‖ run_nonce` id +
    ///    `BLOB NOT NULL PRIMARY KEY` + a plain `INSERT` + `panic!`). Installing the
    ///    intake sink is what made that reachable, so the caller gets
    ///    [`InboundDelegation::Duplicate`] and the worker is NOT re-spawned.
    /// 4. **Dispatch on `FrameKind`, failing closed and loudly** — copying the
    ///    precedent in [`Self::delegate`] rather than inventing one. A silent
    ///    `_ => {}` here would reproduce G1 one layer up: admitted, acknowledged,
    ///    ignored.
    pub async fn accept_inbound(
        &mut self,
        iac: &IacBusAdapter,
        local_host: &HostId,
        mut frame: IacFrame,
    ) -> Result<InboundDelegation, String> {
        let frame_id = frame.frame_id;
        // §A6 review P11 — verify THIS host is the addressed recipient BEFORE
        // journaling. `frame_id` is a peer-supplied primary key: once the row is
        // written, host B durably holds evidence for a frame it was never the
        // addressee of, and the loud failure below arrives too late to un-journal
        // it. The router bound `frame.from` to the TLS-verified peer; the `to`
        // side deserves the same check at the consumer.
        let j1 = carries_j1_intent(&frame);
        // The consumer takes a TaskAssign and nothing else: kind AND payload are
        // checked before anything is journaled, so a mismatched frame can never
        // leave durable acceptance evidence behind.
        if frame.kind != FrameKind::TaskAssign
            || !matches!(frame.payload, FramePayload::TaskAssign(_))
        {
            return Err(format!(
                "host B intake refuses frame {}: kind {:?} / payload do not form a TaskAssign",
                hex16(frame.frame_id),
                frame.kind
            ));
        }
        let addressed_here = if j1 {
            // J1: exactly one recipient, and it names this host, the delegation
            // recipient and the Worker role explicitly. Nothing is inferred.
            matches!(
                frame.to.as_slice(),
                [addr] if addr.spirit_id.as_str() == RECIPIENT_SPIRIT
                    && addr.host_id.as_ref() == Some(local_host)
                    && addr.role == Some(maos_spirit_abi::identity::SpiritRole::Worker)
            )
        } else {
            frame.to.iter().any(|addr| {
                addr.spirit_id.as_str() == RECIPIENT_SPIRIT
                    && addr.host_id.as_ref().is_none_or(|host| host == local_host)
            })
        };
        if !addressed_here {
            return Err(format!(
                "host B intake received a TaskAssign addressed to {:?}, not \
                 {RECIPIENT_SPIRIT}@{} — refusing before journaling. A TLS-authenticated \
                 peer must not be able to make THIS host journal evidence for a frame it was \
                 never the addressee of",
                frame
                    .to
                    .iter()
                    .map(|a| (a.spirit_id.as_str(), a.host_id.clone(), a.role))
                    .collect::<Vec<_>>(),
                local_host.as_str()
            ));
        }
        // §A6 review P3 — the high bit of the id head is RESERVED for host B's
        // derived outcome rows (see [`Self::outcome_frame_id`]). Frame ids are
        // peer-supplied, so a peer CAN send an id with the high bit set; accepting
        // it would let that frame's outcome row collide with a later inbound id
        // (or vice versa). Host A's real ids are small counters — high bit clear —
        // so refusing here closes the namespace without touching any honest id.
        // The high nibble of the id head's top byte is RESERVED for host B's
        // derived rows: 0x80 outcome, 0x40 orphan obligation, 0x20 orphan
        // settlement (and 0x10 host A's orphan record). A peer-supplied id that
        // sets any of them would let a derived row collide with another
        // assignment's, so it is refused before anything is journaled.
        if !j1 {
            // Not the J1 delegation intent: ordinary historical behaviour — only
            // the original outcome-namespace bit is reserved and no routing
            // binding is recorded.
            if frame.frame_id[7] & 0x80 != 0 {
                return Err(format!(
                    "host B intake refuses frame {}: the high bit of the id head is host B's \
                     outcome-row namespace (outcome_frame_id)",
                    hex16(frame.frame_id)
                ));
            }
        } else {
            if frame.frame_id[7] & RESERVED_ID_BITS != 0 {
                return Err(format!(
                    "host B intake refuses frame {}: the high nibble of the id head is host B's \
                     derived-row namespace (outcome/orphan/settlement). A peer-supplied id that \
                     sets it would collide with another assignment's derived row",
                    hex16(frame.frame_id)
                ));
            }
            // The authenticated origin host is the one the router bound to the
            // TLS-verified peer; refusing its absence here keeps a missing origin
            // from ever being guessed into an orphan route.
            if frame.from.host_id.is_none() {
                return Err(format!(
                    "host B intake refuses frame {}: it carries no origin host, so an orphan \
                     notification could not be routed back",
                    hex16(frame.frame_id)
                ));
            }
            // The sender Spirit and role become durable recovery state and the orphan
            // addressee: they must be an authorized J1 origin BEFORE anything is written.
            if !authorized_j1_origin(&frame.from) {
                return Err(format!(
                    "host B intake refuses frame {}: the sender is not an authorized J1 origin \
                     (an Orchestrator with a well-formed Spirit id)",
                    hex16(frame.frame_id)
                ));
            }
        }
        // J1: journal the acceptance evidence WITH the origin/destination binding
        // on the same row (one atomic write); the strip of the destination host
        // for local delivery happens inside, after the route is derived.
        let written = if j1 {
            iac.deliver_delegation_ingress(frame).await
        } else {
            for addr in frame.to.iter_mut() {
                addr.host_id = None;
            }
            iac.deliver_typed(frame, 0, None).await
        };
        match written
            .map_err(|e| format!("host B intake journal/delivery failed: {e}"))?
            .into_inner()
        {
            FrameRowWrite::Duplicate => return Ok(InboundDelegation::Duplicate { frame_id }),
            FrameRowWrite::Written => {}
        }

        match self
            .recipient
            .try_recv()
            .map_err(|e| format!("host B intake recipient channel closed: {e}"))?
        {
            Some((FrameKind::TaskAssign, delivered)) => match delivered.payload {
                FramePayload::TaskAssign(p) => Ok(InboundDelegation::TaskAssign {
                    frame_id,
                    goal: p.goal,
                    success_criteria: p.success_criteria,
                }),
                other => Err(format!(
                    "host B intake frame carried {other:?}, not a TaskAssign payload"
                )),
            },
            Some((kind, _)) => Err(format!(
                "host B intake recipient received {kind:?}, not TaskAssign"
            )),
            None => Err(format!(
                "host B intake frame never reached {RECIPIENT_SPIRIT}'s handle — a `_`-bound \
                 handle silently drops the frame"
            )),
        }
    }

    ///
    /// Distinct from [`Self::journal_completion`], which hardcodes `"completed"`
    /// and is correct on host A precisely because 2a hoisted
    /// `if !completion.is_completed() { return Err(…) }` ABOVE its call site — so
    /// on host A only `Completed` can reach it and the literal is a redundancy, not
    /// a lie.
    ///
    /// Host B is where the vocabulary is genuinely reachable. A remote worker's
    /// failure must become **evidence**, not an aborted process: host B cannot
    /// abort the delegation on host A's behalf (that is FR20's in-flight
    /// semantics, owned by Story 6.2 — see [`Self::delegate`]), so it journals
    /// whichever of the SIX `WorkerCompletion::label()` values actually happened
    /// and lets the operator join it to host A's row on `frame_id`.
    ///
    /// `label` is the adapter's own verdict string, never a literal minted here.
    pub async fn journal_inbound_outcome(
        &mut self,
        iac: &IacBusAdapter,
        inbound_frame_id: [u8; 16],
        label: &str,
    ) -> Result<[u8; 16], String> {
        let outcome_frame_id = Self::outcome_frame_id(inbound_frame_id);
        let seq = u64::from_le_bytes(
            outcome_frame_id[0..8]
                .try_into()
                .expect("8-byte head of a 16-byte frame id"),
        );
        // A J1 assignment accepted with an ingress binding gets its real outcome
        // persisted atomically with the typed association; any other inbound
        // (historical routes, legacy rows) keeps the ordinary journal path.
        let route = ingress_route(iac, inbound_frame_id)?;
        let mut frame = completion_frame(outcome_frame_id, seq, label.to_string());
        if let Some(route) = &route {
            // The installed Worker is the author, whatever the assignment's
            // addressing said; the route's destination is only trusted when it IS
            // that Worker (admission already required it).
            if route.dest_spirit != RECIPIENT_SPIRIT
                || route.dest_role != Some(maos_spirit_abi::identity::SpiritRole::Worker)
            {
                return Err(format!(
                    "host B outcome for {} refused: the persisted route's destination is not \
                     the installed Worker {RECIPIENT_SPIRIT}",
                    hex16(inbound_frame_id)
                ));
            }
            frame.from.spirit_id = maos_spirit_abi::identity::SpiritId::from(RECIPIENT_SPIRIT);
            frame.from.role = Some(maos_spirit_abi::identity::SpiritRole::Worker);
            // The origin comes from the durable route, never from the frame.
            frame.to[0].spirit_id =
                maos_spirit_abi::identity::SpiritId::from(route.origin_spirit.as_str());
            frame.to[0].role = route.origin_role;
        }
        // §A6 review P3 — the write verdict is CHECKED, not discarded. A
        // `Duplicate` here means the derived outcome id already has a row —
        // either a namespace collision with a peer-supplied inbound id (which
        // `accept_inbound` now refuses on arrival) or a replayed outcome. Both
        // are "the evidence you are about to claim does not exist": returning
        // the id as if persisted would repeat G1's lie one layer up.
        let written = match &route {
            Some(route) => iac.journal_delegation_outcome(&frame, route),
            None => iac
                .deliver_typed(frame, 0, None)
                .await
                .map(|written| written.into_inner()),
        };
        match written.map_err(|e| format!("host B outcome journal failed: {e}"))? {
            FrameRowWrite::Duplicate => {
                return Err(format!(
                    "host B outcome row {} was already present — the worker's verdict was NOT \
                     journaled. Namespace collision or outcome replay; audit both ids before \
                     claiming this evidence",
                    hex16(outcome_frame_id)
                ));
            }
            FrameRowWrite::Written => {}
        }
        while let Ok(Some(_)) = self.orchestrator.try_recv() {}
        Ok(outcome_frame_id)
    }

    /// Derive host B's outcome-row id from the inbound frame's id.
    ///
    /// J1 ids are `seq ‖ run_nonce` (`spirits/orchestrator/src/lib.rs`,
    /// [`Self::journal_completion`]) — deterministic, no ULID entropy. Host B
    /// cannot reuse the inbound id: `frame_id` is `BLOB NOT NULL PRIMARY KEY` and
    /// the inbound row is already under it, so the outcome write would come back as
    /// [`InboundDelegation::Duplicate`] and journal nothing.
    ///
    /// So the **tail is preserved** — bytes 8..16 carry `run_nonce`, which is the
    /// dimension that identifies the run and lets an operator group host B's
    /// outcome with the crossing it belongs to — and the **head's high bit is
    /// flipped**. That is deterministic (no clock, no randomness, replayable),
    /// distinct from every host-A `seq` for the same run (host A's `seq` values are
    /// small counters, so the high bit is clear), and reversible, so the inbound id
    /// can be recovered from the outcome row by flipping it back.
    ///
    /// The AC3.1/AC3.3 join is NOT this row: it is host A's emit row and host B's
    /// intake row carrying the SAME sixteen bytes. This row is host B's additional
    /// outcome evidence (AC3.4(a)).
    pub fn outcome_frame_id(inbound_frame_id: [u8; 16]) -> [u8; 16] {
        const HOST_B_OUTCOME_MARK: u64 = 1 << 63;
        let mut out = inbound_frame_id;
        let head = u64::from_le_bytes(
            inbound_frame_id[0..8]
                .try_into()
                .expect("8-byte head of a 16-byte frame id"),
        );
        out[0..8].copy_from_slice(&(head ^ HOST_B_OUTCOME_MARK).to_le_bytes());
        out
    }
}

/// Everything host B needs to spawn its own worker for an inbound delegation.
///
/// Owned and `Clone`-free: the drain task holds one behind an `Arc` and hands
/// clones of the cheap parts into `spawn_blocking`.
pub struct HostBWorkerContext {
    /// The parsed `[cli_wrapper]` manifest host B runs. Configured by the operator
    /// as `worker_manifest` in `MAOS_COHORT_DAEMON_CONFIG`; absent means this
    /// daemon has no J1 consumer and no intake sink is installed at all.
    pub manifest_root: toml::Value,
    pub run: crate::worker_spawn::RunArgs,
    pub transparency_log: Arc<maos_kernel_core::iac::transparency_log::TransparencyLogAdapter>,
    pub capability: Arc<maos_kernel_core::capability::CapabilityRegistryAdapter>,
    pub policy: Arc<maos_kernel_core::capability::cap_policy::PolicyTable>,
    pub spirit_host: Option<Arc<dyn maos_host::SpiritHostPort>>,
    /// This host's configured identity from the actual cohort bootstrap. Every
    /// J1 ingress must be explicitly addressed to it.
    pub local_host: HostId,
    /// Threaded, NOT dropped. Host B mints a `Scope::CliSubprocessSpawn` cap-token
    /// for a task a REMOTE host asked for; running that mint without the SSO/PDP
    /// governance the local `maos run` path applies would make host B the weaker
    /// endpoint precisely where the trust boundary is.
    /// §A6 review P16 (D1) — always `true` for the host-B drain: a governance
    /// failure on a REMOTE-requested spawn refuses instead of downgrading.
    pub remote_requested: bool,
    pub enterprise_runtime: Option<Arc<crate::enterprise_identity::EnterpriseRuntime>>,
    pub enterprise_pdp_runtime: Option<Arc<crate::enterprise_pdp_runtime::EnterprisePdpRuntime>>,
    /// Story 16-3 (D-16-3-I) — host B's Workers are supervised by the
    /// cohort daemon's own `WorkerSupervisor`.
    ///
    /// CONCRETE, not `Arc<dyn WorkerSupervision>`: the cohort teardown needs
    /// this supervisor's scheduler and halt registry to run
    /// `unload_all_loaded`, and its `shutdown_token()` to wake the daemon's
    /// `select!`. A trait object could reach neither.
    pub supervision: Arc<crate::supervision::WorkerSupervisor>,
    pub crypto: Arc<dyn maos_domain::ports::CryptoProvider>,
    /// Story 35.4 — host B's Workers pass the same budget start gate as `maos run`'s.
    pub budget: crate::budget_gate::BudgetGate,
    #[cfg(unix)]
    pub egress: Option<crate::egress::EgressHandle>,
}

/// What host B actually did with one inbound frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostBOutcome {
    /// The worker ran. `label` is one of `WorkerCompletion::label()`'s **six**
    /// values — the worker's real verdict, never a literal (AC3.4(a)).
    Ran {
        frame_id: [u8; 16],
        outcome_frame_id: [u8; 16],
        label: String,
    },
    /// A peer replay: the row was already journaled, so no worker ran and the
    /// process is still alive (AC3.2).
    Duplicate { frame_id: [u8; 16] },
}

/// Handle ONE inbound frame end to end: journal it, spawn host B's worker, journal
/// the worker's real outcome.
///
/// Separate from [`serve_host_b_intake`]'s loop on purpose — the two-daemon proof
/// and the unit vectors drive this directly, in-process, with typed assertions.
/// That in-process reachability is the whole reason AC1.1 moved the worker-spawn
/// surface under the library.
pub async fn handle_one_inbound(
    leg: &mut DelegationLeg,
    iac: &IacBusAdapter,
    ctx: &HostBWorkerContext,
    frame: IacFrame,
) -> Result<HostBOutcome, String> {
    let (frame_id, goal) = match leg.accept_inbound(iac, &ctx.local_host, frame).await? {
        InboundDelegation::Duplicate { frame_id } => {
            return Ok(HostBOutcome::Duplicate { frame_id })
        }
        InboundDelegation::TaskAssign { frame_id, goal, .. } => (frame_id, goal),
    };
    j1_test_cut_after_written(frame_id).await?;

    // j1-crosshost-2b AC1.5 — `run_cli_wrapper_manifest` is SYNCHRONOUS and blocks
    // for the worker's entire lifetime: `spawn_and_bridge`, then the blocking
    // `pump_to_journal` and `wait_and_finalize` on the returned bridge. Calling it
    // directly from this task would park a `multi_thread` reactor worker thread for
    // as long as a remote agent CLI takes to finish — on the daemon that also
    // serves the accept loop, the cohort pull ticker and the digest replier.
    // `spawn_blocking` moves it to the blocking pool, which is what that pool is
    // for.
    //
    // Story 16-3 (D-16-3-C) corrects this comment's last clause: the surface it
    // calls now DOES re-enter the runtime — the supervision port `block_on`s
    // `load`/`start`/`unload`/`handle_crash`. That is legal here precisely
    // BECAUSE this runs on the blocking pool and not on a reactor worker.
    let manifest_root = ctx.manifest_root.clone();
    let run = ctx.run.clone();
    let transparency_log = Arc::clone(&ctx.transparency_log);
    let capability = Arc::clone(&ctx.capability);
    let policy = Arc::clone(&ctx.policy);
    let spirit_host = ctx.spirit_host.clone();
    let enterprise_runtime = ctx.enterprise_runtime.clone();
    let enterprise_pdp_runtime = ctx.enterprise_pdp_runtime.clone();
    let remote_requested = ctx.remote_requested;
    let supervision = Arc::clone(&ctx.supervision);
    let crypto = Arc::clone(&ctx.crypto);
    let budget = ctx.budget.clone();
    #[cfg(unix)]
    let egress = ctx.egress.clone();
    let completion = tokio::task::spawn_blocking(move || {
        crate::worker_spawn::run_cli_wrapper_manifest(
            &manifest_root,
            &run,
            transparency_log,
            capability,
            policy,
            spirit_host,
            enterprise_runtime,
            enterprise_pdp_runtime.as_deref(),
            Some(goal.as_str()),
            remote_requested,
            supervision.as_ref(),
            crate::supervision::WorkerTask::Delegation { frame_id },
            crypto.as_ref(),
            &budget,
            #[cfg(unix)]
            egress.as_ref(),
        )
        // `Box<dyn Error>` is not `Send`, so it cannot cross the join. Flatten to a
        // string INSIDE the blocking closure rather than widening the error type.
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("host B worker spawn_blocking join failed: {e}"))?
    .map_err(|e| format!("host B worker run failed: {e}"))?;

    let label = completion.completion.label().to_string();
    let outcome_frame_id = leg.journal_inbound_outcome(iac, frame_id, &label).await?;
    Ok(HostBOutcome::Ran {
        frame_id,
        outcome_frame_id,
        label,
    })
}

/// Drain host B's installed intake sink until the daemon is cancelled.
///
/// A per-frame failure is LOUD and does not kill the daemon: the receiving Host
/// must keep serving its peers (manifest pulls, halt receipts, digest replies)
/// after refusing one bad frame. A `None` from `recv()` means the transport that
/// owns the sender is gone, which ends the loop.
pub async fn serve_host_b_intake(
    mut leg: DelegationLeg,
    iac: Arc<IacBusAdapter>,
    ctx: Arc<HostBWorkerContext>,
    mut intake_rx: tokio::sync::mpsc::Receiver<IacFrame>,
    cancel: tokio_util::sync::CancellationToken,
) {
    loop {
        let frame = tokio::select! {
            // §A6 review P13 — `biased;`: when cancellation and a queued frame
            // are both ready, shutdown WINS. Without it the random branch pick
            // can start another remote worker after the daemon began draining.
            biased;
            _ = cancel.cancelled() => return,
            received = intake_rx.recv() => match received {
                Some(frame) => frame,
                None => return,
            },
        };
        match handle_one_inbound(&mut leg, &iac, &ctx, frame).await {
            Ok(HostBOutcome::Ran {
                frame_id,
                label,
                outcome_frame_id,
            }) => println!(
                "{}",
                serde_json::json!({
                    "event": "host_b_delegation_served",
                    "frame_id": hex16(frame_id),
                    "outcome_frame_id": hex16(outcome_frame_id),
                    "worker_outcome": label,
                })
            ),
            Ok(HostBOutcome::Duplicate { frame_id }) => eprintln!(
                "host B intake: replayed frame_id {} already journaled — no worker spawned, \
                 process alive (j1-crosshost-2b AC3.2)",
                hex16(frame_id)
            ),
            Err(error) => eprintln!("host B intake refused a frame: {error}"),
        }
    }
}

/// Lower-hex a frame id for operator-facing events. Non-secret by construction —
/// a frame id carries no payload.
fn hex16(frame_id: [u8; 16]) -> String {
    frame_id.iter().map(|b| format!("{b:02x}")).collect()
}

/// Debug-only crash witness (`MAOS_TEST_J1_CUT_AFTER_WRITTEN=1`): after
/// `accept_inbound` durably wrote the assignment and BEFORE any Worker launch,
/// announce `j1_test_after_written` with the `frame_id`, then park for a bounded
/// time so a test can kill the process at exactly this point. If the park ever
/// times out the assignment is refused rather than started. Release builds
/// compile this to a no-op that never reads the environment.
#[cfg(debug_assertions)]
const J1_TEST_CUT_PARK: Duration = Duration::from_secs(120);

#[cfg(debug_assertions)]
async fn j1_test_cut_after_written(frame_id: [u8; 16]) -> Result<(), String> {
    use std::io::Write as _;
    if std::env::var("MAOS_TEST_J1_CUT_AFTER_WRITTEN").as_deref() != Ok("1") {
        return Ok(());
    }
    println!(
        "{}",
        serde_json::json!({
            "event": "j1_test_after_written",
            "frame_id": hex16(frame_id),
        })
    );
    let _ = std::io::stdout().flush();
    tokio::time::sleep(J1_TEST_CUT_PARK).await;
    Err(format!(
        "host B refuses to start the Worker for {}: the test cut after the durable write timed out",
        hex16(frame_id)
    ))
}

#[cfg(not(debug_assertions))]
async fn j1_test_cut_after_written(_frame_id: [u8; 16]) -> Result<(), String> {
    Ok(())
}

/// The emit/route failure [`DelegationLeg::delegate`] reports when no re-pin hold
/// takes the refusal.
fn emit_failure(error: IacBusError) -> String {
    // FOUND BY j1-crosshost-1a, owned elsewhere: FR21's gate
    // (`maos-iac/src/adapter/orchestrator_dispatch.rs`) treats ANY
    // `TaskComplete` row inside a 60s WALL-CLOCK window as a predecessor of
    // an Orchestrator `TaskAssign`. That proxy cannot tell "a follow-up
    // inside one fan-out" from "the first dispatch of a NEW process", so a
    // second `maos run` on the same data home within 60s is refused even
    // though this dispatch references nothing (`prior_distillate_ref: None`,
    // empty `scope`) — which is not the case
    // `docs-site/docs/errors/EOrchestratorDispatchRawOutput.md` describes.
    // j1-crosshost-1a was the FIRST production emitter of such a frame, so
    // it is where the false positive became reachable. It is NOT relaxed,
    // faked with a synthetic distillate, or routed around here: the gate's
    // semantics belong to Story 6.2's owners and the real fix is rung-2's
    // stable `task_id` correlation. Fail-closed and self-explaining.
    format!(
        "delegation emit/route failed: {error}\n  \
         hint: if this is EOrchestratorDispatchRawOutput, a previous run's \
         TaskComplete row is inside FR21's 60s window on this MAOS_HOME. Use a \
         fresh data home or wait out the window; see the j1-crosshost-1a dev \
         record (filed against the Epic-14 decision queue)."
    )
}

/// Story 19-7 (D-19-7-09 A) — hold on an awaiting-re-pin refusal and re-send.
///
/// Prints the consent the peer's operator must give, then re-sends `frame` — the
/// row the emit already journaled — straight through the installed router, so no
/// second emit row is written. Schedule: wait `resend_interval`, re-send, and
/// double the wait after every held re-send up to
/// [`REPIN_HOLD_RESEND_MAX_INTERVAL`] (re-sends at +1, +3, +7, +15, +31, +47 s, …
/// for the production 1 s), each wait clipped to the time left. Every held
/// re-send is refused at host B's TLS layer and journals one `ConsentRupture`
/// row there, hence the backoff; each one is echoed on stderr. Ends on the first
/// ACK, the first refusal that does not [`keeps_holding`] (a re-send's TLS
/// handshake failure to the held peer is what a live host B returns after its
/// first refusal), or when [`RepinHold::effective_timeout`] (measured from the
/// first refusal) has elapsed; no re-send starts after the deadline, and one
/// already in flight is bounded by the transport's own partition timeout.
async fn hold_for_repin(
    router: &dyn A2ARouter,
    frame: IacFrame,
    peer: &maos_spirit_abi::identity::HostId,
    hold: RepinHold,
    refusal: IacBusError,
) -> RepinHoldOutcome {
    let frame_hex = hex16(frame.frame_id);
    let nonce = hold.own_boot_nonce;
    eprintln!(
        "maos: re-pin hold — peer {} refused frame {frame_hex} as a restart of peer {FROM_HOST} \
         (this sender's boot_nonce {nonce}, decimal): {refusal}",
        peer.as_str()
    );
    eprintln!(
        "maos: re-pin hold — on host {}, the operator consents with:",
        peer.as_str()
    );
    eprintln!("maosctl a2a repin approve {FROM_HOST} --boot-nonce {nonce}");
    eprintln!(
        "maos: re-pin hold — if `maosctl a2a repin list` on host {} shows no pending entry \
         for {FROM_HOST}, this was not a restart detection (-32002 and -32004 both read 'pin \
         invalidated'): fix the [[tcp.peer_pins]] configuration instead",
        peer.as_str()
    );
    let bound = hold.effective_timeout();
    eprintln!(
        "maos: re-pin hold — re-sending the same frame with backoff from {:?} up to {:?} for up \
         to {bound:?} (host {}'s {REPIN_REQUEST_TTL:?} re-pin request lifetime caps the hold); \
         ends on ACK, a different refusal, or expiry",
        hold.resend_interval,
        REPIN_HOLD_RESEND_MAX_INTERVAL,
        peer.as_str()
    );
    // `effective_timeout` is at most `REPIN_REQUEST_TTL`, so this cannot overflow.
    let deadline = tokio::time::Instant::now() + bound;
    let mut wait = hold.resend_interval;
    let mut last = refusal;
    let mut resends: u32 = 0;
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        tokio::time::sleep(wait.min(left)).await;
        if tokio::time::Instant::now() >= deadline {
            return RepinHoldOutcome::TimedOut { resends, last };
        }
        resends = resends.saturating_add(1);
        match router.route_outbound(frame.clone(), peer).await {
            Ok(()) => {
                eprintln!(
                    "maos: re-pin hold — peer {} ACKed frame {frame_hex} on re-send {resends}; \
                     delivered",
                    peer.as_str()
                );
                return RepinHoldOutcome::Delivered;
            }
            Err(error) if keeps_holding(&error, peer.as_str()) => {
                eprintln!(
                    "maos: re-pin hold — re-send {resends} of frame {frame_hex} refused by \
                     peer {}; still holding: {error}",
                    peer.as_str()
                );
                last = error;
                wait = wait.saturating_mul(2).min(REPIN_HOLD_RESEND_MAX_INTERVAL);
            }
            Err(error) => return RepinHoldOutcome::Refused { resends, error },
        }
    }
}

/// The `developer-remote` → `orchestrator` completion frame. Same-host on both
/// ends: the completion is journaled on the founder host, so it needs no second
/// A2A hop and no second consent grant.
fn completion_frame(frame_id: [u8; 16], seq: u64, result: String) -> IacFrame {
    use maos_domain::frame::FrameAddress;
    use maos_domain::invariants::i1::IntentClass;
    use maos_domain::invariants::i13::IntentLineage;
    use maos_domain::invariants::i3::FrameOrigin;
    use maos_spirit_abi::identity::{SpiritId, SpiritRole};

    let mut to = smallvec::SmallVec::<[FrameAddress; 1]>::new();
    to.push(FrameAddress {
        spirit_id: SpiritId::from(FROM_SPIRIT),
        host_id: None,
        role: Some(SpiritRole::Orchestrator),
    });
    IacFrame {
        frame_id,
        timestamp_ns: seq,
        logical_clock: seq,
        from: FrameAddress {
            spirit_id: SpiritId::from(RECIPIENT_SPIRIT),
            host_id: None,
            role: Some(SpiritRole::Worker),
        },
        to,
        kind: FrameKind::TaskComplete,
        intent: IntentClass::Standard,
        payload: FramePayload::TaskComplete(TaskCompletePayload { result }),
        auto_marker: FrameOrigin::SpiritAuto,
        consent_envelope: None,
        intent_lineage: IntentLineage::new(vec![A2AIntent::new(
            orchestrator::DELEGATION_CONSENT_INTENT,
        )]),
    }
}

/// Story 19-6 (D-19-6-02 A) — the orphan's frame id: the delegation frame id
/// with bit 62 of its little-endian head flipped. Deterministic and reversible
/// like [`DelegationLeg::outcome_frame_id`] (bit 63) but distinct from it and
/// from every small host-A `seq`, so a second delivery of the same orphan is
/// the typed `Duplicate` and is never re-delivered.
pub fn orphan_frame_id(delegation_frame_id: [u8; 16]) -> [u8; 16] {
    let mut out = delegation_frame_id;
    out[7] ^= 0x40;
    out
}

/// Story 19-6 (D-19-6-02 A) — the kernel-sent `TaskComplete{"orphaned"}` to a
/// crashed delegation's originator. The KERNEL is the author, not the dead
/// Worker: `from` is `__kernel` (consent-gate exempt) and `auto_marker` is
/// `Kernel`, so the empty lineage is the NFR-Aud-14 kernel carve-out. Cause and
/// disposition stay in the kernel's `task.orphaned` row, joined by `task_id`.
pub fn orphan_frame(delegation_frame_id: [u8; 16], originator: &str) -> IacFrame {
    use maos_domain::frame::FrameAddress;
    use maos_spirit_abi::identity::SpiritId;

    let address = |spirit_id: &str| FrameAddress {
        spirit_id: SpiritId::from(spirit_id),
        host_id: None,
        role: None,
    };
    IacFrame {
        frame_id: orphan_frame_id(delegation_frame_id),
        timestamp_ns: maos_kernel_core::capability::cap_tokens::monotonic_now_ns(),
        logical_clock: 0,
        from: address(maos_kernel_core::iac::mailbox::KERNEL_SENDER_SPIRIT_ID),
        to: vec![address(originator)].into(),
        kind: FrameKind::TaskComplete,
        intent: maos_domain::invariants::i1::IntentClass::Standard,
        payload: FramePayload::TaskComplete(TaskCompletePayload {
            result: ORPHANED_RESULT.to_string(),
        }),
        auto_marker: maos_domain::invariants::i3::FrameOrigin::Kernel,
        consent_envelope: None,
        intent_lineage: Default::default(),
    }
}

/// Reserved bits of an assignment id's top byte: 0x80 outcome row, 0x40 orphan
/// obligation, 0x20 orphan settlement, 0x10 host A's orphan record, 0x08 host A's
/// dispatch evidence.
const RESERVED_ID_BITS: u8 = 0xF8;

/// Longest Spirit id accepted from a peer as a J1 origin.
const MAX_ORIGIN_SPIRIT_ID_LEN: usize = 64;

/// The J1 emitter configured for an authenticated origin host. Every host in this topology
/// emits delegations as the one Orchestrator Spirit [`FROM_SPIRIT`] (the id the composition
/// root constructs the emitter with); TLS authenticates the HOST, never the Spirit, so the
/// Spirit a peer may speak as is this configured identity and nothing it merely asserts.
fn configured_j1_emitter(_origin_host: &str) -> &'static str {
    FROM_SPIRIT
}

/// Whether a peer-supplied sender names an authorized J1 origin: the Orchestrator role and
/// the J1 emitter configured for the authenticated origin host, which must also be a
/// well-formed Spirit id (`[a-z0-9][a-z0-9.-]*`, bounded). The host pseudo-senders
/// (`__kernel`, `@...`), the installed Worker itself, any other well-formed id and any free
/// text are refused, so no unknown identity is persisted as an origin or later addressed.
fn authorized_j1_origin(from: &maos_domain::frame::FrameAddress) -> bool {
    from.host_id
        .as_ref()
        .is_some_and(|host| is_origin_identity(host.as_str(), from.spirit_id.as_str(), from.role))
}

fn is_origin_identity(
    origin_host: &str,
    spirit_id: &str,
    role: Option<maos_spirit_abi::identity::SpiritRole>,
) -> bool {
    role == Some(maos_spirit_abi::identity::SpiritRole::Orchestrator)
        && spirit_id == configured_j1_emitter(origin_host)
        && spirit_id.len() <= MAX_ORIGIN_SPIRIT_ID_LEN
        && spirit_id != RECIPIENT_SPIRIT
        && spirit_id
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && spirit_id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
}

/// The retry log line for one unsent notice: the assignment id and a closed class.
fn orphan_pending_line(id: [u8; 16], error: &A2AError) -> String {
    format!(
        "orphan notice for {} stays pending ({})",
        hex16(id),
        orphan_send_class(error)
    )
}

/// The closed, peer-text-free class of one failed orphan send, for logs.
fn orphan_send_class(error: &A2AError) -> &'static str {
    match error {
        A2AError::PinMismatch(_)
        | A2AError::PinInvalidated { .. }
        | A2AError::SpiritRestartDetected { .. }
        | A2AError::PeerIdentityMismatch { .. } => "pin-or-identity",
        A2AError::ConnectFailed(_)
        | A2AError::HandshakeFailed { .. }
        | A2AError::PartitionTimeout { .. }
        | A2AError::PeerIntakeTimeout { .. }
        | A2AError::Io(_) => "unreachable",
        A2AError::IntentDenied { .. }
        | A2AError::IntentDeniedAtPeer { .. }
        | A2AError::CohortConsentDenied { .. }
        | A2AError::ConsentExpired { .. }
        | A2AError::ConsentGranterMismatch { .. }
        | A2AError::ConsentUnclassified { .. }
        | A2AError::ConsentUnclassifiedAtPeer { .. } => "consent-refused",
        _ => "transport-failure",
    }
}
/// `TaskComplete` result of host B's own settlement row (never sent).
const ORPHAN_SETTLED_RESULT: &str = "orphan-receipted";
/// The first and longest waits of the deterministic orphan-notification retry.
pub const ORPHAN_RETRY_INITIAL: Duration = Duration::from_secs(1);
pub const ORPHAN_RETRY_MAX: Duration = Duration::from_secs(60);
const RECONCILE_PAGE: usize = 128;

use maos_a2a_core::router::{A2APeerRouter, DelegationOrphanPort};
use maos_a2a_core::transport::json_rpc::is_j1_orphan_notice;
use maos_domain::invariants::i3::FrameOrigin;
use maos_iac::{DelegationRoute, DelegationRowRole};
use maos_kernel_core::iac::transparency_log::FrameKind as TlKind;
use maos_spirit_abi::identity::HostId;

/// Whether an emitted frame carries the sender, one recipient and both hosts an
/// outbound routing binding is derived from. Production delegations always do;
/// the guard keeps host-less same-process frames on the ordinary emit.
fn held_route_bindable(frame: &IacFrame) -> bool {
    carries_j1_intent(frame)
        && frame.kind == FrameKind::TaskAssign
        && frame.from.host_id.is_some()
        && frame.to.len() == 1
        && frame.to[0].host_id.is_some()
}

/// Whether the frame carries exactly the existing J1 delegation consent intent.
/// Routing bindings are scoped to it; every other route behaves as before.
fn carries_j1_intent(frame: &IacFrame) -> bool {
    frame
        .consent_envelope
        .as_ref()
        .and_then(|envelope| envelope.intent_class.as_ref())
        .map(A2AIntent::as_str)
        == Some(orchestrator::DELEGATION_CONSENT_INTENT)
}

fn flip_id_byte(id: [u8; 16], mask: u8) -> [u8; 16] {
    let mut out = id;
    out[7] ^= mask;
    out
}

/// The orphan obligation's row id on host B (same as [`orphan_frame_id`]).
pub fn orphan_owed_frame_id(assignment_frame_id: [u8; 16]) -> [u8; 16] {
    orphan_frame_id(assignment_frame_id)
}

/// Host B's settlement row id: written only after the origin's durable receipt.
pub fn orphan_settled_frame_id(assignment_frame_id: [u8; 16]) -> [u8; 16] {
    flip_id_byte(assignment_frame_id, 0x20)
}

/// Host A's durable, deduplicated notice-record row id.
pub fn orphan_recorded_frame_id(assignment_frame_id: [u8; 16]) -> [u8; 16] {
    flip_id_byte(assignment_frame_id, 0x10)
}

/// The wire notice host B owes the originator: a kernel-authored
/// `TaskComplete{"orphaned"}` from `__kernel@<B host>` to the ORIGINAL sender
/// (host, Spirit, role) recorded in the ingress binding, under the existing
/// delegation consent intent — no new grant.
pub fn orphan_notice_frame(assignment_frame_id: [u8; 16], route: &DelegationRoute) -> IacFrame {
    use maos_domain::frame::{ConsentEnvelope, FrameAddress};
    use maos_spirit_abi::identity::SpiritId;

    let from = FrameAddress {
        spirit_id: SpiritId::from(maos_kernel_core::iac::mailbox::KERNEL_SENDER_SPIRIT_ID),
        host_id: Some(HostId(route.dest_host.clone())),
        role: None,
    };
    let to = FrameAddress {
        spirit_id: SpiritId::from(route.origin_spirit.as_str()),
        host_id: Some(HostId(route.origin_host.clone())),
        role: route.origin_role,
    };
    IacFrame {
        frame_id: orphan_owed_frame_id(assignment_frame_id),
        timestamp_ns: maos_kernel_core::capability::cap_tokens::monotonic_now_ns(),
        logical_clock: 0,
        from: from.clone(),
        to: vec![to].into(),
        kind: FrameKind::TaskComplete,
        intent: maos_domain::invariants::i1::IntentClass::Standard,
        payload: FramePayload::TaskComplete(TaskCompletePayload {
            result: ORPHANED_RESULT.to_string(),
        }),
        auto_marker: FrameOrigin::Kernel,
        consent_envelope: Some(ConsentEnvelope::with_fine_grained_intent(
            from,
            A2AIntent::new(orchestrator::DELEGATION_CONSENT_INTENT),
        )),
        intent_lineage: Default::default(),
    }
}

/// Host B's local-only settlement row (never transmitted).
fn orphan_settled_frame(assignment_frame_id: [u8; 16], route: &DelegationRoute) -> IacFrame {
    let mut frame = orphan_notice_frame(assignment_frame_id, route);
    frame.frame_id = orphan_settled_frame_id(assignment_frame_id);
    frame.payload = FramePayload::TaskComplete(TaskCompletePayload {
        result: ORPHAN_SETTLED_RESULT.to_string(),
    });
    frame.consent_envelope = None;
    frame
}

/// The minimal durable metadata of one journaled row, whichever store served it.
struct Seen {
    frame_id: [u8; 16],
    from_spirit_id: String,
    to_spirit_id: String,
    correlation_id: Option<String>,
    kind: TlKind,
    origin: FrameOrigin,
}

/// The row at `id`: the persistent recovery table first, then the archival log
/// (where a foreign or legacy row occupying a derived id lives).
fn seen_by_id(iac: &IacBusAdapter, id: [u8; 16]) -> Result<Option<Seen>, String> {
    let log = iac.transparency_log();
    if let Some(row) = log
        .query_delegation_recovery_by_id(id)
        .map_err(|e| format!("recovery row lookup failed: {e}"))?
    {
        return Ok(Some(Seen {
            frame_id: row.frame_id,
            from_spirit_id: row.from_spirit_id,
            to_spirit_id: row.to_spirit_id,
            correlation_id: Some(row.correlation_id),
            kind: row.kind,
            origin: row.origin,
        }));
    }
    Ok(log
        .query_frame_by_id(id)
        .map_err(|e| format!("row lookup failed: {e}"))?
        .map(|entry| Seen {
            frame_id: entry.frame_id,
            from_spirit_id: entry.from_spirit_id,
            to_spirit_id: entry.to_spirit_id,
            correlation_id: entry.correlation_id,
            kind: entry.kind,
            origin: entry.origin,
        }))
}

/// The persisted ingress route of an accepted assignment, if it has one.
fn ingress_route(iac: &IacBusAdapter, id: [u8; 16]) -> Result<Option<DelegationRoute>, String> {
    Ok(seen_by_id(iac, id)?.and_then(|row| {
        match row
            .correlation_id
            .as_deref()
            .and_then(DelegationRoute::parse)
        {
            Some((DelegationRowRole::Ingress, route)) if row.kind == TlKind::TaskAssign => {
                Some(route)
            }
            _ => None,
        }
    }))
}

enum Occupancy {
    Free,
    Match,
    Foreign,
}

/// Whether the row at `id` is exactly the kernel orphan-protocol row of `role`
/// on `route`. Anything else occupying the id is `Foreign` and never settled on.
fn occupancy(
    iac: &IacBusAdapter,
    id: [u8; 16],
    role: DelegationRowRole,
    route: &DelegationRoute,
) -> Result<Occupancy, String> {
    let Some(entry) = seen_by_id(iac, id)? else {
        return Ok(Occupancy::Free);
    };
    let exact = entry.frame_id == id
        && entry.kind == TlKind::TaskComplete
        && entry.origin == FrameOrigin::Kernel
        && entry
            .correlation_id
            .as_deref()
            .and_then(DelegationRoute::parse)
            == Some((role, route.clone()));
    Ok(if exact {
        Occupancy::Match
    } else {
        Occupancy::Foreign
    })
}

enum RealOutcome {
    Absent,
    Real,
    Foreign,
}

/// Whether host B's derived outcome id holds a genuine Worker verdict (any
/// label, success or not): a spirit-authored `TaskComplete` from the assignment's
/// destination Spirit to its originator. With a route the row must either carry
/// the exact typed `WorkerOutcome` association or be an exactly matching legacy
/// (unbound) outcome; without one only the legacy J1 shape counts.
fn real_outcome(
    iac: &IacBusAdapter,
    assignment_id: [u8; 16],
    route: Option<&DelegationRoute>,
) -> Result<RealOutcome, String> {
    let id = DelegationLeg::outcome_frame_id(assignment_id);
    let Some(row) = seen_by_id(iac, id)? else {
        return Ok(RealOutcome::Absent);
    };
    let (from, to) = match route {
        Some(route) => (route.dest_spirit.as_str(), route.origin_spirit.as_str()),
        None => (RECIPIENT_SPIRIT, FROM_SPIRIT),
    };
    let association_ok = match row.correlation_id.as_deref() {
        // A bound (route) ingress accepts ONLY the exact typed `WorkerOutcome`
        // association; an unbound row is a genuine verdict solely for legacy ingress.
        None => route.is_none(),
        Some(correlation) => route.is_some_and(|route| {
            DelegationRoute::parse(correlation)
                == Some((DelegationRowRole::WorkerOutcome, route.clone()))
        }),
    };
    let real = row.frame_id == id
        && row.kind == TlKind::TaskComplete
        && row.from_spirit_id == from
        && row.to_spirit_id == to
        && row.origin == FrameOrigin::SpiritAuto
        && association_ok;
    Ok(if real {
        RealOutcome::Real
    } else {
        RealOutcome::Foreign
    })
}

/// One owed orphan notification: the original assignment and its authenticated
/// route, read back from the ingress binding persisted at acceptance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingOrphan {
    pub assignment_id: [u8; 16],
    pub route: DelegationRoute,
}

/// What the host-B boot scan found. Only `pending` retains ids (it is the retry
/// work list); every other bucket is a count, and ids that need operator
/// attention are logged to stderr when classified, so the report stays bounded.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct OrphanReconcileReport {
    /// Owed and not yet settled against a persisted origin receipt.
    pub pending: Vec<PendingOrphan>,
    /// Obligations this scan newly journaled.
    pub newly_owed: usize,
    /// Already settled in an earlier boot.
    pub settled: usize,
    /// A genuine Worker verdict (any label) exists: left alone.
    pub real_outcomes: usize,
    /// Bound evidence that cannot be resolved without guessing: reserved-id
    /// collisions, an unparsable binding, or a foreign row occupying a derived
    /// id. Never settled and never replayed.
    pub unresolved: usize,
    /// REPORT-ONLY: plausible pre-upgrade J1 assignments (no binding,
    /// historical `spirit_pid == 0`, exact worker recipient) with no genuine
    /// legacy outcome. No route is guessed; nothing is journaled or sent.
    pub legacy_unresolved: usize,
    /// REPORT-ONLY: plausible legacy assignments with a genuine legacy outcome.
    pub legacy_real_outcomes: usize,
}

impl OrphanReconcileReport {
    fn unresolved(&mut self, id: [u8; 16], why: &str) {
        self.unresolved += 1;
        eprintln!("orphan reconcile: {} unresolved: {why}", hex16(id));
    }
}

/// Host B boot scan (run BEFORE the first live intake). Pages the persistent
/// ingress records of earlier boots; for each with no genuine Worker outcome,
/// durably journals the orphan obligation (idempotent on the derived id) and
/// reports it pending until a settlement row exists. It never re-executes work
/// and never writes over a real outcome. With `report_legacy`, a separate
/// report-only pass counts plausible pre-upgrade rows (see
/// [`OrphanReconcileReport::legacy_unresolved`]).
pub fn reconcile_inbound_orphans(
    iac: &IacBusAdapter,
    local_host: &HostId,
    report_legacy: bool,
) -> Result<OrphanReconcileReport, String> {
    let log = iac.transparency_log();
    let current_boot = log.boot_nonce();
    let mut report = OrphanReconcileReport::default();
    let mut cursor: Option<i64> = None;
    loop {
        let page = log
            .query_delegation_recovery_page("ingress", cursor, RECONCILE_PAGE)
            .map_err(|e| format!("orphan boot scan failed: {e}"))?;
        let Some(last) = page.last() else { break };
        cursor = Some(last.insertion_id);
        let full = page.len() >= RECONCILE_PAGE;
        for row in page {
            if row.boot_nonce == current_boot {
                continue;
            }
            let id = row.frame_id;
            let route = match DelegationRoute::parse(&row.correlation_id) {
                Some((DelegationRowRole::Ingress, route))
                    if route.dest_spirit == RECIPIENT_SPIRIT
                        && route.dest_host == local_host.as_str()
                        && row.to_spirit_id == RECIPIENT_SPIRIT =>
                {
                    if !is_origin_identity(
                        &route.origin_host,
                        &route.origin_spirit,
                        route.origin_role,
                    ) {
                        report.unresolved(id, "ingress origin is not an authorized J1 origin");
                        continue;
                    }
                    route
                }
                Some((DelegationRowRole::Ingress, _)) => continue,
                _ => {
                    report.unresolved(id, "unparsable ingress binding");
                    continue;
                }
            };
            classify_inbound(iac, id, route, &mut report)?;
        }
        if !full {
            break;
        }
    }
    let canonical_legacy_receiver = local_host.0 == TO_HOST;
    if report_legacy || canonical_legacy_receiver {
        scan_legacy_inbound(iac, current_boot, canonical_legacy_receiver, &mut report)?;
    }
    Ok(report)
}

/// Report historical J1 assignments and retain dedupe evidence only on the
/// canonical legacy receiver, including when its Worker manifest is absent.
fn scan_legacy_inbound(
    iac: &IacBusAdapter,
    current_boot: u64,
    retain_legacy_ids: bool,
    report: &mut OrphanReconcileReport,
) -> Result<(), String> {
    use maos_kernel_core::iac::FrameFilter;
    let log = iac.transparency_log();
    let mut cursor: Option<(u64, [u8; 16])> = None;
    loop {
        let page = log
            .query_frames(FrameFilter {
                kind: Some(TlKind::TaskAssign),
                limit: Some(RECONCILE_PAGE),
                cursor_timestamp_ns: cursor.map(|c| c.0),
                cursor_frame_id: cursor.map(|c| c.1),
                ..Default::default()
            })
            .map_err(|e| format!("legacy orphan scan failed: {e}"))?;
        let Some(last) = page.last() else { break };
        cursor = Some((last.timestamp_ns, last.frame_id));
        let full = page.len() >= RECONCILE_PAGE;
        for entry in &page {
            if entry.correlation_id.is_some()
                || entry.spirit_pid != 0
                || entry.to_spirit_id != RECIPIENT_SPIRIT
                || entry.boot_nonce == current_boot
            {
                continue;
            }
            // Only the canonical pre-upgrade J1 shape may migrate its dedupe
            // evidence, and only as an ID-only entry: no host or route is
            // guessed from the stored body, and no orphan is made. Retention
            // is independent of any outcome and of the caller's worker
            // manifest, so the next run cannot replay after the segment expires.
            if retain_legacy_ids
                && entry.from_spirit_id == FROM_SPIRIT
                && entry.intent == "standard"
                && entry.origin == FrameOrigin::SpiritAuto
                && entry.frame_id[7] & RESERVED_ID_BITS == 0
            {
                log.retain_unbound_legacy_delegation(entry)
                    .map_err(|e| format!("legacy delegation retention failed: {e}"))?;
            }
            match real_outcome(iac, entry.frame_id, None)? {
                RealOutcome::Real => report.legacy_real_outcomes += 1,
                RealOutcome::Absent | RealOutcome::Foreign => {
                    report.legacy_unresolved += 1;
                    eprintln!(
                        "orphan reconcile: legacy assignment {} has no genuine outcome and no \
                         provable origin (report only)",
                        hex16(entry.frame_id)
                    );
                }
            }
        }
        if !full {
            break;
        }
    }
    Ok(())
}

fn classify_inbound(
    iac: &IacBusAdapter,
    id: [u8; 16],
    route: DelegationRoute,
    report: &mut OrphanReconcileReport,
) -> Result<(), String> {
    if id[7] & RESERVED_ID_BITS != 0 {
        report.unresolved(id, "reserved-id collision");
        return Ok(());
    }
    match real_outcome(iac, id, Some(&route))? {
        RealOutcome::Real => {
            report.real_outcomes += 1;
            return Ok(());
        }
        RealOutcome::Foreign => {
            report.unresolved(id, "foreign row occupies the outcome id");
            return Ok(());
        }
        RealOutcome::Absent => {}
    }
    let owed_id = orphan_owed_frame_id(id);
    match occupancy(iac, owed_id, DelegationRowRole::OrphanOwed, &route)? {
        Occupancy::Match => {}
        Occupancy::Foreign => {
            report.unresolved(id, "foreign row occupies the obligation id");
            return Ok(());
        }
        Occupancy::Free => {
            let written = iac
                .journal_delegation_orphan_row(
                    DelegationRowRole::OrphanOwed,
                    &orphan_notice_frame(id, &route),
                    &route,
                )
                .map_err(|e| format!("orphan obligation journal failed: {e}"))?;
            match written {
                FrameRowWrite::Written => report.newly_owed += 1,
                FrameRowWrite::Duplicate => {
                    if !matches!(
                        occupancy(iac, owed_id, DelegationRowRole::OrphanOwed, &route)?,
                        Occupancy::Match
                    ) {
                        report.unresolved(id, "foreign row occupies the obligation id");
                        return Ok(());
                    }
                }
            }
        }
    }
    match occupancy(
        iac,
        orphan_settled_frame_id(id),
        DelegationRowRole::OrphanSettled,
        &route,
    )? {
        Occupancy::Match => report.settled += 1,
        Occupancy::Foreign => report.unresolved(id, "foreign row occupies the settlement id"),
        Occupancy::Free => report.pending.push(PendingOrphan {
            assignment_id: id,
            route,
        }),
    }
    Ok(())
}

/// How one owed notification ended in a delivery pass.
enum Resolution {
    /// Sent, ACKed and the settlement row journaled.
    Settled,
    /// A genuine Worker outcome exists, so no orphan notice is owed.
    Superseded,
    /// A foreign row occupies the outcome id: neither settled nor superseded.
    Unresolved,
}

async fn deliver_pass(
    router: &dyn A2APeerRouter,
    iac: &IacBusAdapter,
    pending: &[PendingOrphan],
    cancel: &tokio_util::sync::CancellationToken,
) -> Vec<([u8; 16], Resolution)> {
    let mut done = Vec::new();
    for owed in pending {
        if cancel.is_cancelled() {
            break;
        }
        let id = owed.assignment_id;
        match real_outcome(iac, id, Some(&owed.route)) {
            Ok(RealOutcome::Absent) => {}
            Ok(RealOutcome::Real) => {
                done.push((id, Resolution::Superseded));
                continue;
            }
            Ok(RealOutcome::Foreign) => {
                done.push((id, Resolution::Unresolved));
                continue;
            }
            Err(error) => {
                eprintln!("orphan delivery {}: {error}", hex16(id));
                continue;
            }
        }
        // Classify the settlement slot BEFORE sending: a foreign occupant can
        // never be settled on, so sending would repeat forever for nothing; a
        // lookup error is transient and neither sends nor settles this pass.
        let settled_id = orphan_settled_frame_id(id);
        match occupancy(
            iac,
            settled_id,
            DelegationRowRole::OrphanSettled,
            &owed.route,
        ) {
            Ok(Occupancy::Match) => {
                done.push((id, Resolution::Settled));
                continue;
            }
            Ok(Occupancy::Foreign) => {
                eprintln!(
                    "orphan settlement id for {} is occupied by a foreign row; not sending",
                    hex16(id)
                );
                done.push((id, Resolution::Unresolved));
                continue;
            }
            Ok(Occupancy::Free) => {}
            Err(error) => {
                eprintln!("orphan settlement lookup {}: {error}", hex16(id));
                continue;
            }
        }
        let peer = HostId(owed.route.origin_host.clone());
        // Cancellation aborts the in-flight send rather than waiting it out.
        let sent = tokio::select! {
            biased;
            _ = cancel.cancelled() => None,
            sent = router.route_outbound(orphan_notice_frame(id, &owed.route), &peer) => Some(sent),
        };
        let Some(sent) = sent else { break };
        // `Ok` is the transport's verified durable-receipt success: it is only
        // returned for the dedicated orphan response carrying the receipt id
        // derived from THIS notice. Any other outcome keeps the obligation owed.
        if let Err(error) = sent {
            // Closed class + assignment id only: the error may embed peer- or
            // transport-supplied text that must never reach a log.
            eprintln!("{}", orphan_pending_line(id, &error));
            continue;
        }
        match iac.journal_delegation_orphan_row(
            DelegationRowRole::OrphanSettled,
            &orphan_settled_frame(id, &owed.route),
            &owed.route,
        ) {
            Ok(FrameRowWrite::Written) => done.push((id, Resolution::Settled)),
            Ok(FrameRowWrite::Duplicate) => {
                match occupancy(
                    iac,
                    settled_id,
                    DelegationRowRole::OrphanSettled,
                    &owed.route,
                ) {
                    Ok(Occupancy::Match) => done.push((id, Resolution::Settled)),
                    Ok(Occupancy::Foreign) => {
                        eprintln!(
                            "orphan settlement id for {} is occupied by a foreign row",
                            hex16(id)
                        );
                        done.push((id, Resolution::Unresolved));
                    }
                    Ok(Occupancy::Free) | Err(_) => eprintln!(
                        "orphan settlement for {} could not be confirmed; stays pending",
                        hex16(id)
                    ),
                }
            }
            Err(error) => eprintln!(
                "orphan settlement journal for {} failed: {error}",
                hex16(id)
            ),
        }
    }
    done
}

/// One delivery pass over owed notices. A notice is sent over the existing
/// authenticated transport (the distinct orphan method); only an ACK — which the
/// receiver gives solely after its own persisted, deduplicated record — lets this
/// journal the settlement row. Returns the assignment ids no longer owed
/// (settled, or superseded by a genuine outcome that appeared); an id whose
/// outcome slot is held by a foreign row is NOT returned. Failures leave the
/// obligation pending; nothing here touches the Worker or the TaskAssign.
pub async fn deliver_pending_orphans_once(
    router: &dyn A2APeerRouter,
    iac: &IacBusAdapter,
    pending: &[PendingOrphan],
) -> Vec<[u8; 16]> {
    deliver_pass(
        router,
        iac,
        pending,
        &tokio_util::sync::CancellationToken::new(),
    )
    .await
    .into_iter()
    .filter_map(|(id, resolution)| match resolution {
        Resolution::Settled | Resolution::Superseded => Some(id),
        Resolution::Unresolved => None,
    })
    .collect()
}

/// Retry owed notices with a deterministic doubling wait (1 s … 60 s) until all
/// are resolved or the daemon is cancelled (which also aborts an in-flight
/// send). Unreachable origin, policy refusal and a not-yet-upgraded origin all
/// just keep the obligation pending. Only a real settlement is reported as
/// `host_b_orphan_notice_settled`; a foreign outcome row is reported as
/// unresolved and dropped from the retry set without being settled.
pub async fn serve_orphan_retry(
    router: Arc<dyn A2APeerRouter>,
    iac: Arc<IacBusAdapter>,
    mut pending: Vec<PendingOrphan>,
    cancel: tokio_util::sync::CancellationToken,
) {
    let mut delay = ORPHAN_RETRY_INITIAL;
    while !pending.is_empty() {
        let done = deliver_pass(router.as_ref(), &iac, &pending, &cancel).await;
        for (id, resolution) in &done {
            let event = match resolution {
                Resolution::Settled => "host_b_orphan_notice_settled",
                Resolution::Superseded => "host_b_orphan_notice_superseded",
                Resolution::Unresolved => "host_b_orphan_notice_unresolved",
            };
            println!(
                "{}",
                serde_json::json!({
                    "event": event,
                    "frame_id": hex16(*id),
                })
            );
        }
        let finished: std::collections::HashSet<[u8; 16]> =
            done.iter().map(|(id, _)| *id).collect();
        pending.retain(|owed| !finished.contains(&owed.assignment_id));
        if pending.is_empty() || cancel.is_cancelled() {
            return;
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return,
            _ = tokio::time::sleep(delay) => {}
        }
        delay = (delay * 2).min(ORPHAN_RETRY_MAX);
    }
}

/// Host A's receiver for the J1 orphan notice (installed on the cohort daemon's
/// router). `record` runs only after the router's full authenticated admission
/// and matches the notice against EXACTLY one persisted outgoing assignment.
pub struct DelegationOrphanReceiver {
    // The transport's accept task can outlive the root that owns the audit
    // writer. Keep no audit sender alive while idle or shutting down.
    iac: std::sync::Weak<IacBusAdapter>,
    local_host: HostId,
}

impl DelegationOrphanReceiver {
    pub fn new(iac: &Arc<IacBusAdapter>, local_host: HostId) -> Self {
        Self {
            iac: Arc::downgrade(iac),
            local_host,
        }
    }
}

impl DelegationOrphanPort for DelegationOrphanReceiver {
    fn record(&self, verified_peer: &HostId, frame: &IacFrame) -> Result<[u8; 16], String> {
        if !is_j1_orphan_notice(frame) {
            return Err("not a J1 orphan notice".into());
        }
        // The same exact intent the original delegation used; no other grant.
        if frame
            .consent_envelope
            .as_ref()
            .and_then(|envelope| envelope.intent_class.as_ref())
            .map(A2AIntent::as_str)
            != Some(orchestrator::DELEGATION_CONSENT_INTENT)
        {
            return Err("notice does not carry the delegation consent intent".into());
        }
        let assignment_id = flip_id_byte(frame.frame_id, 0x40);
        if assignment_id[7] & RESERVED_ID_BITS != 0
            || orphan_owed_frame_id(assignment_id) != frame.frame_id
        {
            return Err("notice id is not a derived orphan id".into());
        }
        let iac = self
            .iac
            .upgrade()
            .ok_or("orphan journal is shutting down")?;
        let row = seen_by_id(&iac, assignment_id)?
            .ok_or("no persisted outgoing assignment for this notice")?;
        let (role, route) = row
            .correlation_id
            .as_deref()
            .and_then(DelegationRoute::parse)
            .ok_or("the persisted assignment carries no routing binding")?;
        if row.kind != TlKind::TaskAssign
            || role != DelegationRowRole::Outgoing
            || row.from_spirit_id != route.origin_spirit
            || row.to_spirit_id != route.dest_spirit
        {
            return Err("persisted row is not the outgoing assignment".into());
        }
        // The audit intent never authorizes a receipt: the assignment must also carry
        // the durable evidence that it passed local admission and reached the transport.
        if !dispatch_evidence_matches(&iac, assignment_id, &route)? {
            return Err("the outgoing assignment has no dispatch evidence".into());
        }
        let [to] = frame.to.as_slice() else {
            return Err("notice must address exactly one recipient".into());
        };
        // The receipt is recorded only by the host that originated the
        // assignment: the configured identity, the persisted route's originator
        // and the notice's addressed host must all agree (an audit DB reopened
        // under another identity never produces a receipt).
        if self.local_host.as_str() != route.origin_host
            || to.host_id.as_ref() != Some(&self.local_host)
        {
            return Err("notice is not addressed to this host's originated assignment".into());
        }
        let exact = verified_peer.as_str() == route.dest_host
            && frame.from.host_id.as_ref().map(HostId::as_str) == Some(route.dest_host.as_str())
            && to.spirit_id.as_str() == route.origin_spirit
            && to.host_id.as_ref().map(HostId::as_str) == Some(route.origin_host.as_str())
            && to.role == route.origin_role;
        if !exact {
            return Err("notice does not match the assignment's expected peer/originator".into());
        }
        let mut record = frame.clone();
        record.frame_id = orphan_recorded_frame_id(assignment_id);
        match iac
            .journal_delegation_orphan_row(DelegationRowRole::OrphanRecorded, &record, &route)
            .map_err(|e| format!("notice record failed: {e}"))?
        {
            FrameRowWrite::Written => {
                // Immediate application visibility on the first durable write
                // only; a duplicate ACK never re-emits. Ids and the originator
                // name only — no goal or content.
                println!(
                    "{}",
                    serde_json::json!({
                        "event": "task.orphaned",
                        "frame_id": hex16(assignment_id),
                        "originator": route.origin_spirit,
                    })
                );
                Ok(record.frame_id)
            }
            FrameRowWrite::Duplicate => match occupancy(
                &iac,
                record.frame_id,
                DelegationRowRole::OrphanRecorded,
                &route,
            )? {
                Occupancy::Match => Ok(record.frame_id),
                _ => Err("the notice-record id is occupied by a different row".into()),
            },
        }
    }
}

/// Whether the assignment's `Dispatched` evidence row exists on exactly `route`.
fn dispatch_evidence_matches(
    iac: &IacBusAdapter,
    assignment_id: [u8; 16],
    route: &DelegationRoute,
) -> Result<bool, String> {
    let id = maos_iac::adapter::dispatched_frame_id(assignment_id);
    Ok(seen_by_id(iac, id)?.is_some_and(|row| {
        row.frame_id == id
            && row.kind == TlKind::TaskAssign
            && row.from_spirit_id == route.origin_spirit
            && row.to_spirit_id == route.dest_spirit
            && row
                .correlation_id
                .as_deref()
                .and_then(DelegationRoute::parse)
                == Some((DelegationRowRole::Dispatched, route.clone()))
    }))
}

/// The original assignment ids of every orphan receipt persisted in the
/// authenticated origin inbox of `spirit_id` on `local_host` (read-only; nothing
/// is executed, sent or written). A row counts only when it is exactly host A's
/// durable kernel receipt: a recorded-role binding whose route originator is
/// `spirit_id` on `local_host` (a journal reopened under another host identity
/// never presents the earlier host's receipts as its own), whose id is the
/// derived recorded id of the assignment, addressed to that originator, and
/// whose persisted outgoing assignment carries the same route. Each assignment
/// appears once, in insertion order.
pub fn visit_originator_orphan_receipts(
    iac: &IacBusAdapter,
    local_host: &HostId,
    spirit_id: &str,
    mut visit: impl FnMut([u8; 16]),
) -> Result<(), String> {
    let log = iac.transparency_log();
    let mut cursor: Option<i64> = None;
    loop {
        let page = log
            .query_delegation_recovery_page("recorded", cursor, RECONCILE_PAGE)
            .map_err(|e| format!("orphan inbox scan failed: {e}"))?;
        let Some(last) = page.last() else { break };
        cursor = Some(last.insertion_id);
        let full = page.len() >= RECONCILE_PAGE;
        for row in page {
            let Some((DelegationRowRole::OrphanRecorded, route)) =
                DelegationRoute::parse(&row.correlation_id)
            else {
                continue;
            };
            let assignment_id = flip_id_byte(row.frame_id, 0x10);
            if route.origin_host != local_host.as_str()
                || route.origin_spirit != spirit_id
                || assignment_id[7] & RESERVED_ID_BITS != 0
                || orphan_recorded_frame_id(assignment_id) != row.frame_id
                || row.kind != TlKind::TaskComplete
                || row.origin != FrameOrigin::Kernel
                || row.to_spirit_id != route.origin_spirit
            {
                continue;
            }
            let outgoing = seen_by_id(iac, assignment_id)?.is_some_and(|assignment| {
                assignment.kind == TlKind::TaskAssign
                    && assignment
                        .correlation_id
                        .as_deref()
                        .and_then(DelegationRoute::parse)
                        == Some((DelegationRowRole::Outgoing, route.clone()))
            }) && dispatch_evidence_matches(iac, assignment_id, &route)?;
            if outgoing {
                visit(assignment_id);
            }
        }
        if !full {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use maos_iac::adapter::metrics::IacRtMetrics;
    use maos_kernel_core::iac::TransparencyLogAdapter;
    use maos_spirit_abi::identity::SpiritRole;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct FakeRouter {
        sends: AtomicUsize,
        ok: bool,
    }

    #[async_trait::async_trait]
    impl A2APeerRouter for FakeRouter {
        async fn route_outbound(&self, _frame: IacFrame, _peer: &HostId) -> Result<(), A2AError> {
            self.sends.fetch_add(1, Ordering::SeqCst);
            if self.ok {
                Ok(())
            } else {
                Err(A2AError::TransportFailed(
                    "no valid durable receipt".to_string(),
                ))
            }
        }

        async fn handle_intake(
            &self,
            request: maos_a2a_core::A2AJsonRpcRequest,
        ) -> maos_a2a_core::A2AJsonRpcResponse {
            maos_a2a_core::A2AJsonRpcResponse::nack(request.id, -32099, "unused")
        }
    }

    fn route() -> DelegationRoute {
        DelegationRoute {
            origin_host: FROM_HOST.to_string(),
            origin_spirit: FROM_SPIRIT.to_string(),
            origin_role: Some(SpiritRole::Orchestrator),
            dest_host: TO_HOST.to_string(),
            dest_spirit: RECIPIENT_SPIRIT.to_string(),
            dest_role: Some(SpiritRole::Worker),
        }
    }

    fn fixture() -> (tempfile::TempDir, IacBusAdapter) {
        maos_kernel_core::capability::cap_tokens::init_monotonic_base();
        let dir = tempfile::tempdir().expect("tempdir");
        let log = Arc::new(
            TransparencyLogAdapter::open(&dir.path().join("tl.sqlite"), 7).expect("open log"),
        );
        let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
        (dir, IacBusAdapter::new(mailbox, log))
    }

    fn pending(id: [u8; 16]) -> Vec<PendingOrphan> {
        vec![PendingOrphan {
            assignment_id: id,
            route: route(),
        }]
    }

    #[tokio::test]
    async fn failed_send_keeps_the_obligation_pending_without_settling() {
        let (_dir, iac) = fixture();
        let id = [3u8; 16];
        let router = FakeRouter {
            sends: AtomicUsize::new(0),
            ok: false,
        };
        let done = deliver_pending_orphans_once(&router, &iac, &pending(id)).await;
        assert!(done.is_empty());
        assert_eq!(router.sends.load(Ordering::SeqCst), 1);
        assert!(matches!(
            occupancy(
                &iac,
                orphan_settled_frame_id(id),
                DelegationRowRole::OrphanSettled,
                &route()
            ),
            Ok(Occupancy::Free)
        ));
    }

    #[tokio::test]
    async fn foreign_settlement_occupant_is_unresolved_and_never_sent() {
        let (_dir, iac) = fixture();
        let id = [4u8; 16];
        // A row of a different protocol role squats on the settlement id.
        let mut squatter = orphan_notice_frame(id, &route());
        squatter.frame_id = orphan_settled_frame_id(id);
        iac.journal_delegation_orphan_row(DelegationRowRole::OrphanOwed, &squatter, &route())
            .expect("seed foreign occupant");
        let router = FakeRouter {
            sends: AtomicUsize::new(0),
            ok: true,
        };
        let done = deliver_pass(
            &router,
            &iac,
            &pending(id),
            &tokio_util::sync::CancellationToken::new(),
        )
        .await;
        assert!(matches!(done.as_slice(), [(got, Resolution::Unresolved)] if *got == id));
        assert_eq!(router.sends.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn verified_send_settles_once_and_is_not_resent() {
        let (_dir, iac) = fixture();
        let id = [5u8; 16];
        let router = FakeRouter {
            sends: AtomicUsize::new(0),
            ok: true,
        };
        assert_eq!(
            deliver_pending_orphans_once(&router, &iac, &pending(id)).await,
            vec![id]
        );
        assert_eq!(
            deliver_pending_orphans_once(&router, &iac, &pending(id)).await,
            vec![id]
        );
        assert_eq!(router.sends.load(Ordering::SeqCst), 1);
    }

    async fn inbound_refusal_journals_nothing(mutate: impl FnOnce(&mut IacFrame)) {
        inbound_refusal_journals_nothing_on(TO_HOST, mutate).await;
    }

    #[tokio::test]
    async fn j1_inbound_addressed_to_another_local_host_is_refused_before_journaling() {
        inbound_refusal_journals_nothing_on("some-other-host", |_| {}).await;
    }

    async fn inbound_refusal_journals_nothing_on(local: &str, mutate: impl FnOnce(&mut IacFrame)) {
        let (_dir, iac) = fixture();
        let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
        let mut leg = DelegationLeg::install(
            mailbox,
            &A2AIntent::new(orchestrator::DELEGATION_CONSENT_INTENT),
        )
        .await
        .expect("install leg");
        let emitter = orchestrator::Orchestrator::new(FROM_SPIRIT);
        let payload = emitter.build_task_assign("goal", "exit 0", None);
        let mut frame = emitter
            .assign_frame_remote(
                9,
                0xA11CE,
                RECIPIENT_SPIRIT,
                SpiritRole::Worker,
                payload,
                maos_domain::invariants::i13::IntentLineage::new(vec![A2AIntent::new(
                    orchestrator::DELEGATION_CONSENT_INTENT,
                )]),
                TO_HOST,
                FROM_HOST,
                A2AIntent::new(orchestrator::DELEGATION_CONSENT_INTENT),
            )
            .expect("frame");
        mutate(&mut frame);
        let id = frame.frame_id;
        let local_host = HostId(local.to_string());
        assert!(leg.accept_inbound(&iac, &local_host, frame).await.is_err());
        assert!(iac
            .transparency_log()
            .query_frame_by_id(id)
            .expect("lookup")
            .is_none());
    }

    #[tokio::test]
    async fn j1_inbound_without_explicit_host_is_refused_before_journaling() {
        inbound_refusal_journals_nothing(|frame| frame.to[0].host_id = None).await;
    }

    #[tokio::test]
    async fn j1_inbound_with_wrong_role_is_refused_before_journaling() {
        inbound_refusal_journals_nothing(|frame| frame.to[0].role = Some(SpiritRole::Orchestrator))
            .await;
    }

    #[tokio::test]
    async fn j1_inbound_with_two_recipients_is_refused_before_journaling() {
        inbound_refusal_journals_nothing(|frame| {
            let extra = frame.to[0].clone();
            frame.to.push(extra);
        })
        .await;
    }

    #[tokio::test]
    async fn j1_inbound_with_mismatched_kind_is_refused_before_journaling() {
        inbound_refusal_journals_nothing(|frame| frame.kind = FrameKind::TaskComplete).await;
    }

    #[tokio::test]
    async fn legacy_scan_retains_canonical_shape_without_orphaning_it() {
        let (dir, first) = fixture();
        let id = [6u8; 16];
        first
            .transparency_log()
            .insert_frame_event_with_id(
                Some(id),
                TlKind::TaskAssign,
                0,
                FROM_SPIRIT,
                RECIPIENT_SPIRIT,
                None,
                "standard",
                b"legacy",
                FrameOrigin::SpiritAuto,
            )
            .into_inner();
        drop(first);
        let log = Arc::new(
            TransparencyLogAdapter::open(&dir.path().join("tl.sqlite"), 8).expect("reopen log"),
        );
        let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
        let iac = IacBusAdapter::new(mailbox, log);
        let report =
            reconcile_inbound_orphans(&iac, &HostId(TO_HOST.to_string()), false).expect("scan");
        assert_eq!(report.legacy_unresolved, 1);
        assert_eq!(report.newly_owed, 0);
        assert!(report.pending.is_empty());
        let claim = iac
            .transparency_log()
            .query_delegation_recovery_by_id(id)
            .expect("query dedupe claim")
            .expect("legacy assignment must remain reserved");
        assert!(claim.correlation_id.is_empty(), "legacy claim has no route");
    }

    // ── Story 26.2 — boot-reconciliation DECISIONS, in-process ─────────────
    //
    // The vectors below drive the real receiver acceptance (`accept_inbound`)
    // in "boot 7", reopen the same audit file as "boot 8" (a restart), and
    // read what `reconcile_inbound_orphans` decides. Nothing is spawned: no
    // Worker, container or network. They prove the decisions fail closed; the
    // signed-T3 `two_host_delegation_2b` witnesses own the real kill cuts.
    // Each names the one-line plant of `classify_inbound` /
    // `reconcile_inbound_orphans` that turns it red (plan: "planted-red
    // vectors").

    fn j1_assignment(seq: u64) -> IacFrame {
        let emitter = orchestrator::Orchestrator::new(FROM_SPIRIT);
        let payload = emitter.build_task_assign("goal", "exit 0", None);
        emitter
            .assign_frame_remote(
                seq,
                0xA11CE,
                RECIPIENT_SPIRIT,
                SpiritRole::Worker,
                payload,
                maos_domain::invariants::i13::IntentLineage::new(vec![A2AIntent::new(
                    orchestrator::DELEGATION_CONSENT_INTENT,
                )]),
                TO_HOST,
                FROM_HOST,
                A2AIntent::new(orchestrator::DELEGATION_CONSENT_INTENT),
            )
            .expect("frame")
    }

    fn local_host() -> HostId {
        HostId(TO_HOST.to_string())
    }

    /// Boot 7: the receiver durably accepts one J1 assignment through the
    /// real intake and (optionally) journals a real Worker verdict, then
    /// stops before anything else happens.
    async fn accepted_in_boot_7(
        seq: u64,
        verdict: Option<&str>,
    ) -> (tempfile::TempDir, IacBusAdapter, [u8; 16]) {
        maos_kernel_core::capability::cap_tokens::init_monotonic_base();
        let dir = tempfile::tempdir().expect("tempdir");
        let log = Arc::new(
            TransparencyLogAdapter::open(&dir.path().join("tl.sqlite"), 7).expect("open log"),
        );
        let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
        let iac = IacBusAdapter::new(Arc::clone(&mailbox), log);
        let mut leg = DelegationLeg::install(
            mailbox,
            &A2AIntent::new(orchestrator::DELEGATION_CONSENT_INTENT),
        )
        .await
        .expect("install leg");
        let frame = j1_assignment(seq);
        let id = frame.frame_id;
        let accepted = leg
            .accept_inbound(&iac, &local_host(), frame)
            .await
            .expect("real intake accepts the assignment");
        assert!(matches!(
            accepted,
            InboundDelegation::TaskAssign { frame_id, .. } if frame_id == id
        ));
        if let Some(label) = verdict {
            leg.journal_inbound_outcome(&iac, id, label)
                .await
                .expect("journal the real verdict");
        }
        (dir, iac, id)
    }

    /// Stop the receiver and boot it again under `nonce` over the same audit file.
    fn restarted(dir: &tempfile::TempDir, previous: IacBusAdapter, nonce: u64) -> IacBusAdapter {
        drop(previous);
        let log = Arc::new(
            TransparencyLogAdapter::open(&dir.path().join("tl.sqlite"), nonce).expect("reopen log"),
        );
        IacBusAdapter::new(Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new()))), log)
    }

    /// PLANTS (each turns this red): `classify_inbound` returns before
    /// journaling the obligation (`newly_owed` 0); the scan never reads the
    /// ingress route (`pending` empty or wrong route); the second boot
    /// re-journals instead of recognising the owed row (`newly_owed` 1 again);
    /// the scan drops a pending row it already owes (`pending` empty).
    #[tokio::test]
    async fn a_boot_after_acceptance_without_a_verdict_owes_one_orphan_to_the_origin_and_keeps_owing_it(
    ) {
        let (dir, iac7, id) = accepted_in_boot_7(9, None).await;
        let iac8 = restarted(&dir, iac7, 8);
        let first = reconcile_inbound_orphans(&iac8, &local_host(), false).expect("scan");
        assert_eq!(first.newly_owed, 1, "{first:?}");
        assert_eq!(first.real_outcomes, 0, "{first:?}");
        assert_eq!(first.unresolved, 0, "{first:?}");
        assert_eq!(first.pending.len(), 1, "{first:?}");
        let owed = &first.pending[0];
        assert_eq!(owed.assignment_id, id);
        assert_eq!(owed.route.origin_host, FROM_HOST);
        assert_eq!(owed.route.origin_spirit, FROM_SPIRIT);
        // No verdict was invented for the unknown execution.
        assert!(matches!(
            real_outcome(&iac8, id, Some(&owed.route)),
            Ok(RealOutcome::Absent)
        ));
        // The obligation survives another boot, journaled once, still pending.
        let iac9 = restarted(&dir, iac8, 9);
        let second = reconcile_inbound_orphans(&iac9, &local_host(), false).expect("scan");
        assert_eq!(second.newly_owed, 0, "one logical obligation: {second:?}");
        assert_eq!(second.pending.len(), 1, "{second:?}");
    }

    /// PLANT: the `RealOutcome::Real` arm of `classify_inbound` falls through
    /// to the obligation journal (or the scan treats a non-success label as
    /// "no verdict"). A genuine `not_completed:process_crash` verdict must not
    /// be answered with an orphan.
    #[tokio::test]
    async fn a_real_non_success_verdict_is_left_alone_across_boots() {
        let (dir, iac7, id) = accepted_in_boot_7(10, Some("not_completed:process_crash")).await;
        let iac8 = restarted(&dir, iac7, 8);
        let report = reconcile_inbound_orphans(&iac8, &local_host(), false).expect("scan");
        assert_eq!(report.real_outcomes, 1, "{report:?}");
        assert_eq!(report.newly_owed, 0, "{report:?}");
        assert!(report.pending.is_empty(), "{report:?}");
        let route = ingress_route(&iac8, id)
            .expect("ingress lookup")
            .expect("the acceptance bound its route");
        assert!(matches!(
            occupancy(
                &iac8,
                orphan_owed_frame_id(id),
                DelegationRowRole::OrphanOwed,
                &route
            ),
            Ok(Occupancy::Free)
        ));
    }

    /// PLANT: delete the `row.boot_nonce == current_boot` skip in
    /// `reconcile_inbound_orphans`. An assignment accepted by THIS boot is
    /// live (its Worker may be running); it must not be orphaned.
    #[tokio::test]
    async fn an_assignment_accepted_by_the_current_boot_is_not_orphaned() {
        let (_dir, iac, _id) = accepted_in_boot_7(11, None).await;
        let report = reconcile_inbound_orphans(&iac, &local_host(), false).expect("scan");
        assert_eq!(report.newly_owed, 0, "{report:?}");
        assert!(report.pending.is_empty(), "{report:?}");
        assert_eq!(report.unresolved, 0, "{report:?}");
    }

    /// PLANT: a failed send settles anyway (settle before the verified send),
    /// or the settled row is not recognised on the next boot. Red: the first
    /// reboot must still owe it; the last must see it settled and not re-owe.
    #[tokio::test]
    async fn the_obligation_survives_a_failed_delivery_and_settles_once_after_a_verified_one() {
        let (dir, iac7, id) = accepted_in_boot_7(12, None).await;
        let iac8 = restarted(&dir, iac7, 8);
        let report = reconcile_inbound_orphans(&iac8, &local_host(), false).expect("scan");
        let down = FakeRouter {
            sends: AtomicUsize::new(0),
            ok: false,
        };
        assert!(deliver_pending_orphans_once(&down, &iac8, &report.pending)
            .await
            .is_empty());
        let iac9 = restarted(&dir, iac8, 9);
        let again = reconcile_inbound_orphans(&iac9, &local_host(), false).expect("scan");
        assert_eq!(
            again.pending.len(),
            1,
            "origin absent: still owed: {again:?}"
        );
        assert_eq!(again.settled, 0, "{again:?}");
        let up = FakeRouter {
            sends: AtomicUsize::new(0),
            ok: true,
        };
        assert_eq!(
            deliver_pending_orphans_once(&up, &iac9, &again.pending).await,
            vec![id]
        );
        let iac10 = restarted(&dir, iac9, 10);
        let settled = reconcile_inbound_orphans(&iac10, &local_host(), false).expect("scan");
        assert_eq!(settled.settled, 1, "{settled:?}");
        assert_eq!(settled.newly_owed, 0, "{settled:?}");
        assert!(settled.pending.is_empty(), "{settled:?}");
        assert_eq!(up.sends.load(Ordering::SeqCst), 1);
    }

    /// PLANT: treat `RealOutcome::Foreign` like `Absent` in `classify_inbound`.
    /// A row squatting on the outcome id is unresolved evidence: never
    /// answered with an orphan (it could hide a genuine verdict) and never
    /// replayed.
    #[tokio::test]
    async fn a_foreign_row_on_the_outcome_id_is_unresolved_not_orphaned() {
        let (dir, iac7, id) = accepted_in_boot_7(13, None).await;
        let iac8 = restarted(&dir, iac7, 8);
        iac8.transparency_log()
            .insert_frame_event_with_id(
                Some(DelegationLeg::outcome_frame_id(id)),
                TlKind::TaskComplete,
                0,
                "intruder",
                FROM_SPIRIT,
                None,
                "standard",
                b"squat",
                FrameOrigin::SpiritAuto,
            )
            .into_inner();
        let report = reconcile_inbound_orphans(&iac8, &local_host(), false).expect("scan");
        assert_eq!(report.unresolved, 1, "{report:?}");
        assert_eq!(report.newly_owed, 0, "{report:?}");
        assert!(report.pending.is_empty(), "{report:?}");
    }

    /// PLANT: print the transport error verbatim in the retry line. The error may
    /// embed a peer's free text or credential, which must never reach stderr.
    #[test]
    fn the_retry_log_line_carries_only_an_id_and_a_closed_class() {
        let id = [9u8; 16];
        for error in [
            A2AError::TransportFailed("Bearer SECRET-peer-credential".to_string()),
            A2AError::IntentDeniedAtPeer {
                peer: "SECRET-peer".to_string(),
                message: "SECRET-message".to_string(),
            },
            A2AError::PeerInternalFailure {
                peer: "SECRET-peer".to_string(),
                message: "SECRET-message".to_string(),
            },
            A2AError::Io("SECRET-io".to_string()),
        ] {
            let line = orphan_pending_line(id, &error);
            assert!(!line.contains("SECRET"), "{line}");
            assert!(line.contains(&hex16(id)), "{line}");
        }
    }

    /// PLANT: `real_outcome` accepts an unbound (no association) row for a bound
    /// route. A colliding row with the Worker/originator names then masquerades as
    /// the genuine verdict and suppresses the orphan.
    #[tokio::test]
    async fn an_unbound_row_on_the_outcome_id_is_not_a_genuine_verdict_for_a_bound_route() {
        let (dir, iac7, id) = accepted_in_boot_7(14, None).await;
        let iac8 = restarted(&dir, iac7, 8);
        iac8.transparency_log()
            .insert_frame_event_with_id(
                Some(DelegationLeg::outcome_frame_id(id)),
                TlKind::TaskComplete,
                0,
                RECIPIENT_SPIRIT,
                FROM_SPIRIT,
                None,
                "standard",
                b"unbound look-alike",
                FrameOrigin::SpiritAuto,
            )
            .into_inner();
        assert!(matches!(
            real_outcome(&iac8, id, Some(&route())),
            Ok(RealOutcome::Foreign)
        ));
        // Legacy matching stays for legacy (unbound) ingress.
        assert!(matches!(
            real_outcome(&iac8, id, None),
            Ok(RealOutcome::Real)
        ));
        let report = reconcile_inbound_orphans(&iac8, &local_host(), false).expect("scan");
        assert_eq!(report.real_outcomes, 0, "{report:?}");
        assert_eq!(report.unresolved, 1, "{report:?}");
        assert!(report.pending.is_empty(), "{report:?}");
    }

    /// PLANT: drop `authorized_j1_origin` from `accept_inbound`. A peer-supplied
    /// sender (free text, another role, a pseudo-sender) would be persisted as the
    /// origin and later addressed.
    #[tokio::test]
    async fn j1_inbound_from_an_unauthorized_origin_is_refused_before_journaling() {
        inbound_refusal_journals_nothing(|frame| {
            frame.from.spirit_id = maos_spirit_abi::identity::SpiritId::from("Evil text (peer)\n")
        })
        .await;
        inbound_refusal_journals_nothing(|frame| {
            frame.from.spirit_id = maos_spirit_abi::identity::SpiritId::from("a".repeat(65))
        })
        .await;
        // Well-formed id AND self-asserted Orchestrator role, but not the J1 emitter configured
        // for the authenticated host: TLS binds the host, never the Spirit.
        inbound_refusal_journals_nothing(|frame| {
            frame.from.spirit_id = maos_spirit_abi::identity::SpiritId::from("rogue-orchestrator")
        })
        .await;
        inbound_refusal_journals_nothing(|frame| frame.from.role = Some(SpiritRole::Worker)).await;
        inbound_refusal_journals_nothing(|frame| frame.from.role = None).await;
        inbound_refusal_journals_nothing(|frame| {
            frame.from.spirit_id = maos_spirit_abi::identity::SpiritId::from(RECIPIENT_SPIRIT)
        })
        .await;
    }

    /// PLANT: drop the origin check from the boot scan. A recovery row persisted
    /// with an unauthorized origin would be owed an orphan addressed to it.
    #[tokio::test]
    async fn a_persisted_unauthorized_origin_is_unresolved_not_owed_an_orphan() {
        maos_kernel_core::capability::cap_tokens::init_monotonic_base();
        let dir = tempfile::tempdir().expect("tempdir");
        let log = Arc::new(
            TransparencyLogAdapter::open(&dir.path().join("tl.sqlite"), 7).expect("open log"),
        );
        let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
        let iac7 = IacBusAdapter::new(Arc::clone(&mailbox), log);
        let _leg = DelegationLeg::install(
            mailbox,
            &A2AIntent::new(orchestrator::DELEGATION_CONSENT_INTENT),
        )
        .await
        .expect("install leg");
        let mut frame = j1_assignment(15);
        frame.from.spirit_id = maos_spirit_abi::identity::SpiritId::from("rogue-orchestrator");
        iac7.deliver_delegation_ingress(frame)
            .await
            .expect("the adapter alone persists whatever route it is given");
        let iac8 = restarted(&dir, iac7, 8);
        let report = reconcile_inbound_orphans(&iac8, &local_host(), false).expect("scan");
        assert_eq!(report.unresolved, 1, "{report:?}");
        assert_eq!(report.newly_owed, 0, "{report:?}");
        assert!(report.pending.is_empty(), "{report:?}");
    }

    struct NullTransport;
    #[async_trait::async_trait]
    impl A2ARouter for NullTransport {
        async fn route_outbound(
            &self,
            _frame: IacFrame,
            _peer: &HostId,
        ) -> Result<(), IacBusError> {
            Ok(())
        }
    }

    struct RefuseEveryDestination;
    impl maos_iac::adapter::mailbox::ConsentGate for RefuseEveryDestination {
        fn evaluate(
            &self,
            _frame: &IacFrame,
            _to: &maos_domain::frame::FrameAddress,
        ) -> Result<(), maos_domain::frame::RuptureReason> {
            Err(maos_domain::frame::RuptureReason::TokenRevoked)
        }
    }

    /// PLANT: the receiver accepts the `Outgoing` audit row alone (drops the
    /// dispatch-evidence requirement) or the emit writes evidence before local
    /// admission. A destination that local consent refused made no send, so its
    /// peer must never obtain an orphan receipt for it.
    #[tokio::test]
    async fn an_orphan_receipt_needs_dispatch_evidence_not_the_outgoing_row() {
        maos_kernel_core::capability::cap_tokens::init_monotonic_base();
        for (seq, refused) in [(21u64, true), (22u64, false)] {
            let log = Arc::new(TransparencyLogAdapter::open_in_memory(7));
            let mut mailbox = Mailbox::new(Arc::new(IacRtMetrics::new()))
                .with_a2a_router(Arc::new(NullTransport));
            if refused {
                mailbox = mailbox.with_consent_gate(Arc::new(RefuseEveryDestination));
            }
            let iac = Arc::new(IacBusAdapter::new(Arc::new(mailbox), log));
            let frame = j1_assignment(seq);
            let id = frame.frame_id;
            let emitted = iac.deliver_delegation_emit(frame, 0, None).await;
            assert_eq!(
                emitted.is_err(),
                refused,
                "a consent-refused emit is a typed refusal, not a send: {emitted:?}"
            );
            let port = DelegationOrphanReceiver::new(&iac, HostId(FROM_HOST.to_string()));
            let notice = orphan_notice_frame(id, &route());
            let verdict = port.record(&HostId(TO_HOST.to_string()), &notice);
            if refused {
                assert!(verdict.is_err(), "no send was made: {verdict:?}");
                assert!(
                    seen_by_id(&iac, orphan_recorded_frame_id(id))
                        .expect("lookup")
                        .is_none(),
                    "no receipt may be recorded"
                );
                let mut visited = Vec::new();
                visit_originator_orphan_receipts(
                    &iac,
                    &HostId(FROM_HOST.to_string()),
                    FROM_SPIRIT,
                    |assignment| visited.push(assignment),
                )
                .expect("scan");
                assert!(visited.is_empty());
            } else {
                assert_eq!(verdict, Ok(orphan_recorded_frame_id(id)));
            }
        }
    }
}
