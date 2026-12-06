//! I/O Subsystem port trait per architecture §4.4.
//!
//! Provides HTTP and filesystem I/O adapters for Spirits. At v0.1-α
//! this is an internal module (not a supervised service) and declares
//! only the data-movement surface; Story 1b.4 lands the full I/O
//! mediation with per-Spirit bandwidth quotas.

use thiserror::Error;

/// I/O Subsystem — HTTP and filesystem data movement.
///
/// Per §4.4: "The I/O Subsystem is an internal module at v0.1.
/// It becomes a supervised service only if v0.5+ multi-Host
/// topology requires independent I/O task pools."
pub trait IoSubsystemPort: Send + Sync {
    /// Class: data-movement
    ///
    /// Perform an HTTP GET request to the given URL. At v0.1-α this
    /// is a structural placeholder; the actual HTTP client adapter
    /// lands in Story 1b.4.
    fn http_get(&self, url: &str) -> Result<Vec<u8>, IoError>;

    /// Class: data-movement
    ///
    /// Perform an HTTP POST request to the given URL with the given
    /// body and headers. At v0.1-α this is a structural placeholder;
    /// Story 1b.4 implements it for the Anthropic driver.
    fn http_post(
        &self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
    ) -> Result<Vec<u8>, IoError>;

    /// Class: data-movement
    ///
    /// POST returning the full exchange: status, body and the named
    /// response header. A non-2xx status is data, not an error; only a
    /// transport or decode failure is `Err` (Story 18-8 AC4). The default
    /// serves adapters without a wire as a 200 exchange.
    fn http_post_exchange(
        &self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
        _response_header: &str,
    ) -> Result<HttpExchange, IoError> {
        let body = self.http_post(url, body, headers)?;
        Ok(HttpExchange {
            status: 200,
            body,
            header: None,
        })
    }

    /// Class: data-movement
    ///
    /// One POST exchange that selects `response_header` for every status
    /// except 403, where it selects `forbidden_header` from the same
    /// response. The default performs a single `http_post_exchange` and
    /// drops the header on 403 (it never infers another header); an
    /// adapter with a wire overrides it to read `forbidden_header`.
    fn http_post_exchange_with_forbidden_header(
        &self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
        response_header: &str,
        _forbidden_header: &str,
    ) -> Result<HttpExchange, IoError> {
        let mut exchange = self.http_post_exchange(url, body, headers, response_header)?;
        if exchange.status == 403 {
            exchange.header = None;
        }
        Ok(exchange)
    }

    /// Class: data-movement
    ///
    /// Story 23-0b (D-23-0b-02 a): a port bound to one vetted URL. The
    /// returned port connects, for that URL's host and port, only to the
    /// addresses the outbound policy vetted (TLS still names and verifies
    /// the original host) and refuses any other host or port. The default
    /// cannot bind and fails closed (D-23-0b-03 a): it never falls back to
    /// a raw-string request.
    ///
    /// # Errors
    /// `IoError::InvalidUrl("outbound_unbound_refused")` unless overridden.
    fn bind(
        &self,
        _vetted: &crate::outbound::VettedUrl,
    ) -> Result<Box<dyn IoSubsystemPort>, IoError> {
        Err(IoError::InvalidUrl(
            crate::outbound::OutboundRefusal::Unbound.code().to_owned(),
        ))
    }

    /// Class: data-movement
    ///
    /// The no-follow contract. `true` is a declaration that this port NEVER
    /// follows an HTTP redirect: a 3xx comes back as data or an error and no
    /// request is made to its `Location`. `PolicedIo` checks the answer to a
    /// redirect only after the transport returned, so a port that follows
    /// would already have connected to an address the policy never saw;
    /// `PolicedIo::new` and `bind` refuse a port that does not declare it.
    /// The default is `false`.
    fn never_follows_redirects(&self) -> bool {
        false
    }
}

/// One HTTP exchange: status, body, and the requested response header.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpExchange {
    pub status: u16,
    pub body: Vec<u8>,
    pub header: Option<String>,
}

impl std::fmt::Debug for HttpExchange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpExchange")
            .field("status", &self.status)
            .field("body_len", &self.body.len())
            .field("has_header", &self.header.is_some())
            .finish()
    }
}

/// I/O error type for the I/O Subsystem port.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum IoError {
    /// The requested URL is malformed or unsupported.
    #[error("invalid url: {0}")]
    InvalidUrl(String),
    /// The request failed at the transport layer.
    #[error("transport error: {0}")]
    Transport(String),
    /// Network I/O exceeded its deadline.
    #[error("request timed out")]
    Timeout,
    /// The response body could not be decoded.
    #[error("decode error: {0}")]
    Decode(String),
}
