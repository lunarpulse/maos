//! The tree-store tables (`tree_store.tables`) and the rotation byte counter.
//!
//! Nothing here runs against a Host's database before story 36.2-D: no production code calls
//! [`create_tables`]. No table holds a task text or a payload (E36-REQ-14): `tlog_salt` holds
//! salts, `tlog_shred` commitments, `tlog_node` and `tlog_checkpoint` hashes and signed notes,
//! `tlog_receipt` the text of signed receipts (hashes and ids), `tlog_op` the replacement bodies
//! of a sealed scrub (tombstones, never the original).

use rusqlite::{Connection, OptionalExtension};

/// Every tree-store table, in creation order.
pub const TABLES: [&str; 11] = [
    "tlog_state",
    "tlog_salt",
    "tlog_shred",
    "tlog_gap",
    "tlog_node",
    "tlog_expired",
    "tlog_checkpoint",
    "tlog_receipt",
    "tlog_checkpoint_abandoned",
    "tlog_unreceipted",
    "tlog_op",
];

/// Overhead counted for every evidence row, on top of its column bytes (`rotation_trigger`).
/// The contract's figure (8); the measured overhead is 1 to 3 bytes, up to 8 for rows inserted out
/// of order (see [`counted_used_bytes`]).
pub const ROW_OVERHEAD_BYTES: i64 = 8;
/// Column bytes of a `tlog_salt` row: the insertion id and the salt.
pub const SALT_ROW_BYTES: i64 = 8 + 16;
/// Column bytes of a `tlog_node` row: the node index and the hash.
pub const NODE_ROW_BYTES: i64 = 8 + 32;
/// Column bytes of a `tlog_gap` row: leaf index, two ids, the reason and the evidence.
pub const GAP_ROW_BYTES: i64 = 8 + 8 + 8 + 8 + 32;
/// Column bytes of a `tlog_checkpoint` row besides the note text: size, root and time.
pub const CHECKPOINT_ROW_BYTES: i64 = 8 + 32 + 8;

/// The DDL, as the contract lists the columns. `IF NOT EXISTS` makes the activation step safe to
/// repeat after a kill.
pub const SCHEMA_SQL: &str = "\
CREATE TABLE IF NOT EXISTS tlog_state (
    id                  INTEGER PRIMARY KEY CHECK (id = 1),
    log_id              BLOB    NOT NULL CHECK (length(log_id) = 16),
    leafed_through_id   INTEGER NOT NULL,
    leaf_count          INTEGER NOT NULL,
    frontier            BLOB    NOT NULL,
    signed_size         INTEGER,
    signed_root         BLOB CHECK (signed_root IS NULL OR length(signed_root) = 32),
    signed_frontier     BLOB,
    mutation_epoch      INTEGER NOT NULL,
    registry_generation INTEGER NOT NULL,
    backfill_done       INTEGER NOT NULL,
    backfill_target_id  INTEGER NOT NULL,
    store_bytes         INTEGER NOT NULL,
    failing             INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS tlog_salt (
    insertion_id INTEGER PRIMARY KEY,
    salt         BLOB NOT NULL CHECK (length(salt) = 16)
);
CREATE TABLE IF NOT EXISTS tlog_shred (
    insertion_id       INTEGER PRIMARY KEY,
    payload_commitment BLOB    NOT NULL CHECK (length(payload_commitment) = 32),
    shredded_at_ns     INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS tlog_gap (
    leaf_index INTEGER PRIMARY KEY,
    after_id   INTEGER,
    last_id    INTEGER,
    reason     INTEGER,
    evidence   BLOB CHECK (evidence IS NULL OR length(evidence) = 32)
);
CREATE TABLE IF NOT EXISTS tlog_node (
    node_index INTEGER PRIMARY KEY,
    hash       BLOB NOT NULL CHECK (length(hash) = 32)
);
CREATE TABLE IF NOT EXISTS tlog_expired (
    seq        INTEGER PRIMARY KEY,
    leaf_index INTEGER,
    leaf_count INTEGER,
    first_id   INTEGER,
    last_id    INTEGER,
    after_id   INTEGER,
    nodes      BLOB,
    tiles      BLOB,
    receipt    BLOB,
    state      TEXT CHECK (state IN ('prepared', 'receipted', 'unlinking', 'done'))
);
CREATE TABLE IF NOT EXISTS tlog_checkpoint (
    size         INTEGER PRIMARY KEY,
    root         BLOB CHECK (root IS NULL OR length(root) = 32),
    note         TEXT,
    signed_at_ns INTEGER
);
CREATE TABLE IF NOT EXISTS tlog_receipt (
    kind TEXT,
    key  INTEGER,
    seq  INTEGER,
    body TEXT,
    PRIMARY KEY (kind, key, seq)
);
CREATE TABLE IF NOT EXISTS tlog_checkpoint_abandoned (
    size               INTEGER PRIMARY KEY,
    root               BLOB CHECK (root IS NULL OR length(root) = 32),
    note               TEXT,
    signed_at_ns       INTEGER,
    abandoned_at_ns    INTEGER,
    resume_receipt_seq INTEGER
);
CREATE TABLE IF NOT EXISTS tlog_unreceipted (
    insertion_id  INTEGER PRIMARY KEY,
    scrubbed_at_ns INTEGER
);
CREATE TABLE IF NOT EXISTS tlog_op (
    op_id               INTEGER PRIMARY KEY,
    kind                TEXT,
    seq                 INTEGER,
    first_id            INTEGER,
    last_id             INTEGER,
    phase               TEXT,
    intent_id           BLOB,
    replacements        BLOB,
    staged_names        TEXT,
    new_file_sha256     BLOB,
    new_manifest_sha256 BLOB,
    started_ns          INTEGER
);
";

/// Create every tree-store table. Called by activation (story 36.2-D), never by a running Host
/// before it.
pub fn create_tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(SCHEMA_SQL)
}

/// Bytes of the log database the rotation byte trigger counts: used pages (pages minus the free
/// list) minus `tlog_state.store_bytes`, the counter of every evidence table kept in the same
/// transactions that change them. A database without a tree store counts all used pages, as
/// before. A large store, or a million scrubbed rows, does not move the result; a small live
/// tail above a large store does not rotate.
///
/// Disclosure (E36-REQ-164): `store_bytes` is an estimate, not a page count. It adds the column
/// bytes of each evidence row and [`ROW_OVERHEAD_BYTES`] (8). Measured on a 1,000,000-row store of
/// appended rows, SQLite spends 25.2 bytes per `tlog_salt` row (24 column bytes), 50.7 per
/// `tlog_shred` row (48; 56.3 when inserted in random order) and 41.9 per `tlog_node` row (40). The
/// counter can therefore be a few bytes per row off in either direction, and never by the 48 bytes
/// an earlier figure assumed, which took out about three times what a salt occupies and made a
/// byte-triggered rotation fire late. This function is the one owner of the counter: `rotation_due`
/// in `maos-iac` calls it.
pub fn counted_used_bytes(conn: &Connection) -> rusqlite::Result<u64> {
    let pragma = |name: &str| -> rusqlite::Result<i64> {
        conn.query_row(&format!("PRAGMA {name}"), [], |row| row.get(0))
    };
    let pages = (pragma("page_count")? - pragma("freelist_count")?).max(0);
    let used = u64::try_from(pages)
        .unwrap_or(0)
        .saturating_mul(u64::try_from(pragma("page_size")?).unwrap_or(0));
    let has_state: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'tlog_state')",
        [],
        |row| row.get(0),
    )?;
    if !has_state {
        return Ok(used);
    }
    let store: Option<Option<i64>> = conn
        .query_row(
            "SELECT store_bytes FROM tlog_state WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let store = store.flatten().unwrap_or(0);
    Ok(used.saturating_sub(u64::try_from(store).unwrap_or(0)))
}
