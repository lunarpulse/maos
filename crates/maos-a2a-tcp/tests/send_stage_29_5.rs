//! Story 29.5 fix round — the typed send stage across the `A2ARouter` port: a refusal raised
//! before any attempt that could have written to a socket is marked
//! `CrossHostNotTransmitted`; a failure after an attempt started is not.

mod support;

use maos_domain::iac_bus_types::IacBusError;
use maos_domain::invariants::i1::IntentClass;
use maos_domain::ports::a2a::A2ARouter;
use maos_spirit_abi::identity::HostId;
use support::*;

async fn mira_with_dead_peer(send: &[&str]) -> maos_a2a_tcp::TcpA2ATransport {
    let clock = Clock::capture();
    let ca = mk_ca(&clock, "ca-stage");
    let mira_leaf = valid_leaf(&ca, &clock);
    let nash_leaf = valid_leaf(&ca, &clock);
    bind_endpoint(
        &mira_leaf,
        Some(&ca),
        1,
        vec![pin("host_b", &nash_leaf.fingerprint, 2)],
        vec![peer_cfg(
            "host_b",
            &dead_endpoint(),
            &nash_leaf.fingerprint,
            send,
            &[],
        )],
        &clock,
        no_retry(),
    )
    .await
}

#[tokio::test]
async fn a_refusal_before_any_attempt_is_marked_not_transmitted() {
    // Send policy refuses the intent before anything is dialed.
    let mira = mira_with_dead_peer(&[]).await;
    let refused = A2ARouter::route_outbound(
        &mira,
        make_frame("host_a", "host_b", IntentClass::Readonly, 1),
        &HostId("host_b".into()),
    )
    .await
    .expect_err("an empty send allowlist refuses");
    assert!(
        matches!(&refused, IacBusError::CrossHostNotTransmitted(inner)
            if matches!(**inner, IacBusError::CrossHostIntentDenied { .. })),
        "{refused:?}"
    );
    // A destination with no configured peer fails before any attempt too.
    let unknown = A2ARouter::route_outbound(
        &mira,
        make_frame("host_a", "host_z", IntentClass::Readonly, 2),
        &HostId("host_z".into()),
    )
    .await
    .expect_err("an unconfigured peer is refused");
    assert!(
        matches!(unknown, IacBusError::CrossHostNotTransmitted(_)),
        "{unknown:?}"
    );
}

#[tokio::test]
async fn a_failure_after_an_attempt_started_is_not_marked() {
    let mira = mira_with_dead_peer(&["readonly"]).await;
    let failed = A2ARouter::route_outbound(
        &mira,
        make_frame("host_a", "host_b", IntentClass::Readonly, 3),
        &HostId("host_b".into()),
    )
    .await
    .expect_err("nothing listens on the dead endpoint");
    assert!(
        !matches!(failed, IacBusError::CrossHostNotTransmitted(_)),
        "a started attempt may have written: {failed:?}"
    );
}
