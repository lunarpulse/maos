//! The v1.0 values this binding serves (`specification/a2a.proto`, ProtoJSON:
//! camelCase members, `SCREAMING_SNAKE_CASE` enums, unset optionals absent).

use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TaskState {
    Submitted,
    Working,
    Completed,
    Failed,
    Canceled,
    InputRequired,
    Rejected,
    AuthRequired,
}

impl TaskState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Submitted => "TASK_STATE_SUBMITTED",
            Self::Working => "TASK_STATE_WORKING",
            Self::Completed => "TASK_STATE_COMPLETED",
            Self::Failed => "TASK_STATE_FAILED",
            Self::Canceled => "TASK_STATE_CANCELED",
            Self::InputRequired => "TASK_STATE_INPUT_REQUIRED",
            Self::Rejected => "TASK_STATE_REJECTED",
            Self::AuthRequired => "TASK_STATE_AUTH_REQUIRED",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "TASK_STATE_SUBMITTED" => Self::Submitted,
            "TASK_STATE_WORKING" => Self::Working,
            "TASK_STATE_COMPLETED" => Self::Completed,
            "TASK_STATE_FAILED" => Self::Failed,
            "TASK_STATE_CANCELED" => Self::Canceled,
            "TASK_STATE_INPUT_REQUIRED" => Self::InputRequired,
            "TASK_STATE_REJECTED" => Self::Rejected,
            "TASK_STATE_AUTH_REQUIRED" => Self::AuthRequired,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artifact {
    pub artifact_id: String,
    /// Text parts only.
    pub parts: Vec<String>,
}

/// The inbound message kept in history (always `ROLE_USER`, text parts).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryMessage {
    pub message_id: String,
    pub parts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub id: String,
    pub context_id: String,
    pub state: TaskState,
    /// Fixed status text (e.g. `halted`); never an internal detail.
    pub status_text: Option<String>,
    /// ISO 8601 UTC, millisecond precision.
    pub timestamp: Option<String>,
    pub artifacts: Vec<Artifact>,
    pub history: Vec<HistoryMessage>,
    /// The task's `metadata` object on the wire (A2A v1.0 `Task.metadata`): extra, optional facts such as the
    /// idempotency replay window. `None` omits the field.
    pub metadata: Option<Value>,
}

fn text_parts(parts: &[String]) -> Value {
    Value::Array(parts.iter().map(|t| json!({ "text": t })).collect())
}

impl Task {
    pub fn to_value(&self) -> Value {
        let mut status = serde_json::Map::new();
        status.insert("state".into(), json!(self.state.as_str()));
        if let Some(text) = &self.status_text {
            status.insert(
                "message".into(),
                json!({
                    "messageId": format!("{}-status", self.id),
                    "role": "ROLE_AGENT",
                    "parts": [{ "text": text }],
                }),
            );
        }
        if let Some(ts) = &self.timestamp {
            status.insert("timestamp".into(), json!(ts));
        }
        let mut task = serde_json::Map::new();
        task.insert("id".into(), json!(self.id));
        task.insert("contextId".into(), json!(self.context_id));
        task.insert("status".into(), Value::Object(status));
        if !self.artifacts.is_empty() {
            task.insert(
                "artifacts".into(),
                Value::Array(
                    self.artifacts
                        .iter()
                        .map(|a| json!({ "artifactId": a.artifact_id, "parts": text_parts(&a.parts) }))
                        .collect(),
                ),
            );
        }
        if let Some(metadata) = &self.metadata {
            task.insert("metadata".into(), metadata.clone());
        }
        if !self.history.is_empty() {
            task.insert(
                "history".into(),
                Value::Array(
                    self.history
                        .iter()
                        .map(|m| {
                            json!({
                                "messageId": m.message_id,
                                "role": "ROLE_USER",
                                "parts": text_parts(&m.parts),
                            })
                        })
                        .collect(),
                ),
            );
        }
        Value::Object(task)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskPage {
    pub tasks: Vec<Task>,
    /// Always present on the wire; `""` on the last page.
    pub next_page_token: String,
    pub page_size: u32,
    pub total_size: u32,
}

impl TaskPage {
    pub fn to_value(&self) -> Value {
        json!({
            "tasks": self.tasks.iter().map(Task::to_value).collect::<Vec<_>>(),
            "nextPageToken": self.next_page_token,
            "pageSize": self.page_size,
            "totalSize": self.total_size,
        })
    }
}
