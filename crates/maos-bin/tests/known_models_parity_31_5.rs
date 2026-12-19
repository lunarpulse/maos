#![forbid(unsafe_code)]
//! The compact runtime check every driver asks (`maos_providers::known_models`)
//! agrees with the full profile resolver over the reviewed file, for all five
//! providers: every declared id and exact entry, every family boundary and its
//! predecessor, sampled later majors and minors, snapshot spellings and
//! malformed ids. The drivers cannot parse TOML and the full resolver stays out
//! of the runtime image, so this is the only place the two are compared.

use maos_bin::model_profiles::parse;
use maos_providers::known_models::check;
use maos_providers::model_profiles::{ModelProfiles, ProfileError, PROFILE_TOML};
use maos_providers::PROVIDER_IDS;

fn table(text: &str) -> toml::Table {
    text.parse().expect("TOML")
}

fn strings(value: Option<&toml::Value>) -> Vec<String> {
    value
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .map(|v| v.as_str().expect("string").to_owned())
        .collect()
}

/// `(provider, literal prefix, minor separator, literal suffix, boundaries)`
/// of one family grammar: `<prefix>{major}[<sep>{minor}]<suffix>` where an
/// Anthropic grammar's suffix is the optional snapshot date group.
struct Shape {
    provider: String,
    prefix: String,
    separator: char,
    suffix: String,
    dated: bool,
    boundaries: Vec<(u32, u32)>,
    declares: Vec<String>,
}

fn version(at: &str) -> (u32, u32) {
    let (major, minor) = at.split_once('.').expect("M.m");
    (major.parse().unwrap(), minor.parse().unwrap())
}

fn shapes() -> Vec<Shape> {
    let doc = table(PROFILE_TOML);
    let mut out = Vec::new();
    for family in doc["families"].as_table().expect("families").values() {
        let grammar = family["grammar"].as_str().unwrap();
        let (prefix, rest) = grammar.split_once("{major}").expect("{major}");
        let dated = rest.contains("[-{date8}]");
        let (separator, suffix) = if let Some(tail) = rest.strip_prefix("[.{minor}]") {
            ('.', tail)
        } else if let Some(tail) = rest.strip_prefix("[-{minor}]") {
            ('-', tail.strip_suffix("[-{date8}]").unwrap_or(tail))
        } else {
            panic!("unexpected grammar {grammar}")
        };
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
        out.push(Shape {
            provider: family["provider"].as_str().unwrap().to_owned(),
            prefix: prefix.to_owned(),
            separator,
            suffix: suffix.to_owned(),
            dated,
            boundaries,
            declares,
        });
    }
    out
}

/// Every exact `(provider, id)` the file lists besides family `declares`.
fn exact_models() -> Vec<(String, String)> {
    table(PROFILE_TOML)["models"]
        .as_array()
        .expect("models")
        .iter()
        .map(|m| {
            (
                m["provider"].as_str().unwrap().to_owned(),
                m["id"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn agree(profiles: &ModelProfiles, provider: &str, id: &str) -> bool {
    let full = profiles.resolve(provider, id);
    let compact = check(provider, id);
    match (&full, &compact) {
        (Ok(_), Ok(())) => true,
        (Err(ProfileError::UnknownModel(a)), Err(b)) => {
            assert_eq!(a, b, "{provider}/{id}: one refusal for both");
            false
        }
        _ => panic!("{provider}/{id}: full {full:?} vs compact {compact:?}"),
    }
}

#[test]
fn the_compact_check_agrees_with_the_full_resolver_on_every_probe() {
    let profiles = parse(PROFILE_TOML).expect("reviewed profile validates");
    let (mut checked, mut known) = (0usize, 0usize);
    let mut probe = |provider: &str, id: &str| {
        checked += 1;
        known += usize::from(agree(&profiles, provider, id));
    };

    for shape in shapes() {
        let mut versions: Vec<(u32, u32)> = Vec::new();
        for &(major, minor) in &shape.boundaries {
            versions.extend([(major, minor), (major.saturating_sub(1), 0)]);
            versions.extend([(major.saturating_sub(1), 9), (major.saturating_sub(1), 99)]);
            if minor > 0 {
                versions.push((major, minor - 1));
            }
        }
        for major in [1, 2, 3, 4, 5, 6, 7, 9, 10, 12, 99, 100] {
            for minor in [0, 1, 4, 5, 6, 7, 9, 10, 50, 99, 100] {
                versions.push((major, minor));
            }
        }
        versions.sort_unstable();
        versions.dedup();
        for (major, minor) in versions {
            let mut spellings = vec![format!("{major}{}{minor}", shape.separator)];
            if minor == 0 {
                spellings.push(major.to_string());
            }
            for number in spellings {
                let base = format!("{}{number}{}", shape.prefix, shape.suffix);
                probe(&shape.provider, &base);
                if shape.dated {
                    for date in ["-20261001", "-00000000", "-2026100", "-202610011", "-x"] {
                        probe(&shape.provider, &format!("{base}{date}"));
                    }
                }
            }
        }
        for id in &shape.declares {
            assert!(agree(&profiles, &shape.provider, id), "declared `{id}`");
        }
    }
    for (provider, id) in exact_models() {
        assert!(agree(&profiles, &provider, &id), "exact `{id}` resolves");
    }
    assert!(checked > 2_000 && known > 800, "{checked} / {known}");

    // Malformed and foreign ids, for every provider.
    for provider in PROVIDER_IDS {
        for id in [
            "",
            " ",
            "model",
            "test-model",
            "gpt-4",
            "gpt-",
            "gpt-5.6",
            "gpt-5.6-sol ",
            "gpt-5.-sol",
            "gpt-.6-sol",
            "gpt-5.6.1-sol",
            "gpt-005.6-sol",
            "gpt-５.6-sol",
            "GPT-5.6-sol",
            "gemini-3.5-flash",
            "kimi-k3.1",
            "kimi-3.1-pro",
            "llama3.1",
            "llama3.1:8b ",
            "claude-opus",
            "claude-opus-5-",
            "claude-opus-5-5-20261001-1",
            "claude-mythos-5",
            "claude-mythos-5-1",
            "claude-mythos-5-2",
            "claude-mythos-5-3",
            "claude-mythos-preview",
            "claude-3-haiku-20240307",
            "claude-zephyr-5-5",
            "sonnet-5-5",
            "bad model",
            "a/b",
            "https://x.invalid/m",
        ] {
            agree(&profiles, provider, id);
        }
    }
    assert!(!agree(&profiles, "nowhere", "gpt-6-astra"));
}

#[test]
fn every_allowed_id_every_default_and_the_holdout_pin_are_known() {
    let currency = table(include_str!("../../../xtask/model-currency.toml"));
    let mut allowed = 0usize;
    for (provider, entry) in currency["providers"].as_table().unwrap() {
        for id in strings(entry.get("allowed")) {
            assert!(check(provider, &id).is_ok(), "{provider}/{id}");
            allowed += 1;
        }
    }
    assert!(allowed >= 20, "{allowed}");
    let profile = table(PROFILE_TOML);
    let mut defaults = 0usize;
    for (provider, entry) in profile["providers"].as_table().unwrap() {
        if let Some(model) = entry.get("default_model").and_then(toml::Value::as_str) {
            assert!(check(provider, model).is_ok(), "default {provider}/{model}");
            defaults += 1;
        }
    }
    assert_eq!(defaults, PROVIDER_IDS.len());
    assert!(check(
        "openai",
        maos_bench::halt_eval::ORCHESTRATOR_OPENAI_EVAL_MODEL
    )
    .is_ok());
}

#[test]
fn admission_keeps_the_allow_list_narrower_than_the_runtime_grammar() {
    // The grammar knows a later Sonnet minor; policy does not admit it. A
    // driver used directly serves it with family facts (known_models_s5).
    let id = "claude-sonnet-5-6";
    assert!(check("anthropic", id).is_ok());
    let admitted = maos_bin::admission::admitted_models("anthropic", Some("claude-haiku-5-5"));
    assert!(!admitted.iter().any(|m| m == id), "{admitted:?}");
    assert!(admitted.iter().any(|m| m == "claude-sonnet-5-5"));
    // Every admitted id is known to the runtime check.
    for provider in PROVIDER_IDS {
        for model in maos_bin::admission::admitted_models(provider, None) {
            assert!(check(provider, &model).is_ok(), "{provider}/{model}");
        }
    }
}

#[test]
fn the_refusal_names_the_profile_file_and_never_the_credential_shaped_id() {
    let named = check("openai", "gpt-4").unwrap_err().to_string();
    assert!(named.contains("gpt-4") && named.contains("xtask/model-profiles.toml"));
    let hidden = check("openai", "sk-secret credential")
        .unwrap_err()
        .to_string();
    assert!(!hidden.contains("sk-secret"), "{hidden}");
}
