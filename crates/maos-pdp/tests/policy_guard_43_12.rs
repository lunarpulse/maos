//! Story 43.12 — both loaders refuse a policy that calls `isInRange` with two or more ranges,
//! naming the policy and the clause, and the walk is over the parsed policy: annotations,
//! strings, comments and attribute names never trigger it.
//!
//! **Plant (one site):** `crates/maos-pdp/src/policy_guard.rs`, `check`: return `Ok(())` first →
//! red: `a_variadic_call_is_refused_at_load_by_both_loaders` and the nested and template tests.

use maos_domain::ports::{PolicyDecisionError, PolicyDecisionPort};
use maos_pdp::{CedarPolicyAdapter, OperatorPolicy};

const TWO_RANGES: &str = r#"ip("10.1.2.3").isInRange(ip("192.168.0.0/16"), ip("10.0.0.0/8"))"#;

fn refusal_of_both(text: &str) -> Option<(String, String)> {
    let operator = OperatorPolicy::new().load_policy(text);
    let adapter = CedarPolicyAdapter::new().load_policy(text);
    match (operator, adapter) {
        (
            Err(PolicyDecisionError::InvalidPolicy(a)),
            Err(PolicyDecisionError::InvalidPolicy(b)),
        ) => Some((a, b)),
        (Ok(()), Ok(())) => None,
        other => panic!("the two loaders disagree: {other:?}"),
    }
}

#[test]
fn a_variadic_call_is_refused_at_load_by_both_loaders() {
    let text =
        format!("@id(\"ranges\") permit(principal, action, resource) when {{ {TWO_RANGES} }};");
    let (operator, adapter) = refusal_of_both(&text).expect("refused");
    assert_eq!(operator, adapter);
    assert!(operator.contains("policy `ranges`"), "{operator}");
    assert!(operator.contains("`when` clause 1"), "{operator}");
    assert!(operator.contains("2 ranges"), "{operator}");
    // Nothing of the policy text is echoed.
    assert!(!operator.contains("192.168"), "{operator}");
    // The forbid form is refused the same way.
    let forbid = format!(
        "permit(principal, action, resource); forbid(principal, action, resource) unless {{ {TWO_RANGES} }};"
    );
    let (message, _) = refusal_of_both(&forbid).expect("refused");
    assert!(
        message.contains("policy `policy1`") && message.contains("`unless` clause 1"),
        "{message}"
    );
}

#[test]
fn a_variadic_call_buried_in_an_expression_or_a_later_clause_is_found() {
    let nested = format!(
        "permit(principal, action, resource) when {{ true }} when {{ if context.x then (true && {TWO_RANGES}) else false }};"
    );
    let (message, _) = refusal_of_both(&nested).expect("refused");
    assert!(message.contains("`when` clause 2"), "{message}");
    let three = r#"permit(principal, action, resource) when { ip("1.1.1.1").isInRange(ip("1.0.0.0/8"), ip("2.0.0.0/8"), ip("3.0.0.0/8")) };"#;
    assert!(refusal_of_both(three)
        .expect("refused")
        .0
        .contains("3 ranges"));
}

#[test]
fn a_template_is_walked_too() {
    let template =
        format!("permit(principal == ?principal, action, resource) when {{ {TWO_RANGES} }};");
    assert!(refusal_of_both(&template).is_some());
}

#[test]
fn only_a_real_call_with_two_or_more_ranges_triggers_it() {
    let clean = [
        // One range is the call Cedar has always had.
        r#"permit(principal, action, resource) when { ip("10.1.2.3").isInRange(ip("10.0.0.0/8")) };"#,
        // Two calls joined with `||` are the migration.
        r#"permit(principal, action, resource) when { ip("10.1.2.3").isInRange(ip("192.168.0.0/16")) || ip("10.1.2.3").isInRange(ip("10.0.0.0/8")) };"#,
        // Annotations, strings, comments and attribute names.
        r#"@note("a.isInRange(b, c)") permit(principal, action, resource);"#,
        r#"permit(principal, action, resource) when { "x.isInRange(a, b, c)" == context.s };"#,
        "// ip(\"1.1.1.1\").isInRange(ip(\"1.0.0.0/8\"), ip(\"2.0.0.0/8\"))\npermit(principal, action, resource);",
        r#"permit(principal, action, resource) when { context has isInRange && context.isInRange == 1 };"#,
        r#"permit(principal, action, resource) when { {isInRange: [1, 2, 3]}.isInRange == [1, 2, 3] };"#,
    ];
    for text in clean {
        assert!(refusal_of_both(text).is_none(), "{text}");
    }
}
