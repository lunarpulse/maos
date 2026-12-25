//! The one error type of the cycle, the state accessors and the host seam.

use std::fmt;

use crate::leaf::LeafError;
use crate::note::NoteError;

/// Why a cycle step, a head publication or a state read failed.
#[derive(Debug)]
pub enum CycleError {
    /// A SQLite statement on the log database failed.
    Sqlite(rusqlite::Error),
    /// The host's raw reader or connection access failed.
    Host(String),
    /// The signer refused or failed.
    Signer(String),
    /// `tlog_state` does not exist or has no row: the store was never activated.
    StateAbsent,
    /// A stored value breaks an invariant of the store (a frontier of the wrong length, a
    /// negative count). The store is not trusted.
    Corrupt(String),
    /// The raw window handed back by the host breaks the sequence rules.
    Window(String),
    /// A row cannot be encoded as a leaf.
    Leaf(LeafError),
    /// The note cannot be assembled.
    Note(NoteError),
    /// Signing would not extend the last signed head (`signer_state.rule_sign_only_an_extension`:
    /// the leaf count is below the signed size, or equal to it with another root), or the state
    /// moved while a head was being signed. Nothing was stored.
    Continuity(String),
    /// The head is stored (the checkpoint transaction committed) but the signer refused to write
    /// its state file. The head must not be signed again; retry `Signer::persist_state` with
    /// `head` and the store's `signed_frontier`.
    SignerStatePending {
        head: crate::cycle::PublishedHead,
        message: String,
    },
}

impl fmt::Display for CycleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(e) => write!(f, "log database: {e}"),
            Self::Host(m) => write!(f, "cycle host: {m}"),
            Self::Signer(m) => write!(f, "signer: {m}"),
            Self::StateAbsent => f.write_str("the tree store has no tlog_state row"),
            Self::Corrupt(m) => write!(f, "tree store is corrupt: {m}"),
            Self::Window(m) => write!(f, "raw window: {m}"),
            Self::Leaf(e) => write!(f, "leaf: {e}"),
            Self::Note(e) => write!(f, "note: {e}"),
            Self::Continuity(m) => write!(f, "checkpoint continuity: {m}"),
            Self::SignerStatePending { head, message } => write!(
                f,
                "head of size {} is stored but the signer state was not written: {message}",
                head.size
            ),
        }
    }
}

impl std::error::Error for CycleError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Sqlite(e) => Some(e),
            Self::Leaf(e) => Some(e),
            Self::Note(e) => Some(e),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for CycleError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Sqlite(e)
    }
}

impl From<LeafError> for CycleError {
    fn from(e: LeafError) -> Self {
        Self::Leaf(e)
    }
}

impl From<NoteError> for CycleError {
    fn from(e: NoteError) -> Self {
        Self::Note(e)
    }
}
