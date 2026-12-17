#![forbid(unsafe_code)]
#![cfg(feature = "network")]

//! Story 26.1 — overlapping Workers keep their own actor and their own budget.
//!
//! The fan-out runs each Worker as its own Spirit at its own pid (`WorkerSupervisor::bind`
//! hands out `worker`, `worker-2`, … from an atomic sequence), so two overlapping subjects are
//! two pids. These vectors overlap two such subjects THROUGH the production paths a Worker's
//! admission and spend use, on real threads released by one barrier (no sleeps, no timing):
//!
//! * `overlap_respects_actor` — the governed mint (`issue_enterprise_governed_capability`, the
//!   Worker's spawn-token path) for a permitted and a PDP-denied subject at once: the permitted
//!   one is issued exactly once to its own pid, the denied one never, and the PDP was asked
//!   about each subject's OWN pid. The PDP is scripted per pid and records every request; the
//!   kernel registry, mediation and the governed mint are production.
//! * `overlap_charges_owner` — the 24.6 `BudgetControl` for two budgeted subjects with distinct
//!   limits at once, one at its outstanding bound: each reservation, refusal and settlement lands
//!   on its owner's ledger rows and never on a sibling's.
//!
//! Plants (one site each; NOT applied here — run against a green baseline, restore by hash):
//! * **P9 (denial)** `worker_spawn.rs`, `GovernedMintError::refuses_spawn`:
//!   `Self::SsoAssertionMissing(_) | Self::PdpDenied(_) => refuse_governance_denial,` → `=> false,`.
//!   Red: `overlap_respects_actor` (the denied subprocess would start).
//! * **P5 (authority)** `worker_spawn.rs`, `issue_governed_capability`:
//!   `None => pdp.evaluate_issuance(spirit_pid,` → `None => pdp.evaluate_issuance(1,`.
//!   Red: `overlap_respects_actor` (the PDP is asked about another subject's pid).
//! * **P6 (budget)** `budget_control.rs`, `admit`: `.budget_reserve(&id, &spirit, &window, pid,`
//!   → `.budget_reserve(&id, "worker", &window, pid,`. Red: `overlap_charges_owner`
//!   (`worker-2`'s reservation is charged to `worker`).

use std::collections::HashMap;
use std::sync::{Arc, Barrier, Mutex};
use std::time::Duration;

use maos_bin::budget_control::{BudgetControl, Resolver};
use maos_bin::budget_deny::DenyPublisher;
use maos_bin::budget_policy::BudgetPolicy;
use maos_bin::enterprise_pdp_runtime::EnterprisePdpRuntime;
use maos_bin::worker_spawn::{issue_enterprise_governed_capability, GovernedMintError};
use maos_domain::approval_hold::HoldClock;
use maos_domain::invariants::i1::{CapabilityToken, IntentClass, Scope, TokenId};
use maos_domain::invariants::i9::SandboxTier;
use maos_domain::ports::inference::{
    InferenceOptions, InferenceRequest, InferenceResponse, ProviderAttribution, StopReason,
    TokenUsage,
};
use maos_domain::ports::{
    PolicyDecisionError, PolicyDecisionPort, PolicyDecisionRequest, PolicyVerdict,
};
use maos_kernel_core::capability::{
    cap_audit,
    cap_policy::{decision::TrustTier, ManifestCapabilityScope, PolicyTable},
    cap_quota::{CapQuotaTracker, IssuanceQuota, QuotaClock},
    cap_tokens::Ed25519SigningKey,
    CapabilityRegistryAdapter, WorkingMemoryStore,
};
use maos_providers::ProviderError;

const PERMITTED: u32 = 101;
const DENIED: u32 = 102;

/// Verdicts scripted per subject pid; every request is recorded as `(pid, capability key)`.
#[derive(Default)]
struct PerSubjectPdp {
    seen: Mutex<Vec<(u32, String)>>,
}

impl PolicyDecisionPort for PerSubjectPdp {
    fn load_policy(&self, _: &str) -> Result<(), PolicyDecisionError> {
        Ok(())
    }
    fn evaluate(
        &self,
        requests: &[PolicyDecisionRequest],
    ) -> Result<Vec<PolicyVerdict>, PolicyDecisionError> {
        let mut seen = self.seen.lock().unwrap();
        Ok(requests
            .iter()
            .map(|request| {
                seen.push((request.spirit_pid, request.capability_key.clone()));
                if request.spirit_pid == DENIED {
                    PolicyVerdict::Deny
                } else {
                    PolicyVerdict::Allow
                }
            })
            .collect())
    }
    fn is_healthy(&self) -> bool {
        true
    }
}

#[derive(Debug)]
struct Frozen;

impl QuotaClock for Frozen {
    fn now_ns(&self) -> u64 {
        0
    }
}

fn registry() -> (
    CapabilityRegistryAdapter,
    Box<dyn std::any::Any + Send + Sync>,
) {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let policy = Arc::new(PolicyTable::new());
    policy.inner().rcu(|old| {
        let mut next = (**old).clone();
        for pid in [PERMITTED, DENIED] {
            next.manifest_scopes.insert(
                pid,
                ManifestCapabilityScope {
                    scopes: vec![Scope::LoomRead],
                    declared_tier: SandboxTier::T3,
                    trust_tier: TrustTier::Verified,
                },
            );
        }
        Arc::new(next)
    });
    let (sender, receiver) = cap_audit::channel();
    let registry = CapabilityRegistryAdapter::new(
        Arc::new(maos_kernel_core::api::RingCryptoProvider),
        Ed25519SigningKey::new([0x26; 32]),
        0x26_01,
        policy,
        sender,
        CapQuotaTracker::with_clock(
            IssuanceQuota {
                budget_per_window: 4,
                window: Duration::from_secs(3600),
            },
            Arc::new(Frozen),
        ),
        Arc::new(WorkingMemoryStore::new()),
        Arc::new(maos_kernel_core::telemetry::TelemetryStreamAdapter::new(10)),
    );
    (registry, Box::new(receiver))
}

#[test]
fn overlap_respects_actor() {
    let (registry, _audit) = registry();
    let pdp = Arc::new(PerSubjectPdp::default());
    let runtime = EnterprisePdpRuntime::new(
        Arc::clone(&pdp) as Arc<dyn PolicyDecisionPort>,
        Arc::new(PolicyTable::new()),
        Duration::from_secs(30),
        Duration::from_secs(300),
    )
    .expect("a valid PDP runtime");
    let barrier = Barrier::new(2);
    let mint = |pid: u32| {
        barrier.wait();
        issue_enterprise_governed_capability(
            &registry,
            None,
            Some(&runtime),
            pid,
            Scope::LoomRead,
            60,
            [0; 32],
            IntentClass::Standard,
        )
    };
    let (permitted, denied) = std::thread::scope(|scope| {
        let a = scope.spawn(|| mint(PERMITTED));
        let b = scope.spawn(|| mint(DENIED));
        (a.join().unwrap(), b.join().unwrap())
    });
    let token = permitted.expect("the permitted subject is issued");
    assert_eq!(
        token.spirit_pid, PERMITTED,
        "the token is bound to its own subject"
    );
    assert!(
        matches!(denied, Err(GovernedMintError::PdpDenied(_))),
        "the denied subject is refused, not issued under its sibling's context: {denied:?}"
    );
    // The fleet admission's mode (`true`): the denied subject's spawn is REFUSED before any
    // subprocess starts, the permitted one is not; with the local fallback (`false`) the same
    // denial would proceed tokenless.
    let denial = denied.as_ref().err();
    let started: Vec<u32> = [
        (PERMITTED, false),
        (
            DENIED,
            denial.is_some_and(|error| error.refuses_spawn(true)),
        ),
    ]
    .into_iter()
    .filter(|(_, refused)| !refused)
    .map(|(pid, _)| pid)
    .collect();
    assert_eq!(
        started,
        vec![PERMITTED],
        "the denied subprocess never starts"
    );
    assert!(
        !GovernedMintError::PdpDenied(String::new()).refuses_spawn(false),
        "the local fallback is the posture a fleet admission must not take"
    );
    assert!(GovernedMintError::SsoAssertionMissing(String::new()).refuses_spawn(true));
    // Round 2: an identity-persistence / mediation failure after minting refuses in refuse mode
    // (no host-grant launch without the identity row); only the absent policy grant proceeds.
    assert!(
        GovernedMintError::Mediation("identity.asserted persist failed".into()).refuses_spawn(true)
    );
    assert!(!GovernedMintError::Mediation(String::new()).refuses_spawn(false));
    assert!(!GovernedMintError::KernelPolicyDenied.refuses_spawn(true));
    let mut seen = pdp.seen.lock().unwrap().clone();
    seen.sort();
    assert_eq!(
        seen,
        vec![
            (PERMITTED, "loom.read".to_owned()),
            (DENIED, "loom.read".to_owned())
        ],
        "each subject was evaluated once, under its own pid"
    );
}

// ── budgets ──────────────────────────────────────────────────────────────────────────────────

const WALL_NS: u64 = 1_700_000_000_000_000_000;

struct FixedClock;

impl HoldClock for FixedClock {
    fn mono_ns(&self) -> u64 {
        0
    }
    fn wall_ns(&self) -> u64 {
        WALL_NS
    }
}

fn request(pid: u32) -> InferenceRequest {
    let mut options = InferenceOptions::default();
    options.max_tokens = 100;
    InferenceRequest::new(
        pid,
        CapabilityToken::new(TokenId([pid as u8; 16]), pid, u64::MAX, [0; 64]),
        "hello".into(),
        options,
        Some("local".into()),
        Vec::new(),
    )
}

fn refusal<T>(result: Result<T, ProviderError>) -> String {
    match result {
        Err(ProviderError::ProviderRejected {
            status: 503, body, ..
        }) => body,
        Err(other) => panic!("expected a 503 refusal, got {other:?}"),
        Ok(_) => panic!("expected a 503 refusal, got an admission"),
    }
}

#[test]
fn overlap_charges_owner() {
    let dir = tempfile::TempDir::new().expect("temp dir");
    let path = dir.path().join("transparency.sqlite");
    let log = Arc::new(
        maos_kernel_core::iac::transparency_log::TransparencyLogAdapter::open(&path, 7)
            .expect("open the ledger"),
    );
    // Distinct limits; one outstanding attempt per subject at a time.
    let policy = Arc::new(
        BudgetPolicy::parse(
            &serde_json::json!({
                "version": 1, "delta_ms": 1000, "max_admissions": 10, "max_outstanding": 1,
                "max_attempt_micro_usd": 1_000_000_000u64,
                "prices": [{"provider": "local", "model": "m", "in_micro_per_1k": 1000,
                            "out_micro_per_1k": 1000, "max_input_tokens": 1000,
                            "default": true}],
                "budgets": [{"spirit": "worker", "limit_micro_usd": 5_000},
                            {"spirit": "worker-2", "limit_micro_usd": 90_000}],
            })
            .to_string(),
        )
        .expect("a valid policy"),
    );
    let control = BudgetControl::open(
        policy,
        Arc::clone(&log),
        Arc::new(FixedClock),
        1,
        Arc::new(PolicyTable::new()),
        Arc::new(DenyPublisher::default()),
    )
    .expect("open the controller");
    let owners: HashMap<u32, &'static str> = HashMap::from([(11, "worker"), (12, "worker-2")]);
    let pids: HashMap<&'static str, u32> = owners.iter().map(|(pid, id)| (*id, *pid)).collect();
    control.set_resolver(Resolver {
        instance_of: Box::new(move |pid| owners.get(&pid).map(|id| ((*id).to_owned(), 1))),
        pid_of: Box::new(move |id| pids.get(id).copied()),
    });
    control.tick().expect("the first tick opens both epochs");

    let barrier = Barrier::new(2);
    let (first, second) = std::thread::scope(|scope| {
        // `worker` admits twice: its second attempt hits ITS outstanding bound.
        let first = scope.spawn(|| {
            barrier.wait();
            let held = control
                .admit("local", &request(11))
                .expect("admitted")
                .expect("metered");
            let refused = refusal(control.admit("local", &request(11)));
            (held, refused)
        });
        // `worker-2` admits once, concurrently.
        let second = scope.spawn(|| {
            barrier.wait();
            control
                .admit("local", &request(12))
                .expect("admitted")
                .expect("metered")
        });
        (first.join().unwrap(), second.join().unwrap())
    });
    let (held, refused) = first;
    assert_eq!(refused, "budget_outstanding", "worker is at its own bound");
    // worker's settlement releases ITS outstanding slot only; worker-2's attempt stays reserved.
    let response = InferenceResponse {
        text: "ok".into(),
        stop_reason: StopReason::StopSequence,
        usage: TokenUsage {
            input_tokens: 10,
            output_tokens: 10,
            reasoning_tokens: None,
        },
        provider_attribution: ProviderAttribution {
            provider_id: "local".into(),
            endpoint_url: "http://localhost".into(),
            model_id: Some("m".into()),
        },
        applied: Default::default(),
    };
    control.settle(held, &Ok(response));
    assert_eq!(
        refusal(control.admit("local", &request(12))),
        "budget_outstanding",
        "worker's settlement did not free worker-2's slot"
    );
    control
        .admit("local", &request(11))
        .expect("worker's slot was freed by its own settlement")
        .expect("metered");
    drop(second);

    let db = rusqlite::Connection::open(&path).expect("open the ledger read side");
    let mut rows: Vec<(String, String, i64, Option<i64>)> = db
        .prepare(
            "SELECT subject, state, reserved_num, settled_num FROM budget_attempt \
             ORDER BY subject, rowid",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    rows.sort();
    // Each attempt is owned by the subject that made it: `worker` holds one settled attempt (at
    // ITS usage) and one fresh reservation, `worker-2` its one never-settled reservation.
    let liability = 1_100_000;
    assert_eq!(
        rows,
        [
            ("worker".to_owned(), "reserved".to_owned(), liability, None),
            (
                "worker".to_owned(),
                "settled".to_owned(),
                liability,
                Some(20_000)
            ),
            (
                "worker-2".to_owned(),
                "reserved".to_owned(),
                liability,
                None
            ),
        ]
    );
    // Distinct reservations are each held by their owner, not pooled.
    let limits: Vec<(String, i64)> = db
        .prepare("SELECT subject, limit_micro FROM budget_limit ORDER BY subject")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        limits,
        [
            ("worker".to_owned(), 5_000),
            ("worker-2".to_owned(), 90_000)
        ]
    );
}
