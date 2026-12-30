//! Story 43.10 — forgetting a task's content, and the sweeps that expire what a task left.
//!
//! Erasure is a protocol of separately committed steps, each idempotent, so a kill between any two is finished by
//! running it again:
//!
//! 1. [`TaskStore::begin_erasure`], the intent: `erasing = 1`; a task that had not ended ends `failed` `erased` with
//!    its replay deadline, so no later terminal update can store a result;
//! 2. [`TaskStore::erase_content`]: the sealed request and result and the task's data key, deleted securely;
//! 3. [`TaskStore::erase_mapping`]: the idempotency rows go and their tombstones arrive in one transaction;
//! 4. [`TaskStore::complete_erasure`]: the write-ahead log is truncated, the deletions are read back, and only then
//!    is the erasure recorded complete.

use rusqlite::{params, OptionalExtension as _, Transaction};

use crate::error::{db, StoreError};
use crate::store::TaskStore;

const TERMINAL: &str = "('completed','failed','halted','orphaned')";

/// What the intent took.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ErasureIntent {
    /// Every task of the actor whose erasure is not yet complete, oldest commit first.
    pub tasks: Vec<String>,
    /// Those the intent itself ended: they had not finished.
    pub ended_live: Vec<String>,
}

/// What a sweep removed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Swept {
    pub mappings: usize,
    pub tombstones: usize,
    pub tasks: usize,
    pub ledger_rows: usize,
}

impl TaskStore {
    /// Record the replay window this opener publishes. Called by an opener that can accept tasks.
    pub(crate) fn record_replay_window(&self) -> Result<(), StoreError> {
        let window = self.config.replay_window_ns;
        self.write(|tx| {
            tx.execute(
                "INSERT INTO published_window (singleton, replay_window_ns) VALUES (1, ?1)
                 ON CONFLICT (singleton) DO UPDATE SET replay_window_ns = excluded.replay_window_ns",
                [window],
            )
            .map_err(db)?;
            Ok(())
        })
    }

    /// The intent for every task `actor` submitted, in one transaction. A task already being erased is listed again,
    /// so the caller finishes it; one whose erasure completed is not.
    ///
    /// # Errors
    /// [`StoreError::Fenced`] or [`StoreError::Unavailable`].
    pub fn begin_erasure(&self, actor: &str) -> Result<ErasureIntent, StoreError> {
        let now = self.clock.now_ns();
        self.write(|tx| {
            // The window the Host publishes, as it recorded it: an erasure run without the Host file keeps it.
            let window: Option<i64> = tx
                .query_row(
                    "SELECT replay_window_ns FROM published_window WHERE singleton = 1",
                    [],
                    |row| row.get(0),
                )
                .optional()
                .map_err(db)?;
            // A store that was never opened by a Host since schema 3 shows its window on the tasks that ended.
            let window = match window {
                Some(window) => Some(window),
                None => tx
                    .query_row(
                        "SELECT MAX(replay_until_ns - ended_ns) FROM task WHERE ended_ns IS NOT NULL",
                        [],
                        |row| row.get::<_, Option<i64>>(0),
                    )
                    .map_err(db)?,
            };
            let until = now.saturating_add(window.unwrap_or(self.config.replay_window_ns));
            let mut intent = ErasureIntent::default();
            let mut statement = tx
                .prepare(&format!(
                    "SELECT t.task_id, t.state IN {TERMINAL} FROM task t
                     LEFT JOIN ledger l ON l.task_id = t.task_id
                     WHERE t.actor = ?1 AND COALESCE(l.erased, 0) = 0
                     ORDER BY t.commit_seq"
                ))
                .map_err(db)?;
            let found = statement
                .query_map([actor], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
                })
                .map_err(db)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(db)?;
            for (task_id, terminal) in found {
                if terminal {
                    tx.execute(
                        "UPDATE task SET erasing = 1, replay_until_ns = COALESCE(replay_until_ns, ?2)
                         WHERE task_id = ?1",
                        params![task_id, until],
                    )
                    .map_err(db)?;
                    // A new commit, so a copy taken before the erasure is recognisably older.
                    crate::intake::advance(tx, &task_id)?;
                } else {
                    end_erased(tx, &task_id, now, until)?;
                    intent.ended_live.push(task_id.clone());
                }
                for annotation in ["task_halt_resolution", "task_outside_word"] {
                    tx.execute(
                        &format!("DELETE FROM {annotation} WHERE task_id = ?1"),
                        [&task_id],
                    )
                    .map_err(db)?;
                }
                intent.tasks.push(task_id);
            }
            Ok(intent)
        })
    }

    /// Ledger rows retention has folded into the summary: with the rows still held, every task ever committed.
    ///
    /// # Errors
    /// The store cannot be read.
    pub fn pruned_ledger_rows(&self) -> Result<u64, StoreError> {
        self.fence.check()?;
        let conn = self.lock();
        let pruned: i64 = conn
            .query_row(
                "SELECT pruned FROM ledger_summary WHERE singleton = 1",
                [],
                |row| row.get(0),
            )
            .map_err(db)?;
        Ok(u64::try_from(pruned).unwrap_or_default())
    }

    /// Tasks whose intent is committed and whose erasure is not recorded complete.
    ///
    /// # Errors
    /// The store cannot be read.
    pub fn pending_erasures(&self) -> Result<Vec<String>, StoreError> {
        self.fence.check()?;
        let conn = self.lock();
        let mut statement = conn
            .prepare(
                "SELECT t.task_id FROM task t LEFT JOIN ledger l ON l.task_id = t.task_id
                 WHERE t.erasing = 1 AND COALESCE(l.erased, 0) = 0 ORDER BY t.commit_seq",
            )
            .map_err(db)?;
        let rows = statement
            .query_map([], |row| row.get(0))
            .map_err(db)?
            .collect::<Result<Vec<String>, _>>()
            .map_err(db)?;
        Ok(rows)
    }

    /// Delete the sealed request, the sealed result and the data key of an erasing task.
    ///
    /// # Errors
    /// [`StoreError::Fenced`] or [`StoreError::Unavailable`].
    pub fn erase_content(&self, task_id: &str) -> Result<(), StoreError> {
        self.write(|tx| {
            tx.execute(
                "DELETE FROM task_key WHERE task_id IN (SELECT task_id FROM task WHERE task_id = ?1 AND erasing = 1)",
                [task_id],
            )
            .map_err(db)?;
            tx.execute(
                "UPDATE task SET sealed_request = NULL, sealed_result = NULL WHERE task_id = ?1 AND erasing = 1",
                [task_id],
            )
            .map_err(db)?;
            Ok(())
        })
    }

    /// Replace the idempotency rows of an erasing task by tombstones that expire at its deadline, in one transaction.
    /// The digests are read from those rows: the task row holds only a fingerprint.
    ///
    /// # Errors
    /// [`StoreError::Fenced`] or [`StoreError::Unavailable`].
    pub fn erase_mapping(&self, task_id: &str) -> Result<(), StoreError> {
        self.write(|tx| {
            // Both digests a lookup matches: a row imported from an older binary is found by its legacy one.
            for digest in ["i.key_digest", "i.legacy_digest"] {
                tx.execute(
                    &format!(
                        "INSERT INTO tombstone (scope, key_digest, expires_ns)
                         SELECT i.scope, {digest}, t.replay_until_ns FROM idem i JOIN task t ON t.task_id = i.task_id
                         WHERE i.task_id = ?1 AND t.erasing = 1 AND {digest} IS NOT NULL
                         ON CONFLICT (scope, key_digest)
                         DO UPDATE SET expires_ns = MAX(expires_ns, excluded.expires_ns)"
                    ),
                    [task_id],
                )
                .map_err(db)?;
            }
            tx.execute(
                "DELETE FROM idem WHERE task_id IN (SELECT task_id FROM task WHERE task_id = ?1 AND erasing = 1)",
                [task_id],
            )
            .map_err(db)?;
            Ok(())
        })
    }

    /// Truncate the write-ahead log, so no deleted page survives in it.
    ///
    /// # Errors
    /// [`StoreError::Unavailable`] when another reader keeps the log from being truncated.
    pub fn truncate_wal(&self) -> Result<(), StoreError> {
        self.fence.check()?;
        let conn = self.lock();
        let busy: i64 = conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
            .map_err(db)?;
        if busy != 0 {
            return Err(StoreError::Unavailable(
                "the write-ahead log could not be truncated: the erasure is not complete"
                    .to_owned(),
            ));
        }
        Ok(())
    }

    /// Record the erasure of `task_id` complete, after [`Self::truncate_wal`] succeeded, only if its content, key and
    /// index rows are read back as gone. `false` when they are not.
    ///
    /// # Errors
    /// [`StoreError::Fenced`] or [`StoreError::Unavailable`].
    pub fn complete_erasure(&self, task_id: &str) -> Result<bool, StoreError> {
        self.write(|tx| {
            let gone: Option<bool> = tx
                .query_row(
                    "SELECT sealed_request IS NULL AND sealed_result IS NULL
                            AND NOT EXISTS (SELECT 1 FROM task_key WHERE task_id = ?1)
                            AND NOT EXISTS (SELECT 1 FROM idem WHERE task_id = ?1)
                     FROM task WHERE task_id = ?1 AND erasing = 1",
                    [task_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(db)?;
            if gone != Some(true) {
                return Ok(false);
            }
            tx.execute("UPDATE ledger SET erased = 1 WHERE task_id = ?1", [task_id])
                .map_err(db)?;
            Ok(true)
        })
    }

    /// Expire what is past its time: mappings and tombstones at the replay deadline; a task row at result retention,
    /// once its claims are retired; its ledger row with it, folded into the summary. The newest ledger row is kept,
    /// so the commit sequence never goes backwards.
    ///
    /// # Errors
    /// [`StoreError::Fenced`] or [`StoreError::Unavailable`].
    pub fn sweep_expired(&self) -> Result<Swept, StoreError> {
        let now = self.clock.now_ns();
        let ended_before = now.saturating_sub(self.config.result_retention_ns);
        self.write(|tx| {
            let tombstones = tx
                .execute("DELETE FROM tombstone WHERE expires_ns <= ?1", [now])
                .map_err(db)?;
            let mappings = tx
                .execute(
                    &format!(
                        "DELETE FROM idem WHERE task_id IN (SELECT task_id FROM task
                         WHERE state IN {TERMINAL} AND replay_until_ns <= ?1)"
                    ),
                    [now],
                )
                .map_err(db)?;
            let mut statement = tx
                .prepare(&format!(
                    "SELECT task_id FROM task t
                     WHERE state IN {TERMINAL} AND claims_retired = 1 AND ended_ns <= ?1
                       AND replay_until_ns <= ?2
                       AND (erasing = 0 OR EXISTS (SELECT 1 FROM ledger l
                                                   WHERE l.task_id = t.task_id AND l.erased = 1))
                       AND NOT EXISTS (SELECT 1 FROM idem WHERE idem.task_id = t.task_id)
                       AND NOT EXISTS (SELECT 1 FROM task_halt_resolution r
                                       WHERE r.task_id = t.task_id AND r.logged = 0)
                     ORDER BY commit_seq"
                ))
                .map_err(db)?;
            let due = statement
                .query_map(params![ended_before, now], |row| row.get::<_, String>(0))
                .map_err(db)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(db)?;
            let mut ledger_rows = 0;
            for task_id in &due {
                for table in [
                    "task_halt_resolution",
                    "task_outside_word",
                    "attempt",
                    "task_key",
                    "task",
                ] {
                    tx.execute(
                        &format!("DELETE FROM {table} WHERE task_id = ?1"),
                        [task_id],
                    )
                    .map_err(db)?;
                }
                ledger_rows += fold_ledger_row(tx, task_id)?;
            }
            Ok(Swept {
                mappings,
                tombstones,
                tasks: due.len(),
                ledger_rows,
            })
        })
    }
}

/// End a task that had not finished because it is erased: its attempt ends, its state is `failed` `erased`, and its
/// deadline starts now.
fn end_erased(tx: &Transaction<'_>, task_id: &str, now: i64, until: i64) -> Result<(), StoreError> {
    let seq = crate::intake::next_seq(tx)?;
    tx.execute(
        "UPDATE attempt SET ended = 'erased' WHERE task_id = ?1 AND ended IS NULL",
        [task_id],
    )
    .map_err(db)?;
    tx.execute(
        "UPDATE task SET erasing = 1, state = 'failed', reason = 'erased', ended_ns = ?2, replay_until_ns = ?3,
                         commit_seq = ?4
         WHERE task_id = ?1",
        params![task_id, now, until, seq],
    )
    .map_err(db)?;
    tx.execute(
        "UPDATE ledger SET terminal_code = 'erased', commit_seq = ?2 WHERE task_id = ?1",
        params![task_id, seq],
    )
    .map_err(db)?;
    Ok(())
}

/// Fold one ledger row into the count-and-digest summary and delete it, unless it holds the newest commit sequence.
fn fold_ledger_row(tx: &Transaction<'_>, task_id: &str) -> Result<usize, StoreError> {
    let row: Option<(i64, Option<String>, bool)> = tx
        .query_row(
            "SELECT commit_seq, terminal_code, erased FROM ledger
             WHERE task_id = ?1 AND commit_seq < (SELECT MAX(commit_seq) FROM ledger)",
            [task_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(db)?;
    let Some((seq, code, erased)) = row else {
        return Ok(0);
    };
    let held: Vec<u8> = tx
        .query_row(
            "SELECT digest FROM ledger_summary WHERE singleton = 1",
            [],
            |row| row.get(0),
        )
        .map_err(db)?;
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    hash.update(&held);
    for part in [
        task_id.as_bytes(),
        &seq.to_le_bytes(),
        code.as_deref().unwrap_or_default().as_bytes(),
        &[u8::from(erased)],
    ] {
        hash.update(&(part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    tx.execute(
        "UPDATE ledger_summary SET pruned = pruned + 1, digest = ?1 WHERE singleton = 1",
        [hash.finish().as_ref()],
    )
    .map_err(db)?;
    tx.execute("DELETE FROM ledger WHERE task_id = ?1", [task_id])
        .map_err(db)
}
