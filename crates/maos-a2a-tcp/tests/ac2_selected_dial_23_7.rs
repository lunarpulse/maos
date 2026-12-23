//! Story 23.7 (revision 3 §1.4, AC2(d)) — a real framed-TLS proof that a dial keeps the identity
//! generation it SELECTED, across a publication that lands before its handshake.
//!
//! Two real transports over real mTLS loopback. The dialer (`host_a`) is bound to an admission
//! authority, exactly as the daemon binds it, so the only way to move its serving identity is
//! `prepare_identity` + `publish_identity` with a permit minted by that authority's mint. The
//! listener (`host_b`) pins ONLY the dialer's old leaf, so its own verifier tells the two leaves
//! apart on the wire: an old-leaf handshake is admitted and framed, a new-leaf handshake is not.
//!
//! The selected dial is held inside the Send seam (the declaration gate, called from
//! `prepare_outbound_authorized`): after generation selection and before the dial's TLS client
//! config is built and before any socket start.
//! The publication lands while the dial is held. Nothing is slept and no elapsed time is
//! asserted; every wait is a bounded channel receive.
//!
//! Plants (each isolated, reverted after use):
//! * `route_inner` builds the dial's TLS config from `self.identity.current()` instead of the
//!   selected `generation`: the held dial then presents the NEW leaf, the listener refuses it,
//!   and `the_selected_dial_keeps_its_generation_across_a_publication` fails at the first
//!   assertion that the held dial's frame was admitted.
//! * `route_inner` reports the latest generation in `DialGeneration` instead of the selected one:
//!   the same test fails at the `generation` equality.
//! * `prepare_outbound_authorized` is handed the process-global leaf instead of the selected one:
//!   the declaration probe sees the new fingerprint for the held dial and fails.

mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use maos_a2a_core::router::A2ATransport;
use maos_a2a_core::{
    A2AError, AdmissionAuthority, CohortConsentSeam, CohortConsentVerdict, CohortManifestGate,
    CohortReissueDisposition, CohortReissueRejection, PeerCertFingerprint, PeerId,
};
use maos_a2a_tcp::{DialGeneration, TcpA2ATransport, TcpTimeouts, TransportOptions};
use maos_domain::frame::IacFrame;
use maos_domain::invariants::i1::IntentClass;
use maos_spirit_abi::identity::HostId;
use support::*;

const A_NONCE: u64 = 7;
const B_NONCE: u64 = 11;
/// A deadline for a channel receive, never an assertion about elapsed time.
const WAIT: Duration = Duration::from_secs(20);

/// Records the endpoint fingerprint each Send-seam team declaration is asked about, i.e. which
/// leaf the dial's declaration comparison was bound to.
#[derive(Default)]
struct DeclarationProbe {
    seen: Mutex<Vec<Option<PeerCertFingerprint>>>,
    /// One-shot hold taken by the FIRST declaration judgement after it is armed: it signals
    /// `entered`, then blocks until `release` (bounded). The Send seam runs inside
    /// `prepare_outbound_authorized`, i.e. after generation selection and BEFORE the dial's
    /// TLS client config is built, so a publication landing here is seen by that build.
    entered: Mutex<Option<std::sync::mpsc::Sender<()>>>,
    release: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl CohortManifestGate for DeclarationProbe {
    fn consent_decision(
        &self,
        _seam: CohortConsentSeam,
        _counterparty: &HostId,
        _acting_role: Option<&str>,
        _intent: &str,
        _sender_manifest_version: Option<u64>,
    ) -> CohortConsentVerdict {
        CohortConsentVerdict::Defer
    }

    fn apply_reissue(
        &self,
        _verified_peer: &HostId,
        _peer_boot_nonce: u64,
        _frame: &IacFrame,
    ) -> Result<CohortReissueDisposition, CohortReissueRejection> {
        unreachable!("an ordinary send never applies a reissue")
    }

    fn consent_and_team(
        &self,
        _seam: CohortConsentSeam,
        _counterparty: &HostId,
        endpoint_fingerprint: Option<&PeerCertFingerprint>,
        _acting_role: Option<&str>,
        _intent: &str,
        _sender_manifest_version: Option<u64>,
    ) -> (CohortConsentVerdict, Option<String>) {
        self.seen
            .lock()
            .expect("probe lock")
            .push(endpoint_fingerprint.cloned());
        let entered = self.entered.lock().expect("entered lock").take();
        let release = self.release.lock().expect("release lock").take();
        if let (Some(entered), Some(release)) = (entered, release) {
            let _ = entered.send(());
            let _ = release.recv_timeout(WAIT);
        }
        (CohortConsentVerdict::Defer, None)
    }
}

/// The dialer, bound to an admission authority and to the probe gate.
async fn bind_dialer(
    clock: &Clock,
    own: &Leaf,
    listener: &TcpA2ATransport,
    listener_leaf: &Leaf,
    authority: Arc<AdmissionAuthority>,
    probe: Arc<DeclarationProbe>,
) -> TcpA2ATransport {
    let pems = write_pem(own, None);
    let cfg = tcp_config(
        &pems,
        vec![pin("host_b", &listener_leaf.fingerprint, B_NONCE)],
        Duration::from_secs(30),
    );
    let endpoint = format!("tls://{}", listener.local_addr().expect("listener addr"));
    TcpA2ATransport::bind_with_options(
        cfg,
        vec![peer_cfg(
            "host_b",
            &endpoint,
            &listener_leaf.fingerprint,
            &["readonly"],
            &[],
        )],
        A_NONCE,
        TcpTimeouts::test_profile(),
        no_retry(),
        Some(clock.unix()),
        None,
        Some(probe as Arc<dyn CohortManifestGate>),
        None,
        None,
        None,
        None,
        None,
        None,
        TransportOptions {
            authority: Some(authority),
            ..TransportOptions::default()
        },
    )
    .await
    .map(|transport| {
        transport.with_outbound(maos_domain::outbound::fixture::private_stream_policy())
    })
    .expect("bind the authority-bound dialer")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_selected_dial_keeps_its_generation_across_a_publication() {
    let clock = Clock::capture();
    let a_old = mk_self_signed(&clock, -HOUR, HOUR);
    let a_new = mk_self_signed(&clock, -HOUR, HOUR);
    let b_leaf = mk_self_signed(&clock, -HOUR, HOUR);
    assert_ne!(a_old.fingerprint, a_new.fingerprint);

    // The listener pins ONLY the dialer's old leaf (no rotation window yet).
    let listener = bind_endpoint(
        &b_leaf,
        None,
        B_NONCE,
        vec![pin("host_a", &a_old.fingerprint, A_NONCE)],
        vec![peer_cfg(
            "host_a",
            "tls://127.0.0.1:0",
            &a_old.fingerprint,
            &[],
            &["readonly"],
        )],
        &clock,
        no_retry(),
    )
    .await;

    let (authority, mint) = AdmissionAuthority::new_pair();
    let probe = Arc::new(DeclarationProbe::default());
    let dialer = Arc::new(
        bind_dialer(
            &clock,
            &a_old,
            &listener,
            &b_leaf,
            authority,
            Arc::clone(&probe),
        )
        .await,
    );
    let old_generation = dialer.current_identity().expect("boot generation");
    assert_eq!(old_generation.leaf_fingerprint(), &a_old.fingerprint);
    let old_id = old_generation.id();

    // Select the old generation, then hold the dial inside the Send seam: after selection and
    // before the TLS client config for this dial is built.
    let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    *probe.entered.lock().expect("entered lock") = Some(entered_tx);
    *probe.release.lock().expect("release lock") = Some(release_rx);
    let held = {
        let dialer = Arc::clone(&dialer);
        let frame = make_frame("host_a", "host_b", IntentClass::Readonly, 1);
        tokio::spawn(async move {
            dialer
                .route_outbound_receipt(frame, &HostId("host_b".into()))
                .await
        })
    };
    tokio::task::spawn_blocking(move || entered_rx.recv_timeout(WAIT))
        .await
        .expect("join the entry wait")
        .expect("the dial reached the Send seam holding the OLD generation");

    // The publication lands while the selected dial is held: prepare off any guard, then consume
    // a permit minted by the bound authority at the one exchange.
    let prepared = dialer
        .prepare_identity(vec![a_new.der.clone()], a_new.key_der.clone_key())
        .expect("the new leaf prepares and validates");
    let new_id = prepared.prepared_generation();
    let mut guard_stand_in = ();
    let permit = mint.permit(
        a_new.fingerprint.clone(),
        1,
        prepared.prepared_generation(),
        &mut guard_stand_in,
    );
    let displaced = match dialer.publish_identity(permit, prepared) {
        Ok(displaced) => displaced,
        Err(refusal) => panic!("the authorized publication must land: {}", refusal.error),
    };
    assert_eq!(displaced.generation().id(), old_id);
    let now = dialer.current_identity().expect("published generation");
    assert_eq!(now.id(), new_id);
    assert_eq!(now.leaf_fingerprint(), &a_new.fingerprint);

    release_tx.send(()).expect("release the held start");
    let held = held.await.expect("join the held dial");

    // The TLS config was built AFTER the publication (the hold is before it), yet the held dial
    // presented the OLD chain (the listener pins nothing else, so an admitted and
    // framed request proves it), reports the generation it selected, and judged its declaration
    // against that generation's leaf.
    held.result
        .expect("the held dial's frame is admitted: it presented the old leaf");
    assert!(held.response_decoded);
    assert_eq!(
        held.generation,
        Some(DialGeneration {
            id: old_id,
            fingerprint: a_old.fingerprint.clone()
        }),
        "the outcome names the generation selected before the publication"
    );
    assert!(
        listener.last_intake_observed().is_some(),
        "the listener decoded the held dial's frame off the wire"
    );
    assert_eq!(
        probe.seen.lock().expect("probe lock").as_slice(),
        &[Some(a_old.fingerprint.clone())],
        "the Send seam compared the declaration with the selected dial's leaf, not the new one"
    );

    // A FRESH selection after the publication uses the new generation. Before the listener opens
    // a window for it the listener refuses the new leaf (so the old/new split is the wire's).
    let entered_before = listener.intake_entered();
    let fresh_refused = dialer
        .route_outbound_receipt(
            make_frame("host_a", "host_b", IntentClass::Readonly, 2),
            &HostId("host_b".into()),
        )
        .await;
    fresh_refused
        .result
        .expect_err("a fresh dial presents the new leaf, which the listener has not been told of");
    assert!(!fresh_refused.response_decoded);
    assert_eq!(
        fresh_refused.generation,
        Some(DialGeneration {
            id: new_id,
            fingerprint: a_new.fingerprint.clone()
        })
    );
    assert_eq!(
        listener.intake_entered(),
        entered_before,
        "the refused fresh dial reached no intake"
    );

    // The listener's operator opens the window for the new leaf: the same fresh selection is now
    // admitted, with the declaration judged against the new leaf.
    listener
        .pins()
        .open_rotation_window(&PeerId::new("host_a"), &a_new.fingerprint)
        .expect("open the listener's window for the new leaf");
    let fresh = dialer
        .route_outbound_receipt(
            make_frame("host_a", "host_b", IntentClass::Readonly, 3),
            &HostId("host_b".into()),
        )
        .await;
    fresh
        .result
        .expect("a fresh dial is admitted through the window");
    assert_eq!(
        fresh.generation,
        Some(DialGeneration {
            id: new_id,
            fingerprint: a_new.fingerprint.clone()
        })
    );
    assert_eq!(
        probe.seen.lock().expect("probe lock").last(),
        Some(&Some(a_new.fingerprint.clone())),
        "a fresh dial's declaration is judged against the new leaf"
    );
    drop(displaced);
}
