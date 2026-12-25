//! The pins hold against `Cargo.lock`: one Cedar, the pinned checksums, no cvc5 crate, and
//! neither the analyser nor this tool anywhere in the Host binary's lock closure.
//!
//! **Plants (one site each):**
//! - a second `cedar-policy-core` in `Cargo.lock` (leave `cedar-policy-symcc` on another Cedar)
//!   → red: `the_lock_holds_one_cedar_at_the_pinned_version_and_checksums`.
//! - add `cedar-policy-symcc` to `crates/maos-pdp/Cargo.toml` and lock it → red:
//!   `neither_the_analyser_nor_the_tool_is_in_the_host_closure`.
//! - change one hex digit of a checksum in `pins.json` → red: the first test.

use std::collections::BTreeSet;
use std::path::PathBuf;

use maos_policy_check::pins::pins;

struct Package {
    name: String,
    version: String,
    checksum: Option<String>,
    dependencies: Vec<String>,
}

fn workspace_file(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
}

fn lock_packages() -> Vec<Package> {
    let text = std::fs::read_to_string(workspace_file("Cargo.lock")).expect("read Cargo.lock");
    let mut packages = Vec::new();
    for block in text.split("[[package]]").skip(1) {
        let field = |key: &str| {
            block
                .lines()
                .find_map(|line| line.strip_prefix(&format!("{key} = \"")))
                .and_then(|rest| rest.strip_suffix('"'))
                .map(str::to_owned)
        };
        let mut dependencies = Vec::new();
        if let Some(rest) = block.split("dependencies = [").nth(1) {
            let list = rest.split(']').next().unwrap_or_default();
            for line in list.lines() {
                let entry = line.trim().trim_end_matches(',').trim_matches('"');
                // `name` or `name 1.2.3`: the name is all the closure needs.
                if let Some(name) = entry.split_whitespace().next() {
                    dependencies.push(name.to_owned());
                }
            }
        }
        packages.push(Package {
            name: field("name").expect("package name"),
            version: field("version").expect("package version"),
            checksum: field("checksum"),
            dependencies,
        });
    }
    packages
}

#[test]
fn the_lock_holds_one_cedar_at_the_pinned_version_and_checksums() {
    let pins = pins().expect("pins");
    let packages = lock_packages();
    for (name, pin) in &pins.cedar.crates {
        let found: Vec<&Package> = packages.iter().filter(|p| &p.name == name).collect();
        assert_eq!(
            found.len(),
            1,
            "`{name}` must appear once in Cargo.lock, found {}",
            found.len()
        );
        assert_eq!(found[0].version, pin.version, "{name}");
        assert_eq!(
            found[0].checksum.as_deref(),
            Some(pin.sha256.as_str()),
            "{name} checksum"
        );
    }
    // One Cedar for everything: no other cedar-policy package at any version.
    let cedar: Vec<String> = packages
        .iter()
        .filter(|p| p.name.starts_with("cedar-policy"))
        .map(|p| format!("{} {}", p.name, p.version))
        .collect();
    let mut expected: Vec<String> = pins
        .cedar
        .crates
        .iter()
        .map(|(name, pin)| format!("{name} {}", pin.version))
        .collect();
    expected.sort();
    let mut cedar_sorted = cedar;
    cedar_sorted.sort();
    assert_eq!(
        cedar_sorted, expected,
        "the lock holds Cedar packages beyond the pins"
    );
    assert!(
        packages.iter().all(|p| !p.name.starts_with("cvc5")),
        "a cvc5 crate is in the lock: the solver is an executable, never a binding"
    );
}

#[test]
fn every_workspace_cedar_dependency_is_the_pinned_version() {
    let pins = pins().expect("pins");
    let want = format!("cedar-policy = \"={}\"", pins.cedar.workspace_version);
    let pdp = std::fs::read_to_string(workspace_file("crates/maos-pdp/Cargo.toml")).expect("read");
    assert!(pdp.contains(&want), "maos-pdp must carry `{want}`");
    let tool = std::fs::read_to_string(workspace_file("crates/maos-policy-check/Cargo.toml"))
        .expect("read");
    assert!(
        tool.contains(&want),
        "maos-policy-check must carry `{want}`"
    );
    assert!(tool.contains("cedar-policy-symcc = \"=0.10.0\""));
}

#[test]
fn neither_the_analyser_nor_the_tool_is_in_the_host_closure() {
    let packages = lock_packages();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut stack = vec!["maos-bin".to_owned()];
    while let Some(name) = stack.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        // Every version of a name is followed: an over-approximation, so a pass is a real absence.
        for package in packages.iter().filter(|p| p.name == name) {
            stack.extend(package.dependencies.iter().cloned());
        }
    }
    assert!(
        seen.contains("maos-pdp"),
        "the walk reaches the evaluator ({} crates)",
        seen.len()
    );
    assert!(seen.contains("cedar-policy"));
    for forbidden in ["cedar-policy-symcc", "maos-policy-check"] {
        assert!(
            !seen.contains(forbidden),
            "`{forbidden}` is in the Host binary's lock closure"
        );
    }
    assert!(seen.iter().all(|name| !name.starts_with("cvc5")));
}

#[test]
fn the_licence_file_names_every_pinned_component() {
    let licences =
        std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("THIRD-PARTY.md"))
            .expect("THIRD-PARTY.md");
    for needle in [
        "cedar-policy-symcc",
        "Apache-2.0",
        "cvc5",
        "BSD",
        "LGPL-3.0",
        "1.3.1",
        "0.10.0",
    ] {
        assert!(
            licences.contains(needle),
            "THIRD-PARTY.md does not mention `{needle}`"
        );
    }
}
