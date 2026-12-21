//! Admission-time blocking HTTP/TLS leaf; no kernel or asynchronous network stack.
//! Production authenticates both WebPKI transport and an operator-pinned registry.
use crate::server::DeadlineStream;
use maos_domain::outbound::{ResolveFailed, ResolveHost, VettedUrl};
use maos_domain::ports::io_subsystem::{HttpExchange, IoError, IoSubsystemPort};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

pub struct RegistryHttp {
    uri: String,
    url: url::Url,
    security: crate::security::RegistrySecurityConfig,
    exchange_timeout: Duration,
    /// `Some` on a view bound to the addresses the outbound policy vetted for this host name:
    /// the connection goes to exactly those, never to a second lookup's answer.
    pinned: Option<Vec<std::net::SocketAddr>>,
    #[cfg(feature = "tls")]
    tls: Option<std::sync::Arc<rustls::ClientConfig>>,
}

/// Name resolution for the outbound policy, with the registry's own bounded resolver.
pub struct RegistryResolver;

impl ResolveHost for RegistryResolver {
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<std::net::IpAddr>, ResolveFailed> {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        resolve_addresses(host, port, deadline)
            .map(|addresses| addresses.iter().map(std::net::SocketAddr::ip).collect())
            .map_err(|_| ResolveFailed)
    }
}

impl RegistryHttp {
    pub fn new(
        uri: &str,
        security: crate::security::RegistrySecurityConfig,
    ) -> Result<Self, IoError> {
        let url = crate::security::canonical_uri(uri).map_err(IoError::InvalidUrl)?;
        if url.scheme() == "http"
            && (!security.development_http || !crate::security::literal_loopback(&url))
        {
            return Err(IoError::InvalidUrl(
                "HTTP requires explicit development opt-in and literal loopback".into(),
            ));
        }
        if security.uri.as_deref().is_some_and(|bound| bound != uri)
            || (security.signing_pubkey.is_some() && security.uri.as_deref() != Some(uri))
            || (url.scheme() == "https" && security.signing_pubkey.is_none())
        {
            return Err(crate::security::authentication(
                "configured signing key and exact URI binding required",
            ));
        }
        #[cfg(not(feature = "tls"))]
        if url.scheme() == "https" {
            return Err(IoError::InvalidUrl(
                "registry TLS feature is disabled".into(),
            ));
        }
        #[cfg(feature = "tls")]
        let tls = (url.scheme() == "https")
            .then(|| crate::security::client_tls(security.ca_certificate.as_deref()))
            .transpose()
            .map_err(crate::security::authentication)?;
        Ok(Self {
            uri: uri.into(),
            url,
            security,
            exchange_timeout: Duration::from_secs(30),
            pinned: None,
            #[cfg(feature = "tls")]
            tls,
        })
    }
}
impl IoSubsystemPort for RegistryHttp {
    /// One exchange per request on a fresh connection; a 3xx answer is returned as the status and
    /// never followed.
    fn never_follows_redirects(&self) -> bool {
        true
    }

    /// A view of this endpoint that connects only to the vetted addresses (Story 35.2, D-35.2-02).
    fn bind(&self, vetted: &VettedUrl) -> Result<Box<dyn IoSubsystemPort>, IoError> {
        if self.url.host_str() != Some(vetted.host_str())
            || self.url.port_or_known_default() != Some(vetted.port())
        {
            return Err(IoError::InvalidUrl("registry endpoint changed".into()));
        }
        Ok(Box::new(Self {
            uri: vetted.as_str().to_owned(),
            url: self.url.clone(),
            security: self.security.clone(),
            exchange_timeout: self.exchange_timeout,
            pinned: Some(vetted.socket_addrs()),
            #[cfg(feature = "tls")]
            tls: self.tls.clone(),
        }))
    }

    fn http_get(&self, _url: &str) -> Result<Vec<u8>, IoError> {
        Err(IoError::InvalidUrl(
            "registry transport supports POST only".into(),
        ))
    }
    fn http_post(
        &self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
    ) -> Result<Vec<u8>, IoError> {
        let exchange = self.http_post_exchange(url, body, headers, "")?;
        if !(200..300).contains(&exchange.status) {
            return Err(IoError::Transport(format!("HTTP {}", exchange.status)));
        }
        Ok(exchange.body)
    }
    fn http_post_exchange(
        &self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
        response_header: &str,
    ) -> Result<HttpExchange, IoError> {
        if url != self.uri {
            return Err(IoError::InvalidUrl("registry endpoint changed".into()));
        }
        let deadline = std::time::Instant::now() + self.exchange_timeout;
        let authority = &self.url[url::Position::BeforeHost..url::Position::AfterPort];
        let host = self
            .url
            .host_str()
            .ok_or_else(|| IoError::InvalidUrl("missing host".into()))?
            .trim_matches(['[', ']']);
        let port = self
            .url
            .port_or_known_default()
            .ok_or_else(|| IoError::InvalidUrl("missing port".into()))?;
        let path = self.url.path();
        let stream = if let Some(pinned) = &self.pinned {
            connect_addresses(pinned.iter().copied(), deadline)
        } else if let Ok(ip) = host.parse::<std::net::IpAddr>() {
            connect_addresses([std::net::SocketAddr::new(ip, port)], deadline)
        } else {
            connect_addresses(
                resolve_addresses(host, port, deadline).map_err(transport)?,
                deadline,
            )
        }
        .map_err(transport)?;
        let stream = DeadlineStream::new(stream, deadline);
        #[cfg(feature = "tls")]
        let mut stream = if let Some(config) = &self.tls {
            let name = rustls::pki_types::ServerName::try_from(host.to_owned())
                .map_err(crate::security::authentication)?;
            let connection = rustls::ClientConnection::new(config.clone(), name)
                .map_err(crate::security::authentication)?;
            HttpStream::Tls(Box::new(rustls::StreamOwned::new(connection, stream)))
        } else {
            HttpStream::Plain(stream)
        };
        #[cfg(not(feature = "tls"))]
        let mut stream = HttpStream::Plain(stream);
        let nonce = crate::security::nonce()?;
        write!(stream, "POST {path} HTTP/1.1\r\nHost: {authority}\r\nContent-Length: {}\r\nConnection: close\r\n", body.len()).map_err(transport)?;
        write!(
            stream,
            "{}: {}\r\n",
            crate::security::NONCE_HEADER,
            hex::encode(nonce)
        )
        .map_err(transport)?;
        if self.url.scheme() == "http" {
            write!(stream, "{}: true\r\n", crate::security::DEVELOPMENT_HEADER)
                .map_err(transport)?;
        }
        // Legacy direct RPC callers lack Streamable HTTP's normal routing hint.
        if !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("mcp-name"))
            && crate::security::request_route(body)
                .is_ok_and(|route| route.method == "registry.publish")
        {
            stream
                .write_all(b"Mcp-Name: registry.publish\r\n")
                .map_err(transport)?;
        }
        for (name, value) in headers {
            if name.is_empty()
                || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                || value.bytes().any(|b| b.is_ascii_control())
            {
                return Err(IoError::InvalidUrl("invalid HTTP header".into()));
            }
            write!(stream, "{name}: {value}\r\n").map_err(transport)?;
        }
        stream.write_all(b"\r\n").map_err(transport)?;
        stream.write_all(body).map_err(transport)?;
        stream.flush().map_err(transport)?;
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        read_header_line(&mut reader, &mut line)?;
        let status = line
            .split_whitespace()
            .nth(1)
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| IoError::Decode("invalid HTTP status".into()))?;
        let mut length = None;
        let mut header = None;
        let mut signed_response = None;
        let mut header_bytes = line.len();
        loop {
            read_header_line(&mut reader, &mut line)?;
            header_bytes += line.len();
            if header_bytes > 65536 {
                return Err(IoError::Decode("HTTP headers exceed 64 KiB".into()));
            }
            if line == "\r\n" {
                break;
            }
            let (name, value) = line
                .split_once(':')
                .ok_or_else(|| IoError::Decode("invalid HTTP header".into()))?;
            let value = value.trim();
            if name.eq_ignore_ascii_case("content-length") {
                let parsed = value
                    .parse::<usize>()
                    .map_err(|_| IoError::Decode("invalid Content-Length".into()))?;
                if length.replace(parsed).is_some() {
                    return Err(IoError::Decode("duplicate Content-Length".into()));
                }
            }
            if name.eq_ignore_ascii_case("transfer-encoding") {
                return Err(IoError::Decode(
                    "registry requires Content-Length, not transfer encoding".into(),
                ));
            }
            if name.eq_ignore_ascii_case(response_header) {
                header = Some(value.to_owned());
            }
            if name.eq_ignore_ascii_case(crate::security::RESPONSE_HEADER)
                && signed_response.replace(value.to_owned()).is_some()
            {
                return Err(crate::security::authentication("duplicate signed envelope"));
            }
        }
        let length = length.ok_or_else(|| IoError::Decode("missing Content-Length".into()))?;
        if length > 64 * 1024 * 1024 {
            return Err(IoError::Decode("registry response exceeds 64 MiB".into()));
        }
        if !(200..300).contains(&status) && length > 64 * 1024 {
            return Err(IoError::Decode(
                "registry refusal body exceeds 64 KiB".into(),
            ));
        }
        let mut response_body = Vec::new();
        while response_body.len() < length {
            let available = reader.fill_buf().map_err(transport)?;
            let size = available.len().min(length - response_body.len());
            if size == 0 {
                return Err(IoError::Decode("truncated HTTP body".into()));
            }
            response_body.extend_from_slice(&available[..size]);
            reader.consume(size);
        }
        // Refusals have no success envelope; preserve their typed HTTP status.
        if let Some(key) = self
            .security
            .signing_pubkey
            .as_ref()
            .filter(|_| (200..300).contains(&status))
        {
            crate::security::verify_response(
                url,
                nonce,
                body,
                &response_body,
                signed_response.as_deref(),
                key,
            )?;
        }
        Ok(HttpExchange {
            status,
            body: response_body,
            header,
        })
    }
}

enum HttpStream {
    Plain(DeadlineStream),
    #[cfg(feature = "tls")]
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, DeadlineStream>>),
}
impl Read for HttpStream {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(bytes),
            #[cfg(feature = "tls")]
            Self::Tls(stream) => stream.read(bytes),
        }
    }
}
impl Write for HttpStream {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.write(bytes),
            #[cfg(feature = "tls")]
            Self::Tls(stream) => stream.write(bytes),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Plain(stream) => stream.flush(),
            #[cfg(feature = "tls")]
            Self::Tls(stream) => stream.flush(),
        }
    }
}
fn connect_addresses(
    addresses: impl IntoIterator<Item = std::net::SocketAddr>,
    deadline: std::time::Instant,
) -> std::io::Result<TcpStream> {
    let mut last = std::io::Error::new(
        std::io::ErrorKind::AddrNotAvailable,
        "endpoint has no address",
    );
    for address in addresses {
        let Some(remaining) = deadline
            .checked_duration_since(std::time::Instant::now())
            .filter(|d| !d.is_zero())
        else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "registry connect deadline",
            ));
        };
        match TcpStream::connect_timeout(&address, remaining.min(Duration::from_secs(2))) {
            Ok(stream) => return Ok(stream),
            Err(error) => last = error,
        }
    }
    Err(last)
}

fn resolve_addresses(
    host: &str,
    port: u16,
    deadline: std::time::Instant,
) -> std::io::Result<Vec<std::net::SocketAddr>> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    // libc resolution cannot be cancelled. Bound detached resolver ownership,
    // and never let a late resolver retain scheduler/audit/application state.
    static RESOLVERS: AtomicUsize = AtomicUsize::new(0);
    struct Permit;
    impl Drop for Permit {
        fn drop(&mut self) {
            RESOLVERS.fetch_sub(1, Ordering::AcqRel);
        }
    }
    RESOLVERS
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |active| {
            (active < 8).then_some(active + 1)
        })
        .map_err(|_| std::io::Error::other("registry resolver capacity exhausted"))?;
    let permit = Permit;
    let host = host.to_owned();
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("registry-resolve".into())
        .spawn(move || {
            let _permit = permit;
            let result = (host.as_str(), port)
                .to_socket_addrs()
                .map(|addresses| addresses.collect());
            let _ = sender.send(result);
        })?;
    let remaining = deadline
        .checked_duration_since(std::time::Instant::now())
        .ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::TimedOut, "registry DNS deadline")
        })?;
    receiver
        .recv_timeout(remaining)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "registry DNS deadline"))?
}

fn transport(error: std::io::Error) -> IoError {
    IoError::Transport(error.to_string())
}
fn read_header_line(reader: &mut impl BufRead, line: &mut String) -> Result<(), IoError> {
    line.clear();
    let size = reader.take(65537).read_line(line).map_err(transport)?;
    if size == 0 || size > 65536 || !line.ends_with("\r\n") {
        return Err(IoError::Decode("truncated or oversized HTTP header".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn later_resolved_address_is_tried_after_connection_refusal() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let good = listener.local_addr().unwrap();
        let rejected = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
        let stream = connect_addresses(
            [rejected, good],
            std::time::Instant::now() + Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(stream.peer_addr().unwrap(), good);
    }

    fn response_peer(
        status: &str,
        body: &'static [u8],
        drip: bool,
    ) -> (String, std::thread::JoinHandle<()>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let uri = format!("http://{}/mcp", listener.local_addr().unwrap());
        let status = status.to_owned();
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut line = String::new();
            let mut length = 0;
            loop {
                line.clear();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':') {
                    if name.eq_ignore_ascii_case("content-length") {
                        length = value.trim().parse::<usize>().unwrap();
                    }
                }
            }
            let mut request = vec![0; length];
            reader.read_exact(&mut request).unwrap();
            drop(reader);
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            for byte in body {
                if stream.write_all(&[*byte]).is_err() {
                    break;
                }
                if drip {
                    std::thread::sleep(Duration::from_millis(30));
                }
            }
        });
        (uri, worker)
    }
    #[test]
    fn unsigned_http_refusal_preserves_status_p7() {
        let (uri, worker) = response_peer("403 Forbidden", b"", false);
        let client = RegistryHttp::new(
            &uri,
            crate::security::RegistrySecurityConfig {
                uri: Some(uri.clone()),
                signing_pubkey: Some([0x91; 32]),
                development_http: true,
                ..Default::default()
            },
        )
        .unwrap();
        let result = client.http_post_exchange(&uri, b"{}", &[], "");
        worker.join().unwrap();
        assert!(
            matches!(result, Ok(HttpExchange { status: 403, .. })),
            "{result:?}"
        );
    }
    #[test]
    fn drip_response_cannot_extend_exchange_deadline_f4() {
        let (uri, worker) = response_peer("200 OK", b"012345678901234567890123456789", true);
        let mut client = RegistryHttp::new(
            &uri,
            crate::security::RegistrySecurityConfig::development_loopback(),
        )
        .unwrap();
        client.exchange_timeout = Duration::from_millis(200);
        let started = std::time::Instant::now();
        let result = client.http_post_exchange(&uri, b"{}", &[], "");
        let elapsed = started.elapsed();
        worker.join().unwrap();
        assert!(
            result.is_err(),
            "drip feed outlived the total deadline: {elapsed:?}"
        );
        assert!(
            elapsed < Duration::from_secs(1),
            "deadline was not absolute: {elapsed:?}"
        );
    }
}
