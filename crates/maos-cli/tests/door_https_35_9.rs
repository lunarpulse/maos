//! Story 35.9 (AC23, AC24) — `maosctl` against an https operator door: the server certificate is
//! verified against `MAOS_OPERATOR_CA_FILE`, the assertion is the only credential, and every
//! refusal happens before a request byte (or a connection) leaves the process.
//!
//! The server is a scratch rustls listener in this file; the door's own handler is covered by
//! `maos-bin`'s `remote_door_35_9`.
#![cfg(feature = "tls")]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use maos_cli::door_client::{
    self, DoorConfig, DoorError, ENV_ASSERTION_FILE, ENV_CA_FILE, ENV_ENDPOINT, ENV_TOKEN,
};

const ASSERTION: &str = "header.payload.signature";

/// The process environment is global; every test takes this lock and sets all five names.
static ENV: Mutex<()> = Mutex::new(());

struct Env(MutexGuard<'static, ()>);

impl Env {
    fn set(vars: &[(&str, Option<&str>)]) -> Self {
        let guard = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        for name in [ENV_ENDPOINT, ENV_TOKEN, ENV_CA_FILE, ENV_ASSERTION_FILE] {
            std::env::remove_var(name);
        }
        for (name, value) in vars {
            if let Some(value) = value {
                std::env::set_var(name, value);
            }
        }
        Self(guard)
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        for name in [ENV_ENDPOINT, ENV_TOKEN, ENV_CA_FILE, ENV_ASSERTION_FILE] {
            std::env::remove_var(name);
        }
    }
}

struct Identity {
    cert_pem: String,
    cert_der: Vec<u8>,
    key_der: Vec<u8>,
}

impl Identity {
    fn new(names: &[&str]) -> Self {
        let made = rcgen::generate_simple_self_signed(
            names
                .iter()
                .map(|n| (*n).to_owned())
                .collect::<Vec<String>>(),
        )
        .expect("scratch certificate");
        Self {
            cert_pem: made.cert.pem(),
            cert_der: made.cert.der().to_vec(),
            key_der: made.key_pair.serialize_der(),
        }
    }

    fn write_ca(&self, dir: &Path) -> PathBuf {
        let path = dir.join("ca.pem");
        std::fs::write(&path, &self.cert_pem).unwrap();
        path
    }

    fn server_config(&self) -> Arc<rustls::ServerConfig> {
        let key = rustls::pki_types::PrivateKeyDer::try_from(self.key_der.clone()).unwrap();
        Arc::new(
            rustls::ServerConfig::builder_with_provider(Arc::new(
                rustls::crypto::ring::default_provider(),
            ))
            .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![self.cert_der.clone().into()], key)
            .unwrap(),
        )
    }
}

/// What the scratch server saw on one connection: the application bytes the client sent.
struct Served {
    addr: SocketAddr,
    worker: JoinHandle<Vec<u8>>,
}

impl Served {
    fn finish(self) -> Vec<u8> {
        self.worker.join().expect("fixture worker")
    }
}

/// A rustls server that answers the first connection with `reply` after reading one request
/// head, and returns every application byte it read (empty when the handshake failed).
fn serve_once(identity: &Identity, reply: &'static str) -> Served {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let config = identity.server_config();
    let worker = std::thread::spawn(move || {
        let (tcp, _) = listener.accept().expect("accept");
        tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        tcp.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut seen = Vec::new();
        let Ok(connection) = rustls::ServerConnection::new(config) else {
            return seen;
        };
        let mut tls = rustls::StreamOwned::new(connection, tcp);
        let mut chunk = [0_u8; 4096];
        while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
            match tls.read(&mut chunk) {
                Ok(0) | Err(_) => return seen,
                Ok(n) => seen.extend_from_slice(&chunk[..n]),
            }
        }
        let _ = tls.write_all(reply.as_bytes());
        tls.conn.send_close_notify();
        let _ = tls.flush();
        seen
    });
    Served { addr, worker }
}

fn ok_reply() -> &'static str {
    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nX-Maos-Operator: alice@example.test\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}"
}

struct Files {
    dir: tempfile::TempDir,
}

impl Files {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn assertion(&self) -> String {
        let path = self.dir.path().join("assertion.jwt");
        std::fs::write(&path, ASSERTION).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        path.display().to_string()
    }
}

fn expect_config(result: Result<DoorConfig, DoorError>) -> String {
    match result {
        Err(DoorError::Config(message)) => message,
        Err(_) => panic!("expected a configuration error"),
        Ok(_) => panic!("expected a configuration error, got a door"),
    }
}

/// A bound listener nobody serves: the proof that a configuration error never connected.
fn silent_listener() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let endpoint = format!("https://{}", listener.local_addr().unwrap());
    (listener, endpoint)
}

fn assert_never_connected(listener: &TcpListener) {
    match listener.accept() {
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
        Err(error) => panic!("unexpected accept error {error}"),
        Ok(_) => panic!("a configuration error must not connect"),
    }
}

#[test]
fn a_trusted_door_gets_the_assertion_and_never_an_authorization_header() {
    let identity = Identity::new(&["localhost", "127.0.0.1"]);
    let files = Files::new();
    let ca = identity.write_ca(files.dir.path());
    let served = serve_once(&identity, ok_reply());
    let endpoint = format!("https://{}", served.addr);
    let assertion = files.assertion();
    let _env = Env::set(&[
        (ENV_ENDPOINT, Some(&endpoint)),
        (ENV_CA_FILE, Some(&ca.display().to_string())),
        (ENV_ASSERTION_FILE, Some(&assertion)),
    ]);

    let config = door_client::resolve_door()
        .ok()
        .expect("an https door resolves");
    let response = door_client::exchange(
        &config,
        "GET",
        "/v1/daemon",
        None,
        Duration::from_millis(500),
    )
    .ok()
    .expect("the exchange succeeds against a trusted certificate");
    assert_eq!(response.status, 200);
    assert_eq!(response.operator.as_deref(), Some("alice@example.test"));

    let wire = String::from_utf8(served.finish()).unwrap();
    let lower = wire.to_ascii_lowercase();
    assert!(lower.starts_with("get /v1/daemon http/1.1\r\n"), "{wire}");
    assert!(
        lower.contains(&format!("x-maos-operator-assertion: {ASSERTION}")),
        "the assertion header is sent: {wire}"
    );
    assert!(
        !lower.contains("authorization"),
        "no Authorization header and no bearer bytes reach an https door: {wire}"
    );
    assert!(
        lower.contains(&format!(
            "host: {}",
            endpoint.trim_start_matches("https://")
        )),
        "the Host header is the authority the operator wrote: {wire}"
    );
}

#[test]
fn a_set_bearer_token_with_an_https_endpoint_is_refused_before_any_connection() {
    let identity = Identity::new(&["127.0.0.1"]);
    let files = Files::new();
    let ca = identity.write_ca(files.dir.path());
    let (listener, endpoint) = silent_listener();
    let assertion = files.assertion();
    let _env = Env::set(&[
        (ENV_ENDPOINT, Some(&endpoint)),
        (ENV_TOKEN, Some("0123456789abcdef0123456789abcdef")),
        (ENV_CA_FILE, Some(&ca.display().to_string())),
        (ENV_ASSERTION_FILE, Some(&assertion)),
    ]);

    let message = expect_config(door_client::resolve_door());
    assert!(message.contains(ENV_TOKEN), "{message}");
    assert!(
        !message.contains("0123456789abcdef"),
        "the token value is never echoed: {message}"
    );
    assert_never_connected(&listener);
}

#[test]
fn a_missing_empty_or_unusable_ca_file_is_refused_before_any_connection() {
    let files = Files::new();
    let (listener, endpoint) = silent_listener();
    let assertion = files.assertion();
    let empty = files.dir.path().join("empty.pem");
    std::fs::write(&empty, "").unwrap();
    let garbage = files.dir.path().join("garbage.pem");
    std::fs::write(
        &garbage,
        "-----BEGIN CERTIFICATE-----\n!!!\n-----END CERTIFICATE-----\n",
    )
    .unwrap();
    let absent = files.dir.path().join("absent.pem");

    {
        let _env = Env::set(&[
            (ENV_ENDPOINT, Some(&endpoint)),
            (ENV_ASSERTION_FILE, Some(&assertion)),
        ]);
        let message = expect_config(door_client::resolve_door());
        assert!(message.contains(ENV_CA_FILE), "{message}");
    }
    for ca in [empty, garbage, absent] {
        let _env = Env::set(&[
            (ENV_ENDPOINT, Some(&endpoint)),
            (ENV_CA_FILE, Some(&ca.display().to_string())),
            (ENV_ASSERTION_FILE, Some(&assertion)),
        ]);
        let message = expect_config(door_client::resolve_door());
        assert!(message.contains(ENV_CA_FILE), "{message}");
    }
    assert_never_connected(&listener);
}

#[test]
fn a_missing_assertion_is_refused_before_any_connection() {
    let identity = Identity::new(&["127.0.0.1"]);
    let files = Files::new();
    let ca = identity.write_ca(files.dir.path());
    let (listener, endpoint) = silent_listener();
    let _env = Env::set(&[
        (ENV_ENDPOINT, Some(&endpoint)),
        (ENV_CA_FILE, Some(&ca.display().to_string())),
    ]);

    let message = expect_config(door_client::resolve_door());
    assert!(message.contains(ENV_ASSERTION_FILE), "{message}");
    assert_never_connected(&listener);
}

#[test]
fn a_malformed_https_endpoint_is_refused_before_any_connection() {
    let identity = Identity::new(&["127.0.0.1"]);
    let files = Files::new();
    let ca = identity.write_ca(files.dir.path());
    let assertion = files.assertion();
    for endpoint in [
        "https://127.0.0.1",
        "https://127.0.0.1:0",
        "https://127.0.0.1:notaport",
        "https://:8443",
        "https://user@127.0.0.1:8443",
        "https://127.0.0.1:8443/v1/daemon",
    ] {
        let _env = Env::set(&[
            (ENV_ENDPOINT, Some(endpoint)),
            (ENV_CA_FILE, Some(&ca.display().to_string())),
            (ENV_ASSERTION_FILE, Some(&assertion)),
        ]);
        let message = expect_config(door_client::resolve_door());
        assert!(message.contains(ENV_ENDPOINT), "{endpoint}: {message}");
    }
}

#[test]
fn a_certificate_that_does_not_chain_to_the_ca_fails_the_handshake_with_no_request_byte() {
    let trusted = Identity::new(&["localhost", "127.0.0.1"]);
    let impostor = Identity::new(&["localhost", "127.0.0.1"]);
    let files = Files::new();
    let ca = trusted.write_ca(files.dir.path());
    let served = serve_once(&impostor, ok_reply());
    let endpoint = format!("https://{}", served.addr);
    let assertion = files.assertion();
    let _env = Env::set(&[
        (ENV_ENDPOINT, Some(&endpoint)),
        (ENV_CA_FILE, Some(&ca.display().to_string())),
        (ENV_ASSERTION_FILE, Some(&assertion)),
    ]);

    let config = door_client::resolve_door()
        .ok()
        .expect("configuration is valid");
    let error = door_client::exchange(
        &config,
        "GET",
        "/v1/daemon",
        None,
        Duration::from_millis(500),
    )
    .err()
    .expect("an untrusted certificate is refused");
    match error {
        DoorError::Unresponsive(detail) => assert!(detail.contains("handshake"), "{detail}"),
        _ => panic!("an untrusted certificate is a transport failure (exit 69)"),
    }
    assert!(
        served.finish().is_empty(),
        "no application byte (no assertion) reaches an untrusted server"
    );
}

#[test]
fn a_certificate_for_another_name_is_refused() {
    let identity = Identity::new(&["other.example"]);
    let files = Files::new();
    let ca = identity.write_ca(files.dir.path());
    let served = serve_once(&identity, ok_reply());
    let endpoint = format!("https://{}", served.addr);
    let assertion = files.assertion();
    let _env = Env::set(&[
        (ENV_ENDPOINT, Some(&endpoint)),
        (ENV_CA_FILE, Some(&ca.display().to_string())),
        (ENV_ASSERTION_FILE, Some(&assertion)),
    ]);

    let config = door_client::resolve_door()
        .ok()
        .expect("configuration is valid");
    assert!(
        door_client::exchange(
            &config,
            "GET",
            "/v1/daemon",
            None,
            Duration::from_millis(500)
        )
        .is_err(),
        "the certificate must name the host as the operator wrote it"
    );
    assert!(served.finish().is_empty());
}

#[test]
fn a_refused_connection_is_an_unreachable_remote_door_never_the_local_home_branch() {
    let identity = Identity::new(&["127.0.0.1"]);
    let files = Files::new();
    let ca = identity.write_ca(files.dir.path());
    let dead = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap()
    };
    let endpoint = format!("https://{dead}");
    let assertion = files.assertion();
    let _env = Env::set(&[
        (ENV_ENDPOINT, Some(&endpoint)),
        (ENV_CA_FILE, Some(&ca.display().to_string())),
        (ENV_ASSERTION_FILE, Some(&assertion)),
    ]);

    let config = door_client::resolve_door()
        .ok()
        .expect("configuration is valid");
    let error = door_client::exchange(
        &config,
        "GET",
        "/v1/daemon",
        None,
        Duration::from_millis(500),
    )
    .err()
    .expect("nothing listens");
    match error {
        DoorError::Unresponsive(detail) => {
            assert!(detail.contains("remote door unreachable"), "{detail}")
        }
        DoorError::ConnectRefused => {
            panic!("ConnectRefused would send the CLI to the local home-lock probe")
        }
        _ => panic!("a refused remote connect is a transport failure (exit 69)"),
    }
}

/// A name that resolves to several addresses is tried in order: the first being unreachable does
/// not fail the door when a later one answers (the TLS name is still the host as written).
#[test]
fn the_first_unreachable_address_falls_through_to_the_next_within_one_budget() {
    let dead = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap()
    };
    let live = TcpListener::bind("127.0.0.1:0").unwrap();
    let live_addr = live.local_addr().unwrap();
    let stream = door_client::connect_any(
        &[dead, live_addr],
        Duration::from_millis(500),
        Duration::from_secs(2),
    )
    .expect("the second address answers");
    assert_eq!(stream.peer_addr().unwrap(), live_addr);
    assert!(
        door_client::connect_any(&[dead], Duration::from_millis(500), Duration::from_secs(2))
            .is_err()
    );
    assert!(
        door_client::connect_any(&[], Duration::from_millis(500), Duration::from_secs(2)).is_err()
    );
}
