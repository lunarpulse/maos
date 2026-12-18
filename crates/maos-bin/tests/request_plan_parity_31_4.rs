#![forbid(unsafe_code)]
//! The compact Anthropic request-plan projection the driver reads
//! (`maos_providers::request_plan`) agrees with the full profile resolver over
//! the reviewed file, for every declared id and exact `[[models]]` entry, every
//! family version boundary, sampled future ids and malformed ids. The driver
//! cannot parse TOML and the full resolver stays out of the runtime image, so
//! this is the only place the two are compared.

use maos_bin::model_profiles::parse;
use maos_providers::model_profiles::{ModelProfiles, ProfileError, PROFILE_TOML};
use maos_providers::request_plan::{
    anthropic, kimi, served_output_cap, served_table, thinking_default_on, API_VERSION,
    KIMI_PROFILE_VERIFIED, PROFILE_VERIFIED,
};

/// The family code (`opus`) of a `claude-<code>-{major}...` grammar.
fn code(grammar: &str) -> &str {
    grammar
        .strip_prefix("claude-")
        .and_then(|rest| rest.split_once("-{major}"))
        .map(|(code, _)| code)
        .unwrap_or_else(|| panic!("unexpected Anthropic grammar {grammar}"))
}

struct Family {
    code: String,
    declares: Vec<String>,
    /// Baseline and every `at` boundary.
    boundaries: Vec<(u32, u32)>,
}

fn version(at: &str) -> (u32, u32) {
    let (major, minor) = at.split_once('.').expect("M.m");
    (major.parse().unwrap(), minor.parse().unwrap())
}

fn anthropic_families() -> Vec<Family> {
    let doc: toml::Table = PROFILE_TOML.parse().expect("profile TOML");
    let strings = |value: Option<&toml::Value>| -> Vec<String> {
        value
            .and_then(toml::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .map(|v| v.as_str().expect("string").to_owned())
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut out = Vec::new();
    for (_, family) in doc["families"].as_table().expect("families") {
        if family["provider"].as_str() != Some("anthropic") {
            continue;
        }
        let mut declares = strings(family.get("declares"));
        let mut boundaries = vec![version(family["baseline_version"].as_str().unwrap())];
        for entry in family
            .get("versions")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
        {
            declares.extend(strings(entry.get("declares")));
            boundaries.push(version(entry["at"].as_str().unwrap()));
        }
        out.push(Family {
            code: code(family["grammar"].as_str().unwrap()).to_owned(),
            declares,
            boundaries,
        });
    }
    out
}

/// The reviewed driver rule: the off switch reaches the wire by default only
/// for Sonnet and Haiku from 5.5. The profile lists switches for Opus 5, Sonnet
/// 5 and others that the driver sends only on an explicit request for no
/// thinking, so this is not derivable from `thinking.off`; changing it is a
/// wire behavior change, not a projection edit.
fn driver_sends_switch(code: &str, version: (u32, u32)) -> bool {
    matches!(code, "sonnet" | "haiku") && version >= (5, 5)
}

fn id(code: &str, (major, minor): (u32, u32), spelling: u8, date: &str) -> String {
    let base = match spelling {
        0 => format!("claude-{code}-{major}"),
        _ => format!("claude-{code}-{major}-{minor}"),
    };
    format!("{base}{date}")
}

/// Family code and version of a literal id (`claude-<code>-<major>[-<minor>]`
/// with an optional eight-digit date).
fn code_and_version(model: &str) -> (String, (u32, u32)) {
    let rest = model
        .strip_prefix("claude-")
        .unwrap_or_else(|| panic!("`{model}` is not a Claude id"));
    let (code, numbers) = rest
        .split_once('-')
        .unwrap_or_else(|| panic!("`{model}` has no version"));
    let mut parts = numbers.split('-');
    let major = parts.next().unwrap().parse().expect("major");
    let minor = parts
        .next()
        .filter(|part| part.len() <= 2)
        .map_or(0, |part| part.parse().expect("minor"));
    (code.to_owned(), (major, minor))
}

/// Every literal Anthropic id the file lists: family and version `declares`
/// plus exact `[[models]]` entries, which can override family facts.
fn literal_ids() -> Vec<String> {
    let doc: toml::Table = PROFILE_TOML.parse().expect("profile TOML");
    let mut ids: Vec<String> = anthropic_families()
        .into_iter()
        .flat_map(|family| family.declares)
        .collect();
    for model in doc
        .get("models")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
    {
        if model["provider"].as_str() == Some("anthropic") {
            ids.push(model["id"].as_str().unwrap().to_owned());
        }
    }
    ids
}

/// Compare the two resolvers on `model`: whether the id is served on the sent
/// API version with which output ceiling, and the driver-sent off switch.
/// Whether the id resolves is returned.
fn assert_agrees(profiles: &ModelProfiles, model: &str, code: &str, ver: (u32, u32)) -> bool {
    match (profiles.resolve("anthropic", model), anthropic(model)) {
        (Ok(profile), Some(plan)) => {
            let served = profile.facts.get("served_api_version");
            assert_eq!(
                served_output_cap(model).is_some(),
                served == Some(&serde_json::json!(API_VERSION)),
                "{model}: served on the sent API version"
            );
            if let Some(cap) = served_output_cap(model) {
                assert_eq!(
                    profile.facts["max_output_tokens"],
                    serde_json::json!(cap),
                    "{model}: the output cap ceiling"
                );
            }
            let off = &profile.facts["thinking"]["off"];
            let expected = driver_sends_switch(code, ver).then(|| {
                assert!(
                    matches!(
                        off["kind"].as_str(),
                        Some("guaranteed" | "up_front_only" | "near_off")
                    ),
                    "{model}: the driver sends a switch the profile does not have"
                );
                off["value"].as_str().unwrap().to_owned()
            });
            assert_eq!(plan.thinking_off.map(str::to_owned), expected, "{model}");
            let accepted = (off["kind"].as_str() == Some("guaranteed"))
                .then(|| off["value"].as_str().unwrap().to_owned());
            assert_eq!(
                plan.thinking_off_accepted.map(str::to_owned),
                accepted,
                "{model}: the off switch the model accepts"
            );
            assert_eq!(
                thinking_default_on(model),
                profile.facts["thinking"]["default_on"].as_bool() == Some(true),
                "{model}: thinking.default_on"
            );
            true
        }
        (Err(ProfileError::UnknownModel(_)), None) => {
            assert_eq!(
                served_output_cap(model),
                None,
                "{model}: served but unresolved"
            );
            false
        }
        (full, projected) => {
            panic!("{model}: full {full:?} vs projection {projected:?}")
        }
    }
}

#[test]
fn the_projection_agrees_with_the_full_resolver_on_every_fact_the_driver_reads() {
    let profiles = parse(PROFILE_TOML).expect("reviewed profile validates");
    let families = anthropic_families();
    assert_eq!(
        families.len(),
        4,
        "a new Anthropic family must be added to the projection and to this test"
    );

    let mut checked = 0usize;
    let mut resolved = 0usize;
    for family in &families {
        // Every version boundary, its predecessor, sampled future versions.
        let mut versions: Vec<(u32, u32)> = Vec::new();
        for &(major, minor) in &family.boundaries {
            versions.push((major, minor));
            if minor > 0 {
                versions.push((major, minor - 1));
            }
            versions.push((major.saturating_sub(1), 0));
            versions.push((major.saturating_sub(1), 9));
            versions.push((major.saturating_sub(1), 99));
        }
        for major in [1, 2, 3, 4, 5, 6, 7, 9, 10, 12, 99] {
            for minor in [0, 1, 4, 5, 6, 7, 9, 10, 50, 99] {
                versions.push((major, minor));
            }
        }
        versions.sort_unstable();
        versions.dedup();

        for ver in versions {
            for spelling in [0u8, 1] {
                if spelling == 0 && ver.1 != 0 {
                    continue; // `claude-opus-5` means 5.0 only.
                }
                for date in ["", "-20261001", "-00000000"] {
                    let model = id(&family.code, ver, spelling, date);
                    checked += 1;
                    resolved += usize::from(assert_agrees(&profiles, &model, &family.code, ver));
                }
            }
        }
    }
    assert!(checked > 1_000 && resolved > 400, "{checked} / {resolved}");

    let literals = literal_ids();
    for required in ["claude-opus-4-5-20251101", "claude-haiku-4-5-20251001"] {
        assert!(literals.iter().any(|id| id == required), "{required}");
    }
    for literal in &literals {
        let (code, ver) = code_and_version(literal);
        assert!(
            assert_agrees(&profiles, literal, &code, ver),
            "declared `{literal}` must resolve"
        );
    }
}

#[test]
fn an_unresolved_id_does_not_think_by_default() {
    for model in [
        "",
        "claude-fable-4",
        "claude-haiku-4-0",
        "claude-mythos-5",
        "gpt-4o",
    ] {
        assert!(!thinking_default_on(model), "{model:?}");
    }
}

/// The date `Applied` records for the Anthropic facts is the newest review of
/// any Anthropic entry the projection mirrors.
#[test]
fn the_recorded_review_date_is_the_newest_anthropic_entry() {
    let doc: toml::Table = PROFILE_TOML.parse().expect("profile TOML");
    let mut newest = String::new();
    let mut note = |entry: &toml::Value| {
        let verified = entry["verified"]
            .as_str()
            .expect("verified date")
            .to_owned();
        newest = newest.clone().max(verified);
    };
    for (_, family) in doc["families"].as_table().expect("families") {
        if family["provider"].as_str() != Some("anthropic") {
            continue;
        }
        note(family);
        for entry in family
            .get("versions")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
        {
            note(entry);
        }
    }
    for model in doc
        .get("models")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
    {
        if model["provider"].as_str() == Some("anthropic") {
            note(model);
        }
    }
    assert_eq!(PROFILE_VERIFIED, newest);
}

#[test]
fn malformed_and_foreign_ids_resolve_nowhere() {
    let profiles = parse(PROFILE_TOML).expect("reviewed profile validates");
    for model in [
        "",
        "claude-",
        "claude-opus",
        "claude-opus-",
        "claude-opus-5-",
        "claude-opus--5",
        "claude-opus-5-5-",
        "claude-opus-5-5-5",
        "claude-opus-5-5-2026100",
        "claude-opus-5-5-202610011",
        "claude-opus-5-5-20261001-1",
        "claude-opus-5-20261001-20261001",
        "claude-opus-5-100",
        "claude-opus-100",
        "claude-opus-+5",
        "claude-opus-5-+5",
        "claude-opus-5-５",
        "claude-Opus-5",
        "Claude-opus-5",
        "claude-opus-5 ",
        "claude-opus-5-preview",
        "claude-opuss-5",
        "claude-sonnet-5-5-preview",
        "claude-3-haiku-20240307",
        "claude-3-5-haiku-20241022",
        "claude-mythos-5",
        "claude-mythos-preview",
        "sonnet-5-5",
        "gpt-4o-mini",
        "some-unknown-model",
    ] {
        assert!(
            matches!(
                profiles.resolve("anthropic", model),
                Err(ProfileError::UnknownModel(_))
            ),
            "{model:?} unexpectedly resolves in the full resolver"
        );
        assert_eq!(anthropic(model), None, "{model:?}");
    }
}

/// Compare the Kimi projection with the full resolver on `model`. Whether the
/// id resolves is returned.
fn assert_kimi_agrees(profiles: &ModelProfiles, model: &str) -> bool {
    match (profiles.resolve("kimi", model), kimi(model)) {
        (Ok(profile), Some(plan)) => {
            let levels: Vec<&str> = profile.facts["effort"]["levels"]
                .as_array()
                .unwrap_or_else(|| panic!("{model}: effort.levels"))
                .iter()
                .map(|level| level.as_str().expect("level"))
                .collect();
            assert_eq!(plan.effort_levels, levels.as_slice(), "{model}: levels");
            assert_eq!(
                plan.fixed_sampling,
                profile.facts["sampling"].as_str() == Some("fixed"),
                "{model}: sampling"
            );
            assert_eq!(
                plan.thinking_off_available,
                profile.facts["thinking"]["off"]["kind"].as_str() != Some("none"),
                "{model}: thinking.off"
            );
            assert_eq!(
                plan.thinking_default_on,
                profile.facts["thinking"]["default_on"].as_bool() == Some(true),
                "{model}: thinking.default_on"
            );
            assert_eq!(profile.verified, KIMI_PROFILE_VERIFIED, "{model}: verified");
            true
        }
        (Err(ProfileError::UnknownModel(_)), None) => false,
        (full, projected) => panic!("{model}: full {full:?} vs projection {projected:?}"),
    }
}

#[test]
fn kimi_plan_matches_the_reviewed_profile() {
    let profiles = parse(PROFILE_TOML).expect("reviewed profile validates");
    let doc: toml::Table = PROFILE_TOML.parse().expect("profile TOML");

    let mut declared: Vec<String> = Vec::new();
    let mut baseline = String::new();
    for (_, family) in doc["families"].as_table().expect("families") {
        if family["provider"].as_str() != Some("kimi") {
            continue;
        }
        baseline = family["baseline_version"]
            .as_str()
            .expect("baseline")
            .to_owned();
        declared.extend(
            family["declares"]
                .as_array()
                .expect("declares")
                .iter()
                .map(|id| id.as_str().expect("id").to_owned()),
        );
    }
    for model in doc
        .get("models")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
    {
        if model["provider"].as_str() == Some("kimi") {
            declared.push(model["id"].as_str().expect("id").to_owned());
        }
    }
    assert!(!declared.is_empty(), "the profile declares a Kimi model");
    for id in &declared {
        assert!(
            assert_kimi_agrees(&profiles, id),
            "declared `{id}` must resolve"
        );
    }

    let (base_major, base_minor) = baseline.split_once('.').expect("baseline major.minor");
    let (base_major, base_minor): (u32, u32) = (
        base_major.parse().expect("major"),
        base_minor.parse().expect("minor"),
    );
    let mut checked = 0usize;
    let mut resolved = 0usize;
    for major in [0, 1, 2, 3, 4, 5, 9, 10, 12, 99] {
        for minor in [0, 1, 2, 9, 10, 50, 99] {
            let mut spellings = vec![format!("kimi-k{major}.{minor}-pro")];
            if minor == 0 {
                spellings.push(format!("kimi-k{major}-pro"));
            }
            for model in spellings {
                checked += 1;
                let expected = (major, minor) >= (base_major, base_minor);
                let got = assert_kimi_agrees(&profiles, &model);
                assert_eq!(got, expected, "{model}: against the family baseline");
                resolved += usize::from(got);
            }
        }
    }
    assert!(checked > 70 && resolved > 40, "{checked} / {resolved}");

    for model in ["kimi-k3.2-pro", "kimi-k4-pro", "kimi-k3.1-pro"] {
        assert!(assert_kimi_agrees(&profiles, model), "{model}");
    }
    for model in [
        "",
        "kimi-k3-pro",
        "kimi-k3.1-pro-20261001",
        "kimi-k3.1",
        "kimi-k3.-pro",
        "kimi-k.1-pro",
        "kimi-k100-pro",
        "kimi-k3.100-pro",
        "Kimi-K3.1-Pro",
        "kimi-k3.1-flash",
        "moonshot-v1",
        "gpt-4o",
    ] {
        assert!(!assert_kimi_agrees(&profiles, model), "{model:?}");
    }
}

/// The sent version is the profile's, the served set is exactly the ids the
/// profile's `served` layers name, and every served id can only be sent a
/// thinking shape the reviewed matrix covers: the off switch is the profile's
/// own value, and a switch that holds only at `high` effort or below rides a
/// model whose default effort is at or below `high` (the driver sends no
/// effort field; the evidence note's effort addendum quotes each default).
#[test]
fn the_served_set_and_its_shapes_match_the_reviewed_profile() {
    let doc: toml::Table = PROFILE_TOML.parse().expect("profile TOML");
    assert_eq!(
        doc["providers"]["anthropic"]["api_version"].as_str(),
        Some(API_VERSION)
    );
    let profiles = parse(PROFILE_TOML).expect("reviewed profile validates");
    let efforts = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];
    let rank = |name: &str| efforts.iter().position(|e| *e == name).expect("effort");

    let mut served: Vec<String> = Vec::new();
    for literal in literal_ids() {
        let profile = profiles.resolve("anthropic", &literal).expect("declared");
        // The sent version removes sampling for every model, served or not.
        assert_eq!(
            profile.facts["sampling"], "removed",
            "{literal}: the sent version removes sampling and the profile must say so"
        );
        if profile.facts.get("served_api_version") != Some(&serde_json::json!(API_VERSION)) {
            assert_eq!(served_output_cap(&literal), None, "{literal}");
            continue;
        }
        served.push(literal.clone());
        assert!(
            profile.snapshot_date.is_none(),
            "{literal}: a dated snapshot is not served"
        );
        let plan = anthropic(&literal).expect("served ids resolve");
        let off = &profile.facts["thinking"]["off"];
        let switch = off["value"].as_str();
        assert!(
            plan.thinking_off.is_none() || plan.thinking_off == switch,
            "{literal}: the driver sends a switch the matrix does not cover"
        );
        if let Some(max) = off["max_effort"].as_str() {
            let default = profile.facts["effort"]["default"]
                .as_str()
                .unwrap_or_else(|| panic!("{literal}: a bounded switch needs a default effort"));
            assert!(
                rank(default) <= rank(max),
                "{literal}: {default} over {max}"
            );
        }
    }
    served.sort();
    let mut expected = vec![
        "claude-fable-5",
        "claude-fable-5-1",
        "claude-haiku-4-5",
        "claude-haiku-5-5",
        "claude-opus-4-6",
        "claude-opus-4-7",
        "claude-opus-4-8",
        "claude-opus-5",
        "claude-opus-5-5",
        "claude-sonnet-4-6",
        "claude-sonnet-5",
        "claude-sonnet-5-5",
    ];
    expected.sort_unstable();
    assert_eq!(served, expected);
    // The runtime table is the flattened `served` declaration: same entries,
    // same count, no duplicate, no extra, each with the profile's ceiling.
    let mut declaration: Vec<(String, u32)> = Vec::new();
    for (_, family) in doc["families"].as_table().expect("families") {
        if family["provider"].as_str() != Some("anthropic") {
            continue;
        }
        let layers = std::iter::once(family).chain(
            family
                .get("versions")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten(),
        );
        for layer in layers {
            let Some(list) = layer.get("served") else {
                continue;
            };
            for id in list["ids"].as_array().expect("served ids") {
                let id = id.as_str().expect("id");
                let ceiling = profiles.resolve("anthropic", id).expect("declared").facts
                    ["max_output_tokens"]
                    .as_u64()
                    .expect("ceiling");
                declaration.push((id.to_owned(), u32::try_from(ceiling).expect("ceiling")));
            }
        }
    }
    let mut table: Vec<(String, u32)> = served_table()
        .iter()
        .map(|(id, cap)| ((*id).to_owned(), *cap))
        .collect();
    declaration.sort();
    table.sort();
    assert_eq!(
        table.len(),
        declaration.len(),
        "the runtime table and the profile declaration differ in size"
    );
    assert!(
        table.windows(2).all(|pair| pair[0].0 != pair[1].0),
        "the runtime table lists an id twice"
    );
    assert!(
        declaration.windows(2).all(|pair| pair[0].0 != pair[1].0),
        "the profile declaration lists an id twice"
    );
    assert_eq!(table, declaration);
}

fn toml_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("directory") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            toml_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "toml") {
            out.push(path);
        }
    }
}

/// Every `anthropic.<id>` token of a manifest text, and every `model` of an
/// Anthropic `infer` rule of a workflow catalog.
fn shipped_anthropic_pins(text: &str) -> Vec<String> {
    let mut pins = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("anthropic.claude-") {
        let tail = &rest[at + "anthropic.".len()..];
        let end = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or(tail.len());
        pins.push(tail[..end].to_owned());
        rest = &tail[end..];
    }
    if let Ok(doc) = text.parse::<toml::Table>() {
        for agent in doc
            .get("agents")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flat_map(|agents| agents.values())
        {
            let Some(rule) = agent.get("rule") else {
                continue;
            };
            if rule.get("provider").and_then(toml::Value::as_str) == Some("anthropic") {
                if let Some(model) = rule.get("model").and_then(toml::Value::as_str) {
                    pins.push(model.to_owned());
                }
            }
        }
    }
    pins
}

/// A shipped manifest or live catalog can only name an Anthropic id the driver
/// serves: the driver refuses everything else before the request. The one
/// exception is a replay catalog, whose pin is the model its committed
/// cassettes were recorded against.
#[test]
fn every_shipped_anthropic_pin_is_served_or_a_replay_only_pin() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for dir in ["spirits", "templates", "examples"] {
        toml_files(&root.join(dir), &mut files);
    }
    let cassettes: Vec<String> = std::fs::read_dir(root.join("examples/workflows"))
        .expect("workflow examples")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.to_string_lossy().ends_with(".cassette.json"))
        .map(|path| std::fs::read_to_string(path).expect("cassette"))
        .collect();
    assert!(!cassettes.is_empty());

    let mut seen = 0usize;
    let mut replay_only = 0usize;
    for file in &files {
        let text = std::fs::read_to_string(file).expect("toml file");
        for pin in shipped_anthropic_pins(&text) {
            seen += 1;
            if served_output_cap(&pin).is_some() {
                continue;
            }
            let catalog = file.starts_with(root.join("examples/workflows"))
                && file.file_name().is_some_and(|n| n == "catalog.toml");
            let recorded = format!("\"model_id\": \"{pin}\"");
            assert!(
                catalog && cassettes.iter().any(|c| c.contains(&recorded)),
                "{}: pin `{pin}` is not served on the sent API version and no committed cassette replays it",
                file.display()
            );
            replay_only += 1;
        }
    }
    assert!(seen >= 8, "the scan must find the shipped pins: {seen}");
    assert_eq!(
        replay_only, 1,
        "only the replay catalog may keep a dated pin"
    );
}
