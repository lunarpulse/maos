//! Counterexample replay through the REAL evaluator.
//!
//! A solver model is a request in the symbolic world: any string may be a principal id, and the
//! context strings are unrelated to the entity ids. The runtime never builds such a request:
//! `OperatorPolicy::evaluate` derives the principal key and the actor kind from one
//! `OperatorPrincipal`, and the resource id and kind from one `(kind, id)` pair, and refuses a
//! kind that is not a lowercase word. So a model is first turned into the nearest request the
//! runtime can build (`realize`), then run through `maos_pdp::OperatorPolicy` itself. A
//! counterexample is reported only when the real evaluator, on the realized request, shows the
//! violation. A model that cannot be realized or is not reproduced is never printed: it is
//! `inconclusive`.
//!
//! Why the realization is sound for a reported counterexample: what is printed is the request
//! the real evaluator ran, and the real evaluator's verdict on it, not the solver's claim.

use cedar_policy::{EvalResult, Request};
use maos_domain::ports::{
    ActorProjection, AuthenticatedPrincipal, BearerAdmission, OperatorPrincipal, TrustedRuleLoader,
    UtcNumericDate, VerifiedOperatorValidity,
};
use maos_pdp::{OperatorPolicy, OperatorPolicyQuery, OperatorVerdict};

use crate::report::RequestValues;

/// A request the runtime can build.
pub struct Realized {
    principal: OperatorPrincipal,
    action: String,
    resource_kind: String,
    resource_id: String,
}

/// An issuer no real IdP uses (`.invalid` is reserved), for a model whose principal id is not a
/// key the runtime produces and whose actor kind is `human_sso`.
const REPRESENTATIVE_ISSUER: &str = "https://policy-check.invalid";
const REPRESENTATIVE_SUBJECT: &str = "representative";
/// The kind used when the model's own context kind is not a word the runtime can produce. A
/// policy compares the kind only with literals, so any kind that is not named by one stands
/// for it; if the policy does name an unbuildable literal the real evaluator will not
/// reproduce the model and the result is `inconclusive`, not a counterexample.
const FALLBACK_KIND: &str = "spirit";

fn human(issuer: &str, subject: &str) -> Option<OperatorPrincipal> {
    let validity = VerifiedOperatorValidity::from_verified_claims(
        issuer,
        "policy-check",
        subject,
        None,
        None,
        UtcNumericDate::from_secs(4_000_000_000).ok()?,
    )
    .ok()?;
    let verified = AuthenticatedPrincipal {
        subject: subject.to_owned(),
        issuer: issuer.to_owned(),
        audience: "policy-check".to_owned(),
        attributes: std::collections::HashMap::new(),
        validity: Some(validity),
    };
    // An empty allowlist, as the Host builds every operator principal.
    OperatorPrincipal::human_sso(&verified, &[]).ok()
}

fn bearer() -> OperatorPrincipal {
    // Not an admission: this builds the request value the replay asks the evaluator about.
    OperatorPrincipal::single_bearer(BearerAdmission::after_constant_time_match())
}

fn rule(rule_id: &str) -> Option<OperatorPrincipal> {
    TrustedRuleLoader::installed()
        .admit_rule(rule_id)
        .ok()
        .map(OperatorPrincipal::policy_rule)
}

fn principal_from(id: &str, actor_kind: Option<&str>) -> Option<OperatorPrincipal> {
    match ActorProjection::from_actor_column(id) {
        ActorProjection::HumanSso { issuer, subject } => human(&issuer, &subject),
        ActorProjection::SingleBearer => Some(bearer()),
        ActorProjection::PolicyRule { rule_id } => rule(&rule_id),
        // The id is not a key the runtime produces, so a policy can only treat it as "some
        // actor": it is compared with literals and nothing else. Any actor of the model's kind
        // that is not named by a literal stands for it; a model whose kind is no actor kind
        // either gets the human representative. A policy that depends on the difference makes
        // the real evaluator disagree, and the result is `inconclusive`.
        ActorProjection::Legacy => match actor_kind {
            Some("single_bearer") => Some(bearer()),
            Some("policy_rule") => rule("representative"),
            _ => human(REPRESENTATIVE_ISSUER, REPRESENTATIVE_SUBJECT),
        },
    }
}

fn is_runtime_kind(kind: &str) -> bool {
    !kind.is_empty() && kind.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

fn context_string(request: &Request, key: &str) -> Option<String> {
    match request.context()?.get(key)? {
        EvalResult::String(value) => Some(value),
        _ => None,
    }
}

/// The nearest request the runtime can build for the solver's model, or `None` when the model
/// names no action, principal or resource.
#[must_use]
pub fn realize(model: &Request) -> Option<Realized> {
    let action = model.action()?.id().unescaped().to_owned();
    let principal = principal_from(
        model.principal()?.id().unescaped(),
        context_string(model, "actor_kind").as_deref(),
    )?;
    let resource = model.resource()?.id().unescaped().to_owned();
    let context_kind = context_string(model, "resource_kind");
    let (resource_kind, resource_id) = match resource.split_once(':') {
        Some((kind, id)) if is_runtime_kind(kind) => (kind.to_owned(), id.to_owned()),
        _ => match context_kind {
            Some(kind) if is_runtime_kind(&kind) => (kind, resource),
            _ => (FALLBACK_KIND.to_owned(), resource),
        },
    };
    Some(Realized {
        principal,
        action,
        resource_kind,
        resource_id,
    })
}

impl Realized {
    /// The verdict of the real `OperatorPolicy` loaded with `policy_text` on this request.
    /// A policy that does not load is `Unavailable`, the runtime's answer for no valid policy.
    #[must_use]
    pub fn verdict(&self, policy_text: &str) -> OperatorVerdict {
        match OperatorPolicy::with_policy(policy_text) {
            Ok(policy) => policy.evaluate(
                &self.principal,
                &OperatorPolicyQuery {
                    action: &self.action,
                    resource_kind: &self.resource_kind,
                    resource_id: &self.resource_id,
                },
            ),
            Err(_) => OperatorVerdict::Unavailable,
        }
    }

    /// The request values for the report.
    #[must_use]
    pub fn values(&self) -> RequestValues {
        RequestValues {
            actor_kind: self.principal.kind().as_str().to_owned(),
            principal: self.principal.key(),
            action: self.action.clone(),
            resource_kind: self.resource_kind.clone(),
            resource_id: self.resource_id.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cedar_policy::{Context, EntityId, EntityTypeName, EntityUid, RestrictedExpression};

    fn uid(type_name: &str, id: &str) -> EntityUid {
        EntityUid::from_type_name_and_id(
            type_name.parse::<EntityTypeName>().expect("type"),
            EntityId::new(id),
        )
    }

    fn model(
        principal: &str,
        action: &str,
        resource: &str,
        actor_kind: &str,
        kind: &str,
    ) -> Request {
        let context = Context::from_pairs([
            (
                "actor_kind".to_owned(),
                RestrictedExpression::new_string(actor_kind.to_owned()),
            ),
            (
                "resource_kind".to_owned(),
                RestrictedExpression::new_string(kind.to_owned()),
            ),
            (
                "attributes".to_owned(),
                RestrictedExpression::new_record([]).expect("record"),
            ),
        ])
        .expect("context");
        Request::new(
            uid("Operator::Actor", principal),
            uid("Operator::Action", action),
            uid("Operator::Resource", resource),
            context,
            None,
        )
        .expect("request")
    }

    #[test]
    fn a_runtime_key_and_a_kind_prefixed_resource_realize_exactly() {
        let key = bearer().key();
        let realized = realize(&model(
            &key,
            "approval.approve",
            "approval:ap-1",
            "single_bearer",
            "approval",
        ))
        .expect("realized");
        let values = realized.values();
        assert_eq!(values.principal, key);
        assert_eq!(values.resource_kind, "approval");
        assert_eq!(values.resource_id, "ap-1");
        assert_eq!(values.actor_kind, "single_bearer");
    }

    #[test]
    fn a_principal_id_no_runtime_produces_takes_the_models_actor_kind() {
        let realized =
            realize(&model("zzz", "spirit.pause", "x", "policy_rule", "spirit")).expect("realized");
        assert_eq!(realized.values().actor_kind, "policy_rule");
        // The resource id has no `kind:` prefix, so the context kind is used.
        assert_eq!(realized.values().resource_kind, "spirit");
        assert_eq!(realized.values().resource_id, "x");
        let unnamed =
            realize(&model("zzz", "spirit.pause", "x", "nobody", "spirit")).expect("realized");
        assert_eq!(unnamed.values().actor_kind, "human_sso");
        // A context kind the runtime cannot produce falls back to a buildable one.
        let odd = realize(&model(
            "zzz",
            "spirit.pause",
            "x",
            "policy_rule",
            "Not A Kind",
        ))
        .expect("realized");
        assert_eq!(odd.values().resource_kind, FALLBACK_KIND);
    }

    #[test]
    fn the_real_evaluator_decides_the_realized_request() {
        let key = bearer().key();
        let realized = realize(&model(
            &key,
            "spirit.pause",
            "spirit:a",
            "single_bearer",
            "spirit",
        ))
        .expect("realized");
        let permit = format!("permit(principal == Operator::Actor::\"{key}\", action, resource);");
        assert_eq!(realized.verdict(&permit), OperatorVerdict::Permit);
        assert_eq!(realized.verdict(""), OperatorVerdict::Deny);
        assert_eq!(realized.verdict("not cedar"), OperatorVerdict::Unavailable);
        // A policy that needs a kind the runtime never builds is not reproduced: the realized
        // request carries a buildable kind, so the real evaluator denies.
        let upper = realize(&model(
            &key,
            "spirit.pause",
            "SPIRIT:a",
            "single_bearer",
            "SPIRIT",
        ))
        .expect("realized");
        assert_eq!(
            upper.verdict(
                "permit(principal, action, resource) when { context.resource_kind == \"SPIRIT\" };"
            ),
            OperatorVerdict::Deny
        );
    }
}
