#![cfg(all(unix, feature = "daemon"))]

//! Story 26.3 — the proxy's metering boundary: one observer per dispatched inference attempt, finished
//! exactly once on every exit path, never for a request refused before dispatch. The sink here is a
//! recorder; the daemon's real sink and rows are witnessed in `maos-bin`'s `egress_usage_26_3`.

mod support;
use maos_domain::host_grant::EgressDestination;
use maos_egress::{
    Allowlist, Attempt, BearerTable, BeginOutcome, Credential, JournalError, Limits, ProxyConfig,
    ProxyGuard, Refusal, RefusalSink, StreamEnd, UsageObserver, UsageSink,
};
use parking_lot::Mutex;
use std::{
    fs,
    io::{self, Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::{fs::PermissionsExt, net::UnixStream},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

/// Every refusal reason any rig's sink saw.
static REASONS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

struct Quiet;
impl RefusalSink for Quiet {
    fn confirm(&self, refusal: &Refusal<'_>) -> io::Result<()> {
        REASONS.lock().push(refusal.reason);
        Ok(())
    }
}

#[derive(Default)]
struct Recorder {
    begun: Mutex<Vec<(String, String)>>,
    finished: Mutex<Vec<(StreamEnd, Vec<u8>)>>,
    fail_finish: bool,
    /// The write-ahead confirmation fails.
    fail_begin: bool,
    /// The write-ahead confirmation parks here until released.
    hold_begin: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    entered: AtomicUsize,
}
struct Watch {
    seen: Vec<u8>,
    recorder: Arc<Recorder>,
}
struct Meter(Arc<Recorder>);
impl UsageSink for Meter {
    fn begin(&self, attempt: &Attempt<'_>) -> Result<BeginOutcome, JournalError> {
        let recorder = &self.0;
        recorder
            .begun
            .lock()
            .push((attempt.method.to_owned(), attempt.route.to_owned()));
        Ok(
            if attempt.method == "POST" && attempt.route == "/v1/messages" {
                BeginOutcome::Metered(Box::new(Watch {
                    seen: Vec::new(),
                    recorder: Arc::clone(recorder),
                }))
            } else {
                BeginOutcome::Unmetered
            },
        )
    }
}
impl UsageObserver for Watch {
    fn dispatch(&mut self) -> Result<(), JournalError> {
        // The write-ahead confirmation: after the connect, before the first request byte.
        self.recorder.entered.fetch_add(1, Ordering::SeqCst);
        if let Some(release) = self.recorder.hold_begin.lock().take() {
            let _ = release.recv();
        }
        if self.recorder.fail_begin {
            return Err(JournalError);
        }
        Ok(())
    }
    fn chunk(&mut self, bytes: &[u8]) {
        self.seen.extend_from_slice(bytes);
    }
    fn finish(self: Box<Self>, end: StreamEnd) -> io::Result<()> {
        self.recorder.finished.lock().push((end, self.seen));
        if self.recorder.fail_finish {
            return Err(io::Error::other("SYNTHETIC-REPLY-CONTENT"));
        }
        Ok(())
    }
}

struct Rig {
    _dir: tempfile::TempDir,
    proxy: ProxyGuard,
    bearer: String,
    authority: String,
    upstream: JoinHandle<()>,
    recorder: Arc<Recorder>,
    /// Connections the upstream accepted after serving its one request.
    late: Arc<AtomicUsize>,
}

/// A proxy to a loopback upstream that reads one request and then runs `serve`.
fn rig(fail_finish: bool, serve: impl FnOnce(TcpStream) + Send + 'static) -> Rig {
    rig_with(fail_finish, false, serve)
}

/// As [`rig`]; `linger` keeps the upstream listening afterwards and counts who connects.
fn rig_with(
    fail_finish: bool,
    linger: bool,
    serve: impl FnOnce(TcpStream) + Send + 'static,
) -> Rig {
    rig_full(fail_finish, linger, false, serve)
}

/// As [`rig_with`]; `reset` makes the upstream accept and drop the connection unread.
fn rig_full(
    fail_finish: bool,
    linger: bool,
    reset: bool,
    serve: impl FnOnce(TcpStream) + Send + 'static,
) -> Rig {
    let late = Arc::new(AtomicUsize::new(0));
    let late_count = Arc::clone(&late);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let authority = listener.local_addr().unwrap().to_string();
    let upstream = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        if reset {
            // Accept and reset at once: the request write cannot complete.
            drop(socket);
            return;
        }
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            socket.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
        }
        let text = String::from_utf8(head).unwrap().to_ascii_lowercase();
        let length: usize = text
            .lines()
            .find_map(|line| line.strip_prefix("content-length: "))
            .map_or(0, |value| value.trim().parse().unwrap());
        socket.read_exact(&mut vec![0; length]).unwrap();
        serve(socket);
        if linger {
            listener.set_nonblocking(true).unwrap();
            for _ in 0..60 {
                if listener.accept().is_ok() {
                    late_count.fetch_add(1, Ordering::SeqCst);
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
    });
    let dir = tempfile::tempdir().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let allowed: EgressDestination = authority.clone().try_into().unwrap();
    let policy = Arc::new(Allowlist::intersect(
        std::slice::from_ref(&allowed),
        std::slice::from_ref(&allowed),
    ));
    let table = Arc::new(BearerTable::default());
    let bearer = table
        .mint(26, "worker", policy, Duration::from_secs(60))
        .unwrap();
    let recorder = Arc::new(Recorder {
        fail_finish,
        ..Recorder::default()
    });
    let proxy = ProxyGuard::bind(
        dir.path(),
        ProxyConfig {
            spirit_pid: 26,
            spirit_id: "worker".into(),
            table,
            credential: Credential::None,
            sink: Arc::new(Quiet),
            usage: Some(Arc::new(Meter(Arc::clone(&recorder)))),
            limits: Limits::default(),
            outbound: support::outbound(),
        },
    )
    .unwrap();
    Rig {
        _dir: dir,
        proxy,
        bearer,
        authority,
        upstream,
        recorder,
        late,
    }
}

impl Rig {
    fn connect(&self, method: &str, route: &str) -> UnixStream {
        let mut socket = UnixStream::connect(self.proxy.socket_path()).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        write!(
            socket,
            "{method} /{}{route} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Length: 2\r\n\r\n{{}}",
            self.authority, self.bearer
        )
        .unwrap();
        socket
    }

    fn call(&self, method: &str, route: &str) -> Vec<u8> {
        let mut out = Vec::new();
        let _ = self.connect(method, route).read_to_end(&mut out);
        out
    }

    fn settle(mut self) -> (Vec<(StreamEnd, Vec<u8>)>, io::Result<()>) {
        self.upstream.join().unwrap();
        // Let the connection thread run to its end before the proxy stops.
        thread::sleep(Duration::from_millis(150));
        let stopped = self.proxy.stop_and_join();
        let finished = std::mem::take(&mut *self.recorder.finished.lock());
        (finished, stopped)
    }
}

fn reply(socket: &mut TcpStream, head_extra: &str, declared: usize, body: &[u8]) {
    write!(
        socket,
        "HTTP/1.1 200 OK\r\nContent-Length: {declared}\r\nConnection: close\r\n{head_extra}\r\n"
    )
    .unwrap();
    socket.write_all(body).unwrap();
    socket.flush().unwrap();
}

#[test]
fn a_complete_reply_is_observed_whole_and_finished_once() {
    let rig = rig(false, |mut socket| reply(&mut socket, "", 6, b"abcdef"));
    let response = rig.call("POST", "/v1/messages?key=SECRET-QUERY");
    assert!(response.ends_with(b"abcdef"));
    assert_eq!(
        rig.recorder.begun.lock().clone(),
        [("POST".to_owned(), "/v1/messages".to_owned())],
        "the observer sees the route without its query"
    );
    let (finished, stopped) = rig.settle();
    assert_eq!(finished, [(StreamEnd::Complete, b"abcdef".to_vec())]);
    stopped.unwrap();
}

#[test]
fn a_request_the_sink_declines_is_never_observed() {
    let rig = rig(false, |mut socket| reply(&mut socket, "", 2, b"{}"));
    rig.call("GET", "/v1/messages");
    let (finished, _) = rig.settle();
    assert!(finished.is_empty());
}

#[test]
fn an_upstream_failure_status_is_one_not_delivered_outcome() {
    let rig = rig(false, |mut socket| {
        socket
            .write_all(b"HTTP/1.1 500 Oops\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .unwrap();
    });
    let response = rig.call("POST", "/v1/messages");
    assert!(response.starts_with(b"HTTP/1.1 500"));
    let (finished, _) = rig.settle();
    assert_eq!(finished, [(StreamEnd::NotDelivered, Vec::new())]);
}

#[test]
fn a_truncated_reply_is_one_interrupted_outcome_with_the_bytes_seen() {
    let rig = rig(false, |mut socket| {
        reply(&mut socket, "", 100, b"0123456789")
    });
    rig.call("POST", "/v1/messages");
    let (finished, _) = rig.settle();
    assert_eq!(finished, [(StreamEnd::Interrupted, b"0123456789".to_vec())]);
}

#[test]
fn a_worker_that_leaves_mid_reply_is_one_client_gone_outcome() {
    let rig = rig(false, |mut socket| {
        reply(&mut socket, "", 40_000, &[b'x'; 10]);
        thread::sleep(Duration::from_millis(300));
        // The proxy forwards this to a closed Worker socket.
        let _ = socket.write_all(&[b'y'; 30_000]);
        let _ = socket.flush();
        thread::sleep(Duration::from_millis(100));
    });
    let mut socket = rig.connect("POST", "/v1/messages");
    let mut first = [0u8; 8];
    socket.read_exact(&mut first).unwrap();
    drop(socket);
    let (finished, _) = rig.settle();
    assert_eq!(finished.len(), 1, "{finished:?}");
    assert_eq!(finished[0].0, StreamEnd::ClientGone);
}

#[test]
fn an_encoded_reply_is_forwarded_but_never_read() {
    let rig = rig(false, |mut socket| {
        reply(
            &mut socket,
            "Content-Encoding: gzip\r\n",
            4,
            &[0x1f, 0x8b, 8, 0],
        );
    });
    let response = rig.call("POST", "/v1/messages");
    assert!(response.ends_with(&[0x1f, 0x8b, 8, 0]));
    let (finished, _) = rig.settle();
    assert_eq!(finished, [(StreamEnd::Encoded, Vec::new())]);
}

#[test]
fn a_stopped_proxy_finishes_the_attempt_once_as_interrupted() {
    let rig = rig(false, |mut socket| {
        reply(&mut socket, "", 100, b"abc");
        // Hold the reply open until the proxy stops and shuts this connection.
        let _ = socket.read(&mut [0u8; 1]);
    });
    let mut socket = rig.connect("POST", "/v1/messages");
    let mut first = [0u8; 8];
    socket.read_exact(&mut first).unwrap();
    thread::sleep(Duration::from_millis(100));
    let mut rig = rig;
    rig.proxy.stop_and_join().unwrap();
    rig.upstream.join().unwrap();
    assert_eq!(rig.recorder.finished.lock().len(), 1);
    assert_eq!(rig.recorder.finished.lock()[0].0, StreamEnd::Interrupted);
}

#[test]
fn an_unconfirmed_outcome_is_typed_failure_without_reply_content() {
    let rig = rig(true, |mut socket| reply(&mut socket, "", 2, b"{}"));
    rig.call("POST", "/v1/messages");
    let (finished, stopped) = rig.settle();
    assert_eq!(
        finished.len(),
        1,
        "the paid call is not retried to repair accounting"
    );
    let error = stopped.unwrap_err().to_string();
    assert_eq!(error, "egress usage journal confirmation failed");
    assert!(!error.contains("SYNTHETIC-REPLY-CONTENT"));
}

#[test]
fn a_refusal_before_dispatch_starts_no_observer() {
    let rig = rig(false, |mut socket| reply(&mut socket, "", 2, b"{}"));
    let mut socket = UnixStream::connect(rig.proxy.socket_path()).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        socket,
        "POST /other.example:443/v1/messages HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Length: 2\r\n\r\n{{}}",
        rig.bearer
    )
    .unwrap();
    let mut out = Vec::new();
    let _ = socket.read_to_end(&mut out);
    assert!(out.starts_with(b"HTTP/1.1 403"));
    assert!(rig.recorder.begun.lock().is_empty());
    // Serve the parked upstream so the rig can join.
    let mut unblock = TcpStream::connect(&rig.authority).unwrap();
    unblock
        .write_all(b"POST / HTTP/1.1\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    let mut proxy = rig.proxy;
    proxy.stop_and_join().unwrap();
    rig.upstream.join().unwrap();
}

#[test]
fn a_journal_failure_stops_the_same_worker_dispatching_again() {
    let rig = rig_with(true, true, |mut socket| reply(&mut socket, "", 2, b"{}"));
    rig.call("POST", "/v1/messages");
    // The same Worker, same bearer, tries again right after the unconfirmed outcome.
    if let Ok(mut socket) = UnixStream::connect(rig.proxy.socket_path()) {
        let _ = write!(
            socket,
            "POST /{}/v1/messages HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Length: 2\r\n\r\n{{}}",
            rig.authority, rig.bearer
        );
        let mut out = Vec::new();
        let _ = socket.read_to_end(&mut out);
        assert!(
            !out.starts_with(b"HTTP/1.1 200"),
            "no second reply is served"
        );
    }
    thread::sleep(Duration::from_millis(100));
    assert_eq!(
        rig.recorder.begun.lock().len(),
        1,
        "no second paid request is dispatched"
    );
    assert_eq!(
        rig.late.load(Ordering::SeqCst),
        0,
        "the provider never saw a second request"
    );
    let (finished, stopped) = rig.settle();
    assert_eq!(finished.len(), 1);
    assert_eq!(
        stopped.unwrap_err().to_string(),
        "egress usage journal confirmation failed",
        "the typed cause is kept"
    );
}

#[test]
fn a_write_that_fails_mid_send_is_still_one_outcome() {
    let rig = rig_full(false, false, true, |_| unreachable!());
    // A body the upstream cannot absorb: the request write fails part-way, after the provider
    // may already have begun to act on it.
    let body = vec![b'a'; 8 * 1024 * 1024 - 1024];
    let mut socket = UnixStream::connect(rig.proxy.socket_path()).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let head = format!(
        "POST /{}/v1/messages HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n",
        rig.authority,
        rig.bearer,
        body.len()
    );
    socket.write_all(head.as_bytes()).unwrap();
    socket.write_all(&body).unwrap();
    let mut out = Vec::new();
    let _ = socket.read_to_end(&mut out);
    let (finished, _) = rig.settle();
    assert_eq!(
        finished,
        [(StreamEnd::NotDelivered, Vec::new())],
        "an attempt whose write began is metered, not silently dropped"
    );
}

/// A loopback peer that reports every byte it receives on `bytes` and then closes.
fn watching_peer() -> (String, std::sync::mpsc::Receiver<usize>, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let authority = listener.local_addr().unwrap().to_string();
    let (sender, receiver) = std::sync::mpsc::channel();
    let thread = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_millis(800)))
            .unwrap();
        let mut buffer = [0u8; 4096];
        loop {
            match socket.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    let _ = sender.send(count);
                }
            }
        }
    });
    (authority, receiver, thread)
}

fn bare_proxy(
    authority: &str,
    recorder: &Arc<Recorder>,
) -> (tempfile::TempDir, ProxyGuard, String) {
    let dir = tempfile::tempdir().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let allowed: EgressDestination = authority.to_owned().try_into().unwrap();
    let policy = Arc::new(Allowlist::intersect(
        std::slice::from_ref(&allowed),
        std::slice::from_ref(&allowed),
    ));
    let table = Arc::new(BearerTable::default());
    let bearer = table
        .mint(26, "worker", policy, Duration::from_secs(60))
        .unwrap();
    let proxy = ProxyGuard::bind(
        dir.path(),
        ProxyConfig {
            spirit_pid: 26,
            spirit_id: "worker".into(),
            table,
            credential: Credential::None,
            sink: Arc::new(Quiet),
            usage: Some(Arc::new(Meter(Arc::clone(recorder)))),
            limits: Limits::default(),
            outbound: support::outbound(),
        },
    )
    .unwrap();
    (dir, proxy, bearer)
}

fn post(proxy: &ProxyGuard, authority: &str, bearer: &str) -> UnixStream {
    let mut socket = UnixStream::connect(proxy.socket_path()).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        socket,
        "POST /{authority}/v1/messages HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {bearer}\r\nContent-Length: 2\r\n\r\n{{}}"
    )
    .unwrap();
    socket
}

/// Story 29.3 AC1: the first upstream byte follows the write-ahead confirmation.
#[test]
fn no_request_byte_reaches_the_peer_before_the_write_ahead_confirmation_returns() {
    let (authority, bytes, peer) = watching_peer();
    let (release, hold) = std::sync::mpsc::channel();
    let recorder = Arc::new(Recorder {
        hold_begin: Mutex::new(Some(hold)),
        ..Recorder::default()
    });
    let (_dir, mut proxy, bearer) = bare_proxy(&authority, &recorder);
    let mut socket = post(&proxy, &authority, &bearer);
    while recorder.entered.load(Ordering::SeqCst) == 0 {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        bytes.recv_timeout(Duration::from_millis(400)).is_err(),
        "the peer is connected but has received no request byte while the confirmation waits"
    );
    release.send(()).unwrap();
    assert!(
        bytes.recv_timeout(Duration::from_secs(5)).is_ok(),
        "the request is written once the confirmation returns"
    );
    let mut out = Vec::new();
    let _ = socket.read_to_end(&mut out);
    peer.join().unwrap();
    let _ = proxy.stop_and_join();
}

/// Story 29.3 AC1: an unconfirmed write-ahead record dispatches nothing and is a closed refusal.
#[test]
fn a_failed_write_ahead_confirmation_sends_no_byte_and_is_a_typed_refusal() {
    let (authority, bytes, peer) = watching_peer();
    let recorder = Arc::new(Recorder {
        fail_begin: true,
        ..Recorder::default()
    });
    let (_dir, mut proxy, bearer) = bare_proxy(&authority, &recorder);
    let mut out = Vec::new();
    let _ = post(&proxy, &authority, &bearer).read_to_end(&mut out);
    assert!(
        out.starts_with(b"HTTP/1.1 502"),
        "the Worker is refused, not served: {}",
        String::from_utf8_lossy(&out)
    );
    assert!(
        !String::from_utf8_lossy(&out).contains("SYNTHETIC-JOURNAL-DETAIL"),
        "the journal's own error is never echoed"
    );
    peer.join().unwrap();
    assert!(
        bytes.try_recv().is_err(),
        "the peer received no request byte"
    );
    assert_eq!(recorder.entered.load(Ordering::SeqCst), 1);
    assert!(
        REASONS.lock().contains(&"usage-journal-unavailable"),
        "the refusal carries its closed reason"
    );
    proxy.stop_and_join().unwrap();
}
