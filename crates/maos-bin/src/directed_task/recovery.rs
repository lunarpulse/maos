//! Story 43.8 — recovery: every acknowledged task gets an outcome after a restart, whatever runners exist.
//!
//! **Pass 1** ([`DirectedTasks::recover`]) runs once, after the store opens, with no runner registered and before any
//! intake. In order: the acceptance rows and markers a kill left missing; every non-terminal task, oldest commit
//! first; the terminal rows and claim retirements still owed; the halt resolutions that have a decision row and no
//! annotation. A task that needs an assertion fails `assertion_not_replayable` before any dispatch. A running task is
//! classified from its latest attempt's `dispatch_possible` in the store and never from the log: unmarked, the
//! attempt is abandoned and the task waits for a new one; marked, it is run again only if [`may_rerun`] allows, else
//! it fails `retry_exhausted` or `interrupted_effect_unknown`. Recovery never produces `completed` or `halted`.
//!
//! **Pass 2** ([`DirectedTasks::boot_complete`]) runs once at the end of boot composition, after the last
//! registration: a task still waiting for a Spirit this root did not load fails `spirit_unloaded`.

// maos-control: task_recovery
// maos-control: task_assertion_gate

use std::sync::atomic::Ordering;

use maos_task_store::{Ended, Proposal, StoreError, StoredState, TaskStore, TaskView};

use super::{DirectedTasks, Reconciled};
use crate::task_attempt::{declared_effect, may_rerun, RerunInput, RerunRefusal};

/// What the Host file says a recovery may run again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryRules {
    /// `[host.tasks].replay_safe_classes`.
    pub replay_safe_classes: Vec<String>,
    /// `[host.tasks].max_dispatches`.
    pub max_dispatches: u32,
}

impl Default for RecoveryRules {
    fn default() -> Self {
        Self {
            replay_safe_classes: Vec::new(),
            max_dispatches: crate::task_attempt::DEFAULT_MAX_DISPATCHES,
        }
    }
}

/// What pass 1 did. Task ids only.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecoveryReport {
    pub pass_1_complete: bool,
    pub acceptance: Reconciled,
    pub terminal: Reconciled,
    /// Attempts that were never marked: abandoned, the task waits for a new one.
    pub abandoned: Vec<String>,
    /// Possibly dispatched and replay-safe: the task waits to be run again.
    pub rerun: Vec<String>,
    pub interrupted: Vec<String>,
    pub retry_exhausted: Vec<String>,
    pub assertion_not_replayable: Vec<String>,
    pub halt_resolutions_repaired: usize,
    /// Erasures a kill left unfinished, finished (or still pending) here, before intake.
    pub erasures: super::ErasureReport,
}

const RETRY_EXHAUSTED: &str = "retry_exhausted";

/// Why a task that may have been dispatched must not run again under `rules`, as the reason it ends with; `None` when
/// it may.
pub(super) fn rerun_refusal(
    store: &TaskStore,
    task: &TaskView,
    class_id: &str,
    rules: &RecoveryRules,
) -> Result<Option<&'static str>, StoreError> {
    let allowed = may_rerun(&RerunInput {
        class_id,
        effect: declared_effect(class_id),
        replay_safe_classes: &rules.replay_safe_classes,
        dispatches_possible: store.dispatches_possible(&task.task_id)?,
        max_dispatches: rules.max_dispatches,
        requires_assertion: task.requires_assertion,
    });
    Ok(match allowed {
        Ok(()) => None,
        Err(RerunRefusal::DispatchLimit) => Some(RETRY_EXHAUSTED),
        Err(_) => Some("interrupted_effect_unknown"),
    })
}

/// Where boot recovery is. A face to outside callers binds only at `BootComplete`: the root carries the halts an
/// earlier process left over before it says so, and a word read earlier could call such a halt undecided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryState {
    Booting,
    Pass1Done,
    BootComplete,
}

impl DirectedTasks {
    #[must_use]
    pub fn recovery_state(&self) -> RecoveryState {
        match self.recovery_phase.load(Ordering::SeqCst) {
            0 => RecoveryState::Booting,
            1 => RecoveryState::Pass1Done,
            _ => RecoveryState::BootComplete,
        }
    }

    /// Recovery pass 1. `repair_log` is the root the Host file describes: only it writes the log rows an earlier
    /// process owed. Running it again changes nothing.
    ///
    /// # Errors
    /// The store cannot be read or a commit failed (a fence is then raised by the store). The registry then refuses
    /// intake with that error for the rest of the process: tasks it could not classify stay as they are, and nothing
    /// is accepted or started beside them.
    pub fn recover(
        &self,
        rules: &RecoveryRules,
        repair_log: bool,
    ) -> Result<RecoveryReport, StoreError> {
        let report = self.recover_all(rules, repair_log);
        match &report {
            Ok(_) => self.recovery_phase.store(1, Ordering::SeqCst),
            Err(error) => {
                *self
                    .recovery_failure
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = Some(error.clone());
            }
        }
        report
    }

    fn recover_all(
        &self,
        rules: &RecoveryRules,
        repair_log: bool,
    ) -> Result<RecoveryReport, StoreError> {
        let _ = self.rules.set(rules.clone());
        let store = self.store()?;
        store.trace_event("boot", None);
        let mut report = RecoveryReport::default();
        if repair_log {
            report.acceptance = self.reconcile_acceptance();
        }
        report.erasures = self.finish_pending_erasures(&store);
        #[cfg_attr(not(feature = "crash-points"), allow(clippy::unused_enumerate_index))]
        for (_handled, task) in store.non_terminal()?.into_iter().enumerate() {
            #[cfg(feature = "crash-points")]
            if _handled == 1 {
                crate::crash_points::kill_point(crate::crash_points::RECOVERY_MID_PASS);
            }
            store.trace_event("recover", Some(&task.task_id));
            if task.requires_assertion {
                if self.end_recovered(store, &task, "assertion_not_replayable")? {
                    report.assertion_not_replayable.push(task.task_id);
                }
                continue;
            }
            if task.state == StoredState::Running {
                self.classify(store, &task, rules, &mut report)?;
            }
        }
        if repair_log {
            report.terminal = self.reconcile_terminal();
        }
        report.halt_resolutions_repaired = self.repair_halt_resolutions(store)?;
        report.pass_1_complete = true;
        Ok(report)
    }

    /// Decide a running task from its latest attempt, as the store holds it.
    fn classify(
        &self,
        store: &TaskStore,
        task: &TaskView,
        rules: &RecoveryRules,
        report: &mut RecoveryReport,
    ) -> Result<(), StoreError> {
        let Some(current) = task.current_attempt.as_deref() else {
            return Err(StoreError::Unavailable(format!(
                "task {} is running with no attempt",
                task.task_id
            )));
        };
        let Some(attempt) = store.attempt(current)? else {
            return Err(StoreError::Unavailable(format!(
                "task {} names an attempt the store does not hold",
                task.task_id
            )));
        };
        if !attempt.dispatch_possible {
            if store.abandon_attempt(&task.task_id, current, "abandoned")? {
                report.abandoned.push(task.task_id.clone());
            }
            return Ok(());
        }
        match rerun_refusal(store, task, &attempt.class_id, rules)? {
            None => {
                if store.abandon_attempt(&task.task_id, current, "interrupted")? {
                    report.rerun.push(task.task_id.clone());
                }
            }
            Some(reason) => {
                if self.end_recovered(store, task, reason)? {
                    let ended = match reason {
                        RETRY_EXHAUSTED => &mut report.retry_exhausted,
                        _ => &mut report.interrupted,
                    };
                    ended.push(task.task_id.clone());
                }
            }
        }
        Ok(())
    }

    /// Fail a recovered task by the one rule for its state, and publish the end. Whether this call ended it.
    fn end_recovered(
        &self,
        store: &TaskStore,
        task: &TaskView,
        reason: &str,
    ) -> Result<bool, StoreError> {
        let ended = match task.current_attempt.as_deref() {
            Some(attempt) if task.state == StoredState::Running => {
                store.terminalize(&task.task_id, attempt, &Proposal::failed(reason))?
            }
            _ => store.fail_unstarted(&task.task_id, reason)?,
        };
        let won = matches!(ended, Ended::Won(_));
        if won {
            self.publish(&task.task_id);
        }
        Ok(won)
    }

    /// Restore the annotation of a halted task whose resolution decision is durable. An expired decision row cannot
    /// be repaired.
    fn repair_halt_resolutions(&self, store: &TaskStore) -> Result<usize, StoreError> {
        let mut repaired = 0;
        for (_, halt_id) in store.halted_without_resolution()? {
            if let Some(resolution) = self.host.halt_decision(&halt_id) {
                self.record_halt_resolution(&halt_id, resolution)?;
                repaired += 1;
            }
        }
        Ok(repaired)
    }

    /// Recovery pass 2, once, after the last registration. With `end` (the root the Host file describes) a waiting
    /// task whose Spirit has no runner here fails `spirit_unloaded`; any other root leaves it for the Host that
    /// accepted it and says how many there are.
    pub fn boot_complete(&self, end: bool) {
        self.settle_slotless(end);
        if let Ok(store) = self.store() {
            store.trace_event("boot_complete", None);
        }
        self.recovery_phase.store(2, Ordering::SeqCst);
    }
}
