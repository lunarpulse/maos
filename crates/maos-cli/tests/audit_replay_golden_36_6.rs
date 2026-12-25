#![forbid(unsafe_code)]

//! Story 36.6: the Rust checks of `maosctl audit replay` and the standalone verifier agree.
//!
//! For every case of the golden fixture `evidence-core-v1` that a Host could have written
//! (`history: host`), `tools/verify-evidence/verify.py --rows` writes one verdict per row record,
//! and `maos_cli::audit_replay::row_verdicts` computes the verdict of the replay check. They must be
//! the same list, row by row, wherever the verifier judged the rows at all; where the verifier stopped
//! before any row (a refused trust file, a head that fails its policy, a signature that does not
//! verify) replay must stop too. The fixture is read, never written.
//!
//! The five cases that exceed an input limit (`input_limit`, exit 2) are not compared row by row:
//! replay must refuse each with the typed `input_limit` error, given the same limit flags.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../maos-eval/fixtures/evidence-core-v1")
}

/// The limit flags of a case (`--max-json-depth 3` and so on) as replay's limits.
fn limits_of(args: &[String]) -> maos_cli::audit_replay::Limits {
    let mut limits = maos_cli::audit_replay::Limits::default();
    for pair in args.windows(2) {
        let value: u64 = pair[1].parse().unwrap_or(0);
        match pair[0].as_str() {
            "--max-tar-members" => limits.tar_members = value,
            "--max-member-bytes" => limits.member_bytes = value,
            "--max-total-bytes" => limits.total_bytes = value,
            "--max-line-bytes" => limits.line_bytes = value as usize,
            "--max-json-depth" => limits.json_depth = value as usize,
            "--max-integer-digits" => limits.integer_digits = value as usize,
            "--max-receipts" => limits.receipts = value,
            "--max-document-bytes" => limits.document_bytes = value,
            _ => {}
        }
    }
    limits
}

/// The words of one `--rows` line.
fn words(line: &Value) -> (String, Option<String>) {
    (
        line["verdict"].as_str().expect("verdict").to_owned(),
        line["payload_state"].as_str().map(str::to_owned),
    )
}

#[test]
fn replay_and_the_standalone_verifier_give_every_row_of_every_host_case_the_same_verdict() {
    let root = fixture();
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(root.join("manifest.json")).expect("manifest"))
            .expect("json");
    let scratch = tempfile::tempdir().expect("tempdir");
    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/verify-evidence/verify.py");

    let (mut judged, mut rows_compared, mut stopped_by_both, mut limits) = (0, 0, 0, 0);
    for case in manifest["cases"].as_array().expect("cases") {
        if case["history"] != "host" {
            continue; // verifier-only: a Host could not have written it
        }
        let id = case["id"].as_str().expect("id");
        let bundle = root.join(case["inputs"][0].as_str().expect("input"));
        let args: Vec<String> = case["args"]
            .as_array()
            .expect("args")
            .iter()
            .map(|a| a.as_str().expect("arg").to_owned())
            .collect();
        let trust_at = args
            .iter()
            .position(|a| a == "--trust")
            .expect("a trust file")
            + 1;
        let trust = root.join(&args[trust_at]);

        let rows_file = scratch.path().join(format!("{id}.rows.jsonl"));
        let mut command = Command::new("python3");
        command
            .arg(&script)
            .arg("--json")
            .arg("--rows")
            .arg(&rows_file);
        for arg in &args {
            // The fixture's own paths are relative to the fixture directory.
            if arg.starts_with("inputs/") {
                command.arg(root.join(arg));
            } else {
                command.arg(arg);
            }
        }
        let out = command
            .arg(&bundle)
            .current_dir(&root)
            .output()
            .expect("python3 runs");
        let verdict: Value = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
        let classes = verdict["classes"].to_string();
        let ours = maos_cli::audit_replay::row_verdicts(&bundle, &trust, limits_of(&args));
        if classes.contains("input_limit") {
            // The verifier's hostile-input limits are replay's too: the same flag values refuse
            // the same bundle, with the same typed error, before any row is judged.
            let why = ours.expect_err(&format!("{id}: replay ran a bundle over its input limit"));
            assert!(why.starts_with("input_limit:"), "{id}: {why}");
            limits += 1;
            continue;
        }
        if rows_file.exists() {
            let theirs: Vec<(String, Option<String>)> = std::fs::read_to_string(&rows_file)
                .expect("rows")
                .lines()
                .map(|l| words(&serde_json::from_str(l).expect("row line")))
                .collect();
            let ours = ours.unwrap_or_else(|e| {
                panic!("{id}: the verifier judged the rows, replay refused: {e}")
            });
            let ours: Vec<(String, Option<String>)> = ours
                .iter()
                .map(|r| {
                    let (verdict, state) = r.verdict.words();
                    (verdict.to_owned(), state.map(str::to_owned))
                })
                .collect();
            assert_eq!(ours, theirs, "{id}: the verdict of every row");
            judged += 1;
            rows_compared += theirs.len();
        } else {
            assert!(
                ours.as_ref().map_or(true, Vec::is_empty),
                "{id}: the verifier stopped before any row ({classes}) and replay judged rows: {ours:?}"
            );
            stopped_by_both += 1;
        }
    }
    // A silent skip must not pass: the fixture has 35 host cases, five of them input limits.
    assert_eq!(limits, 5, "the five input-limit cases");
    assert_eq!(judged + stopped_by_both + limits, 35);
    assert!(judged >= 19, "judged cases: {judged}");
    assert!(rows_compared >= 120, "rows compared: {rows_compared}");
    assert!(
        stopped_by_both >= 10,
        "cases both stopped: {stopped_by_both}"
    );
}
