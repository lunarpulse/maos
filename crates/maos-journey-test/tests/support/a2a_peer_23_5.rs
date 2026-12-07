//! Story 23-5 / AC5 — the A2A v1.0 fixture peer for `interop_session_23`.
//!
//! Two real loopback halves, neither a mock of the Host:
//!
//! - [`TlsClient`]: the inbound peer. A real `rustls` client (optionally presenting a client
//!   certificate) that speaks HTTP/1.1 to the Host's real TLS listener.
//! - [`PeerFixture`]: the outbound target. A real plain-HTTP server on `127.0.0.1` that
//!   serves one ES256-signed Agent Card and answers `SendMessage`, recording every request
//!   in arrival order so a test can prove what the Host sent, and in which order.
//!
//! No wall clock and no sleep: the accept loop blocks, `Drop` wakes it with one connection.

#![allow(dead_code)]

use maos_a2a_http::CardSigner;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Per-socket read/write deadline: a liveness bound on a stuck peer, never an assertion.
const SOCKET_BOUND: Duration = Duration::from_secs(30);

/// Lower-case hex.
pub fn hex_lower(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// A loopback address for the Host's listener: a port below the kernel's ephemeral range, so
/// no outgoing connection of another process can take it between here and the Host's bind.
/// Bound, then released; a port another listener holds is skipped.
pub fn reserve_loopback() -> SocketAddr {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let nth = NEXT.fetch_add(1, Ordering::SeqCst);
    let seed = (std::process::id() as usize)
        .wrapping_mul(613)
        .wrapping_add(nth.wrapping_mul(7_919));
    (0..4_096)
        .find_map(|step| {
            let port = 20_480 + ((seed + step) % 12_288);
            let listener = TcpListener::bind(("127.0.0.1", port as u16)).ok()?;
            listener.local_addr().ok()
        })
        .expect("a loopback port below the ephemeral range")
}

/// One self-signed identity (certificate + key) for `name`.
pub struct Identity {
    pub cert_pem: String,
    pub key_pem: String,
    cert_der: CertificateDer<'static>,
    key_der: Vec<u8>,
}

impl Identity {
    pub fn new(name: &str) -> Self {
        let generated =
            rcgen::generate_simple_self_signed(vec![name.to_owned()]).expect("generate identity");
        Self {
            cert_pem: generated.cert.pem(),
            key_pem: generated.key_pair.serialize_pem(),
            cert_der: generated.cert.der().clone(),
            key_der: generated.key_pair.serialize_der(),
        }
    }

    /// `sha256:<hex>` of the DER certificate: the form `[[host.a2a.peer]]` admits.
    pub fn fingerprint(&self) -> String {
        format!(
            "sha256:{}",
            hex_lower(ring::digest::digest(&ring::digest::SHA256, self.cert_der.as_ref()).as_ref())
        )
    }
}

/// A real TLS client of the Host's A2A listener.
pub struct TlsClient {
    config: Arc<rustls::ClientConfig>,
    addr: SocketAddr,
}

impl TlsClient {
    /// Trust exactly `server`'s certificate; present `client` when given.
    pub fn new(addr: SocketAddr, server: &Identity, client: Option<&Identity>) -> Self {
        let mut roots = rustls::RootCertStore::empty();
        roots
            .add(server.cert_der.clone())
            .expect("trust the listener");
        let builder = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .expect("TLS versions")
        .with_root_certificates(roots);
        let config = match client {
            Some(identity) => builder
                .with_client_auth_cert(
                    vec![identity.cert_der.clone()],
                    PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(identity.key_der.clone())),
                )
                .expect("client certificate"),
            None => builder.with_no_client_auth(),
        };
        Self {
            config: Arc::new(config),
            addr,
        }
    }

    /// One `Connection: close` request. `Ok((status, body))`, or `Err` when the connection or
    /// the TLS session failed before an HTTP status line arrived (a refused client certificate
    /// surfaces here).
    pub fn request(&self, verb: &str, path: &str, body: &str) -> Result<(u16, String), String> {
        let tcp = TcpStream::connect(self.addr).map_err(|error| format!("connect: {error}"))?;
        tcp.set_read_timeout(Some(SOCKET_BOUND)).ok();
        tcp.set_write_timeout(Some(SOCKET_BOUND)).ok();
        let tls = rustls::ClientConnection::new(
            Arc::clone(&self.config),
            ServerName::try_from("localhost").expect("server name"),
        )
        .map_err(|error| format!("tls: {error}"))?;
        let mut stream = rustls::StreamOwned::new(tls, tcp);
        write!(
            stream,
            "{verb} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\
             A2A-Version: 1.0\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .map_err(|error| format!("write: {error}"))?;
        let mut response = String::new();
        if let Err(error) = stream.read_to_string(&mut response) {
            // A peer that closes without a TLS close_notify is an ordinary end of a
            // `Connection: close` answer once the head arrived.
            if error.kind() != std::io::ErrorKind::UnexpectedEof || response.is_empty() {
                return Err(format!("read: {error}"));
            }
        }
        let status = response
            .strip_prefix("HTTP/1.1 ")
            .and_then(|rest| rest.get(..3))
            .and_then(|code| code.parse::<u16>().ok())
            .ok_or_else(|| format!("no HTTP status line: {response:?}"))?;
        let body = response
            .split_once("\r\n\r\n")
            .map_or_else(String::new, |(_, body)| body.to_owned());
        Ok((status, body))
    }

    /// `request` that must be HTTP 200; the body.
    pub fn ok(&self, verb: &str, path: &str, body: &str) -> String {
        match self.request(verb, path, body) {
            Ok((200, body)) => body,
            other => panic!("{verb} {path}: expected HTTP 200, got {other:?}"),
        }
    }
}

/// One request the fixture peer received.
#[derive(Debug, Clone)]
pub struct Seen {
    pub method: String,
    pub path: String,
    /// Lower-cased names.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
}

/// The path of the card on the fixture peer and the one JSON-RPC interface it advertises.
pub const CARD_PATH: &str = "/.well-known/agent-card.json";
pub const INTERFACE_PATH: &str = "/a2a/fixture";
/// The task the fixture peer answers every `SendMessage` with.
pub const PEER_TASK_ID: &str = "peer-task-1";

/// A thread-served A2A v1.0 peer on `127.0.0.1` (plain HTTP: loopback is the one cleartext
/// exception of the outbound policy, and the card signature, not the transport, is what the
/// Host verifies).
pub struct PeerFixture {
    addr: SocketAddr,
    seen: Arc<Mutex<Vec<Seen>>>,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl PeerFixture {
    /// Serve a card signed by `signer`; answer `SendMessage` as `mode` says.
    pub fn start(signer: &CardSigner, mode: Mode) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("peer fixture bind");
        let addr = listener.local_addr().expect("peer fixture address");
        let interface = format!("http://{addr}{INTERFACE_PATH}");
        let card = signer
            .sign_card(json!({
                "name": "fixture-peer",
                "description": "interop session fixture peer",
                "supportedInterfaces": [{
                    "url": interface,
                    "protocolBinding": "JSONRPC",
                    "protocolVersion": "1.0",
                }],
                "version": "1",
                "capabilities": {},
                "defaultInputModes": ["text/plain"],
                "defaultOutputModes": ["text/plain"],
                "skills": [],
            }))
            .expect("sign the fixture card");
        let card = serde_json::to_vec(&card).expect("card bytes");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let (seen, stop) = (Arc::clone(&seen), Arc::clone(&stop));
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(mut stream) = stream else { continue };
                    stream.set_read_timeout(Some(SOCKET_BOUND)).ok();
                    stream.set_write_timeout(Some(SOCKET_BOUND)).ok();
                    let Some(request) = read_request(&mut stream) else {
                        continue;
                    };
                    let (status, body) = answer(&request, &card, mode);
                    seen.lock().unwrap().push(request);
                    let head = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n\
                         Content-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&body);
                    let _ = stream.flush();
                }
            })
        };
        Self {
            addr,
            seen,
            stop,
            worker: Some(worker),
        }
    }

    pub fn card_url(&self) -> String {
        format!("http://{}{CARD_PATH}", self.addr)
    }

    /// Every request received so far, in arrival order.
    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    /// The JSON-RPC calls received (`POST` to the interface), in arrival order.
    pub fn calls(&self) -> Vec<Seen> {
        self.seen()
            .into_iter()
            .filter(|request| request.method == "POST" && request.path == INTERFACE_PATH)
            .collect()
    }
}

impl Drop for PeerFixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // One connection wakes the blocking accept so the loop sees the flag.
        let _ = TcpStream::connect(self.addr);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// What the fixture peer answers `SendMessage` with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// A `task` (v1.0 `SendMessageResponse` oneof), later readable by `GetTask`.
    Task,
    /// An agent `message`: the peer answered outright, nothing to poll.
    Message,
}

/// The text the peer's completed task and its agent message carry.
pub const PEER_ANSWER: &str = "fixture peer answer";

fn answer(request: &Seen, card: &[u8], mode: Mode) -> (&'static str, Vec<u8>) {
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", CARD_PATH) => ("200 OK", card.to_vec()),
        ("POST", INTERFACE_PATH) => {
            let call = request.json();
            let result = match (call["method"].as_str(), mode) {
                (Some("SendMessage"), Mode::Task) => Some(json!({ "task": {
                    "id": PEER_TASK_ID,
                    "contextId": "peer-context-1",
                    "status": { "state": "TASK_STATE_SUBMITTED" },
                }})),
                (Some("SendMessage"), Mode::Message) => Some(json!({ "message": {
                    "messageId": "peer-message-1",
                    "role": "ROLE_AGENT",
                    "parts": [{ "text": PEER_ANSWER }],
                }})),
                // v1.0 `GetTask` answers the BARE Task.
                (Some("GetTask"), Mode::Task) if call["params"]["id"] == PEER_TASK_ID => {
                    Some(json!({
                        "id": PEER_TASK_ID,
                        "contextId": "peer-context-1",
                        "status": { "state": "TASK_STATE_COMPLETED" },
                        "artifacts": [{
                            "artifactId": "peer-artifact-1",
                            "parts": [{ "text": PEER_ANSWER }],
                        }],
                    }))
                }
                _ => None,
            };
            let reply = match result {
                Some(result) => json!({ "jsonrpc": "2.0", "id": call["id"], "result": result }),
                None => json!({
                    "jsonrpc": "2.0",
                    "id": call["id"],
                    "error": { "code": -32601, "message": "method not found" },
                }),
            };
            ("200 OK", serde_json::to_vec(&reply).expect("reply bytes"))
        }
        _ => ("404 Not Found", b"{}".to_vec()),
    }
}

/// One HTTP/1.1 request: request line, headers, `Content-Length` body.
fn read_request(stream: &mut TcpStream) -> Option<Seen> {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        if let Some(position) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            break position + 4;
        }
        let read = stream.read(&mut chunk).ok().filter(|read| *read > 0)?;
        bytes.extend_from_slice(&chunk[..read]);
    };
    let head = String::from_utf8_lossy(&bytes[..header_end]).into_owned();
    let mut lines = head.lines();
    let mut request_line = lines.next()?.split_whitespace();
    let method = request_line.next()?.to_owned();
    let path = request_line.next()?.to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    let length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = bytes[header_end..].to_vec();
    while body.len() < length {
        let read = stream.read(&mut chunk).ok().filter(|read| *read > 0)?;
        body.extend_from_slice(&chunk[..read]);
    }
    body.truncate(length);
    Some(Seen {
        method,
        path,
        headers,
        body,
    })
}
