//! Story 38.6 in the Host — the ACP client over one run's frame stream: its journal, its permission approvals and
//! what stops it.
// maos-control: foreign_acp_stream

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use maos_acp::client::{
    AcpHost, Client, Event, FileError, FileReply, Received, ToolKind, Transport,
};
use maos_domain::halt::HaltState;
use maos_domain::invariants::i1::Scope;
use maos_kernel_core::halt::HaltRegistry;
use maos_kernel_core::iac::transparency_log::{FrameKind, TransparencyLogAdapter};
use serde_json::{json, Value};

use super::files::{self, Named, Roots, CODE_PATH, CODE_WINDOW};
use super::launch::ForeignRun;
use super::operation_gate::{
    CODE_APPROVAL_DENIED, CODE_APPROVAL_EXPIRED, CODE_APPROVAL_REQUIRED, CODE_HALT_ACTIVE,
    CODE_HOLD_INVALIDATED, CODE_LOG_UNAVAILABLE, CODE_RUN_NOT_LIVE,
};
use super::session::{Event as Frame, Session};
use super::stop::TurnSignals;
use crate::approval_hold::ApprovalHold;

pub use maos_acp::client::Policy;

/// The frame stream as the client's transport.
pub struct RunTransport<'a>(&'a Session);

impl Transport for RunTransport<'_> {
    fn send(&self, line: &[u8]) -> std::io::Result<()> {
        self.0.send(line)
    }

    fn receive(&self, wait: Duration) -> Received {
        match self.0.recv(wait) {
            Some(Frame::Message(line)) => Received::Line(line),
            Some(Frame::Lost) => Received::Closed,
            // An exit frame is advice; the stream's end follows it.
            Some(Frame::Exit(_)) | None => Received::Idle,
        }
    }
}

/// What the Host does for the client of one run.
pub struct RunHost {
    log: Arc<TransparencyLogAdapter>,
    spirit_pid: u32,
    run_id: String,
    live: Arc<AtomicBool>,
    turn: Arc<AtomicU64>,
    approvals: Option<Arc<ApprovalHold>>,
    /// The longest a permission waits for a human.
    hold: Duration,
    /// What this client and the run's stop hooks tell each other.
    signals: Arc<TurnSignals>,
    /// The approval kind and label of each held permission and when it gives up.
    asked: BTreeMap<u64, (Scope, String, Instant)>,
    halts: Arc<HaltRegistry>,
    roots: Arc<Roots>,
    /// The run's one operation sequence.
    sequence: Arc<AtomicU64>,
    /// How many file operations this task has made.
    operations: u64,
    writes: BTreeMap<u64, HeldWrite>,
    task: super::operation_gate::TaskCell,
    /// The attempt of the prompt in flight: its rows name that one, also once the run is no longer given to it.
    attempt: Option<super::operation_gate::TaskRef>,
    /// Writes the rows of the run's operations.
    gate: Arc<super::operation_gate::HostGate>,
}

/// A write waiting for its approval.
struct HeldWrite {
    named: Named,
    content: String,
    label: String,
    /// The turn it was asked in.
    turn: u64,
    /// When it gives up: after `foreign_approval_hold_ms`, or with the turn's budget.
    by: Instant,
}

type FileResult = Result<Value, FileError>;

/// The most writes waiting for a human at once.
const MAX_HELD_WRITES: usize = 4;
/// The most file operations one task may make: each leaves rows. The next one ends the run.
pub const MAX_OPERATIONS: u64 = 1024;
pub const CODE_OPERATIONS_EXHAUSTED: &str = "foreign_operations_exhausted";

/// What a permission prompt is shown as: the kind of the call, in the Host's own scope words. The agent's strings
/// are not part of it.
fn asked_scope(kind: ToolKind) -> Scope {
    let own = String::new;
    match kind {
        ToolKind::Execute => Scope::ProcExec { binary: own() },
        ToolKind::Edit | ToolKind::Delete | ToolKind::Move => Scope::FsWrite { subtree: own() },
        ToolKind::Read | ToolKind::Search => Scope::FsRead { subtree: own() },
        ToolKind::Fetch => Scope::NetHttps { domain: own() },
        ToolKind::Think | ToolKind::SwitchMode | ToolKind::Other => Scope::McpCall {
            server: "foreign".into(),
            tool: kind.name().into(),
        },
    }
}

impl RunHost {
    fn ttl(&self) -> u32 {
        u32::try_from(self.hold.as_secs().max(1)).unwrap_or(u32::MAX)
    }

    fn seq(&self) -> u64 {
        self.sequence.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn halted(&self) -> bool {
        self.halts
            .drain_for_spirit_dry_run(self.spirit_pid)
            .iter()
            .any(|(_, state)| *state == HaltState::PendingResolution)
    }

    /// What a row of a file operation says: no path and no content.
    fn fields(&self, kind: &str, length: usize, code: Option<&str>) -> Value {
        let mut fields = json!({ "kind": kind, "body_len": length, "code": code });
        if let Some(attempt) = self.attempt {
            attempt.name(&mut fields);
        }
        fields
    }

    /// Record the refusal. A refusal the log did not take ends the run; the row is written before the run is stopped.
    fn refused(&self, seq: u64, kind: &str, code: &'static str) -> FileError {
        match self
            .gate
            .say(seq, "refused", self.fields(kind, 0, Some(code)))
        {
            Ok(()) => FileError::Refused(code),
            Err(_) => FileError::Ends(CODE_LOG_UNAVAILABLE),
        }
    }

    /// Record how far the operation came: `decided` before anything of the host's files is looked at, `dispatched`
    /// before they are changed. Unrecorded, it goes no further.
    fn reached(&self, seq: u64, state: &str, kind: &str, length: usize) -> Result<(), FileError> {
        self.gate
            .row(seq, state, self.fields(kind, length, None))
            .map_err(|_| self.refused(seq, kind, CODE_LOG_UNAVAILABLE))
    }

    /// Record what took effect. Unrecorded, the agent is told nothing and the run ends; the row is written before the
    /// run is stopped.
    fn settled(&self, seq: u64, kind: &str, length: usize) -> Result<(), FileError> {
        self.gate
            .say(seq, "settled", self.fields(kind, length, None))
            .map_err(|_| FileError::Ends(CODE_LOG_UNAVAILABLE))
    }

    /// The sequence of one more file operation.
    fn next(&mut self, kind: &str) -> Result<u64, FileError> {
        let seq = self.seq();
        self.operations += 1;
        if self.operations > MAX_OPERATIONS {
            let _ = self.refused(seq, kind, CODE_OPERATIONS_EXHAUSTED);
            self.gate.end(CODE_OPERATIONS_EXHAUSTED);
            return Err(FileError::Ends(CODE_OPERATIONS_EXHAUSTED));
        }
        Ok(seq)
    }

    /// Whether the run may act on the host's files now.
    fn may_act(&self) -> Result<(), &'static str> {
        // The halt first: looking it up takes locks, and the run may end meanwhile.
        let halted = self.halted();
        if !self.live.load(Ordering::Acquire) || self.signals.stop.load(Ordering::Acquire) {
            Err(CODE_RUN_NOT_LIVE)
        } else if halted {
            Err(CODE_HALT_ACTIVE)
        } else {
            Ok(())
        }
    }

    fn read(&mut self, params: &Value) -> FileResult {
        const KIND: &str = "fs_read";
        let seq = self.next(KIND)?;
        let refuse = |code| self.refused(seq, KIND, code);
        let named = text(params, "path")
            .and_then(|path| self.roots.name(path))
            .map_err(refuse)?;
        let line = window(params, "line").map_err(refuse)?;
        let limit = window(params, "limit").map_err(refuse)?;
        self.may_act().map_err(refuse)?;
        self.reached(seq, "decided", KIND, 0)?;
        let content = self.roots.read(&named, line, limit).map_err(refuse)?;
        self.settled(seq, KIND, content.len())?;
        Ok(json!({ "content": content }))
    }

    /// Hold a write for a human; its ticket is its sequence.
    fn write(&mut self, session: u64, params: &Value, by: Instant) -> Result<u64, FileError> {
        const KIND: &str = "fs_write";
        let seq = self.next(KIND)?;
        let refuse = |code| self.refused(seq, KIND, code);
        let named = text(params, "path")
            .and_then(|path| self.roots.name(path))
            .map_err(refuse)?;
        let content = text(params, "content").map_err(refuse)?;
        self.roots.grants_write(&named, content).map_err(refuse)?;
        let Some(approvals) = &self.approvals else {
            return Err(refuse(CODE_APPROVAL_REQUIRED));
        };
        if self.writes.len() >= MAX_HELD_WRITES {
            return Err(refuse(CODE_APPROVAL_REQUIRED));
        }
        self.may_act().map_err(refuse)?;
        self.reached(seq, "decided", KIND, content.len())?;
        self.roots.reaches(&named).map_err(refuse)?;
        let turn = self.turn.load(Ordering::Acquire);
        let label = files::write_label(&self.run_id, session, turn, seq, &named, content);
        // The prompt says `fs.write`; the path is bound into what is approved.
        let scope = Scope::FsWrite {
            subtree: self.roots.host_path(&named),
        };
        let shown = self.roots.shown(&named, content.len());
        let (pid, ttl) = (self.spirit_pid, self.ttl());
        files::file_approval(approvals, pid, ttl, &scope, &label, Some(&shown)).map_err(refuse)?;
        let held = HeldWrite {
            content: content.to_owned(),
            named,
            label,
            turn,
            by: by.min(Instant::now() + self.hold),
        };
        self.writes.insert(seq, held);
        Ok(seq)
    }

    /// Whether the approved write still stands: its turn, its deadline, the run and no halt.
    fn stands(&self, held: &HeldWrite) -> Result<(), &'static str> {
        // Looking up the halt takes locks; the clock is read after everything that may wait.
        let may_act = self.may_act();
        if self.turn.load(Ordering::Acquire) != held.turn {
            return Err(CODE_HOLD_INVALIDATED);
        }
        may_act?;
        if Instant::now() >= held.by {
            return Err(CODE_APPROVAL_EXPIRED);
        }
        Ok(())
    }

    /// Stage exactly the approved bytes, then judge the hold, the run and the root again and give them the file's
    /// name, once.
    fn perform(&self, seq: u64, held: &HeldWrite) -> FileResult {
        const KIND: &str = "fs_write";
        let length = held.content.len();
        let refuse = |code| self.refused(seq, KIND, code);
        // A stop waits for this before it calls the run stopped.
        let _effect = self.signals.effects.lock();
        self.stands(held).map_err(refuse)?;
        let staged = self
            .roots
            .stage(&held.named, &held.content)
            .map_err(refuse)?;
        self.reached(seq, "dispatched", KIND, length)?;
        // Staging, the row and the walk to the file may have taken a while: judged once more right before the rename.
        self.roots
            .publish(&held.named, staged, || self.stands(held))
            .map_err(refuse)?;
        self.settled(seq, KIND, length)?;
        Ok(json!({}))
    }
}

/// A string the request has to carry.
fn text<'a>(params: &'a Value, name: &str) -> Result<&'a str, &'static str> {
    params.get(name).and_then(Value::as_str).ok_or(CODE_PATH)
}

/// An optional count of lines. The protocol has it absent, `null` or a whole number from 0; line 0 reads from the first.
fn window(params: &Value, name: &str) -> Result<Option<u64>, &'static str> {
    match params.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => match value.as_u64() {
            Some(count) if u32::try_from(count).is_ok() => Ok(Some(count)),
            _ => Err(CODE_WINDOW),
        },
    }
}

impl AcpHost for RunHost {
    fn record(&mut self, event: Event) -> std::io::Result<()> {
        match event {
            Event::PromptSent { .. } => {
                self.operations = 0;
                self.attempt = self.task.lock().task();
                self.signals.cancel_sent.store(false, Ordering::Release);
                self.signals.in_turn.store(true, Ordering::Release);
            }
            Event::Stopped { .. } | Event::ProtocolError { .. } => {
                self.signals.in_turn.store(false, Ordering::Release);
            }
            _ => {}
        }
        let (noun, mut fields) = event.row();
        fields["run_id"] = self.run_id.as_str().into();
        self.log
            .try_insert_kernel_event_returning_id(
                self.spirit_pid,
                FrameKind::TelemetryEvent,
                None,
                &format!("foreign.{}:{noun}", self.run_id),
                fields.to_string().as_bytes(),
            )
            .map(drop)
            .map_err(|_| std::io::Error::other("the log refused the row"))
    }

    fn ask(&mut self, session: u64, ticket: u64, kind: ToolKind) {
        let label = format!(
            "interactive:foreign-permission:{}:{}:{session}:{ticket}",
            kind.name(),
            self.run_id
        );
        let scope = asked_scope(kind);
        if let Some(approvals) = &self.approvals {
            // A prompt that could not be filed is never answered yes.
            let (pid, ttl) = (self.spirit_pid, self.ttl());
            let _ = files::file_approval(approvals, pid, ttl, &scope, &label, None);
        }
        self.asked
            .insert(ticket, (scope, label, Instant::now() + self.hold));
    }

    fn answered(&mut self, ticket: u64) -> Option<bool> {
        let (Some(approvals), Some((scope, label, by))) =
            (&self.approvals, self.asked.get(&ticket))
        else {
            return Some(false);
        };
        if Instant::now() >= *by {
            return Some(false);
        }
        files::approval(approvals, self.spirit_pid, self.ttl(), scope, label)
    }

    fn file(&mut self, session: u64, method: &str, params: &Value, by: Instant) -> FileReply {
        match method {
            "fs/read_text_file" => FileReply::Done(self.read(params)),
            "fs/write_text_file" => match self.write(session, params, by) {
                Ok(ticket) => FileReply::Held(ticket),
                Err(error) => FileReply::Done(Err(error)),
            },
            _ => FileReply::Done(Err(FileError::Unsupported)),
        }
    }

    fn file_done(&mut self, ticket: u64) -> Option<FileResult> {
        let Some(held) = self.writes.get(&ticket) else {
            return Some(Err(FileError::Refused(CODE_HOLD_INVALIDATED)));
        };
        let refusal = if Instant::now() >= held.by {
            CODE_APPROVAL_EXPIRED
        } else {
            let approvals = self.approvals.as_ref()?;
            let scope = Scope::FsWrite {
                subtree: self.roots.host_path(&held.named),
            };
            if files::approval(approvals, self.spirit_pid, self.ttl(), &scope, &held.label)? {
                let held = self.writes.remove(&ticket)?;
                return Some(self.perform(ticket, &held));
            }
            CODE_APPROVAL_DENIED
        };
        self.writes.remove(&ticket);
        Some(Err(self.refused(ticket, "fs_write", refusal)))
    }

    fn invalidate_holds(&mut self) {
        // Every hold of the run's gate belongs to a turn and dies when it moves on. What the agent sends after that, a
        // cancel it ignores included, is no task's.
        super::operation_gate::hand_to(
            &self.task,
            &self.turn,
            super::operation_gate::Owner::Nobody,
        );
        self.asked.clear();
        for seq in std::mem::take(&mut self.writes).into_keys() {
            let _ = self.refused(seq, "fs_write", CODE_HOLD_INVALIDATED);
        }
    }

    fn cancel_sent(&mut self) {
        self.signals.cancel_sent.store(true, Ordering::Release);
    }

    fn stopping(&mut self) -> bool {
        self.signals.stop.load(Ordering::Acquire) || !self.live.load(Ordering::Acquire)
    }
}

/// The client of `run`. Its first call carries an unpredictable id.
#[must_use]
pub fn client<'a>(
    run: &'a ForeignRun,
    policy: Policy,
    approvals: Option<Arc<ApprovalHold>>,
    halts: Arc<HaltRegistry>,
    roots: Arc<Roots>,
    hold: Duration,
) -> Client<RunTransport<'a>, RunHost> {
    let mut nonce = [0; 4];
    // Without entropy the ids start at zero, and the reply still has to carry them.
    let _ = getrandom::fill(&mut nonce);
    let host = RunHost {
        log: run.log(),
        spirit_pid: run.spirit_pid(),
        run_id: run.run_id.clone(),
        live: Arc::clone(&run.live),
        turn: Arc::clone(&run.turn),
        approvals,
        hold,
        signals: Arc::clone(&run.control().signals),
        asked: BTreeMap::new(),
        halts,
        roots,
        sequence: Arc::clone(&run.sequence),
        operations: 0,
        writes: BTreeMap::new(),
        task: Arc::clone(&run.task),
        attempt: None,
        gate: run.control().gate(),
    };
    Client::new(RunTransport(&run.session), host, policy)
        .starting_at(u32::from_le_bytes(nonce) >> 1)
}
