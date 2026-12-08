#![forbid(unsafe_code)]

use maos_a2a_core::cohort::{AppliedToken, ManifestApplied};
use maos_a2a_core::identity::PeerCertFingerprint;
use maos_a2a_core::tofu::{
    DurableManifest, ManifestFloor, ManifestWriteError, MAX_APPLY_PLAN_BYTES,
};
use maos_a2a_core::{
    AdmissionActivity, AdmissionAuthority, AdmissionDirection, AdmissionPermit, AdmissionPhase,
    AdmissionRequest, CohortAdmissionArbiter, CohortConsentDenial, CohortConsentSeam,
    CohortConsentVerdict, CohortManifestGate, CohortReissueDisposition, CohortReissueRejection,
    DigestFrameClass, DigestReadPort, DigestReplyObservation, HaltReceiptObserver, ManifestPurpose,
    ManifestRefusal, ManifestRefusalClass, PeerId, PermitMint, PublicationPermit,
    COHORT_INTENT_DIGEST_READ,
};
use maos_domain::frame::IacFrame;
use maos_iac::adapter::transparency_log::{
    ApplyAuditError, ApplyAuditRecord, ApplyOccurrenceKey, ApplyTuple,
};
use maos_spirit_abi::identity::HostId;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::audit::{validate_apply_plan, CohortApplyAuditSink, CohortAuditEvent, CohortAuditSink};
use crate::consent::{accept_admits, send_context, OutboundConsentContext};
use crate::control::CohortManifestControl;
use crate::digest::{DigestDelegation, DigestReadControl, DigestSummary, DIGEST_DAILY_SCOPE};
use crate::error::{CohortError, CohortManifestForkReason};
use crate::halt_receipt::{AbsenceKind, HaltReceiptControl};
use crate::manifest::CohortManifest;
use crate::pin::PinnedAuthorityKeys;
use crate::rotation::{
    PeerCertRotation, PlannedWindow, PromotionAuthority, PromotionDenied, PromotionTicket,
    RotationGraceTimer, RotationWindow,
};
use crate::rotation_courier::{
    CourierAdmitError, CourierGate, CourierKind, GateRefusal, RotationCourier, RouteGeneration,
};

pub trait CohortClock: Send + Sync {
    fn now_secs(&self) -> u64;
}

struct SystemCohortClock {
    base: Instant,
}

impl SystemCohortClock {
    fn new() -> Self {
        Self {
            base: Instant::now(),
        }
    }
}

impl CohortClock for SystemCohortClock {
    fn now_secs(&self) -> u64 {
        self.base.elapsed().as_secs()
    }
}

struct CachedManifest {
    manifest: CohortManifest,
    canonical_hash: [u8; 32],
    /// Exact signed bytes that passed pinned-key verification. Distribution
    /// reuses this artifact rather than reconstructing a body/signature pair.
    signed_toml: String,
    confirmed_at_secs: u64,
    /// Changes on every change of the local declaration (R3 §1).
    local_instance: u64,
}

#[derive(Debug, Clone)]
struct DigestGrant {
    scope: String,
    manifest_version: u64,
    /// Story 24.5 — the delegation the admitted request carried; a replay must repeat it
    /// exactly.
    delegation: Option<DigestDelegation>,
}

const MAX_PENDING_DIGEST_READS: usize = 256;
/// Bound of the spent attested-request record.
const MAX_SPENT_DIGEST_REQUESTS: usize = 4096;

fn schema_is_downgrade(current_schema: u64, candidate_schema: u64) -> bool {
    candidate_schema < current_schema
}

#[cfg(test)]
mod schema_floor_tests {
    use super::schema_is_downgrade;

    #[test]
    fn schema_downgrade_is_an_ordered_floor() {
        assert!(schema_is_downgrade(2, 1));
        assert!(schema_is_downgrade(3, 2));
        assert!(schema_is_downgrade(3, 1));
        // Story 13.6a — the floor is ordinal, so V4 inherits it with no new
        // branch: once a node has accepted the authenticated-team schema it can
        // never be walked back to a schema that cannot express the edge.
        assert!(schema_is_downgrade(4, 3));
        assert!(schema_is_downgrade(4, 1));
        assert!(!schema_is_downgrade(4, 4));
        assert!(!schema_is_downgrade(2, 2));
        assert!(!schema_is_downgrade(2, 3));
        assert!(!schema_is_downgrade(3, 4));
    }
}

/// Story 14-2b / AC1 — a convergence observation that is still trustworthy.
pub const CONVERGENCE_OBSERVED: &str = "observed";
/// Story 14-2b / AC2a — the peer's pin generation changed or was invalidated
/// after the observation, so the recorded version predates a restart and is no
/// longer a claim about anything.
pub const CONVERGENCE_RESTARTED: &str = "restarted";
/// Story 14-2b / AC2b — the observation is older than the derived bound.
pub const CONVERGENCE_STALE: &str = "stale";

/// One cohort peer's last SELF-DECLARED manifest version, as an operator reads
/// it.
///
/// ⚠ **Authenticated as coming from that peer, NEVER verified as true.** Every
/// field but [`Self::state`] is a value the peer put on the wire in its own
/// `Pull`; the TLS peer binding (`router.rs:1755-1777`) makes the attribution
/// trustworthy and says nothing about the content. A peer lying HIGH is bounded
/// by the fact that this host only ever displays it; a peer lying LOW is the
/// exposure `14-2d` inherits and must rule on, because that is the story whose
/// swap deadline is evaluated against this table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerConvergence {
    /// The TLS-verified peer the declaration came from.
    pub peer: String,
    /// The version that peer declared it holds.
    pub declared_version: u64,
    /// The canonical hash it declared at that version, hex-encoded exactly as
    /// `CohortDistributor::pull_from` sends it (`distribution.rs:67`).
    pub declared_hash: String,
    /// [`CohortClock`] seconds at which the declaration was received — never
    /// `SystemTime::now()`, so a test clock moves it and the staleness bound is
    /// deterministic.
    pub observed_at_secs: u64,
    /// Exact signed-manifest lease deadline captured with this observation.
    /// Later reissues cannot extend or revive an already-expired declaration.
    pub expires_at_secs: u64,
    /// The boot nonce authenticated for this exact request. A zero nonce is
    /// never retained because it cannot support restart invalidation.
    pub pin_generation: u64,
    /// [`CONVERGENCE_OBSERVED`], [`CONVERGENCE_RESTARTED`] or
    /// [`CONVERGENCE_STALE`]. Derived on every read, never stored, so it cannot
    /// go stale the way a cached disposition would.
    pub state: &'static str,
}

impl PeerConvergence {
    /// Whether this record is currently a convergence claim at all (AC2).
    ///
    /// The predicate lives HERE and not in the read surface because `14-2d`
    /// evaluates its swap deadline against this table: two copies of "valid"
    /// would let the operator's view and the rotation gate's view disagree.
    pub fn is_valid(&self) -> bool {
        self.state == CONVERGENCE_OBSERVED
    }
}

/// The verified, local authority for a cohort manifest cache.
///
/// All state transitions verify a candidate under the operator-pinned genesis
/// key set before inspecting its version. This prevents unauthenticated input
/// from advancing or regressing the cached version.
pub struct CohortManifestState {
    pinned: PinnedAuthorityKeys,
    audit: Arc<dyn CohortAuditSink>,
    cached: Mutex<CachedManifest>,
    pull_requests: Mutex<Vec<HostId>>,
    clock: Arc<dyn CohortClock>,
    local_host: HostId,
    /// Story 12.3 — per-member received-receipt presence table: member
    /// `host_id` → the set of distinct `HaltReceipt.halt_id`s observed from
    /// that authenticated member. Dedup is by `halt_id` (P4), so a re-shipped
    /// receipt never inflates the count. Interior-mutable like `pull_requests`.
    halt_presence: Mutex<HashMap<String, HashSet<String>>>,
    /// Story 12.3 — per-member explicit transport-level absence marker recorded
    /// after a classified probe (P2a/P3). Observability only.
    halt_absence: Mutex<HashMap<String, AbsenceKind>>,
    /// Story 12.4a — reader-side live capabilities keyed by authenticated peer
    /// and globally unique request id. Each capability is bound to the admitted
    /// scope and manifest version, then consumed by the first accepted reply.
    outstanding_digest_reads: Mutex<HashMap<(String, String), DigestGrant>>,
    /// Target-side reply capabilities with the same immutable binding.
    admitted_digest_reads: Mutex<HashMap<(String, String), DigestGrant>>,
    /// Target-side bounded reply obligations.
    pending_digest_replies: Mutex<Vec<(String, String, String)>>,
    /// Story 24.5 — spent attested digest request ids: the delegation each admitted request
    /// carried, kept through its replay window (until the delegation's own deadline) SEPARATELY
    /// from reply-send authority, so completing or abandoning a reply never lets a replay of a
    /// still-current request govern, mint and queue again.
    spent_digest_requests: Mutex<HashMap<(String, String), DigestDelegation>>,
    /// Unix-seconds clock for replay freshness; unset (ungoverned posture) skips the check.
    replay_clock: Mutex<Option<Arc<dyn Fn() -> Option<u64> + Send + Sync>>>,
    /// Reader-side immutable summaries keyed by `(member, request_id)`.
    received_digest_summaries: Mutex<HashMap<(String, String), DigestSummary>>,
    /// Story 14-2b / AC1 — per-peer last-declared manifest version, keyed by
    /// the TLS-verified peer. Interior-mutable like `pull_requests`, and
    /// written from the SAME receive arm: the `Pull` this host already queues a
    /// push for is the frame that carries the value, so retention adds no wire
    /// field, no intent and no second code path.
    ///
    /// A `BTreeMap` and not a `HashMap` on purpose: the read surface is an
    /// operator-facing list, so peer order must be stable across reads without
    /// a sort at every call.
    peer_convergence: Mutex<BTreeMap<String, PeerConvergence>>,
    /// Story 14-2a / AC1.2 — the SET-ONCE production rotation seam.
    ///
    /// This closes an ORDERING INVERSION, and it is the same shape and the same
    /// reason as `Mailbox::install_a2a_router`
    /// (`crates/maos-iac/src/adapter/mailbox.rs:131`), whose doc says it exists
    /// *"because the production composition root wraps the mailbox in an `Arc`
    /// before the router's peer configs and TOFU store exist"* and whose
    /// set-once refusal is *"a security property, not an ergonomic."* Here the
    /// inversion is: this state is loaded at `main.rs:2038`, the only concrete
    /// `Arc<TcpA2ATransport>` in the workspace is created ~7,900 lines later at
    /// `main.rs:10000`, and the pin store and router core that the reload must
    /// move live inside it.
    ///
    /// Set-once is load-bearing for the same reason it is on the mailbox: a
    /// SECOND install would point the signed-manifest trigger at a different
    /// mesh's trust planes, which is a trust-set redirection dressed as a
    /// configuration call. `None` until installed means "no rotation trigger in
    /// this process" — every non-daemon `MAOS_ONE_SHOT` arm, byte-for-byte
    /// unchanged.
    cert_rotation: std::sync::OnceLock<Arc<PeerCertRotation>>,
    /// Story 23.7 — the single admission authority (phase + shared tickets).
    admission: Arc<AdmissionCore>,
    /// Set by `install_apply_audit`: this is a production state, closed until
    /// `boot_admit`. A bare `load` state stays generic and ungated.
    bound: std::sync::atomic::AtomicBool,
    apply_sink: std::sync::OnceLock<Arc<dyn CohortApplyAuditSink>>,
    /// The cold-deployment base of `G`; `G = base + candidate interval`.
    grace_base: std::sync::OnceLock<Duration>,
    /// The serialized durable writer.
    writer: Mutex<WriterState>,
    /// The retained artifact of an uncertain floor write.
    uncertain: Mutex<Option<Attempt>>,
    /// Admitted `host → declared fingerprint`, read by the promotion bridge.
    declarations: Arc<Mutex<Declared>>,
    promotion: Arc<PromotionBridge>,
    authority: Arc<AdmissionAuthority>,
    mint: PermitMint,
    courier: Arc<RotationCourier>,
    /// Latest locally Applied/Confirmed artifact per verified peer (clock secs).
    receipts: Mutex<HashMap<String, u64>>,
    audit_failure: Mutex<Option<String>>,
}

impl CohortManifestState {
    /// Loads a manifest only after strict schema validation and cryptographic
    /// verification under the operator-provisioned authority pin set.
    pub fn load(
        local_host: HostId,
        manifest_toml: &str,
        pinned: PinnedAuthorityKeys,
        audit: Arc<dyn CohortAuditSink>,
    ) -> Result<Self, CohortError> {
        Self::load_with_clock(
            local_host,
            manifest_toml,
            pinned,
            audit,
            Arc::new(SystemCohortClock::new()),
        )
    }

    #[doc(hidden)]
    pub fn load_with_clock(
        local_host: HostId,
        manifest_toml: &str,
        pinned: PinnedAuthorityKeys,
        audit: Arc<dyn CohortAuditSink>,
        clock: Arc<dyn CohortClock>,
    ) -> Result<Self, CohortError> {
        let manifest = CohortManifest::parse_and_validate(manifest_toml, &pinned)?;
        manifest.verify_signature(&pinned)?;
        let (authority, mint) = AdmissionAuthority::new_pair();
        let admission = AdmissionCore::new(ManifestPhase::Booting);
        let declarations = Arc::new(Mutex::new(Declared::of(
            &manifest,
            manifest.canonical_hash(),
        )));
        let promotion = Arc::new(PromotionBridge {
            admission: Arc::clone(&admission),
            declarations: Arc::clone(&declarations),
            pins: std::sync::OnceLock::new(),
        });
        let courier = Arc::new(RotationCourier::new(Duration::from_secs(
            (manifest.t_stale_secs + 1) / 2,
        )));
        Ok(Self {
            local_host,
            pinned,
            audit,
            cached: Mutex::new(CachedManifest {
                canonical_hash: manifest.canonical_hash(),
                manifest,
                signed_toml: manifest_toml.to_string(),
                confirmed_at_secs: clock.now_secs(),
                local_instance: 1,
            }),
            pull_requests: Mutex::new(Vec::new()),
            halt_presence: Mutex::new(HashMap::new()),
            halt_absence: Mutex::new(HashMap::new()),
            outstanding_digest_reads: Mutex::new(HashMap::new()),
            admitted_digest_reads: Mutex::new(HashMap::new()),
            pending_digest_replies: Mutex::new(Vec::new()),
            spent_digest_requests: Mutex::new(HashMap::new()),
            replay_clock: Mutex::new(None),
            received_digest_summaries: Mutex::new(HashMap::new()),
            peer_convergence: Mutex::new(BTreeMap::new()),
            cert_rotation: std::sync::OnceLock::new(),
            admission: Arc::clone(&admission),
            bound: std::sync::atomic::AtomicBool::new(false),
            apply_sink: std::sync::OnceLock::new(),
            grace_base: std::sync::OnceLock::new(),
            writer: Mutex::new(WriterState::default()),
            uncertain: Mutex::new(None),
            declarations,
            promotion,
            authority,
            mint,
            courier,
            receipts: Mutex::new(HashMap::new()),
            audit_failure: Mutex::new(None),
            clock,
        })
    }

    /// Story 14-2a / AC1.1+AC1.2 — install the live trust planes this state's
    /// signed reissues must move. SET-ONCE: a second call is REFUSED.
    ///
    /// `pins` and `core` MUST be the running mesh's own handles
    /// (`TcpA2ATransport::pins()` / `::core()`, which return clones of the SAME
    /// `Arc`s the accept loop, both verifiers and the router core hold), or the
    /// reload silently reloads a copy — which is precisely the failure mode of
    /// the `MAOS_ONE_SHOT` design this story measured out: a fresh process
    /// mutating its own in-memory store, passing its own test, and changing
    /// nothing in the live daemon.
    ///
    /// The audit sink is NOT a parameter: the rotation rows are written through
    /// the SAME `Arc<dyn CohortAuditSink>` this state already journals reissue
    /// acceptance and rejection through, so the rotation timeline and the
    /// manifest timeline can never land in different logs.
    pub fn install_cert_rotation(
        &self,
        pins: Arc<maos_a2a_core::InMemoryTofuPinStore>,
        core: Arc<maos_a2a_core::A2ARouterCore>,
        timer: Arc<dyn RotationGraceTimer>,
        grace: std::time::Duration,
    ) -> Result<(), CohortError> {
        self.cert_rotation
            .set(Arc::new(PeerCertRotation::new(
                pins,
                core,
                Arc::clone(&self.audit),
                timer,
                grace,
            )))
            .map_err(|_| {
                CohortError::EAuditAppendFailed(
                    "cohort cert-rotation control is already installed; a second install would \
                     redirect the signed-manifest trigger at a different mesh's trust planes"
                        .into(),
                )
            })?;
        let _ = self.grace_base.set(grace);
        if self.is_bound() {
            // Production initialization already ran: no peer effect here. The
            // exact floor, the apply plan and the windows belong to `boot_admit`
            // and the single durable writer, never to an install-time reconcile.
            return Ok(());
        }
        // ⚠ RECONCILE IMMEDIATELY, and this is not belt-and-braces.
        //
        // The transport's accept loop and the manifest pull service are BOTH
        // live before this install runs (`bind_with_intake_sink` starts the
        // listener; `build_cohort_a2a_daemon_runtime` spawns the pull service;
        // the install happens after the builder returns). A signed push or a
        // pull response landing in that interval would advance the cached
        // manifest with `cert_rotation` still unset — and redelivery at the SAME
        // version returns `Confirmed`, which does no work, so the divergence
        // would persist silently until some LATER version arrived.
        //
        // Reconciling the CURRENT cached manifest against the live planes closes
        // that interval whenever it opened, and costs nothing when it did not:
        // an unchanged fingerprint takes no action at all, so on the ordinary
        // boot path this is a diff that finds nothing.
        let cached = self
            .cached
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?;
        let Some(rotation) = self.cert_rotation.get() else {
            return Ok(());
        };
        match cached.manifest.peer_configs_for(self.local_host.as_str()) {
            Ok(peers) => {
                rotation.reload(
                    &peers,
                    cached.manifest.version,
                    self.clock.now_secs(),
                    None,
                    self.local_leaf_declaration_event(&cached.manifest, None)
                        .as_ref(),
                )?;
            }
            // The SAME named row the reissue path writes for the identical
            // failure. Silently skipping here would make "this node cannot
            // derive a peer set for itself" observable on one path and invisible
            // on the other.
            Err(error) => {
                self.audit.append(&CohortAuditEvent::CertRotationRefused {
                    peer: self.local_host.as_str().to_string(),
                    reason: error.to_string(),
                    version: cached.manifest.version,
                })?;
            }
        }
        Ok(())
    }

    /// Story 14-2a / AC1.5 — the rotation status an operator can read, or
    /// `None` when NO rotation control is installed in this process.
    ///
    /// `None` and `Some(vec![])` are DIFFERENT facts and an operator acts
    /// differently on each: "this process does not rotate at all" versus "this
    /// process rotates and nothing is in flight". Every `MAOS_ONE_SHOT` arm
    /// except `cohort-a2a-daemon` reads a cohort config without ever installing
    /// the control (the `maos run` cross-host arm type-erases its transport, so
    /// the planes are unreachable there by construction), so collapsing the two
    /// would tell an operator who pushed a signed reissue at such a process
    /// that the rotation completed cleanly.
    ///
    /// This is the READ half of the one seam [`Self::install_cert_rotation`]
    /// builds; the reissue path is the WRITE half. A verb and a noun, never two
    /// mechanisms.
    pub fn rotation_status(&self) -> Result<Option<Vec<RotationWindow>>, CohortError> {
        let Some(rotation) = self.cert_rotation.get() else {
            return Ok(None);
        };
        let peers = self
            .cached
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?
            .manifest
            .peer_configs_for(self.local_host.as_str())?;
        Ok(Some(rotation.status(&peers)))
    }

    pub fn manifest(&self) -> Result<CohortManifest, CohortError> {
        Ok(self
            .cached
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?
            .manifest
            .clone())
    }

    pub fn version(&self) -> Result<u64, CohortError> {
        Ok(self
            .cached
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?
            .manifest
            .version)
    }

    pub(crate) fn accept_consent(
        &self,
        sender_peer: &str,
        acting_role: Option<&str>,
        intent: &str,
        sender_version: Option<u64>,
    ) -> Result<(), CohortError> {
        let cached = self
            .cached
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?;
        accept_admits(
            &cached.manifest,
            sender_peer,
            acting_role,
            intent,
            sender_version,
        )
    }

    pub(crate) fn outbound_consent_context(
        &self,
        receiver_peer: &str,
        intent: &str,
    ) -> Result<OutboundConsentContext, CohortError> {
        let cached = self
            .cached
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?;
        send_context(
            &cached.manifest,
            self.local_host.as_str(),
            receiver_peer,
            intent,
        )
    }

    pub fn canonical_hash(&self) -> Result<[u8; 32], CohortError> {
        Ok(self
            .cached
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?
            .canonical_hash)
    }

    /// Host identity bound when this verified state was loaded.
    pub fn local_host(&self) -> &HostId {
        &self.local_host
    }

    /// The exact verified, signed manifest artifact suitable for a push.
    pub fn signed_toml(&self) -> Result<String, CohortError> {
        Ok(self
            .cached
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?
            .signed_toml
            .clone())
    }

    /// Drain verified peers awaiting a signed push. Router code only enqueues;
    /// composition owns outbound delivery and its cancellation lifecycle.
    pub fn take_pull_requests(&self) -> Result<Vec<HostId>, CohortError> {
        let mut requests = self
            .pull_requests
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?;
        Ok(std::mem::take(&mut *requests))
    }

    /// Story 14-2b / AC1 — retain what an authenticated peer declared on its
    /// own `Pull`.
    ///
    /// Last-write-wins per peer, deliberately NOT a high-water mark: a
    /// `max()`-style record would survive the peer reverting to its on-disk
    /// manifest after a restart (`apply_reissue` writes only the in-memory
    /// cache — `state.rs:585-590` — while boot re-reads `file.manifest_path`),
    /// which is precisely the false convergence claim this story exists to
    /// prevent.
    fn record_peer_convergence(
        &self,
        peer: &HostId,
        peer_boot_nonce: u64,
        declared_version: u64,
        declared_hash: String,
    ) {
        // A zero nonce is the wire's legacy "generation unavailable" sentinel.
        // Such a declaration cannot meet AC2's restart-invalidatable contract.
        if peer_boot_nonce == 0 {
            return;
        }
        let observed_at_secs = self.clock.now_secs();
        let cached = match self.cached.lock() {
            Ok(cached) => cached,
            Err(_) => return,
        };
        // `peer_configs` are boot-static, so the reserved Pull path may still
        // admit a host removed by a hot reissue. Only current signed members
        // may refresh this current-cohort observation table.
        if !cached
            .manifest
            .members
            .iter()
            .any(|member| member.host_id == peer.as_str())
        {
            return;
        }
        let record = PeerConvergence {
            peer: peer.as_str().to_string(),
            declared_version,
            declared_hash,
            observed_at_secs,
            expires_at_secs: observed_at_secs.saturating_add(cached.manifest.t_stale_secs),
            pin_generation: peer_boot_nonce,
            state: CONVERGENCE_OBSERVED,
        };
        // Hold the manifest guard through insertion. A concurrent reissue
        // therefore either sees this old-member row and removes it, or wins
        // first and makes the membership check above reject it.
        if let Ok(mut table) = self.peer_convergence.lock() {
            table.insert(record.peer.clone(), record);
        }
        drop(cached);
    }

    /// Story 14-2b / AC3 — every retained declaration with its CURRENT validity
    /// (AC2) derived on read.
    ///
    /// ⚠ An empty vector is NOT agreement. It means no peer has ever declared a
    /// version to this host — the same distinction
    /// [`Self::rotation_status`]'s `Some(Healthy(vec![]))` draws, and the read
    /// surface must preserve it.
    pub fn peer_convergence(&self) -> Result<Vec<PeerConvergence>, CohortError> {
        let now = self.clock.now_secs();
        let table = self
            .peer_convergence
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?;
        Ok(table
            .values()
            .map(|record| {
                let restarted = self.pin_generation(&record.peer) != record.pin_generation;
                let state = if restarted {
                    CONVERGENCE_RESTARTED
                } else if now > record.expires_at_secs {
                    CONVERGENCE_STALE
                } else {
                    CONVERGENCE_OBSERVED
                };
                PeerConvergence {
                    state,
                    ..record.clone()
                }
            })
            .collect())
    }

    /// Whether the live daemon installed the pin source needed to evaluate
    /// restart validity. A loaded manifest alone is not a live observer.
    pub fn convergence_observer_ready(&self) -> bool {
        self.cert_rotation.get().is_some()
    }

    /// The TLS leaf fingerprint configured on the live router, if rotation is installed.
    pub fn local_leaf_fingerprint(&self) -> Option<PeerCertFingerprint> {
        self.cert_rotation
            .get()
            .and_then(|rotation| rotation.local_leaf_fingerprint())
    }

    fn local_declared_fingerprint(&self, manifest: &CohortManifest) -> Option<PeerCertFingerprint> {
        manifest
            .members
            .iter()
            .find(|member| member.host_id == self.local_host.as_str())
            .and_then(|member| PeerCertFingerprint::parse(&member.fingerprint))
    }

    /// Story 14-2c — `Some` only when this manifest MOVES the local host's
    /// declared fingerprint off the identity the transport still serves, and
    /// the local row actually changed against the manifest being replaced
    /// (`previous` is `None` at the install site, which has no predecessor).
    /// Re-firing on every later reissue while a divergence persists would
    /// date the move to versions that never touched the local row.
    fn local_leaf_declaration_event(
        &self,
        manifest: &CohortManifest,
        previous: Option<&PeerCertFingerprint>,
    ) -> Option<CohortAuditEvent> {
        let serving = self.local_leaf_fingerprint()?;
        let declared = self.local_declared_fingerprint(manifest)?;
        (serving != declared && previous != Some(&declared)).then(|| {
            CohortAuditEvent::LocalLeafDeclarationMoved {
                host: self.local_host.as_str().to_string(),
                serving: serving.wire(),
                declared: declared.wire(),
                version: manifest.version,
            }
        })
    }

    /// The peer's active pin generation, or `0` when no rotation control is
    /// installed in this process or no active pin exists for that peer.
    ///
    /// `0` mirrors the wire sentinel (`router.rs:1344`): an unavailable
    /// generation cannot be compared, so it is never reported as a restart.
    fn pin_generation(&self, peer: &str) -> u64 {
        self.cert_rotation
            .get()
            .and_then(|rotation| rotation.pin_generation(peer))
            .unwrap_or(0)
    }

    /// Applies a signed reissue. A same-version, same-body manifest is an
    /// idempotent confirmation. A lower verified version or a divergent verified
    /// body at the same version is rejected with a specific fork discriminant.
    pub fn apply_reissue(&self, manifest_toml: &str) -> Result<ReissueOutcome, CohortError> {
        if self.is_bound() {
            return self
                .apply_bound(manifest_toml, Origin::Push, None)
                .map(|applied| applied.outcome)
                .map_err(|classified| classified.error);
        }
        let candidate = match CohortManifest::parse_and_validate(manifest_toml, &self.pinned) {
            Ok(candidate) => candidate,
            Err(CohortError::ECohortAuthorityUnpinned { .. }) => {
                return self
                    .reject_non_authority(reissue_version(manifest_toml).unwrap_or_default());
            }
            Err(error) => return Err(error),
        };
        if candidate.verify_signature(&self.pinned).is_err() {
            return self.reject_non_authority(candidate.version);
        }
        let candidate_hash = candidate.canonical_hash();

        let mut cached = self
            .cached
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?;
        let seen_version = cached.manifest.version;
        let rejected_version = candidate.version;

        if candidate.cohort_id != cached.manifest.cohort_id {
            let expected_cohort_id = cached.manifest.cohort_id.clone();
            drop(cached);
            let error = CohortError::ECohortIdMismatch {
                expected_cohort_id: expected_cohort_id.clone(),
                rejected_cohort_id: candidate.cohort_id,
                seen_version,
                rejected_version,
            };
            self.audit.append(&CohortAuditEvent::ReissueRejected {
                cohort_id: expected_cohort_id,
                seen_version,
                rejected_version,
                reason: error.to_string(),
            })?;
            return Err(error);
        }

        let rejection =
            if schema_is_downgrade(cached.manifest.schema_version, candidate.schema_version) {
                Some(CohortManifestForkReason::SchemaDowngrade)
            } else if candidate.version < seen_version {
                Some(CohortManifestForkReason::VersionRegression)
            } else if candidate.version == seen_version && candidate_hash != cached.canonical_hash {
                Some(CohortManifestForkReason::ConcurrentFork)
            } else {
                None
            };

        if let Some(reason) = rejection {
            let error = CohortError::ECohortManifestFork {
                reason,
                seen_version,
                rejected_version,
            };
            self.audit.append(&CohortAuditEvent::ReissueRejected {
                cohort_id: cached.manifest.cohort_id.clone(),
                seen_version,
                rejected_version,
                reason: error.to_string(),
            })?;
            return Err(error);
        }

        if candidate.version == seen_version {
            cached.confirmed_at_secs = self.clock.now_secs();
            return Ok(ReissueOutcome::Confirmed {
                version: seen_version,
            });
        }

        // ── Story 14-2a / AC2.1 — THE RUNTIME HALF OF `main.rs:9855` ────────
        //
        // `reconcile_transport_identity_with_manifest` enforces
        // config-vs-manifest certificate agreement exactly ONCE, at boot,
        // before the transport binds. This line is where that agreement is
        // re-established when the signed truth moves underneath it.
        //
        // Placement is load-bearing on three counts:
        //   * AFTER every authentication, cohort-id, schema and monotonicity
        //     check — an unsigned, forked or regressed manifest can never reach
        //     the trust planes;
        //   * BEFORE `*cached` is replaced, while the accepted row is appended
        //     only after every peer transition succeeds. A failed transition
        //     therefore rolls back without leaving an accepted row for a
        //     manifest this process never committed;
        //   * INSIDE the `cached` guard — two concurrent reissues cannot
        //     interleave a projection with a commit. `RotationGraceTimer`
        //     implementations therefore MUST NOT call back into this state.
        //
        // The projection is 12.1's `peer_configs_for`, which validates every
        // fingerprint through `PeerCertFingerprint::parse` (AC2.4). Nothing
        // here accepts a fingerprint from any other source.
        let accepted_event = CohortAuditEvent::MemberReissueAccepted {
            cohort_id: candidate.cohort_id.clone(),
            version: candidate.version,
            canonical_hash: candidate_hash,
        };
        let accepted_by_rotation = if let Some(rotation) = self.cert_rotation.get() {
            match candidate.peer_configs_for(self.local_host.as_str()) {
                Ok(peers) => {
                    let local_leaf_event = self.local_leaf_declaration_event(
                        &candidate,
                        self.local_declared_fingerprint(&cached.manifest).as_ref(),
                    );
                    rotation.reload(
                        &peers,
                        candidate.version,
                        self.clock.now_secs(),
                        Some(&accepted_event),
                        local_leaf_event.as_ref(),
                    )?;
                    true
                }
                // A reissue that REMOVES this host has no position from which
                // to project edges. Refusing the manifest would let a removed
                // member ignore its own removal, so the manifest applies and
                // the roster gate refuses the traffic — but the operator gets a
                // named row rather than a silent no-op.
                Err(error) => {
                    self.audit.append(&CohortAuditEvent::CertRotationRefused {
                        peer: self.local_host.as_str().to_string(),
                        reason: error.to_string(),
                        version: candidate.version,
                    })?;
                    false
                }
            }
        } else {
            false
        };
        if !accepted_by_rotation {
            self.audit.append(&accepted_event)?;
        }
        let version = candidate.version;
        self.install_cache(
            &mut cached,
            candidate,
            candidate_hash,
            manifest_toml,
            self.clock.now_secs(),
        );
        // The observation surface represents the CURRENT signed cohort. The
        // cached-manifest guard serializes this purge with record insertion.
        if let Ok(mut table) = self.peer_convergence.lock() {
            table.retain(|peer, _| {
                cached
                    .manifest
                    .members
                    .iter()
                    .any(|member| member.host_id == peer.as_str())
            });
        }
        // Correlation capabilities are grants under one signed manifest
        // snapshot. A reissue invalidates every in-flight exemption; callers
        // must mint a fresh request under the new matrix.
        self.outstanding_digest_reads
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?
            .clear();
        self.admitted_digest_reads
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?
            .clear();
        self.pending_digest_replies
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?
            .clear();
        Ok(ReissueOutcome::Applied { version })
    }

    /// Records an authority-originated signed reissue before applying it to the
    /// authority's own verified cache. The caller retains key custody and must
    /// supply a fully signed TOML artifact; this state never stores a signing
    /// key. Both origin and member-adoption events are therefore observable.
    pub fn issue_reissue(&self, manifest_toml: &str) -> Result<ReissueOutcome, CohortError> {
        if self.is_bound() {
            return self
                .apply_bound(manifest_toml, Origin::LocalIssue, None)
                .map(|applied| applied.outcome)
                .map_err(|classified| classified.error);
        }
        let candidate = match CohortManifest::parse_and_validate(manifest_toml, &self.pinned) {
            Ok(candidate) => candidate,
            Err(CohortError::ECohortAuthorityUnpinned { .. }) => {
                return self
                    .reject_non_authority(reissue_version(manifest_toml).unwrap_or_default());
            }
            Err(error) => return Err(error),
        };
        if candidate.verify_signature(&self.pinned).is_err() {
            return self.reject_non_authority(candidate.version);
        }
        if candidate.cohort_id != self.manifest()?.cohort_id {
            return self.apply_reissue(manifest_toml);
        }
        let hash = candidate.canonical_hash();
        let seen_version = self.version()?;
        if candidate.version <= seen_version {
            return Err(CohortError::ECohortManifestFork {
                reason: CohortManifestForkReason::VersionRegression,
                seen_version,
                rejected_version: candidate.version,
            });
        }
        self.audit
            .append(&CohortAuditEvent::AuthorityReissueIssued {
                cohort_id: candidate.cohort_id,
                version: candidate.version,
                canonical_hash: hash,
            })?;
        self.apply_reissue(manifest_toml)
    }

    /// Staleness is evaluated against the signed, code-clamped lease. At the
    /// precise lease boundary the state remains current; it becomes stale only
    /// after the elapsed duration exceeds the lease.
    pub fn is_fresh(&self) -> bool {
        if !self.ordinary_open() {
            return false;
        }
        let Ok(cached) = self.cached.lock() else {
            return false;
        };
        self.clock
            .now_secs()
            .saturating_sub(cached.confirmed_at_secs)
            <= cached.manifest.t_stale_secs
    }

    /// Freshness and the manifest from ONE locked snapshot: the lease check
    /// and the returned manifest are evaluated against the same
    /// `confirmed_at_secs`, so a lease turning stale between two separate
    /// lock acquisitions can no longer admit a grant on a stale snapshot
    /// (13.3 review). `Ok(None)` = the lease is stale (fail-closed,
    /// distinguishable from an unavailable state, which is `Err`).
    pub fn manifest_if_fresh(&self) -> Result<Option<CohortManifest>, CohortError> {
        if !self.ordinary_open() {
            return Ok(None);
        }
        let cached = self
            .cached
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?;
        let fresh = self
            .clock
            .now_secs()
            .saturating_sub(cached.confirmed_at_secs)
            <= cached.manifest.t_stale_secs;
        Ok(fresh.then(|| cached.manifest.clone()))
    }

    /// Refresh before half of the signed stale lease elapses, leaving the other
    /// half to receive and verify the authority's signed confirmation.
    pub fn confirmation_interval(&self) -> Result<Duration, CohortError> {
        let cached = self
            .cached
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?;
        Ok(Duration::from_secs((cached.manifest.t_stale_secs + 1) / 2))
    }

    fn reject_non_authority(&self, rejected_version: u64) -> Result<ReissueOutcome, CohortError> {
        let (cohort_id, seen_version) = {
            let cached = self
                .cached
                .lock()
                .map_err(|_| CohortError::EStatePoisoned)?;
            (cached.manifest.cohort_id.clone(), cached.manifest.version)
        };
        let error = CohortError::ECohortManifestFork {
            reason: CohortManifestForkReason::NonAuthoritySigner,
            seen_version,
            rejected_version,
        };
        self.audit.append(&CohortAuditEvent::ReissueRejected {
            cohort_id,
            seen_version,
            rejected_version,
            reason: error.to_string(),
        })?;
        Err(error)
    }

    fn control_rejection(&self, error: CohortError) -> CohortReissueRejection {
        let (seen_version, rejected_version) = match &error {
            CohortError::ECohortManifestFork {
                seen_version,
                rejected_version,
                ..
            }
            | CohortError::ECohortIdMismatch {
                seen_version,
                rejected_version,
                ..
            } => (Some(*seen_version), Some(*rejected_version)),
            _ => (self.version().ok(), None),
        };
        CohortReissueRejection {
            reason: error.to_string(),
            seen_version,
            rejected_version,
        }
    }

    /// Story 12.3 — record an explicit transport-level absence marker for a
    /// probed member (P2a/P3). Observability only; the caller classifies the
    /// probe result (`HaltReceiptDistributor::classify_presence`) and records
    /// the induced-loss outcome here. Poisoned lock is a best-effort drop —
    /// absence is never a trust decision.
    pub fn record_absence(&self, member: &HostId, kind: AbsenceKind) {
        if let Ok(mut table) = self.halt_absence.lock() {
            table.insert(member.as_str().to_string(), kind);
        }
    }

    /// Story 12.3 — the count of DISTINCT halt receipts observed from `member`
    /// (dedup by `halt_id`, P4). Feeds the 12.4 digest. A poisoned lock reads 0.
    pub fn present_receipt_count(&self, member: &HostId) -> usize {
        self.halt_presence
            .lock()
            .ok()
            .and_then(|table| table.get(member.as_str()).map(HashSet::len))
            .unwrap_or(0)
    }

    /// Story 12.3 — whether a specific receipt (by `halt_id`) is present for a
    /// member.
    pub fn is_receipt_present(&self, member: &HostId, halt_id: &str) -> bool {
        self.halt_presence
            .lock()
            .ok()
            .and_then(|table| table.get(member.as_str()).map(|ids| ids.contains(halt_id)))
            .unwrap_or(false)
    }

    /// Story 12.3 — the recorded absence marker for a member, if any.
    pub fn absence_of(&self, member: &HostId) -> Option<AbsenceKind> {
        self.halt_absence
            .lock()
            .ok()
            .and_then(|table| table.get(member.as_str()).copied())
    }

    /// Story 13.6a — the operator-signed team THIS host speaks for under the
    /// verified cache, or `None` when no signed declaration exists (fail-closed).
    pub fn team_of_local_host(&self) -> Option<String> {
        let cached = self.cached.lock().ok()?;
        cached
            .manifest
            .team_of_host(self.local_host.as_str())
            .map(|team| team.as_str().to_string())
    }

    /// The consent verdict body, evaluated against an already-locked manifest
    /// snapshot so [`CohortManifestGate::consent_and_team`] can pair it with the
    /// team declaration from the SAME snapshot (Story 13.6a review P2).
    #[allow(clippy::too_many_arguments)]
    fn consent_decision_at(
        &self,
        manifest: &CohortManifest,
        confirmed_at_secs: u64,
        seam: CohortConsentSeam,
        counterparty: &HostId,
        acting_role: Option<&str>,
        intent: &str,
        sender_manifest_version: Option<u64>,
    ) -> CohortConsentVerdict {
        // A peer outside the roster is a mixed-deployment bilateral path, not a
        // cohort denial. This preserves the legacy defer behavior.
        if !manifest
            .members
            .iter()
            .any(|member| member.host_id == counterparty.as_str())
        {
            return CohortConsentVerdict::Defer;
        }
        let current = self.ordinary_open()
            && self.clock.now_secs().saturating_sub(confirmed_at_secs) <= manifest.t_stale_secs
            && manifest
                .members
                .iter()
                .any(|member| member.host_id == self.local_host.as_str());
        if !current {
            return CohortConsentVerdict::NotCurrent;
        }

        let decision = match seam {
            CohortConsentSeam::Send => send_context(
                manifest,
                self.local_host.as_str(),
                counterparty.as_str(),
                intent,
            )
            .map(|context| CohortConsentVerdict::AdmitOutbound {
                acting_role: context.acting_role,
                manifest_version: context.manifest_version,
            }),
            CohortConsentSeam::Accept => accept_admits(
                manifest,
                counterparty.as_str(),
                acting_role,
                intent,
                sender_manifest_version,
            )
            .map(|()| CohortConsentVerdict::Admit),
        };
        match decision {
            Ok(verdict) => verdict,
            Err(CohortError::EConsentPeerNotMember { ref peer, .. })
                if peer == counterparty.as_str() =>
            {
                CohortConsentVerdict::Defer
            }
            Err(CohortError::EConsentActingRoleAbsent) => {
                CohortConsentVerdict::Deny(CohortConsentDenial::ActingRoleAbsent)
            }
            Err(CohortError::EConsentManifestVersionAbsent) => {
                CohortConsentVerdict::Deny(CohortConsentDenial::ManifestVersionAbsent)
            }
            Err(CohortError::EConsentRoleNotEntitled { .. }) => {
                CohortConsentVerdict::Deny(CohortConsentDenial::RoleNotEntitled)
            }
            Err(CohortError::EConsentTupleDenied { .. }) => {
                CohortConsentVerdict::Deny(CohortConsentDenial::NoGrant)
            }
            Err(CohortError::ECohortManifestSkew {
                sender_version,
                receiver_version,
                delta,
            }) => CohortConsentVerdict::Deny(CohortConsentDenial::ManifestSkew {
                sender_version,
                receiver_version,
                delta,
            }),
            Err(_) => CohortConsentVerdict::Deny(CohortConsentDenial::StateUnavailable),
        }
    }

    /// The seam-relevant team declaration read from an already-locked snapshot,
    /// gated on the presented leaf fingerprint EQUALING the signed
    /// [`CohortMember::fingerprint`] — the cert-bound, non-seed-derived axis
    /// D-3 designates (Story 13.6a review P1). Fail-closed in four independent
    /// ways: no presented fingerprint, no such member, a certificate the signed
    /// manifest does not name (including a stale cert after rotation), and a
    /// pre-V4 / team-less member all return `None`.
    fn team_declaration_at(
        &self,
        manifest: &CohortManifest,
        seam: CohortConsentSeam,
        counterparty: &HostId,
        endpoint_fingerprint: Option<&PeerCertFingerprint>,
    ) -> Option<String> {
        let host = match seam {
            CohortConsentSeam::Send => self.local_host.as_str(),
            CohortConsentSeam::Accept => counterparty.as_str(),
        };
        let presented = endpoint_fingerprint?;
        let member = manifest.members.iter().find(|m| m.host_id == host)?;
        let signed = PeerCertFingerprint::parse(&member.fingerprint)?;
        if presented != &signed {
            return None;
        }
        manifest
            .team_of_host(host)
            .map(|team| team.as_str().to_string())
    }
}

fn reissue_version(manifest_toml: &str) -> Option<u64> {
    toml::from_str::<toml::Value>(manifest_toml)
        .ok()?
        .get("version")?
        .as_integer()
        .and_then(|version| u64::try_from(version).ok())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReissueOutcome {
    Applied { version: u64 },
    Confirmed { version: u64 },
}

impl CohortManifestGate for CohortManifestState {
    fn consent_decision(
        &self,
        seam: CohortConsentSeam,
        counterparty: &HostId,
        acting_role: Option<&str>,
        intent: &str,
        sender_manifest_version: Option<u64>,
    ) -> CohortConsentVerdict {
        let cached = match self.cached.lock() {
            Ok(cached) => cached,
            Err(_) => return CohortConsentVerdict::Deny(CohortConsentDenial::StateUnavailable),
        };
        self.consent_decision_at(
            &cached.manifest,
            cached.confirmed_at_secs,
            seam,
            counterparty,
            acting_role,
            intent,
            sender_manifest_version,
        )
    }

    fn apply_reissue(
        &self,
        verified_peer: &HostId,
        peer_boot_nonce: u64,
        frame: &maos_domain::frame::IacFrame,
    ) -> Result<CohortReissueDisposition, CohortReissueRejection> {
        match CohortManifestControl::from_frame(frame) {
            Ok(CohortManifestControl::Push { manifest_toml }) => self
                .apply_reissue(&manifest_toml)
                .map(|outcome| match outcome {
                    ReissueOutcome::Applied { version } => {
                        CohortReissueDisposition::Applied { version }
                    }
                    ReissueOutcome::Confirmed { version } => {
                        CohortReissueDisposition::Confirmed { version }
                    }
                })
                .map_err(|error| self.control_rejection(error)),
            Ok(CohortManifestControl::Pull {
                known_version,
                known_hash,
            }) => {
                // Story 14-2b / AC1 — the ONLY receive site for these two
                // values, and until this line the only one that discarded them.
                // `verified_peer` is the TLS-authenticated identity
                // (`router.rs:1755-1777` refuses the frame unless
                // `frame.from.host_id` equals the verified peer), so the
                // attribution is trustworthy even though the content is a
                // self-report.
                self.record_peer_convergence(
                    verified_peer,
                    peer_boot_nonce,
                    known_version,
                    known_hash,
                );
                self.pull_requests
                    .lock()
                    .map_err(|_| CohortReissueRejection {
                        reason: CohortError::EStatePoisoned.to_string(),
                        seen_version: self.version().ok(),
                        rejected_version: None,
                    })?
                    .push(verified_peer.clone());
                Ok(CohortReissueDisposition::PullRequested)
            }
            Err(error) => Err(CohortReissueRejection {
                reason: error.to_string(),
                seen_version: self.version().ok(),
                rejected_version: None,
            }),
        }
    }

    /// Story 13.6a (AC2, review P1/P2) — consent verdict AND team declaration
    /// from ONE locked snapshot: a hot reissue cannot slip a team change
    /// between the identity check and the admission decision, and the
    /// declaration is returned only when the presented leaf fingerprint equals
    /// the signed [`CohortMember::fingerprint`] (the D-3 axis). Fail-closed:
    /// a poisoned lock denies and declares nothing.
    fn consent_and_team(
        &self,
        seam: CohortConsentSeam,
        counterparty: &HostId,
        endpoint_fingerprint: Option<&PeerCertFingerprint>,
        acting_role: Option<&str>,
        intent: &str,
        sender_manifest_version: Option<u64>,
    ) -> (CohortConsentVerdict, Option<String>) {
        let cached = match self.cached.lock() {
            Ok(cached) => cached,
            Err(_) => {
                return (
                    CohortConsentVerdict::Deny(CohortConsentDenial::StateUnavailable),
                    None,
                );
            }
        };
        let verdict = self.consent_decision_at(
            &cached.manifest,
            cached.confirmed_at_secs,
            seam,
            counterparty,
            acting_role,
            intent,
            sender_manifest_version,
        );
        let team =
            self.team_declaration_at(&cached.manifest, seam, counterparty, endpoint_fingerprint);
        (verdict, team)
    }
}

impl HaltReceiptObserver for CohortManifestState {
    /// Record receipt-presence for the authenticated `member` (P5r — the caller
    /// [`crate::A2ARouterCore::handle_intake_verified`] has proven
    /// `frame.from.host_id == verified_peer`, and the receipt payload carries no
    /// host identity, so `member` is the sole trustworthy emitter). Dedup is by
    /// the receipt's stable `halt_id` (P4). A frame that is not a well-formed
    /// halt-receipt control envelope is silently ignored (it never reaches this
    /// arm on the production path). Observability ONLY — this type has no method
    /// that resolves, resumes, or overrides a halt, and `maos-cohort` does not
    /// depend on `maos-kernel-core`, so the arbitration sink is unreachable (AC3).
    fn observe_receipt(&self, member: &HostId, frame: &IacFrame) {
        let Ok(control) = HaltReceiptControl::from_frame(frame) else {
            return;
        };
        let halt_id = control.halt_id().to_string();
        if let Ok(mut table) = self.halt_presence.lock() {
            table
                .entry(member.as_str().to_string())
                .or_default()
                .insert(halt_id);
        }
    }
}

impl CohortManifestState {
    pub fn note_digest_request_sent(
        &self,
        peer: &HostId,
        request_id: &str,
        scope: &str,
    ) -> Result<(), CohortError> {
        let version = self
            .cached
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?
            .manifest
            .version;
        let mut outstanding = self
            .outstanding_digest_reads
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?;
        let received = self
            .received_digest_summaries
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?;
        if outstanding.keys().any(|(_, id)| id == request_id)
            || received.keys().any(|(_, id)| id == request_id)
        {
            return Err(CohortError::EInvalidDigestRequest(
                "request_id must be globally unique for this reader".into(),
            ));
        }
        if outstanding.len() >= MAX_PENDING_DIGEST_READS {
            return Err(CohortError::EDigestCapacityExceeded(
                "reader has too many outstanding requests".into(),
            ));
        }
        outstanding.insert(
            (peer.as_str().to_string(), request_id.to_string()),
            DigestGrant {
                scope: scope.to_string(),
                manifest_version: version,
                delegation: None,
            },
        );
        Ok(())
    }

    pub fn cancel_digest_request(
        &self,
        peer: &HostId,
        request_id: &str,
    ) -> Result<(), CohortError> {
        self.outstanding_digest_reads
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?
            .remove(&(peer.as_str().to_string(), request_id.to_string()));
        Ok(())
    }

    /// Story 24.5 — the trusted unix-seconds clock exact replays of attested requests are
    /// judged against. Unset, the replay check is skipped (the ungoverned posture).
    pub fn set_replay_clock(&self, clock: Arc<dyn Fn() -> Option<u64> + Send + Sync>) {
        if let Ok(mut slot) = self.replay_clock.lock() {
            *slot = Some(clock);
        }
    }

    pub fn complete_admitted_digest_reply(
        &self,
        peer: &HostId,
        request_id: &str,
    ) -> Result<(), CohortError> {
        self.admitted_digest_reads
            .lock()
            .map_err(|_| CohortError::EStatePoisoned)?
            .remove(&(peer.as_str().to_string(), request_id.to_string()));
        Ok(())
    }

    pub fn drain_pending_digest_replies(
        &self,
    ) -> Result<Vec<(String, String, String)>, CohortError> {
        Ok(std::mem::take(
            &mut *self
                .pending_digest_replies
                .lock()
                .map_err(|_| CohortError::EStatePoisoned)?,
        ))
    }

    /// True while an admitted digest request still owes its one reply attempt.
    pub fn digest_replies_pending(&self) -> bool {
        self.pending_digest_replies
            .lock()
            .map(|queue| !queue.is_empty())
            .unwrap_or(false)
    }

    pub fn digest_summary(&self, peer: &HostId, request_id: &str) -> Option<DigestSummary> {
        self.received_digest_summaries.lock().ok().and_then(|map| {
            map.get(&(peer.as_str().to_string(), request_id.to_string()))
                .cloned()
        })
    }

    pub fn digest_summary_count(&self) -> usize {
        self.received_digest_summaries
            .lock()
            .map(|map| map.len())
            .unwrap_or(0)
    }
}

impl DigestReadPort for CohortManifestState {
    /// Parse a `cohort:digest-read` frame into its request/reply class. A frame
    /// that is not a well-formed digest-read envelope is `NotDigest` (the router
    /// then treats it as an ordinary consent-gated frame).
    fn classify(&self, frame: &IacFrame) -> DigestFrameClass {
        match DigestReadControl::from_frame(frame) {
            Ok(DigestReadControl::Request { request_id, .. }) => {
                DigestFrameClass::Request { request_id }
            }
            Ok(DigestReadControl::Reply { request_id, .. }) => {
                DigestFrameClass::Reply { request_id }
            }
            Err(_)
                if frame
                    .consent_envelope
                    .as_ref()
                    .and_then(|envelope| envelope.intent_class.as_ref())
                    .is_some_and(|intent| {
                        intent
                            .as_str()
                            .eq_ignore_ascii_case(COHORT_INTENT_DIGEST_READ)
                    }) =>
            {
                DigestFrameClass::Invalid
            }
            Err(_) => DigestFrameClass::NotDigest,
        }
    }

    fn note_admitted_request_guarded(
        &self,
        requester: &HostId,
        request_id: &str,
        frame: &IacFrame,
        before_commit: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<(), String> {
        let DigestReadControl::Request {
            request_id: parsed_id,
            scope,
            delegation,
        } = DigestReadControl::from_frame(frame).map_err(|error| error.to_string())?
        else {
            return Err("admitted digest frame is not a request".into());
        };
        if parsed_id != request_id {
            return Err("classified request id changed before admission".into());
        }
        let version = self
            .cached
            .lock()
            .map_err(|_| CohortError::EStatePoisoned.to_string())?
            .manifest
            .version;
        let key = (requester.as_str().to_string(), request_id.to_string());
        let mut admitted = self
            .admitted_digest_reads
            .lock()
            .map_err(|_| CohortError::EStatePoisoned.to_string())?;
        // Story 24.5 — an exact replay of an attested request is judged against the SPENT
        // record, which outlives the reply grant: it never re-runs the guard (no second mint, no
        // second reply), a replay that changes the attestation is refused, and an exact replay
        // at or after the attestation's deadline is refused rather than acknowledged.
        let now = self
            .replay_clock
            .lock()
            .map_err(|_| CohortError::EStatePoisoned.to_string())?
            .as_ref()
            .map(|clock| clock());
        let mut spent = self
            .spent_digest_requests
            .lock()
            .map_err(|_| CohortError::EStatePoisoned.to_string())?;
        if let Some(recorded) = spent.get(&key) {
            if Some(recorded) != delegation.as_ref() {
                return Err("digest request id replayed with a different delegation".into());
            }
            return match now {
                Some(Some(now)) if recorded.window_valid_at(now) => Ok(()),
                Some(_) => Err(
                    "digest request replay is outside its window or the clock is unknown".into(),
                ),
                None => Ok(()),
            };
        }
        if let Some(existing) = admitted.get(&key) {
            // An unattested exact replay stays the idempotent no-op it always was; a replay
            // that changes the attested origin or operator is refused, and an attested replay
            // (including one answered from the pending grant after its spent record was
            // pruned) is held to the same full window as the first admission.
            if existing.delegation != delegation {
                return Err("digest request id replayed with a different delegation".into());
            }
            return match (&delegation, now) {
                (Some(attested), Some(Some(now))) if !attested.window_valid_at(now) => {
                    Err("digest request replay is outside its window".into())
                }
                (Some(_), Some(None)) => Err("digest request replay clock is unknown".into()),
                _ => Ok(()),
            };
        }
        let mut queue = self
            .pending_digest_replies
            .lock()
            .map_err(|_| CohortError::EStatePoisoned.to_string())?;
        if admitted.len() >= MAX_PENDING_DIGEST_READS || queue.len() >= MAX_PENDING_DIGEST_READS {
            return Err(CohortError::EDigestCapacityExceeded(
                "target has too many admitted digest reads".into(),
            )
            .to_string());
        }
        if delegation.is_some() && spent.len() >= MAX_SPENT_DIGEST_REQUESTS {
            if let Some(Some(now)) = now {
                spent.retain(|_, recorded| now < recorded.expires_at);
            }
            if spent.len() >= MAX_SPENT_DIGEST_REQUESTS {
                return Err(CohortError::EDigestCapacityExceeded(
                    "target has too many unexpired attested digest requests".into(),
                )
                .to_string());
            }
        }
        before_commit()?;
        self.audit
            .append(&CohortAuditEvent::DigestReadRequested {
                requester: requester.as_str().to_string(),
                request_id: request_id.to_string(),
                scope: scope.clone(),
            })
            .map_err(|error| error.to_string())?;
        if let Some(attested) = delegation.as_ref() {
            spent.insert(key.clone(), attested.clone());
        }
        admitted.insert(
            key.clone(),
            DigestGrant {
                scope: scope.clone(),
                manifest_version: version,
                delegation,
            },
        );
        queue.push((key.0, key.1, scope));
        Ok(())
    }

    fn authorize_reply_send(&self, peer: &HostId, request_id: &str) -> bool {
        let Ok(cached) = self.cached.lock() else {
            return false;
        };
        self.admitted_digest_reads
            .lock()
            .map(|grants| {
                grants
                    .get(&(peer.as_str().to_string(), request_id.to_string()))
                    .is_some_and(|grant| {
                        grant.manifest_version == cached.manifest.version
                            && grant.scope == DIGEST_DAILY_SCOPE
                    })
            })
            .unwrap_or(false)
    }

    fn observe_reply_guarded(
        &self,
        peer: &HostId,
        frame: &IacFrame,
        before_commit: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<DigestReplyObservation, String> {
        let DigestReadControl::Reply {
            request_id,
            summary,
        } = DigestReadControl::from_frame(frame).map_err(|error| error.to_string())?
        else {
            return Ok(DigestReplyObservation::Unauthorized);
        };
        let version = self
            .cached
            .lock()
            .map_err(|_| CohortError::EStatePoisoned.to_string())?
            .manifest
            .version;
        let key = (peer.as_str().to_string(), request_id.clone());
        let mut outstanding = self
            .outstanding_digest_reads
            .lock()
            .map_err(|_| CohortError::EStatePoisoned.to_string())?;
        let mut received = self
            .received_digest_summaries
            .lock()
            .map_err(|_| CohortError::EStatePoisoned.to_string())?;
        if let Some(existing) = received.get(&key) {
            return if existing == &summary {
                Ok(DigestReplyObservation::Duplicate)
            } else {
                Err("conflicting replay attempted to replace a recorded digest summary".into())
            };
        }
        let Some(grant) = outstanding.get(&key) else {
            return Ok(DigestReplyObservation::Unauthorized);
        };
        if grant.manifest_version != version || grant.scope != DIGEST_DAILY_SCOPE {
            return Ok(DigestReplyObservation::Unauthorized);
        }
        // `j1-crosshost-2c` AC3.5 (`deferred-work.md:819`) — INVARIANT: nothing is
        // `Duplicate` until something is durable. Every authorization and conflict
        // check above has passed; nothing below this line has been published yet.
        // If the caller's commit fails, we publish NO dedup state and NO receipt
        // audit row, so the grant stays outstanding and the reply stays RETRYABLE.
        // Ordering matters: `DigestReplyReceived` asserts the reply "consumed a
        // live capability and was durably recorded", which is exactly what did not
        // happen when the commit fails.
        before_commit()?;
        self.audit
            .append(&CohortAuditEvent::DigestReplyReceived {
                member: peer.as_str().to_string(),
                request_id: request_id.clone(),
            })
            .map_err(|error| error.to_string())?;
        outstanding.remove(&key);
        received.insert(key, summary);
        Ok(DigestReplyObservation::Accepted)
    }
}

// ════════════════════════════════════════════════════════════════════════
// Story 23.7 (revision 3) — durable floor, admission phases, scoped arbiter.
//
// Everything below applies only to a state that was explicitly initialized for
// production (`install_apply_audit` marks it bound and closed; `boot_admit`
// opens it). A bare `load` state keeps the generic in-memory behavior that
// non-daemon callers and fixtures rely on. The router-facing arbiter is
// fail-closed for an unbound state: it never silently returns Ready.
// ════════════════════════════════════════════════════════════════════════

/// Manifest admission phase (revision 3 §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManifestPhase {
    /// Closed gate: no peer effect of any kind.
    Booting,
    /// Complete coherent projection and `cache.tuple == F`.
    Ready,
    /// The serialized writer owns the transition; admission is drained.
    Applying,
    /// Authenticated manifest repair only.
    RepairOnly,
    /// A floor write has an uncertain outcome; only the identical attempted
    /// artifact may complete it.
    FloorWriteUncertain,
}

impl ManifestPhase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Booting => "booting",
            Self::Ready => "ready",
            Self::Applying => "applying",
            Self::RepairOnly => "repair_only",
            Self::FloorWriteUncertain => "floor_write_uncertain",
        }
    }
}

/// How an absent durable floor is treated at boot. With an existing floor the
/// policy is irrelevant: the exact comparator decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootPolicy {
    /// Legitimately fresh store: install the floor or refuse startup.
    Fresh,
    /// A v2 store: a missing floor is corruption, never a fresh store.
    Normal,
    /// A v1 store being upgraded: install the floor or refuse startup.
    Upgrade,
}

/// The local host's declared leaf while it differs from the serving leaf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalDeclaration {
    pub fingerprint: PeerCertFingerprint,
    /// Changes on every change of the local declaration, including a return
    /// to a previous fingerprint through an intervening declaration.
    pub instance: u64,
}

/// One prepared (off-lock) serving generation awaiting publication.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedLocalLeaf {
    pub fingerprint: PeerCertFingerprint,
    pub instance: u64,
    /// Unique id of this prepared generation; carried into the permit.
    pub prepared_generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PublicationRefusal {
    #[error("manifest admission is {0:?}, not Ready")]
    NotReady(ManifestPhase),
    #[error("the cached manifest is not the durable floor")]
    CacheNotFloor,
    #[error("the local host is not a signed member")]
    NotLocalMember,
    #[error("the local declaration instance changed")]
    DeclarationChanged,
    #[error("the prepared fingerprint is not the declared local leaf")]
    FingerprintMismatch,
    #[error("manifest state unavailable")]
    Unavailable,
}

impl From<PublicationRefusal> for CohortError {
    fn from(refusal: PublicationRefusal) -> Self {
        CohortError::EManifestPublication(refusal.to_string())
    }
}

struct AdmissionInner {
    phase: ManifestPhase,
    inflight: usize,
    epoch: u64,
}

/// The single admission authority: a phase, a counted set of shared effect
/// tickets, and an epoch that moves on every phase change. The admission mutex
/// is never held while taking any other lock.
struct AdmissionCore {
    inner: Mutex<AdmissionInner>,
    drained: std::sync::Condvar,
}

impl AdmissionCore {
    fn new(phase: ManifestPhase) -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(AdmissionInner {
                phase,
                inflight: 0,
                epoch: 1,
            }),
            drained: std::sync::Condvar::new(),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, AdmissionInner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn phase(&self) -> ManifestPhase {
        self.lock().phase
    }

    fn epoch(&self) -> u64 {
        self.lock().epoch
    }

    fn set_phase(&self, phase: ManifestPhase) {
        let mut inner = self.lock();
        inner.phase = phase;
        inner.epoch += 1;
    }

    /// Non-blocking shared ticket; `decide` sees the current phase under the
    /// admission mutex, so check and ticket are one step.
    fn try_shared<T>(
        self: &Arc<Self>,
        decide: impl FnOnce(ManifestPhase) -> Option<T>,
    ) -> Result<(SharedTicket, T), ManifestPhase> {
        let mut inner = self.lock();
        match decide(inner.phase) {
            Some(value) => {
                inner.inflight += 1;
                let epoch = inner.epoch;
                drop(inner);
                Ok((
                    SharedTicket {
                        core: Arc::clone(self),
                        epoch,
                    },
                    value,
                ))
            }
            None => Err(inner.phase),
        }
    }

    /// Close admission and drain every shared ticket BEFORE any floor I/O.
    fn begin_exclusive(
        self: &Arc<Self>,
        allow: impl FnOnce(ManifestPhase) -> bool,
        on_drop: ManifestPhase,
    ) -> Result<Exclusive, ManifestPhase> {
        let mut inner = self.lock();
        if !allow(inner.phase) {
            return Err(inner.phase);
        }
        let prior = inner.phase;
        inner.phase = ManifestPhase::Applying;
        inner.epoch += 1;
        while inner.inflight > 0 {
            inner = self
                .drained
                .wait(inner)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        drop(inner);
        Ok(Exclusive {
            core: Arc::clone(self),
            prior,
            on_drop,
            done: false,
        })
    }
}

/// Counted shared effect ticket; releasing it can complete a drain.
struct SharedTicket {
    core: Arc<AdmissionCore>,
    epoch: u64,
}

impl Drop for SharedTicket {
    fn drop(&mut self) {
        let mut inner = self.core.lock();
        inner.inflight = inner.inflight.saturating_sub(1);
        if inner.inflight == 0 {
            self.core.drained.notify_all();
        }
    }
}

/// The exclusive Applying phase. Dropped unfinished (an unwind) it fails
/// closed into `on_drop`.
struct Exclusive {
    core: Arc<AdmissionCore>,
    prior: ManifestPhase,
    on_drop: ManifestPhase,
    done: bool,
}

impl Exclusive {
    /// Publish the end phase and return the epoch it carries.
    fn finish(mut self, phase: ManifestPhase) -> u64 {
        self.core.set_phase(phase);
        self.done = true;
        self.core.epoch()
    }
}

impl Drop for Exclusive {
    fn drop(&mut self) {
        if !self.done {
            self.core.set_phase(self.on_drop);
        }
    }
}

/// The admitted manifest tuple and its declared `host -> fingerprint` set,
/// replaced as ONE value so the pair can never be read torn.
struct Declared {
    floor: ManifestFloor,
    members: HashMap<String, String>,
}

impl Declared {
    fn of(manifest: &CohortManifest, canonical_hash: [u8; 32]) -> Self {
        Self {
            floor: ManifestFloor {
                version: manifest.version,
                canonical_hash,
                schema: manifest.schema_version,
            },
            members: declared_fingerprints(manifest),
        }
    }
}

/// The only route by which a pin promotion is authorized: a live shared ticket
/// in Ready, the CURRENT admitted tuple equal to the durable floor, and that
/// tuple declaring this very successor. The opening version a closer carries
/// is only a bound (a window can never come from a later manifest than the
/// admitted one); the decision always reads the current tuple.
struct PromotionBridge {
    admission: Arc<AdmissionCore>,
    declarations: Arc<Mutex<Declared>>,
    pins: std::sync::OnceLock<Arc<maos_a2a_core::InMemoryTofuPinStore>>,
}

impl PromotionAuthority for PromotionBridge {
    fn authorize_promotion(
        &self,
        peer: &str,
        next: &PeerCertFingerprint,
        manifest_version: u64,
    ) -> Result<PromotionTicket, PromotionDenied> {
        let (ticket, ()) = self
            .admission
            .try_shared(|phase| (phase == ManifestPhase::Ready).then_some(()))
            .map_err(|_| PromotionDenied::Withdrawn)?;
        let durable = self
            .pins
            .get()
            .and_then(|pins| pins.durable_manifest())
            .ok_or(PromotionDenied::Withdrawn)?;
        let declared = self
            .declarations
            .lock()
            .map_err(|_| PromotionDenied::Withdrawn)?;
        if declared.floor != durable.floor || manifest_version > declared.floor.version {
            return Err(PromotionDenied::Stale);
        }
        if declared.members.get(peer).map(String::as_str) != Some(next.wire().as_str()) {
            return Err(PromotionDenied::Stale);
        }
        drop(declared);
        Ok(PromotionTicket::new(ticket))
    }
}

#[derive(Default)]
struct WriterState {
    /// A durable advance whose covering cleanup failed; retried by the next write.
    cleanup_pending: bool,
}

/// The retained artifact of an uncertain floor write: a recovery constraint,
/// never an admitted floor.
struct Attempt {
    toml: String,
    floor: ManifestFloor,
    plan: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Push,
    LocalIssue,
    Boot,
}

/// A rejection that keeps its class even if its audit row cannot be written.
#[derive(Debug)]
struct Classified {
    error: CohortError,
    refusal: ManifestRefusal,
}

impl Classified {
    fn new(error: CohortError, class: ManifestRefusalClass) -> Self {
        Self {
            error,
            refusal: ManifestRefusal::new(class),
        }
    }

    fn versions(mut self, floor: Option<u64>, cached: Option<u64>, rejected: Option<u64>) -> Self {
        if let Some(v) = floor {
            self.refusal = self.refusal.with_floor_version(v);
        }
        if let Some(v) = cached {
            self.refusal = self.refusal.with_cached_version(v);
        }
        if let Some(v) = rejected {
            self.refusal = self.refusal.with_rejected_version(v);
        }
        self
    }

    fn closed(phase: ManifestPhase) -> Self {
        let class = if phase == ManifestPhase::FloorWriteUncertain {
            ManifestRefusalClass::FloorNotDurable
        } else {
            ManifestRefusalClass::Unavailable
        };
        Self::new(
            CohortError::EManifestPhase {
                phase: phase.as_str(),
            },
            class,
        )
    }
}

struct BoundApplied {
    outcome: ReissueOutcome,
    epoch: u64,
    floor: ManifestFloor,
}

enum Verdict {
    Install,
    Advance,
    Exact,
    Reject(ManifestRefusalClass, CohortManifestForkReason),
}

/// THE comparator. Boot disk, a framed Push (including a reverse Push), an
/// equal-version confirmation and local issue all call exactly this function;
/// version and schema are independent predicates, never a tuple sort.
fn compare_floor(floor: Option<&ManifestFloor>, candidate: &ManifestFloor) -> Verdict {
    let Some(floor) = floor else {
        return Verdict::Install;
    };
    if candidate.version < floor.version {
        return Verdict::Reject(
            ManifestRefusalClass::BelowFloor,
            CohortManifestForkReason::VersionRegression,
        );
    }
    if candidate.schema < floor.schema {
        return Verdict::Reject(
            ManifestRefusalClass::SchemaDowngrade,
            CohortManifestForkReason::SchemaDowngrade,
        );
    }
    if candidate.version == floor.version {
        return if candidate.canonical_hash == floor.canonical_hash
            && candidate.schema == floor.schema
        {
            Verdict::Exact
        } else {
            Verdict::Reject(
                ManifestRefusalClass::Fork,
                CohortManifestForkReason::ConcurrentFork,
            )
        };
    }
    Verdict::Advance
}

fn declared_fingerprints(manifest: &CohortManifest) -> HashMap<String, String> {
    manifest
        .members
        .iter()
        .map(|member| (member.host_id.clone(), member.fingerprint.clone()))
        .collect()
}

fn endpoint_dialable(endpoint: &str) -> bool {
    let Some(rest) = endpoint.strip_prefix("tls://") else {
        return false;
    };
    match rest.rsplit_once(':') {
        Some((host, port)) => {
            !host.is_empty() && port.parse::<u16>().map(|port| port != 0).unwrap_or(false)
        }
        None => false,
    }
}

fn plan_error(error: ApplyAuditError) -> CohortError {
    CohortError::EApplyPlanBound(format!("{error:?}"))
}

fn apply_audit_error(error: ApplyAuditError) -> CohortError {
    CohortError::EApplyAuditIncomplete(format!("{error:?}"))
}

/// The windows a stored apply plan declares, each parsed from its original
/// payload and bound to its occurrence key.
fn planned_windows(records: &[ApplyAuditRecord]) -> Result<Vec<PlannedWindow>, CohortError> {
    records
        .iter()
        .filter(|record| record.key().event_kind() == "window_opened")
        .map(|record| {
            let bad = || {
                CohortError::EApplyAuditIncomplete(
                    "a stored window_opened event is malformed".into(),
                )
            };
            let value: serde_json::Value =
                serde_json::from_slice(record.payload()).map_err(|_| bad())?;
            let field = |name: &str| value.get(name).and_then(|v| v.as_str()).map(str::to_string);
            let peer = field("peer").ok_or_else(bad)?;
            let retiring = field("retiring").ok_or_else(bad)?;
            let next = field("next").ok_or_else(bad)?;
            if peer != record.key().occurrence() {
                return Err(bad());
            }
            Ok(PlannedWindow {
                peer,
                retiring,
                next,
            })
        })
        .collect()
}

/// RAII proof that the existing re-pin door runs inside admission (Ready or
/// RepairOnly). Hold it through the decision, its audit and its apply.
#[must_use = "dropping the permit ends the re-pin effect section"]
pub struct RepinPermit {
    _ticket: Option<SharedTicket>,
}

/// The coherent manifest authority at linearization point L. It holds the
/// manifest guard and a shared admission ticket, so no writer can change the
/// cache, floor or phase until it is dropped; no await, I/O or allocation of
/// serving material may happen under it.
#[must_use = "dropping the guard abandons the publication"]
pub struct PublicationGuard<'g> {
    _cached: std::sync::MutexGuard<'g, CachedManifest>,
    ticket: SharedTicket,
    mint: &'g PermitMint,
    prepared: PreparedLocalLeaf,
}

impl PublicationGuard<'_> {
    /// The one-use permit for exactly the prepared generation. It borrows this
    /// guard for its whole life and is consumed by value at the exchange.
    pub fn permit(&mut self) -> PublicationPermit<'_> {
        self.mint.permit(
            self.prepared.fingerprint.clone(),
            self.prepared.instance,
            self.prepared.prepared_generation,
            &mut self.ticket,
        )
    }
}

impl CohortManifestState {
    fn is_bound(&self) -> bool {
        self.bound.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Ordinary (non-repair) manifest-derived effects are open: always for an
    /// unbound generic state, only in Ready for a production state.
    fn ordinary_open(&self) -> bool {
        !self.is_bound() || self.admission.phase() == ManifestPhase::Ready
    }

    /// The current admission phase. A state that was never initialized for
    /// production reports `Booting` and is not gated.
    pub fn phase(&self) -> ManifestPhase {
        self.admission.phase()
    }

    /// The identity-cell binding handle. Only the state holds the mint.
    pub fn authority(&self) -> Arc<AdmissionAuthority> {
        Arc::clone(&self.authority)
    }

    /// The bounded courier schedule shared with the router before bind.
    pub fn courier(&self) -> &Arc<RotationCourier> {
        &self.courier
    }

    /// Clock seconds of the latest manifest artifact from `peer` that was
    /// locally Applied or Confirmed (never a Pull ACK).
    pub fn artifact_receipt_secs(&self, peer: &HostId) -> Option<u64> {
        self.receipts.lock().ok()?.get(peer.as_str()).copied()
    }

    /// The last audit failure that did NOT change a classified decision.
    pub fn audit_failure(&self) -> Option<String> {
        self.audit_failure.lock().ok()?.clone()
    }

    fn note_audit(&self, event: &CohortAuditEvent) {
        if let Err(error) = self.audit.append(event) {
            if let Ok(mut slot) = self.audit_failure.lock() {
                *slot = Some(error.to_string());
            }
        }
    }

    /// Mark this state as a production state (closed from this call) and give
    /// it the fallible apply-event sink. Call BEFORE `install_cert_rotation`
    /// so the install performs no peer effect, then `boot_admit`.
    pub fn install_apply_audit(
        &self,
        sink: Arc<dyn CohortApplyAuditSink>,
    ) -> Result<(), CohortError> {
        self.apply_sink.set(sink).map_err(|_| {
            CohortError::EManifestBoot("the apply audit sink is already installed".into())
        })?;
        self.bound.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    fn install_cache(
        &self,
        cached: &mut CachedManifest,
        manifest: CohortManifest,
        hash: [u8; 32],
        signed_toml: &str,
        now: u64,
    ) {
        let previous = self.local_declared_fingerprint(&cached.manifest);
        let next = self.local_declared_fingerprint(&manifest);
        let local_instance = cached.local_instance + u64::from(previous != next);
        if let Ok(mut declarations) = self.declarations.lock() {
            *declarations = Declared::of(&manifest, hash);
        }
        *cached = CachedManifest {
            manifest,
            canonical_hash: hash,
            signed_toml: signed_toml.to_string(),
            confirmed_at_secs: now,
            local_instance,
        };
    }

    fn cache_floor(cached: &CachedManifest) -> ManifestFloor {
        ManifestFloor {
            version: cached.manifest.version,
            canonical_hash: cached.canonical_hash,
            schema: cached.manifest.schema_version,
        }
    }

    /// Story 23.7 — the local host's declared leaf while it differs from the
    /// serving leaf, with its declaration instance.
    pub fn local_declaration(&self) -> Option<LocalDeclaration> {
        let cached = self.cached.lock().ok()?;
        let serving = self.local_leaf_fingerprint()?;
        let declared = self.local_declared_fingerprint(&cached.manifest)?;
        (serving != declared).then(|| LocalDeclaration {
            fingerprint: declared,
            instance: cached.local_instance,
        })
    }

    /// Linearization point L for a local identity publication. Rechecks Ready,
    /// `cache.tuple == F`, the local host, the declaration instance and the
    /// exact prepared fingerprint under the manifest guard, and returns the
    /// guard that holds all of it.
    pub fn begin_local_publication(
        &self,
        prepared: &PreparedLocalLeaf,
    ) -> Result<PublicationGuard<'_>, PublicationRefusal> {
        if !self.is_bound() {
            return Err(PublicationRefusal::NotReady(ManifestPhase::Booting));
        }
        let (ticket, ()) = self
            .admission
            .try_shared(|phase| (phase == ManifestPhase::Ready).then_some(()))
            .map_err(PublicationRefusal::NotReady)?;
        let rotation = self
            .cert_rotation
            .get()
            .ok_or(PublicationRefusal::Unavailable)?;
        let cached = self
            .cached
            .lock()
            .map_err(|_| PublicationRefusal::Unavailable)?;
        let floor = rotation.pins().durable_manifest().map(|d| d.floor);
        if floor != Some(Self::cache_floor(&cached)) {
            return Err(PublicationRefusal::CacheNotFloor);
        }
        let member = cached
            .manifest
            .members
            .iter()
            .find(|member| member.host_id == self.local_host.as_str())
            .ok_or(PublicationRefusal::NotLocalMember)?;
        if cached.local_instance != prepared.instance {
            return Err(PublicationRefusal::DeclarationChanged);
        }
        if PeerCertFingerprint::parse(&member.fingerprint).as_ref() != Some(&prepared.fingerprint) {
            return Err(PublicationRefusal::FingerprintMismatch);
        }
        Ok(PublicationGuard {
            _cached: cached,
            ticket,
            mint: &self.mint,
            prepared: prepared.clone(),
        })
    }

    /// The re-pin door's admission. Ready or RepairOnly only.
    pub fn repin_permit(&self, peer: &PeerId) -> Result<RepinPermit, CohortError> {
        if !self.is_bound() {
            return Ok(RepinPermit { _ticket: None });
        }
        let (ticket, phase) = self
            .admission
            .try_shared(|phase| {
                matches!(phase, ManifestPhase::Ready | ManifestPhase::RepairOnly).then_some(phase)
            })
            .map_err(|phase| CohortError::EManifestPhase {
                phase: phase.as_str(),
            })?;
        if phase == ManifestPhase::Ready {
            let cached = self
                .cached
                .lock()
                .map_err(|_| CohortError::EStatePoisoned)?;
            if !cached
                .manifest
                .members
                .iter()
                .any(|member| member.host_id == peer.as_str())
            {
                return Err(CohortError::EHostNotMember {
                    host_id: peer.as_str().to_string(),
                });
            }
        }
        Ok(RepinPermit {
            _ticket: Some(ticket),
        })
    }

    // ── apply plan ──────────────────────────────────────────────────────

    /// The immutable apply-event set, fixed BEFORE any floor I/O: the accepted
    /// (or issued+accepted) event, one event per window the projection will
    /// open, and the local declaration when it moves. Deterministic keys are
    /// `(cohort, local host, tuple, kind, occurrence)`.
    fn build_plan(
        &self,
        candidate: &CohortManifest,
        hash: [u8; 32],
        origin: Origin,
        windows: &[PlannedWindow],
        previous_local: Option<&PeerCertFingerprint>,
    ) -> Result<(Vec<ApplyAuditRecord>, Vec<u8>), CohortError> {
        let tuple = ApplyTuple {
            version: candidate.version,
            canonical_hash: hash,
            schema: candidate.schema_version,
        };
        let mut events = Vec::new();
        if origin == Origin::LocalIssue {
            events.push(CohortAuditEvent::AuthorityReissueIssued {
                cohort_id: candidate.cohort_id.clone(),
                version: candidate.version,
                canonical_hash: hash,
            });
        }
        events.push(CohortAuditEvent::MemberReissueAccepted {
            cohort_id: candidate.cohort_id.clone(),
            version: candidate.version,
            canonical_hash: hash,
        });
        for window in windows {
            events.push(CohortAuditEvent::CertRotationWindowOpened {
                peer: window.peer.clone(),
                retiring: window.retiring.clone(),
                next: window.next.clone(),
                version: candidate.version,
            });
        }
        if let Some(event) = self.local_leaf_declaration_event(candidate, previous_local) {
            events.push(event);
        }
        let mut records = Vec::with_capacity(events.len());
        for event in &events {
            let (kind, occurrence) = event.apply_key_parts().ok_or_else(|| {
                CohortError::EApplyPlanBound("an apply event has no occurrence key".into())
            })?;
            let key = ApplyOccurrenceKey::new(
                candidate.cohort_id.as_str(),
                self.local_host.as_str(),
                tuple,
                kind,
                occurrence,
            )
            .map_err(plan_error)?;
            records.push(event.apply_record(key).map_err(plan_error)?);
        }
        validate_apply_plan(&records).map_err(plan_error)?;
        let bytes = serde_json::to_vec(&records)
            .map_err(|error| CohortError::EApplyPlanBound(error.to_string()))?;
        if bytes.len() > MAX_APPLY_PLAN_BYTES {
            return Err(CohortError::EApplyPlanBound(format!(
                "the canonical plan is {} bytes, over {MAX_APPLY_PLAN_BYTES}",
                bytes.len()
            )));
        }
        Ok((records, bytes))
    }

    /// Decode the stored plan and prove it is THIS host's, under THIS
    /// authority, for the full floor tuple, with exactly one typed accepted
    /// occurrence. An empty or foreign plan proves nothing and is refused
    /// before any ledger access.
    fn decode_plan(
        &self,
        bytes: &[u8],
        floor: &ManifestFloor,
        cohort_id: &str,
    ) -> Result<Vec<ApplyAuditRecord>, CohortError> {
        let incomplete = |reason: &str| CohortError::EApplyAuditIncomplete(reason.to_string());
        if bytes.is_empty() {
            return Err(incomplete(
                "the stored apply plan is empty; the apply set is unproven",
            ));
        }
        let records: Vec<ApplyAuditRecord> = serde_json::from_slice(bytes)
            .map_err(|error| CohortError::EApplyAuditIncomplete(error.to_string()))?;
        validate_apply_plan(&records).map_err(apply_audit_error)?;
        let tuple = ApplyTuple {
            version: floor.version,
            canonical_hash: floor.canonical_hash,
            schema: floor.schema,
        };
        let (mut accepted, mut issued) = (0_usize, 0_usize);
        for record in &records {
            let key = record.key();
            if key.authority() != cohort_id
                || key.host() != self.local_host.as_str()
                || key.tuple() != &tuple
            {
                return Err(incomplete(
                    "the stored apply plan belongs to a different authority, host or tuple",
                ));
            }
            match key.event_kind() {
                "reissue_accepted" if key.occurrence() == cohort_id => accepted += 1,
                "reissue_issued" if key.occurrence() == cohort_id => issued += 1,
                "window_opened" => {}
                "local_leaf_moved" if key.occurrence() == self.local_host.as_str() => {}
                _ => {
                    return Err(incomplete(
                        "the stored apply plan holds an untyped or misplaced event",
                    ))
                }
            }
        }
        if accepted != 1 || issued > 1 {
            return Err(incomplete(
                "the stored apply plan does not hold exactly one accepted occurrence",
            ));
        }
        planned_windows(&records)?;
        Ok(records)
    }

    /// Retire the superseded set then complete (or verify) every required
    /// event. `Inserted` and `AlreadyComplete` are both complete; anything
    /// else leaves admission closed.
    fn complete_apply_set(
        &self,
        cohort_id: &str,
        floor: &ManifestFloor,
        records: &[ApplyAuditRecord],
    ) -> Result<(), CohortError> {
        let sink = self.apply_sink.get().ok_or_else(|| {
            CohortError::EApplyAuditIncomplete("no apply audit sink is installed".into())
        })?;
        let tuple = ApplyTuple {
            version: floor.version,
            canonical_hash: floor.canonical_hash,
            schema: floor.schema,
        };
        sink.retire_superseded(cohort_id, self.local_host.as_str(), &tuple)
            .map_err(apply_audit_error)?;
        for record in records {
            sink.complete(record).map_err(apply_audit_error)?;
        }
        Ok(())
    }

    // ── production boot ─────────────────────────────────────────────────

    /// Production boot admission. Requires `install_apply_audit` and
    /// `install_cert_rotation`. Returns `Ready` only after the exact floor is
    /// installed or verified AND the apply-event set is complete; `RepairOnly`
    /// for a valid but obsolete/conflicting disk projection or an incomplete
    /// set; `Err` refuses startup (a required floor could not be installed).
    pub fn boot_admit(&self, policy: BootPolicy) -> Result<ManifestPhase, CohortError> {
        let (Some(rotation), Some(_)) = (self.cert_rotation.get(), self.apply_sink.get()) else {
            return Err(CohortError::EManifestBoot(
                "install_apply_audit and install_cert_rotation must precede boot_admit".into(),
            ));
        };
        let _ = rotation.set_promotion_authority(self.promotion.clone());
        let _ = self.promotion.pins.set(Arc::clone(rotation.pins()));
        let mut writer = self.writer.lock().unwrap_or_else(|p| p.into_inner());
        let exclusive = self
            .admission
            .begin_exclusive(
                |phase| phase == ManifestPhase::Booting,
                ManifestPhase::Booting,
            )
            .map_err(|phase| {
                CohortError::EManifestBoot(format!(
                    "boot admission already ran ({})",
                    phase.as_str()
                ))
            })?;
        match self.boot_exclusive(rotation, &mut writer, policy) {
            Ok(phase) => {
                exclusive.finish(phase);
                if phase == ManifestPhase::Ready {
                    self.after_ready(rotation);
                }
                Ok(phase)
            }
            Err(error) => {
                exclusive.finish(ManifestPhase::Booting);
                Err(error)
            }
        }
    }

    fn after_ready(&self, rotation: &PeerCertRotation) {
        if let Ok(interval) = self.confirmation_interval() {
            self.courier.set_confirmation_interval(interval);
        }
        rotation.resume_deferred(self.clock.now_secs());
    }

    fn boot_exclusive(
        &self,
        rotation: &PeerCertRotation,
        writer: &mut WriterState,
        policy: BootPolicy,
    ) -> Result<ManifestPhase, CohortError> {
        let pins = rotation.pins();
        let (manifest, hash, cache_floor) = {
            let cached = self
                .cached
                .lock()
                .map_err(|_| CohortError::EStatePoisoned)?;
            (
                cached.manifest.clone(),
                cached.canonical_hash,
                Self::cache_floor(&cached),
            )
        };
        match pins.durable_manifest() {
            None => {
                if policy == BootPolicy::Normal {
                    return Err(CohortError::EManifestBoot(
                        "a v2 store without a durable floor is not a fresh store".into(),
                    ));
                }
                let (records, bytes) = self.build_plan(&manifest, hash, Origin::Boot, &[], None)?;
                let durable = DurableManifest {
                    floor: cache_floor,
                    apply_plan: bytes,
                };
                match pins.commit_manifest(&durable) {
                    Ok(()) => {}
                    Err(ManifestWriteError::DurableCleanupFailed(_)) => {
                        writer.cleanup_pending = true;
                    }
                    Err(error) => {
                        return Err(CohortError::EManifestFloorNotDurable(error.to_string()));
                    }
                }
                Ok(self.boot_complete(rotation, &manifest, &cache_floor, &records))
            }
            Some(durable) => match compare_floor(Some(&durable.floor), &cache_floor) {
                Verdict::Exact => {
                    let records = match self.decode_plan(
                        &durable.apply_plan,
                        &durable.floor,
                        &manifest.cohort_id,
                    ) {
                        Ok(records) => records,
                        Err(error) => {
                            if let Ok(mut slot) = self.audit_failure.lock() {
                                *slot = Some(error.to_string());
                            }
                            return Ok(ManifestPhase::RepairOnly);
                        }
                    };
                    Ok(self.boot_complete(rotation, &manifest, &durable.floor, &records))
                }
                _ => Ok(ManifestPhase::RepairOnly),
            },
        }
    }

    /// Ready only when the ACTUAL configured and persisted pin projection
    /// matches the signed declaration (no window is reopened or repaired here)
    /// AND the apply set is complete.
    fn boot_complete(
        &self,
        rotation: &PeerCertRotation,
        manifest: &CohortManifest,
        floor: &ManifestFloor,
        records: &[ApplyAuditRecord],
    ) -> ManifestPhase {
        let proven = manifest
            .peer_configs_for(self.local_host.as_str())
            .and_then(|peers| self.projection_exact(rotation, &peers))
            .and_then(|()| self.complete_apply_set(&manifest.cohort_id, floor, records));
        match proven {
            Ok(()) => ManifestPhase::Ready,
            Err(error) => {
                if let Ok(mut slot) = self.audit_failure.lock() {
                    *slot = Some(error.to_string());
                }
                ManifestPhase::RepairOnly
            }
        }
    }

    // ── the single durable writer ───────────────────────────────────────

    fn classify_non_authority(&self, version: u64) -> Classified {
        let (cohort_id, seen_version) = match self.cached.lock() {
            Ok(cached) => (cached.manifest.cohort_id.clone(), cached.manifest.version),
            Err(_) => {
                return Classified::new(
                    CohortError::EStatePoisoned,
                    ManifestRefusalClass::Unavailable,
                )
            }
        };
        let error = CohortError::ECohortManifestFork {
            reason: CohortManifestForkReason::NonAuthoritySigner,
            seen_version,
            rejected_version: version,
        };
        self.note_audit(&CohortAuditEvent::ReissueRejected {
            cohort_id,
            seen_version,
            rejected_version: version,
            reason: error.to_string(),
        });
        Classified::new(error, ManifestRefusalClass::WrongSigner).versions(
            None,
            Some(seen_version),
            Some(version),
        )
    }

    /// Apply one verified artifact from ANY origin (framed Push, reverse Push,
    /// local issue). The phase transition is exclusive: admission is closed and
    /// drained before floor I/O; Ready is re-opened only on observed complete
    /// state.
    fn apply_bound(
        &self,
        manifest_toml: &str,
        origin: Origin,
        retry_peer: Option<(&HostId, u64)>,
    ) -> Result<BoundApplied, Classified> {
        let (Some(rotation), Some(_)) = (self.cert_rotation.get(), self.apply_sink.get()) else {
            return Err(Classified::closed(ManifestPhase::Booting));
        };
        // Off-lock verification: nothing below is trusted before this.
        let candidate = match CohortManifest::parse_and_validate(manifest_toml, &self.pinned) {
            Ok(candidate) => candidate,
            Err(CohortError::ECohortAuthorityUnpinned { .. }) => {
                return Err(
                    self.classify_non_authority(reissue_version(manifest_toml).unwrap_or_default())
                );
            }
            Err(error) => {
                return Err(Classified::new(error, ManifestRefusalClass::Invalid));
            }
        };
        if candidate.verify_signature(&self.pinned).is_err() {
            return Err(self.classify_non_authority(candidate.version));
        }
        let hash = candidate.canonical_hash();
        let floor = ManifestFloor {
            version: candidate.version,
            canonical_hash: hash,
            schema: candidate.schema_version,
        };
        let mut writer = self.writer.lock().unwrap_or_else(|p| p.into_inner());
        let exclusive = self
            .admission
            .begin_exclusive(
                |phase| {
                    matches!(
                        phase,
                        ManifestPhase::Ready
                            | ManifestPhase::RepairOnly
                            | ManifestPhase::FloorWriteUncertain
                    )
                },
                ManifestPhase::RepairOnly,
            )
            .map_err(Classified::closed)?;
        let prior = exclusive.prior;
        let (result, end_phase) = self.apply_exclusive(
            rotation,
            &mut writer,
            &candidate,
            manifest_toml,
            hash,
            floor,
            origin,
            prior,
            retry_peer,
        );
        let epoch = exclusive.finish(end_phase);
        if end_phase == ManifestPhase::Ready {
            self.after_ready(rotation);
        }
        result.map(|outcome| BoundApplied {
            outcome,
            epoch,
            floor,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_exclusive(
        &self,
        rotation: &PeerCertRotation,
        writer: &mut WriterState,
        candidate: &CohortManifest,
        manifest_toml: &str,
        hash: [u8; 32],
        floor: ManifestFloor,
        origin: Origin,
        prior: ManifestPhase,
        retry_peer: Option<(&HostId, u64)>,
    ) -> (Result<ReissueOutcome, Classified>, ManifestPhase) {
        let pins = rotation.pins();
        let durable = pins.durable_manifest();
        // A durable advance whose covering cleanup failed is finished by the
        // next writer before it does anything else: rewriting the identical
        // admitted image completes the fence clear, never a second promotion.
        if writer.cleanup_pending {
            if let Some(current) = durable.as_ref() {
                if pins.commit_manifest(current).is_ok() {
                    writer.cleanup_pending = false;
                }
            }
        }
        let (cache_version, cache_floor, cohort_id) = match self.cached.lock() {
            Ok(cached) => (
                cached.manifest.version,
                Self::cache_floor(&cached),
                cached.manifest.cohort_id.clone(),
            ),
            Err(_) => {
                return (
                    Err(Classified::new(
                        CohortError::EStatePoisoned,
                        ManifestRefusalClass::Unavailable,
                    )),
                    prior,
                )
            }
        };
        let floor_version = durable.as_ref().map(|d| d.floor.version);
        let reject = |this: &Self, class, error: CohortError, seen: u64| {
            this.note_audit(&CohortAuditEvent::ReissueRejected {
                cohort_id: cohort_id.clone(),
                seen_version: seen,
                rejected_version: floor.version,
                reason: error.to_string(),
            });
            Classified::new(error, class).versions(
                floor_version,
                Some(cache_version),
                Some(floor.version),
            )
        };
        if candidate.cohort_id != cohort_id {
            let error = CohortError::ECohortIdMismatch {
                expected_cohort_id: cohort_id.clone(),
                rejected_cohort_id: candidate.cohort_id.clone(),
                seen_version: cache_version,
                rejected_version: floor.version,
            };
            return (
                Err(reject(
                    self,
                    ManifestRefusalClass::WrongCohort,
                    error,
                    cache_version,
                )),
                prior,
            );
        }
        // A retained uncertain attempt is a recovery constraint: nothing but
        // the identical artifact may proceed.
        let retained = match self.uncertain.lock() {
            Ok(slot) => slot
                .as_ref()
                .map(|a| (a.toml.clone(), a.floor, a.plan.clone())),
            Err(_) => None,
        };
        if prior == ManifestPhase::FloorWriteUncertain
            && retained.as_ref().map(|(toml, ..)| toml.as_str()) != Some(manifest_toml)
        {
            return (
                Err(Classified::new(
                    CohortError::EManifestFloorNotDurable(
                        "the floor write outcome is uncertain; only the identical attempted \
                         artifact may complete it"
                            .into(),
                    ),
                    ManifestRefusalClass::FloorNotDurable,
                )
                .versions(floor_version, Some(cache_version), Some(floor.version))),
                prior,
            );
        }
        // An exact retry is also bound to the peer that is delivering it: its
        // pin must still be active at the nonce the transport observed.
        if prior == ManifestPhase::FloorWriteUncertain {
            if let Some((peer, nonce)) = retry_peer {
                if rotation.pin_generation(peer.as_str()) != Some(nonce) {
                    return (
                        Err(Classified::new(
                            CohortError::EManifestFloorNotDurable(
                                "the exact retry's peer pin or boot nonce is not current".into(),
                            ),
                            ManifestRefusalClass::FloorNotDurable,
                        )
                        .versions(
                            floor_version,
                            Some(cache_version),
                            Some(floor.version),
                        )),
                        prior,
                    );
                }
            }
        }
        let verdict = compare_floor(durable.as_ref().map(|d| &d.floor), &floor);
        match verdict {
            Verdict::Reject(class, reason) => {
                let seen = floor_version.unwrap_or(cache_version);
                let error = CohortError::ECohortManifestFork {
                    reason,
                    seen_version: seen,
                    rejected_version: floor.version,
                };
                (Err(reject(self, class, error, seen)), prior)
            }
            Verdict::Exact => {
                if prior == ManifestPhase::Ready && cache_floor == floor {
                    // Equal-version confirmation of a complete, coherent state.
                    return match self.cached.lock() {
                        Ok(mut cached) => {
                            cached.confirmed_at_secs = self.clock.now_secs();
                            (
                                Ok(ReissueOutcome::Confirmed {
                                    version: floor.version,
                                }),
                                ManifestPhase::Ready,
                            )
                        }
                        Err(_) => (
                            Err(Classified::new(
                                CohortError::EStatePoisoned,
                                ManifestRefusalClass::Unavailable,
                            )),
                            prior,
                        ),
                    };
                }
                // Exact equality repairs the missing projection/audit set from
                // the STORED plan: no recomputation, no second window row.
                let plan = durable
                    .as_ref()
                    .map(|d| self.decode_plan(&d.apply_plan, &d.floor, &candidate.cohort_id))
                    .unwrap_or_else(|| Ok(Vec::new()));
                self.project_after_durable(rotation, candidate, manifest_toml, hash, &floor, plan)
            }
            Verdict::Install | Verdict::Advance => {
                if matches!(verdict, Verdict::Install) && floor.version < cache_version {
                    let error = CohortError::ECohortManifestFork {
                        reason: CohortManifestForkReason::VersionRegression,
                        seen_version: cache_version,
                        rejected_version: floor.version,
                    };
                    return (
                        Err(reject(
                            self,
                            ManifestRefusalClass::CacheRegression,
                            error,
                            cache_version,
                        )),
                        prior,
                    );
                }
                let (records, bytes) = match retained {
                    Some((_, _, plan)) if prior == ManifestPhase::FloorWriteUncertain => {
                        match self.decode_plan(&plan, &floor, &candidate.cohort_id) {
                            Ok(records) => (records, plan),
                            Err(error) => {
                                return (
                                    Err(Classified::new(
                                        error,
                                        ManifestRefusalClass::FloorNotDurable,
                                    )),
                                    prior,
                                )
                            }
                        }
                    }
                    _ => {
                        let windows = match candidate.peer_configs_for(self.local_host.as_str()) {
                            Ok(peers) => rotation.preview(&peers, candidate.version),
                            Err(_) => Vec::new(),
                        };
                        let previous_local =
                            self.cached.lock().ok().and_then(|cached| {
                                self.local_declared_fingerprint(&cached.manifest)
                            });
                        match self.build_plan(
                            candidate,
                            hash,
                            origin,
                            &windows,
                            previous_local.as_ref(),
                        ) {
                            Ok(plan) => plan,
                            Err(error) => {
                                return (
                                    Err(Classified::new(
                                        error,
                                        ManifestRefusalClass::FloorNotDurable,
                                    )
                                    .versions(
                                        floor_version,
                                        Some(cache_version),
                                        Some(floor.version),
                                    )),
                                    prior,
                                )
                            }
                        }
                    }
                };
                let next = DurableManifest {
                    floor,
                    apply_plan: bytes.clone(),
                };
                match pins.commit_manifest(&next) {
                    Ok(()) => {
                        writer.cleanup_pending = false;
                    }
                    // The floor IS durable and advanced; cleanup is retried by
                    // the next write. Never rolled back, promotion never repeated.
                    Err(ManifestWriteError::DurableCleanupFailed(message)) => {
                        writer.cleanup_pending = true;
                        if let Ok(mut slot) = self.audit_failure.lock() {
                            *slot = Some(format!(
                                "pin cleanup failed after durable commit: {message}"
                            ));
                        }
                    }
                    Err(ManifestWriteError::OutcomeUncertain(message)) => {
                        if let Ok(mut slot) = self.uncertain.lock() {
                            *slot = Some(Attempt {
                                toml: manifest_toml.to_string(),
                                floor,
                                plan: bytes,
                            });
                        }
                        return (
                            Err(Classified::new(
                                CohortError::EManifestFloorNotDurable(message),
                                ManifestRefusalClass::FloorNotDurable,
                            )
                            .versions(
                                floor_version,
                                Some(cache_version),
                                Some(floor.version),
                            )),
                            ManifestPhase::FloorWriteUncertain,
                        );
                    }
                    Err(ManifestWriteError::NotPublished(message)) => {
                        return (
                            Err(Classified::new(
                                CohortError::EManifestFloorNotDurable(message),
                                ManifestRefusalClass::FloorNotDurable,
                            )
                            .versions(
                                floor_version,
                                Some(cache_version),
                                Some(floor.version),
                            )),
                            prior,
                        );
                    }
                    Err(ManifestWriteError::Blocked(block)) => {
                        return (
                            Err(Classified::new(
                                CohortError::EManifestFloorNotDurable(format!("{block:?}")),
                                ManifestRefusalClass::FloorNotDurable,
                            )
                            .versions(
                                floor_version,
                                Some(cache_version),
                                Some(floor.version),
                            )),
                            prior,
                        );
                    }
                }
                if let Ok(mut slot) = self.uncertain.lock() {
                    *slot = None;
                }
                self.project_after_durable(
                    rotation,
                    candidate,
                    manifest_toml,
                    hash,
                    &floor,
                    Ok(records),
                )
            }
        }
    }

    /// After the floor is durable: project the planes, complete the required
    /// event set, then replace the cache. Any failure leaves `RepairOnly`; an
    /// exact retry completes the missing steps without a second window.
    fn project_after_durable(
        &self,
        rotation: &PeerCertRotation,
        candidate: &CohortManifest,
        manifest_toml: &str,
        hash: [u8; 32],
        floor: &ManifestFloor,
        records: Result<Vec<ApplyAuditRecord>, CohortError>,
    ) -> (Result<ReissueOutcome, Classified>, ManifestPhase) {
        let fail = |error: CohortError| {
            (
                Err(
                    Classified::new(error, ManifestRefusalClass::FloorNotDurable).versions(
                        Some(floor.version),
                        None,
                        Some(floor.version),
                    ),
                ),
                ManifestPhase::RepairOnly,
            )
        };
        let records = match records {
            Ok(records) => records,
            Err(error) => return fail(error),
        };
        let now = self.clock.now_secs();
        // G = cold-deployment T_grace + the CANDIDATE's confirmation interval,
        // fixed at opening; a confirmation never extends it.
        let grace = self.grace_base.get().copied().unwrap_or_default()
            + Duration::from_secs((candidate.t_stale_secs + 1) / 2);
        match candidate.peer_configs_for(self.local_host.as_str()) {
            Ok(peers) => {
                let prepared = match planned_windows(&records) {
                    Ok(prepared) => prepared,
                    Err(error) => return fail(error),
                };
                match rotation.project(&peers, candidate.version, now, grace, &prepared) {
                    Ok(outcome) => {
                        if let Err(error) =
                            self.credit_projection(rotation, &peers, &outcome, &prepared)
                        {
                            return fail(error);
                        }
                    }
                    Err(error) => return fail(error),
                }
            }
            Err(error) => self.note_audit(&CohortAuditEvent::CertRotationRefused {
                peer: self.local_host.as_str().to_string(),
                reason: error.to_string(),
                version: candidate.version,
            }),
        }
        if let Err(error) = self.complete_apply_set(&candidate.cohort_id, floor, &records) {
            return fail(error);
        }
        let mut cached = match self.cached.lock() {
            Ok(cached) => cached,
            Err(_) => return fail(CohortError::EStatePoisoned),
        };
        self.install_cache(&mut cached, candidate.clone(), hash, manifest_toml, now);
        if let Ok(mut table) = self.peer_convergence.lock() {
            table.retain(|peer, _| {
                cached
                    .manifest
                    .members
                    .iter()
                    .any(|member| member.host_id == peer.as_str())
            });
        }
        drop(cached);
        for map in [&self.outstanding_digest_reads, &self.admitted_digest_reads] {
            match map.lock() {
                Ok(mut map) => map.clear(),
                Err(_) => return fail(CohortError::EStatePoisoned),
            }
        }
        match self.pending_digest_replies.lock() {
            Ok(mut queue) => queue.clear(),
            Err(_) => return fail(CohortError::EStatePoisoned),
        }
        (
            Ok(ReissueOutcome::Applied {
                version: candidate.version,
            }),
            ManifestPhase::Ready,
        )
    }

    /// Credit a projection only when it opened no window the apply plan did
    /// not declare, refused no routed peer, and left the planes exactly as the
    /// signed manifest declares. Anything else is never evidence of an apply.
    fn credit_projection(
        &self,
        rotation: &PeerCertRotation,
        peers: &[maos_a2a_core::A2APeerConfig],
        outcome: &crate::rotation::RotationOutcome,
        planned: &[PlannedWindow],
    ) -> Result<(), CohortError> {
        for opened in &outcome.opened {
            if !planned.iter().any(|window| {
                window.peer == opened.peer
                    && window.retiring == opened.retiring
                    && window.next == opened.next
            }) {
                return Err(CohortError::EApplyAuditIncomplete(format!(
                    "the projection opened a window for {} that the apply plan never declared",
                    opened.peer
                )));
            }
        }
        for refused in &outcome.refused {
            if rotation.peer_route(&HostId(refused.peer.clone())).is_some() {
                return Err(CohortError::EApplyAuditIncomplete(format!(
                    "the projection refused {}: {}",
                    refused.peer, refused.reason
                )));
            }
        }
        self.projection_exact(rotation, peers)
    }

    /// The actual configured route and persisted pin of every declared peer
    /// must equal the signed declaration: the configured route fingerprint is
    /// the declared one; an absent pin awaits first contact; an active pin is
    /// the declared fingerprint, or retires into it through a window this
    /// process tracks (an untracked persisted window has no closer and is
    /// never trusted).
    fn projection_exact(
        &self,
        rotation: &PeerCertRotation,
        peers: &[maos_a2a_core::A2APeerConfig],
    ) -> Result<(), CohortError> {
        let tracked = rotation.status(peers);
        let mismatch = |peer: &str, what: &str| {
            CohortError::EApplyAuditIncomplete(format!(
                "the live projection of {peer} does not match the signed declaration: {what}"
            ))
        };
        for config in peers {
            let peer = config.peer_id.as_str();
            let declared = &config.cert_fingerprint;
            if let Some(route) = rotation.peer_route(&HostId(peer.to_string())) {
                if &route.cert_fingerprint != declared {
                    return Err(mismatch(peer, "configured route identity differs"));
                }
            }
            let Some(view) = rotation.pins().pin_view(&config.peer_id) else {
                continue;
            };
            if view.pin.invalidated.is_some() {
                return Err(mismatch(peer, "the pin is invalidated"));
            }
            match view.next {
                None => {
                    if &view.pin.fingerprint != declared {
                        return Err(mismatch(peer, "the active pin differs"));
                    }
                }
                Some(next) => {
                    let open = tracked.iter().any(|row| {
                        row.peer == peer
                            && row.state == crate::rotation::OPEN
                            && row.instance != 0
                            && row.next == declared.wire()
                            && row.retiring == view.pin.fingerprint.wire()
                    });
                    if &next != declared || !open {
                        return Err(mismatch(peer, "the open window is not a tracked window"));
                    }
                }
            }
        }
        Ok(())
    }

    /// The exact-retry peer must hold an ACTIVE pin (the nonce itself is
    /// compared at the apply, where the transport supplies it).
    fn retry_peer_pinned(&self, peer: Option<&HostId>) -> bool {
        match peer {
            None => true,
            Some(peer) => self
                .cert_rotation
                .get()
                .and_then(|rotation| rotation.pin_generation(peer.as_str()))
                .is_some(),
        }
    }

    fn refusal_for_phase(phase: ManifestPhase) -> ManifestRefusal {
        Classified::closed(phase).refusal
    }

    fn exact_retry_frame(&self, frame: Option<&maos_domain::frame::IacFrame>) -> bool {
        let Some(frame) = frame else {
            return false;
        };
        let Ok(CohortManifestControl::Push { manifest_toml }) =
            CohortManifestControl::from_frame(frame)
        else {
            return false;
        };
        self.uncertain
            .lock()
            .map(|slot| slot.as_ref().is_some_and(|a| a.toml == manifest_toml))
            .unwrap_or(false)
    }
}

impl CourierGate for CohortManifestState {
    /// Signed member, configured plane-A route with a real nonzero endpoint,
    /// and a kind-aware phase. The generation folds epoch, phase, tuple, route
    /// and pin generation, so any change between admission and dispatch makes a
    /// ticket stale. Takes only short, leaf locks and never calls the courier.
    fn route_generation(
        &self,
        peer: &HostId,
        kind: CourierKind,
    ) -> Result<RouteGeneration, GateRefusal> {
        let (phase, epoch) = {
            let inner = self.admission.lock();
            (inner.phase, inner.epoch)
        };
        if self.is_bound() {
            let allowed = match kind {
                CourierKind::ReversePush => phase == ManifestPhase::Ready,
                CourierKind::ScheduledPull | CourierKind::AheadDiscovery => {
                    matches!(phase, ManifestPhase::Ready | ManifestPhase::RepairOnly)
                }
            };
            if !allowed {
                return Err(GateRefusal::PhaseForbidden);
            }
        }
        let (version, tuple_hash) = {
            let cached = self
                .cached
                .lock()
                .map_err(|_| GateRefusal::PhaseForbidden)?;
            if peer == &self.local_host
                || !cached
                    .manifest
                    .members
                    .iter()
                    .any(|member| member.host_id == peer.as_str())
            {
                return Err(GateRefusal::NotSigned);
            }
            (cached.manifest.version, cached.canonical_hash)
        };
        let rotation = self.cert_rotation.get().ok_or(GateRefusal::NotConfigured)?;
        let route = rotation
            .peer_route(peer)
            .ok_or(GateRefusal::NotConfigured)?;
        if !endpoint_dialable(&route.endpoint) {
            return Err(GateRefusal::ZeroRoute);
        }
        let pin_generation = rotation
            .pins()
            .pin_view(&PeerId::new(peer.as_str()))
            .map(|view| view.generation)
            .unwrap_or(0);
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        epoch.hash(&mut hasher);
        (phase as u8).hash(&mut hasher);
        version.hash(&mut hasher);
        tuple_hash.hash(&mut hasher);
        route.endpoint.hash(&mut hasher);
        route.cert_fingerprint.wire().hash(&mut hasher);
        pin_generation.hash(&mut hasher);
        Ok(RouteGeneration(hasher.finish()))
    }
}

impl CohortAdmissionArbiter for CohortManifestState {
    fn manifest_purpose(&self, frame: &maos_domain::frame::IacFrame) -> Option<ManifestPurpose> {
        match CohortManifestControl::from_frame(frame) {
            Ok(CohortManifestControl::Push { .. }) => Some(ManifestPurpose::Push),
            Ok(CohortManifestControl::Pull { .. }) => Some(ManifestPurpose::Pull),
            Err(_) => None,
        }
    }

    fn admit(&self, request: &AdmissionRequest<'_>) -> Result<AdmissionPermit, ManifestRefusal> {
        // Fail closed: an arbiter on a state that never initialized production
        // admission admits nothing.
        if !self.is_bound() {
            return Err(Self::refusal_for_phase(ManifestPhase::Booting));
        }
        let activity = request.activity;
        // The exact-retry shape is structural only: the phase ticket is taken
        // FIRST and the attempted artifact and peer are compared while holding
        // it, so the phase cannot move between the comparison and the effect.
        let retry_shape = matches!(
            activity,
            AdmissionActivity::Manifest {
                purpose: ManifestPurpose::Push,
                direction: AdmissionDirection::Inbound,
            }
        ) && request.frame.is_some();
        let (ticket, phase) = self
            .admission
            .try_shared(|phase| match phase {
                ManifestPhase::Ready => Some(AdmissionPhase::Ready),
                ManifestPhase::RepairOnly => match activity {
                    AdmissionActivity::Manifest {
                        purpose: ManifestPurpose::Pull,
                        direction: AdmissionDirection::Outbound,
                    }
                    | AdmissionActivity::Manifest {
                        purpose: ManifestPurpose::Push,
                        direction: AdmissionDirection::Inbound,
                    } => Some(AdmissionPhase::RepairOnly),
                    _ => None,
                },
                ManifestPhase::FloorWriteUncertain if retry_shape => {
                    Some(AdmissionPhase::ExactRetry)
                }
                _ => None,
            })
            .map_err(Self::refusal_for_phase)?;
        if phase == AdmissionPhase::ExactRetry
            && !(self.exact_retry_frame(request.frame) && self.retry_peer_pinned(request.peer))
        {
            drop(ticket);
            return Err(Self::refusal_for_phase(ManifestPhase::FloorWriteUncertain));
        }
        let epoch = ticket.epoch;
        Ok(AdmissionPermit::new(phase, epoch, ticket))
    }

    fn apply_manifest(
        &self,
        verified_peer: &HostId,
        peer_boot_nonce: u64,
        frame: &maos_domain::frame::IacFrame,
        shared: Option<&AdmissionPermit>,
    ) -> Result<ManifestApplied, ManifestRefusal> {
        match CohortManifestControl::from_frame(frame) {
            Ok(CohortManifestControl::Pull {
                known_version,
                known_hash,
            }) => {
                let Some(permit) = shared else {
                    return Err(Self::refusal_for_phase(ManifestPhase::Applying));
                };
                if permit.phase() != AdmissionPhase::Ready {
                    return Err(Self::refusal_for_phase(ManifestPhase::RepairOnly));
                }
                self.record_peer_convergence(
                    verified_peer,
                    peer_boot_nonce,
                    known_version,
                    known_hash,
                );
                let now = Instant::now();
                let ours = self.version().ok();
                // Reserve (or coalesce) BEFORE the ACK; a full schedule is a
                // typed Busy, never a silent ACK.
                match self
                    .courier
                    .admit(verified_peer, CourierKind::ReversePush, self, now)
                {
                    Ok(_) => {}
                    Err(CourierAdmitError::Busy(_)) => {
                        return Err(ManifestRefusal::new(ManifestRefusalClass::Busy));
                    }
                    Err(CourierAdmitError::Refused(_)) => {
                        return Err(ManifestRefusal::new(ManifestRefusalClass::Unavailable));
                    }
                }
                if ours.is_some_and(|ours| known_version > ours) {
                    // A floor hint schedules bounded discovery only; it never
                    // proves the peer can serve that version.
                    let _ =
                        self.courier
                            .admit(verified_peer, CourierKind::AheadDiscovery, self, now);
                }
                Ok(ManifestApplied {
                    disposition: CohortReissueDisposition::PullRequested,
                    token: None,
                })
            }
            Ok(CohortManifestControl::Push { manifest_toml }) => {
                let applied = self
                    .apply_bound(
                        &manifest_toml,
                        Origin::Push,
                        Some((verified_peer, peer_boot_nonce)),
                    )
                    .map_err(|classified| classified.refusal)?;
                if let Ok(mut receipts) = self.receipts.lock() {
                    receipts.insert(verified_peer.as_str().to_string(), self.clock.now_secs());
                }
                let disposition = match applied.outcome {
                    ReissueOutcome::Applied { version } => {
                        CohortReissueDisposition::Applied { version }
                    }
                    ReissueOutcome::Confirmed { version } => {
                        CohortReissueDisposition::Confirmed { version }
                    }
                };
                Ok(ManifestApplied {
                    disposition,
                    token: Some(AppliedToken::new(
                        applied.epoch,
                        applied.floor.version,
                        applied.floor.canonical_hash,
                        applied.floor.schema,
                    )),
                })
            }
            Err(_) => Err(ManifestRefusal::new(ManifestRefusalClass::Invalid)),
        }
    }

    fn authorize_positive_reply(
        &self,
        _verified_peer: &HostId,
        token: &AppliedToken,
    ) -> Result<AdmissionPermit, ManifestRefusal> {
        if !self.is_bound() {
            return Err(Self::refusal_for_phase(ManifestPhase::Booting));
        }
        let (ticket, ()) = self
            .admission
            .try_shared(|phase| (phase == ManifestPhase::Ready).then_some(()))
            .map_err(Self::refusal_for_phase)?;
        if ticket.epoch != token.epoch() {
            return Err(Self::refusal_for_phase(ManifestPhase::Applying));
        }
        let current = match self.cached.lock() {
            Ok(cached) => Self::cache_floor(&cached),
            Err(_) => return Err(ManifestRefusal::new(ManifestRefusalClass::Unavailable)),
        };
        if current.version != token.version()
            || &current.canonical_hash != token.canonical_hash()
            || current.schema != token.schema()
        {
            return Err(ManifestRefusal::new(ManifestRefusalClass::Unavailable)
                .with_cached_version(current.version)
                .with_rejected_version(token.version()));
        }
        let epoch = ticket.epoch;
        Ok(AdmissionPermit::new(AdmissionPhase::Ready, epoch, ticket))
    }
}

#[cfg(test)]
mod r3_comparator_tests {
    use super::*;

    fn floor(version: u64, hash: u8, schema: u64) -> ManifestFloor {
        ManifestFloor {
            version,
            canonical_hash: [hash; 32],
            schema,
        }
    }

    fn class(verdict: Verdict) -> Option<ManifestRefusalClass> {
        match verdict {
            Verdict::Reject(class, _) => Some(class),
            _ => None,
        }
    }

    #[test]
    fn version_and_schema_are_independent_predicates_not_a_tuple_sort() {
        let current = floor(5, 1, 3);
        // Higher version with a LOWER schema is a downgrade, not an advance.
        assert_eq!(
            class(compare_floor(Some(&current), &floor(9, 2, 2))),
            Some(ManifestRefusalClass::SchemaDowngrade)
        );
        assert_eq!(
            class(compare_floor(Some(&current), &floor(4, 1, 4))),
            Some(ManifestRefusalClass::BelowFloor)
        );
        // Equal version: only exact hash AND schema qualifies.
        assert!(matches!(
            compare_floor(Some(&current), &floor(5, 1, 3)),
            Verdict::Exact
        ));
        assert_eq!(
            class(compare_floor(Some(&current), &floor(5, 2, 3))),
            Some(ManifestRefusalClass::Fork)
        );
        assert_eq!(
            class(compare_floor(Some(&current), &floor(5, 1, 4))),
            Some(ManifestRefusalClass::Fork)
        );
        // Higher version with a nondecreasing schema advances.
        assert!(matches!(
            compare_floor(Some(&current), &floor(6, 3, 3)),
            Verdict::Advance
        ));
        assert!(matches!(
            compare_floor(Some(&current), &floor(6, 3, 4)),
            Verdict::Advance
        ));
        assert!(matches!(
            compare_floor(None, &floor(1, 1, 1)),
            Verdict::Install
        ));
    }

    #[test]
    fn only_a_nonzero_tls_endpoint_is_a_dialable_route() {
        assert!(endpoint_dialable("tls://host-b:7443"));
        assert!(!endpoint_dialable("tls://host-b:0"));
        assert!(!endpoint_dialable("tls://host-b"));
        assert!(!endpoint_dialable("http://host-b:7443"));
        assert!(!endpoint_dialable("tls://:7443"));
    }

    #[test]
    fn an_unfinished_exclusive_phase_fails_closed_and_drains_shared_tickets_first() {
        let core = AdmissionCore::new(ManifestPhase::Ready);
        let (ticket, ()) = core
            .try_shared(|phase| (phase == ManifestPhase::Ready).then_some(()))
            .expect("Ready admits");
        let drain = {
            let core = Arc::clone(&core);
            std::thread::spawn(move || {
                core.begin_exclusive(|_| true, ManifestPhase::RepairOnly)
                    .map(|exclusive| drop(exclusive))
                    .map_err(|_| ())
            })
        };
        // The exclusive phase is closing admission while it waits to drain.
        while core.phase() != ManifestPhase::Applying {
            std::thread::yield_now();
        }
        assert!(core
            .try_shared(|phase| (phase == ManifestPhase::Ready).then_some(()))
            .is_err());
        drop(ticket);
        drain
            .join()
            .expect("drain thread")
            .expect("exclusive began");
        // Dropped unfinished: the configured fail-closed phase.
        assert_eq!(core.phase(), ManifestPhase::RepairOnly);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ed25519_dalek::SigningKey;

    use super::*;
    use crate::audit::InMemoryCohortAuditSink;
    use crate::manifest::{
        CohortAuthority, CohortMember, ConsentMatrix, ConsentTuple, ManifestSignature, TeamEntry,
        COHORT_SCHEMA_V1, COHORT_SCHEMA_V2, COHORT_SCHEMA_V3, COHORT_SCHEMA_V4,
        RESERVED_INTENT_HALT_RECEIPT, RESERVED_INTENT_REISSUE,
    };
    use maos_domain::frame::{ConsentEnvelope, FrameAddress, FramePayload, TelemetryEventPayload};
    use maos_domain::invariants::i1::IntentClass;
    use maos_domain::invariants::i13::IntentLineage;
    use maos_domain::invariants::i3::FrameOrigin;
    use maos_domain::invariants::i8::A2AIntent;
    use maos_domain::region::Region;
    use maos_domain::team::TeamId;
    use maos_spirit_abi::identity::{FrameKind, SpiritId, SpiritRole};
    use smallvec::smallvec;

    fn signing_key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(&[seed; 32])
    }

    fn signed_toml_for(
        version: u64,
        signer: &SigningKey,
        authority: &SigningKey,
        cohort_id: &str,
    ) -> String {
        let manifest = CohortManifest {
            schema_version: COHORT_SCHEMA_V1,
            cohort_id: cohort_id.to_string(),
            version,
            authority: CohortAuthority {
                threshold: 1,
                keys: vec![hex::encode(authority.verifying_key().to_bytes())],
            },
            members: vec![CohortMember {
                host_id: "host-a".into(),
                fingerprint: format!("sha256:{}", "ab".repeat(32)),
                roles: vec!["worker".into()],
                team: None,
            }],
            consent: ConsentMatrix::default(),
            reserved_intents: vec![
                RESERVED_INTENT_REISSUE.into(),
                RESERVED_INTENT_HALT_RECEIPT.into(),
            ],
            t_stale_secs: 120,
            teams: None,
            signature: ManifestSignature { sig: String::new() },
            cross_team_consent: Vec::new(),
        }
        .signed_with(signer);
        toml::to_string(&manifest).expect("serializable test manifest")
    }

    fn signed_tenant_toml(schema_version: u64, version: u64, signer: &SigningKey) -> String {
        let mut manifest: CohortManifest =
            toml::from_str(&signed_toml(version, signer, signer)).unwrap();
        manifest.schema_version = schema_version;
        manifest.teams = Some(vec![
            TeamEntry {
                team_id: TeamId::new("team-a").unwrap(),
                region: Region::canonicalize("region-a").unwrap(),
                datname: "maos_team_a".to_string(),
                members: vec![SpiritId::from("spirit-a")],
            },
            TeamEntry {
                team_id: TeamId::new("team-b").unwrap(),
                region: Region::canonicalize("region-b").unwrap(),
                datname: "maos_team_b".to_string(),
                members: vec![SpiritId::from("spirit-b")],
            },
        ]);
        // Story 13.6a — at V4 the roster also declares which team each host
        // speaks for. `host-a` → `team-a`, every other declared member →
        // `team-b`, so both the match and the mismatch axis are reachable.
        if schema_version == crate::manifest::COHORT_SCHEMA_V4 {
            for member in manifest.members.iter_mut() {
                member.team = Some(if member.host_id == "host-a" {
                    TeamId::new("team-a").unwrap()
                } else {
                    TeamId::new("team-b").unwrap()
                });
            }
        }
        toml::to_string(&manifest.signed_with(signer)).unwrap()
    }

    fn digest_frame(from: &str, to: &str, control: DigestReadControl) -> IacFrame {
        let from_address = FrameAddress {
            spirit_id: SpiritId::from("digest"),
            host_id: Some(HostId(from.into())),
            role: Some(SpiritRole::Worker),
        };
        IacFrame {
            frame_id: [7; 16],
            timestamp_ns: 0,
            logical_clock: 1,
            from: from_address.clone(),
            to: smallvec![FrameAddress {
                spirit_id: SpiritId::from("digest"),
                host_id: Some(HostId(to.into())),
                role: None,
            }],
            kind: FrameKind::TelemetryEvent,
            intent: IntentClass::Readonly,
            payload: FramePayload::TelemetryEvent(
                control.telemetry_payload().expect("valid digest control"),
            ),
            auto_marker: FrameOrigin::SpiritAuto,
            consent_envelope: Some(ConsentEnvelope::with_fine_grained_intent(
                from_address,
                A2AIntent::new(COHORT_INTENT_DIGEST_READ),
            )),
            intent_lineage: IntentLineage::default(),
        }
    }

    fn signed_toml_with_stale_secs(
        version: u64,
        signer: &SigningKey,
        authority: &SigningKey,
        t_stale_secs: u64,
    ) -> String {
        let mut manifest: CohortManifest =
            toml::from_str(&signed_toml_for(version, signer, authority, "cohort-test"))
                .expect("fixture manifest parses");
        manifest.t_stale_secs = t_stale_secs;
        toml::to_string(&manifest.signed_with(signer)).expect("resigned fixture serializes")
    }

    fn signed_toml(version: u64, signer: &SigningKey, authority: &SigningKey) -> String {
        signed_toml_for(version, signer, authority, "cohort-test")
    }

    fn state(
        version: u64,
        signer: &SigningKey,
        audit: Arc<dyn CohortAuditSink>,
    ) -> CohortManifestState {
        let pins = PinnedAuthorityKeys::from_keys(vec![signer.verifying_key()]).unwrap();
        CohortManifestState::load(
            HostId("host-a".into()),
            &signed_toml(version, signer, signer),
            pins,
            audit,
        )
        .unwrap()
    }

    fn consent_state(version: u64, signer: &SigningKey) -> CohortManifestState {
        let manifest = CohortManifest {
            schema_version: COHORT_SCHEMA_V1,
            cohort_id: "consent-state".into(),
            version,
            authority: CohortAuthority {
                threshold: 1,
                keys: vec![hex::encode(signer.verifying_key().to_bytes())],
            },
            members: vec![
                CohortMember {
                    host_id: "host-a".into(),
                    fingerprint: format!("sha256:{}", "aa".repeat(32)),
                    roles: vec!["architect".into()],
                    team: None,
                },
                CohortMember {
                    host_id: "host-b".into(),
                    fingerprint: format!("sha256:{}", "bb".repeat(32)),
                    roles: vec!["receiver".into()],
                    team: None,
                },
            ],
            consent: ConsentMatrix {
                send: vec![ConsentTuple {
                    peer: "host-b".into(),
                    role: "receiver".into(),
                    intent: "cohort-work:write".into(),
                }],
                accept: vec![ConsentTuple {
                    peer: "host-a".into(),
                    role: "architect".into(),
                    intent: "cohort-work:write".into(),
                }],
            },
            reserved_intents: vec![
                RESERVED_INTENT_REISSUE.into(),
                RESERVED_INTENT_HALT_RECEIPT.into(),
            ],
            t_stale_secs: 120,
            teams: None,
            signature: ManifestSignature { sig: String::new() },
            cross_team_consent: Vec::new(),
        }
        .signed_with(signer);
        let pins = PinnedAuthorityKeys::from_keys(vec![signer.verifying_key()]).unwrap();
        CohortManifestState::load(
            HostId("host-b".into()),
            &toml::to_string(&manifest).unwrap(),
            pins,
            Arc::new(InMemoryCohortAuditSink::default()),
        )
        .unwrap()
    }

    #[test]
    fn consent_reads_the_live_manifest_version_for_each_frame() {
        let signer = signing_key(14);
        let state = consent_state(4, &signer);
        state
            .accept_consent("host-a", Some("architect"), "cohort-work:write", Some(4))
            .expect("same-version frame admits");

        let replacement = consent_state(6, &signer).signed_toml().unwrap();
        state.apply_reissue(&replacement).unwrap();
        assert!(matches!(
            state.accept_consent("host-a", Some("architect"), "cohort-work:write", Some(4),),
            Err(CohortError::ECohortManifestSkew {
                sender_version: 4,
                receiver_version: 6,
                delta: 2,
            })
        ));
    }

    #[test]
    fn applies_higher_verified_reissue_after_auditing() {
        let signer = signing_key(7);
        let audit = Arc::new(InMemoryCohortAuditSink::default());
        let state = state(1, &signer, audit.clone());

        assert_eq!(
            state
                .apply_reissue(&signed_toml(2, &signer, &signer))
                .unwrap(),
            ReissueOutcome::Applied { version: 2 }
        );
        assert_eq!(state.version().unwrap(), 2);
        assert!(matches!(
            audit.events().as_slice(),
            [CohortAuditEvent::MemberReissueAccepted { version: 2, .. }]
        ));
    }

    #[test]
    fn peer_absent_from_current_manifest_defers_to_bilateral_path() {
        let signer = signing_key(13);
        let state = state(1, &signer, Arc::new(InMemoryCohortAuditSink::default()));
        assert_eq!(
            CohortManifestGate::consent_decision(
                &state,
                CohortConsentSeam::Send,
                &HostId("host-b".into()),
                None,
                "cohort-work:write",
                None,
            ),
            CohortConsentVerdict::Defer,
            "an unknown peer remains eligible for the legacy bilateral path"
        );
    }

    #[test]
    fn authority_issue_is_journaled_before_member_adoption() {
        let signer = signing_key(6);
        let audit = Arc::new(InMemoryCohortAuditSink::default());
        let state = state(1, &signer, audit.clone());

        assert_eq!(
            state
                .issue_reissue(&signed_toml(2, &signer, &signer))
                .unwrap(),
            ReissueOutcome::Applied { version: 2 }
        );
        assert!(matches!(
            audit.events().as_slice(),
            [
                CohortAuditEvent::AuthorityReissueIssued { version: 2, .. },
                CohortAuditEvent::MemberReissueAccepted { version: 2, .. },
            ]
        ));
    }

    #[test]
    fn same_verified_body_confirms_but_divergent_body_forks() {
        let signer = signing_key(8);
        let audit = Arc::new(InMemoryCohortAuditSink::default());
        let state = state(2, &signer, audit);
        let same = signed_toml(2, &signer, &signer);

        assert_eq!(
            state.apply_reissue(&same).unwrap(),
            ReissueOutcome::Confirmed { version: 2 }
        );

        let divergent = signed_toml_with_stale_secs(2, &signer, &signer, 121);
        let error = state.apply_reissue(&divergent).unwrap_err();
        assert!(matches!(
            error,
            CohortError::ECohortManifestFork {
                reason: CohortManifestForkReason::ConcurrentFork,
                seen_version: 2,
                rejected_version: 2,
            }
        ));
    }

    #[test]
    fn lower_verified_version_is_a_version_regression() {
        let signer = signing_key(9);
        let state = state(2, &signer, Arc::new(InMemoryCohortAuditSink::default()));
        let error = state
            .apply_reissue(&signed_toml(1, &signer, &signer))
            .unwrap_err();

        assert!(matches!(
            error,
            CohortError::ECohortManifestFork {
                reason: CohortManifestForkReason::VersionRegression,
                seen_version: 2,
                rejected_version: 1,
            }
        ));
    }

    #[test]
    fn wrong_signer_is_journaled_with_actual_versions() {
        let authority = signing_key(10);
        let intruder = signing_key(11);
        let audit = Arc::new(InMemoryCohortAuditSink::default());
        let state = state(1, &authority, audit.clone());
        let error = state
            .apply_reissue(&signed_toml(2, &intruder, &authority))
            .unwrap_err();

        assert!(matches!(
            error,
            CohortError::ECohortManifestFork {
                reason: CohortManifestForkReason::NonAuthoritySigner,
                seen_version: 1,
                rejected_version: 2,
            }
        ));
        assert!(matches!(
            audit.events().as_slice(),
            [CohortAuditEvent::ReissueRejected {
                seen_version: 1,
                rejected_version: 2,
                ..
            }]
        ));
        assert_eq!(state.version().unwrap(), 1);
    }

    /// C5 journal lanes through the real rejection entry (`apply_reissue` -> `reject_non_authority`
    /// -> `CohortTransparencyLogSink::append`). Every rejection still returns its typed error, but
    /// only the first reaches the log inside the 60 s lane window; the pinned clock moves by hand.
    /// Plant: delete the `try_take` gate in `CohortTransparencyLogSink::append` and three rows land.
    #[test]
    fn repeated_authenticated_rejections_write_one_durable_row_per_lane_window() {
        use crate::audit::{CohortTransparencyLogSink, RejectionClock, RejectionLane};
        use std::sync::atomic::{AtomicU64, Ordering};
        let authority = signing_key(10);
        let intruder = signing_key(11);
        let log = Arc::new(maos_iac::adapter::TransparencyLogAdapter::open_in_memory(
            12_103,
        ));
        let ms = Arc::new(AtomicU64::new(0));
        let reader = Arc::clone(&ms);
        let clock: RejectionClock =
            Arc::new(move || Duration::from_millis(reader.load(Ordering::SeqCst)));
        let sink = Arc::new(CohortTransparencyLogSink::with_rejection_clock(
            Arc::clone(&log),
            clock,
        ));
        let state = state(1, &authority, sink.clone());
        let rows = || {
            log.query_frames(maos_iac::adapter::transparency_log::FrameFilter {
                intent: Some("cohort:manifest-audit".into()),
                ..Default::default()
            })
            .unwrap()
            .len()
        };
        let offer = |version| {
            state
                .apply_reissue(&signed_toml(version, &intruder, &authority))
                .unwrap_err()
        };

        for version in 2..=4 {
            assert!(matches!(
                offer(version),
                CohortError::ECohortManifestFork {
                    reason: CohortManifestForkReason::NonAuthoritySigner,
                    ..
                }
            ));
        }
        assert_eq!(rows(), 1, "rejections 2 and 3 wrote no durable row");
        assert_eq!(sink.rejection_rows_suppressed(RejectionLane::Other), 2);

        ms.store(60_000, Ordering::SeqCst);
        offer(5);
        assert_eq!(rows(), 2, "the lane refilled at 60 s");
    }

    #[test]
    fn higher_version_cannot_replace_the_cohort_identity() {
        let authority = signing_key(11);
        let audit = Arc::new(InMemoryCohortAuditSink::default());
        let state = state(1, &authority, audit.clone());

        let error = state
            .apply_reissue(&signed_toml_for(2, &authority, &authority, "other-cohort"))
            .unwrap_err();

        assert!(matches!(
            error,
            CohortError::ECohortIdMismatch {
                seen_version: 1,
                rejected_version: 2,
                ..
            }
        ));
        assert!(matches!(
            audit.events().as_slice(),
            [CohortAuditEvent::ReissueRejected {
                seen_version: 1,
                rejected_version: 2,
                ..
            }]
        ));
        assert_eq!(state.manifest().unwrap().cohort_id, "cohort-test");
    }

    #[test]
    fn confirmation_interval_leaves_half_the_stale_lease_for_delivery() {
        let signer = signing_key(12);
        let state = state(1, &signer, Arc::new(InMemoryCohortAuditSink::default()));

        assert_eq!(
            state.confirmation_interval().unwrap(),
            Duration::from_secs(60),
            "a 120-second stale lease must pull at its halfway point"
        );
    }

    struct RejectingAudit;

    impl CohortAuditSink for RejectingAudit {
        fn append(&self, _event: &CohortAuditEvent) -> Result<(), CohortError> {
            Err(CohortError::EAuditAppendFailed(
                "simulated transparency-log failure".into(),
            ))
        }
    }

    #[test]
    fn audit_failure_prevents_reissue_publication() {
        let signer = signing_key(12);
        let state = state(1, &signer, Arc::new(RejectingAudit));

        assert!(matches!(
            state.apply_reissue(&signed_toml(2, &signer, &signer)),
            Err(CohortError::EAuditAppendFailed(_))
        ));
        assert_eq!(state.version().unwrap(), 1);
    }

    #[test]
    fn digest_audit_failure_publishes_no_reply_capability() {
        let signer = signing_key(13);
        let state = state(1, &signer, Arc::new(RejectingAudit));
        let request = digest_frame(
            "host-b",
            "host-a",
            DigestReadControl::Request {
                request_id: "host-b:0001".into(),
                scope: DIGEST_DAILY_SCOPE.into(),
                delegation: None,
            },
        );

        assert!(DigestReadPort::note_admitted_request(
            &state,
            &HostId("host-b".into()),
            "host-b:0001",
            &request,
        )
        .is_err());
        assert!(!DigestReadPort::authorize_reply_send(
            &state,
            &HostId("host-b".into()),
            "host-b:0001",
        ));
        assert!(state
            .drain_pending_digest_replies()
            .expect("queue remains readable")
            .is_empty());
    }

    #[test]
    fn guarded_digest_admission_skips_side_effects_for_duplicates_and_capacity_rejections() {
        let signer = signing_key(14);
        let state = state(1, &signer, Arc::new(InMemoryCohortAuditSink::default()));
        let requester = HostId("host-b".into());

        let first_id = "host-b:guarded-0000";
        let first = digest_frame(
            "host-b",
            "host-a",
            DigestReadControl::Request {
                request_id: first_id.into(),
                scope: DIGEST_DAILY_SCOPE.into(),
                delegation: None,
            },
        );
        let mut guard_calls = 0usize;
        DigestReadPort::note_admitted_request_guarded(
            &state,
            &requester,
            first_id,
            &first,
            &mut || {
                guard_calls += 1;
                Ok(())
            },
        )
        .expect("first request admits");
        DigestReadPort::note_admitted_request_guarded(
            &state,
            &requester,
            first_id,
            &first,
            &mut || {
                guard_calls += 1;
                Ok(())
            },
        )
        .expect("duplicate remains idempotent");
        assert_eq!(
            guard_calls, 1,
            "duplicate request must not repeat irreversible governance"
        );

        for index in 1..MAX_PENDING_DIGEST_READS {
            let request_id = format!("host-b:guarded-{index:04}");
            let frame = digest_frame(
                "host-b",
                "host-a",
                DigestReadControl::Request {
                    request_id: request_id.clone(),
                    scope: DIGEST_DAILY_SCOPE.into(),
                    delegation: None,
                },
            );
            DigestReadPort::note_admitted_request(&state, &requester, &request_id, &frame)
                .expect("fill pending digest capacity");
        }
        let overflow_id = "host-b:guarded-overflow";
        let overflow = digest_frame(
            "host-b",
            "host-a",
            DigestReadControl::Request {
                request_id: overflow_id.into(),
                scope: DIGEST_DAILY_SCOPE.into(),
                delegation: None,
            },
        );
        let mut overflow_guard_calls = 0usize;
        let error = DigestReadPort::note_admitted_request_guarded(
            &state,
            &requester,
            overflow_id,
            &overflow,
            &mut || {
                overflow_guard_calls += 1;
                Ok(())
            },
        )
        .expect_err("over-capacity request must fail closed");
        assert!(error.contains("too many admitted digest reads"));
        assert_eq!(
            overflow_guard_calls, 0,
            "capacity rejection must occur before irreversible governance"
        );
    }

    #[test]
    fn digest_reply_is_immutable_and_manifest_scoped() {
        let signer = signing_key(14);
        let state = state(1, &signer, Arc::new(InMemoryCohortAuditSink::default()));
        let peer = HostId("host-b".into());
        state
            .note_digest_request_sent(&peer, "host-a:0001", DIGEST_DAILY_SCOPE)
            .unwrap();
        let first = DigestSummary {
            frames: 1,
            halts: 2,
            conflicts: 3,
        };
        let reply = digest_frame(
            "host-b",
            "host-a",
            DigestReadControl::Reply {
                request_id: "host-a:0001".into(),
                summary: first.clone(),
            },
        );
        assert_eq!(
            DigestReadPort::observe_reply(&state, &peer, &reply).unwrap(),
            DigestReplyObservation::Accepted
        );
        assert_eq!(
            DigestReadPort::observe_reply(&state, &peer, &reply).unwrap(),
            DigestReplyObservation::Duplicate
        );
        let conflicting = digest_frame(
            "host-b",
            "host-a",
            DigestReadControl::Reply {
                request_id: "host-a:0001".into(),
                summary: DigestSummary {
                    frames: 99,
                    ..first.clone()
                },
            },
        );
        assert!(DigestReadPort::observe_reply(&state, &peer, &conflicting).is_err());
        assert_eq!(state.digest_summary(&peer, "host-a:0001"), Some(first));

        state
            .note_digest_request_sent(&peer, "host-a:0002", DIGEST_DAILY_SCOPE)
            .unwrap();
        state
            .apply_reissue(&signed_toml(2, &signer, &signer))
            .unwrap();
        let revoked = digest_frame(
            "host-b",
            "host-a",
            DigestReadControl::Reply {
                request_id: "host-a:0002".into(),
                summary: DigestSummary::default(),
            },
        );
        assert_eq!(
            DigestReadPort::observe_reply(&state, &peer, &revoked).unwrap(),
            DigestReplyObservation::Unauthorized
        );
    }

    /// `j1-crosshost-2c` AC3.5 (`deferred-work.md:819`) — **nothing is `Duplicate`
    /// until something is durable.**
    ///
    /// The router hands the intake-sink push in as `before_commit`. When that push
    /// fails, the reply must publish NO dedup state: the grant stays outstanding,
    /// no summary is recorded, no receipt is audited, and a retry is answered
    /// `Accepted` rather than `Duplicate`. Before this fix a retry after a
    /// dropped-receiver NACK was told `Duplicate` — an ACK claiming
    /// `delivered: true` — while the frame was still gone.
    #[test]
    fn a_failed_commit_leaves_the_digest_reply_retryable_never_duplicate() {
        let signer = signing_key(21);
        let audit = Arc::new(InMemoryCohortAuditSink::default());
        let state = state(1, &signer, audit.clone());
        let peer = HostId("host-b".into());
        state
            .note_digest_request_sent(&peer, "host-a:0001", DIGEST_DAILY_SCOPE)
            .unwrap();
        let summary = DigestSummary {
            frames: 7,
            halts: 0,
            conflicts: 0,
        };
        let reply = digest_frame(
            "host-b",
            "host-a",
            DigestReadControl::Reply {
                request_id: "host-a:0001".into(),
                summary: summary.clone(),
            },
        );

        let audited_before = audit.events().len();
        let error = DigestReadPort::observe_reply_guarded(&state, &peer, &reply, &mut || {
            Err("intake sink full or receiver dropped — digest reply NOT delivered".to_string())
        })
        .expect_err("a failed commit must surface, not be swallowed");
        assert!(error.contains("NOT delivered"), "{error}");

        // NOTHING was published.
        assert_eq!(
            state.digest_summary(&peer, "host-a:0001"),
            None,
            "a reply that was never handed over must not be recorded"
        );
        assert_eq!(
            audit.events().len(),
            audited_before,
            "no DigestReplyReceived receipt may be audited for an undelivered reply"
        );

        // And the retry is RETRYABLE — this is the assertion `:819` was about.
        let observation = DigestReadPort::observe_reply(&state, &peer, &reply)
            .expect("the grant must still be outstanding");
        assert_eq!(
            observation,
            DigestReplyObservation::Accepted,
            "a retry after a failed commit must be accepted, never reported Duplicate"
        );
        assert_eq!(state.digest_summary(&peer, "host-a:0001"), Some(summary));

        // Only NOW is a second attempt a duplicate.
        assert_eq!(
            DigestReadPort::observe_reply(&state, &peer, &reply).unwrap(),
            DigestReplyObservation::Duplicate
        );
    }
    #[test]
    fn signed_v3_cache_refuses_higher_version_v2_reissue() {
        let signer = signing_key(15);
        let pins = PinnedAuthorityKeys::from_keys(vec![signer.verifying_key()]).unwrap();
        let state = CohortManifestState::load(
            HostId("host-a".into()),
            &signed_tenant_toml(COHORT_SCHEMA_V3, 1, &signer),
            pins,
            Arc::new(InMemoryCohortAuditSink::default()),
        )
        .unwrap();
        let error = state
            .apply_reissue(&signed_tenant_toml(COHORT_SCHEMA_V2, 2, &signer))
            .unwrap_err();
        assert!(matches!(
            error,
            CohortError::ECohortManifestFork {
                reason: CohortManifestForkReason::SchemaDowngrade,
                seen_version: 1,
                rejected_version: 2,
            }
        ));
    }

    /// Story 13.6a (AC1) — once V4 is cached, a V4→V3 reissue is refused on the
    /// SHIPPED `SchemaDowngrade` path and locally audited, even though its
    /// manifest revision is higher. Without this an operator could revoke every
    /// host→team edge in the cohort by re-issuing the predecessor schema.
    #[test]
    fn signed_v4_cache_refuses_higher_version_v3_reissue_and_audits_it() {
        let signer = signing_key(16);
        let pins = PinnedAuthorityKeys::from_keys(vec![signer.verifying_key()]).unwrap();
        let audit = Arc::new(InMemoryCohortAuditSink::default());
        let state = CohortManifestState::load(
            HostId("host-a".into()),
            &signed_tenant_toml(COHORT_SCHEMA_V4, 1, &signer),
            pins,
            audit.clone(),
        )
        .unwrap();
        // Positive control first: a higher revision AT V4 is accepted, so the
        // refusal below is about the schema floor and not about revisions.
        state
            .apply_reissue(&signed_tenant_toml(COHORT_SCHEMA_V4, 2, &signer))
            .expect("a same-schema higher revision must still apply");

        let error = state
            .apply_reissue(&signed_tenant_toml(COHORT_SCHEMA_V3, 3, &signer))
            .unwrap_err();
        assert!(matches!(
            error,
            CohortError::ECohortManifestFork {
                reason: CohortManifestForkReason::SchemaDowngrade,
                seen_version: 2,
                rejected_version: 3,
            }
        ));
        assert!(audit.events().iter().any(|event| matches!(
            event,
            CohortAuditEvent::ReissueRejected { reason, .. } if reason.contains("schema_downgrade")
        )));
        // The edge survives the refused downgrade.
        assert_eq!(state.team_of_local_host().as_deref(), Some("team-a"));
    }
}
