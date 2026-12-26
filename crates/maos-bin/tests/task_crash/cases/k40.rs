//! K40 — an injected I/O error at the append-once call of the acceptance row. It is a fault point: the Host is never
//! killed. The task ends `failed` `accept_audit_unavailable` and nothing is delivered; read live and again after one clean
//! restart, the outcome is the same.

use std::collections::BTreeSet;
use std::time::Duration;

use maos_eval::task_crash::kill::announce;
use maos_eval::task_crash::results::{CaseResult, Status};

use crate::graded::{acknowledged_id, finals, labelled, not_reached, Out};
use crate::host::{Cast, Host, ID};

const CASE: &str = "K40";
const POINT: &str = "audit.append_once.fault";
const REASON: &str = "accept_audit_unavailable";

pub(crate) fn run(out: &Out) -> CaseResult {
    let trigger = announce(POINT);
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot_armed(Some(POINT), true);
    let first = host.ctl(&["ask", ID, "k40", "--key", "k40"]);
    if !host.wait_announce(POINT, Duration::from_secs(30)) {
        return not_reached(CASE, &trigger, "the fault point never came".to_owned());
    }
    let acknowledged: BTreeSet<String> = acknowledged_id(&first).into_iter().collect();
    // The fault point is never killed: read the outcome live, from the store and from the Host's own answer.
    let live_ids = host.store_ledger();
    std::thread::sleep(Duration::from_secs(3));
    let live: Vec<(String, Option<String>)> = live_ids
        .iter()
        .map(|id| {
            let (_, shown) = host.show(id);
            (
                shown["state"].as_str().unwrap_or_default().to_owned(),
                shown["reason"].as_str().map(str::to_owned),
            )
        })
        .collect();
    let delivered_live = host
        .stdout_text()
        .lines()
        .any(|line| line.starts_with("task-delivery "));
    let at_kill = host.store_ledger();

    // One clean restart: the same outcome.
    host.stop("-TERM");
    host.boot_armed(None, true);
    let (ids, ledger, tasks) = finals(&host, "t1", &acknowledged);
    host.stop("-TERM");

    let failed_as_expected = !live.is_empty()
        && live
            .iter()
            .all(|(state, reason)| state == "failed" && reason.as_deref() == Some(REASON));
    let after: Vec<(String, Option<String>)> = tasks
        .iter()
        .map(|task| {
            (
                task.last_state.clone().unwrap_or_default(),
                task.outcomes
                    .first()
                    .and_then(|outcome| outcome.strip_prefix("failed:").map(str::to_owned)),
            )
        })
        .collect();
    let mut observed = Vec::new();
    if !delivered_live && tasks.iter().all(|task| task.deliveries.is_empty()) {
        observed.push("no_delivery_after_log_fault".to_owned());
    }
    if failed_as_expected && after == live {
        observed.push("outcome_unchanged_across_restart".to_owned());
    }
    CaseResult {
        id: CASE.to_owned(),
        status: Status::Reached,
        trigger: Some(trigger),
        preparation_ids: Vec::new(),
        ledger,
        ledger_at_kill: Some(labelled(&at_kill, "t1")),
        evidence: out.standard_evidence(CASE, &host, &at_kill, &ids),
        tasks,
        observed,
        not_measured: Vec::new(),
        rows_at_kill: Vec::new(),
        note: Some(format!(
            "the Host was never killed at the fault point; the ask answered: {}; live: {live:?}; after one restart: {after:?}",
            String::from_utf8_lossy(&first.stdout).replace('\n', " | ")
        )),
    }
}
