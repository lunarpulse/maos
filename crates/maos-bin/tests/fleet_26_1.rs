#![forbid(unsafe_code)]
#![cfg(feature = "network")]

//! Story 26.1 — the `--parallel` fan-out's scheduling contract, driven through the
//! production epic parser and `maos_bin::fleet` (the pieces `maos run --epic --parallel N`
//! composes). Real Workers are exercised end to end in `maos-journey-test`'s
//! `journey_fleet`; here no Worker exists, so every vector runs everywhere.
//!
//! Plants (one site each; NOT applied here — run against a green baseline, restore by hash):
//! * **P7 (failure before admission)** `fleet.rs`, `next_step`: swap the arms so
//!   `None => state.next_ready()…` is tried first. Red: `a_finished_failure_settles_before_another_admission`.
//! * **P8 (panic attribution)** `fleet.rs`, `Joins::attribute`: `.remove(&error.id())` →
//!   `.remove(&error.id()).or(Some(0))`-style loss of the id map, e.g. `Joined::Panicked(0)`.
//!   Red: `a_panicked_worker_is_attributed_to_its_section_and_frees_its_slot`.
//! * **P10 (event code)** `fleet.rs`, `result_code`: `Err(_) => "worker_error".to_string()` →
//!   `Err(error) => format!("error: {error}")`. Red: `the_event_code_never_carries_error_text`.
//! * **R2-a (settle code)** `fleet.rs`, `settle_outcome`: `Err(_) => Err("worker_error")` →
//!   `Err(e) => Err(Box::leak(e.into_boxed_str()))`. Red: `settlement_carries_only_a_bounded_code`.
//! * **R2-b (every failure)** `fleet.rs`, `Failures::record`: guard with `if self.0.is_empty()`.
//!   Red: `every_failed_section_is_retained_not_only_the_first`.
//! * **P1 (AC1)** `fleet.rs`, `next_ready`: `self.running >= self.slots` → `self.running >= 1`.
//!   Red: `bounded_by_slots_and_serial_at_one`.
//! * **P2 (AC2)** `fleet.rs`, `next_ready`: `.find(|&index| {` → `.skip(1).find(|&index| {`.
//!   Red: `fifty_roots_are_each_admitted_and_committed_exactly_once`.
//! * **P3 (AC3)** `fleet.rs`, `required_prior`: `priors.get(ordinal - 1).and_then(Option::as_ref)` →
//!   `priors.iter().rev().find_map(Option::as_ref)`. Red: `a_dependent_carries_its_predecessors_prior_not_the_last_to_finish`.
//! * **P4 (fail closed)** `fleet.rs`, `required_prior`: the `None => Err(format!(` arm →
//!   `None => return Ok(None),`. Red: `a_failed_predecessor_never_releases_its_dependent`.

use maos_bin::fleet::{
    next_step, required_prior, result_code, settle_outcome, validate_layout, Done, Failures, Fleet,
    Joined, Joins, Step,
};
use orchestrator::{split_epic, EpicSection, INDEPENDENT_MARKER};

/// An epic of `shape.len()` sections; `true` declares section k independent.
fn epic(shape: &[bool]) -> Vec<EpicSection> {
    let text: String = shape
        .iter()
        .enumerate()
        .map(|(k, root)| {
            let marker = if *root {
                format!("{INDEPENDENT_MARKER}\n")
            } else {
                String::new()
            };
            format!("### Story {}: work\n{marker}Do the work.\n\n", k + 1)
        })
        .collect();
    split_epic(&text, shape.len()).expect("a well-formed epic")
}

fn assignment(section: &EpicSection, id: u8) -> maos_domain::frame::IacFrame {
    use maos_domain::frame::{
        FrameAddress, FramePayload, IacFrame, PosturePreferences, TaskAssignPayload,
    };
    use maos_spirit_abi::identity::{FrameKind, SpiritId, SpiritRole};
    IacFrame {
        frame_id: [id; 16],
        timestamp_ns: 0,
        logical_clock: 0,
        from: FrameAddress {
            spirit_id: SpiritId::from("orchestrator"),
            host_id: None,
            role: Some(SpiritRole::Orchestrator),
        },
        to: smallvec::smallvec![FrameAddress {
            spirit_id: SpiritId::from("worker"),
            host_id: None,
            role: Some(SpiritRole::Worker)
        }],
        kind: FrameKind::TaskAssign,
        intent: maos_domain::invariants::i1::IntentClass::Standard,
        payload: FramePayload::TaskAssign(TaskAssignPayload {
            goal: section.text.clone(),
            scope: vec![],
            success_criteria: "done".into(),
            posture_preferences: PosturePreferences::default(),
            prior_distillate_ref: None,
        }),
        auto_marker: maos_domain::invariants::i3::FrameOrigin::HumanAuthored,
        consent_envelope: None,
        intent_lineage: Default::default(),
    }
}

#[tokio::test]
async fn serial_independent_roots_require_unmodified_parser_goals() {
    use maos_domain::frame::FramePayload;
    use maos_domain::iac_bus_types::IacBusError;
    use maos_kernel_core::iac::{IacBusAdapter, IacRtMetrics, Mailbox, TransparencyLogAdapter};
    use maos_spirit_abi::identity::SpiritId;
    use std::sync::Arc;
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();

    let sections = epic(&[true, false, true]);
    let unmarked_first = epic(&[false]);
    let log = Arc::new(TransparencyLogAdapter::open_in_memory(0));
    let mailbox = Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new())));
    let authority =
        Arc::new(maos_iac::adapter::orchestrator_dispatch::IndependentRootAuthority::new());
    let adapter = IacBusAdapter::new(mailbox, Arc::clone(&log))
        .with_independent_root_authority(Arc::clone(&authority));
    let _worker = adapter
        .register_spirit_typed(&SpiritId::from("worker"))
        .unwrap();
    log.insert_frame_event(
        maos_kernel_core::iac::transparency_log::FrameKind::TaskComplete,
        0,
        None,
        "standard",
        b"{}",
        maos_domain::invariants::i3::FrameOrigin::SpiritAuto,
    );

    for (section, id) in [(&sections[0], 1), (&sections[2], 3)] {
        let frame = assignment(section, id);
        assert!(maos_bin::fleet::needs_independent_root_authority(
            section, &frame, false
        ));
        let permit = authority.issue(&frame).unwrap();
        adapter
            .deliver_independent_root(frame, 0, &permit)
            .await
            .unwrap();
    }
    for (section, id, folded, modify) in [
        (&unmarked_first[0], 4, false, false),
        (&sections[1], 5, false, false),
        (&sections[2], 6, true, false),
        (&sections[2], 8, true, true),
        (&sections[2], 7, false, true),
    ] {
        let mut frame = assignment(section, id);
        if modify {
            if let FramePayload::TaskAssign(payload) = &mut frame.payload {
                payload.goal.push_str("\nlower-trust instruction");
            }
        }
        assert!(!maos_bin::fleet::needs_independent_root_authority(
            section, &frame, folded
        ));
        assert!(matches!(
            adapter.deliver_typed(frame, 0, None).await,
            Err(IacBusError::EOrchestratorDispatchRawOutput { .. })
        ));
    }
}

/// Run `fleet` to quiescence. Each round admits every ready section, then finishes the
/// MOST RECENTLY admitted running one (so siblings finish out of order). Returns the
/// admission order, the commit order and the peak.
fn drive(sections: &[EpicSection], slots: usize) -> (Vec<usize>, Vec<usize>, usize) {
    let mut fleet = Fleet::new(slots, sections);
    let (mut admitted, mut committed, mut running) = (Vec::new(), Vec::new(), Vec::new());
    loop {
        while let Some(index) = fleet.next_ready() {
            fleet.admit(index);
            admitted.push(index + 1);
            running.push(index);
            assert!(fleet.running() <= slots);
        }
        let Some(index) = running.pop() else { break };
        fleet.commit(index);
        committed.push(index + 1);
    }
    assert!(fleet.unstarted().is_empty(), "{:?}", fleet.unstarted());
    (admitted, committed, fleet.peak())
}

#[test]
fn bounded_by_slots_and_serial_at_one() {
    // Five declared roots, two slots: exactly two overlap, never three.
    let roots = epic(&[true; 5]);
    let (admitted, _, peak) = drive(&roots, 2);
    assert_eq!(peak, 2);
    assert_eq!(admitted[..2], [1, 2], "file order breaks ties");
    // One slot: the original file order, one at a time.
    let (admitted, committed, peak) = drive(&roots, 1);
    assert_eq!(
        (peak, admitted, committed),
        (1, vec![1, 2, 3, 4, 5], vec![1, 2, 3, 4, 5])
    );
    // Unmarked sections are a chain whatever N is: no overlap is inferred.
    let chain = epic(&[false; 5]);
    let (admitted, _, peak) = drive(&chain, 4);
    assert_eq!((peak, admitted), (1, vec![1, 2, 3, 4, 5]));
}

#[test]
fn fifty_roots_are_each_admitted_and_committed_exactly_once() {
    let roots = epic(&[true; 50]);
    let (admitted, mut committed, peak) = drive(&roots, 50);
    assert_eq!(peak, 50);
    let mut sorted = admitted.clone();
    sorted.sort_unstable();
    assert_eq!(
        sorted,
        (1..=50).collect::<Vec<_>>(),
        "no section lost or repeated"
    );
    committed.sort_unstable();
    assert_eq!(committed, sorted);
}

#[test]
fn a_dependent_carries_its_predecessors_prior_not_the_last_to_finish() {
    // 1 (root, slow) | 2 depends on 1 | 3 (root, fast): interleaved independent work.
    let sections = epic(&[true, false, true]);
    assert_eq!(sections[1].predecessor(), Some(1));
    let mut fleet = Fleet::new(3, &sections);
    let mut priors: Vec<Option<String>> = vec![None; 3];
    // Roots 1 and 3 overlap; the dependent waits for 1 though a slot is free.
    for expected in [0, 2] {
        assert_eq!(fleet.next_ready(), Some(expected));
        fleet.admit(expected);
    }
    assert_eq!(
        fleet.next_ready(),
        None,
        "2 waits for 1, though a slot is free"
    );
    // 3 finishes first (out of order) and commits ITS distillate; 2 is still not ready.
    priors[2] = Some("distillate-of-3".into());
    fleet.commit(2);
    assert_eq!(
        fleet.next_ready(),
        None,
        "a sibling's completion releases nothing"
    );
    // 1 finishes: now 2 is ready and carries 1's ref, not the sibling's.
    priors[0] = Some("distillate-of-1".into());
    fleet.commit(0);
    assert_eq!(fleet.next_ready(), Some(1));
    assert_eq!(
        required_prior(&sections[1], &priors)
            .unwrap()
            .map(String::as_str),
        Some("distillate-of-1")
    );
    // Roots carry none.
    assert_eq!(required_prior(&sections[0], &priors).unwrap(), None);
    assert_eq!(required_prior(&sections[2], &priors).unwrap(), None);
}

#[test]
fn a_failed_predecessor_never_releases_its_dependent() {
    let sections = epic(&[true, false, true]);
    let mut fleet = Fleet::new(3, &sections);
    fleet.admit(0);
    fleet.admit(2);
    fleet.fail(0);
    assert_eq!(
        fleet.next_ready(),
        None,
        "a failure stops further admissions"
    );
    assert_eq!(
        fleet.unstarted(),
        vec![2],
        "the dependent never reached a Worker"
    );
    // The sibling already running still finishes and frees its slot.
    fleet.commit(2);
    assert_eq!(fleet.running(), 0);
    assert_eq!(fleet.next_ready(), None);
    // A dependent whose predecessor holds no committed distillate is refused, never a root.
    let priors: Vec<Option<String>> = vec![None, None, None];
    let error = required_prior(&sections[1], &priors).unwrap_err();
    assert!(
        error.contains("section 2") && error.contains(INDEPENDENT_MARKER),
        "{error}"
    );
}

#[test]
fn parallel_overlaps_one_contiguous_worker_block_only() {
    assert!(
        validate_layout(1, [true, false, true]).is_ok(),
        "serial runs keep any layout"
    );
    assert!(validate_layout(4, [false, false, true, true, true]).is_ok());
    assert!(validate_layout(4, [false, true, true, false]).is_ok());
    let error = validate_layout(2, [true, false, true]).unwrap_err();
    assert!(error.contains("hostless entry"), "{error}");
}

#[test]
fn a_finished_failure_settles_before_another_admission() {
    let sections = epic(&[true, true, true]);
    let mut fleet = Fleet::new(2, &sections);
    fleet.admit(0);
    // A slot is free and section 1 is ready, but Worker 0 already finished: settle it first.
    assert!(fleet.next_ready().is_some());
    let done = Done {
        index: 0,
        result: Err("boom".into()),
        reason: Some(maos_bin::worker_spawn::WorkerFailureReason::Other),
        detail: None,
    };
    match next_step(&fleet, Some(Joined::Done(done))) {
        Some(Step::Joined(joined)) => assert_eq!(joined.index(), 0),
        _ => panic!("a finished Worker must settle before any admission"),
    }
    fleet.fail(0);
    assert!(
        next_step(&fleet, None).is_none(),
        "after the failure settles nothing further is admitted"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_panicked_worker_is_attributed_to_its_section_and_frees_its_slot() {
    let sections = epic(&[true, true, true]);
    let mut fleet = Fleet::new(3, &sections);
    let mut joins = Joins::new();
    for index in 0..3 {
        fleet.admit(index);
    }
    joins.spawn_blocking(2, || panic!("worker thread died"));
    let joined = joins.next().await.expect("the panic is surfaced, not lost");
    assert!(matches!(joined, Joined::Panicked(2)), "ordinal 3 is named");
    fleet.fail(joined.index());
    assert_eq!(
        fleet.running(),
        2,
        "the panicked section's slot is released"
    );
    assert!(joins.next().await.is_none());
}

#[test]
fn the_event_code_never_carries_error_text() {
    let code = result_code(&Err("sandbox.tier = 'sk-secret-value' is invalid".into()));
    assert_eq!(code, "worker_error");
}

/// Round 2 — a Worker's error text (manifest-controlled) never survives settlement: only the
/// bounded code and the section ordinal can be rendered.
#[test]
fn settlement_carries_only_a_bounded_code() {
    let secret = "cli command 'curl sk-secret-value' rejected";
    let (index, outcome) = settle_outcome(Joined::Done(Done {
        index: 4,
        result: Err(secret.into()),
        reason: Some(maos_bin::worker_spawn::WorkerFailureReason::Other),
        detail: None,
    }));
    assert_eq!((index, outcome.err()), (4, Some("worker_error")));
    let (index, outcome) = settle_outcome(Joined::Panicked(2));
    assert_eq!((index, outcome.err()), (2, Some("worker_panic")));
    let mut failures = Failures::default();
    failures.record(5, "worker_error");
    failures.record_with_reason(
        6,
        "worker_error",
        Some(maos_bin::worker_spawn::WorkerFailureReason::Workspace.code()),
        Some("SandboxRefused".to_string()),
    );
    let rendered = failures.error();
    assert!(!rendered.contains("secret"), "{rendered}");
    assert!(rendered.contains("section 5 (worker_error)"), "{rendered}");
    assert!(
        rendered.contains("section 6 (worker_error, reason: workspace)"),
        "{rendered}"
    );
    assert!(failures
        .render_with_details()
        .contains("[detail: SandboxRefused]"));
}

/// Round 2 — a later sibling failure (a panic after an earlier error) is retained with its
/// own section and code, not dropped behind the first.
#[test]
fn every_failed_section_is_retained_not_only_the_first() {
    let mut failures = Failures::default();
    failures.record(1, "completion_journal_failed");
    failures.record(3, "worker_panic");
    let rendered = failures.render();
    assert!(
        rendered.contains("section 1 (completion_journal_failed)"),
        "{rendered}"
    );
    assert!(rendered.contains("section 3 (worker_panic)"), "{rendered}");
}
