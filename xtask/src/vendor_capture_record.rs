//! Transport-independent capture execution. This module never writes files or logs.
use crate::vendor_capture::{safe_request_id, scrub, Capture, Leg, SCHEMA_VERSION, UNAVAILABLE};
use crate::vendor_capture_price::{Attempt, Budget, Profile};
use chrono::{DateTime, NaiveDate, Utc};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub vendor: String,
    pub endpoint: String,
    pub model: String,
    #[serde(default)]
    pub api_version: Option<String>,
    pub input_tokens_bound: u64,
    pub output_tokens_bound: u64,
    pub charges: Vec<String>,
    pub body: Value,
}

pub struct Reply {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
    pub timestamp: DateTime<Utc>,
}

/// The credential is supplied separately from the request and is never printable.
pub trait Transport {
    fn send(&mut self, request: &Request, body: &[u8], credential: &str) -> Result<Reply, ()>;
    fn permits_test_prices(&self) -> bool {
        false
    }
}

pub struct Run<'a> {
    pub scenario: &'a str,
    pub recorder: &'a str,
    pub tool_version: &'a str,
    pub credential: &'a str,
    pub profile: &'a Profile,
    pub confirmed: bool,
    pub today: NaiveDate,
    pub cap_nanos: u64,
}

fn inspectable(value: &Value, field: &str, enclosing_type: Option<&str>) -> bool {
    match value {
        Value::Object(map) => {
            let kind = map.get("type").and_then(Value::as_str);
            map.iter().all(|(key, item)| inspectable(item, key, kind))
        }
        Value::Array(items) => items
            .iter()
            .all(|item| inspectable(item, field, enclosing_type)),
        Value::String(text) => {
            let opaque = text.len() >= 128
                && text.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'_' | b'-')
                });
            let known_artifact = matches!(
                field,
                "signature" | "thoughtSignature" | "encrypted_content"
            ) || (field == "data"
                && enclosing_type == Some("redacted_thinking"));
            !opaque || known_artifact
        }
        _ => true,
    }
}

fn validate_text_request(value: &Value) -> Result<(), &'static str> {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                let lowered = key.to_ascii_lowercase();
                if lowered.contains("image")
                    || lowered.contains("audio")
                    || lowered.contains("video")
                    || matches!(
                        lowered.as_str(),
                        "file_data"
                            | "filedata"
                            | "inline_data"
                            | "inlinedata"
                            | "web_search"
                            | "computer_use"
                            | "code_execution"
                    )
                {
                    return Err("unpriced request feature");
                }
                if key == "type" {
                    if let Some(kind) = value.as_str() {
                        if !matches!(
                            kind,
                            "text"
                                | "input_text"
                                | "output_text"
                                | "message"
                                | "function"
                                | "function_call"
                                | "function_call_output"
                                | "reasoning"
                                | "thinking"
                                | "redacted_thinking"
                                | "tool_use"
                                | "tool_result"
                                | "object"
                                | "string"
                                | "number"
                                | "integer"
                                | "boolean"
                                | "array"
                                | "null"
                        ) {
                            return Err("unknown request feature");
                        }
                    }
                }
                validate_text_request(value)?;
            }
        }
        Value::Array(values) => {
            for value in values {
                validate_text_request(value)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Refuses the whole run before transport unless every declared leg is bounded and priced.
/// Transport errors are intentionally collapsed and never expose response bodies.
pub fn validate_plan(run: &Run<'_>, requests: &[Request]) -> Result<Vec<u64>, &'static str> {
    if run.credential.is_empty()
        || run.scenario.trim().is_empty()
        || run.recorder.trim().is_empty()
        || run.tool_version.trim().is_empty()
        || requests.is_empty()
    {
        return Err("missing capture inputs");
    }
    if requests
        .iter()
        .any(|request| request.vendor != requests[0].vendor)
    {
        return Err("one vendor per capture");
    }
    for metadata in [run.scenario, run.recorder, run.tool_version] {
        let mut value = Value::String(metadata.into());
        if scrub(&mut value, run.credential)? {
            return Err("private capture metadata");
        }
    }
    let mut estimates = Vec::with_capacity(requests.len());
    let mut preflight = Budget::new(run.cap_nanos)?;
    for request in requests {
        let object = request.body.as_object().ok_or("invalid request body")?;
        let allowed: &[&str] = match request.vendor.as_str() {
            "openai" => &[
                "model",
                "max_output_tokens",
                "input",
                "tools",
                "tool_choice",
                "include",
                "reasoning",
                "store",
                "temperature",
            ],
            "anthropic" => &[
                "model",
                "max_tokens",
                "messages",
                "tools",
                "tool_choice",
                "thinking",
                "system",
                "temperature",
            ],
            "kimi" => &[
                "model",
                "max_tokens",
                "messages",
                "tools",
                "tool_choice",
                "temperature",
            ],
            "gemini" => &[
                "contents",
                "generationConfig",
                "tools",
                "toolConfig",
                "systemInstruction",
            ],
            _ => return Err("unknown vendor"),
        };
        if object.keys().any(|key| !allowed.contains(&key.as_str())) {
            return Err("unknown request option");
        }
        if request.vendor == "openai" && object.get("store") != Some(&Value::Bool(false)) {
            return Err("explicit non-storing request required");
        }
        if let Some(include) = object.get("include") {
            if request.vendor != "openai"
                || !include.as_array().is_some_and(|values| {
                    values
                        .iter()
                        .all(|value| value.as_str() == Some("reasoning.encrypted_content"))
                })
            {
                return Err("unpriced include option");
            }
        }
        if let Some(config) = object.get("generationConfig") {
            let config = config.as_object().ok_or("invalid generation options")?;
            if config.keys().any(|key| {
                ![
                    "maxOutputTokens",
                    "temperature",
                    "topP",
                    "topK",
                    "stopSequences",
                ]
                .contains(&key.as_str())
            }) {
                return Err("unpriced generation option");
            }
        }
        if let Some(tools) = object.get("tools") {
            for tool in tools.as_array().ok_or("invalid tools")? {
                let tool = tool.as_object().ok_or("invalid tool")?;
                let allowed_tool = match request.vendor.as_str() {
                    "openai" => {
                        tool.get("type").and_then(Value::as_str) == Some("function")
                            && tool.keys().all(|key| {
                                ["type", "name", "description", "parameters", "strict"]
                                    .contains(&key.as_str())
                            })
                    }
                    "kimi" => {
                        tool.get("type").and_then(Value::as_str) == Some("function")
                            && tool
                                .keys()
                                .all(|key| ["type", "function"].contains(&key.as_str()))
                    }
                    "anthropic" => {
                        tool.get("name").and_then(Value::as_str).is_some()
                            && tool.keys().all(|key| {
                                ["name", "description", "input_schema"].contains(&key.as_str())
                            })
                    }
                    "gemini" => {
                        tool.contains_key("functionDeclarations")
                            && tool.keys().all(|key| key == "functionDeclarations")
                    }
                    _ => false,
                };
                if !allowed_tool {
                    return Err("unpriced tool");
                }
            }
        }
        validate_text_request(&request.body)?;
        if request.model.is_empty()
            || !request
                .model
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            return Err("invalid request model");
        }
        let endpoint_ok = match request.vendor.as_str() {
            "openai" => request.endpoint == "https://api.openai.com/v1/responses",
            "anthropic" => request.endpoint == "https://api.anthropic.com/v1/messages",
            "kimi" => request.endpoint == "https://api.moonshot.ai/v1/chat/completions",
            "gemini" => {
                request.endpoint
                    == format!(
                    "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
                    request.model
                )
            }
            _ => false,
        };
        if !endpoint_ok {
            return Err("invalid vendor endpoint");
        }
        if request.vendor == "anthropic" && request.api_version.is_none() {
            return Err("anthropic API version required");
        }
        if request.api_version.is_some()
            && !matches!(request.vendor.as_str(), "anthropic" | "openai")
        {
            return Err("API version not supported");
        }
        if let Some(version) = &request.api_version {
            if version.is_empty()
                || version.len() > 128
                || !version
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
            {
                return Err("invalid API version");
            }
            let mut value = Value::String(version.clone());
            if scrub(&mut value, run.credential)? {
                return Err("private request metadata");
            }
        }
        for metadata in [&request.endpoint, &request.model, &request.vendor] {
            let mut value = Value::String(metadata.clone());
            if scrub(&mut value, run.credential)? {
                return Err("private request metadata");
            }
        }
        let output = match request.vendor.as_str() {
            "openai" => object.get("max_output_tokens"),
            "anthropic" | "kimi" => object.get("max_tokens"),
            "gemini" => object
                .get("generationConfig")
                .and_then(|v| v.get("maxOutputTokens")),
            _ => return Err("unknown vendor"),
        }
        .and_then(Value::as_u64)
        .ok_or("missing output bound")?;
        if output != request.output_tokens_bound {
            return Err("output bound mismatch");
        }
        if request.vendor != "gemini"
            && object.get("model").and_then(Value::as_str) != Some(&request.model)
        {
            return Err("model mismatch");
        }
        let size = serde_json::to_vec(&request.body)
            .map_err(|_| "invalid request body")?
            .len() as u64;
        if size > request.input_tokens_bound {
            return Err("input bound too small");
        }
        let amount = run.profile.estimate(
            &Attempt {
                vendor: &request.vendor,
                model: &request.model,
                input_tokens_bound: request.input_tokens_bound,
                output_tokens_bound: request.output_tokens_bound,
                charges: &request.charges,
            },
            run.today,
            run.confirmed,
        )?;
        preflight.reserve(amount)?;
        estimates.push(amount);
    }
    Ok(estimates)
}

pub struct Execution {
    pub estimates: Vec<u64>,
    pub fits: bool,
    pub capture: Option<(Capture, String)>,
}

pub fn execute<T: Transport>(
    run: &Run<'_>,
    requests: &[Request],
    transport: &mut T,
    dry_run: bool,
) -> Result<Execution, &'static str> {
    if run.cap_nanos == 0 {
        return Err("positive cap required");
    }
    let mut expanded = Run {
        scenario: run.scenario,
        recorder: run.recorder,
        tool_version: run.tool_version,
        credential: run.credential,
        profile: run.profile,
        confirmed: run.confirmed,
        today: run.today,
        cap_nanos: u64::MAX,
    };
    if run.profile.test_only && !transport.permits_test_prices() {
        return Err("synthetic prices cannot authorize live transport");
    }
    let estimates = validate_plan(&expanded, requests)?;
    let total = estimates
        .iter()
        .try_fold(0u64, |total, amount| total.checked_add(*amount))
        .ok_or("budget overflow")?;
    let fits = total <= run.cap_nanos;
    let capture = if !dry_run && fits {
        expanded.cap_nanos = run.cap_nanos;
        Some(record(&expanded, requests, transport)?)
    } else {
        None
    };
    Ok(Execution {
        estimates,
        fits,
        capture,
    })
}

pub fn record<T: Transport>(
    run: &Run<'_>,
    requests: &[Request],
    transport: &mut T,
) -> Result<(Capture, String), &'static str> {
    if run.profile.test_only && !transport.permits_test_prices() {
        return Err("synthetic prices cannot authorize live transport");
    }
    let estimates = validate_plan(run, requests)?;
    let mut budget = Budget::new(run.cap_nanos)?;
    let mut capture = Capture {
        schema_version: SCHEMA_VERSION,
        classification: "candidate".into(),
        scenario: run.scenario.into(),
        recorder: run.recorder.into(),
        tool_version: run.tool_version.into(),
        legs: Vec::new(),
    };
    for (index, request) in requests.iter().enumerate() {
        let raw_request = crate::vendor_capture_wire::render(
            &request.body,
            capture.legs.last().map(|leg| leg.response_raw.as_str()),
        )?;
        if raw_request.len() as u64 > request.input_tokens_bound {
            return Err("resolved input bound too small");
        }
        crate::vendor_capture_wire::validate(&raw_request)?;
        let mut request_body: Value =
            serde_json::from_str(&raw_request).map_err(|_| "invalid request body")?;
        validate_text_request(&request_body)?;
        if !inspectable(&request_body, "", None) {
            return Err("unknown opaque content");
        }
        if scrub(&mut request_body, run.credential)? {
            return Err("private data would alter replay artifact");
        }
        budget.reserve(estimates[index])?;
        let started = Utc::now();
        let reply = transport
            .send(request, raw_request.as_bytes(), run.credential)
            .map_err(|_| "transport failed")?;
        if !(200..300).contains(&reply.status) {
            return Err("vendor request failed");
        }
        let identifiers: Vec<&str> = reply
            .headers
            .iter()
            .filter_map(|(name, value)| {
                let name = name.to_ascii_lowercase();
                (name.contains("account")
                    || name.contains("organization")
                    || name.contains("org-")
                    || name.contains("project")
                    || name.contains("tenant")
                    || name.contains("workspace"))
                .then_some(value.as_str())
            })
            .collect();
        let version = request
            .api_version
            .as_ref()
            .or_else(|| match request.vendor.as_str() {
                "anthropic" => reply.headers.get("anthropic-version"),
                "openai" => reply.headers.get("openai-version"),
                _ => None,
            });
        let safe_version = match version {
            Some(version) => {
                let mut value = Value::String(version.clone());
                if scrub(&mut value, run.credential)?
                    || identifiers
                        .iter()
                        .any(|id| !id.is_empty() && version.contains(id))
                    || version.is_empty()
                    || version.len() > 128
                    || !version
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
                {
                    "redacted".to_string()
                } else {
                    version.clone()
                }
            }
            None => UNAVAILABLE.into(),
        };
        let id = reply
            .headers
            .get("x-request-id")
            .or_else(|| reply.headers.get("request-id"));
        let request_id = safe_request_id(id.map(String::as_str), run.credential, &identifiers);
        let mut response_headers = BTreeMap::new();
        if reply
            .headers
            .get("content-type")
            .is_some_and(|v| v.eq_ignore_ascii_case("application/json"))
        {
            response_headers.insert("content-type".into(), "application/json".into());
        }
        let raw_response = String::from_utf8(reply.body).map_err(|_| "invalid response body")?;
        crate::vendor_capture_wire::validate(&raw_response)?;
        let mut response_body: Value =
            serde_json::from_str(&raw_response).map_err(|_| "invalid response body")?;
        if !inspectable(&response_body, "", None) {
            return Err("unknown opaque content");
        }
        // A changed payload may contain a signed artifact; never persist an altered one.
        if scrub(&mut response_body, run.credential)? {
            return Err("private data would alter replay artifact");
        }
        let usage = response_body
            .get("usage")
            .or_else(|| response_body.get("usageMetadata"))
            .cloned()
            .unwrap_or_else(|| Value::String(UNAVAILABLE.into()));
        let echoed = response_body
            .get("model")
            .and_then(Value::as_str)
            .or_else(|| response_body.get("modelVersion").and_then(Value::as_str))
            .unwrap_or(UNAVAILABLE)
            .to_owned();
        capture.legs.push(Leg {
            sequence: index as u32,
            vendor: request.vendor.clone(),
            endpoint: request.endpoint.clone(),
            requested_model: request.model.clone(),
            echoed_model: echoed,
            api_version: safe_version,
            request_timestamp: started.to_rfc3339(),
            response_timestamp: reply.timestamp.to_rfc3339(),
            status: reply.status,
            response_headers,
            request_id,
            request: request_body,
            response: response_body,
            request_raw: raw_request,
            response_raw_sha256: hex::encode(Sha256::digest(raw_response.as_bytes())),
            response_raw: raw_response,
            input_tokens_bound: request.input_tokens_bound,
            output_tokens_bound: request.output_tokens_bound,
            reserved_usd_nanos: estimates[index],
            usage,
            digest: String::new(),
        });
    }
    let anchor = capture.seal()?;
    if capture.verify(&anchor)? != "unreviewed" {
        return Err("candidate is not eligible for capture");
    }
    Ok((capture, anchor))
}
