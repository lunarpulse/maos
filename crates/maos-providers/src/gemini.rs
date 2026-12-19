//! Google Gemini `generateContent` provider driver (Story 20-4).
//!
//! Translates `InferenceRequest` / `InferenceResponse` to/from the Gemini REST
//! wire format (`POST {endpoint}/v1beta/models/{model}:generateContent`). Hand-
//! rolled over the injected transport: vendor SDKs are denied (FR47,
//! `xtask/fr47-vendor-sdk-denylist.toml`). The key travels in the
//! `x-goog-api-key` header, never in the URL (the URL is journaled and echoed
//! in transport errors).

use maos_domain::ports::inference::{
    Applied, InferenceRequest, InferenceResponse, ProviderAttribution, StopReason, TokenUsage,
};
use maos_domain::ports::{IoSubsystemPort, SecretKey, SecretStore};

use crate::provider::{Provider, ProviderError};

/// Gemini provider driver.
pub struct GeminiProvider {
    api_key: String,
    endpoint_url: String,
    model_id: String,
    transport: std::sync::Arc<dyn IoSubsystemPort>,
}

impl GeminiProvider {
    /// Create a Gemini provider from an injected secret store.
    pub fn new(
        transport: std::sync::Arc<dyn IoSubsystemPort>,
        endpoint_url: String,
        model_id: String,
        secret_store: Option<std::sync::Arc<dyn SecretStore>>,
    ) -> Result<Self, ProviderError> {
        let Some(secret_store) = secret_store else {
            return Err(ProviderError::Unconfigured);
        };
        let api_key = secret_store
            .get(SecretKey::GeminiApiKey)
            .map_err(|_| ProviderError::Unconfigured)?
            .filter(|key| !key.is_empty())
            .ok_or(ProviderError::Unconfigured)?;
        Self::with_api_key(transport, endpoint_url, model_id, api_key)
    }

    /// Create from an explicit API key (for tests).
    #[doc(hidden)]
    pub fn with_api_key(
        transport: std::sync::Arc<dyn IoSubsystemPort>,
        endpoint_url: String,
        model_id: String,
        api_key: String,
    ) -> Result<Self, ProviderError> {
        crate::provider::validate_api_key(SecretKey::GeminiApiKey, &api_key)?;
        validate_model_id(&model_id)?;
        Ok(Self {
            api_key,
            endpoint_url,
            model_id,
            transport,
        })
    }
}

impl GeminiProvider {
    /// 20-4 review F1 (operator-adjudicated, kept by S1/Q6): the id is a URL
    /// path segment, so a request may name only the admitted model — a
    /// Gemini manifest pin must equal the configured model.
    fn model<'a>(&'a self, req: &'a InferenceRequest) -> Result<&'a str, ProviderError> {
        let Some(model_id) = req.options.model_id.as_deref() else {
            return Ok(&self.model_id);
        };
        if validate_model_id(model_id).is_err() || model_id != self.model_id {
            return Err(ProviderError::ModelPinRefused);
        }
        Ok(model_id)
    }

    /// The single network exchange and parse shared by `complete` and
    /// `complete_recorded`.
    fn exchange(
        &self,
        req: &InferenceRequest,
        model_id: &str,
    ) -> Result<crate::provider::Wire, ProviderError> {
        let body = build_request_body(req);
        let url = format!(
            "{}/v1beta/models/{}:generateContent",
            self.endpoint_url, model_id
        );
        let reply = crate::provider::post_exchange(
            &*self.transport,
            &url,
            &body,
            &[
                ("x-goog-api-key", &self.api_key),
                ("content-type", "application/json"),
            ],
            "retry-after",
        )?;
        let json = crate::provider::parse_body(&reply.body)?;
        let mut response = parse_response(&json, &self.endpoint_url)?;
        crate::provider::redact_model_credential(&mut response, &self.api_key);
        Ok(crate::provider::Wire {
            response,
            json,
            header: reply.header,
        })
    }
}

impl Provider for GeminiProvider {
    fn credential_fingerprint(&self) -> u64 {
        crate::rate_limit::fingerprint_credential(&self.api_key)
    }

    fn complete(&self, req: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
        let model_id = self.model(req)?;
        crate::provider::validate_request_model(req, "gemini", model_id, Some(&self.api_key))?;
        let wire = self.exchange(req, model_id)?;
        crate::provider::finish_live(req, model_id, wire.response)
    }

    /// Only the configured model, and a safe configured endpoint.
    fn check_recording(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        let model_id = self.model(req)?;
        crate::provider::validate_request_model(req, "gemini", model_id, Some(&self.api_key))?;
        crate::provider::validate_receipt_endpoint(&self.endpoint_url)
    }

    /// Receipt: the body `responseId`; the body `modelVersion` must equal the
    /// requested pin exactly (the configured model; see `model`).
    fn complete_recorded(
        &self,
        req: &InferenceRequest,
    ) -> Result<crate::provider::RecordedCompletion, ProviderError> {
        let model_id = self.model(req)?;
        crate::provider::validate_request_model(req, "gemini", model_id, Some(&self.api_key))?;
        crate::provider::validate_receipt_endpoint(&self.endpoint_url)?;
        let wire = self.exchange(req, model_id)?;
        crate::provider::recorded(
            wire.response,
            model_id,
            wire.json.get("responseId").and_then(|i| i.as_str()),
        )
    }
}

fn build_request_body(req: &InferenceRequest) -> serde_json::Value {
    let mut config = serde_json::json!({ "maxOutputTokens": req.options.max_tokens });
    if let Some(t) = crate::provider::requested_temperature(&req.options) {
        config["temperature"] = serde_json::json!(t);
    }
    serde_json::json!({
        "contents": [{ "role": "user", "parts": [{ "text": req.prompt }] }],
        "generationConfig": config,
    })
}

fn parse_response(
    json: &serde_json::Value,
    endpoint_url: &str,
) -> Result<InferenceResponse, ProviderError> {
    let candidate = json
        .get("candidates")
        .and_then(|c| c.as_array())
        .and_then(|arr| arr.first())
        .ok_or_else(|| ProviderError::Serde("missing candidates[0]".into()))?;
    let reason = candidate
        .get("finishReason")
        .and_then(|s| s.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            ProviderError::Serde("missing or empty candidates[0].finishReason".into())
        })?;
    let stop_reason = match reason {
        "STOP" => StopReason::StopSequence,
        "MAX_TOKENS" => StopReason::MaxTokens,
        other => crate::provider::vendor_stop(other),
    };
    let parts = candidate.get("content").and_then(|c| c.get("parts"));
    let text = match parts {
        Some(value) => value
            .as_array()
            .ok_or_else(|| ProviderError::Serde("invalid candidates[0].content.parts".into()))?
            .iter()
            .filter_map(|part| part.get("text").and_then(|t| t.as_str()))
            .collect(),
        None if matches!(stop_reason, StopReason::ProviderStop(_)) => String::new(),
        None => {
            return Err(ProviderError::Serde(
                "missing candidates[0].content.parts".into(),
            ))
        }
    };
    let usage = json.get("usageMetadata");
    let input_tokens = crate::provider::usage_count(usage, "promptTokenCount")?;
    let output_tokens = billed_output_tokens(usage)?;
    // Informational subset of the billed total (already added once above).
    let reasoning_tokens = crate::provider::usage_breakdown(usage, &["thoughtsTokenCount"])?;
    crate::provider::check_breakdown_subset(reasoning_tokens, output_tokens)?;
    Ok(InferenceResponse {
        text,
        stop_reason,
        usage: TokenUsage {
            input_tokens,
            output_tokens,
            reasoning_tokens,
        },
        provider_attribution: ProviderAttribution {
            provider_id: "gemini".into(),
            endpoint_url: endpoint_url.into(),
            model_id: crate::provider::returned_model(json.get("modelVersion")),
        },
        applied: Applied::Unrecorded,
    })
}

/// Billed output tokens: `candidatesTokenCount + thoughtsTokenCount`. Gemini
/// prices "the sum of output tokens and thinking tokens", and reports thoughts
/// separately from the candidates (https://ai.google.dev/gemini-api/docs/thinking).
///
/// `candidatesTokenCount` is required. `thoughtsTokenCount` is absent when the
/// model produced no thoughts (non-thinking models, thinking off), so an absent
/// field counts 0; a field that IS present must be a `u32` integer, never
/// silently treated as 0. The sum is overflow-checked.
fn billed_output_tokens(usage: Option<&serde_json::Value>) -> Result<u32, ProviderError> {
    let candidates = crate::provider::usage_count(usage, "candidatesTokenCount")?;
    let thoughts = if usage.and_then(|u| u.get("thoughtsTokenCount")).is_none() {
        0
    } else {
        crate::provider::usage_count(usage, "thoughtsTokenCount")?
    };
    candidates.checked_add(thoughts).ok_or_else(|| {
        ProviderError::Serde("usageMetadata candidates + thoughts tokens exceed u32".into())
    })
}

fn validate_model_id(model: &str) -> Result<(), ProviderError> {
    if !model.is_empty()
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
    {
        Ok(())
    } else {
        Err(ProviderError::Serde(
            "invalid Gemini model id syntax".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefer_greedy_sends_zero_temperature_and_default_sends_none() {
        use maos_domain::ports::inference::{Determinism, InferenceOptions};
        let request = |options: InferenceOptions| {
            InferenceRequest::new(
                1,
                maos_domain::invariants::i1::CapabilityToken::new(
                    maos_domain::invariants::i1::TokenId::ZERO,
                    1,
                    0,
                    [0u8; 64],
                ),
                "Hi".into(),
                options,
                None,
                vec![],
            )
        };
        let greedy = request(InferenceOptions {
            determinism: Determinism::PreferGreedy,
            ..Default::default()
        });
        let explicit = request(InferenceOptions {
            temperature: Some(0.25),
            determinism: Determinism::PreferGreedy,
            ..Default::default()
        });
        let default = request(InferenceOptions::default());
        assert_eq!(
            build_request_body(&greedy)["generationConfig"]["temperature"],
            0.0
        );
        assert_eq!(
            build_request_body(&explicit)["generationConfig"]["temperature"],
            0.25
        );
        assert!(build_request_body(&default)["generationConfig"]
            .get("temperature")
            .is_none());
    }
}
