//! K06 — a kill after `acceptance_logged` was set and before the task was queued. Nobody was acknowledged. The restart
//! queues the task (its marker is set) and runs it once; the row is not written again.

use maos_eval::task_crash::results::CaseResult;

use super::kill_restart::{run as run_plan, Plan};
use crate::graded::Out;

pub(crate) fn run(out: &Out) -> CaseResult {
    run_plan(
        out,
        &Plan {
            case: "K06",
            point: "accept.after_marker",
            retry_after_restart: false,
        },
    )
}
