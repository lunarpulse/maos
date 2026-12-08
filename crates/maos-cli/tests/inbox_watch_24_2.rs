//! Story 24.2 — the inbox renderer's strictness and the watch loop's cadence, with a controlled
//! tick and a request counter (no real time, no network).

use std::process::ExitCode;

use maos_cli::inbox::{render, watch_loop};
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
fn a_well_formed_snapshot_renders_as_data_with_control_characters_defanged() {
    let items = json!([{"class":"halt","selector":{"halt":"h\u{1b}[31m1","spirit":"s"},
                        "verbs":[{"verb":"resolve","args":["resolution"]}]}]);
    let (text, complete) = render(&snapshot(items, ok_sources(), true)).unwrap();
    assert!(complete);
    assert!(text.starts_with(
        "inbox: 1 item(s); sources: halt=ok skill=ok repin=ok approval=ok budget=ok\n"
    ));
    assert!(
        text.contains("halt\thalt=h?[31m1 spirit=s\tresolve(resolution)\n"),
        "{text:?}"
    );
    assert!(!text.contains('\u{1b}'));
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
