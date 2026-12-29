//! The paired driver (E36 spike, PRD Instrumentation "Comparison"): alternates a baseline build
//! and a spike build of this harness in one session, each run on a fresh database, and applies
//! the regression bound of the story.
//!
//! Per load, for append P50, P99 and committed throughput: the median of each side, the
//! baseline's run-to-run spread `(max - min) / median`, the allowed regression
//! `max(10%, spread)`, and pass or fail per measure. Two more conditions keep a noisy or skewed
//! session from passing: the median of the per-pair regressions must be at most 10% (runs of a
//! pair are neighbours in time, so drift of the machine cancels), and a spike that is FASTER than
//! the baseline beyond the allowed bound is no pass but a sign that the baseline pays a cost
//! the spike does not. A load passes only if every measure passes
//! and every run succeeded; the comparison passes only if every verdict load passes. The verdict
//! loads are `steady` (the real cycle task every `--cycle-interval-secs`, default 10 s, the
//! heavier load) and `backfill` (the real cycle task backfilling a pre-filled log at the production
//! constants: 200 ms after the end of each window). The spike's `backfill@<gap>` variants are gone:
//! the gap is a constant of the cycle code and no flag changes it. Bytes per row are information
//! too (salts add bytes by design; the 10% disk bound is judged separately).
//!
//! A session of hours must not lose data: every finished run is appended to
//! `<out>.runs.jsonl` as it completes, and `--resume on` continues an INTERRUPTED session by
//! skipping the runs already in that file. A failed verdict run ends the session at once and the
//! session stays failed: it is never retried, a fresh decision needs a new session. A failed run
//! of an information-only load is recorded and the session goes on.
//!
//! The story verdict is printed only when `steady` and `backfill` (20 ms) both ran with at least
//! `MIN_VERDICT_PAIRS` pairs; anything else prints `exploratory, no verdict`.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::Instant;

use serde_json::{json, Value};

use crate::{base_dir, cmd_out, load_1m, machine_facts, Args};

const FLOOR: f64 = 0.10;
/// The bounds of the one-time backfill (operator rulings, 2026-12-25, OD-15 amendment): append
/// P99 at most +30 % and committed appends a second at most -15 % while the Host backfills. Append
/// P50 of `backfill`, and every measure of `steady`, keeps [`FLOOR`].
const BACKFILL_P99_FLOOR: f64 = 0.30;
const BACKFILL_THROUGHPUT_FLOOR: f64 = 0.15;

/// The floor of the allowed regression for a measure of a load group, and the words that say which
/// bound was used.
fn floor_for(group: &str, key: &str) -> (f64, &'static str) {
    if group == "backfill" && key == "p99_ns" {
        (BACKFILL_P99_FLOOR, "30% P99 during backfill")
    } else if group == "backfill" && key == "committed_per_s" {
        (BACKFILL_THROUGHPUT_FLOOR, "15% throughput during backfill")
    } else {
        (FLOOR, "10%")
    }
}

#[cfg(test)]
#[path = "tests/bound.rs"]
mod bound_tests;
/// The backfill window gap of the cycle code (`maos_tlog::BACKFILL_WINDOW_GAP`): it sizes the
/// pre-filled log (1,024 rows a window at most every 200 ms) and is no flag.
const DESIGN_GAP_MS: u64 = 200;
/// Fewer pairs than this cannot carry a story verdict (the story asks for five runs).
const MIN_VERDICT_PAIRS: usize = 5;
/// Measured live bytes per pre-filled row is about 460; this sizes the disk warning only.
const PREFILL_BYTES_PER_ROW: f64 = 500.0;

/// `(name, key in the run JSON, higher is better)`.
const MEASURES: [(&str, &str, bool); 3] = [
    ("append P50 (ns)", "p50_ns", false),
    ("append P99 (ns)", "p99_ns", false),
    ("committed appends/s", "committed_per_s", true),
];

struct Load {
    /// `steady`, `backfill` or `backfill@<gap ms>`.
    name: String,
    /// `steady` or `backfill`: the baseline runs it is compared with.
    group: &'static str,
    gap_ms: u64,
    informational: bool,
}

fn parse_loads(text: &str) -> Result<Vec<Load>, String> {
    text.split(',')
        .filter(|l| !l.is_empty())
        .map(|name| {
            if name.contains('@') {
                return Err(format!(
                    "--loads: {name:?}: the window gap is a constant of the cycle code, not a flag"
                ));
            }
            let (group, gap_ms) = (name, DESIGN_GAP_MS);
            let group = match group {
                "steady" => "steady",
                "backfill" => "backfill",
                _ => return Err(format!("--loads: unknown load {name:?}")),
            };
            Ok(Load {
                name: name.to_string(),
                group,
                gap_ms,
                informational: false,
            })
        })
        .collect()
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[mid]
    } else {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    }
}

fn fmt1(value: f64) -> String {
    if value.is_nan() {
        "n/a".into()
    } else {
        format!("{value:.1}")
    }
}

fn sha256(path: &Path) -> Option<String> {
    cmd_out("sha256sum", &[&path.to_string_lossy()])
        .and_then(|text| text.split_whitespace().next().map(String::from))
}

/// One child run: whether it succeeded and its JSON report (even when it failed).
fn child_run(binary: &Path, args: &[String]) -> (bool, Value) {
    let output = Command::new(binary)
        .arg("run")
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output();
    match output {
        Err(error) => (
            false,
            json!({"ok": false, "failures": [format!("spawn: {error}")]}),
        ),
        Ok(output) => {
            let text = String::from_utf8_lossy(&output.stdout);
            let report = text
                .lines()
                .last()
                .and_then(|line| serde_json::from_str::<Value>(line).ok());
            match report {
                Some(report) => (output.status.success() && report["ok"] == true, report),
                None => (
                    false,
                    json!({"ok": false, "failures": [format!("no report, exit {}", output.status)]}),
                ),
            }
        }
    }
}

/// The append-only run log of a session (`<out>.runs.jsonl`): a header line, then one record
/// per finished run. Every record is synced when written.
struct Session {
    log: File,
    done: BTreeMap<String, Value>,
    total: usize,
    started: usize,
    begun: Instant,
}

impl Session {
    fn open(path: &Path, header: &Value, resume: bool, total: usize) -> Result<Self, String> {
        let mut done = BTreeMap::new();
        let exists = path.exists();
        if exists && !resume {
            return Err(format!(
                "{} exists; pass --resume on to continue that interrupted session or move it away",
                path.display()
            ));
        }
        if exists {
            let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
            let mut lines: Vec<&str> = text.split('\n').collect();
            // The last piece is empty when the file ends with a newline. Otherwise it is a
            // final append that an interruption cut short: drop it and continue after the
            // last whole record. Only that one line is forgiven; an unreadable line anywhere
            // else is a corrupt session.
            let tail = lines.pop().unwrap_or("");
            let mut keep = text.len();
            if !tail.is_empty() {
                keep -= tail.len();
                if serde_json::from_str::<Value>(tail).is_ok() {
                    return Err(format!(
                        "{}: the last record lacks its newline; fix the file by hand",
                        path.display()
                    ));
                }
                eprintln!(
                    "recovering {}: dropped a torn final record of {} bytes",
                    path.display(),
                    tail.len()
                );
            }
            let first = lines.first().ok_or("empty session file")?;
            let old: Value = serde_json::from_str(first).map_err(|e| format!("header: {e}"))?;
            if old["header"] != *header {
                return Err(format!(
                    "{} was written for different binaries, flags or loads; start a new session\n  file: {}\n  now:  {header}",
                    path.display(),
                    old["header"]
                ));
            }
            for (n, line) in lines.iter().enumerate().skip(1) {
                let record: Value = serde_json::from_str(line)
                    .map_err(|e| format!("{} line {}: {e}", path.display(), n + 1))?;
                if let Some(key) = record["key"].as_str() {
                    if record["ok"] != true && record["informational"] != true {
                        return Err(format!(
                            "{key} failed in this session, so its verdict is FAIL; a failed run is never retried, start a new session"
                        ));
                    }
                    done.insert(key.to_string(), record.clone());
                }
            }
            if keep != text.len() {
                OpenOptions::new()
                    .write(true)
                    .open(path)
                    .and_then(|f| f.set_len(keep as u64).and_then(|()| f.sync_all()))
                    .map_err(|e| e.to_string())?;
            }
        }
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if !exists {
            writeln!(log, "{}", json!({ "header": header })).map_err(|e| e.to_string())?;
            log.sync_data().map_err(|e| e.to_string())?;
        }
        Ok(Self {
            log,
            done,
            total,
            started: 0,
            begun: Instant::now(),
        })
    }

    /// Run (or skip, when recorded) one run and return its record.
    fn run(
        &mut self,
        key: &str,
        binary: &Path,
        args: &[String],
        informational: bool,
    ) -> Result<Value, String> {
        self.started += 1;
        let n = self.started;
        if let Some(record) = self.done.get(key) {
            eprintln!("[{n}/{}] {key}: recorded, skipped", self.total);
            return Ok(record.clone());
        }
        eprintln!(
            "[{n}/{}] {key}: starting (load {} , {:.0} min into the session)",
            self.total,
            load_1m().map_or("?".into(), |l| format!("{l:.2}")),
            self.begun.elapsed().as_secs_f64() / 60.0
        );
        let (ok, report) = child_run(binary, args);
        let record =
            json!({ "key": key, "ok": ok, "informational": informational, "report": report });
        writeln!(self.log, "{record}").map_err(|e| e.to_string())?;
        self.log.sync_data().map_err(|e| e.to_string())?;
        self.done.insert(key.to_string(), record.clone());
        let run = &record["report"]["run"];
        eprintln!(
            "[{n}/{}] {key}: {} {:.0} commits/s, P50 {:.1} ms, P99 {:.1} ms, load {} -> {}, {:.0} min elapsed",
            self.total,
            if ok { "ok" } else { "FAILED" },
            run["committed_per_s"].as_f64().unwrap_or(0.0),
            run["p50_ns"].as_f64().unwrap_or(0.0) / 1e6,
            run["p99_ns"].as_f64().unwrap_or(0.0) / 1e6,
            record["report"]["load_1m"]["start"],
            record["report"]["load_1m"]["end"],
            self.begun.elapsed().as_secs_f64() / 60.0,
        );
        Ok(record)
    }
}

/// Build (once per session) the pre-filled database every backfill run copies.
fn ensure_template(
    builder: &Path,
    base: &Path,
    rows: u64,
    payload_bytes: usize,
) -> Result<PathBuf, String> {
    let template = base.join(format!("prefill-{rows}-{payload_bytes}.sqlite"));
    if template.exists() {
        eprintln!("prefill template {} exists, reused", template.display());
        return Ok(template);
    }
    eprintln!(
        "building the prefill template: {rows} rows, about {:.1} GiB, in {}",
        rows as f64 * PREFILL_BYTES_PER_ROW / (1u64 << 30) as f64,
        template.display()
    );
    let partial = base.join(format!("prefill-{rows}-{payload_bytes}.sqlite.partial"));
    let status = Command::new(builder)
        .arg("prepare-prefill")
        .arg("--out")
        .arg(&partial)
        .args(["--rows", &rows.to_string()])
        .args(["--payload-bytes", &payload_bytes.to_string()])
        .stdout(Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("prepare-prefill failed: {status}"));
    }
    std::fs::rename(&partial, &template).map_err(|e| e.to_string())?;
    // Reflink or not decides whether every run pays a full copy.
    let probe = base.join("reflink-probe");
    let _ = std::fs::write(&probe, b"probe");
    let reflinks = Command::new("cp")
        .args(["--reflink=always"])
        .arg(&probe)
        .arg(base.join("reflink-probe-copy"))
        .output()
        .is_ok_and(|out| out.status.success());
    let _ = std::fs::remove_file(&probe);
    let _ = std::fs::remove_file(base.join("reflink-probe-copy"));
    if !reflinks {
        eprintln!(
            "WARNING: this filesystem cannot reflink; every backfill run copies the whole template"
        );
    }
    Ok(template)
}

fn pick(runs: &[Value], key: &str) -> Vec<f64> {
    runs.iter()
        .map(|r| r["run"][key].as_f64().unwrap_or(f64::NAN))
        .collect()
}

fn path_median(runs: &[Value], section: &str, path: &[&str]) -> f64 {
    let values: Vec<f64> = runs
        .iter()
        .map(|r| {
            path.iter()
                .fold(&r[section], |v, k| &v[*k])
                .as_f64()
                .unwrap_or(f64::NAN)
        })
        .filter(|v| !v.is_nan())
        .collect();
    if values.is_empty() {
        f64::NAN
    } else {
        median(&values)
    }
}

pub fn cmd_compare(mut args: Args) -> Result<ExitCode, String> {
    let baseline = PathBuf::from(
        args.take_opt("baseline")
            .ok_or("--baseline <binary> is required")?,
    );
    let spike = PathBuf::from(
        args.take_opt("spike")
            .ok_or("--spike <binary> is required")?,
    );
    let pairs: usize = args.take("pairs", 5)?;
    let loads = parse_loads(&args.take("loads", "steady,backfill".to_string())?)?;
    let out = PathBuf::from(args.take("out", "e36-paired-run.json".to_string())?);
    let resume = args.take_switch("resume", false)?;
    let min_rate: f64 = args.take("min-commit-rate", 100.0)?;
    let spike_interval = args.take_opt("cycle-interval-secs");
    // Story 37.9: the measured arm runs with witnesses; the baseline never does.
    let spike_witness: Vec<(&str, String)> = ["witness", "witness-interval-secs"]
        .into_iter()
        .filter_map(|key| args.take_opt(key).map(|value| (key, value)))
        .collect();
    let dir = args.take_opt("dir").map(PathBuf::from);
    let peek = |key: &str| args.0.get(key).cloned();
    let rows: u64 = peek("rows").and_then(|v| v.parse().ok()).unwrap_or(100_000);
    let min_secs: f64 = peek("min-secs")
        .and_then(|v| v.parse().ok())
        .unwrap_or(30.0);
    let payload_bytes: usize = peek("payload-bytes")
        .and_then(|v| v.parse().ok())
        .unwrap_or(256);
    // The backfill spike leafs up to 1,024 rows per gap, so the log must hold more rows than
    // the fastest variant can consume in the slowest run: the run that commits `rows` at
    // `--min-commit-rate` (or lasts `--min-secs`), with 10% margin.
    let fastest_gap = loads
        .iter()
        .filter(|l| l.group == "backfill")
        .map(|l| l.gap_ms)
        .min();
    let worst_secs = (rows as f64 / min_rate).max(min_secs);
    let default_prefill = fastest_gap.map_or(0, |gap| {
        (1.1 * 1024.0 * 1000.0 / gap as f64 * worst_secs).ceil() as u64
    });
    let backfill_prefill: u64 = args.take("backfill-prefill", default_prefill)?;
    // Everything left is a `run` flag, given to both builds alike.
    let mut common: Vec<String> = args
        .0
        .iter()
        .flat_map(|(key, value)| [format!("--{key}"), value.clone()])
        .collect();
    if pairs == 0 || loads.is_empty() || min_rate <= 0.0 {
        return Err("--pairs and --min-commit-rate must be positive and --loads non-empty".into());
    }
    let base = base_dir(dir.as_deref());
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    let base = base.canonicalize().map_err(|e| e.to_string())?;
    common.extend(["--dir".into(), base.display().to_string()]);

    let repo = env!("CARGO_MANIFEST_DIR");
    let head = cmd_out("git", &["-C", repo, "rev-parse", "HEAD"]);
    let dirty = cmd_out("git", &["-C", repo, "status", "--porcelain"]).map(|s| s.lines().count());
    let binaries = json!({
        "baseline": { "path": baseline.display().to_string(), "sha256": sha256(&baseline) },
        "spike": { "path": spike.display().to_string(), "sha256": sha256(&spike) },
    });
    println!("git HEAD {head:?}, dirty files {dirty:?}");
    println!("binaries {binaries}");

    let groups: Vec<&'static str> = ["steady", "backfill"]
        .into_iter()
        .filter(|g| loads.iter().any(|l| l.group == *g))
        .collect();
    let total = pairs
        * groups
            .iter()
            .map(|g| 1 + loads.iter().filter(|l| l.group == *g).count())
            .sum::<usize>();
    let header = json!({
        "binaries": binaries, "args": common, "loads": loads.iter().map(|l| &l.name).collect::<Vec<_>>(),
        "pairs": pairs, "backfill_prefill": backfill_prefill, "spike_interval": spike_interval,
        "spike_witness": spike_witness,
    });
    let session_path = out.with_extension("runs.jsonl");
    let mut session = Session::open(&session_path, &header, resume, total)?;
    eprintln!(
        "{total} runs, run log {} (append-only; --resume continues it)",
        session_path.display()
    );
    let template = if groups.contains(&"backfill") {
        eprintln!(
            "backfill prefill {backfill_prefill} rows = 1.1 x {} rows/s (1,024 per {} ms) x {worst_secs:.0} s (the slowest run: {rows} commits at {min_rate} commits/s, or --min-secs)",
            1024 * 1000 / fastest_gap.unwrap_or(DESIGN_GAP_MS),
            fastest_gap.unwrap_or(DESIGN_GAP_MS)
        );
        Some(ensure_template(
            &baseline,
            &base,
            backfill_prefill,
            payload_bytes,
        )?)
    } else {
        None
    };

    // A failed verdict run ends the session at once (it stays failed); an information-only
    // failure is recorded and the session goes on.
    let mut stopped: Option<String> = None;
    'session: for pair in 0..pairs {
        for group in &groups {
            let mut order: Vec<Option<&Load>> = std::iter::once(None)
                .chain(loads.iter().filter(|l| l.group == *group).map(Some))
                .collect();
            // Positions are counterbalanced: the backfill group (baseline, 20 ms, 200 ms)
            // rotates cyclically per pair so every scored run takes every position; the two-run
            // steady group alternates.
            if *group == "backfill" {
                let len = order.len();
                order.rotate_left(pair % len);
            } else if pair % 2 == 1 {
                order.reverse();
            }
            let group_informational = loads
                .iter()
                .filter(|l| l.group == *group)
                .all(|l| l.informational);
            let mut side_args = common.clone();
            if let (Some(template), "backfill") = (&template, *group) {
                // Bytes per row is judged on the steady group; rotating a pre-filled log
                // of tens of millions of rows would dominate the run.
                side_args.extend([
                    "--prefill-from".into(),
                    template.display().to_string(),
                    "--bytes".into(),
                    "off".into(),
                ]);
            }
            for load in order {
                let (label, binary, run_args, informational) = match load {
                    None => (
                        "baseline".to_string(),
                        &baseline,
                        side_args.clone(),
                        group_informational,
                    ),
                    Some(load) => {
                        let mut run_args = side_args.clone();
                        run_args.extend(["--cycle".into(), load.group.into()]);
                        if let Some(interval) = &spike_interval {
                            run_args.extend(["--cycle-interval-secs".into(), interval.clone()]);
                        }
                        for (key, value) in &spike_witness {
                            run_args.extend([format!("--{key}"), value.clone()]);
                        }
                        (load.name.clone(), &spike, run_args, load.informational)
                    }
                };
                let key = format!("{group}/{pair}/{label}");
                let record = session.run(&key, binary, &run_args, informational)?;
                if record["ok"] != true && !informational {
                    stopped = Some(format!(
                        "{key} failed; the session stopped and its verdict is FAIL"
                    ));
                    break 'session;
                }
            }
        }
    }

    // ── verdicts ─────────────────────────────────────────────────────────────
    let mut overall = true;
    let mut any_failed_verdict_load = false;
    let mut load_reports = serde_json::Map::new();
    let mut markdown = String::from(
        "| Load | Measure | Baseline median | Spike median | Baseline spread | Allowed | Regression | Paired regression | Verdict |\n|---|---|---|---|---|---|---|---|---|\n",
    );
    let (mut info, mut work, mut interference) = (String::new(), String::new(), String::new());
    let records = |group: &str, label: &str| -> Vec<Value> {
        (0..pairs)
            .filter_map(|pair| {
                session
                    .done
                    .get(&format!("{group}/{pair}/{label}"))
                    .cloned()
            })
            .collect()
    };
    for load in &loads {
        let (base_records, spike_records) = (
            records(load.group, "baseline"),
            records(load.group, &load.name),
        );
        let reports = |records: &[Value], only_ok: bool| -> Vec<Value> {
            records
                .iter()
                .filter(|r| !only_ok || r["ok"] == true)
                .map(|r| r["report"].clone())
                .collect()
        };
        let (base_all, spike_all) = (
            reports(&base_records, false),
            reports(&spike_records, false),
        );
        let (base_ok, spike_ok) = (reports(&base_records, true), reports(&spike_records, true));
        let mut reasons: Vec<String> = Vec::new();
        for (side, records) in [
            ("baseline", &base_records),
            (load.name.as_str(), &spike_records),
        ] {
            for (n, record) in records.iter().enumerate() {
                if record["ok"] != true {
                    reasons.push(format!(
                        "{side} run {n} failed: {}",
                        record["report"]["failures"]
                    ));
                }
            }
        }
        // A failed spike run of an information-only load does not count; a failed baseline does.
        let mut load_ok = base_records.len() == pairs
            && base_records.iter().all(|r| r["ok"] == true)
            && (load.informational
                || (spike_records.len() == pairs && spike_records.iter().all(|r| r["ok"] == true)));
        let mut verdicts = Vec::new();
        if base_ok.is_empty() || spike_ok.is_empty() {
            load_ok = false;
            reasons.push("a side has no successful run".into());
        } else {
            for (name, key, higher_is_better) in MEASURES {
                let (b, s) = (pick(&base_ok, key), pick(&spike_ok, key));
                let (bm, sm) = (median(&b), median(&s));
                let spread = (b.iter().cloned().fold(f64::MIN, f64::max)
                    - b.iter().cloned().fold(f64::MAX, f64::min))
                    / bm;
                let (floor, bound_label) = floor_for(load.group, key);
                let allowed = floor.max(spread);
                let regress = |b: f64, s: f64| {
                    if higher_is_better {
                        (b - s) / b
                    } else {
                        (s - b) / b
                    }
                };
                let regression = regress(bm, sm);
                // NaN (never within the bound) when a run is missing: the pairs no longer line up.
                let paired = if b.len() == pairs && s.len() == pairs {
                    let each: Vec<f64> = b.iter().zip(&s).map(|(b, s)| regress(*b, *s)).collect();
                    median(&each)
                } else {
                    f64::NAN
                };
                let implausible = regression < -allowed;
                if implausible {
                    reasons.push(format!(
                        "{name}: the spike beats the baseline by {:.1}%, beyond the bound: the baseline pays a cost the spike does not",
                        -regression * 100.0
                    ));
                }
                let pass = regression <= allowed && paired <= floor && !implausible;
                if !load.informational {
                    load_ok &= pass;
                }
                markdown.push_str(&format!(
                    "| {} | {name} | {bm:.0} | {sm:.0} | {:.1}% | {:.1}% ({bound_label}) | {:+.1}% | {:+.1}% | {} |\n",
                    load.name,
                    spread * 100.0,
                    allowed * 100.0,
                    regression * 100.0,
                    paired * 100.0,
                    match (load.informational, pass) {
                        (true, true) => "info: within bound",
                        (true, false) => "info: beyond bound",
                        (false, true) => "pass",
                        (false, false) => "FAIL",
                    },
                ));
                verdicts.push(json!({
                    "measure": name, "baseline_median": bm, "spike_median": sm,
                    "baseline_spread": spread, "allowed": allowed, "floor": floor, "bound": bound_label, "regression": regression,
                    "paired_regression": paired, "implausible": implausible, "within_bound": pass,
                }));
            }
            info.push_str(&format!(
                "| {} | {} | {} | {} | {} |\n",
                load.name,
                fmt1(path_median(&base_ok, "bytes", &["live_bytes_per_row"])),
                fmt1(path_median(&spike_ok, "bytes", &["live_bytes_per_row"])),
                fmt1(path_median(
                    &base_ok,
                    "bytes",
                    &["after_rotation", "bytes_per_row"]
                )),
                fmt1(path_median(
                    &spike_ok,
                    "bytes",
                    &["after_rotation", "bytes_per_row"]
                )),
            ));
            let window = |runs: &[Value], key: &str| {
                path_median(runs, "interference", &["second_writer_window", key])
            };
            interference.push_str(&format!(
                "| {} | {:.0} | {:.0} | {:.0} | {:.0} | {:.0} | {:.0} |\n",
                load.name,
                window(&base_ok, "attempts"),
                window(&spike_ok, "attempts"),
                window(&base_ok, "commits"),
                window(&spike_ok, "commits"),
                window(&base_ok, "busy_ms"),
                window(&spike_ok, "busy_ms"),
            ));
            work.push_str(&format!(
                "| {} | {:.0} | {:.0} | {:.0} | {:.0} | {:.0} | {:.0} | {:.0} |\n",
                load.name,
                path_median(&spike_ok, "cycle", &["windows"]),
                path_median(&spike_ok, "cycle", &["rows_leafed"]),
                path_median(&spike_ok, "cycle", &["checkpoints"]),
                path_median(&spike_ok, "cycle", &["backfill_done"]),
                path_median(&spike_ok, "cycle", &["leafed_through_id"]),
                path_median(&spike_ok, "cycle", &["backfill_target_id"]),
                path_median(&spike_ok, "cycle", &["receipts"]),
            ));
        }
        markdown.push_str(&format!(
            "| {} | **load verdict** | | | | | | | **{}** |\n",
            load.name,
            match (load.informational, load_ok) {
                (true, _) => "information only".to_string(),
                (false, true) => "pass".to_string(),
                (false, false) => "FAIL".to_string(),
            }
        ));
        if !load.informational {
            overall &= load_ok;
        }
        any_failed_verdict_load |= !load.informational && !load_ok;
        load_reports.insert(
            load.name.clone(),
            json!({
                "informational": load.informational, "pass": load_ok, "reasons": reasons,
                "gap_ms": load.gap_ms, "group": load.group,
                "prefill": if load.group == "backfill" { backfill_prefill } else { 0 },
                "verdicts": verdicts, "baseline_runs": base_all, "spike_runs": spike_all,
            }),
        );
    }
    let eligible = pairs >= MIN_VERDICT_PAIRS
        && loads.iter().any(|l| l.name == "steady")
        && loads.iter().any(|l| l.name == "backfill");
    let failed = stopped.is_some() || any_failed_verdict_load;
    let verdict = match (eligible, overall && stopped.is_none()) {
        (false, _) => "exploratory, no verdict",
        (true, true) => "pass",
        (true, false) => "FAIL",
    };
    let report = json!({
        "verdict": verdict,
        "pass": eligible.then_some(overall && stopped.is_none()),
        "stopped": stopped,
        "rule": "append P50, P99 and committed throughput each no worse than max(10%, baseline run-to-run spread) and the median per-pair regression at most 10%, except `backfill`, whose floors are 30% for append P99 and 15% for committed appends a second (OD-15 amendment, 2026-12-25), and no better than the baseline beyond the same bound; every run of a verdict load must succeed; steady AND backfill (the 200 ms gap of the cycle code) must both run, with at least 5 pairs, and pass",
        "pairs": pairs,
        "machine": machine_facts(&base),
        "git": { "head": head, "dirty_files": dirty },
        "binaries": binaries,
        "run_log": session_path.display().to_string(),
        "loads": load_reports,
    });
    std::fs::write(
        &out,
        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("{}: {e}", out.display()))?;
    println!("{markdown}");
    println!("Cycle work (medians of the cycle runs):\n");
    println!("| Load | Windows (rows / 1,024) | Rows leafed | Checkpoints | Backfill done | Leafed through id | Backfill target id | Receipts |\n|---|---|---|---|---|---|---|---|");
    print!("{work}");
    println!("\nSecond writer inside the measured window (medians; information: a starved second process is a property of the Host under saturation):\n");
    println!("| Load | Baseline attempts | Spike attempts | Baseline commits | Spike commits | Baseline busy ms | Spike busy ms |\n|---|---|---|---|---|---|---|");
    print!("{interference}");
    println!("\nBytes per row (information, not part of the verdict; salts add bytes by design; backfill runs skip it):\n");
    println!("| Load | Baseline live | Spike live | Baseline after rotation | Spike after rotation |\n|---|---|---|---|---|");
    print!("{info}");
    if let Some(why) = &stopped {
        println!("\nSTOPPED: {why}");
    }
    println!(
        "\nOverall: **{verdict}**{} (JSON: {}; run log: {})",
        if !eligible && failed {
            " (a measured load is beyond its bound)"
        } else {
            ""
        },
        out.display(),
        session_path.display()
    );
    Ok(if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}
