//! Story 24.6 — the durable budget ledger: per-subject/window limits with a version, one row per
//! paid ATTEMPT (reserved before dispatch, settled or left charged after), and one pending halt
//! per breach episode. Created by `budget_init`, not by the shared schema.
//!
//! The override commits the raised limit, the episode resolution and the Approval Decision Log
//! row in ONE transaction (the same discipline as the approval hold).

use super::*;
use maos_domain::budget::{BudgetHaltRow, BudgetOverrideReceipt, BudgetRefusal};

const SCHEMA: &str = "\
CREATE TABLE IF NOT EXISTS budget_limit (
    subject      TEXT    NOT NULL,
    window       TEXT    NOT NULL,
    limit_micro  INTEGER NOT NULL,
    version      INTEGER NOT NULL,
    PRIMARY KEY (subject, window)
);
CREATE TABLE IF NOT EXISTS budget_attempt (
    attempt_id   TEXT    NOT NULL PRIMARY KEY,
    subject      TEXT    NOT NULL,
    window       TEXT    NOT NULL,
    pid          INTEGER NOT NULL,
    boot_id      INTEGER NOT NULL,
    reserved_num INTEGER NOT NULL,
    settled_num  INTEGER,
    state        TEXT    NOT NULL CHECK (state IN ('reserved','settled','unknown','not_dispatched'))
);
CREATE INDEX IF NOT EXISTS idx_budget_attempt_window ON budget_attempt(subject, window);
CREATE TABLE IF NOT EXISTS budget_episode (
    halt_id      TEXT    NOT NULL PRIMARY KEY,
    subject      TEXT    NOT NULL,
    window       TEXT    NOT NULL,
    state        TEXT    NOT NULL CHECK (state IN ('pending','resolved','closed')),
    limit_micro  INTEGER NOT NULL,
    spend_num    INTEGER NOT NULL,
    published    INTEGER NOT NULL DEFAULT 0,
    created_ns   INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS budget_window (
    window       TEXT    NOT NULL PRIMARY KEY,
    book         TEXT    NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_budget_episode_pending
    ON budget_episode(subject, window) WHERE state = 'pending';";

fn store_error(error: rusqlite::Error) -> AuditError {
    AuditError::SqliteWriteFatal(error)
}

fn halt_id() -> Result<String, AuditError> {
    use ring::rand::SecureRandom as _;
    let mut bytes = [0u8; 16];
    ring::rand::SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| AuditError::Serialization("no randomness for a budget halt id".into()))?;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!("{}{hex}", maos_domain::budget::BUDGET_HALT_PREFIX))
}

/// The outcome of opening a budget window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowOpen {
    /// The window is the latest accepted one and its price book is the pinned one.
    Open,
    /// A newer window was already accepted: time went backwards, nothing may be admitted or closed.
    Regressed,
    /// The window was opened under a different price book: its recorded spend cannot be re-priced.
    BookMismatch,
}

/// Why a transaction body failed: its own refusal, or the engine.
enum Tx<E> {
    Body(E),
    Begin,
    Commit,
}

fn transact<T, E>(conn: &Connection, body: impl FnOnce() -> Result<T, E>) -> Result<T, Tx<E>> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|_| Tx::Begin)?;
    match body() {
        Ok(value) => match conn.execute_batch("COMMIT") {
            Ok(()) => Ok(value),
            Err(_) => {
                let _ = conn.execute_batch("ROLLBACK");
                Err(Tx::Commit)
            }
        },
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(Tx::Body(error))
        }
    }
}

impl TransparencyLogAdapter {
    /// Create the ledger tables. Fails closed: without them no budgeted attempt is admitted.
    ///
    /// # Errors
    /// [`AuditError`] when the store cannot be written.
    pub fn budget_init(&self) -> Result<(), AuditError> {
        self.inner
            .lock()
            .conn
            .execute_batch(SCHEMA)
            .map_err(store_error)
    }

    /// The limit and version of `(subject, window)`, seeding `initial_micro` at version 1 on first
    /// use. A seeded limit is never re-seeded: an override is what changes it.
    ///
    /// # Errors
    /// [`AuditError`] when the row cannot be written or read.
    pub fn budget_limit(
        &self,
        subject: &str,
        window: &str,
        initial_micro: u64,
    ) -> Result<(u64, u64), AuditError> {
        let inner = self.inner.lock();
        inner
            .conn
            .execute(
                "INSERT OR IGNORE INTO budget_limit (subject, window, limit_micro, version)
                 VALUES (?1, ?2, ?3, 1)",
                rusqlite::params![subject, window, initial_micro as i64],
            )
            .map_err(store_error)?;
        inner
            .conn
            .query_row(
                "SELECT limit_micro, version FROM budget_limit WHERE subject = ?1 AND window = ?2",
                [subject, window],
                |row| Ok((row.get::<_, i64>(0)? as u64, row.get::<_, i64>(1)? as u64)),
            )
            .map_err(AuditError::SqliteRead)
    }

    /// Accept `window` as the current one under price book `book`: the latest accepted window is
    /// persisted (a backward month is refused, never closed over) and the book is pinned when
    /// the window is first opened and compared on every later call.
    ///
    /// # Errors
    /// [`AuditError`] when the ledger cannot be read or written.
    pub fn budget_open_window(&self, window: &str, book: &str) -> Result<WindowOpen, AuditError> {
        let inner = self.inner.lock();
        let latest: Option<String> = inner
            .conn
            .query_row("SELECT MAX(window) FROM budget_window", [], |row| {
                row.get(0)
            })
            .map_err(AuditError::SqliteRead)?;
        if latest.as_deref().is_some_and(|latest| latest > window) {
            return Ok(WindowOpen::Regressed);
        }
        inner
            .conn
            .execute(
                "INSERT OR IGNORE INTO budget_window (window, book) VALUES (?1, ?2)",
                [window, book],
            )
            .map_err(store_error)?;
        let pinned: String = inner
            .conn
            .query_row(
                "SELECT book FROM budget_window WHERE window = ?1",
                [window],
                |row| row.get(0),
            )
            .map_err(AuditError::SqliteRead)?;
        Ok(if pinned == book {
            WindowOpen::Open
        } else {
            WindowOpen::BookMismatch
        })
    }

    /// Record that a reserved attempt was provably NOT forwarded (the dispatch gate refused it
    /// after the reservation): it is released, unlike an unknown outcome.
    ///
    /// # Errors
    /// [`AuditError`] when the update fails: the reservation simply stays charged.
    pub fn budget_not_dispatched(&self, attempt_id: &str) -> Result<(), AuditError> {
        self.inner
            .lock()
            .conn
            .execute(
                "UPDATE budget_attempt SET state = 'not_dispatched', settled_num = 0
                 WHERE attempt_id = ?1 AND state = 'reserved'",
                [attempt_id],
            )
            .map(drop)
            .map_err(store_error)
    }

    /// Durably reserve one attempt BEFORE it is forwarded.
    ///
    /// # Errors
    /// [`AuditError`] when the row cannot be written: the attempt must not be dispatched.
    pub fn budget_reserve(
        &self,
        attempt_id: &str,
        subject: &str,
        window: &str,
        pid: u32,
        boot_id: u64,
        reserved_num: u64,
    ) -> Result<(), AuditError> {
        self.inner
            .lock()
            .conn
            .execute(
                "INSERT INTO budget_attempt
                    (attempt_id, subject, window, pid, boot_id, reserved_num, state)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'reserved')",
                rusqlite::params![
                    attempt_id,
                    subject,
                    window,
                    pid,
                    boot_id as i64,
                    reserved_num as i64
                ],
            )
            .map(drop)
            .map_err(store_error)
    }

    /// Settle an attempt at its priced actual (`Some`), or leave it charged at its reservation
    /// as unknown spend (`None`). Never releases a reservation.
    ///
    /// # Errors
    /// [`AuditError`] when the update fails: the reservation simply stays charged.
    pub fn budget_settle(
        &self,
        attempt_id: &str,
        settled_num: Option<u64>,
    ) -> Result<(), AuditError> {
        let inner = self.inner.lock();
        match settled_num {
            Some(num) => inner.conn.execute(
                "UPDATE budget_attempt SET state = 'settled', settled_num = ?2
                 WHERE attempt_id = ?1 AND state = 'reserved'",
                rusqlite::params![attempt_id, num as i64],
            ),
            None => inner.conn.execute(
                "UPDATE budget_attempt SET state = 'unknown'
                 WHERE attempt_id = ?1 AND state = 'reserved'",
                [attempt_id],
            ),
        }
        .map(drop)
        .map_err(store_error)
    }

    /// Priced spend of `(subject, window)` as a weighted numerator: settled attempts at their
    /// actual, reserved and unknown attempts at their reservation (conservative, never
    /// released on elapsed time).
    ///
    /// # Errors
    /// [`AuditError`] when the ledger cannot be read: spend is then UNKNOWN, never zero.
    pub fn budget_spend(&self, subject: &str, window: &str) -> Result<u128, AuditError> {
        let inner = self.inner.lock();
        let mut statement = inner
            .conn
            .prepare(
                "SELECT state, reserved_num, settled_num FROM budget_attempt
                 WHERE subject = ?1 AND window = ?2",
            )
            .map_err(AuditError::SqliteRead)?;
        let rows = statement
            .query_map([subject, window], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                ))
            })
            .map_err(AuditError::SqliteRead)?;
        let mut total: u128 = 0;
        for row in rows {
            let (state, reserved, settled) = row.map_err(AuditError::SqliteRead)?;
            let part = match (state.as_str(), settled) {
                ("settled" | "not_dispatched", Some(actual)) => actual,
                _ => reserved,
            };
            total = total.saturating_add(u128::try_from(part).unwrap_or(u128::MAX));
        }
        Ok(total)
    }

    /// Open the ONE pending halt of a breach episode, or return the existing pending one.
    ///
    /// # Errors
    /// [`AuditError`] when the row cannot be written.
    pub fn budget_open_episode(
        &self,
        subject: &str,
        window: &str,
        limit_micro: u64,
        spend_num: u64,
        created_ns: u64,
    ) -> Result<String, AuditError> {
        let inner = self.inner.lock();
        if let Some(existing) = inner
            .conn
            .query_row(
                "SELECT halt_id FROM budget_episode
                 WHERE subject = ?1 AND window = ?2 AND state = 'pending'",
                [subject, window],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(AuditError::SqliteRead)?
        {
            return Ok(existing);
        }
        let id = halt_id()?;
        inner
            .conn
            .execute(
                "INSERT INTO budget_episode
                    (halt_id, subject, window, state, limit_micro, spend_num, published, created_ns)
                 VALUES (?1, ?2, ?3, 'pending', ?4, ?5, 0, ?6)",
                rusqlite::params![
                    id,
                    subject,
                    window,
                    limit_micro as i64,
                    spend_num as i64,
                    created_ns as i64
                ],
            )
            .map_err(store_error)?;
        Ok(id)
    }

    /// Whether `(subject, window)` has a pending halt.
    ///
    /// # Errors
    /// [`AuditError`] when unreadable: callers treat that as halted.
    pub fn budget_halted(&self, subject: &str, window: &str) -> Result<bool, AuditError> {
        self.inner
            .lock()
            .conn
            .query_row(
                "SELECT COUNT(*) FROM budget_episode
                 WHERE subject = ?1 AND window = ?2 AND state = 'pending'",
                [subject, window],
                |row| row.get::<_, i64>(0),
            )
            .map(|count| count > 0)
            .map_err(AuditError::SqliteRead)
    }

    /// Record that the desired deny of an episode is now published.
    ///
    /// # Errors
    /// [`AuditError`] when the update fails (the next tick republishes).
    pub fn budget_mark_published(&self, halt_id: &str) -> Result<(), AuditError> {
        self.inner
            .lock()
            .conn
            .execute(
                "UPDATE budget_episode SET published = 1 WHERE halt_id = ?1",
                [halt_id],
            )
            .map(drop)
            .map_err(store_error)
    }

    /// Close pending episodes of windows OLDER than `window` (no carryover; never a newer one).
    ///
    /// # Errors
    /// [`AuditError`] when the update fails.
    pub fn budget_close_other_windows(
        &self,
        subject: &str,
        window: &str,
    ) -> Result<(), AuditError> {
        self.inner
            .lock()
            .conn
            .execute(
                "UPDATE budget_episode SET state = 'closed'
                 WHERE subject = ?1 AND window < ?2 AND state = 'pending'",
                [subject, window],
            )
            .map(drop)
            .map_err(store_error)
    }

    /// Every pending budget halt, oldest first, with its limit's current version.
    ///
    /// # Errors
    /// [`AuditError`] when unreadable (distinct from "none pending").
    pub fn budget_pending(&self) -> Result<Vec<BudgetHaltRow>, AuditError> {
        let inner = self.inner.lock();
        let mut statement = inner
            .conn
            .prepare(
                "SELECT e.halt_id, e.subject, e.window, l.limit_micro, e.spend_num, l.version, e.published
                 FROM budget_episode e JOIN budget_limit l
                   ON l.subject = e.subject AND l.window = e.window
                 WHERE e.state = 'pending' ORDER BY e.created_ns, e.halt_id",
            )
            .map_err(AuditError::SqliteRead)?;
        let rows = statement
            .query_map([], |row| {
                Ok(BudgetHaltRow {
                    halt_id: row.get(0)?,
                    spirit_id: row.get(1)?,
                    window: row.get(2)?,
                    limit_micro_usd: row.get::<_, i64>(3)? as u64,
                    spend_micro_usd: (row.get::<_, i64>(4)? as u64) / 1_000,
                    version: row.get::<_, i64>(5)? as u64,
                    deny_published: row.get::<_, i64>(6)? != 0,
                })
            })
            .map_err(AuditError::SqliteRead)?;
        rows.collect::<Result<_, _>>()
            .map_err(AuditError::SqliteRead)
    }

    /// Commit an authorized override: the raised limit (one version step), the episode's
    /// resolution and the Approval Decision Log row (`actor`, `intent`, subject, old/new limits,
    /// versions) in ONE transaction. Nothing is visible before the commit.
    ///
    /// # Errors
    /// [`BudgetRefusal`]; the limit is unchanged on every one of them.
    pub fn budget_override(
        &self,
        actor: &str,
        spirit_id: &str,
        halt: &str,
        new_limit_micro: u64,
        expected_version: u64,
        intent: &str,
    ) -> Result<BudgetOverrideReceipt, BudgetRefusal> {
        let inner = self.inner.lock();
        // The rationale is operator free text: it is never persisted. The row carries a
        // non-reversible reference (digest prefix and length) that still ties the decision to
        // the text the operator holds, with no pattern-matching redactor between text and disk.
        let intent = {
            let digest = ring::digest::digest(&ring::digest::SHA256, intent.as_bytes());
            let prefix: String = digest.as_ref()[..8]
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            format!("rationale:sha256-{prefix} len={}", intent.len())
        };
        let result = transact(&inner.conn, || {
            let (window, state): (String, String) = inner
                .conn
                .query_row(
                    "SELECT window, state FROM budget_episode WHERE halt_id = ?1 AND subject = ?2",
                    [halt, spirit_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(|_| BudgetRefusal::Storage)?
                .ok_or(BudgetRefusal::NotFound)?;
            if state != "pending" {
                return Err(BudgetRefusal::Resolved);
            }
            let (old_limit, version): (i64, i64) = inner
                .conn
                .query_row(
                    "SELECT limit_micro, version FROM budget_limit WHERE subject = ?1 AND window = ?2",
                    [spirit_id, window.as_str()],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .map_err(|_| BudgetRefusal::Storage)?;
            if version as u64 != expected_version {
                return Err(BudgetRefusal::StaleVersion);
            }
            if new_limit_micro <= old_limit as u64 || new_limit_micro > i64::MAX as u64 / 1_000 {
                return Err(BudgetRefusal::NotARaise);
            }
            let changed = inner
                .conn
                .execute(
                    "UPDATE budget_limit SET limit_micro = ?3, version = version + 1
                     WHERE subject = ?1 AND window = ?2 AND version = ?4",
                    rusqlite::params![spirit_id, window, new_limit_micro as i64, version],
                )
                .map_err(|_| BudgetRefusal::Storage)?;
            let resolved = inner
                .conn
                .execute(
                    "UPDATE budget_episode SET state = 'resolved'
                     WHERE halt_id = ?1 AND state = 'pending'",
                    [halt],
                )
                .map_err(|_| BudgetRefusal::Storage)?;
            if changed != 1 || resolved != 1 {
                return Err(BudgetRefusal::Storage);
            }
            Self::insert_approval_row(
                &inner.conn,
                &ApprovalDecision {
                    actor: actor.to_owned(),
                    target: format!("budget:{spirit_id}"),
                    capability: "budget.override".to_owned(),
                    intent: intent.clone(),
                    decision: true,
                    reasoning: Some(format!(
                        "budget halt {halt}: window {window} limit {old_limit} -> {new_limit_micro} \
                         micro-USD, version {version} -> {}",
                        version + 1
                    )),
                },
            )
            .map_err(|_| BudgetRefusal::Storage)?;
            Ok(BudgetOverrideReceipt {
                halt_id: halt.to_owned(),
                spirit_id: spirit_id.to_owned(),
                old_limit_micro_usd: old_limit as u64,
                new_limit_micro_usd: new_limit_micro,
                version: version as u64 + 1,
            })
        });
        result.map_err(|error| match error {
            Tx::Body(refusal) => refusal,
            Tx::Begin => BudgetRefusal::Storage,
            Tx::Commit => BudgetRefusal::Uncertain,
        })
    }
}
