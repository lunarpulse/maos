//! OpenAI Chat Completions API provider driver.
//!
//! Translates `InferenceRequest` / `InferenceResponse` to/from the OpenAI
//! REST wire format (`POST /v1/chat/completions`). The OpenAI JSON shapes
//! never escape this module.
//!
//! Secret-store-gated: the injected store must carry an OpenAI credential;
//! otherwise construction returns `ProviderError::Unconfigured`.

use maos_domain::ports::inference::{
    AppliedParams, Degradation, Effort, InferenceRequest, InferenceResponse, ProviderAttribution,
    StopReason, ThinkingApplied, TokenUsage,
};
use maos_domain::ports::{IoSubsystemPort, SecretKey, SecretStore};

use crate::provider::{Provider, ProviderError};

/// OpenAI provider driver.
pub struct OpenAiProvider {
    provider_id: &'static str,
    api_key: String,
    endpoint_url: String,
    model_id: Option<String>,
    transport: std::sync::Arc<dyn IoSubsystemPort>,
}

impl OpenAiProvider {
    /// Create an OpenAI provider from an injected secret store.
    pub fn new(
        transport: std::sync::Arc<dyn IoSubsystemPort>,
        endpoint_url: String,
        model_id: String,
        secret_store: Option<std::sync::Arc<dyn SecretStore>>,
    ) -> Result<Self, ProviderError> {
        Self::compatible(
            "openai",
            SecretKey::OpenAiApiKey,
            transport,
            endpoint_url,
            model_id,
            secret_store,
        )
    }

    /// Use the OpenAI wire protocol with another provider's identity and key.
    pub fn compatible(
        provider_id: &'static str,
        secret_key: SecretKey,
        transport: std::sync::Arc<dyn IoSubsystemPort>,
        endpoint_url: String,
        model_id: String,
        secret_store: Option<std::sync::Arc<dyn SecretStore>>,
    ) -> Result<Self, ProviderError> {
        Self::compatible_with_default(
            provider_id,
            secret_key,
            transport,
            endpoint_url,
            Some(model_id),
            secret_store,
        )
    }

    /// As [`Self::compatible`], with an optional configured default model:
    /// without one, only a request pinning `options.model_id` is served.
    pub fn compatible_with_default(
        provider_id: &'static str,
        secret_key: SecretKey,
        transport: std::sync::Arc<dyn IoSubsystemPort>,
        endpoint_url: String,
        model_id: Option<String>,
        secret_store: Option<std::sync::Arc<dyn SecretStore>>,
    ) -> Result<Self, ProviderError> {
        let Some(secret_store) = secret_store else {
            return Err(ProviderError::Unconfigured);
        };
        let api_key = secret_store
            .get(secret_key)
            // Story 16-4 review — a credential-store `get` failure is NOT a
            // transport failure: the fallback store has already journaled the
            // store-level telemetry, and the composition root degrades to a
            // provider-less boot instead of exiting 78.
            .map_err(|_| ProviderError::Unconfigured)?
            .filter(|key| !key.is_empty())
            .ok_or(ProviderError::Unconfigured)?;
        Self::build(
            provider_id,
            secret_key,
            transport,
            endpoint_url,
            model_id,
            api_key,
        )
    }

    /// Create from an explicit API key (for tests).
    #[doc(hidden)]
    pub fn with_api_key(
        transport: std::sync::Arc<dyn IoSubsystemPort>,
        endpoint_url: String,
        model_id: String,
        api_key: String,
    ) -> Result<Self, ProviderError> {
        Self::build(
            "openai",
            SecretKey::OpenAiApiKey,
            transport,
            endpoint_url,
            Some(model_id),
            api_key,
        )
    }

    fn build(
        provider_id: &'static str,
        secret_key: SecretKey,
        transport: std::sync::Arc<dyn IoSubsystemPort>,
        endpoint_url: String,
        model_id: Option<String>,
        api_key: String,
    ) -> Result<Self, ProviderError> {
        crate::provider::validate_api_key(secret_key, &api_key)?;
        Ok(Self {
            provider_id,
            api_key,
            endpoint_url,
            model_id,
            transport,
        })
    }
}

impl OpenAiProvider {
    /// S1: an admitted pin (the request's `model_id`) is served — and
    /// attributed — by that model; else the configured default. No pin and
    /// no default is `Unconfigured`.
    fn model<'a>(&'a self, req: &'a InferenceRequest) -> Result<&'a str, ProviderError> {
        req.options
            .model_id
            .as_deref()
            .or(self.model_id.as_deref())
            .ok_or(ProviderError::Unconfigured)
    }

    /// The single network exchange and parse shared by `complete` and
    /// `complete_recorded`; `model_id` is already validated by
    /// `validate_request_model`.
    fn exchange(
        &self,
        req: &InferenceRequest,
        model_id: &str,
    ) -> Result<crate::provider::Wire, ProviderError> {
        let resolution = resolve(self.provider_id, req, model_id)?;
        let body = build_openai_request_body(req, model_id, &resolution.dialect);

        let url = format!("{}/v1/chat/completions", self.endpoint_url);
        let reply = crate::provider::post_exchange(
            &*self.transport,
            &url,
            &body,
            &[
                ("Authorization", &format!("Bearer {}", self.api_key)),
                ("content-type", "application/json"),
            ],
            "retry-after",
        )?;

        let json = crate::provider::parse_body(&reply.body)?;
        let mut response = parse_openai_response(&json, &self.endpoint_url, self.provider_id)?;
        crate::provider::redact_model_credential(&mut response, &self.api_key);
        let reasoning_tokens = crate::provider::reasoning_breakdown(
            &json,
            &["usage", "completion_tokens_details", "reasoning_tokens"],
            response.usage.output_tokens,
        )?;
        Ok(crate::provider::Wire {
            response,
            json,
            header: reply.header,
            applied: resolution.applied,
            reasoning_tokens,
        })
    }
}

impl Provider for OpenAiProvider {
    fn credential_fingerprint(&self) -> u64 {
        crate::rate_limit::fingerprint_credential(&self.api_key)
    }

    fn complete(&self, req: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
        let model_id = self.model(req)?;
        crate::provider::validate_request_model(
            self.provider_id,
            req,
            model_id,
            Some(&self.api_key),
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

    fn check_intent(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        let model_id = self.model(req)?;
        crate::provider::validate_request_model(
            self.provider_id,
            req,
            model_id,
            Some(&self.api_key),
        )?;
        resolve(self.provider_id, req, model_id).map(drop)
    }

    /// A safe configured endpoint and a reasoning intent the driver can record.
    fn check_recording(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        let model_id = self.model(req)?;
        crate::provider::validate_request_model(
            self.provider_id,
            req,
            model_id,
            Some(&self.api_key),
        )?;
        resolve(self.provider_id, req, model_id)?;
        crate::provider::validate_receipt_endpoint(&self.endpoint_url)
    }

    /// Receipt: the Chat Completions body `id`; the body `model` must equal
    /// the requested pin exactly (also for Kimi, which shares this driver).
    fn complete_recorded(
        &self,
        req: &InferenceRequest,
    ) -> Result<crate::provider::RecordedCompletion, ProviderError> {
        let model_id = self.model(req)?;
        crate::provider::validate_request_model(
            self.provider_id,
            req,
            model_id,
            Some(&self.api_key),
        )?;
        crate::provider::validate_receipt_endpoint(&self.endpoint_url)?;
        let wire = self.exchange(req, model_id)?;
        crate::provider::recorded(
            wire.response,
            model_id,
            wire.json.get("id").and_then(|i| i.as_str()),
        )
    }
}

/// The request shape a provider id is sent in.
enum Dialect {
    /// `max_tokens` and the caller's `temperature`, nothing else.
    Plain,
    /// Kimi K3.1 Pro: `max_completion_tokens`, the reviewed `reasoning_effort`
    /// when the request carries a supported level, and no sampling parameter
    /// the model fixes.
    Kimi {
        reasoning_effort: Option<&'static str>,
        temperature: Option<f32>,
    },
}

/// What the request goes out with, and the record of it.
struct Resolution {
    dialect: Dialect,
    applied: AppliedParams,
}

/// Resolve `req` for `model_id`, refusing before any transport call when the
/// intent says `Refuse` and cannot be honored.
fn resolve(
    provider_id: &str,
    req: &InferenceRequest,
    model_id: &str,
) -> Result<Resolution, ProviderError> {
    if provider_id != "kimi" {
        return Ok(Resolution {
            dialect: Dialect::Plain,
            applied: crate::provider::plain_applied(req, model_id)?,
        });
    }
    let plan =
        crate::request_plan::kimi(model_id).ok_or_else(|| crate::provider::refuse_model(req))?;
    resolve_kimi(req, model_id, &plan)
}

/// Thinking first, then sampling. An effort outside the model's reviewed
/// levels is never mapped to a neighbor.
fn resolve_kimi(
    req: &InferenceRequest,
    model_id: &str,
    plan: &crate::request_plan::KimiPlan,
) -> Result<Resolution, ProviderError> {
    let mut degradations = Vec::new();
    let (effort, reasoning_effort) = match req.reasoning().effort {
        None => (None, None),
        Some(Effort::Off) if !plan.thinking_off_available => {
            degradations.push(Degradation::ThinkingOffUnavailable);
            (None, None)
        }
        Some(asked) => match plan.effort_levels.iter().find(|l| **l == asked.as_str()) {
            Some(level) => (Some(asked), Some(*level)),
            None => {
                degradations.push(Degradation::EffortNotCarried);
                (None, None)
            }
        },
    };
    let temperature = match req.options.temperature {
        Some(_) if plan.fixed_sampling => {
            degradations.push(Degradation::SamplingNotSent);
            None
        }
        sent => sent,
    };
    crate::provider::refuse_unsatisfiable(req, &degradations)?;
    Ok(Resolution {
        dialect: Dialect::Kimi {
            reasoning_effort,
            temperature,
        },
        applied: AppliedParams {
            model: model_id.to_owned(),
            effort,
            thinking: if plan.thinking_default_on {
                ThinkingApplied::On
            } else {
                ThinkingApplied::Unknown
            },
            greedy_applied: temperature == Some(0.0),
            wire_output_cap: req.options.max_tokens,
            degradations,
            profile_source: crate::request_plan::PROFILE_SOURCE.into(),
            profile_verified: Some(crate::request_plan::KIMI_PROFILE_VERIFIED.into()),
        },
    })
}

fn build_openai_request_body(
    req: &InferenceRequest,
    model_id: &str,
    dialect: &Dialect,
) -> serde_json::Value {
    let mut body = serde_json::json!({
        "model": model_id,
        "messages": [
            { "role": "user", "content": req.prompt }
        ]
    });
    match dialect {
        Dialect::Plain => {
            body["max_tokens"] = serde_json::json!(req.options.max_tokens);
            if let Some(t) = req.options.temperature {
                body["temperature"] = serde_json::json!(t);
            }
        }
        Dialect::Kimi {
            reasoning_effort,
            temperature,
        } => {
            body[crate::request_plan::KIMI_OUTPUT_CAP_FIELD] =
                serde_json::json!(req.options.max_tokens);
            if let Some(level) = reasoning_effort {
                body[crate::request_plan::KIMI_EFFORT_FIELD] = serde_json::json!(level);
            }
            if let Some(t) = temperature {
                body["temperature"] = serde_json::json!(t);
            }
        }
    }
    body
}

fn parse_openai_response(
    json: &serde_json::Value,
    endpoint_url: &str,
    provider_id: &str,
) -> Result<InferenceResponse, ProviderError> {
    let content = json
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|arr| arr.first())
        .and_then(|first| first.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|t| t.as_str())
        .ok_or_else(|| ProviderError::Serde("missing choices[0].message.content".into()))?;

    let stop_reason = json
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|arr| arr.first())
        .and_then(|first| first.get("finish_reason"))
        .and_then(|s| s.as_str())
        .map(|s| match s {
            "stop" => StopReason::StopSequence,
            "length" => StopReason::MaxTokens,
            other => crate::provider::vendor_stop(other),
        })
        .unwrap_or(StopReason::StopSequence);

    let usage = json.get("usage");
    let input_tokens = crate::provider::usage_count(usage, "prompt_tokens")?;
    let output_tokens = crate::provider::usage_count(usage, "completion_tokens")?;

    Ok(InferenceResponse {
        text: content.into(),
        stop_reason,
        usage: TokenUsage {
            input_tokens,
            output_tokens,
        },
        provider_attribution: ProviderAttribution {
            provider_id: provider_id.into(),
            endpoint_url: endpoint_url.into(),
            model_id: crate::provider::returned_model(json.get("model")),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use maos_domain::ports::inference::InferenceOptions;
    use maos_domain::ports::io_subsystem::IoError;

    struct MockTransport(Vec<u8>);

    impl IoSubsystemPort for MockTransport {
        fn http_get(&self, _url: &str) -> Result<Vec<u8>, IoError> {
            unimplemented!()
        }
        fn http_post(
            &self,
            _url: &str,
            _body: &[u8],
            _headers: &[(&str, &str)],
        ) -> Result<Vec<u8>, IoError> {
            Ok(self.0.clone())
        }
    }

    struct StaticSecretStore(String);

    impl SecretStore for StaticSecretStore {
        fn get(
            &self,
            _key: SecretKey,
        ) -> Result<Option<String>, maos_domain::ports::SecretStoreError> {
            Ok(Some(self.0.clone()))
        }
        fn put(
            &self,
            _key: SecretKey,
            _value: &str,
        ) -> Result<(), maos_domain::ports::SecretStoreError> {
            Ok(())
        }

        fn delete(
            &self,
            _key: SecretKey,
        ) -> Result<maos_domain::ports::SecretDeleteStatus, maos_domain::ports::SecretStoreError>
        {
            Ok(maos_domain::ports::SecretDeleteStatus::Absent)
        }

        fn is_healthy(&self) -> bool {
            true
        }
    }

    struct ErrorSecretStore;

    impl SecretStore for ErrorSecretStore {
        fn get(
            &self,
            _key: SecretKey,
        ) -> Result<Option<String>, maos_domain::ports::SecretStoreError> {
            Err(maos_domain::ports::SecretStoreError::Access(
                "credential ciphertext is corrupt".to_string(),
            ))
        }

        fn put(
            &self,
            _key: SecretKey,
            _value: &str,
        ) -> Result<(), maos_domain::ports::SecretStoreError> {
            Ok(())
        }

        fn delete(
            &self,
            _key: SecretKey,
        ) -> Result<maos_domain::ports::SecretDeleteStatus, maos_domain::ports::SecretStoreError>
        {
            Ok(maos_domain::ports::SecretDeleteStatus::Absent)
        }

        fn is_healthy(&self) -> bool {
            false
        }
    }

    #[test]
    fn credential_store_failures_degrade_to_unconfigured() {
        let result = OpenAiProvider::new(
            std::sync::Arc::new(MockTransport(Vec::new())),
            "https://example.test".to_string(),
            "test-model".to_string(),
            Some(std::sync::Arc::new(ErrorSecretStore)),
        );
        assert!(matches!(result, Err(ProviderError::Unconfigured)));
    }

    fn sample_request() -> InferenceRequest {
        InferenceRequest::new(
            42,
            maos_domain::invariants::i1::CapabilityToken::new(
                maos_domain::invariants::i1::TokenId::ZERO,
                42,
                0,
                [0u8; 64],
            ),
            "Hello, world!".into(),
            InferenceOptions {
                max_tokens: 100,
                temperature: Some(0.5),
                model_id: None,
            },
            None,
            vec![],
        )
    }

    #[test]
    fn request_body_has_expected_shape() {
        let req = sample_request();
        let body = build_openai_request_body(&req, "gpt-4o-mini", &Dialect::Plain);
        assert_eq!(body["model"], "gpt-4o-mini");
        assert_eq!(body["max_tokens"], 100);
        assert_eq!(body["temperature"], 0.5);
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["role"], "user");
        assert_eq!(messages[0]["content"], "Hello, world!");
    }

    #[test]
    fn parse_successful_response() {
        let json = serde_json::json!({
            "choices": [{ "message": { "content": "Greetings!" }, "finish_reason": "stop" }],
            "model": "gpt-4o-mini",
            "usage": { "prompt_tokens": 5, "completion_tokens": 10 }
        });
        let resp = parse_openai_response(&json, "https://api.openai.com", "openai").unwrap();
        assert_eq!(resp.text, "Greetings!");
        assert!(matches!(resp.stop_reason, StopReason::StopSequence));
        assert_eq!(resp.usage.input_tokens, 5);
        assert_eq!(resp.usage.output_tokens, 10);
        assert_eq!(resp.provider_attribution.provider_id, "openai");
    }

    #[test]
    fn parse_max_tokens_stop_reason() {
        let json = serde_json::json!({
            "choices": [{ "message": { "content": "truncated" }, "finish_reason": "length" }],
            "model": "gpt-4o-mini",
            "usage": { "prompt_tokens": 1, "completion_tokens": 2 }
        });
        let resp = parse_openai_response(&json, "https://api.openai.com", "openai").unwrap();
        assert!(matches!(resp.stop_reason, StopReason::MaxTokens));
    }

    #[test]
    fn parse_provider_stop_reason() {
        let json = serde_json::json!({
            "choices": [{ "message": { "content": "filtered" }, "finish_reason": "content_filter" }],
            "model": "gpt-4o-mini",
            "usage": { "prompt_tokens": 1, "completion_tokens": 1 }
        });
        let resp = parse_openai_response(&json, "https://api.openai.com", "openai").unwrap();
        assert!(
            matches!(resp.stop_reason, StopReason::ProviderStop(ref s) if s == "content_filter")
        );
    }

    #[test]
    fn parse_missing_usage_is_refused() {
        let json = serde_json::json!({
            "choices": [{ "message": { "content": "text" }, "finish_reason": "stop" }],
            "model": "gpt-4o-mini"
        });
        assert!(matches!(
            parse_openai_response(&json, "https://api.openai.com", "openai"),
            Err(ProviderError::Serde(_))
        ));
    }

    #[test]
    fn provider_round_trip_with_mock_transport() {
        let response_json = serde_json::json!({
            "choices": [{ "message": { "content": "Mock reply" }, "finish_reason": "stop" }],
            "model": "gpt-4o-mini",
            "usage": { "prompt_tokens": 3, "completion_tokens": 4 }
        });
        let transport =
            std::sync::Arc::new(MockTransport(serde_json::to_vec(&response_json).unwrap()));
        let provider = OpenAiProvider::with_api_key(
            transport,
            "https://api.openai.com".into(),
            "gpt-4o-mini".into(),
            "fake-key".into(),
        )
        .unwrap();
        let req = sample_request();
        let resp = provider.complete(&req).unwrap();
        assert_eq!(resp.text, "Mock reply");
    }

    #[test]
    fn provider_missing_api_key_is_unconfigured() {
        let transport = std::sync::Arc::new(MockTransport(vec![]));
        let result = OpenAiProvider::new(
            transport,
            "https://api.openai.com".into(),
            "gpt-4o-mini".into(),
            None,
        );
        assert!(matches!(result, Err(ProviderError::Unconfigured)));
    }

    #[test]
    #[ignore = "requires live OpenAI API key + real transport"]
    fn openai_integration() {
        let response_json = serde_json::json!({
            "choices": [{ "message": { "content": "Live reply placeholder" }, "finish_reason": "stop" }],
            "model": "gpt-4o-mini",
            "usage": { "prompt_tokens": 1, "completion_tokens": 1 }
        });
        let transport =
            std::sync::Arc::new(MockTransport(serde_json::to_vec(&response_json).unwrap()));
        let key = std::env::var("MAOS_OPENAI_API_KEY").expect("MAOS_OPENAI_API_KEY must be set");
        let provider = OpenAiProvider::new(
            transport,
            "https://api.openai.com".into(),
            "gpt-4o-mini".into(),
            Some(std::sync::Arc::new(StaticSecretStore(key))),
        )
        .expect("MAOS_OPENAI_API_KEY must be set");
        let req = sample_request();
        let resp = provider.complete(&req).expect("call should succeed");
        assert!(!resp.text.is_empty());
    }

    #[test]
    fn thinking_aware_sampling_openai_records_an_effort_it_cannot_carry() {
        use crate::provider::test_support::{captured, published, request, Canned};
        use maos_domain::ports::inference::{
            Degradation, Effort, ReasoningIntent, ThinkingApplied, Unsatisfiable,
        };
        let transport = Canned::new(
            &serde_json::json!({"model":"gpt-4o-mini","choices":[{"message":{"content":"ok"},"finish_reason":"stop"}],"usage":{"prompt_tokens":1,"completion_tokens":1}}),
        );
        let provider = OpenAiProvider::with_api_key(
            transport.clone(),
            "https://api.openai.com".into(),
            "gpt-4o-mini".into(),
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
            sent["temperature"], 0.0,
            "gpt-4o-mini: the wire keeps the caller's temperature"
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
                panic!("gpt-4o-mini: an effort it cannot carry must be refused under Refuse");
            };
            assert!(!message.contains("gpt-4o-mini") && message.contains("effort_not_carried"));
            assert!(!message.contains("PROMPT-TEXT-MARKER"), "{message}");
        }
        assert_eq!(transport.calls(), 1, "only the degrading request was sent");
    }
}
