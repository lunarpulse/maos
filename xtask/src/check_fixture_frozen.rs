//! E36 story 36.0 — `check-fixture-frozen`: a golden fixture, once frozen, cannot change, and nothing it
//! pins is implemented before it exists.
//!
//! Two checks over `xtask/frozen-fixtures.toml`:
//!
//! 1. **Freeze.** Raw bytes only (no newline normalisation). For each registered fixture directory:
//!    (a) every file on disk equals its `manifest.json` entry, with no unlisted, missing or symlinked file
//!    (only a `__pycache__` that git ignores is skipped); (b) the tree digest equals the register row;
//!    (c) every row that was `frozen` in any ancestor commit of the register is still `frozen` and
//!    byte-identical in id, path and digest, keeps every `dual_read` argv it had (one may be added), and
//!    its `[[epic_order]]` rule still exists and only grew; (d) the directory of every registered version
//!    still exists and is no symlink; (e) each row's `dual_read` argvs (and `complete_against` while a
//!    draft) exit zero with the root as cwd, run only for a row that passed everything else. A `draft`
//!    row skips (b) and (c) and says so. A missing, shallow or unreadable git history fails closed.
//! 2. **Commit order.** The golden commit is the first commit reachable from `HEAD` in which the row is
//!    `frozen` (provisionally, while a draft, the commit that added the manifest). Every commit whose
//!    subject matches one of `subject_patterns`, or that touches an `implementation_paths` entry, must be a STRICT descendant of it; merges count when
//!    they introduce a path themselves (their result differs from every parent). No commit after the freeze may touch the
//!    fixture path, even to revert. A merge touches it unless its result at that path equals that of a parent that
//!    contains the freeze commit, so a branch from before the freeze merging the frozen line in, or the reverse, is clean,
//!    while a merge that resolves to a pre-freeze, older or edited version, or to bytes no parent has, is reported.
//!    The register rules compare whole register states against the current register, so a merge adds no state a parent lacks.
//!
//! The tree digest is SHA-256 over the files of the directory (manifest included) sorted by path, each
//! framed as `u64be(len(path)) path u64be(len(bytes)) bytes`. `--print-digest <id>` prints it for the author;
//! there is deliberately no command that rewrites a frozen row.

use regex::Regex;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

const REGISTER: &str = "xtask/frozen-fixtures.toml";
const MANIFEST_SCHEMA: &str = "maos.golden-fixture.v1";
const GATE: &str = "check-fixture-frozen";
const TAIL_LINES: usize = 10;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Register {
    #[serde(default)]
    fixture: Vec<Row>,
    #[serde(default)]
    epic_order: Vec<EpicOrder>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    id: String,
    family: String,
    version: u32,
    path: String,
    manifest: String,
    tree_sha256: String,
    state: String,
    /// Readers: each argv runs with the root as cwd. A frozen row keeps every argv it ever had; one may be added.
    dual_read: Vec<Vec<String>>,
    /// Contract-completeness check, run while the row is a draft.
    #[serde(default)]
    complete_against: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct EpicOrder {
    golden: String,
    subject_patterns: Vec<String>,
    implementation_paths: Vec<String>,
}

/// A historical register, read leniently: older commits may use an older shape of the same fields.
#[derive(Debug, Deserialize)]
struct HistRegister {
    #[serde(default)]
    fixture: Vec<HistRow>,
    #[serde(default)]
    epic_order: Vec<HistOrder>,
}

#[derive(Debug, Deserialize)]
struct HistRow {
    id: String,
    path: String,
    tree_sha256: String,
    state: String,
    #[serde(default)]
    dual_read: Option<Argvs>,
}

#[derive(Debug, Deserialize)]
struct HistOrder {
    golden: String,
    #[serde(default, alias = "subject_pattern")]
    subject_patterns: Option<Strs>,
    #[serde(default)]
    implementation_paths: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Argvs {
    One(Vec<String>),
    Many(Vec<Vec<String>>),
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Strs {
    One(String),
    Many(Vec<String>),
}

#[derive(Debug, Deserialize)]
struct Manifest {
    schema: String,
    revision: String,
    files: Vec<Entry>,
}

#[derive(Debug, Deserialize)]
struct Entry {
    path: String,
    sha256: String,
    bytes: u64,
}

#[derive(Debug, serde::Serialize)]
pub struct Finding {
    pub rule: &'static str,
    pub at: String,
    pub detail: String,
}

#[derive(Debug, Default)]
pub struct Report {
    pub findings: Vec<Finding>,
    pub notes: Vec<String>,
}

impl Report {
    fn find(&mut self, rule: &'static str, at: impl Into<String>, detail: impl Into<String>) {
        self.findings.push(Finding {
            rule,
            at: at.into(),
            detail: detail.into(),
        });
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// The tree digest of `files` (relative path, bytes), in the framing documented at the top of the module.
fn tree_digest(files: &[(String, Vec<u8>)]) -> String {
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

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed ({}): {}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Runs git and reports whether it exited zero (`true`) or one (`false`); any other outcome is an `Err`.
fn git_flag(root: &Path, args: &[&str]) -> Result<bool, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(format!(
            "git {} failed ({}): {}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )),
    }
}

/// The parents of `commit`.
fn parents_of(root: &Path, commit: &str) -> Result<Vec<String>, String> {
    let text = git(root, &["rev-list", "--parents", "-n", "1", commit])?;
    Ok(text
        .split_whitespace()
        .skip(1)
        .map(str::to_string)
        .collect())
}

/// The object id (with mode) of `path` in `commit`; empty when the path is absent there.
fn entry_at(root: &Path, commit: &str, path: &str) -> Result<String, String> {
    let listing = git(root, &["ls-tree", commit, "--", path])?;
    Ok(listing
        .split('\t')
        .next()
        .unwrap_or_default()
        .trim()
        .to_string())
}

/// Whether `commit`, taken from a `git log` over `paths`, changes them itself. A merge does not when its result is
/// what one of its parents already had (a branch that started before a change merging that change in, either way
/// round); a merge whose result differs from every parent (an evil merge) does.
fn merge_changes_paths(root: &Path, commit: &str, paths: &[&str]) -> Result<bool, String> {
    let parents = parents_of(root, commit)?;
    if parents.len() < 2 {
        return Ok(true);
    }
    for parent in &parents {
        let mut args = vec!["diff", "--quiet", parent.as_str(), commit, "--"];
        args.extend_from_slice(paths);
        if git_flag(root, &args)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether `commit` (in `freeze..HEAD`, from a `git log` over `path`) touches the frozen `path`. A non-merge does when
/// the log lists it. A merge does unless its result at `path` equals that of a parent that contains the freeze commit:
/// a merge that merely brings the frozen fixture into an older branch, or the older branch into the frozen line while
/// keeping the frozen content, changes nothing; one that resolves to a pre-freeze, older or edited version, or to bytes
/// no parent has, does.
fn merge_touches_frozen(
    root: &Path,
    commit: &str,
    freeze: &str,
    path: &str,
) -> Result<bool, String> {
    let parents = parents_of(root, commit)?;
    if parents.len() < 2 {
        return Ok(true);
    }
    let result = entry_at(root, commit, path)?;
    for parent in &parents {
        let holds_freeze =
            parent == freeze || git_flag(root, &["merge-base", "--is-ancestor", freeze, parent])?;
        if holds_freeze && entry_at(root, parent, path)? == result {
            return Ok(false);
        }
    }
    Ok(true)
}

fn is_git_ignored(root: &Path, rel: &str) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["check-ignore", "-q", "--", rel])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[derive(Default)]
struct Disk {
    /// (path relative to the fixture directory, bytes) for regular files.
    files: Vec<(String, Vec<u8>)>,
    symlinks: Vec<String>,
}

fn walk(root: &Path, base_rel: &str, dir_rel: &str, disk: &mut Disk) -> Result<(), String> {
    let dir = root.join(base_rel).join(dir_rel);
    let entries =
        std::fs::read_dir(&dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = if dir_rel.is_empty() {
            name.clone()
        } else {
            format!("{dir_rel}/{name}")
        };
        let meta = std::fs::symlink_metadata(entry.path())
            .map_err(|e| format!("cannot stat {}: {e}", entry.path().display()))?;
        if meta.file_type().is_symlink() {
            disk.symlinks.push(rel);
        } else if meta.is_dir() {
            if name == "__pycache__" && is_git_ignored(root, &format!("{base_rel}/{rel}")) {
                continue;
            }
            walk(root, base_rel, &rel, disk)?;
        } else if meta.is_file() {
            let bytes = std::fs::read(entry.path())
                .map_err(|e| format!("cannot read {}: {e}", entry.path().display()))?;
            disk.files.push((rel, bytes));
        } else {
            disk.symlinks.push(rel);
        }
    }
    Ok(())
}

fn load_register(root: &Path) -> Result<Register, (&'static str, String)> {
    let text = std::fs::read_to_string(root.join(REGISTER))
        .map_err(|e| ("register-unreadable", e.to_string()))?;
    toml::from_str(&text).map_err(|e| ("register-unparsable", e.to_string()))
}

fn safe_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && path
            .split('/')
            .all(|c| !c.is_empty() && c != "." && c != "..")
}

fn check_row(root: &Path, row: &Row, report: &mut Report) {
    if row.state != "frozen" && row.state != "draft" {
        report.find(
            "state-invalid",
            &row.id,
            format!(
                "state must be \"frozen\" or \"draft\", found {:?}",
                row.state
            ),
        );
    }
    if !safe_relative(&row.path) {
        report.find(
            "row-path-invalid",
            &row.id,
            "path must be relative, without `..`",
        );
        return;
    }
    if let Some(link) = symlink_on_path(root, &row.path) {
        report.find(
            "fixture-dir-symlink",
            &row.path,
            format!("{link} is a symlink; the registered directory and its ancestors must be real directories"),
        );
        return;
    }
    let dir = root.join(&row.path);
    if !dir.is_dir() {
        report.find(
            "fixture-dir-missing",
            &row.path,
            format!(
                "the directory of registered version {} of {} ({}) does not exist; a version directory is never removed",
                row.version, row.family, row.id
            ),
        );
        return;
    }
    let mut disk = Disk::default();
    if let Err(detail) = walk(root, &row.path, "", &mut disk) {
        report.find("fixture-unreadable", &row.path, detail);
        return;
    }
    for link in &disk.symlinks {
        report.find(
            "file-symlink",
            format!("{}/{link}", row.path),
            "a symlink or special file is not allowed in a frozen fixture",
        );
    }

    check_manifest(row, &disk, report);

    if row.state == "frozen" {
        let digest = tree_digest(&disk.files);
        if row.tree_sha256.is_empty() {
            report.find(
                "tree-digest-missing",
                &row.id,
                format!(
                    "a frozen row needs tree_sha256; `--print-digest {}` prints {digest}",
                    row.id
                ),
            );
        } else if digest != row.tree_sha256 {
            report.find(
                "tree-digest-mismatch",
                &row.path,
                format!(
                    "tree digest {digest} on disk, {} in the register",
                    row.tree_sha256
                ),
            );
        }
    } else {
        report.notes.push(format!(
            "{}: state = draft; the tree digest and frozen-history checks are skipped until the row is frozen",
            row.id
        ));
    }
}

fn check_manifest(row: &Row, disk: &Disk, report: &mut Report) {
    let manifest_at = format!("{}/{}", row.path, row.manifest);
    let Some((_, bytes)) = disk.files.iter().find(|(p, _)| *p == row.manifest) else {
        report.find(
            "manifest-missing",
            &manifest_at,
            "the manifest named by the register is not in the directory",
        );
        return;
    };
    let manifest: Manifest = match serde_json::from_slice(bytes) {
        Ok(m) => m,
        Err(e) => {
            report.find("manifest-unparsable", &manifest_at, e.to_string());
            return;
        }
    };
    if manifest.schema != MANIFEST_SCHEMA {
        report.find(
            "manifest-schema",
            &manifest_at,
            format!(
                "schema must be {MANIFEST_SCHEMA}, found {:?}",
                manifest.schema
            ),
        );
    }
    if manifest.revision != row.id {
        report.find(
            "manifest-revision",
            &manifest_at,
            format!("revision must be {}, found {:?}", row.id, manifest.revision),
        );
    }
    let on_disk: BTreeMap<&str, &Vec<u8>> = disk
        .files
        .iter()
        .filter(|(p, _)| *p != row.manifest)
        .map(|(p, b)| (p.as_str(), b))
        .collect();
    let mut listed = BTreeSet::new();
    for entry in &manifest.files {
        let at = format!("{}/{}", row.path, entry.path);
        if entry.path == row.manifest {
            report.find(
                "manifest-lists-itself",
                &at,
                "the manifest cannot list itself",
            );
            continue;
        }
        if !safe_relative(&entry.path) {
            report.find(
                "manifest-path-invalid",
                &at,
                "a manifest path must be relative, without `..`",
            );
            continue;
        }
        if !listed.insert(entry.path.as_str()) {
            report.find("manifest-duplicate", &at, "listed more than once");
            continue;
        }
        match on_disk.get(entry.path.as_str()) {
            None => report.find("file-missing", &at, "listed in the manifest, not on disk"),
            Some(bytes) => {
                let sha = sha256_hex(bytes);
                if sha != entry.sha256.to_ascii_lowercase() || bytes.len() as u64 != entry.bytes {
                    report.find(
                        "file-changed",
                        &at,
                        format!(
                            "{} bytes, sha256 {sha} on disk; {} bytes, sha256 {} in the manifest",
                            bytes.len(),
                            entry.bytes,
                            entry.sha256
                        ),
                    );
                }
            }
        }
    }
    for path in on_disk.keys() {
        if !listed.contains(path) {
            report.find(
                "file-unlisted",
                format!("{}/{path}", row.path),
                "on disk, not listed in the manifest",
            );
        }
    }
}

fn run_command(root: &Path, rule: &'static str, id: &str, argv: &[String], report: &mut Report) {
    let Some((program, args)) = argv.split_first() else {
        report.find(rule, id, "an empty command");
        return;
    };
    let shown = argv.join(" ");
    match Command::new(program)
        .args(args)
        .current_dir(root)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .output()
    {
        Err(e) => report.find(rule, id, format!("`{shown}` could not be started: {e}")),
        Ok(out) if out.status.success() => {}
        Ok(out) => {
            let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&out.stderr));
            let lines: Vec<&str> = text.lines().collect();
            let tail = lines[lines.len().saturating_sub(TAIL_LINES)..].join(" | ");
            report.find(
                rule,
                id,
                format!("`{shown}` exited with {}; last output: {tail}", out.status),
            );
        }
    }
}

/// The readers of a row that passed every other check: its `dual_read` argvs, and `complete_against` while a draft.
fn run_readers(root: &Path, row: &Row, report: &mut Report) {
    if row.dual_read.is_empty() {
        report.find("dual-read-missing", &row.id, "dual_read needs a command");
    }
    for argv in &row.dual_read {
        run_command(root, "dual-read-failed", &row.id, argv, report);
    }
    if row.state == "draft" {
        if let Some(argv) = &row.complete_against {
            run_command(root, "complete-against-failed", &row.id, argv, report);
        }
    }
}

/// `Err` when the history needed by the register and order checks is not there.
fn history_available(root: &Path) -> Result<(), String> {
    const FETCH: &str = "fetch the full history (`git fetch --unshallow`, or `actions/checkout` with `fetch-depth: 0`)";
    git(root, &["rev-parse", "--verify", "HEAD"])
        .map_err(|e| format!("no git history at HEAD ({e}); {FETCH}"))?;
    let shallow = git(root, &["rev-parse", "--is-shallow-repository"])?;
    if shallow.trim() == "true" {
        return Err(format!("this is a shallow clone; {FETCH}"));
    }
    Ok(())
}

/// The register at `commit`: `None` when the path is absent there, `Err` when the object cannot be read.
fn register_at(root: &Path, commit: &str) -> Result<Option<String>, String> {
    let listing = git(root, &["ls-tree", commit, "--", REGISTER])
        .map_err(|e| format!("cannot list commit {commit}: {e}"))?;
    if listing.trim().is_empty() {
        return Ok(None);
    }
    git(root, &["show", &format!("{commit}:{REGISTER}")])
        .map(Some)
        .map_err(|e| {
            format!(
                "the register at commit {commit} is listed but unreadable (partial clone?): {e}"
            )
        })
}

fn short(commit: &str) -> &str {
    &commit[..commit.len().min(12)]
}

#[derive(Default)]
struct History {
    /// Ids with a finding from the history checks: their readers do not run.
    bad: BTreeSet<String>,
    /// The first commit reachable from HEAD in which each id is `frozen`.
    freeze: BTreeMap<String, String>,
}

fn check_frozen_history(root: &Path, register: &Register, report: &mut Report) -> History {
    let mut hist = History::default();
    let commits = match git(
        root,
        &[
            "log",
            "--full-history",
            "--topo-order",
            "--reverse",
            "--format=%H",
            "--",
            REGISTER,
        ],
    ) {
        Ok(text) => text,
        Err(detail) => {
            report.find("history-unavailable", REGISTER, detail);
            hist.bad
                .extend(register.fixture.iter().map(|r| r.id.clone()));
            return hist;
        }
    };
    for commit in commits.lines() {
        let old = match register_at(root, commit) {
            Ok(Some(text)) => text,
            Ok(None) => continue,
            Err(detail) => {
                report.find("history-unavailable", REGISTER, detail);
                hist.bad
                    .extend(register.fixture.iter().map(|r| r.id.clone()));
                return hist;
            }
        };
        let Ok(old) = toml::from_str::<HistRegister>(&old) else {
            report.find(
                "history-unparsable",
                REGISTER,
                format!("the register at commit {} does not parse", short(commit)),
            );
            hist.bad
                .extend(register.fixture.iter().map(|r| r.id.clone()));
            continue;
        };
        let at = short(commit);
        let mut frozen_ids = BTreeSet::new();
        for was in old.fixture.iter().filter(|r| r.state == "frozen") {
            frozen_ids.insert(was.id.as_str());
            hist.freeze
                .entry(was.id.clone())
                .or_insert_with(|| commit.to_string());
            let mut bad = |rule: &'static str, detail: String| {
                report.find(rule, &was.id, detail);
                hist.bad.insert(was.id.clone());
            };
            let Some(now) = register.fixture.iter().find(|r| r.id == was.id) else {
                bad(
                    "frozen-row-removed",
                    format!("the row was frozen in commit {at} and is gone; a frozen version stays registered"),
                );
                continue;
            };
            if now.state != "frozen" || now.path != was.path || now.tree_sha256 != was.tree_sha256 {
                bad(
                    "frozen-row-edited",
                    format!(
                        "frozen in commit {at} with path {} and digest {}; now state {:?}, path {} and digest {:?}. \
                         A frozen fixture is never edited: add a new version directory and a new row",
                        was.path, was.tree_sha256, now.state, now.path, now.tree_sha256
                    ),
                );
            }
            let old_argvs = match &was.dual_read {
                None => Vec::new(),
                Some(Argvs::One(one)) if one.is_empty() => Vec::new(),
                Some(Argvs::One(one)) => vec![one.clone()],
                Some(Argvs::Many(many)) => many.clone(),
            };
            for argv in old_argvs {
                if !now.dual_read.contains(&argv) {
                    bad(
                        "dual-read-removed",
                        format!(
                            "`{}` was a reader of this row when it froze (commit {at}); a reader may be added, never removed or changed",
                            argv.join(" ")
                        ),
                    );
                }
            }
        }
        for was in old
            .epic_order
            .iter()
            .filter(|o| frozen_ids.contains(o.golden.as_str()))
        {
            let Some(now) = register.epic_order.iter().find(|o| o.golden == was.golden) else {
                report.find(
                    "epic-order-removed",
                    &was.golden,
                    format!(
                        "the order rule of {} existed when it froze (commit {at}) and is gone",
                        was.golden
                    ),
                );
                hist.bad.insert(was.golden.clone());
                continue;
            };
            let old_patterns = match &was.subject_patterns {
                None => Vec::new(),
                Some(Strs::One(one)) => vec![one.clone()],
                Some(Strs::Many(many)) => many.clone(),
            };
            let mut dropped: Vec<&String> = old_patterns
                .iter()
                .filter(|p| !now.subject_patterns.contains(p))
                .collect();
            dropped.extend(
                was.implementation_paths
                    .iter()
                    .filter(|p| !now.implementation_paths.contains(p)),
            );
            if !dropped.is_empty() {
                report.find(
                    "epic-order-weakened",
                    &was.golden,
                    format!(
                        "the order rule of {} may only grow since commit {at}; removed: {dropped:?}",
                        was.golden
                    ),
                );
                hist.bad.insert(was.golden.clone());
            }
        }
    }
    hist
}

/// Commits from one `git log` over `args`, as hashes.
fn log_hashes(root: &Path, args: &[&str], paths: &[&str]) -> Result<Vec<String>, String> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let mut all = vec!["log", "--full-history", "--format=%H"];
    all.extend_from_slice(args);
    all.push("--");
    all.extend_from_slice(paths);
    Ok(git(root, &all)?.lines().map(str::to_string).collect())
}

/// The oldest commit reachable from HEAD that added `manifest` (a merge counts when it adds it relative to every parent).
fn manifest_add_commit(root: &Path, manifest: &str) -> Result<Option<String>, String> {
    let text = git(
        root,
        &[
            "log",
            "--full-history",
            "--topo-order",
            "--reverse",
            "-c",
            "--name-status",
            "--format=%x01%H",
            "--",
            manifest,
        ],
    )?;
    let mut commit = "";
    for line in text.lines() {
        if let Some(hash) = line.strip_prefix('\u{1}') {
            commit = hash;
        } else if let Some((status, path)) = line.split_once('\t') {
            if path == manifest && !status.is_empty() && status.chars().all(|c| c == 'A') {
                return Ok(Some(commit.to_string()));
            }
        }
    }
    Ok(None)
}

fn check_commit_order(root: &Path, register: &Register, hist: &History, report: &mut Report) {
    if register.epic_order.is_empty() {
        return;
    }
    let subjects: BTreeMap<String, String> = match git(root, &["log", "--format=%H%x1f%s"]) {
        Ok(text) => text
            .lines()
            .filter_map(|l| l.split_once('\u{1f}'))
            .map(|(h, s)| (h.to_string(), s.to_string()))
            .collect(),
        Err(detail) => {
            report.find("history-unavailable", "HEAD", detail);
            return;
        }
    };
    for order in &register.epic_order {
        let Some(row) = register.fixture.iter().find(|r| r.id == order.golden) else {
            report.find(
                "order-golden-unknown",
                &order.golden,
                "epic_order names a golden that is not a registered fixture",
            );
            continue;
        };
        let mut patterns = Vec::new();
        for text in &order.subject_patterns {
            match Regex::new(text) {
                Ok(p) => patterns.push(p),
                Err(e) => report.find("order-pattern-invalid", &order.golden, e.to_string()),
            }
        }
        let manifest = format!("{}/{}", row.path, row.manifest);
        let mut why: BTreeMap<String, &'static str> = BTreeMap::new();
        for (hash, subject) in &subjects {
            if patterns.iter().any(|p| p.is_match(subject)) {
                why.insert(
                    hash.clone(),
                    "its subject names an epic implementation story",
                );
            }
        }
        let paths: Vec<&str> = order
            .implementation_paths
            .iter()
            .map(String::as_str)
            .collect();
        let found = log_hashes(root, &[], &paths);
        match found {
            Ok(list) => {
                let mut failed = None;
                for hash in list {
                    match merge_changes_paths(root, &hash, &paths) {
                        Ok(true) => {
                            why.entry(hash)
                                .or_insert("it touches an implementation path");
                        }
                        Ok(false) => {}
                        Err(detail) => {
                            failed = Some(detail);
                            break;
                        }
                    }
                }
                if let Some(detail) = failed {
                    report.find("history-unavailable", &order.golden, detail);
                    continue;
                }
            }
            Err(detail) => {
                report.find("history-unavailable", &order.golden, detail);
                continue;
            }
        }
        let (golden, provisional) = match hist.freeze.get(&order.golden) {
            Some(commit) => (Some(commit.clone()), false),
            None => match manifest_add_commit(root, &manifest) {
                Ok(commit) => (commit, true),
                Err(detail) => {
                    report.find("history-unavailable", &order.golden, detail);
                    continue;
                }
            },
        };
        let Some(golden) = golden else {
            if why.is_empty() {
                report.notes.push(format!(
                    "commit-order {}: not yet applicable (the manifest {manifest} is not committed and no implementation commit exists)",
                    order.golden
                ));
            } else {
                for (hash, reason) in &why {
                    report.find(
                        "order-golden-missing",
                        short(hash),
                        format!(
                            "commit {} ({}) exists but the golden {} was never committed ({manifest}); {reason}",
                            short(hash),
                            subjects.get(hash).map_or("", String::as_str),
                            order.golden
                        ),
                    );
                }
            }
            continue;
        };
        let descendants: BTreeSet<String> = match git(
            root,
            &["rev-list", "--ancestry-path", &format!("{golden}..HEAD")],
        ) {
            Ok(text) => text.lines().map(str::to_string).collect(),
            Err(detail) => {
                report.find("history-unavailable", &order.golden, detail);
                continue;
            }
        };
        let mut offenders = 0;
        for (hash, reason) in &why {
            if descendants.contains(hash) {
                continue;
            }
            offenders += 1;
            report.find(
                "order-violation",
                short(hash),
                format!(
                    "commit {} ({}) is not a strict descendant of the {} commit {} for {}; {reason}",
                    short(hash),
                    subjects.get(hash).map_or("", String::as_str),
                    if provisional { "provisional golden" } else { "freeze" },
                    short(&golden),
                    order.golden
                ),
            );
        }
        if !provisional {
            let range = format!("{golden}..HEAD");
            match log_hashes(root, &[range.as_str()], &[row.path.as_str()]) {
                Ok(touched) => {
                    for hash in touched {
                        match merge_touches_frozen(root, &hash, &golden, &row.path) {
                            Ok(true) => {}
                            Ok(false) => continue,
                            Err(detail) => {
                                report.find("history-unavailable", &order.golden, detail);
                                continue;
                            }
                        }
                        offenders += 1;
                        report.find(
                            "frozen-path-touched",
                            short(&hash),
                            format!(
                                "commit {} ({}) touches {} after it froze in commit {}, even if a later commit reverted it",
                                short(&hash),
                                subjects.get(&hash).map_or("", String::as_str),
                                row.path,
                                short(&golden)
                            ),
                        );
                    }
                }
                Err(detail) => report.find("history-unavailable", &order.golden, detail),
            }
        }
        if offenders == 0 {
            report.notes.push(format!(
                "commit-order {}: {} commit {}; {} implementation commit(s), all strict descendants{}",
                order.golden,
                if provisional { "golden" } else { "freeze" },
                short(&golden),
                why.len(),
                if provisional {
                    " (provisional: the row is still a draft, so the anchor is the commit that added the manifest)"
                } else {
                    ""
                }
            ));
        }
    }
}

/// The first symlink on the way to `rel` (each component below the root), if any.
fn symlink_on_path(root: &Path, rel: &str) -> Option<String> {
    let mut current = root.to_path_buf();
    let mut shown = String::new();
    for part in rel.split('/') {
        current.push(part);
        if !shown.is_empty() {
            shown.push('/');
        }
        shown.push_str(part);
        if std::fs::symlink_metadata(&current).is_ok_and(|m| m.file_type().is_symlink()) {
            return Some(shown);
        }
    }
    None
}

/// Every finding and note for the tree under `root`.
pub fn audit(root: &Path) -> Report {
    let mut report = Report::default();
    let register = match load_register(root) {
        Ok(r) => r,
        Err((rule, detail)) => {
            report.find(rule, REGISTER, detail);
            return report;
        }
    };
    if register.fixture.is_empty() {
        report.find(
            "register-empty",
            REGISTER,
            "the register has no fixture row; an empty register would pass vacuously",
        );
        return report;
    }
    let mut ids = BTreeSet::new();
    let mut bad: BTreeSet<String> = BTreeSet::new();
    for row in &register.fixture {
        if !ids.insert(row.id.as_str()) {
            report.find("row-duplicate", &row.id, "the id is registered twice");
            bad.insert(row.id.clone());
        }
        let before = report.findings.len();
        check_row(root, row, &mut report);
        if report.findings.len() != before {
            bad.insert(row.id.clone());
        }
    }
    match history_available(root) {
        Err(detail) => {
            report.find("history-unavailable", REGISTER, detail);
            bad.extend(register.fixture.iter().map(|r| r.id.clone()));
        }
        Ok(()) => {
            let hist = check_frozen_history(root, &register, &mut report);
            bad.extend(hist.bad.iter().cloned());
            check_commit_order(root, &register, &hist, &mut report);
        }
    }
    // Readers run only for a row that passed every check above.
    for row in register.fixture.iter().filter(|r| !bad.contains(&r.id)) {
        run_readers(root, row, &mut report);
    }
    report
        .findings
        .sort_by(|a, b| (a.rule, &a.at, &a.detail).cmp(&(b.rule, &b.at, &b.detail)));
    report
        .findings
        .dedup_by(|a, b| (a.rule, &a.at, &a.detail) == (b.rule, &b.at, &b.detail));
    report
}

/// The tree digest of the registered fixture `id`, for the author to write into the register at freeze time.
pub fn print_digest(root: &Path, id: &str) -> Result<String, String> {
    let register =
        load_register(root).map_err(|(rule, detail)| format!("{GATE}: {rule}: {detail}"))?;
    let row = register
        .fixture
        .iter()
        .find(|r| r.id == id)
        .ok_or_else(|| format!("{GATE}: no register row has id {id:?}"))?;
    let mut disk = Disk::default();
    walk(root, &row.path, "", &mut disk).map_err(|e| format!("{GATE}: {e}"))?;
    if let Some(link) = disk.symlinks.first() {
        return Err(format!(
            "{GATE}: {}/{link} is a symlink or special file",
            row.path
        ));
    }
    Ok(tree_digest(&disk.files))
}

pub fn run(root: &Path, json: bool, digest_of: Option<&str>) -> Result<(), String> {
    if let Some(id) = digest_of {
        println!("{}", print_digest(root, id)?);
        return Ok(());
    }
    let report = audit(root);
    let passed = report.findings.is_empty();
    if json {
        println!(
            "{}",
            serde_json::json!({"gate": GATE, "passed": passed, "findings": report.findings, "notes": report.notes})
        );
    } else {
        for note in &report.notes {
            println!("{GATE}: note: {note}");
        }
        if passed {
            println!("{GATE}: PASSED");
        }
        for f in &report.findings {
            eprintln!("{GATE}: {} {}: {}", f.rule, f.at, f.detail);
        }
    }
    if passed {
        Ok(())
    } else {
        Err(format!(
            "{GATE}: FAILED ({} finding(s))",
            report.findings.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const SUBJECT: &str = r"^\w+\((?:pch/|epic-)?36\.[1-7](?:-?[A-Za-z][A-Za-z0-9]*)?\)!?:";
    const EXIT0: &str = r#"[["sh", "-c", "exit 0"]]"#;

    struct Repo {
        dir: tempfile::TempDir,
    }

    fn git_ok(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    impl Repo {
        fn new() -> Self {
            let repo = Self {
                dir: tempfile::tempdir().unwrap(),
            };
            git_ok(repo.path(), &["init", "-q"]);
            git_ok(repo.path(), &["config", "user.name", "t"]);
            git_ok(repo.path(), &["config", "user.email", "t@example.invalid"]);
            git_ok(repo.path(), &["config", "commit.gpgsign", "false"]);
            repo
        }

        fn path(&self) -> &Path {
            self.dir.path()
        }

        fn put(&self, rel: &str, text: &str) {
            let full = self.path().join(rel);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, text).unwrap();
        }

        fn commit(&self, subject: &str) {
            git_ok(self.path(), &["add", "-A"]);
            git_ok(
                self.path(),
                &["commit", "-q", "--allow-empty", "-m", subject],
            );
        }

        /// Write fixture directory `dir` with a correct manifest; return its tree digest.
        fn fixture(&self, id: &str, dir: &str) -> String {
            self.put(&format!("{dir}/a.txt"), "alpha\r\nbeta\n");
            self.put(&format!("{dir}/sub/b.bin"), "bytes");
            self.manifest(id, dir)
        }

        fn manifest(&self, id: &str, dir: &str) -> String {
            let mut disk = Disk::default();
            walk(self.path(), dir, "", &mut disk).unwrap();
            let files: Vec<serde_json::Value> = disk
                .files
                .iter()
                .filter(|(p, _)| p != "manifest.json")
                .map(|(p, b)| serde_json::json!({"path": p, "sha256": sha256_hex(b), "bytes": b.len()}))
                .collect();
            let manifest = serde_json::json!({"schema": MANIFEST_SCHEMA, "revision": id, "files": files, "cases": []});
            self.put(&format!("{dir}/manifest.json"), &manifest.to_string());
            print_digest_of(self.path(), dir)
        }

        fn reg_text(
            rows: &[(&str, &str, &str, &str, &str)],
            order: Option<&str>,
            dual: &str,
            row_extra: &str,
        ) -> String {
            let mut text = String::new();
            for (id, version, dir, digest, state) in rows {
                text.push_str(&format!(
                    "[[fixture]]\nid = \"{id}\"\nfamily = \"f\"\nversion = {version}\npath = \"{dir}\"\nmanifest = \"manifest.json\"\ntree_sha256 = \"{digest}\"\nstate = \"{state}\"\ndual_read = {dual}\n{row_extra}\n"
                ));
            }
            if let Some(body) = order {
                text.push_str(&format!(
                    "[[epic_order]]\ngolden = \"{}\"\n{body}\n",
                    rows[0].0
                ));
            }
            text
        }

        fn default_order() -> String {
            format!("subject_patterns = ['{SUBJECT}']\nimplementation_paths = [\"tools/verify\"]\n")
        }

        fn register(&self, rows: &[(&str, &str, &str, &str, &str)], order: bool) {
            let body = Self::default_order();
            self.put(
                REGISTER,
                &Self::reg_text(rows, order.then_some(body.as_str()), EXIT0, ""),
            );
        }

        fn git_out(&self, args: &[&str]) -> String {
            git(self.path(), args).unwrap().trim().to_string()
        }

        fn frozen_v1(&self) {
            let digest = self.fixture("g-v1", "fx/v1");
            self.register(&[("g-v1", "1", "fx/v1", digest.as_str(), "frozen")], false);
            self.commit("freeze v1");
        }

        fn rules(&self) -> Vec<&'static str> {
            audit(self.path())
                .findings
                .into_iter()
                .map(|f| f.rule)
                .collect()
        }

        fn finds(&self, rule: &str) -> Vec<Finding> {
            audit(self.path())
                .findings
                .into_iter()
                .filter(|f| f.rule == rule)
                .collect()
        }
    }

    fn print_digest_of(root: &Path, dir: &str) -> String {
        let mut disk = Disk::default();
        walk(root, dir, "", &mut disk).unwrap();
        tree_digest(&disk.files)
    }

    #[test]
    fn a_clean_frozen_tree_passes() {
        let repo = Repo::new();
        repo.frozen_v1();
        let report = audit(repo.path());
        assert!(report.findings.is_empty(), "{:?}", report.findings);
        assert!(report.notes.is_empty(), "{:?}", report.notes);
    }

    #[test]
    fn one_changed_byte_names_the_file() {
        let repo = Repo::new();
        repo.frozen_v1();
        repo.put("fx/v1/sub/b.bin", "bytez");
        let found = repo.finds("file-changed");
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].at, "fx/v1/sub/b.bin");
        assert!(repo.rules().contains(&"tree-digest-mismatch"));
    }

    #[test]
    fn line_endings_are_not_normalised() {
        let repo = Repo::new();
        repo.frozen_v1();
        repo.put("fx/v1/a.txt", "alpha\nbeta\n");
        assert_eq!(repo.finds("file-changed")[0].at, "fx/v1/a.txt");
    }

    #[test]
    fn an_unlisted_or_missing_file_is_named() {
        let repo = Repo::new();
        repo.frozen_v1();
        repo.put("fx/v1/extra.txt", "x");
        fs::remove_file(repo.path().join("fx/v1/a.txt")).unwrap();
        assert_eq!(repo.finds("file-unlisted")[0].at, "fx/v1/extra.txt");
        assert_eq!(repo.finds("file-missing")[0].at, "fx/v1/a.txt");
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_is_refused() {
        let repo = Repo::new();
        repo.frozen_v1();
        std::os::unix::fs::symlink("a.txt", repo.path().join("fx/v1/link")).unwrap();
        assert_eq!(repo.finds("file-symlink")[0].at, "fx/v1/link");
    }

    #[test]
    fn an_ignored_pycache_is_skipped_and_a_tracked_one_is_not() {
        let repo = Repo::new();
        repo.put(".gitignore", "__pycache__/\n");
        repo.frozen_v1();
        repo.put("fx/v1/__pycache__/m.pyc", "junk");
        assert!(repo.rules().is_empty(), "{:?}", repo.rules());
        let repo = Repo::new();
        repo.frozen_v1();
        repo.put("fx/v1/__pycache__/m.pyc", "junk");
        assert_eq!(repo.finds("file-unlisted")[0].at, "fx/v1/__pycache__/m.pyc");
    }

    #[test]
    fn a_register_and_manifest_edited_together_after_freezing_fail() {
        let repo = Repo::new();
        repo.frozen_v1();
        repo.put("fx/v1/a.txt", "changed");
        let digest = repo.manifest("g-v1", "fx/v1");
        repo.register(&[("g-v1", "1", "fx/v1", digest.as_str(), "frozen")], false);
        repo.commit("edit the frozen fixture");
        let rules = repo.rules();
        assert_eq!(
            rules,
            vec!["frozen-row-edited"],
            "{:?}",
            audit(repo.path()).findings
        );
        assert!(repo.finds("frozen-row-edited")[0]
            .detail
            .contains("add a new version directory"));
    }

    #[test]
    fn a_frozen_row_cannot_be_removed() {
        let repo = Repo::new();
        repo.frozen_v1();
        let digest = repo.fixture("g-v2", "fx/v2");
        repo.register(&[("g-v2", "2", "fx/v2", digest.as_str(), "frozen")], false);
        assert_eq!(repo.finds("frozen-row-removed")[0].at, "g-v1");
    }

    #[test]
    fn a_removed_previous_version_directory_fails() {
        let repo = Repo::new();
        repo.frozen_v1();
        let digest = repo.fixture("g-v2", "fx/v2");
        let v1 = print_digest_of(repo.path(), "fx/v1");
        repo.register(
            &[
                ("g-v1", "1", "fx/v1", v1.as_str(), "frozen"),
                ("g-v2", "2", "fx/v2", digest.as_str(), "frozen"),
            ],
            false,
        );
        repo.commit("add v2");
        assert!(repo.rules().is_empty());
        fs::remove_dir_all(repo.path().join("fx/v1")).unwrap();
        let found = repo.finds("fixture-dir-missing");
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].at, "fx/v1");
    }

    #[test]
    fn a_failing_dual_read_shows_status_and_output() {
        for (argv, expect) in [
            (
                r#"[["sh", "-c", "echo boom >&2; exit 3"]]"#,
                "exit status: 3",
            ),
            (r#"[["no-such-program-xyz"]]"#, "could not be started"),
        ] {
            let repo = Repo::new();
            let digest = repo.fixture("g-v1", "fx/v1");
            let rows = [("g-v1", "1", "fx/v1", digest.as_str(), "frozen")];
            repo.put(REGISTER, &Repo::reg_text(&rows, None, argv, ""));
            repo.commit("freeze v1");
            let found = repo.finds("dual-read-failed");
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(found[0].detail.contains(expect), "{}", found[0].detail);
            if expect.contains("status") {
                assert!(found[0].detail.contains("boom"), "{}", found[0].detail);
            }
        }
    }

    #[test]
    fn a_draft_row_skips_the_digest_and_says_so() {
        let repo = Repo::new();
        repo.fixture("g-v1", "fx/v1");
        repo.register(&[("g-v1", "1", "fx/v1", "", "draft")], false);
        repo.commit("draft");
        let report = audit(repo.path());
        assert!(report.findings.is_empty(), "{:?}", report.findings);
        assert!(report.notes.iter().any(|n| n.contains("state = draft")));
        repo.put("fx/v1/a.txt", "changed");
        assert_eq!(repo.finds("file-changed").len(), 1);
    }

    #[test]
    fn an_empty_register_or_none_fails_closed() {
        let repo = Repo::new();
        assert_eq!(repo.rules(), vec!["register-unreadable"]);
        repo.put(REGISTER, "");
        assert_eq!(repo.rules(), vec!["register-empty"]);
    }

    #[test]
    fn absent_history_fails_closed() {
        let dir = tempfile::tempdir().unwrap();
        let repo = Repo { dir };
        let digest = repo.fixture("g-v1", "fx/v1");
        repo.register(&[("g-v1", "1", "fx/v1", digest.as_str(), "frozen")], false);
        let found = repo.finds("history-unavailable");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].detail.contains("fetch"));
    }

    #[test]
    fn a_shallow_clone_fails_closed() {
        let origin = Repo::new();
        origin.frozen_v1();
        origin.put("later.txt", "x");
        origin.commit("later");
        let parent = tempfile::tempdir().unwrap();
        let clone = parent.path().join("clone");
        let url = format!("file://{}", origin.path().display());
        let out = Command::new("git")
            .args(["clone", "-q", "--depth", "1", &url])
            .arg(&clone)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let report = audit(&clone);
        let found: Vec<_> = report
            .findings
            .iter()
            .filter(|f| f.rule == "history-unavailable")
            .collect();
        assert_eq!(found.len(), 1, "{:?}", report.findings);
        assert!(found[0].detail.contains("shallow") && found[0].detail.contains("fetch-depth: 0"));
    }

    #[test]
    fn an_uncommitted_fixture_is_not_yet_applicable() {
        let repo = Repo::new();
        repo.put("README", "r");
        repo.commit("base");
        repo.fixture("g-v1", "fx/v1");
        repo.register(&[("g-v1", "1", "fx/v1", "", "draft")], true);
        let report = audit(repo.path());
        assert!(report.findings.is_empty(), "{:?}", report.findings);
        assert!(
            report
                .notes
                .iter()
                .any(|n| n.contains("not yet applicable")),
            "{:?}",
            report.notes
        );
    }

    #[test]
    fn the_golden_first_passes_and_the_reverse_names_the_commit() {
        // Correct order: golden, then implementation by subject and by path.
        let repo = Repo::new();
        repo.put("README", "r");
        repo.commit("base");
        repo.fixture("g-v1", "fx/v1");
        repo.register(&[("g-v1", "1", "fx/v1", "", "draft")], true);
        repo.commit("docs(pch/36.0): golden");
        repo.put("x", "1");
        repo.commit("feat(pch/36.2A): verifier");
        repo.put("tools/verify/main.rs", "fn main() {}");
        repo.commit("wip");
        let report = audit(repo.path());
        assert!(report.findings.is_empty(), "{:?}", report.findings);
        assert!(
            report
                .notes
                .iter()
                .any(|n| n.contains("2 implementation commit(s), all strict descendants")),
            "{:?}",
            report.notes
        );

        // Reversed: implementation commits first, golden after.
        let repo = Repo::new();
        repo.put("README", "r");
        repo.commit("base");
        repo.put("x", "1");
        repo.commit("feat(pch/36.2A): verifier");
        repo.put("tools/verify/main.rs", "fn main() {}");
        repo.commit("wip");
        repo.fixture("g-v1", "fx/v1");
        repo.register(&[("g-v1", "1", "fx/v1", "", "draft")], true);
        repo.commit("docs(pch/36.0): golden");
        let found = repo.finds("order-violation");
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found
            .iter()
            .any(|f| f.detail.contains("feat(pch/36.2A): verifier")));
        assert!(found.iter().any(|f| f.detail.contains("(wip)")));
    }

    #[test]
    fn an_implementation_commit_without_a_golden_fails() {
        let repo = Repo::new();
        repo.register(&[("g-v1", "1", "fx/v1", "", "draft")], true);
        repo.commit("feat(pch/36.3): early");
        let found = repo.finds("order-golden-missing");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].detail.contains("feat(pch/36.3): early"));
    }

    #[test]
    fn print_digest_matches_the_registered_tree() {
        let repo = Repo::new();
        let digest = repo.fixture("g-v1", "fx/v1");
        repo.register(&[("g-v1", "1", "fx/v1", "", "draft")], false);
        assert_eq!(print_digest(repo.path(), "g-v1").unwrap(), digest);
        assert!(print_digest(repo.path(), "nope").is_err());
    }

    fn rows<'a>(
        digest: &'a str,
        state: &'a str,
    ) -> [(&'a str, &'a str, &'a str, &'a str, &'a str); 1] {
        [("g-v1", "1", "fx/v1", digest, state)]
    }

    /// A committed frozen row with the default order rule.
    fn frozen_with_order(repo: &Repo) -> String {
        let digest = repo.fixture("g-v1", "fx/v1");
        let body = Repo::default_order();
        repo.put(
            REGISTER,
            &Repo::reg_text(&rows(&digest, "frozen"), Some(&body), EXIT0, ""),
        );
        repo.commit("freeze v1");
        digest
    }

    #[test]
    fn a_failing_row_runs_nothing_and_a_draft_flip_is_an_edit() {
        let repo = Repo::new();
        repo.frozen_v1();
        repo.put("fx/v1/a.txt", "changed");
        let digest = repo.manifest("g-v1", "fx/v1");
        let dual = r#"[["sh", "-c", "exit 0"], ["sh", "-c", "touch ran"]]"#;
        repo.put(
            REGISTER,
            &Repo::reg_text(&rows(&digest, "draft"), None, dual, ""),
        );
        assert_eq!(repo.rules(), vec!["frozen-row-edited"]);
        assert!(
            !repo.path().join("ran").exists(),
            "a rejected row ran its reader"
        );
    }

    #[test]
    fn a_replaced_reader_fails_and_an_added_one_is_allowed() {
        let repo = Repo::new();
        let digest = repo.fixture("g-v1", "fx/v1");
        repo.put(
            REGISTER,
            &Repo::reg_text(&rows(&digest, "frozen"), None, EXIT0, ""),
        );
        repo.commit("freeze v1");
        let replaced = r#"[["sh", "-c", "exit 0 "]]"#;
        repo.put(
            REGISTER,
            &Repo::reg_text(&rows(&digest, "frozen"), None, replaced, ""),
        );
        assert_eq!(repo.rules(), vec!["dual-read-removed"]);
        let added = r#"[["sh", "-c", "exit 0"], ["sh", "-c", "exit 0 "]]"#;
        repo.put(
            REGISTER,
            &Repo::reg_text(&rows(&digest, "frozen"), None, added, ""),
        );
        assert_eq!(repo.rules(), Vec::<&str>::new());
    }

    #[test]
    fn the_order_rule_of_a_frozen_golden_cannot_go_or_shrink() {
        let repo = Repo::new();
        let digest = frozen_with_order(&repo);
        repo.put(
            REGISTER,
            &Repo::reg_text(&rows(&digest, "frozen"), None, EXIT0, ""),
        );
        assert_eq!(repo.rules(), vec!["epic-order-removed"]);
        let weaker = "subject_patterns = []\nimplementation_paths = []\n";
        repo.put(
            REGISTER,
            &Repo::reg_text(&rows(&digest, "frozen"), Some(weaker), EXIT0, ""),
        );
        assert_eq!(repo.rules(), vec!["epic-order-weakened"]);
        let grown = Repo::default_order().replace("tools/verify\"]", "tools/verify\", \"more\"]");
        repo.put(
            REGISTER,
            &Repo::reg_text(&rows(&digest, "frozen"), Some(&grown), EXIT0, ""),
        );
        assert_eq!(repo.rules(), Vec::<&str>::new());
    }

    fn draft_golden(repo: &Repo, subject: &str) {
        repo.fixture("g-v1", "fx/v1");
        repo.register(&[("g-v1", "1", "fx/v1", "", "draft")], true);
        repo.commit(subject);
    }

    #[test]
    fn a_squash_of_fixture_and_implementation_fails() {
        let repo = Repo::new();
        repo.put("README", "r");
        repo.commit("base");
        repo.put("tools/verify/main.rs", "fn main() {}");
        draft_golden(&repo, "squash");
        let found = repo.finds("order-violation");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].detail.contains("strict descendant"));
    }

    #[test]
    fn a_merge_that_introduces_an_implementation_path_is_seen_and_an_ordinary_one_is_not() {
        for evil in [true, false] {
            let repo = Repo::new();
            repo.put("README", "r");
            repo.commit("base");
            let main = repo.git_out(&["rev-parse", "--abbrev-ref", "HEAD"]);
            git_ok(repo.path(), &["checkout", "-q", "-b", "side"]);
            repo.put("side.txt", "s");
            repo.commit("side");
            git_ok(repo.path(), &["checkout", "-q", &main]);
            repo.put("main.txt", "m");
            repo.commit("main");
            git_ok(
                repo.path(),
                &["merge", "-q", "--no-ff", "--no-commit", "side"],
            );
            if evil {
                repo.put("tools/verify/evil.rs", "fn evil() {}");
            }
            repo.commit("merge side");
            draft_golden(&repo, "golden");
            let found = repo.finds("order-violation");
            assert_eq!(found.len(), usize::from(evil), "evil={evil}: {found:?}");
            if evil {
                assert!(found[0].detail.contains("(merge side)"));
            }
        }
    }

    #[test]
    fn an_edit_that_is_reverted_after_the_freeze_is_named() {
        let repo = Repo::new();
        frozen_with_order(&repo);
        repo.put("fx/v1/a.txt", "changed");
        repo.commit("edit");
        repo.put("fx/v1/a.txt", "alpha\r\nbeta\n");
        repo.commit("revert");
        let found = repo.finds("frozen-path-touched");
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(repo.rules(), vec!["frozen-path-touched"; 2]);
    }

    #[test]
    fn a_draft_manifest_added_removed_and_re_added_does_not_anchor_the_order() {
        let repo = Repo::new();
        repo.put("README", "r");
        repo.commit("base");
        draft_golden(&repo, "draft fixture");
        repo.put("x", "1");
        repo.put("tools/verify/main.rs", "fn main() {}");
        repo.commit("feat(pch/36.2A): early");
        fs::remove_dir_all(repo.path().join("fx")).unwrap();
        repo.commit("drop the draft");
        let digest = repo.fixture("g-v1", "fx/v1");
        let body = Repo::default_order();
        repo.put(
            REGISTER,
            &Repo::reg_text(&rows(&digest, "frozen"), Some(&body), EXIT0, ""),
        );
        repo.commit("freeze");
        let found = repo.finds("order-violation");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].detail.contains("feat(pch/36.2A): early"));
        assert!(found[0].detail.contains("freeze commit"));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_version_directory_is_refused() {
        let repo = Repo::new();
        repo.frozen_v1();
        fs::rename(repo.path().join("fx/v1"), repo.path().join("fx/real")).unwrap();
        std::os::unix::fs::symlink("real", repo.path().join("fx/v1")).unwrap();
        assert_eq!(repo.finds("fixture-dir-symlink")[0].at, "fx/v1");
        assert!(!repo.rules().contains(&"dual-read-failed"));
    }

    #[test]
    fn an_unreadable_historical_register_is_unavailable_not_absent() {
        let repo = Repo::new();
        repo.frozen_v1();
        let blob = repo.git_out(&["rev-parse", &format!("HEAD:{REGISTER}")]);
        let text = fs::read_to_string(repo.path().join(REGISTER)).unwrap();
        repo.put(REGISTER, &format!("{text}# later\n"));
        repo.commit("touch the register");
        fs::remove_file(
            repo.path()
                .join(".git/objects")
                .join(&blob[..2])
                .join(&blob[2..]),
        )
        .unwrap();
        let found = repo.finds("history-unavailable");
        assert!(
            !found.is_empty() && found[0].detail.contains("unreadable"),
            "{found:?}"
        );
    }

    #[test]
    fn contract_completeness_runs_for_a_draft_only() {
        let repo = Repo::new();
        let digest = repo.fixture("g-v1", "fx/v1");
        let extra = "complete_against = [\"sh\", \"-c\", \"exit 4\"]\n";
        repo.put(
            REGISTER,
            &Repo::reg_text(&rows("", "draft"), None, EXIT0, extra),
        );
        repo.commit("draft");
        let found = repo.finds("complete-against-failed");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].detail.contains("exit status: 4"));
        repo.put(
            REGISTER,
            &Repo::reg_text(&rows(&digest, "frozen"), None, EXIT0, extra),
        );
        assert_eq!(repo.rules(), Vec::<&str>::new());
    }

    #[test]
    fn the_registered_subject_patterns_match_the_story_spellings() {
        let text = fs::read_to_string(
            std::env::current_dir()
                .unwrap()
                .join("frozen-fixtures.toml"),
        )
        .unwrap();
        let register: Register = toml::from_str(&text).unwrap();
        let patterns: Vec<Regex> = register
            .epic_order
            .iter()
            .flat_map(|o| o.subject_patterns.iter())
            .map(|p| Regex::new(p).unwrap())
            .collect();
        let hits = |s: &str| patterns.iter().any(|p| p.is_match(s));
        for yes in [
            "feat(pch/36.2A): x",
            "feat(pch/36.2-A): x",
            "feat(pch/36.2-B2): x",
            "feat(pch/36.2b2): x",
            "feat(36.1): x",
            "feat(epic-36.7): x",
            "fix(pch/36.3)!: x",
            "feat(pch/43.1): x",
            "feat(pch/43.2): x",
            "feat(43.8): x",
            "feat(epic-43.15): x",
            "feat(pch/43.10): x",
            "feat(pch/43.4-B): x",
            "fix(pch/43.12)!: x",
        ] {
            assert!(hits(yes), "{yes}");
        }
        for no in [
            "test(pch/36.0): x",
            "docs(pch/36): x",
            "feat(pch/36.10): x",
            "feat(pch/136.1): x",
            "feat(136.1): x",
            "feat(pch/36.8): x",
            "test(pch/43.0): x",
            "docs(pch/43): x",
            "feat(pch/43.16): x",
            "feat(pch/143.1): x",
            "feat(143.1): x",
            "feat(pch/43.100): x",
        ] {
            assert!(!hits(no), "{no}");
        }
    }

    /// The registered Epic 43 rule makes story 43.0's own evaluator wait for its fixture: an evaluator commit
    /// before the commit that added the manifest is an order violation, and the right order is clean.
    #[test]
    fn the_registered_task_crash_rule_rejects_an_evaluator_committed_before_its_fixture() {
        let text = fs::read_to_string(
            std::env::current_dir()
                .unwrap()
                .join("frozen-fixtures.toml"),
        )
        .unwrap();
        let register: Register = toml::from_str(&text).unwrap();
        let rule = register
            .epic_order
            .iter()
            .find(|o| o.golden == "task-crash-v1")
            .expect("the task-crash order rule is registered");
        let evaluator = rule
            .implementation_paths
            .iter()
            .find(|p| p.ends_with("task_crash_eval.rs"))
            .expect("the rule lists the evaluator's command");
        let body = format!(
            "subject_patterns = {:?}\nimplementation_paths = {:?}\n",
            rule.subject_patterns, rule.implementation_paths
        );
        let publish = |repo: &Repo| {
            repo.fixture("task-crash-v1", "fx/tc");
            repo.put(
                REGISTER,
                &Repo::reg_text(
                    &[("task-crash-v1", "1", "fx/tc", "", "draft")],
                    Some(&body),
                    EXIT0,
                    "",
                ),
            );
            repo.commit("fixture");
        };

        let late = Repo::new();
        late.put(evaluator, "fn main() {}\n");
        late.commit("evaluator first");
        publish(&late);
        let found = late.finds("order-violation");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].detail.contains("evaluator first"),
            "{:?}",
            found[0]
        );

        let right = Repo::new();
        publish(&right);
        right.put(evaluator, "fn main() {}\n");
        right.commit("evaluator second");
        assert_eq!(right.rules(), Vec::<&str>::new());
    }

    /// A draft fixture with an order rule, then two branches `old` and `old2` that start before the freeze, and the
    /// default branch where the fixture is frozen with different bytes. Returns the default branch's name; HEAD is on it.
    fn pre_freeze_branches(repo: &Repo) -> String {
        repo.put("README", "r");
        repo.commit("base");
        repo.fixture("g-v1", "fx/v1");
        let body = Repo::default_order();
        repo.put(
            REGISTER,
            &Repo::reg_text(&rows("", "draft"), Some(&body), EXIT0, ""),
        );
        repo.commit("draft fixture");
        let main = repo.git_out(&["branch", "--show-current"]);
        for (branch, file) in [("old", "side.txt"), ("old2", "side2.txt")] {
            git_ok(repo.path(), &["checkout", "-q", "-b", branch, &main]);
            repo.put(file, "side");
            repo.commit("side work");
        }
        git_ok(repo.path(), &["checkout", "-q", &main]);
        repo.put("fx/v1/a.txt", "frozen\n");
        let digest = repo.manifest("g-v1", "fx/v1");
        repo.put(
            REGISTER,
            &Repo::reg_text(&rows(&digest, "frozen"), Some(&body), EXIT0, ""),
        );
        repo.commit("freeze v1");
        main
    }

    fn merge(repo: &Repo, args: &[&str]) {
        let mut all = vec!["merge", "-q", "--no-ff"];
        all.extend_from_slice(args);
        git_ok(repo.path(), &all);
    }

    #[test]
    fn a_branch_from_before_the_freeze_merging_the_frozen_line_in_is_clean() {
        let repo = Repo::new();
        let main = pre_freeze_branches(&repo);
        git_ok(repo.path(), &["checkout", "-q", "old"]);
        merge(&repo, &["-m", "merge frozen line", &main]);
        let report = audit(repo.path());
        assert!(report.findings.is_empty(), "{:?}", report.findings);
    }

    #[test]
    fn the_frozen_line_merging_a_pre_freeze_branch_is_clean() {
        let repo = Repo::new();
        pre_freeze_branches(&repo);
        merge(&repo, &["-m", "merge old branch", "old"]);
        let report = audit(repo.path());
        assert!(report.findings.is_empty(), "{:?}", report.findings);
    }

    #[test]
    fn an_octopus_merge_keeping_the_frozen_bytes_is_clean() {
        let repo = Repo::new();
        pre_freeze_branches(&repo);
        merge(&repo, &["-m", "octopus", "old", "old2"]);
        let report = audit(repo.path());
        assert!(report.findings.is_empty(), "{:?}", report.findings);
    }

    #[test]
    fn a_criss_cross_merge_keeping_the_frozen_bytes_is_clean() {
        let repo = Repo::new();
        let main = pre_freeze_branches(&repo);
        git_ok(repo.path(), &["checkout", "-q", "-b", "cross", "old"]);
        merge(&repo, &["-m", "old takes main", &main]);
        git_ok(repo.path(), &["checkout", "-q", &main]);
        merge(&repo, &["-m", "main takes old", "old"]);
        merge(&repo, &["-m", "criss cross", "cross"]);
        let report = audit(repo.path());
        assert!(report.findings.is_empty(), "{:?}", report.findings);
    }

    #[test]
    fn an_evil_merge_editing_a_frozen_byte_names_the_merge() {
        let repo = Repo::new();
        let main = pre_freeze_branches(&repo);
        git_ok(repo.path(), &["checkout", "-q", "old"]);
        merge(&repo, &["--no-commit", &main]);
        repo.put("fx/v1/a.txt", "evil\n");
        repo.manifest("g-v1", "fx/v1");
        repo.commit("evil merge");
        let evil = repo.git_out(&["rev-parse", "HEAD"]);
        let found = repo.finds("frozen-path-touched");
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].at, short(&evil));
    }

    #[test]
    fn a_merge_resolving_to_the_pre_freeze_version_names_the_merge() {
        let repo = Repo::new();
        pre_freeze_branches(&repo);
        merge(&repo, &["--no-commit", "old"]);
        git_ok(repo.path(), &["checkout", "old", "--", "fx/v1"]);
        repo.commit("take the draft");
        let taken = repo.git_out(&["rev-parse", "HEAD"]);
        let found = repo.finds("frozen-path-touched");
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].at, short(&taken));
    }

    #[test]
    fn an_octopus_merge_resolving_to_the_pre_freeze_version_names_the_merge() {
        let repo = Repo::new();
        pre_freeze_branches(&repo);
        merge(&repo, &["--no-commit", "old", "old2"]);
        git_ok(repo.path(), &["checkout", "old", "--", "fx/v1"]);
        repo.commit("octopus takes the draft");
        let taken = repo.git_out(&["rev-parse", "HEAD"]);
        let found = repo.finds("frozen-path-touched");
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].at, short(&taken));
    }
}
