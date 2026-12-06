#![forbid(unsafe_code)]
//! Story 23-7 (revision 3 AC4, dial side) — the daemon's REAL rupture sink
//! (`journal_rupture_frame`, behind `CohortRuptureLogSink`) journals the envelope-less
//! `ConsentRupture` the transport builds for a peer-identity refusal.
//!
//! The transport-side tests use a recording sink and so never reached this function; a sink that
//! refuses an envelope-less rupture silently dropped every dial-side peer-identity row in a real
//! daemon (the refusal was only traced).

use maos_cohort::{journal_rupture_frame, PEER_IDENTITY_REFUSAL_INTENT};
use maos_domain::frame::{
    ConsentEnvelope, ConsentRupturePayload, FrameAddress, FramePayload, IacFrame, RuptureReason,
    RuptureRejection,
};
use maos_domain::invariants::i1::IntentClass;
use maos_domain::invariants::i3::FrameOrigin;
use maos_domain::invariants::i8::A2AIntent;
use maos_iac::adapter::transparency_log::{FrameFilter, FrameKind, TransparencyLogAdapter};
use maos_spirit_abi::identity::{FrameKind as WireKind, HostId, SpiritId};

fn address(spirit: &str, host: Option<&str>) -> FrameAddress {
    FrameAddress {
        spirit_id: SpiritId::from(spirit),
        host_id: host.map(|host| HostId(host.into())),
        role: None,
    }
}

/// The frame `A2ARouterCore::journal_peer_identity_refusal_with_reason` builds: from the local
/// transport, to the unverified peer hint, with NO consent envelope.
fn transport_rupture(id: u8, direction: &str, reasons: &[RuptureReason]) -> IacFrame {
    let local = address("a2a-transport", None);
    IacFrame {
        frame_id: [id; 16],
        timestamp_ns: 7,
        logical_clock: 0,
        from: local.clone(),
        to: std::iter::once(address(direction, Some("host-r"))).collect(),
        kind: WireKind::ConsentRupture,
        intent: IntentClass::HighPrivilege,
        payload: FramePayload::ConsentRupture(ConsentRupturePayload {
            rupture_id: [id; 16],
            original_frame_id: [id; 16],
            original_kind: WireKind::ConsentRupture,
            accepted: vec![],
            rejected: reasons
                .iter()
                .map(|reason| RuptureRejection {
                    address: local.clone(),
                    reason: *reason,
                })
                .collect(),
            ruptured_at_ns: 7,
        }),
        auto_marker: FrameOrigin::SpiritAuto,
        consent_envelope: None,
        intent_lineage: Default::default(),
    }
}

fn rupture_rows(log: &TransparencyLogAdapter) -> Vec<(String, String, String)> {
    log.query_frames(FrameFilter {
        kind: Some(FrameKind::ConsentRupture),
        ..Default::default()
    })
    .expect("query the rupture rows")
    .into_iter()
    .map(|row| {
        (
            row.intent,
            row.to_spirit_id,
            String::from_utf8_lossy(&row.payload_redacted).into_owned(),
        )
    })
    .collect()
}

// Fails if the sink again refuses an envelope-less peer-identity rupture (no row), if the stable
// intent or the typed reason is not stored, or if the destination the transport recorded is lost.
#[test]
fn a_dial_side_peer_identity_rupture_without_an_envelope_is_journaled_with_its_typed_reason() {
    let log = TransparencyLogAdapter::open_in_memory(9);
    journal_rupture_frame(
        &log,
        &transport_rupture(1, "dial", &[RuptureReason::PeerIdentityUnverified]),
    )
    .expect("a dial-side peer-identity rupture is journaled");
    journal_rupture_frame(
        &log,
        &transport_rupture(2, "dial", &[RuptureReason::CertPostGraceReject]),
    )
    .expect("a post-grace rupture is journaled");

    let rows = rupture_rows(&log);
    assert_eq!(rows.len(), 2, "one row per refused attempt: {rows:?}");
    assert!(rows
        .iter()
        .all(|(intent, to, _)| intent == PEER_IDENTITY_REFUSAL_INTENT && to == "dial@host-r"));
    assert!(rows
        .iter()
        .any(|(_, _, payload)| payload.contains("peer_identity_unverified")));
    assert!(rows
        .iter()
        .any(|(_, _, payload)| payload.contains("cert_post_grace_reject")));
}

// Fails if the fallback is applied to a listen-side refusal: R3 §4 allows no per-listen-refusal
// kind-22 row (the bounded digest owns it), so a composition with no digest sink must still
// refuse here instead of writing one unbounded row per unauthenticated source.
#[test]
fn a_listen_side_peer_identity_rupture_gets_no_row() {
    let log = TransparencyLogAdapter::open_in_memory(9);
    for reason in [
        RuptureReason::PeerIdentityUnverified,
        RuptureReason::CertPostGraceReject,
    ] {
        let frame = transport_rupture(6, "listen", &[reason]);
        assert!(journal_rupture_frame(&log, &frame).is_err());
    }
    assert!(rupture_rows(&log).is_empty());
}

// Fails if the reserved transport intent can be carried by a peer-authored envelope: a consent
// denial keeps the denied frame's envelope, so without this guard a peer could cause a row that
// looks like a local peer-identity refusal.
#[test]
fn an_enveloped_rupture_cannot_use_the_reserved_transport_intent() {
    let log = TransparencyLogAdapter::open_in_memory(9);
    let peer = address("peer", Some("host-b"));
    let mut forged = transport_rupture(7, "dial", &[RuptureReason::IntentAllowlistMismatch]);
    forged.consent_envelope = Some(ConsentEnvelope::with_fine_grained_intent(
        peer,
        A2AIntent::new(PEER_IDENTITY_REFUSAL_INTENT),
    ));
    assert!(journal_rupture_frame(&log, &forged).is_err());
    assert!(rupture_rows(&log).is_empty());

    // Control: the same denial under an ordinary intent still journals under that intent.
    let mut ordinary = transport_rupture(8, "dial", &[RuptureReason::IntentAllowlistMismatch]);
    ordinary.consent_envelope = Some(ConsentEnvelope::with_fine_grained_intent(
        address("peer", Some("host-b")),
        A2AIntent::new("diagnosis-handoff:read-only-evidence"),
    ));
    journal_rupture_frame(&log, &ordinary).expect("an ordinary denial is journaled");
    let rows = rupture_rows(&log);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "diagnosis-handoff:read-only-evidence");
}

// Fails if the fallback is widened beyond peer-identity reasons (a denial would then be journaled
// without its denied intent) or weakened from "every rejection" to "any rejection".
#[test]
fn an_envelope_less_rupture_that_is_not_purely_peer_identity_is_still_refused() {
    let log = TransparencyLogAdapter::open_in_memory(9);
    let allowlist = transport_rupture(3, "dial", &[RuptureReason::IntentAllowlistMismatch]);
    assert!(journal_rupture_frame(&log, &allowlist).is_err());
    let mixed = transport_rupture(
        4,
        "dial",
        &[
            RuptureReason::PeerIdentityUnverified,
            RuptureReason::IntentAllowlistMismatch,
        ],
    );
    assert!(journal_rupture_frame(&log, &mixed).is_err());
    let empty = transport_rupture(5, "dial", &[]);
    assert!(journal_rupture_frame(&log, &empty).is_err());
    assert!(
        rupture_rows(&log).is_empty(),
        "a refused rupture leaves no row"
    );
}
