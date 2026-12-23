//! Google Gemini `generateContent` provider driver (Story 20-4).
//!
//! Translates `InferenceRequest` / `InferenceResponse` to/from the Gemini REST
//! wire format (`POST {endpoint}/v1beta/models/{model}:generateContent`). Hand-
//! rolled over the injected transport: vendor SDKs are denied (FR47,
//! `xtask/fr47-vendor-sdk-denylist.toml`). The key travels in the
//! `x-goog-api-key` header, never in the URL (the URL is journaled and echoed
//! in transport errors).

use maos_domain::ports::continuation::{ContinuationRequest, CredentialGeneration};
use maos_domain::ports::inference::{
    InferenceRequest, InferenceResponse, ProviderAttribution, StopReason, TokenUsage,
};
use maos_domain::ports::{SecretKey, SecretStore};

use crate::provider::{Provider, ProviderError};

/// Gemini provider driver.
pub struct GeminiProvider {
    api_key: String,
    endpoint_url: String,
    model_id: String,
    transport: maos_domain::outbound::PolicedPort,
    /// Minted when this driver loads its credential: a continuation is bound
    /// to the instance that issued it, not to the credential's bytes or to the
    /// 64-bit rate-bucket fingerprint.
    generation: Option<CredentialGeneration>,
}

impl GeminiProvider {
    /// Create a Gemini provider from an injected secret store.
    pub fn new(
        transport: maos_domain::outbound::PolicedPort,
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
        transport: maos_domain::outbound::PolicedPort,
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
            generation: CredentialGeneration::mint(),
        })
    }
}

impl GeminiProvider {
    /// A request carrying continuation state goes only to the one model and
    /// the Developer API origin this driver carries it for; anything else is
    /// refused before anything else is judged, never sent as a fresh turn.
    fn gate(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        if req.continuation().is_none() {
            return Ok(());
        }
        let model = req.options.model_id.as_deref().unwrap_or(&self.model_id);
        if crate::request_plan::continuation_kind("gemini", model).is_some()
            && crate::gemini_tool_turn::developer_endpoint(&self.endpoint_url)
        {
            Ok(())
        } else {
            crate::tool_turn::refuse_unsupported(req)
        }
    }

    /// The request's continuation state, vetted against this driver and the
    /// resolved request; `None` for a request that carries none.
    fn vet_continuation<'a>(
        &self,
        req: &'a InferenceRequest,
        model_id: &str,
        applied: &maos_domain::ports::inference::AppliedParams,
    ) -> Result<Option<(&'a ContinuationRequest, crate::tool_turn::Vetted)>, ProviderError> {
        let Some(ctx) = req.continuation() else {
            return Ok(None);
        };
        let driver = crate::tool_turn::Driver {
            endpoint: &self.endpoint_url,
            generation: self.generation,
        };
        crate::tool_turn::vet(
            req,
            ctx,
            &driver,
            &crate::gemini_tool_turn::surface(model_id, applied.thinking.as_str()),
            crate::gemini_tool_turn::held_calls,
        )
        .map(|vetted| Some((ctx, vetted)))
    }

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
        let applied =
            crate::tool_turn::unresolved(req, crate::provider::plain_applied(req, model_id))?;
        let vetted = self.vet_continuation(req, model_id, &applied)?;
        let mut body = build_request_body(req);
        if let Some((ctx, vetted)) = &vetted {
            crate::gemini_tool_turn::project(&mut body, ctx, vetted, &req.prompt);
        }
        // Wire bytes must not depend on whether `serde_json` keeps insertion
        // order (a feature other crates in the build may switch on).
        body.sort_all_objects();
        let url = format!(
            "{}/v1beta/models/{}:generateContent",
            self.endpoint_url, model_id
        );
        let headers = [
            ("x-goog-api-key", self.api_key.as_str()),
            ("content-type", "application/json"),
        ];
        // The one exchange of a continuation context is claimed where it is
        // dispatched: only the claimant sends and publishes.
        let mut claim = match &vetted {
            Some((ctx, _)) => Some(crate::tool_turn::claim(ctx)?),
            None => None,
        };
        // A tool turn sends private state the vendor's message may quote, so
        // its rejection keeps the status and the validated retry delay only.
        let reply = match &vetted {
            Some((ctx, vetted)) => crate::provider::post_exchange_bytes(
                &self.transport,
                &url,
                &crate::gemini_tool_turn::encode(&body, ctx, vetted)?,
                &headers,
                "retry-after",
                crate::provider::Rejection::StatusOnly,
            )?,
            None => crate::provider::post_exchange(
                &self.transport,
                &url,
                &body,
                &headers,
                "retry-after",
            )?,
        };
        if let Some(claim) = claim.as_mut() {
            claim.spent();
        }
        let json = match &vetted {
            Some((ctx, _)) => crate::tool_turn::parse_reply(&reply.body, ctx)?,
            None => crate::provider::parse_body(&reply.body)?,
        };
        const BREAKDOWN: &[&str] = &["usageMetadata", "thoughtsTokenCount"];
        let (response, reasoning_tokens) = match &vetted {
            Some((ctx, vetted)) => {
                let staged = crate::gemini_tool_turn::read_reply(
                    &reply.body,
                    &json,
                    &self.endpoint_url,
                    vetted,
                )?;
                // Every fallible metadata check precedes publication: a failed
                // exchange leaves no usable handle.
                let reasoning_tokens =
                    crate::provider::reasoning_breakdown(&json, BREAKDOWN, staged.output_tokens())
                        .map_err(|error| crate::tool_turn::Staged::reject(ctx, error))?;
                (
                    staged.settle(ctx, model_id, &self.api_key)?,
                    reasoning_tokens,
                )
            }
            None => {
                let mut response = parse_response(&json, &self.endpoint_url)?;
                crate::provider::redact_model_credential(&mut response, &self.api_key);
                let reasoning_tokens = crate::provider::reasoning_breakdown(
                    &json,
                    BREAKDOWN,
                    response.usage.output_tokens,
                )?;
                (response, reasoning_tokens)
            }
        };
        Ok(crate::provider::Wire {
            response,
            json,
            header: reply.header,
            applied,
            reasoning_tokens,
        })
    }
}

impl Provider for GeminiProvider {
    fn credential_fingerprint(&self) -> u64 {
        crate::rate_limit::fingerprint_credential(&self.api_key)
    }

    fn complete(&self, req: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
        self.gate(req)?;
        let model_id = crate::tool_turn::unresolved(req, self.model(req))?;
        crate::tool_turn::unresolved(
            req,
            crate::provider::validate_request_model("gemini", req, model_id, Some(&self.api_key)),
        )?;
        let wire = self.exchange(req, model_id)?;
        crate::provider::finish_live(
            req,
            model_id,
            wire.response,
            wire.applied,
            wire.reasoning_tokens,
        )
    }

    /// Only the configured model, a reasoning intent the driver can record,
    /// and a safe configured endpoint.
    fn check_intent(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        self.gate(req)?;
        let model_id = crate::tool_turn::unresolved(req, self.model(req))?;
        crate::tool_turn::unresolved(
            req,
            crate::provider::validate_request_model("gemini", req, model_id, Some(&self.api_key)),
        )?;
        let applied =
            crate::tool_turn::unresolved(req, crate::provider::plain_applied(req, model_id))?;
        self.vet_continuation(req, model_id, &applied).map(drop)
    }

    fn check_recording(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        self.gate(req)?;
        crate::tool_turn::refuse_recording(req)?;
        let model_id = self.model(req)?;
        crate::provider::validate_request_model("gemini", req, model_id, Some(&self.api_key))?;
        crate::provider::plain_applied(req, model_id)?;
        crate::provider::validate_receipt_endpoint(&self.endpoint_url)
    }

    /// Receipt: the body `responseId`; the body `modelVersion` must equal the
    /// requested pin exactly (the configured model; see `model`).
    fn complete_recorded(
        &self,
        req: &InferenceRequest,
    ) -> Result<crate::provider::RecordedCompletion, ProviderError> {
        self.gate(req)?;
        crate::tool_turn::refuse_recording(req)?;
        let model_id = self.model(req)?;
        crate::provider::validate_request_model("gemini", req, model_id, Some(&self.api_key))?;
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
    if let Some(t) = req.options.temperature {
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
    Ok(InferenceResponse {
        text,
        stop_reason,
        usage: TokenUsage {
            input_tokens: crate::provider::usage_count(usage, "promptTokenCount")?,
            output_tokens: billed_output_tokens(usage)?,
        },
        provider_attribution: ProviderAttribution {
            provider_id: "gemini".into(),
            endpoint_url: endpoint_url.into(),
            model_id: crate::provider::returned_model(json.get("modelVersion")),
        },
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
pub(crate) fn billed_output_tokens(
    usage: Option<&serde_json::Value>,
) -> Result<u32, ProviderError> {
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
    use maos_domain::ports::inference::InferenceOptions;

    #[test]
    fn resumed_system_prompt_refusals_reach_gemini_driver() {
        use crate::provider::test_support::{assert_system_prompt_transitions, request, Canned};
        let endpoint = "https://generativelanguage.googleapis.com";
        let model = "gemini-3.5-flash-lite";
        let transport = Canned::new(&serde_json::json!({}));
        let provider = GeminiProvider::with_api_key(
            maos_domain::outbound::fixture::policed(transport.clone()),
            endpoint.into(),
            model.into(),
            "credential-sentinel".into(),
        )
        .unwrap();
        let req = request(InferenceOptions {
            max_tokens: 1024,
            temperature: None,
            model_id: None,
        });
        let applied = crate::provider::plain_applied(&req, model).unwrap();
        let surface = crate::gemini_tool_turn::surface(model, applied.thinking.as_str());
        assert_system_prompt_transitions(
            &provider,
            &transport,
            endpoint,
            provider.generation.unwrap(),
            &surface,
            req,
        );
    }

    #[test]
    fn thinking_aware_sampling_gemini_records_an_effort_it_cannot_carry() {
        use crate::provider::test_support::{captured, published, request, Canned};
        use maos_domain::ports::inference::{
            Degradation, Effort, ReasoningIntent, ThinkingApplied, Unsatisfiable,
        };
        let transport = Canned::new(
            &serde_json::json!({"modelVersion":"gemini-3.5-flash-lite","candidates":[{"content":{"parts":[{"text":"ok"}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":1,"candidatesTokenCount":1}}),
        );
        let provider = GeminiProvider::with_api_key(
            maos_domain::outbound::fixture::policed(transport.clone()),
            "https://generativelanguage.googleapis.com".into(),
            "gemini-3.5-flash-lite".into(),
            "fake-key".into(),
        )
        .unwrap();
        let options = || InferenceOptions {
            max_tokens: 64,
            temperature: Some(0.0),
            model_id: None,
        };
        let asked = request(options()).with_reasoning(ReasoningIntent {
            effort: Some(Effort::High),
            if_unsatisfiable: Unsatisfiable::DegradeAndRecord,
        });
        let (req, slot) = captured(asked);
        provider.complete(&req).unwrap();
        let sent = &transport.bodies()[0];
        assert_eq!(
            sent["generationConfig"]["temperature"], 0.0,
            "gemini-3.5-flash-lite: the wire keeps the caller's temperature"
        );
        assert!(sent.get("thinking").is_none() && sent.get("reasoning_effort").is_none());
        let applied = published(&slot);
        assert_eq!(applied.degradations, vec![Degradation::EffortNotCarried]);
        assert_eq!(applied.thinking, ThinkingApplied::Unknown);
        assert_eq!(applied.effort, None);
        assert!(applied.greedy_applied);
        assert_eq!(applied.profile_source, "none");

        // Under `Refuse` the same request never reaches the transport.
        let refused = request(options()).with_reasoning(ReasoningIntent {
            effort: Some(Effort::High),
            if_unsatisfiable: Unsatisfiable::Refuse,
        });
        for result in [
            provider.complete(&refused).map(|_| ()),
            provider.check_recording(&refused),
        ] {
            let Err(ProviderError::Serde(message)) = result else {
                panic!(
                    "gemini-3.5-flash-lite: an effort it cannot carry must be refused under Refuse"
                );
            };
            assert!(
                !message.contains("gemini-3.5-flash-lite")
                    && message.contains("effort_not_carried")
            );
            assert!(!message.contains("PROMPT-TEXT-MARKER"), "{message}");
        }
        assert_eq!(transport.calls(), 1, "only the degrading request was sent");
    }
}
