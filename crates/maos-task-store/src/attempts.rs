//! Story 43.5 — a task and its attempts are different things.
//!
//! Each dispatch of a task is an *attempt*: a row with its own ULID, never the task's id and never reused. The
//! attempt id is what goes on the wire (the `TaskAssign` frame id), what the reply is correlated to and what the
//! orphan row names, so a retry is a new frame the router writes and delivers instead of a `Duplicate` that delivers
//! nothing.
//!
//! * [`TaskStore::begin_attempt`] is one `IMMEDIATE` transaction: it inserts attempt `n + 1` (unique on
//!   `(task_id, n)`) with a fresh id, makes it the task's `current_attempt` and the task `running`. It starts from
//!   `accepted` only, so an ended task and a task with an attempt in flight never begin another.
//! * [`TaskStore::mark_dispatching`] is its own transaction, committed and synced (`synchronous = FULL`, read back)
//!   before the router or the native runner is called: `dispatch_possible = 1` says a dispatch may have happened.
//!   It is the evidence for that, and no log row and no frame-id lookup is: both vanish with a segment's expiry or a
//!   restore of the log alone, while this marker is in the store.
//! * [`TaskStore::abandon_attempt`] ends the current attempt and returns the task to `accepted`, the one way an
//!   attempt is replaced. Recovery (story 43.8) is its caller; the terminal commit ends the attempt it finishes.

// maos-control: task_store_write
// maos-control: task_attempt

use rusqlite::{params, OptionalExtension as _, Row};

use crate::error::{db, StoreError};
use crate::store::TaskStore;

/// One attempt of a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attempt {
    /// A ULID of its own: the `TaskAssign` frame id, the reply correlation and the orphan key.
    pub attempt_id: String,
    pub task_id: String,
    /// 1 for the first dispatch of the task.
    pub n: u32,
    /// The class the attempt copied from its task (decided at accept).
    pub class_id: String,
    pub begun_ns: i64,
    /// A dispatch of this attempt may have happened (the marker committed before the router or runner was called).
    pub dispatch_possible: bool,
    /// How the attempt ended (`completed`, `failed`, ..., `abandoned`); `None` while it is in flight.
    pub ended: Option<String>,
}

const COLUMNS: &str = "attempt_id, task_id, n, class_id, begun_ns, dispatch_possible, ended";

fn attempt_row(row: &Row<'_>) -> rusqlite::Result<Attempt> {
    Ok(Attempt {
        attempt_id: row.get(0)?,
        task_id: row.get(1)?,
        n: u32::try_from(row.get::<_, i64>(2)?).unwrap_or(u32::MAX),
        class_id: row.get(3)?,
        begun_ns: row.get(4)?,
        dispatch_possible: row.get::<_, i64>(5)? != 0,
        ended: row.get(6)?,
    })
}

impl TaskStore {
    /// Begin the next attempt of `task_id`: a fresh id, `current_attempt` set, the task `running`. `None` when the
    /// task is not `accepted` (it ended, is being erased, has an attempt in flight, or does not exist). Emits the
    /// `begin_attempt` trace event after the commit and its durability check.
    ///
    /// # Errors
    /// [`StoreError::Fenced`] or [`StoreError::Unavailable`].
    pub fn begin_attempt(&self, task_id: &str) -> Result<Option<Attempt>, StoreError> {
        // The id is minted before the writer is taken and used once: a failed transaction discards it.
        let attempt_id = ulid::Ulid::new().to_string();
        let now = self.clock.now_ns();
        let begun = self.write(|tx| {
            let class_id: Option<String> = tx
                .query_row(
                    "SELECT class_id FROM task WHERE task_id = ?1 AND state = 'accepted' AND erasing = 0 AND acceptance_logged = 1",
                    [task_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(db)?;
            let Some(class_id) = class_id else {
                return Ok(None);
            };
            let n: i64 = tx
                .query_row(
                    "SELECT COALESCE(MAX(n), 0) + 1 FROM attempt WHERE task_id = ?1",
                    [task_id],
                    |row| row.get(0),
                )
                .map_err(db)?;
            let seq: i64 = tx
                .query_row(
                    "SELECT COALESCE(MAX(commit_seq), 0) + 1 FROM ledger",
                    [],
                    |row| row.get(0),
                )
                .map_err(db)?;
            tx.execute(
                "INSERT INTO attempt (attempt_id, task_id, n, class_id, begun_ns) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![attempt_id, task_id, n, class_id, now],
            )
            .map_err(db)?;
            tx.execute(
                "UPDATE task SET state = 'running', current_attempt = ?2, commit_seq = ?3 WHERE task_id = ?1",
                params![task_id, attempt_id, seq],
            )
            .map_err(db)?;
            tx.execute(
                "UPDATE ledger SET commit_seq = ?2 WHERE task_id = ?1",
                params![task_id, seq],
            )
            .map_err(db)?;
            Ok(Some(Attempt {
                attempt_id: attempt_id.clone(),
                task_id: task_id.to_owned(),
                n: u32::try_from(n).unwrap_or(u32::MAX),
                class_id,
                begun_ns: now,
                dispatch_possible: false,
                ended: None,
            }))
        })?;
        if let (Some(attempt), Some(sink)) = (&begun, &self.trace) {
            sink.event("begin_attempt", Some(task_id), Some(&attempt.attempt_id));
        }
        Ok(begun)
    }

    /// Commit and sync `dispatch_possible = 1` for the current, unended attempt `attempt_id` of `task_id`, as a new
    /// commit of the store: a copy taken before it is recognisably older. Call it
    /// before the router or the runner is called, never after. `false` when the attempt is not the task's current,
    /// unended one (nothing was changed and nothing may be dispatched). Emits the `dispatch_marker` trace event.
    ///
    /// # Errors
    /// [`StoreError::Fenced`] or [`StoreError::Unavailable`]; on either the caller dispatches nothing.
    pub fn mark_dispatching(&self, task_id: &str, attempt_id: &str) -> Result<bool, StoreError> {
        let marked = self.write(|tx| {
            let changed = tx
                .execute(
                    "UPDATE attempt SET dispatch_possible = 1
                     WHERE attempt_id = ?2 AND task_id = ?1 AND ended IS NULL
                       AND EXISTS (SELECT 1 FROM task WHERE task_id = ?1 AND current_attempt = ?2
                                   AND state = 'running' AND erasing = 0)",
                    params![task_id, attempt_id],
                )
                .map_err(db)?;
            if changed == 1 {
                crate::intake::advance(tx, task_id)?;
            }
            Ok(changed == 1)
        })?;
        if let (true, Some(sink)) = (marked, &self.trace) {
            sink.event("dispatch_marker", Some(task_id), Some(attempt_id));
        }
        Ok(marked)
    }

    /// Kept for story 43.8: recovery is the caller (contract `attempts_and_recovery`); no production caller exists before it.
    ///
    /// End the current attempt `attempt_id` as `ended` (`abandoned`, `interrupted`) and return the task to
    /// `accepted`, so the next [`Self::begin_attempt`] makes a new attempt with a new id. Conditional on the task
    /// still being `running` on exactly that attempt; `false` otherwise. The attempt row and its marker stay: they
    /// are the record that a dispatch may have happened.
    ///
    /// # Errors
    /// [`StoreError::Fenced`] or [`StoreError::Unavailable`].
    pub fn abandon_attempt(
        &self,
        task_id: &str,
        attempt_id: &str,
        ended: &str,
    ) -> Result<bool, StoreError> {
        self.write(|tx| {
            let moved = tx
                .execute(
                    "UPDATE task SET state = 'accepted'
                     WHERE task_id = ?1 AND current_attempt = ?2 AND state = 'running' AND erasing = 0",
                    params![task_id, attempt_id],
                )
                .map_err(db)?;
            if moved != 1 {
                return Ok(false);
            }
            tx.execute(
                "UPDATE attempt SET ended = ?3 WHERE attempt_id = ?2 AND task_id = ?1 AND ended IS NULL",
                params![task_id, attempt_id, ended],
            )
            .map_err(db)?;
            Ok(true)
        })
    }

    /// Every attempt of `task_id`, first to last.
    ///
    /// # Errors
    /// The store cannot be read.
    pub fn attempts(&self, task_id: &str) -> Result<Vec<Attempt>, StoreError> {
        self.fence.check()?;
        let conn = self.lock();
        let mut statement = conn
            .prepare(&format!(
                "SELECT {COLUMNS} FROM attempt WHERE task_id = ?1 ORDER BY n ASC"
            ))
            .map_err(db)?;
        let rows = statement.query_map([task_id], attempt_row).map_err(db)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(db)
    }

    /// Kept for story 43.8 (recovery reads an attempt by id) and for the tests.
    ///
    /// One attempt by id.
    ///
    /// # Errors
    /// The store cannot be read.
    pub fn attempt(&self, attempt_id: &str) -> Result<Option<Attempt>, StoreError> {
        self.fence.check()?;
        self.lock()
            .query_row(
                &format!("SELECT {COLUMNS} FROM attempt WHERE attempt_id = ?1"),
                [attempt_id],
                attempt_row,
            )
            .optional()
            .map_err(db)
    }

    /// Kept for story 43.8: the re-run gate's count.
    ///
    /// How many attempts of `task_id` have `dispatch_possible = 1`: the count the re-run gate compares with
    /// `max_dispatches`. Read from the store, never from the log.
    ///
    /// # Errors
    /// The store cannot be read.
    pub fn dispatches_possible(&self, task_id: &str) -> Result<u32, StoreError> {
        self.fence.check()?;
        let count: i64 = self
            .lock()
            .query_row(
                "SELECT COUNT(*) FROM attempt WHERE task_id = ?1 AND dispatch_possible = 1",
                [task_id],
                |row| row.get(0),
            )
            .map_err(db)?;
        Ok(u32::try_from(count).unwrap_or(u32::MAX))
    }
}
