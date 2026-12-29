//! The tables of the contract and the migration mechanism.

use rusqlite::Connection;

use super::kit::Fixture;
use crate::schema::{self, Migration, SchemaError};

fn columns(conn: &Connection, table: &str) -> Vec<String> {
    let mut statement = conn
        .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
        .expect("prepare");
    statement
        .query_map([], |row| row.get::<_, String>(0))
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("rows")
}

#[test]
fn the_tables_carry_the_columns_of_the_contract() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let conn = store.lock();
    let expect = |table: &str, wanted: &[&str]| {
        let found = columns(&conn, table);
        for column in wanted {
            assert!(
                found.iter().any(|c| c == column),
                "{table} lacks {column}: {found:?}"
            );
        }
    };
    expect(
        "meta",
        &[
            "schema_version",
            "store_id",
            "created_ns",
            "cutover_ns",
            "log_high_water_rowid",
            "seal_key_id",
        ],
    );
    expect(
        "task",
        &[
            "task_id",
            "spirit_id",
            "origin",
            "actor",
            "state",
            "accepted_ns",
            "ended_ns",
            "reason",
            "halt_id",
            "halt_state",
            "operation_id",
            "request_fingerprint",
            "requires_assertion",
            "class_id",
            "current_attempt",
            "erasing",
            "sealed_request",
            "sealed_result",
            "seal_version",
            "seal_key_id",
            "acceptance_logged",
            "terminal_logged",
            "claims_retiring",
            "claims_retired",
            "replay_until_ns",
            "commit_seq",
        ],
    );
    expect(
        "idem",
        &[
            "scope",
            "key_digest",
            "legacy_digest",
            "task_id",
            "created_ns",
        ],
    );
    expect(
        "attempt",
        &[
            "attempt_id",
            "task_id",
            "n",
            "class_id",
            "begun_ns",
            "dispatch_possible",
            "ended",
        ],
    );
    expect(
        "ledger",
        &["task_id", "commit_seq", "terminal_code", "erased"],
    );
    expect("task_key", &["task_id", "wrapped_data_key"]);
    expect("tombstone", &["scope", "key_digest", "expires_ns"]);
}

/// `interrupted` is a recovery observation: the schema cannot hold it, nor any other word.
#[test]
fn interrupted_is_not_a_state_the_schema_can_hold() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let accepted = store
        .accept(&super::kit::request("text", None))
        .expect("accept");
    for state in [
        "completed",
        "failed",
        "halted",
        "orphaned",
        "running",
        "accepted",
    ] {
        store
            .lock()
            .execute(
                "UPDATE task SET state = ?2 WHERE task_id = ?1",
                [accepted.task_id.as_str(), state],
            )
            .unwrap_or_else(|error| panic!("{state} must be storable: {error}"));
    }
    for state in ["interrupted", "queued", ""] {
        let refused = store.lock().execute(
            "UPDATE task SET state = ?2 WHERE task_id = ?1",
            [accepted.task_id.as_str(), state],
        );
        assert!(refused.is_err(), "{state:?} must not be storable");
    }
}

#[test]
fn migrations_apply_in_order_and_a_failing_step_changes_nothing() {
    let mut conn = Connection::open_in_memory().expect("memory");
    schema::create(&mut conn, "store-1", 5, "none", b"wrapped")
        .unwrap_or_else(|_| panic!("create"));
    let steps = [
        Migration {
            from: schema::SCHEMA_VERSION,
            sql: "ALTER TABLE tombstone ADD COLUMN note TEXT",
        },
        Migration {
            from: schema::SCHEMA_VERSION + 1,
            sql: "CREATE TABLE half_done (x TEXT) STRICT; THIS IS NOT SQL",
        },
    ];
    let failed = schema::migrate(&mut conn, &steps, schema::SCHEMA_VERSION + 2);
    assert!(matches!(failed, Err(SchemaError::Before(_))));
    assert_eq!(
        schema::stored_version(&conn).expect("version"),
        Some(schema::SCHEMA_VERSION + 1),
        "the first step stands; the second left no trace"
    );
    assert!(columns(&conn, "tombstone").iter().any(|c| c == "note"));
    assert!(
        columns(&conn, "half_done").is_empty(),
        "the failed step rolled back as a whole"
    );

    let fixed = [
        steps[0],
        Migration {
            from: schema::SCHEMA_VERSION + 1,
            sql: "CREATE TABLE extra (x TEXT) STRICT",
        },
    ];
    schema::migrate(&mut conn, &fixed, schema::SCHEMA_VERSION + 2)
        .unwrap_or_else(|_| panic!("migrate"));
    assert_eq!(
        schema::stored_version(&conn).expect("version"),
        Some(schema::SCHEMA_VERSION + 2)
    );
    // A target the steps cannot reach, and a store newer than the build, are refused.
    assert!(matches!(
        schema::migrate(&mut conn, &fixed, schema::SCHEMA_VERSION + 3),
        Err(SchemaError::Before(_))
    ));
    assert!(matches!(
        schema::migrate(&mut conn, &fixed, schema::SCHEMA_VERSION + 1),
        Err(SchemaError::Before(_))
    ));
}

#[test]
fn a_version_1_store_gains_the_annotation_tables() {
    let mut conn = Connection::open_in_memory().expect("memory");
    schema::create(&mut conn, "store-1", 5, "none", b"wrapped")
        .unwrap_or_else(|_| panic!("create"));
    conn.execute_batch(
        "DROP TABLE task_halt_resolution; DROP TABLE task_outside_word; DROP INDEX task_halt;
         DROP TABLE ledger_summary; DROP TABLE published_window; UPDATE meta SET schema_version = 1;",
    )
    .expect("back to version 1");
    schema::migrate(&mut conn, schema::MIGRATIONS, schema::SCHEMA_VERSION)
        .unwrap_or_else(|_| panic!("migrate"));
    assert_eq!(
        schema::stored_version(&conn).expect("version"),
        Some(schema::SCHEMA_VERSION)
    );
    assert!(columns(&conn, "task_halt_resolution")
        .iter()
        .any(|c| c == "logged"));
    assert!(columns(&conn, "task_outside_word")
        .iter()
        .any(|c| c == "word"));
    assert!(columns(&conn, "ledger_summary")
        .iter()
        .any(|c| c == "digest"));
}
