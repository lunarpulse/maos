//! Story 23.7 (revision 3, C5/C6) — the durable manifest floor, the admission
//! phases and the closer authorization, driven through the REAL production
//! entry points of `CohortManifestState`: `install_apply_audit` →
//! `install_cert_rotation` → `boot_admit`, then framed Push/Pull through the
//! scoped `CohortAdmissionArbiter`, local issue through `apply_reissue`, and the
//! real `PeerCertRotation` closer. Only the grace TIMER and the durable pin
//! PORT are injected (a manual timer; an in-memory `PinPersistence` that can
//! fail on demand). Authored only: nothing here was run by its author.

use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use ed25519_dalek::SigningKey;
use maos_a2a_core::tofu::{DurableManifest, ManifestWriteError, PinPersistence, PinRecord};
use maos_a2a_core::{
    A2APeerConfig, A2ARouterCore, AdmissionActivity, AdmissionDirection, AdmissionPhase,
    AdmissionRequest, CohortAdmissionArbiter, CohortReissueDisposition, InMemoryTofuPinStore,
    ManifestPurpose, ManifestRefusalClass, PeerCertFingerprint, PeerId, TofuPinStore,
};
use maos_cohort::rotation_courier::{CourierGate, CourierKind, GateRefusal};
use maos_cohort::{
    BootPolicy, CohortAuthority, CohortError, CohortManifest, CohortManifestControl,
    CohortManifestForkReason, CohortManifestState, CohortMember, ConsentMatrix, ConsentTuple,
    InMemoryApplyAuditSink, InMemoryCohortAuditSink, ManifestPhase, ManifestSignature,
    PinnedAuthorityKeys, PreparedLocalLeaf, PublicationRefusal, ReissueOutcome, RotationGraceTimer,
    COHORT_SCHEMA_V1, RESERVED_INTENT_HALT_RECEIPT, RESERVED_INTENT_REISSUE,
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

fn block_on<F: Future>(future: F) -> F::Output {
    let waker = std::task::Waker::noop();
    let mut context = Context::from_waker(waker);
    let mut future = Box::pin(future);
    match future.as_mut().poll(&mut context) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("in-memory pin-store futures never pend"),
    }
}

// ── injected seams ──────────────────────────────────────────────────────

#[derive(Clone, Copy)]
enum Fail {
    NotPublished,
    Uncertain,
}

/// A durable pin port that records only COMPLETE manifest images and can fail
/// the next write as `NotPublished` or `OutcomeUncertain` (nothing landed).
#[derive(Default)]
struct FloorPort {
    floor: Mutex<Option<DurableManifest>>,
    fail: Mutex<Option<Fail>>,
    commits: AtomicUsize,
}

impl FloorPort {
    fn floor(&self) -> Option<DurableManifest> {
        self.floor.lock().unwrap().clone()
    }
    fn fail_next(&self, fail: Fail) {
        *self.fail.lock().unwrap() = Some(fail);
    }
}

impl PinPersistence for FloorPort {
    fn load(&self) -> Vec<PinRecord> {
        Vec::new()
    }
    fn store(&self, _records: &[PinRecord]) -> Result<(), String> {
        Ok(())
    }
    fn fence(&self) -> Result<(), String> {
        Ok(())
    }
    fn load_manifest(&self) -> Option<DurableManifest> {
        self.floor()
    }
    fn commit_manifest_image(
        &self,
        _records: &[PinRecord],
        next: &DurableManifest,
        _covers: u64,
    ) -> Result<(), ManifestWriteError> {
        match self.fail.lock().unwrap().take() {
            Some(Fail::NotPublished) => Err(ManifestWriteError::NotPublished("injected".into())),
            Some(Fail::Uncertain) => Err(ManifestWriteError::OutcomeUncertain("injected".into())),
            None => {
                *self.floor.lock().unwrap() = Some(next.clone());
                self.commits.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
        }
    }
    fn records_promotion_marker(&self) -> bool {
        true
    }
}

#[derive(Default)]
struct ManualGraceTimer {
    armed: Mutex<Vec<(Duration, Box<dyn FnOnce() + Send>)>>,
}

impl RotationGraceTimer for ManualGraceTimer {
    fn schedule(&self, grace: Duration, on_expiry: Box<dyn FnOnce() + Send>) {
        self.armed.lock().unwrap().push((grace, on_expiry));
    }
}

impl ManualGraceTimer {
    fn armed(&self) -> Vec<Duration> {
        self.armed.lock().unwrap().iter().map(|(g, _)| *g).collect()
    }
    fn elapse(&self) {
        let armed: Vec<_> = std::mem::take(&mut *self.armed.lock().unwrap());
        for (_, on_expiry) in armed {
            on_expiry();
        }
    }
}

// ── fixtures ────────────────────────────────────────────────────────────

fn fingerprint(seed: u8) -> PeerCertFingerprint {
    PeerCertFingerprint::parse(&format!("sha256:{}", format!("{seed:02x}").repeat(32)))
        .expect("fixture fingerprint")
}

const LOCAL: &str = "host-a";
const PEER: &str = "host-b";

/// `peer_fp` is what the manifest declares for `host-b`; `t_stale` is the lease.
fn signed(version: u64, signer: &SigningKey, peer_fp: u8, t_stale: u64) -> String {
    let members = [(LOCAL, fingerprint(0xf0)), (PEER, fingerprint(peer_fp))];
    let tuples = |intent: &str| -> Vec<ConsentTuple> {
        members
            .iter()
            .map(|(host, _)| ConsentTuple {
                peer: (*host).into(),
                role: "worker".into(),
                intent: intent.into(),
            })
            .collect()
    };
    let manifest = CohortManifest {
        schema_version: COHORT_SCHEMA_V1,
        cohort_id: "story-23-7".into(),
        version,
        authority: CohortAuthority {
            threshold: 1,
            keys: vec![hex::encode(signer.verifying_key().to_bytes())],
        },
        members: members
            .iter()
            .map(|(host, fp)| CohortMember {
                host_id: (*host).into(),
                fingerprint: fp.wire(),
                roles: vec!["worker".into()],
                team: None,
            })
            .collect(),
        consent: ConsentMatrix {
            send: tuples("readonly"),
            accept: tuples("readonly"),
        },
        reserved_intents: vec![
            RESERVED_INTENT_REISSUE.into(),
            RESERVED_INTENT_HALT_RECEIPT.into(),
        ],
        t_stale_secs: t_stale,
        teams: None,
        signature: ManifestSignature { sig: String::new() },
        cross_team_consent: Vec::new(),
    }
    .signed_with(signer);
    toml::to_string(&manifest).expect("manifest serializes")
}

fn peer_config(peer: &str, fp: PeerCertFingerprint, endpoint: &str) -> A2APeerConfig {
    A2APeerConfig {
        peer_id: PeerId::new(peer),
        endpoint: endpoint.into(),
        cert_fingerprint: fp,
        profile: maos_a2a_core::A2AProfile::CrossHost,
        allowlists: maos_a2a_core::ConsentAllowlists {
            send_allowlist: Vec::new(),
            accept_allowlist: Vec::new(),
        },
        partition_timeout_secs: 30,
        consent_ttl_secs: 300,
    }
}

struct Node {
    state: Arc<CohortManifestState>,
    pins: Arc<InMemoryTofuPinStore>,
    port: Arc<FloorPort>,
    sink: Arc<InMemoryApplyAuditSink>,
    timer: Arc<ManualGraceTimer>,
    signer: SigningKey,
}

impl Node {
    /// Production order: load → install_apply_audit → install_cert_rotation.
    /// `boot_admit` is left to the test. Disk manifest is v1, `host-b` = 0xb1.
    fn staged() -> Self {
        Self::staged_with(0xb1, 0xb1)
    }

    /// `route_fp` is the configured plane-A route fingerprint of `host-b`;
    /// `pin_fp` is its persisted pin.
    fn staged_with(route_fp: u8, pin_fp: u8) -> Self {
        Self::staged_with_endpoint(route_fp, pin_fp, "tls://host-b:7443")
    }

    /// As [`Self::staged_with`], with the configured dial endpoint of `host-b`.
    fn staged_with_endpoint(route_fp: u8, pin_fp: u8, endpoint: &str) -> Self {
        let signer = SigningKey::from_bytes(&[7_u8; 32]);
        let disk = signed(1, &signer, 0xb1, 30);
        let pinned =
            PinnedAuthorityKeys::from_keys(vec![signer.verifying_key()]).expect("pinned authority");
        let audit = Arc::new(InMemoryCohortAuditSink::default());
        let state = Arc::new(
            CohortManifestState::load(
                HostId(LOCAL.into()),
                &disk,
                pinned,
                audit as Arc<dyn maos_cohort::CohortAuditSink>,
            )
            .expect("signed manifest loads"),
        );
        let port = Arc::new(FloorPort::default());
        let pins = Arc::new(
            InMemoryTofuPinStore::new()
                .with_persistence(Arc::clone(&port) as Arc<dyn PinPersistence>),
        );
        let tofu: Arc<dyn TofuPinStore> = pins.clone();
        let core = Arc::new(
            A2ARouterCore::try_new(
                vec![peer_config(PEER, fingerprint(route_fp), endpoint)],
                tofu,
            )
            .expect("peer config")
            .with_local_leaf_fingerprint(fingerprint(0xe0)),
        );
        block_on(pins.pin_first_contact(
            &PeerId::new(PEER),
            &fingerprint(pin_fp),
            &fingerprint(pin_fp),
            11,
        ))
        .expect("boot pin");
        let sink = Arc::new(InMemoryApplyAuditSink::default());
        let timer = Arc::new(ManualGraceTimer::default());
        state
            .install_apply_audit(Arc::clone(&sink) as Arc<dyn maos_cohort::CohortApplyAuditSink>)
            .expect("apply sink installs once");
        state
            .install_cert_rotation(
                Arc::clone(&pins),
                core,
                Arc::clone(&timer) as Arc<dyn RotationGraceTimer>,
                Duration::from_secs(5),
            )
            .expect("rotation installs");
        Self {
            state,
            pins,
            port,
            sink,
            timer,
            signer,
        }
    }

    fn booted() -> Self {
        let node = Self::staged();
        assert_eq!(
            node.state
                .boot_admit(BootPolicy::Fresh)
                .expect("fresh boot"),
            ManifestPhase::Ready
        );
        node
    }

    fn manifest(&self, version: u64, peer_fp: u8) -> String {
        signed(version, &self.signer, peer_fp, 30)
    }

    fn rows(&self, kind: &str) -> usize {
        self.sink
            .rows()
            .iter()
            .filter(|r| r.key().event_kind() == kind)
            .count()
    }
}

fn control_frame(from: &str, control: CohortManifestControl) -> IacFrame {
    let payload = control.telemetry_payload().expect("control payload");
    let address = FrameAddress {
        spirit_id: SpiritId::from("cohort"),
        host_id: Some(HostId(from.into())),
        role: None,
    };
    IacFrame {
        frame_id: [3; 16],
        timestamp_ns: 0,
        logical_clock: 1,
        from: address.clone(),
        to: smallvec![FrameAddress {
            spirit_id: SpiritId::from("cohort"),
            host_id: Some(HostId(LOCAL.into())),
            role: None,
        }],
        kind: FrameKind::TelemetryEvent,
        intent: IntentClass::Readonly,
        payload: FramePayload::TelemetryEvent(TelemetryEventPayload {
            event_type: payload.event_type,
            data: payload.data,
        }),
        auto_marker: FrameOrigin::SpiritAuto,
        consent_envelope: Some(ConsentEnvelope::with_fine_grained_intent(
            address,
            A2AIntent::new(RESERVED_INTENT_REISSUE),
        )),
        intent_lineage: IntentLineage::default(),
    }
}

fn push_frame(toml: &str) -> IacFrame {
    control_frame(
        PEER,
        CohortManifestControl::Push {
            manifest_toml: toml.into(),
        },
    )
}

fn ordinary_inbound() -> AdmissionActivity {
    AdmissionActivity::Ordinary {
        direction: AdmissionDirection::Inbound,
    }
}

fn refusal_class(
    result: Result<maos_a2a_core::AdmissionPermit, maos_a2a_core::ManifestRefusal>,
) -> ManifestRefusalClass {
    result.expect_err("admission must be refused").class
}

fn admit(
    state: &CohortManifestState,
    activity: AdmissionActivity,
    frame: Option<&IacFrame>,
) -> Result<maos_a2a_core::AdmissionPermit, maos_a2a_core::ManifestRefusal> {
    state.admit(&AdmissionRequest {
        activity,
        peer: None,
        frame,
    })
}

// ── boot ────────────────────────────────────────────────────────────────

#[test]
fn production_state_is_closed_until_boot_admit_installs_the_exact_floor() {
    let node = Node::staged();
    assert_eq!(node.state.phase(), ManifestPhase::Booting);
    assert_eq!(
        refusal_class(admit(&node.state, ordinary_inbound(), None)),
        ManifestRefusalClass::Unavailable
    );
    assert!(node.port.floor().is_none());

    assert_eq!(
        node.state.boot_admit(BootPolicy::Fresh).unwrap(),
        ManifestPhase::Ready
    );
    let floor = node
        .port
        .floor()
        .expect("a Fresh boot installs the floor")
        .floor;
    assert_eq!(floor.version, 1);
    assert_eq!(floor.canonical_hash, node.state.canonical_hash().unwrap());
    assert_eq!(node.rows("reissue_accepted"), 1);
    admit(&node.state, ordinary_inbound(), None).expect("Ready admits");
    // A second boot admission is refused, never re-run.
    assert!(node.state.boot_admit(BootPolicy::Fresh).is_err());
}

#[test]
fn normal_boot_without_a_floor_refuses_startup_and_stays_closed() {
    let node = Node::staged();
    let error = node.state.boot_admit(BootPolicy::Normal).unwrap_err();
    assert!(matches!(error, CohortError::EManifestBoot(_)), "{error:?}");
    assert_eq!(node.state.phase(), ManifestPhase::Booting);
    assert!(node.port.floor().is_none());
    assert_eq!(
        refusal_class(admit(&node.state, ordinary_inbound(), None)),
        ManifestRefusalClass::Unavailable
    );
}

#[test]
fn a_state_never_initialized_for_production_fails_the_arbiter_closed_but_stays_generic() {
    let signer = SigningKey::from_bytes(&[7_u8; 32]);
    let pinned = PinnedAuthorityKeys::from_keys(vec![signer.verifying_key()]).unwrap();
    let state = CohortManifestState::load(
        HostId(LOCAL.into()),
        &signed(1, &signer, 0xb1, 30),
        pinned,
        Arc::new(InMemoryCohortAuditSink::default()) as Arc<dyn maos_cohort::CohortAuditSink>,
    )
    .unwrap();
    assert_eq!(
        refusal_class(admit(&state, ordinary_inbound(), None)),
        ManifestRefusalClass::Unavailable
    );
    // Generic, non-daemon behavior is unchanged: in-memory apply, no floor.
    assert!(state.is_fresh());
    assert_eq!(
        state.apply_reissue(&signed(2, &signer, 0xb1, 30)).unwrap(),
        ReissueOutcome::Applied { version: 2 }
    );
}

#[test]
fn boot_with_a_disk_manifest_that_is_not_the_floor_enters_repair_only() {
    let node = Node::booted();
    node.state.apply_reissue(&node.manifest(2, 0xb1)).unwrap();
    // "Restart": a second state over the SAME durable port, disk still at v1.
    let signer = SigningKey::from_bytes(&[7_u8; 32]);
    let pinned = PinnedAuthorityKeys::from_keys(vec![signer.verifying_key()]).unwrap();
    let state = Arc::new(
        CohortManifestState::load(
            HostId(LOCAL.into()),
            &signed(1, &signer, 0xb1, 30),
            pinned,
            Arc::new(InMemoryCohortAuditSink::default()) as Arc<dyn maos_cohort::CohortAuditSink>,
        )
        .unwrap(),
    );
    let pins = Arc::new(
        InMemoryTofuPinStore::new()
            .with_persistence(Arc::clone(&node.port) as Arc<dyn PinPersistence>),
    );
    let core = Arc::new(
        A2ARouterCore::try_new(
            vec![peer_config(PEER, fingerprint(0xb1), "tls://host-b:7443")],
            pins.clone() as Arc<dyn TofuPinStore>,
        )
        .unwrap(),
    );
    state
        .install_apply_audit(Arc::new(InMemoryApplyAuditSink::default()))
        .unwrap();
    state
        .install_cert_rotation(
            pins,
            core,
            Arc::new(ManualGraceTimer::default()),
            Duration::from_secs(5),
        )
        .unwrap();
    assert_eq!(
        state.boot_admit(BootPolicy::Normal).unwrap(),
        ManifestPhase::RepairOnly
    );
    // RepairOnly: authenticated manifest repair ONLY.
    let pull_out = AdmissionActivity::Manifest {
        purpose: ManifestPurpose::Pull,
        direction: AdmissionDirection::Outbound,
    };
    let push_in = AdmissionActivity::Manifest {
        purpose: ManifestPurpose::Push,
        direction: AdmissionDirection::Inbound,
    };
    let pull_in = AdmissionActivity::Manifest {
        purpose: ManifestPurpose::Pull,
        direction: AdmissionDirection::Inbound,
    };
    assert_eq!(
        admit(&state, pull_out, None).unwrap().phase(),
        AdmissionPhase::RepairOnly
    );
    assert_eq!(
        admit(&state, push_in, None).unwrap().phase(),
        AdmissionPhase::RepairOnly
    );
    assert_eq!(
        refusal_class(admit(&state, pull_in, None)),
        ManifestRefusalClass::Unavailable
    );
    assert_eq!(
        refusal_class(admit(&state, ordinary_inbound(), None)),
        ManifestRefusalClass::Unavailable
    );
}

// ── the one comparator ──────────────────────────────────────────────────

#[test]
fn push_advances_the_floor_opens_one_window_with_derived_grace_and_a_retry_adds_none() {
    let node = Node::booted();
    let v2 = node.manifest(2, 0xb2);
    assert_eq!(
        node.state.apply_reissue(&v2).unwrap(),
        ReissueOutcome::Applied { version: 2 }
    );
    assert_eq!(node.state.phase(), ManifestPhase::Ready);
    assert_eq!(node.port.floor().unwrap().floor.version, 2);
    assert_eq!(node.rows("reissue_accepted"), 2);
    assert_eq!(node.rows("window_opened"), 1);
    // G = cold T_grace base (5 s here) + the CANDIDATE's confirmation interval
    // ((30 + 1) / 2 = 15 s): 20 s, armed exactly once.
    assert_eq!(node.timer.armed(), vec![Duration::from_secs(20)]);
    assert_eq!(
        node.pins.rotation_next(&PeerId::new(PEER)),
        Some(fingerprint(0xb2))
    );
    // Exact retry: a confirmation of a complete state; no second window, row
    // or closer, and never a second Applied.
    assert_eq!(
        node.state.apply_reissue(&v2).unwrap(),
        ReissueOutcome::Confirmed { version: 2 }
    );
    assert_eq!(node.rows("window_opened"), 1);
    assert_eq!(node.timer.armed().len(), 1);
}

#[test]
fn every_origin_rejects_through_the_same_comparator_keeping_class_and_changing_nothing() {
    let node = Node::booted();
    node.state.apply_reissue(&node.manifest(2, 0xb2)).unwrap();
    let commits = node.port.commits.load(Ordering::SeqCst);
    let rows = node.sink.rows().len();

    // Lower version (local issue path) → regression.
    let error = node
        .state
        .issue_reissue(&node.manifest(1, 0xb1))
        .unwrap_err();
    assert!(
        matches!(
            error,
            CohortError::ECohortManifestFork {
                reason: CohortManifestForkReason::VersionRegression,
                ..
            }
        ),
        "{error:?}"
    );
    // Equal version, different body (framed Push path) → fork, typed class.
    let fork = node.manifest(2, 0xb3);
    let permit = admit(
        &node.state,
        AdmissionActivity::Manifest {
            purpose: ManifestPurpose::Push,
            direction: AdmissionDirection::Inbound,
        },
        None,
    )
    .unwrap();
    drop(permit);
    let refusal = node
        .state
        .apply_manifest(&HostId(PEER.into()), 5, &push_frame(&fork), None)
        .unwrap_err();
    assert_eq!(refusal.class, ManifestRefusalClass::Fork);
    assert_eq!(refusal.floor_version, Some(2));
    assert_eq!(refusal.rejected_version, Some(2));
    // Below the floor through the framed path keeps its own class.
    let below = node
        .state
        .apply_manifest(
            &HostId(PEER.into()),
            5,
            &push_frame(&node.manifest(1, 0xb1)),
            None,
        )
        .unwrap_err();
    assert_eq!(below.class, ManifestRefusalClass::BelowFloor);

    assert_eq!(node.state.phase(), ManifestPhase::Ready);
    assert_eq!(node.port.commits.load(Ordering::SeqCst), commits);
    assert_eq!(node.port.floor().unwrap().floor.version, 2);
    assert_eq!(node.state.version().unwrap(), 2);
    assert_eq!(node.timer.armed().len(), 1, "a rejection opens no window");
    assert_eq!(node.sink.rows().len(), rows);
}

// ── durability outcomes ─────────────────────────────────────────────────

#[test]
fn not_published_leaves_the_prior_floor_ready_and_unchanged() {
    let node = Node::booted();
    node.port.fail_next(Fail::NotPublished);
    let error = node
        .state
        .apply_reissue(&node.manifest(2, 0xb2))
        .unwrap_err();
    assert!(
        matches!(error, CohortError::EManifestFloorNotDurable(_)),
        "{error:?}"
    );
    assert_eq!(node.state.phase(), ManifestPhase::Ready);
    assert_eq!(node.port.floor().unwrap().floor.version, 1);
    assert_eq!(node.state.version().unwrap(), 1);
    assert_eq!(node.rows("window_opened"), 0);
    assert!(node.timer.armed().is_empty());
}

#[test]
fn an_uncertain_floor_write_admits_only_the_identical_artifact_until_it_completes() {
    let node = Node::booted();
    let v2 = node.manifest(2, 0xb2);
    node.port.fail_next(Fail::Uncertain);
    node.state.apply_reissue(&v2).unwrap_err();
    assert_eq!(node.state.phase(), ManifestPhase::FloorWriteUncertain);
    assert_eq!(node.port.floor().unwrap().floor.version, 1);
    assert_eq!(
        node.state.version().unwrap(),
        1,
        "the uncertain artifact is no floor and no cache"
    );
    assert_eq!(
        refusal_class(admit(&node.state, ordinary_inbound(), None)),
        ManifestRefusalClass::FloorNotDurable
    );
    // A different (even higher) artifact is refused; it is not an admitted floor.
    let other = node.manifest(3, 0xb3);
    node.state.apply_reissue(&other).unwrap_err();
    assert_eq!(node.state.phase(), ManifestPhase::FloorWriteUncertain);
    // Only the identical framed Push passes admission, as the exact retry.
    let push_in = AdmissionActivity::Manifest {
        purpose: ManifestPurpose::Push,
        direction: AdmissionDirection::Inbound,
    };
    assert_eq!(
        refusal_class(admit(&node.state, push_in, Some(&push_frame(&other)))),
        ManifestRefusalClass::FloorNotDurable
    );
    let permit = admit(&node.state, push_in, Some(&push_frame(&v2))).unwrap();
    assert_eq!(permit.phase(), AdmissionPhase::ExactRetry);
    drop(permit);
    assert_eq!(
        node.state.apply_reissue(&v2).unwrap(),
        ReissueOutcome::Applied { version: 2 }
    );
    assert_eq!(node.state.phase(), ManifestPhase::Ready);
    assert_eq!(node.port.floor().unwrap().floor.version, 2);
    assert_eq!(node.rows("window_opened"), 1);
}

#[test]
fn audit_failure_after_the_floor_withdraws_service_and_an_exact_retry_completes_without_a_second_window(
) {
    let node = Node::booted();
    let v2 = node.manifest(2, 0xb2);
    node.sink.fail_next(1);
    node.state.apply_reissue(&v2).unwrap_err();
    // The floor advanced; the old cache must NOT keep serving even though its
    // lease says fresh.
    assert_eq!(node.port.floor().unwrap().floor.version, 2);
    assert_eq!(node.state.phase(), ManifestPhase::RepairOnly);
    assert_eq!(node.state.version().unwrap(), 1);
    assert!(!node.state.is_fresh());
    assert_eq!(
        node.pins.rotation_next(&PeerId::new(PEER)),
        Some(fingerprint(0xb2))
    );
    assert_eq!(node.timer.armed().len(), 1);
    // Closed phase: no reverse Push; an outbound Pull remains.
    let peer = HostId(PEER.into());
    assert_eq!(
        node.state.route_generation(&peer, CourierKind::ReversePush),
        Err(GateRefusal::PhaseForbidden)
    );
    node.state
        .route_generation(&peer, CourierKind::ScheduledPull)
        .expect("RepairOnly may Pull");
    // A due closer while withdrawn promotes NOTHING and resets NOTHING.
    node.timer.elapse();
    assert_eq!(
        node.pins
            .get_pin_sync(&PeerId::new(PEER))
            .unwrap()
            .fingerprint,
        fingerprint(0xb1)
    );
    assert_eq!(
        node.pins.rotation_next(&PeerId::new(PEER)),
        Some(fingerprint(0xb2))
    );

    // Exact retry: completes the projection and the set from the stored plan.
    assert_eq!(
        node.state.apply_reissue(&v2).unwrap(),
        ReissueOutcome::Applied { version: 2 }
    );
    assert_eq!(node.state.phase(), ManifestPhase::Ready);
    assert_eq!(node.state.version().unwrap(), 2);
    assert_eq!(
        node.rows("window_opened"),
        1,
        "exactly one occurrence per peer window"
    );
    assert_eq!(node.rows("reissue_accepted"), 2);
    // The deferred closer was re-armed against its ORIGINAL deadline (not a
    // fresh G) and, once due, promotes under admission.
    assert_eq!(node.timer.armed().len(), 1);
    node.timer.elapse();
    assert_eq!(
        node.pins
            .get_pin_sync(&PeerId::new(PEER))
            .unwrap()
            .fingerprint,
        fingerprint(0xb2)
    );
    assert_eq!(node.pins.rotation_next(&PeerId::new(PEER)), None);
}

// ── scoped arbiter wiring ───────────────────────────────────────────────

#[test]
fn an_admitted_pull_reserves_the_reverse_push_before_the_ack_and_coalesces() {
    let node = Node::booted();
    let peer = HostId(PEER.into());
    let pull = control_frame(
        PEER,
        CohortManifestControl::Pull {
            known_version: 1,
            known_hash: hex::encode(node.state.canonical_hash().unwrap()),
        },
    );
    let activity = AdmissionActivity::Manifest {
        purpose: ManifestPurpose::Pull,
        direction: AdmissionDirection::Inbound,
    };
    for _ in 0..2 {
        let permit = admit(&node.state, activity, Some(&pull)).unwrap();
        let applied = node
            .state
            .apply_manifest(&peer, 5, &pull, Some(&permit))
            .unwrap();
        assert_eq!(applied.disposition, CohortReissueDisposition::PullRequested);
        assert!(applied.token.is_none());
    }
    assert_eq!(node.state.courier().pending_len(), 1);
    // No stale artifact is queued for the legacy drain while bound.
    assert!(node.state.take_pull_requests().unwrap().is_empty());
}

#[test]
fn the_positive_reply_token_binds_the_exact_tuple_and_epoch() {
    let node = Node::booted();
    let peer = HostId(PEER.into());
    let applied = node
        .state
        .apply_manifest(&peer, 5, &push_frame(&node.manifest(2, 0xb2)), None)
        .unwrap();
    assert_eq!(
        applied.disposition,
        CohortReissueDisposition::Applied { version: 2 }
    );
    let token = applied
        .token
        .expect("a successful Push names its admitted tuple");
    node.state
        .authorize_positive_reply(&peer, &token)
        .expect("Ready and the same tuple");
    assert!(node.state.artifact_receipt_secs(&peer).is_some());
    // A later apply moves the tuple and epoch: the old token authorizes nothing.
    node.state.apply_reissue(&node.manifest(3, 0xb2)).unwrap();
    assert!(node.state.authorize_positive_reply(&peer, &token).is_err());
}

#[test]
fn the_courier_gate_requires_a_signed_member_and_a_real_dialable_route() {
    let node = Node::booted();
    let peer = HostId(PEER.into());
    node.state
        .route_generation(&peer, CourierKind::ReversePush)
        .expect("signed + configured + nonzero endpoint");
    assert_eq!(
        node.state
            .route_generation(&HostId("host-z".into()), CourierKind::ScheduledPull),
        Err(GateRefusal::NotSigned)
    );
    // The generation folds the epoch: a transition makes outstanding tickets stale.
    let before = node
        .state
        .route_generation(&peer, CourierKind::ReversePush)
        .unwrap();
    node.state.apply_reissue(&node.manifest(2, 0xb2)).unwrap();
    let after = node
        .state
        .route_generation(&peer, CourierKind::ReversePush)
        .unwrap();
    assert_ne!(before, after);
}

// ── local publication (linearization point L) ───────────────────────────

#[test]
fn publication_rechecks_ready_instance_and_the_exact_prepared_fingerprint() {
    let node = Node::booted();
    // Serving 0xe0, declared 0xf0: a pending declaration with instance 1.
    let declaration = node.state.local_declaration().expect("declared != serving");
    assert_eq!(declaration.fingerprint, fingerprint(0xf0));
    let prepared = PreparedLocalLeaf {
        fingerprint: declaration.fingerprint.clone(),
        instance: declaration.instance,
        prepared_generation: 9,
    };
    let mut guard = node
        .state
        .begin_local_publication(&prepared)
        .expect("Ready, exact");
    {
        let permit = guard.permit();
        assert!(Arc::ptr_eq(permit.authority(), &node.state.authority()));
        assert_eq!(permit.prepared_generation(), 9);
        assert_eq!(permit.declaration_instance(), declaration.instance);
        assert_eq!(permit.fingerprint(), &prepared.fingerprint);
    }
    drop(guard);

    let wrong_instance = PreparedLocalLeaf {
        instance: declaration.instance + 1,
        ..prepared.clone()
    };
    assert_eq!(
        node.state.begin_local_publication(&wrong_instance).err(),
        Some(PublicationRefusal::DeclarationChanged)
    );
    let wrong_leaf = PreparedLocalLeaf {
        fingerprint: fingerprint(0xe1),
        ..prepared.clone()
    };
    assert_eq!(
        node.state.begin_local_publication(&wrong_leaf).err(),
        Some(PublicationRefusal::FingerprintMismatch)
    );
    // Withdrawn admission refuses publication outright.
    node.sink.fail_next(1);
    node.state
        .apply_reissue(&node.manifest(2, 0xb2))
        .unwrap_err();
    assert_eq!(
        node.state.begin_local_publication(&prepared).err(),
        Some(PublicationRefusal::NotReady(ManifestPhase::RepairOnly))
    );
}

#[test]
fn the_repin_door_runs_only_inside_ready_or_repair_only() {
    let node = Node::staged();
    assert!(
        node.state.repin_permit(&PeerId::new(PEER)).is_err(),
        "Booting is closed"
    );
    node.state.boot_admit(BootPolicy::Fresh).unwrap();
    let permit = node.state.repin_permit(&PeerId::new(PEER)).expect("Ready");
    drop(permit);
    assert!(
        node.state.repin_permit(&PeerId::new("host-z")).is_err(),
        "not a signed member"
    );
}

// ── R3 repair negatives ─────────────────────────────────────────────────

/// A "restart": a second state over the SAME durable port and a fresh audit
/// sink, disk still at v1 (host-b = 0xb1), configured route/pin as given.
fn restart_over(node: &Node) -> (Arc<CohortManifestState>, Arc<InMemoryApplyAuditSink>) {
    let signer = SigningKey::from_bytes(&[7_u8; 32]);
    let pinned = PinnedAuthorityKeys::from_keys(vec![signer.verifying_key()]).unwrap();
    let state = Arc::new(
        CohortManifestState::load(
            HostId(LOCAL.into()),
            &signed(1, &signer, 0xb1, 30),
            pinned,
            Arc::new(InMemoryCohortAuditSink::default()) as Arc<dyn maos_cohort::CohortAuditSink>,
        )
        .unwrap(),
    );
    let pins = Arc::new(
        InMemoryTofuPinStore::new()
            .with_persistence(Arc::clone(&node.port) as Arc<dyn PinPersistence>),
    );
    let core = Arc::new(
        A2ARouterCore::try_new(
            vec![peer_config(PEER, fingerprint(0xb1), "tls://host-b:7443")],
            pins.clone() as Arc<dyn TofuPinStore>,
        )
        .unwrap(),
    );
    let sink = Arc::new(InMemoryApplyAuditSink::default());
    state
        .install_apply_audit(Arc::clone(&sink) as Arc<dyn maos_cohort::CohortApplyAuditSink>)
        .unwrap();
    state
        .install_cert_rotation(
            pins,
            core,
            Arc::new(ManualGraceTimer::default()),
            Duration::from_secs(5),
        )
        .unwrap();
    (state, sink)
}

#[test]
fn boot_is_not_ready_when_the_configured_route_differs_from_the_signed_declaration() {
    // Signed v1 declares host-b = 0xb1; the configured route says 0xb9.
    let node = Node::staged_with(0xb9, 0xb1);
    assert_eq!(
        node.state.boot_admit(BootPolicy::Fresh).unwrap(),
        ManifestPhase::RepairOnly
    );
    assert_eq!(
        refusal_class(admit(&node.state, ordinary_inbound(), None)),
        ManifestRefusalClass::Unavailable
    );
}

#[test]
fn boot_is_not_ready_when_the_persisted_pin_differs_from_the_signed_declaration() {
    // Pin on 0xb2, route and declaration on 0xb1, no window tracked.
    let node = Node::staged_with(0xb1, 0xb2);
    assert_eq!(
        node.state.boot_admit(BootPolicy::Fresh).unwrap(),
        ManifestPhase::RepairOnly
    );
    assert!(node.state.audit_failure().is_some());
    assert!(
        node.timer.armed().is_empty(),
        "boot never opens or re-arms a window"
    );
}

#[test]
fn boot_refuses_an_empty_or_foreign_stored_plan_before_touching_the_ledger() {
    for bad_plan in [Vec::new(), b"[]".to_vec(), b"not json".to_vec()] {
        let node = Node::booted();
        let floor = node.port.floor().expect("floor installed").floor;
        *node.port.floor.lock().unwrap() = Some(DurableManifest {
            floor,
            apply_plan: bad_plan,
        });
        let (state, sink) = restart_over(&node);
        assert_eq!(
            state.boot_admit(BootPolicy::Normal).unwrap(),
            ManifestPhase::RepairOnly
        );
        assert!(sink.rows().is_empty(), "no ledger row for an unproven plan");
    }
}

#[test]
fn an_exact_retry_is_refused_unless_the_peer_pin_nonce_is_current() {
    let node = Node::booted();
    let v2 = node.manifest(2, 0xb2);
    node.port.fail_next(Fail::Uncertain);
    node.state.apply_reissue(&v2).unwrap_err();
    assert_eq!(node.state.phase(), ManifestPhase::FloorWriteUncertain);
    let peer = HostId(PEER.into());
    // The pin was taken at boot_nonce 11; a retry delivered under another
    // nonce is not the same peer generation.
    let refusal = node
        .state
        .apply_manifest(&peer, 99, &push_frame(&v2), None)
        .unwrap_err();
    assert_eq!(refusal.class, ManifestRefusalClass::FloorNotDurable);
    assert_eq!(node.state.phase(), ManifestPhase::FloorWriteUncertain);
    assert_eq!(node.port.floor().unwrap().floor.version, 1);
    // An unknown peer has no pin at all.
    let stranger = HostId("host-z".into());
    assert!(node
        .state
        .apply_manifest(&stranger, 11, &push_frame(&v2), None)
        .is_err());
    let applied = node
        .state
        .apply_manifest(&peer, 11, &push_frame(&v2), None)
        .unwrap();
    assert_eq!(
        applied.disposition,
        CohortReissueDisposition::Applied { version: 2 }
    );
    assert_eq!(node.state.phase(), ManifestPhase::Ready);
}

#[test]
fn exact_retry_admission_takes_the_ticket_first_and_refuses_a_different_artifact() {
    let node = Node::booted();
    let v2 = node.manifest(2, 0xb2);
    node.port.fail_next(Fail::Uncertain);
    node.state.apply_reissue(&v2).unwrap_err();
    let push_in = AdmissionActivity::Manifest {
        purpose: ManifestPurpose::Push,
        direction: AdmissionDirection::Inbound,
    };
    // Same frame shape, different artifact: refused, and the refused attempt
    // holds no ticket (a later exclusive retry is not blocked by it).
    assert_eq!(
        refusal_class(admit(
            &node.state,
            push_in,
            Some(&push_frame(&node.manifest(2, 0xb3)))
        )),
        ManifestRefusalClass::FloorNotDurable
    );
    assert_eq!(
        node.state.apply_reissue(&v2).unwrap(),
        ReissueOutcome::Applied { version: 2 }
    );
}

// Fails if the courier gate stops refusing the local host itself (a self-route would dial the
// daemon's own listener) — the signed-member check has two independent terms, and the other
// test only reaches the "not in the roster" one.
#[test]
fn the_courier_gate_never_routes_to_the_local_host() {
    let node = Node::booted();
    for kind in [CourierKind::ScheduledPull, CourierKind::ReversePush] {
        assert_eq!(
            node.state.route_generation(&HostId(LOCAL.into()), kind),
            Err(GateRefusal::NotSigned),
            "{kind:?}"
        );
    }
}

// Fails if a roster `:0` placeholder endpoint counts as a dialable route: R3 §4 "roster `:0`
// placeholders are not routes". The member is signed and configured; only the port is zero.
#[test]
fn a_zero_port_placeholder_endpoint_is_not_a_dialable_route() {
    let node = Node::staged_with_endpoint(0xb1, 0xb1, "tls://host-b:0");
    assert_eq!(
        node.state
            .boot_admit(BootPolicy::Fresh)
            .expect("fresh boot"),
        ManifestPhase::Ready
    );
    let peer = HostId(PEER.into());
    for kind in [CourierKind::ScheduledPull, CourierKind::ReversePush] {
        assert_eq!(
            node.state.route_generation(&peer, kind),
            Err(GateRefusal::ZeroRoute),
            "{kind:?}"
        );
    }
    // Control: the same node with a real port routes.
    let real = Node::booted();
    real.state
        .route_generation(&peer, CourierKind::ScheduledPull)
        .expect("a nonzero endpoint is a route");
}
