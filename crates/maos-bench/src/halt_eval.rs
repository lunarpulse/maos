#![forbid(unsafe_code)]

//! Story 18-2 (D-18-2-01 B; CR-2, CR-5) — the replay composition behind
//! `maos eval halt --class <class>`.
//!
//! Per corpus row: a fresh kernel world (capability registry with the
//! class's manifest scopes, in-memory Transparency Log, temp journal,
//! `WorkingMemoryOrchestrator`), the class's real producer, and the kernel's
//! `process_scalar_write` under the class's `[epistemic_policy]`. The
//! model-driven classes share ONE runner (D-19-1-13 A): per row the kernel
//! `InferencePortAdapter` over the given router, with a token minted for the
//! class's first declared provider. Butler is driven through its 18-1 seam
//! (one bound `on_idle` pass); the Orchestrator through
//! `Orchestrator::judge_ambiguity` over the row's one `### Story` section
//! (Story 19-1 AC5). The kernel-free scorer and the sidecar body are
//! `maos_eval::halt_replay`'s. The corpus and the committed cassette resolve
//! against the compile-time workspace root (D-19-1-15 A), so a run works from
//! any cwd inside the checkout.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use butler::{Butler, ButlerInferenceBinding, InferenceMint, ScenarioInput};
use maos_domain::halt::HaltReceipt;
use maos_domain::invariants::i1::{IntentClass, Scope};
use maos_domain::invariants::i9::SandboxTier;
use maos_domain::ports::epistemic_scalar::ScalarPortError;
use maos_domain::ports::inference::{InferenceError, InferenceRequest, InferenceResponse};
use maos_domain::ports::{EpistemicScalarPort, InferencePort};
use maos_eval::distill_replay::read_in_root;
use maos_eval::halt_replay::{
    check_consumed, missed_floors, score_class, sidecar, BenchmarkBody, ClassFloors, FloorRecord,
    BENCHMARK_SCHEMA,
};
use maos_eval::onboarding_gate_corpus::{
    sha256_hex, OnbScenario, OnboardingCorpus, HALT_PRECISION_FLOOR, HALT_RECALL_FLOOR,
    NFR_TEST_4_RECALL_FLOOR,
};
use maos_kernel_core::capability::cap_policy::decision::TrustTier;
use maos_kernel_core::capability::cap_policy::{
    ManifestCapabilityScope, PolicyTable, PolicyTableInner,
};
use maos_kernel_core::capability::cap_tokens::{init_monotonic_base, Ed25519SigningKey};
use maos_kernel_core::capability::working_memory::orchestrator::WorkingMemoryOrchestrator;
use maos_kernel_core::capability::{CapabilityRegistryAdapter, WorkingMemoryStore};
use maos_kernel_core::halt::HaltRegistry;
use maos_kernel_core::iac::transparency_log::TransparencyLogAdapter;
use maos_kernel_core::inference::router::MultiProviderRouter;
use maos_kernel_core::inference::InferencePortAdapter;
use maos_kernel_core::journal::JournalAdapter;
use maos_kernel_core::security::manifest::{
    pinned_model, CapabilitiesRequired, EpistemicPolicySection,
};
use maos_kernel_core::security::{capabilities_required_to_scopes, RingCryptoProvider};
use maos_kernel_core::telemetry::iac_rt::IacRtMetrics;
use maos_kernel_core::telemetry::TelemetryStreamAdapter;
use maos_spirit_abi::ctx::{CapabilityHandle, Ctx, MailboxHandle};
use maos_spirit_abi::lifecycle::Spirit;
use orchestrator::{split_epic, Orchestrator, OrchestratorInferenceBinding, STORY_HEADING};
use researcher::{ClaimPayload, RecalledFrame, Researcher};

pub(crate) const EVAL_PID: u32 = 1;
const BOOT_NONCE: u64 = 0x18_02;

/// The compile-time workspace root (D-19-1-15 A): `CLASSES` paths are
/// relative to it, never to the cwd.
const WORKSPACE_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn at_root(rel: &str) -> PathBuf {
    Path::new(WORKSPACE_ROOT).join(rel)
}

/// Which producer a class's rows are scored through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Composition {
    Butler,
    Researcher,
    Orchestrator,
}

/// One row of the class table (CR-5).
#[derive(Debug)]
pub struct HaltClass {
    pub name: &'static str,
    /// Workspace-relative corpus path.
    pub corpus: &'static str,
    /// The class's committed cassette: `Some` iff the class is model-driven.
    pub cassette: Option<&'static str>,
    pub floors: ClassFloors,
    /// Why a class is not model-driven (rule 11(a)); `None` for a model-driven class.
    pub not_model_driven: Option<&'static str>,
    /// What the calendar-conflict recall measures (AC1.2); `None` without that subset.
    pub calendar_conflict_basis: Option<&'static str>,
    manifest: &'static str,
    composition: Composition,
}

/// THE class table. The Orchestrator class was received by
/// `19-1-orchestrator-dispatch-loop-and-epic-input` AC5 (D-18-2-05 A).
pub const CLASSES: &[HaltClass] = &[
    HaltClass {
        name: "butler",
        corpus: "spirits/butler/tests/fixtures/calendar-comms-v0.3.jsonl",
        cassette: Some("crates/maos-journey-test/cassettes/j-butler/halt-corpus-v0.3.json"),
        floors: ClassFloors {
            halt_recall_calendar_conflict: Some(HALT_RECALL_FLOOR),
            halt_recall_overall: HALT_RECALL_FLOOR,
            halt_precision_overall: HALT_PRECISION_FLOOR,
        },
        not_model_driven: None,
        calendar_conflict_basis: Some("arithmetic: belief_variance (18-1 AC1.1)"),
        manifest: include_str!("../../../spirits/butler/manifest.toml"),
        composition: Composition::Butler,
    },
    HaltClass {
        name: "researcher",
        corpus: "spirits/researcher/tests/fixtures/halt-corpus-v0.5.jsonl",
        cassette: None,
        floors: ClassFloors {
            halt_recall_calendar_conflict: None,
            halt_recall_overall: NFR_TEST_4_RECALL_FLOOR,
            halt_precision_overall: HALT_PRECISION_FLOOR,
        },
        not_model_driven: Some(
            "the halt scalars are claim-metadata arithmetic over the surveyed claims (production \
             writes them since Story 18-3, D-18-3-09 A); no completion moves them",
        ),
        calendar_conflict_basis: None,
        manifest: include_str!("../../../spirits/researcher/manifest.toml"),
        composition: Composition::Researcher,
    },
    HaltClass {
        name: "orchestrator",
        corpus: "spirits/orchestrator/tests/fixtures/halt-corpus-v0.1.jsonl",
        cassette: Some("crates/maos-journey-test/cassettes/j1/orchestrator-halt-corpus-v0.1.json"),
        floors: ClassFloors {
            halt_recall_calendar_conflict: None,
            halt_recall_overall: NFR_TEST_4_RECALL_FLOOR,
            halt_precision_overall: HALT_PRECISION_FLOOR,
        },
        not_model_driven: None,
        calendar_conflict_basis: None,
        manifest: include_str!("../../../spirits/orchestrator/manifest.toml"),
        composition: Composition::Orchestrator,
    },
];

const USAGE: &str =
    "usage: maos eval halt --class <butler|researcher|orchestrator> [--cassette <path>]";

/// A parsed `maos eval halt` invocation.
#[derive(Debug)]
pub struct EvalRequest {
    pub class: &'static HaltClass,
    cassette: Option<PathBuf>,
    /// `MAOS_INFERENCE_MODE=record` (D-18-2-06 A).
    pub record: bool,
}

/// Parse `halt --class <c> [--cassette <p>]` under the inference `mode`; a
/// replay without `--cassette` reads `env_cassette` (`MAOS_REPLAY_CASSETTE`,
/// ADR-064). A usage error is the caller's exit 2.
pub fn parse_args(
    argv: &[String],
    mode: Option<&str>,
    env_cassette: Option<PathBuf>,
) -> Result<EvalRequest, String> {
    let mut args = argv.iter().map(String::as_str);
    if args.next() != Some("halt") {
        return Err(USAGE.into());
    }
    let (mut class, mut cassette) = (None, None);
    while let Some(flag) = args.next() {
        match (flag, args.next()) {
            ("--class", Some(value)) => class = Some(value),
            ("--cassette", Some(value)) => cassette = Some(PathBuf::from(value)),
            _ => return Err(USAGE.into()),
        }
    }
    let name = class.ok_or(USAGE)?;
    let class = CLASSES
        .iter()
        .find(|c| c.name == name)
        .ok_or_else(|| format!("unknown class '{name}' — {USAGE}"))?;
    let record = match mode {
        None | Some("replay") => false,
        Some("record") => true,
        Some(other) => {
            return Err(format!(
                "MAOS_INFERENCE_MODE={other} is not an eval mode (replay or record)"
            ));
        }
    };
    if class.cassette.is_none() && (record || cassette.is_some()) {
        return Err(format!("class '{name}' consumes no completions"));
    }
    if record && cassette.is_some() {
        return Err("record writes MAOS_REPLAY_CASSETTE; --cassette is replay-only".into());
    }
    let cassette = cassette.or(env_cassette.filter(|_| !record && class.cassette.is_some()));
    Ok(EvalRequest {
        class,
        cassette,
        record,
    })
}

impl EvalRequest {
    /// The cassette a replay run reads: `--cassette` (else
    /// `MAOS_REPLAY_CASSETTE`), else the class's.
    pub fn replay_cassette(&self) -> Option<PathBuf> {
        let committed = self.class.cassette.map(at_root);
        (!self.record).then(|| self.cassette.clone().or(committed))?
    }

    /// D-18-2-R2: only a record run or a replay of the class's committed
    /// cassette publishes the class sidecar; an override prints numbers only.
    pub fn publishes_sidecar(&self) -> bool {
        let same = |a: &Path, b: &Path| matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b);
        let committed = |c: &PathBuf| self.class.cassette.is_some_and(|k| same(c, &at_root(k)));
        self.record || self.cassette.as_ref().map_or(true, committed)
    }
}

/// Factory wrapping the live record router's [`InferencePortAdapter`].
pub type RecordPort = Box<dyn Fn(InferencePortAdapter) -> Box<dyn InferencePort + Send + Sync>>;

/// Where a model-driven class's completions come from.
pub enum Completions {
    /// Strict replay: the 15-6 replay driver, keyed by Butler's provider.
    Replay {
        driver: Arc<dyn maos_providers::Provider>,
        cassette: PathBuf,
    },
    /// `MAOS_INFERENCE_MODE=record`: the root's shared router, every driver
    /// wrapped by the 15-6 recorder, and that recorder's flush.
    Record {
        router: Arc<MultiProviderRouter>,
        cassette: PathBuf,
        flush: Box<dyn FnOnce() -> Result<(), String>>,
        /// Wraps the live record router's inference port (the adapter built
        /// over `router`); `None` leaves it unwrapped.
        port: Option<RecordPort>,
    },
}

/// A scored run: the stdout line, the signed sidecar and where it belongs.
#[derive(Debug)]
pub struct Evaluation {
    pub line: String,
    pub spirit_id: String,
    pub version: String,
    pub sidecar: Vec<u8>,
    pub missed_floors: Vec<String>,
    pub pass: bool,
}

/// Replay `req.class`'s corpus, score it and sign the sidecar. `Err` is a run
/// that produced no numbers (a refused pass, drift, exhaustion, consumed ≠
/// rows); a missed floor is `Ok` with `pass: false`.
pub fn evaluate(req: &EvalRequest, completions: Option<Completions>) -> Result<Evaluation, String> {
    evaluate_at(req, completions, Path::new(WORKSPACE_ROOT))
}

/// [`evaluate`] with halt floor records read from `floors_root` instead of
/// the checkout (see [`class_floors`] for the paths).
fn evaluate_at(
    req: &EvalRequest,
    completions: Option<Completions>,
    floors_root: &Path,
) -> Result<Evaluation, String> {
    let class = req.class;
    let bytes = std::fs::read(at_root(class.corpus))
        .map_err(|e| format!("corpus {}: {e}", class.corpus))?;
    let floors = class_floors(class, floors_root)?;
    let (mut body, verdicts, format_errors) = run_class(
        class,
        completions,
        bytes,
        floors,
        Path::new(WORKSPACE_ROOT),
        None,
    )?;
    let (seed, signer) = sidecar::producer_seed()?;
    body.signer = signer.into();
    let line = eval_line(class, &body, &verdicts, format_errors)?;
    Ok(Evaluation {
        line: line.to_string(),
        spirit_id: class.name.into(),
        version: body.spirit_version.clone(),
        pass: body.pass,
        missed_floors: body.missed_floors.clone(),
        sidecar: sidecar::sign(body, &seed)?,
    })
}

/// Story 28.1 — the offline re-score of one model-driven halt class: the SAME
/// evaluator kernel path as [`evaluate`] (`run_class`), over the corpus and
/// floor record read (contained, size-bounded) from `root`, and the class's
/// manifest-selected pin (validated by the strict cassette check).
/// `driver` must be a strict, exact, no-network replay driver built over
/// exactly `verified_cassette`; those bounded bytes (already observed by the
/// caller, xtask) are the only cassette input: every cassette check, the
/// digest and the provenance derive from them and `cassette` is a label that
/// is never reopened. The caller enforces that the driver is mandatory, that
/// the digest matches the replayed bytes and that every recorded entry was
/// consumed. Returns the canonical `eval_halt` line facts; no sidecar is
/// signed or written and the producer environment is never consulted, so the
/// line carries no `signer`.
pub fn rescore_halt(
    class: &str,
    root: &Path,
    driver: Arc<dyn maos_providers::Provider>,
    cassette: PathBuf,
    verified_cassette: &[u8],
) -> Result<serde_json::Value, String> {
    let class = CLASSES
        .iter()
        .find(|c| c.name == class)
        .ok_or_else(|| format!("unknown halt class '{class}'"))?;
    if class.cassette.is_none() {
        return Err(format!("class '{}' consumes no completions", class.name));
    }
    let (_, bytes) = read_in_root(root, class.corpus, true, "corpus")?
        .ok_or_else(|| format!("corpus {} is absent", class.corpus))?;
    let floors = class_floors(class, root)?;
    let (body, verdicts, format_errors) = run_class(
        class,
        Some(Completions::Replay { driver, cassette }),
        bytes,
        floors,
        root,
        Some(verified_cassette),
    )?;
    let mut line = eval_line(class, &body, &verdicts, format_errors)?;
    if let Some(object) = line.as_object_mut() {
        object.remove("signer");
    }
    Ok(line)
}

/// Story 28.1 — the floors `class` is held to under `root`, as the `floors`
/// object an `eval_halt` line carries: the validated halt floor record when
/// one exists, else the compiled spec minima ([`class_floors`]; a present
/// but invalid record is an error).
/// `xtask eval-report` binds a line's own `floors` to this value, so an edited
/// line cannot lower the floors its aggregate is gated by.
pub fn resolved_floors(class: &str, root: &Path) -> Result<serde_json::Value, String> {
    let class = CLASSES
        .iter()
        .find(|c| c.name == class)
        .ok_or_else(|| format!("unknown halt class '{class}'"))?;
    serde_json::to_value(class_floors(class, root)?).map_err(|e| format!("floors: {e}"))
}

/// Story 28-1 finding 4 — the actual prompt a class's model-driven pass sends:
/// its versioned constant and the SHA-256 of its template (not a per-entry
/// prompt hash). The Researcher's halt scalars are claim-metadata arithmetic;
/// it sends no prompt, so it has no identity (`None`, `None`).
fn prompt_identity(composition: Composition) -> (Option<&'static str>, Option<String>) {
    let of = |version: &'static str, template: &str| {
        (Some(version), Some(sha256_hex(template.as_bytes())))
    };
    match composition {
        Composition::Butler => of(
            butler::PROPOSAL_PROMPT_VERSION,
            butler::PROPOSAL_PROMPT_TEMPLATE,
        ),
        Composition::Orchestrator => of(
            orchestrator::AMBIGUITY_PROMPT_VERSION,
            orchestrator::AMBIGUITY_PROMPT_TEMPLATE,
        ),
        Composition::Researcher => (None, None),
    }
}

/// The `eval_halt` stdout line: the body plus the line-only facts (per-row
/// decisions, malformed rows and the actual prompt identity). The signed
/// sidecar body's schema is unchanged.
fn eval_line(
    class: &HaltClass,
    body: &BenchmarkBody,
    verdicts: &BTreeMap<String, bool>,
    format_errors: Vec<String>,
) -> Result<serde_json::Value, String> {
    let mut line = serde_json::to_value(body).map_err(|e| format!("eval line: {e}"))?;
    line["event"] = "eval_halt".into();
    // Story 28-1 AC4: per-row decisions and the rows with a malformed completion.
    line["verdicts"] = serde_json::to_value(verdicts).map_err(|e| format!("eval line: {e}"))?;
    line["format_errors"] = format_errors.into();
    let (prompt_version, prompt_template_sha256) = prompt_identity(class.composition);
    line["prompt_version"] = prompt_version.into();
    line["prompt_template_sha256"] = prompt_template_sha256.into();
    Ok(line)
}

/// The evaluator kernel path both [`evaluate`] and [`rescore_halt`] share:
/// replay the class's rows (`bytes` of the corpus) through the real producer,
/// score them under `floors` and build the unsigned body (`signer` empty).
/// `base` is stripped from the cassette path shown.
fn run_class(
    class: &HaltClass,
    completions: Option<Completions>,
    bytes: Vec<u8>,
    floors: ClassFloors,
    base: &Path,
    verified: Option<&[u8]>,
) -> Result<(BenchmarkBody, BTreeMap<String, bool>, Vec<String>), String> {
    init_monotonic_base();
    let manifest: toml::Value =
        toml::from_str(class.manifest).map_err(|e| format!("{} manifest: {e}", class.name))?;
    let table = |key: &str| {
        manifest
            .get(key)
            .and_then(|v| toml::to_string(v).ok())
            .ok_or_else(|| format!("{} manifest has no [{key}]", class.name))
    };
    let policy = EpistemicPolicySection::from_toml_str(&table("epistemic_policy")?)
        .map_err(|e| format!("{} [epistemic_policy]: {e}", class.name))?;
    let text = String::from_utf8(bytes).map_err(|e| format!("corpus {}: {e}", class.corpus))?;
    let lines = text.lines().filter(|l| !l.trim().is_empty());
    let caps = || -> Result<CapabilitiesRequired, String> {
        CapabilitiesRequired::from_toml_str(&required(&manifest)?)
            .map_err(|e| format!("{} [capabilities.required]: {e}", class.name))
    };

    let (rows, verdicts, cassette, format_errors) = match class.composition {
        Composition::Butler => model_verdicts(
            class,
            lines,
            caps()?,
            completions,
            base,
            verified,
            |row: &ButlerInput, world, port, provider_id, model_id, mint| {
                butler_pass(
                    &row.input,
                    world,
                    port,
                    (provider_id, model_id),
                    mint,
                    &policy,
                )
            },
        )?,
        Composition::Orchestrator => model_verdicts(
            class,
            lines,
            caps()?,
            completions,
            base,
            verified,
            |row: &OrchestratorInput, world, port, provider_id, model_id, mint| {
                orchestrator_pass(
                    &row.section,
                    world,
                    port,
                    (provider_id, model_id),
                    mint,
                    class.name,
                    &policy,
                    orchestrator::AmbiguityPromptRevision::V1,
                )
            },
        )?,
        Composition::Researcher => {
            let rows = lines
                .map(parse_row)
                .collect::<Result<Vec<ResearcherRow>, _>>()?;
            let mut verdicts = BTreeMap::new();
            for row in &rows {
                let frames = row
                    .claims
                    .iter()
                    .enumerate()
                    .map(|(i, claim)| {
                        serde_json::to_vec(claim)
                            .map(|payload| RecalledFrame {
                                frame_id: [i as u8 + 1; 16],
                                intent: "inform".into(),
                                payload,
                            })
                            .map_err(|e| format!("row {}: {e}", row.head.scenario_id))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let (tag, value, derived) = Researcher::new().survey(&frames).primary_scalar();
                let halted = World::new(Vec::new())?
                    .write(class.name, tag, value, &derived, &policy)
                    .map_err(|e| format!("row {}: {e}", row.head.scenario_id))?
                    .is_some();
                verdicts.insert(row.head.scenario_id.clone(), halted);
            }
            (
                rows.into_iter().map(|r| r.head).collect(),
                verdicts,
                None,
                Vec::new(),
            )
        }
    };

    let corpus_sha256 = sha256_hex(text.as_bytes());
    let corpus = OnboardingCorpus {
        meta: None,
        scenarios: rows,
    };
    let mut score = score_class(&corpus, &corpus_sha256, &verdicts, &floors)?;
    score.format_errors = format_errors.len();
    let missed = missed_floors(&score, &floors);
    let (cassette, cassette_sha256, provenance, consumed) = match cassette {
        Some(c) => (
            Some(c.path),
            Some(c.sha256),
            c.provenance,
            Some(corpus.scenarios.len()),
        ),
        None => (None, None, None, None),
    };
    let body = BenchmarkBody {
        schema: BENCHMARK_SCHEMA.into(),
        class: class.name.into(),
        spirit_version: manifest
            .get("class")
            .and_then(|c| c.get("version"))
            .and_then(toml::Value::as_str)
            .ok_or_else(|| format!("{} manifest has no [class] version", class.name))?
            .into(),
        maos_version: env!("CARGO_PKG_VERSION").into(),
        corpus: class.corpus.into(),
        corpus_sha256,
        cassette,
        cassette_sha256,
        provenance,
        completions_consumed: consumed,
        model_driven: class.not_model_driven.is_none(),
        model_driven_reason: class.not_model_driven.map(str::to_owned),
        halt_recall_calendar_conflict_basis: class.calendar_conflict_basis.map(str::to_owned),
        score,
        floors,
        missed_floors: missed.clone(),
        pass: missed.is_empty(),
        signer: String::new(),
    };
    Ok((body, verdicts, format_errors))
}

/// Story 28-1 (D-28-1-04 A) — a class's calibrated halt floors, or its
/// compiled spec minimums when the halt record is absent. Researcher's
/// `floors.toml` belongs to distill evaluation, so its halt record has a
/// separate name. A present but unreadable or invalid halt record is an error.
fn class_floors(class: &HaltClass, root: &Path) -> Result<ClassFloors, String> {
    let filename = if class.name == "researcher" {
        "halt-floors.toml"
    } else {
        "floors.toml"
    };
    let relative = format!("spirits/{}/eval/{filename}", class.name);
    let shown =
        |e: &dyn std::fmt::Display| format!("floor record {}: {e}", root.join(&relative).display());
    match read_in_root(root, &relative, false, "floor record").map_err(|e| shown(&e))? {
        Some((_, bytes)) => {
            toml::from_str::<FloorRecord>(std::str::from_utf8(&bytes).map_err(|e| shown(&e))?)
                .map_err(|e| shown(&e))?
                .apply(class.floors)
                .map_err(|e| shown(&e))
        }
        None => Ok(class.floors),
    }
}

pub(crate) fn required(manifest: &toml::Value) -> Result<String, String> {
    manifest
        .get("capabilities")
        .and_then(|c| c.get("required"))
        .and_then(|r| toml::to_string(r).ok())
        .ok_or_else(|| "butler manifest has no [capabilities.required]".into())
}

fn parse_row<T: serde::de::DeserializeOwned>(line: &str) -> Result<T, String> {
    serde_json::from_str(line).map_err(|e| format!("corpus row: {e}"))
}

/// A model-driven class's row: the scored head, the class's own input and
/// the completion it replays (CR-3).
#[derive(serde::Deserialize)]
struct ModelRow<I> {
    #[serde(flatten)]
    head: OnbScenario,
    #[serde(flatten)]
    input: I,
    completion: CompletionRef,
}

#[derive(serde::Deserialize)]
struct ButlerInput {
    input: ScenarioInput,
}

/// Story 19-1 AC5 — one epic holding exactly one `### Story` section.
#[derive(serde::Deserialize)]
struct OrchestratorInput {
    section: String,
}

#[derive(serde::Deserialize)]
struct CompletionRef {
    cassette: String,
    sequence: usize,
}

#[derive(serde::Deserialize)]
struct ResearcherRow {
    #[serde(flatten)]
    head: OnbScenario,
    claims: Vec<ClaimPayload>,
}

struct CassetteFacts {
    path: String,
    sha256: String,
    provenance: Option<String>,
}

/// The shared model-driven runner (CR-2; D-19-1-13 A): per row a fresh
/// world, the kernel `InferencePortAdapter` over the class router (counted)
/// and an audited mint for the class's first declared provider; `pass` runs
/// the class's real producer and reports whether the kernel halted, or `None`
/// for a malformed completion (D-28-1-05 A: the row scores as no halt and is
/// listed in the returned format errors). Any other refused pass, a failed
/// scalar write, or a run that consumed fewer completions than rows is an
/// error.
fn model_verdicts<'a, I: serde::de::DeserializeOwned>(
    class: &HaltClass,
    lines: impl Iterator<Item = &'a str>,
    caps: CapabilitiesRequired,
    completions: Option<Completions>,
    base: &Path,
    verified: Option<&[u8]>,
    pass: impl Fn(
        &I,
        Arc<World>,
        Arc<Counted>,
        String,
        Option<String>,
        InferenceMint,
    ) -> Result<Option<bool>, String>,
) -> Result<
    (
        Vec<OnbScenario>,
        BTreeMap<String, bool>,
        Option<CassetteFacts>,
        Vec<String>,
    ),
    String,
> {
    let name = class.name;
    let rows = lines
        .map(parse_row)
        .collect::<Result<Vec<ModelRow<I>>, _>>()?;
    let completions = completions.ok_or_else(|| format!("the {name} class replays completions"))?;
    let declared = capabilities_required_to_scopes(&caps);
    let provider = declared
        .iter()
        .find_map(|scope| match scope {
            Scope::ProviderInfer { provider } => Some(provider.clone()),
            _ => None,
        })
        .ok_or_else(|| format!("{name} declares no inference provider"))?;
    // S1 (Q6): the class's completions are served by the model its manifest pins.
    let pinned = pinned_model(&caps.provider.complete, &provider);
    let (router, cassette, flush, replayed, record_port) = match completions {
        Completions::Replay { driver, cassette } => {
            // Strict halt replay (28.1 AC3): the expected attribution and the
            // exact prompt binding are verified before any row is scored.
            let bytes = match verified {
                Some(verified) => std::borrow::Cow::Borrowed(verified),
                None => std::borrow::Cow::Owned(
                    std::fs::read(&cassette).map_err(|e| format!("cassette {cassette:?}: {e}"))?,
                ),
            };
            check_replay_cassette(name, &provider, pinned.as_deref(), &bytes)?;
            let drivers = BTreeMap::from([(provider.clone(), driver)]);
            let router = MultiProviderRouter::new(drivers, Some(provider.clone()));
            (Arc::new(router), cassette, None, Some(bytes), None)
        }
        Completions::Record {
            router,
            cassette,
            flush,
            port,
        } => (router, cassette, Some(flush), None, port),
    };
    let consumed = Arc::new(AtomicUsize::new(0));
    let mut verdicts = BTreeMap::new();
    let mut format_errors = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let id = &row.head.scenario_id;
        if row.completion.sequence != index
            || Some(row.completion.cassette.as_str()) != class.cassette
        {
            return Err(format!(
                "row {id}: completion reference is not sequence {index} of the class cassette"
            ));
        }
        let world = Arc::new(World::new(declared.clone())?);
        let adapter = InferencePortAdapter::new(
            Arc::clone(&router),
            Arc::clone(&world.capability),
            Arc::clone(&world.tl),
            Arc::new(IacRtMetrics::new()),
        );
        let port = Arc::new(Counted {
            inner: match &record_port {
                Some(wrap) => wrap(adapter),
                None => Box::new(adapter),
            },
            consumed: Arc::clone(&consumed),
        });
        let (capability, scoped) = (Arc::clone(&world.capability), provider.clone());
        let mint: InferenceMint = Arc::new(move || {
            let scope = Scope::ProviderInfer {
                provider: scoped.clone(),
            };
            capability
                .issue_with_mediation(EVAL_PID, scope, 60, [0; 32], IntentClass::Standard)
                .map(|token| (token, EVAL_PID))
                .map_err(|e| format!("token issue failed: {e}"))
        });
        let verdict = pass(
            &row.input,
            world,
            port,
            provider.clone(),
            pinned.clone(),
            mint,
        )
        .map_err(|e| format!("row {id}: {e}"))?;
        if verdict.is_none() {
            format_errors.push(id.clone());
        }
        verdicts.insert(id.clone(), verdict.unwrap_or(false));
    }
    check_consumed(consumed.load(Ordering::SeqCst), rows.len())?;
    if let Some(flush) = flush {
        flush()?;
    }
    // A replay was validated before scoring; a recording is validated here, on the
    // flushed bytes that become the evidence (no extra read), before any output.
    let bytes = match replayed {
        Some(bytes) => bytes,
        None => {
            let bytes =
                std::fs::read(&cassette).map_err(|e| format!("cassette {cassette:?}: {e}"))?;
            check_replay_cassette(name, &provider, pinned.as_deref(), &bytes)?;
            std::borrow::Cow::Owned(bytes)
        }
    };
    let header: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("cassette {cassette:?}: {e}"))?;
    let provenance = header["provenance"].as_str();
    let facts = CassetteFacts {
        path: (cassette.strip_prefix(base).unwrap_or(&cassette))
            .display()
            .to_string(),
        sha256: sha256_hex(&bytes),
        provenance: provenance.map(str::to_owned),
    };
    let heads = rows.into_iter().map(|r| r.head).collect();
    Ok((heads, verdicts, Some(facts), format_errors))
}

/// Story 28-1 AC3 — a strict halt replay accepts a cassette only when every
/// entry carries an exact prompt binding (a 64-digit lowercase hex SHA-256 that
/// is not all zero, and a positive integral length) and names, in its response
/// attribution, the model the class manifest pins (and its provider). Every
/// header must name the pin too, whatever its provenance. The ordinary cassette fallback is not affected: this runs
/// only on the class evaluation path.
fn check_replay_cassette(
    name: &str,
    provider: &str,
    pinned: Option<&str>,
    bytes: &[u8],
) -> Result<(), String> {
    let root: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("cassette: {e}"))?;
    let live = root["provenance"].as_str() == Some("live-record");
    let label = if live {
        "live cassette"
    } else {
        "replay cassette"
    };
    let mismatch = |what: String| {
        format!("{name} {label} model does not match its manifest pin for {provider}: {what}")
    };
    let Some(pin) = pinned else {
        return Err(mismatch("the manifest pins no model".into()));
    };
    if root["model_id"].as_str() != Some(pin) {
        return Err(mismatch(format!(
            "header model {} is not {pin}",
            root["model_id"]
        )));
    }
    let entries = root["entries"]
        .as_array()
        .ok_or("cassette: missing 'entries' array")?;
    for (i, entry) in entries.iter().enumerate() {
        let hash = entry["prompt_sha256"].as_str().unwrap_or("");
        let exact = hash.len() == 64
            && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            && !hash.bytes().all(|b| b == b'0');
        let length = entry["prompt_len"].as_u64().filter(|n| *n > 0);
        if !exact || length.is_none() {
            return Err(format!(
                "{name} cassette entry {i}: strict halt replay requires an exact prompt hash and a positive prompt length (no wildcard)"
            ));
        }
        let model = &entry["response"]["provider_attribution"]["model_id"];
        if model.as_str() != Some(pin) {
            return Err(mismatch(format!("entry {i} model {model} is not {pin}")));
        }
        let attributed = &entry["response"]["provider_attribution"]["provider_id"];
        if attributed.as_str() != Some(provider) {
            return Err(format!(
                "{name} {label} provider attribution does not match the class provider {provider}: entry {i} provider {attributed}"
            ));
        }
    }
    Ok(())
}

/// One bound Butler pass (CR-2): `on_idle` writes the model-driven scalar
/// through the row's world; the verdict is Butler's halt receipt, `None` when
/// the completion is not a Butler proposal (D-28-1-05 A).
fn butler_pass(
    input: &ScenarioInput,
    world: Arc<World>,
    port: Arc<Counted>,
    (provider_id, model_id): (String, Option<String>),
    mint: InferenceMint,
    policy: &EpistemicPolicySection,
) -> Result<Option<bool>, String> {
    let scalar = Arc::new(ScalarPort {
        world,
        policy: policy.clone(),
        outcome: Mutex::new(None),
    });
    let binding = ButlerInferenceBinding {
        provider_id,
        model_id,
        mint,
    };
    let butler = Butler::with_scenario(input.clone())
        .with_scalar_port(Arc::clone(&scalar) as Arc<dyn EpistemicScalarPort>)
        .with_deferred_inference_port(port, Arc::new(Mutex::new(Some(binding))));
    butler.on_idle(&mut Ctx::for_rust_inproc_hook(
        CapabilityHandle(0),
        MailboxHandle(0),
    ));
    match butler.take_pass_error() {
        Some(butler::ButlerError::Proposal(_) | butler::ButlerError::IncompleteAnswer) => {
            return Ok(None)
        }
        Some(error) => return Err(format!("pass refused: {error}")),
        None => {}
    }
    let written = scalar.outcome.lock().map_err(|e| e.to_string())?.take();
    written.ok_or("the pass wrote no scalar")??;
    Ok(Some(butler.last_halt_receipt().is_some()))
}

/// One Orchestrator judgement (Story 19-1 AC5, D-19-1-12 A): the row's one
/// `### Story` section through `judge_ambiguity`, its `dispatch_ambiguity`
/// scalar through the kernel halt path. The harness writes the scalar itself
/// (19-4 owns the live port); the verdict is the kernel's receipt, `None` when
/// the completion is not an ambiguity judgement (D-28-1-05 A).
fn orchestrator_pass(
    epic: &str,
    world: Arc<World>,
    port: Arc<dyn InferencePort + Send + Sync>,
    (provider_id, model_id): (String, Option<String>),
    mint: InferenceMint,
    spirit_id: &str,
    policy: &EpistemicPolicySection,
    revision: orchestrator::AmbiguityPromptRevision,
) -> Result<Option<bool>, String> {
    let section = split_epic(epic, 1)
        .map_err(|e| format!("section: {e}"))?
        .into_iter()
        .next()
        .ok_or("section: no `### Story` section")?;
    let binding = OrchestratorInferenceBinding {
        provider_id,
        model_id,
        mint,
    };
    let (tag, value, derived_from) = match Orchestrator::new(spirit_id)
        .with_deferred_inference_port(port, Arc::new(Mutex::new(Some(binding))))
        .judge_ambiguity_for_evaluation(&section, revision)
    {
        Ok(judged) => judged,
        Err(
            orchestrator::OrchestratorInferenceError::Completion(_)
            | orchestrator::OrchestratorInferenceError::IncompleteAnswer,
        ) => return Ok(None),
        Err(e) => return Err(format!("pass refused: {e}")),
    };
    Ok(Some(
        world
            .write(spirit_id, tag, value, &derived_from, policy)?
            .is_some(),
    ))
}

/// The heading a bare holdout section is given so it reaches the prompt as a
/// production section does (`split_epic` keeps the heading line in the
/// section text the template receives). One fixed wrapper for every request.
const HOLDOUT_STORY_HEADING: &str = "### Story 1: holdout";

/// The exact OpenAI snapshot the strict Orchestrator holdout requests and
/// requires to be served. One-off research holdout only; not a production pin.
pub const ORCHESTRATOR_OPENAI_EVAL_MODEL: &str = "gpt-4o-mini-2024-07-18";

/// The only pins the Orchestrator holdout helper accepts, in matrix order.
pub(crate) const ORCHESTRATOR_HOLDOUT_PINS: [(&str, &str); 2] = [
    ("anthropic", "claude-haiku-5-5"),
    ("openai", ORCHESTRATOR_OPENAI_EVAL_MODEL),
];

/// Counts the completions one holdout judgement spends (exactly one is legal).
struct OneCall {
    inner: Arc<dyn InferencePort + Send + Sync>,
    calls: Arc<AtomicUsize>,
}

impl InferencePort for OneCall {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.complete(req)
    }
}

/// Story 28.4 — ONE Orchestrator holdout judgement through the production
/// path: a fresh kernel [`World`], the class manifest's `[epistemic_policy]`
/// and [`orchestrator_pass`] (real `judge_ambiguity`, kernel halt threshold).
/// `section` is a bare section's prose (a `### Story` heading is prepended
/// with the fixed [`HOLDOUT_STORY_HEADING`] unless it already starts with one,
/// so the actual prompt is the production template over a heading-led
/// section); `pin` is `(provider, model)` and must be exactly one of
/// [`ORCHESTRATOR_HOLDOUT_PINS`] (no alias); it is bound on the request and the
/// token. The unmodified production manifest supplies the provider scope and
/// the halt policy. `port` must serve exactly one completion. `Ok(None)` is a malformed
/// completion (no scalar, no halt); `Ok(Some(halted))` the kernel's verdict.
pub(crate) fn orchestrator_holdout_judgement(
    section: &str,
    pin: (&str, &str),
    revision: orchestrator::AmbiguityPromptRevision,
    port: Arc<dyn InferencePort + Send + Sync>,
) -> Result<Option<bool>, String> {
    let class = CLASSES
        .iter()
        .find(|c| c.composition == Composition::Orchestrator)
        .ok_or("no orchestrator halt class")?;
    let manifest: toml::Value =
        toml::from_str(class.manifest).map_err(|e| format!("{} manifest: {e}", class.name))?;
    let table = manifest
        .get("epistemic_policy")
        .and_then(|v| toml::to_string(v).ok())
        .ok_or_else(|| format!("{} manifest has no [epistemic_policy]", class.name))?;
    let policy = EpistemicPolicySection::from_toml_str(&table)
        .map_err(|e| format!("{} [epistemic_policy]: {e}", class.name))?;
    let caps = CapabilitiesRequired::from_toml_str(&required(&manifest)?)
        .map_err(|e| format!("{} [capabilities.required]: {e}", class.name))?;
    let (provider, model) = pin;
    if !ORCHESTRATOR_HOLDOUT_PINS.contains(&pin) {
        return Err(format!(
            "pin `{provider}.{model}` is not a 28.4 Orchestrator holdout pin"
        ));
    }
    let scoped = provider.to_owned();
    let declared = capabilities_required_to_scopes(&caps);
    if !declared
        .iter()
        .any(|scope| matches!(scope, Scope::ProviderInfer { provider } if *provider == scoped))
    {
        return Err(format!(
            "{} declares no `{provider}` provider scope",
            class.name
        ));
    }
    init_monotonic_base();
    let world = Arc::new(World::new(declared)?);
    let capability = Arc::clone(&world.capability);
    let mint: InferenceMint = Arc::new(move || {
        let scope = Scope::ProviderInfer {
            provider: scoped.clone(),
        };
        capability
            .issue_with_mediation(EVAL_PID, scope, 60, [0; 32], IntentClass::Standard)
            .map(|token| (token, EVAL_PID))
            .map_err(|e| format!("token issue failed: {e}"))
    });
    let epic = if section.starts_with(STORY_HEADING) {
        section.to_owned()
    } else {
        format!("{HOLDOUT_STORY_HEADING}\n{section}")
    };
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::new(OneCall {
        inner: port,
        calls: Arc::clone(&calls),
    });
    let verdict = orchestrator_pass(
        &epic,
        world,
        counted,
        (provider.to_owned(), Some(model.to_owned())),
        mint,
        class.name,
        &policy,
        revision,
    )?;
    match calls.load(Ordering::SeqCst) {
        1 => Ok(verdict),
        n => Err(format!(
            "a holdout judgement spends exactly one completion, spent {n}"
        )),
    }
}

/// A fresh, isolated kernel world for one row. `scopes` are admitted at
/// [`EVAL_PID`] so the Inference Port's token check is the kernel's.
pub(crate) struct World {
    pub(crate) tl: Arc<TransparencyLogAdapter>,
    journal: JournalAdapter,
    pub(crate) capability: Arc<CapabilityRegistryAdapter>,
    orchestrator: WorkingMemoryOrchestrator,
    _audit_rx: Box<dyn std::any::Any + Send + Sync>,
    _tmp: tempfile::TempDir,
}

impl World {
    pub(crate) fn new(scopes: Vec<Scope>) -> Result<Self, String> {
        let policy = Arc::new(PolicyTable::new());
        let mut admitted = PolicyTableInner::default();
        let scope = ManifestCapabilityScope {
            scopes,
            declared_tier: SandboxTier(0),
            trust_tier: TrustTier::Verified,
        };
        admitted.manifest_scopes.insert(EVAL_PID, scope);
        policy.update(admitted);
        let (audit_tx, audit_rx) = maos_kernel_core::capability::cap_audit::channel();
        let capability = Arc::new(CapabilityRegistryAdapter::new(
            Arc::new(RingCryptoProvider),
            Ed25519SigningKey::new([0x18; 32]),
            BOOT_NONCE,
            policy,
            audit_tx,
            maos_kernel_core::capability::cap_quota::CapQuotaTracker::new(),
            Arc::new(WorkingMemoryStore::new()),
            Arc::new(TelemetryStreamAdapter::default()),
        ));
        let orchestrator =
            WorkingMemoryOrchestrator::new(Arc::clone(&capability), Arc::new(HaltRegistry::new()));
        let tmp = tempfile::TempDir::new().map_err(|e| format!("eval world: {e}"))?;
        let journal = JournalAdapter::open(&tmp.path().join("journal.ndjson"))
            .map_err(|e| format!("eval world journal: {e}"))?;
        Ok(Self {
            tl: Arc::new(TransparencyLogAdapter::open_in_memory(BOOT_NONCE)),
            journal,
            capability,
            orchestrator,
            _audit_rx: Box::new(audit_rx),
            _tmp: tmp,
        })
    }

    /// The kernel halt path: the receipt iff the policy fired a halt.
    fn write(
        &self,
        spirit_id: &str,
        tag: &str,
        value: f64,
        derived_from: &str,
        policy: &EpistemicPolicySection,
    ) -> Result<Option<HaltReceipt>, String> {
        self.orchestrator
            .process_scalar_write(
                &self.tl,
                &self.journal,
                EVAL_PID,
                spirit_id,
                BOOT_NONCE,
                tag,
                value,
                derived_from,
                policy,
            )
            .map_err(|e| format!("scalar write refused: {e}"))
    }
}

/// Butler's scalar port over the row's world; the outcome is read back so a
/// failed write is an error, never "no halt".
struct ScalarPort {
    world: Arc<World>,
    policy: EpistemicPolicySection,
    outcome: Mutex<Option<Result<(), String>>>,
}

impl EpistemicScalarPort for ScalarPort {
    fn write_scalar(
        &self,
        _spirit_pid: u32,
        spirit_id: &str,
        tag: &str,
        value: f64,
        derived_from: &str,
    ) -> Result<Option<HaltReceipt>, ScalarPortError> {
        let result = self
            .world
            .write(spirit_id, tag, value, derived_from, &self.policy);
        if let Ok(mut outcome) = self.outcome.lock() {
            *outcome = Some(result.as_ref().map(drop).map_err(Clone::clone));
        }
        result.map_err(ScalarPortError::Backend)
    }
}

/// Counts the completions the run actually consumed (AC1: consumed ≠ rows
/// is refused).
pub(crate) struct Counted {
    pub(crate) inner: Box<dyn InferencePort + Send + Sync>,
    pub(crate) consumed: Arc<AtomicUsize>,
}

impl InferencePort for Counted {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        let response = self.inner.complete(req)?;
        self.consumed.fetch_add(1, Ordering::SeqCst);
        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orchestrator::AmbiguityPromptRevision::{V1, V2, V3};

    fn researcher() -> EvalRequest {
        EvalRequest {
            class: CLASSES.iter().find(|c| c.name == "researcher").unwrap(),
            cassette: None,
            record: false,
        }
    }

    /// A floor record for `halt_recall_overall` that is valid evidence.
    fn record(floor: f64) -> String {
        format!(
            "schema = \"maos.eval.floors/v1\"\n\n[[floor]]\nmetric = \"halt_recall_overall\"\n\
             floor = {floor}\nspec_minimum = 0.7\nspec_source = \"NFR-Test-4\"\n\
             measured_mean = 0.95\nwilson95 = [0.8, 0.99]\nk = 5\nmodel_id = \"test-model\"\n\
             prompt_sha256 = \"{}\"\nrule = \"D-28-1-03 A\"\nrationale = \"isolated fixture\"\n\
             date = \"2026-11-30\"\nresult_file = \"temp fixture\"\n",
            "ab".repeat(32)
        )
    }

    /// A temp root holding the distill record and, optionally, a halt record.
    fn root_with(text: Option<&str>) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("spirits/researcher/eval");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("floors.toml"),
            include_str!("../../../spirits/researcher/eval/floors.toml"),
        )
        .unwrap();
        if let Some(text) = text {
            std::fs::write(dir.join("halt-floors.toml"), text).unwrap();
        }
        root
    }

    fn line(e: &Evaluation) -> serde_json::Value {
        serde_json::from_str(&e.line).unwrap()
    }

    /// `v1` as a v2 cassette: the schema string changed and every entry carries the three plan
    /// keys with deterministic values, nothing else touched.
    fn v2_fixture_from(v1: &[u8]) -> serde_json::Value {
        let mut cassette: serde_json::Value = serde_json::from_slice(v1).unwrap();
        cassette["schema_version"] = "maos.journey.cassette/v2".into();
        for (i, entry) in cassette["entries"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            entry["plan_sha256"] = sha256_hex(format!("plan {i}").as_bytes()).into();
            entry["applied"] = "unrecorded:not_captured".into();
            entry["reasoning_tokens"] = serde_json::Value::Null;
        }
        cassette
    }

    #[test]
    fn halt_eval_reads_v2_cassette() {
        let committed = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../maos-journey-test/cassettes/j-butler/halt-corpus-v0.3.json"
        ))
        .unwrap();
        let check = |bytes: &[u8]| {
            check_replay_cassette("butler", "anthropic", Some("claude-haiku-5-5"), bytes)
        };
        let v2 = v2_fixture_from(&committed);
        assert_eq!(v2["entries"].as_array().unwrap().len(), 30);
        // The reader reaches the same verdict over the v2 file as over the committed v1 one.
        assert_eq!(check(&committed), Ok(()));
        assert_eq!(check(&serde_json::to_vec(&v2).unwrap()), Ok(()));

        // The wildcard guard still fires on a v2 entry, by its own message.
        let mut wildcard = v2.clone();
        wildcard["entries"][3]["prompt_sha256"] = "0".repeat(64).into();
        let error = check(&serde_json::to_vec(&wildcard).unwrap()).unwrap_err();
        assert!(
            error.contains("entry 3: strict halt replay requires an exact prompt hash"),
            "{error}"
        );
        // And the pin guard still reads the attribution of a v2 entry.
        let mut other_model = v2;
        other_model["entries"][5]["response"]["provider_attribution"]["model_id"] = "other".into();
        let error = check(&serde_json::to_vec(&other_model).unwrap()).unwrap_err();
        assert!(error.contains("entry 5"), "{error}");
    }

    #[test]
    fn an_absent_record_alone_uses_the_compiled_floors() {
        let root = root_with(None);
        let e = evaluate_at(&researcher(), None, root.path()).unwrap();
        let line = line(&e);
        assert_eq!(
            line["floors"]["halt_recall_overall"],
            NFR_TEST_4_RECALL_FLOOR
        );
        assert_eq!(
            line["floors"]["halt_precision_overall"],
            HALT_PRECISION_FLOOR
        );
        assert!(e.pass, "{:?}", e.missed_floors);
    }

    #[test]
    fn a_raised_record_governs_the_evaluation() {
        let root = root_with(Some(&record(0.95)));
        let e = evaluate_at(&researcher(), None, root.path()).unwrap();
        let line = line(&e);
        assert_eq!(line["floors"]["halt_recall_overall"], 0.95);
        // The Researcher corpus recalls 14 of 15: above 0.70, below 0.95.
        assert!(!e.pass);
        assert!(e
            .missed_floors
            .iter()
            .any(|m| m.starts_with("halt_recall_overall")));
        assert_eq!(line["pass"], false);
    }

    #[test]
    fn a_present_malformed_record_refuses_instead_of_falling_back() {
        let unknown = record(0.95).replace("halt_recall_overall", "halt_recall_nonsense");
        let invalid_floor = record(0.5); // unruled floor below its spec minimum
        for text in [
            "this is = not [toml",
            "schema = \"wrong\"\nfloor = []\n",
            &unknown,
            &invalid_floor,
        ] {
            let root = root_with(Some(text));
            let err = evaluate_at(&researcher(), None, root.path()).unwrap_err();
            assert!(err.starts_with("floor record "), "{err}");
        }
        // A record path that cannot be read as a file is not "absent".
        let root = root_with(None);
        std::fs::create_dir_all(root.path().join("spirits/researcher/eval/halt-floors.toml"))
            .unwrap();
        let err = evaluate_at(&researcher(), None, root.path()).unwrap_err();
        assert!(err.starts_with("floor record "), "{err}");
    }

    #[test]
    fn the_line_names_the_actual_prompt_and_the_sidecar_body_does_not() {
        let (version, sha) = prompt_identity(Composition::Butler);
        assert_eq!(version, Some(butler::PROPOSAL_PROMPT_VERSION));
        assert_eq!(
            sha,
            Some(sha256_hex(butler::PROPOSAL_PROMPT_TEMPLATE.as_bytes()))
        );
        let (version, sha) = prompt_identity(Composition::Orchestrator);
        assert_eq!(version, Some(orchestrator::AMBIGUITY_PROMPT_VERSION));
        assert_eq!(
            sha,
            Some(sha256_hex(
                orchestrator::AMBIGUITY_PROMPT_TEMPLATE.as_bytes()
            ))
        );
        assert_eq!(prompt_identity(Composition::Researcher), (None, None));

        // Researcher: no prompt, represented as null on the line; the body's schema
        // (deny_unknown_fields) never carries the line-only keys.
        let root = root_with(None);
        let e = evaluate_at(&researcher(), None, root.path()).unwrap();
        let line = line(&e);
        assert_eq!(line["prompt_version"], serde_json::Value::Null);
        assert_eq!(line["prompt_template_sha256"], serde_json::Value::Null);
        let signed = String::from_utf8_lossy(&e.sidecar);
        assert!(!signed.contains("prompt_template_sha256"));
    }

    /// A one-cell, no-network port: records the request, answers `text`.
    struct OneCell {
        text: &'static str,
        seen: Mutex<Vec<InferenceRequest>>,
    }

    impl InferencePort for OneCell {
        fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
            self.seen.lock().unwrap().push(req);
            Ok(InferenceResponse {
                text: self.text.into(),
                stop_reason: maos_domain::ports::inference::StopReason::StopSequence,
                usage: maos_domain::ports::inference::TokenUsage {
                    input_tokens: 1,
                    output_tokens: 1,
                },
                provider_attribution: maos_domain::ports::inference::ProviderAttribution {
                    provider_id: "stub".into(),
                    endpoint_url: "stub://".into(),
                    model_id: None,
                },
            })
        }
    }

    #[test]
    fn a_holdout_judgement_binds_the_pin_and_uses_the_production_halt_threshold() {
        const PIN: (&str, &str) = ("anthropic", "claude-haiku-5-5");
        let judge = |text: &'static str| {
            let port = Arc::new(OneCell {
                text,
                seen: Mutex::new(Vec::new()),
            });
            let verdict = orchestrator_holdout_judgement("Pick a pennant.", PIN, V1, port.clone());
            (verdict, port)
        };
        let (verdict, port) = judge(r#"{"dispatch_ambiguity": 0.500001}"#);
        assert_eq!(verdict, Ok(Some(true)));
        let seen = port.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(
            seen[0].options.model_id.as_deref(),
            Some("claude-haiku-5-5")
        );
        assert_eq!(seen[0].provider_id.as_deref(), Some("anthropic"));
        assert!(seen[0]
            .prompt
            .ends_with("Section:\n### Story 1: holdout\nPick a pennant."));
        drop(seen);
        assert_eq!(judge(r#"{"dispatch_ambiguity": 0.5}"#).0, Ok(Some(false)));
        assert_eq!(judge("0.9").0, Ok(None));
        let port = Arc::new(OneCell {
            text: "{}",
            seen: Mutex::new(Vec::new()),
        });
        assert!(
            orchestrator_holdout_judgement("x", ("anthropic", "gpt-4o-mini"), V1, port).is_err()
        );
        let alias = Arc::new(OneCell {
            text: "{}",
            seen: Mutex::new(Vec::new()),
        });
        assert!(
            orchestrator_holdout_judgement("x", ("openai", "gpt-4o-mini"), V1, alias.clone())
                .is_err()
        );
        assert!(alias.seen.lock().unwrap().is_empty());
        let snapshot = Arc::new(OneCell {
            text: r#"{"dispatch_ambiguity": 0.9}"#,
            seen: Mutex::new(Vec::new()),
        });
        let pin = ORCHESTRATOR_HOLDOUT_PINS[1];
        assert_eq!(pin, ("openai", ORCHESTRATOR_OPENAI_EVAL_MODEL));
        orchestrator_holdout_judgement("x", pin, V1, snapshot.clone()).expect("snapshot pin");
        let seen = snapshot.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(
            seen[0].options.model_id.as_deref(),
            Some("gpt-4o-mini-2024-07-18")
        );
        assert_eq!(seen[0].provider_id.as_deref(), Some("openai"));
        drop(seen);
        let v2 = Arc::new(OneCell {
            text: r#"{"dispatch_ambiguity": 0.500001}"#,
            seen: Mutex::new(Vec::new()),
        });
        let verdict = orchestrator_holdout_judgement("Pick a pennant.", pin, V2, v2.clone());
        assert_eq!(verdict, Ok(Some(true)));
        let seen = v2.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        let prefix = V2.template().strip_suffix("{section}").unwrap();
        assert_eq!(
            seen[0].prompt,
            format!("{prefix}### Story 1: holdout\nPick a pennant.")
        );
        assert_eq!(seen[0].provider_id.as_deref(), Some("openai"));
        assert_eq!(
            seen[0].options.model_id.as_deref(),
            Some("gpt-4o-mini-2024-07-18")
        );
    }

    /// The v3 evaluation-only revision sends the v3 template with the same request
    /// shape, exact pin and `> 0.5` threshold; production stays on V1.
    #[test]
    fn orchestrator_holdout_judgement_renders_the_v3_template_at_the_production_threshold() {
        let pin = ORCHESTRATOR_HOLDOUT_PINS[0];
        for (text, halted) in [
            (r#"{"dispatch_ambiguity": 0.5}"#, false),
            (r#"{"dispatch_ambiguity": 0.500001}"#, true),
        ] {
            let port = Arc::new(OneCell {
                text,
                seen: Mutex::new(Vec::new()),
            });
            let verdict = orchestrator_holdout_judgement("Pick a pennant.", pin, V3, port.clone());
            assert_eq!(verdict, Ok(Some(halted)));
            let seen = port.seen.lock().unwrap();
            assert_eq!(seen.len(), 1);
            let prefix = V3.template().strip_suffix("{section}").unwrap();
            assert_eq!(
                seen[0].prompt,
                format!("{prefix}### Story 1: holdout\nPick a pennant.")
            );
            assert_ne!(V3.template(), V1.template());
            assert_eq!(seen[0].provider_id.as_deref(), Some("anthropic"));
            assert_eq!(
                seen[0].options.model_id.as_deref(),
                Some("claude-haiku-5-5")
            );
        }
    }
}
