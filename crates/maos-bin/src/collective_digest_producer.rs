//! Story 24.5 (D-24-5-01 A) — the Host-owned producer of a delegated collective digest read.
//!
//! The operator door authenticates and authorizes one operator, resolves one live admitted
//! Spirit and calls [`CollectiveDigestProducer`]. The producer, never the caller, builds the
//! attestation the receiving Host will trust: this Host as issuer, the Spirit and its
//! boot/admission incarnation, the verified operator's identity and policy-visible attributes,
//! the exact target Host, operation, scope and request id, and an exclusive deadline at most
//! [`DELEGATION_MAX_LIFETIME_SECS`] away and never past the operator assertion's own expiry.
//! No assertion, bearer or token is transmitted.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use maos_a2a_core::COHORT_INTENT_DIGEST_READ;
use maos_cohort::{
    CohortDigestDistributor, CohortError, DelegatedOperator, DigestDelegation, DIGEST_DAILY_SCOPE,
};
use maos_control::OperatorOutcome;
use maos_domain::ports::{
    capped_delegation_deadline, verify_delegated_validity, CollectiveDecision, CollectiveSubject,
    DelegatedValidityError, DelegationBinding, OperatorPrincipal, UtcNumericDate,
};
use maos_spirit_abi::identity::HostId;

use crate::collective_read_port::CollectiveDigestReadPort;

/// The longest a delegation lives (the existing governed read lifetime).
pub const DELEGATION_MAX_LIFETIME_SECS: u64 = maos_cohort::DELEGATION_MAX_LIFETIME_SECS;

/// Seconds since the Unix epoch from a trusted clock; `None` when the clock is unknown, which
/// every consumer treats as a refusal.
pub type UnixClock = Arc<dyn Fn() -> Option<u64> + Send + Sync>;

/// The host's wall clock.
#[must_use]
pub fn system_clock() -> UnixClock {
    Arc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|elapsed| elapsed.as_secs())
    })
}

/// Why the producer shipped nothing. No variant carries caller-supplied text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProducerRefusal {
    /// The operator is not a verified person with verifier-owned validity.
    NoDelegatedAuthority,
    /// The operator's assertion is expired, not yet valid or otherwise outside its window.
    OperatorWindow(DelegatedValidityError),
    ClockUnavailable,
    /// The spirit/target ids or the operator attributes do not fit the delegation contract.
    Unrepresentable,
    /// The distributor refused or the target answered a refusal; the target did NOT admit it.
    Distribution(String),
    /// The request was sent but no verdict was decoded (a failure after the send): whether the
    /// target admitted it is unknown. Carries the request id; the correlation is kept for a
    /// possible reply and a blind retry would ask again.
    AdmissionUnknown(String),
}

impl ProducerRefusal {
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoDelegatedAuthority => "operator_not_delegable",
            Self::OperatorWindow(_) => "operator_assertion_not_current",
            Self::ClockUnavailable => "clock_unavailable",
            Self::Unrepresentable => "delegation_unrepresentable",
            Self::Distribution(_) => "collective_read_not_delivered",
            Self::AdmissionUnknown(_) => "collective_read_admission_unknown",
        }
    }
}

/// The Host's producer: one per daemon, bound to its digest distributor and its identity.
pub struct CollectiveDigestProducer {
    distributor: Arc<CohortDigestDistributor>,
    local_host: String,
    boot_nonce: u64,
    clock: UnixClock,
}

impl CollectiveDigestProducer {
    /// `boot_nonce` is this boot's incarnation value: a Spirit PID reused after a restart is
    /// a different incarnation, hence a different policy subject.
    #[must_use]
    pub fn new(
        distributor: Arc<CohortDigestDistributor>,
        local_host: &HostId,
        boot_nonce: u64,
        clock: UnixClock,
    ) -> Self {
        Self {
            distributor,
            local_host: local_host.as_str().to_owned(),
            boot_nonce,
            clock,
        }
    }

    /// Request the consented daily digest of `target` for the admitted Spirit `spirit_id`
    /// (kernel PID `spirit_pid`) on behalf of `operator`. Returns the request id.
    ///
    /// # Errors
    /// A typed [`ProducerRefusal`]; nothing is shipped unless the distributor reports success.
    pub async fn issue(
        &self,
        spirit_id: &str,
        spirit_pid: u32,
        target: &str,
        operator: &OperatorPrincipal,
    ) -> Result<String, ProducerRefusal> {
        let validity = operator
            .validity()
            .ok_or(ProducerRefusal::NoDelegatedAuthority)?;
        let (Some(issuer), Some(subject)) = (operator.issuer(), operator.subject()) else {
            return Err(ProducerRefusal::NoDelegatedAuthority);
        };
        let now = (self.clock)().ok_or(ProducerRefusal::ClockUnavailable)?;
        let date = |secs: u64| {
            UtcNumericDate::from_secs(secs).map_err(|_| ProducerRefusal::Unrepresentable)
        };
        let proposed = date(now.saturating_add(DELEGATION_MAX_LIFETIME_SECS))?;
        let deadline = capped_delegation_deadline(validity, proposed);
        verify_delegated_validity(
            operator,
            &DelegationBinding {
                recipient: target.to_owned(),
                expires_at: Some(deadline),
            },
            target,
            date(now)?,
        )
        .map_err(ProducerRefusal::OperatorWindow)?;

        let attributes: BTreeMap<String, String> = operator
            .attributes()
            .map(|attributes| {
                attributes
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let incarnation = format!("{:016x}:{spirit_pid}", self.boot_nonce);
        // The receiver builds its policy input from exactly these components; refusing here
        // what it would refuse there keeps an unrepresentable read off the wire.
        let subject_id = CollectiveSubject::new(&self.local_host, &incarnation, spirit_id)
            .map_err(|_| ProducerRefusal::Unrepresentable)?;
        CollectiveDecision::new(subject_id, issuer, subject, &attributes)
            .map_err(|_| ProducerRefusal::Unrepresentable)?;

        let (issuer, subject) = (issuer.to_owned(), subject.to_owned());
        let not_before = validity.not_before().map(UtcNumericDate::secs);
        let local_host = self.local_host.clone();
        let (spirit, target_owned) = (spirit_id.to_owned(), target.to_owned());
        self.distributor
            .request_read_delegated(
                &HostId(target.to_owned()),
                DIGEST_DAILY_SCOPE,
                move |request_id| {
                    Ok(DigestDelegation {
                        issuer_host: local_host,
                        incarnation,
                        spirit,
                        audience_host: target_owned,
                        operation: COHORT_INTENT_DIGEST_READ.to_owned(),
                        scope: DIGEST_DAILY_SCOPE.to_owned(),
                        request_id: request_id.to_owned(),
                        issued_at: now,
                        not_before,
                        expires_at: deadline.secs(),
                        operator: DelegatedOperator {
                            issuer,
                            subject,
                            attributes,
                        },
                    })
                },
            )
            .await
            .map_err(|error: CohortError| match error {
                CohortError::EDigestAdmissionUnknown(request_id) => {
                    ProducerRefusal::AdmissionUnknown(request_id)
                }
                other => ProducerRefusal::Distribution(other.to_string()),
            })
    }
}

impl CollectiveDigestReadPort for CollectiveDigestProducer {
    fn request<'a>(
        &'a self,
        spirit_id: &'a str,
        spirit_pid: u32,
        target: &'a str,
        operator: &'a OperatorPrincipal,
    ) -> Pin<Box<dyn Future<Output = OperatorOutcome> + Send + 'a>> {
        Box::pin(async move {
            match self.issue(spirit_id, spirit_pid, target, operator).await {
                Ok(request_id) => OperatorOutcome::Completed(serde_json::json!({
                    "target": target,
                    "spirit": spirit_id,
                    "request_id": request_id,
                })),
                Err(ProducerRefusal::AdmissionUnknown(request_id)) => OperatorOutcome::Failed {
                    code: ProducerRefusal::AdmissionUnknown(String::new())
                        .code()
                        .into(),
                    detail: format!(
                        "request {request_id} was sent for spirit '{spirit_id}' but no verdict \
                         was received: whether the target admitted it is unknown; do not retry \
                         blindly"
                    ),
                },
                Err(refusal @ ProducerRefusal::Distribution(_)) => OperatorOutcome::Failed {
                    code: refusal.code().into(),
                    detail: "the target did not admit the request".to_owned(),
                },
                Err(refusal) => OperatorOutcome::Conflict {
                    code: refusal.code().into(),
                    detail: refusal.code().to_owned(),
                },
            }
        })
    }
}
