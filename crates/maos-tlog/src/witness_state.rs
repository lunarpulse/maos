//! Story 37.3 — what the Host remembers about each outside witness (`contract.storage`): one `tlog_witness`
//! row per witness, the sizes it holds, the consistency proof from them and the appended note lines.
//!
//! Only a verified 200 moves `cosigned_size`: a size a witness merely states is a claim, kept apart. Every
//! function takes the caller's connection; the writers expect it to hold a write transaction, and charge what
//! they add to `tlog_state.store_bytes` in it. Nothing here opens a socket.

use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::error::CycleError;
use crate::expiry::ExpiredNodes;
use crate::proof::{consistency_proof, verify_consistency, NodeSource};
use crate::since::{answer_for, Since, StoredCheckpoint, Unavailable};
use crate::store::LeafSource;
use crate::store::{charge_row, charge_text};
use crate::tree::Hash;

/// The table on its own: an activated Host of an earlier version gains it at start.
macro_rules! witness_table_sql {
    () => {
        "\
CREATE TABLE IF NOT EXISTS tlog_witness (
    name           TEXT PRIMARY KEY,
    keys           TEXT NOT NULL,
    cosigned_size  INTEGER,
    cosigned_root  BLOB CHECK (cosigned_root IS NULL OR length(cosigned_root) = 32),
    cosigned_unix  INTEGER,
    sent_size      INTEGER,
    claimed_size   INTEGER,
    state          TEXT NOT NULL CHECK (state IN ('never', 'witnessing', 'unreachable', 'rate_limited',
                       'behind_witness', 'claims_ahead', 'conflict', 'rejected')),
    state_since_ns INTEGER NOT NULL,
    last_code      TEXT,
    failures       INTEGER NOT NULL,
    next_try_ns    INTEGER
);
"
    };
}
pub(crate) use witness_table_sql;

pub const WITNESS_TABLE_SQL: &str = witness_table_sql!();

/// Column bytes charged for a row besides its name and keys: six integers and a root, and the room of the
/// longest state and code, so that updates never have to be charged again.
const WITNESS_ROW_BYTES: i64 = 7 * 8 + 32 + 16 + 32;

/// Where a witness stands (`unreachable_witness.status_states`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WitnessState {
    Never,
    Witnessing,
    Unreachable,
    RateLimited,
    BehindWitness,
    ClaimsAhead,
    Conflict,
    Rejected,
}

impl WitnessState {
    const ALL: [Self; 8] = [
        Self::Never,
        Self::Witnessing,
        Self::Unreachable,
        Self::RateLimited,
        Self::BehindWitness,
        Self::ClaimsAhead,
        Self::Conflict,
        Self::Rejected,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::Witnessing => "witnessing",
            Self::Unreachable => "unreachable",
            Self::RateLimited => "rate_limited",
            Self::BehindWitness => "behind_witness",
            Self::ClaimsAhead => "claims_ahead",
            Self::Conflict => "conflict",
            Self::Rejected => "rejected",
        }
    }

    fn parse(text: &str) -> Result<Self, CycleError> {
        Self::ALL
            .into_iter()
            .find(|state| state.as_str() == text)
            .ok_or_else(|| CycleError::Corrupt(format!("witness state `{text}`")))
    }
}

/// One row. The sizes are leaf counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WitnessRow {
    pub name: String,
    /// The vkeys of this witness, one per line.
    pub keys: String,
    /// The head the witness last cosigned, as the Host verified it.
    pub cosigned: Option<(u64, Hash)>,
    pub cosigned_unix: Option<i64>,
    /// The head being sent, kept provable until the answer.
    pub sent_size: Option<u64>,
    /// What a 409 said; unsigned, printed as the witness's claim.
    pub claimed_size: Option<u64>,
    pub state: WitnessState,
    pub state_since_ns: i64,
    pub last_code: Option<String>,
    pub failures: i64,
    pub next_try_ns: Option<i64>,
}

fn size(value: Option<i64>) -> Option<u64> {
    value.and_then(|v| u64::try_from(v).ok())
}

fn db(value: u64) -> Result<i64, CycleError> {
    i64::try_from(value).map_err(|e| CycleError::Corrupt(e.to_string()))
}

fn row(row: &Row<'_>) -> rusqlite::Result<(WitnessRow, String)> {
    let root: Option<Vec<u8>> = row.get(3)?;
    let cosigned = size(row.get(2)?).zip(root.and_then(|r| Hash::try_from(r.as_slice()).ok()));
    Ok((
        WitnessRow {
            name: row.get(0)?,
            keys: row.get(1)?,
            cosigned,
            cosigned_unix: row.get(4)?,
            sent_size: size(row.get(5)?),
            claimed_size: size(row.get(6)?),
            state: WitnessState::Never,
            state_since_ns: row.get(8)?,
            last_code: row.get(9)?,
            failures: row.get(10)?,
            next_try_ns: row.get(11)?,
        },
        row.get(7)?,
    ))
}

const COLUMNS: &str =
    "name, keys, cosigned_size, cosigned_root, cosigned_unix, sent_size, claimed_size, \
                       state, state_since_ns, last_code, failures, next_try_ns";

fn table_exists(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'tlog_witness')",
        [],
        |r| r.get(0),
    )
}

/// Every witness row, by name; none where the table does not exist.
pub fn witnesses(conn: &Connection) -> Result<Vec<WitnessRow>, CycleError> {
    if !table_exists(conn)? {
        return Ok(Vec::new());
    }
    let mut statement =
        conn.prepare(&format!("SELECT {COLUMNS} FROM tlog_witness ORDER BY name"))?;
    let rows = statement
        .query_map([], row)?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(mut witness, state)| {
            witness.state = WitnessState::parse(&state)?;
            Ok(witness)
        })
        .collect()
}

pub fn witness(conn: &Connection, name: &str) -> Result<Option<WitnessRow>, CycleError> {
    Ok(witnesses(conn)?.into_iter().find(|w| w.name == name))
}

/// Add the row of `name` in state `never`, or take its new key list. A witness has one row and one pointer
/// whatever number of keys it signs with.
pub fn register(conn: &Connection, name: &str, keys: &str, now_ns: i64) -> Result<(), CycleError> {
    let held: Option<String> = conn
        .query_row(
            "SELECT keys FROM tlog_witness WHERE name = ?1",
            [name],
            |r| r.get(0),
        )
        .optional()?;
    match held {
        None => {
            conn.execute(
                "INSERT INTO tlog_witness (name, keys, state, state_since_ns, failures)
                 VALUES (?1, ?2, 'never', ?3, 0)",
                params![name, keys, now_ns],
            )?;
            charge_row(conn, WITNESS_ROW_BYTES + (name.len() + keys.len()) as i64)
        }
        Some(held) if held == keys => Ok(()),
        Some(held) => {
            conn.execute(
                "UPDATE tlog_witness SET keys = ?2 WHERE name = ?1",
                params![name, keys],
            )?;
            charge_text(conn, keys.len() as i64 - held.len() as i64)
        }
    }
}

/// Exactly one row or an error: a write for a witness that was never registered is a bug, not a no-op.
fn one(changed: usize) -> Result<(), CycleError> {
    if changed == 1 {
        Ok(())
    } else {
        Err(CycleError::Corrupt("no such witness row".into()))
    }
}

/// Before a POST: the size being sent stays provable until the answer arrives.
pub fn record_sent(conn: &Connection, name: &str, head_size: u64) -> Result<(), CycleError> {
    one(conn.execute(
        "UPDATE tlog_witness SET sent_size = ?2 WHERE name = ?1",
        params![name, db(head_size)?],
    )?)
}

/// A 200 whose line verified over the stored note of `head_size` and `root`: the only writer of the pointer.
/// The caller has checked the signature; the pointer never moves to a smaller size, and a write that would
/// move it is an error.
pub fn record_cosigned(
    conn: &Connection,
    name: &str,
    head_size: u64,
    root: &Hash,
    unix: i64,
    code: Option<&str>,
    now_ns: i64,
) -> Result<(), CycleError> {
    one(conn.execute(
        "UPDATE tlog_witness SET cosigned_size = ?2, cosigned_root = ?3, cosigned_unix = ?4,
             sent_size = NULL, claimed_size = NULL, last_code = ?5, failures = 0, next_try_ns = NULL,
             state_since_ns = CASE state WHEN 'witnessing' THEN state_since_ns ELSE ?6 END,
             state = 'witnessing'
         WHERE name = ?1 AND (cosigned_size IS NULL OR cosigned_size <= ?2)",
        params![name, db(head_size)?, &root[..], unix, code, now_ns],
    )?)
}

/// A 409 size: stored as the witness's claim. No pointer moves.
pub fn record_claim(conn: &Connection, name: &str, claimed: u64) -> Result<(), CycleError> {
    one(conn.execute(
        "UPDATE tlog_witness SET claimed_size = ?2 WHERE name = ?1",
        params![name, db(claimed)?],
    )?)
}

/// The outcome of an attempt that stored no cosignature, or a state found locally. The pointer stays.
pub fn record_outcome(
    conn: &Connection,
    name: &str,
    state: WitnessState,
    code: Option<&str>,
    failures: i64,
    next_try_ns: Option<i64>,
    now_ns: i64,
) -> Result<(), CycleError> {
    one(conn.execute(
        "UPDATE tlog_witness SET sent_size = NULL, last_code = ?3, failures = ?4, next_try_ns = ?5,
             state_since_ns = CASE state WHEN ?2 THEN state_since_ns ELSE ?6 END,
             state = ?2
         WHERE name = ?1",
        params![name, state.as_str(), code, failures, next_try_ns, now_ns],
    )?)
}

/// Replace the stored note of `size` and `root` by one that only adds lines to `note_as_read`. `false` when
/// the row no longer holds that note (a later cycle or a resume changed it): nothing is written.
pub fn append_note_lines(
    conn: &Connection,
    head_size: u64,
    root: &Hash,
    note_as_read: &str,
    note_with_lines: &str,
) -> Result<bool, CycleError> {
    let changed = conn.execute(
        "UPDATE tlog_checkpoint SET note = ?4 WHERE size = ?1 AND root = ?2 AND note = ?3",
        params![db(head_size)?, &root[..], note_as_read, note_with_lines],
    )?;
    if changed != 1 {
        return Ok(false);
    }
    charge_text(
        conn,
        note_with_lines.len() as i64 - note_as_read.len() as i64,
    )?;
    Ok(true)
}

/// The witness whose verified head lies above `resumed_size`, with that size: what a resume would abandon.
pub fn witnessed_above(
    conn: &Connection,
    resumed_size: u64,
) -> Result<Option<(String, u64)>, CycleError> {
    Ok(witnesses(conn)?
        .into_iter()
        .filter_map(|w| w.cosigned.map(|(size, _)| (w.name, size)))
        .filter(|(_, size)| *size > resumed_size)
        .max_by_key(|(_, size)| *size))
}

/// What `old <N>` of a request is followed by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProofFrom {
    /// The lines, checked here against both roots.
    Proof(Vec<Hash>),
    /// A resume gave the old size up: state `conflict`.
    Conflict,
    /// The store cannot prove it: code `witness_size_unprovable`.
    Unprovable,
}

/// The consistency proof from `old` (the witness's size and the root it is believed to hold, when known) to
/// `head`, built by [`answer_for`] and verified before anyone sends it.
pub fn proof_from(
    conn: &Connection,
    old: u64,
    old_root: Option<&Hash>,
    to: StoredCheckpoint,
    leaves: &dyn LeafSource,
) -> Result<ProofFrom, CycleError> {
    if old == 0 {
        return Ok(ProofFrom::Proof(Vec::new()));
    }
    Ok(match answer_for(conn, old, old_root, to.clone(), leaves)? {
        Since::Proof {
            earlier,
            head,
            consistency,
        } => {
            if verify_consistency(
                earlier.size,
                head.size,
                &earlier.root,
                &head.root,
                &consistency,
            ) {
                ProofFrom::Proof(consistency)
            } else {
                ProofFrom::Unprovable
            }
        }
        Since::Unavailable(Unavailable::Abandoned) => ProofFrom::Conflict,
        // No checkpoint of that size (a witness may claim one the Host never signed): the tree itself.
        Since::Unavailable(Unavailable::UnknownOrPruned) => {
            proof_from_tree(conn, old, old_root, &to, leaves)
        }
    })
}

/// The proof computed from the leaves and stored nodes, for a size without a checkpoint. A size whose nodes
/// are gone, or whose tree no longer has the witness's root, cannot be proven.
fn proof_from_tree(
    conn: &Connection,
    old: u64,
    old_root: Option<&Hash>,
    head: &StoredCheckpoint,
    leaves: &dyn LeafSource,
) -> ProofFrom {
    if old > head.size {
        return ProofFrom::Unprovable;
    }
    let built = ExpiredNodes::load(conn, leaves).ok().and_then(|source| {
        let root = source.subtree(0, old).ok()?;
        let proof = consistency_proof(&source, old, head.size).ok()?;
        Some((root, proof))
    });
    match built {
        Some((root, proof))
            if verify_consistency(
                old,
                head.size,
                old_root.unwrap_or(&root),
                &head.root,
                &proof,
            ) =>
        {
            ProofFrom::Proof(proof)
        }
        _ => ProofFrom::Unprovable,
    }
}
