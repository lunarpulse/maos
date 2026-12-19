//! Family-first model profiles (design §5.4, schema `maos.model-profiles/v2`).
//!
//! The reviewed profile file (`xtask/model-profiles.toml`) is embedded as
//! [`PROFILE_TOML`]. This crate owns the typed document, the load-time
//! validation and the pure `(provider, id)` resolver; it carries no TOML
//! parser, so the host parses text into a [`ProfileDocument`] (serde) and
//! calls [`ModelProfiles::validate`].
//!
//! Layers, lowest to highest: provider defaults, family baseline, version
//! entries (strictly ascending breaking boundaries), exact `[[models]]`
//! overlay. A `[[models]]` id that no family grammar matches is standalone
//! (optionally `inherit = "<family>@<M.m>"`). Resolution is data only: drivers
//! do not call it, they ask the compact projection in [`crate::known_models`]
//! whether an id resolves, and the host's parity test checks that projection
//! against this resolver.
//!
//! Load-time guarantees (any violation is [`ProfileError::Invalid`]):
//! * only providers in [`crate::PROVIDER_IDS`]; schema string exact;
//! * grammars compile, are individually unambiguous, and no two families of
//!   one provider share any id (exact language intersection);
//! * baseline and every cumulative merge is complete; versions are strictly
//!   ascending and above the baseline;
//! * every `declares` id parses under its family inside its entry's range and
//!   is listed once (an exact overlay may also name a declared id; the exact
//!   entry's provenance wins);
//! * an exact entry parsing below its family baseline is refused (no escape);
//! * every entry has `https` docs and a real `verified` date;
//! * a layer's `served` names the provider's own `api_version` and only ids
//!   that layer declares (the exact ids reviewed against that version);
//! * a layer's `dialect` is `responses` on an OpenAI family and names only ids
//!   that layer declares; an exact entry for such an id is refused;
//! * every `default_model` is a well-formed id that resolves for its own
//!   provider, else [`ProfileError::InvalidDefault`].

mod facts;
mod grammar;

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use facts::{valid_date, Facts, LayerDoc, Patch};
pub use facts::{
    BudgetDoc, Continuation, Effort, EffortDoc, MaxOutputDoc, OffDoc, Sampling, ThinkingDoc,
};
use grammar::Grammar;

use crate::known_models::UnknownModel;

/// The reviewed profile file, embedded at build time.
pub const PROFILE_TOML: &str = include_str!("../../../xtask/model-profiles.toml");

/// The only accepted `schema` value.
pub const SCHEMA: &str = "maos.model-profiles/v2";

/// Profile load or lookup failure.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProfileError {
    /// The profile data is internally inconsistent; the message names the entry.
    #[error("{0}")]
    Invalid(String),
    /// No family grammar and no exact entry covers the id, or the id parses
    /// below its family baseline. Refused before any transport call.
    #[error(transparent)]
    UnknownModel(#[from] UnknownModel),
    /// `[providers.<provider>].default_model` is malformed or does not
    /// resolve; `detail` is the underlying failure.
    #[error("providers.{provider}.default_model `{model}`: {detail}")]
    InvalidDefault {
        provider: String,
        model: String,
        detail: String,
    },
}

/// Where a resolved profile's facts come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileSource {
    /// Listed by an exact `[[models]]` entry (`models:<id>`) or by an entry's
    /// `declares` (`<family>@<version>`).
    Declared { entry: String },
    /// Inherited from `<family>@<version>`; unverified for this id.
    Inherited { from: String },
}

/// A resolved `(provider, id)`.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedProfile {
    pub provider: String,
    pub id: String,
    /// Merged facts; see `facts.rs` for the shape.
    pub facts: serde_json::Value,
    /// ASCII digits of the id's `{date8}` snapshot, when it parsed under a
    /// family grammar and carries one; `None` for standalone ids.
    pub snapshot_date: Option<[u8; 8]>,
    pub source: ProfileSource,
    /// `YYYY-MM-DD` of the newest contributing entry.
    pub verified: String,
}

macro_rules! entry_doc {
    ($(#[$meta:meta])* $name:ident { $( $(#[$fmeta:meta])* $field:ident : $ty:ty ),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Default, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $name {
            $( $(#[$fmeta])* pub $field: $ty, )*
            pub thinking: Option<ThinkingDoc>,
            pub sampling: Option<Sampling>,
            pub max_output_tokens: Option<MaxOutputDoc>,
            pub effort: Option<EffortDoc>,
            pub reasoning_budget: Option<BudgetDoc>,
            pub usage_reasoning_key: Option<String>,
            pub continuation: Option<Continuation>,
            #[serde(default)]
            pub unset: Vec<String>,
            #[serde(default)]
            pub declares: Vec<String>,
            #[serde(default)]
            pub docs: Vec<String>,
            pub verified: Option<String>,
            pub served: Option<ServedDoc>,
            pub dialect: Option<DialectDoc>,
        }

        impl $name {
            fn layer(&self) -> LayerDoc<'_> {
                LayerDoc {
                    thinking: self.thinking.as_ref(),
                    sampling: self.sampling,
                    max_output_tokens: self.max_output_tokens.as_ref(),
                    effort: self.effort.as_ref(),
                    reasoning_budget: self.reasoning_budget.as_ref(),
                    usage_reasoning_key: self.usage_reasoning_key.as_deref(),
                    continuation: self.continuation,
                    unset: &self.unset,
                }
            }
        }
    };
}

/// `served = { api_version, ids }` on a family layer: the exact ids of that
/// layer's `declares` whose reviewed facts were checked against the provider
/// API version `api_version`. It is not a merged fact and is never inherited:
/// an id the list omits (a dated snapshot, a later undeclared version) is not
/// served on that version.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServedDoc {
    pub api_version: String,
    pub ids: Vec<String>,
}

/// `dialect = { name, ids }` on a family layer: the exact ids of that layer's
/// `declares` the driver sends in the named request dialect. Like `served` it
/// is not a merged fact and is never inherited, so a later undeclared version
/// is not selected whatever the family grammar matches. Only `responses` on an
/// OpenAI family exists; every other id keeps the provider's Chat dialect.
///
/// `sampling`, `usage_reasoning_key` and `continuation` here are the facts that
/// hold only for the Responses request: they overlay the layer's facts for the
/// listed ids and are never seen by any other id the layer's version range
/// covers, whatever its spelling.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DialectDoc {
    pub name: String,
    pub ids: Vec<String>,
    pub sampling: Option<Sampling>,
    pub usage_reasoning_key: Option<String>,
    pub continuation: Option<Continuation>,
}

entry_doc! {
    /// `[families.<f>]`: grammar, baseline facts and the version boundaries.
    FamilyDoc {
        provider: String,
        grammar: String,
        /// Closed `{tier}` enum; required exactly when the grammar uses it.
        #[serde(default)]
        tiers: Vec<String>,
        baseline_version: String,
        #[serde(default)]
        versions: Vec<VersionDoc>,
    }
}

entry_doc! {
    /// `[[families.<f>.versions]]`: only the facts that change at `at`.
    VersionDoc {
        at: String,
    }
}

entry_doc! {
    /// `[[models]]`: an overlay on a family id, or a standalone model.
    ModelDoc {
        provider: String,
        id: String,
        /// Standalone only: `<family>@<M.m>` in the same provider.
        inherit: Option<String>,
    }
}

/// `[providers.<p>]` defaults; every key is optional.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderDoc {
    pub api_version: Option<String>,
    pub default_model: Option<String>,
    pub usage_reasoning_key: Option<String>,
    pub continuation: Option<Continuation>,
}

/// The whole profile file. `models` and `families` may be absent or empty.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileDocument {
    pub schema: String,
    #[serde(default)]
    pub providers: BTreeMap<String, ProviderDoc>,
    #[serde(default)]
    pub families: BTreeMap<String, FamilyDoc>,
    #[serde(default)]
    pub models: Vec<ModelDoc>,
}

type Version = (u32, u32);

#[derive(Debug)]
struct Entry {
    version: Version,
    /// `<family>@<M.m>`
    label: String,
    /// Provider defaults merged through every layer up to this entry.
    state: Facts,
    /// Newest `verified` among the contributing layers.
    verified: String,
    declares: BTreeSet<String>,
    /// The API version this layer's `served` ids were reviewed against.
    served: Option<(String, BTreeSet<String>)>,
    /// The ids this layer sends in the `responses` dialect.
    responses: BTreeSet<String>,
    /// The state those ids resolve to when the dialect overlays facts.
    responses_state: Option<Facts>,
}

#[derive(Debug)]
struct Family {
    provider: String,
    grammar: Grammar,
    baseline: Version,
    /// Ascending; index 0 is the baseline.
    entries: Vec<Entry>,
}

impl Family {
    /// Greatest entry at or below `version`; `None` below the baseline.
    fn select(&self, version: Version) -> Option<&Entry> {
        let n = self.entries.partition_point(|e| e.version <= version);
        n.checked_sub(1).map(|i| &self.entries[i])
    }
}

#[derive(Debug)]
struct ModelEntry {
    facts: Facts,
    verified: String,
}

/// A validated profile set.
#[derive(Debug)]
pub struct ModelProfiles {
    default_models: BTreeMap<String, String>,
    families: BTreeMap<String, Family>,
    models: BTreeMap<String, BTreeMap<String, ModelEntry>>,
}

fn parse_version(s: &str) -> Result<Version, String> {
    let part = |p: &str| -> Option<u32> {
        (!p.is_empty() && p.len() <= 2 && p.bytes().all(|b| b.is_ascii_digit()))
            .then(|| p.parse().ok())
            .flatten()
    };
    s.split_once('.')
        .and_then(|(a, b)| Some((part(a)?, part(b)?)))
        .ok_or_else(|| format!("version `{s}` is not `<major>.<minor>` (1-2 digits each)"))
}

fn fmt_version((major, minor): Version) -> String {
    format!("{major}.{minor}")
}

fn known_provider(p: &str) -> Result<(), String> {
    if crate::PROVIDER_IDS.contains(&p) {
        Ok(())
    } else {
        Err(format!(
            "provider `{p}` is not one of {:?}",
            crate::PROVIDER_IDS
        ))
    }
}

fn check_ident(what: &str, s: &str) -> Result<(), String> {
    if !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        Ok(())
    } else {
        Err(format!(
            "{what} `{s}` must be ASCII letters, digits, `-`, `_` or `.`"
        ))
    }
}

fn check_model_id(id: &str) -> Result<(), String> {
    if !id.is_empty() && id.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
        Ok(())
    } else {
        Err(format!(
            "model id `{id}` must be non-empty printable ASCII without spaces"
        ))
    }
}

/// The syntactic contract a `[providers.<p>].default_model` must satisfy
/// before any resolution: a known provider id and an audit-safe model id.
/// Shared by full validation and the host's runtime projection.
pub fn check_default_syntax(provider: &str, model: &str) -> Result<(), String> {
    known_provider(provider)?;
    if crate::provider::audit_safe_model_id(model) {
        Ok(())
    } else {
        Err("default model is not an audit-safe model id".into())
    }
}

/// Entry citation metadata: https docs (unique) and a real `verified` date.
fn check_meta(docs: &[String], verified: &Option<String>) -> Result<String, String> {
    if docs.is_empty() {
        return Err("`docs` must cite at least one URL".into());
    }
    for (i, d) in docs.iter().enumerate() {
        let authority = d
            .strip_prefix("https://")
            .map(|rest| rest.split(['/', '?', '#']).next().unwrap_or(""));
        if authority.is_none_or(|a| a.is_empty() || a.starts_with(':') || a.contains('@'))
            || d.bytes().any(|b| !(0x21..=0x7e).contains(&b))
        {
            return Err(format!("docs entry `{d}` is not an https URL with a host"));
        }
        if docs[..i].contains(d) {
            return Err(format!("docs entry `{d}` is listed twice"));
        }
    }
    let v = verified.as_deref().ok_or("`verified` is required")?;
    if valid_date(v) {
        Ok(v.to_owned())
    } else {
        Err(format!("verified `{v}` is not a YYYY-MM-DD date"))
    }
}

/// A layer's `served` list, checked against the provider's `api_version` and
/// the ids the same layer declares.
fn check_served(
    served: Option<&ServedDoc>,
    declares: &[String],
    provider_api_version: Option<&str>,
) -> Result<Option<(String, BTreeSet<String>)>, String> {
    let Some(served) = served else {
        return Ok(None);
    };
    if provider_api_version != Some(served.api_version.as_str()) {
        return Err("`served.api_version` must equal the provider's `api_version`".into());
    }
    let mut ids = BTreeSet::new();
    for id in &served.ids {
        if !declares.contains(id) {
            return Err(format!(
                "`served` lists `{id}`, which this layer does not declare"
            ));
        }
        if !ids.insert(id.clone()) {
            return Err(format!("`served` lists `{id}` twice"));
        }
    }
    if ids.is_empty() {
        return Err("`served` lists no id".into());
    }
    Ok(Some((served.api_version.clone(), ids)))
}

/// The state the `responses` ids of a layer resolve to: the layer's state with
/// the dialect's own facts applied; `None` when the dialect carries none.
fn responses_overlay(
    dialect: Option<&DialectDoc>,
    provider: &str,
    state: &Facts,
) -> Result<Option<Facts>, String> {
    let Some(d) = dialect else {
        return Ok(None);
    };
    if d.sampling.is_none() && d.usage_reasoning_key.is_none() && d.continuation.is_none() {
        return Ok(None);
    }
    let patch = Patch::from_doc(
        provider,
        &LayerDoc {
            thinking: None,
            sampling: d.sampling,
            max_output_tokens: None,
            effort: None,
            reasoning_budget: None,
            usage_reasoning_key: d.usage_reasoning_key.as_deref(),
            continuation: d.continuation,
            unset: &[],
        },
    )?;
    let mut overlaid = state.clone();
    overlaid.apply(&patch)?;
    overlaid.check_complete()?;
    Ok(Some(overlaid))
}

/// A layer's `dialect` list: the `responses` dialect of an OpenAI family,
/// naming only ids the same layer declares.
fn check_dialect(
    dialect: Option<&DialectDoc>,
    declares: &[String],
    provider: &str,
) -> Result<BTreeSet<String>, String> {
    let Some(dialect) = dialect else {
        return Ok(BTreeSet::new());
    };
    if dialect.name != "responses" || provider != "openai" {
        return Err("`dialect.name` is only `responses`, on an OpenAI family".into());
    }
    let mut ids = BTreeSet::new();
    for id in &dialect.ids {
        if !declares.contains(id) {
            return Err(format!(
                "`dialect` lists `{id}`, which this layer does not declare"
            ));
        }
        if !ids.insert(id.clone()) {
            return Err(format!("`dialect` lists `{id}` twice"));
        }
    }
    if ids.is_empty() {
        return Err("`dialect` lists no id".into());
    }
    Ok(ids)
}

fn newest(a: &str, b: &str) -> String {
    // ISO dates order lexicographically.
    (if a >= b { a } else { b }).to_owned()
}

impl ModelProfiles {
    /// Validate a parsed document into an immutable profile set.
    pub fn validate(doc: ProfileDocument) -> Result<Self, ProfileError> {
        let profiles = Self::build(doc).map_err(ProfileError::Invalid)?;
        for (provider, model) in &profiles.default_models {
            let invalid = |detail: String| ProfileError::InvalidDefault {
                provider: provider.clone(),
                model: model.clone(),
                detail,
            };
            check_default_syntax(provider, model).map_err(invalid)?;
            profiles
                .resolve(provider, model)
                .map_err(|e| invalid(e.to_string()))?;
        }
        Ok(profiles)
    }

    fn build(doc: ProfileDocument) -> Result<Self, String> {
        if doc.schema != SCHEMA {
            return Err(format!("schema `{}` is not `{SCHEMA}`", doc.schema));
        }

        let mut bases: BTreeMap<&str, Facts> = BTreeMap::new();
        let mut default_models = BTreeMap::new();
        for (p, d) in &doc.providers {
            let ctx = format!("providers.{p}");
            known_provider(p).map_err(|e| format!("{ctx}: {e}"))?;
            let base = Facts::provider_base(
                d.api_version.as_deref(),
                d.usage_reasoning_key.as_deref(),
                d.continuation,
            )
            .map_err(|e| format!("{ctx}: {e}"))?;
            bases.insert(p, base);
            if let Some(m) = &d.default_model {
                default_models.insert(p.clone(), m.clone());
            }
        }
        let base_for = |p: &str| bases.get(p).cloned().unwrap_or_default();

        let mut families = BTreeMap::new();
        for (name, f) in &doc.families {
            let ctx = format!("families.{name}");
            let family = Self::build_family(name, f, base_for(&f.provider))
                .map_err(|e| format!("{ctx}: {e}"))?;
            families.insert(name.clone(), family);
        }

        let all: Vec<(&String, &Family)> = families.iter().collect();
        for (i, (an, a)) in all.iter().enumerate() {
            for (bn, b) in &all[i + 1..] {
                if a.provider == b.provider && a.grammar.intersects(&b.grammar) {
                    return Err(format!(
                        "families `{an}` and `{bn}` (provider `{}`) have overlapping id grammars",
                        a.provider
                    ));
                }
            }
        }

        let mut models: BTreeMap<String, BTreeMap<String, ModelEntry>> = BTreeMap::new();
        for (i, m) in doc.models.iter().enumerate() {
            let ctx = format!("models[{i}] ({}:{})", m.provider, m.id);
            let entry = Self::build_model(m, &families, base_for(&m.provider))
                .map_err(|e| format!("{ctx}: {e}"))?;
            if models
                .entry(m.provider.clone())
                .or_default()
                .insert(m.id.clone(), entry)
                .is_some()
            {
                return Err(format!("{ctx}: duplicate exact entry"));
            }
        }

        Ok(ModelProfiles {
            default_models,
            families,
            models,
        })
    }

    fn build_family(name: &str, f: &FamilyDoc, base: Facts) -> Result<Family, String> {
        check_ident("family name", name)?;
        known_provider(&f.provider)?;
        let grammar = Grammar::compile(&f.grammar, &f.tiers).map_err(|e| e.to_string())?;
        if grammar.is_self_ambiguous() {
            return Err(format!(
                "grammar `{}` can parse one id in two ways",
                f.grammar
            ));
        }
        let baseline = parse_version(&f.baseline_version)?;

        let mut state = base;
        let mut verified =
            check_meta(&f.docs, &f.verified).map_err(|e| format!("baseline: {e}"))?;
        let patch =
            Patch::from_doc(&f.provider, &f.layer()).map_err(|e| format!("baseline: {e}"))?;
        state.apply(&patch).map_err(|e| format!("baseline: {e}"))?;
        state
            .check_complete()
            .map_err(|e| format!("baseline: {e}"))?;

        let label = |v: Version| format!("{name}@{}", fmt_version(v));
        let mut entries = vec![Entry {
            version: baseline,
            label: label(baseline),
            state: state.clone(),
            verified: verified.clone(),
            declares: BTreeSet::new(),
            served: check_served(f.served.as_ref(), &f.declares, state.api_version())
                .map_err(|e| format!("baseline: {e}"))?,
            responses: check_dialect(f.dialect.as_ref(), &f.declares, &f.provider)
                .map_err(|e| format!("baseline: {e}"))?,
            responses_state: responses_overlay(f.dialect.as_ref(), &f.provider, &state)
                .map_err(|e| format!("baseline: {e}"))?,
        }];
        let mut declared: Vec<&[String]> = vec![&f.declares[..]];

        for (i, v) in f.versions.iter().enumerate() {
            let ctx = format!("versions[{i}] (at {})", v.at);
            let at = parse_version(&v.at).map_err(|e| format!("{ctx}: {e}"))?;
            let prev = entries[entries.len() - 1].version;
            if at <= prev {
                return Err(format!(
                    "{ctx}: boundaries must be strictly ascending and above baseline {} (previous {})",
                    fmt_version(baseline),
                    fmt_version(prev)
                ));
            }
            let own = check_meta(&v.docs, &v.verified).map_err(|e| format!("{ctx}: {e}"))?;
            verified = newest(&verified, &own);
            let patch =
                Patch::from_doc(&f.provider, &v.layer()).map_err(|e| format!("{ctx}: {e}"))?;
            state.apply(&patch).map_err(|e| format!("{ctx}: {e}"))?;
            state.check_complete().map_err(|e| format!("{ctx}: {e}"))?;
            if state == entries[entries.len() - 1].state {
                return Err(format!(
                    "{ctx}: changes no resolved fact; declare its ids on the previous entry ({})",
                    entries[entries.len() - 1].label
                ));
            }
            let served = check_served(v.served.as_ref(), &v.declares, state.api_version())
                .map_err(|e| format!("{ctx}: {e}"))?;
            let responses = check_dialect(v.dialect.as_ref(), &v.declares, &f.provider)
                .map_err(|e| format!("{ctx}: {e}"))?;
            let responses_state = responses_overlay(v.dialect.as_ref(), &f.provider, &state)
                .map_err(|e| format!("{ctx}: {e}"))?;
            entries.push(Entry {
                version: at,
                label: label(at),
                state: state.clone(),
                verified: verified.clone(),
                declares: BTreeSet::new(),
                served,
                responses,
                responses_state,
            });
            declared.push(&v.declares);
        }

        let mut seen = BTreeSet::new();
        for (i, ids) in declared.iter().enumerate() {
            let lo = entries[i].version;
            let hi = entries.get(i + 1).map(|e| e.version);
            for id in *ids {
                let ctx = format!("{} declares `{id}`", entries[i].label);
                let caps = grammar.parse(id).ok_or_else(|| {
                    format!("{ctx}, which does not parse under the family grammar")
                })?;
                let ver = (caps.major, caps.minor.unwrap_or(0));
                if ver < lo || hi.is_some_and(|h| ver >= h) {
                    return Err(format!(
                        "{ctx}, which parses as {} outside the entry's range",
                        fmt_version(ver)
                    ));
                }
                if !seen.insert(id.clone()) {
                    return Err(format!("{ctx}, which is declared more than once"));
                }
                entries[i].declares.insert(id.clone());
            }
        }

        Ok(Family {
            provider: f.provider.clone(),
            grammar,
            baseline,
            entries,
        })
    }

    fn build_model(
        m: &ModelDoc,
        families: &BTreeMap<String, Family>,
        base: Facts,
    ) -> Result<ModelEntry, String> {
        known_provider(&m.provider)?;
        check_model_id(&m.id)?;
        if !m.declares.is_empty() {
            return Err("an exact entry declares its own id; `declares` is not allowed".into());
        }
        if m.served.is_some() || m.dialect.is_some() {
            return Err("`served` and `dialect` are only for family layers".into());
        }
        let own = check_meta(&m.docs, &m.verified)?;
        let patch = Patch::from_doc(&m.provider, &m.layer())?;

        let hit = families
            .iter()
            .filter(|(_, f)| f.provider == m.provider)
            .find_map(|(n, f)| f.grammar.parse(&m.id).map(|c| (n, f, c)));
        let (mut state, base_verified) = if let Some((fname, fam, caps)) = hit {
            // Overlay on a family id.
            if m.inherit.is_some() {
                return Err(
                    "`inherit` is only for standalone models; this id parses under a family".into(),
                );
            }
            let ver = (caps.major, caps.minor.unwrap_or(0));
            let entry = fam.select(ver).ok_or_else(|| {
                format!(
                    "parses as {} below the baseline {} of family `{fname}`; no exact entry may escape the baseline",
                    fmt_version(ver),
                    fmt_version(fam.baseline)
                )
            })?;
            if fam.entries.iter().any(|e| {
                e.served
                    .as_ref()
                    .is_some_and(|(_, ids)| ids.contains(&m.id))
            }) {
                return Err(
                    "this id is listed as served by its family; an exact entry would drop the served fact"
                        .into(),
                );
            }
            if fam.entries.iter().any(|e| e.responses.contains(&m.id)) {
                return Err(
                    "this id is selected for a dialect by its family; an exact entry would drop the dialect fact"
                        .into(),
                );
            }
            if entry.state.continuation_differs_from(&patch) {
                return Err(
                    "an exact entry on a family id cannot change the `continuation` fact its family declares"
                        .into(),
                );
            }
            (entry.state.clone(), entry.verified.clone())
        } else if let Some(target) = &m.inherit {
            let (fname, ver) = target
                .split_once('@')
                .ok_or_else(|| format!("inherit `{target}` is not `<family>@<M.m>`"))?;
            let fam = families
                .get(fname)
                .ok_or_else(|| format!("inherit `{target}` names no family"))?;
            if fam.provider != m.provider {
                return Err(format!(
                    "inherit `{target}` is a `{}` family, not `{}`",
                    fam.provider, m.provider
                ));
            }
            let ver = parse_version(ver).map_err(|e| format!("inherit `{target}`: {e}"))?;
            let entry = fam.select(ver).ok_or_else(|| {
                format!(
                    "inherit `{target}` is below the baseline {} of its family",
                    fmt_version(fam.baseline)
                )
            })?;
            (entry.state.clone(), entry.verified.clone())
        } else {
            (base, String::new())
        };
        state.apply(&patch)?;
        state.check_complete()?;
        Ok(ModelEntry {
            facts: state,
            verified: newest(&base_verified, &own),
        })
    }

    /// `[providers.<p>].default_model`, if the profile sets one.
    pub fn default_model(&self, provider: &str) -> Option<&str> {
        self.default_models.get(provider).map(String::as_str)
    }

    /// Every `(provider, default_model)` pair, ordered by provider.
    pub fn defaults(&self) -> impl Iterator<Item = (&str, &str)> {
        self.default_models
            .iter()
            .map(|(p, m)| (p.as_str(), m.as_str()))
    }

    /// Resolve `(provider, id)` to merged facts and provenance. Pure data.
    pub fn resolve(&self, provider: &str, id: &str) -> Result<ResolvedProfile, ProfileError> {
        let unknown = || ProfileError::UnknownModel(UnknownModel::new(provider, id));
        let exact = self.models.get(provider).and_then(|m| m.get(id));
        let done = |facts: &Facts, source, verified: &str, snapshot_date| ResolvedProfile {
            provider: provider.to_owned(),
            id: id.to_owned(),
            facts: facts.to_json(),
            snapshot_date,
            source,
            verified: verified.to_owned(),
        };
        let exact_source = || ProfileSource::Declared {
            entry: format!("models:{id}"),
        };

        // Grammars of one provider never overlap, so at most one matches.
        let hit = self
            .families
            .values()
            .filter(|f| f.provider == provider)
            .find_map(|f| f.grammar.parse(id).map(|c| (f, c)));
        match hit {
            Some((family, caps)) => {
                let entry = family
                    .select((caps.major, caps.minor.unwrap_or(0)))
                    .ok_or_else(unknown)?;
                if let Some(model) = exact {
                    return Ok(done(
                        &model.facts,
                        exact_source(),
                        &model.verified,
                        caps.date8,
                    ));
                }
                let source = if entry.declares.contains(id) {
                    ProfileSource::Declared {
                        entry: entry.label.clone(),
                    }
                } else {
                    ProfileSource::Inherited {
                        from: entry.label.clone(),
                    }
                };
                let facts = match &entry.responses_state {
                    Some(overlaid) if entry.responses.contains(id) => overlaid,
                    _ => &entry.state,
                };
                let mut resolved = done(facts, source, &entry.verified, caps.date8);
                if let Some((api_version, ids)) = &entry.served {
                    if ids.contains(id) {
                        resolved.facts["served_api_version"] = serde_json::json!(api_version);
                    }
                }
                if entry.responses.contains(id) {
                    resolved.facts["dialect"] = serde_json::json!("responses");
                }
                Ok(resolved)
            }
            None => match exact {
                Some(model) => Ok(done(&model.facts, exact_source(), &model.verified, None)),
                None => Err(unknown()),
            },
        }
    }
}
