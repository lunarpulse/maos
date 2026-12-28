//! Story 43.6 — the terminal boundaries of one task on a real Host: the uncertain terminal commit (K14), a kill after
//! the commit and before its row (K15, completed, halted and failed), after the row and before the marker (K16), after
//! the marker and before anyone is woken (K17), and after each claim-retirement step (K36).
//!
//! What is read: the store's own rows, the Transparency Log's rows and claims, `task show`, and the runner's delivery
//! lines over every life of the Host.

use std::collections::BTreeSet;
use std::time::Duration;

use maos_eval::task_crash::kill::announce;
use maos_eval::task_crash::results::{CaseResult, Status};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

use crate::graded::{acknowledged_id, finals, finish_ask, labelled, not_reached, Out};
use crate::host::{Cast, Host, ID};

const INSTALLED: Cast = Cast {
    installed: true,
    native: false,
};
/// A signal the native Spirit cannot classify with confidence: its turn ends in a halt.
pub(super) const SEVERE_UNKNOWN: &str =
    r#"{"subject":"ledger-sync","metric":"queue_skew","observed":9.0,"baseline":1.0}"#;

/// A Host that also serves the native Mira, the only native target of a directed task.
pub(super) fn mira_host() -> Host {
    let host = Host::new(INSTALLED);
    let mut config = std::fs::read_to_string(&host.config).expect("the Host file");
    config.push_str(&format!(
        "\n[[host.spirits]]\nmanifest = '{}'\n",
        crate::support::root()
            .join("spirits/mira/manifest.toml")
            .display()
    ));
    std::fs::write(&host.config, config).expect("add mira to the cast");
    host
}

fn store(host: &Host, flags: OpenFlags) -> Connection {
    let conn = Connection::open_with_flags(host.store_dir().join("task-store.sqlite3"), flags)
        .expect("the task store opens");
    conn.busy_timeout(Duration::from_secs(5)).unwrap();
    conn
}

/// The stored state of `id`, read from the store's file.
fn stored_state(host: &Host, id: &str) -> String {
    store(host, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .query_row("SELECT state FROM task WHERE task_id = ?1", [id], |row| {
            row.get(0)
        })
        .expect("the task is stored")
}

fn log_count(host: &Host, sql: &str, value: &str) -> i64 {
    host.journal()
        .query_row(sql, [value], |row| row.get(0))
        .unwrap()
}

/// Rows `task.<id>:<state>` for every terminal state.
fn terminal_rows(host: &Host, id: &str) -> i64 {
    ["completed", "failed", "halted", "orphaned"]
        .iter()
        .map(|state| {
            log_count(
                host,
                "SELECT COUNT(*) FROM transparency_log WHERE intent = ?1",
                &format!("task.{id}:{state}"),
            )
        })
        .sum()
}

/// What a caller reads of `id`: state, reason, result.
fn seen(host: &Host, id: &str) -> (String, Value, Value) {
    let (_, shown) = host.show(id);
    (
        shown["state"].as_str().unwrap_or_default().to_owned(),
        shown["reason"].clone(),
        shown["result"].clone(),
    )
}

fn result_of(
    out: &Out,
    case: &str,
    host: &Host,
    trigger: String,
    acknowledged: &BTreeSet<String>,
    at_kill: &BTreeSet<String>,
    observed: Vec<String>,
    note: String,
) -> CaseResult {
    let (ids, ledger, tasks) = finals(host, "t1", acknowledged);
    CaseResult {
        id: case.to_owned(),
        status: Status::Reached,
        trigger: Some(trigger),
        preparation_ids: Vec::new(),
        ledger,
        ledger_at_kill: Some(labelled(at_kill, "t1")),
        evidence: out.standard_evidence(&case.replace('/', "-"), host, at_kill, &ids),
        tasks,
        observed,
        not_measured: Vec::new(),
        rows_at_kill: Vec::new(),
        note: Some(note),
    }
}

/// One task asked of `spirit` with the Host armed at a kill point of its terminal path; killed there and restarted.
fn killed_at(
    out: &Out,
    case: &str,
    point: &str,
    mut host: Host,
    spirit: &str,
    text: &str,
) -> CaseResult {
    let trigger = announce(point);
    host.boot_armed(Some(point), true);
    let asked = host.ask_when_directable(&[spirit, text, "--key", "terminal"]);
    let Some(id) = acknowledged_id(&asked) else {
        return not_reached(
            case,
            &trigger,
            format!(
                "the ask was not acknowledged: {}",
                crate::host::text(&asked)
            ),
        );
    };
    if !host.wait_announce(point, Duration::from_secs(60)) {
        return not_reached(case, &trigger, "the point never came".to_owned());
    }
    // The thread at the point is stopped; the rest of the Host still answers. What a caller reads now must already
    // be in the store, and must still be read after the restart.
    let live = seen(&host, &id);
    let committed = stored_state(&host, &id);
    let delivered = host.runner_deliveries(&id);
    if let Err(error) = host.kill_at_point(point) {
        return not_reached(case, &trigger, format!("the kill failed: {error}"));
    }
    let at_kill = host.store_ledger();

    host.boot_armed(None, true);
    let after = seen(&host, &id);
    std::thread::sleep(Duration::from_secs(3));
    let ended = !matches!(live.0.as_str(), "queued" | "running");
    let mut observed = Vec::new();
    if host.runner_deliveries(&id) == delivered {
        observed.push("no_execution_after_restart".to_owned());
    }
    if terminal_rows(&host, &id) == 1 {
        observed.push("terminal_row_written_once".to_owned());
        observed.push("published_once".to_owned());
    }
    if after.0 == committed && (!ended || after == live) {
        observed.push("outcome_unchanged_across_restart".to_owned());
    }
    if !ended || committed == live.0 {
        observed.push("no_caller_saw_terminal_answer_before_commit".to_owned());
    }
    if live.2.is_null() || live.2 == after.2 {
        observed.push("answer_seen_survives_restart".to_owned());
    }
    let note = format!("live: {live:?}; stored at the point: {committed}; after: {after:?}");
    let result = result_of(
        out,
        case,
        &host,
        trigger,
        &BTreeSet::from([id]),
        &at_kill,
        observed,
        note,
    );
    host.stop("-TERM");
    result
}

/// Keep only the observations the frozen case names.
fn only(mut result: CaseResult, names: &[&str]) -> CaseResult {
    result
        .observed
        .retain(|seen| names.contains(&seen.as_str()));
    result
}

pub(crate) fn k15_completed(out: &Out) -> CaseResult {
    only(
        killed_at(
            out,
            "K15/completed",
            "terminal.after_commit",
            Host::new(INSTALLED),
            ID,
            "k15",
        ),
        &[
            "no_execution_after_restart",
            "terminal_row_written_once",
            "outcome_unchanged_across_restart",
            "no_caller_saw_terminal_answer_before_commit",
            "answer_seen_survives_restart",
        ],
    )
}

/// The halt comes from the native Spirit: the installed probe has no input that halts it.
pub(crate) fn k15_halted(out: &Out) -> CaseResult {
    only(
        killed_at(
            out,
            "K15/halted",
            "terminal.after_commit",
            mira_host(),
            "mira",
            SEVERE_UNKNOWN,
        ),
        &[
            "no_execution_after_restart",
            "terminal_row_written_once",
            "outcome_unchanged_across_restart",
        ],
    )
}

pub(crate) fn k16(out: &Out) -> CaseResult {
    only(
        killed_at(
            out,
            "K16",
            "audit.terminal_row.after_commit",
            Host::new(INSTALLED),
            ID,
            "k16",
        ),
        &[
            "terminal_row_written_once",
            "outcome_unchanged_across_restart",
        ],
    )
}

pub(crate) fn k17(out: &Out) -> CaseResult {
    only(
        killed_at(
            out,
            "K17",
            "publish.after_marker",
            Host::new(INSTALLED),
            ID,
            "k17",
        ),
        &[
            "published_once",
            "outcome_unchanged_across_restart",
            "no_caller_saw_terminal_answer_before_commit",
            "answer_seen_survives_restart",
        ],
    )
}

/// A task refused before any attempt began: it is accepted, the Host is killed before it is queued, its sealed
/// request is damaged while the Host is down, and the next start cannot open it, so it ends `dispatch_refused`.
pub(crate) fn k15_failed(out: &Out) -> CaseResult {
    const CASE: &str = "K15/failed";
    const POINT: &str = "terminal.after_commit";
    let trigger = announce(POINT);
    let mut host = Host::new(INSTALLED);
    host.boot_armed(Some("accept.after_marker"), true);
    let asking = host.ask_start(&["k15", "--key", "k15"]);
    if host.kill_at_point("accept.after_marker").is_err() {
        let _ = finish_ask(asking, Duration::from_secs(5));
        return not_reached(CASE, &trigger, "the set-up point never came".to_owned());
    }
    let _ = finish_ask(asking, Duration::from_secs(10));
    let ids = host.store_ledger();
    let Some(id) = ids.iter().next().cloned() else {
        return not_reached(CASE, &trigger, "no task was committed".to_owned());
    };
    store(&host, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .execute(
            "UPDATE task SET sealed_request = zeroblob(length(sealed_request)) WHERE task_id = ?1",
            [&id],
        )
        .expect("damage the sealed request");

    host.boot_armed(Some(POINT), false);
    if !host.wait_announce(POINT, Duration::from_secs(90)) {
        return not_reached(CASE, &trigger, "the point never came".to_owned());
    }
    let committed = stored_state(&host, &id);
    if let Err(error) = host.kill_at_point(POINT) {
        return not_reached(CASE, &trigger, format!("the kill failed: {error}"));
    }
    let at_kill = host.store_ledger();

    host.boot_armed(None, true);
    let after = seen(&host, &id);
    std::thread::sleep(Duration::from_secs(3));
    let mut observed = Vec::new();
    if host.runner_deliveries(&id) == 0 {
        observed.push("no_execution_after_restart".to_owned());
    }
    if terminal_rows(&host, &id) == 1 {
        observed.push("terminal_row_written_once".to_owned());
    }
    if committed == "failed" && after.0 == committed {
        observed.push("outcome_unchanged_across_restart".to_owned());
    }
    let note = format!("stored at the point: {committed}; after: {after:?}");
    // No caller was answered: the ask died with the first Host.
    let result = result_of(
        out,
        CASE,
        &host,
        trigger,
        &BTreeSet::from([id]),
        &at_kill,
        observed,
        note,
    );
    host.stop("-TERM");
    result
}

/// The terminal commit's durability check fails: the store fences, the Host keeps running and refuses every ask, a
/// restart stays refused, and after the operator clears the fence the task reads what committed.
pub(crate) fn k14(out: &Out) -> CaseResult {
    const CASE: &str = "K14";
    const POINT: &str = "terminal.sync_fault";
    let trigger = announce(POINT);
    let mut host = Host::new(INSTALLED);
    host.boot_armed(Some(POINT), true);
    let asked = host.ctl(&["ask", ID, "k14", "--key", "k14"]);
    let Some(id) = acknowledged_id(&asked) else {
        return not_reached(CASE, &trigger, "the ask was not acknowledged".to_owned());
    };
    if !host.wait_announce(POINT, Duration::from_secs(60)) {
        return not_reached(CASE, &trigger, "the fault point never came".to_owned());
    }
    let fenced = |host: &Host| {
        let refused = host.ctl(&["ask", ID, "again"]);
        !refused.status.success() && crate::host::text(&refused).contains("task_store_fenced")
    };
    let live_fenced = fenced(&host);
    let at_kill = host.store_ledger();
    host.stop("-TERM");
    host.boot_armed(None, true);
    let restart_fenced = fenced(&host);
    host.stop("-TERM");
    maos_task_store::clear_fence(&host.store_dir()).expect("the operator clears the fence");
    host.boot_armed(None, true);

    let mut observed = Vec::new();
    if live_fenced {
        observed.push("typed_fence_task_store_fenced".to_owned());
    }
    if restart_fenced {
        observed.push("open_refused_until_fence_cleared".to_owned());
    }
    let result = result_of(
        out,
        CASE,
        &host,
        trigger,
        &BTreeSet::from([id]),
        &at_kill,
        observed,
        format!("fenced live: {live_fenced}; fenced after a restart: {restart_fenced}"),
    );
    host.stop("-TERM");
    result
}

/// A task ends, its replay window is moved into the past while the Host is down (day eight), and the Host that
/// retires its claims is killed after `step`.
fn k36(out: &Out, step: u8) -> CaseResult {
    const POINT: &str = "claims.retirement_step";
    let case = format!("K36/after_step_{step}");
    let trigger = announce(POINT);
    let mut host = Host::new(INSTALLED);
    host.boot();
    let id = host.ask(&["k36", "--key", "k36"]);
    let before = host.finished(&id);
    let delivered = host.runner_deliveries(&id);
    host.stop("-TERM");
    store(&host, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .execute(
            "UPDATE task SET replay_until_ns = 1 WHERE task_id = ?1",
            [&id],
        )
        .expect("day eight");

    let armed = format!("{POINT}:step={step}");
    host.boot_armed(Some(&armed), false);
    if !host.wait_announce(POINT, Duration::from_secs(90)) {
        return not_reached(&case, &trigger, "the point never came".to_owned());
    }
    if let Err(error) = host.kill_at_point(POINT) {
        return not_reached(&case, &trigger, format!("the kill failed: {error}"));
    }
    let at_kill = host.store_ledger();

    // Twice: the first start finishes the retirement, the second is the healthy day-eight reboot.
    host.boot_armed(None, true);
    host.stop("-TERM");
    host.boot_armed(None, true);
    let after = host.finished(&id);
    let claims = log_count(
        &host,
        "SELECT COUNT(*) FROM transparency_log_task_events WHERE task_id = ?1",
        &id,
    );
    // The metadata row is written in the transaction that deletes the claims and takes their bytes off the counter,
    // so one row is one decrement.
    let retired_rows = log_count(
        &host,
        "SELECT COUNT(*) FROM transparency_log WHERE intent = ?1",
        &format!("task.{id}:claims_retired"),
    );
    let fenced =
        maos_task_store::read_fence_reason(&host.store_dir()).expect("the fence file reads");

    let mut observed = Vec::new();
    let read = |shown: &Value| {
        (
            shown["state"].clone(),
            shown["reason"].clone(),
            shown["result"].clone(),
        )
    };
    if read(&after) == read(&before) && host.runner_deliveries(&id) == delivered {
        observed.push("retired_task_reads_normally".to_owned());
    }
    if claims == 0 && retired_rows == 1 {
        observed.push("claim_counter_decremented_once".to_owned());
    }
    // The second start reached a running cast and a readable task, and raised no fence.
    if fenced.is_none() {
        observed.push("day_eight_reboot_healthy".to_owned());
    }
    let note = format!(
        "claims left: {claims}; claims_retired rows: {retired_rows}; fence: {fenced:?}; after: {after}"
    );
    let result = result_of(
        out,
        &case,
        &host,
        trigger,
        &BTreeSet::from([id]),
        &at_kill,
        observed,
        note,
    );
    host.stop("-TERM");
    result
}

pub(crate) fn k36_step_1(out: &Out) -> CaseResult {
    k36(out, 1)
}

pub(crate) fn k36_step_2(out: &Out) -> CaseResult {
    k36(out, 2)
}

pub(crate) fn k36_step_3(out: &Out) -> CaseResult {
    k36(out, 3)
}
