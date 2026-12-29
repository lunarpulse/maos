use rusqlite::{params, Connection};

use crate::testkit::{FakeSigner, SeqSalts, TestHost};
use crate::{counted_used_bytes, Cycler, TABLES};

fn columns(conn: &Connection, table: &str) -> Vec<String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT name FROM pragma_table_info('{table}') ORDER BY cid"
        ))
        .expect("pragma");
    stmt.query_map([], |r| r.get(0))
        .expect("query")
        .map(|r| r.expect("name"))
        .collect()
}

/// The columns of `tree_store.tables`. A new column is a design decision, not a drive-by: this
/// list is where a column that could carry a payload or a task text is stopped.
#[test]
fn the_tables_hold_exactly_the_contract_columns() {
    let host = TestHost::active(0, 0);
    let expected: [(&str, &[&str]); 12] = [
        (
            "tlog_state",
            &[
                "id",
                "log_id",
                "leafed_through_id",
                "leaf_count",
                "frontier",
                "signed_size",
                "signed_root",
                "signed_frontier",
                "mutation_epoch",
                "registry_generation",
                "backfill_done",
                "backfill_target_id",
                "store_bytes",
                "failing",
            ],
        ),
        ("tlog_salt", &["insertion_id", "salt"]),
        (
            "tlog_shred",
            &["insertion_id", "payload_commitment", "shredded_at_ns"],
        ),
        (
            "tlog_gap",
            &["leaf_index", "after_id", "last_id", "reason", "evidence"],
        ),
        ("tlog_node", &["node_index", "hash"]),
        (
            "tlog_expired",
            &[
                "seq",
                "leaf_index",
                "leaf_count",
                "first_id",
                "last_id",
                "after_id",
                "nodes",
                "tiles",
                "receipt",
                "state",
            ],
        ),
        ("tlog_checkpoint", &["size", "root", "note", "signed_at_ns"]),
        ("tlog_receipt", &["kind", "key", "seq", "body"]),
        (
            "tlog_checkpoint_abandoned",
            &[
                "size",
                "root",
                "note",
                "signed_at_ns",
                "abandoned_at_ns",
                "resume_receipt_seq",
            ],
        ),
        ("tlog_unreceipted", &["insertion_id", "scrubbed_at_ns"]),
        (
            "tlog_op",
            &[
                "op_id",
                "kind",
                "seq",
                "first_id",
                "last_id",
                "phase",
                "intent_id",
                "replacements",
                "staged_names",
                "new_file_sha256",
                "new_manifest_sha256",
                "started_ns",
            ],
        ),
        (
            "tlog_witness",
            &[
                "name",
                "keys",
                "cosigned_size",
                "cosigned_root",
                "cosigned_unix",
                "sent_size",
                "claimed_size",
                "state",
                "state_since_ns",
                "last_code",
                "failures",
                "next_try_ns",
            ],
        ),
    ];
    assert_eq!(expected.map(|(t, _)| t), TABLES);
    for (table, want) in expected {
        assert_eq!(columns(&host.writer, table), want, "{table}");
    }
}

#[test]
fn no_tree_store_table_holds_a_task_text_or_a_payload() {
    let mut host = TestHost::dormant();
    host.insert_row("transparency_log", 1, "SENTINEL-PAYLOAD-0f9e");
    host.writer
        .execute(
            "UPDATE transparency_log SET intent = 'SENTINEL-INTENT-77aa',
                 from_spirit_id = 'SENTINEL-PRINCIPAL-31c2' WHERE rowid = 1",
            [],
        )
        .expect("sentinels");
    host.activate(1);
    let mut salts = SeqSalts::new(0, &host);
    let signer = FakeSigner::new(&host);
    let clock = host.clock.clone();
    Cycler::new()
        .run(&mut host, &signer, &*clock, &mut salts)
        .expect("cycle");
    assert_eq!(host.count("tlog_checkpoint"), 1, "a head was written");

    let found_in = |table: &str, sentinel: &str| -> bool {
        columns(&host.writer, table).iter().any(|column| {
            host.writer
                .query_row(
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM {table}
                         WHERE instr(CAST(\"{column}\" AS BLOB), CAST(?1 AS BLOB)) > 0)"
                    ),
                    params![sentinel],
                    |r| r.get(0),
                )
                .expect("scan")
        })
    };
    for sentinel in [
        "SENTINEL-PAYLOAD-0f9e",
        "SENTINEL-INTENT-77aa",
        "SENTINEL-PRINCIPAL-31c2",
    ] {
        // The scan can see a sentinel where one is: the control.
        assert!(found_in("transparency_log", sentinel), "{sentinel} control");
        for table in TABLES {
            assert!(!found_in(table, sentinel), "{sentinel} found in {table}");
        }
    }
}

#[test]
fn evidence_tables_do_not_move_the_rotation_byte_counter() {
    let used = |conn: &Connection| -> u64 {
        let pragma = |name: &str| -> i64 {
            conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get(0))
                .expect("pragma")
        };
        ((pragma("page_count") - pragma("freelist_count")) * pragma("page_size")) as u64
    };
    let mut host = TestHost::dormant();
    host.insert_rows("transparency_log", 1..=20_000);
    // A database with no tree store counts every used page, as before.
    let dormant = counted_used_bytes(&host.writer).expect("dormant");
    assert_eq!(dormant, used(&host.writer));
    host.activate(20_000);
    let before = counted_used_bytes(&host.writer).expect("before");
    let mut salts = SeqSalts::new(0, &host);
    let signer = FakeSigner::new(&host);
    let clock = host.clock.clone();
    Cycler::new()
        .run(&mut host, &signer, &*clock, &mut salts)
        .expect("cycle");
    let after = counted_used_bytes(&host.writer).expect("after");
    let raw_after = used(&host.writer);
    // Control: the evidence tables really are in the file, and growing it.
    assert!(
        raw_after > dormant + 20_000 * 16,
        "salts take room: {dormant} -> {raw_after}"
    );
    // The counter takes them back out: the trigger sees the log, not the evidence.
    let page: i64 = host
        .writer
        .query_row("PRAGMA page_size", [], |r| r.get(0))
        .expect("page size");
    let page = page as u64;
    assert!(after <= before + 4 * page, "counted {before} -> {after}");
    // And not far below it either: the counter takes out about 32 bytes a salt (24 column bytes
    // and the overhead of 8) against about 25 that appended rows occupy, so it over-subtracts
    // some 7 bytes a row (disclosed at `counted_used_bytes`). A counter that took out more than
    // 10 bytes a row too many would delay byte rotation further than the disclosure says.
    assert!(
        after + 20_000 * 10 >= before,
        "counted {before} -> {after}: over-subtracts more than disclosed"
    );
    // A byte limit between the two rotates on raw pages and not on the counted bytes.
    let limit = (after + raw_after) / 2;
    assert!(raw_after >= limit && after < limit);
}
