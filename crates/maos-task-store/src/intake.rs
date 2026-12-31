//! Story 43.3 — what the Host's intake needs beyond accept: the interim state transitions, the peer listing and the
//! legacy import.
//!
//! A task goes `accepted` to `running` by [`TaskStore::begin_attempt`] (story 43.5) and ends by exactly two
//! conditional updates and no other route (story 43.6): [`TaskStore::fail_unstarted`] (`WHERE state = 'accepted'`) and
//! [`TaskStore::terminalize`] (`WHERE state = 'running' AND current_attempt = :attempt_id AND erasing = 0`). The
//! outcome of a turn is [`decide`]'s: halted over completed over orphaned over failed. A second caller is handed the
//! stored outcome, and an earlier attempt's proposal is refused.
//!
//! Every function commits and runs the durability check before it returns, and fences like `accept` does.

// maos-control: task_store_write
// maos-control: task_terminal

use rusqlite::{params, OptionalExtension as _, Transaction, TransactionBehavior};

use crate::error::{db, StoreError};
use crate::keys::Scope;
use crate::model::{is_failure_reason, StoredState, TaskView};
use crate::seal::{Kind, SEAL_VERSION};
use crate::store::TaskStore;
use crate::view::{view_row, VIEW_COLUMNS};

/// What the Host knows when a task's turn ends, held in memory until the one terminal commit.
#[derive(Debug, Clone, Copy, Default)]
pub struct Evidence<'a> {
    /// A halt the kernel recorded on the target since the turn began: `(halt id, halt state)`.
    pub halt: Option<(&'a str, &'a str)>,
    /// The caller-facing (already redacted) answer the runner returned.
    pub answer: Option<&'a str>,
    /// The kernel journaled `task.orphaned` for the turn.
    pub orphaned: bool,
    /// The runner's typed failure.
    pub failure: Option<&'a str>,
}

/// The one terminal record a task gets.
#[derive(Clone, PartialEq, Eq)]
pub struct Proposal {
    pub state: StoredState,
    pub reason: Option<String>,
    pub halt: Option<(String, String)>,
    /// The text sealed as the task's result; only a `completed` proposal carries one.
    pub result: Option<String>,
}

/// The result of a proposal, sealed under its task's data key; `None` when there is none to store.
pub struct SealedOutcome(Option<Vec<u8>>);

impl std::fmt::Debug for Proposal {
    /// Everything but the answer text, which is task content and never reaches a log or a panic message.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proposal")
            .field("state", &self.state)
            .field("reason", &self.reason)
            .field("halt", &self.halt)
            .field(
                "result",
                &self
                    .result
                    .as_ref()
                    .map(|text| format!("<{} bytes>", text.len())),
            )
            .finish()
    }
}

impl Proposal {
    /// A `failed` proposal with a typed reason.
    #[must_use]
    pub fn failed(reason: &str) -> Self {
        Self {
            state: StoredState::Failed,
            reason: Some(reason.to_owned()),
            halt: None,
            result: None,
        }
    }
}

/// The precedence of a task's outcome, evaluated once on the evidence in hand: a halt on the target wins and the
/// answer is not exposed; else the answer; else the orphan row; else the runner's failure.
#[must_use]
pub fn decide(evidence: &Evidence<'_>) -> Proposal {
    if let Some((halt_id, halt_state)) = evidence.halt {
        return Proposal {
            state: StoredState::Halted,
            reason: None,
            halt: Some((halt_id.to_owned(), halt_state.to_owned())),
            result: None,
        };
    }
    if let Some(answer) = evidence.answer {
        return Proposal {
            state: StoredState::Completed,
            reason: None,
            halt: None,
            result: Some(answer.to_owned()),
        };
    }
    if evidence.orphaned {
        return Proposal {
            state: StoredState::Orphaned,
            reason: Some("session_ended".to_owned()),
            halt: None,
            result: None,
        };
    }
    Proposal::failed(evidence.failure.unwrap_or("reply_unavailable"))
}

/// The result of an attempt to end a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// This call ended the task; the record is what was committed.
    Won(TaskView),
    /// The task had already ended; the stored record.
    AlreadyTerminal(TaskView),
    /// The task runs another attempt than the one proposing: nothing was written.
    StaleAttempt,
    /// The task is live but not in the state the update requires (never started, started, or being erased).
    Lost(TaskView),
    /// No such task.
    Unknown,
}

/// Which conditional update ends a task.
#[derive(Clone, Copy)]
enum From<'a> {
    Accepted,
    Running(&'a str),
}

/// A task an older binary accepted, read back from the log, to be imported as a terminal row.
#[derive(Debug, Clone)]
pub struct LegacyTask<'a> {
    pub task_id: &'a str,
    pub spirit_id: &'a str,
    pub origin: &'a str,
    pub actor: &'a str,
    /// A terminal state: the old outcome precedence (terminal row, else reply row, else orphan row), else `failed`
    /// with reason `legacy_interrupted`.
    pub state: StoredState,
    pub reason: Option<&'a str>,
    pub halt: Option<(&'a str, &'a str)>,
    pub accepted_ns: i64,
    pub ended_ns: Option<i64>,
    /// The retained caller-facing result, copied into `sealed_result`.
    pub result: Option<&'a str>,
    pub operation_id: Option<&'a str>,
    pub class_id: &'a str,
    /// The old SHA-256 digests of the keys that named this task (door keys; peer message ids were never journaled).
    pub legacy_keys: &'a [&'a [u8]],
}

/// What importing one legacy task did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Imported {
    New,
    /// The task id is already in the store; nothing was written.
    Present,
}

impl TaskStore {
    /// Run `change` in one `BEGIN IMMEDIATE` transaction, commit it, and run the durability check, fencing on a
    /// failed commit or check exactly as `accept` does.
    pub(crate) fn write<T>(
        &self,
        change: impl FnOnce(&Transaction<'_>) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        self.write_faulted(None, change)
    }

    /// [`Self::write`] whose durability check also fails when the crash point `sync_fault` is armed.
    fn write_faulted<T>(
        &self,
        sync_fault: Option<&'static str>,
        change: impl FnOnce(&Transaction<'_>) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        // The lock first, then the fence: a caller that waited for the lock must see a fence the holder raised.
        let mut conn = self.lock();
        self.fence.check()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db)?;
        let value = change(&tx)?;
        if let Err(error) = tx.commit() {
            return Err(crate::accept::commit_failure(
                &self.fence,
                self.clock.as_ref(),
                &error,
                "a commit",
            ));
        }
        crate::durability::synchronous_is_full(&conn)
            .and_then(|()| injected(sync_fault))
            .map_err(|error| {
                self.fence.raise(
                    &format!("the durability check after a commit failed: {error}"),
                    self.clock.as_ref(),
                )
            })?;
        Ok(value)
    }

    /// End a task that never started (`WHERE state = 'accepted'`) with a typed reason, without inventing an attempt.
    ///
    /// # Errors
    /// [`StoreError::Fenced`] or [`StoreError::Unavailable`].
    pub fn fail_unstarted(&self, task_id: &str, reason: &str) -> Result<Ended, StoreError> {
        self.end(
            task_id,
            From::Accepted,
            &Proposal::failed(reason),
            SealedOutcome(None),
        )
    }

    /// Seal the result of `proposal`, if it has one, for [`Self::terminalize_sealed`]. This calls the key port, which
    /// is never done while the store's one writer is held.
    ///
    /// # Errors
    /// [`StoreError::SealUnavailable`]; [`StoreError::Fenced`] or [`StoreError::Unavailable`].
    pub fn seal_outcome(
        &self,
        task_id: &str,
        proposal: &Proposal,
    ) -> Result<SealedOutcome, StoreError> {
        Ok(SealedOutcome(match &proposal.result {
            Some(text) => self.seal_result(task_id, text)?,
            None => None,
        }))
    }

    /// End the running attempt `attempt_id` of a task with the proposal [`decide`] made
    /// (`WHERE state = 'running' AND current_attempt = :attempt_id AND erasing = 0`). The first caller wins; a later
    /// one is handed the stored outcome as [`Ended::AlreadyTerminal`], an earlier attempt gets
    /// [`Ended::StaleAttempt`].
    ///
    /// # Errors
    /// [`StoreError::SealUnavailable`] when a `completed` proposal's result cannot be sealed (nothing is written);
    /// [`StoreError::Fenced`] or [`StoreError::Unavailable`].
    pub fn terminalize(
        &self,
        task_id: &str,
        attempt_id: &str,
        proposal: &Proposal,
    ) -> Result<Ended, StoreError> {
        let sealed = self.seal_outcome(task_id, proposal)?;
        self.terminalize_sealed(task_id, attempt_id, proposal, sealed)
    }

    /// [`Self::terminalize`] with the result of `proposal` already sealed by [`Self::seal_outcome`]: only the commit is
    /// left, so what the caller checked last is as fresh as it can be.
    ///
    /// # Errors
    /// [`StoreError::Fenced`] or [`StoreError::Unavailable`].
    pub fn terminalize_sealed(
        &self,
        task_id: &str,
        attempt_id: &str,
        proposal: &Proposal,
        sealed: SealedOutcome,
    ) -> Result<Ended, StoreError> {
        self.end(task_id, From::Running(attempt_id), proposal, sealed)
    }

    fn end(
        &self,
        task_id: &str,
        from: From<'_>,
        proposal: &Proposal,
        SealedOutcome(sealed_result): SealedOutcome,
    ) -> Result<Ended, StoreError> {
        if let Some(reason) = proposal.reason.as_deref() {
            if !is_failure_reason(reason) {
                return Err(StoreError::Unavailable(format!(
                    "{reason:?} is not one of the task failure reasons"
                )));
            }
        }
        let now = self.clock.now_ns();
        let window = self.config.replay_window_ns;
        let (expected, sync_fault) = match from {
            From::Accepted => (StoredState::Accepted, None),
            From::Running(_) => (StoredState::Running, TERMINAL_SYNC_FAULT),
        };
        let ended = self.write_faulted(sync_fault, |tx| {
            let Some(current) = load(tx, task_id)? else {
                return Ok(Ended::Unknown);
            };
            if current.state.is_terminal() {
                return Ok(Ended::AlreadyTerminal(current));
            }
            if current.state != expected || current.erasing {
                return Ok(Ended::Lost(current));
            }
            if let From::Running(attempt_id) = from {
                if current.current_attempt.as_deref() != Some(attempt_id) {
                    return Ok(Ended::StaleAttempt);
                }
            }
            let seq = next_seq(tx)?;
            let (halt_id, halt_state) = match &proposal.halt {
                Some((id, state)) => (Some(id.as_str()), Some(state.as_str())),
                None => (None, None),
            };
            tx.execute(
                "UPDATE task SET state = ?2, ended_ns = ?3, reason = ?4, halt_id = ?5, halt_state = ?6,
                                 sealed_result = ?7, sealed_request = NULL, replay_until_ns = ?8, commit_seq = ?9
                 WHERE task_id = ?1",
                params![
                    task_id,
                    proposal.state.as_str(),
                    now,
                    proposal.reason,
                    halt_id,
                    halt_state,
                    sealed_result,
                    now.saturating_add(window),
                    seq,
                ],
            )
            .map_err(db)?;
            tx.execute(
                "UPDATE ledger SET terminal_code = ?2, commit_seq = ?3 WHERE task_id = ?1",
                params![task_id, terminal_code(proposal), seq],
            )
            .map_err(db)?;
            // The attempt in flight ends with the task (a task ended before it started has none).
            tx.execute(
                "UPDATE attempt SET ended = ?2
                 WHERE attempt_id = (SELECT current_attempt FROM task WHERE task_id = ?1) AND ended IS NULL",
                params![task_id, proposal.state.as_str()],
            )
            .map_err(db)?;
            let ended = match load(tx, task_id)? {
                Some(view) => Ended::Won(view),
                None => Ended::Unknown,
            };
            #[cfg(any(feature = "crash-points", test))]
            if matches!(from, From::Running(_)) {
                crate::crash::kill_point(crate::crash::TERMINAL_BEFORE_COMMIT);
            }
            Ok(ended)
        })?;
        if let (Ended::Won(_), Some(sink)) = (&ended, &self.trace) {
            match from {
                From::Accepted => sink.event("fail_unstarted", Some(task_id), None),
                From::Running(attempt_id) if proposal.state != StoredState::Completed => {
                    sink.event("terminalize_fail", Some(task_id), Some(attempt_id));
                }
                // The model puts the reply before a completed commit: traced only where the turn traced it (an
                // installed Spirit; native Mira has no assignment row, so no delivery or reply event).
                From::Running(attempt_id) if sink.seen("reply_produced", Some(task_id)) => {
                    sink.event("terminalize", Some(task_id), Some(attempt_id));
                }
                From::Running(_) => {}
            }
        }
        Ok(ended)
    }

    /// Seal `text` as the result of `task_id` under the task's own data key. `None` when the task has no key row
    /// (it does not exist or was erased): the write then finds nothing to end.
    fn seal_result(&self, task_id: &str, text: &str) -> Result<Option<Vec<u8>>, StoreError> {
        let keys = self
            .keys
            .as_ref()
            .ok_or_else(|| StoreError::SealUnavailable("no key port".to_owned()))?;
        let wrapped: Option<Vec<u8>> = {
            let conn = self.lock();
            self.fence.check()?;
            conn.query_row(
                "SELECT wrapped_data_key FROM task_key WHERE task_id = ?1",
                [task_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(db)?
        };
        match wrapped {
            Some(wrapped) => Ok(Some(keys.task_key(&wrapped)?.seal(
                task_id,
                Kind::Result,
                text.as_bytes(),
            )?)),
            None => Ok(None),
        }
    }

    /// An A2A peer's own tasks, newest first (end time, else accept time, then id).
    ///
    /// # Errors
    /// The store cannot be read.
    pub fn list_for_peer(&self, peer: &str) -> Result<Vec<TaskView>, StoreError> {
        self.fence.check()?;
        let conn = self.lock();
        let mut statement = conn
            .prepare(&format!(
                "SELECT {VIEW_COLUMNS} FROM task WHERE origin = 'a2a' AND actor = ?1
                 ORDER BY COALESCE(ended_ns, accepted_ns) DESC, task_id DESC"
            ))
            .map_err(db)?;
        let rows = statement.query_map([peer], view_row).map_err(db)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(db)
    }

    /// Import one task an older binary accepted, as a terminal row with no fingerprint and no request text. One
    /// transaction per task, keyed by task id: a kill between two imports leaves the first imported and the repeat
    /// writes nothing twice. Its keys map to it with the legacy digest until `cutover_ns` plus the replay window.
    ///
    /// # Errors
    /// [`StoreError::SealUnavailable`] when a retained result cannot be sealed; [`StoreError::Fenced`] or
    /// [`StoreError::Unavailable`].
    pub fn import_legacy(&self, task: &LegacyTask<'_>) -> Result<Imported, StoreError> {
        if !task.state.is_terminal() {
            return Err(StoreError::Unavailable(
                "a legacy task is imported in a terminal state".to_owned(),
            ));
        }
        if let Some(reason) = task.reason {
            if !is_failure_reason(reason) {
                return Err(StoreError::Unavailable(format!(
                    "{reason:?} is not one of the task failure reasons"
                )));
            }
        }
        let window = self.config.replay_window_ns;
        let now = self.clock.now_ns();
        // A retained answer is sealed under a fresh data key before the write transaction opens (a key port call
        // is never made while the writer is held); a task already present discards it.
        let material = match task.result {
            Some(text) => {
                let keys = self
                    .keys
                    .as_ref()
                    .ok_or_else(|| StoreError::SealUnavailable("no key port".to_owned()))?;
                let (task_key, wrapped) = keys.new_task_key()?;
                Some((
                    task_key.seal(task.task_id, Kind::Result, text.as_bytes())?,
                    wrapped,
                ))
            }
            None => None,
        };
        let seal_key_id = self
            .keys
            .as_ref()
            .map_or("none", |keys| keys.key_id())
            .to_owned();
        let imported = self.write(|tx| {
            let present = tx
                .query_row("SELECT 1 FROM task WHERE task_id = ?1", [task.task_id], |_| Ok(()))
                .optional()
                .map_err(db)?
                .is_some();
            if present {
                return Ok(Imported::Present);
            }
            let cutover: i64 = tx
                .query_row("SELECT cutover_ns FROM meta WHERE singleton = 1", [], |row| row.get(0))
                .map_err(db)?;
            let seq = next_seq(tx)?;
            let (sealed_result, wrapped) = match &material {
                Some((sealed, wrapped)) => (Some(sealed.as_slice()), Some(wrapped.as_slice())),
                None => (None, None),
            };
            let operation_id = task.operation_id.map_or_else(|| format!("legacy:{}", task.task_id), str::to_owned);
            let (halt_id, halt_state) = match task.halt {
                Some((id, state)) => (Some(id), Some(state)),
                None => (None, None),
            };
            let ended = task.ended_ns.unwrap_or(task.accepted_ns);
            tx.execute(
                "INSERT INTO task (task_id, spirit_id, origin, actor, state, accepted_ns, ended_ns, reason, halt_id, halt_state,
                                   operation_id, requires_assertion, class_id, sealed_result, seal_version, seal_key_id,
                                   acceptance_logged, terminal_logged, claims_retired, replay_until_ns, commit_seq)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0, ?12, ?13, ?14, ?15, 1, 1, 1, ?16, ?17)",
                params![
                    task.task_id,
                    task.spirit_id,
                    task.origin,
                    task.actor,
                    task.state.as_str(),
                    task.accepted_ns,
                    ended,
                    task.reason,
                    halt_id,
                    halt_state,
                    operation_id,
                    task.class_id,
                    sealed_result,
                    SEAL_VERSION,
                    seal_key_id,
                    cutover.saturating_add(window),
                    seq,
                ],
            )
            .map_err(db)?;
            if let Some(wrapped) = wrapped {
                tx.execute(
                    "INSERT INTO task_key (task_id, wrapped_data_key) VALUES (?1, ?2)",
                    params![task.task_id, wrapped],
                )
                .map_err(db)?;
            }
            if let Some(idem) = self.idem.as_ref() {
                for legacy in task.legacy_keys {
                    tx.execute(
                        "INSERT INTO idem (scope, key_digest, legacy_digest, task_id, created_ns)
                         VALUES ('door', ?1, ?2, ?3, ?4) ON CONFLICT (scope, key_digest) DO NOTHING",
                        params![idem.imported_digest(Scope::Door, legacy), legacy, task.task_id, now],
                    )
                    .map_err(db)?;
                }
            } else if !task.legacy_keys.is_empty() {
                return Err(StoreError::SealUnavailable("no key port: the store holds no digest secret".to_owned()));
            }
            tx.execute(
                "INSERT INTO ledger (task_id, commit_seq, terminal_code) VALUES (?1, ?2, ?3)",
                params![
                    task.task_id,
                    seq,
                    terminal_code(&Proposal {
                        state: task.state,
                        reason: task.reason.map(str::to_owned),
                        halt: None,
                        result: None,
                    })
                ],
            )
            .map_err(db)?;
            Ok(Imported::New)
        })?;
        // The imported task is committed to the store like an accepted one: a retry that replays it follows this event.
        if let (Imported::New, Some(sink)) = (imported, &self.trace) {
            sink.event("store_commit", Some(task.task_id), None);
        }
        Ok(imported)
    }

    /// The highest log row id the legacy scan has covered (`meta.log_high_water_rowid`).
    ///
    /// # Errors
    /// The store cannot be read.
    pub fn log_high_water(&self) -> Result<i64, StoreError> {
        self.fence.check()?;
        self.lock()
            .query_row(
                "SELECT log_high_water_rowid FROM meta WHERE singleton = 1",
                [],
                |row| row.get(0),
            )
            .map_err(db)
    }

    /// Record how far the legacy scan has covered. The mark only moves forward.
    ///
    /// # Errors
    /// [`StoreError::Fenced`] or [`StoreError::Unavailable`].
    pub fn set_log_high_water(&self, rowid: i64) -> Result<(), StoreError> {
        self.write(|tx| {
            tx.execute(
                "UPDATE meta SET log_high_water_rowid = MAX(log_high_water_rowid, ?1) WHERE singleton = 1",
                [rowid],
            )
            .map_err(db)?;
            Ok(())
        })
    }

    /// When the store became the intake authority; imported keys replay without a fingerprint until this plus the
    /// replay window.
    ///
    /// # Errors
    /// The store cannot be read.
    pub fn cutover_ns(&self) -> Result<i64, StoreError> {
        self.fence.check()?;
        self.lock()
            .query_row(
                "SELECT cutover_ns FROM meta WHERE singleton = 1",
                [],
                |row| row.get(0),
            )
            .map_err(db)
    }
}

/// The crash point at the durability check of a terminal commit, in a build that has the crash points.
#[cfg(any(feature = "crash-points", test))]
const TERMINAL_SYNC_FAULT: Option<&str> = Some(crate::crash::TERMINAL_SYNC_FAULT);
#[cfg(not(any(feature = "crash-points", test)))]
const TERMINAL_SYNC_FAULT: Option<&str> = None;

/// The injected error of the fault point `point`, when the build has crash points and it is armed.
fn injected(point: Option<&'static str>) -> std::io::Result<()> {
    #[cfg(any(feature = "crash-points", test))]
    if let Some(point) = point {
        return crate::crash::fault_point(point);
    }
    let _ = point;
    Ok(())
}

/// One more than every commit sequence in the ledger.
pub(crate) fn next_seq(tx: &Transaction<'_>) -> Result<i64, StoreError> {
    tx.query_row(
        "SELECT COALESCE(MAX(commit_seq), 0) + 1 FROM ledger",
        [],
        |row| row.get(0),
    )
    .map_err(db)
}

/// Give `task_id` the next commit sequence, for a change that alters neither its state nor its outcome.
pub(crate) fn advance(tx: &Transaction<'_>, task_id: &str) -> Result<(), StoreError> {
    let seq = next_seq(tx)?;
    for table in ["task", "ledger"] {
        tx.execute(
            &format!("UPDATE {table} SET commit_seq = ?2 WHERE task_id = ?1"),
            params![task_id, seq],
        )
        .map_err(db)?;
    }
    Ok(())
}

fn load(tx: &Transaction<'_>, task_id: &str) -> Result<Option<TaskView>, StoreError> {
    tx.query_row(
        &format!("SELECT {VIEW_COLUMNS} FROM task WHERE task_id = ?1"),
        [task_id],
        view_row,
    )
    .optional()
    .map_err(db)
}

/// The ledger's code of a terminal record: the state, and for `failed` the reason.
fn terminal_code(proposal: &Proposal) -> String {
    match (proposal.state, &proposal.reason) {
        (StoredState::Failed, Some(reason)) => format!("failed:{reason}"),
        (state, _) => state.as_str().to_owned(),
    }
}
