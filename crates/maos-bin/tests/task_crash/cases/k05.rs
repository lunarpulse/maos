//! K05 — a kill after the acceptance row and its claim committed and before the marker. The restart finds the claim,
//! writes no second row and sets the marker; the caller's retry under its key is given the original task.

use maos_eval::task_crash::results::CaseResult;

use super::kill_restart::{run as run_plan, Plan};
use crate::graded::Out;

pub(crate) fn run(out: &Out) -> CaseResult {
    run_plan(
        out,
        &Plan {
            case: "K05",
            point: "audit.append_once.after_commit",
            retry_after_restart: true,
        },
    )
}
