//! Strict, bounded JSON-RPC 2.0 envelope and v1.0 parameter parsing.
//!
//! Everything caller-supplied is validated here before any backend sees it:
//! size, nesting, duplicate keys, unknown members, id alphabet, part count,
//! text size and control characters. Nothing is fetched or interpreted.

use serde_json::{Map, Value};

use crate::error::A2aError;
use crate::types::TaskState;

pub const VERSION_HEADER: &str = "A2A-Version";

/// Every bound the parser enforces (values are the story's Dev Notes limits).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_body_bytes: usize,
    pub max_parts: usize,
    /// Total text bytes of one message.
    pub max_text_bytes: usize,
    pub max_id_len: usize,
    pub max_depth: usize,
    pub default_page_size: u32,
    pub max_page_size: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_body_bytes: 64 * 1024,
            max_parts: 8,
            max_text_bytes: 32 * 1024,
            max_id_len: 128,
            max_depth: 16,
            default_page_size: 50,
            max_page_size: 100,
        }
    }
}

/// `A2A-Version` (§3.6): absent or empty means 0.3 and is refused; `1.0`
/// and `1.0.<patch>` are accepted; patch numbers are not negotiated.
pub fn check_version(header: Option<&str>) -> Result<(), A2aError> {
    let v = header.map(str::trim).unwrap_or("");
    let mut it = v.split('.');
    let digits = |s: Option<&str>| -> Option<u32> {
        let s = s?;
        if s.is_empty() || s.len() > 6 || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse().ok()
    };
    let major = digits(it.next());
    let minor = digits(it.next());
    let patch_ok = match it.next() {
        None => true,
        Some(p) => digits(Some(p)).is_some() && it.next().is_none(),
    };
    if major == Some(1) && minor == Some(0) && patch_ok {
        Ok(())
    } else {
        Err(A2aError::VersionNotSupported)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestId {
    Str(String),
    Int(i64),
}

impl RequestId {
    pub fn to_value(&self) -> Value {
        match self {
            Self::Str(s) => Value::String(s.clone()),
            Self::Int(i) => Value::Number((*i).into()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Method {
    SendMessage,
    GetTask,
    ListTasks,
    CancelTask,
    SendStreamingMessage,
    SubscribeToTask,
    CreateTaskPushNotificationConfig,
    GetTaskPushNotificationConfig,
    ListTaskPushNotificationConfigs,
    DeleteTaskPushNotificationConfig,
    GetExtendedAgentCard,
}

impl Method {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "SendMessage" => Self::SendMessage,
            "GetTask" => Self::GetTask,
            "ListTasks" => Self::ListTasks,
            "CancelTask" => Self::CancelTask,
            "SendStreamingMessage" => Self::SendStreamingMessage,
            "SubscribeToTask" => Self::SubscribeToTask,
            "CreateTaskPushNotificationConfig" => Self::CreateTaskPushNotificationConfig,
            "GetTaskPushNotificationConfig" => Self::GetTaskPushNotificationConfig,
            "ListTaskPushNotificationConfigs" => Self::ListTaskPushNotificationConfigs,
            "DeleteTaskPushNotificationConfig" => Self::DeleteTaskPushNotificationConfig,
            "GetExtendedAgentCard" => Self::GetExtendedAgentCard,
            _ => return None,
        })
    }

    /// The error a method this binding does not implement maps to, or `None`
    /// for the four served methods.
    pub const fn unsupported(self) -> Option<A2aError> {
        match self {
            Self::SendMessage | Self::GetTask | Self::ListTasks | Self::CancelTask => None,
            Self::SendStreamingMessage | Self::SubscribeToTask | Self::GetExtendedAgentCard => {
                Some(A2aError::UnsupportedOperation)
            }
            Self::CreateTaskPushNotificationConfig
            | Self::GetTaskPushNotificationConfig
            | Self::ListTaskPushNotificationConfigs
            | Self::DeleteTaskPushNotificationConfig => {
                Some(A2aError::PushNotificationNotSupported)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub id: RequestId,
    pub method: Method,
    pub params: Value,
}

/// A refused envelope: the id is echoed only when it was itself valid.
#[derive(Debug, Clone, PartialEq)]
pub struct Rejection {
    pub id: Option<RequestId>,
    pub error: A2aError,
}

fn reject(id: Option<RequestId>, error: A2aError) -> Rejection {
    Rejection { id, error }
}

/// A shape accepted for ids: ASCII alphanumerics and `- _ . : ~`, non-empty, bounded.
pub fn valid_id(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'~'))
}

pub fn parse_request(body: &[u8], limits: &Limits) -> Result<Request, Rejection> {
    if body.len() > limits.max_body_bytes || crate::strict::max_depth(body) > limits.max_depth {
        return Err(reject(None, A2aError::InvalidRequest));
    }
    let value = crate::strict::parse(body).map_err(|_| reject(None, A2aError::ParseError))?;
    let obj = match value {
        Value::Object(o) => o,
        // Batches (arrays) and scalars are not supported.
        _ => return Err(reject(None, A2aError::InvalidRequest)),
    };
    let id = match obj.get("id") {
        Some(Value::String(s)) if valid_id(s, limits.max_id_len) => RequestId::Str(s.clone()),
        Some(Value::Number(n)) if n.is_i64() => RequestId::Int(n.as_i64().unwrap_or(0)),
        _ => return Err(reject(None, A2aError::InvalidRequest)),
    };
    let some_id = Some(id.clone());
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(reject(some_id, A2aError::InvalidRequest));
    }
    if obj
        .keys()
        .any(|k| !matches!(k.as_str(), "jsonrpc" | "id" | "method" | "params"))
    {
        return Err(reject(some_id, A2aError::InvalidRequest));
    }
    let name = obj
        .get("method")
        .and_then(Value::as_str)
        .ok_or_else(|| reject(some_id.clone(), A2aError::InvalidRequest))?;
    let method =
        Method::parse(name).ok_or_else(|| reject(some_id.clone(), A2aError::MethodNotFound))?;
    let params = obj.get("params").cloned().unwrap_or(Value::Null);
    Ok(Request { id, method, params })
}

// ---------------------------------------------------------------- params

fn object<'a>(v: &'a Value, allowed: &[&str]) -> Result<&'a Map<String, Value>, A2aError> {
    let m = v.as_object().ok_or(A2aError::InvalidParams)?;
    if m.keys().any(|k| !allowed.contains(&k.as_str())) {
        return Err(A2aError::InvalidParams);
    }
    Ok(m)
}

fn opt_u32(m: &Map<String, Value>, key: &str) -> Result<Option<u32>, A2aError> {
    match m.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .map(Some)
            .ok_or(A2aError::InvalidParams),
    }
}

fn check_tenant(m: &Map<String, Value>) -> Result<(), A2aError> {
    match m.get("tenant") {
        None => Ok(()),
        Some(Value::String(s)) if s.is_empty() => Ok(()),
        _ => Err(A2aError::InvalidParams),
    }
}

fn text_ok(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
}

/// A validated inbound `SendMessage`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendRequest {
    pub message_id: String,
    /// Non-empty text parts, in order.
    pub parts: Vec<String>,
    pub return_immediately: bool,
    pub history_length: Option<u32>,
}

impl SendRequest {
    /// The parts joined by `\n`.
    pub fn text(&self) -> String {
        self.parts.join("\n")
    }
}

pub fn parse_send(params: &Value, limits: &Limits) -> Result<SendRequest, A2aError> {
    let m = object(params, &["message", "configuration", "metadata", "tenant"])?;
    check_tenant(m)?;
    if matches!(m.get("metadata"), Some(v) if !v.is_object() && !v.is_null()) {
        return Err(A2aError::InvalidParams);
    }
    let mut return_immediately = false;
    let mut history_length = None;
    if let Some(cfg) = m.get("configuration").filter(|v| !v.is_null()) {
        let c = object(
            cfg,
            &[
                "returnImmediately",
                "acceptedOutputModes",
                "historyLength",
                "taskPushNotificationConfig",
            ],
        )?;
        if matches!(c.get("taskPushNotificationConfig"), Some(v) if !v.is_null()) {
            return Err(A2aError::PushNotificationNotSupported);
        }
        return_immediately = match c.get("returnImmediately") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            _ => return Err(A2aError::InvalidParams),
        };
        history_length = opt_u32(c, "historyLength")?;
        match c.get("acceptedOutputModes") {
            None | Some(Value::Null) => {}
            Some(Value::Array(modes)) => {
                let mut names = Vec::with_capacity(modes.len());
                for mode in modes {
                    names.push(mode.as_str().ok_or(A2aError::InvalidParams)?);
                }
                if !names.is_empty() && !names.iter().any(|n| *n == "text/plain") {
                    return Err(A2aError::ContentTypeNotSupported);
                }
            }
            _ => return Err(A2aError::InvalidParams),
        }
    }
    let msg = m.get("message").ok_or(A2aError::InvalidParams)?;
    let mm = object(
        msg,
        &[
            "messageId",
            "role",
            "parts",
            "contextId",
            "taskId",
            "referenceTaskIds",
            "metadata",
            "extensions",
        ],
    )?;
    let message_id = match mm.get("messageId") {
        Some(Value::String(s)) if valid_id(s, limits.max_id_len) => s.clone(),
        _ => return Err(A2aError::InvalidParams),
    };
    if mm.get("role").and_then(Value::as_str) != Some("ROLE_USER") {
        return Err(A2aError::InvalidParams);
    }
    let raw_parts = mm
        .get("parts")
        .and_then(Value::as_array)
        .filter(|p| !p.is_empty() && p.len() <= limits.max_parts)
        .ok_or(A2aError::InvalidParams)?;
    let mut parts = Vec::with_capacity(raw_parts.len());
    let mut total = 0usize;
    for part in raw_parts {
        let p = object(
            part,
            &[
                "text",
                "url",
                "raw",
                "data",
                "filename",
                "mediaType",
                "metadata",
            ],
        )?;
        let has_other = ["url", "raw", "data"].iter().any(|k| p.contains_key(*k));
        if has_other {
            return Err(A2aError::ContentTypeNotSupported);
        }
        let text = p
            .get("text")
            .and_then(Value::as_str)
            .ok_or(A2aError::InvalidParams)?;
        total += text.len();
        if total > limits.max_text_bytes || !text_ok(text) {
            return Err(A2aError::InvalidParams);
        }
        parts.push(text.to_owned());
    }
    // Client-chosen context or task ids are refused: the server mints both.
    // maos-control: reach_caller_input
    for key in ["contextId", "taskId"] {
        match mm.get(key) {
            None | Some(Value::Null) => {}
            Some(Value::String(s)) if s.is_empty() => {}
            Some(Value::String(_)) => return Err(A2aError::HeldForOperator),
            Some(_) => return Err(A2aError::InvalidParams),
        }
    }
    for key in ["referenceTaskIds", "extensions"] {
        match mm.get(key) {
            None | Some(Value::Null) => {}
            Some(Value::Array(a)) if a.is_empty() => {}
            Some(Value::Array(_)) => return Err(A2aError::UnsupportedOperation),
            Some(_) => return Err(A2aError::InvalidParams),
        }
    }
    Ok(SendRequest {
        message_id,
        parts,
        return_immediately,
        history_length,
    })
}

/// A validated inbound `GetTask`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GetTaskRequest {
    pub id: String,
    /// The requested `historyLength`, parsed and passed through unchanged.
    /// The dispatcher does not apply it: the backend decides how much
    /// history to return.
    pub history_length: Option<u32>,
}

pub fn parse_get(params: &Value, limits: &Limits) -> Result<GetTaskRequest, A2aError> {
    let m = object(params, &["id", "historyLength", "tenant"])?;
    check_tenant(m)?;
    Ok(GetTaskRequest {
        id: task_id(m, limits)?,
        history_length: opt_u32(m, "historyLength")?,
    })
}

pub fn parse_cancel(params: &Value, limits: &Limits) -> Result<String, A2aError> {
    let m = object(params, &["id", "metadata", "tenant"])?;
    check_tenant(m)?;
    task_id(m, limits)
}

fn task_id(m: &Map<String, Value>, limits: &Limits) -> Result<String, A2aError> {
    match m.get("id") {
        Some(Value::String(s)) if valid_id(s, limits.max_id_len) => Ok(s.clone()),
        _ => Err(A2aError::InvalidParams),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListTasksRequest {
    pub context_id: Option<String>,
    pub status: Option<TaskState>,
    /// Already defaulted and clamped to `1..=max_page_size`.
    pub page_size: u32,
    pub page_token: Option<String>,
    pub history_length: Option<u32>,
    pub status_timestamp_after: Option<String>,
    pub include_artifacts: bool,
}

pub fn parse_list(params: &Value, limits: &Limits) -> Result<ListTasksRequest, A2aError> {
    // `params` may be omitted entirely for a plain list.
    let empty = Value::Object(Map::new());
    let params = if params.is_null() { &empty } else { params };
    let m = object(
        params,
        &[
            "contextId",
            "status",
            "pageSize",
            "pageToken",
            "historyLength",
            "statusTimestampAfter",
            "includeArtifacts",
            "tenant",
        ],
    )?;
    check_tenant(m)?;
    let opt_string =
        |key: &str, max: usize, charset: fn(u8) -> bool| -> Result<Option<String>, A2aError> {
            match m.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(s)) if s.is_empty() => Ok(None),
                Some(Value::String(s)) if s.len() <= max && s.bytes().all(charset) => {
                    Ok(Some(s.clone()))
                }
                _ => Err(A2aError::InvalidParams),
            }
        };
    let (id_chars, token_chars, ts_chars) = (
        id_char as fn(u8) -> bool,
        token_char as fn(u8) -> bool,
        ts_char as fn(u8) -> bool,
    );
    let status = match m.get("status") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s == "TASK_STATE_UNSPECIFIED" => None,
        Some(Value::String(s)) => Some(TaskState::parse(s).ok_or(A2aError::InvalidParams)?),
        _ => return Err(A2aError::InvalidParams),
    };
    let page_size = match m.get("pageSize") {
        None | Some(Value::Null) => limits.default_page_size,
        Some(v) => {
            let n = v.as_i64().ok_or(A2aError::InvalidParams)?;
            if n < 0 {
                return Err(A2aError::InvalidParams);
            }
            if n == 0 {
                limits.default_page_size
            } else {
                u32::try_from(n)
                    .unwrap_or(u32::MAX)
                    .min(limits.max_page_size)
            }
        }
    };
    let include_artifacts = match m.get("includeArtifacts") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        _ => return Err(A2aError::InvalidParams),
    };
    Ok(ListTasksRequest {
        context_id: opt_string("contextId", limits.max_id_len, id_chars)?,
        status,
        page_size,
        page_token: opt_string("pageToken", 256, token_chars)?,
        history_length: opt_u32(m, "historyLength")?,
        status_timestamp_after: opt_string("statusTimestampAfter", 40, ts_chars)?,
        include_artifacts,
    })
}

fn id_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'~')
}

fn token_char(b: u8) -> bool {
    id_char(b) || b == b'='
}

fn ts_char(b: u8) -> bool {
    b.is_ascii_digit() || matches!(b, b'-' | b':' | b'.' | b'T' | b'Z' | b'+')
}
