#![cfg(feature = "online-adapters")]

//! Story 23-5 (D-23-5-25 A, AC3) — the operator's outbound A2A client: a configured peer's card
//! is verified against the pinned key before ANY `SendMessage`. The transport is a recording
//! mock (and, for the policy and no-redirect cases, the real `PolicedIo`); the loopback tests
//! use the real `TimedHttp` against a thread-served fixture on `127.0.0.1`.

use maos_a2a_http::CardSigner;
use maos_bin::a2a_outbound::{outbound_port, A2aOutbound, OutboundConfigError, OutboundPeer};
use maos_bin::operator_door::{A2aCardRow, A2aCardVerdict, A2aOutboundPort, A2aVerdictSink};
use maos_control::OperatorOutcome;
use maos_domain::outbound::fixture::policed;
use maos_domain::outbound::{OutboundPolicy, PolicedIo, PolicedPort, ResolveFailed, ResolveHost};
use maos_domain::outbound_declaration::Declarations;
use maos_domain::ports::io_subsystem::{HttpExchange, IoError, IoSubsystemPort};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CARD_URL: &str = "https://peer.example/.well-known/agent-card.json";
const INTERFACE: &str = "https://peer.example/a2a/mira";

type Post = (String, Vec<u8>, Vec<(String, String)>);

struct Mock {
    card: Mutex<Result<Vec<u8>, IoError>>,
    reply: Mutex<Result<HttpExchange, IoError>>,
    gets: Mutex<Vec<String>>,
    posts: Mutex<Vec<Post>>,
}

impl Mock {
    fn new(card: Result<Vec<u8>, IoError>, reply: Result<HttpExchange, IoError>) -> Arc<Self> {
        Arc::new(Self {
            card: Mutex::new(card),
            reply: Mutex::new(reply),
            gets: Mutex::default(),
            posts: Mutex::default(),
        })
    }

    fn posts(&self) -> usize {
        self.posts.lock().unwrap().len()
    }
}

struct Io(Arc<Mock>);

impl IoSubsystemPort for Io {
    fn http_get(&self, url: &str) -> Result<Vec<u8>, IoError> {
        self.0.gets.lock().unwrap().push(url.to_owned());
        self.0.card.lock().unwrap().clone()
    }

    fn http_post(&self, _: &str, _: &[u8], _: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
        panic!("the client must use http_post_exchange");
    }

    fn http_post_exchange(
        &self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
        _response_header: &str,
    ) -> Result<HttpExchange, IoError> {
        self.0.posts.lock().unwrap().push((
            url.to_owned(),
            body.to_vec(),
            headers
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        ));
        self.0.reply.lock().unwrap().clone()
    }

    fn never_follows_redirects(&self) -> bool {
        true
    }
}

struct Fixed;

impl ResolveHost for Fixed {
    fn resolve(&self, _: &str, _: u16) -> Result<Vec<IpAddr>, ResolveFailed> {
        Ok(vec!["93.184.216.35".parse().unwrap()])
    }
}

fn signer() -> CardSigner {
    CardSigner::from_pkcs8(&CardSigner::generate_pkcs8().unwrap()).unwrap()
}

fn card(interface: &str) -> Value {
    json!({
        "name": "mira",
        "description": "fixture",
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
    })
}

fn bytes(v: &Value) -> Vec<u8> {
    serde_json::to_vec(v).unwrap()
}

fn task(state: &str, text: Option<&str>) -> Value {
    let mut task = json!({ "id": "t-1", "contextId": "c-1", "status": { "state": state } });
    if let Some(text) = text {
        task["artifacts"] = json!([{ "artifactId": "a", "parts": [{ "text": text }] }]);
    }
    task
}

/// `SendMessage` answers a `SendMessageResponse`: the task under `task`.
fn send_reply(task: Value) -> Result<HttpExchange, IoError> {
    rpc(json!({ "jsonrpc": "2.0", "id": 1, "result": { "task": task } }))
}

/// `GetTask` answers the bare task (A2A v1.0 `GetTask` returns `Task`).
fn task_answer(task: Value) -> Result<HttpExchange, IoError> {
    rpc(json!({ "jsonrpc": "2.0", "id": 1, "result": task }))
}

fn rpc(v: Value) -> Result<HttpExchange, IoError> {
    Ok(HttpExchange {
        status: 200,
        body: bytes(&v),
        header: None,
    })
}

struct Rig {
    outbound: A2aOutbound,
    verdicts: Arc<Mutex<Vec<A2aCardVerdict>>>,
    _floors: tempfile::TempDir,
}

fn rig(io: PolicedPort, pinned: &CardSigner, card_url: &str, bearer: Option<&str>) -> Rig {
    let verdicts = Arc::new(Mutex::new(Vec::new()));
    let sink_log = Arc::clone(&verdicts);
    let sink: A2aVerdictSink = Arc::new(move |row: &A2aCardRow| {
        if let A2aCardRow::Verdict(verdict) = row {
            sink_log.lock().unwrap().push(verdict.clone());
        }
        true
    });
    let peer = OutboundPeer::new(
        "partner",
        card_url,
        &pinned.public_jwk(),
        bearer.map(str::to_owned),
    )
    .unwrap();
    let floors = tempfile::tempdir().unwrap();
    Rig {
        outbound: A2aOutbound::new(vec![peer], io, sink, floors.path().to_owned()).unwrap(),
        verdicts,
        _floors: floors,
    }
}

fn conflict_code(outcome: &OperatorOutcome) -> &str {
    match outcome {
        OperatorOutcome::Conflict { code, .. } => code,
        other => panic!("expected a Conflict, got {other:?}"),
    }
}

#[test]
fn a_verified_card_leads_to_exactly_one_send_message() {
    let s = signer();
    let mock = Mock::new(
        Ok(bytes(&s.sign_card(card(INTERFACE)).unwrap())),
        send_reply(task("TASK_STATE_SUBMITTED", None)),
    );
    let rig = rig(
        policed(Io(Arc::clone(&mock))),
        &s,
        CARD_URL,
        Some("sekret-bearer"),
    );

    let OperatorOutcome::Completed(report) = rig.outbound.send("partner", "hello there") else {
        panic!("send must complete");
    };
    assert_eq!(report["task_id"], "t-1");
    assert_eq!(report["state"], "TASK_STATE_SUBMITTED");
    assert_eq!(report["kid"], s.kid());

    assert_eq!(*mock.gets.lock().unwrap(), vec![CARD_URL.to_owned()]);
    let posts = mock.posts.lock().unwrap();
    assert_eq!(posts.len(), 1, "exactly one SendMessage");
    let (url, body, headers) = &posts[0];
    assert_eq!(url, INTERFACE);
    let body: Value = serde_json::from_slice(body).unwrap();
    assert_eq!(body["method"], "SendMessage");
    assert_eq!(body["params"]["configuration"]["returnImmediately"], true);
    assert_eq!(body["params"]["message"]["parts"][0]["text"], "hello there");
    assert_eq!(body["params"]["message"]["role"], "ROLE_USER");
    let header = |name: &str| {
        headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(header("A2A-Version"), Some("1.0"));
    assert_eq!(header("Authorization"), Some("Bearer sekret-bearer"));

    let verdicts = rig.verdicts.lock().unwrap();
    assert_eq!(verdicts.len(), 1, "one verdict per fetch");
    assert_eq!(
        (verdicts[0].verdict, verdicts[0].kid.as_deref()),
        ("verified", Some(s.kid()))
    );
    // The credential is never part of an outcome or a verdict.
    assert!(!format!("{report:?}{verdicts:?}").contains("sekret-bearer"));
}

/// Every refused card: typed, one verdict row, and NO request reached the peer's interface.
#[test]
fn a_refused_card_sends_nothing() {
    let pinned = signer();
    let other = signer();
    let good = pinned.sign_card(card(INTERFACE)).unwrap();

    let mut tampered = good.clone();
    tampered["description"] = json!("changed after signing");

    let header_swap = |protected: Value| {
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        use base64::Engine as _;
        let mut c = good.clone();
        c["signatures"][0]["protected"] =
            json!(URL_SAFE_NO_PAD.encode(serde_json::to_vec(&protected).unwrap()));
        c
    };
    let kid = pinned.kid();
    let jku =
        header_swap(json!({ "alg": "ES256", "kid": kid, "jku": "http://169.254.169.254/jwks" }));
    let es384 = header_swap(json!({ "alg": "ES384", "kid": kid }));
    let alg_none = header_swap(json!({ "alg": "none", "kid": kid }));
    let unsigned = card(INTERFACE);
    let foreign_origin = pinned
        .sign_card(card("https://evil.example/a2a/mira"))
        .unwrap();
    let no_interface = pinned
        .sign_card(json!({ "name": "mira", "supportedInterfaces": [] }))
        .unwrap();

    let cases: Vec<(&str, Value, &str)> = vec![
        (
            "other key",
            other.sign_card(card(INTERFACE)).unwrap(),
            "a2a_card_key_unknown",
        ),
        ("tampered payload", tampered, "a2a_card_signature_invalid"),
        ("jku", jku, "a2a_card_header_untrusted"),
        ("alg ES384", es384, "a2a_card_algorithm_refused"),
        ("alg none", alg_none, "a2a_card_algorithm_refused"),
        ("unsigned", unsigned, "a2a_card_unsigned"),
        (
            "interface on another origin",
            foreign_origin,
            "a2a_card_origin_mismatch",
        ),
        (
            "no JSON-RPC interface",
            no_interface,
            "a2a_card_interface_missing",
        ),
    ];
    for (name, served, code) in cases {
        let mock = Mock::new(
            Ok(bytes(&served)),
            send_reply(task("TASK_STATE_SUBMITTED", None)),
        );
        let rig = rig(policed(Io(Arc::clone(&mock))), &pinned, CARD_URL, None);
        let outcome = rig.outbound.send("partner", "hi");
        assert_eq!(conflict_code(&outcome), code, "{name}");
        assert_eq!(
            mock.posts(),
            0,
            "{name}: no SendMessage may follow a refused card"
        );
        // `jku` was never fetched: the card URL is the only GET.
        assert_eq!(
            *mock.gets.lock().unwrap(),
            vec![CARD_URL.to_owned()],
            "{name}"
        );
        let verdicts = rig.verdicts.lock().unwrap();
        assert_eq!(verdicts.len(), 1, "{name}: one verdict per fetch");
        assert_eq!(format!("a2a_{}", verdicts[0].verdict), code, "{name}");
    }
}

#[test]
fn garbage_and_oversize_cards_are_refused() {
    let s = signer();
    for served in [b"not json".to_vec(), vec![b' '; 70 * 1024]] {
        let mock = Mock::new(Ok(served), send_reply(task("TASK_STATE_SUBMITTED", None)));
        let rig = rig(policed(Io(Arc::clone(&mock))), &s, CARD_URL, None);
        let outcome = rig.outbound.send("partner", "hi");
        assert!(matches!(
            conflict_code(&outcome),
            "a2a_card_malformed" | "a2a_card_too_large"
        ));
        assert_eq!(mock.posts(), 0);
    }
}

#[test]
fn a_transport_policy_refusal_is_typed_and_nothing_is_sent() {
    let s = signer();
    for code in [
        "outbound_http_refused",
        "outbound_link_local_refused",
        "outbound_private_refused",
    ] {
        let mock = Mock::new(
            Err(IoError::InvalidUrl(code.into())),
            send_reply(task("TASK_STATE_SUBMITTED", None)),
        );
        let rig = rig(policed(Io(Arc::clone(&mock))), &s, CARD_URL, None);
        let outcome = rig.outbound.send("partner", "hi");
        assert_eq!(conflict_code(&outcome), format!("a2a_{code}"));
        assert_eq!(mock.posts(), 0);
        assert_eq!(rig.verdicts.lock().unwrap()[0].verdict, code);
    }
    // A card redirect comes back from the transport as a 3xx status and is a refusal, not a fetch.
    let mock = Mock::new(
        Err(IoError::Transport("status 302".into())),
        send_reply(task("TASK_STATE_SUBMITTED", None)),
    );
    let rig = rig(policed(Io(Arc::clone(&mock))), &s, CARD_URL, None);
    assert_eq!(
        conflict_code(&rig.outbound.send("partner", "hi")),
        "a2a_outbound_redirect_refused"
    );
    assert_eq!(mock.posts(), 0);
}

/// The REAL `PolicedIo` in front of the mock: a refused card URL never reaches the inner port.
#[test]
fn the_policy_vets_the_card_url_before_the_transport_sees_it() {
    let s = signer();
    let signed = bytes(&s.sign_card(card(INTERFACE)).unwrap());
    let policy = || OutboundPolicy::strict().allow_loopback_http();
    for (url, code) in [
        (
            "http://169.254.169.254/card.json",
            "a2a_outbound_http_refused",
        ),
        (
            "https://169.254.169.254/card.json",
            "a2a_outbound_link_local_refused",
        ),
        ("https://10.0.0.5/card.json", "a2a_outbound_private_refused"),
        ("http://peer.example/card.json", "a2a_outbound_http_refused"),
    ] {
        let mock = Mock::new(
            Ok(signed.clone()),
            send_reply(task("TASK_STATE_SUBMITTED", None)),
        );
        let wrapped = PolicedIo::new(Io(Arc::clone(&mock)), Fixed, policy()).unwrap();
        let rig = rig(PolicedPort::new(wrapped), &s, url, None);
        let outcome = rig.outbound.send("partner", "hi");
        assert_eq!(conflict_code(&outcome), code, "{url}");
        assert!(
            mock.gets.lock().unwrap().is_empty(),
            "{url}: refused before the transport"
        );
        assert_eq!(mock.posts(), 0);
    }
}

/// A 302 answer to the SendMessage POST is a refusal (the card verified; the interface moved).
#[test]
fn a_redirect_from_the_interface_is_refused() {
    let s = signer();
    let iface = "http://127.0.0.1:9/a2a/mira";
    let mock = Mock::new(
        Ok(bytes(&s.sign_card(card(iface)).unwrap())),
        Ok(HttpExchange {
            status: 302,
            body: Vec::new(),
            header: None,
        }),
    );
    let wrapped = PolicedIo::new(
        Io(Arc::clone(&mock)),
        Fixed,
        OutboundPolicy::strict().allow_loopback_http(),
    )
    .unwrap();
    let rig = rig(
        PolicedPort::new(wrapped),
        &s,
        "http://127.0.0.1:9/card.json",
        None,
    );
    assert_eq!(
        conflict_code(&rig.outbound.send("partner", "hi")),
        "a2a_outbound_redirect_refused"
    );
    assert_eq!(
        mock.posts(),
        1,
        "the card verified, so the one POST was made, and not followed"
    );
}

#[test]
fn unknown_peers_bad_text_and_peer_errors_are_typed_and_sanitized() {
    let s = signer();
    let mock = Mock::new(
        Ok(bytes(&s.sign_card(card(INTERFACE)).unwrap())),
        rpc(json!({ "jsonrpc": "2.0", "id": 1,
                    "error": { "code": -32001, "message": "CANARY-peer-text /etc/shadow" } })),
    );
    let rig = rig(policed(Io(Arc::clone(&mock))), &s, CARD_URL, None);

    assert!(matches!(
        rig.outbound.send("nobody", "hi"),
        OperatorOutcome::NotFound { .. }
    ));
    assert!(
        mock.gets.lock().unwrap().is_empty(),
        "an unknown peer is never dialed"
    );
    for text in ["", "   ", "bad\u{0}byte"] {
        assert!(
            matches!(
                rig.outbound.send("partner", text),
                OperatorOutcome::Invalid { .. }
            ),
            "{text:?}"
        );
    }
    assert!(matches!(
        rig.outbound.send("partner", &"x".repeat(32 * 1024 + 1)),
        OperatorOutcome::Invalid { .. }
    ));

    let outcome = rig.outbound.send("partner", "hi");
    let OperatorOutcome::Failed { code, detail } = &outcome else {
        panic!("{outcome:?}")
    };
    assert_eq!(code, "a2a_peer_error");
    assert!(detail.contains("-32001"));
    assert!(
        !format!("{outcome:?}").contains("CANARY"),
        "a peer's error text never reaches the outcome"
    );

    // A reply that is not a well-formed task is refused, not guessed at.
    *mock.reply.lock().unwrap() = rpc(
        json!({ "jsonrpc": "2.0", "id": 1, "result": { "task": { "id": "../x",
        "status": { "state": "TASK_STATE_WORKING" } } } }),
    );
    let OperatorOutcome::Failed { code, .. } = rig.outbound.send("partner", "hi") else {
        panic!()
    };
    assert_eq!(code, "a2a_peer_reply_invalid");
}

#[test]
fn poll_verifies_the_card_again_then_reads_a_sanitized_task() {
    let s = signer();
    let mock = Mock::new(
        Ok(bytes(&s.sign_card(card(INTERFACE)).unwrap())),
        task_answer(task(
            "TASK_STATE_COMPLETED",
            Some("done\u{1b}[31m red\r\nline2\u{0}"),
        )),
    );
    let rig = rig(policed(Io(Arc::clone(&mock))), &s, CARD_URL, None);
    let OperatorOutcome::Completed(report) = rig.outbound.poll("partner", "t-1") else {
        panic!()
    };
    assert_eq!(report["state"], "TASK_STATE_COMPLETED");
    assert_eq!(report["text"], "done[31m red\nline2");
    let posts = mock.posts.lock().unwrap();
    let body: Value = serde_json::from_slice(&posts[0].1).unwrap();
    assert_eq!(
        (body["method"].as_str(), body["params"]["id"].as_str()),
        (Some("GetTask"), Some("t-1"))
    );
    assert_eq!(
        rig.verdicts.lock().unwrap().len(),
        1,
        "the poll fetched a card: one more verdict"
    );
    drop(posts);

    // A reply about another task id is not the answer to this poll.
    let OperatorOutcome::Failed { code, .. } = rig.outbound.poll("partner", "t-2") else {
        panic!()
    };
    assert_eq!(code, "a2a_peer_reply_invalid");

    // The shape is exact: a `SendMessageResponse` wrapper is not a `GetTask` answer. (A poll
    // that reads `result.task` fails here, and against the Host's own listener.)
    *mock.reply.lock().unwrap() = send_reply(task("TASK_STATE_COMPLETED", Some("x")));
    let OperatorOutcome::Failed { code, .. } = rig.outbound.poll("partner", "t-1") else {
        panic!()
    };
    assert_eq!(code, "a2a_peer_reply_invalid");
    assert!(matches!(
        rig.outbound.poll("partner", "bad id"),
        OperatorOutcome::Invalid { .. }
    ));
}

#[test]
fn a_send_message_reply_is_exactly_one_of_task_or_message() {
    let s = signer();
    let mock = Mock::new(
        Ok(bytes(&s.sign_card(card(INTERFACE)).unwrap())),
        rpc(json!(null)),
    );
    let rig = rig(policed(Io(Arc::clone(&mock))), &s, CARD_URL, None);
    let message = |role: &str, parts: Value| {
        json!({ "jsonrpc": "2.0", "id": 1,
                "result": { "message": { "messageId": "m-1", "role": role, "parts": parts } } })
    };
    let refused = |reply: Value| {
        *mock.reply.lock().unwrap() = rpc(reply);
        let outcome = rig.outbound.send("partner", "ping");
        let OperatorOutcome::Failed { code, .. } = &outcome else {
            panic!("a malformed reply must not be reported as sent: {outcome:?}")
        };
        assert_eq!(code, "a2a_peer_reply_invalid");
    };

    // A peer that answered outright: the reply is the report, and there is nothing to poll.
    *mock.reply.lock().unwrap() = rpc(message(
        "ROLE_AGENT",
        json!([{ "text": "pong" }, { "text": "second\u{1b}[31m line\r" }]),
    ));
    let outcome = rig.outbound.send("partner", "ping");
    let OperatorOutcome::Completed(report) = &outcome else {
        panic!("{outcome:?}")
    };
    assert_eq!(report["peer"], "partner");
    assert_eq!(report["text"], "pong\nsecond[31m line");
    assert!(report.get("task_id").is_none(), "{report}");

    refused(json!({ "jsonrpc": "2.0", "id": 1, "result": {} }));
    refused(json!({ "jsonrpc": "2.0", "id": 1, "result": {
        "task": task("TASK_STATE_WORKING", None),
        "message": { "role": "ROLE_AGENT", "parts": [{ "text": "both" }] } } }));
    // A message that is not the agent's answer is never reported as one.
    refused(message("ROLE_USER", json!([{ "text": "echo" }])));
    refused(message(
        "ROLE_AGENT",
        json!([{ "file": { "url": "urn:maos:x" } }]),
    ));
    assert_eq!(mock.posts(), 5, "one POST per send, none of them retried");
}

#[test]
fn configuration_is_validated() {
    let jwk = signer().public_jwk();
    let new = |name: &str, url: &str, key: &Value, bearer: Option<&str>| {
        OutboundPeer::new(name, url, key, bearer.map(str::to_owned)).map(|_| ())
    };
    assert_eq!(
        new("a b", CARD_URL, &jwk, None),
        Err(OutboundConfigError::PeerName)
    );
    assert_eq!(
        new("p", "ftp://x/", &jwk, None),
        Err(OutboundConfigError::CardUrl)
    );
    assert_eq!(
        new("p", "https://u:p@x/", &jwk, None),
        Err(OutboundConfigError::CardUrl)
    );
    assert_eq!(
        new("p", CARD_URL, &json!({ "kty": "EC" }), None),
        Err(OutboundConfigError::Key)
    );
    let mut private = jwk.clone();
    private["d"] = json!("AAAA");
    assert_eq!(
        new("p", CARD_URL, &private, None),
        Err(OutboundConfigError::Key)
    );
    assert_eq!(
        new("p", CARD_URL, &jwk, Some("a\nb")),
        Err(OutboundConfigError::Bearer)
    );
    assert_eq!(new("p", CARD_URL, &jwk, None), Ok(()));

    let dup = || OutboundPeer::new("p", CARD_URL, &jwk, None).unwrap();
    let sink: A2aVerdictSink = Arc::new(|_| true);
    let io = policed(Io(Mock::new(
        Err(IoError::Decode(String::new())),
        Err(IoError::Decode(String::new())),
    )));
    assert!(matches!(
        A2aOutbound::new(vec![dup(), dup()], io, sink, std::env::temp_dir()),
        Err(OutboundConfigError::DuplicatePeer)
    ));
}

/// The production port with the fixture's origin declared (plain http to a literal loopback
/// address needs a declaration, or `outbound_allow_private`).
fn loopback_port(port: u16) -> PolicedPort {
    let declarations = Declarations::parse(&format!("a2a=http://127.0.0.1:{port}")).unwrap();
    outbound_port(false, &declarations)
}

// ── loopback: the real TimedHttp under the real policy ───────────────────────────────────────

/// Serve `script` (one canned response per request, in order) on 127.0.0.1; returns the port and
/// the number of requests that reached it once the thread ends.
fn serve(
    script: Vec<Box<dyn FnOnce(&str) -> String + Send>>,
) -> (u16, std::thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        let mut seen = Vec::new();
        let mut script = script.into_iter();
        let mut idle = 0;
        while idle < 40 {
            match listener.accept() {
                Ok((stream, _)) => {
                    idle = 0;
                    stream.set_nonblocking(false).unwrap();
                    let request = read_request(&stream);
                    seen.push(request.lines().next().unwrap_or_default().to_owned());
                    if let Some(respond) = script.next() {
                        let response = respond(&request);
                        let mut stream = stream;
                        let _ = stream.write_all(response.as_bytes());
                    }
                }
                Err(_) => {
                    idle += 1;
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
        }
        seen
    });
    (port, handle)
}

fn read_request(mut stream: &TcpStream) -> String {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut data = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        let n = stream.read(&mut buf).unwrap_or(0);
        data.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&data).into_owned();
        if let Some(split) = text.find("\r\n\r\n") {
            let length = text[..split]
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse::<usize>().unwrap())
                })
                .unwrap_or(0);
            if data.len() >= split + 4 + length {
                return text;
            }
        }
        if n == 0 {
            return text;
        }
    }
}

fn http(status: &str, extra: &str, body: &str) -> String {
    format!("HTTP/1.1 {status}\r\nConnection: close\r\n{extra}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len())
}

#[test]
fn loopback_verified_card_then_send_message_and_get_task() {
    let pkcs8 = CardSigner::generate_pkcs8().unwrap();
    let s = CardSigner::from_pkcs8(&pkcs8).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let iface = format!("http://127.0.0.1:{port}/a2a/mira");
    let card_body = serde_json::to_string(&s.sign_card(card(&iface)).unwrap()).unwrap();
    let mut done =
        json!({ "id": "t-9", "contextId": "c", "status": { "state": "TASK_STATE_COMPLETED" } });
    done["artifacts"] = json!([{ "artifactId": "a", "parts": [{ "text": "the answer" }] }]);
    let mut working = done.clone();
    working["status"]["state"] = json!("TASK_STATE_WORKING");
    working.as_object_mut().unwrap().remove("artifacts");
    // The peer speaks v1.0: `SendMessage` answers the wrapper, `GetTask` the bare task.
    let body = |v: &Value| serde_json::to_string(v).unwrap();
    let send = body(&json!({ "jsonrpc": "2.0", "id": 1, "result": { "task": working } }));
    let get = body(&json!({ "jsonrpc": "2.0", "id": 1, "result": done }));
    let server = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for response in [
            http("200 OK", "", &card_body),
            http("200 OK", "", &send),
            http("200 OK", "", &card_body),
            http("200 OK", "", &get),
        ] {
            let (stream, _) = listener.accept().unwrap();
            let request = read_request(&stream);
            let method = request
                .split_once("\r\n\r\n")
                .and_then(|(_, body)| serde_json::from_str::<Value>(body).ok())
                .and_then(|call| call["method"].as_str().map(str::to_owned));
            seen.push((
                request.lines().next().unwrap_or_default().to_owned(),
                method,
            ));
            let mut stream = stream;
            let _ = stream.write_all(response.as_bytes());
        }
        seen
    });
    let card_url = format!("http://127.0.0.1:{port}/.well-known/agent-card.json");
    let rig = rig(loopback_port(port), &s, &card_url, None);
    let OperatorOutcome::Completed(report) = rig.outbound.send("partner", "ping") else {
        panic!()
    };
    assert_eq!(report["task_id"], "t-9");
    let OperatorOutcome::Completed(report) = rig.outbound.poll("partner", "t-9") else {
        panic!("a poll against a v1.0 peer must read the bare task")
    };
    assert_eq!(report["state"], "TASK_STATE_COMPLETED");
    assert_eq!(report["text"], "the answer");
    assert_eq!(
        server.join().unwrap(),
        vec![
            ("GET /.well-known/agent-card.json HTTP/1.1".to_owned(), None),
            (
                "POST /a2a/mira HTTP/1.1".to_owned(),
                Some("SendMessage".to_owned())
            ),
            ("GET /.well-known/agent-card.json HTTP/1.1".to_owned(), None),
            (
                "POST /a2a/mira HTTP/1.1".to_owned(),
                Some("GetTask".to_owned())
            ),
        ],
        "each operation verifies the card before its one request"
    );
    assert_eq!(rig.verdicts.lock().unwrap().len(), 2);
}

#[test]
fn loopback_a_redirecting_card_url_is_never_followed() {
    let s = signer();
    let (port, server) = serve(vec![Box::new(|_| {
        http(
            "302 Found",
            "Location: http://127.0.0.1:1/elsewhere\r\n",
            "",
        )
    })]);
    let card_url = format!("http://127.0.0.1:{port}/card.json");
    let rig = rig(loopback_port(port), &s, &card_url, None);
    let outcome = rig.outbound.send("partner", "ping");
    assert_eq!(conflict_code(&outcome), "a2a_outbound_redirect_refused");
    let seen = server.join().unwrap();
    assert_eq!(seen.len(), 1, "no request to the Location: {seen:?}");
    assert_eq!(
        rig.verdicts.lock().unwrap()[0].verdict,
        "outbound_redirect_refused"
    );
}

// ── peer replies are strict; ids and text from the peer are bounded ──────────────────────────

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
use std::sync::Condvar;

fn raw_reply(body: &str) -> Result<HttpExchange, IoError> {
    Ok(HttpExchange {
        status: 200,
        body: body.as_bytes().to_vec(),
        header: None,
    })
}

fn signed_rig(reply: Result<HttpExchange, IoError>) -> (Rig, Arc<Mock>) {
    let s = signer();
    let mock = Mock::new(Ok(bytes(&s.sign_card(card(INTERFACE)).unwrap())), reply);
    let rig = rig(policed(Io(Arc::clone(&mock))), &s, CARD_URL, None);
    (rig, mock)
}

fn failed_code(outcome: OperatorOutcome) -> String {
    match outcome {
        OperatorOutcome::Failed { code, .. } => code,
        other => panic!("expected Failed, got {other:?}"),
    }
}

const SUBMITTED_TASK: &str =
    r#"{"task":{"id":"t-1","contextId":"c-1","status":{"state":"TASK_STATE_SUBMITTED"}}}"#;

#[test]
fn a_peer_reply_with_duplicate_members_is_invalid() {
    let (rig, mock) = signed_rig(raw_reply(&format!(
        r#"{{"jsonrpc":"2.0","id":1,"result":{SUBMITTED_TASK},"result":{SUBMITTED_TASK}}}"#
    )));
    assert_eq!(
        failed_code(rig.outbound.send("partner", "hi")),
        "a2a_peer_reply_invalid"
    );
    assert_eq!(
        mock.posts(),
        1,
        "the card verified; only the reply is refused"
    );

    // A duplicate inside the result is refused as well, not resolved last-wins.
    *mock.reply.lock().unwrap() = raw_reply(&format!(
        r#"{{"jsonrpc":"2.0","id":1,"result":{{"task":{{"id":"t-1","id":"t-2","status":{{"state":"TASK_STATE_SUBMITTED"}}}}}}}}"#
    ));
    assert_eq!(
        failed_code(rig.outbound.send("partner", "hi")),
        "a2a_peer_reply_invalid"
    );
}

#[test]
fn a_peer_reply_envelope_is_exactly_jsonrpc_id_and_result_or_error() {
    let result = SUBMITTED_TASK;
    let (rig, mock) = signed_rig(raw_reply(&format!(
        r#"{{"jsonrpc":"2.0","id":1,"result":{result}}}"#
    )));
    assert!(matches!(
        rig.outbound.send("partner", "hi"),
        OperatorOutcome::Completed(_)
    ));
    for body in [
        format!(r#"{{"jsonrpc":"2.0","id":1,"result":{result},"extra":true}}"#),
        format!(r#"{{"jsonrpc":"2.0","id":1,"result":{result},"error":{{"code":-1}}}}"#),
        format!(r#"{{"jsonrpc":"2.0","id":1,"error":{{"code":-1}},"extra":0}}"#),
        format!(r#"{{"jsonrpc":"2.0","id":1,"method":"SendMessage","result":{result}}}"#),
        r#"{"jsonrpc":"2.0","id":1}"#.to_owned(),
        format!(r#"{{"jsonrpc":"2.0","result":{result}}}"#),
        format!(r#"{{"id":1,"result":{result}}}"#),
        format!(r#"[{{"jsonrpc":"2.0","id":1,"result":{result}}}]"#),
    ] {
        *mock.reply.lock().unwrap() = raw_reply(&body);
        assert_eq!(
            failed_code(rig.outbound.send("partner", "hi")),
            "a2a_peer_reply_invalid",
            "{body}"
        );
    }
}

#[test]
fn trailing_data_after_a_peer_reply_is_invalid() {
    let good = format!(r#"{{"jsonrpc":"2.0","id":1,"result":{SUBMITTED_TASK}}}"#);
    let (rig, mock) = signed_rig(raw_reply(&good));
    for tail in [
        "{}",
        " x",
        "\u{0}",
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}",
    ] {
        *mock.reply.lock().unwrap() = raw_reply(&format!("{good}{tail}"));
        assert_eq!(
            failed_code(rig.outbound.send("partner", "hi")),
            "a2a_peer_reply_invalid",
            "{tail:?}"
        );
    }
}

#[test]
fn task_ids_with_colon_and_tilde_are_accepted_from_the_peer() {
    for id in ["urn:task:1", "t~1", "a:b~c.d_e-f"] {
        let (rig, _mock) = signed_rig(send_reply(
            json!({ "id": id, "contextId": "c-1", "status": { "state": "TASK_STATE_WORKING" } }),
        ));
        let OperatorOutcome::Completed(report) = rig.outbound.send("partner", "hi") else {
            panic!("a peer task id {id:?} must be accepted");
        };
        assert_eq!(report["task_id"], id);
        assert_eq!(report["state"], "TASK_STATE_WORKING");
    }
    // An id the peer minted is polled back through the same grammar: exactly one `GetTask`
    // carrying that id reaches the peer, and the answer completes.
    let (rig, mock) = signed_rig(task_answer(task("TASK_STATE_WORKING", None)));
    // Ids outside the grammar still refuse before any fetch.
    for id in ["a/b", "a b", ""] {
        assert!(
            matches!(
                rig.outbound.poll("partner", id),
                OperatorOutcome::Invalid { code, .. } if code == "a2a_task_id_invalid"
            ),
            "{id:?}"
        );
    }
    assert!(mock.gets.lock().unwrap().is_empty());
    assert_eq!(mock.posts(), 0, "a malformed id never reaches the peer");
    for id in ["a:b", "a~b", "urn:task~1"] {
        *mock.reply.lock().unwrap() = task_answer(json!({
            "id": id,
            "contextId": "c-1",
            "status": { "state": "TASK_STATE_WORKING" },
        }));
        let OperatorOutcome::Completed(report) = rig.outbound.poll("partner", id) else {
            panic!("a peer task id {id:?} must be pollable");
        };
        assert_eq!(report["task_id"], id, "{id:?}");
    }
    let polls = mock.posts.lock().unwrap();
    assert_eq!(polls.len(), 3, "one GetTask per poll");
    for ((_, body, _), id) in polls.iter().zip(["a:b", "a~b", "urn:task~1"]) {
        let body: Value = serde_json::from_slice(body).unwrap();
        assert_eq!(body["method"], "GetTask", "{id:?}");
        assert_eq!(body["params"]["id"], id, "{id:?}");
    }
    drop(polls);
    // Ids a peer sends are still bounded: path-like, spaced and oversized ids refuse.
    for id in ["../x", "a b", "a/b", ""] {
        *mock.reply.lock().unwrap() = send_reply(
            json!({ "id": id, "contextId": "c-1", "status": { "state": "TASK_STATE_WORKING" } }),
        );
        assert_eq!(
            failed_code(rig.outbound.send("partner", "hi")),
            "a2a_peer_reply_invalid",
            "{id:?}"
        );
    }
}

#[test]
fn unicode_format_characters_are_stripped_from_peer_text() {
    let format_chars: Vec<char> = ('\u{202A}'..='\u{202E}')
        .chain('\u{2066}'..='\u{2069}')
        .chain(['\u{200E}', '\u{200F}', '\u{061C}'])
        .chain('\u{200B}'..='\u{200D}')
        .chain(['\u{2060}', '\u{FEFF}'])
        // Line and paragraph separators, the Mongolian vowel separator, and the tag block.
        .chain(['\u{2028}', '\u{2029}', '\u{180E}'])
        .chain('\u{E0000}'..='\u{E007F}')
        .collect();
    assert_eq!(format_chars.len(), 5 + 4 + 3 + 3 + 2 + 2 + 1 + 128);
    let (rig, mock) = signed_rig(task_answer(task("TASK_STATE_COMPLETED", Some("x"))));
    let ordinary = "plain é 日本語 Ωmega مرحبا שלום";
    for c in &format_chars {
        *mock.reply.lock().unwrap() = task_answer(task(
            "TASK_STATE_COMPLETED",
            Some(&format!("a{c}b {ordinary}\nsecond\tline")),
        ));
        let OperatorOutcome::Completed(report) = rig.outbound.poll("partner", "t-1") else {
            panic!("poll must complete for U+{:04X}", u32::from(*c));
        };
        assert_eq!(
            report["text"],
            format!("ab {ordinary}\nsecond\tline"),
            "U+{:04X} must be stripped, ordinary text kept",
            u32::from(*c)
        );
    }
    // All at once, interleaved with the C0/C1 controls already dropped.
    let all: String = format_chars
        .iter()
        .flat_map(|c| ['x', *c, '\u{85}'])
        .collect();
    *mock.reply.lock().unwrap() = task_answer(task("TASK_STATE_COMPLETED", Some(&all)));
    let OperatorOutcome::Completed(report) = rig.outbound.poll("partner", "t-1") else {
        panic!()
    };
    assert_eq!(report["text"], "x".repeat(format_chars.len()));
}

fn jcs(v: &Value) -> String {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            let members: Vec<String> = keys
                .into_iter()
                .map(|k| format!("{}:{}", serde_json::to_string(k).unwrap(), jcs(&m[k])))
                .collect();
            format!("{{{}}}", members.join(","))
        }
        Value::Array(a) => format!("[{}]", a.iter().map(jcs).collect::<Vec<_>>().join(",")),
        other => serde_json::to_string(other).unwrap(),
    }
}

/// A card signed by hand (ES256, P-256 + SHA-256, base64url without padding, detached JWS over
/// `b64(protected) "." b64(JCS(card))` — the encoding `CardSigner::sign_card` produces), whose
/// protected header carries `kid` as given. The fixture card is ASCII-only, so a sorted-key,
/// no-whitespace writer is its RFC 8785 form.
fn sign_with_kid(pkcs8: &[u8], card: Value, kid: &str) -> Value {
    let rng = SystemRandom::new();
    let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8, &rng).unwrap();
    let header = format!(r#"{{"alg":"ES256","kid":"{kid}","typ":"JOSE"}}"#);
    let protected = URL_SAFE_NO_PAD.encode(header.as_bytes());
    let input = format!(
        "{protected}.{}",
        URL_SAFE_NO_PAD.encode(jcs(&card).as_bytes())
    );
    let signature = pair.sign(&rng, input.as_bytes()).unwrap();
    let mut card = card;
    card["signatures"] = json!([{
        "protected": protected,
        "signature": URL_SAFE_NO_PAD.encode(signature.as_ref()),
    }]);
    card
}

#[test]
fn a_card_with_a_non_thumbprint_kid_verifies_under_the_pinned_key() {
    let pkcs8 = CardSigner::generate_pkcs8().unwrap();
    let s = CardSigner::from_pkcs8(&pkcs8).unwrap();
    let signed = sign_with_kid(&pkcs8, card(INTERFACE), "rotation-2026-q4");
    assert_ne!(signed["signatures"][0]["protected"], Value::Null);
    let mock = Mock::new(
        Ok(bytes(&signed)),
        send_reply(task("TASK_STATE_SUBMITTED", None)),
    );
    let rig = rig(policed(Io(Arc::clone(&mock))), &s, CARD_URL, None);

    let OperatorOutcome::Completed(report) = rig.outbound.send("partner", "hello") else {
        panic!("a card signed by the pinned key under any `kid` must verify");
    };
    assert_eq!(report["task_id"], "t-1");
    assert!(report["kid"].as_str().is_some_and(|kid| !kid.is_empty()));
    assert_eq!(mock.posts(), 1, "exactly one SendMessage");
    let verdicts = rig.verdicts.lock().unwrap();
    assert_eq!(verdicts.len(), 1);
    assert_eq!(verdicts[0].verdict, "verified");

    // The same hand-built encoding under a key that is NOT pinned is still refused.
    let other = CardSigner::generate_pkcs8().unwrap();
    let forged = sign_with_kid(&other, card(INTERFACE), "rotation-2026-q4");
    drop(verdicts);
    *mock.card.lock().unwrap() = Ok(bytes(&forged));
    assert!(
        conflict_code(&rig.outbound.send("partner", "hello")).starts_with("a2a_card_"),
        "an unpinned signer must not verify"
    );
    assert_eq!(mock.posts(), 1, "the forged card sent nothing");
}

#[test]
fn a_verdict_sink_that_cannot_record_refuses_and_sends_nothing() {
    let s = signer();
    let mock = Mock::new(
        Ok(bytes(&s.sign_card(card(INTERFACE)).unwrap())),
        send_reply(task("TASK_STATE_SUBMITTED", None)),
    );
    let calls = Arc::new(Mutex::new(0usize));
    let seen = Arc::clone(&calls);
    let sink: A2aVerdictSink = Arc::new(move |_: &A2aCardRow| {
        *seen.lock().unwrap() += 1;
        false
    });
    let peer = OutboundPeer::new("partner", CARD_URL, &s.public_jwk(), None).unwrap();
    let floors = tempfile::tempdir().unwrap();
    let outbound = A2aOutbound::new(
        vec![peer],
        policed(Io(Arc::clone(&mock))),
        sink,
        floors.path().to_owned(),
    )
    .unwrap();

    for outcome in [
        outbound.send("partner", "hi"),
        outbound.poll("partner", "t-1"),
    ] {
        let code = conflict_code(&outcome);
        assert!(code.starts_with("a2a_card_"), "{code}");
    }
    assert_eq!(mock.posts(), 0, "an unrecorded verdict sends nothing");
    assert_eq!(
        *calls.lock().unwrap(),
        2,
        "the sink was asked once per fetch"
    );
}

struct Gate {
    entered: Mutex<usize>,
    entered_cv: Condvar,
    open: Mutex<bool>,
    open_cv: Condvar,
}

/// Holds every card fetch until the gate opens.
struct Blocking {
    inner: Io,
    gate: Arc<Gate>,
}

impl IoSubsystemPort for Blocking {
    fn http_get(&self, url: &str) -> Result<Vec<u8>, IoError> {
        *self.gate.entered.lock().unwrap() += 1;
        self.gate.entered_cv.notify_all();
        let open = self.gate.open.lock().unwrap();
        drop(self.gate.open_cv.wait_while(open, |open| !*open).unwrap());
        self.inner.http_get(url)
    }

    fn http_post(&self, a: &str, b: &[u8], c: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
        self.inner.http_post(a, b, c)
    }

    fn http_post_exchange(
        &self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
        response_header: &str,
    ) -> Result<HttpExchange, IoError> {
        self.inner
            .http_post_exchange(url, body, headers, response_header)
    }

    fn never_follows_redirects(&self) -> bool {
        true
    }
}

#[test]
fn every_in_flight_slot_taken_refuses_the_next_operation_as_busy() {
    let s = signer();
    let mock = Mock::new(
        Ok(bytes(&s.sign_card(card(INTERFACE)).unwrap())),
        task_answer(task("TASK_STATE_WORKING", None)),
    );
    let gate = Arc::new(Gate {
        entered: Mutex::new(0),
        entered_cv: Condvar::new(),
        open: Mutex::new(false),
        open_cv: Condvar::new(),
    });
    let io = Blocking {
        inner: Io(Arc::clone(&mock)),
        gate: Arc::clone(&gate),
    };
    let outbound = rig(policed(io), &s, CARD_URL, None).outbound;
    let slots = maos_bin::a2a_outbound::MAX_IN_FLIGHT;

    let (all_in, busy, results) = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..slots)
            .map(|_| scope.spawn(|| outbound.poll("partner", "t-1")))
            .collect();
        let (guard, wait) = gate
            .entered_cv
            .wait_timeout_while(
                gate.entered.lock().unwrap(),
                Duration::from_secs(10),
                |entered| *entered < slots,
            )
            .unwrap();
        let all_in = !wait.timed_out();
        drop(guard);
        // The refused operation never reaches the gate: it fails before any fetch.
        let busy = all_in.then(|| outbound.send("partner", "hi"));
        *gate.open.lock().unwrap() = true;
        gate.open_cv.notify_all();
        let results: Vec<OperatorOutcome> =
            workers.into_iter().map(|w| w.join().unwrap()).collect();
        (all_in, busy, results)
    });

    assert!(all_in, "all {slots} operations must be in flight");
    let busy = busy.unwrap();
    assert_eq!(conflict_code(&busy), "a2a_outbound_busy");
    assert_eq!(
        *gate.entered.lock().unwrap(),
        slots,
        "the refused one fetched nothing"
    );
    assert!(results
        .iter()
        .all(|r| matches!(r, OperatorOutcome::Completed(_))));
    // The slots are released: the next operation runs.
    assert!(matches!(
        outbound.poll("partner", "t-1"),
        OperatorOutcome::Completed(_)
    ));
}
