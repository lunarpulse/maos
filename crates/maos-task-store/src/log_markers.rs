//! Story 43.4 — the store side of the log rows: the two markers a task's rows set, the reads boot reconciliation
//! makes, and the two store transactions of claim retirement.
//!
//! The store and the log are never one transaction. The order of a task's life is: store commit, the acceptance row
//! in the log, then `acceptance_logged = 1`, and only then may the task be queued. The terminal commit comes first
//! and the terminal row second, then `terminal_logged = 1`. A kill between any two of these leaves a marker at 0,
//! which boot reconciliation reads and repairs by appending the row (the log's append-once claim makes a repeat
//! write nothing). A marker is only ever set after the row (or its claim) exists.
//!
//! Claim retirement is three idempotent steps, two of them here: (1) [`TaskStore::begin_claim_retirement`] sets
//! `claims_retiring`; (2) the log deletes the task's claims (the Host calls the adapter); (3)
//! [`TaskStore::finish_claim_retirement`] sets `claims_retired`. A task is due when it is terminal, its terminal row
//! is logged and its replay window has passed; a task already `claims_retiring` is always due, so boot repeats
//! whichever step a kill left pending. The markers never move backwards.

// maos-control: task_store_write

use rusqlite::{params, Transaction};

use crate::error::{db, StoreError};
use crate::model::TaskView;
use crate::store::TaskStore;
use crate::view::{view_row, VIEW_COLUMNS};

const TERMINAL: &str = "('completed', 'failed', 'halted', 'orphaned')";

/// A task that is not mid-erasure: never erased, or erased and recorded complete. Its rows then follow the usual
/// flow; an erasure still running keeps them back.
const SETTLED: &str =
    "(erasing = 0 OR EXISTS (SELECT 1 FROM ledger WHERE ledger.task_id = task.task_id AND ledger.erased = 1))";

impl TaskStore {
    /// Set `acceptance_logged` once the acceptance row (or its claim) is in the log. `true` when this call set it,
    /// `false` when it was already set or the task does not exist. Emits the `acceptance_marker` trace event.
    ///
    /// # Errors
    /// [`StoreError::Fenced`] or [`StoreError::Unavailable`].
    pub fn mark_acceptance_logged(&self, task_id: &str) -> Result<bool, StoreError> {
        let set = self.write(|tx| set_marker(tx, task_id, "acceptance_logged", None))?;
        if let (true, Some(sink)) = (set, &self.trace) {
            sink.event("acceptance_marker", Some(task_id), None);
        }
        Ok(set)
    }

    /// Set `terminal_logged` once the terminal row (or its claim) is in the log. Only a terminal task takes it.
    ///
    /// # Errors
    /// [`StoreError::Fenced`] or [`StoreError::Unavailable`].
    pub fn mark_terminal_logged(&self, task_id: &str) -> Result<bool, StoreError> {
        self.write(|tx| set_marker(tx, task_id, "terminal_logged", Some(TERMINAL)))
    }

    /// Tasks whose acceptance row is not known to be in the log (`acceptance_logged = 0`), oldest commit first.
    /// A task mid-erasure is not listed; once its erasure is complete its rows are written like any other's.
    ///
    /// # Errors
    /// The store cannot be read.
    pub fn unlogged_acceptance(&self) -> Result<Vec<TaskView>, StoreError> {
        self.views(&format!("acceptance_logged = 0 AND {SETTLED}"), &[])
    }

    /// Terminal tasks whose terminal row is not known to be in the log, oldest commit first. A task whose
    /// acceptance row is still missing is not listed: the acceptance row goes first.
    ///
    /// # Errors
    /// The store cannot be read.
    pub fn unlogged_terminal(&self) -> Result<Vec<TaskView>, StoreError> {
        self.views(
            &format!(
                "state IN {TERMINAL} AND terminal_logged = 0 AND acceptance_logged = 1 AND {SETTLED}"
            ),
            &[],
        )
    }

    /// Tasks whose claims are to be retired at `now_ns`: terminal, `terminal_logged = 1`, not yet
    /// `claims_retired`, and either past `replay_until_ns` or already `claims_retiring` (a step a kill left pending).
    ///
    /// # Errors
    /// The store cannot be read.
    pub fn claims_due(&self, now_ns: i64) -> Result<Vec<TaskView>, StoreError> {
        self.views(
            &format!(
                "state IN {TERMINAL} AND terminal_logged = 1 AND claims_retired = 0 AND {SETTLED}
                 AND (claims_retiring = 1 OR (replay_until_ns IS NOT NULL AND replay_until_ns <= ?1))"
            ),
            &[&now_ns as &dyn rusqlite::ToSql],
        )
    }

    /// Retirement step 1: set `claims_retiring`. Idempotent. A task that is not terminal and logged is left alone.
    ///
    /// # Errors
    /// [`StoreError::Fenced`] or [`StoreError::Unavailable`].
    pub fn begin_claim_retirement(&self, task_id: &str) -> Result<(), StoreError> {
        self.write(|tx| {
            tx.execute(
                &format!(
                    "UPDATE task SET claims_retiring = 1
                     WHERE task_id = ?1 AND claims_retired = 0 AND terminal_logged = 1 AND state IN {TERMINAL}"
                ),
                [task_id],
            )
            .map_err(db)?;
            Ok(())
        })
    }

    /// Retirement step 3: set `claims_retired`, only for a task whose step 1 was taken. Idempotent.
    ///
    /// # Errors
    /// [`StoreError::Fenced`] or [`StoreError::Unavailable`].
    pub fn finish_claim_retirement(&self, task_id: &str) -> Result<(), StoreError> {
        self.write(|tx| {
            tx.execute(
                "UPDATE task SET claims_retired = 1 WHERE task_id = ?1 AND claims_retiring = 1",
                [task_id],
            )
            .map_err(db)?;
            Ok(())
        })
    }

    fn views(
        &self,
        condition: &str,
        arguments: &[&dyn rusqlite::ToSql],
    ) -> Result<Vec<TaskView>, StoreError> {
        self.fence.check()?;
        let conn = self.lock();
        let mut statement = conn
            .prepare(&format!(
                "SELECT {VIEW_COLUMNS} FROM task WHERE {condition} ORDER BY commit_seq ASC, task_id ASC"
            ))
            .map_err(db)?;
        let rows = statement.query_map(arguments, view_row).map_err(db)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(db)
    }
}

/// `UPDATE task SET <column> = 1 WHERE task_id = ? AND <column> = 0` (and, for the terminal marker, in a terminal
/// state). `true` when a row changed.
fn set_marker(
    tx: &Transaction<'_>,
    task_id: &str,
    column: &str,
    only_in: Option<&str>,
) -> Result<bool, StoreError> {
    let states = only_in.map_or_else(String::new, |states| format!(" AND state IN {states}"));
    let changed = tx
        .execute(
            &format!("UPDATE task SET {column} = 1 WHERE task_id = ?1 AND {column} = 0{states}"),
            params![task_id],
        )
        .map_err(db)?;
    Ok(changed == 1)
}
