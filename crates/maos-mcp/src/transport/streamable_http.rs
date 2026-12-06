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
    /// Every bearer generation sent during this invocation, across retries, legacy
    /// fallback and rotation; no response may reflect any of them.
    #[cfg(feature = "oauth")]
    sent: Vec<crate::oauth::Lease>,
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

    /// The header an OAuth initialize also asks for on a `403`: that response's own
    /// challenge. No other POST, and no non-OAuth server, selects a second header.
    fn initialize_forbidden_header(&self) -> Option<&'static str> {
        #[cfg(feature = "oauth")]
        if self.oauth.is_some() {
            return Some(crate::oauth::CHALLENGE_HEADER);
        }
        None
    }

    /// One POST, unclassified: the status is data. `authorization` is the whole header value;
    /// `forbidden_header`, when set, is read from a `403` instead of `response_header`.
    fn send(
        &self,
        authorization: Option<&str>,
        body: &Value,
        extra: &[(&str, &str)],
        response_header: &str,
        forbidden_header: Option<&str>,
    ) -> Result<HttpExchange, McpTransportError> {
        let mut headers = vec![
            ("Content-Type", "application/json"),
            ("Accept", "application/json, text/event-stream"),
        ];
        headers.extend(authorization.map(|value| ("Authorization", value)));
        headers.extend_from_slice(extra);
        let bytes = serde_json::to_vec(body)
            .map_err(|e| McpTransportError::Transport(format!("encode: {e}")))?;
        let response = match forbidden_header {
            Some(forbidden) => self
                .transport_inner
                .http_post_exchange_with_forbidden_header(
                    &self.endpoint_url,
                    &bytes,
                    &headers,
                    response_header,
                    forbidden,
                ),
            None => self.transport_inner.http_post_exchange(
                &self.endpoint_url,
                &bytes,
                &headers,
                response_header,
            ),
        };
        response.map_err(|error| {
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
        forbidden_header: Option<&str>,
        invocation: &mut Invocation,
    ) -> Result<HttpExchange, McpTransportError> {
        #[cfg(feature = "oauth")]
        if let Some(oauth) = &self.oauth {
            return self.post_oauth(
                oauth,
                body,
                extra,
                response_header,
                forbidden_header,
                invocation,
            );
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
        let exchange = self.send(
            authorization.as_deref(),
            body,
            extra,
            response_header,
            forbidden_header,
        )?;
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
        forbidden_header: Option<&str>,
        invocation: &mut Invocation,
    ) -> Result<HttpExchange, McpTransportError> {
        use crate::oauth::{bearer_challenge, OAuthError};
        let expected_id = body["id"].as_i64();
        let mut lease = oauth.current().map_err(McpTransportError::OAuth)?;
        loop {
            if let Some(lease) = &lease {
                invocation.remember(lease);
            }
            let authorization = lease.as_ref().map(crate::oauth::Lease::authorization);
            let exchange = self.send(
                authorization.as_deref().map(String::as_str),
                body,
                extra,
                response_header,
                forbidden_header,
            )?;
            // Refuse any bearer of this invocation (old generations too) before challenge,
            // status or JSON-RPC parsing.
            if invocation.reflects(&exchange, expected_id) {
                if exchange.status == 401 {
                    oauth.reject(lease.as_ref());
                }
                wipe(exchange);
                return Err(McpTransportError::OAuth(OAuthError::CredentialReflected));
            }
            // The header holds the challenge only when this response selected it.
            let challenge = challenge_selected(response_header, forbidden_header, exchange.status)
                .then(|| exchange.header.as_deref().and_then(bearer_challenge))
                .flatten();
            let challenge_error = challenge
                .as_ref()
                .and_then(|challenge| challenge.error.as_deref());
            let scope_refused =
                exchange.status == 403 && challenge_error == Some("insufficient_scope");
            if proves_authentication(exchange.status, challenge_error) {
                if let Some(lease) = &lease {
                    lease.mark_accepted();
                }
            }
            match exchange.status {
                401 if invocation.retried => {
                    oauth.reject(lease.as_ref());
                    wipe(exchange);
                    return Err(McpTransportError::OAuth(OAuthError::TokenRejected));
                }
                401 => {
                    invocation.retried = true;
                    wipe(exchange);
                    lease = Some(
                        oauth
                            .after_unauthorized(lease.as_ref(), challenge.as_ref())
                            .map_err(McpTransportError::OAuth)?,
                    );
                }
                403 if scope_refused => {
                    wipe(exchange);
                    return Err(McpTransportError::OAuth(OAuthError::InsufficientScope));
                }
                _ => {
                    return match classify_error(&exchange, false) {
                        None => Ok(exchange),
                        Some(error) => {
                            wipe(exchange);
                            Err(error)
                        }
                    };
                }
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
        let exchange = self.post(&body, &headers, self.answer_header(), None, invocation)?;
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
        self.post(body, &headers, self.answer_header(), None, invocation)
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
        let exchange = self.post(
            &initialize,
            &[],
            SESSION_HEADER,
            self.initialize_forbidden_header(),
            invocation,
        )?;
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

/// Whether this response's header carries a `WWW-Authenticate` challenge: the POST asked for
/// it as its response header, or it is an initialize (which asks for the session id) whose
/// `403` selected the challenge from that same response. Never inferred otherwise.
#[cfg(feature = "oauth")]
fn challenge_selected(response_header: &str, forbidden_header: Option<&str>, status: u16) -> bool {
    response_header == crate::oauth::CHALLENGE_HEADER
        || (status == 403 && forbidden_header == Some(crate::oauth::CHALLENGE_HEADER))
}

/// Wipe a discarded exchange: its body and header may hold credential-adjacent content.
#[cfg(feature = "oauth")]
fn wipe(exchange: HttpExchange) {
    drop(zeroize::Zeroizing::new(exchange.body));
    drop(zeroize::Zeroizing::new(exchange.header.unwrap_or_default()));
}

#[cfg(feature = "oauth")]
impl Invocation {
    /// Remember a bearer sent during this invocation (once per generation).
    fn remember(&mut self, lease: &crate::oauth::Lease) {
        if !self.sent.iter().any(|sent| sent.same_generation(lease)) {
            self.sent.push(lease.clone());
        }
    }

    /// Whether any bearer sent during this invocation (every generation, not only the
    /// current one) appears as credential content in this response.
    fn reflects(&self, exchange: &HttpExchange, expected_id: Option<i64>) -> bool {
        // Nothing sent, nothing to reflect: no parse, no depth guard.
        if self.sent.is_empty() {
            return false;
        }
        let hit = |text: &str| self.sent.iter().any(|lease| lease.reflected_in(text));
        exchange.header.as_deref().is_some_and(hit)
            || reflects_credential(&exchange.body, expected_id, &hit)
    }
}

/// Whether `hit` finds credential content in a response body. Only the top-level
/// `jsonrpc` version and the `id` this client sent are envelope fields we discard.
/// An error code, unlike the id, can reach the caller and must be checked.
/// Check decoded strings and keys, numbers, literals, joined SSE data events,
/// and other SSE fields and comments. Unstructured text checks both raw and decoded content.
#[cfg(feature = "oauth")]
fn reflects_credential(body: &[u8], expected_id: Option<i64>, hit: &dyn Fn(&str) -> bool) -> bool {
    use zeroize::Zeroize as _;
    let Ok(text) = std::str::from_utf8(body) else {
        return body
            .utf8_chunks()
            .any(|chunk| unstructured_reflects(chunk.valid(), hit));
    };
    let scanned = |json: &str| {
        json_reflects(json, expected_id, hit).unwrap_or_else(|| unstructured_reflects(json, hit))
    };
    if text.trim_start().starts_with('{') {
        return scanned(text);
    }
    let expected_event_id = expected_id.map(|id| id.to_string());
    // The joined data never exceeds the body, so it never reallocates: no stray copy. Between
    // events only the initialized bytes are wiped; the drop wipes the whole capacity.
    let mut data = zeroize::Zeroizing::new(Vec::<u8>::new());
    let mut has_data = false;
    for line in text.lines().chain(std::iter::once("")) {
        if line.is_empty() {
            if has_data {
                // Joined from `str` parts and `\n`: always UTF-8; refuse if it somehow is not.
                if std::str::from_utf8(&data).ok().is_none_or(scanned) {
                    return true;
                }
            }
            data[..].zeroize();
            data.clear();
            has_data = false;
        } else if let Some(value) = line.strip_prefix("data:") {
            if !has_data && data.capacity() < text.len() {
                data.reserve_exact(text.len());
            }
            if has_data {
                data.push(b'\n');
            }
            data.extend_from_slice(value.strip_prefix(' ').unwrap_or(value).as_bytes());
            has_data = true;
        } else if line
            .strip_prefix("id:")
            .is_some_and(|value| Some(value.trim()) == expected_event_id.as_deref())
        {
            // The event id of the response this client asked for is framing.
        } else if unstructured_reflects(line, hit) {
            return true;
        }
    }
    false
}

/// The delivery parser (`serde_json`) accepts nesting up to 128: everything it would accept
/// is inspected here; anything deeper is withheld, not reported clear.
#[cfg(feature = "oauth")]
const MAX_SCAN_DEPTH: usize = 128;

#[cfg(feature = "oauth")]
enum Stop {
    Hit,
    TooDeep,
    Malformed,
}

/// Whether a response proves the server accepted the bearer it carried: a 2xx, or an explicit
/// `insufficient_scope` refusal (an authenticated 403). Other statuses (the legacy-probe
/// `400`, `404`, ...) prove nothing about authentication.
#[cfg(feature = "oauth")]
fn proves_authentication(status: u16, challenge_error: Option<&str>) -> bool {
    (200..=299).contains(&status)
        || (status == 403 && challenge_error == Some("insufficient_scope"))
}

/// Where a JSON value sits relative to the JSON-RPC envelope.
#[cfg(feature = "oauth")]
#[derive(Clone, Copy, PartialEq)]
enum Slot {
    Other,
    Root,
    Id,
    Jsonrpc,
}

#[cfg(feature = "oauth")]
impl Slot {
    fn member(self, key: &str) -> Slot {
        match (self, key) {
            (Slot::Root, "id") => Slot::Id,
            (Slot::Root, "jsonrpc") => Slot::Jsonrpc,
            _ => Slot::Other,
        }
    }
}

/// A decoded JSON string: borrowed when it has no escapes, else wiped on drop.
#[cfg(feature = "oauth")]
enum Decoded<'a> {
    Raw(&'a str),
    Owned(zeroize::Zeroizing<String>),
}

#[cfg(feature = "oauth")]
impl Decoded<'_> {
    fn as_str(&self) -> &str {
        match self {
            Decoded::Raw(text) => text,
            Decoded::Owned(text) => text,
        }
    }
}

#[cfg(feature = "oauth")]
struct Scan<'a> {
    text: &'a str,
    pos: usize,
    expected_id: Option<i64>,
    hit: &'a dyn Fn(&str) -> bool,
}

/// `Some(found)` for one well-formed JSON value spanning `text`; `None` when it is not,
/// so the caller falls back to raw text.
#[cfg(feature = "oauth")]
fn json_reflects(text: &str, expected_id: Option<i64>, hit: &dyn Fn(&str) -> bool) -> Option<bool> {
    let mut scan = Scan {
        text,
        pos: 0,
        expected_id,
        hit,
    };
    match scan.value(Slot::Root, 0).and_then(|()| scan.end()) {
        Ok(()) => Some(false),
        // Uninspected depth is never reported clear.
        Err(Stop::Hit | Stop::TooDeep) => Some(true),
        Err(Stop::Malformed) => None,
    }
}

#[cfg(feature = "oauth")]
impl<'a> Scan<'a> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.pos).copied()
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn end(&mut self) -> Result<(), Stop> {
        self.skip_space();
        if self.pos == self.text.len() {
            Ok(())
        } else {
            Err(Stop::Malformed)
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), Stop> {
        self.skip_space();
        if self.peek() == Some(byte) {
            self.pos += 1;
            Ok(())
        } else {
            Err(Stop::Malformed)
        }
    }

    fn check(&self, content: &str) -> Result<(), Stop> {
        if (self.hit)(content) {
            Err(Stop::Hit)
        } else {
            Ok(())
        }
    }

    fn value(&mut self, slot: Slot, depth: usize) -> Result<(), Stop> {
        if depth > MAX_SCAN_DEPTH {
            return Err(Stop::TooDeep);
        }
        self.skip_space();
        match self.peek().ok_or(Stop::Malformed)? {
            b'{' => self.object(slot, depth),
            b'[' => self.array(depth),
            b'"' => {
                let string = self.string()?;
                if slot == Slot::Jsonrpc && string.as_str() == "2.0" {
                    return Ok(());
                }
                self.check(string.as_str())
            }
            b't' => self.word("true"),
            b'f' => self.word("false"),
            b'n' => self.word("null"),
            b'-' | b'0'..=b'9' => {
                let start = self.pos;
                while matches!(
                    self.peek(),
                    Some(b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
                ) {
                    self.pos += 1;
                }
                let number = &self.text[start..self.pos];
                if slot == Slot::Id
                    && self.expected_id.is_some()
                    && is_json_integer(number)
                    && number.parse::<i64>().ok() == self.expected_id
                {
                    return Ok(());
                }
                self.check(number)
            }
            _ => Err(Stop::Malformed),
        }
    }

    fn word(&mut self, word: &str) -> Result<(), Stop> {
        if self.text[self.pos..].starts_with(word) {
            self.pos += word.len();
            self.check(word)
        } else {
            Err(Stop::Malformed)
        }
    }

    fn array(&mut self, depth: usize) -> Result<(), Stop> {
        self.pos += 1;
        self.skip_space();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(());
        }
        loop {
            self.value(Slot::Other, depth + 1)?;
            self.skip_space();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(());
                }
                _ => return Err(Stop::Malformed),
            }
        }
    }

    fn object(&mut self, slot: Slot, depth: usize) -> Result<(), Stop> {
        self.pos += 1;
        self.skip_space();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(());
        }
        loop {
            self.skip_space();
            if self.peek() != Some(b'"') {
                return Err(Stop::Malformed);
            }
            let key = self.string()?;
            let member = slot.member(key.as_str());
            if member == Slot::Other {
                self.check(key.as_str())?;
            }
            drop(key);
            self.expect(b':')?;
            self.value(member, depth + 1)?;
            self.skip_space();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(());
                }
                _ => return Err(Stop::Malformed),
            }
        }
    }

    /// The string at `pos`, decoded. Escapes are decoded leniently (an unpaired surrogate
    /// becomes U+FFFD, an unknown escape its character) so no spelling hides content.
    fn string(&mut self) -> Result<Decoded<'a>, Stop> {
        let bytes = self.text.as_bytes();
        let start = self.pos + 1;
        let mut index = start;
        let mut escaped = false;
        loop {
            match bytes.get(index).ok_or(Stop::Malformed)? {
                b'\\' => {
                    escaped = true;
                    index += 2;
                }
                b'"' => break,
                _ => index += 1,
            }
        }
        let raw = self.text.get(start..index).ok_or(Stop::Malformed)?;
        self.pos = index + 1;
        if !escaped {
            return Ok(Decoded::Raw(raw));
        }
        // Escaped content plus the terminal replacement slack fits without reallocating.
        let mut out = zeroize::Zeroizing::new(String::with_capacity(raw.len() + DECODE_SLACK));
        decode_escapes(raw, &mut out);
        Ok(Decoded::Owned(out))
    }
}

/// The JSON integer grammar: an optional `-`, then `0` or a digit run without a leading
/// zero. Anything else (`+7`, `007`, `7.0`, `7e0`) is not an id spelling and is checked as
/// ordinary content.
#[cfg(feature = "oauth")]
fn is_json_integer(number: &str) -> bool {
    let digits = number.strip_prefix('-').unwrap_or(number);
    match digits.as_bytes() {
        [b'0'] => true,
        [b'1'..=b'9', rest @ ..] => rest.iter().all(u8::is_ascii_digit),
        _ => false,
    }
}

#[cfg(feature = "oauth")]
fn hex4(chars: &mut std::str::Chars<'_>) -> Option<u32> {
    let mut unit = 0;
    for _ in 0..4 {
        unit = unit * 16 + chars.next()?.to_digit(16)?;
    }
    Some(unit)
}

/// A lone `\u` at the very end of the input decodes to U+FFFD (3 bytes) from 2 bytes; every
/// other escape decodes to no more bytes than it spells.
#[cfg(feature = "oauth")]
const DECODE_SLACK: usize = 1;

/// Lenient JSON escape decoding of `raw` appended to `out`: an unpaired surrogate becomes
/// U+FFFD, an unknown escape its character, so no spelling hides content. Needs at most
/// `raw.len() + DECODE_SLACK` bytes of capacity.
#[cfg(feature = "oauth")]
fn decode_escapes(raw: &str, out: &mut String) {
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('b') => out.push('\u{8}'),
            Some('f') => out.push('\u{c}'),
            Some('u') => {
                let unit = hex4(&mut chars);
                let mut ahead = chars.clone();
                let low = match unit {
                    Some(0xD800..=0xDBFF)
                        if ahead.next() == Some('\\') && ahead.next() == Some('u') =>
                    {
                        hex4(&mut ahead).filter(|low| (0xDC00..=0xDFFF).contains(low))
                    }
                    _ => None,
                };
                let decoded = match (unit, low) {
                    (Some(high @ 0xD800..=0xDBFF), Some(low)) => {
                        chars = ahead;
                        char::from_u32(0x1_0000 + ((high - 0xD800) << 10) + (low - 0xDC00))
                    }
                    (Some(unit), _) => char::from_u32(unit),
                    (None, _) => None,
                };
                out.push(decoded.unwrap_or('\u{fffd}'));
            }
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
}

/// Fail-closed inspection of text that is not one well-formed JSON value: structure cannot be
/// trusted, so every escape in the whole text is decoded (one linear pass into one wiped
/// buffer of at most `text.len() + DECODE_SLACK` bytes) and both spellings are checked.
#[cfg(feature = "oauth")]
fn unstructured_reflects(text: &str, hit: &dyn Fn(&str) -> bool) -> bool {
    if hit(text) {
        return true;
    }
    if !text.contains('\\') {
        return false;
    }
    let mut out = zeroize::Zeroizing::new(String::with_capacity(text.len() + DECODE_SLACK));
    decode_escapes(text, &mut out);
    hit(&out)
}

/// A 2xx is the exchange; a 401 is `Unauthorized`, a modern `400` `ModernRejection`,
/// anything else `HttpStatus`. The body is judged whole, the stored copy is truncated.
fn classify(exchange: HttpExchange) -> Result<HttpExchange, McpTransportError> {
    match classify_error(&exchange, true) {
        None => Ok(exchange),
        Some(error) => Err(error),
    }
}

/// The error for a non-2xx exchange, `None` for a 2xx. The body is judged whole for the era;
/// `keep_body` decides whether a truncated copy rides in the error. An OAuth server's
/// error body never does: only the status (and a modern code) is returned.
fn classify_error(exchange: &HttpExchange, keep_body: bool) -> Option<McpTransportError> {
    if (200..=299).contains(&exchange.status) {
        return None;
    }
    let body = || {
        if keep_body {
            String::from_utf8_lossy(&exchange.body[..exchange.body.len().min(MAX_ERROR_BODY)])
                .into_owned()
        } else {
            String::new()
        }
    };
    Some(match (exchange.status, modern_code(&exchange.body)) {
        (401, _) => McpTransportError::Unauthorized,
        (400, Some(code)) => McpTransportError::ModernRejection { code, body: body() },
        (status, _) => McpTransportError::HttpStatus {
            status,
            body: keep_body.then(body),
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

    #[cfg(feature = "oauth")]
    fn hit(token: &'static str) -> impl Fn(&str) -> bool {
        move |text| text.contains(token)
    }

    #[cfg(feature = "oauth")]
    mod reflection {
        use super::*;
        use crate::oauth::Lease;

        const FRAME: &str =
            r#"{"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"ok"}]}}"#;

        fn reflects(body: &str, token: &'static str) -> bool {
            reflects_credential(body.as_bytes(), Some(CALL_ID), &hit(token))
        }

        #[test]
        fn a_framing_id_equal_to_the_bearer_is_not_a_reflection() {
            assert!(!reflects(FRAME, "1"));
            assert!(!reflects(
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32600,"message":"nope"}}"#,
                "1"
            ));
            assert!(!reflects(&format!("data: {FRAME}\n\n"), "1"));
            assert!(!reflects(
                &format!("id: 1\nevent: message\ndata: {FRAME}\n\n"),
                "1"
            ));
            assert!(!reflects(
                "data: {\"jsonrpc\":\"2.0\",\ndata: \"id\":1}\n\n",
                "2.0"
            ));
        }

        #[test]
        fn only_the_id_this_client_sent_is_framing() {
            assert!(reflects(r#"{"jsonrpc":"2.0","id":7,"result":{}}"#, "7"));
            assert!(reflects(r#"{"jsonrpc":"2.0","id":"1","result":{}}"#, "1"));
            assert!(reflects(
                r#"{"jsonrpc":"2.0","id":1,"result":{"id":1}}"#,
                "1"
            ));
            assert!(!reflects_credential(FRAME.as_bytes(), None, &hit("zzz")));
            assert!(reflects_credential(
                br#"{"id":1,"result":{}}"#,
                None,
                &hit("1")
            ));
        }

        #[test]
        fn only_a_valid_json_integer_id_is_framing() {
            for id in ["01", "001", "-0001"] {
                let body = format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{{}}}}"#);
                assert!(reflects(&body, "1"), "id spelling {id}");
            }
            assert!(!reflects(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#, "1"));
        }

        #[test]
        fn credential_content_is_found_in_any_json_position_and_spelling() {
            let token = "fixture-token-a";
            for body in [
                r#"{"id":1,"result":{"text":"fixture-token-a"}}"#,
                r#"{"id":1,"result":{"text":"fixture\u002dtoken-a"}}"#,
                r#"{"id":1,"result":{"fixture\u002dtoken-a":true}}"#,
                r#"{"id":1,"result":{"text":"x \"fixture-token-\u0061\" y"}}"#,
                r#"{"id":1,"error":{"code":-32000,"message":"fixture-token-a"}}"#,
                r#"{"id":1,"result":["a",{"b":["fixture-token-a"]}]}"#,
                "plain text fixture-token-a",
                r#"{"id":1,"result":{"text":"fixture-token-a""#,
            ] {
                assert!(reflects(body, token), "{body}");
            }
            assert!(reflects(r#"{"id":1,"result":{"n":4242}}"#, "4242"));
            assert!(reflects(
                r#"{"id":1,"error":{"code":-32600,"message":"nope"}}"#,
                "32600"
            ));
            assert!(!reflects(
                r#"{"id":1,"result":{"text":"fixture-token-b"}}"#,
                token
            ));
        }

        #[test]
        fn credential_content_is_found_in_sse_events() {
            let token = "fixture-token-a";
            for body in [
                "data: {\"id\":1,\"result\":{\"t\":\"fixture-token-a\"}}\n\n",
                "data: {\"id\":1,\"result\":{\"t\":\"fixture\\u002dtoken-a\"}}\r\n\r\n",
                "data: {\"id\":1,\ndata: \"result\":\"fix\\u0074ure-token-a\"}\n\n",
                "event: fixture-token-a\ndata: {\"id\":1}\n\n",
                ": fixture-token-a\ndata: {\"id\":1}\n\n",
                "id: fixture-token-a\ndata: {\"id\":1}\n\n",
                "data: not json fixture-token-a\n\n",
                "data: {\"id\":1,\"result\":\"\\ud83d\\ude00fixture-token-a\"}\n\n",
            ] {
                assert!(reflects(body, token), "{body:?}");
            }
            assert!(reflects(
                "data: {\"id\":1,\"result\":\"\\ud83d\\ude00x\"}\n\n",
                "\u{1f600}x"
            ));
            assert!(!reflects(
                "data: {\"id\":1,\"result\":\"\\ud83d\\ude00x\"}\n\n",
                "fixture-token-a"
            ));
        }

        #[test]
        fn invalid_utf8_and_trailing_garbage_fail_closed() {
            let mut body = br#"{"id":1,"result":""#.to_vec();
            body.extend_from_slice(b"\xff fixture-token-a");
            assert!(reflects_credential(
                &body,
                Some(CALL_ID),
                &hit("fixture-token-a")
            ));
            assert!(reflects(r#"{"id":1} fixture-token-a"#, "fixture-token-a"));
            let deep = format!("{}1{}", "[".repeat(200), "]".repeat(200));
            assert!(reflects(
                &format!("{{\"id\":1,\"r\":{deep},\"t\":\"fixture-token-a\"}}"),
                "fixture-token-a"
            ));
        }

        #[test]
        fn every_bearer_of_the_invocation_is_withheld_across_rotation() {
            let mut invocation = Invocation::default();
            let first = Lease::fixture(1, "fixture-old");
            let second = Lease::fixture(2, "fixture-new");
            invocation.remember(&first);
            invocation.remember(&first);
            invocation.remember(&second);
            assert_eq!(invocation.sent.len(), 2);
            let exchange = |body: &str, header: Option<&str>| HttpExchange {
                status: 200,
                body: body.as_bytes().to_vec(),
                header: header.map(str::to_owned),
            };
            let clean = exchange(FRAME, Some("session-fixture"));
            assert!(!invocation.reflects(&clean, Some(CALL_ID)));
            let old_in_body = exchange(r#"{"id":1,"result":"fixture-old"}"#, None);
            assert!(invocation.reflects(&old_in_body, Some(CALL_ID)));
            let new_in_body = exchange(r#"{"id":1,"result":"fixture\u002dnew"}"#, None);
            assert!(invocation.reflects(&new_in_body, Some(CALL_ID)));
            let old_in_header = exchange(FRAME, Some("Bearer fixture-old"));
            assert!(invocation.reflects(&old_in_header, Some(CALL_ID)));
        }

        #[test]
        fn no_sent_bearer_means_no_reflection_even_for_deep_metadata() {
            let invocation = Invocation::default();
            let deep = format!("{}1{}", "[".repeat(300), "]".repeat(300));
            let exchange = HttpExchange {
                status: 200,
                body: format!("{{\"id\":1,\"r\":{deep}}}").into_bytes(),
                header: Some("session-fixture".to_owned()),
            };
            assert!(!invocation.reflects(&exchange, Some(CALL_ID)));
        }

        #[test]
        fn plain_refusal_diagnostics_remain_sanitizable() {
            assert!(!reflects(
                "plain refusal: not available\\u0021",
                "fixture-token-a"
            ));
        }

        #[test]
        fn many_benign_sse_events_are_clear() {
            let body: String = (0..64)
                .map(|n| format!("data: {{\"id\":{n},\"result\":\"benign\\u0021 {n}\"}}\n\n"))
                .collect();
            assert!(!reflects(&body, "fixture-token-a"));
            assert!(reflects(
                &format!("{body}data: {{\"id\":1,\"result\":\"fixture\\u002dtoken-a\"}}\n\n"),
                "fixture-token-a"
            ));
        }

        #[test]
        fn the_challenge_is_read_only_from_the_selected_header() {
            use crate::oauth::CHALLENGE_HEADER;
            assert!(challenge_selected(CHALLENGE_HEADER, None, 401));
            assert!(challenge_selected(CHALLENGE_HEADER, None, 403));
            assert!(!challenge_selected(SESSION_HEADER, None, 403));
            assert!(challenge_selected(
                SESSION_HEADER,
                Some(CHALLENGE_HEADER),
                403
            ));
            assert!(!challenge_selected(
                SESSION_HEADER,
                Some(CHALLENGE_HEADER),
                401
            ));
            assert!(!challenge_selected(
                SESSION_HEADER,
                Some(CHALLENGE_HEADER),
                200
            ));
        }

        #[test]
        fn literals_are_content_and_nesting_up_to_the_delivery_limit_is_inspected() {
            assert!(reflects(r#"{"id":1,"ok":true}"#, "true"));
            assert!(reflects(r#"{"id":1,"ok":false}"#, "false"));
            assert!(reflects(r#"{"id":1,"v":null}"#, "null"));
            assert!(!reflects(r#"{"id":1,"ok":true}"#, "fixture-token-a"));
            let nested = |depth: usize, leaf: &str| {
                format!(
                    "{{\"id\":1,\"r\":{}\"{leaf}\"{}}}",
                    "[".repeat(depth),
                    "]".repeat(depth)
                )
            };
            // Within what the delivery parser accepts: inspected, escapes decoded.
            assert!(reflects(
                &nested(100, "fixture\\u002dtoken-a"),
                "fixture-token-a"
            ));
            assert!(!reflects(&nested(100, "benign"), "fixture-token-a"));
            // Beyond the inspection limit nothing is claimed clear.
            assert!(reflects(&nested(300, "benign"), "fixture-token-a"));
        }

        #[test]
        fn oauth_http_errors_carry_status_only() {
            let exchange = |status: u16, body: &str| HttpExchange {
                status,
                body: body.as_bytes().to_vec(),
                header: None,
            };
            let modern = exchange(
                400,
                r#"{"error":{"code":-32022,"message":"fixture-body-text"}}"#,
            );
            let kept = classify_error(&modern, true).unwrap();
            assert!(format!("{kept:?}").contains("fixture-body-text"));
            let dropped = classify_error(&modern, false).unwrap();
            assert!(matches!(
                &dropped,
                McpTransportError::ModernRejection { code: -32022, body } if body.is_empty()
            ));
            let legacy = classify_error(&exchange(400, "fixture-body-text"), false).unwrap();
            assert!(matches!(
                &legacy,
                McpTransportError::HttpStatus {
                    status: 400,
                    body: None
                }
            ));
            let other = classify_error(&exchange(500, "fixture-body-text"), false).unwrap();
            assert!(matches!(
                &other,
                McpTransportError::HttpStatus {
                    status: 500,
                    body: None
                }
            ));
            assert!(classify_error(&exchange(200, "{}"), false).is_none());
            assert!(matches!(
                classify_error(&exchange(401, "x"), false),
                Some(McpTransportError::Unauthorized)
            ));
        }

        #[test]
        fn only_success_or_an_explicit_scope_refusal_proves_authentication() {
            assert!(proves_authentication(200, None));
            assert!(proves_authentication(202, None));
            assert!(proves_authentication(403, Some("insufficient_scope")));
            assert!(!proves_authentication(403, None));
            assert!(!proves_authentication(403, Some("invalid_token")));
            for status in [400, 401, 404, 405, 406, 415, 500] {
                assert!(!proves_authentication(status, Some("insufficient_scope")));
            }
        }
    }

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
