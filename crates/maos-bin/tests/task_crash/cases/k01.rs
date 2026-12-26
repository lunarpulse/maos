//! K01 — a kill inside the accept transaction, before COMMIT. The request left no task and no acknowledgement; its
//! retry under the same key is a first request, and that task is the one the case counts.

use std::collections::BTreeSet;
use std::time::Duration;

use maos_eval::task_crash::kill::announce;
use maos_eval::task_crash::results::{CaseResult, Status};

use crate::graded::{acknowledged_id, finals, finish_ask, labelled, not_reached, Out};
use crate::host::{Cast, Host, ID};

const CASE: &str = "K01";
const POINT: &str = "task_store.accept.before_commit";

pub(crate) fn run(out: &Out) -> CaseResult {
    let trigger = announce(POINT);
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot_armed(Some(POINT), true);
    let first = host.ask_start(&["k01", "--key", "k01"]);
    if let Err(error) = host.kill_at_point(POINT) {
        let _ = finish_ask(first, Duration::from_secs(5));
        return not_reached(CASE, &trigger, format!("the point never came: {error}"));
    }
    let first_output = finish_ask(first, Duration::from_secs(10));
    // The Host is dead: what its store holds now is what the kill left.
    let at_kill = host.store_ledger();

    host.boot_armed(None, true);
    let retry = host.ctl(&["ask", ID, "k01", "--key", "k01"]);
    let acknowledged: BTreeSet<String> = acknowledged_id(&retry).into_iter().collect();
    let (ids, ledger, tasks) = finals(&host, "t1", &acknowledged);
    host.stop("-TERM");

    let observed = if at_kill.is_empty() {
        vec!["first_request_left_no_task".to_owned()]
    } else {
        Vec::new()
    };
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
            "the killed ask exited {:?}; the retry under the key was acknowledged as {:?}",
            first_output.status.code(),
            acknowledged
        )),
    }
}
