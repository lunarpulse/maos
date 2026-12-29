//! The public operations of the handle: accept, and the reads that never change a row.

// maos-control: task_store_write

use rusqlite::{OptionalExtension as _, Row};

use crate::accept::{self, Context};
use crate::error::{db, StoreError};
use crate::model::{AcceptRequest, Acceptance, LedgerRow, StoredState, TaskView};
use crate::seal::Kind;
use crate::store::TaskStore;

pub(crate) const VIEW_COLUMNS: &str = "task_id, spirit_id, origin, actor, state, accepted_ns, ended_ns, reason, halt_id, halt_state,
     operation_id, requires_assertion, class_id, current_attempt, erasing, acceptance_logged, terminal_logged,
     claims_retiring, claims_retired, replay_until_ns, commit_seq, sealed_request IS NOT NULL, sealed_result IS NOT NULL,
     (SELECT COUNT(*) FROM attempt a WHERE a.task_id = task.task_id),
     (SELECT COUNT(*) FROM attempt a WHERE a.task_id = task.task_id AND a.dispatch_possible = 1),
     (SELECT resolution FROM task_halt_resolution r WHERE r.task_id = task.task_id),
     (SELECT word FROM task_outside_word w WHERE w.task_id = task.task_id)";

pub(crate) fn view_row(row: &Row<'_>) -> rusqlite::Result<TaskView> {
    let state: String = row.get(4)?;
    let state = StoredState::parse(&state).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            4,
            rusqlite::types::Type::Text,
            "unknown task state".into(),
        )
    })?;
    Ok(TaskView {
        task_id: row.get(0)?,
        spirit_id: row.get(1)?,
        origin: row.get(2)?,
        actor: row.get(3)?,
        state,
        accepted_ns: row.get(5)?,
        ended_ns: row.get(6)?,
        reason: row.get(7)?,
        halt_id: row.get(8)?,
        halt_state: row.get(9)?,
        operation_id: row.get(10)?,
        requires_assertion: row.get(11)?,
        class_id: row.get(12)?,
        current_attempt: row.get(13)?,
        erasing: row.get(14)?,
        acceptance_logged: row.get(15)?,
        terminal_logged: row.get(16)?,
        claims_retiring: row.get(17)?,
        claims_retired: row.get(18)?,
        replay_until_ns: row.get(19)?,
        commit_seq: row.get(20)?,
        has_request: row.get(21)?,
        has_result: row.get(22)?,
        attempts_started: row.get(23)?,
        dispatches_possible: row.get(24)?,
        halt_resolution: row.get(25)?,
        outside_word: row.get(26)?,
    })
}

/// (sealed value, seal version, wrapped data key) of one column.
type SealedColumn = (Option<Vec<u8>>, u32, Option<Vec<u8>>);

impl TaskStore {
    /// Accept one task: commit it with its key, key mapping, fingerprint, operation id and ledger row in one
    /// transaction, and return only after the commit and the durability check.
    ///
    /// An identical request under a known scoped key returns the original task, its state, its original operation id
    /// and its replay window (`replayed`); a different fingerprint is [`StoreError::KeyConflict`]; two concurrent
    /// identical requests yield one task. Nothing is accepted while fenced, and the store never evicts a live
    /// identity to make room.
    ///
    /// # Errors
    /// [`StoreError::Fenced`], [`StoreError::SealUnavailable`], [`StoreError::KeyConflict`], [`StoreError::KeyErased`],
    /// [`StoreError::QuotaExceeded`], [`StoreError::Full`] or [`StoreError::Unavailable`]. Every error but `Fenced`
    /// leaves the store exactly as it was; `Fenced` after a commit may leave the task committed (see the module docs).
    pub fn accept(&self, request: &AcceptRequest<'_>) -> Result<Acceptance, StoreError> {
        let cx = Context {
            fence: &self.fence,
            keys: self.keys.as_ref(),
            idem: self.idem.as_ref(),
            clock: self.clock.as_ref(),
            config: &self.config,
        };
        let plan = accept::plan(&cx, request)?;
        // Every step that takes the writer takes the lock first and checks the fence second, so a caller that
        // waited for the lock sees a fence the holder raised. The key port is called with no lock held.
        let mapped = {
            let conn = self.lock();
            self.fence.check()?;
            accept::is_mapped(&conn, request, &plan)?
        };
        let mut prepared = if mapped {
            None
        } else {
            Some(accept::prepare(&cx, request)?)
        };
        loop {
            let outcome = {
                let mut conn = self.lock();
                self.fence.check()?;
                let outcome = accept::attempt(&mut conn, &cx, request, &plan, prepared.take())?;
                // Still under the writer lock: a concurrent retry cannot trace its `replay` before the
                // commit it replays.
                if let (accept::Attempt::Done(acceptance), Some(sink)) = (&outcome, &self.trace) {
                    let event = if acceptance.replayed {
                        "replay"
                    } else {
                        "store_commit"
                    };
                    sink.event(event, Some(&acceptance.task_id), None);
                }
                outcome
            };
            match outcome {
                accept::Attempt::Done(acceptance) => return Ok(acceptance),
                accept::Attempt::NeedsMaterial => {
                    prepared = Some(accept::prepare(&cx, request)?);
                }
            }
        }
    }

    /// One task by id, without its sealed content.
    ///
    /// # Errors
    /// The store cannot be read: absence is never inferred from a failed read.
    pub fn task(&self, task_id: &str) -> Result<Option<TaskView>, StoreError> {
        self.fence.check()?;
        self.lock()
            .query_row(
                &format!("SELECT {VIEW_COLUMNS} FROM task WHERE task_id = ?1"),
                [task_id],
                view_row,
            )
            .optional()
            .map_err(db)
    }

    /// What an identical retry of `request` would be answered, read-only: the original task, its original operation id
    /// and its replay window (`replayed`), or `None` when the request has no key or its key names no live task. A key
    /// that names a request with another fingerprint is [`StoreError::KeyConflict`]. Nothing is created, so the door
    /// may answer a retry before it looks at the Spirit's state.
    ///
    /// # Errors
    /// [`StoreError::Fenced`], [`StoreError::SealUnavailable`] (no digest secret), [`StoreError::KeyConflict`] or
    /// [`StoreError::Unavailable`].
    pub fn replay_of(&self, request: &AcceptRequest<'_>) -> Result<Option<Acceptance>, StoreError> {
        let cx = Context {
            fence: &self.fence,
            keys: self.keys.as_ref(),
            idem: self.idem.as_ref(),
            clock: self.clock.as_ref(),
            config: &self.config,
        };
        let plan = accept::plan(&cx, request)?;
        let conn = self.lock();
        self.fence.check()?;
        let replay = accept::replay_of(&conn, &cx, request, &plan)?;
        if let (Some(acceptance), Some(sink)) = (&replay, &self.trace) {
            sink.event("replay", Some(&acceptance.task_id), None);
        }
        Ok(replay)
    }

    /// Every task that is not terminal, oldest commit first.
    ///
    /// # Errors
    /// The store cannot be read.
    pub fn non_terminal(&self) -> Result<Vec<TaskView>, StoreError> {
        self.fence.check()?;
        let conn = self.lock();
        let mut statement = conn
            .prepare(&format!(
                "SELECT {VIEW_COLUMNS} FROM task WHERE state IN ('accepted', 'running') ORDER BY commit_seq"
            ))
            .map_err(db)?;
        let rows = statement.query_map([], view_row).map_err(db)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(db)
    }

    /// The request text of a task that has not ended; `None` once the terminal commit nulled it or after erasure.
    ///
    /// # Errors
    /// [`StoreError::SealUnavailable`] with no healthy key; [`StoreError::SealInvalid`] when the sealed value does not
    /// open under its task id, kind and schema version.
    pub fn request_text(&self, task_id: &str) -> Result<Option<String>, StoreError> {
        self.open_column(task_id, Kind::Request, "sealed_request")
    }

    /// The sealed result text of a task, `None` if it has none.
    ///
    /// # Errors
    /// As [`Self::request_text`].
    pub fn result_text(&self, task_id: &str) -> Result<Option<String>, StoreError> {
        self.open_column(task_id, Kind::Result, "sealed_result")
    }

    fn open_column(
        &self,
        task_id: &str,
        kind: Kind,
        column: &str,
    ) -> Result<Option<String>, StoreError> {
        self.fence.check()?;
        let keys = self
            .keys
            .as_ref()
            .ok_or_else(|| StoreError::SealUnavailable("no key port".to_owned()))?;
        let found: Option<SealedColumn> = self
            .lock()
            .query_row(
                &format!(
                    "SELECT t.{column}, t.seal_version, k.wrapped_data_key
                       FROM task t LEFT JOIN task_key k ON k.task_id = t.task_id WHERE t.task_id = ?1"
                ),
                [task_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(db)?;
        let Some((Some(sealed), version, wrapped)) = found else {
            return Ok(None);
        };
        let wrapped = wrapped
            .ok_or_else(|| StoreError::SealInvalid("the task's data key is gone".to_owned()))?;
        let plaintext = keys
            .task_key(&wrapped)?
            .open(task_id, kind, version, &sealed)?;
        String::from_utf8(plaintext)
            .map(Some)
            .map_err(|_| StoreError::SealInvalid("the sealed text is not UTF-8".to_owned()))
    }

    /// Every ledger row, oldest commit first: ids and codes only. The evaluator reads this as the denominator.
    ///
    /// # Errors
    /// The store cannot be read.
    pub fn ledger(&self) -> Result<Vec<LedgerRow>, StoreError> {
        self.fence.check()?;
        let conn = self.lock();
        let mut statement = conn
            .prepare(
                "SELECT task_id, commit_seq, terminal_code, erased FROM ledger ORDER BY commit_seq",
            )
            .map_err(db)?;
        let rows = statement
            .query_map([], |row| {
                Ok(LedgerRow {
                    task_id: row.get(0)?,
                    commit_seq: row.get(1)?,
                    terminal_code: row.get(2)?,
                    erased: row.get(3)?,
                })
            })
            .map_err(db)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(db)
    }
}
