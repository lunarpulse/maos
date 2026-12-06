#![cfg(feature = "timed-http")]

//! Story 23-9 (AC-N3a, AC-N4 socket leg) — the scoped `TimedHttp` against loopback fixtures held per
//! phase by channels. No assertion depends on elapsed time: an exchange either returns or the
//! fixture releases it, and the outcome is read from the typed result, the byte count the peer
//! received and the scope's may-send marker.
//!
//! The write guard's before-every-write and before-every-flush behaviour, the TLS stream and the
//! zeroizing chunks are private to the crate and are tested in `timed_http.rs`'s unit tests.

use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use maos_domain::outbound::{OutboundPolicy, ResolveFailed, ResolveHost};
use maos_domain::ports::io_subsystem::{HttpExchange, IoError, IoSubsystemPort};
use maos_domain::ports::mcp::{CallId, CallScope, Channel, SocketCloser, WritePermit};
use maos_secrets::timed_http::{TimedHttp, Timeouts};

fn timeouts() -> Timeouts {
    Timeouts {
        connect: Duration::from_secs(2),
        io: Duration::from_secs(10),
        overall: Duration::from_secs(30),
        probe: Duration::from_secs(30),
    }
}

fn scope_until(deadline: Instant) -> CallScope {
    CallScope::new(deadline, true, CallId::generate())
}

fn scope() -> CallScope {
    scope_until(Instant::now() + Duration::from_secs(60))
}

/// Commits the intent and arms: the state in which a Resource write is may-send.
fn arm(scope: &CallScope) -> WritePermit {
    scope.begin_intent().unwrap();
    scope.intent_committed();
    scope.arm_write().unwrap()
}

fn listener() -> TcpListener {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    listener
}

fn accept_within(listener: &TcpListener) -> TcpStream {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match listener.accept() {
            Ok((socket, _)) => {
                socket.set_nonblocking(false).unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(10)))
                    .unwrap();
                return socket;
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                assert!(Instant::now() < deadline, "the client did not connect");
                thread::sleep(Duration::from_millis(2));
            }
            Err(error) => panic!("fixture accept: {error}"),
        }
    }
}

/// Reads one request: the head and `Content-Length` bytes of body.
fn read_request(stream: &mut TcpStream) -> Vec<u8> {
    let mut received = Vec::new();
    let mut byte = [0_u8; 1];
    while !received.ends_with(b"\r\n\r\n") {
        assert_eq!(stream.read(&mut byte).unwrap(), 1, "the head ended early");
        received.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&received).to_ascii_lowercase();
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .map_or(0, |value| value.trim().parse::<usize>().unwrap());
    let mut body = vec![0_u8; length];
    stream.read_exact(&mut body).unwrap();
    received.extend_from_slice(&body);
    received
}

fn respond(stream: &mut TcpStream, status: &str, body: &[u8]) {
    let mut response = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    response.extend_from_slice(body);
    stream.write_all(&response).unwrap();
}

/// A one-connection fixture: accepts, reads one request, answers `200 ok`.
fn serve_ok(listener: TcpListener) -> JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut stream = accept_within(&listener);
        let request = read_request(&mut stream);
        respond(&mut stream, "200 OK", b"ok");
        request
    })
}

fn url(listener: &TcpListener, path: &str) -> String {
    format!(
        "http://127.0.0.1:{}{path}",
        listener.local_addr().unwrap().port()
    )
}

fn post(port: &dyn IoSubsystemPort, url: &str) -> Result<Vec<u8>, IoError> {
    port.http_post(url, b"request", &[])
}

/// A vetted literal-loopback URL (the only plain-http form the policy admits), the way
/// `PolicedIo` hands one to `bind`: it selects the bound route, whose pinned netloc and
/// address list the exchange then uses.
fn vetted(port: u16) -> maos_domain::outbound::VettedUrl {
    struct Loopback;
    impl ResolveHost for Loopback {
        fn resolve(&self, _: &str, _: u16) -> Result<Vec<IpAddr>, ResolveFailed> {
            Ok(vec![Ipv4Addr::LOCALHOST.into()])
        }
    }
    OutboundPolicy::strict()
        .allow_loopback_http()
        .vet_url(&format!("http://127.0.0.1:{port}/mcp"), &Loopback)
        .unwrap()
}

#[test]
fn the_marker_is_set_only_by_an_armed_resource_exchange_on_plain_http() {
    // Bug caught: marking on the Auth channel (a token exchange reads as a possibly-sent
    // write), marking without a permit (a probe reads as one), or never marking an armed
    // exchange (a sent write reads as unsent).
    for (channel, armed, expected) in [
        (Channel::Resource, true, true),
        (Channel::Resource, false, false),
        (Channel::Auth, true, false),
        (Channel::Auth, false, false),
    ] {
        let listener = listener();
        let target = url(&listener, "/mcp");
        let server = serve_ok(listener);
        let scope = scope();
        let _permit = armed.then(|| arm(&scope));
        let port = TimedHttp::for_oauth(timeouts()).scoped(scope.clone(), 64 * 1024, channel);
        assert!(!scope.may_have_sent(), "no write attempt yet");
        assert_eq!(post(&port, &target).unwrap(), b"ok");
        server.join().unwrap();
        assert_eq!(scope.may_have_sent(), expected, "{channel:?} armed={armed}");
    }
}

#[test]
fn a_get_under_a_permit_marks_too_and_a_refused_connect_does_not() {
    // Bug caught: marking at connect (a refused connection is not a write attempt, so the
    // marker must stay false and the call stays NotDispatched); a probe GET that never marks
    // when armed.
    let listener = listener();
    let target = url(&listener, "/health");
    let server = serve_ok(listener);
    let scope_get = scope();
    let _permit = arm(&scope_get);
    let port = TimedHttp::for_oauth(timeouts()).scoped(scope_get.clone(), 1024, Channel::Resource);
    assert_eq!(port.http_get(&target).unwrap(), b"ok");
    server.join().unwrap();
    assert!(scope_get.may_have_sent());

    let closed = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        format!("http://127.0.0.1:{port}/mcp")
    };
    let scope_refused = scope();
    let _permit = arm(&scope_refused);
    let port =
        TimedHttp::for_oauth(timeouts()).scoped(scope_refused.clone(), 1024, Channel::Resource);
    assert!(post(&port, &closed).is_err());
    assert!(
        !scope_refused.may_have_sent(),
        "a refused connect wrote nothing"
    );
}

#[test]
fn a_socket_registered_after_the_cancel_writes_nothing_literal_and_bound() {
    // Bug caught: registering after the first write (or not at all) lets a late socket
    // deliver the request after the cancel. The bound variant shows `bind` keeps the scope:
    // the unscoped control with the same fixture is answered.
    for bound in [false, true] {
        let listener = listener();
        let port_number = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let mut stream = accept_within(&listener);
            let mut received = Vec::new();
            let _ = stream.read_to_end(&mut received);
            received
        });
        let scope = scope();
        let _permit = arm(&scope);
        scope.cancel();
        let base = TimedHttp::for_oauth(timeouts()).scoped(scope.clone(), 1024, Channel::Resource);
        let (target, result) = if bound {
            let io = base.bind(&vetted(port_number)).unwrap();
            let target = format!("http://127.0.0.1:{port_number}/mcp");
            let result = post(&*io, &target);
            (target, result)
        } else {
            let target = format!("http://127.0.0.1:{port_number}/mcp");
            let result = post(&base, &target);
            (target, result)
        };
        assert_eq!(result, Err(IoError::Timeout), "{target}");
        assert!(
            server.join().unwrap().is_empty(),
            "the peer received no byte (bound={bound})"
        );
        assert!(!scope.may_have_sent(), "bound={bound}");
    }

    // Control: the same bound route without a scope is answered.
    let listener = listener();
    let port_number = listener.local_addr().unwrap().port();
    let server = serve_ok(listener);
    let io = TimedHttp::for_oauth(timeouts())
        .bind(&vetted(port_number))
        .unwrap();
    assert_eq!(
        post(&*io, &format!("http://127.0.0.1:{port_number}/mcp")).unwrap(),
        b"ok"
    );
    server.join().unwrap();
}

#[test]
fn a_cancel_closes_the_registered_socket_of_a_held_exchange() {
    // Bug caught: a registry that never closes the live socket leaves a cancelled call
    // blocked in a read until the I/O timeout; here the fixture never answers.
    let listener = listener();
    let target = url(&listener, "/mcp");
    let (got, request_in) = mpsc::channel();
    let server = thread::spawn(move || {
        let mut stream = accept_within(&listener);
        read_request(&mut stream);
        got.send(()).unwrap();
        let mut rest = [0_u8; 16];
        stream.read(&mut rest)
    });
    let scope = scope();
    let _permit = arm(&scope);
    let client_scope = scope.clone();
    let client = thread::spawn(move || {
        let port = TimedHttp::for_oauth(timeouts()).scoped(client_scope, 1024, Channel::Resource);
        post(&port, &target)
    });
    request_in.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(
        scope.may_have_sent(),
        "the request was written under the permit"
    );
    scope.cancel();
    assert_eq!(client.join().unwrap(), Err(IoError::Timeout));
    match server.join().unwrap() {
        Ok(0) => {}
        Err(error) => assert!(
            matches!(
                error.kind(),
                ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe
            ),
            "{error}"
        ),
        Ok(n) => panic!("the peer read {n} bytes after the cancel"),
    }
}

#[test]
fn the_scope_wall_ends_a_held_exchange_not_the_per_exchange_timeout() {
    // Bug caught (plant a): an exchange deadline of `now + overall` that ignores the scope's
    // wall. Here the per-exchange timeouts are minutes and the wall is a fraction of a second;
    // only the wall can end the held read, and the result must arrive while the fixture is
    // still holding.
    let listener = listener();
    let target = url(&listener, "/mcp");
    let (release, released) = mpsc::channel::<()>();
    let server = thread::spawn(move || {
        let mut stream = accept_within(&listener);
        read_request(&mut stream);
        let _ = released.recv_timeout(Duration::from_secs(60));
    });
    let long = Timeouts {
        connect: Duration::from_secs(60),
        io: Duration::from_secs(120),
        overall: Duration::from_secs(120),
        probe: Duration::from_secs(120),
    };
    let scope = scope_until(Instant::now() + Duration::from_millis(300));
    let (done, result) = mpsc::channel();
    let client = thread::spawn(move || {
        let port = TimedHttp::for_oauth(long).scoped(scope, 1024, Channel::Auth);
        done.send(post(&port, &target)).unwrap();
    });
    let outcome = result.recv_timeout(Duration::from_secs(20));
    release.send(()).unwrap();
    client.join().unwrap();
    server.join().unwrap();
    assert_eq!(
        outcome.expect("the wall ended the exchange"),
        Err(IoError::Timeout)
    );
}

#[test]
fn a_passed_wall_opens_no_connection() {
    // Bug caught (plant a): an exchange that connects first and notices the wall afterwards.
    let listener = listener();
    let target = url(&listener, "/mcp");
    let scope = scope_until(Instant::now());
    let port = TimedHttp::for_oauth(timeouts()).scoped(scope, 1024, Channel::Resource);
    assert_eq!(post(&port, &target), Err(IoError::Timeout));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        ErrorKind::WouldBlock,
        "no connection was attempted"
    );
}

#[test]
fn connect_is_clamped_to_the_scope_wall() {
    // Bug caught (plant a): a connect timeout of the configured 2 s under a wall of 0.5 s.
    // The seam is an upper bound that only shrinks with time, so it is not a timing check.
    let short = TimedHttp::for_oauth(timeouts()).scoped(
        scope_until(Instant::now() + Duration::from_millis(500)),
        1024,
        Channel::Auth,
    );
    assert!(short.effective_connect_timeout() <= Duration::from_millis(500));
    let far = TimedHttp::for_oauth(timeouts()).scoped(
        scope_until(Instant::now() + Duration::from_secs(3600)),
        1024,
        Channel::Auth,
    );
    assert_eq!(far.effective_connect_timeout(), Duration::from_secs(2));
    let passed =
        TimedHttp::for_oauth(timeouts()).scoped(scope_until(Instant::now()), 1024, Channel::Auth);
    assert_eq!(passed.effective_connect_timeout(), Duration::ZERO);
    assert_eq!(
        TimedHttp::for_oauth(timeouts()).effective_connect_timeout(),
        Duration::from_secs(2),
        "an unscoped view keeps its own caps"
    );
}

fn serve_body(listener: TcpListener, status: &'static str, body: Vec<u8>) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut stream = accept_within(&listener);
        read_request(&mut stream);
        respond(&mut stream, status, &body);
    })
}

#[test]
fn the_unscoped_constructors_keep_the_64_kib_cap() {
    // Bug caught: a scoped cap that leaks into `new` / `for_oauth` (KMS and OAuth bodies would
    // then accept 10 MiB), or an off-by-one at the boundary.
    for (name, make) in [
        ("new", TimedHttp::new as fn(Timeouts) -> TimedHttp),
        (
            "for_oauth",
            TimedHttp::for_oauth as fn(Timeouts) -> TimedHttp,
        ),
    ] {
        let at = 64 * 1024;
        let listener = listener();
        let target = url(&listener, "/");
        let server = serve_body(listener, "200 OK", vec![b'a'; at]);
        assert_eq!(
            post(&make(timeouts()), &target).unwrap().len(),
            at,
            "{name}"
        );
        server.join().unwrap();

        let over = self::listener();
        let target = url(&over, "/");
        let server = serve_body(over, "200 OK", vec![b'a'; at + 1]);
        assert!(
            matches!(post(&make(timeouts()), &target), Err(IoError::Decode(_))),
            "{name}: one byte over the cap is an error"
        );
        server.join().unwrap();
    }
}

#[test]
fn the_scoped_cap_is_the_callers_and_truncates_only_a_non_2xx_body() {
    // Bug caught: a scoped read that keeps the 64 KiB cap (a 10 MiB resource response would
    // fail), that ignores a smaller caller cap, or that errors on an over-cap error body
    // (losing its status).
    let big = 200 * 1024;
    let listener_big = listener();
    let target = url(&listener_big, "/");
    let server = serve_body(listener_big, "200 OK", vec![b'b'; big]);
    let port =
        TimedHttp::for_oauth(timeouts()).scoped(scope(), 10 * 1024 * 1024, Channel::Resource);
    assert_eq!(post(&port, &target).unwrap(), vec![b'b'; big]);
    server.join().unwrap();

    let listener_small = listener();
    let target = url(&listener_small, "/");
    let server = serve_body(listener_small, "200 OK", vec![b'c'; 2000]);
    let port = TimedHttp::for_oauth(timeouts()).scoped(scope(), 1000, Channel::Resource);
    assert!(matches!(post(&port, &target), Err(IoError::Decode(_))));
    server.join().unwrap();

    let listener_error = listener();
    let target = url(&listener_error, "/");
    let server = serve_body(
        listener_error,
        "500 Internal Server Error",
        vec![b'd'; 2000],
    );
    let port = TimedHttp::for_oauth(timeouts()).scoped(scope(), 1000, Channel::Resource);
    let HttpExchange { status, body, .. } = port
        .http_post_exchange(&target, b"request", &[], "")
        .unwrap();
    assert_eq!(status, 500);
    assert_eq!(
        body,
        vec![b'd'; 1000],
        "the error body is cut at the cap, status kept"
    );
    server.join().unwrap();
}

#[test]
fn two_sequential_exchanges_open_two_connections() {
    // Bug caught: a pooled keep-alive connection (ureq's stale-socket prelude retry could
    // then resend a request, replay site R6). The fixture accepts exactly two connections
    // and answers each with a keep-alive response; reuse would leave the second request
    // unread.
    let listener = listener();
    let target = url(&listener, "/mcp");
    let connections = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&connections);
    let server = thread::spawn(move || {
        for _ in 0..2 {
            let mut stream = accept_within(&listener);
            counted.fetch_add(1, Ordering::SeqCst);
            read_request(&mut stream);
            respond(&mut stream, "200 OK", b"ok");
        }
    });
    let scope = scope();
    let port = TimedHttp::for_oauth(timeouts()).scoped(scope, 1024, Channel::Resource);
    assert_eq!(post(&port, &target).unwrap(), b"ok");
    assert_eq!(post(&port, &target).unwrap(), b"ok");
    server.join().unwrap();
    assert_eq!(connections.load(Ordering::SeqCst), 2);
}

#[test]
fn a_partial_body_under_a_permit_sets_the_marker_and_no_complete_request_arrives() {
    // Bug caught: a marker that is set only once the whole request is written (a write that
    // dies mid-body would read as unsent), or one that narrows to bytes actually delivered.
    let listener = listener();
    let target = url(&listener, "/mcp");
    let body = vec![b'x'; 48 * 1024 * 1024];
    let sent = body.len();
    let server = thread::spawn(move || {
        let mut stream = accept_within(&listener);
        let mut first = [0_u8; 1024];
        let read = stream.read(&mut first).unwrap();
        // Close with the rest unread: the peer's pending writes fail.
        drop(stream);
        read
    });
    let scope = scope();
    let _permit = arm(&scope);
    let port = TimedHttp::for_oauth(timeouts()).scoped(scope.clone(), 1024, Channel::Resource);
    let result = port.http_post(&target, &body, &[]);
    let received = server.join().unwrap();
    assert!(result.is_err(), "the exchange did not complete");
    assert!(scope.may_have_sent(), "the write attempt is the marker");
    assert!(
        received > 0 && received < sent,
        "no complete request reached the fixture"
    );
}

struct Counting(Arc<AtomicUsize>);

impl SocketCloser for Counting {
    fn close(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn an_old_release_never_clears_a_newer_registration() {
    // Bug caught (plant d): releasing by slot instead of by token. An old registration's
    // release after newer ones are in place would remove the wrong socket and leave a live
    // one unclosed by the cancel.
    let scope = scope();
    let counts: Vec<Arc<AtomicUsize>> = (0..3).map(|_| Arc::new(AtomicUsize::new(0))).collect();
    let first = scope
        .register_socket(Box::new(Counting(Arc::clone(&counts[0]))))
        .unwrap();
    let second = scope
        .register_socket(Box::new(Counting(Arc::clone(&counts[1]))))
        .unwrap();
    drop(first);
    let third = scope
        .register_socket(Box::new(Counting(Arc::clone(&counts[2]))))
        .unwrap();
    drop(second);
    scope.cancel();
    assert_eq!(
        counts[0].load(Ordering::SeqCst),
        0,
        "released before the cancel"
    );
    assert_eq!(
        counts[1].load(Ordering::SeqCst),
        0,
        "released before the cancel"
    );
    assert_eq!(
        counts[2].load(Ordering::SeqCst),
        1,
        "the live socket is closed by the cancel"
    );
    drop(third);
    // A registration after the cancel is closed at once and refused.
    let late = Arc::new(AtomicUsize::new(0));
    assert!(scope
        .register_socket(Box::new(Counting(Arc::clone(&late))))
        .is_err());
    assert_eq!(late.load(Ordering::SeqCst), 1);
}

#[test]
fn a_host_name_on_the_scoped_literal_route_is_refused_without_a_lookup() {
    // Bug caught: a literal route that resolves a host name (DNS is unbounded under ureq):
    // a name on the scoped literal route is refused by the resolver closure without lookup.
    let scope = scope();
    let port = TimedHttp::for_oauth(timeouts()).scoped(scope, 1024, Channel::Auth);
    assert!(matches!(
        post(&port, "http://unbound.maos.test:9/mcp"),
        Err(IoError::Transport(_))
    ));
}
