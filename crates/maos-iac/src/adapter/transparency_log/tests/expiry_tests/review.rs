//! Regression tests of the review of 36.2-B2: each names the finding it keeps closed.

use super::machine::{assert_expired, nothing_was_touched};
use super::*;
use maos_tlog::op::{insert_op, NewOp};
use std::time::Duration;

/// `n` sealed segments of three rows each, a live tail, and heads over everything.
fn many_segments(n: u32) -> Fx {
    let fx = Fx::active();
    for _ in 0..n {
        fx.plain(3);
        fx.rotate(i64::MAX);
    }
    fx.plain(2);
    fx.cycle();
    fx
}

fn pending_op(fx: &Fx, seq: i64, first: i64, last: i64) -> i64 {
    let inner = fx.log.inner.lock();
    insert_op(
        &inner.conn,
        &NewOp {
            seq,
            first_id: first,
            last_id: last,
            intent_id: None,
            replacements: b"{}",
            staged_names: "{}",
            started_ns: 0,
        },
    )
    .expect("op")
}

/// Finding 1: an authorised expiry and a sealed scrub never run beside each other.
#[test]
fn a_segment_a_sealed_scrub_names_is_never_unlinked_even_with_its_receipt_committed() {
    let fx = small();
    let hook = HookGuard::stop_at(Step::AfterReceipted);
    assert!(fx.expire().is_err());
    drop(hook);
    let fx = fx.restart();
    pending_op(&fx, 1, 1, 1024);
    assert_eq!(fx.report().skipped, vec![(1, ExpirySkip::ScrubPending)]);
    assert!(
        fx.segment_file_exists(1),
        "the file stays under a pending operation"
    );
    assert!(fx.source_manifest(1).exists());
    assert_eq!(fx.state_of(1).as_deref(), Some("receipted"));
}

#[test]
fn a_sealed_erasure_finishes_an_authorised_expiry_before_it_scrubs() {
    let fx = small();
    let hook = HookGuard::stop_at(Step::AfterUnlinkingState);
    assert!(fx.expire().is_err());
    drop(hook);
    let fx = fx.restart();
    {
        // What `sweep_sealed_segments` holds when it calls the step.
        let _erasure = fx.log.erasure_flock().expect("flock");
        let _gate = fx.log.gate();
        fx.log
            .finish_authorised_expiries_locked()
            .expect("finished");
    }
    assert_expired(&fx);
}

/// Finding 2: an authorised expiry is finished without the expiry policy.
#[test]
fn an_authorised_expiry_is_finished_by_the_resume_and_is_no_segment_file_fault() {
    let fx = small();
    let hook = HookGuard::stop_at(Step::BetweenUnlinks);
    assert!(fx.expire().is_err());
    drop(hook);
    let fx = fx.restart();
    assert!(!fx.segment_file_exists(1));
    assert!(
        fx.log.check_segment_files().expect("check").is_empty(),
        "a segment being unlinked is not a missing file"
    );
    let report = fx.log.resume_pending_expiries().expect("resume");
    assert_eq!(report.expired, vec![1]);
    assert_expired(&fx);
}

#[test]
fn the_resume_leaves_a_prepared_expiry_to_the_policy() {
    let fx = small();
    let hook = HookGuard::stop_at(Step::AfterPrepared);
    assert!(fx.expire().is_err());
    drop(hook);
    let fx = fx.restart();
    assert!(fx
        .log
        .resume_pending_expiries()
        .expect("resume")
        .expired
        .is_empty());
    assert_eq!(fx.state_of(1).as_deref(), Some("prepared"));
    assert!(fx.segment_file_exists(1));
}

/// Finding 3: at most four new segments a pass, the rest the next pass.
#[test]
fn a_pass_starts_at_most_four_new_segments() {
    let fx = many_segments(6);
    assert_eq!(fx.report().expired, vec![1, 2, 3, 4]);
    assert_eq!(fx.report().expired, vec![5, 6]);
}

/// Finding 4: a segment waits until the Host's loop admits it.
#[test]
fn a_segment_the_gate_does_not_admit_is_not_started() {
    let fx = many_segments(2);
    let none = |_: &[u64]| Vec::new();
    let held = fx
        .log
        .expire_segments_report_with(
            KEEP,
            NOW,
            &ExpiryOptions {
                max_new: 4,
                admit: Some(&none),
            },
        )
        .expect("pass");
    assert!(held.expired.is_empty());
    assert_eq!(
        held.skipped,
        vec![
            (1, ExpirySkip::NotYetAdmitted),
            (2, ExpirySkip::NotYetAdmitted)
        ]
    );
    assert_eq!(fx.count("SELECT count(*) FROM tlog_expired"), 0);
    let only_second = |due: &[u64]| due.iter().copied().filter(|s| *s == 2).collect::<Vec<_>>();
    let report = fx
        .log
        .expire_segments_report_with(
            KEEP,
            NOW,
            &ExpiryOptions {
                max_new: 4,
                admit: Some(&only_second),
            },
        )
        .expect("pass");
    assert_eq!(report.expired, vec![2]);
    assert!(fx.segment_file_exists(1));
}

/// Finding 5: one unusable manifest does not stop the segments after it.
#[test]
fn an_unusable_manifest_is_reported_and_the_other_segments_still_expire() {
    let fx = many_segments(2);
    let mut bytes = std::fs::read(fx.source_manifest(1)).expect("manifest");
    bytes[5] ^= 1;
    std::fs::write(fx.source_manifest(1), bytes).expect("alter");
    let report = fx.report();
    assert_eq!(report.expired, vec![2]);
    assert!(matches!(
        report.skipped[..],
        [(1, ExpirySkip::ArchiveUnusable(_))]
    ));
    assert!(fx.segment_file_exists(1));
    assert!(matches!(fx.expire(), Err(RotationError::Archive(1, _))));
}

/// Finding 6: the manifest must name the ids and the count the receipt binds, and the receipt
/// must verify before it is stored.
#[test]
fn a_manifest_that_names_other_ids_is_refused_before_a_receipt_is_signed() {
    let fx = Fx::active();
    fx.sealer.misname.store(true, Ordering::SeqCst);
    fx.plain(10);
    fx.rotate(10);
    fx.plain(2);
    fx.cycle();
    match fx.report().skipped.as_slice() {
        [(1, ExpirySkip::ArchiveUnusable(why))] => assert!(why.contains("first_rowid"), "{why}"),
        other => panic!("expected an unusable archive, got {other:?}"),
    }
    nothing_was_touched(&fx);
}

#[test]
fn a_receipt_signature_that_does_not_verify_is_never_stored() {
    let fx = small();
    fx.signer.garbage.store(true, Ordering::SeqCst);
    assert_eq!(fx.report().skipped, vec![(1, ExpirySkip::KeyMissing)]);
    nothing_was_touched(&fx);
    fx.signer.garbage.store(false, Ordering::SeqCst);
    assert_eq!(fx.expire().expect("with a good key"), vec![1]);
}

/// Finding 7: a pending sealed scrub anywhere holds every new expiry.
#[test]
fn a_pending_sealed_scrub_of_another_segment_holds_new_expiries() {
    let fx = many_segments(2);
    pending_op(&fx, 2, 4, 6);
    let report = fx.report();
    assert_eq!(
        report.skipped,
        vec![
            (1, ExpirySkip::ErasureRecovery),
            (2, ExpirySkip::ScrubPending)
        ]
    );
    assert!(fx.segment_file_exists(1) && fx.segment_file_exists(2));
}

/// Finding 8: the WAL checkpoint runs again on a resume; a reader that pins it stops the unlink.
#[test]
fn a_resumed_expiry_forces_the_wal_out_again_before_it_unlinks() {
    let fx = small();
    fx.log
        .inner
        .lock()
        .conn
        .busy_timeout(Duration::ZERO)
        .expect("timeout");
    let pinned = fx.reader();
    pinned.execute_batch("BEGIN").expect("begin");
    pinned
        .query_row("SELECT count(*) FROM tlog_state", [], |r| {
            r.get::<_, i64>(0)
        })
        .expect("snapshot");
    for pass in 0..2 {
        match fx.expire() {
            Err(RotationError::Retention { code, .. }) => {
                assert_eq!(code, "retention_durability", "pass {pass}");
            }
            other => panic!("pass {pass}: expected retention_durability, got {other:?}"),
        }
        assert!(
            fx.segment_file_exists(1),
            "pass {pass}: nothing is unlinked"
        );
        assert_eq!(fx.state_of(1).as_deref(), Some("receipted"));
    }
    pinned.execute_batch("COMMIT").expect("commit");
    assert_eq!(fx.expire().expect("the reader is gone"), vec![1]);
    assert_expired(&fx);
}

/// Finding 11: the unsigned hints of a range leave with it.
#[test]
fn the_unreceipted_hints_of_an_expired_range_are_deleted() {
    let fx = Fx::dormant();
    fx.activate();
    fx.plain(3);
    fx.cycle();
    let mut frame_id = [0xEE; 16];
    frame_id[12..].copy_from_slice(&2_u32.to_be_bytes());
    fx.log
        .scrub_frame_body(frame_id, 3, "gdpr-forget")
        .expect("a keyless live scrub");
    assert_eq!(fx.count("SELECT count(*) FROM tlog_unreceipted"), 1);
    fx.cycle();
    fx.rotate(3);
    fx.plain(2);
    fx.log
        .install_evidence_signer(fx.signer.clone())
        .expect("signer");
    fx.cycle();
    assert_eq!(fx.expire().expect("expiry"), vec![1]);
    assert_eq!(fx.count("SELECT count(*) FROM tlog_unreceipted"), 0);
}

/// Finding 10: the live writer is FULL.
#[test]
fn the_live_writer_is_full() {
    let fx = Fx::dormant();
    let level: i64 = fx
        .log
        .inner
        .lock()
        .conn
        .query_row("PRAGMA synchronous", [], |r| r.get(0))
        .expect("pragma");
    assert_eq!(level, 2);
}

/// Finding 12: a full disk says what the operator must do.
#[test]
fn a_full_disk_is_named_and_says_nothing_was_deleted() {
    let full = RotationError::Sqlite(rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_FULL),
        None,
    ));
    assert!(super::super::expiry::is_disk_full(&full));
    let other = RotationError::Retention {
        code: "retention_durability",
        seq: None,
        detail: String::new(),
    };
    assert!(!super::super::expiry::is_disk_full(&other));
    let text = RotationError::DiskFull(full.to_string()).to_string();
    assert!(
        text.contains("free space") && text.contains("nothing was deleted"),
        "{text}"
    );
}
