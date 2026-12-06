#![forbid(unsafe_code)]

//! Minimal OTLP/HTTP **JSON** trace exporter (Story 23-3, D-23-3-06 A / D-23-3-08 A).
//!
//! One hand-written encoder serves two producers:
//!
//! - **Live** spans: [`OtlpHttpSpanExporter`] implements the SDK's `SpanExporter`, so it plugs
//!   into [`crate::OtelTraceSink`]'s bounded worker unchanged (queueing, drop counting and
//!   control messages stay in `otel_sink.rs`). The exporter blocks only the sink's dedicated
//!   worker thread, never a request path.
//! - **Projected** spans: [`OtlpHttpSpanExporter::export_projected`] sends [`ProjectedSpan`]s
//!   with their deterministic ids. It is synchronous and returns `Ok` only after a valid 2xx
//!   acknowledgement, so a cursor owner can advance strictly after the ack (at-least-once).
//!
//! # Wire rules (OTLP/HTTP JSON, opentelemetry-proto v1.x)
//!
//! `POST {endpoint}/v1/traces`, `Content-Type: application/json`; ids are lowercase hex
//! strings; `int64` values and nanosecond timestamps are decimal **strings**; enums are
//! integers. A valid acknowledgement is a 2xx whose body is one JSON object (an
//! `ExportTraceServiceResponse`; `{}` or one with `partialSuccess`). Anything else is an error.
//!
//! # Safety properties
//!
//! - Transport is an injected `Arc<dyn IoSubsystemPort>` that must declare
//!   `never_follows_redirects()`; a 3xx is an error and is never followed.
//! - No raw request or response body, header value, URL or bearer is ever stored in an error,
//!   counter or `Debug` output: errors are fixed codes.
//! - Live spans are exported through a closed allow-list ([`LIVE_EXPORT_ALLOW`]): unknown span
//!   names are dropped, unknown attribute keys and values failing their rule are dropped, span
//!   events, links and status descriptions are never sent. Projected spans keep only keys in
//!   [`ALLOWED_ATTRIBUTE_KEYS`]; a projected `maos.halt` span keeps only the keys of its
//!   [`LIVE_EXPORT_ALLOW`] entry (plus `maos.timing`), each under its admission rule.
//! - Requests are bounded (spans and bytes per request, attribute counts and string lengths,
//!   response size); a larger batch is split into several requests.
//! - The endpoint **policy** (https vs loopback, private ranges) is the composition root's
//!   job; this module validates only syntax and refuses userinfo, query and fragment.

use std::fmt::{self, Write as _};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use maos_domain::outbound::OutboundRefusal;
use maos_domain::ports::io_subsystem::{HttpExchange, IoError, IoSubsystemPort};
use opentelemetry::trace::{SpanId, SpanKind as OtelSpanKind, Status};
use opentelemetry::Value;
use opentelemetry_sdk::error::{OTelSdkError, OTelSdkResult};
use opentelemetry_sdk::trace::{SpanData, SpanExporter};

use crate::genai_projection::{
    validated_label, AttrValue, ProjectedSpan, SpanKind, ALLOWED_ATTRIBUTE_KEYS,
    GENAI_SEMCONV_ATTR, GENAI_SEMCONV_VERSION, HALT_SPAN_NAME,
};
use crate::otel_sink::{SCOPE_NAME, SCOPE_VERSION};
use crate::schema::{LiveAttrRule, LIVE_EXPORT_ALLOW, LIVE_INFRA_ATTRS};

/// OTLP/HTTP traces path appended to the configured base endpoint.
pub const OTLP_TRACES_PATH: &str = "/v1/traces";

const MAX_ENDPOINT_LEN: usize = 2048;
const MAX_BEARER_LEN: usize = 4096;
const MAX_NAME_LEN: usize = 128;
const MAX_SPAN_NAME_LEN: usize = 256;
const MAX_ATTRS_PER_SPAN: usize = 64;
const MAX_ATTR_STRING_LEN: usize = 1024;
const MAX_SPANS_PER_REQUEST: usize = 256;
const MAX_REQUEST_BYTES: usize = 512 * 1024;
const MAX_ACK_BYTES: usize = 64 * 1024;
const MAX_ACK_DEPTH: usize = 8;

// ---------------------------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------------------------

/// Why an [`OtlpHttpConfig`] or exporter could not be built. Fixed codes only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OtlpConfigError {
    /// Not `http(s)://host[:port][/path]`, too long, or carrying userinfo, query or fragment.
    InvalidEndpoint,
    /// Empty, too long, or not visible ASCII (header-injection guard).
    InvalidBearer,
    /// Empty, too long, or containing control characters.
    InvalidServiceId,
    /// The injected port does not declare `never_follows_redirects()`.
    RedirectContractMissing,
}

impl OtlpConfigError {
    /// Stable machine code.
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidEndpoint => "otlp_endpoint_invalid",
            Self::InvalidBearer => "otlp_bearer_invalid",
            Self::InvalidServiceId => "otlp_service_id_invalid",
            Self::RedirectContractMissing => "otlp_io_redirect_contract_missing",
        }
    }
}

impl fmt::Display for OtlpConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for OtlpConfigError {}

/// Bearer secret. Never `Debug`/`Display`-printable.
#[derive(Clone)]
struct BearerToken(String);

/// Exporter configuration. `Debug` never prints the bearer.
#[derive(Clone)]
pub struct OtlpHttpConfig {
    traces_url: String,
    bearer: Option<BearerToken>,
    service_name: String,
    service_instance_id: String,
}

fn plain_text_ok(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_NAME_LEN && !text.chars().any(char::is_control)
}

impl OtlpHttpConfig {
    /// `base_endpoint` is the collector base (`http://127.0.0.1:4318`); `/v1/traces` is
    /// appended. `service_name`/`service_instance_id` become OTLP resource attributes.
    pub fn new(
        base_endpoint: &str,
        service_name: &str,
        service_instance_id: &str,
    ) -> Result<Self, OtlpConfigError> {
        let rest = base_endpoint
            .strip_prefix("https://")
            .or_else(|| base_endpoint.strip_prefix("http://"))
            .ok_or(OtlpConfigError::InvalidEndpoint)?;
        let authority = rest.split('/').next().unwrap_or("");
        if base_endpoint.len() > MAX_ENDPOINT_LEN
            || authority.is_empty()
            || authority.contains('@')
            || base_endpoint.contains(['?', '#'])
            || base_endpoint
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || !c.is_ascii())
        {
            return Err(OtlpConfigError::InvalidEndpoint);
        }
        if !plain_text_ok(service_name) || !plain_text_ok(service_instance_id) {
            return Err(OtlpConfigError::InvalidServiceId);
        }
        Ok(Self {
            traces_url: format!("{}{OTLP_TRACES_PATH}", base_endpoint.trim_end_matches('/')),
            bearer: None,
            service_name: service_name.to_owned(),
            service_instance_id: service_instance_id.to_owned(),
        })
    }

    /// Send `Authorization: Bearer <token>` to the endpoint (and nowhere else).
    pub fn with_bearer(mut self, token: &str) -> Result<Self, OtlpConfigError> {
        if token.is_empty()
            || token.len() > MAX_BEARER_LEN
            || !token.bytes().all(|b| (0x21..=0x7e).contains(&b))
        {
            return Err(OtlpConfigError::InvalidBearer);
        }
        self.bearer = Some(BearerToken(token.to_owned()));
        Ok(self)
    }

    /// The full traces URL requests are posted to.
    pub fn traces_url(&self) -> &str {
        &self.traces_url
    }
}

impl fmt::Debug for OtlpHttpConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OtlpHttpConfig")
            .field("traces_url", &self.traces_url)
            .field("bearer", &self.bearer.is_some())
            .field("service_name", &self.service_name)
            .field("service_instance_id", &self.service_instance_id)
            .finish()
    }
}

// ---------------------------------------------------------------------------------------------
// Errors and counters
// ---------------------------------------------------------------------------------------------

/// Why an export failed. Fixed codes; no body, header or transport text is retained.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OtlpExportError {
    /// The port reported a transport/decode/URL failure.
    Transport,
    /// A redirect, never followed and not retryable: the batch is parked as
    /// `redirect_refused`. `Some(status)` for a 3xx answer or a `status 3XX` transport error;
    /// `None` when the policed transport refused the redirect without reporting its status
    /// (`outbound_redirect_refused`).
    Redirect(Option<u16>),
    /// A non-2xx, non-3xx answer.
    HttpStatus(u16),
    /// A 2xx whose body is not one bounded JSON object acknowledgement.
    MalformedAck,
    /// Valid ack, but the collector rejected `rejected` spans (`partialSuccess`). Not
    /// retryable; only the sanitized count is kept (never `errorMessage`).
    PartialRejection { rejected: u64 },
}

impl OtlpExportError {
    /// Stable machine code.
    pub fn code(self) -> &'static str {
        match self {
            Self::Transport => "otlp_transport",
            Self::Redirect(_) => "otlp_redirect_refused",
            Self::HttpStatus(_) => "otlp_http_status",
            Self::MalformedAck => "otlp_ack_malformed",
            Self::PartialRejection { .. } => "otlp_partial_rejection",
        }
    }

    /// Whether the caller must hold the batch and ask again: transport failures, 429, every
    /// 5xx (a collector or gateway that is failing, not refusing this batch), and the
    /// statuses that describe the deployment rather than the batch — 401, 403 (credential),
    /// 404, 405 (wrong path or method), 406, 411, 415 (a receiver that does not take this
    /// JSON request) and 408. An operator can change those without changing the batch.
    pub fn retryable(self) -> bool {
        match self {
            Self::Transport => true,
            Self::HttpStatus(s) => {
                matches!(
                    s,
                    401 | 403 | 404 | 405 | 406 | 408 | 411 | 415 | 429 | 500..=599
                )
            }
            _ => false,
        }
    }

    /// The journaled reason when the batch is parked instead: a request the collector will
    /// not take whatever the caller does (so waiting only pins the cursor), or an answer that
    /// is not an acknowledgement (including a 2xx whose body could not be read). A status
    /// that describes the deployment (see [`Self::retryable`]) is held, never parked.
    /// `redirect_refused` covers a 3xx answer, a `status 3XX`
    /// transport error and the policed transport's `outbound_redirect_refused` refusal.
    /// `None` for transport failures and partial rejections (the caller journals a partial
    /// rejection under its own reason).
    pub fn park_reason(self) -> Option<&'static str> {
        match self {
            Self::Transport | Self::PartialRejection { .. } => None,
            Self::Redirect(_) => Some("redirect_refused"),
            Self::MalformedAck => Some("ack_malformed"),
            Self::HttpStatus(400) => Some("http_400"),
            Self::HttpStatus(413) => Some("http_413"),
            Self::HttpStatus(422) => Some("http_422"),
            status if status.retryable() => None,
            Self::HttpStatus(_) => Some("http_refused"),
        }
    }
}

impl fmt::Display for OtlpExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Redirect(Some(s)) | Self::HttpStatus(s) => write!(f, "{} ({s})", self.code()),
            Self::PartialRejection { rejected } => write!(f, "{} ({rejected})", self.code()),
            _ => f.write_str(self.code()),
        }
    }
}

impl std::error::Error for OtlpExportError {}

/// Point-in-time copy of the exporter counters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OtlpExportStats {
    /// Requests sent.
    pub requests: u64,
    /// Spans acknowledged by a valid 2xx.
    pub exported_spans: u64,
    /// Failed requests (every error kind).
    pub export_errors: u64,
    /// Spans encoded but not acknowledged because their request (or an earlier one) failed.
    pub failed_spans: u64,
    /// 3xx answers refused, from a transport that hands a 3xx back as an answer, as a
    /// `status 3XX` transport error, or as the policed `outbound_redirect_refused` refusal
    /// (also counted in `export_errors`).
    pub redirects_refused: u64,
    /// Acks with no valid body (also counted in `export_errors`).
    pub malformed_acks: u64,
    /// Spans the collector reported as rejected in `partialSuccess.rejectedSpans`.
    pub rejected_spans: u64,
    /// Spans dropped before encoding (unknown live name, invalid ids, over-long name).
    pub filtered_spans: u64,
    /// Attributes dropped by the allow-lists, rules or the per-span bound.
    pub filtered_attrs: u64,
}

#[derive(Default)]
struct Counters {
    requests: AtomicU64,
    exported_spans: AtomicU64,
    export_errors: AtomicU64,
    failed_spans: AtomicU64,
    redirects_refused: AtomicU64,
    malformed_acks: AtomicU64,
    rejected_spans: AtomicU64,
    filtered_spans: AtomicU64,
    filtered_attrs: AtomicU64,
}

impl Counters {
    fn add(counter: &AtomicU64, n: u64) {
        counter.fetch_add(n, Ordering::AcqRel);
    }

    fn snapshot(&self) -> OtlpExportStats {
        let g = |c: &AtomicU64| c.load(Ordering::Acquire);
        OtlpExportStats {
            requests: g(&self.requests),
            exported_spans: g(&self.exported_spans),
            export_errors: g(&self.export_errors),
            failed_spans: g(&self.failed_spans),
            redirects_refused: g(&self.redirects_refused),
            malformed_acks: g(&self.malformed_acks),
            rejected_spans: g(&self.rejected_spans),
            filtered_spans: g(&self.filtered_spans),
            filtered_attrs: g(&self.filtered_attrs),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Exporter
// ---------------------------------------------------------------------------------------------

struct Inner {
    io: Arc<dyn IoSubsystemPort>,
    traces_url: String,
    /// The full `Authorization` header value, built once. Never printed.
    authorization: Option<String>,
    resource_json: String,
    counters: Counters,
}

/// The OTLP/HTTP JSON exporter. Cheap to clone: clones share the port, configuration and
/// counters, so one clone can feed `OtelTraceSink` while another exports projected spans.
#[derive(Clone)]
pub struct OtlpHttpSpanExporter {
    inner: Arc<Inner>,
}

/// One encoded span plus the index of its scope in the call's scope table.
struct Encoded {
    scope: usize,
    json: String,
}

impl OtlpHttpSpanExporter {
    /// Build an exporter over an injected port.
    ///
    /// # Errors
    /// [`OtlpConfigError::RedirectContractMissing`] unless `io.never_follows_redirects()`.
    pub fn new(
        io: Arc<dyn IoSubsystemPort>,
        config: OtlpHttpConfig,
    ) -> Result<Self, OtlpConfigError> {
        if !io.never_follows_redirects() {
            return Err(OtlpConfigError::RedirectContractMissing);
        }
        let mut resource_json = String::from("{\"attributes\":[");
        push_str_attr(&mut resource_json, "service.name", &config.service_name);
        resource_json.push(',');
        push_str_attr(
            &mut resource_json,
            "service.instance.id",
            &config.service_instance_id,
        );
        resource_json.push_str("]}");
        Ok(Self {
            inner: Arc::new(Inner {
                io,
                traces_url: config.traces_url,
                authorization: config.bearer.map(|b| format!("Bearer {}", b.0)),
                resource_json,
                counters: Counters::default(),
            }),
        })
    }

    /// Counter snapshot.
    pub fn stats(&self) -> OtlpExportStats {
        self.inner.counters.snapshot()
    }

    /// Export projected spans and return how many were acknowledged.
    ///
    /// `Ok` means **every** encodable span was acknowledged by a valid 2xx with no rejected
    /// spans; only then may a cursor advance. If the collector reports
    /// `partialSuccess.rejectedSpans > 0` the result is
    /// [`OtlpExportError::PartialRejection`]: the batch must NOT be retried (OTLP forbids
    /// retrying partial success) and it is the caller's policy whether to advance. No
    /// implicit retry happens here. On any other `Err` some leading requests may already have
    /// been acknowledged; a caller retry resends them with identical ids (at-least-once).
    pub fn export_projected(&self, spans: &[ProjectedSpan]) -> Result<usize, OtlpExportError> {
        let mut scopes = vec![projected_scope_json()];
        let mut encoded = Vec::with_capacity(spans.len());
        for span in spans {
            if let Some(json) = self.encode_projected(span) {
                encoded.push(Encoded { scope: 0, json });
            }
        }
        let count = encoded.len();
        match self.send_all(&mut scopes, &encoded)? {
            0 => Ok(count),
            rejected => Err(OtlpExportError::PartialRejection { rejected }),
        }
    }

    /// Live path is best effort: a partial rejection is counted, never retried.
    fn export_live(&self, batch: &[SpanData]) -> Result<(), OtlpExportError> {
        let mut scopes: Vec<String> = Vec::new();
        let mut encoded = Vec::with_capacity(batch.len());
        for span in batch {
            if let Some(item) = self.encode_live(span, &mut scopes) {
                encoded.push(item);
            }
        }
        self.send_all(&mut scopes, &encoded).map(|_| ())
    }

    // ---- encoding ----------------------------------------------------------------------

    fn encode_live(&self, span: &SpanData, scopes: &mut Vec<String>) -> Option<Encoded> {
        let counters = &self.inner.counters;
        let Some((_, rules)) = LIVE_EXPORT_ALLOW
            .iter()
            .find(|(name, _)| *name == span.name.as_ref())
        else {
            Counters::add(&counters.filtered_spans, 1);
            return None;
        };
        if !span.span_context.is_valid() {
            Counters::add(&counters.filtered_spans, 1);
            return None;
        }

        let mut attrs = String::new();
        let mut kept = 0usize;
        for kv in &span.attributes {
            let key = kv.key.as_str();
            if LIVE_INFRA_ATTRS.contains(&key) {
                continue;
            }
            let admitted = rules
                .iter()
                .find(|(k, _)| *k == key)
                .filter(|_| kept < MAX_ATTRS_PER_SPAN)
                .and_then(|(k, rule)| match (rule, &kv.value) {
                    (LiveAttrRule::Label, Value::String(s)) => {
                        validated_label(s.as_str()).map(|v| (*k, LiveVal::Str(v)))
                    }
                    (LiveAttrRule::FrameIdHex, Value::String(s)) => {
                        is_hex32(s.as_str()).then(|| (*k, LiveVal::Str(s.as_str())))
                    }
                    (LiveAttrRule::Int, Value::I64(n)) => Some((*k, LiveVal::Int(*n))),
                    _ => None,
                });
            match admitted {
                Some((k, LiveVal::Str(v))) => {
                    if kept > 0 {
                        attrs.push(',');
                    }
                    push_str_attr(&mut attrs, k, v);
                    kept += 1;
                }
                Some((k, LiveVal::Int(n))) => {
                    if kept > 0 {
                        attrs.push(',');
                    }
                    push_int_attr(&mut attrs, k, n);
                    kept += 1;
                }
                None => Counters::add(&counters.filtered_attrs, 1),
            }
        }

        let scope_json = {
            let scope = &span.instrumentation_scope;
            let name = validated_label(scope.name()).unwrap_or(SCOPE_NAME);
            let mut s = String::from("{\"name\":");
            push_json_str(&mut s, name);
            if let Some(version) = scope.version().and_then(validated_label) {
                s.push_str(",\"version\":");
                push_json_str(&mut s, version);
            }
            s.push('}');
            s
        };
        let scope = scope_index(scopes, scope_json);

        let kind = match span.span_kind {
            OtelSpanKind::Internal => 1,
            OtelSpanKind::Server => 2,
            OtelSpanKind::Client => 3,
            OtelSpanKind::Producer => 4,
            OtelSpanKind::Consumer => 5,
        };
        let status = match span.status {
            Status::Unset => 0,
            Status::Ok => 1,
            Status::Error { .. } => 2,
        };
        let parent = (span.parent_span_id != SpanId::INVALID)
            .then(|| hex_lower(&span.parent_span_id.to_bytes()));

        let json = span_json(
            &hex_lower(&span.span_context.trace_id().to_bytes()),
            &hex_lower(&span.span_context.span_id().to_bytes()),
            parent.as_deref(),
            span.name.as_ref(),
            kind,
            unix_nanos(span.start_time),
            unix_nanos(span.end_time),
            &attrs,
            status,
        );
        Some(Encoded { scope, json })
    }

    fn encode_projected(&self, span: &ProjectedSpan) -> Option<String> {
        let counters = &self.inner.counters;
        if span.trace_id == [0; 16]
            || span.span_id == [0; 8]
            || span.name.is_empty()
            || span.name.len() > MAX_SPAN_NAME_LEN
            || span.name.chars().any(char::is_control)
        {
            Counters::add(&counters.filtered_spans, 1);
            return None;
        }
        let mut attrs = String::new();
        let mut kept = 0usize;
        let halt = span.name == HALT_SPAN_NAME;
        for (key, value) in &span.attributes {
            // A halt span is validated against its own schema keys; every other projected span
            // against the GenAI list, which has no halt key.
            let admitted = if halt {
                halt_attr_admitted(key, value)
            } else {
                ALLOWED_ATTRIBUTE_KEYS.contains(key)
            };
            if kept >= MAX_ATTRS_PER_SPAN || !admitted {
                Counters::add(&counters.filtered_attrs, 1);
                continue;
            }
            if kept > 0 {
                attrs.push(',');
            }
            match value {
                AttrValue::Str(v) => {
                    push_str_attr(&mut attrs, key, truncate(v, MAX_ATTR_STRING_LEN))
                }
                AttrValue::Int(n) => push_int_attr(&mut attrs, key, *n),
            }
            kept += 1;
        }
        let kind = match span.kind {
            SpanKind::Internal => 1,
            SpanKind::Client => 3,
        };
        let status = if span.is_error() { 2 } else { 0 };
        let parent = span.parent_span_id.as_ref().map(|p| hex_lower(p));
        Some(span_json(
            &hex_lower(&span.trace_id),
            &hex_lower(&span.span_id),
            parent.as_deref(),
            &span.name,
            kind,
            span.start_ns,
            span.end_ns,
            &attrs,
            status,
        ))
    }

    // ---- transport ---------------------------------------------------------------------

    /// Sends every chunk; returns the total `partialSuccess.rejectedSpans`.
    ///
    /// Once a chunk has answered with rejected spans the remaining chunks are still sent, but
    /// the first later failure ends the loop and the accumulated count is returned as `Ok`:
    /// the caller must see the partial rejection (never re-send an answered chunk), not the
    /// later failure.
    fn send_all(&self, scopes: &mut [String], items: &[Encoded]) -> Result<u64, OtlpExportError> {
        let mut start = 0usize;
        let mut bytes = 0usize;
        let mut rejected = 0u64;
        for i in 0..items.len() {
            let len = items[i].json.len();
            if i > start && (i - start >= MAX_SPANS_PER_REQUEST || bytes + len > MAX_REQUEST_BYTES)
            {
                match self.send_chunk(scopes, items, start, i) {
                    Ok(n) => rejected = rejected.saturating_add(n),
                    Err(_) if rejected > 0 => return Ok(rejected),
                    Err(err) => return Err(err),
                }
                start = i;
                bytes = 0;
            }
            bytes += len;
        }
        if start < items.len() {
            match self.send_chunk(scopes, items, start, items.len()) {
                Ok(n) => rejected = rejected.saturating_add(n),
                Err(_) if rejected > 0 => return Ok(rejected),
                Err(err) => return Err(err),
            }
        }
        Ok(rejected)
    }

    fn send_chunk(
        &self,
        scopes: &[String],
        items: &[Encoded],
        start: usize,
        end: usize,
    ) -> Result<u64, OtlpExportError> {
        let counters = &self.inner.counters;
        let chunk = &items[start..end];

        let mut order: Vec<usize> = Vec::new();
        for item in chunk {
            if !order.contains(&item.scope) {
                order.push(item.scope);
            }
        }
        let mut body = String::with_capacity(
            256 + self.inner.resource_json.len()
                + chunk.iter().map(|e| e.json.len() + 1).sum::<usize>(),
        );
        body.push_str("{\"resourceSpans\":[{\"resource\":");
        body.push_str(&self.inner.resource_json);
        body.push_str(",\"scopeSpans\":[");
        for (n, scope) in order.iter().enumerate() {
            if n > 0 {
                body.push(',');
            }
            body.push_str("{\"scope\":");
            body.push_str(&scopes[*scope]);
            body.push_str(",\"spans\":[");
            let mut first = true;
            for item in chunk.iter().filter(|e| e.scope == *scope) {
                if !first {
                    body.push(',');
                }
                first = false;
                body.push_str(&item.json);
            }
            body.push_str("]}");
        }
        body.push_str("]}]}");

        let mut headers: Vec<(&str, &str)> = vec![("Content-Type", "application/json")];
        if let Some(auth) = self.inner.authorization.as_deref() {
            headers.push(("Authorization", auth));
        }

        Counters::add(&counters.requests, 1);
        let outcome =
            self.inner
                .io
                .http_post_exchange(&self.inner.traces_url, body.as_bytes(), &headers, "")
                .map_err(|err| match err {
                    // A redirect is never followed: the policed transport refuses a 3xx as
                    // `outbound_redirect_refused` (status not reported); an inner port may
                    // fold it as `status 3XX`.
                    IoError::Transport(text) => redirect_of(&text)
                        .map_or(OtlpExportError::Transport, OtlpExportError::Redirect),
                    // The transport reads a 2xx body itself; one it cannot decode (over its
                    // size bound, or a read failure) came from a collector that accepted the
                    // request, so re-sending it forever would be wrong: it is an answer that
                    // is not an acknowledgement.
                    IoError::Decode(_) => OtlpExportError::MalformedAck,
                    _ => OtlpExportError::Transport,
                })
                .and_then(|exchange| self.classify(&exchange));
        match outcome {
            Ok(rejected) => {
                let rejected_here = rejected.min(chunk.len() as u64);
                Counters::add(&counters.exported_spans, chunk.len() as u64 - rejected_here);
                Counters::add(&counters.rejected_spans, rejected);
                Ok(rejected)
            }
            Err(err) => {
                Counters::add(&counters.export_errors, 1);
                Counters::add(&counters.failed_spans, (items.len() - start) as u64);
                match err {
                    OtlpExportError::Redirect(_) => {
                        Counters::add(&counters.redirects_refused, 1);
                    }
                    OtlpExportError::MalformedAck => Counters::add(&counters.malformed_acks, 1),
                    _ => {}
                }
                Err(err)
            }
        }
    }

    /// 2xx + one JSON object body is the only acknowledgement. Returns rejected-span count.
    fn classify(&self, exchange: &HttpExchange) -> Result<u64, OtlpExportError> {
        match exchange.status {
            200..=299 => parse_ack(&exchange.body),
            300..=399 => Err(OtlpExportError::Redirect(Some(exchange.status))),
            status => Err(OtlpExportError::HttpStatus(status)),
        }
    }
}

/// Whether an `IoError::Transport` text is a refused redirect. `Some(None)`: the policed
/// transport's refusal text, `OutboundRefusal::Redirect.code()` (status not reported);
/// `Some(Some(status))`: exactly `status 3XX`, the same textual match as the outbound policy
/// classifier; `None`: any other transport failure.
fn redirect_of(text: &str) -> Option<Option<u16>> {
    if text == OutboundRefusal::Redirect.code() {
        return Some(None);
    }
    let rest = text
        .strip_prefix("status 3")
        .filter(|rest| rest.len() == 2)?;
    rest.parse::<u16>().ok().map(|n| Some(300 + n))
}

enum LiveVal<'a> {
    Str(&'a str),
    Int(i64),
}

impl SpanExporter for OtlpHttpSpanExporter {
    async fn export(&self, batch: Vec<SpanData>) -> OTelSdkResult {
        self.export_live(&batch)
            .map_err(|err| OTelSdkError::InternalFailure(err.code().to_owned()))
    }
}

impl fmt::Debug for OtlpHttpSpanExporter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OtlpHttpSpanExporter")
            .field("traces_url", &self.inner.traces_url)
            .field("bearer", &self.inner.authorization.is_some())
            .field("stats", &self.stats())
            .finish()
    }
}

// ---------------------------------------------------------------------------------------------
// JSON writers
// ---------------------------------------------------------------------------------------------

fn projected_scope_json() -> String {
    let mut s = String::from("{\"name\":");
    push_json_str(&mut s, SCOPE_NAME);
    s.push_str(",\"version\":");
    push_json_str(&mut s, SCOPE_VERSION);
    s.push_str(",\"attributes\":[");
    push_str_attr(&mut s, GENAI_SEMCONV_ATTR, GENAI_SEMCONV_VERSION);
    s.push_str("]}");
    s
}

fn scope_index(scopes: &mut Vec<String>, json: String) -> usize {
    match scopes.iter().position(|s| *s == json) {
        Some(i) => i,
        None => {
            scopes.push(json);
            scopes.len() - 1
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn span_json(
    trace_id: &str,
    span_id: &str,
    parent: Option<&str>,
    name: &str,
    kind: u8,
    start_ns: u64,
    end_ns: u64,
    attrs: &str,
    status: u8,
) -> String {
    let mut s = String::with_capacity(256 + attrs.len());
    let _ = write!(s, "{{\"traceId\":\"{trace_id}\",\"spanId\":\"{span_id}\"");
    if let Some(parent) = parent {
        let _ = write!(s, ",\"parentSpanId\":\"{parent}\"");
    }
    s.push_str(",\"name\":");
    push_json_str(&mut s, truncate(name, MAX_SPAN_NAME_LEN));
    let _ = write!(
        s,
        ",\"kind\":{kind},\"startTimeUnixNano\":\"{start_ns}\",\"endTimeUnixNano\":\"{end_ns}\",\"attributes\":["
    );
    s.push_str(attrs);
    s.push(']');
    if status != 0 {
        let _ = write!(s, ",\"status\":{{\"code\":{status}}}");
    }
    s.push('}');
    s
}

fn push_json_str(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn push_str_attr(out: &mut String, key: &str, value: &str) {
    out.push_str("{\"key\":");
    push_json_str(out, key);
    out.push_str(",\"value\":{\"stringValue\":");
    push_json_str(out, value);
    out.push_str("}}");
}

fn push_int_attr(out: &mut String, key: &str, value: i64) {
    out.push_str("{\"key\":");
    push_json_str(out, key);
    let _ = write!(out, ",\"value\":{{\"intValue\":\"{value}\"}}}}");
}

fn truncate(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn hex_lower(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(DIGITS[usize::from(b >> 4)] as char);
        s.push(DIGITS[usize::from(b & 0x0f)] as char);
    }
    s
}

fn is_hex32(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Admission of one attribute of a projected `maos.halt` span: only the keys of its
/// [`LIVE_EXPORT_ALLOW`] entry (the schema's halt attributes) plus `maos.timing`, each as a
/// string under its rule. Anything else is refused.
fn halt_attr_admitted(key: &str, value: &AttrValue) -> bool {
    let AttrValue::Str(text) = value else {
        return false;
    };
    if key == "maos.timing" {
        return validated_label(text).is_some();
    }
    let Some((_, rules)) = LIVE_EXPORT_ALLOW
        .iter()
        .find(|(name, _)| *name == HALT_SPAN_NAME)
    else {
        return false;
    };
    match rules.iter().find(|(k, _)| *k == key) {
        Some((_, LiveAttrRule::Label)) => validated_label(text).is_some(),
        Some((_, LiveAttrRule::FrameIdHex)) => is_hex32(text),
        _ => false,
    }
}

fn unix_nanos(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------------------------
// Acknowledgement parsing (bounded strict JSON)
// ---------------------------------------------------------------------------------------------

enum Json {
    Null,
    Scalar,
    Num(String),
    Str(String),
    Arr,
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Self::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while matches!(self.bytes.get(self.pos), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn eat(&mut self, lit: &[u8]) -> bool {
        if self.bytes[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            true
        } else {
            false
        }
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > MAX_ACK_DEPTH {
            return None;
        }
        self.ws();
        match *self.bytes.get(self.pos)? {
            b'{' => {
                self.pos += 1;
                let mut fields = Vec::new();
                self.ws();
                if self.eat(b"}") {
                    return Some(Json::Obj(fields));
                }
                loop {
                    self.ws();
                    let key = self.string()?;
                    self.ws();
                    if !self.eat(b":") {
                        return None;
                    }
                    let value = self.value(depth + 1)?;
                    fields.push((key, value));
                    self.ws();
                    if self.eat(b",") {
                        continue;
                    }
                    return self.eat(b"}").then_some(Json::Obj(fields));
                }
            }
            b'[' => {
                self.pos += 1;
                self.ws();
                if self.eat(b"]") {
                    return Some(Json::Arr);
                }
                loop {
                    self.value(depth + 1)?;
                    self.ws();
                    if self.eat(b",") {
                        continue;
                    }
                    return self.eat(b"]").then_some(Json::Arr);
                }
            }
            b'"' => self.string().map(Json::Str),
            b't' => self.eat(b"true").then_some(Json::Scalar),
            b'f' => self.eat(b"false").then_some(Json::Scalar),
            b'n' => self.eat(b"null").then_some(Json::Null),
            _ => self.number().map(Json::Num),
        }
    }

    fn digits(&mut self) -> Option<()> {
        let start = self.pos;
        while matches!(self.bytes.get(self.pos), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        (self.pos > start).then_some(())
    }

    fn number(&mut self) -> Option<String> {
        let start = self.pos;
        if self.eat(b"-") {}
        if self.eat(b"0") {
        } else {
            if !matches!(self.bytes.get(self.pos), Some(b'1'..=b'9')) {
                return None;
            }
            self.digits()?;
        }
        if self.eat(b".") {
            self.digits()?;
        }
        if matches!(self.bytes.get(self.pos), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.bytes.get(self.pos), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            self.digits()?;
        }
        String::from_utf8(self.bytes[start..self.pos].to_vec()).ok()
    }

    fn string(&mut self) -> Option<String> {
        if !self.eat(b"\"") {
            return None;
        }
        let mut out: Vec<u8> = Vec::new();
        loop {
            let b = *self.bytes.get(self.pos)?;
            self.pos += 1;
            match b {
                b'"' => return String::from_utf8(out).ok(),
                0..=0x1f => return None,
                b'\\' => {
                    let esc = *self.bytes.get(self.pos)?;
                    self.pos += 1;
                    match esc {
                        b'"' | b'\\' | b'/' => out.push(esc),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let hex = self.bytes.get(self.pos..self.pos + 4)?;
                            let hex = std::str::from_utf8(hex).ok()?;
                            let code = u32::from_str_radix(hex, 16).ok()?;
                            self.pos += 4;
                            let ch = char::from_u32(code).unwrap_or('\u{fffd}');
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        _ => return None,
                    }
                }
                other => out.push(other),
            }
        }
    }
}

/// Parse a 2xx body: one bounded JSON object. Returns `partialSuccess.rejectedSpans` (0 when
/// absent).
fn parse_ack(body: &[u8]) -> Result<u64, OtlpExportError> {
    if body.len() > MAX_ACK_BYTES {
        return Err(OtlpExportError::MalformedAck);
    }
    let mut parser = Parser {
        bytes: body,
        pos: 0,
    };
    let root = parser.value(0).ok_or(OtlpExportError::MalformedAck)?;
    parser.ws();
    if parser.pos != body.len() || !matches!(root, Json::Obj(_)) {
        return Err(OtlpExportError::MalformedAck);
    }
    match root.get("partialSuccess") {
        None | Some(Json::Null) => Ok(0),
        Some(partial @ Json::Obj(_)) => match partial.get("rejectedSpans") {
            None | Some(Json::Null) => Ok(0),
            // OTLP JSON encodes int64 as a decimal string; plain numbers are tolerated.
            Some(Json::Str(n)) | Some(Json::Num(n)) => {
                n.parse::<u64>().map_err(|_| OtlpExportError::MalformedAck)
            }
            Some(_) => Err(OtlpExportError::MalformedAck),
        },
        Some(_) => Err(OtlpExportError::MalformedAck),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ack_accepts_empty_object_and_partial_success() {
        assert_eq!(parse_ack(b"{}"), Ok(0));
        assert_eq!(parse_ack(b" {\"partialSuccess\":{}} "), Ok(0));
        assert_eq!(
            parse_ack(b"{\"partialSuccess\":{\"rejectedSpans\":\"3\",\"errorMessage\":\"x\"}}"),
            Ok(3)
        );
    }

    #[test]
    fn ack_rejects_non_objects_and_garbage() {
        for bad in [
            &b""[..],
            b"ok",
            b"[]",
            b"{} trailing",
            b"{\"a\":}",
            b"{\"partialSuccess\":{\"rejectedSpans\":\"-1\"}}",
            b"{\"partialSuccess\":7}",
            b"{\"a\":\"\x01\"}",
        ] {
            assert_eq!(
                parse_ack(bad),
                Err(OtlpExportError::MalformedAck),
                "{bad:?}"
            );
        }
        let deep = format!("{}{}", "[".repeat(40), "]".repeat(40));
        assert_eq!(
            parse_ack(format!("{{\"a\":{deep}}}").as_bytes()),
            Err(OtlpExportError::MalformedAck)
        );
    }

    #[test]
    fn json_string_escapes_controls_and_quotes() {
        let mut s = String::new();
        push_json_str(&mut s, "a\"b\\c\n\u{1}é");
        assert_eq!(s, "\"a\\\"b\\\\c\\n\\u0001é\"");
    }

    #[test]
    fn truncate_keeps_char_boundary() {
        assert_eq!(truncate("ééé", 3), "é");
    }

    #[test]
    fn live_allow_list_matches_span_schema() {
        // `SPAN_SCHEMA` lists the live `maos.*` kinds and the projected GenAI spans. A live
        // name has an allow-list entry covering every required attribute; a projected name
        // never has one (the durable reader builds it against `ALLOWED_ATTRIBUTE_KEYS`);
        // every allow-list entry names a live span.
        for entry in crate::schema::SPAN_SCHEMA {
            let live = LIVE_EXPORT_ALLOW
                .iter()
                .find(|(name, _)| *name == entry.span_name);
            let listed = |key: &str| {
                LIVE_INFRA_ATTRS.contains(&key) || ALLOWED_ATTRIBUTE_KEYS.contains(&key)
            };
            if entry.span_name.starts_with("maos.") {
                let (_, rules) = live.unwrap_or_else(|| {
                    panic!("live span {} has no allow-list entry", entry.span_name)
                });
                for key in entry.required_attrs {
                    assert!(
                        listed(key) || rules.iter().any(|(k, _)| k == key),
                        "{key} missing from live allow-list of {}",
                        entry.span_name
                    );
                }
            } else {
                assert!(
                    live.is_none(),
                    "{} is projected and must not pass the live exporter",
                    entry.span_name
                );
                for key in entry.required_attrs.iter().chain(entry.conditional_attrs) {
                    assert!(
                        ALLOWED_ATTRIBUTE_KEYS.contains(key),
                        "{key} of {} is admitted by no allow-list",
                        entry.span_name
                    );
                }
            }
        }
        for (name, _) in LIVE_EXPORT_ALLOW {
            assert!(
                crate::schema::SPAN_SCHEMA
                    .iter()
                    .any(|entry| entry.span_name == *name),
                "stale live allow-list entry: {name}"
            );
        }
    }

    /// The hold-or-park decision of the export loop: a failing collector, or one not yet
    /// accepting this deployment, is asked again and nothing is parked; a batch the collector
    /// refuses for good, or an answer that is not an acknowledgement, is parked under a typed
    /// reason. No outcome is both.
    #[test]
    fn every_export_outcome_either_holds_the_batch_or_names_its_parked_reason() {
        use OtlpExportError::{
            HttpStatus as Status, MalformedAck, PartialRejection, Redirect, Transport,
        };
        let held = [
            Transport,
            Status(401),
            Status(403),
            Status(404),
            Status(405),
            Status(406),
            Status(408),
            Status(411),
            Status(415),
            Status(429),
            Status(500),
            Status(501),
            Status(503),
            Status(599),
        ];
        let parked = [
            (Status(400), "http_400"),
            (Status(413), "http_413"),
            (Status(422), "http_422"),
            (Status(418), "http_refused"),
            (Status(410), "http_refused"),
            (Redirect(Some(302)), "redirect_refused"),
            (Redirect(None), "redirect_refused"),
            (MalformedAck, "ack_malformed"),
        ];
        for error in held {
            assert!(error.retryable(), "{error:?} must be held and asked again");
            assert_eq!(error.park_reason(), None, "{error:?}");
        }
        for (error, reason) in parked {
            assert!(!error.retryable(), "{error:?} must never be re-sent");
            assert_eq!(error.park_reason(), Some(reason));
        }
        // A partial rejection is parked by the caller under its own reason.
        let partial = PartialRejection { rejected: 1 };
        assert!(!partial.retryable());
        assert_eq!(partial.park_reason(), None);
    }
}
