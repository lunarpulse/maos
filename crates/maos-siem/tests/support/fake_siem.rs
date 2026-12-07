//! Story 23-4 — the in-process fake SIEM: a rustls server on `127.0.0.1:0` with an `rcgen` CA.
//!
//! No sleeps: every wait is a channel receive or a gate the test opens. A connection is read
//! on the server's own thread; each one ends in exactly one [`Event`]. Shared by
//! `maos-siem/tests/tls_sink_23_4.rs` and `maos-bin/tests/siem_network_23_4.rs` through
//! `#[path]`, so it takes only `rustls`, `rcgen` and `maos-domain`.
#![allow(dead_code)]

use std::collections::HashSet;
use std::io::Read;
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use maos_domain::outbound::{ResolveFailed, ResolveHost};
use rcgen::{BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, KeyPair};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::server::WebPkiClientVerifier;
use rustls::{RootCertStore, ServerConfig, ServerConnection};

/// The outer deadline every wait on the fake is bounded by (never an assertion on speed).
pub const OUTER: Duration = Duration::from_secs(30);

// ── PKI ──────────────────────────────────────────────────────────────────────

pub struct Ca {
    pub pem: String,
    der: CertificateDer<'static>,
    cert: rcgen::Certificate,
    key: KeyPair,
}

pub struct Leaf {
    pub cert_pem: String,
    pub key_pem: String,
    der: CertificateDer<'static>,
    key_der: Vec<u8>,
}

impl Ca {
    pub fn new(name: &str) -> Self {
        let key = KeyPair::generate().expect("ca key");
        let mut params = CertificateParams::new(vec![name.to_string()]).expect("ca params");
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let cert = params.self_signed(&key).expect("ca cert");
        Self {
            pem: cert.pem(),
            der: cert.der().clone(),
            cert,
            key,
        }
    }

    pub fn der(&self) -> CertificateDer<'static> {
        self.der.clone()
    }

    pub fn server(&self, name: &str) -> Leaf {
        self.leaf(name, ExtendedKeyUsagePurpose::ServerAuth)
    }

    pub fn client(&self, name: &str) -> Leaf {
        self.leaf(name, ExtendedKeyUsagePurpose::ClientAuth)
    }

    /// A server certificate with many extra SAN names: its handshake flight is several kB,
    /// so a relay that hands it over one byte at a time takes measurably long.
    pub fn server_padded(&self, name: &str) -> Leaf {
        let mut names = vec![name.to_string()];
        names.extend((0..300).map(|i| format!("padding-name-{i:04}.example.test")));
        self.leaf_named(names, ExtendedKeyUsagePurpose::ServerAuth)
    }

    fn leaf(&self, name: &str, usage: ExtendedKeyUsagePurpose) -> Leaf {
        self.leaf_named(vec![name.to_string()], usage)
    }

    fn leaf_named(&self, names: Vec<String>, usage: ExtendedKeyUsagePurpose) -> Leaf {
        let key = KeyPair::generate().expect("leaf key");
        let mut params = CertificateParams::new(names).expect("leaf params");
        params.extended_key_usages = vec![usage];
        let cert = params
            .signed_by(&key, &self.cert, &self.key)
            .expect("leaf cert");
        Leaf {
            cert_pem: cert.pem(),
            key_pem: key.serialize_pem(),
            der: cert.der().clone(),
            key_der: key.serialize_der(),
        }
    }
}

// ── gates ────────────────────────────────────────────────────────────────────

/// What a wait on a [`Gate`] ended in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waited {
    Open,
    /// [`OUTER`] passed with the gate closed.
    TimedOut,
    /// The fixture was torn down ([`Gate::abort`]).
    Aborted,
}

/// A latch the test opens; waiters block on it (bounded by [`OUTER`]).
#[derive(Clone)]
pub struct Gate(Arc<(Mutex<GateState>, Condvar)>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum GateState {
    Closed,
    Open,
    Aborted,
}

impl Gate {
    pub fn new(open: bool) -> Self {
        let state = if open {
            GateState::Open
        } else {
            GateState::Closed
        };
        Self(Arc::new((Mutex::new(state), Condvar::new())))
    }

    pub fn open(&self) {
        let mut state = self.0 .0.lock().unwrap();
        if *state == GateState::Closed {
            *state = GateState::Open;
        }
        self.0 .1.notify_all();
    }

    pub fn close(&self) {
        let mut state = self.0 .0.lock().unwrap();
        if *state == GateState::Open {
            *state = GateState::Closed;
        }
    }

    /// Wake every waiter WITHOUT releasing it (teardown).
    pub fn abort(&self) {
        *self.0 .0.lock().unwrap() = GateState::Aborted;
        self.0 .1.notify_all();
    }

    /// Wait until opened, timed out or aborted.
    pub fn wait(&self) -> Waited {
        let guard = self.0 .0.lock().unwrap();
        let (guard, _) = self
            .0
             .1
            .wait_timeout_while(guard, OUTER, |state| *state == GateState::Closed)
            .unwrap();
        match *guard {
            GateState::Open => Waited::Open,
            GateState::Closed => Waited::TimedOut,
            GateState::Aborted => Waited::Aborted,
        }
    }

    /// `true` only when the gate was opened (a timeout or an abort is `false`).
    pub fn wait_open(&self) -> bool {
        self.wait() == Waited::Open
    }
}

/// How the next connection is treated.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Complete the handshake, then stop reading until `alert_hold` opens (a write that blocks).
    StopReading,
    /// Complete the handshake, then close (alert and FIN) WITHOUT reading anything.
    CloseWithoutReading,
    /// Read to the client's `close_notify`, then (after the ack gate) answer with ours.
    Ack,
    /// Read the batch, then drop the TCP stream without a `close_notify`.
    CloseWithoutNotify,
    /// Accept the TCP connection and do nothing until the handshake gate opens.
    HoldHandshake,
    /// Complete the handshake, send `close_notify` and close the TCP stream at once.
    CloseFirst,
    /// Read and acknowledge normally but report no bytes (the collector did not keep them).
    DiscardThenAck,
}

/// What one connection ended in.
#[derive(Debug)]
pub enum Event {
    /// The batch was read through the client's `close_notify` and answered with ours.
    Acked {
        bytes: Vec<u8>,
        version: String,
        suite: String,
    },
    /// The batch was read but never answered (reset, or the mode said so).
    Unacked { bytes: Vec<u8> },
    /// The TLS handshake or a record was refused (the server's reason, for diagnosis only).
    Refused(String),
    /// A connection is being held: accepted in [`Mode::HoldHandshake`] with its ClientHello
    /// read, or (in [`Mode::StopReading`]) past its handshake with reads stopped.
    Held,
    /// A gate the test was to open stayed closed past the bound: the fixture closed WITHOUT
    /// sending the alert or the acknowledgement (so the test fails instead of passing on a
    /// timeout-open).
    GateTimedOut,
    /// The fixture was torn down while a gate was held: nothing was released.
    Aborted,
    /// The acknowledgement (our `close_notify`) could not be written: NOT an acknowledgement.
    AckWriteFailed { bytes: Vec<u8> },
}

#[derive(Default)]
pub struct Options {
    /// Require a client certificate issued by this CA (its DER certificate).
    pub require_client_ca: Option<CertificateDer<'static>>,
    /// Offer only TLS 1.2 with `TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256`.
    pub tls12_ecdhe_gcm_only: bool,
    /// Start with the ack gate closed: the server reads a batch but does not answer its
    /// `close_notify` until the test opens `ack_gate`.
    pub hold_ack: bool,
    /// Send no TLS 1.3 session tickets: the only bytes after the handshake are then the ones
    /// the test scripts (the alert), so their size is known.
    pub no_tickets: bool,
}

pub struct FakeSiem {
    /// Held closed, `Mode::CloseWithoutReading` waits before it sends its alert.
    pub alert_hold: Gate,
    /// Opened once that alert has been written to the socket.
    pub alert_sent: Gate,
    pub addr: SocketAddr,
    pub events: Receiver<Event>,
    /// Held closed, the server does not answer a `close_notify`.
    pub ack_gate: Gate,
    pub handshake_gate: Gate,
    mode: Arc<Mutex<Mode>>,
    stop: Arc<AtomicBool>,
    /// The connection being served, so teardown can interrupt its active I/O.
    active: Arc<Mutex<Option<TcpStream>>>,
    handle: Option<JoinHandle<()>>,
}

impl FakeSiem {
    /// The server configuration the fake serves with (also used for in-memory handshakes).
    pub fn server_config(leaf: &Leaf, options: &Options) -> Arc<ServerConfig> {
        let provider = {
            let mut provider = rustls::crypto::ring::default_provider();
            if options.tls12_ecdhe_gcm_only {
                provider.cipher_suites = vec![
                    rustls::crypto::ring::cipher_suite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256,
                ];
            }
            Arc::new(provider)
        };
        let builder = ServerConfig::builder_with_provider(Arc::clone(&provider));
        let builder = if options.tls12_ecdhe_gcm_only {
            builder.with_protocol_versions(&[&rustls::version::TLS12])
        } else {
            builder.with_safe_default_protocol_versions()
        }
        .expect("server versions");
        let builder = match &options.require_client_ca {
            Some(ca_der) => {
                let mut roots = RootCertStore::empty();
                roots.add(ca_der.clone()).expect("client ca");
                let verifier =
                    WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider)
                        .build()
                        .expect("client verifier");
                builder.with_client_cert_verifier(verifier)
            }
            None => builder.with_no_client_auth(),
        };
        let mut config = builder
            .with_single_cert(
                vec![leaf.der.clone()],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf.key_der.clone())),
            )
            .expect("server cert");
        if options.no_tickets {
            config.send_tls13_tickets = 0;
        }
        Arc::new(config)
    }

    pub fn start(leaf: &Leaf, options: Options) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fake siem");
        Self::start_on(listener, leaf, options)
    }

    pub fn start_on(listener: TcpListener, leaf: &Leaf, options: Options) -> Self {
        let config = Self::server_config(leaf, &options);

        let addr = listener.local_addr().expect("fake siem addr");
        let (sender, events) = channel();
        let ack_gate = Gate::new(!options.hold_ack);
        let handshake_gate = Gate::new(false);
        let alert_hold = Gate::new(true);
        let alert_sent = Gate::new(false);
        let mode = Arc::new(Mutex::new(Mode::Ack));
        let stop = Arc::new(AtomicBool::new(false));
        let active = Arc::new(Mutex::new(None::<TcpStream>));
        let handle = {
            let (ack, hold, mode, stop, active) = (
                ack_gate.clone(),
                handshake_gate.clone(),
                Arc::clone(&mode),
                Arc::clone(&stop),
                Arc::clone(&active),
            );
            let gates = Gates {
                alert_hold: alert_hold.clone(),
                alert_sent: alert_sent.clone(),
            };
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    if stop.load(Ordering::SeqCst) {
                        return;
                    }
                    let Ok(stream) = stream else { continue };
                    let _ = stream.set_write_timeout(Some(OUTER));
                    *active.lock().unwrap() = stream.try_clone().ok();
                    if stop.load(Ordering::SeqCst) {
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                        *active.lock().unwrap() = None;
                        return;
                    }
                    let mode = *mode.lock().unwrap();
                    serve(
                        stream,
                        Arc::clone(&config),
                        mode,
                        &ack,
                        &hold,
                        &gates,
                        &sender,
                    );
                    *active.lock().unwrap() = None;
                }
            })
        };
        Self {
            addr,
            alert_hold,
            alert_sent,
            events,
            ack_gate,
            handshake_gate,
            mode,
            stop,
            active,
            handle: Some(handle),
        }
    }

    pub fn set_mode(&self, mode: Mode) {
        *self.mode.lock().unwrap() = mode;
    }

    /// The next connection's outcome, bounded by [`OUTER`].
    pub fn next_event(&self) -> Event {
        self.events
            .recv_timeout(OUTER)
            .expect("the fake SIEM saw no connection end")
    }

    /// Every event already queued (never blocks).
    pub fn drain(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }

    /// Stop the server thread and join it.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Teardown ABORTS every gate (a waiter ends without releasing anything).
        self.ack_gate.abort();
        self.handshake_gate.abort();
        self.alert_hold.abort();
        // Interrupt any I/O the worker is blocked in (a read or a write to a peer that
        // stopped reading); the worker registers its stream before serving, then re-checks
        // `stop`, so one of the two sides always sees the other.
        if let Some(active) = self.active.lock().unwrap().as_ref() {
            let _ = active.shutdown(std::net::Shutdown::Both);
        }
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            handle.join().expect("fake SIEM thread");
        }
    }
}

impl Drop for FakeSiem {
    fn drop(&mut self) {
        if self.handle.is_some() {
            self.shutdown();
        }
    }
}

struct Gates {
    alert_hold: Gate,
    alert_sent: Gate,
}

fn serve(
    mut tcp: TcpStream,
    config: Arc<ServerConfig>,
    mode: Mode,
    ack: &Gate,
    hold: &Gate,
    gates: &Gates,
    events: &Sender<Event>,
) {
    let _ = tcp.set_read_timeout(Some(OUTER));
    let mut conn = ServerConnection::new(config).expect("server connection");
    if mode == Mode::HoldHandshake {
        // `Held` means the collector HAS the ClientHello and its own flight is ready: the
        // handshake is parked, and stays parked until the test opens the gate. The gate
        // cannot open by timing out: a connection still held after OUTER is dropped.
        while !conn.wants_write() {
            match conn.read_tls(&mut tcp) {
                Ok(0) | Err(_) => {
                    let _ = events.send(Event::Unacked { bytes: Vec::new() });
                    return;
                }
                Ok(_) => {}
            }
            if conn.process_new_packets().is_err() {
                let _ = events.send(Event::Refused("hello".to_owned()));
                return;
            }
        }
        let _ = events.send(Event::Held);
        match hold.wait() {
            Waited::Open => {}
            Waited::TimedOut => {
                let _ = events.send(Event::GateTimedOut);
                return;
            }
            Waited::Aborted => {
                let _ = events.send(Event::Aborted);
                return;
            }
        }
        while conn.wants_write() {
            if conn.write_tls(&mut tcp).is_err() {
                let _ = events.send(Event::Unacked { bytes: Vec::new() });
                return;
            }
        }
    }
    if mode == Mode::CloseWithoutReading {
        serve_close_without_reading(tcp, conn, gates, events);
        return;
    }
    let mut bytes = Vec::new();
    loop {
        match conn.read_tls(&mut tcp) {
            Ok(0) | Err(_) => {
                let _ = events.send(Event::Unacked { bytes });
                return;
            }
            Ok(_) => {}
        }
        let state = match conn.process_new_packets() {
            Ok(state) => state,
            Err(error) => {
                let _ = conn.write_tls(&mut tcp);
                let _ = events.send(Event::Refused(error.to_string()));
                return;
            }
        };
        if mode == Mode::StopReading && !conn.is_handshaking() {
            // Handshake complete, then the collector STOPS READING (a full receive window):
            // the client's write blocks until the test opens `alert_hold`.
            while conn.wants_write() {
                if conn.write_tls(&mut tcp).is_err() {
                    let _ = events.send(Event::Unacked { bytes });
                    return;
                }
            }
            // The handshake is complete and reads have stopped: the test may now rely on both.
            let _ = events.send(Event::Held);
            match gates.alert_hold.wait() {
                Waited::Open => {}
                Waited::TimedOut => {
                    let _ = events.send(Event::GateTimedOut);
                    return;
                }
                Waited::Aborted => {
                    let _ = events.send(Event::Aborted);
                    return;
                }
            }
            let _ = events.send(Event::Unacked { bytes });
            return;
        }
        let readable = state.plaintext_bytes_to_read();
        if readable > 0 {
            let mut chunk = vec![0_u8; readable];
            conn.reader().read_exact(&mut chunk).expect("plaintext");
            bytes.extend_from_slice(&chunk);
        }
        if mode == Mode::CloseFirst && !conn.is_handshaking() {
            conn.send_close_notify();
        }
        while conn.wants_write() {
            if conn.write_tls(&mut tcp).is_err() {
                let _ = events.send(Event::Unacked { bytes });
                return;
            }
        }
        if mode == Mode::CloseFirst && !conn.is_handshaking() {
            // The collector closes first: its close_notify and the FIN leave with the last
            // handshake flight, before it has read (or been sent a close for) the batch. It
            // then keeps draining the client's bytes so the close is not a reset.
            let _ = tcp.shutdown(std::net::Shutdown::Write);
            let mut sink = [0_u8; 4096];
            while matches!(std::io::Read::read(&mut tcp, &mut sink), Ok(n) if n > 0) {}
            let _ = events.send(Event::Unacked { bytes });
            return;
        }
        if state.peer_has_closed() {
            break;
        }
    }
    if mode == Mode::CloseWithoutNotify {
        let _ = events.send(Event::Unacked { bytes });
        return;
    }
    if mode == Mode::DiscardThenAck {
        // A collector that closes properly without having kept the batch: from the TLS layer
        // this is indistinguishable from an acknowledgement (RFC 5425 has no application ack).
        bytes.clear();
    }
    match ack.wait() {
        Waited::Open => {}
        // The test never opened the ack gate: close WITHOUT an acknowledgement and say so.
        Waited::TimedOut => {
            let _ = events.send(Event::GateTimedOut);
            return;
        }
        // The fixture is being torn down: a held acknowledgement is never released as one.
        Waited::Aborted => {
            let _ = events.send(Event::Aborted);
            return;
        }
    }
    let version = conn
        .protocol_version()
        .map_or_else(String::new, |v| format!("{v:?}"));
    let suite = conn
        .negotiated_cipher_suite()
        .map_or_else(String::new, |s| format!("{:?}", s.suite()));
    conn.send_close_notify();
    while conn.wants_write() {
        if conn.write_tls(&mut tcp).is_err() {
            // The alert did not leave: the collector did NOT acknowledge.
            let _ = events.send(Event::AckWriteFailed { bytes });
            return;
        }
    }
    // `Acked` only once the whole alert is written.
    let _ = events.send(Event::Acked {
        bytes,
        version,
        suite,
    });
}

// ── helpers ──────────────────────────────────────────────────────────────────

/// Split RFC 5425 octet-counted frames (`MSG-LEN SP SYSLOG-MSG`); panics on a malformed stream.
pub fn octet_frames(bytes: &[u8]) -> Vec<String> {
    let (mut frames, mut at) = (Vec::new(), 0);
    while at < bytes.len() {
        let space = bytes[at..]
            .iter()
            .position(|b| *b == b' ')
            .expect("MSG-LEN is followed by SP");
        let len: usize = std::str::from_utf8(&bytes[at..at + space])
            .expect("MSG-LEN is ASCII")
            .parse()
            .expect("MSG-LEN is a number");
        let start = at + space + 1;
        frames.push(String::from_utf8(bytes[start..start + len].to_vec()).expect("UTF-8 frame"));
        at = start + len;
    }
    frames
}

/// The `externalId=` value of every frame.
pub fn external_ids(frames: &[String]) -> Vec<String> {
    frames
        .iter()
        .map(|frame| {
            let rest = frame
                .rsplit(" externalId=")
                .next()
                .expect("every frame carries externalId");
            rest.trim_end().to_owned()
        })
        .collect()
}

pub fn id_set(ids: &[String]) -> HashSet<String> {
    ids.iter().cloned().collect()
}

/// A resolver that answers `host` from a script (the last answer repeats) and counts calls.
pub struct StubResolver {
    host: String,
    answers: Vec<Vec<IpAddr>>,
    pub calls: AtomicUsize,
}

impl StubResolver {
    pub fn new(host: &str, answers: Vec<Vec<IpAddr>>) -> Arc<Self> {
        Arc::new(Self {
            host: host.to_owned(),
            answers,
            calls: AtomicUsize::new(0),
        })
    }

    pub fn loopback(host: &str) -> Arc<Self> {
        Self::new(host, vec![vec![IpAddr::from([127, 0, 0, 1])]])
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl ResolveHost for StubResolver {
    fn resolve(&self, host: &str, _port: u16) -> Result<Vec<IpAddr>, ResolveFailed> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst);
        if host != self.host {
            return Err(ResolveFailed);
        }
        let index = call.min(self.answers.len() - 1);
        Ok(self.answers[index].clone())
    }
}

/// `Mode::CloseWithoutReading`. The handshake is completed ONE TLS RECORD AT A TIME (the raw
/// bytes are buffered here and rustls is fed a single record per step), and feeding stops the
/// moment `is_handshaking()` turns false: whatever application data the client sent behind its
/// Finished (TLS 1.3 may put both in one TCP read) is never given to rustls, so it is never
/// decrypted. The step's `plaintext_bytes_to_read()` must be ZERO before the alert is released,
/// else this is a FIXTURE DEFECT and the connection ends as `Event::Refused`.
fn serve_close_without_reading(
    mut tcp: TcpStream,
    mut conn: ServerConnection,
    gates: &Gates,
    events: &Sender<Event>,
) {
    let unacked = || Event::Unacked { bytes: Vec::new() };
    let mut raw: Vec<u8> = Vec::new();
    let mut chunk = [0_u8; 4096];
    let mut pending = 0_usize;
    while conn.is_handshaking() {
        let len = loop {
            if raw.len() >= 5 {
                let len = 5 + usize::from(u16::from_be_bytes([raw[3], raw[4]]));
                if raw.len() >= len {
                    break len;
                }
            }
            match tcp.read(&mut chunk) {
                Ok(0) | Err(_) => {
                    let _ = events.send(unacked());
                    return;
                }
                Ok(n) => raw.extend_from_slice(&chunk[..n]),
            }
        };
        let record: Vec<u8> = raw.drain(..len).collect();
        let mut input = std::io::Cursor::new(record);
        while (input.position() as usize) < len {
            if conn.read_tls(&mut input).is_err() {
                let _ = events.send(unacked());
                return;
            }
        }
        match conn.process_new_packets() {
            Ok(state) => pending = state.plaintext_bytes_to_read(),
            Err(error) => {
                let _ = conn.write_tls(&mut tcp);
                let _ = events.send(Event::Refused(error.to_string()));
                return;
            }
        }
        while conn.wants_write() {
            if conn.write_tls(&mut tcp).is_err() {
                let _ = events.send(unacked());
                return;
            }
        }
    }
    if pending != 0 {
        let _ = events.send(Event::Refused(format!(
            "fixture defect: {pending} application byte(s) were decrypted before the alert"
        )));
        return;
    }
    match gates.alert_hold.wait() {
        Waited::Open => {}
        Waited::TimedOut => {
            let _ = events.send(Event::GateTimedOut);
            return;
        }
        Waited::Aborted => {
            let _ = events.send(Event::Aborted);
            return;
        }
    }
    conn.send_close_notify();
    while conn.wants_write() {
        if conn.write_tls(&mut tcp).is_err() {
            let _ = events.send(unacked());
            return;
        }
    }
    gates.alert_sent.open();
    let _ = tcp.shutdown(std::net::Shutdown::Write);
    let mut sink = [0_u8; 4096];
    while matches!(tcp.read(&mut sink), Ok(n) if n > 0) {}
    let _ = events.send(unacked());
}
