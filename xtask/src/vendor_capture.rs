//! Offline primitives for vendor capture candidates. A digest is not proof of origin.
use chrono::{DateTime, NaiveDate};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::LazyLock;

pub const SCHEMA_VERSION: u32 = 1;
pub const UNAVAILABLE: &str = "unavailable";
pub const REDACTED: &str = "redacted";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capture {
    pub schema_version: u32,
    pub classification: String,
    pub scenario: String,
    pub recorder: String,
    pub tool_version: String,
    pub legs: Vec<Leg>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Leg {
    pub sequence: u32,
    pub vendor: String,
    pub endpoint: String,
    pub requested_model: String,
    pub echoed_model: String,
    pub api_version: String,
    pub request_timestamp: String,
    pub response_timestamp: String,
    pub status: u16,
    pub response_headers: BTreeMap<String, String>,
    pub request_id: String,
    pub request: Value,
    pub response: Value,
    pub request_raw: String,
    pub response_raw: String,
    pub response_raw_sha256: String,
    pub input_tokens_bound: u64,
    pub output_tokens_bound: u64,
    pub approved_tool_arguments: Vec<Value>,
    pub reserved_usd_nanos: u64,
    pub usage: Value,
    pub digest: String,
}

fn hash<T: Serialize>(value: &T) -> Result<String, &'static str> {
    let bytes = serde_json::to_vec(value).map_err(|_| "cannot encode capture")?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

pub fn valid_endpoint(vendor: &str, model: &str, endpoint: &str) -> bool {
    match vendor {
        "openai" => endpoint == "https://api.openai.com/v1/responses",
        "anthropic" => endpoint == "https://api.anthropic.com/v1/messages",
        "kimi" => endpoint == "https://api.moonshot.ai/v1/chat/completions",
        "gemini" => {
            endpoint
                == format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
            )
        }
        _ => false,
    }
}

pub fn synthetic_label(value: &Value) -> bool {
    match value {
        Value::String(text) => text.to_ascii_lowercase().contains("synthetic"),
        Value::Object(map) => map.iter().any(|(key, value)| {
            key.to_ascii_lowercase().contains("synthetic") || synthetic_label(value)
        }),
        Value::Array(values) => values.iter().any(synthetic_label),
        _ => false,
    }
}

impl Capture {
    fn seed(&self) -> Result<String, &'static str> {
        hash(&(
            self.schema_version,
            &self.classification,
            &self.scenario,
            &self.recorder,
            &self.tool_version,
        ))
    }

    /// Seal all fields in order; retain the returned anchor independently.
    pub fn seal(&mut self) -> Result<String, &'static str> {
        let mut previous = self.seed()?;
        for leg in &mut self.legs {
            leg.digest.clear();
            leg.digest = hash(&(&previous, &*leg))?;
            previous.clone_from(&leg.digest);
        }
        Ok(previous)
    }

    /// Matching hashes establish integrity relative to an external anchor only.
    pub fn verify(&self, anchor: &str) -> Result<&'static str, &'static str> {
        if self.schema_version != SCHEMA_VERSION
            || self.legs.is_empty()
            || self.scenario.trim().is_empty()
            || self.recorder.trim().is_empty()
            || self.tool_version.trim().is_empty()
        {
            return Err("invalid capture metadata");
        }
        if self.classification == "synthetic"
            || self.scenario.to_ascii_lowercase().contains("synthetic")
            || self
                .legs
                .iter()
                .any(|leg| synthetic_label(&leg.request) || synthetic_label(&leg.response))
        {
            return Ok("synthetic");
        }
        if self.classification != "candidate" {
            return Err("invalid capture classification");
        }
        if anchor.len() != 64
            || !anchor
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err("invalid anchor");
        }
        let mut previous = self.seed()?;
        let mut previous_end = None;
        for (index, leg) in self.legs.iter().enumerate() {
            if leg.vendor != self.legs[0].vendor
                || leg.sequence as usize != index
                || !matches!(
                    leg.vendor.as_str(),
                    "openai" | "anthropic" | "gemini" | "kimi"
                )
                || !valid_endpoint(&leg.vendor, &leg.requested_model, &leg.endpoint)
                || leg.requested_model.trim().is_empty()
                || !leg
                    .requested_model
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
                || (leg.vendor != "gemini"
                    && leg.request.get("model").and_then(Value::as_str)
                        != Some(leg.requested_model.as_str()))
                || (!matches!(leg.request_id.as_str(), UNAVAILABLE | REDACTED)
                    && safe_request_id(Some(&leg.request_id), "\0", &[]) != leg.request_id)
                || leg.echoed_model
                    != leg
                        .response
                        .get("model")
                        .and_then(Value::as_str)
                        .or_else(|| leg.response.get("modelVersion").and_then(Value::as_str))
                        .unwrap_or(UNAVAILABLE)
                || leg.api_version.trim().is_empty()
                || leg.request_id.trim().is_empty()
                || !(100..=599).contains(&leg.status)
                || !leg.request.is_object()
                || !leg.response.is_object()
                || leg.input_tokens_bound == 0
                || leg.output_tokens_bound == 0
                || leg.approved_tool_arguments.len() > 128
            {
                return Err("invalid capture leg");
            }
            let output_bound = match leg.vendor.as_str() {
                "openai" => leg.request.get("max_output_tokens"),
                "anthropic" => leg.request.get("max_tokens"),
                "kimi" => match (
                    leg.request.get("max_tokens"),
                    leg.request.get("max_completion_tokens"),
                ) {
                    (Some(value), None) | (None, Some(value)) => Some(value),
                    _ => None,
                },
                "gemini" => leg
                    .request
                    .get("generationConfig")
                    .and_then(|v| v.get("maxOutputTokens")),
                _ => None,
            }
            .and_then(Value::as_u64);
            let usage = leg
                .response
                .get("usage")
                .or_else(|| leg.response.get("usageMetadata"));
            if output_bound != Some(leg.output_tokens_bound)
                || usage
                    .cloned()
                    .unwrap_or_else(|| Value::String(UNAVAILABLE.into()))
                    != leg.usage
            {
                return Err("capture accounting mismatch");
            }
            crate::vendor_capture_schema::validate(
                &leg.vendor,
                crate::vendor_capture_schema::Direction::Request,
                &leg.request,
                false,
            )?;
            crate::vendor_capture_schema::validate(
                &leg.vendor,
                crate::vendor_capture_schema::Direction::Response,
                &leg.response,
                false,
            )?;
            for approved in &leg.approved_tool_arguments {
                if crate::vendor_capture_record::approved_input_private(
                    &leg.vendor,
                    approved,
                    "\0",
                    &[],
                )? {
                    return Err("private approved tool input");
                }
            }
            if [&leg.request, &leg.response]
                .iter()
                .any(|body| crate::vendor_capture_privacy::contains_sensitive(body, "\0", &[]))
            {
                return Err("private material in capture leg");
            }
            crate::vendor_capture_record::validate_tool_arguments(
                &leg.request,
                &leg.approved_tool_arguments,
            )?;
            crate::vendor_capture_record::validate_tool_arguments(
                &leg.response,
                &leg.approved_tool_arguments,
            )?;
            if !crate::vendor_capture_record::inspectable(&leg.vendor, &leg.request)
                || !crate::vendor_capture_record::inspectable(&leg.vendor, &leg.response)
            {
                return Err("unclassified capture content");
            }
            crate::vendor_capture_wire::validate(&leg.request_raw)?;
            crate::vendor_capture_wire::validate(&leg.response_raw)?;
            let request_value: Value =
                serde_json::from_str(&leg.request_raw).map_err(|_| "invalid raw request")?;
            let response_value: Value =
                serde_json::from_str(&leg.response_raw).map_err(|_| "invalid raw response")?;
            if request_value != leg.request
                || response_value != leg.response
                || hex::encode(Sha256::digest(leg.response_raw.as_bytes()))
                    != leg.response_raw_sha256
            {
                return Err("raw body mismatch");
            }
            let start = DateTime::parse_from_rfc3339(&leg.request_timestamp)
                .map_err(|_| "invalid timestamp")?;
            let end = DateTime::parse_from_rfc3339(&leg.response_timestamp)
                .map_err(|_| "invalid timestamp")?;
            if start.offset().local_minus_utc() != 0
                || end.offset().local_minus_utc() != 0
                || end < start
                || previous_end.is_some_and(|prior| start < prior)
            {
                return Err("invalid timestamp");
            }
            previous_end = Some(end);
            if leg
                .response_headers
                .iter()
                .any(|(name, value)| !match name.as_str() {
                    "content-type" => value == "application/json",
                    "anthropic-version" | "openai-version" => {
                        !value.is_empty()
                            && value.len() <= 128
                            && value.bytes().all(|b| {
                                b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')
                            })
                    }
                    _ => false,
                })
            {
                return Err("invalid response header");
            }
            let mut unsigned = leg.clone();
            unsigned.digest.clear();
            let digest = hash(&(&previous, &unsigned))?;
            if digest != leg.digest {
                return Err("capture digest mismatch");
            }
            previous = digest;
        }
        if previous != anchor {
            return Err("capture anchor mismatch");
        }
        Ok("unreviewed")
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub candidate_digest: String,
    pub recorder: String,
    pub approver: String,
    pub review_date: String,
    pub origin_accepted: bool,
    pub privacy_accepted: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Golden {
    pub candidate: Capture,
    pub approval_path: String,
    pub approval_commit: String,
    pub approval_sha256: String,
}

impl Golden {
    pub fn promote(
        candidate: Capture,
        anchor: &str,
        approval: &Approval,
        approval_path: &str,
        approval_commit: &str,
        approval_bytes: &[u8],
        today: NaiveDate,
    ) -> Result<Self, &'static str> {
        if candidate.verify(anchor)? != "unreviewed" {
            return Err("candidate not eligible for promotion");
        }
        let approval_text =
            std::str::from_utf8(approval_bytes).map_err(|_| "invalid approval record")?;
        crate::vendor_capture_wire::validate(approval_text)?;
        let parsed: Approval =
            serde_json::from_str(approval_text).map_err(|_| "invalid approval record")?;
        if &parsed != approval {
            return Err("approval bytes mismatch");
        }
        if approval.candidate_digest != anchor || approval.recorder != candidate.recorder {
            return Err("approval does not bind candidate and recorder");
        }
        if !matches!(approval_commit.len(), 40 | 64)
            || !approval_commit
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            || approval_path.is_empty()
        {
            return Err("invalid approval provenance");
        }
        let mut path_value = Value::String(approval_path.to_owned());
        if scrub(&mut path_value, "\0")? || credential_shaped(approval_path) {
            return Err("sensitive approval path");
        }
        let approver = approval.approver.trim();
        let mut reviewed_name = Value::String(approver.to_owned());
        if approver.is_empty()
            || approver.eq_ignore_ascii_case(candidate.recorder.trim())
            || !approver
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'.' | b'_' | b'-'))
            || approver.len() > 128
            || scrub(&mut reviewed_name, "\0")?
            || !approval.origin_accepted
            || !approval.privacy_accepted
        {
            return Err("independent accepted review required");
        }
        let review = NaiveDate::parse_from_str(&approval.review_date, "%Y-%m-%d")
            .map_err(|_| "invalid review date")?;
        if review > today {
            return Err("review date in future");
        }
        let captured = candidate.legs.last().ok_or("missing capture")?;
        let captured_date = DateTime::parse_from_rfc3339(&captured.response_timestamp)
            .map_err(|_| "invalid timestamp")?
            .date_naive();
        if review < captured_date {
            return Err("review predates capture");
        }
        Ok(Self {
            candidate,
            approval_path: approval_path.to_owned(),
            approval_commit: approval_commit.to_owned(),
            approval_sha256: hex::encode(Sha256::digest(approval_bytes)),
        })
    }

    pub fn verify(
        &self,
        anchor: &str,
        approval: &Approval,
        trusted_commit: &str,
        approval_bytes: &[u8],
        today: NaiveDate,
    ) -> Result<&'static str, &'static str> {
        if self.approval_commit != trusted_commit
            || self.approval_sha256 != hex::encode(Sha256::digest(approval_bytes))
        {
            return Err("approval trust anchor mismatch");
        }
        Self::promote(
            self.candidate.clone(),
            anchor,
            approval,
            &self.approval_path,
            trusted_commit,
            approval_bytes,
            today,
        )?;
        Ok("reviewed")
    }
}

fn private_field(name: &str) -> bool {
    let name = name.to_ascii_lowercase().replace('-', "_");
    let compact: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    compact.contains("authorization")
        || compact.contains("cookie")
        || compact.contains("apikey")
        || compact.contains("secret")
        || compact.contains("password")
        || compact.contains("passwd")
        || compact == "pwd"
        || compact.ends_with("token")
        || name == "account"
        || name == "account_id"
        || name == "organization"
        || name == "organization_id"
        || name == "project"
        || name == "project_id"
        || name == "user_id"
        || name.ends_with("_account_id")
        || name.ends_with("_organization_id")
        || name.ends_with("_project_id")
        || name == "access_token"
        || name == "refresh_token"
        || [
            "accountid",
            "organizationid",
            "orgid",
            "projectid",
            "userid",
            "tenantid",
            "workspaceid",
            "accesstoken",
            "refreshtoken",
        ]
        .iter()
        .any(|suffix| compact.ends_with(suffix))
}

static CREDENTIAL_PATTERN: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:\bbearer\s+[a-z0-9._~+/\-]+=*|sk-(?:proj-|ant-)?[a-z0-9_-]{12,}|AIza[a-z0-9_-]{20,}|(?:org|proj|acct|account|project|customer|user)[-_][a-z0-9_-]{8,}|\b(?:account|org(?:anization)?|project|tenant|workspace)[_-]?(?:id)?\s*[:=]\s*[a-z0-9._-]+|\b(?:account|org(?:anization)?|project|user|tenant|workspace)[\s_-]*(?:id|number)\s*[:=]\s*[a-z0-9._-]+|\b(?:set-)?cookie\s*[:=]\s*\S+|\beyJ[a-z0-9_-]{8,}\.[a-z0-9_-]{8,}\.[a-z0-9_-]*|\bx-(?:goog-)?api-key\s*[:=])").ok()
});

/// Whether text looks like a bearer token, vendor key, account identifier, cookie or JWT.
/// An unusable policy counts as a match so callers fail closed.
pub(crate) fn credential_shaped(text: &str) -> bool {
    CREDENTIAL_PATTERN
        .as_ref()
        .map_or(true, |pattern| pattern.is_match(text))
}

/// Sanitizes inspectable JSON recursively; returns whether a replacement was needed.
/// The caller must discard a replay-required signed artifact if it was changed.
pub fn scrub(value: &mut Value, key: &str) -> Result<bool, &'static str> {
    if key.is_empty() {
        return Err("empty credential");
    }
    let pattern = CREDENTIAL_PATTERN.as_ref().ok_or("invalid scrub policy")?;
    let url_query =
        Regex::new(r"(?i)(https?://[^\s?#]+)\?[^\s#]*").map_err(|_| "invalid scrub policy")?;
    fn collect(v: &Value, identifiers: &mut Vec<String>) {
        match v {
            Value::Object(map) => {
                for (name, value) in map {
                    if private_field(name) {
                        if let Some(id) = value.as_str().filter(|s| !s.is_empty()) {
                            identifiers.push(id.to_owned());
                        }
                    } else {
                        collect(value, identifiers);
                    }
                }
            }
            Value::Array(values) => {
                for value in values {
                    collect(value, identifiers);
                }
            }
            _ => {}
        }
    }
    fn walk(
        v: &mut Value,
        key: &str,
        pattern: &Regex,
        url_query: &Regex,
        identifiers: &[String],
    ) -> bool {
        match v {
            Value::Object(map) => {
                let mut changed = false;
                map.retain(|k, _| {
                    let keep = !private_field(k)
                        && !k.contains(key)
                        && !pattern.is_match(k)
                        && !identifiers.iter().any(|id| k.contains(id));
                    changed |= !keep;
                    keep
                });
                for v in map.values_mut() {
                    changed |= walk(v, key, pattern, url_query, identifiers);
                }
                changed
            }
            Value::Array(values) => values.iter_mut().fold(false, |changed, v| {
                walk(v, key, pattern, url_query, identifiers) || changed
            }),
            Value::String(s) => {
                let mut clean = s.replace(key, "[redacted]");
                for id in identifiers {
                    clean = clean.replace(id, "[redacted]");
                }
                clean = pattern.replace_all(&clean, "[redacted]").into_owned();
                clean = url_query
                    .replace_all(&clean, "${1}?[redacted]")
                    .into_owned();
                if *s == clean {
                    false
                } else {
                    *s = clean;
                    true
                }
            }
            _ => false,
        }
    }
    let mut identifiers = Vec::new();
    collect(value, &mut identifiers);
    Ok(walk(value, key, pattern, &url_query, &identifiers))
}

/// Request IDs are kept only when they cannot contain credential or identity data.
pub fn safe_request_id(value: Option<&str>, key: &str, identifiers: &[&str]) -> String {
    let Some(value) = value else {
        return UNAVAILABLE.into();
    };
    let lowered = value.to_ascii_lowercase();
    if key.is_empty()
        || value.is_empty()
        || value.len() > 128
        || !(value.starts_with("req_") || value.starts_with("req-"))
        || [
            "account",
            "acct",
            "organization",
            "org-",
            "org_",
            "project",
            "proj-",
            "proj_",
            "customer",
            "user",
        ]
        .iter()
        .any(|part| lowered.contains(part))
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        || value.contains(key)
        || identifiers
            .iter()
            .any(|id| !id.is_empty() && value.contains(id))
    {
        return REDACTED.into();
    }
    let mut candidate = Value::String(value.into());
    if scrub(&mut candidate, key).unwrap_or(true) {
        REDACTED.into()
    } else {
        value.into()
    }
}
