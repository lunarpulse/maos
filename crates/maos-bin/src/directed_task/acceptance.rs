//! Story 43.4 — the log side of a task's life: one acceptance row before any delivery, the terminal row after the
//! commit, the boot reconciliation that repairs whichever a kill left missing, and the retirement of claims.
//!
//! The order is fixed and every step is repeatable:
//!
//! 1. the store commits the task (`TaskStore::accept`);
//! 2. the log appends the acceptance row once (`TaskHost::write_accepted`; a repeat is `AlreadyExists`);
//! 3. the store sets `acceptance_logged` (the only thing that lets a task be queued);
//! 4. the task is queued, which wakes its pump.
//!
//! A kill between two steps leaves the marker at 0 and the row either missing or present with its claim, and boot
//! ([`DirectedTasks::reconcile_acceptance`]) appends the row (or finds its claim) and sets the marker before any intake
//! and before any Spirit registers. The terminal row mirrors it: commit, row, `terminal_logged`
//! ([`DirectedTasks::journal_terminal`], repaired by [`DirectedTasks::reconcile_terminal`]).
//!
//! Claims retire in three steps (see `maos_task_store::TaskStore::begin_claim_retirement`): the store marks
//! `claims_retiring`, the log deletes the claims and writes the metadata row, the store marks `claims_retired`.
//! No store transaction is open while the log is called, and no registry mutex is held either: the log takes its
//! rotation gate and its writer lock, and nothing here may hold anything that waits behind them.

// maos-control: task_acceptance_log
// maos-control: task_claim_retirement

use std::sync::atomic::Ordering;

use maos_task_store::{StoreError, TaskStore, TaskView};

use super::{DirectedTasks, RowWrite, TaskRecord};

/// How often a running pump looks for claims whose replay window has passed.
const CLAIM_SWEEP_INTERVAL_NS: u64 = 600_000_000_000;

/// The most tasks one sweep retires.
const SWEEP_PASS_CAP: usize = 256;

/// What a reconciliation pass did, task ids only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reconciled {
    /// Rows this pass appended (the log did not have them).
    pub appended: Vec<String>,
    /// Tasks whose row was already in the log (a claim existed): only the marker was set.
    pub already: Vec<String>,
    /// Tasks that could not be repaired now (the log or the store refused); the next boot tries again.
    pub deferred: Vec<String>,
    /// Tasks whose claims were retired.
    pub retired: Vec<String>,
}

impl DirectedTasks {
    /// The acceptance row is in the log (written now or by an earlier call): set the marker. Called by the accept
    /// path and by boot reconciliation, so both cross the same two kill points.
    pub(super) fn confirm_acceptance(
        &self,
        store: &TaskStore,
        task_id: &str,
        write: RowWrite,
    ) -> Result<(), maos_task_store::StoreError> {
        // The event is recorded once per task, also when the row was found by its claim: a kill between the append's
        // commit and its event leaves a row with no event, and the boot that finds it records the event then.
        store.trace_event_once("acceptance_append", task_id, None);
        if write == RowWrite::Written {
            #[cfg(feature = "crash-points")]
            crate::crash_points::kill_point_with(
                crate::crash_points::AUDIT_APPEND_ONCE_AFTER_COMMIT,
                "event=accepted",
            );
        }
        store.mark_acceptance_logged(task_id)?;
        #[cfg(feature = "crash-points")]
        crate::crash_points::kill_point(crate::crash_points::ACCEPT_AFTER_MARKER);
        Ok(())
    }

    /// Journal the terminal row `task.<id>:<state>` of an ended task once, then set `terminal_logged`. `true` when
    /// the row is in the log and the marker is set. A task whose acceptance row is not yet logged is left for
    /// [`Self::reconcile_acceptance`] and [`Self::reconcile_terminal`], so the log never holds a terminal row
    /// before the acceptance row. A failed write is reported and left for boot.
    pub(super) fn journal_terminal(&self, view: &TaskView) -> bool {
        let Ok(store) = self.store() else {
            return false;
        };
        if !view.acceptance_logged {
            return false;
        }
        let write = match self.host.write_terminal(&TaskRecord::from_view(view, None)) {
            Ok(write) => write,
            Err(error) => {
                self.rows_owed.store(true, Ordering::SeqCst);
                eprintln!(
                    "maos: task {} ended {} but its terminal row was not written ({error}); it is tried again",
                    view.task_id,
                    view.state.as_str()
                );
                return false;
            }
        };
        if terminal_commit_is_traced(store, view) {
            // The commit of a task that ran may have been cut off from its event by a kill: record it once.
            if let Some(attempt) = view
                .current_attempt
                .as_deref()
                .filter(|_| view.state != maos_task_store::StoredState::Completed)
            {
                store.trace_event_once("terminalize_fail", &view.task_id, Some(attempt));
            }
            if write == RowWrite::Written {
                store.trace_event("terminal_append", Some(&view.task_id));
            }
        }
        #[cfg(feature = "crash-points")]
        if write == RowWrite::Written {
            crate::crash_points::kill_point_with(
                crate::crash_points::AUDIT_TERMINAL_ROW_AFTER_COMMIT,
                "event=terminal",
            );
        }
        match store.mark_terminal_logged(&view.task_id) {
            Ok(_) => true,
            Err(error) => {
                self.rows_owed.store(true, Ordering::SeqCst);
                eprintln!(
                    "maos: task {} has its terminal row and the marker could not be set ({error}); the next boot sets it",
                    view.task_id
                );
                false
            }
        }
    }

    /// Boot, before anything is queued: write the `store_opened` claim, then every acceptance row the store holds
    /// no marker for, oldest commit first, and set each marker. A row that cannot be written leaves its task
    /// accepted and unqueued (it is never delivered without its row).
    pub fn reconcile_acceptance(&self) -> Reconciled {
        let mut report = Reconciled::default();
        let Ok(store) = self.store() else {
            return report;
        };
        if let Err(error) = self.host.write_store_opened(store.store_id()) {
            eprintln!("maos: the store_opened claim could not be written ({error})");
        }
        let tasks = match store.unlogged_acceptance() {
            Ok(tasks) => tasks,
            Err(error) => {
                eprintln!("maos: the tasks without an acceptance row could not be read ({error})");
                return report;
            }
        };
        for task in &tasks {
            // The store holds this commit whether or not the life that made it traced it (a commit whose
            // durability check fenced emits nothing): read at boot, it is the event the row's edge starts from.
            store.trace_event_once("store_commit", &task.task_id, None);
            let outcome = self
                .host
                .write_accepted(&TaskRecord::from_view(task, None))
                .map_err(|error| error.to_string())
                .and_then(|write| {
                    self.confirm_acceptance(store, &task.task_id, write)
                        .map(|()| write)
                        .map_err(|error| error.to_string())
                });
            match outcome {
                Ok(RowWrite::Written) => report.appended.push(task.task_id.clone()),
                Ok(RowWrite::AlreadyExists) => report.already.push(task.task_id.clone()),
                Err(error) => {
                    eprintln!(
                        "maos: task {} has no acceptance row yet ({error}); it is not delivered and the next boot tries again",
                        task.task_id
                    );
                    report.deferred.push(task.task_id.clone());
                }
            }
        }
        report
    }

    /// Boot, after the interim recovery: every terminal row the store holds no marker for (the acceptance row goes
    /// first, so a task still without it is not listed), then the claims whose retirement is due or half done.
    pub fn reconcile_terminal(&self) -> Reconciled {
        let mut report = Reconciled::default();
        let Ok(store) = self.store() else {
            return report;
        };
        match store.unlogged_terminal() {
            Ok(views) => {
                for view in &views {
                    if self.journal_terminal(view) {
                        report.appended.push(view.task_id.clone());
                    } else {
                        report.deferred.push(view.task_id.clone());
                    }
                }
            }
            Err(error) => {
                eprintln!("maos: the tasks without a terminal row could not be read ({error})");
            }
        }
        self.log_halt_resolutions(store);
        report.retired = self.sweep_claims();
        report
    }

    /// Try the rows that could not be written when their task ended, and wake whoever waits for the end: it may not
    /// have been read back then. A no-op unless a row is owed.
    pub(super) fn retry_owed_rows(&self) {
        if !self.rows_owed.swap(false, Ordering::SeqCst) {
            return;
        }
        let Ok(store) = self.store() else {
            return;
        };
        match store.unlogged_terminal() {
            Ok(views) => {
                for view in &views {
                    self.journal_terminal(view);
                    self.announce_end(view);
                }
            }
            Err(error) => {
                self.rows_owed.store(true, Ordering::SeqCst);
                eprintln!("maos: the tasks without a terminal row could not be read ({error})");
            }
        }
        self.log_halt_resolutions(store);
    }

    /// Append the `halt_resolved` row of every resolution that has none, and mark it.
    pub(super) fn log_halt_resolutions(&self, store: &TaskStore) {
        let _claims = self
            .claims
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let owed = match store.unlogged_halt_resolutions() {
            Ok(owed) => owed,
            Err(error) => {
                self.rows_owed.store(true, Ordering::SeqCst);
                eprintln!("maos: the unlogged halt resolutions could not be read ({error})");
                return;
            }
        };
        for row in owed {
            let written = self
                .host
                .write_halt_resolved(
                    &row.task_id,
                    &row.spirit_id,
                    &row.resolution,
                    row.claims_retired,
                )
                .map_err(|error| error.to_string())
                .and_then(|_| {
                    store
                        .mark_halt_resolution_logged(&row.task_id)
                        .map_err(|error| error.to_string())
                });
            if let Err(error) = written {
                self.rows_owed.store(true, Ordering::SeqCst);
                eprintln!(
                    "maos: the halt resolution of task {} was not logged ({error}); it is tried again",
                    row.task_id
                );
            }
        }
    }

    /// Run `append`, which writes a row about `task_id`, while no claim retires. It is told whether the row may have a
    /// claim: once the task's claims retire nothing would retire a new one, and when the task expired the claim left
    /// behind would refuse the next start.
    ///
    /// # Errors
    /// The store cannot be read or no longer holds the task; `append` was not run.
    pub fn with_claims<T>(
        &self,
        task_id: &str,
        append: impl FnOnce(bool) -> T,
    ) -> Result<T, StoreError> {
        let _claims = self
            .claims
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let task = self.store()?.task(task_id)?.ok_or_else(|| {
            StoreError::Unavailable(format!("the store does not hold task {task_id}"))
        })?;
        Ok(append(!task.claims_retiring && !task.claims_retired))
    }

    /// Retire the claims of every task that is due at the Host's clock. Ids of the tasks retired.
    pub fn sweep_claims(&self) -> Vec<String> {
        let Ok(store) = self.store() else {
            return Vec::new();
        };
        let now = i64::try_from(self.host.now_ns()).unwrap_or(i64::MAX);
        let due = match store.claims_due(now) {
            Ok(due) => due,
            Err(error) => {
                eprintln!("maos: the claims due for retirement could not be read ({error})");
                return Vec::new();
            }
        };
        // One pass retires at most SWEEP_PASS_CAP tasks (three synced transactions each); the rest wait for the
        // next pass, so a day-eight boot or a sweep after a busy week never stalls a Spirit's queue for long.
        let retired = due
            .iter()
            .take(SWEEP_PASS_CAP)
            .filter(|view| self.retire_claims_of(store, view))
            .map(|view| view.task_id.clone())
            .collect();
        // A resolution made while its task's claims were retiring waited for the last step.
        self.log_halt_resolutions(store);
        // What a failed step or a busy log left pending, then what is past its time.
        let _ = self.finish_pending_erasures(store);
        match store.sweep_expired() {
            // Deleted pages stay in the write-ahead log until it is truncated; a busy log is retried next pass.
            Ok(swept) if swept.tasks > 0 => {
                let _ = store.truncate_wal();
            }
            Ok(_) => {}
            Err(error) => eprintln!("maos: the expired tasks could not be removed ({error})"),
        }
        retired
    }

    /// Switch the periodic sweep on or off (on by default). Only a test that simulates a kill between
    /// retirement steps turns it off.
    pub fn set_sweeps(&self, on: bool) {
        self.sweeps_on.store(on, Ordering::SeqCst);
    }

    /// The maintenance thread's sweep, at most every [`CLAIM_SWEEP_INTERVAL_NS`], in every root
    /// whose intake is open (a root with no store has no claims to retire: `sweep_claims` returns at once), so the
    /// claims of tasks a door-only root accepted retire too. A test switches it off with [`Self::set_sweeps`].
    pub(super) fn maybe_sweep(&self) {
        if !self.sweeps_on.load(Ordering::SeqCst) {
            return;
        }
        let now = self.host.now_ns();
        let last = self.last_sweep_ns.load(Ordering::SeqCst);
        if last != 0 && now.saturating_sub(last) < CLAIM_SWEEP_INTERVAL_NS {
            return;
        }
        self.last_sweep_ns.store(now.max(1), Ordering::SeqCst);
        let _ = self.sweep_claims();
    }

    /// The three steps for one task. Each is idempotent, and each commits before the next starts, so a kill (or a
    /// refusal) after any step leaves a state the next call continues from. `true` when all three completed.
    fn retire_claims_of(&self, store: &TaskStore, view: &TaskView) -> bool {
        let _claims = self
            .claims
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let task_id = view.task_id.as_str();
        if let Err(error) = store.begin_claim_retirement(task_id) {
            eprintln!("maos: the claims of task {task_id} could not begin retiring ({error})");
            return false;
        }
        #[cfg(feature = "crash-points")]
        crate::crash_points::kill_point_with(crate::crash_points::CLAIMS_RETIREMENT_STEP, "step=1");
        let retired = match self.host.retire_claims(task_id, &view.spirit_id) {
            Ok(retired) => retired,
            Err(error) => {
                eprintln!("maos: the claims of task {task_id} could not be retired ({error}); the next boot repeats the step");
                return false;
            }
        };
        if retired > 0 && terminal_commit_is_traced(store, view) {
            store.trace_event("claim_retire", Some(task_id));
        }
        #[cfg(feature = "crash-points")]
        crate::crash_points::kill_point_with(crate::crash_points::CLAIMS_RETIREMENT_STEP, "step=2");
        if let Err(error) = store.finish_claim_retirement(task_id) {
            eprintln!("maos: the claims of task {task_id} are deleted and the marker could not be set ({error}); the next boot sets it");
            return false;
        }
        #[cfg(feature = "crash-points")]
        crate::crash_points::kill_point_with(crate::crash_points::CLAIMS_RETIREMENT_STEP, "step=3");
        true
    }
}

/// Whether the trace records the commit that ended this task. A completed commit is recorded only where the turn
/// traced its reply; without it the terminal row and retirement have no predecessor in the model.
fn terminal_commit_is_traced(store: &TaskStore, view: &TaskView) -> bool {
    view.state != maos_task_store::StoredState::Completed
        || store.trace_seen("terminalize", &view.task_id)
}
