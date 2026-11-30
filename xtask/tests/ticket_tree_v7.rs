//! `check-ticket-tree` — the BMad v7 ticket tree gate. Every vector drives the real `xtask` binary against a
//! fixture tree in a temp dir (the command reads committed files from the current directory only). A valid tree
//! passes; one planted defect per rule fails with that rule named; the live repo tree passes.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

const INIT: &str = "_bmad-output/initiative-demo";

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(INIT).join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn read(root: &Path, rel: &str) -> String {
    std::fs::read_to_string(root.join(INIT).join(rel)).unwrap()
}

fn gate(root: &Path) -> (bool, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["check-ticket-tree", "--json"])
        .current_dir(root)
        .output()
        .expect("run xtask");
    let report: Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("json: {e}\n{}", String::from_utf8_lossy(&out.stdout)));
    assert_eq!(out.status.success(), report["passed"].as_bool().unwrap());
    (out.status.success(), report)
}

const ROOT_TOML: &str = r#"next_id = 3

[[epic]]
id = 1
slug = "epic-a"
title = "A"
covers = ["R1"]

[[epic]]
id = 2
slug = "epic-b"
title = "B"
covers = ["R2"]
after = [{ epic = 1, needs = "A closed" }]
"#;

const A_TOML: &str = r#"[[entry]]
id = 1
type = "story"
title = "One"
after = []

[[entry]]
id = "1b"
type = "spike"
title = "One b"
after = [1]

[[entry]]
id = 2
type = "bug"
title = "Two"
after = ["1b"]
"#;

const B_TOML: &str = r#"[[entry]]
id = 1
type = "story"
title = "B one"
after = ["1.2"]
"#;

fn envelope(after: &str) -> String {
    format!("---\ntype: epic\ntitle: \"E\"\nafter: {after}\nstatus: in-progress\n---\n\n# E\n")
}

fn leaf(id: &str, after: &str) -> String {
    format!("---\nid: {id}\ntype: story\ntitle: \"L\"\nafter: {after}\nstatus: draft\n---\n\n# L\n")
}

fn plan(ticket: &str, status: &str) -> String {
    format!("---\ntitle: \"P\"\ntype: feature\nticket: {ticket}\nstatus: {status}\n---\n\n# P\n")
}

fn tree() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    write(r, "initiative-demo.md", "# demo\n");
    write(r, "tickets/tickets.toml", ROOT_TOML);
    write(r, "tickets/epic-a/epic-a.md", &envelope("[]"));
    write(r, "tickets/epic-a/tickets/tickets.toml", A_TOML);
    write(r, "tickets/epic-a/tickets/story-one.md", &leaf("1", "[]"));
    write(
        r,
        "tickets/epic-a/tickets/story-one-plan.md",
        &plan("1", "done"),
    );
    write(
        r,
        "tickets/epic-a/tickets/story-two-plan.md",
        &plan("2", "in-progress"),
    );
    write(r, "tickets/epic-b/epic-b.md", &envelope("[epic-a]"));
    write(r, "tickets/epic-b/tickets/tickets.toml", B_TOML);
    // Frozen provenance is never entered: a broken tree under archive-v6 must not matter.
    write(r, "archive-v6/tickets/tickets.toml", "this is = = not toml");
    dir
}

fn assert_rule(mutate: impl FnOnce(&Path), rule: &str) {
    let dir = tree();
    mutate(dir.path());
    let (ok, report) = gate(dir.path());
    assert!(!ok, "{rule}: planted defect passed: {report}");
    let rules: Vec<&str> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["rule"].as_str().unwrap())
        .collect();
    assert!(rules.contains(&rule), "{rule} not named: {report}");
}

#[test]
fn a_valid_tree_passes() {
    let dir = tree();
    let (ok, report) = gate(dir.path());
    assert!(ok, "{report}");
    assert_eq!(
        report["initiatives"],
        serde_json::json!(["initiative-demo"])
    );
}

#[test]
fn no_initiative_fails() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, report) = gate(dir.path());
    assert!(!ok);
    assert_eq!(report["findings"][0]["rule"], "no-initiative");
}

#[test]
fn unparseable_tickets_toml_fails() {
    assert_rule(
        |r| write(r, "tickets/epic-a/tickets/tickets.toml", "[[entry]\nid ="),
        "tickets-toml",
    );
    assert_rule(
        |r| write(r, "tickets/tickets.toml", "= nope"),
        "tickets-toml",
    );
}

#[test]
fn unparseable_frontmatter_fails() {
    assert_rule(
        |r| {
            write(
                r,
                "tickets/epic-a/tickets/story-one.md",
                "---\nid: 1\ntype: [story\n---\n",
            )
        },
        "frontmatter-parse",
    );
    assert_rule(
        |r| {
            write(
                r,
                "tickets/epic-a/tickets/story-one-plan.md",
                "---\nticket: 1\nstatus: done\n",
            )
        },
        "frontmatter-parse",
    );
    assert_rule(
        |r| write(r, "tickets/epic-a/epic-a.md", "---\ntype: [epic\n---\n"),
        "frontmatter-parse",
    );
}

#[test]
fn envelope_must_be_an_epic() {
    assert_rule(
        |r| write(r, "tickets/epic-a/epic-a.md", "---\ntype: story\n---\n"),
        "envelope-frontmatter",
    );
}

#[test]
fn duplicate_epic_ids_and_slugs_fail() {
    assert_rule(
        |r| {
            let t = read(r, "tickets/tickets.toml").replace("id = 2", "id = 1");
            write(r, "tickets/tickets.toml", &t);
        },
        "epic-id-duplicate",
    );
    assert_rule(
        |r| {
            let t = read(r, "tickets/tickets.toml").replace("epic-b", "epic-a");
            write(r, "tickets/tickets.toml", &t);
        },
        "epic-slug-duplicate",
    );
}

#[test]
fn duplicate_entry_ids_fail() {
    assert_rule(
        |r| {
            let t = read(r, "tickets/epic-a/tickets/tickets.toml").replace("id = \"1b\"", "id = 1");
            write(r, "tickets/epic-a/tickets/tickets.toml", &t);
        },
        "entry-id-duplicate",
    );
}

#[test]
fn missing_epic_folder_or_envelope_fails() {
    assert_rule(
        |r| std::fs::remove_dir_all(r.join(INIT).join("tickets/epic-b")).unwrap(),
        "epic-folder-missing",
    );
    assert_rule(
        |r| std::fs::remove_file(r.join(INIT).join("tickets/epic-b/epic-b.md")).unwrap(),
        "epic-envelope-missing",
    );
}

#[test]
fn entry_type_outside_story_spike_bug_fails() {
    assert_rule(
        |r| {
            let t =
                read(r, "tickets/epic-a/tickets/tickets.toml").replace("\"spike\"", "\"chore\"");
            write(r, "tickets/epic-a/tickets/tickets.toml", &t);
        },
        "entry-type",
    );
}

#[test]
fn plan_defects_fail() {
    assert_rule(
        |r| {
            write(
                r,
                "tickets/epic-a/tickets/story-ghost-plan.md",
                &plan("9", "draft"),
            )
        },
        "plan-orphan",
    );
    assert_rule(
        |r| {
            write(
                r,
                "tickets/epic-a/tickets/story-one-again-plan.md",
                &plan("1", "draft"),
            )
        },
        "plan-duplicate",
    );
    assert_rule(
        |r| {
            write(
                r,
                "tickets/epic-a/tickets/story-one-plan.md",
                &plan("1", "finished"),
            )
        },
        "plan-status",
    );
    assert_rule(
        |r| {
            write(
                r,
                "tickets/epic-a/tickets/story-one.md",
                &leaf("1", "[]").replace("draft", "shipped"),
            )
        },
        "leaf-status",
    );
    assert_rule(
        |r| write(r, "tickets/epic-a/tickets/story-one-b.md", &leaf("1", "[]")),
        "leaf-id-duplicate",
    );
}

#[test]
fn unresolved_after_fails() {
    assert_rule(
        |r| {
            let t = read(r, "tickets/epic-a/tickets/tickets.toml")
                .replace("after = [1]", "after = [7]");
            write(r, "tickets/epic-a/tickets/tickets.toml", &t);
        },
        "after-unresolved",
    );
    assert_rule(
        |r| {
            write(
                r,
                "tickets/epic-b/tickets/tickets.toml",
                &B_TOML.replace("1.2", "1.9"),
            )
        },
        "after-unresolved",
    );
    assert_rule(
        |r| {
            write(
                r,
                "tickets/epic-b/tickets/tickets.toml",
                &B_TOML.replace("1.2", "5.1"),
            )
        },
        "after-unresolved",
    );
    assert_rule(
        |r| write(r, "tickets/epic-b/epic-b.md", &envelope("[epic-zzz]")),
        "after-unresolved",
    );
}

#[test]
fn dependency_cycle_fails() {
    assert_rule(
        |r| {
            let t = read(r, "tickets/epic-a/tickets/tickets.toml")
                .replace("after = [1]", "after = [2]");
            write(r, "tickets/epic-a/tickets/tickets.toml", &t);
        },
        "after-cycle",
    );
}

#[test]
fn undeclared_after_fails() {
    // epic-a never declares an after on epic-b.
    assert_rule(
        |r| {
            let t = read(r, "tickets/epic-a/tickets/tickets.toml")
                .replace("after = [\"1b\"]", "after = [\"2.1\"]");
            write(r, "tickets/epic-a/tickets/tickets.toml", &t);
        },
        "undeclared-after",
    );
}

#[test]
fn unpinned_after_fails() {
    // epic-b declares after epic 1 but no ticket of epic-b waits on it.
    assert_rule(
        |r| {
            write(
                r,
                "tickets/epic-b/tickets/tickets.toml",
                &B_TOML.replace("[\"1.2\"]", "[]"),
            );
            write(r, "tickets/epic-b/epic-b.md", &envelope("[]"));
        },
        "unpinned-after",
    );
}

#[test]
fn order_conflict_fails() {
    // epic-a declares an after on epic-b, which is later in the build order.
    assert_rule(
        |r| {
            let t = read(r, "tickets/tickets.toml").replacen(
                "covers = [\"R1\"]",
                "covers = [\"R1\"]\nafter = [{ epic = 2, needs = \"x\" }]",
                1,
            );
            write(r, "tickets/tickets.toml", &t);
        },
        "order-conflict",
    );
}

#[test]
fn the_live_repo_tree_passes() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let (ok, report) = gate(&root);
    assert!(ok, "{report}");
}
