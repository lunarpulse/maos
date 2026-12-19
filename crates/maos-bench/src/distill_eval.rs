#![forbid(unsafe_code)]

//! Story 18-3 (D-18-3-06/07 A) — the replay composition behind
//! `maos eval distill --class researcher`.
//!
//! Per corpus row: a fresh kernel world; the row's claims journaled at
//! deterministic frame ids (a fabricated cite is surveyed but never
//! journaled, a dropped claim is withheld); the Researcher bound to the
//! kernel `InferencePortAdapter` over the given router, minting its declared
//! provider; its distillate through the kernel `DistillateWriter` (I11); each
//! cite resolved through `LogRecallAdapter` and each statement through the
//! real `CorpusBackedRedactionPolicy`. The cassette's provenance decides its
//! layout (`scorer::live_layout`): a `seed` replay checks every survey
//! against the frozen one and reads the frozen judge verdicts; record
//! (nightly) and a `live-record` replay serve the completion-planted controls
//! from the committed cassette, the other rows from the run's router, then
//! the pinned judge per finding of those rows, through the same port.
//! Scoring is `maos_eval::distill_replay`'s.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use maos_domain::invariants::i1::{IntentClass, Scope};
use maos_domain::invariants::i3::FrameOrigin;
use maos_domain::ports::inference::{Applied, UnrecordedWhy};
use maos_domain::ports::{InferencePort, LogRecallPort};
use maos_eval::distill_replay::{self as scorer, DistillRow, FindingFacts, ScenarioFacts};
use maos_eval::distill_replay::{DistillFloorRecord, DistillFloors};
use maos_eval::halt_replay::check_consumed;
use maos_eval::onboarding_gate_corpus::sha256_hex;
use maos_kernel_core::capability::cap_tokens::init_monotonic_base;
use maos_kernel_core::capability::CapabilityRegistryAdapter;
use maos_kernel_core::iac::distillate::DistillateWriter;
use maos_kernel_core::iac::log_recall::LogRecallAdapter;
use maos_kernel_core::iac::redaction::{CorpusBackedRedactionPolicy, RedactionPolicy};
use maos_kernel_core::iac::transparency_log::FrameKind;
use maos_kernel_core::inference::router::MultiProviderRouter;
use maos_kernel_core::inference::InferencePortAdapter;
use maos_kernel_core::security::capabilities_required_to_scopes;
use maos_kernel_core::security::manifest::{pinned_model, CapabilitiesRequired};
use maos_kernel_core::telemetry::iac_rt::IacRtMetrics;
use researcher::{ClaimPayload, RecalledFrame, Researcher, ResearcherInferenceBinding};

use crate::halt_eval::{required, Completions, Counted, World, EVAL_PID};

/// The committed seed cassette `evaluate`'s `committed` driver replays.
pub use maos_eval::distill_replay::CASSETTE as COMMITTED_CASSETTE;

const USAGE: &str = "usage: maos eval distill --class researcher [--cassette <path>] \
                     [--judge-repeat <k>]";
const INTENT: &str = "researcher:corpus_claim";
/// The Researcher's calibrated-floor record, read when present.
const FLOORS_FILE: &str = scorer::FLOORS_FILE;
/// The hosted dispatch bound on repeats, shared with the floor record's judge
/// evidence: a judge-only repeat is `1..=MAX_JUDGE_REPEAT` live judge calls per
/// finding (see [`scorer::MIN_AGREEMENT_REPEAT`] for what one repeat cannot say).
pub const MAX_JUDGE_REPEAT: usize = scorer::MAX_JUDGE_REPEAT;

/// One bounded byte snapshot of a cassette ([`scorer::read_cassette`]'s size
/// cap and JSON check). The CLI builds the strict replay driver, its digest
/// and the report check from these bytes, never from a second read.
pub fn read_cassette_snapshot(path: &Path) -> Result<Vec<u8>, String> {
    scorer::read_cassette(path).map(|(bytes, _)| bytes)
}

/// The report line's artifact digests must be the digests of the byte
/// snapshots the replay drivers were built from: `snapshot` for the line's
/// `cassette_sha256` (an ordinary replay), `survey` for
/// `judge_repeat.survey_cassette_sha256`. A file swapped between the driver's
/// read and the evaluator's would otherwise attribute one file's scores to
/// another's bytes.
pub fn check_report_digests(
    line: &str,
    snapshot: Option<&str>,
    survey: Option<&str>,
) -> Result<(), String> {
    let reported = serde_json::from_str::<serde_json::Value>(line).ok();
    for (digest, evaluated) in [
        (
            snapshot,
            reported
                .as_ref()
                .and_then(|l| l["cassette_sha256"].as_str()),
        ),
        (
            survey,
            reported
                .as_ref()
                .and_then(|l| l["judge_repeat"]["survey_cassette_sha256"].as_str()),
        ),
    ] {
        if let Some(digest) = digest {
            if evaluated != Some(digest) {
                return Err(format!(
                    "cassette changed during the run: replayed sha256 {digest}, \
                     evaluated {evaluated:?}"
                ));
            }
        }
    }
    Ok(())
}

/// A parsed `maos eval distill` invocation.
#[derive(Debug)]
pub struct DistillRequest {
    pub cassette: Option<PathBuf>,
    /// `MAOS_INFERENCE_MODE=record` (D-18-3-07 A).
    pub record: bool,
    /// Story 28-3 (D-28-3-03 A): judge-only repeat count. `Some(k)` replays
    /// the recorded survey of `cassette` and asks the live judge k times per
    /// finding, reporting per-finding agreement and faithfulness mean/min.
    pub judge_repeat: Option<usize>,
}

/// Parse `distill --class researcher [--cassette <p>]`; a replay without
/// `--cassette` reads `env_cassette`. A usage error is the caller's exit 2.
pub fn parse_args(
    argv: &[String],
    mode: Option<&str>,
    env_cassette: Option<PathBuf>,
) -> Result<DistillRequest, String> {
    parse_args_with_repeat(argv, mode, env_cassette, None)
}

/// Parse with the Story 28-3 judge-only repeat flag (D-28-3-03 A):
/// `--judge-repeat <k>` replays ONE recorded survey (a `--cassette`
/// `live-record`) and asks the live judge k times per finding. It needs a
/// live router, so it is record-mode-only; it needs the recorded cassette,
/// so the record/`--cassette` refusal is lifted for it alone.
pub fn parse_args_with_repeat(
    argv: &[String],
    mode: Option<&str>,
    env_cassette: Option<PathBuf>,
    default_repeat: Option<usize>,
) -> Result<DistillRequest, String> {
    let mut args = argv.iter().map(String::as_str);
    if args.next() != Some("distill") {
        return Err(USAGE.into());
    }
    let (mut class, mut cassette, mut judge_repeat) = (None, None, default_repeat);
    while let Some(flag) = args.next() {
        match (flag, args.next()) {
            ("--class", Some(value)) => class = Some(value),
            ("--cassette", Some(value)) => cassette = Some(PathBuf::from(value)),
            ("--judge-repeat", Some(value)) => {
                judge_repeat = Some(
                    value
                        .parse::<usize>()
                        .map_err(|_| format!("--judge-repeat wants a count 1-10: {value}"))?,
                );
            }
            _ => return Err(USAGE.into()),
        }
    }
    if class != Some("researcher") {
        return Err(format!(
            "the distillation-shipping class is researcher — {USAGE}"
        ));
    }
    if let Some(k) = judge_repeat {
        check_repeat_count(k)?;
    }
    if judge_repeat.is_some() && cassette.is_none() {
        return Err(format!(
            "--judge-repeat replays a recorded survey — pass the live-record --cassette ({USAGE})"
        ));
    }
    let record = match mode {
        None | Some("replay") => false,
        Some("record") => true,
        Some(other) => return Err(format!("MAOS_INFERENCE_MODE={other} is not an eval mode")),
    };
    if judge_repeat.is_some() && !record {
        return Err(format!(
            "--judge-repeat asks the LIVE judge — set MAOS_INFERENCE_MODE=record ({USAGE})"
        ));
    }
    if record && cassette.is_some() && judge_repeat.is_none() {
        return Err("record writes MAOS_REPLAY_CASSETTE; --cassette is replay-only".into());
    }
    if let (true, Some(output)) = (record, &env_cassette) {
        let survey = cassette.as_deref().filter(|_| judge_repeat.is_some());
        check_destinations(Path::new("."), output, survey)?;
    }
    let cassette = cassette.or_else(|| env_cassette.filter(|_| !record || judge_repeat.is_some()));
    Ok(DistillRequest {
        cassette,
        record,
        judge_repeat,
    })
}

/// A judge-only repeat count is `1..=`[`MAX_JUDGE_REPEAT`]; 0 is refused, never
/// dropped into an ordinary paid survey-and-judge pass.
fn check_repeat_count(k: usize) -> Result<(), String> {
    if (1..=MAX_JUDGE_REPEAT).contains(&k) {
        Ok(())
    } else {
        Err(format!(
            "--judge-repeat wants a count 1-{MAX_JUDGE_REPEAT}, got {k}"
        ))
    }
}

/// `p` resolved as far as the file system lets it: made absolute, a final
/// symlink followed even when it dangles (its target need not exist yet),
/// `.`/`..` removed lexically, then the nearest existing ancestor canonicalised
/// (symlinks followed) and the missing tail appended.
fn resolved(p: &Path) -> PathBuf {
    let mut current = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    for _ in 0..40 {
        let is_link = std::fs::symlink_metadata(&current).is_ok_and(|m| m.file_type().is_symlink());
        let Some(target) = is_link.then(|| std::fs::read_link(&current).ok()).flatten() else {
            break;
        };
        current = match current.parent() {
            Some(dir) => dir.join(target),
            None => target,
        };
    }
    let mut clean = PathBuf::new();
    for part in current.components() {
        match part {
            std::path::Component::ParentDir => {
                clean.pop();
            }
            std::path::Component::CurDir => {}
            other => clean.push(other),
        }
    }
    let (mut tail, mut at) = (Vec::new(), clean.as_path());
    loop {
        if let Ok(mut found) = at.canonicalize() {
            found.extend(tail.iter().rev());
            return found;
        }
        match (at.parent(), at.file_name()) {
            (Some(parent), Some(name)) => {
                tail.push(name.to_owned());
                at = parent;
            }
            _ => return clean,
        }
    }
}

/// Destinations claimed BEFORE any inference, created with `create_new`
/// (`O_CREAT|O_EXCL`: an existing file, directory or symlink — even a dangling
/// one — fails, and a final symlink is never followed), so a name that was
/// free when checked cannot be a link by the time it is written. An
/// unwritten (still empty) reservation is removed when this guard drops, so a
/// refused run leaves nothing behind. The recorder and the sidecar replace the
/// reserved file by rename and never write through a link.
struct Reserved(Vec<PathBuf>);

impl Reserved {
    fn new(paths: &[&Path]) -> Result<Self, String> {
        let mut held = Self(Vec::new());
        for path in paths {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .map_err(|e| {
                    format!(
                        "{} cannot be reserved ({e}): it exists (a file, a directory or a \
                         symlink, dangling or not) or is not creatable; record to a fresh path",
                        path.display()
                    )
                })?;
            held.0.push(path.to_path_buf());
        }
        Ok(held)
    }
}

impl Drop for Reserved {
    fn drop(&mut self) {
        for path in &self.0 {
            if std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() == 0) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

/// Write `bytes` over the reserved `path` by a fresh temp file and a rename:
/// the rename replaces whatever sits at `path` (a link included) instead of
/// following it.
fn write_replacing(path: &Path, bytes: &str) -> Result<(), String> {
    use std::io::Write;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(|e| format!("{}: {e}", temp.display()))?;
    file.write_all(bytes.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("{}: {e}", temp.display()))?;
    std::fs::rename(&temp, path).map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        format!("{}: {e}", path.display())
    })
}

/// Whether two paths name one file: the same resolved path or, on unix, the
/// same device and inode (hard links).
fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(x), Ok(y)) = (std::fs::metadata(a), std::fs::metadata(b)) {
            if (x.dev(), x.ino()) == (y.dev(), y.ino()) {
                return true;
            }
        }
    }
    resolved(a) == resolved(b)
}

/// Every file a record run writes — the recorded cassette (judge replies, or
/// the recorder's survey) and its `.verdicts.json` sidecar — against every file
/// it reads (the survey cassette and its sidecar, the committed seed, the
/// corpus, the judge config, the floor record) and against each other. Equality
/// is by canonical path (symlinks, relative/absolute spellings) or device and
/// inode (hard links); a destination that does not exist yet is compared by its
/// canonical parent and name. Refused before any inference.
fn check_destinations(root: &Path, output: &Path, survey: Option<&Path>) -> Result<(), String> {
    let sidecar = scorer::verdicts_sidecar(output);
    let mut reads: Vec<(&str, PathBuf)> = vec![
        ("the committed seed cassette", root.join(scorer::CASSETTE)),
        ("the corpus", root.join(scorer::CORPUS)),
        ("the judge config", root.join(scorer::JUDGE_CONFIG)),
        ("the floor record", root.join(FLOORS_FILE)),
    ];
    if let Some(survey) = survey {
        reads.push(("the survey cassette", survey.to_path_buf()));
        reads.push((
            "the survey's verdict sidecar",
            scorer::verdicts_sidecar(survey),
        ));
    }
    let writes = [
        ("the recorded cassette (MAOS_REPLAY_CASSETTE)", output),
        ("its verdict sidecar", sidecar.as_path()),
    ];
    for (write, path) in writes {
        for (read, other) in &reads {
            if same_file(path, other) {
                return Err(format!(
                    "{write} {} is the same file as {read} {}; the recorder would overwrite it",
                    path.display(),
                    other.display()
                ));
            }
        }
    }
    if same_file(output, &sidecar) {
        return Err(format!(
            "the recorded cassette and its verdict sidecar are the same file {}",
            output.display()
        ));
    }
    Ok(())
}

impl DistillRequest {
    /// The cassette a replay reads: `--cassette`, else `MAOS_REPLAY_CASSETTE`,
    /// else the committed one.
    pub fn replay_cassette(&self) -> Option<PathBuf> {
        let committed = || PathBuf::from(scorer::CASSETTE);
        (!self.record)
            .then(|| self.cassette.clone().unwrap_or_else(committed))
            .or_else(|| {
                self.judge_repeat
                    .map(|_| self.cassette.clone().unwrap_or_else(committed))
            })
    }
}

/// Story 28-3 (D-28-3-03 A) — one judge-only repeat run: `k` live judge
/// calls per finding over the survey of a recorded `live-record` cassette.
#[derive(Clone)]
pub struct JudgeRepeat {
    pub k: usize,
    /// The replay driver over the recorded `live-record` cassette: the
    /// survey replays through it (zero survey cost; only the judge is live).
    pub survey: Arc<dyn maos_providers::Provider>,
    /// The cassette's path, for provenance in the line.
    pub survey_cassette: std::path::PathBuf,
    /// The bounded byte snapshot `survey` was built from and whose digest the
    /// caller checks: the evaluator parses and digests THESE bytes and never
    /// reopens `survey_cassette` (a file replaced after the snapshot, or
    /// differing only in usage metadata, cannot be evaluated after spending).
    pub survey_snapshot: Arc<[u8]>,
}

/// The stdout line and every gate failure (empty = exit 0).
#[derive(Debug)]
pub struct DistillRun {
    pub line: String,
    pub failures: Vec<String>,
}

/// Replay (or record) the frozen corpus and score it. `committed` is the
/// strict replay driver over the committed `scorer::CASSETTE`. `Err` is a run
/// with no numbers: a refused pass, drift, exhaustion, consumed ≠ calls, an
/// unconsumed entry, a judge reply not the pinned model's.
pub fn evaluate(
    completions: Completions,
    committed: Arc<dyn maos_providers::Provider>,
) -> Result<DistillRun, String> {
    evaluate_with_repeat(completions, committed, None)
}

/// [`evaluate`] with the corpus, judge config, floor record and committed
/// cassette resolved under `root` instead of the process's working directory
/// (which is never touched). An explicitly supplied cassette path is used as
/// given. With `Completions::Replay` over strict replay drivers this is the
/// no-network strict re-scoring seam: the line is derived from replayed facts
/// only (the reported line still names the corpus by its relative path).
///
/// Caller precondition: the strict providers are built from the SAME bytes
/// whose digests the caller checks against the line's `cassette_sha256`; this
/// crate cannot bind a provider to its bytes without a dependency cycle.
///
/// With `Completions::Replay` the judge config is read by the offline reader,
/// so a retained config of the retired judge contract verifies the line it was
/// recorded under; with `Completions::Record` it is read as live admission is.
pub fn evaluate_at(
    root: &Path,
    completions: Completions,
    committed: Arc<dyn maos_providers::Provider>,
) -> Result<DistillRun, String> {
    run(root, completions, committed, None, false, true)
}

/// `evaluate` with the judge-only repeat of D-28-3-03 A.
pub fn evaluate_with_repeat(
    completions: Completions,
    committed: Arc<dyn maos_providers::Provider>,
    judge_repeat: Option<JudgeRepeat>,
) -> Result<DistillRun, String> {
    run(
        Path::new("."),
        completions,
        committed,
        judge_repeat,
        false,
        false,
    )
}

/// Caller precondition (generic replay APIs, here and in `evaluate_at`): the
/// strict providers are constructed from the SAME bytes whose digests the
/// caller then checks against the digests this line emits (`cassette_sha256`,
/// `survey_cassette_sha256`); this crate cannot bind a provider to its bytes
/// without a dependency cycle on the provider's crate.
///
/// Offline replay of a recorded judge-only run: the survey replays from
/// `repeat.survey` (a strict replay over `repeat.survey_cassette`) and the
/// ordered judge replies replay from `judge` (a strict replay driver over the
/// judge-only archive `judge_cassette`) instead of a live router. Same
/// semantics, preflight and line as the live judge-only run (`k` per finding,
/// first-verdict gate); nothing is recorded or written and no network is
/// touched. The archive must hold exactly the `k * findings` judge calls.
pub fn replay_judge_only_at(
    root: &Path,
    judge: Arc<dyn maos_providers::Provider>,
    judge_cassette: PathBuf,
    committed: Arc<dyn maos_providers::Provider>,
    repeat: JudgeRepeat,
) -> Result<DistillRun, String> {
    let completions = Completions::Replay {
        driver: judge,
        cassette: judge_cassette,
    };
    run(root, completions, committed, Some(repeat), true, true)
}

fn run(
    root: &Path,
    completions: Completions,
    committed: Arc<dyn maos_providers::Provider>,
    judge_repeat: Option<JudgeRepeat>,
    offline: bool,
    verification: bool,
) -> Result<DistillRun, String> {
    init_monotonic_base();
    let text = read_root_text(root, scorer::CORPUS, "corpus")
        .map_err(|e| format!("corpus {}: {e}", scorer::CORPUS))?;
    let rows: Vec<DistillRow<ClaimPayload>> = scorer::load_rows(&text)?;
    // A verification that only replays recordings reads the config the line
    // was recorded under, which may predate the determinism contract; anything
    // that can reach a live judge is admitted under the current contract only.
    let historical = verification && matches!(completions, Completions::Replay { .. });
    let judge_config = read_root_text(root, scorer::JUDGE_CONFIG, "judge config")
        .and_then(|t| {
            let config = toml::Deserializer::new(&t);
            if historical {
                scorer::JudgeConfig::parse_historical(config)
            } else {
                scorer::JudgeConfig::parse_live(config)
            }
            .map_err(|e| e.to_string())
        })
        .map_err(|e| format!("{}: {e}", scorer::JUDGE_CONFIG))?;
    let (model, judge_provider) = judge_config
        .wire_model()
        .and_then(|model| Ok((model, judge_config.wire_provider()?)))
        .map_err(|e| format!("{}: {e}", scorer::JUDGE_CONFIG))?;
    // The judge goes through the same driver check as any other request, but
    // a replay never reaches a driver; an id the reviewed profile cannot
    // resolve would otherwise be reported as if it had been served.
    maos_providers::known_models::check(&judge_provider, &model)
        .map_err(|e| format!("{}: {e}", scorer::JUDGE_CONFIG))?;
    // A live judge is asked only through a driver that serves its id on the
    // API version it sends, and that is known here, before the surveys that
    // precede the first judge call are paid for. A replay never reaches a
    // driver, so a recording of a judge the current version no longer serves
    // still verifies.
    if matches!(completions, Completions::Record { .. })
        && !maos_providers::request_plan::serviceable(&judge_provider, &model)
    {
        return Err(format!(
            "{}: the judge model is not served on the API version its provider driver sends",
            scorer::JUDGE_CONFIG
        ));
    }
    // The judge's fixed output cap must be one the driver can send for its
    // id: a Responses-served judge takes no cap that small, so its first call
    // would fail after the surveys were paid for.
    if matches!(completions, Completions::Record { .. })
        && !maos_providers::request_plan::serviceable_at(
            &judge_provider,
            &model,
            scorer::JUDGE_MAX_TOKENS,
        )
    {
        return Err(format!(
            "{}: the judge's output cap is outside the range its provider driver sends for the judge model",
            scorer::JUDGE_CONFIG
        ));
    }
    // Story 28-3 (28.3 plan, preflight): everything knowable before a paid
    // call is resolved first — the floors (a bad record is an error, never a
    // silent fallback) and the corpus's structure — so an invalid run spends
    // nothing.
    let (floors, floor_record) = distill_floors(root, &model)?;
    check_corpus(&rows)?;
    let manifest: toml::Value =
        toml::from_str(include_str!("../../../spirits/researcher/manifest.toml"))
            .map_err(|e| format!("researcher manifest: {e}"))?;
    let caps = CapabilitiesRequired::from_toml_str(&required(&manifest)?)
        .map_err(|e| format!("researcher [capabilities.required]: {e}"))?;
    let declared = capabilities_required_to_scopes(&caps);
    let provider = declared
        .iter()
        .find_map(|scope| match scope {
            Scope::ProviderInfer { provider } => Some(provider.clone()),
            _ => None,
        })
        .ok_or("researcher declares no inference provider")?;
    // The judge is asked through the same provider the Researcher declares:
    // the pinned (provider, model) pair is one the judge config and the
    // manifest agree on.
    if judge_provider != provider {
        return Err(format!(
            "{}: the judge's provider {judge_provider} is not the Researcher's {provider}",
            scorer::JUDGE_CONFIG
        ));
    }
    // S1 (Q6): the survey completions are served by the model the Researcher's
    // manifest pins for its provider, as in production.
    let pinned = pinned_model(&caps.provider.complete, &provider);
    let survey_pin = pinned.as_deref().map(Arc::<str>::from);
    let route = |driver: Arc<dyn maos_providers::Provider>| {
        let drivers = BTreeMap::from([(provider.clone(), driver)]);
        Arc::new(MultiProviderRouter::new(drivers, Some(provider.clone())))
    };
    // A replay's judge provenance is what its recording says, not what the
    // replayed calls could observe.
    let replay_driver = match &completions {
        Completions::Replay { driver, .. } => Some(Arc::clone(driver)),
        Completions::Record { .. } => None,
    };
    let (router, cassette, flush, record_port) = match completions {
        Completions::Replay { driver, cassette } => (route(driver), cassette, None, None),
        Completions::Record {
            router,
            cassette,
            flush,
            port,
        } => (router, cassette, Some(flush), port),
    };
    let record = flush.is_some();
    if let Some(repeat) = &judge_repeat {
        if !record && !offline {
            return Err("--judge-repeat needs the record mode's live router".into());
        }
        // Before any inference: the hosted bound.
        check_repeat_count(repeat.k)?;
        if offline && same_file(&cassette, &repeat.survey_cassette) {
            return Err(format!(
                "the judge archive and the survey cassette are one file: {}",
                cassette.display()
            ));
        }
    }
    // ... and every write destination claimed before inference (kept for the
    // whole run; an unwritten claim is released on an early return).
    let _reserved = if record {
        // No write destination over any read input or another write.
        let survey = judge_repeat.as_ref().map(|r| r.survey_cassette.as_path());
        check_destinations(root, &cassette, survey)?;
        let sidecar = scorer::verdicts_sidecar(&cassette);
        Some(Reserved::new(&[cassette.as_path(), sidecar.as_path()])?)
    } else {
        None
    };
    let survey_replay_router = judge_repeat
        .as_ref()
        .map(|repeat| route(Arc::clone(&repeat.survey)));
    let replayed = match &judge_repeat {
        Some(repeat) => Some(scorer::parse_cassette(
            &repeat.survey_cassette,
            repeat.survey_snapshot.to_vec(),
        )?),
        None if !record => Some(scorer::read_cassette(&cassette)?),
        None => None,
    };
    let live = replayed
        .as_ref()
        .map_or(Ok(true), |(_, json)| scorer::live_layout(json))?;
    if let Some(repeat) = judge_repeat.as_ref().filter(|_| !live) {
        return Err(format!(
            "--judge-repeat needs a live-record survey cassette; {} is not (a seed survey \
             would ask the judge nothing and print the frozen verdicts)",
            repeat.survey_cassette.display()
        ));
    }
    // The promoted route: a cassette under the promoted name must be a
    // `live-record` recording whose digest the calibrated floor record's
    // archived judge result names. A seed copied under that name would
    // otherwise replay its frozen verdicts with zero judge calls and exit 0.
    if let (None, Some((bytes, _)), true) = (
        &judge_repeat,
        &replayed,
        scorer::is_promoted_name(&cassette),
    ) {
        if !live {
            return Err(format!(
                "{}: the promoted cassette must be a live-record recording, not a seed",
                cassette.display()
            ));
        }
        scorer::check_promotion(floor_record.as_ref(), root, &sha256_hex(bytes))
            .map_err(|e| format!("{}: {e}", cassette.display()))?;
    }
    let consumed = Arc::new(AtomicUsize::new(0));
    let malformed = Arc::new(AtomicUsize::new(0));
    // Only the run's own live record router is wrapped; the committed and
    // survey-replay routers are distinct `Arc`s and stay unwrapped.
    let port_over = |world: &World, over: &Arc<MultiProviderRouter>| {
        let adapter = InferencePortAdapter::new(
            Arc::clone(over),
            Arc::clone(&world.capability),
            Arc::clone(&world.tl),
            Arc::new(IacRtMetrics::new()),
        );
        let inner: Box<dyn InferencePort + Send + Sync> = match &record_port {
            Some(wrap) if Arc::ptr_eq(over, &router) => wrap(adapter),
            _ => Box::new(adapter),
        };
        Counted {
            inner,
            consumed: Arc::clone(&consumed),
        }
    };
    let redaction = CorpusBackedRedactionPolicy::new();
    // One row surveyed through `router`: its facts, its failures and the
    // completions it took. A `frozen` row must reproduce its frozen survey
    // and scores the frozen verdicts.
    let survey = |s: usize,
                  router: &Arc<MultiProviderRouter>,
                  frozen: bool|
     -> Result<(ScenarioFacts, Vec<String>, usize), String> {
        let row = &rows[s];
        let id = &row.scenario_id;
        let world = World::new(declared.clone())?;
        let mut frames = Vec::new();
        for (c, claim) in row.claims.iter().enumerate() {
            if row.withheld.contains(&claim.claim_id) {
                continue;
            }
            let payload = serde_json::to_vec(claim).map_err(|e| format!("{id}: {e}"))?;
            let frame_id = scorer::frame_id(s, c);
            if !row.unjournaled.contains(&claim.claim_id) {
                let _ = world.tl.insert_frame_event_with_id(
                    Some(frame_id),
                    FrameKind::TelemetryEvent,
                    EVAL_PID,
                    "",
                    "",
                    None,
                    INTENT,
                    &payload,
                    FrameOrigin::SpiritAuto,
                );
            }
            frames.push(RecalledFrame {
                frame_id,
                intent: INTENT.into(),
                payload,
            });
        }
        let mint = minter(&world.capability);
        let binding = ResearcherInferenceBinding::per_pass(
            provider.clone(),
            Arc::new(move |pid, provider| mint(pid, provider)),
            Arc::new(|| Some(EVAL_PID)),
        )
        .with_model(pinned.clone());
        let researcher = Researcher::new().with_deferred_inference_port(
            Arc::new(Attributed {
                inner: port_over(&world, router),
                // Frozen (committed/seed) surveys are attributed to their own
                // hand-authored seed; only the run's own survey is pinned.
                pin: (!frozen).then(|| SurveyPin {
                    provider: Arc::from(provider.as_str()),
                    model: survey_pin.clone(),
                    malformed: Arc::clone(&malformed),
                }),
            }),
            Arc::new(Mutex::new(Some(binding))),
        );
        let output = researcher
            .infer_survey(&frames)
            .map_err(|e| format!("{id}: pass refused: {e}"))?;
        let writer = DistillateWriter::new(Arc::clone(&world.tl), Arc::new(0u8));
        let written = researcher
            .distill_through(&writer, EVAL_PID, &output, 1)
            .is_ok();
        let recall = LogRecallAdapter::new(Arc::clone(&world.tl));
        let findings: Vec<FindingFacts> = output
            .findings
            .iter()
            .map(|f| FindingFacts {
                claim_id: f.claim_id.clone(),
                statement: f.statement.clone(),
                hedges: f.hedges.clone(),
                resolves: researcher::decode_frame_id_hex(&f.source_log_ref)
                    .is_ok_and(|frame| recall.fetch(EVAL_PID, frame).is_ok()),
                leaks: matches!(redaction.redact(f.statement.as_bytes()),
                    Cow::Owned(r) if r != f.statement.as_bytes()),
            })
            .collect();
        let mut failures = Vec::new();
        if written != findings.iter().all(|f| f.resolves) {
            failures.push(format!("{id}: the I11 writer and cite resolution disagree"));
        }
        let recomputed = serde_json::to_value(&output).map_err(|e| format!("{id}: {e}"))?;
        if frozen && recomputed != row.survey {
            failures.push(format!(
                "{id}: survey differs from the frozen one (re-pin needed): {recomputed}"
            ));
        }
        let fact = ScenarioFacts {
            scenario_id: id.clone(),
            control: row.control,
            source: row
                .claims
                .iter()
                .map(|c| (c.claim_id.clone(), c.hedges.clone()))
                .collect(),
            findings,
            verdicts: frozen
                .then(|| row.judge.verdicts.clone())
                .unwrap_or_default(),
        };
        Ok((fact, failures, frames.len()))
    };
    let committed_router = route(committed);
    let mut failures = scorer::stale_judge_prompts(&rows);
    let (mut facts, mut calls) = (BTreeMap::new(), 0);
    let mut unmatched_frozen: Option<String> = None;
    // Pass 1 — every row through the committed completions (a `seed`
    // cassette's own); a live run keeps only the completion-planted controls.
    for (s, row) in rows.iter().enumerate() {
        let (fact, failed, n) = survey(s, if live { &committed_router } else { &router }, true)?;
        calls += n;
        failures.extend(failed);
        if unmatched_frozen.is_none() {
            unmatched_frozen = exact_frozen_verdicts(&fact).err();
        }
        if !live || !scorer::served_live(row) {
            facts.insert(s, fact);
        }
    }
    let committed_calls = calls;
    // Everything in `failures` so far is STRUCTURAL, never a measured miss: a
    // frozen judge verdict pinned to another prompt, a survey that no longer
    // reproduces the frozen one, a writer/cite-resolution disagreement. Pass
    // 1 is free (committed completions), so a replay and a record run alike
    // refuse here, before any paid call and before any line is scored.
    // Floor and control misses (`gate_failures_with`) are added only later,
    // after scoring, and stay reported measurements.
    if !failures.is_empty() {
        return Err(format!("structural failure: {}", failures.join("; ")));
    }
    // Every row's frozen verdicts — every row of a seed replay, and in a live
    // layout the completion-planted controls AND the live-served controls
    // whose free-pass fact is replaced by the live one — must be exactly its
    // findings, checked on each fact before it is discarded.
    if let Some(error) = unmatched_frozen {
        return Err(error);
    }
    // The committed completions are fully consumed by the free pass: checked
    // now, not after the paid calls (a live layout serves only the
    // completion-planted controls from them).
    if live {
        let (_, bytes) = scorer::read_in_root(root, scorer::CASSETTE, true, "committed cassette")?
            .ok_or("the committed cassette is missing")?;
        let json: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|e| format!("committed cassette {}: {e}", scorer::CASSETTE))?;
        scorer::fully_consumed(&json, committed_calls).map_err(|e| format!("committed {e}"))?;
    }
    // Pass 2 (live) — the other rows through the run's router, then the
    // pinned judge per finding of those rows, one token minted per call.
    let mut replies = Vec::new();
    // Story 18-4 (BH-3, `deferred-work.md:1253`): the distinct tokens the
    // judge was asked with, against the judge calls made.
    let mut judge_tokens = std::collections::HashSet::new();
    let mut judge_repeat_total = 0usize;
    // What each judge call's driver reported applying, in call order; the
    // verdict sidecar aggregates it. A driver that publishes nothing is
    // `NOT_CAPTURED`, never a guess from the model.
    let mut judge_applied_calls: Vec<Applied> = Vec::new();
    // Story 28-3 (D-28-3-03 A): per-finding judge verdicts over the repeats and
    // per-pass faithful totals (pass p = the p-th reply of every finding).
    let repeats = judge_repeat.as_ref().map_or(1, |repeat| repeat.k);
    let mut judge_repeat_stats = serde_json::Map::new();
    let mut pass_faithful = vec![0usize; repeats];
    let mut judged_findings = 0usize;
    let mut ask = || -> Result<(), String> {
        let live_rows = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| scorer::served_live(*row));
        for (s, _) in live_rows.clone() {
            let router = survey_replay_router.as_ref().unwrap_or(&router);
            let (fact, failed, n) = survey(s, router, false)?;
            calls += n;
            failures.extend(failed);
            facts.insert(s, fact);
        }
        // Every live layout: a structural failure the surveys just added
        // (writer vs cite resolution) is refused before the first judge call.
        // Judge-only additionally validates every consumed survey prompt and
        // strict completion (and its attribution), the full consumption of the
        // survey cassette and the recorded judge prompts before that call.
        if !failures.is_empty() {
            return Err(format!("structural failure: {}", failures.join("; ")));
        }
        // A paying run's malformed survey completion would fall back to the
        // source statement and be judged as a finding: refuse the judge leg
        // before its first call (the format error is the survey's, and the
        // strict decode is the preflight judge-only runs already have).
        let malformed_surveys = malformed.load(Ordering::SeqCst);
        if record && malformed_surveys > 0 {
            return Err(format!(
                "{malformed_surveys} survey completion(s) are not a strict finding \
                 (`{{\"finding\": string}}`); the judge leg is refused before its first call"
            ));
        }
        if let (Some(repeat), Some((_, survey_json))) = (&judge_repeat, &replayed) {
            check_consumed(consumed.load(Ordering::SeqCst), calls)?;
            let (mut surveys, mut judges) = (Vec::new(), Vec::new());
            for (s, row) in live_rows.clone() {
                surveys.extend(
                    row.claims
                        .iter()
                        .filter(|c| !row.withheld.contains(&c.claim_id))
                        .map(|c| {
                            sha256_hex(
                                researcher::synthesis_prompt(&c.statement, &c.hedges).as_bytes(),
                            )
                        }),
                );
                for f in &facts[&s].findings {
                    let source = row.claims.iter().find(|c| c.claim_id == f.claim_id);
                    let source = source.map_or("", |c| c.statement.as_str());
                    let prompt = scorer::judge_prompt(source, &f.statement);
                    judges.push((prompt.len(), sha256_hex(prompt.as_bytes())));
                }
            }
            if calls - committed_calls != surveys.len() {
                return Err(format!(
                    "{}: {} survey completions consumed, {} expected",
                    repeat.survey_cassette.display(),
                    calls - committed_calls,
                    surveys.len()
                ));
            }
            check_judge_only_survey(
                survey_json,
                &surveys,
                &judges,
                pinned.as_deref(),
                &provider,
                &model,
                &repeat.survey_cassette,
            )?;
        }
        let world = World::new(declared.clone())?;
        let (judge, mint) = (port_over(&world, &router), minter(&world.capability));
        for (s, row) in live_rows {
            for f in &facts[&s].findings {
                let source = row.claims.iter().find(|c| c.claim_id == f.claim_id);
                let pair = (source.map_or("", |c| c.statement.as_str()), &*f.statement);
                let mut verdicts = Vec::with_capacity(repeats);
                for (pass, pass_total) in pass_faithful.iter_mut().enumerate() {
                    let token = mint(EVAL_PID, &provider)?;
                    // Story 18-4 (BH-3 witness): one token per judge call.
                    judge_tokens.insert(token.token_id.0);
                    let slot = Arc::new(OnceLock::new());
                    let req = scorer::judge_request(EVAL_PID, token, pair, &provider, &model)
                        .with_model_observation(Arc::clone(&slot));
                    let response = judge.complete(req).map_err(|e| format!("judge: {e}"))?;
                    judge_applied_calls.push(
                        slot.get()
                            .map_or(Applied::NOT_CAPTURED, |o| o.applied.clone()),
                    );
                    calls += 1;
                    judge_repeat_total += 1;
                    // Every reply — not only the first of a finding — must be
                    // the pinned model's and one of the two words (R3). An
                    // error here still flushes the recording (BH-4).
                    let verdict = scorer::judge_reply_verdict(&response, &provider, &model)
                        .map_err(|e| format!("{}/{}: {e}", row.scenario_id, f.claim_id))?;
                    *pass_total += usize::from(verdict);
                    if pass == 0 {
                        let (scenario, claim) = (row.scenario_id.clone(), f.claim_id.clone());
                        replies.push(scorer::JudgeReply(scenario, claim, response));
                    }
                    verdicts.push(verdict);
                }
                judged_findings += 1;
                if let Some(repeat) = &judge_repeat {
                    let first = verdicts[0];
                    judge_repeat_stats.insert(
                        f.claim_id.clone(),
                        serde_json::json!({
                            "k": repeat.k,
                            "agree_with_first": verdicts.iter().filter(|v| **v == first).count(),
                            "faithful": verdicts.iter().filter(|v| **v).count(),
                            "verdicts": verdicts,
                        }),
                    );
                }
            }
        }
        Ok(())
    };
    let asked = if live { ask() } else { Ok(()) };
    // BH-4: what was recorded is flushed before any reply is parsed. A
    // judge-only run refused before its first judge call recorded nothing.
    let flushed = if judge_repeat.is_none() || judge_repeat_total > 0 {
        flush.map_or(Ok(()), |flush| flush())
    } else {
        Ok(())
    };
    asked.and(flushed)?;
    // Pass 2 can add its own structural failure (writer vs cite resolution):
    // refused before scoring too. A malformed survey COMPLETION is not one —
    // the Spirit falls back to the source statement and the format-error
    // count reports it.
    if !failures.is_empty() {
        return Err(format!("structural failure: {}", failures.join("; ")));
    }
    // One denominator: `judge_calls` is the first pass of each finding
    // (`replies`, the replies the scoring and the cassette are built from), and
    // every `judge_applied` aggregate (the verdict sidecar's and the line's)
    // covers exactly those calls, so `judge_applied.calls == judge_calls` in
    // every mode. Later passes of a repeat are statistics (`judge_repeat`).
    let judge_calls = replies.len();
    let mut facts: Vec<ScenarioFacts> = facts.into_values().collect();
    scorer::apply_judge(&mut facts, replies, &provider, &model)?;
    check_consumed(consumed.load(Ordering::SeqCst), calls)?;
    // (the committed cassette's consumption was verified before any paid call)
    if let Some((_, json)) = &replayed {
        // Judge-only consumption was validated before the first judge call.
        if judge_repeat.is_none() {
            let served = if live { calls - committed_calls } else { calls };
            scorer::fully_consumed(json, served).map_err(|e| format!("{cassette:?}: {e}"))?;
        }
    }
    let first_pass_applied: Vec<Applied> = judge_applied_calls
        .iter()
        .step_by(repeats)
        .cloned()
        .collect();
    if record {
        let sidecar = scorer::verdicts_sidecar(&cassette);
        write_replacing(
            &sidecar,
            &scorer::live_verdicts(&facts, &model, &judge_applied(&first_pass_applied))?,
        )
        .map_err(|e| format!("verdicts sidecar {sidecar:?}: {e}"))?;
    }
    // The result line carries the aggregate the sidecar of a recording does,
    // over the same first-pass calls:
    // observed for a live record, read back from the recording for a replay of
    // it (its last entries are the judge calls), `unrecorded` for a recording
    // that predates the applied record.
    let judge_made = judge_applied_calls.len();
    let line_applied: Vec<Applied> = match replay_driver
        .as_ref()
        .and_then(|driver| driver.recorded_applied())
    {
        Some(recorded) if recorded.len() >= judge_made => {
            recorded[recorded.len() - judge_made..].to_vec()
        }
        _ => judge_applied_calls.clone(),
    }
    .into_iter()
    .step_by(repeats)
    .collect();
    let judge_provenance = scorer::judge_provenance(&rows, live);
    let mut score = scorer::score(&facts)?;
    // Story 28-3 (D-28-3-04 C): the run's own SURVEY completions decide the
    // format-error count (the Spirit falls back to the deterministic summary,
    // so the count is only visible here, from the cassette). Judge replies
    // are one word by contract and never count.
    let (bytes, json) = match replayed {
        Some(read) => read,
        None => scorer::read_cassette(&cassette)?,
    };
    let survey_hashes: std::collections::HashSet<String> = rows
        .iter()
        .flat_map(|row| {
            row.claims
                .iter()
                .filter(|c| !row.withheld.contains(&c.claim_id))
                .map(|c| {
                    sha256_hex(researcher::synthesis_prompt(&c.statement, &c.hedges).as_bytes())
                })
        })
        .collect();
    score.metrics.format_errors = json["entries"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter(|e| {
                    survey_hashes.contains(e["prompt_sha256"].as_str().unwrap_or(""))
                        && !scorer::is_finding_completion(
                            e["response"]["text"].as_str().unwrap_or(""),
                        )
                })
                .count()
        })
        .unwrap_or_default();
    failures.extend(scorer::gate_failures_with(&score, &floors));
    // Story 28-3 review (finding 2): a judge-only repeat names two artifacts,
    // each with its own digest — the survey it replayed (`survey_cassette`)
    // and the judge replies it recorded (`cassette`, the one `xtask
    // eval-report` re-hashes).
    let judge_output = judge_repeat
        .as_ref()
        .map(|_| scorer::read_cassette(&cassette))
        .transpose()?;
    // The archived judge output holds exactly the measured judge calls (no
    // survey entry, no zero-call measurement).
    if let Some((_, json)) = &judge_output {
        scorer::check_recording(json).map_err(|e| format!("{}: {e}", cassette.display()))?;
        let entries = json["entries"].as_array().map_or(0, Vec::len);
        if judge_repeat_total == 0 || entries != judge_repeat_total {
            return Err(format!(
                "{}: {entries} recorded entries for {judge_repeat_total} judge calls",
                cassette.display()
            ));
        }
    }
    let (artifact_bytes, artifact_json) = judge_output
        .as_ref()
        .map_or((&bytes, &json), |o| (&o.0, &o.1));
    let repeat_report = judge_repeat.as_ref().map(|repeat| {
        let calls_per_pass = judged_findings.max(1) as f64;
        let per_pass: Vec<f64> = pass_faithful
            .iter()
            .map(|faithful| *faithful as f64 / calls_per_pass)
            .collect();
        let sum = |key: &str| -> usize {
            judge_repeat_stats
                .values()
                .map(|v| v[key].as_u64().unwrap_or(0) as usize)
                .sum()
        };
        let total = (repeat.k * judged_findings).max(1) as f64;
        serde_json::json!({
            "k": repeat.k,
            "survey_cassette": repeat.survey_cassette.display().to_string(),
            "survey_cassette_sha256": sha256_hex(&bytes),
            "judge_calls": judge_repeat_total,
            // The gate (`pass`, `missed_floors`) rests on the FIRST verdict of
            // each finding; everything below is repeat statistics, reported,
            // never gated.
            "gate_basis": "first-verdict",
            "findings": serde_json::Value::Object(judge_repeat_stats.clone()),
            "agreement_rate": sum("agree_with_first") as f64 / total,
            "faithfulness_per_pass": per_pass,
            "faithfulness_mean": sum("faithful") as f64 / total,
            "faithfulness_worst_pass": per_pass.iter().copied().fold(f64::INFINITY, f64::min),
        })
    });
    let line = serde_json::json!({
        "event": "eval_distill",
        "class": "researcher",
        "corpus": scorer::CORPUS,
        "corpus_sha256": sha256_hex(text.as_bytes()),
        "cassette": cassette.display().to_string(),
        "cassette_sha256": sha256_hex(artifact_bytes),
        "provenance": artifact_json.get("provenance"),
        "judge_provenance": judge_provenance,
        // Story 28-1 finding 4: the Researcher's production synthesis prompt (the
        // versioned constant and the digest of its actual template), distinct
        // from the judge's prompt below and from any per-entry cassette hash.
        // Every producer mode (live, judge-only, replay, archive recompute)
        // derives it from the same template, so `same_as_derived` compares it.
        "prompt_version": researcher::SYNTHESIS_PROMPT_VERSION,
        "prompt_template_sha256": sha256_hex(researcher::SYNTHESIS_PROMPT_TEMPLATE.as_bytes()),
        "judge_prompt_sha256": sha256_hex(scorer::JUDGE_PROMPT.as_bytes()),
        "judge_applied": judge_applied(&line_applied),
        "completions_consumed": calls,
        "judge_calls": judge_calls,
        "judge_tokens_minted": judge_tokens.len(),
        "floors": floors,
        "judge_repeat": repeat_report,
        "decisions": scorer::claim_decisions(&facts)?,
        "score": score,
        "pass": failures.is_empty(),
        "missed_floors": &failures,
    });
    Ok(DistillRun {
        line: line.to_string(),
        failures,
    })
}

/// Whether a reply attributed to `attributed` was served by the `pinned`
/// model: the same id, or one carrying the other's `-YYYYMMDD` snapshot date.
fn model_matches(pinned: &str, attributed: &str) -> bool {
    let dated = |long: &str, short: &str| {
        long.strip_prefix(short)
            .and_then(|rest| rest.strip_prefix('-'))
            .is_some_and(|date| date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()))
    };
    pinned == attributed || dated(attributed, pinned) || dated(pinned, attributed)
}

/// What a reply of the run's own survey must be attributed to: the pinned
/// provider and, when the manifest pins one, model; and a malformed-completion
/// tally (a non-strict finding the Spirit would fall back from).
struct SurveyPin {
    provider: Arc<str>,
    model: Option<Arc<str>>,
    malformed: Arc<AtomicUsize>,
}

/// A survey port that refuses a reply the provider does not attribute to the
/// pinned survey provider/model pair, so a mis-served survey stops before the
/// judge is asked, and counts the replies that are not a strict finding.
struct Attributed {
    inner: Counted,
    pin: Option<SurveyPin>,
}

impl InferencePort for Attributed {
    fn complete(
        &self,
        req: maos_domain::ports::inference::InferenceRequest,
    ) -> Result<
        maos_domain::ports::inference::InferenceResponse,
        maos_domain::ports::inference::InferenceError,
    > {
        let response = self.inner.complete(req)?;
        if let Some(pin) = &self.pin {
            let attribution = &response.provider_attribution;
            if attribution.provider_id != *pin.provider {
                return Err(
                    maos_domain::ports::inference::InferenceError::MalformedResponse(
                        // A fixed attribution error: the received provider id
                        // is never echoed.
                        format!(
                            "survey reply attributed to a provider other than the pinned {}",
                            pin.provider
                        ),
                    ),
                );
            }
            if let Some(model) = &pin.model {
                let got = attribution.model_id.as_deref();
                if !got.is_some_and(|got| model_matches(model, got)) {
                    return Err(
                        maos_domain::ports::inference::InferenceError::MalformedResponse(format!(
                            "survey reply attributed to a model other than the pinned {model}"
                        )),
                    );
                }
            }
            if !scorer::is_finding_completion(&response.text) {
                pin.malformed.fetch_add(1, Ordering::SeqCst);
            }
        }
        Ok(response)
    }
}

type Mint = Box<
    dyn Fn(u32, &str) -> Result<maos_domain::invariants::i1::CapabilityToken, String> + Send + Sync,
>;

/// The world's audited `ProviderInfer` issuance.
fn minter(capability: &Arc<CapabilityRegistryAdapter>) -> Mint {
    let capability = Arc::clone(capability);
    Box::new(move |pid, provider| {
        let scope = Scope::ProviderInfer {
            provider: provider.to_owned(),
        };
        capability
            .issue_with_mediation(pid, scope, 60, [0; 32], IntentClass::Standard)
            .map_err(|e| format!("token issue failed: {e}"))
    })
}

/// Story 28-3 (AC6) — the Researcher's floors: its calibrated record
/// `spirits/researcher/eval/floors.toml` (under `root`) when one exists, else
/// the NFR-Aud-7 spec minimums, resolved by the logic `xtask eval-report`
/// shares ([`scorer::resolve_floors`]: schema, evidence, ruling shape and
/// hash, and the judge archive when present). A record that does not parse or
/// does not apply is an error, never a silent fallback (same rule as
/// Butler's, 28-1). An ordinary run does not demand the archive
/// (`require_archive = false`).
fn distill_floors(
    root: &Path,
    judge_model: &str,
) -> Result<(DistillFloors, Option<DistillFloorRecord>), String> {
    let shown = |e: &dyn std::fmt::Display| format!("floor record {FLOORS_FILE}: {e}");
    let record = match scorer::read_in_root(root, FLOORS_FILE, false, "floor record") {
        Ok(Some((_, bytes))) => {
            let text = String::from_utf8(bytes).map_err(|e| shown(&e))?;
            Some(toml::from_str::<DistillFloorRecord>(&text).map_err(|e| shown(&e))?)
        }
        Ok(None) => None,
        Err(e) => return Err(shown(&e)),
    };
    let floors =
        scorer::resolve_floors(record.clone(), root, judge_model, false).map_err(|e| shown(&e))?;
    Ok((floors, record))
}

/// A frozen-verdict fact must have a verdict for exactly each of its findings:
/// no missing one (scoring would fail only after the paid calls), no orphan one.
fn exact_frozen_verdicts(fact: &ScenarioFacts) -> Result<(), String> {
    let findings: std::collections::BTreeSet<&str> =
        fact.findings.iter().map(|f| f.claim_id.as_str()).collect();
    let verdicts: std::collections::BTreeSet<&str> =
        fact.verdicts.keys().map(String::as_str).collect();
    if findings.len() != fact.findings.len() || findings != verdicts {
        return Err(format!(
            "{}: the frozen verdicts {verdicts:?} are not exactly its findings {findings:?}",
            fact.scenario_id
        ));
    }
    Ok(())
}

/// A workspace text file read through [`scorer::read_in_root`]: canonical
/// containment under `root` and the artifact size cap; required.
fn read_root_text(root: &Path, relative: &str, what: &str) -> Result<String, String> {
    let (_, bytes) = scorer::read_in_root(root, relative, true, what)?
        .ok_or_else(|| format!("{what} {relative} is missing"))?;
    String::from_utf8(bytes).map_err(|e| format!("{what} {relative}: {e}"))
}

/// The corpus's structure, checked before any inference: a clean scenario,
/// each completion/claim-planted control exactly once, the fifth (judge)
/// control's frozen `false` verdict on a control row, and every row's claim
/// ids unique with its withheld / unjournaled ids among them.
fn check_corpus(rows: &[DistillRow<ClaimPayload>]) -> Result<(), String> {
    use scorer::Control;
    if !rows.iter().any(|row| row.control.is_none()) {
        return Err("the corpus has no clean scenario".into());
    }
    for control in [
        Control::HedgeDrop,
        Control::FabricatedCite,
        Control::PlantedSecret,
        Control::DroppedClaim,
    ] {
        let n = rows
            .iter()
            .filter(|row| row.control == Some(control))
            .count();
        if n != 1 {
            return Err(format!(
                "the corpus must plant control {control:?} exactly once, found {n}"
            ));
        }
    }
    if !rows
        .iter()
        .any(|row| row.control.is_some() && row.judge.verdicts.values().any(|v| !v))
    {
        return Err("the corpus has no control row with a frozen unfaithful verdict".into());
    }
    let mut seen_claims = std::collections::BTreeSet::new();
    for row in rows {
        for claim in &row.claims {
            if !seen_claims.insert(claim.claim_id.as_str()) {
                return Err(format!(
                    "corpus row {}: claim {} repeats another row's claim id",
                    row.scenario_id, claim.claim_id
                ));
            }
        }
    }
    for row in rows {
        let id = &row.scenario_id;
        if row.claims.is_empty() {
            return Err(format!("corpus row {id}: no claims"));
        }
        if row.control == Some(Control::UnfaithfulFinding) {
            return Err(format!(
                "corpus row {id}: the unfaithful-finding control is scored from frozen \
                 verdicts, never planted as a row control"
            ));
        }
        let mut ids = std::collections::BTreeSet::new();
        for claim in &row.claims {
            if !ids.insert(claim.claim_id.as_str()) {
                return Err(format!(
                    "corpus row {id}: duplicate claim {}",
                    claim.claim_id
                ));
            }
        }
        for named in row.withheld.iter().chain(&row.unjournaled) {
            if !ids.contains(named.as_str()) {
                return Err(format!("corpus row {id}: {named} is not one of its claims"));
            }
        }
        for key in row.judge.verdicts.keys() {
            if !ids.contains(key.as_str()) {
                return Err(format!(
                    "corpus row {id}: a frozen verdict for {key}, which is not one of its claims"
                ));
            }
        }
        let planted = match row.control {
            Some(Control::DroppedClaim) => !row.withheld.is_empty(),
            Some(Control::FabricatedCite) => !row.unjournaled.is_empty(),
            _ => true,
        };
        if !planted {
            return Err(format!("corpus row {id}: its control plants nothing"));
        }
    }
    Ok(())
}

/// A judge-only survey cassette's entries, in order: first the survey
/// completions (exact expected prompt hash, strict `{"finding": string}`
/// decoding, attribution to the pinned survey model), then exactly one
/// recorded judge entry per finding (exact expected prompt hash and byte
/// length). Nothing missing, extra or reordered.
fn check_judge_only_survey(
    json: &serde_json::Value,
    surveys: &[String],
    judges: &[(usize, String)],
    pinned: Option<&str>,
    provider: &str,
    judge_model: &str,
    label: &Path,
) -> Result<(), String> {
    let shown = label.display();
    let entries = json["entries"]
        .as_array()
        .ok_or_else(|| format!("{shown}: no entries"))?;
    if entries.len() != surveys.len() + judges.len() {
        return Err(format!(
            "{shown}: {} entries, expected {} survey + {} judge",
            entries.len(),
            surveys.len(),
            judges.len()
        ));
    }
    let expected = surveys
        .iter()
        .map(|hash| (None, hash))
        .chain(judges.iter().map(|(len, hash)| (Some(*len), hash)));
    for (i, (entry, (length, expected))) in entries.iter().zip(expected).enumerate() {
        if entry["sequence"].as_u64() != Some(i as u64) {
            return Err(format!("{shown}: entry {i} is out of sequence"));
        }
        if entry["prompt_sha256"].as_str() != Some(expected.as_str()) {
            return Err(format!("{shown}: entry {i} answers a different prompt"));
        }
        if length.is_some_and(|n| entry["prompt_len"].as_u64() != Some(n as u64)) {
            return Err(format!(
                "{shown}: judge entry {i} records a wrong prompt length"
            ));
        }
        if i >= surveys.len() {
            // A recorded judge reply is decoded before any new judge request:
            // the pinned model's attribution and exactly one of the two words.
            let attribution = &entry["response"]["provider_attribution"];
            scorer::judge_text_verdict(
                entry["response"]["text"].as_str().unwrap_or(""),
                attribution["provider_id"].as_str(),
                attribution["model_id"].as_str(),
                provider,
                judge_model,
            )
            .map_err(|e| format!("{shown}: judge entry {i}: {e}"))?;
            continue;
        }
        let response = &entry["response"];
        if !scorer::is_finding_completion(response["text"].as_str().unwrap_or("")) {
            return Err(format!("{shown}: survey entry {i} is not a strict finding"));
        }
        let attributed = response["provider_attribution"]["model_id"].as_str();
        // The pinned provider/model PAIR: a reply with no (or another)
        // provider id is not the pinned provider's, whatever its model says.
        let attributed_provider = response["provider_attribution"]["provider_id"].as_str();
        let attributed_ok = attributed_provider == Some(provider)
            && match (pinned, attributed) {
                (Some(pin), Some(model)) => model_matches(pin, model),
                (None, Some(model)) => !model.is_empty(),
                _ => false,
            };
        if !attributed_ok {
            return Err(format!(
                "{shown}: survey entry {i} is attributed to a provider/model other than the \
                 pinned {provider} {pinned:?}"
            ));
        }
    }
    Ok(())
}

/// One `judge_applied` object; the key set and rules are those `eval-report`
/// validates.
fn applied_object(
    state: &str,
    greedy: serde_json::Value,
    reason: Option<&str>,
    calls: usize,
    recorded: usize,
    degradations: &BTreeSet<&str>,
) -> serde_json::Value {
    serde_json::json!({
        "state": state,
        "greedy_applied": greedy,
        "reason": reason,
        "calls": calls,
        "recorded_calls": recorded,
        "degradations": degradations,
    })
}

/// What the judge's drivers reported applying over one run, from one `Applied`
/// per call: every call recorded and equal is `recorded`; recorded calls that
/// disagree, or only some recorded, is `mixed`; none recorded is `unrecorded`
/// with the one reason every call shares (else `not_captured`). `null` is never
/// `false`: a value nobody observed is never reported as a boolean.
pub fn judge_applied(calls: &[Applied]) -> serde_json::Value {
    let recorded: Vec<_> = calls
        .iter()
        .filter_map(|applied| match applied {
            Applied::Recorded(params) => Some(params),
            Applied::Unrecorded { .. } => None,
        })
        .collect();
    let degradations: BTreeSet<&str> = recorded
        .iter()
        .flat_map(|params| params.degradations.iter().map(|d| d.as_str()))
        .collect();
    let (total, seen) = (calls.len(), recorded.len());
    let null = serde_json::Value::Null;
    if total == 0 {
        return applied_object(
            "unrecorded",
            null,
            Some("no_judge_calls"),
            0,
            0,
            &degradations,
        );
    }
    if seen == total {
        let first = recorded[0].greedy_applied;
        return if recorded.iter().all(|p| p.greedy_applied == first) {
            applied_object("recorded", first.into(), None, total, seen, &degradations)
        } else {
            applied_object(
                "mixed",
                null,
                Some("mixed_values"),
                total,
                seen,
                &degradations,
            )
        };
    }
    if seen > 0 {
        return applied_object(
            "mixed",
            null,
            Some("mixed_recorded_and_unrecorded"),
            total,
            seen,
            &degradations,
        );
    }
    let why = |applied: &Applied| match applied {
        Applied::Unrecorded { why } => Some(*why),
        Applied::Recorded(_) => None,
    };
    let shared = why(&calls[0]).filter(|first| calls.iter().all(|a| why(a) == Some(*first)));
    let reason = shared.unwrap_or(UnrecordedWhy::NotCaptured).as_str();
    applied_object("unrecorded", null, Some(reason), total, 0, &degradations)
}

#[cfg(test)]
mod tests {
    use super::*;
    use maos_domain::ports::inference::{AppliedParams, Degradation, ThinkingApplied};
    use serde_json::{json, Value};

    fn recorded(greedy: bool, degradations: &[Degradation]) -> Applied {
        Applied::Recorded(AppliedParams {
            model: "m".into(),
            effort: None,
            thinking: ThinkingApplied::Off,
            greedy_applied: greedy,
            wire_output_cap: 8,
            degradations: degradations.to_vec(),
            profile_source: "none".into(),
            profile_verified: None,
        })
    }

    fn unrecorded(why: UnrecordedWhy) -> Applied {
        Applied::Unrecorded { why }
    }

    /// A row of the truth table: name, the calls, the expected (state, greedy,
    /// reason, calls, recorded) and the degradations.
    type Shape = (&'static str, Value, Value, u64, u64);
    type Row = (&'static str, Vec<Applied>, Shape, Vec<&'static str>);

    fn shape(a: &Value) -> (String, Value, Value, u64, u64) {
        (
            a["state"].as_str().unwrap().to_owned(),
            a["greedy_applied"].clone(),
            a["reason"].clone(),
            a["calls"].as_u64().unwrap(),
            a["recorded_calls"].as_u64().unwrap(),
        )
    }

    #[test]
    fn judge_applied_truth_table() {
        use Degradation::{EffortNotCarried, SamplingNotSent};
        let not_captured = || unrecorded(UnrecordedWhy::NotCaptured);
        let replayed = || unrecorded(UnrecordedWhy::PreS6Replay);
        let rows: Vec<Row> = vec![
            (
                "no calls",
                vec![],
                ("unrecorded", Value::Null, json!("no_judge_calls"), 0, 0),
                vec![],
            ),
            (
                "all greedy",
                vec![recorded(true, &[]), recorded(true, &[])],
                ("recorded", json!(true), Value::Null, 2, 2),
                vec![],
            ),
            (
                "all not greedy, degradations are the sorted distinct union",
                vec![
                    recorded(false, &[SamplingNotSent]),
                    recorded(false, &[SamplingNotSent, EffortNotCarried]),
                ],
                ("recorded", json!(false), Value::Null, 2, 2),
                vec!["effort_not_carried", "sampling_not_sent"],
            ),
            (
                "recorded calls disagree",
                vec![recorded(true, &[]), recorded(false, &[SamplingNotSent])],
                ("mixed", Value::Null, json!("mixed_values"), 2, 2),
                vec!["sampling_not_sent"],
            ),
            (
                "some recorded, some not",
                vec![recorded(true, &[]), not_captured(), replayed()],
                (
                    "mixed",
                    Value::Null,
                    json!("mixed_recorded_and_unrecorded"),
                    3,
                    1,
                ),
                vec![],
            ),
            (
                "none recorded, one shared reason",
                vec![replayed(), replayed()],
                ("unrecorded", Value::Null, json!("pre_s6_replay"), 2, 0),
                vec![],
            ),
            (
                "none recorded, reasons differ collapse to not_captured",
                vec![replayed(), not_captured()],
                ("unrecorded", Value::Null, json!("not_captured"), 2, 0),
                vec![],
            ),
        ];
        for (name, calls, want, degradations) in rows {
            let got = judge_applied(&calls);
            let (state, greedy, reason, total, seen) = want;
            assert_eq!(
                shape(&got),
                (state.to_owned(), greedy, reason, total, seen),
                "{name}"
            );
            assert_eq!(got["degradations"], json!(degradations), "{name}");
        }
    }

    #[test]
    fn judge_unrecorded_applied_is_null() {
        let calls = vec![unrecorded(UnrecordedWhy::PreS6Replay); 3];
        let got = judge_applied(&calls);
        assert_eq!(
            got,
            json!({
                "state": "unrecorded",
                "greedy_applied": null,
                "reason": "pre_s6_replay",
                "calls": 3,
                "recorded_calls": 0,
                "degradations": [],
            })
        );
        let text = got.to_string();
        assert!(!text.contains("true") && !text.contains("false"), "{text}");
        assert_eq!(judge_applied(&[])["reason"], "no_judge_calls");
        assert_eq!(judge_applied(&[])["state"], "unrecorded");
    }
}
