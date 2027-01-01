//! Story 39.5 — the MCP face of MAOS: Streamable HTTP of the 2026-07-28 revision. One `POST` per message, a JSON
//! answer only (no stream, no session, no server-to-client request), and one tool, [`TOOL_NAME`], that starts a task.
//!
//! The crate holds transport and dispatch. The credential check is the injected [`Authenticator`], the task is the
//! injected [`Backend`]'s. It depends on no `maos-*` crate but `maos-reach`, so nothing here can resolve a halt,
//! revoke, or change a budget.

#![forbid(unsafe_code)]

mod face;
mod limit;
mod strict;

use async_trait::async_trait;
pub use maos_reach::McpStatus;

pub use face::{tool_names, Face, FaceConfig, Metadata};
pub use limit::Limits;

/// The one protocol revision served.
pub const PROTOCOL_VERSION: &str = "2026-07-28";
/// The extension a client declares to be given a task.
pub const TASKS_EXTENSION: &str = "io.modelcontextprotocol/tasks";
/// The one tool.
pub const TOOL_NAME: &str = "maos.run_task";
/// Where the client's code puts the idempotency key: `params._meta`, never a tool argument, which the caller's model
/// writes and changes on a retry.
pub const KEY_META: &str = "maos.reach/idempotency-key";
/// What a client is told to wait between polls.
pub const POLL_INTERVAL_MS: u64 = 1000;

/// The header of the operator door's credential. A reach face refuses it by name, before any credential is read.
pub const DOOR_ASSERTION_HEADER: &str = "x-maos-operator-assertion";
/// The token scope `tools/call` needs.
pub const SCOPE_RUN: &str = "maos.task.run";
/// The token scope reading a task needs (Story 39.7).
pub const SCOPE_READ: &str = "maos.task.read";

/// An authenticated caller: the operator's name for it and the scopes its token carries. What the operator grants
/// it is the backend's to decide; a right needs both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    pub name: String,
    pub scopes: Vec<String>,
}

/// Why a request has no caller. The wire sees the same fixed 401.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthFailure {
    Missing,
    Rejected,
}

/// Maps a bearer credential to the operator's caller.
#[async_trait]
pub trait Authenticator: Send + Sync {
    async fn authenticate(&self, bearer: Option<&str>) -> Result<Caller, AuthFailure>;
}

/// A task as the protocol shows it.
#[derive(Debug, Clone)]
pub struct Task {
    pub task_id: String,
    pub status: McpStatus,
    /// One of the fixed phrases; never agent or Spirit text.
    pub status_message: &'static str,
    pub created_at: String,
    pub last_updated_at: String,
    /// The retention of the result from creation.
    pub ttl_ms: u64,
    /// The answer of a task that completed without error, while it is kept.
    pub answer: Option<String>,
    /// Why an abnormal end happened and whether a retry is safe: fixed codes.
    pub reason: Option<&'static str>,
    pub retry: Option<&'static str>,
    /// Since when a held task has been held (nanoseconds): it names the hold, so a later hold asks anew.
    pub held_since: Option<u64>,
    /// What `_meta` carries beside the status (`maos.reach/*`).
    pub meta: serde_json::Map<String, serde_json::Value>,
}

/// What a caller sent that changes nothing on this Host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ignored {
    /// A `tasks/update`: only the Host's operator releases a held task.
    Input,
    /// A `tasks/cancel`: a task is not cancelled from outside.
    Cancel,
}

/// Why the backend did not do what was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The operator grants this caller no such right on the alias; an alias that does not exist answers alike.
    NotGranted,
    QuotaExceeded,
    /// The key already names a different request.
    KeyReused,
    TextTooLarge,
    Unavailable,
}

/// Where tasks live. A task returned here is already committed: `tasks/get` for it resolves.
#[async_trait]
pub trait Backend: Send + Sync {
    /// Whether the operator granted `caller` to run a task on any agent of this Host.
    fn may_run(&self, caller: &str) -> bool;

    async fn run_task(
        &self,
        caller: &str,
        alias: &str,
        text: &str,
        key: &str,
    ) -> Result<Task, Refusal>;

    /// `caller`'s own task. `None` for an id that does not exist, is another caller's, or that the caller may not
    /// read: the three answer alike.
    async fn task(&self, caller: &str, task_id: &str) -> Result<Option<Task>, Refusal>;

    /// Record, once per task, that `caller` sent `what`; `false` for a task it may not read. Nothing else changes.
    async fn ignore(&self, caller: &str, task_id: &str, what: Ignored) -> Result<bool, Refusal>;
}
