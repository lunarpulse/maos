//! The frozen fixture `task-crash-v1`: loading, digest proof and consistency with the rulings.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use walkdir::WalkDir;

pub const MANIFEST: &str = "manifest.json";
const MANIFEST_SCHEMA: &str = "maos.golden-fixture.v1";
const CASES_SCHEMA: &str = "maos.task-crash.cases.v1";
const POINTS_SCHEMA: &str = "maos.task-crash.boundary-manifest.v1";
const SAFE_SCHEMA: &str = "maos.task-crash.safe-classes.v1";
const OBSERVATIONS_SCHEMA: &str = "maos.task-crash.observations.v1";
const BANDS_SCHEMA: &str = "maos.task-crash.bands.v1";

/// A parameterless problem class and its detail. `kind` is stable text a test or a log can match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub kind: &'static str,
    pub detail: String,
}

/// Every problem found in a fixture directory. The set is never empty.
#[derive(Debug)]
pub struct FixtureError(pub Vec<Problem>);

impl FixtureError {
    pub fn has(&self, kind: &str) -> bool {
        self.0.iter().any(|p| p.kind == kind)
    }
}

impl fmt::Display for FixtureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, p) in self.0.iter().enumerate() {
            if i > 0 {
                writeln!(f)?;
            }
            write!(f, "{}: {}", p.kind, p.detail)?;
        }
        Ok(())
    }
}

impl std::error::Error for FixtureError {}

// ---- the files ----

#[derive(Debug, Deserialize)]
struct ManifestFile {
    schema: String,
    revision: String,
    files: Vec<ManifestEntry>,
}

#[derive(Debug, Deserialize)]
struct ManifestEntry {
    path: String,
    sha256: String,
    bytes: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cases {
    pub schema: String,
    pub revision: String,
    pub contract_version: String,
    pub rulings: Rulings,
    pub outcome_vocabulary: Vocabulary,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rulings {
    #[serde(rename = "OD-1")]
    pub od1: String,
    #[serde(rename = "OD-2")]
    pub od2: String,
    #[serde(rename = "OD-3")]
    pub od3: String,
    pub decided: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vocabulary {
    pub terminal: Vec<String>,
    pub failed_reasons: Vec<String>,
}

impl Vocabulary {
    /// Whether `code` is `completed`, `halted`, `orphaned` or `failed:<known reason>`.
    pub fn knows(&self, code: &str) -> bool {
        if self.terminal.iter().any(|t| t == code) {
            return true;
        }
        code.strip_prefix("failed:")
            .is_some_and(|reason| self.failed_reasons.iter().any(|r| r == reason))
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub case: String,
    pub variant: Option<String>,
    pub point: String,
    pub story: String,
    pub contract_test: String,
    pub grading: Grading,
    pub class: String,
    pub safe_classes: Vec<String>,
    pub effect_receiver: bool,
    pub setup: Option<Setup>,
    pub tasks: Vec<TaskExpect>,
    pub observations: Vec<String>,
    pub today: Today,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grading {
    Ids,
    ObservationsOnly,
}

/// A kill point the harness arms before the case's own condition.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setup {
    pub point: String,
    pub note: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskExpect {
    pub label: String,
    pub required: bool,
    pub ack: Ack,
    pub permitted: Vec<String>,
    /// Exact deliveries over all attempts, counted at the receiving runner.
    pub deliveries: u32,
    /// Exact distinct attempts delivered; one delivery per attempt, so equal to `deliveries`.
    pub attempts: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ack {
    Required,
    Never,
    Either,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Today {
    pub runs: bool,
    pub trigger: Option<Trigger>,
    pub stands_in: Option<String>,
    pub reason: Option<String>,
}

/// The log-observable event a baseline harness kills at (the only ones today's Host offers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    AcceptRow,
    AssignmentRow,
    ReplyRow,
}

impl Trigger {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AcceptRow => "accept_row",
            Self::AssignmentRow => "assignment_row",
            Self::ReplyRow => "reply_row",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Boundaries {
    pub schema: String,
    pub revision: String,
    pub announce_line: String,
    pub arming: BTreeMap<String, String>,
    pub points: Vec<Point>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub point: String,
    pub kind: String,
    pub hook_story: String,
    /// False for a point the harness produces through the Host's public surface or by files, with no hook in source.
    pub needs_source_hook: bool,
    /// When the point fires, and how it is armed when one function serves several.
    pub fires_on: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SafeClasses {
    pub schema: String,
    pub revision: String,
    pub default_replay_safe_classes: Vec<String>,
    pub retry_case_list: Vec<String>,
    pub qualifying_classes: Vec<String>,
    pub never_qualifying: Vec<String>,
    pub rule: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observations {
    pub schema: String,
    pub revision: String,
    pub observations: Vec<ObservationDef>,
    pub erasure_limits: Vec<String>,
    pub restore_not_graded: Vec<NotGraded>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObservationDef {
    pub name: String,
    pub describes: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotGraded {
    pub case: String,
    pub reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bands {
    pub schema: String,
    pub revision: String,
    pub okr: String,
    pub ruling: String,
    pub bands: Vec<Band>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Band {
    pub band: String,
    pub reachable: bool,
    pub requires_cases: Vec<String>,
    pub outside_fixture: Vec<String>,
    pub rule: String,
}

/// A fixture that passed every check in [`Fixture::load`].
#[derive(Debug)]
pub struct Fixture {
    pub dir: PathBuf,
    pub revision: String,
    /// SHA-256 over the files of the directory in the register's framing (see [`tree_digest`]).
    pub tree_sha256: String,
    pub cases: Cases,
    pub boundaries: Boundaries,
    pub safe: SafeClasses,
    pub observations: Observations,
    pub bands: Bands,
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// The tree digest `xtask check-fixture-frozen` registers: SHA-256 over the files sorted by path bytes,
/// each framed as `u64be(len(path)) path u64be(len(bytes)) bytes`.
pub fn tree_digest(files: &[(String, Vec<u8>)]) -> String {
    let mut sorted: Vec<&(String, Vec<u8>)> = files.iter().collect();
    sorted.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut hasher = Sha256::new();
    for (path, bytes) in sorted {
        hasher.update((path.len() as u64).to_be_bytes());
        hasher.update(path.as_bytes());
        hasher.update((bytes.len() as u64).to_be_bytes());
        hasher.update(bytes);
    }
    hex(&hasher.finalize())
}

/// Every regular file under `dir`, relative with `/`, raw bytes. A symlink or special file is a problem;
/// only a `__pycache__` directory is skipped (a reader of generate.py may leave one).
fn read_tree(dir: &Path, problems: &mut Vec<Problem>) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    let walker = WalkDir::new(dir)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| e.file_name() != "__pycache__");
    for item in walker {
        let item = match item {
            Ok(item) => item,
            Err(e) => {
                problems.push(Problem {
                    kind: "fixture-unreadable",
                    detail: e.to_string(),
                });
                continue;
            }
        };
        if item.file_type().is_dir() {
            continue;
        }
        let rel = item
            .path()
            .strip_prefix(dir)
            .unwrap_or(item.path())
            .to_string_lossy()
            .replace('\\', "/");
        if !item.file_type().is_file() {
            problems.push(Problem {
                kind: "file-symlink",
                detail: format!("{rel} is a symlink or special file"),
            });
            continue;
        }
        match std::fs::read(item.path()) {
            Ok(bytes) => files.push((rel, bytes)),
            Err(e) => problems.push(Problem {
                kind: "fixture-unreadable",
                detail: format!("{rel}: {e}"),
            }),
        }
    }
    files
}

fn parse<'a, T: Deserialize<'a>>(
    name: &str,
    files: &'a [(String, Vec<u8>)],
    problems: &mut Vec<Problem>,
) -> Option<T> {
    let Some((_, bytes)) = files.iter().find(|(p, _)| p == name) else {
        problems.push(Problem {
            kind: "file-missing",
            detail: format!("{name} is not in the fixture directory"),
        });
        return None;
    };
    match serde_json::from_slice(bytes) {
        Ok(value) => Some(value),
        Err(e) => {
            problems.push(Problem {
                kind: "parse",
                detail: format!("{name}: {e}"),
            });
            None
        }
    }
}

impl Fixture {
    /// Load `dir`, prove it is the set the manifest names and that its cases agree with its rulings.
    /// Every problem found is returned together.
    pub fn load(dir: &Path) -> Result<Self, FixtureError> {
        let mut problems = Vec::new();
        let files = read_tree(dir, &mut problems);
        let tree_sha256 = tree_digest(&files);

        let manifest: Option<ManifestFile> = parse(MANIFEST, &files, &mut problems);
        if let Some(manifest) = &manifest {
            check_manifest(manifest, &files, &mut problems);
        }
        let cases: Option<Cases> = parse("cases.json", &files, &mut problems);
        let boundaries: Option<Boundaries> =
            parse("crash-boundary-manifest.json", &files, &mut problems);
        let safe: Option<SafeClasses> = parse("safe-classes.json", &files, &mut problems);
        let observations: Option<Observations> = parse("observations.json", &files, &mut problems);
        let bands: Option<Bands> = parse("bands.json", &files, &mut problems);

        if let (
            Some(manifest),
            Some(cases),
            Some(boundaries),
            Some(safe),
            Some(observations),
            Some(bands),
        ) = (&manifest, &cases, &boundaries, &safe, &observations, &bands)
        {
            check_semantics(
                manifest,
                cases,
                boundaries,
                safe,
                observations,
                bands,
                &mut problems,
            );
        }
        match (cases, boundaries, safe, observations, bands, manifest) {
            (
                Some(cases),
                Some(boundaries),
                Some(safe),
                Some(observations),
                Some(bands),
                Some(manifest),
            ) if problems.is_empty() => Ok(Self {
                dir: dir.to_path_buf(),
                revision: manifest.revision,
                tree_sha256,
                cases,
                boundaries,
                safe,
                observations,
                bands,
            }),
            _ => Err(FixtureError(problems)),
        }
    }

    pub fn point(&self, name: &str) -> Option<&Point> {
        self.boundaries.points.iter().find(|p| p.point == name)
    }

    pub fn entry(&self, id: &str) -> Option<&Entry> {
        self.cases.entries.iter().find(|e| e.id == id)
    }
}

/// The manifest against the bytes on disk: a changed, missing or unlisted file is a problem by name.
fn check_manifest(
    manifest: &ManifestFile,
    files: &[(String, Vec<u8>)],
    problems: &mut Vec<Problem>,
) {
    if manifest.schema != MANIFEST_SCHEMA {
        problems.push(Problem {
            kind: "manifest-schema",
            detail: format!(
                "schema must be {MANIFEST_SCHEMA}, found {:?}",
                manifest.schema
            ),
        });
    }
    let on_disk: BTreeMap<&str, &Vec<u8>> = files
        .iter()
        .filter(|(p, _)| p != MANIFEST)
        .map(|(p, b)| (p.as_str(), b))
        .collect();
    let mut listed = BTreeSet::new();
    for entry in &manifest.files {
        if !listed.insert(entry.path.as_str()) {
            problems.push(Problem {
                kind: "manifest-duplicate",
                detail: format!("{} is listed twice", entry.path),
            });
            continue;
        }
        match on_disk.get(entry.path.as_str()) {
            None => problems.push(Problem {
                kind: "file-missing",
                detail: format!("{} is listed in the manifest and not on disk", entry.path),
            }),
            Some(bytes) => {
                let sha = sha256_hex(bytes);
                if sha != entry.sha256.to_ascii_lowercase() || bytes.len() as u64 != entry.bytes {
                    problems.push(Problem {
                        kind: "file-changed",
                        detail: format!(
                            "{} has {} bytes and sha256 {sha}; the manifest says {} bytes and {}",
                            entry.path,
                            bytes.len(),
                            entry.bytes,
                            entry.sha256
                        ),
                    });
                }
            }
        }
    }
    for path in on_disk.keys() {
        if !listed.contains(path) {
            problems.push(Problem {
                kind: "file-unlisted",
                detail: format!("{path} is on disk and not in the manifest"),
            });
        }
    }
}

fn problem(problems: &mut Vec<Problem>, kind: &'static str, detail: impl Into<String>) {
    problems.push(Problem {
        kind,
        detail: detail.into(),
    });
}

/// The fixture against itself and against the recorded rulings.
fn check_semantics(
    manifest: &ManifestFile,
    cases: &Cases,
    boundaries: &Boundaries,
    safe: &SafeClasses,
    observations: &Observations,
    bands: &Bands,
    problems: &mut Vec<Problem>,
) {
    for (name, schema, want) in [
        ("cases.json", &cases.schema, CASES_SCHEMA),
        (
            "crash-boundary-manifest.json",
            &boundaries.schema,
            POINTS_SCHEMA,
        ),
        ("safe-classes.json", &safe.schema, SAFE_SCHEMA),
        (
            "observations.json",
            &observations.schema,
            OBSERVATIONS_SCHEMA,
        ),
        ("bands.json", &bands.schema, BANDS_SCHEMA),
    ] {
        if schema != want {
            problem(
                problems,
                "schema",
                format!("{name}: schema must be {want}, found {schema:?}"),
            );
        }
    }
    for (name, revision) in [
        ("cases.json", &cases.revision),
        ("crash-boundary-manifest.json", &boundaries.revision),
        ("safe-classes.json", &safe.revision),
        ("observations.json", &observations.revision),
        ("bands.json", &bands.revision),
    ] {
        if *revision != manifest.revision {
            problem(
                problems,
                "revision-mismatch",
                format!(
                    "{name} names {revision:?}, the manifest {:?}",
                    manifest.revision
                ),
            );
        }
    }

    // A zero-case set would pass every later check vacuously.
    if cases.entries.is_empty() {
        problem(problems, "cases-empty", "the fixture holds no case");
    }
    if boundaries.points.is_empty() {
        problem(
            problems,
            "points-empty",
            "the crash-boundary manifest holds no point",
        );
    }

    let mut ids = BTreeSet::new();
    let mut declared = BTreeSet::new();
    for p in &boundaries.points {
        if !declared.insert(p.point.as_str()) {
            problem(
                problems,
                "point-duplicate",
                format!("point {} is declared twice", p.point),
            );
        }
        if !matches!(
            p.kind.as_str(),
            "kill" | "fault" | "restart" | "restore" | "input"
        ) {
            problem(
                problems,
                "point-kind",
                format!("point {} has unknown kind {:?}", p.point, p.kind),
            );
        }
        if !story_in_range(&p.hook_story) {
            problem(
                problems,
                "story-unknown",
                format!("point {} names story {:?}", p.point, p.hook_story),
            );
        }
    }
    let used_points: BTreeSet<&str> = cases.entries.iter().map(|e| e.point.as_str()).collect();
    for p in &boundaries.points {
        if !used_points.contains(p.point.as_str()) {
            problem(
                problems,
                "point-without-case",
                format!("declared point {} has no case", p.point),
            );
        }
    }

    let catalogue: BTreeSet<&str> = observations
        .observations
        .iter()
        .map(|o| o.name.as_str())
        .collect();
    for entry in &cases.entries {
        let id = &entry.id;
        if !ids.insert(id.as_str()) {
            problem(problems, "case-duplicate", format!("{id} appears twice"));
        }
        let expected_id = match &entry.variant {
            Some(v) => format!("{}/{v}", entry.case),
            None => entry.case.clone(),
        };
        if *id != expected_id {
            problem(problems, "case-id", format!("{id} should be {expected_id}"));
        }
        if !declared.contains(entry.point.as_str()) {
            problem(
                problems,
                "point-undeclared",
                format!("{id} names point {} which is not declared", entry.point),
            );
        }
        if !story_in_range(&entry.story) {
            problem(
                problems,
                "story-unknown",
                format!(
                    "{id} names story {:?}; OD-3 A allows 43.1 to 43.15",
                    entry.story
                ),
            );
        }
        // A case cannot be graded before the story that writes its hook.
        if let Some(point) = boundaries.points.iter().find(|p| p.point == entry.point) {
            if story_number(&entry.story) < story_number(&point.hook_story) {
                problem(
                    problems,
                    "story-before-hook",
                    format!(
                        "{id} is owned by {} and its point {} is hooked by {}",
                        entry.story, entry.point, point.hook_story
                    ),
                );
            }
        }
        if let Some(setup) = &entry.setup {
            match boundaries.points.iter().find(|p| p.point == setup.point) {
                Some(p) if p.kind == "kill" => {}
                Some(_) => problem(
                    problems,
                    "setup-not-kill",
                    format!("{id}: setup point {} is not a kill point", setup.point),
                ),
                None => problem(
                    problems,
                    "point-undeclared",
                    format!("{id}: setup point {} is not declared", setup.point),
                ),
            }
        }
        for name in &entry.observations {
            if !catalogue.contains(name.as_str()) {
                problem(
                    problems,
                    "observation-unknown",
                    format!("{id} requires unknown observation {name}"),
                );
            }
        }
        let mut labels = BTreeSet::new();
        for task in &entry.tasks {
            if !labels.insert(task.label.as_str()) {
                problem(
                    problems,
                    "label-duplicate",
                    format!("{id} declares label {} twice", task.label),
                );
            }
            if task.permitted.is_empty() {
                problem(
                    problems,
                    "permitted-empty",
                    format!("{id}/{} permits no outcome", task.label),
                );
            }
            for code in &task.permitted {
                if !cases.outcome_vocabulary.knows(code) {
                    problem(
                        problems,
                        "outcome-unknown",
                        format!(
                            "{id}/{} permits {code}, which is not in the vocabulary",
                            task.label
                        ),
                    );
                }
            }
            // OD-2 B: a delivery of a class not listed under OD-1 is a duplicate, so only a listed class
            // may be delivered more than once.
            if task.attempts != task.deliveries {
                problem(
                    problems,
                    "ruling-contradicted",
                    format!("{id}/{} has {} attempts and {} deliveries; OD-2 B delivers an attempt once", task.label, task.attempts, task.deliveries),
                );
            }
            if task.deliveries > 1 && !entry.safe_classes.contains(&entry.class) {
                problem(
                    problems,
                    "ruling-contradicted",
                    format!(
                        "{id}/{} allows {} deliveries for class {}, which is not listed (OD-2 B)",
                        task.label, task.deliveries, entry.class
                    ),
                );
            }
        }
        match entry.grading {
            Grading::Ids if entry.tasks.is_empty() => problem(
                problems,
                "grading",
                format!("{id} is graded on ids and declares no task"),
            ),
            Grading::ObservationsOnly if !entry.tasks.is_empty() => problem(
                problems,
                "grading",
                format!("{id} is graded on observations only and declares a task"),
            ),
            _ => {}
        }
        for class in &entry.safe_classes {
            if !safe.qualifying_classes.contains(class) {
                problem(
                    problems,
                    "safe-class-unknown",
                    format!("{id} lists {class}, which cannot qualify"),
                );
            }
        }
        if !entry.safe_classes.is_empty() && !entry.safe_classes.contains(&entry.class) {
            problem(
                problems,
                "safe-class-unknown",
                format!(
                    "{id} lists a safe class that is not its own class {}",
                    entry.class
                ),
            );
        }
        let today = &entry.today;
        let consistent = if today.runs {
            today.trigger.is_some() && today.stands_in.is_some() && today.reason.is_none()
        } else {
            today.trigger.is_none() && today.stands_in.is_none() && today.reason.is_some()
        };
        if !consistent {
            problem(problems, "today-invalid", format!("{id}: a case that runs today names a trigger and what it stands in for, one that cannot names a reason"));
        }
    }

    check_rulings(cases, safe, bands, problems);

    for band in &bands.bands {
        for id in &band.requires_cases {
            if !ids.contains(id.as_str()) {
                problem(
                    problems,
                    "band-case-unknown",
                    format!("band {} requires unknown case {id}", band.band),
                );
            }
        }
    }
}

fn story_number(story: &str) -> u32 {
    story
        .strip_prefix("43.")
        .and_then(|n| n.parse::<u32>().ok())
        .unwrap_or(0)
}

fn story_in_range(story: &str) -> bool {
    story
        .strip_prefix("43.")
        .and_then(|n| n.parse::<u32>().ok())
        .is_some_and(|n| (1..=15).contains(&n))
}

/// The selected cases against the recorded rulings (contract `fixture.case_selection`).
fn check_rulings(cases: &Cases, safe: &SafeClasses, bands: &Bands, problems: &mut Vec<Problem>) {
    let retry_cases: Vec<&str> = cases
        .entries
        .iter()
        .filter(|e| !e.safe_classes.is_empty() || e.tasks.iter().any(|t| t.deliveries > 1))
        .map(|e| e.id.as_str())
        .collect();
    let good = bands.bands.iter().find(|b| b.band == "good");
    match cases.rulings.od1.as_str() {
        "A" => {
            // Every interrupted task fails: no case may re-run one, and Good cannot be reachable.
            if !retry_cases.is_empty() || !safe.retry_case_list.is_empty() {
                problem(
                    problems,
                    "ruling-contradicted",
                    format!("OD-1 A re-runs nothing, but these cases retry: {retry_cases:?}"),
                );
            }
            if good.is_some_and(|b| b.reachable) {
                problem(problems, "ruling-contradicted", "OD-1 A makes Good unreachable, but bands.json says it is reachable");
            }
        }
        "B" => {
            if !safe.default_replay_safe_classes.is_empty() {
                problem(problems, "ruling-contradicted", "OD-1 B ships an empty replay-safe list by default");
            }
            if retry_cases.is_empty() {
                problem(problems, "ruling-contradicted", "OD-1 B needs retry cases for the safe class, and none is selected");
            }
            if good.is_none_or(|b| !b.reachable || b.requires_cases.is_empty()) {
                problem(problems, "ruling-contradicted", "OD-1 B makes Good reachable on the retry cases, and bands.json does not");
            }
            for class in safe.retry_case_list.iter().chain(&safe.qualifying_classes) {
                if class != "native.mira.peer_signal" {
                    problem(problems, "ruling-contradicted", format!("only native.mira.peer_signal can qualify, found {class}"));
                }
            }
        }
        other => problem(
            problems,
            "ruling-unsupported",
            format!("OD-1 {other:?}: task-crash-v1 is written for A and B (C is not recommended and has no case selection)"),
        ),
    }
    if cases.rulings.od2 != "B" {
        problem(
            problems,
            "ruling-unsupported",
            format!(
                "OD-2 {:?}: task-crash-v1 is written for B",
                cases.rulings.od2
            ),
        );
    }
    if cases.rulings.od3 != "A" {
        problem(
            problems,
            "ruling-unsupported",
            format!(
                "OD-3 {:?}: a different slice count re-cuts the manifest before the freeze",
                cases.rulings.od3
            ),
        );
    }
}
