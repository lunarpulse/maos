//! Story 43.2 — `seal_at_rest_bound` / `open_at_rest_bound`: the associated-data variant of the at-rest
//! envelope. It is additive: rows sealed by `seal_at_rest` still open, and a ciphertext sealed for one
//! row never opens as another.

#![cfg(not(feature = "kms-fault-inject"))]

use maos_kernel_core::security::RingCryptoProvider;
use maos_secrets::{
    open_at_rest, open_at_rest_bound, seal_at_rest, seal_at_rest_bound, LocalMasterKeyKms,
};

const MASTER_KEY: [u8; 32] = [0xA1; 32];
const PAYLOAD: &[u8] = b"request text with a unique marker 7f3a";

fn kms() -> LocalMasterKeyKms {
    LocalMasterKeyKms::from_master_key(&MASTER_KEY).expect("a 32-byte master key")
}

#[test]
fn bound_seal_opens_only_under_the_same_associated_data() {
    let sealed = seal_at_rest_bound(&kms(), &RingCryptoProvider, b"task-1|request|1", PAYLOAD)
        .expect("seal");
    assert!(!sealed.windows(PAYLOAD.len()).any(|w| w == PAYLOAD));
    assert_eq!(
        open_at_rest_bound(&kms(), b"task-1|request|1", &sealed).expect("same aad opens"),
        PAYLOAD
    );
    for other in [
        &b"task-2|request|1"[..],
        b"task-1|result|1",
        b"task-1|request|2",
    ] {
        assert!(
            open_at_rest_bound(&kms(), other, &sealed).is_err(),
            "a ciphertext must not open under {:?}",
            String::from_utf8_lossy(other)
        );
    }
}

#[test]
fn the_fixed_associated_data_of_the_old_functions_is_unchanged() {
    // A row sealed by the old function still opens by the old function ...
    let old = seal_at_rest(&kms(), &RingCryptoProvider, PAYLOAD).expect("seal");
    assert_eq!(open_at_rest(&kms(), &old).expect("old row opens"), PAYLOAD);
    // ... and is not a bound row, nor is a bound row an old one.
    assert!(open_at_rest_bound(&kms(), b"task-1|request|1", &old).is_err());
    let bound = seal_at_rest_bound(&kms(), &RingCryptoProvider, b"task-1|request|1", PAYLOAD)
        .expect("seal");
    assert!(open_at_rest(&kms(), &bound).is_err());
}
