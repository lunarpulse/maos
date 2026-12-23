//! OpenAI provider driver.
//!
//! Translates `InferenceRequest` / `InferenceResponse` to/from the OpenAI
//! REST wire formats: Chat Completions (`POST /v1/chat/completions`) for every
//! id except the reviewed Responses ids (the `gpt-sol` versions and one Luna
//! id), which are sent through Responses
//! (`POST /v1/responses`) with API response storage disabled. The OpenAI JSON
//! shapes never escape this module.
//!
//! Secret-store-gated: the injected store must carry an OpenAI credential;
//! otherwise construction returns `ProviderError::Unconfigured`.

use maos_domain::ports::continuation::{
    ContinuationRefusal, ContinuationRequest, CredentialGeneration,
};
use maos_domain::ports::inference::{
    Applied, AppliedParams, Degradation, Effort, InferenceRequest, InferenceResponse,
    ModelObservation, ProviderAttribution, StopReason, ThinkingApplied, TokenUsage,
};
use maos_domain::ports::{SecretKey, SecretStore};

use crate::provider::{Provider, ProviderError};

/// OpenAI provider driver.
pub struct OpenAiProvider {
    provider_id: &'static str,
    api_key: String,
    endpoint_url: String,
    model_id: Option<String>,
    transport: maos_domain::outbound::PolicedPort,
    /// Minted when this driver loads its credential: a continuation is bound
    /// to the instance that issued it, not to the credential's bytes or to the
    /// 64-bit rate-bucket fingerprint.
    generation: Option<CredentialGeneration>,
}

impl OpenAiProvider {
    /// Create an OpenAI provider from an injected secret store.
    pub fn new(
        transport: maos_domain::outbound::PolicedPort,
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
        transport: maos_domain::outbound::PolicedPort,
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
        transport: maos_domain::outbound::PolicedPort,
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
        transport: maos_domain::outbound::PolicedPort,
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
        transport: maos_domain::outbound::PolicedPort,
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
            generation: CredentialGeneration::mint(),
        })
    }
}

impl OpenAiProvider {
    /// Whether this driver carries a tool turn for `model_id`: the reviewed
    /// Responses pins on the `openai` identity and the one Kimi
    /// pin through Chat Completions on the `kimi` identity, each on the
    /// vendor's own plain https origin. Every other pin, identity or compatible
    /// endpoint carries none.
    fn carries_continuation(&self, model_id: &str) -> bool {
        let host = match self.provider_id {
            "openai" => "api.openai.com",
            "kimi" => "api.moonshot.ai",
            _ => return false,
        };
        crate::request_plan::continuation_kind(self.provider_id, model_id).is_some()
            && crate::tool_turn::vendor_origin(&self.endpoint_url, host)
    }

    /// A request carrying continuation state goes only to a model this driver
    /// carries it for; any other is refused before anything else is judged,
    /// never sent as a fresh turn.
    fn gate(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        if req.continuation().is_none() {
            return Ok(());
        }
        let model = req.options.model_id.as_deref().or(self.model_id.as_deref());
        if model.is_some_and(|model| self.carries_continuation(model)) {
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
        resolution: &Resolution,
    ) -> Result<Option<(&'a ContinuationRequest, crate::tool_turn::Vetted)>, ProviderError> {
        let Some(ctx) = req.continuation() else {
            return Ok(None);
        };
        let driver = crate::tool_turn::Driver {
            endpoint: &self.endpoint_url,
            generation: self.generation,
        };
        let thinking = resolution.applied.thinking.as_str();
        let vetted = match &resolution.dialect {
            Dialect::Responses { reasoning_effort } => crate::tool_turn::vet(
                req,
                ctx,
                &driver,
                &crate::openai_tool_turn::surface(
                    model_id,
                    thinking,
                    reasoning_effort.unwrap_or(""),
                ),
                crate::openai_tool_turn::held_calls,
            ),
            Dialect::Kimi {
                reasoning_effort, ..
            } => crate::tool_turn::vet(
                req,
                ctx,
                &driver,
                &crate::kimi_tool_turn::surface(model_id, thinking, reasoning_effort.unwrap_or("")),
                crate::kimi_tool_turn::held_calls,
            ),
            Dialect::Plain => Err(crate::tool_turn::refuse(
                ctx,
                ContinuationRefusal::ProviderUnsupported,
            )),
        };
        vetted.map(|vetted| Some((ctx, vetted)))
    }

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
        let resolution =
            crate::tool_turn::unresolved(req, resolve(self.provider_id, req, model_id))?;
        let vetted = self.vet_continuation(req, model_id, &resolution)?;
        let mut body = build_openai_request_body(req, model_id, &resolution.dialect);
        let responses = matches!(resolution.dialect, Dialect::Responses { .. });
        if let Some((ctx, vetted)) = &vetted {
            match &resolution.dialect {
                Dialect::Responses { .. } => {
                    crate::openai_tool_turn::project(&mut body, ctx, vetted, &req.prompt);
                }
                _ => crate::kimi_tool_turn::project(&mut body, ctx, vetted, &req.prompt),
            }
        }
        // Wire bytes must not depend on whether `serde_json` keeps insertion
        // order (a feature other crates in the build may switch on).
        body.sort_all_objects();

        let url = format!(
            "{}{}",
            self.endpoint_url,
            if responses {
                crate::request_plan::RESPONSES_PATH
            } else {
                "/v1/chat/completions"
            }
        );
        let authorization = format!("Bearer {}", self.api_key);
        let headers = [
            ("Authorization", authorization.as_str()),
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
            Some((ctx, vetted)) => {
                let bytes = match &resolution.dialect {
                    Dialect::Responses { .. } => {
                        crate::openai_tool_turn::encode(&body, ctx, vetted)?
                    }
                    _ => crate::kimi_tool_turn::encode(&body, ctx, vetted)?,
                };
                crate::provider::post_exchange_bytes(
                    &self.transport,
                    &url,
                    &bytes,
                    &headers,
                    "retry-after",
                    crate::provider::Rejection::StatusOnly,
                )
            }
            None if responses => {
                let bytes =
                    serde_json::to_vec(&body).map_err(|e| ProviderError::Serde(e.to_string()))?;
                crate::provider::post_exchange_bytes(
                    &self.transport,
                    &url,
                    &bytes,
                    &headers,
                    "retry-after",
                    crate::provider::Rejection::StatusOnly,
                )
            }
            None => crate::provider::post_exchange(
                &self.transport,
                &url,
                &body,
                &headers,
                "retry-after",
            ),
        }
        .map_err(|error| match error {
            // The rejection body of a Responses request is vendor prose that
            // may quote the request, the model or the account, for every
            // non-success status; only the status and the validated retry
            // delay are kept.
            ProviderError::ProviderRejected {
                status,
                retry_after_ms,
                ..
            } if responses && (vetted.is_none() || status == 400) => {
                ProviderError::ProviderRejected {
                    status,
                    body: RESPONSES_REJECTION_BODY.into(),
                    retry_after_ms,
                }
            }
            other => other,
        })?;
        if let Some(claim) = claim.as_mut() {
            claim.spent();
        }

        let json = match &vetted {
            Some((ctx, _)) => crate::tool_turn::parse_reply(&reply.body, ctx)?,
            None => crate::provider::parse_body(&reply.body)?,
        };
        let breakdown: &[&str] = if responses {
            &["usage", "output_tokens_details", "reasoning_tokens"]
        } else {
            &["usage", "completion_tokens_details", "reasoning_tokens"]
        };
        let (response, reasoning_tokens) = match &vetted {
            Some((ctx, vetted)) => {
                let staged = match &resolution.dialect {
                    Dialect::Responses { .. } => crate::openai_tool_turn::read_reply(
                        &reply.body,
                        &json,
                        &self.endpoint_url,
                        self.provider_id,
                        vetted,
                    )?,
                    _ => crate::kimi_tool_turn::read_reply(
                        &reply.body,
                        &json,
                        &self.endpoint_url,
                        vetted,
                    )?,
                };
                // Every fallible metadata check precedes publication: a failed
                // exchange leaves no usable handle.
                let reasoning_tokens =
                    crate::provider::reasoning_breakdown(&json, breakdown, staged.output_tokens())
                        .map_err(|error| crate::tool_turn::Staged::reject(ctx, error))?;
                (
                    staged.settle(ctx, model_id, &self.api_key)?,
                    reasoning_tokens,
                )
            }
            None => {
                let parsed = if responses {
                    parse_responses_response(&json, &self.endpoint_url, self.provider_id)
                } else {
                    parse_openai_response(&json, &self.endpoint_url, self.provider_id)
                };
                let mut response = match parsed {
                    Ok(response) => response,
                    Err(error) => {
                        if matches!(resolution.dialect, Dialect::Kimi { .. }) {
                            retain_refused_usage(req, model_id, &resolution.applied, &json);
                        }
                        return Err(error);
                    }
                };
                crate::provider::redact_model_credential(&mut response, &self.api_key);
                let reasoning_tokens = crate::provider::reasoning_breakdown(
                    &json,
                    breakdown,
                    response.usage.output_tokens,
                )?;
                (response, reasoning_tokens)
            }
        };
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
        self.gate(req)?;
        let model_id = self.model(req)?;
        crate::tool_turn::unresolved(
            req,
            crate::provider::validate_request_model(
                self.provider_id,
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
        let model_id = self.model(req)?;
        crate::tool_turn::unresolved(
            req,
            crate::provider::validate_request_model(
                self.provider_id,
                req,
                model_id,
                Some(&self.api_key),
            ),
        )?;
        let resolution =
            crate::tool_turn::unresolved(req, resolve(self.provider_id, req, model_id))?;
        self.vet_continuation(req, model_id, &resolution).map(drop)
    }

    /// A safe configured endpoint and a reasoning intent the driver can record.
    fn check_recording(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        self.gate(req)?;
        crate::tool_turn::refuse_recording(req)?;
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

    /// Receipt: the Chat Completions or Responses body `id`; the body `model`
    /// must equal the requested pin exactly (also for Kimi, which shares this
    /// driver).
    fn complete_recorded(
        &self,
        req: &InferenceRequest,
    ) -> Result<crate::provider::RecordedCompletion, ProviderError> {
        self.gate(req)?;
        crate::tool_turn::refuse_recording(req)?;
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
    /// A reviewed Responses id: one stateless Responses request with a string
    /// `input`, `max_output_tokens`, `store:false`, the reviewed
    /// `reasoning.effort` when the request carries a supported level, and no
    /// sampling parameter.
    Responses {
        reasoning_effort: Option<&'static str>,
    },
}

/// The body of a Responses rejection that keeps no excerpt: nothing the vendor wrote.
const RESPONSES_REJECTION_BODY: &str = "the provider rejected the request (details withheld)";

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
    match provider_id {
        "kimi" => {
            let plan = crate::request_plan::kimi(model_id)
                .ok_or_else(|| crate::provider::refuse_model(req))?;
            resolve_kimi(req, model_id, &plan)
        }
        "openai" => match crate::request_plan::responses(model_id) {
            Some(plan) => resolve_responses(req, model_id, &plan),
            // A Sol version the profile does not select is neither sent
            // through Responses nor promoted to Chat.
            None if crate::known_models::is_sol(model_id) => {
                Err(crate::provider::refuse_model(req))
            }
            None => resolve_plain(req, model_id),
        },
        _ => resolve_plain(req, model_id),
    }
}

fn resolve_plain(req: &InferenceRequest, model_id: &str) -> Result<Resolution, ProviderError> {
    Ok(Resolution {
        dialect: Dialect::Plain,
        applied: crate::provider::plain_applied(req, model_id)?,
    })
}

/// The output cap first, then thinking, then sampling: a model never sees a
/// neighbor of the level it was asked for, and no sampling parameter is sent.
fn resolve_responses(
    req: &InferenceRequest,
    model_id: &str,
    plan: &crate::request_plan::ResponsesPlan,
) -> Result<Resolution, ProviderError> {
    if req.options.max_tokens < crate::request_plan::RESPONSES_MIN_OUTPUT_TOKENS {
        return Err(ProviderError::Serde(
            "request refused: the output cap is below the Responses minimum".into(),
        ));
    }
    if req.options.max_tokens > plan.max_output_tokens {
        return Err(ProviderError::Serde(
            "request refused: the output cap is above the model's maximum".into(),
        ));
    }
    let mut degradations = Vec::new();
    let (effort, reasoning_effort, thinking) = match req.reasoning().effort {
        None => (None, None, ThinkingApplied::On),
        Some(asked) => {
            let wire = if asked == Effort::Off {
                "none"
            } else {
                asked.as_str()
            };
            match plan.effort_levels.iter().find(|level| **level == wire) {
                Some(level) => (
                    Some(asked),
                    Some(*level),
                    if asked == Effort::Off {
                        ThinkingApplied::Off
                    } else {
                        ThinkingApplied::On
                    },
                ),
                None => {
                    degradations.push(if asked == Effort::Off {
                        Degradation::ThinkingOffUnavailable
                    } else {
                        Degradation::EffortNotCarried
                    });
                    (None, None, ThinkingApplied::On)
                }
            }
        }
    };
    if req.options.temperature.is_some() {
        degradations.push(Degradation::SamplingNotSent);
    }
    crate::provider::refuse_unsatisfiable(req, &degradations)?;
    Ok(Resolution {
        dialect: Dialect::Responses { reasoning_effort },
        applied: AppliedParams {
            model: model_id.to_owned(),
            effort,
            thinking,
            greedy_applied: false,
            wire_output_cap: req.options.max_tokens,
            degradations,
            profile_source: crate::request_plan::PROFILE_SOURCE.into(),
            profile_verified: Some(crate::request_plan::RESPONSES_PROFILE_VERIFIED.into()),
        },
    })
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
    if let Dialect::Responses { reasoning_effort } = dialect {
        let mut body = serde_json::json!({
            "model": model_id,
            "input": req.prompt,
            "max_output_tokens": req.options.max_tokens,
            "store": false,
        });
        if let Some(level) = reasoning_effort {
            body["reasoning"] = serde_json::json!({ "effort": level });
        }
        return body;
    }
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
        Dialect::Responses { .. } => {}
    }
    body
}

/// Parse a Responses reply. Only `completed`, and `incomplete` for the output
/// cap, are answers; the usage is required of both, and a cut-off reply with
/// no visible text is an answer too. The text is that of the `output_text`
/// parts of the message items in whatever order the reply lists them; reasoning
/// items are never read. Nothing the vendor wrote is put in an error.
fn parse_responses_response(
    json: &serde_json::Value,
    endpoint_url: &str,
    provider_id: &str,
) -> Result<InferenceResponse, ProviderError> {
    let malformed = |what: &str| ProviderError::Serde(format!("malformed Responses reply: {what}"));
    let (stop_reason, cut_off) = match json.get("status").and_then(|s| s.as_str()) {
        Some("completed") => (StopReason::StopSequence, false),
        Some("incomplete") => {
            let reason = json
                .get("incomplete_details")
                .and_then(|d| d.get("reason"))
                .and_then(|r| r.as_str());
            if reason != Some("max_output_tokens") {
                return Err(malformed("incomplete reason"));
            }
            (StopReason::MaxTokens, true)
        }
        _ => return Err(malformed("status")),
    };

    let items = match json.get("output") {
        Some(serde_json::Value::Array(items)) => items.as_slice(),
        None | Some(serde_json::Value::Null) if cut_off => &[],
        _ => return Err(malformed("output")),
    };
    let mut texts: Vec<&str> = Vec::new();
    for item in items
        .iter()
        .filter(|item| item.get("type").and_then(|t| t.as_str()) == Some("message"))
    {
        let parts = match item.get("content") {
            Some(serde_json::Value::Array(parts)) => parts.as_slice(),
            None | Some(serde_json::Value::Null) => &[],
            Some(_) => return Err(malformed("message content")),
        };
        for part in parts
            .iter()
            .filter(|part| part.get("type").and_then(|t| t.as_str()) == Some("output_text"))
        {
            match part.get("text").and_then(|t| t.as_str()) {
                Some(text) => texts.push(text),
                None => return Err(malformed("output text")),
            }
        }
    }
    if texts.is_empty() && !cut_off {
        return Err(malformed("no output text"));
    }

    let usage = json.get("usage");
    let input_tokens = crate::provider::usage_count(usage, "input_tokens")?;
    let output_tokens = crate::provider::usage_count(usage, "output_tokens")?;

    Ok(InferenceResponse {
        text: texts.concat(),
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

/// A Chat reply the parser refuses for a message with no text content (the
/// member absent or an explicit `null`) on a `length` stop was still billed. When the caller captures the exchange and
/// every fallible metadata check passes (exact model receipt, input and output
/// usage, reasoning breakdown), the usage is published for the host to account;
/// the reply itself stays refused. Content is never read, so nothing the vendor
/// wrote reaches the observation, and anything else is left as the plain refusal.
fn retain_refused_usage(
    req: &InferenceRequest,
    model_id: &str,
    applied: &AppliedParams,
    json: &serde_json::Value,
) {
    if !req.captures_model_observation() {
        return;
    }
    let choice = json
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|arr| arr.first());
    let contentless_cut_off = choice.is_some_and(|choice| {
        choice.get("finish_reason").and_then(|s| s.as_str()) == Some("length")
            && choice
                .get("message")
                .and_then(|m| m.as_object())
                .is_some_and(|m| m.get("content").is_none_or(serde_json::Value::is_null))
    });
    if !contentless_cut_off {
        return;
    }
    let usage = json.get("usage");
    let (Ok(input_tokens), Ok(output_tokens)) = (
        crate::provider::usage_count(usage, "prompt_tokens"),
        crate::provider::usage_count(usage, "completion_tokens"),
    ) else {
        return;
    };
    let returned_model = crate::provider::returned_model(json.get("model"));
    if returned_model.as_deref() != Some(model_id) {
        return;
    }
    let Ok(reasoning_tokens) = crate::provider::reasoning_breakdown(
        json,
        &["usage", "completion_tokens_details", "reasoning_tokens"],
        output_tokens,
    ) else {
        return;
    };
    req.publish_model_observation(ModelObservation {
        provider_id: "kimi".into(),
        requested_model: model_id.to_owned(),
        returned_model,
        usage: TokenUsage {
            input_tokens,
            output_tokens,
        },
        applied: Applied::Recorded(applied.clone()),
        reasoning_tokens,
    });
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
    fn resumed_system_prompt_refusals_reach_openai_and_kimi_drivers() {
        use crate::provider::test_support::{assert_system_prompt_transitions, request, Canned};
        for (id, model, endpoint) in [
            ("openai", "gpt-5.6-sol", "https://api.openai.com"),
            ("openai", "gpt-6-sol", "https://api.openai.com"),
            ("openai", "gpt-6.1-sol", "https://api.openai.com"),
            ("openai", "gpt-6-luna", "https://api.openai.com"),
            ("kimi", "kimi-k3.1-pro", "https://api.moonshot.ai"),
        ] {
            let transport = Canned::new(&serde_json::json!({}));
            let secret = if id == "kimi" {
                SecretKey::KimiApiKey
            } else {
                SecretKey::OpenAiApiKey
            };
            let provider = OpenAiProvider::build(
                id,
                secret,
                maos_domain::outbound::fixture::policed(transport.clone()),
                endpoint.into(),
                Some(model.into()),
                "credential-sentinel".into(),
            )
            .unwrap();
            let req = request(InferenceOptions {
                max_tokens: 1024,
                temperature: None,
                model_id: None,
            });
            let resolution = resolve(id, &req, model).unwrap();
            let thinking = resolution.applied.thinking.as_str();
            let surface = match resolution.dialect {
                Dialect::Responses { reasoning_effort } => crate::openai_tool_turn::surface(
                    model,
                    thinking,
                    reasoning_effort.unwrap_or(""),
                ),
                Dialect::Kimi {
                    reasoning_effort, ..
                } => {
                    crate::kimi_tool_turn::surface(model, thinking, reasoning_effort.unwrap_or(""))
                }
                _ => panic!("expected tool-turn dialect"),
            };
            assert_system_prompt_transitions(
                &provider,
                &transport,
                endpoint,
                provider.generation.unwrap(),
                &surface,
                req,
            );
        }
    }

    #[test]
    fn credential_store_failures_degrade_to_unconfigured() {
        let result = OpenAiProvider::new(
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
            maos_domain::outbound::fixture::policed(transport),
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
            maos_domain::outbound::fixture::policed(transport),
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
            maos_domain::outbound::fixture::policed(transport),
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
            maos_domain::outbound::fixture::policed(transport.clone()),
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

    /// Synthetic documented-shape replies: an explicit null content on a cut-off
    /// Kimi Chat reply. None of these is a capture and none claims the vendor
    /// sends this shape.
    mod kimi_refused_usage {
        use super::*;
        use crate::provider::test_support::{captured, request, Canned};
        use maos_domain::ports::inference::{
            Effort, ModelObservation, ReasoningIntent, TokenUsage, Unsatisfiable,
        };
        use serde_json::{json, Value};
        use std::sync::{Arc, Mutex};

        const PIN: &str = "kimi-k3.1-pro";
        const KEY: &str = "fake-key-0123456789";

        fn kimi(wire: &Arc<Canned>) -> OpenAiProvider {
            OpenAiProvider::compatible(
                "kimi",
                SecretKey::KimiApiKey,
                maos_domain::outbound::fixture::policed(wire.clone()),
                "https://api.moonshot.ai".into(),
                PIN.into(),
                Some(Arc::new(StaticSecretStore(KEY.into()))),
            )
            .unwrap()
        }

        fn options() -> InferenceOptions {
            InferenceOptions {
                max_tokens: 64,
                temperature: None,
                model_id: None,
            }
        }

        fn null_reply() -> Value {
            json!({
                "model": PIN,
                "choices": [{
                    "message": { "content": null, "reasoning_content": "REASONING-MARKER" },
                    "finish_reason": "length"
                }],
                "usage": { "prompt_tokens": 11, "completion_tokens": 7 }
            })
        }

        fn edited(edit: impl FnOnce(&mut Value)) -> Value {
            let mut reply = null_reply();
            edit(&mut reply);
            reply
        }

        /// The host side of one exchange: a fresh capture slot per call, and the
        /// usage of whatever the driver published accounted once.
        #[derive(Default)]
        struct CountingHost {
            accounted: Mutex<Vec<(u32, u32)>>,
        }

        impl CountingHost {
            fn complete(
                &self,
                provider: &dyn Provider,
                req: InferenceRequest,
            ) -> (
                Result<InferenceResponse, ProviderError>,
                Option<ModelObservation>,
            ) {
                let (req, slot) = captured(req);
                let result = provider.complete(&req);
                let observation = slot.get().cloned();
                if let Some(seen) = &observation {
                    let TokenUsage {
                        input_tokens,
                        output_tokens,
                    } = seen.usage;
                    self.accounted
                        .lock()
                        .unwrap()
                        .push((input_tokens, output_tokens));
                }
                (result, observation)
            }

            fn accounted(&self) -> Vec<(u32, u32)> {
                self.accounted.lock().unwrap().clone()
            }
        }

        #[test]
        fn kimi_refused_usage_is_accounted_once_and_the_reply_stays_refused() {
            let wire = Canned::new(&null_reply());
            let provider = kimi(&wire);
            let host = CountingHost::default();
            let (result, observation) = host.complete(&provider, request(options()));
            let Err(ProviderError::Serde(message)) = result else {
                panic!("a null-content reply is refused, never an answer");
            };
            assert!(!message.contains("REASONING-MARKER"), "{message}");
            assert_eq!(wire.calls(), 1);
            assert_eq!(host.accounted(), vec![(11, 7)]);
            let observation = observation.expect("billed usage is published");
            assert!(observation.matches());
            assert_eq!(observation.provider_id, "kimi");
            assert_eq!(observation.requested_model, PIN);
            assert_eq!(observation.reasoning_tokens, None);
            assert!(
                matches!(&observation.applied, Applied::Recorded(applied) if applied.model == PIN)
            );
        }

        #[test]
        fn kimi_refused_usage_keeps_a_valid_reasoning_breakdown() {
            let reply = edited(|reply| {
                reply["usage"]["completion_tokens_details"] = json!({ "reasoning_tokens": 3 });
            });
            let wire = Canned::new(&reply);
            let host = CountingHost::default();
            let (result, observation) = host.complete(&kimi(&wire), request(options()));
            assert!(matches!(result, Err(ProviderError::Serde(_))));
            assert_eq!(observation.unwrap().reasoning_tokens, Some(3));
            assert_eq!(host.accounted(), vec![(11, 7)]);
        }

        /// Both sending methods retain the billed usage of a cut-off reply whose
        /// message carries no text, whether `content` is absent or `null`.
        #[test]
        fn kimi_refused_usage_is_retained_for_an_absent_or_null_content_on_both_paths() {
            for (name, reply) in [
                ("null", null_reply()),
                (
                    "absent",
                    edited(|r| {
                        r["choices"][0]["message"]
                            .as_object_mut()
                            .unwrap()
                            .remove("content");
                    }),
                ),
            ] {
                let wire = Canned::new(&reply);
                let provider = kimi(&wire);
                let (req, slot) = captured(request(options()));
                let Err(ProviderError::Serde(message)) = provider.complete(&req) else {
                    panic!("{name}: a contentless reply is refused");
                };
                assert!(!message.contains("REASONING-MARKER"), "{name}: {message}");
                let seen = slot.get().expect("complete retains the usage");
                assert_eq!((seen.usage.input_tokens, seen.usage.output_tokens), (11, 7));
                assert!(seen.matches(), "{name}");

                let (req, slot) = captured(request(options()));
                let Err(ProviderError::Serde(message)) = provider.complete_recorded(&req) else {
                    panic!("{name}: a contentless reply is refused when recorded");
                };
                assert!(!message.contains("REASONING-MARKER"), "{name}: {message}");
                let seen = slot.get().expect("complete_recorded retains the usage");
                assert_eq!((seen.usage.input_tokens, seen.usage.output_tokens), (11, 7));
                assert_eq!(wire.calls(), 2, "{name}");
            }
        }

        #[test]
        fn kimi_refused_usage_is_not_published_for_any_other_refusal() {
            let cases: Vec<(&str, Value)> = vec![
                (
                    "usage absent",
                    edited(|r| drop(r.as_object_mut().unwrap().remove("usage"))),
                ),
                (
                    "input tokens absent",
                    edited(|r| {
                        r["usage"].as_object_mut().unwrap().remove("prompt_tokens");
                    }),
                ),
                (
                    "output tokens absent",
                    edited(|r| {
                        r["usage"]
                            .as_object_mut()
                            .unwrap()
                            .remove("completion_tokens");
                    }),
                ),
                (
                    "output tokens negative",
                    edited(|r| r["usage"]["completion_tokens"] = json!(-1)),
                ),
                (
                    "model absent",
                    edited(|r| drop(r.as_object_mut().unwrap().remove("model"))),
                ),
                (
                    "model mismatched",
                    edited(|r| r["model"] = json!("kimi-k3.2-pro")),
                ),
                (
                    "breakdown above output",
                    edited(|r| {
                        r["usage"]["completion_tokens_details"] = json!({ "reasoning_tokens": 99 });
                    }),
                ),
                (
                    "message not an object",
                    edited(|r| r["choices"][0]["message"] = json!("text")),
                ),
                (
                    "message absent",
                    edited(|r| {
                        r["choices"][0].as_object_mut().unwrap().remove("message");
                    }),
                ),
                (
                    "content not a string",
                    edited(|r| r["choices"][0]["message"]["content"] = json!(5)),
                ),
                (
                    "stop with null",
                    edited(|r| r["choices"][0]["finish_reason"] = json!("stop")),
                ),
                (
                    "finish absent",
                    edited(|r| {
                        r["choices"][0]
                            .as_object_mut()
                            .unwrap()
                            .remove("finish_reason");
                    }),
                ),
                ("no choices", edited(|r| r["choices"] = json!([]))),
            ];
            for (name, reply) in cases {
                let wire = Canned::new(&reply);
                let provider = kimi(&wire);
                let host = CountingHost::default();
                let (result, observation) = host.complete(&provider, request(options()));
                assert!(matches!(result, Err(ProviderError::Serde(_))), "{name}");
                assert!(observation.is_none(), "{name}");
                assert_eq!(host.accounted(), vec![], "{name}");
                assert_eq!(wire.calls(), 1, "{name}");
                // Without a capture slot the same reply is the same refusal.
                assert!(
                    matches!(
                        provider.complete(&request(options())),
                        Err(ProviderError::Serde(_))
                    ),
                    "{name}"
                );
            }
        }

        #[test]
        fn kimi_refused_usage_does_not_reach_another_identity_or_a_slotless_caller() {
            let wire = Canned::new(&edited(|r| r["model"] = json!("gpt-4o-mini")));
            let openai = OpenAiProvider::with_api_key(
                maos_domain::outbound::fixture::policed(wire.clone()),
                "https://api.openai.com".into(),
                "gpt-4o-mini".into(),
                KEY.into(),
            )
            .unwrap();
            let host = CountingHost::default();
            let (result, observation) = host.complete(&openai, request(options()));
            assert!(matches!(result, Err(ProviderError::Serde(_))));
            assert!(observation.is_none());
            assert_eq!(host.accounted(), vec![]);

            let wire = Canned::new(&null_reply());
            assert!(matches!(
                kimi(&wire).complete(&request(options())),
                Err(ProviderError::Serde(_))
            ));
        }

        #[test]
        fn kimi_refused_usage_leaves_accepted_shapes_unchanged() {
            let host = CountingHost::default();
            for (content, stop, expected) in [
                (json!(""), "length", StopReason::MaxTokens),
                (json!("answer"), "stop", StopReason::StopSequence),
                (json!("cut"), "length", StopReason::MaxTokens),
            ] {
                let reply = edited(|r| {
                    r["choices"][0]["message"]["content"] = content.clone();
                    r["choices"][0]["finish_reason"] = json!(stop);
                });
                let wire = Canned::new(&reply);
                let (result, observation) = host.complete(&kimi(&wire), request(options()));
                let response = result.expect("an accepted shape stays an answer");
                assert_eq!(response.text, content.as_str().unwrap());
                assert_eq!(response.stop_reason, expected);
                assert_eq!(
                    (response.usage.input_tokens, response.usage.output_tokens),
                    (11, 7)
                );
                assert!(observation.unwrap().matches());
            }
            assert_eq!(host.accounted(), vec![(11, 7); 3]);

            let wire = Canned::new(&json!({
                "model": "gpt-4o-mini",
                "choices": [{ "message": { "content": "hi" }, "finish_reason": "stop" }],
                "usage": { "prompt_tokens": 2, "completion_tokens": 3 }
            }));
            let openai = OpenAiProvider::with_api_key(
                maos_domain::outbound::fixture::policed(wire),
                "https://api.openai.com".into(),
                "gpt-4o-mini".into(),
                KEY.into(),
            )
            .unwrap();
            assert_eq!(openai.complete(&request(options())).unwrap().text, "hi");
        }

        fn refusing(
            temperature: Option<f32>,
            effort: Option<Effort>,
            pin: Option<&str>,
        ) -> InferenceRequest {
            request(InferenceOptions {
                max_tokens: 64,
                temperature,
                model_id: pin.map(str::to_owned),
            })
            .with_reasoning(ReasoningIntent {
                effort,
                if_unsatisfiable: Unsatisfiable::Refuse,
            })
        }

        /// Intent the driver cannot send is refused by every entry point before
        /// the transport; the ordering against a budget reservation is covered by
        /// the guarded-provider tests of the binary crate.
        #[test]
        fn kimi_refused_usage_intent_refusals_precede_the_transport() {
            let refused = [
                ("sampling fixed", refusing(Some(0.5), None, None)),
                ("thinking off", refusing(None, Some(Effort::Off), None)),
            ];
            for (name, req) in &refused {
                let wire = Canned::new(&null_reply());
                let provider = kimi(&wire);
                assert!(provider.check_intent(req).is_err(), "{name}: check_intent");
                assert!(
                    provider.check_recording(req).is_err(),
                    "{name}: check_recording"
                );
                assert!(provider.complete(req).is_err(), "{name}: complete");
                assert!(
                    provider.complete_recorded(req).is_err(),
                    "{name}: complete_recorded"
                );
                assert_eq!(wire.calls(), 0, "{name}: no transport call");
            }
            // The OpenAI driver, on a model that cannot carry the effort.
            let wire = Canned::new(&null_reply());
            let openai = OpenAiProvider::with_api_key(
                maos_domain::outbound::fixture::policed(wire.clone()),
                "https://api.openai.com".into(),
                "gpt-4o-mini".into(),
                KEY.into(),
            )
            .unwrap();
            let req = refusing(None, Some(Effort::High), None);
            assert!(openai.complete(&req).is_err() && openai.complete_recorded(&req).is_err());
            assert!(openai.check_intent(&req).is_err() && openai.check_recording(&req).is_err());
            assert_eq!(wire.calls(), 0);
        }
    }
}
