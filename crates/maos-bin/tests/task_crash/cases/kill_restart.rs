//! The shape K03 to K06 share: the Host is armed at a kill point of the acceptance path, one keyed `ask` is started, the
//! Host is killed at the point and restarted unarmed. Whether the caller then retries under its key is the case's own
//! (K03 and K05 are acknowledged by the retry; K04 and K06 were never acknowledged and nobody retries).
//!
//! What is read: the task store's ledger at the kill and after the restart, the Transparency Log's `task.<id>:accepted`
//! rows (live rows, never an answer), and the runner's delivery lines over every life of the Host.

use std::collections::BTreeSet;
use std::time::Duration;

use maos_eval::task_crash::kill::announce;
use maos_eval::task_crash::results::{CaseResult, Status};

use crate::graded::{acknowledged_id, finals, finish_ask, labelled, not_reached, Out};
use crate::host::{Cast, Host, ID};

/// One case of the family.
pub(crate) struct Plan {
    pub(crate) case: &'static str,
    pub(crate) point: &'static str,
    /// The key the ask is issued under, and whether the caller retries under it after the restart.
    pub(crate) retry_after_restart: bool,
}

pub(crate) fn run(out: &Out, plan: &Plan) -> CaseResult {
    let trigger = announce(plan.point);
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot_armed(Some(plan.point), true);
    let key = plan.case.to_lowercase();
    let first = host.ask_start(&[key.as_str(), "--key", key.as_str()]);
    if let Err(error) = host.kill_at_point(plan.point) {
        let _ = finish_ask(first, Duration::from_secs(5));
        return not_reached(
            plan.case,
            &trigger,
            format!("the point never came: {error}"),
        );
    }
    let first_output = finish_ask(first, Duration::from_secs(10));
    let first_acknowledged = acknowledged_id(&first_output);
    // The Host is dead: what its store holds now is what the kill left.
    let at_kill = host.store_ledger();

    host.boot_armed(None, true);
    let retried = plan
        .retry_after_restart
        .then(|| host.ctl(&["ask", ID, key.as_str(), "--key", key.as_str()]))
        .and_then(|retry| acknowledged_id(&retry));
    let acknowledged: BTreeSet<String> = retried.iter().cloned().collect();
    let (ids, ledger, tasks) = finals(&host, "t1", &acknowledged);
    // The acceptance row, counted once the task has run: the one row of the one task.
    let row_counts: Vec<i64> = ids.iter().map(|id| host.accept_rows(id)).collect();
    host.stop("-TERM");

    let mut observed = Vec::new();
    if plan.retry_after_restart
        && retried.as_ref().is_some_and(|id| at_kill.contains(id))
        && ids.len() == 1
    {
        observed.push("keyed_retry_returns_original_task".to_owned());
    }
    if ids.len() == 1 && row_counts == [1] {
        observed.push("acceptance_row_written_once".to_owned());
    }
    CaseResult {
        id: plan.case.to_owned(),
        status: Status::Reached,
        trigger: Some(trigger),
        preparation_ids: Vec::new(),
        ledger,
        ledger_at_kill: Some(labelled(&at_kill, "t1")),
        evidence: out.standard_evidence(plan.case, &host, &at_kill, &ids),
        tasks,
        observed,
        not_measured: Vec::new(),
        rows_at_kill: Vec::new(),
        note: Some(format!(
            "the killed ask exited {:?} and was acknowledged as {:?}; the retry was acknowledged as {:?}; acceptance rows per task: {:?}",
            first_output.status.code(),
            first_acknowledged,
            retried,
            row_counts
        )),
    }
}
