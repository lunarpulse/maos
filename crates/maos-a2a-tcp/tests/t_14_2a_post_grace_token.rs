//! Story 14-2a / AC4.4 — the promoted-generation §7.2.1.a sentinel, moved into
//! its own test BINARY by Story 15-1 AC6(a) / D-7 (process isolation).
//!
//! WHY A SEPARATE BINARY: the sentinel assertion captures `tracing` output via
//! a thread-local `subscriber::with_default`, but `tracing_core` caches
//! callsite `Interest` **process-globally**. In the shared binary, a
//! co-resident test that traverses the same `router.rs` refusal `warn!`
//! callsite with NO subscriber installed could win the race and fix that
//! callsite's interest to `never`, silently starving this test's capture —
//! measured 26/30 failures at `--test-threads=8` (pre-fix, this box; the
//! story's preflight measured 24/30), 0/30 alone or at 2 threads. A separate
//! binary is a separate PROCESS: no co-resident test can register the callsite
//! first, so the defect is removed by construction rather than scheduled
//! around. D-7's permitted alternative (an explicit `register_callsite`
//! returning `Interest::sometimes()`) was not needed.
//!
//! The scenario itself is unchanged from the original leg: see
//! `t_14_2a_post_grace_journal.rs` for the journal-row assertions that stay
//! there (tests A and B).

mod support;

use std::sync::Arc;
use std::time::Duration;

use maos_a2a_core::router::{A2APeerRouter, A2ATransport};
use maos_a2a_core::tofu::{DurableManifest, ManifestFloor};
use maos_a2a_core::ConsentRuptureSink;
use maos_a2a_core::PeerId;
use maos_a2a_tcp::transport::RefusalClass;
use maos_a2a_tcp::{RefusalEvent, RefusalSide, RefusalSink};
use maos_a2a_tcp::{SanPolicy, TcpA2ATransport, TcpTimeouts, TransportOptions};
use maos_cohort::audit::{
    CohortTransparencyLogSink, PeerIdentityRefusalDigest, RefusalAttribution,
    RefusalClass as DigestClass,
};
use maos_domain::frame::{FramePayload, IacFrame, RuptureReason};
use maos_domain::invariants::i1::IntentClass;
use maos_iac::adapter::transparency_log::{
    FrameFilter, FrameKind as LogFrameKind, PEER_IDENTITY_REFUSALS_INTENT,
};
use maos_iac::adapter::TransparencyLogAdapter;
use maos_spirit_abi::identity::{FrameKind, HostId};
use parking_lot::Mutex;
use support::*;

const MIRA_NONCE: u64 = 1;
const NASH_NONCE: u64 = 2;

#[derive(Default)]
struct RecordingRuptureSink {
    frames: Mutex<Vec<IacFrame>>,
}

impl RecordingRuptureSink {
    fn identity_refusals(&self) -> Vec<IacFrame> {
        self.frames
            .lock()
            .iter()
            .filter(|frame| {
                frame.kind == FrameKind::ConsentRupture
                    && matches!(&frame.payload, FramePayload::ConsentRupture(payload)
                        if payload.rejected.iter().any(|rejection| rejection.reason == RuptureReason::CertPostGraceReject))
            })
            .cloned()
            .collect()
    }
}

impl ConsentRuptureSink for RecordingRuptureSink {
    fn append(&self, frame: &IacFrame) -> Result<(), String> {
        self.frames.lock().push(frame.clone());
        Ok(())
    }
}

/// THE REAL POST-GRACE SCENARIO, built rather than approximated: a window is
/// opened and PROMOTED, so `old` becomes a genuinely RETIRED generation that is
/// still perfectly valid as an X.509 certificate — and then the peer presents
/// it anyway.
///
/// This is the case §7.2.1.a is about, and measurement says it arrives as a
/// PIN MISMATCH, not as an expiry: the retired leaf's dates are fine, it is the
/// PIN that moved. The refusal must still be a queryable row.
///
/// The durable `ConsentRupture` preserves the typed post-grace reason; the
/// existing tracing surface separately exposes the documented detail token.
#[test]
fn t_14_2a_a_promoted_generation_makes_the_retired_leaf_a_queryable_refusal() {
    let clock = Clock::capture();
    let ca = mk_ca(&clock, "ca-rotation");
    // Both generations have a valid configured-CA chain and the same known
    // peer SAN. Only the pin moves.
    let retired = peer_leaf(&ca, &clock, "host_a");
    let incoming = peer_leaf(&ca, &clock, "host_a");
    let nash_leaf = peer_leaf(&ca, &clock, "host_b");
    // The existing tracing surface, captured: `journal_peer_identity_refusal`
    // warns the refusal detail on every journaled row, and the detail is
    // where the spec's `cert_post_grace_reject` sentinel lives.
    let logged = Arc::new(Mutex::new(Vec::<String>::new()));

    tracing::subscriber::with_default(LogCapture(logged.clone()), || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let pems = write_pem(&nash_leaf, Some(&ca));
            let pin_store = Arc::new(
                maos_persistence::FilePinStore::open(&pems.dir.path().join("pins.json"))
                    .expect("open durable pin fixture"),
            );
            let cfg = tcp_config(
                &pems,
                vec![pin("host_a", &retired.fingerprint, MIRA_NONCE)],
                Duration::from_secs(30),
            );
            let nash = TcpA2ATransport::bind_with_options(
                cfg,
                vec![peer_cfg(
                    "host_a",
                    "tls://127.0.0.1:0",
                    &retired.fingerprint,
                    &[],
                    &["readonly"],
                )],
                NASH_NONCE,
                TcpTimeouts::test_profile(),
                no_retry(),
                Some(clock.unix()),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                Some(pin_store),
                TransportOptions {
                    san: SanPolicy::required("test.local").unwrap(),
                    local_peer_id: Some(PeerId::new("host_b")),
                    ..Default::default()
                },
            )
            .await
            .map(|transport| {
                transport.with_outbound(maos_domain::outbound::fixture::private_stream_policy())
            })
            .expect("bind with required peer SAN");
            let journal = Arc::new(RecordingRuptureSink::default());
            nash.core().install_rupture_sink(journal.clone()).await;
            let nash_addr = nash.local_addr().unwrap();

            // A REAL rotation: open the overlap, then let the grace close it.
            let pins = nash.pins();
            pins.commit_manifest(&DurableManifest {
                floor: ManifestFloor {
                    version: 1,
                    canonical_hash: [1; 32],
                    schema: 1,
                },
                apply_plan: vec![1],
            })
            .expect("activate the v2 durable pin format before rotating");
            let peer = maos_a2a_core::PeerId::new("host_a");
            pins.open_rotation_window(&peer, &incoming.fingerprint)
                .expect("the window opens on a live pin");
            assert!(
                pins.verify_pinned_sync(&peer, &retired.fingerprint).is_ok(),
                "during the overlap the retiring generation is still accepted"
            );
            let promoted = pins
                .close_rotation_window_if(&peer, &incoming.fingerprint)
                .expect("the grace promotes the generation this window opened");
            assert_eq!(
                promoted, retired.fingerprint,
                "and the promotion retires exactly the old generation"
            );
            assert!(pins.has_committed_promotion(&peer));

            // The peer missed the rotation and keeps serving the retired leaf.
            let mira = bind_endpoint(
                &retired,
                Some(&ca),
                MIRA_NONCE,
                vec![pin("host_b", &nash_leaf.fingerprint, NASH_NONCE)],
                vec![peer_cfg(
                    "host_b",
                    &format!("tls://{nash_addr}"),
                    &nash_leaf.fingerprint,
                    &["readonly"],
                    &[],
                )],
                &clock,
                no_retry(),
            )
            .await;

            let result = mira
                .route_outbound(
                    make_frame("host_a", "host_b", IntentClass::Readonly, 1),
                    &HostId("host_b".into()),
                )
                .await;

            assert!(
                result.is_err(),
                "after the grace the retired certificate must not deliver a frame"
            );
            assert_eq!(
                nash.intake_entered(),
                0,
                "and it is refused at TLS, before intake"
            );
            assert!(
                wait_until(
                    || !journal.identity_refusals().is_empty(),
                    Duration::from_secs(2),
                )
                .await,
                "the post-grace refusal MUST leave a queryable row — this is the single \
                 failure mode the whole rotation mechanism exists to produce"
            );
        });
    });

    // THE control assertion: the promoted-generation mismatch path logs the
    // spec's token, verbatim. Before this the token was asserted NOWHERE —
    // removing the sentinel from `transport.rs` was invisible.
    let lines = logged.lock();
    assert!(
        lines
            .iter()
            .any(|line| line.contains("cert_post_grace_reject")),
        "§7.2.1.a requires the refusal to be logged as `cert_post_grace_reject`; \
         captured tracing: {lines:?}"
    );
}

/// Test-side bridge with the same event mapping as the composition root's
/// `RefusalDigestAdapter` (maos-bin cannot be a dev-dependency here): it feeds
/// the REAL cohort digest and keeps the typed events the listener emitted.
struct DigestBridge {
    digest: Arc<PeerIdentityRefusalDigest>,
    events: Mutex<Vec<RefusalEvent>>,
}

impl RefusalSink for DigestBridge {
    fn record(&self, event: &RefusalEvent) {
        self.events.lock().push(event.clone());
        let attribution = match (&event.name, event.authenticated) {
            (None, _) => RefusalAttribution::Unknown,
            (Some(_), true) => RefusalAttribution::Authenticated,
            (Some(_), false) => RefusalAttribution::Claimed,
        };
        let class = match event.class {
            RefusalClass::CertPostGraceReject => DigestClass::PostGrace,
            _ => DigestClass::Unverified,
        };
        self.digest
            .record(event.name.as_deref(), attribution, class);
    }
}

struct PromotedListener {
    nash: TcpA2ATransport,
    journal: Arc<RecordingRuptureSink>,
    bridge: Arc<DigestBridge>,
    _pems: PemFiles,
}

/// A listener whose `host_a` pin has been REALLY promoted (`retired` is now a
/// retired generation), configured with the bounded `RefusalSink` only.
#[allow(clippy::too_many_arguments)]
async fn promoted_listener(
    clock: &Clock,
    ca: &Ca,
    nash_leaf: &Leaf,
    retired: &Leaf,
    incoming: &Leaf,
    san: SanPolicy,
    local_peer_id: Option<PeerId>,
    digest: &Arc<PeerIdentityRefusalDigest>,
) -> PromotedListener {
    let pems = write_pem(nash_leaf, Some(ca));
    let pin_store = Arc::new(
        maos_persistence::FilePinStore::open(&pems.dir.path().join("pins.json"))
            .expect("open durable pin fixture"),
    );
    let bridge = Arc::new(DigestBridge {
        digest: Arc::clone(digest),
        events: Mutex::new(Vec::new()),
    });
    let cfg = tcp_config(
        &pems,
        vec![pin("host_a", &retired.fingerprint, MIRA_NONCE)],
        Duration::from_secs(30),
    );
    let nash = TcpA2ATransport::bind_with_options(
        cfg,
        vec![peer_cfg(
            "host_a",
            "tls://127.0.0.1:0",
            &retired.fingerprint,
            &[],
            &["readonly"],
        )],
        NASH_NONCE,
        TcpTimeouts::test_profile(),
        no_retry(),
        Some(clock.unix()),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Some(pin_store),
        TransportOptions {
            san,
            local_peer_id,
            refusal_sink: Some(bridge.clone()),
            ..Default::default()
        },
    )
    .await
    .map(|transport| {
        transport.with_outbound(maos_domain::outbound::fixture::private_stream_policy())
    })
    .expect("bind with refusal sink");
    let journal = Arc::new(RecordingRuptureSink::default());
    nash.core().install_rupture_sink(journal.clone()).await;

    let pins = nash.pins();
    pins.commit_manifest(&DurableManifest {
        floor: ManifestFloor {
            version: 1,
            canonical_hash: [1; 32],
            schema: 1,
        },
        apply_plan: vec![1],
    })
    .expect("activate the v2 durable pin format before rotating");
    let peer = PeerId::new("host_a");
    pins.open_rotation_window(&peer, &incoming.fingerprint)
        .expect("the window opens on a live pin");
    let promoted = pins
        .close_rotation_window_if(&peer, &incoming.fingerprint)
        .expect("the grace promotes the generation this window opened");
    assert_eq!(promoted, retired.fingerprint);
    assert!(pins.has_committed_promotion(&peer));
    PromotedListener {
        nash,
        journal,
        bridge,
        _pems: pems,
    }
}

/// The configured listener goes EXCLUSIVELY through the `RefusalSink`: the
/// typed post-grace event reaches the real cohort digest and real SQLite log,
/// no per-attempt `ConsentRupture` is journaled, and a flat (`peer_san = off`)
/// listener — which cannot attribute the subject — never claims PostGrace.
#[test]
fn t_14_2a_b_configured_listener_refusals_survive_the_real_digest_and_log() {
    let clock = Clock::capture();
    let ca = mk_ca(&clock, "ca-rotation");
    let retired = peer_leaf(&ca, &clock, "host_a");
    let incoming = peer_leaf(&ca, &clock, "host_a");
    let nash_leaf = peer_leaf(&ca, &clock, "host_b");
    let log_dir = tempfile::tempdir().expect("log dir");
    let log = Arc::new(
        TransparencyLogAdapter::open(&log_dir.path().join("tl.sqlite"), 0)
            .expect("real transparency log opens"),
    );
    let ledger = CohortTransparencyLogSink::new(Arc::clone(&log));
    let digest = Arc::new(PeerIdentityRefusalDigest::new(["host_a"], &log));
    let loopback: std::net::IpAddr = std::net::Ipv4Addr::LOCALHOST.into();

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        // Attributed listener: required SAN names host_a, so the typed refusal
        // is a proven post-grace reject for a configured peer.
        let attributed = promoted_listener(
            &clock,
            &ca,
            &nash_leaf,
            &retired,
            &incoming,
            SanPolicy::required("test.local").unwrap(),
            Some(PeerId::new("host_b")),
            &digest,
        )
        .await;
        // Flat listener: same promoted state, but `peer_san = off` learns no
        // subject from the certificate.
        let flat = promoted_listener(
            &clock,
            &ca,
            &nash_leaf,
            &retired,
            &incoming,
            SanPolicy::default(),
            None,
            &digest,
        )
        .await;

        for listener in [&attributed, &flat] {
            let addr = listener.nash.local_addr().unwrap();
            let mira = bind_endpoint(
                &retired,
                Some(&ca),
                MIRA_NONCE,
                vec![pin("host_b", &nash_leaf.fingerprint, NASH_NONCE)],
                vec![peer_cfg(
                    "host_b",
                    &format!("tls://{addr}"),
                    &nash_leaf.fingerprint,
                    &["readonly"],
                    &[],
                )],
                &clock,
                no_retry(),
            )
            .await;
            let result = mira
                .route_outbound(
                    make_frame("host_a", "host_b", IntentClass::Readonly, 1),
                    &HostId("host_b".into()),
                )
                .await;
            assert!(result.is_err(), "the retired certificate must not deliver");
            assert_eq!(listener.nash.intake_entered(), 0, "refused at TLS");
            assert!(
                wait_until(
                    || !listener.bridge.events.lock().is_empty(),
                    Duration::from_secs(2),
                )
                .await,
                "the configured listener must emit a typed refusal event"
            );
        }

        let attributed_events = attributed.bridge.events.lock().clone();
        assert_eq!(
            attributed_events,
            vec![RefusalEvent {
                side: RefusalSide::Listen,
                name: Some("host_a".to_string()),
                authenticated: false,
                source: Some(loopback),
                class: RefusalClass::CertPostGraceReject,
            }],
            "SAN-attributed, chain-verified, promoted subject is exactly PostGrace"
        );
        let flat_events = flat.bridge.events.lock().clone();
        assert_eq!(
            flat_events,
            vec![RefusalEvent {
                side: RefusalSide::Listen,
                name: None,
                authenticated: false,
                source: Some(loopback),
                class: RefusalClass::PeerIdentityUnverified,
            }],
            "a flat listener has no attribution and is never PostGrace"
        );
        // Exclusivity: the sink path replaced, not supplemented, the
        // per-attempt listener journal.
        for listener in [&attributed, &flat] {
            assert!(
                listener.journal.frames.lock().is_empty(),
                "no per-attempt RuptureSink row for a configured listener"
            );
        }
    });

    // Real digest -> real SQLite, at an injected future process time.
    assert!(
        !digest.flush_due_at(Duration::from_secs(59), &ledger),
        "the digest does not flush inside its minute"
    );
    assert!(
        digest.flush_due_at(Duration::from_secs(60), &ledger),
        "the due digest attempts one append"
    );
    let rows = log
        .query_frames(FrameFilter {
            kind: Some(LogFrameKind::TelemetryEvent),
            intent: Some(PEER_IDENTITY_REFUSALS_INTENT.to_string()),
            ..Default::default()
        })
        .expect("the real log is queryable");
    assert_eq!(rows.len(), 1, "one digest row, got {} rows", rows.len());
    let payload: serde_json::Value =
        serde_json::from_slice(&rows[0].payload_redacted).expect("digest payload is JSON");
    assert_eq!(
        payload,
        serde_json::json!({
            "v": 1,
            "from_ms": 0,
            "to_ms": 60_000,
            "direction": "listen",
            // [name, attribution = Claimed, class = PostGrace, count]
            "buckets": [["host_a", 1, 1, 1]],
            // slot = attribution * 2 + class: Unknown/Unverified is slot 0.
            "overflow": [1, 0, 0, 0, 0, 0],
            "folded": 0,
            "suppressed": 0,
            "failed": 0,
            "saturated": false,
        })
    );
    let ruptures = log
        .query_frames(FrameFilter {
            kind: Some(LogFrameKind::ConsentRupture),
            ..Default::default()
        })
        .expect("the real log is queryable");
    assert!(
        ruptures.is_empty(),
        "no direct per-attempt listener row in the real log"
    );
}

/// Minimal tracing capture for the token assertion above — the same job as
/// the `BufWriter` + `tracing_subscriber::fmt` convention in
/// `maos-a2a-core/tests/cross_host_consent_v1_5.rs`, hand-rolled so this
/// crate's dev-dependencies stay untouched: every event's fields are
/// flattened to one `name=value …` string.
struct LogCapture(Arc<Mutex<Vec<String>>>);

impl tracing::Subscriber for LogCapture {
    fn enabled(&self, _meta: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _attrs: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let mut line = FieldLine(String::new());
        event.record(&mut line);
        self.0.lock().push(line.0);
    }

    fn enter(&self, _span: &tracing::span::Id) {}
    fn exit(&self, _span: &tracing::span::Id) {}
}

/// Flattens one event's fields into `name=value` pairs.
struct FieldLine(String);

impl tracing::field::Visit for FieldLine {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if !self.0.is_empty() {
            self.0.push(' ');
        }
        self.0.push_str(&format!("{}={:?}", field.name(), value));
    }
}
