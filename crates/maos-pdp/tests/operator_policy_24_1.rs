//! Story 24.1 (S2, D-24-1-03) — the operator policy namespace against the REAL Cedar engine.
//!
//! Negatives first: no policy is `Unavailable`, no matching permit is `Deny`, the Spirit
//! policy namespace never reaches an operator request, and holding two of actor / action /
//! resource fixed while varying the third only ever permits the one provisioned triple.

use std::collections::HashMap;

use maos_domain::ports::{
    AuthenticatedPrincipal, BearerAdmission, OperatorPrincipal, TrustedRuleLoader, UtcNumericDate,
    VerifiedOperatorValidity,
};
use maos_pdp::{CedarPolicyAdapter, OperatorPolicy, OperatorPolicyQuery, OperatorVerdict};

fn human(issuer: &str, subject: &str, attrs: &[(&str, &str)]) -> OperatorPrincipal {
    let validity = VerifiedOperatorValidity::from_verified_claims(
        issuer,
        "maos-door",
        subject,
        None,
        None,
        UtcNumericDate::from_secs(4_000_000_000).unwrap(),
    )
    .unwrap();
    let verified = AuthenticatedPrincipal {
        subject: subject.to_owned(),
        issuer: issuer.to_owned(),
        audience: "maos-door".to_owned(),
        attributes: attrs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect::<HashMap<_, _>>(),
        validity: Some(validity),
    };
    OperatorPrincipal::human_sso(&verified, &["group"]).unwrap()
}

fn bearer() -> OperatorPrincipal {
    OperatorPrincipal::single_bearer(BearerAdmission::after_constant_time_match())
}

fn q<'a>(action: &'a str, kind: &'a str, id: &'a str) -> OperatorPolicyQuery<'a> {
    OperatorPolicyQuery {
        action,
        resource_kind: kind,
        resource_id: id,
    }
}

fn alice() -> OperatorPrincipal {
    human("https://idp.example", "alice", &[])
}

fn alice_key() -> String {
    alice().key()
}

fn permit_alice_pause_a() -> String {
    format!(
        "permit(principal == Operator::Actor::\"{}\", action == Operator::Action::\"spirit.pause\", \
         resource == Operator::Resource::\"spirit:spirit-a\");",
        alice_key()
    )
}

#[test]
fn no_policy_is_unavailable_not_deny_or_permit() {
    let policy = OperatorPolicy::new();
    assert!(!policy.is_provisioned());
    assert_eq!(
        policy.evaluate(&alice(), &q("spirit.pause", "spirit", "spirit-a")),
        OperatorVerdict::Unavailable
    );
}

#[test]
fn malformed_policy_leaves_policy_unprovisioned() {
    assert!(OperatorPolicy::with_policy("permit(principal").is_err());
    let policy = OperatorPolicy::new();
    assert!(policy.load_policy("not cedar").is_err());
    assert!(!policy.is_provisioned());
    assert_eq!(
        policy.evaluate(&alice(), &q("spirit.pause", "spirit", "spirit-a")),
        OperatorVerdict::Unavailable
    );
}

#[test]
fn empty_policy_set_denies_everything() {
    let policy = OperatorPolicy::with_policy("").unwrap();
    assert_eq!(
        policy.evaluate(&alice(), &q("spirit.pause", "spirit", "spirit-a")),
        OperatorVerdict::Deny
    );
}

#[test]
fn only_the_provisioned_triple_permits_varying_each_dimension() {
    let policy = OperatorPolicy::with_policy(&permit_alice_pause_a()).unwrap();
    // The one triple.
    assert_eq!(
        policy.evaluate(&alice(), &q("spirit.pause", "spirit", "spirit-a")),
        OperatorVerdict::Permit
    );
    // Actor varies (verb + target fixed): another subject, another issuer, the bearer, a rule.
    let rule = TrustedRuleLoader::installed()
        .admit_rule("nightly")
        .unwrap();
    for other in [
        human("https://idp.example", "bob", &[]),
        human("https://other.example", "alice", &[]),
        bearer(),
        OperatorPrincipal::policy_rule(rule),
    ] {
        assert_eq!(
            policy.evaluate(&other, &q("spirit.pause", "spirit", "spirit-a")),
            OperatorVerdict::Deny,
            "{}",
            other.display()
        );
    }
    // Verb varies (actor + target fixed).
    for action in [
        "spirit.resume",
        "spirit.unload",
        "spirit.start",
        "spirit.pause ",
    ] {
        assert_eq!(
            policy.evaluate(&alice(), &q(action, "spirit", "spirit-a")),
            OperatorVerdict::Deny,
            "{action}"
        );
    }
    // Target varies (actor + verb fixed): other id, other kind, prefix/suffix lookalikes.
    for (kind, id) in [
        ("spirit", "spirit-b"),
        ("spirit", "spirit-a2"),
        ("spirit", "spirit"),
        ("token", "spirit-a"),
        ("host", "spirit-a"),
        ("halt", "(spirit-a,h1)"),
    ] {
        assert_eq!(
            policy.evaluate(&alice(), &q("spirit.pause", kind, id)),
            OperatorVerdict::Deny,
            "{kind}:{id}"
        );
    }
}

#[test]
fn kind_id_boundary_cannot_be_forged_through_the_kind() {
    // `kind:id` is the entity id: a kind carrying a colon must not alias another pair.
    let policy = OperatorPolicy::with_policy(
        "permit(principal, action, resource == Operator::Resource::\"spirit:x\");",
    )
    .unwrap();
    assert_eq!(
        policy.evaluate(&alice(), &q("spirit.pause", "spirit", "x")),
        OperatorVerdict::Permit
    );
    assert_eq!(
        policy.evaluate(&alice(), &q("spirit.pause", "spirit:x", "")),
        OperatorVerdict::Deny
    );
    assert_eq!(
        policy.evaluate(&alice(), &q("spirit.pause", "", "spirit:x")),
        OperatorVerdict::Deny
    );
}

#[test]
fn spirit_namespace_policy_never_reaches_an_operator_request() {
    // A Spirit x capability permit (even an unscoped-looking one over Action/Resource) is a
    // different namespace: the operator evaluation has its own policy set, and a request
    // against an unprovisioned operator policy is Unavailable regardless.
    let spirit = CedarPolicyAdapter::with_policy(
        "permit(principal, action, resource == Resource::\"spirit\");",
    )
    .unwrap();
    assert!(maos_domain::ports::PolicyDecisionPort::is_healthy(&spirit));
    let operator = OperatorPolicy::new();
    assert_eq!(
        operator.evaluate(&alice(), &q("spirit.pause", "spirit", "spirit-a")),
        OperatorVerdict::Unavailable
    );
    // And an operator policy written against the Spirit entity types matches nothing.
    let mismatched = OperatorPolicy::with_policy(
        "permit(principal, action == Action::\"spirit.pause\", resource == Resource::\"spirit\");",
    )
    .unwrap();
    assert_eq!(
        mismatched.evaluate(&alice(), &q("spirit.pause", "spirit", "spirit-a")),
        OperatorVerdict::Deny
    );
}

#[test]
fn forbid_overrides_permit() {
    let policy = OperatorPolicy::with_policy(&format!(
        "permit(principal, action, resource);\n\
         forbid(principal == Operator::Actor::\"{}\", action, resource == Operator::Resource::\"host:audit\");",
        alice_key()
    ))
    .unwrap();
    assert_eq!(
        policy.evaluate(&alice(), &q("audit.rotate", "host", "audit")),
        OperatorVerdict::Deny
    );
    assert_eq!(
        policy.evaluate(&alice(), &q("audit.rotate", "host", "revocations")),
        OperatorVerdict::Permit
    );
}

#[test]
fn actor_kind_and_verified_attributes_are_policy_context() {
    let policy = OperatorPolicy::with_policy(
        "permit(principal, action == Operator::Action::\"spirit.pause\", resource) \
         when { context.actor_kind == \"human_sso\" && context.attributes.group == \"ops\" };",
    )
    .unwrap();
    let ops = human("https://idp.example", "carol", &[("group", "ops")]);
    let dev = human("https://idp.example", "dan", &[("group", "dev")]);
    // A non-allowlisted claim is not visible to policy even when verified.
    let hidden = human("https://idp.example", "erin", &[("team", "ops")]);
    let query = q("spirit.pause", "spirit", "spirit-a");
    assert_eq!(policy.evaluate(&ops, &query), OperatorVerdict::Permit);
    assert_eq!(policy.evaluate(&dev, &query), OperatorVerdict::Deny);
    // A policy that reads an attribute the principal does not carry errors in Cedar: the set
    // was not fully evaluated, so the answer is `Unavailable`, never a quiet Deny or Permit.
    assert_eq!(
        policy.evaluate(&hidden, &query),
        OperatorVerdict::Unavailable
    );
    assert_eq!(policy.evaluate(&bearer(), &query), OperatorVerdict::Deny);
}

#[test]
fn principal_key_with_cedar_metacharacters_stays_one_entity() {
    let nasty = human("https://idp.example", "a\"b\\c) || true //", &[]);
    let policy = OperatorPolicy::with_policy(&format!(
        "permit(principal == Operator::Actor::\"{}\", action, resource);",
        alice_key()
    ))
    .unwrap();
    assert_eq!(
        policy.evaluate(&nasty, &q("spirit.pause", "spirit", "spirit-a")),
        OperatorVerdict::Deny
    );
}

#[test]
fn policy_swap_is_a_fresh_evaluation() {
    let policy = OperatorPolicy::with_policy(&permit_alice_pause_a()).unwrap();
    let query = q("spirit.pause", "spirit", "spirit-a");
    assert_eq!(policy.evaluate(&alice(), &query), OperatorVerdict::Permit);
    policy.load_policy("").unwrap();
    assert_eq!(policy.evaluate(&alice(), &query), OperatorVerdict::Deny);
}

/// An erroring `forbid` beside a matching `permit`: Cedar skips the erroring policy and would
/// answer Allow. Production supplies an empty attribute allowlist, so `context.attributes.x`
/// is always missing there.
///
/// **Plant (one site):** `crates/maos-pdp/src/operator_policy.rs`, the anchor
/// `        if response.diagnostics().errors().next().is_some() {` → `if false {`.
/// Red: this test (the erroring forbid yields Permit).
#[test]
fn an_erroring_forbid_beside_a_matching_permit_is_unavailable_not_permit() {
    let policy = OperatorPolicy::with_policy(
        "permit(principal, action, resource);\n\
         forbid(principal, action, resource) when { context.attributes.group == \"ops\" };",
    )
    .unwrap();
    let query = q("spirit.pause", "spirit", "spirit-a");
    // Attributes empty (the production allowlist): the forbid errors on the missing `group`.
    assert_eq!(
        policy.evaluate(&alice(), &query),
        OperatorVerdict::Unavailable
    );
    assert_eq!(
        policy.evaluate(&bearer(), &query),
        OperatorVerdict::Unavailable
    );
    // A non-erroring evaluation of the same set still decides: the forbid matches.
    let ops = human("https://idp.example", "carol", &[("group", "ops")]);
    assert_eq!(policy.evaluate(&ops, &query), OperatorVerdict::Deny);
    let dev = human("https://idp.example", "dan", &[("group", "dev")]);
    assert_eq!(policy.evaluate(&dev, &query), OperatorVerdict::Permit);
}

#[test]
fn a_permit_that_errors_on_a_missing_attribute_is_unavailable_not_deny_or_permit() {
    let policy = OperatorPolicy::with_policy(
        "permit(principal, action, resource) when { context.attributes.group == \"ops\" };",
    )
    .unwrap();
    assert_eq!(
        policy.evaluate(&alice(), &q("spirit.pause", "spirit", "spirit-a")),
        OperatorVerdict::Unavailable
    );
}
