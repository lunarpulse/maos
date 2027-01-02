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
    // The frozen names, whatever a crate that holds them is called.
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../maos-eval/fixtures/reach-v1/structure/mcp_crate_closure_has_no_operator_door.json",
    );
    let fixture: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fixture).unwrap()).unwrap();
    for forbidden in fixture["names"].as_array().unwrap() {
        let forbidden = forbidden.as_str().unwrap().replace('_', "-");
        assert!(
            !closure
                .iter()
                .any(|name| name.replace('_', "-").contains(&forbidden)),
            "{forbidden} is in the closure: {closure:?}"
        );
    }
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

/// E39-REQ-06g also forbids a halt resolver type, which an allowed crate could define itself: the sources of the face
/// and of its one workspace dependency name no type that decides a halt.
#[test]
fn the_two_crates_of_the_closure_name_no_halt_resolver() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut read = 0;
    for dir in [&root, &root.join("../../maos-reach/src")] {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let source = std::fs::read_to_string(&path).unwrap();
            read += 1;
            for word in source.split(|c: char| !c.is_alphanumeric() && c != '_') {
                let name = word.replace('_', "").to_ascii_lowercase();
                for forbidden in [
                    "haltresol",
                    "resolvehalt",
                    "resolutionkind",
                    "haltdecision",
                    "operatordoor",
                    "maoscontrol",
                ] {
                    assert!(!name.contains(forbidden), "{}: {word}", path.display());
                }
            }
        }
    }
    assert!(read >= 4, "{read} files read");
}
