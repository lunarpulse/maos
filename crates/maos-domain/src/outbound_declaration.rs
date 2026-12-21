//! Story 35.2 (AD-18, C-3) — endpoint declarations for the outbound policy.
//!
//! An operator declares that one endpoint of one outbound class may answer a private or loopback
//! address: `<class>=<scheme>://<host>:<port>`, for example
//! `provider=http://127.0.0.1:11434` or `mcp=https://mcp.corp.example:8443`. A declaration admits
//! exactly that scheme, host and port in exactly that class (see
//! [`crate::outbound::Allowance`]); it never admits a link-local or reserved answer.
//!
//! This module only parses. It reads no environment and performs no DNS: the Host reads
//! `MAOS_OUTBOUND_PRIVATE` and passes the text in. A refusal names what is wrong with an element
//! and never echoes the element, because an operator may have pasted credentials into a URL.

use crate::outbound::{classify_ip, IpClass};
use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;
use url::{Host, Url};

/// The eleven outbound classes of the contract. A class names a family of consumers that share one
/// policy decision; the Host file and the environment spell it exactly as [`Self::as_str`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OutboundClass {
    Provider,
    Registry,
    Mcp,
    Kms,
    Push,
    Otlp,
    A2a,
    Oidc,
    Siem,
    Cohort,
    WorkerEgress,
}

impl OutboundClass {
    /// Every class, in contract order.
    pub const ALL: [Self; 11] = [
        Self::Provider,
        Self::Registry,
        Self::Mcp,
        Self::Kms,
        Self::Push,
        Self::Otlp,
        Self::A2a,
        Self::Oidc,
        Self::Siem,
        Self::Cohort,
        Self::WorkerEgress,
    ];

    /// The name a declaration and the allow-list use.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Provider => "provider",
            Self::Registry => "registry",
            Self::Mcp => "mcp",
            Self::Kms => "kms",
            Self::Push => "push",
            Self::Otlp => "otlp",
            Self::A2a => "a2a",
            Self::Oidc => "oidc",
            Self::Siem => "siem",
            Self::Cohort => "cohort",
            Self::WorkerEgress => "worker_egress",
        }
    }

    /// The class a name spells, exactly (lower case, no padding).
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|class| class.as_str() == name)
    }

    fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|class| *class == self)
            .unwrap_or_default()
    }
}

impl fmt::Display for OutboundClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The two schemes an endpoint may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scheme {
    Http,
    Https,
}

impl Scheme {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
        }
    }
}

/// One endpoint: scheme, host and port, normalised the way `url::Url` normalises them (a name is
/// lower case and punycode, an IPv4 literal is dotted-quad, an IPv6 literal keeps its brackets).
/// The port is always explicit, including a scheme default.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Endpoint {
    scheme: Scheme,
    host: String,
    port: u16,
}

impl Endpoint {
    #[must_use]
    pub fn scheme(&self) -> Scheme {
        self.scheme
    }

    /// The host as `Url::host_str` spells it (an IPv6 literal with brackets).
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The endpoint a request URL addresses: its scheme, host and scheme-default-aware port. `None`
    /// for a scheme other than http and https, or a URL without a host or port.
    #[must_use]
    pub fn of_url(url: &Url) -> Option<Self> {
        let scheme = match url.scheme() {
            "http" => Scheme::Http,
            "https" => Scheme::Https,
            _ => return None,
        };
        Some(Self {
            scheme,
            host: url.host_str()?.to_owned(),
            port: url.port_or_known_default()?,
        })
    }

    /// Parse `<scheme>://<host>:<port>`.
    ///
    /// # Errors
    /// The first rule the text breaks: a scheme other than http or https; a path, query, userinfo
    /// or fragment; no explicit port; an unparsable host; `http` to anything but a literal
    /// loopback address (`localhost` is a name).
    pub fn parse(text: &str) -> Result<Self, DeclarationErrorKind> {
        use DeclarationErrorKind as E;
        let (scheme_text, rest) = text.split_once("://").ok_or(E::Scheme)?;
        let scheme = if scheme_text.eq_ignore_ascii_case("https") {
            Scheme::Https
        } else if scheme_text.eq_ignore_ascii_case("http") {
            Scheme::Http
        } else {
            return Err(E::Scheme);
        };
        if rest.contains(['/', '?', '#', '@', '\\']) {
            return Err(E::Decorated);
        }
        if rest.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(E::Host);
        }
        let digits = explicit_port(rest).ok_or(E::Port)?;
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(E::Port);
        }
        let port: u16 = digits.parse().map_err(|_| E::Port)?;
        if port == 0 {
            return Err(E::Port);
        }
        let host_text = &rest[..rest.len() - digits.len() - 1];
        let url = Url::parse(&format!("{}://{host_text}:{port}", scheme.as_str()))
            .map_err(|_| E::Host)?;
        let host = url.host().ok_or(E::Host)?;
        if scheme == Scheme::Http {
            let loopback_literal = match &host {
                Host::Ipv4(ip) => classify_ip(IpAddr::V4(*ip)) == IpClass::Loopback,
                Host::Ipv6(ip) => classify_ip(IpAddr::V6(*ip)) == IpClass::Loopback,
                Host::Domain(_) => false,
            };
            if !loopback_literal {
                return Err(E::PlainHttp);
            }
        }
        Ok(Self {
            scheme,
            host: url.host_str().ok_or(E::Host)?.to_owned(),
            port,
        })
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}://{}:{}", self.scheme.as_str(), self.host, self.port)
    }
}

/// The digits after the last `:` of the authority, when that colon is a port separator: not inside
/// an IPv6 literal's brackets, and not part of a bare IPv6 address (which has no brackets and so
/// no way to carry a port).
fn explicit_port(authority: &str) -> Option<&str> {
    if let Some(inner) = authority.strip_prefix('[') {
        let (_, after) = inner.split_once(']')?;
        return after.strip_prefix(':');
    }
    let (host, port) = authority.rsplit_once(':')?;
    if host.contains(':') || host.is_empty() {
        return None;
    }
    Some(port)
}

/// Why a declaration element was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclarationErrorKind {
    /// No element at all: the value is empty, or an element between two commas is.
    Empty,
    /// No `=` between the class and the endpoint.
    Shape,
    /// The class is not one of the eleven.
    Class,
    /// The scheme is not http or https.
    Scheme,
    /// A path, query, userinfo or fragment.
    Decorated,
    /// No explicit, valid port.
    Port,
    /// The host does not parse.
    Host,
    /// `http` to anything but a literal loopback address.
    PlainHttp,
}

impl DeclarationErrorKind {
    fn reason(self) -> &'static str {
        match self {
            Self::Empty => "an element must not be empty",
            Self::Shape => "an element is <class>=<scheme>://<host>:<port>",
            Self::Class => {
                "the class must be one of provider, registry, mcp, kms, push, otlp, a2a, oidc, siem, cohort, worker_egress"
            }
            Self::Scheme => "the scheme must be http or https",
            Self::Decorated => "the endpoint must not carry a path, query, userinfo or fragment",
            Self::Port => "the endpoint needs an explicit port (1 to 65535)",
            Self::Host => "the host does not parse",
            Self::PlainHttp => {
                "http is allowed only to a literal loopback address (127.0.0.1 or [::1]); a name, localhost included, needs https"
            }
        }
    }
}

/// A refused declaration: the rule it broke and, from [`Declarations::parse`], the 1-based position
/// of the element. Never carries the input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeclarationError {
    element: Option<usize>,
    kind: DeclarationErrorKind,
}

impl DeclarationError {
    #[must_use]
    pub fn kind(&self) -> DeclarationErrorKind {
        self.kind
    }

    /// The 1-based position of the refused element in the list, when known.
    #[must_use]
    pub fn element(&self) -> Option<usize> {
        self.element
    }
}

impl fmt::Display for DeclarationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.element {
            Some(position) => write!(f, "element {position}: {}", self.kind.reason()),
            None => f.write_str(self.kind.reason()),
        }
    }
}

impl std::error::Error for DeclarationError {}

/// Parse one element `<class>=<scheme>://<host>:<port>`. Surrounding whitespace is ignored.
///
/// # Errors
/// The rule the element breaks; see [`DeclarationErrorKind`].
pub fn parse_element(element: &str) -> Result<(OutboundClass, Endpoint), DeclarationError> {
    let fail = |kind| DeclarationError {
        element: None,
        kind,
    };
    let element = element.trim();
    if element.is_empty() {
        return Err(fail(DeclarationErrorKind::Empty));
    }
    let (class, endpoint) = element
        .split_once('=')
        .ok_or_else(|| fail(DeclarationErrorKind::Shape))?;
    let class = OutboundClass::parse(class).ok_or_else(|| fail(DeclarationErrorKind::Class))?;
    let endpoint = Endpoint::parse(endpoint).map_err(fail)?;
    Ok((class, endpoint))
}

/// The declared endpoints of every class. The default declares nothing: every class is then held to
/// public https only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declarations {
    by_class: [Arc<[Endpoint]>; 11],
}

impl Default for Declarations {
    fn default() -> Self {
        Self {
            by_class: std::array::from_fn(|_| Arc::from(Vec::new())),
        }
    }
}

impl Declarations {
    /// Parse the comma-joined list `MAOS_OUTBOUND_PRIVATE` (and the Host key, after joining)
    /// carries. A repeated element is one declaration.
    ///
    /// # Errors
    /// An empty value, or the first element that is refused, with its 1-based position.
    pub fn parse(joined: &str) -> Result<Self, DeclarationError> {
        let mut sets: [Vec<Endpoint>; 11] = std::array::from_fn(|_| Vec::new());
        for (index, element) in joined.split(',').enumerate() {
            let (class, endpoint) = parse_element(element).map_err(|mut error| {
                error.element = Some(index + 1);
                error
            })?;
            let set = &mut sets[class.index()];
            if !set.contains(&endpoint) {
                set.push(endpoint);
            }
        }
        Ok(Self {
            by_class: sets.map(Arc::from),
        })
    }

    /// What a class declares; empty when it declares nothing.
    #[must_use]
    pub fn for_class(&self, class: OutboundClass) -> Arc<[Endpoint]> {
        Arc::clone(&self.by_class[class.index()])
    }

    /// Whether `endpoint` is declared for `class`.
    #[must_use]
    pub fn declares(&self, class: OutboundClass, endpoint: &Endpoint) -> bool {
        self.by_class[class.index()].contains(endpoint)
    }

    /// Every `(class, endpoint)` pair, in class then declaration order.
    pub fn iter(&self) -> impl Iterator<Item = (OutboundClass, &Endpoint)> {
        OutboundClass::ALL
            .into_iter()
            .flat_map(|class| self.by_class[class.index()].iter().map(move |e| (class, e)))
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_class.iter().all(|set| set.is_empty())
    }
}
