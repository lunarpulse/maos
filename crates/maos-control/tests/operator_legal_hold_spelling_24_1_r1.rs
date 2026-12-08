//! Story 24.1 review R1 — the legal-hold release acts on the spelling policy decided on.
//!
//! The release handler trims the principal it releases. A policy that forbids `x@y` but permits
//! the spelling `" x@y "` (a broader permit, or an exact permit on the padded text) would
//! otherwise authorize one resource and release another. A principal with surrounding
//! whitespace is refused as a malformed target before the engine is consulted.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use maos_control::{
    Admission, OperatorAction, OperatorAuthorizer, OperatorCommand, OperatorTarget, PolicyOutcome,
    TargetFault,
};
use maos_domain::ports::{BearerAdmission, OperatorPrincipal};

fn bearer() -> OperatorPrincipal {
    OperatorPrincipal::single_bearer(BearerAdmission::after_constant_time_match())
}

#[test]
fn padded_legal_hold_principal_is_refused_before_policy_is_consulted() {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    // Models a policy with an exact forbid on `x@y` and a permit for anything else.
    let engine = move |_: &OperatorPrincipal, _: OperatorAction, target: &OperatorTarget| {
        seen.fetch_add(1, Ordering::SeqCst);
        if target.key().ends_with(":x%40y") {
            PolicyOutcome::Deny
        } else {
            PolicyOutcome::Permit
        }
    };
    let authorizer = OperatorAuthorizer::new(Arc::new(engine), "boot1").unwrap();

    for padded in [" x@y", "x@y ", "\tx@y\n", " x@y "] {
        let admission = authorizer.authorize(
            &bearer(),
            &OperatorCommand::ReleaseLegalHold {
                principal: padded.to_owned(),
            },
        );
        match admission {
            Admission::Malformed(error) => {
                assert_eq!(error.fault, TargetFault::SurroundingWhitespace);
            }
            other => panic!("a padded principal must be malformed, got {other:?}"),
        }
    }
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "policy must never see a spelling the handler would not release verbatim"
    );

    // The canonical spelling still reaches the engine and is denied by the exact forbid.
    let canonical = authorizer.authorize(
        &bearer(),
        &OperatorCommand::ReleaseLegalHold {
            principal: "x@y".to_owned(),
        },
    );
    assert!(matches!(canonical, Admission::Deny { .. }));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}
