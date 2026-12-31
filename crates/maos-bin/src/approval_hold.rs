//! Story 24.3 (FR72) — the host's interactive approval hold.
//!
//! The kernel asks two bounded questions through [`ApprovalGate`] (D-24-3-01); everything else is
//! here and in the durable store: which Spirit instance asked, the exact-request binding, the
//! boot-bound clock and the decision transaction. A human decides whether the Spirit may RETRY
//! through the operator door; the door resolves a pending generation and mints nothing. Only a
//! matching retry mints, after the decision is durable, through ordinary mediation.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, RwLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use maos_domain::approval_hold::{
    ApprovalGate, ApprovalRequest, ApprovalVerdict, DecisionReceipt, HoldClock, HoldRefusal,
    PendingApproval,
};
use maos_iac::adapter::{AuditError, HoldAuthority, HoldObservation, TransparencyLogAdapter};
use maos_kernel_core::scheduler::control_block::SpiritControlBlock;

/// `(spirit id, load generation, runtime publication generation)` of the live Spirit at a pid; `None` for an unknown pid.
type InstanceOf = Box<dyn Fn(u32) -> Option<(String, u64, u64)> + Send + Sync>;

/// The production clock: a process-anchored monotonic reading (boot-bound by construction: it
/// restarts with the process) and the wall clock for display.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemHoldClock;

impl HoldClock for SystemHoldClock {
    fn mono_ns(&self) -> u64 {
        static ANCHOR: LazyLock<Instant> = LazyLock::new(Instant::now);
        ANCHOR.elapsed().as_nanos() as u64
    }

    fn wall_ns(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64
    }
}

/// The approval hold of one daemon boot.
pub struct ApprovalHold {
    log: Arc<TransparencyLogAdapter>,
    authority: HoldAuthority,
    instance_of: InstanceOf,
}

impl ApprovalHold {
    /// Open the hold over `log` for the boot `boot_id`: creates its table and voids every live
    /// generation another boot left behind.
    ///
    /// # Errors
    /// [`AuditError`] when the store cannot be written; no hold exists then.
    pub fn open(
        log: Arc<TransparencyLogAdapter>,
        clock: Arc<dyn HoldClock>,
        boot_id: u64,
        instance_of: InstanceOf,
    ) -> Result<Arc<Self>, AuditError> {
        let authority = HoldAuthority { clock, boot_id };
        log.hold_init(&authority)?;
        Ok(Arc::new(Self {
            log,
            authority,
            instance_of,
        }))
    }

    /// The instance resolver over the scheduler's live control blocks.
    #[must_use]
    pub fn instances(scbs: Arc<RwLock<BTreeMap<u32, Arc<SpiritControlBlock>>>>) -> InstanceOf {
        Box::new(move |pid| {
            // A poisoned registry is not authoritative: deny, never `into_inner()`.
            scbs.read().ok()?.get(&pid).map(|scb| {
                (
                    scb.spirit_id.clone(),
                    scb.boot_nonce,
                    scb.runtime_generation(),
                )
            })
        })
    }

    /// The exact-request binding and the safe target label, or `None` for a pid with no live
    /// Spirit (fail closed).
    fn bind(&self, request: &ApprovalRequest<'_>) -> Option<(String, String)> {
        let (spirit_id, generation, publication) = (self.instance_of)(request.spirit_pid)?;
        // A hot swap keeps pid, id and load generation but replaces the executing object and
        // bumps the publication generation: the grant must not cross it.
        let instance = format!("{spirit_id}@{generation}#{publication}");
        Some((request.binding(&instance), format!("spirit:{spirit_id}")))
    }

    /// Resolve one pending generation as `actor` (the verified principal's key).
    ///
    /// # Errors
    /// [`HoldRefusal`]; nothing is granted on any of them.
    pub fn decide(
        &self,
        id: &str,
        verdict: ApprovalVerdict,
        actor: &str,
        intent: &str,
    ) -> Result<DecisionReceipt, HoldRefusal> {
        self.log
            .hold_decide(&self.authority, id, verdict, actor, intent)
    }

    /// Say what the pending `request` is about, for whoever decides it. Without the text the request still stands.
    ///
    /// # Errors
    /// The store cannot be written.
    pub fn describe(&self, request: &ApprovalRequest<'_>, display: &str) -> Result<(), AuditError> {
        let Some((binding, _)) = self.bind(request) else {
            return Ok(());
        };
        self.log.hold_describe(&binding, display)
    }

    /// Live pending generations (empty is `Ok(vec![])`; unreadable is `Err`).
    ///
    /// # Errors
    /// The store's failure text class, never a row.
    pub fn pending(&self) -> Result<Vec<PendingApproval>, AuditError> {
        self.log.hold_pending(&self.authority)
    }
}

impl ApprovalGate for ApprovalHold {
    fn approved(&self, request: &ApprovalRequest<'_>) -> bool {
        let Some((binding, target)) = self.bind(request) else {
            return false;
        };
        matches!(
            self.log.hold_observe(
                &self.authority,
                &binding,
                &target,
                request.capability(),
                request.approval_class,
            ),
            Ok(HoldObservation::Approved)
        )
    }

    fn consume(&self, request: &ApprovalRequest<'_>) -> bool {
        self.bind(request).is_some_and(|(binding, _)| {
            self.log
                .hold_consume(&self.authority, &binding)
                .unwrap_or(false)
        })
    }
}

/// `orchestrator_root::has_attributed_resolution` for a halt of the Spirit `spirit_id` (the row's target).
pub fn has_attributed_resolution_of(
    approvals: &[maos_domain::invariants::i4::ApprovalDecision],
    id: &maos_domain::halt::HaltId,
    intent: &str,
    spirit_id: &str,
) -> bool {
    use maos_domain::ports::{ActorProjection, DecisionStage, OperatorDecisionRecord};
    let prefix = format!("halt={}: {intent}", id.as_str());
    approvals.iter().any(|row| {
        let actor = row.actor_projection();
        if actor == ActorProjection::Legacy
            || !(row.decision
                && row.target == spirit_id
                && row.capability == "halt.resolve"
                && row.intent == intent)
        {
            return false;
        }
        let Some((head, operation)) = row
            .reasoning
            .as_deref()
            .and_then(|text| text.rsplit_once(": operation="))
        else {
            return false;
        };
        let head_matches = head == prefix
            || head
                .strip_prefix(&prefix)
                .is_some_and(|rest| rest.starts_with(": "));
        head_matches
            && approvals.iter().any(|decision| {
                OperatorDecisionRecord::from_approval_decision(decision).is_some_and(|record| {
                    record.allowed
                        && record.stage == DecisionStage::PolicyAdmission
                        && record.action == "halt.resolve"
                        && record.join_key == operation
                        && record.actor == actor
                })
            })
    })
}
