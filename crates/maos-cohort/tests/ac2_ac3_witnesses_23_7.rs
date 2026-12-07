//! Story 23.7 (revision 3) — focused witnesses for the PARTIAL rows AC2 (own leaf) and AC3 (grace).
//!
//! Every test drives the REAL production entry points of a bound `CohortManifestState`:
//! `install_apply_audit` → `install_cert_rotation` → `boot_admit`, then `apply_reissue` (the same
//! function a framed Push reaches) and the real `PeerCertRotation` closer. Only the grace TIMER
//! (manual) and the durable pin PORT (in memory) are injected. No wall-clock wait exists here.
//!
//! AC2 (own leaf)
//! * `a_declaration_move_is_a_durable_pending_row_stored_with_the_floor` — the pending row is one
//!   durable apply record stored in the floor image, never refired by a later unrelated reissue,
//!   and a return to a previous fingerprint through an intervening declaration is a NEW instance
//!   that invalidates earlier prepared work. Bugs: the local-declaration event dropped from the
//!   apply plan; the declaration instance not advancing on a move; the event refiring on every
//!   reissue.
//! * `a_pending_row_whose_audit_failed_completes_from_the_stored_plan_exactly_once` — the floor
//!   advanced and the audit failed: the plan (with the pending row) survives in the floor image,
//!   no pending declaration is observable while admission is withdrawn, and the exact retry
//!   writes the row exactly once.
//! * `publication_never_runs_inside_the_closer_and_the_closer_never_moves_the_local_leaf` — no
//!   closer callback: the guarded publication section schedules nothing, and a due closer neither
//!   publishes nor consumes the pending declaration. Bug: a closer that rewrites the local
//!   declaration or serving state. This is an ABSENCE witness; see the plant notes in the plan.
//! * `publication_refuses_when_the_cache_is_not_the_durable_floor_or_the_host_is_not_a_member` —
//!   the two guard checks the instance/fingerprint witness (`rotation_manifest_23_7`) does not
//!   reach.
//!
//! AC3 (grace): `two_staggered_receivers_decide_before_during_and_after_their_own_window`.

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use ed25519_dalek::SigningKey;
use maos_a2a_core::tofu::{DurableManifest, ManifestWriteError, PinPersistence, PinRecord};
use maos_a2a_core::{
    A2APeerConfig, A2ARouterCore, InMemoryTofuPinStore, PeerCertFingerprint, PeerId, TofuPinStore,
};
use maos_cohort::{
    cold_deployment_t_grace, BootPolicy, CohortAuthority, CohortManifest, CohortManifestState,
    CohortMember, ConsentMatrix, ConsentTuple, InMemoryApplyAuditSink, InMemoryCohortAuditSink,
    ManifestPhase, ManifestSignature, PinnedAuthorityKeys, PreparedLocalLeaf, PublicationRefusal,
    ReissueOutcome, RotationGraceTimer, COHORT_SCHEMA_V1, RESERVED_INTENT_HALT_RECEIPT,
    RESERVED_INTENT_REISSUE,
};
use maos_spirit_abi::identity::HostId;

fn block_on<F: Future>(future: F) -> F::Output {
    let waker = std::task::Waker::noop();
    let mut context = Context::from_waker(waker);
    let mut future = Box::pin(future);
    match future.as_mut().poll(&mut context) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("in-memory pin-store futures never pend"),
    }
}

// ── injected seams (the same two the 23.7 manifest suite injects) ───────

/// A durable pin port that records only COMPLETE manifest images.
#[derive(Default)]
struct FloorPort {
    floor: Mutex<Option<DurableManifest>>,
}

impl FloorPort {
    fn floor(&self) -> Option<DurableManifest> {
        self.floor.lock().unwrap().clone()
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
        *self.floor.lock().unwrap() = Some(next.clone());
        Ok(())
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

/// A signed manifest declaring `members` (host → declared leaf seed) with lease `t_stale`.
fn signed(version: u64, signer: &SigningKey, members: &[(&str, u8)], t_stale: u64) -> String {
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
        cohort_id: "story-23-7-ac2-ac3".into(),
        version,
        authority: CohortAuthority {
            threshold: 1,
            keys: vec![hex::encode(signer.verifying_key().to_bytes())],
        },
        members: members
            .iter()
            .map(|(host, seed)| CohortMember {
                host_id: (*host).into(),
                fingerprint: fingerprint(*seed).wire(),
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

fn peer_config(peer: &str, fp: PeerCertFingerprint) -> A2APeerConfig {
    A2APeerConfig {
        peer_id: PeerId::new(peer),
        endpoint: format!("tls://{peer}:7443"),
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

/// One BOUND production state, booted `Ready`, with its own pin store, router core, durable port,
/// apply-audit sink and manual grace timer.
struct Node {
    local: String,
    state: Arc<CohortManifestState>,
    pins: Arc<InMemoryTofuPinStore>,
    core: Arc<A2ARouterCore>,
    port: Arc<FloorPort>,
    sink: Arc<InMemoryApplyAuditSink>,
    timer: Arc<ManualGraceTimer>,
    signer: SigningKey,
}

impl Node {
    /// Boot manifest v1 (lease 30 s) declaring `members`, the first of which MUST be this host.
    /// The local leaf this host serves is `serving`; every other member is pinned and routed at
    /// its declared leaf. The grace base is the shipped cold-deployment `T_grace`.
    fn boot(serving: u8, members: &[(&str, u8)]) -> Self {
        let local = members[0].0.to_string();
        let signer = SigningKey::from_bytes(&[7_u8; 32]);
        let pinned =
            PinnedAuthorityKeys::from_keys(vec![signer.verifying_key()]).expect("pinned authority");
        let state = Arc::new(
            CohortManifestState::load(
                HostId(local.clone()),
                &signed(1, &signer, members, 30),
                pinned,
                Arc::new(InMemoryCohortAuditSink::default())
                    as Arc<dyn maos_cohort::CohortAuditSink>,
            )
            .expect("signed manifest loads"),
        );
        let port = Arc::new(FloorPort::default());
        let pins = Arc::new(
            InMemoryTofuPinStore::new()
                .with_persistence(Arc::clone(&port) as Arc<dyn PinPersistence>),
        );
        let peers: Vec<(&str, u8)> = members[1..].to_vec();
        let core = Arc::new(
            A2ARouterCore::try_new(
                peers
                    .iter()
                    .map(|(peer, seed)| peer_config(peer, fingerprint(*seed)))
                    .collect(),
                pins.clone() as Arc<dyn TofuPinStore>,
            )
            .expect("peer configs")
            .with_local_leaf_fingerprint(fingerprint(serving)),
        );
        for (peer, seed) in &peers {
            block_on(pins.pin_first_contact(
                &PeerId::new(*peer),
                &fingerprint(*seed),
                &fingerprint(*seed),
                11,
            ))
            .expect("boot pin");
        }
        let sink = Arc::new(InMemoryApplyAuditSink::default());
        let timer = Arc::new(ManualGraceTimer::default());
        state
            .install_apply_audit(Arc::clone(&sink) as Arc<dyn maos_cohort::CohortApplyAuditSink>)
            .expect("apply sink installs once");
        state
            .install_cert_rotation(
                Arc::clone(&pins),
                Arc::clone(&core),
                Arc::clone(&timer) as Arc<dyn RotationGraceTimer>,
                cold_deployment_t_grace(),
            )
            .expect("rotation installs");
        assert_eq!(
            state.boot_admit(BootPolicy::Fresh).expect("fresh boot"),
            ManifestPhase::Ready
        );
        Self {
            local,
            state,
            pins,
            core,
            port,
            sink,
            timer,
            signer,
        }
    }

    fn manifest(&self, version: u64, members: &[(&str, u8)], t_stale: u64) -> String {
        signed(version, &self.signer, members, t_stale)
    }

    fn rows(&self, kind: &str) -> Vec<maos_iac::adapter::transparency_log::ApplyAuditRecord> {
        self.sink
            .rows()
            .into_iter()
            .filter(|row| row.key().event_kind() == kind)
            .collect()
    }

    fn plan_text(&self) -> String {
        String::from_utf8_lossy(&self.port.floor().expect("floor installed").apply_plan)
            .into_owned()
    }
}

const LOCAL: &str = "host-a";
const PEER: &str = "host-b";

/// `host-a` (this host) declares `local`, `host-b` declares `peer`.
fn pair(local: u8, peer: u8) -> [(&'static str, u8); 2] {
    [(LOCAL, local), (PEER, peer)]
}

// ═══════════════════════════ AC2: own leaf ═══════════════════════════════

#[test]
fn a_declaration_move_is_a_durable_pending_row_stored_with_the_floor() {
    // Serving 0xe0 and declared 0xe0: nothing is pending.
    let node = Node::boot(0xe0, &pair(0xe0, 0xb1));
    assert_eq!(node.state.local_declaration(), None);
    assert!(node.rows("local_leaf_moved").is_empty());
    assert!(!node.plan_text().contains("local_leaf_moved"));

    // v2 moves THIS host's declaration to 0xe1 while the transport still serves 0xe0.
    assert_eq!(
        node.state
            .apply_reissue(&node.manifest(2, &pair(0xe1, 0xb1), 30))
            .unwrap(),
        ReissueOutcome::Applied { version: 2 }
    );
    let rows = node.rows("local_leaf_moved");
    assert_eq!(rows.len(), 1, "exactly one pending-declaration row");
    assert_eq!(rows[0].key().occurrence(), LOCAL);
    let payload = String::from_utf8(rows[0].payload().to_vec()).expect("row payload is JSON text");
    for needle in [
        format!("\"serving_short\":{:?}", fingerprint(0xe0).short()),
        format!("\"declared_short\":{:?}", fingerprint(0xe1).short()),
        "\"version\":2".to_string(),
    ] {
        assert!(payload.contains(&needle), "{needle} not in {payload}");
    }
    assert!(
        node.plan_text().contains("local_leaf_moved"),
        "the row is part of the immutable plan stored in the SAME durable image as the floor"
    );
    assert_eq!(node.port.floor().unwrap().floor.version, 2);
    let first = node.state.local_declaration().expect("declared != serving");
    assert_eq!(first.fingerprint, fingerprint(0xe1));

    // An exact retry is a confirmation: no second row.
    assert_eq!(
        node.state
            .apply_reissue(&node.manifest(2, &pair(0xe1, 0xb1), 30))
            .unwrap(),
        ReissueOutcome::Confirmed { version: 2 }
    );
    assert_eq!(node.rows("local_leaf_moved").len(), 1);

    // A later reissue that does not touch the local row neither refires the row nor mints a new
    // declaration instance (the divergence persists; the move is dated to v2).
    node.state
        .apply_reissue(&node.manifest(3, &pair(0xe1, 0xb1), 30))
        .unwrap();
    assert_eq!(node.rows("local_leaf_moved").len(), 1);
    assert_eq!(
        node.state.local_declaration().unwrap().instance,
        first.instance
    );

    // Move on to 0xe2: a second row and a NEW instance.
    node.state
        .apply_reissue(&node.manifest(4, &pair(0xe2, 0xb1), 30))
        .unwrap();
    assert_eq!(node.rows("local_leaf_moved").len(), 2);
    let second = node.state.local_declaration().unwrap();
    assert_eq!(second.fingerprint, fingerprint(0xe2));
    assert_ne!(second.instance, first.instance);

    // Back to 0xe1 THROUGH the intervening declaration: the same fingerprint as `first`, but a
    // fresh instance, so work prepared for the earlier instance can never publish.
    node.state
        .apply_reissue(&node.manifest(5, &pair(0xe1, 0xb1), 30))
        .unwrap();
    assert_eq!(node.rows("local_leaf_moved").len(), 3);
    let third = node.state.local_declaration().unwrap();
    assert_eq!(third.fingerprint, first.fingerprint);
    assert_ne!(
        third.instance, first.instance,
        "a return is a new declaration"
    );
    assert_ne!(third.instance, second.instance);

    let stale = PreparedLocalLeaf {
        fingerprint: fingerprint(0xe1),
        instance: first.instance,
        prepared_generation: 41,
    };
    assert_eq!(
        node.state.begin_local_publication(&stale).err(),
        Some(PublicationRefusal::DeclarationChanged),
        "material prepared for the first 0xe1 declaration must not publish against the third"
    );
    let fresh = PreparedLocalLeaf {
        instance: third.instance,
        prepared_generation: 42,
        ..stale
    };
    assert!(node.state.begin_local_publication(&fresh).is_ok());
}

#[test]
fn a_pending_row_whose_audit_failed_completes_from_the_stored_plan_exactly_once() {
    let node = Node::boot(0xe0, &pair(0xe0, 0xb1));
    let v2 = node.manifest(2, &pair(0xe1, 0xb1), 30);
    node.sink.fail_next(1);
    node.state.apply_reissue(&v2).unwrap_err();

    // The floor advanced and its plan (carrying the pending row) is durable, but admission is
    // withdrawn, no row was written, and no pending declaration is observable: the old cache
    // must not let a reconciler publish against a manifest whose audit is incomplete.
    assert_eq!(node.port.floor().unwrap().floor.version, 2);
    assert!(node.plan_text().contains("local_leaf_moved"));
    assert_eq!(node.state.phase(), ManifestPhase::RepairOnly);
    assert!(node.rows("local_leaf_moved").is_empty());
    assert_eq!(node.state.local_declaration(), None);

    // The exact retry completes the stored plan: one row, Ready, a pending declaration.
    assert_eq!(
        node.state.apply_reissue(&v2).unwrap(),
        ReissueOutcome::Applied { version: 2 }
    );
    assert_eq!(node.state.phase(), ManifestPhase::Ready);
    assert_eq!(node.rows("local_leaf_moved").len(), 1);
    assert_eq!(
        node.state.local_declaration().map(|d| d.fingerprint),
        Some(fingerprint(0xe1))
    );
    assert_eq!(
        node.state.apply_reissue(&v2).unwrap(),
        ReissueOutcome::Confirmed { version: 2 }
    );
    assert_eq!(node.rows("local_leaf_moved").len(), 1, "never a second row");
}

#[test]
fn publication_never_runs_inside_the_closer_and_the_closer_never_moves_the_local_leaf() {
    let node = Node::boot(0xe0, &pair(0xe0, 0xb1));
    // One reissue moves BOTH this host's declaration and the peer's: a closer is armed and a
    // local declaration is pending at the same time.
    node.state
        .apply_reissue(&node.manifest(2, &pair(0xe1, 0xb2), 30))
        .unwrap();
    assert_eq!(node.timer.armed().len(), 1, "one peer window, one closer");
    let declaration = node.state.local_declaration().expect("pending");
    let prepared = PreparedLocalLeaf {
        fingerprint: declaration.fingerprint.clone(),
        instance: declaration.instance,
        prepared_generation: 5,
    };

    // The guarded publication section takes the permit and schedules nothing.
    {
        let mut guard = node
            .state
            .begin_local_publication(&prepared)
            .expect("Ready and exact");
        let _permit = guard.permit();
    }
    assert_eq!(
        node.timer.armed().len(),
        1,
        "publication neither arms nor fires a closer"
    );

    // The closer runs (the peer is promoted) and neither publishes nor consumes the pending
    // declaration: the serving leaf, the instance and the prepared work are untouched.
    node.timer.elapse();
    assert_eq!(node.pins.rotation_next(&PeerId::new(PEER)), None);
    assert_eq!(
        node.pins
            .get_pin_sync(&PeerId::new(PEER))
            .unwrap()
            .fingerprint,
        fingerprint(0xb2)
    );
    assert_eq!(node.state.local_leaf_fingerprint(), Some(fingerprint(0xe0)));
    assert_eq!(node.state.local_declaration(), Some(declaration));
    assert!(node.state.begin_local_publication(&prepared).is_ok());
}

#[test]
fn publication_refuses_when_the_cache_is_not_the_durable_floor_or_the_host_is_not_a_member() {
    // The cached manifest is no longer the durable floor (another writer advanced it).
    let node = Node::boot(0xe0, &pair(0xe0, 0xb1));
    node.state
        .apply_reissue(&node.manifest(2, &pair(0xe1, 0xb1), 30))
        .unwrap();
    let declaration = node.state.local_declaration().unwrap();
    let prepared = PreparedLocalLeaf {
        fingerprint: declaration.fingerprint,
        instance: declaration.instance,
        prepared_generation: 7,
    };
    assert!(node.state.begin_local_publication(&prepared).is_ok());
    let mut advanced = node.pins.durable_manifest().expect("durable floor");
    advanced.floor.version += 1;
    node.pins
        .commit_manifest(&advanced)
        .expect("a higher floor commits");
    assert_eq!(
        node.state.begin_local_publication(&prepared).err(),
        Some(PublicationRefusal::CacheNotFloor),
        "the guard compares the cache with the durable floor, not just with itself"
    );

    // A reissue that removes THIS host is applied (never silently skipped); publishing for a host
    // that is no longer a signed member is refused by name.
    let node = Node::boot(0xe0, &pair(0xe0, 0xb1));
    node.state
        .apply_reissue(&node.manifest(2, &pair(0xe1, 0xb1), 30))
        .unwrap();
    let declaration = node.state.local_declaration().unwrap();
    let prepared = PreparedLocalLeaf {
        fingerprint: declaration.fingerprint,
        instance: declaration.instance,
        prepared_generation: 8,
    };
    assert!(node.state.begin_local_publication(&prepared).is_ok());
    node.state
        .apply_reissue(&node.manifest(3, &[(PEER, 0xb1)], 30))
        .expect("a reissue removing this host is applied");
    assert_eq!(
        node.state.begin_local_publication(&prepared).err(),
        Some(PublicationRefusal::NotLocalMember)
    );
}

// ═══════════════════════════ AC3: grace ══════════════════════════════════

const X: &str = "host-x";
const P1: &str = "host-p1";
const P2: &str = "host-p2";
const X_OLD: u8 = 0xa1;
const X_NEW: u8 = 0xa2;
const P1_LEAF: u8 = 0x51;
const P2_LEAF: u8 = 0x52;

/// Does `node`'s pin store admit a TLS handshake presenting `X`'s leaf `seed`?
fn accepts(node: &Node, peer: &str, seed: u8) -> bool {
    block_on(
        node.pins
            .verify_pinned(&PeerId::new(peer), &fingerprint(seed)),
    )
    .is_ok()
}

/// The decision at a RECEIVER for the four handshakes it can be part of, in this order:
/// `[X dials receiver presenting old, ... new, receiver dials X which presents old, ... new]`.
/// A receiver's own dial also needs its declared route to satisfy its pins (the Send seam).
fn decisions(node: &Node) -> [bool; 4] {
    let declared = node
        .core
        .lookup_peer(&HostId(X.into()))
        .expect("X stays declared")
        .cert_fingerprint;
    let route_ok = block_on(node.pins.verify_pinned(&PeerId::new(X), &declared)).is_ok();
    [
        accepts(node, X, X_OLD),
        accepts(node, X, X_NEW),
        route_ok && accepts(node, X, X_OLD),
        route_ok && accepts(node, X, X_NEW),
    ]
}

fn expect(node: &Node, stage: &str, want: [bool; 4]) {
    assert_eq!(
        decisions(node),
        want,
        "{} at {stage}: [X→recv old, X→recv new, recv→X old, recv→X new]",
        node.local
    );
}

#[test]
fn two_staggered_receivers_decide_before_during_and_after_their_own_window() {
    let p1 = Node::boot(P1_LEAF, &[(P1, P1_LEAF), (X, X_OLD), (P2, P2_LEAF)]);
    let p2 = Node::boot(P2_LEAF, &[(P2, P2_LEAF), (X, X_OLD), (P1, P1_LEAF)]);
    // X's own side: it pins both receivers; their leaves never change, so X never refuses them.
    let x = Node::boot(X_OLD, &[(X, X_OLD), (P1, P1_LEAF), (P2, P2_LEAF)]);
    let x_admits_both = || {
        assert!(accepts(&x, P1, P1_LEAF), "X admits P1's unchanged leaf");
        assert!(accepts(&x, P2, P2_LEAF), "X admits P2's unchanged leaf");
    };
    let base = cold_deployment_t_grace();

    // S0 — nobody has applied: both receivers admit only the old leaf, in both directions.
    expect(&p1, "S0 before any apply", [true, false, true, false]);
    expect(&p2, "S0 before any apply", [true, false, true, false]);
    x_admits_both();

    // S1 — P1 applies the reissue FIRST (lease 60 s → candidate interval 30 s). X's files are
    // late, so X still presents the old leaf: nothing is refused anywhere.
    let members_v2 =
        |local: (&'static str, u8), other: (&'static str, u8)| [local, (X, X_NEW), other];
    assert_eq!(
        p1.state
            .apply_reissue(&p1.manifest(2, &members_v2((P1, P1_LEAF), (P2, P2_LEAF)), 60))
            .unwrap(),
        ReissueOutcome::Applied { version: 2 }
    );
    let g_v2 = base + p1.state.confirmation_interval().unwrap();
    assert_eq!(
        g_v2,
        base + Duration::from_secs(30),
        "G is the shipped base plus the APPLIED manifest's interval, derived, never a literal"
    );
    assert_ne!(
        g_v2,
        base + Duration::from_secs(15),
        "not the superseded manifest's interval"
    );
    assert_ne!(g_v2, base, "not the cold-deployment T_grace alone");
    assert_eq!(p1.timer.armed(), vec![g_v2]);
    assert_eq!(
        p1.pins.rotation_next(&PeerId::new(X)),
        Some(fingerprint(X_NEW))
    );
    expect(&p1, "S1 P1 applied, X files late", [true, true, true, true]);
    expect(&p2, "S1 P2 has not applied", [true, false, true, false]);
    assert!(p2.timer.armed().is_empty());
    x_admits_both();

    // S2 — X's files land and X now presents the NEW leaf, between the two applies. P1 admits
    // it; P2 fails closed in both directions until it applies (the fail-closed partition).
    // (Same decision table: X's presented leaf is the column, not a state.)
    expect(&p1, "S2 X swapped, P1 in window", [true, true, true, true]);
    assert!(
        !accepts(&p2, X, X_NEW),
        "P2 refuses the new leaf it was never told about"
    );
    assert!(
        !decisions(&p2)[3],
        "and P2's own dial to the swapped X is refused"
    );

    // S3 — P1's grace elapses; P2 STILL has not applied (the missed apply). P1 narrows to the
    // new leaf; P2 is untouched by P1's closer and keeps refusing the new leaf.
    p1.timer.elapse();
    assert_eq!(p1.pins.rotation_next(&PeerId::new(X)), None);
    assert_eq!(
        p1.pins.get_pin_sync(&PeerId::new(X)).unwrap().fingerprint,
        fingerprint(X_NEW)
    );
    expect(&p1, "S3 P1 window closed", [false, true, false, true]);
    expect(&p2, "S3 P2 missed its apply", [true, false, true, false]);
    assert!(p2.timer.armed().is_empty(), "P1's closer is not P2's");
    x_admits_both();

    // S4 — P2 recovers the missed reissue late, as a LATER version (v3, lease 120 s): its window
    // is its OWN, sized from the manifest it applied, and P1's closed window is unaffected.
    assert_eq!(
        p2.state
            .apply_reissue(&p2.manifest(3, &members_v2((P2, P2_LEAF), (P1, P1_LEAF)), 120))
            .unwrap(),
        ReissueOutcome::Applied { version: 3 }
    );
    let g_v3 = base + p2.state.confirmation_interval().unwrap();
    assert_eq!(g_v3, base + Duration::from_secs(60));
    assert_ne!(
        g_v3, g_v2,
        "each receiver's G follows the manifest IT applied"
    );
    assert_eq!(p2.timer.armed(), vec![g_v3]);
    expect(&p2, "S4 P2 applied late", [true, true, true, true]);
    expect(&p1, "S4 P1 stays closed", [false, true, false, true]);
    assert!(p1.timer.armed().is_empty());

    // S5 — P2's grace elapses: both receivers end narrow on the new leaf; old is refused by both.
    p2.timer.elapse();
    expect(&p2, "S5 P2 window closed", [false, true, false, true]);
    expect(&p1, "S5 converged", [false, true, false, true]);
    x_admits_both();
    // A closer that already ran cannot fire twice or reach the other receiver.
    p1.timer.elapse();
    p2.timer.elapse();
    expect(&p1, "S5 after a repeated fire", [false, true, false, true]);
    expect(&p2, "S5 after a repeated fire", [false, true, false, true]);
}
