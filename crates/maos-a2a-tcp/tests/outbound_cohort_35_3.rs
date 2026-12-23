//! Story 35.3 AC8 — a cohort peer at a private or loopback address is dialed only when the
//! `cohort` class declares it, and a refused route makes no socket. The peer is a plain loopback
//! listener that counts connections: what matters is whether a connection arrives at all.

mod support;

use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

use maos_a2a_core::router::A2ATransport;
use maos_a2a_tcp::{cohort_outbound, TcpA2ATransport, TcpTimeouts};
use maos_domain::invariants::i1::IntentClass;
use maos_domain::outbound::OutboundPolicy;
use maos_domain::outbound_declaration::{Declarations, OutboundClass};
use maos_spirit_abi::identity::HostId;
use support::*;

async fn dialer(endpoint: &str, declarations: &str, base: OutboundPolicy) -> TcpA2ATransport {
    let clock = Clock::capture();
    let own = mk_self_signed(&clock, -HOUR, HOUR);
    let peer = mk_self_signed(&clock, -HOUR, HOUR);
    let pems = write_pem(&own, None);
    let cfg = tcp_config(
        &pems,
        vec![pin("host_b", &peer.fingerprint, 11)],
        Duration::from_secs(5),
    );
    let declared = if declarations.is_empty() {
        Declarations::default()
    } else {
        Declarations::parse(declarations).unwrap()
    };
    TcpA2ATransport::bind(
        cfg,
        vec![peer_cfg(
            "host_b",
            endpoint,
            &peer.fingerprint,
            &["readonly"],
            &[],
        )],
        7,
        TcpTimeouts::test_profile(),
        no_retry(),
        Some(clock.unix()),
        None,
    )
    .await
    .expect("bind the dialer")
    .with_outbound(cohort_outbound(
        base,
        declared.for_class(OutboundClass::Cohort),
    ))
}

fn peer() -> (TcpListener, String, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, format!("tls://127.0.0.1:{port}"), port)
}

async fn route(transport: &Arc<TcpA2ATransport>) -> String {
    let frame = make_frame("host_a", "host_b", IntentClass::Readonly, 1);
    let outcome = transport
        .route_outbound_receipt(frame, &HostId("host_b".into()))
        .await;
    format!("{:?}", outcome.result.expect_err("no cohort peer answers"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_undeclared_loopback_peer_is_refused_before_any_socket() {
    let (listener, endpoint, port) = peer();
    // Strict and nothing declared, then a declaration of another port, another scheme-class, or
    // another class's declaration: none admits this peer.
    for declared in [
        String::new(),
        format!("cohort=tls://127.0.0.1:{}", port.wrapping_add(1)),
        format!("siem=tls://127.0.0.1:{port}"),
    ] {
        let transport = Arc::new(dialer(&endpoint, &declared, OutboundPolicy::strict()).await);
        let message = route(&transport).await;
        assert!(
            message.contains("outbound_loopback_refused"),
            "{declared:?}: {message}"
        );
    }
    assert!(
        listener.accept().is_err(),
        "the fixture saw no connection: the route was refused before a socket existed"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_declared_loopback_peer_is_dialed_through_the_vetted_connect() {
    let (listener, endpoint, port) = peer();
    let transport = Arc::new(
        dialer(
            &endpoint,
            &format!("cohort=tls://127.0.0.1:{port}"),
            OutboundPolicy::strict(),
        )
        .await,
    );
    let message = route(&transport).await;
    assert!(
        !message.contains("outbound_"),
        "a declared peer is not refused by the outbound policy: {message}"
    );
    // The dial arrived (the handshake it cannot complete is the peer fixture's, not a refusal).
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let accepted = loop {
        match listener.accept() {
            Ok(_) => break true,
            Err(_) if std::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(5)).await
            }
            Err(_) => break false,
        }
    };
    assert!(accepted, "the declared peer was dialed");
}
