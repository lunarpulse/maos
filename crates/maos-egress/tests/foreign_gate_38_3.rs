#![cfg(all(unix, feature = "daemon"))]

//! Story 38.3 — a foreign run's proxy sends nothing its gate has not decided, binds the decision to the exact bytes,
//! keeps each credential to its own authority and records no destination. Upstreams are loopback stubs that keep
//! every byte they were sent.

mod support;

use std::fs;
use std::io::{self, Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Duration;

use maos_domain::host_grant::EgressDestination;
use maos_domain::outbound::VettedAddrs;
use maos_domain::outbound_declaration::Scheme;
use maos_egress::{
    Allowlist, Arrival, Attempt, BearerTable, BeginOutcome, Credential, ForeignConfig,
    ForeignProfile, FrameRoute, GateRefusal, JournalError, Limits, Operation, OperationGate,
    Permit, ProxyGuard, StreamEnd, UsageSink,
};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// A loopback upstream: one entry per connection, holding what arrived on it.
struct Stub {
    destination: EgressDestination,
    seen: Arc<Mutex<Vec<String>>>,
}

impl Stub {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let record = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let at = {
                    let mut seen = record.lock();
                    seen.push(String::new());
                    seen.len() - 1
                };
                let mut request = Vec::new();
                let mut buffer = [0u8; 4096];
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                while let Ok(count) = stream.read(&mut buffer) {
                    if count == 0 {
                        break;
                    }
                    request.extend_from_slice(&buffer[..count]);
                    let text = String::from_utf8_lossy(&request).into_owned();
                    record.lock()[at] = text.clone();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let length = head
                            .lines()
                            .find_map(|line| line.strip_prefix("Content-Length: "))
                            .and_then(|value| value.parse::<usize>().ok())
                            .unwrap_or(0);
                        if body.len() >= length {
                            let _ = stream.write_all(
                                b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                            );
                            break;
                        }
                    }
                }
            }
        });
        Self {
            destination: format!("127.0.0.1:{port}").try_into().unwrap(),
            seen,
        }
    }

    fn requests(&self) -> Vec<String> {
        self.seen.lock().clone()
    }
}

/// What a test gate was told, and what it answers.
#[derive(Default)]
struct Told {
    decided: Vec<(String, u64)>,
    dispatched: Vec<u64>,
    ended: Vec<(u64, StreamEnd)>,
    /// Why each request that was authorized and not sent was not.
    unsent: Vec<Option<&'static str>>,
    refused: Vec<(Option<u64>, &'static str, u16)>,
}

#[derive(Default)]
struct Gate {
    told: Mutex<Told>,
    /// Refuse every decision with this code.
    deny: Option<&'static str>,
    /// Let the decision pass and refuse the last authorization, before the destination is contacted.
    halt_before_connect: Option<&'static str>,
    /// Refuse once connected, before the first byte.
    halt_before_send: Option<&'static str>,
    /// Called once the departure is recorded: what a stop does before the destination is contacted.
    departed: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// The threads that asked whose a request is.
    askers: Mutex<Vec<std::thread::ThreadId>>,
    /// Called once connected: what a stop does meanwhile.
    connected: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// The turn the run is in.
    turn: AtomicU64,
    /// The turn each judged request arrived in.
    arrivals: Mutex<Vec<u64>>,
    witness: bool,
}

impl OperationGate for Gate {
    fn run_id(&self) -> &str {
        "run-1"
    }

    fn arrival(&self) -> Arrival {
        self.askers.lock().push(std::thread::current().id());
        Arrival {
            turn: self.turn.load(Ordering::SeqCst),
            attempt: None,
            unowned: false,
        }
    }

    fn decide(&self, operation: &Operation<'_>, arrival: Arrival) -> Result<Permit, GateRefusal> {
        self.arrivals.lock().push(arrival.turn);
        let mut told = self.told.lock();
        let seq = told.decided.len() as u64 + 1;
        if let Some(code) = self.deny {
            return Err(GateRefusal {
                code,
                seq: Some(seq),
            });
        }
        told.decided.push((operation.method.to_owned(), seq));
        Ok(Permit::issue(
            "run-1",
            seq,
            [u8::try_from(seq).unwrap(); 16],
            operation,
        ))
    }

    fn still(&self, _: &Permit) -> Result<(), &'static str> {
        if let Some(connected) = self.connected.lock().take() {
            connected();
        }
        self.halt_before_send.map_or(Ok(()), Err)
    }

    fn dispatch(&self, permit: &Permit) -> Result<(), &'static str> {
        match self.halt_before_connect {
            Some(code) => Err(code),
            None => {
                self.told.lock().dispatched.push(permit.seq());
                if let Some(departed) = self.departed.lock().take() {
                    departed();
                }
                Ok(())
            }
        }
    }

    fn ended(
        &self,
        permit: &Permit,
        end: StreamEnd,
        reason: Option<&'static str>,
    ) -> io::Result<()> {
        if end == StreamEnd::NotSent {
            self.told.lock().unsent.push(reason);
        }
        self.told.lock().ended.push((permit.seq(), end));
        Ok(())
    }

    fn refused(
        &self,
        seq: Option<u64>,
        arrival: Arrival,
        reason: &'static str,
        status: u16,
    ) -> io::Result<()> {
        self.arrivals.lock().push(arrival.turn);
        self.told.lock().refused.push((seq, reason, status));
        Ok(())
    }

    fn names_operation_to(&self, _: &EgressDestination) -> bool {
        self.witness
    }
}

struct Refusing(&'static str);

impl UsageSink for Refusing {
    fn begin(&self, _: &Attempt<'_>) -> Result<BeginOutcome, JournalError> {
        Ok(BeginOutcome::Refused(self.0))
    }
}

struct Run {
    _directory: tempfile::TempDir,
    proxy: ProxyGuard,
    bearer: String,
}

impl Run {
    fn new(
        gate: &Arc<Gate>,
        scope: &[&Stub],
        credentials: Vec<(EgressDestination, Credential)>,
        usage: Option<Arc<dyn UsageSink>>,
    ) -> Self {
        Self::framed(gate, scope, credentials, usage, None)
    }

    fn framed(
        gate: &Arc<Gate>,
        scope: &[&Stub],
        credentials: Vec<(EgressDestination, Credential)>,
        usage: Option<Arc<dyn UsageSink>>,
        frames: Option<FrameRoute>,
    ) -> Self {
        let directory = tempfile::tempdir().unwrap();
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let table = Arc::new(BearerTable::default());
        let destinations: Vec<EgressDestination> =
            scope.iter().map(|stub| stub.destination.clone()).collect();
        let bearer = table
            .mint(
                7,
                "agent",
                Arc::new(Allowlist::intersect(&destinations, &destinations)),
                Duration::from_secs(60),
            )
            .unwrap();
        let proxy = ProxyGuard::bind_foreign(
            directory.path(),
            ForeignConfig {
                spirit_pid: 7,
                spirit_id: "agent".into(),
                table,
                usage,
                limits: Limits::default(),
                outbound: support::outbound(),
            },
            {
                let profile =
                    ForeignProfile::new(Arc::clone(gate) as Arc<dyn OperationGate>, credentials);
                match frames {
                    Some(frames) => profile.with_frames(frames),
                    None => profile,
                }
            },
        )
        .unwrap();
        Self {
            _directory: directory,
            proxy,
            bearer,
        }
    }

    fn send(&self, method: &str, stub: &Stub, path: &str, headers: &str, body: &str) -> String {
        let mut socket = UnixStream::connect(self.proxy.socket_path()).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        write!(
            socket,
            "{method} /{}{path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n{headers}\r\n{body}",
            stub.destination,
            self.bearer,
            body.len()
        )
        .unwrap();
        let mut reply = String::new();
        let _ = socket.read_to_string(&mut reply);
        reply
    }

    /// An agent's three kinds of request: a free read, a provider call and a token count.
    fn three(&self, stub: &Stub) -> [String; 3] {
        [
            self.send("GET", stub, "/tool/list", "", ""),
            self.send(
                "POST",
                stub,
                "/v1/chat/completions",
                "",
                "{\"max_tokens\":1}",
            ),
            self.send("POST", stub, "/v1/messages/count_tokens", "", "{}"),
        ]
    }

    fn stop(mut self) {
        self.proxy.stop_and_join().unwrap();
    }
}

#[test]
fn each_request_is_decided_then_sent_once_with_its_own_authoritys_credential_only() {
    let (provider, tool) = (Stub::new(), Stub::new());
    let gate = Arc::new(Gate {
        witness: true,
        ..Gate::default()
    });
    let run = Run::new(
        &gate,
        &[&provider, &tool],
        vec![(
            provider.destination.clone(),
            Credential::Bearer("synthetic-provider-key".to_owned()),
        )],
        None,
    );
    for reply in run.three(&provider) {
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    }
    assert!(run
        .send("GET", &tool, "/read", "X-Maos-Operation-Id: forged\r\n", "")
        .starts_with("HTTP/1.1 200"));
    run.stop();

    let sent = provider.requests();
    assert_eq!(sent.len(), 3, "each request arrived once");
    for request in &sent {
        assert!(
            request.contains("Authorization: Bearer synthetic-provider-key\r\n"),
            "{request}"
        );
    }
    let to_tool = tool.requests();
    assert_eq!(to_tool.len(), 1);
    assert!(!to_tool[0].contains("Authorization"), "{}", to_tool[0]);
    assert!(!to_tool[0].contains("forged"), "{}", to_tool[0]);
    // The witness is told the Host's operation id.
    assert!(
        to_tool[0].contains("X-Maos-Operation-Id: 04040404-0404-0404-0404-040404040404\r\n"),
        "{}",
        to_tool[0]
    );

    let told = gate.told.lock();
    assert_eq!(told.decided.len(), 4);
    assert_eq!(told.dispatched, [1, 2, 3, 4]);
    assert_eq!(
        told.ended,
        [1, 2, 3, 4].map(|seq| (seq, StreamEnd::Complete))
    );
    assert!(told.refused.is_empty(), "{:?}", told.refused);
}

#[test]
fn a_refused_decision_opens_no_connection_on_any_route() {
    for code in [
        "foreign_halt_active",
        "foreign_approval_required",
        "foreign_log_unavailable",
    ] {
        let stub = Stub::new();
        let gate = Arc::new(Gate {
            deny: Some(code),
            ..Gate::default()
        });
        let run = Run::new(&gate, &[&stub], Vec::new(), None);
        for reply in run.three(&stub) {
            assert!(reply.starts_with("HTTP/1.1 403"), "{reply}");
            assert!(reply.ends_with(code), "{reply}");
        }
        run.stop();
        assert!(stub.requests().is_empty(), "{code}: {:?}", stub.requests());
        let told = gate.told.lock();
        assert_eq!(told.refused.len(), 3);
        assert!(told
            .refused
            .iter()
            .all(|(seq, reason, _)| seq.is_some() && *reason == code));
    }
}

#[test]
fn a_halt_raised_after_the_permit_sends_no_byte() {
    let stub = Stub::new();
    let gate = Arc::new(Gate {
        halt_before_send: Some("foreign_run_not_live"),
        ..Gate::default()
    });
    let run = Run::new(&gate, &[&stub], Vec::new(), None);
    let reply = run.send("POST", &stub, "/v1/chat/completions", "", "{}");
    assert!(
        reply.starts_with("HTTP/1.1 403") && reply.ends_with("foreign_run_not_live"),
        "{reply}"
    );
    run.stop();
    assert!(stub.requests().iter().all(String::is_empty));
    let told = gate.told.lock();
    assert_eq!(told.dispatched, [1]);
    assert_eq!(told.ended, [(1, StreamEnd::NotSent)]);
    assert_eq!(told.unsent, [Some("foreign_run_not_live")]);
    assert!(told.refused.is_empty());
}

#[test]
fn an_authority_outside_the_scope_and_a_meter_refusal_reach_nothing() {
    let (inside, outside) = (Stub::new(), Stub::new());
    let gate = Arc::new(Gate::default());
    let run = Run::new(&gate, &[&inside], Vec::new(), None);
    let reply = run.send("GET", &outside, "/secret-marker", "", "");
    assert!(reply.ends_with("foreign_scope_denied"), "{reply}");
    run.stop();
    assert!(outside.requests().is_empty());
    assert_eq!(
        gate.told.lock().refused,
        [(None, "foreign_scope_denied", 403)]
    );

    // The meter runs after the gate: its refusal carries the decided operation's sequence.
    let gate = Arc::new(Gate::default());
    let run = Run::new(
        &gate,
        &[&inside],
        Vec::new(),
        Some(Arc::new(Refusing("budget_zero"))),
    );
    let reply = run.send("POST", &inside, "/v1/chat/completions", "", "{}");
    assert!(
        reply.starts_with("HTTP/1.1 503") && reply.ends_with("budget_zero"),
        "{reply}"
    );
    run.stop();
    assert!(inside.requests().is_empty());
    let told = gate.told.lock();
    assert_eq!(told.decided.len(), 1);
    assert_eq!(told.refused, [(Some(1), "budget_zero", 503)]);
}

fn addresses() -> VettedAddrs {
    support::outbound()
        .vet(Scheme::Http, "127.0.0.1", 8080)
        .unwrap()
}

#[test]
fn a_permit_admits_one_send_of_exactly_what_was_decided() {
    let destination: EgressDestination = "127.0.0.1:8080".to_owned().try_into().unwrap();
    let other: EgressDestination = "127.0.0.1:8081".to_owned().try_into().unwrap();
    let addresses = addresses();
    let decided = Operation {
        method: "POST",
        destination: &destination,
        scheme: "http",
        addresses: &addresses,
        head: b"POST /v1 HTTP/1.1\r\nX-A: 1\r\n\r\n",
        credentialed: true,
        body: b"{\"n\":1}",
        path_len: 3,
        stopping: &std::sync::atomic::AtomicBool::new(false),
    };
    let permit = || Permit::issue("run-1", 1, [9; 16], &decided);
    let once = permit();
    assert_eq!(once.consume("run-1", &decided), Ok(()));
    assert_eq!(
        once.consume("run-1", &decided),
        Err("foreign_permit_reused")
    );

    let elsewhere = support::outbound()
        .vet(Scheme::Http, "127.0.0.1", 8081)
        .unwrap();
    for (what, changed) in [
        (
            "an equal-length body",
            Operation {
                body: b"{\"n\":2}",
                ..decided
            },
        ),
        (
            "a header",
            Operation {
                head: b"POST /v1 HTTP/1.1\r\nX-A: 2\r\n\r\n",
                ..decided
            },
        ),
        (
            "the method",
            Operation {
                method: "PUT",
                ..decided
            },
        ),
        (
            "the authority",
            Operation {
                destination: &other,
                ..decided
            },
        ),
        (
            "the addresses",
            Operation {
                addresses: &elsewhere,
                ..decided
            },
        ),
        (
            "the credential",
            Operation {
                credentialed: false,
                ..decided
            },
        ),
    ] {
        assert_eq!(
            permit().consume("run-1", &changed),
            Err("foreign_permit_mismatch"),
            "{what}"
        );
    }
    assert_eq!(
        permit().consume("run-2", &decided),
        Err("foreign_permit_mismatch"),
        "another run"
    );
}

/// A request with a wrong token is told it is unauthenticated, not out of scope; a halt seen before the connect
/// opens no connection; and a failure before departure is the refusal of the decided operation.
#[test]
fn a_refusal_names_what_it_was_and_contacts_nothing_it_need_not() {
    let stub = Stub::new();
    let gate = Arc::new(Gate::default());
    let mut run = Run::new(&gate, &[&stub], Vec::new(), None);
    let good = std::mem::replace(&mut run.bearer, "0".repeat(64));
    let reply = run.send("GET", &stub, "/x", "", "");
    assert!(reply.ends_with("foreign_unauthorized"), "{reply}");
    run.bearer = good;
    run.stop();
    assert!(stub.requests().is_empty());

    let gate = Arc::new(Gate {
        halt_before_connect: Some("foreign_halt_active"),
        ..Gate::default()
    });
    let run = Run::new(&gate, &[&stub], Vec::new(), None);
    let reply = run.send("GET", &stub, "/x", "", "");
    assert!(reply.ends_with("foreign_halt_active"), "{reply}");
    run.stop();
    assert!(stub.requests().is_empty(), "{:?}", stub.requests());

    // Nothing listens: authorized, and nothing of it was sent.
    let closed: EgressDestination = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        format!("127.0.0.1:{}", listener.local_addr().unwrap().port())
            .try_into()
            .unwrap()
    };
    let unreachable = Stub {
        destination: closed,
        seen: Arc::default(),
    };
    let gate = Arc::new(Gate::default());
    let run = Run::new(&gate, &[&unreachable], Vec::new(), None);
    let reply = run.send("GET", &unreachable, "/x", "", "");
    assert!(reply.starts_with("HTTP/1.1 502"), "{reply}");
    run.stop();
    let told = gate.told.lock();
    assert_eq!(told.ended, [(1, StreamEnd::NotSent)]);
    assert_eq!(told.unsent, [Some("upstream-transport-failed")]);
    assert!(told.refused.is_empty());
}

/// An Anthropic endpoint reads its key from `x-api-key`.
#[test]
fn each_provider_family_gets_its_key_in_its_own_header() {
    let stub = Stub::new();
    let gate = Arc::new(Gate::default());
    let key = Credential::ApiKey("synthetic-key".into());
    let run = Run::new(&gate, &[&stub], vec![(stub.destination.clone(), key)], None);
    run.send("POST", &stub, "/v1/messages", "", "{}");
    run.stop();
    let sent = stub.requests().remove(0).to_ascii_lowercase();
    assert!(sent.contains("x-api-key: synthetic-key\r\n"), "{sent}");
    assert!(!sent.contains("authorization"), "{sent}");
}

/// A request is of the turn in which its connection was accepted, however late its body ends or it is refused.
#[test]
fn a_request_belongs_to_the_turn_it_arrived_in() {
    let stub = Stub::new();
    let gate = Arc::new(Gate::default());
    let run = Run::new(&gate, &[&stub], Vec::new(), None);
    for (authorization, last) in [(run.bearer.as_str(), "}"), ("wrong", "")] {
        let turn = gate.turn.load(Ordering::SeqCst);
        let mut socket = UnixStream::connect(run.proxy.socket_path()).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        write!(
            socket,
            "POST /{}/x HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {authorization}\r\n",
            stub.destination
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(200));
        // The next turn begins while this request is still arriving.
        gate.turn.fetch_add(1, Ordering::SeqCst);
        write!(socket, "Content-Length: {}\r\n\r\n{last}", last.len()).unwrap();
        let _ = socket.read_to_string(&mut String::new());
        assert_eq!(gate.arrivals.lock().pop(), Some(turn), "{authorization}");
    }
    run.stop();
}

/// The fence of a run latches its proxy: a request that was connected and already allowed leaves no byte behind it.
#[test]
fn a_latched_proxy_sends_no_byte_of_a_request_it_had_connected() {
    let stub = Stub::new();
    let gate = Arc::new(Gate::default());
    let run = Run::new(&gate, &[&stub], Vec::new(), None);
    let latch = run.proxy.latch();
    *gate.connected.lock() = Some(Box::new(move || latch()));
    run.send("POST", &stub, "/v1/chat/completions", "", "{}");
    run.stop();
    assert!(
        stub.requests().iter().all(String::is_empty),
        "{:?}",
        stub.requests()
    );
    assert_eq!(gate.told.lock().ended, [(1, StreamEnd::NotSent)]);
}

/// The answer to one upgrade request on the run's socket, and the connection.
fn upgrade(run: &Run, request_line: &str, headers: &str) -> (String, UnixStream) {
    let mut socket = UnixStream::connect(run.proxy.socket_path()).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(socket, "{request_line}\r\nHost: maos\r\n{headers}\r\n").unwrap();
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") && socket.read(&mut byte).unwrap() == 1 {
        head.push(byte[0]);
    }
    (String::from_utf8(head).unwrap(), socket)
}

#[test]
fn the_frame_stream_goes_to_the_first_holder_of_the_secret_only() {
    const ROUTE: &str = "POST /maos/frames/v1 HTTP/1.1";
    const RIGHT: &str = "Upgrade: maos-frames\r\nX-Maos-Frame-Secret: s3cret\r\n";
    let provider = Stub::new();
    let gate = Arc::new(Gate::default());
    let (route, delivered) = FrameRoute::new("s3cret", "n0nce".into());
    let run = Run::framed(&gate, &[&provider], Vec::new(), None, Some(route));

    for headers in [
        "Upgrade: maos-frames\r\n",
        "Upgrade: maos-frames\r\nX-Maos-Frame-Secret: s3creT\r\n",
        "Upgrade: maos-frames\r\nX-Maos-Frame-Secret: s3cret0\r\n",
        "X-Maos-Frame-Secret: s3cret\r\n",
        "Upgrade: websocket\r\nX-Maos-Frame-Secret: s3cret\r\n",
    ] {
        let (answer, _) = upgrade(&run, ROUTE, headers);
        assert!(answer.starts_with("HTTP/1.1 403"), "{headers}: {answer}");
        assert!(delivered.try_recv().is_err(), "{headers}");
    }
    // Another form of the same path goes to the request parser, which refuses every upgrade.
    let other = format!("POST /{}/maos/frames/v1 HTTP/1.1", provider.destination);
    let (answer, _) = upgrade(&run, &other, RIGHT);
    assert!(answer.starts_with("HTTP/1.1 403"), "{answer}");

    let (answer, mut shim) = upgrade(&run, ROUTE, RIGHT);
    assert_eq!(
        answer,
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: maos-frames\r\nConnection: Upgrade\r\n\
         X-Maos-Frame-Nonce: n0nce\r\n\r\n"
    );
    let mut host = delivered.recv_timeout(Duration::from_secs(5)).unwrap();
    // The stream outlives the request that opened it, both ways.
    std::thread::sleep(Duration::from_millis(100));
    shim.write_all(b"up").unwrap();
    host.write_all(b"down").unwrap();
    let mut up = [0; 2];
    host.read_exact(&mut up).unwrap();
    let mut down = [0; 4];
    shim.read_exact(&mut down).unwrap();
    assert_eq!((&up, &down), (b"up", b"down"));

    let (answer, _) = upgrade(&run, ROUTE, RIGHT);
    assert!(
        answer.starts_with("HTTP/1.1 403"),
        "a second upgrade: {answer}"
    );
    assert!(
        provider.requests().is_empty(),
        "the route opens no upstream connection"
    );
    assert_eq!(
        gate.told
            .lock()
            .refused
            .iter()
            .filter(|(_, reason, _)| *reason == "frame-upgrade-refused")
            .count(),
        6
    );
    run.stop();
}

#[test]
fn a_run_without_a_frame_route_refuses_the_upgrade() {
    let provider = Stub::new();
    let gate = Arc::new(Gate::default());
    let run = Run::new(&gate, &[&provider], Vec::new(), None);
    let (answer, _) = upgrade(
        &run,
        "POST /maos/frames/v1 HTTP/1.1",
        "Upgrade: maos-frames\r\nX-Maos-Frame-Secret: s3cret\r\n",
    );
    assert!(answer.starts_with("HTTP/1.1 403"), "{answer}");
    run.stop();
}

/// A run that is fenced between the record of a departure and the dial contacts nobody (R9.07).
#[test]
fn a_latch_before_the_dial_opens_no_connection() {
    let stub = Stub::new();
    let gate = Arc::new(Gate::default());
    let run = Run::new(&gate, &[&stub], Vec::new(), None);
    let latch = run.proxy.latch();
    *gate.departed.lock() = Some(Box::new(move || latch()));
    run.send("POST", &stub, "/v1/chat/completions", "", "{}");
    run.stop();
    // A connection that was made would be on its way to the stub's thread.
    std::thread::sleep(Duration::from_millis(200));
    assert!(stub.requests().is_empty(), "{:?}", stub.requests());
    let told = gate.told.lock();
    assert_eq!(told.dispatched, [1]);
    assert_eq!(told.ended, [(1, StreamEnd::NotSent)]);
}

/// Whose a request is is asked where the connection is accepted: a worker thread may start only when the run has moved on
/// to another task.
#[test]
fn whose_a_request_is_is_asked_by_the_thread_that_accepts() {
    let stub = Stub::new();
    let gate = Arc::new(Gate::default());
    let run = Run::new(&gate, &[&stub], Vec::new(), None);
    for _ in 0..3 {
        run.send("GET", &stub, "/x", "", "");
    }
    run.stop();
    let askers = gate.askers.lock();
    assert_eq!(askers.len(), 3, "once for each connection");
    assert!(askers.iter().all(|asker| *asker == askers[0]), "{askers:?}");
}
