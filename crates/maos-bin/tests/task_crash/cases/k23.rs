//! K23 — a kill during the legacy import. The log the previous binary left holds two accepted tasks: `l1`, delivered
//! once and answered, and `l2`, which has only its accept row. The first start imports `l1` and is killed before `l2`;
//! the repeat imports `l2` and nothing twice. `l1` is `completed` with the one delivery the previous binary made (its
//! evidence is the assignment row in the seeded log, read before this Host first ran), `l2` is
//! `failed:legacy_interrupted`, and this Host delivers neither.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use maos_bin::directed_task::{TaskLog, TaskRecord, TaskState};
use maos_eval::task_crash::kill::announce;
use maos_eval::task_crash::results::{CaseResult, LedgerEntry, Status};
use maos_iac::adapter::mailbox::{reply_correlation, ReplyLabel};
use maos_kernel_core::iac::transparency_log::{FrameFilter, FrameKind, TransparencyLogAdapter};

use crate::graded::{not_reached, read_task, Out};
use crate::host::{Cast, Host, ID};

const CASE: &str = "K23";
const POINT: &str = "migrate.mid_import";

fn operator_key() -> String {
    maos_domain::ports::OperatorPrincipal::single_bearer(
        maos_domain::ports::BearerAdmission::after_constant_time_match(),
    )
    .key()
}

fn record(id: &str, accepted_ns: u64) -> TaskRecord {
    TaskRecord {
        task_id: id.to_owned(),
        spirit_id: ID.to_owned(),
        origin: "door".to_owned(),
        actor: operator_key(),
        state: TaskState::Queued,
        result: None,
        halt: None,
        reason: None,
        accepted_ns,
        ended_ns: None,
        operation_id: None,
        replay_until_ns: None,
    }
}

/// The accept row of `record` as a binary from before the store left it: the row, and no claim. It is rendered in a
/// scratch log and copied, so its content is the Host's own.
fn accept_row(log: &TransparencyLogAdapter, record: &TaskRecord) {
    let scratch = Arc::new(TransparencyLogAdapter::open_in_memory(0x43_23));
    let _ = TaskLog::new(Arc::clone(&scratch)).write_accepted(record, 0);
    let row = scratch
        .query_frames(FrameFilter::default())
        .expect("the rendered row")
        .into_iter()
        .find(|row| row.intent == format!("task.{}:accepted", record.task_id))
        .expect("an accept row");
    log.insert_frame_event_with_correlation(
        FrameKind::TelemetryEvent,
        0,
        None,
        &format!("maos.task/{}", record.task_id),
        &row.intent,
        &row.payload_redacted,
        maos_domain::invariants::i3::FrameOrigin::Kernel,
    );
}

/// What the previous binary left: `l1` accepted, delivered (the assignment row, frame id = task id) and answered;
/// `l2` accepted and nothing more. The accept rows go in this order, so the import meets `l1` first.
fn seed_legacy_log(host: &Host, l1: &str, l2: &str) {
    let dir = host.scratch.0.join("home/.maos/audit");
    std::fs::create_dir_all(&dir).expect("the audit directory");
    let log = Arc::new(
        TransparencyLogAdapter::open(&dir.join("transparency.sqlite"), 0x43_23)
            .expect("open the log"),
    );
    let long_ago = u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("the clock")
            .as_nanos(),
    )
    .unwrap_or_default()
    .saturating_sub(60_000_000_000);
    accept_row(&log, &record(l1, long_ago));
    let id_bytes = ulid::Ulid::from_string(l1).expect("a ULID").to_bytes();
    let _ = log.insert_frame_event_with_id(
        Some(id_bytes),
        FrameKind::TaskAssign,
        0,
        "shell",
        ID,
        None,
        "task.assign",
        b"{}",
        maos_domain::invariants::i3::FrameOrigin::Kernel,
    );
    let _ = log.insert_frame_event_with_correlation(
        FrameKind::TaskComplete,
        0,
        None,
        &reply_correlation(ReplyLabel::Task, id_bytes),
        "task.reply",
        serde_json::json!({ "TaskComplete": { "result": "answered by the previous binary" } })
            .to_string()
            .as_bytes(),
        maos_domain::invariants::i3::FrameOrigin::Kernel,
    );
    accept_row(&log, &record(l2, long_ago + 1));
}

fn entries(ids: &BTreeSet<String>, l1: &str, l2: &str) -> Vec<LedgerEntry> {
    ids.iter()
        .map(|id| LedgerEntry {
            id: id.clone(),
            label: if id == l1 {
                "l1"
            } else if id == l2 {
                "l2"
            } else {
                "?"
            }
            .to_owned(),
        })
        .collect()
}

pub(crate) fn run(out: &Out) -> CaseResult {
    let trigger = announce(POINT);
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    let (l1, l2) = (ulid::Ulid::new().to_string(), ulid::Ulid::new().to_string());
    seed_legacy_log(&host, &l1, &l2);
    // The previous binary's delivery, read from the seeded log before this Host has run.
    let legacy_l1 = u32::try_from(host.task_assigns(&l1)).unwrap_or_default();
    let legacy_l2 = u32::try_from(host.task_assigns(&l2)).unwrap_or_default();

    host.boot_armed(Some(POINT), false);
    if let Err(error) = host.kill_at_point(POINT) {
        return not_reached(CASE, &trigger, format!("the point never came: {error}"));
    }
    let at_kill = host.store_ledger();

    host.boot_armed(None, true);
    // The import is quick; give a late delivery a moment to show before the read.
    std::thread::sleep(Duration::from_secs(2));
    let ids = host.store_ledger();
    let mut tasks = Vec::new();
    for (id, legacy) in [(&l1, legacy_l1), (&l2, legacy_l2)] {
        let mut task = read_task(&host, id, false);
        task.legacy_deliveries = legacy;
        tasks.push(task);
    }
    host.stop("-TERM");

    let imported_once = ids == BTreeSet::from([l1.clone(), l2.clone()]) && at_kill.is_subset(&ids);
    CaseResult {
        id: CASE.to_owned(),
        status: Status::Reached,
        trigger: Some(trigger),
        preparation_ids: Vec::new(),
        ledger: entries(&ids, &l1, &l2),
        ledger_at_kill: Some(entries(&at_kill, &l1, &l2)),
        evidence: {
            let mut evidence = out.standard_evidence(CASE, &host, &at_kill, &ids);
            evidence.push(out.evidence(
                CASE,
                "legacy-deliveries.json",
                &serde_json::to_vec(&serde_json::json!({ &l1: legacy_l1, &l2: legacy_l2 })).unwrap(),
            ));
            evidence
        },
        tasks,
        observed: if imported_once {
            vec!["import_idempotent_by_task_id".to_owned()]
        } else {
            Vec::new()
        },
        not_measured: Vec::new(),
        rows_at_kill: Vec::new(),
        note: Some(format!(
            "the legacy log held {legacy_l1} assignment row for l1 and {legacy_l2} for l2 before this Host ran"
        )),
    }
}
