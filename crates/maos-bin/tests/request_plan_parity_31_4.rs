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
    anthropic, kimi, thinking_default_on, KIMI_PROFILE_VERIFIED, PROFILE_VERIFIED,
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

/// Compare the two resolvers on `model`: the sampling decision and the
/// driver-sent off switch. Whether the id resolves is returned.
fn assert_agrees(profiles: &ModelProfiles, model: &str, code: &str, ver: (u32, u32)) -> bool {
    match (profiles.resolve("anthropic", model), anthropic(model)) {
        (Ok(profile), Some(plan)) => {
            let sampling = profile.facts["sampling"].as_str().unwrap();
            assert!(
                matches!(
                    sampling,
                    "accepted" | "accepted-unless-thinking" | "non-default-rejected"
                ),
                "{model}: sampling `{sampling}` has no reviewed driver rule"
            );
            assert_eq!(
                plan.omit_temperature,
                sampling == "non-default-rejected",
                "{model}"
            );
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
        (Err(ProfileError::UnknownModel(_)), None) => false,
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
