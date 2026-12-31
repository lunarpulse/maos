//! Story 39.5 — nothing that can resolve a halt, revoke or change a budget is in the crate's dependency closure.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

/// `name -> names it depends on`, from the workspace lock file.
fn locked() -> HashMap<String, Vec<String>> {
    let lock =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock"))
            .unwrap();
    lock.split("[[package]]")
        .skip(1)
        .map(|package| {
            let mut name = String::new();
            let mut dependencies = Vec::new();
            let mut listing = false;
            for line in package.lines() {
                if let Some(value) = line.strip_prefix("name = ") {
                    name = value.trim_matches('"').to_owned();
                } else if line == "dependencies = [" {
                    listing = true;
                } else if line == "]" {
                    listing = false;
                } else if listing {
                    let entry = line.trim().trim_end_matches(',').trim_matches('"');
                    dependencies.push(entry.split(' ').next().unwrap().to_owned());
                }
            }
            (name, dependencies)
        })
        .collect()
}

#[test]
fn the_closure_holds_no_operator_door_kernel_or_control_crate() {
    let locked = locked();
    let mut closure = BTreeSet::new();
    let mut pending = vec!["maos-mcp-server".to_owned()];
    while let Some(name) = pending.pop() {
        for dependency in locked.get(&name).into_iter().flatten() {
            if closure.insert(dependency.clone()) {
                pending.push(dependency.clone());
            }
        }
    }
    assert!(
        closure.contains("hyper"),
        "the lock entry was not read: {closure:?}"
    );
    let workspace: Vec<&String> = closure
        .iter()
        .filter(|name| name.starts_with("maos-"))
        .collect();
    assert_eq!(
        workspace,
        ["maos-reach"],
        "no other maos-* crate may be reached"
    );
}
