//! Story 23-8 — the external KMS adapter (ADR-051 amendment, `docs/reference/kms-wire-v1.md`).
//!
//! [`HttpKms`] implements [`KeyManagementPort`] over `maos.kms.v1`, a small
//! MAOS-defined JSON wire that an operator-run sidecar serves in front of the
//! organisation's KMS or HSM. The binary carries no vendor API: wrap and
//! unwrap are two POSTs to a configured endpoint, health is one GET.
//!
//! Three rules shape the code:
//! - `is_healthy` does no I/O. It reads a state that only a successful
//!   [`HttpKms::probe`] sets, and that goes stale on the injected clock, so a
//!   stopped prober means an unhealthy KMS and sealed writes are refused.
//! - Only an *availability* failure flips the state down at once: a transport
//!   error, a timeout, a 5xx (or any other non-answer) and a 2xx with a
//!   malformed or wrong-version body. A typed `422` refusal is a property of
//!   one payload, not of the endpoint, and leaves the state as it is.
//! - No error, `Debug` output or log line carries the bearer, a data key, a
//!   wrapped key or a response body.
//!
//! Limits of the transport (Story 23-8 review): [`TimedHttp`] trusts the
//! webpki root set only and has no CA-bundle setting, so an `https` endpoint
//! behind a private CA fails the handshake and reads as unavailable; and ureq
//! applies none of its timeouts to the DNS lookup, so for a host-name endpoint
//! a call can outlast them (it stays fail-closed: health goes stale).

use maos_domain::ports::io_subsystem::{HttpExchange, IoError};
use maos_domain::ports::{IoSubsystemPort, KeyManagementPort, KmsError};
use std::error::Error as _;
use std::fmt;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use base64::Engine as _;
use ureq::{OrAnyStatus as _, ReadWrite as _, TlsConnector as _};
use zeroize::Zeroizing;

/// The `version` member of every `maos.kms.v1` request and response.
pub const WIRE_VERSION: &str = "maos.kms.v1";
/// Largest wrapped data key either side may carry.
pub const MAX_WRAPPED_BYTES: usize = 4096;
/// Default period of the composition root's probe task.
pub const DEFAULT_PROBE_INTERVAL: Duration = Duration::from_secs(10);
/// A probe result stays good for this many probe intervals.
pub const STALENESS_INTERVALS: u32 = 3;

const DATA_KEY_LEN: usize = 32;
const MAX_RESPONSE_BYTES: u64 = 64 * 1024;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A monotonic clock, injected so tests advance time without sleeping.
pub trait KmsClock: Send + Sync {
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

impl KmsClock for MonotonicClock {
    fn now(&self) -> Duration {
        self.origin.elapsed()
    }
}

/// Transport timeouts (D-23-8-06 A). The kernel `IoSubsystemAdapter` has none.
///
/// For a literal-IP endpoint these bound a call. ureq 2.12 applies none of
/// them to the DNS lookup, so for a host name the lookup is not bounded here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    pub connect: Duration,
    pub io: Duration,
    /// Overall limit of a `POST` (wrap, unwrap).
    pub overall: Duration,
    /// Overall limit of the health probe (`GET`): shorter than `overall`, so
    /// a probe that nobody can cancel cannot hold a shutdown for 5 s.
    pub probe: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(2),
            io: Duration::from_secs(2),
            overall: Duration::from_secs(5),
            probe: Duration::from_secs(2),
        }
    }
}

/// An [`IoSubsystemPort`] over its own `ureq` agent with bounded timeouts, no
/// redirects and a 64 KiB response cap (D-23-8-06 A). A 3xx is a refusal that
/// is returned as a status and never followed; a bad header value is withheld
/// from the error. Errors never carry the URL, a header or a body. `https`
/// trusts the webpki root set only: there is no CA-bundle setting.
///
/// Story 23-1 (D-23-1-07 B): it declares [`IoSubsystemPort::never_follows_redirects`]
/// and implements [`IoSubsystemPort::bind`], so `PolicedIo` can wrap it.
#[derive(Debug, Clone)]
pub struct TimedHttp {
    route: HttpRoute,
    timeouts: Timeouts,
}

#[derive(Debug, Clone)]
enum HttpRoute {
    Kms(ureq::Agent),
    Literal,
    Bound(Arc<BoundHttp>),
}

#[derive(Debug)]
struct BoundHttp {
    netloc: String,
    addresses: Vec<SocketAddr>,
    tls: Arc<rustls::ClientConfig>,
}

static BUNDLED_TLS: LazyLock<Arc<rustls::ClientConfig>> = LazyLock::new(|| {
    tls_with_roots(rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    })
});

fn tls_with_roots(roots: rustls::RootCertStore) -> Arc<rustls::ClientConfig> {
    Arc::new(
        rustls::ClientConfig::builder_with_provider(
            rustls::crypto::ring::default_provider().into(),
        )
        .with_safe_default_protocol_versions()
        .expect("ring supports default TLS versions")
        .with_root_certificates(roots)
        .with_no_client_auth(),
    )
}

/// Puts the absolute-deadline socket under every pinned connection. `plain` is
/// set by [`carry_plain`] once the parsed URL is `http`: the exchange is then
/// carried over the same socket without encryption.
struct DeadlineTls {
    tls: Arc<rustls::ClientConfig>,
    plain: Arc<std::sync::atomic::AtomicBool>,
    deadline: Instant,
    io_timeout: Duration,
}

impl ureq::TlsConnector for DeadlineTls {
    fn connect(
        &self,
        name: &str,
        io: Box<dyn ureq::ReadWrite>,
    ) -> Result<Box<dyn ureq::ReadWrite>, ureq::Error> {
        // ureq calls rustls's complete_io before wrapping the HTTP stream in
        // its DeadlineStream. Put our deadline below rustls so every underlying
        // read/write, including successive handshake reads, observes it. A
        // plain-HTTP exchange gets the same socket, so each write of the
        // request, not only each read of the response, observes the deadline.
        let socket = Box::new(DeadlineSocket {
            io,
            deadline: self.deadline,
            io_timeout: self.io_timeout,
        });
        if self.plain.load(std::sync::atomic::Ordering::Acquire) {
            Ok(socket)
        } else {
            self.tls.connect(name, socket)
        }
    }
}

#[derive(Debug)]
struct DeadlineSocket {
    io: Box<dyn ureq::ReadWrite>,
    deadline: Instant,
    io_timeout: Duration,
}

fn time_left(deadline: Instant) -> io::Result<Duration> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(io::Error::from(io::ErrorKind::TimedOut));
    }
    Ok(remaining)
}

impl Read for DeadlineSocket {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let timeout = time_left(self.deadline)?.min(self.io_timeout);
        if let Some(socket) = self.socket() {
            socket.set_read_timeout(Some(timeout))?;
        }
        self.io.read(buffer)
    }
}

impl Write for DeadlineSocket {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let timeout = time_left(self.deadline)?.min(self.io_timeout);
        if let Some(socket) = self.socket() {
            socket.set_write_timeout(Some(timeout))?;
        }
        self.io.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        time_left(self.deadline)?;
        self.io.flush()
    }
}

impl ureq::ReadWrite for DeadlineSocket {
    fn socket(&self) -> Option<&TcpStream> {
        self.io.socket()
    }
}

/// Keep KMS's unbound agent and the separately pinned requests on the same
/// HTTP configuration, including the no-follow contract.
fn agent_builder(timeouts: Timeouts) -> ureq::AgentBuilder {
    ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(timeouts.connect)
        .timeout_read(timeouts.io)
        .timeout_write(timeouts.io)
        .timeout(timeouts.overall)
}

impl TimedHttp {
    #[must_use]
    pub fn new(timeouts: Timeouts) -> Self {
        Self {
            route: HttpRoute::Kms(agent_builder(timeouts).build()),
            timeouts,
        }
    }

    /// OAuth exchanges require an absolute deadline even for literal IPs,
    /// which outbound policy need not bind. KMS keeps its existing unbound agent.
    #[must_use]
    pub fn for_oauth(timeouts: Timeouts) -> Self {
        Self {
            timeouts,
            route: HttpRoute::Literal,
        }
    }

    fn request(
        &self,
        method: &str,
        url: &str,
        overall: Duration,
    ) -> Result<(ureq::Request, Option<Instant>), IoError> {
        let bound = match &self.route {
            HttpRoute::Kms(agent) => {
                return Ok((agent.request(method, url).timeout(overall), None))
            }
            HttpRoute::Literal => None,
            HttpRoute::Bound(bound) => Some(Arc::clone(bound)),
        };
        let deadline = Instant::now()
            .checked_add(overall)
            .ok_or(IoError::Timeout)?;
        let tls = bound
            .as_ref()
            .map_or_else(|| Arc::clone(&BUNDLED_TLS), |bound| Arc::clone(&bound.tls));
        let plain = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let agent = agent_builder(self.timeouts)
            .try_proxy_from_env(false)
            .max_idle_connections(0)
            .timeout_connect(
                self.timeouts
                    .connect
                    .min(time_left(deadline).map_err(|_| IoError::Timeout)?),
            )
            .resolver(move |asked: &str| match &bound {
                Some(bound) if asked == bound.netloc => Ok(bound.addresses.clone()),
                None => asked
                    .parse::<SocketAddr>()
                    .map(|addr| vec![addr])
                    .map_err(io::Error::other),
                _ => Err(io::Error::other("outbound_unbound_refused")),
            })
            .tls_connector(Arc::new(DeadlineTls {
                tls,
                plain: Arc::clone(&plain),
                deadline,
                io_timeout: self.timeouts.io,
            }))
            .build();
        let left = time_left(deadline).map_err(|_| IoError::Timeout)?;
        let request = agent.request(method, url).timeout(left);
        Ok((
            carry_plain(&agent, method, request, left, &plain)?,
            Some(deadline),
        ))
    }

    fn call(
        &self,
        method: &str,
        url: &str,
        overall: Duration,
        send: impl FnOnce(ureq::Request) -> Result<ureq::Response, ureq::Error>,
    ) -> Result<(ureq::Response, Option<Instant>), IoError> {
        let (request, deadline) = self.request(method, url, overall)?;
        let result = send(request).or_any_status();
        check_deadline(deadline)?;
        let response = result.map_err(|error| transport_error(&error))?;
        Ok((response, deadline))
    }

    /// The one POST exchange behind both trait methods: call, redirect refusal
    /// and body cap are shared. `select` names the response header from the
    /// status. The selected value is held in `Zeroizing` until the body has been
    /// read, so a failed read wipes it; on success it is moved out, not copied.
    fn post_exchange<'a>(
        &self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
        select: impl FnOnce(u16) -> &'a str,
    ) -> Result<HttpExchange, IoError> {
        let (response, deadline) =
            self.call("POST", url, self.timeouts.overall, |mut request| {
                for (name, value) in headers {
                    request = request.set(name, value);
                }
                request.send_bytes(body)
            })?;
        let status = response.status();
        // A redirect is a refusal: status only, so no `Location` or body can
        // reach an error.
        if (300..400).contains(&status) {
            return Ok(HttpExchange {
                status,
                body: Vec::new(),
                header: None,
            });
        }
        let header = response
            .header(select(status))
            .map(|value| Zeroizing::new(value.to_owned()));
        let body = read_capped(response, !(200..=299).contains(&status), deadline)?;
        Ok(HttpExchange {
            status,
            body,
            header: header.map(|mut value| std::mem::take(&mut *value)),
        })
    }
}

/// The URL is parsed once, here, and its parsed scheme decides. ureq offers no
/// hook below a plain `http` stream, only below `https`, so an `http` URL is
/// presented as `https` with the port made explicit and the original `Host`
/// header, and `plain` makes the connector return its pass-through socket (no
/// TLS). Routing is unchanged: the resolver is asked for the same `host:port`.
/// An `https` request is returned as is. A URL that cannot be parsed, or an
/// `http` one that cannot be carried, is refused: it is never sent without the
/// absolute deadline.
fn carry_plain(
    agent: &ureq::Agent,
    method: &str,
    request: ureq::Request,
    left: Duration,
    plain: &std::sync::atomic::AtomicBool,
) -> Result<ureq::Request, IoError> {
    let refused = || IoError::InvalidUrl("url not accepted".to_owned());
    let parsed = request.request_url().map_err(|_| refused())?;
    if parsed.scheme() != "http" {
        return Ok(request);
    }
    let port = parsed.as_url().port_or_known_default();
    let host = match parsed.port() {
        Some(port) => format!("{}:{port}", parsed.host()),
        None => parsed.host().to_owned(),
    };
    let mut carried = parsed.as_url().clone();
    if carried.set_scheme("https").is_err() || carried.set_port(port).is_err() {
        return Err(refused());
    }
    plain.store(true, std::sync::atomic::Ordering::Release);
    Ok(agent
        .request(method, carried.as_str())
        .timeout(left)
        .set("Host", &host))
}

impl Default for TimedHttp {
    fn default() -> Self {
        Self::new(Timeouts::default())
    }
}

/// `truncate`: a non-2xx body over the cap is cut so its status survives; a
/// 2xx body over the cap is an error.
fn read_capped(
    response: ureq::Response,
    truncate: bool,
    deadline: Option<Instant>,
) -> Result<Vec<u8>, IoError> {
    const CAPACITY: usize = MAX_RESPONSE_BYTES as usize + 1;
    // The one allocation: the final bounded storage, wiped on every exit
    // (error, timeout, over-cap) by `Zeroizing`. Nothing grows or reallocates,
    // so no earlier copy of secret-bearing bytes is left behind.
    let mut body = Zeroizing::new(vec![0_u8; CAPACITY]);
    let mut reader = response.into_reader();
    let mut len = 0;
    while len < CAPACITY {
        match reader.read(&mut body[len..]) {
            Ok(0) => break,
            Ok(read) => len += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => {
                return Err(if is_timeout(&error) {
                    IoError::Timeout
                } else {
                    IoError::Decode("response body read failed".to_owned())
                });
            }
        }
    }
    check_deadline(deadline)?;
    if len > MAX_RESPONSE_BYTES as usize {
        if !truncate {
            return Err(IoError::Decode(
                "response exceeds the 64 KiB cap".to_owned(),
            ));
        }
        // Wipe the discarded tail before shortening the buffer.
        use zeroize::Zeroize as _;
        body[MAX_RESPONSE_BYTES as usize..len].zeroize();
        len = MAX_RESPONSE_BYTES as usize;
    }
    body.truncate(len);
    Ok(std::mem::take(&mut *body))
}

fn check_deadline(deadline: Option<Instant>) -> Result<(), IoError> {
    if let Some(deadline) = deadline {
        time_left(deadline).map_err(|_| IoError::Timeout)?;
    }
    Ok(())
}

fn is_timeout(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    )
}

fn transport_error(error: &ureq::Transport) -> IoError {
    if error
        .source()
        .and_then(|source| source.downcast_ref::<io::Error>())
        .is_some_and(is_timeout)
    {
        return IoError::Timeout;
    }
    if error.kind() == ureq::ErrorKind::BadHeader {
        return IoError::Transport("invalid request header (value withheld)".to_owned());
    }
    IoError::Transport(format!("request failed ({:?})", error.kind()))
}

impl IoSubsystemPort for TimedHttp {
    fn never_follows_redirects(&self) -> bool {
        true
    }

    /// One request agent per vetted URL exchange, with no idle pool or proxy.
    /// Its resolver returns only the vetted addresses; TLS verifies the URL host.
    fn bind(
        &self,
        vetted: &maos_domain::outbound::VettedUrl,
    ) -> Result<Box<dyn IoSubsystemPort>, IoError> {
        Ok(Box::new(Self {
            route: HttpRoute::Bound(Arc::new(BoundHttp {
                netloc: format!("{}:{}", vetted.host_str(), vetted.port()),
                addresses: vetted.socket_addrs(),
                tls: Arc::clone(&BUNDLED_TLS),
            })),
            timeouts: self.timeouts,
        }))
    }

    fn http_get(&self, url: &str) -> Result<Vec<u8>, IoError> {
        let (response, deadline) =
            self.call("GET", url, self.timeouts.probe, ureq::Request::call)?;
        // `redirects(0)` hands a 3xx back as a response; only 2xx is a result.
        if !(200..=299).contains(&response.status()) {
            return Err(IoError::Transport(format!("status {}", response.status())));
        }
        read_capped(response, false, deadline)
    }

    fn http_post(
        &self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
    ) -> Result<Vec<u8>, IoError> {
        let exchange = self.http_post_exchange(url, body, headers, "")?;
        match exchange.status {
            200..=299 => Ok(exchange.body),
            status => Err(IoError::Transport(format!("status {status}"))),
        }
    }

    fn http_post_exchange(
        &self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
        response_header: &str,
    ) -> Result<HttpExchange, IoError> {
        self.post_exchange(url, body, headers, |_| response_header)
    }

    /// The same exchange; the 403 response alone selects `forbidden_header`.
    fn http_post_exchange_with_forbidden_header(
        &self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
        response_header: &str,
        forbidden_header: &str,
    ) -> Result<HttpExchange, IoError> {
        self.post_exchange(url, body, headers, |status| {
            if status == 403 {
                forbidden_header
            } else {
                response_header
            }
        })
    }
}

#[derive(Debug)]
enum BearerState {
    /// Constructed without a bearer decision; wrap, unwrap and health refuse.
    Pending,
    /// The bearer was read and could not be: wrap, unwrap and health refuse.
    Unreadable,
    Absent,
    Token(String),
}

/// Where the bearer decision of an adapter stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BearerStatus {
    /// Not provisioned yet: every call is refused.
    Pending,
    /// The read failed: every call is refused until restart.
    Unreadable,
    /// Decided (a token, or none): calls are sent.
    Settled,
}

/// What one [`HttpKms::probe_checked`] did to the health state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeResult {
    /// No healthy answer; the endpoint is marked down.
    Unreachable,
    /// A healthy answer that was discarded: a call failed while it was in
    /// flight, so the adapter stays down.
    Discarded,
    /// A healthy answer, applied to the health state.
    Applied,
}

#[derive(Debug, Default)]
struct Health {
    last_ok: Option<Duration>,
    down: bool,
    /// Bumped by every `mark_down`. A probe takes it before its I/O and may
    /// only mark the endpoint up if no failure happened since.
    epoch: u64,
}

/// Why the adapter last refused or failed a call. Logged once per change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    BearerPending,
    BearerUnreadable,
    Unauthorized,
    Forbidden,
    Redirect,
    ClientError,
    Server,
    OtherStatus,
    Transport,
    Malformed,
    Disclosure,
}

impl Failure {
    fn of_status(status: u16) -> Self {
        match status {
            401 => Self::Unauthorized,
            403 => Self::Forbidden,
            300..=399 => Self::Redirect,
            400..=499 => Self::ClientError,
            500..=599 => Self::Server,
            _ => Self::OtherStatus,
        }
    }

    /// A line without any value: no bearer, key, URL or body.
    fn notice(self) -> &'static str {
        match self {
            Self::BearerPending => {
                "maos: external KMS call refused: the bearer is not provisioned yet; sealed writes are refused until it is"
            }
            Self::BearerUnreadable => {
                "maos: external KMS call refused: the bearer could not be read at boot; every wrap and unwrap is refused until restart (check MAOS_KMS_BEARER and the secret store)"
            }
            Self::Unauthorized => {
                "maos: external KMS answered HTTP 401: the sidecar rejected the bearer (check MAOS_KMS_BEARER); sealed writes are refused"
            }
            Self::Forbidden => {
                "maos: external KMS answered HTTP 403: the sidecar forbids this caller (check MAOS_KMS_BEARER); sealed writes are refused"
            }
            Self::Redirect => {
                "maos: external KMS answered an HTTP redirect, which is never followed; sealed writes are refused"
            }
            Self::ClientError | Self::OtherStatus => {
                "maos: external KMS answered an unexpected HTTP status; sealed writes are refused"
            }
            Self::Server => {
                "maos: external KMS answered HTTP 5xx: the sidecar or its KMS is failing; sealed writes are refused"
            }
            Self::Transport => {
                "maos: external KMS could not be reached on wrap/unwrap (connection, timeout or TLS failure); sealed writes are refused"
            }
            Self::Malformed => {
                "maos: external KMS answered something that is not a maos.kms.v1 message; sealed writes are refused"
            }
            Self::Disclosure => {
                "maos: external KMS returned a wrapped key that discloses the data key; the write is refused (the wrapping endpoint is not trustworthy)"
            }
        }
    }
}

/// [`KeyManagementPort`] over `maos.kms.v1`.
pub struct HttpKms {
    io: Arc<dyn IoSubsystemPort>,
    base: String,
    bearer: Mutex<BearerState>,
    clock: Arc<dyn KmsClock>,
    probe_interval: Duration,
    health: Mutex<Health>,
    notice: Arc<dyn Fn(&str) + Send + Sync>,
    last_failure: Mutex<Option<Failure>>,
}

impl fmt::Debug for HttpKms {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bearer = match &*lock(&self.bearer) {
            BearerState::Pending => "pending",
            BearerState::Unreadable => "unreadable",
            BearerState::Absent => "absent",
            BearerState::Token(_) => "set (withheld)",
        };
        f.debug_struct("HttpKms")
            .field("endpoint", &self.base)
            .field("bearer", &bearer)
            .field("probe_interval", &self.probe_interval)
            .finish_non_exhaustive()
    }
}

impl HttpKms {
    /// An adapter whose bearer decision is already made (`None` = none).
    ///
    /// # Errors
    /// `MalformedKey` when the endpoint is not a plain `http(s)://host[:port][/prefix]`
    /// base (userinfo, query and fragment are refused, so a credential never
    /// rides the URL).
    pub fn new(
        io: Arc<dyn IoSubsystemPort>,
        endpoint: &str,
        bearer: Option<String>,
        clock: Arc<dyn KmsClock>,
    ) -> Result<Self, KmsError> {
        let state = match bearer {
            Some(token) => BearerState::Token(token),
            None => BearerState::Absent,
        };
        Self::build(io, endpoint, state, clock)
    }

    /// An adapter that refuses wrap, unwrap and health until
    /// [`Self::provision_bearer`] is called once. The composition root builds
    /// the adapter before the secret store exists (D-23-8-08 A) and provisions
    /// the bearer when the store can be read.
    ///
    /// # Errors
    /// As [`Self::new`].
    pub fn pending_bearer(
        io: Arc<dyn IoSubsystemPort>,
        endpoint: &str,
        clock: Arc<dyn KmsClock>,
    ) -> Result<Self, KmsError> {
        Self::build(io, endpoint, BearerState::Pending, clock)
    }

    fn build(
        io: Arc<dyn IoSubsystemPort>,
        endpoint: &str,
        bearer: BearerState,
        clock: Arc<dyn KmsClock>,
    ) -> Result<Self, KmsError> {
        let rest = endpoint
            .strip_prefix("https://")
            .or_else(|| endpoint.strip_prefix("http://"))
            .ok_or(KmsError::MalformedKey("KMS endpoint must be http(s)"))?;
        let authority = rest.split('/').next().unwrap_or_default();
        if authority.is_empty()
            || authority.contains('@')
            || endpoint.contains(['?', '#'])
            || endpoint
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(KmsError::MalformedKey(
                "KMS endpoint must be a plain base URL (no userinfo, query or fragment)",
            ));
        }
        Ok(Self {
            io,
            base: endpoint.trim_end_matches('/').to_owned(),
            bearer: Mutex::new(bearer),
            clock,
            probe_interval: DEFAULT_PROBE_INTERVAL,
            health: Mutex::new(Health::default()),
            notice: Arc::new(|line| eprintln!("{line}")),
            last_failure: Mutex::new(None),
        })
    }

    /// Set the probe interval the staleness bound is a multiple of.
    #[must_use]
    pub fn with_probe_interval(mut self, interval: Duration) -> Self {
        self.probe_interval = interval;
        self
    }

    /// Replace where the adapter's one-line notices go (default: stderr). A
    /// notice is logged once per change of failure class and never carries
    /// the bearer, a key, a URL or a response body.
    #[must_use]
    pub fn with_notice_sink(mut self, sink: Arc<dyn Fn(&str) + Send + Sync>) -> Self {
        self.notice = sink;
        self
    }

    /// Settle the bearer of a [`Self::pending_bearer`] adapter (`None` = none).
    /// A refusal logged while the bearer was pending no longer describes the
    /// adapter, so it is forgotten (and not reported as a recovery).
    pub fn provision_bearer(&self, bearer: Option<String>) {
        *lock(&self.bearer) = match bearer {
            Some(token) => BearerState::Token(token),
            None => BearerState::Absent,
        };
        *lock(&self.last_failure) = None;
    }

    /// Record that the bearer could not be read: every call stays refused.
    pub fn bearer_unreadable(&self) {
        *lock(&self.bearer) = BearerState::Unreadable;
        *lock(&self.last_failure) = None;
    }

    /// Where the bearer decision stands.
    pub fn bearer_status(&self) -> BearerStatus {
        match &*lock(&self.bearer) {
            BearerState::Pending => BearerStatus::Pending,
            BearerState::Unreadable => BearerStatus::Unreadable,
            BearerState::Absent | BearerState::Token(_) => BearerStatus::Settled,
        }
    }

    /// Whether the last wrap or unwrap was refused or failed (the bearer
    /// states and every availability failure). Cleared by the next success.
    pub fn calls_failing(&self) -> bool {
        lock(&self.last_failure).is_some()
    }

    fn staleness_bound(&self) -> Duration {
        self.probe_interval.saturating_mul(STALENESS_INTERVALS)
    }

    fn mark_down(&self) {
        let mut health = lock(&self.health);
        health.down = true;
        health.epoch = health.epoch.wrapping_add(1);
    }

    fn epoch(&self) -> u64 {
        lock(&self.health).epoch
    }

    /// Apply a successful probe that started at `epoch`. A failure recorded
    /// since (a call that failed while the probe was in flight) wins and the
    /// result is discarded (`false`).
    fn mark_ok(&self, epoch: u64) -> bool {
        let now = self.clock.now();
        let mut health = lock(&self.health);
        if health.epoch == epoch {
            health.last_ok = Some(now);
            health.down = false;
            true
        } else {
            false
        }
    }

    fn note_failure(&self, failure: Failure) {
        let changed = {
            let mut last = lock(&self.last_failure);
            let changed = *last != Some(failure);
            *last = Some(failure);
            changed
        };
        if changed {
            (self.notice)(failure.notice());
        }
    }

    fn note_success(&self) {
        if lock(&self.last_failure).take().is_some() {
            (self.notice)("maos: external KMS wrap/unwrap answered again");
        }
    }

    /// Run one `GET /health`. A success refreshes the cached state unless a
    /// call failed while it was in flight (then it is discarded); any failure
    /// marks the endpoint down. `true` only when the endpoint answered
    /// `{"version":"maos.kms.v1","status":"ok"}` **and** that result was
    /// applied to the health state.
    pub fn probe(&self) -> bool {
        self.probe_checked() == ProbeResult::Applied
    }

    /// As [`Self::probe`], telling a failed probe from one whose healthy answer
    /// was discarded because a call failed while it was in flight.
    pub fn probe_checked(&self) -> ProbeResult {
        let epoch = self.epoch();
        let ok = self
            .io
            .http_get(&format!("{}/health", self.base))
            .ok()
            .and_then(|body| parse_body(&body))
            .is_some_and(|value| {
                value.get("status").and_then(serde_json::Value::as_str) == Some("ok")
            });
        if !ok {
            self.mark_down();
            return ProbeResult::Unreachable;
        }
        if self.mark_ok(epoch) {
            ProbeResult::Applied
        } else {
            ProbeResult::Discarded
        }
    }

    fn authorization(&self) -> Result<Option<String>, KmsError> {
        let refused = match &*lock(&self.bearer) {
            BearerState::Pending => Failure::BearerPending,
            BearerState::Unreadable => Failure::BearerUnreadable,
            BearerState::Absent => return Ok(None),
            BearerState::Token(token) => return Ok(Some(format!("Bearer {token}"))),
        };
        self.note_failure(refused);
        Err(KmsError::Unavailable(
            if refused == Failure::BearerPending {
                "KMS bearer is not provisioned yet"
            } else {
                "KMS bearer could not be read"
            }
            .to_owned(),
        ))
    }

    /// POST `body` to `path` and classify the answer. `Ok` is a parsed 2xx
    /// body that carries the wire version.
    fn call(&self, path: &str, body: &str) -> Result<serde_json::Value, KmsError> {
        let authorization = self.authorization()?;
        let mut headers = vec![("Content-Type", "application/json")];
        if let Some(value) = authorization.as_deref() {
            headers.push(("Authorization", value));
        }
        let url = format!("{}{path}", self.base);
        let exchange = match self
            .io
            .http_post_exchange(&url, body.as_bytes(), &headers, "")
        {
            Ok(exchange) => exchange,
            Err(_) => {
                self.mark_down();
                self.note_failure(Failure::Transport);
                return Err(KmsError::Unavailable("KMS endpoint unreachable".to_owned()));
            }
        };
        match exchange.status {
            200..=299 => match parse_body(&exchange.body) {
                Some(value) => Ok(value),
                None => Err(self.malformed_answer()),
            },
            422 => match typed_refusal(&exchange.body) {
                Some(refusal) => Err(KmsError::Crypto(refusal.to_owned())),
                None => Err(self.malformed_answer()),
            },
            status => {
                self.mark_down();
                self.note_failure(Failure::of_status(status));
                Err(KmsError::Unavailable(format!(
                    "KMS endpoint answered status {status}"
                )))
            }
        }
    }

    fn malformed_answer(&self) -> KmsError {
        self.mark_down();
        self.note_failure(Failure::Malformed);
        KmsError::MalformedPayload("KMS answer is not a valid maos.kms.v1 message")
    }
}

/// A JSON object that carries `"version":"maos.kms.v1"`.
fn parse_body(body: &[u8]) -> Option<serde_json::Value> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    (value.get("version").and_then(serde_json::Value::as_str) == Some(WIRE_VERSION))
        .then_some(value)
}

/// `{"error":"wrap_failed"|"unwrap_failed"}` as a static string.
fn typed_refusal(body: &[u8]) -> Option<&'static str> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    match value.get("error").and_then(serde_json::Value::as_str)? {
        "wrap_failed" => Some("wrap_failed"),
        "unwrap_failed" => Some("unwrap_failed"),
        _ => None,
    }
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn b64_field(value: &serde_json::Value, name: &str) -> Option<Vec<u8>> {
    let text = value.get(name)?.as_str()?;
    base64::engine::general_purpose::STANDARD.decode(text).ok()
}

/// Whether `wrapped` visibly discloses `key`: it contains the key bytes, is
/// a prefix or suffix of the key, or contains the key's base64 (standard or
/// URL-safe, padded or not) or hex (either case) text. An opaque answer cannot
/// prove encryption: this rejects obvious disclosure only, and
/// confidentiality still needs a trusted wrapping endpoint.
fn discloses(key: &[u8], wrapped: &[u8]) -> bool {
    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        !needle.is_empty()
            && haystack
                .windows(needle.len())
                .any(|window| window == needle)
    }
    if wrapped.is_empty()
        || contains(wrapped, key)
        || key.starts_with(wrapped)
        || key.ends_with(wrapped)
    {
        return true;
    }
    use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
    let hex = |upper: bool| -> String {
        key.iter()
            .map(|byte| {
                if upper {
                    format!("{byte:02X}")
                } else {
                    format!("{byte:02x}")
                }
            })
            .collect()
    };
    [
        STANDARD.encode(key),
        STANDARD_NO_PAD.encode(key),
        URL_SAFE.encode(key),
        URL_SAFE_NO_PAD.encode(key),
        hex(false),
        hex(true),
    ]
    .iter()
    .any(|text| contains(wrapped, text.as_bytes()))
}

impl KeyManagementPort for HttpKms {
    fn wrap_data_key(&self, data_key: &[u8]) -> Result<Vec<u8>, KmsError> {
        if data_key.len() != DATA_KEY_LEN {
            return Err(KmsError::MalformedKey("data key must be 32 bytes"));
        }
        let request = serde_json::json!({
            "version": WIRE_VERSION,
            "plaintext": b64(data_key),
        });
        let answer = self.call("/wrap", &request.to_string())?;
        match b64_field(&answer, "wrapped") {
            Some(wrapped) if !wrapped.is_empty() && wrapped.len() <= MAX_WRAPPED_BYTES => {
                if discloses(data_key, &wrapped) {
                    self.note_failure(Failure::Disclosure);
                    return Err(KmsError::Crypto(
                        "wrapped key discloses the data key".to_owned(),
                    ));
                }
                self.note_success();
                Ok(wrapped)
            }
            _ => Err(self.malformed_answer()),
        }
    }

    fn unwrap_data_key(&self, wrapped_data_key: &[u8]) -> Result<Vec<u8>, KmsError> {
        if wrapped_data_key.is_empty() || wrapped_data_key.len() > MAX_WRAPPED_BYTES {
            return Err(KmsError::MalformedPayload("wrapped data key size invalid"));
        }
        let request = serde_json::json!({
            "version": WIRE_VERSION,
            "wrapped": b64(wrapped_data_key),
        });
        let answer = self.call("/unwrap", &request.to_string())?;
        match b64_field(&answer, "plaintext") {
            Some(plaintext) if plaintext.len() == DATA_KEY_LEN => {
                self.note_success();
                Ok(plaintext)
            }
            _ => Err(self.malformed_answer()),
        }
    }

    fn is_healthy(&self) -> bool {
        if !matches!(self.bearer_status(), BearerStatus::Settled) {
            return false;
        }
        let health = lock(&self.health);
        match health.last_ok {
            Some(last_ok) if !health.down => {
                self.clock.now().saturating_sub(last_ok) <= self.staleness_bound()
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod oauth_transport_tests {
    use super::*;
    use maos_domain::outbound::{OutboundPolicy, ResolveFailed};
    use rustls::pki_types::PrivatePkcs8KeyDer;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::mpsc;

    const NAME: &str = "authorization.maos.test";

    fn listener() -> TcpListener {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        listener
    }

    fn accept(listener: &TcpListener) -> TcpStream {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match listener.accept() {
                Ok((socket, _)) => {
                    socket.set_nonblocking(false).unwrap();
                    socket
                        .set_read_timeout(Some(Duration::from_secs(3)))
                        .unwrap();
                    socket
                        .set_write_timeout(Some(Duration::from_secs(3)))
                        .unwrap();
                    return socket;
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    assert!(Instant::now() < deadline, "the client did not connect");
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("fixture accept: {error}"),
            }
        }
    }

    fn pinned(url: &str) -> maos_domain::outbound::VettedUrl {
        struct Loopback;
        impl maos_domain::outbound::ResolveHost for Loopback {
            fn resolve(&self, _: &str, _: u16) -> Result<Vec<std::net::IpAddr>, ResolveFailed> {
                Ok(vec![std::net::Ipv4Addr::LOCALHOST.into()])
            }
        }
        OutboundPolicy::strict()
            .allow_private()
            .vet_url(url, &Loopback)
            .unwrap()
    }

    #[test]
    fn pinned_https_verifies_the_url_name_and_delivers_credentials_only_over_tls() {
        let rcgen::CertifiedKey { cert, key_pair } =
            rcgen::generate_simple_self_signed(vec![NAME.to_owned()]).unwrap();
        let mut roots = rustls::RootCertStore::empty();
        roots.add(cert.der().clone()).unwrap();
        let config = rustls::ServerConfig::builder_with_provider(
            rustls::crypto::ring::default_provider().into(),
        )
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.der().clone()],
            PrivatePkcs8KeyDer::from(key_pair.serialize_der()).into(),
        )
        .unwrap();
        let config = Arc::new(config);
        let tls = tls_with_roots(roots);
        for (name, allowed) in [(NAME, true), ("wrong.maos.test", false)] {
            let listener = listener();
            let address = listener.local_addr().unwrap();
            let url = format!("https://{name}:{}/token", address.port());
            let config = Arc::clone(&config);
            let server = std::thread::spawn(move || {
                let socket = accept(&listener);
                let connection = rustls::ServerConnection::new(config).unwrap();
                let mut stream = BufReader::new(rustls::StreamOwned::new(connection, socket));
                let mut request_line = String::new();
                if !allowed {
                    assert!(stream.read_line(&mut request_line).is_err());
                    return;
                }
                stream.read_line(&mut request_line).unwrap();
                assert_eq!(request_line, "POST /token HTTP/1.1\r\n");
                assert_eq!(stream.get_ref().conn.server_name(), Some(NAME));
                let mut auth_received = false;
                loop {
                    let mut line = String::new();
                    assert_ne!(stream.read_line(&mut line).unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                    auth_received |= line == "Authorization: Basic dGVzdDp0ZXN0\r\n";
                }
                assert!(
                    auth_received,
                    "the verified TLS peer received the test credential"
                );
                let mut body = [0; 7];
                stream.read_exact(&mut body).unwrap();
                assert_eq!(&body, b"request");
                stream
                    .get_mut()
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                    )
                    .unwrap();
            });
            let vetted = pinned(&url);
            let port = TimedHttp {
                route: HttpRoute::Bound(Arc::new(BoundHttp {
                    netloc: format!("{}:{}", vetted.host_str(), vetted.port()),
                    addresses: vetted.socket_addrs(),
                    tls: Arc::clone(&tls),
                })),
                ..TimedHttp::for_oauth(Timeouts::default())
            };
            let result =
                port.http_post(&url, b"request", &[("Authorization", "Basic dGVzdDp0ZXN0")]);
            server.join().unwrap();
            if allowed {
                assert_eq!(result.unwrap(), b"ok");
            } else {
                assert!(
                    result.is_err(),
                    "a trusted certificate for another name must fail"
                );
            }
        }
    }

    #[test]
    fn an_expired_tls_budget_does_not_enter_socket_io() {
        #[derive(Debug)]
        struct NoSocketIo;
        impl Read for NoSocketIo {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                panic!("no handshake read after the deadline")
            }
        }
        impl Write for NoSocketIo {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                panic!("no handshake write after the deadline")
            }
            fn flush(&mut self) -> io::Result<()> {
                panic!("no handshake flush after the deadline")
            }
        }
        impl ureq::ReadWrite for NoSocketIo {
            fn socket(&self) -> Option<&TcpStream> {
                None
            }
        }
        let connector = DeadlineTls {
            tls: Arc::clone(&BUNDLED_TLS),
            plain: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            deadline: Instant::now(),
            io_timeout: Duration::from_secs(5),
        };
        let transport = connector
            .connect(NAME, Box::new(NoSocketIo))
            .unwrap_err()
            .into_transport()
            .unwrap();
        assert_eq!(transport_error(&transport), IoError::Timeout);
    }

    #[test]
    fn a_tls_peer_that_has_not_completed_handshake_obeys_the_exchange_deadline() {
        let listener = listener();
        let address = listener.local_addr().unwrap();
        let url = format!("https://{NAME}:{}/token", address.port());
        let (hello, received) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let mut socket = accept(&listener);
            let mut first_byte = [0];
            socket.read_exact(&mut first_byte).unwrap();
            assert_eq!(first_byte, [0x16], "the handshake was in flight");
            hello.send(()).unwrap();
            released.recv_timeout(Duration::from_secs(5)).unwrap();
        });
        let port = TimedHttp::for_oauth(Timeouts {
            overall: Duration::from_secs(1),
            io: Duration::from_secs(8),
            ..Timeouts::default()
        })
        .bind(&pinned(&url))
        .unwrap();
        let start = Instant::now();
        let result = port.http_post(&url, b"request", &[]);
        let elapsed = start.elapsed();
        let reached = received.try_recv();
        release.send(()).unwrap();
        server.join().unwrap();
        assert!(reached.is_ok());
        assert_eq!(result, Err(IoError::Timeout));
        assert!(elapsed < Duration::from_secs(3), "TLS took {elapsed:?}");
    }
}
