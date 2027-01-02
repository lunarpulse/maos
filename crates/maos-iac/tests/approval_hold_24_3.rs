//! Story 24.3 — the durable approval hold store behind the issuer port: one pending generation
//! per exact request with a fixed deadline, a decision that commits with its Approval Decision
//! Log row or not at all, a single-use spend, and no authority across a restart.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use maos_domain::approval_hold::{ApprovalVerdict, HoldClock, HoldRefusal, HOLD_WINDOW_SECS};
use maos_iac::adapter::transparency_log::TransparencyLogAdapter;
use maos_iac::adapter::{HoldAuthority, HoldObservation};
use rusqlite::Connection;

const WINDOW_NS: u64 = HOLD_WINDOW_SECS * 1_000_000_000;
const WALL_BASE_NS: u64 = 1_700_000_000_000_000_000;
const BINDING: &str = "binding-a";

#[derive(Default)]
struct FakeClock(AtomicU64);

impl FakeClock {
    fn set(&self, ns: u64) {
        self.0.store(ns, Ordering::SeqCst);
    }
}

impl HoldClock for FakeClock {
    fn mono_ns(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }

    fn wall_ns(&self) -> u64 {
        WALL_BASE_NS + self.0.load(Ordering::SeqCst)
    }
}

struct Store {
    _dir: tempfile::TempDir,
    path: PathBuf,
    log: TransparencyLogAdapter,
    clock: Arc<FakeClock>,
    authority: HoldAuthority,
}

fn store() -> Store {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("log.db");
    let log = TransparencyLogAdapter::open(&path, 1).unwrap();
    let clock = Arc::new(FakeClock::default());
    let authority = HoldAuthority {
        clock: clock.clone(),
        boot_id: 1,
    };
    log.hold_init(&authority).unwrap();
    Store {
        _dir: dir,
        path,
        log,
        clock,
        authority,
    }
}

impl Store {
    fn observe(&self, binding: &str) -> HoldObservation {
        self.log
            .hold_observe(
                &self.authority,
                binding,
                "spirit:s1",
                "fs.write",
                "Mutating",
                None,
            )
            .unwrap()
    }

    fn only_pending(&self) -> maos_domain::approval_hold::PendingApproval {
        let mut rows = self.log.hold_pending(&self.authority).unwrap();
        assert_eq!(rows.len(), 1, "{rows:?}");
        rows.remove(0)
    }

    fn decide(&self, id: &str, verdict: ApprovalVerdict) -> Result<(), HoldRefusal> {
        self.log
            .hold_decide(
                &self.authority,
                id,
                verdict,
                "operator:sso:1:i:alice",
                "reviewed",
            )
            .map(|_| ())
    }

    fn rows(&self) -> Vec<(String, String, String, i64)> {
        rows_of(&self.path)
    }
}

fn rows_of(path: &Path) -> Vec<(String, String, String, i64)> {
    let db = Connection::open(path).unwrap();
    let mut statement = db
        .prepare("SELECT actor, intent, capability, decision FROM approval_decision_log")
        .unwrap();
    statement
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn hold_state(path: &Path, id: &str) -> String {
    Connection::open(path)
        .unwrap()
        .query_row(
            "SELECT state FROM approval_hold WHERE approval_id = ?1",
            [id],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn a_first_observation_opens_one_pending_generation_and_repeats_do_not_extend_it() {
    let s = store();
    s.clock.set(5);
    assert_eq!(s.observe(BINDING), HoldObservation::Held);
    let first = s.only_pending();
    assert_eq!(
        first.expires_at_secs,
        (WALL_BASE_NS + 5 + WINDOW_NS) / 1_000_000_000
    );
    assert_eq!(first.target, "spirit:s1");
    assert_eq!(first.capability, "fs.write");
    assert!(first.id.starts_with("ap-"), "{}", first.id);

    s.clock.set(5 + WINDOW_NS / 2);
    assert_eq!(s.observe(BINDING), HoldObservation::Held);
    assert_eq!(
        s.only_pending(),
        first,
        "a repeat reuses the id and keeps the deadline"
    );
    // A different exact request is its own generation.
    assert_eq!(s.observe("binding-b"), HoldObservation::Held);
    assert_eq!(s.log.hold_pending(&s.authority).unwrap().len(), 2);
    assert!(s.rows().is_empty(), "observing writes no decision row");
}

#[test]
fn the_deadline_is_exclusive_and_an_expired_generation_is_replaced_never_revived() {
    let s = store();
    s.observe(BINDING);
    let first = s.only_pending();
    s.clock.set(WINDOW_NS - 1);
    assert_eq!(s.only_pending().id, first.id, "one nanosecond before: live");
    s.clock.set(WINDOW_NS);
    assert!(
        s.log.hold_pending(&s.authority).unwrap().is_empty(),
        "equality is expired"
    );
    assert_eq!(
        s.decide(&first.id, ApprovalVerdict::Approve),
        Err(HoldRefusal::Expired)
    );
    assert!(s.rows().is_empty(), "an expired decision writes nothing");

    assert_eq!(s.observe(BINDING), HoldObservation::Held);
    let second = s.only_pending();
    assert_ne!(second.id, first.id, "a fresh generation, not the old id");
    assert_eq!(hold_state(&s.path, &first.id), "expired");
    assert_eq!(
        s.decide(&first.id, ApprovalVerdict::Approve),
        Err(HoldRefusal::Expired)
    );
}

#[test]
fn approval_commits_the_state_and_its_decision_row_together_and_a_failed_row_grants_nothing() {
    let s = store();
    s.observe(BINDING);
    let id = s.only_pending().id;

    // A real audit insert failure inside the transaction.
    let faults = Connection::open(&s.path).unwrap();
    faults
        .execute_batch(
            "CREATE TRIGGER fail_decisions BEFORE INSERT ON approval_decision_log
             BEGIN SELECT RAISE(ABORT, 'injected audit failure'); END;",
        )
        .unwrap();
    assert_eq!(
        s.decide(&id, ApprovalVerdict::Approve),
        Err(HoldRefusal::Storage)
    );
    assert_eq!(
        hold_state(&s.path, &id),
        "pending",
        "rolled back: nothing approved"
    );
    assert_eq!(
        s.observe(BINDING),
        HoldObservation::Held,
        "no visible grant"
    );
    assert!(
        !s.log.hold_consume(&s.authority, BINDING).unwrap(),
        "nothing to spend"
    );
    assert!(s.rows().is_empty());

    faults
        .execute_batch("DROP TRIGGER fail_decisions;")
        .unwrap();
    s.decide(&id, ApprovalVerdict::Approve).unwrap();
    assert_eq!(
        s.rows(),
        vec![(
            "operator:sso:1:i:alice".to_owned(),
            "reviewed".to_owned(),
            "fs.write".to_owned(),
            1
        )]
    );
    assert_eq!(hold_state(&s.path, &id), "approved");
    assert_eq!(s.observe(BINDING), HoldObservation::Approved);
    // Inspecting never consumes it.
    assert_eq!(s.observe(BINDING), HoldObservation::Approved);
}

#[test]
fn a_spend_is_single_use_and_the_deadline_gates_it_with_equality_expired() {
    let s = store();
    s.observe(BINDING);
    let id = s.only_pending().id;
    s.decide(&id, ApprovalVerdict::Approve).unwrap();
    assert!(
        !s.log.hold_consume(&s.authority, "binding-other").unwrap(),
        "exact binding only"
    );
    s.clock.set(WINDOW_NS);
    assert!(
        !s.log.hold_consume(&s.authority, BINDING).unwrap(),
        "equality is expired"
    );
    s.clock.set(WINDOW_NS - 1);
    assert!(s.log.hold_consume(&s.authority, BINDING).unwrap());
    assert!(
        !s.log.hold_consume(&s.authority, BINDING).unwrap(),
        "one approval, one spend"
    );
    assert_eq!(hold_state(&s.path, &id), "consumed");
    // A spent grant is never revived: the next observation is a NEW pending generation.
    assert_eq!(s.observe(BINDING), HoldObservation::Held);
    assert_ne!(s.only_pending().id, id);
}

#[test]
fn simultaneous_opposite_decisions_have_one_winner_and_a_denial_blocks_until_the_deadline() {
    let s = Arc::new(store());
    s.observe(BINDING);
    let id = s.only_pending().id;
    let handles: Vec<_> = [ApprovalVerdict::Approve, ApprovalVerdict::Deny]
        .into_iter()
        .map(|verdict| {
            let s = s.clone();
            let id = id.clone();
            std::thread::spawn(move || s.decide(&id, verdict))
        })
        .collect();
    let outcomes: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(
        outcomes.iter().filter(|o| o.is_ok()).count(),
        1,
        "{outcomes:?}"
    );
    assert!(
        outcomes
            .iter()
            .any(|o| matches!(o, Err(HoldRefusal::Resolved(_)))),
        "{outcomes:?}"
    );
    assert_eq!(s.rows().len(), 1, "exactly one decision row");

    // A denied request stays denied (no new pending) until its own deadline.
    let d = store();
    d.observe(BINDING);
    let id = d.only_pending().id;
    d.decide(&id, ApprovalVerdict::Deny).unwrap();
    assert_eq!(d.observe(BINDING), HoldObservation::Held);
    assert!(
        d.log.hold_pending(&d.authority).unwrap().is_empty(),
        "denied is not pending"
    );
    assert!(
        !d.log.hold_consume(&d.authority, BINDING).unwrap(),
        "a denial never grants"
    );
    assert_eq!(d.rows()[0].3, 0, "the row records the denial");
    d.clock.set(WINDOW_NS);
    assert_eq!(d.observe(BINDING), HoldObservation::Held);
    assert_eq!(
        d.log.hold_pending(&d.authority).unwrap().len(),
        1,
        "then a fresh generation"
    );
}

#[test]
fn unknown_ids_are_not_found_and_a_restart_voids_every_live_generation() {
    let s = store();
    assert_eq!(
        s.decide("ap-nope", ApprovalVerdict::Approve),
        Err(HoldRefusal::NotFound)
    );
    s.observe(BINDING);
    s.observe("binding-b");
    let rows = s.log.hold_pending(&s.authority).unwrap();
    let approved = rows[0].id.clone();
    let pending = rows[1].id.clone();
    s.decide(&approved, ApprovalVerdict::Approve).unwrap();

    // The same file under another boot: the first boot's generations carry no authority.
    let reopened = TransparencyLogAdapter::open(&s.path, 2).unwrap();
    let boot2 = HoldAuthority {
        clock: s.clock.clone(),
        boot_id: 2,
    };
    reopened.hold_init(&boot2).unwrap();
    assert!(reopened.hold_pending(&boot2).unwrap().is_empty());
    assert!(
        !reopened.hold_consume(&boot2, BINDING).unwrap(),
        "an old approval cannot be spent"
    );
    assert_eq!(
        reopened.hold_decide(&boot2, &pending, ApprovalVerdict::Approve, "a", "b"),
        Err(HoldRefusal::Expired)
    );
    assert_eq!(
        hold_state(&s.path, &approved),
        "expired",
        "evidence survives, authority does not"
    );
    assert_eq!(
        reopened
            .hold_observe(&boot2, BINDING, "spirit:s1", "fs.write", "Mutating", None)
            .unwrap(),
        HoldObservation::Held,
        "the request needs a brand-new decision"
    );
}

/// The deadline is read only after the write transaction is held: a spend that waited for the
/// write lock across the deadline is expired, however early the call began.
#[test]
fn a_spend_that_waits_for_the_write_lock_is_judged_at_the_clock_after_the_wait() {
    let s = Arc::new(store());
    s.observe(BINDING);
    let id = s.only_pending().id;
    s.decide(&id, ApprovalVerdict::Approve).unwrap();
    s.clock.set(WINDOW_NS - 1);
    let blocker = Connection::open(&s.path).unwrap();
    blocker.execute_batch("BEGIN IMMEDIATE").unwrap();
    let spender = {
        let s = s.clone();
        std::thread::spawn(move || s.log.hold_consume(&s.authority, BINDING).unwrap())
    };
    // Give a (wrong) pre-lock sampler the chance to read the clock first.
    std::thread::sleep(std::time::Duration::from_millis(300));
    s.clock.set(WINDOW_NS);
    blocker.execute_batch("ROLLBACK").unwrap();
    assert!(
        !spender.join().unwrap(),
        "equality after the wait is expired"
    );
    assert_eq!(hold_state(&s.path, &id), "approved", "nothing was spent");
}

#[test]
fn a_credential_bearing_rationale_is_stored_redacted() {
    let s = store();
    s.observe(BINDING);
    let id = s.only_pending().id;
    let token = format!("ghp_{}", "a1B2c3D4e5".repeat(4));
    s.log
        .hold_decide(
            &s.authority,
            &id,
            ApprovalVerdict::Approve,
            "operator:sso:1:i:alice",
            &format!("per ticket, token {token} is rotated"),
        )
        .unwrap();
    let stored = &s.rows()[0].1;
    assert!(
        !stored.contains(&token) && !stored.contains("ghp_"),
        "{stored}"
    );
    assert!(stored.contains("REDACTED"), "{stored}");
}

/// A printable rationale that mimics a digest payload cannot smuggle a 32-hex secret through the
/// `clause_sources` carve-out: free text is redacted without it.
#[test]
fn a_rationale_cannot_use_the_clause_sources_carve_out_to_keep_a_hex_secret() {
    let s = store();
    s.observe(BINDING);
    let id = s.only_pending().id;
    let secret = "0123456789abcdef0123456789abcdef";
    s.log
        .hold_decide(
            &s.authority,
            &id,
            ApprovalVerdict::Approve,
            "operator:sso:1:i:alice",
            &format!("{{\"clause_sources\":[\"{secret}\"]}}"),
        )
        .unwrap();
    assert!(!s.rows()[0].1.contains(secret), "{}", s.rows()[0].1);
}
