//! Story 23.7 / C5 — the signature-job gate, driven through the production entry: a framed
//! manifest `Push` reaching the router's intake decision. The limiter alone is unit-tested in
//! `rotation_limits`; here the question is whether the (N+1)th Push is refused BEFORE the arbiter
//! (which owns signature verification and the durable rejection row) is ever called, and whether
//! the window refills on a pinned clock (no sleeps, no elapsed-time assertion).

mod support;

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use maos_a2a_core::cohort::{
    AdmissionPermit, AdmissionPhase, AdmissionRequest, AppliedToken, CohortAdmissionArbiter,
    CohortReissueDisposition, ManifestApplied, ManifestPurpose, ManifestRefusal,
    ManifestRefusalClass,
};
use maos_a2a_core::config::{A2APeerConfig, A2AProfile};
use maos_a2a_core::consent::ConsentAllowlists;
use maos_a2a_core::transport::json_rpc::{A2AJsonRpcRequest, A2AJsonRpcResponse, CODE_INTERNAL};
use maos_a2a_core::{
    A2AError, A2ARouterCore, InMemoryTofuPinStore, PeerCertFingerprint, PeerId, TofuPinStore,
};
use maos_a2a_tcp::rotation_limits::{SIGNATURE_JOBS_PER_PEER, SIGNATURE_WINDOW};
use maos_a2a_tcp::transport::RefusalClass;
use maos_a2a_tcp::{
    AdmissionRefusal, GateClock, RefusalEvent, RefusalSide, RefusalSink, TcpA2ATransport,
    TcpTimeouts, TransportAdmission, TransportOptions, TransportSignatureGate,
};
use maos_domain::frame::{
    ConsentEnvelope, FrameAddress, FramePayload, IacFrame, TelemetryEventPayload,
};
use maos_domain::invariants::i1::IntentClass;
use maos_domain::invariants::i13::IntentLineage;
use maos_domain::invariants::i3::FrameOrigin;
use maos_domain::invariants::i8::A2AIntent;
use maos_spirit_abi::identity::{FrameKind, HostId, SpiritId};
use smallvec::smallvec;
use support::*;

const PEER: &str = "host_p";

/// Stands for the cohort state: every `apply_manifest` of a Push is one signature verification
/// (and, on a bad signature, one durable rejection row). The test counts how many were reached.
#[derive(Default)]
struct CountingArbiter {
    verifications: AtomicUsize,
}

impl CohortAdmissionArbiter for CountingArbiter {
    fn manifest_purpose(&self, frame: &IacFrame) -> Option<ManifestPurpose> {
        let FramePayload::TelemetryEvent(payload) = &frame.payload else {
            return None;
        };
        let value: serde_json::Value = serde_json::from_str(&payload.data).ok()?;
        match value.get("purpose")?.as_str()? {
            "push" => Some(ManifestPurpose::Push),
            "pull" => Some(ManifestPurpose::Pull),
            _ => None,
        }
    }

    fn admit(&self, _request: &AdmissionRequest<'_>) -> Result<AdmissionPermit, ManifestRefusal> {
        Ok(AdmissionPermit::new(AdmissionPhase::Ready, 1, ()))
    }

    fn apply_manifest(
        &self,
        _verified_peer: &HostId,
        _peer_boot_nonce: u64,
        _frame: &IacFrame,
        _shared: Option<&AdmissionPermit>,
    ) -> Result<ManifestApplied, ManifestRefusal> {
        self.verifications.fetch_add(1, Ordering::SeqCst);
        Ok(ManifestApplied {
            disposition: CohortReissueDisposition::Applied { version: 7 },
            token: Some(AppliedToken::new(1, 7, [9u8; 32], 1)),
        })
    }

    fn authorize_positive_reply(
        &self,
        _verified_peer: &HostId,
        _token: &AppliedToken,
    ) -> Result<AdmissionPermit, ManifestRefusal> {
        Ok(AdmissionPermit::new(AdmissionPhase::Ready, 1, ()))
    }
}

fn address(host: &str) -> FrameAddress {
    FrameAddress {
        spirit_id: SpiritId::from("cohort-control"),
        host_id: Some(HostId(host.to_string())),
        role: None,
    }
}

fn push_request(id: u64) -> A2AJsonRpcRequest {
    let from = address(PEER);
    let mut envelope = ConsentEnvelope::with_fine_grained_intent(
        from.clone(),
        A2AIntent::new("cohort:manifest-reissue"),
    );
    envelope.valid_until_ns = Some(u64::MAX / 2);
    let frame = IacFrame {
        frame_id: [3u8; 16],
        timestamp_ns: 0,
        logical_clock: 0,
        from,
        to: smallvec![address("receiver")],
        kind: FrameKind::TelemetryEvent,
        intent: IntentClass::Readonly,
        payload: FramePayload::TelemetryEvent(TelemetryEventPayload {
            event_type: "maos.cohort-manifest.v1".to_string(),
            data: serde_json::json!({ "purpose": "push" }).to_string(),
        }),
        auto_marker: FrameOrigin::SpiritAuto,
        consent_envelope: Some(envelope),
        intent_lineage: IntentLineage::default(),
    };
    A2AJsonRpcRequest::new("iac.deliver", frame, id).with_boot_nonce(1)
}

fn is_ack(response: &A2AJsonRpcResponse) -> bool {
    matches!(response, A2AJsonRpcResponse::Ack(_))
}

fn is_busy_refusal(
    core: &A2ARouterCore,
    request: &A2AJsonRpcRequest,
    response: A2AJsonRpcResponse,
) -> bool {
    matches!(
        &response,
        A2AJsonRpcResponse::Nack(nack) if nack.error.code == CODE_INTERNAL
    ) && matches!(
        core.interpret_response_for_request(&HostId(PEER.to_string()), request, response),
        Err(A2AError::ManifestRefusedAtPeer { refusal, .. })
            if refusal.class == ManifestRefusalClass::Busy
    )
}

/// A clock the test moves by hand.
fn pinned_clock() -> (Arc<AtomicU64>, GateClock) {
    let base = Instant::now();
    let offset_ms = Arc::new(AtomicU64::new(0));
    let reader = Arc::clone(&offset_ms);
    (
        offset_ms,
        Arc::new(move || base + Duration::from_millis(reader.load(Ordering::SeqCst))),
    )
}

async fn router_with(
    arbiter: &Arc<CountingArbiter>,
    admission: &Arc<TransportAdmission>,
    clock: GateClock,
) -> A2ARouterCore {
    let fp = PeerCertFingerprint::from_cert_der(b"leaf-p");
    let cfg = A2APeerConfig {
        peer_id: PeerId::new(PEER),
        endpoint: "tls://127.0.0.1:7443".into(),
        cert_fingerprint: fp.clone(),
        profile: A2AProfile::CrossHost,
        allowlists: ConsentAllowlists::default(),
        partition_timeout_secs: 30,
        consent_ttl_secs: maos_a2a_core::config::DEFAULT_CONSENT_TTL_SECS,
    };
    let tofu = Arc::new(InMemoryTofuPinStore::new());
    tofu.pin_first_contact(&PeerId::new(PEER), &fp, &fp, 1)
        .await
        .expect("pin");
    A2ARouterCore::new(vec![cfg], tofu)
        .with_pinned_consent_clock(1)
        .with_cohort_admission_arbiter(Arc::clone(arbiter) as Arc<dyn CohortAdmissionArbiter>)
        .with_signature_job_gate(Arc::new(TransportSignatureGate::with_clock(
            Arc::clone(admission),
            clock,
        )))
}

/// Plants (each turns this red): (1) router.rs, the `ManifestPurpose::Push` arm: delete the
/// `gate.try_admit(..)` match; (2) rotation_limits.rs `TransportSignatureGate::try_admit`:
/// return `Ok(Box::new(()))` unconditionally; (3) rotation_limits.rs `try_signature_job`: delete
/// the `SignatureBudgetPeer` refusal branch. In each, the third Push reaches `apply_manifest`.
#[tokio::test]
async fn the_third_push_in_a_window_starts_no_verification_and_the_window_refills() {
    let arbiter = Arc::new(CountingArbiter::default());
    let admission = TransportAdmission::new(Default::default());
    let (offset_ms, clock) = pinned_clock();
    let core = router_with(&arbiter, &admission, clock).await;
    let peer = PeerId::new(PEER);
    let leaf = PeerCertFingerprint::from_cert_der(b"leaf-p");
    assert_eq!(SIGNATURE_JOBS_PER_PEER, 2, "the approved C5 value");

    for id in 1..=2 {
        let (response, _) = core
            .handle_intake_verified(push_request(id), &peer, Some(&leaf))
            .await;
        assert!(
            is_ack(&response),
            "push {id} is inside the budget: {response:?}"
        );
    }
    assert_eq!(arbiter.verifications.load(Ordering::SeqCst), 2);

    let third = push_request(3);
    let (refused, _) = core
        .handle_intake_verified(third.clone(), &peer, Some(&leaf))
        .await;
    assert!(
        is_busy_refusal(&core, &third, refused),
        "the third push in the window is a typed Busy"
    );
    assert_eq!(
        arbiter.verifications.load(Ordering::SeqCst),
        2,
        "the refused push started no signature verification (and so could write no row)"
    );
    assert_eq!(
        admission
            .counters()
            .count(AdmissionRefusal::SignatureBudgetPeer),
        1,
        "the refusal is a bounded counter, not a row"
    );

    // One millisecond before the window ends: still closed.
    offset_ms.store(SIGNATURE_WINDOW.as_millis() as u64 - 1, Ordering::SeqCst);
    let (still, _) = core
        .handle_intake_verified(push_request(4), &peer, Some(&leaf))
        .await;
    assert!(!is_ack(&still));
    assert_eq!(arbiter.verifications.load(Ordering::SeqCst), 2);

    // The window has elapsed: the job budget refills.
    offset_ms.store(SIGNATURE_WINDOW.as_millis() as u64, Ordering::SeqCst);
    let (after, _) = core
        .handle_intake_verified(push_request(5), &peer, Some(&leaf))
        .await;
    assert!(is_ack(&after), "{after:?}");
    assert_eq!(arbiter.verifications.load(Ordering::SeqCst), 3);
}

/// Plant: rotation_limits.rs `try_signature_job`, delete the `SignatureJobActivePeer` branch ->
/// the Push below is admitted while a job is running and this goes red.
#[tokio::test]
async fn a_running_verification_blocks_a_second_push_from_the_same_peer() {
    let arbiter = Arc::new(CountingArbiter::default());
    let admission = TransportAdmission::new(Default::default());
    let (_offset_ms, clock) = pinned_clock();
    let core = router_with(&arbiter, &admission, Arc::clone(&clock)).await;
    let peer = PeerId::new(PEER);
    let leaf = PeerCertFingerprint::from_cert_der(b"leaf-p");

    // A job already running for this peer (held through the same production gate).
    let running = maos_a2a_core::ManifestSignatureGate::try_admit(
        &TransportSignatureGate::with_clock(Arc::clone(&admission), clock),
        &HostId(PEER.to_string()),
    )
    .expect("the first job is admitted");

    let request = push_request(1);
    let (refused, _) = core
        .handle_intake_verified(request.clone(), &peer, Some(&leaf))
        .await;
    assert!(is_busy_refusal(&core, &request, refused));
    assert_eq!(arbiter.verifications.load(Ordering::SeqCst), 0);
    assert_eq!(
        admission
            .counters()
            .count(AdmissionRefusal::SignatureJobActivePeer),
        1
    );

    // The slot returns when the job ends; the next push is admitted.
    drop(running);
    let (admitted, _) = core
        .handle_intake_verified(push_request(2), &peer, Some(&leaf))
        .await;
    assert!(is_ack(&admitted), "{admitted:?}");
    assert_eq!(arbiter.verifications.load(Ordering::SeqCst), 1);
}

/// The wiring in `TcpA2ATransport::bind`: a bound transport's own router carries the production
/// gate. Plant: transport.rs, delete the `with_signature_job_gate(..)` statement in
/// `bind_with_options_inner` -> the third push below reaches the arbiter and this goes red.
/// (Real clock here: only the within-window refusal is asserted, never a refill.)
#[tokio::test]
async fn a_bound_transports_router_refuses_the_third_push_before_the_arbiter() {
    let clock = Clock::capture();
    let own = mk_self_signed(&clock, -3600, 3600);
    let peer = mk_self_signed(&clock, -3600, 3600);
    let pems = write_pem(&own, None);
    let cfg = tcp_config(
        &pems,
        vec![pin(PEER, &peer.fingerprint, 1)],
        Duration::from_secs(30),
    );
    let arbiter = Arc::new(CountingArbiter::default());
    let sink = Arc::new(RecordingSink::default());
    let transport = TcpA2ATransport::bind_with_options(
        cfg,
        vec![peer_cfg(
            PEER,
            "tls://127.0.0.1:0",
            &peer.fingerprint,
            &[],
            &[],
        )],
        2,
        TcpTimeouts::test_profile(),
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
            arbiter: Some(Arc::clone(&arbiter) as Arc<dyn CohortAdmissionArbiter>),
            refusal_sink: Some(Arc::clone(&sink) as Arc<dyn RefusalSink>),
            ..Default::default()
        },
    )
    .await
    .map(|transport| {
        transport.with_outbound(maos_domain::outbound::fixture::private_stream_policy())
    })
    .expect("bind with an arbiter");
    let core = transport.core();
    let peer_id = PeerId::new(PEER);

    for id in 1..=2 {
        let (response, _) = core
            .handle_intake_verified(push_request(id), &peer_id, Some(&peer.fingerprint))
            .await;
        assert!(is_ack(&response), "push {id}: {response:?}");
    }
    let third = push_request(3);
    let (refused, _) = core
        .handle_intake_verified(third.clone(), &peer_id, Some(&peer.fingerprint))
        .await;
    assert!(is_busy_refusal(&core, &third, refused));
    assert_eq!(arbiter.verifications.load(Ordering::SeqCst), 2);
    assert_eq!(
        transport
            .admission()
            .counters()
            .count(AdmissionRefusal::SignatureBudgetPeer),
        1
    );
    assert_eq!(
        sink.events(),
        vec![RefusalEvent {
            side: RefusalSide::Listen,
            name: None,
            authenticated: false,
            source: None,
            class: RefusalClass::AdmissionRefused(AdmissionRefusal::SignatureBudgetPeer),
        }],
        "the bound gate reports its refusal to the endpoint's refusal sink exactly once"
    );
}

#[derive(Default)]
struct RecordingSink {
    events: std::sync::Mutex<Vec<RefusalEvent>>,
}

impl RecordingSink {
    fn events(&self) -> Vec<RefusalEvent> {
        self.events.lock().unwrap().clone()
    }
}

impl RefusalSink for RecordingSink {
    fn record(&self, event: &RefusalEvent) {
        self.events.lock().unwrap().push(event.clone());
    }
}

fn host(name: &str) -> HostId {
    HostId(name.to_string())
}

/// H1 (gate side): a refusal is a bounded sink event, an admission is not. Plant:
/// `TransportSignatureGate::try_admit`, delete the `sink.record(..)` statement -> red.
#[test]
fn a_gate_refusal_is_recorded_on_the_refusal_sink_and_an_admission_is_not() {
    use maos_a2a_core::ManifestSignatureGate;
    let admission = TransportAdmission::new(Default::default());
    let (offset_ms, clock) = pinned_clock();
    let sink = Arc::new(RecordingSink::default());
    let gate = TransportSignatureGate::with_clock(Arc::clone(&admission), clock)
        .with_refusal_sink(Some(Arc::clone(&sink) as Arc<dyn RefusalSink>));

    for _ in 0..2 {
        drop(gate.try_admit(&host("p")).expect("inside the budget"));
    }
    assert!(sink.events().is_empty(), "admissions are not refusals");

    assert!(gate.try_admit(&host("p")).is_err());
    assert!(gate.try_admit(&host("p")).is_err());
    let events = sink.events();
    assert_eq!(events.len(), 2, "one bounded counter event per refusal");
    assert!(events.iter().all(|event| event.class
        == RefusalClass::AdmissionRefused(AdmissionRefusal::SignatureBudgetPeer)
        && event.side == RefusalSide::Listen));

    offset_ms.store(SIGNATURE_WINDOW.as_millis() as u64, Ordering::SeqCst);
    assert!(gate.try_admit(&host("p")).is_ok(), "the window refilled");
    assert_eq!(sink.events().len(), 2);
}

/// M2: at most 4 verifications run at once on the host, whichever peers ask; a release restores
/// a slot. Plant: `rotation_limits.rs` `} else if host_active >= SIGNATURE_JOBS_ACTIVE_PER_HOST {`
/// -> `} else if false {` turns this red.
#[test]
fn the_fifth_concurrent_signature_job_on_the_host_is_refused_whichever_peer_asks() {
    use maos_a2a_core::ManifestSignatureGate;
    let admission = TransportAdmission::new(Default::default());
    let (_offset_ms, clock) = pinned_clock();
    let gate = TransportSignatureGate::with_clock(Arc::clone(&admission), clock);

    let mut running: Vec<_> = ["p1", "p2", "p3", "p4"]
        .into_iter()
        .map(|peer| gate.try_admit(&host(peer)).expect("inside the host limit"))
        .collect();
    assert!(
        gate.try_admit(&host("p5")).is_err(),
        "the fifth peer is refused"
    );
    assert_eq!(
        admission
            .counters()
            .count(AdmissionRefusal::SignatureJobActiveHost),
        1
    );

    running.pop();
    assert!(
        gate.try_admit(&host("p5")).is_ok(),
        "a release restores the slot"
    );
}

/// M2: 8 jobs per host per window, however many peers share them. Plant: `rotation_limits.rs`
/// `} else if host_units + k > SIGNATURE_JOBS_PER_HOST * k {` -> `} else if false {` turns this
/// red; the refill at the window boundary is on the pinned clock.
#[test]
fn the_ninth_job_in_a_window_on_the_host_is_refused_and_the_window_refills() {
    use maos_a2a_core::ManifestSignatureGate;
    let admission = TransportAdmission::new(Default::default());
    let (offset_ms, clock) = pinned_clock();
    let gate = TransportSignatureGate::with_clock(Arc::clone(&admission), clock);

    for peer in ["p1", "p2", "p3", "p4"] {
        for _ in 0..SIGNATURE_JOBS_PER_PEER {
            drop(gate.try_admit(&host(peer)).expect("inside both budgets"));
        }
    }
    assert!(
        gate.try_admit(&host("p5")).is_err(),
        "the ninth job is refused"
    );
    assert_eq!(
        admission
            .counters()
            .count(AdmissionRefusal::SignatureBudgetHost),
        1
    );

    offset_ms.store(SIGNATURE_WINDOW.as_millis() as u64, Ordering::SeqCst);
    assert!(gate.try_admit(&host("p5")).is_ok(), "the window refilled");
}
