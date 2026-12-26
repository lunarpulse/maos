//! K41 — an injected failure of the router's assignment-row write, after the dispatch marker was committed. It is a
//! fault point: the Host is never killed. The router delivers nothing (it delivers only when its row write returned
//! `Written`), the attempt ends `failed` `dispatch_refused`, and the task reads the same after one clean restart.

use std::collections::BTreeSet;
use std::time::Duration;

use maos_eval::task_crash::kill::announce;
use maos_eval::task_crash::results::{CaseResult, Status};

use crate::graded::{acknowledged_id, finals, labelled, not_reached, Out};
use crate::host::{Cast, Host, ID};

const CASE: &str = "K41";
const POINT: &str = "dispatch.assignment_row_fault";
const REASON: &str = "dispatch_refused";

pub(crate) fn run(out: &Out) -> CaseResult {
    let trigger = announce(POINT);
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot_armed(Some(POINT), true);
    let asked = host.ctl(&["ask", ID, "k41", "--key", "k41"]);
    let Some(id) = acknowledged_id(&asked) else {
        return not_reached(
            CASE,
            &trigger,
            "the ask was not acknowledged, so no dispatch was reached".to_owned(),
        );
    };
    if !host.wait_announce(POINT, Duration::from_secs(60)) {
        return not_reached(CASE, &trigger, "the fault point never came".to_owned());
    }
    let acknowledged = BTreeSet::from([id.clone()]);
    let live = host.finished(&id);
    let live_outcome = (
        live["state"].as_str().unwrap_or_default().to_owned(),
        live["reason"].as_str().map(str::to_owned),
    );
    std::thread::sleep(Duration::from_secs(3));
    let delivered_live = host.runner_deliveries(&id);
    let at_kill = host.store_ledger();

    // One clean restart: the same outcome, and the unsafe class is not retried.
    host.stop("-TERM");
    host.boot_armed(None, true);
    let (ids, ledger, tasks) = finals(&host, "t1", &acknowledged);
    host.stop("-TERM");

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
    if delivered_live == 0 && tasks.iter().all(|task| task.deliveries.is_empty()) {
        observed.push("no_delivery_after_log_fault".to_owned());
    }
    if live_outcome == ("failed".to_owned(), Some(REASON.to_owned()))
        && after == vec![live_outcome.clone()]
    {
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
            "the Host was never killed at the fault point; live: {live_outcome:?}; after one restart: {after:?}"
        )),
    }
}
