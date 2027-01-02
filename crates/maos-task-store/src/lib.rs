#![forbid(unsafe_code)]

//! `maos-task-store` — the sealed standalone store a directed task and its replay identity commit into together
//! (Epic 43, story 43.2; AD-8, AD-9).
//!
//! The store is a SQLite file of its own, outside the Transparency Log and outside the kernel, and it is never one
//! transaction with the log. A task is accepted by one `BEGIN IMMEDIATE` transaction that writes the sealed task, its
//! per-task data key, the scoped key mapping, the request fingerprint, the operation id and the ledger row, and the
//! caller learns the task id only after that commit and its durability check (log before deliver, I2: the log's
//! acceptance row comes later and never before this commit).
//!
//! * **Opener** ([`TaskStore::open`]): WAL, `synchronous=FULL` read back, mode 0600, one writer, a lifetime `flock`.
//! * **Fence** ([`fence`] helpers): after a failed commit, fsync, directory sync or `synchronous` check, a durable
//!   file makes every later open refuse (`task_store_fenced`) until an operator clears it.
//! * **Sealing** ([`seal`]): request text and results are sealed with `maos_secrets::seal_at_rest_bound`, one data
//!   key per task, task id, kind and schema version bound as associated data. No healthy key means no accept.
//! * **Custody** ([`custody`]): where the master key lives on a Host with no KMS, and what that protects.
//! * **Crash points**: under the cargo feature `crash-points` the crate declares `task_store.accept.before_commit`
//!   (kill) and `task_store.commit.sync_fault` (fault). Without the feature no crash-point symbol exists.
//!
//! The Host does not call this crate until story 43.3.

#[cfg(all(feature = "crash-points", not(debug_assertions)))]
compile_error!(
    "crash-points is for the debug builds of the crash harness and MUST NOT ship in release builds"
);

mod accept;
mod annotations;
mod attempts;
pub mod clock;
#[cfg(any(feature = "crash-points", test))]
pub mod crash;
pub mod custody;
mod durability;
pub mod erase;
pub mod error;
mod fence;
mod fs;
pub mod generation;
mod intake;
mod keys;
mod log_markers;
pub mod model;
pub mod restore;
pub mod schema;
pub mod seal;
mod store;
pub mod trace;
mod view;

#[cfg(test)]
mod tests;

pub use annotations::{Annotated, UnloggedResolution};
pub use attempts::Attempt;
pub use clock::{Clock, SystemClock};
pub use custody::{local_custody, LocalCustody, MASTER_KEY_FILE};
pub use error::StoreError;
pub use fence::{clear_fence, read_fence_reason};
pub use intake::{decide, Ended, Evidence, Imported, LegacyTask, Proposal, SealedOutcome};
pub use keys::Scope;
pub use model::{
    is_failure_reason, is_settled_word, AcceptRequest, Acceptance, LedgerRow, Limits, ScopedKey,
    StoredState, TaskView, FAILED_WORD_REASONS, FAILURE_REASONS, HALT_RESOLUTIONS,
    REJECTED_WORD_REASONS, UNMAPPED_WORDS,
};
pub use seal::{Kind, SealKeys, SEAL_VERSION};
pub use store::{StoreConfig, TaskStore, DB_FILE};

/// Directory of the store under the MAOS home.
pub const STORE_DIR: &str = "tasks";
/// Directory of the local master key under the MAOS home (beside the encrypted-file secret store's `secrets`).
pub const KEY_DIR: &str = "secrets";
