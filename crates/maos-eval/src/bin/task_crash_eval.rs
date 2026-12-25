//! `task_crash_eval` — grade or record a task crash run against the frozen fixture `task-crash-v1`.
//!
//! ```text
//! task_crash_eval --fixture DIR --results FILE [--mode baseline|grade] [--out FILE]
//!                 [--expect-tree-sha256 HEX] [--source-root DIR] [--evidence-dir DIR] [--only ID,ID]
//! task_crash_eval --fixture DIR --print-tree-digest
//! ```
//!
//! Exit 0: a baseline was recorded with no integrity fault, or a graded run passed. Exit 1: the report
//! carries a fatal finding. Exit 2: the command line, the fixture or the result file is unusable.
//! A baseline never prints a passing verdict. Grading needs `--expect-tree-sha256` (the register's
//! digest), `--source-root` (the checkout whose hooks the run claims to have reached) and `--evidence-dir`
//! (the files whose digests the result records).

use std::path::PathBuf;
use std::process::ExitCode;

use maos_eval::task_crash::evaluate::{evaluate, hooks_declared_in, Mode, Options};
use maos_eval::task_crash::{Fixture, Results};

const USAGE: &str = "usage: task_crash_eval --fixture DIR --results FILE [--mode baseline|grade] [--out FILE] \
[--expect-tree-sha256 HEX] [--source-root DIR] [--evidence-dir DIR] [--only ID,ID]\n       task_crash_eval --fixture DIR --print-tree-digest";

struct Args {
    fixture: PathBuf,
    results: Option<PathBuf>,
    mode: Mode,
    out: Option<PathBuf>,
    expect_tree: Option<String>,
    source_root: Option<PathBuf>,
    evidence_dir: Option<PathBuf>,
    only: Option<std::collections::BTreeSet<String>>,
    print_digest: bool,
}

fn parse(mut argv: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut fixture = None;
    let mut args = Args {
        fixture: PathBuf::new(),
        results: None,
        mode: Mode::Baseline,
        out: None,
        expect_tree: None,
        source_root: None,
        evidence_dir: None,
        only: None,
        print_digest: false,
    };
    while let Some(flag) = argv.next() {
        let mut value = |name: &str| argv.next().ok_or_else(|| format!("{name} needs a value"));
        match flag.as_str() {
            "--fixture" => fixture = Some(PathBuf::from(value("--fixture")?)),
            "--results" => args.results = Some(PathBuf::from(value("--results")?)),
            "--out" => args.out = Some(PathBuf::from(value("--out")?)),
            "--expect-tree-sha256" => args.expect_tree = Some(value("--expect-tree-sha256")?),
            "--source-root" => args.source_root = Some(PathBuf::from(value("--source-root")?)),
            "--only" => {
                args.only = Some(value("--only")?.split(',').map(str::to_owned).collect());
            }
            "--evidence-dir" => args.evidence_dir = Some(PathBuf::from(value("--evidence-dir")?)),
            "--mode" => {
                args.mode = match value("--mode")?.as_str() {
                    "baseline" => Mode::Baseline,
                    "grade" => Mode::Grade,
                    other => return Err(format!("--mode is baseline or grade, not {other:?}")),
                }
            }
            "--print-tree-digest" => args.print_digest = true,
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    args.fixture = fixture.ok_or("--fixture is required")?;
    if !args.print_digest && args.results.is_none() {
        return Err("--results is required".into());
    }
    Ok(args)
}

fn main() -> ExitCode {
    let args = match parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let fixture = match Fixture::load(&args.fixture) {
        Ok(fixture) => fixture,
        Err(e) => {
            eprintln!("the fixture is not the frozen set:\n{e}");
            return ExitCode::from(2);
        }
    };
    if args.print_digest {
        println!("{}", fixture.tree_sha256);
        return ExitCode::SUCCESS;
    }
    let Some(results_path) = &args.results else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let results = match Results::load(results_path) {
        Ok(results) => results,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let hooks_declared = match &args.source_root {
        Some(root) => match hooks_declared_in(root, &fixture) {
            Ok(set) => Some(set),
            Err(e) => {
                eprintln!("cannot scan {} for crash-point hooks: {e}", root.display());
                return ExitCode::from(2);
            }
        },
        None => None,
    };
    let options = Options {
        mode: args.mode,
        expect_tree_sha256: args.expect_tree,
        hooks_declared,
        evidence_dir: args.evidence_dir,
        only: args.only,
    };
    let report = evaluate(&fixture, &results, &options);
    let text = match serde_json::to_string_pretty(&report) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("cannot render the report: {e}");
            return ExitCode::from(2);
        }
    };
    match &args.out {
        Some(path) => {
            if let Err(e) = std::fs::write(path, format!("{text}\n")) {
                eprintln!("cannot write {}: {e}", path.display());
                return ExitCode::from(2);
            }
        }
        None => println!("{text}"),
    }
    eprintln!(
        "{}: {} finding(s), {} fatal",
        report.verdict, report.findings, report.fatal_findings
    );
    if report.ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
