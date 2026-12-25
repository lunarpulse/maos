//! What the store checks after a commit before it lets the caller see the result.
//!
//! With `journal_mode=WAL` and `synchronous=FULL`, SQLite syncs the log inside every commit and reports a failed
//! sync as a failed commit, which the store fences. The store does not rely on the setting silently: it reads
//! `PRAGMA synchronous` back when a connection is prepared and again after every commit, and anything but FULL is
//! a fence (the commit may not have reached the disk), never a success. It opens no file to do so: a second sync
//! by path would add no detection and could fail on a descriptor shortage after a commit that already succeeded.

use rusqlite::Connection;

/// `PRAGMA synchronous` must read FULL (2): in WAL mode only then does every commit sync the log.
///
/// # Errors
/// The pragma could not be read, or reads another level.
pub(crate) fn synchronous_is_full(conn: &Connection) -> std::io::Result<()> {
    let level: i64 = conn
        .query_row("PRAGMA synchronous", [], |row| row.get(0))
        .map_err(|error| {
            std::io::Error::other(format!("reading PRAGMA synchronous failed: {error}"))
        })?;
    if level == 2 {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "PRAGMA synchronous reads {level}, not 2 (FULL)"
        )))
    }
}
