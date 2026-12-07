//! Story 21-3 / AC1.b, AC1.d — every pin-lifecycle mutation reaches the
//! durability port exactly once, rotation windows never do, a narrowing write
//! failure degrades the store, a widening one refuses the transition.

use maos_a2a_core::tofu::{
    Invalidated, PinPersistence, PinRecord, RePinDecision, RepinRequest, RepinSink, RepinVerdict,
};
use maos_a2a_core::{InMemoryTofuPinStore, PeerCertFingerprint, PeerId, TofuPinStore};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SEED_NONCE: u64 = 10;
const RESTARTED_NONCE: u64 = 11;

#[derive(Default)]
struct Recording {
    snapshots: Mutex<Vec<Vec<PinRecord>>>,
    fail: AtomicBool,
    fences: AtomicUsize,
}

impl Recording {
    fn count(&self) -> usize {
        self.snapshots.lock().unwrap().len()
    }

    fn last(&self) -> Vec<PinRecord> {
        self.snapshots.lock().unwrap().last().cloned().unwrap()
    }
}

impl PinPersistence for Recording {
    fn load(&self) -> Vec<PinRecord> {
        Vec::new()
    }
    fn store(&self, records: &[PinRecord]) -> Result<(), String> {
        if self.fail.load(Ordering::SeqCst) {
            return Err("disk full".into());
        }
        self.snapshots.lock().unwrap().push(records.to_vec());
        Ok(())
    }

    fn fence(&self) -> Result<(), String> {
        self.fences.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

fn fp(seed: u8) -> PeerCertFingerprint {
    PeerCertFingerprint::from_cert_der(&[seed; 8])
}

fn peer() -> PeerId {
    PeerId::new("peer-a")
}

fn fixture() -> (Arc<InMemoryTofuPinStore>, Arc<Recording>) {
    let port = Arc::new(Recording::default());
    let store = InMemoryTofuPinStore::new().with_persistence(port.clone());
    (Arc::new(store), port)
}

async fn pinned() -> (Arc<InMemoryTofuPinStore>, Arc<Recording>) {
    let (store, port) = fixture();
    store
        .pin_first_contact(&peer(), &fp(1), &fp(1), SEED_NONCE)
        .await
        .unwrap();
    (store, port)
}

/// Detect a restart and approve it, leaving the store one write further on.
async fn approve_restart(store: &InMemoryTofuPinStore) -> RePinDecision {
    store
        .invalidate_if_boot_nonce_differs(&peer(), RESTARTED_NONCE)
        .await
        .unwrap();
    store
        .record_repin_decision(
            &peer(),
            RESTARTED_NONCE,
            RepinVerdict::Approve {
                approval_id: [7; 16],
            },
        )
        .unwrap();
    store
        .await_repin_consent(&peer(), &fp(1), RESTARTED_NONCE)
        .await
}

#[tokio::test]
async fn first_contact_is_one_snapshot_anchored_at_generation_zero() {
    let (_store, port) = pinned().await;
    assert_eq!(port.count(), 1);
    let record = &port.last()[0];
    assert_eq!(record.pin.fingerprint, fp(1));
    assert_eq!(record.anchor, (fp(1), SEED_NONCE));
    assert_eq!(record.generation, 0);
    assert_eq!(record.pending_observed, None);
}

#[tokio::test]
async fn rotation_windows_are_never_persisted_but_a_promotion_is() {
    let (store, port) = pinned().await;
    store.open_rotation_window(&peer(), &fp(2)).unwrap();
    assert_eq!(port.count(), 1, "opening a window writes nothing");
    assert_eq!(store.records()[0].pin.fingerprint, fp(1));

    let retired = store.close_rotation_window(&peer());
    assert_eq!(retired, Some(fp(1)));
    assert_eq!(port.count(), 2, "a promotion is exactly one snapshot");
    let record = &port.last()[0];
    assert_eq!(record.pin.fingerprint, fp(2));
    assert_eq!(record.generation, 1);
    assert_eq!(record.anchor, (fp(1), SEED_NONCE), "the anchor is the seed");

    // The conditional close is the second promotion path.
    store.open_rotation_window(&peer(), &fp(3)).unwrap();
    assert_eq!(port.count(), 2);
    assert_eq!(store.close_rotation_window_if(&peer(), &fp(9)), None);
    assert_eq!(
        port.count(),
        2,
        "a refused conditional close writes nothing"
    );
    assert_eq!(store.close_rotation_window_if(&peer(), &fp(3)), Some(fp(2)));
    assert_eq!(port.count(), 3);
    assert_eq!(port.last()[0].generation, 2);

    // An aborted window (never promoted) is not a durable event either.
    store.open_rotation_window(&peer(), &fp(4)).unwrap();
    store.abort_rotation_window(&peer());
    assert_eq!(port.count(), 3);
    assert!(port.last().iter().all(|r| r.pin.fingerprint != fp(4)));
}

#[tokio::test]
async fn a_restart_detection_persists_the_invalidation_and_its_request() {
    let (store, port) = pinned().await;
    let prior = store
        .invalidate_if_boot_nonce_differs(&peer(), RESTARTED_NONCE)
        .await
        .unwrap();
    assert_eq!(prior, Some(SEED_NONCE));
    assert_eq!(port.count(), 2);
    let record = &port.last()[0];
    assert_eq!(
        record.pin.invalidated,
        Some(Invalidated::SpiritRestarted {
            prior_boot_nonce: SEED_NONCE
        })
    );
    assert_eq!(record.pending_observed, Some(RESTARTED_NONCE));
    // No verdict is ever part of a record.
    store
        .record_repin_decision(
            &peer(),
            RESTARTED_NONCE,
            RepinVerdict::Reject {
                reason: "no".into(),
            },
        )
        .unwrap();
    assert_eq!(port.count(), 2, "recording a verdict writes nothing");
}

#[tokio::test]
async fn the_direct_invalidation_persists_once() {
    let (store, port) = pinned().await;
    store
        .invalidate_for_restart(&peer(), SEED_NONCE)
        .await
        .unwrap();
    assert_eq!(port.count(), 2);
    let record = &port.last()[0];
    assert!(matches!(
        record.pin.invalidated,
        Some(Invalidated::SpiritRestarted { .. })
    ));
    assert_eq!(record.pending_observed, None);
}

#[tokio::test]
async fn an_approved_repin_persists_the_new_nonce_and_clears_the_request() {
    let (store, port) = pinned().await;
    let decision = approve_restart(&store).await;
    assert_eq!(
        decision,
        RePinDecision::AcceptedByOperator {
            approval_id: [7; 16]
        }
    );
    assert_eq!(port.count(), 3, "first contact, detection, approval");
    let record = &port.last()[0];
    assert_eq!(record.pin.boot_nonce, RESTARTED_NONCE);
    assert_eq!(record.pin.invalidated, None);
    assert_eq!(record.pin.repin_approval_id, Some([7; 16]));
    assert_eq!(record.pending_observed, None);
    assert_eq!(
        record.generation, 0,
        "a nonce-only re-pin keeps the generation"
    );
}

#[tokio::test]
async fn a_restored_invalidated_pin_stays_invalid_and_rearms_its_request_with_a_fresh_ttl() {
    let (store, port) = pinned().await;
    store
        .invalidate_if_boot_nonce_differs(&peer(), RESTARTED_NONCE)
        .await
        .unwrap();
    let saved = port.last();

    let rebooted = InMemoryTofuPinStore::new().with_repin_ttl(Duration::from_secs(600));
    for record in saved {
        rebooted.restore(record).unwrap();
    }
    assert!(rebooted.verify_pinned_sync(&peer(), &fp(1)).is_err());
    assert_eq!(rebooted.find_active_pin_by_fingerprint(&fp(1)), None);
    let pending = rebooted.pending_repins();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].observed_boot_nonce, RESTARTED_NONCE);
    assert_eq!(pending[0].prior_boot_nonce, SEED_NONCE);
    assert_eq!(pending[0].pinned_fingerprint, fp(1));
    assert!(!pending[0].expired);
    assert_eq!(
        pending[0]
            .expires_at
            .duration_since(pending[0].detected_at)
            .unwrap(),
        Duration::from_secs(600)
    );

    // The request predates the sink: installing it journals the re-armed row.
    let seen: Arc<Mutex<Vec<RepinRequest>>> = Arc::default();
    let sink_seen = Arc::clone(&seen);
    let sink: RepinSink =
        Arc::new(move |request: &RepinRequest| sink_seen.lock().unwrap().push(request.clone()));
    assert!(rebooted.install_repin_sink(sink));
    assert_eq!(seen.lock().unwrap().len(), 1);

    // And the consent door can approve it.
    rebooted
        .record_repin_decision(
            &peer(),
            RESTARTED_NONCE,
            RepinVerdict::Approve {
                approval_id: [9; 16],
            },
        )
        .unwrap();
    assert!(matches!(
        rebooted
            .await_repin_consent(&peer(), &fp(1), RESTARTED_NONCE)
            .await,
        RePinDecision::AcceptedByOperator { .. }
    ));
    assert!(rebooted.verify_pinned_sync(&peer(), &fp(1)).is_ok());
}

#[tokio::test]
async fn restore_never_trusts_a_collision_or_a_duplicate() {
    let (store, port) = pinned().await;
    let record = port.last()[0].clone();
    assert!(store.restore(record.clone()).is_err(), "duplicate peer");
    let mut other = record;
    other.pin.peer = PeerId::new("peer-b");
    assert!(store.restore(other).is_err(), "fingerprint held by peer-a");
}

#[tokio::test]
async fn a_widening_write_failure_refuses_first_contact() {
    let (store, port) = fixture();
    port.fail.store(true, Ordering::SeqCst);
    let error = store
        .pin_first_contact(&peer(), &fp(1), &fp(1), SEED_NONCE)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("disk full"), "{error}");
    assert!(store.get_pin(&peer()).await.is_none());
    assert!(!store.is_degraded(), "a refused widening applied nothing");
}

#[tokio::test]
async fn a_widening_write_failure_leaves_the_pin_invalidated_and_the_request_pending() {
    let (store, port) = pinned().await;
    store
        .invalidate_if_boot_nonce_differs(&peer(), RESTARTED_NONCE)
        .await
        .unwrap();
    store
        .record_repin_decision(
            &peer(),
            RESTARTED_NONCE,
            RepinVerdict::Approve {
                approval_id: [7; 16],
            },
        )
        .unwrap();
    port.fail.store(true, Ordering::SeqCst);
    let decision = store
        .await_repin_consent(&peer(), &fp(1), RESTARTED_NONCE)
        .await;
    assert!(matches!(decision, RePinDecision::PersistFailed { .. }));
    let pin = store.get_pin(&peer()).await.unwrap();
    assert!(pin.invalidated.is_some());
    assert_eq!(pin.boot_nonce, SEED_NONCE);
    assert_eq!(
        store.pending_repins().len(),
        1,
        "the request is still pending"
    );

    // The verdict was dropped: a fresh decision, on a healthy disk, applies.
    port.fail.store(false, Ordering::SeqCst);
    store
        .record_repin_decision(
            &peer(),
            RESTARTED_NONCE,
            RepinVerdict::Approve {
                approval_id: [8; 16],
            },
        )
        .unwrap();
    assert!(matches!(
        store
            .await_repin_consent(&peer(), &fp(1), RESTARTED_NONCE)
            .await,
        RePinDecision::AcceptedByOperator { .. }
    ));
}

#[tokio::test]
async fn a_narrowing_write_failure_applies_and_degrades_until_a_write_succeeds() {
    let (store, port) = pinned().await;
    store.open_rotation_window(&peer(), &fp(2)).unwrap();
    port.fail.store(true, Ordering::SeqCst);
    assert_eq!(store.close_rotation_window(&peer()), Some(fp(1)));
    assert_eq!(store.get_pin_sync(&peer()).unwrap().fingerprint, fp(2));
    assert!(store.is_degraded());

    // A restart detection while degraded still applies in memory.
    store
        .invalidate_if_boot_nonce_differs(&peer(), RESTARTED_NONCE)
        .await
        .unwrap();
    assert!(store.get_pin_sync(&peer()).unwrap().invalidated.is_some());
    assert!(store.is_degraded());

    // The next successful write clears it and carries the whole current state.
    port.fail.store(false, Ordering::SeqCst);
    store
        .pin_first_contact(&PeerId::new("peer-b"), &fp(5), &fp(5), SEED_NONCE)
        .await
        .unwrap();
    assert!(!store.is_degraded());
    let records = port.last();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].pin.fingerprint, fp(2));
    assert!(records[0].pin.invalidated.is_some());
}

#[tokio::test]
async fn a_consumed_request_is_dropped_durably_but_the_pin_stays_invalidated() {
    let (store, port) = pinned().await;
    store
        .invalidate_if_boot_nonce_differs(&peer(), RESTARTED_NONCE)
        .await
        .unwrap();
    store
        .record_repin_decision(
            &peer(),
            RESTARTED_NONCE,
            RepinVerdict::Reject {
                reason: "no".into(),
            },
        )
        .unwrap();
    assert_eq!(port.last()[0].pending_observed, Some(RESTARTED_NONCE));
    let decision = store
        .await_repin_consent(&peer(), &fp(1), RESTARTED_NONCE)
        .await;
    assert!(matches!(decision, RePinDecision::RejectedByOperator { .. }));
    assert_eq!(
        port.count(),
        3,
        "first contact, detection, the consumed request"
    );
    let record = &port.last()[0];
    assert_eq!(record.pending_observed, None, "a reboot must not re-arm it");
    assert!(record.pin.invalidated.is_some());

    // A failing write while consuming leaves the request pending (see the next test).
}

// Planted mutation (F5): reporting the verdict before the removal is committed (the old
// `persist_narrowed` after removal) makes `decision` a rejection and drops the request.
#[tokio::test]
async fn a_consumed_request_that_cannot_be_written_stays_pending_with_no_verdict() {
    let (store, port) = pinned().await;
    store
        .invalidate_if_boot_nonce_differs(&peer(), RESTARTED_NONCE)
        .await
        .unwrap();
    store
        .record_repin_decision(
            &peer(),
            RESTARTED_NONCE,
            RepinVerdict::Reject {
                reason: "no".into(),
            },
        )
        .unwrap();
    port.fail.store(true, Ordering::SeqCst);
    let decision = store
        .await_repin_consent(&peer(), &fp(1), RESTARTED_NONCE)
        .await;
    assert!(matches!(decision, RePinDecision::PersistFailed { .. }));
    assert_eq!(store.pending_repins().len(), 1, "still pending");
    assert!(!store.is_degraded(), "durable and in-memory states agree");
    // No verdict survived: consuming again finds none.
    port.fail.store(false, Ordering::SeqCst);
    assert_eq!(
        store
            .await_repin_consent(&peer(), &fp(1), RESTARTED_NONCE)
            .await,
        RePinDecision::TimedOut
    );
}

// Planted mutation (F1): dropping the `fence()` call in `persist_narrowed`.
#[tokio::test]
async fn a_narrowing_write_failure_fences_the_durable_file_and_a_widening_one_does_not() {
    let (store, port) = pinned().await;
    store.open_rotation_window(&peer(), &fp(2)).unwrap();
    port.fail.store(true, Ordering::SeqCst);
    store.close_rotation_window(&peer());
    assert_eq!(port.fences.load(Ordering::SeqCst), 1, "retirement fenced");
    store
        .invalidate_if_boot_nonce_differs(&peer(), RESTARTED_NONCE)
        .await
        .unwrap();
    assert_eq!(port.fences.load(Ordering::SeqCst), 2, "invalidation fenced");

    let (store, port) = fixture();
    port.fail.store(true, Ordering::SeqCst);
    store
        .pin_first_contact(&peer(), &fp(1), &fp(1), SEED_NONCE)
        .await
        .unwrap_err();
    assert_eq!(port.fences.load(Ordering::SeqCst), 0, "nothing narrowed");
}

// Planted mutation (F4): recording `pending_observed` for a rotating request.
#[tokio::test]
async fn a_request_armed_during_a_rotation_window_is_not_recorded_for_rearming() {
    let (store, port) = pinned().await;
    store.open_rotation_window(&peer(), &fp(2)).unwrap();
    store
        .invalidate_if_boot_nonce_differs(&peer(), RESTARTED_NONCE)
        .await
        .unwrap();
    assert_eq!(store.pending_repins().len(), 1, "visible until restart");
    let record = &port.last()[0];
    assert!(record.pin.invalidated.is_some());
    assert_eq!(record.pending_observed, None);

    let rebooted = InMemoryTofuPinStore::new();
    rebooted.restore(record.clone()).unwrap();
    assert!(
        rebooted.pending_repins().is_empty(),
        "never approvable after restart"
    );
}

#[tokio::test]
async fn a_store_without_a_port_behaves_as_before() {
    let store = InMemoryTofuPinStore::new();
    store
        .pin_first_contact(&peer(), &fp(1), &fp(1), SEED_NONCE)
        .await
        .unwrap();
    store.open_rotation_window(&peer(), &fp(2)).unwrap();
    assert_eq!(store.close_rotation_window(&peer()), Some(fp(1)));
    assert!(!store.is_degraded());
    assert_eq!(store.records()[0].generation, 1);
}

// ---- Story 23-7 (R3 §2–3): durable floor, pre-fence, committed promotion ----

use maos_a2a_core::tofu::{DurableManifest, ManifestBlock, ManifestFloor, ManifestWriteError};
use std::collections::VecDeque;

fn manifest(version: u64, schema: u64, hash: u8) -> DurableManifest {
    DurableManifest {
        floor: ManifestFloor {
            version,
            canonical_hash: [hash; 32],
            schema,
        },
        apply_plan: vec![hash],
    }
}

/// A port that logs the order of fence/store/commit calls and scripts outcomes.
#[derive(Default)]
struct Scripted {
    events: Mutex<Vec<String>>,
    seq: AtomicUsize,
    fail_store: AtomicBool,
    commits: Mutex<VecDeque<Result<(), ManifestWriteError>>>,
    stored: Mutex<Vec<Vec<PinRecord>>>,
    floor: Mutex<Option<DurableManifest>>,
    /// A fixture that cannot record the promotion marker (a v1-style file).
    no_marker: AtomicBool,
}

impl Scripted {
    fn log(&self, event: String) {
        self.events.lock().unwrap().push(event);
    }
    fn events(&self) -> Vec<String> {
        self.events.lock().unwrap().clone()
    }
}

impl PinPersistence for Scripted {
    fn load(&self) -> Vec<PinRecord> {
        Vec::new()
    }
    fn store(&self, records: &[PinRecord]) -> Result<(), String> {
        self.store_covering(records, u64::MAX)
    }
    fn store_covering(&self, records: &[PinRecord], covers: u64) -> Result<(), String> {
        self.log(format!("store covers={covers}"));
        if self.fail_store.load(Ordering::SeqCst) {
            return Err("disk full".into());
        }
        self.stored.lock().unwrap().push(records.to_vec());
        Ok(())
    }
    fn fence(&self) -> Result<(), String> {
        self.log("fence".into());
        Ok(())
    }
    fn fence_before_narrowing(&self) -> Result<u64, String> {
        self.log("pre-fence".into());
        Ok(self.seq.fetch_add(1, Ordering::SeqCst) as u64 + 1)
    }
    fn load_manifest(&self) -> Option<DurableManifest> {
        self.floor.lock().unwrap().clone()
    }
    fn records_promotion_marker(&self) -> bool {
        !self.no_marker.load(Ordering::SeqCst)
    }
    fn commit_manifest_image(
        &self,
        records: &[PinRecord],
        next: &DurableManifest,
        covers: u64,
    ) -> Result<(), ManifestWriteError> {
        self.log(format!("commit v{} covers={covers}", next.floor.version));
        self.stored.lock().unwrap().push(records.to_vec());
        self.commits.lock().unwrap().pop_front().unwrap_or(Ok(()))
    }
}

async fn scripted() -> (Arc<InMemoryTofuPinStore>, Arc<Scripted>) {
    let port = Arc::new(Scripted::default());
    let store = Arc::new(InMemoryTofuPinStore::new().with_persistence(port.clone()));
    store
        .pin_first_contact(&peer(), &fp(1), &fp(1), SEED_NONCE)
        .await
        .unwrap();
    (store, port)
}

// Planted mutation: dropping the `pre_fence()` call before a narrowing transition.
#[tokio::test]
async fn every_narrowing_fences_before_it_applies_and_its_image_states_the_coverage() {
    let (store, port) = scripted().await;
    store.open_rotation_window(&peer(), &fp(2)).unwrap();
    assert_eq!(
        port.events(),
        ["store covers=0"],
        "first contact never fences"
    );
    store.close_rotation_window(&peer()).unwrap();
    store
        .invalidate_if_boot_nonce_differs(&peer(), RESTARTED_NONCE)
        .await
        .unwrap();
    assert_eq!(
        port.events()[1..],
        ["pre-fence", "store covers=1", "pre-fence", "store covers=2"]
    );
    // A repeated detection narrows nothing and so fences nothing.
    store
        .invalidate_if_boot_nonce_differs(&peer(), RESTARTED_NONCE)
        .await
        .unwrap();
    assert_eq!(port.events().len(), 5);
}

// Planted mutation: marking `promoted` when the in-memory promotion happens.
#[tokio::test]
async fn a_promotion_is_committed_only_after_a_complete_write() {
    let (store, port) = scripted().await;
    store.open_rotation_window(&peer(), &fp(2)).unwrap();
    port.fail_store.store(true, Ordering::SeqCst);
    store.close_rotation_window(&peer()).unwrap();
    let view = store.pin_view(&peer()).unwrap();
    assert_eq!(view.pin.fingerprint, fp(2), "the live view narrows");
    assert!(!view.promoted, "but no durable promotion is reported");
    assert!(store.is_degraded());
    // The marker rides in every later image and becomes committed with the first complete one.
    assert!(store.records()[0].promoted);
    port.fail_store.store(false, Ordering::SeqCst);
    store.flush().unwrap();
    assert!(store.pin_view(&peer()).unwrap().promoted);
    assert!(port.stored.lock().unwrap().last().unwrap()[0].promoted);
    assert!(store.has_committed_promotion(&peer()));
    assert!(!store.is_degraded());
}

#[tokio::test]
async fn a_fingerprint_changing_repin_clears_the_marker_and_a_nonce_only_one_keeps_it() {
    let (store, _port) = scripted().await;
    store.open_rotation_window(&peer(), &fp(2)).unwrap();
    store.close_rotation_window(&peer()).unwrap();
    assert!(store.pin_view(&peer()).unwrap().promoted);
    // Approve a re-pin that keeps the (promoted) fingerprint: still promoted.
    store
        .invalidate_if_boot_nonce_differs(&peer(), RESTARTED_NONCE)
        .await
        .unwrap();
    store
        .record_repin_decision(
            &peer(),
            RESTARTED_NONCE,
            RepinVerdict::Approve {
                approval_id: [7; 16],
            },
        )
        .unwrap();
    store
        .await_repin_consent(&peer(), &fp(2), RESTARTED_NONCE)
        .await;
    let view = store.pin_view(&peer()).unwrap();
    assert!(view.promoted && view.pin.fingerprint == fp(2));

    // Approve with a different fingerprint: a re-pair clears it.
    store
        .invalidate_if_boot_nonce_differs(&peer(), RESTARTED_NONCE + 1)
        .await
        .unwrap();
    store
        .record_repin_decision(
            &peer(),
            RESTARTED_NONCE + 1,
            RepinVerdict::Approve {
                approval_id: [8; 16],
            },
        )
        .unwrap();
    store
        .await_repin_consent(&peer(), &fp(3), RESTARTED_NONCE + 1)
        .await;
    let view = store.pin_view(&peer()).unwrap();
    assert_eq!(view.pin.fingerprint, fp(3));
    assert!(!view.promoted);
    assert!(!store.records()[0].promoted);
}

#[tokio::test]
async fn a_restored_marker_is_committed_and_the_view_is_one_entry() {
    let (store, port) = pinned().await;
    store.open_rotation_window(&peer(), &fp(2)).unwrap();
    store.close_rotation_window(&peer()).unwrap();
    let saved = port.last();
    assert!(saved[0].promoted);
    let rebooted = InMemoryTofuPinStore::new();
    rebooted.restore(saved[0].clone()).unwrap();
    let view = rebooted.pin_view(&peer()).unwrap();
    assert!(view.promoted && view.next.is_none() && view.window_instance.is_none());
    // Windows are never restored, and a window instance is per open.
    rebooted.open_rotation_window(&peer(), &fp(3)).unwrap();
    let first = rebooted.pin_view(&peer()).unwrap().window_instance.unwrap();
    rebooted.abort_rotation_window(&peer());
    rebooted.open_rotation_window(&peer(), &fp(3)).unwrap();
    let second = rebooted.pin_view(&peer()).unwrap().window_instance.unwrap();
    assert_ne!(first, second);
    assert_eq!(
        rebooted.close_rotation_window_if_instance(&peer(), &fp(3), first),
        None,
        "a stale closer for the superseded instance cannot promote"
    );
    assert_eq!(
        rebooted.close_rotation_window_if_instance(&peer(), &fp(3), second),
        Some(fp(2))
    );
}

#[tokio::test]
async fn a_port_without_manifest_support_blocks_the_commit() {
    let (store, _port) = pinned().await;
    assert_eq!(
        store.commit_manifest(&manifest(1, 1, 1)),
        Err(ManifestWriteError::Blocked(ManifestBlock::Unsupported))
    );
    assert_eq!(store.durable_manifest(), None);
}

#[tokio::test]
async fn a_commit_writes_the_whole_record_set_and_admits_the_floor_after_success() {
    let (store, port) = scripted().await;
    store.open_rotation_window(&peer(), &fp(2)).unwrap();
    store.close_rotation_window(&peer()).unwrap();
    let next = manifest(4, 2, 7);
    store.commit_manifest(&next).unwrap();
    assert_eq!(store.durable_manifest(), Some(next.clone()));
    assert_eq!(store.uncertain_manifest(), None);
    assert_eq!(port.events().last().unwrap(), "commit v4 covers=1");
    let image = port.stored.lock().unwrap().last().unwrap().clone();
    assert_eq!(image.len(), 1);
    assert!(
        image[0].promoted,
        "the image is the actual whole record set"
    );
    // Lower version, schema downgrade and an equal-version fork never reach the port.
    let before = port.events().len();
    let conflict = Err(ManifestWriteError::Blocked(ManifestBlock::FloorConflict));
    assert_eq!(store.commit_manifest(&manifest(3, 2, 7)), conflict);
    assert_eq!(store.commit_manifest(&manifest(9, 1, 7)), conflict);
    assert_eq!(store.commit_manifest(&manifest(4, 2, 8)), conflict);
    assert_eq!(port.events().len(), before);
    assert_eq!(
        store.commit_manifest(&manifest(0, 2, 1)),
        Err(ManifestWriteError::Blocked(ManifestBlock::InvalidManifest))
    );
}

#[tokio::test]
async fn an_uncertain_commit_is_a_constraint_not_a_floor_and_only_the_same_artifact_retries() {
    let (store, port) = scripted().await;
    let attempted = manifest(2, 1, 1);
    port.commits
        .lock()
        .unwrap()
        .push_back(Err(ManifestWriteError::OutcomeUncertain("dir sync".into())));
    assert_eq!(
        store.commit_manifest(&attempted),
        Err(ManifestWriteError::OutcomeUncertain("dir sync".into()))
    );
    assert_eq!(store.durable_manifest(), None, "never an admitted floor");
    assert_eq!(store.uncertain_manifest(), Some(attempted.clone()));
    let events = port.events().len();
    assert_eq!(
        store.commit_manifest(&manifest(3, 1, 2)),
        Err(ManifestWriteError::Blocked(
            ManifestBlock::UncertainWritePending
        )),
        "an intermediate or alternate candidate is not admitted"
    );
    assert_eq!(port.events().len(), events, "and never reaches the port");
    store.commit_manifest(&attempted).unwrap();
    assert_eq!(store.durable_manifest(), Some(attempted));
    assert_eq!(store.uncertain_manifest(), None);
}

#[tokio::test]
async fn durable_but_cleanup_failed_is_not_rolled_back_and_keeps_promotions_uncommitted() {
    let (store, port) = scripted().await;
    store.open_rotation_window(&peer(), &fp(2)).unwrap();
    port.fail_store.store(true, Ordering::SeqCst);
    store.close_rotation_window(&peer()).unwrap();
    let next = manifest(2, 1, 1);
    port.commits
        .lock()
        .unwrap()
        .push_back(Err(ManifestWriteError::DurableCleanupFailed(
            "fence".into(),
        )));
    assert_eq!(
        store.commit_manifest(&next),
        Err(ManifestWriteError::DurableCleanupFailed("fence".into()))
    );
    assert_eq!(
        store.durable_manifest(),
        Some(next.clone()),
        "the floor stays advanced"
    );
    assert!(store.is_degraded());
    assert!(
        !store.pin_view(&peer()).unwrap().promoted,
        "no durable promotion while the fence outcome is unresolved"
    );
    // Retrying the same artifact is the idempotent covering cleanup.
    store.commit_manifest(&next).unwrap();
    assert!(!store.is_degraded());
    assert!(store.pin_view(&peer()).unwrap().promoted);
}

#[tokio::test]
async fn not_published_changes_nothing() {
    let (store, port) = scripted().await;
    port.commits
        .lock()
        .unwrap()
        .push_back(Err(ManifestWriteError::NotPublished("rename".into())));
    assert!(matches!(
        store.commit_manifest(&manifest(2, 1, 1)),
        Err(ManifestWriteError::NotPublished(_))
    ));
    assert_eq!(store.durable_manifest(), None);
    assert_eq!(store.uncertain_manifest(), None);
    store.commit_manifest(&manifest(2, 1, 1)).unwrap();
}

#[tokio::test]
async fn a_port_floor_is_adopted_at_construction() {
    let port = Arc::new(Scripted::default());
    *port.floor.lock().unwrap() = Some(manifest(6, 2, 3));
    let store = InMemoryTofuPinStore::new().with_persistence(port);
    assert_eq!(store.durable_manifest(), Some(manifest(6, 2, 3)));
    assert_eq!(
        store.commit_manifest(&manifest(5, 2, 9)),
        Err(ManifestWriteError::Blocked(ManifestBlock::FloorConflict))
    );
}

#[tokio::test]
async fn a_port_that_cannot_record_markers_never_commits_a_promotion() {
    // `Recording` is a v1-style port: it keeps the default `records_promotion_marker`.
    let (store, _port) = pinned().await;
    store.open_rotation_window(&peer(), &fp(2)).unwrap();
    store.close_rotation_window(&peer()).unwrap();
    assert!(!store.has_committed_promotion(&peer()));
    assert!(!store.pin_view(&peer()).unwrap().promoted);
    assert!(
        store.records()[0].promoted,
        "the marker still rides in the image"
    );
    store.flush().unwrap();
    assert!(
        !store.has_committed_promotion(&peer()),
        "a complete write that cannot hold the marker is not a commit"
    );
}

#[tokio::test]
async fn a_manifest_image_commits_promotions_even_for_a_port_that_stores_no_marker() {
    let (store, port) = scripted().await;
    port.no_marker.store(true, Ordering::SeqCst);
    store.open_rotation_window(&peer(), &fp(2)).unwrap();
    store.close_rotation_window(&peer()).unwrap();
    assert!(!store.has_committed_promotion(&peer()));
    store.commit_manifest(&manifest(2, 1, 1)).unwrap();
    assert!(store.has_committed_promotion(&peer()));
    // With a durable floor held, later complete stores are marker-bearing.
    store.open_rotation_window(&peer(), &fp(3)).unwrap();
    store.close_rotation_window(&peer()).unwrap();
    assert!(store.has_committed_promotion(&peer()));
}

#[tokio::test]
async fn a_new_fingerprint_clears_the_previous_committed_marker_atomically() {
    let (store, port) = scripted().await;
    store.open_rotation_window(&peer(), &fp(2)).unwrap();
    store.close_rotation_window(&peer()).unwrap();
    assert!(store.has_committed_promotion(&peer()));
    store.open_rotation_window(&peer(), &fp(3)).unwrap();
    port.fail_store.store(true, Ordering::SeqCst);
    store.close_rotation_window(&peer()).unwrap();
    let view = store.pin_view(&peer()).unwrap();
    assert_eq!(view.pin.fingerprint, fp(3));
    assert!(
        !view.promoted && !store.has_committed_promotion(&peer()),
        "the previous promotion's marker does not vouch for the new fingerprint"
    );
    assert!(
        store.records()[0].promoted,
        "the pending marker rides in the next image"
    );
}

#[tokio::test]
async fn every_pin_write_is_refused_while_a_manifest_outcome_is_uncertain() {
    let (store, port) = scripted().await;
    store.open_rotation_window(&peer(), &fp(2)).unwrap();
    let attempted = manifest(2, 1, 1);
    port.commits
        .lock()
        .unwrap()
        .push_back(Err(ManifestWriteError::OutcomeUncertain("dir sync".into())));
    assert!(store.commit_manifest(&attempted).is_err());
    let events = port.events().len();
    let other = PeerId::new("peer-b");
    let before = store.records();

    assert!(store.open_rotation_window(&peer(), &fp(2)).is_err());
    assert_eq!(store.close_rotation_window(&peer()), None);
    assert_eq!(store.close_rotation_window_if(&peer(), &fp(2)), None);
    assert_eq!(store.abort_rotation_window(&peer()), None);
    assert_eq!(
        store.rotation_next(&peer()),
        Some(fp(2)),
        "the window is untouched"
    );
    assert!(store
        .invalidate_for_restart(&peer(), SEED_NONCE)
        .await
        .is_err());
    assert!(store
        .invalidate_if_boot_nonce_differs(&peer(), RESTARTED_NONCE)
        .await
        .is_err());
    assert!(store
        .pin_first_contact(&other, &fp(5), &fp(5), SEED_NONCE)
        .await
        .is_err());
    assert!(store.flush().is_err());
    assert!(store.restore(before[0].clone()).is_err());
    assert!(store.get_pin_sync(&other).is_none());
    let pin = store.get_pin_sync(&peer()).unwrap();
    assert!(pin.invalidated.is_none() && pin.fingerprint == fp(1));
    assert_eq!(store.records(), before, "no stale mutation");
    assert_eq!(port.events().len(), events, "and nothing reached the port");

    // The identical artifact resolves the uncertainty; writes resume.
    store.commit_manifest(&attempted).unwrap();
    assert_eq!(store.close_rotation_window(&peer()), Some(fp(1)));
}

#[tokio::test]
async fn consent_helpers_are_refused_while_a_manifest_outcome_is_uncertain() {
    let (store, port) = scripted().await;
    store
        .invalidate_if_boot_nonce_differs(&peer(), RESTARTED_NONCE)
        .await
        .unwrap();
    let approve = RepinVerdict::Approve {
        approval_id: [7; 16],
    };
    store
        .record_repin_decision(&peer(), RESTARTED_NONCE, approve.clone())
        .unwrap();
    let attempted = manifest(2, 1, 1);
    port.commits
        .lock()
        .unwrap()
        .push_back(Err(ManifestWriteError::OutcomeUncertain("dir sync".into())));
    assert!(store.commit_manifest(&attempted).is_err());
    let events = port.events().len();

    assert!(store
        .record_repin_decision(&peer(), RESTARTED_NONCE, approve)
        .is_err());
    assert!(
        !store.withdraw_repin_decision(&peer()),
        "the verdict stands"
    );
    assert!(matches!(
        store
            .await_repin_consent(&peer(), &fp(1), RESTARTED_NONCE)
            .await,
        RePinDecision::PersistFailed { .. }
    ));
    assert!(store.get_pin_sync(&peer()).unwrap().invalidated.is_some());
    assert_eq!(store.pending_repins().len(), 1, "the request stays pending");
    assert_eq!(port.events().len(), events);

    store.commit_manifest(&attempted).unwrap();
    assert!(matches!(
        store
            .await_repin_consent(&peer(), &fp(1), RESTARTED_NONCE)
            .await,
        RePinDecision::AcceptedByOperator { .. }
    ));
}
