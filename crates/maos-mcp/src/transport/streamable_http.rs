//! Streamable HTTP Transport — single-shot HTTP POST + chunked response.
//!
//! Layered atop `IoSubsystemPort::http_post_exchange`. This is the **default
//! transport** at v0.5-α per ADR-008.
//!
//! Story 18-8 (D-18-1-06 B, dual-era): every first request speaks MCP
//! 2026-07-28 — `MCP-Protocol-Version`, `Mcp-Method`, `Mcp-Name` and
//! `params._meta`. A `400` whose FULL body is not an MCP-reserved JSON-RPC
//! error (−32099..=−32020) caches this origin as legacy (CR-1): `initialize` +
//! `notifications/initialized`, then the server-issued `Mcp-Session-Id` (when
//! one is issued) and the negotiated version ride every later request (CR-2).
//! The bearer never leaves the header map (AC2.3). No lock is held across an
//! exchange (review EC-2): a rare concurrent duplicate `initialize` is accepted.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use maos_domain::ports::io_subsystem::{HttpExchange, IoSubsystemPort};
use maos_domain::ports::mcp::{McpRequest, McpResponse, McpTransportId};
use serde_json::{json, Value};

use super::{McpTransport, McpTransportError};

pub const MODERN_PROTOCOL_VERSION: &str = "2026-07-28";
pub const LEGACY_PROTOCOL_VERSION: &str = "2025-11-25";
/// The MCP-reserved JSON-RPC codes: a `400` carrying one comes from a modern
/// server (review BH-2: `MissingRequiredClientCapability` −32021 included).
const MODERN_ERROR_CODES: std::ops::RangeInclusive<i64> = -32099..=-32020;
const UNSUPPORTED_PROTOCOL_VERSION: i64 = -32022;
const SESSION_HEADER: &str = "Mcp-Session-Id";
const MAX_ERROR_BODY: usize = 4096;
/// JSON-RPC ids: one request per POST, so the response is matched by them.
const INITIALIZE_ID: i64 = 0;
const CALL_ID: i64 = 1;

/// The session a cached-legacy origin speaks under (CR-2).
#[derive(Clone)]
struct LegacySession {
    version: String,
    session_id: Option<String>,
}

/// Authentication state belongs to the tools/call, not an individual POST.
#[derive(Default)]
struct Invocation {
    #[cfg(feature = "oauth")]
    retried: bool,
    #[cfg(feature = "oauth")]
    fresh_generation: Option<u64>,
}

/// Streamable HTTP transport — DEFAULT at v0.5-α. Deliberately not `Debug`:
/// it holds the bearer (or the OAuth client, which holds the client secret and the token).
pub struct StreamableHttpTransport {
    transport_inner: Arc<dyn IoSubsystemPort>,
    endpoint_url: String,
    bearer: Option<String>,
    /// Story 23-1 — this server's OAuth client; mutually exclusive with `bearer`.
    #[cfg(feature = "oauth")]
    oauth: Option<crate::oauth::OAuthClient>,
    /// CR-1 era cache for this transport's one origin: `None` = modern.
    legacy: Mutex<Option<LegacySession>>,
}

impl StreamableHttpTransport {
    /// `bearer`, when present, is sent as `Authorization: Bearer` on every
    /// request (CR-5); absent, no `Authorization` header is sent. Surrounding
    /// ASCII whitespace (a pasted or file-read `\r\n`) is trimmed (review BH-1).
    pub fn new(
        transport_inner: Arc<dyn IoSubsystemPort>,
        endpoint_url: String,
        bearer: Option<String>,
    ) -> Self {
        Self {
            transport_inner,
            endpoint_url,
            bearer: bearer.map(|bearer| bearer.trim_ascii().to_owned()),
            #[cfg(feature = "oauth")]
            oauth: None,
            legacy: Mutex::new(None),
        }
    }

    /// Story 23-1 — a server whose token comes from its authorization server
    /// (client-credentials). No static bearer is ever sent; the first request goes
    /// out without a token and a 401 starts discovery (D-23-1-09 A).
    ///
    /// # Errors
    /// A port that may redirect is refused: it could forward a token to another resource.
    #[cfg(feature = "oauth")]
    pub fn with_oauth(
        transport_inner: Arc<dyn IoSubsystemPort>,
        oauth: crate::oauth::OAuthClient,
    ) -> Result<Self, crate::oauth::OAuthError> {
        if !transport_inner.never_follows_redirects() {
            return Err(crate::oauth::OAuthError::ConfigInvalid);
        }
        let endpoint_url = oauth.resource().to_owned();
        Ok(Self {
            oauth: Some(oauth),
            ..Self::new(transport_inner, endpoint_url, None)
        })
    }

    fn cache(&self) -> MutexGuard<'_, Option<LegacySession>> {
        self.legacy.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The response header a call or notification asks for: `Mcp-Session-Id` (its
    /// only reader is `initialize`) except on an OAuth server, where it is the
    /// challenge of a 401 or 403 (D-23-1-06 A).
    fn answer_header(&self) -> &'static str {
        #[cfg(feature = "oauth")]
        if self.oauth.is_some() {
            return crate::oauth::CHALLENGE_HEADER;
        }
        SESSION_HEADER
    }

    /// Whether modern requests declare the client-credentials extension (D-23-1-20 A).
    fn declares_oauth(&self) -> bool {
        #[cfg(feature = "oauth")]
        return self.oauth.is_some();
        #[cfg(not(feature = "oauth"))]
        false
    }

    /// One POST, unclassified: the status is data. `authorization` is the whole header value.
    fn send(
        &self,
        authorization: Option<&str>,
        body: &Value,
        extra: &[(&str, &str)],
        response_header: &str,
    ) -> Result<HttpExchange, McpTransportError> {
        let mut headers = vec![
            ("Content-Type", "application/json"),
            ("Accept", "application/json, text/event-stream"),
        ];
        headers.extend(authorization.map(|value| ("Authorization", value)));
        headers.extend_from_slice(extra);
        let bytes = serde_json::to_vec(body)
            .map_err(|e| McpTransportError::Transport(format!("encode: {e}")))?;
        self.transport_inner
            .http_post_exchange(&self.endpoint_url, &bytes, &headers, response_header)
            .map_err(|error| {
                let message = if self.declares_oauth() {
                    "OAuth MCP exchange failed".into()
                } else {
                    format!("http_post: {error}")
                };
                McpTransportError::Transport(message)
            })
    }

    /// POST one JSON-RPC message; a 2xx is the exchange, 401 `Unauthorized`,
    /// a modern `400` `ModernRejection`, anything else `HttpStatus` — the era
    /// is judged on the full body, only the stored copy is truncated (EC-5).
    fn post(
        &self,
        body: &Value,
        extra: &[(&str, &str)],
        response_header: &str,
        invocation: &mut Invocation,
    ) -> Result<HttpExchange, McpTransportError> {
        #[cfg(feature = "oauth")]
        if let Some(oauth) = &self.oauth {
            return self.post_oauth(oauth, body, extra, response_header, invocation);
        }
        #[cfg(not(feature = "oauth"))]
        let _ = invocation;
        // Review BH-1/EC-1: a byte outside visible ASCII would fail ureq's
        // header validation with an error that echoes the header line.
        let authorization = match self.bearer.as_deref() {
            Some(bearer) if !bearer.bytes().all(|byte| byte.is_ascii_graphic()) => {
                return Err(McpTransportError::InvalidBearer)
            }
            bearer => bearer.map(|bearer| format!("Bearer {bearer}")),
        };
        let exchange = self.send(authorization.as_deref(), body, extra, response_header)?;
        classify(exchange)
    }

    /// Story 23-1: the same POST with this server's token. No token yet means the server
    /// is asked without one. One 401 retry spans the whole invocation, including
    /// legacy fallback and repair (D-23-1-12 A).
    #[cfg(feature = "oauth")]
    fn post_oauth(
        &self,
        oauth: &crate::oauth::OAuthClient,
        body: &Value,
        extra: &[(&str, &str)],
        response_header: &str,
        invocation: &mut Invocation,
    ) -> Result<HttpExchange, McpTransportError> {
        use crate::oauth::{bearer_challenge, OAuthError, CHALLENGE_HEADER};
        let mut lease = oauth.current().map_err(McpTransportError::OAuth)?;
        loop {
            if let Some(lease) = &mut lease {
                lease.track_freshness(&mut invocation.fresh_generation);
            }
            let authorization = lease.as_ref().map(crate::oauth::Lease::authorization);
            let exchange = self.send(
                authorization.as_deref().map(String::as_str),
                body,
                extra,
                response_header,
            )?;
            // Refuse reflected credentials before challenge, status or JSON-RPC parsing.
            if let Some(lease) = lease.as_ref().filter(|lease| {
                exchange
                    .header
                    .as_deref()
                    .is_some_and(|header| lease.reflected_in(header))
                    || body_reflects(&exchange.body, lease)
            }) {
                if exchange.status == 401 {
                    oauth.reject(Some(lease));
                }
                let _body = zeroize::Zeroizing::new(exchange.body);
                let _header = zeroize::Zeroizing::new(exchange.header.unwrap_or_default());
                return Err(McpTransportError::OAuth(OAuthError::CredentialReflected));
            }
            // The header holds the challenge only when this POST asked for it.
            let challenge = (response_header == CHALLENGE_HEADER)
                .then(|| exchange.header.as_deref().and_then(bearer_challenge))
                .flatten();
            match exchange.status {
                401 if invocation.retried => {
                    oauth.reject(lease.as_ref());
                    return Err(McpTransportError::OAuth(OAuthError::TokenRejected));
                }
                401 => {
                    invocation.retried = true;
                    lease = Some(
                        oauth
                            .after_unauthorized(lease.as_ref(), challenge.as_ref())
                            .map_err(McpTransportError::OAuth)?,
                    );
                }
                403 if challenge
                    .as_ref()
                    .and_then(|challenge| challenge.error.as_deref())
                    == Some("insufficient_scope") =>
                {
                    return Err(McpTransportError::OAuth(OAuthError::InsufficientScope));
                }
                _ => return classify(exchange),
            }
        }
    }

    fn modern_call(
        &self,
        request: &McpRequest,
        invocation: &mut Invocation,
    ) -> Result<McpResponse, McpTransportError> {
        let headers = [
            ("MCP-Protocol-Version", MODERN_PROTOCOL_VERSION),
            ("Mcp-Method", "tools/call"),
            ("Mcp-Name", request.tool.as_str()),
        ];
        let body = build_body(request, true, self.declares_oauth());
        let exchange = self.post(&body, &headers, self.answer_header(), invocation)?;
        parse_exchange(exchange, CALL_ID, &request.server)
    }

    fn legacy_post(
        &self,
        session: &LegacySession,
        body: &Value,
        invocation: &mut Invocation,
    ) -> Result<HttpExchange, McpTransportError> {
        let mut headers = vec![("MCP-Protocol-Version", session.version.as_str())];
        headers.extend(session.session_id.as_deref().map(|id| (SESSION_HEADER, id)));
        self.post(body, &headers, self.answer_header(), invocation)
    }

    /// CR-2: `initialize`, keep the issued session id, `notifications/initialized`.
    fn initialize(
        &self,
        server: &str,
        invocation: &mut Invocation,
    ) -> Result<LegacySession, McpTransportError> {
        let initialize = json!({
            "jsonrpc": "2.0",
            "id": INITIALIZE_ID,
            "method": "initialize",
            "params": {
                "protocolVersion": LEGACY_PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": client_info(),
            }
        });
        let exchange = self.post(&initialize, &[], SESSION_HEADER, invocation)?;
        let session_id = exchange.header.clone();
        let result = parse_exchange(exchange, INITIALIZE_ID, server)?.content;
        let session = LegacySession {
            version: result["protocolVersion"]
                .as_str()
                .unwrap_or(LEGACY_PROTOCOL_VERSION)
                .to_owned(),
            session_id,
        };
        let initialized = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        self.legacy_post(&session, &initialized, invocation)?;
        Ok(session)
    }

    fn legacy_call(
        &self,
        session: &mut LegacySession,
        request: &McpRequest,
        invocation: &mut Invocation,
    ) -> Result<McpResponse, McpTransportError> {
        let body = build_streamable_http_request_body(request, false);
        let exchange = match self.legacy_post(session, &body, invocation) {
            // CR-2: a 404 for a session means "start a new session" — once.
            Err(McpTransportError::HttpStatus { status: 404, .. })
                if session.session_id.is_some() =>
            {
                *session = self.initialize(&request.server, invocation)?;
                self.legacy_post(session, &body, invocation)
            }
            other => other,
        }?;
        parse_exchange(exchange, CALL_ID, &request.server)
    }
}

impl McpTransport for StreamableHttpTransport {
    fn invoke(&self, request: McpRequest) -> Result<McpResponse, McpTransportError> {
        let mut invocation = Invocation::default();
        let cached = self.cache().clone();
        if let Some(mut session) = cached {
            let result = self.legacy_call(&mut session, &request, &mut invocation);
            // CR-1: a modern rejection on a cached-legacy origin re-probes once.
            let reprobe = matches!(result, Err(McpTransportError::ModernRejection { .. }));
            *self.cache() = (!reprobe).then_some(session);
            if !reprobe {
                return result;
            }
        }
        match self.modern_call(&request, &mut invocation) {
            Err(McpTransportError::HttpStatus { status: 400, .. }) => {
                let mut session = self.initialize(&request.server, &mut invocation)?;
                let result = self.legacy_call(&mut session, &request, &mut invocation);
                *self.cache() = Some(session);
                result
            }
            result => result,
        }
    }

    fn id(&self) -> McpTransportId {
        McpTransportId::StreamableHttp
    }
}

/// Check the raw body for non-JSON errors and the decoded strings/keys for JSON escape
/// spellings, including those in SSE `data` messages.
#[cfg(feature = "oauth")]
fn body_reflects(body: &[u8], lease: &crate::oauth::Lease) -> bool {
    fn escaped_string_reflects(text: &str, lease: &crate::oauth::Lease) -> bool {
        let mut start = None;
        let mut escaped = false;
        let mut has_escape = false;
        for (index, byte) in text.bytes().enumerate() {
            if let Some(open) = start {
                match byte {
                    _ if escaped => escaped = false,
                    b'\\' => {
                        has_escape = true;
                        escaped = true;
                    }
                    b'"' => {
                        start = None;
                        if has_escape
                            && serde_json::from_str::<String>(&text[open..=index])
                                .map(zeroize::Zeroizing::new)
                                .is_ok_and(|decoded| lease.reflected_in(&decoded))
                        {
                            return true;
                        }
                        has_escape = false;
                    }
                    _ => {}
                }
            } else if byte == b'"' {
                start = Some(index);
            }
        }
        false
    }

    if body
        .utf8_chunks()
        .any(|chunk| lease.reflected_in(chunk.valid()))
    {
        return true;
    }
    if !body.contains(&b'\\') {
        return false;
    }
    let Ok(text) = std::str::from_utf8(body) else {
        return false;
    };
    if text.trim_start().starts_with('{') {
        return escaped_string_reflects(text, lease);
    }
    text.lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .any(|data| escaped_string_reflects(data, lease))
}

/// A 2xx is the exchange; a 401 is `Unauthorized`, a modern `400` `ModernRejection`,
/// anything else `HttpStatus`. The body is judged whole, the stored copy is truncated.
fn classify(exchange: HttpExchange) -> Result<HttpExchange, McpTransportError> {
    if (200..=299).contains(&exchange.status) {
        return Ok(exchange);
    }
    let body = &exchange.body[..exchange.body.len().min(MAX_ERROR_BODY)];
    let body = String::from_utf8_lossy(body).into_owned();
    Err(match (exchange.status, modern_code(&exchange.body)) {
        (401, _) => McpTransportError::Unauthorized,
        (400, Some(code)) => McpTransportError::ModernRejection { code, body },
        (status, _) => McpTransportError::HttpStatus {
            status,
            body: Some(body),
        },
    })
}

/// The MCP-reserved code of a modern server's `400`, judged on the full body;
/// `None` is the legacy trigger. Review ruling D-18-8-R2: an
/// `UnsupportedProtocolVersion` whose `data.supported` lists the legacy
/// version takes the legacy path (versioning page: the client SHOULD pick a
/// mutually supported version).
fn modern_code(body: &[u8]) -> Option<i64> {
    let error = serde_json::from_slice::<Value>(body).ok()?["error"].take();
    let code = error["code"]
        .as_i64()
        .filter(|code| MODERN_ERROR_CODES.contains(code))?;
    let supported = error["data"]["supported"].as_array();
    let legacy_ok = supported.is_some_and(|list| list.iter().any(|v| v == LEGACY_PROTOCOL_VERSION));
    (code != UNSUPPORTED_PROTOCOL_VERSION || !legacy_ok).then_some(code)
}

fn client_info() -> Value {
    json!({"name": "maos", "version": env!("CARGO_PKG_VERSION")})
}

/// Review TIA-7c: a 2026-07-28 Streamable HTTP server MAY answer a POST with
/// `text/event-stream`. The IO port exposes one response header (the session
/// id), not `Content-Type`, so the body is sniffed: a body that is not a JSON
/// object is an event stream, and its answer is the `data:` of the first event
/// that is the JSON-RPC response to `id` (requests/notifications skipped).
fn parse_exchange(
    exchange: HttpExchange,
    id: i64,
    server: &str,
) -> Result<McpResponse, McpTransportError> {
    let text = String::from_utf8(exchange.body)
        .map_err(|e| McpTransportError::Transport(format!("utf8: {e}")))?;
    if text.trim_start().starts_with('{') {
        return parse_streamable_http_response(&text, server);
    }
    let response = text
        .replace("\r\n", "\n")
        .split("\n\n")
        .filter_map(event_data)
        .find(|message| message["id"] == id && message.get("method").is_none());
    let response = response.ok_or_else(|| {
        McpTransportError::Transport("no JSON-RPC response in the event stream".into())
    })?;
    super::response_from(&response, server, McpTransportId::StreamableHttp)
}

fn event_data(event: &str) -> Option<Value> {
    let data: Vec<&str> = event
        .lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .map(|data| data.strip_prefix(' ').unwrap_or(data))
        .collect();
    serde_json::from_str(&data.join("\n")).ok()
}

/// Build the JSON-RPC 2.0 `tools/call` body; `modern` adds the 2026-07-28
/// per-request `params._meta` (version, capabilities, client info).
pub fn build_streamable_http_request_body(request: &McpRequest, modern: bool) -> Value {
    build_body(request, modern, false)
}

/// As [`build_streamable_http_request_body`]; `oauth` (modern only) declares the
/// client-credentials extension in `clientCapabilities.extensions` (Story 23-1, D-23-1-20 A).
fn build_body(request: &McpRequest, modern: bool, oauth: bool) -> Value {
    let mut params = json!({"name": request.tool, "arguments": request.args});
    if modern {
        let mut capabilities = json!({});
        #[cfg(feature = "oauth")]
        if oauth {
            capabilities["extensions"] = json!({ crate::oauth::EXTENSION_ID: {} });
        }
        #[cfg(not(feature = "oauth"))]
        let _ = oauth;
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": MODERN_PROTOCOL_VERSION,
            "io.modelcontextprotocol/clientCapabilities": capabilities,
            "io.modelcontextprotocol/clientInfo": client_info(),
        });
    }
    json!({"jsonrpc": "2.0", "id": CALL_ID, "method": "tools/call", "params": params})
}

/// Parse a Streamable HTTP response body into an `McpResponse`.
///
/// Supports two response shapes:
/// - Single-shot JSON (Content-Type: application/json)
/// - SSE-format chunks (Content-Type: text/event-stream)
///
/// For now, we treat the body as a single-shot JSON response.
pub fn parse_streamable_http_response(
    body: &str,
    server_name: &str,
) -> Result<McpResponse, McpTransportError> {
    // Try streamed SSE first
    if !body.trim_start().starts_with('{') && (body.contains("event:") || body.starts_with("data:"))
    {
        return crate::transport::sse::parse_sse_response(body, server_name);
    }

    let value: serde_json::Value = serde_json::from_str(body)
        .map_err(|e| McpTransportError::Transport(format!("http parse: {e}")))?;
    super::response_from(&value, server_name, McpTransportId::StreamableHttp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_request_body_contains_tool_name() {
        let req = McpRequest::new("srv".into(), "tool1".into(), json!({"a":1}));
        let body = build_streamable_http_request_body(&req, false);
        assert_eq!(body["method"], "tools/call");
        assert_eq!(body["params"]["name"], "tool1");
        assert!(body["params"].get("_meta").is_none());
    }

    #[test]
    fn parse_single_shot_json_response() {
        let body = r#"{"jsonrpc":"2.0","id":1,"result":{"name":"echo","content":[{"type":"text","text":"ok"}]}}"#;
        let resp = parse_streamable_http_response(body, "test-server").unwrap();
        assert!(!resp.is_error);
        assert_eq!(
            resp.attribution.transport_id,
            McpTransportId::StreamableHttp
        );
    }

    #[test]
    fn parse_error_response() {
        let body =
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32600,"message":"Invalid Request"}}"#;
        let err = parse_streamable_http_response(body, "srv").unwrap_err();
        match err {
            McpTransportError::ServerError { code, .. } => assert_eq!(code, -32600),
            other => panic!("expected ServerError, got {other:?}"),
        }
    }

    #[test]
    fn parse_sse_format_response_delegates_to_sse_parser() {
        let body = "data: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"name\":\"echo\",\"content\":[]}}\n\n";
        let resp = parse_streamable_http_response(body, "test-server").unwrap();
        assert_eq!(resp.attribution.transport_id, McpTransportId::Sse);
    }
}
