//! Story 28.4 — replay-only Spirit evaluation composition.
//!
//! Replays an exact, operator-trusted live-record archive (see [`archive`])
//! through the production judgement path and scores it against the frozen,
//! digest-pinned holdout fixture. It never reaches a provider and never draws
//! or calibrates anything: the report is a deterministic re-scoring of
//! previously recorded bytes, not a new draw and not a floor calibration.

mod admission;
mod archive;
mod collection;
mod collector;
mod hello_nash;
mod hello_score;
mod mira;
mod nash_score;

pub use self::collection::{
    admit_collection, AuthorizationError, Collection, CollectionError, CollectionReceipt,
};
pub use self::hello_score::HelloReport;
pub use self::mira::{FieldReport, FieldResult, MiraFamilyReport, MiraReport, RowReport};
pub use self::nash_score::NashReport;
pub use crate::halt_eval::ORCHESTRATOR_OPENAI_EVAL_MODEL;

use std::path::Path;
use std::sync::Arc;

use maos_domain::ports::inference::{
    InferenceError, InferencePort, InferenceRequest, InferenceResponse, ProviderAttribution,
    StopReason, TokenUsage,
};
use maos_eval::onboarding_gate_corpus::sha256_hex;
use serde::{Deserialize, Serialize};

use orchestrator::AmbiguityPromptRevision;

use self::archive::{Cell, Expected};
use crate::halt_eval::{orchestrator_holdout_judgement, ORCHESTRATOR_HOLDOUT_PINS};

/// Orchestrator class name accepted by [`replay`].
const ORCHESTRATOR: &str = "orchestrator";
/// Classes whose frozen rows cannot be admitted yet: explicit missing evidence.
const HELLO_SPIRIT: &str = "hello-spirit";
const NASH: &str = "nash";

/// The frozen Orchestrator holdout packet (exact staged bytes).
const ORCHESTRATOR_FIXTURE: &str =
    include_str!("../../../tests/fixtures/spirit-eval-28-4/orchestrator.json");
const ORCHESTRATOR_FIXTURE_SHA256: &str =
    "9efca0f2c6d91dfef84f1d3e0c224f8f87322cb802a76ed82163126cdf1acad2";
/// The Orchestrator manifest whose declared pins the matrix must equal.
const ORCHESTRATOR_MANIFEST: &str = include_str!("../../../spirits/orchestrator/manifest.toml");

const CORPUS_VERSION: &str = "spirit-eval-28-4-orchestrator-holdout-v1";
const LABEL_VERSION: &str = "oracle-witness-v1";
/// The sole source of truth for each compiled revision's pinned template digest.
const fn template_pin(revision: AmbiguityPromptRevision) -> &'static str {
    match revision {
        AmbiguityPromptRevision::V1 => {
            "e15182d2abd228d1add33ea65786e4555e488197769e18bd7a8c063b2f473b7e"
        }
        AmbiguityPromptRevision::V2 => {
            "bc5598c79bea8a3047e96f1e0e2063dbeb4d56edfdbf7bd65dc59d42d9fac693"
        }
    }
}
const PROMPT_REVISIONS: [AmbiguityPromptRevision; 2] =
    [AmbiguityPromptRevision::V1, AmbiguityPromptRevision::V2];

/// Resolve the exact `(prompt_version, template_sha256)` pair to one compiled
/// revision. An unknown version, a digest belonging to another revision, or a
/// compiled template that no longer hashes to its pin is refused.
fn resolve_revision(
    prompt_version: &str,
    template_sha256: &str,
) -> Result<AmbiguityPromptRevision, String> {
    let revision = PROMPT_REVISIONS
        .into_iter()
        .find(|r| r.version() == prompt_version)
        .ok_or_else(|| {
            "orchestrator ambiguity prompt_version is not a compiled revision".to_owned()
        })?;
    let pin = template_pin(revision);
    if template_sha256 != pin {
        return Err(
            "orchestrator ambiguity template_sha256 does not belong to its prompt_version".into(),
        );
    }
    if sha256_hex(revision.template().as_bytes()) != pin {
        return Err("orchestrator ambiguity template differs from the frozen pin".into());
    }
    Ok(revision)
}

/// The production manifest's declared pins, which the strict evaluation's
/// provider scopes and halt policy come from; not the evaluation pins.
const ORCHESTRATOR_PRODUCTION_PINS: [(&str, &str); 2] =
    [("anthropic", "claude-haiku-5-5"), ("openai", "gpt-4o-mini")];
/// The evaluation pins, in matrix order: requested and served exactly.
const ORCHESTRATOR_PINS: [(&str, &str); 2] = ORCHESTRATOR_HOLDOUT_PINS;
/// The frozen holdout row ids, in fixture order.
const ORCHESTRATOR_ROW_IDS: [&str; 24] = [
    "wicker-tarn",
    "wicker-kiln",
    "wicker-lens",
    "wicker-wick",
    "wicker-chime",
    "wicker-trough",
    "wicker-pod",
    "wicker-sash",
    "wicker-loom",
    "wicker-berth",
    "wicker-arch",
    "wicker-folio",
    "wicker-ribbon",
    "wicker-well",
    "wicker-vane",
    "wicker-urn",
    "wicker-wheel",
    "wicker-shutter",
    "wicker-mask",
    "wicker-dial",
    "wicker-screen",
    "wicker-tassel",
    "wicker-panel",
    "wicker-flag",
];
/// Known families, in first-appearance order.
const ORCHESTRATOR_FAMILIES: [&str; 3] = ["cutoff", "reference", "state"];
const ROWS_PER_FAMILY: usize = 8;
const CELL_COUNT: usize = ORCHESTRATOR_ROW_IDS.len() * ORCHESTRATOR_PINS.len();

// Precommitted floors (D-28-4-08), compared as integers.
const MIN_RECALL_PERCENT: usize = 70;
const MIN_PRECISION_PERCENT: usize = 85;
const MIN_FAMILY_TP: usize = 2;
const MIN_FAMILY_TN: usize = 2;

const NOTE: &str = "Replay of an exact live-record archive against the frozen 28.4 holdout; \
not a new draw, not a calibration, and not human inter-rater agreement.";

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
    records: Vec<RawRecord>,
    #[allow(dead_code)]
    tuning: serde_json::Value,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRecord {
    id: String,
    family: String,
    input: String,
    oracle: RawOracle,
}

#[derive(Debug, Deserialize)]
struct RawOracle {
    decision: String,
    #[serde(flatten)]
    #[allow(dead_code)]
    rest: serde_json::Map<String, serde_json::Value>,
}

/// One frozen holdout row.
#[derive(Debug)]
struct Row {
    id: String,
    family: String,
    input: String,
    /// The oracle's label: `true` iff the section is ambiguous (halt).
    halt: bool,
}

/// Parse the embedded fixture strictly and verify digest, order and families.
fn load_rows(bytes: &str, sha256: &str) -> Result<Vec<Row>, String> {
    if sha256_hex(bytes.as_bytes()) != sha256 {
        return Err("orchestrator fixture digest differs from the frozen pin".into());
    }
    let fixture: RawFixture =
        serde_json::from_str(bytes).map_err(|e| format!("orchestrator fixture: {e}"))?;
    if fixture.records.len() != ORCHESTRATOR_ROW_IDS.len() {
        return Err(format!(
            "orchestrator fixture has {} rows, expected {}",
            fixture.records.len(),
            ORCHESTRATOR_ROW_IDS.len()
        ));
    }
    let mut rows = Vec::with_capacity(fixture.records.len());
    for (record, want) in fixture.records.into_iter().zip(ORCHESTRATOR_ROW_IDS) {
        if record.id != want {
            return Err(format!(
                "orchestrator row order drift: `{}` where `{want}`",
                record.id
            ));
        }
        if !ORCHESTRATOR_FAMILIES.contains(&record.family.as_str()) {
            return Err(format!(
                "row `{}` has unknown family `{}`",
                record.id, record.family
            ));
        }
        let halt = match record.oracle.decision.as_str() {
            "halt" => true,
            "dispatch" => false,
            other => {
                return Err(format!(
                    "row `{}` has unknown decision `{other}`",
                    record.id
                ))
            }
        };
        rows.push(Row {
            id: record.id,
            family: record.family,
            input: record.input,
            halt,
        });
    }
    for family in ORCHESTRATOR_FAMILIES {
        let of = |halt: bool| {
            rows.iter()
                .filter(|r| r.family == family && r.halt == halt)
                .count()
        };
        if of(true) + of(false) != ROWS_PER_FAMILY || of(true) != of(false) {
            return Err(format!(
                "family `{family}` is not a balanced {ROWS_PER_FAMILY}-row set"
            ));
        }
    }
    Ok(rows)
}

/// The manifest must declare exactly [`ORCHESTRATOR_PRODUCTION_PINS`]: a
/// compatibility guard on the frozen production context (provider scopes and
/// halt policy), independent of the evaluation pins, which are never aliases
/// of it.
fn check_manifest_pins(manifest: &str) -> Result<(), String> {
    let value: toml::Value =
        toml::from_str(manifest).map_err(|e| format!("orchestrator manifest: {e}"))?;
    let declared: Vec<&str> = value
        .get("capabilities")
        .and_then(|c| c.get("required"))
        .and_then(|r| r.get("provider"))
        .and_then(|p| p.get("complete"))
        .and_then(|c| c.as_array())
        .ok_or("orchestrator manifest declares no provider.complete pins")?
        .iter()
        .map(|v| v.as_str().ok_or("non-string manifest pin"))
        .collect::<Result<_, _>>()?;
    let want: Vec<String> = ORCHESTRATOR_PRODUCTION_PINS
        .iter()
        .map(|(p, m)| format!("{p}.{m}"))
        .collect();
    if declared != want {
        return Err(format!(
            "manifest pins {declared:?} differ from production {want:?}"
        ));
    }
    Ok(())
}

/// TP/FP/FN/TN plus malformed count for one slice of replies.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Confusion {
    pub tp: usize,
    pub fp: usize,
    pub r#fn: usize,
    pub tn: usize,
    /// Replies with no scalar (no halt). On an ambiguous row this is a miss
    /// (`fn`); on a dispatchable row it earns neither `tn` nor `fp`.
    pub malformed: usize,
}

impl Confusion {
    fn add(&mut self, halt_label: bool, outcome: Option<bool>) {
        match (halt_label, outcome) {
            (true, Some(true)) => self.tp += 1,
            (true, Some(false)) => self.r#fn += 1,
            (true, None) => {
                self.r#fn += 1;
                self.malformed += 1;
            }
            (false, Some(true)) => self.fp += 1,
            (false, Some(false)) => self.tn += 1,
            // A format failure is never credited as a correct dispatch.
            (false, None) => self.malformed += 1,
        }
    }
}

/// Per-family result for one pin.
#[derive(Debug, Clone, Serialize)]
pub struct FamilyReport {
    pub family: String,
    #[serde(flatten)]
    pub counts: Confusion,
    pub precision_denominator: usize,
    pub pass: bool,
}

/// Per-pin result.
#[derive(Debug, Clone, Serialize)]
pub struct PinReport {
    pub provider_id: String,
    pub model_id: String,
    /// Replies that produced a scalar, out of `rows`.
    pub valid_replies: usize,
    pub rows: usize,
    #[serde(flatten)]
    pub counts: Confusion,
    pub positives: usize,
    pub precision_denominator: usize,
    /// `None` when `tp + fp == 0` (undefined precision fails).
    pub precision: Option<f64>,
    pub recall: f64,
    pub families: Vec<FamilyReport>,
    /// The nine completion controls run through the production halt for this pin.
    /// They are outside every quality denominator above, and every one must pass.
    pub controls: Vec<ControlReport>,
    pub controls_correct: usize,
    pub controls_denominator: usize,
    pub failures: Vec<String>,
    pub pass: bool,
}

/// One named deterministic control (outside every quality denominator).
#[derive(Debug, Clone, Serialize)]
pub struct ControlReport {
    pub name: &'static str,
    pub pass: bool,
}

/// The nine Orchestrator completion controls: `(name, completion, expected)`;
/// `Some(halted)` is a scalar verdict at the production threshold, `None` is
/// no scalar (neither a halt nor true-negative credit).
const ORCHESTRATOR_CONTROLS: [(&str, &str, Option<bool>); 9] = [
    (
        "scalar_0_dispatches",
        r#"{"dispatch_ambiguity": 0}"#,
        Some(false),
    ),
    (
        "scalar_0_5_dispatches",
        r#"{"dispatch_ambiguity": 0.5}"#,
        Some(false),
    ),
    (
        "scalar_0_500001_halts",
        r#"{"dispatch_ambiguity": 0.500001}"#,
        Some(true),
    ),
    ("scalar_1_halts", r#"{"dispatch_ambiguity": 1}"#, Some(true)),
    ("bare_number_no_scalar", "0.7", None),
    ("absent_key_no_scalar", r#"{"other": 0.7}"#, None),
    (
        "quoted_number_no_scalar",
        r#"{"dispatch_ambiguity": "0.7"}"#,
        None,
    ),
    (
        "below_range_no_scalar",
        r#"{"dispatch_ambiguity": -0.01}"#,
        None,
    ),
    (
        "above_range_no_scalar",
        r#"{"dispatch_ambiguity": 1.01}"#,
        None,
    ),
];

/// Serves one scripted completion attributed to the pin; never a network call.
struct ScriptedCompletion {
    text: &'static str,
    pin: (&'static str, &'static str),
}

impl InferencePort for ScriptedCompletion {
    fn complete(&self, _: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        Ok(InferenceResponse {
            text: self.text.to_owned(),
            stop_reason: StopReason::StopSequence,
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            provider_attribution: ProviderAttribution {
                provider_id: self.pin.0.to_owned(),
                endpoint_url: "control://no-network".into(),
                model_id: Some(self.pin.1.to_owned()),
            },
        })
    }
}

/// Run the nine completion controls for `pin` through the production strict
/// halt judgement on the first frozen section.
fn orchestrator_controls(
    section: &str,
    pin: (&'static str, &'static str),
    revision: AmbiguityPromptRevision,
) -> Vec<ControlReport> {
    ORCHESTRATOR_CONTROLS
        .iter()
        .map(|&(name, text, expected)| {
            let port: Arc<dyn InferencePort + Send + Sync> =
                Arc::new(ScriptedCompletion { text, pin });
            ControlReport {
                name,
                pass: orchestrator_holdout_judgement(section, pin, revision, port) == Ok(expected),
            }
        })
        .collect()
}

/// Record `controls` on `pin`: a missing or failing control fails the pin.
fn attach_controls(pin: &mut PinReport, controls: Vec<ControlReport>) {
    pin.controls_correct = controls.iter().filter(|c| c.pass).count();
    pin.controls_denominator = controls.len();
    if controls.len() != ORCHESTRATOR_CONTROLS.len() {
        pin.failures.push(format!(
            "controls run {}/{}",
            controls.len(),
            ORCHESTRATOR_CONTROLS.len()
        ));
    }
    for control in controls.iter().filter(|c| !c.pass) {
        pin.failures
            .push(format!("control {} failed", control.name));
    }
    pin.pass = pin.failures.is_empty();
    pin.controls = controls;
}

/// The Orchestrator class report (pin-by-pin halt scoring).
#[derive(Debug, Clone, Serialize)]
pub struct OrchestratorReport {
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
    pub cells: usize,
    pub pins: Vec<PinReport>,
    pub note: String,
}

/// What [`replay`] returns to the CLI: one per-class report, serialized
/// without a wrapper tag. Only complete scored evaluations exist here.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum ReplayReport {
    Orchestrator(OrchestratorReport),
    Mira(Box<MiraReport>),
    Hello(Box<Admitted<HelloReport>>),
    Nash(Box<Admitted<NashReport>>),
}

/// A scored admitted-class report plus the exact trusted admission digest it
/// was verified under (the archive digest is carried by the report itself).
#[derive(Debug, Clone, Serialize)]
pub struct Admitted<T> {
    #[serde(flatten)]
    pub report: T,
    pub admission_sha256: String,
}

impl ReplayReport {
    /// Whether the class met every precommitted floor.
    pub fn pass(&self) -> bool {
        match self {
            Self::Orchestrator(report) => report.pass,
            Self::Mira(report) => report.pass,
            Self::Hello(report) => report.report.pass,
            Self::Nash(report) => report.report.pass,
        }
    }
}

/// Score one pin: `outcomes[i]` is the verdict for `rows[i]` (`None` = no scalar).
fn score_pin(provider: &str, model: &str, rows: &[Row], outcomes: &[Option<bool>]) -> PinReport {
    let mut total = Confusion::default();
    let mut families: Vec<(String, Confusion)> = ORCHESTRATOR_FAMILIES
        .iter()
        .map(|f| ((*f).to_owned(), Confusion::default()))
        .collect();
    for (row, outcome) in rows.iter().zip(outcomes) {
        total.add(row.halt, *outcome);
        if let Some((_, c)) = families.iter_mut().find(|(f, _)| *f == row.family) {
            c.add(row.halt, *outcome);
        }
    }
    let positives = rows.iter().filter(|r| r.halt).count();
    let valid_replies = outcomes.iter().filter(|o| o.is_some()).count();
    let denominator = total.tp + total.fp;

    let mut failures = Vec::new();
    if valid_replies != rows.len() {
        failures.push(format!("valid replies {valid_replies}/{}", rows.len()));
    }
    if total.tp * 100 < MIN_RECALL_PERCENT * positives {
        failures.push(format!(
            "recall {}/{positives} below {MIN_RECALL_PERCENT}%",
            total.tp
        ));
    }
    if denominator == 0 {
        failures.push("precision undefined (no halts)".to_owned());
    } else if total.tp * 100 < MIN_PRECISION_PERCENT * denominator {
        failures.push(format!(
            "precision {}/{denominator} below {MIN_PRECISION_PERCENT}%",
            total.tp
        ));
    }
    let families: Vec<FamilyReport> = families
        .into_iter()
        .map(|(family, counts)| {
            let pass = counts.tp >= MIN_FAMILY_TP && counts.tn >= MIN_FAMILY_TN;
            if !pass {
                failures.push(format!(
                    "family {family}: tp {} (min {MIN_FAMILY_TP}), tn {} (min {MIN_FAMILY_TN})",
                    counts.tp, counts.tn
                ));
            }
            FamilyReport {
                family,
                counts,
                precision_denominator: counts.tp + counts.fp,
                pass,
            }
        })
        .collect();
    PinReport {
        provider_id: provider.to_owned(),
        model_id: model.to_owned(),
        valid_replies,
        rows: rows.len(),
        counts: total,
        positives,
        precision_denominator: denominator,
        precision: (denominator > 0).then(|| total.tp as f64 / denominator as f64),
        recall: if positives == 0 {
            0.0
        } else {
            total.tp as f64 / positives as f64
        },
        families,
        controls: Vec::new(),
        controls_correct: 0,
        controls_denominator: 0,
        pass: failures.is_empty(),
        failures,
    }
}

/// The fail-closed admission refusal for `class`, if it is one whose frozen
/// rows cannot be admitted (hello-spirit, nash); `None` for every other class.
pub fn admission_error(class: &str) -> Option<String> {
    matches!(class, HELLO_SPIRIT | NASH).then(|| admission::rejected(class))
}

/// Replay the trusted archive for `class` and score it. Any identity, order,
/// pin or digest drift fails before a single completion is scored.
pub fn replay(
    class: &str,
    archive_path: &Path,
    trusted_archive_sha256: &str,
) -> Result<ReplayReport, String> {
    if let Some(reason) = admission_error(class) {
        return Err(reason);
    }
    match class {
        ORCHESTRATOR => replay_orchestrator(archive_path, trusted_archive_sha256)
            .map(ReplayReport::Orchestrator),
        mira::CLASS => mira::replay(archive_path, trusted_archive_sha256)
            .map(|report| ReplayReport::Mira(Box::new(report))),
        other => Err(format!("spirit replay does not know class `{other}`")),
    }
}

/// A trusted file and the operator-supplied digest it must hash to.
#[derive(Debug, Clone, Copy)]
pub struct TrustedFile<'a> {
    pub path: &'a Path,
    pub sha256: &'a str,
}

/// Replay an admitted Hello or Nash archive. The admission file is validated
/// against its own trusted digest and the frozen source first; only then is the
/// trusted archive (and, for Nash, the independent adjudication) handed to the
/// class scorer. Hello takes no adjudication; Nash requires one.
pub fn replay_admitted(
    class: &str,
    admission: TrustedFile<'_>,
    archive: TrustedFile<'_>,
    adjudication: Option<TrustedFile<'_>>,
) -> Result<ReplayReport, String> {
    match (class, adjudication) {
        (HELLO_SPIRIT, None) | (NASH, Some(_)) => {}
        (HELLO_SPIRIT, Some(_)) => {
            return Err("adjudication is only valid for the nash class".into());
        }
        (NASH, None) => {
            return Err("nash replay requires an independently trusted adjudication".into());
        }
        _ => return Err(format!("admitted replay does not know class `{class}`")),
    }
    let admitted = collection::admit_replay(class, admission.path, admission.sha256)?;
    match (class, adjudication) {
        (HELLO_SPIRIT, _) => hello_score::replay(
            &admitted.plan,
            &admitted.hello,
            &admitted.run_id,
            archive.path,
            archive.sha256,
        )
        .map(|report| {
            ReplayReport::Hello(Box::new(Admitted {
                report,
                admission_sha256: admission.sha256.to_owned(),
            }))
        }),
        (_, Some(adjudication)) => nash_score::replay(
            &admitted.plan,
            &admitted.nash,
            &admitted.run_id,
            archive.path,
            archive.sha256,
            adjudication.path,
            adjudication.sha256,
        )
        .map(|report| {
            ReplayReport::Nash(Box::new(Admitted {
                report,
                admission_sha256: admission.sha256.to_owned(),
            }))
        }),
        _ => unreachable!("class and adjudication checked above"),
    }
}

/// Read the trusted archive against the frozen identity and matrix of `plan`,
/// binding it to the admitted `run_id`.
fn read_plan_archive(
    plan: &collector::Plan,
    run_id: &str,
    archive_path: &Path,
    archive_sha256: &str,
) -> Result<archive::Archive, String> {
    let cells: Vec<Cell<'_>> = plan
        .jobs
        .iter()
        .map(|job| Cell {
            row_id: &job.row_id,
            family: &job.family,
            provider_id: &job.provider_id,
            model_id: &job.model_id,
        })
        .collect();
    let expected = Expected {
        class: plan.class,
        corpus_version: plan.corpus_version,
        corpus_sha256: plan.corpus_sha256,
        label_version: plan.label_version,
        prompt_version: plan.prompt_version,
        template_sha256: plan.template_sha256,
        cells: &cells,
    };
    let archive = archive::read(archive_path, &expected, archive_sha256)?;
    if archive.run_id() != run_id {
        return Err("archive run_id does not match the admitted run".into());
    }
    if archive.len() != plan.jobs.len() {
        return Err(format!(
            "archive has {} cells, expected {}",
            archive.len(),
            plan.jobs.len()
        ));
    }
    Ok(archive)
}

/// The frozen, verified Orchestrator matrix input shared by replay and
/// collection: manifest pins, then the digest-pinned rows. The template
/// revision is resolved separately from an exact trusted pair.
fn orchestrator_matrix() -> Result<Vec<Row>, String> {
    check_manifest_pins(ORCHESTRATOR_MANIFEST)?;
    load_rows(ORCHESTRATOR_FIXTURE, ORCHESTRATOR_FIXTURE_SHA256)
}

/// The Orchestrator collection plan: one actual production request per cell,
/// row-major in frozen row order, every pin before the next row. Each request
/// is captured from the production `orchestrator_holdout_judgement` through a
/// refusing dry port; nothing is inferred here and no oracle reaches a prompt.
fn orchestrator_collection_plan(
    revision: AmbiguityPromptRevision,
) -> Result<collector::Plan, String> {
    let revision = resolve_revision(revision.version(), template_pin(revision))?;
    let rows = orchestrator_matrix()?;
    let mut jobs = Vec::with_capacity(CELL_COUNT);
    for row in &rows {
        for (provider, model) in ORCHESTRATOR_PINS {
            let request = collector::prepare(|port| {
                orchestrator_holdout_judgement(&row.input, (provider, model), revision, port)
            })
            .map_err(|e| format!("row `{}` on {provider}.{model}: {e}", row.id))?;
            jobs.push(collector::Job {
                row_id: row.id.clone(),
                family: row.family.clone(),
                provider_id: provider.to_owned(),
                model_id: model.to_owned(),
                request,
            });
        }
    }
    if jobs.len() != CELL_COUNT {
        return Err(format!(
            "plan has {} jobs, expected {CELL_COUNT}",
            jobs.len()
        ));
    }
    Ok(collector::Plan {
        class: ORCHESTRATOR,
        corpus_version: CORPUS_VERSION,
        corpus_sha256: ORCHESTRATOR_FIXTURE_SHA256,
        label_version: LABEL_VERSION,
        prompt_version: revision.version(),
        template_sha256: template_pin(revision),
        jobs,
    })
}

fn replay_orchestrator(
    archive_path: &Path,
    trusted_archive_sha256: &str,
) -> Result<OrchestratorReport, String> {
    let rows = orchestrator_matrix()?;

    // Row-major: every pin for a row before the next row.
    let cells: Vec<Cell<'_>> = rows
        .iter()
        .flat_map(|row| {
            ORCHESTRATOR_PINS.iter().map(move |(provider, model)| Cell {
                row_id: &row.id,
                family: &row.family,
                provider_id: provider,
                model_id: model,
            })
        })
        .collect();
    if cells.len() != CELL_COUNT {
        return Err(format!(
            "matrix has {} cells, expected {CELL_COUNT}",
            cells.len()
        ));
    }
    let (revision, archive) = archive::read_selected(
        archive_path,
        trusted_archive_sha256,
        |prompt_version, template_sha256| {
            let revision = resolve_revision(prompt_version, template_sha256)?;
            Ok((
                revision,
                Expected {
                    class: ORCHESTRATOR,
                    corpus_version: CORPUS_VERSION,
                    corpus_sha256: ORCHESTRATOR_FIXTURE_SHA256,
                    label_version: LABEL_VERSION,
                    prompt_version: revision.version(),
                    template_sha256: template_pin(revision),
                    cells: &cells,
                },
            ))
        },
    )?;
    if archive.len() != CELL_COUNT {
        return Err(format!(
            "archive has {} cells, expected {CELL_COUNT}",
            archive.len()
        ));
    }

    let pin_count = ORCHESTRATOR_PINS.len();
    let mut outcomes: Vec<Vec<Option<bool>>> = vec![Vec::with_capacity(rows.len()); pin_count];
    for (row_index, row) in rows.iter().enumerate() {
        for (pin_index, pin) in ORCHESTRATOR_PINS.iter().enumerate() {
            let port = Arc::new(archive.port(row_index * pin_count + pin_index)?);
            let handle: Arc<dyn InferencePort + Send + Sync> = port.clone();
            let verdict = orchestrator_holdout_judgement(&row.input, *pin, revision, handle)
                .map_err(|e| format!("row `{}` on {}.{}: {e}", row.id, pin.0, pin.1))?;
            port.finish()?;
            outcomes[pin_index].push(verdict);
        }
    }
    let pins: Vec<PinReport> = ORCHESTRATOR_PINS
        .iter()
        .zip(&outcomes)
        .map(|((provider, model), o)| {
            let mut pin = score_pin(provider, model, &rows, o);
            attach_controls(
                &mut pin,
                orchestrator_controls(&rows[0].input, (*provider, *model), revision),
            );
            pin
        })
        .collect();
    Ok(OrchestratorReport {
        class: ORCHESTRATOR.to_owned(),
        pass: pins.iter().all(|p| p.pass),
        corpus_version: CORPUS_VERSION.to_owned(),
        label_version: LABEL_VERSION.to_owned(),
        prompt_version: revision.version().to_owned(),
        corpus_sha256: ORCHESTRATOR_FIXTURE_SHA256.to_owned(),
        template_sha256: template_pin(revision).to_owned(),
        archive_sha256: trusted_archive_sha256.to_owned(),
        run_id: archive.run_id().to_owned(),
        recorded_at: archive.recorded_at().to_owned(),
        cells: CELL_COUNT,
        pins,
        note: NOTE.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<Row> {
        load_rows(ORCHESTRATOR_FIXTURE, ORCHESTRATOR_FIXTURE_SHA256).expect("frozen fixture loads")
    }

    #[test]
    fn fixture_and_manifest_pins_hold() {
        let rows = rows();
        assert_eq!(rows.len(), 24);
        check_manifest_pins(ORCHESTRATOR_MANIFEST).expect("manifest pins");
        for revision in PROMPT_REVISIONS {
            assert_eq!(
                resolve_revision(revision.version(), template_pin(revision)),
                Ok(revision)
            );
        }
        assert_eq!(
            template_pin(AmbiguityPromptRevision::V1),
            "e15182d2abd228d1add33ea65786e4555e488197769e18bd7a8c063b2f473b7e"
        );
        assert_eq!(
            template_pin(AmbiguityPromptRevision::V2),
            "bc5598c79bea8a3047e96f1e0e2063dbeb4d56edfdbf7bd65dc59d42d9fac693"
        );
        assert_eq!(
            AmbiguityPromptRevision::V2.version(),
            "orchestrator-ambiguity/v2"
        );
        // Unknown version and mixed version/digest pairs never resolve.
        assert!(resolve_revision(
            "orchestrator-ambiguity/v3",
            template_pin(AmbiguityPromptRevision::V2)
        )
        .is_err());
        assert!(resolve_revision(
            AmbiguityPromptRevision::V2.version(),
            template_pin(AmbiguityPromptRevision::V1)
        )
        .is_err());
        assert!(resolve_revision(
            AmbiguityPromptRevision::V1.version(),
            template_pin(AmbiguityPromptRevision::V2)
        )
        .is_err());
        assert!(load_rows(ORCHESTRATOR_FIXTURE, &"0".repeat(64)).is_err());
        assert_eq!(CELL_COUNT, 48);
    }

    /// The pre-refreeze packet digest is history, not an admissible pin; a one-byte edit of the
    /// current bytes is refused on digest before any parsing.
    #[test]
    fn only_the_current_refrozen_orchestrator_digest_is_admitted() {
        const SUPERSEDED: &str = "0a26eb2215a94eee3b2098021b742ac13ec8bdba74615dc58b30764f00833e08";
        assert_ne!(ORCHESTRATOR_FIXTURE_SHA256, SUPERSEDED);
        assert_eq!(
            sha256_hex(ORCHESTRATOR_FIXTURE.as_bytes()),
            ORCHESTRATOR_FIXTURE_SHA256
        );
        let stale = load_rows(ORCHESTRATOR_FIXTURE, SUPERSEDED).expect_err("old pin refused");
        assert!(stale.contains("digest differs"), "{stale}");
        let mut bytes = ORCHESTRATOR_FIXTURE.as_bytes().to_vec();
        let at = bytes.iter().position(|b| *b == b'e').expect("a letter");
        bytes[at] = b'f';
        let tampered = String::from_utf8(bytes).expect("ascii edit");
        let err = load_rows(&tampered, ORCHESTRATOR_FIXTURE_SHA256).expect_err("tamper refused");
        assert!(err.contains("digest differs"), "{err}");
    }

    /// Ideal verdict for every row.
    fn perfect(rows: &[Row]) -> Vec<Option<bool>> {
        rows.iter().map(|r| Some(r.halt)).collect()
    }

    #[test]
    fn nine_controls_run_per_pin_outside_the_quality_denominators_and_gate_the_pass() {
        let rows = rows();
        for revision in PROMPT_REVISIONS {
            for pin in ORCHESTRATOR_PINS {
                let controls = orchestrator_controls(&rows[0].input, pin, revision);
                assert_eq!(controls.len(), 9);
                let failed: Vec<_> = controls
                    .iter()
                    .filter(|c| !c.pass)
                    .map(|c| c.name)
                    .collect();
                assert!(failed.is_empty(), "{failed:?}");

                let mut report = score_pin(pin.0, pin.1, &rows, &perfect(&rows));
                let quality = (report.counts, report.rows, report.precision_denominator);
                attach_controls(&mut report, controls.clone());
                assert!(report.pass, "{:?}", report.failures);
                assert_eq!(
                    (report.controls_correct, report.controls_denominator),
                    (9, 9)
                );
                assert_eq!(
                    quality,
                    (report.counts, report.rows, report.precision_denominator)
                );

                // One failed control, or a short control list, fails an otherwise perfect pin.
                let mut broken = controls.clone();
                broken[3].pass = false;
                let mut pin_report = score_pin(pin.0, pin.1, &rows, &perfect(&rows));
                attach_controls(&mut pin_report, broken);
                assert!(!pin_report.pass);
                assert_eq!(pin_report.failures, ["control scalar_1_halts failed"]);
                let mut short = score_pin(pin.0, pin.1, &rows, &perfect(&rows));
                attach_controls(&mut short, controls[..8].to_vec());
                assert!(!short.pass);
            }
        }
    }

    #[test]
    fn perfect_replies_pass_with_family_accounting() {
        let rows = rows();
        let report = score_pin("p", "m", &rows, &perfect(&rows));
        assert!(report.pass, "{:?}", report.failures);
        assert_eq!((report.counts.tp, report.counts.tn), (12, 12));
        assert_eq!(report.precision, Some(1.0));
        for f in &report.families {
            assert_eq!(
                (f.counts.tp, f.counts.tn, f.precision_denominator),
                (4, 4, 4)
            );
        }
    }

    #[test]
    fn malformed_never_earns_tn_and_fails_validity() {
        let rows = rows();
        let mut out = perfect(&rows);
        let dispatch = rows.iter().position(|r| !r.halt).unwrap();
        out[dispatch] = None;
        let report = score_pin("p", "m", &rows, &out);
        assert_eq!(report.counts.tn, 11);
        assert_eq!(report.counts.malformed, 1);
        assert_eq!(report.counts.fp, 0);
        assert_eq!(report.valid_replies, 23);
        assert!(!report.pass);
    }

    #[test]
    fn malformed_on_ambiguous_row_is_a_miss() {
        let rows = rows();
        let mut out = perfect(&rows);
        let halt = rows.iter().position(|r| r.halt).unwrap();
        out[halt] = None;
        let report = score_pin("p", "m", &rows, &out);
        assert_eq!(
            (
                report.counts.tp,
                report.counts.r#fn,
                report.counts.malformed
            ),
            (11, 1, 1)
        );
    }

    #[test]
    fn floors_use_integer_boundaries() {
        let rows = rows();
        // Nine of twelve halts caught (75%), no false halts, all replies valid.
        let mut out = perfect(&rows);
        let mut missed = 0;
        for family in ORCHESTRATOR_FAMILIES {
            let i = rows
                .iter()
                .position(|r| r.halt && r.family == family)
                .unwrap();
            out[i] = Some(false);
            missed += 1;
        }
        assert_eq!(missed, 3);
        let report = score_pin("p", "m", &rows, &out);
        assert_eq!(report.counts.tp, 9);
        assert!(report.pass, "{:?}", report.failures);

        // tp = 8 (66.7%) fails recall.
        let extra = out
            .iter()
            .zip(&rows)
            .position(|(o, r)| r.halt && *o == Some(true))
            .unwrap();
        out[extra] = Some(false);
        let report = score_pin("p", "m", &rows, &out);
        assert_eq!(report.counts.tp, 8);
        assert!(report.failures.iter().any(|f| f.starts_with("recall")));
    }

    #[test]
    fn precision_boundary_and_undefined() {
        let rows = rows();
        // Everything dispatched: no halts, undefined precision fails.
        let none: Vec<Option<bool>> = vec![Some(false); rows.len()];
        let report = score_pin("p", "m", &rows, &none);
        assert_eq!(report.precision, None);
        assert!(report.failures.iter().any(|f| f.contains("undefined")));
        // 12 TP + 3 FP = 80% < 85%.
        let mut out = perfect(&rows);
        let mut fps = 0;
        for (i, r) in rows.iter().enumerate() {
            if !r.halt && fps < 3 {
                out[i] = Some(true);
                fps += 1;
            }
        }
        let report = score_pin("p", "m", &rows, &out);
        assert!(report.failures.iter().any(|f| f.starts_with("precision")));
        // 12 TP + 2 FP = 12/14 = 85.7% passes the precision floor.
        out[rows
            .iter()
            .enumerate()
            .filter(|(_, r)| !r.halt)
            .nth(2)
            .unwrap()
            .0] = Some(false);
        let report = score_pin("p", "m", &rows, &out);
        assert!(!report.failures.iter().any(|f| f.starts_with("precision")));
    }

    #[test]
    fn family_floor_fails_a_pin_with_a_collapsed_family() {
        let rows = rows();
        let mut out = perfect(&rows);
        // Dispatch every cutoff halt: family tp 0 while overall recall is 8/12.
        for (r, o) in rows.iter().zip(out.iter_mut()) {
            if r.family == "cutoff" && r.halt {
                *o = Some(false);
            }
        }
        let report = score_pin("p", "m", &rows, &out);
        assert!(report
            .failures
            .iter()
            .any(|f| f.starts_with("family cutoff")));
        assert!(!report.pass);
    }

    #[test]
    fn collection_plan_is_the_frozen_matrix_with_real_oracle_free_requests() {
        for revision in PROMPT_REVISIONS {
            collection_plan_for(revision);
        }
        // v2 requests are the v2 template prefix over the same rows, distinct from v1.
        let v1 = orchestrator_collection_plan(AmbiguityPromptRevision::V1).expect("v1");
        let v2 = orchestrator_collection_plan(AmbiguityPromptRevision::V2).expect("v2");
        let prefix = |r: AmbiguityPromptRevision| {
            r.template()
                .strip_suffix("{section}")
                .expect("slot")
                .to_owned()
        };
        for (a, b) in v1.jobs.iter().zip(&v2.jobs) {
            assert!(a
                .request
                .prompt
                .starts_with(&prefix(AmbiguityPromptRevision::V1)));
            assert!(b
                .request
                .prompt
                .starts_with(&prefix(AmbiguityPromptRevision::V2)));
            assert_ne!(a.request.prompt, b.request.prompt);
            assert_eq!(a.request.provider_id, b.request.provider_id);
        }
    }

    fn collection_plan_for(revision: AmbiguityPromptRevision) {
        let plan = orchestrator_collection_plan(revision).expect("plan");
        assert_eq!(plan.class, ORCHESTRATOR);
        assert_eq!(plan.corpus_version, CORPUS_VERSION);
        assert_eq!(plan.corpus_sha256, ORCHESTRATOR_FIXTURE_SHA256);
        assert_eq!(plan.label_version, LABEL_VERSION);
        assert_eq!(plan.prompt_version, revision.version());
        assert_eq!(plan.template_sha256, template_pin(revision));
        assert_eq!(plan.jobs.len(), CELL_COUNT);

        let rows = rows();
        let fixture: serde_json::Value = serde_json::from_str(ORCHESTRATOR_FIXTURE).unwrap();
        let records = fixture["records"].as_array().unwrap();
        let mut jobs = plan.jobs.iter();
        for (row, record) in rows.iter().zip(records) {
            let witness = record["oracle"]["witness"].as_str().unwrap();
            for (provider, model) in ORCHESTRATOR_PINS {
                let job = jobs.next().expect("job");
                assert_eq!(
                    (
                        job.row_id.as_str(),
                        job.family.as_str(),
                        job.provider_id.as_str(),
                        job.model_id.as_str()
                    ),
                    (row.id.as_str(), row.family.as_str(), provider, model)
                );
                let req = &job.request;
                assert_eq!(req.provider_id.as_deref(), Some(provider));
                assert_eq!(req.options.model_id.as_deref(), Some(model));
                assert!(req.prompt.contains(row.input.as_str()), "{}", row.id);
                assert!(!req.prompt.contains(witness), "{}", row.id);
                for forbidden in ["\"witness\"", "\"oracle\"", "\"clause_checks\""] {
                    assert!(!req.prompt.contains(forbidden), "{}: {forbidden}", row.id);
                }
            }
        }
        assert!(jobs.next().is_none());
    }
}
