//! Story 37.5 — the two files of a Host that cannot reach a witness: the request it writes and the answer it
//! imports. No socket, in every build. An answer is stored only after every check, and a refused one changes
//! nothing.

use rusqlite::{Connection, OptionalExtension};

use crate::error::CycleError;
use crate::exchange::{attach, Witness, Write};
use crate::note::origin_of;
use crate::since::{advertised_head, StoredCheckpoint};
use crate::state::read_state;
use crate::store::LeafSource;
use crate::tree::Hash;
use crate::witness::{
    checkpoint_of, parse_answer, request_body, verify_cosignature, Answer, SignatureLine,
    SignatureVerifier, MAX_PROOF_LINES,
};
use crate::witness_state::{
    proof_from, record_cosigned, register, witness, ProofFrom, WITNESS_TABLE_SQL,
};

/// Why a file could not be written or an answer was not imported. Nothing was changed.
#[derive(Debug)]
pub enum OfflineError {
    /// No head has been signed yet.
    NoHead,
    /// The proof from the asked size cannot be given: `witness_conflict`, `witness_size_unprovable` or
    /// `witness_proof_too_long`.
    Proof(&'static str),
    /// The request file is not of this Host's origin.
    Origin,
    /// No stored checkpoint has the asked size.
    UnknownSize(u64),
    /// The file holds no line that verifies under a configured key over that checkpoint.
    NoValidLine,
    /// A 409 body: the size the witness claims to hold.
    OldSizeMismatch {
        claimed_size: u64,
    },
    /// The witness has already cosigned a larger tree.
    Stale {
        size: u64,
        cosigned: u64,
    },
    Store(CycleError),
}

impl OfflineError {
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NoHead => "witness_no_head",
            Self::Proof(code) => code,
            Self::Origin => "witness_import_origin",
            Self::UnknownSize(_) => "witness_import_unknown_size",
            Self::NoValidLine => "witness_import_no_valid_line",
            Self::OldSizeMismatch { .. } => "witness_import_old_size_mismatch",
            Self::Stale { .. } => "witness_import_stale",
            Self::Store(_) => "witness_store_unreadable",
        }
    }
}

impl std::fmt::Display for OfflineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: ", self.code())?;
        match self {
            Self::NoHead => f.write_str("no head has been signed yet"),
            Self::Proof(_) => f.write_str("no proof can be given from that size; see --old"),
            Self::Origin => f.write_str("the request file is not of this Host's origin"),
            Self::UnknownSize(size) => write!(f, "no stored checkpoint has size {size}"),
            Self::NoValidLine => f.write_str(
                "no line of a configured key of this witness verifies over that checkpoint",
            ),
            Self::OldSizeMismatch { claimed_size } => write!(
                f,
                "the witness claims size {claimed_size}; write the request again with --old {claimed_size}"
            ),
            Self::Stale { size, cosigned } => write!(
                f,
                "the answer is for size {size}; the witness already cosigned size {cosigned}"
            ),
            Self::Store(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for OfflineError {}

impl From<CycleError> for OfflineError {
    fn from(error: CycleError) -> Self {
        Self::Store(error)
    }
}

impl From<rusqlite::Error> for OfflineError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Store(error.into())
    }
}

/// The request file of `name`: the exact `add-checkpoint` body for the newest head, from `old` or from the
/// size the witness last cosigned. The proof is checked before it is written.
pub fn request(
    conn: &Connection,
    leaves: &dyn LeafSource,
    name: &str,
    old: Option<u64>,
) -> Result<String, OfflineError> {
    let head = advertised_head(conn)?.ok_or(OfflineError::NoHead)?;
    let cosigned = witness(conn, name)?.and_then(|row| row.cosigned);
    let (old, root) = match (old, cosigned) {
        (Some(old), Some((size, root))) if size == old => (old, Some(root)),
        (Some(old), _) => (old, None),
        (None, Some((size, root))) => (size, Some(root)),
        (None, None) => (0, None),
    };
    let proof = match proof_from(conn, old, root.as_ref(), head.clone(), leaves)? {
        ProofFrom::Proof(proof) => proof,
        ProofFrom::Conflict => return Err(OfflineError::Proof("witness_conflict")),
        ProofFrom::Unprovable => return Err(OfflineError::Proof("witness_size_unprovable")),
    };
    if proof.len() > MAX_PROOF_LINES {
        return Err(OfflineError::Proof("witness_proof_too_long"));
    }
    request_body(old, &proof, &head.note)
        .map_err(|e| OfflineError::Store(CycleError::Corrupt(format!("the stored head note: {e}"))))
}

/// Which head an answer is for: the request file that was carried out, or its size.
#[derive(Debug, Clone, Copy)]
pub enum AnswerFor<'a> {
    Request(&'a str),
    Size(u64),
}

fn checkpoint_at(conn: &Connection, size: u64) -> Result<Option<StoredCheckpoint>, CycleError> {
    let at = i64::try_from(size).map_err(|e| CycleError::Corrupt(e.to_string()))?;
    let found: Option<(Vec<u8>, String, i64)> = conn
        .query_row(
            "SELECT root, note, signed_at_ns FROM tlog_checkpoint WHERE size = ?1",
            [at],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    found
        .map(|(root, note, signed_at_ns)| {
            Ok(StoredCheckpoint {
                size,
                root: Hash::try_from(root.as_slice())
                    .map_err(|_| CycleError::Corrupt("checkpoint root".into()))?,
                note,
                signed_at_ns,
            })
        })
        .transpose()
}

/// Import the body of an answer of `config`: the lines that verify over the stored note are attached and the
/// pointer moves as after a 200. Returns the lines that were added (none when they were there already).
pub fn import(
    reader: &Connection,
    write: &mut Write<'_>,
    config: &Witness,
    answer: &[u8],
    of: AnswerFor<'_>,
    verifier: &dyn SignatureVerifier,
    now_ns: i64,
) -> Result<Vec<String>, OfflineError> {
    let size = match of {
        AnswerFor::Size(size) => size,
        AnswerFor::Request(text) => {
            let note = text
                .find("\n\n")
                .and_then(|at| checkpoint_of(&text[at + 2..]).ok())
                .ok_or(OfflineError::Origin)?;
            let state = read_state(reader)?.ok_or(CycleError::StateAbsent)?;
            if note.origin != origin_of(&state.log_id) {
                return Err(OfflineError::Origin);
            }
            note.size
        }
    };
    // A 409 body is one decimal size; anything else must be signature lines.
    let status = if answer.first().is_some_and(u8::is_ascii_digit) {
        409
    } else {
        200
    };
    let lines = match parse_answer(status, answer) {
        Ok(Answer::Conflict { claimed_size }) => {
            return Err(OfflineError::OldSizeMismatch { claimed_size })
        }
        Ok(Answer::Cosigned(lines)) => lines,
        _ => return Err(OfflineError::NoValidLine),
    };
    let head = checkpoint_at(reader, size)?.ok_or(OfflineError::UnknownSize(size))?;
    if let Some((cosigned, _)) = witness(reader, &config.name)?.and_then(|row| row.cosigned) {
        if cosigned > size {
            return Err(OfflineError::Stale { size, cosigned });
        }
    }
    let sent = checkpoint_of(&head.note)
        .map_err(|e| CycleError::Corrupt(format!("the stored head note: {e}")))?;
    let good: Vec<_> = lines
        .into_iter()
        .filter_map(|line| {
            let key = config.keys.iter().find(|key| key.claims(&line))?;
            // maos-control: witness_import
            let time = verify_cosignature(verifier, key, &line, &sent).ok()??;
            Some((key, time, line))
        })
        .collect();
    let Some(latest) = good.iter().map(|(_, time, _)| *time).max() else {
        return Err(OfflineError::NoValidLine);
    };
    let added: Vec<String> = good
        .iter()
        .map(|(_, _, line)| line.encode())
        .filter(|encoded| !head.note.contains(encoded))
        .collect();
    let unix = i64::try_from(latest).unwrap_or(i64::MAX);
    let mut attached = false;
    write(&mut |conn| {
        conn.execute_batch(WITNESS_TABLE_SQL)?;
        register(conn, &config.name, &config.vkeys(), now_ns)?;
        attached = attach(conn, head.size, &head.root, sent.text, &good)?;
        if attached {
            record_cosigned(
                conn,
                &config.name,
                head.size,
                &head.root,
                unix,
                None,
                now_ns,
            )?;
        }
        Ok(())
    })?;
    if !attached {
        return Err(OfflineError::UnknownSize(size));
    }
    Ok(added)
}

/// The signature lines of a note, for reading what an import added.
#[must_use]
pub fn lines_of(note: &str) -> Vec<SignatureLine> {
    note.lines()
        .filter_map(|line| SignatureLine::parse(line).ok())
        .collect()
}
