//! Story 43.10 — `maosctl forget` on a real Host: killed at each step of the erasure and finished by the next boot,
//! or run while the task's turn is still going.
//!
//! What is read: the store's rows and files, `task show`, the door's answer to a retry, and the runner's delivery
//! lines over every life of the Host.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use maos_eval::task_crash::kill::announce;
use maos_eval::task_crash::results::{CaseResult, Status};
use rusqlite::{Connection, OpenFlags};

use crate::graded::{acknowledged_id, finals, labelled, not_reached, Out};
use crate::host::{Cast, Host, WAIT};

const INSTALLED: Cast = Cast {
    installed: true,
    native: false,
};
/// The actor of the harness's bearer: the identity `forget` erases.
const ACTOR: &str = "operator:single-bearer";
const DB: &str = "task-store.sqlite3";

fn store_db(host: &Host) -> Connection {
    Connection::open_with_flags(host.store_dir().join(DB), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("the store database")
}

fn count(host: &Host, sql: &str, id: &str) -> i64 {
    store_db(host)
        .query_row(sql, [id], |row| row.get(0))
        .expect("count")
}

/// The sealed result and the wrapped data key, as the store holds them.
fn sealed_bytes(host: &Host, id: &str) -> Vec<Vec<u8>> {
    store_db(host)
        .query_row(
            "SELECT sealed_result, wrapped_data_key FROM task JOIN task_key USING (task_id) WHERE task_id = ?1",
            [id],
            |row| Ok(vec![row.get::<_, Vec<u8>>(0)?, row.get::<_, Vec<u8>>(1)?]),
        )
        .expect("the sealed bytes")
}

fn in_store_files(host: &Host, needle: &[u8]) -> bool {
    std::fs::read_dir(host.store_dir())
        .expect("the store directory")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(DB))
        .filter_map(|entry| std::fs::read(entry.path()).ok())
        .any(|bytes| bytes.windows(needle.len()).any(|window| window == needle))
}

fn complete(host: &Host, id: &str) -> bool {
    count(host, "SELECT erased FROM ledger WHERE task_id = ?1", id) == 1
}

fn content_gone(host: &Host, id: &str) -> bool {
    count(
        host,
        "SELECT (sealed_request IS NULL AND sealed_result IS NULL) FROM task WHERE task_id = ?1",
        id,
    ) == 1
        && count(host, "SELECT COUNT(*) FROM task_key WHERE task_id = ?1", id) == 0
        && count(host, "SELECT COUNT(*) FROM idem WHERE task_id = ?1", id) == 0
}

/// A retry of the erased key: refused with the erased key's code, and no task committed.
fn retry_refused(host: &Host) -> bool {
    let before = host.store_ledger().len();
    let out = host.ctl(&["ask", ID, "erasable", "--key", "erasable"]);
    !out.status.success()
        && String::from_utf8_lossy(&out.stderr).contains("key_erased")
        && host.store_ledger().len() == before
}

use crate::host::ID;

#[allow(clippy::too_many_arguments)]
fn result_of(
    out: &Out,
    case: &str,
    host: &Host,
    trigger: String,
    id: &str,
    at_kill: &BTreeSet<String>,
    observed: Vec<String>,
    note: String,
) -> CaseResult {
    let acknowledged: BTreeSet<String> = [id.to_owned()].into();
    let (ids, ledger, tasks) = finals(host, "t1", &acknowledged);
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

/// Keep only the observations the case names: the evaluator refuses one the manifest does not.
fn only(mut result: CaseResult, named: &[&str]) -> CaseResult {
    result
        .observed
        .retain(|seen| named.contains(&seen.as_str()));
    result
}

/// One task run to completion, then `forget` killed at `point`, then a boot that has to finish it.
fn killed_while_erasing(out: &Out, case: &str, point: &str, named: &[&str]) -> CaseResult {
    let trigger = announce(point);
    let mut host = Host::new(INSTALLED);
    host.boot_armed(Some(point), true);
    let asked = host.ask_when_directable(&[ID, "erasable", "--key", "erasable"]);
    let Some(id) = acknowledged_id(&asked) else {
        return not_reached(case, &trigger, "the ask was not acknowledged".to_owned());
    };
    let shown = host.finished(&id);
    let mut observed = Vec::new();
    if shown["state"] == "completed" && shown["result"].as_str().is_some_and(|r| !r.is_empty()) {
        observed.push("sentinel_decrypts_before_erasure".to_owned());
    }
    let answer = shown["result"].as_str().unwrap_or_default().to_owned();
    let bytes = sealed_bytes(&host, &id);
    assert!(
        bytes.iter().all(|needle| in_store_files(&host, needle)),
        "the scan sees the sealed bytes while they exist"
    );
    let at_kill = host.store_ledger();

    let forgetting = host.ctl_start(&["forget", "--principal", ACTOR]);
    if !host.wait_announce(point, WAIT) {
        drop(forgetting.wait_with_output());
        return not_reached(
            case,
            &trigger,
            "the erasure never reached the point".to_owned(),
        );
    }
    // Read from the dead Host: what the kill left.
    if let Err(error) = host.kill_at_point(point) {
        return not_reached(case, &trigger, format!("{error:?}"));
    }
    drop(forgetting.wait_with_output());
    let tombstones: i64 = store_db(&host)
        .query_row("SELECT COUNT(*) FROM tombstone", [], |row| row.get(0))
        .expect("tombstones");
    let mappings = count(&host, "SELECT COUNT(*) FROM idem WHERE task_id = ?1", &id);
    // One transaction: a mapping never goes without its tombstone.
    if tombstones >= 1 && mappings == 0 {
        observed.push("mapping_and_tombstone_commit_together".to_owned());
        observed.push("tombstone_present".to_owned());
    }
    let complete_at_kill = complete(&host, &id);

    host.boot();
    // The first answer of the new Host: recovery ran before intake opened.
    if complete(&host, &id) && content_gone(&host, &id) {
        observed.push("erasure_completes_before_intake_opens".to_owned());
        observed.push("ciphertext_wrapped_key_and_index_rows_gone".to_owned());
        let wal = std::fs::metadata(host.store_dir().join(format!("{DB}-wal"))).map(|m| m.len());
        if !complete_at_kill && bytes.iter().all(|needle| !in_store_files(&host, needle)) {
            observed.push("wal_truncated_before_completion_reported".to_owned());
        }
        drop(wal);
    }
    if bytes.iter().all(|needle| !in_store_files(&host, needle))
        && (answer.is_empty() || !in_store_files(&host, answer.as_bytes()))
    {
        observed.push("sentinel_absent_from_store_bytes".to_owned());
    }
    host.wait_directable(ID);
    std::thread::sleep(Duration::from_secs(1));
    if retry_refused(&host) {
        observed.push("retry_creates_no_task".to_owned());
    }
    if host.runner_deliveries(&id) == 1 {
        observed.push("no_delivery_or_admission_for_erased_identity".to_owned());
    }
    let note = format!(
        "at the kill: {mappings} mapping(s), {tombstones} tombstone(s), complete={complete_at_kill}"
    );
    only(
        result_of(out, case, &host, trigger, &id, &at_kill, observed, note),
        named,
    )
}

pub(crate) fn k24(out: &Out) -> CaseResult {
    killed_while_erasing(
        out,
        "K24",
        "erase.after_intent",
        &[
            "sentinel_decrypts_before_erasure",
            "erasure_completes_before_intake_opens",
            "no_delivery_or_admission_for_erased_identity",
        ],
    )
}

pub(crate) fn k25(out: &Out) -> CaseResult {
    killed_while_erasing(
        out,
        "K25",
        "erase.after_content_delete",
        &[
            "sentinel_decrypts_before_erasure",
            "erasure_completes_before_intake_opens",
            "no_delivery_or_admission_for_erased_identity",
        ],
    )
}

pub(crate) fn k26(out: &Out) -> CaseResult {
    killed_while_erasing(
        out,
        "K26",
        "erase.after_mapping_delete_and_tombstone",
        &[
            "sentinel_decrypts_before_erasure",
            "erasure_completes_before_intake_opens",
            "no_delivery_or_admission_for_erased_identity",
            "mapping_and_tombstone_commit_together",
        ],
    )
}

pub(crate) fn k27(out: &Out) -> CaseResult {
    killed_while_erasing(
        out,
        "K27",
        "erase.before_wal_truncate",
        &[
            "sentinel_decrypts_before_erasure",
            "tombstone_present",
            "wal_truncated_before_completion_reported",
            "retry_creates_no_task",
        ],
    )
}

pub(crate) fn k28(out: &Out) -> CaseResult {
    killed_while_erasing(
        out,
        "K28",
        "erase.after_complete",
        &[
            "sentinel_decrypts_before_erasure",
            "sentinel_absent_from_store_bytes",
            "ciphertext_wrapped_key_and_index_rows_gone",
            "retry_creates_no_task",
        ],
    )
}

/// The turn is finished but uncommitted when `forget` runs; its late result is then offered.
fn live(out: &Out, variant: &str, named: &[&str]) -> CaseResult {
    const POINT: &str = "erase.live_task";
    let case = format!("K38/{variant}");
    let trigger = announce(POINT);
    let mut host = Host::new(INSTALLED);
    host.boot_armed(Some(POINT), true);
    let asked = host.ask_when_directable(&[ID, "erasable", "--key", "erasable"]);
    let Some(id) = acknowledged_id(&asked) else {
        return not_reached(&case, &trigger, "the ask was not acknowledged".to_owned());
    };
    if !host.wait_announce(POINT, WAIT) {
        return not_reached(
            &case,
            &trigger,
            "the turn never reached the point".to_owned(),
        );
    }
    let at_kill = host.store_ledger();
    let forgot = host.ctl(&["forget", "--principal", ACTOR]);
    let until = Instant::now() + WAIT;
    let refused_line = format!("late-result-refused {id}");
    while !host.stdout_text().lines().any(|line| line == refused_line) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut observed = Vec::new();
    if host.stdout_text().lines().any(|line| line == refused_line)
        && content_gone(&host, &id)
        && host.show(&id).1["result"].is_null()
    {
        observed.push("late_result_refused_and_never_stored".to_owned());
    }
    if retry_refused(&host) {
        observed.push("retry_returns_no_new_task_until_deadline".to_owned());
    }
    let carried = count(
        &host,
        "SELECT COUNT(*) FROM tombstone, task WHERE task.task_id = ?1 AND tombstone.expires_ns = task.replay_until_ns",
        &id,
    );
    if carried >= 1 {
        observed.push("tombstone_carries_task_deadline".to_owned());
    }
    let note = format!("forget: {}", String::from_utf8_lossy(&forgot.stdout).trim());
    let mut result = result_of(
        out,
        &case,
        &host,
        format!("harness:{POINT}"),
        &id,
        &at_kill,
        observed,
        note,
    );
    // The frozen manifest names this input point as the harness's: the Host's line only says it was reached.
    result.trigger = Some(format!("harness:{POINT}"));
    only(result, named)
}

pub(crate) fn k38_late_runner_result(out: &Out) -> CaseResult {
    live(
        out,
        "late_runner_result",
        &["late_result_refused_and_never_stored"],
    )
}

pub(crate) fn k38_retry_during_window(out: &Out) -> CaseResult {
    live(
        out,
        "retry_during_window",
        &[
            "retry_returns_no_new_task_until_deadline",
            "tombstone_carries_task_deadline",
        ],
    )
}

/// Not a frozen case: a legal hold on the principal keeps its tasks, also for a `forget` that was already completed
/// once and is answered from its stored report.
pub(crate) fn a_legal_hold_keeps_the_tasks() {
    let mut host = Host::new(INSTALLED);
    host.boot();
    let done = host.ctl(&["forget", "--principal", ACTOR]);
    assert!(done.status.success(), "{}", crate::host::text(&done));
    let asked = host.ask_when_directable(&[ID, "held", "--key", "held"]);
    let id = acknowledged_id(&asked).expect("acknowledged");
    host.finished(&id);
    let held = host.ctl(&[
        "forget",
        "--principal",
        ACTOR,
        "--reason",
        "legal-hold:case-1",
    ]);
    assert!(
        String::from_utf8_lossy(&held.stdout).contains("\"outcome\":\"held\""),
        "{}",
        crate::host::text(&held)
    );
    // The first request again. Whether the cascade or its stored report answers, the tasks are held.
    let again = host.ctl(&["forget", "--principal", ACTOR]);
    let body = String::from_utf8_lossy(&again.stdout).into_owned();
    assert!(
        body.contains("\"held\":true") || body.contains("\"outcome\":\"held\""),
        "{}",
        crate::host::text(&again)
    );
    assert_eq!(
        count(
            &host,
            "SELECT COUNT(*) FROM task_key WHERE task_id = ?1",
            &id
        ),
        1,
        "the data key of a held principal's task is kept"
    );
    assert_eq!(host.show(&id).1["state"], "completed");
}
