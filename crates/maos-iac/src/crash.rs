//! Crash points of the Transparency Log (story 43.4), compiled only with the cargo feature `crash-points`.
//! A build without the feature contains no crash-point symbol and no announce string
//! (`scripts/check-release-no-crash-points.sh` fails a release artifact that has one).
//!
//! The mechanism is that of `maos-task-store`'s `crash` module and the same environment variable arms it: the
//! variable holds the exact point name, or `<point>:<qualifier>` for a point several callers share
//! (`audit.append_once.before_commit:event=accepted`, `claims.retirement_step:step=2`). The announce line carries
//! the bare point name. A kill point prints it and stops the calling thread for good; the harness sends SIGKILL.

use std::io::Write as _;

/// Kill point: inside the append-once transaction for event kind `accepted`, after the frame row and the claim are
/// written and before `COMMIT`.
pub const APPEND_ONCE_BEFORE_COMMIT: &str = "audit.append_once.before_commit";
/// Kill point: while a log segment is being sealed, after the prefix copy is renamed into place and before the
/// sealer runs. The harness then runs rotation and segment expiry to completion before it restarts the Host.
pub const ROTATION_MID_SEAL: &str = "rotation.mid_seal_and_after_expiry";

/// Fault point: the router's row write of a `TaskAssign` frame fails after the dispatch marker was committed. The
/// router delivers nothing (it delivers only when its row write returned `Written`) and the process carries on.
pub const ASSIGNMENT_ROW_FAULT: &str = "dispatch.assignment_row_fault";

const ARM_VARIABLE: &str = "MAOS_CRASH_POINT";

/// A fault point: announce and return an injected I/O error when `point` is armed by its bare name.
///
/// # Errors
/// The injected error, when the point is armed.
pub fn fault_point(point: &str) -> std::io::Result<()> {
    if !armed(point, "") {
        return Ok(());
    }
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "crash-point {point}");
    let _ = out.flush();
    Err(std::io::Error::other(format!("injected fault at {point}")))
}

fn armed(point: &str, qualifier: &str) -> bool {
    std::env::var(ARM_VARIABLE).is_ok_and(|value| {
        value == point
            || value
                .strip_prefix(point)
                .and_then(|rest| rest.strip_prefix(':'))
                .is_some_and(|rest| rest == qualifier)
    })
}

/// Stop here until the harness kills the process, if `point` is armed bare or with `qualifier`.
pub fn kill_point_with(point: &str, qualifier: &str) {
    if !armed(point, qualifier) {
        return;
    }
    let mut out = std::io::stdout().lock();
    // A failed announce leaves the harness to time out and report the point `not_reached`.
    let _ = writeln!(out, "crash-point {point}");
    let _ = out.flush();
    drop(out);
    loop {
        std::thread::park();
    }
}
