//! Crash points of the Host's intake (story 43.3). This module exists only with the cargo feature
//! `crash-points`; a shipped build has no such symbol and no announce string, and
//! `scripts/check-release-no-crash-points.sh` fails a release artifact that has one.
//!
//! A kill point prints `crash-point <name>` and stops the calling thread until the harness sends SIGKILL.
//! It is armed by the environment variable `MAOS_CRASH_POINT` holding its exact name, the way the store's
//! points (`task_store.accept.before_commit`, `task_store.commit.sync_fault`) are.

/// Kill point: after the accept transaction is durable and before any audit row is appended.
pub const ACCEPT_AFTER_STORE_COMMIT: &str = "accept.after_store_commit";
/// Kill point: after the door's answer is handed to the response channel and before the enqueue wakes the pump,
/// so no turn has started.
pub const ACCEPT_AFTER_RESPONSE: &str = "accept.after_response";
/// Kill point: after the first legacy task is imported and before the second.
pub const MIGRATE_MID_IMPORT: &str = "migrate.mid_import";

/// Stop here if `point` is armed.
pub fn kill_point(point: &str) {
    maos_task_store::crash::kill_point(point);
}

/// Print `task-delivery <id>` on standard output: the session loop has taken the frame whose id is `frame_id`
/// (the task id, until attempts exist) for the runner. The graded harness counts deliveries from these lines.
pub fn announce_delivery(frame_id: [u8; 16]) {
    use std::io::Write as _;
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "task-delivery {}", ulid::Ulid::from_bytes(frame_id));
    let _ = out.flush();
}
