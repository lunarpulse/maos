//! Shared types for the IAC Bus port trait.
//!
//! These types are referenced by `IacBusPort` methods and live in
//! `maos-domain` so the port trait can reference them without a
//! dependency on `maos-kernel-core`.

use maos_spirit_abi::identity::FrameKind;

use crate::frame::RetractPayloadError;
use crate::invariants::i3::FrameOrigin;

/// Typed error for IAC bus operations.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum IacBusError {
    #[error("intent promotion denied for recipient {recipient}")]
    IntentPromotionDenied { recipient: String },
    #[error("promotion distillate not found")]
    PromotionDistillateNotFound,
    #[error("promotion distillate storage failure: {0}")]
    PromotionDistillateStorage(String),
    #[error("spirit {0} is not registered — call register_spirit first")]
    UnknownSpirit(String),
    /// Story 21-7 (D-21-7-04 C) — the unbound port journals at pid 0 and carries only the
    /// kernel's frames; a Spirit's frame is never attributed to the root.
    #[error("sender {0} cannot send through the unbound IAC port")]
    UnattributedSender(String),
    #[error(
        "epistemic halt queue overflow for spirit {0} — kernel MUST raise watchdog (Story 3.3)"
    )]
    HaltQueueOverflow(String),
    #[error("channel closed for spirit {0} kind {1:?}")]
    ChannelClosed(String, FrameKind),
    #[error("frame serialization failed: {0}")]
    SerializationFailed(String),
    /// Story 6.3 — cross-host routing requested but no A2A peer configured
    /// for the named `host_id`. Replaces the v0.3-β `CrossHostUnsupported`
    /// blanket reject — the kernel-core mailbox now routes through the
    /// composition-root-installed `A2ARouter` when one is present, and only
    /// fires this variant when the operator has not declared a peer.
    #[error("cross-host routing requires an A2A peer configured for host_id {host_id}")]
    CrossHostNotConfigured { host_id: String },
    /// Story 6.3 — ADR-012 typed-intent consent denied by the A2A router
    /// (send-side or accept-side). The direction distinguishes SENDER-side
    /// outbound rejection from RECEIVER-side intake rejection.
    #[error("cross-host intent denied ({direction:?}): {intent} for peer {peer}")]
    CrossHostIntentDenied {
        peer: String,
        intent: String,
        direction: CrossHostIntentDirection,
    },
    /// Story 6.3 — TOFU pin mismatch or not-pinned on cross-host delivery.
    #[error("cross-host pin mismatch for peer {peer}: {detail}")]
    CrossHostPinMismatch { peer: String, detail: String },
    /// Story 6.3 — consent envelope expired on cross-host delivery.
    #[error("cross-host consent expired for peer {peer} at {expired_at_ns} (now {now_ns})")]
    CrossHostConsentExpired {
        peer: String,
        expired_at_ns: u64,
        now_ns: u64,
    },
    /// Story 6.3 — outbound timed out awaiting receiver ACK — partition
    /// behavior per architecture §7.2.
    #[error(
        "cross-host partition timeout for peer {peer} after {timeout_secs}s (frame {frame_id:?})"
    )]
    CrossHostPartitionTimeout {
        peer: String,
        frame_id: [u8; 16],
        timeout_secs: u64,
    },
    /// Story 6.3 — cross-host transport failure (serialization / I/O / framing).
    #[error("cross-host transport failure for peer {peer}: {detail}")]
    CrossHostTransportFailure { peer: String, detail: String },
    #[error("peer {peer} reported an internal failure: {message}")]
    CrossHostPeerInternalFailure { peer: String, message: String },
    #[error("peer {peer} reported an intake timeout: {message}")]
    CrossHostPeerIntakeTimeout { peer: String, message: String },
    #[error("cross-host configuration invalid: {detail}")]
    CrossHostConfigInvalid { detail: String },
    /// FR13 (KQ2) — a quarantined sender's frame is refused before the log append.
    #[error("sender spirit_pid {spirit_pid} is quarantined; frame refused")]
    SenderQuarantined { spirit_pid: u32 },
    #[error(
        "spirit restart detected on peer {peer}: prior={prior_boot_nonce} observed={observed_boot_nonce}"
    )]
    CrossHostSpiritRestartDetected {
        peer: String,
        prior_boot_nonce: u64,
        observed_boot_nonce: u64,
    },
    #[error("peer identity mismatch: expected {expected}, asserted {asserted}")]
    CrossHostPeerIdentityMismatch { expected: String, asserted: String },
    #[error("consent granter mismatch: granter {granter}, frame from {frame_from}")]
    CrossHostConsentGranterMismatch { granter: String, frame_from: String },
    #[error("cohort consent denied ({direction:?}) for peer {peer}: {reason:?}")]
    CrossHostCohortConsentDenied {
        peer: String,
        direction: CrossHostIntentDirection,
        reason: CrossHostCohortConsentDenial,
    },
    #[error(
        "cohort team identity refused ({direction:?}) on host {host}: claimed {claimed_team:?}, declared {declared:?}"
    )]
    CrossHostCohortTeamIdentityRefused {
        peer: String,
        direction: CrossHostIntentDirection,
        host: String,
        claimed_team: Option<String>,
        declared: Option<String>,
    },
    #[error(
        "crossing source team unbound for peer {peer}: envelope {envelope_team}, payload {payload_team}"
    )]
    CrossHostCrossingSourceTeamUnbound {
        peer: String,
        envelope_team: String,
        payload_team: String,
    },
    #[error(
        "cross-team crossing refused at peer {peer} ({reason}): {from_team} -> {to_team} for {intent}: {detail}"
    )]
    CrossHostCrossTeamCrossingRefused {
        peer: String,
        reason: String,
        detail: String,
        from_team: String,
        to_team: String,
        intent: String,
    },
    #[error("cross-host consent unclassified ({reason:?}) for peer {peer}")]
    CrossHostConsentUnclassified {
        peer: String,
        reason: CrossHostUnclassifiedReason,
    },
    #[error("cross-host consent unclassified at peer {peer} ({reason:?})")]
    CrossHostConsentUnclassifiedAtPeer {
        peer: String,
        reason: CrossHostUnclassifiedReason,
    },
    #[error("cross-host intent denied at peer {peer}: {message}")]
    CrossHostIntentDeniedAtPeer { peer: String, message: String },
    /// Story 6.3 — the A2A router returned a failure when routing a
    /// cross-host frame (intent denied / TOFU mismatch / partition / etc.).
    /// String-bearing per ADR-010 hexagonal layering (maos-domain MUST NOT
    /// depend on maos-a2a; the maos-a2a adapter formats `A2AError` into the
    /// string carrier when constructing this variant).
    /// DEPRECATED — use the typed sub-variants above instead. This variant
    /// is retained for backward compatibility with existing test stubs.
    #[error("cross-host A2A route failed: {0}")]
    CrossHostRouteFailure(String),
    /// Story 29.5 — typed send stage: the router refused BEFORE any attempt that could have
    /// written to the wire (local policy, pin verification, a dial refused before its socket
    /// started). Wraps the underlying typed error; a decoded peer reply is NEVER wrapped, so a
    /// peer cannot make a real transmission look untransmitted. The adapter unwraps it with
    /// [`IacBusError::into_send_stage`]; every other consumer sees the inner error.
    #[error(transparent)]
    CrossHostNotTransmitted(Box<IacBusError>),
    #[error("channel full for spirit {0} kind {1:?} — backpressure")]
    QueueFull(String, FrameKind),
    #[error("spirit {0} is already registered — deregister before re-registering")]
    AlreadyRegistered(String),
    /// Story 4.5 — NFR-Aud-14: cross-Spirit frame arrived with no
    /// intent_lineage AND non-human origin. The kernel auto-computes
    /// lineage for `FrameOrigin::HumanAuthored` originating frames
    /// (single-class lineage from `frame.intent`), so this variant
    /// fires for Spirit-emitted cross-Spirit frames missing lineage —
    /// the structural sign of consent-laundering through re-emission.
    #[error("intent_lineage chain broken on cross-Spirit frame from {from} to {to}: empty lineage on non-human origin {origin:?}")]
    EIntentLineageBroken {
        from: String,
        to: String,
        origin: FrameOrigin,
    },
    /// Story 6.1 — retract authority violation: only the original sender
    /// can retract their own frame in v0.5-α.
    #[error("retract authority violation: spirit {caller} cannot retract frame from spirit {original_sender}")]
    RetractAuthorityViolation {
        caller: String,
        original_sender: String,
    },
    /// Story 6.1 — retract payload validation failed.
    #[error("retract payload validation failed: {0}")]
    RetractPayloadInvalid(#[from] RetractPayloadError),
    /// Story 6.2 — FR21: Orchestrator emitted a follow-up `task.assign` referencing
    /// raw Worker output (or no predecessor at all) when a prior Worker
    /// `TaskComplete` exists in the session's log_recall window. Closes the
    /// raw-output context-overflow loophole — the Orchestrator MUST dispatch
    /// against a `DistillationReceipt::digest_frame_id`, not against raw frame ids.
    #[error("orchestrator dispatch references raw worker output not a distillate: orchestrator {orchestrator} task {task_id}")]
    EOrchestratorDispatchRawOutput {
        orchestrator: String,
        task_id: String,
    },
}

impl IacBusError {
    /// Mark a router refusal as raised before any attempt that could have written.
    pub fn not_transmitted(self) -> Self {
        match self {
            wrapped @ Self::CrossHostNotTransmitted(_) => wrapped,
            other => Self::CrossHostNotTransmitted(Box::new(other)),
        }
    }

    /// Split the send-stage marker off: the underlying error and whether nothing could have
    /// been transmitted.
    pub fn into_send_stage(self) -> (Self, bool) {
        match self {
            Self::CrossHostNotTransmitted(inner) => (inner.into_send_stage().0, true),
            other => (other, false),
        }
    }
}

/// Direction context for cross-host intent denial — per ADR-012 defense-in-depth.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossHostIntentDirection {
    Send,
    Accept,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossHostUnclassifiedReason {
    Absent,
    NonCanonical,
    Oversized,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CrossHostCohortConsentDenial {
    ActingRoleAbsent,
    ManifestVersionAbsent,
    RoleNotEntitled,
    NoGrant,
    ManifestSkew {
        sender_version: u64,
        receiver_version: u64,
        delta: u64,
    },
    StateUnavailable,
    CrossingDeferRefused,
}

/// Outcome of a `retract` operation — Story 6.1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetractOutcome {
    /// Retract emitted; original frame marked retracted in TL.
    Retracted { retract_frame_id: [u8; 16] },
    /// Already retracted earlier — idempotent re-emission.
    Already { existing_retract_frame_id: [u8; 16] },
    /// Original frame_id not found in TL — return error rather than silently emit.
    OriginalNotFound,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eintent_lineage_broken_display() {
        let err = IacBusError::EIntentLineageBroken {
            from: "spirit-a".into(),
            to: "spirit-b".into(),
            origin: FrameOrigin::SpiritAuto,
        };
        let msg = format!("{err}");
        assert!(msg.contains("spirit-a"));
        assert!(msg.contains("spirit-b"));
        assert!(msg.contains("SpiritAuto"));
    }

    #[test]
    fn eintent_lineage_broken_spirit_drafted() {
        let err = IacBusError::EIntentLineageBroken {
            from: "s1".into(),
            to: "s2".into(),
            origin: FrameOrigin::SpiritDraftedHumanApproved,
        };
        let msg = format!("{err}");
        assert!(msg.contains("SpiritDraftedHumanApproved"));
    }
}
