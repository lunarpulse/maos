//! Ollama Chat API provider driver.
//!
//! Translates `InferenceRequest` / `InferenceResponse` to/from the Ollama
//! REST wire format (`POST /api/chat`). The Ollama JSON shapes never escape
//! this module.
//!
//! No API key required — Ollama runs locally. Endpoint URL defaults to
//! `http://127.0.0.1:11434`; override via `MAOS_OLLAMA_URL` env var.

use maos_domain::ports::inference::{
    InferenceRequest, InferenceResponse, ProviderAttribution, StopReason, TokenUsage,
};

use crate::provider::{Provider, ProviderError};

/// Ollama provider driver.
pub struct OllamaProvider {
    endpoint_url: String,
    model_id: Option<String>,
    transport: maos_domain::outbound::PolicedPort,
}

impl OllamaProvider {
    /// Create a new Ollama provider.
    ///
    /// No env-gated credential required. `MAOS_OLLAMA_URL` overrides the
    /// default `http://127.0.0.1:11434` endpoint.
    pub fn new(
        transport: maos_domain::outbound::PolicedPort,
        endpoint_url: String,
        model_id: String,
    ) -> Result<Self, ProviderError> {
        Self::new_with_default(transport, endpoint_url, Some(model_id))
    }

    /// As [`Self::new`], with an optional configured default model: without
    /// one, only a request pinning `options.model_id` is served.
    pub fn new_with_default(
        transport: maos_domain::outbound::PolicedPort,
        endpoint_url: String,
        model_id: Option<String>,
    ) -> Result<Self, ProviderError> {
        Ok(Self {
            endpoint_url,
            model_id,
            transport,
        })
    }
}

impl OllamaProvider {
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
    /// `complete_recorded`; `response_header` is the header the exchange
    /// carries back and `model_id` is already validated by
    /// `validate_request_model`.
    fn exchange(
        &self,
        req: &InferenceRequest,
        model_id: &str,
        response_header: &str,
    ) -> Result<crate::provider::Wire, ProviderError> {
        let applied = crate::provider::plain_applied(req, model_id)?;
        let mut body = build_ollama_request_body(req, model_id);
        // Wire bytes must not depend on whether `serde_json` keeps insertion
        // order (a feature other crates in the build may switch on).
        body.sort_all_objects();

        let url = format!("{}/api/chat", self.endpoint_url);
        let reply = crate::provider::post_exchange(
            &self.transport,
            &url,
            &body,
            &[("content-type", "application/json")],
            response_header,
        )?;

        let json = crate::provider::parse_body(&reply.body)?;
        let response = parse_ollama_response(&json, &self.endpoint_url)?;
        Ok(crate::provider::Wire {
            response,
            json,
            header: reply.header,
            applied,
            reasoning_tokens: None,
        })
    }
}

impl Provider for OllamaProvider {
    fn credential_fingerprint(&self) -> u64 {
        // Ollama has no api_key; hash the endpoint_url so per-instance
        // isolation still applies if the operator runs two Ollama servers.
        crate::rate_limit::fingerprint_credential(&self.endpoint_url)
    }

    fn complete(&self, req: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
        crate::tool_turn::refuse_unsupported(req)?;
        let model_id = self.model(req)?;
        crate::provider::validate_request_model("ollama", req, model_id, None)?;
        let wire = self.exchange(req, model_id, "retry-after")?;
        crate::provider::finish_live(
            req,
            model_id,
            wire.response,
            wire.applied,
            wire.reasoning_tokens,
        )
    }

    fn check_intent(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        crate::tool_turn::refuse_unsupported(req)?;
        let model_id = self.model(req)?;
        crate::provider::validate_request_model("ollama", req, model_id, None)?;
        crate::provider::plain_applied(req, model_id).map(drop)
    }

    /// A safe configured endpoint and a reasoning intent the driver can record.
    fn check_recording(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        crate::tool_turn::refuse_unsupported(req)?;
        let model_id = self.model(req)?;
        crate::provider::validate_request_model("ollama", req, model_id, None)?;
        crate::provider::plain_applied(req, model_id)?;
        crate::provider::validate_receipt_endpoint(&self.endpoint_url)
    }

    /// Receipt: the genuine `x-request-id` response header. The Ollama body
    /// carries no vendor id, so a plain server (which sends no such header)
    /// is refused; only a receipt-issuing endpoint records. The body `model`
    /// must equal the requested pin exactly.
    fn complete_recorded(
        &self,
        req: &InferenceRequest,
    ) -> Result<crate::provider::RecordedCompletion, ProviderError> {
        crate::tool_turn::refuse_unsupported(req)?;
        let model_id = self.model(req)?;
        crate::provider::validate_request_model("ollama", req, model_id, None)?;
        crate::provider::validate_receipt_endpoint(&self.endpoint_url)?;
        let wire = self.exchange(req, model_id, "x-request-id")?;
        // A repeated receipt field is the transport's to refuse (the collector's
        // `TimedHttp` reads it only when it occurs exactly once); this check
        // additionally refuses a blank or comma-joined value, and nothing of
        // the header is echoed.
        if wire
            .header
            .as_deref()
            .is_some_and(|id| id.is_empty() || id.contains(','))
        {
            return Err(ProviderError::Serde(
                "response carries a duplicate or empty receipt header".into(),
            ));
        }
        crate::provider::recorded(wire.response, model_id, wire.header.as_deref())
    }
}

fn build_ollama_request_body(req: &InferenceRequest, model_id: &str) -> serde_json::Value {
    let mut body = serde_json::json!({
        "model": model_id,
        "messages": [
            { "role": "user", "content": req.prompt }
        ],
        "stream": false,
        "options": {
            "num_predict": req.options.max_tokens
        }
    });
    if let Some(t) = req.options.temperature {
        body["options"]["temperature"] = serde_json::json!(t);
    }
    body
}

fn parse_ollama_response(
    json: &serde_json::Value,
    endpoint_url: &str,
) -> Result<InferenceResponse, ProviderError> {
    let content = json
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(|t| t.as_str())
        .ok_or_else(|| ProviderError::Serde("missing message.content".into()))?;

    let stop_reason = json
        .get("done_reason")
        .and_then(|s| s.as_str())
        .map(|s| match s {
            "stop" => StopReason::StopSequence,
            "length" => StopReason::MaxTokens,
            other => StopReason::ProviderStop(other.into()),
        })
        .unwrap_or(StopReason::StopSequence);

    // Fail closed (NFR-Cost-1) on a PRESENT count: Ollama reports its counts at
    // the top level of the reply; a non-integer, negative or > u32 value is a
    // typed error, never a silent 0-token cost frame. An ABSENT count is 0:
    // Ollama's `api.ChatResponse` / `Metrics` serialize `prompt_eval_count` and
    // `eval_count` with `omitempty` (github.com/ollama/ollama api/types.go), so
    // the vendor omits a zero value (issue #3427: a cached prompt returned zero
    // with `prompt_eval_count` absent). Requiring both would reject successful
    // replies.
    let input_tokens = ollama_count(json, "prompt_eval_count")?;
    let output_tokens = ollama_count(json, "eval_count")?;

    Ok(InferenceResponse {
        text: content.into(),
        stop_reason,
        usage: TokenUsage {
            input_tokens,
            output_tokens,
        },
        provider_attribution: ProviderAttribution {
            provider_id: "ollama".into(),
            endpoint_url: endpoint_url.into(),
            model_id: crate::provider::returned_model(json.get("model")),
        },
    })
}

/// Ollama usage counter: absent -> 0 (vendor `omitempty`); present -> must be
/// a non-negative integer fitting `u32`, else a typed error.
fn ollama_count(json: &serde_json::Value, key: &str) -> Result<u32, ProviderError> {
    if json.get(key).is_none() {
        return Ok(0);
    }
    crate::provider::usage_count(Some(json), key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use maos_domain::ports::inference::InferenceOptions;
    use maos_domain::ports::io_subsystem::IoError;
    use maos_domain::ports::IoSubsystemPort;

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
        let body = build_ollama_request_body(&req, "llama3.1:8b");
        assert_eq!(body["model"], "llama3.1:8b");
        assert_eq!(body["stream"], false);
        assert_eq!(body["options"]["num_predict"], 100);
        assert_eq!(body["options"]["temperature"], 0.5);
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["role"], "user");
        assert_eq!(messages[0]["content"], "Hello, world!");
    }

    #[test]
    fn parse_successful_response() {
        let json = serde_json::json!({
            "model": "llama3.1:8b",
            "message": { "content": "Greetings from Ollama!" },
            "done_reason": "stop",
            "prompt_eval_count": 5,
            "eval_count": 10
        });
        let resp = parse_ollama_response(&json, "http://localhost:11434").unwrap();
        assert_eq!(resp.text, "Greetings from Ollama!");
        assert!(matches!(resp.stop_reason, StopReason::StopSequence));
        assert_eq!(resp.usage.input_tokens, 5);
        assert_eq!(resp.usage.output_tokens, 10);
        assert_eq!(resp.provider_attribution.provider_id, "ollama");
    }

    #[test]
    fn parse_max_tokens_stop_reason() {
        let json = serde_json::json!({
            "model": "llama3.1:8b",
            "message": { "content": "truncated" },
            "done_reason": "length",
            "prompt_eval_count": 1,
            "eval_count": 2
        });
        let resp = parse_ollama_response(&json, "http://localhost:11434").unwrap();
        assert!(matches!(resp.stop_reason, StopReason::MaxTokens));
    }

    #[test]
    fn parse_provider_stop_reason() {
        let json = serde_json::json!({
            "model": "llama3.1:8b",
            "message": { "content": "text" },
            "done_reason": "load",
            "prompt_eval_count": 1,
            "eval_count": 1
        });
        let resp = parse_ollama_response(&json, "http://localhost:11434").unwrap();
        assert!(matches!(resp.stop_reason, StopReason::ProviderStop(ref s) if s == "load"));
    }

    #[test]
    fn parse_absent_usage_counters_are_zero_and_present_invalid_is_refused() {
        // Ollama serializes both counters with `omitempty`: absent means 0.
        let absent =
            serde_json::json!({ "model": "llama3.1:8b", "message": { "content": "text" } });
        let resp = parse_ollama_response(&absent, "http://localhost:11434").unwrap();
        assert_eq!(resp.usage.input_tokens, 0);
        assert_eq!(resp.usage.output_tokens, 0);

        // Cached prompt (issue #3427): only `eval_count` present.
        let cached = serde_json::json!({
            "model": "llama3.1:8b",
            "message": { "content": "text" },
            "eval_count": 7
        });
        let resp = parse_ollama_response(&cached, "http://localhost:11434").unwrap();
        assert_eq!(resp.usage.input_tokens, 0);
        assert_eq!(resp.usage.output_tokens, 7);

        // A PRESENT value that is not a u32 integer still fails closed.
        for bad in [
            serde_json::json!("5"),
            serde_json::json!(5.5),
            serde_json::json!(null),
            serde_json::json!(-1),
            serde_json::json!(u64::from(u32::MAX) + 1),
        ] {
            let json = serde_json::json!({
                "message": { "content": "text" },
                "prompt_eval_count": bad,
                "eval_count": 1
            });
            let err = parse_ollama_response(&json, "http://localhost:11434").unwrap_err();
            assert!(matches!(err, ProviderError::Serde(_)), "{bad}");
        }
    }

    #[test]
    fn provider_round_trip_with_mock_transport() {
        let response_json = serde_json::json!({
            "model": "llama3.1:8b",
            "message": { "content": "Mock Ollama reply" },
            "done_reason": "stop",
            "prompt_eval_count": 3,
            "eval_count": 4
        });
        let transport =
            std::sync::Arc::new(MockTransport(serde_json::to_vec(&response_json).unwrap()));
        let provider = OllamaProvider::new(
            maos_domain::outbound::fixture::policed(transport),
            "http://127.0.0.1:11434".into(),
            "llama3.1:8b".into(),
        )
        .unwrap();
        let req = sample_request();
        let resp = provider.complete(&req).unwrap();
        assert_eq!(resp.text, "Mock Ollama reply");
    }

    #[test]
    #[ignore = "requires a running local Ollama instance"]
    fn ollama_integration() {
        let response_json = serde_json::json!({
            "model": "llama3.1:8b",
            "message": { "content": "Live reply placeholder" },
            "done_reason": "stop",
            "prompt_eval_count": 1,
            "eval_count": 1
        });
        let transport =
            std::sync::Arc::new(MockTransport(serde_json::to_vec(&response_json).unwrap()));
        let provider = OllamaProvider::new(
            maos_domain::outbound::fixture::policed(transport),
            "http://127.0.0.1:11434".into(),
            "llama3.1:8b".into(),
        )
        .unwrap();
        let req = sample_request();
        let resp = provider.complete(&req).expect("call should succeed");
        assert!(!resp.text.is_empty());
    }

    #[test]
    fn thinking_aware_sampling_ollama_records_an_effort_it_cannot_carry() {
        use crate::provider::test_support::{captured, published, request, Canned};
        use maos_domain::ports::inference::{
            Degradation, Effort, ReasoningIntent, ThinkingApplied, Unsatisfiable,
        };
        let transport = Canned::new(
            &serde_json::json!({"model":"llama3.1:8b","message":{"content":"ok"},"done_reason":"stop","prompt_eval_count":1,"eval_count":1}),
        );
        let provider = OllamaProvider::new(
            maos_domain::outbound::fixture::policed(transport.clone()),
            "http://127.0.0.1:11434".into(),
            "llama3.1:8b".into(),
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
            sent["options"]["temperature"], 0.0,
            "llama3.1:8b: the wire keeps the caller's temperature"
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
                panic!("llama3.1:8b: an effort it cannot carry must be refused under Refuse");
            };
            assert!(!message.contains("llama3.1:8b") && message.contains("effort_not_carried"));
            assert!(!message.contains("PROMPT-TEXT-MARKER"), "{message}");
        }
        assert_eq!(transport.calls(), 1, "only the degrading request was sent");
    }
}
