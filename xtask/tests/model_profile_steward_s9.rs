//! The model-profile steward: classification, evidence, approval, regeneration.
//!
//! Every red is planted in a COPY of the real tree and read back through the
//! same `audit()` / `regenerate()` the real tree is judged by; the control is
//! the unmodified copy (green), and each plant is asserted to have changed the
//! file it names. Plants are derived from the current data of the copied files,
//! never from today's values, so an approved change to the real tree does not
//! break them. Only the steady-state test reads the real tree's own values.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use xtask::model_profile_diff::{
    changes, golden_text, render, CURRENCY, EXPECTED, GOLDEN, PROBES, PROFILE,
};
use xtask::model_profile_steward::{
    audit, classify, install, outputs, regenerate, valid_date, Category, Class, Item, BASELINE,
    CHANGES, DECISIONS, EVIDENCE_DIR, PRICING,
};

const SURFACE: [&str; 9] = [
    PROFILE, CURRENCY, PROBES, GOLDEN, EXPECTED, PRICING, BASELINE, CHANGES, DECISIONS,
];

/// Every file regeneration may rewrite, and the one it must never write.
const WRITTEN: [&str; 5] = [GOLDEN, BASELINE, EXPECTED, CHANGES, DECISIONS];

const LOCK: &str = "xtask/.model-profile-steward.lock";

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
    /// A copy of the real policy files and evidence directory (created when
    /// the real tree has none), with every repo-local snapshot the evidence
    /// names, so the copy is consistent on its own.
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
        fs::create_dir_all(tree.root().join(EVIDENCE_DIR)).unwrap();
        if let Ok(read) = fs::read_dir(real_root().join(EVIDENCE_DIR)) {
            for entry in read {
                let path = entry.unwrap().path();
                if !path.is_file() {
                    continue;
                }
                let text = fs::read_to_string(&path).expect("real evidence");
                tree.write(
                    &format!(
                        "{EVIDENCE_DIR}/{}",
                        path.file_name().unwrap().to_str().unwrap()
                    ),
                    &text,
                );
                let Ok(doc) = text.parse::<toml::Table>() else {
                    continue;
                };
                let sources = doc.get("source").and_then(toml::Value::as_array);
                for source in sources.into_iter().flatten() {
                    let Some(rel) = source.get("snapshot").and_then(toml::Value::as_str) else {
                        continue;
                    };
                    if let Ok(snapshot) = fs::read(real_root().join(rel)) {
                        let target = tree.root().join(rel);
                        fs::create_dir_all(target.parent().unwrap()).unwrap();
                        fs::write(target, snapshot).unwrap();
                    }
                }
            }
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
        assert_ne!(self.text(rel), text, "the plant must change {rel}");
    }

    /// Rewrite the whole text of `rel`, which the rewrite must change.
    fn edit(&self, rel: &str, change: impl Fn(&str) -> String) {
        let text = self.text(rel);
        let out = change(&text);
        assert_ne!(out, text, "the plant must change {rel}");
        self.write(rel, &out);
    }

    /// Rewrite the first line of `rel` that starts with `prefix`.
    fn edit_line(&self, rel: &str, prefix: &str, change: impl Fn(&str) -> String) {
        let text = self.text(rel);
        let mut done = false;
        let mut out = String::new();
        for line in text.split_inclusive('\n') {
            if !done && line.starts_with(prefix) {
                let body = line.trim_end_matches(['\r', '\n']);
                out.push_str(&change(body));
                out.push_str(&line[body.len()..]);
                done = true;
            } else {
                out.push_str(line);
            }
        }
        assert!(done, "no line of {rel} starts with `{prefix}`");
        assert_ne!(out, text, "the plant must change {rel}");
        self.write(rel, &out);
    }

    /// Every file regeneration may write or must never write.
    fn bytes(&self) -> BTreeMap<&'static str, String> {
        SURFACE.iter().map(|rel| (*rel, self.text(rel))).collect()
    }

    /// The names in the directory the outputs live in: staging and lock files
    /// would show here.
    fn listing(&self) -> Vec<String> {
        listing(self.root())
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
                "[[decision]]\nprovider = \"{}\"\nid = \"{}\"\ncategory = \"{}\"\nfrom = '{}'\nto = '{}'\napprover = \"{}\"\napproved = \"{}\"\nref = \"review\"\n\n",
                field("provider", &item.provider),
                field("id", &item.id),
                field("category", item.category.name()),
                field("from", &item.from),
                field("to", &item.to),
                field("approver", "Ada Lovelace"),
                field("approved", "2026-12-17"),
            ));
        }
        self.write(DECISIONS, &text);
    }

    fn refused(&self) -> Vec<String> {
        let before = self.bytes();
        let listing = self.listing();
        let findings = regenerate(self.root()).expect_err("regeneration must refuse");
        assert_eq!(self.bytes(), before, "a refusal writes nothing");
        assert_eq!(self.listing(), listing, "a refusal leaves nothing behind");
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

fn listing(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(root.join("xtask"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// A table header, as opposed to the commented example in a file header.
fn has_entries(text: &str) -> bool {
    text.lines().any(|l| l.trim_start().starts_with("[["))
}

/// `key = <number>` with the number one higher.
fn bump(line: &str) -> String {
    let (key, value) = line.split_once(" = ").expect("a key = number line");
    format!(
        "{key} = {}",
        value.trim().parse::<u64>().expect("a number") + 1
    )
}

/// A resolved fact moves with no declaration in the changes file.
fn routine_plant(tree: &Tree) {
    tree.edit_line(PROFILE, "max_output_tokens = ", bump);
}

/// The default moves to another id of its provider that the profile declares
/// (and so the probes cover).
fn default_plant(tree: &Tree) {
    let doc: toml::Table = tree.text(PROFILE).parse().unwrap();
    let default = doc["providers"]["anthropic"]["default_model"]
        .as_str()
        .unwrap()
        .to_owned();
    let other = doc["families"]
        .as_table()
        .unwrap()
        .values()
        .filter(|f| f["provider"].as_str() == Some("anthropic"))
        .flat_map(|f| {
            let versions = f.get("versions").and_then(toml::Value::as_array);
            std::iter::once(f).chain(versions.into_iter().flatten())
        })
        .flat_map(|t| t["declares"].as_array().unwrap().iter())
        .filter_map(toml::Value::as_str)
        .find(|id| *id != default)
        .expect("another declared anthropic id")
        .to_owned();
    tree.edit_line(PROFILE, "default_model = \"", |line| {
        line.replace(&default, &other)
    });
}

fn price_plant(tree: &Tree) {
    tree.edit_line(PRICING, "input_price_micro_per_1k = ", bump);
}

/// The first price row: provider, model, input, output.
fn first_price(tree: &Tree) -> (String, String, i64, i64) {
    let doc: toml::Table = tree.text(PRICING).parse().unwrap();
    let row = &doc["entries"].as_array().unwrap()[0];
    (
        row["provider"].as_str().unwrap().to_owned(),
        row["model"].as_str().unwrap().to_owned(),
        row["input_price_micro_per_1k"].as_integer().unwrap(),
        row["output_price_micro_per_1k"].as_integer().unwrap(),
    )
}

fn price_rows(tree: &Tree) -> usize {
    let doc: toml::Table = tree.text(PRICING).parse().unwrap();
    doc["entries"].as_array().unwrap().len()
}

/// Move the first allowed id of a provider that allows at least two to
/// `retired`.
fn retire_plant(tree: &Tree) {
    let doc: toml::Table = tree.text(CURRENCY).parse().unwrap();
    let (provider, ids) = doc["providers"]
        .as_table()
        .unwrap()
        .iter()
        .find_map(|(provider, entry)| {
            let ids: Vec<String> = entry
                .get("allowed")?
                .as_array()?
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            (ids.len() >= 2).then(|| (provider.clone(), ids))
        })
        .expect("a provider allows two ids");
    tree.plant(CURRENCY, &format!("\"{}\",", ids[0]), "");
    tree.edit(CURRENCY, |text| {
        format!(
            "{text}\n[[providers.{provider}.retired]]\nid = \"{}\"\nreplacement = \"{}\"\n",
            ids[0], ids[1]
        )
    });
}

/// A name, the category it must escalate as, and the plant that causes it.
type Scenario = (&'static str, Category, fn(&Tree));

fn escalation_scenarios() -> Vec<Scenario> {
    vec![
        ("default", Category::Default, default_plant as fn(&Tree)),
        ("price", Category::Price, price_plant as fn(&Tree)),
        ("sampling", Category::Sampling, |t| {
            t.edit_line(PROFILE, "sampling = \"", |line| {
                if line.contains("accepted-unless-thinking") {
                    line.replace("accepted-unless-thinking", "non-default-rejected")
                } else {
                    line.replace("non-default-rejected", "accepted-unless-thinking")
                }
            });
        }),
        ("thinking.default_on", Category::Thinking, |t| {
            t.edit_line(PROFILE, "thinking = {", |line| {
                if line.contains("default_on = false") {
                    line.replace("default_on = false", "default_on = true")
                } else {
                    line.replace("default_on = true", "default_on = false")
                }
            });
        }),
        (
            "allowed id retired",
            Category::Retired,
            retire_plant as fn(&Tree),
        ),
        ("resolved to refused", Category::Refused, |t| {
            // A probed id the profile resolved is no longer covered by any
            // family once its family is gone.
            t.edit(PROFILE, |text| {
                let from = text.find("[families.gpt-terra]").expect("the family");
                let to = text.find("[families.gpt-luna]").expect("the next family");
                format!("{}{}", &text[..from], &text[to..])
            });
        }),
    ]
}

/// How a decision is spoiled, the reason the refusal must give, and the tweak.
type Variant = (&'static str, &'static str, fn(&str, String) -> String);

const NEEDS_DECISION: &str = "needs a decision in";
const NOT_A_PERSON: &str = "has an approver that is empty or not a named person";

fn approver(label: &'static str) -> fn(&str, String) -> String {
    match label {
        "bot" => |f, v| if f == "approver" { "bot".into() } else { v },
        "empty" => |f, v| if f == "approver" { String::new() } else { v },
        "claude" => |f, v| {
            if f == "approver" {
                " Claude ".into()
            } else {
                v
            }
        },
        "omp" => |f, v| if f == "approver" { "OMP".into() } else { v },
        "release bot" => |f, v| {
            if f == "approver" {
                "Release Bot".into()
            } else {
                v
            }
        },
        "assistant" => |f, v| {
            if f == "approver" {
                "Code Assistant".into()
            } else {
                v
            }
        },
        "gpt" => |f, v| if f == "approver" { "GPT-5".into() } else { v },
        "ai" => |f, v| {
            if f == "approver" {
                "AI Reviewer".into()
            } else {
                v
            }
        },
        "example text" => |f, v| {
            if f == "approver" {
                "Full Name".into()
            } else {
                v
            }
        },
        _ => unreachable!("{label}"),
    }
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
        // `from` and `to` text a decision must carry.
        let findings = tree.refused();
        for item in &escalated {
            assert!(
                findings
                    .iter()
                    .any(|f| f.contains(&format!("`{}`", item.key()))
                        && f.contains(&format!("from `{}`", item.from))
                        && f.contains(&format!("to `{}`", item.to))),
                "{name}: {findings:?}"
            );
        }

        // A decision that differs in one matched field, or whose approver is
        // not a person, or who approved before the evidence was captured, is
        // not a decision for this item; each refusal names the item and why.
        let variants: [Variant; 15] = [
            ("to", NEEDS_DECISION, |f, v| {
                if f == "to" {
                    format!("{v} x")
                } else {
                    v
                }
            }),
            ("id", NEEDS_DECISION, |f, v| {
                if f == "id" {
                    format!("{v}-other")
                } else {
                    v
                }
            }),
            ("provider", NEEDS_DECISION, |f, v| {
                if f == "provider" {
                    format!("{v}-other")
                } else {
                    v
                }
            }),
            ("category", NEEDS_DECISION, |f, v| {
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
            (
                "from",
                "has a `from` that is not the change's starting value",
                |f, v| {
                    if f == "from" {
                        format!("{v} x")
                    } else {
                        v
                    }
                },
            ),
            ("bot", NOT_A_PERSON, approver("bot")),
            ("empty", NOT_A_PERSON, approver("empty")),
            ("claude", NOT_A_PERSON, approver("claude")),
            ("omp", NOT_A_PERSON, approver("omp")),
            ("release bot", NOT_A_PERSON, approver("release bot")),
            ("assistant", NOT_A_PERSON, approver("assistant")),
            ("gpt", NOT_A_PERSON, approver("gpt")),
            ("ai", NOT_A_PERSON, approver("ai")),
            ("example text", NOT_A_PERSON, approver("example text")),
            (
                "predates evidence",
                "was approved before its evidence was captured",
                |f, v| {
                    if f == "approved" {
                        "2026-12-15".into()
                    } else {
                        v
                    }
                },
            ),
        ];
        for (label, reason, tweak) in variants {
            tree.decide(&items, tweak);
            let findings = tree.refused();
            for item in &escalated {
                assert!(
                    findings.iter().any(|f| f.starts_with("escalate:")
                        && f.contains(&format!("`{}`", item.key()))
                        && f.contains(reason)),
                    "{name}/{label}: {} lacks `{reason}` in {findings:?}",
                    item.key()
                );
            }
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
fn a_decision_for_one_transition_does_not_approve_another_to_the_same_value() {
    let tree = Tree::real();
    price_plant(&tree);
    let items = tree.declare_all("2026-12-16", "2026-12-17");
    let price = items
        .iter()
        .find(|i| i.category == Category::Price)
        .expect("a price item");

    // A decision from some other starting row to the same `to` is not it.
    tree.decide(&items, |f, v| {
        if f == "from" {
            "input=1 output=1".into()
        } else {
            v
        }
    });
    let findings = tree.refused();
    assert!(
        findings
            .iter()
            .any(|f| f.contains(&format!("`{}`", price.key()))
                && f.contains("has a `from` that is not the change's starting value")),
        "{findings:?}"
    );

    tree.decide(&items, |_, v| v);
    assert_eq!(audit(tree.root()).unwrap().findings, Vec::<String>::new());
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
    for (rel, text) in outputs(tree.root()).unwrap() {
        assert_eq!(tree.text(rel), text, "{rel} is what the files render");
    }
    assert_eq!(
        tree.text(GOLDEN),
        golden_text(&render(tree.root()).unwrap())
    );
    for rel in [EXPECTED, CHANGES] {
        assert!(!has_entries(&tree.text(rel)), "{rel} is reset");
        assert!(tree.text(rel).starts_with('#'), "{rel} keeps its header");
    }
}

#[test]
fn indented_and_crlf_declarations_are_all_removed_and_the_header_kept() {
    type Reshape = fn(&str) -> String;
    let reshapes: [(&str, Reshape); 2] = [
        ("indented", |t| t.replace("\n[[change]]", "\n  [[change]]")),
        ("crlf", |t| t.replace('\n', "\r\n")),
    ];
    for (label, reshape) in reshapes {
        let tree = Tree::real();
        routine_plant(&tree);
        price_plant(&tree);
        let items = tree.declare_all("2026-12-16", "2026-12-17");
        tree.decide(&items, |_, v| v);
        let headers: Vec<String> = [EXPECTED, CHANGES]
            .iter()
            .map(|rel| {
                tree.text(rel)
                    .lines()
                    .take_while(|l| l.starts_with('#') || l.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .collect();
        for rel in [EXPECTED, CHANGES] {
            tree.edit(rel, reshape);
            assert!(has_entries(&tree.text(rel)), "{label}: {rel} has entries");
        }
        tree.regenerated();
        for (rel, header) in [EXPECTED, CHANGES].iter().zip(&headers) {
            let text = tree.text(rel);
            assert!(!has_entries(&text), "{label}: {rel} is reset: {text}");
            assert!(!text.contains('\r'), "{label}: {rel} is normalised");
            assert_eq!(
                text.trim_end(),
                header.trim_end(),
                "{label}: {rel} keeps exactly its header"
            );
        }
    }
}

#[test]
fn an_undeclared_change_refuses_regeneration_and_writes_nothing() {
    let tree = Tree::real();
    routine_plant(&tree);
    let golden = serde_json::from_str(&tree.text(GOLDEN)).unwrap();
    let moved = changes(&golden, &render(tree.root()).unwrap());
    assert!(!moved.is_empty(), "the plant moved the resolved facts");
    let findings = tree.refused();
    for change in &moved {
        assert!(
            findings
                .iter()
                .any(|f| f.contains("unexpected") && f.contains(&format!("`{}`", change.key))),
            "{}: {findings:?}",
            change.key
        );
    }

    // A change the golden cannot see is just as undeclared.
    let tree = Tree::real();
    price_plant(&tree);
    let (provider, model, ..) = first_price(&tree);
    tree.decide(&classify(tree.root()).unwrap(), |_, v| v);
    let findings = tree.refused();
    assert!(
        findings
            .iter()
            .any(|f| f.contains(&format!("unexpected price change of `{provider}/{model}`"))),
        "{findings:?}"
    );
}

#[test]
fn a_declared_change_that_did_not_occur_refuses_regeneration() {
    let tree = Tree::real();
    let (provider, model, input, output) = first_price(&tree);
    tree.evidence("2026-12-16", &provider);
    tree.write(
        CHANGES,
        &format!(
            "{}\n[[change]]\nprovider = \"{provider}\"\nid = \"{model}\"\ncategory = \"price\"\nfrom = \"input={input} output={output}\"\nto = \"input={} output={output}\"\nreason = \"stale\"\nreviewed = \"2026-12-17\"\nevidence = \"2026-12-16-{provider}\"\n",
            tree.text(CHANGES),
            input + 20
        ),
    );
    let findings = tree.refused();
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert!(
        findings[0].contains(&format!(
            "declares a price change of `{provider}/{model}` that did not occur"
        )),
        "{findings:?}"
    );
}

#[test]
fn price_keys_must_be_canonical_and_unique() {
    let tree = Tree::real();
    // The first model id gains a trailing space inside its quotes.
    tree.edit_line(PRICING, "model = \"", |line| {
        format!("{} \"", line.trim_end().trim_end_matches('"'))
    });
    let findings = tree.refused();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("entry 0 `model` is empty or has surrounding whitespace")),
        "{findings:?}"
    );

    let tree = Tree::real();
    let (provider, model, input, output) = first_price(&tree);
    let rows = price_rows(&tree);
    tree.edit(PRICING, |text| {
        format!(
            "{text}\n[[entries]]\nprovider = \"{provider}\"\nmodel = \"{model}\"\ninput_price_micro_per_1k = {input}\noutput_price_micro_per_1k = {output}\n"
        )
    });
    let findings = tree.refused();
    assert!(
        findings.iter().any(|f| f.contains(&format!(
            "entry {rows} repeats the provider and model of an earlier entry"
        ))),
        "{findings:?}"
    );
}

#[test]
fn a_toml_error_names_the_position_and_never_the_text() {
    let tree = Tree::real();
    tree.write(DECISIONS, "approver = \"SECRET-TEXT\nref = 1\n");
    let findings = tree.refused();
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert!(
        findings[0].starts_with(&format!("{DECISIONS}: is not valid TOML at line")),
        "{findings:?}"
    );
    assert!(!findings[0].contains("SECRET-TEXT"), "{findings:?}");
}

#[test]
fn bad_evidence_is_refused_for_the_stated_reason() {
    type Spoil = fn(&Tree);
    let spoilers: [(&str, &str, Spoil); 14] = [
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
        (
            "golden reviewed is not a calendar date",
            "`reviewed` that is not a calendar date",
            |t| {
                t.plant_all(
                    EXPECTED,
                    "reviewed = \"2026-12-17\"",
                    "reviewed = \"2026-99-99\"",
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
        ("url without a host", "is not an https URL", |t| {
            t.plant(
                &format!("{EVIDENCE_DIR}/2026-12-16-anthropic.toml"),
                "https://vendor.example/docs/models",
                "https://?",
            );
        }),
        ("url with an empty host", "is not an https URL", |t| {
            t.plant(
                &format!("{EVIDENCE_DIR}/2026-12-16-anthropic.toml"),
                "https://vendor.example/docs/models",
                "https://:443/docs",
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
        ("oversize file", "is larger than 256 KiB", |t| {
            let rel = format!("{EVIDENCE_DIR}/2026-12-16-anthropic.toml");
            t.edit(&rel, |text| format!("{text}# {}\n", "x".repeat(300 * 1024)));
        }),
        ("not UTF-8", "is not UTF-8 text", |t| {
            fs::write(
                t.root()
                    .join(EVIDENCE_DIR)
                    .join("2026-12-16-anthropic.toml"),
                [0xff, 0xfe, b'\n'],
            )
            .unwrap();
        }),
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

#[cfg(unix)]
#[test]
fn evidence_cannot_leave_the_repository_or_be_anything_but_a_regular_file() {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::symlink;

    let outside = tempfile::tempdir().unwrap();
    let stem = "2026-12-16-anthropic";
    let prepared = || {
        let tree = Tree::real();
        routine_plant(&tree);
        tree.declare_all("2026-12-16", "2026-12-17");
        tree
    };

    // A symlinked evidence file, even to valid evidence, is not evidence.
    let tree = prepared();
    let file = tree.root().join(EVIDENCE_DIR).join(format!("{stem}.toml"));
    fs::write(
        outside.path().join("evidence.toml"),
        fs::read_to_string(&file).unwrap(),
    )
    .unwrap();
    fs::remove_file(&file).unwrap();
    symlink(outside.path().join("evidence.toml"), &file).unwrap();
    let findings = tree.refused();
    assert!(
        findings
            .iter()
            .any(|f| f.contains(&format!("{stem}.toml: is not a regular file"))),
        "{findings:?}"
    );

    // A symlinked evidence directory that leaves the repository is refused.
    let tree = prepared();
    let moved = outside.path().join("dir");
    fs::create_dir_all(&moved).unwrap();
    let dir = tree.root().join(EVIDENCE_DIR);
    for entry in fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        fs::copy(&path, moved.join(path.file_name().unwrap())).unwrap();
    }
    fs::remove_dir_all(&dir).unwrap();
    symlink(&moved, &dir).unwrap();
    let findings = tree.refused();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("resolves outside the repository")),
        "{findings:?}"
    );

    // A snapshot that is a symlink out of the repository is not a file in it.
    let tree = prepared();
    fs::write(outside.path().join("page.html"), "<html></html>").unwrap();
    fs::create_dir_all(tree.root().join("docs")).unwrap();
    symlink(
        outside.path().join("page.html"),
        tree.root().join("docs/link.html"),
    )
    .unwrap();
    tree.plant(
        &format!("{EVIDENCE_DIR}/{stem}.toml"),
        &format!("snapshot = \"{PROFILE}\""),
        "snapshot = \"docs/link.html\"",
    );
    let findings = tree.refused();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("`snapshot` is not a file in the repository")),
        "{findings:?}"
    );

    // A file name that is not UTF-8 is reported, not an abort.
    let tree = prepared();
    let name = std::ffi::OsStr::from_bytes(b"2026-12-16-\xff.toml");
    fs::write(tree.root().join(EVIDENCE_DIR).join(name), "provider = 1\n").unwrap();
    let findings = tree.refused();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("has a file name that is not UTF-8")),
        "{findings:?}"
    );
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
    const MOVED: &str = "2030-01-02";
    let plant = |tree: &Tree| {
        tree.edit_line(PROFILE, "verified = \"", |_| {
            format!("verified = \"{MOVED}\"")
        });
    };
    let tree = Tree::real();
    plant(&tree);
    tree.declare_all("2029-12-31", "2030-01-03");
    let findings = tree.refused();
    assert!(
        findings.iter().any(|f| f.contains("moves `verified`")),
        "{findings:?}"
    );

    let tree = Tree::real();
    plant(&tree);
    tree.declare_all(MOVED, "2030-01-03");
    tree.regenerated();
}

#[test]
fn a_held_lock_refuses_regeneration_and_is_left_alone() {
    let tree = Tree::real();
    routine_plant(&tree);
    tree.declare_all("2026-12-16", "2026-12-17");
    tree.write(LOCK, "");
    let findings = tree.refused();
    assert!(
        findings
            .iter()
            .any(|f| f.contains("another regeneration holds the lock")),
        "{findings:?}"
    );
    assert!(tree.root().join(LOCK).exists(), "the holder's lock stays");
}

#[test]
fn a_failed_install_restores_every_file_and_leaves_no_staging() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let names = ["xtask/a.txt", "xtask/b.txt", "xtask/c.txt", "xtask/d.txt"];
    fs::create_dir_all(root.join("xtask")).unwrap();
    for rel in [names[0], names[1], names[3]] {
        fs::write(root.join(rel), format!("old {rel}")).unwrap();
    }
    // The third output is a non-empty directory: replacing it fails after the
    // first two replacements have been made.
    fs::create_dir_all(root.join(names[2])).unwrap();
    fs::write(root.join(names[2]).join("keep"), "kept").unwrap();

    let new: Vec<(&str, String)> = names
        .iter()
        .map(|rel| (*rel, format!("new {rel}")))
        .collect();
    let before = listing(root);
    let error = install(root, &new).expect_err("replacing a directory fails");
    assert!(error.contains("xtask/c.txt"), "{error}");
    for rel in [names[0], names[1], names[3]] {
        assert_eq!(
            fs::read_to_string(root.join(rel)).unwrap(),
            format!("old {rel}"),
            "{rel} is as it was"
        );
    }
    assert_eq!(
        fs::read_to_string(root.join(names[2]).join("keep")).unwrap(),
        "kept"
    );
    assert_eq!(listing(root), before, "no staging directory is left behind");

    // The same call succeeds once nothing is in the way.
    fs::remove_dir_all(root.join(names[2])).unwrap();
    install(root, &new).expect("installs");
    for rel in names {
        assert_eq!(
            fs::read_to_string(root.join(rel)).unwrap(),
            format!("new {rel}")
        );
    }
    assert_eq!(listing(root), before);
}

/// The files whose bytes differ between `before` and now, by name only.
fn changed_files(root: &Path, before: &[(&'static str, String)]) -> Vec<&'static str> {
    before
        .iter()
        .filter(|(rel, text)| fs::read_to_string(root.join(rel)).unwrap() != *text)
        .map(|(rel, _)| *rel)
        .collect()
}

/// The steward's write step: regenerate `root`, or panic on a refusal, and name
/// the files it rewrote. A tree already in steady state rewrites nothing.
fn regenerate_and_report(root: &Path) -> Vec<&'static str> {
    let before: Vec<(&'static str, String)> = WRITTEN
        .iter()
        .map(|rel| (*rel, fs::read_to_string(root.join(rel)).unwrap()))
        .collect();
    if let Err(findings) = regenerate(root) {
        panic!("regeneration refused:\n{}", findings.join("\n"));
    }
    changed_files(root, &before)
}

#[test]
fn the_write_helper_succeeds_and_names_the_files_a_declared_change_rewrote() {
    let tree = Tree::real();
    routine_plant(&tree);
    tree.declare_all("2026-12-16", "2026-12-17");
    let golden_before = tree.text(GOLDEN);
    let decisions_before = tree.text(DECISIONS);

    let rewritten = regenerate_and_report(tree.root());

    assert!(rewritten.contains(&GOLDEN), "{rewritten:?}");
    assert!(rewritten.contains(&EXPECTED), "{rewritten:?}");
    assert!(!rewritten.contains(&DECISIONS), "{rewritten:?}");
    assert_ne!(tree.text(GOLDEN), golden_before);
    assert_eq!(
        tree.text(GOLDEN),
        golden_text(&render(tree.root()).unwrap())
    );
    assert_eq!(tree.text(DECISIONS), decisions_before);
    let report = audit(tree.root()).unwrap();
    assert!(report.findings.is_empty(), "{:?}", report.findings);
    assert!(report.items.is_empty(), "{:?}", report.items);
}

/// The read-only audit of the real tree: findings first, printed so the steward
/// can read them, before anything else is judged.
#[test]
fn steward_audit_real_tree() {
    let report = audit(&real_root()).expect("audits");
    for finding in &report.findings {
        println!("finding: {finding}");
    }
    for item in &report.items {
        println!(
            "item: {} {} `{}` from `{}` to `{}` ({:?})",
            item.category.name(),
            item.provider,
            item.id,
            item.from,
            item.to,
            item.class
        );
    }
    assert!(
        report.findings.is_empty(),
        "{} finding(s), listed above",
        report.findings.len()
    );
}

#[test]
fn the_real_tree_is_in_steady_state() {
    let root = real_root();
    let report = audit(&root).expect("audits");
    assert!(report.findings.is_empty(), "{:?}", report.findings);
    assert!(report.items.is_empty(), "{:?}", report.items);

    // What regeneration would write, prepared without writing, is what is
    // checked in; only names are reported.
    let stale: Vec<&str> = outputs(&root)
        .expect("prepares")
        .into_iter()
        .filter(|(rel, text)| fs::read_to_string(root.join(rel)).unwrap() != *text)
        .map(|(rel, _)| rel)
        .collect();
    assert!(
        stale.is_empty(),
        "files that differ from what the current inputs render: {stale:?}"
    );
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

/// The steward's write step, run by hand on the real tree: it regenerates from
/// the declared and approved changes and reports which files it rewrote. It
/// fails only when regeneration refuses.
#[test]
#[ignore = "writes the real tree; run explicitly by the steward"]
fn steward_regenerate_real_tree() {
    let rewritten = regenerate_and_report(&real_root());
    if rewritten.is_empty() {
        println!("nothing to rewrite: the tree was already in steady state");
    }
    for rel in rewritten {
        println!("rewrote {rel}");
    }
}
