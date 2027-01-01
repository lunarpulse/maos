//! Story 38.6 in the Host — the ACP client over one run's frame stream: its journal, its permission approvals and
//! what stops it.
// maos-control: foreign_acp_stream

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use maos_acp::client::{AcpHost, Client, Event, FileReply, Received, ToolKind, Transport};
use maos_domain::halt::HaltState;
use maos_domain::invariants::i1::Scope;
use maos_kernel_core::halt::HaltRegistry;
use maos_kernel_core::iac::transparency_log::{FrameKind, TransparencyLogAdapter};
use serde_json::{json, Value};

use super::files::{self, Named, Roots, CODE_PATH};
use super::launch::ForeignRun;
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
    /// How many file operations this run has made.
    operations: u64,
    writes: BTreeMap<u64, HeldWrite>,
    task: super::operation_gate::TaskCell,
}

/// A write waiting for its approval.
struct HeldWrite {
    named: Named,
    content: String,
    label: String,
    /// The turn it was asked in.
    turn: u64,
    /// When it gives up (`foreign_approval_hold_ms`).
    by: Instant,
}

/// The JSON-RPC error of a refused file operation: the code, and nothing the Host read.
const REFUSED: i64 = -32000;
/// The most writes waiting for a human at once.
const MAX_HELD_WRITES: usize = 4;
/// The most file operations one run may make: each leaves rows.
const MAX_OPERATIONS: u64 = 4096;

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

    /// One row of a file operation. It holds no path and no content.
    fn operation(
        &self,
        seq: u64,
        kind: &str,
        state: &str,
        length: usize,
        code: Option<&str>,
    ) -> bool {
        let mut fields = json!({
            "run_id": self.run_id, "seq": seq, "kind": kind, "body_len": length, "code": code,
        });
        if let Some(task) = self.task.lock().task() {
            task.name(&mut fields);
        }
        self.log
            .try_insert_kernel_event_returning_id(
                self.spirit_pid,
                FrameKind::TelemetryEvent,
                None,
                &format!("foreign.{}.op.{seq}:{state}", self.run_id),
                fields.to_string().as_bytes(),
            )
            .is_ok()
    }

    fn refused(&self, seq: u64, kind: &str, code: &'static str) -> Result<Value, i64> {
        self.operation(seq, kind, "refused", 0, Some(code));
        Err(REFUSED)
    }

    fn read(&mut self, params: &Value) -> Result<Value, i64> {
        if self.operations >= MAX_OPERATIONS {
            return Err(REFUSED);
        }
        self.operations += 1;
        let seq = self.seq();
        let named = match params
            .get("path")
            .and_then(Value::as_str)
            .ok_or(CODE_PATH)
            .and_then(|path| self.roots.name(path))
        {
            Ok(named) => named,
            Err(code) => return self.refused(seq, "fs_read", code),
        };
        if !self.live.load(Ordering::Acquire) || self.halted() {
            return self.refused(seq, "fs_read", super::operation_gate::CODE_HALT_ACTIVE);
        }
        // Decided and logged before the file is opened.
        if !self.operation(seq, "fs_read", "decided", 0, None) {
            return Err(REFUSED);
        }
        let number = |name: &str| params.get(name).and_then(Value::as_u64);
        match self.roots.read(&named, number("line"), number("limit")) {
            Ok(content) => {
                self.operation(seq, "fs_read", "settled", content.len(), None);
                Ok(json!({ "content": content }))
            }
            Err(code) => self.refused(seq, "fs_read", code),
        }
    }

    fn write(&mut self, session: u64, params: &Value) -> FileReply {
        if self.operations >= MAX_OPERATIONS || self.writes.len() >= MAX_HELD_WRITES {
            return FileReply::Done(Err(REFUSED));
        }
        self.operations += 1;
        let seq = self.seq();
        let judged = params
            .get("path")
            .and_then(Value::as_str)
            .zip(params.get("content").and_then(Value::as_str))
            .ok_or(CODE_PATH)
            .and_then(|(path, content)| {
                let named = self.roots.name(path)?;
                self.roots.may_write(&named, content)?;
                Ok((named, content.to_owned()))
            });
        let (named, content) = match judged {
            Ok(judged) => judged,
            Err(code) => return FileReply::Done(self.refused(seq, "fs_write", code)),
        };
        let Some(approvals) = &self.approvals else {
            return FileReply::Done(self.refused(
                seq,
                "fs_write",
                super::operation_gate::CODE_APPROVAL_REQUIRED,
            ));
        };
        if !self.operation(seq, "fs_write", "decided", content.len(), None) {
            return FileReply::Done(Err(REFUSED));
        }
        let turn = self.turn.load(Ordering::Acquire);
        let label = files::write_label(&self.run_id, session, turn, seq, &named, &content);
        // Asking is what files the prompt; a new label has no earlier approval to spend. The prompt says `fs.write`;
        // the path is bound into what is approved.
        let scope = Scope::FsWrite {
            subtree: self.roots.host_path(&named),
        };
        let _ = files::approval(approvals, self.spirit_pid, self.ttl(), &scope, &label);
        files::describe(
            approvals,
            self.spirit_pid,
            self.ttl(),
            &scope,
            &label,
            &format!(
                "write {} bytes to {}",
                content.len(),
                self.roots.host_path(&named)
            ),
        );
        self.writes.insert(
            seq,
            HeldWrite {
                named,
                content,
                label,
                turn,
                by: Instant::now() + self.hold,
            },
        );
        FileReply::Held(seq)
    }

    /// Judge the hold, the run and the root again, then write exactly the approved bytes once.
    fn perform(&mut self, seq: u64, held: &HeldWrite) -> Result<Value, i64> {
        // A stop waits for this before it calls the run stopped.
        let signals = Arc::clone(&self.signals);
        let _effect = signals.effects.lock();
        if self.turn.load(Ordering::Acquire) != held.turn {
            return self.refused(
                seq,
                "fs_write",
                super::operation_gate::CODE_HOLD_INVALIDATED,
            );
        }
        if !self.live.load(Ordering::Acquire) || self.signals.stop.load(Ordering::Acquire) {
            return self.refused(seq, "fs_write", super::operation_gate::CODE_RUN_NOT_LIVE);
        }
        if self.halted() {
            return self.refused(seq, "fs_write", super::operation_gate::CODE_HALT_ACTIVE);
        }
        if !self.operation(seq, "fs_write", "dispatched", held.content.len(), None) {
            return Err(REFUSED);
        }
        match self.roots.write(&held.named, &held.content) {
            Ok(()) => {
                self.operation(seq, "fs_write", "settled", held.content.len(), None);
                Ok(json!({}))
            }
            Err(code) => self.refused(seq, "fs_write", code),
        }
    }
}

impl AcpHost for RunHost {
    fn record(&mut self, event: Event) -> std::io::Result<()> {
        match event {
            Event::PromptSent { .. } => {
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
            // Asking is what files the prompt.
            let _ = files::approval(approvals, self.spirit_pid, self.ttl(), &scope, &label);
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

    fn file(&mut self, session: u64, method: &str, params: &Value) -> FileReply {
        match method {
            "fs/read_text_file" => FileReply::Done(self.read(params)),
            "fs/write_text_file" => self.write(session, params),
            _ => FileReply::Done(Err(-32601)),
        }
    }

    fn file_done(&mut self, ticket: u64) -> Option<Result<Value, i64>> {
        let Some(held) = self.writes.get(&ticket) else {
            return Some(Err(REFUSED));
        };
        let approvals = self.approvals.as_ref()?;
        if Instant::now() >= held.by {
            self.writes.remove(&ticket);
            return Some(self.refused(
                ticket,
                "fs_write",
                super::operation_gate::CODE_APPROVAL_EXPIRED,
            ));
        }
        let scope = Scope::FsWrite {
            subtree: self.roots.host_path(&held.named),
        };
        let approved =
            files::approval(approvals, self.spirit_pid, self.ttl(), &scope, &held.label)?;
        let held = self.writes.remove(&ticket)?;
        Some(if approved {
            self.perform(ticket, &held)
        } else {
            self.refused(
                ticket,
                "fs_write",
                super::operation_gate::CODE_APPROVAL_DENIED,
            )
        })
    }

    fn invalidate_holds(&mut self) {
        // Every hold of the run's gate belongs to a turn and dies when it moves on.
        self.turn.fetch_add(1, Ordering::AcqRel);
        self.asked.clear();
        for seq in std::mem::take(&mut self.writes).into_keys() {
            self.operation(
                seq,
                "fs_write",
                "refused",
                0,
                Some(super::operation_gate::CODE_HOLD_INVALIDATED),
            );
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
    };
    Client::new(RunTransport(&run.session), host, policy)
        .starting_at(u32::from_le_bytes(nonce) >> 1)
}
