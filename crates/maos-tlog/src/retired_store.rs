//! What `new-origin` keeps of the origin it ends (`retention.kept_forever`).
//!
//! Rebuilding the tree store drops every evidence table. The tables whose content is evidence an
//! auditor may still hold a head against (the nodes, the expiry receipts and ranges, the other
//! receipts, the signed and abandoned heads, and the state row) are copied first to
//! `tlog-store.retired-<log_id>.sqlite` beside the retired signer state. Salts and shred rows are
//! not kept: the new origin's backfill salts the rows again.
//!
//! The copy is made in a file of its own that is renamed into place after it is durable, so a kill
//! leaves either no sidecar or a whole one, and a second run finds the whole one and keeps it.

use std::fs::File;
use std::path::{Path, PathBuf};

use rusqlite::types::Value;
use rusqlite::{params_from_iter, Connection, OptionalExtension};

use crate::error::CycleError;
use crate::log_connection::{open_log_connection, LogRole};
use crate::receipt::hex;

/// The tables copied, in the order they are copied.
pub const KEPT_TABLES: [&str; 6] = [
    "tlog_state",
    "tlog_node",
    "tlog_checkpoint",
    "tlog_checkpoint_abandoned",
    "tlog_receipt",
    "tlog_expired",
];

/// The file name of the retired store of the origin `log_id`.
pub fn retired_store_name(log_id: &[u8; 16]) -> String {
    format!("tlog-store.retired-{}.sqlite", hex(log_id))
}

fn io(error: std::io::Error) -> CycleError {
    CycleError::Host(format!("retired tree store: {error}"))
}

/// Copy the kept tables of `conn` to the retired store of `log_id` in `dir`, durably, before the
/// caller drops them. Nothing is copied when the file is already there.
pub fn keep_retired_store(
    conn: &Connection,
    dir: &Path,
    log_id: &[u8; 16],
) -> Result<PathBuf, CycleError> {
    // A sidecar of this id that is already there is kept only when it holds what the live store
    // holds now (a `new-origin` killed after its rename leaves one, and the Host may have signed
    // for months since); otherwise the copy goes to the next free name.
    let live = state_key(conn)?;
    let mut name = retired_store_name(log_id);
    let mut attempt = 1;
    let target = loop {
        let candidate = dir.join(&name);
        if !candidate.is_file() {
            break candidate;
        }
        if open_log_connection(&candidate, LogRole::ReadOnly)
            .ok()
            .and_then(|kept| state_key(&kept).ok())
            == Some(live.clone())
        {
            return Ok(candidate);
        }
        attempt += 1;
        name = format!(
            "{}.{attempt}.sqlite",
            retired_store_name(log_id).trim_end_matches(".sqlite")
        );
    };
    let partial = dir.join(format!("{name}.partial"));
    for stale in [
        partial.clone(),
        dir.join(format!("{}-wal", partial.display())),
    ] {
        match std::fs::remove_file(&stale) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(io(error)),
        }
    }
    {
        let mut copy = open_log_connection(&partial, LogRole::Staged)?;
        copy.execute_batch("PRAGMA synchronous = FULL;")?;
        let tx = copy.transaction()?;
        for table in KEPT_TABLES {
            let sql: Option<String> = conn
                .query_row(
                    "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [table],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(sql) = sql else { continue };
            tx.execute_batch(&sql)?;
            copy_rows(conn, &tx, table)?;
        }
        tx.commit()?;
    }
    File::open(&partial)
        .and_then(|f| f.sync_all())
        .map_err(io)?;
    std::fs::rename(&partial, &target).map_err(io)?;
    File::open(dir).and_then(|d| d.sync_all()).map_err(io)?;
    Ok(target)
}

/// What identifies the store a sidecar was copied from: its signed head and leaf count.
type StateKey = (Option<i64>, Option<Vec<u8>>, i64);

fn state_key(conn: &Connection) -> Result<Option<StateKey>, CycleError> {
    Ok(conn
        .query_row(
            "SELECT signed_size, signed_root, leaf_count FROM tlog_state",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?)
}

fn copy_rows(from: &Connection, to: &Connection, table: &str) -> Result<(), CycleError> {
    let mut select = from.prepare(&format!("SELECT * FROM {table}"))?;
    let columns = select.column_count();
    let marks = vec!["?"; columns].join(",");
    let mut insert = to.prepare(&format!("INSERT INTO {table} VALUES ({marks})"))?;
    let mut rows = select.query([])?;
    while let Some(row) = rows.next()? {
        let values = (0..columns)
            .map(|i| row.get::<_, Value>(i))
            .collect::<Result<Vec<_>, _>>()?;
        insert.execute(params_from_iter(values))?;
    }
    Ok(())
}
