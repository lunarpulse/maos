//! Story 29.4 — the standing local verification set published in `docs/testing/proof-contract.md`.
//!
//! The test reads the tracked contract's runnable block (it never invokes Cargo) and compares
//! its *executable* selections — full package, target, verb, arguments and scope — against the
//! required E24–E28 and E35 inventory. Commentary, a package-only stand-in for a named target, an extra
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
    /// `cargo check --locked --offline -p PACKAGE --bin BIN --no-default-features --features F`
    /// (the named compile control; the exact feature string is part of the selection).
    Check(String, String, String),
    /// `[env -u CI] cargo test --locked --offline -p PACKAGE --no-default-features --features F
    /// --test TARGET` (a posture run under an explicit feature profile).
    TargetFeatures(String, String, String),
    /// `cargo run --locked --offline -p xtask -- GATE` (a source gate; story 35.10, D-35.10-10 A).
    Xtask(String),
}

impl Selection {
    fn describe(&self) -> String {
        match self {
            Self::Package(p) => format!("{p} (whole package)"),
            Self::Target(p, t) => format!("{p} / {t}"),
            Self::VerifyOffline => "maos verify --offline".into(),
            Self::Check(p, b, f) => {
                format!("cargo check {p} --bin {b} --no-default-features --features {f}")
            }
            Self::TargetFeatures(p, t, f) => {
                format!("{p} / {t} under --no-default-features --features {f}")
            }
            Self::EvalReplay(v, c) => {
                format!("MAOS_INFERENCE_MODE=replay maos eval {v} --class {c}")
            }
            Self::Xtask(gate) => format!("cargo xtask {gate}"),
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
        // Story 29.6: the air-gap compile control and both posture profiles.
        Selection::Check("maos-bin".into(), "maos".into(), "air-gap".into()),
        target("maos-bin", "airgap_posture_23_6"),
        Selection::TargetFeatures(
            "maos-bin".into(),
            "airgap_posture_23_6".into(),
            "network,wasm-host".into(),
        ),
        // Story 35.10 (D-35.10-10 A): the E35 exit journey, each closed hole's witness target, the
        // async TLS driver, and the two table-to-code gates.
        target("maos-journey-test", "claims_hold_35"),
        target("maos-bin", "outbound_streams_35_3"),
        target("maos-bin", "remote_door_35_9"),
        target("maos-bin", "egress_budget_35_5"),
        target("maos-bin", "wasm_form_residuals_22_9"),
        target("maos-bin", "launch_parity_35_7"),
        target("maos-bin", "tls_async_35_10"),
        Selection::Xtask("check-failure-modes".into()),
        Selection::Xtask("check-outbound-sites".into()),
        Selection::Xtask("check-fixture-frozen".into()),
        Selection::Xtask("check-log-openers".into()),
        Selection::Xtask("check-verifier-independence".into()),
    ]
    .into_iter()
    .collect()
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The directories a workspace `members`/`exclude` entry names: an exact path, or a pattern
/// whose only wildcard is a whole final path segment (`dir/*`). Anything else is refused rather
/// than guessed.
fn expand_member(pattern: &str) -> Vec<PathBuf> {
    match pattern.strip_suffix("/*") {
        Some(parent) => {
            assert!(
                !parent.contains('*'),
                "unsupported workspace member glob `{pattern}`"
            );
            let mut dirs: Vec<PathBuf> = std::fs::read_dir(repo_root().join(parent))
                .map(|read| {
                    read.flatten()
                        .map(|e| e.path())
                        .filter(|p| p.is_dir())
                        .collect()
                })
                .unwrap_or_default();
            dirs.sort();
            dirs
        }
        None => {
            assert!(
                !pattern.contains('*'),
                "unsupported workspace member glob `{pattern}`"
            );
            vec![repo_root().join(pattern)]
        }
    }
}

fn manifest(dir: &std::path::Path) -> Option<toml::Value> {
    toml::from_str(&std::fs::read_to_string(dir.join("Cargo.toml")).ok()?).ok()
}

/// Workspace members (manifest `[workspace] members` minus `exclude`) as `(name, dir, manifest)`.
fn members() -> Vec<(String, PathBuf, toml::Value)> {
    let root = manifest(&repo_root()).expect("workspace manifest parses");
    let workspace = root.get("workspace").expect("a [workspace] table");
    let list = |key: &str| -> Vec<String> {
        workspace
            .get(key)
            .and_then(toml::Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    };
    let excluded: Vec<PathBuf> = list("exclude")
        .iter()
        .flat_map(|e| expand_member(e))
        .collect();
    let mut out = Vec::new();
    for pattern in list("members") {
        for dir in expand_member(&pattern) {
            if excluded.contains(&dir) {
                continue;
            }
            let Some(manifest) = manifest(&dir) else {
                continue;
            };
            if let Some(name) = manifest
                .get("package")
                .and_then(|p| p.get("name"))
                .and_then(toml::Value::as_str)
            {
                out.push((name.to_owned(), dir, manifest));
            }
        }
    }
    out
}

fn package_dir(name: &str) -> Option<PathBuf> {
    members()
        .into_iter()
        .find(|(n, _, _)| n == name)
        .map(|(_, dir, _)| dir)
}

/// Does workspace member `package` own the integration test target `target`, read from its TOML
/// without invoking Cargo? Only an explicit `[[test]]` name qualifies, or (unless the package sets
/// `autotests = false`) an auto-discovered `tests/<name>.rs` / `tests/<name>/main.rs` that no
/// differently named explicit `[[test]]` has taken over. A `[[bin]]` never qualifies.
fn target_exists(package: &str, target: &str) -> bool {
    members()
        .into_iter()
        .find(|(n, _, _)| n == package)
        .is_some_and(|(_, dir, manifest)| resolves(&dir, &manifest, target))
}

fn resolves(dir: &std::path::Path, manifest: &toml::Value, target: &str) -> bool {
    let autotests = manifest
        .get("package")
        .and_then(|p| p.get("autotests"))
        .and_then(toml::Value::as_bool)
        .unwrap_or(true);
    let explicit: Vec<(String, PathBuf)> = manifest
        .get("test")
        .and_then(toml::Value::as_array)
        .map(|tests| {
            tests
                .iter()
                .filter_map(|t| {
                    let name = t.get("name")?.as_str()?.to_owned();
                    let path = match t.get("path").and_then(toml::Value::as_str) {
                        Some(path) => dir.join(path),
                        None => {
                            let flat = dir.join("tests").join(format!("{name}.rs"));
                            if flat.is_file() {
                                flat
                            } else {
                                dir.join("tests").join(&name).join("main.rs")
                            }
                        }
                    };
                    Some((name, path))
                })
                .collect()
        })
        .unwrap_or_default();
    if let Some((_, path)) = explicit.iter().find(|(n, _)| n == target) {
        return path.is_file();
    }
    if !autotests {
        return false;
    }
    let candidates = [
        dir.join("tests").join(format!("{target}.rs")),
        dir.join("tests").join(target).join("main.rs"),
    ];
    candidates
        .iter()
        .find(|c| c.is_file())
        .is_some_and(|file| !explicit.iter().any(|(_, path)| path == file))
}

/// Every comma-separated feature of `features` that `package` does not declare.
fn missing_features(package: &str, features: &str) -> Vec<String> {
    let declared: Vec<String> = members()
        .into_iter()
        .find(|(n, _, _)| n == package)
        .and_then(|(_, _, m)| m.get("features").and_then(toml::Value::as_table).cloned())
        .map(|t| t.keys().cloned().collect())
        .unwrap_or_default();
    features
        .split(',')
        .filter(|f| !declared.iter().any(|d| d == f))
        .map(|f| format!("{package} declares no feature `{f}`"))
        .collect()
}

fn has_bin(package: &str, bin: &str) -> bool {
    members()
        .into_iter()
        .find(|(n, _, _)| n == package)
        .and_then(|(_, _, m)| m.get("bin").and_then(toml::Value::as_array).cloned())
        .is_some_and(|bins| {
            bins.iter()
                .any(|b| b.get("name").and_then(toml::Value::as_str) == Some(bin))
        })
}

fn unresolved(selections: &BTreeSet<Selection>, _doc: &str) -> Vec<String> {
    let mut out = Vec::new();
    for selection in selections {
        let (package, target) = match selection {
            Selection::Package(p) => (p.as_str(), None),
            Selection::Xtask(gate) => {
                let main = std::fs::read_to_string(repo_root().join("xtask/src/main.rs"))
                    .unwrap_or_default();
                if !main.contains(&format!("name = \"{gate}\"")) {
                    out.push(format!("xtask has no subcommand `{gate}`"));
                }
                continue;
            }
            Selection::Target(p, t) => (p.as_str(), Some(t.as_str())),
            Selection::TargetFeatures(p, t, f) => {
                out.extend(missing_features(p, f));
                (p.as_str(), Some(t.as_str()))
            }
            Selection::Check(p, bin, f) => {
                out.extend(missing_features(p, f));
                if !has_bin(p, bin) {
                    out.push(format!("{p} has no [[bin]] `{bin}`"));
                }
                continue;
            }
            _ => continue,
        };
        if package_dir(package).is_none() {
            out.push(format!("package `{package}` is not in the workspace"));
        } else if let Some(target) = target {
            if !target_exists(package, target) {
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
        let mut tokens: Vec<&str> = line.split_whitespace().collect();
        // `env -u CI` only clears the hosted-CI marker; it does not change the selection.
        if tokens.starts_with(&["env", "-u", "CI"]) {
            tokens.drain(..3);
        }
        let selection = match tokens.as_slice() {
            ["cargo", "check", "--locked", "--offline", "-p", package, "--bin", bin, "--no-default-features", "--features", features] => {
                Some(Selection::Check(
                    (*package).into(),
                    (*bin).into(),
                    (*features).into(),
                ))
            }
            ["cargo", "test", "--locked", "--offline", "-p", package, "--no-default-features", "--features", features, "--test", target] => {
                Some(Selection::TargetFeatures(
                    (*package).into(),
                    (*target).into(),
                    (*features).into(),
                ))
            }
            ["cargo", "test", "--locked", "--offline", "-p", package] => {
                Some(Selection::Package((*package).into()))
            }
            ["cargo", "test", "--locked", "--offline", "-p", package, "--test", target] => {
                Some(Selection::Target((*package).into(), (*target).into()))
            }
            ["cargo", "run", "--locked", "--offline", "-p", "xtask", "--", gate]
                if gate.starts_with("check-") =>
            {
                Some(Selection::Xtask((*gate).into()))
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
    // Cargo-manifest controls (synthetic manifests are not needed: the real members must resolve
    // targets by explicit `[[test]]` name or auto-discovery only, never a `[[bin]]`).
    assert!(target_exists("maos-bin", "residual_closure_29"));
    assert!(
        !target_exists("maos-bin", "maos"),
        "a [[bin]] is never a test target"
    );
    assert!(
        package_dir("templates").is_none(),
        "excluded non-members are not packages"
    );
    // Every required target resolves now (the Researcher live baseline landed): there is no
    // absent-target allowance, so a renamed Researcher target is unresolved like any other.
    let researcher: BTreeSet<Selection> = found
        .iter()
        .map(|s| match s {
            Selection::Target(p, t) if t == "distill_live_baseline_28_3" => {
                Selection::Target(p.clone(), "distill_live_baseline_renamed".into())
            }
            other => other.clone(),
        })
        .collect();
    assert_eq!(
        unresolved(&researcher, &doc),
        vec!["researcher has no test target `distill_live_baseline_renamed`".to_string()]
    );
    assert!(target_exists("researcher", "distill_live_baseline_28_3"));
    // A documented red keeps its record: its cargo target exists, and deleting the record drops
    // the entry count (caught by the identity test below).
    assert!(target_exists("maos-bin", "spawned_scope_17_3c"));
    assert!(target_exists("maos-bin", "wasm_skill_authoring_20_8"));
    let without_record = doc.replacen(
        "2. **`maos-bin` / `wasm_skill_authoring_20_8`",
        "- **gone",
        1,
    );
    assert_ne!(without_record, doc);
    assert_eq!(
        entries(&without_record).len(),
        1,
        "a deleted red record is counted"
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
    assert_eq!(entries.len(), 2, "two known-red entries: {entries:?}");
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
    assert!(doc.contains("first causal failure"));
}

#[test]
fn target_resolution_follows_the_manifest_target_tables_not_loose_name_matches() {
    let dir = std::env::temp_dir().join(format!("residual-29-4-{}", std::process::id()));
    let tests = dir.join("tests");
    std::fs::create_dir_all(&tests).unwrap();
    std::fs::write(tests.join("old_name.rs"), "").unwrap();
    std::fs::write(tests.join("auto_one.rs"), "").unwrap();
    let parse = |text: &str| -> toml::Value { toml::from_str(text).unwrap() };
    // autotests = false: the old file is not a target; only the explicit [[test]] name is.
    let renamed = parse(
        "[package]\nname = \"p\"\nautotests = false\n[[test]]\nname = \"new_name\"\npath = \"tests/old_name.rs\"\n",
    );
    assert!(!resolves(&dir, &renamed, "old_name"));
    assert!(resolves(&dir, &renamed, "new_name"));
    assert!(!resolves(&dir, &renamed, "auto_one"));
    // autotests on (default): an auto file resolves, but not once another explicit target owns its path.
    let auto = parse(
        "[package]\nname = \"p\"\n[[test]]\nname = \"new_name\"\npath = \"tests/old_name.rs\"\n",
    );
    assert!(resolves(&dir, &auto, "auto_one"));
    assert!(!resolves(&dir, &auto, "old_name"));
    // A [[bin]] with the name never satisfies a --test selection, even beside an unrelated [[test]].
    let bin = parse(
        "[package]\nname = \"p\"\nautotests = false\n[[bin]]\nname = \"ghost\"\npath = \"src/main.rs\"\n[[test]]\nname = \"other\"\npath = \"tests/auto_one.rs\"\n",
    );
    assert!(!resolves(&dir, &bin, "ghost"));
    assert!(resolves(&dir, &bin, "other"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_air_gap_rows_require_their_exact_feature_profile() {
    let lines = block_lines(&contract());
    let mutate = |from: &str, to: &str| -> Vec<String> {
        lines.iter().map(|l| l.replace(from, to)).collect()
    };
    // Posture run on `air-gap` alone (Cargo would report zero tests passed): not the selection.
    let air_gap_only = mutate("--features network,wasm-host", "--features air-gap");
    assert_eq!(
        missing(&air_gap_only),
        vec!["maos-bin / airgap_posture_23_6 under --no-default-features --features network,wasm-host".to_string()]
    );
    // A renamed compile-control feature is a different selection and does not resolve.
    let renamed = mutate("--features air-gap", "--features air-gapped");
    assert_eq!(missing(&renamed).len(), 1, "{:?}", missing(&renamed));
    let (found, _) = parse(&renamed);
    assert!(unresolved(&found, &contract())
        .iter()
        .any(|m| m.contains("declares no feature `air-gapped`")),);
    // Dropping the control row is named.
    let dropped: Vec<String> = lines
        .iter()
        .filter(|l| !l.starts_with("cargo check "))
        .cloned()
        .collect();
    assert_eq!(missing(&dropped).len(), 1);
}
