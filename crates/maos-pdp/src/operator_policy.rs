#![forbid(unsafe_code)]

//! Operator policy namespace (Story 24.1, D-24-1-03 A).
//!
//! A SEPARATE Cedar evaluation entry for operator requests, deliberately not the
//! [`CedarPolicyAdapter`](crate::CedarPolicyAdapter) `Spirit` x capability request:
//!
//! - principal: `Operator::Actor::"<OperatorPrincipal::key()>"` (tagged, unambiguous key);
//! - action:    `Operator::Action::"<canonical action key>"`;
//! - resource:  `Operator::Resource::"<kind>:<canonical target id>"`;
//! - context:   `actor_kind` (`human_sso`/`single_bearer`/`policy_rule`), `resource_kind`, and
//!   `attributes` (the verified, allowlisted SSO attributes; empty for other actors).
//!
//! The policy set is its own, explicitly provisioned [`OperatorPolicy::load_policy`]: a Spirit
//! policy never reaches an operator request and no policy loaded is `Unavailable`, never a
//! permit or a silent deny. No matching `permit` is `Deny`. Validity (`exp`/`nbf`/`iat`) is not
//! a policy attribute and is never put in the context.
//!
//! Every evaluation is a real Cedar `is_authorized` call behind a panic firewall; a panic,
//! a poisoned lock or an unbuildable request is `Unavailable` (fail closed).

use std::sync::RwLock;

use cedar_policy::{
    Authorizer, Context, Decision, Entities, EntityId, EntityTypeName, EntityUid, PolicySet,
    Request, RestrictedExpression,
};
use maos_domain::ports::{OperatorPrincipal, PolicyDecisionError};

/// What the policy engine decided for one operator request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperatorVerdict {
    /// A `permit` matched and no `forbid` did.
    Permit,
    /// No matching permit, or a `forbid` matched.
    Deny,
    /// No valid policy is loaded or the engine could not evaluate: fail closed, distinct from a
    /// denial so the caller can answer 503 rather than 403.
    Unavailable,
}

/// The canonical, already-encoded coordinates of one operator request. Built by the caller from
/// its canonical action/target (see `maos-control`); this crate never parses them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OperatorPolicyQuery<'a> {
    /// Stable action key, e.g. `spirit.pause`.
    pub action: &'a str,
    /// Target kind, `[a-z_]+` (no `:`), e.g. `halt`.
    pub resource_kind: &'a str,
    /// Encoded target id within that kind, e.g. `(spirit-a,h1)`.
    pub resource_id: &'a str,
}

/// Out-of-kernel Cedar evaluation for the operator namespace.
pub struct OperatorPolicy {
    authorizer: Authorizer,
    policy: RwLock<Option<PolicySet>>,
}

impl OperatorPolicy {
    /// No policy loaded: every evaluation is [`OperatorVerdict::Unavailable`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            authorizer: Authorizer::new(),
            policy: RwLock::new(None),
        }
    }

    /// Construct and immediately load `policy_text`.
    ///
    /// # Errors
    /// [`PolicyDecisionError::InvalidPolicy`] when the text is not a valid Cedar policy set.
    pub fn with_policy(policy_text: &str) -> Result<Self, PolicyDecisionError> {
        let policy = Self::new();
        policy.load_policy(policy_text)?;
        Ok(policy)
    }

    /// Replace the provisioned operator policy. A malformed text leaves the previous policy (or
    /// none) untouched.
    ///
    /// # Errors
    /// [`PolicyDecisionError::InvalidPolicy`] on a parse failure,
    /// [`PolicyDecisionError::Transport`] on a poisoned lock.
    pub fn load_policy(&self, policy_text: &str) -> Result<(), PolicyDecisionError> {
        let policies = policy_text
            .parse::<PolicySet>()
            .map_err(|error| PolicyDecisionError::InvalidPolicy(error.to_string()))?;
        crate::policy_guard::check(&policies)
            .map_err(|refusal| PolicyDecisionError::InvalidPolicy(refusal.to_string()))?;
        let mut guard = self.policy.write().map_err(|error| {
            PolicyDecisionError::Transport(format!("policy lock poisoned: {error}"))
        })?;
        *guard = Some(policies);
        Ok(())
    }

    /// Whether a policy is loaded.
    #[must_use]
    pub fn is_provisioned(&self) -> bool {
        self.policy.read().map(|g| g.is_some()).unwrap_or(false)
    }

    /// Evaluate one request. Never panics; never returns `Permit` without a real engine permit.
    #[must_use]
    pub fn evaluate(
        &self,
        principal: &OperatorPrincipal,
        query: &OperatorPolicyQuery<'_>,
    ) -> OperatorVerdict {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.evaluate_real(principal, query)
        }));
        outcome.unwrap_or(OperatorVerdict::Unavailable)
    }

    fn evaluate_real(
        &self,
        principal: &OperatorPrincipal,
        query: &OperatorPolicyQuery<'_>,
    ) -> OperatorVerdict {
        let Ok(guard) = self.policy.read() else {
            return OperatorVerdict::Unavailable;
        };
        let Some(policies) = guard.as_ref() else {
            return OperatorVerdict::Unavailable;
        };
        // A kind with a `:` or other free text would let two (kind, id) pairs share one resource
        // entity id; the canonical kinds are lowercase words, anything else is refused.
        if query.resource_kind.is_empty()
            || !query
                .resource_kind
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
        {
            return OperatorVerdict::Deny;
        }
        let Some(request) = Self::build_request(principal, query) else {
            return OperatorVerdict::Unavailable;
        };
        let response = self
            .authorizer
            .is_authorized(&request, policies, &Entities::empty());
        // Cedar skips a policy that errors (a missing attribute, a type error) and still
        // answers from the rest: an erroring `forbid` beside a matching `permit` would be a
        // silent Allow. Any evaluation error means the policy set was not fully evaluated.
        if response.diagnostics().errors().next().is_some() {
            return OperatorVerdict::Unavailable;
        }
        match response.decision() {
            Decision::Allow => OperatorVerdict::Permit,
            Decision::Deny => OperatorVerdict::Deny,
        }
    }

    fn build_request(
        principal: &OperatorPrincipal,
        query: &OperatorPolicyQuery<'_>,
    ) -> Option<Request> {
        let uid = |type_name: &str, id: &str| -> Option<EntityUid> {
            Some(EntityUid::from_type_name_and_id(
                type_name.parse::<EntityTypeName>().ok()?,
                EntityId::new(id),
            ))
        };
        let principal_uid = uid("Operator::Actor", &principal.key())?;
        let action_uid = uid("Operator::Action", query.action)?;
        let resource_uid = uid(
            "Operator::Resource",
            &format!("{}:{}", query.resource_kind, query.resource_id),
        )?;
        let attributes =
            RestrictedExpression::new_record(principal.attributes().into_iter().flatten().map(
                |(key, value)| (key.clone(), RestrictedExpression::new_string(value.clone())),
            ))
            .ok()?;
        let context = Context::from_pairs([
            (
                "actor_kind".to_owned(),
                RestrictedExpression::new_string(principal.kind().as_str().to_owned()),
            ),
            (
                "resource_kind".to_owned(),
                RestrictedExpression::new_string(query.resource_kind.to_owned()),
            ),
            ("attributes".to_owned(), attributes),
        ])
        .ok()?;
        Request::new(principal_uid, action_uid, resource_uid, context, None).ok()
    }
}

impl Default for OperatorPolicy {
    fn default() -> Self {
        Self::new()
    }
}
