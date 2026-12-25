//! One regression test per finding of the independent review of story 36.2-B.

use super::sealed::{with_segment, OTHER};
use super::*;
use maos_tlog::op::{check_activation_allowed, pending_ops};
use scrub_protocol::{take_scrub_report, Step};
use std::time::Duration;

fn hex_of(frame: &[u8; 16]) -> String {
    format!("{:032x}", u128::from_be_bytes(*frame))
}

/// Finding 1: a distillate that cites a frame an interrupted scrub erased is still scrubbed when the
/// forget runs again after recovery, though no body of it names the principal.
#[test]
fn a_forget_run_again_after_recovery_still_scrubs_what_cites_the_recovered_frames() {
    let s = with_segment(false);
    let derived = Row::sentinel(60).kind(11).payload(&format!(
        r#"{{"summary":"derived","source_log_ref":["{}"]}}"#,
        hex_of(&s.full.frame_id)
    ));
    s.fx.put(&derived);
    s.fx.log.stop_after(Step::AfterFirstTransaction);
    assert!(s.fx.log.scrub_forget_frames(PRINCIPAL).is_err());
    let s = s.restart();
    // Boot recovery finishes the operation and discards its rows.
    let report = s.fx.log.recover_interrupted_scrubs().expect("recover");
    assert_eq!(report.completed.len(), 1);
    assert_eq!(
        s.fx.stored(&derived.frame_id).payload,
        derived.payload,
        "not scrubbed yet"
    );
    s.fx.log
        .scrub_forget_frames(PRINCIPAL)
        .expect("forget again");
    super::live::assert_scrubbed(&s.fx.stored(&derived.frame_id));
}

/// Finding 3: expiry never takes a segment a sealed scrub has not finished.
#[test]
fn expiry_skips_a_segment_with_a_pending_operation() {
    let s = with_segment(true);
    s.fx.log.stop_after(Step::AfterRenamedPhase);
    assert!(s.fx.log.scrub_forget_frames(PRINCIPAL).is_err());
    let s = s.restart();
    let far = u64::MAX / 2;
    let expired =
        s.fx.log
            .expire_segments(crate::adapter::transparency_log::KEEP_FLOOR_DAYS, far)
            .expect("expiry");
    assert!(expired.is_empty(), "{expired:?}");
    assert!(s.fx.log.segment_registry().expect("registry")[0]
        .expired_at_ns
        .is_none());
    // Recovery finishes it, and then the segment may expire.
    assert_eq!(
        s.fx.log
            .recover_interrupted_scrubs()
            .expect("recover")
            .completed
            .len(),
        1
    );
}

/// Finding 4: activation waits while an operation begun on a dormant store is pending.
#[test]
fn activation_is_refused_while_a_dormant_operation_is_pending() {
    let s = with_segment(false);
    s.fx.log.stop_after(Step::AfterFirstTransaction);
    assert!(s.fx.log.scrub_forget_frames(PRINCIPAL).is_err());
    let s = s.restart_as(true, false);
    assert!(check_activation_allowed(&s.fx.reader()).is_err());
    assert_eq!(pending_ops(&s.fx.reader()).expect("ops").len(), 1);
    s.fx.log.recover_interrupted_scrubs().expect("recover");
    check_activation_allowed(&s.fx.reader()).expect("finished");
}

/// Finding 5: another principal's recovered frames are not this forget's to report.
#[test]
fn a_forget_does_not_report_the_frames_another_forgets_recovery_scrubbed() {
    let s = with_segment(false);
    s.fx.log.stop_after(Step::AfterFirstTransaction);
    assert!(s.fx.log.scrub_forget_frames(PRINCIPAL).is_err());
    let s = s.restart();
    // The forget of another principal completes the pending operation on its way.
    let (distillates, frames, _, _, _) = s.fx.log.scrub_forget_frames(OTHER).expect("forget other");
    assert!(!frames.contains(&hex_of(&s.full.frame_id)), "{frames:?}");
    assert!(
        !distillates.contains(&hex_of(&s.distillate.frame_id)),
        "{distillates:?}"
    );
    assert_eq!(
        pending_ops(&s.fx.reader()).expect("ops").len(),
        0,
        "but it did finish it"
    );
}

/// Finding 6: the scrub tells its caller what the operator must hear.
#[test]
fn a_forget_returns_its_unreceipted_frames_and_its_pending_truncate() {
    let fx = Fx::keyless_active();
    for n in 1..=2 {
        fx.put(&Row::sentinel(n));
    }
    fx.cycle();
    fx.log.set_scrub_truncate_wait(Duration::from_secs(1));
    fx.log
        .set_scrub_clock(Arc::new(super::bytes::StepClock::new()));
    let pinned = open_log_connection(&fx.db, LogRole::ReadOnly).expect("reader");
    pinned.execute_batch("BEGIN").expect("begin");
    pinned
        .query_row("SELECT count(*) FROM transparency_log", [], |r| {
            r.get::<_, i64>(0)
        })
        .expect("pin");
    fx.log.scrub_forget_frames(PRINCIPAL).expect("forget");
    let report = take_scrub_report().expect("a report for this thread");
    assert_eq!(report.scrub_unreceipted.len(), 2);
    assert!(report.scrub_wal_pending);
    assert!(take_scrub_report().is_none(), "read once");
}

/// Finding 7: on the straight path the staged file is hashed once, after it is written; the old
/// segment is hashed once against its manifest. Nothing is read back to be hashed again.
#[test]
fn the_straight_path_hashes_each_file_once() {
    let s = with_segment(true);
    scrub_protocol::HASH_PASSES.with(|n| n.set(0));
    s.fx.log.scrub_forget_frames(PRINCIPAL).expect("forget");
    let passes = scrub_protocol::HASH_PASSES.with(std::cell::Cell::get);
    assert_eq!(
        passes, 2,
        "the old segment against its manifest, the staged file once"
    );
}

/// Finding 10: a bad copy of a row nobody scrubbed is caught before the file is signed.
#[test]
fn a_staged_file_that_changed_an_untouched_row_or_a_side_row_is_refused() {
    let s = with_segment(true);
    s.fx.log.stop_after(Step::AfterFileStaged);
    assert!(s.fx.log.scrub_forget_frames(PRINCIPAL).is_err());
    let op = pending_ops(&s.fx.reader()).expect("ops").remove(0);
    let rows = scrub_protocol::decode_plan(&op.replacements).expect("plan");
    let segment = s.fx.log.segment_registry().expect("registry").remove(0);
    let dir = s.fx.log.segments_dir.clone().expect("dir");
    let current = dir.join(segment.file_name());
    let staged = dir.join(format!("{}.resealing", segment.file_name()));
    scrub_protocol::check_staged_file_for_test(&segment, &rows, &current, &staged)
        .expect("a good copy");
    let conn = open_log_connection(&staged, LogRole::Segment).expect("open");
    conn.execute(
        "UPDATE transparency_log SET to_spirit_id = 'x' WHERE frame_id = ?1",
        [s.kept.frame_id.as_slice()],
    )
    .expect("tamper");
    let refused = scrub_protocol::check_staged_file_for_test(&segment, &rows, &current, &staged)
        .expect_err("an untouched row differs");
    assert!(refused.to_string().contains("not scrubbed"), "{refused}");
    conn.execute(
        "UPDATE transparency_log SET to_spirit_id = ?2 WHERE frame_id = ?1",
        rusqlite::params![s.kept.frame_id.as_slice(), s.kept.to],
    )
    .expect("repair");
    conn.execute(
        "INSERT INTO transparency_log_retractions \
         (original_frame_id, retract_frame_id, retracted_at_ns) VALUES (x'00', x'01', 5)",
        [],
    )
    .expect("a stray side row");
    drop(conn);
    let refused = scrub_protocol::check_staged_file_for_test(&segment, &rows, &current, &staged)
        .expect_err("a side table differs");
    assert!(
        refused.to_string().contains("transparency_log_retractions"),
        "{refused}"
    );
}

/// Finding 11: `audit.segment.resealed` is journaled before the final transaction.
#[test]
fn the_resealed_journal_row_survives_a_kill_before_the_final_transaction() {
    let s = with_segment(false);
    s.fx.log.stop_after(Step::BeforeFinalTransaction);
    assert!(s.fx.log.scrub_forget_frames(PRINCIPAL).is_err());
    assert_eq!(
        s.fx.count("SELECT count(*) FROM transparency_log WHERE intent = 'audit.segment.resealed'"),
        1
    );
    let s = s.restart();
    s.fx.log.recover_interrupted_scrubs().expect("recover");
    super::live::assert_scrubbed(&s.fx.stored(&s.full.frame_id));
    assert_eq!(
        s.fx.count("SELECT count(*) FROM transparency_log WHERE intent = 'audit.segment.resealed'"),
        2,
        "at least once: the kill came before the final transaction, so recovery journals again"
    );
}
