//! K07 — a kill after the acknowledgement was handed to the caller and before the enqueue woke the pump, so no attempt
//! exists. The acknowledged task must run once after the restart and reach a terminal state readable on GET.

use std::collections::BTreeSet;
use std::time::Duration;

use maos_eval::task_crash::kill::announce;
use maos_eval::task_crash::results::{CaseResult, Status};

use crate::graded::{acknowledged_id, finals, finish_ask, is_terminal, labelled, not_reached, Out};
use crate::host::{Cast, Host};

const CASE: &str = "K07";
const POINT: &str = "accept.after_response";

pub(crate) fn run(out: &Out) -> CaseResult {
    let trigger = announce(POINT);
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot_armed(Some(POINT), true);
    let ask = host.ask_start(&["k07"]);
    if !host.wait_announce(POINT, Duration::from_secs(60)) {
        let _ = finish_ask(ask, Duration::from_secs(5));
        return not_reached(CASE, &trigger, "the point never came".to_owned());
    }
    // The caller must hold the acknowledgement before the process is killed: the case is "after the
    // acknowledgement". An ask that does not return an id by now means the point is not after it.
    let answered = finish_ask(ask, Duration::from_secs(20));
    let Some(id) = acknowledged_id(&answered) else {
        let _ = host.kill_at_point(POINT);
        return not_reached(
            CASE,
            &trigger,
            format!("the caller held no acknowledgement at the point: {answered:?}"),
        );
    };
    if let Err(error) = host.kill_at_point(POINT) {
        return not_reached(CASE, &trigger, format!("the kill failed: {error}"));
    }
    let at_kill = host.store_ledger();

    host.boot_armed(None, true);
    let acknowledged = BTreeSet::from([id.clone()]);
    let (ids, ledger, tasks) = finals(&host, "t1", &acknowledged);
    host.stop("-TERM");

    let visible = tasks.iter().any(|t| t.id == id && is_terminal(t));
    CaseResult {
        id: CASE.to_owned(),
        status: Status::Reached,
        trigger: Some(trigger),
        preparation_ids: Vec::new(),
        ledger,
        ledger_at_kill: Some(labelled(&at_kill, "t1")),
        evidence: out.standard_evidence(CASE, &host, &at_kill, &ids),
        tasks,
        observed: if visible {
            vec!["terminal_state_visible_on_get_after_restart".to_owned()]
        } else {
            Vec::new()
        },
        not_measured: Vec::new(),
        rows_at_kill: Vec::new(),
        note: Some(format!(
            "the caller was acknowledged task {id} before the kill"
        )),
    }
}
