//! What an outside caller is told about a task (Epic 39, contract `vocabulary`). One pure, total function for both
//! faces: A2A and MCP read the same word, so they cannot disagree. No I/O and no `maos-*` dependency; the adapters read
//! the store, the durable halt resolution and the registry, and settle a terminal word before they serve it.
//!
//! The frozen table of record is `crates/maos-eval/fixtures/reach-words-v1`.

#![forbid(unsafe_code)]

/// Why a task may be retried, when its word carries a reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retry {
    /// The reason itself proves no dispatch happened.
    Safe,
    /// The Host cannot rule out an effect.
    Unknown,
    /// Retrying is meaningless (the task was erased).
    No,
}

/// What a failure reason says about an effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// Refused before any dispatch.
    Rejected,
    /// Refused from the queue: rejected only while no attempt may have been dispatched.
    Queued,
    /// Ended with an error, and an effect cannot be ruled out.
    Failed,
    /// The content was erased.
    Erased,
}

/// Every failure reason of the store's closed set, with its class. The parity test in `maos-bin` compares it with
/// the store's constants.
pub const REASONS: [(&str, Class); 22] = [
    ("accept_audit_unavailable", Class::Rejected),
    ("assertion_not_replayable", Class::Rejected),
    ("dispatch_refused", Class::Rejected),
    ("peer_origin_unsupported", Class::Rejected),
    ("spirit_unloaded", Class::Queued),
    ("spirit_quarantined", Class::Queued),
    ("interrupted_effect_unknown", Class::Failed),
    ("interrupted_after_reply", Class::Failed),
    ("retry_exhausted", Class::Failed),
    ("dispatch_evidence_unavailable", Class::Failed),
    ("legacy_interrupted", Class::Failed),
    ("session_ended", Class::Failed),
    ("reply_unavailable", Class::Failed),
    ("deadline_exceeded", Class::Failed),
    ("session_changed", Class::Failed),
    ("no_answer", Class::Failed),
    ("invalid_task", Class::Failed),
    ("inference_refused", Class::Failed),
    ("memory_refused", Class::Failed),
    ("halt_refused", Class::Failed),
    ("extraction_abstained", Class::Failed),
    ("erased", Class::Erased),
];

/// Reasons that only a word carries: they come from a state, not from the store's reason column.
pub const STATE_REASONS: [&str; 6] = [
    "orphaned",
    "halt_accepted",
    "halt_released_task_ended",
    "halt_state_unknown",
    "unmapped_state",
    "unmapped_reason",
];

/// The task states of the A2A face. There is no canceled or auth-required: MAOS never says them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum A2aState {
    Submitted,
    Working,
    InputRequired,
    Completed,
    Failed,
    Rejected,
}

impl A2aState {
    /// The protocol's name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Submitted => "TASK_STATE_SUBMITTED",
            Self::Working => "TASK_STATE_WORKING",
            Self::InputRequired => "TASK_STATE_INPUT_REQUIRED",
            Self::Completed => "TASK_STATE_COMPLETED",
            Self::Failed => "TASK_STATE_FAILED",
            Self::Rejected => "TASK_STATE_REJECTED",
        }
    }
}

/// The task status of the MCP Tasks face.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpStatus {
    Working,
    InputRequired,
    /// A request that ended with a result, a tool error included.
    Completed {
        is_error: bool,
    },
    /// Refused before dispatch: a JSON-RPC error.
    Failed {
        code: i32,
    },
}

/// JSON-RPC's internal error: MAOS allocates no code of its own.
pub const MCP_FAILED_CODE: i32 = -32603;

/// What holds a task or its Spirit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Block {
    Halt,
    Approval,
}

/// The only texts a status ever carries. None is agent or Spirit text, and none invites a retry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phrase {
    Submitted,
    SubmittedBlocked,
    Working,
    InputRequiredHalt,
    InputRequiredApproval,
    Completed,
    Failed,
    Rejected,
    HaltAccepted,
    HaltReleasedTaskEnded,
    HaltStateUnknown,
}

impl Phrase {
    /// The key of the phrase in the frozen table.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Submitted => "submitted",
            Self::SubmittedBlocked => "submitted_blocked",
            Self::Working => "working",
            Self::InputRequiredHalt => "input_required_halt",
            Self::InputRequiredApproval => "input_required_approval",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Rejected => "rejected",
            Self::HaltAccepted => "halt_accepted",
            Self::HaltReleasedTaskEnded => "halt_released_task_ended",
            Self::HaltStateUnknown => "halt_state_unknown",
        }
    }

    /// The fixed text.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::Submitted => "accepted",
            Self::SubmittedBlocked => {
                "accepted; the Host's operator holds the Spirit for a decision"
            }
            Self::Working => "running",
            Self::InputRequiredHalt => {
                "held for a decision by the Host's operator; a reply cannot release it"
            }
            Self::InputRequiredApproval => {
                "held for an approval by the Host's operator; a reply cannot release it"
            }
            Self::Completed => "completed",
            Self::Failed => "ended with an error",
            Self::Rejected => "not performed",
            Self::HaltAccepted => "the operator accepted the halt as final",
            Self::HaltReleasedTaskEnded => {
                "the operator released the Spirit; this task ended at the halt"
            }
            Self::HaltStateUnknown => {
                "the halt can no longer be resolved by anyone; this task ended"
            }
        }
    }
}

/// How the halt of a halted task stands: the durable decision first, the registry only for [`Halt::Pending`].
/// A history that cannot be read is an error of the caller's, never a value here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Halt {
    None,
    Pending,
    Terminated,
    Resumed,
    Overridden,
    /// No decision is stored and the registry no longer holds the halt.
    UndecidedAbsent,
}

/// What the stored row of a task says.
#[derive(Debug, Clone, Copy)]
pub struct Stored<'a> {
    pub state: &'a str,
    pub reason: Option<&'a str>,
    /// The terminal row is in the log: no terminal word is told before.
    pub terminal_logged: bool,
    /// Attempts that may have been dispatched.
    pub dispatches_possible: u32,
}

/// The word told to an outside caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutsideWord {
    pub a2a: A2aState,
    pub mcp: McpStatus,
    pub reason: Option<&'static str>,
    pub retry: Option<Retry>,
    /// The block that holds this task (`INPUT_REQUIRED`).
    pub kind: Option<Block>,
    /// Only the Host's operator can release a held task.
    pub resolver_operator: bool,
    /// A caller's reply is not accepted.
    pub caller_input_refused: bool,
    /// The block on the Spirit this queued task waits behind.
    pub blocked_by: Option<Block>,
    pub phrase: Phrase,
    /// The adapter settles [`Self::settled_code`] before it serves this word, and serves what the store returns.
    pub settle: bool,
    /// The terminal word as the store keeps it: `completed`, `rejected:<reason>` or `failed:<reason>`.
    pub settled_code: Option<String>,
}

/// The word for a task. A settled word is returned as it was: nothing is recomputed. `spirit` is the block on the
/// task's Spirit, `halt` the standing of the task's own halt (read only for a halted task).
// maos-control: reach_word_table
#[must_use]
pub fn outside_word(
    stored: Stored<'_>,
    settled: Option<&str>,
    halt: Halt,
    spirit: Option<Block>,
) -> OutsideWord {
    if let Some(code) = settled {
        return from_code(code);
    }
    match (stored.state, halt) {
        ("accepted", _) => OutsideWord {
            blocked_by: spirit,
            resolver_operator: spirit.is_some(),
            ..open(
                A2aState::Submitted,
                McpStatus::Working,
                if spirit.is_some() {
                    Phrase::SubmittedBlocked
                } else {
                    Phrase::Submitted
                },
            )
        },
        ("running", _) => match spirit {
            None => working(),
            Some(block) => held(block),
        },
        ("halted", Halt::Pending) => held(Block::Halt),
        // Every word below is terminal: it is told only once its row is logged, and it is then settled.
        _ if !stored.terminal_logged => working(),
        ("completed", _) => settling(OutsideWord {
            settled_code: Some("completed".to_owned()),
            ..open(
                A2aState::Completed,
                McpStatus::Completed { is_error: false },
                Phrase::Completed,
            )
        }),
        ("failed", _) => {
            let known = stored
                .reason
                .and_then(|reason| REASONS.iter().find(|(name, _)| *name == reason));
            settling(match known {
                Some(&(reason, Class::Rejected)) => rejected(reason),
                Some(&(reason, Class::Queued)) if stored.dispatches_possible == 0 => {
                    rejected(reason)
                }
                Some(&(reason, Class::Erased)) => failed(reason, Retry::No),
                Some(&(reason, Class::Queued | Class::Failed)) => failed(reason, Retry::Unknown),
                None => failed("unmapped_reason", Retry::Unknown),
            })
        }
        ("orphaned", _) => settling(failed("orphaned", Retry::Unknown)),
        ("halted", Halt::Terminated) => settling(failed("halt_accepted", Retry::Unknown)),
        ("halted", Halt::Resumed | Halt::Overridden) => {
            settling(failed("halt_released_task_ended", Retry::Unknown))
        }
        // Never needs-input for a halt nobody can resolve; settled, so a later carry-over cannot turn it back.
        ("halted", Halt::None | Halt::UndecidedAbsent) => {
            settling(failed("halt_state_unknown", Retry::Unknown))
        }
        _ => settling(failed("unmapped_state", Retry::Unknown)),
    }
}

/// The word a settled code means. A code outside the closed set (the store writes none) reads as an unmapped reason.
fn from_code(code: &str) -> OutsideWord {
    let word = match code.split_once(':') {
        None if code == "completed" => OutsideWord {
            settled_code: Some("completed".to_owned()),
            ..open(
                A2aState::Completed,
                McpStatus::Completed { is_error: false },
                Phrase::Completed,
            )
        },
        Some(("rejected", reason)) => match REASONS.iter().find(|(name, class)| {
            *name == reason && matches!(class, Class::Rejected | Class::Queued)
        }) {
            Some(&(reason, _)) => rejected(reason),
            None => failed("unmapped_reason", Retry::Unknown),
        },
        Some(("failed", reason)) => match REASONS
            .iter()
            .find(|(name, class)| *name == reason && *class != Class::Rejected)
        {
            Some(&(reason, Class::Erased)) => failed(reason, Retry::No),
            Some(&(reason, _)) => failed(reason, Retry::Unknown),
            None => failed(
                STATE_REASONS
                    .iter()
                    .find(|name| **name == reason)
                    .copied()
                    .unwrap_or("unmapped_reason"),
                Retry::Unknown,
            ),
        },
        _ => failed("unmapped_reason", Retry::Unknown),
    };
    OutsideWord {
        settle: false,
        ..word
    }
}

fn open(a2a: A2aState, mcp: McpStatus, phrase: Phrase) -> OutsideWord {
    OutsideWord {
        a2a,
        mcp,
        reason: None,
        retry: None,
        kind: None,
        resolver_operator: false,
        caller_input_refused: false,
        blocked_by: None,
        phrase,
        settle: false,
        settled_code: None,
    }
}

fn working() -> OutsideWord {
    open(A2aState::Working, McpStatus::Working, Phrase::Working)
}

fn held(block: Block) -> OutsideWord {
    OutsideWord {
        kind: Some(block),
        resolver_operator: true,
        caller_input_refused: true,
        ..open(
            A2aState::InputRequired,
            McpStatus::InputRequired,
            match block {
                Block::Halt => Phrase::InputRequiredHalt,
                Block::Approval => Phrase::InputRequiredApproval,
            },
        )
    }
}

fn rejected(reason: &'static str) -> OutsideWord {
    OutsideWord {
        reason: Some(reason),
        retry: Some(Retry::Safe),
        settled_code: Some(format!("rejected:{reason}")),
        ..open(
            A2aState::Rejected,
            McpStatus::Failed {
                code: MCP_FAILED_CODE,
            },
            Phrase::Rejected,
        )
    }
}

fn failed(reason: &'static str, retry: Retry) -> OutsideWord {
    let phrase = match reason {
        "halt_accepted" => Phrase::HaltAccepted,
        "halt_released_task_ended" => Phrase::HaltReleasedTaskEnded,
        "halt_state_unknown" => Phrase::HaltStateUnknown,
        _ => Phrase::Failed,
    };
    OutsideWord {
        reason: Some(reason),
        retry: Some(retry),
        settled_code: Some(format!("failed:{reason}")),
        ..open(
            A2aState::Failed,
            McpStatus::Completed { is_error: true },
            phrase,
        )
    }
}

fn settling(word: OutsideWord) -> OutsideWord {
    OutsideWord {
        settle: true,
        ..word
    }
}
