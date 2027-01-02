#![cfg(all(target_os = "linux", feature = "network"))]
#![forbid(unsafe_code)]

//! Story 38.3 — the Host's gate behind a real foreign proxy decides every request and records what became of it.

#[path = "support/foreign_gate_38.rs"]
mod rig;

use rig::{until, Case, Rig, MARKER};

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

/// Story 38.9 — at a stop, what had left and not ended is `ambiguous`: not retried, and never reported as taken
/// back, whatever the proxy says of the broken connection afterwards.
#[test]
fn an_operation_that_left_and_has_not_ended_is_ambiguous_at_a_stop() {
    let rig = Rig::new(&Case {
        silent: true,
        ..Case::default()
    });
    let reply = rig.post("");
    let by = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while rig.arrived() == 0 {
        assert!(std::time::Instant::now() < by, "nothing arrived");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    rig.live.store(false, std::sync::atomic::Ordering::Release);
    assert!(rig.gate.abandon());
    assert!(rig.gate.abandon());
    let states = |rows: Vec<(String, serde_json::Value)>| -> Vec<String> {
        rows.into_iter()
            .map(|(intent, _)| intent.rsplit(':').next().unwrap().to_owned())
            .collect()
    };
    assert_eq!(states(rig.rows()), ["decided", "dispatched", "ambiguous"]);
    assert_eq!(rig.arrived(), 1);
    rig.stop();
    let _ = reply.join();
}

/// An outcome row the log refuses is not lost: the operation stays open until a later call can record it, and nothing
/// is sent again for it.
#[test]
fn an_outcome_the_log_refused_is_recorded_by_a_later_call() {
    let rig = Rig::new(&Case {
        silent: true,
        ..Case::default()
    });
    let reply = rig.post("");
    until(|| (rig.arrived() == 1).then_some(()));
    rig.live.store(false, std::sync::atomic::Ordering::Release);
    rig.refuse_rows(true);
    assert!(!rig.gate.abandon());
    rig.refuse_rows(false);
    assert!(rig.gate.abandon());
    let states: Vec<String> = rig
        .rows()
        .into_iter()
        .map(|(intent, _)| intent.rsplit(':').next().unwrap().to_owned())
        .collect();
    assert_eq!(states, ["decided", "dispatched", "ambiguous"]);
    assert_eq!(rig.arrived(), 1);
    rig.stop();
    let _ = reply.join();
}

/// An agent that makes requests it may not make fills the log up to a bound, which one terminal row names, and its run
/// is over.
#[test]
fn refusals_before_any_decision_are_bounded_and_end_the_run() {
    use maos_bin::foreign::operation_gate::MAX_REFUSALS;
    let rig = Rig::new(&Case::default());
    for _ in 0..MAX_REFUSALS + 40 {
        assert!(rig.unauthenticated().starts_with("HTTP/1.1 403"));
    }
    let codes: Vec<String> = rig
        .rows()
        .into_iter()
        .map(|(_, row)| row["code"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(codes.len(), MAX_REFUSALS as usize + 1);
    assert!(codes[..codes.len() - 1]
        .iter()
        .all(|code| code == "foreign_unauthorized"));
    assert_eq!(codes.last().unwrap(), "foreign_refusals_exhausted");
    assert!(
        !rig.live.load(std::sync::atomic::Ordering::Acquire),
        "the run is over"
    );
    rig.stop();
}

/// A stop that finds a request still held leaves its record whole: the refusal names the operation that was decided.
#[test]
fn a_held_request_keeps_its_identity_through_a_stop() {
    let rig = Rig::new(&Case {
        halted: true,
        hold: std::time::Duration::from_secs(60),
        ..Case::default()
    });
    let reply = rig.post("");
    until(|| (!rig.rows().is_empty()).then_some(()));
    assert!(rig.gate.abandon());
    rig.live.store(false, std::sync::atomic::Ordering::Release);
    assert!(!reply.join().unwrap().starts_with("HTTP/1.1 200"));
    let rows = rig.rows();
    let last = &rows.last().unwrap();
    assert!(last.0.ends_with(":refused"), "{rows:?}");
    assert_eq!(
        last.1["operation_id"], rows[0].1["operation_id"],
        "{rows:?}"
    );
    assert!(last.1["operation_id"].is_string(), "{rows:?}");
    rig.stop();
}

/// A stop that arrives while the departure is being recorded: the request did not leave, and its last row is the refusal
/// that names it, not a guess.
#[test]
fn a_request_stopped_as_its_departure_is_recorded_is_refused_not_ambiguous() {
    use maos_bin::egress::worker_outbound_over;
    use maos_domain::outbound::OutboundPolicy;
    use maos_domain::outbound_declaration::{Declarations, Scheme};
    use maos_egress::{Operation, OperationGate};
    let rig = Rig::new(&Case::default());
    let addresses = worker_outbound_over(
        OutboundPolicy::strict().allow_loopback_http(),
        &Declarations::parse(&format!("worker_egress=http://{}", rig.destination)).unwrap(),
    )
    .vet(Scheme::Http, &rig.destination.host, rig.destination.port)
    .unwrap();
    let stopping = std::sync::atomic::AtomicBool::new(false);
    let operation = Operation {
        method: "GET",
        destination: &rig.destination,
        scheme: "http",
        addresses: &addresses,
        head: b"GET /x HTTP/1.1\r\n",
        credentialed: false,
        body: b"",
        path_len: 2,
        stopping: &stopping,
    };
    let arrival = rig.gate.arrival();
    let permit = rig.gate.decide(&operation, arrival).expect("decided");
    rig.slow_departures();
    std::thread::scope(|scope| {
        let dispatched = scope.spawn(|| rig.gate.dispatch(&permit));
        std::thread::sleep(std::time::Duration::from_millis(50));
        rig.live.store(false, std::sync::atomic::Ordering::Release);
        assert_eq!(dispatched.join().unwrap(), Err("foreign_run_not_live"));
    });
    // The stop looks at what is open before the proxy has recorded the refusal.
    assert!(rig.gate.abandon());
    rig.gate
        .refused(Some(permit.seq()), arrival, "foreign_run_not_live", 403)
        .unwrap();
    let rows = rig.rows();
    let states: Vec<&str> = rows
        .iter()
        .map(|(intent, _)| intent.rsplit(':').next().unwrap())
        .collect();
    assert_eq!(states, ["decided", "dispatched", "refused"]);
    assert_eq!(rows[2].1["operation_id"], rows[0].1["operation_id"]);
    rig.stop();
}

/// A request that was decided and never left costs the agent as little as one refused before: it counts too.
#[test]
fn decided_requests_that_are_never_sent_are_bounded_and_end_the_run() {
    use maos_bin::foreign::operation_gate::MAX_REFUSALS;
    let rig = Rig::new(&Case {
        closed: true,
        ..Case::default()
    });
    for _ in 0..MAX_REFUSALS {
        assert!(rig.post("").join().unwrap().starts_with("HTTP/1.1 502"));
    }
    let live = || rig.live.load(std::sync::atomic::Ordering::Acquire);
    assert!(live(), "the bound is not passed");
    let _ = rig.post("").join().unwrap();
    assert!(!live(), "the run is over");
    let rows = rig.rows();
    // Three rows for each, and the one that says why the run is over.
    assert_eq!(rows.len(), 3 * (MAX_REFUSALS as usize + 1) + 1);
    let last = &rows.last().unwrap().1;
    assert_eq!(last["code"], "foreign_refusals_exhausted");
    let _ = rig.post("").join().unwrap();
    let after = rig.rows().len() - rows.len();
    assert!(
        after <= 1,
        "a run that is over adds {after} rows for one request"
    );
    rig.stop();
}

/// What is refused late, of a turn that is over, takes nothing from the turn that runs.
#[test]
fn a_late_refusal_is_not_charged_to_the_turn_that_runs() {
    use maos_bin::foreign::operation_gate::MAX_REFUSALS;
    use maos_egress::OperationGate;
    use std::sync::atomic::Ordering;
    let rig = Rig::new(&Case::default());
    let refuse = |arrival| {
        rig.gate
            .refused(None, arrival, "foreign_unauthorized", 403)
            .unwrap();
    };
    let old = rig.gate.arrival();
    rig.turn.fetch_add(1, Ordering::AcqRel);
    let new = rig.gate.arrival();
    for _ in 0..MAX_REFUSALS - 1 {
        refuse(new);
    }
    // Were these charged to the running turn, or did they start its count anew, the two lines below would differ.
    for _ in 0..3 {
        refuse(old);
    }
    refuse(new);
    assert!(rig.live.load(Ordering::Acquire), "the bound is not passed");
    refuse(new);
    assert!(!rig.live.load(Ordering::Acquire), "the run is over");
    rig.stop();
}
