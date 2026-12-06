//! Story 23-5 / D-23-5-10 A — the shared consent entry `A2ARouterCore::admit_external`.
//!
//! An authenticated external A2A v1.0 peer has no cohort `A2APeerConfig` and no TOFU pin;
//! it passes the SAME consent chain (granter, expiry, fail-closed classification,
//! accept-allowlist with its rupture row) the cohort intake runs. Cohort-only intents are
//! never admitted. The cohort intake behaviour is covered, unchanged, by the existing
//! suites (`fail_closed_8_8`, `cross_host_consent_v1_5`, `cohort_consent_*`).

use maos_a2a_core::cohort::ConsentRuptureSink;
use maos_a2a_core::{
    A2ARouterCore, ConsentAllowlists, ConsentRefusalKind, ExternalPeerConsent,
    InMemoryTofuPinStore, RESERVED_INTENT_REISSUE,
};
use maos_domain::frame::{
    ConsentEnvelope, ConsentRecall, FrameAddress, FramePayload, IacFrame, PosturePreferences,
    TaskAssignPayload,
};
use maos_domain::invariants::i1::IntentClass;
use maos_domain::invariants::i13::IntentLineage;
use maos_domain::invariants::i3::FrameOrigin;
use maos_domain::invariants::i8::A2AIntent;
use maos_spirit_abi::identity::{FrameKind, HostId, SpiritId};
use smallvec::smallvec;
use std::sync::{Arc, Mutex};

const SEND: &str = "a2a-task:send";

#[derive(Default)]
struct Sink(Mutex<Vec<IacFrame>>);

impl ConsentRuptureSink for Sink {
    fn append(&self, frame: &IacFrame) -> Result<(), String> {
        self.0.lock().unwrap().push(frame.clone());
        Ok(())
    }
}

fn accept(intents: &[&str]) -> ConsentAllowlists {
    ConsentAllowlists {
        send_allowlist: vec![],
        accept_allowlist: intents.iter().map(|s| A2AIntent::new(*s)).collect(),
    }
}

fn frame(intent: Option<&str>, granter_host: &str, valid_until_ns: Option<u64>) -> IacFrame {
    let from = FrameAddress {
        spirit_id: SpiritId::from("a2a-peer"),
        host_id: Some(HostId("peer-1".into())),
        role: None,
    };
    IacFrame {
        frame_id: [3u8; 16],
        timestamp_ns: 0,
        logical_clock: 0,
        from: from.clone(),
        to: smallvec![FrameAddress {
            spirit_id: SpiritId::from("mira"),
            host_id: None,
            role: None,
        }],
        kind: FrameKind::TaskAssign,
        intent: IntentClass::Readonly,
        payload: FramePayload::TaskAssign(TaskAssignPayload {
            goal: "g".into(),
            scope: vec![],
            success_criteria: "ok".into(),
            posture_preferences: PosturePreferences::default(),
            prior_distillate_ref: None,
        }),
        auto_marker: FrameOrigin::SpiritAuto,
        consent_envelope: intent.map(|s| ConsentEnvelope {
            consent_id: [0u8; 16],
            granter: FrameAddress {
                host_id: Some(HostId(granter_host.into())),
                ..from
            },
            timestamp_ns: 0,
            intent_class: Some(A2AIntent::new(s)),
            valid_until_ns,
            recall: ConsentRecall::Full,
        }),
        intent_lineage: IntentLineage::default(),
    }
}

fn core() -> A2ARouterCore {
    // No cohort peer is configured: the external entry must not need one.
    A2ARouterCore::new(vec![], Arc::new(InMemoryTofuPinStore::new()))
}

async fn refusal(
    core: &A2ARouterCore,
    allow: &ConsentAllowlists,
    f: &IacFrame,
) -> ConsentRefusalKind {
    core.admit_external(
        ExternalPeerConsent {
            peer: "acme",
            allowlists: allow,
        },
        f,
    )
    .await
    .expect_err("must be refused")
    .kind
}

#[tokio::test]
async fn allowlisted_intent_is_admitted_without_cohort_peer_or_pin() {
    let core = core();
    let allow = accept(&[SEND]);
    core.admit_external(
        ExternalPeerConsent {
            peer: "acme",
            allowlists: &allow,
        },
        &frame(Some(SEND), "peer-1", None),
    )
    .await
    .expect("admitted");
}

#[tokio::test]
async fn denial_earns_a_rupture_before_the_refusal() {
    let core = core();
    let sink = Arc::new(Sink::default());
    core.install_rupture_sink(sink.clone()).await;
    let kind = refusal(
        &core,
        &accept(&["a2a-task:read"]),
        &frame(Some(SEND), "peer-1", None),
    )
    .await;
    assert_eq!(kind, ConsentRefusalKind::Denied);
    assert_eq!(sink.0.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn missing_rupture_sink_fails_closed() {
    let core = core();
    let kind = refusal(&core, &accept(&[]), &frame(Some(SEND), "peer-1", None)).await;
    assert_eq!(kind, ConsentRefusalKind::RuptureFailed);
}

#[tokio::test]
async fn admission_writes_no_rupture() {
    let core = core();
    let sink = Arc::new(Sink::default());
    core.install_rupture_sink(sink.clone()).await;
    let allow = accept(&[SEND]);
    core.admit_external(
        ExternalPeerConsent {
            peer: "acme",
            allowlists: &allow,
        },
        &frame(Some(SEND), "peer-1", None),
    )
    .await
    .expect("admitted");
    assert!(sink.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn granter_mismatch_unclassified_and_expiry_refuse_before_the_allowlist() {
    let core = core();
    let sink = Arc::new(Sink::default());
    core.install_rupture_sink(sink.clone()).await;
    let allow = accept(&[SEND]);
    assert_eq!(
        refusal(&core, &allow, &frame(Some(SEND), "someone-else", None)).await,
        ConsentRefusalKind::GranterMismatch
    );
    assert_eq!(
        refusal(&core, &allow, &frame(None, "peer-1", None)).await,
        ConsentRefusalKind::Unclassified
    );
    assert_eq!(
        refusal(&core, &allow, &frame(Some("Not Canonical"), "peer-1", None)).await,
        ConsentRefusalKind::Unclassified
    );
    // valid_until_ns = 1 is long past the wall clock.
    assert_eq!(
        refusal(&core, &allow, &frame(Some(SEND), "peer-1", Some(1))).await,
        ConsentRefusalKind::Expired
    );
    assert!(
        sink.0.lock().unwrap().is_empty(),
        "form refusals write no rupture"
    );
}

#[tokio::test]
async fn cohort_only_intents_are_never_admitted_even_if_allowlisted() {
    let core = core();
    let sink = Arc::new(Sink::default());
    core.install_rupture_sink(sink.clone()).await;
    for intent in [
        RESERVED_INTENT_REISSUE,
        maos_a2a_core::RESERVED_INTENT_HALT_RECEIPT,
        maos_a2a_core::COHORT_INTENT_DIGEST_READ,
        maos_a2a_core::COHORT_INTENT_COLLECTIVE_SHARE,
        maos_a2a_core::CROSS_TEAM_COLLECTIVE_ERASE_INTENT,
    ] {
        let kind = refusal(
            &core,
            &accept(&[intent]),
            &frame(Some(intent), "peer-1", None),
        )
        .await;
        assert_eq!(kind, ConsentRefusalKind::Denied, "{intent}");
    }
    assert_eq!(sink.0.lock().unwrap().len(), 5);
}
