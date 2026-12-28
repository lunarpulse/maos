//! Story 43.11 — the facts of one store generation, for the manifest a quiesced backup writes and a restore checks,
//! and the copy of the store itself. The caller holds the store's lifetime lock, so nothing writes during the copy.

use std::io::Write as _;
use std::path::Path;

use crate::error::{db, StoreError};
use crate::store::{TaskStore, DB_FILE, MARKER_FILE};

/// What identifies one state of a store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Generation {
    pub store_id: String,
    /// The newest commit sequence in the ledger.
    pub commit_seq: i64,
    /// SHA-256 over the ledger rows and the pruned summary.
    pub ledger_digest: String,
    /// The custody the store was sealed under: `local:<digest prefix>` or `kms:<kind>`.
    pub seal_key_id: String,
}

/// SHA-256 of `parts`, each prefixed by its length, as hex.
#[must_use]
pub fn digest_parts<'a>(parts: impl IntoIterator<Item = &'a [u8]>) -> String {
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    for part in parts {
        hash.update(&(part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    hex::encode(hash.finish())
}

impl TaskStore {
    /// The generation this store is at.
    ///
    /// # Errors
    /// The store cannot be read.
    pub fn generation(&self) -> Result<Generation, StoreError> {
        let ledger = self.ledger()?;
        let conn = self.lock();
        let (store_id, seal_key_id): (String, String) = conn
            .query_row(
                "SELECT store_id, seal_key_id FROM meta WHERE singleton = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(db)?;
        let summary: Vec<u8> = conn
            .query_row(
                "SELECT digest FROM ledger_summary WHERE singleton = 1",
                [],
                |row| row.get(0),
            )
            .map_err(db)?;
        let mut facts = summary;
        for row in &ledger {
            facts.extend_from_slice(
                digest_parts([
                    row.task_id.as_bytes(),
                    &row.commit_seq.to_le_bytes(),
                    row.terminal_code.as_deref().unwrap_or_default().as_bytes(),
                    &[u8::from(row.erased)],
                ])
                .as_bytes(),
            );
        }
        Ok(Generation {
            store_id,
            commit_seq: ledger.iter().map(|row| row.commit_seq).max().unwrap_or(0),
            ledger_digest: digest_parts([facts.as_slice()]),
            seal_key_id,
        })
    }

    /// Copy the database and the sidecar marker to `database` and `marker`, which must not exist.
    ///
    /// # Errors
    /// The write-ahead log cannot be folded into the database, or a file cannot be written.
    pub fn copy_to(&self, database: &Path, marker: &Path) -> Result<(), StoreError> {
        // Everything committed is in the database file once the log is truncated, and no writer runs.
        self.truncate_wal()?;
        for (name, target) in [(DB_FILE, database), (MARKER_FILE, marker)] {
            copy_new(&self.dir().join(name), target)?;
        }
        Ok(())
    }
}

/// Put a backed-up database and marker into the empty store directory `dir`.
///
/// # Errors
/// `dir` already holds a store or a marker, or a file cannot be written.
pub fn restore_into(dir: &Path, database: &Path, marker: &Path) -> Result<(), StoreError> {
    crate::fs::private_dir(dir).map_err(|error| StoreError::Unavailable(error.to_string()))?;
    copy_new(database, &dir.join(DB_FILE))?;
    copy_new(marker, &dir.join(MARKER_FILE))
}

/// Whether `dir` holds a store or a marker.
#[must_use]
pub fn holds_a_store(dir: &Path) -> bool {
    [DB_FILE, MARKER_FILE]
        .iter()
        .any(|name| std::fs::symlink_metadata(dir.join(name)).is_ok())
}

/// The first file in `dir` a restore would overwrite, or that SQLite would replay over the restored database (a
/// write-ahead log or journal left by a killed Host).
#[must_use]
pub fn in_the_way(dir: &Path) -> Option<std::path::PathBuf> {
    ["", "-wal", "-shm", "-journal"]
        .iter()
        .map(|suffix| dir.join(format!("{DB_FILE}{suffix}")))
        .chain(std::iter::once(dir.join(MARKER_FILE)))
        .find(|path| std::fs::symlink_metadata(path).is_ok())
}

/// Copy `from` to a new owner-only file `to`, durably.
fn copy_new(from: &Path, to: &Path) -> Result<(), StoreError> {
    let failed = |error: std::io::Error| {
        StoreError::Unavailable(format!("{} to {}: {error}", from.display(), to.display()))
    };
    let bytes = std::fs::read(from).map_err(failed)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(to).map_err(failed)?;
    file.write_all(&bytes)
        .and_then(|()| file.sync_all())
        .map_err(failed)
}
