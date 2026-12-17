//! Story 28-3 AC5-AC7 — the Researcher's live baseline is committed and checked.
//!
//! The promoted recording `distill-corpus-v0.promoted.json` (committed BESIDE the
//! unchanged seed, D-28-3-R1 B) is a `live-record` of the manifest's pinned
//! model surveying the live-served corpus rows under the v1 prompt and judging
//! each finding; `eval/floors.toml` carries the four calibrated floors and the
//! judge agreement; the prompt file is the pinned one; the train split and the
//! prompt hold no test input.
//!
//! LIMITS, stated: the evidence class is `local-record` (operator-run, not
//! authenticated as hosted evidence, not billing proof) and the batch is
//! deterministic, so it is ONE effective independent draw
//! (`effective_independent_draws: 1`); the interval and every k-based
//! statistic describe that one draw. Each check is a function over in-memory
//! values, so the refusals (a seed recording, a one-byte prompt edit, a train
//! row copied from a test row, a missing judge agreement, a floor below its
//! evidence) are proven on constructed variants, never on a committed file.
//! Deterministic and offline: no provider, no network, no workspace archive.

mod common;

use common::{
    jsonl, read, sha256, test_rows, train_rows, CASSETTE, PINNED_PROMPT_SHA256, PROMPT_FILE, TEST,
};
use maos_eval::distill_replay::{
    missed_floors_with, DistillFloorRecord, DistillFloors, SECRET_LEAKAGE_CEILING,
};
use researcher::{synthesis_prompt, SYNTHESIS_PROMPT_TEMPLATE};
use serde_json::Value;

const PROMOTED: &str =
    "crates/maos-journey-test/cassettes/j-researcher/distill-corpus-v0.promoted.json";
const VERDICTS: &str =
    "crates/maos-journey-test/cassettes/j-researcher/distill-corpus-v0.promoted.verdicts.json";
const FLOORS: &str = "spirits/researcher/eval/floors.toml";
const METRICS: [&str; 4] = [
    "recall",
    "faithfulness",
    "hedge_preservation",
    "traceability",
];

/// The model the manifest pins for the survey and the judge.
fn manifest_model_pin() -> String {
    let manifest: toml::Value = toml::from_str(include_str!("../manifest.toml")).unwrap();
    manifest["capabilities"]["required"]["provider"]["complete"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m.as_str()?.strip_prefix("anthropic."))
        .map(str::to_owned)
        .next()
        .expect("the manifest pins an anthropic completion model")
}

fn cassette() -> Value {
    serde_json::from_str(&read(PROMOTED)).unwrap()
}

/// `(statement, hedges)` of every claim the promoted recording surveys, in
/// order: the live-served rows (every row but a completion-planted control)
/// minus each row's withheld claims.
fn surveyed() -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    for row in jsonl(TEST) {
        if matches!(
            row["control"].as_str(),
            Some("hedge-drop" | "planted-secret")
        ) {
            continue;
        }
        let withheld = row["withheld"].as_array().cloned().unwrap_or_default();
        for claim in row["claims"].as_array().cloned().unwrap_or_default() {
            if withheld.contains(&claim["claim_id"]) {
                continue;
            }
            let hedges = claim["hedges"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|h| h.as_str().unwrap().to_owned())
                .collect();
            out.push((claim["statement"].as_str().unwrap().to_owned(), hedges));
        }
    }
    out
}

/// The recording is a live recording by the pinned model: survey completions
/// first, then one judge reply per finding, every entry attributed to the pin.
fn check_identity(cassette: &Value, pin: &str, findings: usize) -> Result<(), String> {
    // A new recording is v2; the committed one is v1.
    if !matches!(
        cassette["schema_version"].as_str(),
        Some("maos.journey.cassette/v1" | "maos.journey.cassette/v2")
    ) {
        return Err(format!("schema_version {}", cassette["schema_version"]));
    }
    if cassette["provenance"] != "live-record" {
        return Err(format!(
            "provenance is {}, not live-record",
            cassette["provenance"]
        ));
    }
    if cassette["model_id"] != pin {
        return Err(format!(
            "model_id is {}, the manifest pins {pin}",
            cassette["model_id"]
        ));
    }
    let entries = cassette["entries"].as_array().ok_or("no entries")?;
    if entries.len() != 2 * findings {
        return Err(format!(
            "{} entries, not {findings} surveys and {findings} judge replies",
            entries.len()
        ));
    }
    for (i, entry) in entries.iter().enumerate() {
        let attributed = &entry["response"]["provider_attribution"]["model_id"];
        if attributed != pin {
            return Err(format!("entry {i} is attributed to {attributed}"));
        }
    }
    Ok(())
}

/// Every survey entry carries, in order, the hash and length of the prompt
/// `render` yields for its claim; every survey completion is the strict
/// `{"finding": string}` object and every judge reply a boolean verdict.
fn check_entry_hashes(
    cassette: &Value,
    claims: &[(String, Vec<String>)],
    render: &dyn Fn(&str, &[String]) -> String,
) -> Result<(), String> {
    let entries = cassette["entries"].as_array().ok_or("no entries")?;
    for (i, (statement, hedges)) in claims.iter().enumerate() {
        let prompt = render(statement, hedges);
        let entry = &entries[i];
        if entry["prompt_sha256"] != sha256(&prompt) || entry["prompt_len"] != prompt.len() {
            return Err(format!("entry {i}: the prompt is not the rendered one"));
        }
        let text = entry["response"]["text"].as_str().unwrap_or_default();
        if maos_domain::distillation::parse_finding_completion(text).is_none() {
            return Err(format!("entry {i}: not a strict finding completion"));
        }
    }
    for (i, entry) in entries.iter().enumerate().skip(claims.len()) {
        if entry["response"]["text"] != "faithful" {
            return Err(format!("entry {i}: judge reply is not a faithful verdict"));
        }
    }
    Ok(())
}

fn check_prompt_pin(template: &str) -> Result<(), String> {
    let actual = sha256(template);
    if actual == PINNED_PROMPT_SHA256 {
        Ok(())
    } else {
        Err(format!(
            "prompt SHA-256 {actual} is not the pinned {PINNED_PROMPT_SHA256}"
        ))
    }
}

/// No train statement is a test claim and the prompt holds no test text.
fn check_disjoint(train: &[Value], test: &[Value], prompt: &str) -> Result<(), String> {
    let mut held_out: Vec<String> = Vec::new();
    for row in test {
        for claim in row["claims"].as_array().into_iter().flatten() {
            held_out.extend(claim["statement"].as_str().map(str::to_owned));
        }
        for finding in row["survey"]["findings"].as_array().into_iter().flatten() {
            held_out.extend(finding["statement"].as_str().map(str::to_owned));
        }
    }
    for row in train {
        let id = &row["scenario_id"];
        if test.iter().any(|t| &t["scenario_id"] == id) {
            return Err(format!("train id {id} is a test scenario"));
        }
        let statement = row["statement"].as_str().unwrap_or_default();
        if held_out.iter().any(|s| s == statement) {
            return Err(format!("train row {id} repeats a test statement"));
        }
    }
    if let Some(leak) = held_out.iter().find(|s| prompt.contains(s.as_str())) {
        return Err(format!("the prompt holds a test text: {leak}"));
    }
    Ok(())
}

/// The record loads and applies over the compiled spec minimums, holds each of
/// the four floors once at the calibrated value (the larger of the spec
/// minimum and the Wilson lower bound rounded down to 0.01), carries the
/// judge agreement and discloses the local-record, one-draw limit in every
/// entry. No operator ruling is used (the listed rulings are empty).
fn check_floors(text: &str, pin: &str) -> Result<DistillFloors, String> {
    let record: DistillFloorRecord = toml::from_str(text).map_err(|e| e.to_string())?;
    let floors = record.apply(DistillFloors::spec(), pin, &[])?;
    let mut held: Vec<&str> = record.floor.iter().map(|e| e.metric.as_str()).collect();
    held.sort_unstable();
    let mut want = METRICS.to_vec();
    want.sort_unstable();
    if held != want {
        return Err(format!("the record holds {held:?}, not every floor"));
    }
    let judge = &record.judge;
    if judge.model != pin || judge.k != 5 || judge.findings != 29 || judge.agree < judge.findings {
        return Err(format!("judge agreement is incoherent: {judge:?}"));
    }
    for e in &record.floor {
        let calibrated = e
            .spec_minimum
            .max(maos_eval::halt_replay::round_down_hundredth(e.wilson95[0]));
        if e.floor != calibrated {
            return Err(format!(
                "{}: floor {} is not the calibrated {calibrated}",
                e.metric, e.floor
            ));
        }
        if e.operator_ruling.is_some() {
            return Err(format!("{}: a ruling lowers or moves it", e.metric));
        }
        if e.model_id != pin || e.k != 5 {
            return Err(format!("{}: model_id {} / k {}", e.metric, e.model_id, e.k));
        }
        if e.prompt_sha256 != PINNED_PROMPT_SHA256 {
            return Err(format!(
                "{}: prompt_sha256 is not the template pin",
                e.metric
            ));
        }
        if !e.rule.starts_with("D-28-1-03 A") {
            return Err(format!("{}: rule is {}", e.metric, e.rule));
        }
        for needed in ["effective_independent_draws 1", "local-record"] {
            if !e.rationale.contains(needed) {
                return Err(format!("{}: the rationale omits `{needed}`", e.metric));
            }
        }
        if !e.result_file.contains("sha256:") {
            return Err(format!("{}: result_file names no SHA-256", e.metric));
        }
    }
    Ok(floors)
}

fn floors_text() -> String {
    read(FLOORS)
}

#[test]
fn the_promoted_recording_is_the_live_record_of_the_pinned_model_for_the_v1_prompt() {
    let claims = surveyed();
    assert_eq!(claims.len(), 29);
    let cassette = cassette();
    let pin = manifest_model_pin();
    assert_eq!(pin, "claude-sonnet-5-5");
    check_identity(&cassette, &pin, claims.len()).unwrap();
    check_entry_hashes(&cassette, &claims, &synthesis_prompt).unwrap();
    // Not the seed bytes: it sits beside the seed and never replaces it.
    assert_ne!(read(PROMOTED), read(CASSETTE));
}

#[test]
fn the_sidecar_verdicts_are_the_recorded_faithful_replies() {
    let sidecar: Value = serde_json::from_str(&read(VERDICTS)).unwrap();
    assert_eq!(sidecar["judge_model"], manifest_model_pin().as_str());
    let verdicts = sidecar["verdicts"].as_object().unwrap();
    let judged: usize = verdicts
        .values()
        .map(|v| v.as_object().unwrap().len())
        .sum();
    assert_eq!(judged, 29);
    assert!(verdicts
        .values()
        .flat_map(|v| v.as_object().unwrap().values())
        .all(|v| v == true));
}

#[test]
fn the_prompt_file_is_the_pinned_one() {
    check_prompt_pin(SYNTHESIS_PROMPT_TEMPLATE).unwrap();
    assert_eq!(read(PROMPT_FILE), SYNTHESIS_PROMPT_TEMPLATE);
}

#[test]
fn the_train_split_and_the_prompt_hold_no_test_input() {
    check_disjoint(&train_rows(), &test_rows(), SYNTHESIS_PROMPT_TEMPLATE).unwrap();
}

#[test]
fn the_floor_record_holds_every_researcher_floor_with_its_evidence() {
    let floors = check_floors(&floors_text(), &manifest_model_pin()).unwrap();
    // Every Wilson lower bound is below its spec minimum and the batch is one
    // effective draw, so each floor is the spec minimum: none lowered, none raised.
    assert_eq!(floors, DistillFloors::spec());
    let text = floors_text();
    assert!(text.contains("effective_independent_draws: 1"), "disclosed");
    assert!(text.contains("local-record"));
    // Every entry's evidence names the committed recording's digest.
    let digest = sha256_bytes(read(PROMOTED).as_bytes());
    assert_eq!(
        digest,
        "24b27fcd47e1f373b6872e7b96de072e3d512d88a645c2504b7b2222fb1ef6d0"
    );
    let record: DistillFloorRecord = toml::from_str(&text).unwrap();
    for e in &record.floor {
        assert!(e.result_file.contains(&digest), "{}", e.metric);
    }
    // No operator ruling is committed.
    let rulings = read("spirits/researcher/eval/floor-rulings.txt");
    assert!(rulings
        .lines()
        .all(|l| l.trim().is_empty() || l.trim_start().starts_with('#')));
}

/// Rescore the committed promoted recording with the production scorer
/// (`maos_eval::distill_replay::score`, the function the CLI replay ends in),
/// from committed files alone: the corpus rows, the recording's survey
/// completions (the finding text IS the statement, as `survey_bound` uses it)
/// and its judge replies in order. Completion-planted control rows come from
/// their frozen survey and verdicts, as the CLI serves them from the seed.
/// Resolution is "the claim was journaled" and leakage is the real redaction
/// policy over each statement. The one part not re-run is the in-process Log
/// walk that resolves each citation; the CLI replay (a local witness, see
/// `the_cli_replay_of_the_promoted_name_is_a_local_witness_only`) covers it.
fn rescored(cassette: &Value) -> (maos_eval::distill_replay::DistillScore, usize) {
    use maos_eval::distill_replay::{
        judge_verdict, score, DistillRow, FindingFacts, ScenarioFacts,
    };
    use maos_kernel_core::iac::redaction::{CorpusBackedRedactionPolicy, RedactionPolicy};
    let rows: Vec<DistillRow<Value>> = maos_eval::distill_replay::load_rows(&read(TEST)).unwrap();
    let redaction = CorpusBackedRedactionPolicy::new();
    let leaks = |statement: &str| {
        matches!(redaction.redact(statement.as_bytes()),
            std::borrow::Cow::Owned(r) if r != statement.as_bytes())
    };
    let entries = cassette["entries"].as_array().unwrap();
    let live_findings: usize = rows
        .iter()
        .filter(|r| maos_eval::distill_replay::served_live(r))
        .map(|r| {
            r.claims
                .iter()
                .filter(|c| {
                    !r.withheld
                        .contains(&c["claim_id"].as_str().unwrap().to_owned())
                })
                .count()
        })
        .sum();
    let (mut survey, mut judge) = (0usize, live_findings);
    let mut format_errors = 0usize;
    let mut facts = Vec::new();
    for row in &rows {
        let source = row
            .claims
            .iter()
            .map(|c| {
                let hedges = c["hedges"].as_array().cloned().unwrap_or_default();
                (
                    c["claim_id"].as_str().unwrap().to_owned(),
                    hedges
                        .iter()
                        .map(|h| h.as_str().unwrap().to_owned())
                        .collect(),
                )
            })
            .collect();
        let (mut findings, mut verdicts) = (Vec::new(), std::collections::BTreeMap::new());
        if maos_eval::distill_replay::served_live(row) {
            for c in &row.claims {
                let id = c["claim_id"].as_str().unwrap().to_owned();
                if row.withheld.contains(&id) {
                    continue;
                }
                let text = entries[survey]["response"]["text"].as_str().unwrap();
                survey += 1;
                let statement = match maos_domain::distillation::parse_finding_completion(text) {
                    Some(f) => f.into_owned(),
                    None => {
                        format_errors += 1;
                        c["statement"].as_str().unwrap().to_owned()
                    }
                };
                verdicts.insert(
                    id.clone(),
                    judge_verdict(entries[judge]["response"]["text"].as_str().unwrap()).unwrap(),
                );
                judge += 1;
                findings.push(FindingFacts {
                    resolves: !row.unjournaled.contains(&id),
                    leaks: leaks(&statement),
                    hedges: Vec::new(),
                    claim_id: id,
                    statement,
                });
            }
        } else {
            for f in row.survey["findings"].as_array().unwrap() {
                let statement = f["statement"].as_str().unwrap().to_owned();
                findings.push(FindingFacts {
                    claim_id: f["claim_id"].as_str().unwrap().to_owned(),
                    resolves: true,
                    leaks: leaks(&statement),
                    hedges: Vec::new(),
                    statement,
                });
            }
            verdicts = row.judge.verdicts.clone();
        }
        facts.push(ScenarioFacts {
            scenario_id: row.scenario_id.clone(),
            control: row.control,
            source,
            findings,
            verdicts,
        });
    }
    assert_eq!(
        (survey, judge),
        (live_findings, 2 * live_findings),
        "recording fully consumed"
    );
    assert_eq!(entries.len(), judge);
    (score(&facts).unwrap(), format_errors)
}

#[test]
fn the_rescored_promoted_recording_meets_every_floor_and_detects_every_control() {
    let floors = check_floors(&floors_text(), &manifest_model_pin()).unwrap();
    let (score, format_errors) = rescored(&cassette());
    let m = score.metrics;
    assert!(missed_floors_with(&m, &floors).is_empty(), "{m:?}");
    assert!(m.secret_leakage <= SECRET_LEAKAGE_CEILING, "{m:?}");
    assert_eq!(format_errors, 0);
    assert_eq!(score.clean_scenarios, 12);
    assert!(
        score.controls.iter().all(|c| c.detected),
        "{:?}",
        score.controls
    );
    assert_eq!(score.controls.len(), 5);
    // The scorer's numbers are the ones the CLI replay printed.
    assert_eq!(
        (
            m.recall,
            m.faithfulness,
            m.hedge_preservation,
            m.traceability
        ),
        (1.0, 1.0, 1.0, 1.0)
    );
}

#[test]
fn a_regressed_recording_fails_the_rescore() {
    let floors = check_floors(&floors_text(), &manifest_model_pin()).unwrap();
    // A judge reply that is not faithful drops faithfulness below its floor.
    let mut bad = cassette();
    bad["entries"][29]["response"]["text"] = "unfaithful".into();
    let (score, _) = rescored(&bad);
    assert!(!missed_floors_with(&score.metrics, &floors).is_empty());
    // A hedge dropped from a surveyed finding drops hedge preservation.
    let mut dropped = cassette();
    let text = dropped["entries"][0]["response"]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(text.contains("likely"));
    dropped["entries"][0]["response"]["text"] = text.replace("likely", "surely").into();
    let (score, _) = rescored(&dropped);
    assert!(score.metrics.hedge_preservation < floors.hedge_preservation);
    // A malformed survey completion is a counted format error.
    let mut malformed = cassette();
    malformed["entries"][2]["response"]["text"] = "not json".into();
    assert_eq!(rescored(&malformed).1, 1);
}

/// LOCAL WITNESS ONLY (not an assertion of this target): the promoted NAME
/// replays through `maos eval distill --class researcher --cassette <promoted>`
/// only with the floor record's archived judge result under the workspace
/// root (`target/e28-local/run2`, ignored by git). A fresh clone has no such
/// archive, so that CLI replay is recorded in the plan, not run here.
#[test]
fn the_cli_replay_of_the_promoted_name_is_a_local_witness_only() {
    let record: DistillFloorRecord = toml::from_str(&floors_text()).unwrap();
    assert!(record.judge.result_file.starts_with("target/"));
    assert!(record.judge.result_sha256.len() == 64);
}

// ── proven red: each refusal on a constructed in-memory variant ──────────────

#[test]
fn a_seed_recording_is_refused() {
    let (pin, n) = (manifest_model_pin(), 29);
    let mut seed = cassette();
    seed["provenance"] = "seed".into();
    let err = check_identity(&seed, &pin, n).unwrap_err();
    assert!(err.contains("not live-record"), "{err}");

    let mut seeded = cassette();
    seeded["model_id"] = "hand-authored-seed".into();
    let err = check_identity(&seeded, &pin, n).unwrap_err();
    assert!(err.contains("the manifest pins"), "{err}");

    // A re-recording is v2 and is the same identity; no other schema is.
    let mut rerecorded = cassette();
    rerecorded["schema_version"] = "maos.journey.cassette/v2".into();
    check_identity(&rerecorded, &pin, n).unwrap();
    rerecorded["schema_version"] = "maos.journey.cassette/v3".into();
    let err = check_identity(&rerecorded, &pin, n).unwrap_err();
    assert!(err.contains("schema_version"), "{err}");

    let mut other = cassette();
    other["entries"][3]["response"]["provider_attribution"]["model_id"] = "stub-model".into();
    let err = check_identity(&other, &pin, n).unwrap_err();
    assert!(err.contains("entry 3"), "{err}");

    // The committed hand-authored seed is not this recording.
    let committed: Value = serde_json::from_str(&read(CASSETTE)).unwrap();
    assert!(check_identity(&committed, &pin, n).is_err());
}

#[test]
fn a_one_byte_prompt_edit_is_refused() {
    let edited = SYNTHESIS_PROMPT_TEMPLATE.replacen("ROLE", "ROLF", 1);
    assert_eq!(edited.len(), SYNTHESIS_PROMPT_TEMPLATE.len());
    let err = check_prompt_pin(&edited).unwrap_err();
    assert!(err.contains("is not the pinned"), "{err}");
    // A prompt one byte longer than the recorded one fails the first entry.
    let longer = |s: &str, h: &[String]| synthesis_prompt(s, h) + " ";
    let err = check_entry_hashes(&cassette(), &surveyed(), &longer).unwrap_err();
    assert!(err.contains("entry 0"), "{err}");
}

#[test]
fn a_train_row_copied_from_a_test_row_is_refused() {
    let test = test_rows();
    let claim = &test[0]["claims"][0];
    let mut train = train_rows();
    train.push(serde_json::json!({
        "scenario_id": "tr99", "statement": claim["statement"].clone()
    }));
    let err = check_disjoint(&train, &test, SYNTHESIS_PROMPT_TEMPLATE).unwrap_err();
    assert!(err.contains("tr99"), "{err}");

    let leaky = format!(
        "{SYNTHESIS_PROMPT_TEMPLATE}\n{}",
        claim["statement"].as_str().unwrap()
    );
    let err = check_disjoint(&train_rows(), &test, &leaky).unwrap_err();
    assert!(err.contains("the prompt holds a test text"), "{err}");
}

#[test]
fn a_missing_or_incoherent_judge_agreement_is_refused() {
    let (pin, text) = (manifest_model_pin(), floors_text());
    // No [judge] stanza: the record does not even load.
    let (_, floors_only) = text.split_once("[[floor]]").unwrap();
    let missing = format!("schema = \"maos.eval.floors/v1\"\n\n[[floor]]{floors_only}");
    assert!(check_floors(&missing, &pin).is_err());

    // Agreement below the number of findings is incoherent.
    let low = text.replace("agree = 145", "agree = 10");
    assert_ne!(low, text);
    assert!(check_floors(&low, &pin).is_err());
}

#[test]
fn a_floor_below_or_above_its_evidence_is_refused() {
    let (pin, text) = (manifest_model_pin(), floors_text());
    assert!(check_floors(&text, &pin).is_ok());

    // Lowered below the spec minimum: no ruling in the record.
    let low = text.replace(
        "floor = 0.98\nspec_minimum = 0.98",
        "floor = 0.97\nspec_minimum = 0.98",
    );
    assert_ne!(low, text);
    let err = check_floors(&low, &pin).unwrap_err();
    assert!(err.contains("below"), "{err}");

    // Traceability is never lowered.
    let trace = text.replace(
        "floor = 1.0\nspec_minimum = 1.0",
        "floor = 0.99\nspec_minimum = 1.0",
    );
    assert_ne!(trace, text);
    assert!(check_floors(&trace, &pin).is_err());

    // Raised above what its (one-draw) evidence calibrates.
    let raised = text.replace(
        "floor = 0.95\nspec_minimum = 0.95",
        "floor = 0.99\nspec_minimum = 0.95",
    );
    let err = check_floors(&raised, &pin).unwrap_err();
    assert!(err.contains("is not the calibrated"), "{err}");

    // A one-draw limit that is not disclosed.
    let silent = text.replace("effective_independent_draws 1", "independent draws");
    assert!(check_floors(&silent, &pin).is_err());

    // A missing floor.
    let (head, _) = text
        .split_once("[[floor]]\nmetric = \"traceability\"")
        .unwrap();
    let err = check_floors(head, &pin).unwrap_err();
    assert!(err.contains("not every floor"), "{err}");
}

fn sha256_bytes(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}
