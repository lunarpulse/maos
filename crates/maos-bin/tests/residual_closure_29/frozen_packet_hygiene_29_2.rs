//! Story 29.2 — frozen packet hygiene: byte custody against the immutable base revision,
//! current-only admission, portable Butler floor records and a scan of the changed material.
//!
//! The superseded bytes live only at the base revision (read through `git show`); nothing here
//! reads a superseded packet from the working tree and no old digest is an accepted pin.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::process::Command;

/// Base revision: the last commit carrying the session-path `basis` strings.
const BASE: &str = "b428daae2ba455a52313321c0aae750f4a68cc71";

/// (file, original raw SHA-256 at BASE, portable raw SHA-256 now)
const LEDGER: [(&str, &str, &str); 6] = [
    (
        "hello.json",
        "b52a3558e67dc097a7119d4fa6c16c664685409c3006141a7a3ed4e3ba9c3298",
        "96a55aa9161559175a17c5919a9b66bc52f5e54800230375edec5c48d12f9e10",
    ),
    (
        "hello-v2.json",
        "23cef61047a5792298a489f8f71557958913ceacd9a25dfb73c6392de82f7064",
        "23cef61047a5792298a489f8f71557958913ceacd9a25dfb73c6392de82f7064",
    ),
    (
        "mira.json",
        "c7978fcf8a223222afd5b9577a61d777b61e68b686d32437c991fce91ebd0ce4",
        "67520620ec30783e00d0274cd9d555bf98700d9c272047b83aefbdced30ee1ab",
    ),
    (
        "nash.json",
        "ccfa074b1ea7bf8e70552a4229ce7e4e4ebee82de7cdcbe6a73f69001129d87a",
        "37d96bfc36fa6fb374f1900655287d119ea67eeaaa770051529f34f7e364d20c",
    ),
    (
        "nash-v3.json",
        "d2122f15e81220b753235c0ee93841c8f47f266cb701280f3322a2156e7858e2",
        "715c25e0d3c13ba832c109a74f6d2824251754ebebb215f06fb2b98d50d4c4fd",
    ),
    (
        "orchestrator.json",
        "0a26eb2215a94eee3b2098021b742ac13ec8bdba74615dc58b30764f00833e08",
        "9efca0f2c6d91dfef84f1d3e0c224f8f87322cb802a76ed82163126cdf1acad2",
    ),
];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn current(path: &str) -> Vec<u8> {
    std::fs::read(root().join(path)).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

/// The bytes at the immutable base revision; custody fails if the object is unreadable.
fn at_base(path: &str) -> Vec<u8> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root())
        .arg("show")
        .arg(format!("{BASE}:{path}"))
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "custody: base object for {path} is unreadable"
    );
    out.stdout
}

/// The one authorized transform: private-source descriptions replace session references. The
/// references are found in the base object itself (never embedded here): each runs from the
/// scheme to the next whitespace or quote, minus trailing colons, and is classified by name.
fn portable(original: &str) -> String {
    let scheme = concat!("local", "://");
    let mut out = String::new();
    let mut rest = original;
    while let Some(at) = rest.find(scheme) {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let end = tail
            .find(|c: char| c.is_whitespace() || c == '"')
            .unwrap_or(tail.len());
        let token = tail[..end].trim_end_matches(':');
        let to = if token.contains("oracle") {
            "private synthetic oracle proposal"
        } else if token.contains("checkpoint") {
            "private operator freeze checkpoint"
        } else if token.contains("draft") {
            "private Nash revision draft"
        } else {
            panic!("unclassified session reference at base")
        };
        out.push_str(to);
        rest = &tail[token.len()..];
    }
    out.push_str(rest);
    out
}

fn without_basis(bytes: &[u8]) -> Value {
    let mut v: Value = serde_json::from_slice(bytes).expect("packet is JSON");
    v.as_object_mut().expect("object").remove("basis");
    v
}

fn fixture(name: &str) -> String {
    format!("tests/fixtures/spirit-eval-28-4/{name}")
}

#[test]
fn the_ledger_reproduces_at_base_and_in_the_tree_and_only_basis_text_changed() {
    for (name, old, new) in LEDGER {
        let path = fixture(name);
        let base = at_base(&path);
        assert_eq!(sha(&base), old, "{name}: original digest at base");
        let now = current(&path);
        assert_eq!(sha(&now), new, "{name}: portable digest");
        assert_eq!(
            without_basis(&base),
            without_basis(&now),
            "{name}: rows, labels, tuning and exposure history are unchanged"
        );
        let expected = portable(std::str::from_utf8(&base).expect("utf8"));
        assert_eq!(
            expected.as_bytes(),
            now.as_slice(),
            "{name}: exactly the authorized byte transform"
        );
        assert_eq!(
            old == new,
            name == "hello-v2.json",
            "{name}: only Hello v2 stays identical"
        );
    }
}

#[test]
fn a_semantic_edit_fails_the_custody_comparison_even_with_a_fresh_digest() {
    let path = fixture("mira.json");
    let base = at_base(&path);
    let mut edited = portable(std::str::from_utf8(&base).unwrap()).into_bytes();
    let at = edited.iter().rposition(|b| *b == b'e').expect("a letter");
    edited[at] = b'f';
    assert_ne!(
        sha(&edited),
        LEDGER[2].2,
        "the fresh digest differs from the ledger"
    );
    assert_ne!(
        edited,
        current(&path),
        "a one-character oracle or tuning change is not the current packet"
    );
    assert_ne!(
        edited.as_slice(),
        portable(std::str::from_utf8(&base).unwrap()).as_bytes(),
        "the transform comparison rejects it"
    );
}

#[test]
fn butler_floor_records_keep_basenames_and_all_three_digests_without_a_machine_path() {
    let path = "spirits/butler/eval/floors.toml";
    let now: toml::Value = std::str::from_utf8(&current(path))
        .unwrap()
        .parse()
        .unwrap();
    let base: toml::Value = std::str::from_utf8(&at_base(path))
        .unwrap()
        .parse()
        .unwrap();
    let rows = now["floor"].as_array().expect("floors");
    let old_rows = base["floor"].as_array().expect("base floors");
    assert_eq!(rows.len(), 3);
    assert_eq!(rows.len(), old_rows.len());
    for (row, old) in rows.iter().zip(old_rows) {
        let record = row["result_file"].as_str().expect("record");
        let old_record = old["result_file"].as_str().expect("record");
        let cut = old_record
            .find("butler.report.json")
            .expect("basename at base");
        assert_eq!(
            record,
            &old_record[cut..],
            "only the path prefix was removed"
        );
        for (name, digest) in [
            (
                "butler.report.json",
                "39ed4fc3606548c65355831ec7e8cab55173a16029d743c5031af35b05d0f3a2",
            ),
            (
                "butler.results.jsonl",
                "dc2468ee95fa0aae6415dd92966ec3d43dfbcd7017651c81490e97a715aa2651",
            ),
            (
                "job.log",
                "b7d946cb298b8243699fe5c2eb24273453ef4d50b794934fcf42d94ed451a681",
            ),
        ] {
            assert!(
                record.contains(&format!("{name} sha256:{digest}")),
                "{name} pair survives: {record}"
            );
        }
        assert!(!record.contains('/'), "no directory remains: {record}");
        // Everything else parsed is untouched.
        let strip = |v: &toml::Value| {
            let mut t = v.as_table().unwrap().clone();
            t.remove("result_file");
            t
        };
        assert_eq!(strip(row), strip(old));
    }
}

#[test]
fn changed_material_carries_no_machine_path_or_session_reference() {
    let needles = [
        concat!("/ho", "me/"),
        concat!(".omp", "-sessions"),
        concat!("dev", "_ws"),
        concat!("local", "://"),
        concat!("agent", "://"),
    ];
    let mut files: Vec<String> = LEDGER.iter().map(|(n, ..)| fixture(n)).collect();
    for source in [
        "crates/maos-bin/tests/residual_closure_29/frozen_packet_hygiene_29_2.rs",
        "crates/maos-bin/tests/eval_spirit_replay_28_4.rs",
        "spirits/nash/tests/phrasing_baseline_28_4.rs",
        "crates/maos-bench/src/spirit_replay.rs",
        "crates/maos-bench/src/spirit_replay/admission.rs",
        "crates/maos-bench/src/spirit_replay/hello_nash.rs",
        "crates/maos-bench/src/spirit_replay/mira.rs",
        "spirits/butler/eval/floors.toml",
    ] {
        files.push(source.into());
    }
    for file in files {
        let text = String::from_utf8(current(&file)).expect("utf8");
        for needle in needles {
            assert!(
                !text.contains(needle),
                "{file} carries a flagged reference class"
            );
        }
    }
}

/// The current synthetic Orchestrator admission, bound to the current frozen packet digest.
fn admission(corpus_sha256: &str) -> Value {
    let corpus: Value = serde_json::from_slice(&current(&fixture("orchestrator-v3.json"))).unwrap();
    let cells: Vec<_> = corpus["records"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|row| {
            [
                ("anthropic", "claude-haiku-5-5"),
                ("openai", "gpt-4o-mini-2024-07-18"),
            ]
            .map(|(p, m)| {
                json!({"row_id": row["id"], "family": row["family"], "provider_id": p, "model_id": m})
            })
        })
        .collect();
    json!({
        "schema": "maos.spirit-collection-admission.v1",
        "class": "orchestrator",
        "run_id": "offline-29-2",
        "corpus_version": "spirit-eval-28-4-orchestrator-holdout-v3",
        "corpus_sha256": corpus_sha256,
        "label_version": "oracle-witness-v1",
        "prompt_version": "orchestrator-ambiguity/v3",
        "template_sha256": "d672b3f1aa1b9eff61a035786acb26a333d1214b35a93ed31633ae82c959706c",
        "reviewer": "synthetic hygiene control",
        "label_evidence": "synthetic test only",
        "exposure_evidence": "synthetic test only",
        "predecessors": [],
        "cells": cells
    })
}

#[test]
fn current_admission_accepts_only_the_current_packet_digest_and_refuses_old_or_tampered() {
    let dir = tempfile::tempdir().unwrap();
    let admit = |corpus_sha256: &str| {
        let bytes = serde_json::to_vec(&admission(corpus_sha256)).unwrap();
        let path = dir.path().join(format!("admission-{corpus_sha256}.json"));
        std::fs::write(&path, &bytes).unwrap();
        maos_bench::spirit_replay::admit_collection("orchestrator", &path, &sha(&bytes))
    };
    let (_, _, old) = LEDGER[5];
    let new = sha(&current(&fixture("orchestrator-v3.json")));
    let new = new.as_str();
    admit(new).map(|_| ()).expect("current binding is admitted");

    let stale = admit(old).map(|_| ()).expect_err("old pin refused");
    assert!(stale.contains("corpus_sha256 does not match"), "{stale}");

    let mut bytes = current(&fixture("orchestrator-v3.json"));
    let at = bytes.iter().position(|b| *b == b'e').unwrap();
    bytes[at] = b'f';
    let one_byte = admit(&sha(&bytes))
        .map(|_| ())
        .expect_err("one byte refused");
    assert!(
        one_byte.contains("corpus_sha256 does not match"),
        "{one_byte}"
    );
    for err in [&stale, &one_byte] {
        assert!(
            !err.contains("credential"),
            "digest refusal, not credentials: {err}"
        );
    }

    // The trusted admission digest stays bound to the admission bytes: a tampered file is refused.
    let path = dir.path().join("tampered.json");
    let mut tampered = serde_json::to_vec(&admission(new)).unwrap();
    let trusted = sha(&tampered);
    tampered.push(b' ');
    std::fs::write(&path, tampered).unwrap();
    let err = maos_bench::spirit_replay::admit_collection("orchestrator", &path, &trusted)
        .map(|_| ())
        .expect_err("tampered admission refused");
    assert!(err.contains("trusted bounded digest"), "{err}");
}
