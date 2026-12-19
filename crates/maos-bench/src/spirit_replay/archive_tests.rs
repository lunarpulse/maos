//! Focused tests for the 28.4 exact archive intake (synthetic data only).

use super::*;
use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::InferenceOptions;
use serde_json::{json, Value};

const CORPUS: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const TEMPLATE: &str = "2222222222222222222222222222222222222222222222222222222222222222";

const CELLS: [Cell<'static>; 4] = [
    Cell {
        row_id: "r1",
        family: "fa",
        provider_id: "prov-a",
        model_id: "model-a",
    },
    Cell {
        row_id: "r1",
        family: "fa",
        provider_id: "prov-b",
        model_id: "model-b",
    },
    Cell {
        row_id: "r2",
        family: "fb",
        provider_id: "prov-a",
        model_id: "model-a",
    },
    Cell {
        row_id: "r2",
        family: "fb",
        provider_id: "prov-b",
        model_id: "model-b",
    },
];

fn expected() -> Expected<'static> {
    Expected {
        class: "orchestrator",
        corpus_version: "c1",
        corpus_sha256: CORPUS,
        label_version: "l1",
        prompt_version: "p1",
        template_sha256: TEMPLATE,
        cells: &CELLS,
    }
}

fn prompt(c: &Cell<'_>) -> String {
    format!("rendered prompt for {} on {}", c.row_id, c.model_id)
}

fn cell_json(c: &Cell<'_>) -> Value {
    let p = prompt(c);
    json!({
        "row_id": c.row_id, "family": c.family,
        "provider_id": c.provider_id, "model_id": c.model_id,
        "repeat": 1,
        "request": {
            "sha256": sha256_hex(p.as_bytes()), "len": p.len(),
            "max_tokens": 64, "temperature": 0.0,
            "provider_id": c.provider_id, "model_id": c.model_id,
            "fallback_provider_ids": []
        },
        "served": {
            "provider_id": c.provider_id, "model_id": c.model_id,
            "endpoint_url": "https://api.example.test/v1",
            "receipt_id": format!("rcpt-{}-{}", c.row_id, c.model_id)
        },
        "completion": {
            "text": format!("answer {} {}", c.row_id, c.model_id),
            "stop_reason": "stop_sequence", "input_tokens": 7, "output_tokens": 3
        }
    })
}

fn doc() -> Value {
    json!({
        "schema": "maos.spirit-replay-archive.v1",
        "provenance": "live-record",
        "recorded_at": "2026-12-01T10:20:30Z",
        "run_id": "run-0042",
        "class": "orchestrator", "corpus_version": "c1", "corpus_sha256": CORPUS,
        "label_version": "l1", "prompt_version": "p1", "template_sha256": TEMPLATE,
        "cells": CELLS.iter().map(cell_json).collect::<Vec<_>>()
    })
}

fn read_bytes(bytes: &[u8], trusted: &str) -> Result<Archive, String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.json");
    std::fs::write(&path, bytes).unwrap();
    read(&path, &expected(), trusted)
}

fn try_read(v: &Value) -> Result<Archive, String> {
    let bytes = serde_json::to_vec(v).map_err(|e| e.to_string())?;
    read_bytes(&bytes, &sha256_hex(&bytes))
}

fn mutated(f: impl FnOnce(&mut Value)) -> Result<Archive, String> {
    let mut v = doc();
    f(&mut v);
    try_read(&v)
}

fn err_of(r: Result<Archive, String>) -> String {
    r.expect_err("must be refused")
}

fn request_for(c: &Cell<'_>) -> InferenceRequest {
    InferenceRequest::new(
        1,
        CapabilityToken::new(TokenId::ZERO, 1, 0, [0; 64]),
        prompt(c),
        InferenceOptions {
            max_tokens: 64,
            temperature: Some(0.0),
            model_id: Some(c.model_id.to_string()),
        },
        Some(c.provider_id.to_string()),
        Vec::new(),
    )
}

#[test]
fn positive_synthetic_archive_serves_each_cell_once_in_order() {
    let a = try_read(&doc()).unwrap();
    assert_eq!(a.len(), 4);
    assert_eq!(a.run_id(), "run-0042");
    assert_eq!(a.recorded_at(), "2026-12-01T10:20:30Z");
    for (i, c) in CELLS.iter().enumerate() {
        let port = a.port(i).unwrap();
        let r = port.complete(request_for(c)).unwrap();
        assert_eq!(r.text, format!("answer {} {}", c.row_id, c.model_id));
        assert_eq!(r.stop_reason, StopReason::StopSequence);
        assert_eq!(
            r.usage,
            TokenUsage {
                input_tokens: 7,
                output_tokens: 3
            }
        );
        assert_eq!(r.provider_attribution.provider_id, c.provider_id);
        assert_eq!(r.provider_attribution.model_id.as_deref(), Some(c.model_id));
        port.finish().unwrap();
    }
    assert!(a.port(4).is_err());
}

#[test]
fn replay_cell_is_send_sync_static_and_arc_dyn_usable() {
    fn assert_ss<T: Send + Sync + 'static>() {}
    assert_ss::<ReplayCell>();
    let a = try_read(&doc()).unwrap();
    let _p: std::sync::Arc<dyn InferencePort + Send + Sync + 'static> =
        std::sync::Arc::new(a.port(0).unwrap());
}

#[test]
fn trusted_hash_must_be_valid_nonzero_and_match_bytes() {
    let bytes = serde_json::to_vec(&doc()).unwrap(); // xtask-serde-allow: synthetic test fixture
    assert!(read_bytes(&bytes, &"0".repeat(64)).is_err());
    assert!(read_bytes(&bytes, "").is_err());
    assert!(read_bytes(&bytes, "abc").is_err());
    assert!(read_bytes(&bytes, &sha256_hex(&bytes).to_uppercase()).is_err());
    assert!(read_bytes(&bytes, &"a".repeat(64)).is_err());
    // the hash is never taken from the archive itself
    let mut v = doc();
    v["sha256"] = json!(sha256_hex(&bytes));
    assert!(try_read(&v).is_err());
    // a one-byte change breaks the operator-provided hash
    let mut changed = bytes.clone();
    changed.push(b'\n');
    assert!(read_bytes(&changed, &sha256_hex(&bytes)).is_err());
}

#[test]
fn oversized_archive_is_refused_before_parse() {
    let big = vec![b' '; (MAX_ARCHIVE_BYTES + 1) as usize];
    let e = read_bytes(&big, &sha256_hex(&big)).unwrap_err();
    assert!(e.contains("exceeds"), "{e}");
}

#[test]
fn provenance_fixture_seed_and_timestamp_refused() {
    for p in ["fixture", "seed", "live", "Live-Record", ""] {
        assert!(mutated(|v| v["provenance"] = json!(p)).is_err(), "{p}");
    }
    assert!(mutated(|v| v["run_id"] = json!("seed-run")).is_err());
    assert!(mutated(|v| v["run_id"] = json!("my-fixture-1")).is_err());
    assert!(mutated(|v| v["run_id"] = json!("  ")).is_err());
    for t in [
        "",
        "yesterday",
        "2026-12-01 10:20:30",
        "0000-01-01T00:00:00Z",
    ] {
        assert!(mutated(|v| v["recorded_at"] = json!(t)).is_err(), "{t}");
    }
    assert!(mutated(|v| v["cells"][0]["served"]["receipt_id"] = json!("seed-rcpt")).is_err());
    assert!(mutated(|v| v["cells"][0]["served"]["endpoint_url"] = json!("fixture://x")).is_err());
}

#[test]
fn recorded_at_calendar_and_time_ranges_enforced() {
    for t in [
        "2026-00-10T00:00:00Z",
        "2026-13-10T00:00:00Z",
        "2026-01-00T00:00:00Z",
        "2026-01-32T00:00:00Z",
        "2026-04-31T00:00:00Z",
        "2026-02-29T00:00:00Z",
        "1900-02-29T00:00:00Z",
        "2024-02-30T00:00:00Z",
        "2026-12-01T24:00:00Z",
        "2026-12-01T10:60:00Z",
        "2026-12-01T10:20:60Z",
    ] {
        assert!(mutated(|v| v["recorded_at"] = json!(t)).is_err(), "{t}");
    }
    for t in [
        "2024-02-29T23:59:59Z",
        "2000-02-29T00:00:00Z",
        "2026-02-28T00:00:00Z",
        "2026-12-31T00:00:00Z",
    ] {
        assert!(mutated(|v| v["recorded_at"] = json!(t)).is_ok(), "{t}");
    }
}

#[test]
fn request_temperature_must_be_present_but_may_be_null() {
    assert!(mutated(|v| {
        v["cells"][0]["request"]
            .as_object_mut()
            .unwrap()
            .remove("temperature");
    })
    .is_err());
    // explicit null is a recorded "no temperature": loads, and binds exactly
    let a = mutated(|v| v["cells"][0]["request"]["temperature"] = Value::Null).unwrap();
    assert!(a.port(0).unwrap().complete(request_for(&CELLS[0])).is_err());
    let fresh = mutated(|v| v["cells"][0]["request"]["temperature"] = Value::Null).unwrap();
    let mut none_req = request_for(&CELLS[0]);
    none_req.options.temperature = None;
    assert!(fresh.port(0).unwrap().complete(none_req).is_ok());
    // a recorded number still binds exactly
    assert!(try_read(&doc())
        .unwrap()
        .port(0)
        .unwrap()
        .complete(request_for(&CELLS[0]))
        .is_ok());
}

#[test]
fn identity_mismatch_refused() {
    for (k, val) in [
        ("schema", "other"),
        ("class", "butler"),
        ("corpus_version", "c2"),
        ("corpus_sha256", CELLS_HASH_OTHER),
        ("label_version", "l2"),
        ("prompt_version", "p2"),
        ("template_sha256", CELLS_HASH_OTHER),
    ] {
        assert!(mutated(|v| v[k] = json!(val)).is_err(), "{k}");
    }
}
const CELLS_HASH_OTHER: &str = "3333333333333333333333333333333333333333333333333333333333333333";

#[test]
fn unknown_and_missing_fields_refused_everywhere() {
    assert!(mutated(|v| v["extra"] = json!(1)).is_err());
    assert!(mutated(|v| v["cells"][0]["extra"] = json!(1)).is_err());
    assert!(mutated(|v| v["cells"][0]["request"]["extra"] = json!(1)).is_err());
    assert!(mutated(|v| v["cells"][0]["served"]["extra"] = json!(1)).is_err());
    assert!(mutated(|v| v["cells"][0]["completion"]["extra"] = json!(1)).is_err());
    assert!(mutated(|v| {
        v.as_object_mut().unwrap().remove("run_id");
    })
    .is_err());
    assert!(mutated(|v| {
        v["cells"][0].as_object_mut().unwrap().remove("served");
    })
    .is_err());
    assert!(mutated(|v| {
        v["cells"][0]["request"]
            .as_object_mut()
            .unwrap()
            .remove("len");
    })
    .is_err());
}

#[test]
fn duplicate_json_keys_refused() {
    let text = serde_json::to_string(&doc()).unwrap(); // xtask-serde-allow: synthetic test fixture
    let text = text.replacen(
        "\"run_id\":\"run-0042\"",
        "\"run_id\":\"run-0042\",\"run_id\":\"run-0043\"",
        1,
    );
    assert!(text.contains("run-0043"));
    assert!(read_bytes(text.as_bytes(), &sha256_hex(text.as_bytes())).is_err());
}

#[test]
fn matrix_missing_extra_repeat_reordered_family_pin_refused() {
    assert!(mutated(|v| {
        v["cells"].as_array_mut().unwrap().pop();
    })
    .is_err());
    assert!(mutated(|v| {
        v["cells"].as_array_mut().unwrap().remove(0);
    })
    .is_err());
    assert!(mutated(|v| {
        let extra = cell_json(&CELLS[0]);
        v["cells"].as_array_mut().unwrap().push(extra);
    })
    .is_err());
    // repeat count and repeat index
    assert!(mutated(|v| v["cells"][0]["repeat"] = json!(2)).is_err());
    assert!(mutated(|v| v["cells"][0]["repeat"] = json!(0)).is_err());
    // repeated cell replacing another keeps the length but breaks order
    assert!(mutated(|v| {
        let dup = cell_json(&CELLS[0]);
        v["cells"][1] = dup;
    })
    .is_err());
    // order swap
    assert!(mutated(|v| v["cells"].as_array_mut().unwrap().swap(0, 1)).is_err());
    assert!(mutated(|v| v["cells"].as_array_mut().unwrap().swap(1, 2)).is_err());
    // wrong row, family, pin
    assert!(mutated(|v| v["cells"][0]["row_id"] = json!("r9")).is_err());
    assert!(mutated(|v| v["cells"][0]["family"] = json!("fz")).is_err());
    assert!(mutated(|v| v["cells"][0]["provider_id"] = json!("prov-z")).is_err());
    assert!(mutated(|v| v["cells"][0]["model_id"] = json!("model-z")).is_err());
}

#[test]
fn expected_matrix_is_validated() {
    let dup = [CELLS[0], CELLS[0]];
    let mut e = expected();
    e.cells = &dup;
    let bytes = serde_json::to_vec(&doc()).unwrap(); // xtask-serde-allow: synthetic test fixture
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.json");
    std::fs::write(&path, &bytes).unwrap();
    assert!(read(&path, &e, &sha256_hex(&bytes)).is_err());
    e.cells = &[];
    assert!(read(&path, &e, &sha256_hex(&bytes)).is_err());
    let mut e = expected();
    let zero = "0".repeat(64);
    e.corpus_sha256 = &zero;
    assert!(read(&path, &e, &sha256_hex(&bytes)).is_err());
    let wild = [Cell {
        row_id: "*",
        ..CELLS[0]
    }];
    let mut e = expected();
    e.cells = &wild;
    assert!(read(&path, &e, &sha256_hex(&bytes)).is_err());
}

#[test]
fn served_attribution_substitution_and_receipt_identity_refused() {
    assert!(mutated(|v| v["cells"][0]["served"]["provider_id"] = json!("prov-b")).is_err());
    assert!(mutated(|v| v["cells"][0]["served"]["model_id"] = json!("model-b")).is_err());
    assert!(mutated(|v| v["cells"][1]["served"]["model_id"] = json!("model-a")).is_err());
    assert!(mutated(|v| v["cells"][0]["served"]["model_id"] = json!("*")).is_err());
    for f in ["endpoint_url", "receipt_id"] {
        for bad in ["", "   ", " x", "*"] {
            assert!(
                mutated(|v| v["cells"][0]["served"][f] = json!(bad)).is_err(),
                "{f}={bad:?}"
            );
        }
    }
    // recorded request route/options must be the exact pin with no fallback
    assert!(mutated(|v| v["cells"][0]["request"]["provider_id"] = json!("prov-b")).is_err());
    assert!(mutated(|v| v["cells"][0]["request"]["model_id"] = json!("model-b")).is_err());
    assert!(
        mutated(|v| v["cells"][0]["request"]["fallback_provider_ids"] = json!(["prov-b"])).is_err()
    );
    assert!(mutated(|v| v["cells"][0]["completion"]["stop_reason"] = json!("")).is_err());
    assert!(
        mutated(|v| v["cells"][0]["completion"]["stop_reason"] = json!("provider_stop:")).is_err()
    );
}

#[test]
fn recorded_request_hash_length_options_refused() {
    for bad in ["", "0", &"0".repeat(64), &"A".repeat(64), &"a".repeat(63)] {
        assert!(
            mutated(|v| v["cells"][0]["request"]["sha256"] = json!(bad)).is_err(),
            "{bad}"
        );
    }
    assert!(mutated(|v| v["cells"][0]["request"]["len"] = json!(0)).is_err());
    assert!(mutated(|v| v["cells"][0]["request"]["max_tokens"] = json!(0)).is_err());
    assert!(mutated(|v| v["cells"][0]["request"]["len"] = json!(-1)).is_err());
}

#[test]
fn actual_request_is_bound_to_bytes_length_options_and_route() {
    let c = &CELLS[0];
    let a = try_read(&doc()).unwrap();
    let cases: Vec<(&str, Box<dyn Fn(&mut InferenceRequest)>)> = vec![
        (
            "bytes",
            Box::new(|r| r.prompt = prompt(&CELLS[0]).replace("rendered", "Rendered")),
        ),
        ("length", Box::new(|r| r.prompt.push(' '))),
        ("max_tokens", Box::new(|r| r.options.max_tokens = 65)),
        (
            "temperature",
            Box::new(|r| r.options.temperature = Some(0.5)),
        ),
        (
            "temperature none",
            Box::new(|r| r.options.temperature = None),
        ),
        (
            "model",
            Box::new(|r| r.options.model_id = Some("model-b".into())),
        ),
        ("model none", Box::new(|r| r.options.model_id = None)),
        (
            "model wildcard",
            Box::new(|r| r.options.model_id = Some("*".into())),
        ),
        (
            "provider",
            Box::new(|r| r.provider_id = Some("prov-b".into())),
        ),
        ("provider none", Box::new(|r| r.provider_id = None)),
        (
            "fallback",
            Box::new(|r| r.fallback_provider_ids = vec!["prov-b".into()]),
        ),
    ];
    for (name, mutate) in cases {
        let port = a.port(0).unwrap();
        let mut req = request_for(c);
        mutate(&mut req);
        assert!(port.complete(req).is_err(), "{name} must be refused");
        assert!(port.finish().is_err(), "{name} must poison finish");
    }
    // another cell's request is a substitution, not a match
    let port = a.port(0).unwrap();
    assert!(port.complete(request_for(&CELLS[1])).is_err());
    assert!(port.finish().is_err());
}

#[test]
fn changed_completion_attribution_is_bound_to_receipt_not_request() {
    // the completion handed back carries the recorded served identity only
    let a = try_read(&doc()).unwrap();
    let port = a.port(1).unwrap();
    let r = port.complete(request_for(&CELLS[1])).unwrap();
    assert_eq!(r.provider_attribution.provider_id, "prov-b");
    assert_eq!(
        r.provider_attribution.endpoint_url,
        "https://api.example.test/v1"
    );
    port.finish().unwrap();
}

#[test]
fn repeated_call_refused_and_unconsumed_cell_fails_finish() {
    let a = try_read(&doc()).unwrap();
    let port = a.port(0).unwrap();
    assert!(port.finish().is_err(), "unconsumed cell");
    port.complete(request_for(&CELLS[0])).unwrap();
    port.finish().unwrap();
    assert!(
        port.complete(request_for(&CELLS[0])).is_err(),
        "second call"
    );
    assert!(port.finish().is_err(), "repeat poisons finish");
    // another handle for the same cell shares the once-only state
    let other = a.port(0).unwrap();
    assert!(other.complete(request_for(&CELLS[0])).is_err());
    assert!(other.finish().is_err());
    let clone = port.clone();
    assert!(clone.complete(request_for(&CELLS[0])).is_err());
}

#[test]
fn repeated_provider_receipt_refused_but_distinct_providers_may_share_an_id() {
    // Cells 0 and 2 are both prov-a: a repeated receipt id is refused.
    assert!(mutated(
        |v| v["cells"][2]["served"]["receipt_id"] = v["cells"][0]["served"]["receipt_id"].clone()
    )
    .is_err());
    // Cells 0 (prov-a) and 1 (prov-b) may carry the same id.
    assert!(mutated(
        |v| v["cells"][1]["served"]["receipt_id"] = v["cells"][0]["served"]["receipt_id"].clone()
    )
    .is_ok());
}

#[test]
fn untrusted_endpoint_urls_refused() {
    for bad in [
        "https://api.example.test/v1?key=abc",
        "https://api.example.test/v1#frag",
        "https://user:pw@api.example.test/v1",
        "ftp://api.example.test/v1",
        "https://",
        "https://api.example.test/ v1",
    ] {
        assert!(
            mutated(|v| v["cells"][0]["served"]["endpoint_url"] = json!(bad)).is_err(),
            "{bad}"
        );
    }
    assert!(mutated(|v| v["cells"][0]["served"]["receipt_id"] = json!("a b")).is_err());
}

fn synthetic_recorded(
    c: &Cell<'_>,
    stop: StopReason,
    text: &str,
) -> (InferenceRequest, InferenceResponse) {
    let response = InferenceResponse {
        text: text.into(),
        stop_reason: stop,
        usage: TokenUsage {
            input_tokens: 7,
            output_tokens: 3,
        },
        provider_attribution: ProviderAttribution {
            provider_id: c.provider_id.into(),
            endpoint_url: "https://api.example.test/v1".into(),
            model_id: Some(c.model_id.into()),
        },
    };
    (request_for(c), response)
}

/// The production writer's bytes for the four synthetic cells, with cell `capped`
/// (when given) recorded as a thinking-only cap exhaustion.
fn written_bytes(capped: Option<usize>) -> Vec<u8> {
    let pairs: Vec<_> = CELLS
        .iter()
        .enumerate()
        .map(|(i, c)| {
            if capped == Some(i) {
                synthetic_recorded(c, StopReason::MaxTokens, "")
            } else {
                synthetic_recorded(
                    c,
                    StopReason::StopSequence,
                    &format!("answer {} {}", c.row_id, c.model_id),
                )
            }
        })
        .collect();
    let receipts: Vec<String> = CELLS
        .iter()
        .map(|c| format!("rcpt-{}-{}", c.row_id, c.model_id))
        .collect();
    let recorded: Vec<Recorded<'_>> = pairs
        .iter()
        .zip(&receipts)
        .map(|((request, response), receipt_id)| Recorded {
            request,
            response,
            receipt_id,
        })
        .collect();
    let mut out = Vec::new();
    write(
        &expected(),
        "run-0042",
        "2026-12-01T10:20:30Z",
        &recorded,
        &mut out,
    )
    .expect("production writer accepts the synthetic cells");
    out
}

/// SHA-256 of the production writer's bytes for the synthetic cells: a change to
/// the writer, the schema or any `Raw*` struct moves it.
const WRITTEN_SHA256: &str = "e3ae49e4d5962e87ac58dc29b996f745ab7d73b300ad884cf8e45b21d7c329ee";

#[test]
fn historical_archive_bytes_round_trip_and_stay_trusted() {
    let bytes = written_bytes(None);
    assert_eq!(sha256_hex(&bytes), WRITTEN_SHA256);
    let archive = read_bytes(&bytes, WRITTEN_SHA256).expect("trusted under its own digest");
    assert_eq!(archive.len(), 4);
    let text = String::from_utf8(bytes).expect("utf8");
    assert!(
        text.starts_with(r#"{"schema":"maos.spirit-replay-archive.v1","provenance":"live-record""#)
    );
}

#[test]
fn v1_refuses_a_recorded_plan_key_at_every_level() {
    const PLANTED: &str = "planted-value-4d1c";
    type Plant = fn(&mut Value, &str);
    let levels: [(&str, Plant); 4] = [
        ("archive", |v, k| v[k] = json!(PLANTED)),
        ("cell", |v, k| v["cells"][0][k] = json!(PLANTED)),
        ("request", |v, k| {
            v["cells"][0]["request"][k] = json!(PLANTED)
        }),
        ("completion", |v, k| {
            v["cells"][0]["completion"][k] = json!(PLANTED)
        }),
    ];
    assert!(mutated(|_| {}).is_ok(), "the unplanted document reads");
    for key in ["applied", "intent", "reasoning_tokens"] {
        for (level, plant) in levels {
            let err = err_of(mutated(|v| plant(v, key)));
            let at = format!("{level}/{key}");
            assert!(err.starts_with("archive schema: "), "{at}: {err}");
            assert!(
                err.contains(&format!("unknown field `{key}`")),
                "{at}: {err}"
            );
            assert!(!err.contains(PLANTED), "{at}: {err}");
        }
    }
}

#[test]
fn archive_reports_applied_as_unrecorded() {
    let archive = try_read(&doc()).expect("reads");
    assert_eq!(
        archive.applied(),
        &Applied::Unrecorded {
            why: UnrecordedWhy::PreS6Replay
        }
    );
    assert_eq!(archive.applied().label(), "unrecorded:pre_s6_replay");
    let swapped = archive.with_applied(Applied::NOT_CAPTURED);
    assert_eq!(swapped.applied().label(), "unrecorded:not_captured");
}

#[test]
fn empty_incomplete_cell_scores_wrong_not_fatal_when_written_read_and_served() {
    let bytes = written_bytes(Some(2));
    let archive = read_bytes(&bytes, &sha256_hex(&bytes)).expect("a capped empty cell is accepted");
    let r = archive
        .port(2)
        .unwrap()
        .complete(request_for(&CELLS[2]))
        .expect("served once");
    assert_eq!(
        (r.text.as_str(), r.stop_reason),
        ("", StopReason::MaxTokens)
    );
    let port = archive.port(2).unwrap();
    port.finish().expect("consumed exactly once");
}
