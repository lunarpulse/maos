#![forbid(unsafe_code)]

//! `maos-tlog` — the evidence tree of the transparency log (Epic 36, story 36.2-A).
//!
//! * [`leaf`], [`value`]: leaf bytes and the 32-byte payload commitment (`MAOSROW1`, `MAOSGAP1`,
//!   REAL as its IEEE-754 bit pattern, the commitment as raw bytes).
//! * [`tree`], [`proof`]: RFC 6962 hashing, the frontier, completed 1,024-leaf nodes, RFC 9162
//!   inclusion and consistency proofs.
//! * [`note`], [`signer`]: the checkpoint note and the signer trait the Host installs.
//! * [`schema`], [`state`]: the tree-store tables, `tlog_state` and the rotation byte counter.
//! * [`cycle`], [`window`], [`pace`]: the targeted cycle, the raw window it consumes and the pace
//!   rule with its injected clock.
//!
//! **Dormant.** Nothing in the workspace calls this crate from production code until story
//! 36.2-D: no table is created, no task runs, no head is signed. The crate never opens a
//! database on its own, never touches the append path and never sees a private key; the cycle
//! never hashes or signs while it holds the log mutex or a write transaction.

#[cfg(feature = "store")]
pub mod cycle;
#[cfg(feature = "store")]
pub mod error;
pub mod leaf;
pub mod note;
#[cfg(feature = "store")]
pub mod pace;
pub mod proof;
#[cfg(feature = "store")]
pub mod schema;
pub mod signer;
#[cfg(feature = "store")]
pub mod state;
#[cfg(feature = "store")]
pub mod store;
pub mod tree;
pub mod value;
#[cfg(feature = "store")]
pub mod window;

#[cfg(feature = "store")]
pub use cycle::{CycleHost, CycleReport, Cycler, OsSalts, PublishedHead, SaltSource, Stop};
#[cfg(feature = "store")]
pub use error::CycleError;
pub use leaf::{ClearColumns, CommittedColumns, Gap, GapReason, LeafError, RawRow, Salt};
pub use note::{assemble_note, key_hint, note_text, origin_of, NoteError};
#[cfg(feature = "store")]
pub use pace::{
    Clock, Mode, SystemClock, ATTEMPTS_PER_TICK, BACKFILL_HEAD_EVERY_WINDOWS, BACKFILL_WINDOW_GAP,
    STEADY_WINDOW_GAP, WINDOW_ROWS,
};
pub use proof::{
    consistency_proof, inclusion_proof, verify_consistency, verify_inclusion, LeafHashes,
    NodeSource, ProofError,
};
#[cfg(feature = "store")]
pub use schema::{counted_used_bytes, create_tables, TABLES};
pub use signer::{KeySignature, Purpose, SignedHead, Signer};
#[cfg(feature = "store")]
pub use state::{insert_state, mark_backfill_done, read_state, TreeState};
#[cfg(feature = "store")]
pub use store::{
    bump_mutation_epoch, bump_registry_generation, charge_row, leaf_kind, locate, release_row,
    rewind, row_cost, LeafKind, LeafSource, Located, StoreNodes, SHRED_ROW_BYTES,
    UNRECEIPTED_ROW_BYTES,
};
pub use tree::{
    aligned_decomposition, empty_root, hash_leaf_data, hash_node, AlignedNode, CompletedNode,
    Frontier, Hash,
};
pub use value::Value;
#[cfg(feature = "store")]
pub use window::{ExpiredRange, RawWindow};

#[cfg(all(feature = "store", any(test, feature = "test-kit")))]
pub mod testkit;
#[cfg(all(test, feature = "store"))]
mod tests;
