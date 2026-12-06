//! Story 23.7 / AC8 — the serialized pin-file writer under real threads, and the
//! crash-residual of a commit that fails after its pre-fence.
//!
//! Everything here goes through the public `FilePinStore` on a real directory. Threads are
//! released together by a `Barrier`; no test asserts elapsed time and every loop ends on a
//! flag set by a bounded operation. A "crash" is dropping the store with no clean-up and
//! reopening the path, exactly what the next process start sees.

use maos_a2a_core::identity::{PeerCertFingerprint, PeerId};
use maos_a2a_core::tofu::{
    DurableManifest, ManifestBlock, ManifestFloor, ManifestWriteError, PinPersistence, PinRecord,
    TofuPin,
};
use maos_persistence::{FilePinStore, PinBacking, PinFileError, PIN_FILE_NAME};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;

fn fp(seed: u8) -> PeerCertFingerprint {
    PeerCertFingerprint::from_cert_der(&[seed; 8])
}

fn record(peer: &str, seed: u8) -> PinRecord {
    PinRecord {
        pin: TofuPin {
            peer: PeerId::new(peer),
            fingerprint: fp(seed),
            boot_nonce: 7,
            pinned_at_ns: 0,
            invalidated: None,
            repin_approval_id: None,
        },
        anchor: (fp(seed), 7),
        generation: 0,
        pending_observed: None,
        promoted: false,
    }
}

fn manifest(version: u64, hash: u8) -> DurableManifest {
    DurableManifest {
        floor: ManifestFloor {
            version,
            canonical_hash: [hash; 32],
            schema: 2,
        },
        apply_plan: vec![hash, 1, 2, 3],
    }
}

fn path_in(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join(PIN_FILE_NAME)
}

fn lock_len(path: &Path) -> u64 {
    let mut name = path.file_name().unwrap().to_os_string();
    name.push(".lock");
    fs::metadata(path.with_file_name(name)).unwrap().len()
}

fn temps_in(dir: &Path) -> usize {
    fs::read_dir(dir)
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp")
        })
        .count()
}

// Fails if the floor monotonicity check runs outside the one writer lock or is skipped:
// two commits of the same version with different bodies would both be admitted, and the
// durable file would hold whichever renamed last while the loser was told it succeeded.
#[test]
fn racing_commits_of_one_version_admit_exactly_one_and_leave_one_complete_image() {
    const WRITERS: usize = 8;
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let store = Arc::new(FilePinStore::open(&path).unwrap());
    let start = Arc::new(Barrier::new(WRITERS));
    let handles: Vec<_> = (0..WRITERS)
        .map(|n| {
            let store = Arc::clone(&store);
            let start = Arc::clone(&start);
            thread::spawn(move || {
                let hash = n as u8 + 1;
                start.wait();
                let result = store.commit_manifest_image(
                    &[record("peer-a", hash)],
                    &manifest(2, hash),
                    u64::MAX,
                );
                (hash, result)
            })
        })
        .collect();
    let results: Vec<(u8, Result<(), ManifestWriteError>)> = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect();
    let winners: Vec<u8> = results
        .iter()
        .filter(|(_, result)| result.is_ok())
        .map(|(hash, _)| *hash)
        .collect();
    assert_eq!(winners.len(), 1, "exactly one commit wins: {results:?}");
    for (hash, result) in &results {
        if *hash != winners[0] {
            assert_eq!(
                *result,
                Err(ManifestWriteError::Blocked(ManifestBlock::FloorConflict)),
                "the loser {hash} is told it conflicted, never that it succeeded"
            );
        }
    }
    drop(store);
    assert_eq!(temps_in(dir.path()), 0);
    // The reopened file is the winner's complete image: its floor, its plan and its pins.
    let reopened = FilePinStore::open(&path).unwrap();
    assert_eq!(reopened.backing(), PinBacking::V2);
    assert_eq!(reopened.load_manifest(), Some(manifest(2, winners[0])));
    assert_eq!(reopened.load(), vec![record("peer-a", winners[0])]);
}

// Fails if an ordinary write renders its image without the writer's current floor (it would
// silently downgrade a version-2 file to version 1 and erase the floor), or if a reader could
// ever observe a torn image. The ordinary writer runs until the commit finished and then once
// more, so the "write after the floor advanced" case is exercised in every interleaving.
#[test]
fn ordinary_writes_racing_a_floor_commit_never_drop_the_floor_or_expose_a_torn_image() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let store = Arc::new(FilePinStore::open(&path).unwrap());
    store.store(&[record("peer-a", 1)]).unwrap();
    let committed = Arc::new(AtomicBool::new(false));
    let start = Arc::new(Barrier::new(3));

    let committer = {
        let (store, committed, start) = (
            Arc::clone(&store),
            Arc::clone(&committed),
            Arc::clone(&start),
        );
        thread::spawn(move || {
            start.wait();
            let result =
                store.commit_manifest_image(&[record("peer-a", 1)], &manifest(2, 2), u64::MAX);
            committed.store(true, Ordering::SeqCst);
            result
        })
    };
    let ordinary = {
        let (store, committed, start) = (
            Arc::clone(&store),
            Arc::clone(&committed),
            Arc::clone(&start),
        );
        thread::spawn(move || {
            start.wait();
            while !committed.load(Ordering::SeqCst) {
                store.store(&[record("peer-a", 1)]).unwrap();
                thread::yield_now();
            }
            // Strictly after the floor advanced.
            store.store(&[record("peer-a", 1)]).unwrap();
        })
    };
    let reader = {
        let (committed, start, path) = (Arc::clone(&committed), Arc::clone(&start), path.clone());
        thread::spawn(move || {
            start.wait();
            let mut seen_floor = false;
            loop {
                // Sampled BEFORE the read: a read after the flag is a read after the rename.
                let after_commit = committed.load(Ordering::SeqCst);
                let bytes = fs::read(&path).unwrap();
                let doc: Value = serde_json::from_slice(&bytes)
                    .expect("every image a reader can observe is complete JSON");
                match doc["version"].as_u64().unwrap() {
                    1 => assert!(
                        !seen_floor,
                        "the floor image was replaced by a version 1 file"
                    ),
                    2 => {
                        assert!(doc["floor"].is_object());
                        seen_floor = true;
                    }
                    other => panic!("unexpected version {other}"),
                }
                if after_commit {
                    assert!(seen_floor, "a read after the commit must see the floor");
                    break;
                }
            }
        })
    };
    assert_eq!(committer.join().unwrap(), Ok(()));
    ordinary.join().unwrap();
    reader.join().unwrap();
    drop(store);
    let reopened = FilePinStore::open(&path).unwrap();
    assert_eq!(reopened.backing(), PinBacking::V2);
    assert_eq!(reopened.load_manifest(), Some(manifest(2, 2)));
}

// Fails if concurrent narrowings can receive the same sequence number (a later image would
// then claim to cover a narrowing it never reflected) or if the fence clears before the image
// that covers the HIGHEST sequence.
#[test]
fn concurrent_narrowings_get_distinct_sequences_and_only_the_highest_covering_image_clears() {
    const NARROWERS: usize = 6;
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let store = Arc::new(FilePinStore::open(&path).unwrap());
    let start = Arc::new(Barrier::new(NARROWERS));
    let handles: Vec<_> = (0..NARROWERS)
        .map(|_| {
            let store = Arc::clone(&store);
            let start = Arc::clone(&start);
            thread::spawn(move || {
                start.wait();
                store.fence_before_narrowing().unwrap()
            })
        })
        .collect();
    let mut sequences: Vec<u64> = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect();
    sequences.sort_unstable();
    assert_eq!(sequences, (1..=NARROWERS as u64).collect::<Vec<_>>());
    assert!(
        lock_len(&path) > 0,
        "every narrowing is fenced before it applies"
    );

    // An image that misses the last narrowing is durable but must keep the fence.
    assert!(store
        .store_covering(&[record("peer-a", 1)], NARROWERS as u64 - 1)
        .is_err());
    assert!(lock_len(&path) > 0);
    // A crash here reopens fenced.
    drop(store);
    assert!(matches!(
        FilePinStore::open(&path).unwrap_err(),
        PinFileError::Fenced { .. }
    ));
    fs::write(dir.path().join(format!("{PIN_FILE_NAME}.lock")), b"").unwrap();

    // The same sequence continues per process; a covering image clears for real.
    let store = FilePinStore::open(&path).unwrap();
    assert_eq!(store.fence_before_narrowing().unwrap(), 1);
    store.store_covering(&[record("peer-a", 1)], 1).unwrap();
    assert_eq!(lock_len(&path), 0);
    drop(store);
    FilePinStore::open(&path).unwrap();
}

// ── a commit that fails after its pre-fence, observed across a crash ────────────────────

/// Removes write permission from `dir`, runs `attempt`, restores it. `None` on a privileged
/// runner where permissions cannot inject the failure (the same skip the 21-3 tests use).
#[cfg(unix)]
fn with_unwritable_directory<T>(dir: &Path, attempt: impl FnOnce() -> T) -> Option<T> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o500)).unwrap();
    let writable_anyway = fs::File::create(dir.join("probe")).is_ok();
    let outcome = attempt();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    (!writable_anyway).then_some(outcome)
}

// Fails if a failed commit drops a fence that a EARLIER narrowing still owes: the prior image
// still names the retired pin, so a crash after this failure must reopen fenced.
#[cfg(unix)]
#[test]
fn a_commit_that_fails_after_the_pre_fence_keeps_an_owed_fence_across_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let store = FilePinStore::open(&path).unwrap();
    store
        .commit_manifest_image(&[record("peer-a", 1)], &manifest(2, 2), u64::MAX)
        .unwrap();
    let prior = fs::read(&path).unwrap();
    assert_eq!(store.fence_before_narrowing().unwrap(), 1);

    let Some(result) = with_unwritable_directory(dir.path(), || {
        store.commit_manifest_image(&[record("peer-a", 1)], &manifest(3, 3), u64::MAX)
    }) else {
        return; // privileged runner
    };
    assert!(
        matches!(result, Err(ManifestWriteError::NotPublished(_))),
        "{result:?}"
    );
    assert_eq!(
        fs::read(&path).unwrap(),
        prior,
        "the prior image stands, untorn"
    );
    assert_eq!(temps_in(dir.path()), 0);
    assert!(lock_len(&path) > 0, "the owed narrowing keeps the fence");
    // Crash: no clean-up runs.
    drop(store);
    assert!(matches!(
        FilePinStore::open(&path).unwrap_err(),
        PinFileError::Fenced { .. }
    ));
}

// Fails if a failed commit leaves the fence it raised ITSELF: the file was never touched, so
// the restart must be able to open it and the exact retry must then succeed.
#[cfg(unix)]
#[test]
fn a_commit_that_fails_after_raising_its_own_pre_fence_leaves_no_residual_across_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let store = FilePinStore::open(&path).unwrap();
    store
        .commit_manifest_image(&[record("peer-a", 1)], &manifest(2, 2), u64::MAX)
        .unwrap();
    let prior = fs::read(&path).unwrap();

    let Some(result) = with_unwritable_directory(dir.path(), || {
        store.commit_manifest_image(&[record("peer-a", 1)], &manifest(3, 3), u64::MAX)
    }) else {
        return; // privileged runner
    };
    assert!(
        matches!(result, Err(ManifestWriteError::NotPublished(_))),
        "{result:?}"
    );
    assert_eq!(fs::read(&path).unwrap(), prior);
    assert_eq!(temps_in(dir.path()), 0);
    assert_eq!(lock_len(&path), 0, "the attempt's own fence is dropped");
    // Crash: the reopened file is the prior floor, and the retry then advances it.
    drop(store);
    let reopened = FilePinStore::open(&path).unwrap();
    assert_eq!(reopened.load_manifest(), Some(manifest(2, 2)));
    reopened
        .commit_manifest_image(&[record("peer-a", 1)], &manifest(3, 3), u64::MAX)
        .unwrap();
    drop(reopened);
    assert_eq!(
        FilePinStore::open(&path).unwrap().load_manifest(),
        Some(manifest(3, 3))
    );
}
