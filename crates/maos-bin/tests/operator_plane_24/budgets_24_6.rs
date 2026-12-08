//! Story 24.6 (FR73, NFR-Cost-2) — budgets as policy, on the epic's single hermetic exit.
//!
//! # What is real
//! The production listener, door, admission and shipped `maosctl budget override`; the real
//! `BudgetControl` + `GuardedProvider` composed into a real `MultiProviderRouter` behind the real
//! `InferencePortAdapter` (the production wiring `guard_providers` that `main` uses); the real
//! capability issuer and policy table; the real SQLite ledger and Approval Decision Log.
//!
//! # What is scripted
//! A local provider (no network, no credentials) whose usage, failures and in-flight timing are
//! scripted, and the controller's clock (monotonic reading + a fixed wall month). Driver
//! invocations are counted at the provider itself; a port-entry counter is not evidence.
//!
//! # Plants (one site each; NOT applied here — run against a green baseline, restore by hash)
//! * **P1 (AC1)** `budget_deny.rs`, `publish`: delete the `for pid in &sources.budget {…}` loop.
//!   Red: `ac1_…` (the fresh mint succeeds).
//! * **P2 (AC1)** `budget_control.rs`, `admit`: `self.log.budget_halted(&spirit, &window).unwrap_or(true)`
//!   → `false`. Red: `ac1_…` (the held token reaches the driver).
//! * **P3 (AC3)** `admit`: `Some(start) if now.saturating_sub(start) < self.policy.delta_ns => {}`
//!   → `Some(_) => {}`. Red: `ac3_…` (the retry reaches the driver after expiry).
//! * **P4 (AC3)** `admit`: `if epoch.admitted >= self.policy.max_admissions {` → `if false {`.
//!   Red: `ac3_…` (rapid sequential completions exceed K).
//! * **P5 (AC2)** `override_limit`: insert `self.deny.set_budget(&self.table, BTreeSet::new());`
//!   before `self.log.budget_override(`. Red: `ac2_…` (the failed audit write exposes the release).
//! * **P6 (AC1)** `tick`: `spend > u128::from(limit) * 1_000` → `>=`. Red: `ac1_equality…`.
//! * **P7 (AC3)** `settle`: `actual` for a failed attempt: `.budget_settle(&attempt.id, actual)`
//!   → `.budget_settle(&attempt.id, actual.or(Some(0)))`. Red: `ac3_…` (unknown spend refunded).
//! * **P8 (AC2)** `budget_ledger.rs`, `budget_override`: `if version as u64 != expected_version {`
//!   → `if false {`. Red: `ac2_…` (same-version race advances twice).

use super::*;

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex as StdMutex;

use maos_bin::budget_control::{guard_providers, BudgetControl, Resolver};
use maos_bin::budget_deny::DenyPublisher;
use maos_bin::budget_policy::BudgetPolicy;
use maos_domain::approval_hold::HoldClock;
use maos_domain::invariants::i1::{CapabilityToken, IntentClass, Scope};
use maos_domain::invariants::i4::ApprovalDecision;
use maos_domain::ports::inference::{
    InferenceError, InferenceOptions, InferencePort, InferenceRequest, InferenceResponse,
    ProviderAttribution, StopReason, TokenUsage,
};
use maos_kernel_core::inference::router::MultiProviderRouter;
use maos_kernel_core::inference::InferencePortAdapter;
use maos_kernel_core::telemetry::iac_rt::IacRtMetrics;
use maos_providers::{Provider, ProviderError};

const WALL_BASE_NS: u64 = 1_700_000_000_000_000_000; // 2023-11
const DELTA_NS: u64 = 1_000_000_000;
const HALT_PREFIX: &str = "bh-";

// ── scripted clock and provider ──────────────────────────────────────────────────────────────

#[derive(Default)]
struct BClock(AtomicU64);

impl BClock {
    fn set(&self, ns: u64) {
        self.0.store(ns, Ordering::SeqCst);
    }
    fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

impl HoldClock for BClock {
    fn mono_ns(&self) -> u64 {
        self.now()
    }
    fn wall_ns(&self) -> u64 {
        WALL_BASE_NS + self.now()
    }
}

#[derive(Clone, Copy)]
enum Behave {
    Ok(u32, u32),
    Err503,
}

struct Local {
    clock: Arc<BClock>,
    calls: AtomicUsize,
    stamps: StdMutex<Vec<u64>>,
    script: StdMutex<VecDeque<Behave>>,
    on_enter: StdMutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

impl Local {
    fn count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
    fn script(&self, items: &[Behave]) {
        *self.script.lock().unwrap() = items.iter().copied().collect();
    }
}

impl Provider for Local {
    fn complete(&self, _req: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.stamps.lock().unwrap().push(self.clock.now());
        if let Some(hook) = self.on_enter.lock().unwrap().as_ref() {
            hook();
        }
        match self
            .script
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Behave::Ok(1000, 1000))
        {
            Behave::Err503 => Err(ProviderError::ProviderRejected {
                status: 503,
                body: "local unavailable".into(),
            }),
            Behave::Ok(input, output) => Ok(InferenceResponse {
                text: "ok".into(),
                stop_reason: StopReason::StopSequence,
                usage: TokenUsage {
                    input_tokens: input,
                    output_tokens: output,
                },
                provider_attribution: ProviderAttribution {
                    provider_id: "local".into(),
                    endpoint_url: "http://localhost".into(),
                    model_id: Some("m".into()),
                },
            }),
        }
    }
}

// ── the rig ──────────────────────────────────────────────────────────────────────────────────

fn policy_json(limit: u64, k: u32, c: u32, m: u64, in_price: u64, out_price: u64) -> String {
    json!({
        "version": 1, "delta_ms": 1000, "max_admissions": k, "max_outstanding": c,
        "max_attempt_micro_usd": m,
        "prices": [{"provider":"local","model":"m","in_micro_per_1k":in_price,
                    "out_micro_per_1k":out_price,"default":true}],
        "budgets": [{"spirit": SPIRIT, "limit_micro_usd": limit}],
    })
    .to_string()
}

struct Bud {
    p: Plane,
    time: Arc<BClock>,
    ctl: Arc<BudgetControl>,
    publisher: Arc<DenyPublisher>,
    port: Arc<InferencePortAdapter>,
    local: Arc<Local>,
    pid: u32,
    token: CapabilityToken,
    policy: Arc<BudgetPolicy>,
}

impl Bud {
    fn new(p: Plane, policy_text: &str) -> Self {
        let pid = p.scheduler.resolve_pid(SPIRIT).expect("pid");
        // hello-spirit also declares the `local` inference scope.
        p.world.policy.mutate(|inner| {
            inner
                .manifest_scopes
                .get_mut(&pid)
                .expect("admitted")
                .scopes
                .push(Scope::ProviderInfer {
                    provider: "local".into(),
                });
        });
        let time = Arc::new(BClock::default());
        let policy = Arc::new(BudgetPolicy::parse(policy_text).expect("valid policy"));
        let publisher = Arc::new(DenyPublisher::default());
        let ctl = BudgetControl::open(
            policy.clone(),
            Arc::clone(&p.world.transparency_log),
            time.clone(),
            BOOT,
            Arc::clone(&p.world.policy),
            publisher.clone(),
        )
        .expect("open the ledger");
        Self::bind(&ctl, &p);
        p.door.set_budget_control(ctl.clone());
        let local = Arc::new(Local {
            clock: time.clone(),
            calls: AtomicUsize::new(0),
            stamps: StdMutex::default(),
            script: StdMutex::default(),
            on_enter: StdMutex::default(),
        });
        let mut drivers: BTreeMap<String, Arc<dyn Provider>> =
            BTreeMap::from([("local".to_owned(), local.clone() as Arc<dyn Provider>)]);
        guard_providers(&mut drivers, &ctl);
        let router = Arc::new(MultiProviderRouter::new(drivers, Some("local".into())));
        let port = Arc::new(InferencePortAdapter::new(
            router,
            Arc::clone(&p.world.capability),
            Arc::clone(&p.world.transparency_log),
            Arc::new(IacRtMetrics::new()),
        ));
        let token = Self::mint(&p, pid).expect("the first mint is allowed");
        Self {
            p,
            time,
            ctl,
            publisher,
            port,
            local,
            pid,
            token,
            policy,
        }
    }

    fn bind(ctl: &Arc<BudgetControl>, p: &Plane) {
        let (scbs, sched) = (p.scheduler.scbs(), Arc::clone(&p.scheduler));
        ctl.set_resolver(Resolver {
            instance_of: Box::new(move |pid| {
                scbs.read()
                    .ok()?
                    .get(&pid)
                    .map(|scb| (scb.spirit_id.clone(), scb.boot_nonce))
            }),
            pid_of: Box::new(move |spirit| sched.resolve_pid(spirit)),
        });
    }

    fn mint(
        p: &Plane,
        pid: u32,
    ) -> Result<CapabilityToken, maos_domain::ports::capability::CapError> {
        p.world.capability.issue_with_mediation(
            pid,
            Scope::ProviderInfer {
                provider: "local".into(),
            },
            300,
            [0; 32],
            IntentClass::Standard,
        )
    }

    fn call(
        &self,
        max_tokens: u32,
        fallbacks: &[&str],
    ) -> Result<InferenceResponse, InferenceError> {
        let mut options = InferenceOptions::default();
        options.max_tokens = max_tokens;
        self.port.complete(InferenceRequest::new(
            self.pid,
            self.token.clone(),
            "hello".into(),
            options,
            Some("local".into()),
            fallbacks.iter().map(|id| (*id).to_owned()).collect(),
        ))
    }

    fn refused_with(&self, result: Result<InferenceResponse, InferenceError>, code: &str) {
        match result {
            Err(InferenceError::ProviderRejected {
                status: 503,
                message,
            }) => {
                assert_eq!(message, code)
            }
            other => panic!("expected 503 {code}, got {other:?}"),
        }
    }

    /// `(state, reserved, settled)` of every ledger attempt, oldest first.
    fn attempts(&self) -> Vec<(String, i64, Option<i64>)> {
        let db = self.p.db();
        let mut statement = db
            .prepare("SELECT state, reserved_num, settled_num FROM budget_attempt ORDER BY rowid")
            .unwrap();
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn limit_row(&self) -> (i64, i64) {
        self.p
            .db()
            .query_row("SELECT limit_micro, version FROM budget_limit", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap()
    }

    /// The committed override decision rows (not the admission journal).
    fn approvals(&self) -> Vec<ApprovalDecision> {
        self.p
            .approvals()
            .into_iter()
            .filter(|r| {
                r.reasoning
                    .as_deref()
                    .is_some_and(|t| t.starts_with("budget halt"))
            })
            .collect()
    }

    fn halts(&self, who: Option<&str>) -> Reply {
        call(&self.p, "GET", "/v1/budgets", who, "")
    }

    /// Cross the limit with priced frames: two admitted calls, a tick, a third, a tick.
    fn breach(&self) -> String {
        self.ctl.tick().unwrap();
        self.call(1000, &[]).expect("within budget");
        self.call(1000, &[]).expect("within budget");
        self.ctl.tick().unwrap();
        self.call(1000, &[])
            .expect("within budget until the tick sees it");
        self.ctl.tick().unwrap();
        let pending = self.ctl.pending().unwrap();
        assert_eq!(pending.len(), 1, "{pending:?}");
        pending[0].halt_id.clone()
    }

    fn deny_pids(&self) -> Vec<u32> {
        let mut pids: Vec<u32> = self
            .p
            .world
            .policy
            .inner()
            .load_full()
            .operator_policy
            .per_spirit_capability_deny
            .iter()
            .filter(|(_, keys)| keys.contains("provider.infer"))
            .map(|(pid, _)| *pid)
            .collect();
        pids.sort_unstable();
        pids
    }
}

fn any_resource(who: &OperatorPrincipal, action: &str, kind: &str) -> String {
    format!(
        "permit(principal == Operator::Actor::\"{}\", action == Operator::Action::\"{action}\", \
         resource) when {{ context.resource_kind == \"{kind}\" }};\n",
        who.key()
    )
}

fn override_permit(who: &OperatorPrincipal) -> String {
    permit(who, "budget.override", &format!("budget:{SPIRIT}"))
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// AC1 — priced breach: per-Spirit deny, one pending halt, no further provider invocation
// ═════════════════════════════════════════════════════════════════════════════════════════════

/// AC1 — frames priced at 400 micro-USD each (an independent integer oracle) against a 1,000
/// limit: two calls and a tick stay within; the third crosses; the tick opens exactly ONE pending
/// budget halt (its own `bh-` namespace) and publishes the deny for the one Spirit. A fresh mint
/// is denied; the token minted before the breach is refused at the next attempt and the driver
/// is never reached; a PDP republish does not drop the budget deny; a lost publication is
/// rebuilt from the ledger by a restarted controller; a repeated tick opens no second halt.
///
/// **Plants:** P1, P2 (module doc).
#[test]
fn ac1_a_priced_breach_denies_mints_and_dispatch_and_opens_one_halt() {
    let h = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(1000, 2, 2, 1000, 100, 300),
    );
    let oracle = |frames: u64| frames * (1000 * 100 + 1000 * 300) / 1000; // micro-USD
    assert_eq!(oracle(3), 1200);
    let halt = h.breach();
    assert!(halt.starts_with(HALT_PREFIX) && halt.len() == 35, "{halt}");
    assert_eq!(h.local.count(), 3);
    let row = &h.ctl.pending().unwrap()[0];
    assert_eq!(
        (
            row.spend_micro_usd,
            row.limit_micro_usd,
            row.version,
            row.spirit_id.as_str()
        ),
        (oracle(3), 1000, 1, SPIRIT)
    );
    h.ctl.tick().unwrap();
    assert_eq!(
        h.ctl.pending().unwrap().len(),
        1,
        "one halt per breach episode"
    );

    // The projection: id, target, state, version and the ONLY verb link.
    let reply = h.halts(Some(&h.p.t.alice));
    assert_eq!(reply.status, 200, "{}", reply.body);
    let listed = &reply.json()["pending"][0];
    assert_eq!(listed["halt_id"], halt.as_str());
    assert_eq!(listed["target"], format!("budget:{SPIRIT}"));
    assert_eq!(listed["state"], "pending");
    assert_eq!(listed["version"], 1);
    assert_eq!(
        listed["links"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        ["override"]
    );

    // Fresh mint: denied by the published budget deny; only this pid is under it.
    assert!(Bud::mint(&h.p, h.pid).is_err(), "fresh mint must be denied");
    assert_eq!(h.deny_pids(), vec![h.pid]);
    // The held token: refused at the attempt, the driver untouched.
    let before = h.local.count();
    h.refused_with(h.call(1000, &[]), "budget_halted");
    assert_eq!(h.local.count(), before, "no subsequent provider invocation");

    // A PDP republish while the budget is active keeps the union.
    h.publisher.set_pdp(
        &h.p.world.policy,
        ["fs.write".to_owned()].into(),
        std::collections::HashMap::from([(h.pid + 1000, ["net.https".to_owned()].into())]),
    );
    assert!(
        Bud::mint(&h.p, h.pid).is_err(),
        "the budget deny survived the PDP write"
    );
    assert_eq!(h.deny_pids(), vec![h.pid]);

    // A publication lost between the durable halt and the policy table is rebuilt from the
    // ledger before serving.
    h.publisher
        .set_budget(&h.p.world.policy, Default::default());
    assert!(
        Bud::mint(&h.p, h.pid).is_ok(),
        "the lost publication left the table open"
    );
    let publisher = Arc::new(DenyPublisher::default());
    let restarted = BudgetControl::open(
        h.policy.clone(),
        Arc::clone(&h.p.world.transparency_log),
        h.time.clone(),
        BOOT + 1,
        Arc::clone(&h.p.world.policy),
        publisher,
    )
    .unwrap();
    Bud::bind(&restarted, &h.p);
    assert!(
        Bud::mint(&h.p, h.pid).is_err(),
        "the restart restored the restrictive state"
    );
    assert_eq!(
        restarted.pending().unwrap().len(),
        1,
        "a restart opens no second halt"
    );
}

/// AC1 — strict `spend > limit`: exactly the limit is not a breach, one numerator unit above is
/// (weighted numerator against `1000 × limit`, no intermediate rounding).
///
/// **Plant:** P6.
#[test]
fn ac1_equality_is_not_a_breach_and_one_unit_above_is() {
    // price: 1 micro-USD per 1,000 input tokens, free output; limit 2 micro-USD = 2,000 numerator.
    let h = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(2, 4, 4, 1000, 1, 0),
    );
    h.ctl.tick().unwrap();
    h.local
        .script(&[Behave::Ok(1000, 0), Behave::Ok(1000, 0), Behave::Ok(1, 0)]);
    h.call(10, &[]).unwrap();
    h.call(10, &[]).unwrap();
    h.ctl.tick().unwrap();
    assert!(
        h.ctl.pending().unwrap().is_empty(),
        "spend == limit is not a breach"
    );
    h.call(10, &[]).unwrap();
    h.ctl.tick().unwrap();
    assert_eq!(
        h.ctl.pending().unwrap().len(),
        1,
        "one unit above the limit is"
    );
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// AC2 — an authorized override raises the budget and writes the approval row
// ═════════════════════════════════════════════════════════════════════════════════════════════

/// AC2 — an ordinary-halt resolver without budget authority cannot resolve the budget halt
/// (neither `authorized_override` on its id nor the budget verb); the shared bearer is refused
/// even under an explicit permit; a forged actor field is refused; none of them changes the
/// pending halt, the limit, the deny or the approvals. A failed approval write leaves the deny
/// ACTIVE (checked at the issuer and the driver, not the HTTP status). The permitted operator's
/// override commits one approval (identity, intent, subject, old/new limit, versions) and only
/// then frees headroom; same-version races advance the version once; a coincident PDP deny
/// survives; a restart restores the decision, not a second increment.
///
/// **Plants:** P5, P8.
#[test]
fn ac2_only_the_authorized_budget_verb_raises_the_limit_after_a_durable_approval() {
    let policy = [
        override_permit(&alice()),
        any_resource(&bob(), "halt.resolve", "halt"),
    ]
    .concat();
    let h = Bud::new(Plane::sso(policy), &policy_json(1000, 2, 2, 1000, 100, 300));
    let halt = h.breach();
    let (alice_jwt, bob_jwt) = (h.p.t.alice.clone(), h.p.t.bob.clone());
    let unchanged = |what: &str| {
        assert_eq!(h.ctl.pending().unwrap().len(), 1, "{what}: still pending");
        assert_eq!(h.limit_row(), (1000, 1), "{what}: limit unchanged");
        assert!(Bud::mint(&h.p, h.pid).is_err(), "{what}: deny active");
        assert!(h.approvals().is_empty(), "{what}: no approval");
    };

    // The ordinary resolver (permitted for `halt.resolve`) tries its verb on the budget id...
    let body = json!({"spirit_id": SPIRIT, "resolution": "authorized_override", "rationale": "ok"});
    let ordinary = post_as(
        &h.p,
        &format!("/v1/halts/{halt}/resolve"),
        Some(&bob_jwt),
        &body.to_string(),
    );
    assert_ne!(
        ordinary.status, 200,
        "an ordinary resolver must not resolve a budget halt: {}",
        ordinary.body
    );
    unchanged("ordinary halt resolution");
    // ...and the budget verb directly, without that permission.
    let direct = h.p.ctl(
        Some(&bob_jwt),
        &[
            "budget",
            "override",
            SPIRIT,
            "--halt",
            &halt,
            "--limit",
            "5000",
            "--expected-version",
            "1",
            "--intent",
            "no",
        ],
    );
    direct.exit(77);
    assert!(
        direct.stderr.contains("operator_forbidden"),
        "{}",
        direct.text()
    );
    unchanged("budget verb without permission");
    // The projection tells the two apart: Bob sees no budget row, Alice the override link only.
    assert_eq!(h.halts(Some(&bob_jwt)).json(), json!({"pending": []}));
    // A forged human name rides in no field.
    let forged = json!({"halt_id": halt, "new_limit_micro_usd": 5000, "expected_version": 1,
                        "intent": "x", "actor": "operator:sso:1:i:alice"});
    let reply = post_as(
        &h.p,
        &format!("/v1/budgets/{SPIRIT}/override"),
        Some(&alice_jwt),
        &forged.to_string(),
    );
    assert_eq!(reply.status, 400, "{}", reply.body);
    unchanged("forged actor field");

    // A failing approval write: no relief anywhere (issuer and driver, not just the status).
    h.p.db()
        .execute_batch(
            "CREATE TRIGGER fail_budget_rows BEFORE INSERT ON approval_decision_log \
             WHEN NEW.reasoning LIKE 'budget halt%' BEGIN SELECT RAISE(ABORT, 'injected'); END;",
        )
        .unwrap();
    let args = |limit: &str, version: &str| {
        [
            "budget",
            "override",
            SPIRIT,
            "--halt",
            &halt,
            "--limit",
            limit,
            "--expected-version",
            version,
            "--intent",
            "raise for the launch",
        ]
        .map(str::to_owned)
    };
    let run = |a: [String; 11], jwt: &str| {
        let refs: Vec<&str> = a.iter().map(String::as_str).collect();
        h.p.ctl(Some(jwt), &refs)
    };
    // A stale version is refused and changes nothing.
    let stale = run(args("2000", "7"), &alice_jwt);
    stale.exit(1);
    assert!(
        stale.stderr.contains("budget_version_stale"),
        "{}",
        stale.text()
    );
    unchanged("stale version");
    let failed = run(args("2000", "1"), &alice_jwt);
    failed.exit(1);
    assert!(
        failed.stderr.contains("approval_log_failed"),
        "{}",
        failed.text()
    );
    unchanged("failed approval write");
    let before = h.local.count();
    h.refused_with(h.call(1000, &[]), "budget_halted");
    assert_eq!(h.local.count(), before);
    h.p.db()
        .execute_batch("DROP TRIGGER fail_budget_rows;")
        .unwrap();

    // A coincident PDP deny on the same key outlives the budget release.
    h.publisher.set_pdp(
        &h.p.world.policy,
        Default::default(),
        std::collections::HashMap::from([(h.pid, ["provider.infer".to_owned()].into())]),
    );
    // Same-version race: one winner, one conflict, the version advances once.
    let (first, second) = std::thread::scope(|scope| {
        let a = scope.spawn(|| run(args("2000", "1"), &alice_jwt));
        let b = scope.spawn(|| run(args("3000", "1"), &alice_jwt));
        (a.join().unwrap(), b.join().unwrap())
    });
    let codes = [first.code, second.code];
    assert!(
        codes.contains(&0) && codes.contains(&1),
        "{codes:?}\n{}\n{}",
        first.text(),
        second.text()
    );
    let (limit, version) = h.limit_row();
    assert_eq!(version, 2, "one increment");
    assert!(limit == 2000 || limit == 3000);

    // One approval row, identity + intent + subject + old/new + versions.
    let rows = h.approvals();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].actor, alice().key());
    assert_eq!(rows[0].intent, "raise for the launch");
    assert_eq!(rows[0].target, format!("budget:{SPIRIT}"));
    assert!(rows[0].decision);
    let why = rows[0].reasoning.as_deref().unwrap();
    assert!(
        why.contains(&halt) && why.contains("1000") && why.contains(&limit.to_string()),
        "{why}"
    );
    assert!(why.contains("version 1 -> 2"), "{why}");

    // Headroom exists only now; the PDP deny on the same key is still in force; clearing it
    // frees the Spirit and the guard admits again.
    assert!(h.ctl.pending().unwrap().is_empty());
    assert!(
        Bud::mint(&h.p, h.pid).is_err(),
        "the PDP deny outlives the budget release"
    );
    h.publisher
        .set_pdp(&h.p.world.policy, Default::default(), Default::default());
    assert!(Bud::mint(&h.p, h.pid).is_ok());
    h.call(1000, &[])
        .expect("new headroom admits the next attempt");

    // A restart restores the decision, not a second increment.
    let restarted = BudgetControl::open(
        h.policy.clone(),
        Arc::clone(&h.p.world.transparency_log),
        h.time.clone(),
        BOOT + 1,
        Arc::clone(&h.p.world.policy),
        Arc::new(DenyPublisher::default()),
    )
    .unwrap();
    Bud::bind(&restarted, &h.p);
    assert_eq!(h.limit_row(), (limit, 2));
    assert!(restarted.pending().unwrap().is_empty());
}

/// AC2 — a valid shared bearer under an explicit permit for the budget verb is refused with the
/// human-only denial journaled under the shared actor; nothing changes.
#[test]
fn ac2_a_shared_bearer_cannot_override_a_budget_even_with_a_permit() {
    let bearer = bearer_principal();
    let h = Bud::new(
        Plane::new(Posture::Off, override_permit(&bearer)),
        &policy_json(1000, 2, 2, 1000, 100, 300),
    );
    let halt = h.breach();
    let run = h.p.ctl_with(
        None,
        TOKEN,
        &[
            "budget",
            "override",
            SPIRIT,
            "--halt",
            &halt,
            "--limit",
            "5000",
            "--expected-version",
            "1",
            "--intent",
            "bearer",
        ],
    );
    run.exit(77);
    assert!(run.stderr.contains("operator_human_only"), "{}", run.text());
    assert_eq!(h.limit_row(), (1000, 1));
    assert_eq!(h.ctl.pending().unwrap().len(), 1);
    let last =
        h.p.decisions()
            .into_iter()
            .last()
            .expect("denial journaled");
    assert_eq!((last.actor, last.allowed), (bearer.projection(), false));
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// AC3 — the overshoot bound, stated and tested
// ═════════════════════════════════════════════════════════════════════════════════════════════

/// AC3 — with `Δ=1 s, K=2, C=1, M=1,000 micro-USD`: (1) a request whose fallback list repeats the
/// primary id enters the driver before the deadline; time crosses expiry while it is outstanding;
/// it fails retriably; the router reaches the retry guard, the guard refuses, the driver was
/// invoked exactly once and the first reservation stays charged as unknown spend; (2) with the
/// clock valid the positive retry control reaches the driver twice and consumes two admissions;
/// (3) rapid sequential completions stop at K without a tick; (4) a liability above M is refused
/// before the driver; (5) a second concurrent attempt beyond C is refused; (6) from a settled
/// tick at the limit, the worst-case excess is `K × M ≤ (C + K) × M` and the next attempt is
/// refused; (7) an attempt reserved by a process that died stays charged and a restarted
/// controller admits nothing before its first successful tick.
///
/// **Plants:** P3, P4, P7.
#[test]
fn ac3_the_overshoot_bound_holds_per_attempt() {
    // Output-only pricing: liability(max_tokens = 1000) = 1,000 × 1000 = M exactly.
    let h = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(10_000, 2, 1, 1000, 0, 1000),
    );
    let m_num = 1000 * 1000u64;

    // (1) repeated-ID retry across expiry.
    h.ctl.tick().unwrap();
    let (clock, started) = (h.time.clone(), h.time.now());
    *h.local.on_enter.lock().unwrap() = Some(Box::new(move || clock.set(started + DELTA_NS)));
    h.local.script(&[Behave::Err503, Behave::Ok(0, 1000)]);
    h.refused_with(h.call(1000, &["local"]), "budget_epoch_closed");
    assert_eq!(h.local.count(), 1, "exactly one actual driver invocation");
    assert_eq!(
        h.local.stamps.lock().unwrap().as_slice(),
        [started],
        "entered before the deadline"
    );
    assert_eq!(
        h.attempts(),
        vec![("unknown".to_owned(), m_num as i64, None)]
    );
    assert_eq!(
        h.p.world
            .transparency_log
            .budget_spend(SPIRIT, "2023-11")
            .unwrap(),
        u128::from(m_num),
        "the failed attempt's reservation stays charged"
    );
    *h.local.on_enter.lock().unwrap() = None;

    // (2) positive control: valid clock, headroom — two driver calls, two admissions.
    h.time.set(started);
    h.ctl.tick().unwrap();
    h.local.script(&[Behave::Err503, Behave::Ok(0, 1000)]);
    let before = h.local.count();
    h.call(1000, &["local"]).expect("the retry succeeds");
    assert_eq!(h.local.count() - before, 2);
    assert_eq!(h.attempts().len(), 3, "two more admissions consumed");

    // (3) K: a tick opened a new epoch; two completions, the third is refused untouched.
    h.ctl.tick().unwrap();
    h.local.script(&[]);
    h.call(1000, &[]).unwrap();
    h.call(1000, &[]).unwrap();
    let before = h.local.count();
    h.refused_with(h.call(1000, &[]), "budget_admissions");
    assert_eq!(
        h.local.count(),
        before,
        "rapid sequential completions never exceed K"
    );

    // (4) liability above M.
    h.ctl.tick().unwrap();
    h.refused_with(h.call(1001, &[]), "budget_liability");
    assert_eq!(h.local.count(), before);

    // (5) C: one attempt in flight, a second concurrent one is refused.
    let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
    let release = Arc::new((StdMutex::new(false), std::sync::Condvar::new()));
    let gate = release.clone();
    *h.local.on_enter.lock().unwrap() = Some(Box::new(move || {
        entered_tx.send(()).ok();
        let (lock, cv) = &*gate;
        let mut open = lock.lock().unwrap();
        while !*open {
            open = cv.wait(open).unwrap();
        }
    }));
    std::thread::scope(|scope| {
        let first = scope.spawn(|| h.call(1000, &[]));
        entered_rx.recv().expect("the first attempt is in flight");
        h.refused_with(h.call(1000, &[]), "budget_outstanding");
        *release.0.lock().unwrap() = true;
        release.1.notify_all();
        first
            .join()
            .unwrap()
            .expect("the in-flight attempt completes");
    });
    *h.local.on_enter.lock().unwrap() = None;

    // (6) The numeric bound from a settled tick AT the limit: K attempts of M each, then closed.
    let h2 = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(2000, 2, 1, 1000, 0, 1000),
    );
    h2.local.script(&[Behave::Ok(0, 1000), Behave::Ok(0, 1000)]);
    h2.ctl.tick().unwrap();
    h2.call(1000, &[]).unwrap();
    h2.call(1000, &[]).unwrap(); // spend == limit == 2,000 micro: settled, not yet a breach
    h2.ctl.tick().unwrap();
    assert!(h2.ctl.pending().unwrap().is_empty());
    h2.local.script(&[Behave::Ok(0, 1000), Behave::Ok(0, 1000)]);
    h2.call(1000, &[]).unwrap();
    h2.call(1000, &[]).unwrap();
    let spend =
        h2.p.world
            .transparency_log
            .budget_spend(SPIRIT, "2023-11")
            .unwrap();
    let excess = spend - 2000 * 1000;
    assert_eq!(excess, 2 * u128::from(m_num), "K × M");
    assert!(
        excess <= (1 + 2) * u128::from(m_num),
        "excess <= (C + K) × M"
    );
    let before = h2.local.count();
    h2.refused_with(h2.call(1000, &[]), "budget_admissions");
    assert_eq!(h2.local.count(), before);

    // (7) A reservation whose process died stays charged; a restarted controller is closed
    // until its first successful tick.
    let ghost = h2.ctl.admit("local", &{
        let mut options = InferenceOptions::default();
        options.max_tokens = 10;
        let mut request = InferenceRequest::new(
            h2.pid,
            h2.token.clone(),
            "x".into(),
            options,
            Some("local".into()),
            vec![],
        );
        request.spirit_pid = h2.pid;
        request
    });
    drop(ghost); // admitted-or-refused, never settled: the "crash"
    let restarted = BudgetControl::open(
        h2.policy.clone(),
        Arc::clone(&h2.p.world.transparency_log),
        h2.time.clone(),
        BOOT + 1,
        Arc::clone(&h2.p.world.policy),
        Arc::new(DenyPublisher::default()),
    )
    .unwrap();
    Bud::bind(&restarted, &h2.p);
    let mut options = InferenceOptions::default();
    options.max_tokens = 10;
    let probe = InferenceRequest::new(
        h2.pid,
        h2.token.clone(),
        "x".into(),
        options,
        Some("local".into()),
        vec![],
    );
    match restarted.admit("local", &probe) {
        Err(ProviderError::ProviderRejected { status: 503, body }) => {
            assert_eq!(body, "budget_epoch_closed")
        }
        other => panic!(
            "a restarted controller admits nothing before a tick: {:?}",
            other.map(|a| a.is_some())
        ),
    }
}
