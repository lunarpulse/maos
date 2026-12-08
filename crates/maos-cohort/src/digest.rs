#![forbid(unsafe_code)]

//! Story 12.4a — cohort digest-read: the no-surveillance MECHANISM.
//!
//! A cross-member "read" travels over the NON-reserved `cohort:digest-read` A2A
//! intent (see [`maos_a2a_core::COHORT_INTENT_DIGEST_READ`]) so it is fully
//! consent-gated at both seams + the cohort role/version overlay (AC1 — a
//! *reserved* read would be an ungated read, the 12.3 P4 trap). The read is ONE
//! consent decision — the target's accept-gate — plus an intrinsic **correlated
//! reply** authorized by that admit, NOT re-gated by a second consent check
//! (AC2). Correlation is proven by a stable [`request_id`](DigestReadControl):
//! the reader mints it, the reply carries it, the digest is idempotent per
//! `request_id` (AC2b — NEVER the resetting envelope `frame_id`).
//!
//! This module owns the wire envelope (rendered onto the existing
//! [`TelemetryEventPayload`] carrier — F1, zero `maos-domain` touch), the
//! composition-owned [`CohortDigestDistributor`] courier, and the production
//! rupture-journal helper that lands a refused read's `ConsentRupture` in the
//! target member's Transparency Log (AC4 — the real F4 fix). The correlation
//! oracle + dedup live on [`crate::state::CohortManifestState`] (the
//! `DigestReadPort` impl).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use maos_a2a_core::router::A2APeerRouter;
use maos_a2a_core::{ConsentRuptureSink, COHORT_INTENT_DIGEST_READ};
use maos_domain::frame::{
    ConsentEnvelope, FrameAddress, FramePayload, IacFrame, TelemetryEventPayload,
};
use maos_domain::invariants::i1::IntentClass;
use maos_domain::invariants::i13::IntentLineage;
use maos_domain::invariants::i3::FrameOrigin;
use maos_domain::invariants::i8::A2AIntent;
use maos_iac::adapter::TransparencyLogAdapter;
use maos_spirit_abi::identity::{FrameKind, HostId};
use serde::{Deserialize, Serialize};

use crate::error::CohortError;
use crate::state::CohortManifestState;

/// Event-type discriminant carried in the `TelemetryEventPayload` (F1 carrier),
/// mirroring [`crate::control::CONTROL_EVENT_TYPE`] /
/// [`crate::halt_receipt::HALT_RECEIPT_EVENT_TYPE`].
pub const DIGEST_READ_EVENT_TYPE: &str = "maos.cohort-digest-read.v1";
pub const DIGEST_DAILY_SCOPE: &str = "daily";
pub const MAX_DIGEST_REQUEST_ID_LEN: usize = 128;
pub const MAX_DIGEST_SCOPE_LEN: usize = 64;
static NEXT_DIGEST_REQUEST_ID: AtomicU64 = AtomicU64::new(1);

fn valid_request_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_DIGEST_REQUEST_ID_LEN
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b':'))
}

fn validate_control(control: &DigestReadControl) -> Result<(), CohortError> {
    if !valid_request_id(control.request_id()) {
        return Err(CohortError::EControlEnvelopeInvalid);
    }
    if let DigestReadControl::Request {
        scope, delegation, ..
    } = control
    {
        if scope != DIGEST_DAILY_SCOPE || scope.len() > MAX_DIGEST_SCOPE_LEN {
            return Err(CohortError::EControlEnvelopeInvalid);
        }
        if let Some(delegation) = delegation {
            delegation.validate_shape()?;
        }
    }
    Ok(())
}

/// Whether a failed outbound send left the receiver's decision unknown. Three transport phases:
/// a DEFINITE refusal (a decoded receiver verdict) or a send that never left (local refusal,
/// TCP connect failure, handshake/pin failure) proves non-admission and cancels the
/// correlation; every other failure (write, read, timeout, uncorrelated response) is possibly
/// sent without a correlated verdict and keeps the correlation; an ACK is success.
fn admission_unknown(error: &maos_a2a_core::A2AError) -> bool {
    use maos_a2a_core::A2AError;
    !matches!(
        error,
        A2AError::PeerInternalFailure { .. }
            | A2AError::PeerIntakeTimeout { .. }
            | A2AError::IntentDenied { .. }
            | A2AError::IntentDeniedAtPeer { .. }
            | A2AError::ConsentExpired { .. }
            | A2AError::PeerIdentityMismatch { .. }
            | A2AError::ConsentGranterMismatch { .. }
            | A2AError::ConsentUnclassified { .. }
            | A2AError::ConsentUnclassifiedAtPeer { .. }
            | A2AError::ManifestRefusedAtPeer { .. }
            | A2AError::CohortTeamIdentityRefused { .. }
            | A2AError::CrossTeamCrossingRefused { .. }
            | A2AError::CrossingSourceTeamUnbound { .. }
            | A2AError::CohortConsentDenied { .. }
            | A2AError::CohortAdmissionRefused { .. }
            | A2AError::PinMismatch(_)
            | A2AError::PinInvalidated { .. }
            | A2AError::ConfigInvalid(_)
            | A2AError::HandshakeFailed { .. }
            | A2AError::ConnectFailed(_)
    )
}

/// Story 24.5 — the verified operator a sending Host attests for one digest read: the
/// operator's own issuer and subject plus the expressly policy-visible verified attributes. It
/// carries no assertion, no bearer and no validity beyond the delegation's own window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DelegatedOperator {
    pub issuer: String,
    pub subject: String,
    #[serde(default)]
    pub attributes: BTreeMap<String, String>,
}

/// Story 24.5 (D-24-5-01 A) — the sending Host's attestation that ONE named Spirit it admitted
/// asked for ONE digest read on behalf of ONE verified operator. It rides inside the request
/// frame (the authenticated, pinned transmission) and is never a reusable bearer: it names the
/// receiving Host, the operation, the scope and the request id, and it expires at an exclusive
/// deadline the sender clamped to the operator assertion's own expiry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DigestDelegation {
    /// The attesting Host; the receiver requires it to equal the authenticated sender.
    pub issuer_host: String,
    /// The sender's boot/admission incarnation of the Spirit (opaque to the receiver).
    pub incarnation: String,
    /// The originating Spirit the sender admitted.
    pub spirit: String,
    /// The exact receiving Host this delegation is addressed to.
    pub audience_host: String,
    /// The operation (`cohort:digest-read`).
    pub operation: String,
    pub scope: String,
    pub request_id: String,
    /// Unix seconds of the sender's attestation.
    pub issued_at: u64,
    /// Unix seconds before which the operator's assertion was not valid, when it said so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_before: Option<u64>,
    /// Exclusive deadline, unix seconds.
    pub expires_at: u64,
    pub operator: DelegatedOperator,
}

const MAX_DELEGATION_FIELD_LEN: usize = 256;
const MAX_DELEGATION_ATTRIBUTES: usize = 16;
const MAX_DELEGATION_ATTRIBUTE_NAME_LEN: usize = 64;

impl DigestDelegation {
    /// Bounded, non-empty fields only. Semantics (audience, window, identity) belong to the
    /// receiving Host's verifier, which holds the trusted clock.
    fn validate_shape(&self) -> Result<(), CohortError> {
        let fields = [
            &self.issuer_host,
            &self.incarnation,
            &self.spirit,
            &self.audience_host,
            &self.operation,
            &self.scope,
            &self.request_id,
            &self.operator.issuer,
            &self.operator.subject,
        ];
        if fields
            .iter()
            .any(|field| field.is_empty() || field.len() > MAX_DELEGATION_FIELD_LEN)
            || self.operator.attributes.len() > MAX_DELEGATION_ATTRIBUTES
            || self.operator.attributes.iter().any(|(name, value)| {
                name.is_empty()
                    || name.len() > MAX_DELEGATION_ATTRIBUTE_NAME_LEN
                    || value.len() > MAX_DELEGATION_FIELD_LEN
            })
        {
            return Err(CohortError::EControlEnvelopeInvalid);
        }
        Ok(())
    }
}

/// The longest a delegation lives, seconds: the sender clamps to it and every receiver-side
/// time check (the governed verifier and the replay judgment) enforces it.
pub const DELEGATION_MAX_LIFETIME_SECS: u64 = 60;

impl DigestDelegation {
    /// The delegation's FULL time-window predicate at the trusted instant `now`: a bounded
    /// positive lifetime, `issued_at <= now`, `not_before <= now` where present, and
    /// `now < expires_at`. Replay judgment holds every attested replay to this window.
    #[must_use]
    pub fn window_valid_at(&self, now: u64) -> bool {
        self.expires_at > self.issued_at
            && self.expires_at - self.issued_at <= DELEGATION_MAX_LIFETIME_SECS
            && self.issued_at <= now
            && self.not_before.is_none_or(|not_before| not_before <= now)
            && now < self.expires_at
    }
}

/// A member's self-reported daily activity — the typed summary a target chooses
/// to expose in a correlated reply (AC2). Serialized into the existing
/// `TelemetryEvent` carrier so 12.4a stays zero-`maos-domain`-delta; 12.4b
/// renders it into the J3 day-30 narrative digest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DigestSummary {
    /// Frames the member processed in the reporting window.
    pub frames: u64,
    /// Halt receipts the member owns in the window.
    pub halts: u64,
    /// Cross-agent conflicts the member observed in the window.
    pub conflicts: u64,
}

/// The `cohort:digest-read` wire envelope: a request naming the scope it wants,
/// or a reply carrying the correlated `request_id` + the target's chosen
/// summary. Rendered onto [`TelemetryEventPayload`] — no new `FramePayload`
/// variant, no new `A2AJsonRpcRequest` field (F1 idiom).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum DigestReadControl {
    /// Reader → target: "send me your digest for `scope`". `request_id` is the
    /// stable correlation + replay-dedup key (mirrors 12.3 `halt_id`).
    ///
    /// `delegation` (Story 24.5) is the sending Host's attestation of the originating Spirit
    /// and verified operator; absent on an unattested read.
    Request {
        request_id: String,
        scope: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delegation: Option<DigestDelegation>,
    },
    /// Target → reader: the correlated reply, tagged with the request's id.
    Reply {
        request_id: String,
        summary: DigestSummary,
    },
}

impl DigestReadControl {
    /// Validate + decode a `cohort:digest-read` frame. Mirrors
    /// [`crate::control::CohortManifestControl::from_frame`] with the
    /// non-reserved digest-read intent + this module's event type.
    pub fn from_frame(frame: &IacFrame) -> Result<Self, CohortError> {
        let intent = frame
            .consent_envelope
            .as_ref()
            .and_then(|envelope| envelope.intent_class.as_ref())
            .map(|intent| intent.as_str());
        if intent != Some(COHORT_INTENT_DIGEST_READ) || frame.kind != FrameKind::TelemetryEvent {
            return Err(CohortError::EControlEnvelopeInvalid);
        }
        let FramePayload::TelemetryEvent(payload) = &frame.payload else {
            return Err(CohortError::EControlEnvelopeInvalid);
        };
        if payload.event_type != DIGEST_READ_EVENT_TYPE {
            return Err(CohortError::EControlEnvelopeInvalid);
        }
        let control = serde_json::from_str(&payload.data)
            .map_err(|error| CohortError::EControlEnvelopeDecode(error.to_string()))?;
        validate_control(&control)?;
        Ok(control)
    }

    pub fn telemetry_payload(&self) -> Result<TelemetryEventPayload, CohortError> {
        Ok(TelemetryEventPayload {
            event_type: DIGEST_READ_EVENT_TYPE.into(),
            data: serde_json::to_string(self)
                .map_err(|error| CohortError::EControlEnvelopeDecode(error.to_string()))?,
        })
    }

    /// The stable correlation id — the AC2b dedup key, invariant across
    /// re-ships (unlike the resetting per-ship envelope `frame_id`).
    pub fn request_id(&self) -> &str {
        match self {
            Self::Request { request_id, .. } | Self::Reply { request_id, .. } => request_id,
        }
    }
}

/// Replies a pass has drained from the pending queue but not finished. If the pass is cancelled
/// (aborted task, shutdown) the drained replies are abandoned and their admitted grants released,
/// so cancellation can never leak a held reply capability or a slot in the admitted table.
struct DrainedReplies<'a> {
    state: &'a CohortManifestState,
    queue: std::collections::VecDeque<(String, String, String)>,
}

impl Drop for DrainedReplies<'_> {
    fn drop(&mut self) {
        for (requester, request_id, _) in self.queue.drain(..) {
            let _ = self
                .state
                .complete_admitted_digest_reply(&HostId(requester), &request_id);
        }
    }
}

/// What one pass over the pending digest replies did: replies shipped, and the
/// requesters whose reply was abandoned after its single attempt.
#[derive(Debug, Default)]
pub struct ReplyServiceReport {
    pub shipped: usize,
    pub failed: Vec<(String, CohortError)>,
}

/// Composition-owned courier for the `cohort:digest-read` request/reply pair. A
/// structural sibling of [`crate::distribution::CohortDistributor`] /
/// [`crate::halt_receipt::HaltReceiptDistributor`], swapping the intent + event
/// type. It owns no trust decision: the router enforces consent on the request
/// and the correlated-reply exemption on the reply; this type only emits frames.
/// One intent + one correlated reply — NOT a general request/response framework.
pub struct CohortDigestDistributor {
    state: Arc<CohortManifestState>,
    router: Arc<dyn A2APeerRouter>,
    from: FrameAddress,
    next_frame_id: AtomicU64,
}

impl CohortDigestDistributor {
    pub fn new(
        state: Arc<CohortManifestState>,
        router: Arc<dyn A2APeerRouter>,
        from: FrameAddress,
    ) -> Self {
        Self {
            state,
            router,
            from,
            next_frame_id: AtomicU64::new(1),
        }
    }

    /// Reader side — mint a bounded, host-namespaced request id, publish a
    /// provisional correlation capability, and ship the consent-gated request.
    /// A NACK or transport failure rolls the capability back; only an ACK leaves
    /// it live for the single correlated reply.
    pub async fn request_read(&self, target: &HostId, scope: &str) -> Result<String, CohortError> {
        self.request_read_with(target, scope, |_| Ok(None)).await
    }

    /// [`Self::request_read`] carrying the sending Host's delegation (Story 24.5): `delegate`
    /// receives the freshly minted request id and builds the attestation bound to it. A build
    /// failure ships nothing and leaves no correlation capability.
    pub async fn request_read_delegated(
        &self,
        target: &HostId,
        scope: &str,
        delegate: impl FnOnce(&str) -> Result<DigestDelegation, CohortError>,
    ) -> Result<String, CohortError> {
        self.request_read_with(target, scope, |request_id| delegate(request_id).map(Some))
            .await
    }

    async fn request_read_with(
        &self,
        target: &HostId,
        scope: &str,
        delegate: impl FnOnce(&str) -> Result<Option<DigestDelegation>, CohortError>,
    ) -> Result<String, CohortError> {
        if scope != DIGEST_DAILY_SCOPE {
            return Err(CohortError::EControlEnvelopeInvalid);
        }
        let sequence = NEXT_DIGEST_REQUEST_ID.fetch_add(1, Ordering::Relaxed);
        let minted_at_ns = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|error| CohortError::EInvalidDigestRequest(error.to_string()))?
            .as_nanos();
        let host = self
            .from
            .host_id
            .as_ref()
            .map_or("local", |host| host.as_str());
        let request_id = format!("{host}:{minted_at_ns:032x}:{sequence:016x}");
        let delegation = delegate(&request_id)?;
        self.state
            .note_digest_request_sent(target, &request_id, scope)?;
        let control = DigestReadControl::Request {
            request_id: request_id.clone(),
            scope: scope.to_string(),
            delegation,
        };
        let payload = control.telemetry_payload();
        let result = match payload {
            Ok(payload) => {
                let frame = self.frame_for(target, payload);
                self.router.route_outbound(frame, target).await
            }
            Err(error) => {
                self.state.cancel_digest_request(target, &request_id)?;
                return Err(error);
            }
        };
        if let Err(error) = result {
            // Only a failure that PROVES non-admission (a decoded refusal from the receiver, or a
            // refusal before the frame left) releases the correlation. A write, read or timeout
            // failure after the send decoded no verdict: the receiver may have committed, so the
            // correlation stays (bounded) for the possible reply and the caller is told the
            // outcome is unknown, with the id.
            if admission_unknown(&error) {
                return Err(CohortError::EDigestAdmissionUnknown(request_id));
            }
            self.state.cancel_digest_request(target, &request_id)?;
            return Err(CohortError::EDistributionFailed(error.to_string()));
        }
        Ok(request_id)
    }

    /// Target side — ship ONE correlated reply (send-exempt) to `requester`,
    /// tagged with `request_id` + the chosen `summary`. Send-exempt only because
    /// the router's port confirms this host admitted the matching request (AC2);
    /// a reply for an unadmitted `request_id` is denied by the seam. Shipping the
    /// same reply twice is safe — the reader dedups per `request_id` (AC2b).
    pub async fn reply_read(
        &self,
        requester: &HostId,
        request_id: &str,
        summary: &DigestSummary,
    ) -> Result<(), CohortError> {
        let control = DigestReadControl::Reply {
            request_id: request_id.to_string(),
            summary: summary.clone(),
        };
        validate_control(&control)?;
        let payload = control.telemetry_payload()?;
        let frame = self.frame_for(requester, payload);
        self.router
            .route_outbound(frame, requester)
            .await
            .map_err(|error| CohortError::EDistributionFailed(error.to_string()))?;
        self.state
            .complete_admitted_digest_reply(requester, request_id)?;
        Ok(())
    }

    /// Target side — service every reply obligation this host accrued by
    /// admitting a request, shipping each correlated reply (send-exempt) with
    /// the target's chosen `summary`. The reader dedups by `request_id`, so a
    /// re-serviced reply never double-counts.
    ///
    /// Each obligation gets exactly ONE attempt. A reply whose send fails is
    /// abandoned: its admitted grant is released and it is never requeued, so an
    /// unreachable or retired requester cannot make this host redial, rewrite
    /// audit rows or fill its logs for as long as the request stays pending (R3
    /// §4 "no retry backlog or failure logging"). The requester may ask again.
    pub async fn service_pending_replies(
        &self,
        summary: &DigestSummary,
    ) -> Result<usize, CohortError> {
        let report = self.service_pending_replies_report(summary).await?;
        match report.failed.into_iter().next() {
            Some((_, error)) => Err(error),
            None => Ok(report.shipped),
        }
    }

    /// [`Self::service_pending_replies`] reporting every abandoned reply by
    /// requester, so a caller can log each destination at its own bounded rate.
    pub async fn service_pending_replies_report(
        &self,
        summary: &DigestSummary,
    ) -> Result<ReplyServiceReport, CohortError> {
        let mut owed = DrainedReplies {
            state: &self.state,
            queue: self.state.drain_pending_digest_replies()?.into(),
        };
        let mut report = ReplyServiceReport::default();
        while let Some((requester, request_id, scope)) = owed.queue.front().cloned() {
            let outcome = if scope != DIGEST_DAILY_SCOPE {
                Err(CohortError::EControlEnvelopeInvalid)
            } else {
                self.reply_read(&HostId(requester.clone()), &request_id, summary)
                    .await
            };
            owed.queue.pop_front();
            match outcome {
                Ok(()) => report.shipped += 1,
                Err(error) => {
                    self.state
                        .complete_admitted_digest_reply(&HostId(requester.clone()), &request_id)?;
                    report.failed.push((requester, error));
                }
            }
        }
        Ok(report)
    }

    fn frame_for(&self, peer: &HostId, payload: TelemetryEventPayload) -> IacFrame {
        let mut frame_id = [0u8; 16];
        frame_id[8..].copy_from_slice(
            &self
                .next_frame_id
                .fetch_add(1, Ordering::Relaxed)
                .to_be_bytes(),
        );
        let recipient = FrameAddress {
            spirit_id: self.from.spirit_id.clone(),
            host_id: Some(peer.clone()),
            role: None,
        };
        let mut recipients = smallvec::SmallVec::new();
        recipients.push(recipient);
        let envelope = ConsentEnvelope::with_fine_grained_intent(
            self.from.clone(),
            A2AIntent::new(COHORT_INTENT_DIGEST_READ),
        );
        IacFrame {
            frame_id,
            timestamp_ns: 0,
            logical_clock: 0,
            from: self.from.clone(),
            to: recipients,
            kind: FrameKind::TelemetryEvent,
            intent: IntentClass::Readonly,
            payload: FramePayload::TelemetryEvent(payload),
            auto_marker: FrameOrigin::SpiritAuto,
            consent_envelope: Some(envelope),
            intent_lineage: IntentLineage::default(),
        }
    }
}

/// Intent stamped on a transport-layer peer-identity `ConsentRupture` (a pin mismatch, SAN or
/// certificate-validity refusal). Such a rupture has no denied frame and therefore no envelope;
/// without a stable intent the daemon's rupture sink would refuse to journal it. One row per
/// refused attempt; the bounded listen aggregate is the separate `cohort:peer-identity-refusals`.
pub const PEER_IDENTITY_REFUSAL_INTENT: &str = "a2a:peer-identity-refusal";

/// True only for the envelope-less, DIAL-side rupture `A2ARouterCore::journal_peer_identity_refusal*`
/// builds: every rejection is a peer-identity reason. Any other envelope-less rupture stays
/// refused, so a denial can never be journaled without its denied intent, and a listen-side
/// refusal never gets a per-refusal row here (the bounded digest owns it; R3 §4).
fn is_peer_identity_rupture(frame: &IacFrame) -> bool {
    let FramePayload::ConsentRupture(rupture) = &frame.payload else {
        return false;
    };
    frame.consent_envelope.is_none()
        && frame
            .to
            .first()
            .is_some_and(|address| address.spirit_id.as_str() == "dial")
        && !rupture.rejected.is_empty()
        && rupture.rejected.iter().all(|rejection| {
            matches!(
                rejection.reason,
                maos_domain::frame::RuptureReason::PeerIdentityUnverified
                    | maos_domain::frame::RuptureReason::CertPostGraceReject
            )
        })
}

/// Story 12.4a / AC4 — journal a production-produced `ConsentRupture` frame into
/// the Transparency Log, preserving the router-minted `rupture_id`. This is the
/// receiver-drain endpoint the F4 fix wires: `A2ARouterCore::install_rupture_sink`
/// pushes the rupture (earned by the accept-cohort-deny path, `router.rs:1024`),
/// the composition root drains the channel and calls this. The row is written as
/// `FrameKind::ConsentRupture` on the denier=target host, where the affected
/// member queries it via `maosctl audit query --frame-kind ConsentRupture`.
///
/// Story 17-8 AC3.5 (D-17-8-03 A) — when the denied frame's envelope was granted
/// by its sender (the rupture's `to[0]`), the same transaction records the
/// grant-scoped rupture naming each rejected local incarnation, which withholds
/// that granter's earlier frames of the same intent class from it. The rejected
/// address carries this host's id as the peer wrote it, so resolution reads the
/// Spirit id only; the key's granter is the TLS-bound peer itself.
///
/// Non-rupture frames are ignored (defense-in-depth: only a genuine rupture is
/// journaled here — the sink never hand-writes a row for anything else).
pub fn journal_rupture_frame(log: &TransparencyLogAdapter, frame: &IacFrame) -> Result<(), String> {
    if frame.kind != FrameKind::ConsentRupture {
        return Err("rupture sink received a non-rupture frame".into());
    }
    let envelope_intent = frame
        .consent_envelope
        .as_ref()
        .and_then(|envelope| envelope.intent_class.as_ref())
        .map(|intent| intent.as_str());
    // The transport intent is reserved: a peer-authored envelope (a consent denial keeps the
    // denied frame's envelope) must not be able to forge a peer-identity row.
    if envelope_intent == Some(PEER_IDENTITY_REFUSAL_INTENT) {
        return Err("rupture frame carries the reserved peer-identity refusal intent".into());
    }
    let intent = envelope_intent
        .or_else(|| is_peer_identity_rupture(frame).then_some(PEER_IDENTITY_REFUSAL_INTENT))
        .ok_or_else(|| "rupture frame is missing denied intent attribution".to_string())?;
    let payload_bytes = serde_json::to_vec(&frame.payload).map_err(|error| error.to_string())?;
    let direction = frame.to.first().map_or("", |a| a.spirit_id.as_str());
    // A dial-side peer-identity row names its configured destination (`dial@<peer>`); a listen
    // hint is an unauthenticated claim and stays unattributed (the bounded digest names only
    // configured peers).
    let dial_destination = frame
        .to
        .first()
        .and_then(|address| address.host_id.as_ref())
        .filter(|_| direction == "dial" && is_peer_identity_rupture(frame))
        .map(|host| format!("dial@{}", host.as_str()));
    let to_spirit_id = dial_destination.as_deref().unwrap_or(direction);
    let grant = frame.consent_envelope.as_ref().filter(|envelope| {
        frame
            .to
            .first()
            .is_some_and(|sender| envelope.granted_by(sender))
    });
    let rejected: Vec<&str> = match &frame.payload {
        FramePayload::ConsentRupture(rupture) => rupture
            .rejected
            .iter()
            .map(|rejection| rejection.address.spirit_id.as_str())
            .collect(),
        _ => Vec::new(),
    };
    let recipient_pids: Vec<u32> = match (grant, log.recipient_resolver()) {
        (Some(_), Some(resolver)) => resolver.resolve(&rejected).into_iter().flatten().collect(),
        _ => Vec::new(),
    };
    // j1-crosshost-2b §A6 review P6 — the typed write verdict is CHECKED. The
    // router mints a fresh ULID per consent-intent denial (`emit_consent_rupture`)
    // since 18-0 (D-18-0-11; it once mixed a peer frame-id half with a
    // process-local counter that collided across restarts), so for that path a
    // `Duplicate` now means a replayed rupture frame. Silently
    // swallowing it would suppress a durable rupture record — exactly the
    // fail-loud behaviour this ConsentRupture path was built to keep. Surface it
    // as an error so the rupture is never quietly missing from the TL.
    let write = log
        .insert_consent_rupture(
            Some(frame.frame_id),
            frame.from.spirit_id.as_str(),
            to_spirit_id,
            intent,
            &payload_bytes,
            frame.auto_marker,
            grant.map(|envelope| (envelope, recipient_pids.as_slice())),
        )
        .into_inner();
    if write == maos_iac::FrameRowWrite::Duplicate {
        return Err(format!(
            "rupture row {} was already present — this rupture event was NOT journaled \
             (id collision across restarts?); audit before trusting the TL's rupture set",
            frame
                .frame_id
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        ));
    }
    Ok(())
}

/// Production adapter that durably journals the rupture before returning to
/// the router's deny path.
pub struct CohortRuptureLogSink {
    log: Arc<TransparencyLogAdapter>,
}

impl CohortRuptureLogSink {
    pub fn new(log: Arc<TransparencyLogAdapter>) -> Self {
        Self { log }
    }
}

impl ConsentRuptureSink for CohortRuptureLogSink {
    fn append(&self, frame: &IacFrame) -> Result<(), String> {
        journal_rupture_frame(&self.log, frame)
    }
}
