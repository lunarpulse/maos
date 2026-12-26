//! The operator schema: the request shape `maos_pdp::OperatorPolicy::build_request` builds.
//!
//! - principal `Operator::Actor::"<OperatorPrincipal::key()>"`,
//! - action `Operator::Action::"<canonical action key>"`, one per supported action,
//! - resource `Operator::Resource::"<kind>:<id>"`,
//! - context `{ actor_kind: String, resource_kind: String, attributes: {} }`.
//!
//! The schema declares no entity attribute, tag or parent: the runtime evaluates with
//! `Entities::empty()`, and an entity type with nothing to read and nothing to be `in` is
//! exactly an empty store. `attributes` is the EMPTY record because the Host builds every
//! principal with an empty attribute allowlist (`OperatorAdmission::compose` passes
//! `Vec::new()`), so a policy that reads `context.attributes.x` reads something the runtime
//! cannot supply and is refused by validation instead of being analysed in a wider world.
//!
//! What a schema cannot say is checked at replay: that the context kinds agree with the
//! entity ids, and that the resource kind is a lowercase word. A model that breaks either is
//! never reported (`replay`).

use cedar_policy::{Schema, SchemaFragment};

/// Every action key `maos-control`'s `OperatorAction::key()` can produce. A drift test holds
/// this list to the enum.
pub const ACTION_KEYS: [&str; 34] = [
    "spirit.start",
    "spirit.pause",
    "spirit.resume",
    "spirit.unload",
    "spirit.quarantine_release",
    "spirit.posture",
    "spirit.upgrade",
    "spirit.upgrade_plan",
    "spirit.hot_swap_precheck",
    "spirit.uninstall",
    "spirit.load",
    "halt.resolve",
    "orchestrator.enqueue",
    "orchestrator.recall",
    "butler.option_pick",
    "task.ask",
    "token.revoke",
    "revocations.import",
    "memory.forget",
    "legal_hold.release",
    "collective.erase",
    "audit.rotate",
    "audit.export_evidence",
    "skill.approve",
    "skill.reject",
    "governance_schema.admit",
    "repin.approve",
    "repin.reject",
    "a2a.send",
    "collective.digest_read",
    "approval.approve",
    "approval.deny",
    "budget.raise",
    "budget.override",
];

/// Every resource kind `OperatorTarget::kind()` can produce.
pub const RESOURCE_KINDS: [&str; 12] = [
    "spirit",
    "halt",
    "token",
    "peer",
    "skill",
    "manifest",
    "memory",
    "legal_hold",
    "collective",
    "approval",
    "budget",
    "host",
];

/// Every `OperatorActorKind::as_str()`.
pub const ACTOR_KINDS: [&str; 3] = ["human_sso", "single_bearer", "policy_rule"];

/// The schema text, in Cedar schema syntax.
#[must_use]
pub fn operator_schema_text() -> String {
    let actions = ACTION_KEYS
        .iter()
        .map(|key| format!("\"{key}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "namespace Operator {{\n\
         \x20 entity Actor;\n\
         \x20 entity Resource;\n\
         \x20 action {actions} appliesTo {{\n\
         \x20   principal: [Actor],\n\
         \x20   resource: [Resource],\n\
         \x20   context: {{ actor_kind: String, resource_kind: String, attributes: {{}} }}\n\
         \x20 }};\n\
         }}\n"
    )
}

/// Parse a schema in Cedar schema syntax.
///
/// # Errors
/// The text does not parse as a Cedar schema.
pub fn parse(text: &str) -> Result<Schema, String> {
    Schema::from_cedarschema_str(text)
        .map(|(schema, _warnings)| schema)
        .map_err(|error| error.to_string())
}

/// The runtime schema.
///
/// # Errors
/// The built-in schema does not parse: a defect of this crate, caught by its tests.
pub fn operator_schema() -> Result<Schema, String> {
    parse(&operator_schema_text())
}

/// The schema in normalised JSON, so two spellings of one schema compare equal.
fn normalised(text: &str) -> Result<serde_json::Value, String> {
    let (fragment, _warnings) =
        SchemaFragment::from_cedarschema_str(text).map_err(|error| error.to_string())?;
    fragment.to_json_value().map_err(|error| error.to_string())
}

/// Whether `text` is the same schema as the runtime request shape.
///
/// # Errors
/// `text` does not parse.
pub fn is_runtime_schema(text: &str) -> Result<bool, String> {
    Ok(normalised(text)? == normalised(&operator_schema_text())?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_runtime_schema_parses_and_has_one_request_environment_per_action() {
        let schema = operator_schema().expect("schema");
        assert!(schema.is_complete());
        assert_eq!(schema.request_envs().count(), ACTION_KEYS.len());
    }

    #[test]
    fn the_action_list_has_no_duplicates() {
        let mut keys = ACTION_KEYS.to_vec();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), ACTION_KEYS.len());
    }

    #[test]
    fn a_wider_schema_is_not_the_runtime_schema() {
        let widened =
            operator_schema_text().replace("attributes: {}", "attributes: { group?: String }");
        assert!(!is_runtime_schema(&widened).expect("parse"));
        assert!(is_runtime_schema(&operator_schema_text()).expect("parse"));
    }
}
