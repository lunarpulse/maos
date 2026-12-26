//! The task crash evaluator: the fixture against a result file.
//!
//! It compares sets of task ids and labels, never counts. Two kinds of finding exist. An *integrity*
//! finding says the result cannot be trusted as a record (a missing case, an id the ledger never held, a
//! point claimed reached with no hook): it fails every run. An *expectation* finding says the Host did
//! not do what the frozen set demands: it fails a graded run, and a baseline run records it. A baseline
//! never produces a passing verdict, whatever the findings.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Serialize;
use walkdir::WalkDir;

use super::fixture::{sha256_hex, Ack, Entry, Fixture, Grading, TaskExpect};
use super::kill::announce;
use super::results::{CaseResult, HostInfo, Results, Status, TaskResult};

pub const REPORT_SCHEMA: &str = "maos.task-crash.report.v1";
/// How a case that has no hook on the revision under test is reported.
pub const NOT_REACHABLE_TEXT: &str = "not reachable on this revision";
/// The point of the case whose tasks an older binary accepted: the only case that may carry legacy deliveries.
pub const LEGACY_IMPORT_POINT: &str = "migrate.mid_import";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Record how the revision fares. Never passes.
    Baseline,
    /// Grade a release tree: every case reached, every finding fatal.
    Grade,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub mode: Mode,
    /// The tree digest the register holds for the fixture. Required to grade.
    pub expect_tree_sha256: Option<String>,
    /// The crash points some source file declares (see [`hooks_declared_in`]). Required to grade.
    pub hooks_declared: Option<BTreeSet<String>>,
    /// The directory the result's evidence files are in. Required to grade.
    pub evidence_dir: Option<PathBuf>,
    /// Grade only these entry ids (a harness that implements part of the set). Every other entry is reported
    /// `not_selected` and its result, if any, is ignored; the run reads as a subset, never as the whole set.
    pub only: Option<BTreeSet<String>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub kind: &'static str,
    /// `integrity` or `expectation`.
    pub class: &'static str,
    pub fatal: bool,
    pub detail: String,
}

struct Findings {
    mode: Mode,
    list: Vec<Finding>,
}

impl Findings {
    fn new(mode: Mode) -> Self {
        Self {
            mode,
            list: Vec::new(),
        }
    }

    fn integrity(&mut self, kind: &'static str, detail: impl Into<String>) {
        self.list.push(Finding {
            kind,
            class: "integrity",
            fatal: true,
            detail: detail.into(),
        });
    }

    fn expect(&mut self, kind: &'static str, detail: impl Into<String>) {
        self.list.push(Finding {
            kind,
            class: "expectation",
            fatal: self.mode == Mode::Grade,
            detail: detail.into(),
        });
    }

    fn has_integrity(&self) -> bool {
        self.list.iter().any(|f| f.class == "integrity")
    }
}

#[derive(Debug, Serialize)]
pub struct CaseReport {
    pub id: String,
    pub status: String,
    pub committed: Vec<String>,
    pub acknowledged: Vec<String>,
    pub findings: Vec<Finding>,
}

#[derive(Debug, Serialize)]
pub struct FixtureInfo {
    pub revision: String,
    pub tree_sha256: String,
    pub entries: usize,
    pub points: usize,
}

#[derive(Debug, Serialize)]
pub struct Denominator {
    /// Task ids read from the ledger, whatever any caller saw.
    pub committed: Vec<String>,
    /// Ids a caller saw acknowledged; beside the committed set, never instead of it.
    pub acknowledged: Vec<String>,
    pub committed_not_acknowledged: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub schema: &'static str,
    pub mode: Mode,
    /// `baseline_recorded` or `invalid_baseline` for a baseline; `pass` or `fail` for a graded run.
    pub verdict: &'static str,
    pub fixture: FixtureInfo,
    pub host: HostInfo,
    pub denominator: Denominator,
    pub outcomes_by_code: BTreeMap<String, u32>,
    /// Runner count plus legacy count, per task.
    pub deliveries_per_task: BTreeMap<String, u32>,
    /// The part of `deliveries_per_task` the previous binary made.
    pub legacy_deliveries_per_task: BTreeMap<String, u32>,
    pub effect_observations: BTreeMap<String, u32>,
    pub unknown_outcomes: Vec<String>,
    pub boundaries_exercised: Vec<String>,
    pub boundaries_not_reachable: Vec<String>,
    pub bands: BTreeMap<String, String>,
    /// Entry ids left out by `only`; empty when the whole set was graded.
    pub not_selected: Vec<String>,
    pub run_findings: Vec<Finding>,
    pub cases: Vec<CaseReport>,
    pub findings: usize,
    pub fatal_findings: usize,
}

impl Report {
    /// True when no finding is fatal: a valid baseline record, or a graded run that passed.
    pub fn ok(&self) -> bool {
        self.fatal_findings == 0
    }

    pub fn case(&self, id: &str) -> Option<&CaseReport> {
        self.cases.iter().find(|c| c.id == id)
    }

    /// Every finding of the run, run-level first.
    pub fn all_findings(&self) -> impl Iterator<Item = &Finding> {
        self.run_findings
            .iter()
            .chain(self.cases.iter().flat_map(|c| c.findings.iter()))
    }

    pub fn has(&self, kind: &str) -> bool {
        self.all_findings().any(|f| f.kind == kind)
    }
}

#[derive(Default)]
struct Aggregate {
    committed: BTreeSet<String>,
    acknowledged: BTreeSet<String>,
    outcomes_by_code: BTreeMap<String, u32>,
    deliveries: BTreeMap<String, u32>,
    legacy: BTreeMap<String, u32>,
    effects: BTreeMap<String, u32>,
    unknown: BTreeSet<String>,
    boundaries: BTreeSet<String>,
    not_reachable: BTreeSet<String>,
}

/// The crash points declared by non-test source of the workspace under `root`: each point's quoted name
/// appearing in a `.rs` file under a `src` directory of `crates/`, outside this crate (which names every
/// point in its own docs and tests). The file must mention the `crash-points` feature and the
/// quoted name must be on a line that is not a comment; the evaluator cannot read intent beyond that.
pub fn hooks_declared_in(root: &Path, fixture: &Fixture) -> std::io::Result<BTreeSet<String>> {
    let quoted: Vec<(&str, String)> = fixture
        .boundaries
        .points
        .iter()
        .map(|p| (p.point.as_str(), format!("\"{}\"", p.point)))
        .collect();
    let mut found = BTreeSet::new();
    let crates = root.join("crates");
    let walker = WalkDir::new(&crates).into_iter().filter_entry(|e| {
        let name = e.file_name();
        name != "target" && name != "maos-eval" && name != ".git"
    });
    for item in walker {
        let item = item.map_err(std::io::Error::from)?;
        let path = item.path();
        if !item.file_type().is_file() || path.extension().is_none_or(|x| x != "rs") {
            continue;
        }
        let under_src = path
            .strip_prefix(&crates)
            .unwrap_or(path)
            .components()
            .any(|c| c.as_os_str() == "src");
        if !under_src {
            continue;
        }
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => continue,
            Err(e) => return Err(e),
        };
        // A hook lives behind the `crash-points` feature, and a comment that names a point is no hook.
        if !text.contains("crash-points") {
            continue;
        }
        for (point, needle) in &quoted {
            if found.contains(*point) {
                continue;
            }
            let code = text
                .lines()
                .any(|line| !line.trim_start().starts_with("//") && line.contains(needle.as_str()));
            if code {
                found.insert((*point).to_owned());
            }
        }
    }
    Ok(found)
}

/// The trigger a graded result must carry: the announce line of the point the Host stopped at (the setup point
/// when the case has one), or `harness:<point>` for a point the harness produces without a source hook.
pub fn expected_trigger(fixture: &Fixture, entry: &Entry) -> String {
    let point = entry
        .setup
        .as_ref()
        .map_or(entry.point.as_str(), |s| s.point.as_str());
    match fixture.point(point).map(|p| p.kind.as_str()) {
        Some("kill" | "fault") => announce(point),
        _ => format!("harness:{point}"),
    }
}

/// Whether the hook of `point` is proven: not needed, declared in source, or (None) not checkable.
fn hook_of(fixture: &Fixture, declared: Option<&BTreeSet<String>>, point: &str) -> Option<bool> {
    if fixture.point(point).is_some_and(|p| !p.needs_source_hook) {
        return Some(true);
    }
    declared.map(|d| d.contains(point))
}

/// Grade `results` against `fixture`.
pub fn evaluate(fixture: &Fixture, results: &Results, options: &Options) -> Report {
    let mode = options.mode;
    let mut run = Findings::new(mode);
    let mut agg = Aggregate::default();

    match (&options.expect_tree_sha256, mode) {
        (Some(want), _) if *want != fixture.tree_sha256 => run.integrity(
            "fixture-digest-mismatch",
            format!(
                "the fixture's tree digest is {}, the register holds {want}",
                fixture.tree_sha256
            ),
        ),
        (None, Mode::Grade) => run.integrity(
            "tree-digest-required",
            "a graded run needs the register's tree digest to prove the fixture is the frozen set",
        ),
        _ => {}
    }
    if mode == Mode::Grade && options.hooks_declared.is_none() {
        run.integrity(
            "source-root-required",
            "a graded run needs the declared hooks of the tree to prove each point was reachable",
        );
    }
    if mode == Mode::Grade {
        if results.host.build != "crash-points" {
            run.integrity(
                "host-build",
                format!(
                    "a graded run needs a Host built with `crash-points`, the result says {:?}",
                    results.host.build
                ),
            );
        }
        if results.host.ledger_source != "task_store_ledger" {
            run.integrity(
                "ledger-source",
                format!(
                    "a graded run reads the task store's ledger, the result says {:?}",
                    results.host.ledger_source
                ),
            );
        }
        if results.host.delivery_count_source != "runner" {
            run.integrity(
                "delivery-source",
                format!(
                    "a graded run counts deliveries at the receiving runner, the result says {:?}",
                    results.host.delivery_count_source
                ),
            );
        }
        if options.evidence_dir.is_none() {
            run.integrity(
                "evidence-dir-required",
                "a graded run needs the directory of the evidence files",
            );
        }
    }
    if results.revision != fixture.revision {
        run.integrity(
            "revision-mismatch",
            format!(
                "the results answer {:?}, the fixture is {:?}",
                results.revision, fixture.revision
            ),
        );
    }
    if results.cases.is_empty() {
        run.integrity("results-empty", "the result file holds no case");
    }

    let mut by_id: BTreeMap<&str, &CaseResult> = BTreeMap::new();
    for case in &results.cases {
        if by_id.insert(case.id.as_str(), case).is_some() {
            run.integrity("case-duplicate", format!("{} has two results", case.id));
        }
    }
    let known: BTreeSet<&str> = fixture
        .cases
        .entries
        .iter()
        .map(|e| e.id.as_str())
        .collect();
    for id in by_id.keys() {
        if !known.contains(id) {
            run.integrity(
                "case-unknown",
                format!("{id} is in the results and not in the fixture"),
            );
        }
    }

    let mut cases = Vec::new();
    let mut not_selected = Vec::new();
    if let Some(only) = &options.only {
        for id in only {
            if !known.contains(id.as_str()) {
                run.integrity(
                    "only-unknown",
                    format!("--only names {id}, which is not an entry of the fixture"),
                );
            }
        }
    }
    for entry in &fixture.cases.entries {
        if options
            .only
            .as_ref()
            .is_some_and(|only| !only.contains(&entry.id))
        {
            not_selected.push(entry.id.clone());
            cases.push(CaseReport {
                id: entry.id.clone(),
                status: "not_selected".into(),
                committed: Vec::new(),
                acknowledged: Vec::new(),
                findings: Vec::new(),
            });
            continue;
        }
        match by_id.get(entry.id.as_str()) {
            None => {
                run.integrity(
                    "case-missing",
                    format!(
                        "{} has no result; every case of the frozen set must report",
                        entry.id
                    ),
                );
                cases.push(CaseReport {
                    id: entry.id.clone(),
                    status: "missing".into(),
                    committed: Vec::new(),
                    acknowledged: Vec::new(),
                    findings: Vec::new(),
                });
            }
            Some(result) => cases.push(grade_case(fixture, entry, result, options, &mut agg)),
        }
    }

    if mode == Mode::Grade && agg.committed.is_empty() {
        run.expect(
            "denominator-empty",
            "no committed task id was read from any ledger; an empty denominator proves nothing",
        );
    }

    let findings = run.list.len() + cases.iter().map(|c| c.findings.len()).sum::<usize>();
    let fatal_findings = run.list.iter().filter(|f| f.fatal).count()
        + cases
            .iter()
            .flat_map(|c| c.findings.iter())
            .filter(|f| f.fatal)
            .count();
    let verdict = match (mode, fatal_findings) {
        (Mode::Baseline, 0) => "baseline_recorded",
        (Mode::Baseline, _) => "invalid_baseline",
        (Mode::Grade, 0) => "pass",
        (Mode::Grade, _) => "fail",
    };
    let bands = band_reading(
        fixture,
        mode,
        fatal_findings == 0 && options.only.is_none(),
        options.only.is_some(),
    );
    let committed_not_acknowledged: Vec<String> = agg
        .committed
        .difference(&agg.acknowledged)
        .cloned()
        .collect();

    Report {
        schema: REPORT_SCHEMA,
        mode,
        verdict,
        fixture: FixtureInfo {
            revision: fixture.revision.clone(),
            tree_sha256: fixture.tree_sha256.clone(),
            entries: fixture.cases.entries.len(),
            points: fixture.boundaries.points.len(),
        },
        host: results.host.clone(),
        denominator: Denominator {
            committed: agg.committed.iter().cloned().collect(),
            acknowledged: agg.acknowledged.iter().cloned().collect(),
            committed_not_acknowledged,
        },
        outcomes_by_code: agg.outcomes_by_code,
        deliveries_per_task: agg.deliveries,
        legacy_deliveries_per_task: agg.legacy,
        effect_observations: agg.effects,
        unknown_outcomes: agg.unknown.into_iter().collect(),
        boundaries_exercised: agg.boundaries.into_iter().collect(),
        boundaries_not_reachable: agg.not_reachable.into_iter().collect(),
        bands,
        not_selected,
        run_findings: run.list,
        cases,
        findings,
        fatal_findings,
    }
}

/// What each OKR-7 band reads. A baseline reads none. A graded run reads Passable and Good from the cases
/// and says plainly that Excellent needs the ordering model and trace check, which this fixture cannot give.
fn band_reading(
    fixture: &Fixture,
    mode: Mode,
    clean: bool,
    subset: bool,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for band in &fixture.bands.bands {
        let text = match (mode, band.band.as_str()) {
            (Mode::Baseline, _) => "not_graded".to_owned(),
            (_, _) if !band.reachable => "unreachable_under_the_rulings".to_owned(),
            (Mode::Grade, "excellent") => {
                format!("not_graded_here: needs {}", band.outside_fixture.join("; "))
            }
            (Mode::Grade, _) if clean => "met".to_owned(),
            (Mode::Grade, _) if subset => "not_graded_subset".to_owned(),
            (Mode::Grade, _) => "not_met".to_owned(),
        };
        out.insert(band.band.clone(), text);
    }
    out
}

fn grade_case(
    fixture: &Fixture,
    entry: &Entry,
    res: &CaseResult,
    options: &Options,
    agg: &mut Aggregate,
) -> CaseReport {
    let mode = options.mode;
    let mut f = Findings::new(mode);
    let declared = options.hooks_declared.as_ref();
    // Whether source actually declares this point's hook (a point that needs none never does).
    let source_declares = declared.is_some_and(|d| d.contains(&entry.point))
        && fixture
            .point(&entry.point)
            .is_some_and(|p| p.needs_source_hook);
    let hook = {
        let own = hook_of(fixture, declared, &entry.point);
        let setup = entry
            .setup
            .as_ref()
            .and_then(|s| hook_of(fixture, declared, &s.point));
        match (own, entry.setup.is_some(), setup) {
            (Some(false), _, _) | (_, true, Some(false)) => Some(false),
            (Some(true), false, _) | (Some(true), true, Some(true)) => Some(true),
            _ => None,
        }
    };
    // Today's stand-in (a log event) stands for the point only in a baseline, and only where the fixture
    // says the case runs.
    let stand_in = mode == Mode::Baseline && entry.today.runs;

    match res.status {
        Status::NotReachable => {
            agg.not_reachable.insert(entry.point.clone());
            if !res.ledger.is_empty() || !res.tasks.is_empty() || !res.observed.is_empty() {
                f.integrity(
                    "unreachable-case-carries-data",
                    format!("{} is reported not reachable and still carries a ledger, tasks or observations", entry.id),
                );
            }
            match mode {
                Mode::Baseline => {
                    if entry.today.runs {
                        f.expect(
                            "case-not-run",
                            format!(
                                "{} can run on this revision and the harness did not run it",
                                entry.id
                            ),
                        );
                    }
                    if !entry.today.runs && source_declares {
                        f.integrity(
                            "hook-present-case-not-run",
                            format!(
                                "the hook {} is declared in the source and the case was not run",
                                entry.point
                            ),
                        );
                    }
                }
                Mode::Grade => f.expect(
                    "not-reachable",
                    format!(
                        "{} was not reachable; a graded run reaches every declared point",
                        entry.id
                    ),
                ),
            }
            return finish(
                entry,
                f,
                Some(NOT_REACHABLE_TEXT),
                Vec::new(),
                Vec::new(),
                mode,
            );
        }
        Status::NotReached => {
            f.expect(
                "not-reached",
                format!(
                    "the harness tried {} and its point {} never came",
                    entry.id, entry.point
                ),
            );
            return finish(entry, f, Some("not reached"), Vec::new(), Vec::new(), mode);
        }
        Status::Reached => {
            agg.boundaries.insert(entry.point.clone());
            if mode == Mode::Grade {
                provenance(fixture, entry, res, options, &mut f);
            }
            if !stand_in && hook != Some(true) {
                f.integrity(
                    "reached-without-hook",
                    format!(
                        "{} is reported reached, and no source declares the hook {}",
                        entry.id, entry.point
                    ),
                );
            }
        }
    }

    let vocabulary = &fixture.cases.outcome_vocabulary;
    let prep: BTreeSet<&str> = res.preparation_ids.iter().map(String::as_str).collect();

    // The ledger is the denominator: what the store holds, not what any response said.
    let mut ledger: BTreeMap<&str, &str> = BTreeMap::new();
    for e in &res.ledger {
        if prep.contains(e.id.as_str()) {
            continue;
        }
        if ledger.insert(e.id.as_str(), e.label.as_str()).is_some() {
            f.integrity(
                "ledger-duplicate-id",
                format!("{} appears twice in the ledger of {}", e.id, entry.id),
            );
        }
    }
    match &res.ledger_at_kill {
        Some(at_kill) => {
            for e in at_kill {
                match ledger.get(e.id.as_str()) {
                    None => f.expect(
                        "task-lost-across-restart",
                        format!("{}: {} was in the ledger when the Host was killed and is not in the ledger after the restart", entry.id, e.id),
                    ),
                    Some(label) if e.label != "?" && *label != e.label => f.expect(
                        "task-relabelled-across-restart",
                        format!("{}: {} was {:?} at the kill and is {label:?} after the restart", entry.id, e.id, e.label),
                    ),
                    Some(_) => {}
                }
            }
        }
        None if mode == Mode::Grade && is_kill_case(fixture, entry) => f.expect(
            "ledger-at-kill-missing",
            format!(
                "{}: a killed case needs the ledger read while the Host was dead",
                entry.id
            ),
        ),
        None => {}
    }
    let mut by_label: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (id, label) in &ledger {
        by_label.entry(*label).or_default().push(*id);
    }

    let declared: BTreeMap<&str, &TaskExpect> =
        entry.tasks.iter().map(|t| (t.label.as_str(), t)).collect();
    if entry.grading == Grading::ObservationsOnly {
        for id in ledger.keys() {
            f.expect(
                "ledger-not-empty",
                format!(
                    "{} is graded on observations only and the ledger holds {id}",
                    entry.id
                ),
            );
        }
    }
    for (label, expect) in &declared {
        let ids = by_label.get(*label).cloned().unwrap_or_default();
        match ids.len() {
            0 if expect.required => f.expect(
                "required-label-missing",
                format!("{}: no committed id for label {label}", entry.id),
            ),
            0 | 1 => {}
            _ => f.expect(
                "label-duplicated",
                format!(
                    "{}: label {label} has {} task records: {ids:?}",
                    entry.id,
                    ids.len()
                ),
            ),
        }
    }
    for (label, ids) in &by_label {
        if !declared.contains_key(label) && entry.grading == Grading::Ids {
            for id in ids {
                f.expect(
                    "ledger-label-undeclared",
                    format!("{}: committed id {id} carries label {label:?}, which the manifest does not declare", entry.id),
                );
            }
        }
    }

    let mut tasks: BTreeMap<&str, &TaskResult> = BTreeMap::new();
    for t in &res.tasks {
        if prep.contains(t.id.as_str()) {
            continue;
        }
        if tasks.insert(t.id.as_str(), t).is_some() {
            f.integrity(
                "task-duplicate-id",
                format!("{} has two task records in {}", t.id, entry.id),
            );
        }
    }
    for (id, t) in &tasks {
        if ledger.contains_key(*id) {
            continue;
        }
        if t.acknowledged {
            f.expect(
                "acknowledged-not-in-ledger",
                format!(
                    "{}: {id} was acknowledged to a caller and the ledger does not hold it",
                    entry.id
                ),
            );
        } else {
            f.integrity(
                "id-outside-ledger",
                format!(
                    "{}: {id} has a task record and is neither in the ledger nor acknowledged",
                    entry.id
                ),
            );
        }
    }

    for (id, label) in &ledger {
        let expect = declared.get(*label).copied();
        agg.committed.insert((*id).to_owned());
        let Some(task) = tasks.get(*id) else {
            f.expect(
                "committed-without-outcome",
                format!(
                    "{}: {id} ({label}) is in the ledger and the harness read nothing for it",
                    entry.id
                ),
            );
            continue;
        };
        if task.acknowledged {
            agg.acknowledged.insert((*id).to_owned());
        }
        match task.outcomes.len() {
            0 => f.expect(
                "committed-without-outcome",
                format!(
                    "{}: {id} ({label}) has no terminal outcome; last state {:?}",
                    entry.id, task.last_state
                ),
            ),
            1 => {}
            n => f.expect(
                "second-outcome",
                format!(
                    "{}: {id} ({label}) has {n} terminal outcomes: {:?}",
                    entry.id, task.outcomes
                ),
            ),
        }
        for code in &task.outcomes {
            *agg.outcomes_by_code.entry(code.clone()).or_default() += 1;
            if !vocabulary.knows(code) {
                agg.unknown.insert(format!("{id}:{code}"));
                f.expect(
                    "unknown-outcome",
                    format!(
                        "{}: {id} ({label}) ended {code:?}, which is not in the outcome vocabulary",
                        entry.id
                    ),
                );
            } else if let Some(e) = expect {
                if !e.permitted.contains(code) {
                    f.expect(
                        "outcome-not-permitted",
                        format!(
                            "{}: {id} ({label}) ended {code}; permitted {:?}",
                            entry.id, e.permitted
                        ),
                    );
                }
            }
        }
        if let Some(e) = expect {
            match (e.ack, task.acknowledged) {
                (Ack::Required, false) => f.expect(
                    "ack-mismatch",
                    format!("{}: {id} ({label}) was never acknowledged and the case requires an acknowledgement", entry.id),
                ),
                (Ack::Never, true) => f.expect(
                    "ack-mismatch",
                    format!("{}: {id} ({label}) was acknowledged and the case's kill point precedes any acknowledgement", entry.id),
                ),
                _ => {}
            }
        }
        let runner_total: u32 = task.deliveries.values().sum();
        let legacy = task.legacy_deliveries;
        if legacy > 0 {
            agg.legacy.insert((*id).to_owned(), legacy);
            if entry.point != LEGACY_IMPORT_POINT {
                f.integrity(
                    "legacy-deliveries-undeclared",
                    format!(
                        "{}: {id} carries {legacy} legacy deliveries and the case is not a legacy import",
                        entry.id
                    ),
                );
            }
        }
        // A delivery by the previous binary is one more attempt delivered, beside the ones this Host's runner took.
        let total = runner_total + legacy;
        agg.deliveries.insert((*id).to_owned(), total);
        for (attempt, n) in &task.deliveries {
            if *n > 1 {
                f.expect(
                    "attempt-delivered-twice",
                    format!(
                        "{}: attempt {attempt} of {id} was delivered {n} times",
                        entry.id
                    ),
                );
            }
        }
        if let Some(e) = expect {
            if total != e.deliveries {
                f.expect(
                    "deliveries-mismatch",
                    format!(
                        "{}: {id} ({label}) was delivered {total} times ({runner_total} at the runner, {legacy} by the previous binary); the case says exactly {}",
                        entry.id, e.deliveries
                    ),
                );
            }
            let attempts =
                task.deliveries.values().filter(|n| **n > 0).count() as u32 + u32::from(legacy > 0);
            if attempts != e.attempts {
                f.expect(
                    "attempts-mismatch",
                    format!(
                        "{}: {id} ({label}) had {attempts} attempts delivered; the case says exactly {}",
                        entry.id, e.attempts
                    ),
                );
            }
        }
        match task.effect_observations {
            Some(n) => {
                agg.effects.insert((*id).to_owned(), n);
                if entry.effect_receiver && n > 1 {
                    f.expect(
                        "effect-duplicated",
                        format!("{}: the receiver saw the effect of {id} {n} times", entry.id),
                    );
                }
            }
            None if entry.effect_receiver => f.expect(
                "effect-unobserved",
                format!("{}: the case needs a receiver that enforces the effect key and none reported for {id}", entry.id),
            ),
            None => {}
        }
    }

    let catalogue: BTreeSet<&str> = fixture
        .observations
        .observations
        .iter()
        .map(|o| o.name.as_str())
        .collect();
    let want: BTreeSet<&str> = entry.observations.iter().map(String::as_str).collect();
    let seen: BTreeSet<&str> = res.observed.iter().map(String::as_str).collect();
    let unmeasured: BTreeSet<&str> = res.not_measured.iter().map(String::as_str).collect();
    for name in seen.iter().chain(unmeasured.iter()) {
        if !catalogue.contains(name) {
            f.integrity(
                "observation-unknown",
                format!("{}: {name} is not a named observation", entry.id),
            );
        }
    }
    for name in seen.intersection(&unmeasured) {
        f.integrity(
            "observation-contradiction",
            format!("{}: {name} is both observed and not measured", entry.id),
        );
    }
    for name in unmeasured.difference(&want) {
        f.integrity(
            "not-measured-unexpected",
            format!(
                "{}: {name} is reported not measured and the case does not require it",
                entry.id
            ),
        );
    }
    for name in &want {
        if seen.contains(name) {
            continue;
        }
        if unmeasured.contains(name) {
            f.expect(
                "observation-unmeasured",
                format!("{}: {name} was required and not measured", entry.id),
            );
        } else {
            f.expect(
                "observation-missing",
                format!("{}: {name} was required and not observed", entry.id),
            );
        }
    }
    for name in seen.difference(&want) {
        f.expect(
            "observation-unexpected",
            format!(
                "{}: {name} was observed and the case does not name it",
                entry.id
            ),
        );
    }

    let committed: Vec<String> = ledger.keys().map(|s| (*s).to_owned()).collect();
    let acknowledged: Vec<String> = ledger
        .keys()
        .filter(|id| tasks.get(*id).is_some_and(|t| t.acknowledged))
        .map(|s| (*s).to_owned())
        .collect();
    finish(entry, f, None, committed, acknowledged, mode)
}

fn is_kill_case(fixture: &Fixture, entry: &Entry) -> bool {
    entry.setup.is_some()
        || fixture
            .point(&entry.point)
            .is_some_and(|p| p.kind == "kill")
}

/// What a graded result must prove about how it was made: the trigger, no undeclared preparation, evidence
/// files whose digests match.
fn provenance(
    fixture: &Fixture,
    entry: &Entry,
    res: &CaseResult,
    options: &Options,
    f: &mut Findings,
) {
    let want = expected_trigger(fixture, entry);
    if res.trigger.as_deref() != Some(want.as_str()) {
        f.integrity(
            "trigger-mismatch",
            format!(
                "{}: the trigger is {:?}, the case's point is announced by {want:?}",
                entry.id, res.trigger
            ),
        );
    }
    if !res.preparation_ids.is_empty() {
        f.integrity(
            "preparation-undeclared",
            format!("{}: the fixture declares no preparation task and the result drops {:?} from the case", entry.id, res.preparation_ids),
        );
    }
    if res.evidence.is_empty() {
        f.integrity(
            "evidence-missing",
            format!("{}: a graded result carries evidence files", entry.id),
        );
    }
    for item in &res.evidence {
        let safe = !item.name.is_empty()
            && !item.name.starts_with('/')
            && !item.name.split('/').any(|part| part == "..");
        let Some(dir) = options.evidence_dir.as_ref().filter(|_| safe) else {
            f.integrity(
                "evidence-unreadable",
                format!("{}: evidence {:?} cannot be located", entry.id, item.name),
            );
            continue;
        };
        match std::fs::read(dir.join(&item.name)) {
            Ok(bytes) if sha256_hex(&bytes) == item.sha256.to_ascii_lowercase() => {}
            Ok(_) => f.integrity(
                "evidence-digest-mismatch",
                format!(
                    "{}: evidence {:?} does not match its recorded digest",
                    entry.id, item.name
                ),
            ),
            Err(e) => f.integrity(
                "evidence-unreadable",
                format!("{}: evidence {:?}: {e}", entry.id, item.name),
            ),
        }
    }
}

fn finish(
    entry: &Entry,
    f: Findings,
    status_override: Option<&str>,
    committed: Vec<String>,
    acknowledged: Vec<String>,
    mode: Mode,
) -> CaseReport {
    let status = if f.has_integrity() {
        "invalid_result".to_owned()
    } else if let Some(text) = status_override {
        text.to_owned()
    } else {
        match (mode, f.list.is_empty()) {
            (Mode::Baseline, true) => "matches_frozen_expectation".to_owned(),
            (Mode::Baseline, false) => "differs_from_frozen_expectation".to_owned(),
            (Mode::Grade, true) => "passed".to_owned(),
            (Mode::Grade, false) => "failed".to_owned(),
        }
    };
    CaseReport {
        id: entry.id.clone(),
        status,
        committed,
        acknowledged,
        findings: f.list,
    }
}
