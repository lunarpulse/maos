#![cfg(not(feature = "sso-fault-inject"))]

//! Story 24.1 R2 finding 12 - a JWT with no `kid`, or one the healthy static key set does not
//! hold, is an INVALID credential; only a key source that cannot answer is `JwksUnavailable`.
//! The signature is junk on purpose: the key lookup comes first, so no private key is needed.

use maos_domain::ports::{IdentityAssertionPort, IdentityError};
use maos_sso::{OidcAlgorithm, OidcVerifier};

const JWKS: &str = "{\"keys\":[{\"kty\":\"EC\",\"crv\":\"P-256\",\"alg\":\"ES256\",\"use\":\"sig\",\"kid\":\"k\",\"x\":\"OSKeJYTcqnaZipMtwVxmdcVqu8dODY9X27QTr7OxOsU\",\"y\":\"vBKwFBmCMOOIbEvXEVk5oQOrc4tfb6XWpEuElmziM5A\"},{\"kty\":\"EC\",\"crv\":\"P-256\",\"alg\":\"ES256\",\"use\":\"sig\",\"kid\":\"hollow\"}]}";

/// `{"alg":"ES256","typ":"JWT"}` - no `kid`.
const NO_KID: &str = "eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCJ9.eyJpc3MiOiJodHRwczovL2lkcC1hLmV4YW1wbGUiLCJhdWQiOiJhdWQiLCJzdWIiOiJhbGljZSIsImV4cCI6OTk5OTk5OTk5OX0.c2ln";
/// `kid` = `no-such-key`.
const UNKNOWN_KID: &str = "eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCIsImtpZCI6Im5vLXN1Y2gta2V5In0.eyJpc3MiOiJodHRwczovL2lkcC1hLmV4YW1wbGUiLCJhdWQiOiJhdWQiLCJzdWIiOiJhbGljZSIsImV4cCI6OTk5OTk5OTk5OX0.c2ln";
/// `kid` = `hollow`: held by the set, but with no key material.
const HOLLOW_KID: &str = "eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCIsImtpZCI6ImhvbGxvdyJ9.eyJpc3MiOiJodHRwczovL2lkcC1hLmV4YW1wbGUiLCJhdWQiOiJhdWQiLCJzdWIiOiJhbGljZSIsImV4cCI6OTk5OTk5OTk5OX0.c2ln";

fn verifier() -> OidcVerifier {
    OidcVerifier::from_static_jwks(
        JWKS,
        &[OidcAlgorithm::Es256],
        &["https://idp-a.example"],
        "aud",
    )
    .expect("static verifier")
}

/// **Plant (one site):** `crates/maos-sso/src/lib.rs`, in `Rules::verify`, the anchor
/// `        let kid = header.kid.ok_or(IdentityError::MalformedAssertion)?;` →
/// `.ok_or(IdentityError::JwksUnavailable)?`. Red: `a_jwt_without_a_kid_is_malformed_not_unavailable`.
#[test]
fn a_jwt_without_a_kid_is_malformed_not_unavailable() {
    let verifier = verifier();
    assert!(verifier.is_healthy());
    assert_eq!(
        verifier.verify(NO_KID).unwrap_err(),
        IdentityError::MalformedAssertion
    );
}

/// **Plant (one site):** `crates/maos-sso/src/lib.rs`, in `verify_real`, the anchor
/// `                    .ok_or(IdentityError::SignatureInvalid)` → `.ok_or(IdentityError::JwksUnavailable)`.
/// Red: this test.
#[test]
fn an_unknown_kid_at_a_healthy_static_verifier_is_an_invalid_credential() {
    let verifier = verifier();
    assert!(verifier.is_healthy());
    let error = verifier.verify(UNKNOWN_KID).unwrap_err();
    assert_eq!(error, IdentityError::SignatureInvalid);
    assert_ne!(error, IdentityError::JwksUnavailable);
}

#[test]
fn a_key_the_set_holds_without_material_stays_unavailable() {
    assert_eq!(
        verifier().verify(HOLLOW_KID).unwrap_err(),
        IdentityError::JwksUnavailable
    );
}
