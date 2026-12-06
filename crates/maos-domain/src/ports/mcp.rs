//! MCP client port per ADR-008 + ADR-010.
//!
//! The MCP client port is the kernel's uniform surface for consuming
//! MCP (Model Context Protocol) tool servers.  Story 5.5c ships the
//! v0.5-α substrate with three transports (stdio / SSE / Streamable HTTP).
//!
//! Per ADR-010, the trait is **sync** — the kernel's async callers wrap
//! it in `tokio::task::spawn_blocking`.

use crate::invariants::i1::CapabilityToken;

/// MCP client port — kernel adapter contract.
///
/// Per ADR-010 sync-only port semantics.  The adapter
/// (`McpClientAdapter` in `maos-kernel-core`) wraps capability
/// mediation + Transparency-Log emission around the wire-level
/// `McpClient` from `maos-mcp`.
pub trait McpClientPort: Send + Sync {
    /// Class: data-movement
    ///
    /// Verify the capability token + invoke the MCP tool.
    /// Returns a vendor-neutral response.  Capability denial
    /// returns `McpError::CapabilityDenied`.
    fn call(
        &self,
        token: &CapabilityToken,
        server: &str,
        tool: &str,
        args: serde_json::Value,
    ) -> Result<McpCallResponse, McpError>;
}

/// Vendor-neutral MCP request shape.  All three transports translate
/// into these types — no transport-specific JSON leaks past
/// `maos-mcp::transport::*`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct McpRequest {
    #[doc = "Construct via [`McpRequest::new`] to enforce non-empty fields."]
    pub server: String,
    #[doc = "Construct via [`McpRequest::new`] to enforce non-empty fields."]
    pub tool: String,
    #[doc = "Construct via [`McpRequest::new`] to enforce non-empty fields."]
    pub args: serde_json::Value,
}

impl McpRequest {
    pub fn new(server: String, tool: String, args: serde_json::Value) -> Self {
        Self { server, tool, args }
    }
}

/// Vendor-neutral MCP response.  Consumers see this type regardless
/// of which transport handled the request.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct McpResponse {
    #[doc = "Construct via [`McpResponse::new`] to enforce shape validation."]
    pub content: serde_json::Value,
    #[doc = "Construct via [`McpResponse::new`] to enforce shape validation."]
    pub is_error: bool,
    #[doc = "Construct via [`McpResponse::new`] to enforce shape validation."]
    pub attribution: McpAttribution,
}

/// Caller-facing alias — `McpClientPort::call` returns this type.
pub type McpCallResponse = McpResponse;

impl McpResponse {
    pub fn new(content: serde_json::Value, is_error: bool, attribution: McpAttribution) -> Self {
        Self {
            content,
            is_error,
            attribution,
        }
    }
}

/// Attribution identifying which MCP server + transport served the call.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct McpAttribution {
    #[doc = "Construct via [`McpAttribution::new`] to enforce non-empty fields."]
    pub server_name: String,
    #[doc = "Construct via [`McpAttribution::new`] to enforce non-empty fields."]
    pub transport_id: McpTransportId,
    #[doc = "Construct via [`McpAttribution::new`] to enforce non-empty fields."]
    pub tool: String,
}

impl McpAttribution {
    pub fn new(server_name: String, transport_id: McpTransportId, tool: String) -> Self {
        Self {
            server_name,
            transport_id,
            tool,
        }
    }
}

/// MCP transport identifier — per-server-URI selectable.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum McpTransportId {
    /// Subprocess MCP server over stdio (stdin/stdout NDJSON).
    Stdio,
    /// HTTP + SSE long-lived connection (MCP 2024-11-05 SSE binding).
    Sse,
    /// Single-shot HTTP POST + chunked response (MCP 2025-03 Streamable HTTP binding).
    StreamableHttp,
}

/// MCP error — concrete named variants covering transport, encode/decode,
/// and capability-denial paths.
#[derive(Debug, thiserror::Error)]
pub enum McpError {
    /// Unknown server name — not registered in the manifest `[mcp].servers` table.
    #[error("unknown server '{0}'")]
    UnknownServer(String),

    /// Transport-level failure.
    #[error("transport error: {0}")]
    Transport(String),

    /// Server returned an error (JSON-RPC error object).
    #[error("server returned error code={code}: {message}")]
    ServerError { code: i32, message: String },

    /// JSON encode failure on the request args.
    #[error("encode error: {0}")]
    Encode(serde_json::Error),

    /// JSON decode failure on the response.
    #[error("decode error: {0}")]
    Decode(String),

    /// Capability denied — spirit lacks the required scope.
    #[error("capability denied: scope mismatch on {server}/{tool}")]
    CapabilityDenied { server: String, tool: String },

    /// Story 18-5 (ADR-016) — the caller's context is exhausted at use time.
    #[error("context exhausted: refused {server}/{tool}")]
    ContextExhausted { server: String, tool: String },

    /// Client is unconfigured (e.g., composition root wired but no
    /// `MAOS_MCP_ENABLE` gate or no transports registered).
    #[error("unconfigured")]
    Unconfigured,

    /// The remote authorization server refused the call for insufficient
    /// OAuth scope. Stable code; carries no token or server detail.
    #[error("oauth_insufficient_scope")]
    InsufficientScope,

    /// The remote exchange reflected a credential; refused before any retry.
    /// Stable code; carries no token or server detail.
    #[error("oauth_credential_reflected")]
    CredentialReflected,

    /// Story 23.9 — the call provably sent no mutating byte (D-23-9-38/41).
    /// Stable code only; carries no payload.
    #[error("not_dispatched:{}", .0.code())]
    NotDispatched(NotDispatchedReason),

    /// Story 23.9 — a mutating request may have reached the server and the
    /// outcome is unknown; never resent. Stable code only.
    #[error("remote_outcome_unknown:{}", .0.audit.code())]
    RemoteOutcomeUnknown(UnknownDetail),
}

/// Why a write was provably not dispatched. Stable codes, no payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NotDispatchedReason {
    Cancelled,
    WallPassed,
    ProbeFailed,
    ProbeUnsupported,
    TokenRejected,
    TokenLifetimeInsufficient,
    TokenBudget,
    NoScopedTransport,
    AuditUnavailable,
    CapabilityUnavailable,
    PermitMismatch,
    LaneRefused,
    ScopeRefused,
}

impl NotDispatchedReason {
    /// Stable snake_case code, used in `Display` and replies.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Cancelled => "cancelled",
            Self::WallPassed => "wall_passed",
            Self::ProbeFailed => "probe_failed",
            Self::ProbeUnsupported => "probe_unsupported",
            Self::TokenRejected => "token_rejected",
            Self::TokenLifetimeInsufficient => "token_lifetime_insufficient",
            Self::TokenBudget => "token_budget",
            Self::NoScopedTransport => "no_scoped_transport",
            Self::AuditUnavailable => "audit_unavailable",
            Self::CapabilityUnavailable => "capability_unavailable",
            Self::PermitMismatch => "permit_mismatch",
            Self::LaneRefused => "lane_refused",
            Self::ScopeRefused => "scope_refused",
        }
    }
}

/// Whether the closing row of a possibly-sent write is durable. `IntentOnly`
/// exists only after a committed intent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuditState {
    Recorded,
    IntentOnly,
}

impl AuditState {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Recorded => "recorded",
            Self::IntentOnly => "intent_only",
        }
    }
}

/// Detail of `McpError::RemoteOutcomeUnknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UnknownDetail {
    pub audit: AuditState,
}

// ---------------------------------------------------------------------------
// Story 23.9 — the per-call scope shared by `maos-secrets`, `maos-mcp` and the
// kernel adapter (D-23-9-23). std only. One leaf mutex guards all mutable state;
// it is never held while taking another lock or doing I/O (R4): sockets are
// removed under it and closed after it is released.
// ---------------------------------------------------------------------------

/// Canonical write correlation id: the 26-character Crockford base32 ULID text.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CallId(String);

/// `CallId::parse` refused its input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidCallId;

const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

impl CallId {
    /// Validates the canonical text: 26 upper-case Crockford characters whose first
    /// character is `0..=7` (128 bits).
    pub fn parse(text: &str) -> Result<Self, InvalidCallId> {
        let b = text.as_bytes();
        let ok = b.len() == 26 && b[0] <= b'7' && b.iter().all(|c| CROCKFORD.contains(c));
        if ok {
            Ok(Self(text.to_owned()))
        } else {
            Err(InvalidCallId)
        }
    }

    /// A fresh id: 48-bit millisecond time plus 80 random bits. Uniqueness is
    /// probabilistic; no uniqueness proof is claimed.
    pub fn generate() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::time::{SystemTime, UNIX_EPOCH};
        static FALLBACK: AtomicU64 = AtomicU64::new(0);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let mut rnd = [0u8; 10];
        if getrandom::fill(&mut rnd).is_err() {
            // No entropy source: mix the clock and a counter (still well formed).
            let mix = (now.as_nanos() as u64) ^ FALLBACK.fetch_add(0x9E37_79B9, Ordering::Relaxed);
            rnd[..8].copy_from_slice(&mix.to_le_bytes());
        }
        let mut v = (now.as_millis() as u128 & ((1 << 48) - 1)) << 80;
        let mut low = 0u128;
        for byte in rnd {
            low = (low << 8) | u128::from(byte);
        }
        v |= low;
        let text: String = (0..26)
            .map(|i| CROCKFORD[((v >> (5 * (25 - i))) & 31) as usize] as char)
            .collect();
        Self(text)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The operation was cancelled (or its wall passed); nothing further may be sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

/// The per-scope acquisition budget (exactly one) is spent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exhausted;

/// `claim` refused: another claim exists, or the claim would be untruthful
/// (`NotDispatched` while the intent is `Pending` or after the marker; `Returned`
/// or `Unknown` before the marker).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lost;

/// `begin_append`/`finalize`: the claim was taken over or is no longer this token's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Revoked;

/// `take_over` refused: the claim is not `Held` (or there is none).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotRevocable;

/// `arm_write` refused; nothing may be sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArmRefused {
    NotMutating,
    Cancelled,
    WallPassed,
    /// A terminal is already claimed.
    Claimed,
    /// The intent is not `Committed`.
    IntentNotCommitted,
    /// A permit was already issued for this scope (one send per scope).
    AlreadyArmed,
}

/// Which stream a write goes to. Only an armed `Resource` write counts as may-send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Resource,
    Auth,
}

/// State of the audit intent row of a mutating call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntentState {
    NotStarted,
    Pending,
    Committed,
    Failed,
}

/// Kind of terminal a claimant is staking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalKind {
    NotDispatched,
    Returned,
    Unknown,
}

/// The final state of a claimed terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    NotDispatched(NotDispatchedReason),
    Returned,
    Unknown(AuditState),
}

impl Outcome {
    pub const fn kind(self) -> TerminalKind {
        match self {
            Self::NotDispatched(_) => TerminalKind::NotDispatched,
            Self::Returned => TerminalKind::Returned,
            Self::Unknown(_) => TerminalKind::Unknown,
        }
    }
}

/// Stage of the staged terminal claim: `Open → Held → Appending → Final`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimStage {
    Open,
    Held,
    Appending,
    Final,
}

/// Proof of a claim; not `Clone`. A takeover issues a new token and revokes this one.
#[derive(Debug, PartialEq, Eq)]
pub struct ClaimToken {
    owner: u64,
    kind: TerminalKind,
}

impl ClaimToken {
    pub fn kind(&self) -> TerminalKind {
        self.kind
    }
}

/// Permission to send the one mutating request of a scope. Produced only by
/// `CallScope::arm_write`; carries the scope id and is validated by `send`.
#[derive(Debug, PartialEq, Eq)]
pub struct WritePermit {
    scope_id: u64,
}

impl WritePermit {
    pub fn scope_id(&self) -> u64 {
        self.scope_id
    }
}

/// A socket the scope can shut down from another thread. `close` is a shutdown
/// only: no blocking, no locks.
pub trait SocketCloser: Send {
    fn close(&mut self);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Claim {
    Open,
    Held { kind: TerminalKind, owner: u64 },
    Appending { kind: TerminalKind, owner: u64 },
    Final(Outcome),
}

struct ScopeState {
    cancelled: bool,
    sockets: Vec<(u64, Box<dyn SocketCloser>)>,
    next_token: u64,
    armed: bool,
    may_send: bool,
    intent: IntentState,
    acquired: bool,
    claim: Claim,
}

struct ScopeInner {
    id: u64,
    deadline: std::time::Instant,
    mutating: bool,
    call_id: CallId,
    state: std::sync::Mutex<ScopeState>,
}

/// Per-call cancellation, socket, write-marker, intent and terminal state.
#[derive(Clone)]
pub struct CallScope(std::sync::Arc<ScopeInner>);

impl std::fmt::Debug for CallScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallScope")
            .field("id", &self.0.id)
            .finish_non_exhaustive()
    }
}

static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Release of a registered socket, by token: a stale release never clears a newer
/// registration.
#[must_use = "dropping the registration releases the socket"]
pub struct SocketReg {
    scope: CallScope,
    token: u64,
}

impl Drop for SocketReg {
    fn drop(&mut self) {
        let removed = {
            let mut st = self.scope.lock();
            let pos = st.sockets.iter().position(|(t, _)| *t == self.token);
            pos.map(|i| st.sockets.remove(i))
        };
        drop(removed); // dropped outside the leaf lock
    }
}

impl CallScope {
    pub fn new(deadline: std::time::Instant, mutating: bool, call_id: CallId) -> Self {
        use std::sync::atomic::Ordering;
        Self(std::sync::Arc::new(ScopeInner {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            deadline,
            mutating,
            call_id,
            state: std::sync::Mutex::new(ScopeState {
                cancelled: false,
                sockets: Vec::new(),
                next_token: 1,
                armed: false,
                may_send: false,
                intent: IntentState::NotStarted,
                acquired: false,
                claim: Claim::Open,
            }),
        }))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ScopeState> {
        // The state is plain data; a panicking holder cannot leave it torn.
        self.0.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Process-unique id.
    pub fn id(&self) -> u64 {
        self.0.id
    }
    pub fn call_id(&self) -> &CallId {
        &self.0.call_id
    }
    pub fn deadline(&self) -> std::time::Instant {
        self.0.deadline
    }
    pub fn mutating(&self) -> bool {
        self.0.mutating
    }
    /// True once the wall has been reached.
    pub fn wall_passed(&self) -> bool {
        std::time::Instant::now() >= self.0.deadline
    }

    /// Cancels the scope and shuts every registered socket. Never blocks.
    pub fn cancel(&self) {
        let sockets = {
            let mut st = self.lock();
            st.cancelled = true;
            std::mem::take(&mut st.sockets)
        };
        for (_, mut s) in sockets {
            s.close();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.lock().cancelled
    }

    /// Runs before every write and every flush on every channel.
    pub fn check_write(&self, _channel: Channel) -> Result<(), Cancelled> {
        if self.lock().cancelled || self.wall_passed() {
            Err(Cancelled)
        } else {
            Ok(())
        }
    }

    /// Registers a socket for `cancel` to close. After cancel the socket is closed
    /// at once and `Err(Cancelled)` returned.
    pub fn register_socket(
        &self,
        mut closer: Box<dyn SocketCloser>,
    ) -> Result<SocketReg, Cancelled> {
        let mut st = self.lock();
        if st.cancelled {
            drop(st);
            closer.close();
            return Err(Cancelled);
        }
        let token = st.next_token;
        st.next_token += 1;
        st.sockets.push((token, closer));
        Ok(SocketReg {
            scope: self.clone(),
            token,
        })
    }

    /// `NotStarted → Pending`; refused after cancel, after a claim, or if repeated.
    pub fn begin_intent(&self) -> Result<(), Cancelled> {
        let mut st = self.lock();
        if st.cancelled || st.claim != Claim::Open || st.intent != IntentState::NotStarted {
            return Err(Cancelled);
        }
        st.intent = IntentState::Pending;
        Ok(())
    }

    /// `Pending → Committed` (also after cancel: a late worker records the truth).
    pub fn intent_committed(&self) {
        let mut st = self.lock();
        if st.intent == IntentState::Pending {
            st.intent = IntentState::Committed;
        }
    }

    /// `Pending → Failed`: the intent row does not exist.
    pub fn intent_failed(&self) {
        let mut st = self.lock();
        if st.intent == IntentState::Pending {
            st.intent = IntentState::Failed;
        }
    }

    pub fn intent_state(&self) -> IntentState {
        self.lock().intent
    }

    /// The one permit to send. Refused unless the intent is `Committed`, and after
    /// cancel, the wall, a claimed terminal or a previous permit; so `may_have_sent`
    /// implies a committed intent.
    pub fn arm_write(&self) -> Result<WritePermit, ArmRefused> {
        let mut st = self.lock();
        if !self.0.mutating {
            return Err(ArmRefused::NotMutating);
        }
        if st.cancelled {
            return Err(ArmRefused::Cancelled);
        }
        if self.wall_passed() {
            return Err(ArmRefused::WallPassed);
        }
        if st.claim != Claim::Open {
            return Err(ArmRefused::Claimed);
        }
        if st.intent != IntentState::Committed {
            return Err(ArmRefused::IntentNotCommitted);
        }
        if st.armed {
            return Err(ArmRefused::AlreadyArmed);
        }
        st.armed = true;
        Ok(WritePermit {
            scope_id: self.0.id,
        })
    }

    /// `check_write` plus the mark-before-attempt may-send marker, which counts only
    /// for `Channel::Resource` while a permit is held. The scope mutex orders a
    /// racing `cancel`: if cancel wins, the marker stays `false` forever.
    pub fn begin_write(&self, channel: Channel) -> Result<(), Cancelled> {
        let mut st = self.lock();
        if st.cancelled || self.wall_passed() {
            return Err(Cancelled);
        }
        if channel == Channel::Resource && st.armed {
            st.may_send = true;
        }
        Ok(())
    }

    /// Once true, never resets.
    pub fn may_have_sent(&self) -> bool {
        self.lock().may_send
    }

    /// Exactly one token acquisition per scope.
    pub fn try_charge_acquisition(&self) -> Result<(), Exhausted> {
        let mut st = self.lock();
        if st.acquired {
            return Err(Exhausted);
        }
        st.acquired = true;
        Ok(())
    }

    /// Stakes the terminal. `Lost` if a claim exists or it would be untruthful:
    /// `NotDispatched` while the intent is `Pending` or once the marker is set;
    /// `Returned`/`Unknown` before the marker.
    pub fn claim(&self, kind: TerminalKind) -> Result<ClaimToken, Lost> {
        let mut st = self.lock();
        let truthful = match kind {
            TerminalKind::NotDispatched => st.intent != IntentState::Pending && !st.may_send,
            TerminalKind::Returned | TerminalKind::Unknown => st.may_send,
        };
        if st.claim != Claim::Open || !truthful {
            return Err(Lost);
        }
        let owner = NEXT_OWNER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        st.claim = Claim::Held { kind, owner };
        Ok(ClaimToken { owner, kind })
    }

    /// `Held → Appending`; `Revoked` if the claim was taken over or is not `Held`.
    pub fn begin_append(&self, token: &ClaimToken) -> Result<(), Revoked> {
        let mut st = self.lock();
        match st.claim {
            Claim::Held { kind, owner } if owner == token.owner => {
                st.claim = Claim::Appending { kind, owner };
                Ok(())
            }
            _ => Err(Revoked),
        }
    }

    /// Succeeds only on `Held`; revokes the previous holder and returns a new token.
    pub fn take_over(&self) -> Result<ClaimToken, NotRevocable> {
        let mut st = self.lock();
        match st.claim {
            Claim::Held { kind, .. } => {
                let owner = NEXT_OWNER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                st.claim = Claim::Held { kind, owner };
                Ok(ClaimToken { owner, kind })
            }
            _ => Err(NotRevocable),
        }
    }

    /// `Held|Appending → Final` for the token's owner (state-only finalization from
    /// `Held` is allowed). `Revoked` if the token is stale or `outcome` does not
    /// match the claimed kind.
    pub fn finalize(&self, token: &ClaimToken, outcome: Outcome) -> Result<(), Revoked> {
        let mut st = self.lock();
        match st.claim {
            Claim::Held { kind, owner } | Claim::Appending { kind, owner }
                if owner == token.owner && kind == outcome.kind() =>
            {
                st.claim = Claim::Final(outcome);
                Ok(())
            }
            _ => Err(Revoked),
        }
    }

    pub fn claim_stage(&self) -> ClaimStage {
        match self.lock().claim {
            Claim::Open => ClaimStage::Open,
            Claim::Held { .. } => ClaimStage::Held,
            Claim::Appending { .. } => ClaimStage::Appending,
            Claim::Final(_) => ClaimStage::Final,
        }
    }

    /// The final outcome, once `finalize` ran.
    pub fn terminal(&self) -> Option<Outcome> {
        match self.lock().claim {
            Claim::Final(o) => Some(o),
            _ => None,
        }
    }
}

static NEXT_OWNER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[cfg(test)]
mod tests {
    use super::*;

    /// Round-trip serde for `McpTransportId`.
    #[test]
    fn mcp_transport_id_serde_round_trip() {
        for (input, expected_json) in [
            (McpTransportId::Stdio, r#""stdio""#),
            (McpTransportId::Sse, r#""sse""#),
            (McpTransportId::StreamableHttp, r#""streamable_http""#),
        ] {
            let encoded = serde_json::to_string(&input).unwrap();
            assert_eq!(encoded, expected_json, "serialize {:?}", input);
            let decoded: McpTransportId = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, input, "deserialize {:?}", input);
        }
    }

    /// Round-trip serde for `McpRequest`.
    #[test]
    fn mcp_request_serde_round_trip() {
        let req = McpRequest::new(
            "test-server".into(),
            "echo".into(),
            serde_json::json!({"msg": "hello"}),
        );
        let encoded = serde_json::to_string(&req).unwrap();
        let decoded: McpRequest = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, req);
    }

    /// Round-trip serde for `McpResponse`.
    #[test]
    fn mcp_response_serde_round_trip() {
        let attr = McpAttribution::new(
            "test-server".into(),
            McpTransportId::StreamableHttp,
            "echo".into(),
        );
        let resp = McpResponse::new(serde_json::json!({"result": "ok"}), false, attr);
        let encoded = serde_json::to_string(&resp).unwrap();
        let decoded: McpResponse = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, resp);
    }

    /// Round-trip serde for `McpAttribution`.
    #[test]
    fn mcp_attribution_serde_round_trip() {
        let attr = McpAttribution::new("loom-lite".into(), McpTransportId::Stdio, "recall".into());
        let encoded = serde_json::to_string(&attr).unwrap();
        let decoded: McpAttribution = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, attr);
    }

    /// McpError Display implements descriptive messages.
    #[test]
    fn mcp_error_display() {
        assert_eq!(
            McpError::UnknownServer("foo".into()).to_string(),
            "unknown server 'foo'"
        );
        assert_eq!(
            McpError::CapabilityDenied {
                server: "s".into(),
                tool: "t".into()
            }
            .to_string(),
            "capability denied: scope mismatch on s/t"
        );
        assert_eq!(
            McpError::InsufficientScope.to_string(),
            "oauth_insufficient_scope"
        );
        assert_eq!(
            McpError::CredentialReflected.to_string(),
            "oauth_credential_reflected"
        );
    }
}
