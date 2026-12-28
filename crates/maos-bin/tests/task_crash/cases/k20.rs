//! K20 — two identical keyed requests in flight across a kill after the accept transaction. One task per scoped key must
//! exist afterwards, and both callers, retrying under the key, are given the same id.

use std::collections::BTreeSet;
use std::time::Duration;

use maos_eval::task_crash::kill::announce;
use maos_eval::task_crash::results::{CaseResult, Status};

use crate::graded::{acknowledged_id, finals, finish_ask, labelled, not_reached, Out};
use crate::host::{Cast, Host};

const CASE: &str = "K20";
const POINT: &str = "accept.after_store_commit";

pub(crate) fn run(out: &Out) -> CaseResult {
    let trigger = announce(POINT);
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot_armed(Some(POINT), true);
    let args = ["k20", "--key", "k20"];
    let first = host.ask_start(&args);
    let second = host.ask_start(&args);
    if let Err(error) = host.kill_at_point(POINT) {
        let _ = finish_ask(first, Duration::from_secs(5));
        let _ = finish_ask(second, Duration::from_secs(5));
        return not_reached(CASE, &trigger, format!("the point never came: {error}"));
    }
    let first_out = finish_ask(first, Duration::from_secs(10));
    let second_out = finish_ask(second, Duration::from_secs(10));
    let at_kill = host.store_ledger();

    host.boot_armed(None, true);
    // Both callers retry under the key, together.
    let retry_a = host.ask_start(&args);
    let retry_b = host.ask_start(&args);
    let answered_a = finish_ask(retry_a, Duration::from_secs(60));
    let answered_b = finish_ask(retry_b, Duration::from_secs(60));
    let (a, b) = (acknowledged_id(&answered_a), acknowledged_id(&answered_b));
    let acknowledged: BTreeSet<String> = a.iter().chain(b.iter()).cloned().collect();
    let (ids, ledger, tasks) = finals(&host, "t1", &acknowledged);
    host.stop("-TERM");

    let mut observed = Vec::new();
    if a.is_some() && a == b {
        observed.push("both_callers_same_task_id".to_owned());
    }
    if ids.len() == 1 {
        observed.push("one_task_per_scoped_key".to_owned());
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
            "before the kill the two asks exited {:?} and {:?}; after it the retries were given {a:?} and {b:?}",
            first_out.status.code(),
            second_out.status.code()
        )),
    }
}
