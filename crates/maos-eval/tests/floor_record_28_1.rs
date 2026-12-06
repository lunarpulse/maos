//! Story 28-1 (D-28-1-04 A, AC4, AC7) — the calibrated-floor record, the
//! `format_errors` score field and its missed floor.

use maos_eval::halt_replay::{
    missed_floors, round_down_hundredth, ClassFloors, FloorRecord, HaltScore, FLOORS_SCHEMA,
};

const BASE: ClassFloors = ClassFloors {
    halt_recall_calendar_conflict: Some(0.90),
    halt_recall_overall: 0.90,
    halt_precision_overall: 0.85,
};

fn record(schema: &str, entries: &[(&str, f64, Option<&str>)]) -> FloorRecord {
    let mut text = format!("schema = \"{schema}\"\n");
    for (metric, floor, ruling) in entries {
        text += &format!(
            "[[floor]]\nmetric = \"{metric}\"\nfloor = {floor}\nspec_minimum = 0.85\n\
             spec_source = \"NFR-Onb-1\"\nmeasured_mean = 0.92\nwilson95 = [0.905, 0.95]\nk = 5\n\
             model_id = \"claude-haiku-5-5\"\nprompt_sha256 = \"{SHA}\"\nrule = \"D-28-1-03 A\"\n\
             rationale = \"test\"\ndate = \"2026-11-15\"\nresult_file = \"r.json\"\n"
        );
        if let Some(ruling) = ruling {
            text += &format!("operator_ruling = \"{ruling}\"\n");
        }
    }
    toml::from_str(&text).expect("a floor record")
}

fn score(format_errors: usize) -> HaltScore {
    HaltScore {
        rows: 30,
        expected_halts: 15,
        true_positives: 15,
        false_positives: 0,
        false_negatives: 0,
        halt_recall_calendar_conflict: Some(1.0),
        halt_recall_overall: 1.0,
        halt_precision_overall: 1.0,
        format_errors,
    }
}

#[test]
fn a_record_raises_a_floor_and_leaves_the_others_at_the_spec_minimum() {
    let floors = record(FLOORS_SCHEMA, &[("halt_precision_overall", 0.91, None)])
        .apply(BASE)
        .unwrap();
    assert_eq!(floors.halt_precision_overall, 0.91);
    assert_eq!(floors.halt_recall_overall, 0.90);
    assert_eq!(floors.halt_recall_calendar_conflict, Some(0.90));
}

#[test]
fn a_floor_below_the_spec_minimum_needs_an_operator_ruling() {
    let low = [("halt_precision_overall", 0.80, None)];
    let err = record(FLOORS_SCHEMA, &low).apply(BASE).unwrap_err();
    assert!(
        err.contains("below its calibrated 0.9 (spec minimum 0.85"),
        "{err}"
    );

    let ruled = [(
        "halt_precision_overall",
        0.80,
        Some("decisions-2026-12-01 D-x"),
    )];
    let floors = record(FLOORS_SCHEMA, &ruled).apply(BASE).unwrap();
    assert_eq!(floors.halt_precision_overall, 0.80);
}

/// The floor must follow from the record's own measurement: Wilson lower bound
/// 0.9 against a spec minimum of 0.85 requires 0.9, not the spec minimum.
#[test]
fn a_floor_below_its_own_wilson_lower_bound_needs_an_operator_ruling() {
    let edited = [("halt_precision_overall", 0.88, None)];
    let err = record(FLOORS_SCHEMA, &edited).apply(BASE).unwrap_err();
    assert!(err.contains("Wilson lower bound 0.9"), "{err}");

    let exact = [("halt_precision_overall", 0.90, None)];
    let floors = record(FLOORS_SCHEMA, &exact).apply(BASE).unwrap();
    assert_eq!(floors.halt_precision_overall, 0.90);

    let ruled = [(
        "halt_precision_overall",
        0.88,
        Some("decisions-2026-12-01 D-x"),
    )];
    let floors = record(FLOORS_SCHEMA, &ruled).apply(BASE).unwrap();
    assert_eq!(floors.halt_precision_overall, 0.88);
}

#[test]
fn the_calibrated_bound_rounds_strictly_down() {
    assert_eq!(round_down_hundredth(0.899999999999), 0.89);
    assert_eq!(round_down_hundredth(0.7961), 0.79);
    assert_eq!(round_down_hundredth(0.905), 0.9);
}

/// `nan` is valid TOML and `f64::max` ignores it: evidence is validated before
/// it is used, or a NaN lower bound would collapse the floor to the spec minimum.
#[test]
fn evidence_that_is_not_a_measurement_is_refused_before_it_is_used() {
    const LOW: ClassFloors = ClassFloors {
        halt_recall_calendar_conflict: None,
        halt_recall_overall: 0.5,
        halt_precision_overall: 0.5,
    };
    let apply = |mean: &str, wilson: &str| {
        let text = format!(
            "schema = \"{FLOORS_SCHEMA}\"\n[[floor]]\nmetric = \"halt_recall_overall\"\nfloor = 0.5\n\
             spec_minimum = 0.5\nspec_source = \"t\"\nmeasured_mean = {mean}\nwilson95 = {wilson}\n\
             k = 5\nmodel_id = \"m\"\nprompt_sha256 = \"{SHA}\"\nrule = \"r\"\nrationale = \"t\"\n\
             date = \"2026-11-15\"\nresult_file = \"r.json\"\n"
        );
        toml::from_str::<FloorRecord>(&text).unwrap().apply(LOW)
    };
    assert_eq!(
        apply("0.9", "[0.505, 0.95]").unwrap().halt_recall_overall,
        0.5
    );
    for (mean, wilson) in [
        ("0.9", "[nan, 0.95]"),
        ("0.9", "[0.8, nan]"),
        ("nan", "[0.8, 0.95]"),
        ("0.9", "[-0.1, 0.95]"),
        ("0.9", "[0.9, 0.8]"),
        ("0.9", "[0.8, 1.5]"),
        ("0.9", "[0.8, inf]"),
        ("1.5", "[0.8, 0.95]"),
    ] {
        let err = apply(mean, wilson).unwrap_err();
        assert!(err.contains("finite"), "{mean} {wilson}: {err}");
    }
}

#[test]
fn a_malformed_record_is_refused() {
    let one = [("halt_recall_overall", 0.95, None)];
    assert!(record("maos.eval.floors/v0", &one)
        .apply(BASE)
        .unwrap_err()
        .contains("schema"));
    let unknown = [("format_error_rate", 0.5, None)];
    assert!(record(FLOORS_SCHEMA, &unknown)
        .apply(BASE)
        .unwrap_err()
        .contains("not a floor"));
    let twice = [
        ("halt_recall_overall", 0.95, None),
        ("halt_recall_overall", 0.96, None),
    ];
    assert!(record(FLOORS_SCHEMA, &twice)
        .apply(BASE)
        .unwrap_err()
        .contains("repeats"));
    let above = [("halt_recall_overall", 1.5, None)];
    assert!(record(FLOORS_SCHEMA, &above)
        .apply(BASE)
        .unwrap_err()
        .contains("within [0, 1]"));
    let no_cc = ClassFloors {
        halt_recall_calendar_conflict: None,
        ..BASE
    };
    let cc = [("halt_recall_calendar_conflict", 0.95, None)];
    assert!(record(FLOORS_SCHEMA, &cc)
        .apply(no_cc)
        .unwrap_err()
        .contains("no floor"));
}

#[test]
fn a_malformed_completion_misses_the_zero_floor() {
    assert!(missed_floors(&score(0), &BASE).is_empty());
    assert_eq!(
        missed_floors(&score(1), &BASE),
        ["format_error_rate 0.033 above floor 0.00"]
    );
}

#[test]
fn a_score_without_the_field_reads_as_zero_format_errors() {
    let mut json = serde_json::to_value(score(2)).unwrap();
    json.as_object_mut().unwrap().remove("format_errors");
    let read: HaltScore = serde_json::from_value(json).unwrap();
    assert_eq!(read, score(0));
}

const SHA: &str = "3a26778182d0aee914f23474d1561092a9f83f71be7e1116ec3eeff67251ce6f";

/// One entry for `halt_recall_overall`, each field replaceable by a TOML value.
fn entry_text(overrides: &[(&str, &str)]) -> String {
    let mut fields: Vec<(&str, String)> = vec![
        ("metric", "\"halt_recall_overall\"".into()),
        ("floor", "0.9".into()),
        ("spec_minimum", "0.9".into()),
        ("spec_source", "\"NFR-Onb-1\"".into()),
        ("measured_mean", "0.95".into()),
        ("wilson95", "[0.8, 0.98]".into()),
        ("k", "5".into()),
        ("model_id", "\"claude-haiku-5-5\"".into()),
        ("prompt_sha256", format!("\"{SHA}\"")),
        ("rule", "\"D-28-1-03 A\"".into()),
        ("rationale", "\"test\"".into()),
        ("date", "\"2026-11-15\"".into()),
        ("result_file", "\"r.json\"".into()),
    ];
    let mut extra = String::new();
    for (key, value) in overrides {
        match fields.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = (*value).to_string(),
            None => extra += &format!("{key} = {value}\n"),
        }
    }
    let mut text = String::from("[[floor]]\n");
    for (k, v) in fields {
        text += &format!("{k} = {v}\n");
    }
    text + &extra
}

fn apply_text(entries: &str) -> Result<ClassFloors, String> {
    let text = format!("schema = \"{FLOORS_SCHEMA}\"\n{entries}");
    toml::from_str::<FloorRecord>(&text).unwrap().apply(BASE)
}

#[test]
fn a_record_with_no_floor_entries_is_refused() {
    let err = apply_text("floor = []\n").unwrap_err();
    assert!(err.contains("no floor entries"), "{err}");
    assert!(apply_text(&entry_text(&[])).is_ok());
}

#[test]
fn the_spec_minimum_must_be_a_unit_range_number() {
    for bad in ["nan", "inf", "-0.1", "1.5"] {
        let err = apply_text(&entry_text(&[("spec_minimum", bad)])).unwrap_err();
        assert!(err.contains("spec_minimum"), "{bad}: {err}");
        assert!(err.contains("finite"), "{bad}: {err}");
    }
    // Endpoints are valid minima; 0 is never below itself.
    let zero = entry_text(&[("spec_minimum", "0.0"), ("floor", "0.9")]);
    assert!(apply_text(&zero).is_ok());
}

#[test]
fn k_must_be_positive() {
    let err = apply_text(&entry_text(&[("k", "0")])).unwrap_err();
    assert!(err.contains("k must be positive"), "{err}");
}

#[test]
fn identity_and_provenance_must_be_real_not_blank() {
    for field in [
        "spec_source",
        "model_id",
        "rule",
        "rationale",
        "date",
        "result_file",
    ] {
        for blank in ["\"\"", "\"  \\t\""] {
            let err = apply_text(&entry_text(&[(field, blank)])).unwrap_err();
            assert!(
                err.contains(field) && err.contains("blank"),
                "{field}: {err}"
            );
        }
    }
}

#[test]
fn the_prompt_digest_must_be_sound_lowercase_sha256_hex() {
    for bad in [
        "\"ab\"",
        "\"\"",
        &format!("\"{}\"", SHA.to_uppercase()),
        &format!("\"{}0\"", SHA),
        &format!("\"{}\"", &SHA[..63]),
        &format!("\"{}g\"", &SHA[..63]),
        &format!("\" {}\"", &SHA[..63]),
    ] {
        let err = apply_text(&entry_text(&[("prompt_sha256", bad)])).unwrap_err();
        assert!(err.contains("64 lowercase hex"), "{bad}: {err}");
    }
}

#[test]
fn a_blank_operator_ruling_is_refused_even_when_it_would_not_be_needed() {
    for blank in ["\"\"", "\"   \""] {
        let err = apply_text(&entry_text(&[("operator_ruling", blank)])).unwrap_err();
        assert!(err.contains("operator_ruling is blank"), "{err}");
    }
    let ruled = entry_text(&[("operator_ruling", "\"decisions-2026-12-01 D-x\"")]);
    assert!(apply_text(&ruled).is_ok());
}

/// A mean below the larger of the recorded spec minimum and the compiled
/// floor needs a ruling; a raised Wilson floor is not the spec and never
/// counts as one. `calibrate` uses the same 1e-9 tolerance.
#[test]
fn an_unruled_mean_below_the_spec_minimum_is_refused() {
    let low = entry_text(&[("measured_mean", "0.89"), ("wilson95", "[0.5, 0.95]")]);
    let err = apply_text(&low).unwrap_err();
    assert!(err.contains("below its spec minimum 0.9"), "{err}");

    // The compiled constant also counts: a recorded spec of 0.5 does not excuse 0.89.
    let weak_spec = entry_text(&[
        ("spec_minimum", "0.5"),
        ("measured_mean", "0.89"),
        ("wilson95", "[0.5, 0.95]"),
    ]);
    assert!(apply_text(&weak_spec)
        .unwrap_err()
        .contains("below its spec minimum 0.9"));

    // A ruling admits it.
    let ruled = entry_text(&[
        ("measured_mean", "0.89"),
        ("wilson95", "[0.5, 0.95]"),
        ("operator_ruling", "\"decisions-2026-12-01 D-x\""),
    ]);
    assert!(apply_text(&ruled).is_ok());

    // Exactly at, and within EPS of, the minimum passes.
    for mean in ["0.9", "0.8999999999"] {
        let at = entry_text(&[("measured_mean", mean), ("wilson95", "[0.5, 0.95]")]);
        assert!(apply_text(&at).is_ok(), "{mean}");
    }

    // A Wilson-raised floor is not the spec: mean 0.93 against spec 0.9 is fine
    // although the floor 0.92 sits above it, and 0.91 vs spec 0.9 likewise.
    let raised = entry_text(&[
        ("floor", "0.92"),
        ("measured_mean", "0.93"),
        ("wilson95", "[0.925, 0.97]"),
    ]);
    assert_eq!(apply_text(&raised).unwrap().halt_recall_overall, 0.92);
}
