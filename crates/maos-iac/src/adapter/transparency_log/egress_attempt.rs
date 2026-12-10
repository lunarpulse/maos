//! Story 29.3 — the write-ahead record of a Worker egress inference attempt.
//!
//! A pending row is committed (WAL, `synchronous=FULL`) before the proxy writes the first upstream
//! byte. The row carries only an opaque attempt id, the owner process and boot, the Worker pid, the
//! dispatch time and the typed-unknown cost body the attempt becomes if nothing settles it: never a
//! URL, header, prompt, reply or credential. Settlement inserts the cost frame and removes the row
//! in ONE transaction conditional on the row, so an attempt is accounted for exactly once; startup
//! recovery settles orphaned rows the same way as an unknown, and never talks to the provider.
//!
//! The table is created by [`TransparencyLogAdapter::egress_attempt_init`], not the shared schema:
//! a historical database without it reads as "no pending attempts".

use super::*;

const SCHEMA: &str = "\
CREATE TABLE IF NOT EXISTS egress_attempt_pending (
    attempt_id   TEXT    NOT NULL PRIMARY KEY,
    owner_pid    INTEGER NOT NULL,
    owner_boot   INTEGER NOT NULL,
    spirit_pid   INTEGER NOT NULL,
    dispatch_ns  INTEGER NOT NULL,
    body         BLOB    NOT NULL
);";

/// The bound on one pending body: a typed-unknown cost frame, never free text.
pub const MAX_PENDING_BODY: usize = 8 * 1024;

const COST_INTENT: &str = "cost:worker-egress";

/// An attempt as the reader projects it: dispatched, with no settlement committed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingEgressAttempt {
    pub attempt_id: String,
    pub boot_nonce: u64,
    pub spirit_pid: u32,
    pub dispatch_ns: u64,
    /// The serialized typed-unknown cost frame.
    pub body: Vec<u8>,
}

fn write_error(error: rusqlite::Error) -> AuditError {
    AuditError::SqliteWriteFatal(error)
}

impl TransparencyLogAdapter {
    /// Create the pending table and require durable commits for it. Fails closed: without a
    /// confirmed barrier no Worker request is dispatched.
    ///
    /// # Errors
    /// [`AuditError`] when the table cannot be created or the store is not `synchronous=FULL`.
    pub fn egress_attempt_init(&self) -> Result<(), AuditError> {
        let inner = self.inner.lock();
        inner.conn.execute_batch(SCHEMA).map_err(write_error)?;
        // FULL is the SQLite default; set it so a build-time default cannot weaken the barrier.
        inner
            .conn
            .execute_batch("PRAGMA synchronous=FULL;")
            .map_err(write_error)?;
        let level: i64 = inner
            .conn
            .query_row("PRAGMA synchronous", [], |row| row.get(0))
            .map_err(AuditError::SqliteRead)?;
        if level < 2 {
            return Err(AuditError::Serialization(
                "egress attempt journal is not synchronous=FULL".into(),
            ));
        }
        Ok(())
    }

    /// The write-ahead record: one durable commit that returns only when the row is on disk.
    ///
    /// # Errors
    /// [`AuditError`] when the row cannot be committed; the caller must not dispatch.
    pub fn egress_attempt_begin(
        &self,
        attempt_id: &str,
        spirit_pid: u32,
        dispatch_ns: u64,
        body: &[u8],
    ) -> Result<(), AuditError> {
        if body.len() > MAX_PENDING_BODY {
            return Err(AuditError::Serialization("pending body too large".into()));
        }
        let inner = self.inner.lock();
        inner
            .conn
            .execute(
                "INSERT INTO egress_attempt_pending \
                 (attempt_id, owner_pid, owner_boot, spirit_pid, dispatch_ns, body) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    attempt_id,
                    i64::from(std::process::id()),
                    inner.boot_nonce as i64,
                    i64::from(spirit_pid),
                    dispatch_ns as i64,
                    body,
                ],
            )
            .map(|_| ())
            .map_err(write_error)
    }

    /// Settle one attempt: insert `payload` as its kind-29 cost frame (original boot, Worker pid
    /// and dispatch time) and remove the pending row, in one transaction conditional on the row.
    /// `Ok(false)` means the attempt was already settled or recovered: nothing was written.
    ///
    /// # Errors
    /// [`AuditError`] when the transaction fails; neither change is kept.
    pub fn egress_attempt_settle(
        &self,
        attempt_id: &str,
        payload: &[u8],
    ) -> Result<bool, AuditError> {
        let redacted = self.redaction.redact(payload);
        let mut inner = self.inner.lock();
        let frame_id = Self::next_frame_id(&mut inner.next_frame_id_counter);
        let transaction = inner
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(write_error)?;
        let settled = settle_in(&transaction, attempt_id, &frame_id, &redacted)?;
        if settled {
            transaction.commit().map_err(write_error)?;
            inner.last_frame_id = frame_id;
        } else {
            transaction.rollback().map_err(write_error)?;
        }
        Ok(settled)
    }

    /// Finalize attempts a prior owner left pending, each as its stored typed unknown. Run once at
    /// exclusive daemon startup before any Worker is accepted. A row owned by this very process
    /// and boot is live and is never reclaimed. Idempotent: a second pass finds nothing.
    ///
    /// # Errors
    /// [`AuditError`] when a row cannot be finalized; earlier rows stay finalized.
    pub fn egress_attempts_recover(&self) -> Result<usize, AuditError> {
        let orphans: Vec<(String, Vec<u8>)> = {
            let inner = self.inner.lock();
            let mut statement = inner
                .conn
                .prepare(
                    "SELECT attempt_id, body FROM egress_attempt_pending \
                     WHERE NOT (owner_pid = ?1 AND owner_boot = ?2) ORDER BY dispatch_ns",
                )
                .map_err(AuditError::SqliteRead)?;
            let rows = statement
                .query_map(
                    rusqlite::params![i64::from(std::process::id()), inner.boot_nonce as i64],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .map_err(AuditError::SqliteRead)?
                .collect::<Result<_, _>>()
                .map_err(AuditError::SqliteRead)?;
            rows
        };
        let mut recovered = 0;
        for (attempt_id, body) in orphans {
            if self.egress_attempt_settle(&attempt_id, &body)? {
                recovered += 1;
            }
        }
        Ok(recovered)
    }

    /// The attempts dispatched in `[since_ns, until_ns]` with no settlement, for a read-only
    /// report. Reads only; a database without the table has none.
    ///
    /// # Errors
    /// [`AuditError`] when the table exists but cannot be read.
    pub fn egress_attempts_pending(
        &self,
        since_ns: u64,
        until_ns: u64,
    ) -> Result<Vec<PendingEgressAttempt>, AuditError> {
        let inner = self.inner.lock();
        let present = inner
            .conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type='table' AND name='egress_attempt_pending'",
                [],
                |_| Ok(()),
            )
            .optional()
            .map_err(AuditError::SqliteRead)?
            .is_some();
        if !present {
            return Ok(Vec::new());
        }
        let mut statement = inner
            .conn
            .prepare(
                "SELECT attempt_id, owner_boot, spirit_pid, dispatch_ns, body \
                 FROM egress_attempt_pending WHERE dispatch_ns >= ?1 AND dispatch_ns <= ?2 \
                 ORDER BY dispatch_ns, attempt_id",
            )
            .map_err(AuditError::SqliteRead)?;
        let rows = statement
            .query_map(
                rusqlite::params![
                    since_ns.min(i64::MAX as u64) as i64,
                    until_ns.min(i64::MAX as u64) as i64
                ],
                |row| {
                    Ok(PendingEgressAttempt {
                        attempt_id: row.get(0)?,
                        boot_nonce: row.get::<_, i64>(1)? as u64,
                        spirit_pid: row.get::<_, i64>(2)? as u32,
                        dispatch_ns: row.get::<_, i64>(3)? as u64,
                        body: row.get(4)?,
                    })
                },
            )
            .map_err(AuditError::SqliteRead)?
            .collect::<Result<_, _>>()
            .map_err(AuditError::SqliteRead);
        rows
    }

    /// Erasure of a forgotten principal reaches pending rows too, with the cost-frame predicate:
    /// no forgotten identity value can reappear through recovery. A held principal is left as is.
    ///
    /// # Errors
    /// [`AuditError`] when a pending row cannot be read or rewritten.
    pub(super) fn egress_attempt_scrub(&self, principal: &str) -> Result<(), AuditError> {
        let rewrites: Vec<(String, Vec<u8>)> = {
            let inner = self.inner.lock();
            let present = inner
                .conn
                .query_row(
                    "SELECT 1 FROM sqlite_master WHERE type='table' AND name='egress_attempt_pending'",
                    [],
                    |_| Ok(()),
                )
                .optional()
                .map_err(AuditError::SqliteRead)?
                .is_some();
            if !present {
                return Ok(());
            }
            let mut statement = inner
                .conn
                .prepare("SELECT attempt_id, body FROM egress_attempt_pending")
                .map_err(AuditError::SqliteRead)?;
            let rows: Vec<(String, Vec<u8>)> = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .map_err(AuditError::SqliteRead)?
                .collect::<Result<_, _>>()
                .map_err(AuditError::SqliteRead)?;
            let mut rewrites = Vec::new();
            for (attempt_id, body) in rows {
                let mut value: serde_json::Value = serde_json::from_slice(&body)
                    .map_err(|error| AuditError::Serialization(error.to_string()))?;
                if Self::scrub(FrameKind::CostAttribution as i64, &mut value, &[principal]) {
                    let body = serde_json::to_vec(&value)
                        .map_err(|error| AuditError::Serialization(error.to_string()))?;
                    rewrites.push((attempt_id, body));
                }
            }
            rewrites
        };
        if rewrites.is_empty() || self.is_under_legal_hold(principal)? {
            return Ok(());
        }
        let inner = self.inner.lock();
        for (attempt_id, body) in rewrites {
            inner
                .conn
                .execute(
                    "UPDATE egress_attempt_pending SET body = ?2 WHERE attempt_id = ?1",
                    rusqlite::params![attempt_id, body],
                )
                .map_err(write_error)?;
        }
        Ok(())
    }
}

/// The body of settlement, inside the caller's transaction: the row's own boot, pid and dispatch
/// time attribute the frame; a missing row writes nothing.
fn settle_in(
    transaction: &rusqlite::Transaction<'_>,
    attempt_id: &str,
    frame_id: &[u8; 16],
    payload: &[u8],
) -> Result<bool, AuditError> {
    let row: Option<(i64, i64, i64)> = transaction
        .query_row(
            "SELECT owner_boot, spirit_pid, dispatch_ns FROM egress_attempt_pending \
             WHERE attempt_id = ?1",
            [attempt_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(AuditError::SqliteRead)?;
    let Some((boot, pid, dispatch_ns)) = row else {
        return Ok(false);
    };
    transaction
        .prepare_cached(FRAME_ROW_INSERT_SQL)
        .and_then(|mut statement| {
            statement.execute(rusqlite::params![
                &frame_id[..],
                dispatch_ns,
                pid,
                "",
                "",
                boot,
                None::<&[u8]>,
                FrameKind::CostAttribution as i64,
                COST_INTENT,
                None::<&str>,
                payload,
                FrameOrigin::Kernel as i64,
            ])
        })
        .map_err(write_error)?;
    transaction
        .execute(
            "DELETE FROM egress_attempt_pending WHERE attempt_id = ?1",
            [attempt_id],
        )
        .map_err(write_error)?;
    Ok(true)
}
