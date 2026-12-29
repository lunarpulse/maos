//! What the stories after 36.2-A need from the tree store besides the cycle: the byte counter for
//! every evidence row, the epoch and generation counters, a rewind, a store-backed proof source
//! and the mapping between leaf positions and insertion ids. Each takes a connection the caller
//! already holds a write transaction on (or a read connection, for the readers); none hashes
//! while a lock is held.

use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

use crate::error::CycleError;
use crate::proof::{mth, split, NodeSource};
use crate::schema::{GAP_ROW_BYTES, NODE_ROW_BYTES, ROW_OVERHEAD_BYTES};
use crate::tree::{hash_node, Frontier, Hash};

/// Column bytes of a `tlog_shred` row: id, commitment, time.
pub const SHRED_ROW_BYTES: i64 = 8 + 32 + 8;
/// Column bytes of a `tlog_unreceipted` row.
pub const UNRECEIPTED_ROW_BYTES: i64 = 8 + 8;

/// What an evidence row costs the counter: its column bytes (8 for an integer, the length of a
/// text or blob) plus [`ROW_OVERHEAD_BYTES`].
pub const fn row_cost(column_bytes: i64) -> i64 {
    column_bytes + ROW_OVERHEAD_BYTES
}

fn adjust(conn: &Connection, delta: i64) -> Result<(), CycleError> {
    let changed = conn.execute(
        "UPDATE tlog_state SET store_bytes = max(0, coalesce(store_bytes, 0) + ?1) WHERE id = 1",
        [delta],
    )?;
    if changed == 1 {
        Ok(())
    } else {
        // A charge with no counter row would silently put the evidence back into the trigger.
        Err(CycleError::StateAbsent)
    }
}

/// Add one evidence row to `tlog_state.store_bytes`. Call it in the transaction that inserts the
/// row, for every evidence table: shred, receipt, op, expired, unreceipted, checkpoint, salt.
pub fn charge_row(conn: &Connection, column_bytes: i64) -> Result<(), CycleError> {
    adjust(conn, row_cost(column_bytes))
}

/// Take one evidence row off the counter (it stops at zero). Call it in the transaction that
/// deletes the row; a scrub that deletes a salt releases `SALT_ROW_BYTES`.
pub fn release_row(conn: &Connection, column_bytes: i64) -> Result<(), CycleError> {
    adjust(conn, -row_cost(column_bytes))
}

/// Take `rows` evidence rows of `column_bytes` column bytes in all off the counter (it stops at
/// zero): the bulk form of [`release_row`], for a job that deletes many rows in one statement
/// (the checkpoint pruning).
pub fn release_bulk(conn: &Connection, rows: i64, column_bytes: i64) -> Result<(), CycleError> {
    adjust(
        conn,
        -(column_bytes + rows.saturating_mul(ROW_OVERHEAD_BYTES)),
    )
}

/// Text bytes added to (or, negative, taken from) a row already charged: no row overhead.
pub fn charge_text(conn: &Connection, delta: i64) -> Result<(), CycleError> {
    adjust(conn, delta)
}

fn bump(conn: &Connection, column: &str) -> Result<(), CycleError> {
    let changed = conn.execute(
        &format!("UPDATE tlog_state SET {column} = {column} + 1 WHERE id = 1"),
        [],
    )?;
    if changed == 1 {
        Ok(())
    } else {
        Err(CycleError::StateAbsent)
    }
}

/// Every scrub rewrite of a row (live), and the start and end of a sealed replacement, in the
/// same transaction as the rewrite, whether or not a salt exists. It discards the window in flight.
pub fn bump_mutation_epoch(conn: &Connection) -> Result<(), CycleError> {
    bump(conn, "mutation_epoch")
}

/// Every change to the registry (rotation, reseal, expiry), in the same transaction.
pub fn bump_registry_generation(conn: &Connection) -> Result<(), CycleError> {
    bump(conn, "registry_generation")
}

/// Rewind the tree to `size` leaves for a resume: set `leafed_through_id`, `leaf_count` and the
/// frontier, and delete the `tlog_node` and `tlog_gap` rows above it (releasing their bytes), so
/// the cycle can leaf the same positions again. Salts and shred rows stay: the leaves are
/// recomputed from them, never from fresh salts. The caller recomputes `frontier` and
/// `leafed_through_id` at `size` and, for a resume below a signed head, lowers `signed_*` and
/// moves the checkpoint rows above `size` in the same transaction (the cycle refuses to sign
/// while `leaf_count` is below `signed_size`).
pub fn rewind(
    conn: &mut Connection,
    size: u64,
    frontier: &Frontier,
    leafed_through_id: i64,
) -> Result<(), CycleError> {
    if frontier.size() != size {
        return Err(CycleError::Corrupt(format!(
            "a frontier of size {} cannot stand for a rewind to {size}",
            frontier.size()
        )));
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    rewind_on(&tx, size, frontier, leafed_through_id)?;
    tx.commit()?;
    Ok(())
}

/// [`rewind`] inside a transaction the caller holds, so a resume lowers the signed head, moves the
/// checkpoint rows and stores its receipt in the same commit as the rewind.
pub fn rewind_on(
    tx: &Connection,
    size: u64,
    frontier: &Frontier,
    leafed_through_id: i64,
) -> Result<(), CycleError> {
    if frontier.size() != size {
        return Err(CycleError::Corrupt(format!(
            "a frontier of size {} cannot stand for a rewind to {size}",
            frontier.size()
        )));
    }
    let size_i = i64::try_from(size).map_err(|e| CycleError::Corrupt(e.to_string()))?;
    // Node k covers leaves 1024 k to 1024 k + 1023 and exists once the tree holds them all.
    let nodes = tx.execute(
        "DELETE FROM tlog_node WHERE node_index >= ?1",
        [size_i >> crate::tree::NODE_HEIGHT],
    )?;
    let gaps = tx.execute("DELETE FROM tlog_gap WHERE leaf_index >= ?1", [size_i])?;
    let released = nodes as i64 * row_cost(NODE_ROW_BYTES) + gaps as i64 * row_cost(GAP_ROW_BYTES);
    let changed = tx.execute(
        "UPDATE tlog_state SET leafed_through_id = ?1, leaf_count = ?2, frontier = ?3,
             store_bytes = max(0, coalesce(store_bytes, 0) - ?4) WHERE id = 1",
        params![
            leafed_through_id,
            size_i,
            &frontier.to_bytes()[..],
            released
        ],
    )?;
    if changed != 1 {
        return Err(CycleError::StateAbsent);
    }
    Ok(())
}

/// What a leaf position holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeafKind {
    Row {
        insertion_id: i64,
    },
    /// The ids `after_id + 1 ..= last_id`; `reason` is 1 (expired) or 2 (unexplained).
    Gap {
        after_id: i64,
        last_id: i64,
        reason: i64,
    },
}

/// The ids a gap leaf hides beyond the one leaf it takes.
fn hidden_ids_where(conn: &Connection, condition: &str, bound: i64) -> Result<i64, CycleError> {
    Ok(conn.query_row(
        &format!("SELECT coalesce(sum(last_id - after_id - 1), 0) FROM tlog_gap WHERE {condition}"),
        [bound],
        |row| row.get(0),
    )?)
}

/// The row or gap at leaf position `leaf_index` (ids start at 1: the first leaf covers id 1).
pub fn leaf_kind(conn: &Connection, leaf_index: u64) -> Result<LeafKind, CycleError> {
    let index = i64::try_from(leaf_index).map_err(|e| CycleError::Corrupt(e.to_string()))?;
    let gap: Option<(i64, i64, i64)> = conn
        .query_row(
            "SELECT after_id, last_id, reason FROM tlog_gap WHERE leaf_index = ?1",
            [index],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    if let Some((after_id, last_id, reason)) = gap {
        return Ok(LeafKind::Gap {
            after_id,
            last_id,
            reason,
        });
    }
    let hidden = hidden_ids_where(conn, "leaf_index < ?1", index)?;
    Ok(LeafKind::Row {
        insertion_id: index + 1 + hidden,
    })
}

/// Where an insertion id sits in the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Located {
    Row {
        leaf_index: u64,
    },
    /// The id is one of those a gap leaf covers.
    InGap {
        leaf_index: u64,
    },
}

/// The leaf position of insertion id `insertion_id` (at least 1, at most `leafed_through_id`).
pub fn locate(conn: &Connection, insertion_id: i64) -> Result<Located, CycleError> {
    let gap: Option<i64> = conn
        .query_row(
            "SELECT leaf_index FROM tlog_gap WHERE after_id < ?1 AND last_id >= ?1",
            [insertion_id],
            |row| row.get(0),
        )
        .optional()?;
    let to_u64 = |n: i64| u64::try_from(n).map_err(|e| CycleError::Corrupt(e.to_string()));
    if let Some(leaf_index) = gap {
        return Ok(Located::InGap {
            leaf_index: to_u64(leaf_index)?,
        });
    }
    let hidden = hidden_ids_where(conn, "last_id < ?1", insertion_id)?;
    Ok(Located::Row {
        leaf_index: to_u64(insertion_id - 1 - hidden)?,
    })
}

/// Leaf hashes of positions the store does not keep. Hashes of rows come from the rows and their
/// salts or shred rows; the host supplies them (the raw reader and `tlog_salt`).
pub trait LeafSource {
    fn leaf_hashes(&self, start: u64, len: u64) -> Result<Vec<Hash>, CycleError>;
}

impl<T: LeafSource + ?Sized> LeafSource for &T {
    fn leaf_hashes(&self, start: u64, len: u64) -> Result<Vec<Hash>, CycleError> {
        (**self).leaf_hashes(start, len)
    }
}

/// The frontier of the tree of the first `size` leaves, from stored blocks and leaf hashes: one
/// subtree hash for every set bit of `size`, the largest first. A resume and the signer-state
/// comparison recompute the frontier this way instead of trusting a stored one.
pub fn frontier_at<S: NodeSource>(
    source: &S,
    size: u64,
) -> Result<Frontier, FrontierAtError<S::Error>> {
    let mut hashes = Vec::new();
    let mut start = 0u64;
    for bit in (0..64u32).rev() {
        if size >> bit & 1 == 1 {
            let len = 1u64 << bit;
            hashes.extend_from_slice(
                &source
                    .subtree(start, len)
                    .map_err(FrontierAtError::Source)?,
            );
            start += len;
        }
    }
    Frontier::from_parts(size, &hashes).map_err(FrontierAtError::Frontier)
}

/// Why [`frontier_at`] failed.
#[derive(Debug)]
pub enum FrontierAtError<E> {
    Source(E),
    Frontier(crate::tree::FrontierError),
}

/// Subtree hashes for proofs: completed 1,024-leaf blocks from `tlog_node`, everything else from
/// the leaves, so a proof reads at most one block's worth of leaves per level of the tree below
/// 1,024 and no leaf of a stored block.
pub struct StoreNodes<'a, L> {
    pub conn: &'a Connection,
    pub leaves: L,
}

impl<L: LeafSource> NodeSource for StoreNodes<'_, L> {
    type Error = CycleError;

    fn subtree(&self, start: u64, len: u64) -> Result<Hash, CycleError> {
        let block = 1u64 << crate::tree::NODE_HEIGHT;
        if len == block && start & (block - 1) == 0 {
            let stored: Option<Vec<u8>> = self
                .conn
                .query_row(
                    "SELECT hash FROM tlog_node WHERE node_index = ?1",
                    [i64::try_from(start / block)
                        .map_err(|e| CycleError::Corrupt(e.to_string()))?],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(bytes) = stored {
                return Hash::try_from(bytes.as_slice())
                    .map_err(|_| CycleError::Corrupt("tlog_node hash is not 32 bytes".into()));
            }
        }
        if len <= block {
            let leaves = self.leaves.leaf_hashes(start, len)?;
            if u64::try_from(leaves.len()).ok() != Some(len) {
                return Err(CycleError::Host(format!(
                    "the leaf source returned {} hashes for {len}",
                    leaves.len()
                )));
            }
            return Ok(mth(&leaves));
        }
        let k = split(len);
        Ok(hash_node(
            &self.subtree(start, k)?,
            &self.subtree(start + k, len - k)?,
        ))
    }
}
