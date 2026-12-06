//! Story 23-4 (D-23-4-01, -02, -10, -13) — the syslog-over-TLS sink (RFC 5425).
//!
//! TLS only: there is no plaintext path, and the server is verified against the operator's CA
//! bundle alone (no system or bundled roots) under the configured host name (SNI). Each
//! batch uses one fresh connection, resolved and vetted by the outbound policy on its own
//! (a DNS change between ticks is vetted again) and made only to the vetted addresses.
//! RFC 5425 has no application acknowledgement, so a batch is acknowledged exactly when the
//! collector answers our `close_notify` with its own (§4.4); a peer that resets, closes
//! without one, or stays silent is not an acknowledgement and the batch is re-sent.

use std::io::Write;
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use maos_domain::outbound::{OutboundPolicy, ResolveHost};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore};

use crate::export::{BatchSink, Frame, SinkFailure};

/// Bounded waits of one batch connection (AC5: 5 s / 10 s / 10 s / 10 s by default).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    pub connect: Duration,
    pub handshake: Duration,
    pub write: Duration,
    /// How long to wait for the collector's `close_notify` after ours.
    pub close: Duration,
}

/// The TLS client configuration (it holds the client private key: never printed).
pub type ClientConfigHandle = Arc<ClientConfig>;
impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(5),
            handshake: Duration::from_secs(10),
            write: Duration::from_secs(10),
            close: Duration::from_secs(10),
        }
    }
}

/// Why the TLS material cannot be used. Carries nothing from the input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupError {
    /// The CA bundle holds no usable certificate.
    CaInvalid,
    ClientCertInvalid,
    /// The key is not a PEM private key, or does not match the certificate.
    ClientKeyInvalid,
}

impl SetupError {
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::CaInvalid => "siem_ca_invalid",
            Self::ClientCertInvalid => "siem_client_cert_invalid",
            Self::ClientKeyInvalid => "siem_client_key_invalid",
        }
    }
}

impl std::fmt::Display for SetupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for SetupError {}

/// The root store the sink trusts: EXACTLY the anchors of `ca_pem` (no system or bundled roots).
/// Doc-hidden so a test can compare it with the bundle (the AC1c witness).
///
/// # Errors
/// [`SetupError::CaInvalid`] for a bundle with no usable certificate.
#[doc(hidden)]
pub fn root_store(ca_pem: &[u8]) -> Result<RootCertStore, SetupError> {
    let mut roots = RootCertStore::empty();
    let mut anchors = 0_usize;
    for cert in CertificateDer::pem_slice_iter(ca_pem) {
        let cert = cert.map_err(|_| SetupError::CaInvalid)?;
        roots.add(cert).map_err(|_| SetupError::CaInvalid)?;
        anchors += 1;
    }
    if anchors == 0 {
        return Err(SetupError::CaInvalid);
    }
    Ok(roots)
}

/// The TLS client configuration: trust anchors from `ca_pem` only, TLS 1.3 and 1.2 over
/// `ring`, and the optional client certificate (RFC 9662 §4: rustls offers
/// `TLS_ECDHE_*_WITH_AES_128_GCM_SHA256` and TLS 1.3; it does not offer static-RSA CBC).
///
/// # Errors
/// [`SetupError`] for a bundle with no certificate, or an unusable client certificate or key.
pub fn client_config(
    ca_pem: &[u8],
    client: Option<(&[u8], &[u8])>,
) -> Result<Arc<ClientConfig>, SetupError> {
    client_config_pinned(ca_pem, client).map(|(config, _)| config)
}

/// As [`client_config`], also returning the IMMUTABLE root store that was handed to the server
/// certificate verifier (the very same `Arc`): a test can pin exactly the anchors the
/// verifier trusts, not what a helper returned earlier.
///
/// # Errors
/// As [`client_config`].
#[doc(hidden)]
pub fn client_config_pinned(
    ca_pem: &[u8],
    client: Option<(&[u8], &[u8])>,
) -> Result<(Arc<ClientConfig>, Arc<RootCertStore>), SetupError> {
    let roots = Arc::new(root_store(ca_pem)?);
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = rustls::client::WebPkiServerVerifier::builder_with_provider(
        Arc::clone(&roots),
        Arc::clone(&provider),
    )
    .build()
    .map_err(|_| SetupError::CaInvalid)?;
    let builder = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| SetupError::CaInvalid)?
        .dangerous()
        .with_custom_certificate_verifier(verifier);
    let config = match client {
        None => builder.with_no_client_auth(),
        Some((cert_pem, key_pem)) => {
            let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(cert_pem)
                .collect::<Result<_, _>>()
                .map_err(|_| SetupError::ClientCertInvalid)?;
            if chain.is_empty() {
                return Err(SetupError::ClientCertInvalid);
            }
            let key: PrivateKeyDer<'static> =
                PrivateKeyDer::from_pem_slice(key_pem).map_err(|_| SetupError::ClientKeyInvalid)?;
            builder
                .with_client_auth_cert(chain, key)
                .map_err(|_| SetupError::ClientKeyInvalid)?
        }
    };
    Ok((Arc::new(config), roots))
}

/// Where in a delivery a test hook runs.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseStage {
    /// The TCP connection succeeded; the TLS handshake is about to start.
    BeforeHandshake,
    /// The batch is written and flushed; the pre-close look has not started.
    BeforeEarlyCheck,
    /// The pre-close look found nothing; our `close_notify` has not been sent.
    AfterEarlyCheck,
    /// A socket write reported `TimedOut` or `WouldBlock`.
    WriteBlocked,
    /// The collector's `close_notify` has just been parsed; cancellation and the close
    /// deadline have NOT yet been classified.
    PeerCloseParsed,
    /// The collector's `close_notify` is parsed and cancellation and the close deadline have
    /// both been classified; the delivery is about to return as acknowledged.
    PeerCloseAccepted,
}

/// A test hook (see [`TlsSink::with_close_hook`]).
#[doc(hidden)]
pub type CloseHook = Arc<dyn Fn(&TcpStream, CloseStage) + Send + Sync>;

/// Opens the TCP connection to one vetted address within the given bound (a test seam: the
/// default is `TcpStream::connect_timeout`).
#[doc(hidden)]
pub type Connector = Arc<dyn Fn(&SocketAddr, Duration) -> std::io::Result<TcpStream> + Send + Sync>;

/// The clock the close-notify phase reads (a test seam: the default is `Instant::now`).
#[doc(hidden)]
pub type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

/// The syslog-over-TLS [`BatchSink`].
pub struct TlsSink {
    host: String,
    port: u16,
    config: Arc<ClientConfig>,
    policy: OutboundPolicy,
    resolver: Arc<dyn ResolveHost>,
    timeouts: Timeouts,
    cancel: Option<Arc<AtomicBool>>,
    hook: Option<CloseHook>,
    connector: Option<Connector>,
    clock: Option<Clock>,
}

impl std::fmt::Debug for TlsSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the TLS configuration: it holds the client private key.
        f.debug_struct("TlsSink")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("timeouts", &self.timeouts)
            .finish_non_exhaustive()
    }
}

impl TlsSink {
    /// `host` is a name, an IPv4 literal, or an IPv6 literal with or without brackets.
    #[must_use]
    pub fn new(
        host: &str,
        port: u16,
        config: Arc<ClientConfig>,
        policy: OutboundPolicy,
        resolver: Arc<dyn ResolveHost>,
        timeouts: Timeouts,
    ) -> Self {
        Self {
            host: host
                .trim_start_matches('[')
                .trim_end_matches(']')
                .to_owned(),
            port,
            config,
            policy,
            resolver,
            timeouts,
            cancel: None,
            hook: None,
            connector: None,
            clock: None,
        }
    }
    /// Replace the TCP connector for a test; production uses `TcpStream::connect_timeout`.
    #[doc(hidden)]
    #[must_use]
    pub fn with_connector(mut self, connector: Connector) -> Self {
        self.connector = Some(connector);
        self
    }

    /// Replace the clock the close-notify phase reads, so a test can expire its deadline at an
    /// exact step; production reads `Instant::now`.
    #[doc(hidden)]
    #[must_use]
    pub fn with_close_clock(mut self, clock: Clock) -> Self {
        self.clock = Some(clock);
        self
    }

    fn close_now(&self) -> Instant {
        self.clock
            .as_ref()
            .map_or_else(Instant::now, |clock| clock())
    }

    /// Observe the handshake entry, pre-close ordering and write backpressure in tests.
    #[doc(hidden)]
    #[must_use]
    pub fn with_close_hook(mut self, hook: CloseHook) -> Self {
        self.hook = Some(hook);
        self
    }

    fn check_cancel(&self) -> Result<(), SinkFailure> {
        match &self.cancel {
            Some(flag) if flag.load(Ordering::SeqCst) => {
                Err(SinkFailure::new("siem_export_cancelled"))
            }
            _ => Ok(()),
        }
    }
    fn connect(&self, addresses: &[IpAddr]) -> Result<TcpStream, SinkFailure> {
        let deadline = Instant::now() + self.timeouts.connect;
        let mut refused = SinkFailure::new("siem_sink_connect_failed");
        for ip in addresses {
            let Some(remaining) = remaining(deadline) else {
                return Err(SinkFailure::new("siem_sink_timeout"));
            };
            let attempt = match &self.connector {
                Some(connector) => connector(&SocketAddr::new(*ip, self.port), remaining),
                None => TcpStream::connect_timeout(&SocketAddr::new(*ip, self.port), remaining),
            };
            match attempt {
                Ok(stream) => return Ok(stream),
                Err(error) if is_timeout(&error) => refused = SinkFailure::new("siem_sink_timeout"),
                Err(_) => refused = SinkFailure::new("siem_sink_connect_failed"),
            }
        }
        Err(refused)
    }
}

impl BatchSink for TlsSink {
    fn identity(&self) -> String {
        if self.host.contains(':') {
            format!("tls://[{}]:{}", self.host, self.port)
        } else {
            format!("tls://{}:{}", self.host, self.port)
        }
    }

    fn set_cancel(&mut self, cancel: Arc<AtomicBool>) {
        self.cancel = Some(cancel);
    }

    fn deliver(&mut self, frames: &[Frame]) -> Result<(), SinkFailure> {
        self.send(frames, None)
    }

    fn deliver_fenced(
        &mut self,
        frames: &[Frame],
        ticket: &maos_audit::insertion::DispatchTicket,
    ) -> Result<(), SinkFailure> {
        self.send(frames, Some(ticket))
    }
}

impl TlsSink {
    /// Connect and build the octet-counted payload before handoff. A forget during the
    /// handshake still invalidates the pending batch. Only the owned buffer transfers
    /// under the fence; the accepted transport starts writing after the lock is released.
    fn send(
        &mut self,
        frames: &[Frame],
        ticket: Option<&maos_audit::insertion::DispatchTicket>,
    ) -> Result<(), SinkFailure> {
        self.check_cancel()?;
        // One resolution per connection; the connection goes only to what it vetted.
        let addresses = self
            .policy
            .vet_host_port(&self.host, self.port, self.resolver.as_ref())
            .map_err(|refusal| SinkFailure::new(refusal.code()))?;
        let mut tcp = self.connect(&addresses)?;
        let _ = tcp.set_nodelay(true);
        let name = ServerName::try_from(self.host.clone())
            .map_err(|_| SinkFailure::new("siem_sink_tls_refused"))?;
        let mut tls = ClientConnection::new(Arc::clone(&self.config), name)
            .map_err(|_| SinkFailure::new("siem_sink_tls_refused"))?;

        // The handshake is driven one record at a time (see `drive_handshake`).
        if let Some(hook) = &self.hook {
            hook(&tcp, CloseStage::BeforeHandshake);
        }
        drive_handshake(
            &mut tls,
            &mut tcp,
            self.timeouts.handshake,
            &Instant::now,
            &|| self.check_cancel().is_err(),
        )?;

        // The payload is built BEFORE the handoff and before the write deadline starts:
        // assembling a large batch is not "the collector is slow to read".
        let payload = octet_counted(frames);
        let payload = match ticket {
            Some(ticket) => ticket
                .handoff(move || payload)
                .map_err(|_| SinkFailure::new(crate::export::FENCED_CODE))?,
            None => payload,
        };
        let write = Instant::now() + self.timeouts.write;
        let mut sent = 0;
        while sent < payload.len() {
            self.check_cancel()?;
            let accepted = tls
                .writer()
                .write(&payload[sent..])
                .map_err(|_| SinkFailure::new("siem_sink_io"))?;
            sent += accepted;
            flush(&mut tls, &mut tcp, write, &|blocked| {
                if let Some(hook) = &self.hook {
                    hook(blocked, CloseStage::WriteBlocked);
                }
            })?;
        }

        // A collector that closed first (its close_notify is already here) did not read this
        // batch through OUR close: counting that close_notify as the acknowledgement would
        // advance the cursor past rows it never saw. Look before we send ours. Residual
        // (RFC 5425 gives no way around it): a close_notify that crosses ours on the wire is
        // indistinguishable from the acknowledgement.
        if let Some(hook) = &self.hook {
            hook(&tcp, CloseStage::BeforeEarlyCheck);
        }
        early_close_check(&mut tls, &mut tcp, write, &|| self.check_cancel().is_err())?;
        if let Some(hook) = &self.hook {
            hook(&tcp, CloseStage::AfterEarlyCheck);
        }
        tls.send_close_notify();
        flush(&mut tls, &mut tcp, write, &|_| {})?;

        // RFC 5425 §4.4: the receiver answers our close_notify with its own.
        let close = self.close_now() + self.timeouts.close;
        loop {
            let peer_closed = tls
                .process_new_packets()
                .map_err(|_| SinkFailure::new("siem_sink_tls_refused"))?
                .peer_has_closed();
            if peer_closed {
                if let Some(hook) = &self.hook {
                    hook(&tcp, CloseStage::PeerCloseParsed);
                }
            }
            // Cancellation and the phase deadline are classified BEFORE a parsed peer close
            // can count as the acknowledgement.
            self.check_cancel()?;
            if close <= self.close_now() {
                return Err(SinkFailure::new("siem_sink_no_close_notify"));
            }
            if peer_closed {
                if let Some(hook) = &self.hook {
                    hook(&tcp, CloseStage::PeerCloseAccepted);
                }
                return Ok(());
            }
            if arm(&tcp, close).is_err() {
                return Err(SinkFailure::new("siem_sink_no_close_notify"));
            }
            match tls.read_tls(&mut tcp) {
                // The peer closed the TCP stream without a close_notify.
                Ok(0) => return Err(SinkFailure::new("siem_sink_no_close_notify")),
                Ok(_) => {}
                Err(error) if is_timeout(&error) => {}
                Err(_) => return Err(SinkFailure::new("siem_sink_no_close_notify")),
            }
        }
    }
}

/// Most reads the pre-close look takes before it stops looking.
#[doc(hidden)]
pub const MAX_DRAIN_READS: usize = 64;

/// A stream whose next blocking operation can be bounded (the handshake seam).
#[doc(hidden)]
pub trait StepIo: std::io::Read + std::io::Write {
    /// Bound the next read by `left` (at most one [`SLICE`]) and the next write by `left`.
    ///
    /// # Errors
    /// The transport refused the bound.
    fn bound(&mut self, left: Duration) -> std::io::Result<()>;
}

impl StepIo for TcpStream {
    fn bound(&mut self, left: Duration) -> std::io::Result<()> {
        self.set_read_timeout(Some(left.min(SLICE)))?;
        self.set_write_timeout(Some(left))
    }
}

/// The handshake, one record at a time: the cancel flag and the deadline (read from `now`) are
/// checked on EVERY step, so a peer that keeps trickling forever cannot stretch it.
///
/// # Errors
/// A typed [`SinkFailure`] (timeout, cancel, refusal, transport).
#[doc(hidden)]
pub fn drive_handshake<S: StepIo>(
    tls: &mut ClientConnection,
    io: &mut S,
    budget: Duration,
    now: &dyn Fn() -> Instant,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), SinkFailure> {
    let deadline = now() + budget;
    while tls.is_handshaking() {
        if cancelled() {
            return Err(SinkFailure::new("siem_export_cancelled"));
        }
        let left = deadline
            .checked_duration_since(now())
            .filter(|left| !left.is_zero())
            .ok_or(SinkFailure::new("siem_sink_timeout"))?;
        io.bound(left)
            .map_err(|_| SinkFailure::new("siem_sink_io"))?;
        if tls.wants_write() {
            tls.write_tls(io)
                .map_err(|error| classify(&error, "siem_sink_io"))?;
            continue;
        }
        match tls.read_tls(io) {
            Ok(0) => return Err(SinkFailure::new("siem_sink_io")),
            Ok(_) => {
                tls.process_new_packets()
                    .map_err(|_| SinkFailure::new("siem_sink_tls_refused"))?;
            }
            Err(error) if is_timeout(&error) => {}
            Err(error) => return Err(classify(&error, "siem_sink_io")),
        }
    }
    Ok(())
}

/// Look at what the peer already sent, without blocking: a collector that closed first did not
/// read this batch through OUR close, and counting its `close_notify` as the acknowledgement
/// would move the cursor past rows it never saw.
fn early_close_check(
    tls: &mut ClientConnection,
    tcp: &mut TcpStream,
    deadline: Instant,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), SinkFailure> {
    tcp.set_nonblocking(true)
        .map_err(|_| SinkFailure::new("siem_sink_io"))?;
    let outcome = drain_pending(tls, tcp, deadline, &Instant::now, cancelled);
    let _ = tcp.set_nonblocking(false);
    outcome
}

/// Drain what `reader` (a NON-BLOCKING source) holds. `Ok` only when the source ran dry
/// (`WouldBlock`) with no close seen. A close, a refusal, the deadline and the cancel flag are
/// errors; so is EXHAUSTION: after [`MAX_DRAIN_READS`] successful reads the source may still
/// hold a close queued behind them, so the batch is NOT acknowledgeable
/// (`siem_sink_drain_exhausted`; the cursor stays and the batch is re-sent).
///
/// # Errors
/// A typed [`SinkFailure`].
#[doc(hidden)]
pub fn drain_pending<R: std::io::Read>(
    tls: &mut ClientConnection,
    reader: &mut R,
    deadline: Instant,
    now: &dyn Fn() -> Instant,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), SinkFailure> {
    // A close_notify read together with the last handshake flight is already processed: ask
    // the connection before reading more.
    let pending = tls
        .process_new_packets()
        .map_err(|_| SinkFailure::new("siem_sink_tls_refused"))?;
    if pending.peer_has_closed() {
        return Err(SinkFailure::new("siem_sink_no_close_notify"));
    }
    for _ in 0..MAX_DRAIN_READS {
        if cancelled() {
            return Err(SinkFailure::new("siem_export_cancelled"));
        }
        if deadline
            .checked_duration_since(now())
            .is_none_or(|left| left.is_zero())
        {
            return Err(SinkFailure::new("siem_sink_timeout"));
        }
        match tls.read_tls(reader) {
            Ok(0) => return Err(SinkFailure::new("siem_sink_no_close_notify")),
            Ok(_) => {
                let state = tls
                    .process_new_packets()
                    .map_err(|_| SinkFailure::new("siem_sink_tls_refused"))?;
                if state.peer_has_closed() {
                    return Err(SinkFailure::new("siem_sink_no_close_notify"));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return Ok(()),
            Err(_) => return Err(SinkFailure::new("siem_sink_no_close_notify")),
        }
    }
    Err(SinkFailure::new("siem_sink_drain_exhausted"))
}

/// RFC 5425 §4.3: `MSG-LEN SP SYSLOG-MSG`, MSG-LEN in octets.
fn octet_counted(frames: &[Frame]) -> Vec<u8> {
    let mut out = Vec::new();
    for frame in frames {
        out.extend_from_slice(frame.syslog.len().to_string().as_bytes());
        out.push(b' ');
        out.extend_from_slice(frame.syslog.as_bytes());
    }
    out
}

/// Write what `tls` owes to `tcp`, bounded by `deadline`. Every socket write is bounded by
/// what is left of the deadline, and NO write starts once it has expired. `on_blocked` runs
/// ONLY when an in-budget socket write itself waited out its bound (the collector is not
/// reading); an expired deadline alone says nothing about the collector, so it is never
/// reported as a blocked write.
#[doc(hidden)]
pub fn flush(
    tls: &mut ClientConnection,
    tcp: &mut TcpStream,
    deadline: Instant,
    on_blocked: &dyn Fn(&TcpStream),
) -> Result<(), SinkFailure> {
    flush_with(tls, tcp, deadline, &Instant::now, on_blocked)
}

fn flush_with<S: StepIo>(
    tls: &mut ClientConnection,
    transport: &mut S,
    deadline: Instant,
    now: &dyn Fn() -> Instant,
    on_blocked: &dyn Fn(&S),
) -> Result<(), SinkFailure> {
    while tls.wants_write() {
        let Some(left) = deadline
            .checked_duration_since(now())
            .filter(|left| !left.is_zero())
        else {
            return Err(SinkFailure::new("siem_sink_timeout"));
        };
        // A write-only bounded slice: a blocking write that moved part of the data returns
        // only when its bound expires, so one whole-budget bound could hide a stopped reader.
        transport
            .bound(left.min(SLICE))
            .map_err(|_| SinkFailure::new("siem_sink_io"))?;
        // Setting the bound is itself an operation that can consume the rest of the deadline:
        // look at the clock once more immediately before the socket write.
        if deadline
            .checked_duration_since(now())
            .is_none_or(|left| left.is_zero())
        {
            return Err(SinkFailure::new("siem_sink_timeout"));
        }
        match tls.write_tls(transport) {
            Ok(_) => {}
            // The write started in budget and waited out its slice: the collector is not
            // reading. Retry for what is left of the original budget (the loop head ends it).
            Err(error) if is_timeout(&error) => on_blocked(transport),
            Err(error) => return Err(classify(&error, "siem_sink_io")),
        }
    }
    Ok(())
}

fn remaining(deadline: Instant) -> Option<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|left| !left.is_zero())
}

/// Longest a single socket read blocks. Reads wake at least this often, so every phase
/// re-checks its deadline and the shutdown flag on EVERY step, however slowly a peer trickles.
const SLICE: Duration = Duration::from_millis(250);

/// Bound the next socket operation by what is left of the phase (reads by one [`SLICE`]).
fn arm(tcp: &TcpStream, deadline: Instant) -> Result<(), SinkFailure> {
    let left = remaining(deadline).ok_or(SinkFailure::new("siem_sink_timeout"))?;
    tcp.set_read_timeout(Some(left.min(SLICE)))
        .and_then(|()| tcp.set_write_timeout(Some(left)))
        .map_err(|_| SinkFailure::new("siem_sink_io"))
}

fn is_timeout(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    )
}

/// A timeout is a timeout; a TLS alert or certificate failure (`InvalidData`) is a refusal;
/// anything else is the transport.
fn classify(error: &std::io::Error, fallback: &'static str) -> SinkFailure {
    SinkFailure::new(if is_timeout(error) {
        "siem_sink_timeout"
    } else if error.kind() == std::io::ErrorKind::InvalidData {
        "siem_sink_tls_refused"
    } else {
        fallback
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_successful_write_followed_by_deadline_expiry_does_not_imply_backpressure() {
        struct Accepts<'a> {
            now: &'a Cell<Instant>,
            deadline: Instant,
            accepted: usize,
            limit: usize,
        }

        impl std::io::Read for Accepts<'_> {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                unreachable!("the write phase never reads")
            }
        }

        impl Write for Accepts<'_> {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                let count = bytes.len().min(self.limit);
                self.accepted += count;
                self.now.set(self.deadline);
                Ok(count)
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        impl StepIo for Accepts<'_> {
            fn bound(&mut self, _: Duration) -> std::io::Result<()> {
                Ok(())
            }
        }

        let config =
            ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_root_certificates(RootCertStore::empty())
                .with_no_client_auth();
        let mut tls =
            ClientConnection::new(Arc::new(config), ServerName::try_from("siem.test").unwrap())
                .unwrap();
        let now = Cell::new(Instant::now());
        let deadline = now.get() + Duration::from_secs(1);
        let mut writable = Accepts {
            now: &now,
            deadline,
            accepted: 0,
            limit: 1,
        };
        let failure = flush_with(&mut tls, &mut writable, deadline, &|| now.get(), &|_| {
            panic!("no transport write blocked")
        })
        .expect_err("the deadline expired between two writes");
        assert_eq!(failure.code, "siem_sink_timeout");
        assert_eq!(writable.accepted, 1, "no write starts after the deadline");
    }

    #[test]
    fn a_bound_that_crosses_the_deadline_starts_no_socket_write() {
        struct Crossing<'a> {
            now: &'a Cell<Instant>,
            deadline: Instant,
            writes: usize,
        }

        impl std::io::Read for Crossing<'_> {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                unreachable!("the write phase never reads")
            }
        }

        impl Write for Crossing<'_> {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.writes += 1;
                Ok(bytes.len())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        impl StepIo for Crossing<'_> {
            fn bound(&mut self, _: Duration) -> std::io::Result<()> {
                self.now.set(self.deadline);
                Ok(())
            }
        }

        let config =
            ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_root_certificates(RootCertStore::empty())
                .with_no_client_auth();
        let mut tls =
            ClientConnection::new(Arc::new(config), ServerName::try_from("siem.test").unwrap())
                .unwrap();
        let now = Cell::new(Instant::now());
        let deadline = now.get() + Duration::from_secs(1);
        let mut transport = Crossing {
            now: &now,
            deadline,
            writes: 0,
        };
        let failure = flush_with(&mut tls, &mut transport, deadline, &|| now.get(), &|_| {
            panic!("an expired deadline is not a blocked write")
        })
        .expect_err("the bound consumed the deadline");
        assert_eq!(failure.code, "siem_sink_timeout");
        assert_eq!(
            transport.writes, 0,
            "no socket write after the bound crossed"
        );
    }
}
