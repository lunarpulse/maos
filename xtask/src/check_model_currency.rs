#![forbid(unsafe_code)]

//! Story `17-5` — **the model-pin currency gate** (E14-A3 → E15-A2 → E16-A4).
//!
//! A manifest's `provider.complete = ["anthropic.claude-3-haiku-20240307"]` is a
//! pin on a vendor model. Vendors retire models on a schedule nobody here
//! controls; at `0d73cac3` five pins named models Anthropic had already retired
//! (`claude-3-haiku-20240307` retired 2026-04-20) and nothing in the tree noticed
//! — the lane slipped three times because no control read the pins at all.
//!
//! This gate reads them. It is **offline by construction**: it reads only
//! repo-local files — the surfaces below and its data, `xtask/model-currency.toml`
//! (per-provider `allowed` and `retired`, every retired entry carrying a
//! display-only `replacement`). It opens no socket, so it cannot learn of a new
//! vendor retirement — a human edits the data file when a vendor page changes,
//! and this gate then reds every pin that fell behind.
//!
//! **Scanned surfaces, exactly** (epic-17 §17-5 AC3):
//! * `spirits/*/manifest.toml`, `templates/*/manifest.toml`,
//!   `examples/*/manifest.toml` — the `capabilities.required.provider.complete`
//!   entries, whether written dotted or as a `[…provider]` table, and the
//!   Story 5.5b `[providers]` `primary`/`fallback` `model_id` pins;
//! * `xtask/provider-pricing.toml` — every `[[entries]]` `(provider, model)`;
//! * `xtask/model-profiles.toml` — the reviewed provider `default_model`s, read
//!   through `maos_bin::model_profiles::parse` (the host's own validating parser,
//!   applied to the checked worktree's file, never the compiled-in copy). Every
//!   default must be allowed and known, resolve through the family resolver, and
//!   each of the five supported hosts (`SUPPORTED`) must have one;
//! * every `allowed` id in `xtask/model-currency.toml` must resolve through the
//!   same profile resolver (a policy edit that no profile can serve reds);
//! * `tests/judge-config.toml` — each `[judge.*]` `model = "provider:id@version"`.
//!
//! Hermetic `#[cfg(test)]` fixtures and fuzz seeds in OTHER files are NOT scanned:
//! they pin a retired id as inert test data, and the debt is disclosed, not
//! laundered. Host source is not scanned at all: its defaults live in the profile
//! file, the single audited path.
//!
//! Every violation names `file:line`. **Fails closed:** an unreadable or
//! internally inconsistent data file, a surface that cannot be read (including
//! the profile file and the judge config), or zero manifests is an `Err`; a
//! manifest, profile file or judge config that does not parse, or an empty price
//! book, is a finding at that file — never a pass, because `findings.is_empty()` is blind
//! to a gate that scans nothing. **Binding class: Blocking** — hermetic, no
//! `CURRENT_PHASE` coupling and no advisory tail; findings mean exit 1.

use maos_bin::model_profiles::{self, PROVIDER_IDS};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use toml::Spanned;

pub const GATE: &str = "check-model-currency";
/// The gate's local data. Its path is quoted in every violation message.
pub const DATA: &str = "xtask/model-currency.toml";
const PRICING: &str = "xtask/provider-pricing.toml";
/// The reviewed profile file carrying each provider's `default_model`.
pub const PROFILES: &str = "xtask/model-profiles.toml";
const JUDGE: &str = "tests/judge-config.toml";
const MANIFEST_ROOTS: [&str; 3] = ["spirits", "templates", "examples"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Data {
    providers: BTreeMap<String, Provider>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Provider {
    allowed: Vec<Spanned<String>>,
    #[serde(default)]
    retired: Vec<Retired>,
}

impl Provider {
    fn allows(&self, model: &str) -> bool {
        self.allowed.iter().any(|id| id.get_ref() == model)
    }
}

impl Data {
    /// Every allowed `(provider, id)` in provider then file order.
    pub(crate) fn allowed_ids(&self) -> impl Iterator<Item = (&str, &str)> {
        self.providers.iter().flat_map(|(provider, p)| {
            p.allowed
                .iter()
                .map(move |id| (provider.as_str(), id.get_ref().as_str()))
        })
    }

    /// Every retired `(provider, id, replacement)` in provider then file order.
    pub(crate) fn retired_entries(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        self.providers.iter().flat_map(|(provider, p)| {
            p.retired
                .iter()
                .map(move |r| (provider.as_str(), r.id.as_str(), r.replacement.as_str()))
        })
    }
}

/// `replacement` is required (no serde default): a retired id with no guidance
/// is a data defect, not a gate pass.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Retired {
    id: String,
    replacement: String,
}

/// One model id found at one place in the tree.
#[derive(Eq, PartialEq, Ord, PartialOrd)]
struct Pin {
    file: String,
    line: usize,
    provider: String,
    model: String,
}

#[derive(Debug, Serialize)]
pub struct Finding {
    pub file: String,
    pub line: usize,
    pub detail: String,
}

pub struct Report {
    pub files: usize,
    pub pins: usize,
    pub findings: Vec<Finding>,
}

/// Parse and cross-check the data file. A `replacement` outside the provider's
/// own `allowed` list, or a retired id that is blank, listed twice (two
/// replacements) or also allowed, would make the display-only guidance lie, so
/// each is refused here.
pub fn parse_data(text: &str) -> Result<Data, String> {
    let data: Data = toml::from_str(text).map_err(|e| format!("{DATA}: {e}"))?;
    let refuse = |why: String| Err(format!("{DATA}: {why}"));
    if data.providers.is_empty() {
        return refuse("no providers — the gate would govern nothing".into());
    }
    for (name, p) in &data.providers {
        if p.allowed.is_empty() || p.allowed.iter().any(|m| m.get_ref().trim().is_empty()) {
            return refuse(format!("provider `{name}` needs non-empty `allowed` ids"));
        }
        for r in &p.retired {
            if !p.allows(&r.replacement) {
                return refuse(format!(
                    "`{name}` retired `{}` must name a `replacement` that is in `{name}`'s `allowed`",
                    r.id
                ));
            }
            let twice = p.retired.iter().filter(|o| o.id == r.id).count() > 1;
            if p.allows(&r.id) || r.id.trim().is_empty() || twice {
                return refuse(format!(
                    "`{name}.{}` is blank, retired twice, or both allowed and retired",
                    r.id
                ));
            }
        }
    }
    Ok(data)
}

/// Why `pin` is not current, or `None` when it is.
fn judge(data: &Data, pin: &Pin) -> Option<String> {
    let id = format!("{}.{}", pin.provider, pin.model);
    let Some(p) = data.providers.get(&pin.provider) else {
        return Some(format!(
            "UNKNOWN provider for `{id}` — add the provider to {DATA} or fix the pin"
        ));
    };
    if p.allows(&pin.model) {
        return None;
    }
    Some(match p.retired.iter().find(|r| r.id == pin.model) {
        Some(r) => format!(
            "RETIRED model id `{id}` — replacement (display-only guidance): `{}`",
            r.replacement
        ),
        None => format!(
            "UNKNOWN model id `{id}` — not in {DATA} `allowed` (typo, or a policy edit is owed)"
        ),
    })
}

/// 1-based line of the next code occurrence of `needle` as a complete quoted TOML
/// string (`"x"` or `'x'`); `seen` counts the occurrences this file already
/// placed. Comments — whole-line or trailing — never match, and every occurrence
/// counts, so an id repeated on one line or on two lines names its own place.
fn locate(text: &str, needle: &str, seen: &mut BTreeMap<String, usize>) -> usize {
    let nth = seen.entry(needle.into()).or_default();
    *nth += 1;
    let quoted = [format!("\"{needle}\""), format!("'{needle}'")];
    let mut count = 0;
    text.lines()
        .position(|l| {
            let code = l.split('#').next().unwrap_or_default();
            count += code.matches(&quoted[0]).count() + code.matches(&quoted[1]).count();
            count >= *nth
        })
        .map_or(1, |i| i + 1)
}

fn manifest_pins(file: &str, text: &str) -> Result<Vec<Pin>, String> {
    let table: toml::Table = text.parse().map_err(|e| format!("unparseable TOML: {e}"))?;
    let (mut pins, mut seen) = (Vec::new(), BTreeMap::new());
    let mut pin = |provider: &str, model: &str, needle: &str| Pin {
        file: file.into(),
        line: locate(text, needle, &mut seen),
        provider: provider.into(),
        model: model.into(),
    };
    let section = table.get("capabilities").and_then(|c| c.get("required"));
    if let Some(section) = section.and_then(|r| r.get("provider")) {
        let complete = section
            .get("complete")
            .and_then(toml::Value::as_array)
            .ok_or("`capabilities.required.provider` has no `complete` array — a pin written any other way would escape the scan")?;
        for id in complete {
            let id = id
                .as_str()
                .ok_or("`provider.complete` holds a non-string entry")?;
            // A dotless entry grants a whole provider and pins no model.
            if let Some((provider, model)) = id.split_once('.') {
                pins.push(pin(provider, model, id));
            }
        }
    }
    // Story 5.5b `[providers]`: `primary` and each `fallback` may pin a `model_id`.
    let providers = table.get("providers");
    let fallback = providers.and_then(|p| p.get("fallback")?.as_array());
    let primary = providers.and_then(|p| p.get("primary"));
    for config in primary.into_iter().chain(fallback.into_iter().flatten()) {
        let field = |k: &str| config.get(k).and_then(toml::Value::as_str);
        if let (Some(provider), Some(model)) = (field("id"), field("model_id")) {
            pins.push(pin(provider, model, model));
        }
    }
    Ok(pins)
}

fn pricing_pins(file: &str, text: &str) -> Result<Vec<Pin>, String> {
    let table: toml::Table = text.parse().map_err(|e| format!("unparseable TOML: {e}"))?;
    let entries = table
        .get("entries")
        .and_then(toml::Value::as_array)
        .filter(|rows| !rows.is_empty())
        .ok_or("no `[[entries]]` — the price book would govern nothing")?;
    let mut seen = BTreeMap::new();
    entries
        .iter()
        .map(|entry| {
            let field = |k: &str| entry.get(k).and_then(toml::Value::as_str);
            let (Some(provider), Some(model)) = (field("provider"), field("model")) else {
                return Err("an `[[entries]]` row lacks a string `provider` or `model`".to_string());
            };
            Ok(Pin {
                file: file.into(),
                line: locate(text, model, &mut seen),
                provider: provider.into(),
                model: model.into(),
            })
        })
        .collect()
}

/// 1-based line holding byte `offset` of `text`.
fn line_at(text: &str, offset: usize) -> usize {
    text.as_bytes()[..offset.min(text.len())]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        + 1
}

/// Exact byte spans from the TOML parser — never a text search — so a quoted
/// key, an escaped spelling, or an inline/dotted table form still names its own
/// line. Leniently typed: unknown fields are ignored, and a file that is not even
/// TOML yields no spans (callers fall back to line 1; the load error is reported).
#[derive(Default, Deserialize)]
struct ProfileSpans {
    #[serde(default)]
    providers: BTreeMap<Spanned<String>, ProfileProviderSpans>,
}

#[derive(Deserialize)]
struct ProfileProviderSpans {
    default_model: Option<Spanned<String>>,
}

impl ProfileSpans {
    fn parse(text: &str) -> Self {
        toml::from_str(text).unwrap_or_default()
    }

    /// The provider's key (its `[providers.x]` header, or inline/dotted key) line.
    fn header_line(&self, text: &str, provider: &str) -> usize {
        self.providers
            .get_key_value(provider)
            .map_or(1, |(key, _)| line_at(text, key.span().start))
    }

    /// The `default_model` value's line, else the provider's own line.
    fn default_line(&self, text: &str, provider: &str) -> usize {
        self.providers
            .get(provider)
            .and_then(|p| p.default_model.as_ref())
            .map_or_else(
                || self.header_line(text, provider),
                |d| line_at(text, d.span().start),
            )
    }
}

fn profile_default_pin(spans: &ProfileSpans, text: &str, provider: &str, model: &str) -> Pin {
    Pin {
        file: PROFILES.into(),
        line: spans.default_line(text, provider),
        provider: provider.into(),
        model: model.into(),
    }
}

/// The profile-file half of the audit: the reviewed defaults as pins, plus the
/// findings only the profile resolver can make. `data_text` places `allowed` lines.
fn profile_pins(data: &Data, data_text: &str, text: &str) -> (Vec<Pin>, Vec<Finding>) {
    let spans = ProfileSpans::parse(text);
    let profiles = match model_profiles::parse(text) {
        Ok(profiles) => profiles,
        Err(e) => {
            let (line, detail) = if let Some((provider, model)) = e.invalid_default() {
                let pin = profile_default_pin(&spans, text, provider, model);
                let detail = judge(data, &pin).unwrap_or_else(|| {
                    format!("default `{provider}.{model}` does not resolve: {e}")
                });
                (pin.line, detail)
            } else {
                (1, format!("model profiles do not load: {e}"))
            };
            return (
                Vec::new(),
                vec![Finding {
                    file: PROFILES.into(),
                    line,
                    detail,
                }],
            );
        }
    };
    let (mut pins, mut findings) = (Vec::new(), Vec::new());
    for host in PROVIDER_IDS {
        if profiles.default_model(host).is_none() {
            findings.push(Finding {
                file: PROFILES.into(),
                line: spans.header_line(text, host),
                detail: format!("supported provider `{host}` has no `default_model`"),
            });
        }
    }
    for (provider, model) in profiles.defaults() {
        pins.push(profile_default_pin(&spans, text, provider, model));
    }
    for (provider, p) in &data.providers {
        for id in &p.allowed {
            let model = id.get_ref();
            if let Err(e) = profiles.resolve(provider, model) {
                findings.push(Finding {
                    file: DATA.into(),
                    line: line_at(data_text, id.span().start),
                    detail: format!(
                        "allowed id `{provider}.{model}` does not resolve through {PROFILES}: {e}"
                    ),
                });
            }
        }
    }
    (pins, findings)
}

/// Each `[judge.*]` row's `model = "provider:id@version"`, judged as `provider.id`.
fn judge_pins(file: &str, text: &str) -> Result<Vec<Pin>, String> {
    #[derive(Deserialize)]
    struct JudgePins {
        judge: Option<BTreeMap<String, JudgePin>>,
    }
    #[derive(Deserialize)]
    struct JudgePin {
        model: Option<Spanned<toml::Value>>,
    }
    let parsed: JudgePins = toml::from_str(text).map_err(|e| format!("unparseable TOML: {e}"))?;
    let rows = parsed
        .judge
        .ok_or("no `[judge]` table — the judge pins would go unread")?;
    rows.iter()
        .map(|(name, row)| {
            let raw = row.model.as_ref().ok_or_else(|| format!("`judge.{name}` has no string `model`"))?;
            let declared = raw.get_ref().as_str().ok_or_else(|| format!("`judge.{name}` has no string `model`"))?;
            let shape = || {
                format!("`judge.{name}` model `{declared}` is not `provider:model@version` (non-empty parts, exactly one `@`)")
            };
            // The first `:` ends the provider; the model may keep its own (Ollama tags).
            let (provider, rest) = declared.split_once(':').ok_or_else(shape)?;
            let mut parts = rest.split('@');
            let (Some(model), Some(version), None) = (parts.next(), parts.next(), parts.next())
            else {
                return Err(shape());
            };
            if [provider, model, version].iter().any(|p| p.trim().is_empty()) {
                return Err(shape());
            }
            Ok(Pin {
                file: file.into(),
                line: line_at(text, raw.span().start),
                provider: provider.into(),
                model: model.into(),
            })
        })
        .collect()
}

fn read(root: &Path, rel: &str) -> Result<String, String> {
    std::fs::read_to_string(root.join(rel)).map_err(|e| format!("{GATE}: cannot read {rel}: {e}"))
}

/// Scan `root` (a workspace root) and judge every pin found.
pub fn audit(root: &Path) -> Result<Report, String> {
    let data_text = read(root, DATA)?;
    let data = parse_data(&data_text)?;
    let (mut pins, mut findings, mut files) = (Vec::new(), Vec::new(), 0);
    let mut absorb = |file: &str, scanned: Result<Vec<Pin>, String>| match scanned {
        Ok(found) => pins.extend(found),
        Err(detail) => findings.push(Finding {
            file: file.into(),
            line: 1,
            detail,
        }),
    };
    for dir in MANIFEST_ROOTS {
        let unlisted = |e: std::io::Error| format!("{GATE}: cannot list {dir}/: {e}");
        let mut names = Vec::new();
        for entry in std::fs::read_dir(root.join(dir)).map_err(unlisted)? {
            let entry = entry.map_err(unlisted)?;
            if entry
                .path()
                .join("manifest.toml")
                .symlink_metadata()
                .is_ok()
            {
                names.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        names.sort();
        for name in names {
            let file = format!("{dir}/{name}/manifest.toml");
            absorb(&file, manifest_pins(&file, &read(root, &file)?));
            files += 1;
        }
    }
    if files == 0 {
        return Err(format!(
            "{GATE}: no manifest found under spirits/, templates/ or examples/"
        ));
    }
    absorb(PRICING, pricing_pins(PRICING, &read(root, PRICING)?));
    absorb(JUDGE, judge_pins(JUDGE, &read(root, JUDGE)?));
    let (defaults, profile_findings) = profile_pins(&data, &data_text, &read(root, PROFILES)?);
    pins.extend(defaults);
    findings.extend(profile_findings);
    findings.extend(pins.iter().filter_map(|pin| {
        judge(&data, pin).map(|detail| Finding {
            file: pin.file.clone(),
            line: pin.line,
            detail,
        })
    }));
    Ok(Report {
        files: files + 3,
        pins: pins.len(),
        findings,
    })
}

pub fn run(json: bool) -> Result<(), String> {
    let root = std::env::current_dir().map_err(|e| format!("{GATE}: no cwd: {e}"))?;
    let report = audit(&root)?;
    let (files, pins, findings) = (report.files, report.pins, report.findings);
    let passed = findings.is_empty();
    if json {
        println!(
            "{}",
            serde_json::json!({
                "gate": GATE,
                "passed": passed,
                "files_scanned": files,
                "pins_checked": pins,
                "findings": findings,
            })
        );
    }
    if passed {
        if !json {
            println!("{GATE}: PASS ({pins} pins across {files} files)");
        }
        return Ok(());
    }
    let detail: String = findings
        .iter()
        .map(|f| format!("- {}:{} — {}\n", f.file, f.line, f.detail))
        .collect();
    let count = findings.len();
    let msg = format!("{GATE}: FAIL — {count} finding(s) over {pins} pin(s):\n{detail}");
    crate::gate_common::emit_command(json, "error", &msg);
    if !json {
        eprintln!("{msg}");
    }
    Err(msg)
}
