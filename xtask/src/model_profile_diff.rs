#![forbid(unsafe_code)]

//! Story 31.5 — resolved-facts diff between two revisions of the reviewed
//! model profiles and currency policy. Local files only; fails closed.
//!
//! For the stable union of each policy's allowed `(provider, id)` it prints one
//! deterministic JSON document with the resolved facts before and after
//! (`null` where that side's policy does not allow the id). Every changed row
//! must be declared in the expected-changes TOML; undeclared changes and stale
//! declarations are reported after the JSON and make the run fail.

use crate::check_model_currency::{parse_data, Data};
use maos_bin::model_profiles::{self, ModelProfiles, ProfileSource};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Expected {
    expected_changes: Vec<Change>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    provider: String,
    id: String,
}

pub(crate) fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Recursively order object keys so output bytes never depend on the
/// serializer's map implementation or input order.
pub(crate) fn canonical(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<String> = map.keys().cloned().collect();
            keys.sort();
            let mut map = map;
            let mut out = Map::new();
            for k in keys {
                if let Some(v) = map.remove(&k) {
                    out.insert(k, canonical(v));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(canonical).collect()),
        other => other,
    }
}

/// Terminal-safe diagnostic text: printable ASCII (including `:` separators
/// and literal backslashes) is unchanged; control and non-ASCII characters are
/// escaped as `\n`, `\u{1b}`, ... Idempotent on its own output.
pub(crate) fn safe(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii() && !c.is_ascii_control() {
            out.push(c);
        } else {
            out.extend(c.escape_default());
        }
    }
    out
}

/// Pure-ASCII JSON: every non-ASCII char (only possible inside strings) becomes
/// `\uXXXX`, using UTF-16 surrogate pairs above the BMP. Parsed values are unchanged.
pub(crate) fn ascii_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut units = [0u16; 2];
    for c in text.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            for u in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{u:04x}"));
            }
        }
    }
    out
}

pub(crate) fn ident(provider: &str, id: &str) -> String {
    format!("{provider}:{id}")
}

/// One side of a row: `null` when the side's policy does not allow the id.
fn side(
    profiles: &ModelProfiles,
    policy: &Data,
    provider: &str,
    id: &str,
    label: &str,
) -> Result<Value, String> {
    if !policy.allowed_ids().any(|(p, m)| p == provider && m == id) {
        return Ok(Value::Null);
    }
    let r = profiles.resolve(provider, id).map_err(|e| {
        format!(
            "{label}: allowed `{}` does not resolve: {}",
            ident(provider, id),
            e
        )
    })?;
    let provenance = match &r.source {
        ProfileSource::Declared { entry } => json!({ "kind": "declared", "entry": entry }),
        ProfileSource::Inherited { from } => json!({ "kind": "inherited", "from": from }),
    };
    let snapshot = r
        .snapshot_date
        .map(|d| String::from_utf8_lossy(&d).into_owned());
    Ok(json!({
        "facts": r.facts,
        "provenance": provenance,
        "verified": r.verified,
        "snapshot": snapshot,
        "default": profiles.default_model(provider) == Some(id),
    }))
}

/// Every supported provider must declare a default, and each default must be
/// in the same side's allowed list, so a default change or removal cannot hide
/// outside the diffed rows.
fn check_coherent(profiles: &ModelProfiles, policy: &Data, label: &str) -> Result<(), String> {
    for provider in model_profiles::PROVIDER_IDS {
        if profiles.default_model(provider).is_none() {
            return Err(format!(
                "{label}: provider `{}` has no default model",
                provider
            ));
        }
    }
    for (provider, model) in profiles.defaults() {
        if !policy
            .allowed_ids()
            .any(|(p, m)| p == provider && m == model)
        {
            return Err(format!(
                "{label}: default `{}` is not in that side's allowed list",
                ident(provider, model)
            ));
        }
    }
    Ok(())
}

/// Both revisions parsed and cross-checked (defaults present and allowed).
pub(crate) struct Snapshots {
    pub(crate) before: ModelProfiles,
    pub(crate) after: ModelProfiles,
    pub(crate) before_data: Data,
    pub(crate) after_data: Data,
}

/// One `(provider, id)` row of the stable union with both resolved sides.
pub(crate) struct Row {
    pub(crate) provider: String,
    pub(crate) id: String,
    pub(crate) before: Value,
    pub(crate) after: Value,
}

pub(crate) fn load(
    before_profiles: &Path,
    after_profiles: &Path,
    before_policy: &Path,
    after_policy: &Path,
) -> Result<Snapshots, String> {
    let profiles = |path: &Path, label: &str| {
        model_profiles::parse(&read(path)?).map_err(|e| format!("{label} profiles: {e}"))
    };
    let before = profiles(before_profiles, "before")?;
    let after = profiles(after_profiles, "after")?;
    let policy = |path: &Path, label: &str| {
        parse_data(&read(path)?).map_err(|e| format!("{label} policy: {e}"))
    };
    let before_data = policy(before_policy, "before")?;
    let after_data = policy(after_policy, "after")?;

    check_coherent(&before, &before_data, "before")?;
    check_coherent(&after, &after_data, "after")?;
    Ok(Snapshots {
        before,
        after,
        before_data,
        after_data,
    })
}

/// Every row of the stable union of both policies' allowed ids, in order.
/// A row is changed when `before != after`.
pub(crate) fn resolve_rows(snaps: &Snapshots) -> Result<Vec<Row>, String> {
    let union: BTreeSet<(&str, &str)> = snaps
        .before_data
        .allowed_ids()
        .chain(snaps.after_data.allowed_ids())
        .collect();
    let mut rows = Vec::with_capacity(union.len());
    for (provider, id) in union {
        let before = side(&snaps.before, &snaps.before_data, provider, id, "before")?;
        let after = side(&snaps.after, &snaps.after_data, provider, id, "after")?;
        rows.push(Row {
            provider: provider.to_owned(),
            id: id.to_owned(),
            before,
            after,
        });
    }
    Ok(rows)
}

pub(crate) fn run(
    before_profiles: &Path,
    after_profiles: &Path,
    before_policy: &Path,
    after_policy: &Path,
    expected_changes: &Path,
) -> Result<(), String> {
    run_unescaped(
        before_profiles,
        after_profiles,
        before_policy,
        after_policy,
        expected_changes,
    )
    .map_err(|e| safe(&e))
}

fn run_unescaped(
    before_profiles: &Path,
    after_profiles: &Path,
    before_policy: &Path,
    after_policy: &Path,
    expected_changes: &Path,
) -> Result<(), String> {
    let snaps = load(before_profiles, after_profiles, before_policy, after_policy)?;

    let expected_text = read(expected_changes)?;
    let expected: Expected = toml::from_str(&expected_text)
        .map_err(|e| format!("{}: {e}", expected_changes.display()))?;
    let mut declared = BTreeSet::new();
    for c in &expected.expected_changes {
        if !declared.insert((c.provider.clone(), c.id.clone())) {
            return Err(format!(
                "{}: duplicate expected change `{}`",
                expected_changes.display(),
                ident(&c.provider, &c.id)
            ));
        }
    }

    let mut rows = Vec::new();
    let mut changed = BTreeSet::new();
    for row in resolve_rows(&snaps)? {
        if row.after != row.before {
            changed.insert((row.provider.clone(), row.id.clone()));
        }
        rows.push(json!({
            "provider": row.provider,
            "id": row.id,
            "before": row.before,
            "after": row.after,
        }));
    }

    let name = |entries: std::collections::btree_set::Difference<'_, (String, String)>| {
        entries.map(|(p, i)| ident(p, i)).collect::<Vec<_>>()
    };
    let unexpected = name(changed.difference(&declared));
    let missing = name(declared.difference(&changed));
    let report = canonical(json!({
        "rows": rows,
        "unexpected": unexpected,
        "missing": missing,
    }));
    let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    println!("{}", ascii_json(&text));

    if unexpected.is_empty() && missing.is_empty() {
        return Ok(());
    }
    let escape_all = |names: &[String]| -> String {
        names
            .iter()
            .map(|n| n.clone())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut why = Vec::new();
    if !unexpected.is_empty() {
        why.push(format!("undeclared changes: {}", escape_all(&unexpected)));
    }
    if !missing.is_empty() {
        why.push(format!("stale declarations: {}", escape_all(&missing)));
    }
    Err(format!("model-profile-diff: {}", why.join("; ")))
}
