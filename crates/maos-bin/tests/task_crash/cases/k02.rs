//! K02 — an uncertain accept commit (the injected fault after the accept transaction). It is a fault point: the Host is
//! never killed. The caller is refused with the typed fence, nothing runs while the fence stands, a restart still
//! refuses until an operator clears the fence, and after the clear the store shows exactly what committed.

use std::collections::BTreeSet;
use std::time::Duration;

use maos_eval::task_crash::kill::announce;
use maos_eval::task_crash::results::{CaseResult, Status};
use maos_task_store::{clear_fence, read_fence_reason};

use crate::graded::{acknowledged_id, finals, labelled, not_reached, Out};
use crate::host::{text, Cast, Host, ID};

const CASE: &str = "K02";
const POINT: &str = "task_store.commit.sync_fault";
const FENCE: &str = "task_store_fenced";

pub(crate) fn run(out: &Out) -> CaseResult {
    let trigger = announce(POINT);
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot_armed(Some(POINT), true);
    let first = host.ctl(&["ask", ID, "k02", "--key", "k02"]);
    if !host.wait_announce(POINT, Duration::from_secs(30)) {
        return not_reached(CASE, &trigger, "the fault point never came".to_owned());
    }
    let first_acknowledged = acknowledged_id(&first);
    let typed = text(&first).contains(FENCE);
    // The fault point is never killed: the Host is alive and refuses a second request with the fence.
    let alive = host
        .child
        .as_mut()
        .is_some_and(|c| c.try_wait().ok().flatten().is_none());
    let second = host.ctl(&["ask", ID, "k02", "--key", "k02-again"]);
    let second_refused = acknowledged_id(&second).is_none() && text(&second).contains(FENCE);
    std::thread::sleep(Duration::from_secs(3));
    let ran_while_fenced = host
        .stdout_text()
        .lines()
        .any(|l| l.starts_with("task-delivery "));

    // One clean restart with the fence standing: the store refuses to open for intake.
    host.stop("-TERM");
    let at_stop = host.store_ledger();
    host.boot_armed(None, true);
    let third = host.ctl(&["ask", ID, "k02", "--key", "k02-restart"]);
    let open_refused = acknowledged_id(&third).is_none()
        && text(&third).contains(FENCE)
        && read_fence_reason(&host.store_dir())
            .ok()
            .flatten()
            .is_some();
    host.stop("-TERM");

    // The operator clears the fence; the next start reads what committed.
    let cleared = clear_fence(&host.store_dir()).unwrap_or(false);
    host.boot_armed(None, true);
    let acknowledged: BTreeSet<String> = first_acknowledged.into_iter().collect();
    let (ids, ledger, tasks) = finals(&host, "t1", &acknowledged);
    host.stop("-TERM");

    let mut observed = Vec::new();
    if typed && second_refused && alive {
        observed.push("typed_fence_task_store_fenced".to_owned());
    }
    if !ran_while_fenced {
        observed.push("nothing_runs_while_fenced".to_owned());
    }
    if open_refused {
        observed.push("open_refused_until_fence_cleared".to_owned());
    }
    if cleared && ids == at_stop {
        observed.push("committed_state_read_after_fence_cleared".to_owned());
    }
    CaseResult {
        id: CASE.to_owned(),
        status: Status::Reached,
        trigger: Some(trigger),
        preparation_ids: Vec::new(),
        ledger,
        ledger_at_kill: Some(labelled(&at_stop, "t1")),
        evidence: out.standard_evidence(CASE, &host, &at_stop, &ids),
        tasks,
        observed,
        not_measured: Vec::new(),
        rows_at_kill: Vec::new(),
        note: Some(format!(
            "the Host was never killed at the fault point; first ask: {}; second: {}",
            text(&first).replace('\n', " | "),
            text(&second).replace('\n', " | ")
        )),
    }
}
