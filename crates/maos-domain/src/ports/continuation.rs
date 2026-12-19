//! Host-installed continuation state of one tool turn.
//!
//! A provider reply to a tool-using request carries opaque vendor state
//! (signed thinking, tool-use blocks) that the next request must send back
//! unchanged. That state lives in memory only. It travels beside the prompt in
//! a [`ContinuationRequest`], never inside it, is redacted from every `Debug`
//! rendering and has no serialization, so the prompt the kernel journals, the
//! errors a driver returns and the evidence a replay keeps carry at most its
//! kind, digest and byte length ([`ContinuationEvidence`]).
//!
//! Ownership comes from the host: an [`OwnerAuthority`] derives the owner of a
//! request from its verified capability token, and a caller never names a pid,
//! principal or task itself.

extern crate alloc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use alloc::string::String;
use alloc::vec::Vec;
use sha2::{Digest, Sha256};

use crate::invariants::i1::{CapabilityToken, TokenId};

/// The most content blocks one reply may carry for a tool turn.
pub const MAX_TURN_BLOCKS: usize = 64;
/// The most tool calls one reply may ask for.
pub const MAX_TURN_CALLS: usize = 8;
/// The most bytes of one call's argument, rendered compactly.
pub const MAX_CALL_INPUT_BYTES: usize = 16 * 1024;
/// The most bytes of one tool result.
pub const MAX_RESULT_BYTES: usize = 32 * 1024;
/// The most bytes of all results of one turn together.
pub const MAX_TURN_RESULT_BYTES: usize = MAX_TURN_CALLS * MAX_RESULT_BYTES;

/// The vendor artifact a continuation carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ContinuationKind {
    /// The ordered content blocks of one Anthropic assistant reply: signed and
    /// redacted thinking, text and tool use.
    AnthropicAssistantContent,
    /// The ordered `output` items of one OpenAI Responses reply: reasoning with
    /// its encrypted content when returned, function calls and messages.
    OpenAiOutputItems,
    /// The model `content` of one Gemini reply: its ordered parts with every
    /// thought signature.
    GeminiModelContent,
    /// The assistant `message` of one Kimi Chat Completions reply, with its
    /// reasoning content and tool calls.
    KimiAssistantMessage,
}

impl ContinuationKind {
    /// The fixed snake_case name used in evidence.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AnthropicAssistantContent => "anthropic_assistant_content",
            Self::OpenAiOutputItems => "openai_output_items",
            Self::GeminiModelContent => "gemini_model_content",
            Self::KimiAssistantMessage => "kimi_assistant_message",
        }
    }
}

/// All a journal or replay may keep of an artifact: its kind, SHA-256 digest
/// and byte length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContinuationEvidence {
    pub kind: ContinuationKind,
    pub digest: [u8; 32],
    pub len: usize,
}

impl ContinuationEvidence {
    /// The evidence of `bytes` as a `kind` artifact.
    pub fn of(kind: ContinuationKind, bytes: &[u8]) -> Self {
        Self {
            kind,
            digest: Sha256::digest(bytes).into(),
            len: bytes.len(),
        }
    }

    /// The digest as lowercase hex.
    pub fn digest_hex(&self) -> String {
        hex::encode(self.digest)
    }
}

impl core::fmt::Display for ContinuationEvidence {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "kind={} sha256={} len={}",
            self.kind.as_str(),
            self.digest_hex(),
            self.len
        )
    }
}

/// An unpredictable, process-local identity minted when a driver loads its
/// credential. It is not derived from the credential, so two loads of the same
/// bytes differ and a restart starts a new one.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CredentialGeneration([u8; 16]);

impl CredentialGeneration {
    /// A fresh generation, or `None` when the operating system gives no entropy.
    pub fn mint() -> Option<Self> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).ok()?;
        Some(Self(bytes))
    }

    /// The bytes a driver mixes into a binding. They never leave the process.
    pub fn bound_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

impl core::fmt::Debug for CredentialGeneration {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("CredentialGeneration(..)")
    }
}

/// What the host's authenticated context says about a verified token's work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthenticatedScope {
    pub principal: String,
    pub task: String,
}

/// The authenticated owner of one request's continuation state.
///
/// Only an [`OwnerAuthority`] produces one, from a token the host verified; the
/// request's own pid field plays no part.
#[derive(Clone, PartialEq, Eq)]
pub struct ContinuationOwner {
    principal: String,
    task: String,
    spirit_pid: u32,
    token_id: TokenId,
}

impl ContinuationOwner {
    pub fn principal(&self) -> &str {
        &self.principal
    }

    pub fn task(&self) -> &str {
        &self.task
    }

    /// The pid of the verified token.
    pub fn spirit_pid(&self) -> u32 {
        self.spirit_pid
    }

    /// Whether this owner was derived from `token`.
    pub fn is_bearer_of(&self, token: &CapabilityToken) -> bool {
        self.token_id == token.token_id && self.spirit_pid == token.spirit_pid
    }
}

impl core::fmt::Debug for ContinuationOwner {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ContinuationOwner(..)")
    }
}

type OwnerResolver = dyn Fn(&CapabilityToken) -> Option<AuthenticatedScope> + Send + Sync;

/// The host's way of authenticating a request's owner. The resolver verifies
/// the token itself and answers with the scope the root bound to it, or
/// `None` for a token it cannot verify or that carries no bound scope.
#[derive(Clone)]
pub struct OwnerAuthority(Arc<OwnerResolver>);

impl OwnerAuthority {
    pub fn new(
        resolver: impl Fn(&CapabilityToken) -> Option<AuthenticatedScope> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(resolver))
    }

    /// The owner of work presented with `token`; `None` when unauthenticated
    /// or when the scope names no principal or no task.
    pub fn owner_of(&self, token: &CapabilityToken) -> Option<ContinuationOwner> {
        let scope = (self.0)(token)?;
        if scope.principal.is_empty() || scope.task.is_empty() {
            return None;
        }
        Some(ContinuationOwner {
            principal: scope.principal,
            task: scope.task,
            spirit_pid: token.spirit_pid,
            token_id: token.token_id,
        })
    }
}

impl core::fmt::Debug for OwnerAuthority {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("OwnerAuthority(..)")
    }
}

/// One client tool the model may call.
#[derive(Clone, PartialEq)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    /// A JSON Schema object.
    pub input_schema: serde_json::Value,
}

/// One tool call the model asked for.
#[derive(Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub input: serde_json::Value,
}

/// The host's answer to one [`ToolCall`].
#[derive(Clone, PartialEq, Eq)]
pub struct ToolResult {
    pub tool_use_id: String,
    pub content: String,
    pub is_error: bool,
}

// Tool definitions, calls and results carry system-adjacent, vendor-chosen or
// private text, so no `Debug` rendering shows any of it.
impl core::fmt::Debug for ToolDefinition {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ToolDefinition(..)")
    }
}

impl core::fmt::Debug for ToolCall {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ToolCall(..)")
    }
}

impl core::fmt::Debug for ToolResult {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ToolResult")
            .field("is_error", &self.is_error)
            .finish_non_exhaustive()
    }
}

/// An artifact bound to the exact context that produced it.
///
/// Only the driver that issued it can tell whether a request still matches its
/// binding. Its bytes are readable by the driver alone in effect: `Debug`
/// shows the evidence, and nothing implements `Serialize`.
#[derive(Clone)]
pub struct HeldContinuation {
    kind: ContinuationKind,
    bytes: Vec<u8>,
    evidence: ContinuationEvidence,
    binding: [u8; 32],
    replay_only: bool,
    completion: bool,
}

impl HeldContinuation {
    /// Hold `bytes` under `binding`.
    pub fn new(kind: ContinuationKind, bytes: Vec<u8>, binding: [u8; 32]) -> Self {
        Self {
            kind,
            evidence: ContinuationEvidence::of(kind, &bytes),
            bytes,
            binding,
            replay_only: false,
            completion: false,
        }
    }

    /// The artifact of a final reply: kept beside the answer under `binding`,
    /// never resumable. No driver accepts it as the state of a tool turn.
    pub fn completion(kind: ContinuationKind, bytes: Vec<u8>, binding: [u8; 32]) -> Self {
        Self {
            completion: true,
            ..Self::new(kind, bytes, binding)
        }
    }

    /// A stand-in made from evidence alone, for a replay that never had the
    /// bytes. No live driver accepts it.
    pub fn replay_only(evidence: ContinuationEvidence) -> Self {
        Self {
            kind: evidence.kind,
            bytes: Vec::new(),
            evidence,
            binding: [0u8; 32],
            replay_only: true,
            completion: false,
        }
    }

    pub fn kind(&self) -> ContinuationKind {
        self.kind
    }

    pub fn evidence(&self) -> ContinuationEvidence {
        self.evidence
    }

    pub fn binding(&self) -> &[u8; 32] {
        &self.binding
    }

    pub fn is_replay_only(&self) -> bool {
        self.replay_only
    }

    /// Whether this is the artifact of a final reply, which no driver resumes.
    pub fn is_completion(&self) -> bool {
        self.completion
    }

    /// The artifact bytes, for the issuing driver's wire projection only.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl core::fmt::Debug for HeldContinuation {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "HeldContinuation({})", self.evidence)
    }
}

/// Why a continuation was not used. Fixed names, never request text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ContinuationRefusal {
    /// The held artifact no longer matches the context it was bound to.
    BindingMismatch,
    /// The held artifact has no bytes: it is a replay stand-in.
    ReplayOnly,
    /// The request carries no authenticated owner of its own.
    OwnerMissing,
    /// The driver has no credential generation to bind to.
    GenerationUnavailable,
    /// Tools, blocks or results the driver cannot carry or that are not well formed.
    Malformed,
    /// The results do not answer exactly the tool calls of the held reply.
    ResultMismatch,
    /// The reply asked for another tool round after the results were sent.
    ToolLoop,
    /// The reply stopped at the output cap.
    OutputCapped,
    /// A recording cannot keep a continuation's binding.
    RecordingUnsupported,
    /// The driver does not carry continuations.
    ProviderUnsupported,
    /// The reply named no usable model.
    ReturnedModelMissing,
    /// The reply came from a model other than the one asked for.
    ReturnedModelMismatch,
}

impl ContinuationRefusal {
    /// The fixed snake_case name used in diagnostics.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BindingMismatch => "binding_mismatch",
            Self::ReplayOnly => "replay_only",
            Self::OwnerMissing => "owner_missing",
            Self::GenerationUnavailable => "generation_unavailable",
            Self::Malformed => "malformed",
            Self::ResultMismatch => "result_mismatch",
            Self::ToolLoop => "tool_loop",
            Self::OutputCapped => "output_capped",
            Self::RecordingUnsupported => "recording_unsupported",
            Self::ProviderUnsupported => "provider_unsupported",
            Self::ReturnedModelMissing => "returned_model_missing",
            Self::ReturnedModelMismatch => "returned_model_mismatch",
        }
    }
}

/// What the exchange did with the continuation, published by the driver.
#[derive(Clone)]
#[non_exhaustive]
pub enum ContinuationOutcome {
    /// The reply asks for tools: send `held` back with one result per call.
    ToolUse {
        calls: Vec<ToolCall>,
        held: HeldContinuation,
    },
    /// The reply is the final answer.
    Completed,
    /// The held artifact was discarded and the dependent turn refused.
    Dropped(ContinuationRefusal),
    /// The turn was refused or did not complete; no artifact was involved.
    Refused(ContinuationRefusal),
}

impl core::fmt::Debug for ContinuationOutcome {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ToolUse { calls, held } => f
                .debug_struct("ToolUse")
                .field("calls", &calls.len())
                .field("held", held)
                .finish(),
            Self::Completed => f.write_str("Completed"),
            Self::Dropped(why) => f.debug_tuple("Dropped").field(why).finish(),
            Self::Refused(why) => f.debug_tuple("Refused").field(why).finish(),
        }
    }
}

/// The continuation state a host installs beside the prompt of a request, and
/// the slot its driver answers in. Shared by clones.
pub struct ContinuationRequest {
    owner: Option<ContinuationOwner>,
    system: Option<String>,
    tools: Vec<ToolDefinition>,
    resume: Option<Resume>,
    outcome: OnceLock<ContinuationOutcome>,
    completion: OnceLock<HeldContinuation>,
    claimed: AtomicBool,
}

/// The right to spend this context's one exchange, held by the driver that
/// dispatches it. A claim dropped before the exchange was spent releases the
/// context for another attempt; one [kept](Self::spent) never does.
pub struct ContinuationClaim<'a> {
    request: &'a ContinuationRequest,
    spent: bool,
}

impl ContinuationClaim<'_> {
    /// The exchange was sent and answered: the context stays claimed whatever
    /// happens to the reply.
    pub fn spent(&mut self) {
        self.spent = true;
    }
}

impl Drop for ContinuationClaim<'_> {
    fn drop(&mut self) {
        if !self.spent && self.request.outcome.get().is_none() {
            self.request.claimed.store(false, Ordering::Release);
        }
    }
}

struct Resume {
    held: HeldContinuation,
    results: Vec<ToolResult>,
}

impl ContinuationRequest {
    /// The first request of a tool turn.
    pub fn first_turn(
        owner: Option<ContinuationOwner>,
        system: Option<String>,
        tools: Vec<ToolDefinition>,
    ) -> Self {
        Self {
            owner,
            system,
            tools,
            resume: None,
            outcome: OnceLock::new(),
            completion: OnceLock::new(),
            claimed: AtomicBool::new(false),
        }
    }

    /// The request that sends `held` back with the host's `results`.
    pub fn resumed(
        owner: Option<ContinuationOwner>,
        system: Option<String>,
        tools: Vec<ToolDefinition>,
        held: HeldContinuation,
        results: Vec<ToolResult>,
    ) -> Self {
        Self {
            owner,
            system,
            tools,
            resume: Some(Resume { held, results }),
            outcome: OnceLock::new(),
            completion: OnceLock::new(),
            claimed: AtomicBool::new(false),
        }
    }

    pub fn owner(&self) -> Option<&ContinuationOwner> {
        self.owner.as_ref()
    }

    pub fn system(&self) -> Option<&str> {
        self.system.as_deref()
    }

    pub fn tools(&self) -> &[ToolDefinition] {
        &self.tools
    }

    pub fn held(&self) -> Option<&HeldContinuation> {
        self.resume.as_ref().map(|resume| &resume.held)
    }

    pub fn results(&self) -> &[ToolResult] {
        self.resume.as_ref().map_or(&[], |resume| &resume.results)
    }

    /// The bytes this context adds to the provider input beside the prompt,
    /// counted conservatively: every text the wire carries (system, tools,
    /// results and their ids, the artifact) plus a fixed allowance for the
    /// structure around each tool and result. Saturating, so no stand-in or
    /// oversized text can wrap the sum.
    pub fn input_bytes(&self) -> u64 {
        const STRUCTURE: u64 = 64;
        let len = |text: &str| u64::try_from(text.len()).unwrap_or(u64::MAX);
        let mut total = self.system.as_deref().map_or(0, len);
        for tool in &self.tools {
            total = total
                .saturating_add(len(&tool.name))
                .saturating_add(len(&tool.description))
                .saturating_add(len(&tool.input_schema.to_string()))
                .saturating_add(STRUCTURE);
        }
        if let Some(held) = self.held() {
            total = total.saturating_add(u64::try_from(held.evidence().len).unwrap_or(u64::MAX));
        }
        for result in self.results() {
            total = total
                .saturating_add(len(&result.tool_use_id))
                .saturating_add(len(&result.content))
                .saturating_add(STRUCTURE);
        }
        total
    }

    /// The driver's answer, once published.
    pub fn outcome(&self) -> Option<&ContinuationOutcome> {
        self.outcome.get()
    }

    /// Publish the driver's answer. `true` only for the first.
    pub fn publish(&self, outcome: ContinuationOutcome) -> bool {
        self.outcome.set(outcome).is_ok()
    }

    /// The artifact of a final reply, when the vendor returned state worth
    /// keeping beside the answer. Never resumable.
    pub fn completion(&self) -> Option<&HeldContinuation> {
        self.completion.get()
    }

    /// Publish the artifact of a final reply, before the `Completed` outcome.
    /// `true` only for the first.
    pub fn publish_completion(&self, held: HeldContinuation) -> bool {
        self.completion.set(held).is_ok()
    }

    /// Claim this context's one exchange at the moment it is dispatched: `Some`
    /// for exactly one caller while the context is unanswered and unclaimed.
    /// Only the claimant sends and publishes.
    pub fn claim(&self) -> Option<ContinuationClaim<'_>> {
        if self.outcome.get().is_some() {
            return None;
        }
        self.claimed
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| ContinuationClaim {
                request: self,
                spent: false,
            })
    }
}

impl core::fmt::Debug for ContinuationRequest {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ContinuationRequest")
            .field("owner", &self.owner.is_some())
            .field("tools", &self.tools.len())
            .field("held", &self.held())
            .field("published", &self.outcome.get().is_some())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invariants::i1::TokenId;

    fn token(id: u8, pid: u32) -> CapabilityToken {
        CapabilityToken::new(TokenId([id; 16]), pid, 0, [0; 64])
    }

    #[test]
    fn an_owner_comes_only_from_a_scope_with_a_principal_and_a_task() {
        let authority = OwnerAuthority::new(|token| {
            (token.spirit_pid == 7).then(|| AuthenticatedScope {
                principal: "alice".into(),
                task: if token.token_id.0[0] == 9 {
                    String::new()
                } else {
                    "t1".into()
                },
            })
        });
        let owner = authority.owner_of(&token(1, 7)).expect("authenticated");
        assert_eq!((owner.principal(), owner.task()), ("alice", "t1"));
        assert!(owner.is_bearer_of(&token(1, 7)));
        assert!(!owner.is_bearer_of(&token(2, 7)));
        assert!(!owner.is_bearer_of(&token(1, 8)));
        assert!(
            authority.owner_of(&token(1, 8)).is_none(),
            "unverified token"
        );
        assert!(authority.owner_of(&token(9, 7)).is_none(), "no task");
    }

    #[test]
    fn a_generation_is_unpredictable_and_never_printed() {
        let (a, b) = (
            CredentialGeneration::mint().unwrap(),
            CredentialGeneration::mint().unwrap(),
        );
        assert_ne!(a, b);
        assert_eq!(format!("{a:?}"), "CredentialGeneration(..)");
    }

    #[test]
    fn held_state_and_the_request_show_evidence_never_bytes() {
        let held = HeldContinuation::new(
            ContinuationKind::AnthropicAssistantContent,
            b"SECRET-MARKER-BYTES".to_vec(),
            [7; 32],
        );
        let ctx = ContinuationRequest::resumed(None, None, Vec::new(), held.clone(), Vec::new());
        for shown in [format!("{held:?}"), format!("{ctx:?}")] {
            assert!(!shown.contains("SECRET"), "{shown}");
            assert!(shown.contains(&held.evidence().digest_hex()), "{shown}");
        }
        assert_eq!(held.evidence().len, 19);
        assert!(HeldContinuation::replay_only(held.evidence()).is_replay_only());
        assert!(HeldContinuation::replay_only(held.evidence())
            .bytes()
            .is_empty());
    }

    #[test]
    fn payload_types_never_render_their_text() {
        let marker = "PAYLOAD-MARKER-3c9e";
        let call = ToolCall {
            id: marker.into(),
            name: marker.into(),
            input: serde_json::json!({ "q": marker }),
        };
        let result = ToolResult {
            tool_use_id: marker.into(),
            content: marker.into(),
            is_error: true,
        };
        let definition = ToolDefinition {
            name: marker.into(),
            description: marker.into(),
            input_schema: serde_json::json!({ "description": marker }),
        };
        let held = HeldContinuation::new(
            ContinuationKind::AnthropicAssistantContent,
            marker.as_bytes().to_vec(),
            [1; 32],
        );
        let outcome = ContinuationOutcome::ToolUse {
            calls: alloc::vec![call.clone()],
            held,
        };
        for shown in [
            format!("{call:?}"),
            format!("{result:?}"),
            format!("{definition:?}"),
            format!("{outcome:?}"),
            format!("{:?}", alloc::vec![call]),
        ] {
            assert!(!shown.contains(marker), "{shown}");
        }
        assert!(format!("{outcome:?}").contains("calls: 1"));
    }

    #[test]
    fn input_bytes_never_wraps_and_counts_every_wire_text() {
        let tool = ToolDefinition {
            name: "n".into(),
            description: "d".into(),
            input_schema: serde_json::json!({}),
        };
        let result = ToolResult {
            tool_use_id: "toolu_1".into(),
            content: "abc".into(),
            is_error: false,
        };
        let held = HeldContinuation::new(
            ContinuationKind::AnthropicAssistantContent,
            alloc::vec![0; 10],
            [0; 32],
        );
        let ctx = ContinuationRequest::resumed(
            None,
            Some("sys".into()),
            alloc::vec![tool.clone()],
            held.clone(),
            alloc::vec![result],
        );
        // system 3 + tool (1 + 1 + 2 + 64) + artifact 10 + result (7 + 3 + 64).
        assert_eq!(ctx.input_bytes(), 3 + 68 + 10 + 74);

        let mut evidence = held.evidence();
        evidence.len = usize::MAX;
        let stand_in = ContinuationRequest::resumed(
            None,
            None,
            alloc::vec![tool],
            HeldContinuation::replay_only(evidence),
            alloc::vec![ToolResult {
                tool_use_id: "toolu_1".into(),
                content: "abc".into(),
                is_error: false,
            }],
        );
        assert_eq!(stand_in.input_bytes(), u64::MAX);
    }

    const ALL_KINDS: [ContinuationKind; 4] = [
        ContinuationKind::AnthropicAssistantContent,
        ContinuationKind::OpenAiOutputItems,
        ContinuationKind::GeminiModelContent,
        ContinuationKind::KimiAssistantMessage,
    ];

    /// Every artifact kind has its own fixed name, and evidence names only kind, digest and
    /// length of its bytes, whatever the kind.
    #[test]
    fn every_kind_has_a_fixed_distinct_name_and_shows_evidence_never_bytes() {
        let names: alloc::vec::Vec<&str> = ALL_KINDS.iter().map(|kind| kind.as_str()).collect();
        assert_eq!(
            names,
            [
                "anthropic_assistant_content",
                "openai_output_items",
                "gemini_model_content",
                "kimi_assistant_message",
            ]
        );
        for kind in ALL_KINDS {
            let held = HeldContinuation::new(kind, b"KIND-SECRET-BYTES".to_vec(), [3; 32]);
            let evidence = held.evidence();
            assert_eq!((evidence.kind, evidence.len), (kind, 17));
            let shown = format!("{held:?} {evidence} {evidence:?}");
            assert!(!shown.contains("SECRET"), "{kind:?}: {shown}");
            assert!(shown.contains(kind.as_str()) || shown.contains(&format!("{kind:?}")));
            // The same bytes under another kind are different evidence.
            for other in ALL_KINDS.into_iter().filter(|other| *other != kind) {
                assert_ne!(
                    evidence,
                    ContinuationEvidence::of(other, b"KIND-SECRET-BYTES"),
                    "{kind:?} / {other:?}"
                );
            }
            // A stand-in keeps the kind and holds no bytes.
            let stand_in = HeldContinuation::replay_only(evidence);
            assert_eq!(stand_in.kind(), kind);
            assert!(stand_in.is_replay_only() && stand_in.bytes().is_empty());
        }
    }

    #[test]
    fn one_claim_wins_and_an_unspent_claim_is_released() {
        let ctx = ContinuationRequest::first_turn(None, None, Vec::new());
        let first = ctx.claim().expect("first claim");
        assert!(ctx.claim().is_none(), "a second claim while one is held");
        drop(first);
        let mut again = ctx.claim().expect("an unspent claim is released");
        again.spent();
        drop(again);
        assert!(ctx.claim().is_none(), "a spent exchange is never reclaimed");

        let answered = ContinuationRequest::first_turn(None, None, Vec::new());
        assert!(answered.publish(ContinuationOutcome::Completed));
        assert!(answered.claim().is_none(), "an answered context");
    }

    #[test]
    fn a_completion_artifact_is_published_once_and_never_resumable_evidence() {
        let ctx = ContinuationRequest::first_turn(None, None, Vec::new());
        let held = HeldContinuation::completion(
            ContinuationKind::GeminiModelContent,
            b"COMPLETION-SECRET".to_vec(),
            [5; 32],
        );
        assert!(held.is_completion() && !held.is_replay_only());
        assert!(
            !HeldContinuation::new(ContinuationKind::GeminiModelContent, Vec::new(), [0; 32])
                .is_completion()
        );
        assert!(!format!("{held:?}").contains("SECRET"));
        assert!(ctx.completion().is_none());
        assert!(ctx.publish_completion(held.clone()));
        assert!(!ctx.publish_completion(held));
        assert_eq!(ctx.completion().map(|h| h.evidence().len), Some(17));
    }

    #[test]
    fn the_first_published_outcome_stands() {
        let ctx = ContinuationRequest::first_turn(None, None, Vec::new());
        assert!(ctx.publish(ContinuationOutcome::Completed));
        assert!(!ctx.publish(ContinuationOutcome::Refused(ContinuationRefusal::Malformed)));
        assert!(matches!(
            ctx.outcome(),
            Some(ContinuationOutcome::Completed)
        ));
    }
}
