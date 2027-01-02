//! HTTP/1.1 over rustls, credential first.
//!
//! Order for `POST /a2a/<alias>`: authenticate (no body read, no JSON-RPC
//! parse) → per-peer rate → per-peer in-flight → content type and length →
//! bounded body read → [`Dispatcher::handle`] (which owns the alias decision). A presented
//! client certificate is authoritative: it is authenticated alone and an
//! unadmitted one is refused with 401, never retried as a bearer. Plain HTTP
//! to the TLS port fails the handshake and the connection is closed (a
//! transport refusal, counted in [`Counters::tls_handshake_failed`]).
//!
//! Cards are public: `GET /.well-known/agent-card.json` (only when exactly
//! one card exists) and `GET /a2a/<alias>/.well-known/agent-card.json`, with
//! `Cache-Control: max-age` and an `ETag`, rate limited Host-wide.

use std::collections::HashMap;
use std::convert::Infallible;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::Incoming;
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use ring::digest;
use rustls::client::danger::HandshakeSignatureValid;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{DigitallySignedStruct, DistinguishedName, ServerConfig, SignatureScheme};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, Semaphore};
use tokio_rustls::TlsAcceptor;

use crate::card::{valid_alias, CardSet, ServedCard, WELL_KNOWN_PATH};
use crate::dispatch::{error_body, CallContext, Dispatcher};
use crate::error::A2aError;
use crate::wire::VERSION_HEADER;

/// The header of the operator door's credential, which no outside face accepts.
const DOOR_ASSERTION_HEADER: &str = "x-maos-operator-assertion";

/// A2A 1.0 names the extensions a request activates in this header (`specification.md` 3.2.6).
const EXTENSIONS_HEADER: &str = "a2a-extensions";

// ------------------------------------------------------------------ clock

/// Injected time source (rate limiting never reads the wall clock directly).
pub trait Clock: Send + Sync {
    fn now_ms(&self) -> u64;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
    }
}

// --------------------------------------------------------- authentication

/// Why authentication failed. Internal and typed for tests and counters;
/// the wire only ever sees the same fixed 401.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthFailure {
    /// No credential presented.
    Missing,
    /// A credential that is not even well-formed.
    Malformed,
    /// A well-formed credential that is not admitted (bad signature, issuer,
    /// audience, time window, unknown `kid` or unadmitted fingerprint).
    Rejected,
    /// A valid credential whose identity is not in the operator's peer table.
    NotAdmitted,
}

/// Maps a credential to the operator's peer name.
///
/// `alias` is the routed interface alias (from the URL path only, before any
/// JSON-RPC is parsed), so a bearer is verified against that interface's own
/// audience. The server calls it exactly one of two ways: `(Some(bearer), None)` when
/// no client certificate was presented, or `(None, Some(cert_der))` when one
/// was. The latter never carries a bearer, so a certificate that is not
/// admitted cannot fall back to a token.
#[async_trait]
pub trait Authenticator: Send + Sync {
    async fn authenticate(
        &self,
        alias: &str,
        bearer: Option<&str>,
        client_cert_der: Option<&[u8]>,
    ) -> Result<String, AuthFailure>;
}

/// SHA-256 of a DER certificate: the pinned fingerprint.
pub fn cert_fingerprint(der: &[u8]) -> [u8; 32] {
    let d = digest::digest(&digest::SHA256, der);
    let mut out = [0u8; 32];
    out.copy_from_slice(d.as_ref());
    out
}

/// Lowercase hex of [`cert_fingerprint`].
pub fn cert_fingerprint_hex(der: &[u8]) -> String {
    cert_fingerprint(der)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

// ------------------------------------------------------------------- TLS

/// Optional client authentication: a certificate is requested but not
/// required, and when presented the handshake **proves possession of its
/// private key** with rustls's signature verification. Chain building is
/// intentionally absent: trust is the operator's pinned fingerprint, checked
/// by the [`Authenticator`] at the HTTP layer, which is why an unadmitted
/// certificate yields 401 rather than a handshake alert.
struct PossessionVerifier {
    algs: rustls::crypto::WebPkiSupportedAlgorithms,
}

impl std::fmt::Debug for PossessionVerifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PossessionVerifier")
    }
}

impl ClientCertVerifier for PossessionVerifier {
    fn offer_client_auth(&self) -> bool {
        true
    }

    fn client_auth_mandatory(&self) -> bool {
        false
    }

    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

/// TLS 1.2/1.3 over the `ring` provider, ALPN `http/1.1`, optional client
/// certificates (see [`PossessionVerifier`]).
pub fn tls_server_config(
    cert_chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
) -> Result<Arc<ServerConfig>, rustls::Error> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = Arc::new(PossessionVerifier {
        algs: provider.signature_verification_algorithms,
    });
    let mut cfg = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])?
        .with_client_cert_verifier(verifier)
        .with_single_cert(cert_chain, key)?;
    cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(cfg))
}

// ------------------------------------------------------- limits, counters

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerLimits {
    pub max_connections: usize,
    pub per_peer_inflight: u32,
    /// Sustained requests per second per authenticated peer.
    pub peer_rate_per_sec: u32,
    pub peer_burst: u32,
    /// Unauthenticated card GETs per second, Host-wide.
    pub card_rate_per_sec: u32,
    pub card_burst: u32,
    /// Request line and headers (hyper buffer; over-size is answered 431 by hyper).
    pub max_header_bytes: usize,
    pub max_body_bytes: usize,
    pub handshake_timeout: Duration,
    /// Header read (also bounds keep-alive idle) and body read deadline.
    pub request_read_timeout: Duration,
    pub card_max_age_secs: u32,
}

impl Default for ServerLimits {
    fn default() -> Self {
        Self {
            max_connections: 64,
            per_peer_inflight: 4,
            peer_rate_per_sec: 10,
            peer_burst: 20,
            card_rate_per_sec: 20,
            card_burst: 20,
            max_header_bytes: 16 * 1024,
            max_body_bytes: 64 * 1024,
            handshake_timeout: Duration::from_secs(5),
            request_read_timeout: Duration::from_secs(10),
            card_max_age_secs: 300,
        }
    }
}

/// Every refusal is counted; unauthenticated refusals write nothing else.
#[derive(Debug, Default)]
pub struct Counters {
    pub connections_refused: AtomicU64,
    pub tls_handshake_failed: AtomicU64,
    pub tls_handshake_timeout: AtomicU64,
    /// Requests that carried the operator door's credential header, refused unread.
    pub door_credential_refused: AtomicU64,
    /// Requests that presented no credential.
    pub auth_missing: AtomicU64,
    /// Credentials (certificate or bearer) that were not even well-formed.
    pub auth_malformed: AtomicU64,
    /// Well-formed credentials that were not admitted (any kind).
    pub auth_rejected: AtomicU64,
    /// Client certificates that were malformed or not admitted.
    pub auth_cert_refused: AtomicU64,
    /// Bearer tokens that were malformed or not admitted.
    pub auth_bearer_refused: AtomicU64,
    /// Valid credentials whose identity is not an admitted peer.
    pub auth_not_admitted: AtomicU64,
    /// Authenticated requests refused by the per-peer rate limit.
    pub rate_limited: AtomicU64,
    pub inflight_refused: AtomicU64,
    pub card_rate_limited: AtomicU64,
    pub body_too_large: AtomicU64,
    pub read_timeout: AtomicU64,
    pub bad_request: AtomicU64,
    pub rpc_requests: AtomicU64,
    pub cards_served: AtomicU64,
}

impl Counters {
    pub fn get(counter: &AtomicU64) -> u64 {
        counter.load(Ordering::Relaxed)
    }

    fn bump(counter: &AtomicU64) {
        counter.fetch_add(1, Ordering::Relaxed);
    }
}

/// Token bucket per key on an injected clock. Milli-token arithmetic:
/// `rate` tokens per second refills `rate` milli-tokens per millisecond.
struct Buckets {
    rate: u64,
    burst_milli: u64,
    max_keys: usize,
    map: Mutex<HashMap<String, (u64, u64)>>,
}

impl Buckets {
    fn new(rate: u32, burst: u32, max_keys: usize) -> Self {
        Self {
            rate: u64::from(rate),
            burst_milli: u64::from(burst.max(1)) * 1000,
            max_keys,
            map: Mutex::new(HashMap::new()),
        }
    }

    fn take(&self, key: &str, now_ms: u64) -> bool {
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        let full = map.len() >= self.max_keys;
        match map.get_mut(key) {
            Some((tokens, last)) => {
                let elapsed = now_ms.saturating_sub(*last);
                *tokens = tokens
                    .saturating_add(elapsed.saturating_mul(self.rate))
                    .min(self.burst_milli);
                *last = now_ms;
                if *tokens >= 1000 {
                    *tokens -= 1000;
                    true
                } else {
                    false
                }
            }
            None if full => false,
            None => {
                map.insert(key.to_owned(), (self.burst_milli - 1000, now_ms));
                true
            }
        }
    }
}

// ----------------------------------------------------------------- server

struct Inner {
    cards: CardSet,
    auth: Arc<dyn Authenticator>,
    dispatcher: Arc<Dispatcher>,
    clock: Arc<dyn Clock>,
    limits: ServerLimits,
    counters: Arc<Counters>,
    tls: Arc<ServerConfig>,
    peer_rate: Buckets,
    card_rate: Buckets,
    inflight: Mutex<HashMap<String, u32>>,
    conns: Arc<Semaphore>,
}

struct InflightGuard {
    inner: Arc<Inner>,
    peer: String,
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        let mut map = self
            .inner
            .inflight
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let zero = match map.get_mut(&self.peer) {
            Some(n) => {
                *n = n.saturating_sub(1);
                *n == 0
            }
            None => false,
        };
        if zero {
            map.remove(&self.peer);
        }
    }
}

#[derive(Clone)]
pub struct A2aServer {
    inner: Arc<Inner>,
}

impl A2aServer {
    pub fn new(
        tls: Arc<ServerConfig>,
        cards: CardSet,
        auth: Arc<dyn Authenticator>,
        dispatcher: Arc<Dispatcher>,
        clock: Arc<dyn Clock>,
        limits: ServerLimits,
        counters: Arc<Counters>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                cards,
                auth,
                dispatcher,
                clock,
                limits,
                counters,
                tls,
                peer_rate: Buckets::new(limits.peer_rate_per_sec, limits.peer_burst, 1024),
                card_rate: Buckets::new(limits.card_rate_per_sec, limits.card_burst, 1),
                inflight: Mutex::new(HashMap::new()),
                conns: Arc::new(Semaphore::new(limits.max_connections)),
            }),
        }
    }

    pub fn counters(&self) -> &Arc<Counters> {
        &self.inner.counters
    }

    /// Accept until `shutdown` resolves; open connections are then dropped.
    pub async fn serve<F: Future<Output = ()>>(&self, listener: TcpListener, shutdown: F) {
        let (stop_tx, stop_rx) = watch::channel(false);
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                _ = &mut shutdown => break,
                accepted = listener.accept() => match accepted {
                    Ok((stream, _)) => self.spawn_connection(stream, stop_rx.clone()),
                    Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
                },
            }
        }
        let _ = stop_tx.send(true);
    }

    fn spawn_connection(&self, stream: TcpStream, mut stop: watch::Receiver<bool>) {
        let Ok(permit) = self.inner.conns.clone().try_acquire_owned() else {
            Counters::bump(&self.inner.counters.connections_refused);
            return;
        };
        let inner = self.inner.clone();
        tokio::spawn(async move {
            let _permit = permit;
            run_connection(inner, stream, &mut stop).await;
        });
    }
}

async fn run_connection(inner: Arc<Inner>, stream: TcpStream, stop: &mut watch::Receiver<bool>) {
    let acceptor = TlsAcceptor::from(inner.tls.clone());
    let tls =
        match tokio::time::timeout(inner.limits.handshake_timeout, acceptor.accept(stream)).await {
            Ok(Ok(tls)) => tls,
            Ok(Err(_)) => {
                Counters::bump(&inner.counters.tls_handshake_failed);
                return;
            }
            Err(_) => {
                Counters::bump(&inner.counters.tls_handshake_timeout);
                return;
            }
        };
    let cert: Option<Arc<Vec<u8>>> = tls
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|c| c.first())
        .map(|c| Arc::new(c.as_ref().to_vec()));
    let svc_inner = inner.clone();
    let svc = service_fn(move |req: Request<Incoming>| {
        let inner = svc_inner.clone();
        let cert = cert.clone();
        async move { Ok::<_, Infallible>(handle(inner, cert, req).await) }
    });
    let mut builder = http1::Builder::new();
    builder
        .timer(TokioTimer::new())
        .header_read_timeout(inner.limits.request_read_timeout)
        .max_buf_size(inner.limits.max_header_bytes.max(8192))
        .max_headers(64)
        .keep_alive(true);
    let conn = builder.serve_connection(TokioIo::new(tls), svc);
    tokio::pin!(conn);
    tokio::select! {
        _ = conn.as_mut() => {}
        _ = stop.wait_for(|v| *v) => {}
    }
}

// ---------------------------------------------------------------- routing

enum Route<'a> {
    RootCard,
    Card(&'a str),
    Rpc(&'a str),
    Unknown,
}

fn route(path: &str) -> Route<'_> {
    if path == WELL_KNOWN_PATH {
        return Route::RootCard;
    }
    match path.strip_prefix("/a2a/") {
        Some(rest) => match rest.split_once('/') {
            None if valid_alias(rest) => Route::Rpc(rest),
            Some((alias, ".well-known/agent-card.json")) if valid_alias(alias) => {
                Route::Card(alias)
            }
            _ => Route::Unknown,
        },
        None => Route::Unknown,
    }
}

fn respond(
    status: StatusCode,
    body: Vec<u8>,
    extra: &[(header::HeaderName, &str)],
) -> Response<Full<Bytes>> {
    let mut resp = Response::new(Full::new(Bytes::from(body)));
    *resp.status_mut() = status;
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    for (name, value) in extra {
        if let Ok(v) = HeaderValue::from_str(value) {
            h.insert(name.clone(), v);
        }
    }
    resp
}

fn refuse(status: StatusCode, error: A2aError) -> Response<Full<Bytes>> {
    respond(status, error_body(None, error), &[])
}

fn unauthorized() -> Response<Full<Bytes>> {
    respond(
        StatusCode::UNAUTHORIZED,
        error_body(None, A2aError::AuthenticationRequired),
        &[(header::WWW_AUTHENTICATE, "Bearer realm=\"maos-a2a\"")],
    )
}

fn card_response(
    card: &ServedCard,
    req_headers: &HeaderMap,
    max_age: u32,
) -> Response<Full<Bytes>> {
    let cache = format!("public, max-age={max_age}");
    let etag_matches = req_headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',')
                .any(|t| t.trim() == card.etag || t.trim() == "*")
        });
    let extra = [
        (header::CACHE_CONTROL, cache.as_str()),
        (header::ETAG, card.etag.as_str()),
    ];
    if etag_matches {
        let mut resp = respond(StatusCode::NOT_MODIFIED, Vec::new(), &extra);
        resp.headers_mut().remove(header::CONTENT_TYPE);
        resp
    } else {
        respond(StatusCode::OK, card.body.to_vec(), &extra)
    }
}

/// `Authorization: Bearer <jwt>` exactly once; `None` for anything else.
fn bearer(headers: &HeaderMap) -> Result<Option<&str>, AuthFailure> {
    let mut all = headers.get_all(header::AUTHORIZATION).iter();
    let Some(first) = all.next() else {
        return Ok(None);
    };
    if all.next().is_some() {
        return Err(AuthFailure::Malformed);
    }
    let text = first.to_str().map_err(|_| AuthFailure::Malformed)?;
    let (scheme, token) = text.split_once(' ').ok_or(AuthFailure::Malformed)?;
    let alphabet = |b: u8| {
        b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'+' | b'/' | b'=')
    };
    if !scheme.eq_ignore_ascii_case("bearer")
        || token.is_empty()
        || token.len() > 16 * 1024
        || !token.bytes().all(alphabet)
    {
        return Err(AuthFailure::Malformed);
    }
    Ok(Some(token))
}

async fn authenticate(
    inner: &Inner,
    alias: &str,
    headers: &HeaderMap,
    cert: Option<&Arc<Vec<u8>>>,
) -> Result<String, AuthFailure> {
    // A presented certificate decides alone: never fall back to a bearer.
    let outcome = match cert {
        Some(der) => {
            inner
                .auth
                .authenticate(alias, None, Some(der.as_slice()))
                .await
        }
        None => match bearer(headers)? {
            Some(token) => inner.auth.authenticate(alias, Some(token), None).await,
            None => Err(AuthFailure::Missing),
        },
    };
    let peer = outcome?;
    if peer.is_empty() {
        return Err(AuthFailure::Rejected);
    }
    Ok(peer)
}

/// The value of a header that is there once; a repeated one has no value this face and a proxy would agree on.
fn single<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?;
    if values.next().is_some() {
        return None;
    }
    value.to_str().ok()
}

fn is_json(headers: &HeaderMap) -> bool {
    single(headers, header::CONTENT_TYPE.as_str())
        .and_then(|v| v.split(';').next())
        .is_some_and(|t| t.trim().eq_ignore_ascii_case("application/json"))
}

async fn handle(
    inner: Arc<Inner>,
    cert: Option<Arc<Vec<u8>>>,
    req: Request<Incoming>,
) -> Response<Full<Bytes>> {
    let (parts, body) = req.into_parts();
    let path = parts.uri.path().to_owned();
    // The operator door's credential is refused by its header name, on every path and before any credential of
    // this face is read: saying more about it would let this face confirm a door token. A counter, never a row.
    // maos-control: reach_authority
    if parts.headers.contains_key(DOOR_ASSERTION_HEADER) {
        Counters::bump(&inner.counters.door_credential_refused);
        return respond(
            StatusCode::FORBIDDEN,
            br#"{"code":"door_credential_on_reach_face"}"#.to_vec(),
            &[],
        );
    }
    match route(&path) {
        Route::Unknown => refuse(StatusCode::NOT_FOUND, A2aError::InvalidRequest),
        Route::RootCard | Route::Card(_) => {
            if parts.method != Method::GET {
                return method_not_allowed("GET");
            }
            if !inner.card_rate.take("cards", inner.clock.now_ms()) {
                Counters::bump(&inner.counters.card_rate_limited);
                return rate_limited();
            }
            let card = match route(&path) {
                Route::Card(alias) => inner.cards.get(alias),
                _ => inner.cards.root(),
            };
            match card {
                Some(card) => {
                    Counters::bump(&inner.counters.cards_served);
                    card_response(card, &parts.headers, inner.limits.card_max_age_secs)
                }
                None => refuse(StatusCode::NOT_FOUND, A2aError::InvalidRequest),
            }
        }
        Route::Rpc(alias) => {
            if parts.method != Method::POST {
                return method_not_allowed("POST");
            }
            // 1. Credential first: nothing below runs for an unauthenticated caller.
            let peer = match authenticate(&inner, alias, &parts.headers, cert.as_ref()).await {
                Ok(p) => p,
                Err(f) => {
                    let c = &inner.counters;
                    Counters::bump(match f {
                        AuthFailure::Missing => &c.auth_missing,
                        AuthFailure::Malformed => &c.auth_malformed,
                        AuthFailure::Rejected => &c.auth_rejected,
                        AuthFailure::NotAdmitted => &c.auth_not_admitted,
                    });
                    if matches!(f, AuthFailure::Malformed | AuthFailure::Rejected) {
                        Counters::bump(if cert.is_some() {
                            &c.auth_cert_refused
                        } else {
                            &c.auth_bearer_refused
                        });
                    }
                    return unauthorized();
                }
            };
            // 2. Per-peer rate, then in-flight.
            if !inner.peer_rate.take(&peer, inner.clock.now_ms()) {
                Counters::bump(&inner.counters.rate_limited);
                return rate_limited();
            }
            let _guard = {
                let mut map = inner.inflight.lock().unwrap_or_else(|e| e.into_inner());
                let n = map.entry(peer.clone()).or_insert(0);
                if *n >= inner.limits.per_peer_inflight {
                    if *n == 0 {
                        map.remove(&peer);
                    }
                    drop(map);
                    Counters::bump(&inner.counters.inflight_refused);
                    return rate_limited();
                }
                *n += 1;
                drop(map);
                InflightGuard {
                    inner: inner.clone(),
                    peer: peer.clone(),
                }
            };
            // 3. Shape of the HTTP request.
            if !is_json(&parts.headers) {
                Counters::bump(&inner.counters.bad_request);
                return refuse(StatusCode::UNSUPPORTED_MEDIA_TYPE, A2aError::InvalidRequest);
            }
            let max = inner.limits.max_body_bytes;
            let declared = parts
                .headers
                .get(header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok());
            if declared.is_some_and(|n| n > max as u64) {
                Counters::bump(&inner.counters.body_too_large);
                return refuse(StatusCode::PAYLOAD_TOO_LARGE, A2aError::InvalidRequest);
            }
            let collected = tokio::time::timeout(
                inner.limits.request_read_timeout,
                Limited::new(body, max).collect(),
            )
            .await;
            let bytes = match collected {
                Ok(Ok(c)) => c.to_bytes(),
                Ok(Err(e)) if e.downcast_ref::<LengthLimitError>().is_some() => {
                    Counters::bump(&inner.counters.body_too_large);
                    return refuse(StatusCode::PAYLOAD_TOO_LARGE, A2aError::InvalidRequest);
                }
                Ok(Err(_)) => {
                    Counters::bump(&inner.counters.bad_request);
                    return refuse(StatusCode::BAD_REQUEST, A2aError::InvalidRequest);
                }
                Err(_) => {
                    Counters::bump(&inner.counters.read_timeout);
                    return refuse(StatusCode::REQUEST_TIMEOUT, A2aError::InvalidRequest);
                }
            };
            // 4. Every well-formed alias reaches the backend: it owns the
            //    decision for an alias that is not exposed, so the denial of
            //    an admitted peer can leave its audit row (AC2 c, AC8).
            Counters::bump(&inner.counters.rpc_requests);
            let version = single(&parts.headers, VERSION_HEADER);
            let extensions = parts
                .headers
                .get_all(EXTENSIONS_HEADER)
                .iter()
                .filter_map(|value| value.to_str().ok())
                .flat_map(|value| value.split(','))
                .map(|uri| uri.trim().to_owned())
                .filter(|uri| !uri.is_empty())
                .collect();
            let reply = inner
                .dispatcher
                .handle(&CallContext { peer, extensions }, alias, version, &bytes)
                .await;
            respond(
                StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
                reply.body,
                &[],
            )
        }
    }
}

fn method_not_allowed(allow: &str) -> Response<Full<Bytes>> {
    respond(
        StatusCode::METHOD_NOT_ALLOWED,
        error_body(None, A2aError::InvalidRequest),
        &[(header::ALLOW, allow)],
    )
}

fn rate_limited() -> Response<Full<Bytes>> {
    respond(
        StatusCode::TOO_MANY_REQUESTS,
        error_body(None, A2aError::RateLimited),
        &[(header::RETRY_AFTER, "1")],
    )
}
