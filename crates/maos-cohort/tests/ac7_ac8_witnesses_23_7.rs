//! Story 23.7 — AC7 (replay floor and admission) and the cohort half of AC8 (two-window
//! apply crash/reopen boundaries), driven through the REAL production entry points of
//! `CohortManifestState`: `install_apply_audit` → `install_cert_rotation` → `boot_admit`,
//! framed Push through `apply_manifest`, local issue through `issue_reissue`, and the scoped
//! `CohortAdmissionArbiter`.
//!
//! Only three seams are injected: a manual grace timer, a durable pin PORT that keeps whole
//! images (pins, floor, plan) and can fail the next floor write, and an apply-audit ledger
//! that can fail at a chosen call. "Restart" builds a brand-new state over the SAME port and
//! the SAME ledger, so reopened state is what the previous process left, never what it kept in
//! memory. Threads are released by state transitions the test waits for, not by elapsed time.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::thread;
use std::time::Duration;

use ed25519_dalek::SigningKey;
use maos_a2a_core::tofu::{DurableManifest, ManifestWriteError, PinPersistence, PinRecord};
use maos_a2a_core::{
    A2APeerConfig, A2ARouterCore, AdmissionActivity, AdmissionDirection, AdmissionPhase,
    AdmissionRequest, CohortAdmissionArbiter, CohortReissueDisposition, InMemoryTofuPinStore,
    ManifestPurpose, ManifestRefusalClass, PeerCertFingerprint, PeerId, TofuPinStore,
};
use maos_cohort::{
    BootPolicy, CohortApplyAuditSink, CohortAuditEvent, CohortAuditSink, CohortAuthority,
    CohortError, CohortManifest, CohortManifestControl, CohortManifestForkReason,
    CohortManifestState, CohortMember, ConsentMatrix, ConsentTuple, InMemoryApplyAuditSink,
    InMemoryCohortAuditSink, ManifestPhase, ManifestSignature, PinnedAuthorityKeys, ReissueOutcome,
    RotationGraceTimer, COHORT_SCHEMA_V1, RESERVED_INTENT_HALT_RECEIPT, RESERVED_INTENT_REISSUE,
};
use maos_domain::frame::{
    ConsentEnvelope, FrameAddress, FramePayload, IacFrame, TelemetryEventPayload,
};
use maos_domain::invariants::i1::IntentClass;
use maos_domain::invariants::i13::IntentLineage;
use maos_domain::invariants::i3::FrameOrigin;
use maos_domain::invariants::i8::A2AIntent;
use maos_iac::adapter::transparency_log::{
    ApplyAuditError, ApplyAuditRecord, ApplyAuditWrite, ApplyCompletion, ApplyTuple,
};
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

/// Bounded by iterations, never by time: every pass yields so the other thread can run.
fn wait_until(mut condition: impl FnMut() -> bool) {
    for _ in 0..5_000_000_u32 {
        if condition() {
            return;
        }
        thread::yield_now();
    }
    panic!("the awaited state transition never happened");
}

// ── injected seams ──────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug)]
enum Fail {
    NotPublished,
    Uncertain,
    /// The image is durable and the floor advanced; only the fence cleanup failed.
    Cleanup,
}

#[derive(Default, Clone)]
struct Image {
    records: Vec<PinRecord>,
    floor: Option<DurableManifest>,
}

/// A durable port that keeps WHOLE images, so a restart reloads exactly what was committed.
/// A failed write (`NotPublished`, `Uncertain`) lands nothing.
#[derive(Default)]
struct DurablePort {
    image: Mutex<Image>,
    fail: Mutex<Option<Fail>>,
    commits: AtomicUsize,
}

impl DurablePort {
    fn floor(&self) -> Option<DurableManifest> {
        self.image.lock().unwrap().floor.clone()
    }
    fn commits(&self) -> usize {
        self.commits.load(Ordering::SeqCst)
    }
    fn fail_next(&self, fail: Fail) {
        *self.fail.lock().unwrap() = Some(fail);
    }
    /// Rewrite the stored floor's manifest schema in place (a store that already took a
    /// higher-schema manifest).
    fn rewrite_schema(&self, schema: u64) {
        let mut image = self.image.lock().unwrap();
        image
            .floor
            .as_mut()
            .expect("a floor to rewrite")
            .floor
            .schema = schema;
    }
    fn land(&self, records: &[PinRecord], next: &DurableManifest) {
        let mut image = self.image.lock().unwrap();
        image.records = records.to_vec();
        image.floor = Some(next.clone());
        self.commits.fetch_add(1, Ordering::SeqCst);
    }
}

impl PinPersistence for DurablePort {
    fn load(&self) -> Vec<PinRecord> {
        self.image.lock().unwrap().records.clone()
    }
    fn store(&self, records: &[PinRecord]) -> Result<(), String> {
        self.image.lock().unwrap().records = records.to_vec();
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
        records: &[PinRecord],
        next: &DurableManifest,
        _covers: u64,
    ) -> Result<(), ManifestWriteError> {
        match self.fail.lock().unwrap().take() {
            Some(Fail::NotPublished) => Err(ManifestWriteError::NotPublished("injected".into())),
            Some(Fail::Uncertain) => Err(ManifestWriteError::OutcomeUncertain("injected".into())),
            Some(Fail::Cleanup) => {
                self.land(records, next);
                Err(ManifestWriteError::DurableCleanupFailed("injected".into()))
            }
            None => {
                self.land(records, next);
                Ok(())
            }
        }
    }
    fn records_promotion_marker(&self) -> bool {
        true
    }
}

/// Where the apply ledger fails next. `Complete(kind, n)` fails the n-th completion call of
/// that event kind counted from [`Ledger::arm`], BEFORE it inserts anything.
#[derive(Clone, Copy, Debug)]
enum Stop {
    Retire,
    Complete(&'static str, usize),
}

#[derive(Default)]
struct Script {
    stop: Option<Stop>,
    seen: HashMap<String, usize>,
}

/// The in-memory apply ledger plus one scripted failure. It survives a "restart".
#[derive(Default)]
struct Ledger {
    inner: InMemoryApplyAuditSink,
    script: Mutex<Script>,
}

impl Ledger {
    fn arm(&self, stop: Stop) {
        let mut script = self.script.lock().unwrap();
        script.stop = Some(stop);
        script.seen.clear();
    }
    fn rows(&self) -> Vec<ApplyAuditRecord> {
        self.inner.rows()
    }
    /// Rows of one admitted tuple version and event kind.
    fn kind_rows(&self, version: u64, kind: &str) -> Vec<ApplyAuditRecord> {
        self.rows()
            .into_iter()
            .filter(|row| row.key().tuple().version == version && row.key().event_kind() == kind)
            .collect()
    }
}

impl CohortApplyAuditSink for Ledger {
    fn complete(&self, record: &ApplyAuditRecord) -> Result<ApplyAuditWrite, ApplyAuditError> {
        let kind = record.key().event_kind().to_string();
        let fire = {
            let mut script = self.script.lock().unwrap();
            let count = {
                let seen = script.seen.entry(kind.clone()).or_insert(0);
                *seen += 1;
                *seen
            };
            let fire = matches!(
                &script.stop,
                Some(Stop::Complete(want, nth)) if *want == kind && *nth == count
            );
            if fire {
                script.stop = None;
            }
            fire
        };
        if fire {
            return Err(ApplyAuditError::Invalid("injected completion failure"));
        }
        self.inner.complete(record)
    }
    fn state(&self, record: &ApplyAuditRecord) -> Result<ApplyCompletion, ApplyAuditError> {
        self.inner.state(record)
    }
    fn retire_superseded(
        &self,
        authority: &str,
        host: &str,
        current: &ApplyTuple,
    ) -> Result<usize, ApplyAuditError> {
        {
            let mut script = self.script.lock().unwrap();
            if matches!(script.stop, Some(Stop::Retire)) {
                script.stop = None;
                return Err(ApplyAuditError::Invalid("injected retire failure"));
            }
        }
        self.inner.retire_superseded(authority, host, current)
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
    fn armed(&self) -> usize {
        self.armed.lock().unwrap().len()
    }
}

// ── fixtures ────────────────────────────────────────────────────────────

const LOCAL: &str = "host-a";
const B: &str = "host-b";
const C: &str = "host-c";
/// The configured plane-A route and persisted pin of every peer before any rotation.
const OLD: [(&str, u8); 2] = [(B, 0xb1), (C, 0xc1)];

fn fingerprint(seed: u8) -> PeerCertFingerprint {
    PeerCertFingerprint::parse(&format!("sha256:{}", format!("{seed:02x}").repeat(32)))
        .expect("fixture fingerprint")
}

fn signer() -> SigningKey {
    SigningKey::from_bytes(&[7_u8; 32])
}

/// One signed schema-1 manifest: `host-b` declares `b`, `host-c` declares `c`.
fn manifest(version: u64, b: u8, c: u8) -> String {
    let members = [
        (LOCAL, fingerprint(0xf0)),
        (B, fingerprint(b)),
        (C, fingerprint(c)),
    ];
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
    let signed = CohortManifest {
        schema_version: COHORT_SCHEMA_V1,
        cohort_id: "story-23-7".into(),
        version,
        authority: CohortAuthority {
            threshold: 1,
            keys: vec![hex::encode(signer().verifying_key().to_bytes())],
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
        t_stale_secs: 30,
        teams: None,
        signature: ManifestSignature { sig: String::new() },
        cross_team_consent: Vec::new(),
    }
    .signed_with(&signer());
    toml::to_string(&signed).expect("manifest serializes")
}

fn peer_config(peer: &str, seed: u8) -> A2APeerConfig {
    A2APeerConfig {
        peer_id: PeerId::new(peer),
        endpoint: format!("tls://{peer}:7443"),
        cert_fingerprint: fingerprint(seed),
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
    port: Arc<DurablePort>,
    ledger: Arc<Ledger>,
    audit: Arc<InMemoryCohortAuditSink>,
    timer: Arc<ManualGraceTimer>,
}

/// A process over `port` and `ledger` whose on-disk manifest is `disk`: production order
/// (load → install_apply_audit → install_cert_rotation), `boot_admit` left to the caller.
/// Pins are restored from whatever the port durably holds; an empty port gets first-contact
/// pins for the OLD fingerprints, as a first boot would.
fn stage(port: &Arc<DurablePort>, ledger: &Arc<Ledger>, disk: &str) -> Node {
    let pinned =
        PinnedAuthorityKeys::from_keys(vec![signer().verifying_key()]).expect("pinned authority");
    let audit = Arc::new(InMemoryCohortAuditSink::default());
    let state = Arc::new(
        CohortManifestState::load(
            HostId(LOCAL.into()),
            disk,
            pinned,
            Arc::clone(&audit) as Arc<dyn CohortAuditSink>,
        )
        .expect("signed manifest loads"),
    );
    let pins = Arc::new(
        InMemoryTofuPinStore::new().with_persistence(Arc::clone(port) as Arc<dyn PinPersistence>),
    );
    let stored = port.load();
    if stored.is_empty() {
        for (peer, seed) in OLD {
            block_on(pins.pin_first_contact(
                &PeerId::new(peer),
                &fingerprint(seed),
                &fingerprint(seed),
                11,
            ))
            .expect("boot pin");
        }
    } else {
        for record in stored {
            pins.restore(record).expect("restored pin");
        }
    }
    let tofu: Arc<dyn TofuPinStore> = pins.clone();
    let core = Arc::new(
        A2ARouterCore::try_new(
            OLD.iter()
                .map(|(peer, seed)| peer_config(peer, *seed))
                .collect(),
            tofu,
        )
        .expect("peer config")
        .with_local_leaf_fingerprint(fingerprint(0xe0)),
    );
    let timer = Arc::new(ManualGraceTimer::default());
    state
        .install_apply_audit(Arc::clone(ledger) as Arc<dyn CohortApplyAuditSink>)
        .expect("apply sink installs once");
    state
        .install_cert_rotation(
            Arc::clone(&pins),
            core,
            Arc::clone(&timer) as Arc<dyn RotationGraceTimer>,
            Duration::from_secs(5),
        )
        .expect("rotation installs");
    Node {
        state,
        pins,
        port: Arc::clone(port),
        ledger: Arc::clone(ledger),
        audit,
        timer,
    }
}

impl Node {
    /// A first process: empty port, empty ledger, disk at `disk_version`, not yet booted.
    fn staged(disk_version: u64) -> Self {
        stage(
            &Arc::new(DurablePort::default()),
            &Arc::new(Ledger::default()),
            &manifest(disk_version, 0xb1, 0xc1),
        )
    }

    fn booted(disk_version: u64) -> Self {
        let node = Self::staged(disk_version);
        assert_eq!(
            node.state
                .boot_admit(BootPolicy::Fresh)
                .expect("fresh boot"),
            ManifestPhase::Ready
        );
        node
    }

    /// The next process over the same durable state.
    fn restart(&self, disk: &str) -> Self {
        stage(&self.port, &self.ledger, disk)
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
        B,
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

fn push_inbound() -> AdmissionActivity {
    AdmissionActivity::Manifest {
        purpose: ManifestPurpose::Push,
        direction: AdmissionDirection::Inbound,
    }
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

fn refusal_class(
    result: Result<maos_a2a_core::AdmissionPermit, maos_a2a_core::ManifestRefusal>,
) -> ManifestRefusalClass {
    result.expect_err("admission must be refused").class
}

/// Everything a refused artifact must leave unchanged.
#[derive(Debug, PartialEq)]
struct Snapshot {
    phase: ManifestPhase,
    commits: usize,
    floor: Option<DurableManifest>,
    ledger_rows: usize,
    armed_closers: usize,
}

fn snapshot(node: &Node) -> Snapshot {
    Snapshot {
        phase: node.state.phase(),
        commits: node.port.commits(),
        floor: node.port.floor(),
        ledger_rows: node.ledger.rows().len(),
        armed_closers: node.timer.armed(),
    }
}

fn rejected_rows(node: &Node) -> usize {
    node.audit
        .events()
        .iter()
        .filter(|event| matches!(event, CohortAuditEvent::ReissueRejected { .. }))
        .count()
}

// ── AC7: a required floor write that fails at boot refuses startup ───────────────────────

// Fails if `boot_admit` swallows a failed required-floor write (admits Ready on an
// uninstalled floor) or leaves a trace of the failed attempt: the daemon calls
// `boot_admit(policy)?` (main.rs) and exits on any `Err`, so `Err` plus a closed state is
// exactly "startup refused". A real daemon cannot be made to fail only this write by file
// permissions (bind rewrites the pin file first), so this is the witness for the state half.
#[test]
fn a_required_floor_write_that_fails_at_boot_refuses_startup_and_leaves_no_trace() {
    for policy in [BootPolicy::Fresh, BootPolicy::Upgrade] {
        for fail in [Fail::NotPublished, Fail::Uncertain] {
            let ctx = format!("{policy:?} {fail:?}");
            let node = Node::staged(1);
            node.port.fail_next(fail);
            let error = node.state.boot_admit(policy).unwrap_err();
            assert!(
                matches!(error, CohortError::EManifestFloorNotDurable(_)),
                "{ctx}: {error:?}"
            );
            assert_eq!(node.state.phase(), ManifestPhase::Booting, "{ctx}");
            assert_eq!(node.port.floor(), None, "{ctx}");
            assert!(node.ledger.rows().is_empty(), "no ledger row: {ctx}");
            assert_eq!(node.timer.armed(), 0, "{ctx}");
            assert_eq!(
                refusal_class(admit(&node.state, ordinary_inbound(), None)),
                ManifestRefusalClass::Unavailable,
                "{ctx}"
            );
            // Control: the next process over the same durable state boots, so the failed
            // write alone was the reason.
            let next = node.restart(&manifest(1, 0xb1, 0xc1));
            assert_eq!(
                next.state.boot_admit(policy).unwrap(),
                ManifestPhase::Ready,
                "{ctx}"
            );
            assert_eq!(next.port.floor().unwrap().floor.version, 1, "{ctx}");
        }
    }
}

// Fails if a floor that IS durable (only the fence cleanup failed) is treated as a refused
// startup, or if the retained cleanup debt stops the next apply: the two outcomes differ.
#[test]
fn a_durable_floor_whose_cleanup_failed_boots_ready_and_the_next_apply_proceeds() {
    let node = Node::staged(1);
    node.port.fail_next(Fail::Cleanup);
    assert_eq!(
        node.state.boot_admit(BootPolicy::Fresh).unwrap(),
        ManifestPhase::Ready
    );
    assert_eq!(node.port.floor().unwrap().floor.version, 1);
    assert_eq!(
        node.state.apply_reissue(&manifest(2, 0xb2, 0xc2)).unwrap(),
        ReissueOutcome::Applied { version: 2 }
    );
    assert_eq!(node.port.floor().unwrap().floor.version, 2);
    assert_eq!(node.state.phase(), ManifestPhase::Ready);
}

// ── AC7: one comparator for boot, framed Push and local issue ────────────────────────────

/// A refused artifact through a framed Push and through local issue: the same class and
/// reason, a `ReissueRejected` row each, and nothing else changed.
fn assert_push_and_issue_refuse(
    node: &Node,
    candidate: &str,
    candidate_version: u64,
    floor_version: u64,
    class: ManifestRefusalClass,
    reason: CohortManifestForkReason,
) {
    let before = snapshot(node);
    let rejected_before = rejected_rows(node);
    let refusal = node
        .state
        .apply_manifest(&HostId(B.into()), 11, &push_frame(candidate), None)
        .err()
        .expect("a framed Push below the comparator is refused");
    assert_eq!(refusal.class, class);
    assert_eq!(refusal.floor_version, Some(floor_version));
    assert_eq!(refusal.rejected_version, Some(candidate_version));
    match node.state.issue_reissue(candidate).unwrap_err() {
        CohortError::ECohortManifestFork {
            reason: got,
            rejected_version,
            ..
        } => {
            assert_eq!(got, reason);
            assert_eq!(rejected_version, candidate_version);
        }
        other => panic!("expected a fork refusal, got {other:?}"),
    }
    assert_eq!(snapshot(node), before, "a refusal changes nothing");
    assert_eq!(
        rejected_rows(node),
        rejected_before + 2,
        "one ReissueRejected row per refused attempt"
    );
}

/// A process restarted over `node`'s durable state whose disk manifest is `disk` must boot
/// RepairOnly, install nothing and write nothing.
fn assert_boot_repair_only(node: &Node, disk: &str, what: &str) {
    let before = snapshot(node);
    let next = node.restart(disk);
    assert_eq!(
        next.state.boot_admit(BootPolicy::Normal).unwrap(),
        ManifestPhase::RepairOnly,
        "{what}"
    );
    assert_eq!(
        next.port.floor(),
        before.floor,
        "{what}: boot never installs a floor"
    );
    assert_eq!(next.port.commits(), before.commits, "{what}");
    assert_eq!(next.ledger.rows().len(), before.ledger_rows, "{what}");
    assert_eq!(next.timer.armed(), 0, "{what}: boot opens no window");
    assert_eq!(
        refusal_class(admit(&next.state, ordinary_inbound(), None)),
        ManifestRefusalClass::Unavailable,
        "{what}"
    );
}

// Fails if any origin stops using the one comparator: a lower version (below floor), an
// equal-version fork, or an obsolete/higher/forked disk manifest at boot is admitted, or
// is refused under another class or without the named `ReissueRejected` row.
#[test]
fn boot_push_and_issue_share_the_below_floor_and_fork_branches() {
    let node = Node::booted(5);
    assert_eq!(node.port.floor().unwrap().floor.version, 5);

    assert_push_and_issue_refuse(
        &node,
        &manifest(4, 0xb1, 0xc1),
        4,
        5,
        ManifestRefusalClass::BelowFloor,
        CohortManifestForkReason::VersionRegression,
    );
    assert_push_and_issue_refuse(
        &node,
        &manifest(5, 0xb3, 0xc1),
        5,
        5,
        ManifestRefusalClass::Fork,
        CohortManifestForkReason::ConcurrentFork,
    );

    assert_boot_repair_only(&node, &manifest(4, 0xb1, 0xc1), "disk below the floor");
    assert_boot_repair_only(&node, &manifest(5, 0xb3, 0xc1), "disk forks the floor");
    // A HIGHER disk manifest is not a floor either: boot never advances the floor from disk.
    assert_boot_repair_only(&node, &manifest(6, 0xb1, 0xc1), "disk above the floor");
}

// Fails if the schema floor is not an independent predicate on every origin: a HIGHER
// version with a LOWER schema must be a schema downgrade (not an advance), an equal version
// with a lower schema is a schema downgrade (not a fork), and only a lower version is
// `BelowFloor`. The floor's schema is rewritten to 2 in the durable port, which is what a
// store that had already accepted a schema-2 manifest holds.
#[test]
fn boot_push_and_issue_share_the_schema_floor_for_a_higher_version() {
    let first = Node::booted(5);
    first.port.rewrite_schema(2);
    let node = first.restart(&manifest(5, 0xb1, 0xc1));
    assert_eq!(
        node.state.boot_admit(BootPolicy::Normal).unwrap(),
        ManifestPhase::RepairOnly,
        "an equal-version, lower-schema disk manifest is not the floor"
    );

    assert_push_and_issue_refuse(
        &node,
        &manifest(9, 0xb1, 0xc1),
        9,
        5,
        ManifestRefusalClass::SchemaDowngrade,
        CohortManifestForkReason::SchemaDowngrade,
    );
    assert_push_and_issue_refuse(
        &node,
        &manifest(5, 0xb3, 0xc1),
        5,
        5,
        ManifestRefusalClass::SchemaDowngrade,
        CohortManifestForkReason::SchemaDowngrade,
    );
    assert_push_and_issue_refuse(
        &node,
        &manifest(4, 0xb1, 0xc1),
        4,
        5,
        ManifestRefusalClass::BelowFloor,
        CohortManifestForkReason::VersionRegression,
    );
    assert_boot_repair_only(
        &node,
        &manifest(9, 0xb1, 0xc1),
        "higher version, lower schema",
    );
}

// Negative control for the two tests above: the EXACT floor artifact is confirmed (not
// rejected, not re-applied) by Push and by issue, and boots Ready from disk.
#[test]
fn the_exact_floor_artifact_confirms_from_push_and_issue_and_boots_ready() {
    let node = Node::booted(5);
    let exact = manifest(5, 0xb1, 0xc1);
    let before = snapshot(&node);
    let applied = node
        .state
        .apply_manifest(&HostId(B.into()), 11, &push_frame(&exact), None)
        .unwrap();
    assert_eq!(
        applied.disposition,
        CohortReissueDisposition::Confirmed { version: 5 }
    );
    assert_eq!(
        node.state.issue_reissue(&exact).unwrap(),
        ReissueOutcome::Confirmed { version: 5 }
    );
    assert_eq!(snapshot(&node), before);
    assert_eq!(rejected_rows(&node), 0);
    let next = node.restart(&exact);
    assert_eq!(
        next.state.boot_admit(BootPolicy::Normal).unwrap(),
        ManifestPhase::Ready
    );
}

// ── AC7: intake withdrawal ───────────────────────────────────────────────────────────────

// Fails if withdrawal does not wait for an already-admitted effect (the floor would be
// written under a live intake effect), or does not refuse NEW intake while it waits, or lets
// the stale cache serve once the withdrawal completed. The admitted effect is a real permit
// held by the test; the withdrawal is a real apply on another thread, observed only through
// the admission phase it publishes.
#[test]
fn a_withdrawal_waits_for_an_admitted_effect_and_refuses_new_intake_until_it_drains() {
    let node = Node::booted(1);
    let permit = admit(&node.state, ordinary_inbound(), None).expect("Ready admits");
    assert_eq!(permit.phase(), AdmissionPhase::Ready);
    let commits = node.port.commits();
    // The apply will withdraw service after its floor write: the audit completion fails.
    node.ledger.arm(Stop::Retire);
    let v2 = manifest(2, 0xb2, 0xc2);
    let applying = {
        let state = Arc::clone(&node.state);
        thread::spawn(move || state.apply_reissue(&v2))
    };
    wait_until(|| node.state.phase() == ManifestPhase::Applying);

    // New intake is refused at once, but the admitted effect still holds its ticket, so the
    // apply is parked before any floor I/O.
    assert_eq!(
        refusal_class(admit(&node.state, ordinary_inbound(), None)),
        ManifestRefusalClass::Unavailable
    );
    // The withdrawal must STAY pending across many scheduler turns while the permit is
    // held. A drain that does not wait lets the apply run its floor I/O and finish within
    // these turns (phase leaves Applying, the floor advances, the thread ends).
    for _ in 0..200_000_u32 {
        assert!(
            !applying.is_finished(),
            "the withdrawal completed under a live effect"
        );
        assert_eq!(node.state.phase(), ManifestPhase::Applying);
        assert_eq!(
            node.port.commits(),
            commits,
            "no floor I/O under a live effect"
        );
        assert_eq!(node.port.floor().unwrap().floor.version, 1);
        thread::yield_now();
    }

    drop(permit);
    applying
        .join()
        .unwrap()
        .expect_err("the audit failure refuses the apply");
    assert_eq!(node.state.phase(), ManifestPhase::RepairOnly);
    assert_eq!(node.port.floor().unwrap().floor.version, 2);
    assert!(!node.state.is_fresh(), "the withdrawn cache must not serve");
    assert_eq!(
        refusal_class(admit(&node.state, ordinary_inbound(), None)),
        ManifestRefusalClass::Unavailable
    );
}

// Fails if the arbiter trusts the admission the router took BEFORE verification: a Push
// admitted while Ready, whose shared permit was released (as the router does), must be
// refused when the state has meanwhile become `FloorWriteUncertain` for a different
// artifact, and must open no window and write nothing.
#[test]
fn a_push_admitted_while_ready_is_refused_after_the_floor_write_became_uncertain() {
    let node = Node::booted(1);
    let later = manifest(3, 0xb3, 0xc3);
    let permit = admit(&node.state, push_inbound(), Some(&push_frame(&later))).unwrap();
    assert_eq!(permit.phase(), AdmissionPhase::Ready);
    drop(permit);

    node.port.fail_next(Fail::Uncertain);
    node.state
        .apply_reissue(&manifest(2, 0xb2, 0xc2))
        .unwrap_err();
    assert_eq!(node.state.phase(), ManifestPhase::FloorWriteUncertain);
    let before = snapshot(&node);

    let refusal = node
        .state
        .apply_manifest(&HostId(B.into()), 11, &push_frame(&later), None)
        .err()
        .expect("the verified artifact is not the retained attempt");
    assert_eq!(refusal.class, ManifestRefusalClass::FloorNotDurable);
    assert_eq!(snapshot(&node), before);
    assert_eq!(node.pins.rotation_next(&PeerId::new(B)), None);
    assert!(node.ledger.kind_rows(3, "reissue_accepted").is_empty());
}

// ── AC8: two-window apply, crash and reopen at every ledger boundary ─────────────────────

// Fails if a crash between ledger appends of ONE apply set can lose a row, duplicate a row,
// or take a second occurrence of a window: the boundaries are "before the superseded set is
// retired", "before the accepted row", "between the accepted row and the first window row"
// and "between the two same-kind window rows". For each, the floor is already durable and
// service is withdrawn; after a process restart (windows are in memory only) the exact
// retry must complete exactly one accepted row and one row per window from the STORED plan.
#[test]
fn two_window_apply_completes_one_row_per_window_across_every_crash_boundary() {
    let cases = [
        (Stop::Retire, 0, 0),
        (Stop::Complete("reissue_accepted", 1), 0, 0),
        (Stop::Complete("window_opened", 1), 1, 0),
        (Stop::Complete("window_opened", 2), 1, 1),
    ];
    for (stop, accepted_before, windows_before) in cases {
        for reopen in [false, true] {
            let ctx = format!("{stop:?} reopen={reopen}");
            let node = Node::booted(1);
            let v2 = manifest(2, 0xb2, 0xc2);
            node.ledger.arm(stop);
            let refusal = node
                .state
                .apply_manifest(&HostId(B.into()), 11, &push_frame(&v2), None)
                .err()
                .expect("the ledger failure refuses the apply");
            assert_eq!(
                refusal.class,
                ManifestRefusalClass::FloorNotDurable,
                "{ctx}"
            );
            assert_eq!(node.state.phase(), ManifestPhase::RepairOnly, "{ctx}");
            assert_eq!(node.port.floor().unwrap().floor.version, 2, "{ctx}");
            assert_eq!(
                node.ledger.kind_rows(2, "reissue_accepted").len(),
                accepted_before,
                "{ctx}"
            );
            assert_eq!(
                node.ledger.kind_rows(2, "window_opened").len(),
                windows_before,
                "{ctx}"
            );
            assert_eq!(
                refusal_class(admit(&node.state, ordinary_inbound(), None)),
                ManifestRefusalClass::Unavailable,
                "{ctx}"
            );

            let node = if reopen {
                let rows = node.ledger.rows().len();
                let reopened = node.restart(&manifest(1, 0xb1, 0xc1));
                drop(node);
                assert_eq!(
                    reopened.state.boot_admit(BootPolicy::Normal).unwrap(),
                    ManifestPhase::RepairOnly,
                    "{ctx}: the disk manifest is not the floor"
                );
                assert_eq!(
                    reopened.ledger.rows().len(),
                    rows,
                    "{ctx}: a boot that does not own the floor touches no ledger"
                );
                for peer in [B, C] {
                    assert_eq!(
                        reopened.pins.rotation_next(&PeerId::new(peer)),
                        None,
                        "{ctx}: windows are never restored"
                    );
                }
                reopened
            } else {
                node
            };

            let applied = node
                .state
                .apply_manifest(&HostId(B.into()), 11, &push_frame(&v2), None)
                .expect("the exact retry completes the apply set");
            assert_eq!(
                applied.disposition,
                CohortReissueDisposition::Applied { version: 2 },
                "{ctx}"
            );
            assert_eq!(node.state.phase(), ManifestPhase::Ready, "{ctx}");
            assert_eq!(node.state.version().unwrap(), 2, "{ctx}");
            assert_eq!(
                node.ledger.kind_rows(2, "reissue_accepted").len(),
                1,
                "{ctx}"
            );
            let windows = node.ledger.kind_rows(2, "window_opened");
            assert_eq!(windows.len(), 2, "one row per window: {ctx}");
            let occurrences: HashSet<String> = windows
                .iter()
                .map(|row| row.key().occurrence().to_string())
                .collect();
            assert_eq!(
                occurrences.len(),
                2,
                "the two windows are two occurrences: {ctx}"
            );
            assert_eq!(
                node.pins.rotation_next(&PeerId::new(B)),
                Some(fingerprint(0xb2)),
                "{ctx}"
            );
            assert_eq!(
                node.pins.rotation_next(&PeerId::new(C)),
                Some(fingerprint(0xc2)),
                "{ctx}"
            );
        }
    }
}
