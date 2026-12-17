//! Resolved-facts diff of the reviewed model profile.
//!
//! The profile file is capability data with inheritance: editing one family
//! step silently changes every id that resolves through it, including ids no
//! manifest names yet. This module resolves a fixed, checked-in probe set
//! (`xtask/model-profile-probes.toml`, plus every id `xtask/model-currency.toml`
//! allows) through the host's own validating parser, renders the facts, source
//! and verification date (or the refusal) of each id, and compares the result
//! with the checked-in golden `xtask/model-profile-resolved.golden.json`.
//!
//! Every difference must be declared in `xtask/model-profile-expected-changes.toml`
//! (provider, id, kind, reason, reviewed date), and every declaration must
//! correspond to a difference, so the file cannot rot. The probe set must also
//! cover every id the profile declares, so a new declaration cannot escape the
//! diff. It reads repo-local files only and opens no socket.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use maos_bin::model_profiles::{self, ProfileSource};
use serde_json::{json, Value};

pub const PROFILE: &str = "xtask/model-profiles.toml";
pub const CURRENCY: &str = "xtask/model-currency.toml";
pub const PROBES: &str = "xtask/model-profile-probes.toml";
pub const GOLDEN: &str = "xtask/model-profile-resolved.golden.json";
pub const EXPECTED: &str = "xtask/model-profile-expected-changes.toml";

/// `provider/id` to its rendered resolution.
pub type Resolved = BTreeMap<String, Value>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Added,
    Removed,
    Changed,
}

impl Kind {
    fn parse(text: &str) -> Result<Self, String> {
        match text {
            "added" => Ok(Self::Added),
            "removed" => Ok(Self::Removed),
            "changed" => Ok(Self::Changed),
            other => Err(format!("kind `{other}` is not added, removed or changed")),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Removed => "removed",
            Self::Changed => "changed",
        }
    }
}

/// One difference between the golden and the current resolution, keyed
/// `provider/id`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Change {
    pub key: String,
    pub kind: Kind,
}

#[derive(Debug, Default)]
pub struct Report {
    /// One line per problem, each naming the `provider/id` it concerns.
    pub findings: Vec<String>,
    /// How many `provider/id` pairs were resolved.
    pub probed: usize,
}

pub fn read(root: &Path, rel: &str) -> Result<String, String> {
    std::fs::read_to_string(root.join(rel)).map_err(|e| format!("{rel}: {e}"))
}

pub fn table(text: &str, rel: &str) -> Result<toml::Table, String> {
    text.parse().map_err(|e| format!("{rel}: {e}"))
}

pub fn strings(value: Option<&toml::Value>) -> Vec<String> {
    value
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}

/// Every `(provider, id)` the profile itself declares: family and version
/// `declares`, exact `[[models]]` entries and provider defaults.
fn declared(profile: &toml::Table) -> BTreeSet<(String, String)> {
    let mut out = BTreeSet::new();
    for family in profile
        .get("families")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flat_map(|t| t.values())
    {
        let provider = family["provider"].as_str().unwrap_or_default().to_owned();
        let steps = std::iter::once(family).chain(
            family
                .get("versions")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten(),
        );
        for step in steps {
            for id in strings(step.get("declares")) {
                out.insert((provider.clone(), id));
            }
        }
    }
    for model in profile
        .get("models")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
    {
        out.insert((
            model["provider"].as_str().unwrap_or_default().to_owned(),
            model["id"].as_str().unwrap_or_default().to_owned(),
        ));
    }
    for (provider, entry) in profile
        .get("providers")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
    {
        if let Some(model) = entry.get("default_model").and_then(toml::Value::as_str) {
            out.insert((provider.clone(), model.to_owned()));
        }
    }
    out
}

/// The ids a family grammar spells for `(major, minor)`: with the minor, and
/// without it when the minor is zero.
fn spell(grammar: &str, major: u32, minor: u32) -> Vec<String> {
    let base = grammar.replace("[-{date8}]", "");
    let with = |minor_text: &str| {
        base.replace("[-{minor}]", &format!("-{minor_text}"))
            .replace("[.{minor}]", &format!(".{minor_text}"))
            .replace("{major}", &major.to_string())
    };
    let without = base
        .replace("[-{minor}]", "")
        .replace("[.{minor}]", "")
        .replace("{major}", &major.to_string());
    let mut out = vec![with(&minor.to_string())];
    if minor == 0 {
        out.push(without);
    }
    out
}

/// For every family, the ids spelling the version just below its baseline.
/// Minors take two digits, so the predecessor of `N.0` is `(N-1).99`, not
/// `(N-1).9`.
fn baseline_predecessors(profile: &toml::Table) -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    for family in profile
        .get("families")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flat_map(|t| t.values())
    {
        let (Some(provider), Some(grammar), Some(baseline)) = (
            family.get("provider").and_then(toml::Value::as_str),
            family.get("grammar").and_then(toml::Value::as_str),
            family.get("baseline_version").and_then(toml::Value::as_str),
        ) else {
            continue;
        };
        let Some((major, minor)) = baseline
            .split_once('.')
            .and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)))
        else {
            continue;
        };
        let below = match (minor.checked_sub(1), major.checked_sub(1)) {
            (Some(minor), _) => (major, minor),
            (None, Some(major)) => (major, 99),
            (None, None) => continue,
        };
        out.push((provider.to_owned(), spell(grammar, below.0, below.1)));
    }
    out
}

/// The probe set: the checked-in probes plus every allowed id.
fn probe_set(root: &Path) -> Result<BTreeSet<(String, String)>, String> {
    let probes = table(&read(root, PROBES)?, PROBES)?;
    let mut set = BTreeSet::new();
    for (provider, ids) in probes
        .get("probes")
        .and_then(toml::Value::as_table)
        .ok_or_else(|| format!("{PROBES}: missing [probes] table"))?
    {
        for id in strings(Some(ids)) {
            set.insert((provider.clone(), id));
        }
    }
    let currency = table(&read(root, CURRENCY)?, CURRENCY)?;
    for (provider, entry) in currency
        .get("providers")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
    {
        for id in strings(entry.get("allowed")) {
            set.insert((provider.clone(), id));
        }
    }
    Ok(set)
}

/// Resolve the probe set against the checked worktree's profile.
pub fn render(root: &Path) -> Result<Resolved, String> {
    let profiles =
        model_profiles::parse(&read(root, PROFILE)?).map_err(|e| format!("{PROFILE}: {e}"))?;
    Ok(probe_set(root)?
        .into_iter()
        .map(|(provider, id)| {
            let value = match profiles.resolve(&provider, &id) {
                Ok(resolved) => {
                    let source = match &resolved.source {
                        ProfileSource::Declared { entry } => format!("declared:{entry}"),
                        ProfileSource::Inherited { from } => format!("inherited:{from}"),
                    };
                    json!({
                        "result": "resolved",
                        "facts": resolved.facts,
                        "source": source,
                        "verified": resolved.verified,
                    })
                }
                Err(refusal) => json!({ "result": "refused", "refusal": refusal.to_string() }),
            };
            (format!("{provider}/{id}"), value)
        })
        .collect())
}

/// The golden's text for `resolved`: sorted keys, no timestamps.
pub fn golden_text(resolved: &Resolved) -> String {
    let mut text = serde_json::to_string_pretty(resolved).expect("values serialize");
    text.push('\n');
    text
}

pub fn read_golden(root: &Path) -> Result<Resolved, String> {
    serde_json::from_str(&read(root, GOLDEN)?).map_err(|e| format!("{GOLDEN}: {e}"))
}

/// Differences from `golden` to `current`, sorted.
pub fn changes(golden: &Resolved, current: &Resolved) -> Vec<Change> {
    let mut out = Vec::new();
    for (key, value) in current {
        match golden.get(key) {
            None => out.push(Change {
                key: key.clone(),
                kind: Kind::Added,
            }),
            Some(old) if old != value => out.push(Change {
                key: key.clone(),
                kind: Kind::Changed,
            }),
            Some(_) => {}
        }
    }
    for key in golden.keys().filter(|k| !current.contains_key(*k)) {
        out.push(Change {
            key: key.clone(),
            kind: Kind::Removed,
        });
    }
    out.sort();
    out
}

/// The declared changes, as `provider/id` and kind.
pub fn expected(root: &Path) -> Result<Vec<Change>, String> {
    let doc = table(&read(root, EXPECTED)?, EXPECTED)?;
    let mut out = Vec::new();
    for (i, entry) in doc
        .get("change")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let field = |name: &str| {
            entry
                .get(name)
                .and_then(toml::Value::as_str)
                .filter(|v| !v.trim().is_empty())
                .ok_or_else(|| format!("{EXPECTED}: change {i} needs a non-empty `{name}`"))
        };
        let reviewed = field("reviewed")?;
        let well_formed = reviewed.len() == 10
            && reviewed.bytes().enumerate().all(|(n, b)| {
                if matches!(n, 4 | 7) {
                    b == b'-'
                } else {
                    b.is_ascii_digit()
                }
            });
        if !well_formed {
            return Err(format!(
                "{EXPECTED}: change {i} `reviewed` is not a YYYY-MM-DD date"
            ));
        }
        field("reason")?;
        out.push(Change {
            key: format!("{}/{}", field("provider")?, field("id")?),
            kind: Kind::parse(field("kind")?)
                .map_err(|e| format!("{EXPECTED}: change {i}: {e}"))?,
        });
    }
    out.sort();
    Ok(out)
}

/// Compare the current resolution with the golden under the declared changes.
pub fn audit(root: &Path) -> Result<Report, String> {
    let current = render(root)?;
    let golden = read_golden(root)?;
    let actual = changes(&golden, &current);
    let declared_changes = expected(root)?;
    let mut report = Report {
        probed: current.len(),
        ..Report::default()
    };

    let profile = table(&read(root, PROFILE)?, PROFILE)?;
    let probes = probe_set(root)?;
    for (provider, id) in declared(&profile).difference(&probes) {
        report.findings.push(format!(
            "`{provider}/{id}` is declared by the profile but is not in {PROBES}"
        ));
    }
    for (provider, spellings) in baseline_predecessors(&profile) {
        if !spellings
            .iter()
            .any(|id| probes.contains(&(provider.clone(), id.clone())))
        {
            report.findings.push(format!(
                "`{provider}/{}` is the version just below a family baseline but is not in {PROBES}",
                spellings[0]
            ));
        }
    }
    for change in &actual {
        if !declared_changes.contains(change) {
            report.findings.push(format!(
                "unexpected {} resolution of `{}`: declare it in {EXPECTED} or restore the profile",
                change.kind.name(),
                change.key
            ));
        }
    }
    for change in &declared_changes {
        if !actual.contains(change) {
            report.findings.push(format!(
                "{EXPECTED} declares a {} change of `{}` that did not occur",
                change.kind.name(),
                change.key
            ));
        }
    }
    Ok(report)
}
