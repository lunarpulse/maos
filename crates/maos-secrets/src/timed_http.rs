//! `TimedHttp` — the deadline-bounded `ureq` transport behind the external KMS
//! adapter (Story 23-8) and, scoped, behind the Butler's MCP calls (Story 23-9).
//!
//! Compiled by the `timed-http` feature alone, so the `network` profile can carry
//! the bounded transport without the KMS adapter (`http-kms` re-exports it).
//!
//! Story 23-9 adds [`TimedHttp::scoped`]: a view bound to one [`CallScope`]. A
//! scoped exchange
//! - ends no later than the scope's wall (the absolute deadline is
//!   `min(scope deadline, now + the existing caps)`);
//! - registers its socket with the scope before any byte is written, so a cancel
//!   shuts the socket down from another thread, and refuses a socket registered
//!   after a cancel (`IoError::Timeout`, before TLS or request bytes);
//! - runs every write and every flush through `scope.check_write` (the `Auth`
//!   channel and an unarmed `Resource` stream) or `scope.begin_write` (the
//!   `Resource` channel, which sets the sticky may-send marker only while a
//!   `WritePermit` is held). The guard sits **above** TLS, around the stream the
//!   connector returns, so it sees application writes, not TLS records;
//! - opens one connection per exchange (`max_idle_connections(0)`), so ureq's
//!   stale-pooled-socket replay cannot resend a request (replay site R6);
//! - reads the response under the caller's cap into zeroizing chunks.

use maos_domain::ports::io_subsystem::{HttpExchange, IoError};
use maos_domain::ports::mcp::{CallScope, Cancelled, Channel, SocketCloser, SocketReg};
use maos_domain::ports::IoSubsystemPort;
use std::error::Error as _;
use std::fmt;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use ureq::{OrAnyStatus as _, ReadWrite as _, TlsConnector as _};
use zeroize::{Zeroize as _, Zeroizing};

/// The response cap of an unscoped exchange (KMS and the OAuth literal route).
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
/// Size of one chunk of a scoped response.
const CHUNK_BYTES: usize = 64 * 1024;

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
///
/// Story 23-9: [`TimedHttp::scoped`] returns a view bound to one call.
#[derive(Debug, Clone)]
pub struct TimedHttp {
    route: HttpRoute,
    timeouts: Timeouts,
    scoped: Option<ScopedCall>,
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

/// What a scoped view carries: the call, the response cap and the stream it
/// writes to. Propagated by `bind`.
#[derive(Debug, Clone)]
struct ScopedCall {
    scope: CallScope,
    max_response: usize,
    channel: Channel,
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

/// The receipt header a recorded completion binds to. It is read with a
/// cardinality check on every status.
const RECEIPT_HEADER: &str = "x-request-id";

/// The retry-delay header: read with a cardinality check on a 429 only.
const RETRY_AFTER_HEADER: &str = "retry-after";

/// The named response header: the first field, as ever. The receipt header
/// (any status) and `retry-after` (on a 429 only) must occur EXACTLY ONCE and
/// decode, else they are absent (the caller refuses a missing receipt, and a
/// repeated or unreadable retry delay is never trusted; no header text is
/// echoed).
fn selected_header<'r>(response: &'r ureq::Response, name: &str) -> Option<&'r str> {
    let singleton = name.eq_ignore_ascii_case(RECEIPT_HEADER)
        || (response.status() == 429 && name.eq_ignore_ascii_case(RETRY_AFTER_HEADER));
    if singleton {
        let count = response
            .headers_names()
            .iter()
            .filter(|n| n.eq_ignore_ascii_case(name))
            .count();
        return if count == 1 {
            response.header(name)
        } else {
            None
        };
    }
    response.header(name)
}

/// Puts the absolute-deadline socket under every pinned connection. `plain` is
/// set by [`carry_plain`] once the parsed URL is `http`: the exchange is then
/// carried over the same socket without encryption. A scoped exchange also
/// registers the socket with its scope and returns a guarded stream.
struct DeadlineTls {
    tls: Arc<rustls::ClientConfig>,
    plain: Arc<std::sync::atomic::AtomicBool>,
    deadline: Instant,
    io_timeout: Duration,
    scoped: Option<(CallScope, Channel)>,
}

/// A registered socket's closer: a shutdown of a clone of the descriptor, which
/// ends the connection for every holder. No blocking, no locks.
struct ShutdownCloser(TcpStream);

impl SocketCloser for ShutdownCloser {
    fn close(&mut self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

fn cancelled_as_io(_: Cancelled) -> io::Error {
    io::Error::from(io::ErrorKind::TimedOut)
}

impl ureq::TlsConnector for DeadlineTls {
    fn connect(
        &self,
        name: &str,
        io: Box<dyn ureq::ReadWrite>,
    ) -> Result<Box<dyn ureq::ReadWrite>, ureq::Error> {
        // Register the socket before TLS or any request byte: a cancel from now
        // on shuts it down, and a cancel that already happened refuses it (the
        // registry closes it) with a timeout, so nothing is written.
        let registration = match &self.scoped {
            Some((scope, _)) => {
                let clone = io
                    .socket()
                    .ok_or_else(|| io::Error::other("scoped exchange needs a real socket"))?
                    .try_clone()?;
                Some(
                    scope
                        .register_socket(Box::new(ShutdownCloser(clone)))
                        .map_err(cancelled_as_io)?,
                )
            }
            None => None,
        };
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
        let stream: Box<dyn ureq::ReadWrite> =
            if self.plain.load(std::sync::atomic::Ordering::Acquire) {
                socket
            } else {
                self.tls.connect(name, socket)?
            };
        Ok(match (&self.scoped, registration) {
            (Some((scope, channel)), Some(registration)) => Box::new(GuardedStream {
                inner: stream,
                scope: scope.clone(),
                channel: *channel,
                _registration: registration,
            }),
            _ => stream,
        })
    }
}

/// The write guard, **above** TLS. Before every `write` and every `flush` it asks
/// the scope: `Auth` traffic only checks (`check_write`); a `Resource` stream
/// calls `begin_write`, which also sets the sticky may-send marker, but only while
/// a permit is held (the scope decides). An empty `write` or a `flush` counts:
/// conservative, a false positive only inside the armed exchange. The check is
/// not atomic with the syscall; a cancel between them is handled by the socket
/// shutdown. The registration lives as long as the stream and is released with
/// it, at the end of the exchange.
struct GuardedStream {
    inner: Box<dyn ureq::ReadWrite>,
    scope: CallScope,
    channel: Channel,
    _registration: SocketReg,
}

impl GuardedStream {
    fn admit(&self) -> io::Result<()> {
        let admitted = match self.channel {
            Channel::Resource => self.scope.begin_write(Channel::Resource),
            Channel::Auth => self.scope.check_write(Channel::Auth),
        };
        admitted.map_err(cancelled_as_io)
    }
}

impl fmt::Debug for GuardedStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GuardedStream")
            .field("channel", &self.channel)
            .finish_non_exhaustive()
    }
}

impl Read for GuardedStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buffer)
    }
}

impl Write for GuardedStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.admit()?;
        self.inner.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.admit()?;
        self.inner.flush()
    }
}

impl ureq::ReadWrite for GuardedStream {
    fn socket(&self) -> Option<&TcpStream> {
        self.inner.socket()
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
            scoped: None,
        }
    }

    /// OAuth exchanges require an absolute deadline even for literal IPs,
    /// which outbound policy need not bind. KMS keeps its existing unbound agent.
    #[must_use]
    pub fn for_oauth(timeouts: Timeouts) -> Self {
        Self {
            timeouts,
            route: HttpRoute::Literal,
            scoped: None,
        }
    }

    /// A view bound to one call (Story 23-9). Every exchange ends by the scope's
    /// wall, registers its socket with the scope before writing, guards every
    /// write and flush on `channel`, and reads at most `max_response` bytes of
    /// body into zeroizing chunks. `bind` keeps the view. The scoped view always
    /// uses a fresh per-exchange agent with no idle pool: the unbound KMS route
    /// becomes the literal route, whose host names need `bind`.
    #[must_use]
    pub fn scoped(&self, scope: CallScope, max_response: usize, channel: Channel) -> Self {
        Self {
            route: match &self.route {
                HttpRoute::Kms(_) => HttpRoute::Literal,
                other => other.clone(),
            },
            timeouts: self.timeouts,
            scoped: Some(ScopedCall {
                scope,
                max_response,
                channel,
            }),
        }
    }

    /// Test seam: the connect timeout a `POST` exchange started now would use,
    /// the configured connect timeout clamped to the time left on the exchange's
    /// absolute deadline (zero when that has passed).
    #[doc(hidden)]
    #[must_use]
    pub fn effective_connect_timeout(&self) -> Duration {
        self.exchange_deadline(self.timeouts.overall)
            .and_then(|deadline| self.connect_timeout(deadline))
            .unwrap_or(Duration::ZERO)
    }

    /// `min(scope deadline, now + overall)`; the scope's wall is absolute.
    fn exchange_deadline(&self, overall: Duration) -> Result<Instant, IoError> {
        let own = Instant::now()
            .checked_add(overall)
            .ok_or(IoError::Timeout)?;
        Ok(match &self.scoped {
            Some(scoped) => own.min(scoped.scope.deadline()),
            None => own,
        })
    }

    /// The connect timeout, clamped to the wall that remains.
    fn connect_timeout(&self, deadline: Instant) -> Result<Duration, IoError> {
        Ok(self
            .timeouts
            .connect
            .min(time_left(deadline).map_err(|_| IoError::Timeout)?))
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
        let deadline = self.exchange_deadline(overall)?;
        let tls = bound
            .as_ref()
            .map_or_else(|| Arc::clone(&BUNDLED_TLS), |bound| Arc::clone(&bound.tls));
        let plain = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let agent = agent_builder(self.timeouts)
            .try_proxy_from_env(false)
            .max_idle_connections(0)
            .timeout_connect(self.connect_timeout(deadline)?)
            .resolver(move |asked: &str| match &bound {
                Some(bound) if asked == bound.netloc => Ok(bound.addresses.clone()),
                None => asked
                    .parse::<SocketAddr>()
                    .map(|addr| vec![addr])
                    .map_err(io::Error::other),
                // maos-control: outbound_policy
                _ => Err(io::Error::other("outbound_unbound_refused")),
            })
            .tls_connector(Arc::new(DeadlineTls {
                tls,
                plain: Arc::clone(&plain),
                deadline,
                io_timeout: self.timeouts.io,
                scoped: self
                    .scoped
                    .as_ref()
                    .map(|scoped| (scoped.scope.clone(), scoped.channel)),
            }))
            .build();
        let left = time_left(deadline).map_err(|_| IoError::Timeout)?;
        let request = agent.request(method, url).timeout(left);
        Ok((
            carry_plain(&agent, method, request, left, &plain)?,
            Some(deadline),
        ))
    }

    /// A transport failure, read as a timeout once the scope is cancelled: a
    /// cancel ends the exchange by shutting its socket, which ureq reports as a
    /// closed connection.
    fn failed(&self, error: &ureq::Transport) -> IoError {
        match &self.scoped {
            Some(scoped) if scoped.scope.is_cancelled() => IoError::Timeout,
            _ => transport_error(error),
        }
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
        let response = result.map_err(|error| self.failed(&error))?;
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
        let header = selected_header(&response, select(status))
            .map(|value| Zeroizing::new(value.to_owned()));
        let body = self.read_body(response, !(200..=299).contains(&status), deadline)?;
        Ok(HttpExchange {
            status,
            body,
            header: header.map(|mut value| std::mem::take(&mut *value)),
        })
    }

    fn read_body(
        &self,
        response: ureq::Response,
        truncate: bool,
        deadline: Option<Instant>,
    ) -> Result<Vec<u8>, IoError> {
        read_capped(response, truncate, deadline, self.scoped.as_ref())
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

/// One zeroizing chunk of a scoped response. Wiped when it is dropped, on every
/// exit; the `cfg(test)` probe records that the wipe ran over the whole chunk.
struct Chunk {
    bytes: Vec<u8>,
    len: usize,
}

impl Chunk {
    fn new() -> Self {
        Self {
            bytes: vec![0_u8; CHUNK_BYTES],
            len: 0,
        }
    }
}

impl Drop for Chunk {
    fn drop(&mut self) {
        self.bytes.as_mut_slice().zeroize();
        #[cfg(test)]
        tests::record_wiped_chunk(&self.bytes);
    }
}

/// Reads up to `limit + 1` bytes into zeroizing chunks, then copies them into one
/// final `Zeroizing` buffer; the chunks are wiped as they drop, so growth leaves
/// no earlier copy of secret-bearing bytes behind.
fn collect_chunked(reader: &mut impl Read, limit: usize) -> io::Result<Zeroizing<Vec<u8>>> {
    let want = limit.saturating_add(1);
    let mut chunks: Vec<Chunk> = Vec::new();
    let mut total = 0_usize;
    while total < want {
        if chunks.last().map_or(true, |chunk| chunk.len == CHUNK_BYTES) {
            chunks.push(Chunk::new());
        }
        let Some(chunk) = chunks.last_mut() else {
            break;
        };
        let room = (CHUNK_BYTES - chunk.len).min(want - total);
        match reader.read(&mut chunk.bytes[chunk.len..chunk.len + room]) {
            Ok(0) => break,
            Ok(read) => {
                chunk.len += read;
                total += read;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    let mut out = Zeroizing::new(Vec::with_capacity(total));
    for chunk in &chunks {
        out.extend_from_slice(&chunk.bytes[..chunk.len]);
    }
    Ok(out)
}

/// `truncate`: a non-2xx body over the cap is cut so its status survives; a
/// 2xx body over the cap is an error. `scoped` carries the cap and the scope of
/// a scoped view; without it the cap is 64 KiB and the read is one fixed
/// allocation.
fn read_capped(
    response: ureq::Response,
    truncate: bool,
    deadline: Option<Instant>,
    scoped: Option<&ScopedCall>,
) -> Result<Vec<u8>, IoError> {
    let read_failed = |error: &io::Error| {
        if is_timeout(error) || scoped.is_some_and(|scoped| scoped.scope.is_cancelled()) {
            IoError::Timeout
        } else {
            IoError::Decode("response body read failed".to_owned())
        }
    };
    if let Some(scoped) = scoped {
        let limit = scoped.max_response;
        let mut reader = response.into_reader();
        let mut body = collect_chunked(&mut reader, limit).map_err(|e| read_failed(&e))?;
        check_deadline(deadline)?;
        if body.len() > limit {
            if !truncate {
                return Err(IoError::Decode("response exceeds the cap".to_owned()));
            }
            // Wipe the discarded tail before shortening the buffer.
            body[limit..].zeroize();
            body.truncate(limit);
        }
        return Ok(std::mem::take(&mut *body));
    }
    const CAPACITY: usize = MAX_RESPONSE_BYTES + 1;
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
            // A non-2xx answer keeps the bytes read so far: its status survives
            // and the caller classifies by status, never as a decode error.
            Err(_) if truncate => break,
            Err(error) => return Err(read_failed(&error)),
        }
    }
    check_deadline(deadline)?;
    if len > MAX_RESPONSE_BYTES {
        if !truncate {
            return Err(IoError::Decode(
                "response exceeds the 64 KiB cap".to_owned(),
            ));
        }
        // Wipe the discarded tail before shortening the buffer.
        body[MAX_RESPONSE_BYTES..len].zeroize();
        len = MAX_RESPONSE_BYTES;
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
    /// A scoped view stays scoped.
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
            scoped: self.scoped.clone(),
        }))
    }

    fn http_get(&self, url: &str) -> Result<Vec<u8>, IoError> {
        let (response, deadline) =
            self.call("GET", url, self.timeouts.probe, ureq::Request::call)?;
        // `redirects(0)` hands a 3xx back as a response; only 2xx is a result.
        if !(200..=299).contains(&response.status()) {
            return Err(IoError::Transport(format!("status {}", response.status())));
        }
        self.read_body(response, false, deadline)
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

#[cfg(test)]
mod tests {
    use super::*;
    use maos_domain::outbound::{OutboundPolicy, ResolveFailed};
    use maos_domain::ports::mcp::CallId;
    use rustls::pki_types::PrivatePkcs8KeyDer;
    use std::cell::RefCell;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Mutex};

    const NAME: &str = "authorization.maos.test";

    fn response(raw: &[u8]) -> ureq::Response {
        let mut bytes = b"HTTP/1.1 200 OK\r\n".to_vec();
        bytes.extend_from_slice(raw);
        bytes.extend_from_slice(b"\r\nbody");
        String::from_utf8_lossy(&bytes).parse().unwrap()
    }

    #[test]
    fn repeated_non_receipt_headers_keep_first_field_selection() {
        let r = response(b"Mcp-Session-Id: first\r\nMcp-Session-Id: second\r\nWWW-Authenticate: a\r\nWWW-Authenticate: b\r\n");
        assert_eq!(selected_header(&r, "Mcp-Session-Id"), Some("first"));
        assert_eq!(selected_header(&r, "www-authenticate"), Some("a"));
    }

    #[test]
    fn the_receipt_header_must_occur_exactly_once_and_decode() {
        let one = response(b"X-Request-Id: req-1\r\n");
        assert_eq!(selected_header(&one, "x-request-id"), Some("req-1"));
        let two = response(b"X-Request-Id: req-1\r\nx-request-id: req-2\r\n");
        assert_eq!(selected_header(&two, "x-request-id"), None);
        // An unreadable first field plus a valid second is still two fields.
        let mut raw = b"HTTP/1.1 200 OK\r\nX-Request-Id: ".to_vec();
        raw.extend_from_slice(&[0xff, 0xfe]);
        raw.extend_from_slice(b"\r\nX-Request-Id: req-2\r\n\r\nbody");
        let bad: ureq::Response = String::from_utf8_lossy(&raw).parse().unwrap();
        assert_eq!(selected_header(&bad, "x-request-id"), None);
    }

    #[test]
    fn rate_limited_retry_after_has_one_unambiguous_field() {
        let one = "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 7\r\n\r\nbody"
            .parse()
            .unwrap();
        assert_eq!(selected_header(&one, "retry-after"), Some("7"));
        let two = "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 0\r\nretry-after: 60\r\n\r\nbody"
            .parse()
            .unwrap();
        assert_eq!(selected_header(&two, "retry-after"), None);
    }

    thread_local! {
        static WIPED: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
    }

    /// Called by `Chunk::drop` after the wipe: whether every byte is now zero.
    pub(super) fn record_wiped_chunk(bytes: &[u8]) {
        let zero = bytes.iter().all(|byte| *byte == 0);
        WIPED.with(|wiped| wiped.borrow_mut().push(zero));
    }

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

    /// A TLS server config for `name` and the client config that trusts it.
    fn tls_pair(name: &str) -> (Arc<rustls::ServerConfig>, Arc<rustls::ClientConfig>) {
        let rcgen::CertifiedKey { cert, key_pair } =
            rcgen::generate_simple_self_signed(vec![name.to_owned()]).unwrap();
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
        (Arc::new(config), tls_with_roots(roots))
    }

    #[test]
    fn pinned_https_verifies_the_url_name_and_delivers_credentials_only_over_tls() {
        let (config, tls) = tls_pair(NAME);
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
            scoped: None,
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

    // ---- Story 23-9: the write guard, on a recording stream -----------------

    /// What reached the "peer" of a mock stream.
    #[derive(Debug, Clone, Default)]
    struct Peer {
        bytes: Arc<Mutex<Vec<u8>>>,
        writes: Arc<AtomicUsize>,
        flushes: Arc<AtomicUsize>,
    }

    #[derive(Debug)]
    struct Mock {
        peer: Peer,
        fail_write: bool,
    }

    impl Read for Mock {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Ok(0)
        }
    }
    impl Write for Mock {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            self.peer.writes.fetch_add(1, Ordering::SeqCst);
            if self.fail_write {
                return Err(io::Error::from(io::ErrorKind::BrokenPipe));
            }
            self.peer.bytes.lock().unwrap().extend_from_slice(buffer);
            Ok(buffer.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            self.peer.flushes.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }
    impl ureq::ReadWrite for Mock {
        fn socket(&self) -> Option<&TcpStream> {
            None
        }
    }

    struct NoopCloser;
    impl SocketCloser for NoopCloser {
        fn close(&mut self) {}
    }

    fn mutating_scope() -> CallScope {
        CallScope::new(
            Instant::now() + Duration::from_secs(60),
            true,
            CallId::generate(),
        )
    }

    /// Commits the intent and arms: the state in which a Resource write is may-send.
    fn arm(scope: &CallScope) -> maos_domain::ports::mcp::WritePermit {
        scope.begin_intent().unwrap();
        scope.intent_committed();
        scope.arm_write().unwrap()
    }

    fn guarded(scope: &CallScope, channel: Channel, fail_write: bool) -> (GuardedStream, Peer) {
        let peer = Peer::default();
        let registration = scope.register_socket(Box::new(NoopCloser)).unwrap();
        let stream = GuardedStream {
            inner: Box::new(Mock {
                peer: peer.clone(),
                fail_write,
            }),
            scope: scope.clone(),
            channel,
            _registration: registration,
        };
        (stream, peer)
    }

    /// (channel, armed) for every stream kind. Bug caught: a guard that checks
    /// only some channels, or only armed streams, lets a cancelled call write.
    const STREAM_KINDS: [(Channel, bool); 3] = [
        (Channel::Auth, false),
        (Channel::Resource, false),
        (Channel::Resource, true),
    ];

    #[test]
    fn a_cancel_before_a_write_sends_no_byte_on_any_stream_kind() {
        for (channel, armed) in STREAM_KINDS {
            let scope = mutating_scope();
            let _permit = armed.then(|| arm(&scope));
            let (mut stream, peer) = guarded(&scope, channel, false);
            scope.cancel();
            let error = stream.write(b"GET / HTTP/1.1\r\n").unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{channel:?} {armed}");
            assert_eq!(peer.writes.load(Ordering::SeqCst), 0, "{channel:?} {armed}");
            assert!(peer.bytes.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn a_cancel_before_a_flush_flushes_nothing_on_any_stream_kind() {
        // Bug caught: `flush` skipped by the guard drives buffered TLS output (or
        // buffered request bytes) to the peer after the cancel.
        for (channel, armed) in STREAM_KINDS {
            let scope = mutating_scope();
            let _permit = armed.then(|| arm(&scope));
            let (mut stream, peer) = guarded(&scope, channel, false);
            // Before the cancel the write and the flush go through.
            stream.write_all(b"head").unwrap();
            stream.flush().unwrap();
            assert_eq!(peer.flushes.load(Ordering::SeqCst), 1);
            scope.cancel();
            let error = stream.flush().unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{channel:?} {armed}");
            assert_eq!(
                peer.flushes.load(Ordering::SeqCst),
                1,
                "no flush after the cancel: {channel:?} {armed}"
            );
        }
    }

    #[test]
    fn the_marker_is_set_only_by_a_resource_write_or_flush_under_a_permit() {
        // Bug caught: marking on the Auth channel (a token exchange would then read
        // as a possibly-sent write), marking without a permit (a probe would), or
        // marking only on a non-empty write.
        for (channel, armed, expect_after_write) in [
            (Channel::Auth, false, false),
            (Channel::Auth, true, false),
            (Channel::Resource, false, false),
            (Channel::Resource, true, true),
        ] {
            let scope = mutating_scope();
            let _permit = armed.then(|| arm(&scope));
            let (mut stream, _peer) = guarded(&scope, channel, false);
            assert!(!scope.may_have_sent(), "nothing written yet");
            stream.write_all(b"x").unwrap();
            assert_eq!(
                scope.may_have_sent(),
                expect_after_write,
                "{channel:?} {armed}"
            );
            stream.flush().unwrap();
            assert_eq!(
                scope.may_have_sent(),
                expect_after_write,
                "{channel:?} {armed}"
            );
        }
        // An empty write and a lone flush each count under a permit.
        let scope = mutating_scope();
        let _permit = arm(&scope);
        let (mut stream, _peer) = guarded(&scope, Channel::Resource, false);
        assert_eq!(stream.write(b"").unwrap(), 0);
        assert!(
            scope.may_have_sent(),
            "an empty write is a conservative marker"
        );
        let scope = mutating_scope();
        let _permit = arm(&scope);
        let (mut stream, _peer) = guarded(&scope, Channel::Resource, false);
        stream.flush().unwrap();
        assert!(scope.may_have_sent(), "a flush is a conservative marker");
    }

    #[test]
    fn a_failed_header_write_under_a_permit_sets_the_marker_and_delivers_nothing() {
        // Bug caught: marking after the syscall succeeds (a failed write could have
        // reached the peer, so the failure must still read as may-have-sent).
        let scope = mutating_scope();
        let _permit = arm(&scope);
        let (mut stream, peer) = guarded(&scope, Channel::Resource, true);
        let error = stream.write(b"POST / HTTP/1.1\r\n").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
        assert!(scope.may_have_sent(), "the attempt is the marker");
        assert!(
            peer.bytes.lock().unwrap().is_empty(),
            "no byte was delivered"
        );
    }

    #[test]
    fn scoped_chunked_growth_wipes_every_chunk_and_returns_the_bytes() {
        // Bug caught: growth that reallocates one buffer (or drops chunks without a
        // wipe) leaves earlier copies of a secret-bearing body in freed memory.
        WIPED.with(|wiped| wiped.borrow_mut().clear());
        let data: Vec<u8> = (0..(CHUNK_BYTES * 3 + 123))
            .map(|index| (index % 251) as u8 + 1)
            .collect();
        let mut reader = io::Cursor::new(data.clone());
        let out = collect_chunked(&mut reader, data.len() + 10).unwrap();
        assert_eq!(&out[..], &data[..]);
        let wiped = WIPED.with(|wiped| wiped.borrow().clone());
        assert_eq!(wiped.len(), 4, "four chunks were used and dropped");
        assert!(wiped.iter().all(|zero| *zero), "each chunk was wiped whole");
        // The cap reads one byte past the limit so the caller can tell "over".
        WIPED.with(|wiped| wiped.borrow_mut().clear());
        let mut reader = io::Cursor::new(data.clone());
        let out = collect_chunked(&mut reader, CHUNK_BYTES + 5).unwrap();
        assert_eq!(out.len(), CHUNK_BYTES + 6);
        assert_eq!(WIPED.with(|wiped| wiped.borrow().len()), 2);
    }

    // ---- Story 23-9: scoped exchange over TLS -------------------------------

    /// Serves one TLS POST of `7` body bytes and answers `ok`.
    fn serve_tls_once(
        listener: TcpListener,
        config: Arc<rustls::ServerConfig>,
    ) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            let socket = accept(&listener);
            let connection = rustls::ServerConnection::new(config).unwrap();
            let mut stream = BufReader::new(rustls::StreamOwned::new(connection, socket));
            loop {
                let mut line = String::new();
                assert_ne!(stream.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
            }
            let mut body = [0; 7];
            stream.read_exact(&mut body).unwrap();
            stream
                .get_mut()
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .unwrap();
        })
    }

    fn tls_scoped(
        url: &str,
        tls: &Arc<rustls::ClientConfig>,
        scope: &CallScope,
        channel: Channel,
    ) -> TimedHttp {
        let vetted = pinned(url);
        TimedHttp {
            route: HttpRoute::Bound(Arc::new(BoundHttp {
                netloc: format!("{}:{}", vetted.host_str(), vetted.port()),
                addresses: vetted.socket_addrs(),
                tls: Arc::clone(tls),
            })),
            ..TimedHttp::for_oauth(Timeouts::default())
        }
        .scoped(scope.clone(), MAX_RESPONSE_BYTES, channel)
    }

    #[test]
    fn over_tls_the_marker_is_set_only_for_an_armed_resource_exchange() {
        // Bug caught: a guard placed below TLS (on the raw socket) would mark the
        // handshake records, so even an unarmed or Auth exchange would be may-send;
        // a guard that never marks would leave the armed write reading as unsent.
        let (config, tls) = tls_pair(NAME);
        for (channel, armed, expected) in [
            (Channel::Resource, true, true),
            (Channel::Resource, false, false),
            (Channel::Auth, true, false),
        ] {
            let listener = listener();
            let url = format!(
                "https://{NAME}:{}/mcp",
                listener.local_addr().unwrap().port()
            );
            let server = serve_tls_once(listener, Arc::clone(&config));
            let scope = mutating_scope();
            let _permit = armed.then(|| arm(&scope));
            let port = tls_scoped(&url, &tls, &scope, channel);
            assert!(!scope.may_have_sent());
            let answer = port.http_post(&url, b"request", &[]);
            server.join().unwrap();
            assert_eq!(answer.unwrap(), b"ok");
            assert_eq!(scope.may_have_sent(), expected, "{channel:?} armed={armed}");
        }
    }

    #[test]
    fn a_cancelled_scope_refuses_the_tls_socket_before_any_handshake_byte() {
        // Bug caught: registering after the handshake (or after the first write)
        // lets a late-registered socket put a ClientHello on the wire after the
        // cancel.
        let (_config, tls) = tls_pair(NAME);
        let listener = listener();
        let url = format!(
            "https://{NAME}:{}/mcp",
            listener.local_addr().unwrap().port()
        );
        let server = std::thread::spawn(move || {
            let mut socket = accept(&listener);
            let mut received = Vec::new();
            let _ = socket.read_to_end(&mut received);
            received
        });
        let scope = mutating_scope();
        scope.cancel();
        let port = tls_scoped(&url, &tls, &scope, Channel::Resource);
        assert_eq!(port.http_post(&url, b"request", &[]), Err(IoError::Timeout));
        assert!(
            server.join().unwrap().is_empty(),
            "no handshake byte reached the peer"
        );
    }

    #[test]
    fn a_failed_tls_handshake_under_a_permit_leaves_the_marker_unset() {
        // Bug caught (plant c): a guard wrapped around the lower socket, below TLS, would
        // count the ClientHello as a write of the armed Resource stream, so a call that
        // never produced an application byte (the certificate is for another name) would
        // read as may-have-sent instead of NotDispatched.
        let (config, tls) = tls_pair(NAME);
        let listener = listener();
        let port_number = listener.local_addr().unwrap().port();
        let url = format!("https://wrong.maos.test:{port_number}/mcp");
        let server = std::thread::spawn(move || {
            let socket = accept(&listener);
            let connection = rustls::ServerConnection::new(config).unwrap();
            let mut stream = BufReader::new(rustls::StreamOwned::new(connection, socket));
            let mut line = String::new();
            assert!(stream.read_line(&mut line).is_err());
        });
        let scope = mutating_scope();
        let _permit = arm(&scope);
        let port = tls_scoped(&url, &tls, &scope, Channel::Resource);
        assert!(port.http_post(&url, b"request", &[]).is_err());
        server.join().unwrap();
        assert!(!scope.may_have_sent(), "no application byte was written");
    }
}
