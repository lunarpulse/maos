//! E36-REQ-164 at the rotation trigger: the evidence tables of the tree store are in the log file
//! but are not log, so the byte trigger must not count them. The counter itself is
//! `maos_tlog::counted_used_bytes`; these tests pin that `rotation_due` uses it.

use maos_iac::adapter::transparency_log::TransparencyLogAdapter;
use rusqlite::Connection;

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
    assert_eq!(
        adapter.rotation_due(Some(LIMIT), None, 0).unwrap(),
        Some(i64::MAX)
    );
    assert_eq!(adapter.rotation_due(Some(u64::MAX), None, 0).unwrap(), None);
}

#[test]
fn a_state_table_with_no_row_or_a_null_counter_counts_as_zero() {
    let dir = tempfile::tempdir().unwrap();
    let (adapter, side) = live_log(dir.path());
    side.execute_batch(STORE_DDL).unwrap();
    fill(&side, "tlog_salt", 60_000);
    side.execute_batch("UPDATE tlog_state SET store_bytes = NULL")
        .unwrap();
    assert_eq!(
        adapter.rotation_due(Some(LIMIT), None, 0).unwrap(),
        Some(i64::MAX)
    );
    side.execute_batch("DELETE FROM tlog_state").unwrap();
    assert_eq!(
        adapter.rotation_due(Some(LIMIT), None, 0).unwrap(),
        Some(i64::MAX)
    );
}
