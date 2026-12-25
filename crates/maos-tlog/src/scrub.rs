//! The tree-store half of a scrub (E36-REQ-34, -92, -93, -94, -139, -140, -186).
//!
//! [`record_scrub`] does the steps that precede the row rewrite, in the caller's write
//! transaction and in the contract's order (`leaf_and_tree.scrub.one_transaction`): read the salt
//! if any; compute the commitment from the salt and the six committed values as stored BEFORE
//! the rewrite; insert the `tlog_shred` row only if absent; delete the salt; bump
//! `mutation_epoch` whether or not a salt existed; sign the receipt. The caller then rewrites the
//! row and appends the marker in the same transaction.
//!
//! A scrub never touches a leaf or a signed head: the commitment hides the committed values
//! behind the salt, and the salt's removal is what makes the original unrecoverable.
//!
//! While `tlog_state` does not exist the store is dormant and [`record_scrub`] writes nothing.

use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

use crate::error::CycleError;
use crate::leaf::{RawRow, Salt};
use crate::receipt::{key_id, receipt_line, replacement_of_line, ScrubReceipt};
use crate::schema::SALT_ROW_BYTES;
use crate::signer::{Purpose, Signer};
use crate::store::{
    bump_mutation_epoch, charge_row, release_row, SHRED_ROW_BYTES, UNRECEIPTED_ROW_BYTES,
};
use crate::tree::Hash;

/// Whether `tlog_state` has its row. The tree store is dormant until it does.
pub fn store_active(conn: &Connection) -> Result<bool, CycleError> {
    let table: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'tlog_state')",
        [],
        |row| row.get(0),
    )?;
    if !table {
        return Ok(false);
    }
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM tlog_state WHERE id = 1)",
        [],
        |row| row.get(0),
    )?)
}

/// How the receipt is signed.
#[derive(Clone, Copy)]
pub enum Signing<'a> {
    /// No evidence key is installed: an active store records the scrub as unreceipted.
    Absent,
    /// A live scrub: a signer that fails counts as no key, and the scrub proceeds unreceipted
    /// (OD-13 A).
    Preferred(&'a dyn Signer),
    /// A sealed scrub: a signer that fails is an error and the caller's transaction rolls back,
    /// so nothing changed (E36-REQ-150).
    Required(&'a dyn Signer),
}

/// What a scrub left in the tree store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScrubEvidence {
    /// No `tlog_state`: nothing was maintained.
    Dormant,
    /// A signed receipt was stored with the rewrite.
    Receipted(Receipted),
    /// No receipt: the id is in `tlog_unreceipted` (E36-REQ-151).
    Unreceipted {
        pc: Option<Hash>,
        replacement_sha256: Hash,
    },
}

/// A stored receipt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipted {
    /// The commitment, `None` while the row was never leafed.
    pub pc: Option<Hash>,
    pub scrub_seq: u64,
    pub replacement_sha256: Hash,
    /// The `receipts.jsonl` line that was stored.
    pub line: String,
}

/// SHA-256 of the replacement bytes exactly as they will be stored (`receipts.digests`).
pub fn replacement_digest(replacement: &[u8]) -> Hash {
    Sha256::digest(replacement).into()
}

struct Header {
    log_id: [u8; 16],
    leafed_through_id: i64,
    signed_size: u64,
}

fn header(conn: &Connection) -> Result<Header, CycleError> {
    let (log_id, leafed_through_id, signed_size): (Vec<u8>, i64, Option<i64>) = conn.query_row(
        "SELECT log_id, leafed_through_id, signed_size FROM tlog_state WHERE id = 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    Ok(Header {
        log_id: log_id
            .as_slice()
            .try_into()
            .map_err(|_| CycleError::Corrupt("log_id is not 16 bytes".into()))?,
        leafed_through_id,
        // The leaf count of the last head signed; 0 before the first head.
        signed_size: u64::try_from(signed_size.unwrap_or(0))
            .map_err(|e| CycleError::Corrupt(format!("signed_size: {e}")))?,
    })
}

/// Steps one to six of a scrub of `row` (its values as stored before the rewrite), whose
/// replacement body is `replacement`. Call it in the write transaction that also rewrites the row.
pub fn record_scrub(
    conn: &Connection,
    row: &RawRow,
    frame_id: &[u8; 16],
    replacement: &[u8],
    signing: Signing<'_>,
    now_ns: i64,
) -> Result<ScrubEvidence, CycleError> {
    if !store_active(conn)? {
        return Ok(ScrubEvidence::Dormant);
    }
    let head = header(conn)?;
    let insertion_id = row.insertion_id();

    // 1 and 2: the salt, and the commitment from it, before anything changes.
    let salt: Option<Vec<u8>> = conn
        .query_row(
            "SELECT salt FROM tlog_salt WHERE insertion_id = ?1",
            [insertion_id],
            |r| r.get(0),
        )
        .optional()?;
    let recorded: Option<Vec<u8>> = conn
        .query_row(
            "SELECT payload_commitment FROM tlog_shred WHERE insertion_id = ?1",
            [insertion_id],
            |r| r.get(0),
        )
        .optional()?;
    let pc: Option<Hash> = match (&salt, &recorded) {
        (Some(salt), _) => {
            let salt = Salt::try_from(salt.as_slice())
                .map_err(|_| CycleError::Corrupt("tlog_salt salt is not 16 bytes".into()))?;
            Some(row.commitment(&salt))
        }
        (None, Some(stored)) => Some(
            Hash::try_from(stored.as_slice())
                .map_err(|_| CycleError::Corrupt("tlog_shred commitment is not 32 bytes".into()))?,
        ),
        // A leafed row without a salt or a commitment cannot be opened or proven erased.
        (None, None) if insertion_id <= head.leafed_through_id => {
            return Err(CycleError::Corrupt(format!(
                "row {insertion_id} is in the tree but has neither a salt nor a commitment"
            )))
        }
        (None, None) => None,
    };

    // 3 and 4: record the commitment once, then shred the salt.
    if let (Some(pc), Some(_)) = (&pc, &salt) {
        let inserted = conn.execute(
            "INSERT OR IGNORE INTO tlog_shred (insertion_id, payload_commitment, shredded_at_ns)
             VALUES (?1, ?2, ?3)",
            params![insertion_id, &pc[..], now_ns],
        )?;
        if inserted == 1 {
            charge_row(conn, SHRED_ROW_BYTES)?;
        }
    }
    if salt.is_some() {
        conn.execute(
            "DELETE FROM tlog_salt WHERE insertion_id = ?1",
            [insertion_id],
        )?;
        release_row(conn, SALT_ROW_BYTES)?;
    }

    // 5: the epoch, always: a window read before this scrub is discarded.
    bump_mutation_epoch(conn)?;

    let replacement_sha256 = replacement_digest(replacement);
    let signer = match signing {
        Signing::Absent => None,
        Signing::Preferred(signer) | Signing::Required(signer) => Some(signer),
    };
    let Some(signer) = signer else {
        return unreceipted(conn, insertion_id, pc, replacement_sha256, now_ns);
    };

    // 6: sign the receipt, chained to the previous replacement of the same row.
    let last: Option<(i64, String)> = conn
        .query_row(
            "SELECT seq, body FROM tlog_receipt WHERE kind = 'scrub' AND key = ?1
             ORDER BY seq DESC LIMIT 1",
            [insertion_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (scrub_seq, prev) = match last {
        None => (1u64, None),
        Some((seq, line)) => (
            u64::try_from(seq)
                .map_err(|e| CycleError::Corrupt(format!("scrub_seq: {e}")))?
                .saturating_add(1),
            Some(replacement_of_line(&line).ok_or_else(|| {
                CycleError::Corrupt(format!(
                    "the receipt chain of row {insertion_id} is unreadable"
                ))
            })?),
        ),
    };
    let body = ScrubReceipt {
        log_id: &head.log_id,
        insertion_id,
        frame_id,
        scrub_seq,
        pc: pc.as_ref(),
        replacement_sha256: &replacement_sha256,
        prev_replacement_sha256: prev.as_ref(),
        signed_at_size: head.signed_size,
    }
    .body();
    let signature = signer
        .sign(Purpose::Receipt { kind: "scrub" }, body.as_bytes())
        .ok()
        .and_then(|signatures| signatures.into_iter().next());
    let Some(signature) = signature else {
        return match signing {
            Signing::Required(_) => Err(CycleError::Signer(
                "the evidence key did not sign the scrub receipt".into(),
            )),
            _ => unreceipted(conn, insertion_id, pc, replacement_sha256, now_ns),
        };
    };
    let line = receipt_line(
        "scrub",
        &body,
        &key_id(&signature.public_key),
        &signature.signature,
    );
    conn.execute(
        "INSERT INTO tlog_receipt (kind, key, seq, body) VALUES ('scrub', ?1, ?2, ?3)",
        params![
            insertion_id,
            i64::try_from(scrub_seq).unwrap_or(i64::MAX),
            line
        ],
    )?;
    // kind, key, seq and the body text.
    charge_row(
        conn,
        5 + 8 + 8 + i64::try_from(line.len()).unwrap_or(i64::MAX / 4),
    )?;
    Ok(ScrubEvidence::Receipted(Receipted {
        pc,
        scrub_seq,
        replacement_sha256,
        line,
    }))
}

fn unreceipted(
    conn: &Connection,
    insertion_id: i64,
    pc: Option<Hash>,
    replacement_sha256: Hash,
    now_ns: i64,
) -> Result<ScrubEvidence, CycleError> {
    let inserted = conn.execute(
        "INSERT OR IGNORE INTO tlog_unreceipted (insertion_id, scrubbed_at_ns) VALUES (?1, ?2)",
        params![insertion_id, now_ns],
    )?;
    if inserted == 1 {
        charge_row(conn, UNRECEIPTED_ROW_BYTES)?;
    }
    Ok(ScrubEvidence::Unreceipted {
        pc,
        replacement_sha256,
    })
}

/// The `receipts.jsonl` line of the highest `scrub_seq` stored for `insertion_id`, with its
/// number: the receipt a recovery compares a stored replacement against.
pub fn latest_scrub_receipt(
    conn: &Connection,
    insertion_id: i64,
) -> Result<Option<(u64, String)>, CycleError> {
    let found: Option<(i64, String)> = conn
        .query_row(
            "SELECT seq, body FROM tlog_receipt WHERE kind = 'scrub' AND key = ?1
             ORDER BY seq DESC LIMIT 1",
            [insertion_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    found
        .map(|(seq, line)| {
            u64::try_from(seq)
                .map(|seq| (seq, line))
                .map_err(|e| CycleError::Corrupt(format!("scrub_seq: {e}")))
        })
        .transpose()
}
