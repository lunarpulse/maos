//! Story 29.4 — the standing local verification set published in `docs/testing/proof-contract.md`.
//!
//! The test reads the tracked contract's runnable block (it never invokes Cargo) and compares
//! its *executable* selections — full package, target, verb, arguments and scope — against the
//! required E24–E28 inventory. Commentary, a package-only stand-in for a named target, an extra
//! flag (`--ignored`, `--allow-skip`, a filter) or a non-replay inference mode is not the
//! required selection and is reported by name.
//!
//! # Plant
//! Delete the `cargo test --locked --offline -p maos-journey-test` line from the block (leave
//! `journey_fleet`): `the_published_block_selects_every_required_target` must fail naming
//! `maos-journey-test (whole package)`. Restore by hash.

use std::collections::BTreeSet;
use std::path::PathBuf;

const HEADING: &str = "## Standing local verification set";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Selection {
    /// `cargo test --locked --offline -p PACKAGE` (package-wide).
    Package(String),
    /// `cargo test --locked --offline -p PACKAGE --test TARGET`.
    Target(String, String),
    /// `maos verify --offline` (no `--allow-skip`).
    VerifyOffline,
    /// `MAOS_INFERENCE_MODE=replay maos eval VERB --class CLASS`.
    EvalReplay(String, String),
}

impl Selection {
    fn describe(&self) -> String {
        match self {
            Self::Package(p) => format!("{p} (whole package)"),
            Self::Target(p, t) => format!("{p} / {t}"),
            Self::VerifyOffline => "maos verify --offline".into(),
            Self::EvalReplay(v, c) => {
                format!("MAOS_INFERENCE_MODE=replay maos eval {v} --class {c}")
            }
        }
    }
}

fn required() -> BTreeSet<Selection> {
    let package = |p: &str| Selection::Package(p.into());
    let target = |p: &str, t: &str| Selection::Target(p.into(), t.into());
    let eval = |v: &str, c: &str| Selection::EvalReplay(v.into(), c.into());
    [
        package("maos-journey-test"),
        target("maos-bin", "operator_plane_24"),
        target("maos-bin", "verify_25_1"),
        target("maos-bin", "control_map_25"),
        Selection::VerifyOffline,
        target("maos-journey-test", "journey_fleet"),
        target("maos-bin", "manifest_model_pin_s1"),
        target("maos-providers", "usage_s2"),
        target("xtask", "spirit_eval_protocol_28_1"),
        target("butler", "halt_live_baseline_28_2"),
        target("researcher", "distill_live_baseline_28_3"),
        target("orchestrator", "ambiguity_baseline_28_4"),
        target("maos-spirit-hello", "intro_baseline_28_4"),
        target("mira", "signal_baseline_28_4"),
        target("nash", "phrasing_baseline_28_4"),
        eval("halt", "butler"),
        eval("distill", "researcher"),
        eval("halt", "orchestrator"),
        eval("intro", "hello-spirit"),
        eval("extract", "mira"),
        eval("phrase", "nash"),
    ]
    .into_iter()
    .collect()
}

fn contract() -> String {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/testing/proof-contract.md");
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// The lines of the first fenced `sh` block under the standing-set heading.
fn block_lines(doc: &str) -> Vec<String> {
    let after = doc
        .split_once(HEADING)
        .unwrap_or_else(|| panic!("proof contract lacks the `{HEADING}` section"))
        .1;
    let section = after.split("\n## ").next().unwrap();
    let body = section
        .split_once("```sh\n")
        .expect("the standing set has a fenced sh block")
        .1;
    body.split_once("\n```")
        .expect("the sh block is closed")
        .0
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Parse the executable lines; commentary and blank lines are not selections. Returns the
/// recognised selections and every executable line that is not an allowed selection shape.
fn parse(lines: &[String]) -> (BTreeSet<Selection>, Vec<String>) {
    let (mut found, mut rejected) = (BTreeSet::new(), Vec::new());
    for line in lines {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let selection = match tokens.as_slice() {
            ["cargo", "test", "--locked", "--offline", "-p", package] => {
                Some(Selection::Package((*package).into()))
            }
            ["cargo", "test", "--locked", "--offline", "-p", package, "--test", target] => {
                Some(Selection::Target((*package).into(), (*target).into()))
            }
            ["maos", "verify", "--offline"] => Some(Selection::VerifyOffline),
            ["MAOS_INFERENCE_MODE=replay", "maos", "eval", verb, "--class", class] => {
                Some(Selection::EvalReplay((*verb).into(), (*class).into()))
            }
            _ => None,
        };
        match selection {
            Some(selection) => {
                found.insert(selection);
            }
            None => rejected.push(line.to_owned()),
        }
    }
    (found, rejected)
}

fn missing(lines: &[String]) -> Vec<String> {
    let (found, _) = parse(lines);
    required()
        .difference(&found)
        .map(Selection::describe)
        .collect()
}

#[test]
fn the_published_block_selects_every_required_target() {
    let lines = block_lines(&contract());
    let (found, rejected) = parse(&lines);
    assert!(
        rejected.is_empty(),
        "executable lines that are not an allowed offline selection (filter, --ignored, \
         --allow-skip, live mode, ...): {rejected:?}"
    );
    let gone = missing(&lines);
    assert!(
        gone.is_empty(),
        "the standing set omits required selections: {gone:?}"
    );
    assert_eq!(
        found.len(),
        required().len(),
        "no unrequired selection rides along"
    );
}

#[test]
fn a_missing_a_filtered_or_a_live_selection_is_not_its_offline_counterpart() {
    let lines = block_lines(&contract());
    // Delete the package-wide journey command, leaving journey_fleet.
    let without_package: Vec<String> = lines
        .iter()
        .filter(|l| l.trim() != "cargo test --locked --offline -p maos-journey-test")
        .cloned()
        .collect();
    assert_eq!(
        missing(&without_package),
        vec!["maos-journey-test (whole package)".to_string()]
    );
    // A commented command is not a selection.
    let commented: Vec<String> = lines
        .iter()
        .map(|l| {
            if l.trim() == "maos verify --offline" {
                format!("# {l}")
            } else {
                l.clone()
            }
        })
        .collect();
    assert_eq!(
        missing(&commented),
        vec!["maos verify --offline".to_string()]
    );
    // A filtered package or an allow-skip verify is rejected and does not satisfy the requirement.
    let swapped: Vec<String> = lines
        .iter()
        .map(|l| match l.trim() {
            "cargo test --locked --offline -p maos-journey-test" => {
                "cargo test --locked --offline -p maos-journey-test journey_fleet".into()
            }
            "maos verify --offline" => "maos verify --offline --allow-skip".into(),
            "MAOS_INFERENCE_MODE=replay maos eval phrase --class nash" => {
                "MAOS_INFERENCE_MODE=live maos eval phrase --class nash".into()
            }
            _ => l.clone(),
        })
        .collect();
    let (_, rejected) = parse(&swapped);
    assert_eq!(rejected.len(), 3, "{rejected:?}");
    let gone = missing(&swapped);
    assert_eq!(gone.len(), 3, "{gone:?}");
}

#[test]
fn both_environment_bound_reds_are_documented_by_signature_and_host_requirement() {
    let doc = contract();
    let section = doc
        .split_once("### Known environment-bound reds")
        .expect("the known-reds section is published")
        .1
        .split("\n## ")
        .next()
        .unwrap();
    for needle in [
        "spawned_scope_17_3c",
        "MAOS_17_2_CGROUP_MODE is required",
        "exercises only the undelegated branches",
        "run_cgroup_ceiling_17_2.py run --mode delegated",
        "wasm_skill_authoring_20_8",
        "signed::installed_signed_manifest_journals_verified_publisher_and_rejects_tamper",
        "declared CPU or PID cap requires a writable delegated cgroup",
        "Rerun trigger",
        "first causal failure",
    ] {
        assert!(
            section.contains(needle),
            "known-reds section lacks `{needle}`"
        );
    }
}
