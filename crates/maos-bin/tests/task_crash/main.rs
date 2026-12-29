//! Story 43.3 — the graded task-crash run: the frozen cases K01, K02, K07, K20 and K23 over a real `maos serve` Host built
//! with `--features crash-points`, killed (or, at a fault point, never killed) at the point the case names, and graded
//! by the evaluator in `--mode grade` terms.
//!
//! What makes it graded and not a measurement:
//! * the Host is armed at the case's own point (`MAOS_CRASH_POINT`) and the harness waits for its announce line on the
//!   Host's captured standard output; a kill point is then SIGKILLed, a fault point is left running;
//! * the ledger is read from the task store's file, once while the Host is dead (`ledger_at_kill`) and once after the
//!   final restart, never from an answer;
//! * deliveries are the `task-delivery <id>` lines the session loop prints when it takes a frame for the runner, over
//!   every life of the Host, never log rows;
//! * the result carries evidence files and their digests, which the evaluator recomputes.
//!
//! K23's `l1` has one delivery, made by the previous binary: it is read from the assignment row of the seeded legacy log
//! into `legacy_deliveries` (allowed only in a legacy import) and graded added to the runner's count.
//!
//! The run boots several real Hosts, so it is `#[ignore]`d:
//! `cargo test -p maos-bin --features crash-points --test task_crash -- --ignored --nocapture`.
//! Inference runs in replay mode, so no paid call is made. The result, report and evidence are written under
//! the cargo target's tmp directory (`task-crash-graded/`).
#![cfg(all(
    target_os = "linux",
    feature = "network",
    feature = "wasm-host",
    feature = "crash-points"
))]
#![forbid(unsafe_code)]

#[path = "../../../../tests/harness/registry_20_1.rs"]
mod support;

#[path = "../support/task_crash_host.rs"]
mod host;

#[path = "../../../maos-journey-test/tests/support/a2a_fixture.rs"]
mod a2a_fixture;

mod cases;
mod graded;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

use maos_eval::task_crash::evaluate::{evaluate, hooks_declared_in, Mode, Options};
use maos_eval::task_crash::results::{HostInfo, Results, RESULTS_SCHEMA};
use maos_eval::task_crash::Fixture;

/// The entries this harness implements.
const GRADED: [&str; 5] = ["K01", "K02", "K07", "K20", "K23"];

fn commit_of_tree() -> String {
    Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(support::root())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_else(|| "unknown".to_owned())
}

#[test]
#[ignore = "boots several real Hosts; run with --features crash-points -- --ignored"]
fn the_frozen_cases_k01_k02_k07_k20_and_k23_grade_on_a_real_host() {
    let root = support::root();
    let fixture = Fixture::load(&root.join("crates/maos-eval/fixtures/task-crash-v1"))
        .expect("the frozen task-crash fixture loads");
    // Its own directory: the single-case tests keep theirs beside it (`task-crash-graded/<case>`), and every `Out`
    // clears its directory, so tests that run in parallel must not share one.
    let out = graded::Out::new(
        PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join("task-crash-graded")
            .join("aggregate"),
    );

    let cases = vec![
        cases::k01::run(&out),
        cases::k02::run(&out),
        cases::k07::run(&out),
        cases::k20::run(&out),
        cases::k23::run(&out),
    ];
    let results = Results {
        schema: RESULTS_SCHEMA.to_owned(),
        revision: fixture.revision.clone(),
        host: HostInfo {
            commit: commit_of_tree(),
            build: "crash-points".to_owned(),
            ledger_source: "task_store_ledger".to_owned(),
            delivery_count_source: "runner".to_owned(),
        },
        cases,
    };
    let results_path = out.dir.join("results.json");
    std::fs::write(&results_path, serde_json::to_vec_pretty(&results).unwrap()).unwrap();

    // The register holds no digest while the row is a draft, so the in-test grade proves the fixture against itself;
    // the command-line grade (`task_crash_eval --mode grade --expect-tree-sha256 ...`) uses the register's.
    let options = Options {
        mode: Mode::Grade,
        expect_tree_sha256: Some(fixture.tree_sha256.clone()),
        hooks_declared: Some(
            hooks_declared_in(&root, &fixture).expect("scan the sources for hooks"),
        ),
        evidence_dir: Some(out.evidence_dir()),
        only: Some(
            GRADED
                .iter()
                .map(|id| (*id).to_owned())
                .collect::<BTreeSet<_>>(),
        ),
    };
    let report = evaluate(&fixture, &results, &options);
    std::fs::write(
        out.dir.join("report.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
    eprintln!("results: {}", results_path.display());
    // The Host wrote its ordering trace in every case that committed a task: the gate (`cargo xtask check-trace
    // target/.../task-crash-graded/*/traces/*.jsonl`) reads these, and each holds the commit its edges start from.
    let traces = std::fs::read_dir(out.dir.join("traces")).expect("the traces the Host wrote");
    let (mut committed, mut acknowledged, mut replayed) = (0, 0, 0);
    for trace in traces {
        let text = std::fs::read_to_string(trace.unwrap().path()).unwrap();
        committed += usize::from(text.contains("\"event\":\"store_commit\""));
        acknowledged += usize::from(text.contains("\"event\":\"acknowledge\""));
        replayed += usize::from(text.contains("\"event\":\"replay\""));
    }
    assert!(committed >= 3, "the Host's trace holds no store_commit");
    assert!(acknowledged >= 2, "the Host's trace holds no acknowledge");
    assert!(replayed >= 1, "the Host's trace holds no replay");
    let fatal: Vec<_> = report.all_findings().filter(|f| f.fatal).collect();
    assert!(report.ok(), "the graded run failed: {fatal:#?}");
    assert_eq!(report.verdict, "pass");
}

/// Grade one case alone (the grading rule of stories 43.4 and 43.5: the evaluator has no subset mode, and a graded run
/// with a missing case is an integrity failure, so a story's own test builds a one-case result file and asserts the
/// case's permitted set with the evaluator library; the full run is story 43.15's). The ordering trace the Host wrote
/// is kept beside the result for `cargo xtask check-trace`.
/// The frozen cases graded on observations only (`grading = "observations_only"` in the manifest).
const OBSERVATION_ONLY: [&str; 4] = ["K29", "K30", "K31", "K39"];

fn grade_one(
    case: &str,
    run: impl FnOnce(&graded::Out) -> maos_eval::task_crash::results::CaseResult,
) {
    let root = support::root();
    let fixture = Fixture::load(&root.join("crates/maos-eval/fixtures/task-crash-v1"))
        .expect("the frozen task-crash fixture loads");
    let out = graded::Out::new(
        PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join("task-crash-graded")
            .join(case.replace('/', "-")),
    );
    let result = run(&out);
    eprintln!("{case}: {:?}", result.note);
    let results = Results {
        schema: RESULTS_SCHEMA.to_owned(),
        revision: fixture.revision.clone(),
        host: HostInfo {
            commit: commit_of_tree(),
            build: "crash-points".to_owned(),
            ledger_source: "task_store_ledger".to_owned(),
            delivery_count_source: "runner".to_owned(),
        },
        cases: vec![result],
    };
    std::fs::write(
        out.dir.join("results.json"),
        serde_json::to_vec_pretty(&results).unwrap(),
    )
    .unwrap();
    let options = Options {
        mode: Mode::Grade,
        expect_tree_sha256: Some(fixture.tree_sha256.clone()),
        hooks_declared: Some(
            hooks_declared_in(&root, &fixture).expect("scan the sources for hooks"),
        ),
        evidence_dir: Some(out.evidence_dir()),
        only: Some(BTreeSet::from([case.to_owned()])),
    };
    let report = evaluate(&fixture, &results, &options);
    std::fs::write(
        out.dir.join("report.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
    // A case graded on its observations only names no task, so a run of that case alone has no committed id and the
    // evaluator's run-wide denominator rule cannot be met. That one finding is dropped for such a case; the run of
    // every case (story 43.15) has its denominator.
    let observed_only = OBSERVATION_ONLY.contains(&case);
    let fatal: Vec<_> = report
        .all_findings()
        .filter(|f| f.fatal && !(observed_only && f.kind == "denominator-empty"))
        .collect();
    assert!(fatal.is_empty(), "{case} failed the graded run: {fatal:#?}");
    assert!(
        observed_only || report.ok(),
        "{case} failed the graded run without a fatal finding"
    );
}

macro_rules! graded_case {
    ($name:ident, $case:literal, $module:ident) => {
        #[test]
        #[ignore = "boots real Hosts; run with --features crash-points -- --ignored"]
        fn $name() {
            grade_one($case, cases::$module::run);
        }
    };
}

/// The cases of story 43.6, each its own graded run.
macro_rules! terminal_case {
    ($name:ident, $case:literal, $run:ident) => {
        #[test]
        #[ignore = "boots real Hosts; run with --features crash-points -- --ignored"]
        fn $name() {
            grade_one($case, cases::terminal::$run);
        }
    };
}

terminal_case!(k14_ambiguous_terminal_commit_fences, "K14", k14);
terminal_case!(
    k15_kill_after_terminal_commit_before_terminal_row_completed,
    "K15/completed",
    k15_completed
);
terminal_case!(
    k15_kill_after_terminal_commit_before_terminal_row_halted,
    "K15/halted",
    k15_halted
);
terminal_case!(
    k15_kill_after_terminal_commit_before_terminal_row_failed,
    "K15/failed",
    k15_failed
);
terminal_case!(k16_kill_after_terminal_row_before_marker, "K16", k16);
terminal_case!(k17_kill_after_terminal_before_publication, "K17", k17);
terminal_case!(
    k36_claim_retirement_is_crash_safe_after_step_1,
    "K36/after_step_1",
    k36_step_1
);
terminal_case!(
    k36_claim_retirement_is_crash_safe_after_step_2,
    "K36/after_step_2",
    k36_step_2
);
terminal_case!(
    k36_claim_retirement_is_crash_safe_after_step_3,
    "K36/after_step_3",
    k36_step_3
);

/// The cases of story 43.10.
macro_rules! erase_case {
    ($name:ident, $case:literal, $run:ident) => {
        #[test]
        #[ignore = "boots real Hosts; run with --features crash-points -- --ignored"]
        fn $name() {
            grade_one($case, cases::erasing::$run);
        }
    };
}

erase_case!(k24_erase_kill_after_intent, "K24", k24);
erase_case!(k25_erase_kill_after_content_delete, "K25", k25);
erase_case!(
    k26_erase_kill_after_mapping_delete_and_tombstone_commit,
    "K26",
    k26
);
erase_case!(k27_erase_kill_before_wal_truncate, "K27", k27);
erase_case!(k28_erase_kill_after_completion, "K28", k28);
erase_case!(
    k38_erasing_a_live_task_fences_terminalizes_and_tombstones_with_its_deadline_late_runner_result,
    "K38/late_runner_result",
    k38_late_runner_result
);
erase_case!(
    k38_erasing_a_live_task_fences_terminalizes_and_tombstones_with_its_deadline_retry_during_window,
    "K38/retry_during_window",
    k38_retry_during_window
);

#[test]
#[ignore = "boots real Hosts; run with --features crash-points -- --ignored"]
fn a_legal_hold_keeps_a_principals_directed_tasks() {
    cases::erasing::a_legal_hold_keeps_the_tasks();
}

/// The cases of story 43.11.
macro_rules! restore_case {
    ($name:ident, $case:literal, $run:ident) => {
        #[test]
        #[ignore = "boots real Hosts; run with --features crash-points -- --ignored"]
        fn $name() {
            grade_one($case, cases::restore::$run);
        }
    };
}
restore_case!(k29_task_store_older_than_log_fences, "K29", k29);
restore_case!(k30_log_older_than_store_marker_fences, "K30", k30);
restore_case!(k31_missing_store_with_marker_fences, "K31", k31);
restore_case!(
    k37_log_restored_alone_to_before_dispatch_causes_zero_redeliveries,
    "K37",
    k37
);
restore_case!(
    k39_reboot_after_task_pruning_with_audit_rows_present_is_healthy,
    "K39",
    k39
);

/// The cases of story 43.8.
macro_rules! recovery_case {
    ($name:ident, $case:literal, $run:ident) => {
        #[test]
        #[ignore = "boots real Hosts; run with --features crash-points -- --ignored"]
        fn $name() {
            grade_one($case, cases::recovery::$run);
        }
    };
}

recovery_case!(
    k08_kill_after_attempt_row_before_dispatch_marker,
    "K08",
    k08
);
recovery_case!(k10_installed_task_killed_after_claim_fails, "K10", k10);
recovery_case!(
    k11_kill_mid_turn_installed,
    "K11/installed_unknown",
    k11_installed
);
recovery_case!(
    k12_kill_after_reply_row_unsafe,
    "K12/unsafe_class",
    k12_unsafe
);
recovery_case!(
    k13_unsafe_turn_halt_and_reply_then_kill_never_completed,
    "K13",
    k13
);
recovery_case!(k18_kill_inside_recovery_then_recover_twice, "K18", k18);
recovery_case!(
    k22_restart_with_installed_only,
    "K22/installed_only",
    k22_installed_only
);
recovery_case!(
    k22_restart_with_native_only,
    "K22/native_only",
    k22_native_only
);
recovery_case!(k22_restart_with_no_target, "K22/no_target", k22_no_target);
recovery_case!(
    k33_dispatched_unsafe_task_across_segment_expiry_fails,
    "K33",
    k33
);
recovery_case!(
    k35_recovered_task_needing_an_assertion_fails_before_any_dispatch,
    "K35",
    k35
);

/// The cases of story 43.8 that need an A2A peer.
macro_rules! peer_case {
    ($name:ident, $case:literal, $run:ident) => {
        #[test]
        #[ignore = "boots real Hosts; run with --features crash-points -- --ignored"]
        fn $name() {
            grade_one($case, cases::peer::$run);
        }
    };
}

peer_case!(
    k09_native_signal_task_killed_after_claim_is_rerun_once_without_inference,
    "K09",
    k09
);
peer_case!(
    k11_kill_mid_turn_native_peer_signal,
    "K11/native_peer_signal",
    k11_native
);
peer_case!(
    k12_kill_after_reply_row_peer_signal_safe,
    "K12/peer_signal_safe",
    k12_safe
);
peer_case!(k21_second_marked_dispatch_exhausts_retries, "K21", k21);
peer_case!(
    k32_second_attempt_never_marked_is_abandoned_and_a_third_runs,
    "K32",
    k32
);

peer_case!(
    k34_stale_attempt_cannot_finish_the_task_late_wire_reply,
    "K34/late_wire_reply",
    k34_late_wire_reply
);
peer_case!(
    k34_stale_attempt_cannot_finish_the_task_stale_store_proposal,
    "K34/stale_store_proposal",
    k34_stale_store_proposal
);

graded_case!(
    k03_kill_after_store_commit_before_acceptance_row,
    "K03",
    k03
);
graded_case!(k04_kill_inside_acceptance_append, "K04", k04);
graded_case!(k05_kill_after_acceptance_row_before_marker, "K05", k05);
graded_case!(k06_kill_after_marker_before_enqueue, "K06", k06);
graded_case!(k19_rotation_and_expiry_between_kill_and_restart, "K19", k19);
graded_case!(
    k40_acceptance_append_fault_fails_the_task_and_delivers_nothing,
    "K40",
    k40
);
graded_case!(
    k41_assignment_row_fault_refuses_the_dispatch_and_delivers_nothing,
    "K41",
    k41
);
