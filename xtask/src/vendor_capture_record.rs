//! Transport-independent capture execution. This module never writes files or logs.
use crate::vendor_capture::{
    safe_request_id, scrub, valid_endpoint, Capture, Leg, SCHEMA_VERSION, UNAVAILABLE,
};
use crate::vendor_capture_price::{Attempt, Budget, Profile};
use crate::vendor_capture_privacy::{contains_sensitive, sensitive_headers};
use crate::vendor_capture_schema::{self, Direction};
use chrono::{DateTime, NaiveDate, Utc};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{self, Write};

pub const MAX_RESPONSE_BYTES: usize = 256 * 1024;
pub const MAX_FIXTURE_BYTES: usize = 8 * 1024 * 1024;

fn encoded_size<T: serde::Serialize + ?Sized>(value: &T) -> Result<usize, &'static str> {
    struct Counter(usize);
    impl Write for Counter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 = self
                .0
                .checked_add(bytes.len())
                .ok_or_else(|| io::Error::other("size overflow"))?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut counter = Counter(0);
    serde_json::to_writer(&mut counter, value).map_err(|_| "fixture too large")?;
    Ok(counter.0)
}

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
    #[serde(default)]
    pub approved_tool_arguments: Vec<Value>,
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
    fn today(&self) -> NaiveDate {
        Utc::now().date_naive()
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

pub(crate) fn inspectable(vendor: &str, value: &Value) -> bool {
    fn walk(
        vendor: &str,
        value: &Value,
        path: &mut Vec<String>,
        enclosing_type: Option<&str>,
    ) -> bool {
        let field = path.last().map(String::as_str).unwrap_or("");
        if (matches!(
            field,
            "signature" | "thoughtSignature" | "encrypted_content"
        ) || (field == "data" && enclosing_type == Some("redacted_thinking")))
            && !value.is_string()
        {
            return false;
        }
        match value {
            Value::Object(map) => {
                let kind = map.get("type").and_then(Value::as_str);
                for (key, item) in map {
                    path.push(key.clone());
                    let safe = walk(vendor, item, path, kind);
                    path.pop();
                    if !safe {
                        return false;
                    }
                }
                true
            }
            Value::Array(items) => {
                path.push("*".into());
                for item in items {
                    if !walk(vendor, item, path, enclosing_type) {
                        path.pop();
                        return false;
                    }
                }
                path.pop();
                true
            }
            Value::String(text) => {
                let path: Vec<&str> = path.iter().map(String::as_str).collect();
                let field = path.last().copied().unwrap_or("");
                let artifact_field = matches!(
                    field,
                    "signature" | "thoughtSignature" | "encrypted_content"
                ) || (field == "data"
                    && enclosing_type == Some("redacted_thinking"));
                let exact_artifact = match (vendor, path.as_slice(), enclosing_type) {
                    (
                        "openai",
                        ["output", "*", "encrypted_content"] | ["input", "*", "encrypted_content"],
                        Some("reasoning"),
                    ) => true,
                    (
                        "anthropic",
                        ["content", "*", "signature"]
                        | ["messages", "*", "content", "*", "signature"],
                        Some("thinking"),
                    ) => true,
                    (
                        "anthropic",
                        ["content", "*", "data"] | ["messages", "*", "content", "*", "data"],
                        Some("redacted_thinking"),
                    ) => true,
                    (
                        "gemini",
                        ["candidates", "*", "content", "parts", "*", "thoughtSignature"]
                        | ["contents", "*", "parts", "*", "thoughtSignature"],
                        _,
                    ) => true,
                    (
                        "kimi",
                        ["choices", "*", "message", "reasoning_content"]
                        | ["messages", "*", "reasoning_content"],
                        _,
                    ) => true,
                    _ => false,
                };
                let alphabet = text.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'_' | b'-')
                });
                if artifact_field {
                    return exact_artifact && !text.is_empty() && text.len() <= 8192 && alphabet;
                }
                if field == "reasoning_content" {
                    return vendor == "kimi" && exact_artifact && text.len() <= 8192;
                }
                !(text.len() >= 128 && alphabet)
            }
            _ => true,
        }
    }
    walk(vendor, value, &mut Vec::new(), None)
}

pub(crate) fn validate_tool_arguments(
    value: &Value,
    approved: &[Value],
) -> Result<(), &'static str> {
    fn checked(value: &Value, approved: &[Value]) -> Result<(), &'static str> {
        let parsed = match value {
            Value::String(text) => {
                crate::vendor_capture_wire::validate(text).map_err(|_| "invalid tool arguments")?;
                serde_json::from_str::<Value>(text).map_err(|_| "invalid tool arguments")?
            }
            value => value.clone(),
        };
        if !approved.contains(&parsed) {
            return Err("unapproved tool arguments");
        }
        Ok(())
    }
    match value {
        Value::Object(map) => {
            let kind = map.get("type").and_then(Value::as_str);
            if kind == Some("function_call") {
                checked(
                    map.get("arguments").ok_or("missing tool arguments")?,
                    approved,
                )?;
            }
            if kind == Some("tool_use") {
                checked(map.get("input").ok_or("missing tool arguments")?, approved)?;
            }
            if let Some(function) = map.get("functionCall") {
                let function = function.as_object().ok_or("invalid tool call")?;
                checked(
                    function.get("args").ok_or("missing tool arguments")?,
                    approved,
                )?;
            }
            if let Some(function) = map.get("function") {
                if let Some(arguments) = function.get("arguments") {
                    checked(arguments, approved)?;
                }
            }
            for child in map.values() {
                validate_tool_arguments(child, approved)?;
            }
        }
        Value::Array(values) => {
            for child in values {
                validate_tool_arguments(child, approved)?;
            }
        }
        _ => {}
    }
    Ok(())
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
                                | "auto"
                                | "adaptive"
                                | "enabled"
                                | "disabled"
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

fn estimate_for(run: &Run<'_>, request: &Request, today: NaiveDate) -> Result<u64, &'static str> {
    run.profile.estimate(
        &Attempt {
            vendor: &request.vendor,
            model: &request.model,
            input_tokens_bound: request.input_tokens_bound,
            output_tokens_bound: request.output_tokens_bound,
            charges: &request.charges,
        },
        today,
        run.confirmed,
    )
}

/// Refuses the whole run before transport unless every declared leg is bounded and priced.
/// Transport errors are intentionally collapsed and never expose response bodies.
pub fn validate_plan(run: &Run<'_>, requests: &[Request]) -> Result<Vec<u64>, &'static str> {
    if run.credential.is_empty()
        || run.scenario.trim().is_empty()
        || run.recorder.trim().is_empty()
        || run.tool_version.trim().is_empty()
        || [run.scenario, run.recorder, run.tool_version]
            .iter()
            .any(|value| value.len() > 256)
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
    for request in requests {
        for approved in &request.approved_tool_arguments {
            let mut checked = approved.clone();
            if scrub(&mut checked, run.credential)?
                || !inspectable(&request.vendor, approved)
                || contains_sensitive(approved, run.credential, &[])
            {
                return Err("private approved tool input");
            }
        }
    }
    let planned = serde_json::to_value(&(run.scenario, run.recorder, run.tool_version, requests))
        .map_err(|_| "invalid capture plan")?;
    if contains_sensitive(&planned, run.credential, &[]) {
        return Err("private material in capture plan");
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
                "parallel_tool_calls",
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
                "max_completion_tokens",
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
                    "thinkingConfig",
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
        vendor_capture_schema::validate(&request.vendor, Direction::Request, &request.body, true)?;
        if request.approved_tool_arguments.len() > 128 {
            return Err("too many approved tool inputs");
        }
        if request.model.is_empty()
            || request.model.len() > 128
            || !request
                .model
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            return Err("invalid request model");
        }
        if !valid_endpoint(&request.vendor, &request.model, &request.endpoint) {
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
            "anthropic" => object.get("max_tokens"),
            "kimi" => match (
                object.get("max_tokens"),
                object.get("max_completion_tokens"),
            ) {
                (Some(value), None) | (None, Some(value)) => Some(value),
                _ => None,
            },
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
        let amount = estimate_for(run, request, run.today)?;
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
    let mut known_headers = Vec::<String>::new();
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
        let capacity = raw_request
            .len()
            .checked_mul(12)
            .and_then(|size| size.checked_add(encoded_size(&request.approved_tool_arguments).ok()?))
            .and_then(|size| size.checked_add(MAX_RESPONSE_BYTES * 18 + 16_384))
            .and_then(|size| size.checked_add(capture.legs.len().checked_add(1)?.checked_mul(64)?))
            .and_then(|size| size.checked_add(encoded_size(&capture).ok()?))
            .ok_or("fixture size overflow")?;
        if capacity > MAX_FIXTURE_BYTES {
            return Err("insufficient fixture capacity");
        }
        crate::vendor_capture_wire::validate(&raw_request)?;
        let mut request_body: Value =
            serde_json::from_str(&raw_request).map_err(|_| "invalid request body")?;
        validate_text_request(&request_body)?;
        vendor_capture_schema::validate(&request.vendor, Direction::Request, &request_body, false)?;
        validate_tool_arguments(&request_body, &request.approved_tool_arguments)?;
        if !inspectable(&request.vendor, &request_body) {
            return Err("unknown opaque content");
        }
        if scrub(&mut request_body, run.credential)?
            || contains_sensitive(&request_body, run.credential, &known_headers)
        {
            return Err("private data would alter replay artifact");
        }
        let current_estimate = estimate_for(run, request, transport.today())?;
        if current_estimate != estimates[index] {
            return Err("price changed after planning");
        }
        budget.reserve(current_estimate)?;
        let started = Utc::now();
        if estimate_for(run, request, transport.today())? != current_estimate {
            return Err("price changed before dispatch");
        }
        let reply = transport
            .send(request, raw_request.as_bytes(), run.credential)
            .map_err(|_| "transport failed")?;
        if !(200..300).contains(&reply.status) {
            return Err("vendor request failed");
        }
        if reply.body.len() > MAX_RESPONSE_BYTES {
            return Err("response exceeds size limit");
        }
        known_headers.extend(sensitive_headers(&reply.headers));
        let header_bytes = known_headers
            .iter()
            .try_fold(0usize, |total, value| total.checked_add(value.len()))
            .ok_or("sensitive header limit exceeded")?;
        if header_bytes > 1024 * 1024 {
            return Err("sensitive header limit exceeded");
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
        if !inspectable(&request.vendor, &response_body) {
            return Err("unknown opaque content");
        }
        validate_tool_arguments(&response_body, &request.approved_tool_arguments)?;
        // A changed payload may contain a signed artifact; never persist an altered one.
        if scrub(&mut response_body, run.credential)? {
            return Err("private data would alter replay artifact");
        }
        let retained = serde_json::json!({
            "scenario": run.scenario, "recorder": run.recorder, "tool_version": run.tool_version,
            "vendor": request.vendor, "endpoint": request.endpoint, "requested_model": request.model,
            "api_version": safe_version, "request_id": request_id,
            "source_version": version, "source_request_id": id,
            "approved_tool_arguments": request.approved_tool_arguments,
            "request": request_body, "response": response_body,
            "request_raw": raw_request, "response_raw": raw_response,
            "previous_legs": capture.legs,
        });
        if contains_sensitive(&retained, run.credential, &known_headers) {
            return Err("private material in retained fields");
        }
        vendor_capture_schema::validate(
            &request.vendor,
            Direction::Response,
            &response_body,
            false,
        )?;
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
            approved_tool_arguments: request.approved_tool_arguments.clone(),
            reserved_usd_nanos: estimates[index],
            usage,
            digest: String::new(),
        });
        if encoded_size(&capture)? > MAX_FIXTURE_BYTES {
            return Err("fixture exceeds size limit");
        }
    }
    let anchor = capture.seal()?;
    if encoded_size(&capture)? > MAX_FIXTURE_BYTES {
        return Err("fixture exceeds size limit");
    }
    if capture.verify(&anchor)? != "unreviewed" {
        return Err("candidate is not eligible for capture");
    }
    Ok((capture, anchor))
}
