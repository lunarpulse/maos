#![forbid(unsafe_code)]

use maos_providers::model_profiles::{ModelProfiles, ProfileDocument, ProfileSource};
use serde_json::{json, Value};

// Synthetic capabilities are deliberately not claims about any real vendor.
fn document() -> Value {
    json!({
        "schema": "maos.model-profiles/v2",
        "providers": {"anthropic": {"default_model": "unit-2-0", "api_version": "test-api-v1", "continuation": "none"}},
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
                "thinking": {"default_on": false, "off": {"kind": "guaranteed", "value": "disabled", "max_effort": "high"}},
                "reasoning_budget": {"kind": "manual", "knob": "budget", "strict": false},
                "effort": {"levels": ["low", "high"], "default": "high"},
                "versions": [
                    {"at": "2.1", "declares": ["unit-2-1"], "docs": ["https://example.org/21"], "verified": "2026-02-01", "max_output_tokens": 200, "effort": {"levels": ["low", "medium", "high"]}},
                    {"at": "2.2", "declares": ["unit-2-2"], "docs": ["https://example.org/22"], "verified": "2026-03-01", "unset": ["reasoning_budget"], "thinking": {"off": {"kind": "none"}}, "effort": {"default": "medium"}}
                ]
            }
        },
        "models": [
            {"provider": "anthropic", "id": "unit-2-2-20260101", "docs": ["https://example.org/exact"], "verified": "2026-04-01", "sampling": "fixed"},
            {"provider": "anthropic", "id": "special-preview", "inherit": "unit@2.2", "docs": ["https://example.org/special"], "verified": "2026-05-01", "max_output_tokens": 300},
            {"provider": "anthropic", "id": "standalone", "docs": ["https://example.org/standalone"], "verified": "2026-05-02", "max_output_tokens": 400, "sampling": "accepted", "thinking": {"default_on": false, "off": {"kind": "none"}}}
        ]
    })
}

fn validate(doc: Value) -> Result<ModelProfiles, String> {
    let doc: ProfileDocument = serde_json::from_value(doc).map_err(|e| e.to_string())?;
    ModelProfiles::validate(doc).map_err(|e| e.to_string())
}

#[test]
fn ordered_merges_and_provenance_distinguish_exact_declared_and_inherited_ids() {
    let profiles = validate(document()).unwrap();
    assert_eq!(profiles.default_model("anthropic"), Some("unit-2-0"));
    assert_eq!(profiles.default_model("missing"), None);
    let baseline = profiles.resolve("anthropic", "unit-2-0").unwrap();
    assert_eq!(
        baseline.source,
        ProfileSource::Declared {
            entry: "unit@2.0".into()
        }
    );
    assert_eq!(baseline.verified, "2026-01-01");
    assert_eq!(baseline.snapshot_date, None);
    let at_boundary = profiles.resolve("anthropic", "unit-2-2").unwrap();
    assert_eq!(
        at_boundary.source,
        ProfileSource::Declared {
            entry: "unit@2.2".into()
        }
    );
    assert_eq!(at_boundary.verified, "2026-03-01");
    assert_eq!(at_boundary.facts["max_output_tokens"], 200);
    assert_eq!(at_boundary.facts["api_version"], "test-api-v1");
    assert_eq!(
        at_boundary.facts["effort"],
        json!({"levels": ["low", "medium", "high"], "default": "medium"})
    );
    assert_eq!(
        at_boundary.facts["thinking"],
        json!({"default_on": false, "off": {"kind": "none"}})
    );
    assert!(at_boundary.facts.get("reasoning_budget").is_none());
    for metadata in ["at", "declares", "docs", "verified"] {
        assert!(
            at_boundary.facts.get(metadata).is_none(),
            "{metadata} is entry metadata"
        );
    }
    for id in ["unit-2-2-20260201", "unit-3", "unit-3-1"] {
        let inherited = profiles.resolve("anthropic", id).unwrap();
        assert_eq!(
            inherited.source,
            ProfileSource::Inherited {
                from: "unit@2.2".into()
            }
        );
        assert_eq!(inherited.facts, at_boundary.facts);
        assert_eq!(inherited.verified, "2026-03-01");
    }
    let overlay = profiles.resolve("anthropic", "unit-2-2-20260101").unwrap();
    assert_eq!(overlay.snapshot_date, Some(*b"20260101"));
    assert_eq!(
        overlay.source,
        ProfileSource::Declared {
            entry: "models:unit-2-2-20260101".into()
        }
    );
    assert_eq!(overlay.verified, "2026-04-01");
    assert_eq!(overlay.facts["sampling"], "fixed");
    assert_eq!(overlay.facts["max_output_tokens"], 200);
    let dated_inherited = profiles.resolve("anthropic", "unit-2-2-20260201").unwrap();
    assert_eq!(dated_inherited.snapshot_date, Some(*b"20260201"));
    let standalone = profiles.resolve("anthropic", "special-preview").unwrap();
    assert_eq!(standalone.snapshot_date, None);
    assert_eq!(
        standalone.source,
        ProfileSource::Declared {
            entry: "models:special-preview".into()
        }
    );
    assert_eq!(standalone.verified, "2026-05-01");
    assert_eq!(standalone.facts["max_output_tokens"], 300);
    assert_eq!(standalone.facts["effort"], at_boundary.facts["effort"]);
    let independent = profiles.resolve("anthropic", "standalone").unwrap();
    assert_eq!(
        independent.source,
        ProfileSource::Declared {
            entry: "models:standalone".into()
        }
    );
    assert_eq!(independent.facts["api_version"], "test-api-v1");
    assert_eq!(independent.facts["max_output_tokens"], 400);
    for id in [
        "unit-1-9",
        "unit-222",
        "unit-2-2-2026010",
        "unit-2-2-suffix",
        "missing",
    ] {
        assert!(
            profiles.resolve("anthropic", id).is_err(),
            "must not resolve {id}"
        );
    }
    assert!(profiles.resolve("other", "unit-2-2").is_err());
}

#[test]
fn load_rejects_real_grammar_overlap_and_invalid_boundaries() {
    let mut ambiguous = document();
    let mut other = ambiguous["families"]["unit"].clone();
    // Both grammars match unit-2-0; distinct strings are not proof of disjointness.
    other["grammar"] = json!("unit-{major}-{minor}");
    other["declares"] = json!([]);
    other["versions"] = json!([]);
    ambiguous["families"]["other"] = other;
    assert!(validate(ambiguous).is_err());

    let mut unsorted = document();
    unsorted["families"]["unit"]["versions"]
        .as_array_mut()
        .unwrap()
        .swap(0, 1);
    assert!(validate(unsorted).is_err());
    let mut duplicate = document();
    duplicate["families"]["unit"]["versions"][1]["at"] = json!("2.1");
    assert!(validate(duplicate).is_err());
    let mut misplaced = document();
    misplaced["families"]["unit"]["declares"] = json!(["unit-2-2"]);
    assert!(validate(misplaced).is_err());
    let mut backwards = document();
    backwards["models"].as_array_mut().unwrap().push(json!({"provider":"anthropic", "id":"unit-1-9", "docs":["https://example.org/old"], "verified":"2026-01-01"}));
    assert!(validate(backwards).is_err());
}

#[test]
fn default_and_individually_ambiguous_grammars_fail_at_load() {
    let mut bad_default = document();
    bad_default["providers"]["anthropic"]["default_model"] = json!("not-covered");
    assert!(validate(bad_default).is_err());

    let mut ambiguous = document();
    ambiguous["families"]["unit"]["grammar"] = json!("unit-{major}{minor}");
    ambiguous["families"]["unit"]["declares"] = json!([]);
    ambiguous["families"]["unit"]["versions"] = json!([]);
    ambiguous["providers"]["anthropic"]["default_model"] = json!("unit-20");
    ambiguous["models"] = json!([]);
    assert!(validate(ambiguous).is_err());
}

#[test]
fn exact_overlay_takes_precedence_even_when_the_id_is_also_declared() {
    let mut doc = document();
    doc["families"]["unit"]["versions"][1]["declares"] = json!(["unit-2-2", "unit-2-2-20260101"]);
    let profiles = validate(doc).unwrap();
    let result = profiles.resolve("anthropic", "unit-2-2-20260101").unwrap();
    assert_eq!(
        result.source,
        ProfileSource::Declared {
            entry: "models:unit-2-2-20260101".into()
        }
    );
    assert_eq!(result.facts["sampling"], "fixed");
    assert_eq!(result.verified, "2026-04-01");
}

#[test]
fn verification_date_tracks_newest_contributor_not_just_selected_boundary() {
    let mut doc = document();
    doc["families"]["unit"]["versions"][0]["verified"] = json!("2026-06-01");
    let profiles = validate(doc).unwrap();
    let inherited = profiles.resolve("anthropic", "unit-3").unwrap();
    assert_eq!(inherited.verified, "2026-06-01");
    let overlay = profiles.resolve("anthropic", "unit-2-2-20260101").unwrap();
    assert_eq!(overlay.verified, "2026-06-01");
}

#[test]
fn exact_only_models_and_provider_without_a_default() {
    let mut doc = document();
    doc["providers"]["anthropic"]
        .as_object_mut()
        .unwrap()
        .remove("default_model");
    let profiles = validate(doc).unwrap();
    assert_eq!(profiles.default_model("anthropic"), None);
    assert!(profiles.resolve("anthropic", "special-preview").is_ok());
}

#[test]
fn structural_tier_grammar_respects_enums_optional_minor_and_width() {
    let mut doc = document();
    let family = &mut doc["families"]["unit"];
    family["grammar"] = json!("unit-{major}[-{minor}]-{tier}");
    family["tiers"] = json!(["small", "large"]);
    family["declares"] = json!(["unit-2-small"]);
    family["versions"][0]["declares"] = json!(["unit-2-1-small"]);
    family["versions"][1]["declares"] = json!(["unit-2-2-large"]);
    doc["providers"]["anthropic"]["default_model"] = json!("unit-2-small");
    doc["models"] = json!([]);
    let profiles = validate(doc).unwrap();
    assert!(profiles.resolve("anthropic", "unit-2-small").is_ok());
    assert!(profiles.resolve("anthropic", "unit-2-2-large").is_ok());
    assert!(profiles.resolve("anthropic", "unit-03-01-small").is_ok());
    for invalid in [
        "unit-2-medium",
        "unit-222-small",
        "unit-2-222-small",
        "unit-2-small-extra",
    ] {
        assert!(profiles.resolve("anthropic", invalid).is_err(), "{invalid}");
    }
}

#[test]
fn invalid_metadata_inheritance_and_required_field_removal_are_rejected() {
    let mut missing = document();
    missing["families"]["unit"]["versions"][1]["unset"] = json!(["sampling"]);
    assert!(validate(missing).is_err());
    let mut no_target = document();
    no_target["models"][1]["inherit"] = json!("missing@2.2");
    assert!(validate(no_target).is_err());
    let mut untrusted_docs = document();
    untrusted_docs["families"]["unit"]["docs"] = json!(["http://example.org/insecure"]);
    assert!(validate(untrusted_docs).is_err());
    let mut missing_host = document();
    missing_host["families"]["unit"]["docs"] = json!(["https:///no-host"]);
    assert!(validate(missing_host).is_err());
    let mut user_with_no_host = document();
    user_with_no_host["families"]["unit"]["docs"] = json!(["https://reviewer@/guide"]);
    assert!(validate(user_with_no_host).is_err());
    let mut invalid_date = document();
    invalid_date["families"]["unit"]["verified"] = json!("not-a-date");
    assert!(validate(invalid_date).is_err());
}

#[test]
fn baseline_can_clear_an_inherited_optional_provider_fact() {
    let mut doc = document();
    doc["providers"]["anthropic"]["usage_reasoning_key"] = json!("usage.reasoning_tokens");
    doc["families"]["unit"]["unset"] = json!(["usage_reasoning_key"]);
    let profiles = validate(doc).unwrap();
    let family = profiles.resolve("anthropic", "unit-2-0").unwrap();
    assert!(family.facts.get("usage_reasoning_key").is_none());
    let independent = profiles.resolve("anthropic", "standalone").unwrap();
    assert_eq!(
        independent.facts["usage_reasoning_key"],
        "usage.reasoning_tokens"
    );
}

#[test]
fn a_version_boundary_must_change_resolved_facts() {
    let mut doc = document();
    // These explicitly set fields to their baseline values, so this is a
    // semantic no-op despite the layer containing syntactic assignments.
    doc["families"]["unit"]["versions"][0]["max_output_tokens"] = json!(100);
    doc["families"]["unit"]["versions"][0]["effort"]["levels"] = json!(["low", "high"]);
    assert!(validate(doc).is_err());
}

#[test]
fn continuation_must_be_resolved_explicitly() {
    let mut doc = document();
    doc["providers"]["anthropic"]
        .as_object_mut()
        .unwrap()
        .remove("continuation");
    assert!(validate(doc).is_err());
}

#[test]
fn an_exact_overlay_cannot_shadow_an_id_its_family_lists_as_served() {
    let mut doc = document();
    doc["families"]["unit"]["versions"][1]["declares"] = json!(["unit-2-2", "unit-2-2-20260101"]);
    doc["families"]["unit"]["versions"][1]["served"] =
        json!({"api_version": "test-api-v1", "ids": ["unit-2-2-20260101"]});
    let error = validate(doc.clone()).unwrap_err();
    assert!(error.contains("served"), "{error}");

    // Listing a different id keeps the overlay legal and the listed id marked.
    doc["families"]["unit"]["versions"][1]["served"] =
        json!({"api_version": "test-api-v1", "ids": ["unit-2-2"]});
    let profiles = validate(doc).unwrap();
    assert_eq!(
        profiles.resolve("anthropic", "unit-2-2").unwrap().facts["served_api_version"],
        "test-api-v1"
    );
    assert!(profiles
        .resolve("anthropic", "unit-2-2-20260101")
        .unwrap()
        .facts
        .get("served_api_version")
        .is_none());
}

// A synthetic OpenAI family with one declared id per layer.
fn openai_document() -> Value {
    json!({
        "schema": "maos.model-profiles/v2",
        "providers": {"openai": {"default_model": "unit-2-sol", "continuation": "none"}},
        "families": {
            "unit": {
                "provider": "openai",
                "grammar": "unit-{major}[.{minor}]-sol",
                "baseline_version": "2.0",
                "declares": ["unit-2-sol"],
                "docs": ["https://example.org/baseline"],
                "verified": "2026-01-01",
                "sampling": "omitted",
                "max_output_tokens": 100,
                "thinking": {"default_on": true, "off": {"kind": "none"}},
                "effort": {"levels": ["low", "high"], "default": "high"},
                "dialect": {"name": "responses", "ids": ["unit-2-sol"]},
                "versions": [
                    {"at": "2.1", "declares": ["unit-2.1-sol"], "docs": ["https://example.org/21"], "verified": "2026-02-01", "max_output_tokens": 200}
                ]
            }
        },
        "models": []
    })
}

#[test]
fn a_dialect_layer_marks_only_its_listed_ids_and_is_never_inherited() {
    let profiles = validate(openai_document()).unwrap();
    let listed = profiles.resolve("openai", "unit-2-sol").unwrap();
    assert_eq!(listed.facts["dialect"], "responses");
    // Declared by a later layer that lists nothing, and inherited by an
    // undeclared later version: neither is selected.
    for id in ["unit-2.1-sol", "unit-2.2-sol", "unit-3-sol"] {
        let resolved = profiles.resolve("openai", id).unwrap();
        assert!(resolved.facts.get("dialect").is_none(), "{id}");
    }
}

#[test]
fn a_dialect_layer_is_refused_unless_it_is_responses_on_openai_and_lists_declared_ids() {
    let refuse = |edit: &dyn Fn(&mut Value), needle: &str| {
        let mut doc = openai_document();
        edit(&mut doc);
        let error = validate(doc).unwrap_err();
        assert!(error.contains(needle), "{error}");
    };
    refuse(
        &|d| d["families"]["unit"]["dialect"]["name"] = json!("chat"),
        "`dialect.name` is only `responses`",
    );
    refuse(
        &|d| d["families"]["unit"]["dialect"]["ids"] = json!(["unit-2.1-sol"]),
        "which this layer does not declare",
    );
    refuse(
        &|d| d["families"]["unit"]["dialect"]["ids"] = json!(["unit-2-sol", "unit-2-sol"]),
        "twice",
    );
    refuse(
        &|d| d["families"]["unit"]["dialect"]["ids"] = json!([]),
        "lists no id",
    );
    // The provider must be OpenAI: the same layer on another provider is refused.
    let mut doc = document();
    doc["families"]["unit"]["dialect"] = json!({"name": "responses", "ids": ["unit-2-0"]});
    let error = validate(doc).unwrap_err();
    assert!(error.contains("on an OpenAI family"), "{error}");
}

#[test]
fn an_exact_overlay_cannot_shadow_an_id_its_family_selects_for_a_dialect() {
    let overlay = |id: &str| json!({"provider": "openai", "id": id, "docs": ["https://example.org/exact"], "verified": "2026-04-01", "max_output_tokens": 50});
    let mut doc = openai_document();
    doc["models"] = json!([overlay("unit-2-sol")]);
    let error = validate(doc).unwrap_err();
    assert!(error.contains("dialect"), "{error}");

    // An id the family does not list stays overlayable, and the listed one stays marked.
    let mut doc = openai_document();
    doc["models"] = json!([overlay("unit-2.1-sol")]);
    let profiles = validate(doc).unwrap();
    assert_eq!(
        profiles.resolve("openai", "unit-2.1-sol").unwrap().facts["max_output_tokens"],
        50
    );
    assert_eq!(
        profiles.resolve("openai", "unit-2-sol").unwrap().facts["dialect"],
        "responses"
    );

    // An exact entry cannot carry the list itself.
    let mut doc = openai_document();
    let mut own = overlay("unit-2.1-sol");
    own["dialect"] = json!({"name": "responses", "ids": ["unit-2.1-sol"]});
    doc["models"] = json!([own]);
    assert!(validate(doc)
        .unwrap_err()
        .contains("only for family layers"));
}

#[test]
fn an_exact_overlay_cannot_change_the_continuation_its_family_declares() {
    // Unit family: continuation `none` from the provider.
    let overlay = |continuation: &str| {
        let mut doc = document();
        doc["models"] = json!([{
            "provider": "anthropic", "id": "unit-2-1-20260101",
            "docs": ["https://example.org/exact"], "verified": "2026-04-01",
            "continuation": continuation
        }]);
        doc
    };
    let error = validate(overlay("opaque-blocks")).unwrap_err();
    assert!(error.contains("`continuation`"), "{error}");
    // The same kind restates the declaration and is harmless.
    let profiles = validate(overlay("none")).unwrap();
    assert_eq!(
        profiles
            .resolve("anthropic", "unit-2-1-20260101")
            .unwrap()
            .facts["continuation"],
        "none"
    );
    // A standalone model has no family fact to conflict with and may declare its own.
    let mut doc = document();
    doc["models"][2]["continuation"] = json!("opaque-blocks");
    assert_eq!(
        validate(doc)
            .unwrap()
            .resolve("anthropic", "standalone")
            .unwrap()
            .facts["continuation"],
        "opaque-blocks"
    );
}
