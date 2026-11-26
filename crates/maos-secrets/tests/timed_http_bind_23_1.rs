#![cfg(feature = "http-kms")]

//! Story 23-1 (D-23-1-07 B) — `TimedHttp` can be policed: it declares the no-follow contract
//! and binds a host name to the addresses the outbound policy vetted (mirrors the kernel
//! adapter's 23-0b tests). Loopback listeners only; `.test` never resolves (RFC 6761), so a
//! connection can reach a listener only through the vetted address set. The listener threads
//! stop on a flag and are joined before a count is read: no assertion depends on timing.

use std::io::ErrorKind;
use std::net::{IpAddr, TcpListener};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use maos_domain::outbound::{OutboundPolicy, PolicedIo, ResolveFailed, ResolveHost};
use maos_domain::ports::io_subsystem::{IoError, IoSubsystemPort};
use maos_secrets::http_kms::TimedHttp;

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
