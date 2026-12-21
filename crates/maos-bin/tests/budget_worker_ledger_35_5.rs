#![cfg(all(feature = "network", unix))]

//! Story 35.5 (AD-20) — the controller's CLI Worker reservation API over a durable ledger and a
//! scripted clock: `reserve_egress`, `settle_egress` and `release_egress` apply the router's own
//! admission rules (one shared function), count in the same epoch counters and write the same
//! `budget_attempt` rows.
//!
//! Plants (NOT applied here): `budget_control.rs`, `admit_locked`: delete the
//! `core.fenced.contains(spirit) || …budget_halted(…)` refusal. Red: `a_halted_subject_…`.
//! `reserve_egress`: move the `initial == 0` refusal below `admit_locked`. Red: `a_zero_limit_…`.
//! `release_egress`: add `epoch.admitted -= 1`. Red: `a_release_frees_the_slot_…`.

use maos_bin::budget_control::{BudgetControl, Resolver};
use maos_bin::budget_deny::DenyPublisher;
use maos_bin::budget_policy::{BudgetPolicy, Price};
use maos_domain::approval_hold::HoldClock;
use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{InferenceOptions, InferenceRequest};
use maos_kernel_core::capability::cap_policy::PolicyTable;
use maos_kernel_core::iac::transparency_log::TransparencyLogAdapter;
use maos_providers::ProviderError;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

const WALL_BASE_NS: u64 = 1_700_000_000_000_000_000; // 2023-11
const MONTH_NS: u64 = 31 * 86_400 * 1_000_000_000;
const ROUTER_PID: u32 = 77;

#[derive(Default)]
struct Clock {
    mono: AtomicU64,
    wall: AtomicU64,
}

impl HoldClock for Clock {
    fn mono_ns(&self) -> u64 {
        self.mono.load(Ordering::SeqCst)
    }
    fn wall_ns(&self) -> u64 {
        WALL_BASE_NS + self.wall.load(Ordering::SeqCst)
    }
}

/// The price a Worker attempt of the rig is priced by: 2 and 3 micro-USD per 1,000 tokens.
fn price() -> Price {
    BudgetPolicy::parse(&policy_json(1, 1, 1, 2))
        .unwrap()
        .price("local", "m")
        .unwrap()
}

fn policy_json(limit: u64, k: u32, c: u32, in_price: u64) -> String {
    serde_json::json!({
        "version": 1, "delta_ms": 1_000_000, "max_admissions": k, "max_outstanding": c,
        "max_attempt_micro_usd": 1_000_000_000u64,
        "prices": [{"provider":"local","model":"m","in_micro_per_1k":in_price,
                    "out_micro_per_1k":3,"max_input_tokens":1000,"default":true}],
        "budgets": [
            {"spirit": "reviewer-cli", "limit_micro_usd": limit},
            {"spirit": "zero-cli", "limit_micro_usd": 0},
            {"spirit": "ops-spirit", "limit_micro_usd": limit},
        ],
    })
    .to_string()
}

struct Rig {
    _dir: tempfile::TempDir,
    db: PathBuf,
    log: Arc<TransparencyLogAdapter>,
    clock: Arc<Clock>,
    control: Arc<BudgetControl>,
}

impl Rig {
    /// A controller over a fresh durable ledger; epochs are CLOSED until the first `tick`.
    fn new(limit: u64, k: u32, c: u32) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("transparency.sqlite");
        let clock = Arc::new(Clock::default());
        let log = Arc::new(TransparencyLogAdapter::open(&db, 0x3555).unwrap());
        let control = Self::controller(&log, &clock, &policy_json(limit, k, c, 2));
        Self {
            _dir: dir,
            db,
            log,
            clock,
            control,
        }
    }

    fn controller(
        log: &Arc<TransparencyLogAdapter>,
        clock: &Arc<Clock>,
        policy: &str,
    ) -> Arc<BudgetControl> {
        let control = BudgetControl::open(
            Arc::new(BudgetPolicy::parse(policy).unwrap()),
            Arc::clone(log),
            Arc::clone(clock) as Arc<dyn HoldClock>,
            0x3555,
            Arc::new(PolicyTable::new()),
            Arc::new(DenyPublisher::default()),
        )
        .unwrap();
        control.set_resolver(Resolver {
            instance_of: Box::new(|pid| (pid == ROUTER_PID).then(|| ("ops-spirit".to_owned(), 1))),
            pid_of: Box::new(|_| Some(ROUTER_PID)),
        });
        control
    }

    fn ticked(limit: u64, k: u32, c: u32) -> Self {
        let rig = Self::new(limit, k, c);
        rig.control.tick().unwrap();
        rig
    }

    fn reserve(
        &self,
        id: &str,
    ) -> Result<maos_bin::budget_control::EgressReservation, &'static str> {
        self.control
            .reserve_egress(id, "reviewer-cli", 4242, price(), 5_000)
    }

    fn rows(&self) -> Vec<(String, String, i64, Option<i64>, String)> {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let mut statement = conn
            .prepare(
                "SELECT attempt_id, subject, reserved_num, settled_num, state \
                 FROM budget_attempt ORDER BY attempt_id",
            )
            .unwrap();
        let rows = statement
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        rows
    }

    fn count(&self, table: &str) -> i64 {
        rusqlite::Connection::open(&self.db)
            .unwrap()
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    fn spend(&self, subject: &str) -> u128 {
        self.log.budget_spend(subject, "2023-11").unwrap()
    }
}

fn router_request() -> InferenceRequest {
    let token = CapabilityToken::new(TokenId([7; 16]), ROUTER_PID, u64::MAX, [0; 64]);
    let mut options = InferenceOptions::default();
    options.max_tokens = 100;
    InferenceRequest::new(
        ROUTER_PID,
        token,
        "hello".into(),
        options,
        Some("local".into()),
        Vec::new(),
    )
}

fn router_refusal(error: ProviderError) -> String {
    match error {
        ProviderError::ProviderRejected { status, body, .. } => {
            assert_eq!(status, 503);
            body
        }
        other => panic!("not a refusal: {other:?}"),
    }
}

#[test]
fn a_worker_is_refused_with_the_routers_codes_before_the_first_tick() {
    let rig = Rig::new(1_000_000, 5, 5);
    assert_eq!(rig.reserve("e29-closed").err(), Some("budget_epoch_closed"));
    assert!(rig.rows().is_empty(), "a refusal reserves nothing");
    // The router meets the same refusal for the same state.
    let refusal = rig.control.admit("local", &router_request()).err().unwrap();
    assert_eq!(router_refusal(refusal), "budget_epoch_closed");
    rig.control.tick().unwrap();
    assert!(rig.reserve("e29-open").is_ok());
}

#[test]
fn an_admitted_worker_attempt_writes_the_reserved_row_under_the_meters_id() {
    let rig = Rig::ticked(1_000_000, 5, 5);
    let reservation = rig.reserve("e29-one").unwrap();
    assert_eq!(reservation.id(), "e29-one");
    assert_eq!(
        rig.rows(),
        [(
            "e29-one".to_owned(),
            "reviewer-cli".to_owned(),
            5_000,
            None,
            "reserved".to_owned()
        )]
    );
    assert_eq!(
        rig.spend("reviewer-cli"),
        5_000,
        "reserved counts at its liability"
    );
    // The tick seeded one limit row per non-zero subject; the reservation adds none.
    assert_eq!(rig.count("budget_limit"), 2);
}

#[test]
fn a_worker_obeys_the_admission_and_outstanding_counts() {
    // K = 2: a release frees the slot but never the admission (the bound counts admissions).
    let rig = Rig::ticked(1_000_000, 2, 5);
    let first = rig.reserve("e29-a1").unwrap();
    rig.control.release_egress(first);
    rig.reserve("e29-a2").unwrap();
    assert_eq!(rig.reserve("e29-a3").err(), Some("budget_admissions"));

    // C = 1: a second attempt in flight is refused until the first one settles.
    let rig = Rig::ticked(1_000_000, 5, 1);
    let held = rig.reserve("e29-o1").unwrap();
    assert_eq!(rig.reserve("e29-o2").err(), Some("budget_outstanding"));
    rig.control.settle_egress(held, Some((1, 1)));
    assert!(rig.reserve("e29-o3").is_ok());
    assert_eq!(
        rig.rows().len(),
        2,
        "the refused attempt wrote no row, only the two admitted ones"
    );
}

#[test]
fn a_router_attempt_and_a_worker_attempt_of_one_subject_share_the_counters() {
    // Subject "ops-spirit" is both a Spirit id (router) and a budget subject a Worker may bear.
    let rig = Rig::ticked(1_000_000, 5, 2);
    let worker = || {
        rig.control
            .reserve_egress("e29-w", "ops-spirit", 4242, price(), 5_000)
    };
    let router = rig
        .control
        .admit("local", &router_request())
        .unwrap()
        .unwrap();
    let worker = worker().unwrap();
    // Two in flight against C = 2: both paths are now refused with the same code.
    assert_eq!(
        rig.control
            .reserve_egress("e29-w2", "ops-spirit", 4242, price(), 5_000)
            .err(),
        Some("budget_outstanding")
    );
    let refusal = rig.control.admit("local", &router_request()).err().unwrap();
    assert_eq!(router_refusal(refusal), "budget_outstanding");
    // Both rows are the one subject's: the window's spend is their sum.
    let rows = rig.rows();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.1 == "ops-spirit"));
    assert_eq!(
        rig.spend("ops-spirit"),
        rows.iter().map(|row| row.2 as u128).sum::<u128>()
    );
    rig.control.settle_egress(worker, Some((10, 10)));
    drop(router);
}

#[test]
fn a_halted_subject_is_refused_budget_halted() {
    // Limit 10 micro-USD = 10,000 numerator units; 10,000 input tokens at 2 settle at 20,000.
    let rig = Rig::ticked(10, 5, 5);
    let attempt = rig.reserve("e29-spend").unwrap();
    rig.control.settle_egress(attempt, Some((10_000, 0)));
    rig.control.tick().unwrap();
    assert_eq!(rig.control.pending().unwrap().len(), 1, "one pending halt");
    assert_eq!(rig.reserve("e29-after").err(), Some("budget_halted"));
    assert_eq!(rig.rows().len(), 1, "nothing reserved after the halt");
}

#[test]
fn a_regressed_window_and_a_changed_price_book_are_refused() {
    let rig = Rig::ticked(1_000_000, 5, 5);
    // The ledger opens the next month's window, then wall time moves back before it.
    rig.clock.wall.store(MONTH_NS, Ordering::SeqCst);
    rig.control.tick().unwrap();
    rig.clock.wall.store(0, Ordering::SeqCst);
    assert_eq!(
        rig.reserve("e29-back").err(),
        Some("budget_window_regressed")
    );
    assert!(rig.rows().is_empty());
    // A different price book over the same window.
    let rig = Rig::ticked(1_000_000, 5, 5);
    let repriced = Rig::controller(&rig.log, &rig.clock, &policy_json(1_000_000, 5, 5, 9));
    assert_eq!(
        repriced
            .reserve_egress("e29-book", "reviewer-cli", 1, price(), 1)
            .err(),
        Some("budget_price_book")
    );
    assert!(rig.rows().is_empty());
}

#[test]
fn an_unwritable_ledger_refuses_and_leaks_no_slot() {
    let rig = Rig::ticked(1_000_000, 5, 1);
    let conn = rusqlite::Connection::open(&rig.db).unwrap();
    conn.execute_batch("ALTER TABLE budget_attempt RENAME TO budget_attempt_gone")
        .unwrap();
    assert_eq!(rig.reserve("e29-dead").err(), Some("budget_unavailable"));
    conn.execute_batch("ALTER TABLE budget_attempt_gone RENAME TO budget_attempt")
        .unwrap();
    // C = 1 and the failed attempt did not count: the next one is admitted.
    assert!(rig.reserve("e29-alive").is_ok());
}

#[test]
fn a_zero_limit_refuses_before_any_ledger_access() {
    let rig = Rig::ticked(1_000_000, 5, 5);
    let before = (
        rig.count("budget_attempt"),
        rig.count("budget_limit"),
        rig.count("budget_episode"),
    );
    assert_eq!(
        rig.control
            .reserve_egress("e29-zero", "zero-cli", 1, price(), 1)
            .err(),
        Some("budget_zero")
    );
    assert_eq!(
        (
            rig.count("budget_attempt"),
            rig.count("budget_limit"),
            rig.count("budget_episode")
        ),
        before,
        "no budget_attempt, budget_limit or episode row"
    );
    // Zero is refused even on a controller that has never ticked.
    let cold = Rig::new(1_000_000, 5, 5);
    assert_eq!(
        cold.control
            .reserve_egress("e29-zero", "zero-cli", 1, price(), 1)
            .err(),
        Some("budget_zero")
    );
    assert_eq!(cold.count("budget_limit"), 0);
    // A subject the policy does not name is never reserved.
    assert_eq!(
        rig.control
            .reserve_egress("e29-who", "nobody", 1, price(), 1)
            .err(),
        Some("budget_unavailable")
    );
}

#[test]
fn settlement_prices_observed_usage_and_unknown_usage_stays_charged() {
    let rig = Rig::ticked(1_000_000, 5, 5);
    let known = rig.reserve("e29-known").unwrap();
    let unknown = rig.reserve("e29-unknown").unwrap();
    rig.control.settle_egress(known, Some((100, 10)));
    rig.control.settle_egress(unknown, None);
    let rows = rig.rows();
    // 100 × 2 + 10 × 3, by the row's own rates.
    assert_eq!(
        rows[0],
        (
            "e29-known".into(),
            "reviewer-cli".into(),
            5_000,
            Some(230),
            "settled".into()
        )
    );
    assert_eq!(
        rows[1],
        (
            "e29-unknown".into(),
            "reviewer-cli".into(),
            5_000,
            None,
            "unknown".into()
        )
    );
    assert_eq!(rig.spend("reviewer-cli"), 230 + 5_000);
    // A settled count that overflows the weighted sum is unknown, never an understated figure.
    let huge = Price {
        in_per_1k: u64::MAX,
        ..price()
    };
    let overflow = rig
        .control
        .reserve_egress("e29-huge", "reviewer-cli", 4242, huge, 5_000)
        .unwrap();
    rig.control.settle_egress(overflow, Some((u32::MAX, 0)));
    let state = |id: &str| rig.rows().into_iter().find(|row| row.0 == id).unwrap().4;
    assert_eq!(state("e29-known"), "settled");
    assert_eq!(state("e29-huge"), "unknown");
}

#[test]
fn a_release_frees_the_slot_and_the_reservation_but_never_the_admission() {
    let rig = Rig::ticked(1_000_000, 1, 1);
    let attempt = rig.reserve("e29-rel").unwrap();
    assert_eq!(rig.spend("reviewer-cli"), 5_000);
    rig.control.release_egress(attempt);
    let rows = rig.rows();
    assert_eq!(rows[0].4, "not_dispatched");
    assert_eq!(rows[0].3, Some(0));
    assert_eq!(
        rig.spend("reviewer-cli"),
        0,
        "a release drops the reservation from spend"
    );
    // The slot is free (C = 1) but the one admission (K = 1) is used up until the next renewal.
    assert_eq!(rig.reserve("e29-rel2").err(), Some("budget_admissions"));
    rig.control.tick().unwrap();
    assert!(rig.reserve("e29-rel3").is_ok());
}

#[test]
fn the_router_still_refuses_with_its_own_codes_after_the_extraction() {
    // The router suites are the gate; this pair pins the two refusals that now pass through the
    // shared function and the `Attempt` they admit.
    let rig = Rig::ticked(1_000_000, 1, 5);
    let admitted = rig
        .control
        .admit("local", &router_request())
        .unwrap()
        .unwrap();
    assert!(
        admitted.id().starts_with("at-"),
        "the router mints its own id"
    );
    let refusal = rig.control.admit("local", &router_request()).err().unwrap();
    assert_eq!(router_refusal(refusal), "budget_admissions");
    let rows = rig.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].1, "ops-spirit");
    assert_eq!(rows[0].4, "reserved");
}
