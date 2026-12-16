#![forbid(unsafe_code)]

//! Story 31.6 — the model-profile steward check. Offline, local files only,
//! fail closed.
//!
//! Takes a dated evidence note plus two revisions of the reviewed profiles,
//! currency policy and price book. It reuses the 31.5 resolved-facts diff,
//! requires every changed `(provider, id)` to be covered by an evidence entry
//! (and every evidence id to match a change), classifies each change, lists the
//! escalations and prints a reproducible report. The report is never an
//! approval: exit 0 only means the evidence is coherent.

use crate::check_model_currency::Data;
use crate::model_profile_diff::{self as diff, Row, Snapshots};
use maos_bin::model_profiles::PROVIDER_IDS;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;

const EVIDENCE_SCHEMA: &str = "maos.model-profile-evidence/v1";
const REPORT_SCHEMA: &str = "maos.model-profile-steward/v1";
const MAX_TEXT: usize = 2000;
/// Lower-case substrings that make a text field look like a credential.
const CREDENTIAL_TOKENS: [&str; 7] = [
    "sk-",
    "bearer ",
    "api_key",
    "api-key",
    "authorization",
    "x-api-key",
    "aiza",
];
/// Kinds that need an operator decision beyond the evidence itself.
const ESCALATION_KINDS: [&str; 4] = ["default", "price", "retirement", "behavior"];

pub(crate) struct Inputs<'a> {
    pub(crate) evidence: &'a Path,
    pub(crate) before: &'a Path,
    pub(crate) after: &'a Path,
    pub(crate) before_policy: &'a Path,
    pub(crate) after_policy: &'a Path,
    pub(crate) before_pricing: &'a Path,
    pub(crate) after_pricing: &'a Path,
    pub(crate) report: Option<&'a Path>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Note {
    schema: String,
    collected: String,
    evidence: Vec<toml::Value>,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Boundary {
    Exact,
    Family,
}

impl Boundary {
    fn as_str(self) -> &'static str {
        match self {
            Boundary::Exact => "exact",
            Boundary::Family => "family",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    provider: String,
    ids: Vec<String>,
    url: String,
    accessed: String,
    quote: String,
    #[serde(default)]
    endpoint_excerpt: Option<String>,
    boundary: Boundary,
}

#[derive(Deserialize)]
struct PriceBook {
    entries: Vec<Price>,
}

#[derive(Deserialize)]
struct Price {
    provider: String,
    model: String,
    input_price_micro_per_1k: u64,
    output_price_micro_per_1k: u64,
}

type Key = (String, String);
type Prices = BTreeMap<Key, (u64, u64)>;

fn credential_like(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    CREDENTIAL_TOKENS.iter().any(|t| lower.contains(t))
}

/// A parser message, unless it could echo a credential-looking value.
fn withheld(message: &str) -> String {
    if credential_like(message) {
        "unreadable value (withheld)".to_owned()
    } else {
        message.to_owned()
    }
}

/// `YYYY-MM-DD`, a real calendar date (same shape rule as the profile check).
fn valid_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    if !(digits(0..4) && digits(5..7) && digits(8..10)) {
        return false;
    }
    let year: u32 = s[0..4].parse().unwrap_or(0);
    let month: u32 = s[5..7].parse().unwrap_or(0);
    let day: u32 = s[8..10].parse().unwrap_or(0);
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    year > 0 && (1..=max_day).contains(&day)
}

/// `https://<host>[:<port>]/<path>`: dotted `[A-Za-z0-9-]` labels, optional
/// port 1..=65535, printable-ASCII path, no userinfo, query or fragment.
fn https_url_ok(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let Some(slash) = rest.find('/') else {
        return false;
    };
    let (authority, path) = rest.split_at(slash);
    let (host, port) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    if let Some(p) = port {
        let digits = !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
        if !digits || !p.parse::<u32>().is_ok_and(|n| (1..=65535).contains(&n)) {
            return false;
        }
    }
    let host_ok = !host.is_empty()
        && host
            .split('.')
            .all(|l| !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        && !host
            .split('.')
            .all(|l| l.bytes().all(|b| b.is_ascii_digit()));
    host_ok
        && path
            .bytes()
            .all(|b| (0x21..=0x7e).contains(&b) && !matches!(b, b'\\' | b'?' | b'#' | b'@'))
        && path.match_indices('%').all(|(i, _)| {
            path.as_bytes()
                .get(i + 1..i + 3)
                .is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit))
        })
}

/// Percent-decode (invalid escapes stay literal); lossy for non-UTF-8 bytes.
fn percent_decode(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_error(e: &toml::de::Error, text: &str, label: &str) -> String {
    let line = e
        .span()
        .and_then(|s| text.get(..s.start))
        .map(|head| format!(" (line {})", head.matches('\n').count() + 1))
        .unwrap_or_default();
    format!("{label}{line}: {}", withheld(e.message()))
}

fn validate_entry(index: usize, value: toml::Value, collected: &str) -> Result<Entry, String> {
    let label = format!("evidence[{index}]");
    let entry: Entry = value
        .try_into()
        .map_err(|e: toml::de::Error| format!("{label}: {}", withheld(e.message())))?;

    let mut texts: Vec<(&str, &str)> = vec![
        ("provider", entry.provider.as_str()),
        ("url", entry.url.as_str()),
        ("accessed", entry.accessed.as_str()),
        ("quote", entry.quote.as_str()),
    ];
    if let Some(excerpt) = &entry.endpoint_excerpt {
        texts.push(("endpoint_excerpt", excerpt.as_str()));
    }
    for id in &entry.ids {
        texts.push(("ids", id.as_str()));
    }
    if let Some((field, _)) = texts.iter().find(|(_, t)| credential_like(t)) {
        return Err(format!(
            "{label}: `{field}` contains a credential-looking token (value withheld)"
        ));
    }
    if credential_like(&percent_decode(&entry.url)) {
        return Err(format!(
            "{label}: `url` contains a credential-looking token once decoded (value withheld)"
        ));
    }

    if !PROVIDER_IDS.contains(&entry.provider.as_str()) {
        return Err(format!("{label}: provider is not one of {PROVIDER_IDS:?}"));
    }
    if entry.ids.is_empty() || entry.ids.iter().any(|id| id.trim().is_empty()) {
        return Err(format!("{label}: `ids` needs non-empty model ids"));
    }
    if !https_url_ok(&entry.url) {
        return Err(format!(
            "{label}: `url` must be https://<host>[:port]/<path> with no userinfo, query, fragment or whitespace"
        ));
    }
    if !valid_date(&entry.accessed) {
        return Err(format!("{label}: `accessed` is not a YYYY-MM-DD date"));
    }
    if entry.accessed.as_str() > collected {
        return Err(format!(
            "{label}: `accessed` is later than the note's `collected` date"
        ));
    }
    let quote_len = entry.quote.chars().count();
    if entry.quote.trim().is_empty() || quote_len > MAX_TEXT {
        return Err(format!(
            "{label}: `quote` must be non-blank and at most {MAX_TEXT} characters"
        ));
    }
    if let Some(excerpt) = &entry.endpoint_excerpt {
        if excerpt.chars().count() > MAX_TEXT {
            return Err(format!(
                "{label}: `endpoint_excerpt` must be at most {MAX_TEXT} characters"
            ));
        }
    }
    let distinct: BTreeSet<&str> = entry.ids.iter().map(String::as_str).collect();
    if entry.boundary == Boundary::Family && distinct.len() < 2 {
        return Err(format!(
            "{label}: a `family` boundary needs at least two distinct ids; one snapshot supports `exact` only"
        ));
    }
    Ok(entry)
}

fn load_note(path: &Path) -> Result<(String, Vec<Entry>), String> {
    let text = diff::read(path)?;
    let name = path.display().to_string();
    let note: Note = toml::from_str(&text).map_err(|e| parse_error(&e, &text, &name))?;
    if note.schema != EVIDENCE_SCHEMA {
        return Err(format!("{name}: `schema` must be `{EVIDENCE_SCHEMA}`"));
    }
    if !valid_date(&note.collected) {
        return Err(format!("{name}: `collected` is not a YYYY-MM-DD date"));
    }
    if note.evidence.is_empty() {
        return Err(format!("{name}: needs at least one [[evidence]] entry"));
    }
    let entries = note
        .evidence
        .into_iter()
        .enumerate()
        .map(|(i, v)| validate_entry(i, v, &note.collected))
        .collect::<Result<Vec<_>, _>>()?;
    // Comments are not parsed fields; scan every raw line, report the number only.
    if let Some(n) = text.lines().position(credential_like) {
        return Err(format!(
            "{name}: line {}: credential-looking text (value withheld)",
            n + 1
        ));
    }
    Ok((note.collected, entries))
}

fn load_prices(path: &Path, label: &str) -> Result<Prices, String> {
    let text = diff::read(path)?;
    let book: PriceBook = toml::from_str(&text).map_err(|e| format!("{label} pricing: {e}"))?;
    let mut prices = Prices::new();
    for p in book.entries {
        let key = (p.provider, p.model);
        let value = (p.input_price_micro_per_1k, p.output_price_micro_per_1k);
        if prices.insert(key.clone(), value).is_some() {
            return Err(format!(
                "{label} pricing: duplicate entry `{}`",
                diff::ident(&key.0, &key.1)
            ));
        }
    }
    Ok(prices)
}

fn classify(snaps: &Snapshots, row: &Row, price_changed: &BTreeSet<Key>) -> BTreeSet<&'static str> {
    let mut kinds = BTreeSet::new();
    let (p, id) = (row.provider.as_str(), row.id.as_str());
    let was_default = snaps.before.default_model(p) == Some(id);
    let is_default = snaps.after.default_model(p) == Some(id);
    if was_default != is_default {
        kinds.insert("default");
    }
    if price_changed.contains(&(row.provider.clone(), row.id.clone())) {
        kinds.insert("price");
    }
    match (row.before.is_null(), row.after.is_null()) {
        (false, true) => {
            kinds.insert("retirement");
        }
        (true, false) => {
            kinds.insert("new");
        }
        (false, false) => {
            if row.before.get("facts") != row.after.get("facts") {
                kinds.insert("behavior");
            }
            let meta =
                |v: &Value| ["provenance", "verified", "snapshot"].map(|k| v.get(k).cloned());
            if meta(&row.before) != meta(&row.after) {
                kinds.insert("provenance");
            }
        }
        (true, true) => {}
    }
    kinds
}

pub(crate) fn run(inputs: &Inputs<'_>) -> Result<(), String> {
    run_unescaped(inputs).map_err(|e| {
        if credential_like(&e) {
            "model-profile-steward: diagnostic withheld (credential-looking text)".to_owned()
        } else {
            diff::safe(&e)
        }
    })
}

fn run_unescaped(inputs: &Inputs<'_>) -> Result<(), String> {
    if let Some(path) = inputs.report {
        if std::fs::symlink_metadata(path).is_ok() {
            return Err(format!(
                "{}: report path already exists; it is never overwritten",
                path.display()
            ));
        }
    }
    let (collected, entries) = load_note(inputs.evidence)?;
    let snaps = diff::load(
        inputs.before,
        inputs.after,
        inputs.before_policy,
        inputs.after_policy,
    )?;
    let before_prices = load_prices(inputs.before_pricing, "before")?;
    let after_prices = load_prices(inputs.after_pricing, "after")?;

    let price_changed: BTreeSet<Key> = before_prices
        .keys()
        .chain(after_prices.keys())
        .filter(|k| before_prices.get(*k) != after_prices.get(*k))
        .cloned()
        .collect();
    let retired = |data: &Data| -> BTreeMap<Key, String> {
        data.retired_entries()
            .map(|(p, id, r)| ((p.to_owned(), id.to_owned()), r.to_owned()))
            .collect()
    };
    let before_retired = retired(&snaps.before_data);
    let after_retired = retired(&snaps.after_data);
    let retired_changed: BTreeSet<Key> = before_retired
        .keys()
        .chain(after_retired.keys())
        .filter(|k| before_retired.get(*k) != after_retired.get(*k))
        .cloned()
        .collect();

    // Every key needing evidence: changed resolved rows plus price-only moves.
    let rows = diff::resolve_rows(&snaps)?;
    let mut kinds_by_key: BTreeMap<Key, BTreeSet<&'static str>> = BTreeMap::new();
    for row in rows.iter().filter(|r| r.before != r.after) {
        kinds_by_key.insert(
            (row.provider.clone(), row.id.clone()),
            classify(&snaps, row, &price_changed),
        );
    }
    for key in &price_changed {
        kinds_by_key.entry(key.clone()).or_default().insert("price");
    }
    for key in &retired_changed {
        kinds_by_key
            .entry(key.clone())
            .or_default()
            .insert("retirement");
    }

    let mut covering: BTreeMap<Key, Vec<&Entry>> = BTreeMap::new();
    let mut stale = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let distinct: BTreeSet<&String> = entry.ids.iter().collect();
        for id in distinct {
            let key = (entry.provider.clone(), id.clone());
            if kinds_by_key.contains_key(&key) {
                covering.entry(key).or_default().push(entry);
            } else {
                stale.push(format!(
                    "evidence[{index}]: stale evidence `{}` matches no changed row",
                    diff::ident(&key.0, &key.1)
                ));
            }
        }
    }
    let uncovered: Vec<String> = kinds_by_key
        .keys()
        .filter(|k| !covering.contains_key(*k))
        .map(|(p, i)| format!("uncovered change `{}` has no evidence", diff::ident(p, i)))
        .collect();
    if !uncovered.is_empty() || !stale.is_empty() {
        let mut problems = uncovered;
        problems.extend(stale);
        return Err(format!("model-profile-steward: {}", problems.join("; ")));
    }

    let mut changed = Vec::new();
    let mut escalations = Vec::new();
    for ((provider, id), kinds) in &kinds_by_key {
        let covers = &covering[&(provider.clone(), id.clone())];
        let boundary = if covers.iter().any(|e| e.boundary == Boundary::Exact) {
            Boundary::Exact
        } else {
            Boundary::Family
        };
        let urls: BTreeSet<&str> = covers.iter().map(|e| e.url.as_str()).collect();
        changed.push(json!({
            "provider": provider,
            "id": id,
            "kinds": kinds.iter().collect::<Vec<_>>(),
            "boundary": boundary.as_str(),
            "evidence": urls.into_iter().collect::<Vec<_>>(),
        }));
        for kind in kinds.iter().filter(|k| ESCALATION_KINDS.contains(k)) {
            escalations.push(json!({ "provider": provider, "id": id, "kind": kind }));
        }
    }

    let report: Value = diff::canonical(json!({
        "schema": REPORT_SCHEMA,
        "collected": collected,
        "changed": changed,
        "escalations": escalations,
        "approval": "required",
    }));
    let text = diff::ascii_json(&serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    if let Some(path) = inputs.report {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        writeln!(file, "{text}").map_err(|e| format!("{}: {e}", path.display()))?;
    }
    println!("{text}");
    Ok(())
}
