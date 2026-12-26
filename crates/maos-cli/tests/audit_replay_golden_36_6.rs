#![forbid(unsafe_code)]

//! Story 36.6: the Rust checks of `maosctl audit replay` and the standalone verifier agree.
//!
//! For every case of the golden fixture `evidence-core-v1` that has a bundle input, `tools/verify-evidence/verify.py --rows` writes one verdict per row record,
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

/// The reason of every excluded case: the verifier was given an earlier head (`--consistent-with`), an
/// input replay does not take. The bundle itself is judged the same by both.
const CONSISTENT_WITH: &str = "a verifier-only input: --consistent-with";

/// Cases whose verifier verdict replay does not reproduce, each with the reason. The test fails
/// when a case disagrees that is not listed, and when a listed case stops disagreeing.
const EXCLUDED: &[(&str, &str)] = &[
    ("consistent_with_inside_bundle", CONSISTENT_WITH),
    (
        "saved_head_then_unrelated_change_inconsistent",
        CONSISTENT_WITH,
    ),
    ("earlier_size_equal", CONSISTENT_WITH),
    ("earlier_size_larger", CONSISTENT_WITH),
    ("earlier_note_other_origin", CONSISTENT_WITH),
    ("earlier_note_bad_signature", CONSISTENT_WITH),
    ("earlier_smaller_missing_proof", CONSISTENT_WITH),
    (
        "abandoned_head_inconsistent_with_supplied_head",
        CONSISTENT_WITH,
    ),
];

/// The typed code replay stops with for a failure class of the verifier. A class not in the table
/// has no counterpart in replay's vocabulary (a row class, a consistency class, `input_limit`,
/// which is compared by its own prefix): a refusal alone is agreement there.
fn replay_codes(class: &str) -> Option<&'static [&'static str]> {
    Some(match class {
        "signature" | "key_unknown" | "key_retired" | "policy_threshold" | "policy_algorithm"
        | "origin_mismatch" | "expiry_unrecorded" | "expiry_unreceipted" => {
            &["evidence_signature_failed"]
        }
        "evidence_required_missing" => &[
            "evidence_checkpoint_missing",
            "evidence_row_missing",
            "evidence_index_unreadable",
        ],
        "format" => &[
            "evidence_index_unreadable",
            "evidence_root_mismatch",
            "evidence_checkpoint_missing",
        ],
        "empty_head" | "no_verified_rows" | "gap_unexplained" => &["evidence_root_mismatch"],
        _ => return None,
    })
}

/// Whether replay's refusal `why` (`<code>: <detail>`) names a class the verifier raised, where the
/// verifier raised a class replay has a code for.
fn same_class(verdict: &Value, why: &str) -> bool {
    let code = why.split(':').next().unwrap_or_default();
    let mut mapped = false;
    for class in verdict["classes"].as_array().into_iter().flatten() {
        if let Some(codes) = class.as_str().and_then(replay_codes) {
            mapped = true;
            if codes.contains(&code) {
                return true;
            }
        }
    }
    !mapped
}

#[test]
fn replay_and_the_standalone_verifier_agree_on_every_case_with_a_bundle() {
    let root = fixture();
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(root.join("manifest.json")).expect("manifest"))
            .expect("json");
    let scratch = tempfile::tempdir().expect("tempdir");
    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/verify-evidence/verify.py");

    let (mut judged, mut rows_compared, mut refused_by_both) = (0, 0, 0);
    let mut disagreements: Vec<String> = Vec::new();
    let mut stood: Vec<String> = Vec::new();
    for case in manifest["cases"].as_array().expect("cases") {
        let id = case["id"].as_str().expect("id");
        let args: Vec<String> = case["args"]
            .as_array()
            .expect("args")
            .iter()
            .map(|a| a.as_str().expect("arg").to_owned())
            .collect();
        let Some(trust_at) = args.iter().position(|a| a == "--trust").map(|i| i + 1) else {
            continue; // a vector or schema case: no bundle
        };
        if args.iter().any(|a| a == "--check-vectors") {
            continue;
        }
        let bundle = root.join(case["inputs"][0].as_str().expect("input"));
        if !bundle.exists() {
            continue;
        }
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
        let mut note = |what: String| {
            if EXCLUDED.iter().any(|(excluded, _)| *excluded == id) {
                stood.push(id.to_owned());
            } else {
                disagreements.push(format!("{id} ({classes}): {what}"));
            }
        };

        if classes.contains("input_limit") {
            // The verifier's hostile-input limits are replay's too: the same flag values refuse
            // the same bundle, with the same typed error, before any row is judged.
            match ours {
                Err(why) if why.starts_with("input_limit:") => refused_by_both += 1,
                other => note(format!("replay did not refuse with input_limit: {other:?}")),
            }
        } else if rows_file.exists() {
            let theirs: Vec<(String, Option<String>)> = std::fs::read_to_string(&rows_file)
                .expect("rows")
                .lines()
                .map(|l| words(&serde_json::from_str(l).expect("row line")))
                .collect();
            match ours {
                // A class the verifier raised beside its rows (a malformed record, say) is a bundle it
                // rejects; replay refuses it too.
                Err(why) if classes != "[]" => {
                    if same_class(&verdict, &why) {
                        refused_by_both += 1;
                    } else {
                        note(format!("replay refused with another class: {why}"));
                    }
                }
                Err(why) => note(format!(
                    "the verifier judged the rows, replay refused: {why}"
                )),
                Ok(ours) => {
                    let ours: Vec<(String, Option<String>)> = ours
                        .iter()
                        .map(|r| {
                            let (verdict, state) = r.verdict.words();
                            (verdict.to_owned(), state.map(str::to_owned))
                        })
                        .collect();
                    let row_level = theirs.iter().any(|(v, _)| v == "failed");
                    if ours != theirs {
                        // Never excused: an excluded case still has the rows the verifier wrote.
                        disagreements
                            .push(format!("{id} ({classes}): the verdict of a row differs"));
                    } else if classes != "[]" && !row_level {
                        note("the verifier rejects the bundle, replay verified its rows".into());
                    } else {
                        judged += 1;
                        rows_compared += theirs.len();
                    }
                }
            }
        } else {
            // The verifier stopped before any row: replay must stop too.
            match ours {
                Err(why) if same_class(&verdict, &why) => refused_by_both += 1,
                Err(why) => note(format!("replay refused with another class: {why}")),
                Ok(rows) => note(format!(
                    "the verifier judged no row, replay judged {}",
                    rows.len()
                )),
            }
        }
    }
    for (id, _) in EXCLUDED {
        assert!(
            stood.iter().any(|s| s == id),
            "{id} no longer disagrees: take it off the list"
        );
    }
    assert!(
        disagreements.is_empty(),
        "disagreements:\n{}",
        disagreements.join("\n")
    );
    // An excluded case must still be a disagreement, so the list shrinks as replay catches up.
    assert!(judged >= 19, "judged cases: {judged}");
    assert!(rows_compared >= 120, "rows compared: {rows_compared}");
    assert!(
        refused_by_both >= 90,
        "cases both refused: {refused_by_both}"
    );
}
