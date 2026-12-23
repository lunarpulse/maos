//! Story 35.9 (S4; D-35.9-04 A) — the remote face authenticates with the assertion and nothing
//! else: `OperatorAdmission::authenticate_remote` has no bearer witness, yields only a verified SSO
//! principal, and never falls back to `single_bearer`, whatever the verifier or SSO's state.
#![cfg(feature = "network")]
#![forbid(unsafe_code)]

use maos_bin::operator_wiring::{OperatorAdmission, OperatorVerifier, SsoOff, VerifierFailure};
use maos_control::{Assertion, AuthnFailure};
use maos_domain::ports::{
    AuthenticatedPrincipal, BearerAdmission, OperatorActorKind, OperatorPrincipal, UtcNumericDate,
    VerifiedOperatorValidity,
};
use maos_pdp::OperatorPolicy;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

fn human() -> OperatorPrincipal {
    let validity = VerifiedOperatorValidity::from_verified_claims(
        "https://idp.example",
        "maos-door",
        "alice",
        None,
        None,
        UtcNumericDate::from_secs(4_000_000_000).unwrap(),
    )
    .unwrap();
    OperatorPrincipal::human_sso(
        &AuthenticatedPrincipal {
            subject: "alice".to_owned(),
            issuer: "https://idp.example".to_owned(),
            audience: "maos-door".to_owned(),
            attributes: HashMap::new(),
            validity: Some(validity),
        },
        &[],
    )
    .unwrap()
}

/// What the scripted verifier answers, and what it was asked.
struct Scripted {
    configured: bool,
    answer: Mutex<Result<Option<OperatorPrincipal>, VerifierFailure>>,
}

impl Scripted {
    fn admission(
        configured: bool,
        answer: Result<Option<OperatorPrincipal>, VerifierFailure>,
    ) -> OperatorAdmission {
        let verifier = Arc::new(Self {
            configured,
            answer: Mutex::new(answer),
        });
        OperatorAdmission::new(verifier, Arc::new(OperatorPolicy::new()), Vec::new()).unwrap()
    }
}

impl OperatorVerifier for Scripted {
    fn sso_configured(&self) -> bool {
        self.configured
    }

    fn verify(
        &self,
        _assertion: &str,
        _allowed: &[&str],
    ) -> Result<Option<OperatorPrincipal>, VerifierFailure> {
        self.answer.lock().unwrap().clone()
    }
}

fn assertion() -> Assertion {
    Assertion::parse("aaa.bbb.ccc").unwrap()
}

#[test]
fn a_verified_assertion_yields_only_the_sso_principal() {
    let admission = Scripted::admission(true, Ok(Some(human())));
    let principal = admission
        .authenticate_remote(&assertion())
        .expect("verified");
    assert_eq!(principal.kind(), OperatorActorKind::HumanSso);
    assert_eq!(principal, human());
}

#[test]
fn every_refusal_maps_without_a_fallback() {
    for (answer, expected) in [
        (Err(VerifierFailure::Invalid), AuthnFailure::Invalid),
        (Err(VerifierFailure::Unavailable), AuthnFailure::Unavailable),
        // SSO explicitly off at request time is not a way in: the remote face requires SSO.
        (Ok(None), AuthnFailure::Invalid),
        // A verifier that answers a non-SSO principal cannot widen the face.
        (
            Ok(Some(OperatorPrincipal::single_bearer(
                BearerAdmission::after_constant_time_match(),
            ))),
            AuthnFailure::Invalid,
        ),
    ] {
        let admission = Scripted::admission(true, answer);
        assert_eq!(admission.authenticate_remote(&assertion()), Err(expected));
    }
}

#[test]
fn with_sso_off_the_remote_face_never_yields_single_bearer_while_the_loopback_one_does() {
    let admission = OperatorAdmission::new(
        Arc::new(SsoOff),
        Arc::new(OperatorPolicy::new()),
        Vec::new(),
    )
    .unwrap();
    // The loopback path, with its constant-time witness and no assertion: the shared bearer.
    let loopback = admission
        .authenticate(BearerAdmission::after_constant_time_match(), None)
        .expect("loopback");
    assert_eq!(loopback.kind(), OperatorActorKind::SingleBearer);
    // The remote path: no assertion verifies under SSO off.
    assert_eq!(
        admission.authenticate_remote(&assertion()),
        Err(AuthnFailure::Invalid)
    );
}
