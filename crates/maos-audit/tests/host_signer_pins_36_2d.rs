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

#[test]
fn the_signer_refuses_to_record_a_head_that_does_not_extend_its_last() {
    use maos_audit::host_signer::HostEvidenceSigner;
    use maos_tlog::signer::{SignedHead, Signer};
    use maos_tlog::signer_state::{self, Head, Phase, ReadOutcome};

    let dir = tempfile::tempdir().expect("dir");
    let log_id = [0x11; 16];
    let mut state = SignerState::bootstrap(log_id);
    state.phase = Phase::Active;
    let mut tree = maos_tlog::Frontier::new();
    for i in 0..10u8 {
        tree.append_leaf([i; 32]);
    }
    let kept_root = tree.root();
    state.last = Some(Head {
        size: 10,
        root: kept_root,
        frontier: tree.to_bytes(),
    });
    signer_state::write(dir.path(), &state).expect("state");
    let signer = HostEvidenceSigner::new(dir.path().to_path_buf(), None, Box::new(|| Ok([5; 32])));
    let record = |size: u64, root: [u8; 32]| {
        signer.persist_state(&SignedHead {
            log_id: &log_id,
            size,
            root: &root,
            frontier: &[1, 2, 3],
        })
    };
    assert!(record(9, [8; 32]).is_err(), "a smaller size");
    assert!(
        record(10, [8; 32]).is_err(),
        "another root for the same size"
    );
    let ReadOutcome::State(kept) = signer_state::read(dir.path()) else {
        panic!("the file is still there");
    };
    assert_eq!(kept.last.map(|h| (h.size, h.root)), Some((10, kept_root)));
    assert!(record(11, [9; 32]).is_ok());
}
