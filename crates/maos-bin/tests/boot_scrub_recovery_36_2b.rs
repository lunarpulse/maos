#![forbid(unsafe_code)]
#![cfg(feature = "network")]

//! Story 36.2-B review: boot recovery of a sealed scrub does not depend on the rotation policy.
//! This file is its own test binary, so setting the policy variables here reaches no other test.

use std::sync::Arc;
use std::time::{Duration, Instant};

use maos_cli::audit_rotation::DaemonSealer;
use maos_iac::adapter::transparency_log::TransparencyLogAdapter;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recovery_runs_at_boot_although_the_rotation_policy_is_unreadable() {
    // A policy value that cannot be parsed: every policy tick refuses.
    std::env::set_var("MAOS_AUDIT_ROTATE_BYTES", "not-a-number");
    let dir = tempfile::tempdir().expect("tempdir");
    let db = dir.path().join("audit").join("transparency.sqlite");
    std::fs::create_dir_all(db.parent().expect("parent")).expect("dir");
    let tl =
        Arc::new(TransparencyLogAdapter::open_with_global_legal_holds(&db, &db, 1).expect("open"));
    tl.install_segment_sealer(Arc::new(DaemonSealer::new([7; 32], None, None)))
        .expect("sealer");
    // An operation a killed process left: its record is unusable, so recovery must name it
    // pending (`stalled` is set only by a recovery that ran).
    {
        let conn = rusqlite::Connection::open(&db).expect("raw");
        maos_tlog::op::ensure_table(&conn).expect("table");
        maos_tlog::op::insert_op(
            &conn,
            &maos_tlog::op::NewOp {
                seq: 99,
                first_id: 1,
                last_id: 2,
                intent_id: None,
                replacements: b"not a plan",
                staged_names: "a\nb\nc",
                started_ns: 0,
            },
        )
        .expect("op");
    }
    let cancel = tokio_util::sync::CancellationToken::new();
    let task = maos_bin::audit_rotation::spawn_rotation_task(Arc::clone(&tl), cancel.clone());
    let started = Instant::now();
    loop {
        if tl
            .erasure_state()
            .expect("state")
            .degraded_erasure_recovery
            .is_some_and(|pending| pending.stalled.is_some())
        {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "boot recovery never ran under an unreadable policy"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    cancel.cancel();
    let _ = task.await;
}
