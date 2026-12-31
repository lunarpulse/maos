#![forbid(unsafe_code)]

//! Story 23-5 (D-23-5-19, -21) — how a 22-4 directed task reads on the A2A v1.0 wire.
//!
//! Pure functions, no I/O: the mapping of a [`TaskRecord`] and its word (`maos-reach`, Story 39.2) to the served
//! `Task`, the ISO 8601 timestamps, and `ListTasks` filtering and paging. Nothing here can put an internal
//! identifier on the wire: the Spirit id and halt id are never read, and a reason is one of the word's closed set.

use crate::directed_task::{Outside, TaskRecord};
use maos_a2a_http::types::{Artifact, Task, TaskPage, TaskState as WireState};
use maos_a2a_http::{A2aError, ListTasksRequest};
use maos_reach::{A2aState, Block, Retry};
use serde_json::Value;

/// The extension under whose URI a task's `metadata` says what holds it or why it ended, served only when the
/// request activated it (contract `wire.a2a.extension_activation`).
pub use maos_a2a_http::NEEDS_OPERATOR_EXTENSION;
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

/// The wire state of a word.
pub fn wire_state(state: A2aState) -> WireState {
    match state {
        A2aState::Submitted => WireState::Submitted,
        A2aState::Working => WireState::Working,
        A2aState::InputRequired => WireState::InputRequired,
        A2aState::Completed => WireState::Completed,
        A2aState::Failed => WireState::Failed,
        A2aState::Rejected => WireState::Rejected,
    }
}

/// Whether a blocking `SendMessage` answers with this word: a terminal or an interrupted state
/// (`specification.md:446`) and, as a stated deviation, a queued task that waits behind a held Spirit.
pub fn answers_now(outside: &Outside) -> bool {
    match outside.word.a2a {
        A2aState::Completed | A2aState::Failed | A2aState::Rejected | A2aState::InputRequired => {
            true
        }
        A2aState::Submitted => outside.word.blocked_by.is_some(),
        A2aState::Working => false,
    }
}

fn block(block: Block) -> &'static str {
    match block {
        Block::Halt => "halt",
        Block::Approval => "approval",
    }
}

/// The extension's object: a member is present only when it has a value.
pub(crate) fn retry_code(retry: Retry) -> &'static str {
    match retry {
        Retry::Safe => "safe",
        Retry::Unknown => "unknown",
        Retry::No => "no",
    }
}

/// The `needs-operator` object: what holds a task or why it ended, in closed codes. Both faces serve it.
pub(crate) fn needs_operator(outside: &Outside) -> serde_json::Map<String, Value> {
    let word = &outside.word;
    let retry = word.retry.map(retry_code);
    [
        ("reason", word.reason.map(Value::from)),
        ("retry", retry.map(Value::from)),
        ("kind", word.kind.map(block).map(Value::from)),
        (
            "resolver",
            word.resolver_operator.then(|| "operator".into()),
        ),
        (
            "callerInput",
            word.caller_input_refused.then(|| "not_accepted".into()),
        ),
        (
            "heldSince",
            outside.held_since_ns.map(|ns| iso_ms(ns).into()),
        ),
        ("blockedBy", word.blocked_by.map(block).map(Value::from)),
    ]
    .into_iter()
    .filter_map(|(name, value)| value.map(|value| (name.to_owned(), value)))
    .collect()
}

/// A task as the peer that owns it sees it: the word's state and fixed phrase. `history` is omitted: the inbound text
/// is not kept once the task has started. `describe` is whether the request activated [`NEEDS_OPERATOR_EXTENSION`].
pub fn task_view(
    record: &TaskRecord,
    outside: &Outside,
    include_artifacts: bool,
    describe: bool,
) -> Task {
    let artifacts = match &record.result {
        Some(text) if include_artifacts && outside.word.a2a == A2aState::Completed => {
            vec![Artifact {
                artifact_id: RESULT_ARTIFACT.to_owned(),
                parts: vec![text.clone()],
            }]
        }
        _ => Vec::new(),
    };
    let mut metadata = serde_json::Map::new();
    if let Some(until) = record.replay_until_ns {
        metadata.insert(REPLAY_UNTIL_KEY.to_owned(), iso_ms(until).into());
    }
    if describe {
        let object = needs_operator(outside);
        if !object.is_empty() {
            metadata.insert(NEEDS_OPERATOR_EXTENSION.to_owned(), object.into());
        }
    }
    Task {
        id: record.task_id.clone(),
        context_id: context_id(&record.task_id),
        state: wire_state(outside.word.a2a),
        status_text: Some(outside.word.phrase.text().to_owned()),
        timestamp: Some(iso_ms(record.ended_ns.unwrap_or(record.accepted_ns))),
        artifacts,
        history: Vec::new(),
        metadata: (!metadata.is_empty()).then(|| metadata.into()),
    }
}

/// One `ListTasks` page over `records` (the peer's own tasks on one alias with their words, newest first). The status
/// filter applies to the word.
///
/// The cursor is an offset into the filtered list, written `o<n>`; anything else is
/// `InvalidParams`.
///
/// # Errors
/// [`A2aError::InvalidParams`] for a malformed cursor or timestamp.
pub fn page(
    records: &[(TaskRecord, Outside)],
    request: &ListTasksRequest,
    describe: bool,
) -> Result<TaskPage, A2aError> {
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
    let kept: Vec<&(TaskRecord, Outside)> = records
        .iter()
        .filter(|(record, _)| {
            request
                .context_id
                .as_deref()
                .is_none_or(|wanted| wanted == context_id(&record.task_id))
        })
        .filter(|(_, outside)| {
            request
                .status
                .is_none_or(|wanted| wanted == wire_state(outside.word.a2a))
        })
        .filter(|(record, _)| {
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
        .map(|(record, outside)| task_view(record, outside, request.include_artifacts, describe))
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
