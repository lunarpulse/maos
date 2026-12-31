#![cfg(all(target_os = "linux", feature = "network"))]
#![forbid(unsafe_code)]

//! Story 38.4 — a request under a halt or a required approval waits, is decided again when that resolves, and
//! otherwise is refused with nothing sent.

#[path = "support/foreign_gate_38.rs"]
mod rig;

use std::sync::atomic::Ordering;
use std::time::Duration;

use maos_domain::approval_hold::{ApprovalVerdict, PendingApproval};
use maos_domain::halt::HaltState;
use rig::{halt_id, until, Case, Rig, MARKER};

const LONG: Duration = Duration::from_secs(4);

fn outcomes(rig: &Rig) -> Vec<String> {
    rig.rows()
        .iter()
        .map(|(intent, row)| {
            let state = intent.rsplit(':').next().unwrap();
            match row["decision"].as_str() {
                Some(decision) => format!("{state}:{decision}"),
                None => state.to_owned(),
            }
        })
        .collect()
}

fn waiting(rig: &Rig) -> PendingApproval {
    let approvals = rig.approvals.as_ref().unwrap();
    until(|| approvals.pending().unwrap().pop())
}

fn decide(rig: &Rig, id: &str, verdict: ApprovalVerdict) {
    rig.approvals
        .as_ref()
        .unwrap()
        .decide(id, verdict, "operator", "review")
        .unwrap();
}

#[test]
fn a_halt_holds_the_request_and_its_resolution_sends_it_once() {
    let rig = Rig::new(&Case {
        halted: true,
        hold: LONG,
        ..Case::default()
    });
    let reply = rig.post("");
    until(|| (!rig.rows().is_empty()).then_some(()));
    std::thread::sleep(Duration::from_millis(150));
    assert!(!reply.is_finished(), "the connection stays open");
    assert_eq!(rig.arrived(), 0);

    rig.halts.resolve(&halt_id(), HaltState::Resumed).unwrap();
    let reply = reply.join().unwrap();
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    assert_eq!(rig.arrived(), 1);
    assert_eq!(
        outcomes(&rig),
        [
            "decided:held",
            "decided:resolved",
            "decided:allow",
            "dispatched",
            "settled"
        ]
    );
    let rows = rig.rows();
    assert_eq!(rows[0].1["operation_id"], rows[1].1["operation_id"]);
    assert_ne!(
        rows[0].1["operation_id"], rows[2].1["operation_id"],
        "the request is decided again under a new id"
    );
    rig.stop();
}

#[test]
fn an_approval_releases_exactly_the_request_it_was_asked_for() {
    let rig = Rig::new(&Case {
        approval: true,
        hold: LONG,
        ..Case::default()
    });
    let first = rig.post("a");
    let asked = waiting(&rig);
    assert!(asked.approval_class.contains(":foreign:"), "{asked:?}");
    assert!(!asked.approval_class.contains(MARKER), "{asked:?}");
    assert_eq!(rig.arrived(), 0);
    decide(&rig, &asked.id, ApprovalVerdict::Approve);
    let reply = first.join().unwrap();
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    assert_eq!(rig.arrived(), 1);

    // Another body, and the same request again: each needs an approval of its own, and the spent one releases
    // neither.
    for body in ["b", "a"] {
        let held = rig.post(body);
        let next = waiting(&rig);
        assert_ne!(next.id, asked.id);
        assert_ne!(next.approval_class, asked.approval_class);
        assert_eq!(
            next.approval_class.rsplit(':').next() == asked.approval_class.rsplit(':').next(),
            body == "a",
            "the label ends in the content digest"
        );
        std::thread::sleep(Duration::from_millis(150));
        assert!(!held.is_finished(), "{body} was released");
        assert_eq!(rig.arrived(), 1);
        decide(&rig, &next.id, ApprovalVerdict::Deny);
        let reply = held.join().unwrap();
        assert!(reply.ends_with("foreign_approval_denied"), "{reply}");
    }
    assert_eq!(rig.arrived(), 1);
    rig.stop();
}

#[test]
fn a_hold_ends_in_a_refusal_that_sends_nothing() {
    // Nobody answers, and a halt that does not lift.
    for (case, code) in [
        (
            Case {
                approval: true,
                ..Case::default()
            },
            "foreign_approval_expired",
        ),
        (
            Case {
                halted: true,
                ..Case::default()
            },
            "foreign_halt_hold_expired",
        ),
    ] {
        let rig = Rig::new(&case);
        let reply = rig.post("").join().unwrap();
        assert!(reply.ends_with(code), "{reply}");
        assert_eq!(rig.arrived(), 0);
        assert_eq!(
            outcomes(&rig),
            ["decided:held", "decided:expired", "refused"]
        );
        rig.stop();
    }

    // The turn ends, or the run stops, while the request waits; an approval that comes later releases nothing.
    for (stop_run, code) in [
        (false, "foreign_hold_invalidated"),
        (true, "foreign_run_not_live"),
    ] {
        let rig = Rig::new(&Case {
            approval: true,
            hold: LONG,
            ..Case::default()
        });
        let reply = rig.post("");
        let asked = waiting(&rig);
        if stop_run {
            rig.live.store(false, Ordering::Release);
        } else {
            rig.turn.fetch_add(1, Ordering::AcqRel);
        }
        let reply = reply.join().unwrap();
        assert!(reply.ends_with(code), "{reply}");
        decide(&rig, &asked.id, ApprovalVerdict::Approve);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(rig.arrived(), 0);
        rig.stop();
    }
}

/// The next request over the bound is refused at once, with what it would have been held for.
#[test]
fn a_run_holds_only_so_many_requests_at_once() {
    let rig = Rig::new(&Case {
        halted: true,
        hold: LONG,
        ..Case::default()
    });
    let held: Vec<_> = (0..maos_bin::foreign::operation_gate::MAX_HELD)
        .map(|n| rig.post(&n.to_string()))
        .collect();
    until(|| (rig.rows().len() == held.len()).then_some(()));
    let over = rig.post("over").join().unwrap();
    assert!(over.ends_with("foreign_halt_active"), "{over}");
    rig.halts.resolve(&halt_id(), HaltState::Resumed).unwrap();
    for reply in held {
        let reply = reply.join().unwrap();
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    }
    rig.stop();
}

#[test]
fn stopping_the_proxy_does_not_wait_out_a_hold() {
    let rig = Rig::new(&Case {
        halted: true,
        hold: Duration::from_secs(60),
        ..Case::default()
    });
    let reply = rig.post("");
    until(|| (!rig.rows().is_empty()).then_some(()));
    let started = std::time::Instant::now();
    rig.stop();
    assert!(started.elapsed() < Duration::from_secs(5));
    let reply = reply.join().unwrap();
    assert!(!reply.starts_with("HTTP/1.1 200"), "{reply}");
}

/// A prompt left by a request that gave up releases nothing later, even the same request again.
#[test]
fn an_approval_that_arrives_late_releases_no_later_request() {
    let rig = Rig::new(&Case {
        approval: true,
        ..Case::default()
    });
    let reply = rig.post("x");
    let asked = waiting(&rig);
    let reply = reply.join().unwrap();
    assert!(reply.ends_with("foreign_approval_expired"), "{reply}");
    decide(&rig, &asked.id, ApprovalVerdict::Approve);
    let again = rig.post("x").join().unwrap();
    assert!(again.ends_with("foreign_approval_expired"), "{again}");
    assert_eq!(rig.arrived(), 0);
    rig.stop();
}
