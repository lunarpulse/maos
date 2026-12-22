#![forbid(unsafe_code)]

//! Story 35.9 (AD-21, D-35.9-02, -03, -09, -12) — the ONE TLS endpoint design.
//!
//! This module is the only place the off-host face's server configuration, certificate loading,
//! connection permits, handshake deadline, refusal counters and audience registry live. Story 10
//! adds an async driver beside [`SyncDriver`]; E39's MCP face mounts on the same endpoint.
//!
//! * **Server configuration.** [`door_server_config`]: the `ring` provider, TLS 1.3 and 1.2, ALPN
//!   `http/1.1`, no client authentication (the credential is the request's assertion, not a
//!   client certificate). The A2A listener reuses [`load_pem`] and keeps its own possession
//!   verifier configuration.
//! * **Permit before work.** The accept thread takes a permit with one `fetch_add` and drops an
//!   over-cap stream before any handshake work; the [`Permit`] guard moves into the worker, so a
//!   panic or an early return still frees it.
//! * **Deadlines.** The handshake runs under one absolute `handshake_secs` deadline. After it, the
//!   handler gets a [`TlsConn`], whose timeouts are served in slices of at most [`SLICE`] that
//!   re-check a stop flag: a slow-drip client cannot outlive the handler's deadline, and
//!   [`TlsServer::shutdown`] joins every worker promptly.
//! * **Refusals before authentication** are counters and a rate-limited stderr line, never a
//!   Transparency Log row (D-35.9-12 A, ADR-073's rule for A2A).
//! * **Audiences.** One [`AudienceRegistry`] refuses two faces that would accept the same
//!   audience (token confusion): the operator door's `sso_audience` against every A2A audience.

use crate::host_config::{refuse, HostConfigError, HostConfigKind};
use crate::host_remote_door::RemoteDoorLimits;
use maos_control::{DoorHandler, DoorMode, DoorRefusal, DoorStream, SandboxReportSource};
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

/// The longest one blocking read, write or handshake step lasts before the stop flag and the
/// deadline are looked at again.
pub const SLICE: Duration = Duration::from_millis(200);
/// How long the accept loop sleeps when no connection is waiting.
const IDLE_POLL: Duration = Duration::from_millis(10);
/// How long it backs off when the process is out of file descriptors or memory.
const EXHAUSTION_BACKOFF: Duration = Duration::from_millis(100);

// ------------------------------------------------------------------ PEM and server configuration

/// A certificate chain and its private key, as PEM files.
///
/// # Errors
/// The reason, naming the file and never its content.
pub fn load_pem(
    cert: &Path,
    key: &Path,
) -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>), String> {
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(cert)
        .map_err(|e| format!("tls_cert {}: {e}", cert.display()))?
        .collect::<Result<_, _>>()
        .map_err(|e| format!("tls_cert {}: {e}", cert.display()))?;
    if chain.is_empty() {
        return Err(format!("tls_cert {}: no certificate", cert.display()));
    }
    let key =
        PrivateKeyDer::from_pem_file(key).map_err(|e| format!("tls_key {}: {e}", key.display()))?;
    Ok((chain, key))
}

/// [`load_pem`] with the key from a [`KeySource`]: validated bytes are parsed, never re-opened.
///
/// # Errors
/// The reason, naming the file and never its content.
pub fn load_identity(
    cert: &Path,
    key: &KeySource,
) -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>), String> {
    match key {
        KeySource::Path(path) => load_pem(cert, path),
        KeySource::Pem(pem) => {
            let (chain, _) = load_cert_only(cert)?;
            let key =
                PrivateKeyDer::from_pem_slice(pem.bytes()).map_err(|e| format!("tls_key: {e}"))?;
            Ok((chain, key))
        }
    }
}

fn load_cert_only(cert: &Path) -> Result<(Vec<CertificateDer<'static>>, ()), String> {
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(cert)
        .map_err(|e| format!("tls_cert {}: {e}", cert.display()))?
        .collect::<Result<_, _>>()
        .map_err(|e| format!("tls_cert {}: {e}", cert.display()))?;
    if chain.is_empty() {
        return Err(format!("tls_cert {}: no certificate", cert.display()));
    }
    Ok((chain, ()))
}

/// The remote door's server configuration: `ring`, TLS 1.3 and 1.2, ALPN `http/1.1`, no client
/// authentication.
///
/// # Errors
/// The chain and key do not form a usable server identity.
pub fn door_server_config(
    chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
) -> Result<Arc<ServerConfig>, rustls::Error> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])?
        .with_no_client_auth()
        .with_single_cert(chain, key)?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

// ----------------------------------------------------------------------------- audience registry

/// A face that accepts bearers or assertions for an audience.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    /// The operator door (loopback and remote): its audience is `sso_audience`.
    Door,
    /// The A2A listener: its effective audiences.
    A2a,
}

/// Refuses two faces that would accept the same audience (a trailing `/` is ignored). An A2A
/// audience involved keeps the `host_config_a2a` code the A2A listener always gave (D-35.9-09 A).
#[derive(Debug, Default)]
pub struct AudienceRegistry {
    claimed: Vec<(Face, String)>,
}

impl AudienceRegistry {
    /// Claim `audiences` for `face`.
    ///
    /// # Errors
    /// The typed refusal when another face already claimed an equal audience.
    pub fn claim<I>(&mut self, face: Face, audiences: I) -> Result<(), HostConfigError>
    where
        I: IntoIterator<Item = String>,
    {
        for audience in audiences {
            for (other, held) in &self.claimed {
                if *other == face {
                    continue;
                }
                let (a2a, door) = match (face, *other) {
                    (Face::A2a, Face::Door) => (audience.as_str(), held.as_str()),
                    (Face::Door, Face::A2a) => (held.as_str(), audience.as_str()),
                    _ => continue,
                };
                crate::host_a2a::refuse_door_audience(Some(a2a), Some(door))?;
            }
            self.claimed.push((face, audience));
        }
        Ok(())
    }
}

// -------------------------------------------------------------------------------------- counters

/// A copy of the counters at one instant.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CounterSnapshot {
    pub handshake_failed: u64,
    pub handshake_timeout: u64,
    pub over_cap: u64,
    pub refused_bearer: u64,
    pub refused_unauthenticated: u64,
    pub refused_malformed: u64,
}

impl CounterSnapshot {
    /// The one stderr line: counts only, never an address, credential or payload.
    #[must_use]
    pub fn line(&self) -> String {
        format!(
            "maos: remote door refusals (cumulative): handshake_failed={} handshake_timeout={} \
             over_cap={} refused_bearer={} refused_unauthenticated={} refused_malformed={}",
            self.handshake_failed,
            self.handshake_timeout,
            self.over_cap,
            self.refused_bearer,
            self.refused_unauthenticated,
            self.refused_malformed
        )
    }
}

/// Decides when a report is due: only when a counter moved since the last report, and at most
/// once per [`crate::a2a_listener::REFUSAL_REPORT_INTERVAL`] (the A2A reporter's shape).
#[derive(Debug, Default)]
pub struct RefusalReporter {
    last_at: Option<Instant>,
    last: CounterSnapshot,
}

impl RefusalReporter {
    /// The line to print at `now` for the current `counts`, if one is due.
    pub fn poll(&mut self, now: Instant, counts: CounterSnapshot) -> Option<String> {
        if counts == self.last {
            return None;
        }
        if let Some(at) = self.last_at {
            if now.saturating_duration_since(at) < crate::a2a_listener::REFUSAL_REPORT_INTERVAL {
                return None;
            }
        }
        self.last_at = Some(now);
        self.last = counts;
        Some(counts.line())
    }
}

/// The remote face's refusal counters. A refusal before authentication is a counter and a
/// rate-limited line, never a log row (D-35.9-12 A).
#[derive(Debug, Default)]
pub struct Counters {
    handshake_failed: AtomicU64,
    handshake_timeout: AtomicU64,
    over_cap: AtomicU64,
    refused_bearer: AtomicU64,
    refused_unauthenticated: AtomicU64,
    refused_malformed: AtomicU64,
    reporter: Mutex<RefusalReporter>,
}

impl Counters {
    #[must_use]
    pub fn snapshot(&self) -> CounterSnapshot {
        CounterSnapshot {
            handshake_failed: self.handshake_failed.load(Ordering::Relaxed),
            handshake_timeout: self.handshake_timeout.load(Ordering::Relaxed),
            over_cap: self.over_cap.load(Ordering::Relaxed),
            refused_bearer: self.refused_bearer.load(Ordering::Relaxed),
            refused_unauthenticated: self.refused_unauthenticated.load(Ordering::Relaxed),
            refused_malformed: self.refused_malformed.load(Ordering::Relaxed),
        }
    }

    /// Count one pre-route refusal the handler reported.
    pub fn record(&self, refusal: DoorRefusal) {
        let counter = match refusal {
            DoorRefusal::BearerOffHost => &self.refused_bearer,
            DoorRefusal::Unauthenticated => &self.refused_unauthenticated,
            DoorRefusal::MalformedHead => &self.refused_malformed,
        };
        counter.fetch_add(1, Ordering::Relaxed);
        self.report();
    }

    fn bump(&self, counter: &AtomicU64) {
        counter.fetch_add(1, Ordering::Relaxed);
        self.report();
    }

    fn report(&self) {
        let line = match self.reporter.lock() {
            Ok(mut reporter) => reporter.poll(Instant::now(), self.snapshot()),
            Err(_) => None,
        };
        if let Some(line) = line {
            eprintln!("{line}");
        }
    }
}

// ----------------------------------------------------------------------------------------- driver

/// One connection's handler: runs after the handshake, owns the connection, and may count what it
/// refused.
pub type Handler = Arc<dyn Fn(TlsConn, &Counters) + Send + Sync>;

/// The handler that serves the operator door: one [`DoorHandler::serve`] per connection under
/// `mode`, counting the refusals it reports.
#[must_use]
pub fn serve_door<S: SandboxReportSource>(handler: Arc<DoorHandler<S>>, mode: DoorMode) -> Handler {
    Arc::new(move |conn, counters| {
        // Counted when decided, before the reply is written: a client that resets without
        // reading it is still a refusal.
        let _ = handler.serve_reporting(conn, &mode, false, &mut |refusal| {
            counters.record(refusal);
        });
    })
}

/// Where the private key comes from: a path read now, or PEM bytes already validated by the
/// private-file rule (what `maos serve` passes, so a file swapped after admission is never read).
#[derive(Debug, Clone)]
pub enum KeySource {
    Path(PathBuf),
    Pem(crate::host_remote_door::KeyPem),
}

/// Where the endpoint listens and with which identity.
#[derive(Debug, Clone)]
pub struct EndpointConfig {
    pub bind: SocketAddr,
    pub cert: PathBuf,
    pub key: KeySource,
    pub limits: RemoteDoorLimits,
}

/// A frees-on-drop connection slot.
struct Permit(Arc<AtomicUsize>);

impl Permit {
    /// Take a slot, or `None` when `max` are held. One `fetch_add`: no handshake work precedes it.
    fn take(active: &Arc<AtomicUsize>, max: usize) -> Option<Self> {
        if active.fetch_add(1, Ordering::AcqRel) >= max {
            active.fetch_sub(1, Ordering::AcqRel);
            return None;
        }
        Some(Self(Arc::clone(active)))
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// A completed TLS connection, as the door handler's stream. Timeouts are served in [`SLICE`]s
/// that re-check the server's stop flag.
pub struct TlsConn {
    tls: StreamOwned<ServerConnection, TcpStream>,
    stop: Arc<AtomicBool>,
    read_timeout: Option<Duration>,
    write_timeout: Option<Duration>,
    /// The one absolute bound of the reply: set by the first write or flush after
    /// `set_write_timeout`, shared by every later write and flush of that reply (D-35.9-03 A).
    write_deadline: Option<Instant>,
}

/// The next blocking slice under an optional total bound that began at `started`.
fn slice_of(total: Option<Duration>, started: Instant) -> io::Result<Duration> {
    match total {
        None => Ok(SLICE),
        Some(total) => {
            let left = total.saturating_sub(started.elapsed());
            if left.is_zero() {
                Err(io::Error::from(io::ErrorKind::TimedOut))
            } else {
                Ok(left.min(SLICE))
            }
        }
    }
}

fn is_timeout(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

fn shutting_down() -> io::Error {
    io::Error::new(
        io::ErrorKind::ConnectionAborted,
        "the remote door is stopping",
    )
}

impl TlsConn {
    /// The next blocking write slice under the reply's one absolute deadline, which starts at the
    /// first write or flush after `set_write_timeout`.
    fn write_slice(&mut self) -> io::Result<Duration> {
        let Some(total) = self.write_timeout else {
            return Ok(SLICE);
        };
        let deadline = *self
            .write_deadline
            .get_or_insert_with(|| Instant::now() + total);
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            Err(io::Error::from(io::ErrorKind::TimedOut))
        } else {
            Ok(left.min(SLICE))
        }
    }
}

impl Read for TlsConn {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let started = Instant::now();
        loop {
            if self.stop.load(Ordering::Acquire) {
                return Err(shutting_down());
            }
            self.tls
                .sock
                .set_read_timeout(Some(slice_of(self.read_timeout, started)?))?;
            match self.tls.read(into) {
                Err(error) if is_timeout(&error) => {}
                other => return other,
            }
        }
    }
}

impl Write for TlsConn {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        loop {
            if self.stop.load(Ordering::Acquire) {
                return Err(shutting_down());
            }
            let slice = self.write_slice()?;
            self.tls.sock.set_write_timeout(Some(slice))?;
            match self.tls.write(bytes) {
                Err(error) if is_timeout(&error) => {}
                other => return other,
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        loop {
            if self.stop.load(Ordering::Acquire) {
                return Err(shutting_down());
            }
            let slice = self.write_slice()?;
            self.tls.sock.set_write_timeout(Some(slice))?;
            match self.tls.flush() {
                Err(error) if is_timeout(&error) => {}
                other => return other,
            }
        }
    }
}

impl DoorStream for TlsConn {
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        self.read_timeout = timeout;
        Ok(())
    }

    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        self.write_timeout = timeout;
        self.write_deadline = None;
        Ok(())
    }

    fn close(&mut self) {
        self.tls.conn.send_close_notify();
        let _ = self.tls.sock.set_write_timeout(Some(SLICE));
        let _ = self.tls.sock.set_read_timeout(Some(SLICE));
        let _ = self.tls.conn.complete_io(&mut self.tls.sock);
        let _ = self.tls.sock.shutdown(std::net::Shutdown::Both);
    }
}

enum HandshakeEnd {
    Failed,
    Timeout,
    Stopped,
}

/// Drive the TLS handshake to completion under one absolute `deadline`, in [`SLICE`]s that
/// re-check `stop`.
fn handshake(
    config: &Arc<ServerConfig>,
    mut tcp: TcpStream,
    deadline: Instant,
    stop: &AtomicBool,
) -> Result<StreamOwned<ServerConnection, TcpStream>, HandshakeEnd> {
    let mut conn = ServerConnection::new(Arc::clone(config)).map_err(|_| HandshakeEnd::Failed)?;
    tcp.set_nonblocking(false)
        .map_err(|_| HandshakeEnd::Failed)?;
    while conn.is_handshaking() {
        if stop.load(Ordering::Acquire) {
            return Err(HandshakeEnd::Stopped);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(HandshakeEnd::Timeout);
        }
        let slice = left.min(SLICE);
        tcp.set_read_timeout(Some(slice))
            .and_then(|()| tcp.set_write_timeout(Some(slice)))
            .map_err(|_| HandshakeEnd::Failed)?;
        match conn.complete_io(&mut tcp) {
            Ok(_) => {}
            Err(error) if is_timeout(&error) => {}
            Err(_) => return Err(HandshakeEnd::Failed),
        }
    }
    Ok(StreamOwned::new(conn, tcp))
}

/// One accept: a stream, or the error that decides whether the loop goes on.
pub type AcceptFn = Box<dyn FnMut() -> io::Result<TcpStream> + Send>;

#[cfg(target_os = "linux")]
const EXHAUSTION_ERRNOS: &[i32] = &[12, 23, 24, 105]; // ENOMEM, ENFILE, EMFILE, ENOBUFS
#[cfg(not(target_os = "linux"))]
const EXHAUSTION_ERRNOS: &[i32] = &[12, 23, 24, 55];

/// The running endpoint, owned by the composition root.
pub struct TlsServer {
    local_addr: SocketAddr,
    counters: Arc<Counters>,
    stop: Arc<AtomicBool>,
    exited: Arc<Notify>,
    accept: Option<JoinHandle<()>>,
    workers: Arc<Mutex<Vec<JoinHandle<()>>>>,
}

/// Notifies the root when the accept loop ends without being asked to (a panic included).
struct ExitGuard {
    stop: Arc<AtomicBool>,
    exited: Arc<Notify>,
}

impl Drop for ExitGuard {
    fn drop(&mut self) {
        if !self.stop.load(Ordering::Acquire) {
            self.exited.notify_one();
        }
    }
}

/// The synchronous driver: thread per connection, bounded by the permit count.
pub struct SyncDriver;

impl SyncDriver {
    /// Bind `config.bind` and serve every connection through `handler`.
    ///
    /// # Errors
    /// A typed `host_config_remote_door` refusal: bad TLS material or an address that cannot be
    /// bound. Nothing is left running on an error.
    pub fn start(config: &EndpointConfig, handler: Handler) -> Result<TlsServer, HostConfigError> {
        let refuse_door = |detail: String| refuse(HostConfigKind::RemoteDoor, detail);
        let (chain, key) = load_identity(&config.cert, &config.key).map_err(refuse_door)?;
        let tls = door_server_config(chain, key)
            .map_err(|e| refuse(HostConfigKind::RemoteDoor, format!("tls: {e}")))?;
        // maos-control: remote_operator_door
        let listener = TcpListener::bind(config.bind).map_err(|e| {
            refuse(
                HostConfigKind::RemoteDoor,
                format!("bind {}: {e}", config.bind),
            )
        })?;
        listener
            .set_nonblocking(true)
            .map_err(|e| refuse(HostConfigKind::RemoteDoor, format!("listener: {e}")))?;
        let local_addr = listener
            .local_addr()
            .map_err(|e| refuse(HostConfigKind::RemoteDoor, format!("listener: {e}")))?;
        let accept: AcceptFn = Box::new(move || listener.accept().map(|(stream, _)| stream));
        Ok(Self::start_with_acceptor(
            tls,
            local_addr,
            config.limits,
            handler,
            accept,
        ))
    }

    /// [`Self::start`] over an injected accept function: a test seam, since a listening socket
    /// cannot be made to fail on demand in safe Rust.
    #[doc(hidden)]
    pub fn start_with_acceptor(
        tls: Arc<ServerConfig>,
        local_addr: SocketAddr,
        limits: RemoteDoorLimits,
        handler: Handler,
        mut accept: AcceptFn,
    ) -> TlsServer {
        let counters = Arc::new(Counters::default());
        let stop = Arc::new(AtomicBool::new(false));
        let exited = Arc::new(Notify::new());
        let workers: Arc<Mutex<Vec<JoinHandle<()>>>> = Arc::new(Mutex::new(Vec::new()));
        let max = limits.connections as usize;
        let handshake_budget = Duration::from_secs(limits.handshake_secs);
        let loop_state = (
            Arc::clone(&counters),
            Arc::clone(&stop),
            Arc::clone(&exited),
            Arc::clone(&workers),
        );
        let acceptor = thread::spawn(move || {
            let (counters, stop, exited, workers) = loop_state;
            let _guard = ExitGuard {
                stop: Arc::clone(&stop),
                exited,
            };
            let active = Arc::new(AtomicUsize::new(0));
            while !stop.load(Ordering::Acquire) {
                match accept() {
                    Ok(stream) => {
                        // The permit comes before any handshake work: an over-cap stream is
                        // dropped here, on the accept thread, having cost one `fetch_add`.
                        let Some(permit) = Permit::take(&active, max) else {
                            counters.bump(&counters.over_cap);
                            drop(stream);
                            continue;
                        };
                        let tls = Arc::clone(&tls);
                        let handler = Arc::clone(&handler);
                        let counters = Arc::clone(&counters);
                        let stop = Arc::clone(&stop);
                        let spawned = thread::Builder::new()
                            .name("maos-remote-door".into())
                            .spawn(move || {
                                let _permit = permit;
                                let deadline = Instant::now() + handshake_budget;
                                match handshake(&tls, stream, deadline, &stop) {
                                    Ok(tls) => handler(
                                        TlsConn {
                                            tls,
                                            stop,
                                            read_timeout: None,
                                            write_timeout: None,
                                            write_deadline: None,
                                        },
                                        &counters,
                                    ),
                                    Err(HandshakeEnd::Failed) => {
                                        counters.bump(&counters.handshake_failed);
                                    }
                                    Err(HandshakeEnd::Timeout) => {
                                        counters.bump(&counters.handshake_timeout);
                                    }
                                    Err(HandshakeEnd::Stopped) => {}
                                }
                            });
                        // A thread that could not start drops the stream and the permit with it.
                        if let Ok(worker) = spawned {
                            if let Ok(mut workers) = workers.lock() {
                                workers.retain(|handle| !handle.is_finished());
                                workers.push(worker);
                            }
                        }
                    }
                    Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock) => {
                        thread::sleep(IDLE_POLL);
                    }
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted
                        ) => {}
                    Err(error)
                        if error
                            .raw_os_error()
                            .is_some_and(|code| EXHAUSTION_ERRNOS.contains(&code)) =>
                    {
                        eprintln!(
                            "maos: remote door accept: out of resources (backing off): {error}"
                        );
                        thread::sleep(EXHAUSTION_BACKOFF);
                    }
                    Err(error) => {
                        // Fatal: the loop ends and `exited()` resolves, so the Host's serving
                        // loop ends rather than running on with no off-host door (INV-5).
                        eprintln!("maos: remote door accept failed, stopping the door: {error}");
                        break;
                    }
                }
            }
        });
        TlsServer {
            local_addr,
            counters,
            stop,
            exited,
            accept: Some(acceptor),
            workers,
        }
    }
}

impl TlsServer {
    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    #[must_use]
    pub fn counters(&self) -> &Arc<Counters> {
        &self.counters
    }

    /// Resolves when the accept loop ended without being asked to.
    pub async fn exited(&self) {
        self.exited.notified().await;
    }

    /// Stop accepting and join the accept thread and every worker. Workers re-check the stop flag
    /// every [`SLICE`], so this returns promptly unless a route is mid-command.
    ///
    /// Called by [`Drop`], and directly by the root's SIGTERM path, which must release the
    /// handler (and the port, scheduler and audit sender behind it) BEFORE it drains the audit
    /// channel (Trap 16).
    pub fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(accept) = self.accept.take() {
            let _ = accept.join();
        }
        let handles = match self.workers.lock() {
            Ok(mut workers) => std::mem::take(&mut *workers),
            Err(poisoned) => std::mem::take(&mut *poisoned.into_inner()),
        };
        for handle in handles {
            let _ = handle.join();
        }
    }
}

impl Drop for TlsServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}
