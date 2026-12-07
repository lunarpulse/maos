#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, TryLockError};
use std::time::{Duration, Instant};

use maos_domain::invariants::i3::FrameOrigin;
use maos_iac::adapter::transparency_log::{
    ApplyAuditError, ApplyAuditRecord, ApplyAuditWrite, ApplyCompletion, ApplyOccurrenceKey,
    ApplyTuple, TelemetryWriteError, MAX_APPLY_EVENTS_PER_TUPLE, PEER_IDENTITY_REFUSALS_INTENT,
};
use maos_iac::adapter::{FrameKind, TransparencyLogAdapter};

use crate::error::CohortError;

/// A required, fail-closed append target for cohort manifest lifecycle events.
///
/// Implementations must durably append before returning `Ok(())`; callers never publish a reissue
/// or return a rejection after an append failure. One deliberate exception: the Transparency Log
/// sink bounds `ReissueRejected` rows with two single-slot lanes (60 s refill); a row refused by a
/// shut lane returns `Ok(())` without being written and is counted, then reported on the next row
/// that lane admits (`suppressed_since_last_row`).
pub trait CohortAuditSink: Send + Sync {
    fn append(&self, event: &CohortAuditEvent) -> Result<(), CohortError>;
}

/// Story 14-2a / AC4.6(b) — the ONE stable, greppable intent every certificate
/// rotation row carries.
///
/// `FrameKind::TelemetryEvent` (kind 4) is SHARED with cohort lifecycle and
/// digest summaries, so the kind alone cannot tell an auditor that live TLS
/// trust moved. The intent string is therefore load-bearing, not decoration: it
/// is what makes `maosctl audit query --intent-contains a2a:cert-rotation`
/// return exactly the rotation timeline and nothing else, and what lets a SIEM
/// alert on trust-set changes without parsing payloads. Changing it is a
/// breaking change to an operator surface.
pub const CERT_ROTATION_INTENT: &str = "a2a:cert-rotation";

/// Story 14-2a — the 8-hex correlation prefix of a `sha256:<hex64>` wire
/// fingerprint, which is what an auditor can actually read back off disk.
///
/// ⚠ **MEASURED, AND IT SURPRISED THIS STORY:** the I2 redaction filter
/// (`crates/maos-iac/src/adapter/redaction.rs:169-181`) rewrites ANY hex run of
/// ≥ 32 characters as `<REDACTED:type=capability_token,len=64,hash=XXXX>`, so a
/// full certificate fingerprint NEVER lands in `payload_redacted` — measured
/// live against a real daemon's Transparency Log. That is a deliberate
/// secret-hygiene control and this story does not weaken it (it lives in
/// `maos-iac`, and a certificate fingerprint is public data, but relaxing a
/// redaction rule is a security change that is not this story's to make).
///
/// The consequence, stated rather than papered over: the durable rotation row
/// carries the peer, the manifest version, a per-value redaction `hash=` stamp
/// (so two different generations remain DISTINGUISHABLE on disk) and this
/// 8-character prefix — which is `PeerCertFingerprint::short()`'s own form,
/// short enough to survive the filter and long enough to correlate a row with
/// the certificate an operator minted. The FULL values are readable on the
/// operator rotation-window surface while the window is open.
///
/// ⚠ `chars().take(8)`, not `&hex[..8]`: `PeerCertFingerprint` is directly
/// deserializable with NO validator and `TcpA2AConfig::build_pin_store` stores
/// operator pins WITHOUT `parse`, so a pin such as `hex = "€€€"` loads cleanly
/// and would reach this formatter. A byte slice would then panic mid-code-point
/// — while `apply_reissue` holds the manifest mutex, poisoning cohort state for
/// the process lifetime. This mirrors `PeerCertFingerprint::short`, which is
/// character-based for the same reason.
fn fingerprint_short(wire: &str) -> String {
    let hex = wire.split_once(':').map(|(_, hex)| hex).unwrap_or(wire);
    hex.chars().take(8).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CohortAuditEvent {
    AuthorityReissueIssued {
        cohort_id: String,
        version: u64,
        canonical_hash: [u8; 32],
    },
    MemberReissueAccepted {
        cohort_id: String,
        version: u64,
        canonical_hash: [u8; 32],
    },
    ReissueRejected {
        cohort_id: String,
        seen_version: u64,
        rejected_version: u64,
        reason: String,
    },
    /// Story 12.4a — a consent-gated `cohort:digest-read` request was ADMITTED
    /// by this host's accept-gate (the single consent decision). Journaled to
    /// the I2 TL so the cross-member read is auditable (AC2).
    DigestReadRequested {
        requester: String,
        request_id: String,
        scope: String,
    },
    /// Story 12.4a — a correlated digest-read reply was received + recorded
    /// (idempotent per `request_id`). Journaled once per distinct reply (AC2).
    DigestReplyReceived { member: String, request_id: String },
    /// Story 14-2a / AC4.3 — a one-generation overlap window OPENED for a
    /// cohort member whose signed fingerprint moved. `retiring` is the
    /// generation still serving; `next` is the incoming one the manifest now
    /// declares. Both are wire-form (`sha256:<hex64>`), never raw material.
    CertRotationWindowOpened {
        peer: String,
        retiring: String,
        next: String,
        version: u64,
    },
    /// Story 14-2a / AC4.3 — the window's TERMINAL row: `T_grace` elapsed and
    /// `next` was promoted, retiring `retired`. Every opened window ends in
    /// exactly one terminal row (this variant on promotion, `CertRotationRefused`
    /// when there was nothing to promote), because a row that says a rotation
    /// started and never says how it ended is what this event pair prevents.
    CertRotationWindowClosed {
        peer: String,
        retired: String,
        promoted: String,
        version: u64,
    },
    /// Story 14-2a / AC4.3 — a rotation this node REFUSED, with the reason an
    /// operator will act on: a `FingerprintCollision` (including the refused
    /// cross-peer swap), an `Invalidated` pin, a member the live transport peer
    /// set never declared, or a grace that elapsed with no window left to
    /// promote. Per-peer: the rest of the reload proceeds.
    CertRotationRefused {
        peer: String,
        reason: String,
        version: u64,
    },
    /// Story 14-2a — plane A's declaration moved for a peer that holds NO pin
    /// yet, so there was no generation to overlap and no window to close. First
    /// contact will pin the manifest-declared value.
    CertRotationDeclarationMoved {
        peer: String,
        previous: String,
        declared: String,
        version: u64,
    },
    /// Story 14-2c — the signed manifest moved this host's own declaration
    /// away from the TLS leaf the running transport still serves.
    LocalLeafDeclarationMoved {
        host: String,
        serving: String,
        declared: String,
        version: u64,
    },
}

/// Deterministic in-memory implementation for focused state tests. Production
/// composition must inject the out-of-kernel Transparency Log adapter.
#[derive(Debug, Default)]
pub struct InMemoryCohortAuditSink {
    events: Mutex<Vec<CohortAuditEvent>>,
}

impl InMemoryCohortAuditSink {
    pub fn events(&self) -> Vec<CohortAuditEvent> {
        self.events
            .lock()
            .expect("cohort audit lock poisoned")
            .clone()
    }
}

impl CohortAuditSink for InMemoryCohortAuditSink {
    fn append(&self, event: &CohortAuditEvent) -> Result<(), CohortError> {
        self.events
            .lock()
            .map_err(|_| CohortError::EAuditAppendFailed("cohort audit lock poisoned".into()))?
            .push(event.clone());
        Ok(())
    }
}

/// The concrete out-of-kernel I2 Transparency Log writer for cohort lifecycle
/// records. It logs only bounded identifiers, versions, outcomes, and hashes;
/// neither raw manifests nor private signing material are written.
pub struct CohortTransparencyLogSink {
    log: Arc<TransparencyLogAdapter>,
    lanes: RejectionRowLanes,
}

/// Story 23.7 / C5 — a durable `ReissueRejected` row is admitted through one of two host-local,
/// single-slot lanes. A lane admits one append attempt and then stays shut for this long, whether
/// or not the append succeeded (no refund, no backlog, no retry). Two rows per window in total.
pub const REJECTION_LANE_REFILL: Duration = Duration::from_secs(60);

/// The lane a durable authenticated rejection row competes in. The reserved lane keeps the first
/// verified below-floor witness reachable while the other lane is flooded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectionLane {
    /// A signature-verified artifact below the durable version or schema floor.
    BelowFloor,
    /// Every other authenticated rejection (wrong signer, fork, wrong cohort).
    Other,
}

impl RejectionLane {
    const fn index(self) -> usize {
        match self {
            Self::BelowFloor => 0,
            Self::Other => 1,
        }
    }

    /// Classify a rejection by its rendered reason (`CohortError::ECohortManifestFork` display).
    /// Only the two below-floor causes reserve the first lane.
    pub fn of_reason(reason: &str) -> Self {
        let below_floor = reason
            .strip_prefix("cohort manifest fork (")
            .is_some_and(|rest| {
                rest.starts_with("version_regression)") || rest.starts_with("schema_downgrade)")
            });
        if below_floor {
            Self::BelowFloor
        } else {
            Self::Other
        }
    }
}

/// Monotonic elapsed time source for the lanes (process-relative).
pub type RejectionClock = Arc<dyn Fn() -> Duration + Send + Sync>;

struct RejectionRowLanes {
    clock: RejectionClock,
    /// Monotonic time of each lane's last attempt; `None` until the first.
    last_attempt: Mutex<[Option<Duration>; 2]>,
    /// Saturating count of rows a shut lane dropped since the sink was built (no row, no log
    /// line per event).
    suppressed: [AtomicU64; 2],
    /// Rows dropped since the lane last admitted an attempt; carried on that next row.
    pending: [AtomicU64; 2],
}

impl RejectionRowLanes {
    fn new(clock: RejectionClock) -> Self {
        Self {
            clock,
            last_attempt: Mutex::new([None; 2]),
            suppressed: [AtomicU64::new(0), AtomicU64::new(0)],
            pending: [AtomicU64::new(0), AtomicU64::new(0)],
        }
    }

    fn bump(counter: &AtomicU64, by: u64) {
        let _ = counter.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |count| {
            Some(count.saturating_add(by))
        });
    }

    /// Take the lane's single slot if its refill has elapsed. A refusal writes nothing.
    fn try_take(&self, lane: RejectionLane) -> bool {
        let now = (self.clock)();
        let mut last = self.last_attempt.lock().unwrap_or_else(|e| e.into_inner());
        let slot = &mut last[lane.index()];
        if slot.is_some_and(|previous| now < previous.saturating_add(REJECTION_LANE_REFILL)) {
            drop(last);
            Self::bump(&self.suppressed[lane.index()], 1);
            Self::bump(&self.pending[lane.index()], 1);
            return false;
        }
        *slot = Some(now);
        true
    }

    /// Rows this lane dropped since it last admitted an attempt (resets the count).
    fn take_pending(&self, lane: RejectionLane) -> u64 {
        self.pending[lane.index()].swap(0, Ordering::Relaxed)
    }

    /// A failed append must not lose the count it was carrying.
    fn restore_pending(&self, lane: RejectionLane, count: u64) {
        Self::bump(&self.pending[lane.index()], count);
    }
}

impl CohortTransparencyLogSink {
    pub fn new(log: Arc<TransparencyLogAdapter>) -> Self {
        let start = Instant::now();
        Self::with_rejection_clock(log, Arc::new(move || start.elapsed()))
    }

    /// As [`Self::new`] with an injected monotonic clock for the rejection lanes (tests pin it).
    pub fn with_rejection_clock(log: Arc<TransparencyLogAdapter>, clock: RejectionClock) -> Self {
        Self {
            log,
            lanes: RejectionRowLanes::new(clock),
        }
    }

    /// Rows the shut `lane` has dropped since this sink was built (saturating).
    pub fn rejection_rows_suppressed(&self, lane: RejectionLane) -> u64 {
        self.lanes.suppressed[lane.index()].load(Ordering::Relaxed)
    }
}

impl CohortAuditEvent {
    /// The audit intent, payload (pre-redaction, exactly the bytes the Transparency Log sink
    /// writes) and optional correlation ID of this event.
    pub fn render(&self) -> (&'static str, String, Option<&str>) {
        match self {
            CohortAuditEvent::AuthorityReissueIssued {
                cohort_id,
                version,
                canonical_hash,
            } => (
                "cohort:manifest-audit",
                format!(
                    "{{\"event\":\"authority_reissue_issued\",\"cohort_id\":{cohort_id:?},\"version\":{version},\"canonical_hash\":\"{}\"}}",
                    hex::encode(canonical_hash)
                ),
                None,
            ),
            CohortAuditEvent::MemberReissueAccepted {
                cohort_id,
                version,
                canonical_hash,
            } => (
                "cohort:manifest-audit",
                format!(
                    "{{\"event\":\"member_reissue_accepted\",\"cohort_id\":{cohort_id:?},\"version\":{version},\"canonical_hash\":\"{}\"}}",
                    hex::encode(canonical_hash)
                ),
                None,
            ),
            CohortAuditEvent::ReissueRejected {
                cohort_id,
                seen_version,
                rejected_version,
                reason,
            } => (
                "cohort:manifest-audit",
                format!(
                    "{{\"event\":\"reissue_rejected\",\"cohort_id\":{cohort_id:?},\"seen_version\":{seen_version},\"rejected_version\":{rejected_version},\"reason\":{reason:?}}}"
                ),
                None,
            ),
            CohortAuditEvent::DigestReadRequested {
                requester,
                request_id,
                scope,
            } => (
                "cohort:digest-audit",
                format!(
                    "{{\"event\":\"digest_read_requested\",\"requester\":{requester:?},\"request_id\":{request_id:?},\"scope\":{scope:?}}}"
                ),
                Some(request_id.as_str()),
            ),
            CohortAuditEvent::DigestReplyReceived { member, request_id } => (
                "cohort:digest-audit",
                format!(
                    "{{\"event\":\"digest_reply_received\",\"member\":{member:?},\"request_id\":{request_id:?}}}"
                ),
                Some(request_id.as_str()),
            ),
            CohortAuditEvent::CertRotationWindowOpened {
                peer,
                retiring,
                next,
                version,
            } => (
                CERT_ROTATION_INTENT,
                format!(
                    "{{\"event\":\"cert_rotation_window_opened\",\"peer\":{peer:?},\"retiring\":{retiring:?},\"retiring_short\":{:?},\"next\":{next:?},\"next_short\":{:?},\"version\":{version}}}",
                    fingerprint_short(retiring),
                    fingerprint_short(next)
                ),
                None,
            ),
            CohortAuditEvent::CertRotationWindowClosed {
                peer,
                retired,
                promoted,
                version,
            } => (
                CERT_ROTATION_INTENT,
                format!(
                    "{{\"event\":\"cert_rotation_window_closed\",\"peer\":{peer:?},\"retired\":{retired:?},\"retired_short\":{:?},\"promoted\":{promoted:?},\"promoted_short\":{:?},\"version\":{version}}}",
                    fingerprint_short(retired),
                    fingerprint_short(promoted)
                ),
                None,
            ),
            CohortAuditEvent::CertRotationRefused {
                peer,
                reason,
                version,
            } => (
                CERT_ROTATION_INTENT,
                format!(
                    "{{\"event\":\"cert_rotation_refused\",\"peer\":{peer:?},\"reason\":{reason:?},\"version\":{version}}}"
                ),
                None,
            ),
            CohortAuditEvent::CertRotationDeclarationMoved {
                peer,
                previous,
                declared,
                version,
            } => (
                CERT_ROTATION_INTENT,
                format!(
                    "{{\"event\":\"cert_rotation_declaration_moved\",\"peer\":{peer:?},\"previous\":{previous:?},\"previous_short\":{:?},\"declared\":{declared:?},\"declared_short\":{:?},\"version\":{version}}}",
                    fingerprint_short(previous),
                    fingerprint_short(declared)
                ),
                None,
            ),
            CohortAuditEvent::LocalLeafDeclarationMoved {
                host,
                serving,
                declared,
                version,
            } => (
                CERT_ROTATION_INTENT,
                format!(
                    "{{\"event\":\"local_leaf_declaration_moved\",\"host\":{host:?},\"serving_short\":{:?},\"declared_short\":{:?},\"version\":{version}}}",
                    fingerprint_short(serving),
                    fingerprint_short(declared)
                ),
                None,
            ),
        }
    }

    /// The stable `(event kind, occurrence ID)` this event occupies in an apply plan, or `None`
    /// for a digest event that is not an apply event. The occurrence is the peer for a rotation
    /// window event, the host for a local-leaf event and the cohort for a reissue event.
    pub fn apply_key_parts(&self) -> Option<(&'static str, &str)> {
        self.apply_binding()
            .map(|(kind, occurrence, _, _)| (kind, occurrence))
    }

    #[allow(clippy::type_complexity)]
    fn apply_binding(&self) -> Option<(&'static str, &str, Option<u64>, Option<&[u8; 32]>)> {
        Some(match self {
            CohortAuditEvent::AuthorityReissueIssued {
                cohort_id,
                version,
                canonical_hash,
            } => (
                "reissue_issued",
                cohort_id,
                Some(*version),
                Some(canonical_hash),
            ),
            CohortAuditEvent::MemberReissueAccepted {
                cohort_id,
                version,
                canonical_hash,
            } => (
                "reissue_accepted",
                cohort_id,
                Some(*version),
                Some(canonical_hash),
            ),
            CohortAuditEvent::ReissueRejected { cohort_id, .. } => {
                ("reissue_rejected", cohort_id, None, None)
            }
            CohortAuditEvent::CertRotationWindowOpened { peer, version, .. } => {
                ("window_opened", peer, Some(*version), None)
            }
            CohortAuditEvent::CertRotationWindowClosed { peer, version, .. } => {
                ("window_closed", peer, Some(*version), None)
            }
            CohortAuditEvent::CertRotationRefused { peer, version, .. } => {
                ("window_refused", peer, Some(*version), None)
            }
            CohortAuditEvent::CertRotationDeclarationMoved { peer, version, .. } => {
                ("declaration_moved", peer, Some(*version), None)
            }
            CohortAuditEvent::LocalLeafDeclarationMoved { host, version, .. } => {
                ("local_leaf_moved", host, Some(*version), None)
            }
            CohortAuditEvent::DigestReadRequested { .. }
            | CohortAuditEvent::DigestReplyReceived { .. } => return None,
        })
    }

    /// This event as one immutable apply-plan entry for `key`. The key's event kind, occurrence
    /// ID and tuple must match the event's own payload (kind, peer/host/cohort, version and, where
    /// the event carries one, canonical hash); any mismatch is rejected before persistence. The
    /// returned record holds the ORIGINAL payload; persisting it with the floor is what later
    /// equality is judged on.
    pub fn apply_record(
        &self,
        key: ApplyOccurrenceKey,
    ) -> Result<ApplyAuditRecord, ApplyAuditError> {
        let Some((kind, occurrence, version, hash)) = self.apply_binding() else {
            return Err(ApplyAuditError::Invalid("event is not an apply event"));
        };
        if key.event_kind() != kind {
            return Err(ApplyAuditError::Invalid(
                "event kind does not match the event",
            ));
        }
        if key.occurrence() != occurrence {
            return Err(ApplyAuditError::Invalid(
                "occurrence ID does not match the event",
            ));
        }
        if version.is_some_and(|version| version != key.tuple().version) {
            return Err(ApplyAuditError::Invalid(
                "event version does not match the tuple",
            ));
        }
        if hash.is_some_and(|hash| *hash != key.tuple().canonical_hash) {
            return Err(ApplyAuditError::Invalid(
                "event hash does not match the tuple",
            ));
        }
        let (intent, payload, correlation) = self.render();
        ApplyAuditRecord::new(
            key,
            intent,
            correlation.map(str::to_owned),
            payload.into_bytes(),
        )
    }
}

/// Preflight of a whole apply plan before the pin floor is written, independent of the log's own
/// per-tuple backstop (bounded count, one authority/host/tuple, unique keys).
pub fn validate_apply_plan(records: &[ApplyAuditRecord]) -> Result<(), ApplyAuditError> {
    ApplyAuditRecord::validate_plan(records)
}

impl CohortAuditSink for CohortTransparencyLogSink {
    fn append(&self, event: &CohortAuditEvent) -> Result<(), CohortError> {
        let (intent, payload, correlation) = event.render();
        // A rejection is a required, fallible witness: a failed SQLite write is returned, not halted.
        if let CohortAuditEvent::ReissueRejected { reason, .. } = event {
            // C5: two single-slot lanes (60 s refill). A shut lane drops the row into a bounded
            // counter, never an error: the caller's typed rejection is unaffected and nothing is
            // queued, retried or printed per event. An admitted attempt is spent even if it fails.
            let lane = RejectionLane::of_reason(reason);
            if !self.lanes.try_take(lane) {
                return Ok(());
            }
            // The dropped rows become visible on the row that is written: no extra row per event.
            let dropped = self.lanes.take_pending(lane);
            let mut payload = payload;
            if dropped > 0 && payload.ends_with('}') {
                payload.pop();
                payload.push_str(&format!(",\"suppressed_since_last_row\":{dropped}}}"));
            }
            let written = self
                .log
                .try_append_telemetry_event(intent, None, payload.as_bytes())
                .map(drop)
                .map_err(|error| CohortError::EAuditAppendFailed(error.to_string()));
            if written.is_err() {
                self.lanes.restore_pending(lane, dropped);
            }
            return written;
        }
        match correlation {
            Some(correlation_id) => {
                self.log.insert_frame_event_with_correlation(
                    FrameKind::TelemetryEvent,
                    0,
                    None,
                    correlation_id,
                    intent,
                    payload.as_bytes(),
                    FrameOrigin::Kernel,
                );
            }
            None => {
                self.log.insert_frame_event(
                    FrameKind::TelemetryEvent,
                    0,
                    None,
                    intent,
                    payload.as_bytes(),
                    FrameOrigin::Kernel,
                );
            }
        }
        Ok(())
    }
}

/// Story 23.7 R3 §2 — the fallible, idempotent completion seam for the bounded apply event set.
///
/// Unlike [`CohortAuditSink`] this never halts: a failure is a returned [`ApplyAuditError`] and the
/// sink stays usable. It is intentionally a separate trait, so a fixture that only implements the
/// legacy append can never be mistaken for a completion store. Implementations must not call back
/// into any cohort manifest gate.
pub trait CohortApplyAuditSink: Send + Sync {
    /// Insert the event row and its completion key atomically; an exact repeat adds nothing.
    fn complete(&self, record: &ApplyAuditRecord) -> Result<ApplyAuditWrite, ApplyAuditError>;
    /// Read-only verification of one record.
    fn state(&self, record: &ApplyAuditRecord) -> Result<ApplyCompletion, ApplyAuditError>;
    /// Retire keys of tuples with a strictly lower version. Call only once the higher floor and
    /// its plan are durable and the prior set is complete. Returns the keys removed.
    fn retire_superseded(
        &self,
        authority: &str,
        host: &str,
        current: &ApplyTuple,
    ) -> Result<usize, ApplyAuditError>;
}

impl CohortApplyAuditSink for CohortTransparencyLogSink {
    fn complete(&self, record: &ApplyAuditRecord) -> Result<ApplyAuditWrite, ApplyAuditError> {
        self.log.record_apply_completion(record)
    }
    fn state(&self, record: &ApplyAuditRecord) -> Result<ApplyCompletion, ApplyAuditError> {
        self.log.apply_completion_state(record)
    }
    fn retire_superseded(
        &self,
        authority: &str,
        host: &str,
        current: &ApplyTuple,
    ) -> Result<usize, ApplyAuditError> {
        self.log
            .retire_superseded_apply_keys(authority, host, current)
    }
}

/// Deterministic in-memory completion store with the same semantics as the Transparency Log
/// (conflict, unretired prior set, per-tuple capacity). `fail_next` injects a failure that leaves
/// the store untouched. Production composition must use [`CohortTransparencyLogSink`].
#[derive(Debug, Default)]
pub struct InMemoryApplyAuditSink {
    state: Mutex<InMemoryApply>,
}

#[derive(Debug, Default)]
struct InMemoryApply {
    keys: Vec<ApplyAuditRecord>,
    rows: Vec<ApplyAuditRecord>,
    fail_next: u32,
}

impl InMemoryApplyAuditSink {
    /// Make the next `count` `complete`/`retire_superseded` calls fail without any effect.
    pub fn fail_next(&self, count: u32) {
        self.state
            .lock()
            .expect("apply audit fixture lock")
            .fail_next = count;
    }
    /// Audit rows written, in order (one per `Inserted`).
    pub fn rows(&self) -> Vec<ApplyAuditRecord> {
        self.state
            .lock()
            .expect("apply audit fixture lock")
            .rows
            .clone()
    }
    pub fn key_count(&self) -> usize {
        self.state
            .lock()
            .expect("apply audit fixture lock")
            .keys
            .len()
    }
}

impl CohortApplyAuditSink for InMemoryApplyAuditSink {
    fn complete(&self, record: &ApplyAuditRecord) -> Result<ApplyAuditWrite, ApplyAuditError> {
        let mut state = self.state.lock().expect("apply audit fixture lock");
        if state.fail_next > 0 {
            state.fail_next -= 1;
            return Err(ApplyAuditError::Invalid("fixture failure injected"));
        }
        let key = record.key();
        if let Some(stored) = state.keys.iter().find(|stored| stored.key() == key) {
            return if stored.intent() == record.intent() && stored.payload() == record.payload() {
                Ok(ApplyAuditWrite::AlreadyComplete)
            } else {
                Err(ApplyAuditError::Conflict)
            };
        }
        let same = |stored: &&ApplyAuditRecord| {
            stored.key().authority() == key.authority()
                && stored.key().host() == key.host()
                && stored.key().tuple() == key.tuple()
        };
        let scope = |stored: &&ApplyAuditRecord| {
            stored.key().authority() == key.authority() && stored.key().host() == key.host()
        };
        if state.keys.iter().filter(scope).count() != state.keys.iter().filter(same).count() {
            return Err(ApplyAuditError::PriorSetNotRetired);
        }
        if state.keys.iter().filter(same).count() >= MAX_APPLY_EVENTS_PER_TUPLE {
            return Err(ApplyAuditError::TupleCapacity {
                max: MAX_APPLY_EVENTS_PER_TUPLE,
            });
        }
        state.keys.push(record.clone());
        state.rows.push(record.clone());
        Ok(ApplyAuditWrite::Inserted { frame_id: [0; 16] })
    }

    fn state(&self, record: &ApplyAuditRecord) -> Result<ApplyCompletion, ApplyAuditError> {
        let state = self.state.lock().expect("apply audit fixture lock");
        Ok(
            match state
                .keys
                .iter()
                .find(|stored| stored.key() == record.key())
            {
                None => ApplyCompletion::Absent,
                Some(stored)
                    if stored.intent() == record.intent()
                        && stored.payload() == record.payload() =>
                {
                    ApplyCompletion::Complete
                }
                Some(_) => ApplyCompletion::Conflict,
            },
        )
    }

    fn retire_superseded(
        &self,
        authority: &str,
        host: &str,
        current: &ApplyTuple,
    ) -> Result<usize, ApplyAuditError> {
        let mut state = self.state.lock().expect("apply audit fixture lock");
        if state.fail_next > 0 {
            state.fail_next -= 1;
            return Err(ApplyAuditError::Invalid("fixture failure injected"));
        }
        let before = state.keys.len();
        state.keys.retain(|stored| {
            !(stored.key().authority() == authority
                && stored.key().host() == host
                && stored.key().tuple().version < current.version)
        });
        Ok(before - state.keys.len())
    }
}

// ---------------------------------------------------------------------------------------------
// C5 — the bounded listen-refusal digest (`cohort:peer-identity-refusals`).
// ---------------------------------------------------------------------------------------------

/// Active buckets including the overflow bucket.
pub const DIGEST_BUCKETS: usize = 32;
const DIGEST_DETAIL_BUCKETS: usize = DIGEST_BUCKETS - 1;
/// Longest configured name recorded in clear (one byte below the 32-hex redaction boundary).
pub const DIGEST_MAX_NAME_BYTES: usize = 31;
/// Real full twelve-column logical row ceiling: 31 worst-width detail buckets plus overflow.
pub const DIGEST_MAX_ROW_BYTES: usize = 2141;
/// Minimum spacing between flush attempts, from the later of process start and the last attempt.
pub const DIGEST_FLUSH_INTERVAL: Duration = Duration::from_secs(60);
/// One half-open process-monotonic day; the byte budget does not carry over.
pub const DIGEST_DAY: Duration = Duration::from_secs(86_400);
/// Serialized logical bytes chargeable per process day. Not a durable cap.
pub const DIGEST_DAY_BUDGET_BYTES: u64 = 4_194_304;

/// Who the name belongs to. A pre-auth claim is not proof of key possession.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RefusalAttribution {
    Unknown = 0,
    Claimed = 1,
    Authenticated = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RefusalClass {
    Unverified = 0,
    PostGrace = 1,
}

/// Fixed enum of the most recent flush problem (process-local diagnostic).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum DigestFailure {
    None = 0,
    Sink = 1,
    OverBudget = 2,
    RowTooLarge = 3,
}

/// Narrow append seam of the digest: one row of `payload`, byte-charged before the insert.
pub trait RefusalDigestAppend: Send + Sync {
    fn append_digest_row(
        &self,
        payload: &[u8],
        max_row_bytes: usize,
        charge: &mut dyn FnMut(usize) -> bool,
    ) -> Result<(), TelemetryWriteError>;
}

impl RefusalDigestAppend for CohortTransparencyLogSink {
    fn append_digest_row(
        &self,
        payload: &[u8],
        max_row_bytes: usize,
        charge: &mut dyn FnMut(usize) -> bool,
    ) -> Result<(), TelemetryWriteError> {
        self.log
            .try_append_telemetry_event_budgeted(
                PEER_IDENTITY_REFUSALS_INTENT,
                None,
                payload,
                max_row_bytes,
                charge,
            )
            .map(drop)
    }
}

#[derive(Debug, Clone, Default)]
struct DigestCounters {
    from_ms: u64,
    /// `(name, attribution, class) -> count`, at most 31 entries.
    named: BTreeMap<(String, u8, u8), u32>,
    overflow: [u32; 6],
    folded: u32,
    suppressed: u32,
    failed: u32,
    saturated: bool,
}

impl DigestCounters {
    fn has_events(&self) -> bool {
        !self.named.is_empty() || self.overflow.iter().any(|count| *count != 0)
    }
}

fn bump(count: &mut u32, saturated: &mut bool) {
    match count.checked_add(1) {
        Some(next) => *count = next,
        None => *saturated = true,
    }
}

#[derive(Debug)]
struct DigestWriter {
    /// Monotonic time of the previous attempt, or process start.
    last_attempt: Duration,
    day_index: u64,
    day_used: u64,
    last_failure: (DigestFailure, u64),
}

/// Bounded, non-blocking listen-refusal digest. `record` never touches SQLite; one writer flushes
/// at most once per minute from the later of process start and the previous attempt, charges the
/// real logical row bytes before append, drops the interval on any failure (no backlog, no
/// refund, no retry) and never latches: the next interval is attempted normally.
///
/// Required apply audit, the first named rejection witness and per-attempt dial evidence are
/// separate paths and neither consume nor depend on this budget.
pub struct PeerIdentityRefusalDigest {
    eligible: BTreeSet<String>,
    counters: Mutex<DigestCounters>,
    writer: Mutex<DigestWriter>,
    start: Instant,
    /// Events that found the counter lock busy: counted lock-free, merged at the next flush.
    contended_suppressed: AtomicU32,
    contended_folded: AtomicU32,
    contended_saturated: AtomicBool,
}

impl PeerIdentityRefusalDigest {
    /// `configured` are the exact configured peer IDs. A name is kept in clear only when it is 1..=31
    /// bytes of `[A-Za-z0-9._-]` and the active redaction policy leaves it unchanged; all others
    /// fold into overflow without text.
    pub fn new<'a>(
        configured: impl IntoIterator<Item = &'a str>,
        log: &TransparencyLogAdapter,
    ) -> Self {
        let eligible = configured
            .into_iter()
            .filter(|name| {
                (1..=DIGEST_MAX_NAME_BYTES).contains(&name.len())
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
                    && log.redaction_leaves_unchanged(name.as_bytes())
            })
            .map(str::to_owned)
            .collect();
        Self {
            eligible,
            counters: Mutex::new(DigestCounters::default()),
            contended_suppressed: AtomicU32::new(0),
            contended_folded: AtomicU32::new(0),
            contended_saturated: AtomicBool::new(false),
            writer: Mutex::new(DigestWriter {
                last_attempt: Duration::ZERO,
                day_index: 0,
                day_used: 0,
                last_failure: (DigestFailure::None, 0),
            }),
            start: Instant::now(),
        }
    }

    /// Count one refusal. `name` is honoured only for a non-`Unknown` attribution and an eligible
    /// configured name; a full detail table folds the event into overflow.
    pub fn record(&self, name: Option<&str>, attribution: RefusalAttribution, class: RefusalClass) {
        // Never block the listener: one try, and on contention only a saturating atomic count.
        let Ok(mut counters) = self.counters.try_lock() else {
            self.count_contended(name.is_some());
            return;
        };
        let counters = &mut *counters;
        let key = name
            .filter(|name| {
                attribution != RefusalAttribution::Unknown && self.eligible.contains(*name)
            })
            .map(|name| (name.to_owned(), attribution as u8, class as u8));
        if let Some(key) = key {
            if let Some(count) = counters.named.get_mut(&key) {
                bump(count, &mut counters.saturated);
                return;
            }
            if counters.named.len() < DIGEST_DETAIL_BUCKETS {
                counters.named.insert(key, 1);
                return;
            }
        }
        let slot = attribution as usize * 2 + class as usize;
        bump(&mut counters.overflow[slot], &mut counters.saturated);
        if name.is_some() {
            bump(&mut counters.folded, &mut counters.saturated);
        }
    }

    /// Lock-free, saturating account of one event that could not take the counter lock.
    fn count_contended(&self, named: bool) {
        let bump = |count: &AtomicU32| {
            if count
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                    value.checked_add(1)
                })
                .is_err()
            {
                self.contended_saturated.store(true, Ordering::Relaxed);
            }
        };
        bump(&self.contended_suppressed);
        if named {
            bump(&self.contended_folded);
        }
    }

    /// The most recent flush problem and its monotonic time in ms since process start.
    pub fn last_failure(&self) -> (DigestFailure, u64) {
        self.writer
            .lock()
            .map_or((DigestFailure::Sink, 0), |writer| writer.last_failure)
    }

    /// Bytes still chargeable in the day window containing `now` (monotonic since process start).
    pub fn remaining_budget_at(&self, now: Duration) -> u64 {
        self.writer.lock().map_or(0, |writer| {
            if writer.day_index == now.as_secs() / DIGEST_DAY.as_secs() {
                DIGEST_DAY_BUDGET_BYTES.saturating_sub(writer.day_used)
            } else {
                DIGEST_DAY_BUDGET_BYTES
            }
        })
    }

    /// [`Self::flush_due_at`] on the process monotonic clock.
    pub fn flush_due(&self, sink: &dyn RefusalDigestAppend) -> bool {
        self.flush_due_at(self.start.elapsed(), sink)
    }

    /// One flush decision at `now` (monotonic since process start). The same call serves the
    /// periodic tick and shutdown: a shutdown before the interval elapses attempts nothing and
    /// discards the counters. Returns `true` when an attempt was made (even a failed one).
    pub fn flush_due_at(&self, now: Duration, sink: &dyn RefusalDigestAppend) -> bool {
        let mut writer = match self.writer.try_lock() {
            Ok(writer) => writer,
            Err(TryLockError::WouldBlock | TryLockError::Poisoned(_)) => return false,
        };
        if now < writer.last_attempt.saturating_add(DIGEST_FLUSH_INTERVAL) {
            return false;
        }
        let now_ms = now.as_millis().min(u128::from(u64::MAX)) as u64;
        let mut snapshot = {
            let Ok(mut counters) = self.counters.lock() else {
                return false;
            };
            let lost = self.contended_suppressed.swap(0, Ordering::Relaxed);
            let lost_named = self.contended_folded.swap(0, Ordering::Relaxed);
            counters.suppressed = counters.suppressed.saturating_add(lost);
            counters.folded = counters.folded.saturating_add(lost_named);
            if self.contended_saturated.swap(false, Ordering::Relaxed) {
                counters.saturated = true;
            }
            if !counters.has_events() && lost == 0 {
                return false;
            }
            // The attempt clock moves before serialization, so failure and quota count too.
            writer.last_attempt = now;
            let carry = DigestCounters {
                from_ms: now_ms,
                ..DigestCounters::default()
            };
            std::mem::replace(&mut *counters, carry)
        };
        let payload = digest_payload(&snapshot, now_ms);
        let day = now.as_secs() / DIGEST_DAY.as_secs();
        if writer.day_index != day {
            writer.day_index = day;
            writer.day_used = 0;
        }
        let mut used = writer.day_used;
        let result = sink.append_digest_row(&payload, DIGEST_MAX_ROW_BYTES, &mut |len| {
            let len = len as u64;
            if used.saturating_add(len) > DIGEST_DAY_BUDGET_BYTES {
                return false;
            }
            used += len;
            true
        });
        writer.day_used = used;
        let failure = match result {
            Ok(()) => DigestFailure::None,
            Err(TelemetryWriteError::RowTooLarge { .. }) => DigestFailure::RowTooLarge,
            Err(TelemetryWriteError::BudgetDenied { .. }) => DigestFailure::OverBudget,
            Err(_) => DigestFailure::Sink,
        };
        if failure != DigestFailure::None {
            writer.last_failure = (failure, now_ms);
            // The interval is gone; only bounded counters about the loss survive.
            let mut counters = self.counters.lock().unwrap_or_else(|e| e.into_inner());
            let counters = &mut *counters;
            counters.failed = counters.failed.max(snapshot.failed);
            counters.suppressed = counters.suppressed.max(snapshot.suppressed);
            counters.saturated |= snapshot.saturated;
            match failure {
                DigestFailure::Sink => bump(&mut counters.failed, &mut counters.saturated),
                _ => bump(&mut counters.suppressed, &mut counters.saturated),
            }
        }
        snapshot.named.clear();
        true
    }
}

fn digest_payload(counters: &DigestCounters, to_ms: u64) -> Vec<u8> {
    let buckets: Vec<serde_json::Value> = counters
        .named
        .iter()
        .map(|((name, attribution, class), count)| {
            serde_json::json!([name, attribution, class, count])
        })
        .collect();
    serde_json::to_vec(&serde_json::json!({
        "v": 1,
        "from_ms": counters.from_ms,
        "to_ms": to_ms,
        "direction": "listen",
        "buckets": buckets,
        "overflow": counters.overflow,
        "folded": counters.folded,
        "suppressed": counters.suppressed,
        "failed": counters.failed,
        "saturated": counters.saturated,
    }))
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use maos_domain::team::TeamId;

    use maos_iac::adapter::{reconcile_correlated_frames, TransparencyLogAdapter};

    use super::*;

    #[test]
    fn transparency_sink_persists_a_reissue_rejection() {
        let log = Arc::new(TransparencyLogAdapter::open_in_memory(12_100));
        let sink = CohortTransparencyLogSink::new(Arc::clone(&log));

        sink.append(&CohortAuditEvent::ReissueRejected {
            cohort_id: "cohort-a".into(),
            seen_version: 4,
            rejected_version: 4,
            reason: "concurrent_fork".into(),
        })
        .unwrap();

        assert_ne!(log.last_frame_id(), [0; 16]);
    }

    fn rejected(reason: &str, rejected_version: u64) -> CohortAuditEvent {
        CohortAuditEvent::ReissueRejected {
            cohort_id: "cohort-a".into(),
            seen_version: 4,
            rejected_version,
            reason: reason.into(),
        }
    }

    fn fork_reason(reason: crate::error::CohortManifestForkReason) -> String {
        CohortError::ECohortManifestFork {
            reason,
            seen_version: 4,
            rejected_version: 3,
        }
        .to_string()
    }

    fn rejection_rows(log: &TransparencyLogAdapter) -> usize {
        log.query_frames(maos_iac::adapter::transparency_log::FrameFilter {
            intent: Some("cohort:manifest-audit".into()),
            ..Default::default()
        })
        .unwrap()
        .len()
    }

    /// A clock the test moves by hand (no sleep, no elapsed-time assertion).
    fn pinned_clock() -> (Arc<std::sync::atomic::AtomicU64>, RejectionClock) {
        let ms = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let reader = Arc::clone(&ms);
        (
            ms,
            Arc::new(move || Duration::from_millis(reader.load(Ordering::SeqCst))),
        )
    }

    #[test]
    fn the_lane_follows_the_real_fork_reason_display() {
        use crate::error::CohortManifestForkReason as R;
        assert_eq!(
            RejectionLane::of_reason(&fork_reason(R::VersionRegression)),
            RejectionLane::BelowFloor
        );
        assert_eq!(
            RejectionLane::of_reason(&fork_reason(R::SchemaDowngrade)),
            RejectionLane::BelowFloor
        );
        assert_eq!(
            RejectionLane::of_reason(&fork_reason(R::NonAuthoritySigner)),
            RejectionLane::Other
        );
        assert_eq!(
            RejectionLane::of_reason(&fork_reason(R::ConcurrentFork)),
            RejectionLane::Other
        );
        assert_eq!(
            RejectionLane::of_reason("anything else"),
            RejectionLane::Other
        );
    }

    /// Production entry: `CohortAuditSink::append`, the call every state rejection makes.
    /// Plant: in `append`, delete the `if !self.lanes.try_take(..) { return Ok(()); }` statement
    /// (or make `try_take` always `true`) and the second and third rows land, turning this red.
    #[test]
    fn a_second_rejection_in_one_lane_writes_no_row_until_the_window_refills() {
        use crate::error::CohortManifestForkReason as R;
        let log = Arc::new(TransparencyLogAdapter::open_in_memory(12_101));
        let (ms, clock) = pinned_clock();
        let sink = CohortTransparencyLogSink::with_rejection_clock(Arc::clone(&log), clock);
        let other = fork_reason(R::NonAuthoritySigner);

        sink.append(&rejected(&other, 5)).unwrap();
        assert_eq!(rejection_rows(&log), 1, "the first row takes the slot");
        for version in 6..=9 {
            sink.append(&rejected(&other, version))
                .expect("a shut lane is a dropped row, not an error");
        }
        assert_eq!(rejection_rows(&log), 1, "the (N+1)th row writes nothing");
        assert_eq!(sink.rejection_rows_suppressed(RejectionLane::Other), 4);
        assert_eq!(sink.rejection_rows_suppressed(RejectionLane::BelowFloor), 0);

        ms.store(59_999, Ordering::SeqCst);
        sink.append(&rejected(&other, 10)).unwrap();
        assert_eq!(rejection_rows(&log), 1, "one millisecond before the refill");

        ms.store(60_000, Ordering::SeqCst);
        sink.append(&rejected(&other, 11)).unwrap();
        assert_eq!(rejection_rows(&log), 2, "the slot refills at 60 s");
        sink.append(&rejected(&other, 12)).unwrap();
        assert_eq!(rejection_rows(&log), 2, "and is spent again");
    }

    /// H1: dropped rows are not silent. The row a lane admits after a shut interval carries the
    /// count (`suppressed_since_last_row`), and the next one does not repeat it. No extra row.
    /// Plant: delete the `payload.push_str(..suppressed_since_last_row..)` statement in `append`
    /// (or the `take_pending` swap) and this goes red.
    #[test]
    fn the_row_admitted_after_a_shut_interval_carries_the_suppressed_count() {
        use crate::error::CohortManifestForkReason as R;
        let log = Arc::new(TransparencyLogAdapter::open_in_memory(12_104));
        let (ms, clock) = pinned_clock();
        let sink = CohortTransparencyLogSink::with_rejection_clock(Arc::clone(&log), clock);
        let other = fork_reason(R::NonAuthoritySigner);
        for version in 5..=9 {
            sink.append(&rejected(&other, version)).unwrap();
        }
        ms.store(60_000, Ordering::SeqCst);
        sink.append(&rejected(&other, 10)).unwrap();
        ms.store(120_000, Ordering::SeqCst);
        sink.append(&rejected(&other, 11)).unwrap();

        let payloads: Vec<String> = log
            .query_frames(maos_iac::adapter::transparency_log::FrameFilter {
                intent: Some("cohort:manifest-audit".into()),
                order_by_insertion: true,
                ..Default::default()
            })
            .unwrap()
            .iter()
            .map(|row| String::from_utf8_lossy(&row.payload_redacted).to_string())
            .collect();
        assert_eq!(
            payloads.len(),
            3,
            "three admitted rows, none per dropped event"
        );
        assert!(
            !payloads[0].contains("suppressed_since_last_row"),
            "{}",
            payloads[0]
        );
        assert!(
            payloads[1].contains("\"suppressed_since_last_row\":4"),
            "four rows were dropped before it: {}",
            payloads[1]
        );
        assert!(
            !payloads[2].contains("suppressed_since_last_row"),
            "{}",
            payloads[2]
        );
        assert_eq!(sink.rejection_rows_suppressed(RejectionLane::Other), 4);
    }

    /// Plant: classify every reason as `RejectionLane::Other` (or share one slot) and the
    /// below-floor witness is starved by the flood, turning this red.
    #[test]
    fn a_flood_on_the_other_lane_does_not_suppress_the_reserved_below_floor_witness() {
        use crate::error::CohortManifestForkReason as R;
        let log = Arc::new(TransparencyLogAdapter::open_in_memory(12_102));
        let (_ms, clock) = pinned_clock();
        let sink = CohortTransparencyLogSink::with_rejection_clock(Arc::clone(&log), clock);
        for version in 5..=20 {
            sink.append(&rejected(&fork_reason(R::NonAuthoritySigner), version))
                .unwrap();
        }
        assert_eq!(rejection_rows(&log), 1, "the other lane admitted one row");
        sink.append(&rejected(&fork_reason(R::VersionRegression), 3))
            .unwrap();
        assert_eq!(
            rejection_rows(&log),
            2,
            "the reserved lane still had its slot"
        );
        sink.append(&rejected(&fork_reason(R::SchemaDowngrade), 3))
            .unwrap();
        assert_eq!(
            rejection_rows(&log),
            2,
            "the reserved lane is single-slot too"
        );
        assert_eq!(sink.rejection_rows_suppressed(RejectionLane::BelowFloor), 1);
    }

    /// The slot is spent by the attempt, not by its success: a failed append is not retried.
    /// Plant: move the `try_take` after the append (or refund on error) and this goes red.
    #[test]
    fn a_failed_attempt_spends_the_slot() {
        use crate::error::CohortManifestForkReason as R;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tl.sqlite");
        let log = Arc::new(TransparencyLogAdapter::open(&path, 4).unwrap());
        let (_ms, clock) = pinned_clock();
        let sink = CohortTransparencyLogSink::with_rejection_clock(Arc::clone(&log), clock);
        let other = rusqlite::Connection::open(&path).unwrap();
        other
            .execute_batch("ALTER TABLE transparency_log RENAME TO transparency_log_moved")
            .unwrap();
        let event = rejected(&fork_reason(R::NonAuthoritySigner), 5);
        assert!(matches!(
            sink.append(&event),
            Err(CohortError::EAuditAppendFailed(_))
        ));
        other
            .execute_batch("ALTER TABLE transparency_log_moved RENAME TO transparency_log")
            .unwrap();
        sink.append(&event)
            .expect("a shut lane drops, it does not retry");
        assert_eq!(rejection_rows(&log), 0);
        assert_eq!(sink.rejection_rows_suppressed(RejectionLane::Other), 1);
    }
    #[test]
    fn digest_cross_team_action_correlates_via_request_id() {
        // 13-5f proven-red: a cross-team digest action writes the SAME request_id
        // as the correlation_id on BOTH team logs, so reconcile_correlated_frames
        // re-joins them; a NULL-correlation row (a non-digest event) is excluded.
        let target = Arc::new(TransparencyLogAdapter::open_in_memory(1));
        let requester = Arc::new(TransparencyLogAdapter::open_in_memory(2));
        let target_sink = CohortTransparencyLogSink::new(Arc::clone(&target));
        let requester_sink = CohortTransparencyLogSink::new(Arc::clone(&requester));

        target_sink
            .append(&CohortAuditEvent::DigestReadRequested {
                requester: "support".into(),
                request_id: "req-42".into(),
                scope: "daily".into(),
            })
            .unwrap();
        requester_sink
            .append(&CohortAuditEvent::DigestReplyReceived {
                member: "security".into(),
                request_id: "req-42".into(),
            })
            .unwrap();

        let security = TeamId::new("security").unwrap();
        let support = TeamId::new("support").unwrap();
        let reconciled =
            reconcile_correlated_frames(&[(&security, &target), (&support, &requester)], "req-42")
                .unwrap();
        assert_eq!(
            reconciled.len(),
            2,
            "both halves of the cross-team action reconcile by request_id"
        );

        // A wrong correlation_id reconciles nothing.
        assert!(reconcile_correlated_frames(
            &[(&security, &target), (&support, &requester)],
            "req-OTHER"
        )
        .unwrap()
        .is_empty());

        // A NULL-correlation row (a non-digest event) cannot participate.
        target_sink
            .append(&CohortAuditEvent::AuthorityReissueIssued {
                cohort_id: "c".into(),
                version: 1,
                canonical_hash: [0u8; 32],
            })
            .unwrap();
        let after_null =
            reconcile_correlated_frames(&[(&security, &target), (&support, &requester)], "req-42")
                .unwrap();
        assert_eq!(
            after_null.len(),
            2,
            "the NULL-correlation reissue row must be excluded"
        );
    }

    struct FakeAppend {
        rows: Mutex<Vec<Vec<u8>>>,
        charge: usize,
    }

    impl FakeAppend {
        fn new(charge: usize) -> Self {
            Self {
                rows: Mutex::new(Vec::new()),
                charge,
            }
        }
    }

    impl RefusalDigestAppend for FakeAppend {
        fn append_digest_row(
            &self,
            payload: &[u8],
            max_row_bytes: usize,
            charge: &mut dyn FnMut(usize) -> bool,
        ) -> Result<(), TelemetryWriteError> {
            if self.charge > max_row_bytes {
                return Err(TelemetryWriteError::RowTooLarge {
                    len: self.charge,
                    max: max_row_bytes,
                });
            }
            if !charge(self.charge) {
                return Err(TelemetryWriteError::BudgetDenied { len: self.charge });
            }
            self.rows.lock().unwrap().push(payload.to_vec());
            Ok(())
        }
    }

    fn digest() -> PeerIdentityRefusalDigest {
        let log = TransparencyLogAdapter::open_in_memory(1);
        PeerIdentityRefusalDigest::new(["peer-a", "peer-b"], &log)
    }

    fn secs(value: u64) -> Duration {
        Duration::from_secs(value)
    }

    #[test]
    fn digest_attempts_at_most_once_a_minute_and_discards_unreached_shutdown_counts() {
        let digest = digest();
        let sink = FakeAppend::new(500);
        digest.record(
            Some("peer-a"),
            RefusalAttribution::Claimed,
            RefusalClass::Unverified,
        );
        assert!(!digest.flush_due_at(Duration::from_millis(59_999), &sink));
        assert!(digest.flush_due_at(secs(60), &sink));
        assert_eq!(sink.rows.lock().unwrap().len(), 1);
        digest.record(
            Some("peer-a"),
            RefusalAttribution::Claimed,
            RefusalClass::Unverified,
        );
        assert!(
            !digest.flush_due_at(secs(119), &sink),
            "no catch-up before 60 s from the attempt"
        );
        assert!(digest.flush_due_at(secs(120), &sink));
        // Nothing recorded: no attempt, no row.
        assert!(!digest.flush_due_at(secs(500), &sink));
        assert_eq!(sink.rows.lock().unwrap().len(), 2);
    }

    #[test]
    fn digest_folds_the_33rd_bucket_and_ineligible_names_into_overflow() {
        let names: Vec<String> = (0..40).map(|i| format!("peer-{i:02}")).collect();
        let log = TransparencyLogAdapter::open_in_memory(1);
        let digest = PeerIdentityRefusalDigest::new(names.iter().map(String::as_str), &log);
        for name in &names {
            digest.record(
                Some(name),
                RefusalAttribution::Authenticated,
                RefusalClass::PostGrace,
            );
        }
        digest.record(
            Some("not configured"),
            RefusalAttribution::Claimed,
            RefusalClass::Unverified,
        );
        digest.record(None, RefusalAttribution::Unknown, RefusalClass::Unverified);
        let sink = FakeAppend::new(500);
        assert!(digest.flush_due_at(secs(60), &sink));
        let row: serde_json::Value = serde_json::from_slice(&sink.rows.lock().unwrap()[0]).unwrap();
        assert_eq!(row["buckets"].as_array().unwrap().len(), 31);
        // 9 named overflowed (authenticated/post-grace slot 5); one claimed slot 2; one unknown slot 0.
        assert_eq!(row["overflow"], serde_json::json!([1, 0, 1, 0, 0, 9]));
        assert_eq!(row["folded"], 10);
        assert_eq!(row["direction"], "listen");
    }

    #[test]
    fn digest_budget_failure_drops_the_interval_and_resets_the_next_monotonic_day() {
        let digest = digest();
        let big = FakeAppend::new(2_141);
        digest.record(
            Some("peer-a"),
            RefusalAttribution::Claimed,
            RefusalClass::Unverified,
        );
        assert!(digest.flush_due_at(secs(60), &big));
        assert_eq!(
            digest.remaining_budget_at(secs(60)),
            DIGEST_DAY_BUDGET_BYTES - 2_141
        );
        let hog = FakeAppend::new(DIGEST_MAX_ROW_BYTES);
        // Exhaust the window by one direct debit through the sink seam.
        struct Hog;
        impl RefusalDigestAppend for Hog {
            fn append_digest_row(
                &self,
                _: &[u8],
                _: usize,
                charge: &mut dyn FnMut(usize) -> bool,
            ) -> Result<(), TelemetryWriteError> {
                if charge(DIGEST_DAY_BUDGET_BYTES as usize - 2_141) {
                    Ok(())
                } else {
                    Err(TelemetryWriteError::BudgetDenied { len: 0 })
                }
            }
        }
        digest.record(
            Some("peer-a"),
            RefusalAttribution::Claimed,
            RefusalClass::Unverified,
        );
        assert!(digest.flush_due_at(secs(120), &Hog));
        assert_eq!(digest.remaining_budget_at(secs(120)), 0);
        digest.record(
            Some("peer-a"),
            RefusalAttribution::Claimed,
            RefusalClass::Unverified,
        );
        assert!(
            digest.flush_due_at(secs(180), &hog),
            "an attempt is made and refused"
        );
        assert_eq!(digest.last_failure().0, DigestFailure::OverBudget);
        assert_eq!(hog.rows.lock().unwrap().len(), 0);
        // A new half-open day restores the budget; the dropped interval is not replayed.
        digest.record(
            Some("peer-b"),
            RefusalAttribution::Claimed,
            RefusalClass::Unverified,
        );
        assert!(digest.flush_due_at(secs(86_400), &hog));
        let rows = hog.rows.lock().unwrap();
        assert_eq!(rows.len(), 1);
        let row: serde_json::Value = serde_json::from_slice(&rows[0]).unwrap();
        assert_eq!(row["suppressed"], 1);
        assert_eq!(row["buckets"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn worst_width_digest_row_fits_the_real_2141_byte_logical_row() {
        let log = TransparencyLogAdapter::open_in_memory(u64::MAX);
        let mut counters = DigestCounters {
            from_ms: u64::MAX,
            overflow: [u32::MAX; 6],
            folded: u32::MAX,
            suppressed: u32::MAX,
            failed: u32::MAX,
            saturated: true,
            ..DigestCounters::default()
        };
        for i in 0..31 {
            counters
                .named
                .insert((format!("{}{i:02}", "p".repeat(29)), 2, 1), u32::MAX);
        }
        let payload = digest_payload(&counters, u64::MAX);
        let mut charged = 0;
        log.try_append_telemetry_event_budgeted(
            PEER_IDENTITY_REFUSALS_INTENT,
            None,
            &payload,
            DIGEST_MAX_ROW_BYTES,
            &mut |len| {
                charged = len;
                true
            },
        )
        .expect("the synthetic worst row must fit the C5 ceiling");
        assert!(
            charged > payload.len() && charged <= DIGEST_MAX_ROW_BYTES,
            "{charged}"
        );
    }

    #[test]
    fn real_sqlite_failure_loses_one_interval_and_does_not_disable_the_digest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tl.sqlite");
        let log = Arc::new(TransparencyLogAdapter::open(&path, 3).unwrap());
        let sink = CohortTransparencyLogSink::new(Arc::clone(&log));
        let digest = PeerIdentityRefusalDigest::new(["peer-a"], &log);
        let other = rusqlite::Connection::open(&path).unwrap();
        other
            .execute_batch("ALTER TABLE transparency_log RENAME TO transparency_log_moved")
            .unwrap();

        digest.record(
            Some("peer-a"),
            RefusalAttribution::Claimed,
            RefusalClass::Unverified,
        );
        assert!(digest.flush_due_at(secs(60), &sink));
        assert_eq!(digest.last_failure().0, DigestFailure::Sink);

        other
            .execute_batch("ALTER TABLE transparency_log_moved RENAME TO transparency_log")
            .unwrap();
        digest.record(
            Some("peer-a"),
            RefusalAttribution::Claimed,
            RefusalClass::Unverified,
        );
        assert!(
            !digest.flush_due_at(secs(100), &sink),
            "no retry inside the minute"
        );
        assert!(digest.flush_due_at(secs(120), &sink));
        let payload: Vec<u8> = other
            .query_row(
                "SELECT payload_redacted FROM transparency_log WHERE intent = ?1",
                [PEER_IDENTITY_REFUSALS_INTENT],
                |row| row.get(0),
            )
            .unwrap();
        let row: serde_json::Value = serde_json::from_slice(&payload).unwrap();
        assert_eq!(
            row["failed"], 1,
            "the next row summarizes the earlier failed flush"
        );
        assert_eq!(row["buckets"], serde_json::json!([["peer-a", 1, 0, 1]]));
    }

    fn key(version: u64, occurrence: &str) -> ApplyOccurrenceKey {
        ApplyOccurrenceKey::new(
            "authority",
            "host-a",
            ApplyTuple {
                version,
                canonical_hash: [version as u8; 32],
                schema: 2,
            },
            "window_opened",
            occurrence,
        )
        .unwrap()
    }

    fn opened_for(peer: &str, version: u64, next: &str) -> CohortAuditEvent {
        CohortAuditEvent::CertRotationWindowOpened {
            peer: peer.into(),
            retiring: "sha256:old".into(),
            next: next.into(),
            version,
        }
    }

    fn opened(version: u64, next: &str) -> CohortAuditEvent {
        opened_for("peer-b", version, next)
    }

    #[test]
    fn apply_record_rejects_kind_occurrence_and_tuple_mismatches() {
        let event = opened(5, "sha256:n1");
        assert!(event.apply_record(key(5, "peer-b")).is_ok());
        // A different peer's occurrence is not this event's occurrence.
        assert!(matches!(
            event.apply_record(key(5, "peer-c")),
            Err(ApplyAuditError::Invalid(_))
        ));
        // Wrong event kind for the same peer.
        let wrong_kind = ApplyOccurrenceKey::new(
            "authority",
            "host-a",
            *key(5, "peer-b").tuple(),
            "window_closed",
            "peer-b",
        )
        .unwrap();
        assert!(matches!(
            event.apply_record(wrong_kind),
            Err(ApplyAuditError::Invalid(_))
        ));
        // Tuple version differing from the payload version.
        assert!(matches!(
            event.apply_record(key(6, "peer-b")),
            Err(ApplyAuditError::Invalid(_))
        ));
        // Digest events are not apply events.
        let digest = CohortAuditEvent::DigestReplyReceived {
            member: "m".into(),
            request_id: "r".into(),
        };
        assert!(matches!(
            digest.apply_record(key(5, "m")),
            Err(ApplyAuditError::Invalid(_))
        ));
    }

    #[test]
    fn busy_counter_lock_never_blocks_record_and_is_counted_at_next_flush() {
        let digest = digest();
        {
            let _held = digest.counters.lock().unwrap();
            digest.record(
                Some("peer-a"),
                RefusalAttribution::Claimed,
                RefusalClass::Unverified,
            );
            digest.record(None, RefusalAttribution::Unknown, RefusalClass::Unverified);
        }
        let sink = FakeAppend::new(500);
        assert!(digest.flush_due_at(secs(60), &sink));
        let row: serde_json::Value = serde_json::from_slice(&sink.rows.lock().unwrap()[0]).unwrap();
        assert_eq!(row["suppressed"], 2);
        assert_eq!(row["folded"], 1);
    }

    #[test]
    fn apply_sinks_agree_on_exact_retry_conflict_failure_and_retirement() {
        let log = Arc::new(TransparencyLogAdapter::open_in_memory(9));
        let real = CohortTransparencyLogSink::new(Arc::clone(&log));
        let fixture = InMemoryApplyAuditSink::default();
        let sinks: [&dyn CohortApplyAuditSink; 2] = [&real, &fixture];
        for sink in sinks {
            let first = opened(5, "sha256:n1")
                .apply_record(key(5, "peer-b"))
                .unwrap();
            assert!(matches!(
                sink.complete(&first).unwrap(),
                ApplyAuditWrite::Inserted { .. }
            ));
            assert_eq!(
                sink.complete(&first).unwrap(),
                ApplyAuditWrite::AlreadyComplete
            );
            let conflict = opened(5, "sha256:n2")
                .apply_record(key(5, "peer-b"))
                .unwrap();
            assert!(matches!(
                sink.complete(&conflict),
                Err(ApplyAuditError::Conflict)
            ));
            assert_eq!(sink.state(&conflict).unwrap(), ApplyCompletion::Conflict);
            let next = opened(6, "sha256:n3")
                .apply_record(key(6, "peer-b"))
                .unwrap();
            assert!(matches!(
                sink.complete(&next),
                Err(ApplyAuditError::PriorSetNotRetired)
            ));
            let tuple = *next.key().tuple();
            assert_eq!(
                sink.retire_superseded("authority", "host-a", &tuple)
                    .unwrap(),
                1
            );
            assert!(matches!(
                sink.complete(&next).unwrap(),
                ApplyAuditWrite::Inserted { .. }
            ));
        }
        assert_eq!(fixture.rows().len(), 2);
        fixture.fail_next(1);
        let extra = opened_for("peer-c", 6, "sha256:n3")
            .apply_record(key(6, "peer-c"))
            .unwrap();
        assert!(fixture.complete(&extra).is_err());
        assert!(matches!(
            fixture.complete(&extra).unwrap(),
            ApplyAuditWrite::Inserted { .. }
        ));
    }
}
