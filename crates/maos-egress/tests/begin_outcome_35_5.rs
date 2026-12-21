#![cfg(all(unix, feature = "daemon"))]

//! Story 35.5 — the proxy's metering contract: a meter decides BEFORE the upstream connect
//! (`begin`), a refusal is HTTP 503 with its code as the body and opens no upstream connection,
//! the write-ahead step (`dispatch`) runs after the connect and before the first request byte, and
//! an attempt that ends before it finishes `NotSent`. The meter here is a script; the budget rules
//! behind it are witnessed in `maos-bin`'s `egress_budget_35_5`.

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
    net::TcpListener,
    os::unix::{fs::PermissionsExt, net::UnixStream},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

type Events = Arc<Mutex<Vec<String>>>;

fn note(events: &Events, event: impl Into<String>) {
    events.lock().push(event.into());
}

/// Records every confirmed refusal, in order with the meter's own events.
struct Journal(Events);
impl RefusalSink for Journal {
    fn confirm(&self, refusal: &Refusal<'_>) -> io::Result<()> {
        note(&self.0, format!("refusal:{}", refusal.reason));
        Ok(())
    }
}

/// What the scripted meter does with the one request it sees.
#[derive(Default)]
struct Script {
    /// `begin` refuses with this code.
    refuse: Option<&'static str>,
    /// `begin` fails to confirm a record.
    journal_fails: bool,
    /// `begin` parks here until released.
    hold_begin: Mutex<Option<mpsc::Receiver<()>>>,
    /// `dispatch` fails.
    dispatch_fails: bool,
    /// `dispatch` parks here until released.
    hold_dispatch: Mutex<Option<mpsc::Receiver<()>>>,
    begun: AtomicUsize,
}

struct Meter {
    script: Arc<Script>,
    events: Events,
}

impl UsageSink for Meter {
    fn begin(&self, _attempt: &Attempt<'_>) -> Result<BeginOutcome, JournalError> {
        self.script.begun.fetch_add(1, Ordering::SeqCst);
        note(&self.events, "begin");
        if let Some(release) = self.script.hold_begin.lock().take() {
            let _ = release.recv();
        }
        if self.script.journal_fails {
            return Err(JournalError);
        }
        if let Some(code) = self.script.refuse {
            return Ok(BeginOutcome::Refused(code));
        }
        Ok(BeginOutcome::Metered(Box::new(Observer {
            script: Arc::clone(&self.script),
            events: Arc::clone(&self.events),
        })))
    }
}

struct Observer {
    script: Arc<Script>,
    events: Events,
}

impl UsageObserver for Observer {
    fn dispatch(&mut self) -> Result<(), JournalError> {
        note(&self.events, "dispatch");
        if let Some(release) = self.script.hold_dispatch.lock().take() {
            let _ = release.recv();
        }
        if self.script.dispatch_fails {
            return Err(JournalError);
        }
        Ok(())
    }
    fn chunk(&mut self, _bytes: &[u8]) {}
    fn finish(self: Box<Self>, end: StreamEnd) -> io::Result<()> {
        note(&self.events, format!("finish:{end:?}"));
        Ok(())
    }
}

/// A loopback upstream that never blocks on `accept`: it counts connections and request bytes, and
/// answers a connection that sent a full request with `reply` (when it has one).
struct Upstream {
    authority: String,
    accepts: Arc<AtomicUsize>,
    bytes: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Upstream {
    fn start(reply: Option<&'static str>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let authority = listener.local_addr().unwrap().to_string();
        let (accepts, bytes, stop) = (
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        let (a, b, s) = (Arc::clone(&accepts), Arc::clone(&bytes), Arc::clone(&stop));
        let thread = thread::spawn(move || {
            let mut open = Vec::new();
            while !s.load(Ordering::SeqCst) {
                if let Ok((socket, _)) = listener.accept() {
                    socket.set_nonblocking(true).unwrap();
                    a.fetch_add(1, Ordering::SeqCst);
                    open.push((socket, false));
                }
                for (socket, answered) in &mut open {
                    let mut buffer = [0u8; 4096];
                    if let Ok(count) = socket.read(&mut buffer) {
                        b.fetch_add(count, Ordering::SeqCst);
                        if let (false, true, Some(reply)) = (*answered, count > 0, reply) {
                            *answered = true;
                            let _ = socket.write_all(reply.as_bytes());
                        }
                    }
                }
                thread::sleep(Duration::from_millis(5));
            }
        });
        Self {
            authority,
            accepts,
            bytes,
            stop,
            thread: Some(thread),
        }
    }

    /// An authority nothing listens on: the connect is refused.
    fn closed() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().to_string()
    }

    fn accepts(&self) -> usize {
        self.accepts.load(Ordering::SeqCst)
    }

    fn bytes(&self) -> usize {
        self.bytes.load(Ordering::SeqCst)
    }
}

impl Drop for Upstream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Rig {
    _dir: tempfile::TempDir,
    proxy: ProxyGuard,
    bearer: String,
    authority: String,
    events: Events,
    script: Arc<Script>,
}

fn rig(authority: &str, script: Script) -> Rig {
    let events: Events = Arc::default();
    let script = Arc::new(script);
    let dir = tempfile::tempdir().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let allowed: EgressDestination = authority.to_owned().try_into().unwrap();
    let policy = Arc::new(Allowlist::intersect(
        std::slice::from_ref(&allowed),
        std::slice::from_ref(&allowed),
    ));
    let table = Arc::new(BearerTable::default());
    let bearer = table
        .mint(35, "worker", policy, Duration::from_secs(60))
        .unwrap();
    let proxy = ProxyGuard::bind(
        dir.path(),
        ProxyConfig {
            spirit_pid: 35,
            spirit_id: "worker".into(),
            table,
            credential: Credential::None,
            sink: Arc::new(Journal(Arc::clone(&events))),
            usage: Some(Arc::new(Meter {
                script: Arc::clone(&script),
                events: Arc::clone(&events),
            })),
            limits: Limits::default(),
            outbound: support::outbound(),
        },
    )
    .unwrap();
    Rig {
        _dir: dir,
        proxy,
        bearer,
        authority: authority.to_owned(),
        events,
        script,
    }
}

impl Rig {
    fn post(&self) -> UnixStream {
        let mut socket = UnixStream::connect(self.proxy.socket_path()).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        write!(
            socket,
            "POST /{}/v1/messages HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\nContent-Length: 2\r\n\r\n{{}}",
            self.authority, self.bearer
        )
        .unwrap();
        socket
    }

    fn call(&self) -> String {
        let mut out = Vec::new();
        let _ = self.post().read_to_end(&mut out);
        String::from_utf8_lossy(&out).into_owned()
    }

    /// The events so far, after the connection thread has run to its end.
    fn settled(&self) -> Vec<String> {
        thread::sleep(Duration::from_millis(200));
        self.events.lock().clone()
    }
}

#[test]
fn a_refusal_answers_503_with_its_code_after_the_row_and_opens_no_upstream_connection() {
    let upstream = Upstream::start(None);
    let rig = rig(
        &upstream.authority,
        Script {
            refuse: Some("budget_halted"),
            ..Script::default()
        },
    );
    let out = rig.call();
    assert!(out.starts_with("HTTP/1.1 503"), "{out}");
    assert!(out.contains("Content-Length: 13\r\n"), "{out}");
    assert!(out.ends_with("\r\n\r\nbudget_halted"), "{out}");
    // The refusal row was confirmed (its reason is the code) before the answer was written, and no
    // observer was ever created, so nothing finishes.
    assert_eq!(rig.settled(), ["begin", "refusal:budget_halted"]);
    assert_eq!(upstream.accepts(), 0, "no upstream connection was opened");
    assert_eq!(upstream.bytes(), 0);
}

#[test]
fn a_journal_error_from_begin_answers_502_with_an_empty_body_and_opens_no_connection() {
    let upstream = Upstream::start(None);
    let rig = rig(
        &upstream.authority,
        Script {
            journal_fails: true,
            ..Script::default()
        },
    );
    let out = rig.call();
    assert!(out.starts_with("HTTP/1.1 502"), "{out}");
    assert!(out.ends_with("Content-Length: 0\r\nConnection: close\r\n\r\n"));
    assert_eq!(
        rig.settled(),
        ["begin", "refusal:usage-journal-unavailable"]
    );
    assert_eq!(upstream.accepts(), 0);
}

#[test]
fn dispatch_runs_after_the_connect_and_before_the_first_request_byte() {
    let upstream = Upstream::start(Some(
        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
    ));
    let (release, hold) = mpsc::channel();
    let rig = rig(
        &upstream.authority,
        Script {
            hold_dispatch: Mutex::new(Some(hold)),
            ..Script::default()
        },
    );
    let mut socket = rig.post();
    while !rig.events.lock().iter().any(|event| event == "dispatch") {
        thread::sleep(Duration::from_millis(5));
    }
    thread::sleep(Duration::from_millis(300));
    assert_eq!(
        upstream.accepts(),
        1,
        "the connect precedes the write-ahead step"
    );
    assert_eq!(upstream.bytes(), 0, "no request byte before it returns");
    release.send(()).unwrap();
    let mut out = Vec::new();
    let _ = socket.read_to_end(&mut out);
    assert!(String::from_utf8_lossy(&out).starts_with("HTTP/1.1 200"));
    assert!(upstream.bytes() > 0);
    assert_eq!(
        rig.settled(),
        ["begin", "dispatch", "finish:Complete"],
        "begin, then dispatch, then one outcome"
    );
}

#[test]
fn a_failing_dispatch_sends_no_byte_and_finishes_not_sent() {
    let upstream = Upstream::start(None);
    let rig = rig(
        &upstream.authority,
        Script {
            dispatch_fails: true,
            ..Script::default()
        },
    );
    let out = rig.call();
    assert!(out.starts_with("HTTP/1.1 502"), "{out}");
    assert_eq!(
        rig.settled(),
        [
            "begin",
            "dispatch",
            "finish:NotSent",
            "refusal:usage-journal-unavailable"
        ]
    );
    assert_eq!(upstream.bytes(), 0);
}

#[test]
fn a_refused_connect_finishes_not_sent_without_a_dispatch() {
    let authority = Upstream::closed();
    let rig = rig(&authority, Script::default());
    let out = rig.call();
    assert!(out.starts_with("HTTP/1.1 502"), "{out}");
    assert_eq!(
        rig.settled(),
        [
            "begin",
            "finish:NotSent",
            "refusal:upstream-transport-failed"
        ],
        "the write-ahead step never ran and the attempt ended once, unsent"
    );
}

#[test]
fn a_proxy_stopped_between_begin_and_the_connect_finishes_the_observer_once() {
    let upstream = Upstream::start(None);
    let (release, hold) = mpsc::channel();
    let mut rig = rig(
        &upstream.authority,
        Script {
            hold_begin: Mutex::new(Some(hold)),
            ..Script::default()
        },
    );
    let _socket = rig.post();
    while rig.script.begun.load(Ordering::SeqCst) == 0 {
        thread::sleep(Duration::from_millis(5));
    }
    let events = Arc::clone(&rig.events);
    let stopper = thread::spawn(move || rig.proxy.stop_and_join());
    thread::sleep(Duration::from_millis(200));
    release.send(()).unwrap();
    let _ = stopper.join().unwrap();
    assert_eq!(
        *events.lock(),
        ["begin", "finish:NotSent"],
        "one finish, never a dispatch, and nothing was sent"
    );
    assert_eq!(upstream.bytes(), 0);
}

#[test]
fn a_proxy_stopped_between_the_pending_write_and_the_first_byte_finishes_not_sent() {
    let upstream = Upstream::start(None);
    let (release, hold) = mpsc::channel();
    let mut rig = rig(
        &upstream.authority,
        Script {
            hold_dispatch: Mutex::new(Some(hold)),
            ..Script::default()
        },
    );
    let _socket = rig.post();
    // The attempt is parked inside the write-ahead step: connected, journal confirmation pending.
    while !rig.events.lock().iter().any(|event| event == "dispatch") {
        thread::sleep(Duration::from_millis(5));
    }
    let events = Arc::clone(&rig.events);
    let stopper = thread::spawn(move || rig.proxy.stop_and_join());
    thread::sleep(Duration::from_millis(200));
    release.send(()).unwrap();
    let _ = stopper.join().unwrap();
    thread::sleep(Duration::from_millis(200));
    let events = events.lock().clone();
    assert_eq!(
        events[..3],
        ["begin", "dispatch", "finish:NotSent"],
        "the latch fell after the pending record was confirmed and before any byte: nothing was sent"
    );
    assert_eq!(upstream.bytes(), 0);
}
