//! The store-side answer to a request for proof from an earlier size (E36-REQ-212,
//! `story_rulings_v1_6_0.r8_since_and_pruning`).
//!
//! Story 36.4 wires `export-evidence --since` to [`answer`]. It returns the inputs of a
//! consistency proof, or `evidence_since_unavailable` with the reason: `abandoned` (the size was
//! signed under a head a resume gave up), `pruned` (older than the retention window and no longer
//! held) or `unknown` (a size the Host never signed, or one above the head).
//!
//! A size that is in no table is `pruned` only when it lies below the oldest checkpoint of the
//! window in which every checkpoint is kept (the last 7 days); inside that window every checkpoint
//! the Host signed is still there, so a missing size is `unknown`. Below it a pruned size and a
//! size never signed cannot be told apart, and the answer is `pruned`.

use rusqlite::{Connection, OptionalExtension};

use crate::error::CycleError;
use crate::proof::{consistency_proof, ProofError};
use crate::prune::KEEP_ALL_NS;
use crate::store::{LeafSource, StoreNodes};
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
    Pruned,
    Unknown,
}

impl Unavailable {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Abandoned => "abandoned",
            Self::Pruned => "pruned",
            Self::Unknown => "unknown",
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

/// Answer a request for proof from `earlier_size`.
pub fn answer(
    conn: &Connection,
    earlier_size: u64,
    leaves: &dyn LeafSource,
) -> Result<Since, CycleError> {
    let Some(head) = advertised_head(conn)? else {
        return Ok(Since::Unavailable(Unavailable::Unknown));
    };
    let earlier_i =
        i64::try_from(earlier_size).map_err(|e| CycleError::Corrupt(e.to_string()))?;
    if earlier_size > head.size {
        return Ok(Since::Unavailable(Unavailable::Unknown));
    }
    if let Some(earlier) = checkpoint(
        conn,
        "SELECT size, root, note, signed_at_ns FROM tlog_checkpoint WHERE size = ?1",
        &[&earlier_i],
    )? {
        let source = StoreNodes { conn, leaves };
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
    let abandoned: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM tlog_checkpoint_abandoned WHERE size = ?1)",
        [earlier_i],
        |row| row.get(0),
    )?;
    if abandoned {
        return Ok(Since::Unavailable(Unavailable::Abandoned));
    }
    // The oldest checkpoint of the window that keeps every one.
    let window_start: Option<i64> = conn
        .query_row(
            "SELECT min(size) FROM tlog_checkpoint WHERE signed_at_ns >= ?1",
            [head.signed_at_ns.saturating_sub(KEEP_ALL_NS)],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    Ok(Since::Unavailable(match window_start {
        Some(start) if earlier_i < start => Unavailable::Pruned,
        _ => Unavailable::Unknown,
    }))
}
