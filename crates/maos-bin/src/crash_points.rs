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
/// Kill point (story 43.4): after the append-once transaction of the acceptance row committed and before the
/// marker `acceptance_logged` is set. The row's own transaction hook, `audit.append_once.before_commit`, is in the log.
pub const AUDIT_APPEND_ONCE_AFTER_COMMIT: &str = "audit.append_once.after_commit";
/// Kill point (story 43.4): after `acceptance_logged` is set and before the task is queued to its pump.
pub const ACCEPT_AFTER_MARKER: &str = "accept.after_marker";
/// Fault point (story 43.4): an injected I/O error at the append-once call of the acceptance row; the Host is not killed.
pub const AUDIT_APPEND_ONCE_FAULT: &str = "audit.append_once.fault";
/// Kill point (story 43.4): after the claim-retirement step named by the qualifier (`step=1`, `step=2`, `step=3`).
pub const CLAIMS_RETIREMENT_STEP: &str = "claims.retirement_step";
/// Kill point (story 43.5): after `begin_attempt` committed and before `mark_dispatching`.
pub const ATTEMPT_AFTER_BEGIN_COMMIT: &str = "attempt.after_begin_commit";
/// Kill point (story 43.5): as [`ATTEMPT_AFTER_BEGIN_COMMIT`], for the second attempt of one task.
pub const ATTEMPT_SECOND_BEGIN_COMMIT: &str = "attempt.second_begin_commit";
/// Kill point (story 43.5): after `mark_dispatching` committed and synced and before the router or `handle_task` is called.
pub const DISPATCH_AFTER_MARKER: &str = "dispatch.after_marker";
/// Kill point (story 43.5): a marked dispatch whose assignment row is written and delivered; the harness then expires
/// the log segment holding that row before it restarts the Host.
pub const DISPATCH_AFTER_MARKER_THEN_EXPIRY: &str = "dispatch.after_marker_then_expiry";
/// Kill point (story 43.5): after the second `mark_dispatching` of one task committed, before delivery.
pub const ATTEMPT_SECOND_DISPATCH_MARKER_COMMIT: &str = "attempt.second_dispatch_marker_commit";
/// Kill point (story 43.6): the turn returned an answer (its reply row is appended) and nothing is committed.
pub const REPLY_AFTER_REPLY_ROW: &str = "reply.after_reply_row";
/// Kill point (story 43.6): the terminal commit is durable and its terminal row is not yet appended.
pub const TERMINAL_AFTER_COMMIT: &str = "terminal.after_commit";
/// Kill point (story 43.6): the terminal row committed and `terminal_logged` is not yet set; armed `event=terminal`.
pub const AUDIT_TERMINAL_ROW_AFTER_COMMIT: &str = "audit.terminal_row.after_commit";
/// Kill point (story 43.6): `terminal_logged` is set and nobody has been woken.
pub const PUBLISH_AFTER_MARKER: &str = "publish.after_marker";
/// Input point (story 43.8, K34): while a later attempt finishes, the Host is handed an earlier attempt's late wire
/// reply and stale terminal proposal. Nothing is killed.
pub const TERMINAL_STALE_ATTEMPT: &str = "terminal.stale_attempt";
/// Kill point (story 43.10): after the erase intent transaction committed.
pub const ERASE_AFTER_INTENT: &str = "erase.after_intent";
/// Kill point (story 43.10): after the sealed content and the wrapped key are deleted.
pub const ERASE_AFTER_CONTENT_DELETE: &str = "erase.after_content_delete";
/// Kill point (story 43.10): after the transaction that replaced the mappings by tombstones committed.
pub const ERASE_AFTER_MAPPING_DELETE_AND_TOMBSTONE: &str =
    "erase.after_mapping_delete_and_tombstone";
/// Kill point (story 43.10): after both erase transactions, before the write-ahead log is truncated.
pub const ERASE_BEFORE_WAL_TRUNCATE: &str = "erase.before_wal_truncate";
/// Kill point (story 43.10): after an erasure was recorded complete.
pub const ERASE_AFTER_COMPLETE: &str = "erase.after_complete";
/// Input point (story 43.10, K38): a finished turn waits, before its terminal commit, until its task has been erased,
/// and then offers its late result. Nothing is killed.
pub const ERASE_LIVE_TASK: &str = "erase.live_task";
/// Kill point (story 43.8): after the first task of recovery pass 1 is handled and before the second.
pub const RECOVERY_MID_PASS: &str = "recovery.mid_pass";
/// Kill point (story 43.5): while the runner executes the turn, after the assignment was delivered.
pub const RUNNER_MID_TURN: &str = "runner.mid_turn";

/// Stop here if `point` is armed.
pub fn kill_point(point: &str) {
    maos_task_store::crash::kill_point(point);
}

/// Stop here if `point` is armed bare or with `qualifier` (`<point>:<qualifier>`).
pub fn kill_point_with(point: &str, qualifier: &str) {
    maos_task_store::crash::kill_point_with(point, qualifier);
}

/// Inject an I/O error here if `point` is armed (the process carries on).
///
/// # Errors
/// The injected error, when the point is armed.
pub fn fault_point(point: &str) -> std::io::Result<()> {
    maos_task_store::crash::fault_point(point)
}

/// Print `task-delivery <id>` on standard output: the session loop has taken the frame whose id is `frame_id`
/// (the attempt id) for the runner. The graded harness counts deliveries from these lines.
pub fn announce_delivery(frame_id: [u8; 16]) {
    use std::io::Write as _;
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "task-delivery {}", ulid::Ulid::from_bytes(frame_id));
    let _ = out.flush();
}
