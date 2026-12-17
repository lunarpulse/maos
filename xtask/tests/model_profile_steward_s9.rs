//! The model-profile steward: classification, evidence, approval, regeneration.
//!
//! Every red is planted in a COPY of the real tree and read back through the
//! same `audit()` / `regenerate()` the real tree is judged by; the control is
//! the unmodified copy (green), and each plant is asserted to have changed the
//! file it names.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use xtask::model_profile_diff::{
    changes, golden_text, render, CURRENCY, EXPECTED, GOLDEN, PROBES, PROFILE,
};
use xtask::model_profile_steward::{
    audit, baseline_text, classify, regenerate, valid_date, Category, Class, Item, BASELINE,
    CHANGES, DECISIONS, EVIDENCE_DIR, PRICING,
};

const SURFACE: [&str; 9] = [
    PROFILE, CURRENCY, PROBES, GOLDEN, EXPECTED, PRICING, BASELINE, CHANGES, DECISIONS,
];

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
        for rel in SURFACE {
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

    /// Replace every occurrence of `from` in `rel`, which must occur.
    fn plant_all(&self, rel: &str, from: &str, to: &str) {
        let text = self.text(rel);
        assert!(text.contains(from), "`{from}` must occur in {rel}");
        self.write(rel, &text.replace(from, to));
    }

    /// Every file regeneration may write or must never write.
    fn bytes(&self) -> BTreeMap<&'static str, String> {
        SURFACE.iter().map(|rel| (*rel, self.text(rel))).collect()
    }

    fn evidence(&self, captured: &str, provider: &str) {
        self.write(
            &format!("{EVIDENCE_DIR}/{captured}-{provider}.toml"),
            &format!(
                "provider = \"{provider}\"\ncaptured = \"{captured}\"\n\n[[source]]\nurl = \"https://vendor.example/docs/models\"\nsnapshot = \"{PROFILE}\"\nnote = \"pricing and model pages\"\n"
            ),
        );
    }

    /// Declare every difference the planted files cause, each backed by a
    /// valid evidence file captured on `captured` and reviewed on `reviewed`.
    fn declare_all(&self, captured: &str, reviewed: &str) -> Vec<Item> {
        let items = classify(self.root()).expect("classifies");
        let golden = serde_json::from_str(&self.text(GOLDEN)).unwrap();
        let golden_changes = changes(&golden, &render(self.root()).unwrap());

        let mut providers: Vec<String> = items.iter().map(|i| i.provider.clone()).collect();
        providers.extend(
            golden_changes
                .iter()
                .map(|c| c.key.split_once('/').unwrap().0.to_owned()),
        );
        providers.sort();
        providers.dedup();
        for provider in &providers {
            self.evidence(captured, provider);
        }

        let mut expected = self.text(EXPECTED);
        for change in &golden_changes {
            let (provider, id) = change.key.split_once('/').unwrap();
            expected.push_str(&format!(
                "\n[[change]]\nprovider = \"{provider}\"\nid = \"{id}\"\nkind = \"{}\"\nreason = \"planted\"\nreviewed = \"{reviewed}\"\nevidence = \"{captured}-{provider}\"\n",
                change.kind.name()
            ));
        }
        self.write(EXPECTED, &expected);

        let mut declared = self.text(CHANGES);
        for item in items.iter().filter(|i| {
            matches!(
                i.category,
                Category::Default | Category::Price | Category::Retired
            )
        }) {
            declared.push_str(&format!(
                "\n[[change]]\nprovider = \"{}\"\nid = \"{}\"\ncategory = \"{}\"\nfrom = '{}'\nto = '{}'\nreason = \"planted\"\nreviewed = \"{reviewed}\"\nevidence = \"{captured}-{}\"\n",
                item.provider,
                item.id,
                item.category.name(),
                item.from,
                item.to,
                item.provider
            ));
        }
        self.write(CHANGES, &declared);
        items
    }

    /// Record a decision for every escalate item; `tweak` may alter one field.
    fn decide(&self, items: &[Item], tweak: impl Fn(&str, String) -> String) {
        let mut text = String::new();
        for item in items.iter().filter(|i| i.class == Class::Escalate) {
            let field = |name: &str, value: &str| tweak(name, value.to_owned());
            text.push_str(&format!(
                "[[decision]]\nprovider = \"{}\"\nid = \"{}\"\ncategory = \"{}\"\nto = '{}'\napprover = \"{}\"\napproved = \"{}\"\nref = \"review\"\n\n",
                field("provider", &item.provider),
                field("id", &item.id),
                field("category", item.category.name()),
                field("to", &item.to),
                field("approver", "Ada Lovelace"),
                field("approved", "2026-12-17"),
            ));
        }
        self.write(DECISIONS, &text);
    }

    fn refused(&self) -> Vec<String> {
        let before = self.bytes();
        let findings = regenerate(self.root()).expect_err("regeneration must refuse");
        assert_eq!(self.bytes(), before, "a refusal writes nothing");
        findings
    }

    fn regenerated(&self) {
        let outcome = regenerate(self.root());
        assert!(outcome.is_ok(), "{outcome:?}");
        assert_eq!(audit(self.root()).unwrap().findings, Vec::<String>::new());
        assert_eq!(
            xtask::model_profile_diff::audit(self.root())
                .unwrap()
                .findings,
            Vec::<String>::new()
        );
        let after = self.bytes();
        regenerate(self.root()).expect("second regeneration");
        assert_eq!(self.bytes(), after, "the second regeneration is a no-op");
    }
}

/// A table header, as opposed to the commented example in a file header.
fn has_entries(text: &str) -> bool {
    text.lines().any(|l| l.starts_with("[["))
}

fn routine_plant(tree: &Tree) {
    tree.plant(
        PROFILE,
        "baseline_version = \"4.5\"\ndeclares = [\"claude-opus-4-5-20251101\"]\nsampling = \"accepted-unless-thinking\"\nthinking = { default_on = false, off = { kind = \"guaranteed\", value = \"disabled\" } }\nmax_output_tokens = 64000",
        "baseline_version = \"4.5\"\ndeclares = [\"claude-opus-4-5-20251101\"]\nsampling = \"accepted-unless-thinking\"\nthinking = { default_on = false, off = { kind = \"guaranteed\", value = \"disabled\" } }\nmax_output_tokens = 65000",
    );
}

const OPUS_STEP: &str = "baseline_version = \"4.5\"\ndeclares = [\"claude-opus-4-5-20251101\"]\nsampling = \"accepted-unless-thinking\"\nthinking = { default_on = false, off = { kind = \"guaranteed\", value = \"disabled\" } }";

/// A name, the category it must escalate as, and the plant that causes it.
type Scenario = (&'static str, Category, fn(&Tree));

fn escalation_scenarios() -> Vec<Scenario> {
    vec![
        ("default", Category::Default, |t| {
            t.plant(
                PROFILE,
                "default_model = \"claude-haiku-5-5\"",
                "default_model = \"claude-haiku-4-5-20251001\"",
            );
        }),
        ("price", Category::Price, |t| {
            t.plant(
                PRICING,
                "input_price_micro_per_1k = 100\noutput_price_micro_per_1k = 500",
                "input_price_micro_per_1k = 120\noutput_price_micro_per_1k = 500",
            );
        }),
        ("sampling", Category::Sampling, |t| {
            t.plant(
                PROFILE,
                OPUS_STEP,
                &OPUS_STEP.replace("accepted-unless-thinking", "non-default-rejected"),
            );
        }),
        ("thinking.off", Category::Thinking, |t| {
            t.plant(
                PROFILE,
                OPUS_STEP,
                &OPUS_STEP.replace(
                    "off = { kind = \"guaranteed\", value = \"disabled\" }",
                    "off = { kind = \"none\" }",
                ),
            );
        }),
        ("allowed id retired", Category::Retired, |t| {
            t.plant(CURRENCY, "    \"claude-opus-4-6\",\n", "");
            t.plant(
                CURRENCY,
                "[[providers.anthropic.retired]]\nid = \"claude-3-haiku-20240307\"",
                "[[providers.anthropic.retired]]\nid = \"claude-opus-4-6\"\nreplacement = \"claude-opus-5-5\"\n\n[[providers.anthropic.retired]]\nid = \"claude-3-haiku-20240307\"",
            );
        }),
        ("resolved to refused", Category::Refused, |t| {
            t.plant(
                PROFILE,
                "grammar = \"claude-sonnet-{major}[-{minor}][-{date8}]\"",
                "grammar = \"claude-sonnet-{major}[-{minor}]\"",
            );
        }),
    ]
}

#[test]
fn every_escalation_is_refused_without_a_matching_named_decision_then_accepted() {
    for (name, category, plant) in escalation_scenarios() {
        let tree = Tree::real();
        plant(&tree);
        let items = tree.declare_all("2026-12-16", "2026-12-17");
        let escalated: Vec<&Item> = items
            .iter()
            .filter(|i| i.class == Class::Escalate)
            .collect();
        assert!(
            escalated.iter().any(|i| i.category == category),
            "{name}: {items:?}"
        );

        // No decision at all: every escalate item is reported by key with the
        // `to` text a decision must carry.
        let findings = tree.refused();
        for item in &escalated {
            assert!(
                findings
                    .iter()
                    .any(|f| f.contains(&format!("`{}`", item.key()))
                        && f.contains(&format!("to `{}`", item.to))),
                "{name}: {findings:?}"
            );
        }

        // A decision that differs in one matched field, or whose approver is
        // not a person or who approved before the evidence was captured, is
        // not a decision for this item.
        type Variant = (&'static str, fn(&str, String) -> String);
        let variants: [Variant; 8] = [
            (
                "to",
                |f, v| if f == "to" { format!("{v} ") + "x" } else { v },
            ),
            (
                "id",
                |f, v| if f == "id" { format!("{v}-other") } else { v },
            ),
            ("category", |f, v| {
                if f == "category" {
                    if v == "price" {
                        "default".into()
                    } else {
                        "price".into()
                    }
                } else {
                    v
                }
            }),
            ("bot", |f, v| if f == "approver" { "bot".into() } else { v }),
            (
                "empty",
                |f, v| if f == "approver" { String::new() } else { v },
            ),
            ("claude", |f, v| {
                if f == "approver" {
                    " Claude ".into()
                } else {
                    v
                }
            }),
            ("omp", |f, v| if f == "approver" { "OMP".into() } else { v }),
            ("predates evidence", |f, v| {
                if f == "approved" {
                    "2026-12-15".into()
                } else {
                    v
                }
            }),
        ];
        for (label, tweak) in variants {
            tree.decide(&items, tweak);
            let findings = tree.refused();
            assert!(
                findings.iter().any(|f| f.starts_with("escalate:")),
                "{name}/{label}: {findings:?}"
            );
        }

        tree.decide(&items, |_, v| v);
        assert_eq!(
            audit(tree.root()).unwrap().findings,
            Vec::<String>::new(),
            "{name}"
        );
        tree.regenerated();
        let after = classify(tree.root()).unwrap();
        assert!(
            after.is_empty(),
            "{name}: regeneration leaves nothing: {after:?}"
        );
        assert!(
            !tree.text(DECISIONS).is_empty(),
            "{name}: the decision file is the record and survives"
        );
    }
}

#[test]
fn the_escalation_scenarios_are_each_one_class() {
    for (name, category, plant) in escalation_scenarios() {
        let tree = Tree::real();
        plant(&tree);
        let items = classify(tree.root()).unwrap();
        let of_category: Vec<&Item> = items.iter().filter(|i| i.category == category).collect();
        assert!(!of_category.is_empty(), "{name}: {items:?}");
        assert!(
            of_category.iter().all(|i| i.class == Class::Escalate),
            "{name}: {of_category:?}"
        );
    }
}

#[test]
fn a_routine_change_regenerates_with_no_approver() {
    let tree = Tree::real();
    routine_plant(&tree);
    let items = tree.declare_all("2026-12-16", "2026-12-17");
    assert!(
        !items.is_empty() && items.iter().all(|i| i.class == Class::Routine),
        "{items:?}"
    );
    assert_eq!(
        tree.text(DECISIONS),
        fs::read_to_string(real_root().join(DECISIONS)).unwrap()
    );
    let golden_before = tree.text(GOLDEN);
    tree.regenerated();
    assert_ne!(
        tree.text(GOLDEN),
        golden_before,
        "the golden moved with the profile"
    );
    assert_eq!(
        tree.text(GOLDEN),
        golden_text(&render(tree.root()).unwrap())
    );
    assert_eq!(tree.text(BASELINE), baseline_text(tree.root()).unwrap());
    for rel in [EXPECTED, CHANGES] {
        assert!(!has_entries(&tree.text(rel)), "{rel} is reset");
        assert!(tree.text(rel).starts_with('#'), "{rel} keeps its header");
    }
}

#[test]
fn an_undeclared_change_refuses_regeneration_and_writes_nothing() {
    let tree = Tree::real();
    routine_plant(&tree);
    let findings = tree.refused();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("unexpected changed resolution of `anthropic/claude-opus-4-5")),
        "{findings:?}"
    );

    // A change the golden cannot see is just as undeclared.
    let tree = Tree::real();
    escalation_scenarios()[1].2(&tree);
    tree.decide(&classify(tree.root()).unwrap(), |_, v| v);
    let findings = tree.refused();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("unexpected price change of `anthropic/claude-haiku-5-5`")),
        "{findings:?}"
    );
}

#[test]
fn a_declared_change_that_did_not_occur_refuses_regeneration() {
    let tree = Tree::real();
    tree.evidence("2026-12-16", "anthropic");
    tree.write(
        CHANGES,
        &format!(
            "{}\n[[change]]\nprovider = \"anthropic\"\nid = \"claude-haiku-5-5\"\ncategory = \"price\"\nfrom = \"input=100 output=500\"\nto = \"input=120 output=500\"\nreason = \"stale\"\nreviewed = \"2026-12-17\"\nevidence = \"2026-12-16-anthropic\"\n",
            tree.text(CHANGES)
        ),
    );
    let findings = tree.refused();
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert!(
        findings[0]
            .contains("declares a price change of `anthropic/claude-haiku-5-5` that did not occur"),
        "{findings:?}"
    );
}

#[test]
fn bad_evidence_is_refused_for_the_stated_reason() {
    type Spoil = fn(&Tree);
    let spoilers: [(&str, &str, Spoil); 9] = [
        ("missing file", "is not a file in", |t| {
            fs::remove_file(
                t.root()
                    .join(EVIDENCE_DIR)
                    .join("2026-12-16-anthropic.toml"),
            )
            .unwrap();
        }),
        (
            "impossible date",
            "`captured` is not a calendar date",
            |t| {
                let dir = t.root().join(EVIDENCE_DIR);
                fs::remove_file(dir.join("2026-12-16-anthropic.toml")).unwrap();
                t.write(
                &format!("{EVIDENCE_DIR}/2026-02-30-anthropic.toml"),
                "provider = \"anthropic\"\ncaptured = \"2026-02-30\"\n[[source]]\nurl = \"https://vendor.example/\"\n",
            );
                t.plant_all(
                    EXPECTED,
                    "evidence = \"2026-12-16-anthropic\"",
                    "evidence = \"2026-02-30-anthropic\"",
                );
            },
        ),
        ("file date differs", "the file name date differs", |t| {
            t.plant(
                &format!("{EVIDENCE_DIR}/2026-12-16-anthropic.toml"),
                "captured = \"2026-12-16\"",
                "captured = \"2026-12-15\"",
            );
        }),
        (
            "captured after reviewed",
            "captured after it was reviewed",
            |t| {
                t.plant_all(
                    EXPECTED,
                    "reviewed = \"2026-12-17\"",
                    "reviewed = \"2026-12-15\"",
                );
            },
        ),
        ("another provider", "evidence of another provider", |t| {
            t.evidence("2026-12-16", "openai");
            t.plant_all(
                EXPECTED,
                "evidence = \"2026-12-16-anthropic\"",
                "evidence = \"2026-12-16-openai\"",
            );
        }),
        (
            "undeclared provider",
            "is not one the profile declares",
            |t| {
                t.write(
                &format!("{EVIDENCE_DIR}/2026-12-16-nosuch.toml"),
                "provider = \"nosuch\"\ncaptured = \"2026-12-16\"\n[[source]]\nurl = \"https://vendor.example/\"\n",
            );
            },
        ),
        ("http url", "is not an https URL", |t| {
            t.plant(
                &format!("{EVIDENCE_DIR}/2026-12-16-anthropic.toml"),
                "https://vendor.example/docs/models",
                "http://vendor.example/docs/models",
            );
        }),
        (
            "missing snapshot",
            "`snapshot` is not a file in the repository",
            |t| {
                t.plant(
                    &format!("{EVIDENCE_DIR}/2026-12-16-anthropic.toml"),
                    &format!("snapshot = \"{PROFILE}\""),
                    "snapshot = \"docs/no-such-snapshot.html\"",
                );
            },
        ),
        (
            "snapshot outside the repo",
            "`snapshot` is not a repo-local path",
            |t| {
                t.plant(
                    &format!("{EVIDENCE_DIR}/2026-12-16-anthropic.toml"),
                    &format!("snapshot = \"{PROFILE}\""),
                    "snapshot = \"../outside.html\"",
                );
            },
        ),
    ];
    for (label, expected, spoil) in spoilers {
        let tree = Tree::real();
        routine_plant(&tree);
        tree.declare_all("2026-12-16", "2026-12-17");
        spoil(&tree);
        let findings = tree.refused();
        assert!(
            findings.iter().any(|f| f.contains(expected)),
            "{label}: {findings:?}"
        );
    }
}

#[test]
fn evidence_dates_are_calendar_dates_with_leap_years() {
    for good in ["2028-02-29", "2000-02-29", "2026-12-31", "2026-01-01"] {
        assert!(valid_date(good), "{good}");
    }
    for bad in [
        "2026-02-30",
        "2026-02-29",
        "2100-02-29",
        "2026-13-01",
        "2026-00-10",
        "2026-04-31",
        "2026-1-10",
        "2026/12/10",
        "26-12-10",
        "2026-12-1x",
        "",
    ] {
        assert!(!valid_date(bad), "{bad}");
    }
    let tree = Tree::real();
    routine_plant(&tree);
    tree.declare_all("2028-02-29", "2028-03-01");
    tree.regenerated();
}

#[test]
fn a_moved_verified_date_must_equal_an_evidence_capture_date() {
    let plant = |tree: &Tree| {
        tree.plant(
            PROFILE,
            "verified = \"2026-12-15\"\n\n[[families.claude-opus.versions]]\nat = \"4.6\"",
            "verified = \"2026-12-16\"\n\n[[families.claude-opus.versions]]\nat = \"4.6\"",
        );
    };
    let tree = Tree::real();
    plant(&tree);
    tree.declare_all("2026-12-14", "2026-12-17");
    let findings = tree.refused();
    assert!(
        findings.iter().any(|f| f.contains("moves `verified`")),
        "{findings:?}"
    );

    let tree = Tree::real();
    plant(&tree);
    tree.declare_all("2026-12-16", "2026-12-17");
    tree.regenerated();
}

#[test]
fn the_real_tree_is_in_steady_state() {
    let root = real_root();
    assert_eq!(
        fs::read_to_string(root.join(BASELINE)).unwrap(),
        baseline_text(&root).unwrap(),
        "the baseline is what the files render"
    );
    let report = audit(&root).expect("audits");
    assert!(report.findings.is_empty(), "{:?}", report.findings);
    assert!(report.items.is_empty(), "{:?}", report.items);
    for rel in [EXPECTED, CHANGES] {
        assert!(
            !has_entries(&fs::read_to_string(root.join(rel)).unwrap()),
            "{rel} is empty"
        );
    }
    // Parses with or without entries; nothing in the default run writes it.
    fs::read_to_string(root.join(DECISIONS))
        .unwrap()
        .parse::<toml::Table>()
        .expect("the decision file parses");
}

/// The steward's regeneration step, run by hand on the real tree. On a tree in
/// steady state it must rewrite identical bytes.
#[test]
#[ignore = "writes the real tree; run explicitly by the steward"]
fn steward_regenerate_real_tree() {
    let root = real_root();
    let files = [GOLDEN, BASELINE, EXPECTED, CHANGES, DECISIONS];
    let before: Vec<String> = files
        .iter()
        .map(|rel| fs::read_to_string(root.join(rel)).unwrap())
        .collect();
    regenerate(&root).unwrap_or_else(|findings| panic!("{findings:#?}"));
    let after: Vec<String> = files
        .iter()
        .map(|rel| fs::read_to_string(root.join(rel)).unwrap())
        .collect();
    assert_eq!(before, after, "the real tree is in steady state");
}
