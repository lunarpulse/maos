//! The values the store takes and gives. Timestamps are nanoseconds since the UNIX epoch as `i64` (SQLite's integer).

use crate::keys::Scope;

/// The stored task states. `interrupted` is a recovery observation held in memory, never a stored state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoredState {
    Accepted,
    Running,
    Completed,
    Failed,
    Halted,
    Orphaned,
}

impl StoredState {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Halted => "halted",
            Self::Orphaned => "orphaned",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "accepted" => Self::Accepted,
            "running" => Self::Running,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "halted" => Self::Halted,
            "orphaned" => Self::Orphaned,
            _ => return None,
        })
    }

    /// Terminal states: the task will not run again.
    #[must_use]
    pub fn is_terminal(self) -> bool {
        !matches!(self, Self::Accepted | Self::Running)
    }
}

/// The scoped idempotency key of a request: who presented it, under which key.
#[derive(Debug, Clone, Copy)]
pub struct ScopedKey<'a> {
    pub scope: Scope,
    /// The authenticated door principal's tagged key, or the A2A peer's operator name.
    pub principal: &'a str,
    /// The door idempotency key or the A2A `messageId`.
    pub key: &'a str,
    /// The old `ask_replay_key` digest (SHA-256 bytes) of a door key, so a row imported from the log is found.
    pub legacy_digest: Option<&'a [u8]>,
}

/// The bounds counted from non-terminal rows inside the accept transaction. `None` is unbounded.
#[derive(Debug, Clone, Copy, Default)]
pub struct Limits {
    /// Tasks in `accepted` for the Spirit (the running one is beside this bound).
    pub spirit_queued: Option<u64>,
    /// Tasks in `accepted` or `running` across the Host.
    pub host_active: Option<u64>,
    /// Bounds on a task from outside (`a2a`, `mcp`), each on `accepted` or `running` tasks: for this Spirit from
    /// every outside origin together; for this actor of this origin; for this origin across the Host.
    pub peer_spirit_active: Option<u64>,
    pub peer_active: Option<u64>,
    pub peer_host_active: Option<u64>,
}

/// One task to accept.
#[derive(Clone, Copy)]
pub struct AcceptRequest<'a> {
    pub origin: &'a str,
    pub actor: &'a str,
    pub spirit_id: &'a str,
    pub text: &'a str,
    /// The accepting door call carried an SSO assertion. The assertion itself is never stored.
    pub requires_assertion: bool,
    /// Decided from the input at accept and stored.
    pub class_id: &'a str,
    /// The operation that accepted the task; a replay returns this one.
    pub operation_id: &'a str,
    /// `None` is an unkeyed request: always a fresh task.
    pub key: Option<ScopedKey<'a>>,
    pub limits: Limits,
}

impl std::fmt::Debug for AcceptRequest<'_> {
    /// Names every field except the request text, which is task content and never reaches a log or a panic message.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AcceptRequest")
            .field("origin", &self.origin)
            .field("spirit_id", &self.spirit_id)
            .field("class_id", &self.class_id)
            .field("operation_id", &self.operation_id)
            .field("text", &format_args!("<{} bytes>", self.text.len()))
            .finish_non_exhaustive()
    }
}

/// What an accept returned: a new task, or the original of an identical retry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Acceptance {
    pub task_id: String,
    pub state: StoredState,
    /// The operation id stored with the task: the original's, on a replay.
    pub operation_id: String,
    pub accepted_ns: i64,
    /// `None` while the task is not terminal.
    pub replay_until_ns: Option<i64>,
    pub replayed: bool,
    /// The mapping was imported from the log with no fingerprint: the retry matched by key alone.
    pub fingerprint_unchecked: bool,
}

/// A stored task without its sealed content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskView {
    pub task_id: String,
    pub spirit_id: String,
    pub origin: String,
    pub actor: String,
    pub state: StoredState,
    pub accepted_ns: i64,
    pub ended_ns: Option<i64>,
    pub reason: Option<String>,
    pub halt_id: Option<String>,
    pub halt_state: Option<String>,
    pub operation_id: String,
    pub requires_assertion: bool,
    pub class_id: String,
    pub current_attempt: Option<String>,
    pub erasing: bool,
    pub acceptance_logged: bool,
    pub terminal_logged: bool,
    pub claims_retiring: bool,
    pub claims_retired: bool,
    pub replay_until_ns: Option<i64>,
    pub commit_seq: i64,
    /// The sealed request is still held (it is nulled in the terminal transaction).
    pub has_request: bool,
    pub has_result: bool,
    /// Attempts begun, and how many of them may have been dispatched.
    pub attempts_started: u32,
    pub dispatches_possible: u32,
    /// Annotations on an ended task: how its halt was resolved, and the word already served outside.
    pub halt_resolution: Option<String>,
    pub outside_word: Option<String>,
}

/// How a halt that ended a task was resolved (the closed set of `task_halt_resolution`).
pub const HALT_RESOLUTIONS: [&str; 3] = ["terminated", "resumed", "overridden"];

/// Story 39.1's `settled_word_codes`: the only words `settle_outside_word` accepts, `completed` or
/// `<class>:<reason>`. Adding one is a change of that contract.
pub const REJECTED_WORD_REASONS: [&str; 6] = [
    "accept_audit_unavailable",
    "assertion_not_replayable",
    "dispatch_refused",
    "peer_origin_unsupported",
    "spirit_unloaded",
    "spirit_quarantined",
];
pub const FAILED_WORD_REASONS: [&str; 22] = [
    "interrupted_effect_unknown",
    "interrupted_after_reply",
    "retry_exhausted",
    "dispatch_evidence_unavailable",
    "legacy_interrupted",
    "session_ended",
    "reply_unavailable",
    "deadline_exceeded",
    "session_changed",
    "no_answer",
    "invalid_task",
    "inference_refused",
    "memory_refused",
    "halt_refused",
    "extraction_abstained",
    "erased",
    "spirit_unloaded",
    "spirit_quarantined",
    "orphaned",
    "halt_accepted",
    "halt_released_task_ended",
    "halt_state_unknown",
];
/// The two words of a state or reason the table of story 39.1 does not know.
pub const UNMAPPED_WORDS: [&str; 2] = ["failed:unmapped_state", "failed:unmapped_reason"];

/// Whether `word` is one of [`REJECTED_WORD_REASONS`], [`FAILED_WORD_REASONS`] or `completed`.
#[must_use]
pub fn is_settled_word(word: &str) -> bool {
    match word.split_once(':') {
        None => word == "completed",
        Some(("rejected", reason)) => REJECTED_WORD_REASONS.contains(&reason),
        Some(("failed", reason)) => {
            FAILED_WORD_REASONS.contains(&reason) || UNMAPPED_WORDS.contains(&word)
        }
        Some(_) => false,
    }
}

/// One ledger row: ids and codes only, never text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerRow {
    pub task_id: String,
    pub commit_seq: i64,
    pub terminal_code: Option<String>,
    pub erased: bool,
}

/// The closed set of codes a task's `failed` (or `orphaned`) reason may be: the reasons of the epic's outcome
/// vocabulary, `peer_origin_unsupported` (the refusal of a peer task whose Spirit cannot take one), and the eight typed reasons
/// runners produced before the store. The store writes no other text into `task.reason` or `ledger.terminal_code`.
pub const FAILURE_REASONS: [&str; 22] = [
    "interrupted_effect_unknown",
    "interrupted_after_reply",
    "retry_exhausted",
    "accept_audit_unavailable",
    "dispatch_evidence_unavailable",
    "assertion_not_replayable",
    "legacy_interrupted",
    "dispatch_refused",
    "session_ended",
    "spirit_unloaded",
    "spirit_quarantined",
    "reply_unavailable",
    "erased",
    "peer_origin_unsupported",
    // The typed reasons a runner already produced before the store: a turn that ran out of time or lost its
    // session, a Spirit that gave no answer, and Mira's typed task errors. An operator or peer that sees one
    // today must still see it; only a reason outside this set takes the caller's fallback.
    "deadline_exceeded",
    "session_changed",
    "no_answer",
    "invalid_task",
    "inference_refused",
    "memory_refused",
    "halt_refused",
    "extraction_abstained",
];

/// Whether `reason` is in [`FAILURE_REASONS`].
#[must_use]
pub fn is_failure_reason(reason: &str) -> bool {
    FAILURE_REASONS.contains(&reason)
}
