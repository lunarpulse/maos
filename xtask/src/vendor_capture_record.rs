//! Transport-independent capture execution. This module never writes files or logs.
use crate::vendor_capture::{safe_request_id, scrub, Capture, Leg, SCHEMA_VERSION, UNAVAILABLE};
use crate::vendor_capture_price::{Attempt, Budget, Profile};
use chrono::{DateTime, NaiveDate, Utc};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub vendor: String,
    pub endpoint: String,
    pub model: String,
    pub input_tokens_bound: u64,
    pub output_tokens_bound: u64,
    pub charges: Vec<String>,
    pub body: Value,
}

pub struct Reply {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: Value,
    pub timestamp: DateTime<Utc>,
}

/// The credential is supplied separately from the request and is never printable.
pub trait Transport {
    fn send(&mut self, request: &Request, credential: &str) -> Result<Reply, ()>;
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

fn resolve_previous(value: &mut Value, previous: Option<&Value>) -> Result<(), &'static str> {
    match value {
        Value::Object(map) if map.len() == 1 && map.contains_key("$previous") => {
            let pointer = map
                .get("$previous")
                .and_then(Value::as_str)
                .ok_or("invalid continuation pointer")?;
            *value = previous
                .and_then(|v| v.pointer(pointer))
                .ok_or("continuation unavailable")?
                .clone();
        }
        Value::Object(map) => {
            for value in map.values_mut() {
                resolve_previous(value, previous)?;
            }
        }
        Value::Array(values) => {
            for value in values {
                resolve_previous(value, previous)?;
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
        let mut resolved = request.clone();
        resolve_previous(
            &mut resolved.body,
            capture.legs.last().map(|leg| &leg.response),
        )?;
        if serde_json::to_vec(&resolved.body)
            .map_err(|_| "invalid request body")?
            .len() as u64
            > resolved.input_tokens_bound
        {
            return Err("resolved input bound too small");
        }
        budget.reserve(estimates[index])?;
        let started = Utc::now();
        let reply = transport
            .send(&resolved, run.credential)
            .map_err(|_| "transport failed")?;
        if !(200..300).contains(&reply.status) {
            return Err("vendor request failed");
        }
        let version = match request.vendor.as_str() {
            "anthropic" => reply.headers.get("anthropic-version"),
            "openai" => reply.headers.get("openai-version"),
            _ => None,
        };
        let safe_version = match version {
            Some(version) => {
                let mut value = Value::String(version.clone());
                if scrub(&mut value, run.credential)?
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
        let identifiers: Vec<&str> = reply
            .headers
            .iter()
            .filter_map(|(name, value)| {
                let name = name.to_ascii_lowercase();
                (name.contains("account")
                    || name.contains("organization")
                    || name.contains("project"))
                .then_some(value.as_str())
            })
            .collect();
        let request_id = safe_request_id(id.map(String::as_str), run.credential, &identifiers);
        let mut request_body = resolved.body;
        let mut response_body = reply.body;
        // A changed payload may contain a signed artifact; never persist an altered one.
        if scrub(&mut request_body, run.credential)? || scrub(&mut response_body, run.credential)? {
            return Err("private data would alter replay artifact");
        }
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
            response_headers: BTreeMap::new(),
            request_id,
            request: request_body,
            response: response_body,
            reserved_usd_nanos: estimates[index],
            usage: Value::Null,
            digest: String::new(),
        });
    }
    let anchor = capture.seal()?;
    Ok((capture, anchor))
}
