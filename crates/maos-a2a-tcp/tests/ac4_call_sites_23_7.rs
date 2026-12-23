//! Story 23.7 / C5 and AC4 — the transport admission gates, driven through the REAL listener of a
//! bound `TcpA2ATransport`: the handshake gate at accept, the established-socket gate after TLS
//! verification and before the first read, and the frame-start gate before decode. The limiters
//! themselves are unit-tested in `rotation_limits`; here the question is whether each gate is
//! consulted AT ITS CALL SITE, refuses with its own typed reason, reports one bounded event to the
//! endpoint's refusal sink (never a per-attempt row) and returns its slot.
//!
//! Also here: the live-binding gate (a pin that stops binding the negotiated leaf after the
//! handshake) as a NAMED, authenticated bucket of the real cohort digest, under the supported
//! default `peer_san = off`.
//!
//! No test asserts elapsed time. Waits are `wait_until` deadlines on counters and gauges. The
//! sliding-window refill is not tested here: the transport reads the real clock for frame starts,
//! so the refill stays with the pinned-clock limiter tests.
//!
//! Out of scope by operator ruling (D-S4): `peer_san = "required"`.

mod support;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use maos_a2a_core::router::A2ATransport;
use maos_a2a_core::transport::json_rpc::{A2AJsonRpcResponse, CODE_INTERNAL};
use maos_a2a_core::{PeerId, TofuPinStore};
use maos_a2a_tcp::rotation_limits::{
    ESTABLISHED_PER_HOST, ESTABLISHED_PER_PEER, FRAME_STARTS_PER_HOST, FRAME_STARTS_PER_PEER,
};
use maos_a2a_tcp::transport::RefusalClass;
use maos_a2a_tcp::{
    AdmissionRefusal, HandshakeLimits, RefusalEvent, RefusalSide, RefusalSink, TcpA2ATransport,
    TcpTimeouts, TransportOptions,
};
use maos_cohort::audit::{
    CohortTransparencyLogSink, PeerIdentityRefusalDigest, RefusalAttribution,
    RefusalClass as DigestClass,
};
use maos_iac::adapter::transparency_log::{
    FrameFilter, FrameKind as LogFrameKind, PEER_IDENTITY_REFUSALS_INTENT,
};
use maos_iac::adapter::TransparencyLogAdapter;
use parking_lot::Mutex;
use support::*;
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;
use tokio_util::bytes::Bytes;
use tokio_util::codec::{Framed, LengthDelimitedCodec};

/// Upper bound of every wait. A deadline, never an assertion about speed.
const BOUND: Duration = Duration::from_secs(10);

type Client = Framed<TlsStream<TcpStream>, LengthDelimitedCodec>;

fn loopback() -> IpAddr {
    IpAddr::V4(Ipv4Addr::LOCALHOST)
}

/// Records every event and, when a digest is attached, feeds the REAL cohort digest with the same
/// event mapping as the composition root's `RefusalDigestAdapter` (`maos-bin` cannot be a
/// dev-dependency of this crate).
#[derive(Default)]
struct Sink {
    events: Mutex<Vec<RefusalEvent>>,
    digest: Option<Arc<PeerIdentityRefusalDigest>>,
}

impl Sink {
    fn events(&self) -> Vec<RefusalEvent> {
        self.events.lock().clone()
    }
}

impl RefusalSink for Sink {
    fn record(&self, event: &RefusalEvent) {
        self.events.lock().push(event.clone());
        if let Some(digest) = &self.digest {
            let attribution = match (&event.name, event.authenticated) {
                (None, _) => RefusalAttribution::Unknown,
                (Some(_), true) => RefusalAttribution::Authenticated,
                (Some(_), false) => RefusalAttribution::Claimed,
            };
            let class = match event.class {
                RefusalClass::CertPostGraceReject => DigestClass::PostGrace,
                _ => DigestClass::Unverified,
            };
            digest.record(event.name.as_deref(), attribution, class);
        }
    }
}

fn admission_event(refusal: AdmissionRefusal) -> RefusalEvent {
    RefusalEvent {
        side: RefusalSide::Listen,
        name: None,
        authenticated: false,
        source: Some(loopback()),
        class: RefusalClass::AdmissionRefused(refusal),
    }
}

struct Node {
    transport: TcpA2ATransport,
    sink: Arc<Sink>,
    addr: SocketAddr,
    leaf: Leaf,
}

/// A listener named `host_b` whose pins are exactly `peers` (chain mode under `ca`), with the
/// production C5 gates and `sink` as its bounded refusal receiver. Timeouts are the production
/// profile with a long handshake wall, so a stalled client holds its permit until the test drops it.
async fn listener(
    clock: &Clock,
    ca: &Ca,
    peers: &[(String, &Leaf)],
    handshake: HandshakeLimits,
    sink: Arc<Sink>,
) -> Node {
    let leaf = valid_leaf(ca, clock);
    let pems = write_pem(&leaf, Some(ca));
    let cfg = tcp_config(
        &pems,
        peers
            .iter()
            .map(|(name, peer)| pin(name, &peer.fingerprint, 1))
            .collect(),
        Duration::from_secs(30),
    );
    let peer_cfgs = peers
        .iter()
        .map(|(name, peer)| {
            peer_cfg(
                name,
                "tls://127.0.0.1:0",
                &peer.fingerprint,
                &[],
                &["readonly"],
            )
        })
        .collect();
    let transport = TcpA2ATransport::bind_with_options(
        cfg,
        peer_cfgs,
        2,
        TcpTimeouts::production(Duration::from_secs(30)),
        no_retry(),
        Some(clock.unix()),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        TransportOptions {
            handshake,
            refusal_sink: Some(Arc::clone(&sink) as Arc<dyn RefusalSink>),
            ..Default::default()
        },
    )
    .await
    .map(|transport| {
        transport.with_outbound(maos_domain::outbound::fixture::private_stream_policy())
    })
    .expect("bind the listener");
    let addr = transport.local_addr().expect("listening address");
    Node {
        transport,
        sink,
        addr,
        leaf,
    }
}

async fn connect(node: &Node, ca: &Ca, peer: &Leaf, clock: &Clock) -> Client {
    raw_client_connect(node.addr, peer, &node.leaf.fingerprint, Some(ca), clock).await
}

/// One length-delimited frame out, at most one frame back. `None` is "the listener closed the
/// connection without a response".
async fn exchange(client: &mut Client, body: &'static [u8]) -> Option<A2AJsonRpcResponse> {
    tokio::time::timeout(BOUND, async {
        client.send(Bytes::from_static(body)).await.ok()?;
        let buffer = client.next().await?.ok()?;
        serde_json::from_slice::<A2AJsonRpcResponse>(&buffer).ok()
    })
    .await
    .expect("the listener answers or closes within the bound")
}

/// The NACK's code and message, or a panic naming what came back.
fn nack(response: Option<A2AJsonRpcResponse>) -> (i32, String) {
    match response {
        Some(A2AJsonRpcResponse::Nack(nack)) => (nack.error.code, nack.error.message),
        other => panic!("expected a NACK, got {other:?}"),
    }
}

/// Junk is enough: every gate under test charges BEFORE the frame is decoded, and the decoder's
/// own refusal is a parse error that is NOT `CODE_INTERNAL`.
const JUNK: &[u8] = b"{}";

async fn assert_served(client: &mut Client, why: &str) {
    let (code, message) = nack(exchange(client, JUNK).await);
    assert_ne!(
        code, CODE_INTERNAL,
        "{why}: the frame reached the decoder (got `{message}`)"
    );
}

/// Plant: `transport.rs` `accept_loop`, the `try_admit_handshake` call, replaced by a throwaway
/// endpoint's gate -> the second client below is never refused and this goes red.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_handshake_source_gate_refuses_at_accept_and_the_slot_returns() {
    let clock = Clock::capture();
    let ca = mk_ca(&clock, "ca-ac4");
    let peer = valid_leaf(&ca, &clock);
    let node = listener(
        &clock,
        &ca,
        &[("host_a".to_string(), &peer)],
        HandshakeLimits::new(2, 1).expect("global 2, per source 1"),
        Arc::new(Sink::default()),
    )
    .await;
    let admission = node.transport.admission();

    // A TCP client that never starts TLS holds the one per-source handshake permit.
    let hold = TcpStream::connect(node.addr).await.expect("first tcp");
    assert!(
        wait_until(|| admission.handshakes_in_flight() == 1, BOUND).await,
        "the stalled client holds one handshake permit"
    );

    let mut second = TcpStream::connect(node.addr).await.expect("second tcp");
    assert!(
        wait_until(
            || admission
                .counters()
                .count(AdmissionRefusal::HandshakeSource)
                == 1,
            BOUND
        )
        .await,
        "the second handshake from the same source is refused at accept"
    );
    assert_eq!(
        admission
            .counters()
            .count(AdmissionRefusal::HandshakeGlobal),
        0
    );
    assert_eq!(
        admission.handshakes_in_flight(),
        1,
        "a refusal holds no permit"
    );
    let mut byte = [0u8; 1];
    let closed = tokio::time::timeout(BOUND, second.read(&mut byte))
        .await
        .expect("the refused socket is closed promptly");
    assert!(
        matches!(closed, Ok(0) | Err(_)),
        "the refused socket is closed without a byte: {closed:?}"
    );
    assert_eq!(
        node.sink.events(),
        vec![admission_event(AdmissionRefusal::HandshakeSource)],
        "one bounded event, no per-attempt row"
    );

    // The slot returns, and a real mTLS client now gets through to the decoder.
    drop(hold);
    assert!(
        wait_until(|| admission.handshakes_in_flight() == 0, BOUND).await,
        "dropping the stalled client releases its permit"
    );
    let mut client = connect(&node, &ca, &peer, &clock).await;
    assert_served(&mut client, "after the slot returned").await;
    assert_eq!(node.sink.events().len(), 1, "an admission is not an event");
}

/// Plant: same call as above. With one global and one per-source permit the GLOBAL gate is
/// consulted first; a listener that never consults it reports the per-source refusal instead, so
/// `HandshakeGlobal` stays 0 and this goes red.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_handshake_global_gate_refuses_at_accept_with_its_own_reason() {
    let clock = Clock::capture();
    let ca = mk_ca(&clock, "ca-ac4");
    let peer = valid_leaf(&ca, &clock);
    let node = listener(
        &clock,
        &ca,
        &[("host_a".to_string(), &peer)],
        HandshakeLimits::new(1, 1).expect("global 1, per source 1"),
        Arc::new(Sink::default()),
    )
    .await;
    let admission = node.transport.admission();

    let hold = TcpStream::connect(node.addr).await.expect("first tcp");
    assert!(wait_until(|| admission.handshakes_in_flight() == 1, BOUND).await);
    let _second = TcpStream::connect(node.addr).await.expect("second tcp");
    assert!(
        wait_until(
            || admission
                .counters()
                .count(AdmissionRefusal::HandshakeGlobal)
                == 1,
            BOUND
        )
        .await,
        "the host-wide handshake ceiling refuses the second client"
    );
    assert_eq!(
        admission
            .counters()
            .count(AdmissionRefusal::HandshakeSource),
        0
    );
    assert_eq!(
        node.sink.events(),
        vec![admission_event(AdmissionRefusal::HandshakeGlobal)]
    );
    drop(hold);
}

/// Plant: `transport.rs` `serve_connection`, the `try_admit_established` call, replaced by a
/// throwaway endpoint's gate -> the third socket of one peer is served and this goes red.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_third_established_socket_of_one_peer_is_closed_before_its_first_read() {
    assert_eq!(ESTABLISHED_PER_PEER, 2, "the approved C5 value");
    let clock = Clock::capture();
    let ca = mk_ca(&clock, "ca-ac4");
    let peer = valid_leaf(&ca, &clock);
    let node = listener(
        &clock,
        &ca,
        &[("host_a".to_string(), &peer)],
        HandshakeLimits::default(),
        Arc::new(Sink::default()),
    )
    .await;
    let admission = node.transport.admission();

    let mut first = connect(&node, &ca, &peer, &clock).await;
    assert_served(&mut first, "first socket").await;
    let mut second = connect(&node, &ca, &peer, &clock).await;
    assert_served(&mut second, "second socket").await;
    assert_eq!(admission.established_in_flight(), 2);

    let mut third = connect(&node, &ca, &peer, &clock).await;
    assert!(
        exchange(&mut third, JUNK).await.is_none(),
        "the third socket of one verified peer is closed without a response"
    );
    assert!(
        wait_until(
            || admission
                .counters()
                .count(AdmissionRefusal::EstablishedPeer)
                == 1,
            BOUND
        )
        .await
    );
    assert_eq!(
        admission
            .counters()
            .count(AdmissionRefusal::EstablishedHost),
        0
    );
    assert_eq!(
        admission.established_in_flight(),
        2,
        "a refusal holds no slot"
    );
    assert_eq!(
        node.sink.events(),
        vec![admission_event(AdmissionRefusal::EstablishedPeer)]
    );
    assert_eq!(
        node.transport.intake_entered(),
        0,
        "no frame reached intake"
    );

    // Closing one socket returns its slot; the next connection is served.
    drop(first);
    assert!(
        wait_until(|| admission.established_in_flight() == 1, BOUND).await,
        "a closed socket releases its established slot"
    );
    let mut fourth = connect(&node, &ca, &peer, &clock).await;
    assert_served(&mut fourth, "after the slot returned").await;
}

/// Plant: same call as above. Eight peers hold two sockets each (the host's 16); a ninth peer's
/// FIRST socket is refused with the HOST reason, not the per-peer one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_seventeenth_established_socket_on_the_host_is_refused_whichever_peer_asks() {
    assert_eq!(ESTABLISHED_PER_HOST, 16, "the approved C5 value");
    let clock = Clock::capture();
    let ca = mk_ca(&clock, "ca-ac4");
    let leaves: Vec<Leaf> = (0..9).map(|_| valid_leaf(&ca, &clock)).collect();
    let peers: Vec<(String, &Leaf)> = leaves
        .iter()
        .enumerate()
        .map(|(index, leaf)| (format!("host_p{index}"), leaf))
        .collect();
    let node = listener(
        &clock,
        &ca,
        &peers,
        HandshakeLimits::default(),
        Arc::new(Sink::default()),
    )
    .await;
    let admission = node.transport.admission();

    let mut held = Vec::new();
    for leaf in &leaves[..8] {
        for _ in 0..ESTABLISHED_PER_PEER {
            let mut client = connect(&node, &ca, leaf, &clock).await;
            assert_served(&mut client, "inside the host limit").await;
            held.push(client);
        }
    }
    assert_eq!(admission.established_in_flight(), ESTABLISHED_PER_HOST);

    let mut ninth = connect(&node, &ca, &leaves[8], &clock).await;
    assert!(
        exchange(&mut ninth, JUNK).await.is_none(),
        "a peer with no socket yet is still refused at the host ceiling"
    );
    assert!(
        wait_until(
            || admission
                .counters()
                .count(AdmissionRefusal::EstablishedHost)
                == 1,
            BOUND
        )
        .await
    );
    assert_eq!(
        admission
            .counters()
            .count(AdmissionRefusal::EstablishedPeer),
        0
    );
    assert_eq!(
        node.sink.events(),
        vec![admission_event(AdmissionRefusal::EstablishedHost)]
    );
    drop(held);
}

/// Plant: `transport.rs` `serve_connection`, the `try_start_frame` call, made to never refuse ->
/// the 101st frame is decoded (a parse error, not `busy`) and this goes red.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_101st_frame_start_of_one_peer_is_refused_before_decode_and_others_are_unaffected() {
    assert_eq!(FRAME_STARTS_PER_PEER, 100, "the approved C5 value");
    let clock = Clock::capture();
    let ca = mk_ca(&clock, "ca-ac4");
    let (noisy, quiet) = (valid_leaf(&ca, &clock), valid_leaf(&ca, &clock));
    let node = listener(
        &clock,
        &ca,
        &[
            ("host_a".to_string(), &noisy),
            ("host_c".to_string(), &quiet),
        ],
        HandshakeLimits::default(),
        Arc::new(Sink::default()),
    )
    .await;
    let admission = node.transport.admission();

    let mut client = connect(&node, &ca, &noisy, &clock).await;
    for _ in 0..FRAME_STARTS_PER_PEER {
        assert_served(&mut client, "inside the per-peer budget").await;
    }
    assert!(node.sink.events().is_empty(), "admissions are not events");

    let (code, message) = nack(exchange(&mut client, JUNK).await);
    assert_eq!(
        (code, message.as_str()),
        (CODE_INTERNAL, "busy: frame_start_peer"),
        "the 101st start is a typed busy, not a decode result"
    );
    assert_eq!(
        admission.counters().count(AdmissionRefusal::FrameStartPeer),
        1
    );
    assert_eq!(
        admission.counters().count(AdmissionRefusal::FrameStartHost),
        0
    );
    assert_eq!(
        node.sink.events(),
        vec![admission_event(AdmissionRefusal::FrameStartPeer)]
    );
    assert_eq!(
        node.transport.intake_entered(),
        0,
        "no refused frame was decoded into intake"
    );

    // The connection stays open and keeps the one-frame-in-flight discipline; another peer is
    // keyed separately and is still served.
    let mut other = connect(&node, &ca, &quiet, &clock).await;
    assert_served(&mut other, "a different peer has its own budget").await;
}

/// Plant: same call as above, host arm: `rotation_limits.rs` `try_start_frame`, the
/// `FrameStartHost` branch removed. Four peers use exactly their own 100 each (400 on the host);
/// a fifth peer's FIRST frame is refused with the HOST reason.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_401st_frame_start_on_the_host_is_refused_whichever_peer_sends() {
    assert_eq!(
        FRAME_STARTS_PER_PEER * 4,
        FRAME_STARTS_PER_HOST,
        "the approved C5 values"
    );
    let clock = Clock::capture();
    let ca = mk_ca(&clock, "ca-ac4");
    let leaves: Vec<Leaf> = (0..5).map(|_| valid_leaf(&ca, &clock)).collect();
    let peers: Vec<(String, &Leaf)> = leaves
        .iter()
        .enumerate()
        .map(|(index, leaf)| (format!("host_p{index}"), leaf))
        .collect();
    let node = listener(
        &clock,
        &ca,
        &peers,
        HandshakeLimits::default(),
        Arc::new(Sink::default()),
    )
    .await;
    let admission = node.transport.admission();

    for leaf in &leaves[..4] {
        let mut client = connect(&node, &ca, leaf, &clock).await;
        for _ in 0..FRAME_STARTS_PER_PEER {
            assert_served(&mut client, "inside both budgets").await;
        }
    }
    assert!(node.sink.events().is_empty());

    let mut fifth = connect(&node, &ca, &leaves[4], &clock).await;
    let (code, message) = nack(exchange(&mut fifth, JUNK).await);
    assert_eq!(
        (code, message.as_str()),
        (CODE_INTERNAL, "busy: frame_start_host")
    );
    assert_eq!(
        admission.counters().count(AdmissionRefusal::FrameStartHost),
        1
    );
    assert_eq!(
        admission.counters().count(AdmissionRefusal::FrameStartPeer),
        0
    );
    assert_eq!(
        node.sink.events(),
        vec![admission_event(AdmissionRefusal::FrameStartHost)]
    );
}

/// The live-binding gate under the supported default (`peer_san = off`): a pin that stops binding
/// the negotiated leaf AFTER the handshake closes the connection at the next frame with no intake,
/// and the refusal is a NAMED, authenticated bucket of the real digest (the peer proved key
/// possession at the handshake), not the unattributed overflow.
///
/// Plant: `transport.rs` `serve_connection`, the `if !pin_still_binds(..)` guard made `if false &&
/// !pin_still_binds(..)` -> the second frame is decoded (a NACK comes back) and this goes red.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pin_that_stops_binding_closes_the_connection_and_is_a_named_authenticated_digest_bucket()
{
    let clock = Clock::capture();
    let ca = mk_ca(&clock, "ca-ac4");
    let peer = valid_leaf(&ca, &clock);
    let log_dir = tempfile::tempdir().expect("log dir");
    let log = Arc::new(
        TransparencyLogAdapter::open(&log_dir.path().join("tl.sqlite"), 0)
            .expect("real transparency log opens"),
    );
    let ledger = CohortTransparencyLogSink::new(Arc::clone(&log));
    let digest = Arc::new(PeerIdentityRefusalDigest::new(["host_a"], &log));
    let sink = Arc::new(Sink {
        events: Mutex::default(),
        digest: Some(Arc::clone(&digest)),
    });
    let node = listener(
        &clock,
        &ca,
        &[("host_a".to_string(), &peer)],
        HandshakeLimits::default(),
        sink,
    )
    .await;

    let mut client = connect(&node, &ca, &peer, &clock).await;
    assert_served(&mut client, "while the pin binds").await;
    assert!(node.sink.events().is_empty());

    // The peer restarted with another boot nonce: the store invalidates its pin (the production
    // store call the intake path makes). The established socket still holds the old leaf.
    let prior = node
        .transport
        .pins()
        .invalidate_if_boot_nonce_differs(&PeerId::new("host_a"), 99)
        .await
        .expect("the pin store invalidates");
    assert_eq!(prior, Some(1));

    assert!(
        exchange(&mut client, JUNK).await.is_none(),
        "the next frame on the established socket gets no response: the connection is closed"
    );
    assert_eq!(node.transport.intake_entered(), 0);
    assert_eq!(
        node.sink.events(),
        vec![RefusalEvent {
            side: RefusalSide::Listen,
            name: Some("host_a".to_string()),
            authenticated: true,
            source: Some(loopback()),
            class: RefusalClass::PeerIdentityUnverified,
        }],
        "named and authenticated: this is not a pre-auth claim"
    );

    // Real digest -> real SQLite, at an injected process time.
    assert!(!digest.flush_due_at(Duration::from_secs(59), &ledger));
    assert!(digest.flush_due_at(Duration::from_secs(60), &ledger));
    let rows = log
        .query_frames(FrameFilter {
            kind: Some(LogFrameKind::TelemetryEvent),
            intent: Some(PEER_IDENTITY_REFUSALS_INTENT.to_string()),
            ..Default::default()
        })
        .expect("the real log is queryable");
    assert_eq!(rows.len(), 1, "one digest row");
    let payload: serde_json::Value =
        serde_json::from_slice(&rows[0].payload_redacted).expect("digest payload is JSON");
    assert_eq!(
        payload,
        serde_json::json!({
            "v": 1,
            "from_ms": 0,
            "to_ms": 60_000,
            "direction": "listen",
            // [name, attribution = Authenticated, class = Unverified, count]
            "buckets": [["host_a", 2, 0, 1]],
            "overflow": [0, 0, 0, 0, 0, 0],
            "folded": 0,
            "suppressed": 0,
            "failed": 0,
            "saturated": false,
        })
    );
}
