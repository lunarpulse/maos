#![forbid(unsafe_code)]
//! Which ids a reviewed profile resolves: forward inheritance above a family
//! baseline, and refusal below it or off every grammar. Synthetic documents,
//! because this crate carries no TOML parser; `maos-bin`'s
//! `known_models_parity_31_5` runs the same questions against the real file.

use maos_providers::model_profiles::{ModelProfiles, ProfileDocument, ProfileError, ProfileSource};
use serde_json::{json, Value};

fn document(models: Value) -> Value {
    json!({
        "schema": "maos.model-profiles/v2",
        "providers": {"anthropic": {"default_model": "unit-2-0", "continuation": "none"}},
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
                    {"at": "2.1", "declares": ["unit-2-1"], "docs": ["https://example.org/21"], "verified": "2026-02-01", "max_output_tokens": 200},
                    {"at": "2.2", "declares": ["unit-2-2"], "docs": ["https://example.org/22"], "verified": "2026-03-01", "max_output_tokens": 300}
                ]
            }
        },
        "models": models
    })
}

fn exact_only() -> Value {
    json!([{
        "provider": "anthropic",
        "id": "bespoke",
        "docs": ["https://example.org/bespoke"],
        "verified": "2026-04-01",
        "sampling": "accepted",
        "max_output_tokens": 400,
        "thinking": {"default_on": false, "off": {"kind": "none"}}
    }])
}

fn load(doc: Value) -> Result<ModelProfiles, ProfileError> {
    let doc: ProfileDocument = serde_json::from_value(doc).expect("document shape");
    ModelProfiles::validate(doc)
}

fn unknown(error: ProfileError) -> (String, String) {
    match error {
        ProfileError::UnknownModel(refusal) => (refusal.provider, refusal.id),
        other => panic!("expected UnknownModel, got {other:?}"),
    }
}

#[test]
fn an_exact_only_id_resolves_as_declared() {
    let profiles = load(document(exact_only())).unwrap();
    let resolved = profiles.resolve("anthropic", "bespoke").unwrap();
    assert_eq!(
        resolved.source,
        ProfileSource::Declared {
            entry: "models:bespoke".into()
        }
    );
    assert_eq!(resolved.facts["max_output_tokens"], 400);
}

#[test]
fn ids_above_the_baseline_inherit_from_the_newest_step_at_or_below_them() {
    let profiles = load(document(json!([]))).unwrap();
    for (id, from, max_output_tokens) in [
        // A later minor of the baseline major.
        ("unit-2-9", "unit@2.2", 300),
        // A later major.
        ("unit-3", "unit@2.2", 300),
        ("unit-40-1", "unit@2.2", 300),
        // Between two steps: the lower one decides.
        ("unit-2-1-20260301", "unit@2.1", 200),
        // A bare major is minor 0.
        ("unit-2-20260301", "unit@2.0", 100),
    ] {
        let resolved = profiles.resolve("anthropic", id).unwrap();
        assert_eq!(
            resolved.source,
            ProfileSource::Inherited { from: from.into() },
            "{id}"
        );
        assert_eq!(
            resolved.facts["max_output_tokens"], max_output_tokens,
            "{id}"
        );
    }
    let declared = profiles.resolve("anthropic", "unit-2-1").unwrap();
    assert_eq!(
        declared.source,
        ProfileSource::Declared {
            entry: "unit@2.1".into()
        }
    );
}

#[test]
fn an_id_below_the_baseline_is_unknown_even_when_an_exact_entry_names_it() {
    let profiles = load(document(json!([]))).unwrap();
    for id in ["unit-1-9", "unit-1", "unit-1-9-20260101"] {
        let refusal = profiles.resolve("anthropic", id).unwrap_err();
        assert_eq!(unknown(refusal), ("anthropic".into(), id.into()));
    }

    let named = json!([{
        "provider": "anthropic",
        "id": "unit-1-9",
        "docs": ["https://example.org/escape"],
        "verified": "2026-04-01",
        "sampling": "accepted"
    }]);
    let refused = load(document(named)).unwrap_err();
    let ProfileError::Invalid(message) = &refused else {
        panic!("expected the load-time refusal, got {refused:?}");
    };
    assert!(
        message.contains("below the baseline") && message.contains("unit-1-9"),
        "{message}"
    );
}

#[test]
fn an_id_on_no_grammar_and_no_exact_entry_is_unknown() {
    let profiles = load(document(exact_only())).unwrap();
    for id in [
        "bespoke-2",
        "other",
        "unit",
        "unit-",
        "unit-2-2-2026",
        "unit-2-2-20260101-x",
        "Unit-2-2",
        "",
    ] {
        let refusal = profiles.resolve("anthropic", id).unwrap_err();
        assert_eq!(unknown(refusal), ("anthropic".into(), id.into()), "{id:?}");
    }
    // The same id under another provider has no family or entry either.
    let refusal = profiles.resolve("openai", "unit-2-2").unwrap_err();
    assert_eq!(unknown(refusal), ("openai".into(), "unit-2-2".into()));
}
