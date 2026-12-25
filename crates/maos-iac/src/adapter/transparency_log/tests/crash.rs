//! A kill after each durable step of a sealed scrub, and what recovery does about it.
//!
//! A kill is a test hook that stops the protocol at a named step with nothing cleaned up; the next
//! adapter on the same files is what a restarted Host sees. Nothing here depends on timing.

use super::sealed::{assert_finished, with_segment, Sealed};
use super::*;
use maos_tlog::op::{pending_ops, Phase};
use scrub_protocol::{decode_plan, encode_plan, Step};

struct Case {
    /// Where the process died.
    step: Step,
    /// The phase the `tlog_op` row records then; `None`: the first transaction never committed.
    phase: Option<Phase>,
    /// What recovery does, in order.
    recovery: &'static [&'static str],
}

const CASES: [Case; 10] = [
    // Inside the first transaction: rolled back, so nothing exists. The forget runs again.
    Case {
        step: Step::InsideFirstTransaction,
        phase: None,
        recovery: &[],
    },
    // The row is durable and nothing is staged.
    Case {
        step: Step::AfterFirstTransaction,
        phase: Some(Phase::Shredded),
        recovery: &[
            "stage_file",
            "stage_manifest",
            "renames",
            "final_transaction",
        ],
    },
    // The staged file exists but the phase does not say so: staged again from the old file.
    Case {
        step: Step::AfterFileStaged,
        phase: Some(Phase::Shredded),
        recovery: &[
            "stage_file",
            "stage_manifest",
            "renames",
            "final_transaction",
        ],
    },
    Case {
        step: Step::AfterStagedPhase,
        phase: Some(Phase::Staged),
        recovery: &["stage_manifest", "renames", "final_transaction"],
    },
    Case {
        step: Step::AfterManifestWritten,
        phase: Some(Phase::Staged),
        recovery: &["stage_manifest", "renames", "final_transaction"],
    },
    Case {
        step: Step::AfterManifestStagedPhase,
        phase: Some(Phase::ManifestStaged),
        recovery: &["renames", "final_transaction"],
    },
    // The file is renamed and the manifest is not.
    Case {
        step: Step::BetweenRenames,
        phase: Some(Phase::ManifestStaged),
        recovery: &["renames", "final_transaction"],
    },
    // Both are renamed and the phase does not say so: the renames are redone as no-ops, by digest.
    Case {
        step: Step::AfterRenames,
        phase: Some(Phase::ManifestStaged),
        recovery: &["renames", "final_transaction"],
    },
    Case {
        step: Step::AfterRenamedPhase,
        phase: Some(Phase::Renamed),
        recovery: &["final_transaction"],
    },
    Case {
        step: Step::BeforeFinalTransaction,
        phase: Some(Phase::Renamed),
        recovery: &["final_transaction"],
    },
];

fn pending(fx: &Fx) -> Vec<maos_tlog::op::Op> {
    pending_ops(&fx.log.inner.lock().conn).expect("ops")
}

/// A sealed scrub killed right after its first transaction, as a restarted Host finds it.
fn killed_after_the_first_transaction() -> (Sealed, [u8; 32]) {
    let s = with_segment(true);
    let root = s.fx.state().signed_root.expect("head");
    s.fx.log.stop_after(Step::AfterFirstTransaction);
    assert!(s.fx.log.scrub_forget_frames(PRINCIPAL).is_err());
    (s.restart(), root)
}

#[test]
fn recovery_completes_or_undoes_a_sealed_scrub_killed_at_every_step() {
    for case in CASES {
        let s = with_segment(true);
        let root = s.fx.state().signed_root.expect("head");
        let files = s.fx.segment_files();
        let log = s.fx.live_dump();
        s.fx.log.stop_after(case.step);
        assert!(
            s.fx.log.scrub_forget_frames(PRINCIPAL).is_err(),
            "{:?}",
            case.step
        );

        // What the dead process left.
        let ops = pending(&s.fx);
        assert_eq!(
            ops.first().map(|op| op.phase),
            case.phase,
            "{:?}",
            case.step
        );
        match case.phase {
            None => {
                assert_eq!(s.fx.segment_files(), files, "nothing was staged");
                assert_eq!(s.fx.live_dump(), log, "no request, no marker");
                assert_eq!(s.fx.count("SELECT count(*) FROM tlog_receipt"), 0);
            }
            Some(_) => {
                // The record holds replacement bodies only, never an original (E36-REQ-198).
                let blob = String::from_utf8_lossy(&ops[0].replacements).into_owned();
                for original in [PAYLOAD, PRINCIPAL, FROM, TO, INTENT, CORRELATION] {
                    assert!(
                        !blob.contains(original),
                        "{:?}: the record holds `{original}`",
                        case.step
                    );
                }
                assert!(
                    blob.contains(OTHER_PRINCIPAL),
                    "the dimensional replacement keeps the other principal"
                );
            }
        }

        // The restarted Host finishes it, or, when nothing was durable, runs the forget again.
        let s = s.restart();
        let report = s.fx.log.recover_interrupted_scrubs().expect("recover");
        match case.phase {
            None => {
                assert!(report.completed.is_empty() && report.stalled.is_empty());
                s.fx.log
                    .scrub_forget_frames(PRINCIPAL)
                    .expect("forget again");
            }
            Some(_) => {
                assert!(
                    report.stalled.is_empty(),
                    "{:?}: {:?}",
                    case.step,
                    report.stalled
                );
                assert_eq!(report.steps.len(), 1);
                assert_eq!(report.steps[0].1, case.recovery, "{:?}", case.step);
            }
        }
        assert_finished(&s, root);
        assert_eq!(
            s.fx.log
                .erasure_state()
                .expect("state")
                .degraded_erasure_recovery,
            None
        );
    }
}

const OTHER_PRINCIPAL: &str = super::sealed::OTHER;

#[test]
fn recovery_stalls_without_the_audit_key_and_resumes_when_it_returns() {
    let (s, root) = killed_after_the_first_transaction();
    let files = s.fx.segment_files();
    s.fx.sealer.fail.store(true, Ordering::SeqCst);
    let report = s.fx.log.recover_interrupted_scrubs().expect("recover");
    assert_eq!((report.completed.len(), report.stalled.len()), (0, 1));
    // The file was staged before the manifest could not be signed.
    assert_eq!(
        pending(&s.fx)[0].phase,
        Phase::Staged,
        "it stopped at the manifest"
    );
    assert_eq!(
        s.fx.segment_files().len(),
        files.len() + 1,
        "only the staged file was added"
    );
    let state = s.fx.log.erasure_state().expect("state");
    let stuck = state
        .degraded_erasure_recovery
        .expect("degraded_erasure_recovery");
    assert_eq!(
        (stuck.seq, stuck.phase, stuck.first_id, stuck.last_id),
        (1, "staged", 1, 4)
    );
    assert!(stuck.stalled.is_some());
    // A second forget does not run past a pending operation.
    assert!(s.fx.log.scrub_forget_frames(PRINCIPAL).is_err());
    s.fx.sealer.fail.store(false, Ordering::SeqCst);
    let report = s.fx.log.recover_interrupted_scrubs().expect("recover");
    assert_eq!(report.completed.len(), 1);
    assert_finished(&s, root);
}

#[test]
fn recovery_does_not_advance_a_damaged_segment_or_an_altered_replacement() {
    let (s, root) = killed_after_the_first_transaction();
    let dir = s.fx.log.segments_dir.clone().expect("dir");
    let segment = dir.join("0000000001.sqlite");

    // The old segment no longer matches the digest its manifest signs.
    let original = std::fs::read(&segment).expect("segment");
    let mut damaged = original.clone();
    let last = damaged.len() - 1;
    damaged[last] ^= 0x01;
    std::fs::write(&segment, &damaged).expect("damage");
    let report = s.fx.log.recover_interrupted_scrubs().expect("recover");
    assert_eq!(report.stalled.len(), 1, "{report:?}");
    assert!(
        report.stalled[0].1.contains("manifest signs"),
        "{}",
        report.stalled[0].1
    );
    assert_eq!(pending(&s.fx)[0].phase, Phase::Shredded);
    std::fs::write(&segment, &original).expect("repair");

    // A stored replacement altered with its own digest repaired is not the one the receipt names.
    let blob = pending(&s.fx)[0].replacements.clone();
    let mut rows = decode_plan(&blob).expect("plan");
    rows[0].body = br#"{"redacted":true,"reason":"altered","original_kind":3}"#.to_vec();
    let altered = encode_plan(&rows).expect("encode");
    let set = |bytes: &[u8]| {
        s.fx.log
            .inner
            .lock()
            .conn
            .execute("UPDATE tlog_op SET replacements = ?1", [bytes])
            .expect("update");
    };
    set(&altered);
    let report = s.fx.log.recover_interrupted_scrubs().expect("recover");
    assert_eq!(report.stalled.len(), 1);
    assert!(
        report.stalled[0].1.contains("receipt"),
        "{}",
        report.stalled[0].1
    );
    assert_eq!(
        pending(&s.fx)[0].phase,
        Phase::Shredded,
        "an altered replacement is not advanced"
    );
    assert_eq!(
        std::fs::read(&segment).expect("segment"),
        original,
        "and the segment is untouched"
    );

    // A body changed without its digest is damaged before any receipt is looked at.
    let mut torn = blob.clone();
    // The first body starts after the magic, the count and one row's id, kind, digest and length.
    torn[6 + 4 + 16 + 8 + 8 + 32 + 4 + 2] ^= 0x01;
    set(&torn);
    assert_eq!(
        s.fx.log
            .recover_interrupted_scrubs()
            .expect("recover")
            .stalled
            .len(),
        1
    );

    // Put the record back: recovery finishes.
    set(&blob);
    let report = s.fx.log.recover_interrupted_scrubs().expect("recover");
    assert_eq!(report.completed.len(), 1, "{report:?}");
    assert_finished(&s, root);
}

#[test]
fn a_damaged_or_missing_staged_artifact_is_built_again_from_the_old_file() {
    // A damaged staged file after `staged`.
    let s = with_segment(true);
    let root = s.fx.state().signed_root.expect("head");
    s.fx.log.stop_after(Step::AfterStagedPhase);
    assert!(s.fx.log.scrub_forget_frames(PRINCIPAL).is_err());
    let s = s.restart();
    let dir = s.fx.log.segments_dir.clone().expect("dir");
    let staged = dir.join("0000000001.sqlite.resealing");
    let mut bytes = std::fs::read(&staged).expect("staged");
    bytes.push(0);
    std::fs::write(&staged, bytes).expect("damage");
    let report = s.fx.log.recover_interrupted_scrubs().expect("recover");
    assert_eq!(
        report.steps[0].1,
        [
            "restage_after_damage",
            "stage_file",
            "stage_manifest",
            "renames",
            "final_transaction"
        ]
    );
    assert_finished(&s, root);

    // A missing staged manifest after `manifest_staged`.
    let s = with_segment(true);
    let root = s.fx.state().signed_root.expect("head");
    s.fx.log.stop_after(Step::AfterManifestStagedPhase);
    assert!(s.fx.log.scrub_forget_frames(PRINCIPAL).is_err());
    let s = s.restart();
    let dir = s.fx.log.segments_dir.clone().expect("dir");
    std::fs::remove_file(dir.join("0000000001.manifest.json.resealing")).expect("remove");
    let report = s.fx.log.recover_interrupted_scrubs().expect("recover");
    assert_eq!(
        report.steps[0].1,
        [
            "resign_manifest",
            "stage_manifest",
            "renames",
            "final_transaction"
        ]
    );
    assert_finished(&s, root);
}

/// Windows before the operation's id range go on; the one that overlaps it waits.
#[test]
fn only_the_windows_that_overlap_a_pending_operation_wait() {
    let fx = Fx::active();
    // A rotation always leaves the newest live row, so each segment has a live row after it.
    fx.put_many((1..=1031).map(Row::numbered));
    fx.rotate(1030);
    let full = Row::sentinel(1);
    let distillate = Row::sentinel(2).kind(11).payload(&format!(
        r#"{{"summary":"about {PRINCIPAL}","source_log_ref":[]}}"#
    ));
    fx.put(&full);
    fx.put(&distillate);
    fx.put(&Row::numbered(5000));
    fx.rotate(1033);
    fx.log.stop_after(Step::AfterFirstTransaction);
    assert!(fx.log.scrub_forget_frames(PRINCIPAL).is_err());
    let fx = fx.restart();

    let report = fx.cycle();
    assert_eq!(report.stop, maos_tlog::Stop::Stalled, "{report:?}");
    assert_eq!(
        report.leaves, 1024,
        "the window before the range was installed"
    );
    let state = fx.state();
    assert_eq!(
        (state.leaf_count, state.signed_size),
        (1024, Some(1024)),
        "and its head signed"
    );
    assert_eq!(
        fx.log
            .erasure_state()
            .expect("state")
            .degraded_erasure_recovery
            .map(|p| (p.first_id, p.last_id)),
        Some((1031, 1033))
    );

    let report = fx.log.recover_interrupted_scrubs().expect("recover");
    assert_eq!(report.completed.len(), 1);
    let report = fx.cycle();
    assert_eq!(report.stop, maos_tlog::Stop::CaughtUp);
    assert!(fx.state().leaf_count >= 1034);
    assert_eq!(fx.recomputed_root(), fx.state().signed_root.expect("head"));
    assert_scrubbed_pair(&fx, &full, &distillate);
}

fn assert_scrubbed_pair(fx: &Fx, a: &Row, b: &Row) {
    super::live::assert_scrubbed(&fx.stored(&a.frame_id));
    super::live::assert_scrubbed(&fx.stored(&b.frame_id));
}
