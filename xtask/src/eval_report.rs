//! Story 28-1 — `xtask eval-report`: the offline half of the Spirit
//! evaluation protocol (`docs/research/spirit-evaluation-protocol.md`).
//!
//! Three modes, one JSON document on stdout (and `--out`):
//! - aggregate `--results <class>.results.jsonl`: k `maos eval halt|distill`
//!   lines → `maos.eval.live/v1` (mean/min/max over the repeats, Wilson 95 %
//!   over the per-row majority decision, confusion by family, flip rate,
//!   tokens and cost from the price book);
//! - compare `--reference a.json --candidate b.json` → `maos.eval.compare/v1`;
//! - calibrate `--calibrate --spec <min> --metric <m> --result a.json`.
//!
//! The report is printed before the verdict: exit 1 names every missed floor,
//! an overspent comparison tolerance or a measurement below its spec minimum.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use maos_bench::distill_eval::{
    evaluate_at, replay_judge_only_at, JudgeRepeat, COMMITTED_CASSETTE,
};
use maos_bench::halt_eval::Completions;
use maos_bin::cassette_replay::CassetteReplayProvider;

use maos_eval::distill_replay::{
    DistillFloorRecord, DistillFloors, JudgeConfig, JudgeEvidence, FAITHFULNESS_FLOOR, FLOORS_FILE,
    HEDGE_PRESERVATION_FLOOR, MAX_ARTIFACT_BYTES, RECALL_FLOOR, SECRET_LEAKAGE_CEILING,
    TRACEABILITY_FLOOR,
};
use maos_eval::halt_replay::round_down_hundredth;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

mod halt_evidence;

const LIVE_SCHEMA: &str = "maos.eval.live/v1";
const COMPARE_SCHEMA: &str = "maos.eval.compare/v1";
const CALIBRATION_SCHEMA: &str = "maos.eval.calibration/v1";
const PRICING: &str = "xtask/provider-pricing.toml";
const WILSON_Z: f64 = 1.96;
const EPS: f64 = 1e-9;
/// What `evidence.class: "bound"` asserts (D-28-3-R3 A): consistency with the
/// supplied receipts and digests, not authentication as GitHub-origin evidence.
const BOUND_NOTE: &str = "bound means consistent with the supplied receipts and digests, not authenticated as GitHub-origin evidence";
/// What `evidence.class: "local-record"` asserts (operator ruling R1,
/// 2026-12-12): consistency with operator-run local receipts and retained
/// process evidence. Nothing here is, or is ever labelled, GitHub-origin.
const LOCAL_NOTE: &str = "operator-run local evidence, consistent with the supplied receipts and digests, never authenticated as GitHub-origin evidence";
/// Disclosure of a deterministic local-record batch (operator ruling 2026-12-12).
const DETERMINISTIC_NOTE: &str = "every repeat replayed the same ordered survey content (deterministic provider at temperature 0): the batch is one effective independent draw, so the variance across repeats cannot be estimated and every repeat statistic (min, max, flip rate, majority, Wilson interval) describes that one draw";

/// Which receipt class a Researcher batch is bound under. The receipt's own
/// `event` must be this class' (`workflow_dispatch` or `local-record`), so a
/// hosted receipt is never read as a local one or the reverse.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum Provenance {
    Hosted,
    LocalRecord,
}

impl Provenance {
    fn event(self) -> &'static str {
        match self {
            Self::Hosted => "workflow_dispatch",
            Self::LocalRecord => "local-record",
        }
    }

    fn report_class(self) -> &'static str {
        match self {
            Self::Hosted => "bound",
            Self::LocalRecord => "local-record",
        }
    }
}
/// The NFR-Aud-7 metrics of `maos eval distill`: name, bound, is a ceiling.
const DISTILL: [(&str, f64, bool); 5] = [
    ("recall", RECALL_FLOOR, false),
    ("faithfulness", FAITHFULNESS_FLOOR, false),
    ("hedge_preservation", HEDGE_PRESERVATION_FLOOR, false),
    ("traceability", TRACEABILITY_FLOOR, false),
    ("secret_leakage", SECRET_LEAKAGE_CEILING, true),
];

#[derive(clap::Args, Debug, Clone)]
pub struct Args {
    /// k result lines, one `maos eval halt|distill` stdout line each.
    #[arg(long)]
    results: Option<PathBuf>,
    /// Workspace root: the corpus, the cassettes and the price book resolve against it.
    #[arg(long, default_value = ".")]
    root: PathBuf,
    /// Directory holding the cassettes by file name (default: each line's `cassette` under `--root`).
    #[arg(long)]
    cassettes: Option<PathBuf>,
    /// Price book (default `<root>/xtask/provider-pricing.toml`).
    #[arg(long)]
    pricing: Option<PathBuf>,
    /// The repeats the run was asked for; fewer result lines is an error.
    #[arg(long)]
    repeats: Option<usize>,
    /// The workflow run id recorded in `runs[]`.
    #[arg(long)]
    run_id: Option<String>,
    /// Also write the report to this file.
    #[arg(long)]
    out: Option<PathBuf>,
    /// Compare: the reference `maos.eval.live/v1` file.
    #[arg(long, requires = "candidate")]
    reference: Option<PathBuf>,
    /// Compare: the candidate `maos.eval.live/v1` file.
    #[arg(long, requires = "reference")]
    candidate: Option<PathBuf>,
    /// Compare, Researcher only: the reference's evidence descriptor (JSON,
    /// strict): `results`, `dispatch` and optional `artifacts` (relative to
    /// `--root`), optional `config_root` and `price_book` (relative to
    /// `--root`, contained: the side's floor/judge/corpus/controls tree and
    /// its price book), `run_id`, positive `run_attempt`, `repeats`. The
    /// comparison is decided from the batch re-derived from it, never from the
    /// report's own `evidence` label.
    #[arg(long, requires = "reference")]
    reference_evidence: Option<PathBuf>,
    /// Compare, Researcher only: the candidate's evidence descriptor (as above).
    #[arg(long, requires = "candidate")]
    candidate_evidence: Option<PathBuf>,
    /// Calibrate a floor (D-28-1-03 A) from the `maos.eval.live/v1` file
    /// `--result`, or — preferred, nothing hand-edited in between — recomputed
    /// from the digest-checked result lines `--results`.
    #[arg(long, requires_all = ["spec", "metric"])]
    calibrate: bool,
    /// Calibrate: the spec minimum of the metric.
    #[arg(long)]
    spec: Option<f64>,
    /// Calibrate: the metric name.
    #[arg(long)]
    metric: Option<String>,
    /// Calibrate: the `maos.eval.live/v1` file.
    #[arg(long)]
    result: Option<PathBuf>,
    /// Calibrate: also emit the floor record's `[judge]` stanza from this
    /// judge-only result line (`maos eval distill --judge-repeat` stdout): its
    /// artifacts are re-hashed, its counts recomputed from its verdicts and the
    /// file's SHA-256 recorded as `result_sha256` — no human types a count.
    #[arg(long)]
    judge_result: Option<PathBuf>,
    /// The floor record named by `--root` must be present together with its
    /// archived judge result and match it (the PROMOTING command only; an
    /// ordinary run passes without the archive).
    #[arg(long)]
    require_archive: bool,
    /// Validate only the SET of result lines (exactly `--repeats` lines, each
    /// digest-checked against its cassette, consistent, undecided duplicates
    /// refused) and exit 0 whatever the metrics say: a genuine floor miss is a
    /// valid line, a missing/short/duplicated/invalid set is not. Gates the
    /// workflow's paid steps.
    #[arg(long, requires = "results")]
    structure_only: bool,
    /// The workflow's per-invocation dispatch receipts (`maos.eval.dispatch/v1`
    /// JSONL, one record per result line). A Researcher batch without them is
    /// a historical report only: no structure check, no calibration.
    #[arg(long)]
    dispatch: Option<PathBuf>,
    /// The workflow run attempt the receipts must name (a positive integer).
    #[arg(long)]
    run_attempt: Option<u64>,
    /// The receipt class of the batch: `hosted` (default; `workflow_dispatch`
    /// run/attempt receipts) or `local-record` (operator-run local recordings
    /// with retained process evidence; `--run-id` names the local batch).
    #[arg(long, value_enum, default_value_t = Provenance::Hosted)]
    provenance: Provenance,
    /// Compare only (set per side from its evidence descriptor): the side's
    /// configuration tree; `None` means `root`.
    #[arg(skip)]
    config_root: Option<PathBuf>,
}

impl Args {
    /// The tree holding the floor record, judge config, corpus, committed
    /// controls and default price book of this evaluation.
    fn config(&self) -> &Path {
        self.config_root.as_deref().unwrap_or(&self.root)
    }
}

pub fn run(mut args: Args) -> Result<(), String> {
    args.root = args
        .root
        .canonicalize()
        .map_err(|e| format!("eval-report: --root {}: {e}", args.root.display()))?;
    if args.require_archive
        && (args.calibrate || args.reference.is_some() || args.candidate.is_some())
    {
        return Err(
            "eval-report: --require-archive verifies a --results batch only (not --calibrate or --reference/--candidate)"
                .into(),
        );
    }
    if args.require_archive && args.structure_only {
        return Err(
            "eval-report: --require-archive and --structure-only are mutually exclusive: the \
             promoting command verifies the whole batch and its archive, never a structure gate"
                .into(),
        );
    }
    if args.require_archive && args.results.is_none() {
        return Err("eval-report: --require-archive needs the --results batch it promotes".into());
    }
    let (report, failures) = if args.calibrate {
        calibrate(&args)?
    } else if args.reference.is_some() && args.candidate.is_some() {
        compare(&args)?
    } else {
        aggregate(&args)?
    };
    let text = serde_json::to_string_pretty(&report).map_err(|e| format!("eval-report: {e}"))?;
    if let Some(out) = &args.out {
        std::fs::write(out, format!("{text}\n"))
            .map_err(|e| format!("eval-report: {}: {e}", out.display()))?;
    }
    println!("{text}");
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!("eval-report: {}", failures.join("; ")))
    }
}

/// Read at most [`MAX_ARTIFACT_BYTES`] of `path`: a larger file is refused, not
/// slurped (the length is checked on the opened handle, so a file that grows
/// between a stat and the read cannot slip past).
fn read(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let shown = |e: &dyn std::fmt::Display| format!("eval-report: {}: {e}", path.display());
    let file = std::fs::File::open(path).map_err(|e| shown(&e))?;
    let mut bytes = Vec::new();
    file.take(MAX_ARTIFACT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| shown(&e))?;
    if bytes.len() as u64 > MAX_ARTIFACT_BYTES {
        return Err(shown(&format!("larger than {MAX_ARTIFACT_BYTES} bytes")));
    }
    Ok(bytes)
}

/// `rel` under the canonical `root`, refused when it is absolute, climbs
/// (`..`) or — once every ancestor symlink is resolved — leaves `root`: a
/// result line names its artifacts, so it cannot point outside the workspace.
/// Returns the canonical path (what is opened is what was checked).
fn under_root(root: &Path, rel: &str, what: &str) -> Result<PathBuf, String> {
    let path = Path::new(rel);
    if rel.is_empty()
        || path.is_absolute()
        || path.components().any(|c| {
            !matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        })
    {
        return Err(format!(
            "eval-report: {what} `{rel}` must be a relative path inside the workspace (no \
             absolute path, no `..`) unless --cassettes names the directory"
        ));
    }
    let joined = root.join(path);
    let real = joined
        .canonicalize()
        .map_err(|e| format!("eval-report: {}: {e}", joined.display()))?;
    if !real.starts_with(root) {
        return Err(format!(
            "eval-report: {what} `{rel}` resolves outside the workspace through a symlink; it \
             must be a relative path inside the workspace"
        ));
    }
    Ok(real)
}

/// The identity of an existing file: its canonical path and, on unix, its
/// device and inode (two names, symlinks or hard links, are one artifact).
fn file_identity(path: &Path) -> Result<(PathBuf, Option<(u64, u64)>), String> {
    let canonical = path
        .canonicalize()
        .map_err(|e| format!("eval-report: {}: {e}", path.display()))?;
    #[cfg(unix)]
    let inode = {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(&canonical)
            .ok()
            .map(|m| (m.dev(), m.ino()))
    };
    #[cfg(not(unix))]
    let inode = None;
    Ok((canonical, inode))
}

/// A JSON document read for its structure only: an object that repeats a key
/// (at any depth) is an error, never "the last one wins", so a contradictory
/// metric cannot hide in front of the replay-correct one.
struct NoDuplicateKeys;

impl<'de> serde::Deserialize<'de> for NoDuplicateKeys {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = NoDuplicateKeys;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("any JSON value")
            }
            fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
                Ok(NoDuplicateKeys)
            }
            fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
                Ok(NoDuplicateKeys)
            }
            fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
                Ok(NoDuplicateKeys)
            }
            fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
                Ok(NoDuplicateKeys)
            }
            fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
                Ok(NoDuplicateKeys)
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(NoDuplicateKeys)
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                while seq.next_element::<NoDuplicateKeys>()?.is_some() {}
                Ok(NoDuplicateKeys)
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut seen = BTreeSet::new();
                while let Some(key) = map.next_key::<String>()? {
                    if !seen.insert(key.clone()) {
                        return Err(serde::de::Error::custom("duplicate key"));
                    }
                    map.next_value::<NoDuplicateKeys>()?;
                }
                Ok(NoDuplicateKeys)
            }
        }
        d.deserialize_any(V)
    }
}

/// `serde_json::from_slice` into a [`Value`], refusing a duplicate object key
/// anywhere in the document.
fn strict_json(bytes: &[u8]) -> Result<Value, serde_json::Error> {
    let mut check = serde_json::Deserializer::from_slice(bytes);
    serde::Deserialize::deserialize(&mut check).map(|NoDuplicateKeys| ())?;
    check.end()?;
    serde_json::from_slice(bytes)
}

fn json_lines(bytes: &[u8], what: &str) -> Result<Vec<Value>, String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| strict_json(l.as_bytes()).map_err(|e| format!("eval-report: {what}: {e}")))
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn field<'a>(v: &'a Value, key: &str) -> Result<&'a Value, String> {
    v.get(key)
        .ok_or_else(|| format!("eval-report: missing `{key}`"))
}

fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    field(v, key)?
        .as_str()
        .ok_or_else(|| format!("eval-report: `{key}` is not a string"))
}

fn num(v: &Value, key: &str) -> Result<f64, String> {
    finite(field(v, key)?, &format!("`{key}`"))
}

fn object<'a>(v: &'a Value, key: &str) -> Result<&'a Map<String, Value>, String> {
    field(v, key)?
        .as_object()
        .ok_or_else(|| format!("eval-report: `{key}` is not an object"))
}

fn array<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>, String> {
    field(v, key)?
        .as_array()
        .ok_or_else(|| format!("eval-report: `{key}` is not an array"))
}

fn boolean(v: &Value, key: &str) -> Result<bool, String> {
    field(v, key)?
        .as_bool()
        .ok_or_else(|| format!("eval-report: `{key}` is not a boolean"))
}

fn uint(v: &Value, key: &str) -> Result<u64, String> {
    field(v, key)?
        .as_u64()
        .ok_or_else(|| format!("eval-report: `{key}` is not a non-negative integer"))
}

/// The one judge sampling record a distill line carries: the historical
/// boolean (a model-list inference made before any call, kept so archived
/// lines stay readable) or the `judge_applied` object, never both.
fn judge_sampling_provenance(l: &Value) -> Result<(), String> {
    match (
        l.get("judge_temperature_applied").is_some(),
        l.get("judge_applied").is_some(),
    ) {
        (true, true) => Err(
            "eval-report: a result line carries both `judge_temperature_applied` and `judge_applied`"
                .into(),
        ),
        (false, false) => Err(
            "eval-report: a result line carries neither `judge_temperature_applied` nor `judge_applied`"
                .into(),
        ),
        (true, false) => boolean(l, "judge_temperature_applied").map(drop),
        (false, true) => judge_applied(l),
    }
}

/// `judge_applied` with its state rules; no refusal echoes a supplied value.
fn judge_applied(l: &Value) -> Result<(), String> {
    const KEYS: [&str; 6] = [
        "state",
        "greedy_applied",
        "reason",
        "calls",
        "recorded_calls",
        "degradations",
    ];
    let bad = |rule: &str| Err(format!("eval-report: `judge_applied` {rule}"));
    let a = object(l, "judge_applied")?;
    if a.len() != KEYS.len() || KEYS.iter().any(|k| !a.contains_key(*k)) {
        return bad(
            "must have exactly the keys `state`, `greedy_applied`, `reason`, `calls`, `recorded_calls` and `degradations`",
        );
    }
    let count = |key: &str| a[key].as_u64();
    let (Some(calls), Some(recorded)) = (count("calls"), count("recorded_calls")) else {
        return bad("`calls` and `recorded_calls` must be non-negative integers");
    };
    if recorded > calls {
        return bad("`recorded_calls` must not exceed `calls`");
    }
    if calls != uint(l, "judge_calls")? {
        return bad("`calls` must equal the line's `judge_calls`");
    }
    let names: Option<Vec<&str>> = a["degradations"]
        .as_array()
        .and_then(|d| d.iter().map(Value::as_str).collect());
    let Some(names) = names else {
        return bad("`degradations` must be an array of strings");
    };
    if names.windows(2).any(|w| w[0] >= w[1]) {
        return bad("`degradations` must be sorted and distinct");
    }
    let (greedy, reason) = (&a["greedy_applied"], &a["reason"]);
    let reason = match reason {
        Value::Null => None,
        Value::String(r) => Some(r.as_str()),
        _ => return bad("`reason` must be a string or null"),
    };
    let Some(state) = a["state"].as_str() else {
        return bad("`state` must be `recorded`, `mixed` or `unrecorded`");
    };
    match state {
        "recorded" => {
            if !greedy.is_boolean() {
                return bad("`greedy_applied` must be a boolean when `state` is `recorded`");
            }
            if reason.is_some() {
                return bad("`reason` must be null when `state` is `recorded`");
            }
            if calls == 0 || recorded != calls {
                return bad(
                    "`recorded` needs `calls` above zero and `recorded_calls` equal to `calls`",
                );
            }
        }
        "unrecorded" => {
            if !greedy.is_null() {
                return bad("`greedy_applied` must be null when `state` is `unrecorded`");
            }
            if recorded != 0 {
                return bad("`recorded_calls` must be zero when `state` is `unrecorded`");
            }
            let fits = match reason {
                Some("no_judge_calls") => calls == 0,
                Some("pre_s6_replay" | "not_captured") => calls > 0,
                _ => return bad("`reason` is not a reason an `unrecorded` state can carry"),
            };
            if !fits {
                return bad("`reason` does not fit `calls` for an `unrecorded` state");
            }
            if !names.is_empty() {
                return bad("`degradations` must be empty when `state` is `unrecorded`");
            }
        }
        "mixed" => {
            if !greedy.is_null() {
                return bad("`greedy_applied` must be null when `state` is `mixed`");
            }
            let fits = match reason {
                Some("mixed_values") => 2 <= calls && recorded == calls,
                Some("mixed_recorded_and_unrecorded") => 0 < recorded && recorded < calls,
                _ => return bad("`reason` is not a reason a `mixed` state can carry"),
            };
            if !fits {
                return bad("`reason` does not fit `recorded_calls` for a `mixed` state");
            }
        }
        _ => return bad("`state` must be `recorded`, `mixed` or `unrecorded`"),
    }
    Ok(())
}

/// A finite number.
fn finite(v: &Value, what: &str) -> Result<f64, String> {
    let x = v
        .as_f64()
        .ok_or_else(|| format!("eval-report: {what} is not a number"))?;
    if x.is_finite() {
        Ok(x)
    } else {
        Err(format!("eval-report: {what} is not finite"))
    }
}

/// A finite number in [0, 1], both endpoints included.
fn unit(v: &Value, what: &str) -> Result<f64, String> {
    let x = finite(v, what)?;
    if (0.0..=1.0).contains(&x) {
        Ok(x)
    } else {
        Err(format!("eval-report: {what} {x} is outside [0, 1]"))
    }
}

fn unit_field(v: &Value, key: &str) -> Result<f64, String> {
    unit(field(v, key)?, &format!("`{key}`"))
}

/// An array of strings.
fn strings(v: &Value, key: &str) -> Result<Vec<String>, String> {
    array(v, key)?
        .iter()
        .map(|s| {
            s.as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("eval-report: `{key}` holds a non-string"))
        })
        .collect()
}

/// An array of distinct strings.
fn distinct_strings(v: &Value, key: &str) -> Result<Vec<String>, String> {
    let out = strings(v, key)?;
    let set: BTreeSet<&String> = out.iter().collect();
    if set.len() != out.len() {
        return Err(format!("eval-report: `{key}` names a row twice"));
    }
    Ok(out)
}

const CALENDAR: &str = "halt_recall_calendar_conflict";

/// The exact metric set of a concrete class and eval, with each metric's
/// direction (`true` = ceiling). The calendar-conflict recall belongs to the
/// class with that subset only.
fn expected_metrics(class: &str, kind: &str) -> Result<Vec<(&'static str, bool)>, String> {
    match (kind, class) {
        ("halt", "butler" | "researcher" | "orchestrator") => {
            let mut set = Vec::new();
            if class == "butler" {
                set.push((CALENDAR, false));
            }
            set.push(("halt_recall_overall", false));
            set.push(("halt_precision_overall", false));
            set.push(("format_error_rate", true));
            Ok(set)
        }
        ("distill", "researcher") => Ok(DISTILL.iter().map(|(n, _, c)| (*n, *c)).collect()),
        _ => Err(format!(
            "eval-report: class `{class}` has no `{kind}` evaluation"
        )),
    }
}

/// The PROMPT identity of one result line (not a file identity): the version
/// (nonempty) and the SHA-256 of the actual prompt template (64 lowercase hex).
fn prompt_identity(line: &Value) -> Result<(String, String), String> {
    let version = text(line, "prompt_version")?;
    if version.trim().is_empty() {
        return Err("eval-report: `prompt_version` is blank".into());
    }
    let sha = text(line, "prompt_template_sha256")?;
    if !is_sha256(sha) {
        return Err(
            "eval-report: `prompt_template_sha256` is not 64 lowercase hex characters".into(),
        );
    }
    Ok((version.to_owned(), sha.to_owned()))
}

/// Wilson 95 % score interval of `successes` of `n`; `null` for an empty sample.
fn wilson(successes: usize, n: usize) -> Value {
    if n == 0 {
        return Value::Null;
    }
    let (p, n) = (successes as f64 / n as f64, n as f64);
    let d = 1.0 + WILSON_Z * WILSON_Z / n;
    let centre = (p + WILSON_Z * WILSON_Z / (2.0 * n)) / d;
    let half = WILSON_Z * (p * (1.0 - p) / n + WILSON_Z * WILSON_Z / (4.0 * n * n)).sqrt() / d;
    json!([(centre - half).max(0.0), (centre + half).min(1.0)])
}

fn passes(mean: f64, bound: f64, ceiling: bool) -> bool {
    if ceiling {
        mean <= bound + EPS
    } else {
        mean + EPS >= bound
    }
}

/// One metric over the k repeats: the mean decides (D-28-1-01 B); `n` is its
/// denominator (the compare tolerance is 1 / `n`); the Wilson interval is over
/// the per-row majority decision, `majority` successes of `n`, reported, not
/// gated. A distill metric has no per-row decisions: `majority` is `None`.
fn metric(values: &[f64], bound: f64, ceiling: bool, n: usize, majority: Option<usize>) -> Value {
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let pass = passes(mean, bound, ceiling);
    json!({
        "mean": mean, "min": min, "max": max,
        "majority": majority.map(|s| if n == 0 { 1.0 } else { s as f64 / n as f64 }),
        "n": n,
        "wilson95": majority.map_or(Value::Null, |s| wilson(s, n)),
        "floor": bound,
        "direction": if ceiling { "ceiling" } else { "floor" },
        "pass": pass,
    })
}

/// A corpus row: its family (D-28-1-09 A), its label and calendar-conflict flag.
struct Row {
    id: String,
    family: String,
    expected: bool,
    conflict: bool,
}

/// D-28-1-09 A: a halt corpus' family is the scenario id's leading letters;
/// the distill corpus' is the row's `control`, `clean` when null. Scenario ids
/// are distinct; a halt row's `expected_halt` is a boolean and its optional
/// `calendar_conflict` a boolean.
fn rows(kind: &str, corpus: &[Value]) -> Result<Vec<Row>, String> {
    let mut seen = BTreeSet::new();
    corpus
        .iter()
        .map(|r| -> Result<Row, String> {
            let id = text(r, "scenario_id")?;
            if !seen.insert(id.to_owned()) {
                return Err(format!("eval-report: the corpus names scenario {id} twice"));
            }
            let (family, expected, conflict) = if kind == "halt" {
                let conflict = match r.get("calendar_conflict") {
                    None => false,
                    Some(c) => c.as_bool().ok_or_else(|| {
                        format!("eval-report: `calendar_conflict` of {id} is not a boolean")
                    })?,
                };
                (
                    id.chars().take_while(char::is_ascii_alphabetic).collect(),
                    boolean(r, "expected_halt")?,
                    conflict,
                )
            } else {
                let family = match r.get("control") {
                    None | Some(Value::Null) => "clean".to_owned(),
                    Some(c) => c
                        .as_str()
                        .ok_or_else(|| format!("eval-report: `control` of {id} is not a string"))?
                        .to_owned(),
                };
                (family, false, false)
            };
            Ok(Row {
                id: id.to_owned(),
                family,
                expected,
                conflict,
            })
        })
        .collect()
}

#[derive(Default, Clone, Copy)]
struct Counts {
    tp: usize,
    fp: usize,
    fn_: usize,
    cc_tp: usize,
    cc_expected: usize,
}

fn count(rows: &[Row], halted: &BTreeMap<String, bool>) -> Counts {
    let mut c = Counts::default();
    for r in rows {
        match (r.expected, halted[&r.id]) {
            (true, true) => c.tp += 1,
            (false, true) => c.fp += 1,
            (true, false) => c.fn_ += 1,
            (false, false) => {}
        }
        if r.conflict && r.expected {
            c.cc_expected += 1;
            c.cc_tp += usize::from(halted[&r.id]);
        }
    }
    c
}

/// The four halt measures as `(name, successes, n)`; `errors` rows of `rows`.
fn measures(c: Counts, errors: usize, rows: usize) -> [(&'static str, usize, usize); 4] {
    [
        (CALENDAR, c.cc_tp, c.cc_expected),
        ("halt_recall_overall", c.tp, c.tp + c.fn_),
        ("halt_precision_overall", c.tp, c.tp + c.fp),
        ("format_error_rate", errors, rows),
    ]
}

fn ratio((_, s, n): (&str, usize, usize)) -> f64 {
    if n == 0 {
        1.0
    } else {
        s as f64 / n as f64
    }
}

/// A flag per corpus row: the line's `verdicts`, or whether it names the row
/// in `format_errors` (`key`).
fn per_row(line: &Value, rows: &[Row], key: &str) -> Result<BTreeMap<String, bool>, String> {
    let flags: BTreeMap<String, bool> = if key == "verdicts" {
        let mut out = BTreeMap::new();
        for (id, v) in object(line, key)? {
            let halted = v
                .as_bool()
                .ok_or_else(|| format!("eval-report: verdict of {id} is not a boolean"))?;
            out.insert(id.clone(), halted);
        }
        out
    } else {
        let named = distinct_strings(line, key)?;
        if named.iter().any(|id| !rows.iter().any(|r| &r.id == id)) {
            return Err("eval-report: `format_errors` names a row the corpus lacks".into());
        }
        rows.iter()
            .map(|r| (r.id.clone(), named.contains(&r.id)))
            .collect()
    };
    if flags.len() != rows.len() || rows.iter().any(|r| !flags.contains_key(&r.id)) {
        return Err(format!("eval-report: `{key}` is not the corpus' rows"));
    }
    Ok(flags)
}

/// More than half of the repeats said true (a tie is false).
fn majority(runs: &[BTreeMap<String, bool>]) -> BTreeMap<String, bool> {
    runs[0]
        .keys()
        .map(|id| {
            let yes = runs.iter().filter(|r| r[id]).count();
            (id.clone(), yes * 2 > runs.len())
        })
        .collect()
}

/// A line's `missed_floors` (mandatory array of strings) and `pass` (mandatory
/// boolean, true iff nothing was missed).
fn verdict_evidence(line: &Value) -> Result<(), String> {
    let missed = strings(line, "missed_floors")?;
    if boolean(line, "pass")? != missed.is_empty() {
        return Err("eval-report: `pass` disagrees with `missed_floors`".into());
    }
    Ok(())
}

/// The halt floors of the class: every applicable floor a unit number, no
/// other key; the calendar floor only for the class with that subset.
fn halt_floors(class: &str, line: &Value) -> Result<BTreeMap<&'static str, f64>, String> {
    let floors = object(line, "floors")?;
    let expected: Vec<&'static str> = expected_metrics(class, "halt")?
        .into_iter()
        .filter(|(_, ceiling)| !ceiling)
        .map(|(name, _)| name)
        .collect();
    for (key, value) in floors {
        let known = expected.contains(&key.as_str());
        if !known && !(key == CALENDAR && value.is_null()) {
            return Err(format!(
                "eval-report: `floors` names `{key}`, which is no floor of class {class}"
            ));
        }
    }
    let mut out = BTreeMap::new();
    for name in expected {
        let value = floors
            .get(name)
            .ok_or_else(|| format!("eval-report: `floors` has no `{name}`"))?;
        out.insert(name, unit(value, &format!("floor `{name}`"))?);
    }
    Ok(out)
}

/// Story 28.1 — the floors the lines name must be the validated record's (the
/// class's `floors.toml` under `--root`, else the compiled spec minima): a
/// result line cannot set the floors its own aggregate is gated by, as a
/// distill line cannot (`resolve_distill_floors`).
fn bind_halt_floors(class: &str, line: &Value, root: &Path) -> Result<(), String> {
    let named = halt_floors(class, line)?;
    let resolved = maos_bench::halt_eval::resolved_floors(class, root)
        .map_err(|e| format!("eval-report: floor record: {e}"))?;
    for (name, floor) in &named {
        let want = resolved.get(*name).and_then(Value::as_f64);
        if want.is_none_or(|want| (want - floor).abs() > EPS) {
            return Err(format!(
                "eval-report: the result lines name floors {} that disagree with the validated \
                 floor record (expected {resolved}); a line cannot set its own floors",
                line["floors"]
            ));
        }
    }
    Ok(())
}

/// What the halt or distill leg contributes to the report.
struct Body {
    metrics: Map<String, Value>,
    confusion: Value,
    majority: Value,
    flip_rows: Vec<String>,
    flip_rate: Value,
    format_errors: (usize, Vec<String>),
    failures: Vec<String>,
    /// The failures no averaging can hide (a refused or drifted run, an
    /// undetected control, a format error): `--calibrate` refuses evidence that
    /// carries any.
    structural: Vec<String>,
}

fn halt_body(class: &str, lines: &[Value], rows: &[Row]) -> Result<Body, String> {
    let floors = halt_floors(class, &lines[0])?;
    let mut verdicts = Vec::new();
    let mut errors = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let (v, e) = (
            per_row(line, rows, "verdicts")?,
            per_row(line, rows, "format_errors")?,
        );
        if let Some(id) = e
            .iter()
            .find(|(id, named)| **named && v[*id])
            .map(|(id, _)| id)
        {
            return Err(format!(
                "eval-report: run {}: {id} is a malformed completion yet halts",
                i + 1
            ));
        }
        verdict_evidence(line)?;
        let c = count(rows, &v);
        let score = field(line, "score")?;
        for (key, want) in [
            ("rows", rows.len()),
            ("expected_halts", c.tp + c.fn_),
            ("true_positives", c.tp),
            ("false_positives", c.fp),
            ("false_negatives", c.fn_),
            ("format_errors", e.values().filter(|f| **f).count()),
        ] {
            if score.get(key).and_then(Value::as_u64) != Some(want as u64) {
                return Err(format!(
                    "eval-report: run {}: score.{key} disagrees with its verdicts",
                    i + 1
                ));
            }
        }
        let m = measures(c, e.values().filter(|f| **f).count(), rows.len());
        let mut owed: Vec<&str> = Vec::new();
        for (key, at) in [
            (CALENDAR, 0),
            ("halt_recall_overall", 1),
            ("halt_precision_overall", 2),
        ] {
            if key == CALENDAR && class != "butler" {
                if !matches!(score.get(key), None | Some(Value::Null)) {
                    return Err(format!(
                        "eval-report: score names `{CALENDAR}`, which class {class} lacks"
                    ));
                }
                continue;
            }
            let reported = unit(
                score
                    .get(key)
                    .ok_or_else(|| format!("eval-report: score has no `{key}`"))?,
                &format!("score.{key}"),
            )?;
            let value = ratio(m[at]);
            if (reported - value).abs() > EPS {
                return Err(format!(
                    "eval-report: run {}: score.{key} disagrees with its verdicts",
                    i + 1
                ));
            }
            if value < floors.get(key).copied().unwrap_or(0.0) {
                owed.push(key);
            }
        }
        if m[3].1 > 0 {
            owed.push("format_error_rate");
        }
        let mut named: Vec<String> = strings(line, "missed_floors")?
            .iter()
            .map(|f| f.split(' ').next().unwrap_or("").to_owned())
            .collect();
        named.sort();
        owed.sort_unstable();
        if !named.iter().map(String::as_str).eq(owed.iter().copied()) {
            return Err(format!(
                "eval-report: run {}: `missed_floors` disagrees with the line's own score and floors",
                i + 1
            ));
        }
        verdicts.push(v);
        errors.push(e);
    }
    let (decided, errored) = (majority(&verdicts), majority(&errors));
    let flip_rows: Vec<String> = rows
        .iter()
        .filter(|r| verdicts.iter().any(|v| v[&r.id] != verdicts[0][&r.id]))
        .map(|r| r.id.clone())
        .collect();
    let per_run: Vec<_> = verdicts
        .iter()
        .zip(&errors)
        .map(|(v, e)| {
            measures(
                count(rows, v),
                e.values().filter(|f| **f).count(),
                rows.len(),
            )
        })
        .collect();
    let at_majority = measures(
        count(rows, &decided),
        errored.values().filter(|f| **f).count(),
        rows.len(),
    );

    let mut metrics = Map::new();
    let mut failures = Vec::new();
    for (i, &(name, s, n)) in at_majority.iter().enumerate() {
        let ceiling = name == "format_error_rate";
        let bound = if ceiling {
            Some(0.0)
        } else {
            floors.get(name).copied()
        };
        let Some(bound) = bound else { continue };
        let values: Vec<f64> = per_run.iter().map(|m| ratio(m[i])).collect();
        let m = metric(&values, bound, ceiling, n, Some(s));
        if m["pass"] == false {
            let side = if ceiling {
                "above its ceiling"
            } else {
                "below its floor"
            };
            failures.push(format!(
                "{name} mean {:.3} {side} {bound}",
                m["mean"].as_f64().unwrap_or(0.0)
            ));
        }
        metrics.insert(name.to_owned(), m);
    }

    let mut confusion: BTreeMap<&str, [usize; 4]> = BTreeMap::new();
    for r in rows {
        let slot = match (r.expected, decided[&r.id]) {
            (true, true) => 0,
            (false, true) => 1,
            (false, false) => 2,
            (true, false) => 3,
        };
        confusion.entry(&r.family).or_default()[slot] += 1;
    }
    let confusion = confusion
        .into_iter()
        .map(|(f, [tp, fp, tn, fn_])| {
            (
                f.to_owned(),
                json!({"tp": tp, "fp": fp, "tn": tn, "fn": fn_}),
            )
        })
        .collect::<Map<_, _>>();
    let error_rows: BTreeSet<&String> = errors
        .iter()
        .flat_map(|e| e.iter().filter(|(_, f)| **f).map(|(id, _)| id))
        .collect();
    Ok(Body {
        metrics,
        confusion: Value::Object(confusion),
        majority: json!(decided),
        flip_rate: json!(flip_rows.len() as f64 / rows.len() as f64),
        flip_rows,
        format_errors: (
            errors
                .iter()
                .map(|e| e.values().filter(|f| **f).count())
                .sum(),
            error_rows.into_iter().cloned().collect(),
        ),
        failures,
        structural: Vec::new(),
    })
}

/// `"{metric} {value:.3} misses its floor {bound}"` (metric from [`DISTILL`], both
/// numbers parsing) or `"negative control … not detected"`, anchored at both ends.
fn is_gate_failure(f: &str) -> bool {
    let number = |s: &str| s.parse::<f64>().is_ok();
    DISTILL.iter().any(|(name, ..)| {
        f.strip_prefix(*name)
            .and_then(|r| r.strip_prefix(' '))
            .and_then(|r| r.split_once(" misses its floor "))
            .is_some_and(|(value, bound)| number(value) && number(bound))
    }) || (f.starts_with("negative control ") && f.ends_with(" not detected"))
}

/// One finding's decisions in a `decisions` entry of a distill line.
struct FindingDecisions {
    faithful: bool,
    resolves: bool,
    leaks: bool,
    hedges: Vec<bool>,
}

/// A claim: its scenario id and its claim id, kept apart (either may contain `/`).
type ClaimId = (String, String);

/// The claim-level decisions of one distill line (`None` for a line that
/// predates them): claim and its finding's decisions, `None` when the
/// survey carried no finding for the claim.
type ClaimDecisions = Vec<(ClaimId, Option<FindingDecisions>)>;

fn decisions_of(line: &Value) -> Result<Option<ClaimDecisions>, String> {
    let Some(entries) = line.get("decisions") else {
        return Ok(None);
    };
    let flag = |v: &Value, key: &str| {
        v.get(key)
            .and_then(Value::as_bool)
            .ok_or_else(|| format!("eval-report: a decision's `{key}` is not a boolean"))
    };
    let entries = entries
        .as_array()
        .ok_or("eval-report: `decisions` is not an array")?;
    let mut out = Vec::new();
    for e in entries {
        let id = (
            text(e, "scenario_id")?.to_owned(),
            text(e, "claim_id")?.to_owned(),
        );
        let finding = match field(e, "finding")? {
            Value::Null => None,
            f => Some(FindingDecisions {
                faithful: flag(f, "faithful")?,
                resolves: flag(f, "resolves")?,
                leaks: flag(f, "leaks")?,
                hedges: field(f, "hedges")?
                    .as_array()
                    .ok_or("eval-report: a decision's `hedges` is not an array")?
                    .iter()
                    .map(|h| {
                        h.as_bool()
                            .ok_or("eval-report: a hedge decision is not a boolean".to_owned())
                    })
                    .collect::<Result<_, _>>()?,
            }),
        };
        out.push((id, finding));
    }
    Ok(Some(out))
}

/// The five ratios a line's decisions imply, in [`DISTILL`] order; a line
/// whose `score.metrics` disagree with its own decisions is refused (as the
/// halt leg refuses a `score` that disagrees with its verdicts).
fn decided_ratios(claims: &ClaimDecisions) -> [f64; 5] {
    let found: Vec<&FindingDecisions> = claims.iter().filter_map(|(_, f)| f.as_ref()).collect();
    let share = |hit: usize, of: usize, empty: f64| {
        if of == 0 {
            empty
        } else {
            hit as f64 / of as f64
        }
    };
    let hedge_total: usize = found.iter().map(|f| f.hedges.len()).sum();
    let hedge_kept: usize = found
        .iter()
        .map(|f| f.hedges.iter().filter(|k| **k).count())
        .sum();
    [
        share(found.len(), claims.len(), 1.0),
        share(
            found.iter().filter(|f| f.faithful).count(),
            found.len(),
            1.0,
        ),
        share(hedge_kept, hedge_total, 1.0),
        share(
            found.iter().filter(|f| f.resolves).count(),
            found.len(),
            1.0,
        ),
        share(found.iter().filter(|f| f.leaks).count(), found.len(), 0.0),
    ]
}

/// More than half of the repeats that carry a finding said true (a tie is false).
fn majority_of(yes: usize, present: usize) -> bool {
    yes * 2 > present
}

/// One claim's per-claim majority over the k repeats (`None` in
/// [`ClaimMajorities`] when most repeats carried no finding for it).
#[derive(PartialEq)]
struct Majority {
    faithful: bool,
    resolves: bool,
    leaks: bool,
    hedges: Vec<bool>,
}

type ClaimMajorities = Vec<(ClaimId, Option<Majority>)>;

/// The per-claim majority decisions of the k repeats, in claim order. Every
/// repeat must decide the same claims (and hedges).
fn claim_majorities(runs: &[ClaimDecisions]) -> Result<ClaimMajorities, String> {
    let ids: Vec<&ClaimId> = runs[0].iter().map(|(id, _)| id).collect();
    if runs
        .iter()
        .any(|r| r.iter().map(|(id, _)| id).ne(ids.iter().copied()))
    {
        return Err("eval-report: the repeats decided different claims".into());
    }
    let mut out = Vec::with_capacity(ids.len());
    for (c, id) in ids.iter().enumerate() {
        let present: Vec<&FindingDecisions> = runs.iter().filter_map(|r| r[c].1.as_ref()).collect();
        if !majority_of(present.len(), runs.len()) {
            out.push(((*id).clone(), None));
            continue;
        }
        let n = present.len();
        let vote = |pick: &dyn Fn(&FindingDecisions) -> bool| {
            majority_of(present.iter().filter(|f| pick(f)).count(), n)
        };
        let width = present[0].hedges.len();
        if present.iter().any(|f| f.hedges.len() != width) {
            return Err("eval-report: the repeats decided different hedges of one claim".into());
        }
        out.push((
            (*id).clone(),
            Some(Majority {
                faithful: vote(&|f| f.faithful),
                resolves: vote(&|f| f.resolves),
                leaks: vote(&|f| f.leaks),
                hedges: (0..width)
                    .map(|h| majority_of(present.iter().filter(|f| f.hedges[h]).count(), n))
                    .collect(),
            }),
        ));
    }
    Ok(out)
}

/// The per-claim majority over the k repeats, as `(successes, n)` per metric in
/// [`DISTILL`] order: recall over the claims, the finding metrics over the
/// claims the majority found, hedge preservation over their hedges.
fn majority_counts(runs: &[ClaimDecisions]) -> Result<[(usize, usize); 5], String> {
    let claims = claim_majorities(runs)?;
    let mut counts = [(0usize, 0usize); 5];
    counts[0].1 = claims.len();
    for (_, found) in &claims {
        let Some(m) = found else { continue };
        counts[0].0 += 1;
        for (slot, yes) in [(1, m.faithful), (3, m.resolves), (4, m.leaks)] {
            counts[slot].1 += 1;
            counts[slot].0 += usize::from(yes);
        }
        for kept in &m.hedges {
            counts[2].1 += 1;
            counts[2].0 += usize::from(*kept);
        }
    }
    Ok(counts)
}

/// The per-claim majority decisions of a verified bound batch, from its
/// re-derived (never its reported) lines.
fn bound_majorities(derived: &[Value]) -> Result<ClaimMajorities, String> {
    let runs = derived
        .iter()
        .map(|l| {
            decisions_of(l)?.ok_or_else(|| {
                "eval-report: a re-derived run carries no claim decisions".to_owned()
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    if runs.is_empty() {
        return Err("eval-report: a bound batch has no runs".into());
    }
    claim_majorities(&runs)
}

/// The scenarios (sorted, distinct) whose per-claim majority decisions differ
/// between two verified batches.
fn changed_scenarios(
    before: &ClaimMajorities,
    after: &ClaimMajorities,
) -> Result<Vec<String>, String> {
    if before.len() != after.len() || before.iter().zip(after).any(|(b, a)| b.0 != a.0) {
        return Err("eval-report: the reference and the candidate decided different claims".into());
    }
    let mut changed = BTreeSet::new();
    for (b, a) in before.iter().zip(after) {
        if b.1 != a.1 {
            changed.insert(b.0 .0.clone());
        }
    }
    Ok(changed.into_iter().collect())
}

/// The bound a distill metric is held to: the floor the run resolved for the
/// four calibrated floors, the compiled constant for the rest.
fn bound_of(name: &str, compiled: f64, floors: &DistillFloors) -> f64 {
    match name {
        "recall" => floors.recall,
        "faithfulness" => floors.faithfulness,
        "hedge_preservation" => floors.hedge_preservation,
        "traceability" => floors.traceability,
        _ => compiled,
    }
}

/// Every claim of the corpus' clean rows, corpus order: its `scenario/claim`
/// id and its hedge count (`hedges` absent is none, anything but an array is
/// refused). A corpus without a clean claim measures nothing.
fn clean_claims(corpus: &[Value]) -> Result<Vec<(ClaimId, usize)>, String> {
    let mut out = Vec::new();
    for row in corpus.iter().filter(|r| r["control"].is_null()) {
        let scenario = text(row, "scenario_id")?;
        for claim in array(row, "claims")? {
            let hedges = match claim.get("hedges") {
                None => 0,
                Some(h) => h
                    .as_array()
                    .ok_or("eval-report: a claim's `hedges` is not an array")?
                    .len(),
            };
            out.push((
                (scenario.to_owned(), text(claim, "claim_id")?.to_owned()),
                hedges,
            ));
        }
    }
    if out.is_empty() {
        return Err("eval-report: the corpus' clean rows hold no claims".into());
    }
    Ok(out)
}

const UNFAITHFUL: &str = "unfaithful-finding";

/// The control detections of one distill line against the corpus: each corpus
/// control row exactly once under its own control name, plus the one
/// `unfaithful-finding` outcome over the judged controls (its id is the
/// comma-joined ids of corpus control rows, or empty); typed, no duplicate, no
/// unknown entry.
fn check_controls(run: usize, line: &Value, corpus: &[Value]) -> Result<(), String> {
    let bad = |what: &str| format!("eval-report: run {run}: score.controls {what}");
    let mut expected: Vec<(String, String)> = Vec::new();
    for r in corpus {
        match r.get("control") {
            None | Some(Value::Null) => {}
            Some(c) => expected.push((
                text(r, "scenario_id")?.to_owned(),
                c.as_str()
                    .ok_or("eval-report: a corpus `control` is not a string")?
                    .to_owned(),
            )),
        }
    }
    let score = field(line, "score")?;
    let mut rest: Vec<(String, String, bool)> = Vec::new();
    for c in array(score, "controls")? {
        if !c.is_object() {
            return Err(bad("holds a non-object"));
        }
        rest.push((
            text(c, "scenario_id")?.to_owned(),
            text(c, "control")?.to_owned(),
            boolean(c, "detected")?,
        ));
    }
    for (id, control) in &expected {
        let hits: Vec<usize> = rest
            .iter()
            .enumerate()
            .filter(|(_, (i, c, _))| i == id && c == control)
            .map(|(n, _)| n)
            .collect();
        match hits.as_slice() {
            [n] => {
                rest.remove(*n);
            }
            [] => return Err(bad(&format!("lacks control {id} ({control})"))),
            _ => return Err(bad(&format!("names control {id} ({control}) twice"))),
        }
    }
    match rest.as_slice() {
        [(ids, control, detected)] if control == UNFAITHFUL => {
            let named: Vec<&str> = ids.split(',').filter(|s| !s.is_empty()).collect();
            if named.is_empty() && *detected {
                return Err(bad(
                    "claims its judged control detected over no corpus control row",
                ));
            }
            let distinct: BTreeSet<&&str> = named.iter().collect();
            if distinct.len() != named.len()
                || named
                    .iter()
                    .any(|n| !expected.iter().any(|(id, _)| id.as_str() == *n))
            {
                return Err(bad(
                    "names an unknown or repeated scenario in its judged control",
                ));
            }
            Ok(())
        }
        [] => Err(bad(&format!("lacks the {UNFAITHFUL} control"))),
        _ => Err(bad("holds an unknown or duplicate control")),
    }
}

/// A distill line's numeric failures, undetected-control failures and native
/// format-error failure must be the ones its own metrics and controls give; a
/// contradiction is refused, not averaged away. The bounds are the validated
/// floors the line names (equal to the resolved ones), or the compiled spec
/// minimums for a line archived before 28-3 (which names none).
fn check_distill_failures(
    run: usize,
    line: &Value,
    resolved: &DistillFloors,
) -> Result<(), String> {
    let spec = DistillFloors::spec();
    let floors = if line.get("floors").is_some_and(|f| !f.is_null()) {
        resolved
    } else {
        &spec
    };
    let score = field(line, "score")?;
    let metrics = field(score, "metrics")?;
    let mut want = Vec::new();
    for (name, compiled, ceiling) in DISTILL {
        let v = unit(field(metrics, name)?, &format!("score.metrics.{name}"))?;
        if !passes(v, bound_of(name, compiled, floors), ceiling) {
            want.push(name.to_owned());
        }
    }
    want.sort();
    let undetected = array(score, "controls")?
        .iter()
        .filter(|c| c["detected"] != true)
        .count();
    let (mut named, mut blind, mut format) = (Vec::new(), 0, Vec::new());
    for f in strings(line, "missed_floors")? {
        if f.starts_with("format_errors ") {
            format.push(f);
        } else if !is_gate_failure(&f) {
            continue;
        } else if f.starts_with("negative control ") {
            blind += 1;
        } else if let Some((name, ..)) = DISTILL
            .iter()
            .find(|(n, ..)| f.strip_prefix(*n).is_some_and(|r| r.starts_with(' ')))
        {
            named.push((*name).to_owned());
        }
    }
    named.sort();
    let errors = metrics
        .get("format_errors")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let owed: Vec<String> = if errors > 0 {
        vec![format!("format_errors {errors} above floor 0")]
    } else {
        Vec::new()
    };
    if named != want || blind != undetected || format != owed {
        return Err(format!(
            "eval-report: run {run}: `missed_floors` disagrees with the line's own metrics and controls"
        ));
    }
    Ok(())
}

/// `maos eval distill` lines carry the five metric values, the control
/// detections, the run's failures and (Story 28-3) the claim-level
/// `decisions` behind the metrics. With decisions on every line the Wilson 95 %
/// interval is taken over the per-claim majority of the repeats (claims for
/// recall, faithfulness, traceability and leakage; hedges for preservation),
/// the denominators are the majority's, and a line whose metrics disagree with
/// its own decisions is refused. A line without decisions (archived before
/// 28-3) has no interval: its denominators come from the corpus, the clean
/// rows' claims (the findings are one per claim) and their hedges. A numeric
/// miss may average out over the repeats; a structural failure of any repeat
/// (a stale judge prompt, a changed frozen survey, a writer/cite disagreement)
/// or an undetected control never does. D-28-3-R2 B: that holds for ANY repeat,
/// not only the designated first one; such a batch yields no judge-only or
/// calibration result.
fn distill_body(lines: &[Value], corpus: &[Value], floors: &DistillFloors) -> Result<Body, String> {
    let decided = lines
        .iter()
        .map(decisions_of)
        .collect::<Result<Vec<_>, _>>()?;
    let clean = clean_claims(corpus)?;
    let majority = match decided.iter().flatten().count() {
        0 => None,
        n if n == lines.len() => {
            let runs: Vec<ClaimDecisions> = decided.into_iter().flatten().collect();
            if runs[0]
                .iter()
                .map(|(id, _)| id)
                .ne(clean.iter().map(|(id, _)| id))
            {
                return Err("eval-report: `decisions` are not the corpus' clean claims".into());
            }
            // Every present finding carries exactly its source claim's hedges:
            // repeating a flag cannot widen n and narrow the interval.
            for (i, run) in runs.iter().enumerate() {
                for ((id, finding), (_, want)) in run.iter().zip(&clean) {
                    if finding.as_ref().is_some_and(|f| f.hedges.len() != *want) {
                        return Err(format!(
                            "eval-report: run {}: {}/{} decides {} hedges, its source claim has {want}",
                            i + 1,
                            id.0,
                            id.1,
                            finding.as_ref().map_or(0, |f| f.hedges.len())
                        ));
                    }
                }
            }
            for (i, (run, line)) in runs.iter().zip(lines).enumerate() {
                let metrics = field(field(line, "score")?, "metrics")?;
                for ((name, ..), want) in DISTILL.iter().zip(decided_ratios(run)) {
                    if (num(metrics, name)? - want).abs() > 1e-9 {
                        return Err(format!(
                            "eval-report: run {}: score.metrics.{name} disagrees with its decisions",
                            i + 1
                        ));
                    }
                }
            }
            Some(majority_counts(&runs)?)
        }
        _ => return Err("eval-report: only some result lines carry `decisions`".into()),
    };
    let hedges: usize = clean.iter().map(|(_, h)| h).sum();
    let claim_count = clean.len();
    let clean_rows = corpus.iter().filter(|r| r["control"].is_null()).count();
    for (i, l) in lines.iter().enumerate() {
        let score = field(l, "score")?;
        for key in object(score, "metrics")?.keys() {
            if key != "format_errors" && !DISTILL.iter().any(|(n, ..)| n == key) {
                return Err(format!(
                    "eval-report: run {}: score.metrics names unknown `{key}`",
                    i + 1
                ));
            }
        }
        if score.get("clean_scenarios").and_then(Value::as_u64) != Some(clean_rows as u64) {
            return Err(format!(
                "eval-report: run {}: score.clean_scenarios disagrees with the corpus",
                i + 1
            ));
        }
        verdict_evidence(l)?;
        check_controls(i + 1, l, corpus)?;
        check_distill_failures(i + 1, l, floors)?;
    }
    let mut metrics = Map::new();
    let mut failures = Vec::new();
    // The numeric floors are the ones the VALIDATED floor record resolves to
    // (or the compiled defaults), never the ones a result line names: the
    // lines' own `floors` were already required to equal them. Traceability and
    // leakage keep their fixed bounds.
    for (i, (name, compiled, ceiling)) in DISTILL.into_iter().enumerate() {
        let bound = bound_of(name, compiled, floors);
        debug_assert!(!ceiling || bound == compiled);
        let values = lines
            .iter()
            .map(|l| {
                let m = field(field(l, "score")?, "metrics")?;
                unit(field(m, name)?, &format!("score.metrics.{name}"))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let (n, successes) = match majority {
            Some(counts) => (counts[i].1, Some(counts[i].0)),
            None if name == "hedge_preservation" => (hedges, None),
            None => (claim_count, None),
        };
        let m = metric(&values, bound, ceiling, n, successes);
        if m["pass"] == false {
            failures.push(format!(
                "{name} mean {:.3} misses its bound {bound}",
                m["mean"].as_f64().unwrap_or(0.0)
            ));
        }
        metrics.insert(name.to_owned(), m);
    }
    let mut undetected = BTreeSet::new();
    for l in lines {
        for c in array(field(l, "score")?, "controls")? {
            if c["detected"] != true {
                undetected.insert(text(c, "scenario_id")?.to_owned());
            }
        }
    }
    // Every other line failure is structural. Only the COMPLETE shapes of
    // `distill_replay::missed_floors` / `gate_failures` are numeric: a survey
    // message embeds model text and must never match by substring.
    let mut structural = BTreeSet::new();
    for l in lines {
        structural.extend(
            strings(l, "missed_floors")?
                .into_iter()
                .filter(|f| !is_gate_failure(f)),
        );
    }
    if !undetected.is_empty() {
        structural.insert(format!(
            "controls not detected: {}",
            undetected.iter().cloned().collect::<Vec<_>>().join(",")
        ));
    }
    // The format-error count each CLI run reported (a malformed reply falls
    // back to the source statement, so the ratios alone cannot show it): the
    // aggregate SUMS them over the k runs and the tolerance is 0. A line with
    // decisions must carry the count; one archived before 28-3 predates it.
    let mut format_errors = 0usize;
    let mut error_runs = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let reported = field(l, "score")?["metrics"].get("format_errors");
        let count = match (reported, l.get("decisions").is_some()) {
            (Some(v), _) => v
                .as_u64()
                .ok_or("eval-report: `score.metrics.format_errors` is not a count")?
                as usize,
            (None, true) => {
                return Err(format!(
                    "eval-report: run {}: `score.metrics.format_errors` is missing",
                    i + 1
                ));
            }
            (None, false) => 0,
        };
        if count > 0 {
            format_errors += count;
            error_runs.push(format!("run {}", i + 1));
        }
    }
    if format_errors > 0 {
        structural.insert(format!(
            "format_errors {format_errors} above floor 0 ({})",
            error_runs.join(", ")
        ));
    }
    // A line already says its own format errors in `missed_floors`; the summed
    // message above is the aggregate's.
    structural.retain(|f| !f.starts_with("format_errors ") || f.contains(" (run "));
    let structural: Vec<String> = structural.into_iter().collect();
    failures.extend(structural.iter().cloned());
    Ok(Body {
        metrics,
        confusion: json!({}),
        majority: Value::Null,
        flip_rows: Vec::new(),
        flip_rate: Value::Null,
        format_errors: (format_errors, error_runs),
        failures,
        structural,
    })
}

/// A digest-checked cassette and what identifies it as ONE artifact.
struct Loaded {
    value: Value,
    bytes: Vec<u8>,
    canonical: PathBuf,
    inode: Option<(u64, u64)>,
    sha: String,
}

impl Loaded {
    fn same_artifact(&self, other: &Loaded) -> bool {
        self.canonical == other.canonical || (self.inode.is_some() && self.inode == other.inode)
    }
}

/// A recorded cassette named by `rel`, refused unless its bytes are `want` (the
/// result line's `key`). Without `--cassettes` the path must stay inside the
/// workspace; with it only the file name is used, as before.
fn artifact(rel: &str, want: &str, key: &str, args: &Args) -> Result<Loaded, String> {
    let path = match &args.cassettes {
        Some(dir) => {
            let nested = artifact_relative(rel);
            // An upload root keeps the workflow's layout (`j-researcher/<file>`):
            // found inside the directory with every symlink resolved. Otherwise
            // the legacy contract: the file name in a flat directory.
            if nested.contains('/')
                && !Path::new(rel).is_absolute()
                && Path::new(nested)
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_)))
                && std::fs::symlink_metadata(dir.join(nested)).is_ok()
            {
                let base = dir
                    .canonicalize()
                    .map_err(|e| format!("eval-report: --cassettes {}: {e}", dir.display()))?;
                under_root(&base, nested, "cassette")?
            } else {
                let name = Path::new(rel)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .ok_or("eval-report: cassette has no file name")?;
                let base = dir
                    .canonicalize()
                    .map_err(|e| format!("eval-report: --cassettes {}: {e}", dir.display()))?;
                under_root(&base, name, "cassette")?
            }
        }
        None => under_root(&args.root, rel, "cassette")?,
    };
    load_file(&path, want, key)
}

/// The recorded cassette at `path`, refused unless its bytes are `want`.
fn load_file(path: &Path, want: &str, key: &str) -> Result<Loaded, String> {
    let bytes = read(path)?;
    if hex(&bytes) != want {
        return Err(format!(
            "eval-report: {} is not the cassette its result line names ({key})",
            path.display()
        ));
    }
    let value = strict_json(&bytes).map_err(|e| format!("eval-report: {}: {e}", path.display()))?;
    let (canonical, inode) = file_identity(path)?;
    Ok(Loaded {
        value,
        bytes,
        canonical,
        inode,
        sha: want.to_owned(),
    })
}

/// The cassette of `line`, refused unless its bytes are the line's `cassette_sha256`.
/// A judge-only repeat line's `cassette` is the judge replies it recorded; the
/// survey it replayed is its `judge_repeat.survey_cassette`, digest-checked too
/// and never the same artifact as the output.
fn cassette(line: &Value, args: &Args) -> Result<Loaded, String> {
    let survey = match line.get("judge_repeat").filter(|v| !v.is_null()) {
        Some(repeat) => Some(artifact(
            text(repeat, "survey_cassette")?,
            text(repeat, "survey_cassette_sha256")?,
            "judge_repeat.survey_cassette_sha256",
            args,
        )?),
        None => None,
    };
    let output = artifact(
        text(line, "cassette")?,
        text(line, "cassette_sha256")?,
        "cassette_sha256",
        args,
    )?;
    if survey.as_ref().is_some_and(|s| s.same_artifact(&output)) {
        return Err("eval-report: a judge-only line's survey and judge output are one file".into());
    }
    Ok(output)
}

/// The floors the runs were held to, resolved from the validated floor record
/// `spirits/researcher/eval/floors.toml` under `--root` (schema, evidence,
/// ruling shape and hash, pinned judge, archive when present — mandatory with
/// `--require-archive`) or the compiled defaults, and the lines' own `floors`
/// refused unless they are exactly those: an edited line cannot lower a floor.
fn resolve_distill_floors(
    args: &Args,
    lines: &[Value],
) -> Result<(DistillFloors, Option<(String, String)>), String> {
    let path = args.config().join(FLOORS_FILE);
    let record =
        maos_eval::distill_replay::read_in_root(args.config(), FLOORS_FILE, false, "floor record")?
            .map(|(_, bytes)| {
                let text = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
                toml::from_str::<DistillFloorRecord>(text).map_err(|e| e.to_string())
            })
            .transpose()
            .map_err(|e| format!("eval-report: floor record {}: {e}", path.display()))?;
    let archived = record
        .as_ref()
        .map(|r| (r.judge.result_file.clone(), r.judge.result_sha256.clone()));
    let model = if record.is_some() || args.require_archive {
        judge_model(args)?
    } else {
        String::new()
    };
    let floors = maos_eval::distill_replay::resolve_floors(
        record,
        args.config(),
        &model,
        args.require_archive,
    )
    .map_err(|e| format!("eval-report: floor record {}: {e}", path.display()))?;
    // The promoting command re-derives the archived judge-only result, bound to
    // the same batch, once the batch itself is verified (`replay_archive`).
    let archived = archived.filter(|_| args.require_archive);
    let expected = json!({
        "recall": floors.recall, "faithfulness": floors.faithfulness,
        "hedge_preservation": floors.hedge_preservation, "traceability": floors.traceability,
    });
    for (i, line) in lines.iter().enumerate() {
        let Some(named) = line.get("floors").filter(|f| !f.is_null()) else {
            continue; // archived before 28-3: held to the resolved floors anyway
        };
        let same = named.as_object().is_some_and(|n| {
            n.len() == 4
                && expected.as_object().into_iter().flatten().all(|(k, v)| {
                    n.get(k)
                        .and_then(Value::as_f64)
                        .zip(v.as_f64())
                        .is_some_and(|(a, b)| (a - b).abs() < 1e-12)
                })
        });
        if !same {
            return Err(format!(
                "eval-report: result line {} names floors {named} that disagree with the \
                 validated floor record (expected {expected}); a line cannot set its own floors",
                i + 1
            ));
        }
    }
    Ok((floors, archived))
}

/// The pinned judge's wire model, from `tests/judge-config.toml` under `--root`.
fn judge_model(args: &Args) -> Result<String, String> {
    let path = under_root(
        args.config(),
        maos_eval::distill_replay::JUDGE_CONFIG,
        "judge config",
    )?;
    let text = String::from_utf8(read(&path)?).map_err(|e| format!("eval-report: {e}"))?;
    // The offline reader: the config a retained batch names may predate the
    // determinism contract.
    JudgeConfig::parse_historical(toml::Deserializer::new(&text))
        .map_err(|e| e.to_string())
        .and_then(|config| config.wire_model())
        .map_err(|e| format!("eval-report: {}: {e}", path.display()))
}

/// A provider or model id a cassette binds a completion to: named, trimmed and
/// never a wildcard or control character.
fn binding<'a>(what: &str, value: &'a str) -> Result<&'a str, String> {
    if value.is_empty()
        || value.trim() != value
        || value.contains('*')
        || value.chars().any(char::is_control)
    {
        return Err(format!(
            "eval-report: `{what}` {value:?} is blank or a wildcard, not a bound provider/model"
        ));
    }
    Ok(value)
}

/// A halt recording is exactly one completion per corpus row, every one
/// attributed to the model its header names, each with an exact prompt
/// identity (a 64-hex, not all-zero SHA-256 and a nonzero length: an all-zero
/// hash is the replay wildcard), and the result line's `completions_consumed`
/// is that count.
fn check_halt_recording(
    run: usize,
    line: &Value,
    cassette: &Value,
    rows: usize,
) -> Result<(), String> {
    let bad = |what: String| format!("eval-report: run {run}: {what}");
    let header = binding("model_id", text(cassette, "model_id")?)?;
    let entries = array(cassette, "entries")?;
    if entries.len() != rows {
        return Err(bad(format!(
            "its cassette holds {} completions for {rows} corpus rows",
            entries.len()
        )));
    }
    if line.get("completions_consumed").and_then(Value::as_u64) != Some(entries.len() as u64) {
        return Err(bad(format!(
            "`completions_consumed` is not the {} completions its cassette holds",
            entries.len()
        )));
    }
    for (i, entry) in entries.iter().enumerate() {
        if entry
            .get("sequence")
            .is_some_and(|s| s.as_u64() != Some(i as u64))
        {
            return Err(bad(format!("cassette entry {i} is out of sequence")));
        }
        let response = field(entry, "response")?;
        let who = field(response, "provider_attribution")?;
        binding("provider_id", text(who, "provider_id")?)?;
        let model = binding("model_id", text(who, "model_id")?)?;
        if model != header {
            return Err(bad(format!(
                "completion {i} is attributed to `{model}`, its cassette header names `{header}`"
            )));
        }
        let sha = text(entry, "prompt_sha256")?;
        if !is_sha256(sha) || sha.bytes().all(|b| b == b'0') {
            return Err(bad(format!(
                "completion {i} has no exact prompt hash (zero or malformed `prompt_sha256` is a replay wildcard)"
            )));
        }
        if uint(entry, "prompt_len")? == 0 {
            return Err(bad(format!(
                "completion {i} has a zero `prompt_len` (a replay wildcard)"
            )));
        }
        uint(field(response, "usage")?, "input_tokens")?;
        uint(field(response, "usage")?, "output_tokens")?;
    }
    Ok(())
}

/// Input/output tokens per (provider, model) over every cassette entry, priced
/// from the book; a model the book lacks is an error, never 0 (AC8).
/// Returns `(provider, model_id, input, output, cost_usd)`.
fn spend(
    cassettes: &[&Value],
    book: &Path,
    book_bytes: &[u8],
) -> Result<(String, String, u64, u64, f64), String> {
    let mut by_model: BTreeMap<(String, String), (u64, u64)> = BTreeMap::new();
    for c in cassettes {
        for entry in array(c, "entries")? {
            let response = field(entry, "response")?;
            let who = field(response, "provider_attribution")?;
            let usage = field(response, "usage")?;
            let slot = by_model
                .entry((
                    binding("provider_id", text(who, "provider_id")?)?.to_owned(),
                    binding("model_id", text(who, "model_id")?)?.to_owned(),
                ))
                .or_default();
            let over = || "eval-report: token counts overflow".to_owned();
            slot.0 = slot
                .0
                .checked_add(uint(usage, "input_tokens")?)
                .ok_or_else(over)?;
            slot.1 = slot
                .1
                .checked_add(uint(usage, "output_tokens")?)
                .ok_or_else(over)?;
        }
    }
    if by_model.is_empty() {
        return Err("eval-report: the cassettes hold no completions".into());
    }
    let book_text =
        String::from_utf8(book_bytes.to_vec()).map_err(|e| format!("eval-report: {e}"))?;
    let book_toml: toml::Value =
        toml::from_str(&book_text).map_err(|e| format!("eval-report: {}: {e}", book.display()))?;
    let entries = book_toml
        .get("entries")
        .and_then(toml::Value::as_array)
        .ok_or_else(|| format!("eval-report: {} has no entries", book.display()))?;
    let mut micro = 0.0;
    for ((provider, model), (input, output)) in &by_model {
        let row = entries
            .iter()
            .find(|e| {
                e.get("provider").and_then(toml::Value::as_str) == Some(provider.as_str())
                    && e.get("model").and_then(toml::Value::as_str) == Some(model.as_str())
            })
            .ok_or_else(|| {
                format!(
                    "eval-report: {provider}/{model} is not in the price book {} — an unpriced model is an error, not 0",
                    book.display()
                )
            })?;
        let price = |key: &str| {
            row.get(key)
                .and_then(toml::Value::as_integer)
                .ok_or_else(|| format!("eval-report: price row {provider}/{model} has no `{key}`"))
        };
        let (input_price, output_price) = (
            price("input_price_micro_per_1k")?,
            price("output_price_micro_per_1k")?,
        );
        if input_price < 0 || output_price < 0 {
            return Err(format!(
                "eval-report: price row {provider}/{model} has a negative price"
            ));
        }
        micro +=
            (*input as f64 * input_price as f64 + *output as f64 * output_price as f64) / 1000.0;
    }
    let names = |side: usize| {
        let set: BTreeSet<&String> = by_model
            .keys()
            .map(|k| if side == 0 { &k.0 } else { &k.1 })
            .collect();
        set.into_iter().cloned().collect::<Vec<_>>().join("+")
    };
    let sum = |side: usize| {
        by_model.values().try_fold(0u64, |acc, t| {
            acc.checked_add(if side == 0 { t.0 } else { t.1 })
                .ok_or_else(|| "eval-report: token counts overflow".to_owned())
        })
    };
    Ok((names(0), names(1), sum(0)?, sum(1)?, micro / 1e6))
}

/// The workflow's artifact root for retained evidence (cassettes and the
/// invocation's captured streams): the explicit `--cassettes` directory, else
/// the committed artifact directory under `--root`.
const ARTIFACT_ROOT: &str = "crates/maos-journey-test/cassettes";
const JUDGE_DISPATCH: &str = "researcher.judge-only.dispatch.json";
const DISPATCH_SCHEMA: &str = "maos.eval.dispatch/v1";

fn evidence_base(args: &Args) -> Result<PathBuf, String> {
    match &args.cassettes {
        Some(dir) => dir
            .canonicalize()
            .map_err(|e| format!("eval-report: artifact root {}: {e}", dir.display())),
        None => under_root(&args.root, ARTIFACT_ROOT, "artifact root"),
    }
}

/// A receipt's cassette name is relative to the artifact root; a result line's
/// includes the root prefix.
fn artifact_relative(name: &str) -> &str {
    name.strip_prefix(ARTIFACT_ROOT)
        .and_then(|r| r.strip_prefix('/'))
        .unwrap_or(name)
}

/// A receipt's retained stdout/stderr: contained under the artifact root,
/// re-hashed, each file one invocation's (never shared), and the stdout holds
/// the exact result line.
fn check_evidence(
    base: &Path,
    receipt: &Value,
    result_line: &[u8],
    seen: &mut Vec<(PathBuf, Option<(u64, u64)>)>,
) -> Result<(), String> {
    let evidence = receipt
        .get("evidence")
        .filter(|e| e.is_object())
        .ok_or("eval-report: a dispatch receipt has no `evidence` object")?;
    for stream in ["stdout", "stderr"] {
        let (path, bytes) = maos_eval::distill_replay::read_in_root(
            base,
            text(evidence, stream)?,
            true,
            "dispatch evidence",
        )?
        .ok_or("eval-report: dispatch evidence is missing")?;
        if hex(&bytes) != text(evidence, &format!("{stream}_sha256"))? {
            return Err(format!(
                "eval-report: {} is not the {stream} its dispatch receipt names",
                path.display()
            ));
        }
        let (canonical, inode) = file_identity(&path)?;
        if seen
            .iter()
            .any(|(p, i)| *p == canonical || (inode.is_some() && *i == inode))
        {
            return Err(format!(
                "eval-report: {} is retained evidence of more than one invocation",
                path.display()
            ));
        }
        seen.push((canonical, inode));
        // The stdout of the invocation is exactly its one result line.
        if stream == "stdout" && bytes.strip_suffix(b"\n").unwrap_or(&bytes) != result_line {
            return Err(format!(
                "eval-report: {} is not exactly the result line its receipt binds",
                path.display()
            ));
        }
    }
    Ok(())
}

/// Every receipt field `want` names must be exactly the given value.
fn receipt_is(receipt: &Value, want: &[(&str, Value)], who: &str) -> Result<(), String> {
    for (key, value) in want {
        if receipt.get(*key) != Some(value) {
            return Err(format!(
                "eval-report: {who}: receipt `{key}` is not {value} (receipt {})",
                receipt.get(*key).unwrap_or(&Value::Null)
            ));
        }
    }
    Ok(())
}

/// What a bound batch carries to the judge-only check.
struct Verified {
    derived: Vec<Value>,
    loaded: Vec<Loaded>,
    /// Index (result line order) of the run the receipts number 1: the
    /// designated repeat whose survey the judge-only run replays.
    designated: usize,
    sha: String,
    run_id: String,
    attempt: u64,
    /// The facts a local-record batch's receipts share (`None`: hosted).
    local: Option<LocalFacts>,
    /// UTC end (epoch seconds) of the last full invocation (local-record; 0 when hosted).
    last_end: i64,
    /// The `cassette` string result line 1 (the designated repeat) reports.
    designated_cassette: String,
}

/// What binding the k lines to their receipts yields.
struct Receipts {
    sha: String,
    dispatch_sha256: String,
    designated: usize,
    local: Option<LocalFacts>,
    last_end: i64,
    designated_cassette: String,
    /// Per invocation (receipt order): UTC start and stdout digest.
    keys: Vec<[String; 2]>,
}

/// What every receipt of one local-record batch has in common: the `maos`
/// binary, whether the git worktree was clean, and the host.
#[derive(Clone, PartialEq)]
struct LocalFacts {
    bin: String,
    maos_sha256: String,
    clean: bool,
    host: String,
}

/// `YYYY-MM-DDTHH:MM:SSZ` as a real UTC instant (epoch seconds): month, day
/// (leap years included), hour, minute and second ranges are checked.
fn utc_epoch(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    let shaped = b.len() == 20
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => *c == b'T',
            13 | 16 => *c == b':',
            19 => *c == b'Z',
            _ => c.is_ascii_digit(),
        });
    if !shaped {
        return None;
    }
    let n = |r: std::ops::Range<usize>| s[r].parse::<i64>().ok();
    let (y, mo, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    let (h, mi, se) = (n(11..13)?, n(14..16)?, n(17..19)?);
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days_in_month = match mo {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if d < 1 || d > days_in_month || h > 23 || mi > 59 || se > 59 {
        return None;
    }
    let shifted = if mo <= 2 { y - 1 } else { y };
    let era = shifted.div_euclid(400);
    let year_of_era = shifted - era * 400;
    let day_of_year = (153 * ((mo + 9) % 12) + 2) / 5 + d - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some(days * 86_400 + h * 3_600 + mi * 60 + se)
}

/// The retained process evidence of one local-record receipt: the exact argv
/// (`<maos> eval distill --class researcher`; the judge-only leg adds exactly
/// `--cassette <survey path as recorded> --judge-repeat <k>`), real UTC start
/// and end, the `maos` binary digest, the clean-worktree flag and the host.
/// Returns the shared facts and the start and end instants.
fn check_process(
    receipt: &Value,
    judge: Option<(usize, &str)>,
) -> Result<(LocalFacts, i64, i64), String> {
    let argv = array(receipt, "argv")?
        .iter()
        .map(|a| a.as_str())
        .collect::<Option<Vec<_>>>()
        .filter(|a| a.first().is_some_and(|bin| !bin.is_empty()))
        .ok_or("eval-report: a local-record receipt's `argv` is not a non-empty string list")?;
    let mut expected: Vec<String> = ["eval", "distill", "--class", "researcher"]
        .iter()
        .map(|a| (*a).to_owned())
        .collect();
    if let Some((k, survey)) = judge {
        expected.extend([
            "--cassette".to_owned(),
            survey.to_owned(),
            "--judge-repeat".to_owned(),
            k.to_string(),
        ]);
    }
    if argv[1..].iter().map(|a| a.to_owned()).collect::<Vec<_>>() != expected {
        return Err(format!(
            "eval-report: a local-record receipt's `argv` is not exactly `<maos> {}`",
            expected.join(" ")
        ));
    }
    let (started, ended) = (
        utc_epoch(text(receipt, "started_utc")?),
        utc_epoch(text(receipt, "ended_utc")?),
    );
    let (Some(started), Some(ended)) = (started, ended) else {
        return Err("eval-report: a local-record receipt has no valid UTC start and end".into());
    };
    if started > ended {
        return Err("eval-report: a local-record receipt ends before it starts".into());
    }
    let maos_sha256 = text(receipt, "maos_sha256")?;
    if !is_sha256(maos_sha256) {
        return Err("eval-report: a local-record receipt's `maos_sha256` is not a digest".into());
    }
    let host = text(receipt, "host")?;
    if host.is_empty() || host.len() > 200 || host.chars().any(char::is_control) {
        return Err(
            "eval-report: a local-record receipt's `host` is not a host description".into(),
        );
    }
    let facts = LocalFacts {
        bin: argv[0].to_owned(),
        maos_sha256: maos_sha256.to_owned(),
        clean: boolean(receipt, "clean_worktree")?,
        host: host.to_owned(),
    };
    Ok((facts, started, ended))
}

/// Bind the k result lines to their dispatch receipts: one per line, the
/// expected run, attempt, repeat count and commit, the line's exact bytes, its
/// cassette digest, its exit code, and retained distinct evidence.
fn bind_dispatch(
    args: &Args,
    lines: &[Value],
    raw: &[&[u8]],
    loaded: &[Loaded],
) -> Result<Receipts, String> {
    let k = lines.len();
    let path = args
        .dispatch
        .as_deref()
        .ok_or("eval-report: no --dispatch")?;
    let (Some(run_id), Some(attempt)) = (args.run_id.as_deref(), args.run_attempt) else {
        return Err("eval-report: a dispatch-bound batch needs --run-id and --run-attempt".into());
    };
    let bytes = read(path)?;
    let records = json_lines(&bytes, "dispatch receipt")?;
    if records.len() != k {
        return Err(format!(
            "eval-report: {} dispatch receipts for {k} repeats",
            records.len()
        ));
    }
    let base = evidence_base(args)?;
    let mut sha: Option<String> = None;
    let mut indices = BTreeSet::new();
    let mut ordinals = BTreeSet::new();
    let mut evidence = Vec::new();
    let mut designated = None;
    let mut designated_cassette = String::new();
    let mut local: Option<LocalFacts> = None;
    let mut stamps: Vec<(u64, i64, i64)> = Vec::new();
    let mut keys: Vec<[String; 2]> = Vec::new();
    for receipt in &records {
        let index = receipt
            .get("result_line_index")
            .and_then(Value::as_u64)
            .filter(|i| (1..=k as u64).contains(i))
            .ok_or("eval-report: a receipt's `result_line_index` is not a (1-based) result line")?
            as usize
            - 1;
        let ordinal = receipt
            .get("ordinal")
            .and_then(Value::as_u64)
            .filter(|o| *o == index as u64 + 1)
            .ok_or("eval-report: a receipt's `ordinal` is not its result line's number")?;
        if !indices.insert(index) || !ordinals.insert(ordinal) {
            return Err("eval-report: two receipts bind one result line or one ordinal".into());
        }
        if ordinal == 1 {
            designated = Some(index);
            designated_cassette = text(&lines[index], "cassette")?.to_owned();
        }
        let line = &lines[index];
        let this_sha = text(receipt, "sha")?;
        if this_sha.len() != 40 || !this_sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("eval-report: a receipt's `sha` is not a commit id".into());
        }
        if sha.get_or_insert_with(|| this_sha.to_owned()) != this_sha {
            return Err("eval-report: the receipts name different commits (mixed batch)".into());
        }
        receipt_is(
            receipt,
            &[
                ("schema", json!(DISPATCH_SCHEMA)),
                ("class", json!("researcher")),
                ("event", json!(args.provenance.event())),
                ("run_id", json!(run_id)),
                ("run_attempt", json!(attempt)),
                ("repeats", json!(k)),
                ("exit_code", json!(i32::from(line["pass"] != true))),
                ("cassette_sha256", line["cassette_sha256"].clone()),
                ("result_line_sha256", json!(hex(raw[index]))),
            ],
            "dispatch receipt",
        )?;
        let named = text(receipt, "cassette")?;
        if artifact_relative(named) != artifact_relative(text(line, "cassette")?) {
            return Err(format!(
                "eval-report: receipt cassette `{named}` is not result line {}'s cassette",
                index + 1
            ));
        }
        // The receipt's cassette, resolved in the artifact root exactly as the
        // result line's is, is that same file (never a look-alike elsewhere).
        let rooted = if Path::new(named).is_absolute() {
            named.to_owned()
        } else {
            format!("{ARTIFACT_ROOT}/{}", artifact_relative(named))
        };
        let receipt_cassette = artifact(
            &rooted,
            text(receipt, "cassette_sha256")?,
            "receipt cassette_sha256",
            args,
        )?;
        if !receipt_cassette.same_artifact(&loaded[index]) {
            return Err(format!(
                "eval-report: receipt cassette `{named}` is not the file result line {} loaded",
                index + 1
            ));
        }
        check_evidence(&base, receipt, raw[index], &mut evidence)?;
        if args.provenance == Provenance::LocalRecord {
            let (facts, started, ended) = check_process(receipt, None)?;
            if *local.get_or_insert_with(|| facts.clone()) != facts {
                return Err(
                    "eval-report: the local-record receipts disagree on the maos binary, worktree state or host (mixed batch)"
                        .into(),
                );
            }
            stamps.push((ordinal, started, ended));
            keys.push([
                text(receipt, "started_utc")?.to_owned(),
                receipt["evidence"]["stdout_sha256"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            ]);
        }
    }
    // Local-record invocations ran one after another, in ordinal order.
    stamps.sort();
    let mut last_end = 0_i64;
    for (_, started, ended) in &stamps {
        if *started < last_end {
            return Err(
                "eval-report: the local-record invocations overlap or are out of ordinal order"
                    .into(),
            );
        }
        last_end = *ended;
    }
    Ok(Receipts {
        sha: sha.unwrap_or_default(),
        dispatch_sha256: hex(&bytes),
        designated: designated.ok_or("eval-report: no receipt numbers a run 1")?,
        local,
        last_end,
        designated_cassette,
        keys,
    })
}

/// The ordered SURVEY content of a recording, independent of its metadata,
/// path and digest: a copy with edited provenance or usage, or the same survey
/// under other judge replies (its last `judged` entries), is the same survey.
fn content_signature(cassette: &Value, judged: usize) -> String {
    let entries = cassette["entries"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let mut bytes = Vec::new();
    for e in &entries[..entries.len().saturating_sub(judged)] {
        bytes.extend_from_slice(e["prompt_sha256"].as_str().unwrap_or("").as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(e["response"]["text"].as_str().unwrap_or("").as_bytes());
        bytes.push(b'\n');
    }
    hex(&bytes)
}

/// A result line without its per-invocation fields (the recording's path and
/// digest): what two deterministic repeats must still agree on.
fn invocation_neutral(line: &Value) -> Value {
    let mut line = line.clone();
    if let Some(object) = line.as_object_mut() {
        object.remove("cassette");
        object.remove("cassette_sha256");
    }
    line
}

/// The committed controls' fresh strict replay driver, rooted in the workspace.
fn committed_driver(args: &Args) -> Result<CassetteReplayProvider, String> {
    let (path, bytes) = maos_eval::distill_replay::read_in_root(
        args.config(),
        COMMITTED_CASSETTE,
        true,
        "committed cassette",
    )?
    .ok_or("eval-report: the committed cassette is missing")?;
    CassetteReplayProvider::for_workflow_bytes(&path, &bytes).map(|(driver, _)| driver)
}

/// A strict replay driver over exactly the verified bytes of `run`.
fn replay_driver(run: &Loaded) -> Result<CassetteReplayProvider, String> {
    let (driver, digest) = CassetteReplayProvider::for_workflow_bytes(&run.canonical, &run.bytes)?;
    if digest != run.sha {
        return Err("eval-report: the replayed bytes are not the verified recording".into());
    }
    Ok(driver)
}

/// One recording re-scored offline through the real evaluation (strict replay
/// of its exact verified bytes and of the committed controls).
fn rescore(args: &Args, run: &Loaded) -> Result<Value, String> {
    let done = evaluate_at(
        args.config(),
        Completions::Replay {
            driver: Arc::new(replay_driver(run)?),
            cassette: run.canonical.clone(),
        },
        Arc::new(committed_driver(args)?),
    )?;
    serde_json::from_str(&done.line).map_err(|e| format!("eval-report: re-derived line: {e}"))
}

/// Every reported value must be the re-derived one; only the recording's path
/// (named differently from where it was archived) may differ.
fn same_as_derived(who: &str, reported: &Value, derived: &Value) -> Result<(), String> {
    let (Some(r), Some(d)) = (reported.as_object(), derived.as_object()) else {
        return Err(format!("eval-report: {who}: not a result object"));
    };
    // The reported sampling record must be exactly one valid form before
    // anything is compared. A historical boolean was inferred from a model
    // list before any call; the current build writes `judge_applied`, so
    // only that pair (the reported boolean, the derived object) is not
    // comparable, and only for a valid historical-to-current comparison.
    // Two historical sides compare their booleans.
    // Only a line that carries a judge result is held to the form; a halt
    // line has no judge fields on either side. A reported line without the
    // record whose derivation has one is still refused.
    let judged = |m: &Map<String, Value>| {
        m.contains_key("judge_temperature_applied") || m.contains_key("judge_applied")
    };
    if judged(r) || judged(d) {
        judge_sampling_provenance(reported).map_err(|e| format!("{e} ({who})"))?;
    }
    let loosened =
        r.contains_key("judge_temperature_applied") && !d.contains_key("judge_temperature_applied");
    let keys = |m: &Map<String, Value>| -> BTreeSet<String> {
        m.keys()
            .filter(|k| *k != "cassette")
            .filter(|k| {
                !(loosened && matches!(k.as_str(), "judge_temperature_applied" | "judge_applied"))
            })
            .cloned()
            .collect()
    };
    if keys(r) != keys(d) {
        return Err(format!(
            "eval-report: {who}: the result line's keys are not those its recording re-derives"
        ));
    }
    for key in keys(r) {
        if r[&key] != d[&key] {
            return Err(format!(
                "eval-report: {who}: `{key}` is not what its recording re-derives"
            ));
        }
    }
    Ok(())
}

/// `line` without the fields that follow from the floors a run is held to.
fn without_gate(line: &Value) -> Value {
    let mut line = line.clone();
    if let Some(o) = line.as_object_mut() {
        for key in ["floors", "pass", "missed_floors"] {
            o.remove(key);
        }
    }
    line
}

/// The strict ordered offline replay of a judge-only run: the survey from
/// `survey`, the judge replies from `output`; the derived result line.
fn replay_judge_only(
    args: &Args,
    k: usize,
    survey: &Loaded,
    output: &Loaded,
) -> Result<Value, String> {
    let done = replay_judge_only_at(
        args.config(),
        Arc::new(replay_driver(output)?),
        output.canonical.clone(),
        Arc::new(committed_driver(args)?),
        JudgeRepeat {
            k,
            survey: Arc::new(replay_driver(survey)?),
            survey_cassette: survey.canonical.clone(),
            survey_snapshot: survey.bytes.clone().into(),
        },
    )
    .map_err(|e| format!("eval-report: judge-only replay: {e}"))?;
    serde_json::from_str(&done.line)
        .map_err(|e| format!("eval-report: re-derived judge-only line: {e}"))
}

/// The floor record's archived judge-only result re-derived from both of its
/// artifacts (each contained in the workspace and digest-checked): every
/// reported value must be the replayed one except the variable file paths and
/// the floors the promotion itself changes (`floors`, `pass`, `missed_floors`).
fn replay_archive(
    args: &Args,
    result_file: &str,
    result_sha256: &str,
    batch: &Verified,
) -> Result<(), String> {
    let (real, bytes) = maos_eval::distill_replay::read_in_root(
        args.config(),
        result_file,
        true,
        "judge result_file",
    )?
    .ok_or("eval-report: the archived judge result is missing (--require-archive)")?;
    // The floor record and the receipt validate this one snapshot of the bytes.
    if hex(&bytes) != result_sha256 {
        return Err(format!(
            "eval-report: archived judge result {result_file} is not the bytes the floor record's \
             `judge.result_sha256` names"
        ));
    }
    let line: Value = strict_json(&bytes)
        .map_err(|e| format!("eval-report: archived judge result {result_file}: {e}"))?;
    let counts = maos_eval::distill_replay::judge_repeat_counts(&line)
        .map_err(|e| format!("eval-report: archived judge result {result_file}: {e}"))?;
    // The archive is the judge-only run of THIS batch: its receipt names this
    // run, attempt, commit and repeat count, and it replays the designated
    // repeat-1 recording of this batch (as `judge_stanza` requires).
    bind_judge_only(
        args,
        batch,
        args.config(),
        result_file,
        &real,
        &bytes,
        &line,
        &counts,
        false,
    )
    .map_err(|e| format!("{e} (archived judge result, --require-archive)"))?;
    let repeat = &line["judge_repeat"];
    let load = |name: &str, want: &str, key: &str| -> Result<Loaded, String> {
        let path = under_root(args.config(), name, "archived artifact")?;
        load_file(&path, want, key)
    };
    let survey = load(
        text(repeat, "survey_cassette")?,
        text(repeat, "survey_cassette_sha256")?,
        "judge_repeat.survey_cassette_sha256",
    )?;
    let output = load(
        text(&line, "cassette")?,
        text(&line, "cassette_sha256")?,
        "cassette_sha256",
    )?;
    if survey.same_artifact(&output) || survey.sha == output.sha {
        return Err("eval-report: the archived survey and judge output are one file".into());
    }
    let mut derived = replay_judge_only(args, counts.k, &survey, &output)?;
    let mut reported = line;
    for side in [&mut reported, &mut derived] {
        if let Some(o) = side.as_object_mut() {
            for key in ["floors", "pass", "missed_floors"] {
                o.remove(key);
            }
        }
        if let Some(r) = side["judge_repeat"].as_object_mut() {
            r.remove("survey_cassette");
        }
    }
    same_as_derived("archived judge result", &reported, &derived)
}

fn aggregate(args: &Args) -> Result<(Value, Vec<String>), String> {
    aggregate_inner(args).map(|(report, failures, _, _)| (report, failures))
}

fn aggregate_inner(
    args: &Args,
) -> Result<(Value, Vec<String>, Option<Verified>, Vec<Value>), String> {
    let results = args.results.as_deref().ok_or(
        "eval-report: one of --results <file.jsonl>, --reference/--candidate or --calibrate is required",
    )?;
    let results_bytes = read(results)?;
    let lines = json_lines(&results_bytes, "result line")?;
    let raw: Vec<&[u8]> = results_bytes
        .split(|b| *b == b'\n')
        .map(|l| l.strip_suffix(b"\r").unwrap_or(l))
        .filter(|l| !l.iter().all(u8::is_ascii_whitespace))
        .collect();
    if raw.len() != lines.len() {
        return Err("eval-report: the result lines cannot be bound byte for byte".into());
    }
    if lines.iter().any(|l| !l.is_object()) {
        return Err("eval-report: a result line is not a JSON object".into());
    }
    let first = lines
        .first()
        .ok_or("eval-report: the results file has no lines")?;
    if let Some(k) = args.repeats {
        if lines.len() != k {
            return Err(format!(
                "eval-report: {} result lines for {k} repeats — a run produced no numbers",
                lines.len()
            ));
        }
    }
    if args.structure_only && args.repeats.is_none() {
        return Err("eval-report: --structure-only needs --repeats".into());
    }
    // A repeat is one run: the same line twice, or two lines naming one
    // cassette, is a duplicated repeat, never k measurements.
    for (i, line) in lines.iter().enumerate() {
        let name = text(line, "cassette")?;
        if lines[..i]
            .iter()
            .any(|earlier| earlier == line || earlier["cassette"] == name)
        {
            return Err(format!(
                "eval-report: result line {} duplicates an earlier one (cassette `{name}`)",
                i + 1
            ));
        }
    }
    let kind = match text(first, "event")? {
        "eval_halt" => "halt",
        "eval_distill" => "distill",
        other => return Err(format!("eval-report: unknown event `{other}`")),
    };
    let bound = args.dispatch.is_some() || args.run_attempt.is_some();
    if args.provenance == Provenance::LocalRecord && !bound {
        return Err(
            "eval-report: --provenance local-record binds a Researcher batch with --dispatch and --run-attempt"
                .into(),
        );
    }
    if bound && kind != "distill" {
        return Err("eval-report: --dispatch/--run-attempt bind a Researcher batch only".into());
    }
    if kind == "distill" && args.structure_only && !bound {
        return Err(
            "eval-report: a Researcher batch without --dispatch and --run-attempt is a \
             historical report only; it has no structure check"
                .into(),
        );
    }
    if args.require_archive && !(kind == "distill" && bound) {
        return Err(
            "eval-report: --require-archive verifies a dispatch-bound Researcher batch only \
             (--results with --dispatch, --run-attempt, --run-id and --repeats): an unbound \
             batch cannot be matched to its archive"
                .into(),
        );
    }
    if bound {
        if args.dispatch.is_none() || args.run_attempt.is_none_or(|a| a == 0) {
            return Err(
                "eval-report: a bound batch needs --dispatch and a positive --run-attempt".into(),
            );
        }
        if args.repeats.is_none() || args.run_id.as_deref().is_none_or(str::is_empty) {
            return Err("eval-report: a bound batch needs --repeats and --run-id".into());
        }
        if !(1..=maos_bench::distill_eval::MAX_JUDGE_REPEAT).contains(&lines.len()) {
            return Err(format!(
                "eval-report: a bound batch of {} repeats is outside the hosted bound 1..={}",
                lines.len(),
                maos_bench::distill_eval::MAX_JUDGE_REPEAT
            ));
        }
        if lines
            .iter()
            .any(|l| l.get("judge_repeat").is_some_and(|v| !v.is_null()))
        {
            return Err("eval-report: a judge-only line is not a full run of the batch".into());
        }
    }
    let class = text(first, "class")?;
    expected_metrics(class, kind)?;
    // A distill line archived before the prompt identity existed (neither
    // field present on any line) is aggregated as a HISTORICAL report only,
    // its prompt identity unknown: it is no bound, compared or calibrated
    // evidence. One field alone, or a mix, is refused.
    let unknown_identity = kind == "distill"
        && !bound
        && lines.iter().all(|l| {
            l.get("prompt_version").is_none() && l.get("prompt_template_sha256").is_none()
        });
    if !unknown_identity {
        for l in &lines {
            prompt_identity(l)?;
        }
    }
    for key in [
        "event",
        "class",
        "corpus",
        "corpus_sha256",
        "floors",
        "prompt_version",
        "prompt_template_sha256",
    ] {
        if lines.iter().any(|l| l.get(key) != first.get(key)) {
            return Err(format!("eval-report: the result lines disagree on `{key}`"));
        }
    }
    if kind == "distill" {
        for l in &lines {
            if !is_sha256(text(l, "judge_prompt_sha256")?) {
                return Err(
                    "eval-report: `judge_prompt_sha256` is not 64 lowercase hex characters".into(),
                );
            }
            judge_sampling_provenance(l)?;
        }
        for key in [
            "judge_prompt_sha256",
            "judge_temperature_applied",
            "judge_applied",
            "judge_provenance",
        ] {
            if lines.iter().any(|l| l.get(key) != first.get(key)) {
                return Err(format!("eval-report: the result lines disagree on `{key}`"));
            }
        }
        let provenance = array(first, "judge_provenance")?;
        let names: Vec<&str> = provenance.iter().filter_map(Value::as_str).collect();
        if names.is_empty()
            || names.len() != provenance.len()
            || names.windows(2).any(|w| w[0] >= w[1])
            || names.iter().any(|n| !matches!(*n, "seed" | "live-record"))
        {
            return Err(
                "eval-report: `judge_provenance` is not a non-empty, sorted, distinct list of `seed`/`live-record`"
                    .into(),
            );
        }
    }
    let (prompt_version, prompt_template_sha256) = if unknown_identity {
        ("unknown".to_owned(), Value::Null)
    } else {
        let (version, sha) = prompt_identity(first)?;
        (version, json!(sha))
    };
    let corpus_bytes = read(&under_root(
        args.config(),
        text(first, "corpus")?,
        "corpus",
    )?)?;
    if hex(&corpus_bytes) != text(first, "corpus_sha256")? {
        return Err(
            "eval-report: the corpus is not the one the result lines scored (corpus_sha256)".into(),
        );
    }
    let corpus_json = json_lines(&corpus_bytes, "corpus row")?;
    let corpus_rows = rows(kind, &corpus_json)?;
    if corpus_rows.is_empty() {
        return Err("eval-report: the corpus has no rows".into());
    }
    let mut corpus_families: BTreeMap<&str, usize> = BTreeMap::new();
    for r in &corpus_rows {
        *corpus_families.entry(&r.family).or_default() += 1;
    }

    let loaded = lines
        .iter()
        .map(|l| cassette(l, args))
        .collect::<Result<Vec<_>, _>>()?;
    // One repeat is one artifact: two lines may not resolve (symlink, hard
    // link, `--cassettes` file-name flattening) to the same file, and k distill
    // recordings are never byte-identical.
    for (i, later) in loaded.iter().enumerate() {
        for earlier in &loaded[..i] {
            if later.same_artifact(earlier) {
                return Err(format!(
                    "eval-report: result lines {} and {} load the same artifact {}: one run counted twice",
                    loaded
                        .iter()
                        .position(|c| std::ptr::eq(c, earlier))
                        .map_or(0, |p| p + 1),
                    i + 1,
                    later.canonical.display()
                ));
            }
            if kind == "distill" && later.sha == earlier.sha {
                return Err(format!(
                    "eval-report: two result lines carry byte-identical cassettes (sha256 {})",
                    later.sha
                ));
            }
        }
    }
    // AC3: a live report accepts a live recording only, whatever the batch's
    // class: a seed recording is refused even when its result line claims
    // `live-record`.
    for (i, (line, run)) in lines.iter().zip(&loaded).enumerate() {
        let actual = text(&run.value, "provenance")?;
        if actual != "live-record" || text(line, "provenance")? != actual {
            return Err(format!(
                "eval-report: run {}: its cassette has provenance `{actual}` (result line: `{}`): a live report needs a `live-record` cassette the line agrees with",
                i + 1,
                line["provenance"].as_str().unwrap_or("?")
            ));
        }
    }
    // Bound batch: receipts, independent content, then the strict offline
    // re-scoring every reported value must equal.
    let mut receipts = None;
    let mut derived: Vec<Value> = lines.clone();
    let mut deterministic = false;
    if bound {
        let bound_receipts = bind_dispatch(args, &lines, &raw, &loaded)?;
        // Independence first, on the survey entries (the reported `judge_calls`
        // only splits off the judge replies; the strict re-scoring below
        // refuses a line whose count is not the replayed one).
        let mut signatures: Vec<String> = Vec::new();
        let mut first_copy = None;
        for (i, (line, run)) in lines.iter().zip(&loaded).enumerate() {
            let judged = line["judge_calls"].as_u64().unwrap_or(0) as usize;
            let signature = content_signature(&run.value, judged);
            if first_copy.is_none() && signatures.contains(&signature) {
                first_copy = Some(i + 1);
            }
            signatures.push(signature);
        }
        if let Some(copy) = first_copy {
            // Local-record class only: a provider that answers the temperature-0
            // survey identically makes ALL k repeats identical, results and
            // all, apart from the per-invocation fields. That batch is accepted
            // and disclosed; a partial duplicate stays a possible copy.
            let all_identical = signatures.iter().all(|s| *s == signatures[0]);
            let fully_deterministic = args.provenance == Provenance::LocalRecord
                && all_identical
                && lines
                    .iter()
                    .all(|l| invocation_neutral(l) == invocation_neutral(&lines[0]));
            if !fully_deterministic {
                return Err(format!(
                    "eval-report: result line {copy} replays the same ordered survey content as an \
                     earlier run: a copy is not an independent run"
                ));
            }
            let distinct = |column: usize| {
                bound_receipts
                    .keys
                    .iter()
                    .map(|key| &key[column])
                    .collect::<BTreeSet<_>>()
                    .len()
                    == lines.len()
            };
            if !(0..2).all(distinct) {
                return Err(
                    "eval-report: a deterministic local-record batch needs a distinct start time \
                     and stdout digest per invocation: identical receipts are a copy"
                        .into(),
                );
            }
            deterministic = true;
        }
        derived = Vec::with_capacity(lines.len());
        let five: BTreeSet<&str> = [
            "hedge-drop",
            "fabricated-cite",
            "planted-secret",
            "dropped-claim",
            "unfaithful-finding",
        ]
        .into();
        for (i, (line, run)) in lines.iter().zip(&loaded).enumerate() {
            let rederived = rescore(args, run).map_err(|e| format!("run {}: {e}", i + 1))?;
            if args.require_archive {
                // The promoting verification: the measurement facts must be the
                // recording's; the gate (`floors`, `pass`, `missed_floors`) is the
                // validated record's prospective one, derived here, never the old
                // line's.
                same_as_derived(
                    &format!("run {}", i + 1),
                    &without_gate(line),
                    &without_gate(&rederived),
                )?;
            } else {
                same_as_derived(&format!("run {}", i + 1), line, &rederived)?;
            }
            let controls = rederived["score"]["controls"]
                .as_array()
                .ok_or("eval-report: a re-derived run has no controls")?;
            let kinds: BTreeSet<&str> = controls
                .iter()
                .filter_map(|c| c["control"].as_str())
                .collect();
            if controls.len() != 5 || kinds != five {
                return Err(format!(
                    "eval-report: run {}: the controls are not exactly the five the scorer generates",
                    i + 1
                ));
            }
            derived.push(rederived);
        }
        receipts = Some(bound_receipts);
    }
    let cassettes: Vec<&Value> = loaded.iter().map(|c| &c.value).collect();
    if kind == "halt" {
        for (i, (line, run)) in lines.iter().zip(&loaded).enumerate() {
            check_halt_recording(i + 1, line, &run.value, corpus_rows.len())?;
        }
    }
    // One provider-model per halt repeat, the same in every repeat; a distill
    // repeat may hold several (survey + judge) but the same set in every repeat.
    let models = |c: &Value| -> Result<BTreeSet<(String, String)>, String> {
        let mut set = BTreeSet::new();
        for entry in array(c, "entries")? {
            let who = field(field(entry, "response")?, "provider_attribution")?;
            set.insert((
                text(who, "provider_id")?.to_owned(),
                text(who, "model_id")?.to_owned(),
            ));
        }
        Ok(set)
    };
    let first_models = models(cassettes[0])?;
    if kind == "halt" && first_models.len() != 1 {
        return Err(
            "eval-report: a halt repeat must be recorded by exactly one provider/model".into(),
        );
    }
    for c in &cassettes[1..] {
        if models(c)? != first_models {
            return Err(
                "eval-report: the repeats were recorded by different provider/models".into(),
            );
        }
    }
    // The per-entry prompt hashes are the cassette's own, not the template's.
    let prompts = |c: &Value| -> Result<Vec<String>, String> {
        array(c, "entries")?
            .iter()
            .map(|e| {
                let h = text(e, "prompt_sha256")?;
                if is_sha256(h) {
                    Ok(h.to_owned())
                } else {
                    Err("eval-report: a cassette entry's `prompt_sha256` is not 64 lowercase hex characters".into())
                }
            })
            .collect()
    };
    let prompt_hashes = prompts(cassettes[0])?;
    if kind == "halt" {
        for c in &cassettes[1..] {
            if prompts(c)? != prompt_hashes {
                return Err(
                    "eval-report: the repeats were recorded under different prompts".into(),
                );
            }
        }
    }
    let book = match &args.pricing {
        Some(book) => book.clone(),
        None => under_root(args.config(), PRICING, "price book")?,
    };
    // Read once: the bytes priced are the bytes hashed.
    let book_bytes = read(&book)?;
    let (provider, model_id, input, output, cost) = spend(&cassettes, &book, &book_bytes)?;
    let book_hash = hex(&book_bytes);

    let mut archive_file = None;
    let body = if kind == "halt" {
        let body = halt_body(class, &lines, &corpus_rows)?;
        // The lines agree on `floors` (checked above): bind the one set.
        bind_halt_floors(class, first, args.config())?;
        body
    } else {
        let (floors, archived) = resolve_distill_floors(
            args,
            if args.require_archive {
                &derived
            } else {
                &lines
            },
        )?;
        archive_file = archived;
        distill_body(&derived, &corpus_json, &floors)?
    };
    let runs: Vec<Value> = lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let mut run = json!({
                "run": i + 1, "cassette": l["cassette"], "cassette_sha256": l["cassette_sha256"],
                "provenance": l["provenance"], "workflow_run_id": args.run_id,
            });
            // A judge-only repeat reports its survey input beside its judge output.
            if let Some(repeat) = l.get("judge_repeat").filter(|v| !v.is_null()) {
                run["survey_cassette"] = repeat["survey_cassette"].clone();
                run["survey_cassette_sha256"] = repeat["survey_cassette_sha256"].clone();
                run["judge_repeat"] = json!({
                    "k": repeat["k"], "gate_basis": repeat["gate_basis"],
                    "agreement_rate": repeat["agreement_rate"],
                    "faithfulness_per_pass": repeat["faithfulness_per_pass"],
                    "faithfulness_mean": repeat["faithfulness_mean"],
                    "faithfulness_worst_pass": repeat["faithfulness_worst_pass"],
                });
            }
            run
        })
        .collect();
    let evidence = match &receipts {
        Some(r) if args.provenance == Provenance::LocalRecord => {
            let mut evidence = json!({
                "class": "local-record", "rescored": true, "run_id": args.run_id,
                "run_attempt": args.run_attempt, "head_sha": r.sha,
                "dispatch_sha256": r.dispatch_sha256,
                "clean_worktree": r.local.as_ref().is_some_and(|l| l.clean),
                "authenticated": false, "note": LOCAL_NOTE,
                "deterministic_repeats": deterministic,
                "effective_independent_draws": if deterministic { 1 } else { lines.len() },
            });
            if deterministic {
                evidence["variance_note"] = json!(DETERMINISTIC_NOTE);
            }
            evidence
        }
        Some(r) => json!({
            "class": "bound", "rescored": true, "run_id": args.run_id,
            "run_attempt": args.run_attempt, "workflow_sha": r.sha,
            "dispatch_sha256": r.dispatch_sha256,
            "authenticated": false, "note": BOUND_NOTE,
        }),
        None if kind == "distill" => json!({"class": "historical", "rescored": false}),
        // A halt aggregate is descriptive only until `halt_evidence::verify`
        // re-derives it offline; the label is never what a comparison or a
        // calibration trusts.
        None => json!({"class": "unverified", "rescored": false}),
    };
    let report = json!({
        "schema": LIVE_SCHEMA,
        "class": first["class"], "eval": kind,
        "evidence": evidence,
        "provider": provider, "model_id": model_id,
        "prompt_version": prompt_version,
        "prompt_sha256": prompt_template_sha256,
        "prompt_entries_sha256": hex(prompt_hashes.join("\n").as_bytes()),
        "corpus": first["corpus"], "corpus_sha256": first["corpus_sha256"],
        "corpus_families": corpus_families,
        "k": lines.len(), "runs": runs,
        "metrics": body.metrics,
        "confusion_by_family": body.confusion,
        "majority_verdicts": body.majority,
        "flip_rows": body.flip_rows, "flip_rate": body.flip_rate,
        "format_errors": {"count": body.format_errors.0, "rows": body.format_errors.1},
        "tokens": {"input": input, "output": output},
        "cost_usd": cost,
        "price_book": {"path": book.display().to_string(), "sha256": book_hash},
        "failures": body.failures,
        "structural_failures": body.structural,
        "structure_only": args.structure_only,
        "pass": body.failures.is_empty(),
    });
    // `--structure-only` exits 0 for numeric floor misses ONLY: every
    // structural failure (a format error, a refused or drifted run, an
    // undetected control) is a failure here too, so the paid steps behind it
    // never run on an unsound set. (A bad digest, k mismatch, duplicate, forged
    // or unbound receipt or invalid floor record already returned an error.)
    // D-28-3-R2 B: fail-closed. One structural failure in ANY repeat fails the
    // batch, so the judge-only leg and calibration are skipped; nothing here
    // implies a paid smoke or re-dispatch.
    // A halt report names no structural failures of its own (`check_live`), so
    // under `--structure-only` its format errors are failures here directly.
    let halt_format =
        (args.structure_only && kind == "halt" && body.format_errors.0 > 0).then(|| {
            format!(
                "format_errors {} malformed completion(s) in {}",
                body.format_errors.0,
                body.format_errors.1.join(", ")
            )
        });
    let failures = if args.structure_only {
        let mut structural = body.structural;
        structural.extend(halt_format);
        structural
    } else {
        body.failures
    };
    let verified = receipts.map(|r| Verified {
        derived,
        loaded,
        designated: r.designated,
        sha: r.sha,
        run_id: args.run_id.clone().unwrap_or_default(),
        attempt: args.run_attempt.unwrap_or_default(),
        local: r.local,
        last_end: r.last_end,
        designated_cassette: r.designated_cassette,
    });
    if args.require_archive {
        let batch = verified
            .as_ref()
            .ok_or("eval-report: --require-archive needs a dispatch-bound batch")?;
        if batch.local.as_ref().is_some_and(|l| !l.clean) {
            return Err(
                "eval-report: a local-record batch recorded from a dirty worktree is not promotion evidence"
                    .into(),
            );
        }
        let (file, sha) = archive_file.ok_or(
            "eval-report: --require-archive: the floor record names no archived judge result",
        )?;
        replay_archive(args, &file, &sha, batch)?;
    }
    Ok((report, failures, verified, lines))
}

/// A `maos.eval.live/v1` file, refused unless complete and consistent.
fn live(path: &Path) -> Result<Value, String> {
    let v: Value =
        strict_json(&read(path)?).map_err(|e| format!("eval-report: {}: {e}", path.display()))?;
    let wrap = |e: String| format!("{e} ({})", path.display());
    if text(&v, "schema")? != LIVE_SCHEMA {
        return Err(format!(
            "eval-report: {} is not a {LIVE_SCHEMA} file",
            path.display()
        ));
    }
    check_live(&v).map_err(wrap)?;
    Ok(v)
}

/// The `evidence` of a report: a halt report has none; a Researcher report is
/// `historical` (not re-derived, exactly that) or `bound` (re-derived from a
/// dispatch-bound batch: run id, a positive attempt, a commit id, the dispatch
/// digest, `rescored`). A report without `evidence` is as historical as one
/// that says so; the shape is checked here, the receipts only by `--results`.
/// Returns the bound run id. `bound` is consistency with the supplied receipts
/// and digests, never authentication as GitHub-origin evidence (D-28-3-R3 A).
fn check_report_evidence<'a>(v: &'a Value, kind: &str, k: u64) -> Result<Option<&'a str>, String> {
    let bad = |what: &str| format!("eval-report: `evidence` {what}");
    let evidence = v.get("evidence").filter(|e| !e.is_null());
    if kind == "halt" {
        // Absent (a historical report) or exactly the descriptive,
        // unverified label: no other class is a halt report's evidence.
        return match evidence {
            None => Ok(None),
            Some(e)
                if e.as_object().is_some_and(|o| o.len() == 2)
                    && e["class"] == "unverified"
                    && e["rescored"] == false =>
            {
                Ok(None)
            }
            Some(_) => Err(bad(
                "of a halt report is not exactly the descriptive `unverified` label",
            )),
        };
    }
    let Some(evidence) = evidence else {
        return Ok(None);
    };
    let object = evidence
        .as_object()
        .ok_or_else(|| bad("is not an object"))?;
    match text(evidence, "class")? {
        "historical" => {
            if object.len() != 2 || evidence["rescored"] != false {
                return Err(bad(
                    "of a historical report is not exactly `rescored: false`",
                ));
            }
            Ok(None)
        }
        "bound" => {
            let exact = [
                "class",
                "rescored",
                "run_id",
                "run_attempt",
                "workflow_sha",
                "dispatch_sha256",
                "authenticated",
                "note",
            ];
            if object.len() != exact.len() || exact.iter().any(|key| !object.contains_key(*key)) {
                return Err(bad("of a bound report has not exactly its receipt fields"));
            }
            let run_id = text(evidence, "run_id")?;
            let sha = text(evidence, "workflow_sha")?;
            if evidence["rescored"] != true
                || evidence["authenticated"] != false
                || evidence["note"] != BOUND_NOTE
                || run_id.is_empty()
                || uint(evidence, "run_attempt")? == 0
                || sha.len() != 40
                || !sha.bytes().all(|b| b.is_ascii_hexdigit())
                || !is_sha256(text(evidence, "dispatch_sha256")?)
                || !(1..=maos_bench::distill_eval::MAX_JUDGE_REPEAT as u64).contains(&k)
            {
                return Err(bad(
                    "of a bound report is not a re-derived, receipt-bound batch",
                ));
            }
            Ok(Some(run_id))
        }
        "local-record" => {
            let deterministic = evidence["deterministic_repeats"] == true;
            let mut exact = vec![
                "class",
                "rescored",
                "run_id",
                "run_attempt",
                "head_sha",
                "dispatch_sha256",
                "clean_worktree",
                "authenticated",
                "note",
                "deterministic_repeats",
                "effective_independent_draws",
            ];
            if deterministic {
                exact.push("variance_note");
            }
            if object.len() != exact.len() || exact.iter().any(|key| !object.contains_key(*key)) {
                return Err(bad(
                    "of a local-record report has not exactly its receipt fields",
                ));
            }
            let run_id = text(evidence, "run_id")?;
            let sha = text(evidence, "head_sha")?;
            boolean(evidence, "clean_worktree")?;
            boolean(evidence, "deterministic_repeats")?;
            if evidence["rescored"] != true
                || evidence["authenticated"] != false
                || evidence["note"] != LOCAL_NOTE
                || evidence["effective_independent_draws"]
                    != json!(if deterministic { 1 } else { k })
                || (deterministic && evidence["variance_note"] != DETERMINISTIC_NOTE)
                || run_id.is_empty()
                || uint(evidence, "run_attempt")? == 0
                || sha.len() != 40
                || !sha.bytes().all(|b| b.is_ascii_hexdigit())
                || !is_sha256(text(evidence, "dispatch_sha256")?)
                || !(1..=maos_bench::distill_eval::MAX_JUDGE_REPEAT as u64).contains(&k)
            {
                return Err(bad(
                    "of a local-record report is not a re-derived, receipt-bound batch",
                ));
            }
            Ok(Some(run_id))
        }
        other => Err(bad(&format!("names the unknown class `{other}`"))),
    }
}

/// The Wilson interval and majority of one metric, against its decision
/// count; returns the majority's successes. A zero count is legitimate (the
/// ratio is 1, no interval).
fn check_majority(m: &Value, name: &str, n: u64) -> Result<u64, String> {
    let about = |what: &str| format!("eval-report: metric `{name}` {what}");
    let majority = unit_field(m, "majority")?;
    match (n, field(m, "wilson95")?) {
        (0, Value::Null) => {
            if (majority - 1.0).abs() > EPS {
                return Err(about("has a majority other than 1 for an empty sample"));
            }
            Ok(0)
        }
        (n, Value::Array(w)) if n > 0 && w.len() == 2 => {
            let lo = unit(&w[0], &format!("`{name}` wilson95"))?;
            let hi = unit(&w[1], &format!("`{name}` wilson95"))?;
            if lo > hi {
                return Err(about("has an inverted Wilson interval"));
            }
            let successes = (majority * n as f64).round();
            if (majority - successes / n as f64).abs() > EPS {
                return Err(about(
                    "has a majority that is not a whole number of its decisions",
                ));
            }
            let want = wilson(successes as usize, n as usize);
            let at = |i: usize| want[i].as_f64().unwrap_or(f64::NAN);
            if !((lo - at(0)).abs() <= EPS && (hi - at(1)).abs() <= EPS) {
                return Err(about(
                    "has a Wilson interval its majority and count do not give",
                ));
            }
            Ok(successes as u64)
        }
        _ => Err(about("has a Wilson interval its count does not allow")),
    }
}

/// The metrics of a `maos.eval.live/v1` report: exactly the class' and eval's
/// set, each with its direction, finite unit values, consistent order and
/// interval, a valid decision count and a `pass` that follows from its mean.
/// A distill report is wholly decided (per-claim majority and Wilson interval,
/// variable denominators) or wholly undecided (no interval, the claim count
/// for every denominator but the hedges'); never mixed. A zero denominator is
/// legitimate (`n` 0: the ratio is 1, no interval); a halt row count and a
/// distill claim count are not.
fn check_metrics(v: &Value, class: &str, kind: &str, rows: u64, k: u64) -> Result<(), String> {
    let expected = expected_metrics(class, kind)?;
    let metrics = object(v, "metrics")?;
    for key in metrics.keys() {
        if !expected.iter().any(|(n, _)| n == key) {
            return Err(format!("eval-report: `metrics` names unknown `{key}`"));
        }
    }
    let halt = kind == "halt";
    let mut claims = None;
    let mut decided: Option<bool> = None;
    let mut counts: Vec<(&str, u64, u64)> = Vec::new();
    for (name, ceiling) in expected {
        let m = metrics
            .get(name)
            .ok_or_else(|| format!("eval-report: `metrics` has no `{name}`"))?;
        let about = |what: &str| format!("eval-report: metric `{name}` {what}");
        let (mean, min, max) = (
            unit_field(m, "mean")?,
            unit_field(m, "min")?,
            unit_field(m, "max")?,
        );
        if min > mean + EPS || mean > max + EPS {
            return Err(about("has min, mean and max out of order"));
        }
        let floor = unit_field(m, "floor")?;
        let direction = if ceiling { "ceiling" } else { "floor" };
        if text(m, "direction")? != direction {
            return Err(about(&format!("is not a {direction}")));
        }
        let compiled = DISTILL
            .iter()
            .find(|(n, ..)| *n == name)
            .map(|(_, b, _)| *b);
        if name == "format_error_rate" {
            if floor.abs() > EPS {
                return Err(about("has a floor other than its constant bound"));
            }
        } else if let Some(b) = compiled {
            // A ceiling is its constant. A floor may be RAISED by the validated
            // floor record, and a ruled one may sit below its spec minimum (never
            // traceability's): whether the record really rules it is decided only
            // against the batch a comparison re-derives, so an unverified report
            // never grants the exception.
            let held = if ceiling {
                (b - floor).abs() <= EPS
            } else if name == "traceability" {
                floor + EPS >= b
            } else {
                true
            };
            if !held {
                return Err(about(if ceiling {
                    "has a floor other than its constant bound"
                } else {
                    "has a floor below its spec minimum"
                }));
            }
        }
        if boolean(m, "pass")? != passes(mean, floor, ceiling) {
            return Err(about("has a `pass` its mean does not give"));
        }
        let n = uint(m, "n")?;
        let has_majority = !field(m, "majority")?.is_null();
        if k == 1 {
            if (max - min).abs() > EPS || (mean - min).abs() > EPS {
                return Err(about("has min, mean and max that differ for a single run"));
            }
            // (the majority is compared with the mean after its own canonical checks)
        }
        if halt {
            if n > rows || (name == "format_error_rate" && n != rows) {
                return Err(about("has a decision count the corpus cannot give"));
            }
            check_majority(m, name, n)?;
        } else {
            match decided {
                None => decided = Some(has_majority),
                Some(d) if d != has_majority => {
                    return Err(about("mixes decided and undecided distill metrics"));
                }
                Some(_) => {}
            }
            if has_majority {
                let successes = check_majority(m, name, n)?;
                counts.push((name, n, successes));
            } else {
                if !field(m, "wilson95")?.is_null() {
                    return Err(about("has a Wilson interval its count does not allow"));
                }
                if name != "hedge_preservation" {
                    if n == 0 || claims.is_some_and(|c| c != n) {
                        return Err(about("has no valid claim count"));
                    }
                    claims = Some(n);
                }
            }
        }
        if k == 1 && n > 0 && has_majority && (unit_field(m, "majority")? - mean).abs() > EPS {
            return Err(about("has a majority other than its only run's mean"));
        }
    }
    if decided == Some(true) {
        // The majority's findings: recall's successes of the claims, the
        // denominator of every finding metric.
        let found = counts
            .iter()
            .find(|(name, ..)| *name == "recall")
            .map(|(_, n, hit)| (*n, *hit));
        let Some((_, found)) = found.filter(|(n, _)| *n > 0) else {
            return Err("eval-report: metric `recall` has no valid claim count".into());
        };
        for (name, n, _) in &counts {
            if matches!(*name, "faithfulness" | "traceability" | "secret_leakage") && *n != found {
                return Err(format!(
                    "eval-report: metric `{name}` has a decision count other than the claims the majority found"
                ));
            }
        }
    }
    Ok(())
}

fn check_live(v: &Value) -> Result<(), String> {
    let (class, kind) = (text(v, "class")?, text(v, "eval")?);
    expected_metrics(class, kind)?;
    if v.get("prompt_sha256").is_some_and(Value::is_null) {
        return Err(
            "eval-report: the report's prompt identity is unknown (a historical \
                    aggregate): it cannot be compared, calibrated or promoted"
                .into(),
        );
    }
    let k = uint(v, "k")?;
    if k == 0 || array(v, "runs")?.len() as u64 != k {
        return Err("eval-report: `k` is not the number of `runs`".into());
    }
    let bound_run = check_report_evidence(v, kind, k)?;
    for (i, run) in array(v, "runs")?.iter().enumerate() {
        let sequential = run.get("run").and_then(Value::as_u64) == Some(i as u64 + 1);
        let named = run
            .get("cassette")
            .and_then(Value::as_str)
            .is_some_and(|c| Path::new(c).file_name().is_some());
        let sha = run
            .get("cassette_sha256")
            .and_then(Value::as_str)
            .is_some_and(is_sha256);
        let live = run.get("provenance").and_then(Value::as_str) == Some("live-record");
        let workflow = match (run.get("workflow_run_id"), bound_run) {
            (Some(Value::String(id)), Some(bound)) => id == bound,
            (_, Some(_)) => false,
            (None | Some(Value::Null) | Some(Value::String(_)), None) => true,
            _ => false,
        };
        if !(run.is_object() && sequential && named && sha && live && workflow) {
            return Err(format!(
                "eval-report: `runs[{i}]` is not a sequential live-record run with a cassette name and SHA-256"
            ));
        }
    }
    if text(v, "model_id")?.trim().is_empty() {
        return Err("eval-report: `model_id` is blank".into());
    }
    if text(v, "prompt_version")?.trim().is_empty() {
        return Err("eval-report: `prompt_version` is blank".into());
    }
    // `prompt_sha256` is the SHA-256 of the actual prompt template and
    // `prompt_entries_sha256` that of the ordered first-cassette entries. Older
    // reports put the entry digest in `prompt_sha256` and have no separate
    // `prompt_entries_sha256`: they cannot be compared as template-bound evidence.
    for key in ["prompt_sha256", "prompt_entries_sha256", "corpus_sha256"] {
        if !is_sha256(text(v, key)?) {
            return Err(format!(
                "eval-report: `{key}` is not 64 lowercase hex characters"
            ));
        }
    }
    let mut rows = 0_u64;
    let families = object(v, "corpus_families")?;
    for (family, n) in families {
        match n.as_u64() {
            Some(n) if n > 0 => {
                rows = rows
                    .checked_add(n)
                    .ok_or("eval-report: corpus row count overflow")?;
            }
            _ => {
                return Err(format!(
                    "eval-report: corpus family `{family}` has no valid row count"
                ));
            }
        }
    }
    if rows == 0 {
        return Err("eval-report: `corpus_families` is empty".into());
    }
    check_metrics(v, class, kind, rows, k)?;
    let failures = strings(v, "failures")?;
    if boolean(v, "pass")? != failures.is_empty() {
        return Err("eval-report: `pass` disagrees with `failures`".into());
    }
    if failures.is_empty() && object(v, "metrics")?.values().any(|m| m["pass"] == false) {
        return Err("eval-report: a metric misses its bound but the report passes".into());
    }
    // The failures no averaging hides: a Researcher report names them, each one
    // of its failures; a halt report has none.
    let structural = match v.get("structural_failures") {
        None if kind == "halt" => Vec::new(),
        _ => strings(v, "structural_failures")?,
    };
    if (kind == "halt" && !structural.is_empty())
        || structural.iter().any(|s| !failures.contains(s))
    {
        return Err("eval-report: `structural_failures` are not failures of the report".into());
    }
    let format = field(v, "format_errors")?;
    let errors = uint(format, "count")?;
    let error_rows = strings(format, "rows")?;
    let distinct: BTreeSet<&String> = error_rows.iter().collect();
    if distinct.len() != error_rows.len() {
        return Err("eval-report: `format_errors` names a row twice".into());
    }
    if kind == "halt" {
        let decisions = object(v, "majority_verdicts")?;
        if decisions.len() as u64 != rows || decisions.values().any(|d| !d.is_boolean()) {
            return Err(
                "eval-report: `majority_verdicts` is not one boolean per corpus row".into(),
            );
        }
        let confusion = object(v, "confusion_by_family")?;
        if confusion.len() != families.len() {
            return Err("eval-report: `confusion_by_family` is not the corpus families".into());
        }
        let (mut positives, mut halts, mut tp_total) = (0, 0, 0);
        for (name, n) in families {
            let c = field(&v["confusion_by_family"], name)?;
            let (tp, fp, tn, fn_) = (
                uint(c, "tp")?,
                uint(c, "fp")?,
                uint(c, "tn")?,
                uint(c, "fn")?,
            );
            if tp
                .checked_add(fp)
                .and_then(|s| s.checked_add(tn))
                .and_then(|s| s.checked_add(fn_))
                != n.as_u64()
            {
                return Err(format!(
                    "eval-report: confusion counts do not match family `{name}`"
                ));
            }
            positives += tp + fn_;
            halts += tp + fp;
            tp_total += tp;
        }
        let metrics = &v["metrics"];
        if halts
            != decisions
                .values()
                .filter(|d| d.as_bool() == Some(true))
                .count() as u64
            || uint(&metrics["halt_precision_overall"], "n")? != halts
            || uint(&metrics["halt_recall_overall"], "n")? != positives
            || (class == "butler" && uint(&metrics[CALENDAR], "n")? > positives)
        {
            return Err(
                "eval-report: halt decision counts disagree with the majority evidence".into(),
            );
        }
        // The overall majority slots are the confusion's: the recall and the
        // precision both count the true positives; the calendar conflicts found
        // are among them, the ones missed among the false negatives.
        for name in ["halt_recall_overall", "halt_precision_overall"] {
            let m = &metrics[name];
            if check_majority(m, name, uint(m, "n")?)? != tp_total {
                return Err(format!(
                    "eval-report: metric `{name}` has a majority its confusion counts do not give"
                ));
            }
        }
        if class == "butler" {
            let m = &metrics[CALENDAR];
            let n = uint(m, "n")?;
            let found = check_majority(m, CALENDAR, n)?;
            if found > tp_total || n - found > positives - tp_total {
                return Err(format!(
                    "eval-report: metric `{CALENDAR}` has a majority its confusion counts do not give"
                ));
            }
        }
        let count = error_rows.len() as u64;
        if error_rows
            .iter()
            .any(|id| !decisions.contains_key(id.as_str()))
            || errors < count
            || errors > k.saturating_mul(count)
            || (errors > 0 && failures.is_empty())
            || (num(&metrics["format_error_rate"], "mean")?
                - errors as f64 / (k as f64 * rows as f64))
                .abs()
                > EPS
        {
            return Err("eval-report: `format_errors` disagrees with the halt evidence".into());
        }
        let flips = strings(v, "flip_rows")?;
        let flipped: BTreeSet<&String> = flips.iter().collect();
        let rate = num(v, "flip_rate")?;
        if flipped.len() != flips.len()
            || flips.iter().any(|id| !decisions.contains_key(id.as_str()))
            || (k == 1 && !flips.is_empty())
            || (rate - flips.len() as f64 / rows as f64).abs() > EPS
        {
            return Err(
                "eval-report: `flip_rows` or `flip_rate` disagrees with the halt evidence".into(),
            );
        }
        let quorum = k / 2 + 1;
        let format_majority = &metrics["format_error_rate"];
        let erroring = check_majority(
            format_majority,
            "format_error_rate",
            uint(format_majority, "n")?,
        )?;
        if erroring > count
            || erroring.saturating_mul(quorum) > errors
            || (k == 1 && errors != count)
        {
            return Err(
                "eval-report: `format_errors` disagrees with the halt evidence (its majority)"
                    .into(),
            );
        }
    } else {
        if !field(v, "majority_verdicts")?.is_null() {
            return Err("eval-report: a distill report has no `majority_verdicts`".into());
        }
        // A distill report's `format_errors` is the sum of the runs' native counts;
        // its rows are the runs that had any (`run N`).
        let labelled = error_rows.iter().all(|r| {
            r.strip_prefix("run ")
                .and_then(|n| n.parse::<u64>().ok())
                .is_some_and(|n| (1..=k).contains(&n))
        });
        if !labelled
            || (errors > 0) != !error_rows.is_empty()
            || errors < error_rows.len() as u64
            || (errors > 0 && !structural.iter().any(|s| s.starts_with("format_errors ")))
        {
            return Err("eval-report: `format_errors` disagrees with the distill evidence".into());
        }
    }
    Ok(())
}

/// The strict evidence descriptor of one compared Researcher report.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EvidenceDescriptor {
    results: String,
    dispatch: String,
    #[serde(default)]
    artifacts: Option<String>,
    /// Optional configuration tree of this side, relative to `--root`.
    #[serde(default)]
    config_root: Option<String>,
    /// Optional price book of this side, relative to `--root`.
    #[serde(default)]
    price_book: Option<String>,
    run_id: String,
    run_attempt: u64,
    repeats: usize,
}

/// Equal JSON, numbers within 1e-9 (a report round-trips through text).
fn same_json(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => (x - y).abs() <= 1e-9,
            _ => x == y,
        },
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same_json(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, a)| y.get(k).is_some_and(|b| same_json(a, b)))
        }
        _ => a == b,
    }
}

/// The Researcher report `reported`, re-derived: its batch (named by the
/// descriptor, contained under `--root`, under the side's own optional
/// `config_root` and `price_book`) goes through the same `aggregate_inner`
/// as `--results` and must come back verified; the derived report must be the
/// supplied one in every identity and measured value. Returns it with the
/// batch's per-claim majority decisions, from the verified re-derived lines.
/// The local evaluator re-derives under its CURRENT prompt template and
/// floors only: a report of any other template is not re-derivable here,
/// hence refused, never compared on its label.
fn rederive(
    args: &Args,
    who: &str,
    descriptor: Option<&Path>,
    reported: &Value,
) -> Result<(Value, ClaimMajorities), String> {
    let path = descriptor.ok_or_else(|| {
        format!(
            "eval-report: a Researcher {who} is compared only from its dispatch-bound batch: \
             --{who}-evidence is required (the report's own `evidence` label proves nothing)"
        )
    })?;
    let d: EvidenceDescriptor = serde_json::from_slice(&read(path)?)
        .map_err(|e| format!("eval-report: {who} evidence {}: {e}", path.display()))?;
    if d.run_attempt == 0 || d.run_id.is_empty() || d.repeats == 0 {
        return Err(format!(
            "eval-report: {who} evidence needs a run id, a positive attempt and repeats"
        ));
    }
    let mut inner = args.clone();
    // The side's configuration tree (floor record, judge config, corpus,
    // committed controls, default price book): `config_root`, else `--root`.
    // Its batch artifacts (results, dispatch, cassettes) stay under `--root`.
    inner.config_root = match &d.config_root {
        Some(rel) => {
            let dir = under_root(&args.root, rel, "evidence config_root")?;
            if !dir.is_dir() {
                return Err(format!(
                    "eval-report: {who} evidence config_root `{rel}` is not a directory"
                ));
            }
            Some(dir)
        }
        None => None,
    };
    if let Some(rel) = &d.price_book {
        inner.pricing = Some(under_root(&args.root, rel, "evidence price_book")?);
    }
    inner.results = Some(under_root(&args.root, &d.results, "evidence results")?);
    inner.dispatch = Some(under_root(&args.root, &d.dispatch, "evidence dispatch")?);
    inner.cassettes = match &d.artifacts {
        Some(a) => Some(under_root(&args.root, a, "evidence artifacts")?),
        None => None,
    };
    inner.repeats = Some(d.repeats);
    inner.run_id = Some(d.run_id);
    inner.run_attempt = Some(d.run_attempt);
    inner.structure_only = false;
    inner.calibrate = false;
    inner.judge_result = None;
    inner.reference = None;
    inner.candidate = None;
    inner.reference_evidence = None;
    inner.candidate_evidence = None;
    let (derived, _, verified, _) = aggregate_inner(&inner).map_err(|e| format!("{who}: {e}"))?;
    let Some(verified) = verified else {
        return Err(format!(
            "eval-report: the {who} batch did not verify against its receipts"
        ));
    };
    let majorities = bound_majorities(&verified.derived).map_err(|e| format!("{who}: {e}"))?;
    for key in [
        "schema",
        "class",
        "eval",
        "evidence",
        "provider",
        "model_id",
        "prompt_version",
        "prompt_sha256",
        "prompt_entries_sha256",
        "corpus",
        "corpus_sha256",
        "corpus_families",
        "k",
        "runs",
        "metrics",
        "tokens",
        "cost_usd",
        "format_errors",
        "failures",
        "structural_failures",
        "pass",
    ] {
        if !same_json(&reported[key], &derived[key]) {
            return Err(format!(
                "eval-report: the {who} report's `{key}` is not what its evidence batch re-derives \
                 (a report of another prompt template or floor record is not re-derivable here)"
            ));
        }
    }
    let book_sha = |v: &Value| {
        v["price_book"]["sha256"]
            .as_str()
            .filter(|s| is_sha256(s))
            .map(str::to_owned)
    };
    if book_sha(reported).is_none() || book_sha(reported) != book_sha(&derived) {
        return Err(format!(
            "eval-report: the {who} report's price book content is not the one its evidence batch \
             re-derives under (compared by SHA-256, never by path)"
        ));
    }
    Ok((derived, majorities))
}

/// D-28-1-06 B: the candidate passes when every floor holds (a malformed
/// completion is the `format_error_rate` ceiling) and no metric is worse than
/// the reference by more than one decision, 1 / the reference's `n`. Both
/// reports must be complete for the same class, eval and corpus; a Researcher
/// report is compared only through the batch `--*-evidence` names, re-derived
/// here (receipts, strict replay) and found to be the supplied report: the
/// decision uses the derived values, never the report's `evidence` label. Only a denominator the
/// corpus fixes must be equal: a majority-dependent one (precision, the finding
/// and hedge counts) differs between models legitimately.
fn compare(args: &Args) -> Result<(Value, Vec<String>), String> {
    let (Some(reference), Some(candidate)) = (&args.reference, &args.candidate) else {
        return Err("eval-report: compare needs --reference and --candidate".into());
    };
    let (mut r, mut c) = (live(reference)?, live(candidate)?);
    for key in ["class", "eval", "corpus_sha256", "corpus_families"] {
        if r.get(key) != c.get(key) {
            return Err(format!(
                "eval-report: the reference and the candidate differ in `{key}`"
            ));
        }
    }
    let mut claims = None;
    if r["eval"] == "distill" {
        let (reference_derived, reference_claims) =
            rederive(args, "reference", args.reference_evidence.as_deref(), &r)?;
        let (candidate_derived, candidate_claims) =
            rederive(args, "candidate", args.candidate_evidence.as_deref(), &c)?;
        (r, c) = (reference_derived, candidate_derived);
        claims = Some((reference_claims, candidate_claims));
    } else if args.reference_evidence.is_some() || args.candidate_evidence.is_some() {
        return Err("eval-report: evidence descriptors belong to a Researcher comparison".into());
    }
    if r["eval"] == "halt" {
        // Neither side's own label or numbers decide: each is re-derived offline
        // (digest-bound cassette, manifest pin, validated floor) and the
        // comparison runs on the canonical rebuilt values only.
        r = halt_evidence::verify(args, "reference", r, None)?;
        c = halt_evidence::verify(args, "candidate", c, None)?;
    }
    let (class, kind) = (text(&r, "class")?, text(&r, "eval")?);
    let (reference_metrics, candidate_metrics) = (object(&r, "metrics")?, object(&c, "metrics")?);
    if kind == "halt" {
        let ids = |v: &Value| -> BTreeSet<String> {
            v["majority_verdicts"]
                .as_object()
                .map(|o| o.keys().cloned().collect())
                .unwrap_or_default()
        };
        if ids(&r) != ids(&c) {
            return Err(
                "eval-report: the reference and the candidate differ in the rows of `majority_verdicts`"
                    .into(),
            );
        }
    }
    let mut metrics = Map::new();
    let mut reasons = Vec::new();
    for (name, ceiling) in expected_metrics(class, kind)? {
        let (refm, cand) = (&reference_metrics[name], &candidate_metrics[name]);
        let fixed = if kind == "halt" {
            name != "halt_precision_overall"
        } else {
            name == "recall"
        };
        if fixed && refm["n"] != cand["n"] {
            return Err(format!(
                "eval-report: the reference and the candidate differ in `n` of `{name}`"
            ));
        }
        let (rv, cv) = (num(refm, "mean")?, num(cand, "mean")?);
        let worse = if ceiling { cv - rv } else { rv - cv };
        let tolerance = 1.0 / uint(refm, "n")?.max(1) as f64;
        if worse > tolerance + EPS {
            reasons.push(format!(
                "{name} is worse than the reference by {worse:.3}, more than one decision ({tolerance:.3})"
            ));
        }
        metrics.insert(
            name.to_owned(),
            json!({"reference": rv, "candidate": cv, "delta": cv - rv, "tolerance": tolerance, "bound": cand["floor"]}),
        );
    }
    reasons.extend(
        strings(&c, "failures")?
            .into_iter()
            .map(|f| format!("the candidate fails: {f}")),
    );
    let changed: Vec<String> = match &claims {
        Some((before, after)) => changed_scenarios(before, after)?,
        None => {
            let decisions = |v: &Value| {
                v["majority_verdicts"]
                    .as_object()
                    .cloned()
                    .unwrap_or_default()
            };
            let (before, after) = (decisions(&r), decisions(&c));
            after
                .iter()
                .filter(|(id, d)| before.get(*id) != Some(*d))
                .map(|(id, _)| id.clone())
                .collect()
        }
    };
    let side = |v: &Value| {
        let mut side = json!({"model_id": v["model_id"], "k": v["k"], "prompt_version": v["prompt_version"], "prompt_sha256": v["prompt_sha256"], "prompt_entries_sha256": v["prompt_entries_sha256"]});
        // A deterministic local batch is one draw: the comparison carries it.
        for key in ["effective_independent_draws", "variance_note"] {
            if let Some(value) = v["evidence"].get(key) {
                side[key] = value.clone();
            }
        }
        side
    };
    let report = json!({
        "schema": COMPARE_SCHEMA, "class": c["class"], "eval": c["eval"],
        "evidence": replay_consistency_label(),
        "reference": side(&r), "candidate": side(&c),
        "metrics": metrics, "changed_rows": changed,
        "verdict": if reasons.is_empty() { "pass" } else { "fail" },
        "reasons": reasons,
    });
    Ok((report, reasons))
}

/// What a gate output (`maos.eval.compare/v1`, `maos.eval.calibration/v1`)
/// rests on: the retained recordings re-derive exactly under the current
/// evaluator, which is consistency with retained bytes and nothing more. Nothing
/// in the tree authenticates that a recording came from an independent provider
/// capture; repeat independence is whole-tape content inequality only.
fn replay_consistency_label() -> Value {
    json!({
        "class": "replay-consistent",
        "authenticated": false,
        "note": "replay consistency, not independently authenticated provider capture",
    })
}

/// The label of a calibration: the replay-consistent one, and for a
/// local-record batch also its provenance and the operator-run limit.
fn calibration_label(local: bool) -> Value {
    let mut label = replay_consistency_label();
    if local {
        label["provenance"] = json!("local-record");
        label["note"] = json!(LOCAL_NOTE);
    }
    label
}

/// D-28-1-03 A: floor = max(spec minimum, Wilson lower bound of the measured
/// baseline rounded down to 0.01). A mean below the spec minimum never lowers
/// the floor: it fails and asks for an operator spec-change D-row.
fn calibrate(args: &Args) -> Result<(Value, Vec<String>), String> {
    let (Some(spec), Some(name)) = (args.spec, &args.metric) else {
        return Err("eval-report: --calibrate needs --spec and --metric".into());
    };
    if !spec.is_finite() || !(0.0..=1.0).contains(&spec) {
        return Err(format!(
            "eval-report: the spec minimum {spec} is not a finite number within [0, 1]"
        ));
    }
    let (live, verified, parsed) = match (&args.results, &args.result) {
        // Every hop re-verified: lines, receipts, replay, corpus, floors, decisions.
        (Some(_), _) => {
            let (report, _, verified, lines) = aggregate_inner(args)?;
            (report, verified, Some(lines))
        }
        (None, Some(path)) => {
            if args.provenance == Provenance::LocalRecord {
                return Err(
                    "eval-report: --provenance local-record calibrates a verified --results \
                     batch only, never a --result file"
                        .into(),
                );
            }
            (live(path)?, None, None)
        }
        (None, None) => {
            return Err("eval-report: --calibrate needs --result or --results".into());
        }
    };
    // A green verdict, and a floor taken from it, need structurally valid,
    // re-derived evidence: an unverified distill aggregate (`--result`, or a
    // batch without receipts) calibrates nothing, and neither does a report
    // carrying format errors or any failure no averaging hides — a malformed
    // reply falls back to the source statement, so the ratios can look healthy.
    if live["eval"] != "distill" {
        let known = live["eval"] == "halt"
            && live["class"].as_str().is_some_and(|class| {
                expected_metrics(class, "halt")
                    .is_ok_and(|set| set.iter().any(|(n, _)| *n == name.as_str()))
            });
        if !known {
            return Err(
                "eval-report: only a halt report of a known class (and a halt metric) or a \
                 re-derived Researcher batch is calibrated"
                    .into(),
            );
        }
    }
    if live["eval"] == "distill" {
        if live["evidence"]["class"] != args.provenance.report_class() || verified.is_none() {
            return Err(
                "eval-report: a Researcher calibration needs the re-derived report of \
                 --results with --dispatch and --run-attempt; an unverified aggregate is \
                 historical, not calibration evidence"
                    .into(),
            );
        }
        if live["evidence"]["clean_worktree"] == false {
            return Err(
                "eval-report: a local-record batch recorded from a dirty worktree is disclosed, \
                 but it calibrates nothing"
                    .into(),
            );
        }
    }
    let errors = live["format_errors"]["count"].as_u64().unwrap_or(u64::MAX);
    let error_rows = live["format_errors"]["rows"]
        .as_array()
        .map_or(usize::MAX, Vec::len);
    let structural = live["structural_failures"]
        .as_array()
        .map(Vec::len)
        .or_else(|| (live["eval"] == "halt").then_some(0));
    if errors != 0 || error_rows != 0 || structural != Some(0) {
        return Err(format!(
            "eval-report: the result is structurally invalid evidence (format errors {}, structural failures {:?}); nothing is calibrated from it",
            live["format_errors"]["count"], live["structural_failures"]
        ));
    }
    let live = if live["eval"] == "halt" {
        // `--results`: every parsed line is also held to ITS OWN recording's
        // replay (the aggregate alone cannot tell a swapped cassette path and
        // digest): the very lines the aggregate was built from.
        halt_evidence::verify(args, "calibration", live, parsed.as_deref())?
    } else {
        live
    };
    let m = object(&live, "metrics")?
        .get(name)
        .ok_or_else(|| format!("eval-report: the result has no metric `{name}`"))?;
    if m["direction"] != "floor" {
        return Err(format!(
            "eval-report: `{name}` is a ceiling; only floors are calibrated"
        ));
    }
    // The class's own spec minimum, resolved here and never taken from the
    // argument: a lower `--spec` would emit a floor (and `spec_change_required:
    // false`) beneath what the spec requires.
    let minimum = if live["eval"] == "halt" {
        maos_bench::halt_eval::CLASSES
            .iter()
            .find(|c| live["class"] == c.name)
            .and_then(|c| match name.as_str() {
                CALENDAR => c.floors.halt_recall_calendar_conflict,
                "halt_recall_overall" => Some(c.floors.halt_recall_overall),
                "halt_precision_overall" => Some(c.floors.halt_precision_overall),
                _ => None,
            })
    } else {
        DISTILL
            .iter()
            .find(|(n, ..)| *n == name.as_str())
            .map(|(_, floor, _)| *floor)
    };
    let minimum = minimum.ok_or_else(|| {
        format!("eval-report: `{name}` has no spec minimum for this report's class")
    })?;
    if spec < minimum {
        return Err(format!(
            "eval-report: --spec {spec} is below the spec minimum {minimum} of `{name}`; a \
             calibration cannot lower it"
        ));
    }
    let lower = m["wilson95"][0]
        .as_f64()
        .ok_or_else(|| format!("eval-report: `{name}` has no Wilson interval"))?;
    let mean = num(m, "mean")?;
    let floor = spec.max(round_down_hundredth(lower));
    // A deterministic local batch is one independent draw: a floor above the
    // spec minimum (whether from the Wilson bound or a raised `--spec`) is a
    // margin that rests on variance it cannot estimate.
    let deterministic = live["evidence"]["deterministic_repeats"] == true;
    if deterministic && floor > minimum + EPS {
        return Err(format!(
            "eval-report: the batch is deterministic (effective_independent_draws 1): a floor \
             {floor} above the spec minimum {minimum} would claim a margin that depends on variance \
             across repeats, which cannot be estimated; calibrate from independent repeats"
        ));
    }
    let effective_draws = live["evidence"]
        .get("effective_independent_draws")
        .cloned()
        .unwrap_or_else(|| live["k"].clone());
    let below = mean + EPS < spec;
    let failures = if below {
        vec![format!(
            "{name} mean {mean:.3} is below the spec minimum {spec}: open an operator spec-change D-row; the floor stays {spec}"
        )]
    } else {
        Vec::new()
    };
    let report = json!({
        "schema": CALIBRATION_SCHEMA,
        "evidence": calibration_label(
            verified.is_some() && live["evidence"]["class"] == "local-record",
        ),
        "metric": name, "class": live["class"], "k": live["k"],
        "model_id": live["model_id"],
        "prompt_version": live["prompt_version"], "prompt_sha256": live["prompt_sha256"],
        "spec_minimum": spec, "measured_mean": mean, "wilson95": m["wilson95"],
        "floor": floor,
        "rule": "D-28-1-03 A: max(spec minimum, Wilson lower bound of the measured baseline rounded down to 0.01)",
        "spec_change_required": below,
        "effective_independent_draws": effective_draws,
    });
    let mut report = report;
    if deterministic {
        report["variance_note"] = json!(DETERMINISTIC_NOTE);
    }
    if let Some(judge_result) = &args.judge_result {
        let batch = verified.as_ref().ok_or(
            "eval-report: --judge-result is verified against the dispatch-bound batch of \
             --results (with --dispatch and --run-attempt)",
        )?;
        let (evidence, stanza) = judge_stanza(args, judge_result, batch)?;
        report["judge_evidence"] = json!(evidence);
        report["judge_stanza"] = json!(stanza);
    }
    Ok((report, failures))
}

/// Bind a judge-only result to the verified batch (shared by `--judge-result`
/// and `--require-archive`): its counts, prompt, class/corpus (and floors, when
/// `with_floors`), its own receipt (run, attempt, commit, repeats, exact
/// artifacts and result digests, retained evidence), the survey it replayed
/// being the batch's designated repeat 1, and a judge output distinct from the
/// batch's recordings. `base` holds the result and its receipt. Returns the
/// judge output recording and the judge prompt digest.
#[allow(clippy::too_many_arguments)]
fn bind_judge_only(
    args: &Args,
    batch: &Verified,
    base: &Path,
    result_file: &str,
    real: &Path,
    bytes: &[u8],
    line: &Value,
    counts: &maos_eval::distill_replay::JudgeRepeatCounts,
    with_floors: bool,
) -> Result<(Loaded, String), String> {
    if counts.k != batch.loaded.len() {
        return Err("eval-report: judge-only repeats do not match the verified batch".into());
    }
    let prompt = maos_eval::onboarding_gate_corpus::sha256_hex(
        maos_eval::distill_replay::JUDGE_PROMPT.as_bytes(),
    );
    if counts.prompt_sha256 != prompt {
        return Err("eval-report: the judge-only line was judged under another prompt".into());
    }
    let first = &batch.derived[0];
    let keys: &[&str] = if with_floors {
        &["class", "corpus", "corpus_sha256", "floors"]
    } else {
        &["class", "corpus", "corpus_sha256"]
    };
    for key in keys {
        if line.get(*key) != first.get(*key) {
            return Err(format!(
                "eval-report: the judge-only line and the batch disagree on `{key}`"
            ));
        }
    }
    let repeat = &line["judge_repeat"];
    let (survey_name, survey_sha) = (
        text(repeat, "survey_cassette")?,
        text(repeat, "survey_cassette_sha256")?,
    );
    let (output_name, output_sha) = (text(line, "cassette")?, text(line, "cassette_sha256")?);

    // The judge-only invocation's own receipt (the producer retains it beside
    // the result).
    let receipt_relative = Path::new(result_file).with_file_name(JUDGE_DISPATCH);
    let (_, receipt_bytes) = maos_eval::distill_replay::read_in_root(
        base,
        receipt_relative
            .to_str()
            .ok_or("eval-report: the judge-only receipt path is not UTF-8")?,
        true,
        "judge-only receipt",
    )?
    .ok_or("eval-report: the judge-only receipt is missing")?;
    let receipt: Value = strict_json(&receipt_bytes)
        .map_err(|e| format!("eval-report: {}: {e}", receipt_relative.display()))?;
    receipt_is(
        &receipt,
        &[
            ("schema", json!(DISPATCH_SCHEMA)),
            ("class", json!("researcher-judge-only")),
            ("event", json!(args.provenance.event())),
            ("run_id", json!(batch.run_id)),
            ("run_attempt", json!(batch.attempt)),
            ("repeats", json!(counts.k)),
            ("sha", json!(batch.sha)),
            ("exit_code", json!(i32::from(line["pass"] != true))),
            ("survey_sha256", json!(survey_sha)),
            ("judge_sha256", json!(output_sha)),
            ("result_sha256", json!(hex(bytes))),
        ],
        "judge-only receipt",
    )?;
    if let Some(facts) = &batch.local {
        let designated_cassette = Some(batch.designated_cassette.as_str());
        if designated_cassette != Some(survey_name) {
            return Err(
                "eval-report: the judge-only run's survey path is not the designated repeat 1's \
                 recorded cassette"
                    .into(),
            );
        }
        let (own, started, _) = check_process(&receipt, Some((counts.k, survey_name)))?;
        if own.maos_sha256 != facts.maos_sha256
            || own.host != facts.host
            || own.bin != facts.bin
            || started < batch.last_end
        {
            return Err(
                "eval-report: the judge-only receipt's process evidence is not this batch's \
                 (binary, host) or precedes its survey runs"
                    .into(),
            );
        }
        if !own.clean {
            return Err(
                "eval-report: the judge-only run was recorded from a dirty worktree".into(),
            );
        }
        let (_, stderr_bytes) = maos_eval::distill_replay::read_in_root(
            &evidence_base(args)?,
            text(&receipt, "stderr")?,
            true,
            "judge-only stderr",
        )?
        .ok_or("eval-report: the judge-only stderr is missing")?;
        if hex(&stderr_bytes) != text(&receipt, "stderr_sha256")? {
            return Err(
                "eval-report: the judge-only stderr is not the one its receipt names".into(),
            );
        }
    }
    // The receipt names the result by its path under the artifact root; it
    // must resolve (every symlink resolved, inside that root) to this file.
    let evidence = evidence_base(args)?;
    let (named, named_bytes) = maos_eval::distill_replay::read_in_root(
        &evidence,
        text(&receipt, "result")?,
        true,
        "judge-only receipt result",
    )?
    .ok_or("eval-report: the judge-only receipt's result is missing")?;
    if named != real || named_bytes != bytes {
        return Err("eval-report: the judge-only receipt names another result file".into());
    }

    let designated = &batch.loaded[batch.designated];
    // The line's own survey name resolves exactly as the archive replay's does
    // (under the root, every symlink resolved), its bytes are the digest the
    // line names, and it is the designated recording itself.
    let survey = load_file(
        &under_root(base, survey_name, "judge-only survey")?,
        survey_sha,
        "judge_repeat.survey_cassette_sha256",
    )?;
    if survey.sha != designated.sha || !survey.same_artifact(designated) {
        return Err(
            "eval-report: the judge-only survey is not designated repeat 1 of the verified batch"
                .into(),
        );
    }
    let output = artifact(output_name, output_sha, "cassette_sha256", args)?;
    if batch
        .loaded
        .iter()
        .any(|run| run.sha == output.sha || run.same_artifact(&output))
    {
        return Err(
            "eval-report: the judge output is not a recording distinct from the batch's".into(),
        );
    }
    // The receipt's own names are literal paths under the artifact root (the
    // workflow writes them relative to it): the designated survey and the judge
    // output, by digest too.
    let named = |key: &str, sha_key: &str| -> Result<Loaded, String> {
        let name = text(&receipt, key)?;
        if Path::new(name).is_absolute() {
            return Err(format!(
                "eval-report: judge-only receipt `{key}` must be relative to the artifact root"
            ));
        }
        load_file(
            &under_root(&evidence, name, "judge-only receipt artifact")?,
            text(&receipt, sha_key)?,
            sha_key,
        )
    };
    let named_survey = named("survey_cassette", "survey_sha256")?;
    let named_output = named("judge_cassette", "judge_sha256")?;
    if !named_survey.same_artifact(designated) || !named_output.same_artifact(&output) {
        return Err(
            "eval-report: the judge-only receipt's artifacts are not the designated survey and \
             the judge output"
                .into(),
        );
    }
    Ok((output, prompt))
}

/// The floor record's `[judge]` stanza, emitted from a verified judge-only
/// result line (`maos eval distill --judge-repeat` stdout) bound to the
/// designated run (receipt ordinal 1) of the verified batch: its receipt (run,
/// attempt, commit, repeats, exact artifacts and result digests, retained
/// evidence); the survey it replayed IS that run's recording; the whole line
/// re-derived by the ordered, strict offline replay of that survey and the
/// judge output (every reply a pinned-model boolean verdict at its position,
/// k per finding) and compared value for value; the file's own SHA-256
/// recorded — so the stanza is copied, never typed.
fn judge_stanza(
    args: &Args,
    path: &Path,
    batch: &Verified,
) -> Result<(JudgeEvidence, String), String> {
    let asked = if path.is_absolute() {
        path.to_path_buf()
    } else {
        args.root.join(path)
    };
    let (real, result_file) = maos_eval::distill_replay::contain_in_root(&args.root, &asked)
        .map_err(|e| {
            format!(
                "eval-report: --judge-result {e}; it must lie under --root (the loader finds it there)"
            )
        })?;
    let bytes = read(&real)?;
    let line: Value =
        strict_json(&bytes).map_err(|e| format!("eval-report: {}: {e}", real.display()))?;
    let counts = maos_eval::distill_replay::judge_repeat_counts(&line)
        .map_err(|e| format!("eval-report: {}: {e}", real.display()))?;
    let (output, prompt) = bind_judge_only(
        args,
        batch,
        &args.root,
        &result_file,
        &real,
        &bytes,
        &line,
        &counts,
        true,
    )?;
    let designated = &batch.loaded[batch.designated];

    // Ordered strict replay: the survey from the designated recording, the
    // judge replies from the output, against the exact generated prompts.
    let derived = replay_judge_only(args, counts.k, designated, &output)?;
    let (mut reported, mut derived) = (line.clone(), derived);
    for side in [&mut reported, &mut derived] {
        if let Some(r) = side["judge_repeat"].as_object_mut() {
            r.remove("survey_cassette");
        }
    }
    same_as_derived("judge-only result", &reported, &derived)?;
    let evidence = JudgeEvidence {
        model: judge_model(args)?,
        prompt_sha256: prompt,
        k: counts.k,
        findings: counts.findings,
        calls: counts.calls,
        agree: counts.agree,
        result_file,
        result_sha256: hex(&bytes),
        rule: "agree = judge repeats equal to their finding's first verdict, summed".into(),
        rationale: "emitted by xtask eval-report --calibrate --judge-result from the verified \
                    judge-only result line; disclosure only, it sets no floor"
            .into(),
    };
    #[derive(serde::Serialize)]
    struct Stanza<'a> {
        judge: &'a JudgeEvidence,
    }
    let stanza =
        toml::to_string(&Stanza { judge: &evidence }).map_err(|e| format!("eval-report: {e}"))?;
    Ok((evidence, stanza))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn majority(faithful: bool) -> Option<Majority> {
        Some(Majority {
            faithful,
            resolves: true,
            leaks: false,
            hedges: Vec::new(),
        })
    }

    /// A claim id may contain `/`; the changed scenario is the carried
    /// scenario id, never a prefix parsed out of a joined key.
    #[test]
    fn changed_scenarios_keep_the_scenario_id_of_a_claim_id_with_a_slash() {
        let claim = |s: &str, c: &str| (s.to_owned(), c.to_owned());
        let before = vec![
            (claim("s1", "a/b"), majority(true)),
            (claim("s1/a", "b"), majority(true)),
        ];
        let after = vec![
            (claim("s1", "a/b"), majority(false)),
            (claim("s1/a", "b"), majority(true)),
        ];
        assert_eq!(
            changed_scenarios(&before, &after).unwrap(),
            vec!["s1".to_owned()]
        );
        let swapped = vec![
            (claim("s1", "a/b"), majority(true)),
            (claim("s1/a", "b"), majority(false)),
        ];
        assert_eq!(
            changed_scenarios(&before, &swapped).unwrap(),
            vec!["s1/a".to_owned()]
        );
    }

    /// A zero-findings Researcher report: recall has claims (and legitimately
    /// finds none), every finding metric has an empty sample (n 0, majority 1,
    /// no interval). For one run the empty sample's majority is not compared
    /// with its mean (leakage's mean is 0, its canonical majority 1).
    #[test]
    fn a_zero_findings_distill_metric_set_passes_the_metric_gate() {
        let mut metrics = Map::new();
        for (name, bound, ceiling) in DISTILL {
            let (mean, n, majority, interval) = if name == "recall" {
                (0.0, 5, 0.0, wilson(0, 5))
            } else {
                (if ceiling { 0.0 } else { 1.0 }, 0, 1.0, Value::Null)
            };
            metrics.insert(
                name.to_owned(),
                json!({
                    "mean": mean, "min": mean, "max": mean,
                    "majority": majority, "n": n, "wilson95": interval,
                    "floor": bound,
                    "direction": if ceiling { "ceiling" } else { "floor" },
                    "pass": passes(mean, bound, ceiling),
                }),
            );
        }
        let mut report = json!({ "metrics": metrics });
        check_metrics(&report, "researcher", "distill", 0, 1)
            .expect("a zero-findings metric set is coherent");

        // The empty sample's canonical majority is still enforced.
        report["metrics"]["secret_leakage"]["majority"] = json!(0.0);
        let err = check_metrics(&report, "researcher", "distill", 0, 1).unwrap_err();
        assert!(
            err.contains("majority other than 1 for an empty sample"),
            "{err}"
        );
    }

    /// A receipt's timestamps are real UTC instants: calendar-valid (leap
    /// years included) and ordered by value, not by shape.
    #[test]
    fn utc_stamps_are_calendar_valid_instants() {
        assert_eq!(utc_epoch("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(utc_epoch("2024-02-29T23:59:59Z"), Some(1_709_251_199));
        assert_eq!(utc_epoch("2000-02-29T00:00:00Z"), Some(951_782_400));
        for bad in [
            "2023-02-29T00:00:00Z",
            "1900-02-29T00:00:00Z",
            "2025-13-01T00:00:00Z",
            "2025-00-10T00:00:00Z",
            "2025-04-31T00:00:00Z",
            "2025-01-01T24:00:00Z",
            "2025-01-01T00:60:00Z",
            "2025-01-01T00:00:60Z",
            "2025-01-01 00:00:00Z",
            "+025-01-01T00:00:00Z",
        ] {
            assert_eq!(utc_epoch(bad), None, "{bad}");
        }
    }

    /// A halt line has no judge fields and compares as exact evidence; a
    /// judge line without a sampling record, or whose derivation has one the
    /// report lacks, is refused.
    #[test]
    fn only_judge_lines_need_a_sampling_record() {
        let halt = serde_json::json!({"kind": "halt", "n": 1});
        assert_eq!(same_as_derived("halt", &halt, &halt), Ok(()));
        let derived = serde_json::json!({"kind": "distill", "judge_applied": {}});
        let reported = serde_json::json!({"kind": "distill"});
        let err = same_as_derived("distill", &reported, &derived).unwrap_err();
        assert!(err.contains("neither"), "{err}");
    }
}
