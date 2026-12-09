//! JSON-RPC 2.0 framing per FR23b.
//!
//! Per FR47 the framing is HAND-ROLLED via `serde_json` — NO
//! `jsonrpc-core` / `jsonrpsee` crate. At v0.5 the framing supports a SINGLE
//! method `"iac.deliver"`; the payload is the same `IacFrame` shape used on
//! the same-Host bus.
//!
//! Error code mapping (per AC3):
//!   * `-32700` JSON-RPC parse error (malformed payload)
//!   * `-32600` invalid request (missing `jsonrpc` / `method` / `params`)
//!   * `-32601` method not found
//!   * `-32001` `EIntentDenied`
//!   * `-32002` TOFU `EPinMismatch::NotPinned`
//!   * `-32003` Consent envelope expired
//!   * `-32004` `SpiritRestartDetected` — peer's `boot_nonce` rolled (NFR-Rel-6)
//!   * `-32099` Other A2AError catch-all (with the variant's message)

use maos_domain::frame::IacFrame;
use serde::{Deserialize, Serialize};

pub const JSONRPC_VERSION: &str = "2.0";

/// The only RPC method at v0.5.
pub const METHOD_IAC_DELIVER: &str = "iac.deliver";

/// The distinct, versioned method of the J1 orphan notification (26.2). An
/// older receiver's `validate` accepts only [`METHOD_IAC_DELIVER`], so it answers
/// this method with `-32601` and never ACKs: the sender's obligation stays
/// pending. A new receiver ACKs it only after durable persistence by its
/// installed orphan port, and refuses the notice shape on `iac.deliver`.
pub const METHOD_J1_ORPHAN: &str = "iac.j1Orphan.v1";

/// `TaskComplete` result of a J1 orphan notice.
pub const J1_ORPHAN_RESULT: &str = "orphaned";

/// `frame.from.spirit_id` of a kernel-authored J1 orphan notice.
pub const J1_ORPHAN_KERNEL_SENDER: &str = "__kernel";

/// The exact delegation consent intent (`orchestrator::DELEGATION_CONSENT_INTENT`,
/// `spirits/orchestrator/src/lib.rs`) the J1 orphan notice rides on. Mirrored
/// here because this crate cannot depend on a Spirit crate; the notice carries
/// no new grant, and any other intent keeps the ordinary method.
pub const J1_ORPHAN_INTENT: &str = "development-task:write-workspace";

/// Version of the dedicated durable-receipt reply to [`METHOD_J1_ORPHAN`].
pub const J1_ORPHAN_RECEIPT_VERSION: u8 = 1;

/// The receipt id a durable record of the notice `notice_frame_id` must carry:
/// the notice id's byte 7 must have high nibble exactly `0x40`, replaced by
/// `0x10`. `None` for any other id.
pub fn derive_orphan_receipt_id(notice_frame_id: [u8; 16]) -> Option<[u8; 16]> {
    if notice_frame_id[7] & 0xF0 != 0x40 {
        return None;
    }
    let mut out = notice_frame_id;
    out[7] = (out[7] & 0x0F) | 0x10;
    Some(out)
}

/// Whether `frame` has EXACTLY the shape of a J1 orphan notice: a
/// kernel-authored `TaskComplete{"orphaned"}` from `__kernel@<host>` to one
/// addressed Spirit on one host, carrying a consent envelope with exactly the
/// J1 delegation intent. Selects the distinct method on send and is refused on
/// the ordinary method at receive.
pub fn is_j1_orphan_notice(frame: &IacFrame) -> bool {
    use maos_domain::frame::FramePayload;
    frame.kind == maos_spirit_abi::identity::FrameKind::TaskComplete
        && frame.auto_marker == maos_domain::invariants::i3::FrameOrigin::Kernel
        && frame.from.spirit_id.as_str() == J1_ORPHAN_KERNEL_SENDER
        && frame.from.host_id.is_some()
        && frame.to.len() == 1
        && frame.to[0].host_id.is_some()
        && frame
            .consent_envelope
            .as_ref()
            .and_then(|envelope| envelope.intent_class.as_ref())
            .map(|intent| intent.as_str())
            == Some(J1_ORPHAN_INTENT)
        && matches!(&frame.payload, FramePayload::TaskComplete(p) if p.result == J1_ORPHAN_RESULT)
}

/// Error code constants.
pub const CODE_PARSE_ERROR: i32 = -32700;
pub const CODE_INVALID_REQUEST: i32 = -32600;
pub const CODE_METHOD_NOT_FOUND: i32 = -32601;
pub const CODE_INTENT_DENIED: i32 = -32001;
pub const CODE_PIN_MISMATCH_NOT_PINNED: i32 = -32002;
pub const CODE_CONSENT_EXPIRED: i32 = -32003;
/// Story 6.3 §A1 P6 (Epic 6 retro 2026-05-28) — peer's Spirit `boot_nonce`
/// has rolled relative to the stored TOFU pin; the receiver MUST invalidate
/// the prior pin and refuse the frame. NFR-Rel-6 detection floor.
pub const CODE_SPIRIT_RESTART_DETECTED: i32 = -32004;
/// Story 8.6 (AC-T7) — the per-connection intake exceeded its bounded timeout
/// (slow-loris / stalling-intake defense). The live TCP transport owns the read
/// side, so it aborts the per-connection task on expiry rather than racing a
/// dangling future (the exact gap Story 8.5 deferred twice). Additive constant;
/// does not change any existing signature (AC-A6).
pub const CODE_TIMEOUT: i32 = -32005;
/// Story 8.6 (AC-T8) — an inbound length-delimited frame advertised a payload
/// larger than the codec's `max_frame_length` cap (1 MiB); rejected before
/// allocation blow-up. Additive constant (AC-A6-safe).
pub const CODE_FRAME_TOO_LARGE: i32 = -32006;
/// Story 8.9 (AC1 / G8) — the frame's self-asserted `from.host_id` does not
/// match the TLS-verified peer identity (confused-deputy attempt). Additive
/// constant; `A2AError::PeerIdentityMismatch` is the typed mirror.
pub const CODE_PEER_IDENTITY_MISMATCH: i32 = -32007;
/// Story 8.9 (AC2 / G1) — the consent envelope's `granter` does not match the
/// frame's own `from` address (stolen-envelope replay). Additive constant;
/// `A2AError::ConsentGranterMismatch` is the typed mirror.
pub const CODE_CONSENT_GRANTER_MISMATCH: i32 = -32008;
/// Story 8.8 (AC1 / G7) — a cross-Host frame carries NO well-typed fine-grained
/// `intent_class` (absent, non-canonical, or oversized) and the router is in
/// fail-closed mode, so it is DENIED rather than silently downgraded to the
/// coarse 3-band projection. Distinct from `CODE_INTENT_DENIED` (-32001, which
/// means *classified-but-not-allowlisted*); `A2AError::ConsentUnclassified` /
/// `ConsentUnclassifiedAtPeer` are the typed mirrors. Additive constant
/// (next after 8.9's -32008; AC6 abi-diff Added-only).
pub const CODE_CONSENT_UNCLASSIFIED: i32 = -32009;
/// Story 13.6a (AC2) — the TLS-verified peer does not speak for the team the
/// frame claims as its crossing source. DISTINCT from
/// `CODE_PEER_IDENTITY_MISMATCH` (-32007), which is the *host* axis: the two
/// failures must never collapse into one code, or an audit cannot tell a
/// confused-deputy attempt from a cross-team impersonation attempt.
/// `A2AError::CohortTeamIdentityRefused` is the typed mirror.
pub const CODE_TEAM_IDENTITY_MISMATCH: i32 = -32010;
/// Story 13.6b (AC3 / D-13) — the crossing PAYLOAD's `source_team` is not the
/// team the mesh authenticated on the ENVELOPE. DISTINCT from
/// `CODE_TEAM_IDENTITY_MISMATCH` (-32010), which fires on a LYING envelope:
/// here the envelope is truthful and the payload lies, so a seed-holding
/// emitter's bundle signature verifies correctly and only the envelope/payload
/// weld can refuse it. Collapsing the two would make an impersonation bypass
/// look like a misconfigured roster. `A2AError::CrossingSourceTeamUnbound` is
/// the typed mirror.
pub const CODE_CROSSING_SOURCE_TEAM_UNBOUND: i32 = -32011;
/// Story 13.6b (AC2) — the applier refused an AUTHENTICATED crossing on its
/// own merits: no manifest grant for the ordered pair + intent, a stale consent
/// lease, unreachable consent state, or a failed apply. The `data` object
/// carries `reason` / `from_team` / `to_team` / `intent` so the emitter can tell
/// denial from staleness from unavailability — the three outcomes D-15 measured
/// as indistinguishable because `TransportCause` has never crossed a socket.
/// `A2AError::CrossTeamCrossingRefused` is the typed mirror.
pub const CODE_CROSS_TEAM_CROSSING_REFUSED: i32 = -32012;
pub const CODE_INTERNAL: i32 = -32099;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct A2AJsonRpcRequest {
    pub jsonrpc: String,
    pub method: String,
    pub params: IacFrame,
    pub id: u64,
    /// Sender's Spirit `boot_nonce` at send time. `0` = unspecified
    /// (backward-compat with v0.5-α loopback callers that pre-date this
    /// field — they admit without restart-detection). Cross-Host v0.7+ MUST
    /// populate from `Spirit::boot_nonce()`; receivers compare against
    /// `TofuPin.boot_nonce` and fire `CODE_SPIRIT_RESTART_DETECTED` on
    /// mismatch. Added in Story 6.3 §A1 P6 (Epic 6 retro 2026-05-28).
    #[serde(default)]
    pub boot_nonce: u64,
    /// Sender-selected cohort role for this frame. Cohort gates require an
    /// exact manifest-bound value; legacy bilateral peers leave it absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cohort_acting_role: Option<String>,
    /// Sender's accepted cohort-manifest version at the frame decision point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cohort_manifest_version: Option<u64>,
    /// Story 13.6a — the team this frame speaks for. STAMPED by
    /// `prepare_outbound` from the sender's own V4 manifest declaration (never
    /// from caller-supplied input), and verified at intake against the
    /// TLS-verified peer's declaration. Absent for every pre-V4 deployment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cohort_source_team: Option<String>,
}

/// JSON-RPC 2.0 response. Untagged (field-based) deserialization
/// matches JSON-RPC 2.0 wire format where Ack has `result` and Nack
/// has `error`. Nack is ordered first — if a malformed response
/// contains both fields (protocol violation), the error path wins
/// (defense-in-depth: reject rather than silently accept).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum A2AJsonRpcResponse {
    Nack(NackResponse),
    Ack(AckResponse),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AckResponse {
    pub jsonrpc: String,
    pub result: AckBody,
    pub id: u64,
    /// Versioned durable-record receipt. Present ONLY on the reply to
    /// [`METHOD_J1_ORPHAN`]; absent on every ordinary ACK (and omitted from its
    /// wire form), so an ACK from a peer that predates it can never satisfy an
    /// orphan send.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orphan_receipt: Option<OrphanReceipt>,
}

/// The dedicated reply body of a durably recorded J1 orphan notice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrphanReceipt {
    pub version: u8,
    /// `frame_id` of the notice this receipt answers (request correlation).
    pub notice_frame_id: [u8; 16],
    /// The exact persisted record id.
    pub receipt_id: [u8; 16],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NackResponse {
    pub jsonrpc: String,
    pub error: NackError,
    pub id: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AckBody {
    pub delivered: bool,
    /// Receiver's observed `logical_clock` value post-`recv_advance`.
    pub receiver_logical_clock: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NackError {
    pub code: i32,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

impl A2AJsonRpcRequest {
    pub fn new(method: &str, params: IacFrame, id: u64) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_string(),
            method: method.to_string(),
            params,
            id,
            boot_nonce: 0,
            cohort_acting_role: None,
            cohort_manifest_version: None,
            cohort_source_team: None,
        }
    }

    /// `true` iff the sender supplied an explicit nonzero `boot_nonce`.
    ///
    /// The wire decoder defaults an absent field to `0` (`#[serde(default)]`),
    /// so *missing* and *explicit zero* are indistinguishable by design and get
    /// the same refusal on a cross-host manifest request (revision 3 §2). Only
    /// a nonzero value can reach the receiver-side pending/consent path.
    pub fn carries_nonzero_boot_nonce(&self) -> bool {
        self.boot_nonce != 0
    }

    /// Set the sender's Spirit `boot_nonce`. Cross-Host v0.7+ callers MUST
    /// invoke this with the live nonce so receivers can detect Spirit
    /// restarts (NFR-Rel-6). v0.5-α loopback callers may leave the default
    /// `0` — the receiver treats it as "unspecified" and skips the
    /// restart-detection check.
    pub fn with_boot_nonce(mut self, boot_nonce: u64) -> Self {
        self.boot_nonce = boot_nonce;
        self
    }

    pub fn with_cohort_acting_role(mut self, acting_role: impl Into<String>) -> Self {
        self.cohort_acting_role = Some(acting_role.into());
        self
    }

    pub fn with_cohort_manifest_version(mut self, manifest_version: u64) -> Self {
        self.cohort_manifest_version = Some(manifest_version);
        self
    }

    pub fn with_cohort_source_team(mut self, source_team: impl Into<String>) -> Self {
        self.cohort_source_team = Some(source_team.into());
        self
    }

    /// Story 6.3 §A1 P7 (Epic 6 retro 2026-05-28) — parse a raw byte slice
    /// into an `A2AJsonRpcRequest`, emitting a JSON-RPC-compliant
    /// `CODE_PARSE_ERROR (-32700)` NACK on `serde_json::from_slice` failure.
    ///
    /// Cross-Host v0.7+ TCP transports MUST funnel inbound bytes through
    /// this helper before invoking `handle_intake`; the helper guarantees
    /// that malformed JSON yields a structured NACK (with `id = 0` per
    /// JSON-RPC 2.0 §5.1 since the offending request had no parseable id)
    /// rather than a raw `serde_json::Error` propagating up the stack.
    ///
    /// Loopback v0.5-α deliberately bypasses byte-level framing (the
    /// router routes typed values via `tokio::sync::mpsc`), so this helper
    /// is exercised by unit tests at v0.5 and by the cross-Host TCP
    /// connector at v0.7.
    pub fn try_from_bytes(bytes: &[u8]) -> Result<Self, NackResponse> {
        match serde_json::from_slice::<A2AJsonRpcRequest>(bytes) {
            Ok(req) => Ok(req),
            Err(e) => Err(NackResponse {
                jsonrpc: JSONRPC_VERSION.to_string(),
                error: NackError {
                    code: CODE_PARSE_ERROR,
                    message: format!("JSON parse error: {e}"),
                    data: None,
                },
                // JSON-RPC 2.0 §5.1: id is null when not parseable from
                // request. We use `0` as the typed-zero sentinel since
                // `id: u64`. Transports concerned with strict spec
                // compliance should map this back to JSON `null` on the
                // outbound wire.
                id: 0,
            }),
        }
    }

    /// Validate the framing per JSON-RPC 2.0 + AC3.
    pub fn validate(&self) -> Result<(), NackError> {
        if self.jsonrpc != JSONRPC_VERSION {
            return Err(NackError {
                code: CODE_INVALID_REQUEST,
                message: format!("jsonrpc must be {JSONRPC_VERSION}; got {}", self.jsonrpc),
                data: None,
            });
        }
        if self.method != METHOD_IAC_DELIVER && self.method != METHOD_J1_ORPHAN {
            return Err(NackError {
                code: CODE_METHOD_NOT_FOUND,
                message: format!(
                    "method must be {METHOD_IAC_DELIVER} or {METHOD_J1_ORPHAN}; got {}",
                    self.method
                ),
                data: None,
            });
        }
        Ok(())
    }
}

impl A2AJsonRpcResponse {
    pub fn ack(id: u64, body: AckBody) -> Self {
        A2AJsonRpcResponse::Ack(AckResponse {
            jsonrpc: JSONRPC_VERSION.to_string(),
            result: body,
            id,
            orphan_receipt: None,
        })
    }

    /// The dedicated success reply to a durably recorded J1 orphan notice.
    pub fn orphan_ack(
        id: u64,
        body: AckBody,
        notice_frame_id: [u8; 16],
        receipt_id: [u8; 16],
    ) -> Self {
        A2AJsonRpcResponse::Ack(AckResponse {
            jsonrpc: JSONRPC_VERSION.to_string(),
            result: body,
            id,
            orphan_receipt: Some(OrphanReceipt {
                version: J1_ORPHAN_RECEIPT_VERSION,
                notice_frame_id,
                receipt_id,
            }),
        })
    }

    /// Accept an orphan success ONLY when it answers `request` exactly: the
    /// request is an orphan notice, ids correlate, the ACK is a delivered
    /// v1 receipt for this notice, and the receipt equals the id derived from
    /// the request. Returns the verified receipt id.
    pub fn verify_orphan_receipt(&self, request: &A2AJsonRpcRequest) -> Result<[u8; 16], String> {
        if request.method != METHOD_J1_ORPHAN || !is_j1_orphan_notice(&request.params) {
            return Err("request is not a J1 orphan notice".into());
        }
        let A2AJsonRpcResponse::Ack(ack) = self else {
            return Err("response is not an ACK".into());
        };
        if ack.jsonrpc != JSONRPC_VERSION || ack.id != request.id || !ack.result.delivered {
            return Err("ACK does not correlate with the orphan request".into());
        }
        let receipt = ack
            .orphan_receipt
            .as_ref()
            .ok_or("ACK carries no orphan receipt")?;
        if receipt.version != J1_ORPHAN_RECEIPT_VERSION {
            return Err("unsupported orphan receipt version".into());
        }
        let notice_id = request.params.frame_id;
        let expected = derive_orphan_receipt_id(notice_id)
            .ok_or("notice id is not a derived orphan notice id")?;
        if receipt.notice_frame_id != notice_id || receipt.receipt_id != expected {
            return Err("orphan receipt does not match the request-derived record id".into());
        }
        Ok(expected)
    }

    pub fn nack(id: u64, code: i32, message: impl Into<String>) -> Self {
        A2AJsonRpcResponse::Nack(NackResponse {
            jsonrpc: JSONRPC_VERSION.to_string(),
            error: NackError {
                code,
                message: message.into(),
                data: None,
            },
            id,
        })
    }

    /// Story 8.8 review fix — construct a NACK with structured `data` directly,
    /// avoiding the fragile `if let Nack(ref mut n) = resp` mutation pattern
    /// that silently drops data if `nack()` ever returns a non-Nack variant.
    pub fn nack_with_data(
        id: u64,
        code: i32,
        message: impl Into<String>,
        data: serde_json::Value,
    ) -> Self {
        A2AJsonRpcResponse::Nack(NackResponse {
            jsonrpc: JSONRPC_VERSION.to_string(),
            error: NackError {
                code,
                message: message.into(),
                data: Some(data),
            },
            id,
        })
    }

    pub fn id(&self) -> u64 {
        match self {
            A2AJsonRpcResponse::Ack(a) => a.id,
            A2AJsonRpcResponse::Nack(n) => n.id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maos_domain::frame::{FrameAddress, FramePayload, PosturePreferences, TaskAssignPayload};
    use maos_domain::invariants::i1::IntentClass;
    use maos_domain::invariants::i13::IntentLineage;
    use maos_domain::invariants::i3::FrameOrigin;
    use maos_spirit_abi::identity::{FrameKind, SpiritId};
    use smallvec::smallvec;

    fn make_frame() -> IacFrame {
        IacFrame {
            frame_id: [1u8; 16],
            timestamp_ns: 0,
            logical_clock: 7,
            from: FrameAddress {
                spirit_id: SpiritId::from("a"),
                host_id: None,
                role: None,
            },
            to: smallvec![FrameAddress {
                spirit_id: SpiritId::from("b"),
                host_id: None,
                role: None,
            }],
            kind: FrameKind::TaskAssign,
            intent: IntentClass::Standard,
            payload: FramePayload::TaskAssign(TaskAssignPayload {
                goal: "g".into(),
                scope: vec![],
                success_criteria: "ok".into(),
                posture_preferences: PosturePreferences::default(),
                prior_distillate_ref: None,
            }),
            auto_marker: FrameOrigin::HumanAuthored,
            consent_envelope: None,
            intent_lineage: IntentLineage::default(),
        }
    }

    #[test]
    fn request_round_trip() {
        let frame = make_frame();
        let req = A2AJsonRpcRequest::new(METHOD_IAC_DELIVER, frame, 42);
        req.validate().expect("valid");
        let json = serde_json::to_string(&req).expect("serialize");
        let back: A2AJsonRpcRequest = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back.id, 42);
        assert_eq!(back.method, METHOD_IAC_DELIVER);
        assert_eq!(back.params.logical_clock, 7);
    }

    #[test]
    fn request_validate_rejects_bad_jsonrpc_version() {
        let frame = make_frame();
        let mut req = A2AJsonRpcRequest::new(METHOD_IAC_DELIVER, frame, 1);
        req.jsonrpc = "1.0".into();
        let err = req.validate().expect_err("must reject");
        assert_eq!(err.code, CODE_INVALID_REQUEST);
    }

    #[test]
    fn request_validate_rejects_unknown_method() {
        let frame = make_frame();
        let mut req = A2AJsonRpcRequest::new(METHOD_IAC_DELIVER, frame, 1);
        req.method = "iac.evict".into();
        let err = req.validate().expect_err("must reject");
        assert_eq!(err.code, CODE_METHOD_NOT_FOUND);
    }

    #[test]
    fn ack_response_round_trip() {
        let ack = A2AJsonRpcResponse::ack(
            1,
            AckBody {
                delivered: true,
                receiver_logical_clock: 99,
            },
        );
        let json = serde_json::to_string(&ack).expect("serialize");
        let back: A2AJsonRpcResponse = serde_json::from_str(&json).expect("deserialize");
        match back {
            A2AJsonRpcResponse::Ack(a) => {
                assert_eq!(a.id, 1);
                assert_eq!(a.result.receiver_logical_clock, 99);
            }
            _ => panic!("expected Ack"),
        }
    }

    #[test]
    fn nack_response_round_trip() {
        let nack = A2AJsonRpcResponse::nack(2, CODE_INTENT_DENIED, "intent x denied");
        let json = serde_json::to_string(&nack).expect("serialize");
        let back: A2AJsonRpcResponse = serde_json::from_str(&json).expect("deserialize");
        match back {
            A2AJsonRpcResponse::Nack(n) => {
                assert_eq!(n.error.code, CODE_INTENT_DENIED);
                assert_eq!(n.id, 2);
            }
            _ => panic!("expected Nack"),
        }
    }

    #[test]
    fn parse_error_serializes_minimally() {
        let nack = A2AJsonRpcResponse::nack(0, CODE_PARSE_ERROR, "bad json");
        let json = serde_json::to_string(&nack).expect("serialize");
        assert!(json.contains("-32700"));
    }

    fn notice_frame(intent: &str, frame_id: [u8; 16]) -> IacFrame {
        use maos_domain::frame::{ConsentEnvelope, ConsentRecall, TaskCompletePayload};
        use maos_domain::invariants::i8::A2AIntent;
        use maos_spirit_abi::identity::HostId;
        let address = |spirit: &str, host: &str| FrameAddress {
            spirit_id: SpiritId::from(spirit),
            host_id: Some(HostId(host.to_string())),
            role: None,
        };
        let mut frame = make_frame();
        frame.frame_id = frame_id;
        frame.from = address(J1_ORPHAN_KERNEL_SENDER, "host-b");
        frame.to = smallvec![address("origin", "host-a")];
        frame.kind = FrameKind::TaskComplete;
        frame.payload = FramePayload::TaskComplete(TaskCompletePayload {
            result: J1_ORPHAN_RESULT.to_string(),
        });
        frame.auto_marker = FrameOrigin::Kernel;
        frame.consent_envelope = Some(ConsentEnvelope {
            consent_id: [0u8; 16],
            granter: address(J1_ORPHAN_KERNEL_SENDER, "host-b"),
            timestamp_ns: 0,
            intent_class: Some(A2AIntent::new(intent)),
            valid_until_ns: None,
            recall: ConsentRecall::Full,
        });
        frame
    }

    fn notice_id() -> [u8; 16] {
        let mut id = [3u8; 16];
        id[7] = 0x4A;
        id
    }

    fn receipt_id() -> [u8; 16] {
        let mut id = notice_id();
        id[7] = 0x1A;
        id
    }

    fn body() -> AckBody {
        AckBody {
            delivered: true,
            receiver_logical_clock: 1,
        }
    }

    #[test]
    fn notice_selection_is_scoped_to_the_exact_delegation_intent() {
        assert!(is_j1_orphan_notice(&notice_frame(
            J1_ORPHAN_INTENT,
            notice_id()
        )));
        assert!(!is_j1_orphan_notice(&notice_frame(
            "development-task:destroy-workspace",
            notice_id()
        )));
    }

    #[test]
    fn orphan_receipt_is_accepted_only_when_it_is_the_request_derived_id() {
        let request = A2AJsonRpcRequest::new(
            METHOD_J1_ORPHAN,
            notice_frame(J1_ORPHAN_INTENT, notice_id()),
            9,
        );
        // Positive control.
        let good = A2AJsonRpcResponse::orphan_ack(9, body(), notice_id(), receipt_id());
        assert_eq!(good.verify_orphan_receipt(&request), Ok(receipt_id()));
        let wire = serde_json::to_string(&good).expect("serialize");
        let back: A2AJsonRpcResponse = serde_json::from_str(&wire).expect("deserialize");
        assert_eq!(back.verify_orphan_receipt(&request), Ok(receipt_id()));

        // Missing receipt (generic ACK, as an older peer would send).
        let generic = A2AJsonRpcResponse::ack(9, body());
        assert!(generic.verify_orphan_receipt(&request).is_err());
        // Wrong receipt id, wrong correlation, wrong version, wrong notice id.
        let mut other = receipt_id();
        other[0] ^= 1;
        let wrong = A2AJsonRpcResponse::orphan_ack(9, body(), notice_id(), other);
        assert!(wrong.verify_orphan_receipt(&request).is_err());
        let wrong_id = A2AJsonRpcResponse::orphan_ack(10, body(), notice_id(), receipt_id());
        assert!(wrong_id.verify_orphan_receipt(&request).is_err());
        let wrong_notice = A2AJsonRpcResponse::orphan_ack(9, body(), [0u8; 16], receipt_id());
        assert!(wrong_notice.verify_orphan_receipt(&request).is_err());
        let mut versioned = A2AJsonRpcResponse::orphan_ack(9, body(), notice_id(), receipt_id());
        if let A2AJsonRpcResponse::Ack(a) = &mut versioned {
            a.orphan_receipt.as_mut().expect("receipt").version = 2;
        }
        assert!(versioned.verify_orphan_receipt(&request).is_err());
        // An ordinary request never verifies an orphan receipt.
        let ordinary = A2AJsonRpcRequest::new(METHOD_IAC_DELIVER, make_frame(), 9);
        assert!(good.verify_orphan_receipt(&ordinary).is_err());
    }

    #[test]
    fn receipt_derivation_requires_the_exact_notice_nibble() {
        assert_eq!(derive_orphan_receipt_id(notice_id()), Some(receipt_id()));
        for high in [0x00u8, 0x10, 0x50, 0xC0, 0x60] {
            let mut id = notice_id();
            id[7] = high | 0x0A;
            assert_eq!(derive_orphan_receipt_id(id), None);
        }
    }
}
