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
    anthropic, continuation_kind, continuation_table, kimi, responses, responses_table,
    served_output_cap, served_table, serviceable, thinking_default_on, API_VERSION,
    KIMI_PROFILE_VERIFIED, PROFILE_VERIFIED, RESPONSES_MIN_OUTPUT_TOKENS,
    RESPONSES_PROFILE_VERIFIED,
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

/// A transport that must never be reached: admission is decided before any request.
struct NoWire;

impl maos_domain::ports::IoSubsystemPort for NoWire {
    fn http_get(&self, _: &str) -> Result<Vec<u8>, maos_domain::ports::io_subsystem::IoError> {
        panic!("admission reached the transport")
    }

    fn http_post(
        &self,
        _: &str,
        _: &[u8],
        _: &[(&str, &str)],
    ) -> Result<Vec<u8>, maos_domain::ports::io_subsystem::IoError> {
        panic!("admission reached the transport")
    }
}

/// The tool turn is carried for exactly the ids the full resolver serves on the sent version:
/// every declared id, every family boundary spelling and sampled later versions, dated and
/// undated. An id the profile does not serve is never admitted, whatever its grammar matches.
#[test]
fn the_tool_turn_is_admitted_for_exactly_the_ids_the_full_resolver_serves() {
    use maos_domain::invariants::i1::{CapabilityToken, TokenId};
    use maos_domain::ports::continuation::{
        AuthenticatedScope, ContinuationRequest, OwnerAuthority, ToolDefinition,
    };
    use maos_domain::ports::inference::{InferenceOptions, InferenceRequest};
    use maos_providers::{AnthropicProvider, Provider};

    let profiles = parse(PROFILE_TOML).expect("reviewed profile validates");
    let token = CapabilityToken::new(TokenId([1; 16]), 7, 0, [0; 64]);
    let owner = OwnerAuthority::new(|_| {
        Some(AuthenticatedScope {
            principal: "p".into(),
            task: "t".into(),
        })
    })
    .owner_of(&token)
    .expect("owner");
    let driver = AnthropicProvider::with_api_key(
        maos_domain::outbound::fixture::policed(std::sync::Arc::new(NoWire)),
        "https://api.anthropic.com".into(),
        "claude-haiku-5-5".into(),
        "sk-ant-api03-PARITY-0123456789".into(),
    )
    .expect("driver");
    let admitted = |model: &str| {
        let request = InferenceRequest::new(
            7,
            token.clone(),
            "q".into(),
            InferenceOptions {
                max_tokens: 64,
                temperature: None,
                model_id: Some(model.to_owned()),
            },
            None,
            vec![],
        )
        .with_continuation(ContinuationRequest::first_turn(
            Some(owner.clone()),
            None,
            vec![ToolDefinition {
                name: "list_events".into(),
                description: "d".into(),
                input_schema: serde_json::json!({"type": "object"}),
            }],
        ));
        driver.check_intent(&request).is_ok()
    };

    let mut ids = literal_ids();
    for family in anthropic_families() {
        for &(major, minor) in &family.boundaries {
            for ver in [
                (major, minor),
                (major, minor + 1),
                (major + 1, 0),
                (major - 1, 9),
            ] {
                for spelling in [0u8, 1] {
                    for date in ["", "-20261001"] {
                        ids.push(id(&family.code, ver, spelling, date));
                    }
                }
            }
        }
    }
    ids.extend(
        [
            "claude-opus-6",
            "claude-sonnet-5-6",
            "claude-fable-5-2",
            "claude-fable-5-1-20261001",
        ]
        .map(str::to_owned),
    );
    ids.sort();
    ids.dedup();
    let mut admitted_ids = Vec::new();
    for model in &ids {
        let served = matches!(
            profiles.resolve("anthropic", model),
            Ok(profile) if profile.facts.get("served_api_version") == Some(&serde_json::json!(API_VERSION))
        );
        assert_eq!(admitted(model), served, "{model}");
        if served {
            admitted_ids.push(model.clone());
        }
    }
    let mut table: Vec<String> = served_table()
        .iter()
        .map(|(id, _)| (*id).to_owned())
        .collect();
    table.sort();
    assert_eq!(admitted_ids, table, "every served id and only those");
    assert!(ids.len() > 80, "{}", ids.len());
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

/// The `gpt-sol` ids the profile's `dialect` layers select, flattened from the
/// file as declared (not through the resolver), in declaration order.
fn declared_responses_ids(doc: &toml::Table) -> Vec<String> {
    let mut ids = Vec::new();
    for (_, family) in doc["families"].as_table().expect("families") {
        if family["provider"].as_str() != Some("openai") {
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
            let Some(list) = layer.get("dialect") else {
                continue;
            };
            assert_eq!(list["name"].as_str(), Some("responses"));
            for id in list["ids"].as_array().expect("dialect ids") {
                ids.push(id.as_str().expect("id").to_owned());
            }
        }
    }
    ids
}

/// Every OpenAI id worth asking both resolvers about: all declared ids and
/// exact entries, every family spelling over a grid of versions (the family
/// baselines and boundaries included), and malformed neighbors.
fn openai_probes(doc: &toml::Table) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for (_, family) in doc["families"].as_table().expect("families") {
        if family["provider"].as_str() != Some("openai") {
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
            for id in layer
                .get("declares")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
            {
                ids.push(id.as_str().expect("id").to_owned());
            }
        }
    }
    for model in doc["models"].as_array().expect("models") {
        if model["provider"].as_str() == Some("openai") {
            ids.push(model["id"].as_str().expect("id").to_owned());
        }
    }
    for suffix in ["sol", "terra", "luna", "astra"] {
        for major in [0, 1, 4, 5, 6, 7, 9, 10, 12, 99] {
            for minor in [0, 1, 2, 5, 6, 7, 9, 10, 99] {
                ids.push(format!("gpt-{major}.{minor}-{suffix}"));
                if minor == 0 {
                    ids.push(format!("gpt-{major}-{suffix}"));
                }
            }
        }
    }
    for odd in [
        "",
        "gpt-5.6-sol ",
        " gpt-5.6-sol",
        "GPT-5.6-SOL",
        "gpt-5.6-sol-20261001",
        "gpt-6-sol-20261001",
        "gpt-5.6",
        "gpt-sol",
        "gpt-5.-sol",
        "gpt-.6-sol",
        "gpt-5.6.1-sol",
        "gpt-005.6-sol",
        "gpt-100-sol",
        "gpt-6.100-sol",
        "gpt-6.1-sol\n",
        "gpt-4o",
        "o3",
    ] {
        ids.push(odd.to_owned());
    }
    ids.sort();
    ids.dedup();
    ids
}

/// The Responses selection the driver reads is the profile's `dialect`
/// declaration: the complete runtime table equals the flattened declaration
/// (same ids, same count, no duplicate, no extra), each entry carries the
/// resolved facts the request reads, and over every probe the projection
/// selects Responses exactly where the full resolver marks `dialect`, refuses
/// every other `gpt-sol` spelling, and leaves every other id to Chat.
#[test]
fn responses_plan_matches_reviewed_profile() {
    let doc: toml::Table = PROFILE_TOML.parse().expect("profile TOML");
    let profiles = parse(PROFILE_TOML).expect("reviewed profile validates");

    let mut declaration = declared_responses_ids(&doc);
    let mut table: Vec<String> = responses_table()
        .iter()
        .map(|(id, _)| (*id).to_owned())
        .collect();
    declaration.sort();
    table.sort();
    assert!(
        declaration.windows(2).all(|pair| pair[0] != pair[1]),
        "the profile declaration lists an id twice"
    );
    assert!(
        table.windows(2).all(|pair| pair[0] != pair[1]),
        "the runtime table lists an id twice"
    );
    assert_eq!(
        table.len(),
        declaration.len(),
        "the runtime table and the profile declaration differ in size"
    );
    assert_eq!(table, declaration);
    assert_eq!(
        declaration,
        ["gpt-5.6-sol", "gpt-6-luna", "gpt-6-sol", "gpt-6.1-sol"]
    );

    let mut newest = String::new();
    for (id, plan) in responses_table() {
        let profile = profiles.resolve("openai", id).expect("declared");
        assert_eq!(profile.facts["dialect"], "responses", "{id}");
        let levels: Vec<&str> = profile.facts["effort"]["levels"]
            .as_array()
            .expect("levels")
            .iter()
            .map(|level| level.as_str().expect("level"))
            .collect();
        assert_eq!(plan.effort_levels, levels.as_slice(), "{id}: effort levels");
        assert_eq!(profile.facts["sampling"], "omitted", "{id}: sampling");
        assert_eq!(
            profile.facts["usage_reasoning_key"], "output_tokens_details.reasoning_tokens",
            "{id}: usage key"
        );
        assert_eq!(profile.facts["thinking"]["default_on"], true, "{id}");
        let off = &profile.facts["thinking"]["off"];
        assert_eq!(
            levels.contains(&"none"),
            off["kind"] == "guaranteed" && off["value"] == "none",
            "{id}: none is the off switch exactly where the model takes it"
        );
        assert_eq!(
            profile.facts["max_output_tokens"].as_u64(),
            Some(u64::from(plan.max_output_tokens)),
            "{id}: output ceiling"
        );
        assert!(
            plan.max_output_tokens >= RESPONSES_MIN_OUTPUT_TOKENS,
            "{id}: the cap range must hold the Responses minimum"
        );
        assert!(profile.snapshot_date.is_none(), "{id}");
        if profile.verified > newest {
            newest = profile.verified.clone();
        }
    }
    assert_eq!(newest, RESPONSES_PROFILE_VERIFIED);

    let probes = openai_probes(&doc);
    let (mut selected, mut chat, mut unserved, mut unresolved) = (0usize, 0usize, 0usize, 0usize);
    for id in &probes {
        let full = profiles.resolve("openai", id);
        let marked = full.as_ref().is_ok_and(|profile| {
            profile.facts.get("dialect") == Some(&serde_json::json!("responses"))
        });
        assert_eq!(responses(id).is_some(), marked, "{id:?}: selection");
        match &full {
            Ok(profile) if marked => {
                assert!(serviceable("openai", id), "{id}");
                assert!(declaration.binary_search(id).is_ok(), "{id}");
                assert!(profile.facts.get("served_api_version").is_none());
                selected += 1;
            }
            Ok(profile) => {
                let sol = match &profile.source {
                    maos_providers::model_profiles::ProfileSource::Declared { entry } => entry,
                    maos_providers::model_profiles::ProfileSource::Inherited { from } => from,
                }
                .starts_with("gpt-sol@");
                // A resolved Sol id the profile does not select is not served
                // at all; any other resolved id stays on Chat.
                assert_eq!(serviceable("openai", id), !sol, "{id}");
                if sol {
                    unserved += 1;
                } else {
                    chat += 1;
                }
            }
            Err(ProfileError::UnknownModel(_)) => {
                assert!(responses(id).is_none(), "{id:?}");
                unresolved += 1;
            }
            Err(other) => panic!("{id:?}: {other:?}"),
        }
    }
    assert_eq!(selected, 4);
    assert!(
        unserved >= 8 && chat >= 20 && unresolved >= 80,
        "{selected} / {unserved} / {chat} / {unresolved} of {}",
        probes.len()
    );
    // The negative cases that matter: a Sol version beyond the reviewed three, an
    // alias spelling of one of them and the neighbors on Chat.
    for id in ["gpt-6.2-sol", "gpt-7-sol", "gpt-6.0-sol", "gpt-5.7-sol"] {
        assert!(profiles.resolve("openai", id).is_ok(), "{id}");
        assert!(
            responses(id).is_none() && !serviceable("openai", id),
            "{id}"
        );
    }
    for id in [
        "gpt-4o-mini",
        "gpt-4o-mini-2024-07-18",
        "gpt-5.6-terra",
        "gpt-6-astra",
        "gpt-5.6-luna",
        "gpt-6.1-luna",
        "gpt-6.2-luna",
    ] {
        assert!(responses(id).is_none() && serviceable("openai", id), "{id}");
    }
}

/// Every `openai.<id>` token of a manifest text, and every `model` of an
/// OpenAI `infer` rule of a workflow catalog.
fn shipped_openai_pins(text: &str) -> Vec<String> {
    let mut pins = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("openai.gpt-") {
        let tail = &rest[at + "openai.".len()..];
        let end = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '.'))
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
            if rule.get("provider").and_then(toml::Value::as_str) == Some("openai") {
                if let Some(model) = rule.get("model").and_then(toml::Value::as_str) {
                    pins.push(model.to_owned());
                }
            }
        }
    }
    pins
}

/// A shipped manifest or live catalog can only name an OpenAI id the driver
/// serves: one the reviewed profile knows and, for a Sol id, one it selects.
/// Anything else is refused at its first request.
#[test]
fn every_shipped_openai_pin_is_served_by_the_driver() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for dir in ["spirits", "templates", "examples"] {
        toml_files(&root.join(dir), &mut files);
    }
    let mut seen = 0usize;
    for file in &files {
        let text = std::fs::read_to_string(file).expect("toml file");
        for pin in shipped_openai_pins(&text) {
            seen += 1;
            assert!(
                maos_providers::known_models::check("openai", &pin).is_ok()
                    && serviceable("openai", &pin),
                "{}: pin `{pin}` is not served by the OpenAI driver",
                file.display()
            );
        }
    }
    assert!(seen >= 3, "the scan must find the shipped pins: {seen}");
}

/// Every id the profile declares, per provider: family and version `declares` plus exact
/// `[[models]]` entries, flattened from the file as written (not through the resolver).
fn declared_ids_by_provider(doc: &toml::Table) -> std::collections::BTreeSet<(String, String)> {
    let mut out = std::collections::BTreeSet::new();
    for (_, family) in doc["families"].as_table().expect("families") {
        let provider = family["provider"].as_str().expect("provider");
        let layers = std::iter::once(family).chain(
            family
                .get("versions")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten(),
        );
        for layer in layers {
            for id in layer
                .get("declares")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
            {
                out.insert((provider.to_owned(), id.as_str().expect("id").to_owned()));
            }
        }
    }
    for model in doc["models"].as_array().expect("models") {
        out.insert((
            model["provider"].as_str().expect("provider").to_owned(),
            model["id"].as_str().expect("id").to_owned(),
        ));
    }
    out
}

/// What the flattened declaration says a driver carries for one resolved id: the artifact kind
/// the profile names, where the id is also one the driver is sent (served on the sent version,
/// selected for Responses, or the one reviewed pin).
fn declared_capability(
    profiles: &ModelProfiles,
    provider: &str,
    id: &str,
) -> Option<maos_domain::ports::continuation::ContinuationKind> {
    use maos_domain::ports::continuation::ContinuationKind as Kind;
    let profile = profiles.resolve(provider, id).ok()?;
    let fact = profile.facts.get("continuation")?.as_str()?;
    match (provider, fact) {
        ("anthropic", "opaque-blocks") => profile
            .facts
            .get("served_api_version")
            .is_some_and(|version| version == API_VERSION)
            .then_some(Kind::AnthropicAssistantContent),
        ("openai", "opaque-items") => (profile.facts.get("dialect")
            == Some(&serde_json::json!("responses")))
        .then_some(Kind::OpenAiOutputItems),
        ("gemini", "part-signatures") => Some(Kind::GeminiModelContent),
        ("kimi", "full-assistant-message") => Some(Kind::KimiAssistantMessage),
        (_, "none") => None,
        other => panic!("{id}: a continuation fact no driver reads: {other:?}"),
    }
}

/// The complete runtime capability table equals the flattened profile declaration: the same
/// rows, no extra, none missing, every unsupported combination included, and every other
/// spelling of every family carries none.
#[test]
fn the_continuation_capability_table_equals_the_flattened_profile_declaration() {
    use std::collections::BTreeSet;
    let doc: toml::Table = PROFILE_TOML.parse().expect("profile TOML");
    let profiles = parse(PROFILE_TOML).expect("reviewed profile validates");
    let declared = declared_ids_by_provider(&doc);
    assert!(declared.len() >= 24, "{}", declared.len());

    let mut expected = BTreeSet::new();
    let mut unsupported = 0usize;
    for (provider, id) in &declared {
        let capability = declared_capability(&profiles, provider, id);
        assert_eq!(
            continuation_kind(provider, id),
            capability,
            "{provider}/{id}: the driver and the profile disagree"
        );
        match capability {
            Some(kind) => {
                expected.insert((provider.clone(), id.clone(), kind.as_str()));
            }
            None => unsupported += 1,
        }
    }
    let table: BTreeSet<(String, String, &str)> = continuation_table()
        .into_iter()
        .map(|(provider, id, kind)| (provider.to_owned(), id.to_owned(), kind.as_str()))
        .collect();
    assert_eq!(
        continuation_table().len(),
        table.len(),
        "a row is listed twice"
    );
    assert_eq!(
        table, expected,
        "the runtime table differs from the declaration"
    );
    // Twelve served Anthropic ids, three Sol pins and one Luna pin, one Gemini pin, one Kimi pin.
    assert_eq!(table.len(), 18);
    assert!(unsupported >= 8, "{unsupported}");

    // Declared ids that the profile says carry a continuation but no driver serves: the combinations
    // the table must show as unsupported.
    for (provider, id) in [
        ("anthropic", "claude-opus-4-5-20251101"),
        ("anthropic", "claude-haiku-4-5-20251001"),
        ("openai", "gpt-5.7-sol"),
        ("openai", "gpt-6.2-sol"),
    ] {
        assert!(
            continuation_kind(provider, id).is_none(),
            "{provider}/{id} is not served"
        );
    }
    // Every undeclared spelling carries none: grids of family spellings per provider.
    let mut probes: Vec<(&str, String)> = Vec::new();
    for id in openai_probes(&doc) {
        probes.push(("openai", id));
    }
    for family in ["opus", "sonnet", "haiku", "fable", "unknown"] {
        for major in [3, 4, 5, 6, 9] {
            for minor in [0, 1, 5, 6, 8, 9] {
                probes.push(("anthropic", format!("claude-{family}-{major}-{minor}")));
                probes.push((
                    "anthropic",
                    format!("claude-{family}-{major}-{minor}-20261001"),
                ));
            }
            probes.push(("anthropic", format!("claude-{family}-{major}")));
        }
    }
    for major in [2, 3, 4, 9] {
        for minor in [0, 1, 5, 6, 9] {
            probes.push(("gemini", format!("gemini-{major}.{minor}-flash-lite")));
            probes.push(("gemini", format!("gemini-{major}.{minor}-flash")));
            probes.push(("gemini", format!("gemini-{major}.{minor}-pro")));
            probes.push(("kimi", format!("kimi-k{major}.{minor}-pro")));
        }
        probes.push(("kimi", format!("kimi-k{major}-pro")));
    }
    for odd in [
        "",
        "gemini-3.5-flash-lite ",
        "GEMINI-3.5-FLASH-LITE",
        "kimi-k3.1-pro-0711",
    ] {
        probes.push(("gemini", odd.to_owned()));
        probes.push(("kimi", odd.to_owned()));
    }
    for provider in ["ollama", "unknown-provider"] {
        for id in ["llama3.1:8b", "qwen3", "gpt-6-sol", "claude-haiku-5-5", ""] {
            probes.push((provider, id.to_owned()));
        }
    }
    let (mut carried, mut refused) = (0usize, 0usize);
    for (provider, id) in &probes {
        let runtime = continuation_kind(provider, id);
        let wanted = expected
            .iter()
            .find(|(p, i, _)| p == provider && i == id)
            .map(|(_, _, kind)| *kind);
        assert_eq!(runtime.map(|k| k.as_str()), wanted, "{provider}/{id:?}");
        if runtime.is_some() {
            carried += 1;
        } else {
            refused += 1;
        }
    }
    assert!(carried >= 3 && refused >= 300, "{carried} / {refused}");
    // Ollama declares no artifact kind at all.
    for (provider, id) in declared.iter().filter(|(p, _)| p == "ollama") {
        assert_eq!(continuation_kind(provider, id), None, "{id}");
        assert_eq!(
            profiles.resolve(provider, id).unwrap().facts["continuation"],
            "none"
        );
    }
}

/// The three drivers' reviewed pins are the table's pins, and every id the driver sends
/// through a tool turn is one it already sends for a single turn.
#[test]
fn the_continuation_pins_are_served_pins() {
    for (provider, id, _) in continuation_table() {
        assert!(serviceable(provider, id), "{provider}/{id} is not served");
    }
    assert_eq!(
        (
            maos_providers::request_plan::GEMINI_TOOL_TURN_MODEL,
            maos_providers::request_plan::KIMI_TOOL_TURN_MODEL
        ),
        ("gemini-3.5-flash-lite", "kimi-k3.1-pro")
    );
}

// ---------------------------------------------------------------------------
// The complete drift gate.
//
// Every family grammar admits one or two digit numbers, so its version space
// is finite: (major, minor) in 0..=99 x 0..=99. The gate does not sample it.
// It enumerates every id of every grammar (both spellings of the minor, dated
// and undated), normalizes what each implementation says about each id into
// one row, and compares the two complete tables.
// ---------------------------------------------------------------------------

use std::collections::{BTreeMap, BTreeSet};

/// Everything either implementation decides about one `(provider, id)`, in one
/// shape. A refused id is the all-default row.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Row {
    resolves: bool,
    /// Whether the driver serves the id (`None` while the id is refused).
    serviceable: Option<bool>,
    served_cap: Option<u32>,
    off_sent: Option<String>,
    off_accepted: Option<String>,
    default_on: bool,
    efforts: Option<Vec<String>>,
    fixed_sampling: Option<bool>,
    off_available: Option<bool>,
    responses_max_output: Option<u32>,
    continuation: Option<&'static str>,
}

impl Row {
    /// The names of the fields on which the two rows differ.
    fn differing(&self, other: &Row) -> Vec<&'static str> {
        let mut out = Vec::new();
        macro_rules! compare {
            ($($field:ident),*) => {
                $(if self.$field != other.$field {
                    out.push(stringify!($field));
                })*
            };
        }
        compare!(
            resolves,
            serviceable,
            served_cap,
            off_sent,
            off_accepted,
            default_on,
            efforts,
            fixed_sampling,
            off_available,
            responses_max_output,
            continuation
        );
        out
    }
}

type Key = (String, String);
type Table = BTreeMap<Key, Row>;

fn levels(facts: &serde_json::Value) -> Vec<String> {
    facts["effort"]["levels"]
        .as_array()
        .expect("effort levels")
        .iter()
        .map(|level| level.as_str().expect("level").to_owned())
        .collect()
}

/// The row the full resolver and the reviewed declaration give `(provider, id)`.
fn full_row(profiles: &ModelProfiles, declared: &BTreeSet<Key>, provider: &str, id: &str) -> Row {
    use maos_providers::model_profiles::ProfileSource;
    let profile = match profiles.resolve(provider, id) {
        Ok(profile) => profile,
        Err(ProfileError::UnknownModel(_)) => return Row::default(),
        Err(other) => panic!("{provider}/{id:?}: {other:?}"),
    };
    let facts = &profile.facts;
    let mut row = Row {
        resolves: true,
        serviceable: Some(true),
        ..Row::default()
    };
    match provider {
        "anthropic" => {
            let served = facts.get("served_api_version") == Some(&serde_json::json!(API_VERSION));
            row.serviceable = Some(served);
            if served {
                row.served_cap = Some(
                    u32::try_from(facts["max_output_tokens"].as_u64().expect("ceiling"))
                        .expect("ceiling"),
                );
            }
            let (code, ver) = code_and_version(id);
            let off = &facts["thinking"]["off"];
            if driver_sends_switch(&code, ver) {
                row.off_sent = off["value"].as_str().map(str::to_owned);
            }
            if off["kind"].as_str() == Some("guaranteed") {
                row.off_accepted = off["value"].as_str().map(str::to_owned);
            }
            row.default_on = facts["thinking"]["default_on"].as_bool() == Some(true);
        }
        "openai" => {
            let label = match &profile.source {
                ProfileSource::Declared { entry } => entry,
                ProfileSource::Inherited { from } => from,
            };
            let responses = facts.get("dialect") == Some(&serde_json::json!("responses"));
            row.serviceable = Some(!label.starts_with("gpt-sol@") || responses);
            if responses {
                row.efforts = Some(levels(facts));
                row.responses_max_output = Some(
                    u32::try_from(facts["max_output_tokens"].as_u64().expect("ceiling"))
                        .expect("ceiling"),
                );
            }
        }
        "kimi" => {
            row.efforts = Some(levels(facts));
            row.fixed_sampling = Some(facts["sampling"].as_str() == Some("fixed"));
            row.off_available = Some(facts["thinking"]["off"]["kind"].as_str() != Some("none"));
            row.default_on = facts["thinking"]["default_on"].as_bool() == Some(true);
        }
        _ => {}
    }
    // A driver carries a tool turn only on the ids the profile declares.
    if declared.contains(&(provider.to_owned(), id.to_owned())) {
        row.continuation = declared_capability(profiles, provider, id).map(|kind| kind.as_str());
    }
    row
}

/// The row the compact runtime projections give `(provider, id)`.
fn compact_row(provider: &str, id: &str) -> Row {
    let resolves = maos_providers::known_models::check(provider, id).is_ok();
    let mut row = Row {
        resolves,
        serviceable: resolves.then(|| serviceable(provider, id)),
        continuation: continuation_kind(provider, id).map(|kind| kind.as_str()),
        ..Row::default()
    };
    match provider {
        "anthropic" => {
            row.served_cap = served_output_cap(id);
            if let Some(plan) = anthropic(id) {
                row.off_sent = plan.thinking_off.map(str::to_owned);
                row.off_accepted = plan.thinking_off_accepted.map(str::to_owned);
            }
            row.default_on = thinking_default_on(id);
        }
        "openai" => {
            if let Some(plan) = responses(id) {
                row.efforts = Some(plan.effort_levels.iter().map(|l| (*l).to_owned()).collect());
                row.responses_max_output = Some(plan.max_output_tokens);
            }
        }
        "kimi" => {
            if let Some(plan) = kimi(id) {
                row.efforts = Some(plan.effort_levels.iter().map(|l| (*l).to_owned()).collect());
                row.fixed_sampling = Some(plan.fixed_sampling);
                row.off_available = Some(plan.thinking_off_available);
                row.default_on = plan.thinking_default_on;
            }
        }
        _ => {}
    }
    row
}

/// A family grammar `<prefix>{major}[<separator>{minor}]<suffix>[-{date8}]`
/// and the reviewed boundaries of its family.
struct Grammar {
    provider: String,
    family: String,
    prefix: String,
    separator: char,
    suffix: String,
    dated: bool,
    /// Baseline, then every `at`, ascending.
    boundaries: Vec<(u32, u32)>,
}

/// The spellings of one number both parsers accept: unpadded, and a
/// two-digit zero-padded form below ten.
fn number_spellings(n: u32) -> Vec<String> {
    let mut out = vec![n.to_string()];
    if n < 10 {
        out.push(format!("{n:02}"));
    }
    out
}

impl Grammar {
    fn build(&self, major: &str, minor: Option<&str>, date: Option<&str>) -> String {
        let mut id = format!("{}{major}", self.prefix);
        if let Some(minor) = minor {
            id.push(self.separator);
            id.push_str(minor);
        }
        id.push_str(&self.suffix);
        if let Some(date) = date {
            id.push('-');
            id.push_str(date);
        }
        id
    }

    /// The canonical id of `(major, minor)`; `bare` leaves out a zero minor.
    fn spell(&self, (major, minor): (u32, u32), bare: bool, date: Option<&str>) -> String {
        self.build(
            &major.to_string(),
            (!bare).then(|| minor.to_string()).as_deref(),
            date,
        )
    }

    /// Every legal spelling of `(major, minor)`: each component padded or not
    /// independently, and for a zero minor the bare-major forms too.
    fn spellings(&self, (major, minor): (u32, u32), date: Option<&str>) -> Vec<String> {
        let mut out = Vec::new();
        for major in number_spellings(major) {
            if minor == 0 {
                out.push(self.build(&major, None, date));
            }
            for minor in number_spellings(minor) {
                out.push(self.build(&major, Some(&minor), date));
            }
        }
        out
    }

    /// The dates an id of this grammar is probed with.
    fn dates(&self) -> &'static [Option<&'static str>] {
        if self.dated {
            &[None, Some(DATE)]
        } else {
            &[None]
        }
    }

    /// What identifies a grammar across the two inventories.
    fn shape(&self) -> (String, String, char, String, bool) {
        (
            self.provider.clone(),
            self.prefix.clone(),
            self.separator,
            self.suffix.clone(),
            self.dated,
        )
    }
}

fn grammars() -> Vec<Grammar> {
    let doc: toml::Table = PROFILE_TOML.parse().expect("profile TOML");
    let mut out = Vec::new();
    for (name, family) in doc["families"].as_table().expect("families") {
        let grammar = family["grammar"].as_str().expect("grammar");
        let (prefix, rest) = grammar.split_once("{major}").expect("{major}");
        let dated = rest.contains("[-{date8}]");
        let rest = rest.strip_suffix("[-{date8}]").unwrap_or(rest);
        let (separator, suffix) = if let Some(tail) = rest.strip_prefix("[.{minor}]") {
            ('.', tail)
        } else if let Some(tail) = rest.strip_prefix("[-{minor}]") {
            ('-', tail)
        } else {
            panic!("unexpected grammar shape in the reviewed file")
        };
        let mut boundaries = vec![version(
            family["baseline_version"].as_str().expect("baseline"),
        )];
        for entry in family
            .get("versions")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
        {
            boundaries.push(version(entry["at"].as_str().expect("at")));
        }
        out.push(Grammar {
            provider: family["provider"].as_str().expect("provider").to_owned(),
            family: name.clone(),
            prefix: prefix.to_owned(),
            separator,
            suffix: suffix.to_owned(),
            dated,
            boundaries,
        });
    }
    out
}

/// The `(major, minor)` index space of a grammar: one or two digit numbers.
const SPACE: u32 = 100;

fn at_index(index: u32) -> (u32, u32) {
    (index / SPACE, index % SPACE)
}

fn index_of((major, minor): (u32, u32)) -> u32 {
    major * SPACE + minor
}

const DATE: &str = "20261001";

/// The families the compact runtime tables know, in the shape of the reviewed
/// grammars: the non-Anthropic table and the Anthropic step table, read from
/// the runtime and not from the profile.
fn compact_grammars() -> Vec<Grammar> {
    let (families, _) = maos_providers::known_models::inventory();
    let mut out: Vec<Grammar> = families
        .iter()
        .map(|f| Grammar {
            provider: f.provider.to_owned(),
            family: "compact".to_owned(),
            prefix: f.prefix.to_owned(),
            separator: '.',
            suffix: f.suffix.to_owned(),
            dated: false,
            boundaries: vec![f.baseline],
        })
        .collect();
    let mut steps: BTreeMap<&str, Vec<(u32, u32)>> = BTreeMap::new();
    for step in maos_providers::request_plan::anthropic_steps() {
        steps.entry(step.family).or_default().push(step.at);
    }
    for (name, boundaries) in steps {
        out.push(Grammar {
            provider: "anthropic".to_owned(),
            family: "compact".to_owned(),
            prefix: format!("claude-{name}-"),
            separator: '-',
            suffix: String::new(),
            dated: true,
            boundaries,
        });
    }
    out
}

/// The exact ids the reviewed file declares as `[[models]]` entries.
fn profile_exact(doc: &toml::Table) -> BTreeSet<Key> {
    doc["models"]
        .as_array()
        .expect("models")
        .iter()
        .map(|model| {
            (
                model["provider"].as_str().expect("provider").to_owned(),
                model["id"].as_str().expect("id").to_owned(),
            )
        })
        .collect()
}

/// The exact ids the compact table admits.
fn compact_exact() -> BTreeSet<Key> {
    maos_providers::known_models::inventory()
        .1
        .iter()
        .map(|(provider, id)| ((*provider).to_owned(), (*id).to_owned()))
        .collect()
}

/// Every id the grammars of either inventory admit (each version, each legal
/// spelling, undated and dated), every declared and exact id of either
/// inventory, and ids no grammar covers.
fn universe(declared: &BTreeSet<Key>) -> BTreeSet<Key> {
    let mut ids: BTreeSet<Key> = declared.clone();
    let doc: toml::Table = PROFILE_TOML.parse().expect("profile TOML");
    ids.extend(profile_exact(&doc));
    ids.extend(compact_exact());
    for grammar in grammars().into_iter().chain(compact_grammars()) {
        for index in 0..SPACE * SPACE {
            for date in grammar.dates() {
                for id in grammar.spellings(at_index(index), *date) {
                    ids.insert((grammar.provider.clone(), id));
                }
            }
        }
    }
    for provider in maos_providers::PROVIDER_IDS {
        for id in ["", "unknown", "gpt-4o", "llama3.1:8b", "claude-haiku-5-5"] {
            ids.insert(((*provider).to_owned(), id.to_owned()));
        }
    }
    ids
}

/// The two complete tables over the whole universe, and its size. A table holds
/// every id its implementation does not refuse outright, so an id one side
/// admits and the other refuses is an added or missing row.
fn tables() -> &'static (Table, Table, usize) {
    static TABLES: std::sync::OnceLock<(Table, Table, usize)> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| {
        let doc: toml::Table = PROFILE_TOML.parse().expect("profile TOML");
        let profiles = parse(PROFILE_TOML).expect("reviewed profile validates");
        let declared = declared_ids_by_provider(&doc);
        let universe = universe(&declared);
        let (mut full, mut compact) = (Table::new(), Table::new());
        for (provider, id) in &universe {
            for (table, row) in [
                (&mut full, full_row(&profiles, &declared, provider, id)),
                (&mut compact, compact_row(provider, id)),
            ] {
                if row != Row::default() {
                    table.insert((provider.clone(), id.clone()), row);
                }
            }
        }
        (full, compact, universe.len())
    })
}

/// What a failed row comparison may say: where it happened and which fields differ,
/// never a fact's value (an off-switch string, an effort level, a cap).
fn row_mismatch(context: &str, ordinal: u32, left: &Row, right: &Row) -> Option<String> {
    let fields = left.differing(right);
    (!fields.is_empty()).then(|| format!("{context} #{ordinal}: differs in {}", fields.join(",")))
}

/// Equality of two rows whose failure reports the probe ordinal and the differing field
/// names only.
fn assert_rows_equal(context: &str, ordinal: u32, left: &Row, right: &Row) {
    if let Some(report) = row_mismatch(context, ordinal, left, right) {
        panic!("{report}");
    }
}

/// Rows only the full table has (`missing`), only the compact table has
/// (`added`), and rows both have that differ (`altered`). Each report names
/// the kind, the row's ordinal in its own table (both tables are ordered by
/// key over a fixed universe, so the ordinal is deterministic) and, for an
/// altered row, the names of the differing fields. Never an id or a fact.
fn drift(full: &Table, compact: &Table) -> Vec<String> {
    let mut out = Vec::new();
    for (ordinal, (key, row)) in full.iter().enumerate() {
        match compact.get(key) {
            None => out.push(format!("missing #{ordinal}")),
            Some(other) if other != row => {
                out.push(format!(
                    "altered #{ordinal}: {}",
                    row.differing(other).join(",")
                ));
            }
            Some(_) => {}
        }
    }
    for (ordinal, key) in compact.keys().enumerate() {
        if !full.contains_key(key) {
            out.push(format!("added #{ordinal}"));
        }
    }
    out
}

/// The compact runtime tables and the reviewed profile name the same families
/// (provider, shape, baseline) and the same exact ids; a family or exact id on
/// one side only is red, so the scan universe cannot be narrowed to the
/// profile's own list. Counts only are reported.
#[test]
fn the_compact_and_reviewed_inventories_are_equal() {
    let doc: toml::Table = PROFILE_TOML.parse().expect("profile TOML");
    let by_shape = |grammars: Vec<Grammar>| {
        let len = grammars.len();
        let map: BTreeMap<_, _> = grammars
            .into_iter()
            .map(|g| (g.shape(), g.boundaries[0]))
            .collect();
        assert_eq!(map.len(), len, "two grammars of one shape");
        map
    };
    let (full, compact) = (by_shape(grammars()), by_shape(compact_grammars()));
    let only_full = full.keys().filter(|k| !compact.contains_key(*k)).count();
    let only_compact = compact.keys().filter(|k| !full.contains_key(*k)).count();
    let baselines = full
        .iter()
        .filter(|(shape, at)| compact.get(*shape).is_some_and(|other| other != *at))
        .count();
    assert_eq!(
        (only_full, only_compact, baselines),
        (0, 0, 0),
        "families only in the profile, only in the compact table, baselines that differ"
    );
    assert!(full.len() >= 10, "{}", full.len());

    let (full, compact) = (profile_exact(&doc), compact_exact());
    let only_full = full.difference(&compact).count();
    let only_compact = compact.difference(&full).count();
    assert_eq!(
        (only_full, only_compact),
        (0, 0),
        "exact ids only in the profile, only in the compact table"
    );
    assert!(!full.is_empty());
}

/// The compact projections and the full resolver give the same row for every id
/// of every grammar, every declared id and every exact entry: same resolution,
/// same served ceiling, same driver-sent and accepted off switch, same
/// default-on, same Kimi and Responses plans, same admission and same
/// continuation capability, unsupported combinations included.
#[test]
fn the_complete_normalized_tables_agree_over_the_whole_grammar_space() {
    let (full, compact, universe) = tables();
    let drifted = drift(full, compact);
    assert!(
        drifted.is_empty(),
        "{} rows drifted; first: {:#?}",
        drifted.len(),
        &drifted[..drifted.len().min(5)]
    );
    assert_eq!(full.len(), compact.len());
    // Ten grammars x 12_210 spellings (each component padded or not; a bare
    // major is the zero minor), the four Anthropic ones also dated, plus
    // declared, exact and foreign ids.
    assert!(*universe > 170_000, "{universe}");
    let resolved = full.values().filter(|row| row.resolves).count();
    assert!(resolved > 40_000, "{resolved}");
    // Unsupported combinations are rows too: resolved but not served, and
    // resolved without a tool turn.
    let unserved = full
        .values()
        .filter(|row| row.serviceable == Some(false))
        .count();
    let carried = full
        .values()
        .filter(|row| row.continuation.is_some())
        .count();
    assert!(unserved > 1_000, "{unserved}");
    assert_eq!(carried, 18, "the continuation rows of the declaration");
    let served = full.values().filter(|row| row.served_cap.is_some()).count();
    assert_eq!(served, served_table().len());
    assert_eq!(
        full.values()
            .filter(|row| row.responses_max_output.is_some())
            .count(),
        responses_table().len()
    );
}

/// The ids the reviewed file names exactly: every `served` and `dialect` id
/// and every declared id that carries a tool turn.
fn exact_ids(doc: &toml::Table, full_of: &dyn Fn(&str, &str) -> Row) -> BTreeSet<Key> {
    let mut out = BTreeSet::new();
    for family in doc["families"].as_table().expect("families").values() {
        let provider = family["provider"].as_str().expect("provider");
        let layers = std::iter::once(family).chain(
            family
                .get("versions")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten(),
        );
        for layer in layers {
            for list in ["served", "dialect"] {
                for id in layer
                    .get(list)
                    .and_then(|list| list["ids"].as_array())
                    .into_iter()
                    .flatten()
                {
                    out.insert((provider.to_owned(), id.as_str().expect("id").to_owned()));
                }
            }
        }
    }
    for (provider, id) in declared_ids_by_provider(doc) {
        if full_of(&provider, &id).continuation.is_some() {
            out.insert((provider, id));
        }
    }
    out
}

/// One implementation's row at every version of a grammar, in version order.
fn scan(grammar: &Grammar, row: &dyn Fn(&str, &str) -> Row) -> Vec<Row> {
    (0..SPACE * SPACE)
        .map(|index| {
            row(
                &grammar.provider,
                &grammar.spell(at_index(index), false, None),
            )
        })
        .collect()
}

/// Indexes where a row differs from the one before (index 0 starts the first).
fn change_points(rows: &[Row]) -> Vec<u32> {
    (0..rows.len())
        .filter(|&i| i == 0 || rows[i] != rows[i - 1])
        .map(|i| u32::try_from(i).expect("index"))
        .collect()
}

/// The version partition of each grammar, derived by scanning both
/// implementations over the whole finite version space: the change points are
/// the same, lie only on boundaries the reviewed file declares, and every
/// reviewed interval is constant at its endpoints, their predecessors and
/// successors and an interior point. The scan covers all 10_000 versions, so
/// the intervals tile the grammar's decisions with nothing left to sample.
#[test]
fn the_version_partitions_derived_from_both_implementations_are_the_reviewed_boundaries() {
    let doc: toml::Table = PROFILE_TOML.parse().expect("profile TOML");
    let profiles = parse(PROFILE_TOML).expect("reviewed profile validates");
    let declared = declared_ids_by_provider(&doc);
    let full_of = |provider: &str, id: &str| full_row(&profiles, &declared, provider, id);

    let steps: Vec<_> = maos_providers::request_plan::anthropic_steps().collect();
    let exact = exact_ids(&doc, &full_of);
    let mut partitions = 0usize;
    for grammar in grammars() {
        let full = scan(&grammar, &full_of);
        let compact = scan(&grammar, &compact_row);
        let (full_points, compact_points) = (change_points(&full), change_points(&compact));
        assert_eq!(
            full_points, compact_points,
            "{}: the implementations partition the versions differently",
            grammar.family
        );
        let reviewed: Vec<u32> = grammar.boundaries.iter().map(|b| index_of(*b)).collect();
        assert!(reviewed.windows(2).all(|pair| pair[0] < pair[1]));
        // An id the file names exactly (served, sent through Responses, or
        // carrying a tool turn) is a point of its own: it and its successor
        // start a decision.
        let spelled: BTreeMap<String, u32> = (0..SPACE * SPACE)
            .flat_map(|index| {
                grammar
                    .spellings(at_index(index), None)
                    .into_iter()
                    .map(move |id| (id, index))
            })
            .collect();
        let mut allowed: BTreeSet<u32> = reviewed.iter().copied().collect();
        for (provider, id) in &exact {
            if *provider == grammar.provider {
                if let Some(index) = spelled.get(id) {
                    allowed.extend([*index, index + 1]);
                }
            }
        }
        for point in &full_points[1..] {
            assert!(
                allowed.contains(point),
                "{}: a change point at {:?} is neither a reviewed boundary nor an exact id",
                grammar.family,
                at_index(*point)
            );
        }
        assert!(
            full_points.contains(&reviewed[0]),
            "{}: the baseline is a change point",
            grammar.family
        );
        if grammar.provider == "anthropic" {
            let code = grammar
                .family
                .strip_prefix("claude-")
                .expect("claude family");
            let own: Vec<_> = steps.iter().filter(|step| step.family == code).collect();
            assert!(!own.is_empty(), "{}", grammar.family);
            assert_eq!(
                own[0].at, grammar.boundaries[0],
                "{}: baseline",
                grammar.family
            );
            assert!(own.windows(2).all(|pair| pair[0].at < pair[1].at));
            for step in &own {
                assert!(
                    grammar.boundaries.contains(&step.at),
                    "{}: a compact step at {:?} is not a reviewed boundary",
                    grammar.family,
                    step.at
                );
                assert!(
                    full_points.contains(&index_of(step.at)),
                    "{}: a compact step at {:?} changes no decision",
                    grammar.family,
                    step.at
                );
            }
        }

        let mut bounds: Vec<u32> = allowed.iter().copied().collect();
        bounds.push(SPACE * SPACE);
        // Below the baseline every version is refused alike.
        let mut intervals = vec![(0, bounds[0])];
        intervals.extend(bounds.windows(2).map(|pair| (pair[0], pair[1])));
        assert_eq!(
            intervals.iter().map(|(lo, hi)| hi - lo).sum::<u32>(),
            SPACE * SPACE
        );
        for (lo, hi) in intervals {
            if lo == hi {
                continue;
            }
            let probes = [
                Some(lo),
                lo.checked_add(1),
                Some(lo + (hi - lo) / 2),
                hi.checked_sub(2),
                hi.checked_sub(1),
            ];
            for index in probes
                .into_iter()
                .flatten()
                .filter(|i| (lo..hi).contains(i))
            {
                let (first_full, full) = (&full, &full[index as usize]);
                let compact = &compact[index as usize];
                assert_rows_equal(&grammar.family, index, full, compact);
                assert_rows_equal(
                    &format!("{}: not constant over its interval", grammar.family),
                    index,
                    full,
                    &first_full[lo as usize],
                );
            }
            partitions += 1;
        }
    }
    assert!(partitions >= 20, "{partitions}");
}

/// Every id one edit away from `id`: a deletion, and an insertion or
/// substitution at every position of every ASCII character (all 128, control
/// characters and tab and newline included). Non-ASCII characters are three
/// representatives, one per UTF-8 width: both parsers read the id as bytes and
/// accept only ASCII digits and the grammar's ASCII literals (the compact ones
/// by `is_ascii_digit` on bytes and literal prefix, suffix and separator; the
/// full one by byte classes), so every byte of 0x80 or above is a non-matching
/// byte exactly like `a`, and a width only changes how many such bytes there
/// are.
fn neighbours(id: &str) -> BTreeSet<String> {
    let alphabet: Vec<char> = (0u8..128).map(char::from).chain(['é', '５', '𝟓']).collect();
    let chars: Vec<char> = id.chars().collect();
    let mut out = BTreeSet::new();
    for at in 0..=chars.len() {
        for extra in &alphabet {
            let mut inserted = chars.clone();
            inserted.insert(at, *extra);
            out.insert(inserted.into_iter().collect());
        }
        if at < chars.len() {
            let mut deleted = chars.clone();
            deleted.remove(at);
            out.insert(deleted.into_iter().collect());
            for extra in &alphabet {
                let mut replaced = chars.clone();
                replaced[at] = *extra;
                out.insert(replaced.into_iter().collect());
            }
        }
    }
    out.remove(id);
    out
}

/// Malformed spellings: every single-edit neighbour of each reviewed boundary,
/// its predecessor and successor (every legal spelling, undated and dated)
/// resolves alike in both implementations, and a snapshot date's value never
/// changes the decision, only its shape.
#[test]
fn single_edit_malformed_neighbours_of_every_boundary_resolve_alike() {
    let doc: toml::Table = PROFILE_TOML.parse().expect("profile TOML");
    let profiles = parse(PROFILE_TOML).expect("reviewed profile validates");
    let declared = declared_ids_by_provider(&doc);
    let (mut checked, mut resolved) = (0usize, 0usize);
    for grammar in grammars() {
        let mut seeds = BTreeSet::new();
        for boundary in &grammar.boundaries {
            let index = index_of(*boundary);
            for version in [
                index.checked_sub(1),
                Some(index),
                index.checked_add(1).filter(|i| *i < SPACE * SPACE),
            ]
            .into_iter()
            .flatten()
            .map(at_index)
            {
                for date in grammar.dates() {
                    seeds.extend(grammar.spellings(version, *date));
                }
            }
        }
        let mut probes = BTreeSet::new();
        for seed in &seeds {
            probes.extend(neighbours(seed));
            probes.insert(seed.clone());
        }
        if grammar.dated {
            // The date is read for its shape alone.
            let base = grammar.boundaries[0];
            let reference = full_row(
                &profiles,
                &declared,
                &grammar.provider,
                &grammar.spell(base, false, Some(DATE)),
            );
            assert!(reference.resolves);
            for date in ["00000000", "99999999", "20260230", "19700101"] {
                let id = grammar.spell(base, false, Some(date));
                assert_rows_equal(
                    &format!("{}: a date", grammar.family),
                    0,
                    &full_row(&profiles, &declared, &grammar.provider, &id),
                    &reference,
                );
                assert_rows_equal(
                    &format!("{}: a date (compact)", grammar.family),
                    0,
                    &compact_row(&grammar.provider, &id),
                    &reference,
                );
            }
        }
        for (ordinal, id) in probes.iter().enumerate() {
            let (full, compact) = (
                full_row(&profiles, &declared, &grammar.provider, id),
                compact_row(&grammar.provider, id),
            );
            assert_rows_equal(
                &format!("{}: a malformed neighbour", grammar.family),
                u32::try_from(ordinal).expect("ordinal"),
                &full,
                &compact,
            );
            checked += 1;
            resolved += usize::from(full.resolves);
        }
    }
    assert!(checked > 1_000_000, "{checked}");
    assert!(
        resolved > 100 && resolved < checked / 4,
        "{resolved} / {checked}"
    );
}

/// A failed row comparison names the probe and the differing fields and prints no fact: a
/// changed off-switch string or effort level never reaches the report.
#[test]
fn a_row_mismatch_reports_ordinal_and_field_names_not_values() {
    let base = Row {
        resolves: true,
        off_sent: Some("OFFSWITCH-SENTINEL-A".into()),
        efforts: Some(vec!["LEVEL-SENTINEL-A".into()]),
        ..Row::default()
    };
    let changed = Row {
        off_sent: Some("OFFSWITCH-SENTINEL-B".into()),
        efforts: Some(vec!["LEVEL-SENTINEL-B".into()]),
        ..base.clone()
    };
    let report = row_mismatch("grammar", 7, &base, &changed).expect("rows differ");
    assert_eq!(report, "grammar #7: differs in off_sent,efforts");
    assert!(!report.contains("SENTINEL"), "{report}");
    assert!(row_mismatch("grammar", 7, &base, &base).is_none());
    let panicked = std::panic::catch_unwind(|| assert_rows_equal("grammar", 7, &base, &changed))
        .expect_err("a difference panics");
    let text = panicked
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panicked.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .expect("panic text");
    assert_eq!(text, report);
}

/// The gate reports each kind of drift, from either side: a row only one table
/// has, a row both have that differ, and a row the other lacks.
#[test]
fn the_gate_reports_added_missing_and_altered_rows_from_either_side() {
    // The gate function alone, on a table and its mirror: independent of any
    // real drift between the implementations.
    let full = &tables().0;
    let compact = full;
    let served = ("anthropic".to_owned(), "claude-sonnet-5-5".to_owned());
    let unsupported = (
        "anthropic".to_owned(),
        "claude-opus-4-5-20251101".to_owned(),
    );
    assert!(compact[&served].served_cap.is_some());
    assert_eq!(compact[&unsupported].served_cap, None);
    assert!(compact[&unsupported].resolves);

    let only = |table: &Table, key: &Key| {
        let mut table = table.clone();
        table.remove(key);
        table
    };
    let changed = |table: &Table, key: &Key, edit: fn(&mut Row)| {
        let mut table = table.clone();
        edit(table.get_mut(key).expect("row"));
        table
    };
    let kind = |report: Vec<String>| {
        assert_eq!(report.len(), 1, "{report:?}");
        report[0].split(' ').next().expect("kind").to_owned()
    };

    // A mismatch on an exact profile entry is reported by kind, ordinal and
    // field name; neither the id nor a fact value is printed.
    let exact = ("openai".to_owned(), "gpt-4o-mini".to_owned());
    assert!(compact.contains_key(&exact));
    let ordinal = full.keys().position(|key| *key == exact).expect("ordinal");
    let report = drift(
        full,
        &changed(compact, &exact, |row| {
            row.off_sent = Some("between_tools".into());
            row.serviceable = Some(false);
        }),
    );
    assert_eq!(
        report,
        [format!("altered #{ordinal}: serviceable,off_sent")]
    );
    let missing = drift(full, &only(compact, &exact));
    assert_eq!(missing, [format!("missing #{ordinal}")]);

    // A compact-only change and a full-only change, each of the three kinds.
    assert_eq!(kind(drift(full, &only(compact, &served))), "missing");
    assert_eq!(kind(drift(&only(full, &served), compact)), "added");
    for edit in [
        (|row: &mut Row| row.served_cap = Some(1)) as fn(&mut Row),
        |row| row.off_sent = Some("disabled".into()),
        |row| row.default_on = !row.default_on,
        |row| row.continuation = None,
        |row| row.serviceable = Some(false),
    ] {
        assert_eq!(
            kind(drift(full, &changed(compact, &served, edit))),
            "altered"
        );
        assert_eq!(
            kind(drift(&changed(full, &served, edit), compact)),
            "altered"
        );
    }
    let mut admitted = compact.clone();
    admitted.insert(
        ("anthropic".to_owned(), "claude-opus-4-4".to_owned()),
        Row {
            resolves: true,
            ..Row::default()
        },
    );
    assert_eq!(kind(drift(full, &admitted)), "added");
    assert!(drift(full, compact).is_empty());
}
