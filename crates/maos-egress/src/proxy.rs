//! Per-spawn HTTP/1.1 reverse proxy. This is a transport, not Worker isolation.

use crate::foreign::{Arrival, ForeignProfile, FrameRoute, Operation, OperationGate, Permit};
use crate::{
    bearer::BearerTable,
    upstream::{Connection, Response},
};
use maos_domain::host_grant::EgressDestination;
use maos_domain::outbound::{StreamPolicy, VettedAddrs};
use maos_domain::outbound_declaration::Scheme;
use parking_lot::{Condvar, Mutex};
use std::{
    collections::HashMap,
    fs::{self, DirBuilder},
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, TcpStream},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// The daemon's vendor credential. Deliberately has no Debug or Display.
pub enum Credential {
    Bearer(String),
    ApiKey(String),
    None,
}

pub struct Limits {
    pub header_bytes: usize,
    pub body_bytes: usize,
    /// Absolute time from acceptance to the complete request head, not per byte.
    pub header_timeout: Duration,
    /// Absolute time from acceptance to the complete request body. Per-read
    /// `io_timeout` alone lets a client drip a bounded body forever.
    pub body_timeout: Duration,
    pub io_timeout: Duration,
    pub max_connections: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            header_bytes: 16 * 1024,
            body_bytes: 8 * 1024 * 1024,
            header_timeout: Duration::from_secs(5),
            body_timeout: Duration::from_secs(300),
            io_timeout: Duration::from_secs(30),
            max_connections: 16,
        }
    }
}

pub struct ProxyConfig {
    pub spirit_pid: u32,
    pub spirit_id: String,
    pub table: Arc<BearerTable>,
    pub credential: Credential,
    pub sink: Arc<dyn RefusalSink>,
    /// The Worker-bound usage meter. `None` leaves the proxy unmetered; the daemon always binds one.
    pub usage: Option<Arc<dyn UsageSink>>,
    pub limits: Limits,
    /// The `worker_egress` class's allowance and the resolver that vets every upstream name
    /// (Story 35.3): a private or loopback upstream answer is admitted only for a destination the
    /// operator declared (`worker_egress=<scheme>://host:port`), never in code.
    pub outbound: StreamPolicy,
}

/// What a foreign proxy is configured with beside its [`ForeignProfile`]: no credential and no destination-carrying
/// refusal sink of its own.
pub struct ForeignConfig {
    pub spirit_pid: u32,
    pub spirit_id: String,
    pub table: Arc<BearerTable>,
    pub usage: Option<Arc<dyn UsageSink>>,
    pub limits: Limits,
    pub outbound: StreamPolicy,
}

/// One proxy: its configuration and, for a foreign run, the gated profile.
struct Served {
    config: ProxyConfig,
    foreign: Option<ForeignProfile>,
}

/// The sink slot of a foreign proxy: its refusals go to the gate, so nothing that names a destination is recorded.
struct NoDestinationSink;

impl RefusalSink for NoDestinationSink {
    fn confirm(&self, _: &Refusal<'_>) -> io::Result<()> {
        Err(io::Error::other("a foreign proxy records through its gate"))
    }
}

pub struct Refusal<'a> {
    pub spirit_pid: u32,
    pub spirit_id: &'a str,
    pub destination: Option<&'a EgressDestination>,
    pub reason: &'static str,
}

/// The composition root must supply a durable, acknowledged write here.
pub trait RefusalSink: Send + Sync {
    fn confirm(&self, refusal: &Refusal<'_>) -> io::Result<()>;
}

/// How a metered exchange ended, as the proxy saw it. No variant carries response content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamEnd {
    /// The reply body was forwarded to its end.
    Complete,
    /// The reply stream failed or the proxy stopped after dispatch.
    Interrupted,
    /// The Worker closed its side before the reply ended.
    ClientGone,
    /// The reply carries a `Content-Encoding`; its bytes were forwarded, never read.
    Encoded,
    /// The provider answered with a failure status or no reply head arrived.
    NotDelivered,
    /// No request byte was written: the attempt ended before dispatch (a refused connect, a
    /// stopped proxy, or a write-ahead step that failed). Nothing reached the provider.
    NotSent,
}

/// One dispatched request, as the daemon (not the Worker) describes it. `route` is the upstream
/// path without its query, for classification only. `body` is the whole request body the proxy
/// will forward unchanged, and `content_encoded` is whether the request carries a
/// `Content-Encoding` header: a budgeted meter judges the one and refuses the other, never
/// rewriting either.
pub struct Attempt<'a> {
    pub destination: &'a EgressDestination,
    pub method: &'a str,
    pub route: &'a str,
    pub body: &'a [u8],
    pub content_encoded: bool,
}

/// A journal write that could not be confirmed. Opaque: it carries nothing and is never
/// formatted, because the error behind it may hold request or reply content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JournalError;

/// What a meter decided about one request, before the proxy connects upstream.
pub enum BeginOutcome {
    /// A provider inference attempt: the observer is finished exactly once.
    Metered(Box<dyn UsageObserver>),
    /// A request that is not metered.
    Unmetered,
    /// The request is refused with this stable code: the proxy answers 503 with the code as the
    /// body, after the refusal row is confirmed, and opens no upstream connection.
    Refused(&'static str),
}

/// The per-Worker usage meter. It is created with the Worker's identity bound, so neither the
/// request nor the reply can choose whom an outcome is charged to.
pub trait UsageSink: Send + Sync {
    /// Decide the attempt before the upstream connect (nothing has been sent or opened yet).
    /// `Err` means a record could not be confirmed: nothing may be dispatched. It is never
    /// formatted.
    fn begin(&self, attempt: &Attempt<'_>) -> Result<BeginOutcome, JournalError>;
}

/// Observes one attempt's forwarded reply bytes and is finished exactly once.
pub trait UsageObserver: Send {
    /// The write-ahead step, called once after the upstream connect and before the first request
    /// byte. `Err` means nothing may be sent; the attempt then ends [`StreamEnd::NotSent`].
    fn dispatch(&mut self) -> Result<(), JournalError>;
    fn chunk(&mut self, bytes: &[u8]);
    /// Confirm the outcome durably. An `Err` is never formatted: it may hold reply content.
    fn finish(self: Box<Self>, end: StreamEnd) -> io::Result<()>;
}

/// Guarantees one outcome per dispatched attempt on every exit path, including early returns.
struct Metered<'a> {
    observer: Option<Box<dyn UsageObserver>>,
    /// A foreign operation that left its gate and whose end is still to be recorded.
    gated: Option<(&'a dyn OperationGate, Permit)>,
    /// Why nothing of it was sent, when that is how it ends.
    reason: Option<&'static str>,
    shared: &'a Shared,
}

impl Metered<'_> {
    fn chunk(&mut self, bytes: &[u8]) {
        if let Some(observer) = &mut self.observer {
            observer.chunk(bytes);
        }
    }

    fn finish_usage(&mut self, end: StreamEnd) {
        if let Some(observer) = self.observer.take() {
            if observer.finish(end).is_err() {
                self.shared.fail("egress usage journal confirmation failed");
            }
        }
    }

    fn finish(&mut self, end: StreamEnd) {
        self.finish_usage(end);
        if let Some((gate, permit)) = self.gated.take() {
            if gate.ended(&permit, end, self.reason).is_err() {
                self.shared
                    .fail("egress operation journal confirmation failed");
            }
        }
    }
}

impl Drop for Metered<'_> {
    fn drop(&mut self) {
        self.finish(StreamEnd::Interrupted);
    }
}

struct Active {
    sockets: HashMap<u64, UnixStream>,
    upstream: HashMap<u64, TcpStream>,
    failure: Option<&'static str>,
}

struct Shared {
    stop: AtomicBool,
    active: Mutex<Active>,
    wake: Condvar,
}

impl Shared {
    /// Records the first typed cause and latches it into the dispatch gate at once: a proxy that
    /// failed to confirm an outcome never dispatches another request, so a Worker cannot spend
    /// past a journal it cannot write. Nothing retries the provider.
    fn fail(&self, reason: &'static str) {
        // Latching and shutting every registered connection happen under one lock, so no
        // connection that registered before the latch can start a write after it.
        let mut active = self.active.lock();
        active.failure.get_or_insert(reason);
        self.stop.store(true, Ordering::Release);
        Self::shutdown_all(&active);
        self.wake.notify_all();
    }

    /// The dispatch admission gate, checked under the lock that latches failure: a request admitted
    /// here is armed before its write, and no write starts after a latch.
    fn admit(&self) -> io::Result<()> {
        let _active = self.active.lock();
        if self.stop.load(Ordering::Acquire) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "proxy stopped"));
        }
        Ok(())
    }

    /// Start connecting `socket` under the lock that latches: no endpoint is contacted after a latch, and a connect in
    /// progress is shut by it.
    fn dial(
        &self,
        id: u64,
        socket: &TcpStream,
        start: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<()> {
        let registered = socket.try_clone()?;
        let mut active = self.active.lock();
        if self.stop.load(Ordering::Acquire) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "proxy stopped"));
        }
        start()?;
        active.upstream.insert(id, registered);
        Ok(())
    }

    fn shutdown_all(active: &Active) {
        for socket in active.sockets.values() {
            let _ = socket.shutdown(Shutdown::Both);
        }
        for socket in active.upstream.values() {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }

    fn close_connections(&self) {
        let active = self.active.lock();
        Self::shutdown_all(&active);
        self.wake.notify_all();
    }
}

pub struct ProxyGuard {
    socket_path: PathBuf,
    directory: PathBuf,
    socket_identity: (u64, u64),
    served: Arc<Served>,
    shared: Arc<Shared>,
    listener: Option<JoinHandle<()>>,
    cleaned: bool,
}

impl ProxyGuard {
    pub fn bind(run_dir: &Path, config: ProxyConfig) -> io::Result<Self> {
        Self::serve_on(
            run_dir,
            Served {
                config,
                foreign: None,
            },
        )
    }

    /// The proxy of a foreign agent's run (Story 38.3): every request is decided by the profile's gate before
    /// anything is sent, each credential reaches only its own authority, and a refusal records no destination.
    ///
    /// # Errors
    /// As [`Self::bind`].
    pub fn bind_foreign(
        run_dir: &Path,
        config: ForeignConfig,
        profile: ForeignProfile,
    ) -> io::Result<Self> {
        Self::serve_on(
            run_dir,
            Served {
                config: ProxyConfig {
                    spirit_pid: config.spirit_pid,
                    spirit_id: config.spirit_id,
                    table: config.table,
                    credential: Credential::None,
                    sink: Arc::new(NoDestinationSink),
                    usage: config.usage,
                    limits: config.limits,
                    outbound: config.outbound,
                },
                foreign: Some(profile),
            },
        )
    }

    fn serve_on(run_dir: &Path, served: Served) -> io::Result<Self> {
        let config = &served.config;
        if config.limits.header_bytes < 4
            || config.limits.max_connections == 0
            || config.limits.header_timeout.is_zero()
            || config.limits.io_timeout.is_zero()
            || Instant::now()
                .checked_add(config.limits.header_timeout)
                .is_none()
            || Instant::now()
                .checked_add(config.limits.io_timeout)
                .is_none()
        {
            return Err(invalid("invalid proxy limits"));
        }
        // `run_dir` is one root's private directory. Never delete an existing
        // socket: a colliding pid within that root is a bind failure.
        let metadata = fs::symlink_metadata(run_dir)?;
        if !metadata.file_type().is_dir() || metadata.permissions().mode() & 0o777 != 0o700 {
            return Err(invalid("egress directory must be a private directory"));
        }
        let directory = run_dir.join(config.spirit_pid.to_string());
        DirBuilder::new().mode(0o700).create(&directory)?;
        let socket_path = directory.join("egress.sock");
        let setup = (|| {
            fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
            let listener = UnixListener::bind(&socket_path)?;
            fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o666))?;
            listener.set_nonblocking(true)?;
            let metadata = fs::symlink_metadata(&socket_path)?;
            Ok::<_, io::Error>((listener, (metadata.dev(), metadata.ino())))
        })();
        let (listener, socket_identity) = match setup {
            Ok(value) => value,
            Err(error) => {
                let _ = fs::remove_file(&socket_path);
                let _ = fs::remove_dir(&directory);
                return Err(error);
            }
        };
        let served = Arc::new(served);
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            active: Mutex::new(Active {
                sockets: HashMap::new(),
                upstream: HashMap::new(),
                failure: None,
            }),
            wake: Condvar::new(),
        });
        let thread_config = Arc::clone(&served);
        let thread_shared = Arc::clone(&shared);
        let handle = match thread::Builder::new()
            .name("maos-egress-listener".into())
            .spawn(move || {
                serve(listener, thread_config, thread_shared);
            }) {
            Ok(handle) => handle,
            Err(error) => {
                let _ = fs::remove_file(&socket_path);
                let _ = fs::remove_dir(&directory);
                return Err(error);
            }
        };
        Ok(Self {
            socket_path,
            directory,
            socket_identity,
            served,
            shared,
            listener: Some(handle),
            cleaned: false,
        })
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// What makes this proxy send nothing more, at once and without waiting for a request in progress: every
    /// connection it holds is shut and no write starts afterwards. [`Self::stop_and_join`] still has to end it.
    #[must_use]
    pub fn latch(&self) -> Arc<dyn Fn() + Send + Sync> {
        let shared = Arc::clone(&self.shared);
        Arc::new(move || {
            shared.stop.store(true, Ordering::Release);
            shared.close_connections();
        })
    }

    /// Revokes first, interrupts clients, joins every worker, then removes custody files.
    /// Upstream calls retain their configured connect/read/write timeouts.
    pub fn stop_and_join(&mut self) -> io::Result<()> {
        if self.listener.is_some() {
            // A stopped guard must not revoke a later spawn that reuses its pid.
            self.served
                .config
                .table
                .revoke(self.served.config.spirit_pid);
        }
        self.shared.stop.store(true, Ordering::Release);
        self.shared.close_connections();
        if let Some(handle) = self.listener.take() {
            if handle.join().is_err() {
                self.shared.fail("proxy listener panicked");
            }
        }
        if !self.cleaned {
            // Do not unlink a socket somebody replaced while we were running.
            match fs::symlink_metadata(&self.socket_path) {
                Ok(metadata) if (metadata.dev(), metadata.ino()) == self.socket_identity => {
                    if fs::remove_file(&self.socket_path).is_err() {
                        self.shared.fail("proxy socket cleanup failed");
                    }
                }
                Ok(_) => self.shared.fail("proxy socket was replaced"),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(_) => self.shared.fail("proxy socket cleanup failed"),
            }
            match fs::remove_dir(&self.directory) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(_) => self.shared.fail("proxy directory cleanup failed"),
            }
            self.cleaned = true;
        }
        match self.shared.active.lock().failure {
            Some(reason) => Err(io::Error::other(reason)),
            None => Ok(()),
        }
    }
}

impl Drop for ProxyGuard {
    fn drop(&mut self) {
        let _ = self.stop_and_join();
    }
}

struct ConnectionRegistration {
    shared: Arc<Shared>,
    id: u64,
}
impl Drop for ConnectionRegistration {
    fn drop(&mut self) {
        let mut active = self.shared.active.lock();
        active.sockets.remove(&self.id);
        active.upstream.remove(&self.id);
        self.shared.wake.notify_all();
    }
}

fn serve(listener: UnixListener, served: Arc<Served>, shared: Arc<Shared>) {
    let config = &served.config;
    let mut workers: Vec<JoinHandle<()>> = Vec::new();
    let mut next_id = 0u64;
    while !shared.stop.load(Ordering::Acquire) {
        let mut index = 0;
        while index < workers.len() {
            if workers[index].is_finished() {
                if workers.swap_remove(index).join().is_err() {
                    shared.fail("proxy worker panicked");
                }
            } else {
                index += 1;
            }
        }
        // Backpressure at the listener, rather than an unbounded set of denial threads.
        // Unaccepted sockets live only in the OS's bounded listen backlog.
        if shared.active.lock().sockets.len() >= config.limits.max_connections {
            let mut active = shared.active.lock();
            if active.sockets.len() >= config.limits.max_connections
                && !shared.stop.load(Ordering::Acquire)
            {
                shared.wake.wait_for(&mut active, Duration::from_millis(10));
            }
            continue;
        }
        match listener.accept() {
            Ok((mut socket, _)) => {
                let accepted = Instant::now();
                // Here and not in the worker, which may start only when the run has moved on to another task.
                let arrival = served.foreign.as_ref().map(|p| p.gate.arrival());
                if shared.stop.load(Ordering::Acquire) {
                    break;
                }
                let registration_socket = match socket.try_clone() {
                    Ok(value) => value,
                    Err(_) => {
                        shared.fail("proxy connection registration failed");
                        continue;
                    }
                };
                let id = next_id;
                next_id = next_id.wrapping_add(1);
                {
                    let mut active = shared.active.lock();
                    if shared.stop.load(Ordering::Acquire) {
                        break;
                    }
                    active.sockets.insert(id, registration_socket);
                }
                let registration = ConnectionRegistration {
                    shared: Arc::clone(&shared),
                    id,
                };
                let worker_config = Arc::clone(&served);
                let worker_shared = Arc::clone(&shared);
                match thread::Builder::new()
                    .name("maos-egress-request".into())
                    .spawn(move || {
                        let _registration = registration;
                        let mut handed_over = false;
                        handle_connection(
                            &mut socket,
                            (accepted, arrival),
                            &worker_config,
                            &worker_shared,
                            id,
                            &mut handed_over,
                        );
                        // A frame stream is the Host's now: shutting it down here would close its copy too.
                        if !handed_over {
                            let _ = socket.shutdown(Shutdown::Both);
                        }
                    }) {
                    Ok(handle) => workers.push(handle),
                    Err(_) => shared.fail("proxy worker start failed"),
                }
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                let mut active = shared.active.lock();
                if !shared.stop.load(Ordering::Acquire) {
                    shared.wake.wait_for(&mut active, Duration::from_millis(10));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => {
                shared.fail("proxy listener failed");
                break;
            }
        }
    }
    drop(listener);
    shared.stop.store(true, Ordering::Release);
    shared.close_connections();
    for worker in workers {
        if worker.join().is_err() {
            shared.fail("proxy worker panicked");
        }
    }
}

const FRAME_REQUEST_LINE: &[u8] = b"POST /maos/frames/v1 HTTP/1.1\r\n";

/// Answer `101` with the run's nonce and give the Host the stream, when the request presents the run's secret and no
/// stream was given before. The shim sends nothing until it has the answer.
fn hand_over(socket: &mut UnixStream, head: &[u8], prefix: &[u8], frames: &FrameRoute) -> bool {
    use maos_foreign_shim::wire;
    let Ok(head) = std::str::from_utf8(head) else {
        return false;
    };
    let header = |wanted: &str| {
        head.split("\r\n").skip(1).find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case(wanted).then(|| value.trim())
        })
    };
    if !prefix.is_empty() || header("upgrade") != Some(wire::UPGRADE_PROTOCOL) {
        return false;
    }
    let Some(deliver) = header(wire::SECRET_HEADER).and_then(|s| frames.claim(s.as_bytes())) else {
        return false;
    };
    let answered = write!(
        socket,
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: {}\r\nConnection: Upgrade\r\n{}: {}\r\n\r\n",
        wire::UPGRADE_PROTOCOL,
        wire::NONCE_HEADER,
        frames.nonce,
    );
    answered
        .and_then(|()| socket.set_read_timeout(None))
        .and_then(|()| socket.try_clone())
        .is_ok_and(|stream| deliver.send(stream).is_ok())
}

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

struct Head<'a> {
    method: &'a str,
    destination: EgressDestination,
    path: &'a str,
    headers: Vec<(&'a str, &'a str)>,
    bearer: Option<&'a str>,
    body_length: usize,
    connection_tokens: Vec<&'a str>,
}

pub(crate) fn token(bytes: &[u8]) -> bool {
    !bytes.is_empty()
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(b))
}

fn parse_head<'a>(bytes: &'a [u8], limits: &Limits) -> io::Result<Head<'a>> {
    if bytes.len() > limits.header_bytes {
        return Err(invalid("request headers exceed limit"));
    }
    if !bytes.ends_with(b"\r\n\r\n") {
        return Err(invalid("incomplete request headers"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| invalid("non-UTF8 request headers"))?;
    let mut lines = text[..text.len() - 4].split("\r\n");
    let line = lines
        .next()
        .ok_or_else(|| invalid("missing request line"))?;
    let mut words = line.split(' ');
    let method = words.next().ok_or_else(|| invalid("missing method"))?;
    let target = words
        .next()
        .ok_or_else(|| invalid("missing request target"))?;
    if words.next() != Some("HTTP/1.1") || words.next().is_some() {
        return Err(invalid("invalid request line"));
    }
    if !matches!(
        method,
        "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE" | "OPTIONS"
    ) {
        return Err(invalid("unsupported request method"));
    }
    let routed = target
        .strip_prefix('/')
        .ok_or_else(|| invalid("invalid reverse route"))?;
    let (authority, suffix) = routed
        .split_once('/')
        .ok_or_else(|| invalid("missing reverse route path"))?;
    let destination = EgressDestination::try_from(authority.to_owned())
        .map_err(|_| invalid("invalid destination"))?;
    let path = &target[authority.len() + 1..];
    validate_path(path)?;
    if suffix.starts_with('/') {
        return Err(invalid("ambiguous reverse route path"));
    }
    let mut headers: Vec<(&str, &str)> = Vec::new();
    let mut host = false;
    let mut authorization = None;
    let mut api_key = None;
    let mut body_length = 0;
    let mut connection_tokens = Vec::new();
    for line in lines {
        let (name, raw_value) = line
            .split_once(':')
            .ok_or_else(|| invalid("invalid header field"))?;
        if !token(name.as_bytes())
            || raw_value
                .bytes()
                .any(|b| b < 32 || b == 127 || !b.is_ascii())
        {
            return Err(invalid("invalid header field"));
        }
        if headers
            .iter()
            .any(|(seen, _)| name.eq_ignore_ascii_case(seen))
        {
            return Err(invalid("duplicate header field"));
        }
        let value = raw_value.trim_matches(' ');
        if name.eq_ignore_ascii_case("host") {
            validate_host(value)?;
            host = true;
        } else if name.eq_ignore_ascii_case("authorization") {
            // RFC auth schemes are case-insensitive; the token itself is opaque.
            let (scheme, value) = value
                .split_once(' ')
                .ok_or_else(|| invalid("invalid scoped authorization"))?;
            if !scheme.eq_ignore_ascii_case("bearer")
                || value.is_empty()
                || value.bytes().any(|b| b.is_ascii_whitespace())
            {
                return Err(invalid("invalid scoped authorization"));
            }
            authorization = Some(value);
        } else if name.eq_ignore_ascii_case("x-api-key") {
            if value.is_empty() || value.bytes().any(|b| b.is_ascii_whitespace()) {
                return Err(invalid("invalid scoped authorization"));
            }
            api_key = Some(value);
        } else if name.eq_ignore_ascii_case("content-length") {
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(invalid("invalid request body length"));
            }
            body_length = value
                .parse()
                .map_err(|_| invalid("invalid request body length"))?;
            if body_length > limits.body_bytes {
                return Err(invalid("request body exceeds limit"));
            }
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            // The local protocol uses only bounded, length-delimited request bodies.
            return Err(invalid("request transfer encoding is unsupported"));
        } else if name.eq_ignore_ascii_case("expect")
            || name.eq_ignore_ascii_case("upgrade")
            || name.eq_ignore_ascii_case("trailer")
            || name.eq_ignore_ascii_case("proxy-authorization")
        {
            return Err(invalid("unsupported request header"));
        } else if name.eq_ignore_ascii_case("connection") {
            for value in value.split(',').map(str::trim) {
                if !token(value.as_bytes()) || matches_critical(value) {
                    return Err(invalid("invalid connection option"));
                }
                connection_tokens.push(value);
            }
        }
        headers.push((name, value));
    }
    if !host {
        return Err(invalid("missing Host header"));
    }
    if authorization.is_some() && api_key.is_some() {
        return Err(invalid("ambiguous scoped authorization"));
    }
    Ok(Head {
        method,
        destination,
        path,
        headers,
        bearer: authorization.or(api_key),
        body_length,
        connection_tokens,
    })
}

fn matches_critical(name: &str) -> bool {
    [
        "host",
        "authorization",
        "x-api-key",
        "content-length",
        "transfer-encoding",
    ]
    .iter()
    .any(|field| name.eq_ignore_ascii_case(field))
}

fn validate_host(host: &str) -> io::Result<()> {
    let canonical = if host.contains(':') {
        host.to_owned()
    } else {
        format!("{host}:443")
    };
    EgressDestination::try_from(canonical).map_err(|_| invalid("invalid Host header"))?;
    Ok(())
}

fn validate_path(path: &str) -> io::Result<()> {
    if !path.starts_with('/')
        || path
            .bytes()
            .any(|b| !(33..=126).contains(&b) || matches!(b, b'\\' | b'#'))
    {
        return Err(invalid("invalid request path"));
    }
    let pathname = path.split('?').next().unwrap_or(path);
    if pathname
        .split('/')
        .any(|segment| segment == "." || segment == "..")
        || pathname.contains("//")
    {
        return Err(invalid("route traversal is forbidden"));
    }
    let bytes = path.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = bytes
                .get(index + 1..index + 3)
                .ok_or_else(|| invalid("invalid path escape"))?;
            let high = (hex[0] as char)
                .to_digit(16)
                .ok_or_else(|| invalid("invalid path escape"))?;
            let low = (hex[1] as char)
                .to_digit(16)
                .ok_or_else(|| invalid("invalid path escape"))?;
            let decoded = (high * 16 + low) as u8;
            if decoded < 32 || decoded == 127 || matches!(decoded, b'.' | b'/' | b'\\' | b'%') {
                return Err(invalid("ambiguous path escape"));
            }
            index += 3;
        } else {
            index += 1;
        }
    }
    Ok(())
}

fn read_head(
    socket: &mut UnixStream,
    accepted: Instant,
    limits: &Limits,
) -> io::Result<(Vec<u8>, Vec<u8>)> {
    let deadline = accepted
        .checked_add(limits.header_timeout)
        .ok_or_else(|| invalid("invalid header deadline"))?;
    let mut bytes = Vec::with_capacity(limits.header_bytes.min(4096));
    let mut buffer = [0u8; 1024];
    loop {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|remaining| !remaining.is_zero())
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::TimedOut, "request header deadline exceeded")
            })?;
        socket.set_read_timeout(Some(remaining.min(limits.io_timeout)))?;
        let count = socket.read(&mut buffer)?;
        if count == 0 {
            return Err(invalid("incomplete request headers"));
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "request header deadline exceeded",
            ));
        }
        let scan_from = bytes.len().saturating_sub(3);
        // The whole read is kept: what follows the terminator is the start of the body. The limit is on where the
        // headers end, checked below, so at most one buffer is held past it.
        bytes.extend_from_slice(&buffer[..count]);
        if let Some(relative) = bytes[scan_from..]
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
        {
            let end = scan_from + relative + 4;
            if end > limits.header_bytes {
                return Err(invalid("request headers exceed limit"));
            }
            let prefix = bytes.split_off(end);
            return Ok((bytes, prefix));
        }
        if bytes.len() >= limits.header_bytes {
            return Err(invalid("request headers exceed limit"));
        }
    }
}

/// Where one connection's refusals are recorded and what they answer.
struct Refuser<'a> {
    served: &'a Served,
    shared: &'a Shared,
    /// The sequence of the operation, once a foreign gate has numbered it.
    seq: Option<u64>,
    /// The operation left its gate: the gate records how it ended.
    departed: bool,
    /// What a foreign run was doing when the connection was accepted.
    arrival: Option<Arrival>,
}

impl Refuser<'_> {
    fn refuse(
        &self,
        socket: &mut UnixStream,
        destination: Option<&EgressDestination>,
        reason: &'static str,
        status: u16,
    ) {
        // A foreign agent is told which closed reason refused it; a CLI Worker's answer is unchanged.
        let body = if self.served.foreign.is_some() {
            reason
        } else {
            ""
        };
        self.refuse_with_body(socket, destination, reason, status, body);
    }

    /// Record the refusal durably, then answer with `body` (a stable code, never request or upstream text).
    fn refuse_with_body(
        &self,
        socket: &mut UnixStream,
        destination: Option<&EgressDestination>,
        reason: &'static str,
        status: u16,
        body: &'static str,
    ) {
        let foreign = self.served.foreign.is_some();
        // A CLI Worker's stopped proxy says nothing more; a foreign run's refusal is recorded even then.
        if !foreign && self.shared.stop.load(Ordering::Acquire) {
            return;
        }
        // Never retain/format an injected sink's error: it may contain secrets.
        let recorded = self.record(destination, reason, status).is_ok();
        // A foreign agent is still told the closed code before the proxy latches.
        if !recorded && !foreign {
            self.shared
                .fail("egress refusal journal confirmation failed");
            return;
        }
        if self.shared.stop.load(Ordering::Acquire) {
            return;
        }
        let _ = socket.set_write_timeout(Some(self.served.config.limits.io_timeout));
        // Error bodies are empty or one of the daemon's own stable codes, so they cannot echo an
        // upstream error, a URL, a Worker token or the vendor credential.
        let response = format!(
            "HTTP/1.1 {status} Egress Refused\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = socket.write_all(response.as_bytes());
        if !recorded {
            self.shared
                .fail("egress refusal journal confirmation failed");
        }
    }

    fn record(
        &self,
        destination: Option<&EgressDestination>,
        reason: &'static str,
        status: u16,
    ) -> io::Result<()> {
        match &self.served.foreign {
            Some(_) if self.departed => Ok(()),
            Some(profile) => {
                let arrival = self.arrival.unwrap_or_else(|| profile.gate.arrival());
                profile.gate.refused(self.seq, arrival, reason, status)
            }
            None => self.served.config.sink.confirm(&Refusal {
                spirit_pid: self.served.config.spirit_pid,
                spirit_id: &self.served.config.spirit_id,
                destination,
                reason,
            }),
        }
    }
}

fn handle_connection(
    socket: &mut UnixStream,
    (accepted, arrival): (Instant, Option<Arrival>),
    served: &Served,
    shared: &Shared,
    id: u64,
    handed_over: &mut bool,
) {
    let config = &served.config;
    let mut refuser = Refuser {
        served,
        shared,
        seq: None,
        departed: false,
        arrival,
    };
    let (bytes, prefix) = match read_head(socket, accepted, &config.limits) {
        Ok(value) => value,
        Err(_) => {
            refuser.refuse(socket, None, "invalid-request-head", 403);
            return;
        }
    };
    // The frame stream of a foreign run has its own route, ahead of the request parser. It opens no upstream
    // connection, and the parser keeps refusing every `Upgrade` it is shown.
    if let Some(frames) = served.foreign.as_ref().and_then(|p| p.frames.as_ref()) {
        if bytes.starts_with(FRAME_REQUEST_LINE) {
            *handed_over = hand_over(socket, &bytes, &prefix, frames);
            if !*handed_over {
                refuser.refuse(socket, None, "frame-upgrade-refused", 403);
            }
            return;
        }
    }
    let head = match parse_head(&bytes, &config.limits) {
        Ok(head) => head,
        Err(_) => {
            refuser.refuse(socket, None, "invalid-request-head", 403);
            return;
        }
    };
    let destination = Some(&head.destination);
    if !head.bearer.is_some_and(|bearer| {
        config.table.verify(
            config.spirit_pid,
            &config.spirit_id,
            &head.destination,
            bearer,
        )
    }) {
        refuser.refuse(
            socket,
            destination,
            // A foreign run is told which it was: no live credential, or a destination outside its scope.
            if served.foreign.is_none() {
                "unauthorized-destination"
            } else if config.table.authenticates(
                config.spirit_pid,
                &config.spirit_id,
                head.bearer.unwrap_or_default(),
            ) {
                crate::foreign::CODE_SCOPE_DENIED
            } else {
                crate::foreign::CODE_UNAUTHORIZED
            },
            403,
        );
        return;
    }
    if prefix.len() > head.body_length {
        refuser.refuse(socket, destination, "ambiguous-request-body", 403);
        return;
    }
    if socket
        .set_read_timeout(Some(config.limits.io_timeout))
        .is_err()
        || socket
            .set_write_timeout(Some(config.limits.io_timeout))
            .is_err()
    {
        return;
    }
    // Buffer only the bounded request body, never the upstream response.
    // Auth precedes DNS, connecting and all other upstream I/O. The body
    // phase has one absolute deadline from acceptance; the per-read
    // io_timeout alone would let a client drip a bounded body forever and
    // occupy a connection slot for the life of the proxy.
    let body_deadline = match accepted.checked_add(config.limits.body_timeout) {
        Some(deadline) => deadline,
        None => {
            refuser.refuse(socket, destination, "invalid-request-body-deadline", 403);
            return;
        }
    };
    let mut body = prefix;
    let mut buffer = [0u8; 8192];
    while body.len() < head.body_length {
        if shared.stop.load(Ordering::Acquire) {
            return;
        }
        let phase = body_deadline
            .checked_duration_since(Instant::now())
            .filter(|remaining| !remaining.is_zero());
        match phase {
            None => {
                refuser.refuse(socket, destination, "request-body-deadline-exceeded", 403);
                return;
            }
            Some(phase) => {
                if socket
                    .set_read_timeout(Some(phase.min(config.limits.io_timeout)))
                    .is_err()
                {
                    return;
                }
            }
        }
        let remaining = (head.body_length - body.len()).min(buffer.len());
        match socket.read(&mut buffer[..remaining]) {
            Ok(0) | Err(_) => {
                refuser.refuse(socket, destination, "incomplete-request-body", 403);
                return;
            }
            Ok(count) => body.extend_from_slice(&buffer[..count]),
        }
    }
    if shared.stop.load(Ordering::Acquire) {
        return;
    }
    let (scheme, addresses) = match vetted_addresses(&head.destination, &config.outbound) {
        Ok(value) => value,
        Err(_) => {
            refuser.refuse(socket, destination, "unsafe-upstream-resolution", 403);
            return;
        }
    };
    if shared.stop.load(Ordering::Acquire) {
        return;
    }
    let authority = head.destination.to_string();
    let credential = served
        .foreign
        .as_ref()
        .map_or(&config.credential, |profile| {
            profile.credential(&head.destination)
        });
    let own = served.foreign.is_some();
    let mut outgoing = match head_lines(&head, &authority, &config.limits, own)
        .and_then(|lines| finish_head(lines, credential, None, &config.limits))
    {
        Ok(value) => value,
        Err(_) => {
            refuser.refuse(socket, destination, "invalid-proxy-credential", 502);
            return;
        }
    };
    // Story 38.3 — a foreign run's request is decided before the meter and before any connection: the operation is the
    // head the proxy will write (without the credential) and the one buffered body.
    let decided_lines = match served.foreign {
        Some(_) => match head_lines(&head, &authority, &config.limits, true) {
            Ok(value) => value,
            Err(_) => {
                refuser.refuse(socket, destination, "invalid-request-head", 403);
                return;
            }
        },
        None => Vec::new(),
    };
    let mut gated = None;
    if let Some(profile) = &served.foreign {
        let operation = Operation {
            method: head.method,
            destination: &head.destination,
            scheme,
            addresses: &addresses,
            head: &decided_lines,
            credentialed: !matches!(credential, Credential::None),
            body: &body,
            path_len: head.path.len(),
            stopping: &shared.stop,
        };
        let permit = match profile.gate.decide(
            &operation,
            refuser.arrival.unwrap_or_else(|| profile.gate.arrival()),
        ) {
            Ok(permit) => permit,
            Err(refusal) => {
                refuser.seq = refusal.seq;
                refuser.refuse(socket, destination, refusal.code, 403);
                return;
            }
        };
        refuser.seq = Some(permit.seq());
        // What is written is the decided lines followed by the Host's own, so the send can be checked against
        // the very buffer it writes.
        let id = profile
            .gate
            .names_operation_to(&head.destination)
            .then(|| permit.operation_id());
        outgoing = match finish_head(decided_lines.clone(), credential, id, &config.limits) {
            Ok(value) => value,
            Err(_) => {
                refuser.refuse(socket, destination, "invalid-proxy-credential", 502);
                return;
            }
        };
        gated = Some((profile, permit, operation));
    }
    // The meter decides BEFORE the upstream connect (Story 35.5, D-35.5-01 A): a refusal opens no
    // upstream connection and sends no byte. `metered` finishes the observer on every exit below,
    // including an early return, so whatever `begin` reserved is never left held.
    let mut metered = Metered {
        observer: None,
        gated: None,
        reason: None,
        shared,
    };
    if let Some(usage) = config.usage.as_ref() {
        match usage.begin(&Attempt {
            destination: &head.destination,
            method: head.method,
            route: head.path.split('?').next().unwrap_or(head.path),
            body: &body,
            content_encoded: head
                .headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("content-encoding")),
        }) {
            Ok(BeginOutcome::Metered(observer)) => metered.observer = Some(observer),
            Ok(BeginOutcome::Unmetered) => {}
            Ok(BeginOutcome::Refused(code)) => {
                refuser.refuse_with_body(socket, destination, code, 503, code);
                return;
            }
            Err(JournalError) => {
                refuser.refuse(socket, destination, "usage-journal-unavailable", 502);
                return;
            }
        }
    }
    let unjournaled = std::cell::Cell::new(false);
    let dispatched = std::cell::Cell::new(false);
    let denied = std::cell::Cell::new(None);
    let left_gate = std::cell::Cell::new(false);
    // The meter's confirmation: from the first byte the provider may bill, so a failure mid-send (or a crash) is
    // still one outcome. A record that cannot be confirmed dispatches nothing: the request is refused with a closed
    // reason and the next one asks the journal again.
    let confirm = |metered: &mut Metered<'_>| {
        let Some(observer) = metered.observer.as_mut() else {
            return Ok(());
        };
        observer.dispatch().map_err(|_| {
            unjournaled.set(true);
            io::Error::other("usage journal write failed")
        })
    };
    // Story 38.3 — a foreign run's request is fully authorized before its destination is contacted: a refusal opens
    // no connection, and an endpoint learns of no request the Host refused. The permit is consumed against the very
    // buffers that will be written; they do not change afterwards.
    let authorized = gated
        .as_ref()
        .map_or(Ok(()), |(profile, permit, operation)| {
            let gate = &profile.gate;
            shared.admit()?;
            confirm(&mut metered)?;
            let writing = Operation {
                head: &outgoing[..decided_lines.len()],
                body: &body,
                ..*operation
            };
            if let Err(code) = permit
                .consume(gate.run_id(), &writing)
                .and_then(|()| gate.dispatch(permit))
            {
                denied.set(Some(code));
                return Err(io::Error::other("the operation may not be sent"));
            }
            left_gate.set(true);
            Ok(())
        });
    let response = authorized.and_then(|()| {
        Connection::connect(
            &head.destination.host,
            scheme == "https",
            &addresses,
            config.limits.io_timeout,
            |socket, start| shared.dial(id, socket, start),
        )
        .and_then(|mut connection| {
            shared.admit()?;
            // A CLI Worker's attempt is confirmed here, armed before the write and durable first.
            if gated.is_none() {
                confirm(&mut metered)?;
            }
            // Connecting or the confirmation may have waited. Whoever fences a foreign run clears its liveness first and
            // then latches this proxy, which shuts every registered upstream: a send that reads the run as live here is
            // on a socket the latch closes, and one that reads later is refused.
            if let Some((profile, permit, _)) = &gated {
                if let Err(code) = profile.gate.still(permit) {
                    denied.set(Some(code));
                    return Err(io::Error::other("the operation may no longer be sent"));
                }
            }
            shared.admit()?;
            dispatched.set(true);
            connection.send(&outgoing, &body)?;
            connection.response(head.method, &config.limits)
        })
    });
    if left_gate.get() {
        metered.gated = gated.map(|(profile, permit, _)| (&*profile.gate, permit));
        // Its end is what the gate records from here: no second, refusing row.
        refuser.departed = true;
    }
    let mut response = match response {
        Ok(response) => response,
        Err(error) => {
            let reason = if let Some(code) = denied.get() {
                code
            } else if unjournaled.get() {
                "usage-journal-unavailable"
            } else if error.kind() == io::ErrorKind::InvalidData {
                "invalid-upstream-head"
            } else {
                "upstream-transport-failed"
            };
            // Until the first write was admitted nothing was sent; from there the provider may
            // have billed it.
            metered.reason = Some(reason);
            metered.finish(if dispatched.get() {
                StreamEnd::NotDelivered
            } else {
                StreamEnd::NotSent
            });
            let code_status = if denied.get().is_some() { 403 } else { 502 };
            refuser.refuse(socket, destination, reason, code_status);
            return;
        }
    };
    let status = response.status;
    if !(200..300).contains(&status) {
        let client_status = if (400..600).contains(&status) {
            status
        } else {
            403
        };
        let reason = if (300..400).contains(&status) {
            "upstream-redirect-forbidden"
        } else {
            "upstream-request-refused"
        };
        metered.finish(StreamEnd::NotDelivered);
        refuser.refuse(socket, destination, reason, client_status);
        return;
    }
    let response_head = match success_head(&response, &config.limits) {
        Ok(value) => value,
        Err(_) => {
            metered.finish(StreamEnd::NotDelivered);
            refuser.refuse(socket, destination, "invalid-upstream-head", 502);
            return;
        }
    };
    if shared.stop.load(Ordering::Acquire) {
        return;
    }
    if socket.write_all(&response_head).is_err() {
        metered.finish(StreamEnd::ClientGone);
        return;
    }
    if head.method == "HEAD" || status == 204 || status == 205 {
        metered.finish(StreamEnd::Complete);
        return;
    }
    if response.headers.iter().any(|(name, value)| {
        name == "content-encoding" && !value.trim().eq_ignore_ascii_case("identity")
    }) {
        // The meter cannot read it; the exchange itself is not over.
        metered.finish_usage(StreamEnd::Encoded);
    }
    loop {
        if shared.stop.load(Ordering::Acquire) {
            return;
        }
        match response.read(&mut buffer) {
            Ok(0) => {
                metered.finish(StreamEnd::Complete);
                return;
            }
            Ok(count) => {
                if shared.stop.load(Ordering::Acquire) {
                    return;
                }
                metered.chunk(&buffer[..count]);
                if socket.write_all(&buffer[..count]).is_err() {
                    metered.finish(StreamEnd::ClientGone);
                    return;
                }
            }
            Err(_) => {
                if shared.stop.load(Ordering::Acquire) {
                    return;
                }
                metered.finish(StreamEnd::Interrupted);
                // Success headers are already on the wire; only close, never append a
                // fake HTTP error to SSE. Still confirm the refusal before returning.
                if refuser
                    .record(destination, "upstream-stream-failed", status)
                    .is_err()
                {
                    shared.fail("egress refusal journal confirmation failed");
                }
                return;
            }
        }
    }
}

fn hop_header(name: &str) -> bool {
    [
        "connection",
        "keep-alive",
        "proxy-connection",
        "proxy-authenticate",
        "proxy-authorization",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ]
    .iter()
    .any(|field| name.eq_ignore_ascii_case(field))
}

fn success_head(response: &Response, limits: &Limits) -> io::Result<Vec<u8>> {
    let connection_options: Vec<_> = response
        .headers
        .iter()
        .filter(|(name, _)| name == "connection")
        .flat_map(|(_, value)| value.split(',').map(str::trim))
        .collect();
    let mut bytes =
        format!("HTTP/1.1 {} OK\r\nConnection: close\r\n", response.status).into_bytes();
    // Decode chunk framing only. Content-Encoding remains intact for the client.
    for (name, value) in &response.headers {
        if hop_header(name)
            || name.starts_with("x-maos-")
            || matches_critical(name)
            || connection_options
                .iter()
                .any(|option| name.eq_ignore_ascii_case(option))
        {
            continue;
        }
        append_parts(
            &mut bytes,
            &[name.as_bytes(), b": ", value.as_bytes(), b"\r\n"],
            limits.header_bytes,
        )?;
    }
    append_parts(&mut bytes, &[b"\r\n"], limits.header_bytes)?;
    Ok(bytes)
}

/// The request line and every forwarded header, without the Host's own lines or the blank line.
fn head_lines(
    head: &Head<'_>,
    authority: &str,
    limits: &Limits,
    foreign: bool,
) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(limits.header_bytes.min(4096));
    append_parts(
        &mut bytes,
        &[
            head.method.as_bytes(),
            b" ",
            head.path.as_bytes(),
            b" HTTP/1.1\r\nHost: ",
            authority.as_bytes(),
            b"\r\nConnection: close\r\nAccept-Encoding: identity\r\nContent-Length: ",
            head.body_length.to_string().as_bytes(),
            b"\r\n",
        ],
        limits.header_bytes,
    )?;
    for (name, value) in &head.headers {
        if !matches_critical(name)
            && !hop_header(name)
            // A foreign agent may not speak in the Host's own header names.
            && !(foreign && name.to_ascii_lowercase().starts_with("x-maos-"))
            && !name.eq_ignore_ascii_case("accept-encoding")
            && !head
                .connection_tokens
                .iter()
                .any(|option| name.eq_ignore_ascii_case(option))
        {
            append_parts(
                &mut bytes,
                &[name.as_bytes(), b": ", value.as_bytes(), b"\r\n"],
                limits.header_bytes,
            )?;
        }
    }
    Ok(bytes)
}

/// Append the Host's own lines (the credential, the operation id) and end the head.
fn finish_head(
    mut bytes: Vec<u8>,
    credential: &Credential,
    operation_id: Option<&[u8; 16]>,
    limits: &Limits,
) -> io::Result<Vec<u8>> {
    match credential {
        Credential::Bearer(key) | Credential::ApiKey(key) => {
            if key
                .bytes()
                .any(|byte| byte < 32 || byte == 127 || !byte.is_ascii())
            {
                return Err(invalid("invalid vendor credential"));
            }
            let prefix: &[u8] = if matches!(credential, Credential::Bearer(_)) {
                b"Authorization: Bearer "
            } else {
                b"x-api-key: "
            };
            append_parts(
                &mut bytes,
                &[prefix, key.as_bytes(), b"\r\n"],
                limits.header_bytes,
            )?;
        }
        Credential::None => {}
    }
    if let Some(id) = operation_id {
        append_parts(
            &mut bytes,
            &[
                b"X-Maos-Operation-Id: ",
                crate::foreign::operation_id_text(id).as_bytes(),
                b"\r\n",
            ],
            limits.header_bytes,
        )?;
    }
    append_parts(&mut bytes, &[b"\r\n"], limits.header_bytes)?;
    Ok(bytes)
}

fn append_parts(bytes: &mut Vec<u8>, parts: &[&[u8]], limit: usize) -> io::Result<()> {
    let mut length = bytes.len();
    for part in parts {
        length = length
            .checked_add(part.len())
            .filter(|length| *length <= limit)
            .ok_or_else(|| invalid("proxy headers exceed limit"))?;
    }
    for part in parts {
        bytes.extend_from_slice(part);
    }
    Ok(())
}

/// Vet the upstream once (D-35.3-03 A): a literal loopback destination is plain `http`, every
/// other destination `https`; a declaration matches only the scheme the proxy will use. Names
/// resolve through the injected resolver (D-35.3-04 C), every answer must pass, and the
/// connection is made only to what passed.
fn vetted_addresses(
    destination: &EgressDestination,
    outbound: &StreamPolicy,
) -> io::Result<(&'static str, VettedAddrs)> {
    let plain = destination
        .host
        .parse::<Ipv4Addr>()
        .is_ok_and(|ip| ip.is_loopback());
    let (scheme, name) = if plain {
        (Scheme::Http, "http")
    } else {
        (Scheme::Https, "https")
    };
    let addresses = outbound
        .vet(scheme, &destination.host, destination.port)
        .map_err(|_| invalid("unsafe upstream resolution"))?;
    Ok((name, addresses))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Answer(Vec<std::net::IpAddr>);

    impl maos_domain::outbound::ResolveHost for Answer {
        fn resolve(
            &self,
            _host: &str,
            _port: u16,
        ) -> Result<Vec<std::net::IpAddr>, maos_domain::outbound::ResolveFailed> {
            Ok(self.0.clone())
        }
    }

    fn vet(answers: &[&str]) -> io::Result<(&'static str, VettedAddrs)> {
        let policy = StreamPolicy::new(
            maos_domain::outbound::OutboundPolicy::strict(),
            Arc::new(Answer(answers.iter().map(|a| a.parse().unwrap()).collect())),
        );
        let destination: EgressDestination = "api.example.com:443".to_owned().try_into().unwrap();
        vetted_addresses(&destination, &policy)
    }

    /// 23-0b: a resolved answer in 3fff::/20 (RFC 9637 documentation) is
    /// refused like any other non-public answer; its neighbours are not.
    #[test]
    fn a_resolved_answer_in_the_rfc_9637_block_is_refused() {
        for refused in ["3fff::1", "3fff:fff:ffff:ffff:ffff:ffff:ffff:ffff"] {
            assert!(vet(&[refused]).is_err(), "{refused}");
        }
        for admitted in ["3fff:1000::1", "3ffe:ffff::1", "2606:4700::1111"] {
            assert!(vet(&[admitted]).is_ok(), "{admitted}");
        }
        assert!(vet(&[]).is_err());
        assert!(vet(&["2606:4700::1111", "3fff::1"]).is_err());
    }
}
