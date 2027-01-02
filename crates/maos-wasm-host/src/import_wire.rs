//! In-band records of the `inference` and `tool-call` imports (Story 38.8): one tagged CBOR item per ADR-032 body,
//! as [`crate::recall_wire`]. The runner only carries a call; the Host judges, performs and logs it.
use ciborium::tag::Required;
use serde::{Deserialize, Serialize};

use crate::lifecycle_wire::has_tag;

/// Private tags beside the recall and lifecycle ones; not a registered interchange format.
pub const IMPORT_REQUEST_TAG: u64 = 60004;
pub const IMPORT_REPLY_TAG: u64 = 60005;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireRole {
    System,
    User,
    Assistant,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireMessage {
    pub role: WireRole,
    pub content: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ImportRequest {
    Infer {
        request_id: String,
        provider: String,
        model: String,
        messages: Vec<WireMessage>,
        max_output_tokens: u32,
    },
    ToolCall {
        request_id: String,
        tool: String,
        arguments: String,
    },
}

/// Why the Host did not answer a call with its result: the cases of `infer-error` and `tool-error`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImportError {
    CapabilityDenied,
    /// `model-not-declared` or `tool-not-declared`.
    NotDeclared,
    /// `invalid-request` or `invalid-arguments`.
    Invalid(String),
    BudgetRefused(String),
    Unpriced,
    ApprovalDenied,
    Halted,
    Stopped,
    LogUnavailable,
    /// `provider-failed` or `tool-failed`, with a typed code.
    Failed(String),
    Ambiguous,
}

impl ImportError {
    /// The closed word of this case: what a row may hold.
    #[must_use]
    pub fn code(&self) -> &str {
        match self {
            Self::CapabilityDenied => "capability_denied",
            Self::NotDeclared => "not_declared",
            Self::Invalid(_) => "invalid_request",
            Self::BudgetRefused(code) | Self::Failed(code) => code,
            Self::Unpriced => "unpriced",
            Self::ApprovalDenied => "approval_denied",
            Self::Halted => "halted",
            Self::Stopped => "stopped",
            Self::LogUnavailable => "log_unavailable",
            Self::Ambiguous => "ambiguous",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ImportReply {
    Inferred {
        text: String,
        input_tokens: u32,
        output_tokens: u32,
    },
    ToolResult {
        content: String,
        is_error: bool,
    },
    Refused(ImportError),
}

#[must_use]
pub fn is_request(body: &[u8]) -> bool {
    has_tag(body, IMPORT_REQUEST_TAG)
}

/// # Errors
/// A record over the codec's bounds.
pub fn encode_request(request: &ImportRequest) -> Result<Vec<u8>, String> {
    crate::codec::encode_cbor(&Required::<_, IMPORT_REQUEST_TAG>(request))
}

/// # Errors
/// Anything but one request record.
pub fn decode_request(body: &[u8]) -> Result<ImportRequest, String> {
    crate::codec::decode_cbor::<Required<ImportRequest, IMPORT_REQUEST_TAG>>(body)
        .map(|value| value.0)
}

/// # Errors
/// A record over the codec's bounds.
pub fn encode_reply(reply: &ImportReply) -> Result<Vec<u8>, String> {
    crate::codec::encode_cbor(&Required::<_, IMPORT_REPLY_TAG>(reply))
}

/// # Errors
/// Anything but one reply record.
pub fn decode_reply(body: &[u8]) -> Result<ImportReply, String> {
    crate::codec::decode_cbor::<Required<ImportReply, IMPORT_REPLY_TAG>>(body).map(|value| value.0)
}
