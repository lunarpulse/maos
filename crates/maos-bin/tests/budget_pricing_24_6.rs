//! Story 24.6 — the budget policy and price arithmetic against an independent integer oracle.
#![cfg(all(feature = "network", unix))]

use maos_bin::budget_policy::{window_of, BudgetPolicy, Price};

fn base() -> serde_json::Value {
    serde_json::json!({
        "version": 1, "delta_ms": 1000, "max_admissions": 2, "max_outstanding": 1,
        "max_attempt_micro_usd": 1000,
        "prices": [{"provider":"local","model":"m","in_micro_per_1k":7,"out_micro_per_1k":13,"max_input_tokens":1000,"default":true}],
        "budgets": [{"spirit":"s1","limit_micro_usd":100}],
    })
}

fn rejects(edit: impl FnOnce(&mut serde_json::Value)) {
    let mut value = base();
    edit(&mut value);
    assert!(BudgetPolicy::parse(&value.to_string()).is_err(), "{value}");
}

#[test]
fn a_valid_policy_parses_and_every_malformed_one_is_refused() {
    let policy = BudgetPolicy::parse(&base().to_string()).expect("valid");
    assert_eq!(
        (
            policy.delta_ns,
            policy.max_admissions,
            policy.max_outstanding
        ),
        (1_000_000_000, 2, 1)
    );
    assert_eq!(policy.max_attempt_num, 1_000_000);
    assert_eq!(policy.budgets["s1"], 100);
    assert_eq!(policy.default_model("local"), Some("m"));
    assert!(
        policy.price("local", "other").is_none(),
        "an unpriced model has no price"
    );
    rejects(|v| v["version"] = 2.into());
    rejects(|v| v["delta_ms"] = 0.into());
    rejects(|v| v["max_admissions"] = 0.into());
    rejects(|v| v["prices"][0]["in_micro_per_1k"] = (-1).into());
    rejects(|v| v["prices"][0]["out_micro_per_1k"] = 100_000_001u64.into());
    rejects(|v| v["prices"][0]["max_input_tokens"] = 0.into());
    rejects(|v| v["prices"][0]["max_input_tokens"] = 100_000_001u64.into());
    rejects(|v| {
        v["prices"][0]
            .as_object_mut()
            .unwrap()
            .remove("max_input_tokens");
    });
    // Story 35.4: zero is a budget (it refuses every attempt, `budget_zero`); only a limit above
    // the maximum is out of range.
    let mut zero = base();
    zero["budgets"][0]["limit_micro_usd"] = 0.into();
    assert_eq!(
        BudgetPolicy::parse(&zero.to_string()).unwrap().budgets["s1"],
        0
    );
    rejects(|v| v["budgets"][0]["limit_micro_usd"] = 1_000_000_000_001u64.into());
    rejects(|v| v["budgets"][0]["spirit"] = "a/b".into());
    rejects(|v| v["surprise"] = 1.into());
    rejects(|v| {
        let dup = v["prices"][0].clone();
        v["prices"].as_array_mut().unwrap().push(dup);
    });
    rejects(|v| {
        let dup = v["budgets"][0].clone();
        v["budgets"].as_array_mut().unwrap().push(dup);
    });
    // A repeated key in the file text is refused too.
    let text = r#"{"version":1,"version":1,"delta_ms":1,"max_admissions":1,"max_outstanding":1,
        "max_attempt_micro_usd":1,"prices":[],"budgets":[]}"#;
    assert!(BudgetPolicy::parse(text).is_err());
}

#[test]
fn spend_is_a_weighted_numerator_with_no_intermediate_rounding() {
    let price = Price {
        in_per_1k: 7,
        out_per_1k: 13,
        max_input_tokens: 1000,
        max_output_tokens: None,
    };
    let oracle = |i: u64, o: u64| i as u128 * 7 + o as u128 * 13;
    for (i, o) in [(0, 0), (1, 1), (999, 1), (1000, 1000), (123_456, 7)] {
        assert_eq!(price.numerator(i, o).map(u128::from), Some(oracle(i, o)));
    }
    // Split rounding: three 1-token frames cost 3 × 20 numerator units = 60, never 3 × floor.
    let split: u64 = (0..3).map(|_| price.numerator(1, 1).unwrap()).sum();
    assert_eq!(split, 60);
    assert!(
        price.numerator(u64::MAX, 1).is_none(),
        "overflow is refused, never saturated"
    );
    // Equality against `1000 × limit` is not a breach; one unit above is.
    let limit_micro = 20u128;
    assert!(!(20_000u128 > limit_micro * 1000));
    assert!(20_001u128 > limit_micro * 1000);
}

#[test]
fn the_window_is_the_utc_calendar_month_half_open() {
    const SEC: u64 = 1_000_000_000;
    let day = 86_400 * SEC;
    assert_eq!(window_of(0), "1970-01");
    assert_eq!(window_of(31 * day - 1), "1970-01");
    assert_eq!(window_of(31 * day), "1970-02");
    // 2024-02-29 is a leap day; 2024-03-01 starts the next window.
    let feb29 = 19_782 * day; // days from 1970-01-01 to 2024-02-29
    assert_eq!(window_of(feb29), "2024-02");
    assert_eq!(window_of(feb29 + day), "2024-03");
    assert_eq!(window_of(1_700_000_000 * SEC), "2023-11");
}

fn with_output_ceiling(value: serde_json::Value) -> serde_json::Value {
    let mut policy = base();
    policy["prices"][0]["max_output_tokens"] = value;
    policy
}

#[test]
fn a_price_row_may_pin_an_output_ceiling_within_the_input_bound() {
    // Absent is accepted and carries no ceiling.
    let absent = BudgetPolicy::parse(&base().to_string()).expect("absent field");
    assert_eq!(absent.price("local", "m").unwrap().max_output_tokens, None);
    for accepted in [1u64, 4096, 100_000_000] {
        let policy = BudgetPolicy::parse(&with_output_ceiling(accepted.into()).to_string())
            .expect("ceiling inside 1..=100,000,000");
        assert_eq!(
            policy.price("local", "m").unwrap().max_output_tokens,
            Some(accepted)
        );
    }
    for refused in [
        serde_json::json!(0),
        serde_json::json!(100_000_001u64),
        serde_json::json!(-1),
        serde_json::json!(1.5),
        serde_json::json!("4096"),
    ] {
        let error = BudgetPolicy::parse(&with_output_ceiling(refused.clone()).to_string());
        assert!(error.is_err(), "{refused} must refuse the file");
    }
    // The refusal text is fixed and echoes no value.
    let error = BudgetPolicy::parse(&with_output_ceiling(0.into()).to_string()).unwrap_err();
    assert_eq!(error, "budget policy max_output_tokens is out of range");
    // `version` stays 1: the field is not a new schema version.
    assert!(BudgetPolicy::parse(&{
        let mut v = with_output_ceiling(10.into());
        v["version"] = 2.into();
        v.to_string()
    })
    .is_err());
}

#[test]
fn the_output_ceiling_is_not_part_of_the_price_book_identity() {
    // Adding or changing the ceiling mid-window must never refuse a window with
    // `budget_price_book`: the identity is byte-identical.
    let plain = BudgetPolicy::parse(&base().to_string())
        .unwrap()
        .price_book_id();
    for ceiling in [1u64, 4096, 100_000_000] {
        let pinned = BudgetPolicy::parse(&with_output_ceiling(ceiling.into()).to_string())
            .unwrap()
            .price_book_id();
        assert_eq!(pinned, plain);
    }
}
