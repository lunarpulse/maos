//! Story 38.6 in the Host — the ACP client over one run's frame stream: its journal, its permission approvals and
//! what stops it.
// maos-control: foreign_acp_stream

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use maos_acp::client::{AcpHost, Client, Event, Received, Transport};
use maos_domain::approval_hold::{ApprovalGate, ApprovalRequest};
use maos_domain::invariants::i1::{IntentClass, Scope};
use maos_kernel_core::iac::transparency_log::{FrameKind, TransparencyLogAdapter};

use super::launch::ForeignRun;
use super::session::{Event as Frame, Session};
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
            Some(Frame::Stderr { .. } | Frame::Exit(_)) | None => Received::Idle,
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
    /// Set by whatever stops the task.
    pub stop: Arc<AtomicBool>,
    /// The approval label of each held permission.
    asked: BTreeMap<u64, String>,
}

impl RunHost {
    fn request<'a>(&self, scope: &'a Scope, label: &'a str) -> ApprovalRequest<'a> {
        ApprovalRequest {
            spirit_pid: self.spirit_pid,
            scope,
            ttl_secs: u32::try_from(self.hold.as_secs().max(1)).unwrap_or(u32::MAX),
            posture_hash: [0; 32],
            intent_class: IntentClass::Standard,
            approval_class: label,
        }
    }
}

impl AcpHost for RunHost {
    fn record(&mut self, event: Event) -> std::io::Result<()> {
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

    fn ask(&mut self, session: u64, ticket: u64) {
        let label = format!(
            "interactive:foreign-permission:{}:{session}:{ticket}",
            self.run_id
        );
        if let Some(approvals) = &self.approvals {
            // Asking is what files the prompt.
            let _ = approvals.approved(&self.request(&Scope::LogRecall, &label));
        }
        self.asked.insert(ticket, label);
    }

    fn answered(&mut self, ticket: u64) -> Option<bool> {
        let (Some(approvals), Some(label)) = (&self.approvals, self.asked.get(&ticket)) else {
            return Some(false);
        };
        let request = self.request(&Scope::LogRecall, label);
        if approvals.approved(&request) {
            return Some(approvals.consume(&request));
        }
        match approvals.pending() {
            Ok(pending)
                if pending
                    .iter()
                    .any(|waiting| &waiting.approval_class == label) =>
            {
                None
            }
            // No longer pending: a human said no, or it expired. A store that cannot answer is the same.
            _ => Some(approvals.approved(&request) && approvals.consume(&request)),
        }
    }

    fn invalidate_holds(&mut self) {
        // Every hold of the run's gate belongs to a turn and dies when it moves on.
        self.turn.fetch_add(1, Ordering::AcqRel);
        self.asked.clear();
    }

    fn stopping(&mut self) -> bool {
        self.stop.load(Ordering::Acquire) || !self.live.load(Ordering::Acquire)
    }
}

/// The client of `run`. Its first call carries an unpredictable id.
#[must_use]
pub fn client<'a>(
    run: &'a ForeignRun,
    policy: Policy,
    approvals: Option<Arc<ApprovalHold>>,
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
        stop: Arc::default(),
        asked: BTreeMap::new(),
    };
    Client::new(RunTransport(&run.session), host, policy)
        .starting_at(u32::from_le_bytes(nonce) >> 1)
}
