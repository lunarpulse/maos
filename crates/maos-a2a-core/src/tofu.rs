//! TOFU (Trust On First Use) pin store + re-pin protocol.
//!
//! Per architecture §7.2: "First-contact TOFU pinning verifies the configured
//! fingerprint; subsequent connections re-verify against the pinned cert."
//!
//! Per NFR-Rel-6 (Story 6.3 AC4): "Spirit-restart invalidates prior A2A TOFU
//! pins; re-pin protocol with consent confirmation."
//!
//! Story 23-7 (revision 3 §2–3) adds, on the same store, the durable manifest
//! floor ([`DurableManifest`]) and a coherent per-peer decision view
//! ([`PinView`]). Nothing here decides whether a manifest is admissible: the
//! cohort layer owns the comparator and calls [`InMemoryTofuPinStore::commit_manifest`]
//! only after it has passed; the store enforces monotonicity again so a caller
//! cannot lower or fork the floor.

use crate::error::A2AError;
use crate::identity::{PeerCertFingerprint, PeerId};
use async_trait::async_trait;
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime};

/// A TOFU pin record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TofuPin {
    pub peer: PeerId,
    pub fingerprint: PeerCertFingerprint,
    /// Spirit boot_nonce captured at pin time. NFR-Rel-6: when a new
    /// boot_nonce arrives for the same `(peer, spirit_id)`, the pin is
    /// invalidated and re-pin consent is required.
    pub boot_nonce: u64,
    /// Monotonic time at pin (used for staleness diagnostics; NOT a TTL).
    pub pinned_at_ns: u64,
    /// When the pin was invalidated; `None` = active.
    pub invalidated: Option<Invalidated>,
    /// Approval id of the operator consent that re-pinned this record.
    /// `None` for the first-contact pin; populated by re-pin approval.
    pub repin_approval_id: Option<[u8; 16]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Invalidated {
    SpiritRestarted { prior_boot_nonce: u64 },
    Manual,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[non_exhaustive]
pub enum EPinMismatch {
    #[error("TOFU pin mismatch for peer {peer}: pinned {pinned} observed {observed}")]
    Mismatch {
        peer: String,
        pinned: String,
        observed: String,
    },
    #[error("no TOFU pin recorded for peer {0} — first-contact not yet attempted")]
    NotPinned(String),
    #[error("TOFU pin invalidated for peer {peer}: {reason}")]
    Invalidated { peer: String, reason: String },
    /// Story 14-2 / AC2.2.a.i — `open_rotation_window` refused a `next`
    /// fingerprint already held by ANOTHER peer's current pin or open
    /// window. Founder-ratified 2026-08-28 as a NEW variant (never a reuse
    /// of `Mismatch`): a collision is an impersonation attempt in progress,
    /// a different security event than "observed cert does not match the
    /// pin", and conflating them makes the two indistinguishable in logs
    /// and SIEM precisely when someone is investigating one. `EPinMismatch`
    /// is `#[non_exhaustive]`, so the variant is non-breaking downstream.
    #[error("rotation window refused for peer {peer}: fingerprint {fingerprint} is already held by {colliding_peer}")]
    FingerprintCollision {
        peer: String,
        colliding_peer: String,
        fingerprint: String,
    },
}

/// Operator decision on a re-pin request.
///
/// Story 6.3 AC4: re-pin requires explicit consent confirmation via the
/// Approval Decision Log (the existing `interactive` prompt-class surface
/// from architecture §8.3). The decision is recorded by `approval_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RePinDecision {
    AcceptedByOperator {
        approval_id: [u8; 16],
    },
    RejectedByOperator {
        reason: String,
    },
    /// Operator approved the re-pin, but the store refused to materialize it
    /// because doing so would violate a security invariant.
    RejectedByStore {
        error: EPinMismatch,
    },
    /// Story 21-3 — the approval was not applied because the pin file could
    /// not be written; the pin stays invalidated and the request stays pending.
    PersistFailed {
        detail: String,
    },
    TimedOut,
}

/// Story 19-7 / D-19-7-06 A — lifetime of a pending re-pin request
/// (Story 6.3 AC4 4.5).
pub const REPIN_REQUEST_TTL: Duration = Duration::from_secs(300);

/// Story 19-7 — one NFR-Rel-6 restart detection awaiting operator consent.
/// `pinned_fingerprint` is the invalidated pin's identity, the one a
/// consented re-pin keeps (D-19-7-04 A). `expired` is computed from the
/// store's monotonic deadline by [`InMemoryTofuPinStore::pending_repins`];
/// it is `false` in the value handed to the sink and in the one returned by
/// [`InMemoryTofuPinStore::record_repin_decision`] (which refuses expired
/// requests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepinRequest {
    pub peer: PeerId,
    pub pinned_fingerprint: PeerCertFingerprint,
    pub prior_boot_nonce: u64,
    pub observed_boot_nonce: u64,
    pub detected_at: SystemTime,
    pub expires_at: SystemTime,
    pub expired: bool,
}

/// Story 19-7 / D-19-7-05 A — the operator verdict recorded on a pending
/// request for [`TofuPinStore::await_repin_consent`] to consume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepinVerdict {
    Approve { approval_id: [u8; 16] },
    Reject { reason: String },
}

/// Story 19-7 — why a verdict was not recorded; nothing changed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RepinDecisionError {
    #[error("no re-pin request pending for peer {peer}")]
    NotPending { peer: String },
    #[error("re-pin request for peer {peer} observed boot_nonce {observed}, not {supplied}")]
    NonceMismatch {
        peer: String,
        observed: u64,
        supplied: u64,
    },
    #[error("re-pin request for peer {peer} expired")]
    Expired { peer: String },
}

/// Story 19-7 / D-19-7-08 A — receives every new restart detection, in
/// detection order: it is invoked while the store's `window_lock` is held.
/// It MUST therefore only hand the request off without blocking (e.g. a
/// bounded channel `try_send`) and MUST NOT call back into the store — a
/// blocking sink stalls every pin-lifecycle write, a re-entrant one deadlocks.
pub type RepinSink = Arc<dyn Fn(&RepinRequest) + Send + Sync>;

struct PendingRepin {
    request: RepinRequest,
    deadline: Instant,
    verdict: Option<RepinVerdict>,
    /// Edge F4 — a rotation window was open for the peer at (any) detection
    /// of this request; an approval is then refused by the store.
    rotating: bool,
}

/// Story 21-3 — one peer's durable pin row. `pinned_at_ns`, rotation windows
/// and recorded verdicts are never part of it: a restart closes every window
/// and a verdict is not consent that outlives the process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinRecord {
    pub pin: TofuPin,
    /// The `[[tcp.peer_pins]]` entry `(fingerprint, boot_nonce)` this peer was
    /// seeded from (D-21-3-02).
    pub anchor: (PeerCertFingerprint, u64),
    /// Count of pinned-fingerprint changes since first seed (D-21-3-05).
    pub generation: u64,
    /// Observed boot nonce of the pending re-pin request (D-21-3-03 A). A request
    /// armed while a rotation window was open is not recorded: it is not approvable.
    pub pending_observed: Option<u64>,
    /// Story 23-7 — the pin was promoted past its configured anchor AND the
    /// image recording that promotion was durably committed. Set only by a
    /// complete successful write; cleared by a re-seed or a fingerprint-changing
    /// re-pair. Never inferred from `generation` or `anchor`.
    pub promoted: bool,
}

/// Upper bound on the immutable apply plan stored beside the floor (C5: ≤ 1 MiB).
pub const MAX_APPLY_PLAN_BYTES: usize = 1 << 20;

/// Story 23-7 — the independently durable high-water record
/// `F = (version, canonical_signed_hash, manifest_schema)`. The pin-file format
/// version is NOT the manifest schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestFloor {
    pub version: u64,
    pub canonical_hash: [u8; 32],
    pub schema: u64,
}

/// The floor plus the immutable apply plan persisted in the same image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableManifest {
    pub floor: ManifestFloor,
    pub apply_plan: Vec<u8>,
}

/// How a candidate relates to the current floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManifestStep {
    /// No floor yet: the first install.
    Install,
    /// Higher version, nondecreasing schema.
    Advance,
    /// Exactly the current floor and plan (an idempotent rewrite).
    Same,
}

impl DurableManifest {
    /// Structural validity: manifest `version ≥ 1`, `schema ≥ 1`, bounded plan.
    pub fn validate(&self) -> Result<(), ManifestBlock> {
        if self.floor.version < 1 || self.floor.schema < 1 {
            return Err(ManifestBlock::InvalidManifest);
        }
        if self.apply_plan.len() > MAX_APPLY_PLAN_BYTES {
            return Err(ManifestBlock::InvalidManifest);
        }
        Ok(())
    }

    /// The store-level monotonic predicate (R3 §2): lower version, lower schema
    /// and an equal-version fork all conflict; only exact equality or a higher
    /// version with nondecreasing schema proceeds. Version and schema are
    /// independent predicates, not a tuple sort.
    pub fn step_from(&self, current: Option<&Self>) -> Result<ManifestStep, ManifestBlock> {
        let Some(current) = current else {
            return Ok(ManifestStep::Install);
        };
        let (new, old) = (&self.floor, &current.floor);
        if new.version < old.version || new.schema < old.schema {
            return Err(ManifestBlock::FloorConflict);
        }
        if new.version == old.version {
            return if self == current {
                Ok(ManifestStep::Same)
            } else {
                Err(ManifestBlock::FloorConflict)
            };
        }
        Ok(ManifestStep::Advance)
    }
}

/// Why a manifest write was refused without any attempt to publish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManifestBlock {
    /// The store has no manifest-capable durable port.
    NoDurablePort,
    /// The port does not implement manifest images.
    Unsupported,
    /// A previous attempt's outcome is uncertain and a different artifact was presented.
    UncertainWritePending,
    /// Lower version, lower schema, or an equal-version fork against the floor.
    FloorConflict,
    /// The actual stored image is neither the known prior nor the attempted image.
    ImageConflict,
    /// Malformed tuple or oversized plan.
    InvalidManifest,
    /// The writer's own state was poisoned by a panic.
    WriterPoisoned,
}

/// Closed outcome of a manifest (floor) write.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestWriteError {
    /// Nothing was published; the prior complete image stands.
    #[error("manifest not published: {0}")]
    NotPublished(String),
    /// The image may or may not have survived (rename done, parent sync failed,
    /// or reconciliation unfinished). Only the identical artifact may retry.
    #[error("manifest write outcome uncertain: {0}")]
    OutcomeUncertain(String),
    /// The image is durable and the floor advanced; clearing the fence failed or
    /// the image did not cover outstanding narrowing. Do not roll back or repeat.
    #[error("manifest durable but cleanup failed: {0}")]
    DurableCleanupFailed(String),
    /// Refused before any write.
    #[error("manifest write blocked: {0:?}")]
    Blocked(ManifestBlock),
}

/// Story 23-7 — one peer's decision state read from ONE entry, so flat and
/// peer-scoped decisions never see a torn mix of pin, window and promotion.
/// Open windows are in-memory only. `promoted` is the committed marker: it is
/// `false` while a promotion's image is not yet completely durable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinView {
    pub pin: TofuPin,
    pub next: Option<PeerCertFingerprint>,
    pub window_instance: Option<u64>,
    pub generation: u64,
    pub promoted: bool,
}

/// Story 21-3 / D-21-3-01 A — the synchronous durability port. Every method runs
/// under the store's `window_lock` (never on a verifier read path), so none may
/// call back into the store. The manifest methods have defaults, so a port that
/// predates Story 23-7 compiles unchanged and refuses manifest writes.
// maos-control: a2a_pin_store
pub trait PinPersistence: Send + Sync {
    /// The records read and validated when the backing file was opened.
    fn load(&self) -> Vec<PinRecord>;
    /// Durably replace the whole record set. A success also lifts any fence.
    fn store(&self, records: &[PinRecord]) -> Result<(), String>;
    /// A narrowing transition (retirement, invalidation) could not be written:
    /// durably mark the backing file untrustworthy so the next open refuses
    /// instead of reviving the older snapshot. It must not need a fresh
    /// directory entry, since the failing write may be exactly that.
    fn fence(&self) -> Result<(), String>;
    /// The floor loaded with the file, if any.
    fn load_manifest(&self) -> Option<DurableManifest> {
        None
    }
    /// Durably fence BEFORE a live narrowing and return its sequence number.
    fn fence_before_narrowing(&self) -> Result<u64, String> {
        Ok(0)
    }
    /// `store`, stating the highest narrowing sequence the image reflects; the
    /// fence is cleared only if that covers every outstanding narrowing.
    fn store_covering(&self, records: &[PinRecord], _covers: u64) -> Result<(), String> {
        self.store(records)
    }
    /// Write one complete image of `records` plus the advanced floor and plan.
    fn commit_manifest_image(
        &self,
        _records: &[PinRecord],
        _next: &DurableManifest,
        _covers: u64,
    ) -> Result<(), ManifestWriteError> {
        Err(ManifestWriteError::Blocked(ManifestBlock::Unsupported))
    }
    /// Whether `store`/`store_covering` write the committed-promotion marker
    /// durably. Defaults to `false`: a port that cannot record markers (the v1
    /// file format) must not let the store claim a promotion is committed. A
    /// port that does (a v2 file, or a fixture that says so) overrides it. A
    /// complete manifest image ([`Self::commit_manifest_image`]) is always
    /// marker-bearing.
    fn records_promotion_marker(&self) -> bool {
        false
    }
}

/// One peer's whole in-memory state; reads take a single entry lock.
struct Entry {
    pin: TofuPin,
    /// Open rotation window: `(next fingerprint, instance)`. Never persisted.
    next: Option<(PeerCertFingerprint, u64)>,
    anchor: (PeerCertFingerprint, u64),
    generation: u64,
    /// Committed: a known marker-bearing durable write carried it. Never set
    /// for a store without a port, or for a port that cannot record markers.
    promoted: bool,
    /// Promoted in memory; becomes `promoted` after the next complete write.
    promotion_pending: bool,
}

/// TOFU pin store trait. [`InMemoryTofuPinStore`] is the only implementation;
/// durability is a [`PinPersistence`] port on it (implemented by
/// `maos-persistence`'s `FilePinStore`), so this surface stays unchanged.
#[async_trait]
pub trait TofuPinStore: Send + Sync {
    /// First-contact pin recording. The operator config's declared fingerprint
    /// is matched against the observed cert fingerprint; mismatch fires
    /// `EPinMismatch::Mismatch` at first contact (the strict-binding semantic
    /// from architecture §7.2).
    async fn pin_first_contact(
        &self,
        peer: &PeerId,
        observed: &PeerCertFingerprint,
        declared: &PeerCertFingerprint,
        boot_nonce: u64,
    ) -> Result<TofuPin, EPinMismatch>;

    /// Re-verify: every subsequent connection compares the observed cert to
    /// the pinned fingerprint. NFR-Sec-12: 100% pin-mismatch detected.
    async fn verify_pinned(
        &self,
        peer: &PeerId,
        observed: &PeerCertFingerprint,
    ) -> Result<(), EPinMismatch>;

    /// NFR-Rel-6: Spirit-restart invalidates prior A2A TOFU pins. Called
    /// from `LifecycleHooks::on_restart_observed_at_peer`; the pin is
    /// marked `Invalidated::SpiritRestarted` and re-pin consent is required.
    async fn invalidate_for_restart(
        &self,
        peer: &PeerId,
        prior_boot_nonce: u64,
    ) -> Result<(), A2AError>;

    /// Await operator re-pin consent decision. Returns the decision recorded
    /// in the Approval Decision Log. On acceptance, materializes a new pin
    /// with the supplied `new_boot_nonce`.
    async fn await_repin_consent(
        &self,
        peer: &PeerId,
        new_observed: &PeerCertFingerprint,
        new_boot_nonce: u64,
    ) -> RePinDecision;

    /// Read the current pin (if any) — used by the chaos harness + diagnostics.
    async fn get_pin(&self, peer: &PeerId) -> Option<TofuPin>;

    /// Story 8.9 / AC6.3 (G5b) — ATOMIC compare-and-invalidate for Spirit-restart
    /// detection. Reads the stored `boot_nonce` and, iff it differs from
    /// `observed_boot_nonce`, marks the pin `Invalidated::SpiritRestarted` —
    /// under ONE critical section so a concurrent intake cannot interleave
    /// between the read and the invalidation (the prior `get_pin` + separate
    /// `invalidate_for_restart` was a check-then-act TOCTOU). Returns
    /// `Ok(Some(prior_boot_nonce))` when the pin was invalidated, `Ok(None)` when
    /// the nonce matched (no-op) or no pin exists.
    async fn invalidate_if_boot_nonce_differs(
        &self,
        peer: &PeerId,
        observed_boot_nonce: u64,
    ) -> Result<Option<u64>, A2AError>;
}

/// Default in-memory TOFU pin store, and the only [`TofuPinStore`]. It is made
/// durable through an optional [`PinPersistence`] port, never a second store:
/// the 14-2/19-7 lock-ordering invariants live in this one implementation.
pub struct InMemoryTofuPinStore {
    /// One entry per peer holding the pin, its rotation window (Story 14-2:
    /// never persisted, so a reboot closes it and no widened trust is revived;
    /// `PinnedFingerprint` deliberately has no `next`), anchor, generation and
    /// committed-promotion marker. Story 23-7 / D-R21: a single entry, so a
    /// reader sees one coherent decision state without a seqlock.
    entries: DashMap<String, Entry>,
    /// §A6 mid-story (Blind-3/Edge-2): serializes open's scan+insert,
    /// close's remove+promote, the invalidation/re-pin lifecycle and manifest
    /// commits — no half-applied window can interleave. Lock ORDER:
    /// `window_lock` BEFORE any `entries` lock.
    window_lock: Arc<std::sync::Mutex<()>>,
    /// Story 19-7 / D-19-7-06 A — peer → restart detection awaiting consent,
    /// written only under `window_lock`. A detection with a different
    /// observed nonce (or after expiry) supersedes the entry, dropping any
    /// recorded verdict; a repeat of the same nonce leaves it untouched.
    /// No intake path re-detects an invalidated pin: router intake refuses it in
    /// `verify_pinned` (`-32002`) before `invalidate_if_boot_nonce_differs`
    /// runs, and over TCP the LISTEN-side TLS verifier
    /// ([`InMemoryTofuPinStore::find_active_pin_by_fingerprint`]) refuses its
    /// certificate even earlier. The supersede, repeat and post-expiry branches
    /// are reachable only by direct store calls (tests); in production no
    /// further detection occurs for that peer until consent re-activates the
    /// pin or this host restarts. There is no public pin-removal or
    /// manual-invalidation API; were one added, it should drop the peer's entry
    /// here (consent re-checks the pin anyway).
    pending_repins: DashMap<String, PendingRepin>,
    repin_ttl: Duration,
    repin_sink: OnceLock<RepinSink>,
    persistence: Option<Arc<dyn PinPersistence>>,
    /// A narrowing transition could not be persisted; cleared by the next
    /// successful write.
    degraded: AtomicBool,
    /// Instance numbers for opened rotation windows.
    window_seq: AtomicU64,
    /// Highest narrowing sequence the port issued; every image written under
    /// `window_lock` reflects all of them.
    narrow_seq: AtomicU64,
    /// The admitted durable floor (never an uncertain attempt).
    floor: std::sync::Mutex<Option<DurableManifest>>,
    /// The attempted artifact of a write whose outcome is uncertain.
    uncertain: std::sync::Mutex<Option<DurableManifest>>,
}

impl Default for InMemoryTofuPinStore {
    fn default() -> Self {
        Self {
            entries: DashMap::new(),
            window_lock: Arc::new(std::sync::Mutex::new(())),
            pending_repins: DashMap::new(),
            repin_ttl: REPIN_REQUEST_TTL,
            repin_sink: OnceLock::new(),
            persistence: None,
            degraded: AtomicBool::new(false),
            window_seq: AtomicU64::new(0),
            narrow_seq: AtomicU64::new(0),
            floor: std::sync::Mutex::new(None),
            uncertain: std::sync::Mutex::new(None),
        }
    }
}

fn plain<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl InMemoryTofuPinStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Story 19-7 — override the pending-request lifetime (default
    /// [`REPIN_REQUEST_TTL`]).
    pub fn with_repin_ttl(mut self, ttl: Duration) -> Self {
        self.repin_ttl = ttl;
        self
    }

    /// Story 21-3 / D-21-3-01 A — make every pin-lifecycle write durable
    /// through `port`. The port's loaded floor, if any, becomes this store's.
    pub fn with_persistence(mut self, port: Arc<dyn PinPersistence>) -> Self {
        *plain(&self.floor) = port.load_manifest();
        self.persistence = Some(port);
        self
    }

    /// Story 23-7 — the admitted durable floor and its apply plan. An uncertain
    /// attempt is never reported here; see [`Self::uncertain_manifest`].
    pub fn durable_manifest(&self) -> Option<DurableManifest> {
        plain(&self.floor).clone()
    }

    /// Story 23-7 — the retained attempted artifact of a write whose outcome is
    /// uncertain: a recovery constraint, never an admitted floor.
    pub fn uncertain_manifest(&self) -> Option<DurableManifest> {
        plain(&self.uncertain).clone()
    }

    /// Story 23-7 — `peer`'s promotion is committed: the image recording it
    /// was completely written by a marker-bearing durable store. `false` for an
    /// unknown peer, a pending promotion, or a store with no such port.
    pub fn has_committed_promotion(&self, peer: &PeerId) -> bool {
        self.entries
            .get(peer.as_str())
            .is_some_and(|entry| entry.promoted)
    }

    /// A write whose outcome is uncertain pins the durable image to one artifact:
    /// every pin, window and re-pin write is refused while it stands. Read under
    /// `window_lock` by every writer, before any mutation.
    fn write_uncertain(&self) -> bool {
        plain(&self.uncertain).is_some()
    }

    fn uncertain_refusal(&self, peer: &PeerId) -> EPinMismatch {
        EPinMismatch::Invalidated {
            peer: peer.as_str().to_string(),
            reason: "pin writes refused: manifest write outcome uncertain".into(),
        }
    }

    /// A complete pin-set write is known to have carried the promotion marker:
    /// the port says so, or a durable manifest floor (a v2 file) is held.
    fn marker_durable(&self) -> bool {
        self.persistence
            .as_ref()
            .is_some_and(|port| port.records_promotion_marker() || plain(&self.floor).is_some())
    }

    /// Story 23-7 — the one door to a v2 floor image. Serialized with every pin
    /// writer under `window_lock`; writes the actual whole pin records, the floor
    /// and the plan as one image. The floor is monotone: lower version, lower
    /// schema or an equal-version fork is `Blocked(FloorConflict)`. After an
    /// `OutcomeUncertain`, only the identical artifact may retry.
    pub fn commit_manifest(&self, next: &DurableManifest) -> Result<(), ManifestWriteError> {
        use ManifestWriteError::{Blocked, DurableCleanupFailed, OutcomeUncertain};
        let _guard = self.lock_window();
        let Some(port) = &self.persistence else {
            return Err(Blocked(ManifestBlock::NoDurablePort));
        };
        next.validate().map_err(Blocked)?;
        match plain(&self.uncertain).as_ref() {
            Some(attempted) if attempted != next => {
                return Err(Blocked(ManifestBlock::UncertainWritePending))
            }
            Some(_) => {}
            None => {
                next.step_from(plain(&self.floor).as_ref())
                    .map_err(Blocked)?;
            }
        }
        let records = self.records_with(None);
        match port.commit_manifest_image(&records, next, self.narrow_seq.load(Ordering::Acquire)) {
            Ok(()) => {
                *plain(&self.floor) = Some(next.clone());
                *plain(&self.uncertain) = None;
                self.degraded.store(false, Ordering::Release);
                self.finalize_promotions();
                Ok(())
            }
            Err(DurableCleanupFailed(detail)) => {
                // Durable: the floor advanced and is not rolled back. Promotions stay
                // uncommitted while the fence outcome is unresolved.
                *plain(&self.floor) = Some(next.clone());
                *plain(&self.uncertain) = None;
                self.degraded.store(true, Ordering::Release);
                Err(DurableCleanupFailed(detail))
            }
            Err(OutcomeUncertain(detail)) => {
                *plain(&self.uncertain) = Some(next.clone());
                Err(OutcomeUncertain(detail))
            }
            Err(other) => Err(other),
        }
    }

    /// Story 19-7 / D-19-7-08 A — set-once detection sink, installable on a
    /// bound (shared) store. Called under `window_lock` (see [`RepinSink`] for
    /// the non-blocking requirement), once per new or superseding detection,
    /// so sink rows follow detection order. Requests already pending (re-armed
    /// at boot, D-21-3-03 A) are replayed through it on install. `false`: one
    /// is already installed, `sink` dropped.
    #[must_use]
    pub fn install_repin_sink(&self, sink: RepinSink) -> bool {
        let _guard = self.lock_window();
        if self.repin_sink.set(sink).is_err() {
            return false;
        }
        if let Some(sink) = self.repin_sink.get() {
            self.pending_repins
                .iter()
                .for_each(|entry| sink(&entry.request));
        }
        true
    }

    /// Story 19-7 — every pending request, `expired` stamped from the
    /// monotonic deadline. Expired ones stay listed until superseded so a
    /// decision on them reads `Expired`, not `NotPending`.
    pub fn pending_repins(&self) -> Vec<RepinRequest> {
        let now = Instant::now();
        self.pending_repins
            .iter()
            .map(|entry| RepinRequest {
                expired: now >= entry.deadline,
                ..entry.request.clone()
            })
            .collect()
    }

    /// Story 21-3 — install a record loaded from the durable file without
    /// writing it back (boot reconciliation calls [`Self::flush`] once after).
    /// An invalidated pin with a recorded request is re-armed with a fresh TTL
    /// (D-21-3-03 A); rotation windows are never restored.
    pub fn restore(&self, record: PinRecord) -> Result<(), EPinMismatch> {
        let _guard = self.lock_window();
        if self.write_uncertain() {
            return Err(self.uncertain_refusal(&record.pin.peer));
        }
        let PinRecord {
            pin,
            anchor,
            generation,
            pending_observed,
            promoted,
        } = record;
        if let Some(colliding_peer) = self.colliding_peer(&pin.peer, &pin.fingerprint) {
            return Err(EPinMismatch::FingerprintCollision {
                peer: pin.peer.as_str().to_string(),
                colliding_peer,
                fingerprint: pin.fingerprint.wire(),
            });
        }
        if self.entries.contains_key(pin.peer.as_str()) {
            return Err(EPinMismatch::Invalidated {
                peer: pin.peer.as_str().to_string(),
                reason: "pin already exists — duplicate peer".into(),
            });
        }
        let key = pin.peer.as_str().to_string();
        if let (Some(Invalidated::SpiritRestarted { prior_boot_nonce }), Some(observed)) =
            (&pin.invalidated, pending_observed)
        {
            let detected_at = SystemTime::now();
            let request = RepinRequest {
                peer: pin.peer.clone(),
                pinned_fingerprint: pin.fingerprint.clone(),
                prior_boot_nonce: *prior_boot_nonce,
                observed_boot_nonce: observed,
                detected_at,
                expires_at: detected_at + self.repin_ttl,
                expired: false,
            };
            let deadline = Instant::now() + self.repin_ttl;
            self.pending_repins.insert(
                key.clone(),
                PendingRepin {
                    request,
                    deadline,
                    verdict: None,
                    rotating: false,
                },
            );
        }
        self.entries.insert(
            key,
            Entry {
                pin: TofuPin {
                    pinned_at_ns: now_ns(),
                    ..pin
                },
                next: None,
                anchor,
                generation,
                promoted,
                promotion_pending: false,
            },
        );
        Ok(())
    }

    /// Story 21-3 — durably write the current pin set (boot reconciliation).
    pub fn flush(&self) -> Result<(), String> {
        let _guard = self.lock_window();
        self.persist(None)
    }

    /// Story 21-3 — every pin as its durable record, sorted by peer.
    pub fn records(&self) -> Vec<PinRecord> {
        let _guard = self.lock_window();
        self.records_with(None)
    }

    /// Story 21-3 — the records, or `None` while degraded, read together under
    /// `window_lock` so a concurrent failing narrowing write cannot split them.
    pub fn healthy_records(&self) -> Option<Vec<PinRecord>> {
        let _guard = self.lock_window();
        (!self.is_degraded()).then(|| self.records_with(None))
    }

    /// Story 24.2 — the pending requests, or `None` while a pin-file write is degraded or
    /// uncertain; health and rows are read together under `window_lock`.
    pub fn healthy_pending_repins(&self) -> Option<Vec<RepinRequest>> {
        let _guard = self.lock_window();
        (!self.is_degraded() && !self.write_uncertain()).then(|| self.pending_repins())
    }

    /// Story 21-3 / D-21-3-04 A — a narrowing transition could not be
    /// persisted; stays set until a later write succeeds.
    pub fn is_degraded(&self) -> bool {
        self.degraded.load(Ordering::Acquire)
    }

    /// Story 23-7 / D-R21 — `peer`'s pin, window, generation and committed
    /// promotion read from one entry.
    pub fn pin_view(&self, peer: &PeerId) -> Option<PinView> {
        self.entries.get(peer.as_str()).map(|entry| PinView {
            pin: entry.pin.clone(),
            next: entry.next.as_ref().map(|(next, _)| next.clone()),
            window_instance: entry.next.as_ref().map(|(_, instance)| *instance),
            generation: entry.generation,
            promoted: entry.promoted,
        })
    }

    fn record_of_entry(&self, entry: &Entry) -> PinRecord {
        let key = entry.pin.peer.as_str();
        // A request armed while a rotation window was open can never be approved
        // (`rotating`); it is not recorded, so a restart cannot re-arm it as approvable.
        let pending_observed = self
            .pending_repins
            .get(key)
            .filter(|pending| !pending.rotating)
            .map(|pending| pending.request.observed_boot_nonce);
        PinRecord {
            pin: entry.pin.clone(),
            anchor: entry.anchor.clone(),
            generation: entry.generation,
            pending_observed,
            promoted: entry.promoted || entry.promotion_pending,
        }
    }

    /// The pin set as records; `change` replaces (or adds) its peer's record.
    fn records_with(&self, change: Option<PinRecord>) -> Vec<PinRecord> {
        let mut records: Vec<PinRecord> = self
            .entries
            .iter()
            .filter(|entry| {
                change
                    .as_ref()
                    .is_none_or(|changed| changed.pin.peer.as_str() != entry.key())
            })
            .map(|entry| self.record_of_entry(entry.value()))
            .collect();
        records.extend(change);
        records.sort_by(|left, right| left.pin.peer.as_str().cmp(right.pin.peer.as_str()));
        records
    }

    /// `pin` as the durable record of its peer (existing anchor, generation, marker).
    fn record_of(&self, pin: TofuPin) -> PinRecord {
        let key = pin.peer.as_str().to_string();
        let (anchor, generation, promoted) = self.entries.get(&key).map_or_else(
            || ((pin.fingerprint.clone(), pin.boot_nonce), 0, false),
            |entry| {
                (
                    entry.anchor.clone(),
                    entry.generation,
                    entry.promoted || entry.promotion_pending,
                )
            },
        );
        let pending_observed = self
            .pending_repins
            .get(&key)
            .filter(|pending| !pending.rotating)
            .map(|pending| pending.request.observed_boot_nonce);
        PinRecord {
            pin,
            anchor,
            generation,
            pending_observed,
            promoted,
        }
    }

    /// A complete write carried every pending promotion: they are now committed.
    fn finalize_promotions(&self) {
        for mut entry in self.entries.iter_mut() {
            if entry.promotion_pending {
                entry.promotion_pending = false;
                entry.promoted = true;
            }
        }
    }

    /// Write the pin set (with `change` applied); a success clears `degraded`.
    /// Caller holds `window_lock`; never called with an `entries` guard held.
    fn persist(&self, change: Option<PinRecord>) -> Result<(), String> {
        let Some(port) = &self.persistence else {
            return Ok(());
        };
        if self.write_uncertain() {
            return Err("pin writes refused: manifest write outcome uncertain".into());
        }
        port.store_covering(
            &self.records_with(change),
            self.narrow_seq.load(Ordering::Acquire),
        )?;
        self.degraded.store(false, Ordering::Release);
        if self.marker_durable() {
            self.finalize_promotions();
        }
        Ok(())
    }

    /// Fence durably BEFORE a live narrowing. A failed pre-fence is the accepted
    /// residual: the transition still narrows in memory and the store degrades.
    fn pre_fence(&self) {
        let Some(port) = &self.persistence else {
            return;
        };
        match port.fence_before_narrowing() {
            Ok(seq) => {
                self.narrow_seq.fetch_max(seq, Ordering::AcqRel);
            }
            Err(detail) => {
                self.degraded.store(true, Ordering::Release);
                tracing::error!(%detail, "TOFU pin file not pre-fenced; pins degraded");
            }
        }
    }

    /// Narrowing transitions apply in memory; a refused write marks the store
    /// degraded (D-21-3-04 A) and FENCES the durable file, so a restart refuses
    /// to revive the older, wider snapshot the failed write left behind.
    fn persist_narrowed(&self) {
        if let Err(detail) = self.persist(None) {
            self.degraded.store(true, Ordering::Release);
            tracing::error!(%detail, "TOFU pin file not written; pins degraded");
            if let Some(Err(fence)) = self.persistence.as_ref().map(|port| port.fence()) {
                tracing::error!(%fence, "TOFU pin file not fenced; a restart may revive retired pins");
            }
        }
    }

    /// Persist the pin set with `pending` already removed. A refused write puts the
    /// request back pending with no verdict (nothing was decided) and reports
    /// `PersistFailed`; the in-memory and durable states then agree.
    fn commit_consumed(&self, peer: &PeerId, pending: PendingRepin) -> Result<(), RePinDecision> {
        self.persist(None).map_err(|detail| {
            self.pending_repins
                .insert(peer.as_str().to_string(), pending);
            RePinDecision::PersistFailed { detail }
        })
    }

    /// Story 19-7 / D-19-7-03 A — record the operator verdict on `peer`'s
    /// pending request; `boot_nonce` must echo its observed nonce. Changes no
    /// pin: [`TofuPinStore::await_repin_consent`] consumes the verdict, called
    /// with the returned `pinned_fingerprint` and `observed_boot_nonce`.
    pub fn record_repin_decision(
        &self,
        peer: &PeerId,
        boot_nonce: u64,
        verdict: RepinVerdict,
    ) -> Result<RepinRequest, RepinDecisionError> {
        let _guard = self.lock_window();
        if self.write_uncertain() {
            return Err(RepinDecisionError::NotPending {
                peer: peer.as_str().to_string(),
            });
        }
        let peer_name = || peer.as_str().to_string();
        let mut entry = self
            .pending_repins
            .get_mut(peer.as_str())
            .ok_or_else(|| RepinDecisionError::NotPending { peer: peer_name() })?;
        if Instant::now() >= entry.deadline {
            return Err(RepinDecisionError::Expired { peer: peer_name() });
        }
        if entry.request.observed_boot_nonce != boot_nonce {
            return Err(RepinDecisionError::NonceMismatch {
                peer: peer_name(),
                observed: entry.request.observed_boot_nonce,
                supplied: boot_nonce,
            });
        }
        entry.verdict = Some(verdict);
        Ok(entry.request.clone())
    }

    /// Story 19-7 / CR-2 — drop a recorded verdict whose audit row could not
    /// be written; the request stays pending. `true` if one was dropped.
    pub fn withdraw_repin_decision(&self, peer: &PeerId) -> bool {
        let _guard = self.lock_window();
        if self.write_uncertain() {
            return false;
        }
        self.pending_repins
            .get_mut(peer.as_str())
            .and_then(|mut entry| entry.verdict.take())
            .is_some()
    }

    /// Try one synchronous read-side effect without a concurrent pin
    /// transition. The closure may read pin views, but must not write pins or
    /// await I/O. Contention or poison refuses the effect without blocking.
    pub fn try_with_stable_pin_transitions<R>(&self, effect: impl FnOnce() -> R) -> Option<R> {
        let _guard = self.window_lock.try_lock().ok()?;
        Some(effect())
    }

    /// Serialize rotation-window and pin-lifecycle writes. If an earlier
    /// writer panicked, discard every transient `next` before recovering the
    /// guard: current pins remain fail-closed, while no widened trust survives.
    fn lock_window(&self) -> std::sync::MutexGuard<'_, ()> {
        match self.window_lock.lock() {
            Ok(guard) => guard,
            Err(poisoned) => {
                let guard = poisoned.into_inner();
                for mut entry in self.entries.iter_mut() {
                    entry.next = None;
                }
                guard
            }
        }
    }

    /// Return the other peer already holding `fingerprint` as either a current
    /// pin or an open rotation generation.
    fn colliding_peer(&self, peer: &PeerId, fingerprint: &PeerCertFingerprint) -> Option<String> {
        self.entries.iter().find_map(|entry| {
            (entry.key() != peer.as_str()
                && (&entry.pin.fingerprint == fingerprint
                    || entry
                        .next
                        .as_ref()
                        .is_some_and(|(next, _)| next == fingerprint)))
            .then(|| entry.key().clone())
        })
    }

    /// Story 8.6 — synchronous pin lookup for the rustls verifier callback.
    ///
    /// rustls `ServerCertVerifier`/`ClientCertVerifier` callbacks are **sync**,
    /// but [`TofuPinStore::verify_pinned`] is `async`. Rather than change that
    /// frozen async signature (epic AC-A6), this additive inherent helper does
    /// the pin comparison synchronously against the in-memory map
    /// (`verify_pinned`'s in-memory body is itself non-blocking; the `async` is
    /// only the trait indirection — see Dev Notes "async verify_pinned inside a
    /// sync rustls callback", bridge option (a)).
    ///
    /// Returns the [`PeerId`] whose **active** pin equals `observed`, or `None`
    /// (unpinned / invalidated). This is the TOFU trust oracle the
    /// `TofuPinningVerifier` consults after WebPKI succeeds.
    pub fn find_active_pin_by_fingerprint(&self, observed: &PeerCertFingerprint) -> Option<PeerId> {
        if let Some(peer) = self.entries.iter().find_map(|entry| {
            (entry.pin.invalidated.is_none() && &entry.pin.fingerprint == observed)
                .then(|| entry.pin.peer.clone())
        }) {
            return Some(peer);
        }
        // §A6 mid-story Edge-1: a window is an ACTIVE identity only while the
        // peer's CURRENT pin is active — an invalidated pin (Spirit restart)
        // must not keep the replacement trusted at the listen side.
        self.entries.iter().find_map(|entry| {
            let in_window = entry
                .next
                .as_ref()
                .is_some_and(|(next, _)| next == observed);
            (in_window && entry.pin.invalidated.is_none()).then(|| entry.pin.peer.clone())
        })
    }

    /// Story 14-2 / AC2.1 — open the one-generation overlap window for
    /// `peer` (§7.2.1.a: agents accept either cert on inbound handshakes
    /// during `[t_provision, t_revoke + T_grace]`; the close is an explicit
    /// state transition, never a clock — AC2.1.c). The store additionally
    /// accepts `next` as this peer's active identity until the window
    /// closes.
    ///
    /// ⚠ **THE UNIQUENESS GUARD IS THE SECURITY CONTROL, NOT A RIDER
    /// (AC2.2.a).** Without it this method OPENS a cross-peer
    /// impersonation vector: `find_active_pin_by_fingerprint` is
    /// first-match-wins over a per-process randomized `DashMap` iteration,
    /// so a `next` colliding with another peer's held fingerprint would
    /// resolve non-deterministically to EITHER peer at sites 2/3 — the
    /// attacker's key-holder dials in, site 2 accepts, site 3 may resolve
    /// the victim, and the binding check passes. Refused here, at open,
    /// with a dedicated variant the catalog can enumerate.
    pub fn open_rotation_window(
        &self,
        peer: &PeerId,
        next: &PeerCertFingerprint,
    ) -> Result<(), EPinMismatch> {
        let _guard = self.lock_window();
        if self.write_uncertain() {
            return Err(self.uncertain_refusal(peer));
        }
        let (pin, existing) = self
            .entries
            .get(peer.as_str())
            .map(|entry| {
                (
                    entry.pin.clone(),
                    entry.next.as_ref().map(|(next, _)| next.clone()),
                )
            })
            .ok_or_else(|| EPinMismatch::NotPinned(peer.as_str().to_string()))?;
        if pin.invalidated.is_some() {
            return Err(EPinMismatch::Invalidated {
                peer: peer.as_str().to_string(),
                reason: "cannot open a rotation window on an invalidated pin".into(),
            });
        }
        if &pin.fingerprint == next {
            return Err(EPinMismatch::FingerprintCollision {
                peer: peer.as_str().to_string(),
                colliding_peer: peer.as_str().to_string(),
                fingerprint: next.wire(),
            });
        }
        if let Some(existing) = existing {
            if &existing == next {
                return Ok(());
            }
            return Err(EPinMismatch::Invalidated {
                peer: peer.as_str().to_string(),
                reason: format!(
                    "rotation window already open for {}; close it before opening {}",
                    existing.wire(),
                    next.wire()
                ),
            });
        }
        if let Some(colliding_peer) = self.colliding_peer(peer, next) {
            return Err(EPinMismatch::FingerprintCollision {
                peer: peer.as_str().to_string(),
                colliding_peer,
                fingerprint: next.wire(),
            });
        }
        let instance = self.window_seq.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some(mut entry) = self.entries.get_mut(peer.as_str()) {
            entry.next = Some((next.clone(), instance));
        }
        Ok(())
    }

    /// Promote-and-retire the open window when it matches `expected` (any, if
    /// `None`) and `instance` (any, if `None`). Checked and applied under one
    /// `window_lock` acquisition; the durable fence precedes the in-memory
    /// narrowing.
    fn close_window(
        &self,
        peer: &PeerId,
        expected: Option<&PeerCertFingerprint>,
        instance: Option<u64>,
    ) -> Option<PeerCertFingerprint> {
        let _guard = self.lock_window();
        if self.write_uncertain() {
            return None;
        }
        let (next, open_instance) = self.entries.get(peer.as_str())?.next.clone()?;
        if expected.is_some_and(|expected| expected != &next)
            || instance.is_some_and(|instance| instance != open_instance)
        {
            return None;
        }
        self.pre_fence();
        let retired = {
            let mut entry = self.entries.get_mut(peer.as_str())?;
            let retired = std::mem::replace(&mut entry.pin.fingerprint, next);
            entry.pin.pinned_at_ns = now_ns();
            entry.next = None;
            entry.generation += 1;
            entry.promoted = false;
            entry.promotion_pending = true;
            retired
        };
        self.persist_narrowed();
        Some(retired)
    }

    /// Story 14-2 / AC2.1.a — close the window PROMOTE-and-retire, never
    /// discard: the store must end up holding NEW, not OLD. Returns the RETIRED
    /// OLD fingerprint, or `None` if no window was open. A close that merely
    /// dropped `next` would leave the mesh pinned to a cert nobody serves.
    /// Serialized against open/re-pin by `window_lock` (§A6 Blind-3).
    pub fn close_rotation_window(&self, peer: &PeerId) -> Option<PeerCertFingerprint> {
        self.close_window(peer, None, None)
    }

    /// Story 14-2a / AC5.1 — ABORT the window: DISCARD `next` without
    /// promoting, leaving the pin exactly as it was. Returns the discarded
    /// generation so the caller can audit what it refused.
    ///
    /// This is a DIFFERENT transition from [`Self::close_rotation_window`],
    /// not a variant of it: close is promote-and-retire (14-2 AC2.1.a, which
    /// this does not reopen), abort is discard-and-keep. It is the ONLY
    /// reversible half of a rotation: after promotion there is no revert — a
    /// "rollback" is a NEW rotation back to the old fingerprint, subject to
    /// the same window, grace and uniqueness guard.
    ///
    /// ⚠ Callers restoring a torn reload MUST move plane A
    /// (`A2ARouterCore.peers[p].cert_fingerprint`) back to the serving pin
    /// BEFORE calling this: aborting first leaves plane A holding a
    /// fingerprint plane B no longer accepts.
    pub fn abort_rotation_window(&self, peer: &PeerId) -> Option<PeerCertFingerprint> {
        let _guard = self.lock_window();
        if self.write_uncertain() {
            return None;
        }
        self.entries
            .get_mut(peer.as_str())
            .and_then(|mut entry| entry.next.take())
            .map(|(next, _)| next)
    }

    /// Story 14-2a — promote-and-retire ONLY IF the open window is still the
    /// generation the caller opened. `None` when no window is open or the open
    /// one is a DIFFERENT generation; nothing is promoted then.
    ///
    /// ⚠ **A grace closer that closes by peer alone promotes the wrong
    /// generation.** A window can be cancelled underneath its own timer —
    /// `invalidate_if_boot_nonce_differs` and `lock_window` poison recovery
    /// both clear it — and a later reissue can then open a NEW window before
    /// the old timer fires. The comparison and the promotion happen under one
    /// `window_lock` acquisition, so nothing can interleave between them.
    pub fn close_rotation_window_if(
        &self,
        peer: &PeerId,
        expected: &PeerCertFingerprint,
    ) -> Option<PeerCertFingerprint> {
        self.close_window(peer, Some(expected), None)
    }

    /// Story 23-7 — as [`Self::close_rotation_window_if`], additionally requiring
    /// the window instance reported by [`Self::pin_view`]: a stale closer for a
    /// superseded instance of the same fingerprint cannot promote.
    pub fn close_rotation_window_if_instance(
        &self,
        peer: &PeerId,
        expected: &PeerCertFingerprint,
        instance: u64,
    ) -> Option<PeerCertFingerprint> {
        self.close_window(peer, Some(expected), Some(instance))
    }

    /// Story 14-2 / AC2.1 — the window oracle: this peer's open `next`,
    /// if a rotation window is currently open.
    pub fn rotation_next(&self, peer: &PeerId) -> Option<PeerCertFingerprint> {
        self.entries
            .get(peer.as_str())
            .and_then(|entry| entry.next.as_ref().map(|(next, _)| next.clone()))
    }

    /// One-entry verification shared by the sync mirror and the async trait body.
    fn verify_entry(
        &self,
        peer: &PeerId,
        observed: &PeerCertFingerprint,
    ) -> Result<(), EPinMismatch> {
        let entry = self
            .entries
            .get(peer.as_str())
            .ok_or_else(|| EPinMismatch::NotPinned(peer.as_str().to_string()))?;
        if let Some(invalidated) = &entry.pin.invalidated {
            let reason = match invalidated {
                Invalidated::SpiritRestarted { prior_boot_nonce } => {
                    format!("Spirit restarted (prior boot_nonce={prior_boot_nonce})")
                }
                Invalidated::Manual => "manually invalidated".to_string(),
            };
            return Err(EPinMismatch::Invalidated {
                peer: peer.as_str().to_string(),
                reason,
            });
        }
        // Story 14-2 / AC2.2: during an open rotation window the peer's `next`
        // is equally pinned — one-generation overlap, §7.2.1.a.
        if &entry.pin.fingerprint == observed
            || entry
                .next
                .as_ref()
                .is_some_and(|(next, _)| next == observed)
        {
            Ok(())
        } else {
            Err(EPinMismatch::Mismatch {
                peer: peer.as_str().to_string(),
                pinned: entry.pin.fingerprint.wire(),
                observed: observed.wire(),
            })
        }
    }

    /// Story 8.6 — synchronous mirror of [`TofuPinStore::verify_pinned`] for the
    /// sync rustls verifier callback (same semantics: `NotPinned` / `Invalidated`
    /// / `Mismatch`). Additive; does NOT change the async trait surface.
    pub fn verify_pinned_sync(
        &self,
        peer: &PeerId,
        observed: &PeerCertFingerprint,
    ) -> Result<(), EPinMismatch> {
        self.verify_entry(peer, observed)
    }

    /// Read the current pin (if any) synchronously — sync mirror of
    /// [`TofuPinStore::get_pin`] for the verifier callback / teardown asserts.
    pub fn get_pin_sync(&self, peer: &PeerId) -> Option<TofuPin> {
        self.entries.get(peer.as_str()).map(|r| r.pin.clone())
    }
}

#[async_trait]
impl TofuPinStore for InMemoryTofuPinStore {
    async fn pin_first_contact(
        &self,
        peer: &PeerId,
        observed: &PeerCertFingerprint,
        declared: &PeerCertFingerprint,
        boot_nonce: u64,
    ) -> Result<TofuPin, EPinMismatch> {
        if observed != declared {
            return Err(EPinMismatch::Mismatch {
                peer: peer.as_str().to_string(),
                pinned: declared.wire(),
                observed: observed.wire(),
            });
        }
        let _guard = self.lock_window();
        if self.write_uncertain() {
            return Err(self.uncertain_refusal(peer));
        }
        if self.entries.contains_key(peer.as_str()) {
            return Err(EPinMismatch::Invalidated {
                peer: peer.as_str().to_string(),
                reason: "pin already exists — use re-pin consent path".into(),
            });
        }
        if let Some(colliding_peer) = self.colliding_peer(peer, observed) {
            return Err(EPinMismatch::FingerprintCollision {
                peer: peer.as_str().to_string(),
                colliding_peer,
                fingerprint: observed.wire(),
            });
        }
        let pin = TofuPin {
            peer: peer.clone(),
            fingerprint: observed.clone(),
            boot_nonce,
            pinned_at_ns: now_ns(),
            invalidated: None,
            repin_approval_id: None,
        };
        let key = peer.as_str().to_string();
        let anchor = (observed.clone(), boot_nonce);
        // Widening: persist FIRST; a refused write leaves nothing pinned (D-21-3-04 A).
        self.persist(Some(PinRecord {
            pin: pin.clone(),
            anchor: anchor.clone(),
            generation: 0,
            pending_observed: None,
            promoted: false,
        }))
        .map_err(|detail| EPinMismatch::Invalidated {
            peer: key.clone(),
            reason: format!("pin not persisted, nothing pinned: {detail}"),
        })?;
        self.entries.insert(
            key,
            Entry {
                pin: pin.clone(),
                next: None,
                anchor,
                generation: 0,
                promoted: false,
                promotion_pending: false,
            },
        );
        Ok(pin)
    }

    async fn verify_pinned(
        &self,
        peer: &PeerId,
        observed: &PeerCertFingerprint,
    ) -> Result<(), EPinMismatch> {
        // Sites 5/6 (`router.rs`) call this and pass because of AC2.0's
        // provisioning ordering — they need no edit for the window.
        self.verify_entry(peer, observed)
    }

    async fn invalidate_for_restart(
        &self,
        peer: &PeerId,
        prior_boot_nonce: u64,
    ) -> Result<(), A2AError> {
        let _guard = self.lock_window();
        if self.write_uncertain() {
            return Err(A2AError::PinMismatch(self.uncertain_refusal(peer)));
        }
        if !self.entries.contains_key(peer.as_str()) {
            return Err(A2AError::PinInvalidated {
                peer: peer.as_str().to_string(),
                awaiting_repin: false,
            });
        }
        self.pre_fence();
        if let Some(mut entry) = self.entries.get_mut(peer.as_str()) {
            entry.next = None;
            entry.pin.invalidated = Some(Invalidated::SpiritRestarted { prior_boot_nonce });
        }
        self.persist_narrowed();
        Ok(())
    }

    /// Story 19-7 / D-19-7-05 A — consumes the verdict recorded by
    /// [`InMemoryTofuPinStore::record_repin_decision`]. No verdict, an
    /// expired or superseded request, or `new_boot_nonce` other than the
    /// pending observed nonce ⇒ `TimedOut` with nothing changed. A reject
    /// consumes the request and leaves the pin invalidated. An approval is
    /// consumed but refused (`RejectedByStore`, pin untouched) when the pin
    /// is absent, no longer `Invalidated::SpiritRestarted`, holds a
    /// fingerprint other than the request's `pinned_fingerprint`, or a
    /// rotation window was open at detection — a consent never resurrects a
    /// removed or manually invalidated pin. A fingerprint-changing approval
    /// clears the committed-promotion marker.
    async fn await_repin_consent(
        &self,
        peer: &PeerId,
        new_observed: &PeerCertFingerprint,
        new_boot_nonce: u64,
    ) -> RePinDecision {
        let _guard = self.lock_window();
        if self.write_uncertain() {
            return RePinDecision::PersistFailed {
                detail: "pin writes refused: manifest write outcome uncertain".into(),
            };
        }
        let Some((_, mut pending)) = self.pending_repins.remove_if(peer.as_str(), |_, pending| {
            Instant::now() < pending.deadline
                && pending.request.observed_boot_nonce == new_boot_nonce
                && pending.verdict.is_some()
        }) else {
            return RePinDecision::TimedOut;
        };
        match pending.verdict.take() {
            None => RePinDecision::TimedOut,
            Some(RepinVerdict::Reject { reason }) => {
                // The removal is committed BEFORE the verdict is reported: a reboot must
                // not re-arm a request the operator was told is consumed.
                if let Err(failed) = self.commit_consumed(peer, pending) {
                    return failed;
                }
                RePinDecision::RejectedByOperator { reason }
            }
            Some(RepinVerdict::Approve { approval_id }) => {
                let awaits_consent = self.entries.get(peer.as_str()).is_some_and(|entry| {
                    entry.pin.fingerprint == pending.request.pinned_fingerprint
                        && matches!(
                            entry.pin.invalidated,
                            Some(Invalidated::SpiritRestarted { .. })
                        )
                });
                if pending.rotating || !awaits_consent {
                    if let Err(failed) = self.commit_consumed(peer, pending) {
                        return failed;
                    }
                    return RePinDecision::RejectedByStore {
                        error: EPinMismatch::Invalidated {
                            peer: peer.as_str().to_string(),
                            reason: "re-pin refused: pin changed or rotating at detection".into(),
                        },
                    };
                }
                if let Some(colliding_peer) = self.colliding_peer(peer, new_observed) {
                    if let Err(failed) = self.commit_consumed(peer, pending) {
                        return failed;
                    }
                    return RePinDecision::RejectedByStore {
                        error: EPinMismatch::FingerprintCollision {
                            peer: peer.as_str().to_string(),
                            colliding_peer,
                            fingerprint: new_observed.wire(),
                        },
                    };
                }
                let new_pin = TofuPin {
                    peer: peer.clone(),
                    fingerprint: new_observed.clone(),
                    boot_nonce: new_boot_nonce,
                    pinned_at_ns: now_ns(),
                    invalidated: None,
                    repin_approval_id: Some(approval_id),
                };
                let changed = &pending.request.pinned_fingerprint != new_observed;
                let mut record = self.record_of(new_pin.clone());
                record.generation += u64::from(changed);
                record.promoted &= !changed;
                // Widening: persist FIRST. A refused write applies nothing and the
                // request stays pending, verdict dropped (D-21-3-04 A).
                if let Err(detail) = self.persist(Some(record.clone())) {
                    self.pending_repins
                        .insert(peer.as_str().to_string(), pending);
                    return RePinDecision::PersistFailed { detail };
                }
                if let Some(mut entry) = self.entries.get_mut(peer.as_str()) {
                    entry.pin = new_pin;
                    entry.next = None;
                    entry.anchor = record.anchor;
                    entry.generation = record.generation;
                    if changed {
                        entry.promoted = false;
                        entry.promotion_pending = false;
                    }
                }
                RePinDecision::AcceptedByOperator { approval_id }
            }
        }
    }

    async fn get_pin(&self, peer: &PeerId) -> Option<TofuPin> {
        self.entries.get(peer.as_str()).map(|r| r.pin.clone())
    }

    /// Story 8.9 / AC6.3 (G5b) — the boot-nonce read and the invalidation happen
    /// inside ONE `window_lock` acquisition, so a concurrent intake racing the
    /// same peer cannot interleave between the check and the act. Story 19-7:
    /// the pending re-pin request is recorded, and the sink invoked, under the
    /// same acquisition; whether a rotation window was open is read before the
    /// window is cleared. Story 23-7: the durable fence precedes the narrowing.
    async fn invalidate_if_boot_nonce_differs(
        &self,
        peer: &PeerId,
        observed_boot_nonce: u64,
    ) -> Result<Option<u64>, A2AError> {
        let _guard = self.lock_window();
        if self.write_uncertain() {
            return Err(A2AError::PinMismatch(self.uncertain_refusal(peer)));
        }
        let Some((boot_nonce, invalidated, pinned_fingerprint)) =
            self.entries.get(peer.as_str()).map(|entry| {
                (
                    entry.pin.boot_nonce,
                    entry.pin.invalidated.clone(),
                    entry.pin.fingerprint.clone(),
                )
            })
        else {
            return Ok(None);
        };
        if boot_nonce == observed_boot_nonce {
            return Ok(None);
        }
        let prior = match invalidated {
            Some(Invalidated::SpiritRestarted { prior_boot_nonce }) => prior_boot_nonce,
            Some(Invalidated::Manual) => return Ok(None),
            None => boot_nonce,
        };
        let newly = invalidated.is_none();
        let now = Instant::now();
        let pending_state = self.pending_repins.get(peer.as_str()).map(|pending| {
            (
                pending.request.observed_boot_nonce,
                pending.deadline,
                pending.rotating,
            )
        });
        let fresh = pending_state.is_none_or(|(observed, deadline, _)| {
            observed != observed_boot_nonce || now >= deadline
        });
        if newly || fresh {
            self.pre_fence();
        }
        let window_open = self
            .entries
            .get_mut(peer.as_str())
            .map(|mut entry| {
                if newly {
                    entry.pin.invalidated = Some(Invalidated::SpiritRestarted {
                        prior_boot_nonce: prior,
                    });
                }
                entry.next.take().is_some()
            })
            .unwrap_or(false);
        let rotating = window_open || pending_state.is_some_and(|(_, _, rotating)| rotating);
        let detected = fresh.then(|| {
            let detected_at = SystemTime::now();
            let request = RepinRequest {
                peer: peer.clone(),
                pinned_fingerprint,
                prior_boot_nonce: prior,
                observed_boot_nonce,
                detected_at,
                expires_at: detected_at + self.repin_ttl,
                expired: false,
            };
            let pending = PendingRepin {
                request: request.clone(),
                deadline: now + self.repin_ttl,
                verdict: None,
                rotating,
            };
            self.pending_repins
                .insert(peer.as_str().to_string(), pending);
            request
        });
        if newly || detected.is_some() {
            self.persist_narrowed();
        }
        if let (Some(request), Some(sink)) = (detected, self.repin_sink.get()) {
            sink(&request);
        }
        Ok(Some(prior))
    }
}

/// Monotonic counter for diagnostic timestamps (NOT a TTL).
/// Uses a simple atomic increment — wall-time is not needed for the
/// pin staleness diagnostic timeline, and monotonicity (never going
/// backwards) is more important than correlation with real clocks.
fn now_ns() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    COUNTER.fetch_add(1, Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fp(s: &str) -> PeerCertFingerprint {
        PeerCertFingerprint::from_cert_der(s.as_bytes())
    }

    fn manifest(version: u64, schema: u64, hash: u8, plan: &[u8]) -> DurableManifest {
        DurableManifest {
            floor: ManifestFloor {
                version,
                canonical_hash: [hash; 32],
                schema,
            },
            apply_plan: plan.to_vec(),
        }
    }

    #[tokio::test]
    async fn first_contact_mismatch_fires() {
        let store = InMemoryTofuPinStore::new();
        let peer = PeerId::new("p");
        let observed = fp("cert-A");
        let declared = fp("cert-B");
        let err = store
            .pin_first_contact(&peer, &observed, &declared, 1)
            .await
            .expect_err("must mismatch");
        assert!(matches!(err, EPinMismatch::Mismatch { .. }));
    }

    #[tokio::test]
    async fn verify_pinned_mismatch_fires() {
        let store = InMemoryTofuPinStore::new();
        let peer = PeerId::new("p");
        let observed = fp("cert-A");
        store
            .pin_first_contact(&peer, &observed, &observed, 1)
            .await
            .expect("pin");
        let other = fp("cert-B");
        let err = store
            .verify_pinned(&peer, &other)
            .await
            .expect_err("must mismatch");
        assert!(matches!(err, EPinMismatch::Mismatch { .. }));
    }

    #[tokio::test]
    async fn verify_pinned_returns_not_pinned_when_absent() {
        let store = InMemoryTofuPinStore::new();
        let peer = PeerId::new("p");
        let observed = fp("cert-A");
        let err = store
            .verify_pinned(&peer, &observed)
            .await
            .expect_err("must be not pinned");
        assert!(matches!(err, EPinMismatch::NotPinned(_)));
    }

    #[tokio::test]
    async fn invalidate_for_restart_marks_pin() {
        let store = InMemoryTofuPinStore::new();
        let peer = PeerId::new("p");
        let observed = fp("cert-A");
        store
            .pin_first_contact(&peer, &observed, &observed, 1)
            .await
            .expect("pin");
        store
            .invalidate_for_restart(&peer, 1)
            .await
            .expect("invalidate");
        let err = store
            .verify_pinned(&peer, &observed)
            .await
            .expect_err("must be invalidated post-invalidate");
        assert!(matches!(err, EPinMismatch::Invalidated { .. }));
    }

    /// Story 8.9 / AC6.3 (G5b) — concurrent intakes racing the same peer MUST
    /// NOT interleave between the boot-nonce read and the invalidation.
    /// 50× stress: the pin is invalidated exactly once; no task panics;
    /// all tasks that observed a mismatch can report the prior nonce.
    #[tokio::test(flavor = "multi_thread", worker_threads = 8)]
    async fn invalidate_if_boot_nonce_differs_is_atomic_under_race() {
        let store = Arc::new(InMemoryTofuPinStore::new());
        let peer = PeerId::new("p");
        let observed = fp("cert-A");
        store
            .pin_first_contact(&peer, &observed, &observed, 1)
            .await
            .expect("pin");

        let mut handles = vec![];
        for _ in 0..50 {
            let s = store.clone();
            let p = peer.clone();
            handles.push(tokio::spawn(async move {
                s.invalidate_if_boot_nonce_differs(&p, 2).await
            }));
        }
        let mut results: Vec<Result<Option<u64>, A2AError>> = vec![];
        for h in handles {
            results.push(h.await.expect("join"));
        }

        let ok_results: Vec<Option<u64>> = results.into_iter().map(|r| r.expect("ok")).collect();
        // Every task that saw the mismatch must be able to report the prior nonce.
        assert!(
            ok_results.iter().all(|r| r.is_some()),
            "all 50 tasks observed a mismatch and must report the prior nonce"
        );

        // The pin is invalidated exactly once (no TOCTOU race).
        let pin = store.get_pin(&peer).await.expect("pin exists");
        assert!(
            pin.invalidated.is_some(),
            "pin must be invalidated after the race"
        );
        assert_eq!(
            pin.boot_nonce, 1,
            "boot_nonce must be unchanged (the original value)"
        );
        if let Some(Invalidated::SpiritRestarted { prior_boot_nonce }) = pin.invalidated {
            assert_eq!(prior_boot_nonce, 1, "prior_boot_nonce must match original");
        } else {
            panic!("invalidation must be SpiritRestarted");
        }
    }

    /// §A6 close pass (F6) — the fail-closed half, restated for the single
    /// entry: the pin and its window are one entry, so "window open, pin gone"
    /// is unrepresentable. Removing the entry (reachable only here, through the
    /// module-private map) takes the window with it, and no close can promote.
    #[tokio::test]
    async fn a_vanished_entry_takes_its_window_with_it() {
        let store = InMemoryTofuPinStore::new();
        let peer = PeerId::new("p");
        let old = fp("cert-A");
        let next = fp("cert-B");
        store
            .pin_first_contact(&peer, &old, &old, 1)
            .await
            .expect("pin");
        store
            .open_rotation_window(&peer, &next)
            .expect("window opens");
        store.entries.remove(peer.as_str());

        assert!(store.close_rotation_window_if(&peer, &next).is_none());
        assert!(store.close_rotation_window(&peer).is_none());
        assert_eq!(store.rotation_next(&peer), None);
        assert!(store.pin_view(&peer).is_none());
        assert!(
            store.verify_pinned(&peer, &next).await.is_err(),
            "the incoming generation is not accepted by a store that never promoted it"
        );
    }

    #[tokio::test]
    async fn the_pin_view_is_one_entry_and_a_portless_promotion_is_never_committed() {
        let store = InMemoryTofuPinStore::new();
        let peer = PeerId::new("p");
        let (old, next) = (fp("cert-A"), fp("cert-B"));
        store.pin_first_contact(&peer, &old, &old, 1).await.unwrap();
        let view = store.pin_view(&peer).unwrap();
        assert!(!view.promoted && view.next.is_none() && view.window_instance.is_none());
        store.open_rotation_window(&peer, &next).unwrap();
        let open = store.pin_view(&peer).unwrap();
        assert_eq!(open.next.as_ref(), Some(&next));
        let instance = open.window_instance.unwrap();
        assert!(
            store
                .close_rotation_window_if_instance(&peer, &next, instance + 1)
                .is_none(),
            "a stale instance cannot promote"
        );
        assert_eq!(
            store.close_rotation_window_if_instance(&peer, &next, instance),
            Some(old)
        );
        let closed = store.pin_view(&peer).unwrap();
        assert!(
            !closed.promoted && closed.next.is_none(),
            "no durable port: the promotion is never claimed committed"
        );
        assert!(!store.has_committed_promotion(&peer));
        assert_eq!((closed.generation, closed.pin.fingerprint), (1, next));
    }

    #[test]
    fn the_substrate_comparator_is_version_and_schema_independent() {
        let floor = manifest(5, 2, 1, b"p");
        let step = |candidate: &DurableManifest| candidate.step_from(Some(&floor));
        assert_eq!(
            manifest(1, 1, 1, b"").step_from(None),
            Ok(ManifestStep::Install)
        );
        assert_eq!(step(&manifest(6, 2, 9, b"q")), Ok(ManifestStep::Advance));
        assert_eq!(step(&manifest(6, 3, 9, b"q")), Ok(ManifestStep::Advance));
        assert_eq!(step(&floor.clone()), Ok(ManifestStep::Same));
        let conflict = Err(ManifestBlock::FloorConflict);
        assert_eq!(step(&manifest(4, 2, 1, b"p")), conflict, "version below");
        assert_eq!(step(&manifest(9, 1, 1, b"p")), conflict, "schema downgrade");
        assert_eq!(
            step(&manifest(5, 2, 2, b"p")),
            conflict,
            "equal-version fork: hash"
        );
        assert_eq!(
            step(&manifest(5, 2, 1, b"x")),
            conflict,
            "equal-version fork: plan"
        );
        assert_eq!(
            step(&manifest(5, 3, 1, b"p")),
            conflict,
            "equal version, other schema"
        );
        assert!(manifest(0, 1, 1, b"").validate().is_err());
        assert!(manifest(1, 0, 1, b"").validate().is_err());
        assert!(manifest(1, 1, 1, &vec![0; MAX_APPLY_PLAN_BYTES + 1])
            .validate()
            .is_err());
    }

    #[test]
    fn a_store_without_a_port_refuses_manifest_writes() {
        let store = InMemoryTofuPinStore::new();
        assert_eq!(
            store.commit_manifest(&manifest(1, 1, 1, b"")),
            Err(ManifestWriteError::Blocked(ManifestBlock::NoDurablePort))
        );
        assert_eq!(store.durable_manifest(), None);
    }
}
