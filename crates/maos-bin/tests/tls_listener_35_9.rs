//! Story 35.9 (S3; AD-21, D-35.9-02, -03, -09, -12) — the one TLS endpoint: server configuration,
//! permits before handshake work, handshake deadline, stop-aware read slices, counters, the audience
//! registry and the accept loop's fatal-error rule. Everything is loopback with a scratch
//! certificate; the handlers are scripted, the TLS is real.
#![cfg(all(feature = "network", feature = "online-adapters"))]
#![forbid(unsafe_code)]

#[path = "support/tls_door_35_9.rs"]
mod tls_door;

use maos_bin::host_config::HostConfigKind;
use maos_bin::host_remote_door::RemoteDoorLimits;
use maos_bin::tls_listener::{
    door_server_config, load_pem, serve_door, AudienceRegistry, Counters, EndpointConfig, Face,
    Handler, KeySource, RefusalReporter, SyncDriver, TlsConn, TlsServer,
};
use maos_control::{DoorHandler, DoorMode, DoorStream, SandboxReportSource};
use maos_domain::sandbox::SandboxInspectReport;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use tls_door::{connect, status_and_body, try_connect, Identity, BOTH};

fn limits(connections: u32, handshake_secs: u64) -> RemoteDoorLimits {
    RemoteDoorLimits {
        connections,
        handshake_secs,
        request_secs: 5,
    }
}

fn start(
    identity: &Identity,
    limits: RemoteDoorLimits,
    handler: Handler,
) -> (TlsServer, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let (cert, key) = identity.write(dir.path());
    let server = SyncDriver::start(
        &EndpointConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            cert,
            key: KeySource::Path(key),
            limits,
        },
        handler,
    )
    .expect("start");
    (server, dir)
}

fn hello() -> Handler {
    Arc::new(|mut conn: TlsConn, _| {
        let _ = conn.write_all(b"hello");
        let _ = conn.flush();
        conn.close();
    })
}

/// Holds the connection (and its permit) until the client closes it.
fn holding() -> Handler {
    Arc::new(|mut conn: TlsConn, _| {
        let mut byte = [0_u8; 1];
        let _ = conn.read(&mut byte);
    })
}

fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_server_configuration_is_ring_tls13_tls12_alpn_http11_no_client_auth() {
    let identity = Identity::new();
    let dir = tempfile::tempdir().unwrap();
    let (cert, key) = identity.write(dir.path());
    let (chain, key) = load_pem(&cert, &key).expect("pem");
    let config = door_server_config(chain, key).expect("config");
    assert_eq!(config.alpn_protocols, vec![b"http/1.1".to_vec()]);

    let (server, _dir) = start(&identity, limits(4, 5), hello());
    for (versions, label) in [
        (&[&rustls::version::TLS13][..], "1.3"),
        (&[&rustls::version::TLS12][..], "1.2"),
    ] {
        // No client certificate is offered or required; both versions complete.
        let mut tls = tls_door::connect_with(server.local_addr(), identity.client_config(versions));
        assert_eq!(
            tls.conn.alpn_protocol(),
            Some(&b"http/1.1"[..]),
            "ALPN under TLS {label}"
        );
        let mut seen = String::new();
        let _ = tls.read_to_string(&mut seen);
        assert_eq!(seen, "hello", "TLS {label}");
    }
}

#[test]
fn load_pem_names_the_file_and_never_echoes_content() {
    let dir = tempfile::tempdir().unwrap();
    let (cert, key) = Identity::new().write(dir.path());
    let garbage = dir.path().join("garbage.pem");
    std::fs::write(
        &garbage,
        "-----BEGIN CERTIFICATE-----\nSECRET-BYTES\n-----END CERTIFICATE-----\n",
    )
    .unwrap();
    let empty = dir.path().join("empty.pem");
    std::fs::write(&empty, "").unwrap();

    let missing = dir.path().join("missing.pem");
    for (cert_path, key_path, names) in [
        (&missing, &key, "tls_cert"),
        (&garbage, &key, "tls_cert"),
        (&empty, &key, "tls_cert"),
        (&cert, &missing, "tls_key"),
        (&cert, &empty, "tls_key"),
    ] {
        let error = load_pem(cert_path, key_path).expect_err(names);
        assert!(error.contains(names), "{error}");
        assert!(!error.contains("SECRET-BYTES"), "{error}");
    }
    assert!(load_pem(&cert, &key).is_ok());
}

#[test]
fn the_cap_closes_the_extra_connection_before_handshake_and_a_drop_frees_the_permit() {
    let identity = Identity::new();
    let (server, _dir) = start(&identity, limits(2, 5), holding());
    let addr = server.local_addr();

    let first = connect(addr, &identity);
    let second = connect(addr, &identity);
    // The third is over the cap: closed before any handshake work. The client sees the close, not
    // a ServerHello.
    let refused = try_connect(addr, identity.client_config(BOTH));
    assert!(
        refused.is_err(),
        "an over-cap connection must not handshake"
    );
    wait_until("the over_cap counter", || {
        server.counters().snapshot().over_cap >= 1
    });
    assert_eq!(
        server.counters().snapshot().handshake_failed,
        0,
        "no handshake work was done"
    );

    // One open connection drops: its permit frees and the next connection is served.
    drop(first);
    let mut served = None;
    wait_until("a freed permit", || {
        served = try_connect(addr, identity.client_config(BOTH)).ok();
        served.is_some()
    });
    drop(served);
    drop(second);
}

#[test]
fn a_stalled_handshake_is_dropped_at_the_deadline_while_a_second_client_is_served() {
    let identity = Identity::new();
    let (server, _dir) = start(&identity, limits(4, 1), hello());
    let addr = server.local_addr();

    // TCP open, no ClientHello.
    let mut stalled = TcpStream::connect(addr).unwrap();
    stalled
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();

    // Meanwhile a second client completes its handshake and request, without waiting.
    let started = Instant::now();
    let mut tls = connect(addr, &identity);
    let mut seen = String::new();
    let _ = tls.read_to_string(&mut seen);
    assert_eq!(seen, "hello");
    assert!(
        started.elapsed() < Duration::from_millis(800),
        "the second client waited for the first: {:?}",
        started.elapsed()
    );
    assert_eq!(server.counters().snapshot().handshake_timeout, 0, "not yet");

    // At `handshake_secs` the stalled connection is closed and counted.
    let mut byte = [0_u8; 1];
    let read = stalled.read(&mut byte);
    assert!(
        matches!(read, Ok(0) | Err(_)),
        "the stalled connection is closed with no bytes: {read:?}"
    );
    wait_until("the handshake_timeout counter", || {
        server.counters().snapshot().handshake_timeout == 1
    });
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_plaintext_request_gets_no_http_response_and_never_reaches_the_handler() {
    let identity = Identity::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    let (server, _dir) = start(
        &identity,
        limits(4, 5),
        Arc::new(move |_conn: TlsConn, _| {
            seen.fetch_add(1, Ordering::SeqCst);
        }),
    );
    let mut plain = TcpStream::connect(server.local_addr()).unwrap();
    plain
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    plain
        .write_all(b"GET /v1/daemon HTTP/1.1\r\nHost: door\r\n\r\n")
        .unwrap();
    let mut answer = Vec::new();
    let _ = plain.read_to_end(&mut answer);
    let answer = String::from_utf8_lossy(&answer);
    assert!(
        !answer.contains("HTTP/1.1"),
        "no HTTP response is written: {answer:?}"
    );
    wait_until("the handshake_failed counter", || {
        server.counters().snapshot().handshake_failed == 1
    });
    assert_eq!(calls.load(Ordering::SeqCst), 0, "no route, no command");
}

struct NoSandbox;

impl SandboxReportSource for NoSandbox {
    fn sandbox_report(&self, _spirit_id: &str) -> Option<SandboxInspectReport> {
        None
    }
}

#[test]
fn pre_authentication_refusals_count_and_write_no_log_row() {
    // The door handler with no command port: a refusal before authentication needs none, and the
    // driver holds no log handle at all, so a flood of refusals can write no row.
    let door = Arc::new(DoorHandler::new(
        Arc::new(NoSandbox),
        None,
        None,
        None,
        None,
    ));
    let handler = serve_door(
        door,
        DoorMode::RemoteAssertion {
            request: Duration::from_secs(5),
        },
    );
    let identity = Identity::new();
    let (server, _dir) = start(&identity, limits(4, 5), handler);

    let bearer = tls_door::get("/v1/daemon", &["Authorization: Bearer anything"]);
    let none = tls_door::get("/v1/daemon", &[]);
    for _ in 0..3 {
        let raw = tls_door::roundtrip(&mut connect(server.local_addr(), &identity), &bearer);
        assert_eq!(status_and_body(&raw).0, 400);
    }
    for _ in 0..2 {
        let raw = tls_door::roundtrip(&mut connect(server.local_addr(), &identity), &none);
        assert_eq!(status_and_body(&raw).0, 401);
    }
    wait_until("the refusal counters", || {
        let snapshot = server.counters().snapshot();
        snapshot.refused_bearer == 3 && snapshot.refused_unauthenticated == 2
    });
    let snapshot = server.counters().snapshot();
    assert_eq!((snapshot.handshake_failed, snapshot.over_cap), (0, 0));
    assert!(
        !snapshot.line().contains("Bearer"),
        "counts only: {}",
        snapshot.line()
    );
}

#[test]
fn the_refusal_line_is_rate_limited_and_carries_counts_only() {
    let mut reporter = RefusalReporter::default();
    let t0 = Instant::now();
    let mut counts = Counters::default().snapshot();
    assert_eq!(reporter.poll(t0, counts), None, "nothing moved");
    counts.refused_bearer = 1;
    let line = reporter.poll(t0, counts).expect("first refusal reports");
    assert!(line.contains("refused_bearer=1"), "{line}");
    counts.refused_bearer = 2;
    assert_eq!(
        reporter.poll(t0 + Duration::from_secs(1), counts),
        None,
        "inside the interval"
    );
    assert!(reporter
        .poll(t0 + maos_bin::a2a_listener::REFUSAL_REPORT_INTERVAL, counts)
        .is_some());
}

#[test]
fn the_registry_refuses_equal_audiences_with_the_a2a_code() {
    let strings = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    // Either order, a trailing slash ignored.
    for (first, second) in [(Face::Door, Face::A2a), (Face::A2a, Face::Door)] {
        let mut registry = AudienceRegistry::default();
        registry
            .claim(first, strings(&["https://agents.example.com/a2a/"]))
            .unwrap();
        let error = registry
            .claim(
                second,
                strings(&["https://other.example", "https://agents.example.com/a2a"]),
            )
            .expect_err("equal audiences");
        assert_eq!(error.kind, HostConfigKind::A2a);
        assert_eq!(error.kind.as_str(), "host_config_a2a");
    }
    // Distinct audiences, and one face repeating itself, are fine.
    let mut registry = AudienceRegistry::default();
    registry.claim(Face::Door, strings(&["maos-door"])).unwrap();
    registry
        .claim(
            Face::A2a,
            strings(&["https://a.example/a2a/x", "https://a.example/a2a/x"]),
        )
        .unwrap();
    // No audience claimed (SSO unset): nothing to collide with.
    AudienceRegistry::default()
        .claim(Face::Door, None::<String>)
        .unwrap();
}

fn any_tls_config() -> Arc<rustls::ServerConfig> {
    let identity = Identity::new();
    let dir = tempfile::tempdir().unwrap();
    let (cert, key) = identity.write(dir.path());
    let (chain, key) = load_pem(&cert, &key).unwrap();
    door_server_config(chain, key).unwrap()
}

fn acceptor(
    script: Vec<std::io::Result<TcpStream>>,
    then: std::io::ErrorKind,
) -> maos_bin::tls_listener::AcceptFn {
    let script = Mutex::new(script.into_iter());
    Box::new(move || {
        script
            .lock()
            .unwrap()
            .next()
            .unwrap_or_else(|| Err(std::io::Error::from(then)))
    })
}

#[tokio::test]
async fn a_fatal_accept_error_ends_the_loop_and_exited_resolves() {
    let addr: SocketAddr = "127.0.0.1:1".parse().unwrap();
    // Retryable errors (interrupted, aborted, would-block) and resource exhaustion (EMFILE) do not
    // end the loop; the first other error does.
    let started = Instant::now();
    let server = SyncDriver::start_with_acceptor(
        any_tls_config(),
        addr,
        limits(4, 5),
        hello(),
        acceptor(
            vec![
                Err(std::io::Error::from(std::io::ErrorKind::Interrupted)),
                Err(std::io::Error::from(std::io::ErrorKind::ConnectionAborted)),
                Err(std::io::Error::from(std::io::ErrorKind::WouldBlock)),
                Err(std::io::Error::from_raw_os_error(24)),
            ],
            std::io::ErrorKind::PermissionDenied,
        ),
    );
    tokio::time::timeout(Duration::from_secs(5), server.exited())
        .await
        .expect("a fatal accept error resolves exited()");
    assert!(
        started.elapsed() >= Duration::from_millis(100),
        "resource exhaustion backed off before the fatal error: {:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn a_requested_shutdown_does_not_look_like_an_exit() {
    let addr: SocketAddr = "127.0.0.1:1".parse().unwrap();
    let mut server = SyncDriver::start_with_acceptor(
        any_tls_config(),
        addr,
        limits(4, 5),
        hello(),
        acceptor(Vec::new(), std::io::ErrorKind::WouldBlock),
    );
    server.shutdown();
    let resolved = tokio::time::timeout(Duration::from_millis(300), server.exited()).await;
    assert!(
        resolved.is_err(),
        "a stop the root asked for is not an exit"
    );
}

#[test]
fn read_slices_honour_the_per_request_deadline_and_shutdown_is_prompt() {
    let identity = Identity::new();
    let (sender, receiver) = mpsc::channel();
    let sender = Mutex::new(sender);
    let handler: Handler = Arc::new(move |mut conn: TlsConn, _| {
        // A bounded read over an idle client: it times out at the bound, not at a slice multiple
        // beyond it, and not early.
        conn.set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let started = Instant::now();
        let mut byte = [0_u8; 1];
        let result = conn.read(&mut byte);
        let _ = sender
            .lock()
            .unwrap()
            .send((result.map_err(|e| e.kind()), started.elapsed()));
        // Then an unbounded read: only the stop flag ends it.
        conn.set_read_timeout(None).unwrap();
        let after_stop = conn.read(&mut byte);
        let _ = sender
            .lock()
            .unwrap()
            .send((after_stop.map_err(|e| e.kind()), Duration::ZERO));
    });
    let (mut server, _dir) = start(&identity, limits(4, 5), handler);
    let client = connect(server.local_addr(), &identity);

    let (result, elapsed) = receiver
        .recv_timeout(Duration::from_secs(5))
        .expect("first read");
    assert_eq!(result, Err(std::io::ErrorKind::TimedOut));
    assert!(
        elapsed >= Duration::from_millis(500) && elapsed < Duration::from_millis(900),
        "{elapsed:?}"
    );

    let stopping = Instant::now();
    server.shutdown();
    assert!(
        stopping.elapsed() < Duration::from_secs(1),
        "shutdown joins a worker blocked in a read within a slice or two: {:?}",
        stopping.elapsed()
    );
    let (result, _) = receiver
        .recv_timeout(Duration::from_secs(2))
        .expect("second read");
    assert_eq!(result, Err(std::io::ErrorKind::ConnectionAborted));
    drop(client);
}

/// D-35.9-03 A: the reply write has ONE absolute bound from its first write, across every write
/// and the flush. A reader that drains slowly enough that each write call makes progress inside
/// the bound still loses the connection at the bound, not never.
#[test]
fn a_slowly_drained_reply_is_cut_at_one_absolute_write_deadline() {
    let (tx, rx) = mpsc::channel::<(io::Result<()>, Duration)>();
    let tx = Mutex::new(tx);
    let handler: Handler = Arc::new(move |mut conn: TlsConn, _| {
        conn.set_write_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let started = Instant::now();
        let reply = vec![b'x'; 24 * 1024 * 1024];
        let outcome = conn.write_all(&reply).and_then(|()| conn.flush());
        let _ = tx.lock().unwrap().send((outcome, started.elapsed()));
        conn.close();
    });
    let identity = Identity::new();
    let (server, _dir) = start(&identity, limits(4, 5), handler);
    let mut tls = connect(server.local_addr(), &identity);
    // ~80 KB/s: every write call makes progress, none stalls for the old per-call second, and
    // the 24 MiB reply could not finish for minutes.
    let reader = std::thread::spawn(move || {
        let until = Instant::now() + Duration::from_secs(8);
        let mut chunk = [0_u8; 4096];
        while Instant::now() < until {
            match tls.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    });
    let (outcome, elapsed) = rx
        .recv_timeout(Duration::from_secs(20))
        .expect("the write ended");
    assert_eq!(
        outcome
            .expect_err("a reply nobody drains in time is cut")
            .kind(),
        io::ErrorKind::TimedOut
    );
    assert!(
        elapsed < Duration::from_secs(4),
        "cut at the absolute deadline, not after per-call restarts: {elapsed:?}"
    );
    reader.join().unwrap();
}

/// AC8: the key the listener loads is the one admitted; the path is never read again.
#[test]
fn an_admitted_key_is_loaded_from_its_bytes_not_from_the_path() {
    let identity = Identity::new();
    let dir = tempfile::tempdir().unwrap();
    let (cert, key_path) = identity.write(dir.path());
    let admitted = std::fs::read(&key_path).unwrap();
    // The path is replaced after admission: by garbage, then removed.
    std::fs::write(
        &key_path,
        b"-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n",
    )
    .unwrap();
    std::fs::remove_file(&key_path).unwrap();
    let source = KeySource::Pem(admitted.into());
    let (server, _) = {
        let server = SyncDriver::start(
            &EndpointConfig {
                bind: "127.0.0.1:0".parse().unwrap(),
                cert,
                key: source,
                limits: limits(2, 5),
            },
            hello(),
        )
        .expect("starts from the admitted bytes with the key file gone");
        (server, ())
    };
    let mut tls = connect(server.local_addr(), &identity);
    let mut seen = String::new();
    let _ = tls.read_to_string(&mut seen);
    assert_eq!(seen, "hello");
}

/// A pre-authentication refusal is counted although the client never reads the reply.
#[test]
fn a_refusal_is_counted_although_the_client_resets_without_reading() {
    let door = Arc::new(DoorHandler::new(
        Arc::new(NoSandbox),
        None,
        None,
        None,
        None,
    ));
    let handler = serve_door(
        door,
        DoorMode::RemoteAssertion {
            request: Duration::from_secs(5),
        },
    );
    let identity = Identity::new();
    let (server, _dir) = start(&identity, limits(4, 5), handler);
    for request in [
        tls_door::get("/v1/daemon", &["Authorization: Bearer anything"]),
        b"GET /v1/daemon HTTP/1.1\r\n\xff\xfe: x\r\n\r\n".to_vec(),
    ] {
        let mut tls = connect(server.local_addr(), &identity);
        tls.write_all(&request).unwrap();
        tls.flush().unwrap();
        drop(tls); // closes without reading the reply
    }
    wait_until("both refusals counted", || {
        let snapshot = server.counters().snapshot();
        snapshot.refused_bearer == 1 && snapshot.refused_malformed == 1
    });
}
