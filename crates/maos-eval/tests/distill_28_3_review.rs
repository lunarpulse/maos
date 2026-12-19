//! Story 28-3 review fixes (findings 1 and 8) — the one strict survey-reply
//! decoder and the Researcher's floor record (its own judge evidence, a
//! non-blank operator ruling).

use maos_eval::distill_replay::{is_finding_completion, DistillFloorRecord, DistillFloors};
use maos_eval::halt_replay::FLOORS_SCHEMA;

#[test]
fn a_survey_reply_that_is_not_exactly_one_finding_object_is_a_format_error_never_a_panic() {
    assert!(is_finding_completion(r#"{"finding":"One sentence."}"#));
    for bad in [
        // The review's panic: one field, but not `finding`.
        r#"{"summary":"One sentence."}"#,
        r#"{}"#,
        r#"{"finding":"x","note":"y"}"#,
        r#"{"finding":"x","finding":"y"}"#,
        r#"{"finding":7}"#,
        r#"["x"]"#,
        "```json\n{\"finding\":\"x\"}\n```",
        "plain text",
        "",
        // Round 2 (H): blank and control-character findings are format errors.
        r#"{"finding":""}"#,
        r#"{"finding":"   "}"#,
        r#"{"finding":"\u0000"}"#,
        r#"{"finding":"line one\nline two"}"#,
    ] {
        assert!(!is_finding_completion(bad), "{bad}");
    }
}

/// Round 2 (A) — a judge reply whose attribution is absent (the provider
/// reported no serving model) or another model's is not pinned-judge evidence.
#[test]
fn a_judge_reply_without_or_with_another_attribution_is_not_pinned_judge_evidence() {
    use maos_domain::ports::inference::{
        InferenceResponse, ProviderAttribution, StopReason, TokenUsage,
    };
    let reply = |model: Option<&str>| InferenceResponse {
        text: "faithful".into(),
        stop_reason: StopReason::StopSequence,
        usage: TokenUsage {
            input_tokens: 1,
            output_tokens: 1,
        },
        provider_attribution: ProviderAttribution {
            provider_id: "anthropic".into(),
            endpoint_url: "x".into(),
            model_id: model.map(Into::into),
        },
    };
    use maos_eval::distill_replay::judge_reply_verdict;
    assert_eq!(
        judge_reply_verdict(&reply(Some(PIN)), "anthropic", PIN),
        Ok(true)
    );
    let none = judge_reply_verdict(&reply(None), "anthropic", PIN).unwrap_err();
    assert!(none.contains("unverified"), "{none}");
    let other =
        judge_reply_verdict(&reply(Some("claude-haiku-5-5")), "anthropic", PIN).unwrap_err();
    assert!(
        other.contains("attribution error")
            && !other.contains("claude-haiku-5-5")
            && !other.contains("unverified"),
        "{other}"
    );
}

const PIN: &str = "claude-sonnet-5-5";

fn prompt_sha() -> String {
    maos_eval::onboarding_gate_corpus::sha256_hex(
        maos_eval::distill_replay::JUDGE_PROMPT.as_bytes(),
    )
}

/// A record text: the judge evidence table (edited by `judge`) and one recall
/// floor of `floor` (spec minimum 0.90, Wilson lower bound 0.93, so 0.93 is
/// the floor its evidence requires) carrying `ruling` when given.
fn record_text(judge: &dyn Fn(String) -> String, floor: f64, ruling: Option<&str>) -> String {
    let judge_table = judge(format!(
        "[judge]\nmodel = \"{PIN}\"\nprompt_sha256 = \"{}\"\nk = 5\nfindings = 3\ncalls = 15\n\
         agree = 14\nresult_file = \"spirits/researcher/eval/judge-repeat.json\"\n\
         result_sha256 = \"{ARCHIVE_SHA}\"\n\
         rule = \"agree = repeats equal to the finding's first verdict\"\nrationale = \"disclosure only\"\n",
        prompt_sha()
    ));
    let mut text = format!("schema = \"{FLOORS_SCHEMA}\"\n{judge_table}");
    text += &format!(
        "[[floor]]\nmetric = \"recall\"\nfloor = {floor}\nspec_minimum = 0.90\n\
         spec_source = \"NFR-Aud-7\"\nmeasured_mean = 0.97\nwilson95 = [0.93, 0.99]\nk = 5\n\
         model_id = \"{PIN}\"\nprompt_sha256 = \"{EVIDENCE_SHA}\"\nrule = \"D-28-1-03 A\"\n\
         rationale = \"test\"\ndate = \"2026-11-25\"\nresult_file = \"r.json\"\n"
    );
    if let Some(ruling) = ruling {
        text += &format!("operator_ruling = \"{ruling}\"\nruling_sha256 = \"{RULING_SHA}\"\n");
    }
    text
}

/// The rulings the tests treat as listed in `FLOOR_RULINGS_FILE`: a TEST-ONLY
/// fixture list (ids no real ruling carries), never the committed list.
const LISTED: [&str; 3] = [
    "D-28-3-90",
    "D-28-3-90 A",
    "RULING-2026-01-01-test-only-fixture",
];

fn apply_listing(text: &str, listed: &[&str]) -> Result<DistillFloors, String> {
    let listed: Vec<String> = listed.iter().map(|s| (*s).to_owned()).collect();
    toml::from_str::<DistillFloorRecord>(text)
        .map_err(|e| e.to_string())
        .and_then(|record| record.apply(DistillFloors::spec(), PIN, &listed))
}

fn apply(text: &str) -> Result<DistillFloors, String> {
    apply_listing(text, &LISTED)
}

fn keep(text: String) -> String {
    text
}

#[test]
fn a_coherent_researcher_record_applies() {
    let floors = apply(&record_text(&keep, 0.93, None)).unwrap();
    assert_eq!(floors.recall, 0.93);
    assert_eq!(floors.faithfulness, DistillFloors::spec().faithfulness);
}

#[test]
fn a_below_spec_floor_needs_a_non_blank_operator_ruling() {
    for blank in ["", "   "] {
        let error = apply(&record_text(&keep, 0.80, Some(blank))).unwrap_err();
        assert!(error.contains("operator ruling"), "{blank:?}: {error}");
    }
    let ruled = apply(&record_text(&keep, 0.80, Some("D-28-3-90 A"))).unwrap();
    assert_eq!(ruled.recall, 0.80);
}

/// Review M6 (28.3): a shape-valid decision id and a 64-hex hash do not lower a
/// floor; the id must be on the committed list. Plausible bug: the loader
/// checked only the id's SHAPE, so an unrelated existing decision such as
/// `D-28-3-03 A` "ruled" a recall floor of 0.80, or any floor, down.
#[test]
fn a_ruling_that_is_not_on_the_list_does_not_lower_a_floor() {
    let text = record_text(&keep, 0.80, Some("D-28-3-03 A"));
    assert!(maos_eval::distill_replay::ruling_shape_ok("D-28-3-03 A"));
    let error = apply(&text).unwrap_err();
    assert!(error.contains("may lower a floor"), "{error}");
    // The same record applies once its id is listed, and not for a different
    // option letter or a different decision of the list.
    assert_eq!(apply_listing(&text, &["D-28-3-03 A"]).unwrap().recall, 0.80);
    for other in [&["D-28-3-03 B"][..], &["D-28-3-03"], &["D-28-3-90 A"], &[]] {
        let error = apply_listing(&text, other).unwrap_err();
        assert!(error.contains("may lower a floor"), "{other:?}: {error}");
    }
    // A floor that needs no ruling never consults the list.
    assert!(apply_listing(&record_text(&keep, 0.93, None), &[]).is_ok());
    // The shipped list is a plain list of ids and, today, empty.
    let shipped = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(maos_eval::distill_replay::FLOOR_RULINGS_FILE),
    )
    .unwrap();
    assert_eq!(
        maos_eval::distill_replay::parse_floor_rulings(&shipped),
        Ok(Vec::new())
    );
    assert!(maos_eval::distill_replay::parse_floor_rulings("D-28-3-03 A\n# c\n\n").is_ok());
    assert!(maos_eval::distill_replay::parse_floor_rulings("whatever\n").is_err());
}

/// Round 3 (6c): the ruling must have the SHAPE of a decision id and the record
/// must carry the SHA-256 of the text it cites; a placeholder is refused.
#[test]
fn a_ruling_must_be_a_decision_id_with_the_hash_of_the_text_it_cites() {
    for ok in LISTED {
        assert!(maos_eval::distill_replay::ruling_shape_ok(ok), "{ok}");
        assert!(apply(&record_text(&keep, 0.80, Some(ok))).is_ok(), "{ok}");
    }
    for bad in [
        "decisions-2026-11-25 D-x",
        "D-x",
        "D-28-3-3",
        "D-28-3-033",
        "D-28-3-03 a",
        "D-28-3-03 AB",
        "D-28-2-03",
        "RULING-2026-11-25-ab",
        "RULING-26-11-25-hedge",
        "RULING-2026-11-25-bad slug",
        "ok because I said so",
    ] {
        assert!(!maos_eval::distill_replay::ruling_shape_ok(bad), "{bad}");
        let error = apply(&record_text(&keep, 0.80, Some(bad))).unwrap_err();
        assert!(error.contains("is not a decision id"), "{bad}: {error}");
    }
    let no_hash = record_text(&keep, 0.80, Some("D-28-3-90 A"))
        .replace(&format!("ruling_sha256 = \"{RULING_SHA}\"\n"), "");
    let error = apply(&no_hash).unwrap_err();
    assert!(error.contains("needs `ruling_sha256`"), "{error}");
    let bad_hash = record_text(&keep, 0.80, Some("D-28-3-90 A")).replace(RULING_SHA, "nothex");
    assert!(apply(&bad_hash)
        .unwrap_err()
        .contains("needs `ruling_sha256`"));
    // A ruling that is not needed (floor not below its evidence) is not inspected.
    assert!(apply(&record_text(&keep, 0.93, Some("whatever"))).is_ok());
}

fn sha(bytes: &[u8]) -> String {
    maos_eval::onboarding_gate_corpus::sha256_hex(bytes)
}

/// A judge-only result line: 3 findings judged 5 times; finding a flips once,
/// b flips twice, c never (agree 4 + 3 + 5 = 12).
fn judge_line() -> serde_json::Value {
    line_with(
        &FINDINGS,
        &output_bytes_of(&FINDINGS),
        &survey_bytes_of(&FINDINGS),
    )
}

/// A judge-only result line over `findings` that digests the given artifacts.
fn line_with(findings: &[(&str, [bool; 5])], output: &[u8], survey: &[u8]) -> serde_json::Value {
    let verdicts: serde_json::Map<String, serde_json::Value> = findings
        .iter()
        .map(|(claim, v)| {
            (
                (*claim).to_owned(),
                serde_json::json!({"k": 5, "verdicts": v}),
            )
        })
        .collect();
    serde_json::json!({
        "event": "eval_distill",
        "cassette": JUDGE_OUT,
        "cassette_sha256": sha(output),
        "judge_prompt_sha256": prompt_sha(),
        "judge_repeat": {
            "k": 5, "judge_calls": 5 * findings.len(),
            "survey_cassette": SURVEY,
            "survey_cassette_sha256": sha(survey),
            "findings": verdicts,
        }
    })
}

const JUDGE_OUT: &str = "spirits/researcher/eval/judge-output.json";
const SURVEY: &str = "spirits/researcher/eval/survey.json";
const FINDINGS: [(&str, [bool; 5]); 3] = [
    ("a", [true, true, false, true, true]),
    ("b", [true, false, false, true, true]),
    ("c", [true, true, true, true, true]),
];

fn prompt_hash(claim: &str) -> String {
    sha(format!("judge prompt for {claim}").as_bytes())
}

/// The byte length of a claim's judge prompt (distinct per claim).
fn prompt_len(claim: &str) -> usize {
    100 + claim.len() + usize::from(claim.as_bytes()[0])
}

fn judge_entry(claim: &str, faithful: bool) -> serde_json::Value {
    serde_json::json!({
        "prompt_sha256": prompt_hash(claim),
        "prompt_len": prompt_len(claim),
        "response": {
            "text": if faithful { "faithful" } else { "unfaithful" },
            "provider_attribution": {"provider_id": "anthropic", "model_id": PIN},
        },
    })
}

fn sequenced(entries: Vec<serde_json::Value>) -> serde_json::Value {
    let entries: Vec<_> = entries
        .into_iter()
        .enumerate()
        .map(|(i, mut entry)| {
            entry["sequence"] = i.into();
            entry
        })
        .collect();
    serde_json::json!({ "provenance": "live-record", "entries": entries })
}

/// The judge output of a line over `findings`: every finding's 5 repeats
/// contiguous, findings in the given order.
fn output_of(findings: &[(&str, [bool; 5])]) -> serde_json::Value {
    sequenced(
        findings
            .iter()
            .flat_map(|(claim, verdicts)| verdicts.iter().map(|v| judge_entry(claim, *v)))
            .collect(),
    )
}

fn output_bytes_of(findings: &[(&str, [bool; 5])]) -> Vec<u8> {
    serde_json::to_vec(&output_of(findings)).unwrap()
}

/// The full survey recording: two survey completions, then one typed pinned
/// judge completion per finding (the original judge prompts, in ask order).
fn survey_of(findings: &[(&str, [bool; 5])]) -> serde_json::Value {
    let surveys = (0..2usize).map(|i| {
        serde_json::json!({
            "prompt_sha256": sha(format!("survey prompt {i}").as_bytes()),
            "prompt_len": 20 + i,
            "response": {
                "text": "{\"finding\":\"x\"}",
                "provider_attribution": {"provider_id": "anthropic", "model_id": PIN},
            },
        })
    });
    let judges = findings.iter().map(|(claim, _)| judge_entry(claim, true));
    sequenced(surveys.chain(judges).collect())
}

fn survey_bytes_of(findings: &[(&str, [bool; 5])]) -> Vec<u8> {
    serde_json::to_vec(&survey_of(findings)).unwrap()
}

fn survey_bytes() -> Vec<u8> {
    survey_bytes_of(&FINDINGS)
}

/// The judge output of [`judge_line`].
fn judge_output() -> serde_json::Value {
    output_of(&FINDINGS)
}

fn judge_output_bytes() -> Vec<u8> {
    output_bytes_of(&FINDINGS)
}

fn place(root: &std::path::Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn expectation() -> Vec<maos_eval::distill_replay::JudgeExpectation> {
    FINDINGS
        .iter()
        .map(|(claim, _)| maos_eval::distill_replay::JudgeExpectation {
            claim_id: (*claim).into(),
            prompt_sha256: prompt_hash(claim),
        })
        .collect()
}

/// A record whose `[judge]` evidence matches `bytes` (the archived line).
fn record_for(bytes: &[u8], agree: usize) -> DistillFloorRecord {
    record_sized(bytes, 3, agree)
}

/// [`record_for`] over `n` findings of 5 repeats.
fn record_sized(bytes: &[u8], n: usize, agree: usize) -> DistillFloorRecord {
    let text = record_text(&keep, 0.93, None)
        .replace(ARCHIVE_SHA, &sha(bytes))
        .replace("findings = 3", &format!("findings = {n}"))
        .replace("calls = 15", &format!("calls = {}", 5 * n))
        .replace("agree = 14", &format!("agree = {agree}"));
    toml::from_str(&text).unwrap()
}

/// Round 3 (6a, 6b): the loader recomputes the evidence from the archived
/// result: hash, counts (from the verdicts, not a typed number) and judge prompt.
#[test]
fn the_loader_recomputes_judge_evidence_from_the_archive() {
    let dir = tempfile::tempdir().unwrap();
    let archived = judge_line();
    let bytes = serde_json::to_vec(&archived).unwrap();
    let rel = "spirits/researcher/eval/judge-repeat.json";
    std::fs::create_dir_all(dir.path().join("spirits/researcher/eval")).unwrap();

    // Absent: an ordinary run passes; the promoting command (`require`) does not.
    let record = record_for(&bytes, 12);
    assert!(record.verify_archive(dir.path(), false).is_ok());
    let error = record.verify_archive(dir.path(), true).unwrap_err();
    assert!(error.contains("--require-archive"), "{error}");

    // Present and true: both modes pass.
    place(dir.path(), rel, &bytes);
    place(dir.path(), JUDGE_OUT, &judge_output_bytes());
    place(dir.path(), SURVEY, &survey_bytes());
    assert!(record.verify_archive(dir.path(), true).is_ok());

    // Invented counts (self-consistent: calls = k * findings, agree in range).
    let error = record_for(&bytes, 13)
        .verify_archive(dir.path(), false)
        .unwrap_err();
    assert!(error.contains("is not what its archive proves"), "{error}");
    // An archive edited after the record named it.
    let mut edited = archived.clone();
    edited["judge_repeat"]["findings"]["a"]["verdicts"] =
        serde_json::json!([true, true, true, true, true]);
    std::fs::write(dir.path().join(rel), serde_json::to_vec(&edited).unwrap()).unwrap();
    let error = record.verify_archive(dir.path(), false).unwrap_err();
    assert!(error.contains("result_sha256"), "{error}");
    // A record naming the wrong judge prompt.
    let mut other_prompt = archived.clone();
    other_prompt["judge_prompt_sha256"] = serde_json::json!("0".repeat(64));
    let other = serde_json::to_vec(&other_prompt).unwrap();
    std::fs::write(dir.path().join(rel), &other).unwrap();
    let error = record_for(&other, 12)
        .verify_archive(dir.path(), false)
        .unwrap_err();
    assert!(error.contains("is not what its archive proves"), "{error}");
    // Not a judge-only line / a verdict list of the wrong length / a lying judge_calls.
    let mut short = archived.clone();
    short["judge_repeat"]["findings"]["c"]["verdicts"] = serde_json::json!([true]);
    assert!(maos_eval::distill_replay::judge_repeat_counts(&short)
        .unwrap_err()
        .contains("exactly 5"));
    let mut calls = archived.clone();
    calls["judge_repeat"]["judge_calls"] = serde_json::json!(16);
    assert!(maos_eval::distill_replay::judge_repeat_counts(&calls)
        .unwrap_err()
        .contains("k * findings"));
    assert!(maos_eval::distill_replay::judge_repeat_counts(
        &serde_json::json!({"event": "eval_distill"})
    )
    .is_err());
    let counts = maos_eval::distill_replay::judge_repeat_counts(&archived).unwrap();
    assert_eq!(
        (counts.k, counts.findings, counts.calls, counts.agree),
        (5, 3, 15, 12)
    );
    // A symlink or directory in the archive's place is not an archive.
    std::fs::remove_file(dir.path().join(rel)).unwrap();
    std::fs::create_dir(dir.path().join(rel)).unwrap();
    assert!(record
        .verify_archive(dir.path(), false)
        .unwrap_err()
        .contains("regular file"));
}

/// A bad `result_sha256` is refused at load.
#[test]
fn evidence_without_a_well_formed_archive_hash_is_refused() {
    let text = record_text(&keep, 0.93, None).replace(ARCHIVE_SHA, "ABC");
    let error = apply(&text).unwrap_err();
    assert!(
        error.contains("result_sha256 must be 64 lowercase hex"),
        "{error}"
    );
}

const ARCHIVE_SHA: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const RULING_SHA: &str = "2222222222222222222222222222222222222222222222222222222222222222";
const EVIDENCE_SHA: &str = "3333333333333333333333333333333333333333333333333333333333333333";

#[test]
fn the_record_carries_the_judge_model_and_agreement_or_it_is_refused() {
    let drop_table = |_: String| String::new();
    let error = apply(&record_text(&drop_table, 0.93, None)).unwrap_err();
    assert!(error.contains("judge"), "{error}");

    let no_agree = |t: String| t.replace("agree = 14\n", "");
    let error = apply(&record_text(&no_agree, 0.93, None)).unwrap_err();
    assert!(error.contains("agree"), "{error}");

    type Edit = Box<dyn Fn(String) -> String>;
    // (case, edit, the message of the check that must fire — not just ANY refusal)
    let cases: Vec<(&str, Edit, &str)> = vec![
        (
            "another model",
            Box::new(|t: String| t.replacen(PIN, "claude-haiku-5-5", 1)),
            "is not the pinned",
        ),
        (
            "another prompt",
            Box::new(|t| t.replace(&prompt_sha(), &"0".repeat(64))),
            "judge prompt_sha256",
        ),
        (
            "k below 2",
            Box::new(|t| t.replace("k = 5\nfindings", "k = 1\nfindings")),
            "one repeat establishes no agreement",
        ),
        (
            "k above the hosted bound (k 11, findings 3, calls 33, agree 33)",
            Box::new(|t| {
                t.replace(
                    "k = 5\nfindings = 3\ncalls = 15\nagree = 14",
                    "k = 11\nfindings = 3\ncalls = 33\nagree = 33",
                )
            }),
            "above the hosted bound 10",
        ),
        (
            "no findings",
            Box::new(|t| t.replace("findings = 3", "findings = 0")),
            "at least one finding",
        ),
        (
            "calls != k * findings",
            Box::new(|t| t.replace("calls = 15", "calls = 16")),
            "calls must equal k * findings",
        ),
        (
            "agree above calls",
            Box::new(|t| t.replace("agree = 14", "agree = 16")),
            "agree must be in",
        ),
        (
            "agree below findings",
            Box::new(|t| t.replace("agree = 14", "agree = 2")),
            "agree must be in",
        ),
        (
            "untraceable result_file",
            Box::new(|t| t.replace("spirits/researcher/eval/judge-repeat.json", "../x")),
            "relative archived path",
        ),
        (
            "blank rule",
            Box::new(|t| {
                t.replace(
                    "rule = \"agree = repeats equal to the finding's first verdict\"",
                    "rule = \" \"",
                )
            }),
            "needs a rule and a rationale",
        ),
    ];
    for (name, edit, fired) in cases {
        let error = apply(&record_text(&*edit, 0.93, None)).unwrap_err();
        assert!(
            error.contains(fired),
            "{name}: wanted `{fired}`, got `{error}`"
        );
    }
}

#[test]
fn no_ruling_lowers_traceability() {
    let text = record_text(&keep, 0.50, Some("D-28-3-90 A"))
        .replace("metric = \"recall\"", "metric = \"traceability\"");
    let error = apply(&text).unwrap_err();
    assert!(
        error.contains("no operator ruling lowers traceability"),
        "{error}"
    );
    // The same ruling still lowers recall (the open decision J-2 of the evidence note).
    let recall = record_text(&keep, 0.50, Some("D-28-3-90 A"));
    assert_eq!(apply(&recall).unwrap().recall, 0.50);
}

#[test]
fn non_finite_or_out_of_range_evidence_is_refused() {
    for (field, bad) in [
        ("measured_mean = 0.97", "measured_mean = 1.5"),
        ("wilson95 = [0.93, 0.99]", "wilson95 = [0.99, 0.93]"),
        ("wilson95 = [0.93, 0.99]", "wilson95 = [0.93, 1.2]"),
        ("spec_minimum = 0.90", "spec_minimum = nan"),
        ("floor = 0.93", "floor = 1.5"),
    ] {
        let text = record_text(&keep, 0.93, None).replace(field, bad);
        let error = apply(&text).unwrap_err();
        assert!(
            error.contains("must be finite and within [0, 1]"),
            "{bad}: {error}"
        );
    }
}

/// The calibrated gate (`gate_failures_with`, what `maos eval distill` runs)
/// keeps NFR-Aud-7's zero-tolerance leakage ceiling: a clean scenario whose
/// finding trips redaction fails the run even when every floor holds.
#[test]
fn the_calibrated_gate_holds_the_zero_leakage_ceiling() {
    use maos_eval::distill_replay::{gate_failures_with, DistillScore, FiveMetrics};
    let score = |secret_leakage: f64| DistillScore {
        metrics: FiveMetrics {
            recall: 1.0,
            faithfulness: 1.0,
            hedge_preservation: 1.0,
            traceability: 1.0,
            secret_leakage,
            format_errors: 0,
        },
        clean_scenarios: 1,
        controls: Vec::new(),
    };
    let spec = DistillFloors::spec();
    assert!(gate_failures_with(&score(0.0), &spec).is_empty());
    let failures = gate_failures_with(&score(0.04), &spec);
    assert!(
        failures
            .iter()
            .any(|f| f.starts_with("secret_leakage 0.040 misses its floor")),
        "{failures:?}"
    );
}

/// The archive result, both artifacts and the record naming them under a fresh root.
fn archive() -> (tempfile::TempDir, DistillFloorRecord) {
    let dir = tempfile::tempdir().unwrap();
    let bytes = serde_json::to_vec(&judge_line()).unwrap();
    place(
        dir.path(),
        "spirits/researcher/eval/judge-repeat.json",
        &bytes,
    );
    (dir, record_for(&bytes, 12))
}

/// Archive proof requires BOTH underlying artifacts and re-hashes each.
#[test]
fn archive_proof_requires_and_rehashes_both_underlying_artifacts() {
    let (dir, record) = archive();
    let error = record.verify_archive(dir.path(), true).unwrap_err();
    assert!(error.contains("--require-archive"), "{error}");
    place(dir.path(), SURVEY, &survey_bytes());
    assert!(
        record.verify_archive(dir.path(), true).is_err(),
        "judge output absent"
    );
    std::fs::remove_file(dir.path().join(SURVEY)).unwrap();
    place(dir.path(), JUDGE_OUT, &judge_output_bytes());
    assert!(
        record.verify_archive(dir.path(), true).is_err(),
        "survey absent"
    );
    place(dir.path(), SURVEY, &survey_bytes());
    record.verify_archive(dir.path(), true).unwrap();
    record.verify_archive(dir.path(), false).unwrap();

    // Each artifact edited after the line digested it.
    place(dir.path(), SURVEY, br#"{"entries": []}"#);
    let error = record.verify_archive(dir.path(), true).unwrap_err();
    assert!(
        error.contains("survey cassette") && error.contains("digest"),
        "{error}"
    );
    assert!(record.verify_archive(dir.path(), false).is_err());
    place(dir.path(), SURVEY, &survey_bytes());
    let mut edited = judge_output();
    edited["entries"][0]["response"]["text"] = serde_json::json!("unfaithful");
    place(dir.path(), JUDGE_OUT, &serde_json::to_vec(&edited).unwrap());
    let error = record.verify_archive(dir.path(), true).unwrap_err();
    assert!(
        error.contains("judge output cassette") && error.contains("digest"),
        "{error}"
    );
}

/// A result line that names no artifact cannot back required proof; one whose
/// two artifacts are the same file is not a survey plus a judge output.
#[test]
fn required_proof_refuses_a_line_without_two_distinct_artifacts() {
    let dir = tempfile::tempdir().unwrap();
    let mut bare = judge_line();
    bare.as_object_mut().unwrap().remove("cassette");
    bare.as_object_mut().unwrap().remove("cassette_sha256");
    let bytes = serde_json::to_vec(&bare).unwrap();
    place(
        dir.path(),
        "spirits/researcher/eval/judge-repeat.json",
        &bytes,
    );
    let record = record_for(&bytes, 12);
    assert!(record
        .verify_archive(dir.path(), true)
        .unwrap_err()
        .contains("names no survey"));

    let mut same = judge_line();
    same["judge_repeat"]["survey_cassette"] = serde_json::json!(JUDGE_OUT);
    same["judge_repeat"]["survey_cassette_sha256"] = serde_json::json!(sha(&judge_output_bytes()));
    let bytes = serde_json::to_vec(&same).unwrap();
    place(
        dir.path(),
        "spirits/researcher/eval/judge-repeat.json",
        &bytes,
    );
    place(dir.path(), JUDGE_OUT, &judge_output_bytes());
    let record = record_for(&bytes, 12);
    assert!(record
        .verify_archive(dir.path(), true)
        .unwrap_err()
        .contains("one artifact"));
}

/// Place `line` and its two artifacts under a fresh root, with the record
/// that names the archived line.
fn present(
    line: &serde_json::Value,
    output: &[u8],
    survey: &[u8],
) -> (tempfile::TempDir, DistillFloorRecord) {
    let dir = tempfile::tempdir().unwrap();
    let bytes = serde_json::to_vec(line).unwrap();
    place(
        dir.path(),
        "spirits/researcher/eval/judge-repeat.json",
        &bytes,
    );
    place(dir.path(), JUDGE_OUT, output);
    place(dir.path(), SURVEY, survey);
    let counts = maos_eval::distill_replay::judge_repeat_counts(line).unwrap();
    (dir, record_sized(&bytes, counts.findings, counts.agree))
}

/// A present archive need not have the corpus' size: two findings (10 judge
/// calls) behind a survey recording of two surveys and two judge prompts pass.
#[test]
fn a_smaller_than_corpus_archive_in_survey_order_passes() {
    let findings = &FINDINGS[..2];
    let output = output_bytes_of(findings);
    let survey = survey_bytes_of(findings);
    let (dir, record) = present(&line_with(findings, &output, &survey), &output, &survey);
    record.verify_archive(dir.path(), true).unwrap();
    record.verify_archive(dir.path(), false).unwrap();
}

/// A whole judge block moved to another position, every dependent digest
/// refreshed: the digests, identity and replay all hold, so only the order
/// against the survey cassette's trailing judge entries refuses it.
#[test]
fn a_whole_block_reorder_with_refreshed_digests_is_refused_by_survey_order() {
    let mut output = judge_output();
    let entries = output["entries"].as_array_mut().unwrap();
    for i in 0..5 {
        entries.swap(i, 10 + i);
    }
    resequence(&mut output);
    let output = serde_json::to_vec(&output).unwrap();
    let survey = survey_bytes();
    let line = line_with(&FINDINGS, &output, &survey);
    maos_eval::distill_replay::verify_judge_replay(
        &line,
        &serde_json::from_slice(&output).unwrap(),
        None,
        "anthropic",
        PIN,
    )
    .unwrap();
    let (dir, record) = present(&line, &output, &survey);
    let error = record.verify_archive(dir.path(), true).unwrap_err();
    assert!(
        error.contains("judge reply 0 is not bound to the prompt")
            && error.contains("survey cassette's judge entry 2"),
        "{error}"
    );
    assert!(
        record.verify_archive(dir.path(), false).unwrap_err() == error,
        "an ordinary run proves the same order"
    );
}

type Mutate = Box<dyn Fn(&mut serde_json::Value, &mut serde_json::Value)>;

fn boxed(f: impl Fn(&mut serde_json::Value, &mut serde_json::Value) + 'static) -> Mutate {
    Box::new(f)
}

/// Malformed layouts of a present archive, each with consistent digests.
#[test]
fn a_survey_or_output_that_is_not_the_full_ordered_recording_is_refused() {
    let cases: Vec<(&str, Mutate, &str)> = vec![
        (
            "no survey entry before the judge tail",
            boxed(|survey, _| {
                let entries = survey["entries"].as_array_mut().unwrap();
                entries.drain(..2);
                resequence(survey);
            }),
            "full recording",
        ),
        (
            "shorter than the findings",
            boxed(|survey, _| {
                survey["entries"].as_array_mut().unwrap().drain(..3);
                resequence(survey);
            }),
            "full recording",
        ),
        (
            "a seed survey",
            boxed(|survey, _| survey["provenance"] = serde_json::json!("seed")),
            "live-record",
        ),
        (
            "survey out of sequence",
            boxed(|survey, _| survey["entries"][1]["sequence"] = serde_json::json!(9)),
            "out of sequence",
        ),
        (
            "tail without a prompt length",
            boxed(|survey, _| {
                survey["entries"][3]
                    .as_object_mut()
                    .unwrap()
                    .remove("prompt_len");
            }),
            "survey cassette judge entry 3",
        ),
        (
            "tail with a wildcard hash",
            boxed(|survey, _| {
                survey["entries"][3]["prompt_sha256"] = serde_json::json!("0".repeat(64));
            }),
            "survey cassette judge entry 3",
        ),
        (
            "tail reply not typed",
            boxed(|survey, _| {
                survey["entries"][4]["response"]["text"] = serde_json::json!("maybe");
            }),
            "survey cassette judge entry 4",
        ),
        (
            "tail reply not pinned",
            boxed(|survey, _| {
                survey["entries"][2]["response"]["provider_attribution"]["model_id"] =
                    serde_json::json!("other");
            }),
            "survey cassette judge entry 2",
        ),
        (
            "output block with another prompt length",
            boxed(|_, output| output["entries"][7]["prompt_len"] = serde_json::json!(1)),
            "judge reply 7 is not bound",
        ),
        (
            "output block unbound",
            boxed(|_, output| {
                output["entries"][12]
                    .as_object_mut()
                    .unwrap()
                    .remove("prompt_len");
            }),
            "judge reply 12 is not bound",
        ),
    ];
    for (name, mutate, needle) in cases {
        let (mut survey, mut output) = (survey_of(&FINDINGS), judge_output());
        mutate(&mut survey, &mut output);
        let (output, survey) = (
            serde_json::to_vec(&output).unwrap(),
            serde_json::to_vec(&survey).unwrap(),
        );
        let (dir, record) = present(&line_with(&FINDINGS, &output, &survey), &output, &survey);
        let error = record.verify_archive(dir.path(), true).unwrap_err();
        assert!(error.contains(needle), "{name}: {error}");
    }
}

#[test]
fn the_judge_output_replays_in_order_to_the_reported_verdicts_and_agreement() {
    use maos_eval::distill_replay::verify_judge_replay;
    let line = judge_line();
    let counts = verify_judge_replay(&line, &judge_output(), None, "anthropic", PIN).unwrap();
    assert_eq!(counts.agree, 12);
    let ordered = expectation();
    verify_judge_replay(&line, &judge_output(), Some(&ordered), "anthropic", PIN).unwrap();

    let entry = |output: &mut serde_json::Value, i: usize| output["entries"][i].clone();
    // A non-boolean reply at the first, a middle and the last position.
    for position in [0usize, 7, 14] {
        for reply in ["maybe", "faithful unfaithful", ""] {
            let mut output = judge_output();
            output["entries"][position]["response"]["text"] = serde_json::json!(reply);
            let error = verify_judge_replay(&line, &output, None, "anthropic", PIN).unwrap_err();
            assert!(
                error.contains(&format!("judge reply {position}")),
                "{position} {reply}: {error}"
            );
        }
    }
    // Another model's or no attribution at a later position.
    let mut other = judge_output();
    other["entries"][9]["response"]["provider_attribution"]["model_id"] =
        serde_json::json!("other");
    assert!(verify_judge_replay(&line, &other, None, "anthropic", PIN)
        .unwrap_err()
        .contains("not the pinned"));
    let mut unattributed = judge_output();
    unattributed["entries"][11]["response"]["provider_attribution"] =
        serde_json::json!({"provider_id": "anthropic"});
    assert!(
        verify_judge_replay(&line, &unattributed, None, "anthropic", PIN)
            .unwrap_err()
            .contains("no model attribution")
    );
    // A reply that disagrees with the line's verdict for its finding.
    let mut flipped = judge_output();
    flipped["entries"][2] = judge_entry("a", true);
    resequence(&mut flipped);
    assert!(verify_judge_replay(&line, &flipped, None, "anthropic", PIN).is_err());
    // Interleaved repeats of different findings.
    let mut interleaved = judge_output();
    let (first, sixth) = (entry(&mut interleaved, 0), entry(&mut interleaved, 5));
    interleaved["entries"][0] = sixth;
    interleaved["entries"][5] = first;
    resequence(&mut interleaved);
    assert!(
        verify_judge_replay(&line, &interleaved, None, "anthropic", PIN)
            .unwrap_err()
            .contains("out of order")
    );
    // Whole findings swapped: only the ordered expectation can tell.
    let mut swapped = judge_output();
    let entries = swapped["entries"].as_array_mut().unwrap();
    for i in 0..5 {
        entries.swap(i, 10 + i);
    }
    resequence(&mut swapped);
    verify_judge_replay(&line, &swapped, None, "anthropic", PIN).unwrap();
    assert!(
        verify_judge_replay(&line, &swapped, Some(&ordered), "anthropic", PIN)
            .unwrap_err()
            .contains("order or prompt")
    );
    // A short output, and an expectation for the wrong number of findings.
    let mut short = judge_output();
    short["entries"].as_array_mut().unwrap().pop();
    assert!(verify_judge_replay(&line, &short, None, "anthropic", PIN).is_err());
    assert!(verify_judge_replay(
        &line,
        &judge_output(),
        Some(&ordered[..2]),
        "anthropic",
        PIN
    )
    .is_err());
    // A later non-boolean verdict in the LINE is refused, not counted as disagreement.
    let mut typed = judge_line();
    typed["judge_repeat"]["findings"]["c"]["verdicts"][4] = serde_json::json!("faithful");
    assert!(maos_eval::distill_replay::judge_repeat_counts(&typed)
        .unwrap_err()
        .contains("not a boolean"));
}

fn resequence(output: &mut serde_json::Value) {
    for (i, entry) in output["entries"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        entry["sequence"] = i.into();
    }
}

/// Judge-only recording verification needs a `live-record` cassette whose
/// entries are numbered contiguously from 0.
#[test]
fn a_judge_recording_must_be_live_record_and_contiguous() {
    use maos_eval::distill_replay::{check_recording, verify_judge_replay};
    let line = judge_line();
    check_recording(&judge_output()).unwrap();
    let mut seed = judge_output();
    seed["provenance"] = serde_json::json!("seed");
    let error = verify_judge_replay(&line, &seed, None, "anthropic", PIN).unwrap_err();
    assert!(error.contains("live-record"), "{error}");
    let mut bare = judge_output();
    bare.as_object_mut().unwrap().remove("provenance");
    assert!(verify_judge_replay(&line, &bare, None, "anthropic", PIN)
        .unwrap_err()
        .contains("live-record"));
    let mut gap = judge_output();
    gap["entries"][4]["sequence"] = serde_json::json!(40);
    let error = verify_judge_replay(&line, &gap, None, "anthropic", PIN).unwrap_err();
    assert!(error.contains("entry 4 is out of sequence"), "{error}");
    let mut repeated = judge_output();
    repeated["entries"][3]["sequence"] = serde_json::json!(2);
    assert!(
        verify_judge_replay(&line, &repeated, None, "anthropic", PIN)
            .unwrap_err()
            .contains("out of sequence")
    );
    let mut missing = judge_output();
    missing["entries"][0]
        .as_object_mut()
        .unwrap()
        .remove("sequence");
    assert!(verify_judge_replay(&line, &missing, None, "anthropic", PIN)
        .unwrap_err()
        .contains("out of sequence"));
}

/// An optional file that does not exist is `None` only where the workspace
/// puts it: an ancestor that leaves the root is refused with the leaf missing.
#[cfg(unix)]
#[test]
fn a_missing_optional_file_behind_an_escaping_ancestor_is_refused() {
    use maos_eval::distill_replay::{read_in_root, FLOORS_FILE};
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("spirits/researcher")).unwrap();
    assert!(
        read_in_root(root.path(), FLOORS_FILE, false, "floor record")
            .unwrap()
            .is_none()
    );

    let outside = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(outside.path().join("researcher")).unwrap();
    let aliased = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), aliased.path().join("spirits")).unwrap();
    let error = read_in_root(aliased.path(), FLOORS_FILE, false, "floor record").unwrap_err();
    assert!(error.contains("outside the workspace root"), "{error}");

    let dangling = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(
        outside.path().join("nowhere"),
        dangling.path().join("spirits"),
    )
    .unwrap();
    assert!(read_in_root(dangling.path(), FLOORS_FILE, false, "floor record").is_err());
}

/// An ancestor directory that aliases a location outside the root is refused
/// whether or not the archive is required; a lexical in-root path with `.`
/// components still resolves.
#[cfg(unix)]
#[test]
fn an_ancestor_alias_outside_the_root_is_refused_and_dot_paths_resolve() {
    let outside = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let bytes = serde_json::to_vec(&judge_line()).unwrap();
    place(outside.path(), "researcher/eval/judge-repeat.json", &bytes);
    std::os::unix::fs::symlink(outside.path(), root.path().join("spirits")).unwrap();
    let record = record_for(&bytes, 12);
    for require in [false, true] {
        let error = record.verify_archive(root.path(), require).unwrap_err();
        assert!(
            error.contains("outside the workspace root"),
            "{require}: {error}"
        );
    }

    let inside = tempfile::tempdir().unwrap();
    place(inside.path(), "a/f.json", b"{}");
    let dotted = inside.path().join(".");
    let (canonical, relative) =
        maos_eval::distill_replay::contain_in_root(&dotted, &dotted.join("a/./f.json")).unwrap();
    assert_eq!(relative, "a/f.json");
    assert!(canonical.is_absolute());
    assert!(maos_eval::distill_replay::contain_in_root(
        inside.path(),
        &outside.path().join("researcher/eval/judge-repeat.json")
    )
    .unwrap_err()
    .contains("outside the workspace root"));
    assert!(maos_eval::distill_replay::contain_in_root(inside.path(), inside.path()).is_err());
}

/// A ruling id with a multi-byte character at any position is a shape error,
/// never a slicing panic.
#[test]
fn a_non_ascii_ruling_id_is_refused_without_panicking() {
    for bad in [
        "D-28-3-é",
        "D-28-3-0é",
        "D-28-3-é0",
        "D-28-3-0\u{1F600}",
        "D-28-3-03 É",
        "RULING-2026-11-25-héllo",
        "RULING-2026-11-25-\u{1F600}\u{1F600}\u{1F600}",
    ] {
        assert!(!maos_eval::distill_replay::ruling_shape_ok(bad), "{bad}");
        let error = apply(&record_text(&keep, 0.80, Some(bad))).unwrap_err();
        assert!(error.contains("is not a decision id"), "{bad}: {error}");
    }
}

/// A configured judge row whose prompt hash is not the shipped prompt's is a
/// stale pin: `wire_model` refuses it before any record or call.
#[test]
fn a_judge_config_row_with_a_stale_prompt_hash_is_refused() {
    let config = |hash: &str| -> maos_eval::distill_replay::JudgeConfig {
        toml::from_str(&format!(
            "[judge.researcher-faithfulness]\nmodel = \"anthropic:{PIN}@2026-10-25\"\n\
             determinism = \"prefer-greedy\"\n\
             prompt_version_hash = \"{hash}\"\n"
        ))
        .unwrap()
    };
    assert_eq!(config(&prompt_sha()).wire_model().unwrap(), PIN);
    let error = config(&"0".repeat(64)).wire_model().unwrap_err();
    assert!(error.contains("stale"), "{error}");
}

/// The judge makes one contract; a row naming another is refused before any
/// record or call, without echoing what it named.
#[test]
fn a_judge_config_row_that_is_not_prefer_greedy_is_refused() {
    let config: maos_eval::distill_replay::JudgeConfig = toml::from_str(&format!(
        "[judge.researcher-faithfulness]\nmodel = \"anthropic:{PIN}@2026-10-25\"\n\
         determinism = \"sampled-marker\"\nprompt_version_hash = \"{}\"\n",
        prompt_sha()
    ))
    .unwrap();
    let error = config.wire_model().unwrap_err();
    assert!(error.contains("determinism"), "{error}");
    assert!(!error.contains("sampled-marker"), "{error}");
}

/// 28-3 correction round 1 (A): the Researcher loader shares the halt loader's
/// per-entry checks. Plausible bug: a present record with `floor = []`, a
/// `k = 0` or blank-digest entry, or an unruled below-spec measured mean still
/// applied, so a hollow record counted as calibration.
#[test]
fn a_record_without_real_measured_evidence_is_refused_like_the_halt_loader() {
    let ok = record_text(&keep, 0.93, None);
    assert!(apply(&ok).is_ok());
    let head = ok.split("[[floor]]").next().unwrap();
    let empty = format!("floor = []\n{head}");
    assert!(apply(&empty).unwrap_err().contains("no floor entries"));
    let zero_k = ok.replace(
        "wilson95 = [0.93, 0.99]\nk = 5",
        "wilson95 = [0.93, 0.99]\nk = 0",
    );
    assert!(apply(&zero_k).unwrap_err().contains("k must be positive"));
    let blank = ok.replace(
        &format!("prompt_sha256 = \"{EVIDENCE_SHA}\"\nrule"),
        "prompt_sha256 = \"\"\nrule",
    );
    assert!(apply(&blank).unwrap_err().contains("prompt_sha256"));
    let below = ok.replace("measured_mean = 0.97", "measured_mean = 0.50");
    assert!(apply(&below).unwrap_err().contains("measured mean"));
}

/// 28-3 correction round 1 (5, B, C, 6): the pinned provider/model PAIR is
/// required of every judge reply and a malformed reply's text never reaches
/// the error.
#[test]
fn a_judge_reply_needs_the_pinned_provider_and_a_malformed_one_is_never_echoed() {
    use maos_eval::distill_replay::{judge_text_verdict, verify_judge_replay};
    for provider in [None, Some(""), Some("openai")] {
        assert!(
            judge_text_verdict("faithful", provider, Some(PIN), "anthropic", PIN).is_err(),
            "{provider:?}"
        );
    }
    assert_eq!(
        judge_text_verdict("faithful", Some("anthropic"), Some(PIN), "anthropic", PIN),
        Ok(true)
    );
    let secret = "SECRET-REPLY-TEXT";
    let error =
        judge_text_verdict(secret, Some("anthropic"), Some(PIN), "anthropic", PIN).unwrap_err();
    assert!(
        error.contains("invalid judge verdict") && !error.contains(secret),
        "{error}"
    );

    let line = judge_line();
    verify_judge_replay(&line, &judge_output(), None, "anthropic", PIN).unwrap();
    let mut missing = judge_output();
    missing["entries"][3]["response"]["provider_attribution"]
        .as_object_mut()
        .unwrap()
        .remove("provider_id");
    assert!(verify_judge_replay(&line, &missing, None, "anthropic", PIN)
        .unwrap_err()
        .contains("provider attribution"));
    let mut wrong = judge_output();
    wrong["entries"][3]["response"]["provider_attribution"]["provider_id"] =
        serde_json::json!("openai");
    assert!(verify_judge_replay(&line, &wrong, None, "anthropic", PIN).is_err());
    let mut malformed = judge_output();
    malformed["entries"][3]["response"]["text"] = serde_json::json!(secret);
    let error = verify_judge_replay(&line, &malformed, None, "anthropic", PIN).unwrap_err();
    assert!(
        error.contains("judge reply 3") && !error.contains(secret),
        "{error}"
    );
}

/// 28-3 correction round 1 (1): the promoted name is trusted only through the
/// floor record's archived judge result's survey digest.
#[test]
fn the_promoted_name_needs_the_digest_the_archived_judge_result_names() {
    use maos_eval::distill_replay::{check_promotion, is_promoted_name};
    assert!(is_promoted_name(std::path::Path::new(
        "x/distill-corpus-v0.promoted.json"
    )));
    assert!(!is_promoted_name(std::path::Path::new(
        "x/distill-corpus-v0.json"
    )));
    let (dir, record) = archive();
    let survey = sha(&survey_bytes_of(&FINDINGS));
    check_promotion(Some(&record), dir.path(), &survey).unwrap();
    assert!(check_promotion(Some(&record), dir.path(), &sha(b"a seed copy")).is_err());
    assert!(check_promotion(None, dir.path(), &survey).is_err());
}

/// 28-3 correction round 2 (2): an archive that repeats a key (hash-matching,
/// so the record names it) is refused on the promotion and archive-verification
/// paths; "the last key wins" would authorize the digest that comes last.
#[test]
fn a_duplicate_key_in_the_archived_judge_result_is_refused() {
    use maos_eval::distill_replay::{check_promotion, strict_json};
    let survey = sha(&survey_bytes_of(&FINDINGS));
    let honest = serde_json::to_string(&judge_line()).unwrap();
    let key = format!("\"survey_cassette_sha256\":\"{survey}\"");
    assert!(honest.contains(&key));
    let doubled = honest.replacen(
        &key,
        &format!("\"survey_cassette_sha256\":\"{}\",{key}", "a".repeat(64)),
        1,
    );
    let dir = tempfile::tempdir().unwrap();
    place(
        dir.path(),
        "spirits/researcher/eval/judge-repeat.json",
        doubled.as_bytes(),
    );
    let record = record_for(doubled.as_bytes(), 12);
    // The last key matches the promoted digest, so only strictness refuses it.
    let error = check_promotion(Some(&record), dir.path(), &survey).unwrap_err();
    assert!(error.contains("duplicate key"), "{error}");
    place(dir.path(), SURVEY, &survey_bytes());
    place(dir.path(), JUDGE_OUT, &judge_output_bytes());
    let error = record.verify_archive(dir.path(), true).unwrap_err();
    assert!(error.contains("duplicate key"), "{error}");
    // The refusal names the parser location, never the repeated key.
    let secret = br#"{"SECRET-KEY-NAME":1,"SECRET-KEY-NAME":2}"#;
    let error = strict_json(secret).unwrap_err();
    assert!(
        error.contains("duplicate key") && !error.contains("SECRET-KEY-NAME"),
        "{error}"
    );
    assert!(strict_json(br#"{"a":{"b":1},"c":[{"b":2}]}"#).is_ok());
}

/// 28-3 correction round 2 (3): a ruling is the exception for a below-spec mean
/// as well as for a lowered floor, and must be a listed, hashed decision in
/// both cases (also when the floor equals the one its evidence requires).
#[test]
fn a_below_spec_mean_needs_a_validated_ruling_even_at_the_required_floor() {
    let below = |ruling: Option<&str>| {
        record_text(&keep, 0.93, ruling).replace("measured_mean = 0.97", "measured_mean = 0.85")
    };
    // floor == required (0.93): nothing but the mean needs an exception.
    let error = apply(&below(None)).unwrap_err();
    assert!(error.contains("without an operator ruling"), "{error}");
    // Nonblank but unlisted / mis-shaped / unhashed does not admit the record.
    let error = apply(&below(Some("D-28-3-03 A"))).unwrap_err();
    assert!(error.contains("may lower a floor"), "{error}");
    let error = apply(&below(Some("because I said so"))).unwrap_err();
    assert!(
        error.contains("is not a decision id") && !error.contains("because I said so"),
        "the malformed ruling is not echoed: {error}"
    );
    let unhashed =
        below(Some("D-28-3-90 A")).replace(&format!("ruling_sha256 = \"{RULING_SHA}\"\n"), "");
    let error = apply(&unhashed).unwrap_err();
    assert!(error.contains("needs `ruling_sha256`"), "{error}");
    // A listed, hashed decision is the exception.
    assert_eq!(apply(&below(Some("D-28-3-90 A"))).unwrap().recall, 0.93);
}

/// 28-3 correction round 2 (4): a mismatched reply's received provider/model is
/// never echoed.
#[test]
fn a_mismatched_judge_attribution_is_never_echoed() {
    use maos_eval::distill_replay::judge_text_verdict;
    let secret = "sk-SECRET\nprovider";
    let error =
        judge_text_verdict("faithful", Some(secret), Some(PIN), "anthropic", PIN).unwrap_err();
    assert!(
        error.contains("attribution error") && !error.contains("SECRET"),
        "{error}"
    );
    let error = judge_text_verdict(
        "faithful",
        Some("anthropic"),
        Some(secret),
        "anthropic",
        PIN,
    )
    .unwrap_err();
    assert!(
        error.contains("attribution error") && !error.contains("SECRET"),
        "{error}"
    );
}

/// 29.5 fix round (D1): a cassette repeating a provenance key (last key wins:
/// `live-record`) is refused when the snapshot is parsed, before any driver or
/// judge call, exactly as archive verification refuses the same bytes.
#[test]
fn a_cassette_snapshot_repeating_a_key_is_refused_at_parse() {
    let path = std::path::Path::new("c.json");
    let ok = br#"{"provenance":"live-record","entries":[]}"#.to_vec();
    assert!(maos_eval::distill_replay::parse_cassette(path, ok).is_ok());
    let dup = br#"{"provenance":"seed","provenance":"live-record","entries":[]}"#.to_vec();
    assert!(maos_eval::distill_replay::parse_cassette(path, dup).is_err());
}
