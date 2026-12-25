//! E36 story 36.1 — `check-verifier-independence`: the standalone evidence verifier stays standard-library
//! only, loads no code dynamically, names no producer path and shares no source with the fixture generator
//! (contract `verifier.independence_gate`, E36-REQ-21, E36-INV-1).
//!
//! `tools/verify-evidence/verify.py` is parsed, never run, by `python3` with the `ast` module (the analysis is
//! `check_verifier_independence.py`, fed one JSON request on stdin). A file that is missing, empty or does not
//! parse as Python 3.9 fails; so does a missing `python3` or a crashed analysis: the gate fails closed.
//!
//! Rules (each finding names one):
//! - `import-outside-allow-list`, `relative-import`, `star-import`: every `import` and `from ... import` in
//!   `verify.py`, wherever it stands (function body, after a `;`, in a continued line), against the allow-list
//!   [`ALLOWED_MODULES`]. A module not on the list fails; there is no deny-list for imports.
//! - `dynamic-load`: `__import__`, `exec`, `eval`, `compile`, `importlib`, `runpy`, reflection (`getattr`,
//!   `globals`, `vars`, `__builtins__`, any other dunder), `os.system` and the other ways to start a program,
//!   and reaching `sys`, `subprocess` or the import machinery through an allowed module.
//! - `producer-path`: a string constant (also joined or concatenated from constants) that matches
//!   [`PRODUCER_PATTERNS`] once the exact frozen [`PROTOCOL_IDENTIFIERS`] are removed from it.
//! - `shared-source`: eight consecutive code lines, or a function body of 40 syntax nodes or more with
//!   identifiers ignored, that `verify.py` has in common with a fixture `generate.py`.
//! - `verifier-missing`, `verifier-not-regular`, `verifier-empty`, `verifier-unparsable`,
//!   `generator-missing` (any fixture version without a regular generator), `generator-empty`, `generator-unparsable`, `python-unavailable`, `analysis-failed`.
//! - Directory rules: `symlink` (also the directory itself), `file-outside-allowed` (only `verify.py`, `README.md`
//!   and `tests/` may exist) and, for every other `.py` file in the directory, `producer-import` (a `maos*` module or
//!   `generate`) and `producer-path`.
//!
//! Not detectable by a parse (stated, not claimed): a path assembled at run time from non-constant parts, or
//! code reached through a stdlib call that itself loads code (`pickle`, `shelve`, `marshal` are off the list).

use serde::Serialize;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

const GATE: &str = "check-verifier-independence";
const VERIFIER_DIR: &str = "tools/verify-evidence";
const VERIFIER: &str = "tools/verify-evidence/verify.py";
const FIXTURES_DIR: &str = "crates/maos-eval/fixtures";
/// A fixture directory holds a generator when its name starts with this prefix (`evidence-core-v1`, later versions).
const FIXTURE_PREFIX: &str = "evidence-core-v";
const GENERATOR: &str = "generate.py";
const ANALYSIS: &str = include_str!("check_verifier_independence.py");

/// `contract.yaml` `verifier.independence_gate.rules`: the only modules `verify.py` may import.
const ALLOWED_MODULES: &[&str] = &[
    "argparse",
    "base64",
    "hashlib",
    "io",
    "json",
    "os",
    "struct",
    "sys",
    "tarfile",
    "typing",
    "dataclasses",
    "re",
    "itertools",
    "collections",
];

/// Entries the verifier directory may hold: the contract's `verifier.files_allowed`. The clean-room runner
/// lives in `tests/`.
const ALLOWED_TOP_LEVEL: &[&str] = &["verify.py", "README.md", "tests"];

/// Protocol identifiers the contract (and the shared vector files of the fixture) freeze. A string may contain
/// them; what is left of it must not name a repository path. Exact literals, never a prefix pattern: a
/// `maos-` or `maos_` name that is not listed here is a producer path. Sources: `contract.yaml`
/// `checkpoint_note`/`trust_file` origin (`maos/tlog/v1/`), `domain_prefixes`, `schemas` and `verifier.json_verdict`;
/// the two vector-file schemas are fixed by `inputs/crypto/ed25519-vectors.json` and `inputs/vectors/*.json`.
const PROTOCOL_IDENTIFIERS: &[&str] = &[
    "maos/tlog/v1/",
    "maos.evidence.v1",
    "maos.evidence-index.v1",
    "maos.evidence-bundle.v1",
    "maos.evidence-bundle.v2",
    "maos.evidence-verdict.v1",
    "maos.audit-segment.v1",
    "maos.audit-bundle.v1",
    "maos.verifier-trust.v1",
    "maos.tlog.payload.v1",
    "maos.key-id.v1",
    "maos.receipt.scrub.v1",
    "maos.receipt.resume.v1",
    "maos.receipt.expiry.v1",
    "maos.receipt.backfill.v1",
    "maos.receipt.",
    "maos-ed25519-vectors/v1",
    "maos-golden-vectors/v1",
];

/// A string constant matching one of these, once the `PROTOCOL_IDENTIFIERS` are removed from it, names a producer
/// path or the generator. Case-insensitive.
const PRODUCER_PATTERNS: &[&str] = &[
    r"generate\.py",
    r"(^|[/\\])crates([/\\]|$)",
    r"(^|[/\\])xtask([/\\]|$)",
    r"maos[-_/\\]",
    r"\.rs\b",
];

#[derive(Debug, Serialize)]
pub struct Finding {
    pub rule: String,
    pub at: String,
    pub detail: String,
}

#[derive(Debug, Default)]
pub struct Report {
    pub findings: Vec<Finding>,
}

impl Report {
    fn find(&mut self, rule: &str, at: impl Into<String>, detail: impl Into<String>) {
        self.findings.push(Finding {
            rule: rule.to_owned(),
            at: at.into(),
            detail: detail.into(),
        });
    }
}

#[derive(Serialize)]
struct Request<'a> {
    verifier: Option<&'a str>,
    others: &'a [String],
    generators: &'a [String],
    allowed: &'a [&'a str],
    producer: &'a [&'a str],
    protocol: &'a [&'a str],
}

#[derive(serde::Deserialize)]
struct Reply {
    findings: Vec<ReplyFinding>,
}

#[derive(serde::Deserialize)]
struct ReplyFinding {
    rule: String,
    at: String,
    detail: String,
}

/// Walk the verifier directory without following links; fill `others` with the `.py` files besides `verify.py`.
/// The directory itself must be a real directory; every entry that cannot be inspected or listed is a finding.
fn walk_directory(root: &Path, report: &mut Report, others: &mut Vec<String>) {
    let base = root.join(VERIFIER_DIR);
    match std::fs::symlink_metadata(&base) {
        Err(_) => return, // reported as `verifier-missing`
        Ok(meta) if meta.file_type().is_symlink() => {
            report.find(
                "symlink",
                VERIFIER_DIR,
                "the verifier directory is a symbolic link",
            );
            return;
        }
        Ok(meta) if !meta.is_dir() => {
            report.find("file-outside-allowed", VERIFIER_DIR, "not a directory");
            return;
        }
        Ok(_) => {}
    }
    let mut stack: Vec<(std::path::PathBuf, String)> = Vec::new();
    list_into(&base, "", VERIFIER_DIR, report, &mut stack);
    while let Some((path, rel)) = stack.pop() {
        let shown = format!("{VERIFIER_DIR}/{rel}");
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(error) => {
                report.find(
                    "analysis-failed",
                    shown,
                    format!("cannot be inspected: {error}"),
                );
                continue;
            }
        };
        let top_level = !rel.contains('/');
        if meta.file_type().is_symlink() {
            report.find(
                "symlink",
                shown,
                "a symbolic link is not allowed in the verifier directory",
            );
            continue;
        }
        if meta.is_dir() && rel.rsplit('/').next() == Some("__pycache__") {
            continue;
        }
        if top_level && !ALLOWED_TOP_LEVEL.contains(&rel.as_str()) {
            report.find(
                "file-outside-allowed",
                shown,
                format!("only {} may exist here", ALLOWED_TOP_LEVEL.join(", ")),
            );
            continue;
        }
        if top_level && meta.is_dir() != (rel == "tests") {
            report.find(
                "file-outside-allowed",
                shown,
                "`tests` is the only directory, and the others are files",
            );
            continue;
        }
        if meta.is_dir() {
            list_into(&path, &rel, &shown, report, &mut stack);
        } else if meta.is_file() {
            if rel.contains("/__pycache__/") {
                continue;
            }
            if rel.ends_with(".py") && rel != "verify.py" {
                others.push(shown);
            }
        } else {
            report.find("file-outside-allowed", shown, "not a regular file");
        }
    }
}

/// Push the children of `dir` (shown as `shown`) onto `stack`, reporting a listing error or an entry error.
fn list_into(
    dir: &Path,
    rel: &str,
    shown: &str,
    report: &mut Report,
    stack: &mut Vec<(std::path::PathBuf, String)>,
) {
    let children = match std::fs::read_dir(dir) {
        Ok(children) => children,
        Err(error) => {
            report.find(
                "analysis-failed",
                shown,
                format!("cannot be listed: {error}"),
            );
            return;
        }
    };
    let mut names = Vec::new();
    for child in children {
        match child {
            Ok(child) => names.push((
                child.path(),
                child.file_name().to_string_lossy().into_owned(),
            )),
            Err(error) => report.find(
                "analysis-failed",
                shown,
                format!("an entry cannot be read: {error}"),
            ),
        }
    }
    names.sort_by(|a, b| b.1.cmp(&a.1));
    for (path, name) in names {
        let child_rel = if rel.is_empty() {
            name
        } else {
            format!("{rel}/{name}")
        };
        stack.push((path, child_rel));
    }
}

/// The fixture generators, one per fixture version (`crates/maos-eval/fixtures/evidence-core-v*`). A version
/// whose `generate.py` is not a readable regular file is a `generator-missing` finding of its own; none at all is
/// one too.
fn generators(root: &Path, report: &mut Report) -> Vec<String> {
    let dir = root.join(FIXTURES_DIR);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) => {
            report.find(
                "generator-missing",
                FIXTURES_DIR,
                format!("cannot be listed: {error}"),
            );
            return Vec::new();
        }
    };
    let mut versions = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) => {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with(FIXTURE_PREFIX) {
                    versions.push(name);
                }
            }
            Err(error) => report.find(
                "analysis-failed",
                FIXTURES_DIR,
                format!("an entry cannot be read: {error}"),
            ),
        }
    }
    versions.sort();
    if versions.is_empty() {
        report.find(
            "generator-missing",
            format!("{FIXTURES_DIR}/{FIXTURE_PREFIX}*"),
            "no fixture version found, so shared source cannot be ruled out",
        );
    }
    let mut found = Vec::new();
    for name in versions {
        let shown = format!("{FIXTURES_DIR}/{name}/{GENERATOR}");
        match std::fs::symlink_metadata(root.join(&shown)) {
            Ok(meta) if meta.is_file() => found.push(shown),
            _ => report.find(
                "generator-missing",
                shown,
                "each fixture version needs a regular generate.py",
            ),
        }
    }
    found
}

fn analyse(root: &Path, request: &Request<'_>, report: &mut Report) {
    let body = match serde_json::to_vec(request) {
        Ok(body) => body,
        Err(error) => {
            report.find(
                "analysis-failed",
                GATE,
                format!("request not encodable: {error}"),
            );
            return;
        }
    };
    let spawned = Command::new("python3")
        .args(["-I", "-B", "-c", ANALYSIS])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => {
            report.find(
                "python-unavailable",
                GATE,
                format!("python3 cannot start ({error}); the verifier cannot be judged"),
            );
            return;
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        if let Err(error) = stdin.write_all(&body) {
            report.find(
                "analysis-failed",
                GATE,
                format!("python3 closed its input: {error}"),
            );
        }
    }
    let output = match child.wait_with_output() {
        Ok(output) => output,
        Err(error) => {
            report.find(
                "analysis-failed",
                GATE,
                format!("python3 did not finish: {error}"),
            );
            return;
        }
    };
    match serde_json::from_slice::<Reply>(&output.stdout) {
        Ok(reply) if output.status.success() => {
            for f in reply.findings {
                report.find(&f.rule, f.at, f.detail);
            }
        }
        _ => report.find(
            "analysis-failed",
            GATE,
            format!(
                "python3 exited {:?} without a usable answer: {}",
                output.status.code(),
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ),
    }
}

pub fn audit(root: &Path) -> Report {
    let mut report = Report::default();
    let verifier_path = root.join(VERIFIER);
    let verifier = match std::fs::symlink_metadata(&verifier_path) {
        Err(_) => {
            report.find(
                "verifier-missing",
                VERIFIER,
                "the standalone verifier does not exist",
            );
            None
        }
        Ok(meta) if !meta.is_file() => {
            report.find(
                "verifier-not-regular",
                VERIFIER,
                "must be a regular file, not a link or a directory",
            );
            None
        }
        Ok(_) => Some(VERIFIER),
    };
    let mut others = Vec::new();
    walk_directory(root, &mut report, &mut others);
    others.sort();
    let generators = generators(root, &mut report);
    analyse(
        root,
        &Request {
            verifier,
            others: &others,
            generators: &generators,
            allowed: ALLOWED_MODULES,
            producer: PRODUCER_PATTERNS,
            protocol: PROTOCOL_IDENTIFIERS,
        },
        &mut report,
    );
    report
}

pub fn run(root: &Path, json: bool) -> Result<(), String> {
    let report = audit(root);
    let passed = report.findings.is_empty();
    if json {
        println!(
            "{}",
            serde_json::json!({"gate": GATE, "passed": passed, "findings": report.findings})
        );
    } else {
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
