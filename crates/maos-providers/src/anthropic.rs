//! Anthropic Messages API provider driver.
//!
//! Translates `InferenceRequest` / `InferenceResponse` to/from the Anthropic
//! REST wire format. The Anthropic JSON shapes never escape this module.
//!
//! Secret-store-gated: the injected store must carry an Anthropic credential;
//! otherwise construction returns `ProviderError::Unconfigured`.

use maos_domain::ports::inference::{
    Applied, AppliedSettings, Determinism, InferenceRequest, InferenceResponse,
    ProviderAttribution, ReasoningIntent, SamplingApplied, StopReason, ThinkingApplied, TokenUsage,
};
use maos_domain::ports::{IoSubsystemPort, SecretKey, SecretStore};

use crate::model_wire::WirePolicy;
use crate::provider::{Provider, ProviderError};

/// Anthropic provider driver.
pub struct AnthropicProvider {
    api_key: String,
    endpoint_url: String,
    model_id: Option<String>,
    transport: std::sync::Arc<dyn IoSubsystemPort>,
}

impl AnthropicProvider {
    /// Create an Anthropic provider from an injected secret store.
    pub fn new(
        transport: std::sync::Arc<dyn IoSubsystemPort>,
        endpoint_url: String,
        model_id: String,
        secret_store: Option<std::sync::Arc<dyn SecretStore>>,
    ) -> Result<Self, ProviderError> {
        Self::new_with_default(transport, endpoint_url, Some(model_id), secret_store)
    }

    /// As [`Self::new`], with an optional configured default model: without
    /// one, only a request pinning `options.model_id` is served.
    pub fn new_with_default(
        transport: std::sync::Arc<dyn IoSubsystemPort>,
        endpoint_url: String,
        model_id: Option<String>,
        secret_store: Option<std::sync::Arc<dyn SecretStore>>,
    ) -> Result<Self, ProviderError> {
        let Some(secret_store) = secret_store else {
            return Err(ProviderError::Unconfigured);
        };
        let api_key = secret_store
            .get(SecretKey::AnthropicApiKey)
            // Story 16-4 review — a credential-store `get` failure is NOT a
            // transport failure: the fallback store has already journaled the
            // store-level telemetry, and the composition root degrades to a
            // provider-less boot instead of exiting 78.
            .map_err(|_| ProviderError::Unconfigured)?
            .filter(|key| !key.is_empty())
            .ok_or(ProviderError::Unconfigured)?;
        Self::build(transport, endpoint_url, model_id, api_key)
    }

    /// Create from an explicit API key (for tests).
    #[doc(hidden)]
    pub fn with_api_key(
        transport: std::sync::Arc<dyn IoSubsystemPort>,
        endpoint_url: String,
        model_id: String,
        api_key: String,
    ) -> Result<Self, ProviderError> {
        Self::build(transport, endpoint_url, Some(model_id), api_key)
    }

    fn build(
        transport: std::sync::Arc<dyn IoSubsystemPort>,
        endpoint_url: String,
        model_id: Option<String>,
        api_key: String,
    ) -> Result<Self, ProviderError> {
        crate::provider::validate_api_key(SecretKey::AnthropicApiKey, &api_key)?;
        Ok(Self {
            api_key,
            endpoint_url,
            model_id,
            transport,
        })
    }
}

impl AnthropicProvider {
    /// Story 18-3 (R3): a request pinning `options.model_id` (the eval
    /// judge) is served — and attributed — by that model; else the
    /// configured default. No pin and no default is `Unconfigured`.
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
        policy: WirePolicy,
    ) -> Result<crate::provider::Wire, ProviderError> {
        let (body, applied) = build_request_body(req, model_id, policy);

        let url = format!("{}/v1/messages", self.endpoint_url);
        // A non-2xx is a typed rejection carrying Anthropic's own
        // `{"type":"error","error":{"type","message"}}` — never a bare status.
        let reply = crate::provider::post_exchange(
            &*self.transport,
            &url,
            &body,
            &[
                ("x-api-key", &self.api_key),
                ("anthropic-version", "2023-06-01"),
                ("content-type", "application/json"),
            ],
            "retry-after",
        )?;

        let json = crate::provider::parse_body(&reply.body)?;
        let mut response = parse_response(&json, &self.endpoint_url)?;
        response.applied = Applied::Recorded(applied);
        crate::provider::redact_model_credential(&mut response, &self.api_key);
        Ok(crate::provider::Wire {
            response,
            json,
            header: reply.header,
        })
    }
}

impl Provider for AnthropicProvider {
    fn credential_fingerprint(&self) -> u64 {
        crate::rate_limit::fingerprint_credential(&self.api_key)
    }

    fn complete(&self, req: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
        let model_id = self.model(req)?;
        let policy = crate::provider::validate_request_model(
            req,
            "anthropic",
            model_id,
            Some(&self.api_key),
        )?;
        let wire = self.exchange(req, model_id, policy)?;
        crate::provider::finish_live(req, model_id, wire.response)
    }

    /// A safe configured endpoint; no further constraint on the request.
    fn check_recording(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        crate::provider::validate_request_model(
            req,
            "anthropic",
            self.model(req)?,
            Some(&self.api_key),
        )?;
        crate::provider::validate_receipt_endpoint(&self.endpoint_url)
    }

    /// Receipt: the Messages API body `id`; the served `model` must equal the
    /// requested pin exactly.
    fn complete_recorded(
        &self,
        req: &InferenceRequest,
    ) -> Result<crate::provider::RecordedCompletion, ProviderError> {
        let model_id = self.model(req)?;
        let policy = crate::provider::validate_request_model(
            req,
            "anthropic",
            model_id,
            Some(&self.api_key),
        )?;
        crate::provider::validate_receipt_endpoint(&self.endpoint_url)?;
        let wire = self.exchange(req, model_id, policy)?;
        crate::provider::recorded(
            wire.response,
            model_id,
            wire.json.get("id").and_then(|i| i.as_str()),
        )
    }
}

/// The sampling and thinking fields the Anthropic body carries for a model,
/// from the reviewed model profiles. `temperature` is the requested value or
/// `None` when the model rejects sampling parameters (callers recording a
/// judge's provenance read it to stay truthful); `thinking` is the documented
/// `thinking.type` that answers without up-front thinking.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnthropicBodyOptions {
    /// Temperature actually sent, if any.
    pub temperature: Option<f32>,
    /// `thinking.type` sent, if any.
    pub thinking: Option<&'static str>,
}

/// Resolve what the request body carries for `model` given the requested
/// `temperature` and default intent; `Ok(None)` when no profile covers `model`.
pub fn resolve_body_options(
    model: &str,
    temperature: Option<f32>,
) -> Result<Option<AnthropicBodyOptions>, ProviderError> {
    Ok(
        crate::model_wire::policy("anthropic", model)?.map(|policy| {
            body_options(
                policy,
                temperature,
                ReasoningIntent::ProviderDefault,
                Determinism::Unspecified,
            )
            .0
        }),
    )
}

/// The single policy-to-body conversion shared by the request path and
/// [`resolve_body_options`], with the settings it records.
///
/// - `ReasoningIntent::Off` sends the model's documented off value when it has
///   one (`Off`, or `Reduced` for an up-front-only switch); the default intent
///   sends the profile's default-emitted off value, recorded the same way;
///   `Low`/`Medium`/`High` leave native thinking alone (`Default`).
/// - `PreferGreedy` without a temperature asks for `0.0`. A requested
///   temperature is omitted when the model rejects sampling, or accepts it only
///   while thinking is off and thinking is on (the model thinks by default and
///   no off value goes on the wire).
fn body_options(
    policy: WirePolicy,
    temperature: Option<f32>,
    reasoning: ReasoningIntent,
    determinism: Determinism,
) -> (AnthropicBodyOptions, AppliedSettings) {
    let switch = if reasoning == ReasoningIntent::Off
        || (reasoning == ReasoningIntent::ProviderDefault && policy.thinking.is_some())
    {
        policy.off
    } else {
        None
    };
    let thinking_on = policy.default_on && switch.is_none_or(|(_, reduced)| reduced);
    let requested = temperature.or((determinism == Determinism::PreferGreedy).then_some(0.0));
    let sent =
        requested.filter(|_| policy.sampling && !(policy.sampling_unless_thinking && thinking_on));
    let options = AnthropicBodyOptions {
        temperature: sent,
        thinking: switch.map(|(value, _)| value),
    };
    let applied = AppliedSettings {
        sampling: if sent.is_some() {
            SamplingApplied::Sent
        } else {
            SamplingApplied::Omitted
        },
        thinking: match switch {
            Some((_, true)) => ThinkingApplied::Reduced,
            Some((_, false)) => ThinkingApplied::Off,
            None => ThinkingApplied::Default,
        },
    };
    (options, applied)
}

/// Build the Anthropic Messages API request body.
fn build_request_body(
    req: &InferenceRequest,
    model_id: &str,
    policy: WirePolicy,
) -> (serde_json::Value, AppliedSettings) {
    let mut body = serde_json::json!({
        "model": model_id,
        "max_tokens": req.options.max_tokens,
        "messages": [
            { "role": "user", "content": req.prompt }
        ]
    });
    let (options, applied) = body_options(
        policy,
        req.options.temperature,
        req.options.reasoning,
        req.options.determinism,
    );
    if let Some(t) = options.temperature {
        body["temperature"] = serde_json::json!(t);
    }
    if let Some(kind) = options.thinking {
        body["thinking"] = serde_json::json!({ "type": kind });
    }
    (body, applied)
}

/// Parse the Anthropic Messages API response into `InferenceResponse`.
///
/// The answer is the concatenation of the `text` blocks: models that think by
/// default lead with `thinking` / `redacted_thinking` blocks, so position says
/// nothing. A response with no `text` block (e.g. `max_tokens` spent on
/// thinking) is a malformed response naming the block types it did carry,
/// except thinking-only content cut by `max_tokens`: that is an `Ok` empty
/// reply, so the caller accounts for the tokens it spent.
fn parse_response(
    json: &serde_json::Value,
    endpoint_url: &str,
) -> Result<InferenceResponse, ProviderError> {
    let blocks = json
        .get("content")
        .and_then(|c| c.as_array())
        .ok_or_else(|| ProviderError::Serde("missing content array".into()))?;
    fn kind(block: &serde_json::Value) -> &str {
        block.get("type").and_then(|t| t.as_str()).unwrap_or("?")
    }
    let mut texts: Vec<&str> = Vec::new();
    for block in blocks.iter().filter(|b| kind(b) == "text") {
        match block.get("text").and_then(|t| t.as_str()) {
            Some(text) => texts.push(text),
            None => return Err(ProviderError::Serde("malformed text content block".into())),
        }
    }
    let payload = |b: &serde_json::Value, key: &str| b.get(key).is_some_and(|v| v.is_string());
    let thinking_only = !blocks.is_empty()
        && blocks.iter().all(|b| match kind(b) {
            "thinking" => payload(b, "thinking") && payload(b, "signature"),
            "redacted_thinking" => payload(b, "data"),
            _ => false,
        });
    let capped = json.get("stop_reason").and_then(|s| s.as_str()) == Some("max_tokens");
    if texts.is_empty() && !(thinking_only && capped) {
        let seen: Vec<&str> = blocks.iter().map(kind).collect();
        let stop = &json["stop_reason"];
        let message = format!("no text content block (block types: {seen:?}, stop_reason: {stop})");
        return Err(ProviderError::Serde(message));
    }

    let stop_reason = json
        .get("stop_reason")
        .and_then(|s| s.as_str())
        .map(|s| match s {
            "max_tokens" => StopReason::MaxTokens,
            "end_turn" => StopReason::StopSequence,
            other => StopReason::ProviderStop(other.into()),
        })
        .unwrap_or(StopReason::StopSequence);

    // Fail closed (NFR-Cost-1): a missing, non-integer or > u32 count is a
    // typed malformed-response error, never a silent 0-token cost frame.
    // `output_tokens` is the vendor's inclusive billed total (thinking included).
    let usage = json.get("usage");
    let input_tokens = crate::provider::usage_count(usage, "input_tokens")?;
    let output_tokens = crate::provider::usage_count(usage, "output_tokens")?;
    let reasoning_tokens =
        crate::provider::usage_breakdown(usage, &["output_tokens_details", "thinking_tokens"])?;
    crate::provider::check_breakdown_subset(reasoning_tokens, output_tokens)?;

    // Attribute the call to the model the Messages API says SERVED it (the
    // response's `model`), by exact id and never the one asked for: absent or
    // unusable is unattributed (`None`).
    // Anthropic ids keep their stricter `[A-Za-z0-9._-]{1,128}` contract on top
    // of the shared normalization.
    let served = crate::provider::returned_model(json.get("model")).filter(|m| is_model_token(m));
    Ok(InferenceResponse {
        text: texts.concat(),
        stop_reason,
        usage: TokenUsage {
            input_tokens,
            output_tokens,
            reasoning_tokens,
        },
        provider_attribution: ProviderAttribution {
            provider_id: "anthropic".into(),
            endpoint_url: endpoint_url.into(),
            model_id: served,
        },
        applied: Applied::Unrecorded,
    })
}

/// An Anthropic model id: `[A-Za-z0-9._-]{1,128}`.
fn is_model_token(model: &str) -> bool {
    (1..=128).contains(&model.len())
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use maos_domain::ports::inference::InferenceOptions;
    use maos_domain::ports::io_subsystem::IoError;

    /// Mock transport that returns canned bytes.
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
        let result = AnthropicProvider::new(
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
                ..Default::default()
            },
            None,
            vec![],
        )
    }

    #[test]
    fn request_body_has_expected_shape() {
        let req = sample_request();
        let policy = crate::model_wire::policy("anthropic", "claude-haiku-4-5")
            .unwrap()
            .unwrap();
        let (body, applied) = build_request_body(&req, "claude-haiku-4-5", policy);
        assert_eq!(
            applied,
            AppliedSettings {
                sampling: SamplingApplied::Sent,
                thinking: ThinkingApplied::Default,
            }
        );
        assert_eq!(body["model"], "claude-haiku-4-5");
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
            "model": "claude-haiku-4-5",
            "content": [{ "type": "text", "text": "Greetings!" }],
            "stop_reason": "end_turn",
            "usage": { "input_tokens": 5, "output_tokens": 10 }
        });
        let resp = parse_response(&json, "https://api.anthropic.com").unwrap();
        assert_eq!(resp.text, "Greetings!");
        assert!(matches!(resp.stop_reason, StopReason::StopSequence));
        assert_eq!(resp.usage.input_tokens, 5);
        assert_eq!(resp.usage.output_tokens, 10);
        assert_eq!(resp.provider_attribution.provider_id, "anthropic");
    }

    #[test]
    fn parse_max_tokens_stop_reason() {
        let json = serde_json::json!({
            "model": "claude-haiku-4-5",
            "content": [{ "type": "text", "text": "truncated" }],
            "stop_reason": "max_tokens",
            "usage": { "input_tokens": 1, "output_tokens": 2 }
        });
        let resp = parse_response(&json, "https://api.anthropic.com").unwrap();
        assert!(matches!(resp.stop_reason, StopReason::MaxTokens));
    }

    #[test]
    fn provider_round_trip_with_mock_transport() {
        let response_json = serde_json::json!({
            "model": "claude-haiku-4-5",
            "content": [{ "type": "text", "text": "Mock reply" }],
            "stop_reason": "end_turn",
            "usage": { "input_tokens": 3, "output_tokens": 4 }
        });
        let transport =
            std::sync::Arc::new(MockTransport(serde_json::to_vec(&response_json).unwrap()));
        let provider = AnthropicProvider::with_api_key(
            transport,
            "https://api.anthropic.com".into(),
            "claude-haiku-4-5".into(),
            "fake-key".into(),
        )
        .unwrap();
        let req = sample_request();
        let resp = provider.complete(&req).unwrap();
        assert_eq!(resp.text, "Mock reply");
    }

    #[test]
    fn request_model_id_overrides_the_configured_model() {
        let response_json = serde_json::json!({
            "model": "claude-sonnet-5-5",
            "content": [{ "type": "text", "text": "faithful" }],
            "stop_reason": "end_turn",
            "usage": { "input_tokens": 3, "output_tokens": 1 }
        });
        let transport =
            std::sync::Arc::new(MockTransport(serde_json::to_vec(&response_json).unwrap()));
        let provider = AnthropicProvider::with_api_key(
            transport,
            "https://api.anthropic.com".into(),
            "claude-haiku-4-5".into(),
            "fake-key".into(),
        )
        .unwrap();
        let mut req = sample_request();
        req.options.model_id = Some("claude-sonnet-5-5".into());
        assert_eq!(
            build_request_body(
                &req,
                req.options.model_id.as_deref().unwrap(),
                crate::model_wire::policy("anthropic", "claude-sonnet-5-5")
                    .unwrap()
                    .unwrap()
            )
            .0["model"],
            "claude-sonnet-5-5"
        );
        let resp = provider.complete(&req).unwrap();
        assert_eq!(
            resp.provider_attribution.model_id.as_deref(),
            Some("claude-sonnet-5-5")
        );
        // The configured model, as the API names it in its own response.
        let haiku = serde_json::json!({
            "model": "claude-haiku-4-5",
            "content": [{ "type": "text", "text": "faithful" }],
            "stop_reason": "end_turn",
            "usage": { "input_tokens": 3, "output_tokens": 1 }
        });
        let provider = AnthropicProvider::with_api_key(
            std::sync::Arc::new(MockTransport(serde_json::to_vec(&haiku).unwrap())),
            "https://api.anthropic.com".into(),
            "claude-haiku-4-5".into(),
            "fake-key".into(),
        )
        .unwrap();
        let resp = provider.complete(&sample_request()).unwrap();
        assert_eq!(
            resp.provider_attribution.model_id.as_deref(),
            Some("claude-haiku-4-5")
        );
    }

    #[test]
    fn provider_missing_api_key_is_unconfigured() {
        let transport = std::sync::Arc::new(MockTransport(vec![]));
        let result = AnthropicProvider::new(
            transport,
            "https://api.anthropic.com".into(),
            "claude-haiku-4-5".into(),
            None,
        );
        assert!(matches!(result, Err(ProviderError::Unconfigured)));
    }

    /// Integration smoke test — requires `MAOS_ANTHROPIC_API_KEY` AND
    /// a real HTTP transport. Run with:
    ///   `cargo test -p maos-providers -- --ignored anthropic_integration`
    /// NOTE: This test currently uses MockTransport; replace with a real
    /// IoSubsystemPort adapter when a non-circular dependency path exists.
    #[test]
    #[ignore = "requires live Anthropic API key + real transport (currently scaffold)"]
    fn anthropic_integration() {
        let response_json = serde_json::json!({
            "model": "claude-haiku-4-5",
            "content": [{ "type": "text", "text": "Live reply placeholder" }],
            "stop_reason": "end_turn",
            "usage": { "input_tokens": 1, "output_tokens": 1 }
        });
        let transport =
            std::sync::Arc::new(MockTransport(serde_json::to_vec(&response_json).unwrap()));
        let key =
            std::env::var("MAOS_ANTHROPIC_API_KEY").expect("MAOS_ANTHROPIC_API_KEY must be set");
        let provider = AnthropicProvider::new(
            transport,
            "https://api.anthropic.com".into(),
            "claude-haiku-4-5".into(),
            Some(std::sync::Arc::new(StaticSecretStore(key))),
        )
        .expect("MAOS_ANTHROPIC_API_KEY must be set");
        let req = sample_request();
        let resp = provider.complete(&req).expect("call should succeed");
        assert!(!resp.text.is_empty());
    }

    fn policy_of(
        sampling: bool,
        unless_thinking: bool,
        default_on: bool,
        off: Option<(&'static str, bool)>,
        emit: bool,
    ) -> WirePolicy {
        WirePolicy {
            sampling,
            thinking: if emit { off.map(|(v, _)| v) } else { None },
            sampling_unless_thinking: unless_thinking,
            default_on,
            off,
        }
    }

    fn settings(sampling: SamplingApplied, thinking: ThinkingApplied) -> AppliedSettings {
        AppliedSettings { sampling, thinking }
    }

    fn body_for(
        model: &str,
        temperature: Option<f32>,
        reasoning: ReasoningIntent,
        determinism: Determinism,
    ) -> (serde_json::Value, AppliedSettings) {
        let mut req = sample_request();
        req.options.temperature = temperature;
        req.options.reasoning = reasoning;
        req.options.determinism = determinism;
        let policy = crate::model_wire::policy("anthropic", model)
            .unwrap()
            .unwrap();
        build_request_body(&req, model, policy)
    }

    #[test]
    fn thinking_aware_sampling() {
        use Determinism::{PreferGreedy, Unspecified};
        use ReasoningIntent::{High, Off, ProviderDefault};
        use SamplingApplied::{Omitted, Sent};
        use ThinkingApplied::{Default as Dflt, Off as Disabled, Reduced};

        // Default intent changes nothing: a model that accepts sampling keeps
        // the requested temperature and no thinking field.
        let (body, applied) = body_for("claude-haiku-4-5", Some(0.5), ProviderDefault, Unspecified);
        assert_eq!(body["temperature"], 0.5);
        assert!(body.get("thinking").is_none());
        assert_eq!(applied, settings(Sent, Dflt));
        // Intent levels without a wire knob are recorded as the default.
        let (body, applied) = body_for("claude-haiku-4-5", None, High, Unspecified);
        assert!(body.get("temperature").is_none() && body.get("thinking").is_none());
        assert_eq!(applied, settings(Omitted, Dflt));

        // Greedy on a model that accepts sampling asks for temperature 0.
        let (body, applied) = body_for("claude-haiku-4-5", None, ProviderDefault, PreferGreedy);
        assert_eq!(body["temperature"], 0.0);
        assert_eq!(applied, settings(Sent, Dflt));
        // An explicit temperature wins over the greedy default.
        let (body, _) = body_for(
            "claude-haiku-4-5",
            Some(0.25),
            ProviderDefault,
            PreferGreedy,
        );
        assert_eq!(body["temperature"], 0.25);

        // A model that rejects sampling gets none, and says so.
        let (body, applied) = body_for("claude-opus-5", Some(0.5), ProviderDefault, PreferGreedy);
        assert!(body.get("temperature").is_none());
        assert_eq!(applied, settings(Omitted, Dflt));

        // Off maps to the documented off value where the model allows it.
        let (body, applied) = body_for("claude-opus-5", None, Off, Unspecified);
        assert_eq!(body["thinking"]["type"], "disabled");
        assert_eq!(applied, settings(Omitted, Disabled));
        let (body, applied) = body_for("claude-haiku-4-5", Some(0.5), Off, Unspecified);
        assert_eq!(body["thinking"]["type"], "disabled");
        assert_eq!(body["temperature"], 0.5);
        assert_eq!(applied, settings(Sent, Disabled));
        // The profile's default-emitted off value is recorded as sent.
        let (body, applied) = body_for("claude-haiku-5-5", None, ProviderDefault, Unspecified);
        assert_eq!(body["thinking"]["type"], "disabled");
        assert_eq!(applied, settings(Omitted, Disabled));
        // A limited switch is Reduced, never Off.
        let (body, applied) = body_for("claude-sonnet-5-5", None, ProviderDefault, Unspecified);
        assert_eq!(body["thinking"]["type"], "between_tools");
        assert_eq!(applied, settings(Omitted, Reduced));
        let (_, applied) = body_for("claude-sonnet-5-5", None, Off, Unspecified);
        assert_eq!(applied, settings(Omitted, Reduced));
        // Other intent levels leave native thinking alone, even where the
        // profile emits an off value by default.
        for level in [ReasoningIntent::Low, ReasoningIntent::Medium, High] {
            for model in ["claude-haiku-5-5", "claude-sonnet-5-5"] {
                let (body, applied) = body_for(model, None, level, Unspecified);
                assert!(body.get("thinking").is_none(), "{model} {level:?}");
                assert_eq!(applied, settings(Omitted, Dflt));
            }
        }
        // No off switch: nothing is sent and nothing is claimed.
        let (body, applied) = body_for("claude-opus-5-5", None, Off, Unspecified);
        assert!(body.get("thinking").is_none());
        assert_eq!(applied, settings(Omitted, Dflt));

        // Sampling accepted only while thinking is off, on a model that thinks
        // by default: greedy and explicit temperatures are omitted ...
        let thinks = policy_of(true, true, true, Some(("disabled", false)), false);
        let (options, applied) = body_options(thinks, Some(0.7), ProviderDefault, Unspecified);
        assert_eq!(options.temperature, None);
        assert_eq!(applied, settings(Omitted, Dflt));
        let (options, applied) = body_options(thinks, None, ProviderDefault, PreferGreedy);
        assert_eq!(options.temperature, None);
        assert_eq!(applied, settings(Omitted, Dflt));
        // ... unless thinking is switched off on the wire.
        let (options, applied) = body_options(thinks, None, Off, PreferGreedy);
        assert_eq!(options.temperature, Some(0.0));
        assert_eq!(options.thinking, Some("disabled"));
        assert_eq!(applied, settings(Sent, Disabled));
        // A reduced switch still thinks, so sampling stays omitted.
        let limited = policy_of(true, true, true, Some(("between_tools", true)), true);
        let (options, applied) = body_options(limited, Some(0.7), ProviderDefault, Unspecified);
        assert_eq!(options.temperature, None);
        assert_eq!(applied, settings(Omitted, Reduced));
        // A model that does not think by default keeps its temperature.
        let quiet = policy_of(true, true, false, Some(("disabled", false)), false);
        let (options, applied) = body_options(quiet, Some(0.7), ProviderDefault, Unspecified);
        assert_eq!(options.temperature, Some(0.7));
        assert_eq!(applied, settings(Sent, Dflt));
    }

    fn thinking_reply(kind: &str, stop: &str, usage: serde_json::Value) -> serde_json::Value {
        let block = if kind == "redacted_thinking" {
            serde_json::json!({ "type": "redacted_thinking", "data": "opaque" })
        } else {
            serde_json::json!({ "type": "thinking", "thinking": "hmm", "signature": "s" })
        };
        serde_json::json!({
            "model": "claude-haiku-5-5",
            "content": [block],
            "stop_reason": stop,
            "usage": usage
        })
    }

    #[test]
    fn thinking_only_incomplete_preserves_usage() {
        use maos_domain::ports::inference::ReplyOutcome;
        let url = "https://api.anthropic.com";
        for kind in ["thinking", "redacted_thinking"] {
            let json = thinking_reply(
                kind,
                "max_tokens",
                serde_json::json!({
                    "input_tokens": 11,
                    "output_tokens": 64,
                    "output_tokens_details": { "thinking_tokens": 60 }
                }),
            );
            let resp = parse_response(&json, url).unwrap();
            assert_eq!(resp.text, "");
            assert_eq!(resp.stop_reason, StopReason::MaxTokens);
            assert_eq!(
                resp.usage,
                TokenUsage {
                    input_tokens: 11,
                    output_tokens: 64,
                    reasoning_tokens: Some(60)
                }
            );
            assert_eq!(resp.outcome(), ReplyOutcome::EmptyIncomplete);
            assert_eq!(resp.applied, Applied::Unrecorded);
        }

        // Absent breakdown is None; an explicit zero is Some(0).
        let usage = |details: Option<serde_json::Value>| {
            let mut u = serde_json::json!({ "input_tokens": 1, "output_tokens": 2 });
            if let Some(d) = details {
                u["output_tokens_details"] = d;
            }
            u
        };
        let absent =
            parse_response(&thinking_reply("thinking", "max_tokens", usage(None)), url).unwrap();
        assert_eq!(absent.usage.reasoning_tokens, None);
        let empty_details = parse_response(
            &thinking_reply("thinking", "max_tokens", usage(Some(serde_json::json!({})))),
            url,
        )
        .unwrap();
        assert_eq!(empty_details.usage.reasoning_tokens, None);
        let zero = parse_response(
            &thinking_reply(
                "thinking",
                "max_tokens",
                usage(Some(serde_json::json!({ "thinking_tokens": 0 }))),
            ),
            url,
        )
        .unwrap();
        assert_eq!(zero.usage.reasoning_tokens, Some(0));
        assert_eq!(zero.usage.output_tokens, 2);

        // A present but invalid breakdown is refused like the other counts.
        for bad in [
            serde_json::json!("7"),
            serde_json::json!(-1),
            serde_json::json!(1.5),
            serde_json::json!(4_294_967_296_u64),
        ] {
            let json = thinking_reply(
                "thinking",
                "max_tokens",
                usage(Some(serde_json::json!({ "thinking_tokens": bad }))),
            );
            assert!(
                matches!(parse_response(&json, url), Err(ProviderError::Serde(_))),
                "{bad}"
            );
        }
        let json = thinking_reply(
            "thinking",
            "max_tokens",
            usage(Some(serde_json::json!("x"))),
        );
        assert!(matches!(
            parse_response(&json, url),
            Err(ProviderError::Serde(_))
        ));

        // Thinking-only content is an error unless the cap was spent.
        for stop in ["end_turn", "stop_sequence"] {
            let json = thinking_reply("thinking", stop, usage(None));
            assert!(
                matches!(parse_response(&json, url), Err(ProviderError::Serde(_))),
                "{stop}"
            );
        }
        // A thinking block without its payload is not a thinking-only reply.
        for block in [
            serde_json::json!({ "type": "thinking", "signature": "s" }),
            serde_json::json!({ "type": "thinking", "thinking": "hmm" }),
            serde_json::json!({ "type": "thinking", "thinking": 1, "signature": "s" }),
            serde_json::json!({ "type": "redacted_thinking" }),
            serde_json::json!({ "type": "redacted_thinking", "data": null }),
        ] {
            let json = serde_json::json!({
                "content": [block], "stop_reason": "max_tokens", "usage": usage(None)
            });
            assert!(
                matches!(parse_response(&json, url), Err(ProviderError::Serde(_))),
                "{block}"
            );
        }
        // Malformed content stays an error at the cap.
        for content in [
            serde_json::json!("oops"),
            serde_json::json!([]),
            serde_json::json!([{ "type": "text" }]),
            serde_json::json!([{ "type": "thinking" }, { "type": "text", "text": 3 }]),
            serde_json::json!([{ "type": "tool_use" }]),
        ] {
            let json = serde_json::json!({
                "content": content, "stop_reason": "max_tokens", "usage": usage(None)
            });
            assert!(
                matches!(parse_response(&json, url), Err(ProviderError::Serde(_))),
                "{content}"
            );
        }
        let json = serde_json::json!({ "stop_reason": "max_tokens", "usage": usage(None) });
        assert!(matches!(
            parse_response(&json, url),
            Err(ProviderError::Serde(m)) if m == "missing content array"
        ));

        // Partial text at the cap is unchanged.
        let json = serde_json::json!({
            "content": [
                { "type": "thinking", "thinking": "hmm", "signature": "s" },
                { "type": "text", "text": "par" }
            ],
            "stop_reason": "max_tokens",
            "usage": usage(None)
        });
        let partial = parse_response(&json, url).unwrap();
        assert_eq!(partial.text, "par");
        assert_eq!(partial.outcome(), ReplyOutcome::PartialIncomplete);

        // The live path returns the same Ok reply and records what it sent.
        let reply = thinking_reply("thinking", "max_tokens", usage(None));
        let provider = AnthropicProvider::with_api_key(
            std::sync::Arc::new(MockTransport(serde_json::to_vec(&reply).unwrap())),
            url.into(),
            "claude-haiku-5-5".into(),
            "fake-key".into(),
        )
        .unwrap();
        let resp = provider.complete(&sample_request()).unwrap();
        assert_eq!(resp.text, "");
        assert_eq!(resp.usage.output_tokens, 2);
        assert_eq!(
            resp.applied,
            Applied::Recorded(settings(SamplingApplied::Omitted, ThinkingApplied::Off))
        );
    }

    #[test]
    fn attribution_comes_from_the_response_model_not_the_request() {
        let respond = |model: Option<&str>| {
            let mut json = serde_json::json!({
                "content": [{ "type": "text", "text": "x" }],
                "stop_reason": "end_turn",
                "usage": { "input_tokens": 1, "output_tokens": 1 }
            });
            if let Some(model) = model {
                json["model"] = model.into();
            }
            parse_response(&json, "https://api.anthropic.com")
                .unwrap()
                .provider_attribution
                .model_id
        };
        assert_eq!(
            respond(Some("claude-sonnet-5-5")).as_deref(),
            Some("claude-sonnet-5-5")
        );
        // Exact equality: another snapshot of the same family is another model.
        for served in [
            "claude-sonnet-5-5-20261101",
            "claude-sonnet-5-5-99999999",
            "claude-sonnet-5-5-evil",
        ] {
            assert_eq!(respond(Some(served)).as_deref(), Some(served), "{served}");
        }
        // A snapshot request answered by another snapshot is not attributed to the request.
        let snapshot = parse_response(
            &serde_json::json!({
                "model": "claude-haiku-4-5-20260101",
                "content": [{ "type": "text", "text": "x" }],
                "usage": { "input_tokens": 1, "output_tokens": 1 }
            }),
            "https://api.anthropic.com",
        )
        .unwrap();
        assert_eq!(
            snapshot.provider_attribution.model_id.as_deref(),
            Some("claude-haiku-4-5-20260101")
        );
        // Anything outside `[A-Za-z0-9._-]{1,128}` is unattributed.
        let long = "m".repeat(129);
        for bad in [
            "",
            "claude sonnet",
            "claude-sonnet-5-5\n",
            "claude\u{0}x",
            "claude-\u{202E}5-5",
            "claude-\u{200B}5",
            "claudé",
            "a/b",
            "infer:x->y:z",
            long.as_str(),
        ] {
            assert_eq!(respond(Some(bad)), None, "{bad:?}");
        }
        assert_eq!(
            respond(Some(&"m".repeat(128))).as_deref().map(str::len),
            Some(128)
        );
        // Another model is reported as itself, never as the requested one.
        assert_eq!(
            respond(Some("claude-haiku-5-5")).as_deref(),
            Some("claude-haiku-5-5")
        );
        // No `model` in the response: unattributed, not the requested id.
        assert_eq!(respond(None), None);
    }
}
