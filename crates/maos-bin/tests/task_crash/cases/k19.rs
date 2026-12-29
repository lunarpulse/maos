//! K19 — the Host stops while a log segment is being sealed, and between the kill and the restart the harness runs
//! rotation and segment expiry to completion. The acceptance row of the task is then no longer in the live log and its
//! sealed id is gone; its claim is not. The restart must not write a second row, and the claim must still name the original
//! frame. The caller's retry under its key is given the original task; the task ran once.
//!
//! The test never reads the expired row: it reads the claim table and counts live rows.

use std::collections::BTreeSet;
use std::time::Duration;

use maos_eval::task_crash::kill::announce;
use maos_eval::task_crash::results::{CaseResult, Status};
use maos_iac::adapter::transparency_log::{task_event_frame_id, TaskEventKind};

use crate::graded::{acknowledged_id, finals, finish_ask, labelled, not_reached, Out};
use crate::host::{Cast, Host, ID};

const CASE: &str = "K19";
const POINT: &str = "rotation.mid_seal_and_after_expiry";

pub(crate) fn run(out: &Out) -> CaseResult {
    let trigger = announce(POINT);
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot_armed(Some(POINT), true);
    let first = host.ctl(&["ask", ID, "k19", "--key", "k19"]);
    let Some(id) = acknowledged_id(&first) else {
        return not_reached(CASE, &trigger, "the ask was not acknowledged".to_owned());
    };
    host.finished(&id);
    // Rotation seals with the operator audit key: the harness gives the scratch home one.
    let keygen = host.ctl(&["audit", "keygen"]);
    if !keygen.status.success() {
        return not_reached(
            CASE,
            &trigger,
            format!("no audit key could be made: {}", crate::host::text(&keygen)),
        );
    }
    // The rotation that stops while it seals: a door verb, so the Host's own adapter is the one that stops.
    let rotation = host.ctl_start(&["audit", "rotate"]);
    if let Err(error) = host.kill_at_point(POINT) {
        let said = finish_ask(rotation, Duration::from_secs(5));
        return not_reached(
            CASE,
            &trigger,
            format!(
                "the point never came: {error}; the rotation said: {} {}; the Host said: {}",
                String::from_utf8_lossy(&said.stdout),
                String::from_utf8_lossy(&said.stderr),
                host.stderr()
                    .lines()
                    .rev()
                    .take(8)
                    .collect::<Vec<_>>()
                    .join(" | ")
            ),
        );
    }
    let _ = finish_ask(rotation, Duration::from_secs(10));
    let at_kill = host.store_ledger();

    // The harness runs rotation to completion with no Host answering, then expires every sealed segment (a clock far
    // enough ahead that the 90-day floor has passed).
    let rotated = host.ctl(&["audit", "rotate"]);
    let expired = crate::graded::expire_sealed_segments(&host);

    host.boot_armed(None, true);
    let retry = host.ctl(&["ask", ID, "k19", "--key", "k19"]);
    let retried = acknowledged_id(&retry);
    let acknowledged: BTreeSet<String> = retried.iter().cloned().collect();
    let (ids, ledger, tasks) = finals(&host, "t1", &acknowledged);
    let live_rows = host.accept_rows(&id);
    let claim = host.claim_frame(&id, "accepted");
    host.stop("-TERM");

    let mut observed = Vec::new();
    if !expired.is_empty() && live_rows == 0 {
        observed.push("acceptance_row_not_duplicated_after_expiry".to_owned());
    }
    if claim.as_deref() == Some(&task_event_frame_id(&id, TaskEventKind::Accepted)[..]) {
        observed.push("claim_names_original_frame".to_owned());
    }
    if retried.as_deref() == Some(id.as_str()) && ids.len() == 1 {
        observed.push("keyed_retry_returns_original_task".to_owned());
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
            "the offline rotation answered: {}; segments expired: {expired:?}; live acceptance rows after the restart: {live_rows}",
            String::from_utf8_lossy(&rotated.stdout).replace('\n', " | ")
        )),
    }
}
