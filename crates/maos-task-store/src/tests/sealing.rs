//! Sealing: refusal without a healthy key, ciphertext bound to its row, no plaintext at rest, key custody.

use std::os::unix::fs::PermissionsExt as _;

use super::kit::{count, door_key, keys_over, request, Fixture, SwitchKms};
use crate::{local_custody, StoreError, MASTER_KEY_FILE};

/// No key port, an unhealthy port and an unreadable master key each refuse the accept with `task_seal_unavailable`
/// and write no row; nothing falls back to storing plaintext.
#[test]
fn missing_or_unhealthy_key_refuses_accept() {
    // No key port at all: an existing store opens (it can answer reads) but cannot accept.
    let fixture = Fixture::new();
    drop(fixture.open());
    let store = fixture
        .try_open(fixture.config(), None)
        .expect("opens without keys");
    let error = store
        .accept(&request("never stored", Some(door_key("K"))))
        .expect_err("refused");
    assert!(matches!(error, StoreError::SealUnavailable(_)), "{error:?}");
    assert_eq!(error.code(), "task_seal_unavailable");
    assert_eq!(
        count(&store, "task")
            + count(&store, "idem")
            + count(&store, "task_key")
            + count(&store, "ledger"),
        0
    );
    drop(store);

    // A healthy port, then an unhealthy one: refused, and nothing was written for the refused request.
    let store = fixture.open();
    let first = store
        .accept(&request("accepted while healthy", Some(door_key("K1"))))
        .expect("healthy");
    fixture.kms.set_healthy(false);
    let error = store
        .accept(&request("refused while unhealthy", Some(door_key("K2"))))
        .expect_err("unhealthy");
    assert!(matches!(error, StoreError::SealUnavailable(_)), "{error:?}");
    assert_eq!(count(&store, "task"), 1);
    assert_eq!(count(&store, "idem"), 1);
    // Reading the sealed text needs the key too.
    assert!(matches!(
        store.request_text(&first.task_id),
        Err(StoreError::SealUnavailable(_))
    ));
    fixture.kms.set_healthy(true);
    assert_eq!(
        store.request_text(&first.task_id).expect("read").as_deref(),
        Some("accepted while healthy")
    );
    drop(store);

    // A master key that is not the one the store was provisioned with cannot unwrap its digest secret: no open.
    let wrong = keys_over(&SwitchKms::new(&[9u8; 32]));
    let refused = fixture.try_open(fixture.config(), Some(wrong));
    assert!(
        matches!(refused, Err(StoreError::SealUnavailable(_))),
        "{:?}",
        refused.err()
    );
}

/// A sealed value copied to another task, or to the other column of its own task, does not open, even when the
/// copy brings the wrapped data key along, so only the associated data stands in the way.
#[test]
fn a_copied_ciphertext_does_not_open_in_another_task_or_column() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let a = store.accept(&request("text of task a", None)).expect("a");
    let b = store.accept(&request("text of task b", None)).expect("b");
    assert_eq!(
        store.request_text(&a.task_id).expect("a opens").as_deref(),
        Some("text of task a")
    );
    {
        let conn = store.lock();
        conn.execute(
            "UPDATE task SET sealed_request = (SELECT sealed_request FROM task WHERE task_id = ?1) WHERE task_id = ?2",
            [&a.task_id, &b.task_id],
        )
        .expect("copy the ciphertext");
        conn.execute(
            "UPDATE task_key SET wrapped_data_key = (SELECT wrapped_data_key FROM task_key WHERE task_id = ?1) WHERE task_id = ?2",
            [&a.task_id, &b.task_id],
        )
        .expect("copy the data key as well");
        conn.execute(
            "UPDATE task SET sealed_result = sealed_request WHERE task_id = ?1",
            [&a.task_id],
        )
        .expect("copy a request into the result column");
    }
    let other_task = store
        .request_text(&b.task_id)
        .expect_err("must not open as another task");
    assert!(
        matches!(other_task, StoreError::SealInvalid(_)),
        "{other_task:?}"
    );
    assert_eq!(other_task.code(), "task_seal_invalid");
    let other_kind = store
        .result_text(&a.task_id)
        .expect_err("must not open as another kind");
    assert!(
        matches!(other_kind, StoreError::SealInvalid(_)),
        "{other_kind:?}"
    );
    // The original still opens.
    assert_eq!(
        store.request_text(&a.task_id).expect("a opens").as_deref(),
        Some("text of task a")
    );
}

/// The sentinel is absent from the database file, the WAL and the shared-memory file, and present after decrypt.
/// A control run proves the scan would find a plaintext column.
#[test]
fn the_request_text_is_absent_from_the_database_and_wal_and_present_after_decrypt() {
    const SENTINEL: &str = "SENTINEL-6f1c0b2e-do-not-store-in-clear";
    let fixture = Fixture::new();
    let store = fixture.open();
    let request_text = format!("please handle {SENTINEL} carefully");
    let accepted = store
        .accept(&request(&request_text, Some(door_key(SENTINEL))))
        .expect("accept");
    let files = |name: &str| std::fs::read(fixture.dir().join(name)).unwrap_or_default();
    let find = |haystack: &[u8]| {
        haystack
            .windows(SENTINEL.len())
            .any(|w| w == SENTINEL.as_bytes())
    };
    assert!(
        !files("task-store.sqlite3-wal").is_empty(),
        "the committed pages are in the WAL"
    );
    assert!(
        !find(&files("task-store.sqlite3-wal")),
        "no plaintext in the WAL"
    );
    assert!(!find(&files("task-store.sqlite3-shm")));
    store
        .lock()
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
        .expect("checkpoint");
    assert!(
        !find(&files("task-store.sqlite3")),
        "no plaintext in the database file (the key is a keyed digest too)"
    );
    assert_eq!(
        store
            .request_text(&accepted.task_id)
            .expect("decrypt")
            .as_deref(),
        Some(request_text.as_str())
    );

    // Control: a plaintext column is found by the same scan.
    store
        .lock()
        .execute_batch(&format!("CREATE TABLE scratch (x TEXT) STRICT; INSERT INTO scratch VALUES ('{SENTINEL}'); PRAGMA wal_checkpoint(TRUNCATE);"))
        .expect("plant plaintext");
    assert!(
        find(&files("task-store.sqlite3")),
        "the scan finds a plaintext value"
    );
}

#[test]
fn local_custody_creates_one_private_key_and_never_replaces_it() {
    let root = tempfile::tempdir().expect("temp");
    let dir = root.path().join("secrets");
    // The store exists and the key is gone: refused, never regenerated.
    let missing = local_custody(&dir, false).err().expect("refused");
    assert!(
        matches!(missing, StoreError::SealUnavailable(_)),
        "{missing:?}"
    );
    assert!(!dir.join(MASTER_KEY_FILE).exists());

    let first = local_custody(&dir, true).expect("created");
    let path = dir.join(MASTER_KEY_FILE);
    assert_eq!(
        std::fs::metadata(&path).expect("stat").permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::metadata(&dir).expect("stat").permissions().mode() & 0o777,
        0o700
    );
    assert!(first.key_id.starts_with("local:") && first.key_id.len() == "local:".len() + 16);
    let again = local_custody(&dir, true).expect("loaded");
    assert_eq!(
        again.key_id, first.key_id,
        "an existing key is never replaced"
    );
    assert_eq!(
        local_custody(&dir, false).expect("loaded").key_id,
        first.key_id
    );

    // A key readable by others, a wrong length and a symbolic link are refused.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("chmod");
    assert!(matches!(
        local_custody(&dir, false),
        Err(StoreError::SealUnavailable(_))
    ));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    std::fs::write(&path, "abcd\n").expect("short key");
    assert!(matches!(
        local_custody(&dir, false),
        Err(StoreError::SealUnavailable(_))
    ));
    std::fs::remove_file(&path).expect("remove");
    let target = root.path().join("elsewhere.key");
    std::fs::write(&target, format!("{}\n", "ab".repeat(32))).expect("target");
    std::os::unix::fs::symlink(&target, &path).expect("symlink");
    assert!(matches!(
        local_custody(&dir, false),
        Err(StoreError::SealUnavailable(_))
    ));
}
