#![cfg(feature = "network")]
#![forbid(unsafe_code)]
#![allow(dead_code)]

//! Story 23-7 (R3 §4, C6) — a digest reply gets ONE bounded attempt and is serviced off the
//! daemon's single service loop. Driven through the production `DigestReplyPump`, the real
//! `CohortDigestDistributor` and a real `CohortManifestState`; only the router (the network) is a
//! double.

#[path = "support/rotation_23_7.rs"]
mod rotation_23_7;
#[path = "support/rotation_daemon_14_2a.rs"]
mod rotation_daemon;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use maos_a2a_core::router::A2APeerRouter;
use maos_a2a_core::{
    A2AError, A2AJsonRpcRequest, A2AJsonRpcResponse, DigestReadPort, PeerCertFingerprint,
    COHORT_INTENT_DIGEST_READ,
};
use maos_bin::cert_rotation::{DigestReplyPump, FailureLog, DIGEST_REPLY_FAILURE_LOG_INTERVAL};
use maos_cohort::{
    CohortDigestDistributor, CohortManifestState, DigestReadControl, DigestSummary,
    InMemoryCohortAuditSink, PinnedAuthorityKeys,
};
use maos_domain::frame::{ConsentEnvelope, FrameAddress, FramePayload, IacFrame};
use maos_domain::invariants::i1::IntentClass;
use maos_domain::invariants::i13::IntentLineage;
use maos_domain::invariants::i3::FrameOrigin;
use maos_domain::invariants::i8::A2AIntent;
use maos_spirit_abi::identity::{FrameKind, HostId, SpiritId};
use tokio::task::JoinSet;

const BOUND: Duration = Duration::from_secs(10);

/// Counts every dial per destination; `host-b` never answers when `block_b` is set.
struct Router {
    calls: Mutex<Vec<String>>,
    block_b: bool,
}

impl Router {
    fn calls_to(&self, peer: &str) -> usize {
        self.calls
            .lock()
            .expect("calls")
            .iter()
            .filter(|called| called.as_str() == peer)
            .count()
    }
}

#[async_trait::async_trait]
impl A2APeerRouter for Router {
    async fn route_outbound(&self, _frame: IacFrame, peer: &HostId) -> Result<(), A2AError> {
        self.calls
            .lock()
            .expect("calls")
            .push(peer.as_str().to_string());
        if self.block_b && peer.as_str() == "host-b" {
            std::future::pending::<()>().await;
        }
        Err(A2AError::TransportFailed("unreachable requester".into()))
    }

    async fn handle_intake(&self, _request: A2AJsonRpcRequest) -> A2AJsonRpcResponse {
        unreachable!("the reply pump never takes intake")
    }
}

fn fingerprint(seed: u8) -> PeerCertFingerprint {
    PeerCertFingerprint::parse(&format!("sha256:{}", format!("{seed:02x}").repeat(32)))
        .expect("fixture fingerprint")
}

fn request_frame(from: &str, request_id: &str) -> IacFrame {
    let sender = FrameAddress {
        spirit_id: SpiritId::from("orchestrator"),
        host_id: Some(HostId(from.into())),
        role: None,
    };
    let control = DigestReadControl::Request {
        request_id: request_id.into(),
        scope: "daily".into(),
        delegation: None,
    };
    IacFrame {
        frame_id: [3; 16],
        timestamp_ns: 0,
        logical_clock: 1,
        from: sender.clone(),
        to: smallvec::smallvec![FrameAddress {
            spirit_id: SpiritId::from("orchestrator"),
            host_id: Some(HostId("host-a".into())),
            role: None,
        }],
        kind: FrameKind::TelemetryEvent,
        intent: IntentClass::Readonly,
        payload: FramePayload::TelemetryEvent(control.telemetry_payload().expect("payload")),
        auto_marker: FrameOrigin::SpiritAuto,
        consent_envelope: Some(ConsentEnvelope::with_fine_grained_intent(
            sender,
            A2AIntent::new(COHORT_INTENT_DIGEST_READ),
        )),
        intent_lineage: IntentLineage::default(),
    }
}

struct Fixture {
    state: Arc<CohortManifestState>,
    router: Arc<Router>,
    distributor: Arc<CohortDigestDistributor>,
    summary: DigestSummary,
}

fn fixture(block_b: bool) -> Fixture {
    let members = [
        ("host-a", fingerprint(0xa1)),
        ("host-b", fingerprint(0xb1)),
        ("host-c", fingerprint(0xc1)),
    ];
    let signed = rotation_23_7::manifest(
        1,
        rotation_23_7::LEASE_SECS,
        &members
            .iter()
            .map(|(host, fp)| (*host, fp))
            .collect::<Vec<_>>(),
    );
    let state = Arc::new(
        CohortManifestState::load(
            HostId("host-a".into()),
            &signed,
            PinnedAuthorityKeys::from_keys(vec![rotation_23_7::authority().verifying_key()])
                .expect("pinned authority"),
            Arc::new(InMemoryCohortAuditSink::default()),
        )
        .expect("manifest loads"),
    );
    let router = Arc::new(Router {
        calls: Mutex::new(Vec::new()),
        block_b,
    });
    let as_router: Arc<dyn A2APeerRouter> = router.clone();
    let distributor = Arc::new(CohortDigestDistributor::new(
        Arc::clone(&state),
        as_router,
        FrameAddress {
            spirit_id: SpiritId::from("orchestrator"),
            host_id: Some(HostId("host-a".into())),
            role: None,
        },
    ));
    Fixture {
        state,
        router,
        distributor,
        summary: DigestSummary::default(),
    }
}

fn admit(fixture: &Fixture, from: &str, request_id: &str) {
    fixture
        .state
        .note_admitted_request(
            &HostId(from.into()),
            request_id,
            &request_frame(from, request_id),
        )
        .expect("request admitted");
}

async fn settle(jobs: &mut JoinSet<()>) {
    tokio::time::timeout(BOUND, async {
        while let Some(joined) = jobs.join_next().await {
            joined.expect("a reply pass ends cleanly");
        }
    })
    .await
    .expect("every reply pass ends within its bound");
}

// Fails if a failed reply is requeued (the old behaviour redialed it on every 10 ms tick, forever):
// each destination must be dialed exactly once however many ticks follow, the obligation must be
// gone, and its reply capability released.
#[tokio::test]
async fn a_failed_reply_gets_one_attempt_and_is_never_requeued() {
    let f = fixture(false);
    admit(&f, "host-b", "req-b-1");
    admit(&f, "host-c", "req-c-1");
    let pump = Arc::new(DigestReplyPump::new());
    let mut jobs = JoinSet::new();
    for _ in 0..8 {
        pump.pump(&f.state, &f.distributor, &f.summary, &mut jobs);
        settle(&mut jobs).await;
    }
    assert_eq!(f.router.calls_to("host-b"), 1, "one attempt, no retry");
    assert_eq!(f.router.calls_to("host-c"), 1, "one attempt, no retry");
    assert!(!f.state.digest_replies_pending(), "nothing left to redial");
    assert!(
        !f.state
            .authorize_reply_send(&HostId("host-b".into()), "req-b-1"),
        "an abandoned reply keeps no send capability"
    );
}

// Fails if reply servicing is awaited by the caller (the service loop): with an unreachable
// requester the pump must return at once, run at most one pass at a time, and release its slot
// when the pass is cancelled so later replies are served.
#[tokio::test]
async fn an_unreachable_requester_never_blocks_the_pump_caller() {
    let f = fixture(true);
    admit(&f, "host-b", "req-b-1");
    let pump = Arc::new(DigestReplyPump::new());
    let mut jobs = JoinSet::new();

    tokio::time::timeout(BOUND, async {
        pump.pump(&f.state, &f.distributor, &f.summary, &mut jobs);
    })
    .await
    .expect("pumping returns while the requester never answers");
    assert_eq!(jobs.len(), 1);

    // The loop keeps ticking: a second tick, with a new reply owed, starts no second pass.
    admit(&f, "host-c", "req-c-1");
    for _ in 0..5 {
        pump.pump(&f.state, &f.distributor, &f.summary, &mut jobs);
        tokio::task::yield_now().await;
    }
    assert_eq!(jobs.len(), 1, "one pass in flight at a time");
    assert_eq!(f.router.calls_to("host-b"), 1);
    assert_eq!(f.router.calls_to("host-c"), 0);

    // Cancelling the stuck pass (daemon shutdown or abort) frees the slot. The pass had already
    // drained host-c's reply, so cancellation abandons it AND releases its grant (no leak).
    jobs.abort_all();
    while jobs.join_next().await.is_some() {}
    assert!(
        !f.state
            .authorize_reply_send(&HostId("host-c".into()), "req-c-1"),
        "a cancelled pass leaks no reply capability"
    );
    admit(&f, "host-c", "req-c-2");
    pump.pump(&f.state, &f.distributor, &f.summary, &mut jobs);
    settle(&mut jobs).await;
    assert_eq!(f.router.calls_to("host-c"), 1, "the slot was released");
}

// Fails if the failure log is not bounded per destination and in size.
#[test]
fn failure_lines_are_at_most_one_per_destination_per_interval_in_a_bounded_table() {
    let mut log = FailureLog::default();
    let t0 = Instant::now();
    assert!(log.admit("host-b", t0));
    assert!(!log.admit("host-b", t0 + Duration::from_secs(1)));
    assert!(log.admit("host-c", t0 + Duration::from_secs(1)));
    assert!(log.admit("host-b", t0 + DIGEST_REPLY_FAILURE_LOG_INTERVAL));

    let mut full = FailureLog::default();
    let admitted = (0..1000)
        .filter(|index| full.admit(&format!("peer-{index}"), t0))
        .count();
    assert!(admitted <= 64, "the table is bounded: {admitted}");
}
