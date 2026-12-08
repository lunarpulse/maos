//! Story 24.5 (D-24-5-01 A, D-24-5-02 A) — the receiving Host's check of a delegated collective
//! digest read and its governed issuance with a per-Spirit, per-operator policy subject.
//!
//! The pinned sending Host is the delegation authority for this one operation. The receiver
//! never sees an assertion: it verifies, at its OWN trusted clock and before any policy
//! evaluation, mint or admission, that the attestation names this Host as audience, this
//! operation and scope, the same request id and the authenticated sender as issuer, and that
//! `issued_at <= now < expires_at` with a lifetime of at most
//! [`crate::collective_digest_producer::DELEGATION_MAX_LIFETIME_SECS`]. The deadline the sender
//! attested is the only expiry on the wire: the sender clamped it to the operator assertion's
//! own expiry, and this side does not reconstruct validity from anything else.
//!
//! Policy then sees the namespaced collective subject and `context.operator` (see
//! [`maos_domain::ports::CollectiveDecision`]); the kernel mint stays with the local control
//! Spirit.

use maos_cohort::DigestDelegation;
use maos_domain::invariants::i1::{CapabilityToken, IntentClass, Scope};
use maos_domain::ports::{CollectiveDecision, CollectiveSubject};
use maos_kernel_core::api::CapabilityRegistryAdapter;

use crate::collective_digest_producer::{UnixClock, DELEGATION_MAX_LIFETIME_SECS};
use crate::enterprise_identity::EnterpriseRuntime;
use crate::enterprise_pdp_runtime::EnterprisePdpRuntime;
use crate::worker_spawn::issue_enterprise_governed_collective_capability_no_wait;

/// Why a receiver refused a delegation. Stable codes only; never a value from the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DelegationRefusal {
    Missing,
    WrongIssuer,
    WrongAudience,
    WrongOperation,
    WrongScope,
    WrongRequest,
    ClockUnavailable,
    NotYetValid,
    IssuedInFuture,
    Expired,
    ExcessiveLifetime,
    Unrepresentable,
}

impl DelegationRefusal {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Missing => "delegation_missing",
            Self::WrongIssuer => "delegation_wrong_issuer",
            Self::WrongAudience => "delegation_wrong_audience",
            Self::WrongOperation => "delegation_wrong_operation",
            Self::WrongScope => "delegation_wrong_scope",
            Self::WrongRequest => "delegation_wrong_request",
            Self::ClockUnavailable => "delegation_clock_unavailable",
            Self::NotYetValid => "delegation_not_yet_valid",
            Self::IssuedInFuture => "delegation_issued_in_future",
            Self::Expired => "delegation_expired",
            Self::ExcessiveLifetime => "delegation_excessive_lifetime",
            Self::Unrepresentable => "delegation_unrepresentable",
        }
    }
}

/// The receiving Host's delegation verifier: its own Host id and its trusted clock.
pub struct DelegationVerifier {
    local_host: String,
    clock: UnixClock,
}

impl DelegationVerifier {
    #[must_use]
    pub fn new(local_host: &str, clock: UnixClock) -> Self {
        Self {
            local_host: local_host.to_owned(),
            clock,
        }
    }

    /// Verify one delegation against the AUTHENTICATED `requester` and the request id, and
    /// project it to the typed policy input. Runs before any policy evaluation or mint.
    ///
    /// # Errors
    /// The first failing [`DelegationRefusal`].
    pub fn verify(
        &self,
        requester: &str,
        request_id: &str,
        delegation: Option<&DigestDelegation>,
    ) -> Result<CollectiveDecision, DelegationRefusal> {
        let delegation = delegation.ok_or(DelegationRefusal::Missing)?;
        if delegation.issuer_host != requester {
            return Err(DelegationRefusal::WrongIssuer);
        }
        if delegation.audience_host != self.local_host {
            return Err(DelegationRefusal::WrongAudience);
        }
        if delegation.operation != maos_a2a_core::COHORT_INTENT_DIGEST_READ {
            return Err(DelegationRefusal::WrongOperation);
        }
        if delegation.scope != maos_cohort::DIGEST_DAILY_SCOPE {
            return Err(DelegationRefusal::WrongScope);
        }
        if delegation.request_id != request_id {
            return Err(DelegationRefusal::WrongRequest);
        }
        let now = (self.clock)().ok_or(DelegationRefusal::ClockUnavailable)?;
        if delegation.expires_at <= delegation.issued_at
            || delegation.expires_at - delegation.issued_at > DELEGATION_MAX_LIFETIME_SECS
        {
            return Err(DelegationRefusal::ExcessiveLifetime);
        }
        if delegation.issued_at > now {
            return Err(DelegationRefusal::IssuedInFuture);
        }
        if delegation.not_before.is_some_and(|nbf| nbf > now) {
            return Err(DelegationRefusal::NotYetValid);
        }
        if now >= delegation.expires_at {
            return Err(DelegationRefusal::Expired);
        }
        let subject = CollectiveSubject::new(
            &delegation.issuer_host,
            &delegation.incarnation,
            &delegation.spirit,
        )
        .map_err(|_| DelegationRefusal::Unrepresentable)?;
        CollectiveDecision::new(
            subject,
            &delegation.operator.issuer,
            &delegation.operator.subject,
            &delegation.operator.attributes,
        )
        .map_err(|_| DelegationRefusal::Unrepresentable)
    }
}

/// One governed collective read: the delegation is verified, then the issuance runs the
/// production chain (non-waiting SSO, PDP for the collective subject and operator context,
/// kernel mint for the LOCAL `mint_pid`, identity persistence).
///
/// # Errors
/// A generic refusal text; the NACK carries a stable code, never a request value.
#[allow(clippy::too_many_arguments)]
pub fn admit_and_mint(
    verifier: &DelegationVerifier,
    capability: &CapabilityRegistryAdapter,
    enterprise_runtime: Option<&EnterpriseRuntime>,
    enterprise_pdp_runtime: Option<&EnterprisePdpRuntime>,
    mint_pid: u32,
    requester: &str,
    request_id: &str,
    delegation: Option<&DigestDelegation>,
    ttl_secs: u32,
) -> Result<(CapabilityToken, CollectiveDecision), String> {
    let decision = verifier
        .verify(requester, request_id, delegation)
        .map_err(|refusal| format!("collective read refused: {}", refusal.code()))?;
    let token = issue_enterprise_governed_collective_capability_no_wait(
        capability,
        enterprise_runtime,
        enterprise_pdp_runtime,
        mint_pid,
        &decision,
        Scope::LoomRead,
        ttl_secs,
        [0u8; 32],
        IntentClass::Standard,
    )?;
    Ok((token, decision))
}
