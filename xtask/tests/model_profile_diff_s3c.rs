//! The resolved-facts diff of the reviewed model profile.
//!
//! Every red is planted in a COPY of the real tree and read back through the
//! same `audit()` the real tree is judged by: the control is the unmodified
//! copy (green), and each plant is asserted to have changed the file it names.

use std::fs;
use std::path::{Path, PathBuf};
use xtask::model_profile_diff::{
    audit, changes, expected, golden_text, render, Change, EXPECTED, GOLDEN, PROBES, PROFILE,
};

fn real_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives under the workspace root")
        .to_path_buf()
}

struct Tree {
    dir: tempfile::TempDir,
}

impl Tree {
    fn real() -> Self {
        let tree = Tree {
            dir: tempfile::tempdir().expect("tempdir"),
        };
        for rel in [
            PROFILE,
            "xtask/model-currency.toml",
            PROBES,
            GOLDEN,
            EXPECTED,
        ] {
            tree.write(
                rel,
                &fs::read_to_string(real_root().join(rel)).expect("real surface"),
            );
        }
        tree
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn text(&self, rel: &str) -> String {
        fs::read_to_string(self.root().join(rel)).expect("read")
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.root().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Replace the single occurrence of `from` in `rel`.
    fn plant(&self, rel: &str, from: &str, to: &str) {
        let text = self.text(rel);
        assert_eq!(
            text.matches(from).count(),
            1,
            "`{from}` must occur exactly once in {rel}"
        );
        self.write(rel, &text.replacen(from, to, 1));
        assert_ne!(self.text(rel), text, "the plant must change {rel}");
    }

    fn findings(&self) -> Vec<String> {
        audit(self.root())
            .expect("the planted tree must still resolve")
            .findings
    }

    /// What the planted profile now resolves differently from the golden.
    fn actual_changes(&self) -> Vec<Change> {
        let golden = serde_json::from_str(&self.text(GOLDEN)).unwrap();
        changes(&golden, &render(self.root()).unwrap())
    }

    /// Declare every actual change in this copy's expected-changes file.
    fn declare_actual_changes(&self) {
        let mut text = String::new();
        for change in self.actual_changes() {
            let (provider, id) = change.key.split_once('/').unwrap();
            text.push_str(&format!(
                "[[change]]\nprovider = \"{provider}\"\nid = \"{id}\"\nkind = \"{}\"\nreason = \"planted\"\nreviewed = \"2026-12-17\"\n\n",
                change.kind.name()
            ));
        }
        self.write(EXPECTED, &text);
    }
}

/// A profile fact of one declared id: Opus 5.5's default effort.
fn plant_fact(tree: &Tree) {
    tree.plant(
        PROFILE,
        "effort = { default = \"medium\" }",
        "effort = { default = \"high\" }",
    );
}

#[test]
fn the_real_tree_matches_its_golden_with_nothing_declared() {
    for root in [real_root(), Tree::real().root().to_path_buf()] {
        let report = audit(&root).expect("resolves");
        assert!(report.findings.is_empty(), "{:?}", report.findings);
        assert!(report.probed >= 80, "{}", report.probed);
        assert!(expected(&root).unwrap().is_empty());
    }
    let resolved = render(&real_root()).unwrap();
    if expected(&real_root()).unwrap().is_empty() {
        assert_eq!(
            golden_text(&resolved),
            fs::read_to_string(real_root().join(GOLDEN)).unwrap(),
            "the golden is the rendering of the current profile"
        );
    }
    assert_eq!(
        resolved,
        render(&real_root()).unwrap(),
        "rendering is deterministic"
    );
    let refused = resolved
        .values()
        .filter(|v| v["result"] == "refused")
        .count();
    assert!(
        refused >= 10,
        "the known-unknown cases are probed: {refused}"
    );
}

#[test]
fn a_changed_profile_fact_fails_naming_the_id() {
    let tree = Tree::real();
    plant_fact(&tree);
    let findings = tree.findings();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("`anthropic/claude-opus-5-5`") && f.contains("changed")),
        "{findings:?}"
    );
    // Nothing else the plant did not touch.
    assert!(
        findings.iter().all(|f| !f.contains("claude-sonnet")),
        "{findings:?}"
    );
}

#[test]
fn the_same_change_declared_in_the_expected_changes_file_passes() {
    let tree = Tree::real();
    plant_fact(&tree);
    tree.declare_actual_changes();
    assert!(
        expected(tree.root())
            .unwrap()
            .iter()
            .any(|c| c.key == "anthropic/claude-opus-5-5"),
        "the declared set names the changed id"
    );
    assert_eq!(tree.findings(), Vec::<String>::new());
}

#[test]
fn a_declared_change_that_did_not_occur_fails() {
    let tree = Tree::real();
    tree.write(
        EXPECTED,
        "[[change]]\nprovider = \"anthropic\"\nid = \"claude-opus-5-5\"\nkind = \"changed\"\nreason = \"stale\"\nreviewed = \"2026-12-17\"\n",
    );
    let findings = tree.findings();
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert!(
        findings[0].contains("did not occur")
            && findings[0].contains("`anthropic/claude-opus-5-5`"),
        "{findings:?}"
    );
}

#[test]
fn a_new_family_boundary_that_shifts_an_allowed_id_fails_naming_it() {
    let tree = Tree::real();
    // Claude Opus 4.8 is allowed by policy and declared with Opus 4.7. A new
    // step at 4.8 changes what it resolves without any manifest changing.
    tree.plant(
        PROFILE,
        "declares = [\"claude-opus-4-7\", \"claude-opus-4-8\"]",
        "declares = [\"claude-opus-4-7\"]",
    );
    // The layer's served ids stay within what it declares.
    tree.plant(
        PROFILE,
        "ids = [\"claude-opus-4-7\", \"claude-opus-4-8\"]",
        "ids = [\"claude-opus-4-7\"]",
    );
    tree.plant(
        PROFILE,
        "[[families.claude-opus.versions]]\nat = \"5.0\"",
        "[[families.claude-opus.versions]]\nat = \"4.8\"\ndeclares = [\"claude-opus-4-8\"]\nmax_output_tokens = 100000\ndocs = [\"https://platform.claude.com/docs/en/models/overview\"]\nverified = \"2026-12-15\"\n\n[[families.claude-opus.versions]]\nat = \"5.0\"",
    );
    let findings = tree.findings();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("`anthropic/claude-opus-4-8`") && f.contains("unexpected")),
        "{findings:?}"
    );
}

#[test]
fn the_version_just_below_a_family_baseline_must_be_probed() {
    for (from, id) in [
        ("\"gpt-5.99-astra\", ", "openai/gpt-5.99-astra"),
        ("\"claude-fable-4-99\", ", "anthropic/claude-fable-4-99"),
    ] {
        let tree = Tree::real();
        tree.plant(PROBES, from, "");
        let findings = tree.findings();
        assert!(
            findings
                .iter()
                .any(|f| f.contains(&format!("`{id}`")) && f.contains("just below")),
            "{findings:?}"
        );
    }
}

#[test]
fn an_id_the_profile_declares_must_be_probed() {
    let tree = Tree::real();
    tree.plant(
        PROFILE,
        "declares = [\"claude-opus-4-7\", \"claude-opus-4-8\"]",
        "declares = [\"claude-opus-4-7\", \"claude-opus-4-8\", \"claude-opus-4-7-20260416\"]",
    );
    let findings = tree.findings();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("`anthropic/claude-opus-4-7-20260416`") && f.contains("not in")),
        "{findings:?}"
    );
}
