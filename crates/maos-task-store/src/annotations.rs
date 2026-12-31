//! Story 43.6 — the two annotations on a task that already ended: how the halt that ended it was resolved, and the
//! word already served outside. They have their own tables; `terminalize`, `fail_unstarted`, the precedence function
//! and the ledger code never read or write them, so no annotation can change an outcome.

// maos-control: task_store_write

use rusqlite::{params, OptionalExtension as _};

use crate::error::{db, StoreError};
use crate::model::{is_settled_word, HALT_RESOLUTIONS};
use crate::store::TaskStore;

/// What an annotating write did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Annotated<T> {
    /// This call wrote it.
    Won(T),
    /// It was already there; nothing changed.
    Existing(T),
}

/// A halt resolution whose log row is still owed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnloggedResolution {
    pub task_id: String,
    pub spirit_id: String,
    pub halt_id: String,
    pub resolution: String,
    /// The task's claims have retired: the row's own claim is to be retired with it.
    pub claims_retired: bool,
}

impl TaskStore {
    /// Record how the halt `halt_id` was resolved, on every task it ended, insert-if-absent, in one transaction.
    /// `Won` names the tasks this call annotated; `Existing` when no task needed it (also when none carries the id).
    ///
    /// # Errors
    /// [`StoreError::Unavailable`] for a resolution outside [`HALT_RESOLUTIONS`] or an unreadable store;
    /// [`StoreError::Fenced`].
    pub fn record_halt_resolution(
        &self,
        halt_id: &str,
        resolution: &str,
    ) -> Result<Annotated<Vec<String>>, StoreError> {
        if !HALT_RESOLUTIONS.contains(&resolution) {
            return Err(StoreError::Unavailable(format!(
                "{resolution:?} is not a halt resolution"
            )));
        }
        let now = self.clock.now_ns();
        self.write(|tx| {
            let mut statement = tx
                .prepare(
                    "INSERT INTO task_halt_resolution (task_id, halt_id, resolution, resolved_ns)
                     SELECT task_id, halt_id, ?2, ?3 FROM task WHERE halt_id = ?1 AND erasing = 0
                     ON CONFLICT (task_id) DO NOTHING RETURNING task_id",
                )
                .map_err(db)?;
            let written = statement
                .query_map(params![halt_id, resolution, now], |row| row.get(0))
                .map_err(db)?
                .collect::<Result<Vec<String>, _>>()
                .map_err(db)?;
            Ok(if written.is_empty() {
                Annotated::Existing(written)
            } else {
                Annotated::Won(written)
            })
        })
    }

    /// The tasks that ended halted and carry no resolution annotation: `(task id, halt id)`, oldest first.
    ///
    /// # Errors
    /// The store cannot be read.
    pub fn halted_without_resolution(&self) -> Result<Vec<(String, String)>, StoreError> {
        self.fence.check()?;
        let conn = self.lock();
        let mut statement = conn
            .prepare(
                "SELECT t.task_id, t.halt_id FROM task t
                  WHERE t.state = 'halted' AND t.halt_id IS NOT NULL AND t.erasing = 0
                    AND NOT EXISTS (SELECT 1 FROM task_halt_resolution r WHERE r.task_id = t.task_id)
                  ORDER BY t.commit_seq",
            )
            .map_err(db)?;
        let rows = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(db)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(db)
    }

    /// Every halt resolution whose log row is not marked, oldest first. One whose task's claims are being retired
    /// waits until they are.
    ///
    /// # Errors
    /// The store cannot be read.
    pub fn unlogged_halt_resolutions(&self) -> Result<Vec<UnloggedResolution>, StoreError> {
        self.fence.check()?;
        let conn = self.lock();
        let mut statement = conn
            .prepare(
                "SELECT r.task_id, t.spirit_id, r.halt_id, r.resolution, t.claims_retired
                   FROM task_halt_resolution r JOIN task t ON t.task_id = r.task_id
                  WHERE r.logged = 0 AND (t.claims_retiring = 0 OR t.claims_retired = 1)
                  ORDER BY r.resolved_ns, r.task_id",
            )
            .map_err(db)?;
        let rows = statement
            .query_map([], |row| {
                Ok(UnloggedResolution {
                    task_id: row.get(0)?,
                    spirit_id: row.get(1)?,
                    halt_id: row.get(2)?,
                    resolution: row.get(3)?,
                    claims_retired: row.get(4)?,
                })
            })
            .map_err(db)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(db)
    }

    /// The log row of this task's halt resolution exists.
    ///
    /// # Errors
    /// [`StoreError::Fenced`] or [`StoreError::Unavailable`].
    pub fn mark_halt_resolution_logged(&self, task_id: &str) -> Result<(), StoreError> {
        self.write(|tx| {
            tx.execute(
                "UPDATE task_halt_resolution SET logged = 1 WHERE task_id = ?1",
                [task_id],
            )
            .map_err(db)?;
            Ok(())
        })
    }

    /// Settle the word served outside for an ended task, insert-if-absent: the first word stays. The task must have
    /// ended and its terminal row be logged.
    ///
    /// # Errors
    /// [`StoreError::Unavailable`] for a word outside the closed set, an unknown or unsettled task, or an
    /// unreadable store; [`StoreError::Fenced`].
    pub fn settle_outside_word(
        &self,
        task_id: &str,
        word: &str,
    ) -> Result<Annotated<String>, StoreError> {
        if !is_settled_word(word) {
            return Err(StoreError::Unavailable(format!(
                "{word:?} is not a settled word"
            )));
        }
        let now = self.clock.now_ns();
        self.write(|tx| {
            let settled: Option<bool> = tx
                .query_row(
                    "SELECT state NOT IN ('accepted', 'running') AND terminal_logged = 1 AND erasing = 0 FROM task WHERE task_id = ?1",
                    [task_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(db)?;
            if settled != Some(true) {
                return Err(StoreError::Unavailable(format!(
                    "task {task_id} has no logged terminal record to settle a word for"
                )));
            }
            let written = tx
                .execute(
                    "INSERT INTO task_outside_word (task_id, word, settled_ns) VALUES (?1, ?2, ?3)
                     ON CONFLICT (task_id) DO NOTHING",
                    params![task_id, word, now],
                )
                .map_err(db)?;
            if written == 1 {
                return Ok(Annotated::Won(word.to_owned()));
            }
            tx.query_row(
                "SELECT word FROM task_outside_word WHERE task_id = ?1",
                [task_id],
                |row| row.get(0),
            )
            .map(Annotated::Existing)
            .map_err(db)
        })
    }
}
