//! Story 43.4 — the append-once row of a directed task and the claim that makes it once.
//!
//! A task's acceptance row (and later its terminal row) is written by [`TransparencyLogAdapter::append_task_event`]:
//! under the rotation gate and one `IMMEDIATE` transaction on the adapter's own connection (opened by
//! `open_log_connection`, so `maos_tlog_writer()` is registered) it inserts the frame row, whose id is a function of
//! `(task id, event kind)`, and the permanent claim `(task_id, event_kind, frame_id, committed_ns)` in
//! `transparency_log_task_events`. A second call returns [`TaskAppend::AlreadyExists`] with the original frame id,
//! also after rotation sealed the row and expiry removed its sealed id: the claim does not depend on row retention.
//! It never panics and never writes twice; the panicking `insert_frame_event*` writers are unchanged.
//!
//! The claim table is the one place that can tell "never written" from "written and expired" (the sealed-id table
//! loses its rows with the segment). Its `BEFORE UPDATE` trigger always aborts and its `BEFORE DELETE` trigger aborts
//! unless the connection registered `maos_tlog_writer()`, so only [`TransparencyLogAdapter::retire_task_claims`] on
//! an opener connection deletes. Claim bytes are charged to `tlog_state.store_bytes` in the inserting transaction
//! and released, exactly as charged, in the retiring one, so `rotation_due` never reads claims as live data; where no
//! `tlog_state` exists (a Host that has not activated the evidence store) nothing is charged and nothing released.
//!
//! Lock order (`writer_interlock.lock_order`): the rotation gate, then the adapter mutex, then the SQLite
//! transaction. No caller's task transaction is open here.

// maos-control: task_acceptance_log
// maos-control: task_claim_retirement

use maos_domain::invariants::i3::FrameOrigin;
use rusqlite::functions::FunctionFlags;
use rusqlite::{params, Connection, OptionalExtension as _, Transaction, TransactionBehavior};

use super::{wall_clock_now_ns, FrameKind, TransparencyLogAdapter, FRAME_ROW_INSERT_SQL};

/// The claim table, its immutability trigger and its delete guard.
const CLAIMS_SQL: &str = "\
CREATE TABLE IF NOT EXISTS transparency_log_task_events (
    task_id       TEXT    NOT NULL,
    event_kind    TEXT    NOT NULL CHECK (event_kind IN ('accepted', 'terminal', 'store_opened', 'halt_resolved',
                                                        'caller_input_ignored', 'cancel_ignored')),
    frame_id      BLOB    NOT NULL,
    committed_ns  INTEGER NOT NULL,
    counted_bytes INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (task_id, event_kind)
) WITHOUT ROWID;
CREATE TRIGGER IF NOT EXISTS transparency_log_task_events_immutable
    BEFORE UPDATE ON transparency_log_task_events
    BEGIN SELECT RAISE(ABORT, 'task event claims are immutable'); END;
CREATE TRIGGER IF NOT EXISTS transparency_log_task_events_retire_only
    BEFORE DELETE ON transparency_log_task_events
    WHEN maos_tlog_writer() IS NOT 1
    BEGIN SELECT RAISE(ABORT, 'a task event claim is deleted only by the retirement path'); END;
";

/// How far each task store had come when the log last heard of it: one row per store, which only rises. It outlives
/// every claim, so a store put back to an earlier point is known however long ago its tasks' claims retired.
const STORES_SQL: &str = "\
CREATE TABLE IF NOT EXISTS transparency_log_task_stores (
    store_id   TEXT    NOT NULL PRIMARY KEY,
    commit_seq INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TRIGGER IF NOT EXISTS transparency_log_task_stores_only_rise
    BEFORE UPDATE ON transparency_log_task_stores
    WHEN NEW.store_id IS NOT OLD.store_id OR NEW.commit_seq < OLD.commit_seq
    BEGIN SELECT RAISE(ABORT, 'the recorded generation of a task store never falls'); END;
";

/// What a claim costs the evidence counter beyond its column bytes: with the counter's own 8 bytes of row overhead
/// the claim is charged its columns plus 48 bytes (the contract's figure for the claim table's per-row cost).
pub const CLAIM_OVERHEAD_BYTES: i64 = 40;

/// Create the claim table and its triggers on `conn`. The connection is an opener connection (E36's one registration
/// of `maos_tlog_writer()`), or the in-memory test connection, which registers the function itself through
/// [`register_writer_for_memory`].
pub(super) fn ensure_claims(conn: &Connection) -> rusqlite::Result<()> {
    widen_claim_kinds(conn)?;
    conn.execute_batch(CLAIMS_SQL)?;
    conn.execute_batch(STORES_SQL)
}

/// A log written before the newest kind existed holds the claim table with a narrower `CHECK`, which SQLite cannot
/// alter in place: copy it into the current shape, in one transaction, so every claim survives or nothing changes.
fn widen_claim_kinds(conn: &Connection) -> rusqlite::Result<()> {
    let narrow = || {
        conn.query_row(
            "SELECT instr(sql, '''cancel_ignored''') = 0 FROM sqlite_master
             WHERE type = 'table' AND name = 'transparency_log_task_events'",
            [],
            |row| row.get::<_, bool>(0),
        )
        .optional()
        .map(|found| found == Some(true))
    };
    if !narrow()? {
        return Ok(());
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    // Asked again under the write lock: another opener may have done it meanwhile.
    if !narrow()? {
        return Ok(());
    }
    // The triggers would follow the renamed table and keep their names from being created on the new one.
    tx.execute_batch(
        "DROP TRIGGER IF EXISTS transparency_log_task_events_immutable;
         DROP TRIGGER IF EXISTS transparency_log_task_events_retire_only;
         ALTER TABLE transparency_log_task_events RENAME TO transparency_log_task_events_narrow;",
    )?;
    tx.execute_batch(CLAIMS_SQL)?;
    tx.execute_batch(
        "INSERT INTO transparency_log_task_events SELECT * FROM transparency_log_task_events_narrow;
         DROP TABLE transparency_log_task_events_narrow;",
    )?;
    tx.commit()
}

/// The in-memory constructor's stand-in for the opener's registration, so a retirement can delete there. Test
/// adapters only: every file-backed connection comes from `open_log_connection`.
pub(super) fn register_writer_for_memory(conn: &Connection) -> rusqlite::Result<()> {
    conn.create_scalar_function(
        super::TLOG_WRITER_FUNCTION,
        0,
        FunctionFlags::SQLITE_UTF8
            | FunctionFlags::SQLITE_DETERMINISTIC
            | FunctionFlags::SQLITE_INNOCUOUS,
        |_| Ok(1_i64),
    )
}

/// The kinds of one-per-task rows. `StoreOpened` names a store, not a task: its task id is `store:<store id>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskEventKind {
    Accepted,
    Terminal,
    StoreOpened,
    HaltResolved,
    /// An outside caller's reply to a held task, ignored (Story 39.7).
    CallerInputIgnored,
    /// An outside caller's cancel, acknowledged and ignored (Story 39.7).
    CancelIgnored,
}

impl TaskEventKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Terminal => "terminal",
            Self::StoreOpened => "store_opened",
            Self::HaltResolved => "halt_resolved",
            Self::CallerInputIgnored => "caller_input_ignored",
            Self::CancelIgnored => "cancel_ignored",
        }
    }
}

/// The frame id of the row of `(task_id, kind)`: the first 16 bytes of SHA-256 over a domain tag, the task id and
/// the kind, so the log's own primary key refuses a second row while the live row exists.
#[must_use]
pub fn task_event_frame_id(task_id: &str, kind: TaskEventKind) -> [u8; 16] {
    event_frame_id(task_id, kind.as_str())
}

fn event_frame_id(task_id: &str, label: &str) -> [u8; 16] {
    let mut context = ring::digest::Context::new(&ring::digest::SHA256);
    context.update(b"maos.task-event.v1\0");
    context.update(task_id.as_bytes());
    context.update(&[0]);
    context.update(label.as_bytes());
    let digest = context.finish();
    let mut id = [0_u8; 16];
    id.copy_from_slice(&digest.as_ref()[..16]);
    id
}

/// What the claim of `(task_id, kind)` is charged: its column bytes and the table's overhead (see
/// [`CLAIM_OVERHEAD_BYTES`]). Release subtracts the same figure from the stored `counted_bytes`.
fn claim_column_bytes(task_id: &str, kind: TaskEventKind) -> i64 {
    let columns = task_id.len() + kind.as_str().len() + 16 + 8 + 8;
    i64::try_from(columns)
        .unwrap_or(i64::MAX / 2)
        .saturating_add(CLAIM_OVERHEAD_BYTES)
}

/// What the claim of `(task_id, kind)` costs `tlog_state.store_bytes`: charged at insert, released at retirement.
#[must_use]
pub fn task_claim_charge(task_id: &str, kind: TaskEventKind) -> i64 {
    maos_tlog::row_cost(claim_column_bytes(task_id, kind))
}

/// One row to append once.
#[derive(Debug, Clone, Copy)]
pub struct TaskEvent<'a> {
    pub task_id: &'a str,
    pub kind: TaskEventKind,
    pub spirit_pid: u32,
    /// `task.<id>:accepted`, `task.<id>:<state>` or `task.store:opened`.
    pub intent: &'a str,
    pub correlation_id: &'a str,
    /// Metadata only (ids, state, reason code, halt id); the adapter's redaction runs over it as for every row.
    pub payload: &'a [u8],
    /// Whether the row gets a claim. A row written after its task's claims retired gets none, because nothing would
    /// retire it; it is then written once only while the log still knows its frame id.
    pub claimed: bool,
}

/// The outcome of [`TransparencyLogAdapter::append_task_event`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskAppend {
    /// This call inserted the row and the claim, in one committed transaction.
    Written([u8; 16]),
    /// The claim (or the live row, or its sealed id) already existed: nothing was inserted. The frame id is the
    /// original row's, which may be sealed or expired by now.
    AlreadyExists([u8; 16]),
}

impl TaskAppend {
    #[must_use]
    pub fn frame_id(self) -> [u8; 16] {
        match self {
            Self::Written(id) | Self::AlreadyExists(id) => id,
        }
    }

    #[must_use]
    pub fn is_written(self) -> bool {
        matches!(self, Self::Written(_))
    }
}

/// Why an append or a retirement did not commit. Carries no SQL text and no payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TaskLogError {
    /// The claim table could not be read, so whether the row exists is not known. Nothing was inserted, and the
    /// caller must not deliver the task.
    #[error("the task claim table cannot be read; nothing was written")]
    ClaimsUnreadable,
    /// The write or its commit failed; a retry meets the claim if the commit did land.
    #[error("the task log row could not be written")]
    WriteFailed,
}

/// What [`TransparencyLogAdapter::retire_task_claims`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaimsRetired {
    /// Claims deleted by this call; `0` means a repeat found none.
    pub claims: usize,
    /// Bytes taken off `tlog_state.store_bytes` (0 where nothing had been charged).
    pub released_bytes: i64,
}

impl TransparencyLogAdapter {
    /// Append the row of `event` and its claim, once.
    ///
    /// # Errors
    /// [`TaskLogError::ClaimsUnreadable`] when the claim lookup fails (nothing is inserted);
    /// [`TaskLogError::WriteFailed`] for any other failure (rolled back).
    pub fn append_task_event(&self, event: &TaskEvent<'_>) -> Result<TaskAppend, TaskLogError> {
        let payload = self.redaction.redact(event.payload);
        let frame_id = task_event_frame_id(event.task_id, event.kind);
        let _gate = self.gate();
        let mut inner = self.inner.lock();
        let _rank = maos_tlog::erasure_lock::held(maos_tlog::erasure_lock::Rank::Inner);
        let boot_nonce = inner.boot_nonce;
        let tx = inner
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| TaskLogError::WriteFailed)?;
        // The claim is the authority: it survives the row's rotation and the segment's expiry.
        let claimed: Option<Vec<u8>> = tx
            .query_row(
                "SELECT frame_id FROM transparency_log_task_events WHERE task_id = ?1 AND event_kind = ?2",
                params![event.task_id, event.kind.as_str()],
                |row| row.get(0),
            )
            .optional()
            .map_err(|_| TaskLogError::ClaimsUnreadable)?;
        if let Some(bytes) = claimed {
            let original = <[u8; 16]>::try_from(bytes.as_slice())
                .map_err(|_| TaskLogError::ClaimsUnreadable)?;
            return Ok(TaskAppend::AlreadyExists(original));
        }
        if Self::is_retained_frame_id(&tx, &frame_id).map_err(|_| TaskLogError::WriteFailed)? {
            return Ok(TaskAppend::AlreadyExists(frame_id));
        }
        let timestamp_ns = wall_clock_now_ns();
        let inserted = tx
            .prepare_cached(FRAME_ROW_INSERT_SQL)
            .and_then(|mut statement| {
                statement.execute(params![
                    &frame_id[..],
                    timestamp_ns as i64,
                    i64::from(event.spirit_pid),
                    "",
                    "",
                    boot_nonce as i64,
                    None::<&[u8]>,
                    FrameKind::TelemetryEvent as i64,
                    event.intent,
                    event.correlation_id,
                    &payload[..],
                    FrameOrigin::Kernel as i64,
                ])
            });
        match inserted {
            Ok(_) => {}
            // The live row exists with no claim (a row an earlier build wrote under this id, or a claim that
            // retired): the row is the original, and no new claim is made for it.
            Err(error) if Self::is_duplicate_primary_key(&error) => {
                return Ok(TaskAppend::AlreadyExists(frame_id));
            }
            Err(_) => return Err(TaskLogError::WriteFailed),
        }
        if event.claimed {
            let counted = charge_claim(&tx, claim_column_bytes(event.task_id, event.kind))?;
            tx.execute(
                "INSERT INTO transparency_log_task_events (task_id, event_kind, frame_id, committed_ns, counted_bytes)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    event.task_id,
                    event.kind.as_str(),
                    &frame_id[..],
                    timestamp_ns as i64,
                    counted,
                ],
            )
            .map_err(|_| TaskLogError::WriteFailed)?;
        }
        #[cfg(feature = "crash-points")]
        if event.kind == TaskEventKind::Accepted {
            crate::crash::kill_point_with(
                crate::crash::APPEND_ONCE_BEFORE_COMMIT,
                "event=accepted",
            );
        }
        tx.commit().map_err(|_| TaskLogError::WriteFailed)?;
        inner.last_frame_id = frame_id;
        Ok(TaskAppend::Written(frame_id))
    }

    /// The frame id the claim of `(task_id, kind)` names, `None` when there is no claim.
    ///
    /// # Errors
    /// [`TaskLogError::ClaimsUnreadable`].
    pub fn task_claim(
        &self,
        task_id: &str,
        kind: TaskEventKind,
    ) -> Result<Option<[u8; 16]>, TaskLogError> {
        let inner = self.inner.lock();
        let bytes: Option<Vec<u8>> = inner
            .conn
            .query_row(
                "SELECT frame_id FROM transparency_log_task_events WHERE task_id = ?1 AND event_kind = ?2",
                params![task_id, kind.as_str()],
                |row| row.get(0),
            )
            .optional()
            .map_err(|_| TaskLogError::ClaimsUnreadable)?;
        bytes
            .map(|bytes| {
                <[u8; 16]>::try_from(bytes.as_slice()).map_err(|_| TaskLogError::ClaimsUnreadable)
            })
            .transpose()
    }

    /// The number of claims the table holds (all tasks, all kinds).
    ///
    /// # Errors
    /// [`TaskLogError::ClaimsUnreadable`].
    pub fn task_claim_count(&self) -> Result<u64, TaskLogError> {
        let inner = self.inner.lock();
        let count: i64 = inner
            .conn
            .query_row(
                "SELECT COUNT(*) FROM transparency_log_task_events",
                [],
                |row| row.get(0),
            )
            .map_err(|_| TaskLogError::ClaimsUnreadable)?;
        Ok(u64::try_from(count).unwrap_or(0))
    }

    /// Every claim as `(task id, claim kind)`, for the boot's out-of-step check.
    ///
    /// # Errors
    /// [`TaskLogError::ClaimsUnreadable`].
    pub fn task_claims(&self) -> Result<Vec<(String, String)>, TaskLogError> {
        let inner = self.inner.lock();
        let mut statement = inner
            .conn
            .prepare("SELECT task_id, event_kind FROM transparency_log_task_events")
            .map_err(|_| TaskLogError::ClaimsUnreadable)?;
        let claims = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
            .map_err(|_| TaskLogError::ClaimsUnreadable)?;
        Ok(claims)
    }

    /// Record that the task store `store_id` has committed `commit_seq`. A lower number than the one held changes
    /// nothing. Call it only for a commit that is already durable in the store.
    ///
    /// # Errors
    /// [`TaskLogError::WriteFailed`].
    pub fn raise_store_generation(
        &self,
        store_id: &str,
        commit_seq: i64,
    ) -> Result<(), TaskLogError> {
        let _gate = self.gate();
        let inner = self.inner.lock();
        let _rank = maos_tlog::erasure_lock::held(maos_tlog::erasure_lock::Rank::Inner);
        inner
            .conn
            .execute(
                "INSERT INTO transparency_log_task_stores (store_id, commit_seq) VALUES (?1, ?2)
                 ON CONFLICT (store_id) DO UPDATE SET commit_seq = excluded.commit_seq
                 WHERE excluded.commit_seq > commit_seq",
                params![store_id, commit_seq],
            )
            .map(|_| ())
            .map_err(|_| TaskLogError::WriteFailed)
    }

    /// Every task store the log knows, as `(store id, highest commit)`.
    ///
    /// # Errors
    /// [`TaskLogError::ClaimsUnreadable`].
    pub fn task_stores(&self) -> Result<Vec<(String, i64)>, TaskLogError> {
        let inner = self.inner.lock();
        let mut statement = inner
            .conn
            .prepare(
                "SELECT store_id, commit_seq FROM transparency_log_task_stores ORDER BY store_id",
            )
            .map_err(|_| TaskLogError::ClaimsUnreadable)?;
        let rows = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|_| TaskLogError::ClaimsUnreadable)?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|_| TaskLogError::ClaimsUnreadable)
    }

    /// Step 2 of claim retirement: in one transaction delete every claim of `task_id`, release exactly the bytes
    /// each was charged, and write the metadata row `task.<id>:claims_retired`. Idempotent: a call that finds no
    /// claim changes nothing (no row, no counter move), so a repeat after a kill between steps 2 and 3 is safe.
    ///
    /// # Errors
    /// [`TaskLogError::ClaimsUnreadable`] when the claims cannot be read; [`TaskLogError::WriteFailed`] otherwise.
    pub fn retire_task_claims(
        &self,
        task_id: &str,
        spirit_pid: u32,
    ) -> Result<ClaimsRetired, TaskLogError> {
        let _gate = self.gate();
        let mut inner = self.inner.lock();
        let _rank = maos_tlog::erasure_lock::held(maos_tlog::erasure_lock::Rank::Inner);
        let boot_nonce = inner.boot_nonce;
        let tx = inner
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| TaskLogError::WriteFailed)?;
        let counted: Vec<i64> = {
            let mut statement = tx
                .prepare(
                    "SELECT counted_bytes FROM transparency_log_task_events WHERE task_id = ?1",
                )
                .map_err(|_| TaskLogError::ClaimsUnreadable)?;
            let rows = statement
                .query_map([task_id], |row| row.get::<_, i64>(0))
                .map_err(|_| TaskLogError::ClaimsUnreadable)?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|_| TaskLogError::ClaimsUnreadable)?
        };
        if counted.is_empty() {
            return Ok(ClaimsRetired {
                claims: 0,
                released_bytes: 0,
            });
        }
        let mut released = 0_i64;
        for bytes in counted.iter().copied().filter(|bytes| *bytes > 0) {
            released = released.saturating_add(release_claim(&tx, bytes)?);
        }
        tx.execute(
            "DELETE FROM transparency_log_task_events WHERE task_id = ?1",
            [task_id],
        )
        .map_err(|_| TaskLogError::WriteFailed)?;
        let frame_id = event_frame_id(task_id, "claims_retired");
        let body = serde_json::json!({ "task_id": task_id, "claims": counted.len() }).to_string();
        let metadata = self.redaction.redact(body.as_bytes());
        let retained =
            Self::is_retained_frame_id(&tx, &frame_id).map_err(|_| TaskLogError::WriteFailed)?;
        if !retained {
            let inserted = tx
                .prepare_cached(FRAME_ROW_INSERT_SQL)
                .and_then(|mut statement| {
                    statement.execute(params![
                        &frame_id[..],
                        wall_clock_now_ns() as i64,
                        i64::from(spirit_pid),
                        "",
                        "",
                        boot_nonce as i64,
                        None::<&[u8]>,
                        FrameKind::TelemetryEvent as i64,
                        format!("task.{task_id}:claims_retired"),
                        format!("maos.task/{task_id}"),
                        &metadata[..],
                        FrameOrigin::Kernel as i64,
                    ])
                });
            match inserted {
                Ok(_) => {}
                Err(error) if Self::is_duplicate_primary_key(&error) => {}
                Err(_) => return Err(TaskLogError::WriteFailed),
            }
        }
        tx.commit().map_err(|_| TaskLogError::WriteFailed)?;
        Ok(ClaimsRetired {
            claims: counted.len(),
            released_bytes: released,
        })
    }
}

fn has_counter_table(conn: &Connection) -> Result<bool, TaskLogError> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'tlog_state')",
        [],
        |row| row.get(0),
    )
    .map_err(|_| TaskLogError::WriteFailed)
}

/// Take a claim's bytes off the counter in the retiring transaction: exactly what was charged (`counted` column
/// bytes plus the counter's row overhead). Returns the bytes released; `0` where the counter is gone (a rebuilt
/// store starts again at zero, and the counter stops at zero anyway).
fn release_claim(conn: &Connection, column_bytes: i64) -> Result<i64, TaskLogError> {
    if !has_counter_table(conn)? {
        return Ok(0);
    }
    match maos_tlog::release_row(conn, column_bytes) {
        Ok(()) => Ok(maos_tlog::row_cost(column_bytes)),
        Err(maos_tlog::CycleError::StateAbsent) => Ok(0),
        Err(_) => Err(TaskLogError::WriteFailed),
    }
}

/// Charge a claim to the evidence counter in the inserting transaction. Returns the column bytes charged, `0` where
/// the Host has no counter (no `tlog_state` table, or no state row): nothing is then charged and nothing is released.
fn charge_claim(conn: &Connection, column_bytes: i64) -> Result<i64, TaskLogError> {
    if !has_counter_table(conn)? {
        return Ok(0);
    }
    match maos_tlog::charge_row(conn, column_bytes) {
        Ok(()) => Ok(column_bytes),
        Err(maos_tlog::CycleError::StateAbsent) => Ok(0),
        Err(_) => Err(TaskLogError::WriteFailed),
    }
}
