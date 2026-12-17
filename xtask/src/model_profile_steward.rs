//! The steward's side of the reviewed model profile.
//!
//! `model_profile_diff` fails on any undeclared change of what the profile
//! resolves, but the golden does not see everything that matters: provider
//! default models, price rows and the allow-list and retirements live in other
//! files. This module keeps a second checked-in snapshot of those
//! (`xtask/model-profile-steward-baseline.json`), classifies every difference
//! between the snapshots and the current files, and regenerates the golden and
//! the snapshot together, only when every difference is declared with dated
//! evidence and every `escalate` item carries a recorded human approval.
//!
//! Evidence is supplied by the steward as repo-local files and is validated for
//! shape and calendar dates only: no clock is read and no socket is opened, so
//! the verdict is a pure function of the checked-in files. The decision file is
//! only ever read; nothing here can approve an escalation.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};
use std::sync::LazyLock;

use serde_json::{json, Value};

use crate::model_profile_diff::{self as diff, Resolved};

pub const PRICING: &str = "xtask/provider-pricing.toml";
pub const BASELINE: &str = "xtask/model-profile-steward-baseline.json";
pub const CHANGES: &str = "xtask/model-profile-steward-changes.toml";
pub const DECISIONS: &str = "xtask/model-profile-steward-decisions.toml";
pub const EVIDENCE_DIR: &str = "xtask/model-profile-evidence";

/// Approver labels that name a mechanism, not a person.
const NOT_A_PERSON: [&str; 8] = [
    "auto", "bot", "ci", "steward", "tool", "agent", "claude", "omp",
];

/// What kind of difference an item is. The first three are invisible to the
/// golden and are declared in `CHANGES`; the rest are visible in it and are
/// declared in `diff::EXPECTED`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    Default,
    Price,
    Retired,
    Sampling,
    Thinking,
    Refused,
    Facts,
}

impl Category {
    pub fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Price => "price",
            Self::Retired => "retired",
            Self::Sampling => "sampling",
            Self::Thinking => "thinking",
            Self::Refused => "refused",
            Self::Facts => "facts",
        }
    }

    fn declarable(text: &str) -> Option<Self> {
        match text {
            "default" => Some(Self::Default),
            "price" => Some(Self::Price),
            "retired" => Some(Self::Retired),
            _ => None,
        }
    }

    fn in_changes_file(self) -> bool {
        matches!(self, Self::Default | Self::Price | Self::Retired)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Escalate,
    Routine,
}

/// One classified difference. `to` is the text a decision must repeat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub provider: String,
    pub id: String,
    pub category: Category,
    pub from: String,
    pub to: String,
    pub class: Class,
}

impl Item {
    pub fn key(&self) -> String {
        format!("{}/{}", self.provider, self.id)
    }
}

#[derive(Debug, Default)]
pub struct Report {
    /// One line per problem, each naming the `provider/id` it concerns.
    pub findings: Vec<String>,
    pub items: Vec<Item>,
}

/// `YYYY-MM-DD` naming a real calendar day. Leap years follow the Gregorian
/// rule; there is no notion of today.
pub fn valid_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let number = |range: std::ops::Range<usize>| {
        text.get(range)
            .filter(|t| t.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|t| t.parse::<u32>().ok())
    };
    let (Some(year), Some(month), Some(day)) = (number(0..4), number(5..7), number(8..10)) else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    year >= 1 && (1..=days).contains(&day)
}

/// Parse without echoing the source: a toml error's `Display` quotes the
/// offending line, which for steward-supplied files may carry anything.
fn parse(text: &str, rel: &str) -> Result<toml::Table, String> {
    text.parse::<toml::Table>()
        .map_err(|e| format!("{rel}: {}", e.message()))
}

fn field<'a>(entry: &'a toml::Value, name: &str) -> Option<&'a str> {
    entry
        .get(name)
        .and_then(toml::Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

fn entries<'a>(doc: &'a toml::Table, name: &str) -> impl Iterator<Item = &'a toml::Value> {
    doc.get(name)
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
}

fn sorted(ids: Vec<String>) -> Vec<String> {
    ids.into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

// ---------------------------------------------------------------- snapshot

fn price_row(entry: &toml::Value, index: usize) -> Result<(String, Value), String> {
    let missing = |name: &str| format!("{PRICING}: entry {index} needs `{name}`");
    let price = |name: &str| {
        entry
            .get(name)
            .and_then(toml::Value::as_integer)
            .ok_or_else(|| missing(name))
    };
    Ok((
        format!(
            "{}/{}",
            field(entry, "provider").ok_or_else(|| missing("provider"))?,
            field(entry, "model").ok_or_else(|| missing("model"))?
        ),
        json!({
            "input_price_micro_per_1k": price("input_price_micro_per_1k")?,
            "output_price_micro_per_1k": price("output_price_micro_per_1k")?,
        }),
    ))
}

/// The facts the golden cannot show, plus the pinned facts of every resolved
/// probe, keyed and sorted.
fn snapshot(root: &Path, resolved: &Resolved) -> Result<Value, String> {
    let profile = diff::table(&diff::read(root, diff::PROFILE)?, diff::PROFILE)?;
    let defaults: BTreeMap<String, String> = profile
        .get("providers")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
        .filter_map(|(provider, entry)| {
            field(entry, "default_model").map(|m| (provider.clone(), m.to_owned()))
        })
        .collect();

    let pricing = diff::table(&diff::read(root, PRICING)?, PRICING)?;
    let prices = entries(&pricing, "entries")
        .enumerate()
        .map(|(i, entry)| price_row(entry, i))
        .collect::<Result<BTreeMap<_, _>, _>>()?;

    let currency = diff::table(&diff::read(root, diff::CURRENCY)?, diff::CURRENCY)?;
    let mut allowed = BTreeMap::new();
    let mut retired = BTreeMap::new();
    for (provider, entry) in currency
        .get("providers")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
    {
        allowed.insert(
            provider.clone(),
            sorted(diff::strings(entry.get("allowed"))),
        );
        let ids = entry
            .get("retired")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|r| field(r, "id").map(str::to_owned))
            .collect();
        retired.insert(provider.clone(), sorted(ids));
    }

    let pinned: BTreeMap<&String, Value> = resolved
        .iter()
        .filter(|(_, v)| v["result"] == "resolved")
        .map(|(key, v)| {
            (
                key,
                json!({
                    "sampling": v["facts"].get("sampling").cloned().unwrap_or(Value::Null),
                    "thinking": v["facts"].get("thinking").cloned().unwrap_or(Value::Null),
                }),
            )
        })
        .collect();

    Ok(json!({
        "allowed": allowed,
        "defaults": defaults,
        "pinned": pinned,
        "prices": prices,
        "retired": retired,
    }))
}

fn snapshot_text(value: &Value) -> String {
    let mut text = serde_json::to_string_pretty(value).expect("values serialize");
    text.push('\n');
    text
}

/// The baseline the current files render, as it would be checked in.
pub fn baseline_text(root: &Path) -> Result<String, String> {
    Ok(snapshot_text(&snapshot(root, &diff::render(root)?)?))
}

fn read_baseline(root: &Path) -> Result<Value, String> {
    serde_json::from_str(&diff::read(root, BASELINE)?).map_err(|e| format!("{BASELINE}: {e}"))
}

// ---------------------------------------------------------- classification

fn item(
    provider: &str,
    id: &str,
    category: Category,
    from: String,
    to: String,
    class: Class,
) -> Item {
    Item {
        provider: provider.to_owned(),
        id: id.to_owned(),
        category,
        from,
        to,
        class,
    }
}

fn map<'a>(value: &'a Value, name: &str) -> &'a serde_json::Map<String, Value> {
    static EMPTY: LazyLock<serde_json::Map<String, Value>> = LazyLock::new(Default::default);
    value.get(name).and_then(Value::as_object).unwrap_or(&EMPTY)
}

fn id_set(value: &Value, section: &str, provider: &str) -> BTreeSet<String> {
    map(value, section)
        .get(provider)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}

fn price_text(row: Option<&Value>) -> String {
    row.map_or_else(
        || "absent".to_owned(),
        |r| {
            format!(
                "input={} output={}",
                r["input_price_micro_per_1k"], r["output_price_micro_per_1k"]
            )
        },
    )
}

fn split(key: &str) -> (&str, &str) {
    key.split_once('/').unwrap_or((key, ""))
}

/// Every difference between the checked-in baseline and golden and the files
/// as they stand, each with exactly one class. The class is a function of the
/// files alone.
pub fn classify(root: &Path) -> Result<Vec<Item>, String> {
    let current_resolved = diff::render(root)?;
    let current = snapshot(root, &current_resolved)?;
    let base = read_baseline(root)?;
    let golden = diff::read_golden(root)?;
    let mut out = Vec::new();

    let (old, new) = (map(&base, "defaults"), map(&current, "defaults"));
    for provider in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
        let (from, to) = (old.get(provider), new.get(provider));
        if from != to {
            out.push(item(
                provider,
                "default_model",
                Category::Default,
                from.map_or_else(|| "absent".to_owned(), value_text),
                to.map_or_else(|| "absent".to_owned(), value_text),
                Class::Escalate,
            ));
        }
    }

    let (old, new) = (map(&base, "prices"), map(&current, "prices"));
    for key in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
        let (from, to) = (old.get(key), new.get(key));
        if from != to {
            let (provider, model) = split(key);
            out.push(item(
                provider,
                model,
                Category::Price,
                price_text(from),
                if to.is_none() {
                    "removed".to_owned()
                } else {
                    price_text(to)
                },
                Class::Escalate,
            ));
        }
    }

    let providers: BTreeSet<&String> = ["allowed", "retired"]
        .iter()
        .flat_map(|s| map(&base, s).keys().chain(map(&current, s).keys()))
        .collect();
    for provider in providers {
        let state = |snap: &Value, id: &str| {
            if id_set(snap, "retired", provider).contains(id) {
                "retired"
            } else if id_set(snap, "allowed", provider).contains(id) {
                "allowed"
            } else {
                "unlisted"
            }
        };
        let ids: BTreeSet<String> = ["allowed", "retired"]
            .iter()
            .flat_map(|s| {
                id_set(&base, s, provider)
                    .into_iter()
                    .chain(id_set(&current, s, provider))
            })
            .collect();
        for id in ids {
            let (from, to) = (state(&base, &id), state(&current, &id));
            // An id that only becomes allowed is a new probe, so the golden
            // already shows it.
            if from == to || (from == "unlisted" && to == "allowed") {
                continue;
            }
            let class = if to == "retired" || (from == "allowed" && to == "unlisted") {
                Class::Escalate
            } else {
                Class::Routine
            };
            out.push(item(
                provider,
                &id,
                Category::Retired,
                from.to_owned(),
                to.to_owned(),
                class,
            ));
        }
    }

    let (old, new) = (map(&base, "pinned"), map(&current, "pinned"));
    for (key, before) in old {
        let Some(after) = new.get(key) else { continue };
        let (provider, id) = split(key);
        for (name, category) in [
            ("sampling", Category::Sampling),
            ("thinking", Category::Thinking),
        ] {
            if before[name] != after[name] {
                out.push(item(
                    provider,
                    id,
                    category,
                    value_text(&before[name]),
                    value_text(&after[name]),
                    Class::Escalate,
                ));
            }
        }
    }

    for (key, before) in &golden {
        if before["result"] == "resolved"
            && current_resolved
                .get(key)
                .is_some_and(|after| after["result"] == "refused")
        {
            let (provider, id) = split(key);
            out.push(item(
                provider,
                id,
                Category::Refused,
                "resolved".to_owned(),
                "refused".to_owned(),
                Class::Escalate,
            ));
        }
    }

    // Every other golden difference is routine, once per id.
    let escalated: BTreeSet<String> = out
        .iter()
        .filter(|i| i.class == Class::Escalate && !i.category.in_changes_file())
        .map(Item::key)
        .collect();
    for change in diff::changes(&golden, &current_resolved) {
        if !escalated.contains(&change.key) {
            let (provider, id) = split(&change.key);
            out.push(item(
                provider,
                id,
                Category::Facts,
                String::new(),
                change.kind.name().to_owned(),
                Class::Routine,
            ));
        }
    }

    out.sort_by(|a, b| (&a.provider, &a.id, a.category).cmp(&(&b.provider, &b.id, b.category)));
    Ok(out)
}

// ---------------------------------------------------------------- evidence

struct Evidence {
    provider: String,
    captured: String,
}

fn safe_name(name: &str) -> &str {
    if !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        name
    } else {
        "<file with an unprintable name>"
    }
}

fn repo_local(path: &str) -> bool {
    Path::new(path)
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
        && !path.is_empty()
}

/// Shape and dates of one evidence file; reasons name fields, never values.
fn validate_evidence(
    root: &Path,
    stem: &str,
    text: &str,
    providers: &BTreeSet<String>,
) -> Result<Evidence, String> {
    let doc = parse(text, "evidence").map_err(|e| e.replacen("evidence: ", "", 1))?;
    let value = toml::Value::Table(doc.clone());
    let provider = field(&value, "provider").ok_or("needs a non-empty `provider`")?;
    if !providers.contains(provider) {
        return Err("`provider` is not one the profile declares".to_owned());
    }
    let captured = field(&value, "captured").ok_or("needs a non-empty `captured`")?;
    if !valid_date(captured) {
        return Err("`captured` is not a calendar date YYYY-MM-DD".to_owned());
    }
    if stem.get(..10) != Some(captured) {
        return Err("the file name date differs from `captured`".to_owned());
    }
    if stem.get(10..) != Some(&format!("-{provider}")) {
        return Err("the file name is not <captured>-<provider>".to_owned());
    }
    let mut sources = entries(&doc, "source").peekable();
    if sources.peek().is_none() {
        return Err("needs at least one [[source]]".to_owned());
    }
    for (i, source) in sources.enumerate() {
        let url = field(source, "url").ok_or_else(|| format!("source {i} needs a `url`"))?;
        let host = url.strip_prefix("https://").unwrap_or_default();
        if host.is_empty() || host.starts_with('/') || url.contains(char::is_whitespace) {
            return Err(format!("source {i} `url` is not an https URL"));
        }
        if let Some(snapshot) = source.get("snapshot") {
            let path = snapshot
                .as_str()
                .filter(|p| repo_local(p))
                .ok_or_else(|| format!("source {i} `snapshot` is not a repo-local path"))?;
            if !root.join(path).is_file() {
                return Err(format!(
                    "source {i} `snapshot` is not a file in the repository"
                ));
            }
        }
        if source.get("note").is_some_and(|n| !n.is_str()) {
            return Err(format!("source {i} `note` is not text"));
        }
    }
    Ok(Evidence {
        provider: provider.to_owned(),
        captured: captured.to_owned(),
    })
}

/// Every evidence file in the directory by stem. A missing directory is an
/// empty set.
fn load_evidence(
    root: &Path,
    providers: &BTreeSet<String>,
) -> Result<BTreeMap<String, Result<Evidence, String>>, String> {
    let dir = root.join(EVIDENCE_DIR);
    let mut out = BTreeMap::new();
    let Ok(read) = std::fs::read_dir(&dir) else {
        return Ok(out);
    };
    for entry in read {
        let path = entry.map_err(|e| format!("{EVIDENCE_DIR}: {e}"))?.path();
        let Some(stem) = path
            .extension()
            .is_some_and(|e| e == "toml")
            .then(|| path.file_stem().and_then(|s| s.to_str()))
            .flatten()
        else {
            continue;
        };
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{EVIDENCE_DIR}: {e}"))?;
        out.insert(
            stem.to_owned(),
            validate_evidence(root, stem, &text, providers),
        );
    }
    Ok(out)
}

// ------------------------------------------------------------ declarations

struct Declared {
    provider: String,
    id: String,
    category: Category,
    from: String,
    to: String,
    reviewed: String,
    evidence: Option<String>,
}

/// The entries of `CHANGES`.
fn declarations(root: &Path) -> Result<Vec<Declared>, String> {
    let doc = parse(&diff::read(root, CHANGES)?, CHANGES)?;
    entries(&doc, "change")
        .enumerate()
        .map(|(i, entry)| {
            let need = |name: &str| {
                field(entry, name)
                    .map(str::to_owned)
                    .ok_or_else(|| format!("{CHANGES}: change {i} needs a non-empty `{name}`"))
            };
            let category = Category::declarable(&need("category")?).ok_or_else(|| {
                format!("{CHANGES}: change {i} `category` is not default, price or retired")
            })?;
            let reviewed = need("reviewed")?;
            if !valid_date(&reviewed) {
                return Err(format!(
                    "{CHANGES}: change {i} `reviewed` is not a YYYY-MM-DD date"
                ));
            }
            need("reason")?;
            Ok(Declared {
                provider: need("provider")?,
                id: need("id")?,
                category,
                from: need("from")?,
                to: need("to")?,
                reviewed,
                evidence: field(entry, "evidence").map(str::to_owned),
            })
        })
        .collect()
}

/// `(provider/id, reviewed, evidence)` of each golden declaration; the entries
/// themselves were already validated by `diff::expected`.
fn golden_declarations(root: &Path) -> Result<Vec<(String, String, Option<String>)>, String> {
    let doc = parse(&diff::read(root, diff::EXPECTED)?, diff::EXPECTED)?;
    Ok(entries(&doc, "change")
        .map(|entry| {
            (
                format!(
                    "{}/{}",
                    field(entry, "provider").unwrap_or_default(),
                    field(entry, "id").unwrap_or_default()
                ),
                field(entry, "reviewed").unwrap_or_default().to_owned(),
                field(entry, "evidence").map(str::to_owned),
            )
        })
        .collect())
}

fn check_evidence(
    findings: &mut Vec<String>,
    evidence: &BTreeMap<String, Result<Evidence, String>>,
    who: &str,
    provider: &str,
    reviewed: &str,
    stem: Option<&str>,
) {
    let Some(stem) = stem else {
        findings.push(format!("{who} needs an `evidence` file stem"));
        return;
    };
    match evidence.get(stem) {
        None => findings.push(format!(
            "{who} names evidence that is not a file in {EVIDENCE_DIR}"
        )),
        Some(Err(_)) => findings.push(format!("{who} names evidence that does not validate")),
        Some(Ok(found)) if found.provider != provider => {
            findings.push(format!("{who} names evidence of another provider"));
        }
        Some(Ok(found)) if found.captured.as_str() > reviewed => {
            findings.push(format!(
                "{who} names evidence captured after it was reviewed"
            ));
        }
        Some(Ok(_)) => {}
    }
}

// --------------------------------------------------------------- decisions

struct Decision {
    provider: String,
    id: String,
    category: String,
    to: String,
    approver: String,
    approved: String,
}

fn is_person(approver: &str) -> bool {
    let label = approver.trim().to_ascii_lowercase();
    !label.is_empty() && !NOT_A_PERSON.contains(&label.as_str())
}

fn decisions(root: &Path, findings: &mut Vec<String>) -> Result<Vec<Decision>, String> {
    let doc = parse(&diff::read(root, DECISIONS)?, DECISIONS)?;
    let mut out = Vec::new();
    for (i, entry) in entries(&doc, "decision").enumerate() {
        let text = |name: &str| field(entry, name).map(str::to_owned);
        let parsed = (|| {
            let approved = text("approved").filter(|d| valid_date(d))?;
            text("ref")?;
            Some(Decision {
                provider: text("provider")?,
                id: text("id")?,
                category: text("category")?,
                to: text("to")?,
                // An empty approver is kept so the refusal can say so.
                approver: entry
                    .get("approver")
                    .and_then(toml::Value::as_str)?
                    .to_owned(),
                approved,
            })
        })();
        match parsed {
            Some(decision) => out.push(decision),
            None => findings.push(format!(
                "{DECISIONS}: decision {i} needs provider, id, category, to, approver, a YYYY-MM-DD `approved` and a `ref`"
            )),
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------- audit

/// The resolved-facts diff findings plus the steward's: every difference declared with valid
/// dated evidence, every declaration occurred, and every `escalate` item
/// approved by a named human. Empty findings mean regeneration may proceed.
pub fn audit(root: &Path) -> Result<Report, String> {
    let mut findings = diff::audit(root)?.findings;
    let items = classify(root)?;

    let profile = diff::table(&diff::read(root, diff::PROFILE)?, diff::PROFILE)?;
    let providers: BTreeSet<String> = profile
        .get("providers")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
        .map(|(p, _)| p.clone())
        .collect();
    let evidence = load_evidence(root, &providers)?;
    for (stem, found) in &evidence {
        if let Err(reason) = found {
            findings.push(format!("{EVIDENCE_DIR}/{}.toml: {reason}", safe_name(stem)));
        }
    }

    let declared = declarations(root)?;
    let golden = golden_declarations(root)?;
    for d in &declared {
        let who = format!(
            "{CHANGES} {} change of `{}/{}`",
            d.category.name(),
            d.provider,
            d.id
        );
        check_evidence(
            &mut findings,
            &evidence,
            &who,
            &d.provider,
            &d.reviewed,
            d.evidence.as_deref(),
        );
    }
    for (key, reviewed, stem) in &golden {
        let who = format!("{} change of `{key}`", diff::EXPECTED);
        check_evidence(
            &mut findings,
            &evidence,
            &who,
            split(key).0,
            reviewed,
            stem.as_deref(),
        );
    }

    for i in items.iter().filter(|i| i.category.in_changes_file()) {
        let matches = |d: &Declared| {
            (&d.provider, &d.id, d.category, &d.from, &d.to)
                == (&i.provider, &i.id, i.category, &i.from, &i.to)
        };
        if !declared.iter().any(matches) {
            findings.push(format!(
                "unexpected {} change of `{}` from `{}` to `{}`: declare it in {CHANGES} or restore the file",
                i.category.name(),
                i.key(),
                i.from,
                i.to
            ));
        }
    }
    for d in &declared {
        let occurred = items.iter().any(|i| {
            (&i.provider, &i.id, i.category, &i.from, &i.to)
                == (&d.provider, &d.id, d.category, &d.from, &d.to)
        });
        if !occurred {
            findings.push(format!(
                "{CHANGES} declares a {} change of `{}/{}` that did not occur",
                d.category.name(),
                d.provider,
                d.id
            ));
        }
    }

    // A moved `verified` date must be one an evidence file was captured on.
    let current = diff::render(root)?;
    for (key, before) in &diff::read_golden(root)? {
        let Some(after) = current.get(key) else {
            continue;
        };
        if before["result"] == "resolved"
            && after["result"] == "resolved"
            && before["verified"] != after["verified"]
        {
            let provider = split(key).0;
            let backed = evidence.values().flatten().any(|e| {
                e.provider == provider && after["verified"].as_str() == Some(e.captured.as_str())
            });
            if !backed {
                findings.push(format!(
                    "`{key}` moves `verified` to a date no {provider} evidence file was captured on"
                ));
            }
        }
    }

    let recorded = decisions(root, &mut findings)?;
    for i in items.iter().filter(|i| i.class == Class::Escalate) {
        let stem = declared
            .iter()
            .find(|d| (&d.provider, &d.id, d.category) == (&i.provider, &i.id, i.category))
            .and_then(|d| d.evidence.clone())
            .or_else(|| {
                golden
                    .iter()
                    .find(|(key, ..)| *key == i.key())
                    .and_then(|(_, _, stem)| stem.clone())
            });
        let captured = stem.and_then(|s| {
            evidence
                .get(&s)
                .and_then(|e| e.as_ref().ok())
                .map(|e| e.captured.clone())
        });
        let candidates: Vec<&Decision> = recorded
            .iter()
            .filter(|d| {
                (&d.provider, &d.id, d.category.as_str(), &d.to)
                    == (&i.provider, &i.id, i.category.name(), &i.to)
            })
            .collect();
        let dated = |d: &Decision| captured.as_ref().is_none_or(|c| d.approved >= *c);
        if candidates
            .iter()
            .any(|d| is_person(&d.approver) && dated(d))
        {
            continue;
        }
        findings.push(match candidates.first() {
            None => format!(
                "escalate: {} change of `{}` to `{}` needs a decision in {DECISIONS} with provider `{}`, id `{}`, category `{}` and to `{}`, approved by a named person",
                i.category.name(),
                i.key(),
                i.to,
                i.provider,
                i.id,
                i.category.name(),
                i.to
            ),
            Some(d) if !is_person(&d.approver) => format!(
                "escalate: the decision for the {} change of `{}` has an approver that is empty or not a named person",
                i.category.name(),
                i.key()
            ),
            Some(_) => format!(
                "escalate: the decision for the {} change of `{}` was approved before its evidence was captured",
                i.category.name(),
                i.key()
            ),
        });
    }

    Ok(Report { findings, items })
}

// -------------------------------------------------------------- regenerate

/// Everything before the first table, so the explanatory header survives.
fn emptied(text: &str) -> String {
    let end = text
        .lines()
        .scan(0usize, |offset, line| {
            let start = *offset;
            *offset += line.len() + 1;
            Some((start, line))
        })
        .find(|(_, line)| line.starts_with("[["))
        .map_or(text.len(), |(start, _)| start);
    let mut out = text[..end].trim_end().to_owned();
    out.push('\n');
    out
}

/// Regenerate the golden and the steward baseline from the current files and
/// reset both declaration files, but only when [`audit`] is clean. Every output
/// is computed and staged before any is put in place, so a refusal or a failed
/// stage leaves the tree untouched. The decision file is never written.
pub fn regenerate(root: &Path) -> Result<(), Vec<String>> {
    let report = audit(root).map_err(|e| vec![e])?;
    if !report.findings.is_empty() {
        return Err(report.findings);
    }
    let write = |e: String| vec![e];
    let resolved = diff::render(root).map_err(write)?;
    let outputs = [
        (diff::GOLDEN, diff::golden_text(&resolved)),
        (
            BASELINE,
            snapshot_text(&snapshot(root, &resolved).map_err(write)?),
        ),
        (
            diff::EXPECTED,
            emptied(&diff::read(root, diff::EXPECTED).map_err(write)?),
        ),
        (CHANGES, emptied(&diff::read(root, CHANGES).map_err(write)?)),
    ];

    let staged = |rel: &str| root.join(format!("{rel}.regenerating"));
    let discard = || {
        for (rel, _) in &outputs {
            let _ = std::fs::remove_file(staged(rel));
        }
    };
    for (rel, text) in &outputs {
        if let Err(e) = std::fs::write(staged(rel), text) {
            discard();
            return Err(vec![format!("{rel}: {e}")]);
        }
    }
    for (rel, _) in &outputs {
        if let Err(e) = std::fs::rename(staged(rel), root.join(rel)) {
            discard();
            return Err(vec![format!("{rel}: {e}")]);
        }
    }
    Ok(())
}
