//! Story 38.1 — what `maos:spirit@2.5.0` defines, read from the WIT itself: the two model interfaces and the
//! `spirit-agent` world, with `world spirit` unchanged.

use std::collections::BTreeSet;

use wit_parser::{Resolve, WorldKey};

fn imports(resolve: &Resolve, world: &str) -> BTreeSet<String> {
    let (_, world) = resolve
        .worlds
        .iter()
        .find(|(_, candidate)| candidate.name == world)
        .unwrap_or_else(|| panic!("no world {world}"));
    world
        .imports
        .keys()
        .filter_map(|key| match key {
            WorldKey::Interface(id) => resolve.interfaces[*id].name.clone(),
            WorldKey::Name(_) => None,
        })
        // `frames` arrives through `use`, not through an `import` line.
        .filter(|name| name != "frames")
        .collect()
}

#[test]
fn version_2_5_adds_the_agent_world_and_leaves_the_spirit_world_alone() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../wit/spirit.wit");
    let mut resolve = Resolve::new();
    let package = resolve
        .push_source(path, &std::fs::read_to_string(path).unwrap())
        .unwrap();
    let version = resolve.packages[package].name.version.as_ref().unwrap();
    assert_eq!(version.to_string(), "2.5.0");
    let set = |names: &[&str]| {
        names
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(
        imports(&resolve, "spirit"),
        set(&["recall", "context", "skills"])
    );
    assert_eq!(
        imports(&resolve, "spirit-agent"),
        set(&["recall", "context", "skills", "inference", "tool-call"])
    );
    for (interface, function) in [("inference", "infer"), ("tool-call", "call")] {
        let (_, found) = resolve
            .interfaces
            .iter()
            .find(|(_, candidate)| candidate.name.as_deref() == Some(interface))
            .unwrap_or_else(|| panic!("no interface {interface}"));
        assert!(
            found.functions.contains_key(function),
            "{interface}.{function}"
        );
    }
}
