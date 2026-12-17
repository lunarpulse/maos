//! Inference Port trait per ADR-005 + ADR-010.
//!
//! The Inference Port is the kernel's uniform surface for LLM inference.
//! v0.1-β implements `complete` only with the Anthropic, OpenAI, and Ollama drivers
//! (Story 5.5b). Streaming (`stream`) and embeddings (`embed`) are deferred to a
//! v0.5+ follow-up story; see open-items-carried-forward-to-implementation.md.
//!
//! Per ADR-010, the trait is **sync** — the kernel's async callers wrap it
//! in `tokio::task::spawn_blocking` (consistent with `IoSubsystemPort`).

extern crate alloc;
use std::sync::{Arc, OnceLock};

use alloc::string::String;
use alloc::vec::Vec;

use crate::invariants::i1::CapabilityToken;

/// Inference Port — uniform LLM inference surface.
///
/// Adapters in `maos-kernel-core::inference::InferencePortAdapter`.
pub trait InferencePort {
    /// Class: data-movement
    ///
    /// Perform a single completion inference call.
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError>;
}

/// Request payload for a completion inference call.
#[derive(Clone)]
#[non_exhaustive]
pub struct InferenceRequest {
    /// Spirit process ID making the request.
    pub spirit_pid: u32,
    /// Capability token presented by the Spirit.
    pub capability_token: CapabilityToken,
    /// The prompt text.
    pub prompt: String,
    /// Inference options (temperature, max_tokens, model override).
    pub options: InferenceOptions,
    /// v0.5-α dispatch key; None → composition-root default.
    #[doc = "Construct via [`InferenceRequest::new`] to ensure all fields are populated."]
    pub provider_id: Option<String>,
    /// v0.5-α fallback chain; empty = no fallback.
    #[doc = "Construct via [`InferenceRequest::new`] to ensure all fields are populated."]
    pub fallback_provider_ids: Vec<String>,
    /// Host-installed slot capturing the one requested/returned model pair of
    /// this exchange. Shared by clones; excluded from equality and `Debug`.
    model_observation: Option<Arc<OnceLock<ModelObservation>>>,
}

impl PartialEq for InferenceRequest {
    fn eq(&self, other: &Self) -> bool {
        self.spirit_pid == other.spirit_pid
            && self.capability_token == other.capability_token
            && self.prompt == other.prompt
            && self.options == other.options
            && self.provider_id == other.provider_id
            && self.fallback_provider_ids == other.fallback_provider_ids
    }
}

impl core::fmt::Debug for InferenceRequest {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("InferenceRequest")
            .field("spirit_pid", &self.spirit_pid)
            .field("capability_token", &self.capability_token)
            .field("prompt", &self.prompt)
            .field("options", &self.options)
            .field("provider_id", &self.provider_id)
            .field("fallback_provider_ids", &self.fallback_provider_ids)
            .field("model_observation", &self.model_observation.is_some())
            .finish()
    }
}

/// The model a provider exchange was asked for and the model its reply named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelObservation {
    /// Provider that served the exchange.
    pub provider_id: String,
    /// Model the request pinned (explicit or driver default).
    pub requested_model: String,
    /// Model the reply named; `None` when absent or unusable.
    pub returned_model: Option<String>,
    /// Exact token usage the reply reported, journaled even when the host
    /// later suppresses the reply.
    pub usage: TokenUsage,
}

impl ModelObservation {
    /// Whether the reply named exactly the requested model.
    pub fn matches(&self) -> bool {
        self.returned_model.as_deref() == Some(self.requested_model.as_str())
    }
}

impl InferenceRequest {
    pub fn new(
        spirit_pid: u32,
        capability_token: CapabilityToken,
        prompt: String,
        options: InferenceOptions,
        provider_id: Option<String>,
        fallback_provider_ids: Vec<String>,
    ) -> Self {
        Self {
            spirit_pid,
            capability_token,
            prompt,
            options,
            provider_id,
            fallback_provider_ids,
            model_observation: None,
        }
    }

    /// Install `slot` as this request's capture, replacing any previous one.
    /// Clones made afterwards share it.
    #[must_use]
    pub fn with_model_observation(mut self, slot: Arc<OnceLock<ModelObservation>>) -> Self {
        self.model_observation = Some(slot);
        self
    }

    /// The captured pair, if a slot is installed and filled.
    pub fn model_observation(&self) -> Option<&ModelObservation> {
        self.model_observation.as_deref().and_then(OnceLock::get)
    }

    /// Whether a slot is installed and still empty (a publish would succeed).
    pub fn captures_model_observation(&self) -> bool {
        self.model_observation
            .as_deref()
            .is_some_and(|slot| slot.get().is_none())
    }

    /// Capture `observation` in the installed slot. `true` only when this call
    /// filled it; `false` when no slot is installed or it is already filled.
    pub fn publish_model_observation(&self, observation: ModelObservation) -> bool {
        self.model_observation
            .as_deref()
            .is_some_and(|slot| slot.set(observation).is_ok())
    }
}

/// How much thinking the caller wants from a reasoning model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReasoningIntent {
    /// No preference: the provider or profile default applies.
    #[default]
    ProviderDefault,
    /// No thinking, where the model allows it.
    Off,
    /// A small thinking budget.
    Low,
    /// A moderate thinking budget.
    Medium,
    /// A large thinking budget.
    High,
}

/// How deterministic the caller wants the reply to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Determinism {
    /// No preference.
    #[default]
    Unspecified,
    /// Greedy decoding where the model allows it; otherwise degraded and
    /// recorded in [`Applied`], never silent.
    PreferGreedy,
}

/// Options controlling inference behavior.
#[derive(Debug, Clone, PartialEq)]
pub struct InferenceOptions {
    /// Maximum tokens to generate.
    pub max_tokens: u32,
    /// Sampling temperature (0.0 = deterministic, 1.0 = max creativity).
    pub temperature: Option<f32>,
    /// Model ID override. If `None`, the provider's default model is used.
    pub model_id: Option<String>,
    /// Requested amount of thinking.
    pub reasoning: ReasoningIntent,
    /// Requested determinism.
    pub determinism: Determinism,
}

impl Default for InferenceOptions {
    fn default() -> Self {
        Self {
            max_tokens: 1024,
            temperature: None,
            model_id: None,
            reasoning: ReasoningIntent::ProviderDefault,
            determinism: Determinism::Unspecified,
        }
    }
}

/// Whether the request's temperature reached the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SamplingApplied {
    /// The requested temperature was sent.
    Sent,
    /// No sampling parameter was sent (not requested, or the model refuses it).
    Omitted,
}

/// What the provider layer did about thinking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThinkingApplied {
    /// The vendor or profile default was left in place.
    Default,
    /// Thinking was switched off on the wire.
    Off,
    /// Thinking was limited on the wire (for example thinking only between
    /// tool calls).
    Reduced,
}

/// The settings a provider recorded for one exchange.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppliedSettings {
    /// Whether temperature reached the wire.
    pub sampling: SamplingApplied,
    /// What was done about thinking.
    pub thinking: ThinkingApplied,
}

/// What a provider applied for one exchange. History and drivers that do not
/// observe their own wire are `Unrecorded`; it is never guessed from a model
/// list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Applied {
    /// Nothing was recorded.
    #[default]
    Unrecorded,
    /// The driver recorded exactly what it sent.
    Recorded(AppliedSettings),
}

/// Response from a completion inference call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InferenceResponse {
    /// Generated text.
    pub text: String,
    /// Why the generation stopped.
    pub stop_reason: StopReason,
    /// Token usage statistics.
    pub usage: TokenUsage,
    /// Provider attribution for Transparency Log recording.
    pub provider_attribution: ProviderAttribution,
    /// What the provider applied for this exchange.
    pub applied: Applied,
}

/// What a caller can rely on in a reply's text, decided from the stop reason
/// and the text alone. Callers act on it after accounting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyOutcome {
    /// Non-blank text from a reply that stopped on its own.
    Text,
    /// Blank text from a reply that stopped on its own.
    Empty,
    /// Blank text because the token cap was spent (for example on thinking).
    EmptyIncomplete,
    /// Non-blank text cut by the token cap.
    PartialIncomplete,
}

impl InferenceResponse {
    /// Classify this reply. Usage is already accounted by the time a caller asks.
    pub fn outcome(&self) -> ReplyOutcome {
        let blank = self.text.trim().is_empty();
        match (&self.stop_reason, blank) {
            (StopReason::MaxTokens, true) => ReplyOutcome::EmptyIncomplete,
            (StopReason::MaxTokens, false) => ReplyOutcome::PartialIncomplete,
            (_, true) => ReplyOutcome::Empty,
            (_, false) => ReplyOutcome::Text,
        }
    }
}

/// Reason the LLM stopped generating.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopReason {
    /// Reached `max_tokens` limit.
    MaxTokens,
    /// Natural end-of-sequence.
    StopSequence,
    /// Provider-specific stop reason.
    ProviderStop(String),
}

/// Token consumption statistics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenUsage {
    /// Tokens in the prompt.
    pub input_tokens: u32,
    /// Tokens in the generated response: the billed total, which already
    /// includes any reasoning tokens.
    pub output_tokens: u32,
    /// The part of `output_tokens` the vendor reported as reasoning, when it
    /// reports one. Informational: never added to `output_tokens` or billed
    /// again.
    pub reasoning_tokens: Option<u32>,
}

/// Attribution identifying which provider served the inference call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderAttribution {
    /// Provider identifier (e.g., "anthropic", "openai").
    pub provider_id: String,
    /// Endpoint URL that was called.
    pub endpoint_url: String,
    /// Model ID that was used (if known).
    pub model_id: Option<String>,
}

/// Inference error — concrete named variants, no blanket `#[from]`.
#[derive(Debug, thiserror::Error)]
pub enum InferenceError {
    /// Transport-layer failure talking to the provider.
    #[error("provider transport: {0}")]
    ProviderTransport(String),
    /// Provider rejected the request (4xx/5xx).
    #[error("provider rejected request: status={status}, message={message}")]
    ProviderRejected { status: u16, message: String },
    /// The requested model pin was refused locally before any provider call.
    #[error("model pin refused before provider call")]
    ModelPinRefused,
    /// Request timed out.
    #[error("inference timeout")]
    Timeout,
    /// Provider response could not be parsed.
    #[error("malformed provider response: {0}")]
    MalformedResponse(String),
    /// Calling Spirit lacks the `Scope::ProviderInfer` capability.
    #[error("capability denied: Spirit lacks ProviderInfer scope")]
    CapabilityDenied,
    /// Provider is not configured (e.g., `MAOS_ANTHROPIC_API_KEY` unset).
    #[error("provider unconfigured")]
    Unconfigured,
    /// Story 6.4 / NFR-Scale-4 — per-(provider, credential) bucket exhausted.
    /// The kernel emits a typed `FrameKind::RateLimited` IAC frame in parallel;
    /// `retry_after_ms` is the recommended back-off interval.
    #[error("rate limited; retry_after_ms={retry_after_ms}")]
    RateLimited { retry_after_ms: u64 },
}
