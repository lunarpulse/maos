//! Story 43.4 and 43.5 — what the durable projection reads of the rows a directed task now leaves, over a real
//! Transparency Log: the accept row opens a window, only the four terminal rows close it, a reply row and an orphan row
//! (keyed by the attempt, not the task) and the `claims_retired` and `store_opened` rows end nothing, and a row repaired
//! at boot (pid 0) is read as an accept like any other.
#![cfg(feature = "iac-reader")]

use std::sync::Arc;

use maos_domain::invariants::i3::FrameOrigin;
use maos_iac::adapter::mailbox::{reply_correlation, ReplyLabel};
use maos_iac::{FrameKind, TransparencyLogAdapter};
use maos_telemetry::durable_projection::iac_source::IacAuditSource;
use maos_telemetry::durable_projection::{AuditSource, RowFact};

fn row(
    log: &TransparencyLogAdapter,
    kind: FrameKind,
    pid: u32,
    correlation: &str,
    intent: &str,
    body: &str,
) {
    let _ = log.insert_frame_event_with_correlation(
        kind,
        pid,
        None,
        correlation,
        intent,
        body.as_bytes(),
        FrameOrigin::Kernel,
    );
}

#[test]
fn only_the_four_terminal_rows_end_a_task_and_a_repaired_row_is_an_accept() {
    let log = Arc::new(TransparencyLogAdapter::open_in_memory(0x43_04));
    let task = ulid::Ulid::new();
    let attempt = ulid::Ulid::new();
    // A row repaired at boot, before any Spirit had a pid.
    row(
        &log,
        FrameKind::TelemetryEvent,
        0,
        "c",
        &format!("task.{task}:accepted"),
        "{}",
    );
    // The attempt's reply row and orphan row, then the metadata rows, then the terminal row.
    row(
        &log,
        FrameKind::TaskComplete,
        7,
        &reply_correlation(ReplyLabel::Task, attempt.to_bytes()),
        "standard",
        "{}",
    );
    row(
        &log,
        FrameKind::TaskComplete,
        7,
        "c2",
        "task.orphaned",
        &format!("{{\"task_id\":\"turn:{attempt}\"}}"),
    );
    row(
        &log,
        FrameKind::TelemetryEvent,
        0,
        "c3",
        &format!("task.{task}:claims_retired"),
        "{}",
    );
    row(
        &log,
        FrameKind::TelemetryEvent,
        0,
        "c4",
        "task.store:opened",
        "{}",
    );
    row(
        &log,
        FrameKind::TelemetryEvent,
        0,
        "c5",
        &format!("task.{task}:completed"),
        "{}",
    );

    let source = IacAuditSource::new(Arc::clone(&log), Arc::new(|_| None));
    let facts: Vec<RowFact> = source
        .read_after(0, 100)
        .expect("read")
        .into_iter()
        .map(|row| row.fact)
        .collect();
    let ends = facts
        .iter()
        .filter(|fact| matches!(fact, RowFact::TaskEnded { .. }))
        .count();
    let accepts = facts
        .iter()
        .filter(|fact| matches!(fact, RowFact::TaskAccepted { .. }))
        .count();
    assert_eq!((accepts, ends), (1, 1), "{facts:?}");
    assert!(!facts.iter().any(|fact| matches!(fact, RowFact::Malformed)));
}
