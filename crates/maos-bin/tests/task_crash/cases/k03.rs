//! K03 — a kill after the accept transaction committed and before the acceptance row. The task has no row and no
//! delivery; the restart appends the row once and runs the task once, and the caller's retry under its key is given the
//! original task.

use maos_eval::task_crash::results::CaseResult;

use super::kill_restart::{run as run_plan, Plan};
use crate::graded::Out;

pub(crate) fn run(out: &Out) -> CaseResult {
    run_plan(
        out,
        &Plan {
            case: "K03",
            point: "accept.after_store_commit",
            retry_after_restart: true,
        },
    )
}
