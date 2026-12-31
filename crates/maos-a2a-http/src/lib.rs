//! MAOS A2A v1.0 wire and Agent Card layer (Story 23.5, T3).
//!
//! * [`error`] — the v1.0 error taxonomy (a namespace separate from the
//!   cohort wire's `-32001…-32012`; never import the cohort codes here).
//! * [`wire`] — strict bounded JSON-RPC envelope, `A2A-Version`, parameters.
//! * [`types`] — task/artifact values in ProtoJSON form.
//! * [`jcs`] / [`jws`] — RFC 8785 canonicalization and ES256 card signatures.
//! * [`card`] — the privacy-bounded card builder and the served card set.
//! * [`dispatch`] — the reusable dispatcher over the host's [`A2aBackend`].
//! * [`server`] — HTTP/1.1 over rustls, credential first.
//!
//! The crate has no `maos-*` dependency and ships no backend: the host
//! implements [`A2aBackend`] (consent, tasks) and [`Authenticator`]
//! (credential → peer name).

#![forbid(unsafe_code)]

mod canonical;
pub mod card;
pub mod dispatch;
pub mod error;
pub mod jcs;
pub mod jws;
pub mod server;
mod strict;
pub mod types;
pub mod wire;

pub use card::{build_card, valid_alias, CardError, CardSet, PublicCardInput};
pub use card::{with_epoch, CARD_EPOCH_EXTENSION, NEEDS_OPERATOR_EXTENSION};
pub use dispatch::{A2aBackend, CallContext, Dispatcher, Reply};
pub use error::A2aError;
pub use jws::{
    signature_entries, signing_payload, verify_card, verify_card_by, verify_card_json, CardSigner,
    JwsError, TrustedKey,
};
pub use server::{
    cert_fingerprint, cert_fingerprint_hex, tls_server_config, A2aServer, AuthFailure,
    Authenticator, Clock, Counters, ServerLimits, SystemClock,
};
pub use types::{Artifact, HistoryMessage, Task, TaskPage, TaskState};
pub use wire::{
    check_version, parse_request, GetTaskRequest, Limits, ListTasksRequest, Method, Request,
    RequestId, SendRequest,
};

/// Why [`parse_strict_json`] refused its input. Carries no input content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrictJsonError {
    /// An object repeats a member name.
    DuplicateMember,
    /// Bytes remain after the first JSON value.
    TrailingData,
    /// Not valid JSON.
    Invalid,
}

/// Parse one JSON value, refusing duplicate object members and trailing data.
/// The same parser the listener applies to requests and cards.
pub fn parse_strict_json(bytes: &[u8]) -> Result<serde_json::Value, StrictJsonError> {
    strict::parse(bytes).map_err(|e| {
        let msg = e.to_string();
        if msg.starts_with("duplicate object key") {
            StrictJsonError::DuplicateMember
        } else if msg.starts_with("trailing characters") {
            StrictJsonError::TrailingData
        } else {
            StrictJsonError::Invalid
        }
    })
}

/// The inbound id grammar (request ids, message ids, task ids): non-empty,
/// at most [`Limits::default`]`.max_id_len` bytes of ASCII alphanumerics and
/// `- _ . : ~`.
pub fn valid_id(id: &str) -> bool {
    wire::valid_id(id, Limits::default().max_id_len)
}
