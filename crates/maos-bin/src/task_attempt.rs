#![forbid(unsafe_code)]

//! Story 43.5 — what a runner is told about the attempt it runs, the class of an input, and the one pure function
//! that says whether a possibly dispatched attempt may be run again.
//!
//! * An attempt has its own id (`maos_task_store::Attempt`); the runner receives it in an [`AttemptContext`]: the
//!   task id, the attempt's 16 wire bytes (the `TaskAssign` frame id), the number of the attempt, the class and the
//!   effect key. The effect key is the task id plus the class id, so it is the same for every attempt of a task. It is
//!   delivered to native runners and fixture receivers; an installed Spirit has no field for it, so no installed class
//!   is effect-keyed and none can be re-run (a claim boundary, stated in `RELEASE-HOLDS.md`).
//! * Every input has a [`ClassDecl`]: an id (persisted with the task at accept) and an [`Effect`]. Only a class a
//!   runner declares `side_effect_free` or `effect_keyed` for the input can be listed to re-run.
//! * [`may_rerun`] is the gate story 43.8's recovery calls. It reads the store's persisted class, the operator's
//!   list, the count of dispatches the store marked possible and the assertion flag, and nothing from the log: a log
//!   expired or restored alone never changes its answer.

/// Mira's peer turn whose text is a valid `AnomalySignal`: answered with no inference, so it has no effect to repeat.
pub const CLASS_MIRA_PEER_SIGNAL: &str = "native.mira.peer_signal";
/// Mira's peer turn of any other text: it may call inference, so it is never re-run.
pub const CLASS_MIRA_PEER_FREE_TEXT: &str = "native.mira.peer_free_text";
/// Mira's operator turn: diagnosis memory, a halt scalar and an advisory, so it is never re-run.
pub const CLASS_MIRA_OPERATOR_TURN: &str = "native.mira.operator_turn";
/// Prefix of every installed Spirit's class (`installed.<spirit>`).
pub const CLASS_INSTALLED_PREFIX: &str = "installed.";
/// Prefix of a foreign Spirit's class (`foreign.<spirit>`, Docker Agent over ACP, story 38.11): its external effects
/// cannot be keyed, so it is always effect `unknown` ([`ClassDecl::unknown`]).
pub const CLASS_FOREIGN_PREFIX: &str = "foreign.";

/// Attempts of one task that may have been dispatched, unless the Host file says otherwise.
pub const DEFAULT_MAX_DISPATCHES: u32 = 2;

/// What re-running an input does, as its runner declares it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// The turn changes nothing outside the reply: a second run is indistinguishable from the first.
    SideEffectFree,
    /// The turn's effects carry the effect key, and the receiver applies one key once.
    EffectKeyed,
    /// Nothing is declared. Never re-run.
    Unknown,
}

impl Effect {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SideEffectFree => "side_effect_free",
            Self::EffectKeyed => "effect_keyed",
            Self::Unknown => "unknown",
        }
    }
}

/// The class of one input: the id stored with the task and the effect the runner declares for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassDecl {
    pub id: String,
    pub effect: Effect,
}

impl ClassDecl {
    /// A class with nothing declared.
    #[must_use]
    pub fn unknown(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            effect: Effect::Unknown,
        }
    }
}

/// The effect the Host's runners declare for a stored class id. Recovery runs before any runner registers, so the
/// declaration is a property of the class: Mira's peer signal has no effect to repeat; nothing else is declared.
#[must_use]
pub fn declared_effect(class_id: &str) -> Effect {
    if class_id == CLASS_MIRA_PEER_SIGNAL {
        Effect::SideEffectFree
    } else {
        Effect::Unknown
    }
}

/// The effect key of a task: its id and its class id, the same for every attempt.
#[must_use]
pub fn effect_key(task_id: &str, class_id: &str) -> String {
    format!("{task_id}:{class_id}")
}

/// Whether `[host.tasks].replay_safe_classes` may name `id`: a class a runner can declare `side_effect_free` or
/// `effect_keyed` (today the one constant [`CLASS_MIRA_PEER_SIGNAL`]), or a `foreign.<spirit>` class (story 38.11), which
/// is accepted so a Host file naming it still loads but is always effect `unknown`: [`may_rerun`] refuses it for every
/// list and every count. `installed.<spirit>`, Mira's operator turn and free peer text can never be re-run and are not
/// accepted.
#[must_use]
pub fn is_listable_class(id: &str) -> bool {
    id == CLASS_MIRA_PEER_SIGNAL
        || id
            .strip_prefix(CLASS_FOREIGN_PREFIX)
            .is_some_and(|spirit| !spirit.is_empty())
}

/// What a runner is handed for one attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptContext<'a> {
    pub task_id: &'a str,
    /// The attempt id as the 16 bytes of the `TaskAssign` frame id.
    pub attempt_id: [u8; 16],
    /// 1 for the first dispatch.
    pub attempt_n: u32,
    pub class: &'a ClassDecl,
    /// [`effect_key`] of the task and its class.
    pub effect_key: String,
}

impl AttemptContext<'_> {
    /// A later attempt of a task whose earlier attempt may have been dispatched.
    #[must_use]
    pub fn is_rerun(&self) -> bool {
        self.attempt_n > 1
    }
}

/// Why [`may_rerun`] refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RerunRefusal {
    /// The task carried an SSO assertion, which died with the process that held it.
    RequiresAssertion,
    /// The class is declared neither `side_effect_free` nor `effect_keyed`.
    EffectUnknown,
    /// The operator did not list the class in `[host.tasks].replay_safe_classes`.
    ClassNotListed,
    /// The dispatches the store marked possible already number `max_dispatches`.
    DispatchLimit,
}

/// What the gate reads. Every field comes from the store or the Host file, none from the log.
#[derive(Debug, Clone, Copy)]
pub struct RerunInput<'a> {
    /// The class persisted with the task at accept.
    pub class_id: &'a str,
    /// What the runner declares for that class.
    pub effect: Effect,
    /// `[host.tasks].replay_safe_classes` (empty when absent).
    pub replay_safe_classes: &'a [String],
    /// Attempts of the task with `dispatch_possible = 1`.
    pub dispatches_possible: u32,
    /// `[host.tasks].max_dispatches` (2 when absent).
    pub max_dispatches: u32,
    pub requires_assertion: bool,
}

/// May a possibly dispatched attempt be run again? Pure: no clock, no store, no log.
///
/// # Errors
/// The first refusal that applies: a task that needs an assertion, an effect that is `unknown`, a class the operator
/// did not list, a count of possible dispatches at `max_dispatches`.
pub fn may_rerun(input: &RerunInput<'_>) -> Result<(), RerunRefusal> {
    if input.requires_assertion {
        return Err(RerunRefusal::RequiresAssertion);
    }
    if input.effect == Effect::Unknown {
        return Err(RerunRefusal::EffectUnknown);
    }
    if !input
        .replay_safe_classes
        .iter()
        .any(|listed| listed == input.class_id)
    {
        return Err(RerunRefusal::ClassNotListed);
    }
    if input.dispatches_possible >= input.max_dispatches {
        return Err(RerunRefusal::DispatchLimit);
    }
    Ok(())
}
