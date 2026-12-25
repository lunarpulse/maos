//! `tlog_state`: the one row that says how far the tree reaches and how far it is signed.

use rusqlite::{params, Connection, OptionalExtension};

use crate::error::CycleError;
use crate::tree::{Frontier, Hash};

/// A snapshot of the `tlog_state` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeState {
    pub log_id: [u8; 16],
    /// The highest insertion id covered by the tree (a row, or the end of a gap).
    pub leafed_through_id: i64,
    /// The head size is this count, never an insertion id.
    pub leaf_count: u64,
    pub frontier: Frontier,
    pub signed_size: Option<u64>,
    pub signed_root: Option<Hash>,
    /// The frontier at `signed_size`: what the signer file records, and what a resume or the
    /// database-ahead comparison of `signer_state` starts from.
    pub signed_frontier: Option<Frontier>,
    pub mutation_epoch: i64,
    pub registry_generation: i64,
    pub backfill_done: bool,
    /// Highest insertion id present at activation (0 for a fresh Host): where the backfill ends.
    pub backfill_target_id: i64,
    pub store_bytes: i64,
}

struct RawState {
    log_id: Vec<u8>,
    leafed_through_id: i64,
    leaf_count: i64,
    frontier: Vec<u8>,
    signed_size: Option<i64>,
    signed_root: Option<Vec<u8>>,
    signed_frontier: Option<Vec<u8>>,
    mutation_epoch: i64,
    registry_generation: i64,
    backfill_done: i64,
    backfill_target_id: i64,
    store_bytes: i64,
}

fn corrupt<T: std::fmt::Display>(what: &str) -> impl FnOnce(T) -> CycleError + '_ {
    move |e| CycleError::Corrupt(format!("{what}: {e}"))
}

/// Read the state row, `None` while the store is dormant (no table, or no row).
pub fn read_state(conn: &Connection) -> Result<Option<TreeState>, CycleError> {
    let table_exists: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'tlog_state')",
        [],
        |row| row.get(0),
    )?;
    if !table_exists {
        return Ok(None);
    }
    let raw = conn
        .query_row(
            "SELECT log_id, leafed_through_id, leaf_count, frontier, signed_size, signed_root,
                    signed_frontier, mutation_epoch, registry_generation, backfill_done, backfill_target_id,
                    store_bytes
             FROM tlog_state WHERE id = 1",
            [],
            |row| {
                Ok(RawState {
                    log_id: row.get(0)?,
                    leafed_through_id: row.get(1)?,
                    leaf_count: row.get(2)?,
                    frontier: row.get(3)?,
                    signed_size: row.get(4)?,
                    signed_root: row.get(5)?,
                    signed_frontier: row.get(6)?,
                    mutation_epoch: row.get(7)?,
                    registry_generation: row.get(8)?,
                    backfill_done: row.get(9)?,
                    backfill_target_id: row.get(10)?,
                    store_bytes: row.get(11)?,
                })
            },
        )
        .optional()?;
    raw.map(decode).transpose()
}

fn decode(raw: RawState) -> Result<TreeState, CycleError> {
    let log_id: [u8; 16] = raw
        .log_id
        .as_slice()
        .try_into()
        .map_err(|_| CycleError::Corrupt("log_id is not 16 bytes".into()))?;
    let leaf_count = u64::try_from(raw.leaf_count).map_err(corrupt("leaf_count"))?;
    let frontier = Frontier::from_parts(leaf_count, &raw.frontier).map_err(corrupt("frontier"))?;
    let signed_size = raw
        .signed_size
        .map(u64::try_from)
        .transpose()
        .map_err(corrupt("signed_size"))?;
    let signed_root = raw
        .signed_root
        .map(|bytes| {
            Hash::try_from(bytes.as_slice())
                .map_err(|_| CycleError::Corrupt("signed_root is not 32 bytes".into()))
        })
        .transpose()?;
    if signed_size.is_some() != signed_root.is_some()
        || signed_size.is_some() != raw.signed_frontier.is_some()
    {
        return Err(CycleError::Corrupt(
            "signed_size, signed_root and signed_frontier are set together or not at all".into(),
        ));
    }
    let signed_frontier = match (signed_size, raw.signed_frontier) {
        (Some(size), Some(bytes)) => {
            Some(Frontier::from_parts(size, &bytes).map_err(corrupt("signed_frontier"))?)
        }
        _ => None,
    };
    Ok(TreeState {
        log_id,
        leafed_through_id: raw.leafed_through_id,
        leaf_count,
        frontier,
        signed_size,
        signed_root,
        signed_frontier,
        mutation_epoch: raw.mutation_epoch,
        registry_generation: raw.registry_generation,
        backfill_done: raw.backfill_done != 0,
        backfill_target_id: raw.backfill_target_id,
        store_bytes: raw.store_bytes,
    })
}

/// Create the state row of an empty tree. Activation (story 36.2-D) calls this in the
/// transaction that creates the tables, with the highest insertion id present at that moment
/// (0 for a fresh Host) as the backfill target.
pub fn insert_state(
    conn: &Connection,
    log_id: &[u8; 16],
    backfill_target_id: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO tlog_state (id, log_id, leafed_through_id, leaf_count, frontier,
             mutation_epoch, registry_generation, backfill_done, backfill_target_id,
             store_bytes, failing)
         VALUES (1, ?1, 0, 0, X'', 0, 0, 0, ?2, 0, 0)",
        params![&log_id[..], backfill_target_id],
    )?;
    Ok(())
}

/// End the backfill. The caller (story 36.2-D) runs this in the transaction that stores the one
/// backfill receipt, so the receipt and the switch to the steady pace appear together.
pub fn mark_backfill_done(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute("UPDATE tlog_state SET backfill_done = 1 WHERE id = 1", [])?;
    Ok(())
}
