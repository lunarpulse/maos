//! Story 23-0 — the one outbound-endpoint policy (D-23-0-02 A, D-23-1-04 A).
//!
//! Every Epic 23 adapter that dials a URL a server handed MAOS, and Worker
//! egress (D-23-0-03 A), shares this rule: https only, no loopback, link-local,
//! private or reserved destination, no redirect. The module performs no DNS
//! itself (`ResolveHost` is injected), reads no environment and no clock.
//!
//! A refusal is typed by its class and never carries any part of the input.
//! Host names: `PolicedIo` vets every DNS answer once and binds the request to
//! those addresses through `IoSubsystemPort::bind` (Story 23-0b), so a later
//! DNS answer cannot move the connection. A port that cannot bind refuses a
//! name (`outbound_unbound_refused`). Only a port that declares
//! `never_follows_redirects` is wrapped. Literal-IP URLs have nothing to
//! rebind. Worker egress connects to the vetted addresses itself.

use crate::outbound_declaration::{Endpoint, Scheme};
use crate::ports::io_subsystem::{HttpExchange, IoError, IoSubsystemPort};
use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use url::{Host, Url};

/// Destination class of one IP address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpClass {
    /// Public unicast: the only class every policy admits.
    Public,
    /// 127/8, `::1`.
    Loopback,
    /// 169.254/16, fe80::/10 (holds the cloud metadata address).
    LinkLocal,
    /// RFC 1918, fc00::/7.
    Private,
    /// Everything else that is not public: unspecified, multicast, broadcast,
    /// 0/8, 240/4, CGNAT, documentation, benchmarking and other special use.
    Reserved,
}

/// Classify one address. `Public` is exactly Worker egress's former
/// `public_ip` true-set (ADR-061); the rest is partitioned by class.
#[must_use]
pub fn classify_ip(ip: IpAddr) -> IpClass {
    match ip {
        IpAddr::V4(ip) => classify_v4(ip),
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(mapped) => classify_v4(mapped),
            None => classify_v6(ip),
        },
    }
}

fn classify_v4(ip: std::net::Ipv4Addr) -> IpClass {
    let [a, b, _, _] = ip.octets();
    if ip.is_loopback() {
        IpClass::Loopback
    } else if ip.is_link_local() {
        IpClass::LinkLocal
    } else if ip.is_private() {
        IpClass::Private
    } else if !ip.is_multicast()
        && !ip.is_broadcast()
        && !ip.is_unspecified()
        && a != 0
        && a < 240
        && !(a == 100 && (64..=127).contains(&b))
        && !(a == 192 && (b == 0 || b == 2))
        && !(a == 198 && (b == 18 || b == 19 || b == 51))
        && !(a == 203 && b == 0)
    {
        IpClass::Public
    } else {
        IpClass::Reserved
    }
}

fn classify_v6(ip: std::net::Ipv6Addr) -> IpClass {
    let segments = ip.segments();
    if ip.is_loopback() {
        IpClass::Loopback
    } else if segments[0] & 0xffc0 == 0xfe80 {
        IpClass::LinkLocal
    } else if segments[0] & 0xfe00 == 0xfc00 {
        IpClass::Private
    } else if segments[0] & 0xe000 == 0x2000
        && !(segments[0] == 0x2001 && segments[1] < 0x0200)
        && !(segments[0] == 0x2001 && segments[1] == 0x0db8)
        && segments[0] != 0x2002
        && !(segments[0] == 0x3fff && segments[1] & 0xf000 == 0)
    {
        // Only global unicast, minus the special-use blocks inside 2000::/3.
        IpClass::Public
    } else {
        IpClass::Reserved
    }
}

/// Why an outbound destination was refused. One variant per class; no
/// variant carries the input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboundRefusal {
    Http,
    Loopback,
    LinkLocal,
    Private,
    Reserved,
    Redirect,
    Unresolved,
    UrlInvalid,
    /// The inner port cannot bind a host name to the vetted addresses.
    Unbound,
}

// maos-control: outbound_policy
impl OutboundRefusal {
    /// The stable refusal code.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Http => "outbound_http_refused",
            Self::Loopback => "outbound_loopback_refused",
            Self::LinkLocal => "outbound_link_local_refused",
            Self::Private => "outbound_private_refused",
            Self::Reserved => "outbound_reserved_refused",
            Self::Redirect => "outbound_redirect_refused",
            Self::Unresolved => "outbound_unresolved",
            Self::Unbound => "outbound_unbound_refused",
            Self::UrlInvalid => "outbound_url_invalid",
        }
    }
}

/// The transport text of a refused 3xx answer: the redirect code and the status the destination
/// answered with, so a consumer keeps the status without ever receiving the answer (no location,
/// no body). [`redirect_status`] reads it back.
#[must_use]
pub fn redirect_refusal_text(status: u16) -> String {
    format!("{} status {status}", OutboundRefusal::Redirect.code())
}

/// Whether an [`IoError::Transport`](crate::ports::io_subsystem::IoError::Transport) text is a
/// refused redirect, and which status it carries. `Some(Some(status))`: the policed port's
/// [`redirect_refusal_text`], or an adapter's own `status 3XX`; `Some(None)`: the bare redirect
/// code (no status known); `None`: any other text.
#[must_use]
pub fn redirect_status(text: &str) -> Option<Option<u16>> {
    let code = OutboundRefusal::Redirect.code();
    if text == code {
        return Some(None);
    }
    let digits = text
        .strip_prefix(code)
        .and_then(|rest| rest.strip_prefix(" status "))
        .or_else(|| text.strip_prefix("status "))?;
    let status = digits.parse::<u16>().ok().filter(|_| digits.len() == 3)?;
    (300..400).contains(&status).then_some(Some(status))
}

impl fmt::Display for OutboundRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for OutboundRefusal {}

/// The resolver failed or timed out. Carries nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolveFailed;

/// Name resolution, injected so the policy does no DNS of its own.
pub trait ResolveHost: Send + Sync {
    /// Every address the name resolves to.
    ///
    /// # Errors
    /// [`ResolveFailed`] when the lookup fails or exceeds its deadline.
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<IpAddr>, ResolveFailed>;
}

/// Which destinations are admitted. `strict()` admits public https only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutboundPolicy {
    allow_private: bool,
    allow_loopback_http: bool,
}

impl OutboundPolicy {
    /// Public https only.
    #[must_use]
    pub fn strict() -> Self {
        Self {
            allow_private: false,
            allow_loopback_http: false,
        }
    }

    /// Also admit loopback and private (RFC 1918, fc00::/7) destinations.
    /// Link-local and reserved blocks are never admitted.
    #[must_use]
    pub fn allow_private(mut self) -> Self {
        self.allow_private = true;
        self
    }

    /// Also admit a literal loopback address (not a name that resolves to
    /// one), and plain `http` to it. `allow_private` admits loopback by any
    /// route.
    #[must_use]
    pub fn allow_loopback_http(mut self) -> Self {
        self.allow_loopback_http = true;
        self
    }

    fn admit(&self, ip: IpAddr, literal_host: bool) -> Result<(), OutboundRefusal> {
        match classify_ip(ip) {
            IpClass::Public => Ok(()),
            IpClass::Loopback
                if self.allow_private || (self.allow_loopback_http && literal_host) =>
            {
                Ok(())
            }
            IpClass::Loopback => Err(OutboundRefusal::Loopback),
            IpClass::LinkLocal => Err(OutboundRefusal::LinkLocal),
            IpClass::Private if self.allow_private => Ok(()),
            IpClass::Private => Err(OutboundRefusal::Private),
            IpClass::Reserved => Err(OutboundRefusal::Reserved),
        }
    }

    fn vet_host<S: AsRef<str>>(
        &self,
        host: &Host<S>,
        port: u16,
        resolver: &dyn ResolveHost,
    ) -> Result<Vec<IpAddr>, OutboundRefusal> {
        let addresses = match host {
            Host::Ipv4(ip) => vec![IpAddr::V4(*ip)],
            Host::Ipv6(ip) => vec![IpAddr::V6(*ip)],
            Host::Domain(name) => resolver
                .resolve(name.as_ref(), port)
                .map_err(|_| OutboundRefusal::Unresolved)?,
        };
        if addresses.is_empty() {
            return Err(OutboundRefusal::Unresolved);
        }
        // Every answer must pass; a mixed answer fails closed.
        let literal_host = !matches!(host, Host::Domain(_));
        for ip in &addresses {
            self.admit(*ip, literal_host)?;
        }
        Ok(addresses)
    }

    /// Vet a URL a server supplied.
    ///
    /// # Errors
    /// The refusal class of the first check that fails.
    pub fn vet_url(
        &self,
        raw: &str,
        resolver: &dyn ResolveHost,
    ) -> Result<VettedUrl, OutboundRefusal> {
        let url = Url::parse(raw).map_err(|_| OutboundRefusal::UrlInvalid)?;
        self.vet_parsed(url, resolver)
    }

    fn vet_parsed(
        &self,
        url: Url,
        resolver: &dyn ResolveHost,
    ) -> Result<VettedUrl, OutboundRefusal> {
        let https = match url.scheme() {
            "https" => true,
            "http" => false,
            _ => return Err(OutboundRefusal::UrlInvalid),
        };
        let host = url.host().ok_or(OutboundRefusal::UrlInvalid)?;
        let port = url
            .port_or_known_default()
            .ok_or(OutboundRefusal::UrlInvalid)?;
        if !https {
            let loopback_literal = match &host {
                Host::Ipv4(ip) => classify_ip(IpAddr::V4(*ip)) == IpClass::Loopback,
                Host::Ipv6(ip) => classify_ip(IpAddr::V6(*ip)) == IpClass::Loopback,
                Host::Domain(_) => false,
            };
            if !(self.allow_loopback_http && loopback_literal) {
                return Err(OutboundRefusal::Http);
            }
        }
        let addresses = self.vet_host(&host, port, resolver)?;
        Ok(VettedUrl { url, addresses })
    }

    /// Vet a host and port for a non-HTTP TLS sink. The policy applies to the
    /// host class only (D-23-4-02 A). `host` is a name, an IPv4 literal, or an
    /// IPv6 literal with or without brackets.
    ///
    /// # Errors
    /// The refusal class of the first check that fails.
    pub fn vet_host_port(
        &self,
        host: &str,
        port: u16,
        resolver: &dyn ResolveHost,
    ) -> Result<Vec<IpAddr>, OutboundRefusal> {
        let parsed = match Host::parse(host) {
            Ok(parsed) => parsed,
            Err(_) => Host::Ipv6(host.parse().map_err(|_| OutboundRefusal::UrlInvalid)?),
        };
        self.vet_host(&parsed, port, resolver)
    }
}

/// A base policy plus the endpoints an operator declared for one class (Story 35.2, AD-18).
///
/// The base is what the class admits for every endpoint (an existing per-endpoint flag, or
/// strict). A declared endpoint, matched on exactly scheme, host and port, additionally admits
/// private and loopback answers (mixed answers included) and plain `http` to its literal loopback
/// address. The two add up and neither narrows the other. A link-local or reserved answer is
/// refused whatever is declared, and a name over plain `http` is refused (the declaration parser
/// does not accept one).
#[derive(Debug, Clone)]
pub struct Allowance {
    base: OutboundPolicy,
    declared: Arc<[Endpoint]>,
}

impl Allowance {
    #[must_use]
    pub fn new(base: OutboundPolicy, declared: Arc<[Endpoint]>) -> Self {
        Self { base, declared }
    }

    #[must_use]
    pub fn base(&self) -> OutboundPolicy {
        self.base
    }

    /// The endpoints declared for this class.
    #[must_use]
    pub fn declared(&self) -> &[Endpoint] {
        &self.declared
    }

    /// Vet a URL: the base policy, widened for a declared endpoint.
    ///
    /// # Errors
    /// The refusal class of the first check that fails.
    pub fn vet_url(
        &self,
        raw: &str,
        resolver: &dyn ResolveHost,
    ) -> Result<VettedUrl, OutboundRefusal> {
        let url = Url::parse(raw).map_err(|_| OutboundRefusal::UrlInvalid)?;
        let declared = !self.declared.is_empty()
            && Endpoint::of_url(&url).is_some_and(|e| self.declared.contains(&e));
        if declared {
            self.base
                .allow_private()
                .allow_loopback_http()
                .vet_parsed(url, resolver)
        } else {
            self.base.vet_parsed(url, resolver)
        }
    }
}

impl Allowance {
    /// Vet a raw-stream destination (Story 35.3, AD-18): the base policy, widened for a declared
    /// endpoint. `scheme` is the kind of endpoint the class declares (`tls` for `siem` and
    /// `cohort`, `tcp` for `postgres`, `http` or `https` for Worker egress); a declaration
    /// matches only when it names exactly this scheme, host and port. Every answer must pass, a
    /// mixed public and private answer is refused unless the endpoint is declared, and a
    /// link-local or reserved answer is refused whatever is declared.
    ///
    /// `host` is a name, an IPv4 literal, or an IPv6 literal with or without brackets.
    ///
    /// # Errors
    /// The refusal class of the first check that fails.
    pub fn vet_host_port(
        &self,
        scheme: Scheme,
        host: &str,
        port: u16,
        resolver: &dyn ResolveHost,
    ) -> Result<VettedAddrs, OutboundRefusal> {
        let parsed = match Host::parse(host) {
            Ok(parsed) => parsed,
            Err(_) => Host::Ipv6(host.parse().map_err(|_| OutboundRefusal::UrlInvalid)?),
        };
        let declared = !self.declared.is_empty()
            && Endpoint::of_host_port(scheme, host, port)
                .is_some_and(|endpoint| self.declared.contains(&endpoint));
        let policy = if declared {
            self.base.allow_private().allow_loopback_http()
        } else {
            self.base
        };
        let addresses = policy.vet_host(&parsed, port, resolver)?;
        Ok(VettedAddrs {
            addrs: addresses
                .into_iter()
                .map(|ip| SocketAddr::new(ip, port))
                .collect(),
        })
    }
}

/// An [`Allowance`] and the resolver it vets names with: what one raw-stream consumer holds.
#[derive(Clone)]
pub struct StreamPolicy {
    allowance: Allowance,
    resolver: Arc<dyn ResolveHost>,
}

impl fmt::Debug for StreamPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamPolicy")
            .field("allowance", &self.allowance)
            .finish_non_exhaustive()
    }
}

impl StreamPolicy {
    #[must_use]
    pub fn new(allowance: impl Into<Allowance>, resolver: Arc<dyn ResolveHost>) -> Self {
        Self {
            allowance: allowance.into(),
            resolver,
        }
    }

    #[must_use]
    pub fn allowance(&self) -> &Allowance {
        &self.allowance
    }

    /// Resolve (once) and vet `host:port`; see [`Allowance::vet_host_port`].
    ///
    /// # Errors
    /// The refusal class of the first check that fails.
    pub fn vet(
        &self,
        scheme: Scheme,
        host: &str,
        port: u16,
    ) -> Result<VettedAddrs, OutboundRefusal> {
        self.allowance
            .vet_host_port(scheme, host, port, self.resolver.as_ref())
    }
}

/// The addresses of one raw-stream destination after vetting, and the only way to connect to
/// them (AD-18, C-3).
///
/// A value comes only from [`Allowance::vet_host_port`] (or [`StreamPolicy::vet`]); it exposes no
/// address, so no consumer can dial anything else, and it connects only through
/// [`Self::connect_std`], on Unix [`Self::connect_begun`] and, behind the `tokio` feature, [`Self::connect_tokio`]. These
/// methods hold the only raw stream connects of the Host's network crates. All attempts share one
/// deadline; a deadline that passes before or during an attempt ends in
/// [`std::io::ErrorKind::TimedOut`], any other failure in the last attempt's error.
#[derive(Clone, PartialEq, Eq)]
pub struct VettedAddrs {
    addrs: Vec<SocketAddr>,
}

impl fmt::Debug for VettedAddrs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never an address: the type exists so that none can be read back out.
        f.debug_struct("VettedAddrs")
            .field("count", &self.addrs.len())
            .finish()
    }
}

fn timed_out() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::TimedOut, "connect deadline exceeded")
}

#[cfg(unix)]
fn connect_one(
    address: &SocketAddr,
    deadline: Instant,
    begin: &impl Fn(&std::net::TcpStream, &dyn Fn() -> std::io::Result<()>) -> std::io::Result<()>,
) -> std::io::Result<std::net::TcpStream> {
    use rustix::event::{poll, PollFd, PollFlags, Timespec};
    use rustix::io::Errno;
    use rustix::net::{connect, AddressFamily, SocketType};
    let family = match address {
        SocketAddr::V4(_) => AddressFamily::INET,
        SocketAddr::V6(_) => AddressFamily::INET6,
    };
    // In one step where the kernel can: a program started in between would inherit the socket.
    #[cfg(target_os = "linux")]
    let socket = rustix::net::socket_with(
        family,
        SocketType::STREAM,
        rustix::net::SocketFlags::CLOEXEC,
        None,
    )?;
    #[cfg(not(target_os = "linux"))]
    let socket = {
        let socket = rustix::net::socket(family, SocketType::STREAM, None)?;
        rustix::io::fcntl_setfd(&socket, rustix::io::FdFlags::CLOEXEC)?;
        socket
    };
    let stream = std::net::TcpStream::from(socket);
    stream.set_nonblocking(true)?;
    begin(&stream, &|| match connect(&stream, address) {
        Ok(()) | Err(Errno::INPROGRESS) => Ok(()),
        // A signal leaves the attempt going on by itself, as does one already begun.
        Err(Errno::INTR | Errno::ALREADY) => Ok(()),
        Err(error) => Err(error.into()),
    })?;
    loop {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|remaining| *remaining > Duration::ZERO)
            .ok_or_else(timed_out)?;
        let wait = Timespec::try_from(remaining).map_err(|_| timed_out())?;
        let mut ready = [PollFd::new(&stream, PollFlags::OUT)];
        match poll(&mut ready, Some(&wait)) {
            Ok(0) => return Err(timed_out()),
            Ok(_) => break,
            Err(Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
    }
    if let Some(error) = stream.take_error()? {
        return Err(error);
    }
    // Shut down while it connected: ready, without an error and without a peer.
    stream.peer_addr()?;
    stream.set_nonblocking(false)?;
    Ok(stream)
}

impl VettedAddrs {
    /// Connect to the first vetted address that answers before `deadline`.
    ///
    /// # Errors
    /// `TimedOut` when the deadline has passed or an attempt reached it; otherwise the last
    /// attempt's error.
    pub fn connect_std(&self, deadline: Instant) -> std::io::Result<std::net::TcpStream> {
        let mut last = None;
        for address in &self.addrs {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .filter(|remaining| *remaining > Duration::ZERO)
                .ok_or_else(timed_out)?;
            match std::net::TcpStream::connect_timeout(address, remaining) {
                Ok(stream) => return Ok(stream),
                Err(error) => last = Some(error),
            }
        }
        Err(last.unwrap_or_else(timed_out))
    }

    /// [`Self::connect_std`] with the start of every attempt given to `begin`: the attempt's socket, not yet
    /// connected, and what makes the kernel start connecting it, which does not wait. A caller that must not contact an
    /// endpoint after some moment starts the attempt under the lock that decides the moment, and can shut the socket
    /// down while it connects.
    ///
    /// # Errors
    /// As [`Self::connect_std`]; an [`std::io::ErrorKind::Interrupted`] of `begin` ends all attempts.
    #[cfg(unix)]
    pub fn connect_begun(
        &self,
        deadline: Instant,
        begin: impl Fn(&std::net::TcpStream, &dyn Fn() -> std::io::Result<()>) -> std::io::Result<()>,
    ) -> std::io::Result<std::net::TcpStream> {
        let mut last = None;
        for address in &self.addrs {
            if deadline <= Instant::now() {
                return Err(timed_out());
            }
            match connect_one(address, deadline, &begin) {
                Ok(stream) => return Ok(stream),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => return Err(error),
                Err(error) => last = Some(error),
            }
        }
        Err(last.unwrap_or_else(timed_out))
    }

    /// [`Self::connect_std`] for a tokio runtime.
    ///
    /// # Errors
    /// As [`Self::connect_std`].
    #[cfg(feature = "tokio")]
    pub async fn connect_tokio(&self, deadline: Instant) -> std::io::Result<tokio::net::TcpStream> {
        let mut last = None;
        for address in &self.addrs {
            if deadline <= Instant::now() {
                return Err(timed_out());
            }
            let attempt = tokio::time::timeout_at(
                tokio::time::Instant::from_std(deadline),
                tokio::net::TcpStream::connect(address),
            )
            .await;
            match attempt {
                Ok(Ok(stream)) => return Ok(stream),
                Ok(Err(error)) => last = Some(error),
                Err(_) => return Err(timed_out()),
            }
        }
        Err(last.unwrap_or_else(timed_out))
    }
}

impl From<OutboundPolicy> for Allowance {
    fn from(base: OutboundPolicy) -> Self {
        Self::new(base, Arc::from(Vec::new()))
    }
}

/// A URL that passed the policy, with the addresses it was vetted against.
/// `Debug` shows scheme, host and port only: never userinfo, path or query.
#[derive(Clone, PartialEq, Eq)]
pub struct VettedUrl {
    url: Url,
    addresses: Vec<IpAddr>,
}

impl fmt::Debug for VettedUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VettedUrl")
            .field("scheme", &self.url.scheme())
            .field("host", &self.url.host_str())
            .field("port", &self.url.port_or_known_default())
            .field("addresses", &self.addresses)
            .finish()
    }
}

impl VettedUrl {
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.url.as_str()
    }

    #[must_use]
    pub fn addresses(&self) -> &[IpAddr] {
        &self.addresses
    }

    /// True when the host is a DNS name (so the connection can be rebound),
    /// false for an IP literal.
    #[must_use]
    pub fn is_name(&self) -> bool {
        matches!(self.url.host(), Some(Host::Domain(_)))
    }

    /// The host exactly as a connector parses it from the URL (lowercase,
    /// punycode for a name; an IPv6 literal keeps its brackets).
    #[must_use]
    pub fn host_str(&self) -> &str {
        self.url.host_str().unwrap_or_default()
    }

    /// The explicit or scheme-default port; `vet_url` refuses a URL without one.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.url.port_or_known_default().unwrap_or_default()
    }

    /// The vetted addresses paired with the URL's port.
    #[must_use]
    pub fn socket_addrs(&self) -> Vec<SocketAddr> {
        let port = self.port();
        self.addresses
            .iter()
            .map(|ip| SocketAddr::new(*ip, port))
            .collect()
    }
}

/// An [`IoSubsystemPort`] that vets every URL before it delegates. A refused
/// URL never reaches the inner port.
///
/// A host NAME is vetted once (every answer must pass) and the request goes
/// through `inner.bind(&vetted)`: the bound port connects only to the vetted
/// addresses (Story 23-0b), so a second DNS answer cannot move the
/// connection. An inner port that cannot bind refuses a name
/// (`outbound_unbound_refused`); a name is never sent down the raw-string
/// path. A literal-IP URL has nothing to rebind and goes down the raw-string
/// path.
///
/// No-follow contract: the redirect check below runs after the transport
/// returned, so a transport that follows a redirect would already have
/// connected to an unvetted address. `new` refuses an inner port that does
/// not declare [`IoSubsystemPort::never_follows_redirects`], and a bound port
/// is held to the same declaration. A 3xx answer is then refused here for
/// `http_post` and `http_post_exchange` (both read the exchange status);
/// `http_get` returns bytes only, so a GET redirect is refused by the inner
/// adapter (the kernel adapter never follows and fails a non-2xx).
pub struct PolicedIo<P: IoSubsystemPort, R: ResolveHost> {
    inner: P,
    resolver: R,
    allowance: Allowance,
}

impl<P: IoSubsystemPort, R: ResolveHost> PolicedIo<P, R> {
    /// # Errors
    /// `OutboundRefusal::Redirect` when `inner` does not declare
    /// [`IoSubsystemPort::never_follows_redirects`].
    pub fn new(
        inner: P,
        resolver: R,
        allowance: impl Into<Allowance>,
    ) -> Result<Self, OutboundRefusal> {
        if !inner.never_follows_redirects() {
            return Err(OutboundRefusal::Redirect);
        }
        Ok(Self {
            inner,
            resolver,
            allowance: allowance.into(),
        })
    }

    /// Vet `url`, then run `call` on the port that may carry it: the inner
    /// port for a literal IP, a port bound to the vetted addresses for a name.
    fn through<T>(
        &self,
        url: &str,
        call: impl FnOnce(&dyn IoSubsystemPort, &str) -> Result<T, IoError>,
    ) -> Result<T, IoError> {
        let vetted = self
            .allowance
            .vet_url(url, &self.resolver)
            .map_err(|refusal| IoError::InvalidUrl(refusal.code().to_owned()))?;
        if !vetted.is_name() {
            return call(&self.inner, url);
        }
        let bound = self.inner.bind(&vetted)?;
        if !bound.never_follows_redirects() {
            return Err(IoError::InvalidUrl(
                OutboundRefusal::Redirect.code().to_owned(),
            ));
        }
        call(&*bound, vetted.as_str())
    }
}

impl<P: IoSubsystemPort, R: ResolveHost> IoSubsystemPort for PolicedIo<P, R> {
    fn never_follows_redirects(&self) -> bool {
        true
    }

    fn http_get(&self, url: &str) -> Result<Vec<u8>, IoError> {
        self.through(url, |port, url| port.http_get(url))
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
        let exchange = self.through(url, |port, url| {
            port.http_post_exchange(url, body, headers, response_header)
        })?;
        if (300..400).contains(&exchange.status) {
            return Err(IoError::Transport(redirect_refusal_text(exchange.status)));
        }
        Ok(exchange)
    }

    fn http_post_exchange_with_forbidden_header(
        &self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
        response_header: &str,
        forbidden_header: &str,
    ) -> Result<HttpExchange, IoError> {
        let exchange = self.through(url, |port, url| {
            port.http_post_exchange_with_forbidden_header(
                url,
                body,
                headers,
                response_header,
                forbidden_header,
            )
        })?;
        if (300..400).contains(&exchange.status) {
            return Err(IoError::Transport(redirect_refusal_text(exchange.status)));
        }
        Ok(exchange)
    }
}

/// The only HTTP port an outbound consumer constructor accepts (Story 35.2, AD-18): an
/// [`IoSubsystemPort`] that is a [`PolicedIo`]. Its one constructor takes the `PolicedIo`, so a raw
/// adapter, a `TimedHttp` or a bare `Arc<dyn IoSubsystemPort>` cannot be passed where a
/// `PolicedPort` is required. Cloning shares the one policed port.
#[derive(Clone)]
pub struct PolicedPort {
    inner: Arc<dyn IoSubsystemPort>,
}

impl PolicedPort {
    #[must_use]
    pub fn new<P, R>(policed: PolicedIo<P, R>) -> Self
    where
        P: IoSubsystemPort + 'static,
        R: ResolveHost + 'static,
    {
        Self {
            inner: Arc::new(policed),
        }
    }
}

impl fmt::Debug for PolicedPort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PolicedPort")
    }
}

impl IoSubsystemPort for PolicedPort {
    fn http_get(&self, url: &str) -> Result<Vec<u8>, IoError> {
        self.inner.http_get(url)
    }

    fn http_post(
        &self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
    ) -> Result<Vec<u8>, IoError> {
        self.inner.http_post(url, body, headers)
    }

    fn http_post_exchange(
        &self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
        response_header: &str,
    ) -> Result<HttpExchange, IoError> {
        self.inner
            .http_post_exchange(url, body, headers, response_header)
    }

    fn http_post_exchange_with_forbidden_header(
        &self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
        response_header: &str,
        forbidden_header: &str,
    ) -> Result<HttpExchange, IoError> {
        self.inner.http_post_exchange_with_forbidden_header(
            url,
            body,
            headers,
            response_header,
            forbidden_header,
        )
    }

    fn bind(&self, vetted: &VettedUrl) -> Result<Box<dyn IoSubsystemPort>, IoError> {
        self.inner.bind(vetted)
    }

    fn never_follows_redirects(&self) -> bool {
        self.inner.never_follows_redirects()
    }
}

/// Test support: a [`PolicedPort`] over a mock port. Not part of the API: no production crate may
/// use it, and `cargo xtask check-outbound-sites` fails a non-test use (Story 35.2, D-35.2-09).
#[doc(hidden)]
pub mod fixture {
    use super::{
        Allowance, HttpExchange, IoError, IoSubsystemPort, OutboundPolicy, PolicedIo, PolicedPort,
        ResolveFailed, ResolveHost, StreamPolicy, VettedUrl,
    };
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::Arc;

    /// Answers every name with one public address, so the policy lets the mock see the request.
    #[derive(Debug, Clone, Copy)]
    pub struct PublicResolver;

    impl ResolveHost for PublicResolver {
        fn resolve(&self, _host: &str, _port: u16) -> Result<Vec<IpAddr>, ResolveFailed> {
            Ok(vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))])
        }
    }

    /// Answers every name with `127.0.0.1`.
    #[derive(Debug, Clone, Copy)]
    pub struct LoopbackResolver;

    impl ResolveHost for LoopbackResolver {
        fn resolve(&self, _host: &str, _port: u16) -> Result<Vec<IpAddr>, ResolveFailed> {
            Ok(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)])
        }
    }

    /// A raw-stream policy for a test that dials a local fixture: private and loopback answers
    /// are admitted by the base, every name resolves to `127.0.0.1`.
    #[must_use]
    pub fn private_stream_policy() -> StreamPolicy {
        StreamPolicy::new(
            OutboundPolicy::strict().allow_private(),
            Arc::new(LoopbackResolver),
        )
    }

    /// The mock behind a declaration that it never follows a redirect and can bind: `bind` hands
    /// back the same mock, so a host name reaches it exactly as a literal address does.
    struct Declaring(Arc<dyn IoSubsystemPort>);

    /// A mock a test hands over: by value, or already shared (`Arc<Mock>`, `Arc<dyn IoSubsystemPort>`)
    /// because the test keeps a handle to count what reached it.
    pub trait Mock {
        fn shared(self) -> Arc<dyn IoSubsystemPort>;
    }

    impl<P: IoSubsystemPort + 'static> Mock for P {
        fn shared(self) -> Arc<dyn IoSubsystemPort> {
            Arc::new(self)
        }
    }

    impl<P: IoSubsystemPort + ?Sized + 'static> Mock for Arc<P> {
        fn shared(self) -> Arc<dyn IoSubsystemPort> {
            Arc::new(Shared(self))
        }
    }

    struct Shared<P: ?Sized>(Arc<P>);

    impl<P: IoSubsystemPort + ?Sized> IoSubsystemPort for Shared<P> {
        fn http_get(&self, url: &str) -> Result<Vec<u8>, IoError> {
            self.0.http_get(url)
        }

        fn http_post(
            &self,
            url: &str,
            body: &[u8],
            headers: &[(&str, &str)],
        ) -> Result<Vec<u8>, IoError> {
            self.0.http_post(url, body, headers)
        }

        fn http_post_exchange(
            &self,
            url: &str,
            body: &[u8],
            headers: &[(&str, &str)],
            response_header: &str,
        ) -> Result<HttpExchange, IoError> {
            self.0
                .http_post_exchange(url, body, headers, response_header)
        }

        fn http_post_exchange_with_forbidden_header(
            &self,
            url: &str,
            body: &[u8],
            headers: &[(&str, &str)],
            response_header: &str,
            forbidden_header: &str,
        ) -> Result<HttpExchange, IoError> {
            self.0.http_post_exchange_with_forbidden_header(
                url,
                body,
                headers,
                response_header,
                forbidden_header,
            )
        }
    }

    impl IoSubsystemPort for Declaring {
        fn http_get(&self, url: &str) -> Result<Vec<u8>, IoError> {
            self.0.http_get(url)
        }

        fn http_post(
            &self,
            url: &str,
            body: &[u8],
            headers: &[(&str, &str)],
        ) -> Result<Vec<u8>, IoError> {
            self.0.http_post(url, body, headers)
        }

        fn http_post_exchange(
            &self,
            url: &str,
            body: &[u8],
            headers: &[(&str, &str)],
            response_header: &str,
        ) -> Result<HttpExchange, IoError> {
            self.0
                .http_post_exchange(url, body, headers, response_header)
        }

        fn http_post_exchange_with_forbidden_header(
            &self,
            url: &str,
            body: &[u8],
            headers: &[(&str, &str)],
            response_header: &str,
            forbidden_header: &str,
        ) -> Result<HttpExchange, IoError> {
            self.0.http_post_exchange_with_forbidden_header(
                url,
                body,
                headers,
                response_header,
                forbidden_header,
            )
        }

        fn bind(&self, _vetted: &VettedUrl) -> Result<Box<dyn IoSubsystemPort>, IoError> {
            Ok(Box::new(Self(Arc::clone(&self.0))))
        }

        fn never_follows_redirects(&self) -> bool {
            true
        }
    }

    /// `mock` behind a [`PolicedPort`] that admits loopback and private answers and resolves every
    /// name to a public address: the policy is present and in the path, and the mock decides.
    #[must_use]
    pub fn policed(mock: impl Mock) -> PolicedPort {
        policed_with(
            mock,
            PublicResolver,
            OutboundPolicy::strict()
                .allow_private()
                .allow_loopback_http(),
        )
    }

    /// `mock` behind a [`PolicedPort`] with the resolver and allowance a test chooses, for a test
    /// that proves a refusal or an admission.
    ///
    /// # Panics
    /// Never: the wrapper declares it follows no redirect.
    #[must_use]
    pub fn policed_with(
        mock: impl Mock,
        resolver: impl ResolveHost + 'static,
        allowance: impl Into<Allowance>,
    ) -> PolicedPort {
        let inner = Declaring(mock.shared());
        PolicedPort::new(
            PolicedIo::new(inner, resolver, allowance).expect("the wrapper declares no redirects"),
        )
    }
}
