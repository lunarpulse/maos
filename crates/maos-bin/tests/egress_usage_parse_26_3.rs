#![cfg(all(target_os = "linux", feature = "network"))]
#![forbid(unsafe_code)]

//! Story 26.3 — the usage reader's parse state stays bounded by what it reads, not by what a reply
//! contains. One sub-4-MiB object whose irrelevant value is a ~2M-element array must not be
//! materialized. Own test binary so the process high-water mark belongs to this one parse.
//!
//! Plant (NOT applied here): `egress_usage.rs`, `Reader::parse`: `from_slice::<Doc>(bytes)` →
//! `from_slice::<serde_json::Value>(bytes)` and drop the typed read. Red: this test.

use maos_bin::egress_usage::{default_providers, WorkerMeter, MAX_BUFFERED};
use maos_domain::cost::UsageFrame;
use maos_egress::{Attempt, BeginOutcome, StreamEnd, UsageSink};
use maos_kernel_core::iac::transparency_log::{FrameFilter, FrameKind, TransparencyLogAdapter};
use std::sync::Arc;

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
fn a_huge_irrelevant_array_does_not_inflate_the_parse() {
    let dir = tempfile::tempdir().unwrap();
    let log = Arc::new(TransparencyLogAdapter::open(&dir.path().join("t.sqlite"), 1).unwrap());
    let destination = default_providers()
        .into_iter()
        .find(|(_, kind)| *kind == maos_bin::egress_usage::ProviderKind::OpenAi)
        .unwrap()
        .0;
    log.egress_attempt_init().unwrap();
    let meter = WorkerMeter::new(
        Arc::clone(&log),
        5,
        None,
        default_providers(),
        Vec::new(),
        0,
    );
    let mut body = String::from("{\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":4},\"x\":[");
    while body.len() < MAX_BUFFERED - 16 {
        body.push_str("0,");
    }
    body.push_str("0]}");
    assert!(body.len() <= MAX_BUFFERED);

    let before = peak_rss();
    let BeginOutcome::Metered(mut observer) = meter
        .begin(&Attempt {
            destination: &destination,
            method: "POST",
            route: "/v1/chat/completions",
            body: b"{}",
            content_encoded: false,
        })
        .unwrap()
    else {
        panic!("a bound provider inference POST is metered");
    };
    observer.dispatch().unwrap();
    for chunk in body.as_bytes().chunks(65_536) {
        observer.chunk(chunk);
    }
    observer.finish(StreamEnd::Complete).unwrap();
    let growth = peak_rss().saturating_sub(before);
    assert!(
        growth < 24 * 1024 * 1024,
        "the parse grew the process by {growth} bytes"
    );

    let frames = log
        .query_frames(FrameFilter {
            kind: Some(FrameKind::CostAttribution),
            ..Default::default()
        })
        .unwrap();
    let frame: UsageFrame = serde_json::from_slice(&frames[0].payload_redacted).unwrap();
    assert_eq!(frame.usage_unknown, None, "the usage is still read");
}
