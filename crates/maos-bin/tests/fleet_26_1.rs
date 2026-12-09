#![forbid(unsafe_code)]
#![cfg(feature = "network")]

//! Story 26.1 — the `--parallel` fan-out's scheduling contract, driven through the
//! production epic parser and `maos_bin::fleet` (the pieces `maos run --epic --parallel N`
//! composes). Real Workers are exercised end to end in `maos-journey-test`'s
//! `journey_fleet`; here no Worker exists, so every vector runs everywhere.
//!
//! Plants (one site each; NOT applied here — run against a green baseline, restore by hash):
//! * **P1 (AC1)** `fleet.rs`, `next_ready`: `self.running >= self.slots` → `self.running >= 1`.
//!   Red: `bounded_by_slots_and_serial_at_one`.
//! * **P2 (AC2)** `fleet.rs`, `next_ready`: `.find(|&index| {` → `.skip(1).find(|&index| {`.
//!   Red: `fifty_roots_are_each_admitted_and_committed_exactly_once`.
//! * **P3 (AC3)** `fleet.rs`, `required_prior`: `priors.get(ordinal - 1).and_then(Option::as_ref)` →
//!   `priors.iter().rev().find_map(Option::as_ref)`. Red: `a_dependent_carries_its_predecessors_prior_not_the_last_to_finish`.
//! * **P4 (fail closed)** `fleet.rs`, `required_prior`: the `None => Err(format!(` arm →
//!   `None => return Ok(None),`. Red: `a_failed_predecessor_never_releases_its_dependent`.

use maos_bin::fleet::{required_prior, validate_layout, Fleet};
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
