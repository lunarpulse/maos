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

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Directory of the workspace package named `name`, found from the manifests on disk.
fn package_dir(name: &str) -> Option<PathBuf> {
    let mut stack = vec![repo_root()];
    while let Some(dir) = stack.pop() {
        let manifest = dir.join("Cargo.toml");
        if let Ok(text) = std::fs::read_to_string(&manifest) {
            let package = text
                .split("[package]")
                .nth(1)
                .and_then(|rest| rest.lines().find(|l| l.trim_start().starts_with("name")));
            if package.is_some_and(|l| l.split('"').nth(1) == Some(name)) {
                return Some(dir);
            }
        }
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            let path = entry.path();
            let skip = path.file_name().is_some_and(|n| {
                matches!(
                    n.to_str(),
                    Some("target" | ".git" | "_bmad-output" | "node_modules" | "tests" | "src")
                ) || n.to_string_lossy().starts_with('.')
            });
            if path.is_dir() && !skip {
                stack.push(path);
            }
        }
    }
    None
}

/// Does `package` own an integration test target `target` (a tests/ source or a [[test]] entry)?
fn target_exists(package: &str, target: &str) -> bool {
    let Some(dir) = package_dir(package) else {
        return false;
    };
    dir.join("tests").join(format!("{target}.rs")).is_file()
        || dir.join("tests").join(target).join("main.rs").is_file()
        || std::fs::read_to_string(dir.join("Cargo.toml"))
            .is_ok_and(|m| m.contains(&format!("name = \"{target}\"")) && m.contains("[[test]]"))
}

/// The one required target absent from the tree, allowed ONLY while the contract carries its
/// explicit red record (known-reds entry 3).
const ABSENT_RED: (&str, &str) = ("researcher", "distill_live_baseline_28_3");

fn unresolved(selections: &BTreeSet<Selection>, doc: &str) -> Vec<String> {
    let red_recorded = entries(doc).get(2).is_some_and(|entry| {
        entry.contains(ABSENT_RED.1)
            && entry.contains("no test target named")
            && entry.contains("red row, never a pass or a skip")
    });
    let mut out = Vec::new();
    for selection in selections {
        let (package, target) = match selection {
            Selection::Package(p) => (p.as_str(), None),
            Selection::Target(p, t) => (p.as_str(), Some(t.as_str())),
            _ => continue,
        };
        if package_dir(package).is_none() {
            out.push(format!("package `{package}` is not in the workspace"));
        } else if let Some(target) = target {
            let absent_ok = (package, target) == ABSENT_RED && red_recorded;
            if !target_exists(package, target) && !absent_ok {
                out.push(format!("{package} has no test target `{target}`"));
            }
        }
    }
    out
}

/// The numbered entries of the known-reds section, each with its own text.
fn entries(doc: &str) -> Vec<String> {
    let section = doc
        .split_once("### Known environment-bound reds")
        .expect("the known-reds section is published")
        .1
        .split("\n## ")
        .next()
        .unwrap();
    let mut out: Vec<String> = Vec::new();
    for line in section.lines() {
        let numbered = line
            .split_once(". ")
            .is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
        if numbered {
            out.push(String::new());
        }
        if line.starts_with("For every rerun") {
            break;
        }
        if let Some(last) = out.last_mut() {
            last.push_str(line);
            last.push('\n');
        }
    }
    out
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
    let gone = unresolved(&found, &contract());
    assert!(
        gone.is_empty(),
        "selections that do not resolve to a Cargo target: {gone:?}"
    );
}

#[test]
fn a_renamed_cargo_target_or_a_deleted_red_record_is_caught() {
    let doc = contract();
    let (found, _) = parse(&block_lines(&doc));
    let renamed: BTreeSet<Selection> = found
        .iter()
        .map(|s| match s {
            Selection::Target(p, t) if t == "journey_fleet" => {
                Selection::Target(p.clone(), "journey_fleet_renamed".into())
            }
            other => other.clone(),
        })
        .collect();
    assert_eq!(
        unresolved(&renamed, &doc),
        vec!["maos-journey-test has no test target `journey_fleet_renamed`".to_string()]
    );
    // Without its red record the absent Researcher target is unresolved too.
    let without_record = doc.replace("red row, never a pass or a skip", "row");
    assert_eq!(
        unresolved(&found, &without_record),
        vec!["researcher has no test target `distill_live_baseline_28_3`".to_string()]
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
fn each_known_red_is_documented_by_identity_signature_and_disposition() {
    let doc = contract();
    let entries = entries(&doc);
    assert_eq!(entries.len(), 3, "three known-red entries: {entries:?}");
    let spawned =
        std::fs::read_to_string(repo_root().join("crates/maos-bin/tests/spawned_scope_17_3c.rs"))
            .unwrap();
    let signed = std::fs::read_to_string(
        repo_root().join("crates/maos-bin/tests/wasm_skill_authoring_20_8/signed.rs"),
    )
    .unwrap();
    let spawned_names = [
        "admitted_t2_echo_enforces_exact_live_caps_in_delegated_mode",
        "fast_t2_crash_then_restart_orders_one_downgrade_after_crash",
        "memory_only_t2_live_child_has_exact_rlimits_and_mode_truthful_journal",
        "resource_downgrade_append_panic_follows_live_child_observer_installation",
        "resource_downgrade_memory_only_is_persisted_for_each_fast_t2_restart",
        "resource_downgrade_no_resource_or_fd_only_t2_spawn_emits_no_row",
        "resource_downgrade_strict_cpu_pid_and_failed_t2_spawns_emit_no_row",
    ];
    for name in spawned_names {
        assert!(
            spawned.contains(&format!("fn {name}(")),
            "{name} is not a test in spawned_scope_17_3c"
        );
        assert!(entries[0].contains(name), "entry 1 must name `{name}`");
    }
    for needle in [
        "spawned_scope_17_3c",
        "MAOS_17_2_CGROUP_MODE is required",
        "exercises only the undelegated branches",
        "run_cgroup_ceiling_17_2.py run --mode delegated",
        "Rerun trigger",
    ] {
        assert!(entries[0].contains(needle), "entry 1 lacks `{needle}`");
    }
    let wasm = "installed_signed_manifest_journals_verified_publisher_and_rejects_tamper";
    assert!(signed.contains(&format!("fn {wasm}(")));
    for needle in [
        "wasm_skill_authoring_20_8",
        wasm,
        "declared CPU or PID cap requires a writable delegated cgroup",
        "delegated runner",
        "Rerun",
        "not** this environmental red",
    ] {
        assert!(entries[1].contains(needle), "entry 2 lacks `{needle}`");
    }
    for needle in [
        "researcher",
        ABSENT_RED.1,
        "no test target named",
        "red row, never a pass or a skip",
        "Rerun trigger",
    ] {
        assert!(entries[2].contains(needle), "entry 3 lacks `{needle}`");
    }
    assert!(doc.contains("first causal failure"));
}
