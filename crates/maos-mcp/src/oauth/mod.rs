//! Story 23-1 — MCP authorization 2026-07-28, client-credentials extension
//! (`io.modelcontextprotocol/oauth-client-credentials`): FR67, NFR-Sec-20.
//!
//! An operator registers MAOS once as an OAuth client at the authorization server that
//! protects an MCP server and pins that issuer. When the server answers 401, the client
//! discovers the server's protected-resource metadata, checks that it names the pinned
//! issuer, reads the issuer's metadata, obtains an access token for exactly that server
//! (RFC 8707 `resource`) with the client-credentials grant, and the transport retries once.
//!
//! Rules this module keeps:
//! - **Per server.** One [`OAuthClient`] per MCP server: its own token cell, discovery cache
//!   and client secret. Nothing is shared between servers, so a token is sent to the one
//!   endpoint it was issued for (NFR-Sec-20).
//! - **Every fetch goes through the injected port**, which the composition root builds as
//!   `PolicedIo` over a timed, bindable HTTP adapter with a per-server outbound policy
//!   (SSRF, D-23-1-04 A). No redirect is followed.
//! - **Single flight.** One discovery-and-token fetch per server at a time; other callers of
//!   that server wait at most [`OAuthClient::new`]'s `wait`; callers of other servers never wait.
//!   No lock is held across I/O.
//! - **Typed, non-echoing errors.** [`OAuthError`]'s `Display` is a code and nothing else: no
//!   URL, query, userinfo, header, body, token or secret reaches an error (D-23-1-21 A).
//! - **Tokens are opaque.** App-owned credential buffers are zeroizing; generic HTTP,
//!   JSON reader and TLS internals are outside that memory guarantee.
//!
//! Limits: per-request timeouts and the 64 KiB response cap belong to the injected port;
//! at most 2 PRM + 3 metadata + 1 token request per acquisition; challenge header ≤ 4 KiB;
//! token ≤ 16 KiB, visible ASCII; PRM `authorization_servers` ≤ 16, `scopes_supported` ≤ 64;
//! one 401 retry per invocation; renewal margin `min(60 s, expires_in / 10)`.

mod challenge;
mod metadata;

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine as _;
use maos_domain::outbound::OutboundRefusal;
use maos_domain::ports::io_subsystem::{IoError, IoSubsystemPort};
use zeroize::Zeroizing;

pub use challenge::{
    bearer_challenge, parse_challenges, BearerChallenge, Challenge, ChallengeRefused,
    MAX_CHALLENGE_BYTES,
};
pub use metadata::{
    as_metadata_urls, canonical_resource, checked_url, is_loopback_http_literal, prm_urls,
    AuthorizationServerMetadata, ProtectedResourceMetadata, TokenGrant, MAX_AUTHORIZATION_SERVERS,
    MAX_SCOPES, MAX_TOKEN_BYTES,
};

/// The extension identifier a client declares in `clientCapabilities.extensions` (D-23-1-20 A).
pub const EXTENSION_ID: &str = "io.modelcontextprotocol/oauth-client-credentials";
/// The header a 401 or 403 carries its challenge in.
pub const CHALLENGE_HEADER: &str = "WWW-Authenticate";
/// Default bound on how long a caller waits for another caller's token fetch.
pub const DEFAULT_WAIT: Duration = Duration::from_secs(10);
/// Renewal margin cap: a token is renewed `min(this, expires_in / 10)` before it expires.
const MAX_RENEW_MARGIN_SECS: u64 = 60;

/// Why OAuth did not produce an authorized call. `Display` is the stable code only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OAuthError {
    /// A URL the policy refused, or one with userinfo or a fragment.
    UrlRefused,
    /// A 3xx answer: never followed.
    RedirectRefused,
    /// A metadata endpoint answered with a status that is no document.
    DiscoveryFailed,
    /// A document or token response that breaks its shape or a bound.
    ResponseMalformed,
    /// The protected-resource metadata does not list the pinned issuer.
    IssuerNotAdvertised,
    /// The protected-resource metadata names another resource.
    ResourceMismatch,
    /// The authorization-server metadata names another issuer.
    IssuerMismatch,
    /// `client_secret_basic` is not offered by the token endpoint.
    AuthMethodUnsupported,
    /// The authorization server could not be reached in time, or another caller's fetch did
    /// not finish within the wait bound.
    TokenUnavailable,
    /// The token endpoint refused the client.
    TokenRefused,
    /// The MCP server rejected a token this client obtained for it.
    TokenRejected,
    /// The MCP server answered 403 `insufficient_scope`.
    InsufficientScope,
    /// The configuration cannot be used (a URL or credential that is not valid).
    ConfigInvalid,
    /// A resource response reflected an access token and cannot be delivered.
    CredentialReflected,
}

impl OAuthError {
    /// The stable code; the whole of the error's text.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::UrlRefused => "oauth_url_refused",
            Self::RedirectRefused => "oauth_redirect_refused",
            Self::DiscoveryFailed => "oauth_discovery_failed",
            Self::ResponseMalformed => "oauth_response_malformed",
            Self::IssuerNotAdvertised => "oauth_issuer_not_advertised",
            Self::ResourceMismatch => "oauth_resource_mismatch",
            Self::IssuerMismatch => "oauth_issuer_mismatch",
            Self::AuthMethodUnsupported => "oauth_auth_method_unsupported",
            Self::TokenUnavailable => "oauth_token_unavailable",
            Self::TokenRefused => "oauth_token_refused",
            Self::TokenRejected => "oauth_token_rejected",
            Self::InsufficientScope => "oauth_insufficient_scope",
            Self::ConfigInvalid => "oauth_config_invalid",
            Self::CredentialReflected => "oauth_credential_reflected",
        }
    }
}

impl fmt::Display for OAuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for OAuthError {}

/// A monotonic clock, injected so tests move time without sleeping.
pub trait Clock: Send + Sync {
    /// Time since an arbitrary fixed origin; never goes backwards.
    fn now(&self) -> Duration;
}

/// The production clock.
#[derive(Debug)]
pub struct MonotonicClock {
    origin: Instant,
}

impl MonotonicClock {
    #[must_use]
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for MonotonicClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for MonotonicClock {
    fn now(&self) -> Duration {
        self.origin.elapsed()
    }
}

/// One acquired access token. Freshness belongs to the generation, not to whichever caller
/// or invocation holds it: a generation is fresh from the moment it is minted until a
/// response shows the server accepted it. Rejection of a fresh generation means discovery
/// itself is suspect.
struct Generation {
    id: u64,
    value: Zeroizing<String>,
    accepted: AtomicBool,
}

/// An access token on loan to one request. Not `Debug`; zeroized after its last owner drops.
#[derive(Clone)]
pub struct Lease {
    generation: Arc<Generation>,
}

impl Lease {
    /// The `Authorization` header value.
    #[must_use]
    pub fn authorization(&self) -> Zeroizing<String> {
        let value = &self.generation.value;
        let mut header = Zeroizing::new(String::with_capacity("Bearer ".len() + value.len()));
        header.push_str("Bearer ");
        header.push_str(value);
        header
    }

    pub(crate) fn reflected_in(&self, text: &str) -> bool {
        text.contains(self.generation.value.as_str())
    }

    pub(crate) fn same_generation(&self, other: &Lease) -> bool {
        self.generation.id == other.generation.id
    }

    /// The server answered this generation with something other than a 401: later rejection
    /// is ordinary revocation or expiry, not stale discovery.
    pub(crate) fn mark_accepted(&self) {
        self.generation.accepted.store(true, Ordering::Release);
    }

    fn fresh(&self) -> bool {
        !self.generation.accepted.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(crate) fn fixture(id: u64, value: &str) -> Lease {
        Lease {
            generation: Arc::new(Generation {
                id,
                value: Zeroizing::new(value.into()),
                accepted: AtomicBool::new(false),
            }),
        }
    }
}

struct Token {
    generation: Arc<Generation>,
    /// Renewal instant on the injected clock; `None` = used until the server says 401.
    renew_at: Option<Duration>,
}

impl Token {
    fn usable(&self, now: Duration) -> bool {
        self.renew_at.is_none_or(|renew_at| now < renew_at)
    }

    fn lease(&self) -> Lease {
        Lease {
            generation: Arc::clone(&self.generation),
        }
    }
}

struct Discovery {
    token_endpoint: String,
    scope: Option<String>,
}

#[derive(Default)]
struct Cell {
    token: Option<Token>,
    discovery: Option<Discovery>,
    flight: Option<Arc<Flight>>,
    next_token_id: u64,
}

#[derive(Default)]
struct Flight {
    outcome: Mutex<Option<Result<u64, OAuthError>>>,
    ready: Condvar,
}

impl Flight {
    fn finish(&self, outcome: Result<u64, OAuthError>) {
        *self.outcome.lock().unwrap_or_else(PoisonError::into_inner) = Some(outcome);
        self.ready.notify_all();
    }

    fn wait(&self, deadline: Instant) -> Result<u64, OAuthError> {
        let mut outcome = self.outcome.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(OAuthError::TokenUnavailable);
            }
            if let Some(result) = *outcome {
                return result;
            }
            outcome = self
                .ready
                .wait_timeout(outcome, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

/// The configured side of one server's OAuth: what the operator typed.
pub struct OAuthConfig {
    server_uri: String,
    issuer: String,
    client_id: String,
    client_secret: Zeroizing<String>,
}

impl OAuthConfig {
    #[must_use]
    pub fn new(
        server_uri: String,
        issuer: String,
        client_id: String,
        client_secret: String,
    ) -> Self {
        Self {
            server_uri,
            issuer,
            client_id,
            client_secret: Zeroizing::new(client_secret),
        }
    }
}

/// One MCP server's OAuth client: configuration, discovery cache and token cell.
/// Deliberately not `Debug`: it holds the client secret and the token.
pub struct OAuthClient {
    io: Arc<dyn IoSubsystemPort>,
    clock: Arc<dyn Clock>,
    resource: String,
    issuer: String,
    client_id: String,
    client_secret: Zeroizing<String>,
    wait: Duration,
    cell: Mutex<Cell>,
}

/// What a metadata GET came to.
enum Fetched {
    Document(Vec<u8>),
    NotFound,
}

impl OAuthClient {
    /// `io` must be the policed, timed port (every request of this client goes through it);
    /// `wait` bounds how long a caller waits for another caller's fetch.
    ///
    /// # Errors
    /// [`OAuthError::ConfigInvalid`] for malformed URLs, an insecure resource/issuer pair
    /// outside the literal-loopback exception, or invalid client credentials.
    pub fn new(
        config: OAuthConfig,
        io: Arc<dyn IoSubsystemPort>,
        clock: Arc<dyn Clock>,
        wait: Duration,
    ) -> Result<Self, OAuthError> {
        let resource = canonical_resource(&config.server_uri)?;
        let issuer_url = checked_url(&config.issuer).map_err(|_| OAuthError::ConfigInvalid)?;
        let secure_pair = (resource.starts_with("https://") && issuer_url.scheme() == "https")
            || (is_loopback_http_literal(&config.server_uri)
                && is_loopback_http_literal(&config.issuer));
        if !secure_pair
            || issuer_url.query().is_some()
            || !valid_client_credential(&config.client_id)
            || !valid_client_credential(&config.client_secret)
        {
            return Err(OAuthError::ConfigInvalid);
        }
        Ok(Self {
            io,
            clock,
            resource,
            issuer: config.issuer,
            client_id: config.client_id,
            client_secret: config.client_secret,
            wait,
            cell: Mutex::new(Cell::default()),
        })
    }

    /// The canonical URI of the server this client serves: the `resource` of its token requests.
    #[must_use]
    pub fn resource(&self) -> &str {
        &self.resource
    }

    fn cell(&self) -> MutexGuard<'_, Cell> {
        self.cell.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The token to send with the next request. `None` before the first 401 (the server is
    /// asked without a token, as the specification orders); a token past its renewal point,
    /// or none after discovery is known, is fetched first.
    ///
    /// # Errors
    /// The [`OAuthError`] of a failed fetch.
    pub fn current(&self) -> Result<Option<Lease>, OAuthError> {
        self.acquire(None, None, false)
    }

    /// A 401: invalidate only the rejected generation and fetch a token to retry with.
    /// If this invocation had just obtained the rejected token, rediscover as well.
    ///
    /// # Errors
    /// The [`OAuthError`] of a failed fetch.
    pub fn after_unauthorized(
        &self,
        used: Option<&Lease>,
        challenge: Option<&BearerChallenge>,
    ) -> Result<Lease, OAuthError> {
        self.acquire(challenge, used, true)?
            .ok_or(OAuthError::TokenUnavailable)
    }

    /// The invocation's retry budget is exhausted. Invalidate this generation only; its
    /// discovery goes with it only while the generation is still fresh, as in `acquire`.
    pub fn reject(&self, used: Option<&Lease>) {
        self.cell().invalidate(used, used.is_some_and(Lease::fresh));
    }

    /// A usable cached token, the outcome of the joined flight, or a new acquisition.
    fn acquire(
        &self,
        challenge: Option<&BearerChallenge>,
        used: Option<&Lease>,
        unauthorized: bool,
    ) -> Result<Option<Lease>, OAuthError> {
        let start = Instant::now();
        let mut cell = self.cell();
        cell.invalidate(used, used.is_some_and(Lease::fresh));
        let now = self.clock.now();
        if let Some(token) = cell.token.as_ref().filter(|token| token.usable(now)) {
            return Ok(Some(token.lease()));
        }
        if let Some(flight) = cell.flight.clone() {
            drop(cell);
            let deadline = start
                .checked_add(self.wait)
                .ok_or(OAuthError::TokenUnavailable)?;
            let id = flight.wait(deadline)?;
            let cell = self.cell();
            if Instant::now() >= deadline {
                return Err(OAuthError::TokenUnavailable);
            }
            return cell
                .token
                .as_ref()
                .filter(|token| token.generation.id == id && token.usable(self.clock.now()))
                .map(|token| Some(token.lease()))
                .ok_or(OAuthError::TokenUnavailable);
        }
        if !unauthorized && cell.discovery.is_none() {
            return Ok(None);
        }
        let flight = Arc::new(Flight::default());
        cell.flight = Some(Arc::clone(&flight));
        // This flight owns the discovery generation being renewed. A delayed 401
        // for the previous token can no longer evict state owned by this flight.
        cell.token = None;
        let cached = cell.discovery.take();
        drop(cell);
        let mut guard = FlightGuard {
            client: self,
            flight: &flight,
            armed: true,
        };
        let outcome = self.fetch(cached, challenge);
        let mut cell = self.cell();
        let result = match outcome {
            Ok((discovery, grant, renew_at)) => {
                cell.discovery = Some(discovery);
                if renew_at.is_some_and(|deadline| deadline <= self.clock.now()) {
                    Err(OAuthError::ResponseMalformed)
                } else {
                    cell.next_token_id += 1;
                    let token = Token {
                        generation: Arc::new(Generation {
                            id: cell.next_token_id,
                            value: grant.access_token,
                            accepted: AtomicBool::new(false),
                        }),
                        renew_at,
                    };
                    let lease = token.lease();
                    cell.token = Some(token);
                    Ok(lease)
                }
            }
            Err((discovery, error)) => {
                cell.discovery = discovery;
                Err(error)
            }
        };
        flight.finish(
            result
                .as_ref()
                .map(|lease| lease.generation.id)
                .map_err(|error| *error),
        );
        cell.flight = None;
        guard.armed = false;
        result.map(Some)
    }

    /// Discovery (when nothing is cached), then the token request. Runs without any lock.
    #[allow(clippy::type_complexity)]
    fn fetch(
        &self,
        cached: Option<Discovery>,
        challenge: Option<&BearerChallenge>,
    ) -> Result<(Discovery, TokenGrant, Option<Duration>), (Option<Discovery>, OAuthError)> {
        let discovery = match cached {
            Some(discovery) => discovery,
            None => self.discover(challenge).map_err(|error| (None, error))?,
        };
        match self.request_token(&discovery) {
            Ok((grant, renew_at)) => Ok((discovery, grant, renew_at)),
            Err(error) => Err((Some(discovery), error)),
        }
    }

    /// Protected-resource metadata, then authorization-server metadata (D-23-1-11 A: the PRM
    /// is required and must name the pinned issuer).
    fn discover(&self, challenge: Option<&BearerChallenge>) -> Result<Discovery, OAuthError> {
        let (prm_candidates, from_challenge) =
            match challenge.and_then(|challenge| challenge.resource_metadata.as_deref()) {
                Some(url) => {
                    checked_url(url)?;
                    (vec![url.to_owned()], true)
                }
                None => (prm_urls(&self.resource)?, false),
            };
        let prm = ProtectedResourceMetadata::parse(
            &self.first_document(&prm_candidates, from_challenge)?,
        )?;
        let advertised = prm.validate(&self.resource, &self.issuer)?;
        let scope = match challenge.and_then(|challenge| challenge.scope.as_deref()) {
            Some(scope) => Some(metadata::checked_scope(scope)?.to_owned()),
            None => advertised
                .map(|scopes| metadata::checked_scope(&scopes).map(str::to_owned))
                .transpose()?,
        };
        let candidates = as_metadata_urls(&self.issuer)?;
        let meta = AuthorizationServerMetadata::parse(&self.first_document(&candidates, false)?)?;
        Ok(Discovery {
            token_endpoint: meta.validate(&self.issuer)?,
            scope,
        })
    }

    /// The first candidate that answers with a document. A 404 moves on to the next candidate
    /// when `fallback` is allowed; any other failure ends the search.
    fn first_document(&self, candidates: &[String], single: bool) -> Result<Vec<u8>, OAuthError> {
        for candidate in candidates {
            match self.get(candidate)? {
                Fetched::Document(body) => return Ok(body),
                Fetched::NotFound if !single => {}
                Fetched::NotFound => return Err(OAuthError::DiscoveryFailed),
            }
        }
        Err(OAuthError::DiscoveryFailed)
    }

    fn get(&self, url: &str) -> Result<Fetched, OAuthError> {
        match self.io.http_get(url) {
            Ok(body) => Ok(Fetched::Document(body)),
            Err(error) => match status_of(&error) {
                Some(404) => Ok(Fetched::NotFound),
                Some(300..=399) => Err(OAuthError::RedirectRefused),
                Some(_) => Err(OAuthError::DiscoveryFailed),
                None => Err(coarse(&error)),
            },
        }
    }

    /// The client-credentials request (`client_secret_basic`, RFC 6749 §2.3.1, §4.4).
    fn request_token(
        &self,
        discovery: &Discovery,
    ) -> Result<(TokenGrant, Option<Duration>), OAuthError> {
        let mut form = url::form_urlencoded::Serializer::new(String::new());
        form.append_pair("grant_type", "client_credentials")
            .append_pair("resource", &self.resource);
        if let Some(scope) = &discovery.scope {
            form.append_pair("scope", scope);
        }
        let body = form.finish();
        let form_encoded_credentials = || {
            url::form_urlencoded::byte_serialize(self.client_id.as_bytes())
                .chain(std::iter::once(":"))
                .chain(url::form_urlencoded::byte_serialize(
                    self.client_secret.as_bytes(),
                ))
        };
        let mut credentials = Zeroizing::new(String::with_capacity(
            form_encoded_credentials().map(str::len).sum(),
        ));
        credentials.extend(form_encoded_credentials());
        let mut authorization = Zeroizing::new(String::with_capacity(
            6 + base64::encoded_len(credentials.len(), true).expect("allocated credential length"),
        ));
        authorization.push_str("Basic ");
        base64::engine::general_purpose::STANDARD
            .encode_string(credentials.as_bytes(), &mut authorization);
        let exchange = self
            .io
            .http_post_exchange(
                &discovery.token_endpoint,
                body.as_bytes(),
                &[
                    ("Content-Type", "application/x-www-form-urlencoded"),
                    ("Accept", "application/json"),
                    ("Authorization", authorization.as_str()),
                ],
                "",
            )
            .map_err(|error| coarse(&error))?;
        let received = self.clock.now();
        let body = Zeroizing::new(exchange.body);
        match exchange.status {
            200..=299 => {
                let grant = TokenGrant::parse(&body)?;
                let renew_at = renewal_deadline(received, grant.expires_in)?;
                Ok((grant, renew_at))
            }
            300..=399 => Err(OAuthError::RedirectRefused),
            500..=599 => Err(OAuthError::TokenUnavailable),
            _ => Err(OAuthError::TokenRefused),
        }
    }
}

impl Cell {
    fn invalidate(&mut self, used: Option<&Lease>, discovery: bool) {
        if self
            .token
            .as_ref()
            .zip(used)
            .is_some_and(|(token, used)| token.generation.id == used.generation.id)
        {
            self.token = None;
            if discovery {
                self.discovery = None;
            }
        }
    }
}

/// Releases the flight and wakes its own waiters if the leader unwinds.
struct FlightGuard<'a> {
    client: &'a OAuthClient,
    flight: &'a Flight,
    armed: bool,
}

impl Drop for FlightGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            let mut cell = self.client.cell();
            self.flight.finish(Err(OAuthError::TokenUnavailable));
            cell.flight = None;
        }
    }
}

fn valid_client_credential(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| (b' '..=b'~').contains(&byte))
}

fn renewal_deadline(
    received: Duration,
    lifetime: Option<u64>,
) -> Result<Option<Duration>, OAuthError> {
    lifetime
        .map(|seconds| {
            let renewal = renewal_after(seconds);
            if renewal.is_zero() || received.checked_add(Duration::from_secs(seconds)).is_none() {
                return Err(OAuthError::ResponseMalformed);
            }
            received
                .checked_add(renewal)
                .ok_or(OAuthError::ResponseMalformed)
        })
        .transpose()
}

/// `expires_in − min(60 s, expires_in / 10)`.
fn renewal_after(expires_in: u64) -> Duration {
    let margin = MAX_RENEW_MARGIN_SECS.min(expires_in / 10);
    Duration::from_secs(expires_in - margin)
}

/// The HTTP status carried by an adapter's `status N` transport error, if it is one.
fn status_of(error: &IoError) -> Option<u16> {
    match error {
        IoError::Transport(text) => text.strip_prefix("status ")?.trim().parse().ok(),
        _ => None,
    }
}

/// An adapter error as a coarse code: its text (which may carry a URL) is dropped.
fn coarse(error: &IoError) -> OAuthError {
    match error {
        IoError::InvalidUrl(code) if code == OutboundRefusal::Unresolved.code() => {
            OAuthError::TokenUnavailable
        }
        IoError::InvalidUrl(_) => OAuthError::UrlRefused,
        IoError::Decode(_) => OAuthError::ResponseMalformed,
        IoError::Timeout => OAuthError::TokenUnavailable,
        IoError::Transport(text) if text == OutboundRefusal::Redirect.code() => {
            OAuthError::RedirectRefused
        }
        IoError::Transport(_) => match status_of(error) {
            Some(300..=399) => OAuthError::RedirectRefused,
            _ => OAuthError::TokenUnavailable,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_is_its_code_and_nothing_else() {
        for error in [
            OAuthError::UrlRefused,
            OAuthError::TokenRejected,
            OAuthError::InsufficientScope,
            OAuthError::ConfigInvalid,
        ] {
            assert_eq!(error.to_string(), error.code());
            assert!(error.code().starts_with("oauth_"));
        }
    }

    #[test]
    fn renewal_comes_a_margin_before_expiry() {
        assert_eq!(renewal_after(3600), Duration::from_secs(3540));
        assert_eq!(renewal_after(300), Duration::from_secs(270));
        assert_eq!(renewal_after(20), Duration::from_secs(18));
        assert_eq!(renewal_after(0), Duration::ZERO);
    }

    #[test]
    fn lifetime_arithmetic_rejects_unusable_grants() {
        let received = Duration::from_secs(120);
        assert_eq!(
            renewal_deadline(received, Some(0)),
            Err(OAuthError::ResponseMalformed)
        );
        assert_eq!(
            renewal_deadline(received, Some(u64::MAX)),
            Err(OAuthError::ResponseMalformed)
        );
        assert_eq!(
            renewal_deadline(received, Some(20)),
            Ok(Some(Duration::from_secs(138)))
        );
    }

    #[test]
    fn a_waiter_observes_its_joined_flight_and_honors_its_deadline() {
        let first = Arc::new(Flight::default());
        let mut cell = Cell {
            flight: Some(Arc::clone(&first)),
            ..Cell::default()
        };
        let joined = cell.flight.clone().unwrap();
        first.finish(Err(OAuthError::TokenRefused));
        let second = Arc::new(Flight::default());
        cell.flight = Some(Arc::clone(&second));
        second.finish(Ok(2));
        let deadline = Instant::now() + Duration::from_secs(30);
        assert_eq!(joined.wait(deadline), Err(OAuthError::TokenRefused));
        assert_eq!(cell.flight.unwrap().wait(deadline), Ok(2));
        assert_eq!(
            second.wait(Instant::now()),
            Err(OAuthError::TokenUnavailable)
        );
    }

    fn generation(id: u64, value: &str) -> Arc<Generation> {
        Arc::new(Generation {
            id,
            value: Zeroizing::new(value.into()),
            accepted: AtomicBool::new(false),
        })
    }

    fn token(id: u64, value: &str) -> Token {
        Token {
            generation: generation(id, value),
            renew_at: None,
        }
    }

    #[test]
    fn a_stale_rejection_cannot_evict_new_discovery() {
        let stale = token(1, "old").lease();
        let mut cell = Cell {
            token: Some(token(2, "new")),
            discovery: Some(Discovery {
                token_endpoint: "https://as.test/token".into(),
                scope: None,
            }),
            ..Cell::default()
        };
        cell.invalidate(Some(&stale), true);
        assert_eq!(
            cell.token.as_ref().map(|token| token.generation.id),
            Some(2)
        );
        assert!(cell.discovery.is_some());
        let current = cell.token.as_ref().unwrap().lease();
        cell.invalidate(Some(&current), true);
        assert!(cell.token.is_none());
        assert!(cell.discovery.is_none());
    }

    #[test]
    fn freshness_follows_the_generation_not_the_holder() {
        let minted = token(3, "benign-fixture");
        // Two holders of one generation, obtained by different paths, agree on freshness.
        let (first, second) = (minted.lease(), minted.lease());
        assert!(first.fresh() && second.fresh());
        assert!(first.same_generation(&second));
        // Acceptance by any holder ends the freshness of the generation for all holders.
        first.mark_accepted();
        assert!(!first.fresh() && !second.fresh());
        // A newer generation is fresh whatever happened to the older one.
        let newer = token(4, "benign-fixture-2").lease();
        assert!(newer.fresh());
        assert!(!newer.same_generation(&first));
    }

    #[test]
    fn adapter_errors_become_coarse_codes_without_their_text() {
        let url = "https://u:hunter2@169.254.169.254/x?token=SECRET";
        assert_eq!(
            coarse(&IoError::Transport(format!("ureq GET {url}: boom"))),
            OAuthError::TokenUnavailable
        );
        assert_eq!(
            coarse(&IoError::InvalidUrl("outbound_link_local_refused".into())),
            OAuthError::UrlRefused
        );
        assert_eq!(
            coarse(&IoError::Decode(format!("body of {url}"))),
            OAuthError::ResponseMalformed
        );
        assert_eq!(
            coarse(&IoError::Transport("outbound_redirect_refused".into())),
            OAuthError::RedirectRefused
        );
        assert_eq!(
            status_of(&IoError::Transport("status 404".into())),
            Some(404)
        );
        assert_eq!(status_of(&IoError::Transport("status x".into())), None);
    }
}
