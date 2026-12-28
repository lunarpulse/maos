//! Story 43.9 — the offline-verify legs of holes 6 and 7. Each drives its production accept path (the operator door;
//! the A2A authority) over scratch state and judges from the store ledger and the log.

use maos_bin::effective_settings::EffectiveSettings;
use maos_bin::verify::leg_ids;
use maos_bin::verify_exercises::SPECS;

fn passes(id: &str) {
    assert!(leg_ids().contains(&id));
    let leg = SPECS
        .iter()
        .find(|spec| spec.id == id)
        .expect("the leg is in SPECS");
    let scratch = tempfile::tempdir().unwrap();
    let measured = (leg.produce)(
        scratch.path(),
        &EffectiveSettings::from_vars(std::iter::empty()),
    )
    .expect("measurable");
    assert_eq!(measured.judged, Ok(()), "{}", measured.evidence);
}

#[test]
fn the_door_leg_passes() {
    passes("claim.hole6.door_idempotency");
}

#[cfg(feature = "network")]
#[test]
fn the_peer_leg_passes() {
    passes("claim.hole7.a2a_message_id");
}
