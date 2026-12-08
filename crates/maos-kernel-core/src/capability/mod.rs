#![forbid(unsafe_code)]

//! Capability Registry — supervised service per §4.6.
//!
//! Decomposed per ADR-030 into four sub-modules (hot path / policy /
//! audit / quota). At v0.1-α the four sub-module shells exist from
//! Story 1a.1; this story adds the port-trait re-export and the
//! `CapabilityRegistryAdapter` composite with runtime bodies.
//!
//! Phase 2 extraction (Story 6.1): `cap_tokens`, `cap_quota`, and the
//! pure types of `cap_audit` and `working_memory` moved to the
//! `maos-capability` workspace crate. This module re-exports them for
//! backward compatibility and hosts the cross-cutting orchestration
//! (`orchestrator`, `policy_runtime`, `writer_task`) that depends on
//! other kernel services.

// Pure modules — re-exported from maos-capability
pub use maos_capability::cap_quota;
pub use maos_capability::cap_tokens;
pub use maos_capability::context_budget;

// Hybrid modules — types from maos-capability, local extensions for
// cross-cutting orchestration
pub mod cap_audit {
    pub use maos_capability::cap_audit::*;
    pub mod writer_task;
    pub use writer_task::CapAuditWriter;
}

pub mod working_memory {
    pub use maos_capability::working_memory::*;
    pub mod orchestrator;
    pub mod policy_runtime;
}

// Local modules that depend on other kernel services
pub mod cap_policy;

pub use maos_domain::ports::capability::TokenIssuer;
pub use maos_domain::ports::CapabilityRegistryPort;
pub use working_memory::store::WorkingMemoryStore;
pub use working_memory::{SetScalarError, WorkingMemorySlot};

use std::sync::Arc;

use maos_domain::approval_hold::{ApprovalGate, ApprovalRequest};
use maos_domain::invariants::i1::{CapabilityToken, IntentClass, Scope, TokenId};
use maos_domain::invariants::i9::SandboxTier;
use maos_domain::ports::capability::CapError;
use maos_domain::ports::crypto::CryptoProvider;

use crate::telemetry::TelemetryStreamAdapter;
use cap_audit::{Sender, VerifyOutcome};
use cap_policy::PolicyTable;
use cap_quota::{CapQuotaTracker, QuotaSignal};
use cap_tokens::CapTokensShardRing;
use maos_domain::ports::TelemetryStreamPort;

fn scope_to_intent(scope: &Scope) -> Result<cap_policy::decision::Intent, CapError> {
    Ok(match scope {
        Scope::FsRead { subtree } => cap_policy::decision::Intent::FsRead {
            subtree: subtree.clone(),
        },
        Scope::FsWrite { subtree } => cap_policy::decision::Intent::FsWrite {
            subtree: subtree.clone(),
        },
        Scope::NetHttps { domain } => cap_policy::decision::Intent::NetHttps {
            domain: domain.clone(),
        },
        Scope::ProcExec { binary } => cap_policy::decision::Intent::ProcExec {
            binary: binary.clone(),
        },
        Scope::SubSpiritSpawn { class } => cap_policy::decision::Intent::SubSpiritSpawn {
            class: class.clone(),
        },
        Scope::ProviderInfer { provider } => cap_policy::decision::Intent::ProviderInfer {
            provider: provider.clone(),
        },
        Scope::IacSend { peer_class } => cap_policy::decision::Intent::IacSend {
            peer_class: peer_class.clone(),
        },
        Scope::MemRead { scope: s } => cap_policy::decision::Intent::MemRead { scope: s.clone() },
        Scope::MemWrite { scope: s } => cap_policy::decision::Intent::MemWrite { scope: s.clone() },
        Scope::SelfTelemetryRead => cap_policy::decision::Intent::SelfTelemetryRead,
        Scope::LogRecall => cap_policy::decision::Intent::LogRecall,
        Scope::LogFetch => cap_policy::decision::Intent::LogFetch,
        Scope::DistillateWrite => cap_policy::decision::Intent::DistillateWrite,
        Scope::SkillAuthorSelf => cap_policy::decision::Intent::SkillAuthorSelf,
        Scope::McpCall { server, tool } => cap_policy::decision::Intent::McpCall {
            server: server.clone(),
            tool: tool.clone(),
        },
        // Story 10.4a — collective-tier (Loom-lite) mediation.  These scopes
        // are checked BEFORE the CollectiveMemoryPort call (I1) and the
        // verify_and_audit journals the TL frame (I2).
        Scope::LoomRead => cap_policy::decision::Intent::LoomRead,
        Scope::LoomWrite => cap_policy::decision::Intent::LoomWrite,
        Scope::LoomScan => cap_policy::decision::Intent::LoomScan,
        // Story 8.12 AC2 / FR52 — a CliWrapperSpirit subprocess spawn IS a
        // process exec under capability authority; map to the ProcExec intent
        // keyed on the resolved CLI binary path (the argv_prefix_hash binding is
        // asserted separately at the bridge, ADR-023). TTL is Standard (300s).
        Scope::CliSubprocessSpawn {
            cli_binary_path, ..
        } => cap_policy::decision::Intent::ProcExec {
            binary: cli_binary_path.clone(),
        },
        // A framed caller can supply any ABI Scope variant. An action the
        // issuance path cannot mediate has no authority to mint a token.
        // Reject before issuance instead of panicking across this boundary.
        _ => return Err(CapError::PolicyDenied),
    })
}

/// `true` exactly when the kernel can mediate `scope` (`scope_to_intent` maps
/// it); a scope the issuance path would refuse as `PolicyDenied` is unmediated.
pub fn is_mediated_scope(scope: &Scope) -> bool {
    scope_to_intent(scope).is_ok()
}

/// Composite adapter — holds the four ADR-030 sub-modules and the
/// `CryptoProvider` trait object. Story 4.2 adds the `working_memory`
/// sub-module as a 5th field (ADR-022 tagged-scalar slot).
#[maos_attrs::i9_exempt(reason = "capability registry composite; holds exempt sub-module Arcs")]
pub struct CapabilityRegistryAdapter {
    tokens: Arc<CapTokensShardRing>,
    policy: Arc<PolicyTable>,
    audit: Sender,
    quota: Arc<CapQuotaTracker>,
    /// Story 4.2 — per-Spirit tagged-scalar slot store.
    working_memory: Arc<WorkingMemoryStore>,
    /// Story 4.2 — telemetry stream for scalar.tap broadcast.
    telemetry: Arc<TelemetryStreamAdapter>,
    /// Story 18-5 — ADR-016 context-token ledger, built here on every path.
    context: Arc<context_budget::ContextBudget>,
    /// Story 19-2 (FR51 a) — pids the director paused: every mediated action
    /// (issuance and verification) of a fenced pid fails closed until resume.
    paused: std::sync::RwLock<std::collections::BTreeSet<u32>>,
    /// FR13 (20-1) — pids a revocation or yank policy quarantined: fenced like a
    /// pause, but a director resume does not lift it; only unload ends it.
    quarantined: std::sync::RwLock<std::collections::BTreeSet<u32>>,
    /// Story 24.3 — the host's approval hold, bound once; unbound, `RequireApproval` stays a denial.
    approval: std::sync::OnceLock<Arc<dyn ApprovalGate>>,
}

impl std::fmt::Debug for CapabilityRegistryAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CapabilityRegistryAdapter")
            .field("tokens", &"Arc<CapTokensShardRing>")
            .field("policy", &"Arc<PolicyTable>")
            .field("audit", &"Sender")
            .field("quota", &"Arc<CapQuotaTracker>")
            .field("working_memory", &"Arc<WorkingMemoryStore>")
            .finish()
    }
}

impl CapabilityRegistryAdapter {
    /// Construct the composite adapter. Called from the composition root.
    /// Story 4.2 adds the `working_memory` parameter as a 5th field.
    pub fn new(
        crypto: Arc<dyn CryptoProvider>,
        signing_key: cap_tokens::Ed25519SigningKey,
        boot_nonce: u64,
        policy: Arc<PolicyTable>,
        audit: Sender,
        quota: CapQuotaTracker,
        working_memory: Arc<WorkingMemoryStore>,
        telemetry: Arc<TelemetryStreamAdapter>,
    ) -> Self {
        let tokens = Arc::new(CapTokensShardRing::new(
            crypto,
            signing_key,
            boot_nonce,
            audit.clone(),
        ));
        Self {
            tokens,
            policy,
            audit,
            quota: Arc::new(quota),
            working_memory,
            telemetry,
            context: Arc::default(),
            paused: std::sync::RwLock::default(),
            quarantined: std::sync::RwLock::default(),
            approval: std::sync::OnceLock::new(),
        }
    }

    /// Story 24.3 (D-24-3-01) — bind the host's approval gate, once. `false`: one is already bound.
    pub fn install_approval_gate(&self, gate: Arc<dyn ApprovalGate>) -> bool {
        self.approval.set(gate).is_ok()
    }

    /// Story 18-5 — the context ledger the root binds pid-fixed reporters to.
    pub fn context_budget(&self) -> &Arc<context_budget::ContextBudget> {
        &self.context
    }

    /// Primitive process-boundary events use the same supervised audit writer.
    pub fn audit_sender(&self) -> &Sender {
        &self.audit
    }

    /// Issue a capability token with full mediation: policy → context → quota → tokens.
    pub fn issue_with_mediation(
        &self,
        spirit_pid: u32,
        scope: Scope,
        ttl_secs: u32,
        posture_hash: [u8; 32],
        intent_class: IntentClass,
    ) -> Result<CapabilityToken, CapError> {
        // 0. Story 19-2 (FR51 a) — a paused pid mints nothing.
        if self.is_paused(spirit_pid) {
            return Err(CapError::Revoked);
        }
        // 1. Policy check: derive Intent from the actual scope
        let intent = scope_to_intent(&scope)?;
        let cap = cap_policy::decision::Capability {
            scope: scope.clone(),
        };
        let decision = self.policy.evaluate(spirit_pid, &cap, &intent);
        let mut held = None;
        match decision {
            cap_policy::decision::PolicyDecision::Allow => {}
            cap_policy::decision::PolicyDecision::Deny => {
                return Err(CapError::PolicyDenied);
            }
            cap_policy::decision::PolicyDecision::RequireApproval { class } => {
                let label = format!("{class:?}");
                let request = ApprovalRequest {
                    spirit_pid,
                    scope: &scope,
                    ttl_secs,
                    posture_hash,
                    intent_class,
                    approval_class: &label,
                };
                if !self.approval.get().is_some_and(|g| g.approved(&request)) {
                    return Err(CapError::PolicyDenied);
                }
                held = Some(label);
            }
        }

        // 2. ADR-016: an exhausted pid mints only the exits; never charged.
        if !self.context.admits(spirit_pid, &scope) {
            return Err(CapError::ContextExhausted {
                spirit_id: spirit_pid,
            });
        }

        // 3. Reserve quota only after policy allows the scope.
        let budget = self.quota.quota().budget_per_window;
        let charge = match self.quota.charge(spirit_pid) {
            Ok(charge) => charge,
            Err(exhausted) => {
                if exhausted.first_in_window {
                    self.audit_quota(spirit_pid, QuotaSignal::Exhausted, exhausted.window, budget);
                }
                return Err(CapError::IssuanceQuotaExhausted {
                    spirit_id: spirit_pid,
                });
            }
        };

        // 3b. Story 24.3 — spend an approval only now, past every refusal, still fenced.
        if let Some(label) = &held {
            let request = ApprovalRequest {
                spirit_pid,
                scope: &scope,
                ttl_secs,
                posture_hash,
                intent_class,
                approval_class: label,
            };
            let fenced = self.is_paused(spirit_pid);
            let spent = !fenced && self.approval.get().is_some_and(|g| g.consume(&request));
            // The spend may have blocked: lifecycle and policy are re-read AFTER it, and a
            // spent grant is never restored.
            let fenced = fenced || self.is_paused(spirit_pid);
            // Only what was spent may still stand: `Allow`, or the SAME approval class.
            let standing = match self.policy.evaluate(spirit_pid, &cap, &intent) {
                cap_policy::decision::PolicyDecision::Allow => true,
                cap_policy::decision::PolicyDecision::RequireApproval { class } => {
                    format!("{class:?}") == *label
                }
                cap_policy::decision::PolicyDecision::Deny => false,
            };
            let exhausted = !self.context.admits(spirit_pid, &scope);
            if fenced || !standing || exhausted || !spent {
                self.quota.refund(charge);
                return Err(if fenced {
                    CapError::Revoked
                } else if exhausted && standing && spent {
                    CapError::ContextExhausted {
                        spirit_id: spirit_pid,
                    }
                } else {
                    CapError::PolicyDenied
                });
            }
        }

        // 4. Refund failed issuance; commit only successfully issued tokens.
        let token = match self
            .tokens
            .issue(spirit_pid, scope, ttl_secs, posture_hash, intent_class)
        {
            Ok(token) => token,
            Err(error) => {
                self.quota.refund(charge);
                return Err(error);
            }
        };
        let committed = self.quota.commit(charge);
        for signal in committed.signals {
            self.audit_quota(spirit_pid, signal, committed.window, committed.issued);
        }
        Ok(token)
    }

    fn audit_quota(&self, spirit_pid: u32, signal: QuotaSignal, window: u64, used: u64) {
        if let Err(error) = self.audit.try_send(cap_audit::CapAuditEvent::Quota {
            spirit_pid,
            signal,
            window,
            used,
            budget: self.quota.quota().budget_per_window,
        }) {
            cap_audit::record_send_error(cap_audit::AuditDropSite::Quota, &error);
        }
    }

    /// Look up the scope for a token ID without full verification.
    pub fn get_token_scope(&self, token_id: &TokenId) -> Option<Scope> {
        self.tokens.get_scope(token_id)
    }

    /// Story 20-14 — the root binds its attribution to a token it minted, once.
    pub fn bind_cost_scope(&self, token_id: &TokenId, scope: maos_domain::cost::CostScope) -> bool {
        self.tokens.bind_cost_scope(token_id, scope)
    }

    /// Story 20-14 — the attribution bound to `token_id`, read at emission by the verified id.
    pub fn cost_scope(&self, token_id: &TokenId) -> Option<maos_domain::cost::CostScope> {
        self.tokens.cost_scope(token_id)
    }

    /// Story 4.2 — write a tagged scalar to the per-Spirit slot store
    /// and publish a `ScalarTapEvent` to the telemetry stream.
    pub fn set_scalar(
        &self,
        spirit_pid: u32,
        spirit_id: &str,
        tag: &str,
        value: f64,
        derived_from: &str,
    ) -> Result<maos_domain::invariants::i7::ScalarTapEvent, SetScalarError> {
        if self.is_quarantined(spirit_pid) {
            return Err(SetScalarError::Quarantined { spirit_pid });
        }
        self.set_scalar_kernel_origin(spirit_pid, spirit_id, tag, value, derived_from)
    }

    /// Kernel-originated scalar write (the operator halt-context marker): not fenced.
    pub(crate) fn set_scalar_kernel_origin(
        &self,
        spirit_pid: u32,
        spirit_id: &str,
        tag: &str,
        value: f64,
        derived_from: &str,
    ) -> Result<maos_domain::invariants::i7::ScalarTapEvent, SetScalarError> {
        let event =
            self.working_memory
                .set_scalar(spirit_pid, spirit_id, tag, value, derived_from)?;
        let topic =
            maos_domain::invariants::i7::TelemetryTopic::new(&format!("scalar.tap.{}", tag));
        self.telemetry.publish_event(&topic, event.clone());
        Ok(event)
    }

    /// Expose the working-memory store for read-back in integration tests.
    pub fn working_memory(&self) -> &WorkingMemoryStore {
        &self.working_memory
    }

    pub(crate) fn record_verification(&self, token: &CapabilityToken, outcome: VerifyOutcome) {
        if let Err(error) = self.audit.try_send(cap_audit::CapAuditEvent::Verify {
            token_id: token.token_id,
            spirit_pid: token.spirit_pid,
            outcome,
        }) {
            cap_audit::record_send_error(cap_audit::AuditDropSite::Verification, &error);
        }
    }

    /// Verify and audit a capability token.
    pub fn verify_and_audit(
        &self,
        token: &CapabilityToken,
        posture_hash: [u8; 32],
        sandbox: SandboxTier,
    ) -> Result<(), CapError> {
        let result = self.verify_entitled(token, posture_hash, sandbox);
        self.record_verification(token, VerifyOutcome::from_result(&result));
        result
    }

    /// Shared mediated verification: pause fence, then ordinary token checks,
    /// then the stored scope must still be entitled by the PID's CURRENT
    /// policy scopes (a hot-swap narrowing revokes authority already minted).
    /// Uses the one shard read and the lock-free policy read; no approval re-run.
    fn verify_entitled(
        &self,
        token: &CapabilityToken,
        posture_hash: [u8; 32],
        sandbox: SandboxTier,
    ) -> Result<(), CapError> {
        if self.is_paused(token.spirit_pid) {
            return Err(CapError::Revoked);
        }
        let scope = self.tokens.verify_scoped(token, posture_hash, sandbox)?;
        if self.policy.still_entitles(token.spirit_pid, &scope) {
            Ok(())
        } else {
            Err(CapError::Revoked)
        }
    }

    /// Story 19-2 (FR51 a) — fence (`true`) or release (`false`) every
    /// mediated action of `spirit_pid`: an in-flight hook's next issuance or
    /// verification fails closed, so the director's pause is bounded by the
    /// time to set this flag, not by the hook.
    pub fn set_paused(&self, spirit_pid: u32, paused: bool) {
        let mut set = self.paused.write().unwrap_or_else(|e| e.into_inner());
        if paused {
            set.insert(spirit_pid);
        } else {
            set.remove(&spirit_pid);
        }
    }

    /// Story 19-2 (FR51 a/d) — the post-call re-check of a token verified (and
    /// audited) before a slow external call: refuses if the token was revoked
    /// or its pid paused meanwhile. Silent — the pre-call row is the audit.
    pub fn recheck(&self, token: &CapabilityToken) -> Result<(), CapError> {
        self.verify_entitled(token, [0u8; 32], SandboxTier(0))
    }

    /// Whether `spirit_pid` is fenced by a director pause or a quarantine.
    pub fn is_paused(&self, spirit_pid: u32) -> bool {
        self.is_quarantined(spirit_pid) || self.is_director_paused(spirit_pid)
    }

    /// FR13 (20-1) — quarantine (`true`) or release (`false`) `spirit_pid`.
    pub fn set_quarantined(&self, spirit_pid: u32, quarantined: bool) {
        let mut set = self.quarantined.write().unwrap_or_else(|e| e.into_inner());
        if quarantined {
            set.insert(spirit_pid);
        } else {
            set.remove(&spirit_pid);
        }
    }

    /// Whether `spirit_pid` is quarantined (FR13).
    pub fn is_quarantined(&self, spirit_pid: u32) -> bool {
        // A poisoned fence is not authoritative: fenced.
        self.quarantined
            .read()
            .map_or(true, |set| set.contains(&spirit_pid))
    }

    /// Hot-swap preflight (D-21-PF-14): the successor's declared scopes must be
    /// held or entitled by `spirit_pid`'s effective policy scopes. Pure.
    pub(crate) fn check_successor_scopes(
        &self,
        spirit_pid: u32,
        successor: &[Scope],
    ) -> Result<(), cap_policy::ScopeInstallError> {
        self.policy.check_scope_narrowing(spirit_pid, successor)
    }

    /// Hot-swap commit: install the successor's (never wider) declared scopes as
    /// the PID's effective policy scopes. `Ok(None)` ⇒ unchanged. Tokens already
    /// minted are not rewritten, but `verify_and_audit` / `recheck` refuse any
    /// whose stored scope the installed set no longer entitles.
    pub(crate) fn install_successor_scopes(
        &self,
        spirit_pid: u32,
        successor: &[Scope],
    ) -> Result<Option<cap_policy::ScopeInstall>, cap_policy::ScopeInstallError> {
        self.policy.narrow_scopes(spirit_pid, successor)
    }

    /// Matching rollback of [`Self::install_successor_scopes`].
    pub(crate) fn restore_predecessor_scopes(
        &self,
        spirit_pid: u32,
        install: &cap_policy::ScopeInstall,
    ) -> bool {
        self.policy.restore_scopes(spirit_pid, install)
    }

    /// Whether `spirit_pid` is paused by the director alone (readback, AC6).
    pub fn is_director_paused(&self, spirit_pid: u32) -> bool {
        self.paused
            .read()
            .map_or(true, |set| set.contains(&spirit_pid))
    }
}

impl TokenIssuer for CapabilityRegistryAdapter {
    fn issue_with_mediation(
        &self,
        spirit_pid: u32,
        scope: Scope,
        ttl_secs: u32,
        posture_hash: [u8; 32],
        intent_class: IntentClass,
    ) -> Result<CapabilityToken, CapError> {
        CapabilityRegistryAdapter::issue_with_mediation(
            self,
            spirit_pid,
            scope,
            ttl_secs,
            posture_hash,
            intent_class,
        )
    }

    fn get_token_scope(&self, token_id: &TokenId) -> Option<Scope> {
        CapabilityRegistryAdapter::get_token_scope(self, token_id)
    }
}

impl CapabilityRegistryPort for CapabilityRegistryAdapter {
    fn on_value_above(&self, value: f64, threshold: f64) -> bool {
        value > threshold
    }

    fn on_value_below(&self, value: f64, threshold: f64) -> bool {
        value < threshold
    }

    fn on_value_within(&self, value: f64, lower: f64, upper: f64) -> bool {
        lower <= value && value <= upper
    }

    fn on_value_outside(&self, value: f64, lower: f64, upper: f64) -> bool {
        value < lower || value > upper
    }

    fn issue(
        &self,
        spirit_pid: u32,
        scope: Scope,
        ttl_secs: u32,
        posture_snapshot_hash: [u8; 32],
        intent_class: IntentClass,
    ) -> Result<CapabilityToken, CapError> {
        self.issue_with_mediation(
            spirit_pid,
            scope,
            ttl_secs,
            posture_snapshot_hash,
            intent_class,
        )
    }

    fn verify(
        &self,
        token: &CapabilityToken,
        current_posture_hash: [u8; 32],
        current_sandbox: SandboxTier,
    ) -> Result<(), CapError> {
        self.verify_and_audit(token, current_posture_hash, current_sandbox)
    }

    fn revoke(&self, token_id: TokenId) -> Result<(), CapError> {
        self.tokens
            .revoke(token_id, cap_tokens::RevokeReason::Operator)
    }

    fn record_invocation(
        &self,
        token: &CapabilityToken,
        intent: String,
        payload: &[u8],
    ) -> Result<(), CapError> {
        if let Err(error) = self.audit.try_send(cap_audit::CapAuditEvent::Invocation {
            token_id: token.token_id,
            spirit_pid: token.spirit_pid,
            capability_token_bytes: token.token_id.0.to_vec(),
            intent,
            payload: payload.to_vec(),
        }) {
            cap_audit::record_send_error(cap_audit::AuditDropSite::Invocation, &error);
            return Err(CapError::AuditSinkUnavailable);
        }
        Ok(())
    }
}

impl CapabilityRegistryAdapter {
    /// Story 5.1 — revoke all capability tokens for a given spirit_pid.
    /// Called by `SpiritSchedulerAdapter::unload` during graceful teardown.
    pub fn revoke_all_for_pid(&self, spirit_pid: u32) -> usize {
        self.tokens.revoke_all(spirit_pid)
    }

    /// Story 8.12 AC2 / FR52 — revoke the `Scope::CliSubprocessSpawn` cap-token
    /// for an exited CLI subprocess with `RevokeReason::CliSubprocessExit`. The
    /// audit row links the cap-token id to the `FrameKind::CapabilityInvocation`
    /// exit record (the bridge journals that row; this revokes the grant). Unlike
    /// the generic `revoke` (which records `RevokeReason::Operator`), this
    /// preserves the exit-cause provenance in the cap-audit stream.
    pub fn revoke_cli_subprocess_exit(
        &self,
        token_id: TokenId,
        spirit_pid: u32,
        exit_code: Option<i32>,
    ) -> Result<(), CapError> {
        self.tokens.revoke(
            token_id,
            cap_tokens::RevokeReason::CliSubprocessExit {
                spirit_pid,
                exit_code,
            },
        )
    }

    /// Story 6.4 — return `true` if the spirit holds at least one active
    /// (non-revoked, non-expired) token. Used by ScheduleWatchdog for the
    /// principal-revocability gate.
    pub fn has_active_tokens_for_pid(&self, spirit_pid: u32) -> bool {
        self.tokens.has_active_tokens_for_spirit(spirit_pid)
    }

    #[cfg(any(test, feature = "test-introspection"))]
    pub fn list_active_tokens(&self) -> Vec<TokenId> {
        self.tokens.list_active()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::security::crypto::tests::MockCryptoProvider;

    fn test_adapter_with_audit() -> (
        CapabilityRegistryAdapter,
        tokio::sync::mpsc::Receiver<cap_audit::CapAuditEvent>,
    ) {
        let crypto: Arc<dyn CryptoProvider> = Arc::new(MockCryptoProvider);
        let signing_key = cap_tokens::Ed25519SigningKey::new([0u8; 32]);
        let policy = PolicyTable::new();
        // Register Spirit 7 in the policy table so evaluate() doesn't deny it
        {
            let mut inner = cap_policy::PolicyTableInner::default();
            inner.manifest_scopes.insert(
                7,
                cap_policy::ManifestCapabilityScope {
                    scopes: vec![Scope::FsRead {
                        subtree: "/tmp".into(),
                    }],
                    declared_tier: SandboxTier(0),
                    trust_tier: cap_policy::decision::TrustTier::Verified,
                },
            );
            policy.update(inner);
        }
        let (audit_tx, audit_rx) = cap_audit::channel();
        let quota = CapQuotaTracker::new();
        let working_memory = Arc::new(WorkingMemoryStore::new());
        let telemetry = Arc::new(TelemetryStreamAdapter::default());
        (
            CapabilityRegistryAdapter::new(
                crypto,
                signing_key,
                0xDEAD_BEEF,
                Arc::new(policy),
                audit_tx,
                quota,
                working_memory,
                telemetry,
            ),
            audit_rx,
        )
    }

    fn test_adapter() -> CapabilityRegistryAdapter {
        let (adapter, mut audit_rx) = test_adapter_with_audit();
        std::thread::spawn(move || while audit_rx.blocking_recv().is_some() {});
        adapter
    }

    #[test]
    fn adapter_issue_and_verify() {
        cap_tokens::init_monotonic_base();
        let adapter = test_adapter();
        let posture = [1u8; 32];
        let token = adapter
            .issue(
                7,
                Scope::FsRead {
                    subtree: "/tmp".into(),
                },
                60,
                posture,
                IntentClass::Standard,
            )
            .unwrap();
        assert_eq!(token.spirit_pid, 7);
        assert!(adapter.verify(&token, posture, SandboxTier(2)).is_ok());
    }

    #[test]
    fn adapter_on_value_predicates() {
        let adapter = test_adapter();
        assert!(adapter.on_value_above(5.0, 3.0));
        assert!(!adapter.on_value_above(2.0, 3.0));
        assert!(adapter.on_value_below(2.0, 3.0));
        assert!(adapter.on_value_within(2.0, 1.0, 3.0));
        assert!(!adapter.on_value_outside(2.0, 1.0, 3.0));
    }

    #[test]
    fn narrowed_policy_refuses_unentitled_tokens_until_matching_restore() {
        cap_tokens::init_monotonic_base();
        let (adapter, mut audit) = test_adapter_with_audit();
        let posture = [0u8; 32];
        let scope = |subtree: &str| Scope::FsRead {
            subtree: subtree.into(),
        };
        let mint = |scope| {
            adapter
                .issue(7, scope, 60, posture, IntentClass::Standard)
                .unwrap()
        };
        let removed = mint(scope("/tmp/sibling"));
        let kept = mint(scope("/tmp/kept/child"));
        let implicit = mint(Scope::SelfTelemetryRead);
        let verify = |token| {
            (
                adapter.verify_and_audit(token, posture, SandboxTier(0)),
                adapter.recheck(token),
            )
        };
        let accepted = (Ok(()), Ok(()));
        assert_eq!(verify(&removed), accepted);
        assert_eq!(verify(&kept), accepted);
        assert_eq!(verify(&implicit), accepted);
        while audit.try_recv().is_ok() {}

        let install = adapter
            .install_successor_scopes(7, &[scope("/tmp/kept")])
            .unwrap()
            .expect("narrowing changes the set");
        assert_eq!(
            verify(&removed),
            (Err(CapError::Revoked), Err(CapError::Revoked))
        );
        assert_eq!(verify(&kept), accepted);
        assert_eq!(verify(&implicit), accepted);
        let mut verification = Vec::new();
        while let Ok(event) = audit.try_recv() {
            if let cap_audit::CapAuditEvent::Verify {
                token_id,
                spirit_pid,
                outcome,
            } = event
            {
                assert_eq!(spirit_pid, 7);
                verification.push((token_id, outcome));
            }
        }
        assert_eq!(
            verification,
            [
                (removed.token_id, VerifyOutcome::Revoked),
                (kept.token_id, VerifyOutcome::Ok),
                (implicit.token_id, VerifyOutcome::Ok),
            ],
            "verify records the mediated decision once; recheck stays silent"
        );

        assert!(adapter.restore_predecessor_scopes(7, &install));
        assert_eq!(verify(&removed), accepted);
        assert_eq!(verify(&kept), accepted);
        assert_eq!(verify(&implicit), accepted);
    }
}
