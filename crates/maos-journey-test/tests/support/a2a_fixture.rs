//! Story 23-5 — the A2A v1.0 fixture peer of the journey witnesses (`a2a_v1_23_5.rs`).
//!
//! Everything here is loopback and deterministic; nothing reads a clock.
//!
//! * [`Identity`] — a self-signed certificate and key (the Host's TLS identity, or an mTLS
//!   client identity whose fingerprint the Host file admits).
//! * [`Conn`] — a blocking TLS client with keep-alive framing, optional client certificate
//!   and a read bound (a socket timeout, not a sleep).
//! * [`Issuer`] — an ES256 token issuer: a static JWKS file for `[host.a2a.jwks]` and signed
//!   bearers with any claims the case needs.
//! * [`PeerFixture`] — the remote agent the Host calls OUT to (AC3): a plain loopback HTTP
//!   server that serves signed (or deliberately broken) Agent Cards, answers `SendMessage` /
//!   `GetTask`, captures every request it receives, and can hold a card response behind a gate.
#![allow(dead_code)]

use maos_a2a_http::CardSigner;
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// The bound on any one socket read or gate wait: a ceiling that turns a hang into a failure.
const BOUND: Duration = Duration::from_secs(60);

// ------------------------------------------------------------------ base64url

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub fn b64url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for shift in [18, 12, 6, 0].iter().take(chunk.len() + 1) {
            out.push(ALPHABET[((n >> shift) & 63) as usize] as char);
        }
    }
    out
}

pub fn b64url_decode(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for byte in text.bytes() {
        let value = ALPHABET
            .iter()
            .position(|c| *c == byte)
            .unwrap_or_else(|| panic!("not base64url: {text:?}")) as u32;
        acc = (acc << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

// ------------------------------------------------------------------- identity

/// A self-signed certificate and its key.
pub struct Identity {
    pub cert_der: Vec<u8>,
    pub key_der: Vec<u8>,
    pub cert_pem: String,
    pub key_pem: String,
}

impl Identity {
    /// A fresh identity whose certificate names `names`.
    pub fn new(names: &[&str]) -> Self {
        let made = rcgen::generate_simple_self_signed(
            names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>(),
        )
        .expect("a self-signed certificate");
        Self {
            cert_der: made.cert.der().to_vec(),
            key_der: made.key_pair.serialize_der(),
            cert_pem: made.cert.pem(),
            key_pem: made.key_pair.serialize_pem(),
        }
    }

    /// `sha256:<64 hex>`: how `[[host.a2a.peer]].cert_fingerprint` names this certificate.
    pub fn fingerprint(&self) -> String {
        format!(
            "sha256:{}",
            maos_a2a_http::cert_fingerprint_hex(&self.cert_der)
        )
    }
}

// --------------------------------------------------------------------- client

/// One parsed HTTP response.
#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|e| panic!("not JSON ({e}): {}", self.text()))
    }

    /// Every header line and the body as one string, for leak scans.
    pub fn everything(&self) -> String {
        let head: String = self
            .headers
            .iter()
            .map(|(k, v)| format!("{k}: {v}\n"))
            .collect();
        format!("{head}{}", self.text())
    }
}

/// A blocking TLS 1.3 connection to the Host's A2A listener.
pub struct Conn {
    tls: StreamOwned<ClientConnection, TcpStream>,
    pending: Vec<u8>,
}

fn client_config(server: &Identity, client: Option<&Identity>) -> Arc<ClientConfig> {
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from(server.cert_der.clone()))
        .expect("the fixture CA is a certificate");
    let builder =
        ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .expect("TLS 1.3")
            .with_root_certificates(roots);
    Arc::new(match client {
        Some(id) => builder
            .with_client_auth_cert(
                vec![CertificateDer::from(id.cert_der.clone())],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(id.key_der.clone())),
            )
            .expect("a client certificate"),
        None => builder.with_no_client_auth(),
    })
}

impl Conn {
    /// Connect (the handshake happens on the first exchange), trusting `server`, presenting
    /// `client` when given.
    pub fn open(addr: SocketAddr, server: &Identity, client: Option<&Identity>) -> Self {
        let tcp = TcpStream::connect(addr).expect("connect to the A2A listener");
        tcp.set_read_timeout(Some(BOUND)).unwrap();
        tcp.set_write_timeout(Some(BOUND)).unwrap();
        let tls = ClientConnection::new(
            client_config(server, client),
            ServerName::try_from("localhost").unwrap(),
        )
        .unwrap();
        Self {
            tls: StreamOwned::new(tls, tcp),
            pending: Vec::new(),
        }
    }

    /// Write `raw` and read exactly one response (keep-alive framing by `Content-Length`).
    pub fn exchange(&mut self, raw: &[u8]) -> std::io::Result<Response> {
        self.tls.write_all(raw)?;
        self.tls.flush()?;
        self.read_response()
    }

    /// Write only (a held request: the caller reads or drops later).
    pub fn send_only(&mut self, raw: &[u8]) -> std::io::Result<()> {
        self.tls.write_all(raw)?;
        self.tls.flush()
    }

    pub fn read_response(&mut self) -> std::io::Result<Response> {
        let mut chunk = [0u8; 8192];
        let head_end = loop {
            if let Some(at) = find(&self.pending, b"\r\n\r\n") {
                break at;
            }
            match self.tls.read(&mut chunk) {
                Ok(0) => return Err(std::io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => self.pending.extend_from_slice(&chunk[..n]),
                Err(e) => return Err(e),
            }
        };
        let head = String::from_utf8_lossy(&self.pending[..head_end]).into_owned();
        let mut lines = head.split("\r\n");
        let status: u16 = lines
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .expect("an HTTP status line");
        let headers: Vec<(String, String)> = lines
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
            .collect();
        let length: usize = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, v)| v.parse().ok())
            .unwrap_or(0);
        let body_start = head_end + 4;
        while self.pending.len() < body_start + length {
            match self.tls.read(&mut chunk) {
                Ok(0) => return Err(std::io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => self.pending.extend_from_slice(&chunk[..n]),
                Err(e) => return Err(e),
            }
        }
        let body = self.pending[body_start..body_start + length].to_vec();
        self.pending.drain(..body_start + length);
        Ok(Response {
            status,
            headers,
            body,
        })
    }

    /// Read until the peer closes; `true` when it closed (EOF or a reset) within the bound.
    pub fn closed_by_peer(&mut self) -> bool {
        let mut chunk = [0u8; 1024];
        loop {
            match self.tls.read(&mut chunk) {
                Ok(0) => return true,
                Ok(_) => {}
                Err(e) => {
                    return !matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    )
                }
            }
        }
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Raw HTTP/1.1 request bytes. `Content-Length` is written for every non-empty body and every
/// POST.
pub fn http_request(method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\n");
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if method == "POST" || !body.is_empty() {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    let mut raw = head.into_bytes();
    raw.extend_from_slice(body);
    raw
}

/// `POST /a2a/<alias>` with a JSON body. `version` becomes `A2A-Version`; `bearer` an
/// `Authorization: Bearer` header.
pub fn rpc_post(alias: &str, version: Option<&str>, bearer: Option<&str>, body: &[u8]) -> Vec<u8> {
    let auth = bearer.map(|t| format!("Bearer {t}"));
    let mut headers: Vec<(&str, &str)> = vec![("Content-Type", "application/json")];
    if let Some(v) = version {
        headers.push(("A2A-Version", v));
    }
    if let Some(a) = auth.as_deref() {
        headers.push(("Authorization", a));
    }
    http_request("POST", &format!("/a2a/{alias}"), &headers, body)
}

/// A v1.0 JSON-RPC request object.
pub fn rpc_body(id: Value, method: &str, params: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
        .unwrap()
}

/// `SendMessage` params: one `ROLE_USER` message of `parts` text parts.
pub fn send_params(message_id: &str, texts: &[&str], return_immediately: bool) -> Value {
    json!({
        "message": {
            "messageId": message_id,
            "role": "ROLE_USER",
            "parts": texts.iter().map(|t| json!({ "text": t })).collect::<Vec<_>>(),
        },
        "configuration": { "returnImmediately": return_immediately },
    })
}

// ---------------------------------------------------------------------- issuer

/// An ES256 token issuer with one key.
pub struct Issuer {
    pair: EcdsaKeyPair,
    pub kid: String,
}

impl Issuer {
    pub fn new(kid: &str) -> Self {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
            .expect("an ES256 key");
        Self {
            pair: EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
                .expect("a key pair"),
            kid: kid.to_owned(),
        }
    }

    /// The public JWK, as a static JWKS member.
    pub fn jwk(&self) -> Value {
        let point = self.pair.public_key().as_ref();
        json!({
            "kty": "EC", "crv": "P-256", "alg": "ES256", "use": "sig", "kid": self.kid,
            "x": b64url(&point[1..33]), "y": b64url(&point[33..65]),
        })
    }

    /// The static JWKS document of this issuer.
    pub fn jwks(&self) -> String {
        json!({ "keys": [self.jwk()] }).to_string()
    }

    /// A compact JWT signed by this key under header `kid` (it may differ from the key's own).
    pub fn token(&self, kid: &str, claims: &Value) -> String {
        let header = json!({ "alg": "ES256", "typ": "JWT", "kid": kid });
        let input = format!(
            "{}.{}",
            b64url(header.to_string().as_bytes()),
            b64url(claims.to_string().as_bytes())
        );
        let sig = self
            .pair
            .sign(&SystemRandom::new(), input.as_bytes())
            .expect("signing");
        format!("{input}.{}", b64url(sig.as_ref()))
    }
}

// ---------------------------------------------------------------- peer fixture

/// One request the fixture peer received.
#[derive(Debug, Clone)]
pub struct Captured {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Captured {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// The JSON-RPC method of a POST body.
    pub fn rpc_method(&self) -> Option<String> {
        serde_json::from_str::<Value>(&self.body)
            .ok()
            .and_then(|v| v["method"].as_str().map(str::to_owned))
    }
}

struct Shared {
    log: Mutex<Vec<Captured>>,
    arrived: Condvar,
    held: Mutex<bool>,
    gate: Condvar,
}

/// The remote A2A v1.0 agent the Host sends to. Paths:
///
/// * `/<mode>/.well-known/agent-card.json` — the card, by mode: `ok` (signed by the pinned
///   key), `hold` (as `ok`, after the gate opens), `wrongkey`, `tampered`, `jku`, `es384`,
///   `unsigned`, `redirect` (a 302 to `/redirected/...`).
/// * `POST /a2a/peer` — `SendMessage` answers a `SUBMITTED` task, `GetTask` a `COMPLETED` one.
/// * `/jku/keys.json` — a key set no one may ever fetch.
pub struct PeerFixture {
    pub port: u16,
    pinned: CardSigner,
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl PeerFixture {
    /// Start serving; `held` closes the gate of the `hold` card until [`PeerFixture::release`].
    pub fn start(held: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let pinned_key = CardSigner::generate_pkcs8().unwrap();
        let other_key = CardSigner::generate_pkcs8().unwrap();
        let pinned = CardSigner::from_pkcs8(&pinned_key).unwrap();
        let shared = Arc::new(Shared {
            log: Mutex::new(Vec::new()),
            arrived: Condvar::new(),
            held: Mutex::new(held),
            gate: Condvar::new(),
        });
        let stop = Arc::new(AtomicBool::new(false));
        let (state, halt) = (Arc::clone(&shared), Arc::clone(&stop));
        let thread = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if halt.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let state = Arc::clone(&state);
                let (key, wrong) = (
                    CardSigner::from_pkcs8(&pinned_key).unwrap(),
                    CardSigner::from_pkcs8(&other_key).unwrap(),
                );
                std::thread::spawn(move || serve_one(stream, port, &state, &key, &wrong));
            }
        });
        Self {
            port,
            pinned,
            shared,
            stop,
            thread: Some(thread),
        }
    }

    /// The public JWK the Host pins for this peer (`key = { ... }` of `[[host.a2a.outbound]]`).
    pub fn pinned_jwk(&self) -> Value {
        self.pinned.public_jwk()
    }

    pub fn kid(&self) -> &str {
        self.pinned.kid()
    }

    /// Open the `hold` gate.
    pub fn release(&self) {
        *self.shared.held.lock().unwrap() = false;
        self.shared.gate.notify_all();
    }

    /// Everything received so far, in arrival order.
    pub fn requests(&self) -> Vec<Captured> {
        self.shared.log.lock().unwrap().clone()
    }

    /// Block until at least `n` requests arrived (bounded); `true` when they did.
    pub fn await_requests(&self, n: usize) -> bool {
        let mut log = self.shared.log.lock().unwrap();
        while log.len() < n {
            let (next, timeout) = self.shared.arrived.wait_timeout(log, BOUND).unwrap();
            log = next;
            if timeout.timed_out() && log.len() < n {
                return false;
            }
        }
        true
    }

    /// How many `SendMessage` POSTs the peer has seen.
    pub fn send_messages(&self) -> usize {
        self.requests()
            .iter()
            .filter(|r| r.rpc_method().as_deref() == Some("SendMessage"))
            .count()
    }

    /// The URL of a card served in `mode`.
    pub fn card_url(&self, mode: &str) -> String {
        format!(
            "http://127.0.0.1:{}/{mode}/.well-known/agent-card.json",
            self.port
        )
    }
}

impl Drop for PeerFixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.release();
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn card_of(interface: &str) -> Value {
    json!({
        "name": "fixture-peer",
        "description": "the remote agent of the journey",
        "supportedInterfaces": [{
            "url": interface, "protocolBinding": "JSONRPC", "protocolVersion": "1.0",
        }],
        "version": "1",
        "capabilities": {},
        "defaultInputModes": ["text/plain"],
        "defaultOutputModes": ["text/plain"],
        "skills": [],
    })
}

fn task_json(state: &str, text: Option<&str>) -> Value {
    let mut task =
        json!({ "id": "peer-task-1", "contextId": "peer-ctx-1", "status": { "state": state } });
    if let Some(text) = text {
        task["artifacts"] = json!([{ "artifactId": "a", "parts": [{ "text": text }] }]);
    }
    task
}

/// Re-encode the protected header of a signed card (the signature no longer matches; the
/// header check refuses first).
fn with_header(mut card: Value, header: &Value) -> Value {
    card["signatures"][0]["protected"] = json!(b64url(header.to_string().as_bytes()));
    card
}

fn read_request(stream: &mut TcpStream) -> Option<Captured> {
    stream.set_read_timeout(Some(BOUND)).ok()?;
    let mut data = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(end) = find(&data, b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&data[..end]).into_owned();
            let mut lines = head.split("\r\n");
            let mut first = lines.next()?.split_whitespace();
            let (method, path) = (first.next()?.to_owned(), first.next()?.to_owned());
            let headers: Vec<(String, String)> = lines
                .filter_map(|l| l.split_once(':'))
                .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
                .collect();
            let length: usize = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                .and_then(|(_, v)| v.parse().ok())
                .unwrap_or(0);
            while data.len() < end + 4 + length {
                let n = stream.read(&mut chunk).ok()?;
                if n == 0 {
                    break;
                }
                data.extend_from_slice(&chunk[..n]);
            }
            let body = String::from_utf8_lossy(&data[end + 4..]).into_owned();
            return Some(Captured {
                method,
                path,
                headers,
                body,
            });
        }
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&chunk[..n]);
    }
}

fn reply(stream: &mut TcpStream, status: &str, extra: &str, body: &str) {
    let _ = stream.write_all(
        format!(
            "HTTP/1.1 {status}\r\nConnection: close\r\n{extra}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .as_bytes(),
    );
}

fn serve_one(
    mut stream: TcpStream,
    port: u16,
    shared: &Shared,
    pinned: &CardSigner,
    other: &CardSigner,
) {
    let Some(request) = read_request(&mut stream) else {
        return;
    };
    shared.log.lock().unwrap().push(request.clone());
    shared.arrived.notify_all();
    let interface = format!("http://127.0.0.1:{port}/a2a/peer");
    let path = request.path.as_str();
    if request.method == "GET" {
        let Some(mode) = path
            .strip_suffix("/.well-known/agent-card.json")
            .map(|p| p.trim_start_matches('/'))
        else {
            return reply(&mut stream, "200 OK", "", r#"{"keys":[]}"#);
        };
        let good = pinned.sign_card(card_of(&interface)).unwrap();
        let card = match mode {
            "ok" => good,
            "hold" => {
                let mut held = shared.held.lock().unwrap();
                while *held {
                    let (next, timeout) = shared.gate.wait_timeout(held, BOUND).unwrap();
                    held = next;
                    if timeout.timed_out() {
                        break;
                    }
                }
                drop(held);
                good
            }
            "wrongkey" => other.sign_card(card_of(&interface)).unwrap(),
            "tampered" => {
                let mut card = good;
                card["description"] = json!("changed after signing");
                card
            }
            "jku" => with_header(
                good,
                &json!({
                    "alg": "ES256", "typ": "JOSE", "kid": pinned.kid(),
                    "jku": format!("http://127.0.0.1:{port}/jku/keys.json"),
                }),
            ),
            "es384" => with_header(good, &json!({ "alg": "ES384", "kid": pinned.kid() })),
            "unsigned" => card_of(&interface),
            "redirect" => {
                return reply(
                    &mut stream,
                    "302 Found",
                    &format!(
                    "Location: http://127.0.0.1:{port}/redirected/.well-known/agent-card.json\r\n"
                ),
                    "",
                )
            }
            _ => return reply(&mut stream, "404 Not Found", "", "{}"),
        };
        return reply(&mut stream, "200 OK", "", &card.to_string());
    }
    if request.method == "POST" && path == "/a2a/peer" {
        let call: Value = serde_json::from_str(&request.body).unwrap_or(Value::Null);
        let result = match call["method"].as_str() {
            Some("SendMessage") => json!({ "task": task_json("TASK_STATE_SUBMITTED", None) }),
            Some("GetTask") => task_json("TASK_STATE_COMPLETED", Some("the peer says hello")),
            _ => Value::Null,
        };
        let body = json!({ "jsonrpc": "2.0", "id": call["id"], "result": result });
        return reply(&mut stream, "200 OK", "", &body.to_string());
    }
    reply(&mut stream, "404 Not Found", "", "{}");
}
