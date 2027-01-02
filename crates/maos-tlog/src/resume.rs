//! `maosctl audit resume --head <note>` (E36-REQ-182, -209, -211, -213).
//!
//! An operator who lost continuity (a restored database, a break the Host cannot settle) can
//! resume at any head the database reproduces. The caller has verified the note's signature
//! (`maos_audit::note::verify_head`); this module checks that the database's tree at that size has
//! the same root, recomputed from rows, salts and stored blocks, and then, in one transaction,
//! rewinds the tree store to the resumed size, lowers the signed head to it, moves every
//! checkpoint above it to `tlog_checkpoint_abandoned` (kept, never advertised) and stores a signed
//! `maos.receipt.resume.v1`. The signer file is rewritten from the resumed head afterwards, so a
//! kill in between leaves the signer ahead of the database: a break the same command settles.
//!
//! Below the database's latest signed size it refuses with `checkpoint_resume_would_abandon`
//! unless the operator passed `--abandon-later-heads`. Auditors holding an abandoned head will see
//! `inconsistent_head`; the receipt shows why.

use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

use crate::continuity::recompute_frontier;
use crate::error::CycleError;
use crate::op::check_activation_allowed;
use crate::receipt::{key_id, receipt_line, ResumeReceipt};
use crate::schema::CHECKPOINT_ROW_BYTES;
use crate::signer::{Purpose, Signer};
use crate::signer_state::{self, Head, Phase, ReadOutcome, SignerState};
use crate::state::read_state;
use crate::store::{charge_row, leaf_kind, rewind_on, LeafKind, LeafSource};
use crate::tree::Hash;
use crate::witness_state::witnessed_above;

/// The head the operator supplies, already verified by the caller.
#[derive(Debug, Clone, Copy)]
pub struct ResumeHead<'a> {
    /// The origin the note names.
    pub log_id: [u8; 16],
    pub size: u64,
    pub root: Hash,
    /// The whole signed note, stored as the checkpoint row when the database does not hold it.
    pub note: &'a str,
}

/// Why a resume did not happen.
#[derive(Debug)]
pub enum ResumeError {
    /// `checkpoint_resume_would_abandon`: the head is below the database's latest signed size.
    WouldAbandon {
        resumed: u64,
        latest: u64,
    },
    /// `checkpoint_resume_would_abandon_witnessed`: an outside witness cosigned a head above the resumed size.
    WouldAbandonWitnessed {
        resumed: u64,
        witness: String,
        cosigned: u64,
    },
    /// The database's tree at that size is not the head's (`resume` only resumes what the
    /// database reproduces).
    NotReproduced(String),
    /// The note belongs to another origin than the database's.
    ForeignOrigin,
    Cycle(CycleError),
    Io(std::io::Error),
}

impl std::fmt::Display for ResumeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WouldAbandon { resumed, latest } => write!(
                f,
                "checkpoint_resume_would_abandon: size {resumed} is below the latest signed size \
                 {latest}; pass --abandon-later-heads to abandon the heads above it"
            ),
            Self::WouldAbandonWitnessed {
                resumed,
                witness,
                cosigned,
            } => write!(
                f,
                "checkpoint_resume_would_abandon_witnessed: witness `{witness}` cosigned size {cosigned}, above \
                 size {resumed}; it will never cosign this origin again. Pass --abandon-witnessed to give that \
                 up, and then `new-origin` to be witnessed again"
            ),
            Self::NotReproduced(why) => {
                write!(f, "the database does not reproduce the head: {why}")
            }
            Self::ForeignOrigin => write!(
                f,
                "the head belongs to another origin than the database's; `new-origin` is the only \
                 way to a different one"
            ),
            Self::Cycle(error) => write!(f, "{error}"),
            Self::Io(error) => write!(f, "signer state file: {error}"),
        }
    }
}

impl std::error::Error for ResumeError {}

impl From<CycleError> for ResumeError {
    fn from(error: CycleError) -> Self {
        Self::Cycle(error)
    }
}

impl From<rusqlite::Error> for ResumeError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Cycle(CycleError::Sqlite(error))
    }
}

/// What a resume did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeOutcome {
    pub resumed_size: u64,
    pub resumed_root: Hash,
    /// The last checkpoint moved to the abandoned set, if any.
    pub last_abandoned: Option<(u64, Hash)>,
    /// How many heads were abandoned: the checkpoint rows moved, and the signer's own last head
    /// when the database held no row for it.
    pub abandoned: u64,
    /// The signer state file could not be read, so the key list it held is lost; the next start
    /// records the current key again.
    pub keys_lost: bool,
    pub receipt_seq: u64,
    /// The `receipts.jsonl` line that was stored.
    pub receipt_line: String,
    /// The witness whose cosigned head was given up, with that size (`--abandon-witnessed`).
    pub witnessed_abandoned: Option<(String, u64)>,
}

/// What the operator accepts losing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Abandon {
    /// Signed heads above the resumed one (`--abandon-later-heads`).
    pub later_heads: bool,
    /// A head an outside witness cosigned (`--abandon-witnessed`).
    pub witnessed: bool,
}

/// Resume at `head`. The caller holds the cycle lock.
pub fn resume(
    conn: &mut Connection,
    dir: &Path,
    head: &ResumeHead<'_>,
    abandon: Abandon,
    leaves: &dyn LeafSource,
    signer: &dyn Signer,
    now_ns: i64,
) -> Result<ResumeOutcome, ResumeError> {
    check_activation_allowed(conn)?;
    let db = read_state(conn)?.ok_or(CycleError::StateAbsent)?;
    if head.log_id != db.log_id {
        return Err(ResumeError::ForeignOrigin);
    }
    // The signer's own last head counts as a signed head: a database restored below it must
    // abandon it, receipt it and record it, as it would a head of its own tables.
    let (signer_head, keys, keys_lost) = match signer_state::read(dir) {
        ReadOutcome::State(old) => (
            old.last.as_ref().map(|h| (h.size, h.root)),
            old.keys.clone(),
            false,
        ),
        ReadOutcome::Absent => (None, Vec::new(), false),
        _ => (None, Vec::new(), true),
    };
    if head.size > db.leaf_count {
        return Err(ResumeError::NotReproduced(format!(
            "the database holds {} leaves, the head covers {}",
            db.leaf_count, head.size
        )));
    }
    let frontier = recompute_frontier(conn, leaves, head.size)?;
    if frontier.root() != head.root {
        return Err(ResumeError::NotReproduced(format!(
            "the tree of size {} has another root than the head",
            head.size
        )));
    }
    let signer_above = signer_head
        .filter(|(size, root)| *size > head.size || (*size == head.size && *root != head.root));
    let db_above = db.signed_size.filter(|size| *size > head.size);
    let latest = [db_above, signer_above.map(|(size, _)| size)]
        .into_iter()
        .flatten()
        .max();
    if let Some(latest) = latest {
        if !abandon.later_heads {
            return Err(ResumeError::WouldAbandon {
                resumed: head.size,
                latest,
            });
        }
    }
    let size_i = i64::try_from(head.size).map_err(|e| CycleError::Corrupt(e.to_string()))?;
    let last_in_database: Option<(u64, Hash)> = conn
        .query_row(
            "SELECT size, root FROM tlog_checkpoint WHERE size > ?1 ORDER BY size DESC LIMIT 1",
            [size_i],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?)),
        )
        .optional()?
        .map(|(size, root)| -> Result<(u64, Hash), CycleError> {
            Ok((
                u64::try_from(size).map_err(|e| CycleError::Corrupt(e.to_string()))?,
                Hash::try_from(root.as_slice())
                    .map_err(|_| CycleError::Corrupt("a checkpoint root is not 32 bytes".into()))?,
            ))
        })
        .transpose()?;
    let last_abandoned = match (last_in_database, signer_above) {
        (Some(own), Some(theirs)) if own.0 > theirs.0 => Some(own),
        (_, Some(theirs)) => Some(theirs),
        (own, None) => own,
    };
    let through_id = if head.size == 0 {
        0
    } else {
        match leaf_kind(conn, head.size - 1)? {
            LeafKind::Row { insertion_id } => insertion_id,
            LeafKind::Gap { last_id, .. } => last_id,
        }
    };

    // Sign with no transaction open.
    let body = ResumeReceipt {
        log_id: &db.log_id,
        resumed_size: head.size,
        resumed_root: &head.root,
        abandoned: last_abandoned.as_ref().map(|(size, root)| (*size, root)),
    }
    .body();
    let signature = signer
        .sign(Purpose::Receipt { kind: "resume" }, body.as_bytes())
        .map_err(CycleError::Signer)?
        .into_iter()
        .next()
        .ok_or_else(|| CycleError::Signer("no key signed the resume receipt".into()))?;
    let line = receipt_line(
        "resume",
        &body,
        &key_id(&signature.public_key),
        &signature.signature,
    );

    let frontier_bytes = frontier.to_bytes();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // maos-control: witnessed_tail
    // Inside the write transaction: an import that lands while the receipt is signed is seen here.
    let witnessed = witnessed_above(&tx, head.size)?;
    if let Some((witness, cosigned)) = witnessed.as_ref().filter(|_| !abandon.witnessed) {
        return Err(ResumeError::WouldAbandonWitnessed {
            resumed: head.size,
            witness: witness.clone(),
            cosigned: *cosigned,
        });
    }
    rewind_on(&tx, head.size, &frontier, through_id)?;
    tx.execute(
        "UPDATE tlog_state SET signed_size = ?1, signed_root = ?2, signed_frontier = ?3
         WHERE id = 1",
        params![size_i, &head.root[..], &frontier_bytes[..]],
    )?;
    let seq: i64 = tx.query_row(
        "SELECT coalesce(max(seq), 0) + 1 FROM tlog_receipt WHERE kind = 'resume' AND key = 0",
        [],
        |row| row.get(0),
    )?;
    tx.execute(
        "INSERT INTO tlog_receipt (kind, key, seq, body) VALUES ('resume', 0, ?1, ?2)",
        params![seq, line],
    )?;
    charge_row(&tx, 6 + 8 + 8 + line.len() as i64)?;
    let moved = tx.execute(
        "INSERT INTO tlog_checkpoint_abandoned
             (size, root, note, signed_at_ns, abandoned_at_ns, resume_receipt_seq)
         SELECT size, root, note, signed_at_ns, ?2, ?3 FROM tlog_checkpoint WHERE size > ?1",
        params![size_i, now_ns, seq],
    )?;
    tx.execute("DELETE FROM tlog_checkpoint WHERE size > ?1", [size_i])?;
    // The signer's last head, when no row of the database held it: size and root are all it
    // recorded, so `since` answers `abandoned` for it and the receipt names it.
    let mut moved = moved as u64;
    if let Some((size, root)) = signer_above {
        moved += tx.execute(
            "INSERT OR IGNORE INTO tlog_checkpoint_abandoned
                 (size, root, note, signed_at_ns, abandoned_at_ns, resume_receipt_seq)
             VALUES (?1, ?2, NULL, NULL, ?3, ?4)",
            params![
                i64::try_from(size).unwrap_or(i64::MAX),
                &root[..],
                now_ns,
                seq
            ],
        )? as u64;
    }
    let inserted = tx.execute(
        "INSERT OR IGNORE INTO tlog_checkpoint (size, root, note, signed_at_ns)
         VALUES (?1, ?2, ?3, ?4)",
        params![size_i, &head.root[..], head.note, now_ns],
    )?;
    if inserted == 1 {
        charge_row(&tx, CHECKPOINT_ROW_BYTES + head.note.len() as i64)?;
    }
    tx.commit()?;

    // The file after the database: a kill here leaves the signer ahead, and the same command
    // settles it.
    let state = SignerState {
        phase: Phase::Active,
        retired: false,
        log_id: db.log_id,
        last: Some(Head {
            size: head.size,
            root: head.root,
            frontier: frontier_bytes,
        }),
        keys,
    };
    signer_state::write(dir, &state).map_err(ResumeError::Io)?;
    Ok(ResumeOutcome {
        resumed_size: head.size,
        resumed_root: head.root,
        last_abandoned,
        abandoned: moved,
        keys_lost,
        receipt_seq: u64::try_from(seq).unwrap_or(0),
        receipt_line: line,
        witnessed_abandoned: witnessed,
    })
}
