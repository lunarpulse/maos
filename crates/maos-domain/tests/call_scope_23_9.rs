//! Story 23.9 S1b: the per-call scope, the permit binding and the staged terminal
//! claim (domain level, deterministic, no sleeps). Each test names the plausible
//! bug it catches.

use maos_domain::ports::mcp::{
    ArmRefused, AuditState, CallId, CallScope, Cancelled, Channel, ClaimStage, Exhausted,
    IntentState, InvalidCallId, Lost, McpError, NotDispatchedReason, NotRevocable, Outcome,
    Revoked, SocketCloser, TerminalKind, UnknownDetail,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

fn far() -> Instant {
    Instant::now() + Duration::from_secs(3600)
}

fn scope() -> CallScope {
    CallScope::new(far(), true, CallId::generate())
}

/// Counts `close()` calls.
struct Closer(Arc<AtomicUsize>);
impl SocketCloser for Closer {
    fn close(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

fn closer() -> (Box<dyn SocketCloser>, Arc<AtomicUsize>) {
    let n = Arc::new(AtomicUsize::new(0));
    (Box::new(Closer(n.clone())), n)
}

/// Drives a scope to `Committed` and arms it.
fn armed(s: &CallScope) -> maos_domain::ports::mcp::WritePermit {
    s.begin_intent().unwrap();
    s.intent_committed();
    s.arm_write().unwrap()
}

// ---- CallId ----------------------------------------------------------------

/// Bug: a non-canonical id (lower case, wrong length, overflow first digit,
/// excluded letters) is accepted and splits one write across two reconciliation keys.
#[test]
fn call_id_parse_accepts_only_the_canonical_text() {
    let ok = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
    assert_eq!(CallId::parse(ok).unwrap().as_str(), ok);
    for bad in [
        "",
        "01ARZ3NDEKTSV4RRFFQ69G5FA",       // 25
        "01ARZ3NDEKTSV4RRFFQ69G5FAVV",     // 27
        "01arz3ndektsv4rrffq69g5fav",      // lower case
        "81ARZ3NDEKTSV4RRFFQ69G5FAV",      // 130-bit overflow
        "01ARZ3NDEKTSV4RRFFQ69G5FAI",      // excluded letter I
        "01ARZ3NDEKTSV4RRFFQ69G5FAU",      // excluded letter U
        "01ARZ3NDEKTSV4RRFFQ69G5FA\u{e9}", // non-ascii
    ] {
        assert_eq!(CallId::parse(bad), Err(InvalidCallId), "{bad:?}");
    }
}

/// Bug: `generate` emits text its own `parse` rejects, or a constant.
#[test]
fn call_id_generate_is_canonical_and_fresh() {
    let a = CallId::generate();
    let b = CallId::generate();
    assert_eq!(CallId::parse(a.as_str()).unwrap(), a);
    assert_ne!(a, b);
}

// ---- typed results ---------------------------------------------------------

/// Bug: the typed variants render payload or Debug text instead of stable codes.
#[test]
fn typed_errors_render_stable_codes_only() {
    assert_eq!(
        McpError::NotDispatched(NotDispatchedReason::PermitMismatch).to_string(),
        "not_dispatched:permit_mismatch"
    );
    assert_eq!(
        McpError::RemoteOutcomeUnknown(UnknownDetail {
            audit: AuditState::IntentOnly
        })
        .to_string(),
        "remote_outcome_unknown:intent_only"
    );
    assert_eq!(
        McpError::RemoteOutcomeUnknown(UnknownDetail {
            audit: AuditState::Recorded
        })
        .to_string(),
        "remote_outcome_unknown:recorded"
    );
}

// ---- cancel, wall, check_write ---------------------------------------------

/// Bug: `check_write` skips a channel (the Auth channel or a flush) after cancel or the wall.
#[test]
fn check_write_refuses_after_cancel_and_after_the_wall_on_every_channel() {
    let s = scope();
    assert_eq!(s.check_write(Channel::Resource), Ok(()));
    assert_eq!(s.check_write(Channel::Auth), Ok(()));
    s.cancel();
    assert!(s.is_cancelled());
    assert_eq!(s.check_write(Channel::Resource), Err(Cancelled));
    assert_eq!(s.check_write(Channel::Auth), Err(Cancelled));

    let wall = CallScope::new(Instant::now(), true, CallId::generate());
    assert!(wall.wall_passed() && !wall.is_cancelled());
    assert_eq!(wall.check_write(Channel::Auth), Err(Cancelled));
    assert_eq!(wall.begin_write(Channel::Resource), Err(Cancelled));
}

/// Bug: a clone gets its own state, so cancelling the waiter's copy misses the worker's.
#[test]
fn clones_share_one_scope() {
    let s = scope();
    let t = s.clone();
    assert_eq!(s.id(), t.id());
    t.cancel();
    assert!(s.is_cancelled());
    assert_ne!(s.id(), scope().id());
}

// ---- sockets ---------------------------------------------------------------

/// Bug: cancel does not close the registered socket, or closes it twice.
#[test]
fn cancel_closes_each_registered_socket_once() {
    let s = scope();
    let (c, n) = closer();
    let reg = s.register_socket(c).unwrap();
    s.cancel();
    s.cancel();
    assert_eq!(n.load(Ordering::SeqCst), 1);
    drop(reg);
    assert_eq!(n.load(Ordering::SeqCst), 1);
}

/// Bug: a socket registered after cancel is kept open and writes later (N4).
#[test]
fn late_registration_is_closed_and_refused() {
    let s = scope();
    s.cancel();
    let (c, n) = closer();
    assert!(matches!(s.register_socket(c), Err(Cancelled)));
    assert_eq!(n.load(Ordering::SeqCst), 1);
}

/// Bug: release by slot: an old registration's drop clears the newer socket, so a
/// later cancel cannot close it.
#[test]
fn release_is_by_token_not_by_slot() {
    let s = scope();
    let (c1, n1) = closer();
    let (c2, n2) = closer();
    let old = s.register_socket(c1).unwrap();
    let newer = s.register_socket(c2).unwrap();
    drop(old);
    s.cancel();
    assert_eq!(
        n1.load(Ordering::SeqCst),
        0,
        "released socket must not be closed"
    );
    assert_eq!(
        n2.load(Ordering::SeqCst),
        1,
        "the newer socket survives the old release"
    );
    drop(newer);
}

/// Bug: release removes the first registered socket instead of its own token: the
/// releasing side's own socket stays registered and is closed by cancel, while the
/// other side's socket is lost. Both release orders are checked.
#[test]
fn each_release_removes_exactly_its_own_socket() {
    // B released first: cancel closes A once, never B.
    let s = scope();
    let (ca, na) = closer();
    let (cb, nb) = closer();
    let a = s.register_socket(ca).unwrap();
    let b = s.register_socket(cb).unwrap();
    drop(b);
    s.cancel();
    assert_eq!(na.load(Ordering::SeqCst), 1, "A closed exactly once");
    assert_eq!(
        nb.load(Ordering::SeqCst),
        0,
        "B was released, cancel must not close it"
    );
    drop(a);
    assert_eq!(na.load(Ordering::SeqCst), 1);

    // A released first: cancel closes B once, never A.
    let s = scope();
    let (ca, na) = closer();
    let (cb, nb) = closer();
    let a = s.register_socket(ca).unwrap();
    let b = s.register_socket(cb).unwrap();
    drop(a);
    s.cancel();
    assert_eq!(nb.load(Ordering::SeqCst), 1, "B closed exactly once");
    assert_eq!(
        na.load(Ordering::SeqCst),
        0,
        "A was released, cancel must not close it"
    );
    drop(b);
    assert_eq!(nb.load(Ordering::SeqCst), 1);
}

/// Bug: `close()` runs under the scope mutex, so a closer touching the scope
/// deadlocks (R4: the leaf lock is never held across foreign code).
#[test]
fn close_runs_outside_the_scope_lock() {
    struct Reentrant(CallScope, Arc<AtomicUsize>);
    impl SocketCloser for Reentrant {
        fn close(&mut self) {
            assert!(self.0.is_cancelled());
            self.1.fetch_add(1, Ordering::SeqCst);
        }
    }
    let s = scope();
    let n = Arc::new(AtomicUsize::new(0));
    let _reg = s
        .register_socket(Box::new(Reentrant(s.clone(), n.clone())))
        .unwrap();
    s.cancel();
    assert_eq!(n.load(Ordering::SeqCst), 1);
}

// ---- intent and arm_write --------------------------------------------------

/// Bug: `arm_write` ignores the intent state, so a send can precede its durable row.
#[test]
fn arm_write_requires_a_committed_intent() {
    let s = scope();
    assert_eq!(s.arm_write().unwrap_err(), ArmRefused::IntentNotCommitted); // NotStarted
    s.begin_intent().unwrap();
    assert_eq!(s.intent_state(), IntentState::Pending);
    assert_eq!(s.arm_write().unwrap_err(), ArmRefused::IntentNotCommitted); // Pending
    s.intent_failed();
    assert_eq!(s.intent_state(), IntentState::Failed);
    assert_eq!(s.arm_write().unwrap_err(), ArmRefused::IntentNotCommitted); // Failed

    let s = scope();
    s.begin_intent().unwrap();
    s.intent_committed();
    assert_eq!(s.intent_state(), IntentState::Committed);
    let p = s.arm_write().unwrap();
    assert_eq!(p.scope_id(), s.id());
}

/// Bug: the intent state machine moves backwards or sideways (Committed -> Failed,
/// a second intent append, commit without begin).
#[test]
fn intent_transitions_are_one_way() {
    let s = scope();
    s.intent_committed(); // not Pending: no effect
    s.intent_failed();
    assert_eq!(s.intent_state(), IntentState::NotStarted);
    s.begin_intent().unwrap();
    assert_eq!(
        s.begin_intent(),
        Err(Cancelled),
        "a second intent append is refused"
    );
    s.intent_committed();
    s.intent_failed();
    assert_eq!(s.intent_state(), IntentState::Committed);
}

/// Bug: an intent append can start after cancel or after a terminal claim.
#[test]
fn begin_intent_is_refused_after_cancel_or_claim() {
    let s = scope();
    s.cancel();
    assert_eq!(s.begin_intent(), Err(Cancelled));
    assert_eq!(s.intent_state(), IntentState::NotStarted);

    let s = scope();
    let t = s.claim(TerminalKind::NotDispatched).unwrap();
    assert_eq!(s.begin_intent(), Err(Cancelled));
    drop(t);
}

/// Bug: a late worker's commit is lost after cancel, so the state under-reports a row
/// that exists (the waiter would then answer as if no intent row existed).
#[test]
fn late_commit_after_cancel_is_recorded_but_never_arms() {
    let s = scope();
    s.begin_intent().unwrap();
    s.cancel();
    s.intent_committed();
    assert_eq!(s.intent_state(), IntentState::Committed);
    assert_eq!(s.arm_write().unwrap_err(), ArmRefused::Cancelled);
    assert!(!s.may_have_sent());
}

/// Bug: arming survives cancel, a claim, the wall, a read scope, or issues two permits.
#[test]
fn arm_write_refusals() {
    let s = scope();
    s.begin_intent().unwrap();
    s.intent_committed();
    s.cancel();
    assert_eq!(s.arm_write().unwrap_err(), ArmRefused::Cancelled);

    let s = scope();
    s.begin_intent().unwrap();
    s.intent_committed();
    let _t = s.claim(TerminalKind::NotDispatched).unwrap();
    assert_eq!(s.arm_write().unwrap_err(), ArmRefused::Claimed);

    let s = CallScope::new(far(), false, CallId::generate());
    s.begin_intent().unwrap();
    s.intent_committed();
    assert_eq!(s.arm_write().unwrap_err(), ArmRefused::NotMutating);

    let s = CallScope::new(Instant::now(), true, CallId::generate());
    s.begin_intent().unwrap();
    s.intent_committed();
    assert_eq!(s.arm_write().unwrap_err(), ArmRefused::WallPassed);

    let s = scope();
    let _p = armed(&s);
    assert_eq!(s.arm_write().unwrap_err(), ArmRefused::AlreadyArmed);
}

/// Bug: a permit minted for one operation passes the sender's scope check for another
/// (permit-to-scope binding; `send` compares `permit.scope_id()` with its prepared scope).
#[test]
fn permit_is_bound_to_its_scope() {
    let a = scope();
    let b = scope();
    let pa = armed(&a);
    let pb = armed(&b);
    assert_eq!(pa.scope_id(), a.id());
    assert_eq!(pb.scope_id(), b.id());
    assert_ne!(
        pa.scope_id(),
        b.id(),
        "the validation `permit.scope_id() == scope.id()` must reject"
    );
    assert_ne!(pb.scope_id(), a.id());
}

// ---- may-send marker -------------------------------------------------------

/// Bug: the marker counts without a permit, or on the Auth channel, so a token
/// exchange makes a write read as possibly sent (or an unarmed stream marks).
#[test]
fn marker_counts_only_an_armed_resource_write() {
    let s = scope();
    assert_eq!(s.begin_write(Channel::Resource), Ok(())); // unarmed: checks, never marks
    assert!(!s.may_have_sent());
    let _p = armed(&s);
    assert_eq!(s.begin_write(Channel::Auth), Ok(()));
    assert!(!s.may_have_sent(), "Auth never marks");
    assert_eq!(s.begin_write(Channel::Resource), Ok(()));
    assert!(s.may_have_sent());
}

/// Bug: cancel does not stop a later `begin_write`, or the marker resets after cancel.
#[test]
fn cancel_before_begin_write_leaves_the_marker_false_forever() {
    let s = scope();
    let _p = armed(&s);
    s.cancel();
    assert_eq!(s.begin_write(Channel::Resource), Err(Cancelled));
    assert!(!s.may_have_sent());

    let s = scope();
    let _p = armed(&s);
    s.begin_write(Channel::Resource).unwrap();
    s.cancel();
    assert!(s.may_have_sent(), "once set, never reset");
    assert_eq!(s.begin_write(Channel::Resource), Err(Cancelled));
}

/// Bug: `cancel` and `begin_write` are not ordered by one mutex: `begin_write` returns
/// `Ok` yet the marker is false, or returns `Err` yet marks. Both orders occur across
/// iterations; the invariant holds in each (barrier, no sleeps).
#[test]
fn cancel_racing_begin_write_is_ordered() {
    for _ in 0..200 {
        let s = scope();
        let _p = armed(&s);
        let gate = Arc::new(Barrier::new(2));
        let (s2, g2) = (s.clone(), gate.clone());
        let t = std::thread::spawn(move || {
            g2.wait();
            s2.cancel();
        });
        gate.wait();
        let r = s.begin_write(Channel::Resource);
        t.join().unwrap();
        assert_eq!(r.is_ok(), s.may_have_sent(), "Ok iff marked");
        assert_eq!(s.begin_write(Channel::Resource), Err(Cancelled));
    }
}

// ---- acquisition budget ----------------------------------------------------

/// Bug: the per-scope budget allows a second acquisition (token minted twice for one call).
#[test]
fn exactly_one_acquisition_per_scope() {
    let s = scope();
    assert_eq!(s.try_charge_acquisition(), Ok(()));
    assert_eq!(s.clone().try_charge_acquisition(), Err(Exhausted));
    assert_eq!(
        scope().try_charge_acquisition(),
        Ok(()),
        "budget is per scope"
    );
}

// ---- terminal claim --------------------------------------------------------

/// Bug: two claimants both win (two outcome rows), or the stage is wrong.
#[test]
fn claim_is_exclusive_and_staged() {
    let s = scope();
    assert_eq!(s.claim_stage(), ClaimStage::Open);
    let t = s.claim(TerminalKind::NotDispatched).unwrap();
    assert_eq!(t.kind(), TerminalKind::NotDispatched);
    assert_eq!(s.claim_stage(), ClaimStage::Held);
    assert_eq!(s.claim(TerminalKind::NotDispatched).unwrap_err(), Lost);
    s.begin_append(&t).unwrap();
    assert_eq!(s.claim_stage(), ClaimStage::Appending);
    assert_eq!(s.terminal(), None);
    s.finalize(&t, Outcome::NotDispatched(NotDispatchedReason::Cancelled))
        .unwrap();
    assert_eq!(s.claim_stage(), ClaimStage::Final);
    assert_eq!(
        s.terminal(),
        Some(Outcome::NotDispatched(NotDispatchedReason::Cancelled))
    );
    assert_eq!(s.claim(TerminalKind::NotDispatched).unwrap_err(), Lost);
}

/// Bug (case i): the waiter claims `NotDispatched` while the intent append is unresolved,
/// though the row may exist; or after the marker is set; or claims a sent kind unsent.
#[test]
fn claims_must_be_truthful() {
    let s = scope();
    s.begin_intent().unwrap();
    assert_eq!(
        s.claim(TerminalKind::NotDispatched).unwrap_err(),
        Lost,
        "Pending"
    );
    s.cancel();
    s.intent_committed();
    assert_eq!(
        s.claim(TerminalKind::Unknown).unwrap_err(),
        Lost,
        "unsent cannot be unknown"
    );
    assert_eq!(
        s.claim(TerminalKind::Returned).unwrap_err(),
        Lost,
        "unsent cannot be returned"
    );
    assert!(
        s.claim(TerminalKind::NotDispatched).is_ok(),
        "Committed and unsent"
    );

    let s = scope();
    let _p = armed(&s);
    s.begin_write(Channel::Resource).unwrap();
    assert_eq!(
        s.claim(TerminalKind::NotDispatched).unwrap_err(),
        Lost,
        "marker set"
    );
    assert!(s.claim(TerminalKind::Unknown).is_ok());
}

/// Bug: the waiter's wall table (NotStarted, Failed, Committed-unsent -> NotDispatched;
/// Committed-sent -> Unknown) is not claimable as written.
#[test]
fn waiter_wall_table_is_claimable() {
    for pre in 0..3 {
        let s = scope();
        match pre {
            0 => {}
            1 => {
                s.begin_intent().unwrap();
                s.intent_failed();
            }
            _ => {
                s.begin_intent().unwrap();
                s.intent_committed();
            }
        }
        s.cancel();
        assert!(s.claim(TerminalKind::NotDispatched).is_ok(), "case {pre}");
    }
    let s = scope();
    let _p = armed(&s);
    s.begin_write(Channel::Resource).unwrap();
    s.cancel();
    assert!(s.claim(TerminalKind::Unknown).is_ok());
}

/// Bug: the claim race has two winners (worker `Returned` against waiter `Unknown`).
#[test]
fn concurrent_claims_have_one_winner() {
    for _ in 0..200 {
        let s = scope();
        let _p = armed(&s);
        s.begin_write(Channel::Resource).unwrap();
        let gate = Arc::new(Barrier::new(2));
        let (s2, g2) = (s.clone(), gate.clone());
        let t = std::thread::spawn(move || {
            g2.wait();
            s2.claim(TerminalKind::Returned).is_ok()
        });
        gate.wait();
        let mine = s.claim(TerminalKind::Unknown).is_ok();
        let theirs = t.join().unwrap();
        assert!(mine ^ theirs);
    }
}

/// Bug: `take_over` succeeds on a claim that is already `Appending` (two outcome rows),
/// or does not revoke the slow holder.
#[test]
fn take_over_only_from_held_and_revokes_the_old_holder() {
    let s = scope();
    assert_eq!(s.take_over().unwrap_err(), NotRevocable, "Open");
    let worker = s.claim(TerminalKind::NotDispatched).unwrap();
    let waiter = s.take_over().unwrap();
    assert_eq!(waiter.kind(), TerminalKind::NotDispatched);
    assert_eq!(
        s.begin_append(&worker),
        Err(Revoked),
        "late worker discards all"
    );
    assert_eq!(
        s.finalize(
            &worker,
            Outcome::NotDispatched(NotDispatchedReason::Cancelled)
        ),
        Err(Revoked)
    );
    s.begin_append(&waiter).unwrap();
    assert_eq!(
        s.take_over().unwrap_err(),
        NotRevocable,
        "Appending is never revoked"
    );
    s.finalize(
        &waiter,
        Outcome::NotDispatched(NotDispatchedReason::Cancelled),
    )
    .unwrap();
    assert_eq!(s.take_over().unwrap_err(), NotRevocable, "Final");
}

/// Bug: `begin_append` can be repeated (two appends), or a stale `Appending` holder
/// is replaced by `finalize` of a mismatching kind.
#[test]
fn begin_append_once_and_finalize_matches_kind() {
    let s = scope();
    let _p = armed(&s);
    s.begin_write(Channel::Resource).unwrap();
    let t = s.claim(TerminalKind::Returned).unwrap();
    s.begin_append(&t).unwrap();
    assert_eq!(s.begin_append(&t), Err(Revoked));
    assert_eq!(
        s.finalize(&t, Outcome::Unknown(AuditState::Recorded)),
        Err(Revoked)
    );
    assert_eq!(s.terminal(), None);
    s.finalize(&t, Outcome::Returned).unwrap();
    assert_eq!(
        s.finalize(&t, Outcome::Returned),
        Err(Revoked),
        "final is final"
    );
}

/// Bug: the lane guard's state-only finalization (panic while `Held`, no append) is refused.
#[test]
fn finalize_from_held_is_state_only() {
    let s = scope();
    let _p = armed(&s);
    s.begin_write(Channel::Resource).unwrap();
    let t = s.claim(TerminalKind::Unknown).unwrap();
    s.finalize(&t, Outcome::Unknown(AuditState::IntentOnly))
        .unwrap();
    assert_eq!(s.terminal(), Some(Outcome::Unknown(AuditState::IntentOnly)));
}

/// Bug: a claim token from another scope finalizes this scope's terminal.
#[test]
fn tokens_do_not_cross_scopes() {
    let a = scope();
    let b = scope();
    let ta = a.claim(TerminalKind::NotDispatched).unwrap();
    let _tb = b.claim(TerminalKind::NotDispatched).unwrap();
    assert_eq!(b.begin_append(&ta), Err(Revoked));
    assert_eq!(
        b.finalize(&ta, Outcome::NotDispatched(NotDispatchedReason::Cancelled)),
        Err(Revoked)
    );
}
