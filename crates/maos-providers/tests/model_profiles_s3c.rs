#![forbid(unsafe_code)]
//! S3c strict resolution, offline: with hermetic synthetic profiles (no claim
//! about any real vendor), an id is served only when an exact entry or a family
//! grammar at or above its baseline covers it. Below-baseline ids and exact
//! entries that try to escape the baseline are invalid; forward ids inherit and
//! declared ids keep declared provenance; unusable defaults fail the load.

use maos_providers::model_profiles::{
    check_default_syntax, ModelProfiles, ProfileDocument, ProfileError, ProfileSource,
};
use serde_json::{json, Value};

fn document() -> Value {
    json!({
        "schema": "maos.model-profiles/v2",
        "providers": {
            "anthropic": {"default_model": "unit-2-0", "api_version": "test-api-v1", "continuation": "none"},
            "openai": {"default_model": "flat-1", "continuation": "none"}
        },
        "families": {
            "unit": {
                "provider": "anthropic",
                "grammar": "unit-{major}[-{minor}][-{date8}]",
                "baseline_version": "2.0",
                "declares": ["unit-2-0"],
                "docs": ["https://example.org/baseline"],
                "verified": "2026-01-01",
                "sampling": "accepted",
                "max_output_tokens": 100,
                "thinking": {"default_on": false, "off": {"kind": "none"}},
                "versions": [
                    {"at": "2.2", "declares": ["unit-2-2"], "docs": ["https://example.org/22"], "verified": "2026-03-01", "sampling": "fixed"}
                ]
            }
        },
        "models": [
            {"provider": "anthropic", "id": "unit-2-1-20260301", "docs": ["https://example.org/exact"], "verified": "2026-04-01", "sampling": "fixed"},
            {"provider": "openai", "id": "flat-1", "docs": ["https://example.org/flat"], "verified": "2026-05-02", "max_output_tokens": 400, "sampling": "accepted", "thinking": {"default_on": false, "off": {"kind": "none"}}}
        ]
    })
}

fn validate(doc: Value) -> Result<ModelProfiles, ProfileError> {
    let doc: ProfileDocument = serde_json::from_value(doc).expect("fixture shape");
    ModelProfiles::validate(doc)
}

fn unknown(provider: &str, id: &str) -> ProfileError {
    ProfileError::UnknownModel {
        provider: provider.into(),
        id: id.into(),
    }
}

#[test]
fn declared_exact_and_forward_ids_resolve_with_their_own_provenance() {
    let profiles = validate(document()).unwrap();
    let declared = |id: &str| profiles.resolve("anthropic", id).unwrap();

    assert_eq!(
        declared("unit-2-0").source,
        ProfileSource::Declared {
            entry: "unit@2.0".into()
        }
    );
    assert_eq!(
        declared("unit-2-2").source,
        ProfileSource::Declared {
            entry: "unit@2.2".into()
        }
    );
    // Undeclared ids at or above the baseline inherit the nearest boundary at
    // or below them.
    assert_eq!(
        declared("unit-2-1").source,
        ProfileSource::Inherited {
            from: "unit@2.0".into()
        }
    );
    for forward in ["unit-2-3", "unit-3", "unit-9-9"] {
        let resolved = declared(forward);
        assert_eq!(
            resolved.source,
            ProfileSource::Inherited {
                from: "unit@2.2".into()
            },
            "{forward}"
        );
        assert_eq!(resolved.facts["sampling"], "fixed", "{forward}");
    }
    let dated = declared("unit-3-0-20270101");
    assert_eq!(dated.snapshot_date, Some(*b"20270101"));
    assert!(matches!(dated.source, ProfileSource::Inherited { .. }));
    // An exact entry on a family id is declared by its own `models:` key.
    let exact = declared("unit-2-1-20260301");
    assert_eq!(
        exact.source,
        ProfileSource::Declared {
            entry: "models:unit-2-1-20260301".into()
        }
    );
    assert_eq!(exact.snapshot_date, Some(*b"20260301"));
    // An exact-only model (no family) is served by its entry alone.
    let flat = profiles.resolve("openai", "flat-1").unwrap();
    assert_eq!(
        flat.source,
        ProfileSource::Declared {
            entry: "models:flat-1".into()
        }
    );
    assert_eq!(flat.facts["max_output_tokens"], 400);
}

#[test]
fn ids_below_the_baseline_or_outside_every_grammar_are_unknown() {
    let profiles = validate(document()).unwrap();
    for id in [
        "unit-1-9",
        "unit-1",
        "unit-1-9-20260101",
        "unit-preview",
        "unit",
        "other-2-0",
        "flat-2",
        "",
    ] {
        assert_eq!(
            profiles.resolve("anthropic", id),
            Err(unknown("anthropic", id)),
            "{id:?}"
        );
    }
    // Only an exact entry covers an id outside every grammar, and only for its
    // own provider.
    assert_eq!(
        profiles.resolve("anthropic", "flat-1"),
        Err(unknown("anthropic", "flat-1"))
    );
    assert_eq!(
        profiles.resolve("openai", "unit-2-0"),
        Err(unknown("openai", "unit-2-0"))
    );
    assert_eq!(
        profiles.resolve("unlisted", "unit-2-0"),
        Err(unknown("unlisted", "unit-2-0"))
    );
}

#[test]
fn an_exact_entry_cannot_escape_the_family_baseline() {
    for id in ["unit-1-9", "unit-1", "unit-1-9-20260101"] {
        let mut doc = document();
        doc["models"].as_array_mut().unwrap().push(json!({
            "provider": "anthropic", "id": id,
            "docs": ["https://example.org/old"], "verified": "2026-01-01", "sampling": "accepted"
        }));
        let error = validate(doc).expect_err(id);
        let ProfileError::Invalid(message) = &error else {
            panic!("{id}: expected a load failure, got {error:?}");
        };
        assert!(
            message.contains("below the baseline") && message.contains(id),
            "{id}: {message}"
        );
    }
    // The same overlay at the baseline is fine and keeps its own provenance.
    let mut doc = document();
    doc["models"].as_array_mut().unwrap().push(json!({
        "provider": "anthropic", "id": "unit-2-0-20260101",
        "docs": ["https://example.org/at"], "verified": "2026-06-01", "sampling": "fixed"
    }));
    let profiles = validate(doc).unwrap();
    let at = profiles.resolve("anthropic", "unit-2-0-20260101").unwrap();
    assert_eq!(
        at.source,
        ProfileSource::Declared {
            entry: "models:unit-2-0-20260101".into()
        }
    );
}

#[test]
fn an_unusable_default_model_fails_the_load_with_a_typed_error() {
    for (default, detail) in [
        // below the family baseline
        ("unit-1-9", "unknown model"),
        // covered by nothing
        ("not-covered", "unknown model"),
        // not an audit-safe token
        ("unit-2-0\n", "audit-safe"),
        ("unit 2-0", "audit-safe"),
        ("https://unit-2-0", "audit-safe"),
    ] {
        let mut doc = document();
        doc["providers"]["anthropic"]["default_model"] = json!(default);
        match validate(doc) {
            Err(ProfileError::InvalidDefault {
                provider,
                model,
                detail: found,
            }) => {
                assert_eq!((provider.as_str(), model.as_str()), ("anthropic", default));
                assert!(found.contains(detail), "{default:?}: {found}");
            }
            other => panic!("{default:?}: expected InvalidDefault, got {other:?}"),
        }
    }
    // A provider may declare no default at all.
    let mut doc = document();
    doc["providers"]["openai"]
        .as_object_mut()
        .unwrap()
        .remove("default_model");
    assert_eq!(validate(doc).unwrap().default_model("openai"), None);
}

#[test]
fn the_default_syntax_contract_is_shared_with_the_host() {
    assert!(check_default_syntax("anthropic", "claude-haiku-5-5").is_ok());
    assert!(check_default_syntax("ollama", "llama3.1:8b").is_ok());
    assert!(check_default_syntax("nope", "claude-haiku-5-5").is_err());
    for bad in ["", "a b", "a\nb", "https://x", "é"] {
        assert!(check_default_syntax("anthropic", bad).is_err(), "{bad:?}");
    }
    assert!(check_default_syntax("anthropic", &"a".repeat(257)).is_err());
}
