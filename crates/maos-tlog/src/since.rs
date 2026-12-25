//! The store-side answer to a request for proof from an earlier size (E36-REQ-212,
//! `story_rulings_v1_6_0.r8_since_and_pruning`).
//!
//! Story 36.4 wires `export-evidence --since` to [`answer`]. It returns the inputs of a
//! consistency proof, or `evidence_since_unavailable` with the reason: `abandoned` (the size was
//! signed under a head a resume gave up) or `unknown_or_pruned` (a size that is in no table: one
//! pruned by retention, one the Host never signed, or one above the head). The store keeps no
//! record of pruned sizes, so the two cannot be told apart and the answer does not guess.

use rusqlite::{Connection, OptionalExtension};

use crate::error::CycleError;
use crate::expiry::ExpiredNodes;
use crate::proof::{consistency_proof, ProofError};
use crate::store::LeafSource;
use crate::tree::Hash;

/// A stored checkpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredCheckpoint {
    pub size: u64,
    pub root: Hash,
    /// The whole signed note.
    pub note: String,
    pub signed_at_ns: i64,
}

/// Why a proof cannot be given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unavailable {
    Abandoned,
    UnknownOrPruned,
}

impl Unavailable {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Abandoned => "abandoned",
            Self::UnknownOrPruned => "unknown_or_pruned",
        }
    }
}

/// What the store answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Since {
    /// The inputs of the proof that the tree of `earlier.size` leaves is a prefix of `head`'s.
    Proof {
        earlier: StoredCheckpoint,
        head: StoredCheckpoint,
        consistency: Vec<Hash>,
    },
    /// `evidence_since_unavailable`, with the reason.
    Unavailable(Unavailable),
}

/// The checkpoint `sql` selects (a `SELECT size, root, note, signed_at_ns` over `tlog_checkpoint`).
fn checkpoint(
    conn: &Connection,
    sql: &str,
    params: &[&dyn rusqlite::ToSql],
) -> Result<Option<StoredCheckpoint>, CycleError> {
    let found: Option<(i64, Vec<u8>, String, i64)> = conn
        .query_row(sql, params, |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .optional()?;
    found
        .map(|(size, root, note, signed_at_ns)| {
            Ok(StoredCheckpoint {
                size: u64::try_from(size).map_err(|e| CycleError::Corrupt(e.to_string()))?,
                root: Hash::try_from(root.as_slice())
                    .map_err(|_| CycleError::Corrupt("a checkpoint root is not 32 bytes".into()))?,
                note,
                signed_at_ns,
            })
        })
        .transpose()
}

/// The newest checkpoint the Host advertises, `None` before the first head.
pub fn advertised_head(conn: &Connection) -> Result<Option<StoredCheckpoint>, CycleError> {
    checkpoint(
        conn,
        "SELECT size, root, note, signed_at_ns FROM tlog_checkpoint
         ORDER BY size DESC LIMIT 1",
        &[],
    )
}

/// Answer a request for proof from `earlier_size` to the head the Host advertises now.
pub fn answer(
    conn: &Connection,
    earlier_size: u64,
    leaves: &dyn LeafSource,
) -> Result<Since, CycleError> {
    let Some(head) = advertised_head(conn)? else {
        return Ok(Since::Unavailable(Unavailable::UnknownOrPruned));
    };
    answer_for(conn, earlier_size, None, head, leaves)
}

/// Answer a request for proof from `earlier_size` to `head`, a checkpoint the store holds (an
/// export proves extension to the head it ships, which a later head may already have passed).
///
/// `earlier_root` is the root of the head the auditor holds, when the caller knows it. With it the
/// answer is exact: `abandoned` only when the abandoned table holds that size under that root, a
/// proof when the stored head of that size has that root, whatever other heads of the size a resume
/// gave up. Without it a size any resume gave up is refused as `abandoned`, because a request that
/// carries only a size cannot say which head the auditor holds.
///
/// The proof reads `tlog_node`, the stored nodes and tiles of expired ranges and the leaves the
/// log still holds ([`ExpiredNodes`]): a size inside an expired block is answered from its tiles.
pub fn answer_for(
    conn: &Connection,
    earlier_size: u64,
    earlier_root: Option<&Hash>,
    head: StoredCheckpoint,
    leaves: &dyn LeafSource,
) -> Result<Since, CycleError> {
    let earlier_i = i64::try_from(earlier_size).map_err(|e| CycleError::Corrupt(e.to_string()))?;
    let root_bytes: Option<&[u8]> = earlier_root.map(|r| &r[..]);
    // A size a resume gave up is abandoned also when it lies above the head the Host advertises
    // now (the usual case: the abandoned heads are the ones above the resumed size).
    let abandoned: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM tlog_checkpoint_abandoned
                        WHERE size = ?1 AND (?2 IS NULL OR root = ?2))",
        rusqlite::params![earlier_i, root_bytes],
        |row| row.get(0),
    )?;
    let refused = Since::Unavailable(if abandoned {
        Unavailable::Abandoned
    } else {
        Unavailable::UnknownOrPruned
    });
    if earlier_size > head.size {
        return Ok(refused);
    }
    if let Some(earlier) = checkpoint(
        conn,
        "SELECT size, root, note, signed_at_ns FROM tlog_checkpoint WHERE size = ?1",
        &[&earlier_i],
    )? {
        // The stored head of this size is not the one the auditor holds, or (no root given) the
        // size was abandoned and signed again and the store cannot say which head is meant.
        let other = earlier_root.map_or(abandoned, |root| earlier.root != *root);
        if other {
            return Ok(refused);
        }
        let source = ExpiredNodes::load(conn, leaves)?;
        let consistency =
            consistency_proof(&source, earlier.size, head.size).map_err(|e| match e {
                ProofError::Source(error) => error,
                ProofError::Range => CycleError::Corrupt("proof range".into()),
            })?;
        return Ok(Since::Proof {
            earlier,
            head,
            consistency,
        });
    }
    Ok(Since::Unavailable(if abandoned {
        Unavailable::Abandoned
    } else {
        Unavailable::UnknownOrPruned
    }))
}
