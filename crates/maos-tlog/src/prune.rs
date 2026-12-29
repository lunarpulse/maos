//! Checkpoint retention (`tree_store.checkpoint_retention`): every checkpoint is kept for 7 days,
//! then one per UTC day (the last of that day). The job belongs to the story that owns the
//! `tlog_checkpoint` lifecycle (`story_rulings_v1_6_0.r8_since_and_pruning`); a request for proof
//! from a pruned size answers `evidence_since_unavailable` with reason `pruned` (see `since`).
//!
//! The newest checkpoint is never pruned: it is the last of its day, and a day older than 7 days
//! keeps its last one. Deleted rows are taken off the byte counter in the same transaction.

use rusqlite::{params, Connection, TransactionBehavior};

use crate::error::CycleError;
use crate::schema::CHECKPOINT_ROW_BYTES;
use crate::store::release_bulk;

/// Nanoseconds in a UTC day.
pub const DAY_NS: i64 = 86_400_000_000_000;
/// Every checkpoint younger than this is kept.
pub const KEEP_ALL_NS: i64 = 7 * DAY_NS;

/// Prune the checkpoints signed before `now_ns - 7 days` down to one per UTC day. Returns how many
/// rows were deleted.
pub fn prune_checkpoints(conn: &mut Connection, now_ns: i64) -> Result<u64, CycleError> {
    let cutoff = now_ns.saturating_sub(KEEP_ALL_NS);
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Story 37.3: a size a witness holds, or is being sent, stays provable. An activated Host of an earlier
    // version has no witness table until it starts a worker.
    let has_witnesses: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'tlog_witness')",
        [],
        |row| row.get(0),
    )?;
    let pin = if has_witnesses {
        "AND size NOT IN (SELECT cosigned_size FROM tlog_witness WHERE cosigned_size IS NOT NULL
                              UNION SELECT sent_size FROM tlog_witness WHERE sent_size IS NOT NULL)"
    } else {
        ""
    };
    // One scan: the rows to go (older than the cutoff and not the last of their UTC day) are
    // deleted and counted as they are returned.
    let (rows, note_bytes) = {
        let mut delete = tx.prepare(&format!(
            "DELETE FROM tlog_checkpoint
             WHERE signed_at_ns < ?1 AND size NOT IN
                 (SELECT max(size) FROM tlog_checkpoint WHERE signed_at_ns < ?1
                  GROUP BY signed_at_ns / ?2)
             {pin}
             RETURNING length(CAST(note AS BLOB))"
        ))?;
        let mut gone = delete.query(params![cutoff, DAY_NS])?;
        let (mut rows, mut note_bytes) = (0i64, 0i64);
        while let Some(row) = gone.next()? {
            rows += 1;
            note_bytes += row.get::<_, Option<i64>>(0)?.unwrap_or(0);
        }
        (rows, note_bytes)
    };
    if rows == 0 {
        return Ok(0);
    }
    release_bulk(&tx, rows, rows * CHECKPOINT_ROW_BYTES + note_bytes)?;
    tx.commit()?;
    Ok(u64::try_from(rows).unwrap_or(0))
}
