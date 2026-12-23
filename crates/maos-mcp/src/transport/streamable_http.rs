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
#[cfg(feature = "oauth")]
use std::time::Instant;

use maos_domain::outbound::PolicedPort;
use maos_domain::ports::io_subsystem::{HttpExchange, IoError, IoSubsystemPort};
use maos_domain::ports::mcp::{
    AuditState, CallScope, McpCallResponse, McpError, McpRequest, McpResponse, McpTransportId,
    NotDispatchedReason, UnknownDetail, WritePermit,
};
use serde_json::{json, Value};

use super::{McpTransport, McpTransportError, ScopedIo};
use crate::PreparedWrite;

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
/// The id of a probe request (`tools/list`, `ping`).
const PROBE_ID: i64 = 2;
/// JSON-RPC "method not found": the probe's cue to try `ping`.
const METHOD_NOT_FOUND: i64 = -32601;

/// The session a cached-legacy origin speaks under (CR-2).
#[derive(Clone)]
struct LegacySession {
    version: String,
    session_id: Option<String>,
}

/// What this origin is known to speak (CR-1). `Unknown` = never probed, or a write found
/// the cached era stale (a modern 400, a rejected legacy session): the next write probes.
#[derive(Clone)]
enum Era {
    Unknown,
    Modern,
    Legacy(LegacySession),
}

/// What every view of one transport shares: the era cache and the OAuth client. A scoped
/// view ([`McpTransport::scoped`]) is a new transport over the same `Arc<Shared>`. No lock
/// is ever held across an exchange.
struct Shared {
    era: Mutex<Era>,
    /// Story 23-1 — this server's OAuth client; mutually exclusive with `bearer`.
    #[cfg(feature = "oauth")]
    oauth: Option<crate::oauth::OAuthClient>,
}

impl Shared {
    fn era(&self) -> MutexGuard<'_, Era> {
        self.era.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// How the exchanges of one invocation are allowed to behave.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    /// A read: today's behaviour (one 401 retry, the legacy fallback, the session repair).
    #[default]
    Read,
    /// The non-mutating probe before a write: one bounded challenge round, holds the bearer.
    Probe,
    /// The one mutating exchange: never resends, never asks for a token (O2).
    Send,
}

/// Authentication state belongs to the tools/call, not an individual POST.
#[derive(Default)]
struct Invocation {
    mode: Mode,
    #[cfg(feature = "oauth")]
    retried: bool,
    /// Every bearer generation sent during this invocation, across retries, legacy
    /// fallback and rotation; no response may reflect any of them.
    #[cfg(feature = "oauth")]
    sent: Vec<crate::oauth::Lease>,
    /// The bearer a probe or a write holds: the one its call already has.
    #[cfg(feature = "oauth")]
    lease: Option<crate::oauth::Lease>,
}

impl Invocation {
    /// The mutating exchange: no replay, no new token, strict answer parsing.
    fn sealed(&self) -> bool {
        self.mode == Mode::Send
    }
}

/// The per-call view of a scoped transport.
struct View {
    scope: CallScope,
    /// This call's OAuth client view (same shared state, the call's scoped port).
    #[cfg(feature = "oauth")]
    oauth: Option<crate::oauth::OAuthClient>,
}

impl View {
    fn duplicate(&self) -> View {
        View {
            scope: self.scope.clone(),
            #[cfg(feature = "oauth")]
            oauth: self.oauth.as_ref().map(crate::oauth::OAuthClient::share),
        }
    }
}

/// Streamable HTTP transport — DEFAULT at v0.5-α. Deliberately not `Debug`:
/// it holds the bearer (or the OAuth client, which holds the client secret and the token).
pub struct StreamableHttpTransport {
    transport_inner: PolicedPort,
    endpoint_url: String,
    bearer: Option<Arc<str>>,
    /// CR-1 era cache and the OAuth client, shared by every scoped view of this transport.
    shared: Arc<Shared>,
    /// `Some` on a scoped view: the call this transport serves.
    view: Option<View>,
}

impl StreamableHttpTransport {
    /// `bearer`, when present, is sent as `Authorization: Bearer` on every
    /// request (CR-5); absent, no `Authorization` header is sent. Surrounding
    /// ASCII whitespace (a pasted or file-read `\r\n`) is trimmed (review BH-1).
    pub fn new(transport_inner: PolicedPort, endpoint_url: String, bearer: Option<String>) -> Self {
        Self::with_shared(
            transport_inner,
            endpoint_url,
            bearer.map(|bearer| Arc::from(bearer.trim_ascii())),
            Shared {
                era: Mutex::new(Era::Unknown),
                #[cfg(feature = "oauth")]
                oauth: None,
            },
        )
    }

    fn with_shared(
        transport_inner: PolicedPort,
        endpoint_url: String,
        bearer: Option<Arc<str>>,
        shared: Shared,
    ) -> Self {
        Self {
            transport_inner,
            endpoint_url,
            bearer,
            shared: Arc::new(shared),
            view: None,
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
        transport_inner: PolicedPort,
        oauth: crate::oauth::OAuthClient,
    ) -> Result<Self, crate::oauth::OAuthError> {
        if !transport_inner.never_follows_redirects() {
            return Err(crate::oauth::OAuthError::ConfigInvalid);
        }
        let endpoint_url = oauth.resource().to_owned();
        Ok(Self::with_shared(
            transport_inner,
            endpoint_url,
            None,
            Shared {
                era: Mutex::new(Era::Unknown),
                oauth: Some(oauth),
            },
        ))
    }

    /// This transport again: the same shared state, the same view of one call.
    fn duplicate(&self) -> Self {
        Self {
            transport_inner: self.transport_inner.clone(),
            endpoint_url: self.endpoint_url.clone(),
            bearer: self.bearer.clone(),
            shared: Arc::clone(&self.shared),
            view: self.view.as_ref().map(View::duplicate),
        }
    }

    /// The call this transport serves; `None` on the unscoped transport.
    fn scope(&self) -> Option<&CallScope> {
        self.view.as_ref().map(|view| &view.scope)
    }

    /// The OAuth client of this transport: a scoped view uses ONLY its own scoped view of
    /// the client, never the unscoped one.
    #[cfg(feature = "oauth")]
    fn oauth(&self) -> Option<&crate::oauth::OAuthClient> {
        match &self.view {
            Some(view) => view.oauth.as_ref(),
            None => self.shared.oauth.as_ref(),
        }
    }

    /// No exchange starts once the call's scope is cancelled or its wall has passed.
    fn check_scope(&self) -> Result<(), McpTransportError> {
        match self.scope().and_then(refusal_reason) {
            Some(_) => Err(McpTransportError::Transport("call scope ended".into())),
            None => Ok(()),
        }
    }

    /// The response header a call or notification asks for: `Mcp-Session-Id` (its
    /// only reader is `initialize`) except on an OAuth server, where it is the
    /// challenge of a 401 or 403 (D-23-1-06 A).
    fn answer_header(&self) -> &'static str {
        #[cfg(feature = "oauth")]
        if self.oauth().is_some() {
            return crate::oauth::CHALLENGE_HEADER;
        }
        SESSION_HEADER
    }

    /// Whether modern requests declare the client-credentials extension (D-23-1-20 A).
    fn declares_oauth(&self) -> bool {
        #[cfg(feature = "oauth")]
        return self.oauth().is_some();
        #[cfg(not(feature = "oauth"))]
        false
    }

    /// The header an OAuth initialize also asks for on a `403`: that response's own
    /// challenge. No other POST, and no non-OAuth server, selects a second header.
    fn initialize_forbidden_header(&self) -> Option<&'static str> {
        #[cfg(feature = "oauth")]
        if self.oauth().is_some() {
            return Some(crate::oauth::CHALLENGE_HEADER);
        }
        None
    }

    /// One POST, unclassified: the status is data. `authorization` is the whole header value;
    /// `forbidden_header`, when set, is read from a `403` instead of `response_header`.
    fn exchange(
        &self,
        authorization: Option<&str>,
        body: &Value,
        extra: &[(&str, &str)],
        response_header: &str,
        forbidden_header: Option<&str>,
    ) -> Result<HttpExchange, McpTransportError> {
        self.check_scope()?;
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
            // The policed port refuses a 3xx without following it and keeps its status, as the
            // adapter's own 3xx answer is classified.
            if let IoError::Transport(text) = &error {
                if let Some(Some(status)) = maos_domain::outbound::redirect_status(text) {
                    return McpTransportError::HttpStatus { status, body: None };
                }
            }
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
        if let Some(oauth) = self.oauth() {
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
        let exchange = self.exchange(
            authorization.as_deref(),
            body,
            extra,
            response_header,
            forbidden_header,
        )?;
        classify(self.refuse_reflection(exchange, body["id"].as_i64())?)
    }

    /// Fail closed on a static-bearer response that carries the bearer in its header or body:
    /// withheld whole, before any status, error body or JSON-RPC parsing can copy it out.
    fn refuse_reflection(
        &self,
        exchange: HttpExchange,
        id: Option<i64>,
    ) -> Result<HttpExchange, McpTransportError> {
        let Some(bearer) = self.bearer.as_deref().filter(|bearer| !bearer.is_empty()) else {
            return Ok(exchange);
        };
        let hit = |text: &str| text.contains(bearer);
        if !(exchange.header.as_deref().is_some_and(hit)
            || reflects_credential(&exchange.body, id, &hit))
        {
            return Ok(exchange);
        }
        wipe(exchange);
        Err(McpTransportError::CredentialReflected)
    }

    /// The token for the next request of a read or a probe's first exchange: this call's
    /// scoped acquisition (charged to its scope) or, unscoped, the client's own.
    #[cfg(feature = "oauth")]
    fn current_lease(
        &self,
        oauth: &crate::oauth::OAuthClient,
    ) -> Result<Option<crate::oauth::Lease>, McpTransportError> {
        let acquired = match self.scope() {
            Some(scope) => oauth.current_scoped(scope).map(|acquired| acquired.lease),
            None => oauth.current(),
        };
        acquired.map_err(McpTransportError::OAuth)
    }

    /// A 401: the token to retry with. Scoped, this is the call's one bounded acquisition.
    #[cfg(feature = "oauth")]
    fn after_unauthorized(
        &self,
        oauth: &crate::oauth::OAuthClient,
        used: Option<&crate::oauth::Lease>,
        challenge: Option<&crate::oauth::BearerChallenge>,
    ) -> Result<crate::oauth::Lease, McpTransportError> {
        let lease = match self.scope() {
            Some(scope) => oauth
                .after_unauthorized_scoped(scope, used, challenge)
                .and_then(|acquired| {
                    acquired
                        .lease
                        .ok_or(crate::oauth::OAuthError::TokenUnavailable)
                }),
            None => oauth.after_unauthorized(used, challenge),
        };
        lease.map_err(McpTransportError::OAuth)
    }

    /// Story 23-1: the same POST with this server's token. No token yet means the server
    /// is asked without one. One 401 retry spans the whole invocation, including
    /// legacy fallback and repair (D-23-1-12 A); the mutating exchange has none (R4, O2).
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
        let mut lease = match invocation.mode {
            // A write never asks for a token (O2): it sends with the lease it was prepared with.
            Mode::Send => invocation.lease.clone(),
            Mode::Probe if invocation.lease.is_some() => invocation.lease.clone(),
            Mode::Probe | Mode::Read => self.current_lease(oauth)?,
        };
        loop {
            if let Some(lease) = &lease {
                invocation.remember(lease);
                invocation.lease = Some(lease.clone());
            }
            let authorization = lease.as_ref().map(crate::oauth::Lease::authorization);
            let exchange = self.exchange(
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
                401 if invocation.retried || invocation.sealed() => {
                    oauth.reject(lease.as_ref());
                    wipe(exchange);
                    return Err(McpTransportError::OAuth(OAuthError::TokenRejected));
                }
                401 => {
                    invocation.retried = true;
                    wipe(exchange);
                    lease =
                        Some(self.after_unauthorized(oauth, lease.as_ref(), challenge.as_ref())?);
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
        parse_answer(invocation, exchange, CALL_ID, &request.server)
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
            // CR-2: a 404 for a session means "start a new session" — once, and never for the
            // mutating exchange (R3): its answer ends the call.
            Err(McpTransportError::HttpStatus { status: 404, .. })
                if session.session_id.is_some() && !invocation.sealed() =>
            {
                *session = self.initialize(&request.server, invocation)?;
                self.legacy_post(session, &body, invocation)
            }
            other => other,
        }?;
        parse_answer(invocation, exchange, CALL_ID, &request.server)
    }

    /// One `tools/call` under the era this origin is known to speak. A read keeps today's
    /// replays (R1 to R3); the mutating exchange never resends: each response ends the call.
    fn call_with_era(
        &self,
        request: &McpRequest,
        era: Era,
        invocation: &mut Invocation,
    ) -> Result<McpResponse, McpTransportError> {
        if let Era::Legacy(mut session) = era {
            let result = self.legacy_call(&mut session, request, invocation);
            // CR-1: a modern rejection on a cached-legacy origin re-probes once.
            let reprobe = matches!(result, Err(McpTransportError::ModernRejection { .. }));
            // A session the server no longer knows ends a write's call: the next write probes.
            let expired = invocation.sealed()
                && session.session_id.is_some()
                && matches!(
                    result,
                    Err(McpTransportError::HttpStatus { status: 404, .. })
                );
            *self.shared.era() = if reprobe || expired {
                Era::Unknown
            } else {
                Era::Legacy(session)
            };
            if !reprobe || invocation.sealed() {
                return result;
            }
        }
        match self.modern_call(request, invocation) {
            Err(McpTransportError::HttpStatus { status: 400, .. }) if !invocation.sealed() => {
                let mut session = self.initialize(&request.server, invocation)?;
                let result = self.legacy_call(&mut session, request, invocation);
                *self.shared.era() = Era::Legacy(session);
                result
            }
            other => {
                match &other {
                    Ok(_) | Err(McpTransportError::ServerError { .. }) => {
                        *self.shared.era() = Era::Modern;
                    }
                    // Only a write's call reaches here with a 400: the cached era is stale.
                    Err(McpTransportError::HttpStatus { status: 400, .. }) => {
                        *self.shared.era() = Era::Unknown;
                    }
                    Err(_) => {}
                }
                other
            }
        }
    }

    /// Why a probe step failed, as the reason a write was not dispatched.
    fn probe_reason(&self, error: &McpTransportError) -> NotDispatchedReason {
        if let Some(reason) = self.scope().and_then(refusal_reason) {
            return reason;
        }
        match error {
            McpTransportError::Unauthorized => NotDispatchedReason::TokenRejected,
            #[cfg(feature = "oauth")]
            McpTransportError::OAuth(crate::oauth::OAuthError::TokenRejected) => {
                NotDispatchedReason::TokenRejected
            }
            #[cfg(feature = "oauth")]
            McpTransportError::OAuth(crate::oauth::OAuthError::AcquisitionExhausted) => {
                NotDispatchedReason::TokenBudget
            }
            #[cfg(feature = "oauth")]
            McpTransportError::OAuth(crate::oauth::OAuthError::ScopeCancelled) => {
                NotDispatchedReason::Cancelled
            }
            _ => NotDispatchedReason::ProbeFailed,
        }
    }

    /// One modern probe request (`tools/list` or `ping`).
    fn probe_modern(&self, method: &str, invocation: &mut Invocation) -> ProbeStep {
        let body = json!({
            "jsonrpc": "2.0",
            "id": PROBE_ID,
            "method": method,
            "params": {"_meta": modern_meta(self.declares_oauth())},
        });
        let headers = [
            ("MCP-Protocol-Version", MODERN_PROTOCOL_VERSION),
            ("Mcp-Method", method),
        ];
        match self.post(&body, &headers, self.answer_header(), None, invocation) {
            Ok(exchange) => probe_answer(exchange),
            // A non-reserved 400 is the legacy trigger (CR-1).
            Err(McpTransportError::HttpStatus { status: 400, .. }) => ProbeStep::Legacy,
            Err(McpTransportError::ModernRejection { .. }) => ProbeStep::Unavailable,
            Err(error) => ProbeStep::Failed(self.probe_reason(&error)),
        }
    }

    /// One legacy probe request under `session`.
    fn probe_legacy(
        &self,
        session: &LegacySession,
        method: &str,
        invocation: &mut Invocation,
    ) -> ProbeStep {
        let body = json!({"jsonrpc": "2.0", "id": PROBE_ID, "method": method, "params": {}});
        match self.legacy_post(session, &body, invocation) {
            Ok(exchange) => probe_answer(exchange),
            Err(McpTransportError::ModernRejection { .. }) => ProbeStep::Unavailable,
            Err(error) => {
                if matches!(error, McpTransportError::HttpStatus { status: 404, .. })
                    && session.session_id.is_some()
                {
                    // The cached session is gone: forget it, the next write probes afresh.
                    *self.shared.era() = Era::Unknown;
                }
                ProbeStep::Failed(self.probe_reason(&error))
            }
        }
    }

    /// The probe contract (O2 a, D-23-9-13): at most two logical methods, `tools/list` and,
    /// only when that is "method not found" or the reserved modern rejection, `ping` once.
    /// A non-reserved 400 is the legacy trigger: `initialize`, `initialized`, then the same
    /// logical probe under the session. Settles the shared era on success.
    fn probe(&self, server: &str, invocation: &mut Invocation) -> Result<Era, NotDispatchedReason> {
        let cached = self.shared.era().clone();
        let session = match cached {
            Era::Legacy(session) => session,
            Era::Unknown | Era::Modern => {
                let step = match self.probe_modern("tools/list", invocation) {
                    ProbeStep::Unavailable => match self.probe_modern("ping", invocation) {
                        // Two logical methods at most: a 400 to `ping` is no third probe.
                        ProbeStep::Legacy => ProbeStep::Unavailable,
                        other => other,
                    },
                    other => other,
                };
                match step {
                    ProbeStep::Answered => return Ok(self.settle(Era::Modern)),
                    ProbeStep::Failed(reason) => return Err(reason),
                    ProbeStep::Unavailable => return Err(NotDispatchedReason::ProbeUnsupported),
                    ProbeStep::Legacy => {}
                }
                self.initialize(server, invocation)
                    .map_err(|error| self.probe_reason(&error))?
            }
        };
        let step = match self.probe_legacy(&session, "tools/list", invocation) {
            ProbeStep::Unavailable => self.probe_legacy(&session, "ping", invocation),
            other => other,
        };
        match step {
            ProbeStep::Answered => Ok(self.settle(Era::Legacy(session))),
            ProbeStep::Failed(reason) => Err(reason),
            ProbeStep::Unavailable | ProbeStep::Legacy => {
                Err(NotDispatchedReason::ProbeUnsupported)
            }
        }
    }

    fn settle(&self, era: Era) -> Era {
        *self.shared.era() = era.clone();
        era
    }
}

/// What one probe request came to.
enum ProbeStep {
    /// A JSON-RPC result.
    Answered,
    /// "Method not found", or the reserved modern rejection.
    Unavailable,
    /// A non-reserved 400 to a modern request: the origin speaks the legacy era.
    Legacy,
    Failed(NotDispatchedReason),
}

/// Why the call's scope refuses further work, if it does.
fn refusal_reason(scope: &CallScope) -> Option<NotDispatchedReason> {
    if scope.is_cancelled() {
        Some(NotDispatchedReason::Cancelled)
    } else if scope.wall_passed() {
        Some(NotDispatchedReason::WallPassed)
    } else {
        None
    }
}

/// The JSON-RPC answer to `id` in a body that is one JSON object or an event stream: the first
/// message with that id and no method, which must be a well-formed 2.0 response (exactly one
/// of `result` and an `error` object with an integer code and a string message). A malformed
/// matching message is no answer; a later event is never taken in its place.
///
/// `strict` (the mutating exchange only) additionally rejects a duplicate JSON object member at
/// any depth, a `data:` event that is not JSON, and a stream with more than one
/// response-bearing event for `id`; unrelated notifications and other ids stay allowed.
fn jsonrpc_answer(text: &str, id: i64, strict: bool) -> Option<Value> {
    let ours = |message: &Value| message["id"] == id && message.get("method").is_none();
    let message = if text.trim_start().starts_with('{') {
        let message = if strict {
            strict_json(text)?
        } else {
            serde_json::from_str::<Value>(text).ok()?
        };
        ours(&message).then_some(message)?
    } else if strict {
        let mut answer = None;
        for event in text.replace("\r\n", "\n").split("\n\n") {
            let Some(data) = event_payload(event) else {
                continue;
            };
            let message = strict_json(&data)?;
            if ours(&message) && answer.replace(message).is_some() {
                return None;
            }
        }
        answer?
    } else {
        text.replace("\r\n", "\n")
            .split("\n\n")
            .filter_map(event_data)
            .find(ours)?
    };
    let shaped = match (message.get("result"), message.get("error")) {
        (Some(_), None) => true,
        (None, Some(error)) => error["code"].as_i64().is_some() && error["message"].is_string(),
        _ => false,
    };
    (message["jsonrpc"] == "2.0" && shaped).then_some(message)
}

/// One JSON value in which no object repeats a member name; anything else is `None`.
fn strict_json(text: &str) -> Option<Value> {
    serde_json::from_str::<StrictValue>(text)
        .ok()
        .map(|value| value.0)
}

struct StrictValue(Value);

impl<'de> serde::Deserialize<'de> for StrictValue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Strict;

        impl<'de> serde::de::Visitor<'de> for Strict {
            type Value = StrictValue;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a JSON value without a duplicate member")
            }

            fn visit_bool<E>(self, value: bool) -> Result<StrictValue, E> {
                Ok(StrictValue(Value::Bool(value)))
            }

            fn visit_i64<E>(self, value: i64) -> Result<StrictValue, E> {
                Ok(StrictValue(Value::from(value)))
            }

            fn visit_u64<E>(self, value: u64) -> Result<StrictValue, E> {
                Ok(StrictValue(Value::from(value)))
            }

            fn visit_f64<E>(self, value: f64) -> Result<StrictValue, E> {
                Ok(StrictValue(Value::from(value)))
            }

            fn visit_str<E>(self, value: &str) -> Result<StrictValue, E> {
                Ok(StrictValue(Value::String(value.to_owned())))
            }

            fn visit_string<E>(self, value: String) -> Result<StrictValue, E> {
                Ok(StrictValue(Value::String(value)))
            }

            fn visit_unit<E>(self) -> Result<StrictValue, E> {
                Ok(StrictValue(Value::Null))
            }

            fn visit_none<E>(self) -> Result<StrictValue, E> {
                Ok(StrictValue(Value::Null))
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<StrictValue, A::Error> {
                let mut items = Vec::new();
                while let Some(StrictValue(item)) = seq.next_element()? {
                    items.push(item);
                }
                Ok(StrictValue(Value::Array(items)))
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<StrictValue, A::Error> {
                let mut members = serde_json::Map::new();
                while let Some((key, StrictValue(value))) = map.next_entry::<String, _>()? {
                    if members.contains_key(&key) {
                        return Err(serde::de::Error::custom("duplicate member"));
                    }
                    members.insert(key, value);
                }
                Ok(StrictValue(Value::Object(members)))
            }
        }

        deserializer.deserialize_any(Strict)
    }
}

/// The `data:` payload of one SSE event; `None` for an event that carries no data (a comment,
/// a keep-alive, a priming event with empty data).
fn event_payload(event: &str) -> Option<String> {
    let data: Vec<&str> = event
        .lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .map(|data| data.strip_prefix(' ').unwrap_or(data))
        .collect();
    let joined = data.join("\n");
    (!joined.trim().is_empty()).then_some(joined)
}

/// One `tools/call` content block by its MCP variant; anything else is not valid.
fn content_block_valid(block: &Value) -> bool {
    let string = |key: &str| block[key].is_string();
    match block["type"].as_str() {
        Some("text") => string("text"),
        Some("image" | "audio") => string("data") && string("mimeType"),
        Some("resource_link") => string("uri") && string("name"),
        Some("resource") => {
            let resource = &block["resource"];
            resource.is_object()
                && resource["uri"].is_string()
                && (resource["text"].is_string() || resource["blob"].is_string())
        }
        _ => false,
    }
}

/// A probe's answer: a result, "method not found", or anything else (a failed probe).
fn probe_answer(exchange: HttpExchange) -> ProbeStep {
    let answer = String::from_utf8(exchange.body)
        .ok()
        .and_then(|text| jsonrpc_answer(&text, PROBE_ID, false));
    match answer {
        Some(message) if message.get("result").is_some() => ProbeStep::Answered,
        Some(message) if message["error"]["code"].as_i64() == Some(METHOD_NOT_FOUND) => {
            ProbeStep::Unavailable
        }
        _ => ProbeStep::Failed(NotDispatchedReason::ProbeFailed),
    }
}

/// The mutating write a scoped transport prepared: everything but the send.
struct PreparedHttpWrite {
    transport: StreamableHttpTransport,
    scope: CallScope,
    era: Era,
    request: McpRequest,
    #[cfg(feature = "oauth")]
    lease: Option<crate::oauth::Lease>,
}

impl PreparedWrite for PreparedHttpWrite {
    fn send(self: Box<Self>, permit: WritePermit) -> Result<McpCallResponse, McpError> {
        // The permit belongs to exactly one scope: another scope's permit sends nothing.
        if permit.scope_id() != self.scope.id() {
            return Err(McpError::NotDispatched(NotDispatchedReason::PermitMismatch));
        }
        if let Some(reason) = refusal_reason(&self.scope) {
            return Err(McpError::NotDispatched(reason));
        }
        let mut invocation = Invocation {
            mode: Mode::Send,
            #[cfg(feature = "oauth")]
            lease: self.lease.clone(),
            ..Invocation::default()
        };
        let result = self
            .transport
            .call_with_era(&self.request, self.era.clone(), &mut invocation);
        drop(permit);
        classify_send(&self.scope, result)
    }
}

/// The closed classification of the mutating exchange's end state (D-23-9-24, D-23-9-28):
/// a matching JSON-RPC error and an answer are definitive; once the marker is set every
/// other end state is unknown, never narrowed; before it the write was not dispatched.
fn classify_send(
    scope: &CallScope,
    result: Result<McpResponse, McpTransportError>,
) -> Result<McpCallResponse, McpError> {
    match result {
        Ok(response) => Ok(response),
        Err(McpTransportError::ServerError { code, message }) => {
            Err(McpError::ServerError { code, message })
        }
        Err(_) if scope.may_have_sent() => Err(McpError::RemoteOutcomeUnknown(UnknownDetail {
            audit: AuditState::IntentOnly,
        })),
        Err(_) => Err(McpError::NotDispatched(
            refusal_reason(scope).unwrap_or(NotDispatchedReason::ProbeFailed),
        )),
    }
}

/// A parsed answer: lenient for a read, strict (matching id, well-formed envelope) for the
/// mutating exchange.
fn parse_answer(
    invocation: &Invocation,
    exchange: HttpExchange,
    id: i64,
    server: &str,
) -> Result<McpResponse, McpTransportError> {
    if invocation.sealed() {
        parse_definitive(exchange, id, server)
    } else {
        parse_exchange(exchange, id, server)
    }
}

/// The strict answer of the mutating exchange: a JSON-RPC response with the matching id and
/// either an error object (code, message) or an object result. Anything else is not usable.
fn parse_definitive(
    exchange: HttpExchange,
    id: i64,
    server: &str,
) -> Result<McpResponse, McpTransportError> {
    let unusable = || McpTransportError::Transport("answer not usable".into());
    let text = String::from_utf8(exchange.body).map_err(|_| unusable())?;
    let message = jsonrpc_answer(&text, id, true).ok_or_else(unusable)?;
    if let Some(error) = message.get("error") {
        let code = error["code"]
            .as_i64()
            .and_then(|code| i32::try_from(code).ok())
            .ok_or_else(unusable)?;
        let text = error["message"].as_str().ok_or_else(unusable)?;
        return Err(McpTransportError::ServerError {
            code,
            message: text.to_owned(),
        });
    }
    // The tools/call result: `isError` a boolean when present, `content` an array of typed
    // blocks (or, when absent, an object `structuredContent`). Anything else is not usable.
    let result = &message["result"];
    let blocks_ok = match result.get("content") {
        Some(content) => content
            .as_array()
            .is_some_and(|blocks| blocks.iter().all(content_block_valid)),
        None => result["structuredContent"].is_object(),
    };
    if !result.is_object()
        || result.get("isError").is_some_and(|flag| !flag.is_boolean())
        || !blocks_ok
    {
        return Err(unusable());
    }
    super::response_from(&message, server, McpTransportId::StreamableHttp)
}

impl McpTransport for StreamableHttpTransport {
    fn invoke(&self, request: McpRequest) -> Result<McpResponse, McpTransportError> {
        if self.scope().is_some_and(CallScope::mutating) {
            // A mutating call has exactly one way to the wire: `prepare_write`, then
            // `PreparedWrite::send` under the permit. No request is sent here.
            return Err(McpTransportError::Transport(
                "a mutating call needs prepare_write".into(),
            ));
        }
        let mut invocation = Invocation::default();
        let era = self.shared.era().clone();
        self.call_with_era(&request, era, &mut invocation)
    }

    fn id(&self) -> McpTransportId {
        McpTransportId::StreamableHttp
    }

    fn scoped(&self, view: &ScopedIo) -> Option<Arc<dyn McpTransport>> {
        if self.view.is_some() {
            return None;
        }
        #[cfg(feature = "oauth")]
        let oauth = match (&self.shared.oauth, &view.oauth) {
            (Some(base), Some(io)) => {
                // A token must never follow a redirect to another resource.
                if !view.resource.never_follows_redirects() {
                    return None;
                }
                Some(base.with_io(io.clone()))
            }
            // An OAuth server without a scoped OAuth view has no scoped transport.
            (Some(_), None) => return None,
            (None, _) => None,
        };
        Some(Arc::new(Self {
            transport_inner: view.resource.clone(),
            endpoint_url: self.endpoint_url.clone(),
            bearer: self.bearer.clone(),
            shared: Arc::clone(&self.shared),
            view: Some(View {
                scope: view.scope.clone(),
                #[cfg(feature = "oauth")]
                oauth,
            }),
        }))
    }

    /// Everything before the intent row, and no mutating byte (D-23-9-41): the era and token
    /// are known (the probe settles them when they are not), the token lives long enough, and
    /// the request is held for `PreparedWrite::send`.
    fn prepare_scoped_write(
        &self,
        request: McpRequest,
    ) -> Result<Box<dyn PreparedWrite>, McpError> {
        let refused = |reason| McpError::NotDispatched(reason);
        let Some(scope) = self.scope().filter(|scope| scope.mutating()).cloned() else {
            return Err(refused(NotDispatchedReason::ScopeRefused));
        };
        if let Some(reason) = refusal_reason(&scope) {
            return Err(refused(reason));
        }
        let mut invocation = Invocation {
            mode: Mode::Probe,
            ..Invocation::default()
        };
        // The token must outlive the write's wall by a margin; only a KNOWN lifetime counts.
        #[cfg(feature = "oauth")]
        let needed =
            scope.deadline().saturating_duration_since(Instant::now()) + crate::oauth::TOKEN_MARGIN;
        #[cfg(feature = "oauth")]
        if let Some(oauth) = self.oauth() {
            let to_reason = |error| self.probe_reason(&McpTransportError::OAuth(error));
            let acquired = oauth
                .current_scoped(&scope)
                .map_err(|error| refused(to_reason(error)))?;
            let mut lease = acquired.lease;
            if let Some(cached) = lease.as_ref().filter(|lease| oauth.is_short(lease, needed)) {
                if acquired.led {
                    return Err(refused(NotDispatchedReason::TokenLifetimeInsufficient));
                }
                // A cached token too short for this write: one fresh acquisition, or none.
                oauth.discard(cached);
                lease = oauth
                    .current_scoped(&scope)
                    .map_err(|error| refused(to_reason(error)))?
                    .lease;
            }
            invocation.lease = lease;
        }
        let known = self.shared.era().clone();
        #[cfg(feature = "oauth")]
        let token_missing = self.oauth().is_some() && invocation.lease.is_none();
        #[cfg(not(feature = "oauth"))]
        let token_missing = false;
        let era = if matches!(known, Era::Unknown) || token_missing {
            self.probe(&request.server, &mut invocation)
                .map_err(refused)?
        } else {
            known
        };
        #[cfg(feature = "oauth")]
        if let (Some(oauth), Some(lease)) = (self.oauth(), &invocation.lease) {
            if oauth.is_short(lease, needed) {
                return Err(refused(NotDispatchedReason::TokenLifetimeInsufficient));
            }
        }
        Ok(Box::new(PreparedHttpWrite {
            transport: self.duplicate(),
            scope,
            era,
            request,
            #[cfg(feature = "oauth")]
            lease: invocation.lease,
        }))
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
const MAX_SCAN_DEPTH: usize = 128;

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
#[derive(Clone, Copy, PartialEq)]
enum Slot {
    Other,
    Root,
    Id,
    Jsonrpc,
}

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
enum Decoded<'a> {
    Raw(&'a str),
    Owned(zeroize::Zeroizing<String>),
}

impl Decoded<'_> {
    fn as_str(&self) -> &str {
        match self {
            Decoded::Raw(text) => text,
            Decoded::Owned(text) => text,
        }
    }
}

struct Scan<'a> {
    text: &'a str,
    pos: usize,
    expected_id: Option<i64>,
    hit: &'a dyn Fn(&str) -> bool,
}

/// `Some(found)` for one well-formed JSON value spanning `text`; `None` when it is not,
/// so the caller falls back to raw text.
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
fn is_json_integer(number: &str) -> bool {
    let digits = number.strip_prefix('-').unwrap_or(number);
    match digits.as_bytes() {
        [b'0'] => true,
        [b'1'..=b'9', rest @ ..] => rest.iter().all(u8::is_ascii_digit),
        _ => false,
    }
}

fn hex4(chars: &mut std::str::Chars<'_>) -> Option<u32> {
    let mut unit = 0;
    for _ in 0..4 {
        unit = unit * 16 + chars.next()?.to_digit(16)?;
    }
    Some(unit)
}

/// A lone `\u` at the very end of the input decodes to U+FFFD (3 bytes) from 2 bytes; every
/// other escape decodes to no more bytes than it spells.
const DECODE_SLACK: usize = 1;

/// Lenient JSON escape decoding of `raw` appended to `out`: an unpaired surrogate becomes
/// U+FFFD, an unknown escape its character, so no spelling hides content. Needs at most
/// `raw.len() + DECODE_SLACK` bytes of capacity.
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
    let response = jsonrpc_answer(&text, id, false).ok_or_else(|| {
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
        params["_meta"] = modern_meta(oauth);
    }
    json!({"jsonrpc": "2.0", "id": CALL_ID, "method": "tools/call", "params": params})
}

/// The 2026-07-28 per-request `params._meta`; `oauth` declares the client-credentials
/// extension in `clientCapabilities.extensions`.
fn modern_meta(oauth: bool) -> Value {
    let mut capabilities = json!({});
    #[cfg(feature = "oauth")]
    if oauth {
        capabilities["extensions"] = json!({ crate::oauth::EXTENSION_ID: {} });
    }
    #[cfg(not(feature = "oauth"))]
    let _ = oauth;
    json!({
        "io.modelcontextprotocol/protocolVersion": MODERN_PROTOCOL_VERSION,
        "io.modelcontextprotocol/clientCapabilities": capabilities,
        "io.modelcontextprotocol/clientInfo": client_info(),
    })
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

    const OK: &str = r#"{"jsonrpc":"2.0","id":1,"result":{"content":[]}}"#;
    const FAIL: &str = r#"{"jsonrpc":"2.0","id":1,"error":{"code":-1,"message":"no"}}"#;

    #[test]
    fn the_strict_parser_rejects_a_duplicate_member_at_any_depth() {
        for body in [
            r#"{"id":1,"id":2}"#,
            r#"{"a":{"b":[{"c":1,"c":1}]}}"#,
            r#"{"a":1,"\u0061":2}"#,
        ] {
            assert!(strict_json(body).is_none(), "{body}");
            assert!(serde_json::from_str::<Value>(body).is_ok(), "{body}");
        }
        let value = strict_json(r#"{"a":[1,-2,1.5,null,true,"x",{"b":{}}],"c":{"b":1}}"#).unwrap();
        assert_eq!(
            value,
            serde_json::from_str::<Value>(r#"{"a":[1,-2,1.5,null,true,"x",{"b":{}}],"c":{"b":1}}"#)
                .unwrap()
        );
    }

    #[test]
    fn a_strict_event_stream_takes_exactly_one_matching_response() {
        let event = |data: &str| format!("data: {data}\n\n");
        let note = r#"{"jsonrpc":"2.0","method":"notifications/progress","params":{}}"#;
        let other = r#"{"jsonrpc":"2.0","id":9,"result":{}}"#;
        let accepted = format!(
            "{}{}{}{}",
            event(note),
            event(OK),
            event(other),
            ": keep\n\n"
        );
        assert!(jsonrpc_answer(&accepted, 1, true).is_some());
        for (name, stream) in [
            ("two successes", event(OK) + &event(OK)),
            ("success then error", event(OK) + &event(FAIL)),
            ("error then success", event(FAIL) + &event(OK)),
            ("garbage then answer", event("not json") + &event(OK)),
        ] {
            assert!(jsonrpc_answer(&stream, 1, true).is_none(), "{name}");
        }
        // A read stays lenient: the first matching answer wins, garbage is skipped.
        assert!(
            jsonrpc_answer(&(event("not json") + &event(OK) + &event(FAIL)), 1, false).is_some()
        );
    }

    #[test]
    fn a_content_block_is_valid_only_as_an_mcp_variant() {
        for block in [
            json!({"type":"text","text":"x"}),
            json!({"type":"image","data":"AA","mimeType":"image/png"}),
            json!({"type":"audio","data":"AA","mimeType":"audio/wav"}),
            json!({"type":"resource_link","uri":"file:///a","name":"a"}),
            json!({"type":"resource","resource":{"uri":"file:///a","text":"t"}}),
            json!({"type":"resource","resource":{"uri":"file:///a","blob":"AA"}}),
        ] {
            assert!(content_block_valid(&block), "{block}");
        }
        for block in [
            json!({"type":"text"}),
            json!({"type":"image","data":"AA"}),
            json!({"type":"audio","mimeType":"audio/wav"}),
            json!({"type":"resource_link","uri":"file:///a"}),
            json!({"type":"resource","resource":{"uri":"file:///a"}}),
            json!({"type":"resource","resource":"x"}),
            json!({"type":"video"}),
            json!(1),
        ] {
            assert!(!content_block_valid(&block), "{block}");
        }
    }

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
