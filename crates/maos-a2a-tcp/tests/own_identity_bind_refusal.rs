//! Story 23.7 — the transport REFUSES to bind an endpoint whose OWN identity is
//! not valid (`validate_local_identity`, run by `bind_with_options_inner` before
//! the listener exists). One test per refusal class the check implements; each
//! pins that the bind fails with the typed `TcpTransportError::Config`, names
//! the class, and that nothing is left listening on the requested address.
//!
//! The peer-side rejection tests (`t3_t6_security.rs`, `h_guards.rs`) give a
//! node an invalid leaf through the debug-only test seam that SKIPS this check;
//! this file is the one place that pins the strict path itself.

mod support;

use maos_a2a_tcp::TcpTransportError;
use std::net::SocketAddr;
use std::time::Duration;
use support::*;

/// A loopback address that was free a moment ago: bind `:0`, read the port,
/// release it. The refused bind below is asked to use exactly this address.
fn free_loopback_addr() -> SocketAddr {
    let probe = std::net::TcpListener::bind("127.0.0.1:0").expect("probe bind");
    let addr = probe.local_addr().expect("probe addr");
    drop(probe);
    addr
}

/// Strictly bind `own_leaf` at a pre-chosen address; assert the bind is refused
/// with `Config("own identity is not valid for …")` whose text names one of
/// `class_tokens`, then assert a connect to that address is refused (nothing
/// listening). Bounded: the connect is wrapped in a 5 s timeout.
async fn assert_bind_refused(
    own_leaf: &Leaf,
    ca: Option<&Ca>,
    clock: &Clock,
    class_tokens: &[&str],
) {
    let addr = free_loopback_addr();
    let outcome =
        try_bind_endpoint_at(addr, own_leaf, ca, 1, vec![], vec![], clock, no_retry()).await;
    let err = match outcome {
        Ok(_transport) => panic!("bind must be refused for an invalid own identity"),
        Err(e) => e,
    };
    let TcpTransportError::Config(msg) = &err else {
        panic!("refusal must be the typed Config error, got {err:?}");
    };
    assert!(
        msg.starts_with("own identity is not valid for "),
        "refusal must come from the own-identity check, got: {msg}"
    );
    assert!(
        class_tokens.iter().any(|t| msg.contains(t)),
        "refusal must name the class {class_tokens:?}, got: {msg}"
    );

    let dial = tokio::time::timeout(Duration::from_secs(5), tokio::net::TcpStream::connect(addr))
        .await
        .expect("connect attempt must resolve within the bound");
    let io_err = dial.expect_err("nothing may be listening after a refused bind");
    assert_eq!(
        io_err.kind(),
        std::io::ErrorKind::ConnectionRefused,
        "refused bind left a listener behind: {io_err}"
    );
}

/// Red if the `validate_local_identity(..)?` call in `bind_with_options_inner`
/// is removed (the bind then succeeds), or if its `now` is no longer the
/// configured `validation_time` / is replaced by a time inside the leaf's
/// window (the leaf is valid only T0-2h..T0-1h, pinned T0 is outside it).
#[tokio::test]
async fn bind_refuses_expired_own_identity() {
    let clock = Clock::capture();
    let ca = mk_ca(&clock, "ca-good");
    let expired = expired_leaf(&ca, &clock);
    assert_bind_refused(&expired, Some(&ca), &clock, &["CertExpired"]).await;
}

/// EXPIRED own leaf in the pin-only posture (`ca_roots = None`): the validity
/// gate must fire against the leaf's own self-anchor too.
/// Red if `TrustPosture::LeafSelfAnchor` stopped being validated (e.g. the
/// anchor arm in `validate_local_identity` returned `Ok` early).
#[tokio::test]
async fn bind_refuses_expired_own_identity_pin_only() {
    let clock = Clock::capture();
    let expired = mk_self_signed(&clock, -2 * HOUR, -HOUR);
    assert_bind_refused(&expired, None, &clock, &["CertExpired"]).await;
}

/// NOT-YET-VALID own leaf.
/// Red if the `ee.verify_for_usage(..)` loop in `validate_local_identity` is
/// removed or given a time before `not_before`.
#[tokio::test]
async fn bind_refuses_not_yet_valid_own_identity() {
    let clock = Clock::capture();
    let ca = mk_ca(&clock, "ca-good");
    let future = not_yet_valid_leaf(&ca, &clock);
    assert_bind_refused(&future, Some(&ca), &clock, &["CertNotValidYet"]).await;
}

/// WRONG-CA own leaf: well-formed and in-validity, issued by a root the
/// endpoint's own trust roots do not contain.
/// Red if `validate_local_identity` built its anchors from the leaf itself (or
/// skipped `TrustPosture::ChainToRoots`) instead of the configured roots.
#[tokio::test]
async fn bind_refuses_wrong_ca_own_identity() {
    let clock = Clock::capture();
    let ca_good = mk_ca(&clock, "ca-good");
    let ca_evil = mk_ca(&clock, "ca-evil");
    let evil_leaf = mk_leaf_signed_by(&ca_evil, &clock, -HOUR, HOUR);
    assert_bind_refused(
        &evil_leaf,
        Some(&ca_good),
        &clock,
        &["UnknownIssuer", "InvalidSignatureForPublicKey"],
    )
    .await;
}
