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
use crate::ports::continuation::ContinuationRequest;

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
    /// How much thinking the caller wants and what to do when a provider
    /// cannot give it. The default is the model's own behavior.
    reasoning: ReasoningIntent,
    /// Host-installed continuation state of a tool turn, kept beside the
    /// prompt and never inside it. Shared by clones; excluded from equality
    /// and shown in `Debug` only as present.
    continuation: Option<Arc<ContinuationRequest>>,
}

/// How much thinking a request asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Effort {
    /// No up-front thinking.
    Off,
    Minimal,
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

impl Effort {
    /// The fixed lowercase name used in journals.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Minimal => "minimal",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::XHigh => "xhigh",
            Self::Max => "max",
        }
    }
}

/// What a provider does with a reasoning setting it cannot honor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Unsatisfiable {
    /// Refuse the request before any transport call.
    Refuse,
    /// Send the nearest request the model accepts and record the difference.
    #[default]
    DegradeAndRecord,
}

impl Unsatisfiable {
    /// The fixed snake_case name used in journals.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Refuse => "refuse",
            Self::DegradeAndRecord => "degrade_and_record",
        }
    }
}

/// The reasoning a caller asks for. The default (`effort: None`, degrade and
/// record) leaves the model's own behavior untouched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReasoningIntent {
    /// `None` keeps the model default.
    pub effort: Option<Effort>,
    pub if_unsatisfiable: Unsatisfiable,
}

/// How deterministic a request asks the output to be, read from
/// `options.temperature` so the value is never stored twice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Determinism {
    /// No temperature asked.
    ProviderDefault,
    /// Temperature `0.0`: greedy decoding where the model allows it.
    PreferGreedy,
    /// Any other temperature.
    Explicit(f32),
}

/// What one live exchange actually applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied {
    Recorded(AppliedParams),
    /// No provider-side record exists, and why.
    Unrecorded {
        why: UnrecordedWhy,
    },
}

impl Applied {
    /// The truthful state of a call whose request carried no capture slot.
    pub const NOT_CAPTURED: Self = Self::Unrecorded {
        why: UnrecordedWhy::NotCaptured,
    };

    /// The one-line form journals and reports carry: `recorded`, or
    /// `unrecorded:<why>`. The recorded parameters themselves are not part of it.
    pub fn label(&self) -> String {
        match self {
            Self::Recorded(_) => "recorded".to_owned(),
            Self::Unrecorded { why } => format!("unrecorded:{}", why.as_str()),
        }
    }
}

/// Why no [`AppliedParams`] exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnrecordedWhy {
    /// The call carried no capture slot or the driver did not publish one.
    NotCaptured,
    /// A replayed exchange from before applied parameters were recorded.
    PreS6Replay,
}

impl UnrecordedWhy {
    /// The fixed snake_case name used in journals.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotCaptured => "not_captured",
            Self::PreS6Replay => "pre_s6_replay",
        }
    }
}

/// The thinking state a driver resolved for the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThinkingApplied {
    /// The driver has no reviewed facts about thinking for the model.
    Unknown,
    On,
    Off,
}

impl ThinkingApplied {
    /// The fixed lowercase name used in journals.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::On => "on",
            Self::Off => "off",
        }
    }
}

/// A requested setting the driver could not honor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Degradation {
    /// Thinking was asked off and the model offers no way to turn it off.
    ThinkingOffUnavailable,
    /// Thinking was asked on and the driver has no way to turn it on.
    ThinkingOnUnavailable,
    /// The effort level is not carried on this provider's wire.
    EffortNotCarried,
    /// A requested temperature was not sent.
    SamplingNotSent,
}

impl Degradation {
    /// The fixed snake_case name used in journals.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ThinkingOffUnavailable => "thinking_off_unavailable",
            Self::ThinkingOnUnavailable => "thinking_on_unavailable",
            Self::EffortNotCarried => "effort_not_carried",
            Self::SamplingNotSent => "sampling_not_sent",
        }
    }
}

/// The settings one exchange was actually sent with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedParams {
    /// The model id the request named on the wire.
    pub model: String,
    /// The effort the wire carries; `None` is the model default.
    pub effort: Option<Effort>,
    pub thinking: ThinkingApplied,
    /// Whether a temperature of `0.0` went on the wire.
    pub greedy_applied: bool,
    /// The output cap the wire carried (`options.max_tokens`).
    pub wire_output_cap: u32,
    /// In resolution order: thinking first, then sampling.
    pub degradations: Vec<Degradation>,
    /// The reviewed facts the resolution read, or `"none"`.
    pub profile_source: String,
    /// `YYYY-MM-DD` those facts were reviewed, when there are any.
    pub profile_verified: Option<String>,
}

/// An answer cut off by the output cap. Carries no provider text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IncompleteAnswer {
    /// Whether any non-blank text was produced before the cut.
    pub has_text: bool,
}

impl core::fmt::Display for IncompleteAnswer {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(if self.has_text {
            "the answer was cut off by the output limit"
        } else {
            "the answer was cut off by the output limit before any text was produced"
        })
    }
}

impl std::error::Error for IncompleteAnswer {}

impl PartialEq for InferenceRequest {
    fn eq(&self, other: &Self) -> bool {
        self.spirit_pid == other.spirit_pid
            && self.capability_token == other.capability_token
            && self.prompt == other.prompt
            && self.options == other.options
            && self.provider_id == other.provider_id
            && self.fallback_provider_ids == other.fallback_provider_ids
            && self.reasoning == other.reasoning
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
            .field("reasoning", &self.reasoning)
            .field("continuation", &self.continuation.is_some())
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
    /// What the driver actually sent; `Unrecorded` when it recorded nothing.
    pub applied: Applied,
    /// The reasoning tokens inside `usage.output_tokens` when the reply says
    /// so; `None` (not zero) when it does not. Never added to the usage.
    pub reasoning_tokens: Option<u32>,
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
            reasoning: ReasoningIntent::default(),
            continuation: None,
        }
    }

    /// Install the continuation state of a tool turn, replacing any previous
    /// one. Clones made afterwards share it, and its outcome slot.
    #[must_use]
    pub fn with_continuation(mut self, continuation: ContinuationRequest) -> Self {
        self.continuation = Some(Arc::new(continuation));
        self
    }

    /// The continuation state, when this request carries one.
    pub fn continuation(&self) -> Option<&ContinuationRequest> {
        self.continuation.as_deref()
    }

    /// Ask for `intent` instead of the model default.
    #[must_use]
    pub fn with_reasoning(mut self, intent: ReasoningIntent) -> Self {
        self.reasoning = intent;
        self
    }

    /// The reasoning this request asks for.
    pub fn reasoning(&self) -> ReasoningIntent {
        self.reasoning
    }

    /// How deterministic the request asks to be, from `options.temperature`.
    pub fn determinism(&self) -> Determinism {
        match self.options.temperature {
            None => Determinism::ProviderDefault,
            // `==` so that `-0.0` is greedy too, which a literal pattern would not be.
            Some(t) => {
                if t == 0.0 {
                    Determinism::PreferGreedy
                } else {
                    Determinism::Explicit(t)
                }
            }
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

    /// Whether a slot is installed at all, filled or not. One read of the
    /// `Option`, independent of what the slot holds.
    pub fn has_model_observation_slot(&self) -> bool {
        self.model_observation.is_some()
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

/// Options controlling inference behavior.
#[derive(Debug, Clone, PartialEq)]
pub struct InferenceOptions {
    /// Maximum tokens to generate.
    pub max_tokens: u32,
    /// Sampling temperature (0.0 = deterministic, 1.0 = max creativity).
    pub temperature: Option<f32>,
    /// Model ID override. If `None`, the provider's default model is used.
    pub model_id: Option<String>,
}

impl Default for InferenceOptions {
    fn default() -> Self {
        Self {
            max_tokens: 1024,
            temperature: None,
            model_id: None,
        }
    }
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
}

impl InferenceResponse {
    /// `Some` when generation stopped at the output cap, whatever text came out.
    pub fn incomplete(&self) -> Option<IncompleteAnswer> {
        matches!(self.stop_reason, StopReason::MaxTokens).then(|| IncompleteAnswer {
            has_text: !self.text.trim().is_empty(),
        })
    }

    /// The text, unless the answer was cut off at the cap with nothing in it.
    /// A cut-off answer that has text is returned as text: the caller decides
    /// whether a truncated body is usable.
    pub fn text_or_incomplete(&self) -> Result<&str, IncompleteAnswer> {
        match self.incomplete() {
            Some(incomplete) if !incomplete.has_text => Err(incomplete),
            _ => Ok(&self.text),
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
    /// Tokens in the generated response.
    pub output_tokens: u32,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invariants::i1::TokenId;

    fn request(temperature: Option<f32>) -> InferenceRequest {
        InferenceRequest::new(
            1,
            CapabilityToken::new(TokenId::ZERO, 1, 0, [0; 64]),
            "p".into(),
            InferenceOptions {
                max_tokens: 8,
                temperature,
                model_id: None,
            },
            None,
            Vec::new(),
        )
    }

    fn response(stop_reason: StopReason, text: &str) -> InferenceResponse {
        InferenceResponse {
            text: text.into(),
            stop_reason,
            usage: TokenUsage {
                input_tokens: 5,
                output_tokens: 8,
            },
            provider_attribution: ProviderAttribution {
                provider_id: "p".into(),
                endpoint_url: "e".into(),
                model_id: None,
            },
        }
    }

    #[test]
    fn applied_label_names_the_state_and_the_reason_only() {
        assert_eq!(Applied::NOT_CAPTURED.label(), "unrecorded:not_captured");
        assert_eq!(
            Applied::Unrecorded {
                why: UnrecordedWhy::PreS6Replay
            }
            .label(),
            "unrecorded:pre_s6_replay"
        );
        let recorded = Applied::Recorded(AppliedParams {
            model: "m-secret-model".into(),
            effort: None,
            thinking: ThinkingApplied::Unknown,
            greedy_applied: false,
            wire_output_cap: 8,
            degradations: Vec::new(),
            profile_source: "none".into(),
            profile_verified: None,
        });
        assert_eq!(recorded.label(), "recorded");
    }

    #[test]
    fn determinism_is_read_from_the_temperature() {
        assert_eq!(request(None).determinism(), Determinism::ProviderDefault);
        assert_eq!(request(Some(0.0)).determinism(), Determinism::PreferGreedy);
        assert_eq!(request(Some(-0.0)).determinism(), Determinism::PreferGreedy);
        assert_eq!(request(Some(0.7)).determinism(), Determinism::Explicit(0.7));
        assert!(matches!(
            request(Some(f32::NAN)).determinism(),
            Determinism::Explicit(t) if t.is_nan()
        ));
    }

    #[test]
    fn the_default_intent_changes_nothing_and_a_set_intent_takes_part_in_equality() {
        let plain = request(Some(0.0));
        assert_eq!(plain.reasoning(), ReasoningIntent::default());
        assert_eq!(plain.reasoning().effort, None);
        assert_eq!(
            plain.reasoning().if_unsatisfiable,
            Unsatisfiable::DegradeAndRecord
        );
        assert_eq!(
            plain,
            request(Some(0.0)).with_reasoning(ReasoningIntent::default())
        );
        let asked = request(Some(0.0)).with_reasoning(ReasoningIntent {
            effort: Some(Effort::High),
            if_unsatisfiable: Unsatisfiable::Refuse,
        });
        assert_ne!(plain, asked);
        assert!(format!("{asked:?}").contains("High"));
    }

    #[test]
    fn incomplete_is_decided_by_the_stop_reason_and_the_trimmed_text() {
        let cases = [
            (StopReason::MaxTokens, "", Some(false)),
            (StopReason::MaxTokens, " \n\t", Some(false)),
            (StopReason::MaxTokens, "cut", Some(true)),
            (StopReason::StopSequence, "", None),
            (StopReason::StopSequence, "done", None),
            (StopReason::ProviderStop("tool_use".into()), "", None),
        ];
        for (stop, text, expected) in cases {
            let answer = response(stop.clone(), text);
            assert_eq!(
                answer.incomplete().map(|i| i.has_text),
                expected,
                "{stop:?} {text:?}"
            );
            // Only an empty cut-off answer is an error; a cut-off one with text
            // and every complete one hand their text back.
            assert_eq!(
                answer.text_or_incomplete().is_err(),
                expected == Some(false),
                "{stop:?} {text:?}"
            );
        }
        assert_eq!(
            response(StopReason::MaxTokens, "cut").text_or_incomplete(),
            Ok("cut")
        );
    }

    #[test]
    fn the_incomplete_error_text_is_fixed() {
        let secret = response(StopReason::MaxTokens, "sk-live-123 provider text");
        let shown = secret.incomplete().unwrap().to_string();
        assert!(!shown.contains("sk-live") && !shown.contains("provider text"));
        assert_ne!(
            IncompleteAnswer { has_text: true }.to_string(),
            IncompleteAnswer { has_text: false }.to_string()
        );
    }
}
