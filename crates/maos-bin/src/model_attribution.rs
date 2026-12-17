//! Serving-host model attribution (epic 31, story 31.1).
//!
//! [`ModelAttributionPort`] wraps a kernel inference port. Every invocation installs a FRESH
//! capture slot on the request, so the provider driver can publish the one
//! requested/returned model pair of that exchange without refusing the raw reply. The kernel
//! adapter beneath has already journaled the cost frame (the observed usage) by the time the
//! reply surfaces here; this wrapper then appends one structured, versioned
//! [`INTENT`] telemetry frame carrying the pair, the exact token usage, the reasoning
//! intent the request asked for, what the driver reports it applied and the reasoning-token
//! breakdown, and only then decides whether the answer may be exposed: anything but an
//! exact, present match fails closed with a non-retryable refusal. A kernel error
//! (capability denial included) passes through unchanged, so denial precedence is untouched.

use maos_domain::invariants::i3::FrameOrigin;
use maos_domain::ports::inference::{
    Applied, Determinism, InferenceError, InferencePort, InferenceRequest, InferenceResponse,
    ModelObservation, ReasoningIntent, TokenUsage,
};
use maos_kernel_core::iac::transparency_log::FrameKind;
use maos_kernel_core::iac::TransparencyLogAdapter;
use std::sync::{Arc, OnceLock};

/// The fixed, versioned intent of the attribution frame.
pub(crate) const INTENT: &str = "inference:model-attribution:v1";

/// The distinct internal refusal marker the workflow recognizes as a hard governance failure.
pub(crate) use maos_bin::workflow::MODEL_ATTRIBUTION_REFUSAL as REFUSAL;

pub(crate) struct ModelAttributionPort<P> {
    inner: P,
    transparency_log: Arc<TransparencyLogAdapter>,
    /// `false` for historical replay: no slot is installed and the call passes straight through.
    capture: bool,
}

impl<P> ModelAttributionPort<P> {
    pub(crate) fn new(inner: P, transparency_log: Arc<TransparencyLogAdapter>) -> Self {
        Self::with_capture(inner, transparency_log, true)
    }

    /// `capture == false` never installs a capture (replay observes no wire exchange).
    pub(crate) fn with_capture(
        inner: P,
        transparency_log: Arc<TransparencyLogAdapter>,
        capture: bool,
    ) -> Self {
        Self {
            inner,
            transparency_log,
            capture,
        }
    }

    fn record(
        &self,
        spirit_pid: u32,
        token_id: [u8; 16],
        observation: &ModelObservation,
        usage: TokenUsage,
        asked: (ReasoningIntent, Determinism),
    ) {
        let data = serde_json::json!({
            "schema_version": 1,
            "provider_id": observation.provider_id,
            "requested_model": observation.requested_model,
            "returned_model": observation.returned_model,
            "matches": observation.matches(),
            "input_tokens": usage.input_tokens,
            "output_tokens": usage.output_tokens,
            "intent": intent_json(asked),
            "applied": applied_json(&observation.applied),
            "reasoning_tokens": observation.reasoning_tokens,
        });
        let mut token = [0u8; 32];
        token[..16].copy_from_slice(&token_id);
        let _ = self.transparency_log.insert_frame_event(
            FrameKind::TelemetryEvent,
            spirit_pid,
            Some(&token),
            INTENT,
            data.to_string().as_bytes(),
            FrameOrigin::Kernel,
        );
    }
}

/// The request's reasoning intent and determinism as journaled.
fn intent_json((intent, determinism): (ReasoningIntent, Determinism)) -> serde_json::Value {
    let (kind, temperature) = match determinism {
        Determinism::ProviderDefault => ("provider_default", None),
        Determinism::PreferGreedy => ("prefer_greedy", Some(0.0)),
        // The shortest decimal of the `f32` the caller wrote, not its `f64` widening.
        Determinism::Explicit(t) => ("explicit", t.to_string().parse::<f64>().ok()),
    };
    serde_json::json!({
        "effort": intent.effort.map(|effort| effort.as_str()),
        "if_unsatisfiable": intent.if_unsatisfiable.as_str(),
        "determinism": { "kind": kind, "temperature": temperature },
    })
}

/// What the driver applied as journaled: the record, or `"unrecorded:<why>"`.
fn applied_json(applied: &Applied) -> serde_json::Value {
    match applied {
        Applied::Recorded(params) => serde_json::json!({
            "model": params.model,
            "effort": params.effort.map(|effort| effort.as_str()),
            "thinking": params.thinking.as_str(),
            "greedy_applied": params.greedy_applied,
            "wire_output_cap": params.wire_output_cap,
            "degradations": params.degradations.iter().map(|d| d.as_str()).collect::<Vec<_>>(),
            "profile_source": params.profile_source,
            "profile_verified": params.profile_verified,
        }),
        Applied::Unrecorded { why } => {
            serde_json::Value::String(format!("unrecorded:{}", why.as_str()))
        }
    }
}

impl<P: InferencePort> InferencePort for ModelAttributionPort<P> {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        if !self.capture {
            return self.inner.complete(req);
        }
        let slot = Arc::new(OnceLock::new());
        let (spirit_pid, token_id) = (req.spirit_pid, req.capability_token.token_id.0);
        let asked = (req.reasoning(), req.determinism());
        // Installing the host's slot replaces the caller's, so a caller that
        // asked for the observation is handed a copy once it has been read.
        let caller = req.captures_model_observation().then(|| req.clone());
        let req = req.with_model_observation(Arc::clone(&slot));
        let result = self.inner.complete(req);
        let observation = slot.get();
        if let (Some(caller), Some(observation)) = (&caller, observation) {
            caller.publish_model_observation(observation.clone());
        }
        match (result, observation) {
            (Ok(response), Some(observation)) => {
                self.record(spirit_pid, token_id, observation, observation.usage, asked);
                if observation.matches() {
                    Ok(response)
                } else {
                    Err(InferenceError::MalformedResponse(REFUSAL.into()))
                }
            }
            // A completed reply that named no observation cannot be attributed.
            (Ok(_), None) => Err(InferenceError::MalformedResponse(REFUSAL.into())),
            (Err(error), Some(observation)) => {
                self.record(spirit_pid, token_id, observation, observation.usage, asked);
                Err(error)
            }
            (Err(error), None) => Err(error),
        }
    }
}
