//! Anthropic Messages API provider driver.
//!
//! Translates `InferenceRequest` / `InferenceResponse` to/from the Anthropic
//! REST wire format. The Anthropic JSON shapes never escape this module.
//!
//! Secret-store-gated: the injected store must carry an Anthropic credential;
//! otherwise construction returns `ProviderError::Unconfigured`.

use maos_domain::ports::continuation::CredentialGeneration;
use maos_domain::ports::inference::{
    AppliedParams, Degradation, Effort, InferenceRequest, InferenceResponse, ProviderAttribution,
    StopReason, ThinkingApplied, TokenUsage,
};
use maos_domain::ports::{SecretKey, SecretStore};

use crate::provider::{Provider, ProviderError};

/// Anthropic provider driver.
pub struct AnthropicProvider {
    api_key: String,
    endpoint_url: String,
    model_id: Option<String>,
    transport: maos_domain::outbound::PolicedPort,
    /// Minted when this driver loads its credential: a continuation is bound
    /// to the instance that issued it, not to the credential's bytes or to the
    /// 64-bit rate-bucket fingerprint.
    generation: Option<CredentialGeneration>,
}

impl AnthropicProvider {
    /// Create an Anthropic provider from an injected secret store.
    pub fn new(
        transport: maos_domain::outbound::PolicedPort,
        endpoint_url: String,
        model_id: String,
        secret_store: Option<std::sync::Arc<dyn SecretStore>>,
    ) -> Result<Self, ProviderError> {
        Self::new_with_default(transport, endpoint_url, Some(model_id), secret_store)
    }

    /// As [`Self::new`], with an optional configured default model: without
    /// one, only a request pinning `options.model_id` is served.
    pub fn new_with_default(
        transport: maos_domain::outbound::PolicedPort,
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
        transport: maos_domain::outbound::PolicedPort,
        endpoint_url: String,
        model_id: String,
        api_key: String,
    ) -> Result<Self, ProviderError> {
        Self::build(transport, endpoint_url, Some(model_id), api_key)
    }

    fn build(
        transport: maos_domain::outbound::PolicedPort,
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
            generation: CredentialGeneration::mint(),
        })
    }
}

impl AnthropicProvider {
    /// A request carrying continuation state is carried only on Anthropic's own
    /// plain https origin: the key and the turn's private state go nowhere
    /// else. Any other origin is refused before anything else is judged.
    fn gate(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        if req.continuation().is_none()
            || crate::tool_turn::vendor_origin(&self.endpoint_url, "api.anthropic.com")
        {
            Ok(())
        } else {
            crate::tool_turn::refuse_unsupported(req)
        }
    }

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
    ) -> Result<crate::provider::Wire, ProviderError> {
        let resolution = crate::tool_turn::unresolved(req, resolve(req, model_id))?;
        let vetted = self.vet_continuation(req, model_id, &resolution)?;
        let mut body = build_request_body(req, model_id, &resolution);
        if let Some((ctx, vetted)) = &vetted {
            crate::anthropic_tool_turn::project(&mut body, ctx, vetted);
        }
        // Wire bytes must not depend on whether `serde_json` keeps insertion
        // order (a feature other crates in the build may switch on).
        body.sort_all_objects();

        let url = format!("{}/v1/messages", self.endpoint_url);
        let headers = [
            ("x-api-key", self.api_key.as_str()),
            ("anthropic-version", crate::request_plan::API_VERSION),
            ("content-type", "application/json"),
        ];
        // The one exchange of a continuation context is claimed where it is
        // dispatched: only the claimant sends and publishes.
        let mut claim = match &vetted {
            Some((ctx, _)) => Some(crate::tool_turn::claim(ctx)?),
            None => None,
        };
        // A non-2xx is a typed rejection carrying Anthropic's own
        // `{"type":"error","error":{"type","message"}}` — never a bare status.
        // A tool turn sends private state the vendor's message may quote, so
        // its rejection keeps the status and the validated retry delay only.
        let reply = match &vetted {
            Some((ctx, vetted)) => crate::provider::post_exchange_bytes(
                &self.transport,
                &url,
                &crate::anthropic_tool_turn::encode(&body, ctx, vetted)?,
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
        let response = match &vetted {
            Some((ctx, vetted)) => crate::anthropic_tool_turn::read_reply(
                &reply.body,
                &json,
                &self.endpoint_url,
                ctx,
                vetted,
            )?
            .settle(ctx, model_id, &self.api_key)?,
            None => {
                let mut response = parse_response(&json, &self.endpoint_url)?;
                crate::provider::redact_model_credential(&mut response, &self.api_key);
                response
            }
        };
        Ok(crate::provider::Wire {
            response,
            json,
            header: reply.header,
            applied: resolution.applied,
            reasoning_tokens: None,
        })
    }
}

impl AnthropicProvider {
    /// The request's continuation state, vetted against this driver and the
    /// resolved request; `None` for a request that carries none.
    fn vet_continuation<'a>(
        &self,
        req: &'a InferenceRequest,
        model_id: &str,
        resolution: &Resolution,
    ) -> Result<
        Option<(
            &'a maos_domain::ports::continuation::ContinuationRequest,
            crate::tool_turn::Vetted,
        )>,
        ProviderError,
    > {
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
            &crate::anthropic_tool_turn::surface(
                model_id,
                resolution.applied.thinking,
                resolution.off_switch,
            ),
            crate::anthropic_tool_turn::held_calls,
        )
        .map(|vetted| Some((ctx, vetted)))
    }
}

impl Provider for AnthropicProvider {
    fn credential_fingerprint(&self) -> u64 {
        crate::rate_limit::fingerprint_credential(&self.api_key)
    }

    fn complete(&self, req: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
        self.gate(req)?;
        let model_id = crate::tool_turn::unresolved(req, self.model(req))?;
        crate::tool_turn::unresolved(
            req,
            crate::provider::validate_request_model(
                "anthropic",
                req,
                model_id,
                Some(&self.api_key),
            ),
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
        self.gate(req)?;
        let model_id = crate::tool_turn::unresolved(req, self.model(req))?;
        crate::tool_turn::unresolved(
            req,
            crate::provider::validate_request_model(
                "anthropic",
                req,
                model_id,
                Some(&self.api_key),
            ),
        )?;
        let resolution = crate::tool_turn::unresolved(req, resolve(req, model_id))?;
        self.vet_continuation(req, model_id, &resolution).map(drop)
    }

    /// A safe configured endpoint and a reasoning intent the model can honor
    /// (or degrade) as asked.
    fn check_recording(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        crate::tool_turn::refuse_recording(req)?;
        let model_id = self.model(req)?;
        crate::provider::validate_request_model("anthropic", req, model_id, Some(&self.api_key))?;
        resolve(req, model_id)?;
        crate::provider::validate_receipt_endpoint(&self.endpoint_url)
    }

    /// Receipt: the Messages API body `id`; the served `model` must equal the
    /// requested pin exactly.
    fn complete_recorded(
        &self,
        req: &InferenceRequest,
    ) -> Result<crate::provider::RecordedCompletion, ProviderError> {
        crate::tool_turn::refuse_recording(req)?;
        let model_id = self.model(req)?;
        crate::provider::validate_request_model("anthropic", req, model_id, Some(&self.api_key))?;
        crate::provider::validate_receipt_endpoint(&self.endpoint_url)?;
        let wire = self.exchange(req, model_id)?;
        crate::provider::recorded(
            wire.response,
            model_id,
            wire.json.get("id").and_then(|i| i.as_str()),
        )
    }
}

/// The reviewed facts the two resolution steps read for one model id.
#[derive(Debug, Clone, Copy)]
struct Facts {
    thinking_off: Option<&'static str>,
    thinking_off_accepted: Option<&'static str>,
    thinking_default_on: bool,
}

impl Facts {
    fn of(model_id: &str) -> Self {
        let plan = crate::request_plan::anthropic(model_id);
        Self {
            thinking_off: plan.and_then(|plan| plan.thinking_off),
            thinking_off_accepted: plan.and_then(|plan| plan.thinking_off_accepted),
            thinking_default_on: crate::request_plan::thinking_default_on(model_id),
        }
    }
}

/// The thinking state a request resolves to, and what it costs.
struct Thinking {
    state: ThinkingApplied,
    /// The `thinking.type` to send, when the state is reached by a switch.
    off_switch: Option<&'static str>,
    effort: Option<Effort>,
    degradations: Vec<Degradation>,
}

/// Step one: the thinking state, from the requested effort and the model's
/// facts. With no effort the model's own behavior stands: the off switch the
/// driver sends by default for models that carry one, else the model default.
/// An explicit `Off` also uses the switch the model is guaranteed to accept.
/// No other level has a reviewed wire encoding on the API version the driver
/// sends, so none is ever recorded as applied: the request is sent without
/// one and the record says so, next to the thinking state it actually has.
fn resolve_thinking(effort: Option<Effort>, facts: Facts) -> Thinking {
    let kept = |state, off_switch| Thinking {
        state,
        off_switch,
        effort,
        degradations: Vec::new(),
    };
    match effort {
        None | Some(Effort::Off) => match facts.thinking_off {
            Some(kind) => kept(ThinkingApplied::Off, Some(kind)),
            None if facts.thinking_default_on && effort.is_some() => {
                match facts.thinking_off_accepted {
                    Some(kind) => kept(ThinkingApplied::Off, Some(kind)),
                    None => Thinking {
                        state: ThinkingApplied::On,
                        off_switch: None,
                        effort: None,
                        degradations: vec![Degradation::ThinkingOffUnavailable],
                    },
                }
            }
            None if facts.thinking_default_on => kept(ThinkingApplied::On, None),
            None => kept(ThinkingApplied::Off, None),
        },
        // Thinking asked on: the switch is left off the wire and a model that
        // thinks by default does. The level itself has no wire field here.
        Some(_) if facts.thinking_default_on => Thinking {
            state: ThinkingApplied::On,
            off_switch: None,
            effort: None,
            degradations: vec![Degradation::EffortNotCarried],
        },
        // The driver never sends the manual budget these models need, so the
        // thinking stays off and the level is carried by nothing either.
        Some(_) => Thinking {
            state: ThinkingApplied::Off,
            off_switch: None,
            effort: None,
            degradations: vec![
                Degradation::ThinkingOnUnavailable,
                Degradation::EffortNotCarried,
            ],
        },
    }
}

/// Step two: the API version the driver sends removes `temperature`, `top_p`
/// and `top_k` for every model, so a requested temperature is never sent and
/// is recorded as not sent. A request that names none has nothing to degrade.
fn resolve_sampling(requested: Option<f32>) -> Option<Degradation> {
    requested.map(|_| Degradation::SamplingNotSent)
}

/// What the request goes out with, and the record of it.
struct Resolution {
    off_switch: Option<&'static str>,
    applied: AppliedParams,
}

/// Resolve `req` for `model_id`: the id and output cap must be served on the
/// API version the driver sends; then thinking, then sampling. Every refusal
/// precedes any transport call and carries no id, credential or request text.
fn resolve(req: &InferenceRequest, model_id: &str) -> Result<Resolution, ProviderError> {
    let ceiling = crate::request_plan::served_output_cap(model_id)
        .ok_or_else(|| crate::provider::refuse_model(req))?;
    if !(1..=ceiling).contains(&req.options.max_tokens) {
        return Err(ProviderError::Serde(
            "request refused: the output cap is outside the served range".into(),
        ));
    }
    resolve_with(req, model_id, Facts::of(model_id))
}

fn resolve_with(
    req: &InferenceRequest,
    model_id: &str,
    facts: Facts,
) -> Result<Resolution, ProviderError> {
    // A tool turn keeps the model's own thinking: with no effort asked, the
    // off switch a single-turn request sends by default is left off the wire,
    // so a reply may carry the signed thinking the next request sends back.
    let facts = if req.continuation().is_some() {
        Facts {
            thinking_off: None,
            ..facts
        }
    } else {
        facts
    };
    let thinking = resolve_thinking(req.reasoning().effort, facts);
    let mut degradations = thinking.degradations;
    degradations.extend(resolve_sampling(req.options.temperature));
    crate::provider::refuse_unsatisfiable(req, &degradations)?;
    Ok(Resolution {
        off_switch: thinking.off_switch,
        applied: AppliedParams {
            model: model_id.to_owned(),
            effort: thinking.effort,
            thinking: thinking.state,
            greedy_applied: false,
            wire_output_cap: req.options.max_tokens,
            degradations,
            profile_source: crate::request_plan::PROFILE_SOURCE.into(),
            profile_verified: Some(crate::request_plan::PROFILE_VERIFIED.into()),
        },
    })
}

/// Build the Anthropic Messages API request body.
fn build_request_body(
    req: &InferenceRequest,
    model_id: &str,
    resolution: &Resolution,
) -> serde_json::Value {
    let mut body = serde_json::json!({
        "model": model_id,
        "max_tokens": req.options.max_tokens,
        "messages": [
            { "role": "user", "content": req.prompt }
        ]
    });
    // The documented way to answer without up-front thinking, which would
    // otherwise spend a short `max_tokens` before any text. Models that think
    // by default and take no switch from this driver are left alone.
    if let Some(kind) = resolution.off_switch {
        body["thinking"] = serde_json::json!({ "type": kind });
    }
    body
}

/// Parse the Anthropic Messages API response into `InferenceResponse`.
///
/// The answer is the concatenation of the `text` blocks: models that think by
/// default lead with `thinking` / `redacted_thinking` blocks, so position says
/// nothing. A response with no `text` block is a malformed response naming
/// the block types it did carry, except one that carries only thinking blocks
/// and stopped at `max_tokens`: that is a cut-off answer with no text, and its
/// usage (which the host still bills) is returned with it.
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
    let thinking_only = !blocks.is_empty()
        && blocks
            .iter()
            .all(|b| matches!(kind(b), "thinking" | "redacted_thinking"));
    if texts.is_empty() && !(thinking_only && json["stop_reason"] == "max_tokens") {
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
        },
        provider_attribution: ProviderAttribution {
            provider_id: "anthropic".into(),
            endpoint_url: endpoint_url.into(),
            model_id: served,
        },
    })
}

/// An Anthropic model id: `[A-Za-z0-9._-]{1,128}`.
pub(crate) fn is_model_token(model: &str) -> bool {
    (1..=128).contains(&model.len())
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use maos_domain::ports::inference::{InferenceOptions, ReasoningIntent, Unsatisfiable};
    use maos_domain::ports::io_subsystem::IoError;
    use maos_domain::ports::IoSubsystemPort;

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
            maos_domain::outbound::fixture::policed(std::sync::Arc::new(MockTransport(Vec::new()))),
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

    fn body_of(req: &InferenceRequest, model_id: &str) -> serde_json::Value {
        build_request_body(req, model_id, &resolve(req, model_id).unwrap())
    }

    fn intent(effort: Option<Effort>, if_unsatisfiable: Unsatisfiable) -> ReasoningIntent {
        ReasoningIntent {
            effort,
            if_unsatisfiable,
        }
    }

    fn pinned(model: &str, temperature: Option<f32>, intent: ReasoningIntent) -> InferenceRequest {
        let mut req = sample_request().with_reasoning(intent);
        req.options.temperature = temperature;
        req.options.model_id = Some(model.into());
        req
    }

    fn reply_for(model: &str) -> serde_json::Value {
        serde_json::json!({
            "model": model,
            "content": [{ "type": "text", "text": "ok" }],
            "stop_reason": "end_turn",
            "usage": { "input_tokens": 1, "output_tokens": 1 }
        })
    }

    fn driver_on(transport: impl maos_domain::outbound::fixture::Mock) -> AnthropicProvider {
        AnthropicProvider::with_api_key(
            maos_domain::outbound::fixture::policed(transport),
            "https://api.anthropic.com".into(),
            "claude-haiku-4-5".into(),
            "fake-key".into(),
        )
        .unwrap()
    }

    #[test]
    fn thinking_aware_sampling_omits_the_temperature_a_model_rejects_and_records_it() {
        use crate::provider::test_support::{captured, published, Canned};
        let model = "claude-sonnet-5-5";
        let transport = Canned::new(&reply_for(model));
        let (req, slot) = captured(pinned(
            model,
            Some(0.0),
            intent(Some(Effort::Off), Unsatisfiable::DegradeAndRecord),
        ));
        driver_on(transport.clone()).complete(&req).unwrap();
        let body = &transport.bodies()[0];
        assert!(
            body.get("temperature").is_none(),
            "{model}: temperature sent"
        );
        assert_eq!(
            body["thinking"],
            serde_json::json!({ "type": "between_tools" })
        );
        let applied = published(&slot);
        assert_eq!(applied.degradations, vec![Degradation::SamplingNotSent]);
        assert!(!applied.greedy_applied);
        assert_eq!(applied.thinking, ThinkingApplied::Off);
        assert_eq!(applied.effort, Some(Effort::Off));
        assert_eq!(applied.wire_output_cap, 100);
        assert_eq!(applied.profile_source, "xtask/model-profiles.toml");
        assert_eq!(applied.profile_verified.as_deref(), Some("2026-12-18"));
    }

    #[test]
    fn thinking_aware_sampling_is_refused_before_any_transport_call_under_refuse() {
        use crate::provider::test_support::Canned;
        let model = "claude-sonnet-5-5";
        let transport = Canned::new(&reply_for(model));
        let provider = driver_on(transport.clone());
        let mut asked = pinned(
            model,
            Some(0.0),
            intent(Some(Effort::Off), Unsatisfiable::Refuse),
        );
        asked.prompt = "PROMPT-TEXT-MARKER".into();
        for result in [
            provider.complete(&asked).map(|_| ()),
            provider.check_recording(&asked),
        ] {
            let Err(ProviderError::Serde(message)) = result else {
                panic!("{model}: the sampling step must refuse under Refuse");
            };
            assert!(!message.contains(model), "{message}");
            assert!(message.contains("sampling_not_sent"), "{message}");
            assert!(!message.contains("PROMPT-TEXT-MARKER"), "{message}");
        }
        assert_eq!(transport.calls(), 0, "refused before the transport");
    }

    #[test]
    fn thinking_aware_sampling_default_intent_leaves_every_body_byte_identical() {
        use serde_json::json;
        let cases: [(&str, Option<f32>, serde_json::Value); 5] = [
            (
                "claude-sonnet-5-5",
                Some(0.0),
                json!({ "thinking": { "type": "between_tools" } }),
            ),
            (
                "claude-haiku-5-5",
                Some(0.3),
                json!({ "thinking": { "type": "disabled" } }),
            ),
            ("claude-haiku-4-5", Some(0.5), json!({})),
            ("claude-opus-5", Some(0.0), json!({})),
            ("claude-fable-5", None, json!({})),
        ];
        for (model, temperature, extra) in cases {
            let mut expected = json!({
                "model": model,
                "max_tokens": 100,
                "messages": [{ "role": "user", "content": "Hello, world!" }]
            });
            for (key, value) in extra.as_object().unwrap() {
                expected[key] = value.clone();
            }
            let mut plain = sample_request();
            plain.options.temperature = temperature;
            let explicit = plain.clone().with_reasoning(ReasoningIntent::default());
            assert_eq!(body_of(&plain, model), expected, "{model}");
            assert_eq!(body_of(&explicit, model), expected, "{model}");
        }
    }

    #[test]
    fn thinking_degradations_are_recorded_before_the_sampling_one() {
        let facts = Facts {
            thinking_off: None,
            thinking_off_accepted: None,
            thinking_default_on: true,
        };
        let req = sample_request().with_reasoning(intent(
            Some(Effort::Medium),
            Unsatisfiable::DegradeAndRecord,
        ));
        let mut req = req;
        req.options.temperature = Some(0.0);
        let resolution = resolve_with(&req, "synthetic-model", facts).unwrap();
        assert!(!resolution.applied.greedy_applied);
        assert_eq!(resolution.applied.thinking, ThinkingApplied::On);
        assert_eq!(
            resolution.applied.degradations,
            vec![Degradation::EffortNotCarried, Degradation::SamplingNotSent],
            "synthetic-model: the thinking step is recorded before the sampling step"
        );
        // With no thinking asked for the temperature is still not sent.
        let mut plain = sample_request();
        plain.options.temperature = Some(0.0);
        let facts_off = Facts {
            thinking_default_on: false,
            ..facts
        };
        let resolution = resolve_with(&plain, "synthetic-model", facts_off).unwrap();
        assert_eq!(
            resolution.applied.degradations,
            vec![Degradation::SamplingNotSent]
        );
        assert!(!resolution.applied.greedy_applied);
    }

    #[test]
    fn an_explicit_off_uses_the_switch_a_model_is_guaranteed_to_accept() {
        use crate::provider::test_support::{captured, published, Canned};
        for model in ["claude-sonnet-5", "claude-opus-5"] {
            let transport = Canned::new(&reply_for(model));
            let (req, slot) = captured(pinned(
                model,
                None,
                intent(Some(Effort::Off), Unsatisfiable::Refuse),
            ));
            driver_on(transport.clone()).complete(&req).unwrap();
            assert_eq!(
                transport.bodies()[0]["thinking"],
                serde_json::json!({ "type": "disabled" }),
                "{model}"
            );
            let applied = published(&slot);
            assert_eq!(applied.thinking, ThinkingApplied::Off, "{model}");
            assert!(applied.degradations.is_empty(), "{model}");
        }
        // Without an intent the same models send nothing, as before.
        for model in ["claude-sonnet-5", "claude-opus-5"] {
            assert!(
                body_of(&sample_request(), model).get("thinking").is_none(),
                "{model}"
            );
        }
        // A model with no off switch still refuses.
        let transport = Canned::new(&reply_for("claude-fable-5"));
        let refused = pinned(
            "claude-fable-5",
            None,
            intent(Some(Effort::Off), Unsatisfiable::Refuse),
        );
        let Err(ProviderError::Serde(message)) = driver_on(transport.clone()).complete(&refused)
        else {
            panic!("claude-fable-5 has no off switch");
        };
        assert!(message.contains("thinking_off_unavailable"), "{message}");
        assert_eq!(transport.calls(), 0);
    }

    #[test]
    fn thinking_aware_sampling_records_the_effort_a_model_cannot_honor() {
        // `claude-fable-5` thinks by default and has no off switch.
        let mut off = pinned(
            "claude-fable-5",
            None,
            intent(Some(Effort::Off), Unsatisfiable::DegradeAndRecord),
        );
        let resolution = resolve(&off, "claude-fable-5").unwrap();
        assert_eq!(resolution.applied.thinking, ThinkingApplied::On);
        assert_eq!(
            resolution.applied.degradations,
            vec![Degradation::ThinkingOffUnavailable]
        );
        assert!(resolution.off_switch.is_none());
        off = off.with_reasoning(intent(Some(Effort::Off), Unsatisfiable::Refuse));
        let Err(ProviderError::Serde(message)) = resolve(&off, "claude-fable-5").map(|_| ()) else {
            panic!("claude-fable-5: an off request the model cannot honor must refuse");
        };
        assert!(
            !message.contains("claude-fable-5") && message.contains("thinking_off_unavailable")
        );
        // A model whose thinking the driver cannot enable, asked for effort.
        let high = pinned(
            "claude-haiku-4-5",
            Some(0.5),
            intent(Some(Effort::High), Unsatisfiable::DegradeAndRecord),
        );
        let resolution = resolve(&high, "claude-haiku-4-5").unwrap();
        assert_eq!(resolution.applied.thinking, ThinkingApplied::Off);
        assert_eq!(
            resolution.applied.degradations,
            vec![
                Degradation::ThinkingOnUnavailable,
                Degradation::EffortNotCarried,
                Degradation::SamplingNotSent
            ]
        );
        // Thinking asked on, on a model that thinks by default: the switch is left off.
        let on = pinned(
            "claude-sonnet-5-5",
            None,
            intent(Some(Effort::High), Unsatisfiable::DegradeAndRecord),
        );
        let resolution = resolve(&on, "claude-sonnet-5-5").unwrap();
        assert!(resolution.off_switch.is_none());
        assert_eq!(resolution.applied.thinking, ThinkingApplied::On);
    }

    /// The reviewed thinking facts of every served pin, written out from the
    /// evidence matrix rather than read from the tables under test.
    struct Pin {
        id: &'static str,
        /// Thinks before answering unless a request says otherwise.
        thinks_by_default: bool,
        /// The off switch the driver sends when a request names no effort.
        sent_by_default: Option<&'static str>,
        /// The off switch the model is guaranteed to accept when asked off.
        accepted: Option<&'static str>,
    }

    const PINS: [Pin; 12] = [
        Pin::of("claude-fable-5", true, None, None),
        Pin::of("claude-fable-5-1", true, None, None),
        Pin::of("claude-opus-4-6", false, None, Some("disabled")),
        Pin::of("claude-opus-4-7", false, None, Some("disabled")),
        Pin::of("claude-opus-4-8", false, None, Some("disabled")),
        Pin::of("claude-opus-5", true, None, Some("disabled")),
        Pin::of("claude-opus-5-5", true, None, None),
        Pin::of("claude-sonnet-4-6", false, None, Some("disabled")),
        Pin::of("claude-sonnet-5", true, None, Some("disabled")),
        Pin::of("claude-sonnet-5-5", true, Some("between_tools"), None),
        Pin::of("claude-haiku-4-5", false, None, Some("disabled")),
        Pin::of("claude-haiku-5-5", true, Some("disabled"), Some("disabled")),
    ];

    impl Pin {
        const fn of(
            id: &'static str,
            thinks_by_default: bool,
            sent_by_default: Option<&'static str>,
            accepted: Option<&'static str>,
        ) -> Self {
            Self {
                id,
                thinks_by_default,
                sent_by_default,
                accepted,
            }
        }

        /// What a request for `effort` resolves to on this pin: the
        /// `thinking.type` on the wire, and the applied record. A level other
        /// than off has no reviewed wire encoding, so it is never applied.
        fn expected(
            &self,
            effort: Option<Effort>,
            cap: u32,
        ) -> (Option<&'static str>, AppliedParams) {
            let (switch, thinking, applied_effort, degradations) = match effort {
                None => match self.sent_by_default {
                    Some(kind) => (Some(kind), ThinkingApplied::Off, None, vec![]),
                    None if self.thinks_by_default => (None, ThinkingApplied::On, None, vec![]),
                    None => (None, ThinkingApplied::Off, None, vec![]),
                },
                Some(Effort::Off) => match self.sent_by_default.or(self.accepted) {
                    Some(kind) if self.sent_by_default.is_some() || self.thinks_by_default => {
                        (Some(kind), ThinkingApplied::Off, Some(Effort::Off), vec![])
                    }
                    _ if self.thinks_by_default => (
                        None,
                        ThinkingApplied::On,
                        None,
                        vec![Degradation::ThinkingOffUnavailable],
                    ),
                    _ => (None, ThinkingApplied::Off, Some(Effort::Off), vec![]),
                },
                Some(_) if self.thinks_by_default => (
                    None,
                    ThinkingApplied::On,
                    None,
                    vec![Degradation::EffortNotCarried],
                ),
                Some(_) => (
                    None,
                    ThinkingApplied::Off,
                    None,
                    vec![
                        Degradation::ThinkingOnUnavailable,
                        Degradation::EffortNotCarried,
                    ],
                ),
            };
            let applied = AppliedParams {
                model: self.id.into(),
                effort: applied_effort,
                thinking,
                greedy_applied: false,
                wire_output_cap: cap,
                degradations,
                profile_source: "xtask/model-profiles.toml".into(),
                profile_verified: Some("2026-12-18".into()),
            };
            (switch, applied)
        }
    }

    const EFFORTS: [Option<Effort>; 8] = [
        None,
        Some(Effort::Off),
        Some(Effort::Minimal),
        Some(Effort::Low),
        Some(Effort::Medium),
        Some(Effort::High),
        Some(Effort::XHigh),
        Some(Effort::Max),
    ];
    const POLICIES: [Unsatisfiable; 2] = [Unsatisfiable::Refuse, Unsatisfiable::DegradeAndRecord];

    /// A reply the recording path accepts: it carries a vendor receipt id.
    fn receipted_reply(model: &str) -> serde_json::Value {
        let mut reply = reply_for(model);
        reply["id"] = "msg_01ABCdef".into();
        reply
    }

    /// The guard of a budget: the driver judges intent, then a reservation is
    /// written, then the exchange. The reservation count is the spy, and there
    /// is no ceiling, so only the driver's own refusal can stop a request.
    struct GuardSpy<'a> {
        inner: &'a dyn Provider,
        reserved: std::sync::atomic::AtomicUsize,
    }

    impl<'a> GuardSpy<'a> {
        fn over(inner: &'a dyn Provider) -> Self {
            Self {
                inner,
                reserved: std::sync::atomic::AtomicUsize::new(0),
            }
        }

        fn reservations(&self) -> usize {
            self.reserved.load(std::sync::atomic::Ordering::SeqCst)
        }

        fn complete(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
            self.inner.check_intent(req)?;
            self.reserved
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner.complete(req).map(drop)
        }

        fn complete_recorded(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
            self.inner.check_recording(req)?;
            self.reserved
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner.complete_recorded(req).map(drop)
        }
    }

    fn refusal_text(result: Result<(), ProviderError>, context: &str) -> String {
        match result {
            Err(ProviderError::Serde(message)) => message,
            other => panic!("{context}: expected a typed refusal, got {other:?}"),
        }
    }

    #[test]
    fn anthropic_effort_truth_table_is_complete_for_every_served_pin_level_and_policy() {
        use crate::provider::test_support::{captured, published, Canned};
        // The hand-written table names exactly the served pins.
        let served: Vec<&str> = crate::request_plan::served_table()
            .iter()
            .map(|(id, _)| *id)
            .collect();
        let named: Vec<&str> = PINS.iter().map(|pin| pin.id).collect();
        assert_eq!(named, served, "every served pin has a row, in order");

        let (mut sent, mut refused) = (0usize, 0usize);
        for pin in &PINS {
            for effort in EFFORTS {
                for policy in POLICIES {
                    let case = format!("{} {effort:?} {policy:?}", pin.id);
                    let (switch, expected) = pin.expected(effort, 100);
                    let transport = Canned::new(&receipted_reply(pin.id));
                    let provider = driver_on(transport.clone());
                    let spy = GuardSpy::over(&provider);
                    let (req, slot) = captured(pinned(pin.id, None, intent(effort, policy)));
                    // The recording path is guarded the same way.
                    let recorded = pinned(pin.id, None, intent(effort, policy));

                    if policy == Unsatisfiable::Refuse && !expected.degradations.is_empty() {
                        let first = expected.degradations[0].as_str();
                        let wanted = format!("reasoning intent unsatisfiable: {first}");
                        for (path, result) in [
                            ("complete", spy.complete(&req)),
                            ("complete_recorded", spy.complete_recorded(&recorded)),
                            ("direct complete", provider.complete(&req).map(drop)),
                            (
                                "direct complete_recorded",
                                provider.complete_recorded(&recorded).map(drop),
                            ),
                            ("check_intent", provider.check_intent(&req)),
                            ("check_recording", provider.check_recording(&recorded)),
                        ] {
                            let message = refusal_text(result, &format!("{case} {path}"));
                            assert_eq!(message, wanted, "{case} {path}");
                            assert!(!message.contains(pin.id), "{case} {path}");
                            assert!(!message.contains("fake-key"), "{case} {path}");
                            assert!(!message.contains("PROMPT"), "{case} {path}");
                        }
                        assert_eq!(spy.reservations(), 0, "{case}: reserved before refusing");
                        assert_eq!(transport.calls(), 0, "{case}: transport reached");
                        assert!(slot.get().is_none(), "{case}");
                        refused += 1;
                        continue;
                    }

                    provider.check_intent(&req).expect(&case);
                    provider.check_recording(&recorded).expect(&case);
                    spy.complete(&req).expect(&case);
                    spy.complete_recorded(&recorded).expect(&case);
                    assert_eq!(spy.reservations(), 2, "{case}");
                    let bodies = transport.bodies();
                    assert_eq!(bodies.len(), 2, "{case}");
                    let mut wire = serde_json::json!({
                        "model": pin.id,
                        "max_tokens": 100,
                        "messages": [{ "role": "user", "content": "Hello, world!" }]
                    });
                    if let Some(kind) = switch {
                        wire["thinking"] = serde_json::json!({ "type": kind });
                    }
                    for body in &bodies {
                        assert_eq!(body, &wire, "{case}: no level reaches the wire");
                    }
                    assert_eq!(published(&slot), expected, "{case}");
                    assert!(slot.get().unwrap().matches(), "{case}");
                    if effort.is_some_and(|level| level != Effort::Off) {
                        assert_eq!(expected.effort, None, "{case}: a level was claimed");
                        assert!(
                            expected
                                .degradations
                                .contains(&Degradation::EffortNotCarried),
                            "{case}"
                        );
                    }
                    sent += 1;
                }
            }
        }
        // 12 pins x 8 requests x 2 policies, each case judged one way or the other.
        assert_eq!(sent + refused, 12 * 8 * 2);
        assert!(refused > 0 && sent > 0, "{sent} sent, {refused} refused");
    }

    #[test]
    fn anthropic_effort_truth_unservable_configurations_are_refused_before_any_paid_step() {
        use crate::provider::test_support::Canned;
        let mut ids: Vec<String> = PINS
            .iter()
            .map(|pin| format!("{}-20261001", pin.id))
            .collect();
        ids.extend(
            [
                "claude-opus-5-6",
                "claude-sonnet-5-6",
                "claude-haiku-5",
                "claude-haiku-5-6",
                "claude-fable-5-2",
                "claude-opus-4-5",
                "claude-sonnet-4-5",
                "claude-unknown-9",
            ]
            .map(String::from),
        );
        let mut checked = 0usize;
        for id in &ids {
            assert!(!crate::request_plan::serviceable("anthropic", id), "{id}");
            for effort in EFFORTS {
                for policy in POLICIES {
                    let transport = Canned::new(&receipted_reply(id));
                    let provider = driver_on(transport.clone());
                    let spy = GuardSpy::over(&provider);
                    let req = pinned(id, None, intent(effort, policy));
                    for (path, result) in [
                        ("complete", spy.complete(&req)),
                        ("complete_recorded", spy.complete_recorded(&req)),
                        ("check_intent", provider.check_intent(&req)),
                        ("check_recording", provider.check_recording(&req)),
                    ] {
                        assert!(
                            matches!(result, Err(ProviderError::ModelPinRefused)),
                            "{id} {effort:?} {policy:?} {path}: {result:?}"
                        );
                    }
                    assert_eq!(spy.reservations(), 0, "{id}");
                    assert_eq!(transport.calls(), 0, "{id}");
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, ids.len() * 8 * 2);
        // A served pin with a cap outside its served range is refused the same way.
        for pin in &PINS {
            let ceiling = crate::request_plan::served_output_cap(pin.id).unwrap();
            for cap in [0, ceiling + 1] {
                for effort in EFFORTS {
                    let transport = Canned::new(&receipted_reply(pin.id));
                    let provider = driver_on(transport.clone());
                    let spy = GuardSpy::over(&provider);
                    let mut req = pinned(pin.id, None, intent(effort, Unsatisfiable::Refuse));
                    req.options.max_tokens = cap;
                    let message = refusal_text(spy.complete(&req), pin.id);
                    assert!(message.contains("output cap"), "{message}");
                    assert!(!message.contains(pin.id), "{message}");
                    assert_eq!(spy.reservations(), 0, "{} {cap}", pin.id);
                    assert_eq!(transport.calls(), 0, "{} {cap}", pin.id);
                }
            }
        }
    }

    #[test]
    fn anthropic_effort_truth_a_credential_that_collides_with_the_pin_is_refused_first() {
        use crate::provider::test_support::Canned;
        // The credential is itself a served id: the pin it collides with is
        // refused for any effort, and nothing of either is echoed.
        let key = "claude-sonnet-5-5";
        for effort in EFFORTS {
            for policy in POLICIES {
                let transport = Canned::new(&receipted_reply(key));
                let provider = AnthropicProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(transport.clone()),
                    "https://api.anthropic.com".into(),
                    "claude-haiku-4-5".into(),
                    key.into(),
                )
                .unwrap();
                let spy = GuardSpy::over(&provider);
                let req = pinned(key, None, intent(effort, policy));
                for (path, result) in [
                    ("complete", spy.complete(&req)),
                    ("complete_recorded", spy.complete_recorded(&req)),
                    // The driver's own entry points judge the collision too, without a guard.
                    ("driver_complete", provider.complete(&req).map(drop)),
                    (
                        "driver_complete_recorded",
                        provider.complete_recorded(&req).map(drop),
                    ),
                    ("check_intent", provider.check_intent(&req)),
                    ("check_recording", provider.check_recording(&req)),
                ] {
                    let error = result.expect_err(path);
                    assert!(
                        matches!(error, ProviderError::ModelPinRefused),
                        "{effort:?} {policy:?} {path}: {error:?}"
                    );
                    assert!(!format!("{error:?}{error}").contains(key), "{path}");
                }
                assert_eq!(spy.reservations(), 0, "{effort:?} {policy:?}");
                assert_eq!(transport.calls(), 0, "{effort:?} {policy:?}");
            }
        }
        // Control: a credential that does not collide is served, so the same
        // guard does reach the driver's exchange and the refusals above are
        // the collision's.
        let transport = Canned::new(&receipted_reply("claude-sonnet-5-5"));
        let provider = driver_on(transport.clone());
        let spy = GuardSpy::over(&provider);
        let req = pinned(
            "claude-sonnet-5-5",
            None,
            intent(Some(Effort::Medium), Unsatisfiable::DegradeAndRecord),
        );
        spy.complete(&req).unwrap();
        assert_eq!((spy.reservations(), transport.calls()), (1, 1));
    }

    #[test]
    fn anthropic_effort_truth_a_fixture_replay_stand_in_claims_no_level() {
        use crate::fixture_replay::FixtureReplayProvider;
        use crate::provider::test_support::captured;
        for effort in EFFORTS {
            let canned = InferenceResponse {
                text: "canned".into(),
                stop_reason: StopReason::StopSequence,
                usage: TokenUsage {
                    input_tokens: 1,
                    output_tokens: 1,
                },
                provider_attribution: ProviderAttribution {
                    provider_id: "anthropic".into(),
                    endpoint_url: "stub://local".into(),
                    model_id: Some("claude-sonnet-5-5".into()),
                },
            };
            let fixture = FixtureReplayProvider::new(vec![Ok(canned)]);
            let spy = GuardSpy::over(&fixture);
            let (req, slot) = captured(pinned(
                "claude-sonnet-5-5",
                None,
                intent(effort, Unsatisfiable::Refuse),
            ));
            spy.complete(&req).unwrap();
            assert_eq!(spy.reservations(), 1, "{effort:?}");
            // A stand-in has no wire and records no applied setting: it never
            // reports a level as sent.
            assert!(slot.get().is_none(), "{effort:?}");
            assert_eq!(fixture.recorded_calls().len(), 1);
        }
    }

    fn parsed(
        content: serde_json::Value,
        stop_reason: Option<&str>,
    ) -> Result<InferenceResponse, ProviderError> {
        let mut json = serde_json::json!({
            "model": "claude-sonnet-5-5",
            "content": content,
            "usage": { "input_tokens": 5, "output_tokens": 8 }
        });
        if let Some(stop) = stop_reason {
            json["stop_reason"] = stop.into();
        }
        parse_response(&json, "https://api.anthropic.com")
    }

    fn thinking_blocks() -> serde_json::Value {
        serde_json::json!([
            { "type": "thinking", "thinking": "", "signature": "sig" },
            { "type": "redacted_thinking", "data": "opaque" }
        ])
    }

    #[test]
    fn thinking_only_incomplete_preserves_usage() {
        let response = parsed(thinking_blocks(), Some("max_tokens")).unwrap();
        assert_eq!(response.text, "");
        assert_eq!(response.stop_reason, StopReason::MaxTokens);
        assert_eq!(
            response.usage,
            TokenUsage {
                input_tokens: 5,
                output_tokens: 8
            }
        );
        assert_eq!(
            response.provider_attribution.model_id.as_deref(),
            Some("claude-sonnet-5-5")
        );
        assert_eq!(response.incomplete().map(|i| i.has_text), Some(false));
    }

    #[test]
    fn thinking_only_incomplete_preserves_usage_in_the_host_slot() {
        use crate::provider::test_support::{captured, Canned};
        let model = "claude-sonnet-5-5";
        let reply = serde_json::json!({
            "model": model,
            "content": thinking_blocks(),
            "stop_reason": "max_tokens",
            "usage": { "input_tokens": 5, "output_tokens": 8 }
        });
        let transport = Canned::new(&reply);
        let mut req = sample_request();
        req.options.model_id = Some(model.into());
        let (req, slot) = captured(req);
        let response = driver_on(transport).complete(&req).unwrap();
        assert_eq!(response.text, "");
        let observed = slot.get().expect("published even with no text");
        assert_eq!(
            (observed.usage.input_tokens, observed.usage.output_tokens),
            (5, 8)
        );
        assert!(observed.matches());
    }

    #[test]
    fn thinking_only_incomplete_preserves_usage_only_for_max_tokens() {
        // Every other text-less reply keeps its typed refusal.
        let cases: [(serde_json::Value, Option<&str>); 5] = [
            (thinking_blocks(), Some("end_turn")),
            (thinking_blocks(), None),
            (thinking_blocks(), Some("refusal")),
            (serde_json::json!([]), Some("max_tokens")),
            (
                serde_json::json!([
                    { "type": "thinking", "thinking": "", "signature": "sig" },
                    { "type": "tool_use", "id": "t", "name": "n", "input": {} }
                ]),
                Some("max_tokens"),
            ),
        ];
        for (content, stop) in cases {
            let result = parsed(content.clone(), stop);
            assert!(
                matches!(result, Err(ProviderError::Serde(_))),
                "{content} {stop:?}: {result:?}"
            );
        }
        let missing = parse_response(
            &serde_json::json!({ "stop_reason": "max_tokens",
                "usage": { "input_tokens": 5, "output_tokens": 8 } }),
            "https://api.anthropic.com",
        );
        assert!(matches!(missing, Err(ProviderError::Serde(_))));
    }

    #[test]
    fn thinking_only_incomplete_preserves_usage_but_not_a_malformed_text_block() {
        let content = serde_json::json!([
            { "type": "thinking", "thinking": "", "signature": "sig" },
            { "type": "text" }
        ]);
        let result = parsed(content, Some("max_tokens"));
        assert!(
            matches!(&result, Err(ProviderError::Serde(m)) if m.contains("malformed text")),
            "{result:?}"
        );
    }

    #[test]
    fn request_body_has_expected_shape() {
        let req = sample_request();
        let body = body_of(&req, "claude-haiku-4-5");
        assert_eq!(body["model"], "claude-haiku-4-5");
        assert_eq!(body["max_tokens"], 100);
        assert!(body.get("temperature").is_none());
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
            maos_domain::outbound::fixture::policed(transport),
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
            maos_domain::outbound::fixture::policed(transport),
            "https://api.anthropic.com".into(),
            "claude-haiku-4-5".into(),
            "fake-key".into(),
        )
        .unwrap();
        let mut req = sample_request();
        req.options.model_id = Some("claude-sonnet-5-5".into());
        assert_eq!(
            body_of(&req, req.options.model_id.as_deref().unwrap())["model"],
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
            maos_domain::outbound::fixture::policed(std::sync::Arc::new(MockTransport(
                serde_json::to_vec(&haiku).unwrap(),
            ))),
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
            maos_domain::outbound::fixture::policed(transport),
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
            maos_domain::outbound::fixture::policed(transport),
            "https://api.anthropic.com".into(),
            "claude-haiku-4-5".into(),
            Some(std::sync::Arc::new(StaticSecretStore(key))),
        )
        .expect("MAOS_ANTHROPIC_API_KEY must be set");
        let req = sample_request();
        let resp = provider.complete(&req).expect("call should succeed");
        assert!(!resp.text.is_empty());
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
