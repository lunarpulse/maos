//! Story 35.10 (AD-21; D-35.10-01, -02, -03) — the shared TLS endpoint's async driver, as a face
//! outside `tls_listener.rs` mounts on it: the handshake, the terms, the permit cap, the one
//! absolute deadline, the stop, and the audience registry. Everything is loopback with a scratch
//! certificate and a real rustls client; the face is a fixture that uses only the public API.
#![cfg(all(feature = "network", feature = "online-adapters"))]
#![forbid(unsafe_code)]

#[path = "support/tls_door_35_9.rs"]
mod tls_door;

use maos_bin::host_config::{HostConfig, HostConfigKind};
use maos_bin::host_remote_door::RemoteDoorLimits;
use maos_bin::tls_listener::{
    async_face, door_server_config, load_pem, AsyncConn, AsyncDriver, AsyncHandler, AsyncTlsServer,
    AudienceRegistry, Counters, EndpointConfig, Face, KeySource,
};
use rustls::client::ResolvesClientCert;
use rustls::pki_types::ServerName;
use rustls::sign::CertifiedKey;
use rustls::{ClientConfig, RootCertStore};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tls_door::{Identity, BOTH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

type Client = tokio_rustls::client::TlsStream<TcpStream>;

fn limits(connections: u32, handshake_secs: u64, request_secs: u64) -> RemoteDoorLimits {
    RemoteDoorLimits {
        connections,
        handshake_secs,
        request_secs,
    }
}

/// The fixture face: counts each connection it is given, then reads until its client stops.
fn holding(invoked: &Arc<AtomicUsize>) -> AsyncHandler {
    let invoked = Arc::clone(invoked);
    async_face(move |mut conn: AsyncConn, _counters: Arc<Counters>| {
        let invoked = Arc::clone(&invoked);
        async move {
            invoked.fetch_add(1, Ordering::SeqCst);
            let mut buffer = [0_u8; 64];
            while let Ok(read) = conn.read(&mut buffer).await {
                if read == 0 {
                    break;
                }
            }
        }
    })
}

struct Fixture {
    server: AsyncTlsServer,
    identity: Identity,
    addr: SocketAddr,
    _dir: tempfile::TempDir,
}

async fn start(limits: RemoteDoorLimits, handler: AsyncHandler) -> Fixture {
    let identity = Identity::new();
    let dir = tempfile::tempdir().unwrap();
    let (cert, key) = identity.write(dir.path());
    let server = AsyncDriver::start(
        &EndpointConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            cert,
            key: KeySource::Path(key),
            limits,
        },
        handler,
    )
    .await
    .expect("start");
    let addr = server.local_addr();
    Fixture {
        server,
        identity,
        addr,
        _dir: dir,
    }
}

async fn connect(fixture: &Fixture) -> Client {
    connect_with(fixture.addr, fixture.identity.client_config(BOTH))
        .await
        .expect("handshake")
}

async fn connect_with(addr: SocketAddr, config: Arc<ClientConfig>) -> std::io::Result<Client> {
    let tcp = TcpStream::connect(addr).await?;
    TlsConnector::from(config)
        .connect(ServerName::try_from("localhost").unwrap(), tcp)
        .await
}

async fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Reads until the peer closes (EOF or an error), within `bound`.
async fn closed_within<R: AsyncReadExt + Unpin>(stream: &mut R, bound: Duration) -> Duration {
    let started = Instant::now();
    let mut sink = [0_u8; 256];
    let ended = tokio::time::timeout(bound, async {
        loop {
            match stream.read(&mut sink).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
    })
    .await;
    assert!(ended.is_ok(), "the server did not close within {bound:?}");
    started.elapsed()
}

#[tokio::test]
async fn a_face_outside_the_module_mounts_through_the_public_api_and_gets_the_tls_stream() {
    // `serve_hello` names the type the driver yields: the face API, not an internal type. The guard
    // wraps the `tokio_rustls::server::TlsStream<TcpStream>`, reachable through `tls()`.
    async fn serve_hello(mut conn: AsyncConn) {
        let _tls: &tokio_rustls::server::TlsStream<tokio::net::TcpStream> = conn.tls();
        assert_eq!(
            conn.tls().get_ref().1.alpn_protocol(),
            Some(&b"http/1.1"[..])
        );
        let _ = conn.write_all(b"hello").await;
        let _ = conn.shutdown().await;
    }
    let handler = async_face(|conn, _| serve_hello(conn));
    let fixture = start(limits(4, 5, 5), handler).await;
    let mut client = connect(&fixture).await;
    let mut said = String::new();
    client.read_to_string(&mut said).await.ok();
    assert_eq!(said, "hello");
}

#[derive(Debug, Default)]
struct Recording(AtomicBool);

impl ResolvesClientCert for Recording {
    fn resolve(
        &self,
        _roots: &[&[u8]],
        _schemes: &[rustls::SignatureScheme],
    ) -> Option<Arc<CertifiedKey>> {
        self.0.store(true, Ordering::SeqCst);
        None
    }

    fn has_certs(&self) -> bool {
        false
    }
}

#[tokio::test]
async fn the_async_driver_offers_tls13_and_tls12_with_alpn_http11_and_asks_for_no_client_certificate(
) {
    let invoked = Arc::new(AtomicUsize::new(0));
    let fixture = start(limits(4, 5, 5), holding(&invoked)).await;
    for version in [&rustls::version::TLS13, &rustls::version::TLS12] {
        let asked = Arc::new(Recording::default());
        let mut roots = RootCertStore::empty();
        roots
            .add(rustls::pki_types::CertificateDer::from(
                fixture.identity.cert_der.clone(),
            ))
            .unwrap();
        let mut config =
            ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_protocol_versions(&[version])
                .unwrap()
                .with_root_certificates(roots)
                .with_client_cert_resolver(asked.clone());
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        let client = connect_with(fixture.addr, Arc::new(config))
            .await
            .expect("a client limited to one version completes the handshake");
        let (_, session) = client.get_ref();
        assert_eq!(session.alpn_protocol(), Some(&b"http/1.1"[..]));
        assert_eq!(
            session.protocol_version(),
            Some(version.version),
            "the negotiated version is the one the client offered"
        );
        let chain = session.peer_certificates().expect("a server certificate");
        assert_eq!(chain[0].as_ref(), fixture.identity.cert_der.as_slice());
        assert!(
            !asked.0.load(Ordering::SeqCst),
            "the endpoint asked a client for a certificate"
        );
    }
}

#[tokio::test]
async fn a_plaintext_client_never_reaches_the_face_and_its_permit_is_freed() {
    let invoked = Arc::new(AtomicUsize::new(0));
    let fixture = start(limits(1, 5, 5), holding(&invoked)).await;
    let mut plain = TcpStream::connect(fixture.addr).await.unwrap();
    plain
        .write_all(b"GET / HTTP/1.1\r\nHost: door\r\n\r\n")
        .await
        .unwrap();
    closed_within(&mut plain, Duration::from_secs(5)).await;
    wait_until("the failed handshake to be counted", || {
        fixture.server.counters().snapshot().handshake_failed == 1
    })
    .await;
    assert_eq!(invoked.load(Ordering::SeqCst), 0, "the face was invoked");
    // The one permit is free again.
    let _client = connect(&fixture).await;
    wait_until("the face to receive the next client", || {
        invoked.load(Ordering::SeqCst) == 1
    })
    .await;
}

#[tokio::test]
async fn a_stalled_handshake_is_dropped_at_handshake_secs_and_its_permit_is_freed() {
    let invoked = Arc::new(AtomicUsize::new(0));
    let fixture = start(limits(1, 1, 5), holding(&invoked)).await;

    // One client opens a connection and sends nothing.
    let mut silent = TcpStream::connect(fixture.addr).await.unwrap();
    let silent_for = closed_within(&mut silent, Duration::from_secs(6)).await;
    assert!(
        silent_for >= Duration::from_millis(900),
        "dropped before handshake_secs: {silent_for:?}"
    );

    // Another sends the start of a ClientHello record and stops.
    let mut partial = TcpStream::connect(fixture.addr).await.unwrap();
    partial
        .write_all(&[0x16, 0x03, 0x01, 0x00, 0xf0, 0x01, 0x00, 0x00, 0xec])
        .await
        .unwrap();
    let partial_for = closed_within(&mut partial, Duration::from_secs(6)).await;
    assert!(
        partial_for >= Duration::from_millis(900),
        "dropped before handshake_secs: {partial_for:?}"
    );

    wait_until("both stalls to be counted", || {
        fixture.server.counters().snapshot().handshake_timeout == 2
    })
    .await;
    assert_eq!(invoked.load(Ordering::SeqCst), 0, "the face was invoked");
    let _client = connect(&fixture).await;
    wait_until("the face to receive the next client", || {
        invoked.load(Ordering::SeqCst) == 1
    })
    .await;
}

/// Two handshaken clients held open, the face invoked for each.
async fn two_held(invoked: &Arc<AtomicUsize>) -> (Fixture, Client, Client) {
    let fixture = start(limits(2, 5, 30), holding(invoked)).await;
    let first = connect(&fixture).await;
    let second = connect(&fixture).await;
    wait_until("the face to receive both clients", || {
        invoked.load(Ordering::SeqCst) == 2
    })
    .await;
    (fixture, first, second)
}

#[tokio::test]
async fn a_connection_over_the_cap_is_closed_unserved_and_counted() {
    let invoked = Arc::new(AtomicUsize::new(0));
    let (fixture, _first, _second) = two_held(&invoked).await;
    assert_eq!(fixture.server.connections(), 2);

    let mut third = TcpStream::connect(fixture.addr).await.unwrap();
    closed_within(&mut third, Duration::from_secs(5)).await;
    assert_eq!(fixture.server.counters().snapshot().over_cap, 1);
    // A TLS client over the cap fails its handshake too.
    assert!(
        connect_with(fixture.addr, fixture.identity.client_config(BOTH))
            .await
            .is_err(),
        "a third client completed a handshake over the cap"
    );
    assert_eq!(
        invoked.load(Ordering::SeqCst),
        2,
        "the face ran a third time"
    );
}

#[tokio::test]
async fn a_permit_is_freed_when_a_connection_drops_without_restarting_the_driver() {
    let invoked = Arc::new(AtomicUsize::new(0));
    let (fixture, mut first, _second) = two_held(&invoked).await;
    first.shutdown().await.ok();
    drop(first);
    wait_until("the closed connection's permit", || {
        fixture.server.connections() == 1
    })
    .await;
    let mut third = connect(&fixture).await;
    wait_until("the face to receive the new client", || {
        invoked.load(Ordering::SeqCst) == 3
    })
    .await;
    third.shutdown().await.ok();
}

#[tokio::test]
async fn each_connection_has_one_absolute_deadline_whatever_progress_its_client_makes() {
    let invoked = Arc::new(AtomicUsize::new(0));
    let fixture = start(limits(2, 5, 2), holding(&invoked)).await;

    // An idle client.
    let mut idle = connect(&fixture).await;
    let idle_started = Instant::now();
    // A client that sends one byte every 100 ms: progress inside every read, forever.
    let drip = connect(&fixture).await;
    let drip_started = Instant::now();
    let (mut drip_read, mut drip_write) = tokio::io::split(drip);
    let dripper = tokio::spawn(async move {
        loop {
            if drip_write.write_all(b"x").await.is_err() || drip_write.flush().await.is_err() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    });
    wait_until("the face to receive both clients", || {
        invoked.load(Ordering::SeqCst) == 2
    })
    .await;

    closed_within(&mut idle, Duration::from_secs(8)).await;
    let idle_for = idle_started.elapsed();
    closed_within(&mut drip_read, Duration::from_secs(8)).await;
    let drip_for = drip_started.elapsed();
    dripper.abort();
    for (who, took) in [("idle", idle_for), ("slow-drip", drip_for)] {
        assert!(
            took >= Duration::from_millis(1_800),
            "the {who} client was cut before request_secs: {took:?}"
        );
        assert!(
            took <= Duration::from_millis(4_500),
            "the {who} client outlived request_secs: {took:?}"
        );
    }

    wait_until("both permits to be freed", || {
        fixture.server.connections() == 0
    })
    .await;
    let _next = connect(&fixture).await;
    wait_until("a following client to be served", || {
        invoked.load(Ordering::SeqCst) == 3
    })
    .await;
}

#[tokio::test]
async fn stopping_the_driver_drops_every_open_connection_and_frees_their_permits() {
    let invoked = Arc::new(AtomicUsize::new(0));
    let (mut fixture, mut first, mut second) = two_held(&invoked).await;
    fixture.server.shutdown().await;
    closed_within(&mut first, Duration::from_secs(5)).await;
    closed_within(&mut second, Duration::from_secs(5)).await;
    assert_eq!(
        fixture.server.connections(),
        0,
        "a permit outlived the stop"
    );
    assert!(
        TcpStream::connect(fixture.addr).await.is_err(),
        "the stopped driver still accepts"
    );
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn a_face_with_the_doors_audience_refuses_with_the_duplicate_audience_code() {
    let door = "https://operator.example.com/door";
    for clash in [door, "https://operator.example.com/door/"] {
        let mut registry = AudienceRegistry::default();
        registry.claim(Face::Door, strings(&[door])).unwrap();
        let error = registry
            .claim(Face::Mounted("mcp"), strings(&[clash]))
            .expect_err("equal audiences");
        assert_eq!(error.kind, HostConfigKind::A2a);
        assert_eq!(error.kind.as_str(), "host_config_a2a");
    }
    // The order of the claims does not matter.
    let mut registry = AudienceRegistry::default();
    registry
        .claim(Face::Mounted("mcp"), strings(&[door]))
        .unwrap();
    assert!(registry.claim(Face::Door, strings(&[door])).is_err());
    // A distinct audience registers, and the face may repeat its own.
    let mut registry = AudienceRegistry::default();
    registry.claim(Face::Door, strings(&[door])).unwrap();
    registry
        .claim(
            Face::Mounted("mcp"),
            strings(&[
                "https://operator.example.com/mcp",
                "https://operator.example.com/mcp",
            ]),
        )
        .unwrap();
}

#[tokio::test]
async fn a_face_with_the_audience_of_an_a2a_listener_refuses_and_a_distinct_one_binds() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("cert.pem"), b"c").unwrap();
    std::fs::write(dir.path().join("key.pem"), b"k").unwrap();
    let path = dir.path().join("host.toml");
    std::fs::write(
        &path,
        r#"
[host.a2a]
bind = "127.0.0.1:7643"
public_url = "https://agents.example.com/"
tls_cert = "cert.pem"
tls_key = "key.pem"

[[host.a2a.expose]]
spirit = "mira"
alias = "mira"

[[host.a2a.peer]]
name = "acme"
issuer = "https://idp.acme.example"
subject = "agent-7"
intents = { mira = ["a2a-task:send", "a2a-task:read"] }
"#,
    )
    .unwrap();
    let config = HostConfig::load(&path).unwrap();
    let a2a = config.a2a().expect("an a2a table");
    let audiences = a2a.effective_audiences();
    assert!(!audiences.is_empty());

    let mut registry = AudienceRegistry::default();
    registry.claim(Face::A2a, audiences.clone()).unwrap();
    let error = registry
        .claim(Face::Mounted("mcp"), audiences.clone())
        .expect_err("an A2A audience");
    assert_eq!(error.kind.as_str(), "host_config_a2a");

    // The refused face does not bind; a face with a distinct audience registers and does.
    registry
        .claim(Face::Mounted("mcp"), strings(&["https://mcp.example.com/"]))
        .unwrap();
    let invoked = Arc::new(AtomicUsize::new(0));
    let fixture = start(limits(2, 5, 5), holding(&invoked)).await;
    let _client = connect(&fixture).await;
}

fn scripted_acceptor(
    mut script: Vec<std::io::Error>,
    then_wait: bool,
) -> maos_bin::tls_listener::AsyncAcceptFn {
    script.reverse();
    let script = std::sync::Mutex::new(script);
    Box::new(move || {
        let next = script.lock().unwrap().pop();
        Box::pin(async move {
            match next {
                Some(error) => Err(error),
                None if then_wait => std::future::pending().await,
                None => Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
            }
        })
    })
}

fn any_tls_config() -> Arc<rustls::ServerConfig> {
    let identity = Identity::new();
    let dir = tempfile::tempdir().unwrap();
    let (cert, key) = identity.write(dir.path());
    let (chain, key) = load_pem(&cert, &key).unwrap();
    door_server_config(chain, key).unwrap()
}

#[tokio::test]
async fn a_fatal_accept_error_ends_the_loop_and_exited_resolves_while_a_requested_stop_does_not() {
    let addr: SocketAddr = "127.0.0.1:1".parse().unwrap();
    let invoked = Arc::new(AtomicUsize::new(0));
    // Retryable errors and resource exhaustion (EMFILE) do not end the loop; the first other
    // error does.
    let started = Instant::now();
    let server = AsyncDriver::start_with_acceptor(
        any_tls_config(),
        addr,
        limits(4, 5, 5),
        holding(&invoked),
        scripted_acceptor(
            vec![
                std::io::Error::from(std::io::ErrorKind::Interrupted),
                std::io::Error::from(std::io::ErrorKind::ConnectionAborted),
                std::io::Error::from_raw_os_error(24),
            ],
            false,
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

    let mut server = AsyncDriver::start_with_acceptor(
        any_tls_config(),
        addr,
        limits(4, 5, 5),
        holding(&invoked),
        scripted_acceptor(Vec::new(), true),
    );
    server.shutdown().await;
    assert!(
        tokio::time::timeout(Duration::from_millis(300), server.exited())
            .await
            .is_err(),
        "a stop the root asked for is not an exit"
    );
}

/// A face that moves the connection into a task of its own and returns at once.
fn spawning(
    invoked: &Arc<AtomicUsize>,
    task: impl Fn(AsyncConn) -> tokio::task::JoinHandle<()> + Send + Sync + 'static,
) -> AsyncHandler {
    let invoked = Arc::clone(invoked);
    async_face(move |conn: AsyncConn, _counters: Arc<Counters>| {
        invoked.fetch_add(1, Ordering::SeqCst);
        drop(task(conn));
        async {}
    })
}

/// Reads until the driver ends the connection; records when the read failed.
fn reader(
    ended: &Arc<std::sync::Mutex<Option<Instant>>>,
) -> impl Fn(AsyncConn) -> tokio::task::JoinHandle<()> {
    let ended = Arc::clone(ended);
    move |mut conn| {
        let ended = Arc::clone(&ended);
        tokio::spawn(async move {
            let mut buffer = [0_u8; 16];
            loop {
                match conn.read(&mut buffer).await {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(_) => {
                        *ended.lock().unwrap() = Some(Instant::now());
                        break;
                    }
                }
            }
        })
    }
}

#[tokio::test]
async fn a_connection_a_face_moves_into_its_own_task_ends_at_the_deadline() {
    let invoked = Arc::new(AtomicUsize::new(0));
    let ended = Arc::new(std::sync::Mutex::new(None));
    let fixture = start(limits(2, 5, 1), spawning(&invoked, reader(&ended))).await;
    let mut client = connect(&fixture).await;
    let started = Instant::now();
    wait_until("the face to receive the client", || {
        invoked.load(Ordering::SeqCst) == 1
    })
    .await;
    // The face's handler returned at once; the connection must still end at the deadline.
    closed_within(&mut client, Duration::from_secs(6)).await;
    let at = ended
        .lock()
        .unwrap()
        .expect("the face's task saw its I/O fail");
    let lived = at.duration_since(started);
    assert!(
        lived >= Duration::from_millis(800),
        "ended early: {lived:?}"
    );
    assert!(
        lived <= Duration::from_millis(3_500),
        "outlived request_secs: {lived:?}"
    );
    wait_until("the permit to be freed", || {
        fixture.server.connections() == 0
    })
    .await;
}

#[tokio::test]
async fn a_connection_a_face_moves_into_its_own_task_keeps_its_permit_until_the_deadline() {
    let invoked = Arc::new(AtomicUsize::new(0));
    // The holder never does I/O: only the permit can stop a second connection.
    let holder = spawning(&invoked, |conn| {
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(30)).await;
            drop(conn);
        })
    });
    let fixture = start(limits(1, 5, 2), holder).await;
    let _first = connect(&fixture).await;
    wait_until("the face to receive the client", || {
        invoked.load(Ordering::SeqCst) == 1
    })
    .await;
    // The handler has returned, the connection lives on: the cap still holds.
    assert_eq!(
        fixture.server.connections(),
        1,
        "the permit left with the handler"
    );
    let mut second = TcpStream::connect(fixture.addr).await.unwrap();
    closed_within(&mut second, Duration::from_secs(5)).await;
    assert_eq!(fixture.server.counters().snapshot().over_cap, 1);
    assert_eq!(
        invoked.load(Ordering::SeqCst),
        1,
        "a second connection was served over the cap"
    );
    // At the deadline the permit is freed and a new client is served.
    wait_until("the permit at the deadline", || {
        fixture.server.connections() == 0
    })
    .await;
    let _third = connect(&fixture).await;
    wait_until("the next client", || invoked.load(Ordering::SeqCst) == 2).await;
}

#[tokio::test]
async fn a_connection_a_face_moves_into_its_own_task_ends_at_the_stop() {
    let invoked = Arc::new(AtomicUsize::new(0));
    let ended = Arc::new(std::sync::Mutex::new(None));
    let fixture = start(limits(2, 5, 30), spawning(&invoked, reader(&ended))).await;
    let mut fixture = fixture;
    let _client = connect(&fixture).await;
    wait_until("the face to receive the client", || {
        invoked.load(Ordering::SeqCst) == 1
    })
    .await;
    fixture.server.shutdown().await;
    wait_until("the face's task to see its I/O fail", || {
        ended.lock().unwrap().is_some()
    })
    .await;
    assert_eq!(fixture.server.connections(), 0);
}

#[tokio::test]
async fn a_cancelled_shutdown_leaves_the_next_one_to_wait_for_the_connections() {
    let invoked = Arc::new(AtomicUsize::new(0));
    let (mut fixture, _first, _second) = two_held(&invoked).await;
    // Polled once, then dropped before the accept task has run: the first call is cancelled.
    tokio::select! {
        biased;
        () = fixture.server.shutdown() => panic!("the first shutdown finished at its first poll"),
        () = std::future::ready(()) => {}
    }
    fixture.server.shutdown().await;
    assert_eq!(
        fixture.server.connections(),
        0,
        "the second shutdown returned before the connections were dropped"
    );
}
