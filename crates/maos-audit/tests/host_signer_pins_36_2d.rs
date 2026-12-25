//! Story 36.2-D: the trust-file pins a signer state implies (E36-REQ-183).

use maos_audit::host_signer::pins_from_state;
use maos_audit::signature::KeyUse;
use maos_tlog::signer_state::{KeyRecord, SignerState};

const ORIGIN: &str = "maos/tlog/v1/00112233445566778899aabbccddeeff";

fn key(seed: u8, uses: &[&str], stopped_at_size: Option<u64>) -> KeyRecord {
    let signing = ed25519_dalek::SigningKey::from_bytes(&[seed; 32]);
    KeyRecord {
        public_key: signing.verifying_key().to_bytes(),
        algorithm: "Ed25519".into(),
        uses: uses.iter().map(|u| (*u).to_owned()).collect(),
        stopped_at_size,
    }
}

#[test]
fn a_stopped_evidence_key_is_bounded_by_size_and_a_stopped_manifest_key_is_retired() {
    let mut state = SignerState::bootstrap([0x11; 16]);
    state.keys = vec![
        key(1, &["checkpoint", "receipt"], Some(40)),
        key(2, &["checkpoint", "receipt"], None),
        key(3, &["manifest"], Some(7)),
    ];
    let pins = pins_from_state(ORIGIN, &state).expect("pins");
    assert_eq!(pins.len(), 3);
    assert_eq!(pins[0].valid_through_size, Some(40));
    assert_eq!(pins[0].retired, None);
    assert_eq!(pins[1].valid_through_size, None);
    assert_eq!(pins[2].retired, Some(true));
    assert_eq!(pins[2].valid_through_size, None);
    assert!(pins[2].uses.contains(&KeyUse::Manifest));
}
