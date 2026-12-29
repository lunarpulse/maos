//! Crash points of the store. This module is compiled only with the cargo feature `crash-points` and in this
//! crate's own unit tests; a build without either contains no crash-point symbol and no announce string.
//!
//! A point is armed by the environment variable `MAOS_CRASH_POINT` holding its exact name (the harness sets it
//! for the Host it starts), or, for a fault point, by [`arm_fault_on_this_thread`] in a unit test.
//!
//! * A **kill** point prints `crash-point <name>` on standard output and then stops the calling thread for good;
//!   the harness sends SIGKILL. It never returns, so nothing after it runs.
//! * A **fault** point prints the same line and returns an injected I/O error; the process carries on, so the
//!   harness can read the outcome live and again after one clean restart.

use std::cell::RefCell;
use std::io::Write as _;

/// Kill point: inside the accept transaction, after every write and before `COMMIT`.
pub const ACCEPT_BEFORE_COMMIT: &str = "task_store.accept.before_commit";
/// Fault point: an injected I/O error from the durability check that follows the accept transaction.
pub const COMMIT_SYNC_FAULT: &str = "task_store.commit.sync_fault";
/// Kill point (story 43.6): inside the terminal transaction, after every write and before `COMMIT`.
pub const TERMINAL_BEFORE_COMMIT: &str = "terminal.before_commit";
/// Fault point (story 43.6): an injected I/O error from the durability check that follows the terminal transaction.
pub const TERMINAL_SYNC_FAULT: &str = "terminal.sync_fault";

/// The environment variable that arms a point by name.
pub const ARM_VARIABLE: &str = "MAOS_CRASH_POINT";

thread_local! {
    static FAULTS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

/// Disarms the fault point when it drops.
pub struct FaultGuard(&'static str);

impl Drop for FaultGuard {
    fn drop(&mut self) {
        FAULTS.with(|faults| {
            let mut faults = faults.borrow_mut();
            if let Some(at) = faults.iter().position(|point| *point == self.0) {
                faults.remove(at);
            }
        });
    }
}

/// Arm the fault point `point` for the calling thread only, so unit tests run in parallel without meeting.
pub fn arm_fault_on_this_thread(point: &'static str) -> FaultGuard {
    FAULTS.with(|faults| faults.borrow_mut().push(point));
    FaultGuard(point)
}

fn armed_by_environment(point: &str) -> bool {
    std::env::var(ARM_VARIABLE).is_ok_and(|armed| armed == point)
}

fn announce(point: &str) {
    let mut out = std::io::stdout().lock();
    // A failed announce leaves the harness to time out and report the point `not_reached`.
    let _ = writeln!(out, "crash-point {point}");
    let _ = out.flush();
}

/// A kill point: when armed, announce and stop here until the harness kills the process.
pub fn kill_point(point: &str) {
    if !armed_by_environment(point) {
        return;
    }
    announce(point);
    loop {
        std::thread::park();
    }
}

/// A kill point several callers share: armed by its bare name or by `<point>:<qualifier>` (`claims.retirement_step:step=2`).
/// The announce line carries the bare name.
pub fn kill_point_with(point: &str, qualifier: &str) {
    let armed = std::env::var(ARM_VARIABLE).is_ok_and(|value| {
        value == point
            || value
                .strip_prefix(point)
                .and_then(|rest| rest.strip_prefix(':'))
                .is_some_and(|rest| rest == qualifier)
    });
    if !armed {
        return;
    }
    announce(point);
    loop {
        std::thread::park();
    }
}

/// A fault point: when armed, announce and return an injected I/O error.
///
/// # Errors
/// The injected error, when the point is armed.
#[allow(clippy::manual_contains)] // `contains` would need a `&'static str`
pub fn fault_point(point: &str) -> std::io::Result<()> {
    let armed = armed_by_environment(point)
        || FAULTS.with(|faults| faults.borrow().iter().any(|armed| *armed == point));
    if !armed {
        return Ok(());
    }
    announce(point);
    Err(std::io::Error::other(format!("injected fault at {point}")))
}
