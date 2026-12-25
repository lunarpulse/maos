//! Story 23-5 (D-23-5-19, -21) — the wire reading of a directed task: states, fixed texts,
//! timestamps and `ListTasks` paging. Pure functions: no listener, no clock, no network.
#![cfg(feature = "online-adapters")]

use maos_a2a_http::types::TaskState as Wire;
use maos_a2a_http::{A2aError, ListTasksRequest};
use maos_bin::a2a_view::{context_id, is_iso_ms, iso_ms, page, task_view};
use maos_bin::directed_task::{TaskHalt, TaskRecord, TaskState};

fn record(id: &str, state: TaskState, accepted_ns: u64) -> TaskRecord {
    TaskRecord {
        task_id: id.to_owned(),
        spirit_id: "mira-internal".to_owned(),
        origin: "a2a".to_owned(),
        actor: "acme".to_owned(),
        state,
        result: None,
        halt: None,
        reason: None,
        accepted_ns,
        ended_ns: None,
        operation_id: None,
        replay_until_ns: None,
    }
}

fn list(page_size: u32) -> ListTasksRequest {
    ListTasksRequest {
        context_id: None,
        status: None,
        page_size,
        page_token: None,
        history_length: None,
        status_timestamp_after: None,
        include_artifacts: true,
    }
}

#[test]
fn timestamps_are_iso_8601_utc_milliseconds() {
    assert_eq!(iso_ms(0), "1970-01-01T00:00:00.000Z");
    // 2024-02-29T12:34:56.789Z (a leap day).
    assert_eq!(
        iso_ms(1_709_210_096_789_000_000),
        "2024-02-29T12:34:56.789Z"
    );
    assert!(is_iso_ms(&iso_ms(1_709_210_096_789_000_000)));
    assert!(!is_iso_ms("2024-02-29T12:34:56Z"));
    assert!(!is_iso_ms("2024-02-29 12:34:56.789Z"));
}

#[test]
fn states_map_and_nothing_internal_leaves() {
    let mut halted = record("t-halt", TaskState::Halted, 1_000_000_000);
    halted.halt = Some(TaskHalt {
        halt_id: "HALT-CANARY".to_owned(),
        state: "open".to_owned(),
    });
    halted.reason = Some("REASON-CANARY".to_owned());
    let view = task_view(&halted, true);
    assert_eq!(view.state, Wire::Failed);
    assert_eq!(view.status_text.as_deref(), Some("halted"));
    let wire = serde_json::to_string(&view.to_value()).unwrap();
    for canary in ["HALT-CANARY", "REASON-CANARY", "mira-internal"] {
        assert!(!wire.contains(canary), "{canary} leaked: {wire}");
    }

    let mut done = record("t-done", TaskState::Completed, 1_000_000_000);
    done.result = Some("the answer".to_owned());
    done.ended_ns = Some(2_000_000_000);
    let view = task_view(&done, true);
    assert_eq!(view.state, Wire::Completed);
    assert_eq!(view.artifacts.len(), 1);
    assert_eq!(view.artifacts[0].artifact_id, "result");
    assert_eq!(view.artifacts[0].parts, vec!["the answer".to_owned()]);
    assert_eq!(view.timestamp.as_deref(), Some("1970-01-01T00:00:02.000Z"));
    assert!(task_view(&done, false).artifacts.is_empty());
    assert_eq!(view.context_id, context_id("t-done"));

    for (state, wire) in [
        (TaskState::Queued, Wire::Submitted),
        (TaskState::Running, Wire::Working),
        (TaskState::Failed, Wire::Failed),
        (TaskState::Orphaned, Wire::Failed),
        (TaskState::Interrupted, Wire::Failed),
    ] {
        assert_eq!(task_view(&record("t", state, 1), true).state, wire);
    }
}

#[test]
fn paging_is_an_opaque_offset_cursor_over_the_filtered_list() {
    let records: Vec<TaskRecord> = (0..5u64)
        .rev()
        .map(|n| record(&format!("t{n}"), TaskState::Queued, (n + 1) * 1_000_000_000))
        .collect();
    let first = page(&records, &list(2)).unwrap();
    assert_eq!(
        first
            .tasks
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        ["t4", "t3"]
    );
    assert_eq!((first.page_size, first.total_size), (2, 5));
    assert_eq!(first.next_page_token, "o2");

    let mut request = list(2);
    request.page_token = Some("o4".to_owned());
    let last = page(&records, &request).unwrap();
    assert_eq!(last.tasks.len(), 1);
    assert_eq!(last.next_page_token, "");

    for bad in ["o", "x2", "o-1", "2", "o2 "] {
        let mut request = list(2);
        request.page_token = Some(bad.to_owned());
        assert_eq!(
            page(&records, &request),
            Err(A2aError::InvalidParams),
            "{bad}"
        );
    }
}

#[test]
fn list_filters_by_context_status_and_time() {
    let mut done = record("t-done", TaskState::Completed, 1_000_000_000);
    done.ended_ns = Some(5_000_000_000);
    let records = vec![done, record("t-queued", TaskState::Queued, 2_000_000_000)];

    let mut request = list(10);
    request.status = Some(Wire::Completed);
    assert_eq!(page(&records, &request).unwrap().total_size, 1);

    let mut request = list(10);
    request.context_id = Some(context_id("t-queued"));
    let only = page(&records, &request).unwrap();
    assert_eq!(only.tasks[0].id, "t-queued");

    let mut request = list(10);
    request.status_timestamp_after = Some("1970-01-01T00:00:03.000Z".to_owned());
    let late = page(&records, &request).unwrap();
    assert_eq!(late.tasks.len(), 1);
    assert_eq!(late.tasks[0].id, "t-done");

    request.status_timestamp_after = Some("yesterday".to_owned());
    assert_eq!(page(&records, &request), Err(A2aError::InvalidParams));
}
