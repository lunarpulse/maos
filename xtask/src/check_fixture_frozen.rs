//! E36 story 36.0 — `check-fixture-frozen`: a golden fixture, once frozen, cannot change, and nothing it
//! pins is implemented before it exists.
//!
//! Two checks over `xtask/frozen-fixtures.toml`:
//!
//! 1. **Freeze.** Raw bytes only (no newline normalisation). For each registered fixture directory:
//!    (a) every file on disk equals its `manifest.json` entry, with no unlisted, missing or symlinked file
//!    (only a `__pycache__` that git ignores is skipped); (b) the tree digest equals the register row;
//!    (c) every row that was `frozen` in any ancestor commit of the register is still present and
//!    byte-identical in id, path and digest; (d) the directory of every registered version still exists;
//!    (e) each row's `dual_read` argv exits zero with the root as cwd. A `draft` row skips (b) and (c) and
//!    says so. A missing or shallow git history fails closed.
//! 2. **Commit order.** The golden commit is the oldest commit reachable from `HEAD` that added the
//!    fixture's manifest. Every commit whose subject matches `subject_pattern`, or that touches an
//!    `implementation_paths` entry, must be a descendant of it.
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
    dual_read: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct EpicOrder {
    golden: String,
    subject_pattern: String,
    implementation_paths: Vec<String>,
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

    run_dual_read(root, row, report);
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

fn run_dual_read(root: &Path, row: &Row, report: &mut Report) {
    let Some((program, args)) = row.dual_read.split_first() else {
        report.find("dual-read-missing", &row.id, "dual_read needs a command");
        return;
    };
    let shown = row.dual_read.join(" ");
    match Command::new(program).args(args).current_dir(root).output() {
        Err(e) => report.find(
            "dual-read-failed",
            &row.id,
            format!("`{shown}` could not be started: {e}"),
        ),
        Ok(out) if out.status.success() => {}
        Ok(out) => {
            let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&out.stderr));
            let lines: Vec<&str> = text.lines().collect();
            let tail = lines[lines.len().saturating_sub(TAIL_LINES)..].join(" | ");
            report.find(
                "dual-read-failed",
                &row.id,
                format!("`{shown}` exited with {}; last output: {tail}", out.status),
            );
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

fn check_frozen_history(root: &Path, register: &Register, report: &mut Report) {
    let commits = match git(
        root,
        &["log", "--full-history", "--format=%H", "--", REGISTER],
    ) {
        Ok(text) => text,
        Err(detail) => {
            report.find("history-unavailable", REGISTER, detail);
            return;
        }
    };
    let mut seen: BTreeSet<(String, String, String)> = BTreeSet::new();
    for commit in commits.lines() {
        let Ok(old) = git(root, &["show", &format!("{commit}:{REGISTER}")]) else {
            continue; // the register did not exist at that commit
        };
        let Ok(old) = toml::from_str::<Register>(&old) else {
            report.find(
                "history-unparsable",
                REGISTER,
                format!("the register at commit {commit} does not parse"),
            );
            continue;
        };
        for was in old.fixture.iter().filter(|r| r.state == "frozen") {
            let key = (was.id.clone(), was.path.clone(), was.tree_sha256.clone());
            if !seen.insert(key) {
                continue;
            }
            let short = &commit[..commit.len().min(12)];
            match register.fixture.iter().find(|r| r.id == was.id) {
                None => report.find(
                    "frozen-row-removed",
                    &was.id,
                    format!(
                        "the row was frozen in commit {short} and is gone; a frozen version stays registered"
                    ),
                ),
                Some(now) if now.path != was.path || now.tree_sha256 != was.tree_sha256 => report.find(
                    "frozen-row-edited",
                    &was.id,
                    format!(
                        "frozen in commit {short} with path {} and digest {}; now path {} and digest {:?}. \
                         A frozen fixture is never edited: add a new version directory and a new row",
                        was.path, was.tree_sha256, now.path, now.tree_sha256
                    ),
                ),
                Some(_) => {}
            }
        }
    }
}

fn short(commit: &str) -> &str {
    &commit[..commit.len().min(12)]
}

fn check_commit_order(root: &Path, register: &Register, report: &mut Report) {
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
        let pattern = match Regex::new(&order.subject_pattern) {
            Ok(p) => p,
            Err(e) => {
                report.find("order-pattern-invalid", &order.golden, e.to_string());
                continue;
            }
        };
        let manifest = format!("{}/{}", row.path, row.manifest);
        let mut why: BTreeMap<String, &'static str> = BTreeMap::new();
        for (hash, subject) in &subjects {
            if pattern.is_match(subject) {
                why.insert(
                    hash.clone(),
                    "its subject names an epic implementation story",
                );
            }
        }
        let mut args = vec!["log", "--no-merges", "--full-history", "--format=%H", "--"];
        args.extend(order.implementation_paths.iter().map(String::as_str));
        match git(root, &args) {
            Ok(text) => {
                for hash in text.lines() {
                    why.entry(hash.to_string())
                        .or_insert("it touches an implementation path");
                }
            }
            Err(detail) => {
                report.find("history-unavailable", &order.golden, detail);
                continue;
            }
        }
        let golden = match git(
            root,
            &[
                "log",
                "--no-merges",
                "--full-history",
                "--diff-filter=A",
                "--reverse",
                "--format=%H",
                "--",
                &manifest,
            ],
        ) {
            Ok(text) => text.lines().next().map(str::to_string),
            Err(detail) => {
                report.find("history-unavailable", &order.golden, detail);
                continue;
            }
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
            if *hash == golden || descendants.contains(hash) {
                continue;
            }
            offenders += 1;
            report.find(
                "order-violation",
                short(hash),
                format!(
                    "commit {} ({}) is not a descendant of the golden commit {} for {}; {reason}",
                    short(hash),
                    subjects.get(hash).map_or("", String::as_str),
                    short(&golden),
                    order.golden
                ),
            );
        }
        if offenders == 0 {
            report.notes.push(format!(
                "commit-order {}: golden commit {}; {} implementation commit(s), all descendants",
                order.golden,
                short(&golden),
                why.len() - usize::from(why.contains_key(&golden))
            ));
        }
    }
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
    for row in &register.fixture {
        if !ids.insert(row.id.as_str()) {
            report.find("row-duplicate", &row.id, "the id is registered twice");
        }
        check_row(root, row, &mut report);
    }
    match history_available(root) {
        Err(detail) => report.find("history-unavailable", REGISTER, detail),
        Ok(()) => {
            check_frozen_history(root, &register, &mut report);
            check_commit_order(root, &register, &mut report);
        }
    }
    report
        .findings
        .sort_by(|a, b| (a.rule, &a.at).cmp(&(b.rule, &b.at)));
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

    const SUBJECT: &str = r"^\w+\(pch/36\.[1-7][A-Za-z0-9]*\)!?:";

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

        fn register(&self, rows: &[(&str, &str, &str, &str, &str)], order: bool) {
            let mut text = String::new();
            for (id, version, dir, digest, state) in rows {
                text.push_str(&format!(
                    "[[fixture]]\nid = \"{id}\"\nfamily = \"f\"\nversion = {version}\npath = \"{dir}\"\nmanifest = \"manifest.json\"\ntree_sha256 = \"{digest}\"\nstate = \"{state}\"\ndual_read = [\"sh\", \"-c\", \"exit 0\"]\n\n"
                ));
            }
            if order {
                text.push_str(&format!(
                    "[[epic_order]]\ngolden = \"{}\"\nsubject_pattern = '{SUBJECT}'\nimplementation_paths = [\"tools/verify\"]\n",
                    rows[0].0
                ));
            }
            self.put(REGISTER, &text);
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
        let repo = Repo::new();
        repo.frozen_v1();
        let text = fs::read_to_string(repo.path().join(REGISTER)).unwrap();
        repo.put(
            REGISTER,
            &text.replace("\"exit 0\"", "\"echo boom >&2; exit 3\""),
        );
        let found = repo.finds("dual-read-failed");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].detail.contains("exit status: 3"),
            "{}",
            found[0].detail
        );
        assert!(found[0].detail.contains("boom"), "{}", found[0].detail);
        repo.put(REGISTER, &text.replace("\"sh\"", "\"no-such-program-xyz\""));
        assert!(repo.finds("dual-read-failed")[0]
            .detail
            .contains("could not be started"));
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
                .any(|n| n.contains("2 implementation commit(s), all descendants")),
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
}
