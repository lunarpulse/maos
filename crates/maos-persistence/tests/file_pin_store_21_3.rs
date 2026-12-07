//! Story 21-3 / AC1.a — `FilePinStore`: strict versioned schema, atomic write,
//! single writer. Fixtures are synthetic: hand-written JSON and made-up digests.

use maos_a2a_core::identity::{PeerCertFingerprint, PeerId};
use maos_a2a_core::tofu::{Invalidated, PinPersistence, PinRecord, TofuPin};
use maos_persistence::{FilePinStore, PinFileError, PIN_FILE_NAME};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

fn fp(seed: u8) -> PeerCertFingerprint {
    PeerCertFingerprint::from_cert_der(&[seed; 8])
}

fn record(peer: &str, seed: u8) -> PinRecord {
    PinRecord {
        pin: TofuPin {
            peer: PeerId::new(peer),
            fingerprint: fp(seed),
            boot_nonce: u64::MAX,
            pinned_at_ns: 0,
            invalidated: None,
            repin_approval_id: None,
        },
        anchor: (fp(1), 7),
        generation: 2,
        pending_observed: None,
        promoted: false,
    }
}

fn path_in(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join(PIN_FILE_NAME)
}

fn row(peer: &str) -> Value {
    json!({
        "peer": peer,
        "fingerprint": fp(1).wire(),
        "boot_nonce": "7",
        "invalidated": null,
        "repin_approval_id": null,
        "anchor_fingerprint": fp(1).wire(),
        "anchor_boot_nonce": "7",
        "generation": 0,
        "pending_observed_boot_nonce": null,
    })
}

fn doc(version: u64, pins: Vec<Value>) -> Value {
    json!({"version": version, "pins": pins})
}

fn refusal(body: &Value) -> PinFileError {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    fs::write(&path, serde_json::to_vec(body).unwrap()).unwrap();
    FilePinStore::open(&path).unwrap_err()
}

fn malformed_field(mutate: impl FnOnce(&mut Value)) -> &'static str {
    let mut pin = row("peer-a");
    mutate(&mut pin);
    match refusal(&doc(1, vec![pin])) {
        PinFileError::Malformed { peer, field, .. } => {
            assert_eq!(peer, "peer-a");
            field
        }
        other => panic!("expected Malformed, got {other:?}"),
    }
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

#[test]
fn round_trips_every_durable_field() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let mut restarted = record("peer-b", 2);
    restarted.pin.invalidated = Some(Invalidated::SpiritRestarted {
        prior_boot_nonce: 41,
    });
    restarted.pin.repin_approval_id = Some([0xAB; 16]);
    restarted.pending_observed = Some(u64::MAX - 1);
    let mut manual = record("peer-c", 3);
    manual.pin.invalidated = Some(Invalidated::Manual);
    let records = vec![record("peer-a", 1), restarted, manual];

    let store = FilePinStore::open(&path).unwrap();
    store.store(&records).unwrap();
    drop(store);
    assert_eq!(FilePinStore::open(&path).unwrap().load(), records);
}

#[test]
fn missing_file_is_an_empty_record_set() {
    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("not-yet").join(PIN_FILE_NAME);
    assert!(FilePinStore::open(&nested).unwrap().load().is_empty());
}

#[cfg(unix)]
#[test]
fn the_file_is_mode_0600() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    FilePinStore::open(&path)
        .unwrap()
        .store(&[record("peer-a", 1)])
        .unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn unknown_fields_versions_and_malformed_json_are_typed_refusals() {
    let mut extra_top = doc(1, vec![row("peer-a")]);
    extra_top["surprise"] = json!(true);
    assert!(matches!(refusal(&extra_top), PinFileError::Schema { .. }));

    let mut extra_row = row("peer-a");
    extra_row["next_fingerprint"] = json!(fp(9).wire());
    assert!(matches!(
        refusal(&doc(1, vec![extra_row])),
        PinFileError::Schema { .. }
    ));

    assert!(matches!(
        refusal(&doc(3, vec![row("peer-a")])),
        PinFileError::Version { found: 3, .. }
    ));
    assert!(matches!(
        refusal(&json!({"pins": []})),
        PinFileError::Schema { .. }
    ));

    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    fs::write(&path, b"{not json").unwrap();
    assert!(matches!(
        FilePinStore::open(&path).unwrap_err(),
        PinFileError::Schema { .. }
    ));
}

#[test]
fn a_duplicate_peer_is_refused() {
    let error = refusal(&doc(1, vec![row("peer-a"), row("peer-a")]));
    assert!(matches!(error, PinFileError::DuplicatePeer { ref peer, .. } if peer == "peer-a"));
}

#[test]
fn a_duplicated_key_is_refused_not_last_wins_and_the_diagnostic_is_value_free() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let good = serde_json::to_string(&doc(1, vec![row("peer-a")])).unwrap();
    let planted = fp(9).wire();
    let body = good.replacen(
        "\"peer\":\"peer-a\"",
        &format!("\"fingerprint\":\"{planted}\",\"peer\":\"peer-a\""),
        1,
    );
    assert_ne!(body, good, "the duplicate key was planted");
    fs::write(&path, body).unwrap();
    let error = FilePinStore::open(&path).unwrap_err();
    assert!(matches!(error, PinFileError::Schema { .. }), "{error:?}");
    assert!(!error.to_string().contains(&fp(9).hex), "{error}");
}

#[test]
fn malformed_fingerprints_are_refused() {
    let upper = fp(1).wire().to_uppercase().replace("SHA256", "sha256");
    for bad in [
        "".to_string(),
        "deadbeef".to_string(),
        "sha256:xyz".to_string(),
        format!("sha1:{}", fp(1).hex),
        upper,
    ] {
        assert_eq!(
            malformed_field(|pin| pin["fingerprint"] = json!(bad)),
            "fingerprint",
            "{bad}"
        );
    }
    assert_eq!(
        malformed_field(|pin| pin["anchor_fingerprint"] = json!("sha256:00")),
        "anchor_fingerprint"
    );
}

#[test]
fn non_decimal_or_non_canonical_nonces_are_refused() {
    for bad in [
        "",
        "0x10",
        "+5",
        "-1",
        "007",
        " 7",
        "7 ",
        "18446744073709551616",
    ] {
        assert_eq!(
            malformed_field(|pin| pin["boot_nonce"] = json!(bad)),
            "boot_nonce",
            "{bad:?}"
        );
    }
    assert_eq!(
        malformed_field(|pin| pin["anchor_boot_nonce"] = json!("1e3")),
        "anchor_boot_nonce"
    );
    // A JSON number is not a decimal string: it is a schema refusal.
    let mut numeric = row("peer-a");
    numeric["boot_nonce"] = json!(7);
    assert!(matches!(
        refusal(&doc(1, vec![numeric])),
        PinFileError::Schema { .. }
    ));
}

#[test]
fn inconsistent_invalidation_state_is_refused() {
    assert_eq!(
        malformed_field(|pin| {
            pin["invalidated"] = json!({"reason": "bogus", "prior_boot_nonce": null})
        }),
        "invalidated"
    );
    assert_eq!(
        malformed_field(|pin| {
            pin["invalidated"] = json!({"reason": "spirit_restarted", "prior_boot_nonce": null})
        }),
        "invalidated"
    );
    // A pending request without an invalidated pin names nothing to consent to.
    assert_eq!(
        malformed_field(|pin| pin["pending_observed_boot_nonce"] = json!("9")),
        "pending_observed_boot_nonce"
    );
    assert_eq!(
        malformed_field(|pin| pin["repin_approval_id"] = json!("AB")),
        "repin_approval_id"
    );
}

#[test]
fn a_second_opener_is_refused_until_the_first_drops() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let first = FilePinStore::open(&path).unwrap();
    assert!(matches!(
        FilePinStore::open(&path).unwrap_err(),
        PinFileError::Held { .. }
    ));
    drop(first);
    FilePinStore::open(&path).unwrap();
}

#[test]
fn a_failed_write_leaves_no_temp_behind() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let store = FilePinStore::open(&path).unwrap();
    // The rename over a non-empty directory fails after the temp was created.
    fs::create_dir(&path).unwrap();
    fs::write(path.join("keep"), b"x").unwrap();
    assert!(store.store(&[record("peer-a", 1)]).is_err());
    assert_eq!(fs::read(path.join("keep")).unwrap(), b"x");
    assert_eq!(temps_in(dir.path()), 0);
}

#[cfg(unix)]
#[test]
fn a_failed_write_leaves_the_prior_file_valid() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let store = FilePinStore::open(&path).unwrap();
    let prior = vec![record("peer-a", 1)];
    store.store(&prior).unwrap();
    let before = fs::read(&path).unwrap();

    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500)).unwrap();
    let writable_anyway = fs::File::create(dir.path().join("probe")).is_ok();
    let result = store.store(&[record("peer-b", 2)]);
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    if writable_anyway {
        return; // privileged runner: permissions cannot inject the failure
    }
    assert!(result.is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(temps_in(dir.path()), 0);
    drop(store);
    assert_eq!(FilePinStore::open(&path).unwrap().load(), prior);
}

// Planted mutation (F6): dropping the positional-array check accepts the 9-element row.
#[test]
fn positional_arrays_are_not_schema_1() {
    let positional_row = json!([
        "peer-a",
        fp(1).wire(),
        "7",
        null,
        null,
        fp(1).wire(),
        "7",
        0,
        null
    ]);
    for body in [
        json!([1, []]),
        doc(1, vec![positional_row]),
        doc(
            1,
            vec![{
                let mut pin = row("peer-a");
                pin["invalidated"] = json!(["manual", null]);
                pin
            }],
        ),
    ] {
        assert!(
            matches!(refusal(&body), PinFileError::Schema { .. }),
            "{body}"
        );
    }
}

#[cfg(unix)]
#[test]
fn the_data_file_is_opened_nofollow_and_a_fifo_never_blocks() {
    // Planted mutation (F3): reading the pin file by path follows the link / blocks on the FIFO.
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("real.json");
    fs::write(
        &target,
        serde_json::to_vec(&doc(1, vec![row("peer-a")])).unwrap(),
    )
    .unwrap();
    let path = path_in(&dir);
    std::os::unix::fs::symlink(&target, &path).unwrap();
    assert!(matches!(
        FilePinStore::open(&path).unwrap_err(),
        PinFileError::Io { .. }
    ));

    fs::remove_file(&path).unwrap();
    let made = std::process::Command::new("mkfifo").arg(&path).status();
    if made.is_ok_and(|status| status.success()) {
        assert!(matches!(
            FilePinStore::open(&path).unwrap_err(),
            PinFileError::Io { .. }
        ));
    }
}

#[test]
fn a_fence_is_refused_at_open_and_lifted_only_by_a_successful_write() {
    // Planted mutation (F1): `open` ignoring a non-empty lock/fence file.
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let store = FilePinStore::open(&path).unwrap();
    store.store(&[record("peer-a", 1)]).unwrap();
    store.fence().unwrap();
    drop(store);
    assert!(matches!(
        FilePinStore::open(&path).unwrap_err(),
        PinFileError::Fenced { .. }
    ));

    // The operator empties the fence file; a later good write also lifts a fence.
    fs::write(dir.path().join(format!("{PIN_FILE_NAME}.lock")), b"").unwrap();
    let store = FilePinStore::open(&path).unwrap();
    store.fence().unwrap();
    store.store(&[record("peer-a", 1)]).unwrap();
    drop(store);
    FilePinStore::open(&path).unwrap();
}

// F1 end to end: a rotation retires fingerprint A in memory, the pin-file write fails, and
// the restart must not load the old snapshot that still names A as the current pin.
// Planted mutation: omit the `fence()` call in `persist_narrowed`.
#[cfg(unix)]
#[test]
fn a_failed_retirement_write_is_not_revived_by_a_restart() {
    use maos_a2a_core::tofu::InMemoryTofuPinStore;
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let port = std::sync::Arc::new(FilePinStore::open(&path).unwrap());
    let store = InMemoryTofuPinStore::new().with_persistence(port.clone());
    store.restore(record("peer-a", 1)).unwrap();
    store.flush().unwrap();
    let peer = PeerId::new("peer-a");
    store.open_rotation_window(&peer, &fp(2)).unwrap();

    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500)).unwrap();
    let writable_anyway = fs::File::create(dir.path().join("probe")).is_ok();
    let retired = store.close_rotation_window(&peer);
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    if writable_anyway {
        return; // privileged runner: permissions cannot inject the failure
    }
    assert_eq!(retired, Some(fp(1)));
    assert!(store.is_degraded());
    drop(store);
    drop(port);
    assert!(matches!(
        FilePinStore::open(&path).unwrap_err(),
        PinFileError::Fenced { .. }
    ));
}

// ---- Story 23-7 (R3 §3): schema 2, durable floor, serialized writer ----

use maos_a2a_core::tofu::{
    DurableManifest, InMemoryTofuPinStore, ManifestBlock, ManifestFloor, ManifestWriteError,
};
use maos_persistence::PinBacking;

fn manifest(version: u64, hash: u8, schema: u64) -> DurableManifest {
    DurableManifest {
        floor: ManifestFloor {
            version,
            canonical_hash: [hash; 32],
            schema,
        },
        apply_plan: vec![hash, 1, 2, 3],
    }
}

fn floor_json(version: u64, hash: u8, schema: u64) -> Value {
    json!({
        "version": version,
        "canonical_hash": hex::encode([hash; 32]),
        "schema": schema,
        "apply_plan": hex::encode([hash, 1, 2, 3]),
    })
}

fn v2_row(peer: &str, promoted: Value) -> Value {
    let mut pin = row(peer);
    pin["promoted"] = promoted;
    pin
}

fn v2_doc(floor: Value, pins: Vec<Value>) -> Value {
    json!({"version": 2, "floor": floor, "pins": pins})
}

fn reopened(path: &Path) -> FilePinStore {
    FilePinStore::open(path).unwrap()
}

fn on_disk_version(path: &Path) -> u64 {
    let body: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    body["version"].as_u64().unwrap()
}

// Planted mutation: accepting a `floor` or `promoted` key (even null/false) in a v1 file.
#[test]
fn a_version_one_file_refuses_every_version_two_key_even_when_zero_or_false() {
    for floor in [json!(null), floor_json(0, 0, 0), floor_json(1, 1, 1)] {
        let mut body = doc(1, vec![row("peer-a")]);
        body["floor"] = floor;
        assert!(matches!(refusal(&body), PinFileError::Schema { .. }));
    }
    for marker in [json!(false), json!(true), json!(null)] {
        let mut pin = row("peer-a");
        pin["promoted"] = marker;
        assert!(matches!(
            refusal(&doc(1, vec![pin])),
            PinFileError::Schema { .. }
        ));
    }
}

// Planted mutation: defaulting a missing floor/marker (treating the store as fresh or unpromoted).
#[test]
fn a_version_two_file_requires_its_floor_and_a_boolean_marker_on_every_record() {
    let good = || v2_row("peer-a", json!(false));
    let mut no_floor = v2_doc(json!(null), vec![good()]);
    assert!(matches!(refusal(&no_floor), PinFileError::Schema { .. }));
    no_floor.as_object_mut().unwrap().remove("floor");
    assert!(matches!(refusal(&no_floor), PinFileError::Schema { .. }));
    for marker in [json!(null), json!("true"), json!(0)] {
        assert!(matches!(
            refusal(&v2_doc(floor_json(1, 1, 1), vec![v2_row("peer-a", marker)])),
            PinFileError::Schema { .. }
        ));
    }
    // The marker is required on EVERY record, not just the first.
    assert!(matches!(
        refusal(&v2_doc(floor_json(1, 1, 1), vec![good(), row("peer-b")])),
        PinFileError::Schema { .. }
    ));
    let mut extra = floor_json(1, 1, 1);
    extra["surprise"] = json!(1);
    assert!(matches!(
        refusal(&v2_doc(extra, vec![good()])),
        PinFileError::Schema { .. }
    ));
    let mut missing_plan = floor_json(1, 1, 1);
    missing_plan.as_object_mut().unwrap().remove("apply_plan");
    assert!(matches!(
        refusal(&v2_doc(missing_plan, vec![good()])),
        PinFileError::Schema { .. }
    ));
}

#[test]
fn invalid_floor_tuples_are_typed_refusals() {
    let field = |floor: Value| match refusal(&v2_doc(floor, vec![v2_row("peer-a", json!(false))])) {
        PinFileError::Floor { field, .. } => field,
        other => panic!("expected Floor, got {other:?}"),
    };
    assert_eq!(field(floor_json(0, 1, 1)), "version");
    assert_eq!(field(floor_json(1, 1, 0)), "schema");
    let mut bad = floor_json(1, 1, 1);
    bad["canonical_hash"] = json!("AB".repeat(32));
    assert_eq!(field(bad), "canonical_hash");
    let mut bad = floor_json(1, 1, 1);
    bad["canonical_hash"] = json!(hex::encode([1u8; 31]));
    assert_eq!(field(bad), "canonical_hash");
    let mut bad = floor_json(1, 1, 1);
    bad["apply_plan"] = json!("ABCD");
    assert_eq!(field(bad), "apply_plan");
    let mut bad = floor_json(1, 1, 1);
    bad["apply_plan"] = json!("abc");
    assert_eq!(field(bad), "apply_plan");
    let mut bad = floor_json(1, 1, 1);
    bad["apply_plan"] = json!("00".repeat((1 << 20) + 1));
    assert_eq!(field(bad), "apply_plan");
    let mut positional = v2_doc(floor_json(1, 1, 1), vec![]);
    positional["floor"] = json!([1, "00", 1, ""]);
    assert!(matches!(refusal(&positional), PinFileError::Schema { .. }));
}

#[test]
fn a_valid_version_two_file_loads_its_floor_plan_and_markers() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let body = v2_doc(
        floor_json(7, 4, 3),
        vec![
            v2_row("peer-a", json!(true)),
            v2_row("peer-b", json!(false)),
        ],
    );
    fs::write(&path, serde_json::to_vec(&body).unwrap()).unwrap();
    let store = FilePinStore::open(&path).unwrap();
    assert_eq!(store.backing(), PinBacking::V2);
    assert_eq!(store.load_manifest(), Some(manifest(7, 4, 3)));
    let promoted: Vec<bool> = store.load().iter().map(|record| record.promoted).collect();
    assert_eq!(promoted, vec![true, false]);
    drop(store);
    // A fence refuses even a valid floor image; it is never cleared to gain availability.
    fs::write(
        dir.path().join(format!("{PIN_FILE_NAME}.lock")),
        b"fenced\n",
    )
    .unwrap();
    assert!(matches!(
        FilePinStore::open(&path).unwrap_err(),
        PinFileError::Fenced { .. }
    ));
}

// Planted mutation: `open` or an ordinary write upgrading a v1 file.
#[test]
fn open_and_ordinary_writes_never_produce_version_two() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let body = serde_json::to_vec(&doc(1, vec![row("peer-a")])).unwrap();
    fs::write(&path, &body).unwrap();
    let store = FilePinStore::open(&path).unwrap();
    assert_eq!(store.backing(), PinBacking::V1);
    assert_eq!(store.load_manifest(), None);
    drop(store);
    assert_eq!(fs::read(&path).unwrap(), body, "open never rewrites");

    let store = reopened(&path);
    let mut promoted = record("peer-a", 1);
    promoted.promoted = true;
    store.store(&[promoted]).unwrap();
    assert_eq!(on_disk_version(&path), 1);
    drop(store);
    // Schema 1 cannot carry the marker: it is not durable before a floor exists.
    let store = reopened(&path);
    assert!(!store.load()[0].promoted);
    assert_eq!(
        FilePinStore::open(dir.path().join("fresh").join(PIN_FILE_NAME).as_path())
            .unwrap()
            .backing(),
        PinBacking::Absent
    );
    drop(store);
}

#[test]
fn a_manifest_commit_is_one_image_of_pins_floor_and_plan_and_is_one_way() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let port = std::sync::Arc::new(FilePinStore::open(&path).unwrap());
    let store = InMemoryTofuPinStore::new().with_persistence(port.clone());
    store.restore(record("peer-a", 1)).unwrap();
    store.flush().unwrap();
    assert_eq!(on_disk_version(&path), 1, "no v2 before commit_manifest");
    assert_eq!(store.durable_manifest(), None);

    let first = manifest(2, 1, 2);
    store.commit_manifest(&first).unwrap();
    assert_eq!(store.durable_manifest(), Some(first.clone()));
    assert_eq!(
        on_disk_version(&path),
        2,
        "the old reader refuses this image"
    );

    // A promotion is committed (and durable) only once its image is complete.
    let peer = PeerId::new("peer-a");
    store.open_rotation_window(&peer, &fp(9)).unwrap();
    assert!(!store.pin_view(&peer).unwrap().promoted);
    assert_eq!(store.close_rotation_window(&peer), Some(fp(1)));
    let view = store.pin_view(&peer).unwrap();
    assert!(view.promoted && view.generation == 3 && view.pin.fingerprint == fp(9));
    drop(store);
    drop(port);

    let port = std::sync::Arc::new(reopened(&path));
    assert_eq!(port.backing(), PinBacking::V2);
    assert_eq!(port.load_manifest(), Some(first.clone()));
    let loaded = port.load();
    assert!(loaded[0].promoted && loaded[0].pin.fingerprint == fp(9));
    assert_eq!(loaded[0].anchor, (fp(1), 7), "the anchor stays the seed");

    // The floor is monotone through the store, and the failure is typed.
    let store = InMemoryTofuPinStore::new().with_persistence(port.clone());
    assert_eq!(store.durable_manifest(), Some(first.clone()));
    let conflict = Err(ManifestWriteError::Blocked(ManifestBlock::FloorConflict));
    assert_eq!(
        store.commit_manifest(&manifest(1, 9, 2)),
        conflict,
        "version below"
    );
    assert_eq!(
        store.commit_manifest(&manifest(5, 9, 1)),
        conflict,
        "schema downgrade"
    );
    assert_eq!(
        store.commit_manifest(&manifest(2, 9, 2)),
        conflict,
        "equal-version fork"
    );
    assert_eq!(store.durable_manifest(), Some(first));
    let advanced = manifest(3, 3, 2);
    store.commit_manifest(&advanced).unwrap();
    drop(store);
    drop(port);
    assert_eq!(reopened(&path).load_manifest(), Some(advanced));
}

// Planted mutation: skipping the pre-fence before a narrowing, or clearing it before the
// covering image is complete.
#[test]
fn a_narrowing_fences_before_it_applies_and_a_covering_write_clears_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let port = FilePinStore::open(&path).unwrap();
    // A crash right after the pre-fence (before any rename) reopens fenced.
    assert_eq!(port.fence_before_narrowing().unwrap(), 1);
    drop(port);
    assert!(matches!(
        FilePinStore::open(&path).unwrap_err(),
        PinFileError::Fenced { .. }
    ));
    fs::write(dir.path().join(format!("{PIN_FILE_NAME}.lock")), b"").unwrap();

    let port = std::sync::Arc::new(reopened(&path));
    let store = InMemoryTofuPinStore::new().with_persistence(port.clone());
    store.restore(record("peer-a", 1)).unwrap();
    store.flush().unwrap();
    store
        .open_rotation_window(&PeerId::new("peer-a"), &fp(2))
        .unwrap();
    store.close_rotation_window(&PeerId::new("peer-a")).unwrap();
    assert!(!store.is_degraded());
    drop(store);
    drop(port);
    reopened(&path); // the successful covering image lifted the fence
}

// Planted mutation: comparing coverage with the lifetime sequence rather than the
// outstanding debt keeps a settled narrowing owed forever, or clears a later one early.
#[test]
fn the_lifetime_sequence_is_separate_from_outstanding_coverage() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(&dir);
    let port = FilePinStore::open(&path).unwrap();
    assert_eq!(port.fence_before_narrowing().unwrap(), 1);
    port.store_covering(&[record("peer-a", 1)], 1).unwrap();
    assert_eq!(
        fs::metadata(dir.path().join(format!("{PIN_FILE_NAME}.lock")))
            .unwrap()
            .len(),
        0
    );
    // The sequence keeps counting; only the new narrowing is owed.
    assert_eq!(port.fence_before_narrowing().unwrap(), 2);
    assert!(port.store_covering(&[record("peer-a", 1)], 1).is_err());
    assert!(
        fs::metadata(dir.path().join(format!("{PIN_FILE_NAME}.lock")))
            .unwrap()
            .len()
            > 0
    );
    port.store_covering(&[record("peer-a", 1)], 2).unwrap();
    drop(port);
    reopened(&path);
}

#[test]
fn a_floor_commit_without_a_port_or_on_a_non_manifest_port_is_blocked() {
    let store = InMemoryTofuPinStore::new();
    assert_eq!(
        store.commit_manifest(&manifest(1, 1, 1)),
        Err(ManifestWriteError::Blocked(ManifestBlock::NoDurablePort))
    );
}
