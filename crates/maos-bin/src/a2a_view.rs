#![forbid(unsafe_code)]

//! Story 23-5 (D-23-5-19, -21) — how a 22-4 directed task reads on the A2A v1.0 wire.
//!
//! Pure functions, no I/O: the mapping of a [`TaskRecord`] to the served `Task`, the ISO 8601
//! timestamps, and `ListTasks` filtering and paging. Nothing here can put an internal
//! identifier on the wire: the Spirit id, halt id and reason codes are never read.

use crate::directed_task::{TaskRecord, TaskState};
use maos_a2a_http::types::{Artifact, Task, TaskPage, TaskState as WireState};
use maos_a2a_http::{A2aError, ListTasksRequest};

/// The status text of a task a kernel halt stopped (a fixed word, never the halt id).
pub const STATUS_HALTED: &str = "halted";
/// The id of the one artifact a completed task carries.
pub const RESULT_ARTIFACT: &str = "result";
/// The `metadata` key under which an ended task publishes when its message id stops naming it (Story 43.3):
/// a message id retried after this time is a new request. A task that is still alive carries no window.
pub const REPLAY_UNTIL_KEY: &str = "replayUntil";

/// The `contextId` of a task: minted by this server, derived from the task id so it is the
/// same after a restart.
pub fn context_id(task_id: &str) -> String {
    format!("ctx-{task_id}")
}

/// `YYYY-MM-DDTHH:MM:SS.mmmZ` of nanoseconds since the UNIX epoch.
pub fn iso_ms(ns: u64) -> String {
    let ms = ns / 1_000_000;
    let (secs, millis) = (ms / 1000, ms % 1000);
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    // Howard Hinnant's civil-from-days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Whether `text` is exactly the shape [`iso_ms`] writes (so string order is time order).
pub fn is_iso_ms(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 24
        && bytes.iter().enumerate().all(|(i, b)| match i {
            4 | 7 => *b == b'-',
            10 => *b == b'T',
            13 | 16 => *b == b':',
            19 => *b == b'.',
            23 => *b == b'Z',
            _ => b.is_ascii_digit(),
        })
}

/// The v1.0 state of a 22-4 state (D-23-5-19 A).
pub fn wire_state(state: TaskState) -> WireState {
    match state {
        TaskState::Queued => WireState::Submitted,
        TaskState::Running => WireState::Working,
        TaskState::Completed => WireState::Completed,
        TaskState::Halted | TaskState::Failed | TaskState::Orphaned | TaskState::Interrupted => {
            WireState::Failed
        }
    }
}

/// Whether the task can no longer change.
pub fn is_terminal(state: TaskState) -> bool {
    !matches!(state, TaskState::Queued | TaskState::Running)
}

/// A task as the peer that owns it sees it. `history` is omitted: the inbound text is not
/// kept once the task has started.
pub fn task_view(record: &TaskRecord, include_artifacts: bool) -> Task {
    let artifacts = match (&record.result, record.state) {
        (Some(text), TaskState::Completed) if include_artifacts => vec![Artifact {
            artifact_id: RESULT_ARTIFACT.to_owned(),
            parts: vec![text.clone()],
        }],
        _ => Vec::new(),
    };
    Task {
        id: record.task_id.clone(),
        context_id: context_id(&record.task_id),
        state: wire_state(record.state),
        status_text: (record.state == TaskState::Halted).then(|| STATUS_HALTED.to_owned()),
        timestamp: Some(iso_ms(record.ended_ns.unwrap_or(record.accepted_ns))),
        artifacts,
        history: Vec::new(),
        metadata: record
            .replay_until_ns
            .map(|until| serde_json::json!({ REPLAY_UNTIL_KEY: iso_ms(until) })),
    }
}

/// One `ListTasks` page over `records` (the peer's own tasks on one alias, newest first).
///
/// The cursor is an offset into the filtered list, written `o<n>`; anything else is
/// `InvalidParams`.
///
/// # Errors
/// [`A2aError::InvalidParams`] for a malformed cursor or timestamp.
pub fn page(records: &[TaskRecord], request: &ListTasksRequest) -> Result<TaskPage, A2aError> {
    if request
        .status_timestamp_after
        .as_deref()
        .is_some_and(|after| !is_iso_ms(after))
    {
        return Err(A2aError::InvalidParams);
    }
    let offset = match request.page_token.as_deref() {
        None | Some("") => 0usize,
        Some(token) => token
            .strip_prefix('o')
            .filter(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|digits| digits.parse().ok())
            .ok_or(A2aError::InvalidParams)?,
    };
    let kept: Vec<&TaskRecord> = records
        .iter()
        .filter(|record| {
            request
                .context_id
                .as_deref()
                .is_none_or(|wanted| wanted == context_id(&record.task_id))
        })
        .filter(|record| {
            request
                .status
                .is_none_or(|wanted| wanted == wire_state(record.state))
        })
        .filter(|record| {
            request
                .status_timestamp_after
                .as_deref()
                .is_none_or(|after| {
                    iso_ms(record.ended_ns.unwrap_or(record.accepted_ns)).as_str() > after
                })
        })
        .collect();
    let size = request.page_size.max(1) as usize;
    let tasks: Vec<Task> = kept
        .iter()
        .skip(offset)
        .take(size)
        .map(|record| task_view(record, request.include_artifacts))
        .collect();
    let next_page_token = if offset.saturating_add(tasks.len()) < kept.len() {
        format!("o{}", offset + tasks.len())
    } else {
        String::new()
    };
    Ok(TaskPage {
        page_size: u32::try_from(tasks.len()).unwrap_or(u32::MAX),
        total_size: u32::try_from(kept.len()).unwrap_or(u32::MAX),
        tasks,
        next_page_token,
    })
}
