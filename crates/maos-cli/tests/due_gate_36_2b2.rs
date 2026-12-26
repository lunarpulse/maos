//! The Host loop's guard on the wall clock (review of 36.2-B2, finding 4): a segment is admitted to
//! expiry only when it was due on two checks at least an hour apart by a monotonic clock. The clock
//! is injected, so the test waits for nothing.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use maos_cli::audit_rotation::{DueGate, DUE_GATE_MIN_GAP};

fn gate() -> (DueGate, Arc<AtomicU64>) {
    let base = Instant::now();
    let elapsed = Arc::new(AtomicU64::new(0));
    let seen = elapsed.clone();
    let gate = DueGate::with_clock(
        Box::new(move || base + Duration::from_secs(seen.load(Ordering::SeqCst))),
        DUE_GATE_MIN_GAP,
    );
    (gate, elapsed)
}

#[test]
fn a_segment_is_admitted_on_the_second_check_an_hour_after_the_first_and_not_before() {
    let (gate, clock) = gate();
    assert!(
        gate.admit(&[1, 2]).is_empty(),
        "the first sighting admits nothing"
    );
    clock.store(3599, Ordering::SeqCst);
    assert!(gate.admit(&[1, 2]).is_empty(), "59 minutes is not an hour");
    clock.store(3600, Ordering::SeqCst);
    assert_eq!(gate.admit(&[1, 2]), vec![1, 2]);
}

#[test]
fn a_segment_that_stopped_being_due_starts_its_hour_again() {
    let (gate, clock) = gate();
    assert!(gate.admit(&[1]).is_empty());
    clock.store(1800, Ordering::SeqCst);
    assert!(
        gate.admit(&[2]).is_empty(),
        "segment 1 was not due on this check"
    );
    clock.store(3700, Ordering::SeqCst);
    assert!(gate.admit(&[1]).is_empty(), "its first sighting is now");
    clock.store(7300, Ordering::SeqCst);
    assert_eq!(gate.admit(&[1]), vec![1]);
}

#[test]
fn a_newly_due_segment_waits_its_own_hour() {
    let (gate, clock) = gate();
    assert!(gate.admit(&[1]).is_empty());
    clock.store(3600, Ordering::SeqCst);
    assert_eq!(
        gate.admit(&[1, 2]),
        vec![1],
        "segment 2 is seen for the first time"
    );
}
