//! Story 38.3 — the Host's decision on every request a foreign run wants to send, and the rows that say what
//! happened to it. A row carries Host-issued identifiers, closed words, numbers and the declared authority; never a
//! path, a query, a header or a body.
//!
//! Order: the run is live, the authority is declared, policy allows it, no halt is active, no approval is required,
//! the decision is in the log. Only then does a permit exist.
//!
//! Story 38.4: a halt, or a required approval, holds the request. The agent's connection stays open and nothing is
//! opened upstream while [`HostGate::decide`] waits; on a resolution the request is decided again from the top. A
//! hold ends in a refusal on denial, expiry, a lost approval store, an ended turn or a stopped run.
// maos-control: foreign_operation_gate
// maos-control: foreign_hold
use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use maos_domain::approval_hold::{ApprovalGate, ApprovalRequest};
use maos_domain::halt::HaltState;
use maos_domain::host_grant::EgressDestination;
use maos_domain::invariants::i1::{IntentClass, Scope};
use maos_egress::foreign::operation_id_text;
use maos_egress::{Arrival, GateRefusal, Operation, OperationGate, Permit, StreamEnd};
use maos_kernel_core::capability::cap_policy::decision::{Capability, Intent, PolicyDecision};
use maos_kernel_core::capability::cap_policy::PolicyTable;
use maos_kernel_core::halt::HaltRegistry;
use maos_kernel_core::iac::transparency_log::{FrameKind, TransparencyLogAdapter};

pub const CODE_HALT_ACTIVE: &str = "foreign_halt_active";
pub const CODE_APPROVAL_REQUIRED: &str = "foreign_approval_required";
pub const CODE_RUN_NOT_LIVE: &str = "foreign_run_not_live";
pub const CODE_POLICY_DENIED: &str = "foreign_policy_denied";
pub const CODE_LOG_UNAVAILABLE: &str = "foreign_log_unavailable";
pub const CODE_APPROVAL_DENIED: &str = "foreign_approval_denied";
pub const CODE_APPROVAL_EXPIRED: &str = "foreign_approval_expired";
pub const CODE_HALT_HOLD_EXPIRED: &str = "foreign_halt_hold_expired";
pub const CODE_HOLD_INVALIDATED: &str = "foreign_hold_invalidated";
pub const CODE_OUTSIDE_TASK: &str = "foreign_outside_task";
pub const CODE_REFUSALS_EXHAUSTED: &str = "foreign_refusals_exhausted";

/// The most requests of one turn that got no answer: refused before or after their decision, not sent, or cut off. Each
/// leaves rows. One more ends the run: an agent cannot fill the Host's log with requests that cost it nothing.
pub const MAX_REFUSALS: u32 = 256;

/// The most requests of one run held at once; the next one is refused with the reason it would have been held for.
pub const MAX_HELD: usize = 8;
/// How often a held request looks again.
const POLL: Duration = Duration::from_millis(50);

/// The attempt a run is working on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskRef {
    pub task_id: ulid::Ulid,
    pub attempt_id: ulid::Ulid,
}

impl TaskRef {
    /// Name the attempt on an operation row.
    pub fn name(self, fields: &mut serde_json::Value) {
        fields["task_id"] = self.task_id.to_string().into();
        fields["attempt_id"] = self.attempt_id.to_string().into();
    }
}

/// Whose work the run is doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Owner {
    /// The run is not driven by directed tasks: nothing names one.
    #[default]
    Untracked,
    /// Between two tasks: what the agent starts now belongs to neither.
    Nobody,
    Task(TaskRef),
}

impl Owner {
    #[must_use]
    pub fn task(self) -> Option<TaskRef> {
        match self {
            Self::Task(task) => Some(task),
            Self::Untracked | Self::Nobody => None,
        }
    }
}

/// Written by the task runner only.
pub type TaskCell = Arc<parking_lot::Mutex<Owner>>;

/// Give the run to `owner`. The turn moves with it, under the cell's own lock, so a request that arrived before can
/// never be taken for one of the new owner.
pub fn hand_to(cell: &TaskCell, turn: &AtomicU64, owner: Owner) {
    let mut held = cell.lock();
    // Nobody's stays nobody's: no hold is open, and what was counted in the turn goes on being counted.
    if *held == Owner::Nobody && owner == Owner::Nobody {
        return;
    }
    turn.fetch_add(1, Ordering::AcqRel);
    *held = owner;
}

/// What the gate of one run reads. Every handle is the Host's own.
pub struct RunAuthority {
    /// Host-issued, and not a bare 32-hex string, which the log would redact.
    pub run_id: String,
    pub spirit_pid: u32,
    pub log: Arc<TransparencyLogAdapter>,
    pub policy: Arc<PolicyTable>,
    pub halts: Arc<HaltRegistry>,
    /// Cleared once, by whatever stops the run.
    pub live: Arc<AtomicBool>,
    /// Counts turns: moved on when a turn ends or is cancelled, which invalidates the holds of that turn.
    pub turn: Arc<AtomicU64>,
    /// The Host's approval store; `None` refuses what would need it.
    pub approvals: Option<Arc<crate::approval_hold::ApprovalHold>>,
    /// The longest a request is held (`foreign_approval_hold_ms`).
    pub hold: Duration,
    /// The destinations the run may reach, in declaration order.
    pub scope: Vec<EgressDestination>,
    /// Declared loopback witnesses told the operation id; empty unless `foreign_operation_id_header` is on.
    pub witnesses: Vec<EgressDestination>,
    /// The task whose session is running, which every operation row of it names.
    pub task: TaskCell,
    /// Numbers every operation of the run, on the network and on files: one sequence, so no two rows share a number.
    pub sequence: Arc<AtomicU64>,
}

/// A decided operation that has not ended.
#[derive(Clone, Copy)]
struct Decided {
    operation_id: [u8; 16],
    scope_entry: usize,
    /// The turn the request arrived in.
    turn: u64,
    /// Its departure row is written: its effect may have happened.
    dispatched: bool,
    /// The attempt it was decided in: its later rows name that one, whatever runs by then.
    task: Option<TaskRef>,
}

impl Decided {
    /// What every later row of this operation says.
    fn fields(&self) -> serde_json::Value {
        let mut fields = serde_json::json!({
            "operation_id": operation_id_text(&self.operation_id),
            "scope_entry": self.scope_entry,
        });
        if let Some(task) = self.task {
            task.name(&mut fields);
        }
        fields
    }
}

pub struct HostGate {
    run: RunAuthority,
    /// The turn whose operations without an answer are being counted, and how many it has had.
    unanswered: Mutex<(u64, u32)>,
    /// Why the gate ended the run.
    cause: OnceLock<&'static str>,
    open: Mutex<BTreeMap<u64, Decided>>,
    /// Last rows of operations that the log refused: each is written before the run is called stopped.
    unsaid: Mutex<Vec<(u64, &'static str, serde_json::Value)>>,
    held: AtomicUsize,
}

/// One request's wait: the turn it belongs to and when it gives up. It counts against the run's bound while alive.
struct Hold<'a> {
    held: &'a AtomicUsize,
    /// `halt` or `approval`: what it was first held for.
    waiting_for: &'static str,
    deadline: Instant,
    operation_id: [u8; 16],
}

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        self.held.fetch_sub(1, Ordering::AcqRel);
    }
}

/// What [`HostGate::charge`] says of one more operation without an answer.
#[derive(PartialEq, Eq)]
enum Allowance {
    Within,
    /// The one that ends the run.
    Last,
    Spent,
}

/// What the run, the scope and the policy say of one destination, before halt and approval.
enum Standing {
    Allowed,
    NeedsApproval(String),
}

impl HostGate {
    /// At a stop: an operation that left and has not ended is `ambiguous` — it may have had its effect, it is never
    /// sent again and nothing says it was taken back. One that has not left is closed by whoever waits with it.
    /// `false`: the log refused a last row, which a later call writes.
    #[must_use]
    pub fn abandon(&self) -> bool {
        self.open().retain(|seq, decided| {
            if decided.dispatched {
                let _ = self.say(*seq, "ambiguous", decided.fields());
            }
            !decided.dispatched
        });
        let mut unsaid = self.unsaid();
        unsaid.retain(|(seq, state, fields)| self.row(*seq, state, fields.clone()).is_err());
        unsaid.is_empty()
    }

    /// Write the last row of an operation now or, when the log refuses it, at a later [`Self::abandon`].
    pub(super) fn say(
        &self,
        seq: u64,
        state: &'static str,
        fields: serde_json::Value,
    ) -> io::Result<()> {
        let written = self.row(seq, state, fields.clone());
        if written.is_err() {
            self.unsaid().push((seq, state, fields));
        }
        written
    }

    fn unsaid(&self) -> std::sync::MutexGuard<'_, Vec<(u64, &'static str, serde_json::Value)>> {
        self.unsaid.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[must_use]
    pub fn new(run: RunAuthority) -> Self {
        Self {
            run,
            unanswered: Mutex::default(),
            cause: OnceLock::new(),
            open: Mutex::default(),
            unsaid: Mutex::default(),
            held: AtomicUsize::new(0),
        }
    }

    fn seq(&self) -> u64 {
        self.run.sequence.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn open(&self) -> std::sync::MutexGuard<'_, BTreeMap<u64, Decided>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn live(&self) -> Result<(), &'static str> {
        if !self.run.live.load(Ordering::Acquire) {
            Err(CODE_RUN_NOT_LIVE)
        } else if self.halted() {
            Err(CODE_HALT_ACTIVE)
        } else {
            Ok(())
        }
    }

    fn same_turn(&self, turn: u64) -> Result<(), &'static str> {
        if self.run.turn.load(Ordering::Acquire) == turn {
            Ok(())
        } else {
            Err(CODE_HOLD_INVALIDATED)
        }
    }

    /// Count an operation of `turn` that got no answer: refused, before or after its decision, not sent, or cut off.
    /// Each leaves rows in the log all runs share, and costs the agent nothing. The one past the bound ends the run.
    fn charge(&self, turn: u64) -> Allowance {
        let mut counted = self
            .unanswered
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match turn.cmp(&counted.0) {
            // Late from a turn that is over: it takes nothing from the one that runs, and no more of them can come
            // than connections were open.
            std::cmp::Ordering::Less => return Allowance::Within,
            std::cmp::Ordering::Greater => *counted = (turn, 0),
            std::cmp::Ordering::Equal => {}
        }
        counted.1 = counted.1.saturating_add(1);
        match counted.1.cmp(&(MAX_REFUSALS + 1)) {
            std::cmp::Ordering::Less => Allowance::Within,
            std::cmp::Ordering::Equal => {
                self.end(CODE_REFUSALS_EXHAUSTED);
                Allowance::Last
            }
            std::cmp::Ordering::Greater => Allowance::Spent,
        }
    }

    /// The run is over for `cause`: nothing more is sent, its own thread ends it, and its `stopped` row says why.
    pub(super) fn end(&self, cause: &'static str) {
        let _ = self.cause.set(cause);
        self.run.live.store(false, Ordering::Release);
    }

    pub(super) fn cause(&self) -> Option<&'static str> {
        self.cause.get().copied()
    }

    /// The row that says the bound was passed, for an operation whose own rows are written.
    fn say_exhausted(&self, task: Option<TaskRef>) -> io::Result<()> {
        let mut fields = serde_json::json!({ "code": CODE_REFUSALS_EXHAUSTED });
        if let Some(task) = task {
            task.name(&mut fields);
        }
        self.say(self.seq(), "refused", fields)
    }

    fn halted(&self) -> bool {
        self.run
            .halts
            .drain_for_spirit_dry_run(self.run.spirit_pid)
            .iter()
            .any(|(_, state)| *state == HaltState::PendingResolution)
    }

    pub(super) fn row(
        &self,
        seq: u64,
        state: &str,
        mut fields: serde_json::Value,
    ) -> io::Result<()> {
        fields["run_id"] = self.run.run_id.as_str().into();
        fields["seq"] = seq.into();
        // The writer that reports a failed append: the plain one halts the Host.
        self.run
            .log
            .try_insert_kernel_event_returning_id(
                self.run.spirit_pid,
                FrameKind::TelemetryEvent,
                None,
                &format!("foreign.{}.op.{seq}:{state}", self.run.run_id),
                fields.to_string().as_bytes(),
            )
            .map(|_| ())
            .map_err(|_| io::Error::other("the operation row was not written"))
    }

    /// Run liveness, declared scope and policy, in that order; the scope entry matched.
    fn standing(&self, destination: &EgressDestination) -> Result<(usize, Standing), &'static str> {
        if !self.run.live.load(Ordering::Acquire) {
            return Err(CODE_RUN_NOT_LIVE);
        }
        let entry = self
            .run
            .scope
            .iter()
            .position(|declared| declared == destination)
            .ok_or(maos_egress::foreign::CODE_SCOPE_DENIED)?;
        let domain = destination.host.clone();
        let decision = self.run.policy.evaluate(
            self.run.spirit_pid,
            &Capability {
                scope: Scope::NetHttps {
                    domain: domain.clone(),
                },
            },
            &Intent::NetHttps { domain },
        );
        match decision {
            PolicyDecision::Allow => Ok((entry, Standing::Allowed)),
            PolicyDecision::Deny => Err(CODE_POLICY_DENIED),
            PolicyDecision::RequireApproval { class } => {
                Ok((entry, Standing::NeedsApproval(format!("{class:?}"))))
            }
        }
    }

    /// Open a hold, or refuse with `full` when the run already holds as many as it may.
    fn hold(&self, waiting_for: &'static str) -> Result<Hold<'_>, &'static str> {
        let full = if waiting_for == "halt" {
            CODE_HALT_ACTIVE
        } else {
            CODE_APPROVAL_REQUIRED
        };
        if self.held.fetch_add(1, Ordering::AcqRel) >= MAX_HELD {
            self.held.fetch_sub(1, Ordering::AcqRel);
            return Err(full);
        }
        let mut operation_id = [0; 16];
        let filled = getrandom::fill(&mut operation_id);
        let hold = Hold {
            held: &self.held,
            waiting_for,
            deadline: Instant::now() + self.run.hold,
            operation_id,
        };
        filled.map_err(|_| CODE_LOG_UNAVAILABLE)?;
        Ok(hold)
    }

    /// A `decided` row of a held request: `held`, then how the wait ended.
    fn hold_row(
        &self,
        seq: u64,
        task: Option<TaskRef>,
        scope_entry: usize,
        operation_id: &[u8; 16],
        waiting_for: &str,
        outcome: &str,
    ) -> Result<(), &'static str> {
        let mut fields = serde_json::json!({
            "operation_id": operation_id_text(operation_id),
            "kind": "net_http",
            "scope_entry": scope_entry,
            "waiting_for": waiting_for,
            "decision": outcome,
        });
        if let Some(task) = task {
            task.name(&mut fields);
        }
        self.row(seq, "decided", fields)
            .map_err(|_| CODE_LOG_UNAVAILABLE)
    }

    /// Wait until the request may be decided `allow`, and record how a hold ended, whichever way it ended. `turn`
    /// is the turn the request arrived in.
    fn wait_until_allowed(
        &self,
        seq: u64,
        turn: u64,
        task: Option<TaskRef>,
        operation: &Operation<'_>,
    ) -> Result<usize, &'static str> {
        let mut hold = None;
        let ended = self.wait(seq, turn, task, operation, &mut hold);
        let Some(hold) = hold else {
            return ended;
        };
        let (outcome, entry) = match ended {
            Ok(entry) => ("resolved", entry),
            Err(code) => {
                let entry = self.open().get(&seq).map_or(0, |open| open.scope_entry);
                let outcome = match code {
                    CODE_APPROVAL_DENIED => "denied",
                    CODE_APPROVAL_EXPIRED | CODE_HALT_HOLD_EXPIRED => "expired",
                    CODE_HOLD_INVALIDATED => "invalidated",
                    CODE_RUN_NOT_LIVE => "stopped",
                    // The decision made again says no: it is a decision of its own, under its own id.
                    _ => {
                        let mut operation_id = [0; 16];
                        getrandom::fill(&mut operation_id).map_err(|_| CODE_LOG_UNAVAILABLE)?;
                        if let Some(open) = self.open().get_mut(&seq) {
                            open.operation_id = operation_id;
                        }
                        self.hold_row(seq, task, entry, &operation_id, hold.waiting_for, "deny")?;
                        return Err(code);
                    }
                };
                (outcome, entry)
            }
        };
        self.hold_row(
            seq,
            task,
            entry,
            &hold.operation_id,
            hold.waiting_for,
            outcome,
        )?;
        ended
    }

    /// The loop of [`Self::wait_until_allowed`]; the hold it opens, if any, is left in `hold`.
    fn wait<'a>(
        &'a self,
        seq: u64,
        turn: u64,
        task: Option<TaskRef>,
        operation: &Operation<'_>,
        hold: &mut Option<Hold<'a>>,
    ) -> Result<usize, &'static str> {
        // The class of an approval this request has already spent.
        let mut spent: Option<String> = None;
        loop {
            // A stopping proxy waits for its connections: a held one must not keep it waiting.
            if operation.stopping.load(Ordering::Acquire) {
                return Err(CODE_RUN_NOT_LIVE);
            }
            if self.run.turn.load(Ordering::Acquire) != turn {
                return Err(CODE_HOLD_INVALIDATED);
            }
            // Past the deadline nothing releases the request, however it would resolve now.
            if let Some(held) = hold.as_ref() {
                if Instant::now() >= held.deadline {
                    return Err(if held.waiting_for == "halt" {
                        CODE_HALT_HOLD_EXPIRED
                    } else {
                        CODE_APPROVAL_EXPIRED
                    });
                }
            }
            let (entry, standing) = self.standing(operation.destination)?;
            let needs = if self.halted() {
                Some(("halt", None))
            } else {
                match standing {
                    Standing::Allowed => None,
                    Standing::NeedsApproval(class) if spent.as_ref() == Some(&class) => None,
                    Standing::NeedsApproval(class) => Some(("approval", Some(class))),
                }
            };
            let Some((reason, class)) = needs else {
                return Ok(entry);
            };
            if hold.is_none() {
                let opened = self.hold(reason)?;
                self.hold_row(seq, task, entry, &opened.operation_id, reason, "held")?;
                self.open().insert(
                    seq,
                    Decided {
                        operation_id: opened.operation_id,
                        scope_entry: entry,
                        turn,
                        dispatched: false,
                        task,
                    },
                );
                *hold = Some(opened);
            }
            if let Some(class) = class {
                if self.approve(seq, turn, operation, &class)? {
                    // Spent once; the request is now decided again from the top.
                    spent = Some(class);
                    continue;
                }
            }
            std::thread::sleep(POLL);
        }
    }

    /// Spend an approval of exactly this request if a human gave one; `false` while it is still pending.
    ///
    /// # Errors
    /// Denied, or the store cannot answer.
    fn approve(
        &self,
        seq: u64,
        turn: u64,
        operation: &Operation<'_>,
        class: &str,
    ) -> Result<bool, &'static str> {
        let approvals = self.run.approvals.as_ref().ok_or(CODE_APPROVAL_REQUIRED)?;
        let scope = Scope::NetHttps {
            domain: operation.destination.host.clone(),
        };
        // The store binds the class label, so the request travels in it: this run, this turn, this request's sequence
        // and its content. A prompt left behind by a hold that ended releases nothing else.
        let label = format!(
            "{class}:foreign:{}:{turn}:{seq}:{}",
            self.run.run_id,
            operation.content_digest()
        );
        let request = ApprovalRequest {
            spirit_pid: self.run.spirit_pid,
            scope: &scope,
            ttl_secs: u32::try_from(self.run.hold.as_secs().max(1)).unwrap_or(u32::MAX),
            posture_hash: [0; 32],
            intent_class: IntentClass::Standard,
            approval_class: &label,
        };
        if approvals.approved(&request) {
            return Ok(approvals.consume(&request));
        }
        // Not granted: either still waiting for a human, or no longer pending because one said no.
        let pending = approvals.pending().map_err(|_| CODE_LOG_UNAVAILABLE)?;
        if pending
            .iter()
            .any(|waiting| waiting.approval_class == label)
        {
            Ok(false)
        } else if approvals.approved(&request) {
            Ok(approvals.consume(&request))
        } else {
            Err(CODE_APPROVAL_DENIED)
        }
    }
}

/// The attempt a request arrived in, as a row names it.
fn attempt_of(arrival: Arrival) -> Option<TaskRef> {
    arrival.attempt.map(|(task, attempt)| TaskRef {
        task_id: ulid::Ulid::from_bytes(task),
        attempt_id: ulid::Ulid::from_bytes(attempt),
    })
}

/// The method as a closed word: a row holds no text the agent chose.
fn method_word(method: &str) -> &'static str {
    ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"]
        .into_iter()
        .find(|known| *known == method)
        .unwrap_or("OTHER")
}

impl OperationGate for HostGate {
    fn run_id(&self) -> &str {
        &self.run.run_id
    }

    fn arrival(&self) -> Arrival {
        // The turn is read under the lock its owner changes with.
        let owner = self.run.task.lock();
        Arrival {
            turn: self.run.turn.load(Ordering::Acquire),
            attempt: owner
                .task()
                .map(|task| (task.task_id.to_bytes(), task.attempt_id.to_bytes())),
            unowned: *owner == Owner::Nobody,
        }
    }

    fn decide(&self, operation: &Operation<'_>, arrival: Arrival) -> Result<Permit, GateRefusal> {
        let seq = self.seq();
        let refusal = |code| GateRefusal {
            code,
            seq: Some(seq),
        };
        if arrival.unowned {
            return Err(refusal(CODE_OUTSIDE_TASK));
        }
        // The turn and the attempt the request arrived in: neither its body nor a wait can move it to another.
        let (turn, task) = (arrival.turn, attempt_of(arrival));
        let scope_entry = self
            .wait_until_allowed(seq, turn, task, operation)
            .map_err(refusal)?;
        let mut operation_id = [0; 16];
        getrandom::fill(&mut operation_id).map_err(|_| refusal(CODE_LOG_UNAVAILABLE))?;
        let mut allowed = serde_json::json!({
            "operation_id": operation_id_text(&operation_id),
            "kind": "net_http",
            "method": method_word(operation.method),
            "authority": operation.destination.to_string(),
            "scope_entry": scope_entry,
            "path_len": operation.path_len,
            "body_len": operation.body.len(),
            "decision": "allow",
        });
        if let Some(task) = task {
            task.name(&mut allowed);
        }
        self.row(seq, "decided", allowed)
            .map_err(|_| refusal(CODE_LOG_UNAVAILABLE))?;
        self.open().insert(
            seq,
            Decided {
                operation_id,
                scope_entry,
                turn,
                dispatched: false,
                task,
            },
        );
        Ok(Permit::issue(
            &self.run.run_id,
            seq,
            operation_id,
            operation,
        ))
    }

    fn dispatch(&self, permit: &Permit) -> Result<(), &'static str> {
        // One lock over the re-read and the row: two departures cannot interleave with it.
        let mut open = self.open();
        let decided = open.get_mut(&permit.seq()).ok_or(CODE_RUN_NOT_LIVE)?;
        let turn = decided.turn;
        self.same_turn(turn)?;
        self.live()?;
        self.row(permit.seq(), "dispatched", decided.fields())
            .map_err(|_| CODE_LOG_UNAVAILABLE)?;
        // A turn, a halt or a stop that moved while the row was being written still holds the request back: it has not
        // left, and its refusal is its last row.
        let moved = self.same_turn(turn).and_then(|()| self.live());
        decided.dispatched = moved.is_ok();
        moved
    }

    fn still(&self, permit: &Permit) -> Result<(), &'static str> {
        let turn = self
            .open()
            .get(&permit.seq())
            .map(|decided| decided.turn)
            .ok_or(CODE_RUN_NOT_LIVE)?;
        self.same_turn(turn)?;
        self.live()
    }

    fn ended(
        &self,
        permit: &Permit,
        end: StreamEnd,
        reason: Option<&'static str>,
    ) -> io::Result<()> {
        // Only a complete reply settles; after a dispatch anything else may or may not have had its effect.
        let state = match end {
            StreamEnd::Complete => "settled",
            // Stopped or not connected between the departure row and the first byte: nothing was sent.
            StreamEnd::NotSent => "refused",
            StreamEnd::Encoded
            | StreamEnd::Interrupted
            | StreamEnd::ClientGone
            | StreamEnd::NotDelivered => "ambiguous",
        };
        let Some(decided) = self.open().remove(&permit.seq()) else {
            return Ok(());
        };
        let mut fields = decided.fields();
        if state == "refused" {
            fields["code"] = reason.unwrap_or(CODE_RUN_NOT_LIVE).into();
        }
        let said = self.say(permit.seq(), state, fields);
        // A reply that came whole, in a form the meter cannot read, is an answer too.
        let answered = matches!(end, StreamEnd::Complete | StreamEnd::Encoded);
        if !answered && self.charge(decided.turn) == Allowance::Last {
            self.say_exhausted(decided.task)?;
        }
        said
    }

    fn refused(
        &self,
        seq: Option<u64>,
        arrival: Arrival,
        reason: &'static str,
        status: u16,
    ) -> io::Result<()> {
        // A refusal before the gate still gets a Host sequence of its own.
        let seq = seq.unwrap_or_else(|| self.seq());
        let Some(decided) = self.open().remove(&seq) else {
            // Refused before the gate opened anything for it: a row only within the bound.
            let reason = match self.charge(arrival.turn) {
                Allowance::Within => reason,
                Allowance::Last => CODE_REFUSALS_EXHAUSTED,
                Allowance::Spent => return Ok(()),
            };
            let mut fields = serde_json::json!({ "code": reason, "status": status });
            if let Some(task) = attempt_of(arrival) {
                task.name(&mut fields);
            }
            return self.say(seq, "refused", fields);
        };
        let mut fields = decided.fields();
        fields["code"] = reason.into();
        fields["status"] = status.into();
        let said = self.say(seq, "refused", fields);
        if self.charge(decided.turn) == Allowance::Last {
            self.say_exhausted(decided.task)?;
        }
        said
    }

    fn names_operation_to(&self, destination: &EgressDestination) -> bool {
        // Only a loopback witness is ever told: the id names the Host's own log row.
        self.run.witnesses.contains(destination)
            && destination
                .host
                .trim_start_matches('[')
                .trim_end_matches(']')
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    }
}
