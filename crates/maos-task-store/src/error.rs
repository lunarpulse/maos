//! Typed failures of the store and the stable code each carries.
//!
//! Every code that begins with a registered family prefix (`task_store_`, `task_seal_`) is listed by its
//! control row in `docs/controls/failure-modes.toml`; `cargo xtask check-failure-modes` fails on one that is not.

// maos-control: task_store_write
// maos-control: task_seal

/// Why the store refused. A refusal never leaves a partial row: the accept transaction is all or nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    /// A fence is raised: a commit, an fsync, a directory sync or the `synchronous` check failed, so what
    /// reached the disk is not known. Nothing is accepted until an operator clears the fence and the store
    /// is opened again.
    #[error("the task store is fenced: {reason}")]
    Fenced { reason: String },
    /// Another opener holds the store's lifetime lock.
    #[error("another opener holds the task store")]
    Locked,
    /// The store cannot be read or written (an unreadable file, a wrong mode, a newer schema, a database error).
    /// Absence is never inferred from this.
    #[error("the task store is unavailable: {0}")]
    Unavailable(String),
    /// The store is at `max_store_bytes` or the disk is full. Nothing is evicted.
    #[error("the task store is full")]
    Full,
    /// No usable key port: none given, unhealthy, or the key is unreadable. No row was written.
    #[error("task sealing is unavailable: {0}")]
    SealUnavailable(String),
    /// A sealed value did not open under the associated data of its row (a ciphertext copied elsewhere, or damage).
    #[error("a sealed task value did not open: {0}")]
    SealInvalid(String),
    /// The store and the log, or the store and its marker or key, were not restored together (story 43.11).
    #[error("the task store is out of step: {0}")]
    OutOfStep(String),
    /// The scoped key is known and names a request with another fingerprint.
    #[error("the scoped key belongs to a different request")]
    KeyConflict,
    /// The scoped key was erased and its tombstone has not expired; the key cannot start a task yet.
    #[error("the scoped key was erased and cannot be used until {until_ns}")]
    KeyErased { until_ns: i64 },
    /// A non-terminal count reached its bound. `scope` is `spirit`, `host`, or `a2a_`/`mcp_` with `spirit`, `peer` or `host`.
    #[error("the {scope} quota of {limit} tasks is reached")]
    QuotaExceeded { scope: &'static str, limit: u64 },
}

impl StoreError {
    /// The stable code carried to callers and to the failure-mode table.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Fenced { .. } => "task_store_fenced",
            Self::Locked => "task_store_locked",
            Self::Unavailable(_) => "task_store_unavailable",
            Self::Full => "task_store_full",
            Self::SealUnavailable(_) => "task_seal_unavailable",
            Self::SealInvalid(_) => "task_seal_invalid",
            // maos-control: task_restore_check
            Self::OutOfStep(_) => "task_store_out_of_step",
            Self::KeyConflict => "key_conflict",
            Self::KeyErased { .. } => "task_store_key_erased",
            Self::QuotaExceeded { .. } => "task_store_quota",
        }
    }
}

/// A database error: a full disk (or the page cap) is [`StoreError::Full`], anything else [`StoreError::Unavailable`].
pub(crate) fn db(error: rusqlite::Error) -> StoreError {
    if is_disk_full(&error) {
        StoreError::Full
    } else {
        StoreError::Unavailable(error.to_string())
    }
}

/// SQLite reports a full disk and the page cap alike as `SQLITE_FULL`.
pub(crate) fn is_disk_full(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(failure, _) if failure.code == rusqlite::ErrorCode::DiskFull
    )
}

pub(crate) fn io(context: &str, error: &std::io::Error) -> StoreError {
    StoreError::Unavailable(format!("{context}: {error}"))
}
