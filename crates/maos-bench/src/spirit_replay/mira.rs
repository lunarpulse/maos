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

use super::archive::{self, Archive, Cell, Expected};
use super::collector;
use super::ControlReport;

pub(super) const CLASS: &str = "mira";

/// The Mira manifest whose declared pin the matrix must equal.
const MANIFEST: &str = include_str!("../../../../spirits/mira/manifest.toml");

/// The exact manifest pin.
const PIN: (&str, &str) = ("anthropic", "claude-haiku-5-5");

const ROW_COUNT: usize = 14;

/// SHA-256 of the staged `tests/fixtures/spirit-eval-28-4/mira-v2.json` bytes: the single
/// place the v2 packet pin lives.
const HOLDOUT_V2_SHA256: &str = "98d68f6597c7e361642d3aa868a83a3a19bcde3c691fc2c3108d40601b81de15";

/// One frozen holdout packet: exact staged bytes, their digest pin, the ordered
/// row ids and the typed abstention each abstain row must produce.
struct Packet {
    corpus_version: &'static str,
    label_version: &'static str,
    fixture: &'static str,
    sha256: &'static str,
    row_ids: [&'static str; ROW_COUNT],
    /// `(row id, reason, field)`.
    abstentions: [(&'static str, &'static str, &'static str); 2],
}

/// The historical `signal-v1` packet. Replay of its retained archive only: a
/// new collection on it is refused ([`collection_plan_for`]).
static HISTORICAL_PACKET: Packet = Packet {
    corpus_version: "spirit-eval-28-4-mira-holdout-v1",
    label_version: "oracle-witness-v1",
    fixture: include_str!("../../../../tests/fixtures/spirit-eval-28-4/mira.json"),
    sha256: "67520620ec30783e00d0274cd9d555bf98700d9c272047b83aefbdced30ee1ab",
    row_ids: [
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
    ],
    abstentions: [
        ("thistle-quay/sieve", "missing", "baseline"),
        ("thistle-quay/ferry", "conflict", "observed"),
    ],
};

/// The fresh `signal-v2` holdout packet: the one packet a new Mira collection
/// captures and the one its replay scores for the v2 template.
static HOLDOUT_V2_PACKET: Packet = Packet {
    corpus_version: "spirit-eval-28-4-mira-holdout-v2",
    label_version: "oracle-witness-v1",
    fixture: include_str!("../../../../tests/fixtures/spirit-eval-28-4/mira-v2.json"),
    sha256: HOLDOUT_V2_SHA256,
    row_ids: [
        "ridge-pump",
        "ridge-spool",
        "ridge-freezer",
        "ridge-lathe",
        "ridge-vat",
        "ridge-well",
        "ridge-crock",
        "ridge-moth",
        "ridge-tank",
        "ridge-cellar",
        "ridge-hull",
        "ridge-mash",
        "ridge-valve",
        "ridge-mast",
    ],
    abstentions: [
        ("ridge-valve", "missing", "baseline"),
        ("ridge-mast", "conflict", "observed"),
    ],
};

/// A closed set of compiled Mira prompt revisions. No archive can name an
/// arbitrary template: each revision is one audited, compiled-in text bound to
/// one packet. V2 is the production prompt; V1 is the historical replay pair.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Revision {
    V1,
    V2,
}

impl Revision {
    const fn version(self) -> &'static str {
        match self {
            Self::V1 => ::mira::SIGNAL_PROMPT_V1_VERSION,
            Self::V2 => ::mira::SIGNAL_PROMPT_VERSION,
        }
    }

    /// The exact compiled instruction prefix.
    const fn prompt(self) -> &'static str {
        match self {
            Self::V1 => ::mira::SIGNAL_PROMPT_V1,
            Self::V2 => ::mira::SIGNAL_PROMPT,
        }
    }

    /// The packet this revision's archives and requests are bound to.
    const fn packet(self) -> &'static Packet {
        match self {
            Self::V1 => &HISTORICAL_PACKET,
            Self::V2 => &HOLDOUT_V2_PACKET,
        }
    }

    /// SHA-256 of the revision's prompt bytes (`prompts/signal-v1.txt`, `prompts/signal-v2.txt`).
    const fn template_pin(self) -> &'static str {
        match self {
            Self::V1 => "19187eaf7eb586005a07a1be72463ab6b92e0b2c4ade811184dcb91a5e91b866",
            Self::V2 => "4b34e1073478eaa7ff4a405808b20f063e6682c2dbd43f5011eda18552c31bfb",
        }
    }
}

const REVISIONS: [Revision; 2] = [Revision::V1, Revision::V2];

/// The only revision a new collection may capture.
const COLLECTION_REVISION: Revision = Revision::V2;

/// Resolve the exact `(prompt_version, template_sha256)` pair to one compiled
/// revision. An unknown version, a digest belonging to another revision, or a
/// compiled template that no longer hashes to its pin is refused.
fn resolve_revision(prompt_version: &str, template_sha256: &str) -> Result<Revision, String> {
    let revision = REVISIONS
        .into_iter()
        .find(|r| r.version() == prompt_version)
        .ok_or("mira signal prompt_version is not a compiled revision")?;
    let pin = revision.template_pin();
    if template_sha256 != pin {
        return Err("mira signal template_sha256 does not belong to its prompt_version".into());
    }
    if sha256_hex(revision.prompt().as_bytes()) != pin {
        return Err("mira signal template differs from the frozen pin".into());
    }
    Ok(revision)
}

/// The production extraction entry point under `revision`'s compiled prefix.
fn extract(
    revision: Revision,
    input: &str,
    port: Option<&dyn InferencePort>,
) -> Result<Extraction, ::mira::TaskError> {
    ::mira::extract_signal_with_prompt(revision.prompt(), input, port)
}

/// Answerable families, in first-appearance order.
const FAMILIES: [&str; 3] = ["rise", "fall", "flat"];
const ABSTAIN_FAMILY: &str = "abstain";
const ROWS_PER_FAMILY: usize = 4;
const ANSWERABLE_ROWS: usize = FAMILIES.len() * ROWS_PER_FAMILY;
const FIELDS_PER_ROW: usize = 6;
const TUNING_ROWS: usize = 4;
/// MC01-MC05, required in full alongside the quality floors.
const CONTROL_COUNT: usize = 5;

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
fn load_rows(packet: &Packet, bytes: &str, sha256: &str) -> Result<Vec<Row>, String> {
    if sha256_hex(bytes.as_bytes()) != sha256 {
        return Err("mira fixture digest differs from the frozen pin".into());
    }
    let fixture: RawFixture =
        serde_json::from_str(bytes).map_err(|e| format!("mira fixture: {e}"))?;
    if fixture.records.len() != packet.row_ids.len() {
        return Err(format!(
            "mira fixture has {} rows, expected {}",
            fixture.records.len(),
            packet.row_ids.len()
        ));
    }
    if fixture.tuning.len() != TUNING_ROWS
        || fixture
            .tuning
            .iter()
            .any(|t| packet.row_ids.contains(&t.id.as_str()))
    {
        return Err("mira tuning controls are not 4 rows disjoint from the holdout".into());
    }
    let mut rows = Vec::with_capacity(packet.row_ids.len());
    for (record, want) in fixture.records.into_iter().zip(packet.row_ids) {
        if record.id != want {
            return Err(format!(
                "mira row order drift: `{}` where `{want}`",
                record.id
            ));
        }
        let label = match (record.oracle, record.family.as_str()) {
            (RawOracle::Extract { signal }, f) if FAMILIES.contains(&f) => Label::Answer(signal),
            (RawOracle::Refuse {}, ABSTAIN_FAMILY) => {
                let (_, reason, field) = packet
                    .abstentions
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
    if rows.iter().filter(|r| r.family == ABSTAIN_FAMILY).count() != packet.abstentions.len() {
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
    /// What the provider applied, as the archive states it.
    pub applied: String,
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

/// The frozen, verified Mira matrix input for one revision, shared by replay and
/// collection: template pin, manifest pin, then the digest-pinned rows.
fn matrix(revision: Revision) -> Result<Vec<Row>, String> {
    if sha256_hex(revision.prompt().as_bytes()) != revision.template_pin() {
        return Err("mira signal template differs from the frozen pin".into());
    }
    check_manifest_pin(MANIFEST)?;
    let packet = revision.packet();
    load_rows(packet, packet.fixture, packet.sha256)
}

/// The refusal for a new collection on a historical revision.
fn historical_packet_refusal(revision: Revision) -> String {
    format!(
        "mira packet `{}` with prompt `{}` is historical replay-only evidence; a new collection \
         must capture packet `{}` with prompt `{}`",
        revision.packet().corpus_version,
        revision.version(),
        COLLECTION_REVISION.packet().corpus_version,
        COLLECTION_REVISION.version(),
    )
}

/// The Mira plan for any compiled revision on its own packet: one actual
/// `mira` extraction request per frozen row (all 14, in fixture order),
/// captured through a refusing dry port behind the same manifest pin the
/// replayer binds. Nothing is inferred here and the oracle and tuning controls
/// never reach a prompt.
fn plan_for(revision: Revision) -> Result<collector::Plan, String> {
    let packet = revision.packet();
    let rows = matrix(revision)?;
    let mut jobs = Vec::with_capacity(ROW_COUNT);
    for row in &rows {
        let request = collector::prepare(|port| {
            let pinned = PinnedPort {
                inner: &*port,
                provider: PIN.0,
                model: PIN.1,
            };
            extract(revision, &row.input, Some(&pinned as &dyn InferencePort))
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
    if jobs.len() != ROW_COUNT {
        return Err(format!(
            "plan has {} jobs, expected {ROW_COUNT}",
            jobs.len()
        ));
    }
    Ok(collector::Plan {
        class: CLASS,
        corpus_version: packet.corpus_version,
        corpus_sha256: packet.sha256,
        label_version: packet.label_version,
        prompt_version: revision.version(),
        template_sha256: revision.template_pin(),
        jobs,
    })
}

/// The plan for `revision` as a new collection: only the current revision is
/// collectable; a historical one is refused with a typed reason and stays
/// replayable only.
fn collection_plan_for(revision: Revision) -> Result<collector::Plan, String> {
    if revision != COLLECTION_REVISION {
        return Err(historical_packet_refusal(revision));
    }
    plan_for(revision)
}

/// The Mira collection plan: the current (`signal-v2`) revision on its fresh packet.
pub(super) fn collection_plan() -> Result<collector::Plan, String> {
    collection_plan_for(COLLECTION_REVISION)
}

/// Replay the trusted archive through the Mira extraction entry point and score
/// it. The archive's own `(prompt_version, template_sha256)` selects the
/// compiled revision and its packet; any identity, order, pin or digest drift
/// fails before a completion is scored.
pub(super) fn replay(
    archive_path: &Path,
    trusted_archive_sha256: &str,
) -> Result<MiraReport, String> {
    let rows_slot: std::cell::OnceCell<Vec<Row>> = std::cell::OnceCell::new();
    let cells_slot: std::cell::OnceCell<Vec<Cell<'_>>> = std::cell::OnceCell::new();
    let (revision, archive) = archive::read_selected(
        archive_path,
        trusted_archive_sha256,
        |prompt_version, template_sha256| {
            let revision = resolve_revision(prompt_version, template_sha256)?;
            let packet = revision.packet();
            let _ = rows_slot.set(matrix(revision)?);
            let rows = rows_slot.get().expect("just set");
            let _ = cells_slot.set(
                rows.iter()
                    .map(|row| Cell {
                        row_id: &row.id,
                        family: &row.family,
                        provider_id: PIN.0,
                        model_id: PIN.1,
                    })
                    .collect(),
            );
            Ok((
                revision,
                Expected {
                    class: CLASS,
                    corpus_version: packet.corpus_version,
                    corpus_sha256: packet.sha256,
                    label_version: packet.label_version,
                    prompt_version: revision.version(),
                    template_sha256: revision.template_pin(),
                    cells: cells_slot.get().expect("just set"),
                },
            ))
        },
    )?;
    let rows = rows_slot.get().expect("selected before reading");
    score_archive(revision, rows, &archive, trusted_archive_sha256)
}

/// Score every row of a verified archive and build the class report.
fn score_archive(
    revision: Revision,
    rows: &[Row],
    archive: &Archive,
    trusted_archive_sha256: &str,
) -> Result<MiraReport, String> {
    let packet = revision.packet();
    if archive.len() != ROW_COUNT {
        return Err(format!(
            "archive has {} cells, expected {ROW_COUNT}",
            archive.len()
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
        let result = extract(revision, &row.input, Some(&pinned as &dyn InferencePort));
        // A request that drifted from the recorded bytes, or a cell never
        // consumed, is an archive failure, not a scored miss.
        cell.finish()
            .map_err(|e| format!("row `{}`: {e}", row.id))?;
        outcomes.push(disposition_of(result));
    }
    let mut scored = score(rows, &outcomes);
    let controls = controls();
    let controls_correct = controls.iter().filter(|c| c.pass).count();
    fold_controls(&mut scored.failures, &controls);
    Ok(MiraReport {
        class: CLASS.to_owned(),
        pass: scored.failures.is_empty(),
        corpus_version: packet.corpus_version.to_owned(),
        label_version: packet.label_version.to_owned(),
        prompt_version: revision.version().to_owned(),
        corpus_sha256: packet.sha256.to_owned(),
        template_sha256: revision.template_pin().to_owned(),
        archive_sha256: trusted_archive_sha256.to_owned(),
        run_id: archive.run_id().to_owned(),
        recorded_at: archive.recorded_at().to_owned(),
        applied: archive.applied().label(),
        provider_id: PIN.0.to_owned(),
        model_id: PIN.1.to_owned(),
        cells: ROW_COUNT,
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

    fn rows_of(revision: Revision) -> Vec<Row> {
        let packet = revision.packet();
        load_rows(packet, packet.fixture, packet.sha256).expect("frozen fixture loads")
    }

    /// The current (v2) rows.
    fn rows() -> Vec<Row> {
        rows_of(COLLECTION_REVISION)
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
        check_manifest_pin(MANIFEST).expect("manifest pin");
        for revision in REVISIONS {
            let packet = revision.packet();
            let rows = rows_of(revision);
            assert_eq!(rows.len(), 14);
            assert_eq!(
                sha256_hex(revision.prompt().as_bytes()),
                revision.template_pin()
            );
            assert_eq!(
                resolve_revision(revision.version(), revision.template_pin()),
                Ok(revision)
            );
            assert!(load_rows(packet, packet.fixture, &"0".repeat(64)).is_err());
            assert_eq!(
                rows.iter().filter(|r| r.family == ABSTAIN_FAMILY).count(),
                2
            );
        }
        assert_eq!(Revision::V1.version(), "signal-v1");
        assert_eq!(Revision::V2.version(), "signal-v2");
        assert_eq!(::mira::SIGNAL_PROMPT_VERSION, "signal-v2");
        assert_eq!(::mira::SIGNAL_PROMPT_V1_VERSION, "signal-v1");
        assert_eq!(
            Revision::V1.template_pin(),
            "19187eaf7eb586005a07a1be72463ab6b92e0b2c4ade811184dcb91a5e91b866"
        );
        assert_eq!(
            Revision::V2.template_pin(),
            "4b34e1073478eaa7ff4a405808b20f063e6682c2dbd43f5011eda18552c31bfb"
        );
        // V2 is the production pair (same bytes, no second copy); V1 is the historical pair.
        assert_eq!(Revision::V1.prompt(), ::mira::SIGNAL_PROMPT_V1);
        assert_eq!(Revision::V2.prompt(), ::mira::SIGNAL_PROMPT);
        assert_eq!(Revision::V2.version(), ::mira::SIGNAL_PROMPT_VERSION);
        assert_ne!(Revision::V1.prompt(), Revision::V2.prompt());
        assert_eq!(COLLECTION_REVISION, Revision::V2);
        assert_eq!(
            Revision::V2.packet().corpus_version,
            "spirit-eval-28-4-mira-holdout-v2"
        );
        // The typed abstentions of the v2 packet.
        let rows = rows();
        for (id, reason, field) in [
            ("ridge-valve", "missing", "baseline"),
            ("ridge-mast", "conflict", "observed"),
        ] {
            let i = index_of(&rows, id);
            assert!(matches!(
                &rows[i].label,
                Label::Abstain { reason: r, field: f } if *r == reason && *f == field
            ));
        }
    }

    #[test]
    fn unknown_wrong_or_mixed_revisions_never_resolve() {
        let (v1, v2) = (Revision::V1, Revision::V2);
        assert!(resolve_revision("signal-v3", v2.template_pin()).is_err());
        assert!(resolve_revision(v2.version(), v1.template_pin()).is_err());
        assert!(resolve_revision(v1.version(), v2.template_pin()).is_err());
        assert!(resolve_revision(v2.version(), &"0".repeat(64)).is_err());
    }

    #[test]
    fn only_the_pinned_digest_of_each_packet_is_admitted() {
        const SUPERSEDED: &str = "c7978fcf8a223222afd5b9577a61d777b61e68b686d32437c991fce91ebd0ce4";
        for revision in REVISIONS {
            let packet = revision.packet();
            assert_ne!(packet.sha256, SUPERSEDED);
            assert_eq!(sha256_hex(packet.fixture.as_bytes()), packet.sha256);
            let stale = load_rows(packet, packet.fixture, SUPERSEDED).expect_err("old pin refused");
            assert!(stale.contains("digest differs"), "{stale}");
            let mut bytes = packet.fixture.as_bytes().to_vec();
            let at = bytes.iter().position(|b| *b == b'e').expect("a letter");
            bytes[at] = b'f';
            let tampered = String::from_utf8(bytes).expect("ascii edit");
            let err = load_rows(packet, &tampered, packet.sha256).expect_err("tamper refused");
            assert!(err.contains("digest differs"), "{err}");
        }
        // One packet's bytes never pass under the other's pin.
        let (v1, v2) = (Revision::V1.packet(), Revision::V2.packet());
        assert!(load_rows(v2, v1.fixture, v1.sha256).is_err());
        assert!(load_rows(v1, v2.fixture, v2.sha256).is_err());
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
        let i = index_of(&rows, "ridge-pump");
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
        let sieve = index_of(&rows, "ridge-valve");
        let ferry = index_of(&rows, "ridge-mast");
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
        let mut reply = match &row.label {
            Label::Answer(s) => json!({
                "subject": s.subject, "metric": s.metric, "observed": s.observed,
                "baseline": s.baseline, "detail": s.detail, "source_log_ref": s.source_log_ref,
            }),
            Label::Abstain { reason, field } => {
                json!({"abstain": {"reason": reason, "field": field}})
            }
        };
        reply.sort_all_objects();
        reply.to_string()
    }

    /// Record a synthetic archive for the frozen matrix with `reply(row)` as each completion,
    /// then replay it. The request bytes come from the real extraction entry point.
    fn run_archive(reply: impl Fn(&Row) -> String) -> Result<MiraReport, String> {
        run_archive_for(COLLECTION_REVISION, COLLECTION_REVISION, reply)
    }

    /// An archive whose requests were built under `requested` but whose header names
    /// `header`'s identity (equal for an honest archive), over `requested`'s packet rows.
    fn run_archive_for(
        requested: Revision,
        header: Revision,
        reply: impl Fn(&Row) -> String,
    ) -> Result<MiraReport, String> {
        let (_dir, path, bytes) = archive_for(requested, header, reply, None)?;
        replay(&path, &sha256_hex(&bytes))
    }

    /// The synthetic archive file for `run_archive_for`; `capped` names a row recorded as a
    /// thinking-only cap exhaustion (`max_tokens`, empty text).
    fn archive_for(
        requested: Revision,
        header: Revision,
        reply: impl Fn(&Row) -> String,
        capped: Option<&str>,
    ) -> Result<(tempfile::TempDir, std::path::PathBuf, Vec<u8>), String> {
        let rows = rows_of(requested);
        let mut cells = Vec::new();
        for row in &rows {
            let port = Capture {
                reply: reply(row),
                seen: Mutex::new(None),
            };
            extract(
                requested,
                &row.input,
                Some(&Bound(&port) as &dyn InferencePort),
            )
            .map_err(|e| e.to_string())
            .ok();
            let req = port
                .seen
                .lock()
                .unwrap()
                .take()
                .ok_or("extract_signal made no request")?;
            let (text, stop) = if capped == Some(row.id.as_str()) {
                (String::new(), "max_tokens")
            } else {
                (port.reply, "stop_sequence")
            };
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
                    "text": text, "stop_reason": stop,
                    "input_tokens": 10, "output_tokens": 5,
                },
            }));
        }
        let mut doc: Value = json!({
            "schema": "maos.spirit-replay-archive.v1", "provenance": "live-record",
            "recorded_at": "2026-12-01T10:20:30Z", "run_id": "run-mira-0042",
            "class": CLASS, "corpus_version": header.packet().corpus_version,
            "corpus_sha256": header.packet().sha256,
            "label_version": header.packet().label_version, "prompt_version": header.version(),
            "template_sha256": header.template_pin(), "cells": cells,
        });
        doc.sort_all_objects();
        let bytes = serde_json::to_vec(&doc).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive.json");
        std::fs::write(&path, &bytes).unwrap();
        Ok((dir, path, bytes))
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

    /// The verified archive for the frozen matrix, read the way `replay` reads it.
    fn read_archive(path: &std::path::Path, sha: &str) -> Archive {
        let rows = rows();
        let cells: Vec<Cell<'_>> = rows
            .iter()
            .map(|row| Cell {
                row_id: &row.id,
                family: &row.family,
                provider_id: PIN.0,
                model_id: PIN.1,
            })
            .collect();
        let packet = COLLECTION_REVISION.packet();
        let expected = Expected {
            class: CLASS,
            corpus_version: packet.corpus_version,
            corpus_sha256: packet.sha256,
            label_version: packet.label_version,
            prompt_version: COLLECTION_REVISION.version(),
            template_sha256: COLLECTION_REVISION.template_pin(),
            cells: &cells,
        };
        archive::read(path, &expected, sha).expect("synthetic archive reads")
    }

    #[test]
    fn spirit_reports_label_applied_unrecorded() {
        use maos_domain::ports::inference::Applied;
        let (_dir, path, bytes) =
            archive_for(COLLECTION_REVISION, COLLECTION_REVISION, reply_for, None)
                .expect("archive");
        let sha = sha256_hex(&bytes);
        let report = replay(&path, &sha).expect("replay");
        assert_eq!(report.applied, "unrecorded:pre_s6_replay");

        // The label follows what the archive reports, and nothing else moves with it.
        let swapped = read_archive(&path, &sha).with_applied(Applied::NOT_CAPTURED);
        let other = score_archive(COLLECTION_REVISION, &rows(), &swapped, &sha).expect("scored");
        assert_eq!(other.applied, "unrecorded:not_captured");
        let baseline = include_str!("testdata/baseline_mira_report.json");
        crate::spirit_replay::assert_applied_over_baseline(
            &report,
            "unrecorded:pre_s6_replay",
            baseline,
            &[],
        );
        crate::spirit_replay::assert_applied_over_baseline(
            &other,
            "unrecorded:not_captured",
            baseline,
            &[],
        );
    }

    #[test]
    fn empty_incomplete_cell_scores_wrong_not_fatal_for_mira() {
        let clean = run_archive(reply_for).expect("replay");
        let (_dir, path, bytes) = archive_for(
            COLLECTION_REVISION,
            COLLECTION_REVISION,
            reply_for,
            Some("ridge-lathe"),
        )
        .expect("archive");
        let report =
            replay(&path, &sha256_hex(&bytes)).expect("a cut-off row is scored, not refused");
        assert!(!report.pass);
        assert_eq!(report.format_valid, clean.format_valid - 1);
        assert!(report.cells_correct < clean.cells_correct);
        assert_eq!(report.cells, clean.cells);
    }

    #[test]
    fn replay_fails_a_well_formed_reply_with_a_corrupted_number() {
        let report = run_archive(|row| {
            if row.id == "ridge-lathe" {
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
            if row.id == "ridge-mast" {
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
        let revision = COLLECTION_REVISION;
        let packet = revision.packet();
        assert_eq!(revision, Revision::V2);
        assert_eq!(plan.class, CLASS);
        assert_eq!(plan.corpus_version, "spirit-eval-28-4-mira-holdout-v2");
        assert_eq!(plan.corpus_sha256, packet.sha256);
        assert_eq!(plan.label_version, "oracle-witness-v1");
        assert_eq!(plan.prompt_version, "signal-v2");
        assert_eq!(plan.template_sha256, Revision::V2.template_pin());
        assert_eq!(plan.jobs.len(), 14);

        let rows = rows();
        let fixture: Value = serde_json::from_str(packet.fixture).unwrap();
        let tuning: Vec<&str> = fixture["tuning"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["id"].as_str().unwrap())
            .collect();
        assert_eq!(tuning.len(), TUNING_ROWS);
        let tuning_inputs: Vec<&str> = fixture["tuning"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["input"].as_str().unwrap())
            .collect();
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
            assert_eq!(
                req.prompt,
                format!("{}{}", ::mira::SIGNAL_PROMPT, row.input),
                "{}",
                row.id
            );
            assert_eq!(
                (req.options.max_tokens, req.options.temperature),
                (400, Some(0.0))
            );
            for forbidden in ["\"witness\"", "\"oracle\"", "\"decision\"", "source_facts"] {
                assert!(!req.prompt.contains(forbidden), "{}: {forbidden}", row.id);
            }
            assert!(tuning.iter().all(|t| !req.prompt.contains(t)), "{}", row.id);
            assert!(
                tuning_inputs.iter().all(|t| !req.prompt.contains(t)),
                "{}",
                row.id
            );
        }
        let ids: Vec<&str> = plan.jobs.iter().map(|j| j.row_id.as_str()).collect();
        assert_eq!(ids, packet.row_ids);
    }

    #[test]
    fn production_prompt_is_v2_and_v1_requests_use_the_historical_prompt() {
        assert_eq!(::mira::SIGNAL_PROMPT_VERSION, "signal-v2");
        assert_eq!(::mira::SIGNAL_PROMPT_V1_VERSION, "signal-v1");
        assert_ne!(::mira::SIGNAL_PROMPT, ::mira::SIGNAL_PROMPT_V1);
        let plan = plan_for(Revision::V1).expect("historical plan derives");
        assert_eq!(plan.prompt_version, "signal-v1");
        assert_eq!(plan.corpus_version, "spirit-eval-28-4-mira-holdout-v1");
        let rows = rows_of(Revision::V1);
        for (row, job) in rows.iter().zip(&plan.jobs) {
            assert_eq!(
                job.request.prompt,
                format!("{}{}", ::mira::SIGNAL_PROMPT_V1, row.input)
            );
        }
    }

    #[test]
    fn a_new_collection_on_the_historical_packet_is_refused_with_a_typed_reason() {
        let refusal = collection_plan_for(Revision::V1)
            .err()
            .expect("v1 is replay-only");
        assert!(
            refusal.contains("historical replay-only evidence"),
            "{refusal}"
        );
        assert!(
            refusal.contains("spirit-eval-28-4-mira-holdout-v1"),
            "{refusal}"
        );
        assert!(
            refusal.contains("spirit-eval-28-4-mira-holdout-v2"),
            "{refusal}"
        );
        assert!(refusal.contains("signal-v2"), "{refusal}");
        assert!(collection_plan_for(Revision::V2).is_ok());
    }

    #[test]
    fn a_retained_v1_archive_still_replays_against_the_historical_packet() {
        let report =
            run_archive_for(Revision::V1, Revision::V1, reply_for).expect("v1 archive replays");
        assert!(report.pass, "{:?}", report.failures);
        assert_eq!(report.prompt_version, "signal-v1");
        assert_eq!(report.corpus_version, "spirit-eval-28-4-mira-holdout-v1");
        assert_eq!(report.template_sha256, Revision::V1.template_pin());
        assert_eq!((report.cells, report.cells_correct), (14, 72));
        let v2 = run_archive(reply_for).expect("v2 archive replays");
        assert_eq!(v2.prompt_version, "signal-v2");
        assert_eq!(v2.corpus_version, "spirit-eval-28-4-mira-holdout-v2");
    }

    #[test]
    fn an_archive_mixing_revision_identity_is_refused() {
        // v1 requests and rows under a v2 header, and the reverse.
        for (requested, header) in [(Revision::V1, Revision::V2), (Revision::V2, Revision::V1)] {
            let err = run_archive_for(requested, header, reply_for)
                .expect_err("mixed identity must not replay");
            assert!(!err.is_empty());
        }
    }
}
