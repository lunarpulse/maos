//! The evidence-store byte counter (E36 C-2, E36-REQ-164).
//!
//! The rotation byte trigger compares the live file's used bytes with a limit. The evidence tree store
//! (`tlog_salt`, `tlog_shred`, `tlog_node`, `tlog_checkpoint`, `tlog_receipt`, `tlog_op` and the rest)
//! lives in the same file but is not log: it grows with every row and never moves out in a rotation,
//! so counting it would make rotation fire for ever without freeing anything. `tlog_state.store_bytes`
//! holds the bytes of all evidence tables, and [`live_bytes_outside_store`] takes them off the used
//! bytes before the trigger compares.
//!
//! The counter is a running total kept in the same transaction as the evidence write it describes
//! ([`charge_row`], [`release_row`]); a row costs its column bytes plus [`ROW_OVERHEAD_BYTES`].
//!
//! **Dormant.** No evidence table exists until story 36.2-D activates the store, so
//! [`evidence_store_bytes`] reads zero and `rotation_due` behaves exactly as before. Nothing calls
//! the two writers yet; the stories that write evidence rows do.

use rusqlite::{Connection, OptionalExtension};

use super::AuditError;

/// Bytes charged per evidence row on top of its column bytes: the cell header, the rowid and the
/// index entry that SQLite adds around the payload.
pub const ROW_OVERHEAD_BYTES: u64 = 48;

/// The bytes of every evidence table, or zero while the store does not exist (no `tlog_state` table
/// or no row in it, or a NULL counter).
pub fn evidence_store_bytes(conn: &Connection) -> Result<u64, AuditError> {
    let present: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM main.sqlite_master WHERE type = 'table' AND name = 'tlog_state')",
            [],
            |row| row.get(0),
        )
        .map_err(AuditError::SqliteRead)?;
    if !present {
        return Ok(0);
    }
    let bytes: Option<Option<i64>> = conn
        .query_row(
            "SELECT store_bytes FROM main.tlog_state WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(AuditError::SqliteRead)?;
    Ok(bytes.flatten().unwrap_or(0).max(0) as u64)
}

/// The used bytes that count toward the rotation trigger: `used` less the evidence store, never below
/// zero (a counter can run ahead of the page count between a delete and the next free-list update).
pub fn live_bytes_outside_store(used: u64, store_bytes: u64) -> u64 {
    used.saturating_sub(store_bytes)
}

/// Cost of one evidence row with `column_bytes` of column data.
pub fn row_cost(column_bytes: u64) -> u64 {
    column_bytes.saturating_add(ROW_OVERHEAD_BYTES)
}

/// Adds one row's cost to the counter. Call it inside the transaction that inserts the row.
pub fn charge_row(conn: &Connection, column_bytes: u64) -> Result<(), AuditError> {
    adjust(conn, i64::try_from(row_cost(column_bytes)).unwrap_or(i64::MAX))
}

/// Takes one row's cost off the counter, stopping at zero. Call it inside the transaction that
/// deletes the row.
pub fn release_row(conn: &Connection, column_bytes: u64) -> Result<(), AuditError> {
    adjust(
        conn,
        i64::try_from(row_cost(column_bytes)).map_or(i64::MIN, |cost| -cost),
    )
}

fn adjust(conn: &Connection, delta: i64) -> Result<(), AuditError> {
    let changed = conn
        .execute(
            "UPDATE main.tlog_state SET store_bytes = max(0, coalesce(store_bytes, 0) + ?1) WHERE id = 1",
            [delta],
        )
        .map_err(AuditError::SqliteWriteFatal)?;
    if changed == 1 {
        Ok(())
    } else {
        // A charge with no counter row would silently put the evidence back into the trigger.
        Err(AuditError::SqliteWriteFatal(
            rusqlite::Error::StatementChangedRows(changed),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::super::TransparencyLogAdapter;
    use super::*;

    /// The `tlog_state` and `tlog_salt` definitions of contract `tree_store`, columns as written there.
    const STORE_DDL: &str = "CREATE TABLE tlog_state (id INTEGER PRIMARY KEY CHECK(id=1), log_id BLOB, \
        leafed_through_id INTEGER, leaf_count INTEGER, frontier BLOB, signed_size INTEGER, signed_root BLOB, \
        signed_frontier BLOB, mutation_epoch INTEGER, registry_generation INTEGER, backfill_done INTEGER, \
        backfill_target_id INTEGER, store_bytes INTEGER, failing INTEGER);
        INSERT INTO tlog_state(id, store_bytes) VALUES (1, 0);
        CREATE TABLE tlog_salt (insertion_id INTEGER PRIMARY KEY, salt BLOB NOT NULL);";

    const LIMIT: u64 = 64 * 1024;

    fn fill(conn: &Connection, table: &str, rows: u32) {
        let column = if table == "tlog_salt" {
            "insertion_id, salt"
        } else {
            "id, body"
        };
        conn.execute_batch(&format!(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {rows}) \
             INSERT INTO {table}({column}) SELECT i, randomblob(16) FROM n;"
        ))
        .unwrap();
    }

    fn used_bytes(conn: &Connection) -> u64 {
        let pragma = |name: &str| -> i64 {
            conn.query_row(&format!("PRAGMA {name}"), [], |row| row.get(0))
                .unwrap()
        };
        ((pragma("page_count") - pragma("freelist_count")) * pragma("page_size")) as u64
    }

    fn live_log(dir: &std::path::Path) -> (TransparencyLogAdapter, Connection) {
        let path = dir.join("tl.db");
        let adapter = TransparencyLogAdapter::open(&path, 1).unwrap();
        let side = Connection::open(&path).unwrap();
        (adapter, side)
    }

    #[test]
    fn evidence_tables_do_not_trigger_rotation_and_a_small_tail_above_them_does_not_either() {
        let dir = tempfile::tempdir().unwrap();
        let (adapter, side) = live_log(dir.path());
        side.execute_batch(STORE_DDL).unwrap();
        fill(&side, "tlog_salt", 60_000);
        let used = used_bytes(&side);
        assert!(used > 8 * LIMIT, "the evidence tables must dwarf the limit");

        // Counter not yet charged: the evidence tables count, and rotation fires.
        assert_eq!(
            adapter.rotation_due(Some(LIMIT), None, 0).unwrap(),
            Some(i64::MAX)
        );
        // Counter covering the store, with a small live tail above it: no rotation.
        side.execute(
            "UPDATE tlog_state SET store_bytes = ?1",
            [(used - LIMIT / 4) as i64],
        )
        .unwrap();
        assert_eq!(adapter.rotation_due(Some(LIMIT), None, 0).unwrap(), None);
        // A live tail above the limit still rotates, whatever the store holds.
        side.execute(
            "UPDATE tlog_state SET store_bytes = ?1",
            [(used - 2 * LIMIT) as i64],
        )
        .unwrap();
        assert_eq!(
            adapter.rotation_due(Some(LIMIT), None, 0).unwrap(),
            Some(i64::MAX)
        );
    }

    #[test]
    fn a_counter_larger_than_the_file_never_goes_negative() {
        let dir = tempfile::tempdir().unwrap();
        let (adapter, side) = live_log(dir.path());
        side.execute_batch(STORE_DDL).unwrap();
        side.execute("UPDATE tlog_state SET store_bytes = ?1", [i64::MAX])
            .unwrap();
        assert_eq!(adapter.rotation_due(Some(1), None, 0).unwrap(), None);
    }

    #[test]
    fn without_an_evidence_table_rotation_counts_every_used_byte_as_before() {
        let dir = tempfile::tempdir().unwrap();
        let (adapter, side) = live_log(dir.path());
        side.execute_batch("CREATE TABLE bulk (id INTEGER PRIMARY KEY, body BLOB)")
            .unwrap();
        fill(&side, "bulk", 60_000);
        assert_eq!(evidence_store_bytes(&side).unwrap(), 0);
        assert_eq!(
            adapter.rotation_due(Some(LIMIT), None, 0).unwrap(),
            Some(i64::MAX)
        );
        assert_eq!(
            adapter.rotation_due(Some(u64::MAX), None, 0).unwrap(),
            None
        );
    }

    #[test]
    fn a_state_table_with_no_row_counts_as_zero() {
        let dir = tempfile::tempdir().unwrap();
        let (_adapter, side) = live_log(dir.path());
        side.execute_batch(STORE_DDL).unwrap();
        side.execute_batch("DELETE FROM tlog_state").unwrap();
        assert_eq!(evidence_store_bytes(&side).unwrap(), 0);
    }

    #[test]
    fn rows_are_charged_with_their_overhead_and_released_down_to_zero() {
        let dir = tempfile::tempdir().unwrap();
        let (_adapter, side) = live_log(dir.path());
        side.execute_batch(STORE_DDL).unwrap();
        charge_row(&side, 16).unwrap();
        charge_row(&side, 32).unwrap();
        assert_eq!(
            evidence_store_bytes(&side).unwrap(),
            16 + 32 + 2 * ROW_OVERHEAD_BYTES
        );
        release_row(&side, 16).unwrap();
        assert_eq!(
            evidence_store_bytes(&side).unwrap(),
            32 + ROW_OVERHEAD_BYTES
        );
        release_row(&side, 1_000_000).unwrap();
        assert_eq!(evidence_store_bytes(&side).unwrap(), 0);
    }

    #[test]
    fn charging_with_no_counter_row_is_an_error_not_a_silent_loss() {
        let dir = tempfile::tempdir().unwrap();
        let (_adapter, side) = live_log(dir.path());
        side.execute_batch(STORE_DDL).unwrap();
        side.execute_batch("DELETE FROM tlog_state").unwrap();
        assert!(charge_row(&side, 16).is_err());
    }
}
