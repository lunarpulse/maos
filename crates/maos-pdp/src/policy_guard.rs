//! The load guard both loaders (`OperatorPolicy`, `CedarPolicyAdapter`) run on a parsed policy set.
//!
//! Cedar 4.15.0 stabilised RFC 99, variadic `isInRange`: `a.isInRange(r1, r2, ...)`. At 4.11.2 the
//! feature was off, so a policy calling it with two or more ranges errored at every evaluation, and
//! Cedar skips an erroring policy: the operator plane answered `unavailable`, but the enterprise
//! adapter answered from the other policies (a `permit` that errored was a deny, a `forbid` that
//! errored was an allow). The workspace moved to 4.16.0 for identical decisions, so such a policy is
//! refused at load instead of starting to evaluate.
//!
//! The walk is over the parsed policy (Cedar's JSON form), not its text: annotations, strings,
//! comments and record attribute names never trigger it.

use cedar_policy::PolicySet;
use serde_json::Value;

/// Why a loader refused a parsed policy set. Names the policy (its `@id` annotation, else Cedar's
/// positional id) and the clause, never its text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LoadRefusal {
    /// `isInRange` called with two or more ranges.
    #[error(
        "policy `{policy}`, {clause}: `isInRange` is called with {ranges} ranges; a call with more \
         than one range is refused (Cedar 4.11.2 never evaluated it, Cedar 4.16.0 would): \
         split it into one `isInRange` call per range joined with `||`"
    )]
    VariadicIsInRange {
        policy: String,
        clause: String,
        ranges: usize,
    },
    /// The policy could not be walked, so it cannot be shown free of the refused call.
    #[error("policy `{policy}` could not be inspected: {reason}")]
    Uninspectable { policy: String, reason: String },
}

/// The number of ranges of the first variadic `isInRange` call in `expr`, if any.
fn variadic_ranges(expr: &Value, in_record: bool) -> Option<usize> {
    match expr {
        Value::Object(map) => {
            for (key, child) in map {
                match key.as_str() {
                    // A literal value is data, never a call.
                    "Value" => continue,
                    // `{"isInRange": [receiver, range, range, ...]}`; the key is an attribute
                    // name, not a call, when it sits directly in a record literal.
                    "isInRange" if !in_record => {
                        if let Value::Array(args) = child {
                            if args.len() >= 3 {
                                return Some(args.len() - 1);
                            }
                        }
                    }
                    _ => {}
                }
                let child_is_record = !in_record && key == "Record";
                if let Some(found) = variadic_ranges(child, child_is_record) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(items) => items.iter().find_map(|item| variadic_ranges(item, false)),
        _ => None,
    }
}

fn check_one(id: &str, json: &Value) -> Result<(), LoadRefusal> {
    let conditions = json
        .get("conditions")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    for (index, condition) in conditions.iter().enumerate() {
        let kind = condition
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("when");
        if let Some(ranges) = condition
            .get("body")
            .and_then(|body| variadic_ranges(body, false))
        {
            return Err(LoadRefusal::VariadicIsInRange {
                policy: id.to_owned(),
                clause: format!("`{kind}` clause {}", index + 1),
                ranges,
            });
        }
    }
    Ok(())
}

/// Refuse a policy set that calls `isInRange` with two or more ranges, in any policy or template.
///
/// # Errors
/// [`LoadRefusal`] naming the first offending policy and clause.
pub fn check(set: &PolicySet) -> Result<(), LoadRefusal> {
    let uninspectable = |id: &str, error: &dyn std::fmt::Display| LoadRefusal::Uninspectable {
        policy: id.to_owned(),
        reason: error.to_string(),
    };
    for policy in set.policies() {
        let id = policy
            .annotation("id")
            .map_or_else(|| policy.id().to_string(), str::to_owned);
        let json = policy
            .to_json()
            .map_err(|error| uninspectable(&id, &error))?;
        check_one(&id, &json)?;
    }
    for template in set.templates() {
        let id = template
            .annotation("id")
            .map_or_else(|| template.id().to_string(), str::to_owned);
        let json = template
            .to_json()
            .map_err(|error| uninspectable(&id, &error))?;
        check_one(&id, &json)?;
    }
    Ok(())
}
