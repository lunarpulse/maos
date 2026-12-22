//! Story 35.8 (D-35.8-15 A, epic C-9 compatibility) — a sealed-export bundle written by the
//! v1.1.0 binaries still verifies under the current verifier, and the signature still covers
//! what it covered then. The fixture and how it was made are in `fixtures/v1.1.0/README.md`.

use maos_audit::sealed_export::{verify_bundle, AuditBundle};

fn fixture() -> (AuditBundle, [u8; 32]) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v1.1.0");
    let bundle = serde_json::from_slice(&std::fs::read(dir.join("audit-bundle.json")).unwrap())
        .expect("the v1.1.0 bundle parses as the current AuditBundle");
    let key = hex::decode(
        std::fs::read_to_string(dir.join("exporter.pub"))
            .unwrap()
            .trim(),
    )
    .unwrap()
    .try_into()
    .expect("a 32-byte key");
    (bundle, key)
}

#[test]
fn a_v1_1_0_bundle_verifies_under_its_exporter_key_and_not_under_a_changed_one() {
    let (bundle, key) = fixture();
    assert!(!bundle.entries.is_empty());
    verify_bundle(&bundle, &key).expect("the v1.1.0 export verifies");
    let mut other = key;
    other[0] ^= 1;
    assert!(
        verify_bundle(&bundle, &other).is_err(),
        "another key does not verify it"
    );
}

#[test]
fn the_signature_of_a_v1_1_0_bundle_still_covers_its_entries() {
    let (mut bundle, key) = fixture();
    bundle.entries[0].intent.push('x');
    assert!(
        verify_bundle(&bundle, &key).is_err(),
        "an altered entry no longer verifies"
    );
}
