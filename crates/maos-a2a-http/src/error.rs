//! The A2A v1.0 error taxonomy (spec §3.3.2, §5.4) plus the three codes this
//! binding adds outside the reserved `-32768…-32000` range (D-23-5-23).
//!
//! Messages are fixed strings: no internal detail can reach the wire through
//! an error.

use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum A2aError {
    ParseError,
    InvalidRequest,
    MethodNotFound,
    InvalidParams,
    Internal,
    TaskNotFound,
    TaskNotCancelable,
    PushNotificationNotSupported,
    UnsupportedOperation,
    /// A follow-up message named a task (E39): the Host's operator alone can act on a held task.
    HeldForOperator,
    ContentTypeNotSupported,
    InvalidAgentResponse,
    ExtendedCardNotConfigured,
    VersionNotSupported,
    /// Consent denial of an admitted peer (`-31001`, outside A2A's range).
    PermissionDenied,
    /// Authentication failure body (HTTP 401, fixed).
    AuthenticationRequired,
    /// Per-peer rate or in-flight refusal (HTTP 429, fixed).
    RateLimited,
}

impl A2aError {
    pub const fn code(self) -> i32 {
        match self {
            Self::ParseError => -32700,
            Self::InvalidRequest => -32600,
            Self::MethodNotFound => -32601,
            Self::InvalidParams => -32602,
            Self::Internal => -32603,
            Self::TaskNotFound => -32001,
            Self::TaskNotCancelable => -32002,
            Self::PushNotificationNotSupported => -32003,
            Self::UnsupportedOperation | Self::HeldForOperator => -32004,
            Self::ContentTypeNotSupported => -32005,
            Self::InvalidAgentResponse => -32006,
            Self::ExtendedCardNotConfigured => -32007,
            Self::VersionNotSupported => -32009,
            Self::PermissionDenied => -31001,
            Self::AuthenticationRequired => -31000,
            Self::RateLimited => -31002,
        }
    }

    pub const fn message(self) -> &'static str {
        match self {
            Self::ParseError => "parse error",
            Self::InvalidRequest => "invalid request",
            Self::MethodNotFound => "method not found",
            Self::InvalidParams => "invalid params",
            Self::Internal => "internal error",
            Self::TaskNotFound => "task not found",
            Self::TaskNotCancelable => "task cannot be canceled",
            Self::PushNotificationNotSupported => "push notifications are not supported",
            Self::UnsupportedOperation => "operation is not supported",
            Self::HeldForOperator => {
                "this task is held for the Host's operator; a reply cannot release it"
            }
            Self::ContentTypeNotSupported => "content type is not supported",
            Self::InvalidAgentResponse => "invalid agent response",
            Self::ExtendedCardNotConfigured => "extended agent card is not configured",
            Self::VersionNotSupported => "protocol version is not supported",
            Self::PermissionDenied => "permission denied",
            Self::AuthenticationRequired => "authentication required",
            Self::RateLimited => "rate limited",
        }
    }

    /// The JSON-RPC `error` object.
    pub fn to_value(self) -> Value {
        json!({ "code": self.code(), "message": self.message() })
    }
}

impl std::fmt::Display for A2aError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.message(), self.code())
    }
}

impl std::error::Error for A2aError {}
