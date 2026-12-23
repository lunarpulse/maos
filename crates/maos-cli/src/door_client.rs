//! Story 16-1 — the operator door's maosctl-side client (T6, D-16-1-A/P).
//!
//! Discovery, in order (AC2): the `MAOS_OPERATOR_HTTP_ENDPOINT` +
//! `MAOS_OPERATOR_BEARER_TOKEN` env pair — BOTH or neither, a half-set pair is
//! a configuration error rather than a partial override — then
//! `<maos_home>/control.json` through
//! `maos_domain::operator_door::ControlFile::load`. That loader already
//! refuses a wider file mode, a foreign owner, an unknown schema version, a
//! non-`tcp://` scheme, a non-loopback endpoint and a malformed token, so
//! this module maps those typed errors instead of re-implementing the checks.
//!
//! Story 35.9 (D-35.9-11 A): `MAOS_OPERATOR_HTTP_ENDPOINT=https://<host>:<port>` ALONE names
//! an off-host door. It needs `MAOS_OPERATOR_CA_FILE` (the server certificate is verified
//! against that CA and nothing else) and an operator assertion; the door bearer is never
//! sent, and a set `MAOS_OPERATOR_BEARER_TOKEN` is a configuration error, all before any
//! connection. Every failure to reach or trust such a door is [`DoorError::Unresponsive`]
//! (exit 69) and never [`DoorError::ConnectRefused`], so the local home-lock probe and the
//! offline child never run for a remote door. `maosctl` is an operator tool outside the Host
//! claim; the TLS client is behind the `tls` feature.
//!
//! NO HTTP CRATE. The wire client is the Story 5.5a hand-rolled
//! `fetch_live_sandbox_report` generalised to GET + POST with a bearer
//! header, an optional body and a `Content-Length`. The read deadline is the
//! route budget + 5 s: the server's own request-read deadline is 5 s
//! (D-16-1-E), so a client that gave up at exactly the budget would race a
//! legitimate handler that was still running.
//!
//! ⚠ The request/response shapes below are DUPLICATED from `maos-control` as
//! plain serde types on purpose: `maos-cli` must not gain a `maos-control`
//! edge — not even a dev edge — because the door adapter links
//! `maos-kernel-core` and `dep_kernel_core_free_test.rs` runs plain
//! `cargo tree -p maos-cli`. The duplication is the cost of the edge ban;
//! the contract tests in `crates/maos-cli/tests/` pin both sides of it.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// Endpoint override; valid only together with [`ENV_TOKEN`].
pub const ENV_ENDPOINT: &str = "MAOS_OPERATOR_HTTP_ENDPOINT";
/// Bearer override; valid only together with [`ENV_ENDPOINT`].
pub const ENV_TOKEN: &str = "MAOS_OPERATOR_BEARER_TOKEN";
/// Optional protected file holding the operator's identity assertion (a compact JWT). Read
/// for EVERY door request and sent as the [`ASSERTION_HEADER`]; the value never enters argv.
pub const ENV_ASSERTION_FILE: &str = "MAOS_OPERATOR_ASSERTION_FILE";
/// The PEM file of the certificate authority an `https://` door's server certificate must chain
/// to (Story 35.9). Required with an https endpoint; unused with a loopback one.
pub const ENV_CA_FILE: &str = "MAOS_OPERATOR_CA_FILE";
/// The single request header carrying the operator's identity assertion, next to the bearer.
pub const ASSERTION_HEADER: &str = "X-Maos-Operator-Assertion";
/// The response header in which the daemon names the authenticated operator.
pub const OPERATOR_HEADER: &str = "X-Maos-Operator";

/// The longest assertion file the reader accepts.
const MAX_ASSERTION_FILE_BYTES: u64 = 16 * 1024;
/// The longest assertion sent in a header: the door caps the whole header section at 16 KiB, so
/// a header-borne assertion leaves room for the bearer and framing headers.
const MAX_ASSERTION_HEADER_BYTES: usize = 12 * 1024;
/// The longest operator label printed from a reply.
const MAX_OPERATOR_LABEL_BYTES: usize = 256;

/// Route budget the server grants a default command (D-16-1-E).
pub const DEFAULT_ROUTE_BUDGET: Duration = Duration::from_secs(10);
/// For load, upgrade, uninstall, pause, resume, pick, revoke-token, CRL import, hot-swap-precheck.
pub const LONG_ROUTE_BUDGET: Duration = Duration::from_secs(30);

/// Hard cap for one operator response, including headers.
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

/// A discovered, validated door: where to connect and what to present.
pub struct DoorConfig {
    pub endpoint: SocketAddr,
    /// The door bearer. EMPTY for an https door (`tls` is `Some`): the bearer never goes off-host.
    pub token: String,
    /// The operator's identity assertion, sent on every request when present.
    pub assertion: Option<OperatorAssertion>,
    /// `Some` for an `https://` door: how to verify its certificate (Story 35.9).
    pub tls: Option<DoorTls>,
}

/// The verified-TLS half of an https door: the server name checked against the certificate, the
/// authority as the operator wrote it (the `Host` header), and a client configuration whose only
/// trust anchors are the operator's CA file.
#[cfg(feature = "tls")]
pub struct DoorTls {
    server_name: rustls::pki_types::ServerName<'static>,
    authority: String,
    /// Every address the host resolved to, in the resolver's order; the TLS name stays the host.
    addrs: Vec<SocketAddr>,
    config: std::sync::Arc<rustls::ClientConfig>,
}

/// A build without the `tls` feature has no https door: the type has no value.
#[cfg(not(feature = "tls"))]
pub enum DoorTls {}

/// The operator's identity assertion: one bounded compact JWT. A credential — `Debug` prints
/// `<redacted>`, there is no `Display`, and the only reader is the explicit [`Self::expose`].
#[derive(Clone, PartialEq, Eq)]
pub struct OperatorAssertion(String);

impl OperatorAssertion {
    /// One token in the compact-JWT alphabet (`A-Z a-z 0-9 . _ -`), no CR/LF or whitespace, at
    /// most [`MAX_ASSERTION_HEADER_BYTES`]. The error never carries the input.
    pub fn parse(text: &str) -> Result<Self, String> {
        let compact_jwt = !text.is_empty()
            && text
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
        if !compact_jwt {
            return Err(
                "the assertion must be one compact JWT (A-Z a-z 0-9 . _ -) and nothing else"
                    .to_owned(),
            );
        }
        if text.len() > MAX_ASSERTION_HEADER_BYTES {
            return Err(format!(
                "the assertion is longer than {MAX_ASSERTION_HEADER_BYTES} bytes"
            ));
        }
        Ok(Self(text.to_owned()))
    }

    /// The assertion text. Hand it to the request writer and nowhere else.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for OperatorAssertion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Read one compact JWT from `path`: a regular file, at most [`MAX_ASSERTION_FILE_BYTES`],
/// not readable by group or others, surrounding whitespace trimmed, the compact-JWT alphabet
/// only. The file is OPENED first (non-blocking where the platform has it, so a FIFO swapped in
/// at the path cannot park the CLI in `open`), and every check (regular file, size cap,
/// permissions) is made on the OPENED descriptor, never on the path, so a swap between a check
/// and the open cannot be read. A symlink is followed (a mounted secret is usually one); what it
/// resolves to must pass the same checks. No error text carries the file's content, and the
/// content is never printed.
pub fn read_assertion_file(path: &std::path::Path) -> Result<String, String> {
    let unreadable =
        |error: std::io::Error| format!("cannot read the assertion file: {}", error.kind());
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
    }
    let file = options.open(path).map_err(unreadable)?;
    let meta = file.metadata().map_err(unreadable)?;
    if !meta.is_file() {
        return Err("the assertion file is not a regular file".to_owned());
    }
    if meta.len() > MAX_ASSERTION_FILE_BYTES {
        return Err(format!(
            "the assertion file is larger than {MAX_ASSERTION_FILE_BYTES} bytes"
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(
                "the assertion file is readable by group or others; restrict it with chmod 600"
                    .to_owned(),
            );
        }
    }
    let mut bytes = Vec::new();
    file.take(MAX_ASSERTION_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if bytes.len() as u64 > MAX_ASSERTION_FILE_BYTES {
        return Err(format!(
            "the assertion file is larger than {MAX_ASSERTION_FILE_BYTES} bytes"
        ));
    }
    let text =
        String::from_utf8(bytes).map_err(|_| "the assertion file is not UTF-8 text".to_owned())?;
    let text = text.trim();
    if text.is_empty()
        || !text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(
            "the assertion file must hold one compact JWT (A-Z a-z 0-9 . _ -) and nothing else"
                .to_owned(),
        );
    }
    Ok(text.to_owned())
}

/// Read `path` into a header-sized [`OperatorAssertion`].
pub fn load_assertion(path: &std::path::Path) -> Result<OperatorAssertion, String> {
    OperatorAssertion::parse(&read_assertion_file(path)?)
}

/// The one assertion for this process from its sources: the explicit `--assertion-file`
/// (`flag`, already loaded) and [`ENV_ASSERTION_FILE`]. Both set and different is an ambiguity
/// and is refused rather than resolved by a precedence rule; both set and identical is one
/// input.
pub fn resolve_assertion(
    flag: Option<&OperatorAssertion>,
) -> Result<Option<OperatorAssertion>, DoorError> {
    let from_env =
        match std::env::var_os(ENV_ASSERTION_FILE) {
            None => None,
            Some(value) if value.is_empty() => None,
            Some(value) => Some(load_assertion(std::path::Path::new(&value)).map_err(
                |reason| DoorError::Config(format!("maos: {ENV_ASSERTION_FILE}: {reason}")),
            )?),
        };
    match (flag, from_env) {
        (Some(flag), Some(env)) if *flag != env => Err(DoorError::Config(format!(
            "maos: --assertion-file and {ENV_ASSERTION_FILE} name different assertions — \
             set only one"
        ))),
        (Some(flag), _) => Ok(Some(flag.clone())),
        (None, env) => Ok(env),
    }
}

/// Every way reaching the door can fail BEFORE a status comes back.
/// The D-16-1-P exit codes are applied by [`map_error`]; statuses (including
/// 401 and the 503 family) are [`Response`]s handled by [`map_response`].
pub enum DoorError {
    /// Neither the env pair nor `control.json` configured. Exit 78, naming
    /// `maos init`.
    NotInitialized(String),
    /// A door IS configured but unusable: a half-set env pair, or a
    /// `control.json` whose mode/owner/version/scheme/token failed
    /// validation. Exit 78 — `ControlFileError`'s Display already names the
    /// file and the offending field (e.g. the mode to `chmod`).
    Config(String),
    /// The OS refused the connect. The branch point of the whole routing
    /// decision: durable verbs fall back to the offline child, door-class
    /// verbs run the home-lock probe.
    ConnectRefused,
    /// Connected but no well-formed HTTP came back. Exit 69
    /// `DoorUnresponsive`, and NEVER the offline arm (a wedged daemon is
    /// precisely when the offline arm must not run).
    Unresponsive(String),
}

/// One door response, body still raw bytes.
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
    /// The operator label the daemon reported in [`OPERATOR_HEADER`] (printable ASCII, bounded);
    /// `None` when absent, repeated, malformed, or when it would echo a credential.
    pub operator: Option<String>,
}

impl Response {
    fn parse(raw: &[u8]) -> Result<Response, DoorError> {
        let (head, body) = raw
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .map(|offset| (&raw[..offset], &raw[offset + 4..]))
            .ok_or_else(|| DoorError::Unresponsive("no header terminator".to_owned()))?;
        let head = std::str::from_utf8(head)
            .map_err(|_| DoorError::Unresponsive("response header is not UTF-8".to_owned()))?;
        let mut lines = head.split("\r\n");
        let mut status_parts = lines.next().unwrap_or_default().split_ascii_whitespace();
        let version = status_parts
            .next()
            .ok_or_else(|| DoorError::Unresponsive("no HTTP version".to_owned()))?;
        if !matches!(version, "HTTP/1.0" | "HTTP/1.1") {
            return Err(DoorError::Unresponsive(format!(
                "unsupported HTTP version {version:?}"
            )));
        }
        let status = status_parts
            .next()
            .ok_or_else(|| DoorError::Unresponsive("no status code".to_owned()))?
            .parse::<u16>()
            .map_err(|_| DoorError::Unresponsive("status is not a number".to_owned()))?;
        if status_parts.next().is_none() {
            return Err(DoorError::Unresponsive(
                "malformed HTTP status line".to_owned(),
            ));
        }
        let mut content_length = None;
        let mut operator: Option<String> = None;
        let mut operator_seen = 0_usize;
        for line in lines {
            let (name, value) = line
                .split_once(':')
                .ok_or_else(|| DoorError::Unresponsive("malformed response header".to_owned()))?;
            if name.eq_ignore_ascii_case("transfer-encoding") {
                return Err(DoorError::Unresponsive(
                    "chunked response framing is unsupported".to_owned(),
                ));
            }
            if name.eq_ignore_ascii_case(OPERATOR_HEADER) {
                operator_seen += 1;
                let value = value.trim();
                operator = (!value.is_empty()
                    && value.len() <= MAX_OPERATOR_LABEL_BYTES
                    && value.bytes().all(|byte| (0x20..=0x7e).contains(&byte)))
                .then(|| value.to_owned());
            }
            if name.eq_ignore_ascii_case("content-length") {
                if content_length.is_some() {
                    return Err(DoorError::Unresponsive(
                        "duplicate Content-Length".to_owned(),
                    ));
                }
                content_length =
                    Some(value.trim().parse::<usize>().map_err(|_| {
                        DoorError::Unresponsive("invalid Content-Length".to_owned())
                    })?);
            }
        }
        if operator_seen > 1 {
            operator = None;
        }
        let declared = content_length
            .ok_or_else(|| DoorError::Unresponsive("missing Content-Length".to_owned()))?;
        if declared != body.len() {
            return Err(DoorError::Unresponsive(format!(
                "truncated response body: declared {declared} bytes, received {}",
                body.len()
            )));
        }
        serde_json::from_slice::<serde_json::Value>(body).map_err(|error| {
            DoorError::Unresponsive(format!("response body is not JSON: {error}"))
        })?;
        Ok(Response {
            status,
            body: body.to_vec(),
            operator,
        })
    }

    /// `(code, detail)` from a fixed-body or typed error body. Fixed bodies
    /// carry only `{"error":<code>}`; typed outcomes add `detail`.
    pub fn error_parts(&self) -> (String, String) {
        let parsed: serde_json::Value =
            serde_json::from_slice(&self.body).unwrap_or(serde_json::Value::Null); // xtask-serde-allow: foreign door body on an error-reporting path; a non-JSON body is expected input and Null is the documented sentinel, so propagating would replace the real error with a parse error
        let code = parsed
            .get("error")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("unknown")
            .to_owned();
        let detail = parsed
            .get("detail")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_owned();
        (code, detail)
    }

    /// The 200 body as JSON (Null when it is not — callers that only look for
    /// `terminal_code` treat Null as "no terminal code").
    pub fn body_json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or(serde_json::Value::Null) // xtask-serde-allow: same fail-soft as error_parts; the doc comment above states callers treat Null as no terminal code
    }
}

/// Discover the door: env pair (both-or-neither) → `control.json`, plus the operator assertion
/// from [`ENV_ASSERTION_FILE`].
pub fn resolve_door() -> Result<DoorConfig, DoorError> {
    resolve_door_with(None)
}

/// [`resolve_door`] with an explicit, already-loaded `--assertion-file` assertion; a different
/// one in [`ENV_ASSERTION_FILE`] is refused.
pub fn resolve_door_with(flag: Option<&OperatorAssertion>) -> Result<DoorConfig, DoorError> {
    let mut config = resolve_endpoint()?;
    config.assertion = resolve_assertion(flag)?;
    if config.tls.is_some() && config.assertion.is_none() {
        return Err(DoorError::Config(format!(
            "maos: an https door takes an operator assertion as its only credential; set \
             {ENV_ASSERTION_FILE} or pass --assertion-file"
        )));
    }
    Ok(config)
}

/// The https door's refusals that need no TLS library: the bearer rule and the shape of the
/// endpoint, so the same error text holds with and without the `tls` feature.
fn https_refusal_before_tls(token_set: bool) -> Result<(), DoorError> {
    if token_set {
        return Err(DoorError::Config(format!(
            "maos: {ENV_TOKEN} is set together with the https endpoint {ENV_ENDPOINT}; the door \
             bearer is never sent off-host — unset it and authenticate with an operator \
             assertion ({ENV_ASSERTION_FILE})"
        )));
    }
    Ok(())
}

/// `https://<host>:<port>` split into host (no brackets) and a nonzero port. No userinfo, path,
/// query or fragment.
#[cfg(feature = "tls")]
fn parse_https_authority(endpoint: &str) -> Result<(String, u16), String> {
    let authority = endpoint
        .strip_prefix("https://")
        .ok_or_else(|| "not an https:// endpoint".to_owned())?;
    if authority.contains(['/', '@', '?', '#']) {
        return Err("expected https://<host>:<port> with no userinfo, path or query".to_owned());
    }
    let (host, port) = match authority.strip_prefix('[') {
        Some(rest) => rest
            .split_once("]:")
            .ok_or_else(|| "a bracketed host needs a port: https://[<ip>]:<port>".to_owned())?,
        None => authority
            .rsplit_once(':')
            .ok_or_else(|| "the https endpoint needs a port: https://<host>:<port>".to_owned())?,
    };
    if host.is_empty() {
        return Err("the https endpoint names no host".to_owned());
    }
    let port: u16 = port
        .parse()
        .map_err(|_| "the https endpoint port is not a number".to_owned())?;
    if port == 0 {
        return Err("operator door port zero is not connectable".to_owned());
    }
    Ok((host.to_owned(), port))
}

/// The most addresses one https door name is tried at.
#[cfg(feature = "tls")]
const MAX_DOOR_ADDRS: usize = 8;

/// The addresses the https door may connect to: an IP literal as written, a name through the
/// operating system's resolver (every answer, in order, de-duplicated, at most
/// [`MAX_DOOR_ADDRS`]).
#[cfg(feature = "tls")]
fn resolve_remote_host(host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
    use std::net::ToSocketAddrs as _;
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return Ok(vec![SocketAddr::new(ip, port)]);
    }
    let mut addrs: Vec<SocketAddr> = Vec::new();
    for addr in (host, port)
        .to_socket_addrs()
        .map_err(|error| format!("cannot resolve {host:?}: {error}"))?
    {
        if !addrs.contains(&addr) && addrs.len() < MAX_DOOR_ADDRS {
            addrs.push(addr);
        }
    }
    if addrs.is_empty() {
        return Err(format!("{host:?} resolved to no address"));
    }
    Ok(addrs)
}

/// Connect to the first of `addrs` that answers: each attempt gets at most `per_attempt`, and the
/// whole walk at most `total`. The error is the last attempt's.
///
/// # Errors
/// No address answered within the budget (or `addrs` is empty).
pub fn connect_any(
    addrs: &[SocketAddr],
    per_attempt: Duration,
    total: Duration,
) -> std::io::Result<TcpStream> {
    let deadline = Instant::now() + total;
    let mut last = std::io::Error::new(std::io::ErrorKind::NotFound, "no address to connect to");
    for addr in addrs {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "the connect budget is spent",
            ));
        }
        match TcpStream::connect_timeout(addr, per_attempt.min(left)) {
            Ok(stream) => return Ok(stream),
            Err(error) => last = error,
        }
    }
    Err(last)
}

#[cfg(not(feature = "tls"))]
fn resolve_https(
    _endpoint: &str,
    token_set: bool,
    _ca_file: Option<String>,
) -> Result<DoorConfig, DoorError> {
    https_refusal_before_tls(token_set)?;
    Err(DoorError::Config(format!(
        "maos: {ENV_ENDPOINT} names an https door, but this build of maosctl has no TLS \
         support (built without the `tls` feature)"
    )))
}

#[cfg(feature = "tls")]
fn resolve_https(
    endpoint: &str,
    token_set: bool,
    ca_file: Option<String>,
) -> Result<DoorConfig, DoorError> {
    https_refusal_before_tls(token_set)?;
    let refuse = |detail: String| {
        DoorError::Config(format!("maos: {ENV_ENDPOINT} is {endpoint:?}: {detail}"))
    };
    let (host, port) = parse_https_authority(endpoint).map_err(refuse)?;
    let ca_path = ca_file.ok_or_else(|| {
        refuse(format!(
            "an https door needs {ENV_CA_FILE}, the CA its certificate must chain to"
        ))
    })?;
    let config = tls_client_config(std::path::Path::new(&ca_path))
        .map_err(|reason| DoorError::Config(format!("maos: {ENV_CA_FILE}: {reason}")))?;
    let server_name = rustls::pki_types::ServerName::try_from(host.clone())
        .map_err(|_| refuse("the host is neither a DNS name nor an IP address".to_owned()))?;
    let addrs = resolve_remote_host(&host, port).map_err(refuse)?;
    Ok(DoorConfig {
        endpoint: addrs[0],
        token: String::new(),
        assertion: None,
        tls: Some(DoorTls {
            server_name,
            authority: endpoint["https://".len()..].to_owned(),
            addrs,
            config: std::sync::Arc::new(config),
        }),
    })
}

/// The longest CA file read.
#[cfg(feature = "tls")]
const MAX_CA_FILE_BYTES: u64 = 1024 * 1024;

/// A rustls client configuration trusting exactly the certificates in `path`: ring, TLS 1.3 and
/// 1.2, ALPN `http/1.1`, no client certificate. The error never carries file content.
#[cfg(feature = "tls")]
fn tls_client_config(path: &std::path::Path) -> Result<rustls::ClientConfig, String> {
    use rustls::pki_types::{pem::PemObject as _, CertificateDer};
    let unreadable =
        |error: std::io::Error| format!("cannot read {}: {}", path.display(), error.kind());
    let meta = std::fs::metadata(path).map_err(unreadable)?;
    if !meta.is_file() || meta.len() > MAX_CA_FILE_BYTES {
        return Err(format!(
            "{} is not a regular file of at most {MAX_CA_FILE_BYTES} bytes",
            path.display()
        ));
    }
    let bytes = std::fs::read(path).map_err(unreadable)?;
    let mut roots = rustls::RootCertStore::empty();
    for certificate in CertificateDer::pem_slice_iter(&bytes) {
        let certificate = certificate
            .map_err(|_| format!("{} holds a malformed PEM certificate", path.display()))?;
        roots.add(certificate).map_err(|_| {
            format!(
                "{} holds a certificate that is not usable as a CA",
                path.display()
            )
        })?;
    }
    if roots.is_empty() {
        return Err(format!("{} holds no certificate", path.display()));
    }
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(|error| format!("TLS configuration: {error}"))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
}

fn resolve_endpoint() -> Result<DoorConfig, DoorError> {
    let read_override = |name: &str| -> Result<Option<String>, DoorError> {
        match std::env::var_os(name) {
            None => Ok(None),
            Some(value) if value.is_empty() => Ok(None),
            Some(value) => value.into_string().map(Some).map_err(|_| {
                DoorError::Config(format!("maos: {name} is present but is not valid UTF-8"))
            }),
        }
    };
    let endpoint = read_override(ENV_ENDPOINT)?;
    let token = read_override(ENV_TOKEN)?;
    if let Some(endpoint) = endpoint.as_deref().filter(|e| e.starts_with("https://")) {
        return resolve_https(endpoint, token.is_some(), read_override(ENV_CA_FILE)?);
    }
    match (endpoint, token) {
        (Some(endpoint), Some(token)) => {
            let address = parse_loopback_endpoint(&endpoint).map_err(|detail| {
                DoorError::Config(format!("maos: {ENV_ENDPOINT} is {endpoint:?}: {detail}"))
            })?;
            Ok(DoorConfig {
                endpoint: address,
                token,
                assertion: None,
                tls: None,
            })
        }
        (Some(_), None) | (None, Some(_)) => Err(DoorError::Config(format!(
            "maos: {ENV_ENDPOINT} and {ENV_TOKEN} must be set together — \
             set both, or unset both to discover the door from <home>/control.json"
        ))),
        (None, None) => from_control_file(),
    }
}

fn from_control_file() -> Result<DoorConfig, DoorError> {
    use maos_domain::operator_door::{control_file_path, maos_home, ControlFile};
    let home = maos_home()
        .map_err(|error| DoorError::Config(error.to_string()))?
        .ok_or_else(|| {
            DoorError::NotInitialized(
                "maos: no operator door configured — neither MAOS_HOME nor HOME is set; \
                 set HOME and run `maos init`"
                    .to_owned(),
            )
        })?;
    let path = control_file_path(&home);
    let control = ControlFile::load(&path).map_err(|error| {
        if error.is_missing() {
            DoorError::NotInitialized(error.to_string())
        } else {
            DoorError::Config(error.to_string())
        }
    })?;
    let endpoint = control
        .endpoint_addr()
        .map_err(|error| DoorError::Config(error.to_string()))?;
    Ok(DoorConfig {
        endpoint,
        token: control.token,
        assertion: None,
        tls: None,
    })
}

/// The loopback endpoint rule every door address must pass (the HEAD sandbox
/// client's rule, now shared by the env override and `control.json`). A bare
/// `SocketAddr` or either scheme prefix is accepted; the address must be
/// loopback because the door's whole authorization boundary is the bearer
/// token on a host-local socket, never network position.
fn parse_loopback_endpoint(endpoint: &str) -> Result<SocketAddr, String> {
    let authority = endpoint
        .strip_prefix("http://")
        .or_else(|| endpoint.strip_prefix("tcp://"))
        .unwrap_or(endpoint);
    let address: SocketAddr = authority
        .parse()
        .map_err(|error: std::net::AddrParseError| format!("not a SocketAddr: {error}"))?;
    if !address.ip().is_loopback() {
        return Err("the operator door is loopback-only".to_owned());
    }
    if address.port() == 0 {
        return Err("operator door port zero is not connectable".to_owned());
    }
    Ok(address)
}

/// One door exchange: connect, send, read the whole response.
///
/// `Content-Length` is sent for EVERY method — the server answers 411 to a
/// POST without one, so `pause`-style body-less POSTs must still declare
/// zero. `Connection: close` keeps read-to-EOF framing honest without a
/// chunked parser; the server closes after one response. Connect timeout 2 s
/// (the HEAD sandbox rule); read deadline = budget + 5 s (see module doc).
pub fn exchange(
    config: &DoorConfig,
    method: &str,
    path: &str,
    body: Option<(&str, &[u8])>,
    budget: Duration,
) -> Result<Response, DoorError> {
    let read_budget = budget + Duration::from_secs(5);
    let deadline = Instant::now() + read_budget;
    if config.tls.is_some() && (!config.token.is_empty() || config.assertion.is_none()) {
        // The https door's only credential is the assertion; a bearer never goes off-host.
        return Err(DoorError::Config(
            "maos: an https door takes an operator assertion and no bearer".to_owned(),
        ));
    }
    let stream = match &config.tls {
        None => TcpStream::connect_timeout(&config.endpoint, Duration::from_secs(2)).map_err(
            |error| {
                if error.kind() == std::io::ErrorKind::ConnectionRefused {
                    DoorError::ConnectRefused
                } else {
                    DoorError::Unresponsive(error.to_string())
                }
            },
        )?,
        Some(tls) => connect_any(
            tls_addrs(tls),
            Duration::from_secs(2),
            REMOTE_CONNECT_BUDGET,
        )
        .map_err(|error| DoorError::Unresponsive(format!("remote door unreachable: {error}")))?,
    };
    let mut request = match &config.tls {
        None => format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\n",
            config.endpoint, config.token,
        ),
        Some(tls) => format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\n",
            tls_authority(tls)
        ),
    };
    if let Some(assertion) = &config.assertion {
        request.push_str(&format!("{ASSERTION_HEADER}: {}\r\n", assertion.expose()));
    }
    request.push_str("Connection: close\r\n");
    match body {
        Some((content_type, bytes)) => {
            request.push_str(&format!(
                "Content-Type: {content_type}\r\nContent-Length: {}\r\n\r\n",
                bytes.len()
            ));
        }
        None => {
            request.push_str("Content-Length: 0\r\n\r\n");
        }
    }
    let mut wire = request.into_bytes();
    if let Some((_, bytes)) = body {
        wire.extend_from_slice(bytes);
    }
    let raw = match &config.tls {
        None => {
            let mut stream = stream;
            round_trip(&mut stream, &wire, deadline, read_budget)?
        }
        Some(tls) => {
            let mut stream = tls_stream(tls, stream, deadline)?;
            round_trip(&mut stream, &wire, deadline, read_budget)?
        }
    };
    let mut response = Response::parse(&raw)?;
    // A label that would echo a credential is never shown.
    if let Some(label) = &response.operator {
        let echoes = |secret: &str| !secret.is_empty() && label.contains(secret);
        if echoes(&config.token)
            || config
                .assertion
                .as_ref()
                .is_some_and(|a| echoes(a.expose()))
        {
            response.operator = None;
        }
    }
    if response.status == 200 {
        print_operator_label(&response);
    }
    Ok(response)
}

/// A byte stream the exchange can bound by a read deadline: the loopback socket, or the TLS
/// session over one.
trait Wire: Read + Write {
    fn set_read_deadline(&self, remaining: Duration) -> std::io::Result<()>;
}

impl Wire for TcpStream {
    fn set_read_deadline(&self, remaining: Duration) -> std::io::Result<()> {
        self.set_read_timeout(Some(remaining))
    }
}

#[cfg(feature = "tls")]
type TlsStream = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

#[cfg(feature = "tls")]
impl Wire for TlsStream {
    fn set_read_deadline(&self, remaining: Duration) -> std::io::Result<()> {
        self.sock.set_read_timeout(Some(remaining))
    }
}

/// Without the `tls` feature no `DoorTls` value exists, so these are never called.
#[cfg(not(feature = "tls"))]
type TlsStream = TcpStream;

/// The whole walk over an https door's addresses.
const REMOTE_CONNECT_BUDGET: Duration = Duration::from_secs(6);

#[cfg(not(feature = "tls"))]
fn tls_addrs(tls: &DoorTls) -> &[SocketAddr] {
    match *tls {}
}

#[cfg(feature = "tls")]
fn tls_addrs(tls: &DoorTls) -> &[SocketAddr] {
    &tls.addrs
}

#[cfg(not(feature = "tls"))]
fn tls_authority(tls: &DoorTls) -> &str {
    match *tls {}
}

#[cfg(feature = "tls")]
fn tls_authority(tls: &DoorTls) -> &str {
    &tls.authority
}

#[cfg(not(feature = "tls"))]
fn tls_stream(
    tls: &DoorTls,
    _stream: TcpStream,
    _deadline: Instant,
) -> Result<TlsStream, DoorError> {
    match *tls {}
}

/// Wrap `tcp` in a TLS session and finish the handshake BEFORE any request byte is written: a
/// certificate that does not chain to the operator's CA fails here and nothing was sent.
#[cfg(feature = "tls")]
fn tls_stream(tls: &DoorTls, tcp: TcpStream, deadline: Instant) -> Result<TlsStream, DoorError> {
    let unreachable = |detail: String| {
        DoorError::Unresponsive(format!("remote door TLS handshake failed: {detail}"))
    };
    let connection = rustls::ClientConnection::new(tls.config.clone(), tls.server_name.clone())
        .map_err(|error| unreachable(error.to_string()))?;
    let mut stream = rustls::StreamOwned::new(connection, tcp);
    while stream.conn.is_handshaking() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(unreachable("deadline exceeded".to_owned()));
        }
        stream
            .sock
            .set_read_timeout(Some(remaining))
            .and_then(|()| stream.sock.set_write_timeout(Some(remaining)))
            .map_err(|error| unreachable(error.to_string()))?;
        stream
            .conn
            .complete_io(&mut stream.sock)
            .map_err(|error| unreachable(error.to_string()))?;
    }
    Ok(stream)
}

/// Write the request, then read the whole response under one deadline. A TLS peer that closes
/// without a close-notify ends the read like EOF; `Response::parse` still checks the framing.
fn round_trip<S: Wire>(
    stream: &mut S,
    wire: &[u8],
    deadline: Instant,
    read_budget: Duration,
) -> Result<Vec<u8>, DoorError> {
    stream
        .write_all(wire)
        .and_then(|()| stream.flush())
        .map_err(|error| DoorError::Unresponsive(error.to_string()))?;
    let mut raw = Vec::new();
    loop {
        if raw.len() >= MAX_RESPONSE_BYTES {
            return Err(DoorError::Unresponsive(format!(
                "response exceeds {MAX_RESPONSE_BYTES} bytes"
            )));
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(DoorError::Unresponsive(format!(
                "response deadline exceeded after {} ms",
                read_budget.as_millis()
            )));
        }
        stream
            .set_read_deadline(remaining)
            .map_err(|error| DoorError::Unresponsive(error.to_string()))?;
        let mut chunk = [0_u8; 8192];
        let chunk_limit = chunk.len().min(MAX_RESPONSE_BYTES - raw.len());
        let read = match stream.read(&mut chunk[..chunk_limit]) {
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => 0,
            Err(error) => return Err(DoorError::Unresponsive(error.to_string())),
        };
        if read == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..read]);
    }
    Ok(raw)
}

/// The momentary liveness probe behind door-class verbs' connect-refused
/// branch (D-16-1-D): one `flock` attempt on the home directory's own
/// handle, released when the handle drops. No lock file is ever created.
///
/// ⚠ EXCLUSIVE, although the D-16-1-D prose says "shared probe" — that prose
/// is measurably wrong: roots hold `LOCK_SH`, and a shared probe is
/// compatible with a shared hold, so it could never see a live daemon. AC5's
/// vector (`control.json` present, nothing listening, a root on an
/// env-override endpoint holding the home ⇒ `StoreInUse`) is decidable only
/// with an exclusive attempt. `EWOULDBLOCK` ⇒ someone holds the set (a
/// daemon root or an offline child — V-4 concedes `flock` cannot tell them
/// apart, hence the neutral `StoreInUse`); success ⇒ genuinely free ⇒
/// `DaemonNotRunning`.
#[cfg(unix)]
pub fn probe_home_lock() -> Result<bool, String> {
    use rustix::fs::FlockOperation;
    let Some(home) = maos_domain::operator_door::maos_home().map_err(|error| error.to_string())?
    else {
        return Ok(false); // no home ⇒ nothing can hold its lock
    };
    let file = match std::fs::File::open(&home) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => {
            return Err(format!(
                "maos: cannot open home {}: {error}",
                home.display()
            ))
        }
    };
    match rustix::fs::flock(&file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(false), // released when `file` drops at scope end
        Err(rustix::io::Errno::WOULDBLOCK) => Ok(true),
        Err(error) => Err(format!(
            "maos: cannot probe the lock on home {}: {error}",
            home.display()
        )),
    }
}

/// Map a door response to the D-16-1-P exit table, printing a 200 body
/// verbatim. `verb` prefixes every diagnostic; output is ANSI-free.
pub fn map_response(verb: &str, response: Response) -> ExitCode {
    match response.status {
        200 => {
            // Terminal-code verbs (uninstall 0/3/4/5, forget 0/3, precheck
            // 0/2) carry their preserved one-shot code in the body; the door
            // mints no process exit codes itself.
            let terminal_code = response
                .body_json()
                .get("terminal_code")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0)
                .clamp(0, 255) as u8;
            print_body(&response.body);
            ExitCode::from(terminal_code)
        }
        401 => {
            eprintln!(
                "maosctl: {verb} — the operator bearer was rejected (HTTP 401); the token in \
                 the environment or control.json does not match this daemon, or, with SSO \
                 enabled, the identity assertion was missing, expired or not accepted"
            );
            ExitCode::from(77)
        }
        403 if response.error_parts().0 == "operator_forbidden" => {
            eprintln!(
                "maosctl: {verb} — operator_forbidden (HTTP 403): this operator is not permitted \
                 to perform this action; nothing was started"
            );
            ExitCode::from(77)
        }
        403 if response.error_parts().0 == "operator_human_only" => {
            eprintln!(
                "maosctl: {verb} — operator_human_only (HTTP 403): this action needs a verified \
                 human identity (SSO); a shared bearer or policy rule cannot take it; nothing \
                 was decided"
            );
            ExitCode::from(77)
        }
        500 if is_operator_code(&response.error_parts().0) => {
            let correlation = response
                .body_json()
                .get("operation_id")
                .and_then(serde_json::Value::as_str)
                .filter(|id| validate_id(id).is_ok())
                .map(|id| format!("; operation_id {id}"))
                .unwrap_or_default();
            eprintln!(
                "maosctl: {verb} — operator audit failure (HTTP 500): the operator decision or \
                 its receipt could not be made durable{correlation}; the action may or may not \
                 have taken effect — do not assume a retry is safe"
            );
            ExitCode::from(74)
        }
        503 => map_retryable_503(verb, &response.body),
        status => {
            let (code, detail) = response.error_parts();
            // 404/409/500/502 typed outcomes (502 is 19-2's `mcp_failed`: a
            // pick's MCP effect failed after its record) and 400/405/411/413
            // protocol errors are all exit 1 per D-16-1-P; the stderr names
            // the status so a client/daemon version skew is diagnosable.
            if detail.is_empty() {
                eprintln!("maosctl: {verb} — {code} (HTTP {status})");
            } else {
                eprintln!("maosctl: {verb} — {code}: {detail} (HTTP {status})");
            }
            ExitCode::from(1)
        }
    }
}

/// The retryable 503 family (D-16-1-P): everything here is EX_TEMPFAIL 75 —
/// nothing started (`busy`, `spirit_busy`), or it started and outlived the
/// route budget but WILL complete (`handler_still_running`, whose
/// `operation_id` is the lookup key into the Transparency Log).
fn map_retryable_503(verb: &str, body: &[u8]) -> ExitCode {
    let parsed: serde_json::Value = serde_json::from_slice(body).unwrap_or(serde_json::Value::Null); // xtask-serde-allow: foreign 503 body; retry classification must survive a non-JSON payload
    let code = parsed
        .get("error")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("unknown");
    match code {
        "handler_still_running" => {
            let operation_id = parsed
                .get("operation_id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("<unknown>");
            eprintln!(
                "maosctl: {verb} — the command outlived its route budget but is running to \
                 completion; operation_id {operation_id}; inspect its row later with: \
                 maosctl audit query --intent-contains {operation_id}"
            );
        }
        "spirit_busy" => {
            eprintln!(
                "maosctl: {verb} — spirit_busy: another command on this spirit holds the \
                 per-spirit serialization lock; nothing was started; retry"
            );
        }
        code if is_operator_code(code) => {
            eprintln!(
                "maosctl: {verb} — operator authorization is unavailable (HTTP 503): the \
                 identity verifier or the operator policy cannot be consulted; nothing was \
                 started; retry once the daemon's identity and policy configuration is healthy"
            );
        }
        _ => {
            eprintln!(
                "maosctl: {verb} — busy: the door's worker pool is saturated; nothing was \
                 started; retry"
            );
        }
    }
    ExitCode::from(75)
}

/// Map a transport/discovery failure to the D-16-1-P exit table.
pub fn map_error(verb: &str, error: DoorError) -> ExitCode {
    match error {
        DoorError::NotInitialized(message) | DoorError::Config(message) => {
            eprintln!("{message}");
            ExitCode::from(78)
        }
        DoorError::Unresponsive(detail) => {
            eprintln!(
                "maosctl: {verb} — DoorUnresponsive: the door accepted the connection but \
                 sent no well-formed HTTP response: {detail}"
            );
            ExitCode::from(69)
        }
        // Callers branch on this BEFORE mapping; reaching it here means a
        // caller forgot the offline/probe fork.
        DoorError::ConnectRefused => {
            eprintln!("maosctl: {verb} — the door refused the connection");
            ExitCode::from(69)
        }
    }
}

/// Door-class verbs' connect-refused branch: one momentary exclusive probe
/// of the home lock tells `DaemonNotRunning` (free) from `StoreInUse` (held)
/// — see [`probe_home_lock`] for why the probe is exclusive. Non-unix has no
/// probe and no release target ⇒ typed `OfflineUnsupported`.
pub fn door_class_connect_refused(verb: &str, endpoint: SocketAddr) -> ExitCode {
    #[cfg(unix)]
    {
        match probe_home_lock() {
            Ok(false) => {
                eprintln!(
                    "maosctl: {verb} — DaemonNotRunning: nothing is listening at {endpoint} \
                     and nothing holds the home's store locks; start a daemon with \
                     `maos run` or `maos shell`"
                );
                ExitCode::from(69)
            }
            Ok(true) => {
                eprintln!(
                    "maosctl: {verb} — StoreInUse: nothing is listening at {endpoint} and the \
                     home's stores are locked by a daemon root or an offline operation; \
                     retry when it exits"
                );
                ExitCode::from(69)
            }
            Err(message) => {
                eprintln!("{message}");
                ExitCode::from(78)
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (verb, endpoint);
        eprintln!(
            "maosctl: {verb} — OfflineUnsupported: the daemon-liveness lock probe exists \
             only on unix"
        );
        ExitCode::from(69)
    }
}

/// Durable verbs' non-unix arm: the offline child cannot take the store lock
/// set there, and "never offline while a daemon may run" has no substitute —
/// typed `OfflineUnsupported` (no release target is non-unix).
#[cfg(not(unix))]
pub fn offline_unsupported(verb: &str) -> ExitCode {
    eprintln!(
        "maosctl: {verb} — OfflineUnsupported: the exclusive store-lock offline arm exists \
         only on unix; configure the door (env pair or `maos init`) to reach a running daemon"
    );
    ExitCode::from(69)
}

/// Print a door body to stdout verbatim (compact JSON in, compact JSON out).
pub fn print_body(body: &[u8]) {
    let mut out = std::io::stdout();
    let _ = out.write_all(body);
    let _ = out.write_all(b"\n");
}

/// Typed operator-authorization codes (`operator_*`, other than the 403 `operator_forbidden`
/// handled by its own arm) the door uses for unavailable verifier/policy (503) and audit
/// failure (500).
fn is_operator_code(code: &str) -> bool {
    code.starts_with("operator_") && code != "operator_forbidden"
}

/// Print the operator the daemon reported, once per process, on stderr (stdout stays the
/// verb's own output): `operator: <label>`. A shared-bearer install prints exactly
/// `operator: single-bearer`; the CLI never invents a name.
fn print_operator_label(response: &Response) {
    static PRINTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if let Some(label) = &response.operator {
        if !PRINTED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            eprintln!("operator: {label}");
        }
    }
}

/// Story 23-2 (D-23-2-09 A) — the assertion in an ask body. A credential: `Debug` prints
/// `<redacted>`, so no derived `Debug` of a request can leak it.
#[derive(PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct CarriedAssertion(pub String);

impl std::fmt::Debug for CarriedAssertion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Story 22-4 (D-22-4-05 A) — `POST /v1/spirits/<id>/ask` body, twin of the maos-control
/// `"ask"` arm.
#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskRequest {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assertion: Option<CarriedAssertion>,
}

/// Story 19-2 (D-19-2-07 A) — `POST /v1/spirits/<id>/pick` body, twin of the
/// maos-control `"pick"` arm: `pick` ≥ 1, `work_mode` non-blank.
#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionPickRequest {
    pub pick: u64,
    pub work_mode: String,
}

// ─── Story 19-7 — `maosctl a2a repin` wire shapes (twins of maos-control) ──

/// `POST /v1/a2a/repins/<peer>` body (D-19-7-01/02/03 A). `boot_nonce` is a
/// DECIMAL STRING because a u64 nonce does not survive a JSON number (f64
/// above 2^53) and the door binds the consent to it exactly.
#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepinDecisionRequest {
    pub approve: bool,
    pub boot_nonce: String,
    pub actor: String,
}

/// The decision route's 200 body.
#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RepinDecisionReply {
    pub peer: String,
    pub boot_nonce: String,
    pub approval_id: String,
    pub decision: RepinDecision,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepinDecision {
    Accepted,
    Rejected,
}

/// Map a re-pin route response: the D-16-1-P table ([`map_response`]) plus
/// one remedy line per typed refusal. For a decision (`sent` is `Some`), a
/// 200 exits 0 only when its body is the decision that was sent — exit 0 is
/// the operator's evidence that the pin moved (or stayed refused).
pub fn map_repin_response(
    verb: &str,
    sent: Option<(&str, &RepinDecisionRequest)>,
    response: Response,
) -> ExitCode {
    if let (200, Some((peer, sent))) = (response.status, sent) {
        let skew = match serde_json::from_slice::<RepinDecisionReply>(&response.body) {
            Ok(reply)
                if reply.peer == peer
                    && reply.boot_nonce == sent.boot_nonce
                    && (reply.decision == RepinDecision::Accepted) == sent.approve =>
            {
                None
            }
            Ok(reply) => Some(format!("{reply:?} answers {sent:?} for {peer}")),
            Err(error) => Some(error.to_string()),
        };
        if let Some(skew) = skew {
            eprintln!("maosctl: {verb} — repin_reply_unrecognized: {skew} (HTTP 200)");
            return ExitCode::from(1);
        }
    }
    let remedy = match (response.status, response.error_parts().0.as_str()) {
        (404, "not_found") => {
            "this daemon holds no re-pin control; only the cohort A2A daemon \
             (MAOS_ONE_SHOT=cohort-a2a-daemon) owns the pin store"
        }
        (404, "repin_not_pending") => {
            "no restart detection is pending for this peer (never detected, or already decided); see \
             `maosctl a2a repin list`; if it was rejected or expired, host B will not detect this peer again until it restarts; recover by correcting `[[tcp.peer_pins]] boot_nonce` on host B and restarting it"
        }
        (409, "repin_nonce_mismatch") => {
            "--boot-nonce is not the pending observed nonce; the pin \
             stays invalidated; read the nonce from the sender's published line or the list"
        }
        (409, "repin_request_expired") => {
            "the pending detection expired before the decision; the pin stays invalidated; host B will \
             not detect this peer again until it restarts; recover by correcting `[[tcp.peer_pins]] boot_nonce` on host B and restarting it"
        }
        (409, "repin_refused_by_store") => {
            "the pin store refused the re-pin; the pin stays invalidated; host B will not detect this \
             peer again until it restarts; recover by correcting `[[tcp.peer_pins]] boot_nonce` on host B and restarting it"
        }
        _ => "",
    };
    if !remedy.is_empty() {
        eprintln!("maosctl: {verb} — {remedy}");
    }
    map_response(verb, response)
}

/// The client-side twin of the server's id validation: same charset, same
/// bound, so a request the door must refuse never leaves maosctl. `Err`
/// carries the operator-facing reason.
pub fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 128 {
        return Err("identifiers must be 1..=128 characters".to_owned());
    }
    if !id
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(
            "identifiers must match [A-Za-z0-9._-] (the door route segment charset)".to_owned(),
        );
    }
    Ok(())
}
