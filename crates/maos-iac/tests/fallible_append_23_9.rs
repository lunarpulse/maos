//! Story 23.9 S1c — the fallible audit append `try_append_mcp_write_row` and the
//! shared I11 `deny_distillate` guard (D-23-9-40).

use std::panic::{catch_unwind, AssertUnwindSafe};

use maos_domain::frame::{FrameAddress, FramePayload, IacFrame, TaskAssignPayload};
use maos_domain::invariants::i1::IntentClass;
use maos_domain::invariants::i13::IntentLineage;
use maos_domain::invariants::i2::LogBeforeDeliver;
use maos_domain::invariants::i3::FrameOrigin;
use maos_iac::adapter::transparency_log::{
    AuditAppendError, FrameFilter, FrameKind, FrameRowWrite, TransparencyLogAdapter,
};
use maos_spirit_abi::identity::{FrameKind as AbiKind, SpiritId};
use rusqlite::Connection;
use smallvec::smallvec;

const CALL_ID: &str = "01JXXXXXXXXXXXXXXXXXXXXXXX";
const INTENT: &str = "mcp:srv/tool#intent";

fn file_log() -> (
    tempfile::TempDir,
    std::path::PathBuf,
    TransparencyLogAdapter,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("log.db");
    let log = TransparencyLogAdapter::open(&path, 7).unwrap();
    (dir, path, log)
}

fn drop_table(path: &std::path::Path) {
    // A second connection removes the table: the next write fails for real.
    Connection::open(path)
        .unwrap()
        .execute_batch("DROP TABLE transparency_log;")
        .unwrap();
}

fn panic_text(result: std::thread::Result<impl Sized>) -> String {
    let payload = result.err().expect("must panic");
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_default()
}

fn routed_frame() -> IacFrame {
    IacFrame {
        frame_id: [9u8; 16],
        timestamp_ns: 0,
        logical_clock: 0,
        from: FrameAddress {
            spirit_id: SpiritId::from("a"),
            host_id: None,
            role: None,
        },
        to: smallvec![FrameAddress {
            spirit_id: SpiritId::from("b"),
            host_id: None,
            role: None,
        }],
        kind: AbiKind::TaskAssign,
        intent: IntentClass::Standard,
        payload: FramePayload::TaskAssign(TaskAssignPayload {
            goal: "g".into(),
            scope: vec![],
            success_criteria: "c".into(),
            posture_preferences: Default::default(),
            prior_distillate_ref: None,
        }),
        auto_marker: FrameOrigin::HumanAuthored,
        consent_envelope: None,
        intent_lineage: IntentLineage::default(),
    }
}

/// Plausible bug: the new writer drops the correlation or the fixed kind, so
/// reconciliation cannot pair the rows of one write.
#[test]
fn correlated_mcp_write_row_is_written_with_fixed_kind() {
    let (_dir, _path, log) = file_log();
    let ok: Result<LogBeforeDeliver<()>, AuditAppendError> = log.try_append_mcp_write_row(
        3,
        None,
        CALL_ID,
        INTENT,
        b"{\"a\":1}",
        FrameOrigin::SpiritAuto,
    );
    assert!(ok.is_ok());
    let rows = log
        .query_frames(FrameFilter {
            correlation_id: Some(CALL_ID.into()),
            ..FrameFilter::default()
        })
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].kind, FrameKind::McpInvocation);
    assert_eq!(rows[0].intent, INTENT);
    assert_eq!(rows[0].correlation_id.as_deref(), Some(CALL_ID));
}

/// Plausible bug: the new method still panics (or swallows) on a SQLite write
/// failure, so the caller cannot fail closed.
#[test]
fn write_failure_returns_err_and_never_panics() {
    let (_dir, path, log) = file_log();
    drop_table(&path);
    let result = catch_unwind(AssertUnwindSafe(|| {
        log.try_append_mcp_write_row(3, None, CALL_ID, INTENT, b"{}", FrameOrigin::SpiritAuto)
    }));
    let outcome = result.expect("a write failure must not panic");
    assert_eq!(outcome.err(), Some(AuditAppendError::WriteFailed));
    // The failure text is not carried by the error.
    assert_eq!(
        AuditAppendError::WriteFailed.to_string(),
        "transparency log write failed"
    );
}

/// Plausible bug: the panicking wrappers lose their I2 halt after the core split.
#[test]
fn panicking_wrapper_still_panics_on_the_same_failure() {
    let (_dir, path, log) = file_log();
    drop_table(&path);
    let text = panic_text(catch_unwind(AssertUnwindSafe(|| {
        log.insert_frame_event(
            FrameKind::TaskAssign,
            3,
            None,
            "x",
            b"p",
            FrameOrigin::HumanAuthored,
        )
    })));
    assert!(
        text.contains("MAOS kernel panic — Transparency Log write failed"),
        "{text}"
    );
}

/// Existing behaviour pinned (shared core): a supplied id already present is the
/// typed `Duplicate`, never a halt. Plausible bug: the core split turns the
/// duplicate-primary-key arm into a write failure.
#[test]
fn supplied_id_duplicate_stays_typed() {
    let (_dir, _path, log) = file_log();
    // Kernel-minted ids cannot be forced to collide, so use the shared core's
    // supplied-id path against the id the fallible writer just minted.
    log.try_append_mcp_write_row(3, None, CALL_ID, INTENT, b"{}", FrameOrigin::SpiritAuto)
        .unwrap();
    let first = log.last_frame_id();
    // The explicit-id writer shares the core; its duplicate arm must be intact.
    let again = log.insert_frame_event_with_id(
        Some(first),
        FrameKind::McpInvocation,
        3,
        "",
        "",
        None,
        INTENT,
        b"{}",
        FrameOrigin::SpiritAuto,
    );
    assert_eq!(again.into_inner(), FrameRowWrite::Duplicate);
    // The row written by the fallible path is the one the id collided with.
    assert_eq!(log.last_frame_id(), first);
}

/// Existing behaviour pinned: a consent rupture with a supplied id returns the
/// typed duplicate instead of halting.
#[test]
fn consent_rupture_supplied_id_duplicate_is_typed() {
    let (_dir, _path, log) = file_log();
    let id = Some([5u8; 16]);
    let write = |l: &TransparencyLogAdapter| {
        l.insert_consent_rupture(id, "a", "b", "rupture", b"{}", FrameOrigin::Kernel, None)
            .into_inner()
    };
    assert_eq!(write(&log), FrameRowWrite::Written);
    assert_eq!(write(&log), FrameRowWrite::Duplicate);
}

/// Plausible bug: a writer loses its `deny_distillate` call (the I11 forgery
/// witnesses; the one-site plants remove the call from one writer each).
#[test]
fn every_public_writer_denies_a_distillate() {
    let (_dir, _path, log) = file_log();
    let generic = panic_text(catch_unwind(AssertUnwindSafe(|| {
        log.insert_frame_event_with_correlation(
            FrameKind::Distillate,
            1,
            None,
            CALL_ID,
            "forged",
            b"{}",
            FrameOrigin::SpiritAuto,
        )
    })));
    let by_id = panic_text(catch_unwind(AssertUnwindSafe(|| {
        log.insert_frame_event_with_id(
            None,
            FrameKind::Distillate,
            1,
            "",
            "",
            None,
            "forged",
            b"{}",
            FrameOrigin::SpiritAuto,
        )
    })));
    let routed = panic_text(catch_unwind(AssertUnwindSafe(|| {
        log.insert_routed_frame(
            &routed_frame(),
            FrameKind::Distillate,
            1,
            None,
            "forged",
            b"{}",
            &[],
        )
    })));
    for text in [generic, by_id, routed] {
        assert!(text.contains("MAOS I11 enforcement"), "{text}");
    }
    // Nothing was written by any denied attempt.
    assert!(log.query_frames(FrameFilter::default()).unwrap().is_empty());
}

/// Structural control: the new API has no `FrameKind` parameter and its
/// signature is the shared contract. Plausible bug: a `kind` parameter is added
/// and a caller can route a Distillate through the fallible path.
#[test]
fn try_append_has_no_kind_parameter() {
    let _: fn(
        &TransparencyLogAdapter,
        u32,
        Option<&[u8; 32]>,
        &str,
        &str,
        &[u8],
        FrameOrigin,
    ) -> Result<LogBeforeDeliver<()>, AuditAppendError> =
        TransparencyLogAdapter::try_append_mcp_write_row;
    let source = include_str!("../src/adapter/transparency_log.rs");
    let start = source
        .find("pub fn try_append_mcp_write_row(")
        .expect("method present");
    let end = start + source[start..].find(") ->").expect("signature end");
    assert!(!source[start..end].contains("FrameKind"));
}
