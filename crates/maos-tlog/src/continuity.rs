//! The comparison of the signer state file with the log database (`signer_state`, C-11).
//!
//! The signer remembers its own history outside the database, so a database that was restored,
//! reset or rewound is found out. [`inspect`] classifies what a start finds; [`reconcile_ahead`]
//! settles the one normal difference, a database ahead of the file after a kill between a head's
//! transaction and the file write, by recomputing the frontier at the database's signed size from
//! its leaves. Nothing here signs.
//!
//! | file | database | outcome |
//! |---|---|---|
//! | absent | no `tlog_state` | [`Inspection::Dormant`] |
//! | absent | `tlog_state`, no signed size | interrupted activation, marker first again |
//! | absent | `tlog_state`, signed | break `signer_absent` |
//! | torn, corrupt | any | break `signer_torn`, `signer_corrupt` |
//! | bootstrap | none, or no signed size | interrupted activation, continue |
//! | bootstrap | same log id, signed | database ahead (promote to active) |
//! | bootstrap | another log id, signed, id retired by `new-origin` | interrupted new origin, continue |
//! | bootstrap | another log id, signed, id not retired | break `log_id_mismatch` |
//! | active | no `tlog_state` | break `state_absent` (never a re-backfill) |
//! | active | other log id | break `log_id_mismatch` |
//! | active | no signed size, or below the file | break `signer_ahead` |
//! | active | same size, other root | break `same_size_other_root` |
//! | active | same size and root | healthy |
//! | active | above the file | database ahead |

use std::path::Path;

use rusqlite::Connection;

use crate::error::CycleError;
use crate::proof::{consistency_proof, verify_consistency, ProofError};
use crate::signer_state::{self, Head, Phase, ReadOutcome, SignerState};
use crate::state::{read_state, TreeState};
use crate::store::{frontier_at, FrontierAtError, LeafSource, StoreNodes};

/// Which of the cases that end continuity was found (`checkpoint_continuity_broken` names it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakCase {
    SignerAhead,
    SameSizeOtherRoot,
    SignerAbsent,
    SignerTorn,
    SignerCorrupt,
    /// `tlog_state` is gone while the signer is active: loss of an established state.
    StateAbsent,
    /// The database carries another origin than the signer.
    LogIdMismatch,
    /// The database is ahead but its tree at the signed size does not extend the signer's head.
    NotAnExtension,
}

impl BreakCase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SignerAhead => "signer_ahead",
            Self::SameSizeOtherRoot => "same_size_other_root",
            Self::SignerAbsent => "signer_absent",
            Self::SignerTorn => "signer_torn",
            Self::SignerCorrupt => "signer_corrupt",
            Self::StateAbsent => "state_absent",
            Self::LogIdMismatch => "log_id_mismatch",
            Self::NotAnExtension => "not_an_extension",
        }
    }
}

/// `checkpoint_continuity_broken`: no head is signed and the status reads `degraded_continuity`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContinuityBreak {
    pub case: BreakCase,
    pub detail: String,
}

impl std::fmt::Display for ContinuityBreak {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "checkpoint_continuity_broken: {}: {}",
            self.case.as_str(),
            self.detail
        )
    }
}

fn broken(case: BreakCase, detail: impl Into<String>) -> Inspection {
    Inspection::Broken(ContinuityBreak {
        case,
        detail: detail.into(),
    })
}

/// What a start finds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inspection {
    /// No signer file and no tree store: the evidence store was never activated.
    Dormant,
    /// No head was ever signed: continue the activation. With `marker_durable` the recorded
    /// `log_id` is kept; without it the activation starts again with the marker first.
    Interrupted {
        log_id: [u8; 16],
        marker_durable: bool,
    },
    /// The database and the file agree on the last signed head.
    Healthy(SignerState),
    /// The database signed a head the file does not yet record (normal after a kill): see
    /// [`reconcile_ahead`].
    DatabaseAhead {
        signer: SignerState,
        db: Box<TreeState>,
    },
    Broken(ContinuityBreak),
}

/// Classify what a start finds in `dir` and in the database `conn` reads.
pub fn inspect(conn: &Connection, dir: &Path) -> Result<Inspection, CycleError> {
    let db = read_state(conn)?;
    Ok(match (signer_state::read(dir), db) {
        (ReadOutcome::Absent, None) => Inspection::Dormant,
        (ReadOutcome::Absent, Some(db)) if db.signed_size.is_none() => Inspection::Interrupted {
            log_id: db.log_id,
            marker_durable: false,
        },
        (ReadOutcome::Absent, Some(_)) => broken(
            BreakCase::SignerAbsent,
            "the signer state file is missing although the database signed a head",
        ),
        (ReadOutcome::Torn(why), _) => broken(
            BreakCase::SignerTorn,
            format!("the signer state file is torn ({why})"),
        ),
        (ReadOutcome::Corrupt(why), _) => broken(
            BreakCase::SignerCorrupt,
            format!("the signer state file is corrupt: {why}"),
        ),
        (ReadOutcome::State(signer), db) => match (signer.phase, db) {
            (Phase::Bootstrap, None) => Inspection::Interrupted {
                log_id: signer.log_id,
                marker_durable: true,
            },
            (Phase::Bootstrap, Some(db))
                if db.log_id == signer.log_id && db.signed_size.is_some() =>
            {
                Inspection::DatabaseAhead {
                    signer,
                    db: Box::new(db),
                }
            }
            // A store that signed no head is half built: it is rebuilt (or continued) under the
            // recorded id.
            (Phase::Bootstrap, Some(db)) if db.signed_size.is_none() => Inspection::Interrupted {
                log_id: signer.log_id,
                marker_durable: true,
            },
            // The database signed heads under another id than the marker's. That is a
            // `new-origin` that was killed only when it kept the old state first: the retired
            // copy of the database's id exists. Anything else (a marker from an early backup, or
            // from another home) must not make the Host drop a signed store and sign a second
            // history under the origin (E36-REQ-143, -144).
            (Phase::Bootstrap, Some(db)) => {
                // The database's id was retired, and the marker's was not: a marker of an id that
                // was itself retired is an old one, restored beside an older database.
                let retired = |id: &[u8; 16]| dir.join(signer_state::retired_name(id)).is_file();
                if retired(&db.log_id) && !retired(&signer.log_id) {
                    Inspection::Interrupted {
                        log_id: signer.log_id,
                        marker_durable: true,
                    }
                } else {
                    broken(
                        BreakCase::LogIdMismatch,
                        "the database signed heads under another log id than the bootstrap marker \
                         and no `new-origin` retired that id; run `maosctl audit new-origin` to \
                         end continuity on purpose",
                    )
                }
            }
            (Phase::Active, None) => broken(
                BreakCase::StateAbsent,
                "the tree store is gone while the signer state is active (never a re-backfill)",
            ),
            (Phase::Active, Some(db)) => compare_active(signer, db),
        },
    })
}

fn compare_active(signer: SignerState, db: TreeState) -> Inspection {
    let Some(last) = signer.last.clone() else {
        return broken(
            BreakCase::SignerCorrupt,
            "an active signer state holds no head",
        );
    };
    if db.log_id != signer.log_id {
        return broken(
            BreakCase::LogIdMismatch,
            "the database carries another log id than the signer state",
        );
    }
    match (db.signed_size, db.signed_root) {
        (Some(size), Some(root)) if size == last.size => {
            if root == last.root {
                Inspection::Healthy(signer)
            } else {
                broken(
                    BreakCase::SameSizeOtherRoot,
                    format!("size {size} has another root in the database than the signer signed"),
                )
            }
        }
        (Some(size), _) if size > last.size => Inspection::DatabaseAhead {
            signer,
            db: Box::new(db),
        },
        (Some(size), _) => broken(
            BreakCase::SignerAhead,
            format!(
                "the database signed up to size {size}, the signer up to {}",
                last.size
            ),
        ),
        (None, _) => broken(
            BreakCase::SignerAhead,
            format!(
                "the database holds no signed head, the signer signed size {}",
                last.size
            ),
        ),
    }
}

fn proof_error(error: ProofError<CycleError>) -> CycleError {
    match error {
        ProofError::Source(error) => error,
        ProofError::Range => CycleError::Corrupt("a proof was asked for outside the tree".into()),
    }
}

fn frontier_error(error: FrontierAtError<CycleError>) -> CycleError {
    match error {
        FrontierAtError::Source(error) => error,
        FrontierAtError::Frontier(error) => CycleError::Corrupt(error.to_string()),
    }
}

/// The frontier of the tree of the first `size` leaves, recomputed from stored blocks and from
/// leaf hashes `leaves` supplies (rows, salts and commitments).
pub fn recompute_frontier(
    conn: &Connection,
    leaves: &dyn LeafSource,
    size: u64,
) -> Result<crate::tree::Frontier, CycleError> {
    frontier_at(&StoreNodes { conn, leaves }, size).map_err(frontier_error)
}

/// Settle a database that is ahead of the signer file: recompute the frontier at the database's
/// signed size, require it to equal `signed_root` and the stored `signed_frontier` and to extend
/// the signer's head, and return the state the file must be advanced to (phase `active`).
/// `Ok(Err(..))` is a break, not an error: the database does not reproduce its own head.
pub fn reconcile_ahead(
    conn: &Connection,
    signer: &SignerState,
    db: &TreeState,
    leaves: &dyn LeafSource,
) -> Result<Result<SignerState, ContinuityBreak>, CycleError> {
    let (Some(size), Some(root), Some(stored)) =
        (db.signed_size, db.signed_root, db.signed_frontier.as_ref())
    else {
        return Err(CycleError::Corrupt(
            "a database ahead of the signer holds no signed head".into(),
        ));
    };
    let not_an_extension = |detail: &str| {
        Ok(Err(ContinuityBreak {
            case: BreakCase::NotAnExtension,
            detail: detail.to_owned(),
        }))
    };
    let source = StoreNodes { conn, leaves };
    let frontier = frontier_at(&source, size).map_err(frontier_error)?;
    if frontier.root() != root || frontier.to_bytes() != stored.to_bytes() {
        return not_an_extension(
            "the tree at the database's signed size does not reproduce its signed root",
        );
    }
    if let Some(last) = &signer.last {
        let proof = consistency_proof(&source, last.size, size).map_err(proof_error)?;
        if !verify_consistency(last.size, size, &last.root, &root, &proof) {
            return not_an_extension("the database's head does not extend the signer's last head");
        }
    }
    let mut next = signer.clone();
    next.phase = Phase::Active;
    next.last = Some(Head {
        size,
        root,
        frontier: frontier.to_bytes(),
    });
    Ok(Ok(next))
}
