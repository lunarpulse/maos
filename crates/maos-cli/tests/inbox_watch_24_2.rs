//! Story 24.2 — the inbox renderer's strictness and the watch loop's cadence, with a controlled
//! tick and a request counter (no real time, no network).

use std::process::ExitCode;

use maos_cli::door_client::{DoorError, Response};
use maos_cli::inbox::{error_diagnostic, refusal_diagnostic, render, watch_loop};
use serde_json::json;

fn snapshot(
    items: serde_json::Value,
    sources: serde_json::Value,
    complete: bool,
) -> serde_json::Value {
    let count = items.as_array().map_or(0, Vec::len);
    json!({"complete": complete, "count": count, "sources": sources, "items": items})
}

fn ok_sources() -> serde_json::Value {
    json!({"halt":"ok","skill":"ok","repin":"ok","approval":"ok","budget":"ok"})
}

#[test]
fn a_well_formed_snapshot_renders_as_data() {
    let items = json!([{"class":"halt","selector":{"halt":"h1","spirit":"s"},
                        "verbs":[{"verb":"resolve","args":["resolution"]}]}]);
    let (text, complete) = render(&snapshot(items, ok_sources(), true)).unwrap();
    assert!(complete);
    assert!(text.starts_with(
        "inbox: 1 item(s); sources: halt=ok skill=ok repin=ok approval=ok budget=ok\n"
    ));
    assert!(
        text.contains("halt\thalt=h1 spirit=s\tresolve(resolution)\n"),
        "{text:?}"
    );
}

#[test]
fn malformed_unknown_class_and_inconsistent_snapshots_are_errors_never_empty_success() {
    let bad = [
        json!(null),
        json!({"complete":true,"count":0,"sources":ok_sources()}),
        snapshot(
            json!([{"class":"mystery","selector":{},"verbs":[]}]),
            ok_sources(),
            true,
        ),
        json!({"complete":true,"count":3,"sources":ok_sources(),"items":[]}),
        // `complete` contradicts the sources.
        snapshot(
            json!([]),
            json!({"halt":"unavailable:x","skill":"ok","repin":"ok","approval":"ok","budget":"ok"}),
            true,
        ),
        // A source is missing.
        snapshot(json!([]), json!({"halt":"ok"}), true),
        snapshot(
            json!([{"class":"halt","selector":{"halt":7},"verbs":[]}]),
            ok_sources(),
            true,
        ),
    ];
    for body in bad {
        assert!(render(&body).is_err(), "{body}");
    }
    // An incomplete snapshot is rendered and reported incomplete.
    let sources = json!({"halt":"ok","skill":"ok","repin":"unavailable:not_installed","approval":"ok","budget":"ok"});
    let (text, complete) = render(&snapshot(json!([]), sources, false)).unwrap();
    assert!(!complete && text.contains("repin=unavailable:not_installed"));
}

#[test]
fn the_watch_loop_polls_then_waits_one_interval_per_completed_attempt_and_stops_on_a_refusal() {
    let mut events: Vec<&str> = Vec::new();
    let mut polls = 0;
    let code = {
        let events = std::cell::RefCell::new(&mut events);
        watch_loop(
            || {
                events.borrow_mut().push("poll");
                polls += 1;
                (polls == 3).then(|| ExitCode::from(77))
            },
            || events.borrow_mut().push("wait"),
        )
    };
    assert_eq!(format!("{code:?}"), format!("{:?}", ExitCode::from(77)));
    // Strictly alternating, never two polls without a wait between (no overlap, no replay).
    assert_eq!(events, ["poll", "wait", "poll", "wait", "poll"]);
}

fn one(class: &str, selector: serde_json::Value, verbs: serde_json::Value) -> serde_json::Value {
    snapshot(
        json!([{"class":class,"selector":selector,"verbs":verbs}]),
        ok_sources(),
        true,
    )
}

/// 24.2 round 1 (1) — the CLI validates the exact per-class schema before printing anything: free
/// text in a source state, selector key/value, verb or argument, a verb the class does not have
/// (`resolve` on a budget row) and a malformed number are the incomplete-snapshot error.
///
/// **Plant P7:** `inbox.rs`, `source_state`: `text == "ok" || …` → `true`.
#[test]
fn a_snapshot_with_free_text_or_the_wrong_verb_for_its_class_is_never_rendered() {
    let resolve = json!([{"verb":"resolve","args":["resolution"]}]);
    let budget = json!({"halt":"bh-1","spirit":"s","version":"3"});
    let bad = [
        // Free text / control bytes in a source state.
        snapshot(
            json!([]),
            json!({"halt":"unavailable:\u{1b}[31mpwned","skill":"ok","repin":"ok","approval":"ok","budget":"ok"}),
            false,
        ),
        snapshot(
            json!([]),
            json!({"halt":"ok","skill":"ok","repin":"unavailable:run rm -rf","approval":"ok","budget":"ok"}),
            false,
        ),
        // Control byte / free text in a selector value.
        one(
            "halt",
            json!({"halt":"h\u{1b}[31m1","spirit":"s"}),
            resolve.clone(),
        ),
        one(
            "halt",
            json!({"halt":"two words","spirit":"s"}),
            resolve.clone(),
        ),
        // An unknown or missing selector key.
        one(
            "halt",
            json!({"halt":"h","spirit":"s","extra":"x"}),
            resolve.clone(),
        ),
        one("halt", json!({"halt":"h","pirit":"s"}), resolve.clone()),
        // `resolve` on a budget row (the only budget verb is override).
        one("budget", budget.clone(), resolve.clone()),
        // Non-decimal number selectors.
        one(
            "budget",
            json!({"halt":"bh-1","spirit":"s","version":"03"}),
            json!([{"verb":"override","args":["limit","expected_version","intent"]}]),
        ),
        // Free-text verb name and argument name; wrong argument list.
        one(
            "skill",
            json!({"entry":"abc"}),
            json!([{"verb":"approve\u{1b}","args":[]}]),
        ),
        one(
            "skill",
            json!({"entry":"abc"}),
            json!([{"verb":"approve","args":["free text"]}]),
        ),
        one(
            "halt",
            json!({"halt":"h","spirit":"s"}),
            json!([{"verb":"resolve","args":["resolution","extra"]}]),
        ),
        // No verb at all / duplicate verb / unknown extra member.
        one("skill", json!({"entry":"abc"}), json!([])),
        one(
            "skill",
            json!({"entry":"abc"}),
            json!([{"verb":"approve","args":[]},{"verb":"approve","args":[]}]),
        ),
        one(
            "skill",
            json!({"entry":"abc"}),
            json!([{"verb":"approve","args":[],"note":"x"}]),
        ),
    ];
    for body in bad {
        assert!(render(&body).is_err(), "{body}");
    }
    // The exact budget form is accepted.
    let good = one(
        "budget",
        budget,
        json!([{"verb":"override","args":["limit","expected_version","intent"]}]),
    );
    assert!(render(&good).is_ok());
}

/// 24.2 round 1 (2) — a refusal prints only a fixed diagnostic plus the numeric status: the
/// daemon's `detail` (or a malformed HTTP version) never reaches the terminal; exit codes keep
/// the door table.
///
/// **Plant P8:** `inbox.rs`, `refusal_diagnostic`: the `_ => (1, …)` arm appends the `detail`.
#[test]
fn a_refusal_or_unresponsive_door_prints_only_fixed_text_and_the_status() {
    let secret = "SECRET-DETAIL \u{1b}[31m";
    let reply = |status: u16, error: &str| Response {
        status,
        body: serde_json::to_vec(&json!({"error": error, "detail": secret})).unwrap(),
        operator: None,
    };
    for (status, error, code) in [
        (404, "not_found", 1),
        (401, "unauthorized", 77),
        (403, "operator_forbidden", 77),
        (403, "other", 1),
        (500, "operator_audit_failed", 74),
        (503, "busy", 75),
    ] {
        let (got, text) = refusal_diagnostic("inbox", &reply(status, error));
        assert_eq!(got, code, "{status} {error}");
        assert!(
            !text.contains("SECRET") && !text.contains('\u{1b}'),
            "{text}"
        );
        assert!(text.contains(&format!("HTTP {status}")), "{text}");
    }
    let (code, text) = error_diagnostic(
        "inbox",
        &DoorError::Unresponsive("HTTP/9.\u{1b}[31mSECRET".into()),
    )
    .expect("fixed diagnostic");
    assert_eq!(code, 69);
    assert!(
        !text.contains("SECRET") && !text.contains('\u{1b}'),
        "{text}"
    );
}
