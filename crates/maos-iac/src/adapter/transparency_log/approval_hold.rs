//! Story 24.3 — durable generations of the interactive approval hold.
//!
//! One row per pending generation of one exact request (the digest of
//! [`maos_domain::approval_hold::ApprovalRequest::binding`]). A row moves
//! `pending → approved | denied` by exactly one conditional update that shares its SQLite
//! transaction with the Approval Decision Log row (D-24-3-04 A), and `approved → consumed` by one
//! conditional update before any token exists. Authority is the boot-bound monotonic deadline:
//! a row of another boot is void, equality with the deadline is expired, and nothing here is ever
//! restored, extended or revived.

use super::*;
use maos_domain::approval_hold::{
    ApprovalVerdict, DecisionReceipt, HoldClock, HoldRefusal, PendingApproval, HOLD_WINDOW_SECS,
};
use std::sync::Arc;

const SCHEMA: &str = "\
CREATE TABLE IF NOT EXISTS approval_hold (
    approval_id      TEXT    NOT NULL PRIMARY KEY,
    binding          TEXT    NOT NULL,
    target           TEXT    NOT NULL,
    capability       TEXT    NOT NULL,
    approval_class   TEXT    NOT NULL,
    state            TEXT    NOT NULL CHECK (state IN ('pending','approved','denied','consumed','expired')),
    boot_id          INTEGER NOT NULL,
    created_ns       INTEGER NOT NULL,
    expires_wall_ns  INTEGER NOT NULL,
    deadline_mono_ns INTEGER NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_approval_hold_live
    ON approval_hold(binding) WHERE state IN ('pending','approved','denied');";

/// The hold's time authority for one boot.
#[derive(Clone)]
pub struct HoldAuthority {
    pub clock: Arc<dyn HoldClock>,
    /// Identifies this boot; a generation recorded under another boot has no authority.
    pub boot_id: u64,
}

/// What [`TransparencyLogAdapter::hold_observe`] found or recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HoldObservation {
    /// A human approved this exact request and the approval is live and unspent.
    Approved,
    /// A live generation exists and is pending or denied; nothing is granted.
    Held,
}

fn store_error(error: rusqlite::Error) -> AuditError {
    AuditError::SqliteWriteFatal(error)
}

fn opaque_id() -> Result<String, AuditError> {
    use ring::rand::SecureRandom as _;
    let mut bytes = [0u8; 16];
    ring::rand::SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| AuditError::Serialization("no randomness for an approval id".into()))?;
    Ok(format!("ap-{}", hex_lower(&bytes)))
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `BEGIN IMMEDIATE … COMMIT`, rolled back on any error. A `COMMIT` that errors is reported to
/// the caller as `Err(Commit)` so it is never mistaken for a rollback.
enum TxError<E> {
    Body(E),
    Begin(rusqlite::Error),
    Commit,
}

fn in_transaction<T, E>(
    conn: &Connection,
    body: impl FnOnce() -> Result<T, E>,
) -> Result<T, TxError<E>> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(TxError::Begin)?;
    match body() {
        Ok(value) => match conn.execute_batch("COMMIT") {
            Ok(()) => Ok(value),
            Err(_) => {
                let _ = conn.execute_batch("ROLLBACK");
                Err(TxError::Commit)
            }
        },
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(TxError::Body(error))
        }
    }
}

impl TransparencyLogAdapter {
    /// Create the hold table and void every live generation another boot left behind. Fails
    /// closed: without it no hold exists and `RequireApproval` stays a denial.
    ///
    /// # Errors
    /// [`AuditError`] when the store cannot be written.
    pub fn hold_init(&self, authority: &HoldAuthority) -> Result<(), AuditError> {
        let inner = self.inner.lock();
        inner.conn.execute_batch(SCHEMA).map_err(store_error)?;
        // Display text of a pending request (E38). A store made before it gains the column here.
        let described = inner
            .conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('approval_hold') WHERE name = 'display'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .map_err(store_error)?;
        if described == 0 {
            inner
                .conn
                .execute("ALTER TABLE approval_hold ADD COLUMN display TEXT", [])
                .map_err(store_error)?;
        }
        inner
            .conn
            .execute(
                "UPDATE approval_hold SET state = 'expired'
                 WHERE state IN ('pending','approved','denied') AND boot_id != ?1",
                [authority.boot_id as i64],
            )
            .map_err(store_error)?;
        Ok(())
    }

    /// The first-observation step: report the live generation of `binding` (approved or held),
    /// or record a fresh pending one with the fixed deadline. Repetition never extends a
    /// deadline; an expired generation is retired and a NEW one opened, never revived.
    ///
    /// # Errors
    /// [`AuditError`] when the transaction fails (nothing is recorded).
    pub fn hold_observe(
        &self,
        authority: &HoldAuthority,
        binding: &str,
        target: &str,
        capability: &str,
        approval_class: &str,
    ) -> Result<HoldObservation, AuditError> {
        let inner = self.inner.lock();
        let boot = authority.boot_id as i64;
        let result = in_transaction(&inner.conn, || {
            // Sampled only once this transaction holds the write lock.
            let now = authority.clock.mono_ns();
            let live: Option<(String, String, i64, i64)> = inner
                .conn
                .query_row(
                    "SELECT approval_id, state, boot_id, deadline_mono_ns FROM approval_hold
                     WHERE binding = ?1 AND state IN ('pending','approved','denied')",
                    [binding],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .optional()
                .map_err(store_error)?;
            if let Some((id, state, row_boot, deadline)) = live {
                if row_boot == boot && (now as i128) < i128::from(deadline) {
                    return Ok(if state == "approved" {
                        HoldObservation::Approved
                    } else {
                        HoldObservation::Held
                    });
                }
                inner
                    .conn
                    .execute(
                        "UPDATE approval_hold SET state = 'expired' WHERE approval_id = ?1",
                        [&id],
                    )
                    .map_err(store_error)?;
            }
            let window = HOLD_WINDOW_SECS * 1_000_000_000;
            inner
                .conn
                .execute(
                    "INSERT INTO approval_hold
                        (approval_id, binding, target, capability, approval_class, state,
                         boot_id, created_ns, expires_wall_ns, deadline_mono_ns)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'pending', ?6, ?7, ?8, ?9)",
                    rusqlite::params![
                        opaque_id()?,
                        binding,
                        target,
                        capability,
                        approval_class,
                        boot,
                        authority.clock.wall_ns() as i64,
                        (authority.clock.wall_ns() + window) as i64,
                        (now + window) as i64,
                    ],
                )
                .map_err(store_error)?;
            Ok(HoldObservation::Held)
        });
        result.map_err(|error| match error {
            TxError::Body(error) => error,
            TxError::Begin(error) => store_error(error),
            TxError::Commit => AuditError::Serialization("approval hold commit failed".into()),
        })
    }

    /// Spend the approved generation of `binding`, once. `Ok(true)` only when THIS statement
    /// moved an approved, same-boot, strictly-unexpired row to `consumed`; the caller mints only
    /// then. Equality with the deadline is expired.
    ///
    /// # Errors
    /// [`AuditError`] when the update fails: nothing was spent that this caller may use.
    pub fn hold_consume(
        &self,
        authority: &HoldAuthority,
        binding: &str,
    ) -> Result<bool, AuditError> {
        let inner = self.inner.lock();
        // Write authority first, the clock second: a wait for the lock must not let a stale
        // reading authorize a spend after the deadline.
        let spent = in_transaction(&inner.conn, || {
            let now = authority.clock.mono_ns();
            inner
                .conn
                .execute(
                    "UPDATE approval_hold SET state = 'consumed'
                     WHERE binding = ?1 AND state = 'approved' AND boot_id = ?2
                       AND deadline_mono_ns > ?3",
                    rusqlite::params![binding, authority.boot_id as i64, now as i64],
                )
                .map_err(store_error)
        })
        .map_err(|error| match error {
            TxError::Body(error) => error,
            TxError::Begin(error) => store_error(error),
            TxError::Commit => AuditError::Serialization("approval hold commit failed".into()),
        })?;
        Ok(spent == 1)
    }

    /// Resolve one live pending generation. The conditional state change and the Approval
    /// Decision Log row (`actor`, `intent`, the verdict) commit in ONE transaction: a failed row
    /// leaves the generation pending and grants nothing; an unknown commit outcome is
    /// [`HoldRefusal::Uncertain`], never a guess.
    ///
    /// # Errors
    /// [`HoldRefusal`]: unknown id, expired, already resolved, storage failure, uncertain.
    pub fn hold_decide(
        &self,
        authority: &HoldAuthority,
        id: &str,
        verdict: ApprovalVerdict,
        actor: &str,
        intent: &str,
    ) -> Result<DecisionReceipt, HoldRefusal> {
        let inner = self.inner.lock();
        // A credential-bearing rationale is stored redacted, never verbatim.
        let intent = String::from_utf8_lossy(&super::super::redaction::redact_free_text(
            intent.as_bytes(),
        ))
        .into_owned();
        let result = in_transaction(&inner.conn, || {
            // Sampled only once this transaction holds the write lock.
            let now = authority.clock.mono_ns();
            let (target, capability, class, state, row_boot, deadline): (
                String,
                String,
                String,
                String,
                i64,
                i64,
            ) = inner
                .conn
                .query_row(
                    "SELECT target, capability, approval_class, state, boot_id, deadline_mono_ns
                     FROM approval_hold WHERE approval_id = ?1",
                    [id],
                    |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                            row.get(5)?,
                        ))
                    },
                )
                .optional()
                .map_err(|_| HoldRefusal::Storage)?
                .ok_or(HoldRefusal::NotFound)?;
            match state.as_str() {
                "pending" => {}
                "expired" => return Err(HoldRefusal::Expired),
                "approved" => return Err(HoldRefusal::Resolved("approved")),
                "denied" => return Err(HoldRefusal::Resolved("denied")),
                _ => return Err(HoldRefusal::Resolved("consumed")),
            }
            if row_boot != authority.boot_id as i64 || (now as i128) >= i128::from(deadline) {
                return Err(HoldRefusal::Expired);
            }
            let next = match verdict {
                ApprovalVerdict::Approve => "approved",
                ApprovalVerdict::Deny => "denied",
            };
            let changed = inner
                .conn
                .execute(
                    "UPDATE approval_hold SET state = ?2
                     WHERE approval_id = ?1 AND state = 'pending'",
                    rusqlite::params![id, next],
                )
                .map_err(|_| HoldRefusal::Storage)?;
            if changed != 1 {
                return Err(HoldRefusal::Storage);
            }
            Self::insert_approval_row(
                &inner.conn,
                &ApprovalDecision {
                    actor: actor.to_owned(),
                    target: target.clone(),
                    capability: capability.clone(),
                    intent: intent.clone(),
                    decision: verdict == ApprovalVerdict::Approve,
                    reasoning: Some(format!("approval {id}: {} ({class})", verdict.as_str())),
                },
            )
            .map_err(|_| HoldRefusal::Storage)?;
            Ok(DecisionReceipt {
                id: id.to_owned(),
                verdict,
                target,
                capability,
            })
        });
        result.map_err(|error| match error {
            TxError::Body(refusal) => refusal,
            TxError::Begin(_) => HoldRefusal::Storage,
            TxError::Commit => HoldRefusal::Uncertain,
        })
    }

    /// Say what the pending request of `binding` is about, for whoever decides it. The text is shown with the
    /// pending approval and nowhere else: no decision row and no log row holds it.
    ///
    /// # Errors
    /// [`AuditError`] when the update fails.
    pub fn hold_describe(&self, binding: &str, display: &str) -> Result<(), AuditError> {
        let inner = self.inner.lock();
        inner
            .conn
            .execute(
                "UPDATE approval_hold SET display = ?2 WHERE binding = ?1 AND state = 'pending'",
                rusqlite::params![binding, display],
            )
            .map(drop)
            .map_err(store_error)
    }

    /// Every live, same-boot, unexpired pending generation, oldest first.
    ///
    /// # Errors
    /// [`AuditError`] when the table cannot be read (distinct from "none pending").
    pub fn hold_pending(
        &self,
        authority: &HoldAuthority,
    ) -> Result<Vec<PendingApproval>, AuditError> {
        let inner = self.inner.lock();
        let mut statement = inner
            .conn
            .prepare(
                "SELECT approval_id, target, capability, approval_class, expires_wall_ns, display
                 FROM approval_hold
                 WHERE state = 'pending' AND boot_id = ?1 AND deadline_mono_ns > ?2
                 ORDER BY created_ns, approval_id",
            )
            .map_err(AuditError::SqliteRead)?;
        let rows = statement
            .query_map(
                rusqlite::params![authority.boot_id as i64, authority.clock.mono_ns() as i64],
                |row| {
                    Ok(PendingApproval {
                        id: row.get(0)?,
                        target: row.get(1)?,
                        capability: row.get(2)?,
                        approval_class: row.get(3)?,
                        expires_at_secs: (row.get::<_, i64>(4)?.max(0) as u64) / 1_000_000_000,
                        display: row.get(5)?,
                    })
                },
            )
            .map_err(AuditError::SqliteRead)?;
        rows.collect::<Result<_, _>>()
            .map_err(AuditError::SqliteRead)
    }
}
