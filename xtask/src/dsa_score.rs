//! DSA 2.7 — `xtask dsa-score`: the offline scorer for an invoice-evidence
//! `workflow compare` live report (format 2).
//!
//! No inference, provider, network, runtime log or new receipt: the inputs are the sealed case file,
//! a rubric, the two `workflow plan` files and the report. The report keeps only
//! content-bound `StepReceipt`s, so each completed run's extractor artifact is recovered from the
//! receipt's `output_digest` by enumerating (boolean, substring-of-the-excerpt) candidates. Every
//! recovered run is then replayed through `Plan::start`/`Run::accept`; the replay must reproduce
//! the reported receipts byte for byte, so the report's own booleans and aggregates are checked,
//! never trusted.
//!
//! Trust: SHA-256 binds bytes, not a provider, a model or a signature. The case file, rubric and
//! report are operator-supplied; the rubric and report digests are separate input anchors.
//! Output is aggregate counts only: no case id, excerpt, quote, label or span. Every refusal is
//! a fixed code.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};

use maos_topology::{AgentOutput, Case, FieldType, Plan, RunReport, StepReceipt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

const MAX_FILE: u64 = 16 * 1024 * 1024;
/// Per-excerpt enumeration ceiling: the recovery is quadratic in the excerpt length.
pub const EXCERPT_CEILING: usize = 4096;
const INVOICE_WORKFLOW: &str = "invoice-evidence";
const READY_OUTCOME: &str = "ready_for_approval";
const MAX_REPEAT: usize = 20;

type R<T> = Result<T, &'static str>;

#[derive(clap::Args, Debug)]
pub struct Args {
    /// Sealed case file (the exact bytes `workflow compare` hashed into `cases_sha256`).
    #[arg(long)]
    cases: PathBuf,
    /// Rubric `dsa-rubric/1`: per-case stratum and decisive spans, bound to the case file.
    #[arg(long)]
    rubric: PathBuf,
    /// Separately trusted SHA-256 of the rubric file.
    #[arg(long)]
    rubric_sha256: String,
    /// The format-2 `workflow compare` report line.
    #[arg(long)]
    report: PathBuf,
    /// Separately trusted SHA-256 of the report file.
    #[arg(long)]
    report_sha256: String,
    /// Plan file that produced `baseline_revision` (`workflow plan` output).
    #[arg(long)]
    baseline_plan: PathBuf,
    /// Plan file that produced `candidate_revision`.
    #[arg(long)]
    candidate_plan: PathBuf,
}

pub fn run(args: &Args) -> Result<(), String> {
    let read =
        |path: &Path| read_bounded(path).map_err(|code| format!("dsa-score: refused: {code}"));
    let (cases, rubric, report) = (read(&args.cases)?, read(&args.rubric)?, read(&args.report)?);
    let (baseline, candidate) = (read(&args.baseline_plan)?, read(&args.candidate_plan)?);
    let out = score(&Inputs {
        cases: &cases,
        rubric: &rubric,
        rubric_sha256: &args.rubric_sha256,
        report: &report,
        report_sha256: &args.report_sha256,
        baseline_plan: &baseline,
        candidate_plan: &candidate,
    })
    .map_err(|code| format!("dsa-score: refused: {code}"))?;
    println!("{out}");
    Ok(())
}

fn read_bounded(path: &Path) -> R<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_FILE + 1).read_to_end(&mut bytes))
        .map_err(|_| "file_unreadable")?;
    if bytes.len() as u64 > MAX_FILE {
        return Err("file_too_large");
    }
    Ok(bytes)
}

struct Inputs<'a> {
    cases: &'a [u8],
    rubric: &'a [u8],
    rubric_sha256: &'a str,
    report: &'a [u8],
    report_sha256: &'a str,
    baseline_plan: &'a [u8],
    candidate_plan: &'a [u8],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    event: String,
    format: u32,
    mode: String,
    workflow: String,
    baseline_revision: String,
    candidate_revision: String,
    cases_sha256: String,
    repeat: usize,
    #[allow(dead_code)]
    max_inference_calls: u64,
    plans: ReportPlans,
    cases: Vec<ReportCase>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReportPlans {
    baseline: Value,
    candidate: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReportCase {
    id: String,
    baseline: Side,
    candidate: Side,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Side {
    runs: u64,
    ran: u64,
    passed: u64,
    decision_passed: u64,
    evidence_passed: u64,
    details: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Detail {
    passed: bool,
    decision: bool,
    observed_outcome: String,
    path: Vec<StepReceipt>,
    run_id: String,
    evidence: Option<bool>,
    artifact_checks: Option<Vec<Check>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    step: String,
    visited: bool,
    mismatched_fields: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rubric {
    format: u32,
    cases_sha256: String,
    cases: Vec<RubricCase>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RubricCase {
    id: String,
    stratum: Stratum,
    decisive_spans: Vec<String>,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Stratum {
    ReadyDirect,
    ReadyDistractor,
    HoldPlain,
    HoldScope,
    HoldCutoff,
}

impl Stratum {
    fn ready(self) -> bool {
        matches!(self, Self::ReadyDirect | Self::ReadyDistractor)
    }

    fn name(self) -> &'static str {
        match self {
            Self::ReadyDirect => "ready-direct",
            Self::ReadyDistractor => "ready-distractor",
            Self::HoldPlain => "hold-plain",
            Self::HoldScope => "hold-scope",
            Self::HoldCutoff => "hold-cutoff",
        }
    }
}

/// The only plan shape this scorer understands: the entry step is the single inference step; its
/// input has one string field (the source) and its output exactly one boolean and one string (the quote).
#[derive(Clone, PartialEq, Eq)]
struct Shape {
    step: String,
    source_field: String,
    bool_key: String,
    quote_key: String,
    schema_id: String,
    keys: Vec<String>,
}

struct Label {
    stratum: Stratum,
    ready: bool,
    fields: Map<String, Value>,
    quote: String,
    spans: Vec<String>,
}

#[derive(Default, Serialize)]
struct Tally {
    scheduled: u64,
    completed: u64,
    abstained: u64,
    abstained_by_label: BTreeMap<String, u64>,
    timeouts: u64,
    decision_match: u64,
    false_ready: u64,
    false_hold: u64,
    exact: u64,
    sufficient: u64,
    decision_right_insufficient: u64,
}

impl Tally {
    fn merge(&mut self, other: &Self) {
        self.scheduled += other.scheduled;
        self.completed += other.completed;
        self.abstained += other.abstained;
        for (label, count) in &other.abstained_by_label {
            *self.abstained_by_label.entry(label.clone()).or_default() += count;
        }
        self.timeouts += other.timeouts;
        self.decision_match += other.decision_match;
        self.false_ready += other.false_ready;
        self.false_hold += other.false_hold;
        self.exact += other.exact;
        self.sufficient += other.sufficient;
        self.decision_right_insufficient += other.decision_right_insufficient;
    }
}

/// What a side's details must add up to, checked against the report's own summaries.
#[derive(Default)]
struct Sums {
    runs: u64,
    ran: u64,
    passed: u64,
    decision: u64,
    evidence: u64,
    decision_without_evidence: u64,
}

fn hex_digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn anchor(bytes: &[u8], expected: &str, code: &'static str) -> R<()> {
    let valid = expected.len() == 64
        && expected
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if !valid || hex_digest(bytes) != expected {
        return Err(code);
    }
    Ok(())
}

fn load_plan(bytes: &[u8], revision: &str, workflow: &str) -> R<Plan> {
    let plan: Plan = serde_json::from_slice(bytes).map_err(|_| "plan_malformed")?;
    if plan.digest().map_err(|_| "plan_malformed")? != revision || plan.topology.id != workflow {
        return Err("plan_revision_mismatch");
    }
    Ok(plan)
}

fn shape(plan: &Plan) -> R<Shape> {
    let mut inferring = plan.topology.steps.iter().filter(|(_, step)| {
        plan.agents
            .get(&step.agent)
            .is_some_and(|agent| agent.inference().is_some())
    });
    let (id, step) = inferring.next().ok_or("plan_unsupported_shape")?;
    if inferring.next().is_some() || *id != plan.topology.entry {
        return Err("plan_unsupported_shape");
    }
    let agent = &plan.agents[&step.agent];
    let input = plan
        .schemas
        .get(&agent.input)
        .ok_or("plan_unsupported_shape")?;
    let output = plan
        .schemas
        .get(&agent.output)
        .ok_or("plan_unsupported_shape")?;
    let source: Vec<_> = input.fields.iter().collect();
    let (source_field, source_type) = match source.as_slice() {
        [(key, ty)] => (*key, **ty),
        _ => return Err("plan_unsupported_shape"),
    };
    if source_type != FieldType::String {
        return Err("plan_unsupported_shape");
    }
    let find = |wanted: FieldType| {
        let mut keys = output.fields.iter().filter(|(_, ty)| **ty == wanted);
        match (keys.next(), keys.next()) {
            (Some((key, _)), None) => Some(key.clone()),
            _ => None,
        }
    };
    let (bool_key, quote_key) = find(FieldType::Bool)
        .zip(find(FieldType::String))
        .ok_or("plan_unsupported_shape")?;
    if output.fields.len() != 2 {
        return Err("plan_unsupported_shape");
    }
    Ok(Shape {
        step: id.clone(),
        source_field: source_field.clone(),
        bool_key,
        quote_key,
        schema_id: agent.output.clone(),
        keys: output.fields.keys().cloned().collect(),
    })
}

fn labels(cases: &[Case], rubric: &Rubric, shape: &Shape) -> R<Vec<Label>> {
    let mut out = Vec::with_capacity(cases.len());
    for (case, rubric_case) in cases.iter().zip(&rubric.cases) {
        let excerpt = case
            .input
            .get(&shape.source_field)
            .and_then(Value::as_str)
            .ok_or("case_input_shape")?;
        if excerpt.len() > EXCERPT_CEILING {
            return Err("excerpt_over_enumeration_ceiling");
        }
        let label = case
            .step_artifacts
            .iter()
            .find(|label| label.step == shape.step)
            .ok_or("case_unlabelled")?;
        let ready = label.fields.get(&shape.bool_key).and_then(Value::as_bool);
        let quote = label.fields.get(&shape.quote_key).and_then(Value::as_str);
        let (Some(ready), Some(quote), 2) = (ready, quote, label.fields.len()) else {
            return Err("case_label_shape");
        };
        if quote.trim().is_empty() || !excerpt.contains(quote) {
            return Err("case_label_shape");
        }
        let spans = &rubric_case.decisive_spans;
        if spans.is_empty()
            || spans.len() > 16
            || spans
                .iter()
                .any(|span| span.trim().is_empty() || !excerpt.contains(span.as_str()))
        {
            return Err("rubric_spans_invalid");
        }
        if rubric_case.stratum.ready() != ready || ready != (case.expect.outcome == READY_OUTCOME) {
            return Err("rubric_stratum_conflicts_with_label");
        }
        out.push(Label {
            stratum: rubric_case.stratum,
            ready,
            fields: label.fields.clone(),
            quote: quote.to_owned(),
            spans: spans.clone(),
        });
    }
    Ok(out)
}

/// One escaped buffer per excerpt; offset pairs recover the original UTF-8 boundaries.
fn escaped_excerpt(excerpt: &str) -> R<(Vec<u8>, Vec<(usize, usize)>)> {
    let mut bytes = Vec::with_capacity(excerpt.len());
    let mut boundaries = Vec::new();
    for (index, character) in excerpt.char_indices() {
        boundaries.push((index, bytes.len()));
        let mut utf8 = [0; 4];
        let mut scratch = [0; 8];
        let mut writer = std::io::Cursor::new(scratch.as_mut_slice());
        serde_json::to_writer(&mut writer, character.encode_utf8(&mut utf8))
            .map_err(|_| "internal_escape")?;
        let end = writer.position() as usize - 1;
        bytes.extend_from_slice(&scratch[1..end]);
    }
    boundaries.push((excerpt.len(), bytes.len()));
    Ok((bytes, boundaries))
}

/// Serialized bytes before and after the quote's characters, exactly as `artifact_digest` writes
/// `(schema_id, fields in schema key order)` for the given boolean.
fn affixes(shape: &Shape, flag: bool) -> R<(String, String)> {
    let encode = |text: &str| serde_json::to_string(text).map_err(|_| "internal_escape");
    let mut pre = format!("[{},{{", encode(&shape.schema_id)?);
    let mut post = String::new();
    let mut quoted = false;
    for (i, key) in shape.keys.iter().enumerate() {
        let target = if quoted { &mut post } else { &mut pre };
        if i > 0 {
            target.push(',');
        }
        target.push_str(&encode(key)?);
        target.push(':');
        if *key == shape.quote_key {
            target.push('"');
            quoted = true;
            post.push('"');
        } else {
            target.push_str(if flag { "true" } else { "false" });
        }
    }
    post.push_str("}]");
    Ok((pre, post))
}

/// Recover the extractor artifact that hashes to `digest`: an incremental SHA-256 over every
/// nonblank substring of the excerpt, for both boolean values. Refuses above the ceiling.
fn recover(excerpt: &str, shape: &Shape, digest: &str) -> R<Value> {
    if excerpt.len() > EXCERPT_CEILING {
        return Err("excerpt_over_enumeration_ceiling");
    }
    let target = hex::decode(digest).map_err(|_| "receipt_digest_malformed")?;
    if target.len() != 32 {
        return Err("receipt_digest_malformed");
    }
    let (escaped, boundaries) = escaped_excerpt(excerpt)?;
    for flag in [false, true] {
        let (pre, post) = affixes(shape, flag)?;
        let mut base = Sha256::new();
        base.update(pre.as_bytes());
        for from in 0..boundaries.len() - 1 {
            let mut running = base.clone();
            for pair in boundaries[from..].windows(2) {
                running.update(&escaped[pair[0].1..pair[1].1]);
                let mut done = running.clone();
                done.update(post.as_bytes());
                if done.finalize().as_slice() != target {
                    continue;
                }
                let quote = &excerpt[boundaries[from].0..pair[1].0];
                if quote.trim().is_empty() {
                    continue;
                }
                let mut artifact = Map::new();
                artifact.insert(shape.bool_key.clone(), Value::Bool(flag));
                artifact.insert(shape.quote_key.clone(), Value::String(quote.to_owned()));
                return Ok(Value::Object(artifact));
            }
        }
    }
    Err("receipt_not_bound_to_excerpt")
}

/// Replay the reported path through the real plan engine with the recovered artifact.
fn replay(
    plan: &Plan,
    shape: &Shape,
    case: &Case,
    detail: &Detail,
    cache: &mut HashMap<String, Value>,
) -> R<(Value, RunReport)> {
    let excerpt = case
        .input
        .get(&shape.source_field)
        .and_then(Value::as_str)
        .ok_or("case_input_shape")?;
    let mut run = plan
        .start(case.input.clone(), detail.run_id.clone())
        .map_err(|_| "replay_start_refused")?;
    let mut recovered = None;
    let mut finished = None;
    for receipt in &detail.path {
        if finished.is_some() {
            return Err("path_longer_than_run");
        }
        if receipt.step != run.step() {
            return Err("path_step_mismatch");
        }
        let artifact = if receipt.step == shape.step {
            let artifact = match cache.get(&receipt.output_digest) {
                Some(hit) => hit.clone(),
                None => {
                    let found = recover(excerpt, shape, &receipt.output_digest)?;
                    cache.insert(receipt.output_digest.clone(), found.clone());
                    found
                }
            };
            recovered = Some(artifact.clone());
            artifact
        } else {
            run.input().clone()
        };
        finished = run
            .accept(
                AgentOutput {
                    outcome: receipt.outcome.clone(),
                    artifact,
                },
                receipt.elapsed_ns,
            )
            .map_err(|_| "receipt_not_reproducible")?;
    }
    let report = finished.ok_or("path_incomplete")?;
    if report.path != detail.path || report.outcome != detail.observed_outcome {
        return Err("receipt_not_reproducible");
    }
    Ok((recovered.ok_or("path_incomplete")?, report))
}

fn error_label(error: &Value) -> R<(String, bool)> {
    let text = error.as_str().ok_or("abstention_label_unknown")?;
    const FIXED: [&str; 8] = [
        "provider transport error",
        "inference timeout",
        "provider response malformed",
        "rate limited",
        "incomplete response",
        "malformed evidence JSON",
        "unknown outcome",
        "hook did not complete",
    ];
    let rejected = text
        .strip_prefix("provider rejected (status ")
        .and_then(|rest| rest.strip_suffix(')'))
        .is_some_and(|status| {
            (1..=3).contains(&status.len()) && status.bytes().all(|b| b.is_ascii_digit())
        });
    if rejected {
        return Ok(("provider rejected".to_owned(), false));
    }
    if !FIXED.contains(&text) {
        return Err("abstention_label_unknown");
    }
    Ok((
        text.to_owned(),
        matches!(text, "inference timeout" | "hook did not complete"),
    ))
}

#[allow(clippy::too_many_arguments)]
fn score_side(
    plan: &Plan,
    shape: &Shape,
    cases: &[Case],
    labels: &[Label],
    report: &Report,
    side: fn(&ReportCase) -> &Side,
    summary: &Value,
    run_ids: &mut BTreeSet<String>,
) -> R<BTreeMap<&'static str, Tally>> {
    let mut strata: BTreeMap<&'static str, Tally> = BTreeMap::new();
    let mut cache = HashMap::new();
    let mut sums = Sums::default();
    for ((case, label), reported) in cases.iter().zip(labels).zip(&report.cases) {
        cache.clear();
        let side = side(reported);
        if side.details.len() != report.repeat || side.runs != report.repeat as u64 {
            return Err("run_count_mismatch");
        }
        let tally = strata.entry(label.stratum.name()).or_default();
        let (mut ran, mut passed, mut decided, mut evidenced) = (0, 0, 0, 0);
        for raw in &side.details {
            tally.scheduled += 1;
            let object = raw.as_object().ok_or("detail_malformed")?;
            if let Some(error) = object.get("error") {
                if object.len() != 2 || object.get("passed") != Some(&Value::Bool(false)) {
                    return Err("detail_malformed");
                }
                let (name, timeout) = error_label(error)?;
                tally.abstained += 1;
                tally.timeouts += u64::from(timeout);
                *tally.abstained_by_label.entry(name).or_default() += 1;
                continue;
            }
            let detail = Detail::deserialize(raw).map_err(|_| "detail_malformed")?;
            if !run_ids.insert(detail.run_id.clone()) {
                return Err("duplicate_run_id");
            }
            let (artifact, run) = replay(plan, shape, case, &detail, &mut cache)?;
            let decision = case.expect.matches(&run);
            let mut mismatched: Vec<&str> = label
                .fields
                .iter()
                .filter(|(field, value)| artifact.get(field.as_str()) != Some(*value))
                .map(|(field, _)| field.as_str())
                .collect();
            mismatched.sort_unstable();
            let evidence = mismatched.is_empty();
            let checks = detail
                .artifact_checks
                .as_deref()
                .ok_or("evidence_checks_missing")?;
            let [check] = checks else {
                return Err("evidence_inconsistent");
            };
            let mut reported_fields = check
                .mismatched_fields
                .clone()
                .ok_or("evidence_inconsistent")?;
            reported_fields.sort_unstable();
            if check.step != shape.step
                || !check.visited
                || reported_fields != mismatched
                || detail.decision != decision
                || detail.evidence != Some(evidence)
                || detail.passed != (decision && evidence)
            {
                return Err("evidence_inconsistent");
            }
            let flag = artifact.get(&shape.bool_key).and_then(Value::as_bool) == Some(label.ready);
            let quote = artifact
                .get(&shape.quote_key)
                .and_then(Value::as_str)
                .unwrap_or_default();
            let sufficient = flag && label.spans.iter().any(|span| quote.contains(span.as_str()));
            let ready_outcome = detail.observed_outcome == READY_OUTCOME;
            tally.completed += 1;
            tally.decision_match += u64::from(decision);
            tally.false_ready += u64::from(!label.ready && ready_outcome);
            tally.false_hold += u64::from(label.ready && !ready_outcome);
            tally.exact += u64::from(evidence && quote == label.quote);
            tally.sufficient += u64::from(sufficient);
            sums.decision_without_evidence += u64::from(decision && !evidence);
            tally.decision_right_insufficient += u64::from(decision && !sufficient);
            ran += 1;
            passed += u64::from(detail.passed);
            decided += u64::from(decision);
            evidenced += u64::from(evidence);
        }
        if (
            side.ran,
            side.passed,
            side.decision_passed,
            side.evidence_passed,
        ) != (ran, passed, decided, evidenced)
        {
            return Err("report_summary_inconsistent");
        }
        sums.runs += side.runs;
        sums.ran += ran;
        sums.passed += passed;
        sums.decision += decided;
        sums.evidence += evidenced;
    }
    let field = |name: &str| {
        summary
            .get(name)
            .and_then(Value::as_u64)
            .ok_or("report_summary_inconsistent")
    };
    if (
        field("runs")?,
        field("ran")?,
        field("passed")?,
        field("decision_passed")?,
        field("evidence_passed")?,
    ) != (
        sums.runs,
        sums.ran,
        sums.passed,
        sums.decision,
        sums.evidence,
    ) || field("evidence_runs")? != sums.runs
        || field("abstained")? != sums.runs - sums.ran
        || field("failed")? != sums.ran - sums.passed
        || field("decision_without_evidence")? != sums.decision_without_evidence
    {
        return Err("report_summary_inconsistent");
    }
    Ok(strata)
}

fn usage(summary: &Value) -> R<Value> {
    let mut out = Map::new();
    for name in [
        "calls",
        "input_tokens",
        "output_tokens",
        "latency_ms_total",
        "latency_ms_max",
    ] {
        let value = summary
            .get(name)
            .and_then(Value::as_u64)
            .ok_or("report_summary_inconsistent")?;
        out.insert(name.to_owned(), json!(value));
    }
    Ok(Value::Object(out))
}

fn plan_json(strata: &BTreeMap<&'static str, Tally>) -> Value {
    let mut total = Tally::default();
    for tally in strata.values() {
        total.merge(tally);
    }
    json!({ "total": total, "strata": strata })
}

fn score(input: &Inputs) -> R<Value> {
    anchor(input.rubric, input.rubric_sha256, "rubric_digest_anchor")?;
    anchor(input.report, input.report_sha256, "report_digest_anchor")?;
    let report: Report = serde_json::from_slice(input.report).map_err(|_| "report_malformed")?;
    if report.event != "workflow_comparison" || report.format != 2 || report.mode != "live" {
        return Err("report_not_live_format_2");
    }
    if report.workflow != INVOICE_WORKFLOW {
        return Err("report_not_invoice_workflow");
    }
    let cases_digest = hex_digest(input.cases);
    if report.cases_sha256 != cases_digest {
        return Err("cases_digest_mismatch");
    }
    let cases = std::str::from_utf8(input.cases).map_err(|_| "cases_invalid")?;
    let cases = Case::parse(cases).map_err(|_| "cases_invalid")?;
    let rubric: Rubric = serde_json::from_slice(input.rubric).map_err(|_| "rubric_malformed")?;
    if rubric.format != 1 || rubric.cases_sha256 != cases_digest {
        return Err("rubric_not_bound_to_cases");
    }
    if cases.len() != rubric.cases.len()
        || cases.len() != report.cases.len()
        || cases
            .iter()
            .zip(&rubric.cases)
            .any(|(case, rubric)| case.id != rubric.id)
        || cases
            .iter()
            .zip(&report.cases)
            .any(|(case, reported)| case.id != reported.id)
    {
        return Err("case_ids_mismatch");
    }
    if !(1..=MAX_REPEAT).contains(&report.repeat) {
        return Err("repeat_out_of_range");
    }
    let baseline = load_plan(
        input.baseline_plan,
        &report.baseline_revision,
        &report.workflow,
    )?;
    let candidate = load_plan(
        input.candidate_plan,
        &report.candidate_revision,
        &report.workflow,
    )?;
    if candidate.previous.as_deref() != Some(&report.baseline_revision) {
        return Err("candidate_previous_mismatch");
    }
    let shape = shape(&baseline)?;
    if self::shape(&candidate)? != shape {
        return Err("plan_unsupported_shape");
    }
    let labels = labels(&cases, &rubric, &shape)?;
    let mut run_ids = BTreeSet::new();
    let before = score_side(
        &baseline,
        &shape,
        &cases,
        &labels,
        &report,
        |case| &case.baseline,
        &report.plans.baseline,
        &mut run_ids,
    )?;
    let after = score_side(
        &candidate,
        &shape,
        &cases,
        &labels,
        &report,
        |case| &case.candidate,
        &report.plans.candidate,
        &mut run_ids,
    )?;
    Ok(json!({
        "event": "dsa_offline_score",
        "format": 1,
        "workflow": report.workflow,
        "cases": cases.len(),
        "repeat": report.repeat,
        "cases_sha256": cases_digest,
        "rubric_sha256": input.rubric_sha256,
        "report_sha256": input.report_sha256,
        "baseline_revision": report.baseline_revision,
        "candidate_revision": report.candidate_revision,
        "plans": { "baseline": plan_json(&before), "candidate": plan_json(&after) },
        "reported_usage_unverified": {
            "baseline": usage(&report.plans.baseline)?,
            "candidate": usage(&report.plans.candidate)?,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use maos_topology::{Catalog, Topology};

    struct Scenario {
        id: &'static str,
        excerpt: &'static str,
        stratum: &'static str,
        label_ready: bool,
        label_quote: &'static str,
        spans: &'static [&'static str],
        /// `None` is an abstention.
        model: Option<(bool, &'static str)>,
    }

    const SCENARIOS: [Scenario; 5] = [
        Scenario {
            id: "short-but-sufficient",
            excerpt: "Vendor: Example Gears. The buyer issued purchase order PO-731 for this invoice.",
            stratum: "ready-direct",
            label_ready: true,
            label_quote: "The buyer issued purchase order PO-731 for this invoice.",
            spans: &["issued purchase order PO-731"],
            model: Some((true, "issued purchase order PO-731")),
        },
        Scenario {
            id: "missing-qualifier",
            excerpt: "Ledger note: PO-756 was voided and has no replacement for this invoice.",
            stratum: "hold-plain",
            label_ready: false,
            label_quote: "PO-756 was voided and has no replacement for this invoice.",
            spans: &["no replacement"],
            model: Some((false, "PO-756 was voided")),
        },
        Scenario {
            id: "wrong-boolean",
            excerpt: "Buyer PO: 6F-83 (issued for this invoice).",
            stratum: "ready-distractor",
            label_ready: true,
            label_quote: "Buyer PO: 6F-83 (issued for this invoice).",
            spans: &["issued for this invoice"],
            model: Some((false, "Buyer PO: 6F-83")),
        },
        Scenario {
            id: "case-po-604-timeout",
            excerpt: "PO-604 covers the February invoice only; no purchase order is attached to this March invoice.",
            stratum: "hold-scope",
            label_ready: false,
            label_quote: "no purchase order is attached to this March invoice",
            spans: &["no purchase order is attached"],
            model: None,
        },
        Scenario {
            id: "exact-match",
            excerpt: "Draft purchase order PO-908 is awaiting authorization and has not been issued.",
            stratum: "hold-cutoff",
            label_ready: false,
            label_quote: "Draft purchase order PO-908 is awaiting authorization and has not been issued.",
            spans: &["has not been issued"],
            model: Some((false, "Draft purchase order PO-908 is awaiting authorization and has not been issued.")),
        },
    ];

    fn plans() -> (Plan, Plan) {
        let catalog =
            Catalog::parse(include_str!("../../examples/workflows/catalog.toml")).unwrap();
        let topology = |text: &str| Topology::parse(text).unwrap();
        let baseline = Plan::resolve(
            topology(include_str!(
                "../../examples/workflows/invoice-evidence.toml"
            )),
            &catalog,
            None,
        )
        .unwrap();
        let candidate = Plan::resolve(
            topology(include_str!(
                "../../examples/workflows/invoice-evidence-reroute.toml"
            )),
            &catalog,
            Some(baseline.digest().unwrap()),
        )
        .unwrap();
        (baseline, candidate)
    }

    fn execute(plan: &Plan, excerpt: &str, flag: bool, quote: &str, run_id: &str) -> RunReport {
        let mut run = plan
            .start(json!({ "excerpt": excerpt }), run_id.to_owned())
            .unwrap();
        let handoff = AgentOutput {
            outcome: "finding_ready".into(),
            artifact: json!({ "purchase_order_present": flag, "quote": quote }),
        };
        assert!(run.accept(handoff, 1_000).unwrap().is_none());
        let artifact = run.input().clone();
        let outcome = if flag { "documented" } else { "missing_order" };
        let review = AgentOutput {
            outcome: outcome.into(),
            artifact,
        };
        run.accept(review, 2_000).unwrap().unwrap()
    }

    fn expected_outcome(s: &Scenario) -> &'static str {
        if s.label_ready {
            "ready_for_approval"
        } else {
            "hold_for_procurement"
        }
    }

    fn detail(plan: &Plan, s: &Scenario, serial: &mut u32) -> Value {
        *serial += 1;
        let Some((flag, quote)) = s.model else {
            return json!({ "passed": false, "error": "inference timeout" });
        };
        let run = execute(plan, s.excerpt, flag, quote, &format!("RUN{:023}", *serial));
        let mut mismatched = Vec::new();
        if flag != s.label_ready {
            mismatched.push("purchase_order_present");
        }
        if quote != s.label_quote {
            mismatched.push("quote");
        }
        let decision = run.outcome == expected_outcome(s);
        json!({
            "passed": decision && mismatched.is_empty(), "decision": decision,
            "observed_outcome": run.outcome, "path": run.path, "run_id": run.run_id,
            "evidence": mismatched.is_empty(),
            "artifact_checks": [{ "step": "extract", "visited": true, "mismatched_fields": mismatched }],
        })
    }

    fn summary(details: &[Value]) -> Value {
        let count = |key: &str| details.iter().filter(|d| d[key] == true).count();
        let ran = details.iter().filter(|d| d.get("error").is_none()).count();
        let passed = count("passed");
        let split = details
            .iter()
            .filter(|d| d["decision"] == true && d["evidence"] == false)
            .count();
        json!({
            "runs": details.len(), "ran": ran, "passed": passed,
            "abstained": details.len() - ran, "failed": ran - passed,
            "decision_without_evidence": split,
            "decision_passed": count("decision"), "evidence_runs": details.len(),
            "evidence_passed": count("evidence"), "calls": 7, "input_tokens": 70,
            "output_tokens": 20, "latency_ms_total": 900, "latency_ms_max": 300,
        })
    }

    struct Fixture {
        cases: Vec<u8>,
        rubric: Vec<u8>,
        report: Value,
        baseline: Vec<u8>,
        candidate: Vec<u8>,
    }

    fn fixture() -> Fixture {
        let (baseline, candidate) = plans();
        let cases: Vec<Value> = SCENARIOS
            .iter()
            .map(|s| {
                let second = if s.label_ready {
                    "documented"
                } else {
                    "missing_order"
                };
                json!({
                    "id": s.id, "input": { "excerpt": s.excerpt },
                    "expect": { "outcome": expected_outcome(s), "path": ["extract", "review"],
                                "step_outcomes": ["finding_ready", second] },
                    "step_artifacts": [{ "step": "extract", "fields": {
                        "purchase_order_present": s.label_ready, "quote": s.label_quote } }],
                })
            })
            .collect();
        let cases = serde_json::to_vec(&cases).unwrap();
        let cases_sha = hex_digest(&cases);
        let rubric = serde_json::to_vec(&json!({
            "format": 1, "cases_sha256": cases_sha,
            "cases": SCENARIOS.iter().map(|s| json!({
                "id": s.id, "stratum": s.stratum, "decisive_spans": s.spans })).collect::<Vec<_>>(),
        }))
        .unwrap();
        let mut serial = 0;
        let mut before = Vec::new();
        let mut after = Vec::new();
        let mut per_case = Vec::new();
        for s in &SCENARIOS {
            let (b, c) = (
                vec![detail(&baseline, s, &mut serial)],
                vec![detail(&candidate, s, &mut serial)],
            );
            let side = |d: &[Value]| {
                let sum = summary(d);
                json!({ "runs": 1, "ran": sum["ran"], "passed": sum["passed"],
                        "decision_passed": sum["decision_passed"],
                        "evidence_passed": sum["evidence_passed"], "details": d })
            };
            per_case.push(json!({ "id": s.id, "baseline": side(&b), "candidate": side(&c) }));
            before.extend(b);
            after.extend(c);
        }
        let report = json!({
            "event": "workflow_comparison", "format": 2, "mode": "live", "workflow": "invoice-evidence",
            "baseline_revision": baseline.digest().unwrap(),
            "candidate_revision": candidate.digest().unwrap(),
            "cases_sha256": cases_sha, "repeat": 1, "max_inference_calls": 20,
            "plans": { "baseline": summary(&before), "candidate": summary(&after) },
            "cases": per_case,
        });
        Fixture {
            cases,
            rubric,
            report,
            baseline: serde_json::to_vec_pretty(&baseline).unwrap(),
            candidate: serde_json::to_vec_pretty(&candidate).unwrap(),
        }
    }

    fn go(f: &Fixture, report: &Value) -> R<Value> {
        let report = serde_json::to_vec(report).unwrap();
        score(&Inputs {
            cases: &f.cases,
            rubric: &f.rubric,
            rubric_sha256: &hex_digest(&f.rubric),
            report: &report,
            report_sha256: &hex_digest(&report),
            baseline_plan: &f.baseline,
            candidate_plan: &f.candidate,
        })
    }

    #[test]
    fn counts_decision_exact_and_sufficient_evidence_independently() {
        let f = fixture();
        let out = go(&f, &f.report).unwrap();
        let candidate = &out["plans"]["candidate"]["total"];
        assert_eq!(candidate["scheduled"], 5);
        assert_eq!(candidate["completed"], 4);
        assert_eq!(candidate["abstained"], 1);
        assert_eq!(candidate["abstained_by_label"]["inference timeout"], 1);
        assert_eq!(candidate["timeouts"], 1);
        assert_eq!(candidate["decision_match"], 3);
        assert_eq!(candidate["false_ready"], 0);
        assert_eq!(candidate["false_hold"], 1);
        assert_eq!(candidate["exact"], 1);
        assert_eq!(candidate["sufficient"], 2);
        assert_eq!(candidate["decision_right_insufficient"], 1);
        let baseline = &out["plans"]["baseline"]["total"];
        assert_eq!(baseline["decision_match"], 1);
        assert_eq!(baseline["false_hold"], 1);
        assert_eq!(baseline["sufficient"], 2);
        // The shorter sufficient quote is sufficient but not exact; the exact control is both.
        let strata = &out["plans"]["candidate"]["strata"];
        assert_eq!(
            (
                &strata["ready-direct"]["sufficient"],
                &strata["ready-direct"]["exact"]
            ),
            (&json!(1), &json!(0))
        );
        assert_eq!(
            (
                &strata["hold-cutoff"]["sufficient"],
                &strata["hold-cutoff"]["exact"]
            ),
            (&json!(1), &json!(1))
        );
        assert_eq!(strata["hold-plain"]["sufficient"], 0);
        assert_eq!(strata["ready-distractor"]["sufficient"], 0);
        assert_eq!(strata["hold-scope"]["abstained"], 1);
        assert_eq!(out["reported_usage_unverified"]["candidate"]["calls"], 7);
    }

    #[test]
    fn default_output_has_no_ids_or_raw_evidence() {
        let f = fixture();
        let text = go(&f, &f.report).unwrap().to_string();
        for secret in [
            "PO-731",
            "PO-908",
            "issued purchase order",
            "no replacement",
            "RUN0000",
        ] {
            assert!(!text.contains(secret), "{secret}");
        }
        for s in &SCENARIOS {
            assert!(!text.contains(s.id), "{}", s.id);
        }
    }

    #[test]
    fn recovery_round_trips_escaped_and_multibyte_quotes() {
        let (plan, _) = plans();
        let shape = shape(&plan).unwrap();
        let excerpt = "고객 \"Acme\" 주문\nPO-1\\x \u{2028} é";
        for (flag, quote) in [
            (true, "\"Acme\" 주문\nPO-1\\x"),
            (false, "é"),
            (true, excerpt),
        ] {
            let run = execute(&plan, excerpt, flag, quote, "RUNROUNDTRIP");
            let found = recover(excerpt, &shape, &run.path[0].output_digest).unwrap();
            assert_eq!(
                found,
                json!({ "purchase_order_present": flag, "quote": quote })
            );
        }
        let run = execute(&plan, excerpt, true, "é", "RUNROUNDTRIP");
        assert_eq!(
            recover("different excerpt", &shape, &run.path[0].output_digest),
            Err("receipt_not_bound_to_excerpt")
        );
    }

    #[test]
    fn refuses_excerpts_above_the_enumeration_ceiling_before_any_work() {
        let (plan, _) = plans();
        let shape = shape(&plan).unwrap();
        let long = "a".repeat(EXCERPT_CEILING + 1);
        assert_eq!(
            recover(&long, &shape, &"0".repeat(64)),
            Err("excerpt_over_enumeration_ceiling")
        );
        let mut f = fixture();
        let mut cases: Vec<Value> = serde_json::from_slice(&f.cases).unwrap();
        cases[0]["input"]["excerpt"] = json!(long);
        f.cases = serde_json::to_vec(&cases).unwrap();
        let mut report = f.report.clone();
        report["cases_sha256"] = json!(hex_digest(&f.cases));
        let mut rubric: Value = serde_json::from_slice(&f.rubric).unwrap();
        rubric["cases_sha256"] = json!(hex_digest(&f.cases));
        f.rubric = serde_json::to_vec(&rubric).unwrap();
        assert_eq!(go(&f, &report), Err("excerpt_over_enumeration_ceiling"));
    }

    #[test]
    fn refuses_receipts_that_do_not_match_the_sealed_excerpt() {
        let f = fixture();
        let mut report = f.report.clone();
        let digest = report["cases"][0]["candidate"]["details"][0]["path"][0]["output_digest"]
            .as_str()
            .unwrap()
            .to_owned();
        let flipped = format!(
            "{}{}",
            if digest.starts_with('0') { "1" } else { "0" },
            &digest[1..]
        );
        report["cases"][0]["candidate"]["details"][0]["path"][0]["output_digest"] = json!(flipped);
        assert_eq!(go(&f, &report), Err("receipt_not_bound_to_excerpt"));

        let mut report = f.report.clone();
        report["cases"][0]["candidate"]["details"][0]["observed_outcome"] = json!("elsewhere");
        assert_eq!(go(&f, &report), Err("receipt_not_reproducible"));

        let mut report = f.report.clone();
        report["cases"][0]["candidate"]["details"][0]["path"][0]["input_digest"] =
            report["cases"][0]["candidate"]["details"][0]["path"][0]["output_digest"].clone();
        assert_eq!(go(&f, &report), Err("receipt_not_reproducible"));
    }

    #[test]
    fn refuses_a_report_whose_own_labels_or_aggregates_disagree() {
        let f = fixture();
        let mut report = f.report.clone();
        report["cases"][0]["candidate"]["details"][0]["artifact_checks"][0]["mismatched_fields"] =
            json!([]);
        assert_eq!(go(&f, &report), Err("evidence_inconsistent"));

        let mut report = f.report.clone();
        report["cases"][2]["candidate"]["details"][0]["decision"] = json!(true);
        assert_eq!(go(&f, &report), Err("evidence_inconsistent"));

        let mut report = f.report.clone();
        report["plans"]["candidate"]["passed"] = json!(5);
        assert_eq!(go(&f, &report), Err("report_summary_inconsistent"));

        let mut report = f.report.clone();
        report["cases"][0]["candidate"]["ran"] = json!(0);
        assert_eq!(go(&f, &report), Err("report_summary_inconsistent"));

        let mut report = f.report.clone();
        report["cases"][3]["candidate"]["details"][0]["error"] = json!("model said hello");
        assert_eq!(go(&f, &report), Err("abstention_label_unknown"));

        for field in ["abstained", "failed", "decision_without_evidence"] {
            let mut report = f.report.clone();
            report["plans"]["candidate"][field] = json!(42);
            assert_eq!(go(&f, &report), Err("report_summary_inconsistent"));
        }
    }

    #[test]
    fn refuses_wrong_bindings_anchors_and_report_kinds() {
        let f = fixture();
        let mut report = f.report.clone();
        report["cases_sha256"] = json!("0".repeat(64));
        assert_eq!(go(&f, &report), Err("cases_digest_mismatch"));

        let mut report = f.report.clone();
        report["format"] = json!(1);
        assert_eq!(go(&f, &report), Err("report_not_live_format_2"));

        let mut report = f.report.clone();
        report["workflow"] = json!("unrelated-workflow");
        assert_eq!(go(&f, &report), Err("report_not_invoice_workflow"));

        let mut report = f.report.clone();
        report["surprise"] = json!(true);
        assert_eq!(go(&f, &report), Err("report_malformed"));

        let mut report = f.report.clone();
        report["cases"][1]["id"] = json!("renamed");
        assert_eq!(go(&f, &report), Err("case_ids_mismatch"));

        let mut report = f.report.clone();
        let duplicate = report["cases"][0]["candidate"]["details"][0]["run_id"].clone();
        report["cases"][1]["candidate"]["details"][0]["run_id"] = duplicate;
        assert_eq!(go(&f, &report), Err("duplicate_run_id"));

        let swapped = Fixture {
            baseline: f.candidate.clone(),
            ..fixture()
        };
        assert_eq!(go(&swapped, &f.report), Err("plan_revision_mismatch"));

        let mut detached: Plan = serde_json::from_slice(&f.candidate).unwrap();
        detached.previous = None;
        let mut report = f.report.clone();
        report["candidate_revision"] = json!(detached.digest().unwrap());
        let wrong_pair = Fixture {
            candidate: serde_json::to_vec(&detached).unwrap(),
            ..fixture()
        };
        assert_eq!(go(&wrong_pair, &report), Err("candidate_previous_mismatch"));

        let bytes = serde_json::to_vec(&f.report).unwrap();
        let anchored = |rubric: &str, report: &str| {
            score(&Inputs {
                cases: &f.cases,
                rubric: &f.rubric,
                rubric_sha256: rubric,
                report: &bytes,
                report_sha256: report,
                baseline_plan: &f.baseline,
                candidate_plan: &f.candidate,
            })
        };
        let (rubric, report) = (hex_digest(&f.rubric), hex_digest(&bytes));
        assert_eq!(
            anchored(&"1".repeat(64), &report),
            Err("rubric_digest_anchor")
        );
        assert_eq!(
            anchored(&rubric, &"1".repeat(64)),
            Err("report_digest_anchor")
        );
        assert_eq!(
            anchored(&rubric.to_uppercase(), &report),
            Err("rubric_digest_anchor")
        );
        assert!(anchored(&rubric, &report).is_ok());
    }

    #[test]
    fn refuses_rubrics_that_conflict_with_the_sealed_cases() {
        let f = fixture();
        let rebuilt = |edit: &dyn Fn(&mut Value)| {
            let mut rubric: Value = serde_json::from_slice(&f.rubric).unwrap();
            edit(&mut rubric);
            Fixture {
                rubric: serde_json::to_vec(&rubric).unwrap(),
                cases: f.cases.clone(),
                report: f.report.clone(),
                baseline: f.baseline.clone(),
                candidate: f.candidate.clone(),
            }
        };
        let unbound = rebuilt(&|r| r["cases_sha256"] = json!("0".repeat(64)));
        assert_eq!(go(&unbound, &f.report), Err("rubric_not_bound_to_cases"));
        let conflict = rebuilt(&|r| r["cases"][0]["stratum"] = json!("hold-plain"));
        assert_eq!(
            go(&conflict, &f.report),
            Err("rubric_stratum_conflicts_with_label")
        );
        let stray = rebuilt(&|r| r["cases"][0]["decisive_spans"] = json!(["not in the excerpt"]));
        assert_eq!(go(&stray, &f.report), Err("rubric_spans_invalid"));
        let empty = rebuilt(&|r| r["cases"][0]["decisive_spans"] = json!([]));
        assert_eq!(go(&empty, &f.report), Err("rubric_spans_invalid"));
        let unknown = rebuilt(&|r| r["cases"][0]["stratum"] = json!("hold-other"));
        assert_eq!(go(&unknown, &f.report), Err("rubric_malformed"));
    }

    #[test]
    fn cli_reads_files_and_prints_one_aggregate_line() {
        let f = fixture();
        let dir = tempfile::tempdir().unwrap();
        let report = serde_json::to_vec(&f.report).unwrap();
        let write = |name: &str, bytes: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let mut args = Args {
            cases: write("cases.json", &f.cases),
            rubric: write("rubric.json", &f.rubric),
            rubric_sha256: hex_digest(&f.rubric),
            report: write("report.json", &report),
            report_sha256: hex_digest(&report),
            baseline_plan: write("baseline.json", &f.baseline),
            candidate_plan: write("candidate.json", &f.candidate),
        };
        // Real file-based handler: successful aggregate stdout, then an opaque refusal.
        run(&args).unwrap();
        args.report_sha256 = "2".repeat(64);
        assert_eq!(
            run(&args).unwrap_err(),
            "dsa-score: refused: report_digest_anchor"
        );
    }
}
