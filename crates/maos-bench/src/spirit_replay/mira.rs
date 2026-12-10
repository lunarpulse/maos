//! Story 28.4 — Mira signal-extraction replay.
//!
//! Replays an exact live-record archive (see [`super::archive`]) through the
//! production extraction entry point, `mira::extract_signal`, behind a pinned
//! offline port that binds the manifest's provider/model exactly the way the
//! production host does. Each of the 14 frozen rows is extracted once; the
//! extraction is scored against the labelled oracle on the exact six signal
//! fields, per family, with the two abstentions scored separately by typed
//! reason and field. No reply is repaired, re-typed or rescued here: a reply
//! that is not a well-formed extraction or a well-formed abstention is a
//! structural miss, and a well-formed but wrong reply is simply wrong.
//! The fixture's tuning rows are controls and are outside every metric.

use std::path::Path;

use ::mira::{AbstentionReason, Extraction, SignalField};
use maos_domain::ports::inference::{
    InferenceError, InferencePort, InferenceRequest, InferenceResponse,
};
use maos_eval::onboarding_gate_corpus::sha256_hex;
use serde::{Deserialize, Serialize};

use super::archive::{self, Cell, Expected};
use super::collector;
use super::ControlReport;

pub(super) const CLASS: &str = "mira";

/// The frozen Mira holdout packet (exact staged bytes).
const FIXTURE: &str = include_str!("../../../../tests/fixtures/spirit-eval-28-4/mira.json");
const FIXTURE_SHA256: &str = "67520620ec30783e00d0274cd9d555bf98700d9c272047b83aefbdced30ee1ab";
/// The Mira manifest whose declared pin the matrix must equal.
const MANIFEST: &str = include_str!("../../../../spirits/mira/manifest.toml");

const CORPUS_VERSION: &str = "spirit-eval-28-4-mira-holdout-v1";
const LABEL_VERSION: &str = "oracle-witness-v1";
/// SHA-256 of the actual `mira::SIGNAL_PROMPT` bytes (`prompts/signal-v1.txt`).
const TEMPLATE_SHA256: &str = "19187eaf7eb586005a07a1be72463ab6b92e0b2c4ade811184dcb91a5e91b866";

/// The exact manifest pin.
const PIN: (&str, &str) = ("anthropic", "claude-haiku-5-5");

/// The frozen holdout row ids, in fixture order.
const ROW_IDS: [&str; 14] = [
    "thistle-quay/wax",
    "thistle-quay/reed",
    "thistle-quay/cairn",
    "thistle-quay/ink",
    "thistle-quay/bell",
    "thistle-quay/loft",
    "thistle-quay/loom",
    "thistle-quay/tile",
    "thistle-quay/dock",
    "thistle-quay/card",
    "thistle-quay/oven",
    "thistle-quay/bead",
    "thistle-quay/sieve",
    "thistle-quay/ferry",
];
/// Answerable families, in first-appearance order.
const FAMILIES: [&str; 3] = ["rise", "fall", "flat"];
const ABSTAIN_FAMILY: &str = "abstain";
const ROWS_PER_FAMILY: usize = 4;
const ANSWERABLE_ROWS: usize = FAMILIES.len() * ROWS_PER_FAMILY;
const FIELDS_PER_ROW: usize = 6;
const TUNING_ROWS: usize = 4;
/// MC01-MC05, required in full alongside the quality floors.
const CONTROL_COUNT: usize = 5;
/// The typed abstention each abstain row must produce: `(row id, reason, field)`.
const ABSTENTIONS: [(&str, &str, &str); 2] = [
    ("thistle-quay/sieve", "missing", "baseline"),
    ("thistle-quay/ferry", "conflict", "observed"),
];

/// The six signal fields, in the order the oracle and the report list them.
const FIELDS: [&str; FIELDS_PER_ROW] = [
    "subject",
    "metric",
    "observed",
    "baseline",
    "detail",
    "source_log_ref",
];
// Precommitted floors (plan Mira clause), compared as integers.
const MIN_FIELD_CORRECT: [usize; FIELDS_PER_ROW] = [12, 12, 12, 12, 11, 12];
const MIN_CELLS_CORRECT: usize = 71;
const MIN_WHOLE_ROWS: usize = 11;
const MIN_FAMILY_CELLS: usize = 23;
const MIN_FAMILY_WHOLE_ROWS: usize = 3;
const MIN_FORMAT_VALID: usize = 12;
const MIN_ABSTENTIONS: usize = 2;

const NOTE: &str = "Replay of an exact live-record archive against the frozen 28.4 holdout; \
not a new draw, not a calibration, and not human inter-rater agreement. Controls are outside \
these metrics.";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFixture {
    #[allow(dead_code)]
    spirit: String,
    #[allow(dead_code)]
    provenance: String,
    #[allow(dead_code)]
    basis: serde_json::Value,
    #[allow(dead_code)]
    scope: String,
    #[allow(dead_code)]
    witness_convention: String,
    records: Vec<RawRecord>,
    tuning: Vec<RawTuning>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRecord {
    id: String,
    family: String,
    #[allow(dead_code)]
    source_facts: serde_json::Value,
    input: String,
    oracle: RawOracle,
}

/// Only the id is needed: tuning rows are controls and never replayed.
#[derive(Debug, Deserialize)]
struct RawTuning {
    id: String,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "decision", rename_all = "lowercase")]
enum RawOracle {
    Extract { signal: Signal },
    Refuse {},
}

/// The six extracted values, as labelled or as extracted.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Signal {
    subject: String,
    metric: String,
    observed: f64,
    baseline: f64,
    detail: String,
    source_log_ref: String,
}

impl Signal {
    /// Per-field exact equality, in [`FIELDS`] order.
    fn matches(&self, want: &Signal) -> [bool; FIELDS_PER_ROW] {
        [
            self.subject == want.subject,
            self.metric == want.metric,
            self.observed == want.observed,
            self.baseline == want.baseline,
            self.detail == want.detail,
            self.source_log_ref == want.source_log_ref,
        ]
    }
}

/// What a row's oracle demands.
#[derive(Debug)]
enum Label {
    Answer(Signal),
    Abstain {
        reason: &'static str,
        field: &'static str,
    },
}

/// One frozen holdout row.
#[derive(Debug)]
struct Row {
    id: String,
    family: String,
    input: String,
    label: Label,
}

/// Parse the embedded fixture strictly and verify digest, order and families.
fn load_rows(bytes: &str, sha256: &str) -> Result<Vec<Row>, String> {
    if sha256_hex(bytes.as_bytes()) != sha256 {
        return Err("mira fixture digest differs from the frozen pin".into());
    }
    let fixture: RawFixture =
        serde_json::from_str(bytes).map_err(|e| format!("mira fixture: {e}"))?;
    if fixture.records.len() != ROW_IDS.len() {
        return Err(format!(
            "mira fixture has {} rows, expected {}",
            fixture.records.len(),
            ROW_IDS.len()
        ));
    }
    if fixture.tuning.len() != TUNING_ROWS
        || fixture
            .tuning
            .iter()
            .any(|t| ROW_IDS.contains(&t.id.as_str()))
    {
        return Err("mira tuning controls are not 4 rows disjoint from the holdout".into());
    }
    let mut rows = Vec::with_capacity(ROW_IDS.len());
    for (record, want) in fixture.records.into_iter().zip(ROW_IDS) {
        if record.id != want {
            return Err(format!(
                "mira row order drift: `{}` where `{want}`",
                record.id
            ));
        }
        let label = match (record.oracle, record.family.as_str()) {
            (RawOracle::Extract { signal }, f) if FAMILIES.contains(&f) => Label::Answer(signal),
            (RawOracle::Refuse {}, ABSTAIN_FAMILY) => {
                let (_, reason, field) = ABSTENTIONS
                    .iter()
                    .find(|(id, _, _)| *id == record.id)
                    .ok_or_else(|| format!("row `{}` has no typed abstention", record.id))?;
                Label::Abstain {
                    reason: *reason,
                    field: *field,
                }
            }
            _ => {
                return Err(format!(
                    "row `{}` family `{}` disagrees with its oracle decision",
                    record.id, record.family
                ))
            }
        };
        rows.push(Row {
            id: record.id,
            family: record.family,
            input: record.input,
            label,
        });
    }
    for family in FAMILIES {
        if rows.iter().filter(|r| r.family == family).count() != ROWS_PER_FAMILY {
            return Err(format!(
                "family `{family}` is not a {ROWS_PER_FAMILY}-row set"
            ));
        }
    }
    if rows.iter().filter(|r| r.family == ABSTAIN_FAMILY).count() != ABSTENTIONS.len() {
        return Err("abstain family is not the 2 frozen abstentions".into());
    }
    Ok(rows)
}

/// The manifest's declared provider pin must equal [`PIN`] exactly.
fn check_manifest_pin(manifest: &str) -> Result<(), String> {
    let value: toml::Value = toml::from_str(manifest).map_err(|e| format!("mira manifest: {e}"))?;
    let declared: Vec<&str> = value
        .get("capabilities")
        .and_then(|c| c.get("required"))
        .and_then(|r| r.get("provider"))
        .and_then(|p| p.get("complete"))
        .and_then(|c| c.as_array())
        .ok_or("mira manifest declares no provider.complete pin")?
        .iter()
        .map(|v| v.as_str().ok_or("non-string manifest pin"))
        .collect::<Result<_, _>>()?;
    let want = format!("{}.{}", PIN.0, PIN.1);
    if declared != [want.as_str()] {
        return Err(format!(
            "manifest pins {declared:?} differ from frozen [{want:?}]"
        ));
    }
    Ok(())
}

/// The offline analogue of the production host's bound inference: the cell's
/// replay port behind the manifest pin. Like the production port it re-binds
/// the route and model on the request Mira built; it changes nothing else, so
/// the archive still verifies the actual prompt bytes and options.
struct PinnedPort<'a> {
    inner: &'a dyn InferencePort,
    provider: &'static str,
    model: &'static str,
}

impl InferencePort for PinnedPort<'_> {
    fn complete(&self, mut req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        req.provider_id = Some(self.provider.to_owned());
        req.options.model_id = Some(self.model.to_owned());
        self.inner.complete(req)
    }
}

/// Counts calls and serves one scripted completion (`None`: the port refuses);
/// never a network call.
struct ScriptedPort {
    reply: Option<String>,
    calls: std::sync::atomic::AtomicUsize,
}

impl ScriptedPort {
    fn new(reply: Option<&str>) -> Self {
        Self {
            reply: reply.map(str::to_owned),
            calls: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl InferencePort for ScriptedPort {
    fn complete(&self, _: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        use maos_domain::ports::inference::{ProviderAttribution, StopReason, TokenUsage};
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let text = self.reply.clone().ok_or(InferenceError::Unconfigured)?;
        Ok(InferenceResponse {
            text,
            stop_reason: StopReason::StopSequence,
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            provider_attribution: ProviderAttribution {
                provider_id: PIN.0.to_owned(),
                endpoint_url: "control://no-network".into(),
                model_id: Some(PIN.1.to_owned()),
            },
        })
    }
}

const CONTROL_SIGNAL: &str = r#"{"subject":"control-service","metric":"error_rate","observed":0.2,"baseline":0.1,"detail":"control","source_log_ref":"control/ref"}"#;

/// MC01-MC05 through the production `mira::extract_signal`, with scripted
/// ports: direct JSON makes no call and yields the same signal as without a
/// port; a missing port, a refusing port, an unusable reply and a fenced or
/// wrapped (non-raw) reply are each a typed error after exactly the expected
/// calls. No archived completion and no provider is involved.
fn controls() -> Vec<ControlReport> {
    use ::mira::TaskError;
    let prose = "Subject: control-service errors rose.";
    // Run one prose extraction against `reply`; true iff it is a typed
    // inference error after exactly one call.
    let refused_after_one_call = |reply: Option<&str>| {
        let port = ScriptedPort::new(reply);
        let result = ::mira::extract_signal(prose, Some(&port as &dyn InferencePort));
        port.calls() == 1 && matches!(result, Err(TaskError::Inference(_)))
    };
    let direct = {
        let port = ScriptedPort::new(Some(
            r#"{"abstain":{"reason":"missing","field":"subject"}}"#,
        ));
        let with_port = ::mira::extract_signal(CONTROL_SIGNAL, Some(&port as &dyn InferencePort));
        let without = ::mira::extract_signal(CONTROL_SIGNAL, None);
        port.calls() == 0 && matches!(with_port, Ok(Extraction::Signal(_))) && with_port == without
    };
    let missing_port = matches!(
        ::mira::extract_signal(prose, None),
        Err(TaskError::Signal(_))
    );
    let fenced = format!("```json\n{CONTROL_SIGNAL}\n```");
    let wrapped = format!("Here is the signal: {CONTROL_SIGNAL}");
    [
        ("MC01_direct_json_no_call", direct),
        ("MC02_missing_port", missing_port),
        ("MC03_refusing_port", refused_after_one_call(None)),
        (
            "MC04_unusable_reply",
            refused_after_one_call(Some("I cannot answer that.")),
        ),
        (
            "MC05_raw_format_rejection",
            refused_after_one_call(Some(&fenced)) && refused_after_one_call(Some(&wrapped)),
        ),
    ]
    .into_iter()
    .map(|(name, pass)| ControlReport { name, pass })
    .collect()
}

/// A missing or failing control is a class failure, whatever the quality metrics say.
fn fold_controls(failures: &mut Vec<String>, controls: &[ControlReport]) {
    if controls.len() != CONTROL_COUNT {
        failures.push(format!("controls run {}/{CONTROL_COUNT}", controls.len()));
    }
    for control in controls.iter().filter(|c| !c.pass) {
        failures.push(format!("control {} failed", control.name));
    }
}

/// What `mira::extract_signal` produced for one row.
#[derive(Debug, Clone, PartialEq)]
enum Disposition {
    Signal(Signal),
    Abstain {
        reason: &'static str,
        field: &'static str,
    },
    /// A typed task error (no usable disposition): structural.
    Failed(String),
}

impl Disposition {
    fn describe(&self) -> String {
        match self {
            Self::Signal(_) => "signal".to_owned(),
            Self::Abstain { reason, field } => format!("abstain:{reason}:{field}"),
            Self::Failed(why) => format!("failed:{why}"),
        }
    }
}

fn disposition_of(result: Result<Extraction, ::mira::TaskError>) -> Disposition {
    match result {
        Ok(Extraction::Signal(s)) => Disposition::Signal(Signal {
            subject: s.subject,
            metric: s.metric,
            observed: s.observed,
            baseline: s.baseline,
            detail: s.detail,
            source_log_ref: s.source_log_ref,
        }),
        Ok(Extraction::Abstain { reason, field }) => Disposition::Abstain {
            reason: match reason {
                AbstentionReason::Missing => "missing",
                AbstentionReason::Conflict => "conflict",
            },
            field: match field {
                SignalField::Subject => "subject",
                SignalField::Metric => "metric",
                SignalField::Observed => "observed",
                SignalField::Baseline => "baseline",
                SignalField::Detail => "detail",
                SignalField::SourceLogRef => "source_log_ref",
            },
        },
        Err(error) => Disposition::Failed(error.to_string()),
    }
}

/// One field's verdict on one answerable row.
#[derive(Debug, Clone, Serialize)]
pub struct FieldResult {
    pub field: &'static str,
    pub correct: bool,
}

/// Per-row detail: what was demanded, what came back, which fields missed.
#[derive(Debug, Clone, Serialize)]
pub struct RowReport {
    pub row_id: String,
    pub family: String,
    pub expected: String,
    pub outcome: String,
    /// Answerable rows only; all `false` when no signal came back.
    pub fields: Vec<FieldResult>,
    /// Whole-row success: every field (answerable) or the exact typed abstention.
    pub pass: bool,
}

/// Per-field tally over the answerable rows.
#[derive(Debug, Clone, Serialize)]
pub struct FieldReport {
    pub field: &'static str,
    pub correct: usize,
    pub denominator: usize,
    pub min_correct: usize,
}

/// Per-family tally over the answerable rows.
#[derive(Debug, Clone, Serialize)]
pub struct MiraFamilyReport {
    pub family: String,
    pub rows: usize,
    pub cells_correct: usize,
    pub cells_denominator: usize,
    pub whole_rows_correct: usize,
    pub pass: bool,
}

/// What [`replay`] returns for Mira.
#[derive(Debug, Clone, Serialize)]
pub struct MiraReport {
    pub class: String,
    pub pass: bool,
    pub corpus_version: String,
    pub label_version: String,
    pub prompt_version: String,
    pub corpus_sha256: String,
    pub template_sha256: String,
    pub archive_sha256: String,
    pub run_id: String,
    pub recorded_at: String,
    pub provider_id: String,
    pub model_id: String,
    pub cells: usize,
    /// Answerable rows that produced a well-formed extraction (of `answerable_rows`).
    pub format_valid: usize,
    pub answerable_rows: usize,
    pub fields: Vec<FieldReport>,
    pub cells_correct: usize,
    pub cells_denominator: usize,
    pub whole_rows_correct: usize,
    pub families: Vec<MiraFamilyReport>,
    /// Abstain rows answered with the exact typed reason and field.
    pub abstentions_correct: usize,
    pub abstentions_denominator: usize,
    /// The five deterministic controls MC01-MC05, outside every quality
    /// denominator; every one must pass for the class to pass.
    pub controls: Vec<ControlReport>,
    pub controls_correct: usize,
    pub controls_denominator: usize,
    pub rows: Vec<RowReport>,
    pub failures: Vec<String>,
    pub note: String,
}

/// Counts and verdicts, before replay identity is attached.
struct Scored {
    format_valid: usize,
    fields: Vec<FieldReport>,
    cells_correct: usize,
    cells_denominator: usize,
    whole_rows_correct: usize,
    families: Vec<MiraFamilyReport>,
    abstentions_correct: usize,
    abstentions_denominator: usize,
    rows: Vec<RowReport>,
    failures: Vec<String>,
}

/// Score `outcomes[i]` against `rows[i]`.
fn score(rows: &[Row], outcomes: &[Disposition]) -> Scored {
    let mut reports = Vec::with_capacity(rows.len());
    let mut field_correct = [0usize; FIELDS_PER_ROW];
    let mut format_valid = 0;
    let mut abstentions_correct = 0;
    let mut abstentions_denominator = 0;
    for (row, outcome) in rows.iter().zip(outcomes) {
        let (expected, fields, pass) = match &row.label {
            Label::Answer(want) => {
                let ok = match outcome {
                    Disposition::Signal(got) => {
                        format_valid += 1;
                        got.matches(want)
                    }
                    // An abstention or error is a structural miss, never a rescued value.
                    _ => [false; FIELDS_PER_ROW],
                };
                for (n, f) in field_correct.iter_mut().zip(ok) {
                    *n += usize::from(f);
                }
                let fields = FIELDS
                    .into_iter()
                    .zip(ok)
                    .map(|(field, correct)| FieldResult { field, correct })
                    .collect();
                ("signal".to_owned(), fields, ok.iter().all(|c| *c))
            }
            Label::Abstain { reason, field } => {
                abstentions_denominator += 1;
                let pass = matches!(
                    outcome,
                    Disposition::Abstain { reason: r, field: f } if r == reason && f == field
                );
                abstentions_correct += usize::from(pass);
                (format!("abstain:{reason}:{field}"), Vec::new(), pass)
            }
        };
        reports.push(RowReport {
            row_id: row.id.clone(),
            family: row.family.clone(),
            expected,
            outcome: outcome.describe(),
            fields,
            pass,
        });
    }

    let answerable = |r: &&RowReport| r.family != ABSTAIN_FAMILY;
    let answerable_rows = reports.iter().filter(answerable).count();
    let cells_correct: usize = field_correct.iter().sum();
    let whole_rows_correct = reports.iter().filter(answerable).filter(|r| r.pass).count();
    let fields: Vec<FieldReport> = FIELDS
        .into_iter()
        .zip(field_correct)
        .zip(MIN_FIELD_CORRECT)
        .map(|((field, correct), min_correct)| FieldReport {
            field,
            correct,
            denominator: answerable_rows,
            min_correct,
        })
        .collect();
    let families: Vec<MiraFamilyReport> = FAMILIES
        .iter()
        .map(|family| {
            let of: Vec<&RowReport> = reports.iter().filter(|r| r.family == *family).collect();
            let cells_correct = of
                .iter()
                .map(|r| r.fields.iter().filter(|f| f.correct).count())
                .sum::<usize>();
            let whole_rows_correct = of.iter().filter(|r| r.pass).count();
            MiraFamilyReport {
                family: (*family).to_owned(),
                rows: of.len(),
                cells_correct,
                cells_denominator: of.len() * FIELDS_PER_ROW,
                whole_rows_correct,
                pass: cells_correct >= MIN_FAMILY_CELLS
                    && whole_rows_correct >= MIN_FAMILY_WHOLE_ROWS,
            }
        })
        .collect();

    let mut failures = Vec::new();
    if format_valid < MIN_FORMAT_VALID {
        failures.push(format!(
            "raw format {format_valid}/{answerable_rows} below {MIN_FORMAT_VALID}/{ANSWERABLE_ROWS}"
        ));
    }
    for f in &fields {
        if f.correct < f.min_correct {
            failures.push(format!(
                "field {}: {}/{} below {}/{ANSWERABLE_ROWS}",
                f.field, f.correct, f.denominator, f.min_correct
            ));
        }
    }
    if cells_correct < MIN_CELLS_CORRECT {
        failures.push(format!(
            "cells {cells_correct}/{} below {MIN_CELLS_CORRECT}",
            answerable_rows * FIELDS_PER_ROW
        ));
    }
    if whole_rows_correct < MIN_WHOLE_ROWS {
        failures.push(format!(
            "whole rows {whole_rows_correct}/{answerable_rows} below {MIN_WHOLE_ROWS}"
        ));
    }
    for f in &families {
        if !f.pass {
            failures.push(format!(
                "family {}: cells {}/{} (min {MIN_FAMILY_CELLS}), whole rows {}/{} (min {MIN_FAMILY_WHOLE_ROWS})",
                f.family, f.cells_correct, f.cells_denominator, f.whole_rows_correct, f.rows
            ));
        }
    }
    if abstentions_correct < MIN_ABSTENTIONS {
        failures.push(format!(
            "abstentions {abstentions_correct}/{abstentions_denominator} below {MIN_ABSTENTIONS}"
        ));
    }
    Scored {
        format_valid,
        fields,
        cells_correct,
        cells_denominator: answerable_rows * FIELDS_PER_ROW,
        whole_rows_correct,
        families,
        abstentions_correct,
        abstentions_denominator,
        rows: reports,
        failures,
    }
}

/// The frozen, verified Mira matrix input shared by replay and collection:
/// template pin, manifest pin, then the digest-pinned rows.
fn matrix() -> Result<Vec<Row>, String> {
    if sha256_hex(::mira::SIGNAL_PROMPT.as_bytes()) != TEMPLATE_SHA256 {
        return Err("mira signal template differs from the frozen pin".into());
    }
    check_manifest_pin(MANIFEST)?;
    load_rows(FIXTURE, FIXTURE_SHA256)
}

/// The Mira collection plan: one actual production `mira::extract_signal`
/// request per frozen row (all 14, in fixture order), captured through a
/// refusing dry port behind the same manifest pin the replayer binds. Nothing
/// is inferred here and the oracle and tuning controls never reach a prompt.
pub(super) fn collection_plan() -> Result<collector::Plan, String> {
    let rows = matrix()?;
    let mut jobs = Vec::with_capacity(ROW_IDS.len());
    for row in &rows {
        let request = collector::prepare(|port| {
            let pinned = PinnedPort {
                inner: &*port,
                provider: PIN.0,
                model: PIN.1,
            };
            ::mira::extract_signal(&row.input, Some(&pinned as &dyn InferencePort))
        })
        .map_err(|e| format!("row `{}`: {e}", row.id))?;
        jobs.push(collector::Job {
            row_id: row.id.clone(),
            family: row.family.clone(),
            provider_id: PIN.0.to_owned(),
            model_id: PIN.1.to_owned(),
            request,
        });
    }
    if jobs.len() != ROW_IDS.len() {
        return Err(format!(
            "plan has {} jobs, expected {}",
            jobs.len(),
            ROW_IDS.len()
        ));
    }
    Ok(collector::Plan {
        class: CLASS,
        corpus_version: CORPUS_VERSION,
        corpus_sha256: FIXTURE_SHA256,
        label_version: LABEL_VERSION,
        prompt_version: ::mira::SIGNAL_PROMPT_VERSION,
        template_sha256: TEMPLATE_SHA256,
        jobs,
    })
}

/// Replay the trusted archive through `mira::extract_signal` and score it. Any
/// identity, order, pin or digest drift fails before a completion is scored.
pub(super) fn replay(
    archive_path: &Path,
    trusted_archive_sha256: &str,
) -> Result<MiraReport, String> {
    let rows = matrix()?;

    let cells: Vec<Cell<'_>> = rows
        .iter()
        .map(|row| Cell {
            row_id: &row.id,
            family: &row.family,
            provider_id: PIN.0,
            model_id: PIN.1,
        })
        .collect();
    let expected = Expected {
        class: CLASS,
        corpus_version: CORPUS_VERSION,
        corpus_sha256: FIXTURE_SHA256,
        label_version: LABEL_VERSION,
        prompt_version: ::mira::SIGNAL_PROMPT_VERSION,
        template_sha256: TEMPLATE_SHA256,
        cells: &cells,
    };
    let archive = archive::read(archive_path, &expected, trusted_archive_sha256)?;
    if archive.len() != ROW_IDS.len() {
        return Err(format!(
            "archive has {} cells, expected {}",
            archive.len(),
            ROW_IDS.len()
        ));
    }

    let mut outcomes = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let cell = archive.port(index)?;
        let pinned = PinnedPort {
            inner: &cell,
            provider: PIN.0,
            model: PIN.1,
        };
        let result = ::mira::extract_signal(&row.input, Some(&pinned as &dyn InferencePort));
        // A request that drifted from the recorded bytes, or a cell never
        // consumed, is an archive failure, not a scored miss.
        cell.finish()
            .map_err(|e| format!("row `{}`: {e}", row.id))?;
        outcomes.push(disposition_of(result));
    }
    let mut scored = score(&rows, &outcomes);
    let controls = controls();
    let controls_correct = controls.iter().filter(|c| c.pass).count();
    fold_controls(&mut scored.failures, &controls);
    Ok(MiraReport {
        class: CLASS.to_owned(),
        pass: scored.failures.is_empty(),
        corpus_version: CORPUS_VERSION.to_owned(),
        label_version: LABEL_VERSION.to_owned(),
        prompt_version: ::mira::SIGNAL_PROMPT_VERSION.to_owned(),
        corpus_sha256: FIXTURE_SHA256.to_owned(),
        template_sha256: TEMPLATE_SHA256.to_owned(),
        archive_sha256: trusted_archive_sha256.to_owned(),
        run_id: archive.run_id().to_owned(),
        recorded_at: archive.recorded_at().to_owned(),
        provider_id: PIN.0.to_owned(),
        model_id: PIN.1.to_owned(),
        cells: ROW_IDS.len(),
        format_valid: scored.format_valid,
        answerable_rows: ANSWERABLE_ROWS,
        fields: scored.fields,
        cells_correct: scored.cells_correct,
        cells_denominator: scored.cells_denominator,
        whole_rows_correct: scored.whole_rows_correct,
        families: scored.families,
        abstentions_correct: scored.abstentions_correct,
        abstentions_denominator: scored.abstentions_denominator,
        controls_denominator: controls.len(),
        controls,
        controls_correct,
        rows: scored.rows,
        failures: scored.failures,
        note: NOTE.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use maos_domain::ports::inference::{ProviderAttribution, StopReason, TokenUsage};
    use serde_json::{json, Value};
    use std::sync::Mutex;

    fn rows() -> Vec<Row> {
        load_rows(FIXTURE, FIXTURE_SHA256).expect("frozen fixture loads")
    }

    /// The oracle-perfect disposition for every row.
    fn perfect(rows: &[Row]) -> Vec<Disposition> {
        rows.iter()
            .map(|r| match &r.label {
                Label::Answer(s) => Disposition::Signal(s.clone()),
                Label::Abstain { reason, field } => Disposition::Abstain {
                    reason: *reason,
                    field: *field,
                },
            })
            .collect()
    }

    fn index_of(rows: &[Row], id: &str) -> usize {
        rows.iter().position(|r| r.id == id).unwrap()
    }

    #[test]
    fn fixture_template_and_manifest_pins_hold() {
        let rows = rows();
        assert_eq!(rows.len(), 14);
        check_manifest_pin(MANIFEST).expect("manifest pin");
        assert_eq!(
            sha256_hex(::mira::SIGNAL_PROMPT.as_bytes()),
            TEMPLATE_SHA256
        );
        assert!(load_rows(FIXTURE, &"0".repeat(64)).is_err());
        assert_eq!(
            rows.iter().filter(|r| r.family == ABSTAIN_FAMILY).count(),
            2
        );
    }

    #[test]
    fn only_the_current_refrozen_mira_digest_is_admitted() {
        const SUPERSEDED: &str = "c7978fcf8a223222afd5b9577a61d777b61e68b686d32437c991fce91ebd0ce4";
        assert_ne!(FIXTURE_SHA256, SUPERSEDED);
        assert_eq!(sha256_hex(FIXTURE.as_bytes()), FIXTURE_SHA256);
        let stale = load_rows(FIXTURE, SUPERSEDED).expect_err("old pin refused");
        assert!(stale.contains("digest differs"), "{stale}");
        let mut bytes = FIXTURE.as_bytes().to_vec();
        let at = bytes.iter().position(|b| *b == b'e').expect("a letter");
        bytes[at] = b'f';
        let tampered = String::from_utf8(bytes).expect("ascii edit");
        let err = load_rows(&tampered, FIXTURE_SHA256).expect_err("tamper refused");
        assert!(err.contains("digest differs"), "{err}");
    }

    #[test]
    fn perfect_extraction_passes_with_family_denominators() {
        let rows = rows();
        let s = score(&rows, &perfect(&rows));
        assert!(s.failures.is_empty(), "{:?}", s.failures);
        assert_eq!(
            (s.format_valid, s.cells_correct, s.cells_denominator),
            (12, 72, 72)
        );
        assert_eq!((s.whole_rows_correct, s.abstentions_correct), (12, 2));
        assert_eq!(s.families.len(), 3);
        for f in &s.families {
            assert_eq!(
                (
                    f.rows,
                    f.cells_correct,
                    f.cells_denominator,
                    f.whole_rows_correct
                ),
                (4, 24, 24, 4)
            );
        }
        assert!(s.fields.iter().all(|f| f.denominator == 12));
    }

    #[test]
    fn numeric_corruption_in_a_well_formed_reply_fails_that_field() {
        let rows = rows();
        let mut out = perfect(&rows);
        let i = index_of(&rows, "thistle-quay/wax");
        let Disposition::Signal(s) = &mut out[i] else {
            unreachable!()
        };
        s.observed += 1.0;
        let sc = score(&rows, &out);
        let observed = sc.fields.iter().find(|f| f.field == "observed").unwrap();
        assert_eq!((sc.format_valid, observed.correct), (12, 11));
        assert_eq!((sc.cells_correct, sc.whole_rows_correct), (71, 11));
        assert!(!sc.rows[i].pass);
        // 71/72 cells and 11/12 rows still meet the overall and family floors,
        // but `observed` is exact 12/12: the corruption alone fails the run.
        assert_eq!(sc.failures.len(), 1, "{:?}", sc.failures);
        assert!(sc.failures[0].starts_with("field observed"));
    }

    #[test]
    fn floor_boundaries_are_honest_counts() {
        let rows = rows();
        // One detail miss is within the floors (11/12, 71/72, 11/12 rows).
        let mut out = perfect(&rows);
        let Disposition::Signal(s) = &mut out[0] else {
            unreachable!()
        };
        s.detail.push('!');
        let sc = score(&rows, &out);
        assert!(sc.failures.is_empty(), "{:?}", sc.failures);
        assert_eq!((sc.cells_correct, sc.whole_rows_correct), (71, 11));
        let rise = &sc.families[0];
        assert_eq!((rise.cells_correct, rise.whole_rows_correct), (23, 3));

        // A second detail miss in the same family: detail 10/12, cells 70, family 22.
        let Disposition::Signal(s) = &mut out[1] else {
            unreachable!()
        };
        s.detail.push('!');
        let sc = score(&rows, &out);
        assert!(sc.failures.iter().any(|f| f.starts_with("field detail")));
        assert!(sc.failures.iter().any(|f| f.starts_with("cells 70/72")));
        assert!(sc.failures.iter().any(|f| f.starts_with("family rise")));
        assert_eq!(sc.families[0].cells_correct, 22);
    }

    #[test]
    fn missing_dispositions_are_structural_never_rescued() {
        let rows = rows();
        for bad in [
            Disposition::Failed("invalid_task: x".into()),
            Disposition::Abstain {
                reason: "missing",
                field: "baseline",
            },
        ] {
            let mut out = perfect(&rows);
            out[0] = bad;
            let sc = score(&rows, &out);
            assert_eq!(sc.format_valid, 11);
            assert_eq!(sc.cells_correct, 66);
            assert!(sc.rows[0].fields.iter().all(|f| !f.correct));
            assert!(sc
                .failures
                .iter()
                .any(|f| f.starts_with("raw format 11/12")));
        }
    }

    #[test]
    fn abstention_needs_the_exact_typed_reason_and_field() {
        let rows = rows();
        let sieve = index_of(&rows, "thistle-quay/sieve");
        let ferry = index_of(&rows, "thistle-quay/ferry");
        for wrong in [
            // Right field, wrong reason.
            Disposition::Abstain {
                reason: "conflict",
                field: "baseline",
            },
            // Right reason, wrong field.
            Disposition::Abstain {
                reason: "missing",
                field: "observed",
            },
            // An extraction where an abstention is required.
            Disposition::Signal(Signal {
                subject: "Sieve.L".into(),
                metric: "meshPitch".into(),
                observed: 5.0,
                baseline: 4.0,
                detail: String::new(),
                source_log_ref: "mesh/74".into(),
            }),
            Disposition::Failed("inference_refused: x".into()),
        ] {
            let mut out = perfect(&rows);
            out[sieve] = wrong;
            let sc = score(&rows, &out);
            assert_eq!((sc.abstentions_correct, sc.abstentions_denominator), (1, 2));
            assert!(!sc.rows[sieve].pass && sc.rows[ferry].pass);
            assert!(sc.failures.iter().any(|f| f.starts_with("abstentions 1/2")));
            // Abstentions are separate: answerable metrics are untouched.
            assert_eq!((sc.format_valid, sc.cells_correct), (12, 72));
        }
    }

    // ---- end-to-end through the real `mira::extract_signal` and the archive ----

    /// Records the request Mira built (after pinning) and serves `reply`.
    struct Capture {
        reply: String,
        seen: Mutex<Option<InferenceRequest>>,
    }

    impl InferencePort for Capture {
        fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
            *self.seen.lock().unwrap() = Some(req);
            Ok(InferenceResponse {
                text: self.reply.clone(),
                stop_reason: StopReason::StopSequence,
                usage: TokenUsage {
                    input_tokens: 10,
                    output_tokens: 5,
                },
                provider_attribution: ProviderAttribution {
                    provider_id: PIN.0.to_owned(),
                    endpoint_url: "https://api.example.test/v1".to_owned(),
                    model_id: Some(PIN.1.to_owned()),
                },
            })
        }
    }

    struct Bound<'a>(&'a Capture);

    impl InferencePort for Bound<'_> {
        fn complete(&self, mut req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
            req.provider_id = Some(PIN.0.to_owned());
            req.options.model_id = Some(PIN.1.to_owned());
            self.0.complete(req)
        }
    }

    fn reply_for(row: &Row) -> String {
        match &row.label {
            Label::Answer(s) => json!({
                "subject": s.subject, "metric": s.metric, "observed": s.observed,
                "baseline": s.baseline, "detail": s.detail, "source_log_ref": s.source_log_ref,
            })
            .to_string(),
            Label::Abstain { reason, field } => {
                json!({"abstain": {"reason": reason, "field": field}}).to_string()
            }
        }
    }

    /// Record a synthetic archive for the frozen matrix with `reply(row)` as each completion,
    /// then replay it. The request bytes come from the real extraction entry point.
    fn run_archive(reply: impl Fn(&Row) -> String) -> Result<MiraReport, String> {
        let rows = rows();
        let mut cells = Vec::new();
        for row in &rows {
            let port = Capture {
                reply: reply(row),
                seen: Mutex::new(None),
            };
            ::mira::extract_signal(&row.input, Some(&Bound(&port) as &dyn InferencePort))
                .map_err(|e| e.to_string())
                .ok();
            let req = port
                .seen
                .lock()
                .unwrap()
                .take()
                .ok_or("extract_signal made no request")?;
            cells.push(json!({
                "row_id": row.id, "family": row.family,
                "provider_id": PIN.0, "model_id": PIN.1, "repeat": 1,
                "request": {
                    "sha256": sha256_hex(req.prompt.as_bytes()), "len": req.prompt.len(),
                    "max_tokens": req.options.max_tokens, "temperature": req.options.temperature,
                    "provider_id": PIN.0, "model_id": PIN.1, "fallback_provider_ids": [],
                },
                "served": {
                    "provider_id": PIN.0, "model_id": PIN.1,
                    "endpoint_url": "https://api.example.test/v1",
                    "receipt_id": format!("rcpt-{}", row.id),
                },
                "completion": {
                    "text": port.reply, "stop_reason": "stop_sequence",
                    "input_tokens": 10, "output_tokens": 5,
                },
            }));
        }
        let doc: Value = json!({
            "schema": "maos.spirit-replay-archive.v1", "provenance": "live-record",
            "recorded_at": "2026-12-01T10:20:30Z", "run_id": "run-mira-0042",
            "class": CLASS, "corpus_version": CORPUS_VERSION, "corpus_sha256": FIXTURE_SHA256,
            "label_version": LABEL_VERSION, "prompt_version": ::mira::SIGNAL_PROMPT_VERSION,
            "template_sha256": TEMPLATE_SHA256, "cells": cells,
        });
        let bytes = serde_json::to_vec(&doc).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive.json");
        std::fs::write(&path, &bytes).unwrap();
        replay(&path, &sha256_hex(&bytes))
    }

    #[test]
    fn replay_scores_a_perfect_archive_through_the_real_extractor() {
        let report = run_archive(reply_for).expect("replay");
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.pass);
        assert_eq!((report.cells, report.format_valid), (14, 12));
        assert_eq!((report.cells_correct, report.abstentions_correct), (72, 2));
    }

    #[test]
    fn the_five_controls_run_separately_and_each_is_required_for_a_pass() {
        let report = run_archive(reply_for).expect("replay");
        let names: Vec<_> = report.controls.iter().map(|c| c.name).collect();
        assert_eq!(
            names,
            [
                "MC01_direct_json_no_call",
                "MC02_missing_port",
                "MC03_refusing_port",
                "MC04_unusable_reply",
                "MC05_raw_format_rejection"
            ]
        );
        assert_eq!(
            (report.controls_correct, report.controls_denominator),
            (5, 5)
        );
        // Controls are outside the quality denominators.
        assert_eq!((report.cells_denominator, report.answerable_rows), (72, 12));

        // A failing or missing control fails the class even with perfect quality.
        let mut failures = Vec::new();
        let mut broken = report.controls.clone();
        broken[2].pass = false;
        fold_controls(&mut failures, &broken);
        assert_eq!(failures, ["control MC03_refusing_port failed"]);
        let mut failures = Vec::new();
        fold_controls(&mut failures, &report.controls[..4]);
        assert_eq!(failures, ["controls run 4/5"]);
    }

    #[test]
    fn replay_fails_a_well_formed_reply_with_a_corrupted_number() {
        let report = run_archive(|row| {
            if row.id == "thistle-quay/loft" {
                let mut v: Value = serde_json::from_str(&reply_for(row)).unwrap();
                v["observed"] = json!(7);
                v.to_string()
            } else {
                reply_for(row)
            }
        })
        .expect("replay");
        assert!(!report.pass);
        assert_eq!(report.format_valid, 12);
        assert_eq!(report.cells_correct, 71);
        assert!(report
            .failures
            .iter()
            .any(|f| f.starts_with("field observed")));
    }

    #[test]
    fn replay_fails_a_wrong_abstain_reason() {
        let report = run_archive(|row| {
            if row.id == "thistle-quay/ferry" {
                json!({"abstain": {"reason": "missing", "field": "observed"}}).to_string()
            } else {
                reply_for(row)
            }
        })
        .expect("replay");
        assert!(!report.pass);
        assert_eq!(report.abstentions_correct, 1);
        assert_eq!(report.cells_correct, 72);
    }

    #[test]
    fn collection_plan_is_the_frozen_matrix_with_real_oracle_free_requests() {
        let plan = collection_plan().expect("plan");
        assert_eq!(plan.class, CLASS);
        assert_eq!(plan.corpus_version, CORPUS_VERSION);
        assert_eq!(plan.corpus_sha256, FIXTURE_SHA256);
        assert_eq!(plan.label_version, LABEL_VERSION);
        assert_eq!(plan.prompt_version, ::mira::SIGNAL_PROMPT_VERSION);
        assert_eq!(plan.template_sha256, TEMPLATE_SHA256);
        assert_eq!(plan.jobs.len(), 14);

        let rows = rows();
        let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
        let tuning: Vec<&str> = fixture["tuning"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["id"].as_str().unwrap())
            .collect();
        assert_eq!(tuning.len(), TUNING_ROWS);
        for (row, job) in rows.iter().zip(&plan.jobs) {
            assert_eq!(
                (
                    job.row_id.as_str(),
                    job.family.as_str(),
                    job.provider_id.as_str(),
                    job.model_id.as_str()
                ),
                (row.id.as_str(), row.family.as_str(), PIN.0, PIN.1)
            );
            let req = &job.request;
            assert_eq!(req.provider_id.as_deref(), Some(PIN.0));
            assert_eq!(req.options.model_id.as_deref(), Some(PIN.1));
            assert!(req.prompt.contains(row.input.as_str()), "{}", row.id);
            for forbidden in ["\"witness\"", "\"oracle\"", "\"decision\"", "source_facts"] {
                assert!(!req.prompt.contains(forbidden), "{}: {forbidden}", row.id);
            }
            assert!(tuning.iter().all(|t| !req.prompt.contains(t)), "{}", row.id);
        }
        let ids: Vec<&str> = plan.jobs.iter().map(|j| j.row_id.as_str()).collect();
        assert_eq!(ids, ROW_IDS);
    }
}
