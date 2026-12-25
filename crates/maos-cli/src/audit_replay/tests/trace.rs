//! The trace shape is pinned to a file checked in beside this test: three fixed entries give these
//! bytes, whatever the replay code does. A change to the shape is a change to ADR-028 and shows
//! here as a diff of `trace_v1.golden.json`.

use serde_json::json;

use crate::audit_replay::{input, trace, Limits, Outcome};

#[test]
fn three_fixed_entries_give_the_pinned_trace_shape() {
    let entry = |n: u64, kind: &str, intent: &str| {
        json!({
            "frame_id": format!("{n:032x}"),
            "timestamp_ns": 1_700_000_000_000_000_000u64 + n,
            "spirit_pid": 100 + n,
            "boot_nonce": 7,
            "kind": kind,
            "intent": intent,
            "payload": format!("payload {n}"),
        })
    };
    let bundle = json!({
        "schema_version": "maos.audit-bundle.v1",
        "entries": [
            entry(1, "task.assign", "assign"),
            entry(2, "task.complete", "complete"),
            entry(3, "task.assign", "assign again"),
        ],
    });
    let bytes = serde_json::to_vec(&bundle).expect("json");
    let loaded =
        input::load(input::parse(&bytes, &Limits::default()).expect("parse")).expect("entries");
    let mut out = Outcome::default();
    trace(&mut out, &loaded.entries, &loaded.canonical).expect("a trace");
    let pinned = include_str!("trace_v1.golden.json");
    let got = String::from_utf8(out.trace.expect("a trace")).expect("utf-8");
    assert_eq!(got.trim_end(), pinned.trim_end());
}
