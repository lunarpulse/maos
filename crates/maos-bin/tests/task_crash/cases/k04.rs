//! K04 — a kill inside the append-once transaction of the acceptance row, before `COMMIT`. The row and its claim were
//! never committed; nobody was acknowledged. The restart writes the row once and runs the task once.

use maos_eval::task_crash::results::CaseResult;

use super::kill_restart::{run as run_plan, Plan};
use crate::graded::Out;

pub(crate) fn run(out: &Out) -> CaseResult {
    run_plan(
        out,
        &Plan {
            case: "K04",
            point: "audit.append_once.before_commit",
            retry_after_restart: false,
        },
    )
}
