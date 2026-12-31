//! Story 38.3 — the Host's decision on every request a foreign run wants to send, and the rows that say what
//! happened to it. A row carries Host-issued identifiers, closed words, numbers and the declared authority; never a
//! path, a query, a header or a body.
//!
//! Order: the run is live, the authority is declared, policy allows it, no halt is active, no approval is required,
//! the decision is in the log. Only then does a permit exist. A halt or a required approval refuses at once; Story
//! 38.4 turns those two into holds.
// maos-control: foreign_operation_gate
use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use maos_domain::halt::HaltState;
use maos_domain::host_grant::EgressDestination;
use maos_domain::invariants::i1::Scope;
use maos_egress::foreign::operation_id_text;
use maos_egress::{GateRefusal, Operation, OperationGate, Permit, StreamEnd};
use maos_kernel_core::capability::cap_policy::decision::{Capability, Intent, PolicyDecision};
use maos_kernel_core::capability::cap_policy::PolicyTable;
use maos_kernel_core::halt::HaltRegistry;
use maos_kernel_core::iac::transparency_log::{FrameKind, TransparencyLogAdapter};

pub const CODE_HALT_ACTIVE: &str = "foreign_halt_active";
pub const CODE_APPROVAL_REQUIRED: &str = "foreign_approval_required";
pub const CODE_RUN_NOT_LIVE: &str = "foreign_run_not_live";
pub const CODE_POLICY_DENIED: &str = "foreign_policy_denied";
pub const CODE_LOG_UNAVAILABLE: &str = "foreign_log_unavailable";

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
    /// The destinations the run may reach, in declaration order.
    pub scope: Vec<EgressDestination>,
    /// Declared loopback witnesses told the operation id; empty unless `foreign_operation_id_header` is on.
    pub witnesses: Vec<EgressDestination>,
}

/// A decided operation that has not ended.
#[derive(Clone, Copy)]
struct Decided {
    operation_id: [u8; 16],
    scope_entry: usize,
}

pub struct HostGate {
    run: RunAuthority,
    next: AtomicU64,
    open: Mutex<BTreeMap<u64, Decided>>,
}

impl HostGate {
    #[must_use]
    pub fn new(run: RunAuthority) -> Self {
        Self {
            run,
            next: AtomicU64::new(1),
            open: Mutex::default(),
        }
    }

    fn seq(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    fn open(&self) -> std::sync::MutexGuard<'_, BTreeMap<u64, Decided>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn halted(&self) -> bool {
        self.run
            .halts
            .drain_for_spirit_dry_run(self.run.spirit_pid)
            .iter()
            .any(|(_, state)| *state == HaltState::PendingResolution)
    }

    fn row(&self, seq: u64, state: &str, mut fields: serde_json::Value) -> io::Result<()> {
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

    /// Run liveness, declared scope, policy, halt and approval, in that order; the scope entry matched.
    fn allowed(&self, destination: &EgressDestination) -> Result<usize, &'static str> {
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
        if matches!(decision, PolicyDecision::Deny) {
            return Err(CODE_POLICY_DENIED);
        }
        if self.halted() {
            return Err(CODE_HALT_ACTIVE);
        }
        match decision {
            PolicyDecision::Allow => Ok(entry),
            _ => Err(CODE_APPROVAL_REQUIRED),
        }
    }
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

    fn decide(&self, operation: &Operation<'_>) -> Result<Permit, GateRefusal> {
        let seq = self.seq();
        let refusal = |code| GateRefusal {
            code,
            seq: Some(seq),
        };
        let scope_entry = self.allowed(operation.destination).map_err(refusal)?;
        let mut operation_id = [0; 16];
        getrandom::fill(&mut operation_id).map_err(|_| refusal(CODE_LOG_UNAVAILABLE))?;
        self.row(
            seq,
            "decided",
            serde_json::json!({
                "operation_id": operation_id_text(&operation_id),
                "kind": "net_http",
                "method": method_word(operation.method),
                "authority": operation.destination.to_string(),
                "scope_entry": scope_entry,
                "path_len": operation.path_len,
                "body_len": operation.body.len(),
                "decision": "allow",
            }),
        )
        .map_err(|_| refusal(CODE_LOG_UNAVAILABLE))?;
        self.open().insert(
            seq,
            Decided {
                operation_id,
                scope_entry,
            },
        );
        Ok(Permit::issue(
            &self.run.run_id,
            seq,
            operation_id,
            operation,
        ))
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

    fn dispatch(&self, permit: &Permit) -> Result<(), &'static str> {
        // One lock over the re-read and the row: two departures cannot interleave with it.
        let open = self.open();
        let decided = open.get(&permit.seq()).ok_or(CODE_RUN_NOT_LIVE)?;
        self.live()?;
        self.row(
            permit.seq(),
            "dispatched",
            serde_json::json!({
                "operation_id": operation_id_text(&decided.operation_id),
                "scope_entry": decided.scope_entry,
            }),
        )
        .map_err(|_| CODE_LOG_UNAVAILABLE)?;
        // A halt or a stop raised while the row was being written still holds the request back.
        self.live()
    }

    fn ended(&self, permit: &Permit, end: StreamEnd) -> io::Result<()> {
        // Only a complete reply settles; after a dispatch anything else may or may not have had its effect.
        let state = match end {
            StreamEnd::Complete => "settled",
            // Stopped between the departure row and the first byte: nothing was sent.
            StreamEnd::NotSent => "refused",
            StreamEnd::Encoded
            | StreamEnd::Interrupted
            | StreamEnd::ClientGone
            | StreamEnd::NotDelivered => "ambiguous",
        };
        let Some(decided) = self.open().remove(&permit.seq()) else {
            return Ok(());
        };
        let mut fields = serde_json::json!({
            "operation_id": operation_id_text(&decided.operation_id),
            "scope_entry": decided.scope_entry,
        });
        if state == "refused" {
            fields["code"] = CODE_RUN_NOT_LIVE.into();
        }
        self.row(permit.seq(), state, fields)
    }

    fn refused(&self, seq: Option<u64>, reason: &'static str, status: u16) -> io::Result<()> {
        // A refusal before the gate still gets a Host sequence of its own.
        let seq = seq.unwrap_or_else(|| self.seq());
        let decided = self.open().remove(&seq);
        let mut fields = serde_json::json!({ "code": reason, "status": status });
        if let Some(decided) = decided {
            fields["operation_id"] = operation_id_text(&decided.operation_id).into();
            fields["scope_entry"] = decided.scope_entry.into();
        }
        self.row(seq, "refused", fields)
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
