//! The opener: file properties, one owner, refusals.

use std::os::unix::fs::PermissionsExt as _;

use rusqlite::Connection;

use super::kit::{keys_over, request, Fixture};
use crate::{StoreError, TaskStore};

fn mode(path: &std::path::Path) -> u32 {
    std::fs::metadata(path).expect("stat").permissions().mode() & 0o777
}

#[test]
fn the_store_files_are_private_wal_and_synchronous_full_and_a_second_opener_is_refused() {
    let fixture = Fixture::new();
    let store = fixture.open();
    store.accept(&request("text", None)).expect("accept");
    let dir = fixture.dir();
    assert_eq!(mode(&dir), 0o700);
    for name in [
        "task-store.sqlite3",
        "task-store.sqlite3-wal",
        "task-store.sqlite3-shm",
        "task-store.lock",
        "task-store.marker",
    ] {
        assert_eq!(mode(&dir.join(name)), 0o600, "{name}");
    }
    let (journal, synchronous): (String, i64) = {
        let conn = store.lock();
        (
            conn.query_row("PRAGMA journal_mode", [], |row| row.get(0))
                .expect("journal_mode"),
            conn.query_row("PRAGMA synchronous", [], |row| row.get(0))
                .expect("synchronous"),
        )
    };
    assert_eq!(journal, "wal");
    assert_eq!(synchronous, 2, "FULL");
    let second = fixture.try_open(fixture.config(), Some(keys_over(&fixture.kms)));
    assert!(
        matches!(second, Err(StoreError::Locked)),
        "the lifetime lock refuses a second opener"
    );
    assert_eq!(StoreError::Locked.code(), "task_store_locked");
    drop(store);
    fixture
        .try_open(fixture.config(), Some(keys_over(&fixture.kms)))
        .expect("the lock is released with the handle");
}

#[test]
fn a_connection_whose_synchronous_is_not_full_is_refused() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let conn = Connection::open(store.dir().join(crate::store::DB_FILE)).expect("connection");
    for level in ["NORMAL", "OFF"] {
        conn.execute_batch(&format!("PRAGMA synchronous = {level};"))
            .expect("weaken");
        assert!(
            crate::durability::synchronous_is_full(&conn).is_err(),
            "{level} is not FULL"
        );
    }
    conn.execute_batch("PRAGMA synchronous = FULL;")
        .expect("restore");
    assert!(crate::durability::synchronous_is_full(&conn).is_ok());
}

#[test]
fn a_world_accessible_directory_or_a_loose_file_is_refused() {
    let fixture = Fixture::new();
    drop(fixture.open());
    let dir = fixture.dir();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).expect("chmod dir");
    let refused = fixture.try_open(fixture.config(), Some(keys_over(&fixture.kms)));
    assert!(
        matches!(refused, Err(StoreError::Unavailable(_))),
        "{:?}",
        refused.err()
    );
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).expect("chmod dir");
    let file = dir.join("task-store.sqlite3");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).expect("chmod file");
    let refused = fixture.try_open(fixture.config(), Some(keys_over(&fixture.kms)));
    assert!(
        matches!(refused, Err(StoreError::Unavailable(_))),
        "{:?}",
        refused.err()
    );
}

#[test]
fn an_unreadable_store_refuses_and_a_newer_schema_refuses() {
    let fixture = Fixture::new();
    let store = fixture.open();
    store
        .lock()
        .execute("UPDATE meta SET schema_version = 99", [])
        .expect("plant a newer schema");
    drop(store);
    let newer = fixture.try_open(fixture.config(), Some(keys_over(&fixture.kms)));
    assert!(
        matches!(newer, Err(StoreError::Unavailable(ref why)) if why.contains("newer")),
        "{:?}",
        newer.err()
    );

    let other = Fixture::new();
    std::fs::create_dir_all(other.dir()).expect("dir");
    std::fs::set_permissions(other.dir(), std::fs::Permissions::from_mode(0o700)).expect("chmod");
    let file = other.dir().join("task-store.sqlite3");
    std::fs::write(&file, vec![0xAB; 4096]).expect("garbage");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    let garbage = other.try_open(other.config(), Some(keys_over(&other.kms)));
    assert!(
        matches!(garbage, Err(StoreError::Unavailable(_))),
        "{:?}",
        garbage.err()
    );
    assert_eq!(
        StoreError::Unavailable(String::new()).code(),
        "task_store_unavailable"
    );
}

/// A sidecar marker that names a store which is not the file present fences the open; an empty store is never
/// created in its place.
#[test]
fn a_marker_with_no_store_or_another_store_fences_and_never_creates_an_empty_one() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let id = store.store_id().to_owned();
    let marker = std::fs::read_to_string(fixture.dir().join("task-store.marker")).expect("marker");
    assert!(marker.contains(&format!("store_id={id}")));
    drop(store);

    // The store file vanishes; the marker stays.
    for name in [
        "task-store.sqlite3",
        "task-store.sqlite3-wal",
        "task-store.sqlite3-shm",
    ] {
        let _ = std::fs::remove_file(fixture.dir().join(name));
    }
    let missing = fixture.try_open(fixture.config(), Some(keys_over(&fixture.kms)));
    assert!(
        matches!(missing, Err(StoreError::Fenced { .. })),
        "{:?}",
        missing.err()
    );
    assert!(
        !TaskStore::exists(&fixture.dir()),
        "no empty store was created"
    );
    assert!(crate::clear_fence(&fixture.dir()).expect("the refusal left a fence to clear"));

    // An empty file with the marker is no store either.
    std::fs::write(fixture.dir().join("task-store.sqlite3"), []).expect("empty file");
    std::fs::set_permissions(
        fixture.dir().join("task-store.sqlite3"),
        std::fs::Permissions::from_mode(0o600),
    )
    .expect("chmod");
    let empty = fixture.try_open(fixture.config(), Some(keys_over(&fixture.kms)));
    assert!(
        matches!(empty, Err(StoreError::Fenced { .. })),
        "{:?}",
        empty.err()
    );
    assert!(crate::clear_fence(&fixture.dir()).expect("the refusal left a fence to clear"));

    // Without the marker the same empty file is a first start; a marker of another store then fences.
    std::fs::remove_file(fixture.dir().join("task-store.marker")).expect("remove marker");
    drop(fixture.open());
    std::fs::write(
        fixture.dir().join("task-store.marker"),
        "maos.task-store.marker.v1\nstore_id=01OTHERSTORE\n",
    )
    .expect("marker of another store");
    let other = fixture.try_open(fixture.config(), Some(keys_over(&fixture.kms)));
    assert!(
        matches!(other, Err(StoreError::Fenced { .. })),
        "{:?}",
        other.err()
    );
}

#[test]
fn reopening_keeps_the_store_id_and_the_digest_secret() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let id = store.store_id().to_owned();
    let first = store
        .accept(&request("text", Some(super::kit::door_key("K"))))
        .expect("accept");
    drop(store);
    let store = fixture.open();
    assert_eq!(store.store_id(), id);
    let retry = store
        .accept(&request("text", Some(super::kit::door_key("K"))))
        .expect("retry after restart");
    assert!(retry.replayed);
    assert_eq!(retry.task_id, first.task_id);
}

/// `private_dir` syncs the parent of every directory it creates, outermost first: a chain of new directories survives a
/// power cut whole, not only its last link.
#[test]
fn private_dir_syncs_the_parent_of_every_directory_it_creates() {
    let root = tempfile::tempdir().expect("temp dir");
    let target = root.path().join("a").join("b").join("c");
    let mut synced: Vec<std::path::PathBuf> = Vec::new();
    crate::fs::private_dir_syncing(&target, &mut |dir| {
        synced.push(dir.to_path_buf());
        Ok(())
    })
    .expect("create the chain");
    assert!(target.is_dir());
    assert_eq!(
        synced,
        vec![
            root.path().to_path_buf(),
            root.path().join("a"),
            root.path().join("a").join("b"),
        ]
    );
    // An existing directory is accepted and nothing is synced.
    synced.clear();
    crate::fs::private_dir_syncing(&target, &mut |dir| {
        synced.push(dir.to_path_buf());
        Ok(())
    })
    .expect("accept the existing chain");
    assert!(synced.is_empty(), "{synced:?}");
}
