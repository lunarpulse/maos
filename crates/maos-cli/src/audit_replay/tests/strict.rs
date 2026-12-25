//! Reading rules shared with the standalone verifier that need no bundle: the receipt grammar and
//! the strict JSON check.

use crate::audit_replay::limits::Limits;
use crate::audit_replay::receipts::{fields, SCRUB};

fn scrub_body(log_id: &str, frame_id: &str, seq: &str) -> String {
    format!(
        "maos.receipt.scrub.v1\nlog_id={log_id}\ninsertion_id=7\nframe_id={frame_id}\n\
         scrub_seq={seq}\npc=none\nreplacement_sha256={}\nprev_replacement_sha256=none\n\
         signed_at_size=9\n",
        "a".repeat(64)
    )
}

#[test]
fn a_hex_field_of_decimal_digits_is_no_number_and_is_never_an_input_limit() {
    // 32 decimal digits are more than the 20-digit limit, and still a valid `h32`.
    let digits = "1234567890".repeat(4);
    let (log_id, frame_id) = (&digits[..32], &digits[..32]);
    let body = scrub_body(log_id, frame_id, "1");
    let map = fields(&body, "scrub", SCRUB, 20)
        .expect("no input limit")
        .expect("the grammar holds");
    assert_eq!(map["frame_id"], frame_id);
    // A decimal field of 21 digits is the limit.
    let body = scrub_body(log_id, frame_id, &"1".repeat(21));
    assert!(fields(&body, "scrub", SCRUB, 20).is_err());
}

#[test]
fn a_receipt_number_with_a_leading_zero_breaks_the_grammar() {
    let body = scrub_body(&"b".repeat(32), &"c".repeat(32), "01");
    assert!(fields(&body, "scrub", SCRUB, 20)
        .expect("no limit")
        .is_none());
    let body = scrub_body(&"b".repeat(32), &"c".repeat(32), "0");
    assert!(fields(&body, "scrub", SCRUB, 20)
        .expect("no limit")
        .is_some());
}

#[test]
fn a_boolean_is_no_number_and_a_fraction_or_exponent_is() {
    let limits = Limits::default();
    limits
        .check_strict(br#"{"a":true,"b":[false,null],"c":-5,"d":"1e5"}"#, "x")
        .expect("true and false hold an e and are not numbers");
    for bad in [&br#"{"a":1.5}"#[..], br#"{"a":1e5}"#, br#"{"a":-0}"#] {
        assert!(limits.check_strict(bad, "x").is_err());
    }
}
