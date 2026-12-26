//! Story 22-6 (ADR-072, D-22-6-08/-10 A) — the Host side of audit-store rotation.
//!
//! * [`RotationFloor`] — an in-process registry. The escape tail and the Worker progress stamper
//!   each publish the cursor they have COMMITTED (every row at or below it is handled); the cut
//!   of a rotation is never above the minimum of them. Offline rotation has no tails, so no floor.
//! * [`spawn_rotation_task`] — the 60 s policy check (and one at boot).
//! * [`rotate_now`] — the `audit rotate` door verb.
//!
//! The adapter adds the floors only it can see (the newest row, open forget intents,
//! outstanding redistill requests, the newest completed-forget marker).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use maos_cli::audit_rotation::{
    explain_due, install_sealer, rotate_once, rotate_once_gated, skip_lines, DueGate,
    RotationPolicy,
};
use maos_control::OperatorOutcome;
use maos_iac::adapter::transparency_log::{
    parse_scrub_truncate_wait, RotationError, RotationOutcome, TransparencyLogAdapter,
    ENV_SCRUB_TRUNCATE_WAIT_SECS,
};

/// The policy check cadence (D-22-6-08 A).
pub const ROTATION_CHECK_INTERVAL: Duration = Duration::from_secs(60);

/// The refusal the policy task reports right now (`None` while rotation works): what the audit
/// status shows as a rotation refusal that is still current.
static CURRENT_REFUSAL: Mutex<Option<String>> = Mutex::new(None);

/// The message that starts a refusal for want of the audit key (`DaemonSealer::from_host`).
pub const KEY_REFUSAL_PREFIX: &str = "operator audit key unavailable";

/// The refusal the policy task is in right now, if any.
#[must_use]
pub fn current_refusal() -> Option<String> {
    CURRENT_REFUSAL
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

fn set_current_refusal(reason: Option<String>) {
    *CURRENT_REFUSAL.lock().unwrap_or_else(|e| e.into_inner()) = reason;
}

/// The code of the rotation-refused row for `reason`.
fn refusal_code(reason: &str) -> &'static str {
    if reason.starts_with(KEY_REFUSAL_PREFIX) {
        "audit_key_unavailable"
    } else {
        "audit_rotation_refused"
    }
}

/// What the policy task has already said about a refusal: the line on standard error and the
/// rotation-refused row (E36-REQ-59) are each written once per distinct reason, not once a tick.
/// A refusal that ends (`clear`) is announced again if it comes back.
#[derive(Debug, Default)]
pub struct RefusalTracker {
    printed: Option<String>,
    row: Option<String>,
}

impl RefusalTracker {
    /// Rotation works again.
    pub fn clear(&mut self) {
        self.printed = None;
        self.row = None;
    }

    /// Whether `reason` still has to be printed (and remember that it was).
    pub fn needs_print(&mut self, reason: &str) -> bool {
        if self.printed.as_deref() == Some(reason) {
            return false;
        }
        self.printed = Some(reason.to_owned());
        true
    }

    /// Whether `reason` still has to be written as a row.
    #[must_use]
    pub fn needs_row(&self, reason: &str) -> bool {
        self.row.as_deref() != Some(reason)
    }

    /// The row of `reason` is in the log.
    pub fn row_written(&mut self, reason: &str) {
        self.row = Some(reason.to_owned());
    }

    /// Write the row of `reason` unless it is already there. `true`: a row was written now. A row
    /// the log could not take is tried again at the next call.
    pub fn record(&mut self, tl: &TransparencyLogAdapter, reason: &str) -> bool {
        if !self.needs_row(reason) {
            return false;
        }
        if tl.journal_rotation_refused(refusal_code(reason), reason) {
            self.row_written(reason);
            return true;
        }
        false
    }
}

type FloorCell = (PathBuf, Arc<AtomicI64>);

fn registry() -> &'static Mutex<Vec<FloorCell>> {
    static FLOORS: Mutex<Vec<FloorCell>> = Mutex::new(Vec::new());
    &FLOORS
}

fn lock_registry() -> std::sync::MutexGuard<'static, Vec<FloorCell>> {
    registry()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The audit directory a log file (or its adapter) is keyed under.
fn audit_dir(log_path: &Path) -> PathBuf {
    log_path.parent().map(Path::to_path_buf).unwrap_or_default()
}

fn adapter_dir(tl: &TransparencyLogAdapter) -> PathBuf {
    tl.segments_dir()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

/// One consumer's published cursor; deregisters when dropped.
#[derive(Debug)]
pub struct RotationFloor {
    cell: Arc<AtomicI64>,
}

impl RotationFloor {
    /// Publish the committed cursor: no row at or below it is still owed to the consumer.
    pub fn publish(&self, cursor: i64) {
        self.cell.store(cursor, Ordering::SeqCst);
    }
}

impl Drop for RotationFloor {
    fn drop(&mut self) {
        lock_registry().retain(|(_, cell)| !Arc::ptr_eq(cell, &self.cell));
    }
}

fn register(dir: PathBuf, initial: i64) -> RotationFloor {
    let cell = Arc::new(AtomicI64::new(initial));
    lock_registry().push((dir, Arc::clone(&cell)));
    RotationFloor { cell }
}

/// Register a floor for the Transparency Log file at `log_path` (the escape tail).
pub fn register_floor(log_path: &Path, initial: i64) -> RotationFloor {
    register(audit_dir(log_path), initial)
}

/// Register a floor for the log `tl` serves (the progress stamper).
pub fn register_floor_for(tl: &TransparencyLogAdapter, initial: i64) -> RotationFloor {
    register(adapter_dir(tl), initial)
}

/// The minimum published cursor for `tl`'s audit directory (`i64::MAX` when none).
pub fn floor_for(tl: &TransparencyLogAdapter) -> i64 {
    let dir = adapter_dir(tl);
    lock_registry()
        .iter()
        .filter(|(key, _)| *key == dir)
        .map(|(_, cell)| cell.load(Ordering::SeqCst))
        .min()
        .unwrap_or(i64::MAX)
}

/// Install the sealer unless one is installed; `Err` is the typed refusal line.
fn ensure_sealer(tl: &TransparencyLogAdapter) -> Result<(), String> {
    if tl.has_segment_sealer() {
        return Ok(());
    }
    install_sealer(tl)
}

fn describe(outcome: &RotationOutcome) -> Option<String> {
    match outcome {
        RotationOutcome::Sealed(segment) => Some(format!(
            "maos: audit segment {} sealed ({} rows, insertion ids {}..={})",
            segment.seq, segment.row_count, segment.first_rowid, segment.last_rowid
        )),
        RotationOutcome::NothingToSeal { .. } | RotationOutcome::Deferred => None,
    }
}

/// Story 36.2-B: the wait of the bounded WAL truncate, and recovery of a sealed scrub a kill cut
/// short (E36-REQ-154, -195). It runs at boot and every tick BEFORE the rotation policy is read, so
/// a policy value that is wrong does not keep a half-done scrub from being finished. Recovery takes
/// the erasure flock first; a scrub that cannot finish stays pending (`degraded_erasure_recovery`)
/// and is named once per distinct reason, not once a minute.
pub fn recover_scrubs(tl: &TransparencyLogAdapter) {
    static LAST_STALL: Mutex<Option<String>> = Mutex::new(None);
    if let Some(value) = std::env::var(ENV_SCRUB_TRUNCATE_WAIT_SECS)
        .ok()
        .filter(|v| !v.is_empty())
    {
        match parse_scrub_truncate_wait(&value) {
            Ok(wait) => tl.set_scrub_truncate_wait(wait),
            Err(why) => eprintln!("maos: {why}; the default wait stays"),
        }
    }
    tl.retry_scrub_wal_truncate();
    let _ = ensure_sealer(tl);
    let scrub = match tl.recover_interrupted_scrubs() {
        Ok(report) => report
            .stalled
            .first()
            .map(|(op, why)| format!("maos: sealed scrub {op} could not be finished: {why}")),
        Err(error) => Some(format!("maos: sealed scrub recovery failed: {error}")),
    };
    // An expiry whose receipt is committed is finished whatever `audit_keep_days` says now
    // (E36-REQ-190): a kill in the middle of an unlink must wait neither for the setting nor for a
    // scrub of another segment that cannot finish.
    let expiry = match tl.resume_pending_expiries() {
        Ok(report) => report.skipped.first().map(|(seq, skip)| {
            format!(
                "maos: audit segment {seq} has an unfinished expiry that cannot continue: {skip:?}"
            )
        }),
        Err(error) => Some(format!("maos: finishing an audit expiry failed: {error}")),
    };
    let message = match (scrub, expiry) {
        (Some(scrub), Some(expiry)) => Some(format!("{scrub}\n{expiry}")),
        (scrub, expiry) => scrub.or(expiry),
    };
    if let Some(line) = changed(&LAST_STALL, message) {
        eprintln!("{line}");
    }
}

/// `message` when it differs from the last one kept in `slot` (and keep it), so a stalled scrub is
/// named once per distinct reason, not once a minute; a recovery that works clears the slot.
fn changed(slot: &Mutex<Option<String>>, message: Option<String>) -> Option<String> {
    let mut last = slot.lock().unwrap_or_else(|e| e.into_inner());
    if *last == message {
        return None;
    }
    last.clone_from(&message);
    message
}

/// One policy check: rotate when due, then expire when `audit_keep_days` is set.
pub fn check_once(tl: &TransparencyLogAdapter, policy: &RotationPolicy) -> Result<(), String> {
    check_once_gated(tl, policy, None)
}

/// [`check_once`] under the Host loop's guard on the wall clock (`DueGate`).
pub fn check_once_gated(
    tl: &TransparencyLogAdapter,
    policy: &RotationPolicy,
    gate: Option<&DueGate>,
) -> Result<(), String> {
    let due = tl
        .rotation_due(
            Some(policy.rotate_bytes),
            Some(policy.rotate_days),
            now_ns(),
        )
        .map_err(|error| error.to_string())?;
    if due.is_none() && policy.keep_days.is_none() {
        return Ok(());
    }
    ensure_sealer(tl)?;
    static LAST_SKIPS: Mutex<Option<String>> = Mutex::new(None);
    let report = rotate_once_gated(tl, policy, floor_for(tl), false, true, gate)
        .map_err(|e| e.to_string())?;
    if report.outcome.is_some() || !report.expired.is_empty() {
        maos_task_store::trace::global_event("rotate_and_expire");
    }
    if let Some(line) = report.outcome.as_ref().and_then(describe) {
        eprintln!("{line}");
    }
    for seq in &report.expired {
        eprintln!("maos: audit segment {seq} expired (audit.segment.expired journaled first)");
    }
    // Why a due segment did not expire: once per change, not once a minute.
    let lines = skip_lines(&report.skipped);
    let message = (!lines.is_empty()).then(|| lines.join("\n"));
    if let Some(text) = changed(&LAST_SKIPS, message) {
        for line in text.lines() {
            eprintln!("maos: {line}");
        }
    }
    Ok(())
}

fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos() as u64)
}

/// The Host's policy task: one check at boot, then one per [`ROTATION_CHECK_INTERVAL`].
/// A refusal (no audit key, a bad policy value) is one typed line per distinct reason; the
/// live log keeps growing and logging never fails because of sealing.
pub fn spawn_rotation_task(
    tl: Arc<TransparencyLogAdapter>,
    cancel: tokio_util::sync::CancellationToken,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut tracker = RefusalTracker::default();
        // One gate for the life of the task: a segment is due on two checks an hour apart by a
        // monotonic clock before its expiry starts.
        let gate = Arc::new(DueGate::default());
        loop {
            {
                let tl = Arc::clone(&tl);
                let _ = tokio::task::spawn_blocking(move || recover_scrubs(&tl)).await;
            }
            let policy = RotationPolicy::from_env();
            let outcome = match policy {
                Ok(policy) => {
                    let tl = Arc::clone(&tl);
                    let gate = Arc::clone(&gate);
                    tokio::task::spawn_blocking(move || check_once_gated(&tl, &policy, Some(&gate)))
                        .await
                        .unwrap_or_else(|error| Err(format!("rotation task join: {error}")))
                }
                Err(error) => Err(error),
            };
            match outcome {
                Ok(()) => {
                    tracker.clear();
                    set_current_refusal(None);
                }
                Err(reason) => {
                    set_current_refusal(Some(reason.clone()));
                    if tracker.needs_print(&reason) {
                        eprintln!(
                            "maos: audit rotation refused: {reason}; the Transparency Log keeps growing"
                        );
                    }
                    // The rotation-refused row (E36-REQ-59): once per distinct reason. A row the
                    // log could not take is tried again at the next tick.
                    if tracker.needs_row(&reason) {
                        let (tl, text) = (Arc::clone(&tl), reason.clone());
                        let written = tokio::task::spawn_blocking(move || {
                            tl.journal_rotation_refused(refusal_code(&text), &text)
                        })
                        .await
                        .unwrap_or(false);
                        if written {
                            tracker.row_written(&reason);
                        }
                    }
                }
            }
            tokio::select! {
                () = cancel.cancelled() => return,
                () = tokio::time::sleep(ROTATION_CHECK_INTERVAL) => {}
            }
        }
    })
}

/// The `audit rotate` door verb: seal everything the floors allow, now. Blocking; callers run
/// it off the async runtime.
pub fn rotate_now(tl: &TransparencyLogAdapter) -> OperatorOutcome {
    let refusal = |code: &str, detail: String| OperatorOutcome::Conflict {
        code: code.into(),
        detail,
    };
    let policy = match RotationPolicy::from_env() {
        Ok(policy) => policy,
        Err(detail) => return refusal("audit_rotation_policy", detail),
    };
    if let Err(detail) = ensure_sealer(tl) {
        return refusal("audit_rotation_refused", detail);
    }
    match rotate_once(tl, &policy, floor_for(tl), true, false) {
        Ok(mut report) => {
            if report.outcome.is_some() {
                maos_task_store::trace::global_event("rotate_and_expire");
            }
            if let Some(line) = report.outcome.as_ref().and_then(describe) {
                eprintln!("{line}");
            }
            // The verb seals; it does not expire. It says why each due segment stays.
            let holds = tl.legal_hold_principals();
            match explain_due(tl, &policy, &holds) {
                Ok(kept) => {
                    for line in skip_lines(&kept) {
                        eprintln!("maos: {line}");
                    }
                    report.skipped = kept;
                }
                Err(error) => eprintln!(
                    "maos: audit rotate: why due segments stay could not be read: {error}"
                ),
            }
            OperatorOutcome::Completed(report.to_json())
        }
        Err(error @ (RotationError::Unsealed(_) | RotationError::NoSegmentDirectory)) => {
            refusal("audit_rotation_refused", error.to_string())
        }
        Err(error) => OperatorOutcome::Failed {
            code: "audit_rotation_failed".into(),
            detail: error.to_string(),
        },
    }
}

#[cfg(test)]
mod stall_message_tests {
    use super::*;

    #[test]
    fn a_stalled_scrub_is_named_once_per_reason_and_again_after_it_recovered() {
        let slot = Mutex::new(None);
        assert_eq!(changed(&slot, None), None);
        assert_eq!(changed(&slot, Some("a".into())).as_deref(), Some("a"));
        assert_eq!(
            changed(&slot, Some("a".into())),
            None,
            "the same reason is not repeated"
        );
        assert_eq!(changed(&slot, Some("b".into())).as_deref(), Some("b"));
        assert_eq!(
            changed(&slot, None),
            None,
            "recovery is silent and clears the slot"
        );
        assert_eq!(changed(&slot, Some("b".into())).as_deref(), Some("b"));
    }
}
