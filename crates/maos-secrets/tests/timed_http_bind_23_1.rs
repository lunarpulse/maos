#![cfg(feature = "http-kms")]

//! Story 23-1 (D-23-1-07 B) — `TimedHttp` can be policed: it declares the no-follow contract
//! and binds a host name to the addresses the outbound policy vetted (mirrors the kernel
//! adapter's 23-0b tests). Loopback listeners only; `.test` never resolves (RFC 6761), so a
//! connection can reach a listener only through the vetted address set. The listener threads
//! stop on a flag and are joined before a count is read: no assertion depends on timing.

use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use maos_domain::outbound::{OutboundPolicy, PolicedIo, ResolveFailed, ResolveHost};
use maos_domain::ports::io_subsystem::{IoError, IoSubsystemPort};
use maos_secrets::http_kms::{TimedHttp, Timeouts};

const NAME: &str = "rebind.maos.test";

/// Answers `answers[n]` on call `n` and the last answer on every later call.
struct Scripted {
    calls: AtomicUsize,
    answers: Vec<Vec<IpAddr>>,
}

impl Scripted {
    fn new(answers: &[&[&str]]) -> Arc<Self> {
        Arc::new(Self {
            calls: AtomicUsize::new(0),
            answers: answers
                .iter()
                .map(|set| set.iter().map(|a| a.parse().unwrap()).collect())
                .collect(),
        })
    }
}

struct Shared(Arc<Scripted>);

impl ResolveHost for Shared {
    fn resolve(&self, host: &str, _port: u16) -> Result<Vec<IpAddr>, ResolveFailed> {
        assert_eq!(host, NAME);
        let n = self.0.calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.0.answers[n.min(self.0.answers.len() - 1)].clone())
    }
}

/// A listener on 127.0.0.1 that accepts and closes, and (Linux only: macOS has no
/// 127.0.0.2) a second listener on 127.0.0.2 with the same port.
struct Fixture {
    port: u16,
    accepted: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    other: Option<TcpListener>,
}

impl Fixture {
    fn start() -> Self {
        let (listener, other) = (0..64)
            .find_map(|_| {
                let a = TcpListener::bind("127.0.0.1:0").ok()?;
                let port = a.local_addr().ok()?.port();
                if cfg!(target_os = "linux") {
                    let b = TcpListener::bind(("127.0.0.2", port)).ok()?;
                    b.set_nonblocking(true).ok()?;
                    Some((a, Some(b)))
                } else {
                    Some((a, None))
                }
            })
            .expect("a loopback port free on 127.0.0.1 (and 127.0.0.2 on Linux)");
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let accepted = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (accepted, stop) = (accepted.clone(), stop.clone());
            thread::spawn(move || {
                // The deadline only ends a runaway fixture; no assertion reads it.
                let deadline = Instant::now() + Duration::from_secs(60);
                loop {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            accepted.fetch_add(1, Ordering::SeqCst);
                            drop(stream);
                        }
                        Err(e) if e.kind() == ErrorKind::WouldBlock => {
                            if stop.load(Ordering::SeqCst) || Instant::now() > deadline {
                                break;
                            }
                            thread::sleep(Duration::from_millis(2));
                        }
                        Err(_) => break,
                    }
                }
            })
        };
        Self {
            port,
            accepted,
            stop,
            thread: Some(thread),
            other,
        }
    }

    /// Stop the listener after it drained its backlog; the connections it accepted.
    fn finish(&mut self) -> usize {
        self.stop.store(true, Ordering::SeqCst);
        self.thread.take().expect("finished once").join().unwrap();
        self.accepted.load(Ordering::SeqCst)
    }

    /// Connections that reached 127.0.0.2 (always 0 off Linux).
    fn other_connections(&self) -> usize {
        let Some(b) = &self.other else { return 0 };
        let mut n = 0;
        while b.accept().is_ok() {
            n += 1;
        }
        n
    }

    fn url(&self, path: &str) -> String {
        format!("https://{NAME}:{}{path}", self.port)
    }
}

#[test]
fn timed_http_declares_the_no_follow_contract_so_policed_io_accepts_it() {
    assert!(TimedHttp::default().never_follows_redirects());
    assert!(PolicedIo::new(
        TimedHttp::default(),
        Shared(Scripted::new(&[&["127.0.0.1"]])),
        OutboundPolicy::strict()
    )
    .is_ok());
}

#[test]
fn a_changed_second_answer_does_not_move_the_connection() {
    let mut fixture = Fixture::start();
    // First answer 127.0.0.1 (listener A), every later answer 127.0.0.2 (listener B).
    let resolver = Scripted::new(&[&["127.0.0.1"], &["127.0.0.2"]]);
    let io = PolicedIo::new(
        TimedHttp::default(),
        Shared(Arc::clone(&resolver)),
        OutboundPolicy::strict().allow_private(),
    )
    .expect("TimedHttp declares the no-follow contract");
    assert!(
        io.http_get(&fixture.url("/x")).is_err(),
        "the listener closes at once"
    );
    assert_eq!(
        resolver.calls.load(Ordering::SeqCst),
        1,
        "one resolution per request"
    );
    assert_eq!(fixture.finish(), 1, "listener A saw exactly one connection");
    assert_eq!(fixture.other_connections(), 0, "listener B saw none");
}

#[test]
fn a_bound_port_refuses_a_different_host_or_port_and_never_connects() {
    let mut fixture = Fixture::start();
    let resolver = Scripted::new(&[&["127.0.0.1"]]);
    let vetted = OutboundPolicy::strict()
        .allow_private()
        .vet_url(&fixture.url("/x"), &Shared(Arc::clone(&resolver)))
        .unwrap();
    let bound = TimedHttp::default().bind(&vetted).unwrap();
    assert!(bound.never_follows_redirects());
    for other in [
        format!("https://other.maos.test:{}/", fixture.port),
        format!("https://{NAME}:{}/", fixture.port.wrapping_add(1)),
        format!("https://127.0.0.1:{}/", fixture.port),
    ] {
        assert!(
            matches!(bound.http_get(&other), Err(IoError::Transport(_))),
            "{other}"
        );
        assert!(
            matches!(
                bound.http_post_exchange(&other, b"", &[], ""),
                Err(IoError::Transport(_))
            ),
            "{other}"
        );
    }
    assert_eq!(fixture.finish(), 0, "no connection left the bound port");
    assert_eq!(fixture.other_connections(), 0);
}

// ---- Plain-HTTP deadline, pinned routing and body cap (benign loopback peers) ----

/// Stops a runaway fixture; no assertion reads it.
const FIXTURE_LIMIT: Duration = Duration::from_secs(60);

fn loopback() -> TcpListener {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    listener
}

fn accept_one(listener: &TcpListener) -> Option<std::net::TcpStream> {
    let limit = Instant::now() + FIXTURE_LIMIT;
    while Instant::now() < limit {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).unwrap();
                return Some(stream);
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(2)),
            Err(_) => return None,
        }
    }
    None
}

/// One benign HTTP/1.1 peer: reads the whole request, answers `status` with `body`,
/// and hands back the request head it saw.
fn serve_once(
    listener: TcpListener,
    status: u16,
    body: Vec<u8>,
) -> JoinHandle<Option<(String, usize)>> {
    thread::spawn(move || {
        let mut stream = accept_one(&listener)?;
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .ok()?;
        let mut head = Vec::new();
        let mut byte = [0_u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if stream.read(&mut byte).ok()? == 0 {
                return None;
            }
            head.push(byte[0]);
        }
        let head = String::from_utf8_lossy(&head).into_owned();
        let length = head
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().ok())?
            })
            .unwrap_or(0);
        let mut received = vec![0_u8; length];
        stream.read_exact(&mut received).ok()?;
        let reply = format!(
            "HTTP/1.1 {status} X\r\nX-Plain: plain\r\nX-Forbidden: forbidden\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(reply.as_bytes()).ok()?;
        stream.write_all(&body).ok()?;
        Some((head, length))
    })
}

fn oauth(overall: Duration, io: Duration) -> TimedHttp {
    TimedHttp::for_oauth(Timeouts {
        connect: Duration::from_secs(2),
        io,
        overall,
        probe: overall,
    })
}

/// A peer that drains the request a few KiB at a time, so every individual write
/// makes progress and a per-write timeout never fires: only the absolute deadline
/// can end the exchange. It stops when the client goes away or the flag is set.
fn drip_reader(listener: TcpListener, stop: Arc<AtomicBool>) -> JoinHandle<()> {
    thread::spawn(move || {
        let Some(mut stream) = accept_one(&listener) else {
            return;
        };
        stream.set_read_timeout(Some(Duration::from_secs(30))).ok();
        let mut chunk = [0_u8; 1024];
        while !stop.load(Ordering::SeqCst) {
            match stream.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(_) => thread::sleep(Duration::from_millis(25)),
            }
        }
    })
}

#[test]
fn a_plain_http_write_to_a_slow_peer_ends_at_the_absolute_deadline() {
    let listener = loopback();
    let port = listener.local_addr().unwrap().port();
    let stop = Arc::new(AtomicBool::new(false));
    let peer = drip_reader(listener, Arc::clone(&stop));
    // The per-write budget (60 s) is far beyond the overall one (400 ms), and the
    // peer drains ~40 KiB/s (the 64 MiB body would need ~27 min): only the absolute
    // deadline can end this, so a bound of 5 s is generous scheduling slack that is
    // still ~12x the deadline and orders of magnitude below peer and per-write time.
    const CANARY: &str = "maos-fixture-canary-7f3a";
    let io = oauth(Duration::from_millis(400), Duration::from_secs(60));
    let mut body = vec![b'x'; 64 * 1024 * 1024];
    body[..CANARY.len()].copy_from_slice(CANARY.as_bytes());
    let started = Instant::now();
    let result = io.http_post_exchange(
        &format!("http://127.0.0.1:{port}/x"),
        &body,
        &[("Authorization", CANARY)],
        "",
    );
    let elapsed = started.elapsed();
    stop.store(true, Ordering::SeqCst);
    peer.join().unwrap();
    assert!(matches!(result, Err(IoError::Timeout)), "{result:?}");
    assert!(
        elapsed >= Duration::from_millis(300) && elapsed < Duration::from_secs(5),
        "ended at the deadline, not earlier or materially later: {elapsed:?}"
    );
    let error = result.unwrap_err();
    let shown = format!("{error} {error:?}");
    assert!(
        !shown.contains(CANARY),
        "the error carries no request content"
    );
}

#[test]
fn a_plain_http_exchange_inside_the_deadline_keeps_its_host_and_body() {
    let listener = loopback();
    let port = listener.local_addr().unwrap().port();
    let peer = serve_once(listener, 200, b"{\"ok\":true}".to_vec());
    let io = oauth(Duration::from_secs(20), Duration::from_secs(20));
    let exchange = io
        .http_post_exchange(&format!("http://127.0.0.1:{port}/p?q=1"), b"abc", &[], "")
        .unwrap();
    assert_eq!(exchange.status, 200);
    assert_eq!(exchange.body, b"{\"ok\":true}");
    let (head, length) = peer.join().unwrap().expect("the peer served one request");
    assert_eq!(length, 3);
    assert!(head.starts_with("POST /p?q=1 HTTP/1.1\r\n"), "{head}");
    assert!(
        head.contains(&format!("Host: 127.0.0.1:{port}\r\n")),
        "{head}"
    );
}

#[test]
fn a_plain_http_caller_header_replaces_the_carried_host() {
    let listener = loopback();
    let port = listener.local_addr().unwrap().port();
    let peer = serve_once(listener, 200, Vec::new());
    let io = oauth(Duration::from_secs(20), Duration::from_secs(20));
    io.http_post_exchange(
        &format!("http://127.0.0.1:{port}/"),
        b"",
        &[("Host", "caller.maos.test")],
        "",
    )
    .unwrap();
    let (head, _) = peer.join().unwrap().unwrap();
    assert!(head.contains("Host: caller.maos.test\r\n"), "{head}");
    assert!(!head.contains("127.0.0.1"), "{head}");
}

#[test]
fn a_bound_plain_http_exchange_keeps_its_pinned_route() {
    let listener = loopback();
    let port = listener.local_addr().unwrap().port();
    let peer = serve_once(listener, 200, b"bound".to_vec());
    let url = format!("http://127.0.0.1:{port}/x");
    let vetted = OutboundPolicy::strict()
        .allow_loopback_http()
        .vet_url(&url, &Shared(Scripted::new(&[&["127.0.0.1"]])))
        .unwrap();
    let bound = oauth(Duration::from_secs(20), Duration::from_secs(20))
        .bind(&vetted)
        .unwrap();
    // Another port is never dialled, in either direction of the pin.
    assert!(matches!(
        bound.http_post_exchange(
            &format!("http://127.0.0.1:{}/x", port.wrapping_add(1)),
            b"",
            &[],
            ""
        ),
        Err(IoError::Transport(_))
    ));
    let exchange = bound.http_post_exchange(&url, b"", &[], "").unwrap();
    assert_eq!(
        (exchange.status, exchange.body.as_slice()),
        (200, &b"bound"[..])
    );
    peer.join()
        .unwrap()
        .expect("exactly the bound peer answered");
}

#[test]
fn the_body_cap_refuses_a_2xx_and_truncates_other_statuses() {
    let over = vec![b'z'; 64 * 1024 + 4096];
    for (status, expect) in [(200_u16, None), (500, Some(64 * 1024))] {
        let listener = loopback();
        let port = listener.local_addr().unwrap().port();
        let peer = serve_once(listener, status, over.clone());
        let io = oauth(Duration::from_secs(20), Duration::from_secs(20));
        let result = io.http_post_exchange(&format!("http://127.0.0.1:{port}/"), b"", &[], "");
        match expect {
            None => assert!(matches!(result, Err(IoError::Decode(_))), "{result:?}"),
            Some(len) => {
                let exchange = result.unwrap();
                assert_eq!(exchange.status, status);
                assert_eq!(exchange.body.len(), len);
            }
        }
        peer.join().unwrap();
    }
}

#[test]
fn a_body_exactly_at_the_cap_is_delivered_whole() {
    let exact = vec![b'e'; 64 * 1024];
    let listener = loopback();
    let port = listener.local_addr().unwrap().port();
    let peer = serve_once(listener, 200, exact.clone());
    let io = oauth(Duration::from_secs(20), Duration::from_secs(20));
    let exchange = io
        .http_post_exchange(&format!("http://127.0.0.1:{port}/"), b"", &[], "")
        .unwrap();
    assert_eq!(exchange.body, exact);
    peer.join().unwrap();
}

#[test]
fn only_a_403_selects_the_forbidden_header_from_that_same_response() {
    for (status, expected) in [(200_u16, "plain"), (401, "plain"), (403, "forbidden")] {
        let listener = loopback();
        let port = listener.local_addr().unwrap().port();
        let peer = serve_once(listener, status, b"{}".to_vec());
        let io = oauth(Duration::from_secs(20), Duration::from_secs(20));
        let exchange = io
            .http_post_exchange_with_forbidden_header(
                &format!("http://127.0.0.1:{port}/"),
                b"",
                &[],
                "X-Plain",
                "X-Forbidden",
            )
            .unwrap();
        assert_eq!(exchange.status, status);
        assert_eq!(exchange.header.as_deref(), Some(expected));
        peer.join().unwrap();
    }
}
