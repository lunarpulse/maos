//! One Cedar for the whole workspace, held to `Cargo.lock` (crate checksums are the lock's job:
//! every gate builds with `--locked`), and the licence file.
//!
//! **Plants (one site each):**
//! - a second `cedar-policy-core` in `Cargo.lock` (leave `cedar-policy-symcc` on another Cedar)
//!   → red: `the_lock_holds_one_cedar_at_the_pinned_versions`.
//! - `crates/maos-pdp/Cargo.toml` back to `cedar-policy = "4"` → red:
//!   `every_workspace_cedar_dependency_is_pinned_exactly`.

use std::path::PathBuf;

const CEDAR: &str = "4.16.0";
const SYMCC: &str = "0.10.0";

fn workspace_file(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
}

/// `(name, version)` of every package in `Cargo.lock`.
fn lock_packages() -> Vec<(String, String)> {
    let text = std::fs::read_to_string(workspace_file("Cargo.lock")).expect("read Cargo.lock");
    text.split("[[package]]")
        .skip(1)
        .map(|block| {
            let field = |key: &str| {
                block
                    .lines()
                    .find_map(|line| line.strip_prefix(&format!("{key} = \"")))
                    .and_then(|rest| rest.strip_suffix('"'))
                    .map(str::to_owned)
                    .expect("package field")
            };
            (field("name"), field("version"))
        })
        .collect()
}

#[test]
fn the_lock_holds_one_cedar_at_the_pinned_versions() {
    let packages = lock_packages();
    let mut cedar: Vec<String> = packages
        .iter()
        .filter(|(name, _)| name.starts_with("cedar-policy"))
        .map(|(name, version)| format!("{name} {version}"))
        .collect();
    cedar.sort();
    let mut expected = vec![
        format!("cedar-policy {CEDAR}"),
        format!("cedar-policy-core {CEDAR}"),
        format!("cedar-policy-formatter {CEDAR}"),
        format!("cedar-policy-symcc {SYMCC}"),
    ];
    expected.sort();
    assert_eq!(
        cedar, expected,
        "the lock holds Cedar packages beyond the pins"
    );
    assert!(
        packages.iter().all(|(name, _)| !name.starts_with("cvc5")),
        "a cvc5 crate is in the lock: the solver is an executable, never a binding"
    );
}

#[test]
fn every_workspace_cedar_dependency_is_pinned_exactly() {
    let want = format!("cedar-policy = \"={CEDAR}\"");
    for manifest in [
        "crates/maos-pdp/Cargo.toml",
        "crates/maos-policy-check/Cargo.toml",
    ] {
        let text = std::fs::read_to_string(workspace_file(manifest)).expect("read manifest");
        assert!(text.contains(&want), "{manifest} must carry `{want}`");
    }
    let tool = std::fs::read_to_string(workspace_file("crates/maos-policy-check/Cargo.toml"))
        .expect("read manifest");
    assert!(tool.contains(&format!("cedar-policy-symcc = \"={SYMCC}\"")));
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
        CEDAR,
        SYMCC,
    ] {
        assert!(
            licences.contains(needle),
            "THIRD-PARTY.md does not mention `{needle}`"
        );
    }
}
