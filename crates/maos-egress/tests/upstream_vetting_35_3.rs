#![cfg(all(unix, feature = "daemon"))]
//! Story 35.3 AC3, AC4 and AC5 — the Worker proxy connects upstream only through `VettedAddrs`, and
//! a private or loopback upstream answer is admitted only for a `worker_egress` declaration.

use maos_domain::host_grant::EgressDestination;
use maos_domain::outbound::{Allowance, OutboundPolicy, ResolveFailed, ResolveHost, StreamPolicy};
use maos_domain::outbound_declaration::{Declarations, OutboundClass};
use maos_egress::{
    Allowlist, BearerTable, Credential, Limits, ProxyConfig, ProxyGuard, Refusal, RefusalSink,
};
use parking_lot::Mutex;
use std::{
    fs,
    io::{self, Read, Write},
    net::{IpAddr, TcpListener, TcpStream},
    os::unix::{fs::PermissionsExt, net::UnixStream},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Journal(Mutex<Vec<&'static str>>);
impl RefusalSink for Journal {
    fn confirm(&self, refusal: &Refusal<'_>) -> io::Result<()> {
        self.0.lock().push(refusal.reason);
        Ok(())
    }
}

/// Answers the names it knows, nothing else.
struct Answers(Vec<(&'static str, Vec<IpAddr>)>);
impl ResolveHost for Answers {
    fn resolve(&self, host: &str, _port: u16) -> Result<Vec<IpAddr>, ResolveFailed> {
        self.0
            .iter()
            .find(|(name, _)| *name == host)
            .map(|(_, answer)| answer.clone())
            .ok_or(ResolveFailed)
    }
}

struct Running {
    _directory: tempfile::TempDir,
    proxy: ProxyGuard,
    bearer: String,
    journal: Arc<Journal>,
}

fn destination(value: &str) -> EgressDestination {
    value.to_owned().try_into().unwrap()
}

fn start(
    requested: &[&str],
    granted: &[&str],
    declarations: &str,
    names: Vec<(&'static str, Vec<IpAddr>)>,
) -> Running {
    let directory = tempfile::tempdir().unwrap();
    fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let table = Arc::new(BearerTable::default());
    let requested: Vec<_> = requested.iter().map(|d| destination(d)).collect();
    let granted: Vec<_> = granted.iter().map(|d| destination(d)).collect();
    let policy = Arc::new(Allowlist::intersect(&requested, &granted));
    let bearer = table
        .mint(17, "worker", policy, Duration::from_secs(60))
        .unwrap();
    let declared = if declarations.is_empty() {
        Declarations::default()
    } else {
        Declarations::parse(declarations).unwrap()
    };
    let outbound = StreamPolicy::new(
        Allowance::new(
            OutboundPolicy::strict(),
            declared.for_class(OutboundClass::WorkerEgress),
        ),
        Arc::new(Answers(names)),
    );
    let journal = Arc::new(Journal::default());
    let proxy = ProxyGuard::bind(
        directory.path(),
        ProxyConfig {
            spirit_pid: 17,
            spirit_id: "worker".into(),
            table,
            credential: Credential::None,
            sink: journal.clone(),
            usage: None,
            limits: Limits::default(),
            outbound,
        },
    )
    .unwrap();
    Running {
        _directory: directory,
        proxy,
        bearer,
        journal,
    }
}

fn exchange(proxy: &ProxyGuard, route: &str, bearer: &str) -> String {
    let mut socket = UnixStream::connect(proxy.socket_path()).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    socket
        .write_all(
            format!("GET /{route}/v1/test HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {bearer}\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
    let mut bytes = Vec::new();
    loop {
        let mut buffer = [0u8; 4096];
        match socket.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => bytes.extend_from_slice(&buffer[..count]),
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => break,
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// A loopback fixture that counts connections and answers `200 ok` to a plain-http request.
fn fixture() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    (listener, port)
}

fn accepted(listener: &TcpListener, wait: Duration) -> Option<TcpStream> {
    let deadline = Instant::now() + wait;
    loop {
        match listener.accept() {
            Ok((socket, _)) => {
                socket.set_nonblocking(false).unwrap();
                return Some(socket);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return None;
                }
                thread::sleep(Duration::from_millis(2));
            }
            Err(error) => panic!("accept failed: {error}"),
        }
    }
}

fn serve_ok(socket: &mut TcpStream) {
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut seen = Vec::new();
    while !seen.ends_with(b"\r\n\r\n") {
        let mut byte = [0u8; 1];
        if socket.read(&mut byte).unwrap_or(0) == 0 {
            break;
        }
        seen.push(byte[0]);
    }
    socket
        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
        .unwrap();
}

// ── AC3 ──────────────────────────────────────────────────────────────────

#[test]
fn a_literal_loopback_upstream_needs_a_declaration() {
    let (listener, port) = fixture();
    let route = format!("127.0.0.1:{port}");
    // Without it the proxy refuses and the fixture sees no connection.
    let mut running = start(&[&route], &[&route], "", vec![]);
    let reply = exchange(&running.proxy, &route, &running.bearer);
    assert!(reply.starts_with("HTTP/1.1 403"), "{reply}");
    assert_eq!(*running.journal.0.lock(), ["unsafe-upstream-resolution"]);
    assert!(accepted(&listener, Duration::from_millis(300)).is_none());
    running.proxy.stop_and_join().unwrap();

    // A declaration for another port, or in another scheme or class, admits nothing.
    for declared in [
        format!("worker_egress=http://127.0.0.1:{}", port.wrapping_add(1)),
        format!("worker_egress=https://127.0.0.1:{port}"),
        format!("provider=http://127.0.0.1:{port}"),
    ] {
        let mut running = start(&[&route], &[&route], &declared, vec![]);
        let reply = exchange(&running.proxy, &route, &running.bearer);
        assert!(reply.starts_with("HTTP/1.1 403"), "{declared}: {reply}");
        assert_eq!(*running.journal.0.lock(), ["unsafe-upstream-resolution"]);
        running.proxy.stop_and_join().unwrap();
    }
    assert!(accepted(&listener, Duration::from_millis(200)).is_none());

    // With `worker_egress=http://127.0.0.1:<port>` the request reaches the fixture over plain http.
    let declared = format!("worker_egress=http://127.0.0.1:{port}");
    let mut running = start(&[&route], &[&route], &declared, vec![]);
    let client = {
        let socket = running.proxy.socket_path().to_owned();
        let bearer = running.bearer.clone();
        let route = route.clone();
        thread::spawn(move || {
            let mut stream = UnixStream::connect(socket).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            stream
                .write_all(format!("GET /{route}/v1/test HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {bearer}\r\n\r\n").as_bytes())
                .unwrap();
            let mut reply = Vec::new();
            let _ = stream.read_to_end(&mut reply);
            String::from_utf8_lossy(&reply).into_owned()
        })
    };
    let mut upstream = accepted(&listener, Duration::from_secs(5)).expect("the declared upstream");
    serve_ok(&mut upstream);
    let reply = client.join().unwrap();
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    assert!(running.journal.0.lock().is_empty());
    running.proxy.stop_and_join().unwrap();
}

// ── AC4 ──────────────────────────────────────────────────────────────────

#[test]
fn a_grant_authorizes_and_only_a_declaration_admits_a_private_answer() {
    let private: IpAddr = "10.4.4.4".parse().unwrap();
    let public: IpAddr = "93.184.216.34".parse().unwrap();
    let loopback: IpAddr = "127.0.0.1".parse().unwrap();
    let (listener, port) = fixture();
    let route = format!("corp.internal:{port}");
    let names = || {
        vec![
            ("corp.internal", vec![loopback]),
            ("mixed.internal", vec![public, private]),
            ("private.internal", vec![private]),
        ]
    };

    // Granted, answer is loopback, no declaration: refused, the fixture sees nothing.
    let mut running = start(&[&route], &[&route], "", names());
    let reply = exchange(&running.proxy, &route, &running.bearer);
    assert!(reply.starts_with("HTTP/1.1 403"), "{reply}");
    assert_eq!(*running.journal.0.lock(), ["unsafe-upstream-resolution"]);
    running.proxy.stop_and_join().unwrap();
    assert!(accepted(&listener, Duration::from_millis(300)).is_none());

    // A mixed answer for an undeclared name is refused, a private one too.
    for name in ["mixed.internal", "private.internal"] {
        let route = format!("{name}:{port}");
        let mut running = start(&[&route], &[&route], "", names());
        let reply = exchange(&running.proxy, &route, &running.bearer);
        assert!(reply.starts_with("HTTP/1.1 403"), "{name}: {reply}");
        assert_eq!(*running.journal.0.lock(), ["unsafe-upstream-resolution"]);
        running.proxy.stop_and_join().unwrap();
    }

    // A declared destination the Worker is not granted is still refused, before any vetting.
    let declared = format!("worker_egress=https://corp.internal:{port}");
    let other = format!("other.internal:{port}");
    let mut running = start(&[&route], &[&other], &declared, names());
    let reply = exchange(&running.proxy, &route, &running.bearer);
    assert!(reply.starts_with("HTTP/1.1 403"), "{reply}");
    assert_eq!(*running.journal.0.lock(), ["unauthorized-destination"]);
    running.proxy.stop_and_join().unwrap();
    assert!(accepted(&listener, Duration::from_millis(300)).is_none());

    // Granted and declared: the request goes upstream to the vetted address (https to a name:
    // the fixture is reached, then the handshake it cannot answer fails, which is a transport
    // failure and not an unsafe-upstream refusal).
    let mut running = start(&[&route], &[&route], &declared, names());
    let client = {
        let socket = running.proxy.socket_path().to_owned();
        let bearer = running.bearer.clone();
        let route = route.clone();
        thread::spawn(move || {
            let mut stream = UnixStream::connect(socket).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            stream
                .write_all(format!("GET /{route}/v1/test HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {bearer}\r\n\r\n").as_bytes())
                .unwrap();
            let mut reply = Vec::new();
            let _ = stream.read_to_end(&mut reply);
            String::from_utf8_lossy(&reply).into_owned()
        })
    };
    let upstream = accepted(&listener, Duration::from_secs(5)).expect("the declared name connects");
    drop(upstream);
    let reply = client.join().unwrap();
    assert!(
        reply.starts_with("HTTP/1.1 502") || reply.starts_with("HTTP/1.1 403"),
        "{reply}"
    );
    let rows = running.journal.0.lock().clone();
    assert!(
        !rows.contains(&"unsafe-upstream-resolution"),
        "a declared destination is vetted, not refused: {rows:?}"
    );
    running.proxy.stop_and_join().unwrap();
}

// ── AC5 ──────────────────────────────────────────────────────────────────

#[test]
fn a_name_that_does_not_resolve_is_refused_and_no_dns_runs_in_the_proxy() {
    // The injected resolver is the only lookup: a name it does not know cannot be reached, so
    // nothing falls back to the operating system's resolver.
    let (listener, port) = fixture();
    let route = format!("localhost:{port}");
    let mut running = start(&[&route], &[&route], "", vec![]);
    let reply = exchange(&running.proxy, &route, &running.bearer);
    assert!(reply.starts_with("HTTP/1.1 403"), "{reply}");
    assert_eq!(*running.journal.0.lock(), ["unsafe-upstream-resolution"]);
    running.proxy.stop_and_join().unwrap();
    assert!(accepted(&listener, Duration::from_millis(300)).is_none());
}
