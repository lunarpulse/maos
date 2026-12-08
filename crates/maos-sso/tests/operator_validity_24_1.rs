#![cfg(not(feature = "sso-fault-inject"))]

//! Story 24.1 (S1) - the verifier projects verifier-owned, typed validity and the audience it
//! actually matched; time claims are never only string attributes, and every existing check
//! still refuses first.
//!
//! Offline ES256 fixtures (throwaway key, private half discarded): signatures are real, the
//! public JWKS is below. Every token is live until year 2286.

use maos_domain::ports::{
    IdentityAssertionPort, IdentityError, OperatorPrincipal, OperatorPrincipalError,
};
use maos_sso::{OidcAlgorithm, OidcVerifier};

const ISS: &str = "https://idp.maos.example";
const AUD: &str = "maos-deploy-alpha";

pub const JWKS_KEY_EC: &str = "{\"keys\":[{\"kty\":\"EC\",\"crv\":\"P-256\",\"alg\":\"ES256\",\"use\":\"sig\",\"kid\":\"key-ec\",\"x\":\"OSKeJYTcqnaZipMtwVxmdcVqu8dODY9X27QTr7OxOsU\",\"y\":\"vBKwFBmCMOOIbEvXEVk5oQOrc4tfb6XWpEuElmziM5A\"}]}";
pub const TOKEN_AUD_SECOND: &str = "eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCIsImtpZCI6ImtleS1lYyJ9.eyJzdWIiOiJhbGljZUBtYW9zLmV4YW1wbGUiLCJpc3MiOiJodHRwczovL2lkcC5tYW9zLmV4YW1wbGUiLCJhdWQiOlsib3RoZXItcnAiLCJtYW9zLWRlcGxveS1hbHBoYSIsInRoaXJkLXJwIl0sImV4cCI6OTk5OTk5OTk5OSwibmJmIjoxNzAwMDAwMDAwLCJpYXQiOjE3MDAwMDAxMDAsInJvbGUiOiJvcHMifQ.vQLd6VFQhEK9l5Ty6SLjzXRcSL1tSTw7c64uOqs0Y6o3aCdHIyI7ReaOdOTgywdvhfPUhgHgTvfwAjrfiCg44Q";
pub const TOKEN_AUD_STRING_BARE: &str = "eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCIsImtpZCI6ImtleS1lYyJ9.eyJzdWIiOiJhbGljZUBtYW9zLmV4YW1wbGUiLCJpc3MiOiJodHRwczovL2lkcC5tYW9zLmV4YW1wbGUiLCJhdWQiOiJtYW9zLWRlcGxveS1hbHBoYSIsImV4cCI6OTk5OTk5OTk5OX0.QSNPcop6xXAP9umLxyscNCK5UYLUqbMDlDdpNs9QQr5kyR0PiA0Bf0_FNVCE7wDavJNa7x7dDJrp6iX51juoJQ";
pub const TOKEN_NO_EXP: &str = "eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCIsImtpZCI6ImtleS1lYyJ9.eyJzdWIiOiJhbGljZUBtYW9zLmV4YW1wbGUiLCJpc3MiOiJodHRwczovL2lkcC5tYW9zLmV4YW1wbGUiLCJhdWQiOiJtYW9zLWRlcGxveS1hbHBoYSIsIm5iZiI6MTcwMDAwMDAwMH0.dShazXMQYXS5SDc2mceGohgSciBrTnvR5eSq9rJuv4C0NPJBoThrtsVPt7Gec-HDoLP64lEPE_OsQCfOV0pZBA";
pub const TOKEN_EXP_OUT_OF_RANGE: &str = "eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCIsImtpZCI6ImtleS1lYyJ9.eyJzdWIiOiJhbGljZUBtYW9zLmV4YW1wbGUiLCJpc3MiOiJodHRwczovL2lkcC5tYW9zLmV4YW1wbGUiLCJhdWQiOiJtYW9zLWRlcGxveS1hbHBoYSIsImV4cCI6OTk5OTk5OTk5OTk5OTl9.h4kEfANrOdXvVS6RSvjeflECqJJ2Pw_LNzOkHP2JMdWYbRjiujatomgDfPKvRvXCKq-_n5Q_WbMYnh0k4459zw";
pub const TOKEN_NBF_AT_EXP_FAR: &str = "eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCIsImtpZCI6ImtleS1lYyJ9.eyJzdWIiOiJhbGljZUBtYW9zLmV4YW1wbGUiLCJpc3MiOiJodHRwczovL2lkcC5tYW9zLmV4YW1wbGUiLCJhdWQiOiJtYW9zLWRlcGxveS1hbHBoYSIsIm5iZiI6OTk5OTk5OTk5OSwiZXhwIjo5OTk5OTk5OTk5fQ.W0bjk2A9WlD8fw5XetM-qCd43Fg19lBENuiXEOSJU_83DXxDMuzvEt2tE2_ImRGKoSo0YuKcNMwiJJk15MExiw";
pub const TOKEN_EMPTY_SUB: &str = "eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCIsImtpZCI6ImtleS1lYyJ9.eyJzdWIiOiIiLCJpc3MiOiJodHRwczovL2lkcC5tYW9zLmV4YW1wbGUiLCJhdWQiOiJtYW9zLWRlcGxveS1hbHBoYSIsImV4cCI6OTk5OTk5OTk5OX0.tY5dL3gPJDNBqYIuJj4X7HEQy65T-Xel5cKMACHH2lsV1pVAJbiFXGQJ5apK6ycppOPfN9ycyshJGCNdkstSvw";

fn verifier() -> OidcVerifier {
    OidcVerifier::from_static_jwks(JWKS_KEY_EC, &[OidcAlgorithm::Es256], &[ISS], AUD)
        .expect("static JWKS + config parse")
}

#[test]
fn missing_exp_is_refused() {
    assert!(verifier().verify(TOKEN_NO_EXP).is_err());
}

#[test]
fn exp_outside_the_representable_range_is_refused_not_clamped() {
    assert_eq!(
        verifier().verify(TOKEN_EXP_OUT_OF_RANGE),
        Err(IdentityError::MalformedAssertion)
    );
}

#[test]
fn empty_subject_is_refused() {
    assert_eq!(
        verifier().verify(TOKEN_EMPTY_SUB),
        Err(IdentityError::MalformedAssertion)
    );
}

#[test]
fn nbf_in_the_future_still_refuses_before_projection() {
    assert_eq!(
        verifier().verify(TOKEN_NBF_AT_EXP_FAR),
        Err(IdentityError::NotYetValid)
    );
}

#[test]
fn matched_audience_is_projected_when_it_is_not_the_first_aud_entry() {
    let principal = verifier().verify(TOKEN_AUD_SECOND).expect("verifies");
    assert_eq!(principal.audience, AUD, "not the first aud entry");
    let validity = principal.validity.as_ref().expect("typed validity");
    assert_eq!(validity.audience(), AUD);
    assert_eq!(validity.issuer(), ISS);
    assert_eq!(validity.subject(), "alice@maos.example");
    assert_eq!(
        principal.attributes.get("aud").map(String::as_str),
        Some(AUD)
    );
}

#[test]
fn validity_is_typed_from_verified_claims() {
    let principal = verifier().verify(TOKEN_AUD_SECOND).expect("verifies");
    let validity = principal.validity.as_ref().expect("typed validity");
    assert_eq!(validity.expires_at().secs(), 9_999_999_999);
    assert_eq!(validity.not_before().map(|d| d.secs()), Some(1_700_000_000));
    assert_eq!(validity.issued_at().map(|d| d.secs()), Some(1_700_000_100));
}

#[test]
fn optional_times_stay_absent_and_exp_is_still_present() {
    let principal = verifier().verify(TOKEN_AUD_STRING_BARE).expect("verifies");
    let validity = principal.validity.as_ref().expect("typed validity");
    assert_eq!(validity.issued_at(), None);
    assert_eq!(validity.not_before(), None);
    assert_eq!(validity.expires_at().secs(), 9_999_999_999);
}

#[test]
fn empty_allowlist_still_yields_full_validity_in_the_operator_principal() {
    let verified = verifier().verify(TOKEN_AUD_SECOND).expect("verifies");
    let operator = OperatorPrincipal::human_sso(&verified, &[]).expect("admitted");
    assert!(operator.attributes().expect("sso").is_empty());
    let validity = operator.validity().expect("validity");
    assert_eq!(validity.audience(), AUD);
    assert_eq!(validity.expires_at().secs(), 9_999_999_999);
}

#[test]
fn allowlisted_attribute_never_carries_time_claims() {
    let verified = verifier().verify(TOKEN_AUD_SECOND).expect("verifies");
    let operator =
        OperatorPrincipal::human_sso(&verified, &["role", "exp", "nbf", "iat", "aud"]).expect("ok");
    let attributes = operator.attributes().expect("sso");
    assert_eq!(attributes.len(), 1);
    assert_eq!(attributes.get("role").map(String::as_str), Some("ops"));
}

#[test]
fn a_port_without_validity_cannot_become_an_operator() {
    let mut verified = verifier().verify(TOKEN_AUD_SECOND).expect("verifies");
    verified.validity = None;
    assert_eq!(
        OperatorPrincipal::human_sso(&verified, &["role"]),
        Err(OperatorPrincipalError::MissingValidity)
    );
}

/// A static key set is pooled: it cannot bind each issuer to its own keys, so two trusted
/// issuers are refused with a typed error and one (even repeated) still builds.
///
/// **Plant (one site):** `crates/maos-sso/src/lib.rs`, in `from_static_jwks`, the anchor
/// `        if rules.trusted_issuers.len() > 1 {` → `if false {`. Red: this test.
#[test]
fn a_static_key_set_refuses_two_issuers_with_a_typed_error() {
    let refused = OidcVerifier::from_static_jwks(
        JWKS_KEY_EC,
        &[OidcAlgorithm::Es256],
        &[ISS, "https://other-idp.maos.example"],
        AUD,
    );
    assert!(matches!(
        refused,
        Err(maos_sso::OidcVerifierError::MultipleStaticIssuers)
    ));
    assert!(
        OidcVerifier::from_static_jwks(JWKS_KEY_EC, &[OidcAlgorithm::Es256], &[ISS, ISS], AUD)
            .is_ok()
    );
}
