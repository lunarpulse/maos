#![cfg(feature = "network")]
#![forbid(unsafe_code)]
#![allow(dead_code)]

//! Story 23-7 (C5) — the per-destination ORDINARY dial budget, witnessed at its real call site:
//! the production `TcpA2ATransport::route_outbound_observed` charges it before every physical
//! start, so start 101 inside the window creates NO socket. The target is a plain listener that
//! records the peer port of every accepted connection; ordering is proved by a sentinel connection
//! (the accept queue is FIFO) whose position in that record is checked, not by waiting. A budget removed from the call site passes the limiter's unit test but
//! fails here.

#[path = "support/rotation_23_7.rs"]
mod rotation_23_7;
#[path = "support/rotation_daemon_14_2a.rs"]
mod rotation_daemon;

use std::net::{TcpListener, TcpStream};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rotation_23_7::{manifest, AppDriver, Wire, LEASE_SECS};
use rotation_daemon::mint_identity;

const WAIT: Duration = Duration::from_secs(30);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_hundred_and_first_ordinary_dial_start_to_one_destination_opens_no_socket() {
    let dir = tempfile::Builder::new()
        .prefix("maos-23-7-budget-")
        .tempdir()
        .expect("scratch dir");
    let me = mint_identity(dir.path(), "me");
    let them = mint_identity(dir.path(), "them");
    let signed = manifest(
        1,
        LEASE_SECS,
        &[
            ("host-me", &me.fingerprint),
            ("host-them", &them.fingerprint),
        ],
    );

    // A plain TCP target: it accepts and closes at once, so every started dial fails its handshake.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind target");
    let port = listener.local_addr().expect("addr").port();
    // Peer port of every connection, in accept order. The sentinel is a raw connect by the test (not
    // through the transport, so it is outside the budget); its position in this record is the
    // number of connections accepted before it.
    let accepted_ports: Arc<Mutex<Vec<u16>>> = Arc::new(Mutex::new(Vec::new()));
    {
        let accepted_ports = Arc::clone(&accepted_ports);
        thread::spawn(move || {
            for incoming in listener.incoming() {
                let Ok(stream) = incoming else { continue };
                if let Ok(peer) = stream.peer_addr() {
                    accepted_ports.lock().expect("ports").push(peer.port());
                }
            }
        });
    }

    let driver = AppDriver::for_host("host-me", 7001, &me, &signed);
    let to = Wire {
        name: "host-them".to_string(),
        endpoint: format!("tls://127.0.0.1:{port}"),
        fingerprint: &them.fingerprint,
        nonce: 7002,
    };
    let cap = maos_a2a_tcp::rotation_limits::DIAL_STARTS_PER_DESTINATION as usize;
    let outcomes = tokio::time::timeout(WAIT * 4, driver.send_many(&to, cap + 1))
        .await
        .expect("every attempt returns within its bound");
    assert_eq!(outcomes.len(), cap + 1);

    // Everything the listener will ever accept is already queued before the sentinel.
    let sentinel = TcpStream::connect(("127.0.0.1", port)).expect("sentinel connects");
    let sentinel_port = sentinel.local_addr().expect("sentinel addr").port();
    let deadline = Instant::now() + WAIT;
    let position = loop {
        let ports = accepted_ports.lock().expect("ports");
        if let Some(position) = ports.iter().position(|seen| *seen == sentinel_port) {
            break position;
        }
        drop(ports);
        assert!(Instant::now() < deadline, "the sentinel was never accepted");
        thread::sleep(Duration::from_millis(20));
    };

    for (index, outcome) in outcomes.iter().take(cap).enumerate() {
        let error = outcome
            .as_ref()
            .expect_err("a plain listener never completes a TLS exchange");
        assert!(
            !error.to_string().contains("dial start refused"),
            "start {index} is inside the budget: {error}"
        );
    }
    let refusal = outcomes[cap]
        .as_ref()
        .expect_err("the start over the budget is refused")
        .to_string();
    assert!(
        refusal.contains("dial start refused for destination host-them"),
        "{refusal}"
    );
    assert_eq!(
        position, cap,
        "{cap} budgeted starts were accepted before the sentinel: the refused start opened no socket"
    );
}

// Fails if a courier start that meets a pin-lifecycle writer mid-transition is cancelled instead of
// re-tried: a cancelled courier ticket is never requeued, so the one Pull or reverse Push that
// mattered would be lost for a whole interval (W1's "Y records the refused ReversePush").
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_courier_start_waits_out_a_pin_writer_instead_of_being_cancelled() {
    let dir = tempfile::Builder::new()
        .prefix("maos-23-7-fence-")
        .tempdir()
        .expect("scratch dir");
    let me = mint_identity(dir.path(), "me");
    let them = mint_identity(dir.path(), "them");
    let signed = manifest(
        1,
        LEASE_SECS,
        &[
            ("host-me", &me.fingerprint),
            ("host-them", &them.fingerprint),
        ],
    );
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind target");
    let port = listener.local_addr().expect("addr").port();
    let accepted = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    {
        let accepted = Arc::clone(&accepted);
        thread::spawn(move || {
            for incoming in listener.incoming() {
                if incoming.is_ok() {
                    accepted.fetch_add(1, Ordering::SeqCst);
                }
            }
        });
    }
    let driver = AppDriver::for_host("host-me", 7001, &me, &signed);
    let to = Wire {
        name: "host-them".to_string(),
        endpoint: format!("tls://127.0.0.1:{port}"),
        fingerprint: &them.fingerprint,
        nonce: 7002,
    };
    let transport = driver.transport_for(&to).await;
    let slot = transport
        .admission()
        .try_acquire_courier(&maos_a2a_core::PeerId::new("host-them"))
        .expect("a courier slot");

    // A writer holds the stable-pin fence for a while, as a pin write with an fsync does.
    let pins = transport.pins();
    let (held_tx, held_rx) = std::sync::mpsc::channel();
    let writer = thread::spawn(move || {
        pins.try_with_stable_pin_transitions(|| {
            held_tx.send(()).expect("signal held");
            thread::sleep(Duration::from_millis(150));
        })
        .expect("the writer takes the fence");
    });
    held_rx
        .recv_timeout(WAIT)
        .expect("the fence is held before the dial starts");

    let frame = driver.ordinary_frame(&to);
    let outcome = tokio::time::timeout(
        WAIT,
        transport.route_courier_outbound(
            slot,
            frame,
            &maos_spirit_abi::identity::HostId("host-them".into()),
            &|| Ok(()),
        ),
    )
    .await
    .expect("the courier dial returns within its bound");
    writer.join().expect("writer thread");

    let error = outcome
        .result
        .expect_err("a plain listener never completes TLS");
    assert!(
        !matches!(
            error,
            maos_a2a_core::A2AError::CohortAdmissionRefused { .. }
        ),
        "the start must outlast the fence, not be refused Busy: {error}"
    );
    let deadline = Instant::now() + WAIT;
    while accepted.load(Ordering::SeqCst) == 0 {
        assert!(
            Instant::now() < deadline,
            "the dial never reached the listener"
        );
        thread::sleep(Duration::from_millis(20));
    }
}
