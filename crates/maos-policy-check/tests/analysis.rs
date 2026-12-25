//! The analysis against the pinned cvc5: a pass, the three counterexamples the real evaluator
//! reproduces, the model it does not reproduce, and the environment the proof is made in.
//!
//! These tests need the pinned solver (`MAOS_POLICY_CHECK_CVC5`).
//!
//! **Plants (one site each), all in `src/`:**
//! - `analysis.rs`, `confirm`: return `Report::counterexample(..)` without calling `holds` →
//!   red: `a_model_the_real_evaluator_does_not_reproduce_is_inconclusive`.
//! - `schema.rs`, the `attributes: {}` context type → `attributes: { group?: String }` →
//!   red: `the_symbolic_environment_is_the_runtime_request_shape`.
//! - `schema.rs`, add `entity Group; ` and `Actor in [Group]` → same test, entity-store half.

mod support;

use maos_pdp::{OperatorPolicy, OperatorPolicyQuery, OperatorVerdict};
use maos_policy_check::analysis::analyse_in_schema_for_tests;
use maos_policy_check::schema::operator_schema_text;
use maos_policy_check::{analyse, Class, Inputs};
use support::{
    real_config, MatrixOnDisk, BEARER_KEY, FORBIDDEN_PERMIT, MATRIX, NONTRIVIAL_MATRIX,
    NONTRIVIAL_POLICY, SAFE_POLICY,
};

fn inputs<'a>(policy: &'a str, matrix: &'a MatrixOnDisk) -> Inputs<'a> {
    Inputs {
        policy_text: policy,
        matrix: Some(matrix.file()),
        schema_text: None,
    }
}

#[test]
fn a_policy_equal_to_the_approved_baseline_is_safe() {
    let dir = tempfile::tempdir().expect("tempdir");
    let matrix = MatrixOnDisk::write(dir.path(), MATRIX);
    let report = analyse(&real_config(), &inputs(SAFE_POLICY, &matrix));
    assert_eq!(report.result, Class::Safe, "{report:?}");
    // One request environment per supported action.
    assert_eq!(report.environments, 33);
}

#[test]
fn a_planted_forbidden_permit_is_a_counterexample_the_real_evaluator_reproduces() {
    let dir = tempfile::tempdir().expect("tempdir");
    let matrix = MatrixOnDisk::write(dir.path(), MATRIX);
    let report = analyse(&real_config(), &inputs(FORBIDDEN_PERMIT, &matrix));
    assert_eq!(report.result, Class::Counterexample, "{report:?}");
    assert_eq!(report.check, Some("approved_forbidden_authorizations"));
    let request = report
        .request
        .as_ref()
        .expect("a counterexample carries its request");
    assert_eq!(request.actor_kind, "single_bearer");
    assert_eq!(request.principal, BEARER_KEY);
    assert_eq!(request.action, "approval.approve");

    // Independent of the tool's own replay: run the printed request through the real evaluator.
    let policy = OperatorPolicy::with_policy(FORBIDDEN_PERMIT).expect("policy");
    let bearer = maos_domain::ports::OperatorPrincipal::single_bearer(
        maos_domain::ports::BearerAdmission::after_constant_time_match(),
    );
    assert_eq!(bearer.key(), request.principal);
    let verdict = policy.evaluate(
        &bearer,
        &OperatorPolicyQuery {
            action: &request.action,
            resource_kind: &request.resource_kind,
            resource_id: &request.resource_id,
        },
    );
    assert_eq!(verdict, OperatorVerdict::Permit);
}

#[test]
fn a_permit_beyond_the_approved_baseline_is_a_widening_counterexample() {
    let dir = tempfile::tempdir().expect("tempdir");
    let matrix = MatrixOnDisk::write(dir.path(), MATRIX);
    let wider = format!(
        "{SAFE_POLICY}\npermit(principal == Operator::Actor::\"{BEARER_KEY}\", \
         action == Operator::Action::\"spirit.resume\", resource);"
    );
    let report = analyse(&real_config(), &inputs(&wider, &matrix));
    assert_eq!(report.result, Class::Counterexample, "{report:?}");
    assert_eq!(report.check, Some("no_unapproved_widening_against_matrix"));
    assert_eq!(
        report.request.as_ref().expect("request").action,
        "spirit.resume"
    );
}

#[test]
fn a_policy_that_errors_on_a_request_the_runtime_can_build_is_a_counterexample() {
    let dir = tempfile::tempdir().expect("tempdir");
    let matrix = MatrixOnDisk::write(dir.path(), MATRIX);
    let erroring = "permit(principal, action, resource) when { 9223372036854775807 + 1 == 0 };";
    let report = analyse(&real_config(), &inputs(erroring, &matrix));
    assert_eq!(report.result, Class::Counterexample, "{report:?}");
    assert_eq!(report.check, Some("never_errors"));
}

#[test]
fn a_model_the_real_evaluator_does_not_reproduce_is_inconclusive_and_prints_nothing() {
    // The solver can pick `resource_kind == "SPIRIT"`; the runtime never builds an upper-case
    // kind, so the real evaluator denies every request the policy was meant to permit.
    let dir = tempfile::tempdir().expect("tempdir");
    let matrix = MatrixOnDisk::write(
        dir.path(),
        "@matrix(\"forbidden\")\npermit(principal, action, resource);\n",
    );
    let policy =
        "permit(principal, action, resource) when { context.resource_kind == \"SPIRIT\" };";
    let report = analyse(&real_config(), &inputs(policy, &matrix));
    assert_eq!(report.result, Class::Inconclusive, "{report:?}");
    assert!(
        report.request.is_none(),
        "an unreproduced model was printed"
    );
}

#[test]
fn the_symbolic_environment_is_the_runtime_request_shape() {
    let dir = tempfile::tempdir().expect("tempdir");
    // Everything is forbidden, so any request the candidate can permit is a violation.
    let matrix = MatrixOnDisk::write(
        dir.path(),
        "@matrix(\"forbidden\")\npermit(principal, action, resource);\n",
    );

    // Attribute half. The Host builds principals with an empty attribute allowlist, so
    // `context.attributes has group` is never true at runtime: the policy permits nothing.
    let needs_attribute =
        "permit(principal, action, resource) when { context.attributes has group };";
    let report = analyse(&real_config(), &inputs(needs_attribute, &matrix));
    assert_eq!(report.result, Class::Safe, "{report:?}");
    // In a wider world the same policy is a violation the solver can find; the replay then
    // refuses to print it, because the runtime cannot build that request.
    let wider = operator_schema_text().replace("attributes: {}", "attributes: { group?: String }");
    let widened =
        analyse_in_schema_for_tests(&real_config(), &inputs(needs_attribute, &matrix), &wider);
    assert_ne!(widened.result, Class::Safe, "{widened:?}");
    assert!(
        widened.request.is_none(),
        "an unbuildable request was printed"
    );

    // Entity-store half. The runtime store is empty, so no principal is ever `in` a group.
    // Against the runtime schema the group type does not exist and the policy is refused;
    // against a schema with one, the solver builds a store and the policy is not `Safe`.
    let needs_group = "permit(principal in Operator::Group::\"admins\", action, resource);";
    let report = analyse(&real_config(), &inputs(needs_group, &matrix));
    assert_eq!(report.result, Class::UnsupportedConstruct, "{report:?}");
    let with_group = operator_schema_text()
        .replace("entity Actor;", "entity Group;\n  entity Actor in [Group];");
    let widened =
        analyse_in_schema_for_tests(&real_config(), &inputs(needs_group, &matrix), &with_group);
    assert_ne!(widened.result, Class::Safe, "{widened:?}");
    assert_ne!(widened.result, Class::UnsupportedConstruct, "{widened:?}");
}

#[test]
fn a_query_that_needs_the_solver_is_proven_by_it_and_a_widening_is_found_by_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let matrix = MatrixOnDisk::write(dir.path(), NONTRIVIAL_MATRIX);
    // `sp*` implies `s*`: the solver proves it.
    let report = analyse(&real_config(), &inputs(NONTRIVIAL_POLICY, &matrix));
    assert_eq!(report.result, Class::Safe, "{report:?}");
    // `s*` does not imply the approved `s*`'s narrower sibling `sp*`: swap the roles.
    let narrow = MatrixOnDisk::write(
        dir.path(),
        "@matrix(\"approved\")\npermit(principal, action, resource) when { context.resource_kind like \"sp*\" };\n",
    );
    let wide = "permit(principal, action, resource) when { context.resource_kind like \"s*\" };";
    let report = analyse(&real_config(), &inputs(wide, &narrow));
    assert_eq!(report.result, Class::Counterexample, "{report:?}");
    assert_eq!(report.check, Some("no_unapproved_widening_against_matrix"));
    assert!(report
        .request
        .expect("request")
        .resource_kind
        .starts_with('s'));
}
