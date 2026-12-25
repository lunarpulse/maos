//! Every refusal of an export, by its code, and that none of them leaves a public file, a
//! `.partial`, a work directory or a marker behind.

use super::*;
use std::cell::Cell;

fn refused(result: Result<ExportOutcome, ExportError>) -> ExportError {
    match result {
        Ok(outcome) => panic!("the export was not refused: {outcome:?}"),
        Err(error) => error,
    }
}

#[test]
fn without_the_evidence_key_an_export_with_new_rows_is_refused_and_writes_nothing() {
    let ex = Ex::new();
    ex.put(1..=3);
    ex.start();
    ex.settle();
    ex.put(4..=4);
    ex.key.available.store(false, Ordering::SeqCst);
    let error = refused(ex.export("bundle"));
    assert_eq!(error.code(), "checkpoint_key_unavailable", "{error}");
    ex.assert_nothing_left();
}

#[test]
fn without_the_evidence_key_even_a_covered_log_cannot_sign_its_index() {
    let ex = Ex::new();
    ex.put(1..=3);
    ex.start();
    ex.settle();
    ex.key.available.store(false, Ordering::SeqCst);
    let error = refused(ex.export("bundle"));
    assert_eq!(error.code(), "checkpoint_key_unavailable", "{error}");
    ex.assert_nothing_left();
}

#[test]
fn an_export_before_the_store_is_started_is_refused_not_active() {
    let ex = Ex::new();
    ex.put(1..=2);
    let error = refused(ex.export("bundle"));
    assert_eq!(error.code(), "evidence_not_active", "{error}");
    ex.assert_nothing_left();
}

#[test]
fn an_export_before_the_first_head_is_refused_no_head() {
    let ex = Ex::new();
    ex.fx.put_many((1..=3000).map(Row::numbered));
    ex.start();
    assert_eq!(ex.fx.state().signed_size, None, "activation signs no head");
    let error = refused(ex.export("bundle"));
    assert_eq!(error.code(), "evidence_export_no_head", "{error}");
    ex.assert_nothing_left();
}

#[test]
fn an_export_during_a_backfill_is_refused_and_names_the_progress() {
    let ex = Ex::new();
    ex.fx.put_many((1..=3000).map(Row::numbered));
    ex.start();
    // One window of 1,024 rows, then the tick yields: a head exists and the backfill is not done.
    let windows = Cell::new(0u32);
    let stop = || {
        windows.set(windows.get() + 1);
        windows.get() > 1
    };
    ex.fx.log.run_cycle(&stop).expect("one window");
    let state = ex.fx.state();
    assert!(
        !state.backfill_done && state.signed_size.is_some(),
        "{state:?}"
    );
    let error = refused(ex.export("bundle"));
    assert_eq!(error.code(), "checkpoint_backfill_incomplete", "{error}");
    let message = error.to_string();
    assert!(
        message.contains(&state.leafed_through_id.to_string())
            && message.contains(&state.backfill_target_id.to_string()),
        "the message names the progress: {message}"
    );
    ex.assert_nothing_left();
}

#[test]
fn a_covered_row_replaced_in_place_is_refused_diverged() {
    let ex = Ex::new();
    ex.put(1..=4);
    ex.start();
    ex.settle();
    let conn = open_log_connection(&ex.fx.db, LogRole::Segment).expect("writer");
    // A writer that knows the interlock function replaces a covered row; the epoch does not move.
    conn.execute(
        "INSERT OR REPLACE INTO transparency_log
            (rowid, frame_id, timestamp_ns, spirit_pid, from_spirit_id, to_spirit_id, boot_nonce,
             capability_token, kind, intent, correlation_id, payload_redacted, origin)
         SELECT rowid, frame_id, timestamp_ns, spirit_pid, from_spirit_id, to_spirit_id, boot_nonce,
             capability_token, kind, intent, correlation_id, X'7265706c61636564', origin
         FROM transparency_log WHERE rowid = 2",
        [],
    )
    .expect("replace");
    let error = refused(ex.export("bundle"));
    assert_eq!(error.code(), "evidence_store_diverged", "{error}");
    ex.assert_nothing_left();
}

#[test]
fn a_pending_sealed_operation_refuses_the_export_and_names_the_operation() {
    let ex = Ex::new();
    ex.put(1..=3);
    ex.start();
    ex.settle();
    let conn = open_log_connection(&ex.fx.db, LogRole::Segment).expect("writer");
    maos_tlog::op::insert_op(
        &conn,
        &maos_tlog::op::NewOp {
            seq: 1,
            first_id: 1,
            last_id: 2,
            intent_id: None,
            replacements: b"x",
            staged_names: "a\nb\nc",
            started_ns: 0,
        },
    )
    .expect("op");
    let error = refused(ex.export("bundle"));
    assert_eq!(error.code(), "evidence_export_erasure_open", "{error}");
    assert!(error.to_string().contains("segment 1"), "{error}");
    ex.assert_nothing_left();
}

#[test]
fn an_open_forget_intent_refuses_the_export() {
    let ex = Ex::new();
    ex.put(1..=3);
    ex.start();
    ex.settle();
    ex.fx.put(
        &Row::sentinel(9)
            .kernel()
            .intent("principal.forget.intent")
            .payload(r#"{"principal_hex":"abcd"}"#),
    );
    let error = refused(ex.export("bundle"));
    assert_eq!(error.code(), "evidence_export_erasure_open", "{error}");
    assert!(error.to_string().contains("forget intent"), "{error}");
    ex.assert_nothing_left();
}

#[test]
fn a_tar_member_above_the_limit_is_refused_and_names_the_directory_form() {
    let ex = Ex::new();
    ex.put(1..=4);
    ex.start();
    ex.settle();
    for name in ["b.tar", "b.tar.gz"] {
        let error = refused(ex.export_opts(
            name,
            Opts {
                limit: Some(64),
                ..Opts::default()
            },
        ));
        assert_eq!(
            error.code(),
            "evidence_export_archive_member_too_large",
            "{error}"
        );
        assert!(error.to_string().contains("directory"), "{error}");
        ex.assert_nothing_left();
    }
    // The same log as a directory has no such limit.
    ex.export_opts(
        "dir",
        Opts {
            limit: Some(64),
            ..Opts::default()
        },
    )
    .expect("a directory has no member limit");
}

#[test]
fn an_export_never_replaces_a_file_and_leaves_the_existing_one_alone() {
    let ex = Ex::new();
    ex.put(1..=2);
    ex.start();
    ex.settle();
    std::fs::write(ex.out.join("taken"), b"mine").expect("file");
    let error = refused(ex.export("taken"));
    assert_eq!(error.code(), "evidence_export_write_failed", "{error}");
    assert_eq!(std::fs::read(ex.out.join("taken")).expect("kept"), b"mine");
    assert!(!ex.out.join("taken.partial").exists());
}
