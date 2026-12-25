use maos_audit::signature::{KeyUse, PinnedKey};

use crate::audit_replay::receipts::{series, ScrubReceipt};

fn key(valid_through_size: Option<u64>) -> PinnedKey {
    let public = ed25519_dalek::SigningKey::from_bytes(&[7u8; 32])
        .verifying_key()
        .to_bytes();
    let mut key = PinnedKey::new("host", public, vec![KeyUse::Receipt]).expect("a key");
    key.valid_through_size = valid_through_size;
    key
}

fn receipt(seq: u64, pc: Option<&str>, replacement: &str, prev: Option<&str>) -> ScrubReceipt {
    ScrubReceipt {
        scrub_seq: seq,
        pc: pc.map(str::to_owned),
        replacement_sha256: replacement.to_owned(),
        prev_replacement_sha256: prev.map(str::to_owned),
        signed_at_size: 10,
        key: key(None),
    }
}

#[test]
fn receipts_that_chain_make_a_series_and_a_broken_chain_is_not_one() {
    let chained = [
        receipt(2, Some("pc"), "b", Some("a")),
        receipt(1, Some("pc"), "a", None),
    ];
    let good = series(&chained, 4);
    assert!(good.usable && good.chain_ok);
    assert_eq!(good.latest.map(|r| r.scrub_seq), Some(2));

    for (what, broken) in [
        (
            "a sequence gap",
            vec![
                receipt(1, Some("pc"), "a", None),
                receipt(3, Some("pc"), "b", Some("a")),
            ],
        ),
        (
            "a wrong previous replacement",
            vec![
                receipt(1, Some("pc"), "a", None),
                receipt(2, Some("pc"), "b", Some("x")),
            ],
        ),
        (
            "two commitments",
            vec![
                receipt(1, Some("pc"), "a", None),
                receipt(2, Some("other"), "b", Some("a")),
            ],
        ),
        (
            "a commitment that goes away",
            vec![
                receipt(1, Some("pc"), "a", None),
                receipt(2, None, "b", Some("a")),
            ],
        ),
    ] {
        let s = series(&broken, 4);
        assert!(s.usable && !s.chain_ok, "{what}");
    }
}

#[test]
fn a_key_bounded_below_the_row_does_not_vouch_for_a_pc_receipt() {
    let mut bounded = receipt(1, Some("pc"), "a", None);
    bounded.key = key(Some(3));
    let joined = [bounded];
    assert!(
        !series(&joined, 3).usable,
        "index 3 is at the bound: not covered"
    );
    assert!(series(&joined, 2).usable, "index 2 is below it");

    // A receipt with no pc declares its own signed_at_size, and the key only has to cover that.
    let mut unbound = receipt(1, None, "a", None);
    unbound.key = key(Some(10));
    unbound.signed_at_size = 11;
    assert!(!series(&[unbound], 0).usable);
}
