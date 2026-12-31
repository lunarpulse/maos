#![cfg(all(target_os = "linux", feature = "network"))]
#![forbid(unsafe_code)]

//! Story 38.3 — the Host's gate behind a real foreign proxy decides every request and records what became of it.

#[path = "support/foreign_gate_38.rs"]
mod rig;

use rig::{Case, Rig, MARKER};

struct Ran {
    reply: String,
    arrived: usize,
    rows: Vec<(String, serde_json::Value)>,
}

fn run(case: &Case) -> Ran {
    let rig = Rig::new(case);
    let reply = rig.post("").join().unwrap();
    let ran = Ran {
        reply,
        arrived: rig.arrived(),
        rows: rig.rows(),
    };
    rig.stop();
    ran
}

fn no_row_holds_agent_text(rows: &[(String, serde_json::Value)]) {
    for (intent, fields) in rows {
        let text = format!("{intent} {fields}");
        assert!(!text.contains(MARKER), "{text}");
    }
}

#[test]
fn an_allowed_request_is_decided_dispatched_and_settled_under_one_operation_id() {
    let ran = run(&Case::default());
    assert!(ran.reply.starts_with("HTTP/1.1 200"), "{}", ran.reply);
    assert_eq!(ran.arrived, 1);
    let states: Vec<&str> = ran.rows.iter().map(|(intent, _)| intent.as_str()).collect();
    assert_eq!(
        states,
        [
            "foreign.r1.op.1:decided",
            "foreign.r1.op.1:dispatched",
            "foreign.r1.op.1:settled",
        ]
    );
    let id = ran.rows[0].1["operation_id"].as_str().unwrap().to_owned();
    assert_eq!((id.len(), id.matches('-').count()), (36, 4), "{id}");
    assert!(ran.rows.iter().all(|(_, row)| row["operation_id"] == *id));
    let decided = &ran.rows[0].1;
    assert_eq!(decided["method"], "POST");
    assert_eq!(decided["kind"], "net_http");
    assert_eq!(decided["scope_entry"], 0);
    assert_eq!(decided["body_len"], MARKER.len());
    assert!(decided["authority"]
        .as_str()
        .unwrap()
        .starts_with("127.0.0.1:"));
    no_row_holds_agent_text(&ran.rows);
}

#[test]
fn each_refusal_has_its_code_reaches_nothing_and_leaves_one_refusing_row() {
    for (case, code) in [
        (
            Case {
                live: false,
                ..Case::default()
            },
            "foreign_run_not_live",
        ),
        (
            Case {
                declared: false,
                ..Case::default()
            },
            "foreign_scope_denied",
        ),
        (
            Case {
                admitted: false,
                ..Case::default()
            },
            "foreign_policy_denied",
        ),
        (
            Case {
                approval: true,
                store: false,
                ..Case::default()
            },
            "foreign_approval_required",
        ),
    ] {
        let ran = run(&case);
        assert!(
            ran.reply.starts_with("HTTP/1.1 403") && ran.reply.ends_with(code),
            "{code}: {}",
            ran.reply
        );
        assert_eq!(ran.arrived, 0, "{code}");
        let (intent, row) = ran.rows.last().unwrap();
        assert_eq!(intent, "foreign.r1.op.1:refused", "{code}: {:?}", ran.rows);
        assert_eq!(row["code"], code);
        assert_eq!(
            ran.rows
                .iter()
                .filter(|(i, _)| i.ends_with(":refused"))
                .count(),
            1
        );
        no_row_holds_agent_text(&ran.rows);
    }
}

/// The decision is in the log before anything can leave: with no log, nothing does.
#[test]
fn an_unwritable_log_sends_nothing() {
    let ran = run(&Case {
        log_read_only: true,
        store: false,
        ..Case::default()
    });
    assert_eq!(ran.arrived, 0);
    assert!(
        ran.reply.ends_with("foreign_log_unavailable"),
        "{}",
        ran.reply
    );
    assert!(ran.rows.is_empty(), "{:?}", ran.rows);
}
