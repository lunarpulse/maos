#![cfg(all(target_os = "linux", feature = "network"))]
#![forbid(unsafe_code)]

//! Story 35.5 — the request judge's parse state stays bounded by what it reads, not by what a body
//! contains. One 4 MiB request whose irrelevant value is a ~2M-element array must not be
//! materialized. Own test binary so the process high-water mark belongs to this one parse.
//!
//! Plant (NOT applied here): `egress_budget.rs`, `read_fields`: read the body into a
//! `serde_json::Value` first. Red: this test.

use maos_bin::budget_policy::Price;
use maos_bin::egress_budget::{judge, MAX_BODY_BYTES};
use maos_bin::egress_usage::ProviderKind;

/// The process's peak resident set, in bytes.
fn peak_rss() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let kib: usize = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .unwrap()
        .trim()
        .trim_end_matches("kB")
        .trim()
        .parse()
        .unwrap();
    kib * 1024
}

#[test]
fn a_huge_irrelevant_array_does_not_inflate_the_judge() {
    let price = Price {
        in_per_1k: 1,
        out_per_1k: 1,
        max_input_tokens: 100_000_000,
        max_output_tokens: None,
    };
    let head = br#"{"model":"m","max_tokens":1,"x":["#;
    let tail = b"0]}";
    let mut body = head.to_vec();
    // `0,` is two bytes and, materialized as a `Value`, tens of bytes: ~2M elements.
    while body.len() + tail.len() + 2 <= MAX_BODY_BYTES {
        body.extend_from_slice(b"0,");
    }
    body.extend_from_slice(tail);
    assert!(body.len() <= MAX_BODY_BYTES);
    let before = peak_rss();
    let judged = judge(
        ProviderKind::Anthropic,
        "/v1/messages",
        Some("m"),
        |_| Some(price),
        &body,
        false,
        u64::MAX,
    )
    .expect("a valid 4 MiB body is judged");
    assert_eq!(judged.cap, 1);
    let grew = peak_rss().saturating_sub(before);
    assert!(
        grew < 2 * 1024 * 1024,
        "peak grew by {grew} bytes judging a {} byte body",
        body.len()
    );
}
