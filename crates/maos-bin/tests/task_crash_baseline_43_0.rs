//! Story 43.0 — the crash-injection baseline: how today's Host fares when a real `maos serve` is
//! killed at an event its transparency log shows (the accept row, the `TaskAssign` row, the reply row).
//!
//! This is a measurement, not a gate. It runs the cases the frozen fixture `task-crash-v1` marks
//! `today.runs`, reports every other case `not_reachable` (no hook exists on this revision), writes the
//! result file `maos.task-crash.result.v1` and asserts only that each case it ran reached its kill event.
//! It never asserts what the Host did afterwards: that is recorded, and `task_crash_eval --mode baseline`
//! turns it into the report, which can never read as a pass. A kill by the log event is an approximation
//! of the contract's named point; each case's `stands_in` says how.
//!
//! The run boots several real Hosts, so it is `#[ignore]`d. Run it with
//! `cargo test -p maos-bin --test task_crash_baseline_43_0 -- --ignored --nocapture`; the result file is
//! written to `$MAOS_TASK_CRASH_OUT` or `target/tmp/task-crash-baseline.json`. Inference runs in replay
//! mode, so no paid call is made.
#![cfg(all(target_os = "linux", feature = "network", feature = "wasm-host"))]
#![forbid(unsafe_code)]

#[path = "../../../tests/harness/registry_20_1.rs"]
mod support;

use maos_eval::task_crash::fixture::{Entry, Trigger};
use maos_eval::task_crash::kill::{kill_when, KillError};
use maos_eval::task_crash::results::{
    CaseResult, HostInfo, LedgerEntry, Results, Status, TaskResult, RESULTS_SCHEMA,
};
use maos_eval::task_crash::Fixture;
use rusqlite::{Connection, OpenFlags};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};
use support::{publish_artifact, root, sibling, InProcessServer, Scratch};

#[path = "support/task_crash_host.rs"]
mod host;
use host::{text, Cast, Host, ID, PROBE, WAIT};

// ---- the cases ----

/// A case that could not run on this revision: no data, status `not_reachable`.
fn not_reachable(entry: &Entry) -> CaseResult {
    CaseResult {
        id: entry.id.clone(),
        status: Status::NotReachable,
        trigger: None,
        preparation_ids: Vec::new(),
        ledger: Vec::new(),
        ledger_at_kill: None,
        evidence: Vec::new(),
        tasks: Vec::new(),
        observed: Vec::new(),
        not_measured: Vec::new(),
        rows_at_kill: Vec::new(),
        note: entry.today.reason.clone(),
    }
}

/// Split the entry's required observations into measured-and-held, and not measured. An observation the
/// harness measured and found false is in neither list, so the evaluator reports it missing.
fn judge(entry: &Entry, measure: impl Fn(&str) -> Option<bool>) -> (Vec<String>, Vec<String>) {
    let mut observed = Vec::new();
    let mut not_measured = Vec::new();
    for name in &entry.observations {
        match measure(name) {
            Some(true) => observed.push(name.clone()),
            Some(false) => {}
            None => not_measured.push(name.clone()),
        }
    }
    (observed, not_measured)
}

struct Run {
    /// The ledger read while the Host was dead, before the restart.
    ledger_at_kill: Vec<LedgerEntry>,
    /// Where the kill landed, or why it did not.
    killed: Result<(), KillError>,
    rows_at_kill: Vec<String>,
    ledger: Vec<LedgerEntry>,
    tasks: Vec<TaskResult>,
}

fn finish(
    entry: &Entry,
    run: Run,
    preparation: BTreeSet<String>,
    measure: impl Fn(&Run, &str) -> Option<bool>,
) -> CaseResult {
    let trigger = entry.today.trigger.map(|t| t.as_str().to_owned());
    let (status, note) = match &run.killed {
        Ok(()) => (Status::Reached, entry.today.stands_in.clone()),
        Err(e) => (
            Status::NotReached,
            Some(format!("the kill event never came: {e}")),
        ),
    };
    let (observed, not_measured) = if status == Status::Reached {
        judge(entry, |name| measure(&run, name))
    } else {
        (Vec::new(), Vec::new())
    };
    CaseResult {
        id: entry.id.clone(),
        status,
        trigger,
        preparation_ids: preparation.into_iter().collect(),
        ledger: run.ledger,
        ledger_at_kill: Some(run.ledger_at_kill),
        evidence: Vec::new(),
        tasks: run.tasks,
        observed,
        not_measured,
        rows_at_kill: run.rows_at_kill,
        note,
    }
}

fn labels_of(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(id, label)| ((*id).to_owned(), (*label).to_owned()))
        .collect()
}

/// A terminal outcome is one the epic's vocabulary has: `interrupted` is how today's Host reads a task it lost
/// track of, and the epic says it is never stored and never shown, so it is not terminal here.
fn is_terminal(task: &TaskResult) -> bool {
    task.outcomes.iter().any(|o| o != "interrupted")
}

fn terminal_outcome(run: &Run, id: &str) -> bool {
    run.tasks.iter().any(|t| t.id == id && is_terminal(t))
}

/// K07: the client holds the acknowledgement; kill as soon as the accept row is readable.
fn k07(entry: &Entry) -> CaseResult {
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot();
    let id = host.ask(&["k07"]);
    let none = BTreeSet::new();
    let killed = host.kill_at(Trigger::AcceptRow, &[id.clone()], &none);
    let rows_at_kill = host.rows_for(&[id.clone()]);
    let ledger_at_kill = host.ledger_entries(&labels_of(&[(id.as_str(), "t1")]), &none);
    host.boot();
    let acked = BTreeSet::from([id.clone()]);
    let (ledger, tasks) = host.gather(&labels_of(&[(id.as_str(), "t1")]), &acked, &none);
    host.stop("-TERM");
    let run = Run {
        ledger_at_kill,
        killed,
        rows_at_kill,
        ledger,
        tasks,
    };
    finish(entry, run, none, |run, name| match name {
        "terminal_state_visible_on_get_after_restart" => Some(terminal_outcome(run, &id)),
        _ => None,
    })
}

/// K11, installed Spirit: the runner is frozen once the session is warm, a task is asked, and the Host is
/// killed as soon as its `TaskAssign` row is readable: a turn is running and unanswered.
fn k11_installed(entry: &Entry) -> CaseResult {
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot();
    let warm = host.ask(&["warm the session"]);
    let done = host.finished(&warm);
    assert_eq!(
        done["state"], "completed",
        "the warm-up task must complete: {done}"
    );
    let runners = host.runners();
    assert!(!runners.is_empty(), "no runner under the Host");
    Host::signal_pids(&runners, "-STOP");
    let id = host.ask(&["recalls 300000"]);
    let preparation = BTreeSet::from([warm]);
    let killed = host.kill_at(Trigger::AssignmentRow, &[id.clone()], &preparation);
    let rows_at_kill = host.rows_for(&[id.clone()]);
    let ledger_at_kill = host.ledger_entries(&labels_of(&[(id.as_str(), "t1")]), &preparation);
    host.boot();
    let acked = BTreeSet::from([id.clone()]);
    let (ledger, tasks) = host.gather(&labels_of(&[(id.as_str(), "t1")]), &acked, &preparation);
    host.stop("-TERM");
    let run = Run {
        ledger_at_kill,
        killed,
        rows_at_kill,
        ledger,
        tasks,
    };
    finish(entry, run, preparation, |run, name| match name {
        // On this revision the attempt is the task: one TaskAssign row per id is "no redelivery".
        "no_redelivery_after_restart" => Some(
            run.tasks
                .iter()
                .all(|t| t.deliveries.values().sum::<u32>() <= 1),
        ),
        _ => None,
    })
}

/// K12, unsafe class: kill as soon as the reply row of the task is readable.
fn k12_unsafe(entry: &Entry) -> CaseResult {
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot();
    let id = host.ask(&["k12"]);
    let none = BTreeSet::new();
    let killed = host.kill_at(Trigger::ReplyRow, &[id.clone()], &none);
    let rows_at_kill = host.rows_for(&[id.clone()]);
    let ledger_at_kill = host.ledger_entries(&labels_of(&[(id.as_str(), "t1")]), &none);
    host.boot();
    let acked = BTreeSet::from([id.clone()]);
    let (ledger, tasks) = host.gather(&labels_of(&[(id.as_str(), "t1")]), &acked, &none);
    host.stop("-TERM");
    let run = Run {
        ledger_at_kill,
        killed,
        rows_at_kill,
        ledger,
        tasks,
    };
    // Whether a caller saw an answer before the commit needs a watching caller this harness does not have.
    finish(entry, run, none, |_, _| None)
}

/// K20: two identical keyed asks race; kill at the first accept row; retry the key once after the restart.
fn k20(entry: &Entry) -> CaseResult {
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot();
    let args = ["k20", "--key", "k20"];
    let first = host.ask_start(&args);
    let second = host.ask_start(&args);
    let none = BTreeSet::new();
    let killed = host.kill_at(Trigger::AcceptRow, &[], &none);
    let rows_at_kill = host.rows_for(&host.accepted_ids().into_iter().collect::<Vec<_>>());
    let ledger_at_kill = host.ledger_entries(&BTreeMap::new(), &none);
    let mut printed: Vec<String> = Vec::new();
    // What each racing ask was told, so the record shows whether the second one arrived at all.
    let mut asks_note = Vec::new();
    for (n, child) in [first, second].into_iter().enumerate() {
        match child.wait_with_output() {
            Ok(out) => {
                let id = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                asks_note.push(format!(
                    "ask {}: {}",
                    n + 1,
                    text(&out).replace('\n', " | ")
                ));
                if out.status.success() && id.len() == 26 {
                    printed.push(id);
                }
            }
            Err(e) => asks_note.push(format!("ask {}: {e}", n + 1)),
        }
    }
    host.boot();
    let retry = host.ctl(&["ask", ID, "k20", "--key", "k20"]);
    let retried = String::from_utf8_lossy(&retry.stdout).trim().to_owned();
    let retry_note = format!(
        "retry under the key after the restart: {}",
        text(&retry).replace('\n', " | ")
    );
    if retry.status.success() && retried.len() == 26 {
        printed.push(retried);
    }
    // Every id a caller was given for the key is that key's task; any other id in the ledger is `?`.
    let acked: BTreeSet<String> = printed.iter().cloned().collect();
    let labels: BTreeMap<String, String> = acked
        .iter()
        .map(|id| (id.clone(), "t1".to_owned()))
        .collect();
    let (ledger, tasks) = host.gather(&labels, &acked, &none);
    host.stop("-TERM");
    let run = Run {
        ledger_at_kill,
        killed,
        rows_at_kill,
        ledger,
        tasks,
    };
    let mut result = finish(entry, run, none, |run, name| match name {
        "both_callers_same_task_id" => Some(!acked.is_empty() && acked.len() == 1),
        "one_task_per_scoped_key" => {
            Some(run.ledger.iter().filter(|e| e.label == "t1").count() == 1)
        }
        _ => None,
    });
    result.note = Some(format!(
        "{} {} {retry_note}",
        result.note.unwrap_or_default(),
        asks_note.join(" ")
    ));
    result
}

/// The K22 control: the same kill, then a restart with the SAME cast. It separates "the task is lost because
/// its Spirit left the cast" from "this Host never answers `task show` for such a task".
fn k22_control() -> String {
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot();
    let id = host.ask(&["k22 control"]);
    let none = BTreeSet::new();
    let killed = host.kill_at(Trigger::AcceptRow, &[id.clone()], &none);
    host.boot();
    let shown = host.ctl(&["task", "show", &id]);
    host.stop("-TERM");
    format!(
        "control, same cast after the restart (kill {}): {}",
        if killed.is_ok() {
            "landed"
        } else {
            "did not land"
        },
        text(&shown).replace('\n', " | ")
    )
}

/// K22, native only: kill at the accept row of a task for the installed Spirit, then restart a cast that
/// holds only the native Spirit, so the task's target is gone.
fn k22_native_only(entry: &Entry) -> CaseResult {
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot();
    let id = host.ask(&["k22"]);
    let none = BTreeSet::new();
    let killed = host.kill_at(Trigger::AcceptRow, &[id.clone()], &none);
    let rows_at_kill = host.rows_for(&[id.clone()]);
    let ledger_at_kill = host.ledger_entries(&labels_of(&[(id.as_str(), "t1")]), &none);
    host.set_cast(Cast {
        installed: false,
        native: true,
    });
    host.boot();
    let acked = BTreeSet::from([id.clone()]);
    let (ledger, tasks) = host.gather(&labels_of(&[(id.as_str(), "t1")]), &acked, &none);
    let shown = host.ctl(&["task", "show", &id]);
    host.stop("-TERM");
    let run = Run {
        ledger_at_kill,
        killed,
        rows_at_kill,
        ledger,
        tasks,
    };
    let mut result = finish(entry, run, none, |run, name| match name {
        "no_task_left_non_terminal" => Some(run.tasks.iter().all(is_terminal)),
        _ => None,
    });
    result.note = Some(format!(
        "{} task show after the restart: {} {}",
        result.note.unwrap_or_default(),
        text(&shown).replace('\n', " | "),
        k22_control()
    ));
    result
}

/// The cases this harness implements. The fixture's `today.runs` set must equal this list.
const IMPLEMENTED: [&str; 5] = [
    "K07",
    "K11/installed_unknown",
    "K12/unsafe_class",
    "K20",
    "K22/native_only",
];

fn commit_of_tree() -> String {
    Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(root())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_else(|| "unknown".to_owned())
}

#[test]
#[ignore = "measurement run: boots several real Hosts; see docs/testing/e43-task-crash-baseline.md"]
fn record_the_task_crash_baseline() {
    let fixture = Fixture::load(&root().join("crates/maos-eval/fixtures/task-crash-v1"))
        .expect("the frozen task-crash fixture loads");
    let runnable: BTreeSet<&str> = fixture
        .cases
        .entries
        .iter()
        .filter(|e| e.today.runs)
        .map(|e| e.id.as_str())
        .collect();
    assert_eq!(
        runnable,
        IMPLEMENTED.iter().copied().collect::<BTreeSet<_>>(),
        "the fixture's cases that run today and the cases this harness implements must be the same set"
    );

    let mut cases = Vec::new();
    for entry in &fixture.cases.entries {
        let case = match entry.id.as_str() {
            "K07" => k07(entry),
            "K11/installed_unknown" => k11_installed(entry),
            "K12/unsafe_class" => k12_unsafe(entry),
            "K20" => k20(entry),
            "K22/native_only" => k22_native_only(entry),
            _ => not_reachable(entry),
        };
        eprintln!(
            "{}: {:?}, ledger {:?}",
            case.id,
            case.status,
            case.ledger.iter().map(|l| &l.id).collect::<Vec<_>>()
        );
        cases.push(case);
    }
    let results = Results {
        schema: RESULTS_SCHEMA.to_owned(),
        revision: fixture.revision.clone(),
        host: HostInfo {
            commit: commit_of_tree(),
            build: "shipped".to_owned(),
            ledger_source: "transparency_log_accept_rows".to_owned(),
            delivery_count_source: "task_assign_rows".to_owned(),
        },
        cases,
    };
    let out = std::env::var_os("MAOS_TASK_CRASH_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("task-crash-baseline.json")
        });
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();
    std::fs::write(&out, serde_json::to_vec_pretty(&results).unwrap()).unwrap();
    eprintln!("result file: {}", out.display());

    // The harness's own integrity: every case it ran reached its kill event. What the Host then did is
    // recorded, never asserted.
    for case in &results.cases {
        let ran = IMPLEMENTED.contains(&case.id.as_str());
        let want = if ran {
            Status::Reached
        } else {
            Status::NotReachable
        };
        assert_eq!(case.status, want, "{}: {:?}", case.id, case.note);
    }
}
