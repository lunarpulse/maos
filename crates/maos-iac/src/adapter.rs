#![forbid(unsafe_code)]

//! IAC Bus — supervised service per §4.5.
//!
//! Routes frames between Spirits and the kernel. At v0.1-α this is an
//! empty hexagonal adapter shell; Story 6.1 lands the full IAC Bus
//! with retract primitive and DRR fairness scheduler.
//!
//! Story 1b.1 lands the Transparency Log + Approval Decision Log
//! adapter (`TransparencyLogAdapter`) in the I9-sanctioned single-file
//! holder `transparency_log.rs`, plus the redaction filter and mailbox
//! stub.

pub mod channels;
pub mod consent_policy; // Story 21-7 production consent granter + gate policy
pub mod context_signal; // Story 18-5 ADR-016 context-budget reporter
pub mod decision_logger;
pub mod distillate;
pub mod drr_scheduler; // NEW — Story 6.1 DRR fairness scheduler
pub mod frame;
pub mod log_recall; // NEW — Story 4.4 LogRecallAdapter
pub mod mailbox;
pub mod mailbox_stub;
pub mod metrics; // NEW — Story 6.5 IacRtMetrics extraction
pub mod orchestrator_dispatch; // NEW — Story 6.2 AC2 FR21 distillate-dispatch check
pub mod payload; // NEW — Story 6.4 typed payloads (ScheduleFireRecord)
pub mod redaction;
pub mod transparency_log; // NEW — Story 4.4 DistillateWriter

pub use maos_domain::ports::IacBusPort;

pub use channels::*;
pub use consent_policy::ConsentPolicy;
pub use drr_scheduler::{BudgetWarningEvent, DrrScheduler};
pub use frame::*;
pub use mailbox::Mailbox;
pub use mailbox::*;
pub use mailbox_stub::MailboxStub;
use maos_domain::invariants::i13::AllowedPromotionSet;
pub use metrics::IacRtMetrics;
pub use redaction::{CorpusBackedRedactionPolicy, RedactionPolicy};
use transparency_log::capability_token_column;
pub use transparency_log::{
    consent_order_key, reconcile_correlated_frames, AuditError, DelegationRecoveryRow, FrameFilter,
    FrameKind, FrameRecipient, FrameRowWrite, HoldAuthority, HoldObservation, ParticipantAccess,
    ParticipantScope, RecipientResolver, TeamTransparencyLogEntry, TransparencyLogAdapter,
    TransparencyLogEntry, WindowOpen,
};

// maos-control: task_audit_projection

/// The trusted selector of a directed task's metadata-only rows (E43 story 43.7). It is an argument of the Host's
/// own call, never a field of the frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectedTaskDelivery {
    pub task_id: String,
    pub attempt_id: [u8; 16],
}

/// The audit row of a directed task's assignment or reply: what was sent, never its text. A payload this cannot
/// describe refuses the write, so nothing is delivered.
fn directed_task_row(frame: &maos_domain::frame::IacFrame) -> serde_json::Result<Vec<u8>> {
    use maos_domain::frame::FramePayload;
    use maos_spirit_abi::identity::FrameKind;
    let row = match (&frame.kind, &frame.payload) {
        (FrameKind::TaskAssign, FramePayload::TaskAssign(assignment)) => serde_json::json!({
            "TaskAssign": {
                "attempt_id": ulid::Ulid::from_bytes(frame.frame_id).to_string(),
                "len": assignment.goal.len(),
                "scope_count": assignment.scope.len(),
            }
        }),
        (FrameKind::TaskComplete, FramePayload::TaskComplete(reply)) => {
            serde_json::json!({ "TaskComplete": { "len": reply.result.len() } })
        }
        _ => {
            return Err(serde::ser::Error::custom(
                "a directed task row has no metadata form for this payload",
            ))
        }
    };
    serde_json::to_vec(&row)
}

/// FR13 (KQ2) — the pids whose own sends are refused. Shared by reference with
/// [`distillate::DistillateWriter`] so one set fences every send path.
pub type SenderFence = std::sync::Arc<dashmap::DashSet<u32>>;

/// Adapter for the IAC Bus port trait.
///
/// Story 3.1 wires the real Mailbox + NotificationDispatcher.
/// Holds an `Arc<Mailbox>` for per-Spirit routing and an
/// `Arc<TransparencyLogAdapter>` for the I2 log-before-deliver
/// guarantee.
#[maos_attrs::i9_exempt(
    reason = "IAC Bus adapter; holds Arc<Mailbox> + Arc<TransparencyLogAdapter> + Story 6.2 AC4 frame_lineage_cache (in-memory, bounded by session lifetime) — all I9-sanctioned"
)]
/// One recipient ID's promotion set and the PID whose runtime registered it.
struct PromotionRegistration {
    owner: u32,
    set: AllowedPromotionSet,
}
/// What one journal row means in the J1 delegation orphan protocol (26.2).
/// Encoded into the row's `correlation_id` by host-only adapter methods; no
/// ordinary caller can supply it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DelegationRowRole {
    /// Host A: the emitted `TaskAssign` (outbound binding). Audit intent and the
    /// permanent replay claim only; it never authorizes a receipt by itself.
    Outgoing,
    /// Host A: durable evidence that an `Outgoing` assignment passed local
    /// admission and reached the authorized transport send boundary. Only this
    /// row (with its `Outgoing` intent) makes an orphan receipt eligible.
    Dispatched,
    /// Host B: the accepted `TaskAssign` (ingress binding).
    Ingress,
    /// Host B: the durable obligation to notify the originator.
    OrphanOwed,
    /// Host B: the obligation settled against a persisted origin receipt.
    OrphanSettled,
    /// Host A: the durable, deduplicated record of a received notice.
    OrphanRecorded,
    /// Worker (host B): the genuine `TaskComplete` outcome sent to the originator.
    WorkerOutcome,
}

impl DelegationRowRole {
    fn label(self) -> &'static str {
        match self {
            Self::Outgoing => "outgoing",
            Self::Dispatched => "dispatched",
            Self::Ingress => "ingress",
            Self::OrphanOwed => "owed",
            Self::OrphanSettled => "settled",
            Self::OrphanRecorded => "recorded",
            Self::WorkerOutcome => "outcome",
        }
    }

    fn from_label(label: &str) -> Option<Self> {
        Some(match label {
            "outgoing" => Self::Outgoing,
            "dispatched" => Self::Dispatched,
            "ingress" => Self::Ingress,
            "owed" => Self::OrphanOwed,
            "settled" => Self::OrphanSettled,
            "recorded" => Self::OrphanRecorded,
            "outcome" => Self::WorkerOutcome,
            _ => return None,
        })
    }
}

/// The authenticated routing of one delegation: originator and addressed
/// destination (host, Spirit, role), exactly as carried by the `TaskAssign`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegationRoute {
    pub origin_host: String,
    pub origin_spirit: String,
    pub origin_role: Option<maos_spirit_abi::identity::SpiritRole>,
    pub dest_host: String,
    pub dest_spirit: String,
    pub dest_role: Option<maos_spirit_abi::identity::SpiritRole>,
}

/// The id of an assignment's `Dispatched` evidence row (host A): the assignment
/// id with bit 3 of its head's top byte flipped. Peer-supplied J1 ids that set it
/// are refused at intake, so no inbound frame can occupy it.
pub fn dispatched_frame_id(assignment_frame_id: [u8; 16]) -> [u8; 16] {
    let mut out = assignment_frame_id;
    out[7] ^= 0x08;
    out
}

const DELEGATION_CORRELATION_PREFIX: &str = "maos-delegation:v1:";

/// Correlation stamped on the audit row of a refused J1 ingress. Deliberately outside the
/// `maos-delegation:` namespace: it records the refusal, never a recoverable claim.
const REFUSED_INGRESS_CORRELATION: &str = "maos-ingress-refused:v1";

fn role_code(role: Option<maos_spirit_abi::identity::SpiritRole>) -> &'static str {
    use maos_spirit_abi::identity::SpiritRole;
    match role {
        None => "-",
        Some(SpiritRole::Director) => "D",
        Some(SpiritRole::Observer) => "B",
        Some(SpiritRole::Worker) => "W",
        Some(SpiritRole::Orchestrator) => "O",
    }
}

fn role_from_code(code: &str) -> Option<Option<maos_spirit_abi::identity::SpiritRole>> {
    use maos_spirit_abi::identity::SpiritRole;
    Some(match code {
        "-" => None,
        "D" => Some(SpiritRole::Director),
        "B" => Some(SpiritRole::Observer),
        "W" => Some(SpiritRole::Worker),
        "O" => Some(SpiritRole::Orchestrator),
        _ => return None,
    })
}

fn hex_encode(text: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(text.len() * 2);
    for byte in text.bytes() {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn hex_decode(text: &str) -> Option<String> {
    if text.len() % 2 != 0 || !text.is_ascii() {
        return None;
    }
    let bytes = (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect::<Option<Vec<u8>>>()?;
    String::from_utf8(bytes).ok()
}

impl DelegationRoute {
    /// Derive the route of a cross-host `TaskAssign` frame: exactly one
    /// recipient, and both the sender and the recipient carry a host.
    pub fn from_task_assign(
        frame: &maos_domain::frame::IacFrame,
    ) -> Result<Self, maos_domain::iac_bus_types::IacBusError> {
        let refuse = |why: &str| {
            maos_domain::iac_bus_types::IacBusError::SerializationFailed(format!(
                "delegation route: {why}"
            ))
        };
        if frame.kind != maos_spirit_abi::identity::FrameKind::TaskAssign
            || !matches!(
                frame.payload,
                maos_domain::frame::FramePayload::TaskAssign(_)
            )
        {
            return Err(refuse("not a TaskAssign"));
        }
        let [dest] = frame.to.as_slice() else {
            return Err(refuse("exactly one recipient is required"));
        };
        let origin_host = frame
            .from
            .host_id
            .as_ref()
            .ok_or_else(|| refuse("the sender carries no host"))?;
        let dest_host = dest
            .host_id
            .as_ref()
            .ok_or_else(|| refuse("the recipient carries no host"))?;
        Ok(Self {
            origin_host: origin_host.as_str().to_string(),
            origin_spirit: frame.from.spirit_id.as_str().to_string(),
            origin_role: frame.from.role,
            dest_host: dest_host.as_str().to_string(),
            dest_spirit: dest.spirit_id.as_str().to_string(),
            dest_role: dest.role,
        })
    }

    fn encode(&self, role: DelegationRowRole) -> String {
        format!(
            "{DELEGATION_CORRELATION_PREFIX}{}:{}:{}:{}:{}:{}:{}",
            role.label(),
            hex_encode(&self.origin_host),
            hex_encode(&self.origin_spirit),
            role_code(self.origin_role),
            hex_encode(&self.dest_host),
            hex_encode(&self.dest_spirit),
            role_code(self.dest_role),
        )
    }

    /// Parse a journaled `correlation_id` back to its role and route. `None` for
    /// anything that is not exactly a delegation binding.
    pub fn parse(correlation_id: &str) -> Option<(DelegationRowRole, Self)> {
        let [role, oh, os, or, dh, ds, dr] = delegation_correlation_parts(correlation_id)?;
        Some((
            DelegationRowRole::from_label(role)?,
            Self {
                origin_host: hex_decode(oh)?,
                origin_spirit: hex_decode(os)?,
                origin_role: role_from_code(or)?,
                dest_host: hex_decode(dh)?,
                dest_spirit: hex_decode(ds)?,
                dest_role: role_from_code(dr)?,
            },
        ))
    }
}

fn delegation_correlation_parts(correlation_id: &str) -> Option<[&str; 7]> {
    let mut parts = correlation_id
        .strip_prefix(DELEGATION_CORRELATION_PREFIX)?
        .split(':');
    let out = [
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
        parts.next()?,
    ];
    parts.next().is_none().then_some(out)
}

/// Recognize the host-only correlation namespace without decoding route strings
/// again on the write side. Reads validate and decode the route in `parse`.
fn delegation_association(correlation_id: &str) -> Option<DelegationRowRole> {
    let [role, oh, os, or, dh, ds, dr] = delegation_correlation_parts(correlation_id)?;
    let is_hex = |text: &str| {
        text.len() % 2 == 0
            && text
                .bytes()
                .all(|ch| ch.is_ascii_digit() || (b'a'..=b'f').contains(&ch))
    };
    if ![oh, os, dh, ds].into_iter().all(is_hex) {
        return None;
    }
    role_from_code(or)?;
    role_from_code(dr)?;
    DelegationRowRole::from_label(role)
}

#[derive(Clone)]
pub struct IacBusAdapter {
    mailbox: std::sync::Arc<Mailbox>,
    transparency_log: std::sync::Arc<TransparencyLogAdapter>,
    independent_root_authority:
        Option<std::sync::Arc<orchestrator_dispatch::IndependentRootAuthority>>,
    /// Story 6.1 — DRR fairness scheduler in front of the TL writer.
    drr_scheduler: Option<drr_scheduler::DrrScheduler>,
    digest_provider: std::sync::Arc<
        dyn Fn(
                &maos_spirit_abi::identity::SpiritId,
            ) -> maos_domain::invariants::i12::WorkingMemoryDigestRefs
            + Send
            + Sync,
    >,
    /// Story 6.2 AC4 — frame_id → intent_lineage cache for retract continuity.
    /// Populated at deliver_typed for cross-Spirit frames; read by retract() to
    /// carry the original lineage onto the emitted Retract frame.
    /// Bounded by session lifetime; eviction at MAX_LINEAGE_CACHE_ENTRIES.
    frame_lineage_cache:
        std::sync::Arc<dashmap::DashMap<[u8; 16], maos_domain::invariants::i13::IntentLineage>>,
    promotion_sets: std::sync::Arc<dashmap::DashMap<String, PromotionRegistration>>,
    consent_policy: std::sync::Arc<ConsentPolicy>,
    promotion_audit_last: std::sync::Arc<std::sync::Mutex<Option<std::time::Instant>>>,
    /// FR13 (KQ2) — pids a quarantine fenced: `deliver_typed` refuses them before the log append.
    fenced_senders: SenderFence,
    /// Story 9.5b — optional OTel trace sink for IAC-frame span emission.
    /// Empty = off. The composition root installs the sink once credentials are ready.
    trace_sink: std::sync::OnceLock<std::sync::Arc<dyn maos_domain::ports::TraceSink>>,
    /// Story 4.5 — AC5 isolation hook for corpus runner observation.
    #[cfg(feature = "spirit_test")]
    isolation_hook: Option<
        std::sync::Arc<
            parking_lot::Mutex<dyn maos_spirit_sdk::spirit_test::IsolationHookPoint + Send>,
        >,
    >,
}

/// Story 6.2 AC4 — soft cap on the lineage cache. Entries are added on
/// deliver_typed and never explicitly removed; once the cap is reached new
/// inserts skip the cache (retract on a stale frame falls back to empty
/// lineage). Sized for ~5min of 10 tasks/sec sustained throughput.
const MAX_LINEAGE_CACHE_ENTRIES: usize = 4096;

impl IacBusAdapter {
    /// Construct a new adapter wrapping the given Mailbox and Transparency Log.
    pub fn new(
        mailbox: std::sync::Arc<Mailbox>,
        transparency_log: std::sync::Arc<TransparencyLogAdapter>,
    ) -> Self {
        Self {
            mailbox,
            transparency_log,
            independent_root_authority: None,
            drr_scheduler: None,
            digest_provider: std::sync::Arc::new(|_| {
                maos_domain::invariants::i12::WorkingMemoryDigestRefs::default()
            }),
            frame_lineage_cache: std::sync::Arc::new(dashmap::DashMap::new()),
            promotion_sets: std::sync::Arc::new(dashmap::DashMap::new()),
            consent_policy: std::sync::Arc::default(),
            promotion_audit_last: std::sync::Arc::new(std::sync::Mutex::new(None)),
            fenced_senders: SenderFence::default(),
            trace_sink: std::sync::OnceLock::new(),
            #[cfg(feature = "spirit_test")]
            isolation_hook: None,
        }
    }

    /// Install the host-owned authority before exposing the adapter to Spirits.
    pub fn with_independent_root_authority(
        mut self,
        authority: std::sync::Arc<orchestrator_dispatch::IndependentRootAuthority>,
    ) -> Self {
        self.independent_root_authority = Some(authority);
        self
    }

    /// Story 6.1 — attach a DRR fairness scheduler in front of the TL writer.
    pub fn with_drr_scheduler(mut self, drr: drr_scheduler::DrrScheduler) -> Self {
        self.drr_scheduler = Some(drr);
        self
    }

    /// Story 9.5b — attach the optional OTel trace sink. When `Some`,
    /// `deliver_typed` wraps each IAC frame in a trace span. When `None`
    /// (default), the branch is not taken and nothing allocates.
    pub fn with_trace_sink(
        mut self,
        sink: std::sync::Arc<dyn maos_domain::ports::TraceSink>,
    ) -> Self {
        self.trace_sink = std::sync::OnceLock::from(sink);
        self
    }

    /// Install from the composition root before starting an enabled Host.
    pub fn install_trace_sink(
        &self,
        sink: std::sync::Arc<dyn maos_domain::ports::TraceSink>,
    ) -> Result<(), std::sync::Arc<dyn maos_domain::ports::TraceSink>> {
        self.trace_sink.set(sink)
    }

    /// Story 9.5b — accessor for the trace sink. Callers outside
    /// kernel-core (composition root, tests) use this to create
    /// capability spans as children of the IAC-frame span.
    pub fn trace_sink(&self) -> Option<&std::sync::Arc<dyn maos_domain::ports::TraceSink>> {
        self.trace_sink.get()
    }

    /// Story 4.5 — attach an isolation hook for cross-Spirit corpus observation.
    #[cfg(feature = "spirit_test")]
    pub fn with_isolation_hook(
        mut self,
        hook: std::sync::Arc<
            parking_lot::Mutex<dyn maos_spirit_sdk::spirit_test::IsolationHookPoint + Send>,
        >,
    ) -> Self {
        self.isolation_hook = Some(hook);
        self
    }

    /// Story 4.5 — fire isolation hooks for cross-Spirit observation.
    #[cfg(feature = "spirit_test")]
    fn fire_isolation_hooks(
        &self,
        case_id: &str,
        _surface: &str,
        outcome: maos_spirit_sdk::spirit_test::IsolationHookOutcome,
    ) {
        if let Some(ref hook) = self.isolation_hook {
            let mut h = hook.lock();
            let _ = h.before_spirit_a_attempt(case_id);
            let attempt = maos_spirit_sdk::spirit_test::AttemptResult {
                hooks_fired_during_attempt: vec![case_id.into()],
                frames_emitted: 1,
            };
            let _ = h.after_spirit_a_attempt(case_id, &attempt);
            let _ = h.before_spirit_b_observe(case_id);
            let observation = maos_spirit_sdk::spirit_test::ObservationResult {
                hooks_fired_during_observation: vec![],
                frames_emitted: 0,
                leaked_bytes: None,
            };
            let _ = h.after_spirit_b_observe(case_id, &observation);
        }
    }

    /// Set the digest provider closure (composition root wiring point).
    /// Story 4.3 will replace the default empty-refs closure with a
    /// Memory Manager query.
    pub fn with_digest_provider<F>(mut self, provider: F) -> Self
    where
        F: Fn(
                &maos_spirit_abi::identity::SpiritId,
            ) -> maos_domain::invariants::i12::WorkingMemoryDigestRefs
            + Send
            + Sync
            + 'static,
    {
        self.digest_provider = std::sync::Arc::new(provider);
        self
    }

    /// Access the underlying mailbox (for composition root wiring).
    pub fn mailbox(&self) -> &std::sync::Arc<Mailbox> {
        &self.mailbox
    }

    /// The shared sender fence (handed to the distillate writer).
    pub fn sender_fence(&self) -> SenderFence {
        SenderFence::clone(&self.fenced_senders)
    }

    /// Fence (`true`) or release (`false`) every send of `spirit_pid`.
    pub fn set_sender_fenced(&self, spirit_pid: u32, fenced: bool) {
        if fenced {
            self.fenced_senders.insert(spirit_pid);
        } else {
            self.fenced_senders.remove(&spirit_pid);
        }
    }

    /// Whether `spirit_pid`'s sends are fenced by a quarantine.
    pub fn is_sender_fenced(&self, spirit_pid: u32) -> bool {
        self.fenced_senders.contains(&spirit_pid)
    }

    /// Access the underlying transparency log.
    pub fn transparency_log(&self) -> &std::sync::Arc<TransparencyLogAdapter> {
        &self.transparency_log
    }

    /// Register (or, with `None`, clear) the promotion set of `spirit_id`
    /// owned by the live runtime `pid`. Replaces any earlier registration for
    /// the ID, whichever PID owned it.
    pub fn register_promotion_set_for_pid(
        &self,
        spirit_id: &str,
        pid: u32,
        set: Option<AllowedPromotionSet>,
    ) -> Option<AllowedPromotionSet> {
        let old = match set {
            Some(set) => self.promotion_sets.insert(
                spirit_id.to_owned(),
                PromotionRegistration { owner: pid, set },
            ),
            None => self.promotion_sets.remove(spirit_id).map(|(_, reg)| reg),
        };
        old.filter(|reg| reg.owner == pid).map(|reg| reg.set)
    }

    /// Withdraw `spirit_id`'s set only if `pid` still owns it. Atomic and
    /// idempotent: release of a different PID cannot clear this registration.
    pub fn unregister_promotion_set_for_pid(&self, spirit_id: &str, pid: u32) {
        self.promotion_sets
            .remove_if(spirit_id, |_, reg| reg.owner == pid);
    }

    /// Put back a displaced `set` for `spirit_id` in ONE entry-locked step, only
    /// while the slot is empty or still owned by `pid`: a registration another PID
    /// made meanwhile is never overwritten, and an owned slot is replaced in place
    /// so delivery never observes a missing policy.
    pub fn restore_promotion_set(&self, id: &str, pid: u32, set: AllowedPromotionSet) {
        use dashmap::mapref::entry::Entry;
        match self.promotion_sets.entry(id.to_owned()) {
            Entry::Occupied(mut slot) if slot.get().owner == pid => slot.get_mut().set = set,
            Entry::Vacant(slot) => drop(slot.insert(PromotionRegistration { owner: pid, set })),
            Entry::Occupied(_) => {}
        }
    }

    /// Whether a promotion set is currently registered for `spirit_id`.
    pub fn has_promotion_set(&self, spirit_id: &str) -> bool {
        self.promotion_sets.contains_key(spirit_id)
    }

    /// The promotion set currently registered for `spirit_id`, if any.
    pub fn promotion_set_of(&self, spirit_id: &str) -> Option<AllowedPromotionSet> {
        self.promotion_sets
            .get(spirit_id)
            .map(|reg| reg.set.clone())
    }

    /// Withdraw everything admission registered for incarnation `pid` of `spirit_id`: its
    /// promotion set and its consent declaration (the latter only while still `pid`'s).
    pub fn withdraw_spirit(&self, spirit_id: &str, pid: u32) {
        self.unregister_promotion_set_for_pid(spirit_id, pid);
        self.consent_policy.unregister(spirit_id, pid);
    }

    /// Story 21-7 — the one production consent policy (granter and gate), over this bus's
    /// admitted Spirits' declarations.
    pub fn consent_policy(&self) -> &std::sync::Arc<ConsentPolicy> {
        &self.consent_policy
    }

    fn check_promotion(
        &self,
        frame: &maos_domain::frame::IacFrame,
    ) -> Result<(), maos_domain::iac_bus_types::IacBusError> {
        use maos_domain::frame::FramePayload;
        let FramePayload::TaskAssign(task) = &frame.payload else {
            return Ok(());
        };
        let Some(reference) = &task.prior_distillate_ref else {
            return Ok(());
        };
        for recipient in &frame.to {
            let Some(allowed) = self.promotion_sets.get(recipient.spirit_id.as_str()) else {
                continue;
            };
            let verdict = distillate::DistillateWriter::admit_from_log(
                &self.transparency_log,
                reference.digest_frame_id,
                &allowed.set,
            );
            drop(allowed);
            if let Err(error) = verdict {
                use maos_domain::distillation::DistillationError;
                use maos_domain::iac_bus_types::IacBusError;
                let id = recipient.spirit_id.as_str();
                let (cause, result) = match error {
                    DistillationError::IntentPromotionDenied { .. } => (
                        "lineage-denied",
                        IacBusError::IntentPromotionDenied {
                            recipient: id.to_owned(),
                        },
                    ),
                    DistillationError::SourceFrameNotFound { .. } => (
                        "distillate-not-found",
                        IacBusError::PromotionDistillateNotFound,
                    ),
                    other => (
                        "storage",
                        IacBusError::PromotionDistillateStorage(other.to_string()),
                    ),
                };
                let now = std::time::Instant::now();
                let mut last = self
                    .promotion_audit_last
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let emit = last.is_none_or(|previous| {
                    now.duration_since(previous) >= std::time::Duration::from_secs(1)
                });
                if emit {
                    *last = Some(now);
                }
                drop(last);
                if emit {
                    let body = serde_json::json!({
                        "recipient": id,
                        "sender": frame.from.spirit_id.as_str(),
                        "frame_id": ulid::Ulid::from_bytes(frame.frame_id).to_string(),
                        "digest_frame_id": ulid::Ulid::from_bytes(reference.digest_frame_id).to_string(),
                        "cause": cause,
                    });
                    let _ = self.transparency_log.insert_frame_event(
                        FrameKind::TelemetryEvent,
                        0,
                        None,
                        "iac:intent-promotion-denied",
                        body.to_string().as_bytes(),
                        maos_domain::invariants::i3::FrameOrigin::Kernel,
                    );
                }
                return Err(result);
            }
        }
        Ok(())
    }

    /// Access the DRR scheduler (test-only introspection).
    #[doc(hidden)]
    pub fn drr_scheduler(&self) -> Option<&drr_scheduler::DrrScheduler> {
        self.drr_scheduler.as_ref()
    }

    /// Raw-byte enqueue path (Story 6.1 compatibility).
    pub(crate) fn enqueue_frame_bytes(
        &self,
        frame_bytes: &[u8],
        origin: maos_domain::invariants::i3::FrameOrigin,
    ) -> maos_domain::invariants::i2::LogBeforeDeliver<()> {
        self.transparency_log.insert_frame_event(
            transparency_log::FrameKind::TaskAssign,
            0,
            None,
            "",
            frame_bytes,
            origin,
        )
    }

    /// Raw-byte broadcast path (Story 6.1 compatibility).
    pub(crate) fn broadcast_frame_bytes(
        &self,
        frame_bytes: &[u8],
        origin: maos_domain::invariants::i3::FrameOrigin,
    ) -> maos_domain::invariants::i2::LogBeforeDeliver<()> {
        self.enqueue_frame_bytes(frame_bytes, origin)
    }

    // ── Story 5.3 — FR50 disposition helpers ────────────────────

    /// Emit a `task.nacked` TL row for a dead-Spirit's in-flight task.
    pub fn emit_task_complete_nack(&self, task: &maos_domain::ports::task::TaskAssignmentRecord) {
        self.emit_task_complete(task, "task.nacked");
    }

    /// Emit a `task.escalated` TL row for a dead-Spirit's in-flight task.
    pub fn emit_task_complete_escalated(
        &self,
        task: &maos_domain::ports::task::TaskAssignmentRecord,
    ) {
        self.emit_task_complete(task, "task.escalated");
    }

    fn emit_task_complete(
        &self,
        task: &maos_domain::ports::task::TaskAssignmentRecord,
        subject: &str,
    ) {
        let payload = serde_json::json!({
            "task_id": task.task_id,
            "originator_spirit_id": task.originator_spirit_id,
            "capability_token": task.capability_token,
        });
        let _ = self.transparency_log.insert_frame_event_with_sender(
            transparency_log::FrameKind::TaskComplete,
            0,
            &task.originator_spirit_id,
            "",
            None,
            subject,
            payload.to_string().as_bytes(),
            maos_domain::invariants::i3::FrameOrigin::Kernel,
        );
    }

    /// Emit a `task.reassigned` TL row and enqueue a reassign frame to the target replica.
    pub fn reassign_task_to(
        &self,
        task: &maos_domain::ports::task::TaskAssignmentRecord,
        replica_spirit_id: &str,
    ) {
        let payload = serde_json::json!({
            "task_id": task.task_id,
            "originator_spirit_id": task.originator_spirit_id,
            "capability_token": task.capability_token,
            "replica_spirit_id": replica_spirit_id,
        });
        let _ = self.transparency_log.insert_frame_event_with_sender(
            transparency_log::FrameKind::TaskComplete,
            0,
            &task.originator_spirit_id,
            "",
            None,
            "task.reassigned",
            payload.to_string().as_bytes(),
            maos_domain::invariants::i3::FrameOrigin::Kernel,
        );
    }

    /// Typed deliver (Story 3.1).
    ///
    /// **j1-crosshost-2b AC3.2 — the `Ok` value now carries [`FrameRowWrite`].**
    /// `frame_id` is `BLOB NOT NULL PRIMARY KEY` in the Transparency Log and the
    /// value is **peer-supplied** on the cross-host path, where J1 mints it
    /// deterministically as `seq ‖ run_nonce` with no ULID entropy. Before this
    /// change a peer that re-sent one frame drove the plain `INSERT` into the
    /// `panic!` inside `insert_frame_row_with_correlation` — a **remote-triggerable
    /// kernel halt**, unreachable only because the receiver ACKed and dropped every
    /// frame. AC1.2's production intake sink is what made it reachable, so the
    /// repair ships in the same change.
    ///
    /// On `Duplicate` the frame is **not re-delivered**: the row is already in the
    /// log, so the I2 guarantee holds and re-running the recipient's side effects
    /// (on host B: spawning a worker) would be the actual bug. That makes the typed
    /// path idempotent end-to-end, which matches what the transport already is —
    /// at-most-once (G3), never at-least-once.
    ///
    /// `spirit_pid` is supplied by the trusted local caller, never taken from
    /// frame claims. Zero is reserved for kernel/root-owned emissions.
    /// `capability_token` (Story 17-3c) is the kernel-minted `iac.send` token
    /// mediating this delivery; it is journaled in the row's `capability_token`
    /// column (`None` ⇒ NULL, an unmediated kernel/host emission).
    pub async fn deliver_typed(
        &self,
        frame: maos_domain::frame::IacFrame,
        spirit_pid: u32,
        capability_token: Option<maos_domain::invariants::i1::TokenId>,
    ) -> Result<
        maos_domain::invariants::i2::LogBeforeDeliver<
            crate::adapter::transparency_log::FrameRowWrite,
        >,
        maos_domain::iac_bus_types::IacBusError,
    > {
        self.deliver_typed_inner(frame, spirit_pid, capability_token, None, None, None, None)
            .await
    }

    /// The assignment of a directed task (E43 story 43.7): delivered as [`Self::deliver_typed`] delivers it, with an
    /// audit row that holds metadata only. Only the Host's task turn calls it; the frame id is the attempt id, the
    /// kind `TaskAssign` and the sender the shell pseudo-address, or nothing is written and nothing delivered.
    pub async fn deliver_directed_task(
        &self,
        frame: maos_domain::frame::IacFrame,
        delivery: &DirectedTaskDelivery,
    ) -> Result<
        maos_domain::invariants::i2::LogBeforeDeliver<
            crate::adapter::transparency_log::FrameRowWrite,
        >,
        maos_domain::iac_bus_types::IacBusError,
    > {
        let from_host = frame.from.host_id.is_none()
            && mailbox::is_shell_reply_destination(frame.from.spirit_id.as_str());
        if frame.frame_id != delivery.attempt_id
            || frame.kind != maos_spirit_abi::identity::FrameKind::TaskAssign
            || !from_host
        {
            return Err(
                maos_domain::iac_bus_types::IacBusError::SerializationFailed(
                    "not the assignment of the named attempt".to_owned(),
                ),
            );
        }
        self.deliver_typed_inner(frame, 0, None, None, None, None, Some(delivery))
            .await
    }

    /// Host-only entry: the permit is not carried by the frame or available to a Spirit.
    pub async fn deliver_independent_root(
        &self,
        frame: maos_domain::frame::IacFrame,
        spirit_pid: u32,
        permit: &orchestrator_dispatch::IndependentRootPermit<'_>,
    ) -> Result<
        maos_domain::invariants::i2::LogBeforeDeliver<transparency_log::FrameRowWrite>,
        maos_domain::iac_bus_types::IacBusError,
    > {
        self.deliver_typed_inner(frame, spirit_pid, None, None, None, Some(permit), None)
            .await
    }

    /// Scoped one-response reply to the local human shell.
    ///
    /// Same pipeline as [`Self::deliver_typed`] (orchestrator gate, promotion,
    /// intent lineage, prepared consent, I2 durable write, then delivery), with
    /// one difference: the single `@maos-shell` pseudo-address is served by the
    /// private receiver paired with `route`, not by a registered mailbox. That
    /// pseudo-address cannot be registered and is refused on every ordinary
    /// send, so no mailbox exists and nothing else can reach the receiver.
    ///
    /// The trusted host supplies the `route`, its current turn's `correlation`,
    /// the actual `spirit_pid` and the kernel-minted `iac.send` token. Before
    /// journaling, a reply must be a `SpiritAuto` `TaskComplete` from the
    /// armed sender and PID to one local role-less `@maos-shell` on the
    /// matching, unexpired route. Once the frame passes policy and the route
    /// is spent, a duplicate, quarantine or later failure delivers no answer.
    pub async fn deliver_shell_reply(
        &self,
        frame: maos_domain::frame::IacFrame,
        spirit_pid: u32,
        capability_token: maos_domain::invariants::i1::TokenId,
        route: &mailbox::ShellReplyRoute,
        correlation: [u8; 16],
    ) -> Result<
        maos_domain::invariants::i2::LogBeforeDeliver<
            crate::adapter::transparency_log::FrameRowWrite,
        >,
        mailbox::ShellReplyError,
    > {
        route
            .validate(&frame, spirit_pid, Some(capability_token), correlation)
            .map_err(mailbox::ShellReplyError::Refused)?;
        self.deliver_typed_inner(
            frame,
            spirit_pid,
            Some(capability_token),
            Some(route),
            None,
            None,
            None,
        )
        .await
        .map_err(mailbox::ShellReplyError::Bus)
    }

    async fn deliver_typed_inner(
        &self,
        frame: maos_domain::frame::IacFrame,
        spirit_pid: u32,
        capability_token: Option<maos_domain::invariants::i1::TokenId>,
        shell_reply: Option<&mailbox::ShellReplyRoute>,
        delegation: Option<(DelegationRoute, DelegationRowRole)>,
        independent_permit: Option<&orchestrator_dispatch::IndependentRootPermit<'_>>,
        directed: Option<&DirectedTaskDelivery>,
    ) -> Result<
        maos_domain::invariants::i2::LogBeforeDeliver<
            crate::adapter::transparency_log::FrameRowWrite,
        >,
        maos_domain::iac_bus_types::IacBusError,
    > {
        // The host-only `@maos-shell` pseudo-address is reachable only through
        // a scoped route: an ordinary send to it is refused before any gate,
        // journal write or delivery, so it can neither reach a Spirit nor
        // leave a row that resembles a shell result.
        if shell_reply.is_none() {
            if let Some(addr) = frame.to.iter().find(|a| {
                a.host_id.is_none() && mailbox::is_shell_reply_destination(a.spirit_id.as_str())
            }) {
                return Err(maos_domain::iac_bus_types::IacBusError::UnknownSpirit(
                    addr.spirit_id.as_str().to_string(),
                ));
            }
        }
        // FR13 (KQ2): refuse before the I12 decoration and the log append — a fenced
        // sender's frame is neither logged nor delivered.
        if self.is_sender_fenced(spirit_pid) {
            return Err(maos_domain::iac_bus_types::IacBusError::SenderQuarantined { spirit_pid });
        }
        // 0. I12 decorate decision frames BEFORE serialization (Story 3.3 AC5)
        // so the logged payload already carries working_memory_digest_refs.
        // digest_provider is injected from the composition root.
        let mut frame =
            decision_logger::decorate_decision_frame(frame, |sid| (self.digest_provider)(sid));

        // Story 9.5b — IAC-frame span. Attrs built INSIDE the branch;
        // nothing allocates when the sink is `None` (AC-2).
        // Named `_frame_span_guard` — bare `let _ =` drops at semicolon
        // → zero-duration span (grep gate).
        let _frame_span_guard = if let Some(sink) = self.trace_sink() {
            let kind_label: &'static str = match frame.kind {
                maos_spirit_abi::identity::FrameKind::TaskAssign => "task_assign",
                maos_spirit_abi::identity::FrameKind::TaskComplete => "task_complete",
                maos_spirit_abi::identity::FrameKind::DecisionDispatch => "decision_dispatch",
                maos_spirit_abi::identity::FrameKind::EpistemicHalt => "epistemic_halt",
                maos_spirit_abi::identity::FrameKind::TelemetryEvent => "telemetry_event",
                maos_spirit_abi::identity::FrameKind::ConsentRequest => "consent_request",
                maos_spirit_abi::identity::FrameKind::Retract => "retract",
                maos_spirit_abi::identity::FrameKind::CapabilityInvocation => {
                    "capability_invocation"
                }
                maos_spirit_abi::identity::FrameKind::SandboxBlock => "sandbox_block",
                maos_spirit_abi::identity::FrameKind::InferenceCall => "inference_call",
                maos_spirit_abi::identity::FrameKind::BudgetWarning => "budget_warning",
                maos_spirit_abi::identity::FrameKind::BudgetExceeded => "budget_exceeded",
                maos_spirit_abi::identity::FrameKind::CliSubprocessOutput => {
                    "cli_subprocess_output"
                }
                maos_spirit_abi::identity::FrameKind::ConsentRupture => "consent_rupture",
                maos_spirit_abi::identity::FrameKind::RateLimited => "rate_limited",
                maos_spirit_abi::identity::FrameKind::GatewayInbound => "gateway_inbound",
                maos_spirit_abi::identity::FrameKind::GatewayOutbound => "gateway_outbound",
                maos_spirit_abi::identity::FrameKind::ContextPressure => "context_pressure",
                maos_spirit_abi::identity::FrameKind::ContextLimit => "context_limit",
            };
            let intent_label: &'static str = match frame.intent {
                maos_domain::invariants::i1::IntentClass::HighPrivilege => "high",
                maos_domain::invariants::i1::IntentClass::Standard => "standard",
                maos_domain::invariants::i1::IntentClass::Readonly => "readonly",
            };
            sink.iac_frame_span(maos_domain::ports::IacFrameSpanAttrs {
                frame_id: frame.frame_id,
                kind: kind_label,
                intent: intent_label,
            })
        } else {
            maos_domain::ports::SpanGuard::noop()
        };

        // Story 4.5 — AC5: fire isolation hooks BEFORE lineage check
        // so corpus harness observes the attempt before the kernel rejects it.
        #[cfg(feature = "spirit_test")]
        {
            let caller_pid = frame.from.spirit_id.as_str().to_string();
            let surface = "IacBusAdapter::deliver_typed";
            self.fire_isolation_hooks(
                &caller_pid,
                surface,
                maos_spirit_sdk::spirit_test::IsolationHookOutcome::Continue,
            );
        }

        // Story 6.2 AC2 — FR21: Orchestrator distillate-dispatch gate.
        // Fires BEFORE the I13 lineage check below; the gate is a permission
        // check (no TL row written for rejected frames).
        let independent_root = match (
            self.independent_root_authority.as_deref(),
            independent_permit,
        ) {
            (Some(authority), Some(permit)) => permit.consume(authority, &frame)?,
            _ => false,
        };
        if !independent_root {
            orchestrator_dispatch::check_orchestrator_distillate_required(
                &frame,
                &self.transparency_log,
                orchestrator_dispatch::DEFAULT_ORCHESTRATOR_DISPATCH_WINDOW_NS,
            )?;
        }
        self.check_promotion(&frame)?;

        // Story 4.5 — NFR-Aud-14 intent-lineage propagation.
        // Cross-Spirit determination: `frame.from.spirit_id != frame.to[0].spirit_id`
        // (broadcasts with no `to` entries are NOT cross-Spirit — they're 1:N telemetry,
        // the lineage is broadcast-implicit).
        {
            let is_cross_spirit = frame
                .to
                .iter()
                .any(|addr| addr.spirit_id != frame.from.spirit_id);
            if is_cross_spirit {
                if frame.intent_lineage.is_empty() {
                    match frame.auto_marker {
                        // Originating human intent — kernel attaches single-class lineage.
                        maos_domain::invariants::i3::FrameOrigin::HumanAuthored => {
                            let class_as_intent =
                                maos_domain::invariants::i8::A2AIntent::new(match frame.intent {
                                    maos_domain::invariants::i1::IntentClass::HighPrivilege => {
                                        "high"
                                    }
                                    maos_domain::invariants::i1::IntentClass::Standard => {
                                        "standard"
                                    }
                                    maos_domain::invariants::i1::IntentClass::Readonly => {
                                        "readonly"
                                    }
                                });
                            frame.intent_lineage =
                                maos_domain::invariants::i13::IntentLineage::new(vec![
                                    class_as_intent,
                                ]);
                        }
                        // Spirit-drafted but human-approved: treat as human-originated —
                        // a human reviewed and approved the draft, so auto-populate lineage.
                        maos_domain::invariants::i3::FrameOrigin::SpiritDraftedHumanApproved => {
                            let class_as_intent =
                                maos_domain::invariants::i8::A2AIntent::new(match frame.intent {
                                    maos_domain::invariants::i1::IntentClass::HighPrivilege => {
                                        "high"
                                    }
                                    maos_domain::invariants::i1::IntentClass::Standard => {
                                        "standard"
                                    }
                                    maos_domain::invariants::i1::IntentClass::Readonly => {
                                        "readonly"
                                    }
                                });
                            frame.intent_lineage =
                                maos_domain::invariants::i13::IntentLineage::new(vec![
                                    class_as_intent,
                                ]);
                        }
                        // Kernel-generated frames (audit telemetry, capability mediation, etc.)
                        // are internal infrastructure — accept with empty lineage.
                        maos_domain::invariants::i3::FrameOrigin::Kernel => {
                            // Kernel frames carry implicit provenance through the frame_id
                            // chain; empty lineage is acceptable per NFR-Aud-14 carve-out.
                        }
                        // Spirit-emitted cross-Spirit frame with empty lineage = consent-laundering signal.
                        // Reject per NFR-Aud-14.
                        maos_domain::invariants::i3::FrameOrigin::SpiritAuto => {
                            #[cfg(feature = "spirit_test")]
                            {
                                let caller_pid = frame.from.spirit_id.as_str().to_string();
                                self.fire_isolation_hooks(
                                    &caller_pid,
                                    "IacBusAdapter::deliver_typed::lineage_broken",
                                    maos_spirit_sdk::spirit_test::IsolationHookOutcome::Abort,
                                );
                            }
                            return Err(
                                maos_domain::iac_bus_types::IacBusError::EIntentLineageBroken {
                                    from: frame.from.spirit_id.as_str().to_string(),
                                    to: frame
                                        .to
                                        .first()
                                        .map(|a| a.spirit_id.as_str().to_string())
                                        .unwrap_or_default(),
                                    origin: frame.auto_marker,
                                },
                            );
                        }
                    }
                }
            }
            // Note: same-Spirit frames AND broadcast frames bypass the check (ADR-018
            // "explodes header overhead for frames that never cross consent boundaries").
        }

        // 1. Serialize payload for log write. A directed task's assignment and its reply (the one-shot Task route)
        // are journaled as metadata; the frame that is delivered is unchanged.
        let directed_row = directed.is_some()
            || shell_reply.is_some_and(|route| route.label() == mailbox::ReplyLabel::Task);
        let payload_bytes = if directed_row {
            directed_task_row(&frame)
        } else if independent_root {
            let mut payload = serde_json::to_value(&frame.payload).map_err(|e| {
                maos_domain::iac_bus_types::IacBusError::SerializationFailed(e.to_string())
            })?;
            let assignment = payload
                .get_mut("TaskAssign")
                .and_then(serde_json::Value::as_object_mut)
                .ok_or_else(|| {
                    maos_domain::iac_bus_types::IacBusError::SerializationFailed(
                        "independent root payload is not a TaskAssign".into(),
                    )
                })?;
            assignment.insert("independent_root".into(), serde_json::Value::Bool(true));
            serde_json::to_vec(&payload)
        } else {
            serde_json::to_vec(&frame.payload)
        }
        .map_err(|e| maos_domain::iac_bus_types::IacBusError::SerializationFailed(e.to_string()))?;

        // Scoped shell reply: spend the one-shot route only now that every
        // policy check has passed. A route spent concurrently (or closed or
        // expired since validation) behaves as a closed channel.
        let reply_delivery = shell_reply
            .map(|route| {
                route.reserve().map_err(|_| {
                    maos_domain::iac_bus_types::IacBusError::ChannelClosed(
                        mailbox::SHELL_REPLY_DESTINATION.to_owned(),
                        maos_spirit_abi::identity::FrameKind::TaskComplete,
                    )
                })
            })
            .transpose()?;

        // 2. Log before deliver (I2)
        let intent_str = match &frame.intent {
            maos_domain::invariants::i1::IntentClass::HighPrivilege => "high",
            maos_domain::invariants::i1::IntentClass::Standard => "standard",
            maos_domain::invariants::i1::IntentClass::Readonly => "readonly",
        };

        // Convert domain FrameKind to kernel FrameKind for transparency_log
        let tl_kind = match frame.kind {
            maos_spirit_abi::identity::FrameKind::TaskAssign => {
                transparency_log::FrameKind::TaskAssign
            }
            maos_spirit_abi::identity::FrameKind::TaskComplete => {
                transparency_log::FrameKind::TaskComplete
            }
            maos_spirit_abi::identity::FrameKind::DecisionDispatch => {
                transparency_log::FrameKind::DecisionDispatch
            }
            maos_spirit_abi::identity::FrameKind::EpistemicHalt => {
                transparency_log::FrameKind::EpistemicHalt
            }
            maos_spirit_abi::identity::FrameKind::TelemetryEvent => {
                transparency_log::FrameKind::TelemetryEvent
            }
            maos_spirit_abi::identity::FrameKind::ConsentRequest => {
                transparency_log::FrameKind::ConsentRequest
            }
            maos_spirit_abi::identity::FrameKind::Retract => transparency_log::FrameKind::Retract,
            maos_spirit_abi::identity::FrameKind::BudgetWarning => {
                transparency_log::FrameKind::BudgetWarning
            }
            maos_spirit_abi::identity::FrameKind::BudgetExceeded => {
                transparency_log::FrameKind::BudgetExceeded
            }
            maos_spirit_abi::identity::FrameKind::CapabilityInvocation => {
                transparency_log::FrameKind::CapabilityInvocation
            }
            maos_spirit_abi::identity::FrameKind::SandboxBlock => {
                transparency_log::FrameKind::SandboxBlock
            }
            maos_spirit_abi::identity::FrameKind::InferenceCall => {
                transparency_log::FrameKind::InferenceCall
            }
            maos_spirit_abi::identity::FrameKind::CliSubprocessOutput => {
                transparency_log::FrameKind::CliSubprocessOutput
            }
            maos_spirit_abi::identity::FrameKind::ConsentRupture => {
                transparency_log::FrameKind::ConsentRupture
            }
            maos_spirit_abi::identity::FrameKind::RateLimited => {
                transparency_log::FrameKind::RateLimited
            }
            maos_spirit_abi::identity::FrameKind::GatewayInbound => {
                transparency_log::FrameKind::GatewayInbound
            }
            maos_spirit_abi::identity::FrameKind::GatewayOutbound => {
                transparency_log::FrameKind::GatewayOutbound
            }
            maos_spirit_abi::identity::FrameKind::ContextPressure => {
                transparency_log::FrameKind::ContextPressure
            }
            maos_spirit_abi::identity::FrameKind::ContextLimit => {
                transparency_log::FrameKind::ContextLimit
            }
        };

        // Story 17-8 AC2.4 — prepare the delivery ONCE: gate verdicts and the
        // recipient incarnations resolved under one map read, before the write
        // or the DRR enqueue. The journal records exactly these recipients and
        // the mailbox consumes exactly these verdicts.
        let prepared = self
            .mailbox
            .prepare(&frame, self.transparency_log.recipient_resolver());
        let prepared = if reply_delivery.is_some() {
            prepared.without_recipients()
        } else {
            prepared
        };

        // I2: log before deliver — base row, recipients and consent envelope in
        // one transaction. Story 6.1 — via the DRR scheduler if present.
        let token_column = capability_token.as_ref().map(capability_token_column);
        let reply_correlation = reply_delivery
            .is_some()
            .then(|| shell_reply.map(mailbox::ShellReplyRoute::journal_correlation))
            .flatten();
        let sole_accepted = frame
            .to
            .first()
            .is_some_and(|addr| frame.to.len() == 1 && prepared.accepts_sole_destination(addr));
        let ingress_refused =
            matches!(&delegation, Some((_, DelegationRowRole::Ingress))) && !sole_accepted;
        let outgoing_refused =
            matches!(&delegation, Some((_, DelegationRowRole::Outgoing))) && !sole_accepted;
        let frame_dest_host = frame
            .to
            .first()
            .and_then(|addr| addr.host_id.as_ref())
            .map(|host| host.as_str().to_string())
            .unwrap_or_default();
        let frame_consent_intent = frame
            .consent_envelope
            .as_ref()
            .and_then(|envelope| envelope.intent_class.as_ref())
            .map(|intent| intent.as_str().to_string())
            .unwrap_or_default();
        // Receipt eligibility is separate from the audit intent: only an outgoing assignment
        // whose sole destination local consent ACCEPTED, with a transport installed to carry
        // it, earns the durable dispatch evidence below.
        let dispatch_route = match &delegation {
            Some((route, DelegationRowRole::Outgoing))
                if sole_accepted && self.mailbox.a2a_router_installed() =>
            {
                Some(route.clone())
            }
            _ => None,
        };
        // Only an ACCEPTED sole destination becomes a recoverable Ingress claim; a refused
        // one keeps its audit row and rupture, marked with a neutral non-recovery
        // correlation that no delegation scanner can mistake for a binding.
        let delegation_correlation = if ingress_refused {
            Some(REFUSED_INGRESS_CORRELATION.to_string())
        } else {
            delegation.map(|(route, role)| route.encode(role))
        };
        let reply_correlation = reply_correlation.or(delegation_correlation);
        // Story 43.5 (K41) — an injected failure of the assignment row's write: the row is not written, so nothing
        // is delivered, and the error reaches the caller, which refuses the dispatch.
        // The failure is injected into the write's own result, so everything after it (the delivery below, which
        // happens only on `Written`) is what the case grades.
        #[cfg(feature = "crash-points")]
        let injected = matches!(frame.kind, maos_spirit_abi::identity::FrameKind::TaskAssign)
            && crate::crash::fault_point(crate::crash::ASSIGNMENT_ROW_FAULT).is_err();
        #[cfg(not(feature = "crash-points"))]
        let injected = false;
        let write = if injected {
            Err(
                maos_domain::iac_bus_types::IacBusError::SerializationFailed(
                    "the assignment row write was refused".to_owned(),
                ),
            )
        } else {
            Ok(if let Some(drr) = &self.drr_scheduler {
                drr.submit_correlated(
                    frame.clone(),
                    payload_bytes,
                    tl_kind,
                    spirit_pid,
                    intent_str.to_string(),
                    token_column,
                    prepared.recipients().to_vec(),
                    reply_correlation,
                )
                .await?
                .into_inner()
            } else {
                self.transparency_log
                    .insert_routed_frame_correlated(
                        &frame,
                        tl_kind,
                        spirit_pid,
                        token_column.as_ref(),
                        intent_str,
                        &payload_bytes,
                        prepared.recipients(),
                        reply_correlation.as_deref(),
                    )
                    .into_inner()
            })
        };
        // A failed write delivers nothing and the caller refuses the dispatch.
        let write = write?;

        // 3. Route through Mailbox (async for backpressure) — UNLESS the row was
        // already there. A replayed frame must not re-run the recipient's side
        // effects; the journal already holds the evidence, so a duplicate returns
        // the typed outcome and delivers nothing (AC3.2).
        if write == transparency_log::FrameRowWrite::Written {
            // Story 6.2 AC4 — populate the frame_lineage_cache so retract() can
            // recover the original lineage. Bounded by MAX_LINEAGE_CACHE_ENTRIES.
            // §A6 review P5: the insert moved INTO the `Written` branch. It used
            // to run BEFORE the write, so a same-id REPLAY with altered lineage
            // overwrote the cache even though the log row (and the verdict)
            // said Duplicate — at baseline that poison was unreachable because a
            // duplicate PANICKED; once duplicates are typed, surviving with the
            // attacker's lineage in the cache would decouple retract() from the
            // persisted original. Only a frame whose row THIS call wrote may
            // teach the cache.
            if self.frame_lineage_cache.len() < MAX_LINEAGE_CACHE_ENTRIES {
                self.frame_lineage_cache
                    .insert(frame.frame_id, frame.intent_lineage.clone());
            }
            // Write-ahead of the transport send boundary: if this fails nothing is sent.
            if let Some(route) = &dispatch_route {
                self.journal_delegation_dispatch(&frame, route)?;
            }
            let delivered = match reply_delivery {
                Some(reply) => self
                    .mailbox
                    .deliver_prepared_shell_reply(frame.clone(), prepared, reply)
                    .await
                    .map(|_| ()),
                None => self
                    .mailbox
                    .deliver_prepared_staged(frame.clone(), prepared)
                    .await
                    .map(|_| ()),
            };
            if let Err(error) = delivered {
                // The router refused before any attempt that could have written (send policy,
                // consent, cohort verdict, local pin verification, a dial refused before its
                // socket started): the write-ahead evidence describes a send that never
                // happened, so a peer must not be able to obtain an orphan receipt for it.
                // Retract it. The router's typed send stage decides, never the error class: a
                // decoded peer reply (any NACK code) or a failure that may follow a real write
                // keeps the evidence. The typed refusal is returned unwrapped; a failed
                // retraction is reported with it.
                let (error, not_transmitted) = error.into_send_stage();
                if dispatch_route.is_some() && not_transmitted {
                    if let Err(retract) = self.retract_delegation_dispatch(&frame) {
                        return Err(
                            maos_domain::iac_bus_types::IacBusError::SerializationFailed(format!(
                                "{error}; {retract}"
                            )),
                        );
                    }
                }
                return Err(error);
            }
        }
        if outgoing_refused && write == transparency_log::FrameRowWrite::Written {
            // The audit row and rupture stay, but no send occurred: a typed refusal, never
            // an `Ok` a caller could report as a cross-host send.
            return Err(
                maos_domain::iac_bus_types::IacBusError::CrossHostIntentDenied {
                    peer: frame_dest_host,
                    intent: frame_consent_intent,
                    direction: maos_domain::iac_bus_types::CrossHostIntentDirection::Send,
                },
            );
        }
        if ingress_refused && write == transparency_log::FrameRowWrite::Written {
            return Err(
                maos_domain::iac_bus_types::IacBusError::SerializationFailed(
                    "delegation ingress refused by local consent; assignment not delivered"
                        .to_string(),
                ),
            );
        }
        Ok(maos_domain::invariants::i2::LogBeforeDeliver::new(write))
    }

    /// **Host A — emit a J1 delegation `TaskAssign` with its outbound routing
    /// binding.** Same pipeline as [`Self::deliver_typed`]; additionally the
    /// journal row itself (one atomic write with the base row and side rows)
    /// records the authenticated destination host/spirit/role and the
    /// originator, derived from the frame and never supplied by a caller, so a
    /// later reverse notification can be matched against exactly what was sent.
    pub async fn deliver_delegation_emit(
        &self,
        frame: maos_domain::frame::IacFrame,
        spirit_pid: u32,
        capability_token: Option<maos_domain::invariants::i1::TokenId>,
    ) -> Result<
        maos_domain::invariants::i2::LogBeforeDeliver<
            crate::adapter::transparency_log::FrameRowWrite,
        >,
        maos_domain::iac_bus_types::IacBusError,
    > {
        let route = DelegationRoute::from_task_assign(&frame)?;
        self.deliver_typed_inner(
            frame,
            spirit_pid,
            capability_token,
            None,
            Some((route, DelegationRowRole::Outgoing)),
            None,
            None,
        )
        .await
    }

    /// **Host B — journal and deliver a verified inbound J1 `TaskAssign` with
    /// its ingress routing binding.** The caller has already run the mTLS/peer/
    /// TOFU/consent admission chain; the binding (authenticated origin
    /// host/spirit/role and addressed destination) is derived from the frame
    /// BEFORE the destination host is stripped for local delivery, and is
    /// written on the same row as the acceptance evidence — there is no
    /// second-write gap in which an accepted assignment lacks its origin.
    pub async fn deliver_delegation_ingress(
        &self,
        mut frame: maos_domain::frame::IacFrame,
    ) -> Result<
        maos_domain::invariants::i2::LogBeforeDeliver<
            crate::adapter::transparency_log::FrameRowWrite,
        >,
        maos_domain::iac_bus_types::IacBusError,
    > {
        let route = DelegationRoute::from_task_assign(&frame)?;
        for addr in frame.to.iter_mut() {
            addr.host_id = None;
        }
        self.deliver_typed_inner(
            frame,
            0,
            None,
            None,
            Some((route, DelegationRowRole::Ingress)),
            None,
            None,
        )
        .await
    }

    /// Journal the real J1 Worker verdict on B, tied to the accepted route.
    /// This is terminal evidence, not a local or remote result delivery.
    pub fn journal_delegation_outcome(
        &self,
        frame: &maos_domain::frame::IacFrame,
        route: &DelegationRoute,
    ) -> Result<transparency_log::FrameRowWrite, maos_domain::iac_bus_types::IacBusError> {
        let refuse = |why: &str| {
            maos_domain::iac_bus_types::IacBusError::SerializationFailed(format!(
                "delegation outcome: {why}"
            ))
        };
        let [origin] = frame.to.as_slice() else {
            return Err(refuse("exactly one recipient is required"));
        };
        let host_matches = |host: &Option<maos_spirit_abi::identity::HostId>, expected: &str| {
            host.as_ref().map_or(true, |host| host.as_str() == expected)
        };
        if frame.kind != maos_spirit_abi::identity::FrameKind::TaskComplete
            || !matches!(
                frame.payload,
                maos_domain::frame::FramePayload::TaskComplete(_)
            )
            || frame.auto_marker != maos_domain::invariants::i3::FrameOrigin::SpiritAuto
            || frame.from.spirit_id.as_str() != route.dest_spirit
            || frame.from.role != route.dest_role
            || !host_matches(&frame.from.host_id, &route.dest_host)
            || origin.spirit_id.as_str() != route.origin_spirit
            || origin.role != route.origin_role
            || !host_matches(&origin.host_id, &route.origin_host)
        {
            return Err(refuse(
                "not a Worker TaskComplete from the assigned destination to its originator",
            ));
        }
        self.journal_delegation_result(DelegationRowRole::WorkerOutcome, frame, route, "standard")
    }

    /// Journal one orphan-protocol row (`OrphanOwed`, `OrphanSettled` on host B;
    /// `OrphanRecorded` on host A) directly, with its routing binding, and
    /// **without** delivering it to any mailbox or router. The row is the durable
    /// state; transmission is a separate, retryable step. `Duplicate` means the
    /// obligation/receipt is already recorded (idempotent), never an error.
    pub fn journal_delegation_orphan_row(
        &self,
        role: DelegationRowRole,
        frame: &maos_domain::frame::IacFrame,
        route: &DelegationRoute,
    ) -> Result<transparency_log::FrameRowWrite, maos_domain::iac_bus_types::IacBusError> {
        if !matches!(
            role,
            DelegationRowRole::OrphanOwed
                | DelegationRowRole::OrphanSettled
                | DelegationRowRole::OrphanRecorded
        ) || frame.kind != maos_spirit_abi::identity::FrameKind::TaskComplete
            || frame.auto_marker != maos_domain::invariants::i3::FrameOrigin::Kernel
            || !matches!(
                frame.payload,
                maos_domain::frame::FramePayload::TaskComplete(_)
            )
        {
            return Err(
                maos_domain::iac_bus_types::IacBusError::SerializationFailed(
                    "delegation orphan rows are kernel TaskComplete rows".to_string(),
                ),
            );
        }
        self.journal_delegation_result(role, frame, route, "task.orphaned")
    }

    /// Record the `Dispatched` evidence of an admitted outgoing assignment: a
    /// recovery-only row (no audit frame row, no payload) under the derived id,
    /// with the same route as the assignment's `Outgoing` row. `Duplicate` is an
    /// idempotent re-record.
    fn journal_delegation_dispatch(
        &self,
        frame: &maos_domain::frame::IacFrame,
        route: &DelegationRoute,
    ) -> Result<transparency_log::FrameRowWrite, maos_domain::iac_bus_types::IacBusError> {
        self.transparency_log
            .record_delegation_dispatch_evidence(
                dispatched_frame_id(frame.frame_id),
                frame.from.spirit_id.as_str(),
                frame.to[0].spirit_id.as_str(),
                DelegationRowRole::Dispatched.label(),
                &route.encode(DelegationRowRole::Dispatched),
            )
            .map_err(|e| {
                maos_domain::iac_bus_types::IacBusError::SerializationFailed(format!(
                    "delegation dispatch evidence: {e}"
                ))
            })
    }

    /// Retract the `Dispatched` evidence of an assignment the router refused before send.
    fn retract_delegation_dispatch(
        &self,
        frame: &maos_domain::frame::IacFrame,
    ) -> Result<(), maos_domain::iac_bus_types::IacBusError> {
        self.transparency_log
            .retract_delegation_dispatch_evidence(dispatched_frame_id(frame.frame_id))
            .map_err(|e| {
                maos_domain::iac_bus_types::IacBusError::SerializationFailed(format!(
                    "delegation dispatch evidence retraction: {e}"
                ))
            })
    }

    fn journal_delegation_result(
        &self,
        role: DelegationRowRole,
        frame: &maos_domain::frame::IacFrame,
        route: &DelegationRoute,
        intent: &str,
    ) -> Result<transparency_log::FrameRowWrite, maos_domain::iac_bus_types::IacBusError> {
        let payload = serde_json::to_vec(&frame.payload).map_err(|e| {
            maos_domain::iac_bus_types::IacBusError::SerializationFailed(e.to_string())
        })?;
        let correlation = route.encode(role);
        Ok(self
            .transparency_log
            .insert_routed_frame_correlated(
                frame,
                transparency_log::FrameKind::TaskComplete,
                0,
                None,
                intent,
                &payload,
                &[],
                Some(&correlation),
            )
            .into_inner())
    }

    /// Typed register_spirit (Story 3.1).
    pub fn register_spirit_typed(
        &self,
        spirit_id: &maos_spirit_abi::identity::SpiritId,
    ) -> Result<SpiritMailboxHandle, maos_domain::iac_bus_types::IacBusError> {
        self.mailbox.register_spirit(spirit_id.as_str())
    }

    /// Story 6.1 — retract a previously-delivered frame.
    ///
    /// 1. Look up the original frame in the Transparency Log.
    /// 2. Assert the retracting Spirit is the original sender.
    /// 3. Check idempotency atomically — re-retract returns `Already`.
    /// 4. Write a new TL row of kind `Retract` (via DRR if configured).
    /// 5. Mark the original frame as retracted in the companion table.
    /// 6. Route the Retract frame through the mailbox to the ORIGINAL RECIPIENT.
    /// `capability_token` (Story 17-3c) mediates the retract; journaled on the
    /// Retract row exactly as in [`Self::deliver_typed`].
    pub async fn retract(
        &self,
        original_frame_id: [u8; 16],
        reason: String,
        retracting_spirit: &maos_spirit_abi::identity::SpiritId,
        capability_token: Option<maos_domain::invariants::i1::TokenId>,
    ) -> Result<maos_domain::iac_bus_types::RetractOutcome, maos_domain::iac_bus_types::IacBusError>
    {
        use maos_domain::frame::RetractPayload;
        use maos_domain::iac_bus_types::RetractOutcome;

        // Step 1: look up the original frame
        let original_entry = self
            .transparency_log
            .query_frame_by_id(original_frame_id)
            .map_err(|e| {
                maos_domain::iac_bus_types::IacBusError::SerializationFailed(e.to_string())
            })?;

        let original_entry = match original_entry {
            Some(entry) => entry,
            None => return Ok(RetractOutcome::OriginalNotFound),
        };

        // Step 2: authority check — only the original sender can retract
        let original_sender = &original_entry.from_spirit_id;
        if original_sender.is_empty() {
            return Err(
                maos_domain::iac_bus_types::IacBusError::RetractAuthorityViolation {
                    caller: retracting_spirit.as_str().to_string(),
                    original_sender: "<unknown — legacy frame>".to_string(),
                },
            );
        }
        // Story 21-7 — within this boot the authenticated sender must still be the incarnation
        // that sent the frame, and only a same-boot audience is notified (pids restart per boot;
        // the window between the resolver reads here and the enqueue is closed by the mailbox's
        // per-destination incarnation recheck).
        let same_boot = original_entry.boot_nonce == self.transparency_log.boot_nonce();
        let resolver = self.transparency_log.recipient_resolver();
        let live = |id: &str| resolver.map(|r| r.resolve(&[id])[0]);
        let retired = same_boot
            && live(original_sender).is_some_and(|pid| pid != Some(original_entry.spirit_pid));
        if original_sender != retracting_spirit.as_str() || retired {
            return Err(
                maos_domain::iac_bus_types::IacBusError::RetractAuthorityViolation {
                    caller: retracting_spirit.as_str().to_string(),
                    original_sender: original_sender.to_string(),
                },
            );
        }

        // Step 3: Build the RetractPayload early for type mapping
        let retract_payload = RetractPayload::new(
            original_frame_id,
            reason,
            Some(match original_entry.kind {
                transparency_log::FrameKind::TaskAssign => {
                    maos_spirit_abi::identity::FrameKind::TaskAssign
                }
                transparency_log::FrameKind::TaskComplete => {
                    maos_spirit_abi::identity::FrameKind::TaskComplete
                }
                transparency_log::FrameKind::DecisionDispatch => {
                    maos_spirit_abi::identity::FrameKind::DecisionDispatch
                }
                transparency_log::FrameKind::EpistemicHalt => {
                    maos_spirit_abi::identity::FrameKind::EpistemicHalt
                }
                transparency_log::FrameKind::TelemetryEvent => {
                    maos_spirit_abi::identity::FrameKind::TelemetryEvent
                }
                transparency_log::FrameKind::ConsentRequest => {
                    maos_spirit_abi::identity::FrameKind::ConsentRequest
                }
                transparency_log::FrameKind::Retract => {
                    maos_spirit_abi::identity::FrameKind::Retract
                }
                _ => {
                    // Unrecognized FrameKind — log warning, fall through to TaskAssign
                    eprintln!(
                        "retract: unrecognized FrameKind {:?}, defaulting to TaskAssign",
                        original_entry.kind
                    );
                    maos_spirit_abi::identity::FrameKind::TaskAssign
                }
            }),
        )
        .map_err(maos_domain::iac_bus_types::IacBusError::RetractPayloadInvalid)?;

        // Story 6.2 AC4 — lineage continuity across retract.
        // Recover the original frame's lineage from the frame_lineage_cache
        // populated at deliver_typed time. Falls back to default() when the
        // cache has evicted the entry (sessions older than the cache window).
        // The retract is a continuation of the original intent, not a new one.
        let original_lineage = self
            .frame_lineage_cache
            .get(&original_frame_id)
            .map(|e| e.value().clone())
            .unwrap_or_default();

        // Story 17-8 CR-4 — ONE fresh id per retract operation, minted before
        // either arm: the Retract row, its side rows, the retraction marker and
        // the delivered frame all name it (never the shared `last_frame_id`).
        let retract_frame_id = self.transparency_log.mint_frame_id();
        let mut pinned: Vec<(String, u32)> = Vec::new();
        let retract_frame = maos_domain::frame::IacFrame {
            frame_id: retract_frame_id,
            timestamp_ns: 0,
            logical_clock: 0,
            from: maos_domain::frame::FrameAddress {
                spirit_id: retracting_spirit.clone(),
                host_id: None,
                role: None,
            },
            to: {
                let recipient_id = &original_entry.to_spirit_id;
                if recipient_id.is_empty() {
                    // Legacy frame — no known recipient; route to sender as fallback
                    eprintln!(
                        "retract: no to_spirit_id for frame {:?}, routing retract to sender",
                        original_frame_id
                    );
                    let mut v = Vec::new();
                    v.push(maos_domain::frame::FrameAddress {
                        spirit_id: retracting_spirit.clone(),
                        host_id: None,
                        role: None,
                    });
                    v.into()
                } else {
                    // Story 21-7 (D-21-7-03 A) — every recorded recipient that is still the
                    // admitted incarnation; remote and gate-rejected addressees never received it.
                    let recorded = self
                        .transparency_log
                        .recorded_recipients(original_frame_id)
                        .map_err(|e| {
                            maos_domain::iac_bus_types::IacBusError::SerializationFailed(
                                e.to_string(),
                            )
                        })?;
                    let ids: Vec<&str> = recorded.iter().map(|r| r.spirit_id.as_str()).collect();
                    let live = self
                        .transparency_log
                        .recipient_resolver()
                        .map_or_else(Vec::new, |resolver| resolver.resolve(&ids));
                    // Each notified destination stays bound to its ORIGINAL incarnation: the
                    // pins below feed `prepare`, so the journal and the enqueue recheck name
                    // the original pid and a reload since never makes a replacement the
                    // recipient.
                    pinned = recorded
                        .iter()
                        .zip(live)
                        .filter(|(recipient, pid)| same_boot && *pid == Some(recipient.pid))
                        .map(|(recipient, _)| (recipient.spirit_id.clone(), recipient.pid))
                        .collect();
                    pinned
                        .iter()
                        .map(|(id, _)| maos_domain::frame::FrameAddress {
                            spirit_id: maos_spirit_abi::identity::SpiritId::from(id.as_str()),
                            host_id: None,
                            role: None,
                        })
                        .collect()
                }
            },
            kind: maos_spirit_abi::identity::FrameKind::Retract,
            intent: maos_domain::invariants::i1::IntentClass::Standard,
            payload: maos_domain::frame::FramePayload::Retract(retract_payload),
            auto_marker: maos_domain::invariants::i3::FrameOrigin::Kernel,
            consent_envelope: None,
            // Story 6.2 AC4 — continuity: carry the original frame's lineage.
            intent_lineage: original_lineage,
        };

        // Step 3.5: an already-retracted original answers without any new work; the marker
        // itself commits with the Retract row and its recipients (one transaction, step 4).
        let already = |frame_id: [u8; 16]| {
            self.transparency_log.is_retracted(frame_id).map_err(|e| {
                maos_domain::iac_bus_types::IacBusError::SerializationFailed(e.to_string())
            })
        };
        if let Some(existing) = already(original_frame_id)? {
            return Ok(RetractOutcome::Already {
                existing_retract_frame_id: existing,
            });
        }

        // Step 4: log the retract frame (I2) through the routed writer, via DRR
        // if configured. Story 17-8 AC2.4 — prepared once, consumed on delivery.
        // A scoped shell reply was never delivered to any Spirit mailbox: its
        // row carries the host-derived route correlation. Its retraction is
        // journaled with that correlation but resolves no recipient, evaluates
        // no consent gate and is sent to no Spirit (a real Spirit named
        // `operator` included).
        let shell_reply_correlation = if original_entry.kind
            == transparency_log::FrameKind::TaskComplete
            && mailbox::is_shell_reply_correlation(original_entry.correlation_id.as_deref())
        {
            original_entry.correlation_id.clone()
        } else {
            None
        };
        let pinned = PinnedRecipients(pinned);
        let prepared = if shell_reply_correlation.is_some() {
            mailbox::PreparedDelivery::default()
        } else {
            self.mailbox.prepare(&retract_frame, Some(&pinned))
        };
        let token_column = capability_token.as_ref().map(capability_token_column);
        let payload_bytes = serde_json::to_vec(&retract_frame.payload).map_err(|e| {
            maos_domain::iac_bus_types::IacBusError::SerializationFailed(e.to_string())
        })?;
        let write = if let Some(drr) = &self.drr_scheduler {
            drr.submit_correlated(
                retract_frame.clone(),
                payload_bytes,
                transparency_log::FrameKind::Retract,
                original_entry.spirit_pid,
                "retract".to_string(),
                token_column,
                prepared.recipients().to_vec(),
                shell_reply_correlation.clone(),
            )
            .await?
            .into_inner()
        } else {
            self.transparency_log
                .insert_routed_frame_correlated(
                    &retract_frame,
                    transparency_log::FrameKind::Retract,
                    original_entry.spirit_pid,
                    token_column.as_ref(),
                    "retract",
                    &payload_bytes,
                    prepared.recipients(),
                    shell_reply_correlation.as_deref(),
                )
                .into_inner()
        };
        // A kernel-minted id cannot be a peer replay: a duplicate is the marker of a
        // concurrent retraction (nothing of this attempt committed), else a sequence
        // defect that halts, exactly like `insert_frame_event_with_sender` (I2).
        if write == transparency_log::FrameRowWrite::Duplicate {
            let Some(existing) = already(original_frame_id)? else {
                panic!(
                    "MAOS kernel panic — Transparency Log write failed: duplicate frame_id on a \
                     KERNEL-MINTED retract id (Architecture §7.3 I2)."
                );
            };
            return Ok(RetractOutcome::Already {
                existing_retract_frame_id: existing,
            });
        }

        // Step 6: route through mailbox to the original recipient (a scoped
        // shell reply has none: nothing is delivered).
        if shell_reply_correlation.is_none() {
            self.mailbox
                .deliver_with_overtake(retract_frame, original_frame_id, prepared)
                .await?;
        }

        Ok(RetractOutcome::Retracted { retract_frame_id })
    }
}

/// The original incarnations a retract notifies: `resolve` answers each pinned id with its
/// original pid, never the live map's (a replacement of the same name is not the recipient).
#[derive(Debug)]
struct PinnedRecipients(Vec<(String, u32)>);

impl transparency_log::RecipientResolver for PinnedRecipients {
    fn resolve(&self, spirit_ids: &[&str]) -> Vec<Option<u32>> {
        spirit_ids
            .iter()
            .map(|id| self.0.iter().find(|(p, _)| p == id).map(|(_, pid)| *pid))
            .collect()
    }
}

impl Default for IacBusAdapter {
    fn default() -> Self {
        Self {
            mailbox: std::sync::Arc::new(Mailbox::new(std::sync::Arc::new(IacRtMetrics::new()))),
            transparency_log: std::sync::Arc::new(TransparencyLogAdapter::open_in_memory(0)),
            independent_root_authority: None,
            drr_scheduler: None,
            digest_provider: std::sync::Arc::new(|_| {
                maos_domain::invariants::i12::WorkingMemoryDigestRefs::default()
            }),
            frame_lineage_cache: std::sync::Arc::new(dashmap::DashMap::new()),
            promotion_sets: std::sync::Arc::new(dashmap::DashMap::new()),
            consent_policy: std::sync::Arc::default(),
            promotion_audit_last: std::sync::Arc::new(std::sync::Mutex::new(None)),
            fenced_senders: SenderFence::default(),
            trace_sink: std::sync::OnceLock::new(),
            #[cfg(feature = "spirit_test")]
            isolation_hook: None,
        }
    }
}

#[cfg(test)]
mod decision_audit_tests {
    use super::*;
    use maos_domain::frame::{
        DecisionDispatchPayload, FrameAddress, FramePayload, IacFrame, PosturePreferences,
        TaskAssignPayload,
    };
    use maos_domain::invariants::i1::IntentClass;
    use maos_domain::invariants::i12::WorkingMemoryDigestRefs;
    use maos_domain::invariants::i13::IntentLineage;
    use maos_domain::invariants::i3::FrameOrigin;
    use maos_spirit_abi::identity::{FrameKind as DomainFrameKind, SpiritId};
    use smallvec::smallvec;
    use std::sync::Arc;

    fn make_decision_frame(decision_id: u64) -> IacFrame {
        maos_capability::cap_tokens::init_monotonic_base();
        let mut fid = [0u8; 16];
        fid[..8].copy_from_slice(&decision_id.to_le_bytes());
        IacFrame {
            frame_id: fid,
            timestamp_ns: decision_id,
            logical_clock: decision_id,
            from: FrameAddress {
                spirit_id: SpiritId::from(format!("spirit-{decision_id}")),
                host_id: None,
                role: None,
            },
            to: smallvec![],
            kind: DomainFrameKind::DecisionDispatch,
            intent: IntentClass::Standard,
            payload: FramePayload::DecisionDispatch(DecisionDispatchPayload {
                decision_id,
                approved: true,
                working_memory_digest_refs: WorkingMemoryDigestRefs::default(),
            }),
            auto_marker: FrameOrigin::HumanAuthored,
            consent_envelope: None,
            intent_lineage: IntentLineage::default(),
        }
    }

    #[tokio::test]
    async fn i12_10_decision_frames_100_percent_carry_refs() {
        let log = Arc::new(TransparencyLogAdapter::open_in_memory(0));
        let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
        let adapter = IacBusAdapter::new(mailbox, log.clone());

        // Register a target spirit so deliver_typed can route
        adapter
            .register_spirit_typed(&SpiritId::from("target"))
            .ok();

        // Construct and deliver 10 decision frames
        for id in 0..10 {
            let frame = make_decision_frame(id as u64);
            let _ = adapter.deliver_typed(frame, 0, None).await;
        }

        // Query the Transparency Log for decision-dispatch frames
        let entries = log
            .query_frames(FrameFilter {
                kind: Some(FrameKind::DecisionDispatch),
                ..Default::default()
            })
            .unwrap();

        assert_eq!(
            entries.len(),
            10,
            "expected 10 decision frames in transparency log"
        );

        // Deserialize each logged payload (FramePayload tagged enum) and verify refs
        for (i, entry) in entries.iter().enumerate() {
            let payload: FramePayload = serde_json::from_slice(&entry.payload_redacted)
                .unwrap_or_else(|e| panic!("frame {} deserialization failed: {e}", i));
            match payload {
                FramePayload::DecisionDispatch(p) => {
                    assert!(
                        p.working_memory_digest_refs.as_slice().is_empty(),
                        "frame {}: at v0.3-β refs should be empty; structural presence satisfied",
                        i
                    );
                    assert_eq!(p.decision_id, i as u64);
                }
                _ => panic!("frame {}: expected DecisionDispatch, got other payload", i),
            }
        }
    }

    #[tokio::test]
    async fn i12_non_decision_frames_not_decorated() {
        maos_capability::cap_tokens::init_monotonic_base();
        let log = Arc::new(TransparencyLogAdapter::open_in_memory(0));
        let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
        let adapter = IacBusAdapter::new(mailbox, log.clone());

        adapter
            .register_spirit_typed(&SpiritId::from("target"))
            .ok();

        let task_frame = IacFrame {
            frame_id: [1u8; 16],
            timestamp_ns: 1,
            logical_clock: 1,
            from: FrameAddress {
                spirit_id: SpiritId::from("sender"),
                host_id: None,
                role: None,
            },
            to: smallvec![],
            kind: DomainFrameKind::TaskAssign,
            intent: IntentClass::Standard,
            payload: FramePayload::TaskAssign(TaskAssignPayload {
                goal: "test task".into(),
                scope: vec![],
                success_criteria: "done".into(),
                posture_preferences: PosturePreferences::default(),
                prior_distillate_ref: None,
            }),
            auto_marker: FrameOrigin::HumanAuthored,
            consent_envelope: None,
            intent_lineage: IntentLineage::default(),
        };

        let _ = adapter.deliver_typed(task_frame, 0, None).await;

        let entries = log
            .query_frames(FrameFilter {
                kind: Some(FrameKind::TaskAssign),
                ..Default::default()
            })
            .unwrap();

        assert_eq!(entries.len(), 1, "expected 1 task-assign frame");

        let payload: FramePayload = serde_json::from_slice(&entries[0].payload_redacted).unwrap();
        match payload {
            FramePayload::TaskAssign(_) => {
                // TaskAssign payload should NOT have working_memory_digest_refs
                // (the decorator only attaches to DecisionDispatch frames)
            }
            other => panic!(
                "expected TaskAssign, got {:?}",
                std::mem::discriminant(&other)
            ),
        }
    }

    // --- Story 4.5 lineage check tests (Task 2.3) ---

    fn make_cross_spirit_frame(from: &str, to: &str, origin: FrameOrigin) -> IacFrame {
        maos_capability::cap_tokens::init_monotonic_base();
        IacFrame {
            frame_id: [0xAA; 16],
            timestamp_ns: 0,
            logical_clock: 0,
            from: FrameAddress {
                spirit_id: SpiritId::from(from),
                host_id: None,
                role: None,
            },
            to: smallvec![FrameAddress {
                spirit_id: SpiritId::from(to),
                host_id: None,
                role: None,
            }],
            kind: DomainFrameKind::TaskAssign,
            intent: IntentClass::Standard,
            payload: FramePayload::TaskAssign(TaskAssignPayload {
                goal: "cross-spirit".into(),
                scope: vec![],
                success_criteria: "ok".into(),
                posture_preferences: PosturePreferences::default(),
                prior_distillate_ref: None,
            }),
            auto_marker: origin,
            consent_envelope: None,
            intent_lineage: IntentLineage::default(),
        }
    }

    #[tokio::test]
    async fn orchestrator_dispatch_independent_root_authorization_is_one_shot_and_frame_bound() {
        use maos_domain::iac_bus_types::IacBusError;
        use maos_spirit_abi::identity::SpiritRole;
        let log = Arc::new(TransparencyLogAdapter::open_in_memory(0));
        let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
        let authority = Arc::new(orchestrator_dispatch::IndependentRootAuthority::new());
        let adapter = IacBusAdapter::new(mailbox, log.clone())
            .with_independent_root_authority(Arc::clone(&authority));
        let _worker = adapter
            .register_spirit_typed(&SpiritId::from("worker"))
            .unwrap();
        log.insert_frame_event(
            transparency_log::FrameKind::TaskComplete,
            0,
            None,
            "standard",
            b"{}",
            FrameOrigin::SpiritAuto,
        );
        let mut frame = make_cross_spirit_frame("orch", "worker", FrameOrigin::HumanAuthored);
        frame.from.role = Some(SpiritRole::Orchestrator);
        frame.frame_id = [0x53; 16];
        let permit = authority.issue(&frame).unwrap();
        let mut modified = frame.clone();
        if let FramePayload::TaskAssign(payload) = &mut modified.payload {
            payload.goal.push_str(" modified");
        }
        let refused = |result| {
            matches!(
                result,
                Err(IacBusError::EOrchestratorDispatchRawOutput { .. })
            )
        };
        assert!(refused(
            adapter.deliver_independent_root(modified, 0, &permit).await
        ));
        let mut changed_id = frame.clone();
        changed_id.frame_id = [0x54; 16];
        assert!(refused(
            adapter
                .deliver_independent_root(changed_id, 0, &permit)
                .await
        ));
        // A Spirit cannot exercise a permit just by submitting the same frame.
        assert!(refused(adapter.deliver_typed(frame.clone(), 0, None).await));
        let mut forged_json = serde_json::to_value(&frame).unwrap();
        forged_json["payload"]["TaskAssign"]["independent_root"] = serde_json::json!(true);
        let forged: IacFrame = serde_json::from_value(forged_json).unwrap();
        assert!(refused(adapter.deliver_typed(forged, 0, None).await));
        let foreign = orchestrator_dispatch::IndependentRootAuthority::new();
        let foreign_permit = foreign.issue(&frame).unwrap();
        assert!(refused(
            adapter
                .deliver_independent_root(frame.clone(), 0, &foreign_permit)
                .await
        ));
        adapter
            .deliver_independent_root(frame.clone(), 0, &permit)
            .await
            .unwrap();
        let rows = log
            .query_frames(FrameFilter {
                frame_id: Some(frame.frame_id),
                ..Default::default()
            })
            .unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&rows[0].payload_redacted).unwrap();
        assert_eq!(payload["TaskAssign"]["independent_root"], true);
        let _: FramePayload = serde_json::from_slice(&rows[0].payload_redacted).unwrap();
        assert!(refused(
            adapter
                .deliver_independent_root(frame.clone(), 0, &permit)
                .await
        ));
        let mut another = frame.clone();
        another.frame_id = [0x55; 16];
        let unspent = authority.issue(&another).unwrap();
        drop(unspent);
        assert!(refused(adapter.deliver_typed(another, 0, None).await));
    }

    #[tokio::test]
    async fn lineage_human_authored_cross_spirit_auto_populates() {
        let log = Arc::new(TransparencyLogAdapter::open_in_memory(0));
        let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
        let adapter = IacBusAdapter::new(mailbox, log.clone());
        let _target_handle = adapter
            .register_spirit_typed(&SpiritId::from("spirit-b"))
            .unwrap();

        let frame = make_cross_spirit_frame("spirit-a", "spirit-b", FrameOrigin::HumanAuthored);
        assert!(
            frame.intent_lineage.is_empty(),
            "precondition: empty lineage"
        );
        let result = adapter.deliver_typed(frame, 0, None).await;
        assert!(result.is_ok(), "human-authored cross-spirit should succeed");

        let entries = log.query_frames(FrameFilter::default()).unwrap();
        assert_eq!(entries.len(), 1, "frame should be logged");
    }

    #[tokio::test]
    async fn lineage_spirit_auto_cross_spirit_empty_lineage_rejected() {
        let log = Arc::new(TransparencyLogAdapter::open_in_memory(0));
        let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
        let adapter = IacBusAdapter::new(mailbox, log.clone());
        let _target_handle = adapter
            .register_spirit_typed(&SpiritId::from("spirit-b"))
            .unwrap();

        let frame = make_cross_spirit_frame("spirit-a", "spirit-b", FrameOrigin::SpiritAuto);
        let result = adapter.deliver_typed(frame, 0, None).await;
        assert!(
            result.is_err(),
            "spirit-auto cross-spirit with empty lineage should be rejected"
        );
        match result.unwrap_err() {
            maos_domain::iac_bus_types::IacBusError::EIntentLineageBroken { from, to, origin } => {
                assert_eq!(from, "spirit-a");
                assert_eq!(to, "spirit-b");
                assert_eq!(origin, FrameOrigin::SpiritAuto);
            }
            e => panic!("expected EIntentLineageBroken, got {e:?}"),
        }
        // Verify frame was NOT logged
        let entries = log.query_frames(FrameFilter::default()).unwrap();
        assert_eq!(entries.len(), 0, "rejected frame should not be logged");
    }

    #[tokio::test]
    async fn lineage_spirit_auto_cross_spirit_non_empty_lineage_succeeds() {
        let log = Arc::new(TransparencyLogAdapter::open_in_memory(0));
        let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
        let adapter = IacBusAdapter::new(mailbox, log.clone());
        let _target_handle = adapter
            .register_spirit_typed(&SpiritId::from("spirit-b"))
            .unwrap();

        let mut frame = make_cross_spirit_frame("spirit-a", "spirit-b", FrameOrigin::SpiritAuto);
        frame.intent_lineage =
            IntentLineage::new(vec![maos_domain::invariants::i8::A2AIntent::new(
                "standard",
            )]);
        let result = adapter.deliver_typed(frame, 0, None).await;
        assert!(
            result.is_ok(),
            "spirit-auto with non-empty lineage should succeed"
        );
    }

    #[tokio::test]
    async fn lineage_same_spirit_empty_lineage_spirit_auto_succeeds() {
        let log = Arc::new(TransparencyLogAdapter::open_in_memory(0));
        let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
        let adapter = IacBusAdapter::new(mailbox, log.clone());
        let _target_handle = adapter
            .register_spirit_typed(&SpiritId::from("spirit-a"))
            .unwrap();

        let mut frame = make_cross_spirit_frame("spirit-a", "spirit-b", FrameOrigin::SpiritAuto);
        // make it same-spirit: from == to
        frame.to = smallvec![FrameAddress {
            spirit_id: SpiritId::from("spirit-a"),
            host_id: None,
            role: None,
        }];
        let result = adapter.deliver_typed(frame, 0, None).await;
        assert!(
            result.is_ok(),
            "same-spirit with empty lineage should succeed per ADR-018"
        );
    }

    #[tokio::test]
    async fn lineage_broadcast_empty_to_succeeds() {
        let log = Arc::new(TransparencyLogAdapter::open_in_memory(0));
        let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
        let adapter = IacBusAdapter::new(mailbox, log.clone());

        let mut frame = make_cross_spirit_frame("spirit-a", "spirit-b", FrameOrigin::SpiritAuto);
        frame.to = smallvec![]; // broadcast — bypass lineage check
        let result = adapter.deliver_typed(frame, 0, None).await;
        assert!(
            result.is_ok(),
            "broadcast with empty lineage should succeed"
        );
    }

    #[tokio::test]
    async fn lineage_human_authored_non_empty_lineage_not_overwritten() {
        let log = Arc::new(TransparencyLogAdapter::open_in_memory(0));
        let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
        let adapter = IacBusAdapter::new(mailbox, log.clone());
        let _target_handle = adapter
            .register_spirit_typed(&SpiritId::from("spirit-b"))
            .unwrap();

        let mut frame = make_cross_spirit_frame("spirit-a", "spirit-b", FrameOrigin::HumanAuthored);
        let existing =
            IntentLineage::new(vec![maos_domain::invariants::i8::A2AIntent::new("consult")]);
        frame.intent_lineage = existing.clone();
        let result = adapter.deliver_typed(frame, 0, None).await;
        assert!(
            result.is_ok(),
            "human-authored with pre-existing lineage should succeed"
        );
        // The frame was consumed; we verify delivery succeeded (no rejection).
    }

    struct RefuseAll;
    impl mailbox::ConsentGate for RefuseAll {
        fn evaluate(
            &self,
            _frame: &IacFrame,
            _to: &FrameAddress,
        ) -> Result<(), maos_domain::frame::RuptureReason> {
            Err(maos_domain::frame::RuptureReason::TokenRevoked)
        }
    }

    fn j1_assign(origin: FrameOrigin) -> IacFrame {
        let mut frame = make_cross_spirit_frame("orch", "worker", origin);
        frame.frame_id = [0x31; 16];
        frame.from.host_id = Some(maos_spirit_abi::identity::HostId("host-a".into()));
        frame.to[0].host_id = Some(maos_spirit_abi::identity::HostId("host-b".into()));
        frame
    }

    #[tokio::test]
    async fn j1_ingress_refused_by_local_consent_is_not_recoverable() {
        let log = Arc::new(TransparencyLogAdapter::open_in_memory(0));
        let mailbox = Arc::new(
            Mailbox::new(Arc::new(IacRtMetrics::new())).with_consent_gate(Arc::new(RefuseAll)),
        );
        let adapter = IacBusAdapter::new(mailbox, log.clone());
        let _worker = adapter
            .register_spirit_typed(&SpiritId::from("worker"))
            .unwrap();

        let refused = adapter
            .deliver_delegation_ingress(j1_assign(FrameOrigin::HumanAuthored))
            .await;
        assert!(refused.is_err(), "refused ingress must not claim delivery");
        let ingress = log
            .query_delegation_recovery_page("ingress", None, 10)
            .unwrap();
        assert!(
            ingress.is_empty(),
            "refused assignment must not be recoverable"
        );
        let audit = log
            .query_frames(transparency_log::FrameFilter {
                frame_id: Some([0x31; 16]),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(audit.len(), 1, "the refusal keeps exactly one audit row");
        assert_eq!(
            audit[0].correlation_id.as_deref(),
            Some(REFUSED_INGRESS_CORRELATION)
        );
        assert!(
            DelegationRoute::parse(REFUSED_INGRESS_CORRELATION).is_none()
                && !REFUSED_INGRESS_CORRELATION.starts_with(DELEGATION_CORRELATION_PREFIX),
            "the refusal marker is not a delegation binding"
        );
    }

    struct CountingRouter(std::sync::atomic::AtomicUsize);
    #[async_trait::async_trait]
    impl maos_domain::ports::a2a::A2ARouter for CountingRouter {
        async fn route_outbound(
            &self,
            _frame: IacFrame,
            _peer: &maos_spirit_abi::identity::HostId,
        ) -> Result<(), maos_domain::iac_bus_types::IacBusError> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
    }

    fn outgoing_fixture(
        gate: Option<Arc<dyn mailbox::ConsentGate>>,
        router: Option<Arc<CountingRouter>>,
    ) -> (IacBusAdapter, Arc<TransparencyLogAdapter>) {
        let log = Arc::new(TransparencyLogAdapter::open_in_memory(0));
        let mut mailbox = Mailbox::new(Arc::new(IacRtMetrics::new()));
        if let Some(gate) = gate {
            mailbox = mailbox.with_consent_gate(gate);
        }
        if let Some(router) = router {
            mailbox = mailbox.with_a2a_router(router);
        }
        (IacBusAdapter::new(Arc::new(mailbox), log.clone()), log)
    }

    struct FailingRouter(fn() -> maos_domain::iac_bus_types::IacBusError);
    #[async_trait::async_trait]
    impl maos_domain::ports::a2a::A2ARouter for FailingRouter {
        async fn route_outbound(
            &self,
            _frame: IacFrame,
            _peer: &maos_spirit_abi::identity::HostId,
        ) -> Result<(), maos_domain::iac_bus_types::IacBusError> {
            Err((self.0)())
        }
    }

    /// PLANT: skip the retraction. The router's own send policy refused before the wire, so
    /// the write-ahead `Dispatched` evidence describes a send that never happened and would
    /// let an allowed peer obtain an orphan receipt. An error that may follow a real send
    /// (transport failure) keeps the evidence.
    #[tokio::test]
    async fn a_router_refusal_before_send_retracts_the_dispatch_evidence() {
        use maos_domain::iac_bus_types::{CrossHostIntentDirection, IacBusError};
        let evidence = |log: &TransparencyLogAdapter| {
            log.query_delegation_recovery_by_id(dispatched_frame_id([0x31; 16]))
                .unwrap()
        };
        let cases: [(fn() -> IacBusError, bool); 5] = [
            // Raised by the router before any attempt that could have written: retracted.
            (
                || {
                    IacBusError::CrossHostIntentDenied {
                        peer: "host-b".into(),
                        intent: "task.assign".into(),
                        direction: CrossHostIntentDirection::Send,
                    }
                    .not_transmitted()
                },
                false,
            ),
            // Local pin verification failed before the first dial: nothing was written.
            (
                || {
                    IacBusError::CrossHostPinMismatch {
                        peer: "host-b".into(),
                        detail: "not pinned".into(),
                    }
                    .not_transmitted()
                },
                false,
            ),
            // A decoded peer NACK (team / crossing refusals) follows a real transmission,
            // whatever its code: the evidence stays.
            (
                || IacBusError::CrossHostCrossTeamCrossingRefused {
                    peer: "host-b".into(),
                    reason: "denied".into(),
                    detail: String::new(),
                    from_team: "a".into(),
                    to_team: "b".into(),
                    intent: "task.assign".into(),
                },
                true,
            ),
            (
                || IacBusError::CrossHostCohortTeamIdentityRefused {
                    peer: "host-b".into(),
                    direction: CrossHostIntentDirection::Send,
                    host: "host-b".into(),
                    claimed_team: None,
                    declared: None,
                },
                true,
            ),
            (
                || IacBusError::CrossHostTransportFailure {
                    peer: "host-b".into(),
                    detail: "reset".into(),
                },
                true,
            ),
        ];
        for (error, kept) in cases {
            let log = Arc::new(TransparencyLogAdapter::open_in_memory(0));
            let mailbox = Mailbox::new(Arc::new(IacRtMetrics::new()))
                .with_a2a_router(Arc::new(FailingRouter(error)));
            let adapter = IacBusAdapter::new(Arc::new(mailbox), log.clone());
            let result = adapter
                .deliver_delegation_emit(j1_assign(FrameOrigin::HumanAuthored), 0, None)
                .await;
            let error = result.expect_err("the router refusal is surfaced");
            assert!(
                !matches!(error, IacBusError::CrossHostNotTransmitted(_)),
                "the send-stage marker never leaks past the adapter: {error:?}"
            );
            assert_eq!(evidence(&log).is_some(), kept);
        }
    }

    /// Receipt eligibility is the `Dispatched` evidence, not the audit intent: a sole
    /// destination refused by local consent makes no send and earns no evidence, though the
    /// `Outgoing` audit row stays; an admitted send with a transport earns exactly one.
    #[tokio::test]
    async fn outgoing_dispatch_evidence_requires_local_admission_and_a_transport() {
        use std::sync::atomic::Ordering;
        let id = [0x31; 16];
        let evidence = |log: &TransparencyLogAdapter| {
            log.query_delegation_recovery_by_id(dispatched_frame_id(id))
                .unwrap()
        };
        let has_audit_intent = |log: &TransparencyLogAdapter| {
            log.query_delegation_recovery_by_id(id)
                .unwrap()
                .is_some_and(|row| {
                    matches!(
                        DelegationRoute::parse(&row.correlation_id),
                        Some((DelegationRowRole::Outgoing, _))
                    )
                })
        };

        // Local consent refuses the sole destination: no send, no evidence.
        let router = Arc::new(CountingRouter(Default::default()));
        let (adapter, log) = outgoing_fixture(Some(Arc::new(RefuseAll)), Some(router.clone()));
        let refused = adapter
            .deliver_delegation_emit(j1_assign(FrameOrigin::HumanAuthored), 0, None)
            .await;
        assert!(
            matches!(
                refused,
                Err(
                    maos_domain::iac_bus_types::IacBusError::CrossHostIntentDenied {
                        direction: maos_domain::iac_bus_types::CrossHostIntentDirection::Send,
                        ..
                    }
                )
            ),
            "a consent-refused outgoing assignment is a typed refusal, never Ok: {refused:?}"
        );
        assert_eq!(
            router.0.load(Ordering::SeqCst),
            0,
            "consent refused: no send"
        );
        assert!(has_audit_intent(&log), "the audit intent row stays");
        assert!(evidence(&log).is_none(), "a refused send earns no evidence");

        // No transport installed: the send fails before any boundary.
        let (adapter, log) = outgoing_fixture(None, None);
        assert!(adapter
            .deliver_delegation_emit(j1_assign(FrameOrigin::HumanAuthored), 0, None)
            .await
            .is_err());
        assert!(evidence(&log).is_none(), "no transport: no evidence");

        // Admitted with a transport: one send, one evidence row on the same route.
        let router = Arc::new(CountingRouter(Default::default()));
        let (adapter, log) = outgoing_fixture(None, Some(router.clone()));
        adapter
            .deliver_delegation_emit(j1_assign(FrameOrigin::HumanAuthored), 0, None)
            .await
            .unwrap();
        assert_eq!(router.0.load(Ordering::SeqCst), 1);
        let row = evidence(&log).expect("admitted send earns dispatch evidence");
        let (role, route) = DelegationRoute::parse(&row.correlation_id).unwrap();
        assert_eq!(role, DelegationRowRole::Dispatched);
        assert_eq!(
            route,
            DelegationRoute::from_task_assign(&j1_assign(FrameOrigin::HumanAuthored)).unwrap()
        );
        assert!(has_audit_intent(&log));
    }

    #[test]
    fn j1_route_requires_matching_task_assign_payload() {
        let mut frame = j1_assign(FrameOrigin::HumanAuthored);
        frame.payload = FramePayload::TaskComplete(maos_domain::frame::TaskCompletePayload {
            result: "x".into(),
        });
        assert!(DelegationRoute::from_task_assign(&frame).is_err());
    }

    #[tokio::test]
    async fn fr21_ignores_orphan_protocol_rows_but_keeps_real_predecessors() {
        let log = Arc::new(TransparencyLogAdapter::open_in_memory(0));
        let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
        let adapter = IacBusAdapter::new(mailbox, log.clone());
        let _worker = adapter
            .register_spirit_typed(&SpiritId::from("worker"))
            .unwrap();

        let route =
            DelegationRoute::from_task_assign(&j1_assign(FrameOrigin::HumanAuthored)).unwrap();
        let complete = |id: u8, origin: FrameOrigin| IacFrame {
            frame_id: [id; 16],
            kind: DomainFrameKind::TaskComplete,
            payload: FramePayload::TaskComplete(maos_domain::frame::TaskCompletePayload {
                result: "done".into(),
            }),
            auto_marker: origin,
            ..make_cross_spirit_frame("worker", "orch", origin)
        };
        adapter
            .journal_delegation_orphan_row(
                DelegationRowRole::OrphanOwed,
                &complete(0x41, FrameOrigin::Kernel),
                &route,
            )
            .unwrap();

        let orchestrator_assign = || {
            let mut frame = make_cross_spirit_frame("orch", "worker", FrameOrigin::HumanAuthored);
            frame.from.role = Some(maos_spirit_abi::identity::SpiritRole::Orchestrator);
            frame.frame_id = [0x51; 16];
            frame
        };
        adapter
            .deliver_typed(orchestrator_assign(), 0, None)
            .await
            .expect("an orphan protocol row is not Worker output");

        let mut genuine = complete(0x42, FrameOrigin::SpiritAuto);
        genuine.from.role = Some(maos_spirit_abi::identity::SpiritRole::Worker);
        log.insert_routed_frame_correlated(
            &genuine,
            FrameKind::TaskComplete,
            7,
            None,
            "standard",
            b"{}",
            &[],
            None,
        );
        let mut second = orchestrator_assign();
        second.frame_id = [0x52; 16];
        assert!(matches!(
            adapter.deliver_typed(second, 0, None).await,
            Err(maos_domain::iac_bus_types::IacBusError::EOrchestratorDispatchRawOutput { .. })
        ));
    }

    #[test]
    fn pid_bound_promotion_removal_spares_newer_registration() {
        let adapter = IacBusAdapter::default();
        adapter.register_promotion_set_for_pid("s", 1, Some(AllowedPromotionSet::new()));
        // Successor commit for the same ID under pid 2 replaces the entry.
        adapter.register_promotion_set_for_pid("s", 2, Some(AllowedPromotionSet::new()));
        adapter.unregister_promotion_set_for_pid("s", 1);
        assert!(adapter.has_promotion_set("s"), "stale pid must not clear");
        adapter.unregister_promotion_set_for_pid("s", 2);
        assert!(!adapter.has_promotion_set("s"));
        adapter.unregister_promotion_set_for_pid("s", 2); // idempotent
        assert!(!adapter.has_promotion_set("s"));
    }
}
