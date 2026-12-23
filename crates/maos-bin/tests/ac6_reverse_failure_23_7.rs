#![cfg(feature = "network")]
#![forbid(unsafe_code)]
#![allow(dead_code)]

//! Story 23-7 — AC4/AC6 closing witnesses on production types.
//!
//! 1. `a_failed_reverse_push_is_survivable_isolated_and_visible_in_the_service_loop`: the daemon's
//!    own `DaemonService` loop, a real `CourierDriver`, a real `CohortManifestState` in `Ready`
//!    and a real `TcpA2ATransport` dial a reverse Push to a peer whose route closes every
//!    connection. The failure must end only that job: the process lives, the loop keeps ticking,
//!    the ticket is not requeued, another peer's job and the next NEW reverse Push are still
//!    dialed, and the failure is typed as a reverse failure (it never poisons Pull health, while a
//!    failed Pull does). This is the distinguishing witness for plant P19: a bounded, count-based
//!    observation instead of a 105 s daemon timeout.
//! 2. `a_sending_daemons_digest_reply_is_admitted_at_a_current_requester_over_its_own_ordinary_dial`:
//!    the positive complement of the sender witness in `self_leaf_rotation_23_7`. A real `maos`
//!    daemon, asked for a digest read, dials the correlated reply out by itself (an ORDINARY dial)
//!    and a requester that holds its CURRENT leaf admits and records it.
//! 3. `a_ca_verified_retired_leaf_is_a_typed_post_grace_dial_row_and_a_live_binding_loss_is_a_named_bucket`:
//!    daemon-composed, CA-verified. After a real promotion at Y, Y's own dial to the stale peer is
//!    refused with the typed post-grace class in Y's real ledger (the plan's missing "CA-verified
//!    post-grace dial join"), and an already established socket of that peer is closed at its next
//!    frame and shows up as a NAMED, authenticated bucket of Y's real refusal digest, under the
//!    supported default `peer_san = off`.
//!
//! PROOF BOUNDARY (ordinary daemon egress). No daemon-origin verb sends an ordinary application
//! frame on demand without a live Postgres collective store (`MAOS_CROSS_TEAM_SHARE_PEER`), and
//! none is added. The digest reply is the one ordinary dial a running daemon originates here.
//!
//! Nothing in this file asserts elapsed time. `eventually` and `never` are deadlines and bounded
//! observation windows; `never` windows are the intended negative controls and are named below.

#[path = "support/rotation_23_7.rs"]
mod rotation_23_7;
#[path = "support/rotation_daemon_14_2a.rs"]
mod rotation_daemon;

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use maos_a2a_core::router::A2APeerRouter;
use maos_a2a_core::{
    A2ATransport, CohortManifestGate, DigestReadPort, HandshakeRetryPolicy, PeerCertFingerprint,
    PeerId, COHORT_INTENT_DIGEST_READ,
};
use maos_a2a_tcp::{SanPolicy, TcpA2AConfig, TcpA2ATransport, TcpTimeouts, TransportOptions};
use maos_bin::cert_rotation::{
    CourierDriver, DaemonService, LocalLeafReconciler, RefusalDigestWriter, TokioGraceTimer,
};
use maos_cohort::rotation_courier::{CourierKind, FAILURE_COOLDOWN};
use maos_cohort::{
    BootPolicy, CohortDigestDistributor, CohortDistributor, CohortManifestState,
    InMemoryApplyAuditSink, InMemoryCohortAuditSink, ManifestPhase, PinnedAuthorityKeys,
};
use maos_domain::frame::FrameAddress;
use maos_spirit_abi::identity::{HostId, SpiritId};
use rotation_23_7::*;
use rotation_daemon::{mint_identity, peer_config, Identity};
use tokio_util::sync::CancellationToken;

/// Single retry attempt: one dial is one accepted connection, so counts are exact.
fn one_attempt() -> HandshakeRetryPolicy {
    HandshakeRetryPolicy {
        backoff_ms: Vec::new(),
        jitter_pct: 0,
        max_attempts: 1,
    }
}

fn scratch(tag: &str) -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix(&format!("maos-23-7-{tag}-"))
        .tempdir()
        .expect("scratch dir")
}

fn config_for(own: &Identity, pins: &[(&str, &PeerCertFingerprint, u64)]) -> TcpA2AConfig {
    let pins: Vec<String> = pins
        .iter()
        .map(|(name, fingerprint, nonce)| {
            format!(
                "{{ peer_id = '{name}', fingerprint = {{ algo = 'sha256', hex = '{}' }}, boot_nonce = {nonce} }}",
                fingerprint.hex
            )
        })
        .collect();
    toml::from_str(&format!(
        "listen_addr = '127.0.0.1:0'\nown_cert_chain = '{}'\nown_private_key = '{}'\nhandshake_timeout = 5\npeer_pins = [{}]\n",
        own.cert_path.display(),
        own.key_path.display(),
        pins.join(", ")
    ))
    .expect("endpoint config")
}

fn from_address(host: &str) -> FrameAddress {
    FrameAddress {
        spirit_id: SpiritId::from("orchestrator"),
        host_id: Some(HostId(host.to_string())),
        role: None,
    }
}

// ───────────────────── 1. a failed reverse Push is survivable and typed ─────────────────────

/// Plants (each turns this red; run with `-p maos-bin --features network --test
/// ac6_reverse_failure_23_7`):
/// * P19 — `cert_rotation.rs` `note_failure`: end the process (or panic) when a ReversePush
///   fails. The first reverse failure kills the test process (the harness reports the binary as
///   failed at once), or the loop dies and the second Push is never dialed.
/// * `note_failure` loses its `if matches!(job.kind(), CourierKind::ReversePush) { return; }`
///   guard (the `if` made `if false`): a reverse failure poisons Pull health and the `host-b`
///   assertion goes red.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_reverse_push_is_survivable_isolated_and_visible_in_the_service_loop() {
    let root = scratch("ac6-reverse");
    let dir = root.path();
    let own = mint_identity(dir, "host-a");
    let fb = mint_identity(dir, "host-b").fingerprint;
    let fc = mint_identity(dir, "host-c").fingerprint;
    // Routes that accept and close at once: a refused dial, counted exactly.
    let (relay_b, relay_c) = (Relay::new(), Relay::new());
    for relay in [&relay_b, &relay_c] {
        relay.sever(true);
        relay.point_at(1);
    }

    let signed = manifest(
        1,
        LEASE_SECS,
        &[
            ("host-a", &own.fingerprint),
            ("host-b", &fb),
            ("host-c", &fc),
        ],
    );
    let state = Arc::new(
        CohortManifestState::load(
            HostId("host-a".into()),
            &signed,
            PinnedAuthorityKeys::from_keys(vec![authority().verifying_key()])
                .expect("pinned authority"),
            Arc::new(InMemoryCohortAuditSink::default()),
        )
        .expect("manifest loads"),
    );
    let tcp = config_for(&own, &[("host-b", &fb, 11), ("host-c", &fc, 12)]);
    let pin_store = Arc::new(
        maos_persistence::FilePinStore::open(&dir.join("pins.json")).expect("durable pin file"),
    );
    let gate: Arc<dyn CohortManifestGate> = state.clone();
    let transport = Arc::new(
        TcpA2ATransport::bind_with_options(
            tcp.clone(),
            vec![
                peer_config("host-b", &relay_b.endpoint(), &fb),
                peer_config("host-c", &relay_c.endpoint(), &fc),
            ],
            77,
            TcpTimeouts::production(Duration::from_secs(5)),
            one_attempt(),
            None,
            None,
            Some(gate),
            None,
            None,
            None,
            None,
            None,
            Some(pin_store),
            TransportOptions {
                arbiter: Some(
                    state.clone() as Arc<dyn maos_a2a_core::cohort::CohortAdmissionArbiter>
                ),
                authority: Some(state.authority()),
                local_peer_id: Some(PeerId::new("host-a")),
                ..Default::default()
            },
        )
        .await
        .map(|transport| {
            transport.with_outbound(maos_domain::outbound::fixture::private_stream_policy())
        })
        .expect("the daemon's transport binds"),
    );
    state
        .install_apply_audit(Arc::new(InMemoryApplyAuditSink::default()))
        .expect("apply audit installs once");
    state
        .install_cert_rotation(
            transport.pins(),
            transport.core(),
            Arc::new(TokioGraceTimer),
            maos_cohort::cold_deployment_t_grace(),
        )
        .expect("rotation installs");
    assert_eq!(
        state.boot_admit(BootPolicy::Fresh).expect("boot admission"),
        ManifestPhase::Ready,
        "the state is Ready before the service starts, exactly as in production"
    );

    let router: Arc<dyn A2APeerRouter> = transport.clone();
    let distributor = Arc::new(CohortDistributor::new(
        state.clone(),
        router.clone(),
        from_address("host-a"),
    ));
    let digest_distributor = Arc::new(CohortDigestDistributor::new(
        state.clone(),
        router,
        from_address("host-a"),
    ));
    let health = Arc::new(Mutex::new(BTreeMap::<String, String>::new()));
    // Only host-c is a scheduled-Pull peer: its boot Pull fails and shows up as Pull health, the
    // contrast for host-b's reverse failure, which must not.
    let driver = Arc::new(CourierDriver::new(
        state.clone(),
        transport.clone(),
        distributor,
        vec![HostId("host-c".into())],
        health.clone(),
    ));
    let log = Arc::new(
        maos_iac::TransparencyLogAdapter::open(&dir.join("transparency.sqlite"), 0)
            .expect("ledger opens"),
    );
    let service = DaemonService {
        state: state.clone(),
        driver,
        reconciler: Arc::new(LocalLeafReconciler::new(
            state.clone(),
            transport.clone(),
            &tcp,
            SanPolicy::Off,
        )),
        digest_writer: Arc::new(RefusalDigestWriter::new(["host-b", "host-c"], &log)),
        digest_distributor,
        digest_summary: maos_cohort::DigestSummary::default(),
    };
    let cancel = CancellationToken::new();
    let service = tokio::spawn(service.run(cancel.clone()));

    // The failed PULL is visible as health; it is the control for the reverse case below.
    let pull_error = eventually("host-c's boot Pull fails and is recorded", BUDGET, || {
        health.lock().expect("health").get("host-c").cloned()
    })
    .await;
    assert!(!pull_error.is_empty());

    // A verified Pull from host-b reserved a reverse Push for it (the seam `pump` also uses).
    let host_b = HostId("host-b".into());
    let idle = || state.courier().active_len() == 0 && state.courier().pending_len() == 0;
    state
        .courier()
        .admit(&host_b, CourierKind::ReversePush, &*state, Instant::now())
        .expect("a reverse Push to a signed, routed peer is admitted");
    eventually("the reverse Push is dialed once", BUDGET, || {
        (relay_b.accepted() == 1).then_some(())
    })
    .await;
    eventually("the failed job releases its slot", BUDGET, || {
        idle().then_some(())
    })
    .await;

    // Survivable: the loop and the process are alive, and the failure is typed as a reverse one.
    assert!(
        !service.is_finished(),
        "a refused reverse Push ends no service"
    );
    assert!(
        !health.lock().expect("health").contains_key("host-b"),
        "a reverse Push failure is not Pull health (it is logged, and the peer's NEXT Pull recovers)"
    );

    // Never requeued: one dial, however many 10 ms ticks follow, across the whole cooldown.
    // (Intended bounded negative control.)
    never(
        "the failed reverse Push is redialed without a new ticket",
        FAILURE_COOLDOWN * 3,
        || (relay_b.accepted() != 1).then(|| relay_b.accepted()),
    )
    .await;
    assert_eq!(state.courier().pending_len(), 0);

    // Isolated and recoverable: another peer's job runs while host-b is failing, and a NEW
    // reverse Push to host-b (after the next admitted Pull) is dialed afresh.
    let host_c = HostId("host-c".into());
    let c_before = relay_c.accepted();
    state
        .courier()
        .admit(&host_c, CourierKind::ReversePush, &*state, Instant::now())
        .expect("host-c is admitted independently");
    state
        .courier()
        .admit(&host_b, CourierKind::ReversePush, &*state, Instant::now())
        .expect("a new reverse Push to host-b is admitted");
    eventually("host-b's new reverse Push is dialed", BUDGET, || {
        (relay_b.accepted() == 2).then_some(())
    })
    .await;
    eventually("host-c's reverse Push is dialed", BUDGET, || {
        (relay_c.accepted() > c_before).then_some(())
    })
    .await;
    eventually("both jobs release their slots", BUDGET, || {
        idle().then_some(())
    })
    .await;
    assert!(!service.is_finished());

    // The service ends cleanly on cancel, as in a controlled stop.
    cancel.cancel();
    tokio::time::timeout(BUDGET, service)
        .await
        .expect("the service stops on cancel")
        .expect("the service task joins")
        .expect("the service returns Ok");
}

const BUDGET: Duration = Duration::from_secs(30);

// ───────────── 2. a sending daemon's own ordinary egress, admitted at a current peer ─────────────

const SENDER_INTENTS: [&str; 2] = ["readonly", COHORT_INTENT_DIGEST_READ];
const SENDER_LEASE_SECS: u64 = 3600;
const NS: u64 = 6101;
const NR: u64 = 6102;

/// Plants: `cert_rotation.rs` `DigestReplyPump::pump` returning before spawning the pass (S never
/// replies), or `digest.rs` `service_pending_replies_report` never dialing: the summary never
/// reaches the requester and the wait times out. The negative twin, where R presents a RETIRED
/// leaf, is `self_leaf_rotation_23_7::t_23_7_a_sending_daemons_ordinary_dial_to_a_rotated_peer_is_refused_journaled_and_budgeted`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sending_daemons_digest_reply_is_admitted_at_a_current_requester_over_its_own_ordinary_dial(
) {
    let root = scratch("ac6-egress");
    let (s_dir, r_dir) = (root.path().join("host-s"), root.path().join("host-r"));
    std::fs::create_dir_all(&s_dir).expect("S dir");
    std::fs::create_dir_all(&r_dir).expect("R dir");
    let s_id = mint_identity(&s_dir, "host-s");
    let r_id = mint_identity(&r_dir, "host-r");
    let (relay_s, relay_r) = (Relay::new(), Relay::new());
    let text = manifest_with_intents(
        1,
        SENDER_LEASE_SECS,
        &[("host-s", &s_id.fingerprint), ("host-r", &r_id.fingerprint)],
        &SENDER_INTENTS,
    );

    // R is a requester that currently holds its declared leaf, listening and recording replies.
    let r_state = Arc::new(
        CohortManifestState::load(
            HostId("host-r".into()),
            &text,
            PinnedAuthorityKeys::from_keys(vec![authority().verifying_key()])
                .expect("pinned authority"),
            Arc::new(InMemoryCohortAuditSink::default()),
        )
        .expect("R loads its manifest"),
    );
    let mut peer = peer_config("host-s", &relay_s.endpoint(), &s_id.fingerprint);
    for list in [
        &mut peer.allowlists.send_allowlist,
        &mut peer.allowlists.accept_allowlist,
    ] {
        list.push(maos_domain::invariants::i8::A2AIntent::new(
            COHORT_INTENT_DIGEST_READ,
        ));
    }
    let gate: Arc<dyn CohortManifestGate> = r_state.clone();
    let port: Arc<dyn DigestReadPort> = r_state.clone();
    let r_transport = Arc::new(
        TcpA2ATransport::bind_with_options(
            config_for(&r_id, &[("host-s", &s_id.fingerprint, NS)]),
            vec![peer],
            NR,
            TcpTimeouts::production(Duration::from_secs(5)),
            one_attempt(),
            None,
            None,
            Some(gate),
            None,
            Some(port),
            None,
            None,
            None,
            None,
            TransportOptions::default(),
        )
        .await
        .map(|transport| {
            transport.with_outbound(maos_domain::outbound::fixture::private_stream_policy())
        })
        .expect("R binds"),
    );
    relay_r.point_at(r_transport.local_addr().expect("R listens").port());

    // S is a real daemon that pins R's current leaf and routes replies to R's relay.
    let s_config = write_host_with_intents(
        &HostCfg {
            name: "host-s",
            dir: &s_dir,
            own: &s_id,
            manifest: &text,
            peers: vec![PeerCfg {
                name: "host-r",
                endpoint: relay_r.endpoint(),
                declared: &r_id.fingerprint,
                pinned: &r_id.fingerprint,
                nonce: NR,
            }],
        },
        &SENDER_INTENTS,
    );
    let mut daemon_s = boot_ok("host-s", &s_dir, &s_config, NS);
    relay_s.point_at(daemon_s.a2a_port);

    // The production requester asks; retries only absorb S's lease/phase settling.
    let router: Arc<dyn A2APeerRouter> = r_transport.clone();
    let requester = CohortDigestDistributor::new(r_state.clone(), router, from_address("host-r"));
    let host_s = HostId("host-s".into());
    let deadline = Instant::now() + TICK_BUDGET;
    let request_id = loop {
        match requester
            .request_read(&host_s, maos_cohort::DIGEST_DAILY_SCOPE)
            .await
        {
            Ok(id) => break id,
            Err(error) if Instant::now() >= deadline => {
                panic!("S never admitted the digest request within {TICK_BUDGET:?}: {error}")
            }
            Err(_) => tokio::time::sleep(Duration::from_secs(1)).await,
        }
    };

    // S's own service loop dials the correlated reply out (ordinary dial); R's current leaf,
    // pin and boot nonce admit it and R's state records the summary for THAT request.
    eventually(
        "R records S's correlated reply for the request it sent",
        TICK_BUDGET,
        || r_state.digest_summary(&host_s, &request_id),
    )
    .await;
    assert!(
        relay_r.accepted() >= 1,
        "the reply reached R's route as a dial from S"
    );
    assert!(daemon_s.alive());
    let log = daemon_s.log();
    assert!(
        !log.contains("cohort digest reply service failed")
            && !log.contains("cohort digest reply to host-r abandoned"),
        "a delivered reply is neither a failure nor an abandonment"
    );
}

// ───────────── 3. CA-verified post-grace dial join and a named digest bucket, in daemons ─────────────

struct Ca {
    cert: rcgen::Certificate,
    key: rcgen::KeyPair,
    pem: PathBuf,
}

fn mint_ca(dir: &Path) -> Ca {
    let key = rcgen::KeyPair::generate().expect("ca keypair");
    let mut params = rcgen::CertificateParams::new(vec!["ac6-ca".to_string()]).expect("ca params");
    params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    let cert = params.self_signed(&key).expect("ca self-signed");
    let pem = dir.join("ca.pem");
    std::fs::write(&pem, cert.pem()).expect("write ca pem");
    Ca { cert, key, pem }
}

/// A leaf issued by `ca` (validity: rcgen's default wide window, so the daemon's real clock is
/// inside it). Same file layout as `mint_identity`.
fn mint_ca_identity(dir: &Path, tag: &str, ca: &Ca) -> Identity {
    let key = rcgen::KeyPair::generate().expect("leaf keypair");
    let params = rcgen::CertificateParams::new(vec!["127.0.0.1".to_string()]).expect("leaf params");
    let cert = params
        .signed_by(&key, &ca.cert, &ca.key)
        .expect("leaf signed by the CA");
    let cert_path = dir.join(format!("{tag}.cert.pem"));
    let key_path = dir.join(format!("{tag}.key.pem"));
    std::fs::write(&cert_path, cert.pem()).expect("write cert pem");
    std::fs::write(&key_path, key.serialize_pem()).expect("write key pem");
    Identity {
        cert_path,
        key_path,
        fingerprint: PeerCertFingerprint::from_cert_der(cert.der().as_ref()),
    }
}

struct Host {
    name: &'static str,
    dir: PathBuf,
    id: Identity,
    relay: Relay,
}

fn ca_host(root: &Path, name: &'static str, ca: &Ca) -> Host {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).expect("host dir");
    Host {
        name,
        id: mint_ca_identity(&dir, name, ca),
        relay: Relay::new(),
        dir,
    }
}

fn peer<'a>(
    host: &'a Host,
    declared: &'a PeerCertFingerprint,
    pinned: &'a PeerCertFingerprint,
    nonce: u64,
) -> PeerCfg<'a> {
    PeerCfg {
        name: host.name,
        endpoint: host.relay.endpoint(),
        declared,
        pinned,
        nonce,
    }
}

/// `write_host` plus the one extra key this story's CA legs need: `[tcp] ca_roots`.
fn start_trusting(
    host: &Host,
    own: &Identity,
    manifest: &str,
    peers: Vec<PeerCfg<'_>>,
    nonce: u64,
    ca: &Ca,
) -> Daemon {
    let config = write_host(&HostCfg {
        name: host.name,
        dir: &host.dir,
        own,
        manifest,
        peers,
    });
    let text = std::fs::read_to_string(&config).expect("read daemon config");
    let patched = text.replacen(
        "[tcp]\n",
        &format!("[tcp]\nca_roots = '{}'\n", ca.pem.display()),
        1,
    );
    assert_ne!(text, patched, "the [tcp] table takes a ca_roots key");
    std::fs::write(&config, patched).expect("write daemon config");
    let daemon = boot_ok(host.name, &host.dir, &config, nonce);
    host.relay.point_at(daemon.a2a_port);
    daemon
}

/// A client that completes mTLS as `client` (accepting any server certificate: the server's
/// verdict on OUR leaf is what is under test) and keeps the socket.
struct Held {
    tls: rustls::StreamOwned<rustls::ClientConnection, TcpStream>,
}

#[derive(Debug)]
struct AcceptAnyServer(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for AcceptAnyServer {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

fn hold(port: u16, client: &Identity) -> Held {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let certs = maos_a2a_tcp::load_certs(&client.cert_path).expect("client chain");
    let key = maos_a2a_tcp::load_private_key(&client.key_path).expect("client key");
    let config = rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .expect("protocol versions")
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AcceptAnyServer(provider)))
        .with_client_auth_cert(certs, key)
        .expect("client auth");
    let name =
        rustls::pki_types::ServerName::IpAddress(std::net::IpAddr::from([127, 0, 0, 1]).into());
    let mut connection =
        rustls::ClientConnection::new(Arc::new(config), name).expect("client connection");
    let mut tcp =
        TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(5))
            .expect("tcp connect");
    tcp.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("read timeout");
    while connection.is_handshaking() {
        connection
            .complete_io(&mut tcp)
            .expect("the mTLS handshake completes");
    }
    Held {
        tls: rustls::StreamOwned::new(connection, tcp),
    }
}

impl Held {
    /// One length-delimited junk frame. Returns whether the listener CLOSED the connection
    /// without answering (clean EOF or a reset). A decoded answer, or a read that merely timed
    /// out, is "still open".
    fn frame_gets_the_connection_closed(&mut self) -> bool {
        let body = b"{}";
        let sent = self
            .tls
            .write_all(&(body.len() as u32).to_be_bytes())
            .and_then(|()| self.tls.write_all(body))
            .and_then(|()| self.tls.flush());
        if sent.is_err() {
            return true;
        }
        let mut buffer = [0u8; 256];
        match self.tls.read(&mut buffer) {
            Ok(0) => true,
            Ok(_) => false,
            Err(error) => !matches!(
                error.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ),
        }
    }
}

/// Plants (each turns this red):
/// * P6/P5 — `transport.rs` `classify_refusal`: the post-grace guard never typed / always typed:
///   Y's dial row carries `peer_identity_unverified`, not `cert_post_grace_reject`.
/// * P7 — `transport.rs` dial journaling condition `Some(_) => false`: no dial row at all.
/// * Live binding — `transport.rs` `serve_connection` `if !pin_still_binds(..)` made `if false &&
///   ..`: the held socket is answered (a decoded NACK), so `frame_gets_the_connection_closed` is
///   false; with the digest sink removed (P13) the named bucket never appears.
/// * Digest attribution — `cert_rotation.rs` `RefusalDigestAdapter::record`: `(Some(_), true)` mapped
///   to `Unknown`: the bucket is unnamed and the named-bucket wait times out.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_ca_verified_retired_leaf_is_a_typed_post_grace_dial_row_and_a_live_binding_loss_is_a_named_bucket(
) {
    let root = scratch("ac6-ca");
    let ca = mint_ca(root.path());
    let (a, y, p) = (
        ca_host(root.path(), "host-a", &ca),
        ca_host(root.path(), "host-y", &ca),
        ca_host(root.path(), "host-p", &ca),
    );
    let p_new = mint_ca_identity(&p.dir, "host-p-next", &ca);
    let (na, ny, np_old) = (7001, 7002, 7003);
    let (fa, fy, fp0, fp1) = (
        &a.id.fingerprint,
        &y.id.fingerprint,
        &p.id.fingerprint,
        &p_new.fingerprint,
    );
    let signed = |version, p_fp: &PeerCertFingerprint| {
        manifest(
            version,
            LEASE_SECS,
            &[("host-a", fa), ("host-y", fy), ("host-p", p_fp)],
        )
    };
    let (v1, v2) = (signed(1, fp0), signed(2, fp1));

    // A already declares P's new leaf; Y still pins P's old one and learns the rotation from A.
    let _daemon_a = start_trusting(
        &a,
        &a.id,
        &v2,
        vec![peer(&y, fy, fy, ny), peer(&p, fp1, fp1, np_old)],
        na,
        &ca,
    );
    let mut daemon_y = start_trusting(
        &y,
        &y.id,
        &v1,
        vec![peer(&a, fa, fa, na), peer(&p, fp0, fp0, np_old)],
        ny,
        &ca,
    );
    eventually(
        "Y opens P's window from A's reverse Push",
        TICK_BUDGET,
        || daemon_y.window_for("host-p"),
    )
    .await;

    // P's old leaf is still admitted during the window: open one real mTLS socket NOW and keep it.
    // It is idle for at most one grace window, far below the listener's intake timeout.
    let mut held = hold(daemon_y.a2a_port, &p.id);

    let g = maos_cohort::cold_deployment_t_grace() + Duration::from_secs((LEASE_SECS + 1) / 2);
    eventually(
        "Y promotes P's new leaf",
        g + Duration::from_secs(60),
        || {
            Some(daemon_y.pin_row("host-p")).filter(|row| {
                row["fingerprint"] == fp1.wire() && row["generation"].as_u64() >= Some(1)
            })
        },
    )
    .await;

    // The established socket carried P's RETIRED leaf. Its next frame is not decoded: the live pin
    // no longer binds that leaf to P, so the listener closes the connection.
    assert!(
        held.frame_gets_the_connection_closed(),
        "the established socket of a promoted-away leaf is closed at its next frame"
    );

    // Negative control: no post-grace dial row exists before the retired leaf is dialed.
    let post_grace_rows = |daemon: &Daemon| -> Vec<(String, String, String)> {
        daemon
            .rupture_rows()
            .into_iter()
            .filter(|(_, direction, payload)| {
                direction == "dial@host-p" && payload.contains("cert_post_grace_reject")
            })
            .collect()
    };
    assert!(post_grace_rows(&daemon_y).is_empty());

    // P comes back serving the retired leaf (it missed the rotation). Y's own next Pull to P is a
    // CA-verified chain, a known subject and a committed promotion: the typed post-grace class.
    let mut stale_p = start_trusting(&p, &p.id, &v1, vec![peer(&y, fy, fy, ny)], np_old, &ca);
    let rows = eventually(
        "Y journals its own dial to the stale peer as a post-grace reject",
        TICK_BUDGET + Duration::from_secs(30),
        || Some(post_grace_rows(&daemon_y)).filter(|rows| !rows.is_empty()),
    )
    .await;
    assert!(
        rows.iter().all(|(intent, _, payload)| {
            intent == maos_cohort::PEER_IDENTITY_REFUSAL_INTENT
                && !payload.contains("peer_identity_unverified")
        }),
        "the dial row is the typed post-grace reason, not the flat one: {rows:?}"
    );
    let pin = daemon_y.pin_row("host-p");
    assert_eq!(pin["fingerprint"], fp1.wire(), "Y's pin is untouched");
    assert!(pin["invalidated"].is_null());
    assert!(
        daemon_y.pending_for("host-p").is_none(),
        "a TLS refusal creates no pending re-pin"
    );
    assert!(daemon_y.alive() && stale_p.alive());

    // The live-binding refusal is a NAMED, authenticated bucket of Y's real digest. The first
    // flush is due a minute after boot; the wait is a deadline, not an assertion about time.
    let digest_intent = "cohort:peer-identity-refusals";
    let bucket = eventually(
        "Y's digest names host-p as an authenticated live-binding refusal",
        Duration::from_secs(200),
        || {
            daemon_y
                .audit_rows(digest_intent)
                .into_iter()
                .filter_map(|row| serde_json::from_str::<serde_json::Value>(&row).ok())
                .filter(|row| row["direction"] == "listen")
                .find_map(|row| {
                    row["buckets"].as_array().and_then(|buckets| {
                        buckets
                            .iter()
                            .find(|bucket| {
                                bucket[0] == "host-p"
                                    && bucket[1] == 2
                                    && bucket[2] == 0
                                    && bucket[3].as_u64() >= Some(1)
                            })
                            .cloned()
                    })
                })
        },
    )
    .await;
    assert_eq!(bucket[0], "host-p");
    stale_p.stop();
    daemon_y.stop();
    let image = daemon_y.durable_image();
    assert!(image.record("host-p").promoted, "durable promotion at Y");
}
