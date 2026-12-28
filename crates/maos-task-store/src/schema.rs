//! The tables of `contract.yaml` `store.tables`, and the ordered migrations between schema versions.
//!
//! Every table is `STRICT`, so a column declared `BLOB` holds only a BLOB: sealed columns are never silently stored
//! as text, which is what lets the byte scan of the database find no plaintext. The stored states are the six of
//! the contract; `interrupted` is a recovery observation and the `CHECK` constraint cannot hold it.

use rusqlite::{Connection, OptionalExtension as _, TransactionBehavior};

use crate::error::{db, StoreError};

/// The schema this build writes.
pub const SCHEMA_VERSION: i64 = 3;

/// Version 1. `meta` holds one row. `commit_seq` of `task` and `ledger` is the store's monotonic commit counter.
const CREATE_V1: &str = "
CREATE TABLE meta (
    singleton            INTEGER PRIMARY KEY CHECK (singleton = 1),
    schema_version       INTEGER NOT NULL,
    store_id             TEXT    NOT NULL,
    created_ns           INTEGER NOT NULL,
    cutover_ns           INTEGER NOT NULL,
    log_high_water_rowid INTEGER NOT NULL DEFAULT 0,
    seal_key_id          TEXT    NOT NULL,
    wrapped_idem_key     BLOB
) STRICT;

CREATE TABLE task (
    task_id              TEXT    NOT NULL PRIMARY KEY,
    spirit_id            TEXT    NOT NULL,
    origin               TEXT    NOT NULL,
    actor                TEXT    NOT NULL,
    state                TEXT    NOT NULL CHECK (state IN ('accepted','running','completed','failed','halted','orphaned')),
    accepted_ns          INTEGER NOT NULL,
    ended_ns             INTEGER,
    reason               TEXT,
    halt_id              TEXT,
    halt_state           TEXT,
    operation_id         TEXT    NOT NULL,
    request_fingerprint  BLOB,
    requires_assertion   INTEGER NOT NULL CHECK (requires_assertion IN (0,1)),
    class_id             TEXT    NOT NULL,
    current_attempt      TEXT,
    erasing              INTEGER NOT NULL DEFAULT 0 CHECK (erasing IN (0,1)),
    sealed_request       BLOB,
    sealed_result        BLOB,
    seal_version         INTEGER NOT NULL,
    seal_key_id          TEXT    NOT NULL,
    acceptance_logged    INTEGER NOT NULL DEFAULT 0 CHECK (acceptance_logged IN (0,1)),
    terminal_logged      INTEGER NOT NULL DEFAULT 0 CHECK (terminal_logged IN (0,1)),
    claims_retiring      INTEGER NOT NULL DEFAULT 0 CHECK (claims_retiring IN (0,1)),
    claims_retired       INTEGER NOT NULL DEFAULT 0 CHECK (claims_retired IN (0,1)),
    replay_until_ns      INTEGER,
    commit_seq           INTEGER NOT NULL
) STRICT;
CREATE INDEX task_state ON task (state);
CREATE INDEX task_spirit_state ON task (spirit_id, state);

CREATE TABLE idem (
    scope         TEXT    NOT NULL,
    key_digest    BLOB    NOT NULL,
    legacy_digest BLOB,
    task_id       TEXT    NOT NULL REFERENCES task (task_id),
    created_ns    INTEGER NOT NULL,
    UNIQUE (scope, key_digest)
) STRICT;
CREATE INDEX idem_legacy ON idem (scope, legacy_digest) WHERE legacy_digest IS NOT NULL;
CREATE INDEX idem_task ON idem (task_id);

CREATE TABLE attempt (
    attempt_id        TEXT    NOT NULL PRIMARY KEY,
    task_id           TEXT    NOT NULL REFERENCES task (task_id),
    n                 INTEGER NOT NULL,
    class_id          TEXT    NOT NULL,
    begun_ns          INTEGER NOT NULL,
    dispatch_possible INTEGER NOT NULL DEFAULT 0 CHECK (dispatch_possible IN (0,1)),
    ended             TEXT,
    UNIQUE (task_id, n)
) STRICT;

CREATE TABLE ledger (
    task_id       TEXT    NOT NULL PRIMARY KEY,
    commit_seq    INTEGER NOT NULL UNIQUE,
    terminal_code TEXT,
    erased        INTEGER NOT NULL DEFAULT 0 CHECK (erased IN (0,1))
) STRICT;

CREATE TABLE task_key (
    task_id          TEXT NOT NULL PRIMARY KEY REFERENCES task (task_id),
    wrapped_data_key BLOB NOT NULL
) STRICT;

CREATE TABLE tombstone (
    scope      TEXT    NOT NULL,
    key_digest BLOB    NOT NULL,
    expires_ns INTEGER NOT NULL,
    PRIMARY KEY (scope, key_digest)
) STRICT;
";

/// One step from schema version `from` to `from + 1`. The SQL and the version bump commit together.
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub from: i64,
    pub sql: &'static str,
}

/// Version 2 (story 43.6): the two annotations on a task that already ended. Neither is read or written by a terminal
/// update, so no annotation can change an outcome.
const ANNOTATIONS_V2: &str = "
CREATE TABLE task_halt_resolution (
    task_id     TEXT    NOT NULL PRIMARY KEY REFERENCES task (task_id),
    halt_id     TEXT    NOT NULL,
    resolution  TEXT    NOT NULL CHECK (resolution IN ('terminated','resumed','overridden')),
    resolved_ns INTEGER NOT NULL,
    logged      INTEGER NOT NULL DEFAULT 0 CHECK (logged IN (0,1))
) STRICT;
CREATE TABLE task_outside_word (
    task_id    TEXT    NOT NULL PRIMARY KEY REFERENCES task (task_id),
    word       TEXT    NOT NULL,
    settled_ns INTEGER NOT NULL
) STRICT;
CREATE INDEX task_halt ON task (halt_id) WHERE halt_id IS NOT NULL;
";

/// Version 3 (story 43.10): what ledger pruning keeps of the rows it removes.
const LEDGER_SUMMARY_V3: &str = "
CREATE TABLE ledger_summary (
    singleton INTEGER NOT NULL PRIMARY KEY CHECK (singleton = 1),
    pruned    INTEGER NOT NULL,
    digest    BLOB    NOT NULL
) STRICT;
INSERT INTO ledger_summary (singleton, pruned, digest) VALUES (1, 0, zeroblob(32));
CREATE TABLE published_window (
    singleton        INTEGER NOT NULL PRIMARY KEY CHECK (singleton = 1),
    replay_window_ns INTEGER NOT NULL
) STRICT;
";

/// The steps from older schemas to [`SCHEMA_VERSION`]. A new store runs them all after version 1.
pub(crate) const MIGRATIONS: &[Migration] = &[
    Migration {
        from: 1,
        sql: ANNOTATIONS_V2,
    },
    Migration {
        from: 2,
        sql: LEDGER_SUMMARY_V3,
    },
];

/// The schema version of an initialised store, or `None` for a database with no `meta` table.
pub(crate) fn stored_version(conn: &Connection) -> Result<Option<i64>, StoreError> {
    let has_meta: bool = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'meta'",
            [],
            |_| Ok(true),
        )
        .optional()
        .map_err(db)?
        .unwrap_or(false);
    if !has_meta {
        return Ok(None);
    }
    conn.query_row(
        "SELECT schema_version FROM meta WHERE singleton = 1",
        [],
        |row| row.get(0),
    )
    .optional()
    .map_err(db)
}

/// Create the tables and the `meta` row in one transaction.
///
/// # Errors
/// A database error. A failed commit is reported as such; the caller fences.
pub(crate) fn create(
    conn: &mut Connection,
    store_id: &str,
    now_ns: i64,
    seal_key_id: &str,
    wrapped_idem_key: &[u8],
) -> Result<(), SchemaError> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| SchemaError::Before(db(error)))?;
    tx.execute_batch(CREATE_V1)
        .map_err(|error| SchemaError::Before(db(error)))?;
    for step in MIGRATIONS {
        tx.execute_batch(step.sql)
            .map_err(|error| SchemaError::Before(db(error)))?;
    }
    tx.execute(
        "INSERT INTO meta (singleton, schema_version, store_id, created_ns, cutover_ns, seal_key_id, wrapped_idem_key)
         VALUES (1, ?1, ?2, ?3, ?3, ?4, ?5)",
        rusqlite::params![SCHEMA_VERSION, store_id, now_ns, seal_key_id, wrapped_idem_key],
    )
    .map_err(|error| SchemaError::Before(db(error)))?;
    tx.commit()
        .map_err(|error| SchemaError::Commit(error.to_string()))
}

/// A failure of [`create`] or [`migrate`]: before the commit nothing changed; a failed commit is ambiguous.
pub(crate) enum SchemaError {
    Before(StoreError),
    Commit(String),
}

/// Apply `steps` in order until the stored version is `target`. Each step is one transaction.
///
/// # Errors
/// A stored version above `target` (a newer build wrote it), or no step from the stored version.
pub(crate) fn migrate(
    conn: &mut Connection,
    steps: &[Migration],
    target: i64,
) -> Result<(), SchemaError> {
    loop {
        let version = stored_version(conn)
            .map_err(SchemaError::Before)?
            .ok_or_else(|| {
                SchemaError::Before(StoreError::Unavailable(
                    "the store has no meta table".to_owned(),
                ))
            })?;
        if version == target {
            return Ok(());
        }
        if version > target {
            return Err(SchemaError::Before(StoreError::Unavailable(format!(
                "the store is schema version {version}, newer than this build's {target}"
            ))));
        }
        let Some(step) = steps.iter().find(|step| step.from == version) else {
            return Err(SchemaError::Before(StoreError::Unavailable(format!(
                "no migration from schema version {version}"
            ))));
        };
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|error| SchemaError::Before(db(error)))?;
        tx.execute_batch(step.sql)
            .map_err(|error| SchemaError::Before(db(error)))?;
        tx.execute(
            "UPDATE meta SET schema_version = ?1 WHERE singleton = 1",
            rusqlite::params![version + 1],
        )
        .map_err(|error| SchemaError::Before(db(error)))?;
        tx.commit()
            .map_err(|error| SchemaError::Commit(error.to_string()))?;
    }
}
