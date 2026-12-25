//! `tlog_op`: the durable record of a sealed scrub (E36-REQ-152, -198).
//!
//! The row is written in the first transaction of the protocol and deleted in the final one, so
//! it exists exactly while a sealed file may differ from the evidence about it. It stores the
//! forget intent id, the exact replacement bodies (what will be live: a tombstone, or a record
//! with one principal's values removed, never an original) and the staged file names, so
//! recovery reproduces every replacement from the row and never recomputes one from a principal.
//!
//! `tlog_op` is the one tree-store table a dormant Host may hold (`story_rulings_v1_6_0.
//! r2_dormant_tlog_op`): [`insert_op`] creates it when missing, and keeps the byte counter only
//! when `tlog_state` exists.

use rusqlite::{params, Connection, OptionalExtension};

use crate::error::CycleError;
use crate::scrub::store_active;
use crate::store::{charge_row, release_row};
use crate::tree::Hash;

/// The only operation kind today.
pub const KIND_RESEAL: &str = "reseal";

/// How far a sealed scrub got (`writer_interlock.sealed_scrub_protocol.phases`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    /// The first transaction committed: shred, receipts, epoch, this row.
    Shredded,
    /// The new segment file is written, fsynced and checked; its digest is recorded.
    Staged,
    /// The manifest for it is signed and written; its digest is recorded.
    ManifestStaged,
    /// Both renames are done.
    Renamed,
}

impl Phase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Shredded => "shredded",
            Self::Staged => "staged",
            Self::ManifestStaged => "manifest_staged",
            Self::Renamed => "renamed",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "shredded" => Self::Shredded,
            "staged" => Self::Staged,
            "manifest_staged" => Self::ManifestStaged,
            "renamed" => Self::Renamed,
            _ => return None,
        })
    }
}

/// What the first transaction records.
#[derive(Debug, Clone, Copy)]
pub struct NewOp<'a> {
    /// The segment's `seq`.
    pub seq: i64,
    /// The segment's id range: windows that overlap it wait.
    pub first_id: i64,
    pub last_id: i64,
    pub intent_id: Option<&'a [u8; 16]>,
    pub replacements: &'a [u8],
    pub staged_names: &'a str,
    pub started_ns: i64,
}

/// A pending operation as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Op {
    pub op_id: i64,
    pub kind: String,
    pub seq: i64,
    pub first_id: i64,
    pub last_id: i64,
    pub phase: Phase,
    pub intent_id: Option<[u8; 16]>,
    pub replacements: Vec<u8>,
    pub staged_names: String,
    pub new_file_sha256: Option<Hash>,
    pub new_manifest_sha256: Option<Hash>,
    pub started_ns: i64,
}

/// Column bytes the counter charges for a row: a fixed part that covers every phase (so an update
/// of the phase or a digest never moves the counter) plus the two variable columns.
fn column_bytes(replacements: usize, staged_names: usize) -> i64 {
    // op_id, seq, first_id, last_id, started_ns; kind, the longest phase, intent id, two digests.
    const FIXED: i64 = 5 * 8 + 6 + 15 + 16 + 64;
    FIXED
        .saturating_add(i64::try_from(replacements).unwrap_or(i64::MAX / 4))
        .saturating_add(i64::try_from(staged_names).unwrap_or(i64::MAX / 4))
}

/// Create the table when missing. Safe to repeat; a dormant Host gets this table and no other.
pub fn ensure_table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(crate::schema::OP_TABLE_SQL)
}

/// Insert the row of a sealed scrub in `phase = shredded` and return its id. Call it inside the
/// transaction that holds the shred rows and the receipts.
pub fn insert_op(conn: &Connection, op: &NewOp<'_>) -> Result<i64, CycleError> {
    ensure_table(conn)?;
    conn.execute(
        "INSERT INTO tlog_op (kind, seq, first_id, last_id, phase, intent_id, replacements,
             staged_names, started_ns)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            KIND_RESEAL,
            op.seq,
            op.first_id,
            op.last_id,
            Phase::Shredded.as_str(),
            op.intent_id.map(|id| id.as_slice()),
            op.replacements,
            op.staged_names,
            op.started_ns
        ],
    )?;
    let op_id = conn.last_insert_rowid();
    if store_active(conn)? {
        charge_row(
            conn,
            column_bytes(op.replacements.len(), op.staged_names.len()),
        )?;
    }
    Ok(op_id)
}

/// Record that `phase` is reached, with the digest the phase produced (the new file's for
/// `Staged`, the manifest's for `ManifestStaged`).
pub fn set_phase(
    conn: &Connection,
    op_id: i64,
    phase: Phase,
    new_file_sha256: Option<&Hash>,
    new_manifest_sha256: Option<&Hash>,
) -> Result<(), CycleError> {
    let changed = conn.execute(
        "UPDATE tlog_op SET phase = ?2,
             new_file_sha256 = coalesce(?3, new_file_sha256),
             new_manifest_sha256 = coalesce(?4, new_manifest_sha256)
         WHERE op_id = ?1",
        params![
            op_id,
            phase.as_str(),
            new_file_sha256.map(|h| h.as_slice()),
            new_manifest_sha256.map(|h| h.as_slice())
        ],
    )?;
    if changed == 1 {
        Ok(())
    } else {
        Err(CycleError::Corrupt(format!("tlog_op {op_id} is gone")))
    }
}

/// Delete the row in the final transaction and release its bytes. `Ok(false)` when it was
/// already gone.
pub fn delete_op(conn: &Connection, op_id: i64) -> Result<bool, CycleError> {
    let sizes: Option<(i64, i64)> = conn
        .query_row(
            "SELECT length(replacements), length(staged_names) FROM tlog_op WHERE op_id = ?1",
            [op_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((replacements, names)) = sizes else {
        return Ok(false);
    };
    conn.execute("DELETE FROM tlog_op WHERE op_id = ?1", [op_id])?;
    if store_active(conn)? {
        release_row(
            conn,
            column_bytes(
                usize::try_from(replacements).unwrap_or(0),
                usize::try_from(names).unwrap_or(0),
            ),
        )?;
    }
    Ok(true)
}

fn digest(blob: Option<Vec<u8>>, what: &str) -> Result<Option<Hash>, CycleError> {
    blob.map(|bytes| {
        Hash::try_from(bytes.as_slice())
            .map_err(|_| CycleError::Corrupt(format!("tlog_op {what} is not 32 bytes")))
    })
    .transpose()
}

/// Every pending operation, oldest first; empty while the table does not exist.
pub fn pending_ops(conn: &Connection) -> Result<Vec<Op>, CycleError> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'tlog_op')",
        [],
        |row| row.get(0),
    )?;
    if !exists {
        return Ok(Vec::new());
    }
    let mut statement = conn.prepare(
        "SELECT op_id, kind, seq, first_id, last_id, phase, intent_id, replacements,
                staged_names, new_file_sha256, new_manifest_sha256, started_ns
         FROM tlog_op ORDER BY op_id",
    )?;
    let mut rows = statement.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let phase: String = row.get(5)?;
        let intent: Option<Vec<u8>> = row.get(6)?;
        out.push(Op {
            op_id: row.get(0)?,
            kind: row.get(1)?,
            seq: row.get(2)?,
            first_id: row.get(3)?,
            last_id: row.get(4)?,
            phase: Phase::parse(&phase)
                .ok_or_else(|| CycleError::Corrupt(format!("tlog_op phase `{phase}`")))?,
            intent_id: intent
                .map(|bytes| {
                    <[u8; 16]>::try_from(bytes.as_slice()).map_err(|_| {
                        CycleError::Corrupt("tlog_op intent_id is not 16 bytes".into())
                    })
                })
                .transpose()?,
            replacements: row.get::<_, Option<Vec<u8>>>(7)?.unwrap_or_default(),
            staged_names: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
            new_file_sha256: digest(row.get(9)?, "new_file_sha256")?,
            new_manifest_sha256: digest(row.get(10)?, "new_manifest_sha256")?,
            started_ns: row.get::<_, Option<i64>>(11)?.unwrap_or(0),
        });
    }
    Ok(out)
}

/// Story 36.2-D calls this BEFORE it creates `tlog_state` (activation, first step after the signer
/// marker). An operation begun on a dormant store has no receipts, and once `tlog_state` exists
/// recovery would demand one for every replacement and stall for good, so activation waits until
/// boot recovery has finished or removed every operation.
pub fn check_activation_allowed(conn: &Connection) -> Result<(), CycleError> {
    match pending_ops(conn)?.first() {
        None => Ok(()),
        Some(op) => Err(CycleError::Host(format!(
            "a sealed scrub of segment {} (tlog_op {}, phase {}) is not finished: \
             the tree store is not activated until recovery completes it",
            op.seq,
            op.op_id,
            op.phase.as_str()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activation_waits_for_a_pending_operation_begun_on_a_dormant_store() {
        let conn = Connection::open_in_memory().unwrap();
        check_activation_allowed(&conn).expect("no table, no operation");
        let id = insert_op(
            &conn,
            &NewOp {
                seq: 1,
                first_id: 1,
                last_id: 2,
                intent_id: None,
                replacements: b"x",
                staged_names: "a\nb\nc",
                started_ns: 0,
            },
        )
        .unwrap();
        let refused = check_activation_allowed(&conn).unwrap_err().to_string();
        assert!(refused.contains("not finished"), "{refused}");
        assert!(delete_op(&conn, id).unwrap());
        check_activation_allowed(&conn).expect("the operation is gone");
    }
}
