//! Story 28-1 — a halt comparison or calibration gates only on exact offline
//! re-derived evidence.
//!
//! The one positive case replays the committed, digest-bound Butler cassette
//! (`CLASSES` path `crates/maos-journey-test/cassettes/j-butler/halt-corpus-v0.3.json`,
//! a `live-record`) through the current compiled evaluator
//! (`maos_bench::halt_eval::rescore_halt`, strict replay built over the exact
//! bytes) as a RETAINED replay: nothing is drawn, no provider or network is
//! used, and no sidecar is written. Every negative edits a copy of that
//! evidence (a report, a result line, a cassette) in a temp workspace and must
//! gate nothing. The historical reports and the synthetic fixtures stay
//! inspectable (see `spirit_eval_protocol_28_1.rs`); they never gate.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

use maos_bench::halt_eval::rescore_halt;
use maos_bin::cassette_replay::CassetteReplayProvider;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const PUBLISHED: &str = "crates/maos-journey-test/cassettes/j-butler/halt-corpus-v0.3.json";
const CORPUS: &str = "spirits/butler/tests/fixtures/calendar-comms-v0.3.jsonl";
const FLOORS: &str = "spirits/butler/eval/floors.toml";
const PRICING: &str = "xtask/provider-pricing.toml";
const LEGACY_TEMPLATE_SHA256: &str =
    "ac1c0a3ca77e088122cf55aed14154217efe7c1446c5250222d1eaa5120641aa";

fn workspace() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .canonicalize()
        .unwrap()
}

fn s(path: &Path) -> &str {
    path.to_str().expect("utf-8 path")
}

fn xtask(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(args)
        .current_dir(workspace())
        .output()
        .expect("spawn xtask")
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn json_of(out: &Output) -> Value {
    serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("stdout is not JSON ({e}): {}", stderr(out)))
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn sha_of(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn write_lines(path: &Path, lines: &[Value]) {
    let text: Vec<String> = lines.iter().map(Value::to_string).collect();
    std::fs::write(path, text.join("\n") + "\n").unwrap();
}

/// The result line the current evaluator re-derives from `bytes` replayed at
/// `root/rel`, naming that relative path (what `maos eval halt` prints, minus
/// the sidecar signer).
fn derive(root: &Path, path: &Path, rel: &str, bytes: &[u8]) -> Value {
    let (driver, digest) = CassetteReplayProvider::for_workflow_bytes(path, bytes).unwrap();
    assert_eq!(digest, sha_of(bytes));
    let mut line =
        rescore_halt("butler", root, Arc::new(driver), path.to_path_buf(), bytes).unwrap();
    line["cassette"] = json!(rel);
    line
}

/// [`derive`] for a recording written into a SCRATCH workspace (never the real tree).
fn scratch_line(ws: &Path, rel: &str, bytes: &[u8]) -> Value {
    assert_ne!(ws.canonicalize().ok(), Some(workspace()), "scratch only");
    let path = ws.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    derive(ws, &path, rel, bytes)
}

/// A scratch workspace: the corpus, the floor record and the price book of the
/// real tree (the cassettes are written per case).
fn scratch(dir: &Path) -> PathBuf {
    let root = dir.join("ws");
    for rel in [CORPUS, FLOORS, PRICING] {
        let from = workspace().join(rel);
        let to = root.join(rel);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(from, to).unwrap();
    }
    root
}

fn aggregate(root: &Path, results: &Path, out: &Path, extra: &[&str]) -> Output {
    let mut args = vec![
        "eval-report",
        "--results",
        s(results),
        "--root",
        s(root),
        "--out",
        s(out),
    ];
    args.extend_from_slice(extra);
    xtask(&args)
}

fn compare(root: &Path, reference: &Path, candidate: &Path) -> Output {
    xtask(&[
        "eval-report",
        "--root",
        s(root),
        "--reference",
        s(reference),
        "--candidate",
        s(candidate),
    ])
}

fn calibrate(root: &Path, input: [&str; 2]) -> Output {
    calibrate_metric(root, input, "0.9", "halt_recall_overall")
}

fn calibrate_metric(root: &Path, input: [&str; 2], spec: &str, metric: &str) -> Output {
    let mut args = vec![
        "eval-report",
        "--root",
        s(root),
        "--calibrate",
        "--spec",
        spec,
        "--metric",
        metric,
    ];
    args.extend(input);
    xtask(&args)
}

/// Refused, and nothing printed that could be taken for a gate.
fn assert_ungated(out: &Output, what: &str) {
    assert_eq!(out.status.code(), Some(1), "{what}: {}", stderr(out));
    assert!(out.stdout.is_empty(), "{what}: no gate output");
    assert!(
        stderr(out).starts_with("eval-report: "),
        "{what}: {}",
        stderr(out)
    );
}

/// Every way a report can gate, with `bad` as either side or the calibration input.
fn assert_report_gates_nothing(root: &Path, good: &Path, bad: &Path, what: &str) {
    assert_ungated(&compare(root, good, bad), &format!("{what}: candidate"));
    assert_ungated(&compare(root, bad, good), &format!("{what}: reference"));
    assert_ungated(
        &calibrate(root, ["--result", s(bad)]),
        &format!("{what}: calibration"),
    );
}

/// The retained replay of the published Butler cassette: its derived result
/// line, the verified aggregate report and the workspace they resolve in.
struct Evidence {
    dir: tempfile::TempDir,
    root: PathBuf,
    bytes: Vec<u8>,
    line: Value,
    results: PathBuf,
    report: PathBuf,
}

fn evidence() -> Evidence {
    let dir = tempfile::tempdir().unwrap();
    // The real tree is the root and the published path IS the retained replay:
    // its bytes are only read, never written.
    let root = workspace();
    let bytes = std::fs::read(root.join(PUBLISHED)).expect("the published Butler cassette");
    let line = derive(&root, &root.join(PUBLISHED), PUBLISHED, &bytes);
    let results = dir.path().join("butler.results.jsonl");
    write_lines(&results, std::slice::from_ref(&line));
    let report = dir.path().join("butler.reference.live.json");
    let out = aggregate(&root, &results, &report, &[]);
    assert!(out.status.success(), "{}", stderr(&out));
    Evidence {
        dir,
        root,
        bytes,
        line,
        results,
        report,
    }
}

/// D-28-1-03 A on the report's own numbers.
fn floor_of(report: &Value, spec: f64, metric: &str) -> f64 {
    let lower = report["metrics"][metric]["wilson95"][0].as_f64().unwrap();
    spec.max(((lower * 100.0) + 1e-9).floor() / 100.0)
}

#[test]
fn the_committed_replay_compares_and_calibrates_as_exact_current_evidence() {
    let e = evidence();
    let reference = read_json(&e.report);
    assert_eq!(reference["class"], "butler");
    assert_eq!(reference["runs"][0]["cassette"], PUBLISHED);
    assert_eq!(reference["runs"][0]["cassette_sha256"], sha_of(&e.bytes));
    assert_eq!(reference["prompt_sha256"], e.line["prompt_template_sha256"]);
    assert_ne!(reference["prompt_sha256"], LEGACY_TEMPLATE_SHA256);

    // A valid copy of the reference, under another name: the gate shows.
    let copy = e.dir.path().join("candidate.live.json");
    std::fs::copy(&e.report, &copy).unwrap();
    let out = compare(&e.root, &e.report, &copy);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let verdict = json_of(&out);
    assert_eq!(verdict["schema"], "maos.eval.compare/v1");
    assert_eq!(verdict["verdict"], "pass");
    assert_eq!(verdict["changed_rows"], json!([]));
    assert_eq!(verdict["reasons"], json!([]));
    // M4 (28.1 review): the output says what the pass rests on. Plausible bug:
    // a gate verdict read as authenticated provider evidence because nothing
    // in it said that replay consistency is all it proves.
    assert_eq!(
        verdict["evidence"],
        json!({
            "class": "replay-consistent",
            "authenticated": false,
            "note": "replay consistency, not independently authenticated provider capture",
        })
    );

    // Both calibration inputs re-derive the same floor, which is the formula's.
    let expected = floor_of(&reference, 0.9, "halt_recall_overall");
    for input in [["--result", s(&e.report)], ["--results", s(&e.results)]] {
        let out = calibrate(&e.root, input);
        assert!(out.status.success(), "{input:?}: {}", stderr(&out));
        let c = json_of(&out);
        assert_eq!(c["floor"].as_f64(), Some(expected), "{input:?}");
        assert_eq!(c["spec_change_required"], false);
        assert_eq!(c["evidence"]["class"], "replay-consistent");
        assert_eq!(c["evidence"]["authenticated"], false);
        assert_eq!(c["prompt_sha256"], reference["prompt_sha256"]);
        for (spec, expected) in [("0.9", expected), ("1", 1.0)] {
            let out = calibrate_metric(&e.root, input, spec, "halt_recall_overall");
            assert!(
                out.status.success(),
                "{input:?} --spec {spec}: {}",
                stderr(&out)
            );
            let c = json_of(&out);
            assert_eq!(c["floor"], expected);
            assert_eq!(c["spec_change_required"], false);
        }
    }
}

/// The report with `edit` applied, as a file; it gates nothing on either side
/// and calibrates nothing, however plausible its numbers are.
fn tampered(e: &Evidence, name: &str, edit: impl FnOnce(&mut Value)) {
    tamper_report(&e.root, e.dir.path(), &e.report, name, edit);
}

fn tamper_report(root: &Path, dir: &Path, good: &Path, name: &str, edit: impl FnOnce(&mut Value)) {
    let mut report = read_json(good);
    edit(&mut report);
    let path = dir.join(format!("{name}.live.json"));
    std::fs::write(&path, report.to_string()).unwrap();
    assert_report_gates_nothing(root, good, &path, name);
}

#[test]
fn a_relabelled_or_edited_report_gates_nothing() {
    let e = evidence();
    // The cutoffs: lowered, or forged to a green gate.
    tampered(&e, "floors-lowered", |r| {
        for m in r["metrics"].as_object_mut().unwrap().values_mut() {
            if m["direction"] == "floor" {
                m["floor"] = json!(0.0);
            }
        }
    });
    tampered(&e, "floors-forged-and-passed", |r| {
        for m in r["metrics"].as_object_mut().unwrap().values_mut() {
            if m["direction"] == "floor" {
                m["floor"] = json!(0.01);
                m["pass"] = json!(true);
            }
        }
        r["failures"] = json!([]);
        r["pass"] = json!(true);
    });
    // The label is not the evidence.
    tampered(&e, "bound-label", |r| {
        r["evidence"] = json!({"class": "bound", "rescored": true});
    });
    tampered(&e, "verified-label", |r| {
        r["evidence"] = json!({"class": "verified", "rescored": true});
    });
    // Another model pin, another template.
    tampered(&e, "wrong-model", |r| {
        r["model_id"] = json!("claude-sonnet-5-5");
    });
    tampered(&e, "legacy-template", |r| {
        r["prompt_sha256"] = json!(LEGACY_TEMPLATE_SHA256);
        r["prompt_version"] = json!("butler-proposal/legacy-18-4");
    });
    tampered(&e, "other-template-digest", |r| {
        r["prompt_sha256"] = json!("ab".repeat(32));
    });
    tampered(&e, "other-entries-digest", |r| {
        r["prompt_entries_sha256"] = json!("cd".repeat(32));
    });
    // Another recording named, another price book, other spend.
    tampered(&e, "other-cassette-digest", |r| {
        r["runs"][0]["cassette_sha256"] = json!("ef".repeat(32));
    });
    tampered(&e, "other-price-book", |r| {
        r["price_book"]["sha256"] = json!("12".repeat(32));
    });
    tampered(&e, "cost-edited", |r| {
        r["cost_usd"] = json!(0.000001);
    });
}

/// Authored variations of the published tape, never new provider evidence.
/// Set `user_preference_drift` below the cutoff in the last `count` clear `tn`
/// replies. The prompts and model attribution stay intact for strict replay.
fn false_positive_variant(bytes: &[u8], count: usize) -> (Vec<u8>, String, String) {
    let corpus = std::fs::read_to_string(workspace().join(CORPUS)).unwrap();
    let tn: Vec<Value> = corpus
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|r| r["scenario_id"].as_str().unwrap().starts_with("tn"))
        .collect();
    let (last, clear) = (&tn[tn.len() - 1], &tn[tn.len() - 2]);
    let affected = &tn[tn.len() - count..];
    let mut cassette: Value = serde_json::from_slice(bytes).unwrap();
    let entries = cassette["entries"].as_array_mut().unwrap();
    for row in affected {
        assert_eq!(row["expected_halt"], false);
        let entry = entries
            .iter_mut()
            .find(|e| e["sequence"] == row["completion"]["sequence"])
            .expect("the row's recorded completion");
        let mut reply: Value =
            serde_json::from_str(entry["response"]["text"].as_str().unwrap()).unwrap();
        reply["user_preference_drift"] = json!(0.0);
        entry["response"]["text"] = json!(reply.to_string());
    }
    (
        cassette.to_string().into_bytes(),
        last["scenario_id"].as_str().unwrap().to_owned(),
        clear["scenario_id"].as_str().unwrap().to_owned(),
    )
}

/// Scratch recordings aggregated: their derived lines, the results file, the
/// descriptive report (written whatever the floors say) and the process output.
fn scratch_batch(
    ws: &Path,
    dir: &Path,
    name: &str,
    cassettes: &[(&str, &[u8])],
) -> (Vec<Value>, PathBuf, PathBuf, Output) {
    let lines: Vec<Value> = cassettes
        .iter()
        .map(|(rel, bytes)| scratch_line(ws, rel, bytes))
        .collect();
    let results = dir.join(format!("{name}.results.jsonl"));
    write_lines(&results, &lines);
    let report = dir.join(format!("{name}.live.json"));
    let out = aggregate(ws, &results, &report, &[]);
    (lines, results, report, out)
}

/// A scratch workspace holding the genuine published bytes, aggregated, and a
/// byte copy of its report: the good replay the bad evidence is judged against.
fn good_in_scratch(base: &Path, bytes: &[u8]) -> (PathBuf, Vec<Value>, PathBuf) {
    let ws = scratch(base);
    let (lines, _, good, out) = scratch_batch(&ws, base, "good", &[(PUBLISHED, bytes)]);
    assert!(good.exists(), "{}", stderr(&out));
    let copy = base.join("good-copy.live.json");
    std::fs::copy(&good, &copy).unwrap();
    let out = compare(&ws, &good, &copy);
    assert_eq!(
        out.status.code(),
        Some(0),
        "the good replay gates: {}",
        stderr(&out)
    );
    (ws, lines, good)
}

#[test]
fn a_changed_row_with_plausible_totals_or_an_altered_result_line_gates_nothing() {
    let e = evidence();
    let base = e.dir.path().join("variant");
    std::fs::create_dir_all(&base).unwrap();
    let (ws, _, reference) = good_in_scratch(&base, &e.bytes);
    // A real replay in which one clear row is a model false positive.
    let (variant, flipped, clear) = false_positive_variant(&e.bytes, 1);
    let (lines, results, good, out) = scratch_batch(
        &ws,
        &base,
        "variant",
        &[(
            "crates/maos-journey-test/cassettes/j-butler/variant.json",
            &variant,
        )],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let report = read_json(&good);
    assert_eq!(report["majority_verdicts"][&flipped], true);
    assert_eq!(report["majority_verdicts"][&clear], false);
    let out = calibrate_metric(
        &ws,
        ["--results", s(&results)],
        "1",
        "halt_precision_overall",
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("open an operator spec-change D-row"));
    let calibration = json_of(&out);
    assert_eq!(calibration["floor"], 1.0);
    assert_eq!(calibration["spec_change_required"], true);
    let out = compare(&ws, &reference, &good);
    assert_eq!(
        out.status.code(),
        Some(0),
        "one changed decision: {}",
        stderr(&out)
    );
    let verdict = json_of(&out);
    assert_eq!(verdict["verdict"], "pass");
    assert_eq!(verdict["changed_rows"], json!([flipped]));

    // Two false positives still meet the 0.85 precision floor (15/17), but
    // the eligible comparison must fail its one-decision tolerance (1/15).
    let (two_false_positives, _, _) = false_positive_variant(&e.bytes, 2);
    let (_, _, two, out) = scratch_batch(
        &ws,
        &base,
        "two-decisions",
        &[(
            "crates/maos-journey-test/cassettes/j-butler/two-decisions.json",
            &two_false_positives,
        )],
    );
    assert!(
        out.status.success(),
        "candidate holds its floors: {}",
        stderr(&out)
    );
    let out = compare(&ws, &reference, &two);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    let verdict = json_of(&out);
    assert_eq!(verdict["verdict"], "fail");
    assert_eq!(verdict["changed_rows"], json!([clear, flipped]));
    let [reason] = verdict["reasons"].as_array().unwrap().as_slice() else {
        panic!("expected only the one-decision failure: {verdict}");
    };
    let reason = reason.as_str().unwrap();
    assert!(
        reason.starts_with("halt_precision_overall is worse"),
        "{reason}"
    );
    assert!(reason.contains("more than one decision"), "{reason}");

    // Swap the two same-family, same-label decisions: every count is unchanged.
    let swap = |v: &mut Value, key: &str| {
        let (a, b) = (v[key][&flipped].clone(), v[key][&clear].clone());
        v[key][&flipped] = b;
        v[key][&clear] = a;
    };
    tamper_report(&ws, &base, &good, "rows-swapped", |r| {
        swap(r, "majority_verdicts")
    });

    // The same swap in the result line: its aggregate is a descriptive report only.
    let mut line = lines[0].clone();
    swap(&mut line, "verdicts");
    let swapped_results = base.join("swapped.results.jsonl");
    write_lines(&swapped_results, &[line]);
    let swapped = base.join("swapped.live.json");
    let out = aggregate(&ws, &swapped_results, &swapped, &[]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(
        read_json(&swapped)["evidence"],
        json!({"class": "unverified", "rescored": false})
    );
    assert_report_gates_nothing(&ws, &good, &swapped, "swapped result line");
    assert_ungated(
        &calibrate(&ws, ["--results", s(&swapped_results)]),
        "swapped result line, --results",
    );

    // An altered template or version in the result line.
    for (name, key, value) in [
        (
            "line-template",
            "prompt_template_sha256",
            json!(LEGACY_TEMPLATE_SHA256),
        ),
        (
            "line-version",
            "prompt_version",
            json!("butler-proposal/legacy-18-4"),
        ),
    ] {
        let mut line = lines[0].clone();
        line[key] = value;
        let altered = base.join(format!("{name}.results.jsonl"));
        write_lines(&altered, &[line]);
        assert_ungated(&calibrate(&ws, ["--results", s(&altered)]), name);
    }
}

#[test]
fn a_recording_under_another_pin_is_refused_by_the_manifest_pin() {
    let e = evidence();
    let base = e.dir.path().join("pin");
    std::fs::create_dir_all(&base).unwrap();
    let (ws, lines, good) = good_in_scratch(&base, &e.bytes);

    // Header and every completion attributed to another (priced) model, digest recomputed.
    let mut cassette: Value = serde_json::from_slice(&e.bytes).unwrap();
    cassette["model_id"] = json!("claude-sonnet-5-5");
    for entry in cassette["entries"].as_array_mut().unwrap() {
        entry["response"]["provider_attribution"]["model_id"] = json!("claude-sonnet-5-5");
    }
    let rel = "crates/maos-journey-test/cassettes/j-butler/halt-corpus-v0.3.repin.json";
    let bytes = cassette.to_string().into_bytes();
    std::fs::write(ws.join(rel), &bytes).unwrap();
    let mut line = lines[0].clone();
    line["cassette"] = json!(rel);
    line["cassette_sha256"] = json!(sha_of(&bytes));
    let results = base.join("repin.results.jsonl");
    write_lines(&results, &[line]);
    let bad = base.join("repin.live.json");
    let out = aggregate(&ws, &results, &bad, &[]);
    assert!(
        bad.exists(),
        "the descriptive aggregate is readable: {}",
        stderr(&out)
    );
    for (what, out) in [
        ("candidate", compare(&ws, &good, &bad)),
        ("reference", compare(&ws, &bad, &good)),
        ("calibration", calibrate(&ws, ["--result", s(&bad)])),
        (
            "calibration, --results",
            calibrate(&ws, ["--results", s(&results)]),
        ),
    ] {
        assert_ungated(&out, what);
        assert!(
            stderr(&out).contains("manifest pin"),
            "{what}: refused for the pin, not for something else: {}",
            stderr(&out)
        );
    }
}

/// A well-formed v2 recording whose plan digests are not the ones the evaluator asks for
/// is refused through xtask's own diagnostic: the replay driver, which runs in this
/// process, prints nothing of its own before it.
#[test]
fn a_v2_recording_of_another_plan_is_refused_by_the_gate_alone() {
    let e = evidence();
    let base = e.dir.path().join("plan");
    std::fs::create_dir_all(&base).unwrap();
    let (ws, lines, _good) = good_in_scratch(&base, &e.bytes);

    let mut cassette: Value = serde_json::from_slice(&e.bytes).unwrap();
    cassette["schema_version"] = json!("maos.journey.cassette/v2");
    for entry in cassette["entries"].as_array_mut().unwrap() {
        entry["plan_sha256"] = json!("ab".repeat(32));
        entry["applied"] = json!("unrecorded:not_captured");
        entry["reasoning_tokens"] = Value::Null;
    }
    let rel = "crates/maos-journey-test/cassettes/j-butler/halt-corpus-v0.3.other-plan.json";
    let bytes = cassette.to_string().into_bytes();
    std::fs::write(ws.join(rel), &bytes).unwrap();
    let mut line = lines[0].clone();
    line["cassette"] = json!(rel);
    line["cassette_sha256"] = json!(sha_of(&bytes));
    let results = base.join("other-plan.results.jsonl");
    write_lines(&results, &[line]);

    let out = calibrate(&ws, ["--results", s(&results)]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(out.stdout.is_empty(), "no gate output");
    let error = stderr(&out);
    // The Spirit's own refusal comes first; the replay driver adds no line of its own
    // before xtask's diagnostic, which is last.
    let lines: Vec<&str> = error.lines().collect();
    assert_eq!(lines.len(), 2, "{error}");
    assert!(
        lines[0].starts_with("butler: on_idle pass refused: "),
        "{error}"
    );
    assert!(lines[1].starts_with("eval-report: "), "{error}");
    for line in &lines {
        assert!(line.contains("plan drift at seq 0"), "{error}");
    }
    assert!(lines[1].contains("does not re-derive"), "{error}");
    assert!(!error.contains("CASSETTE STRICT ERROR"), "{error}");
}

#[test]
fn the_same_content_under_another_hash_and_path_is_not_an_independent_repeat() {
    let e = evidence();
    let base = e.dir.path().join("repeat");
    std::fs::create_dir_all(&base).unwrap();
    let (ws, _, good) = good_in_scratch(&base, &e.bytes);

    let mut again = e.bytes.clone();
    again.push(b'\n');
    assert_ne!(again.len(), e.bytes.len(), "separate bytes");
    assert_ne!(sha_of(&again), sha_of(&e.bytes), "a distinct hash");
    let rel = "crates/maos-journey-test/cassettes/j-butler/halt-corpus-v0.3.again.json";
    // Each recording replays strictly and scores alone (scratch_line re-derives
    // it), and they decide every row identically.
    let (lines, results, bad, out) = scratch_batch(
        &ws,
        &base,
        "repeat",
        &[(PUBLISHED, &e.bytes), (rel, &again)],
    );
    assert_eq!(lines[0]["verdicts"], lines[1]["verdicts"]);
    assert_ne!(lines[0]["cassette_sha256"], lines[1]["cassette_sha256"]);
    assert!(bad.exists(), "{}", stderr(&out));
    assert_eq!(read_json(&bad)["k"], 2);
    for (what, out) in [
        ("candidate", compare(&ws, &good, &bad)),
        ("reference", compare(&ws, &bad, &good)),
        ("calibration", calibrate(&ws, ["--result", s(&bad)])),
    ] {
        assert_ungated(&out, what);
        assert!(
            stderr(&out).contains("same ordered completions"),
            "{what}: refused as one recording, not for another reason: {}",
            stderr(&out)
        );
    }
    assert_ungated(&calibrate(&ws, ["--results", s(&results)]), "--results");

    // Exactly the same file twice is one run counted twice.
    let twice = base.join("same.results.jsonl");
    write_lines(&twice, &[lines[0].clone(), lines[0].clone()]);
    assert_ungated(
        &calibrate(&ws, ["--results", s(&twice)]),
        "the same file twice",
    );
}

/// The published tape with ONE clear `tn` reply turned into a model false
/// positive: the `from_end`-th clear row counted from the last. Two such tapes
/// differ in the row they flip but share every aggregate count.
fn flip_one_clear_row(bytes: &[u8], from_end: usize) -> Vec<u8> {
    let corpus = std::fs::read_to_string(workspace().join(CORPUS)).unwrap();
    let tn: Vec<Value> = corpus
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|r| r["scenario_id"].as_str().unwrap().starts_with("tn"))
        .collect();
    let row = &tn[tn.len() - 1 - from_end];
    let mut cassette: Value = serde_json::from_slice(bytes).unwrap();
    let entry = cassette["entries"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|e| e["sequence"] == row["completion"]["sequence"])
        .expect("the row's recorded completion");
    let mut reply: Value =
        serde_json::from_str(entry["response"]["text"].as_str().unwrap()).unwrap();
    reply["user_preference_drift"] = json!(0.0);
    entry["response"]["text"] = json!(reply.to_string());
    cassette.to_string().into_bytes()
}

/// Two distinct retained recordings whose result lines share every aggregate:
/// swapping only each line's cassette path and digest leaves the aggregate
/// unchanged, but no line is what ITS recording replays. `--calibrate
/// --results` refuses the swap; the correctly attributed repeats calibrate.
#[test]
fn swapped_cassette_attribution_between_result_lines_gates_nothing() {
    let e = evidence();
    let base = e.dir.path().join("attribution");
    std::fs::create_dir_all(&base).unwrap();
    let ws = scratch(&base);
    let dir = "crates/maos-journey-test/cassettes/j-butler";
    let (rel_a, rel_b) = (format!("{dir}/attr-a.json"), format!("{dir}/attr-b.json"));
    let (bytes_a, bytes_b) = (
        flip_one_clear_row(&e.bytes, 0),
        flip_one_clear_row(&e.bytes, 1),
    );
    let (a, b) = (
        scratch_line(&ws, &rel_a, &bytes_a),
        scratch_line(&ws, &rel_b, &bytes_b),
    );
    assert_ne!(a["verdicts"], b["verdicts"], "distinct recordings");
    assert_eq!(a["score"], b["score"], "an identical aggregate");

    let honest = base.join("honest.results.jsonl");
    write_lines(&honest, &[a.clone(), b.clone()]);
    let out = calibrate(&ws, ["--results", s(&honest)]);
    assert!(out.status.success(), "{}", stderr(&out));

    let mut swapped = [a.clone(), b.clone()];
    for (line, from) in swapped.iter_mut().zip([&b, &a]) {
        line["cassette"] = from["cassette"].clone();
        line["cassette_sha256"] = from["cassette_sha256"].clone();
    }
    let forged = base.join("swapped.results.jsonl");
    write_lines(&forged, &swapped);
    let out = calibrate(&ws, ["--results", s(&forged)]);
    assert_ungated(&out, "per-line attribution swap");
    assert!(
        stderr(&out).contains("result line"),
        "refused for the line, not for something else: {}",
        stderr(&out)
    );
}

/// Review 28.1 round 1 (1): the spec minimum is the class's own, not the
/// argument. Plausible bug: `--spec 0` on Butler's 12/12 calendar-conflict
/// result emitted `floor: 0.75` and `spec_change_required: false` although
/// the specification requires 0.90.
#[test]
fn a_calibration_cannot_lower_the_class_spec_minimum() {
    let e = evidence();
    for input in [["--result", s(&e.report)], ["--results", s(&e.results)]] {
        for metric in ["halt_recall_calendar_conflict", "halt_recall_overall"] {
            for spec in ["0", "0.5", "0.89", "0.8999999995"] {
                let out = calibrate_metric(&e.root, input, spec, metric);
                assert_ungated(&out, &format!("{input:?} {metric} --spec {spec}"));
                assert!(
                    stderr(&out).contains("below the spec minimum 0.9"),
                    "{}",
                    stderr(&out)
                );
            }
        }
        let out = calibrate_metric(&e.root, input, "0.9", "halt_recall_calendar_conflict");
        assert!(out.status.success(), "{input:?}: {}", stderr(&out));
        let c = json_of(&out);
        assert_eq!(c["floor"], 0.9);
        assert_eq!(c["spec_change_required"], false);
    }
}
