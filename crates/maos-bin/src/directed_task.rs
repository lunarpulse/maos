//! Story 22-4 — directed task ingress: an authenticated operator hands a named, running Spirit
//! one task and reads its result by task id.
//!
//! The door's `ask` verb ([`DirectedTasks::accept_admitted`]) commits the task to the sealed
//! task store (Story 43.2) and returns a task id at once; the store, not memory, is the record.
//! One pump thread per directable Spirit delivers one task at a time through the Spirit's
//! [`TaskRunner`], so the door handler never waits on the mailbox channel. The queues hold task
//! ids and the pump reads each task from the store.
//!
//! One accept path (Story 43.3): the store checks the scoped key and the request fingerprint
//! inside its accept transaction, so an identical retry returns the original task, its original
//! operation id and its replay window, and a changed request is a typed conflict. The accept
//! row `task.<ulid>:accepted` is appended once (story 43.4) after the store commit and before delivery (log before
//! deliver, I2), and the store's `acceptance_logged` marker, set after the row, is the only thing that lets a task
//! be queued. A kill between the commit, the row and the marker leaves the marker at 0;
//! [`DirectedTasks::reconcile_acceptance`] appends the row (or finds its claim) and sets the marker at boot,
//! before any Spirit registers (the `acceptance` module holds the whole order). A restart reads every task back
//! from the store and boot recovery ([`DirectedTasks::recover`], story 43.8, the `recovery` module) gives each one an
//! outcome or a new attempt; [`DirectedTasks::boot_complete`] then ends those whose Spirit has no runner.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

mod acceptance;
mod erasure;
mod outside;
mod recovery;
pub use outside::{HistoryUnreadable, Outside, OutsideError, SpiritHold};

pub use acceptance::Reconciled;
pub use erasure::{erase_offline, ErasureReport};
pub use recovery::{RecoveryReport, RecoveryRules, RecoveryState};

use crate::task_attempt::{effect_key, AttemptContext, ClassDecl, Effect};
use maos_control::Assertion;
use maos_iac::adapter::redaction::redact_free_text;
use maos_task_store::{
    decide, AcceptRequest, Ended, Evidence, Limits, Proposal, Scope, ScopedKey, StoreError,
    StoredState, TaskStore, TaskView,
};

/// `origin` of a task handed over the operator door (23-5 adds its own origin).
pub const ORIGIN_DOOR: &str = "door";
/// `actor` a task row reads back with when it was accepted before operator attribution
/// existed (Story 24.1): unattributed, never an invented identity. A task accepted now carries
/// its authenticated principal's tagged key.
pub const ACTOR_LEGACY: &str = "legacy-unattributed";
/// `origin` of a task an authenticated A2A peer submitted (Story 23-5, D-23-5-05 A).
pub const ORIGIN_A2A: &str = "a2a";
/// The intent a peer task is consented under, and its frame's intent lineage (D-23-5-11 A).
pub const INTENT_A2A_SEND: &str = "a2a-task:send";
/// The origin of a task an MCP caller submitted (Story 39.5).
pub const ORIGIN_MCP: &str = "mcp";
/// The intent that becomes the lineage of an MCP caller's turn.
pub const INTENT_MCP_RUN: &str = "mcp-task:run";

/// Who submits a task: the operator's door (by the authenticated principal's tagged key), or an
/// authenticated peer (by operator name).
#[derive(Clone, Copy)]
enum Submitter<'a> {
    Door(&'a str),
    Peer(&'a str),
    /// An authenticated MCP caller: a peer in every bound and in how its turn is authored.
    Caller(&'a str),
}

impl<'a> Submitter<'a> {
    fn origin(self) -> &'static str {
        match self {
            Self::Door(_) => ORIGIN_DOOR,
            Self::Peer(_) => ORIGIN_A2A,
            Self::Caller(_) => ORIGIN_MCP,
        }
    }

    fn actor(self) -> &'a str {
        match self {
            Self::Door(actor) => actor,
            Self::Peer(peer) | Self::Caller(peer) => peer,
        }
    }

    fn scope(self) -> Scope {
        match self {
            Self::Door(_) => Scope::Door,
            Self::Peer(_) => Scope::A2a,
            Self::Caller(_) => Scope::Mcp,
        }
    }
}

/// The intent an outside origin's turn carries; `None` for the operator's own door.
fn outside_intent(origin: &str) -> Option<&'static str> {
    match origin {
        ORIGIN_A2A => Some(INTENT_A2A_SEND),
        ORIGIN_MCP => Some(INTENT_MCP_RUN),
        _ => None,
    }
}

/// The bounds of D-22-4-06 A, in one place.
#[derive(Debug, Clone, Copy)]
pub struct TaskLimits {
    /// Queued tasks per Spirit, beside the one running (below the mailbox's MPSC-64).
    pub per_spirit: usize,
    /// Queued and running tasks across the Host.
    pub host: usize,
    /// How long a session end waits for the kernel's `task.orphaned` row before it is read
    /// as a plain `session_ended`.
    pub orphan_grace: Duration,
    /// Story 23-5 (D-23-5-22 A) — queued and running `a2a` tasks per peer.
    pub a2a_peer: usize,
    /// Queued and running `a2a` tasks across the Host (a quarter of `host`).
    pub a2a_host: usize,
    /// Story 39.5 — queued and running `mcp` tasks per caller, and across the Host.
    pub mcp_caller: usize,
    pub mcp_host: usize,
    // The per-Spirit room of tasks from outside (`a2a` and `mcp` together) is not a field: it is half of `per_spirit` (no
    // floor), see `TaskLimits::outside_spirit_room`, so the rest of an exposed Spirit's queue is
    // always the operator door's (D-23-5-22 A).
}

impl Default for TaskLimits {
    fn default() -> Self {
        Self {
            per_spirit: 32,
            host: 512,
            orphan_grace: Duration::from_secs(2),
            a2a_peer: 8,
            a2a_host: 128,
            mcp_caller: 8,
            mcp_host: 128,
        }
    }
}

impl TaskLimits {
    /// Queued and running tasks of outside callers, `a2a` and `mcp` together, one Spirit may hold: half of
    /// `per_spirit`, rounded down, with no floor (16 under the defaults). They can never take the other half, so a
    /// full room never makes the operator's own `ask` answer `QueueFull`. A `per_spirit` of 0 or 1 gives a room of
    /// 0: no outside task is admitted (`QueueFull`, scope `a2a_spirit` or `mcp_spirit`) and the door keeps the slot.
    pub fn outside_spirit_room(&self) -> usize {
        self.per_spirit / 2
    }

    fn store_limits(&self, who: Submitter<'_>) -> Limits {
        let count = |n: usize| Some(u64::try_from(n).unwrap_or(u64::MAX));
        let outside = match who {
            Submitter::Door(_) => None,
            Submitter::Peer(_) => Some((self.a2a_peer, self.a2a_host)),
            Submitter::Caller(_) => Some((self.mcp_caller, self.mcp_host)),
        };
        Limits {
            spirit_queued: count(self.per_spirit),
            host_active: count(self.host),
            peer_spirit_active: outside.and_then(|_| count(self.outside_spirit_room())),
            peer_active: outside.and_then(|(actor, _)| count(actor)),
            peer_host_active: outside.and_then(|(_, host)| count(host)),
        }
    }
}

/// Where a task is in its life: the six states the store holds, with `accepted` read as `queued`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Queued,
    Running,
    Completed,
    Halted,
    Failed,
    Orphaned,
}

impl TaskState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Halted => "halted",
            Self::Failed => "failed",
            Self::Orphaned => "orphaned",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "queued" => Self::Queued,
            "running" => Self::Running,
            "completed" => Self::Completed,
            "halted" => Self::Halted,
            "failed" => Self::Failed,
            "orphaned" => Self::Orphaned,
            _ => return None,
        })
    }

    fn is_finished(self) -> bool {
        !matches!(self, Self::Queued | Self::Running)
    }

    /// The caller-facing state of a stored one: `accepted` reads `queued`.
    #[must_use]
    pub fn from_stored(state: StoredState) -> Self {
        match state {
            StoredState::Accepted => Self::Queued,
            StoredState::Running => Self::Running,
            StoredState::Completed => Self::Completed,
            StoredState::Failed => Self::Failed,
            StoredState::Halted => Self::Halted,
            StoredState::Orphaned => Self::Orphaned,
        }
    }
}

/// The kernel halt recorded on the target while a task ran (D-22-4-09 A).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskHalt {
    pub halt_id: String,
    pub state: String,
}

/// One directed task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRecord {
    pub task_id: String,
    pub spirit_id: String,
    pub origin: String,
    pub actor: String,
    pub state: TaskState,
    pub result: Option<String>,
    pub halt: Option<TaskHalt>,
    pub reason: Option<String>,
    pub accepted_ns: u64,
    pub ended_ns: Option<u64>,
    /// The operation that accepted the task (Story 43.3).
    pub operation_id: Option<String>,
    /// When the task's key stops mapping to it, once it has ended (Story 43.3); `None` while it lives.
    pub replay_until_ns: Option<u64>,
}

impl TaskRecord {
    pub fn to_row(&self) -> maos_control::TaskStatusRow {
        maos_control::TaskStatusRow {
            task_id: self.task_id.clone(),
            spirit_id: self.spirit_id.clone(),
            origin: self.origin.clone(),
            state: self.state.as_str().to_owned(),
            result: self.result.clone(),
            halt: self.halt.as_ref().map(|halt| maos_control::TaskHaltRow {
                halt_id: halt.halt_id.clone(),
                state: halt.state.clone(),
            }),
            reason: self.reason.clone(),
            accepted_ns: self.accepted_ns,
            ended_ns: self.ended_ns,
            operation_id: self.operation_id.clone(),
            replay_until_ns: self.replay_until_ns,
        }
    }

    fn from_view(view: &TaskView, result: Option<String>) -> Self {
        let ns = |value: i64| u64::try_from(value).unwrap_or_default();
        Self {
            task_id: view.task_id.clone(),
            spirit_id: view.spirit_id.clone(),
            origin: view.origin.clone(),
            actor: view.actor.clone(),
            state: TaskState::from_stored(view.state),
            result,
            halt: view.halt_id.as_ref().map(|halt_id| TaskHalt {
                halt_id: halt_id.clone(),
                state: view.halt_state.clone().unwrap_or_default(),
            }),
            reason: view.reason.clone(),
            accepted_ns: ns(view.accepted_ns),
            ended_ns: view.ended_ns.map(ns),
            operation_id: Some(view.operation_id.clone()),
            replay_until_ns: view.replay_until_ns.map(ns),
        }
    }
}

/// Why a turn gave no answer: a typed reason (`deadline_exceeded`, `session_ended`, ...).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunFailure {
    pub reason: &'static str,
    pub detail: String,
}

/// One Spirit's turn-and-answer contract. `run` blocks until the Spirit's answer, or the typed
/// reason it gave none; it is only ever called from that Spirit's pump, one task at a time.
/// `task_id` is the attempt's id as 16 bytes, which is the `TaskAssign` frame id (story 43.5: each dispatch has its
/// own id, never the task's). `assertion` is the asserting principal's
/// own assertion when the task carried one (Story 23-2, D-23-2-04 A): the runner makes it the
/// assertion of every capability mint for its Spirit's pid for exactly the duration of the turn
/// ([`crate::assertion_supply::enter`]), and never delivers it to the Spirit.
pub trait TaskRunner: Send + Sync {
    fn run(
        &self,
        task_id: [u8; 16],
        text: &str,
        assertion: Option<&Assertion>,
    ) -> Result<String, RunFailure>;

    /// Story 23-5 (D-23-5-11 A) — run a task an authenticated A2A PEER submitted. The turn is
    /// peer-authored: it must be delivered as `SpiritAuto` with the intent lineage
    /// `[peer.intent]`, never as the shell's `HumanAuthored` frame, and the peer's token is
    /// never an assertion. The default REFUSES: a runner that has not implemented the peer
    /// shape fails the task `peer_origin_unsupported` instead of running it with the
    /// operator's authority.
    fn run_peer(
        &self,
        task_id: [u8; 16],
        text: &str,
        peer: &PeerTask<'_>,
    ) -> Result<String, RunFailure> {
        let _ = (task_id, text, peer);
        Err(RunFailure {
            reason: "peer_origin_unsupported",
            detail: "this Spirit's runner has no peer-authored turn".into(),
        })
    }

    /// Story 43.5 — the class of an input, decided at accept and stored with the task: an installed member runs as
    /// `installed.<spirit>` with an unknown effect (it has no field for an effect key, so it is never re-run); a
    /// native runner names its own classes and declares each input's effect.
    fn class_for(&self, spirit_id: &str, peer: bool, input: &str) -> ClassDecl {
        let _ = (peer, input);
        let id = format!("installed.{spirit_id}");
        let effect = self.effect_of_class(&id);
        ClassDecl { id, effect }
    }

    /// The effect this runner declares for the class `class_id` it stored at accept. `Unknown` unless a runner
    /// says otherwise: an undeclared class is never re-run.
    fn effect_of_class(&self, class_id: &str) -> Effect {
        let _ = class_id;
        Effect::Unknown
    }

    /// Story 43.5 — [`Self::run`] with the attempt's context (task id, attempt number, class, effect key). A runner
    /// that needs none of it keeps the default, which runs the turn under the attempt's wire id.
    fn run_attempt(
        &self,
        attempt: &AttemptContext<'_>,
        text: &str,
        assertion: Option<&Assertion>,
    ) -> Result<String, RunFailure> {
        self.run(attempt.attempt_id, text, assertion)
    }

    /// Story 43.5 — [`Self::run_peer`] with the attempt's context.
    fn run_peer_attempt(
        &self,
        attempt: &AttemptContext<'_>,
        text: &str,
        peer: &PeerTask<'_>,
    ) -> Result<String, RunFailure> {
        self.run_peer(attempt.attempt_id, text, peer)
    }
}

/// Who a peer task is for the runner: the operator's peer name and the consented intent that
/// becomes the frame's intent lineage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerTask<'a> {
    pub peer: &'a str,
    pub intent: &'static str,
}

/// A carried assertion was refused. Carries nothing: the door answers a typed
/// `sso_assertion_invalid` that never echoes the assertion or the reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssertionRefused;

/// Story 23-2 (D-23-2-04 A) — verifies a carried assertion at accept.
pub trait AssertionCheck: Send + Sync {
    /// # Errors
    /// [`AssertionRefused`] for every refusal.
    fn check(&self, assertion: &Assertion) -> Result<(), AssertionRefused>;
}

/// What the pump needs to know about a Spirit before it delivers the next task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpiritRunState {
    Running,
    /// Loaded or Paused: the queue holds until the Spirit runs.
    NotRunning(&'static str),
    Quarantined,
    Unloaded,
}

/// `reason` if it is one of the store's closed set of failure reasons, else `otherwise`: a runner's free-text
/// reason (or a reason an older binary wrote) never reaches the store's `reason` column.
pub fn closed_reason(reason: &str, otherwise: &'static str) -> &'static str {
    maos_task_store::FAILURE_REASONS
        .iter()
        .copied()
        .find(|known| *known == reason)
        .unwrap_or(otherwise)
}

/// Ends a committed, never-delivered task `accept_audit_unavailable`. `true` when the task is ended (by this call or
/// already).
fn end_unstarted(store: &TaskStore, task_id: &str) -> bool {
    match store.fail_unstarted(task_id, "accept_audit_unavailable") {
        Ok(_) => true,
        Err(store_error) => {
            eprintln!(
                "maos: task {task_id} has no accept row and could not be ended: {store_error}"
            );
            false
        }
    }
}

/// What a caller is told when a committed task's acceptance row or marker could not be settled: the task is ended
/// `accept_audit_unavailable` and the error says only that; if it cannot be ended (the store fenced, or the write
/// failed) the error says the task is accepted and its state is settled by the next boot, never that nothing was queued.
fn unsettled_accept(store: &TaskStore, task_id: &str, detail: String) -> AcceptError {
    if end_unstarted(store, task_id) {
        AcceptError::Log(detail)
    } else {
        AcceptError::Log(format!(
            "{detail}; the task is accepted, not delivered, and its state is settled by the next start"
        ))
    }
}

/// What an append-once row write found (story 43.4): the row was inserted by this call, or the log already held it
/// (its claim exists), in which case nothing was inserted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowWrite {
    Written,
    AlreadyExists,
}

/// Why a row of a task could not be appended. Carries no SQL text and no task content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowError {
    /// The append failed and nothing is known to have been written: the task is ended `accept_audit_unavailable`
    /// (acceptance row) or its terminal row is left for boot.
    Unavailable(String),
    /// The log cannot say whether the row exists (its claim table is unreadable). Nothing was inserted, and the
    /// task is fenced from delivery.
    Uncertain(String),
}

impl std::fmt::Display for RowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(why) | Self::Uncertain(why) => f.write_str(why),
        }
    }
}

/// The registry's seam to the kernel: Spirit state, the Transparency Log and halts. The task
/// record itself is the store's; nothing here reads a task back (the legacy log readers of
/// [`TaskLog`] serve only the boot import).
pub trait TaskHost: Send + Sync {
    fn spirit_state(&self, spirit_id: &str) -> SpiritRunState;
    /// Wall-clock nanoseconds since the UNIX epoch (the clock halts are stamped with).
    fn now_ns(&self) -> u64;
    /// Journal the accept row once, after the store commit and before the task can be delivered (I2). A second
    /// call for the same task is [`RowWrite::AlreadyExists`] and inserts nothing, also after rotation and expiry.
    fn write_accepted(&self, record: &TaskRecord) -> Result<RowWrite, RowError>;
    /// Journal the terminal row of an ended task once (the answer is never in it).
    fn write_terminal(&self, record: &TaskRecord) -> Result<RowWrite, RowError>;
    /// The `store_opened` claim naming `store_id`: written at the first open and backfilled for a store an
    /// earlier build opened; a repeat inserts nothing.
    fn write_store_opened(&self, store_id: &str) -> Result<RowWrite, RowError>;
    /// Record in the log that the store `store_id` has durably committed `commit_seq`; the record only rises. A later
    /// start refuses a store that is behind it.
    fn raise_store_generation(&self, store_id: &str, commit_seq: i64) -> Result<(), RowError>;
    /// Retirement step 2 for `task_id`: delete its claims, release their bytes and write the metadata row, in one
    /// log transaction. The number of claims deleted; `0` for a repeat.
    fn retire_claims(&self, task_id: &str, spirit_id: &str) -> Result<usize, RowError>;
    /// The row `task.<id>:halt_resolved`, once: the resolution code of the halt that ended the task.
    fn write_halt_resolved(
        &self,
        task_id: &str,
        spirit_id: &str,
        resolution: &str,
        claims_retired: bool,
    ) -> Result<RowWrite, RowError>;
    /// Whether the kernel journaled `task.orphaned` for `turn:<attempt_id>`.
    fn orphan_row(&self, attempt_id: &str) -> bool;
    /// A halt the kernel recorded on `spirit_id` at or after `since_ns`.
    fn halt_since(&self, spirit_id: &str, since_ns: u64) -> Option<TaskHalt>;
    /// The durable resolution of the halt `halt_id` (`terminated`, `resumed` or `overridden`), read from the decision
    /// row; `None` when there is none, or for a host with no decision log.
    fn halt_history(
        &self,
        halt_id: &str,
    ) -> Result<Option<&'static str>, outside::HistoryUnreadable> {
        Ok(self.halt_decision(halt_id))
    }
    /// Since when the registry has held `halt_id` pending; `None` when it does not hold it so.
    fn halt_pending_since(&self, _halt_id: &str) -> Option<u64> {
        None
    }
    /// The pending halt or approval of `spirit_id`, which its queued and running tasks wait behind.
    fn spirit_hold(&self, _spirit_id: &str) -> Option<outside::SpiritHold> {
        None
    }
    fn halt_decision(&self, _halt_id: &str) -> Option<&'static str> {
        None
    }
}

/// The legacy door-side key hash: `operator.ask.replay:<sha256(actor, spirit, key)>`. It names a
/// key in rows an older binary wrote; the store accepts its digest for import only
/// ([`ask_replay_digest`]) and no new row carries it.
pub fn ask_replay_key(actor_key: &str, spirit_id: &str, key: &str) -> String {
    format!(
        "operator.ask.replay:{}",
        hex::encode(ask_replay_digest(actor_key, spirit_id, key))
    )
}

/// The SHA-256 bytes behind [`ask_replay_key`].
pub fn ask_replay_digest(actor_key: &str, spirit_id: &str, key: &str) -> [u8; 32] {
    use sha2::{Digest as _, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"maos.operator.ask.v2");
    for part in [actor_key, spirit_id, key] {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part.as_bytes());
    }
    hash.finalize().into()
}

/// A task handed to the queue, or the original of an identical retry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    pub task_id: String,
    /// The key matched an earlier task: nothing was enqueued.
    pub replayed: bool,
    pub state: TaskState,
    /// The operation that accepted the task: on a replay, the original's, never the retry's.
    pub operation_id: String,
    /// When the key stops mapping to the task, once it has ended; `None` while it lives.
    pub replay_until_ns: Option<u64>,
    /// The mapping was imported without a fingerprint: the retry matched by key alone.
    pub fingerprint_unchecked: bool,
}

/// Why `accept` refused. None of these minted a task id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcceptError {
    /// No pump serves this Spirit: it is not a directable form.
    NotDirectable,
    /// `scope` (`spirit`, `host`, `a2a_*`) holds `limit` queued tasks already.
    QueueFull { scope: &'static str, limit: usize },
    /// The Host is stopping; nothing more is accepted.
    ShuttingDown,
    /// The accept row could not be journaled; the task was ended `accept_audit_unavailable`.
    Log(String),
    /// A carried assertion failed verification (or this Host has nothing to verify it with);
    /// nothing was queued. Carries nothing.
    AssertionInvalid,
    /// The scoped key is known and names a different request (`key_conflict`).
    Conflict,
    /// The store refused, and says why in its own typed code (fenced, unavailable, full, no usable key, an
    /// erased key): nothing was queued. The code is the store's ([`StoreError::code`]).
    Store { code: &'static str },
}

impl AcceptError {
    /// The typed refusal of a store error.
    fn from_store(error: &StoreError) -> Self {
        match error {
            StoreError::KeyConflict => Self::Conflict,
            StoreError::QuotaExceeded { scope, limit } => Self::QueueFull {
                scope,
                limit: usize::try_from(*limit).unwrap_or(usize::MAX),
            },
            other => Self::Store { code: other.code() },
        }
    }
}

/// What intake holds of the store: it opened, or why it did not. A store that did not open
/// refuses every ask with its typed code and queues nothing; the Host still boots.
#[derive(Clone)]
pub enum TaskStoreState {
    Open(Arc<TaskStore>),
    Refused(StoreError),
}

struct SpiritSlot {
    runner: Arc<dyn TaskRunner>,
    queue: VecDeque<String>,
    running: Option<String>,
}

#[derive(Default)]
struct Inner {
    spirits: HashMap<String, SpiritSlot>,
    /// The asserting principal's assertion (Story 23-2): in memory only, never in the store, a
    /// row or `to_row`; dropped when the task starts, ends or is drained. A task whose
    /// assertion is lost with the process is failed `assertion_not_replayable` at boot.
    assertions: HashMap<String, Assertion>,
    /// Tasks whose release could not read the store: the maintenance thread releases them.
    unreleased: std::collections::BTreeSet<String>,
    /// Spirits whose waiting tasks could not be listed when they registered: the maintenance thread queues them.
    unlisted: std::collections::BTreeSet<String>,
    /// Tasks this process accepted and has not released: their caller has no answer yet, so nothing else queues them.
    held: std::collections::BTreeSet<String>,
    shutdown: bool,
}

/// The last line said about each held task: the pump retries a held task every tick, and a line that did not change
/// is not said again.
#[derive(Default)]
pub struct HoldLog(Mutex<HashMap<String, String>>);

impl HoldLog {
    /// Record `line` for `task_id`; `true` when it differs from the last one recorded (say it).
    pub fn first_time(&self, task_id: &str, line: &str) -> bool {
        let mut said = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if said.get(task_id).map(String::as_str) == Some(line) {
            return false;
        }
        said.insert(task_id.to_owned(), line.to_owned());
        true
    }

    /// The task is no longer held: its next hold is new.
    pub fn forget(&self, task_id: &str) {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(task_id);
    }
}

/// Occupancy, for the tests and the doctor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskCounts {
    pub queued: usize,
    pub running: usize,
}

/// The Host's directed tasks: per-Spirit bounded FIFOs of task ids, their pumps and the store.
pub struct DirectedTasks {
    host: Arc<dyn TaskHost>,
    store: TaskStoreState,
    limits: TaskLimits,
    inner: Mutex<Inner>,
    wake: Condvar,
    threads: Mutex<Vec<std::thread::JoinHandle<()>>>,
    assertion_check: Mutex<Option<Arc<dyn AssertionCheck>>>,
    /// Whether `register` queues the tasks an earlier process accepted for the Spirit. Only a daemon (`maos serve`,
    /// the cohort daemon) adopts them; any other root leaves them for it.
    adopts_backlog: std::sync::atomic::AtomicBool,
    /// Set when the boot recovery failed: every later use of the store answers this error.
    recovery_failure: Mutex<Option<StoreError>>,
    /// What the Host file lets run again, as [`Self::recover`] was given it.
    rules: std::sync::OnceLock<RecoveryRules>,
    /// Held while a task's claims retire and while resolution rows are written: a row written with a claim after the
    /// task's claims are gone would leave a claim nothing retires.
    claims: Mutex<()>,
    /// Whether the maintenance thread runs: the first registration starts it.
    maintained: std::sync::atomic::AtomicBool,
    /// The Host clock of the last claim sweep (`0` before the first).
    last_sweep_ns: std::sync::atomic::AtomicU64,
    /// Boot recovery's position: 0 booting, 1 pass 1 done, 2 boot complete.
    recovery_phase: std::sync::atomic::AtomicU8,
    /// A terminal or halt row could not be written: the maintenance thread tries again.
    rows_owed: std::sync::atomic::AtomicBool,
    /// Whether the maintenance thread sweeps for claims due for retirement (see `set_sweeps`).
    sweeps_on: std::sync::atomic::AtomicBool,
    /// Why a task stays queued, so a hold that lasts is logged once per change.
    holds: HoldLog,
    #[cfg(feature = "online-adapters")]
    peer_completed: tokio::sync::Notify,
}

/// What the pump takes from the store for one dispatch: the request, the peer if it came from one, and the attempt
/// that was begun for it.
struct Dispatch {
    text: String,
    /// The outside actor and the intent its turn carries.
    peer: Option<(String, &'static str)>,
    attempt: maos_task_store::Attempt,
}

/// How long an idle or held pump sleeps between checks of its queue and its Spirit.
const PUMP_TICK: Duration = Duration::from_millis(250);

impl DirectedTasks {
    pub fn new(host: Arc<dyn TaskHost>, store: TaskStoreState, limits: TaskLimits) -> Arc<Self> {
        Arc::new(Self {
            host,
            store,
            limits,
            inner: Mutex::new(Inner::default()),
            wake: Condvar::new(),
            threads: Mutex::new(Vec::new()),
            assertion_check: Mutex::new(None),
            adopts_backlog: std::sync::atomic::AtomicBool::new(true),
            recovery_failure: Mutex::new(None),
            rules: std::sync::OnceLock::new(),
            claims: Mutex::new(()),
            maintained: std::sync::atomic::AtomicBool::new(false),
            last_sweep_ns: std::sync::atomic::AtomicU64::new(0),
            rows_owed: std::sync::atomic::AtomicBool::new(false),
            recovery_phase: std::sync::atomic::AtomicU8::new(0),
            sweeps_on: std::sync::atomic::AtomicBool::new(true),
            holds: HoldLog::default(),
            #[cfg(feature = "online-adapters")]
            peer_completed: tokio::sync::Notify::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// The store, or the typed reason there is none.
    fn store(&self) -> Result<&Arc<TaskStore>, StoreError> {
        if let Some(error) = self
            .recovery_failure
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
        {
            return Err(error);
        }
        match &self.store {
            TaskStoreState::Open(store) => Ok(store),
            TaskStoreState::Refused(error) => Err(error.clone()),
        }
    }

    #[cfg(feature = "online-adapters")]
    pub(crate) fn peer_completed(&self) -> &tokio::sync::Notify {
        &self.peer_completed
    }

    /// Install the verifier a carried assertion is checked with at accept. Until it is set,
    /// every task that carries an assertion is refused (`AssertionInvalid`): nothing can verify it.
    pub fn set_assertion_check(&self, check: Arc<dyn AssertionCheck>) {
        *self
            .assertion_check
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(check);
    }

    /// Make `spirit_id` directable: start its pump over `runner`. A second registration (a
    /// swap that kept the port) replaces the runner and keeps the one pump. Registration only
    /// registers: the tasks the store holds `accepted` for this Spirit (accepted by an earlier
    /// boot and never started) join its queue in commit order.
    pub fn register(self: &Arc<Self>, spirit_id: &str, runner: Arc<dyn TaskRunner>) {
        if let Some(slot) = self.lock().spirits.get_mut(spirit_id) {
            slot.runner = runner;
            return;
        }
        // Read and journal with the registry unlocked: the log write may block.
        let listed = self.requeue_candidates(spirit_id);
        let mut inner = self.lock();
        // Under the lock that adds the slot: a release before that would find no queue.
        let waiting = Self::keep_unread(&mut inner, spirit_id, listed);
        if let Some(slot) = inner.spirits.get_mut(spirit_id) {
            slot.runner = runner;
            return;
        }
        inner.spirits.insert(
            spirit_id.to_owned(),
            SpiritSlot {
                runner,
                queue: waiting,
                running: None,
            },
        );
        drop(inner);
        let registry = Arc::clone(self);
        let spirit = spirit_id.to_owned();
        let thread = std::thread::Builder::new()
            .name(format!("maos-task-pump-{spirit_id}"))
            .spawn(move || registry.pump(&spirit))
            .expect("task pump thread");
        let mut threads = self
            .threads
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        threads.push(thread);
        if !self
            .maintained
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            let registry = Arc::clone(self);
            threads.push(
                std::thread::Builder::new()
                    .name("maos-task-maintenance".into())
                    .spawn(move || registry.maintain())
                    .expect("task maintenance thread"),
            );
        }
    }

    /// The work no turn waits for: releases that failed, rows that are owed and the claim sweep. It has a thread of
    /// its own, so a Spirit that is busy, or paused with tasks waiting, does not hold it up.
    fn maintain(self: Arc<Self>) {
        loop {
            let (unlisted, unreleased) = {
                let mut inner = self.lock();
                if inner.shutdown {
                    return;
                }
                (
                    std::mem::take(&mut inner.unlisted),
                    std::mem::take(&mut inner.unreleased),
                )
            };
            for spirit_id in unlisted {
                self.requeue(&spirit_id);
            }
            for task_id in unreleased {
                self.release(&task_id);
            }
            // The registry's lock is not held while the log is called: no task mutex is held while the rotation gate
            // or the log's writer is taken.
            self.retry_owed_rows();
            self.maybe_sweep();
            let inner = self.lock();
            if inner.shutdown {
                return;
            }
            let _ = self.wake.wait_timeout(inner, PUMP_TICK);
        }
    }

    /// An ad-hoc root (`maos run`, `maos shell`) calls this with `false`: the tasks another process accepted are not
    /// its to run or to end; a daemon finds them at its next start.
    pub fn set_adopts_backlog(&self, adopts: bool) {
        self.adopts_backlog
            .store(adopts, std::sync::atomic::Ordering::SeqCst);
    }

    /// The tasks the store holds `accepted` for `spirit_id` that carry the `acceptance_logged` marker, in commit
    /// order. The marker is the only thing that lets a task be queued: one without it (its row could not be
    /// written at boot) stays out and is repaired by the next boot's [`Self::reconcile_acceptance`].
    /// The second list is those whose rows could not be read now; `None` when they could not be listed.
    fn requeue_candidates(&self, spirit_id: &str) -> Option<(VecDeque<String>, Vec<String>)> {
        let mut waiting = VecDeque::new();
        let mut unread = Vec::new();
        if !self
            .adopts_backlog
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return Some((waiting, unread));
        }
        let Ok(store) = self.store() else {
            return Some((waiting, unread));
        };
        let tasks = match store.non_terminal() {
            Ok(tasks) => tasks,
            Err(error) => {
                let line = format!("were not requeued ({error}); tried again");
                if self.holds.first_time(spirit_id, &line) {
                    eprintln!("maos: tasks of '{spirit_id}' {line}");
                }
                return None;
            }
        };
        for task in tasks
            .iter()
            .filter(|task| task.spirit_id == spirit_id && task.state == StoredState::Accepted)
        {
            if !task.acceptance_logged {
                let line =
                    "has no acceptance row in the log yet; it is not queued until a boot writes it";
                if self.holds.first_time(&task.task_id, line) {
                    eprintln!("maos: task {} {line}", task.task_id);
                }
                continue;
            }
            match self.may_queue(store, task) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(error) => {
                    self.note_hold(&task.task_id, "could not be queued", &error);
                    unread.push(task.task_id.clone());
                    continue;
                }
            }
            store.trace_event("enqueue", Some(&task.task_id));
            waiting.push_back(task.task_id.clone());
        }
        Some((waiting, unread))
    }

    /// Note what [`Self::requeue_candidates`] could not read for the maintenance thread, and return what is to be
    /// queued.
    fn keep_unread(
        inner: &mut Inner,
        spirit_id: &str,
        listed: Option<(VecDeque<String>, Vec<String>)>,
    ) -> VecDeque<String> {
        let Some((waiting, unread)) = listed else {
            inner.unlisted.insert(spirit_id.to_owned());
            return VecDeque::new();
        };
        inner.unreleased.extend(unread);
        waiting
    }

    /// Queue the waiting tasks of a Spirit that registered while they could not be listed.
    fn requeue(&self, spirit_id: &str) {
        let listed = self.requeue_candidates(spirit_id);
        let mut inner = self.lock();
        let waiting = Self::keep_unread(&mut inner, spirit_id, listed);
        let Inner { spirits, held, .. } = &mut *inner;
        if let Some(slot) = spirits.get_mut(spirit_id) {
            for task_id in waiting {
                if !held.contains(&task_id)
                    && !slot.queue.contains(&task_id)
                    && slot.running.as_ref() != Some(&task_id)
                {
                    slot.queue.push_back(task_id);
                }
            }
        }
        drop(inner);
        self.wake.notify_all();
    }

    /// Whether a waiting task may be queued. One that may already have been dispatched is judged by the rules of this
    /// process: an earlier one put it back under its own, and the operator may have changed the Host file since. A task
    /// they refuse is ended here.
    fn may_queue(&self, store: &TaskStore, task: &TaskView) -> Result<bool, StoreError> {
        if store.dispatches_possible(&task.task_id)? == 0 {
            return Ok(true);
        }
        let rules = self.rules.get().cloned().unwrap_or_default();
        match recovery::rerun_refusal(store, task, &task.class_id, &rules)? {
            None => Ok(true),
            Some(reason) => {
                if matches!(store.fail_unstarted(&task.task_id, reason)?, Ended::Won(_)) {
                    self.holds.forget(&task.task_id);
                    self.publish(&task.task_id);
                }
                Ok(false)
            }
        }
    }

    /// Have the maintenance thread release `task_id`, whose store row could not be read now.
    fn release_later(&self, task_id: &str, error: &StoreError) {
        self.note_hold(task_id, "could not be queued", error);
        self.lock().unreleased.insert(task_id.to_owned());
    }

    /// Whether `spirit_id` has a pump (is an installed component under a door root).
    pub fn is_directable(&self, spirit_id: &str) -> bool {
        self.lock().spirits.contains_key(spirit_id)
    }

    pub fn counts(&self) -> TaskCounts {
        let inner = self.lock();
        TaskCounts {
            queued: inner.spirits.values().map(|slot| slot.queue.len()).sum(),
            running: inner
                .spirits
                .values()
                .filter(|slot| slot.running.is_some())
                .count(),
        }
    }

    /// Call once every Spirit of this root has registered: a task the store holds `accepted` whose Spirit has no
    /// pump (uninstalled, revoked, failed admission) can never run, and is ended `failed/spirit_unloaded`
    /// rather than shown `queued` for ever while it holds host quota. A refused store holds nothing to end.
    /// Only the root the Host file describes may call it: another root's cast is not the Host's cast.
    ///
    /// # Errors
    /// The store cannot be read.
    pub fn end_slotless(&self) -> Result<Vec<String>, StoreError> {
        let mut ended = Vec::new();
        for task_id in self.slotless()? {
            if self.end_unstarted(&task_id, "spirit_unloaded") {
                ended.push(task_id);
            }
        }
        Ok(ended)
    }

    /// Ids of the accepted tasks whose Spirit has no pump here.
    fn slotless(&self) -> Result<Vec<String>, StoreError> {
        let Ok(store) = self.store() else {
            return Ok(Vec::new());
        };
        Ok(store
            .non_terminal()?
            .into_iter()
            .filter(|task| {
                task.state == StoredState::Accepted && !self.is_directable(&task.spirit_id)
            })
            .map(|task| task.task_id)
            .collect())
    }

    /// The boot's settlement of tasks whose Spirit this root did not load. With `end` (the root the Host file
    /// describes) they are ended ([`Self::end_slotless`]); any other root leaves them alone and says how many there
    /// are. Says what it did, or why it could not look.
    fn settle_slotless(&self, end: bool) {
        if end {
            match self.end_slotless() {
                Ok(ended) if ended.is_empty() => {}
                Ok(ended) => eprintln!(
                    "maos: {} accepted task(s) name a Spirit this root did not load; ended spirit_unloaded: {}",
                    ended.len(),
                    ended.join(", ")
                ),
                Err(error) => eprintln!(
                    "maos: accepted tasks of Spirits this root did not load could not be checked ({error})"
                ),
            }
            return;
        }
        match self.slotless() {
            Ok(left) if left.is_empty() => {}
            Ok(left) => eprintln!(
                "maos: {} accepted task(s) name a Spirit this root did not load; left for the Host that accepted them",
                left.len()
            ),
            Err(error) => eprintln!(
                "maos: accepted tasks of Spirits this root did not load could not be checked ({error})"
            ),
        }
    }

    /// The caller was told the task exists (the door or an A2A peer received the acceptance answer): the
    /// ordering trace's `acknowledge` event. A no-op without a trace sink.
    pub fn acknowledged(&self, task_id: &str) {
        if let Ok(store) = self.store() {
            store.trace_event("acknowledge", Some(task_id));
        }
    }

    /// The Host is stopping: no task is accepted or delivered from here, and a turn the stop
    /// cuts short is left running in the store. Call it before the Spirits are unloaded.
    pub fn quiesce(&self) {
        self.lock().shutdown = true;
        self.wake.notify_all();
    }

    /// [`Self::quiesce`], and let go of every pump's runner. Queued tasks stay `accepted` and a
    /// running one stays `running` in the store; the next boot's interim rule classifies them.
    pub fn shutdown(&self) {
        let mut inner = self.lock();
        inner.shutdown = true;
        inner.spirits.clear();
        // No task will start again: drop every assertion still held in memory.
        inner.assertions.clear();
        drop(inner);
        self.wake.notify_all();
    }

    /// [`Self::shutdown`], then wait for every pump thread to leave, so the Arcs they hold
    /// (and through them the audit writer's senders) are released before the root drains. A
    /// pump inside a turn leaves when that turn ends, so stop the sessions first.
    pub async fn stop(self: Arc<Self>) {
        self.shutdown();
        let _ = tokio::task::spawn_blocking(move || {
            let threads = std::mem::take(
                &mut *self
                    .threads
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()),
            );
            for thread in threads {
                let _ = thread.join();
            }
        })
        .await;
    }

    /// Accept one task for the operator door: refuse past the bounds, commit it to the store,
    /// journal the accept row. The task is **not** queued yet: the caller sends its answer and
    /// then calls [`Self::release`] (so a kill between the two leaves an acknowledged task that
    /// no turn has started, which the boot rule runs once). Never waits on the Spirit.
    ///
    /// A carried `assertion` (Story 23-2) is verified first, before anything is committed: one
    /// that fails (or finds no verifier installed) is `AssertionInvalid` and queues nothing. A
    /// replay under a known key returns the first task and never re-binds it to a different
    /// assertion; the replay's own assertion is still verified, so an invalid one is refused.
    /// Verification may wait on the identity provider's refresh, so call this off the async
    /// workers.
    pub fn accept_admitted(
        &self,
        actor: &maos_domain::ports::OperatorPrincipal,
        spirit_id: &str,
        text: &str,
        key: Option<&str>,
        assertion: Option<&Assertion>,
        operation_id: &str,
    ) -> Result<Accepted, AcceptError> {
        let actor_key = actor.key();
        self.accept_as(
            Submitter::Door(&actor_key),
            spirit_id,
            text,
            key,
            assertion,
            Some(operation_id),
            false,
        )
    }

    /// [`Self::accept_admitted`] for a caller that has no operation of its own (the tests): the
    /// task is queued before this returns.
    pub fn accept(
        &self,
        actor: &maos_domain::ports::OperatorPrincipal,
        spirit_id: &str,
        text: &str,
        key: Option<&str>,
        assertion: Option<&Assertion>,
    ) -> Result<Accepted, AcceptError> {
        let actor_key = actor.key();
        self.accept_as(
            Submitter::Door(&actor_key),
            spirit_id,
            text,
            key,
            assertion,
            None,
            true,
        )
    }

    /// The answer to an identical retry of an `ask`, decided before the Spirit's state is looked at: a
    /// client that lost its acknowledgement must get its committed task back whether the Spirit is running,
    /// paused, quarantined or gone. Only the same actor's key for the same Spirit can match (the scoped key
    /// carries both). `Ok(None)` is no key, or a key that names no live task (take the accept path); a key
    /// that names another request is [`AcceptError::Conflict`]. Creates nothing and queues nothing. Off the
    /// async workers, as [`Self::accept_admitted`].
    ///
    /// # Errors
    /// [`AcceptError::AssertionInvalid`] for a carried assertion that fails verification,
    /// [`AcceptError::Conflict`], or the store's typed refusal.
    pub fn replay_admitted(
        &self,
        actor: &maos_domain::ports::OperatorPrincipal,
        spirit_id: &str,
        text: &str,
        key: Option<&str>,
        assertion: Option<&Assertion>,
    ) -> Result<Option<Accepted>, AcceptError> {
        let Some(key) = key else {
            return Ok(None);
        };
        self.verify_assertion(assertion)?;
        let Ok(store) = self.store() else {
            // The accept path answers a store that cannot be read with its typed code.
            return Ok(None);
        };
        let actor_key = actor.key();
        let who = Submitter::Door(&actor_key);
        let legacy = ask_replay_digest(&actor_key, spirit_id, key);
        let request = AcceptRequest {
            origin: who.origin(),
            actor: who.actor(),
            spirit_id,
            text,
            requires_assertion: assertion.is_some(),
            // Not read by a replay: nothing is created.
            class_id: "",
            operation_id: "",
            key: Some(ScopedKey {
                scope: who.scope(),
                principal: who.actor(),
                key,
                legacy_digest: Some(&legacy[..]),
            }),
            limits: self.limits.store_limits(who),
        };
        store.trace_event("client_request", None);
        Ok(store
            .replay_of(&request)
            .map_err(|error| AcceptError::from_store(&error))?
            .map(|acceptance| Self::accepted_of(&acceptance)))
    }

    fn accepted_of(acceptance: &maos_task_store::Acceptance) -> Accepted {
        Accepted {
            task_id: acceptance.task_id.clone(),
            replayed: acceptance.replayed,
            state: TaskState::from_stored(acceptance.state),
            operation_id: acceptance.operation_id.clone(),
            replay_until_ns: acceptance
                .replay_until_ns
                .map(|ns| u64::try_from(ns).unwrap_or_default()),
            fingerprint_unchecked: acceptance.fingerprint_unchecked,
        }
    }

    /// A carried assertion must verify before anything is read or committed under it.
    fn verify_assertion(&self, assertion: Option<&Assertion>) -> Result<(), AcceptError> {
        let Some(assertion) = assertion else {
            return Ok(());
        };
        let check = self
            .assertion_check
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if check.is_some_and(|check| check.check(assertion).is_ok()) {
            Ok(())
        } else {
            Err(AcceptError::AssertionInvalid)
        }
    }

    /// Story 23-5 — accept one task for an authenticated A2A peer. The task carries origin
    /// `a2a` and `peer` (the operator's peer NAME, never a subject or token) as its actor; it
    /// carries no assertion (a remote token never governs local capability mints,
    /// D-23-5-17 A), and it counts against the `a2a` quotas as well as the shared ones.
    /// `message_key` is the peer's `messageId`: a repeat returns the first task, a repeat with
    /// a different body is [`AcceptError::Conflict`]. The CALLER must already have passed the
    /// shared consent entry; this registry only mints and bounds. The task is queued before
    /// this returns. Off the async workers (it commits and journals).
    pub fn accept_peer(
        &self,
        peer: &str,
        spirit_id: &str,
        text: &str,
        message_key: Option<&str>,
    ) -> Result<Accepted, AcceptError> {
        self.accept_as(
            Submitter::Peer(peer),
            spirit_id,
            text,
            message_key,
            None,
            None,
            true,
        )
    }

    /// Story 39.5 — accept, journal and queue one task for an authenticated MCP caller. `key` is the caller's
    /// idempotency key, scoped to (caller, Spirit).
    ///
    /// # Errors
    /// As [`Self::accept_peer`].
    pub fn accept_caller(
        &self,
        caller: &str,
        spirit_id: &str,
        text: &str,
        key: &str,
    ) -> Result<Accepted, AcceptError> {
        self.accept_as(
            Submitter::Caller(caller),
            spirit_id,
            text,
            Some(key),
            None,
            None,
            true,
        )
    }

    // maos-control: task_idempotency
    #[allow(clippy::too_many_arguments)]
    fn accept_as(
        &self,
        who: Submitter<'_>,
        spirit_id: &str,
        text: &str,
        key: Option<&str>,
        assertion: Option<&Assertion>,
        operation_id: Option<&str>,
        release: bool,
    ) -> Result<Accepted, AcceptError> {
        self.verify_assertion(assertion)?;
        let store = self
            .store()
            .map_err(|error| AcceptError::from_store(&error))?;
        let class_id = {
            let inner = self.lock();
            if inner.shutdown {
                return Err(AcceptError::ShuttingDown);
            }
            let Some(slot) = inner.spirits.get(spirit_id) else {
                return Err(AcceptError::NotDirectable);
            };
            slot.runner
                .class_for(spirit_id, !matches!(who, Submitter::Door(_)), text)
                .id
        };
        let operation = operation_id.map_or_else(
            || format!("{}.{}", who.origin(), ulid::Ulid::new()),
            str::to_owned,
        );
        let legacy = match (who, key) {
            (Submitter::Door(actor), Some(key)) => Some(ask_replay_digest(actor, spirit_id, key)),
            _ => None,
        };
        let scoped = key.map(|key| ScopedKey {
            scope: who.scope(),
            principal: who.actor(),
            key,
            legacy_digest: legacy.as_ref().map(|digest| &digest[..]),
        });
        let request = AcceptRequest {
            origin: who.origin(),
            actor: who.actor(),
            spirit_id,
            text,
            requires_assertion: assertion.is_some(),
            class_id: &class_id,
            operation_id: &operation,
            key: scoped,
            limits: self.limits.store_limits(who),
        };
        // The ordering trace's first event: a request reached intake (a no-op without a trace sink).
        store.trace_event("client_request", None);
        let acceptance = store
            .accept(&request)
            .map_err(|error| AcceptError::from_store(&error))?;
        let accepted = Self::accepted_of(&acceptance);
        if acceptance.replayed {
            return Ok(accepted);
        }
        #[cfg(feature = "crash-points")]
        crate::crash_points::kill_point(crate::crash_points::ACCEPT_AFTER_STORE_COMMIT);
        // Log before deliver (I2): the accept row follows the store commit and precedes anything the
        // pump can do with the task. A task whose row cannot be written is ended, never delivered.
        let record = TaskRecord {
            task_id: acceptance.task_id.clone(),
            spirit_id: spirit_id.to_owned(),
            origin: who.origin().to_owned(),
            actor: who.actor().to_owned(),
            state: TaskState::Queued,
            result: None,
            halt: None,
            reason: None,
            accepted_ns: u64::try_from(acceptance.accepted_ns).unwrap_or_default(),
            ended_ns: None,
            operation_id: Some(acceptance.operation_id.clone()),
            replay_until_ns: None,
        };
        match self.host.write_accepted(&record) {
            // The row is in the log (written now, or found by its claim): set the marker. Until it is set the task
            // is never queued. A marker that cannot be set ends the task like a failed append.
            Ok(write) => {
                // Before the marker: whoever finds the marked task in the store finds it held.
                self.lock().held.insert(acceptance.task_id.clone());
                if let Err(error) = self.confirm_acceptance(store, &acceptance.task_id, write) {
                    self.lock().held.remove(&acceptance.task_id);
                    return Err(unsettled_accept(
                        store,
                        &acceptance.task_id,
                        error.to_string(),
                    ));
                }
            }
            // The append failed, or the claim table cannot be read (whether the row exists is not known; nothing was
            // inserted): the task is ended and never delivered.
            Err(RowError::Unavailable(error) | RowError::Uncertain(error)) => {
                return Err(unsettled_accept(store, &acceptance.task_id, error));
            }
        }
        if let Some(assertion) = assertion {
            self.lock()
                .assertions
                .insert(acceptance.task_id.clone(), assertion.clone());
        }
        if release {
            self.release(&acceptance.task_id);
        }
        Ok(accepted)
    }

    /// Queue an accepted task for its Spirit's pump and wake it. Idempotent: a task already
    /// queued or running is left alone. When the store cannot be read now, the maintenance thread tries again.
    pub fn release(&self, task_id: &str) {
        self.lock().held.remove(task_id);
        let Ok(store) = self.store() else {
            return;
        };
        let task = match store.task(task_id) {
            Ok(Some(task)) => task,
            Ok(None) => return,
            Err(error) => return self.release_later(task_id, &error),
        };
        // The marker is the only thing that lets a task be queued.
        if task.state != StoredState::Accepted || !task.acceptance_logged {
            return;
        }
        match self.may_queue(store, &task) {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => return self.release_later(task_id, &error),
        }
        let mut inner = self.lock();
        if inner.shutdown {
            return;
        }
        if let Some(slot) = inner.spirits.get_mut(&task.spirit_id) {
            if !slot.queue.iter().any(|queued| queued == task_id)
                && slot.running.as_deref() != Some(task_id)
            {
                // The event comes before the push: the pump takes this lock to see the task, so its first
                // event cannot precede this one.
                store.trace_event("enqueue", Some(task_id));
                slot.queue.push_back(task_id.to_owned());
            }
        }
        drop(inner);
        self.wake.notify_all();
    }

    /// One task, from the store. `Ok(None)` is an id the store never accepted (or whose rows
    /// result retention removed); an unreadable store is an error, never `None`.
    ///
    /// # Errors
    /// The store is fenced, unreadable, or the sealed result does not open.
    pub fn get(&self, task_id: &str) -> Result<Option<TaskRecord>, StoreError> {
        let store = self.store()?;
        let Some(view) = store.task(task_id)? else {
            return Ok(None);
        };
        Ok(Some(self.record(store, &view)?))
    }

    /// The Story 23-5 read boundary (D-23-5-12 A): one task, only if it is an `a2a` task
    /// accepted for `peer`. A task of another peer, of the door, or one this Host never
    /// accepted are all `None`, indistinguishable to the caller (A2A §3.3.2).
    ///
    /// # Errors
    /// As [`Self::get`].
    pub fn get_for_peer(
        &self,
        peer: &str,
        task_id: &str,
    ) -> Result<Option<TaskRecord>, StoreError> {
        self.get_owned(ORIGIN_A2A, peer, task_id)
    }

    /// Story 39.7 — one task, only if it is an `mcp` task of `caller`, read by (origin, actor) as
    /// [`Self::get_for_peer`] does.
    ///
    /// # Errors
    /// As [`Self::get`].
    pub fn get_for_caller(
        &self,
        caller: &str,
        task_id: &str,
    ) -> Result<Option<TaskRecord>, StoreError> {
        self.get_owned(ORIGIN_MCP, caller, task_id)
    }

    /// The owner is checked before the result is opened: a stranger's task whose result does not open answers as one
    /// that was never there.
    fn get_owned(
        &self,
        origin: &str,
        actor: &str,
        task_id: &str,
    ) -> Result<Option<TaskRecord>, StoreError> {
        let store = self.store()?;
        store
            .task(task_id)?
            .filter(|view| view.origin == origin && view.actor == actor)
            .map(|view| self.record(store, &view))
            .transpose()
    }

    /// `peer`'s own `a2a` tasks, newest first (end time, else accept time, then id).
    ///
    /// # Errors
    /// As [`Self::get`].
    pub fn list_for_peer(&self, peer: &str) -> Result<Vec<TaskRecord>, StoreError> {
        let store = self.store()?;
        store
            .list_for_peer(peer)?
            .iter()
            .map(|view| self.record(store, view))
            .collect()
    }

    fn record(&self, store: &TaskStore, view: &TaskView) -> Result<TaskRecord, StoreError> {
        let result = if view.has_result {
            store.result_text(&view.task_id)?
        } else {
            None
        };
        Ok(TaskRecord::from_view(view, result))
    }

    /// The Spirit left (unload, uninstall): its queued tasks end `failed/spirit_unloaded`. The
    /// running one ends when its turn does.
    pub fn spirit_unloaded(&self, spirit_id: &str) {
        let drained: Vec<String> = {
            let mut inner = self.lock();
            match inner.spirits.get_mut(spirit_id) {
                Some(slot) => slot.queue.drain(..).collect(),
                None => Vec::new(),
            }
        };
        for task_id in drained {
            self.end_unstarted(&task_id, "spirit_unloaded");
        }
    }

    fn pump(self: Arc<Self>, spirit_id: &str) {
        loop {
            let (task_id, runner) = {
                let mut inner = self.lock();
                loop {
                    if inner.shutdown {
                        return;
                    }
                    let Some(slot) = inner.spirits.get(spirit_id) else {
                        return;
                    };
                    if let Some(front) = slot.queue.front() {
                        break (front.clone(), Arc::clone(&slot.runner));
                    }
                    inner = self
                        .wake
                        .wait_timeout(inner, PUMP_TICK)
                        .unwrap_or_else(|error| error.into_inner())
                        .0;
                }
            };
            // Only a running Spirit is handed work; a paused one holds its queue.
            match self.host.spirit_state(spirit_id) {
                SpiritRunState::Running => {}
                SpiritRunState::Unloaded => {
                    self.pop_front_if(spirit_id, &task_id);
                    self.end_unstarted(&task_id, "spirit_unloaded");
                    continue;
                }
                SpiritRunState::Quarantined => {
                    self.pop_front_if(spirit_id, &task_id);
                    self.end_unstarted(&task_id, "spirit_quarantined");
                    continue;
                }
                SpiritRunState::NotRunning(_) => {
                    let inner = self.lock();
                    let _ = self.wake.wait_timeout(inner, PUMP_TICK);
                    continue;
                }
            }
            let started_ns = self.host.now_ns();
            let Some(Dispatch {
                text,
                peer,
                attempt,
            }) = self.take_for_turn(spirit_id, &task_id)
            else {
                continue;
            };
            let assertion = self.lock().assertions.remove(&task_id);
            let attempt_id = attempt.attempt_id.clone();
            let refused = |detail: &str| -> Result<String, RunFailure> {
                Err(RunFailure {
                    reason: "dispatch_refused",
                    detail: detail.into(),
                })
            };
            // The dispatch marker is committed and synced before the router (installed Spirits) or `handle_task`
            // (native Mira) is called. It, and never a log row or the frame-id index, is the evidence that this
            // attempt may have been dispatched: a failure to commit it dispatches nothing.
            // The log then records how far the store has come, so this store put back to before the marker does not
            // start: it would deliver the task again.
            let marked = self.store().and_then(|store| {
                let marked = store.mark_dispatching(&task_id, &attempt_id)?;
                if marked {
                    self.record_generation(store)?;
                }
                Ok(marked)
            });
            if !matches!(marked, Ok(true)) {
                self.finish(
                    spirit_id,
                    &task_id,
                    &attempt_id,
                    started_ns,
                    refused("the dispatch could not be recorded"),
                );
                continue;
            }
            #[cfg(feature = "crash-points")]
            {
                use crate::crash_points::{
                    kill_point, ATTEMPT_SECOND_DISPATCH_MARKER_COMMIT, DISPATCH_AFTER_MARKER,
                };
                if attempt.n == 2 {
                    kill_point(ATTEMPT_SECOND_DISPATCH_MARKER_COMMIT);
                }
                kill_point(DISPATCH_AFTER_MARKER);
            }
            let Ok(ulid) = ulid::Ulid::from_string(&attempt_id) else {
                self.finish(
                    spirit_id,
                    &task_id,
                    &attempt_id,
                    started_ns,
                    refused("attempt id is not a ULID"),
                );
                continue;
            };
            let class = ClassDecl {
                id: attempt.class_id.clone(),
                effect: runner.effect_of_class(&attempt.class_id),
            };
            let context = AttemptContext {
                task_id: &task_id,
                attempt_id: ulid.to_bytes(),
                attempt_n: attempt.n,
                effect_key: effect_key(&task_id, &class.id),
                class: &class,
            };
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match &peer {
                Some((peer, intent)) => {
                    runner.run_peer_attempt(&context, &text, &PeerTask { peer, intent })
                }
                None => runner.run_attempt(&context, &text, assertion.as_ref()),
            }))
            .unwrap_or_else(|_| {
                Err(RunFailure {
                    reason: "dispatch_refused",
                    detail: "the Spirit's turn runner panicked".into(),
                })
            });
            self.finish(spirit_id, &task_id, &attempt_id, started_ns, outcome);
        }
    }

    /// Read the request text and the peer from the store, then mark the task running. `None`
    /// when the task cannot start now: it is left queued (the store is unreadable or its key is
    /// down, retried on the next tick) or dropped from the queue (it ended or was started
    /// elsewhere).
    fn take_for_turn(&self, spirit_id: &str, task_id: &str) -> Option<Dispatch> {
        let held = || {
            let inner = self.lock();
            let _ = self.wake.wait_timeout(inner, PUMP_TICK);
        };
        let store = match self.store() {
            Ok(store) => store,
            Err(_) => {
                held();
                return None;
            }
        };
        let read = store
            .task(task_id)
            .and_then(|view| store.request_text(task_id).map(|text| (view, text)));
        let (view, text) = match read {
            // Only a task whose acceptance row is logged (the marker) is ever delivered.
            Ok((Some(view), Some(text)))
                if view.state == StoredState::Accepted && view.acceptance_logged =>
            {
                (view, text)
            }
            Ok(_) => {
                // Ended, erased, started by someone else or not yet logged: it is not this pump's to run.
                self.pop_front_if(spirit_id, task_id);
                return None;
            }
            // Permanent: this task's request never opens under its row, so waiting cannot help and it
            // would hold its Spirit's queue for ever. Nothing was delivered; it ends with a closed reason.
            Err(StoreError::SealInvalid(why)) => {
                eprintln!(
                    "maos: task {task_id} cannot be read ({why}); it is ended dispatch_refused"
                );
                self.pop_front_if(spirit_id, task_id);
                self.end_unstarted(task_id, "dispatch_refused");
                return None;
            }
            Err(error) => {
                self.note_hold(task_id, "is not readable yet", &error);
                held();
                return None;
            }
        };
        // The assertion died with the process that held it: a task that needs one and has none must
        // not run without it.
        if view.requires_assertion && !self.lock().assertions.contains_key(task_id) {
            self.pop_front_if(spirit_id, task_id);
            self.end_unstarted(task_id, "assertion_not_replayable");
            return None;
        }
        // The attempt has its own id, committed before anything is dispatched (story 43.5).
        let attempt = match store.begin_attempt(task_id) {
            Ok(Some(attempt)) => {
                self.holds.forget(task_id);
                attempt
            }
            Ok(None) => {
                self.pop_front_if(spirit_id, task_id);
                return None;
            }
            Err(error) => {
                self.note_hold(task_id, "could not be started", &error);
                held();
                return None;
            }
        };
        #[cfg(feature = "crash-points")]
        {
            use crate::crash_points::{
                kill_point, ATTEMPT_AFTER_BEGIN_COMMIT, ATTEMPT_SECOND_BEGIN_COMMIT,
            };
            match attempt.n {
                1 => kill_point(ATTEMPT_AFTER_BEGIN_COMMIT),
                2 => kill_point(ATTEMPT_SECOND_BEGIN_COMMIT),
                _ => {}
            }
        }
        let mut inner = self.lock();
        let slot = inner.spirits.get_mut(spirit_id)?;
        if slot.queue.front().map(String::as_str) == Some(task_id) {
            slot.queue.pop_front();
        }
        slot.running = Some(task_id.to_owned());
        let peer = outside_intent(&view.origin).map(|intent| (view.actor, intent));
        Some(Dispatch {
            text,
            peer,
            attempt,
        })
    }

    fn pop_front_if(&self, spirit_id: &str, task_id: &str) {
        if let Some(slot) = self.lock().spirits.get_mut(spirit_id) {
            if slot.queue.front().map(String::as_str) == Some(task_id) {
                slot.queue.pop_front();
            }
        }
    }

    /// End a task that never started with a typed reason, and journal its terminal row. Whether this call
    /// ended it.
    fn end_unstarted(&self, task_id: &str, reason: &'static str) -> bool {
        self.lock().assertions.remove(task_id);
        self.holds.forget(task_id);
        let Ok(store) = self.store() else {
            return false;
        };
        match store.fail_unstarted(task_id, reason) {
            Ok(Ended::Won(_)) => {
                #[cfg(feature = "crash-points")]
                crate::crash_points::kill_point(crate::crash_points::TERMINAL_AFTER_COMMIT);
                self.publish(task_id);
                true
            }
            Ok(_) => false,
            Err(error) => {
                eprintln!("maos: task {task_id} could not be ended {reason} ({error})");
                false
            }
        }
    }

    /// Say once per change why a task stays queued: the pump retries every tick and must not repeat the line.
    fn note_hold(&self, task_id: &str, what: &str, error: &StoreError) {
        let line = format!("{what} ({error}); it stays queued");
        if self.holds.first_time(task_id, &line) {
            eprintln!("maos: task {task_id} {line}");
        }
    }

    /// Classify a finished turn on the evidence in memory, commit its one terminal record and publish it.
    fn finish(
        &self,
        spirit_id: &str,
        task_id: &str,
        attempt_id: &str,
        started_ns: u64,
        outcome: Result<String, RunFailure>,
    ) {
        #[cfg(feature = "crash-points")]
        if outcome.is_ok() {
            crate::crash_points::kill_point(crate::crash_points::REPLY_AFTER_REPLY_ROW);
        }
        #[cfg(feature = "crash-points")]
        {
            self.offer_stale_input(task_id, attempt_id);
            self.hold_for_erasure(task_id);
        }
        let stopping = self.lock().shutdown;
        // A halt the kernel recorded on the target while the task ran wins over any answer.
        let halt = self.host.halt_since(spirit_id, started_ns);
        let mut answer: Option<String> = None;
        let mut failure: Option<&'static str> = None;
        let mut orphaned = false;
        match outcome {
            // The stored result is the caller-facing text: the runner's answer, redacted. The raw answer is
            // never stored and never read out.
            Ok(raw) => match String::from_utf8(redact_free_text(raw.as_bytes()).into_owned()) {
                Ok(text) => answer = Some(text),
                Err(_) => failure = Some("reply_unavailable"),
            },
            Err(run_failure) => {
                failure = Some(closed_reason(run_failure.reason, "dispatch_refused"));
                let is_peer = self
                    .store()
                    .ok()
                    .and_then(|store| store.task(task_id).ok().flatten())
                    .is_some_and(|view| outside_intent(&view.origin).is_some());
                if is_peer {
                    // A peer's task never prints the Spirit id or the runner's detail.
                    eprintln!(
                        "maos: outside task {task_id} gave no answer: {}",
                        run_failure.reason
                    );
                } else {
                    eprintln!(
                        "maos: task {task_id} for '{spirit_id}' gave no answer: {}: {}",
                        run_failure.reason, run_failure.detail
                    );
                }
                if run_failure.reason == "session_ended" {
                    if self.orphan_row_within_grace(attempt_id) {
                        orphaned = true;
                    } else {
                        match self.host.spirit_state(spirit_id) {
                            SpiritRunState::Unloaded => failure = Some("spirit_unloaded"),
                            SpiritRunState::Quarantined => failure = Some("spirit_quarantined"),
                            _ => {}
                        }
                    }
                }
            }
        }
        // A stop that cut the turn short leaves the task `running`: the next boot classifies it.
        if stopping && answer.is_none() && halt.is_none() {
            self.clear_running(spirit_id, task_id);
            return;
        }
        let propose = |halt: Option<&TaskHalt>| {
            decide(&Evidence {
                halt: halt.map(|halt| (halt.halt_id.as_str(), halt.state.as_str())),
                answer: answer.as_deref(),
                orphaned,
                failure,
            })
        };
        let mut proposal = propose(halt.as_ref());
        let ended = self.commit_terminal(task_id, attempt_id, &mut proposal, || {
            // The halt is asked for again after the result is sealed: the seal may wait on the key service, and a
            // halt recorded meanwhile wins over the answer too. One recorded during the commit itself comes after it.
            if halt.is_some() {
                return None;
            }
            self.host
                .halt_since(spirit_id, started_ns)
                .map(|halt| propose(Some(&halt)))
        });
        match ended {
            Ok(Ended::Won(_)) => {
                #[cfg(feature = "crash-points")]
                crate::crash_points::kill_point(crate::crash_points::TERMINAL_AFTER_COMMIT);
                self.publish(task_id);
                // The operator may have resolved the halt while the turn still ran, when no task named it yet. A
                // resolution made from here on finds the task.
                if let Some((halt_id, _)) = proposal.halt.as_ref() {
                    if let Some(resolution) = self.host.halt_decision(halt_id) {
                        if let Err(error) = self.record_halt_resolution(halt_id, resolution) {
                            eprintln!("maos: the resolution of a halted task was not recorded ({error})");
                        }
                    }
                }
            }
            #[cfg(feature = "crash-points")]
            Ok(Ended::AlreadyTerminal(view)) if view.erasing => {
                println!("late-result-refused {task_id}");
            }
            Ok(Ended::StaleAttempt) => eprintln!(
                "maos: task {task_id} runs a later attempt; the outcome of attempt {attempt_id} is dropped"
            ),
            Ok(_) => {}
            Err(error) => eprintln!(
                "maos: task {task_id} ended {} but its terminal record was not committed ({error}); it stays running until the next boot",
                proposal.state.as_str()
            ),
        }
        self.clear_running(spirit_id, task_id);
    }

    /// K38: with the input point armed, keep the finished turn's result back until the task is being erased.
    #[cfg(feature = "crash-points")]
    fn hold_for_erasure(&self, task_id: &str) {
        let Ok(store) = self.store() else {
            return;
        };
        if crate::crash_points::fault_point(crate::crash_points::ERASE_LIVE_TASK).is_ok() {
            return;
        }
        let until = std::time::Instant::now() + Duration::from_secs(60);
        while std::time::Instant::now() < until
            && !matches!(store.task(task_id), Ok(Some(view)) if view.erasing)
        {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// K34: with the input point armed and an earlier attempt on record, hand the Host that attempt's late reply and
    /// terminal proposal before this attempt ends, and say on standard output what was refused.
    #[cfg(feature = "crash-points")]
    fn offer_stale_input(&self, task_id: &str, attempt_id: &str) {
        let Ok(store) = self.store() else {
            return;
        };
        let Ok(attempts) = store.attempts(task_id) else {
            return;
        };
        let Some(earlier) = attempts.iter().find(|a| a.attempt_id != attempt_id) else {
            return;
        };
        if crate::crash_points::fault_point(crate::crash_points::TERMINAL_STALE_ATTEMPT).is_ok() {
            return;
        }
        let ids = (
            ulid::Ulid::from_string(attempt_id),
            ulid::Ulid::from_string(&earlier.attempt_id),
        );
        if let (Ok(current), Ok(stale)) = ids {
            if maos_iac::adapter::mailbox::late_reply_is_refused(
                current.to_bytes(),
                stale.to_bytes(),
            ) {
                println!("stale-input-refused late_wire_reply {task_id}");
            }
        }
        let proposal = decide(&Evidence {
            answer: Some("the earlier attempt's answer"),
            ..Evidence::default()
        });
        if matches!(
            store.terminalize(task_id, &earlier.attempt_id, &proposal),
            Ok(Ended::StaleAttempt)
        ) {
            println!("stale-input-refused stale_store_proposal {task_id}");
        }
    }

    /// The one terminal commit of a running attempt. A result that cannot be sealed ends the task `failed` with
    /// `reply_unavailable` rather than leaving it running: its effects happened, and no answer is exposed that the
    /// store could not hold. `last_word` is asked after the seal and may replace the proposal; `proposal` is what was
    /// committed.
    fn commit_terminal(
        &self,
        task_id: &str,
        attempt_id: &str,
        proposal: &mut Proposal,
        last_word: impl FnOnce() -> Option<Proposal>,
    ) -> Result<Ended, StoreError> {
        let store = self.store()?;
        let mut sealed = match store.seal_outcome(task_id, proposal) {
            Err(StoreError::SealUnavailable(_)) => {
                *proposal = Proposal::failed("reply_unavailable");
                store.seal_outcome(task_id, proposal)?
            }
            sealed => sealed?,
        };
        if let Some(replacement) = last_word() {
            sealed = store.seal_outcome(task_id, &replacement)?;
            *proposal = replacement;
        }
        store.terminalize_sealed(task_id, attempt_id, proposal, sealed)
    }

    /// Make a committed end visible: journal its terminal row unless it is logged, then wake whoever waits. An end that
    /// cannot be read back now is published by the maintenance thread.
    pub fn publish(&self, task_id: &str) {
        let Ok(store) = self.store() else {
            return;
        };
        let view = match store.task(task_id) {
            Ok(Some(view)) if view.state.is_terminal() => view,
            Ok(_) => return,
            Err(error) => {
                eprintln!("maos: task {task_id} ended and could not be read back ({error})");
                self.rows_owed
                    .store(true, std::sync::atomic::Ordering::SeqCst);
                return;
            }
        };
        if !view.terminal_logged && self.journal_terminal(&view) {
            #[cfg(feature = "crash-points")]
            crate::crash_points::kill_point(crate::crash_points::PUBLISH_AFTER_MARKER);
        }
        self.announce_end(&view);
    }

    /// Record how the halt `halt_id` was resolved on the tasks it ended, then log it. Called after the decision row
    /// of `halt.resolve` is durable; a row that cannot be logged now is retried by the maintenance thread.
    ///
    /// # Errors
    /// The store refuses or cannot be written.
    pub fn record_halt_resolution(
        &self,
        halt_id: &str,
        resolution: &str,
    ) -> Result<(), StoreError> {
        let store = self.store()?;
        store.record_halt_resolution(halt_id, resolution)?;
        self.log_halt_resolutions(store);
        Ok(())
    }

    /// Record in the log how far the store has come.
    fn record_generation(&self, store: &TaskStore) -> Result<(), StoreError> {
        self.host
            .raise_store_generation(store.store_id(), store.commit_seq()?)
            .map_err(|error| {
                StoreError::Unavailable(format!(
                    "the log did not record the task store's generation: {error}"
                ))
            })
    }

    fn clear_running(&self, spirit_id: &str, task_id: &str) {
        let mut inner = self.lock();
        if let Some(slot) = inner.spirits.get_mut(spirit_id) {
            if slot.running.as_deref() == Some(task_id) {
                slot.running = None;
            }
        }
        inner.assertions.remove(task_id);
        drop(inner);
        self.wake.notify_all();
    }

    /// Wake whoever waits on an end: pumps, and blocking A2A sends.
    fn announce_end(&self, view: &TaskView) {
        self.wake.notify_all();
        #[cfg(feature = "online-adapters")]
        if view.origin == ORIGIN_A2A {
            self.peer_completed.notify_waiters();
        }
        #[cfg(not(feature = "online-adapters"))]
        let _ = view;
    }

    fn orphan_row_within_grace(&self, attempt_id: &str) -> bool {
        let until = std::time::Instant::now() + self.limits.orphan_grace;
        loop {
            if self.host.orphan_row(attempt_id) {
                return true;
            }
            if std::time::Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// D-22-4-09 A — the halt the kernel recorded on `spirit_pid` at or after `since_ns`, newest
/// first. One running task per Spirit makes the correlation unambiguous.
pub fn halt_for_task(
    registry: &maos_kernel_core::halt::HaltRegistry,
    spirit_pid: u32,
    since_ns: u64,
) -> Option<TaskHalt> {
    let mut halts = registry.halt_metadata_for_spirit(spirit_pid, since_ns);
    halts.sort_by_key(|(_, meta)| std::cmp::Reverse(meta.fired_ns));
    let (halt_id, _) = halts.into_iter().next()?;
    let state = registry
        .lookup_state(&halt_id)
        .map_or_else(|| "Unknown".to_owned(), |state| format!("{state:?}"));
    Some(TaskHalt {
        halt_id: halt_id.as_str().to_owned(),
        state,
    })
}

/// What [`TaskLog::legacy_scan`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LegacyScan {
    /// Ids of the `task.<id>:accepted` rows after the scan position, in log order.
    pub accepted: Vec<String>,
    /// Per task, the SHA-256 digests of the door keys that named it.
    pub keys: HashMap<String, Vec<Vec<u8>>>,
    /// Per task, the operation that accepted it, where a key row named one.
    pub operations: HashMap<String, String>,
    /// The highest log row id read: the position the next scan starts from.
    pub high_water: i64,
}

/// The Transparency-Log side of the registry (D-22-4-08 A): every row a task leaves, and the
/// read-back that rebuilds a finished task from them.
pub struct TaskLog {
    log: Arc<maos_kernel_core::iac::TransparencyLogAdapter>,
}

impl TaskLog {
    pub fn new(log: Arc<maos_kernel_core::iac::TransparencyLogAdapter>) -> Self {
        Self { log }
    }

    fn correlation(task_id: &str) -> String {
        format!("maos.task/{task_id}")
    }

    /// Append one row once through the log's append-once operation (story 43.4): the row and its permanent claim
    /// commit together, a repeat is `AlreadyExists`, and no failure panics.
    fn append_once(
        &self,
        task_id: &str,
        kind: maos_kernel_core::iac::transparency_log::TaskEventKind,
        pid: u32,
        intent: &str,
        payload: &serde_json::Value,
    ) -> Result<RowWrite, RowError> {
        self.append(task_id, kind, pid, intent, payload, true)
    }

    fn append(
        &self,
        task_id: &str,
        kind: maos_kernel_core::iac::transparency_log::TaskEventKind,
        pid: u32,
        intent: &str,
        payload: &serde_json::Value,
        claimed: bool,
    ) -> Result<RowWrite, RowError> {
        use maos_kernel_core::iac::transparency_log::{TaskAppend, TaskEvent, TaskLogError};
        let correlation = Self::correlation(task_id);
        let body = payload.to_string();
        let event = TaskEvent {
            task_id,
            kind,
            spirit_pid: pid,
            intent,
            correlation_id: &correlation,
            payload: body.as_bytes(),
            claimed,
        };
        match self.log.append_task_event(&event) {
            Ok(TaskAppend::Written(_)) => Ok(RowWrite::Written),
            Ok(TaskAppend::AlreadyExists(_)) => Ok(RowWrite::AlreadyExists),
            Err(error @ TaskLogError::ClaimsUnreadable) => {
                Err(RowError::Uncertain(error.to_string()))
            }
            Err(error @ TaskLogError::WriteFailed) => Err(RowError::Unavailable(error.to_string())),
        }
    }

    /// The accept row `task.<id>:accepted`, once.
    ///
    /// # Errors
    /// [`RowError::Unavailable`] when the append failed, [`RowError::Uncertain`] when the claim table cannot be read.
    pub fn write_accepted(&self, record: &TaskRecord, pid: u32) -> Result<RowWrite, RowError> {
        // An injected append error for the harness: the row is not written and the call fails like a real one.
        #[cfg(feature = "crash-points")]
        if crate::crash_points::fault_point(crate::crash_points::AUDIT_APPEND_ONCE_FAULT).is_err() {
            return Err(RowError::Unavailable(
                "the acceptance row append was refused".to_owned(),
            ));
        }
        self.append_once(
            &record.task_id,
            maos_kernel_core::iac::transparency_log::TaskEventKind::Accepted,
            pid,
            &format!("task.{}:accepted", record.task_id),
            &serde_json::json!({
                "task_id": record.task_id,
                "spirit_id": record.spirit_id,
                "origin": record.origin,
                "actor": record.actor,
                "accepted_ns": record.accepted_ns,
            }),
        )
    }

    /// The terminal row `task.<id>:<state>` of an ended task, once. It names ids and codes, never the answer.
    ///
    /// # Errors
    /// As [`Self::write_accepted`].
    pub fn write_terminal(&self, record: &TaskRecord, pid: u32) -> Result<RowWrite, RowError> {
        self.append_once(
            &record.task_id,
            maos_kernel_core::iac::transparency_log::TaskEventKind::Terminal,
            pid,
            &format!("task.{}:{}", record.task_id, record.state.as_str()),
            &serde_json::json!({
                "task_id": record.task_id,
                "spirit_id": record.spirit_id,
                "state": record.state.as_str(),
                "reason": record.reason,
                "halt": record.halt.as_ref().map(|halt| {
                    serde_json::json!({ "halt_id": halt.halt_id, "state": halt.state })
                }),
                "ended_ns": record.ended_ns,
            }),
        )
    }

    /// The label of the newest `halt.resolve` decision of `halt_id`.
    ///
    /// # Errors
    /// The log cannot be read.
    pub fn halt_decision(&self, halt_id: &str) -> Result<Option<String>, String> {
        self.log
            .halt_resolution_label(halt_id)
            .map_err(|error| error.to_string())
    }

    /// The row `task.<id>:halt_resolved` of an ended task, once: ids and the resolution code.
    ///
    /// # Errors
    /// As [`Self::write_accepted`].
    pub fn write_halt_resolved(
        &self,
        task_id: &str,
        resolution: &str,
        pid: u32,
        claims_retired: bool,
    ) -> Result<RowWrite, RowError> {
        self.append(
            task_id,
            maos_kernel_core::iac::transparency_log::TaskEventKind::HaltResolved,
            pid,
            &format!("task.{task_id}:halt_resolved"),
            &serde_json::json!({ "task_id": task_id, "resolution": resolution }),
            !claims_retired,
        )
    }

    /// Every claim the log holds, as `(task id, claim kind)`.
    ///
    /// # Errors
    /// The claims cannot be read.
    pub fn claims(&self) -> Result<Vec<(String, String)>, String> {
        self.log.task_claims().map_err(|error| error.to_string())
    }

    /// The `store_opened` claim of `store_id` (`task.store:opened`), once.
    ///
    /// # Errors
    /// As [`Self::write_accepted`].
    pub fn write_store_opened(&self, store_id: &str) -> Result<RowWrite, RowError> {
        self.append_once(
            &format!("store:{store_id}"),
            maos_kernel_core::iac::transparency_log::TaskEventKind::StoreOpened,
            0,
            "task.store:opened",
            &serde_json::json!({ "store_id": store_id }),
        )
    }

    /// Record that the task store `store_id` has durably committed `commit_seq`.
    ///
    /// # Errors
    /// [`RowError::Unavailable`].
    pub fn raise_store_generation(&self, store_id: &str, commit_seq: i64) -> Result<(), RowError> {
        self.log
            .raise_store_generation(store_id, commit_seq)
            .map_err(|error| RowError::Unavailable(error.to_string()))
    }

    /// Why a home whose store database is missing at `dir` must not go on as one without a store: a marker or this
    /// log still names it. `None` for a home that never had one.
    ///
    /// # Errors
    /// The marker or the log cannot be read.
    pub fn lost_store(&self, dir: &std::path::Path) -> Result<Option<String>, StoreError> {
        if let Some(named) = maos_task_store::restore::marker_store_id(dir)? {
            return Ok(Some(format!(
                "the marker names store {named} and its database is missing; no empty store is created"
            )));
        }
        let unread = |why: String| {
            StoreError::Unavailable(format!(
                "whether the log knows a task store could not be read: {why}"
            ))
        };
        let known = !self.claims().map_err(unread)?.is_empty()
            || !self.task_stores().map_err(unread)?.is_empty();
        Ok(known.then(|| {
            "the log knows a task store and there is none; no empty store is created".to_owned()
        }))
    }

    /// How `store` and this log are out of step, `None` when they are not. The generation is asked first: it says which
    /// of the two is the older one even when the claims that differ have retired.
    ///
    /// # Errors
    /// The log or the store cannot be read.
    pub fn out_of_step(&self, store: &TaskStore) -> Result<Option<String>, StoreError> {
        let unread = |what: &str, why: String| {
            StoreError::Unavailable(format!("{what} could not be read: {why}"))
        };
        let known = self
            .task_stores()
            .map_err(|why| unread("the log's record of the task store", why))?;
        match known.iter().find(|(id, _)| id == store.store_id()) {
            Some((_, recorded)) => {
                if let Some(why) = store.older_than(*recorded)? {
                    return Ok(Some(why));
                }
            }
            None => {
                if let Some((other, _)) = known.first() {
                    return Ok(Some(format!(
                        "the log names task store {other}, this is task store {}",
                        store.store_id()
                    )));
                }
            }
        }
        let claims = self
            .claims()
            .map_err(|why| unread("the log's claims", why))?;
        store.out_of_step(&claims)
    }

    /// Every task store the log knows, as `(store id, highest commit)`.
    ///
    /// # Errors
    /// The log cannot be read.
    pub fn task_stores(&self) -> Result<Vec<(String, i64)>, String> {
        self.log.task_stores().map_err(|error| error.to_string())
    }

    /// Retirement step 2 for `task_id`: the claims go, their bytes are released and `task.<id>:claims_retired` is
    /// written, in one log transaction. The number of claims deleted.
    ///
    /// # Errors
    /// As [`Self::write_accepted`].
    pub fn retire_claims(&self, task_id: &str, pid: u32) -> Result<usize, RowError> {
        use maos_kernel_core::iac::transparency_log::TaskLogError;
        self.log
            .retire_task_claims(task_id, pid)
            .map(|retired| retired.claims)
            .map_err(|error| match error {
                TaskLogError::ClaimsUnreadable => RowError::Uncertain(error.to_string()),
                TaskLogError::WriteFailed => RowError::Unavailable(error.to_string()),
            })
    }

    /// The rows of `filter`; a failed read is an error, never an empty result.
    fn try_rows(
        &self,
        filter: maos_kernel_core::iac::transparency_log::FrameFilter,
    ) -> Result<Vec<maos_kernel_core::iac::transparency_log::TransparencyLogEntry>, String> {
        self.log
            .query_frames(filter)
            .map_err(|error| error.to_string())
    }

    /// The reply row of `task_id`: its journaled answer and the row's timestamp. `Ok(None)` is no reply row;
    /// a log that cannot be read is an error.
    fn reply_row(&self, task_id: &str) -> Result<Option<(String, u64)>, String> {
        use maos_kernel_core::iac::transparency_log::{FrameFilter, FrameKind};
        let Ok(id) = ulid::Ulid::from_string(task_id) else {
            return Ok(None);
        };
        let Some(row) = self
            .try_rows(FrameFilter {
                correlation_id: Some(maos_iac::adapter::mailbox::reply_correlation(
                    maos_iac::adapter::mailbox::ReplyLabel::Task,
                    id.to_bytes(),
                )),
                kind: Some(FrameKind::TaskComplete),
                descending: true,
                limit: Some(1),
                ..Default::default()
            })?
            .pop()
        else {
            return Ok(None);
        };
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&row.payload_redacted) else {
            return Ok(None);
        };
        Ok(value["TaskComplete"]["result"]
            .as_str()
            .or_else(|| value["result"].as_str())
            .map(|result| (result.to_owned(), row.timestamp_ns)))
    }

    /// [`Self::orphan_row`] that keeps a failed read distinct from "no row".
    fn try_orphan_row(&self, task_id: &str) -> Result<bool, String> {
        use maos_kernel_core::iac::transparency_log::{FrameFilter, FrameKind};
        let turn = format!("turn:{task_id}");
        Ok(self
            .try_rows(FrameFilter {
                intent: Some("task.orphaned".into()),
                kind: Some(FrameKind::TaskComplete),
                ..Default::default()
            })?
            .iter()
            .any(|row| {
                serde_json::from_slice::<serde_json::Value>(&row.payload_redacted)
                    .is_ok_and(|payload| payload["task_id"] == turn)
            }))
    }

    /// Whether the kernel journaled `task.orphaned` for `turn:<task_id>` (the crash detector's
    /// drain of the SCB ledger). A log that cannot be read reads as no row here; the boot import
    /// never uses this form.
    pub fn orphan_row(&self, task_id: &str) -> bool {
        self.try_orphan_row(task_id).unwrap_or(false)
    }

    /// The legacy scan (Story 43.3): every task an older binary accepted after log row
    /// `after_rowid`, and the door keys that named them. An acceptance row this Host wrote is known
    /// by its frame id, which is derived from the task id; an older binary's is random. The Host's
    /// own tasks are skipped: the store is their authority, and one it no longer holds has expired.
    /// Rows are read in insertion order, a page at a time; nothing is written. The door keys
    /// survive in the log only as the SHA-256 of the key ([`ask_replay_key`]), on the `task.key.*` rows and the first
    /// `operator.ask.*` completion row of an accept.
    ///
    /// # Errors
    /// The log cannot be read: whether a task was accepted is then unknown and the import must not
    /// run (absence is never inferred from a failed read).
    pub fn legacy_scan(&self, after_rowid: i64) -> Result<LegacyScan, String> {
        use maos_iac::adapter::transparency_log::{task_event_frame_id, TaskEventKind};
        use maos_kernel_core::iac::transparency_log::{FrameFilter, FrameKind};
        const PAGE: usize = 500;
        let mut scan = LegacyScan {
            accepted: Vec::new(),
            keys: HashMap::new(),
            operations: HashMap::new(),
            high_water: after_rowid,
        };
        loop {
            let rows = self.try_rows(FrameFilter {
                kind: Some(FrameKind::TelemetryEvent),
                order_by_insertion: true,
                cursor_insertion_id: Some(scan.high_water),
                limit: Some(PAGE),
                ..Default::default()
            })?;
            let last = rows.len();
            for row in rows {
                scan.high_water = scan.high_water.max(row.insertion_id);
                if row.origin != maos_domain::invariants::i3::FrameOrigin::Kernel {
                    continue;
                }
                if let Some(id) = row
                    .intent
                    .strip_prefix("task.")
                    .and_then(|rest| rest.strip_suffix(":accepted"))
                    .filter(|id| !id.is_empty() && !id.contains(':') && !id.starts_with("key."))
                {
                    if row.frame_id != task_event_frame_id(id, TaskEventKind::Accepted) {
                        scan.accepted.push(id.to_owned());
                    }
                    continue;
                }
                let is_key_row =
                    row.intent.starts_with("task.key.") || row.intent.starts_with("operator.ask.");
                let digest = row
                    .correlation_id
                    .as_deref()
                    .and_then(|key| key.strip_prefix("operator.ask.replay:"))
                    .and_then(|hex| hex::decode(hex).ok())
                    .filter(|bytes| bytes.len() == 32);
                if let (true, Some(digest)) = (is_key_row, digest) {
                    let body: Option<serde_json::Value> =
                        serde_json::from_slice(&row.payload_redacted).ok();
                    if let Some(task_id) = body.as_ref().and_then(|body| body["task_id"].as_str()) {
                        let held = scan.keys.entry(task_id.to_owned()).or_default();
                        if !held.contains(&digest) {
                            held.push(digest);
                        }
                        if let Some(operation) =
                            body.as_ref().and_then(|body| body["operation_id"].as_str())
                        {
                            scan.operations
                                .entry(task_id.to_owned())
                                .or_insert_with(|| operation.to_owned());
                        }
                    }
                }
            }
            if last < PAGE {
                return Ok(scan);
            }
        }
    }

    /// A task rebuilt from its rows: the terminal row, else the reply row, else the kernel's
    /// orphan row, else `running` (accepted, never finished, never re-run). Kept for the boot
    /// import of tasks an older binary accepted; nothing reads a task back through it any more.
    ///
    /// # Errors
    /// The log cannot be read: whether the task finished is then unknown, and the caller must not
    /// import it as interrupted. `Ok(None)` is a task whose accept row is absent or unreadable text.
    pub fn read_back(&self, task_id: &str) -> Result<Option<TaskRecord>, String> {
        use maos_kernel_core::iac::transparency_log::FrameFilter;
        let rows = self.try_rows(FrameFilter {
            correlation_id: Some(Self::correlation(task_id)),
            order_by_insertion: true,
            ..Default::default()
        })?;
        let accepted_intent = format!("task.{task_id}:accepted");
        let Some(accepted) = rows.iter().find(|row| row.intent == accepted_intent) else {
            return Ok(None);
        };
        let Ok(accepted) = serde_json::from_slice::<serde_json::Value>(&accepted.payload_redacted)
        else {
            return Ok(None);
        };
        let Some(spirit_id) = accepted["spirit_id"].as_str() else {
            return Ok(None);
        };
        let mut record = TaskRecord {
            task_id: task_id.to_owned(),
            spirit_id: spirit_id.to_owned(),
            origin: accepted["origin"]
                .as_str()
                .unwrap_or(ORIGIN_DOOR)
                .to_owned(),
            actor: accepted["actor"]
                .as_str()
                .unwrap_or(ACTOR_LEGACY)
                .to_owned(),
            state: TaskState::Running,
            result: None,
            halt: None,
            reason: None,
            accepted_ns: accepted["accepted_ns"].as_u64().unwrap_or_default(),
            ended_ns: None,
            operation_id: None,
            replay_until_ns: None,
        };
        let terminal_prefix = format!("task.{task_id}:");
        let terminal = rows
            .iter()
            .find(|row| row.intent.starts_with(&terminal_prefix) && row.intent != accepted_intent);
        if let Some(row) = terminal {
            let Ok(value) = serde_json::from_slice::<serde_json::Value>(&row.payload_redacted)
            else {
                return Ok(None);
            };
            record.state = value["state"]
                .as_str()
                .and_then(TaskState::parse)
                .filter(|state| state.is_finished())
                .unwrap_or(TaskState::Running);
            record.reason = value["reason"].as_str().map(str::to_owned);
            record.halt = value["halt"].as_object().map(|halt| TaskHalt {
                halt_id: halt["halt_id"].as_str().unwrap_or_default().to_owned(),
                state: halt["state"].as_str().unwrap_or_default().to_owned(),
            });
            record.ended_ns = value["ended_ns"].as_u64();
        } else if let Some((result, ended_ns)) = self.reply_row(task_id)? {
            record.state = TaskState::Completed;
            record.result = Some(result);
            record.ended_ns = Some(ended_ns);
        } else if self.try_orphan_row(task_id)? {
            record.state = TaskState::Orphaned;
            record.reason = Some("session_ended".into());
        }
        Ok(Some(record))
    }
}

/// The registry's host over the daemon's real kernel objects.
pub struct KernelTaskHost {
    scheduler: Arc<maos_kernel_core::scheduler::SpiritSchedulerAdapter>,
    capability: Arc<maos_kernel_core::api::CapabilityRegistryAdapter>,
    halt_registry: Arc<maos_kernel_core::halt::HaltRegistry>,
    log: TaskLog,
    approvals: std::sync::OnceLock<Arc<crate::approval_hold::ApprovalHold>>,
}

impl KernelTaskHost {
    pub fn new(
        scheduler: Arc<maos_kernel_core::scheduler::SpiritSchedulerAdapter>,
        capability: Arc<maos_kernel_core::api::CapabilityRegistryAdapter>,
        halt_registry: Arc<maos_kernel_core::halt::HaltRegistry>,
        log: Arc<maos_kernel_core::iac::TransparencyLogAdapter>,
    ) -> Arc<Self> {
        Arc::new(Self {
            scheduler,
            capability,
            halt_registry,
            log: TaskLog::new(log),
            approvals: std::sync::OnceLock::new(),
        })
    }

    /// The native approvals, so a Spirit that waits for one reads as held.
    pub fn set_approvals(&self, approvals: Arc<crate::approval_hold::ApprovalHold>) {
        let _ = self.approvals.set(approvals);
    }

    fn pid(&self, spirit_id: &str) -> u32 {
        self.scheduler.resolve_pid(spirit_id).unwrap_or(0)
    }

    /// The log side the boot import reads (the legacy scan and the legacy read-back).
    pub fn task_log(&self) -> &TaskLog {
        &self.log
    }
}

impl TaskHost for KernelTaskHost {
    fn spirit_state(&self, spirit_id: &str) -> SpiritRunState {
        use maos_kernel_core::scheduler::control_block::ScbLifecycleState as Scb;
        let Some(pid) = self.scheduler.resolve_pid(spirit_id) else {
            return SpiritRunState::Unloaded;
        };
        let state = {
            let scbs = self.scheduler.scbs();
            let guard = scbs.read().unwrap_or_else(|error| error.into_inner());
            guard.get(&pid).map(|scb| scb.current_state())
        };
        match state {
            None | Some(Scb::Unloaded) => SpiritRunState::Unloaded,
            _ if self.capability.is_quarantined(pid) => SpiritRunState::Quarantined,
            Some(Scb::Running) => SpiritRunState::Running,
            Some(Scb::Paused) => SpiritRunState::NotRunning("Paused"),
            Some(Scb::Loaded) => SpiritRunState::NotRunning("Loaded"),
        }
    }

    fn now_ns(&self) -> u64 {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64
    }

    fn write_accepted(&self, record: &TaskRecord) -> Result<RowWrite, RowError> {
        self.log.write_accepted(record, self.pid(&record.spirit_id))
    }

    fn write_terminal(&self, record: &TaskRecord) -> Result<RowWrite, RowError> {
        self.log.write_terminal(record, self.pid(&record.spirit_id))
    }

    fn write_store_opened(&self, store_id: &str) -> Result<RowWrite, RowError> {
        self.log.write_store_opened(store_id)
    }
    fn raise_store_generation(&self, store_id: &str, commit_seq: i64) -> Result<(), RowError> {
        self.log.raise_store_generation(store_id, commit_seq)
    }

    fn retire_claims(&self, task_id: &str, spirit_id: &str) -> Result<usize, RowError> {
        self.log.retire_claims(task_id, self.pid(spirit_id))
    }

    fn write_halt_resolved(
        &self,
        task_id: &str,
        spirit_id: &str,
        resolution: &str,
        claims_retired: bool,
    ) -> Result<RowWrite, RowError> {
        self.log
            .write_halt_resolved(task_id, resolution, self.pid(spirit_id), claims_retired)
    }

    fn orphan_row(&self, task_id: &str) -> bool {
        self.log.orphan_row(task_id)
    }

    fn halt_since(&self, spirit_id: &str, since_ns: u64) -> Option<TaskHalt> {
        let pid = self.scheduler.resolve_pid(spirit_id)?;
        halt_for_task(&self.halt_registry, pid, since_ns)
    }

    fn halt_decision(&self, halt_id: &str) -> Option<&'static str> {
        self.halt_history(halt_id).ok().flatten()
    }

    fn halt_history(
        &self,
        halt_id: &str,
    ) -> Result<Option<&'static str>, outside::HistoryUnreadable> {
        match self.log.halt_decision(halt_id) {
            Ok(label) => Ok(label.and_then(|label| match label.as_str() {
                "provided_context" => Some("resumed"),
                "accepted_halt" => Some("terminated"),
                "authorized_override" => Some("overridden"),
                _ => None,
            })),
            Err(error) => {
                eprintln!("maos: the decision of a halt could not be read ({error})");
                Err(outside::HistoryUnreadable)
            }
        }
    }

    fn halt_pending_since(&self, halt_id: &str) -> Option<u64> {
        let halt_id = maos_domain::halt::HaltId::new(halt_id).ok()?;
        (self.halt_registry.lookup_state(&halt_id)
            == Some(maos_domain::halt::HaltState::PendingResolution))
        .then(|| {
            self.halt_registry
                .lookup_pending_metadata(&halt_id)
                .map_or(0, |metadata| metadata.fired_ns)
        })
    }

    fn spirit_hold(&self, spirit_id: &str) -> Option<outside::SpiritHold> {
        let pid = self.scheduler.resolve_pid(spirit_id)?;
        let halted = self
            .halt_registry
            .halt_metadata_for_spirit(pid, 0)
            .into_iter()
            .filter(|(id, _)| {
                self.halt_registry.lookup_state(id)
                    == Some(maos_domain::halt::HaltState::PendingResolution)
            })
            .map(|(_, metadata)| metadata.fired_ns)
            .min();
        if let Some(since_ns) = halted {
            return Some(outside::SpiritHold {
                block: maos_reach::Block::Halt,
                since_ns: Some(since_ns),
            });
        }
        let target = format!("spirit:{spirit_id}");
        let waiting = match self.approvals.get()?.pending() {
            Ok(pending) => pending.iter().any(|approval| approval.target == target),
            Err(error) => {
                eprintln!("maos: the pending approvals could not be read ({error})");
                false
            }
        };
        waiting.then_some(outside::SpiritHold {
            block: maos_reach::Block::Approval,
            since_ns: None,
        })
    }
}
