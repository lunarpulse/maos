//! Canonical IAC frame types — domain-level single source of truth.
//!
//! Architecture §7.1 + §7.1.1 + FR14 define the on-wire frame shape that
//! Stories 3.2 / 3.3 / 3.4 / Epic 6 inherit. These types are pure domain
//! types; the kernel adapter (`maos-kernel-core::iac::frame`) re-exports
//! and extends them.
//!
//! ## Field ownership guide
//!
//! | Field | This story | Filled by |
//! |---|---|---|
//! | `FrameAddress.host_id: None` | y | Story 6.3 (A2A cross-Host) |
//! | `EpistemicHaltPayload` body | stub | Story 3.3 |
//! | `PosturePreferences` extension | done (Story 3.2) | Story 3.2 |
//! | `RetractPayload` body | stub | Story 6.1 |
//! | `ConsentEnvelope` | `None` | Story 6.3 (ADR-012) |

use crate::invariants::i1::{IntentClass, Scope};
use crate::invariants::i13::IntentLineage;
use crate::invariants::i3::FrameOrigin;
use maos_spirit_abi::identity::{FrameKind, HostId, SpiritId, SpiritRole};
use smallvec::SmallVec;

impl IacFrame {
    /// The kernel's stamp on a Spirit-sent frame: the Spirit cannot choose its frame's origin
    /// (I3, always `SpiritAuto`), sender, intent class, lineage or consent envelope.
    pub fn stamp_as_spirit(&mut self, spirit_id: &str, lineage: &IntentLineage) {
        self.from = FrameAddress {
            spirit_id: SpiritId::from(spirit_id),
            host_id: None,
            role: None,
        };
        self.intent = IntentClass::Standard;
        self.auto_marker = FrameOrigin::SpiritAuto;
        self.intent_lineage = lineage.clone();
        self.consent_envelope = None;
    }
}

/// The universal IAC frame envelope per architecture §7.1.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct IacFrame {
    pub frame_id: [u8; 16],
    pub timestamp_ns: u64,
    pub logical_clock: u64,
    pub from: FrameAddress,
    pub to: SmallVec<[FrameAddress; 1]>,
    pub kind: FrameKind,
    pub intent: IntentClass,
    pub payload: FramePayload,
    pub auto_marker: FrameOrigin,
    pub consent_envelope: Option<ConsentEnvelope>,
    /// Story 4.5 — NFR-Aud-14 intent-lineage propagation. The unbroken
    /// chain back to the originating principal intent for cross-Spirit
    /// frames. Defaults to empty (serde-default) for ABI-additivity —
    /// existing test fixtures and the v0.3-β wire-frame writers still
    /// deserialize correctly. Cross-Spirit emission paths through
    /// `IacBusAdapter::deliver_typed` enforce non-empty lineage via
    /// `EIntentLineageBroken` rejection per AC4. The complementary
    /// I13 distillate-side lineage (`DistillationReceipt::intent_lineage`)
    /// is a SEPARATE field on a SEPARATE type — distillates are kernel-side
    /// audit annotations, not IAC frames, so the two lineages do NOT collide
    /// and live in different invariants (I13 distillate / I14-adjacent IAC).
    #[doc = "Construct via [`IacFrame::new`] (or the IAC adapter's typed-deliver path) to enforce non-empty lineage validation on cross-Spirit emissions; struct literals bypass the kernel-side EIntentLineageBroken check by allowing empty lineage to slip through to the bus — the bus rejects but at higher cost. NFR-Aud-14 binding-v0.8."]
    #[serde(default)]
    pub intent_lineage: IntentLineage,
}

/// Reusable identity + role for frame addressing per architecture §7.1.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FrameAddress {
    pub spirit_id: SpiritId,
    pub host_id: Option<HostId>,
    pub role: Option<SpiritRole>,
}

/// Payload carrier — one variant per routed `FrameKind`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum FramePayload {
    TaskAssign(TaskAssignPayload),
    TaskComplete(TaskCompletePayload),
    DecisionDispatch(DecisionDispatchPayload),
    EpistemicHalt(EpistemicHaltPayload),
    TelemetryEvent(TelemetryEventPayload),
    ConsentRequest(ConsentRequestPayload),
    Retract(RetractPayload),
    /// Lifecycle hook budget signal.  Emitted by the kernel to the one Spirit
    /// whose hook consumed the budget; the IAC channel stays bounded at 32.
    BudgetWarning(BudgetEnvelope),
    /// Lifecycle hook terminal budget signal, with the same typed envelope.
    BudgetExceeded(BudgetEnvelope),
    /// Story 6.4 — ADR-034 binding-v0.9: partial-consent rupture event.
    ConsentRupture(ConsentRupturePayload),
    /// Story 6.4 — NFR-Scale-4: per-(provider, credential) bucket-exhaustion event.
    RateLimited(RateLimitedPayload),
    /// Story 18-5 (ADR-016): self-reported context crossed the pressure threshold.
    ContextPressure(ContextEnvelope),
    /// Story 18-5 (ADR-016): self-reported context crossed the limit threshold.
    ContextLimit(ContextEnvelope),
}

/// Typed context-budget event shared by the pressure and limit frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ContextEnvelope {
    pub spirit_pid: u32,
    pub context_used: u32,
    pub context_window_size: u32,
    pub threshold_permille: u16,
}

/// Typed budget event shared by the warning and exceeded ABI frames.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BudgetEnvelope {
    pub spirit_pid: u32,
    pub hook_name: String,
    pub wall_ns: u64,
    pub cap_seconds: u64,
}

/// FR14: natural-language task assignment payload.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TaskAssignPayload {
    pub goal: String,
    pub scope: Vec<Scope>,
    pub success_criteria: String,
    pub posture_preferences: PosturePreferences,
    /// Story 6.2 — FR21. Optional reference to the `DistillationReceipt::digest_frame_id`
    /// of the prior Worker output this dispatch is built upon. `None` for the FIRST
    /// dispatch in a fan-out (no predecessor exists). Required for every subsequent
    /// dispatch in the same Orchestrator session: AC2's `EOrchestratorDispatchRawOutput`
    /// fires if the Orchestrator emits a follow-up `task.assign` with `prior_distillate_ref = None`
    /// when a prior Worker completion exists in the session's log_recall window.
    #[serde(default)]
    pub prior_distillate_ref: Option<PriorDistillateRef>,
}

/// Story 6.2 — reference to a prior Worker's distilled output, used by the Orchestrator
/// to dispatch follow-up tasks against the distillate rather than raw output.
///
/// The `digest_frame_id` MUST resolve to a `FrameKind::Distillate` row in the
/// Transparency Log; the AC2 runtime check `check_orchestrator_distillate_required`
/// rejects references to raw `TaskComplete` rows.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PriorDistillateRef {
    /// The `FrameKind::Distillate` row id in the Transparency Log.
    pub digest_frame_id: [u8; 16],
    /// Effective distillation depth at this hop
    /// (`DistillationReceipt::effective_distillation_depth`).
    pub distillation_depth: u32,
    /// The IntentLineage union the kernel computed for this digest (I13).
    #[serde(default)]
    pub intent_lineage: crate::invariants::i13::IntentLineage,
}

/// v0.3 placeholder — Story 3.2 populates the body.
///
/// Story 3.2 extends this struct with halt-policy preferences
/// per FR19 + ADR-013 — additive-only; serde defaults preserve 3.1-era
/// wire compatibility.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PosturePreferences {
    #[serde(default)]
    pub preferred_posture: Option<PostureHint>,

    /// Story 3.2 — per-tag halt-policy override; missing tag means inherit
    /// the Spirit's manifest-declared policy unchanged. Each override declares
    /// a recall-vs-precision tilt in [-1.0, +1.0]: negative biases for higher
    /// halt-precision (tighten threshold, fewer false halts); positive biases
    /// for higher halt-recall (loosen threshold, fewer missed halts).
    /// Range-validated by `EpistemicPolicySection::apply_director_preferences`.
    #[serde(default)]
    pub halt_policy_overrides: Vec<HaltPolicyOverride>,
}

impl Default for PosturePreferences {
    fn default() -> Self {
        Self {
            preferred_posture: None,
            halt_policy_overrides: Vec::new(),
        }
    }
}

/// Story 3.2 — per-tag halt-policy override with recall-vs-precision tilt.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct HaltPolicyOverride {
    pub tag: String,
    /// Tilt in [-1.0, +1.0]; clamped at apply time. NaN rejected at apply time.
    pub recall_vs_precision: f32,
}

impl PartialEq for HaltPolicyOverride {
    fn eq(&self, other: &Self) -> bool {
        self.tag == other.tag
            && self
                .recall_vs_precision
                .total_cmp(&other.recall_vs_precision)
                == std::cmp::Ordering::Equal
    }
}

impl Eq for HaltPolicyOverride {}

/// Posture hint for the director's task assignment.
///
/// Story 3.2 owns the full posture mechanism (three postures:
/// `autonomous-with-halt`, `assistive`, `cautious`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub enum PostureHint {
    AutonomousWithHalt,
    Assistive,
    Cautious,
}

/// TODO(Story 3.2): body filled when the halt-policy schema lands.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TaskCompletePayload {
    pub result: String,
}

/// Story 3.3 — FR18 + NFR-Aud-5 right-to-explanation.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DecisionDispatchPayload {
    pub decision_id: u64,
    pub approved: bool,
    /// I12 — `working_memory_digest_refs` populated by the kernel-side
    /// decision logger (`crates/maos-kernel-core/src/iac/decision_logger.rs`)
    /// BEFORE the frame is enqueued onto the Mailbox.
    /// Pre-3.3 wire payloads default to the empty refs set.
    #[serde(default)]
    pub working_memory_digest_refs: crate::invariants::i12::WorkingMemoryDigestRefs,
}

/// Story 3.3 — structured halt payload per architecture §4.6.1.
///
/// Pre-3.3 wire payloads carrying only `halt_id` deserialize with
/// the new fields defaulted (per `#[serde(default)]`), preserving
/// Story 3.1's additive-only contract.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EpistemicHaltPayload {
    #[doc = "Construct via [`EpistemicHaltPayload::new`] to enforce validation; struct literals bypass NaN / empty / range checks."]
    pub halt_id: String,
    /// The `[epistemic_policy]` tag that fired (e.g.
    /// `"claim.security_vulnerability"`). Cross-references the
    /// `EpistemicPolicyRule.tag` parsed in Story 3.2 AC1.
    #[doc = "Construct via [`EpistemicHaltPayload::new`] to enforce validation; struct literals bypass NaN / empty / range checks."]
    #[serde(default)]
    pub tag: String,
    /// The observed scalar value the predicate compared against.
    /// f32 to match Story 4.2's `working_memory.set_scalar` shape.
    /// `PartialEq` derived — bit-equal comparison; NaN payloads are
    /// rejected at construction by `HaltPayload::new`.
    #[doc = "Construct via [`EpistemicHaltPayload::new`] to enforce validation; struct literals bypass NaN / empty / range checks."]
    #[serde(default)]
    pub value: f32,
    /// The configured threshold from `on_confidence_below`
    /// (or `None` when the rule fired on `on_evidence_conflict`).
    #[doc = "Construct via [`EpistemicHaltPayload::new`] to enforce validation; struct literals bypass NaN / empty / range checks."]
    #[serde(default)]
    pub threshold: Option<f32>,
    /// Stable identifier of the rule that fired — Spirit-supplied
    /// (mirrors `EpistemicPolicyRule.tag` namespacing).
    #[doc = "Construct via [`EpistemicHaltPayload::new`] to enforce validation; struct literals bypass NaN / empty / range checks."]
    #[serde(default)]
    pub policy_id: String,
    /// Provenance chain — the `derived_from` Spirit-supplied marker
    /// passed to `working_memory.set_scalar`. Free-form string at v0.3;
    /// Story 4.4 (`log.recall` + I11 chain) wires the typed lineage.
    #[doc = "Construct via [`EpistemicHaltPayload::new`] to enforce validation; struct literals bypass NaN / empty / range checks."]
    #[serde(default)]
    pub derived_from: String,
}

impl EpistemicHaltPayload {
    /// Construct a structured payload — rejects `f32::NAN` for `value`
    /// or `threshold` so resolved halts cannot poison the audit log
    /// with non-comparable scalars.
    pub fn new(
        halt_id: String,
        tag: String,
        value: f32,
        threshold: Option<f32>,
        policy_id: String,
        derived_from: String,
    ) -> Result<Self, HaltPayloadError> {
        if halt_id.is_empty() {
            return Err(HaltPayloadError::EmptyHaltId);
        }
        if value.is_nan() {
            return Err(HaltPayloadError::NanValue);
        }
        if let Some(t) = threshold {
            if t.is_nan() {
                return Err(HaltPayloadError::NanThreshold);
            }
        }
        Ok(Self {
            halt_id,
            tag,
            value,
            threshold,
            policy_id,
            derived_from,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HaltPayloadError {
    #[error("halt payload value is NaN; predicate scalars must be comparable")]
    NanValue,
    #[error("halt payload threshold is NaN; predicate thresholds must be comparable")]
    NanThreshold,
    #[error("halt_id must be non-empty")]
    EmptyHaltId,
}

/// TODO(NFR-Obs-3 v0.3): shape pinned by NFR-Obs-3.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TelemetryEventPayload {
    pub event_type: String,
    pub data: String,
}

/// TODO(Story 4.1): consent request payload filled.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ConsentRequestPayload {
    pub capability: String,
}

/// Retract payload — Story 6.1.
///
/// Per architecture §4.5: "a Spirit can issue `retract(message_id, reason)`;
/// the kernel marks the original log entry as retracted, sends a structured
/// `retract` frame to the peer, and the peer's IAC Bus surfaces it to its
/// human. **Retract is not delete** — the Transparency Log is append-only."
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RetractPayload {
    pub original_frame_id: [u8; 16],
    /// Free-form retraction reason — surfaced through the notification dispatcher
    /// to the original recipient's human. Empty string permitted; max 4096 bytes
    /// enforced at construction time (`RetractPayload::new`) to prevent log inflation.
    #[serde(default)]
    pub reason: String,
    /// The `FrameKind` of the frame being retracted — captured at retraction time
    /// because the original frame's TL row may be redacted before this Retract
    /// frame is read; the discriminator is needed for retract-corpus replay tests.
    #[serde(default)]
    pub original_kind: Option<maos_spirit_abi::identity::FrameKind>,
}

/// Error raised when `RetractPayload::new` rejects invalid input.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RetractPayloadError {
    #[error("retract reason exceeds 4096-byte cap (was {0} bytes)")]
    ReasonTooLong(usize),
}

impl RetractPayload {
    /// Construct a `RetractPayload` with validation.
    ///
    /// Enforces the 4096-byte reason cap per architecture §4.5.
    pub fn new(
        original_frame_id: [u8; 16],
        reason: String,
        original_kind: Option<maos_spirit_abi::identity::FrameKind>,
    ) -> Result<Self, RetractPayloadError> {
        if reason.len() > 4096 {
            return Err(RetractPayloadError::ReasonTooLong(reason.len()));
        }
        // Ensure truncation safety: validate at char boundary for UTF-8 display
        let _ = reason.get(..4096.min(reason.ceil_char_boundary(4096)));
        Ok(Self {
            original_frame_id,
            reason,
            original_kind,
        })
    }
}

/// Story 6.4 / ADR-034 binding-v0.9 — ConsentRupture payload.
///
/// Emitted to the SENDER on receiver-side partial consent rejection.
/// `accepted` recipients received the original frame; `rejected` recipients
/// did NOT (their slice is quarantined in the Transparency Log, not delivered).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ConsentRupturePayload {
    /// ULID for cross-system correlation.
    pub rupture_id: [u8; 16],
    /// The frame whose consent fractured.
    pub original_frame_id: [u8; 16],
    /// The original frame's kind — preserved so receivers can disposition the
    /// rupture without re-querying the TL row (which may be redacted).
    pub original_kind: maos_spirit_abi::identity::FrameKind,
    pub accepted: Vec<FrameAddress>,
    pub rejected: Vec<RuptureRejection>,
    pub ruptured_at_ns: u64,
}

/// One rejection slice of a `ConsentRupturePayload`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RuptureRejection {
    pub address: FrameAddress,
    pub reason: RuptureReason,
}

/// Why a recipient rejected — the typed third failure-class alongside
/// ADR-022 crash detection + `task.orphaned`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RuptureReason {
    /// Receiver's intent allowlist excludes the frame's `intent`.
    IntentAllowlistMismatch,
    /// Receiver's posture shifted between sender's send-decision and
    /// receiver's accept-evaluation (e.g., autonomous → cautious mid-frame).
    PostureShiftedDuringTransmission,
    /// Receiver's capability token was revoked between send and accept.
    TokenRevoked,
    /// Receiver's principal_id has an active revocation.
    PrincipalRevoked,
    /// Receiver's mailbox channel is closed (Spirit unloaded mid-frame).
    RecipientUnloaded,
    /// `j1-crosshost-2c` AC3.6 — the mTLS peer could not be identified: its leaf
    /// certificate did not match an active TOFU pin, or the handshake itself was
    /// rejected at the pin layer. The identity axis, distinct from every reason
    /// above, all of which presuppose a KNOWN counterparty.
    ///
    /// Recording a pin mismatch as an allowlist or posture failure would be a
    /// claim standing in for a control, so this variant exists rather than
    /// reusing one that is merely adjacent.
    PeerIdentityUnverified,
    /// Story 21-7 — a local sender that declared recall restrictions did not
    /// grant this addressee. Distinct from `IntentAllowlistMismatch`, which is
    /// the RECEIVER's allowlist.
    ConsentNotGranted,
    /// Additive domain contract (2026-12-05), ADR-063 — a post-grace certificate
    /// refusal for a KNOWN subject: the peer has a durable rotation promotion and
    /// the presented leaf, verified against the configured roots, does not match
    /// the promoted pin.
    ///
    /// This is a conservative classification, not proof that the presented bytes
    /// are a retired leaf and not proof of possession of any key. When the emitter
    /// cannot establish those conditions it must emit `PeerIdentityUnverified`.
    /// The WIT 2.x enum has no such variant; the WASM bridge shows guests the
    /// nearest existing reason, `PeerIdentityUnverified`.
    CertPostGraceReject,
}

/// Story 6.4 / NFR-Scale-4 — RateLimited payload.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RateLimitedPayload {
    pub provider_id: String,
    /// SHA-256 hex (8-byte prefix) of the credential bytes for cross-credential
    /// disambiguation in logs; full credential never logged.
    pub credential_fingerprint_prefix_hex: String,
    pub retry_after_ms: u64,
    /// Bucket state at exhaustion time (for client-side back-off planning).
    pub bucket_remaining: u32,
    pub bucket_capacity: u32,
    pub refill_per_sec: u32,
    /// Optional schedule_id when the rate-limit fires under a scheduled
    /// invocation context (cross-link to AC2).
    #[serde(default)]
    pub schedule_id: Option<String>,
}

/// Consent envelope for ADR-012 — v0.3 skeleton; Story 6.3 ADR-012
/// binding-v0.9 adds the typed-intent + expiry projection.
///
/// The new fields are `#[serde(default)]` so v0.3-era wire payloads still
/// deserialize correctly (ABI-additive contract).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ConsentEnvelope {
    pub consent_id: [u8; 16],
    pub granter: FrameAddress,
    pub timestamp_ns: u64,
    /// Story 6.3 / ADR-012 binding-v0.9 — typed-intent for cross-Host consent.
    /// Filled by the sender's A2A outbound path; verified by the receiver's
    /// A2A intake. Same-Host frames use `None`.
    #[serde(default)]
    pub intent_class: Option<crate::invariants::i8::A2AIntent>,
    /// Story 6.3 — consent envelope expiry. Receiver rejects with
    /// `A2AError::ConsentExpired` if `now > valid_until_ns`. `None` = open-ended.
    #[serde(default)]
    pub valid_until_ns: Option<u64>,
    /// Story 17-8 (D-17-8-01 A) — the granter's recall policy for the frame
    /// this envelope rides on. Daemon-side disclosure metadata: omitted from
    /// the wire when `Full`, so every pre-17-8 envelope is byte-identical, and
    /// elided from the WIT lowering (guests observe only its effect).
    #[serde(default, skip_serializing_if = "ConsentRecall::is_full")]
    pub recall: ConsentRecall,
}

/// Story 17-8 (D-17-8-01 A, D-17-8-02) — what a recipient may later recall of a
/// frame it received under this envelope. `Full` is the default: consent to
/// deliver includes the recipient's own later recall.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConsentRecall {
    #[default]
    Full,
    /// Listed by recall without its payload; fetch is withheld.
    HeaderOnly,
    /// Neither listed nor fetchable by a recipient.
    Withheld,
}

impl ConsentRecall {
    pub fn is_full(&self) -> bool {
        *self == Self::Full
    }
}

/// An unknown policy (any value or shape a newer granter may send) decodes to
/// `Withheld` — never an error, never `Full`. Explicit because serde documents
/// `#[serde(other)]` only for internally/adjacently tagged enums.
impl<'de> serde::Deserialize<'de> for ConsentRecall {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Name(String),
            Other(serde::de::IgnoredAny),
        }
        Ok(match Raw::deserialize(deserializer)? {
            Raw::Name(name) if name == "full" => Self::Full,
            Raw::Name(name) if name == "header_only" => Self::HeaderOnly,
            Raw::Name(_) | Raw::Other(_) => Self::Withheld,
        })
    }
}

/// Story 17-8 AC3.2 — the consent clock shared by A2A intake and recall: Unix
/// wall nanoseconds. Fails CLOSED: an unreadable (pre-epoch) clock returns
/// `u64::MAX`, so every bounded envelope reads as expired rather than admitted.
pub fn consent_wall_now_ns() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(u64::MAX)
}

impl ConsentEnvelope {
    /// Story 17-8 AC3.2 — the one expiry predicate: strictly `now > valid_until`;
    /// equality is still valid and `None` never expires.
    pub fn expired_at(&self, now_ns: u64) -> bool {
        self.valid_until_ns
            .is_some_and(|valid_until| now_ns > valid_until)
    }

    /// ADR-012 granter binding: the envelope was granted by `address`'s Spirit on
    /// `address`'s Host (role is not part of the binding).
    pub fn granted_by(&self, address: &FrameAddress) -> bool {
        self.granter.spirit_id == address.spirit_id && self.granter.host_id == address.host_id
    }

    /// Story 8.7 / AC2 — sender-side helper: build a per-frame consent envelope
    /// carrying an explicit ADR-012 fine-grained typed intent.
    ///
    /// Cross-Host send paths attach this to `IacFrame.consent_envelope` so the
    /// receiver matches the operator's fine-grained allowlist entry
    /// (`diagnosis-handoff:read-only-evidence`) instead of the coarse 3-band
    /// projection. `consent_id` comes from a process-local counter (unique in
    /// this process, not across restarts); the envelope is open-ended
    /// (`valid_until_ns = None`) with the default `Full` recall policy. Callers
    /// that need a restart-unique id, an expiry or a narrower policy construct
    /// the struct directly.
    pub fn with_fine_grained_intent(
        granter: FrameAddress,
        intent: crate::invariants::i8::A2AIntent,
    ) -> Self {
        // Generate a unique consent_id from a monotonic counter so downstream
        // deduplication / audit correlation does not collapse all fine-grained
        // consents into a single record (review finding).
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut consent_id = [0u8; 16];
        consent_id[0..8].copy_from_slice(&n.to_be_bytes());
        Self {
            consent_id,
            granter,
            timestamp_ns: 0,
            intent_class: Some(intent),
            valid_until_ns: None,
            recall: ConsentRecall::Full,
        }
    }
}

// ------------------------------------------------------------------
// Story 6.5 — Gateway frame types (FR54 / ADR-029)
// ------------------------------------------------------------------

/// Story 6.5 / FR54 — GatewayInbound payload. Carried on
/// `IacFrame { kind: FrameKind::GatewayInbound, ... }` routed from the
/// kernel-hosted gateway dispatcher to the Spirit's mailbox.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GatewayInboundFrame {
    pub gateway_id: String,
    /// External recipient identifier (e.g. "chat_id:123456789").
    pub external_recipient_id: String,
    /// External sender identifier.
    pub sender_id: String,
    /// Raw message bytes; capped by max_message_bytes.
    pub payload: Vec<u8>,
    pub timestamp_ns: u64,
}

/// Story 6.5 — Outbound message to an external gateway.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GatewayOutboundFrame {
    pub gateway_id: String,
    pub recipient: String,
    pub payload_bytes: Vec<u8>,
}

/// Story 6.5 — GatewayInbound TL row. Mirrors the inbound frame shape
/// but adds the receiving Spirit's id (for cross-Spirit audit queries).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GatewayInboundRecord {
    pub receiving_spirit_id: String,
    pub gateway_id: String,
    pub gateway_type: String,
    pub external_recipient_id: String,
    pub sender_id: String,
    /// Raw payload NEVER written; redacted length only per §4.4 redaction policy.
    pub payload_redacted_len: u32,
    pub timestamp_ns: u64,
}

/// Story 6.5 — GatewayOutbound TL row. Records the cap-token-authorized
/// send. Provenance points to the invoking Spirit via `sending_spirit_id`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GatewayOutboundRecord {
    pub sending_spirit_id: String,
    pub gateway_id: String,
    pub gateway_type: String,
    pub external_recipient_id: String,
    /// The cap-token traversed for this send.
    pub cap_token_id: [u8; 16],
    pub payload_redacted_len: u32,
    pub timestamp_ns: u64,
    pub send_outcome: GatewaySendOutcome,
}

/// Story 6.5 — Outcome of an outbound gateway send.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum GatewaySendOutcome {
    Delivered,
    DeniedByCapability,
    DeniedByOutboundAllowlist,
    UpstreamFailed(String),
}

/// Story 6.5 — GatewayLifecycle TL row.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GatewayLifecycleRecord {
    pub spirit_id: String,
    pub gateway_id: String,
    pub gateway_type: String,
    pub event: GatewayLifecycleEvent,
    pub timestamp_ns: u64,
}

/// Story 6.5 — Gateway lifecycle events.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum GatewayLifecycleEvent {
    Connected,
    Disconnected,
    FailedToConnect(String),
    BackoffScheduled { retry_at_ns: u64 },
}

/// Gateway lifecycle event — connect / disconnect / error (payload frame).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GatewayLifecycleFrame {
    pub gateway_id: String,
    pub event_type: String,
    pub payload: Option<String>,
}

// ------------------------------------------------------------------
// Story 6.5 — Gateway uninstall types (FR65 v0.5 / AC6)
// ------------------------------------------------------------------

/// Per-gateway disconnect outcome during Spirit uninstall.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum DisconnectOutcome {
    Clean,
    Timeout,
    Failed(String),
}

/// Single gateway entry in the uninstall record.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GatewayUninstallEntry {
    pub gateway_id: String,
    pub gateway_type: String,
    /// Addresses of every principal-namespace key under
    /// `principal:<spirit_principal_id>:gateway:<gateway_id>:*`.
    pub principal_ns_keys_removed: Vec<String>,
    /// Cap-tokens revoked for Scope::GatewaySend.
    pub revoked_cap_token_ids: Vec<[u8; 16]>,
    /// Opaque connection id from implementor.
    pub terminated_connection_id: Option<String>,
    /// Outcome of the on_disconnect call.
    pub disconnect_outcome: DisconnectOutcome,
}

/// Record of gateway uninstall operations for a Spirit.
/// Story 9.2 layers the Merkle proof on top of this record shape.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GatewayUninstallRecord {
    pub spirit_id: String,
    pub spirit_pid: u32,
    pub uninstalled_at_ns: u64,
    /// One entry per gateway that was registered under the Spirit's
    /// principal namespace at uninstall time.
    pub gateways: Vec<GatewayUninstallEntry>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invariants::i12::WorkingMemoryDigestRefs;
    use smallvec::smallvec;

    fn make_address() -> FrameAddress {
        FrameAddress {
            spirit_id: SpiritId::from("test-spirit"),
            host_id: None,
            role: None,
        }
    }

    fn make_frame(payload: FramePayload) -> IacFrame {
        IacFrame {
            frame_id: [0u8; 16],
            timestamp_ns: 0,
            logical_clock: 0,
            from: make_address(),
            to: smallvec![make_address()],
            kind: FrameKind::TaskAssign,
            intent: IntentClass::Standard,
            payload,
            auto_marker: FrameOrigin::HumanAuthored,
            consent_envelope: None,
            intent_lineage: IntentLineage::default(),
        }
    }

    #[test]
    fn posture_preferences_3_1_shape_backward_compat() {
        // A 3.1-emitted frame with only preferred_posture deserializes
        // successfully; halt_policy_overrides defaults to empty.
        let json = r#"{"preferred_posture":null}"#;
        let prefs: PosturePreferences = serde_json::from_str(json).unwrap();
        assert!(prefs.preferred_posture.is_none());
        assert!(prefs.halt_policy_overrides.is_empty());
    }

    #[test]
    fn posture_preferences_3_2_shape_round_trip() {
        let overrides = vec![HaltPolicyOverride {
            tag: "x".into(),
            recall_vs_precision: 0.3,
        }];
        let prefs = PosturePreferences {
            preferred_posture: Some(PostureHint::Cautious),
            halt_policy_overrides: overrides,
        };
        let json = serde_json::to_string(&prefs).unwrap();
        let back: PosturePreferences = serde_json::from_str(&json).unwrap();
        assert_eq!(back.preferred_posture, Some(PostureHint::Cautious));
        assert_eq!(back.halt_policy_overrides.len(), 1);
        assert_eq!(back.halt_policy_overrides[0].tag, "x");
        assert_eq!(back.halt_policy_overrides[0].recall_vs_precision, 0.3);
    }

    #[test]
    fn halt_policy_override_valid_f32_parses_at_serde_layer() {
        // serde_json does not admit NaN/Inf for f32 by default — these are
        // rejected at JSON parse time. NaN validation lives at
        // `apply_director_preferences` which explicitly rejects NaN.
        // This test confirms valid f32 values round-trip through serde.
        let json = r#"{"tag":"x","recall_vs_precision":0.5}"#;
        let parsed: HaltPolicyOverride = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.recall_vs_precision, 0.5);
    }

    #[test]
    fn posture_preferences_default_has_empty_overrides() {
        let default = PosturePreferences::default();
        assert!(default.preferred_posture.is_none());
        assert!(default.halt_policy_overrides.is_empty());
    }

    #[test]
    fn posture_preferences_serde_round_trip() {
        let prefs = PosturePreferences {
            preferred_posture: Some(PostureHint::Assistive),
            halt_policy_overrides: Vec::new(),
        };
        let json = serde_json::to_string(&prefs).unwrap();
        let back: PosturePreferences = serde_json::from_str(&json).unwrap();
        assert_eq!(back.preferred_posture, Some(PostureHint::Assistive));
    }

    #[test]
    fn iac_frame_task_assign_serde_round_trip() {
        let payload = FramePayload::TaskAssign(TaskAssignPayload {
            goal: "review the PR".into(),
            scope: vec![Scope::FsRead {
                subtree: "/src".into(),
            }],
            success_criteria: "PR approved".into(),
            posture_preferences: PosturePreferences::default(),
            prior_distillate_ref: None,
        });
        let frame = make_frame(payload);
        let json = serde_json::to_string(&frame).unwrap();
        let back: IacFrame = serde_json::from_str(&json).unwrap();
        assert_eq!(back.frame_id, frame.frame_id);
        assert_eq!(back.kind, FrameKind::TaskAssign);
        match back.payload {
            FramePayload::TaskAssign(p) => {
                assert_eq!(p.goal, "review the PR");
                assert_eq!(p.success_criteria, "PR approved");
            }
            _ => panic!("expected TaskAssign payload"),
        }
    }

    #[test]
    fn frame_address_serde_round_trip() {
        let addr = FrameAddress {
            spirit_id: SpiritId::from("nash"),
            host_id: None,
            role: Some(SpiritRole::Worker),
        };
        let json = serde_json::to_string(&addr).unwrap();
        let back: FrameAddress = serde_json::from_str(&json).unwrap();
        assert_eq!(back.spirit_id.as_str(), "nash");
        assert_eq!(back.role, Some(SpiritRole::Worker));
    }

    #[test]
    fn iac_frame_task_complete_serde_round_trip() {
        let payload = FramePayload::TaskComplete(TaskCompletePayload {
            result: "done".into(),
        });
        let mut frame = make_frame(payload);
        frame.kind = FrameKind::TaskComplete;
        let json = serde_json::to_string(&frame).unwrap();
        let back: IacFrame = serde_json::from_str(&json).unwrap();
        match back.payload {
            FramePayload::TaskComplete(p) => assert_eq!(p.result, "done"),
            _ => panic!("expected TaskComplete"),
        }
    }

    #[test]
    fn iac_frame_decision_dispatch_serde_round_trip() {
        let payload = FramePayload::DecisionDispatch(DecisionDispatchPayload {
            decision_id: 42,
            approved: true,
            working_memory_digest_refs: WorkingMemoryDigestRefs::default(),
        });
        let mut frame = make_frame(payload);
        frame.kind = FrameKind::DecisionDispatch;
        let json = serde_json::to_string(&frame).unwrap();
        let back: IacFrame = serde_json::from_str(&json).unwrap();
        match back.payload {
            FramePayload::DecisionDispatch(p) => {
                assert_eq!(p.decision_id, 42);
                assert!(p.approved);
            }
            _ => panic!("expected DecisionDispatch"),
        }
    }

    #[test]
    fn iac_frame_epistemic_halt_serde_round_trip() {
        let payload = FramePayload::EpistemicHalt(
            EpistemicHaltPayload::new(
                "halt-001".into(),
                "claim.security".into(),
                0.3,
                Some(0.5),
                "pol-1".into(),
                "derived".into(),
            )
            .unwrap(),
        );
        let mut frame = make_frame(payload);
        frame.kind = FrameKind::EpistemicHalt;
        let json = serde_json::to_string(&frame).unwrap();
        let back: IacFrame = serde_json::from_str(&json).unwrap();
        match back.payload {
            FramePayload::EpistemicHalt(p) => {
                assert_eq!(p.halt_id, "halt-001");
                assert_eq!(p.tag, "claim.security");
                assert_eq!(p.value, 0.3);
                assert_eq!(p.threshold, Some(0.5));
                assert_eq!(p.policy_id, "pol-1");
                assert_eq!(p.derived_from, "derived");
            }
            _ => panic!("expected EpistemicHalt"),
        }
    }

    #[test]
    fn epistemic_halt_payload_rejects_nan_value() {
        let result = EpistemicHaltPayload::new(
            "h".into(),
            "t".into(),
            f32::NAN,
            None,
            "p".into(),
            "d".into(),
        );
        assert!(result.is_err());
        assert!(matches!(result.unwrap_err(), HaltPayloadError::NanValue));
    }

    #[test]
    fn epistemic_halt_payload_rejects_nan_threshold() {
        let result = EpistemicHaltPayload::new(
            "h".into(),
            "t".into(),
            0.0,
            Some(f32::NAN),
            "p".into(),
            "d".into(),
        );
        assert!(result.is_err());
        assert!(matches!(
            result.unwrap_err(),
            HaltPayloadError::NanThreshold
        ));
    }

    #[test]
    fn epistemic_halt_payload_rejects_empty_halt_id() {
        let result =
            EpistemicHaltPayload::new("".into(), "t".into(), 0.0, None, "p".into(), "d".into());
        assert!(result.is_err());
        assert!(matches!(result.unwrap_err(), HaltPayloadError::EmptyHaltId));
    }

    #[test]
    fn epistemic_halt_payload_3_1_shape_backward_compat() {
        // A 3.1-era payload with only halt_id deserializes with new fields defaulted.
        let json = r#"{"halt_id":"x"}"#;
        let payload: EpistemicHaltPayload = serde_json::from_str(json).unwrap();
        assert_eq!(payload.halt_id, "x");
        assert_eq!(payload.tag, "");
        assert_eq!(payload.value, 0.0);
        assert_eq!(payload.threshold, None);
        assert_eq!(payload.policy_id, "");
        assert_eq!(payload.derived_from, "");
    }

    #[test]
    fn iac_frame_telemetry_event_serde_round_trip() {
        let payload = FramePayload::TelemetryEvent(TelemetryEventPayload {
            event_type: "metric".into(),
            data: "cpu=90".into(),
        });
        let mut frame = make_frame(payload);
        frame.kind = FrameKind::TelemetryEvent;
        let json = serde_json::to_string(&frame).unwrap();
        let back: IacFrame = serde_json::from_str(&json).unwrap();
        match back.payload {
            FramePayload::TelemetryEvent(p) => {
                assert_eq!(p.event_type, "metric");
                assert_eq!(p.data, "cpu=90");
            }
            _ => panic!("expected TelemetryEvent"),
        }
    }

    #[test]
    fn iac_frame_consent_request_serde_round_trip() {
        let payload = FramePayload::ConsentRequest(ConsentRequestPayload {
            capability: "fs.write".into(),
        });
        let mut frame = make_frame(payload);
        frame.kind = FrameKind::ConsentRequest;
        let json = serde_json::to_string(&frame).unwrap();
        let back: IacFrame = serde_json::from_str(&json).unwrap();
        match back.payload {
            FramePayload::ConsentRequest(p) => assert_eq!(p.capability, "fs.write"),
            _ => panic!("expected ConsentRequest"),
        }
    }

    #[test]
    fn decision_dispatch_3_1_shape_backward_compat() {
        // A 3.1-era payload with only decision_id + approved deserializes
        // with working_memory_digest_refs defaulted to empty.
        let json = r#"{"decision_id":42,"approved":true}"#;
        let payload: DecisionDispatchPayload = serde_json::from_str(json).unwrap();
        assert_eq!(payload.decision_id, 42);
        assert!(payload.approved);
        assert!(payload.working_memory_digest_refs.as_slice().is_empty());
    }

    #[test]
    fn decision_dispatch_3_3_shape_round_trip() {
        let payload = DecisionDispatchPayload {
            decision_id: 99,
            approved: false,
            working_memory_digest_refs: WorkingMemoryDigestRefs::new(vec![
                "f1".into(),
                "f2".into(),
            ]),
        };
        let json = serde_json::to_string(&payload).unwrap();
        let back: DecisionDispatchPayload = serde_json::from_str(&json).unwrap();
        assert_eq!(back.decision_id, 99);
        assert!(!back.approved);
        assert_eq!(back.working_memory_digest_refs.as_slice(), &["f1", "f2"]);
    }

    #[test]
    fn iac_frame_retract_serde_round_trip() {
        let payload = FramePayload::Retract(RetractPayload {
            original_frame_id: [0xAB; 16],
            reason: String::new(),
            original_kind: None,
        });
        let mut frame = make_frame(payload);
        frame.kind = FrameKind::Retract;
        let json = serde_json::to_string(&frame).unwrap();
        let back: IacFrame = serde_json::from_str(&json).unwrap();
        match back.payload {
            FramePayload::Retract(p) => assert_eq!(p.original_frame_id, [0xAB; 16]),
            _ => panic!("expected Retract"),
        }
    }

    #[test]
    fn iac_frame_intent_lineage_serde_round_trip_non_empty() {
        use crate::invariants::i8::A2AIntent;

        let payload = FramePayload::TaskAssign(TaskAssignPayload {
            goal: "test".into(),
            scope: vec![],
            success_criteria: "done".into(),
            posture_preferences: PosturePreferences::default(),
            prior_distillate_ref: None,
        });
        let mut frame = make_frame(payload);
        frame.kind = FrameKind::TaskAssign;
        frame.intent_lineage = IntentLineage::new(vec![A2AIntent::new("standard")]);
        let json = serde_json::to_string(&frame).unwrap();
        let back: IacFrame = serde_json::from_str(&json).unwrap();
        assert_eq!(back.intent_lineage.as_slice().len(), 1);
        assert_eq!(back.intent_lineage.as_slice()[0].as_str(), "standard");
    }

    #[test]
    fn iac_frame_intent_lineage_serde_default_backward_compat() {
        // JSON without the intent_lineage field must deserialize to empty lineage
        let json = r#"{
            "frame_id":[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
            "timestamp_ns":0,
            "logical_clock":0,
            "from":{"spirit_id":"test-spirit","host_id":null,"role":null},
            "to":[{"spirit_id":"test-spirit","host_id":null,"role":null}],
            "kind":"TaskAssign",
            "intent":"Standard",
            "payload":{"TaskAssign":{"goal":"test","scope":[],"success_criteria":"done","posture_preferences":{"preferred_posture":null}}},
            "auto_marker":"HumanAuthored",
            "consent_envelope":null
        }"#;
        let frame: IacFrame = serde_json::from_str(json).unwrap();
        assert!(frame.intent_lineage.is_empty());
    }
}
