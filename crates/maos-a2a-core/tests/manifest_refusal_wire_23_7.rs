//! D-R18 — only versioned, explicitly discriminated `data` for the sender's
//! matching manifest purpose can convey a typed manifest refusal. The shipped
//! unmarked `{seen_version, rejected_version}` payload and no-data stay
//! unclassified legacy responses.

use maos_a2a_core::cohort::{
    ManifestPurpose, ManifestRefusal, ManifestRefusalClass, MANIFEST_REFUSAL_DISCRIMINANT,
};
use serde_json::json;

#[test]
fn typed_refusal_round_trips_for_matching_purpose_only() {
    let refusal = ManifestRefusal::new(ManifestRefusalClass::SchemaDowngrade)
        .with_floor_version(7)
        .with_cached_version(6);
    let data = refusal.to_wire_data(ManifestPurpose::Push);
    assert_eq!(
        ManifestRefusal::from_wire_data(&data, ManifestPurpose::Push),
        Some(refusal)
    );
    assert_eq!(
        ManifestRefusal::from_wire_data(&data, ManifestPurpose::Pull),
        None,
        "a Push refusal is not a fact for a Pull requester"
    );
}

#[test]
fn legacy_unknown_and_malformed_data_stay_unclassified() {
    let legacy = json!({ "seen_version": 3, "rejected_version": 2 });
    assert_eq!(
        ManifestRefusal::from_wire_data(&legacy, ManifestPurpose::Push),
        None
    );

    let wrong_version = json!({
        "discriminant": MANIFEST_REFUSAL_DISCRIMINANT, "version": 2,
        "purpose": "push", "class": "fork"
    });
    assert_eq!(
        ManifestRefusal::from_wire_data(&wrong_version, ManifestPurpose::Push),
        None
    );

    let unknown_class = json!({
        "discriminant": MANIFEST_REFUSAL_DISCRIMINANT, "version": 1,
        "purpose": "push", "class": "made_up"
    });
    assert_eq!(
        ManifestRefusal::from_wire_data(&unknown_class, ManifestPurpose::Push),
        None
    );

    let bad_floor = json!({
        "discriminant": MANIFEST_REFUSAL_DISCRIMINANT, "version": 1,
        "purpose": "pull", "class": "below_floor", "floor_version": "9"
    });
    assert_eq!(
        ManifestRefusal::from_wire_data(&bad_floor, ManifestPurpose::Pull),
        None
    );
}

// ---------------------------------------------------------------------------
// Real core-control legs: the installed arbiter, the router and the
// request-aware / authorized APIs — not just the wire codec.
// ---------------------------------------------------------------------------

use maos_a2a_core::cohort::{
    AdmissionActivity, AdmissionPermit, AdmissionPhase, AdmissionRequest, AppliedToken,
    CohortAdmissionArbiter, CohortReissueDisposition, ManifestApplied,
};
use maos_a2a_core::config::{A2APeerConfig, A2AProfile};
use maos_a2a_core::consent::ConsentAllowlists;
use maos_a2a_core::transport::json_rpc::{
    A2AJsonRpcRequest, A2AJsonRpcResponse, CODE_INTENT_DENIED, CODE_INTERNAL,
};
use maos_a2a_core::{
    A2AError, A2ARouterCore, ConsentRuptureSink, InMemoryTofuPinStore, PeerCertFingerprint, PeerId,
    TofuPinStore,
};
use maos_domain::frame::{
    ConsentEnvelope, FrameAddress, FramePayload, IacFrame, TelemetryEventPayload,
};
use maos_domain::invariants::i1::IntentClass;
use maos_domain::invariants::i13::IntentLineage;
use maos_domain::invariants::i3::FrameOrigin;
use maos_domain::invariants::i8::A2AIntent;
use maos_spirit_abi::identity::{FrameKind, HostId, SpiritId};
use parking_lot::Mutex;
use smallvec::smallvec;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const PEER: &str = "host_p";

/// RAII "shared effect ticket": counts live permits so a test can prove none is
/// held at a given instant.
struct Held(Arc<AtomicUsize>);
impl Drop for Held {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

struct FakeArbiter {
    open: Mutex<bool>,
    held: Arc<AtomicUsize>,
    /// Version of the manifest the "state" currently holds.
    current: Mutex<u64>,
    admits: AtomicUsize,
}

impl FakeArbiter {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            open: Mutex::new(true),
            held: Arc::new(AtomicUsize::new(0)),
            current: Mutex::new(0),
            admits: AtomicUsize::new(0),
        })
    }

    fn permit(&self) -> AdmissionPermit {
        self.held.fetch_add(1, Ordering::SeqCst);
        AdmissionPermit::new(AdmissionPhase::Ready, 1, Held(Arc::clone(&self.held)))
    }

    fn closed() -> ManifestRefusal {
        ManifestRefusal::new(ManifestRefusalClass::Unavailable)
    }
}

impl CohortAdmissionArbiter for FakeArbiter {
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
        self.admits.fetch_add(1, Ordering::SeqCst);
        if *self.open.lock() {
            Ok(self.permit())
        } else {
            Err(Self::closed())
        }
    }

    fn apply_manifest(
        &self,
        _verified_peer: &HostId,
        _peer_boot_nonce: u64,
        frame: &IacFrame,
        _shared: Option<&AdmissionPermit>,
    ) -> Result<ManifestApplied, ManifestRefusal> {
        match self.manifest_purpose(frame) {
            Some(ManifestPurpose::Push) => {
                let version = 7;
                *self.current.lock() = version;
                Ok(ManifestApplied {
                    disposition: CohortReissueDisposition::Applied { version },
                    token: Some(AppliedToken::new(1, version, [9u8; 32], 1)),
                })
            }
            _ => Ok(ManifestApplied {
                disposition: CohortReissueDisposition::PullRequested,
                token: None,
            }),
        }
    }

    fn authorize_positive_reply(
        &self,
        _verified_peer: &HostId,
        token: &AppliedToken,
    ) -> Result<AdmissionPermit, ManifestRefusal> {
        // The EXACT admitted tuple must still be current — Ready alone is not enough.
        if *self.open.lock() && *self.current.lock() == token.version() {
            Ok(self.permit())
        } else {
            Err(Self::closed())
        }
    }
}

fn address(host: &str) -> FrameAddress {
    FrameAddress {
        spirit_id: SpiritId::from("cohort-control"),
        host_id: Some(HostId(host.to_string())),
        role: None,
    }
}

fn control_frame(intent: &str, purpose: &str) -> IacFrame {
    let from = address(PEER);
    let mut envelope =
        ConsentEnvelope::with_fine_grained_intent(from.clone(), A2AIntent::new(intent));
    envelope.valid_until_ns = Some(u64::MAX / 2);
    IacFrame {
        frame_id: [3u8; 16],
        timestamp_ns: 0,
        logical_clock: 0,
        from,
        to: smallvec![address("receiver")],
        kind: FrameKind::TelemetryEvent,
        intent: IntentClass::Readonly,
        payload: FramePayload::TelemetryEvent(TelemetryEventPayload {
            event_type: "maos.cohort-manifest.v1".to_string(),
            data: serde_json::json!({ "purpose": purpose }).to_string(),
        }),
        auto_marker: FrameOrigin::SpiritAuto,
        consent_envelope: Some(envelope),
        intent_lineage: IntentLineage::default(),
    }
}

fn fingerprint() -> PeerCertFingerprint {
    PeerCertFingerprint::from_cert_der(b"leaf-p")
}

async fn core_with(arbiter: &Arc<FakeArbiter>, allow: ConsentAllowlists) -> A2ARouterCore {
    let fp = fingerprint();
    let cfg = A2APeerConfig {
        peer_id: PeerId::new(PEER),
        endpoint: "tls://127.0.0.1:7443".into(),
        cert_fingerprint: fp.clone(),
        profile: A2AProfile::CrossHost,
        allowlists: allow,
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
}

fn manifest_request(purpose: &str, id: u64, nonce: u64) -> A2AJsonRpcRequest {
    A2AJsonRpcRequest::new(
        "iac.deliver",
        control_frame("cohort:manifest-reissue", purpose),
        id,
    )
    .with_boot_nonce(nonce)
}

fn nack_of(response: &A2AJsonRpcResponse) -> Option<i32> {
    match response {
        A2AJsonRpcResponse::Nack(nack) => Some(nack.error.code),
        A2AJsonRpcResponse::Ack(_) => None,
    }
}

#[tokio::test]
async fn wrong_id_responses_attribute_neither_delivery_nor_typed_facts() {
    let arbiter = FakeArbiter::new();
    let core = core_with(&arbiter, ConsentAllowlists::default()).await;
    let peer = HostId(PEER.to_string());
    let request = manifest_request("push", 5, 1);
    let typed = ManifestRefusal::new(ManifestRefusalClass::Fork);
    let nack = |id: u64, code: i32, data: Option<serde_json::Value>| match data {
        Some(data) => A2AJsonRpcResponse::nack_with_data(id, code, "x", data),
        None => A2AJsonRpcResponse::nack(id, code, "x"),
    };

    // Wrong-id ACK is NOT a delivery.
    let ack = A2AJsonRpcResponse::ack(
        6,
        maos_a2a_core::AckBody {
            delivered: true,
            receiver_logical_clock: 1,
        },
    );
    assert!(matches!(
        core.interpret_response_for_request(&peer, &request, ack),
        Err(A2AError::UncorrelatedResponse {
            expected: 5,
            observed: 6
        })
    ));
    // Wrong-id typed refusal and wrong-id generic denial are NOT facts about this request.
    let typed_wrong = nack(
        6,
        CODE_INTERNAL,
        Some(typed.to_wire_data(ManifestPurpose::Push)),
    );
    assert!(matches!(
        core.interpret_response_for_request(&peer, &request, typed_wrong),
        Err(A2AError::UncorrelatedResponse { .. })
    ));
    let denied_wrong = nack(6, CODE_INTENT_DENIED, None);
    assert!(matches!(
        core.interpret_response_for_request(&peer, &request, denied_wrong),
        Err(A2AError::UncorrelatedResponse { .. })
    ));
    // Connection-level id-0 NACK with a transport code keeps its generic rendering,
    // and never becomes a typed manifest fact even with typed data.
    let conn = nack(
        0,
        CODE_INTERNAL,
        Some(typed.to_wire_data(ManifestPurpose::Push)),
    );
    assert!(matches!(
        core.interpret_response_for_request(&peer, &request, conn),
        Err(A2AError::PeerInternalFailure { .. })
    ));
    // Id 0 with a non-transport code is uncorrelated.
    assert!(matches!(
        core.interpret_response_for_request(&peer, &request, nack(0, CODE_INTENT_DENIED, None)),
        Err(A2AError::UncorrelatedResponse { .. })
    ));
    // Matching id: the typed fact IS reconstructed.
    let matching = nack(
        5,
        CODE_INTERNAL,
        Some(typed.to_wire_data(ManifestPurpose::Push)),
    );
    assert!(matches!(
        core.interpret_response_for_request(&peer, &request, matching),
        Err(A2AError::ManifestRefusedAtPeer { refusal, .. }) if refusal == typed
    ));
}

#[tokio::test]
async fn remote_manifest_requires_the_actual_negotiated_leaf() {
    let arbiter = FakeArbiter::new();
    let core = core_with(&arbiter, ConsentAllowlists::default()).await;
    let peer = PeerId::new(PEER);
    let good = fingerprint();
    let stale = PeerCertFingerprint::from_cert_der(b"stale-leaf");

    // No negotiated leaf: NO fallback to the configured fingerprint.
    let (missing, _) = core
        .handle_intake_verified(manifest_request("pull", 1, 1), &peer, None)
        .await;
    assert_eq!(
        nack_of(&missing),
        Some(maos_a2a_core::transport::json_rpc::CODE_PIN_MISMATCH_NOT_PINNED)
    );
    // A leaf that is not the live pin is refused.
    let (wrong, _) = core
        .handle_intake_verified(manifest_request("pull", 2, 1), &peer, Some(&stale))
        .await;
    assert_eq!(
        nack_of(&wrong),
        Some(maos_a2a_core::transport::json_rpc::CODE_PIN_MISMATCH_NOT_PINNED)
    );
    // The actual negotiated, pinned leaf is admitted.
    let (ok, _) = core
        .handle_intake_verified(manifest_request("pull", 3, 1), &peer, Some(&good))
        .await;
    assert!(matches!(ok, A2AJsonRpcResponse::Ack(_)), "{ok:?}");
    assert_eq!(
        arbiter.held.load(Ordering::SeqCst),
        0,
        "no permit survives intake"
    );
}

#[tokio::test]
async fn positive_push_reply_is_reauthorized_against_the_exact_applied_tuple_at_handoff() {
    let arbiter = FakeArbiter::new();
    let core = core_with(&arbiter, ConsentAllowlists::default()).await;
    let peer = PeerId::new(PEER);
    let leaf = fingerprint();

    // Control: still exactly the applied tuple at handoff → the ACK is written,
    // and the writer runs while exactly one ticket is held.
    let intake = core
        .handle_intake_verified_authorized(manifest_request("push", 1, 1), &peer, Some(&leaf))
        .await;
    assert!(intake.binding_passed);
    assert!(intake.reply.is_restricted());
    assert_eq!(
        arbiter.held.load(Ordering::SeqCst),
        0,
        "nothing held before the handoff"
    );
    let held = Arc::clone(&arbiter.held);
    let written = intake.write_with(|response| {
        assert_eq!(
            held.load(Ordering::SeqCst),
            1,
            "ticket held across the sync handoff only"
        );
        matches!(response, A2AJsonRpcResponse::Ack(_))
    });
    assert!(written);
    assert_eq!(arbiter.held.load(Ordering::SeqCst), 0);

    // The state moves on to a DIFFERENT tuple after the apply while still Ready:
    // Ready alone must not commit the old positive reply.
    let intake = core
        .handle_intake_verified_authorized(manifest_request("push", 2, 1), &peer, Some(&leaf))
        .await;
    *arbiter.current.lock() = 8;
    let code = intake.write_with(|response| nack_of(response));
    assert_eq!(
        code,
        Some(CODE_INTERNAL),
        "stale tuple is refused with a typed NACK"
    );

    // Closed at handoff: refused as well.
    let intake = core
        .handle_intake_verified_authorized(manifest_request("push", 3, 1), &peer, Some(&leaf))
        .await;
    *arbiter.open.lock() = false;
    assert_eq!(
        intake.write_with(|response| nack_of(response)),
        Some(CODE_INTERNAL)
    );

    // A Pull's reply needs no handoff authorization.
    *arbiter.open.lock() = true;
    let pull = core
        .handle_intake_verified_authorized(manifest_request("pull", 4, 1), &peer, Some(&leaf))
        .await;
    assert!(!pull.reply.is_restricted());
}

#[tokio::test]
async fn physical_send_start_rechecks_admission_and_holds_no_guard_after_prepare() {
    let arbiter = FakeArbiter::new();
    let core = core_with(&arbiter, ConsentAllowlists::default()).await;
    let peer = HostId(PEER.to_string());
    let prepared = core
        .prepare_outbound_authorized(
            control_frame("cohort:manifest-reissue", "push"),
            &peer,
            1,
            &fingerprint(),
        )
        .await
        .expect("admitted at prepare");
    assert_eq!(
        arbiter.held.load(Ordering::SeqCst),
        0,
        "prepare holds no guard over its awaits"
    );

    // Open at start: the sync handoff runs with a ticket held, then it is released.
    let ran = prepared
        .send
        .start_send(|| arbiter.held.load(Ordering::SeqCst))
        .expect("start admitted");
    assert_eq!(ran, 1);
    assert_eq!(arbiter.held.load(Ordering::SeqCst), 0);

    // Closed AFTER prepare: the physical start is refused and nothing is handed off.
    *arbiter.open.lock() = false;
    let mut handed_off = false;
    let refused = prepared.send.start_send(|| handed_off = true);
    assert!(matches!(
        refused,
        Err(A2AError::CohortAdmissionRefused { .. })
    ));
    assert!(
        !handed_off,
        "no byte may reach the writer after a closed start"
    );

    // And a closed gate refuses at prepare, before any stamp.
    assert!(matches!(
        core.prepare_outbound_authorized(
            control_frame("cohort:manifest-reissue", "push"),
            &peer,
            1,
            &fingerprint(),
        )
        .await,
        Err(A2AError::CohortAdmissionRefused { .. })
    ));
}

struct HeldProbeSink {
    held: Arc<AtomicUsize>,
    seen: Mutex<Vec<usize>>,
}

impl ConsentRuptureSink for HeldProbeSink {
    fn append(&self, _frame: &IacFrame) -> Result<(), String> {
        self.seen.lock().push(self.held.load(Ordering::SeqCst));
        Ok(())
    }
}

#[tokio::test]
async fn denial_releases_the_shared_gate_before_the_slow_rejected_journal_append() {
    let arbiter = FakeArbiter::new();
    // Empty accept allowlist: an ordinary intent is denied (and journaled).
    let core = core_with(&arbiter, ConsentAllowlists::default()).await;
    let sink = Arc::new(HeldProbeSink {
        held: Arc::clone(&arbiter.held),
        seen: Mutex::new(Vec::new()),
    });
    core.install_rupture_sink(Arc::clone(&sink) as Arc<dyn ConsentRuptureSink>)
        .await;
    let request = A2AJsonRpcRequest::new("iac.deliver", control_frame("standard", "n/a"), 1)
        .with_boot_nonce(1);
    let (response, _) = core
        .handle_intake_verified(request, &PeerId::new(PEER), Some(&fingerprint()))
        .await;
    assert_eq!(nack_of(&response), Some(CODE_INTENT_DENIED));
    assert_eq!(
        sink.seen.lock().as_slice(),
        &[0],
        "the journal append ran with NO shared admission ticket held"
    );
    assert_eq!(arbiter.held.load(Ordering::SeqCst), 0);
}

#[test]
fn the_activity_type_no_longer_carries_a_mere_ready_positive_reply() {
    // A positive reply is authorized by `authorize_positive_reply(token)`, not an
    // `AdmissionActivity`; only Manifest / Ordinary activities remain.
    let activity = AdmissionActivity::Ordinary {
        direction: maos_a2a_core::cohort::AdmissionDirection::Inbound,
    };
    assert!(matches!(activity, AdmissionActivity::Ordinary { .. }));
}

// ---------------------------------------------------------------------------
// F4 / F5 — nonce before effects; the Send seam binds the SELECTED dial's leaf.
// ---------------------------------------------------------------------------

// Fails if a remote manifest request with an omitted or explicit-zero boot nonce can reach the
// arbiter (the pre-R3 request-side zero bypass): it must be refused with the typed
// `BootNonceRequired` fact, before any effect (no apply, no floor move).
#[tokio::test]
async fn an_omitted_or_zero_boot_nonce_is_refused_before_any_manifest_effect() {
    let arbiter = FakeArbiter::new();
    let core = core_with(&arbiter, ConsentAllowlists::default()).await;
    let peer = PeerId::new(PEER);
    let leaf = fingerprint();

    for (purpose, expected) in [
        ("push", ManifestPurpose::Push),
        ("pull", ManifestPurpose::Pull),
    ] {
        // `manifest_request` with nonce 0 is byte-identical to an omitted field: the wire
        // decoder defaults a missing `boot_nonce` to 0.
        let (response, _) = core
            .handle_intake_verified(manifest_request(purpose, 1, 0), &peer, Some(&leaf))
            .await;
        let A2AJsonRpcResponse::Nack(nack) = &response else {
            panic!("{purpose} with no nonce was admitted: {response:?}");
        };
        let refusal = nack
            .error
            .data
            .as_ref()
            .and_then(|data| ManifestRefusal::from_wire_data(data, expected))
            .unwrap_or_else(|| panic!("{purpose}: the refusal carries no typed fact: {nack:?}"));
        assert_eq!(refusal.class, ManifestRefusalClass::BootNonceRequired);
    }
    assert_eq!(*arbiter.current.lock(), 0, "a refused push applied nothing");

    // Control: the same request with the pinned nonzero nonce (`core_with` pins boot nonce 1)
    // takes the normal path, which also shows the refused requests recorded no nonce.
    let (applied, _) = core
        .handle_intake_verified(manifest_request("push", 2, 1), &peer, Some(&leaf))
        .await;
    assert!(matches!(applied, A2AJsonRpcResponse::Ack(_)), "{applied:?}");
    assert_eq!(*arbiter.current.lock(), 7);
}

/// Records the endpoint fingerprint each Send-seam team declaration is asked about.
#[derive(Default)]
struct LeafProbe {
    seen: Mutex<Vec<Option<PeerCertFingerprint>>>,
}

impl maos_a2a_core::CohortManifestGate for LeafProbe {
    fn consent_decision(
        &self,
        _seam: maos_a2a_core::CohortConsentSeam,
        _counterparty: &HostId,
        _acting_role: Option<&str>,
        _intent: &str,
        _sender_manifest_version: Option<u64>,
    ) -> maos_a2a_core::CohortConsentVerdict {
        maos_a2a_core::CohortConsentVerdict::Defer
    }

    fn apply_reissue(
        &self,
        _verified_peer: &HostId,
        _peer_boot_nonce: u64,
        _frame: &IacFrame,
    ) -> Result<maos_a2a_core::CohortReissueDisposition, maos_a2a_core::CohortReissueRejection>
    {
        unreachable!("an ordinary send never applies a reissue")
    }

    fn consent_and_team(
        &self,
        _seam: maos_a2a_core::CohortConsentSeam,
        _counterparty: &HostId,
        endpoint_fingerprint: Option<&PeerCertFingerprint>,
        _acting_role: Option<&str>,
        _intent: &str,
        _sender_manifest_version: Option<u64>,
    ) -> (maos_a2a_core::CohortConsentVerdict, Option<String>) {
        self.seen.lock().push(endpoint_fingerprint.cloned());
        (maos_a2a_core::CohortConsentVerdict::Defer, None)
    }
}

// Fails if the Send seam compares the declaration with the process-global leaf instead of the
// leaf of the dial actually selected (a dial held across a publication would then stamp the NEW
// declaration on a connection that presents the OLD leaf).
#[tokio::test]
async fn the_send_seam_binds_the_selected_dials_leaf_not_the_global_one() {
    let arbiter = FakeArbiter::new();
    let allow = ConsentAllowlists {
        send_allowlist: vec![A2AIntent::new("readonly")],
        accept_allowlist: vec![],
    };
    let global = PeerCertFingerprint::from_cert_der(b"global-new-leaf");
    let selected = PeerCertFingerprint::from_cert_der(b"selected-old-leaf");
    assert_ne!(global, selected);
    let probe = Arc::new(LeafProbe::default());
    let core =
        core_with(&arbiter, allow)
            .await
            .with_local_leaf_fingerprint(global.clone())
            .with_cohort_manifest_gate(
                Arc::clone(&probe) as Arc<dyn maos_a2a_core::CohortManifestGate>
            );
    let peer = HostId(PEER.to_string());

    core.prepare_outbound_authorized(control_frame("readonly", "none"), &peer, 1, &selected)
        .await
        .expect("an allowlisted ordinary frame is prepared");
    {
        let seen = probe.seen.lock();
        assert!(
            seen.contains(&Some(selected.clone())),
            "the declaration is judged against the selected dial's leaf: {seen:?}"
        );
        assert!(
            !seen.contains(&Some(global.clone())),
            "the process-global leaf must not be consulted for a selected dial: {seen:?}"
        );
    }

    // Control: the legacy entry point (no selected dial) uses the global leaf, so the probe can
    // tell the two apart.
    core.prepare_outbound(control_frame("readonly", "none"), &peer, 1)
        .await
        .expect("legacy prepare");
    assert!(probe.seen.lock().contains(&Some(global)));
}

// ---------------------------------------------------------------------------
// C5 signature-job gate at the router's Push decision point.
// ---------------------------------------------------------------------------

struct ScriptedGate {
    budget: AtomicUsize,
    asked: AtomicUsize,
    live: Arc<AtomicUsize>,
}

struct Job(Arc<AtomicUsize>);
impl Drop for Job {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl maos_a2a_core::ManifestSignatureGate for ScriptedGate {
    fn try_admit(&self, _peer: &HostId) -> Result<Box<dyn Send>, ManifestRefusal> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if self
            .budget
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_err()
        {
            return Err(ManifestRefusal::new(ManifestRefusalClass::Busy));
        }
        self.live.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(Job(Arc::clone(&self.live))))
    }
}

/// Plant (router.rs, the `ManifestPurpose::Push` arm): delete the `gate.try_admit(..)` match so
/// the arbiter is called without asking the gate -> the refused push below applies (`current`
/// becomes 7) and this test goes red.
#[tokio::test]
async fn a_push_the_signature_gate_refuses_reaches_no_arbiter_apply_and_gets_a_typed_busy() {
    let arbiter = FakeArbiter::new();
    let gate = Arc::new(ScriptedGate {
        budget: AtomicUsize::new(1),
        asked: AtomicUsize::new(0),
        live: Arc::new(AtomicUsize::new(0)),
    });
    let core =
        core_with(&arbiter, ConsentAllowlists::default())
            .await
            .with_signature_job_gate(
                Arc::clone(&gate) as Arc<dyn maos_a2a_core::ManifestSignatureGate>
            );
    let peer = PeerId::new(PEER);
    let host = HostId(PEER.to_string());
    let leaf = fingerprint();

    // Control: the admitted push applies, and its job slot is released after the apply.
    let (applied, _) = core
        .handle_intake_verified(manifest_request("push", 1, 1), &peer, Some(&leaf))
        .await;
    assert!(matches!(applied, A2AJsonRpcResponse::Ack(_)), "{applied:?}");
    assert_eq!(*arbiter.current.lock(), 7);
    assert_eq!(
        gate.live.load(Ordering::SeqCst),
        0,
        "the job slot is released when the apply returns"
    );

    // Exhausted: refused with the typed Busy fact, and the arbiter applied nothing.
    *arbiter.current.lock() = 0;
    let request = manifest_request("push", 2, 1);
    let (refused, _) = core
        .handle_intake_verified(request.clone(), &peer, Some(&leaf))
        .await;
    assert_eq!(nack_of(&refused), Some(CODE_INTERNAL));
    assert!(matches!(
        core.interpret_response_for_request(&host, &request, refused),
        Err(A2AError::ManifestRefusedAtPeer { refusal, .. })
            if refusal.class == ManifestRefusalClass::Busy
    ));
    assert_eq!(
        *arbiter.current.lock(),
        0,
        "a refused signature job reaches no verification"
    );
    assert_eq!(gate.asked.load(Ordering::SeqCst), 2);

    // A Pull carries no signature: it never asks the gate, even exhausted.
    let (pull, _) = core
        .handle_intake_verified(manifest_request("pull", 3, 1), &peer, Some(&leaf))
        .await;
    assert!(matches!(pull, A2AJsonRpcResponse::Ack(_)), "{pull:?}");
    assert_eq!(gate.asked.load(Ordering::SeqCst), 2);
}
