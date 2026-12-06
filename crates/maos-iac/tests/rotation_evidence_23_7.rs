#![forbid(unsafe_code)]

//! Story 23.7 R3 §2/§4 — fallible telemetry writer and apply-completion keys against a real
//! file-backed SQLite log. Failures are induced by changing the real database from a second
//! connection, never by a mock.

use maos_iac::transparency_log::{
    ApplyAuditError, ApplyAuditRecord, ApplyAuditWrite, ApplyCompletion, ApplyOccurrenceKey,
    ApplyTuple, TelemetryWriteError, TransparencyLogAdapter, PEER_IDENTITY_REFUSALS_INTENT,
};
use rusqlite::Connection;

const INTENT: &str = "cohort:manifest-audit";

fn tuple(version: u64) -> ApplyTuple {
    ApplyTuple {
        version,
        canonical_hash: [version as u8; 32],
        schema: 3,
    }
}

fn record(version: u64, kind: &str, occurrence: &str, payload: &[u8]) -> ApplyAuditRecord {
    let key =
        ApplyOccurrenceKey::new("authority-1", "host-a", tuple(version), kind, occurrence).unwrap();
    ApplyAuditRecord::new(key, INTENT, None, payload.to_vec()).unwrap()
}

fn rows(path: &std::path::Path, intent: &str) -> i64 {
    Connection::open(path)
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM transparency_log WHERE intent = ?1",
            [intent],
            |row| row.get(0),
        )
        .unwrap()
}

fn open() -> (
    tempfile::TempDir,
    std::path::PathBuf,
    TransparencyLogAdapter,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tl.sqlite");
    let log = TransparencyLogAdapter::open(&path, 7).unwrap();
    (dir, path, log)
}

#[test]
fn exact_retry_adds_no_row_and_conflicting_payload_refuses() {
    let (_dir, path, log) = open();
    let original = record(
        5,
        "window",
        "peer-b",
        br#"{"event":"opened","next":"sha256:aa"}"#,
    );
    assert!(matches!(
        log.record_apply_completion(&original).unwrap(),
        ApplyAuditWrite::Inserted { .. }
    ));
    assert_eq!(
        log.record_apply_completion(&original).unwrap(),
        ApplyAuditWrite::AlreadyComplete
    );
    assert_eq!(rows(&path, INTENT), 1);
    assert_eq!(
        log.apply_completion_state(&original).unwrap(),
        ApplyCompletion::Complete
    );

    // Same key, different original payload: refused, nothing written.
    let conflicting = record(
        5,
        "window",
        "peer-b",
        br#"{"event":"opened","next":"sha256:bb"}"#,
    );
    assert!(matches!(
        log.record_apply_completion(&conflicting),
        Err(ApplyAuditError::Conflict)
    ));
    assert_eq!(
        log.apply_completion_state(&conflicting).unwrap(),
        ApplyCompletion::Conflict
    );
    assert_eq!(rows(&path, INTENT), 1);

    // A different peer's occurrence under the same tuple and kind is its own key.
    let other = record(
        5,
        "window",
        "peer-c",
        br#"{"event":"opened","next":"sha256:aa"}"#,
    );
    assert!(matches!(
        log.record_apply_completion(&other).unwrap(),
        ApplyAuditWrite::Inserted { .. }
    ));
    assert_eq!(rows(&path, INTENT), 2);
}

#[test]
fn equality_is_judged_on_the_original_payload_not_the_redacted_row() {
    let (_dir, path, log) = open();
    let long_hex = "ab".repeat(32);
    let first = record(
        5,
        "window",
        "peer-b",
        format!("{{\"fp\":\"{long_hex}\"}}").as_bytes(),
    );
    log.record_apply_completion(&first).unwrap();
    let stored: Vec<u8> = Connection::open(&path)
        .unwrap()
        .query_row(
            "SELECT payload_redacted FROM transparency_log WHERE intent = ?1",
            [INTENT],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        !String::from_utf8_lossy(&stored).contains(&long_hex),
        "the row must be redacted"
    );
    // Same key and redacted twin differing only in the hidden 64-hex value: a conflict.
    let other_hex = "cd".repeat(32);
    let twin = record(
        5,
        "window",
        "peer-b",
        format!("{{\"fp\":\"{other_hex}\"}}").as_bytes(),
    );
    assert!(matches!(
        log.record_apply_completion(&twin),
        Err(ApplyAuditError::Conflict)
    ));
    assert_eq!(
        log.record_apply_completion(&first).unwrap(),
        ApplyAuditWrite::AlreadyComplete
    );
}

#[test]
fn completed_key_survives_pruning_of_its_audit_row() {
    let (_dir, path, log) = open();
    let event = record(5, "accepted", "0", b"{\"event\":\"accepted\"}");
    log.record_apply_completion(&event).unwrap();
    Connection::open(&path)
        .unwrap()
        .execute("DELETE FROM transparency_log WHERE intent = ?1", [INTENT])
        .unwrap();
    assert_eq!(rows(&path, INTENT), 0);
    assert_eq!(
        log.record_apply_completion(&event).unwrap(),
        ApplyAuditWrite::AlreadyComplete,
        "a pruned row must not be re-emitted"
    );
    assert_eq!(rows(&path, INTENT), 0);
}

#[test]
fn real_sqlite_failure_rolls_back_row_and_key_and_does_not_disable_the_writer() {
    let (_dir, path, log) = open();
    let event = record(5, "accepted", "0", b"{\"event\":\"accepted\"}");
    let other = Connection::open(&path).unwrap();
    other
        .execute_batch(
            "CREATE TRIGGER fail_key BEFORE INSERT ON transparency_log_apply_completion
             BEGIN SELECT RAISE(ABORT, 'injected key failure'); END",
        )
        .unwrap();

    // The row insert succeeds inside the transaction, the key insert then fails for real.
    let error = log.record_apply_completion(&event).unwrap_err();
    assert!(matches!(error, ApplyAuditError::Sqlite(_)), "{error:?}");
    assert_eq!(
        rows(&path, INTENT),
        0,
        "the audit row must roll back with the key"
    );

    other.execute_batch("DROP TRIGGER fail_key").unwrap();
    assert!(matches!(
        log.record_apply_completion(&event).unwrap(),
        ApplyAuditWrite::Inserted { .. }
    ));
    assert_eq!(rows(&path, INTENT), 1);
}

#[test]
fn real_sqlite_telemetry_failure_is_typed_and_not_latched() {
    let (_dir, path, log) = open();
    let other = Connection::open(&path).unwrap();
    other
        .execute_batch("ALTER TABLE transparency_log RENAME TO transparency_log_moved")
        .unwrap();
    let error = log
        .try_append_telemetry_event(PEER_IDENTITY_REFUSALS_INTENT, None, b"{\"v\":1}")
        .unwrap_err();
    assert!(matches!(error, TelemetryWriteError::Sqlite(_)), "{error:?}");
    other
        .execute_batch("ALTER TABLE transparency_log_moved RENAME TO transparency_log")
        .unwrap();
    log.try_append_telemetry_event(PEER_IDENTITY_REFUSALS_INTENT, None, b"{\"v\":1}")
        .unwrap();
    assert_eq!(rows(&path, PEER_IDENTITY_REFUSALS_INTENT), 1);
}

#[test]
fn telemetry_row_is_redacted_ceilinged_and_charged_before_append() {
    let (_dir, path, log) = open();
    let secret = format!("{{\"v\":1,\"t\":\"{}\"}}", "ab".repeat(32));
    let mut charged = Vec::new();
    log.try_append_telemetry_event_budgeted(
        PEER_IDENTITY_REFUSALS_INTENT,
        None,
        secret.as_bytes(),
        2141,
        &mut |len| {
            charged.push(len);
            true
        },
    )
    .unwrap();
    assert_eq!(charged.len(), 1);
    assert!(
        charged[0] > secret.len() - 64,
        "the whole logical row is charged"
    );
    let stored: Vec<u8> = Connection::open(&path)
        .unwrap()
        .query_row(
            "SELECT payload_redacted FROM transparency_log WHERE intent = ?1",
            [PEER_IDENTITY_REFUSALS_INTENT],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!String::from_utf8_lossy(&stored).contains(&"ab".repeat(32)));

    // Above the ceiling: no charge, no row.
    let mut called = false;
    let too_large = log.try_append_telemetry_event_budgeted(
        PEER_IDENTITY_REFUSALS_INTENT,
        None,
        secret.as_bytes(),
        10,
        &mut |_| {
            called = true;
            true
        },
    );
    assert!(matches!(
        too_large,
        Err(TelemetryWriteError::RowTooLarge { .. })
    ));
    assert!(!called);
    // A refusing budget appends nothing.
    let denied = log.try_append_telemetry_event_budgeted(
        PEER_IDENTITY_REFUSALS_INTENT,
        None,
        b"{\"v\":1}",
        2141,
        &mut |_| false,
    );
    assert!(matches!(
        denied,
        Err(TelemetryWriteError::BudgetDenied { .. })
    ));
    assert_eq!(rows(&path, PEER_IDENTITY_REFUSALS_INTENT), 1);
}

#[test]
fn prior_tuple_keys_must_be_retired_and_retirement_keeps_audit_rows() {
    let (_dir, path, log) = open();
    let v5 = record(5, "accepted", "0", b"{\"v\":5}");
    let v6 = record(6, "accepted", "0", b"{\"v\":6}");
    log.record_apply_completion(&v5).unwrap();
    assert!(matches!(
        log.record_apply_completion(&v6),
        Err(ApplyAuditError::PriorSetNotRetired)
    ));
    assert_eq!(rows(&path, INTENT), 1);

    // Retiring for the same or a lower version removes nothing.
    assert_eq!(
        log.retire_superseded_apply_keys("authority-1", "host-a", &tuple(5))
            .unwrap(),
        0
    );
    assert_eq!(
        log.retire_superseded_apply_keys("authority-1", "host-a", &tuple(4))
            .unwrap(),
        0
    );
    assert_eq!(
        log.apply_completion_key_count("authority-1", "host-a", &tuple(5))
            .unwrap(),
        1
    );

    assert_eq!(
        log.retire_superseded_apply_keys("authority-1", "host-a", &tuple(6))
            .unwrap(),
        1
    );
    assert_eq!(
        rows(&path, INTENT),
        1,
        "retirement never deletes an audit row"
    );
    assert!(matches!(
        log.record_apply_completion(&v6).unwrap(),
        ApplyAuditWrite::Inserted { .. }
    ));
    assert_eq!(
        log.apply_completion_state(&v5).unwrap(),
        ApplyCompletion::Absent
    );
    assert_eq!(
        log.apply_completion_key_count("authority-1", "host-a", &tuple(6))
            .unwrap(),
        1
    );
}

#[test]
fn completion_key_is_immutable() {
    let (_dir, path, log) = open();
    log.record_apply_completion(&record(5, "accepted", "0", b"{}"))
        .unwrap();
    let error = Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE transparency_log_apply_completion SET intent = 'x'",
            [],
        )
        .unwrap_err();
    assert!(error.to_string().contains("immutable"), "{error}");
}

#[test]
fn record_validation_rejects_empty_and_oversized_input() {
    assert!(matches!(
        ApplyOccurrenceKey::new("", "h", tuple(1), "k", "o"),
        Err(ApplyAuditError::Invalid(_))
    ));
    let key = ApplyOccurrenceKey::new("a", "h", tuple(1), "k", "o").unwrap();
    assert!(matches!(
        ApplyAuditRecord::new(key, INTENT, None, vec![0; 1_048_576]),
        Err(ApplyAuditError::RecordTooLarge { .. })
    ));
    // Deserialization validates too.
    let bad = r#"{"authority":"","host":"h","tuple":{"version":1,"canonical_hash":[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],"schema":1},"event_kind":"k","occurrence":"o"}"#;
    assert!(serde_json::from_str::<ApplyOccurrenceKey>(bad).is_err());
}

fn padded(pad: usize) -> Vec<u8> {
    format!("{{\"v\":1,\"p\":\"{}\"}}", "x".repeat(pad)).into_bytes()
}

#[test]
fn charged_row_uses_32_unseparated_hex_and_is_exactly_2141_at_the_ceiling() {
    let (_dir, path, log) = open();
    let mut probe = 0;
    log.try_append_telemetry_event_budgeted(
        PEER_IDENTITY_REFUSALS_INTENT,
        None,
        &padded(0),
        usize::MAX,
        &mut |len| {
            probe = len;
            true
        },
    )
    .unwrap();
    let pad = 2141 - probe;
    let mut debits = Vec::new();
    log.try_append_telemetry_event_budgeted(
        PEER_IDENTITY_REFUSALS_INTENT,
        None,
        &padded(pad),
        2141,
        &mut |len| {
            debits.push(len);
            true
        },
    )
    .unwrap();
    assert_eq!(debits, [2141], "exactly one debit of exactly 2141 bytes");

    // Rebuild the logical row independently from what SQLite stored.
    let (frame_id, ts, nonce, kind, intent, origin, payload): (
        Vec<u8>,
        i64,
        i64,
        i64,
        String,
        i64,
        Vec<u8>,
    ) = Connection::open(&path)
        .unwrap()
        .query_row(
            "SELECT frame_id, timestamp_ns, boot_nonce, kind, intent, origin, payload_redacted
                 FROM transparency_log ORDER BY rowid DESC LIMIT 1",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ))
            },
        )
        .unwrap();
    let hex: String = frame_id.iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(hex.len(), 32);
    let row = serde_json::json!({
        "frame_id": hex,
        "timestamp_ns": ts,
        "spirit_pid": 0,
        "from_spirit_id": "",
        "to_spirit_id": "",
        "boot_nonce": nonce,
        "capability_token": serde_json::Value::Null,
        "kind": kind,
        "intent": intent,
        "correlation_id": serde_json::Value::Null,
        "payload_redacted": serde_json::from_slice::<serde_json::Value>(&payload).unwrap(),
        "origin": origin,
    });
    assert_eq!(serde_json::to_vec(&row).unwrap().len(), 2141);

    // One byte more is above the ceiling: no debit, no row.
    let mut called = false;
    let over = log.try_append_telemetry_event_budgeted(
        PEER_IDENTITY_REFUSALS_INTENT,
        None,
        &padded(pad + 1),
        2141,
        &mut |_| {
            called = true;
            true
        },
    );
    assert!(
        matches!(
            over,
            Err(TelemetryWriteError::RowTooLarge {
                len: 2142,
                max: 2141
            })
        ),
        "{over:?}"
    );
    assert!(!called);
    assert_eq!(rows(&path, PEER_IDENTITY_REFUSALS_INTENT), 2);
}

#[test]
fn ignored_telemetry_insert_fails_closed() {
    let (_dir, path, log) = open();
    let other = Connection::open(&path).unwrap();
    other
        .execute_batch(
            "CREATE TRIGGER ignore_row BEFORE INSERT ON transparency_log
             BEGIN SELECT RAISE(IGNORE); END",
        )
        .unwrap();
    let error = log
        .try_append_telemetry_event(PEER_IDENTITY_REFUSALS_INTENT, None, b"{\"v\":1}")
        .unwrap_err();
    assert!(
        matches!(
            error,
            TelemetryWriteError::UnexpectedRowCount { affected: 0 }
        ),
        "{error:?}"
    );
    other.execute_batch("DROP TRIGGER ignore_row").unwrap();
    assert_eq!(rows(&path, PEER_IDENTITY_REFUSALS_INTENT), 0);
    log.try_append_telemetry_event(PEER_IDENTITY_REFUSALS_INTENT, None, b"{\"v\":1}")
        .unwrap();
}

#[test]
fn ignored_completion_row_or_key_fails_closed_and_rolls_back() {
    let (_dir, path, log) = open();
    let event = record(5, "accepted", "0", b"{\"event\":\"accepted\"}");
    let other = Connection::open(&path).unwrap();
    for (table, label) in [
        ("transparency_log", "audit row"),
        ("transparency_log_apply_completion", "completion key"),
    ] {
        other
            .execute_batch(&format!(
                "CREATE TRIGGER ignore_it BEFORE INSERT ON {table}
                 BEGIN SELECT RAISE(IGNORE); END"
            ))
            .unwrap();
        let error = log.record_apply_completion(&event).unwrap_err();
        assert!(
            matches!(
                &error,
                ApplyAuditError::UnexpectedRowCount { target, affected: 0 } if *target == label
            ),
            "{error:?}"
        );
        other.execute_batch("DROP TRIGGER ignore_it").unwrap();
        assert_eq!(rows(&path, INTENT), 0);
        assert_eq!(
            log.apply_completion_state(&event).unwrap(),
            ApplyCompletion::Absent
        );
        assert_eq!(
            log.apply_completion_key_count("authority-1", "host-a", &tuple(5))
                .unwrap(),
            0,
            "the active tuple row rolls back with the failed write"
        );
    }
    assert!(matches!(
        log.record_apply_completion(&event).unwrap(),
        ApplyAuditWrite::Inserted { .. }
    ));
}

#[test]
fn tuple_capacity_uses_the_transactional_active_count() {
    let (_dir, path, log) = open();
    log.record_apply_completion(&record(5, "accepted", "0", b"{}"))
        .unwrap();
    let max = maos_iac::transparency_log::MAX_APPLY_EVENTS_PER_TUPLE;
    Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE transparency_log_apply_active SET key_count = ?1",
            [max as i64],
        )
        .unwrap();
    assert!(matches!(
        log.record_apply_completion(&record(5, "accepted", "1", b"{}")),
        Err(ApplyAuditError::TupleCapacity { .. })
    ));
    // An exact retry of a completed key is still a no-op at capacity.
    assert_eq!(
        log.record_apply_completion(&record(5, "accepted", "0", b"{}"))
            .unwrap(),
        ApplyAuditWrite::AlreadyComplete
    );
    assert_eq!(rows(&path, INTENT), 1);
}

#[test]
fn whole_plan_is_validated_before_any_write() {
    let max = maos_iac::transparency_log::MAX_APPLY_EVENTS_PER_TUPLE;
    let plan: Vec<ApplyAuditRecord> = (0..=max)
        .map(|i| record(5, "accepted", &i.to_string(), b"{}"))
        .collect();
    assert!(matches!(
        ApplyAuditRecord::validate_plan(&plan),
        Err(ApplyAuditError::TupleCapacity { .. })
    ));
    assert!(ApplyAuditRecord::validate_plan(&plan[..max]).is_ok());
    let mixed = [
        record(5, "accepted", "0", b"{}"),
        record(6, "accepted", "0", b"{}"),
    ];
    assert!(matches!(
        ApplyAuditRecord::validate_plan(&mixed),
        Err(ApplyAuditError::Invalid(_))
    ));
    let repeated = [
        record(5, "accepted", "0", b"{}"),
        record(5, "accepted", "0", b"{}"),
    ];
    assert!(matches!(
        ApplyAuditRecord::validate_plan(&repeated),
        Err(ApplyAuditError::Invalid(_))
    ));
}
