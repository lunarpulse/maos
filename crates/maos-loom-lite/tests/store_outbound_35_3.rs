//! Story 35.3 AC9 — the collective store's pool connects to a TCP host only through
//! `VettedAddrs`: an undeclared private or loopback endpoint is refused at schema init with the
//! `outbound_*` code and the fixture records no connection; a `postgres=tcp://host:port`
//! declaration reaches it; a Unix-socket host is not subject to the policy. No Postgres is
//! needed: the fixture is a loopback listener that counts connections (and closes them).

use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use maos_domain::outbound::{Allowance, OutboundPolicy, ResolveFailed, ResolveHost, StreamPolicy};
use maos_domain::outbound_declaration::{Declarations, OutboundClass};
use maos_loom_lite::store::{LoomLiteStore, StoreConfig};

struct Loopback;
impl ResolveHost for Loopback {
    fn resolve(&self, _: &str, _: u16) -> Result<Vec<std::net::IpAddr>, ResolveFailed> {
        Ok(vec![std::net::Ipv4Addr::LOCALHOST.into()])
    }
}

fn policy(declarations: &str, base: OutboundPolicy) -> StreamPolicy {
    let declared = if declarations.is_empty() {
        Declarations::default()
    } else {
        Declarations::parse(declarations).unwrap()
    };
    StreamPolicy::new(
        Allowance::new(base, declared.for_class(OutboundClass::Postgres)),
        Arc::new(Loopback),
    )
}

async fn init(connection: &str, outbound: Option<StreamPolicy>) -> String {
    let store = LoomLiteStore::new(StoreConfig {
        connection_string: connection.to_owned(),
        outbound,
        ..StoreConfig::default()
    })
    .await
    .expect("the pool is lazy: nothing connects at construction");
    store
        .init_schema()
        .await
        .expect_err("no Postgres answers")
        .to_string()
}

/// A loopback listener that counts connections and closes each at once (a server that hangs up
/// ends the protocol with an error, which is all these tests need).
struct Fixture {
    port: u16,
    count: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn fixture() -> Fixture {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (count, stop) = (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicBool::new(false)),
    );
    let (seen, halt) = (Arc::clone(&count), Arc::clone(&stop));
    std::thread::spawn(move || {
        while !halt.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok(_) => {
                    seen.fetch_add(1, Ordering::SeqCst);
                }
                Err(_) => std::thread::sleep(Duration::from_millis(2)),
            }
        }
    });
    Fixture { port, count, stop }
}

impl Fixture {
    fn accepted(&self, settle: Duration) -> usize {
        std::thread::sleep(settle);
        self.count.load(Ordering::SeqCst)
    }
}

#[tokio::test]
async fn an_undeclared_loopback_or_private_endpoint_is_refused_at_schema_init_before_any_byte() {
    let fixture = fixture();
    let port = fixture.port;
    let connection = format!("host=127.0.0.1 port={port} dbname=loom user=maos connect_timeout=2");
    for outbound in [
        policy("", OutboundPolicy::strict()),
        // Declared in another class, for another port, or in another scheme: nothing admitted.
        policy(
            &format!("siem=tls://127.0.0.1:{port}"),
            OutboundPolicy::strict(),
        ),
        policy(
            &format!("postgres=tcp://127.0.0.1:{}", port.wrapping_add(1)),
            OutboundPolicy::strict(),
        ),
    ] {
        let message = init(&connection, Some(outbound)).await;
        assert!(message.contains("outbound_loopback_refused"), "{message}");
    }
    // A private literal is refused the same way (nothing is dialed there either).
    let message = init(
        "host=10.255.255.1 port=5432 dbname=loom user=maos connect_timeout=2",
        Some(policy("", OutboundPolicy::strict())),
    )
    .await;
    assert!(message.contains("outbound_private_refused"), "{message}");
    // No policy handed over: every TCP host is refused too.
    let message = init(&connection, None).await;
    assert!(message.contains("no outbound policy"), "{message}");
    assert_eq!(fixture.accepted(Duration::from_millis(300)), 0);
}

#[tokio::test]
async fn a_declared_endpoint_is_reached_and_a_unix_socket_host_is_not_subject_to_the_policy() {
    let fixture = fixture();
    let port = fixture.port;
    let connection = format!("host=127.0.0.1 port={port} dbname=loom user=maos connect_timeout=2");
    let message = init(
        &connection,
        Some(policy(
            &format!("postgres=tcp://127.0.0.1:{port}"),
            OutboundPolicy::strict(),
        )),
    )
    .await;
    assert!(
        !message.contains("outbound_"),
        "a declared endpoint is not refused: {message}"
    );
    assert!(
        fixture.accepted(Duration::from_millis(100)) >= 1,
        "the declared endpoint was connected to"
    );
    // A Unix-socket host never reaches the vetting: with no policy at all the failure is the
    // socket's, not a refusal.
    let message = init(
        "host=/nonexistent-maos-35-3-socket-dir dbname=loom user=maos connect_timeout=1",
        None,
    )
    .await;
    assert!(
        !message.contains("outbound_") && !message.contains("no outbound policy"),
        "{message}"
    );
}

/// A resolver that blocks, as the Host's bounded resolver can for up to its deadline.
struct Slow;
impl ResolveHost for Slow {
    fn resolve(&self, _: &str, _: u16) -> Result<Vec<std::net::IpAddr>, ResolveFailed> {
        std::thread::sleep(Duration::from_millis(500));
        Ok(vec![std::net::Ipv4Addr::LOCALHOST.into()])
    }
}

/// The pool's vetting runs off the async workers: on a current-thread runtime another task keeps
/// being scheduled while a slow resolver blocks (an inline vet would stall it for the whole sleep).
#[tokio::test]
async fn a_slow_resolver_does_not_stall_other_tasks_on_the_runtime() {
    let ticker = tokio::spawn(async {
        let mut worst = Duration::ZERO;
        let mut last = std::time::Instant::now();
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(15)).await;
            worst = worst.max(last.elapsed());
            last = std::time::Instant::now();
        }
        worst
    });
    let slow = StreamPolicy::new(
        Allowance::new(
            OutboundPolicy::strict(),
            Declarations::default().for_class(OutboundClass::Postgres),
        ),
        Arc::new(Slow),
    );
    let message = init(
        "host=slow.db.corp port=5432 dbname=loom user=maos connect_timeout=2",
        Some(slow),
    )
    .await;
    assert!(message.contains("outbound_loopback_refused"), "{message}");
    let worst = ticker.await.unwrap();
    assert!(
        worst < Duration::from_millis(300),
        "another task was stalled for {worst:?} while the resolver blocked"
    );
}
