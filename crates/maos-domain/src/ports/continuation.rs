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
use std::sync::{Arc, OnceLock};

use alloc::string::String;
use alloc::vec::Vec;
use sha2::{Digest, Sha256};

use crate::invariants::i1::{CapabilityToken, TokenId};

/// The vendor artifact a continuation carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ContinuationKind {
    /// The ordered content blocks of one Anthropic assistant reply: signed and
    /// redacted thinking, text and tool use.
    AnthropicAssistantContent,
}

impl ContinuationKind {
    /// The fixed snake_case name used in evidence.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AnthropicAssistantContent => "anthropic_assistant_content",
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
#[derive(Debug, Clone, PartialEq)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    /// A JSON Schema object.
    pub input_schema: serde_json::Value,
}

/// One tool call the model asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub input: serde_json::Value,
}

/// The host's answer to one [`ToolCall`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolResult {
    pub tool_use_id: String,
    pub content: String,
    pub is_error: bool,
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
        }
    }
}

/// What the exchange did with the continuation, published by the driver.
#[derive(Debug, Clone)]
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

/// The continuation state a host installs beside the prompt of a request, and
/// the slot its driver answers in. Shared by clones.
pub struct ContinuationRequest {
    owner: Option<ContinuationOwner>,
    system: Option<String>,
    tools: Vec<ToolDefinition>,
    resume: Option<Resume>,
    outcome: OnceLock<ContinuationOutcome>,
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

    /// The bytes this context adds to the provider input beside the prompt.
    pub fn input_bytes(&self) -> u64 {
        let tools: usize = self
            .tools
            .iter()
            .map(|tool| {
                tool.name.len() + tool.description.len() + tool.input_schema.to_string().len()
            })
            .sum();
        let held = self.held().map_or(0, |held| held.evidence().len);
        let results: usize = self.results().iter().map(|r| r.content.len()).sum();
        (self.system.as_deref().map_or(0, str::len) + tools + held + results) as u64
    }

    /// The driver's answer, once published.
    pub fn outcome(&self) -> Option<&ContinuationOutcome> {
        self.outcome.get()
    }

    /// Publish the driver's answer. `true` only for the first.
    pub fn publish(&self, outcome: ContinuationOutcome) -> bool {
        self.outcome.set(outcome).is_ok()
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
