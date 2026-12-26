//! The tool proves `safe` for an empty `context.attributes` (`schema.rs`, `report::ASSUMED_ATTRIBUTE_ALLOWLIST`).
//! That is true only while the Host admits no verified attribute into operator policy. This holds
//! the assumption to the Host's source: a Host that starts admitting attributes breaks this file
//! first, and 43.13 must then carry the allowlist in the report rather than assume it.
//!
//! **Plant (one site):** `crates/maos-bin/src/operator_wiring.rs`, `compose` (the one constructor call): pass
//! `vec!["group".to_owned()]` instead of `Vec::new()` → red: both tests.

use maos_policy_check::report::ASSUMED_ATTRIBUTE_ALLOWLIST;

const WIRING: &str = include_str!("../../maos-bin/src/operator_wiring.rs");
const ONESHOT: &str = include_str!("../../maos-bin/src/operator_oneshot.rs");

#[test]
fn the_assumed_allowlist_is_empty() {
    assert!(ASSUMED_ATTRIBUTE_ALLOWLIST.is_empty());
}

#[test]
fn the_host_builds_every_operator_principal_with_an_empty_allowlist() {
    // The admission the daemon composes from the policy file.
    assert!(
        WIRING.contains("Self::new(verifier, policy, Vec::new())"),
        "operator_wiring.rs no longer composes the admission with an empty attribute allowlist"
    );
    // The one-shot verifier path.
    assert!(
        ONESHOT.contains("verify_operator_assertion(assertion, &[])"),
        "operator_oneshot.rs no longer verifies with an empty attribute allowlist"
    );
    // No other constructor of the admission exists in the Host's source.
    assert_eq!(
        WIRING.matches("Self::new(").count(),
        1,
        "operator_wiring.rs composes the admission in a second place: check its allowlist"
    );
}
