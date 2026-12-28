//! The fence: an ambiguous commit or a failed durability check stops the store until an operator clears it.

use super::kit::{count, door_key, request, Fixture};
use crate::crash::{arm_fault_on_this_thread, COMMIT_SYNC_FAULT};
use crate::{clear_fence, read_fence_reason, StoreError, TaskStore};

/// K02 at crate level: an I/O error from the durability check after the commit fences the store. The accept returns
/// `task_store_fenced` and no acknowledgement, nothing is accepted while fenced, the next open refuses until the fence
/// is cleared, and after that the open reads what committed.
#[test]
fn fsync_error_fences_and_refuses_accept() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let fault = arm_fault_on_this_thread(COMMIT_SYNC_FAULT);
    let error = store
        .accept(&request("text", Some(door_key("K"))))
        .expect_err("no acknowledgement");
    assert!(matches!(error, StoreError::Fenced { .. }), "{error:?}");
    assert_eq!(error.code(), "task_store_fenced");
    drop(fault);

    let reason = read_fence_reason(&fixture.dir())
        .expect("read")
        .expect("the fence file stands");
    assert!(reason.contains("durability check"), "{reason}");
    // The fault is gone, but the handle still refuses, for accepts and for reads.
    for result in [
        store
            .accept(&request("another", Some(door_key("K2"))))
            .map(|_| ()),
        store.task("01").map(|_| ()),
        store.ledger().map(|_| ()),
    ] {
        assert!(
            matches!(result, Err(StoreError::Fenced { .. })),
            "{result:?}"
        );
    }
    drop(store);
    let refused = fixture.try_open(fixture.config(), Some(super::kit::keys_over(&fixture.kms)));
    assert!(
        matches!(refused, Err(StoreError::Fenced { .. })),
        "{:?}",
        refused.err()
    );

    assert!(clear_fence(&fixture.dir()).expect("clear"));
    assert!(!clear_fence(&fixture.dir()).expect("clear twice"));
    let store = fixture.open();
    // The fault came after COMMIT, so the task is there: the open reads what committed, and the key maps to it.
    assert_eq!(count(&store, "task"), 1);
    let retry = store
        .accept(&request("text", Some(door_key("K"))))
        .expect("retry");
    assert!(retry.replayed);
    assert_eq!(store.ledger().expect("ledger").len(), 1);
}

/// A COMMIT that fails (here a foreign key that is deferred to commit time, planted by the test) fences too, and the
/// rolled-back task does not exist after the fence is cleared.
#[test]
fn a_failed_commit_fences_and_leaves_no_task() {
    let fixture = Fixture::new();
    let store = fixture.open();
    store
        .lock()
        .execute_batch(
            "CREATE TABLE probe (task_id TEXT REFERENCES task (task_id) DEFERRABLE INITIALLY DEFERRED) STRICT;
             CREATE TRIGGER fail_at_commit AFTER INSERT ON ledger BEGIN INSERT INTO probe VALUES ('missing'); END;",
        )
        .expect("plant a commit-time failure");
    let error = store
        .accept(&request("text", Some(door_key("K"))))
        .expect_err("the commit fails");
    assert!(matches!(error, StoreError::Fenced { .. }), "{error:?}");
    assert!(read_fence_reason(&fixture.dir())
        .expect("read")
        .expect("fence")
        .contains("commit failed"));
    drop(store);
    assert!(matches!(
        fixture.try_open(fixture.config(), Some(super::kit::keys_over(&fixture.kms))),
        Err(StoreError::Fenced { .. })
    ));
    clear_fence(&fixture.dir()).expect("clear");
    let store = fixture.open();
    store
        .lock()
        .execute_batch("DROP TRIGGER fail_at_commit; DROP TABLE probe;")
        .expect("remove the plant");
    assert_eq!(
        count(&store, "task"),
        0,
        "a task whose commit failed is not there"
    );
    assert_eq!(count(&store, "idem"), 0);
    assert!(
        !store
            .accept(&request("text", Some(door_key("K"))))
            .expect("a fresh accept")
            .replayed
    );
}

/// A fence file left by a failed directory sync stops the open before any file is touched.
#[test]
fn a_standing_fence_refuses_the_open_before_anything_else() {
    let fixture = Fixture::new();
    std::fs::create_dir_all(fixture.dir()).expect("dir");
    std::fs::set_permissions(
        fixture.dir(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .expect("chmod");
    std::fs::write(
        fixture.dir().join("task-store.fence"),
        "maos.task-store.fence.v1\nreason=planted\n",
    )
    .expect("fence");
    let refused = fixture.try_open(fixture.config(), Some(super::kit::keys_over(&fixture.kms)));
    assert!(
        matches!(&refused, Err(StoreError::Fenced { reason }) if reason == "planted"),
        "{:?}",
        refused.err()
    );
    assert!(
        !TaskStore::exists(&fixture.dir()),
        "a fenced open creates nothing"
    );
}
