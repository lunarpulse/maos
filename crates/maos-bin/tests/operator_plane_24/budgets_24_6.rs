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
//! * **R1–R12 (review round 1; each red at the same-numbered `rN_…` test)** R1 `admit`: `if req.spirit_pid != pid {`
//!   → `if false {`; R2 `admit`: `.numerator(price.max_input_tokens, …` → `.numerator(req.prompt.len() as u64, …`;
//!   R3 `complete`: `pinned.options.model_id = Some(attempt.model.clone());` → `= req.options.model_id.clone();`;
//!   R4 `tick`: take the core out of the lock for the reconcile; R5 `before_dispatch`: `if open {` → `if true {`;
//!   R6 `budget_open_window`: `if latest.as_deref()…> window {` → `if false {`; R7 `publish_locked`:
//!   `budget_pending()?` → swallow the error; R8 `override_limit`: `newly_fenced = core.fenced.insert(..)` → `true`;
//!   R9 `from_var`: the empty-value refusal → `Ok(None)`, and the protected reader → `std::fs::read`;
//!   R10 `budget_open_window`: `if pinned == book {` → `if true {`; R11 `durable_target`: the `"budget"` arm
//!   renamed away; R12 `budget_override`: the reference → the verbatim intent.

use super::*;

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex as StdMutex;

use maos_bin::budget_control::{guard_providers, BudgetControl, Resolver};
use maos_bin::budget_deny::DenyPublisher;
use maos_bin::budget_gate::RefusalMode;
use maos_bin::budget_policy::BudgetPolicy;
use maos_domain::approval_hold::HoldClock;
use maos_domain::invariants::i1::{CapabilityToken, IntentClass, Scope};
use maos_domain::invariants::i4::ApprovalDecision;
use maos_domain::ports::inference::{
    Applied, InferenceError, InferenceOptions, InferencePort, InferenceRequest, InferenceResponse,
    ModelObservation, ProviderAttribution, StopReason, TokenUsage,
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
struct BClock {
    now: AtomicU64,
    /// `(reads, to)`: the `reads`-th monotonic read from now on observes the clock at `to`.
    jump: StdMutex<Option<(u32, u64)>>,
    /// Runs once, on the next monotonic read (outside every clock lock).
    hook: StdMutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl BClock {
    fn set(&self, ns: u64) {
        self.now.store(ns, Ordering::SeqCst);
    }
    fn now(&self) -> u64 {
        self.now.load(Ordering::SeqCst)
    }
}

impl HoldClock for BClock {
    fn mono_ns(&self) -> u64 {
        let hook = self.hook.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
        let mut jump = self.jump.lock().unwrap();
        if let Some((reads, to)) = *jump {
            if reads <= 1 {
                *jump = None;
                self.set(to);
            } else {
                *jump = Some((reads - 1, to));
            }
        }
        drop(jump);
        self.now()
    }
    fn wall_ns(&self) -> u64 {
        WALL_BASE_NS + self.now()
    }
}

#[derive(Clone, Copy)]
enum Behave {
    Ok(u32, u32),
    Observed(u32, u32, Option<&'static str>),
    Err503,
}

struct Local {
    clock: Arc<BClock>,
    calls: AtomicUsize,
    stamps: StdMutex<Vec<u64>>,
    /// The model each driver invocation was called with.
    models: StdMutex<Vec<Option<String>>>,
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
    fn complete(&self, req: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.models
            .lock()
            .unwrap()
            .push(req.options.model_id.clone());
        self.stamps.lock().unwrap().push(self.clock.now());
        if let Some(hook) = self.on_enter.lock().unwrap().as_ref() {
            hook();
        }
        let behavior = self
            .script
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Behave::Ok(1000, 1000));
        if let Behave::Observed(input, output, returned) = behavior {
            assert!(req.publish_model_observation(ModelObservation {
                provider_id: "local".into(),
                requested_model: req.options.model_id.clone().expect("guard pinned model"),
                returned_model: returned.map(str::to_owned),
                usage: TokenUsage {
                    input_tokens: input,
                    output_tokens: output,
                },
                applied: Applied::NOT_CAPTURED,
                reasoning_tokens: None,
            }));
        }
        match behavior {
            Behave::Err503 => Err(ProviderError::ProviderRejected {
                status: 503,
                body: "local unavailable".into(),
                retry_after_ms: None,
            }),
            Behave::Ok(input, output) | Behave::Observed(input, output, _) => {
                Ok(InferenceResponse {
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
                })
            }
        }
    }
}

// ── the rig ──────────────────────────────────────────────────────────────────────────────────

fn policy_json(limit: u64, k: u32, c: u32, m: u64, in_price: u64, out_price: u64) -> String {
    json!({
        "version": 1, "delta_ms": 1000, "max_admissions": k, "max_outstanding": c,
        "max_attempt_micro_usd": m,
        "prices": [{"provider":"local","model":"m","in_micro_per_1k":in_price,
                    "out_micro_per_1k":out_price,"max_input_tokens":1000,"default":true}],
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
        Self::with_driver(p, policy_text, |local| local as Arc<dyn Provider>)
    }

    /// As [`Self::new`], with the guarded driver built from the scripted local one.
    fn with_driver(
        p: Plane,
        policy_text: &str,
        driver: impl FnOnce(Arc<Local>) -> Arc<dyn Provider>,
    ) -> Self {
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
            models: StdMutex::default(),
            script: StdMutex::default(),
            on_enter: StdMutex::default(),
        });
        let mut drivers: BTreeMap<String, Arc<dyn Provider>> =
            BTreeMap::from([("local".to_owned(), driver(local.clone()))]);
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
        self.call_with("hello", max_tokens, fallbacks)
    }

    fn call_with(
        &self,
        prompt: &str,
        max_tokens: u32,
        fallbacks: &[&str],
    ) -> Result<InferenceResponse, InferenceError> {
        let mut options = InferenceOptions::default();
        options.max_tokens = max_tokens;
        self.port.complete(InferenceRequest::new(
            self.pid,
            self.token.clone(),
            prompt.into(),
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

/// The independent oracle of the persisted rationale reference (never the text itself).
fn rationale_ref(text: &str) -> String {
    use sha2::{Digest as _, Sha256};
    let digest = Sha256::digest(text.as_bytes());
    format!(
        "rationale:sha256-{} len={}",
        hex::encode(&digest[..8]),
        text.len()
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
    assert_eq!(rows[0].intent, rationale_ref("raise for the launch"));
    assert!(!rows[0].intent.contains("launch"), "{}", rows[0].intent);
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
    // until its first successful tick. The reservation MUST succeed (a refused admission is
    // not a crash witness): a fresh rig with headroom and an open epoch.
    let h2 = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(10_000, 2, 1, 1000, 0, 1000),
    );
    h2.ctl.tick().unwrap();
    let ghost = h2
        .ctl
        .admit("local", &probe_request(&h2))
        .expect("the admission succeeds")
        .expect("the Spirit is metered");
    let ghost_id = ghost.id().to_owned();
    drop(ghost); // reserved, never settled: the "crash"
    let ghost_num = 10 * 1000; // max_tokens 10 × 1,000 micro-USD per 1k output, free input
    let reserved: (String, String, i64) =
        h2.p.db()
            .query_row(
                "SELECT attempt_id, state, reserved_num FROM budget_attempt",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
    assert_eq!(
        reserved,
        (ghost_id.clone(), "reserved".to_owned(), ghost_num)
    );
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
    let probe = probe_request(&h2);
    match restarted.admit("local", &probe) {
        Err(ProviderError::ProviderRejected {
            status: 503, body, ..
        }) => {
            assert_eq!(body, "budget_epoch_closed")
        }
        other => panic!(
            "a restarted controller admits nothing before a tick: {:?}",
            other.map(|a| a.is_some())
        ),
    }
    // The reservation survived the reopen with its id and charged amount.
    let after: (String, String, i64) =
        h2.p.db()
            .query_row(
                "SELECT attempt_id, state, reserved_num FROM budget_attempt",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
    assert_eq!(after, (ghost_id, "reserved".to_owned(), ghost_num));
    assert_eq!(
        h2.p.world
            .transparency_log
            .budget_spend(SPIRIT, "2023-11")
            .unwrap(),
        u128::from(ghost_num as u64),
        "the dead process's reservation is still charged after the reopen"
    );
}

fn probe_request(h: &Bud) -> InferenceRequest {
    let mut options = InferenceOptions::default();
    options.max_tokens = 10;
    InferenceRequest::new(
        h.pid,
        h.token.clone(),
        "x".into(),
        options,
        Some("local".into()),
        vec![],
    )
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// Review round 1 — one witness per blocking finding (plants: see the module doc, R1–R12)
// ═════════════════════════════════════════════════════════════════════════════════════════════

fn code_of<T>(result: Result<T, ProviderError>) -> String {
    match result {
        Err(ProviderError::ProviderRejected {
            status: 503, body, ..
        }) => body,
        Err(other) => format!("{other:?}"),
        Ok(_) => "admitted".to_owned(),
    }
}

/// R1 — the subject is the VERIFIED token's pid: a request naming another live pid (here one the
/// scheduler maps to an UNBUDGETED Spirit, and one mapped to another budgeted Spirit) is refused
/// before the unmetered branch, never reaching the driver, and charges nothing.
#[test]
fn r1_a_request_pid_other_than_the_verified_tokens_is_refused() {
    let h = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(1000, 2, 2, 1000, 100, 300),
    );
    let (real, other_budgeted, unbudgeted) = (h.pid, h.pid + 1, h.pid + 2);
    let policy = Arc::new(
        BudgetPolicy::parse(
            &json!({
                "version": 1, "delta_ms": 1000, "max_admissions": 2, "max_outstanding": 2,
                "max_attempt_micro_usd": 1000,
                "prices": [{"provider":"local","model":"m","in_micro_per_1k":100,
                            "out_micro_per_1k":300,"max_input_tokens":1000,"default":true}],
                "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 1000},
                            {"spirit": "second-budgeted", "limit_micro_usd": 1000}],
            })
            .to_string(),
        )
        .unwrap(),
    );
    let ctl = BudgetControl::open(
        policy,
        Arc::clone(&h.p.world.transparency_log),
        h.time.clone(),
        BOOT + 1,
        Arc::clone(&h.p.world.policy),
        Arc::new(DenyPublisher::default()),
    )
    .unwrap();
    ctl.set_resolver(Resolver {
        instance_of: Box::new(move |pid| {
            if pid == real {
                Some((SPIRIT.to_owned(), 1))
            } else if pid == other_budgeted {
                Some(("second-budgeted".to_owned(), 1))
            } else if pid == unbudgeted {
                Some(("unbudgeted".to_owned(), 1))
            } else {
                None
            }
        }),
        pid_of: Box::new(|_| None),
    });
    ctl.tick().unwrap();
    for pid in [other_budgeted, unbudgeted] {
        let mut request = probe_request(&h);
        request.spirit_pid = pid;
        assert_eq!(
            code_of(ctl.admit("local", &request)),
            "budget_subject_mismatch",
            "pid {pid}"
        );
    }
    assert!(h.attempts().is_empty(), "nothing was charged to anyone");
    assert!(
        ctl.admit("local", &probe_request(&h)).unwrap().is_some(),
        "the matching pid is metered"
    );
}

/// R2 — the reservation is the ENFORCED ceiling, not the prompt's length: a 5-byte prompt on a
/// model with a 1,000-token input ceiling reserves the ceiling; a failed attempt stays charged
/// at it (not at 5 bytes' worth) and an oversize prompt is refused before the driver.
#[test]
fn r2_the_reservation_covers_the_input_ceiling_not_the_prompt_length() {
    let h = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(100_000, 4, 4, 1000, 100, 0),
    );
    h.ctl.tick().unwrap();
    h.local.script(&[Behave::Err503, Behave::Ok(1000, 0)]);
    h.call_with("hello", 10, &[]).unwrap_err();
    // 1,000-token ceiling × 100 micro-USD/1k = 100,000 numerator (a 5-byte bound would be 500).
    assert_eq!(h.attempts(), vec![("unknown".to_owned(), 100_000, None)]);
    h.call_with("hello", 10, &[]).unwrap();
    assert_eq!(
        h.attempts()[1],
        ("settled".to_owned(), 100_000, Some(100_000))
    );
    let before = h.local.count();
    h.refused_with(h.call_with(&"x".repeat(1001), 10, &[]), "budget_liability");
    assert_eq!(
        h.local.count(),
        before,
        "an oversize prompt never reaches the driver"
    );
}

#[test]
fn observed_model_identity_controls_budget_settlement() {
    let h = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(100_000, 4, 4, 1000, 100, 0),
    );
    h.ctl.tick().unwrap();
    h.local.script(&[
        Behave::Observed(10, 0, Some("m")),
        Behave::Observed(10, 0, Some("different")),
        Behave::Observed(10, 0, None),
    ]);

    for returned in [Some("m"), Some("different"), None] {
        let slot = Arc::new(std::sync::OnceLock::new());
        let mut options = InferenceOptions::default();
        options.max_tokens = 10;
        let request = InferenceRequest::new(
            h.pid,
            h.token.clone(),
            "hello".into(),
            options,
            Some("local".into()),
            vec![],
        )
        .with_model_observation(slot.clone());
        h.port.complete(request).unwrap();
        let observation = slot.get().expect("driver published observation");
        assert_eq!(observation.requested_model, "m");
        assert_eq!(observation.returned_model.as_deref(), returned);
    }

    assert_eq!(h.local.count(), 3);
    assert_eq!(
        h.attempts(),
        vec![
            ("settled".to_owned(), 100_000, Some(1_000)),
            ("unknown".to_owned(), 100_000, None),
            ("unknown".to_owned(), 100_000, None),
        ]
    );
}

/// R3 — the driver is called with the model the attempt was PRICED as: a request without a model
/// reaches the driver pinned to the policy default.
#[test]
fn r3_the_driver_receives_the_model_the_attempt_was_priced_as() {
    let h = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(100_000, 4, 4, 1000, 100, 300),
    );
    h.ctl.tick().unwrap();
    h.call(10, &[]).unwrap();
    assert_eq!(
        h.local.models.lock().unwrap().as_slice(),
        [Some("m".to_owned())],
        "priced as `m`, called as `m`"
    );
}

/// R4 — admission is serialized with the tick: a request issued while a tick is mid-flight (the
/// tick's first clock read, which runs after its ordering point) cannot complete until the tick
/// ends.
#[test]
fn r4_admission_waits_for_a_tick_in_flight() {
    let h = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(100_000, 4, 4, 1000, 100, 300),
    );
    h.ctl.tick().unwrap();
    let (port, token, pid) = (Arc::clone(&h.port), h.token.clone(), h.pid);
    let (tx, rx) = std::sync::mpsc::channel();
    let finished_during_tick = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = Arc::clone(&finished_during_tick);
    *h.time.hook.lock().unwrap() = Some(Box::new(move || {
        let worker = std::thread::spawn(move || {
            let mut options = InferenceOptions::default();
            options.max_tokens = 10;
            let result = port.complete(InferenceRequest::new(
                pid,
                token,
                "hello".into(),
                options,
                Some("local".into()),
                vec![],
            ));
            tx.send(()).ok();
            result.is_ok()
        });
        flag.store(
            rx.recv_timeout(std::time::Duration::from_millis(400))
                .is_ok(),
            Ordering::SeqCst,
        );
        // The worker is joined by the test thread after the tick (it is in `worker`).
        WORKER.lock().unwrap().replace(worker);
    }));
    h.ctl.tick().unwrap();
    assert!(
        !finished_during_tick.load(Ordering::SeqCst),
        "a request completed while a tick was in flight"
    );
    let worker = WORKER.lock().unwrap().take().expect("hook ran");
    assert!(
        worker.join().unwrap(),
        "the request completes after the tick"
    );
}

static WORKER: StdMutex<Option<std::thread::JoinHandle<bool>>> = StdMutex::new(None);

/// R5 — expiry is rechecked immediately before the driver: the epoch expires after the durable
/// reservation (the second monotonic read), the driver is not reached, and the attempt is a
/// typed "not dispatched" row that charges nothing (not an unknown paid attempt).
#[test]
fn r5_expiry_between_reservation_and_dispatch_is_a_not_dispatched_row() {
    let h = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(100_000, 4, 4, 1000, 100, 300),
    );
    h.ctl.tick().unwrap();
    *h.time.jump.lock().unwrap() = Some((2, h.time.now() + DELTA_NS));
    h.refused_with(h.call(10, &[]), "budget_epoch_closed");
    assert_eq!(h.local.count(), 0, "the driver was not reached");
    assert_eq!(
        h.attempts(),
        vec![("not_dispatched".to_owned(), 103_000, Some(0))]
    );
    assert_eq!(
        h.p.world
            .transparency_log
            .budget_spend(SPIRIT, "2023-11")
            .unwrap(),
        0,
        "nothing was dispatched, nothing is charged"
    );
}

/// A transport that counts POSTs and answers each with the current canned bytes.
struct Wire {
    posts: AtomicUsize,
    reply: StdMutex<Vec<u8>>,
}

impl maos_domain::ports::IoSubsystemPort for Wire {
    fn http_get(&self, _url: &str) -> Result<Vec<u8>, maos_domain::ports::io_subsystem::IoError> {
        unimplemented!()
    }

    fn http_post(
        &self,
        _url: &str,
        _body: &[u8],
        _headers: &[(&str, &str)],
    ) -> Result<Vec<u8>, maos_domain::ports::io_subsystem::IoError> {
        self.posts.fetch_add(1, Ordering::SeqCst);
        Ok(self.reply.lock().unwrap().clone())
    }
}

/// A reasoning intent the driver refuses locally is refused before anything is reserved: no
/// transport call, no spend, no ledger record and no admission consumed (the epoch has exactly
/// one admission, still available afterwards). A malformed REPLY is different: the request was
/// sent, so it stays charged at its reservation.
#[test]
fn a_locally_refused_reasoning_intent_is_not_spend_but_a_malformed_reply_is() {
    use maos_domain::ports::inference::{Effort, ReasoningIntent, Unsatisfiable};
    let policy = json!({
        "version": 1, "delta_ms": 1000, "max_admissions": 1, "max_outstanding": 1,
        "max_attempt_micro_usd": 1000,
        "prices": [{"provider":"local","model":"claude-fable-5","in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000,"default":true}],
        "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 100_000}],
    })
    .to_string();
    let wire = Arc::new(Wire {
        posts: AtomicUsize::new(0),
        reply: StdMutex::new(b"not json".to_vec()),
    });
    let transport = Arc::clone(&wire);
    let h = Bud::with_driver(Plane::sso(override_permit(&alice())), &policy, move |_| {
        Arc::new(
            maos_providers::AnthropicProvider::with_api_key(
                maos_domain::outbound::fixture::policed(transport),
                "https://api.anthropic.com".into(),
                "claude-fable-5".into(),
                "fake-key".into(),
            )
            .unwrap(),
        )
    });
    h.ctl.tick().unwrap();
    let request = |intent: ReasoningIntent| {
        let mut options = InferenceOptions::default();
        options.max_tokens = 10;
        h.port.complete(
            InferenceRequest::new(
                h.pid,
                h.token.clone(),
                "hello".into(),
                options,
                Some("local".into()),
                vec![],
            )
            .with_reasoning(intent),
        )
    };
    let spend = || {
        h.p.world
            .transparency_log
            .budget_spend(SPIRIT, "2023-11")
            .unwrap()
    };

    // `claude-fable-5` has no off switch: refused under `Refuse` before the wire.
    assert!(request(ReasoningIntent {
        effort: Some(Effort::Off),
        if_unsatisfiable: Unsatisfiable::Refuse,
    })
    .is_err());
    assert_eq!(wire.posts.load(Ordering::SeqCst), 0, "no transport call");
    assert_eq!(spend(), 0, "a refused intent is not spend");
    assert_eq!(
        h.attempts(),
        vec![],
        "a refused intent writes no reservation"
    );

    // Repeated local refusals consume no admission.
    for _ in 0..3 {
        assert!(request(ReasoningIntent {
            effort: Some(Effort::Off),
            if_unsatisfiable: Unsatisfiable::Refuse,
        })
        .is_err());
    }
    assert_eq!(h.attempts(), vec![]);

    // Control: with the epoch's one admission still available, a sendable request whose reply
    // is malformed was dispatched, so it is charged.
    assert!(request(ReasoningIntent::default()).is_err());
    assert_eq!(wire.posts.load(Ordering::SeqCst), 1);
    assert_eq!(spend(), 103_000, "a malformed reply stays charged");
    assert_eq!(h.attempts(), vec![("unknown".to_owned(), 103_000, None)]);
}

/// What the Anthropic version the driver sends cannot serve is refused before anything is
/// reserved, like any local refusal: a requested temperature under `Refuse` (the version removes
/// sampling) and an output cap outside the served range make no transport call, spend nothing,
/// write no ledger record and consume no admission (the epoch's one admission is still there for
/// the control).
#[test]
fn a_request_the_sent_api_version_cannot_serve_is_refused_before_a_reservation() {
    use maos_domain::ports::inference::{ReasoningIntent, Unsatisfiable};
    let policy = json!({
        "version": 1, "delta_ms": 1000, "max_admissions": 1, "max_outstanding": 1,
        "max_attempt_micro_usd": 50_000,
        "prices": [{"provider":"local","model":"claude-fable-5","in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000,"default":true},
                   {"provider":"local","model":"claude-haiku-4-5-20251001","in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000},
                   {"provider":"local","model":"claude-fable-9","in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000}],
        "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 100_000}],
    })
    .to_string();
    let wire = Arc::new(Wire {
        posts: AtomicUsize::new(0),
        reply: StdMutex::new(b"not json".to_vec()),
    });
    let transport = Arc::clone(&wire);
    let h = Bud::with_driver(Plane::sso(override_permit(&alice())), &policy, move |_| {
        Arc::new(
            maos_providers::AnthropicProvider::with_api_key(
                maos_domain::outbound::fixture::policed(transport),
                "https://api.anthropic.com".into(),
                "claude-fable-5".into(),
                "fake-key".into(),
            )
            .unwrap(),
        )
    });
    h.ctl.tick().unwrap();
    let request = |max_tokens: u32,
                   temperature: Option<f32>,
                   if_unsatisfiable: Unsatisfiable,
                   model: Option<&str>| {
        let options = InferenceOptions {
            max_tokens,
            temperature,
            model_id: model.map(str::to_owned),
            ..Default::default()
        };
        h.port.complete(
            InferenceRequest::new(
                h.pid,
                h.token.clone(),
                "hello".into(),
                options,
                Some("local".into()),
                vec![],
            )
            .with_reasoning(ReasoningIntent {
                effort: None,
                if_unsatisfiable,
            }),
        )
    };
    let spend = || {
        h.p.world
            .transparency_log
            .budget_spend(SPIRIT, "2023-11")
            .unwrap()
    };
    // The driver's own refusals, not the budget's: the policy ceiling above lets every priced
    // worst case through, so a budget refusal (a 503 code) would mean the driver was not reached.
    let cap_refusal = |result: Result<InferenceResponse, InferenceError>| match result {
        Err(InferenceError::MalformedResponse(message)) => {
            assert_eq!(
                message,
                "request refused: the output cap is outside the served range"
            )
        }
        other => panic!("expected the driver's cap refusal, got {other:?}"),
    };
    let sampling_refusal = |result: Result<InferenceResponse, InferenceError>| match result {
        Err(InferenceError::MalformedResponse(message)) => {
            assert_eq!(message, "reasoning intent unsatisfiable: sampling_not_sent")
        }
        other => panic!("expected the driver's refusal, got {other:?}"),
    };

    for _ in 0..2 {
        sampling_refusal(request(10, Some(0.25), Unsatisfiable::Refuse, None));
        cap_refusal(request(0, None, Unsatisfiable::DegradeAndRecord, None));
        cap_refusal(request(
            128_001,
            None,
            Unsatisfiable::DegradeAndRecord,
            None,
        ));
        // Priced and admitted by the budget, but not served on the sent version: a dated
        // snapshot and a later version no reviewed evidence names.
        for model in ["claude-haiku-4-5-20251001", "claude-fable-9"] {
            let refused = request(10, None, Unsatisfiable::DegradeAndRecord, Some(model));
            assert!(
                matches!(refused, Err(InferenceError::ModelPinRefused)),
                "{model}: {refused:?}"
            );
        }
    }
    assert_eq!(wire.posts.load(Ordering::SeqCst), 0, "no transport call");
    assert_eq!(spend(), 0, "a refused request is not spend");
    assert_eq!(
        h.attempts(),
        vec![],
        "a refused request writes no reservation"
    );

    // Control: the admission is still available, so a sendable request whose reply is
    // malformed was dispatched and stays charged.
    assert!(request(10, Some(0.25), Unsatisfiable::DegradeAndRecord, None).is_err());
    assert_eq!(wire.posts.load(Ordering::SeqCst), 1);
    assert_eq!(spend(), 103_000);
}

/// A continuation the driver refuses is refused before anything is reserved, like any local
/// refusal: a context that no longer matches the held artifact, no authenticated owner, a replay
/// stand-in. The refusals below are the DRIVER's own (a budget refusal would be a 503 code), and
/// none makes a transport call, adds a ledger attempt or spends. The continuation's own bytes
/// count toward the input ceiling, so an oversized context is refused by the budget instead.
fn driver_refuses_a_continuation(
    model: &str,
    reply: &[u8],
    carries_system: bool,
    make: impl FnOnce(Arc<Wire>) -> Arc<dyn Provider>,
) {
    use maos_domain::ports::continuation::{
        AuthenticatedScope, ContinuationOutcome, ContinuationRefusal, ContinuationRequest,
        HeldContinuation, OwnerAuthority, ToolDefinition, ToolResult,
    };
    let policy = json!({
        "version": 1, "delta_ms": 1000, "max_admissions": 8, "max_outstanding": 4,
        "max_attempt_micro_usd": 50_000,
        "prices": [{"provider":"local","model":model,"in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000,"default":true}],
        "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 1_000_000}],
    })
    .to_string();
    let wire = Arc::new(Wire {
        posts: AtomicUsize::new(0),
        reply: StdMutex::new(reply.to_vec()),
    });
    let transport = Arc::clone(&wire);
    let h = Bud::with_driver(Plane::sso(override_permit(&alice())), &policy, move |_| {
        make(transport)
    });
    h.ctl.tick().unwrap();
    let spend = || {
        h.p.world
            .transparency_log
            .budget_spend(SPIRIT, "2023-11")
            .unwrap()
    };
    let authority = OwnerAuthority::new(|_| {
        Some(AuthenticatedScope {
            principal: "alice".into(),
            task: "task-1".into(),
        })
    });
    let tool = ToolDefinition {
        name: "list_events".into(),
        description: "List events.".into(),
        input_schema: json!({"type": "object"}),
    };
    let build = |prompt: &str, ctx: ContinuationRequest| {
        InferenceRequest::new(
            h.pid,
            h.token.clone(),
            prompt.into(),
            InferenceOptions {
                max_tokens: 100,
                ..Default::default()
            },
            Some("local".into()),
            vec![],
        )
        .with_continuation(ctx)
    };
    let first = |prompt: &str, owner: bool, system: Option<String>| {
        build(
            prompt,
            ContinuationRequest::first_turn(
                owner.then(|| authority.owner_of(&h.token)).flatten(),
                system,
                vec![tool.clone()],
            ),
        )
    };

    // The control: a matching first turn is dispatched, priced and settled once.
    let sent = first("question", true, None);
    h.port.complete(sent.clone()).expect("the first turn");
    let ContinuationOutcome::ToolUse { calls, held } = sent
        .continuation()
        .and_then(ContinuationRequest::outcome)
        .cloned()
        .expect("outcome")
    else {
        panic!("expected a tool use");
    };
    assert_eq!(wire.posts.load(Ordering::SeqCst), 1);
    let (posts, spent, attempts) = (1, spend(), h.attempts());
    assert_eq!(attempts.len(), 1);

    let results = || {
        vec![ToolResult {
            tool_use_id: calls[0].id.clone(),
            content: "{}".into(),
            is_error: false,
        }]
    };
    let resumed = |prompt: &str, owner: bool, held: &HeldContinuation| {
        build(
            prompt,
            ContinuationRequest::resumed(
                owner.then(|| authority.owner_of(&h.token)).flatten(),
                None,
                vec![tool.clone()],
                held.clone(),
                results(),
            ),
        )
    };
    let driver_refusal =
        |result: Result<InferenceResponse, InferenceError>, expected: &str| match result {
            Err(InferenceError::MalformedResponse(message)) => assert_eq!(message, expected),
            other => panic!("expected the driver's refusal {expected}, got {other:?}"),
        };
    for _ in 0..2 {
        driver_refusal(
            h.port.complete(resumed("another question", true, &held)),
            "request refused: continuation binding_mismatch",
        );
        driver_refusal(
            h.port.complete(resumed("question", false, &held)),
            "request refused: continuation owner_missing",
        );
        driver_refusal(
            h.port.complete(resumed(
                "question",
                true,
                &HeldContinuation::replay_only(held.evidence()),
            )),
            "request refused: continuation replay_only",
        );
        let refused = resumed("another question", true, &held);
        let _ = h.port.complete(refused.clone());
        assert!(matches!(
            refused
                .continuation()
                .and_then(ContinuationRequest::outcome),
            Some(ContinuationOutcome::Dropped(
                ContinuationRefusal::BindingMismatch
            ))
        ));
    }
    assert_eq!(
        wire.posts.load(Ordering::SeqCst),
        posts,
        "no transport call"
    );
    assert_eq!(spend(), spent, "a refused continuation is not spend");
    assert_eq!(
        h.attempts(),
        attempts,
        "a refused continuation writes no reservation"
    );

    // The context counts as input: this one fits the prompt bound alone and not with its
    // system prompt, so the budget refuses it before the driver is reached.
    // A wire with no place for a system prompt carries the same weight in a tool description.
    let heavy = |tools: Vec<ToolDefinition>| {
        (
            carries_system.then(|| "s".repeat(2_000)),
            if carries_system {
                tools
            } else {
                vec![ToolDefinition {
                    description: "d".repeat(2_000),
                    ..tools[0].clone()
                }]
            },
        )
    };
    let (heavy_system, heavy_tools) = heavy(vec![tool.clone()]);
    h.refused_with(
        h.port.complete(build(
            "question",
            ContinuationRequest::first_turn(
                authority.owner_of(&h.token),
                heavy_system.clone(),
                heavy_tools.clone(),
            ),
        )),
        "budget_liability",
    );
    assert_eq!(wire.posts.load(Ordering::SeqCst), posts);
    assert_eq!(h.attempts(), attempts);

    // Every wire text counts, ids included, and the sum cannot wrap: a replay stand-in naming an
    // extreme length alongside results is not a way under the bound. An invalid handle is dropped
    // by the driver with its typed reason before the size is judged; a valid one is judged on its
    // size alone.
    let mut huge = held.evidence();
    huge.len = usize::MAX;
    let stand_in = resumed("question", true, &HeldContinuation::replay_only(huge));
    let sent = stand_in.clone();
    driver_refusal(
        h.port.complete(stand_in),
        "request refused: continuation replay_only",
    );
    assert!(matches!(
        sent.continuation().and_then(ContinuationRequest::outcome),
        Some(ContinuationOutcome::Dropped(
            ContinuationRefusal::ReplayOnly
        ))
    ));
    let mut mismatched = held.evidence();
    mismatched.digest[0] ^= 1;
    let oversized = h.port.complete(build(
        "question",
        ContinuationRequest::resumed(
            authority.owner_of(&h.token),
            heavy_system,
            heavy_tools,
            HeldContinuation::replay_only(mismatched),
            results(),
        ),
    ));
    driver_refusal(oversized, "request refused: continuation replay_only");
    assert_eq!(wire.posts.load(Ordering::SeqCst), posts);
    assert_eq!(h.attempts(), attempts);
    assert_eq!(spend(), spent);
}

/// Every artifact kind a continuation can name.
const ALL_KINDS: [maos_domain::ports::continuation::ContinuationKind; 4] = {
    use maos_domain::ports::continuation::ContinuationKind as K;
    [
        K::AnthropicAssistantContent,
        K::OpenAiOutputItems,
        K::GeminiModelContent,
        K::KimiAssistantMessage,
    ]
};

/// The Anthropic kind.
#[test]
fn a_continuation_the_driver_refuses_is_refused_before_a_reservation() {
    driver_refuses_a_continuation(
        "claude-haiku-5-5",
        include_bytes!("../../../maos-providers/tests/fixtures/continuation/first_reply.json"),
        true,
        |transport| {
            Arc::new(
                maos_providers::AnthropicProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(transport),
                    "https://api.anthropic.com".into(),
                    "claude-haiku-5-5".into(),
                    "fake-key".into(),
                )
                .unwrap(),
            )
        },
    );
}

/// The OpenAI Responses kind.
#[test]
fn a_continuation_the_driver_refuses_is_refused_before_a_reservation_for_openai_output_items() {
    driver_refuses_a_continuation(
        "gpt-6-sol",
        include_bytes!(
            "../../../maos-providers/tests/fixtures/continuation/openai/first_reply.json"
        ),
        false,
        |transport| {
            Arc::new(
                maos_providers::OpenAiProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(transport),
                    "https://api.openai.com".into(),
                    "gpt-6-sol".into(),
                    "sk-fake-key-0123456789".into(),
                )
                .unwrap(),
            )
        },
    );
}

/// The Gemini kind.
#[test]
fn a_continuation_the_driver_refuses_is_refused_before_a_reservation_for_gemini_model_content() {
    driver_refuses_a_continuation(
        "gemini-3.5-flash-lite",
        include_bytes!(
            "../../../maos-providers/tests/fixtures/continuation/gemini/first_reply.json"
        ),
        false,
        |transport| {
            Arc::new(
                maos_providers::GeminiProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(transport),
                    "https://generativelanguage.googleapis.com".into(),
                    "gemini-3.5-flash-lite".into(),
                    "AIza-fake-key-0123456789".into(),
                )
                .unwrap(),
            )
        },
    );
}

/// The Kimi kind.
#[test]
fn a_continuation_the_driver_refuses_is_refused_before_a_reservation_for_kimi_messages() {
    struct Store;
    impl maos_domain::ports::SecretStore for Store {
        fn get(
            &self,
            _: maos_domain::ports::SecretKey,
        ) -> Result<Option<String>, maos_domain::ports::SecretStoreError> {
            Ok(Some("sk-fake-kimi-key-0123456789".into()))
        }
        fn put(
            &self,
            _: maos_domain::ports::SecretKey,
            _: &str,
        ) -> Result<(), maos_domain::ports::SecretStoreError> {
            Ok(())
        }
        fn delete(
            &self,
            _: maos_domain::ports::SecretKey,
        ) -> Result<maos_domain::ports::SecretDeleteStatus, maos_domain::ports::SecretStoreError>
        {
            Ok(maos_domain::ports::SecretDeleteStatus::Absent)
        }
        fn is_healthy(&self) -> bool {
            true
        }
    }
    driver_refuses_a_continuation(
        "kimi-k3.1-pro",
        include_bytes!("../../../maos-providers/tests/fixtures/continuation/kimi/first_reply.json"),
        false,
        |transport| {
            Arc::new(
                maos_providers::OpenAiProvider::compatible(
                    "kimi",
                    maos_domain::ports::SecretKey::KimiApiKey,
                    maos_domain::outbound::fixture::policed(transport),
                    "https://api.moonshot.ai".into(),
                    "kimi-k3.1-pro".into(),
                    Some(Arc::new(Store)),
                )
                .unwrap(),
            )
        },
    );
}

/// A continuation the cassette providers cannot carry is refused at the guard's preflight, before
/// anything is reserved: both sit inside the budget guard in the shipped composition, so a refusal
/// that came only from `complete` would consume the epoch's admission and write a reservation for
/// a call that never happens. The epoch below has exactly one admission, which must survive.
#[test]
fn a_cassette_provider_refuses_a_continuation_before_a_reservation() {
    use maos_bin::cassette_replay::{
        CassetteRecordProvider, CassetteRecorder, CassetteReplayProvider,
    };
    use maos_domain::ports::continuation::{
        AuthenticatedScope, ContinuationEvidence, ContinuationOutcome, ContinuationRefusal,
        ContinuationRequest, HeldContinuation, OwnerAuthority, ToolDefinition,
    };
    let policy = json!({
        "version": 1, "delta_ms": 1000, "max_admissions": 1, "max_outstanding": 4,
        "max_attempt_micro_usd": 50_000,
        "prices": [{"provider":"local","model":"claude-haiku-5-5","in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000,"default":true}],
        "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 1_000_000}],
    })
    .to_string();
    let committed = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../maos-journey-test/cassettes/j0/shell-intro.json");
    let before = std::fs::read(&committed).unwrap();
    let wire = Arc::new(Wire {
        posts: AtomicUsize::new(0),
        reply: StdMutex::new(
            include_bytes!("../../../maos-providers/tests/fixtures/continuation/first_reply.json")
                .to_vec(),
        ),
    });
    let dir = tempfile::tempdir().unwrap();
    let recording = dir.path().join("recording.json");
    let replay = Arc::new(CassetteReplayProvider::from_file(&committed, true).unwrap());
    type Build = Box<dyn FnOnce(Arc<Local>) -> Arc<dyn Provider>>;
    let drivers: Vec<(&str, &str, Build)> = vec![
        (
            "replay",
            "cassette refused: continuation provider_unsupported",
            {
                let replay = Arc::clone(&replay);
                Box::new(move |_| replay as Arc<dyn Provider>)
            },
        ),
        (
            "record",
            "cassette refused: continuation recording_unsupported",
            {
                let transport = Arc::clone(&wire);
                let recording = recording.clone();
                Box::new(move |_| {
                    let inner = Arc::new(
                        maos_providers::AnthropicProvider::with_api_key(
                            maos_domain::outbound::fixture::policed(transport),
                            "https://api.anthropic.com".into(),
                            "claude-haiku-5-5".into(),
                            "fake-key".into(),
                        )
                        .unwrap(),
                    );
                    let recorder = Arc::new(CassetteRecorder::new(
                        recording,
                        "spirit".into(),
                        "s".into(),
                    ));
                    Arc::new(CassetteRecordProvider::new(inner, recorder)) as Arc<dyn Provider>
                })
            },
        ),
    ];
    for (label, expected, build) in drivers {
        let h = Bud::with_driver(Plane::sso(override_permit(&alice())), &policy, build);
        h.ctl.tick().unwrap();
        let spend = || {
            h.p.world
                .transparency_log
                .budget_spend(SPIRIT, "2023-11")
                .unwrap()
        };
        let (spent, attempts) = (spend(), h.attempts());
        let cursor = || {
            let served = replay.served_plan_coverage();
            (served.recorded, served.unrecorded_v1, served.seed)
        };
        let at = cursor();
        let authority = OwnerAuthority::new(|_| {
            Some(AuthenticatedScope {
                principal: "alice".into(),
                task: "task-1".into(),
            })
        });
        let tool = ToolDefinition {
            name: "list_events".into(),
            description: "List events.".into(),
            input_schema: json!({"type": "object"}),
        };
        for round in 0..3 {
            let req = InferenceRequest::new(
                h.pid,
                h.token.clone(),
                "question".into(),
                InferenceOptions {
                    max_tokens: 100,
                    ..Default::default()
                },
                Some("local".into()),
                vec![],
            )
            .with_continuation(ContinuationRequest::first_turn(
                authority.owner_of(&h.token),
                None,
                vec![tool.clone()],
            ));
            let sent = req.clone();
            match h.port.complete(req) {
                Err(InferenceError::MalformedResponse(message)) => {
                    assert_eq!(message, expected, "{label} round {round}")
                }
                other => panic!("{label}: expected the cassette's refusal, got {other:?}"),
            }
            assert!(matches!(
                sent.continuation().and_then(ContinuationRequest::outcome),
                Some(ContinuationOutcome::Refused(
                    ContinuationRefusal::ProviderUnsupported
                        | ContinuationRefusal::RecordingUnsupported
                ))
            ));
        }
        // A stand-in of every artifact kind is refused the same way.
        for kind in ALL_KINDS {
            let held = HeldContinuation::replay_only(ContinuationEvidence::of(kind, b"x"));
            let req = InferenceRequest::new(
                h.pid,
                h.token.clone(),
                "question".into(),
                InferenceOptions {
                    max_tokens: 100,
                    ..Default::default()
                },
                Some("local".into()),
                vec![],
            )
            .with_continuation(ContinuationRequest::resumed(
                authority.owner_of(&h.token),
                None,
                vec![tool.clone()],
                held,
                vec![],
            ));
            let sent = req.clone();
            match h.port.complete(req) {
                Err(InferenceError::MalformedResponse(message)) => {
                    assert_eq!(message, expected, "{label} {kind:?}")
                }
                other => panic!("{label} {kind:?}: expected the refusal, got {other:?}"),
            }
            assert!(
                matches!(
                    sent.continuation().and_then(ContinuationRequest::outcome),
                    Some(ContinuationOutcome::Dropped(
                        ContinuationRefusal::ProviderUnsupported
                            | ContinuationRefusal::RecordingUnsupported
                    ))
                ),
                "{label} {kind:?}: the presented artifact is dropped"
            );
        }
        assert_eq!(spend(), spent, "{label}: not spend");
        assert_eq!(
            h.attempts(),
            attempts,
            "{label}: no reservation was written"
        );
        assert_eq!(
            wire.posts.load(Ordering::SeqCst),
            0,
            "{label}: no transport call"
        );
        assert_eq!(cursor(), at, "{label}: the cursor did not move");
        // The epoch's one admission is still there: an ordinary request is not refused for it.
        let ordinary = h.call(10, &[]);
        assert!(
            !matches!(
                &ordinary,
                Err(InferenceError::ProviderRejected { message, .. }) if message == "budget_admissions"
            ),
            "{label}: the refused continuations consumed the admission: {ordinary:?}"
        );
    }
    assert_eq!(std::fs::read(&committed).unwrap(), before);
}

/// The fixture replay provider has the same preflight, behind the same guard.
#[cfg(feature = "fixture_replay")]
#[test]
fn a_fixture_replay_provider_refuses_a_continuation_before_a_reservation() {
    use maos_domain::ports::continuation::{
        AuthenticatedScope, ContinuationEvidence, ContinuationRequest, HeldContinuation,
        OwnerAuthority, ToolDefinition,
    };
    use maos_providers::fixture_replay::FixtureReplayProvider;
    let policy = json!({
        "version": 1, "delta_ms": 1000, "max_admissions": 1, "max_outstanding": 4,
        "max_attempt_micro_usd": 50_000,
        "prices": [{"provider":"local","model":"claude-haiku-5-5","in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000,"default":true}],
        "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 1_000_000}],
    })
    .to_string();
    let fixture = Arc::new(FixtureReplayProvider::new(vec![]));
    let shared = Arc::clone(&fixture);
    let h = Bud::with_driver(Plane::sso(override_permit(&alice())), &policy, move |_| {
        shared as Arc<dyn Provider>
    });
    h.ctl.tick().unwrap();
    let attempts = h.attempts();
    let authority = OwnerAuthority::new(|_| {
        Some(AuthenticatedScope {
            principal: "alice".into(),
            task: "task-1".into(),
        })
    });
    for _ in 0..3 {
        let req = InferenceRequest::new(
            h.pid,
            h.token.clone(),
            "question".into(),
            InferenceOptions {
                max_tokens: 100,
                ..Default::default()
            },
            Some("local".into()),
            vec![],
        )
        .with_continuation(ContinuationRequest::first_turn(
            authority.owner_of(&h.token),
            None,
            vec![ToolDefinition {
                name: "list_events".into(),
                description: "List events.".into(),
                input_schema: json!({"type": "object"}),
            }],
        ));
        match h.port.complete(req) {
            Err(InferenceError::MalformedResponse(message)) => {
                assert_eq!(
                    message,
                    "request refused: continuation provider_unsupported"
                )
            }
            other => panic!("expected the fixture provider's refusal, got {other:?}"),
        }
    }
    // A stand-in of every artifact kind is refused the same way.
    for kind in ALL_KINDS {
        let req = InferenceRequest::new(
            h.pid,
            h.token.clone(),
            "question".into(),
            InferenceOptions {
                max_tokens: 100,
                ..Default::default()
            },
            Some("local".into()),
            vec![],
        )
        .with_continuation(ContinuationRequest::resumed(
            authority.owner_of(&h.token),
            None,
            vec![ToolDefinition {
                name: "list_events".into(),
                description: "List events.".into(),
                input_schema: json!({"type": "object"}),
            }],
            HeldContinuation::replay_only(ContinuationEvidence::of(kind, b"x")),
            vec![],
        ));
        match h.port.complete(req) {
            Err(InferenceError::MalformedResponse(message)) => {
                assert_eq!(
                    message, "request refused: continuation provider_unsupported",
                    "{kind:?}"
                )
            }
            other => panic!("{kind:?}: expected the fixture provider's refusal, got {other:?}"),
        }
    }
    assert_eq!(h.attempts(), attempts, "no reservation was written");
    assert!(fixture.recorded_calls().is_empty());
}

/// A recording wrapped around a live driver refuses what that driver would refuse before anything
/// is reserved: the guard asks the recording wrapper, so a wrapper that answered for itself alone
/// would let the reservation be written and the admission consumed for a call that never happens.
/// The policy ceiling is high enough that the cap liability cannot refuse first, so the refusal
/// observed is the driver's own.
#[test]
fn a_recording_provider_refuses_the_drivers_intent_before_a_reservation() {
    use maos_bin::cassette_replay::{CassetteRecordProvider, CassetteRecorder};
    use maos_domain::ports::inference::{Effort, ReasoningIntent, Unsatisfiable};
    let policy = json!({
        "version": 1, "delta_ms": 1000, "max_admissions": 1, "max_outstanding": 4,
        "max_attempt_micro_usd": 50_000,
        "prices": [{"provider":"local","model":"claude-fable-5","in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000,"default":true}],
        "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 1_000_000}],
    })
    .to_string();
    let wire = Arc::new(Wire {
        posts: AtomicUsize::new(0),
        reply: StdMutex::new(b"not json".to_vec()),
    });
    let transport = Arc::clone(&wire);
    let dir = tempfile::tempdir().unwrap();
    let recording = dir.path().join("recording.json");
    let h = Bud::with_driver(Plane::sso(override_permit(&alice())), &policy, move |_| {
        let inner = Arc::new(
            maos_providers::AnthropicProvider::with_api_key(
                maos_domain::outbound::fixture::policed(transport),
                "https://api.anthropic.com".into(),
                "claude-fable-5".into(),
                "fake-key".into(),
            )
            .unwrap(),
        );
        let recorder = Arc::new(CassetteRecorder::new(
            recording,
            "spirit".into(),
            "s".into(),
        ));
        Arc::new(CassetteRecordProvider::new(inner, recorder)) as Arc<dyn Provider>
    });
    h.ctl.tick().unwrap();
    let request = |intent: ReasoningIntent| {
        let options = InferenceOptions {
            max_tokens: 10,
            ..Default::default()
        };
        h.port.complete(
            InferenceRequest::new(
                h.pid,
                h.token.clone(),
                "hello".into(),
                options,
                Some("local".into()),
                vec![],
            )
            .with_reasoning(intent),
        )
    };
    // `claude-fable-5` has no off switch: refused under `Refuse` before the wire.
    for _ in 0..3 {
        match request(ReasoningIntent {
            effort: Some(Effort::Off),
            if_unsatisfiable: Unsatisfiable::Refuse,
        }) {
            Err(InferenceError::MalformedResponse(message)) => assert_eq!(
                message,
                "reasoning intent unsatisfiable: thinking_off_unavailable"
            ),
            other => panic!("expected the driver's refusal, got {other:?}"),
        }
    }
    assert_eq!(wire.posts.load(Ordering::SeqCst), 0, "no transport call");
    assert_eq!(h.attempts(), vec![], "no reservation was written");
    // The epoch's one admission survived: the sendable control is dispatched and charged.
    assert!(request(ReasoningIntent::default()).is_err());
    assert_eq!(wire.posts.load(Ordering::SeqCst), 1);
    assert_eq!(h.attempts().len(), 1);
}

/// What the OpenAI Responses request cannot carry is refused before anything is reserved, like
/// any local refusal: an output cap under the Responses minimum, a requested temperature or an
/// effort the model has no level for under `Refuse`, and a Sol version the profile does not
/// select (priced and admitted by the budget, so only the driver can refuse it). None makes a
/// transport call, spends, writes a ledger record or consumes the epoch's one admission.
#[test]
fn a_request_the_responses_dialect_cannot_carry_is_refused_before_a_reservation() {
    use maos_domain::ports::inference::{Effort, ReasoningIntent, Unsatisfiable};
    let policy = json!({
        "version": 1, "delta_ms": 1000, "max_admissions": 1, "max_outstanding": 1,
        "max_attempt_micro_usd": 50_000,
        "prices": [{"provider":"local","model":"gpt-6.1-sol","in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000,"default":true},
                   {"provider":"local","model":"gpt-6.2-sol","in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000}],
        "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 100_000}],
    })
    .to_string();
    let wire = Arc::new(Wire {
        posts: AtomicUsize::new(0),
        reply: StdMutex::new(b"not json".to_vec()),
    });
    let transport = Arc::clone(&wire);
    let h = Bud::with_driver(Plane::sso(override_permit(&alice())), &policy, move |_| {
        Arc::new(
            maos_providers::OpenAiProvider::with_api_key(
                maos_domain::outbound::fixture::policed(transport),
                "https://api.openai.com".into(),
                "gpt-6.1-sol".into(),
                "fake-key".into(),
            )
            .unwrap(),
        )
    });
    h.ctl.tick().unwrap();
    let request = |max_tokens: u32,
                   temperature: Option<f32>,
                   effort: Option<Effort>,
                   if_unsatisfiable: Unsatisfiable,
                   model: Option<&str>| {
        let options = InferenceOptions {
            max_tokens,
            temperature,
            model_id: model.map(str::to_owned),
        };
        h.port.complete(
            InferenceRequest::new(
                h.pid,
                h.token.clone(),
                "hello".into(),
                options,
                Some("local".into()),
                vec![],
            )
            .with_reasoning(ReasoningIntent {
                effort,
                if_unsatisfiable,
            }),
        )
    };
    let spend = || {
        h.p.world
            .transparency_log
            .budget_spend(SPIRIT, "2023-11")
            .unwrap()
    };
    // The driver's own refusals, not the budget's: a budget refusal (a 503 code) would mean the
    // driver was not reached.
    let refusal = |result: Result<InferenceResponse, InferenceError>, expected: &str| match result {
        Err(InferenceError::MalformedResponse(message)) => assert_eq!(message, expected),
        other => panic!("expected the driver's refusal `{expected}`, got {other:?}"),
    };

    for _ in 0..2 {
        refusal(
            request(15, None, None, Unsatisfiable::DegradeAndRecord, None),
            "request refused: the output cap is below the Responses minimum",
        );
        refusal(
            request(20, Some(0.25), None, Unsatisfiable::Refuse, None),
            "reasoning intent unsatisfiable: sampling_not_sent",
        );
        refusal(
            request(20, None, Some(Effort::Off), Unsatisfiable::Refuse, None),
            "reasoning intent unsatisfiable: thinking_off_unavailable",
        );
        refusal(
            request(20, None, Some(Effort::Minimal), Unsatisfiable::Refuse, None),
            "reasoning intent unsatisfiable: effort_not_carried",
        );
        let refused = request(
            20,
            None,
            None,
            Unsatisfiable::DegradeAndRecord,
            Some("gpt-6.2-sol"),
        );
        assert!(
            matches!(refused, Err(InferenceError::ModelPinRefused)),
            "{refused:?}"
        );
    }
    assert_eq!(wire.posts.load(Ordering::SeqCst), 0, "no transport call");
    assert_eq!(spend(), 0, "a refused request is not spend");
    assert_eq!(
        h.attempts(),
        vec![],
        "a refused request writes no reservation"
    );

    // Control: the admission is still available, so a sendable request whose reply is
    // malformed was dispatched and stays charged at its reservation.
    assert!(request(20, Some(0.25), None, Unsatisfiable::DegradeAndRecord, None).is_err());
    assert_eq!(wire.posts.load(Ordering::SeqCst), 1);
    assert_eq!(spend(), 106_000);
}

/// One Responses request through the budget guard with `reply` on the wire: the driver is the
/// OpenAI one on a priced Sol pin, the epoch has one admission. Returns the call's result, the
/// transport call count and the ledger rows `(state, reserved, settled)`.
fn responses_exchange(
    reply: serde_json::Value,
    max_tokens: u32,
) -> (
    Result<InferenceResponse, InferenceError>,
    usize,
    Vec<(String, i64, Option<i64>)>,
) {
    let policy = json!({
        "version": 1, "delta_ms": 1000, "max_admissions": 1, "max_outstanding": 1,
        "max_attempt_micro_usd": 50_000,
        "prices": [{"provider":"local","model":"gpt-6.1-sol","in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000,"default":true}],
        "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 100_000}],
    })
    .to_string();
    let wire = Arc::new(Wire {
        posts: AtomicUsize::new(0),
        reply: StdMutex::new(serde_json::to_vec(&reply).unwrap()),
    });
    let transport = Arc::clone(&wire);
    let h = Bud::with_driver(Plane::sso(override_permit(&alice())), &policy, move |_| {
        Arc::new(
            maos_providers::OpenAiProvider::with_api_key(
                maos_domain::outbound::fixture::policed(transport),
                "https://api.openai.com".into(),
                "gpt-6.1-sol".into(),
                "fake-key".into(),
            )
            .unwrap(),
        )
    });
    h.ctl.tick().unwrap();
    let options = InferenceOptions {
        max_tokens,
        temperature: None,
        model_id: None,
    };
    let result = h.port.complete(InferenceRequest::new(
        h.pid,
        h.token.clone(),
        "hello".into(),
        options,
        Some("local".into()),
        vec![],
    ));
    (result, wire.posts.load(Ordering::SeqCst), h.attempts())
}

fn cut_off(usage: Option<serde_json::Value>) -> serde_json::Value {
    let mut reply = json!({
        "id": "resp-cut", "model": "gpt-6.1-sol", "status": "incomplete",
        "incomplete_details": { "reason": "max_output_tokens" },
        "output": [{ "type": "message", "role": "assistant",
                    "content": [{ "type": "output_text", "text": "Hel" }] }],
    });
    if let Some(usage) = usage {
        reply["usage"] = usage;
    }
    reply
}

/// A cut-off Responses reply with no usable usage is a malformed reply, so the request stays
/// charged at its full reservation; the same reply with valid usage settles at the actual charge,
/// which differs from the reservation.
#[test]
fn a_cut_off_responses_reply_without_usage_keeps_the_full_reservation() {
    // 64 output tokens reserve 1000 * 100 + 64 * 300 per price unit.
    let reserved = 100_000 + 64 * 300;
    for (name, usage) in [
        ("absent usage", None),
        ("null usage", Some(serde_json::Value::Null)),
    ] {
        let (result, posts, attempts) = responses_exchange(cut_off(usage), 64);
        assert!(
            matches!(result, Err(InferenceError::MalformedResponse(_))),
            "{name}: {result:?}"
        );
        assert_eq!(posts, 1, "{name}");
        assert_eq!(attempts.len(), 1, "{name}");
        let (state, held, settled) = &attempts[0];
        assert_eq!(*held, reserved, "{name}");
        assert_eq!(
            settled.unwrap_or(*held),
            reserved,
            "{name}: charged at the reservation ({state})"
        );
    }
    let (result, posts, attempts) = responses_exchange(
        cut_off(Some(json!({ "input_tokens": 11, "output_tokens": 30 }))),
        64,
    );
    result.expect("a cut-off reply with usage is an answer");
    assert_eq!(posts, 1);
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].1, reserved);
    assert_eq!(
        attempts[0].2,
        Some(11 * 100 + 30 * 300),
        "the actual charge"
    );
}

/// The Responses output cap has a ceiling: one above it is refused by the driver before a
/// reservation (no transport call, no spend, no ledger row), the ceiling itself is sent and, as
/// a dispatched request with a malformed reply, charged at its reservation. The budget ceilings
/// here are high enough that only the driver can refuse.
#[test]
fn a_responses_output_cap_above_the_model_maximum_is_refused_before_a_reservation() {
    let (result, posts, attempts) = responses_exchange(json!({}), 128_001);
    match result {
        Err(InferenceError::MalformedResponse(message)) => assert_eq!(
            message,
            "request refused: the output cap is above the model's maximum"
        ),
        other => panic!("expected the driver's refusal, got {other:?}"),
    }
    assert_eq!(posts, 0, "no transport call");
    assert_eq!(attempts, vec![], "a refused request writes no reservation");

    let (result, posts, attempts) = responses_exchange(json!({}), 128_000);
    assert!(
        matches!(result, Err(InferenceError::MalformedResponse(_))),
        "{result:?}"
    );
    assert_eq!(posts, 1, "the ceiling itself is sent");
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].1, 100_000 + 128_000 * 300);
}

/// A Kimi Chat reply cut off with a null content is refused as malformed, yet its validated usage
/// reaches the host through the capture slot exactly as a counting host would read it, and the
/// request is settled at the actual cost of that validated usage. A reply whose model receipt
/// differs publishes nothing and stays charged at its reservation.
#[test]
fn kimi_refused_usage_is_visible_to_the_host_and_settles_at_its_actual_cost() {
    // 64 output tokens reserve 1000 * 100 + 64 * 300 per price unit.
    let reserved = 100_000 + 64 * 300;
    let reply = |model: &str| {
        json!({
            "model": model,
            "choices": [{ "message": { "content": null }, "finish_reason": "length" }],
            "usage": { "prompt_tokens": 11, "completion_tokens": 30 },
        })
    };
    for (returned, published) in [("kimi-k3.1-pro", true), ("kimi-k3.2-pro", false)] {
        let policy = json!({
            "version": 1, "delta_ms": 1000, "max_admissions": 1, "max_outstanding": 1,
            "max_attempt_micro_usd": 50_000,
            "prices": [{"provider":"local","model":"kimi-k3.1-pro","in_micro_per_1k":100,
                        "out_micro_per_1k":300,"max_input_tokens":1000,"default":true}],
            "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 100_000}],
        })
        .to_string();
        let wire = Arc::new(Wire {
            posts: AtomicUsize::new(0),
            reply: StdMutex::new(serde_json::to_vec(&reply(returned)).unwrap()),
        });
        let transport = Arc::clone(&wire);
        let h = Bud::with_driver(Plane::sso(override_permit(&alice())), &policy, move |_| {
            Arc::new(
                maos_providers::OpenAiProvider::compatible(
                    "kimi",
                    maos_domain::ports::SecretKey::KimiApiKey,
                    maos_domain::outbound::fixture::policed(transport),
                    "https://api.moonshot.ai".into(),
                    "kimi-k3.1-pro".into(),
                    Some(Arc::new(KimiKey("fake-kimi-key-0123456789"))),
                )
                .unwrap(),
            )
        });
        h.ctl.tick().unwrap();
        let slot = Arc::new(std::sync::OnceLock::new());
        let result = h.port.complete(
            InferenceRequest::new(
                h.pid,
                h.token.clone(),
                "hello".into(),
                InferenceOptions {
                    max_tokens: 64,
                    temperature: None,
                    model_id: None,
                },
                Some("local".into()),
                vec![],
            )
            .with_model_observation(Arc::clone(&slot)),
        );
        assert!(
            matches!(result, Err(InferenceError::MalformedResponse(_))),
            "{returned}: {result:?}"
        );
        assert_eq!(wire.posts.load(Ordering::SeqCst), 1, "{returned}");
        let seen = slot.get().map(|seen| {
            (
                seen.usage.input_tokens,
                seen.usage.output_tokens,
                seen.matches(),
            )
        });
        assert_eq!(seen, published.then_some((11, 30, true)), "{returned}");
        let attempts = h.attempts();
        assert_eq!(attempts.len(), 1, "{returned}");
        let (state, held, settled) = &attempts[0];
        assert_eq!(*held, reserved, "{returned}");
        // A validated reply from the priced model is billed for its usage; one from another
        // model stays charged at the reservation.
        let charged = if published {
            11 * 100 + 30 * 300
        } else {
            reserved
        };
        assert_eq!(
            settled.unwrap_or(*held),
            charged,
            "{returned}: charged amount ({state})"
        );
        assert_eq!(
            *settled,
            published.then_some(charged),
            "{returned}: settled amount"
        );
    }
}

/// Two dispatches that share one observation slot are each settled by their OWN reply: a cheap
/// first reply (validated usage, refused) fills the slot and settles at its actual cost, then a
/// second reply that errors without publishing anything stays charged at its reservation rather
/// than at the first reply's cost. A request carrying no slot (a replay) is passed on unchanged:
/// the driver sees no capture and the refused reply stays at its reservation.
#[test]
fn kimi_refused_usage_each_dispatch_settles_on_its_own_observation() {
    let reserved = 100_000 + 64 * 300;
    let policy = json!({
        "version": 1, "delta_ms": 1000, "max_admissions": 3, "max_outstanding": 1,
        "max_attempt_micro_usd": 50_000,
        "prices": [{"provider":"local","model":"kimi-k3.1-pro","in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000,"default":true}],
        "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 100_000}],
    })
    .to_string();
    let cut = |usage: Option<serde_json::Value>| {
        let mut reply = json!({
            "model": "kimi-k3.1-pro",
            "choices": [{ "message": { "content": null }, "finish_reason": "length" }],
        });
        if let Some(usage) = usage {
            reply["usage"] = usage;
        }
        serde_json::to_vec(&reply).unwrap()
    };
    let wire = Arc::new(Wire {
        posts: AtomicUsize::new(0),
        reply: StdMutex::new(cut(Some(
            json!({ "prompt_tokens": 11, "completion_tokens": 30 }),
        ))),
    });
    let transport = Arc::clone(&wire);
    let h = Bud::with_driver(Plane::sso(override_permit(&alice())), &policy, move |_| {
        Arc::new(
            maos_providers::OpenAiProvider::compatible(
                "kimi",
                maos_domain::ports::SecretKey::KimiApiKey,
                maos_domain::outbound::fixture::policed(transport),
                "https://api.moonshot.ai".into(),
                "kimi-k3.1-pro".into(),
                Some(Arc::new(KimiKey("fake-kimi-key-0123456789"))),
            )
            .unwrap(),
        )
    });
    h.ctl.tick().unwrap();
    let request = || {
        InferenceRequest::new(
            h.pid,
            h.token.clone(),
            "hello".into(),
            InferenceOptions {
                max_tokens: 64,
                temperature: None,
                model_id: None,
            },
            Some("local".into()),
            vec![],
        )
    };
    let slot = Arc::new(std::sync::OnceLock::new());
    let first = h
        .port
        .complete(request().with_model_observation(Arc::clone(&slot)));
    assert!(matches!(first, Err(InferenceError::MalformedResponse(_))));
    assert!(slot.get().is_some(), "the first reply published its usage");

    *wire.reply.lock().unwrap() = cut(None);
    let second = h
        .port
        .complete(request().with_model_observation(Arc::clone(&slot)));
    assert!(matches!(second, Err(InferenceError::MalformedResponse(_))));

    let attempts = h.attempts();
    assert_eq!(attempts.len(), 2);
    assert_eq!(
        attempts[0].2,
        Some(11 * 100 + 30 * 300),
        "the first reply's own usage"
    );
    assert_eq!(
        (attempts[1].1, attempts[1].2),
        (reserved, None),
        "the second attempt stays at its reservation"
    );

    // No slot: passed through unchanged, no capture, nothing published, reservation kept.
    let bare = request();
    assert!(!bare.captures_model_observation());
    let third = h.port.complete(bare.clone());
    assert!(matches!(third, Err(InferenceError::MalformedResponse(_))));
    assert!(bare.model_observation().is_none());
    let attempts = h.attempts();
    assert_eq!(attempts.len(), 3);
    assert_eq!((attempts[2].1, attempts[2].2), (reserved, None));
    assert_eq!(wire.posts.load(Ordering::SeqCst), 3);
}

/// Whether a request carries an observation slot is one read of the installed `Option`: an
/// empty slot, a filled slot and a slot another dispatch fills meanwhile all count as installed,
/// and only a request with none does not.
#[test]
fn kimi_refused_usage_an_installed_observation_slot_is_detected_whatever_it_holds() {
    let bare = InferenceRequest::new(
        1,
        CapabilityToken::new(maos_domain::invariants::i1::TokenId::ZERO, 1, 0, [0; 64]),
        "p".into(),
        InferenceOptions::default(),
        None,
        vec![],
    );
    assert!(!bare.has_model_observation_slot());
    let slot = Arc::new(std::sync::OnceLock::new());
    let installed = bare.clone().with_model_observation(Arc::clone(&slot));
    assert!(installed.has_model_observation_slot());
    assert!(installed.captures_model_observation());
    assert!(slot
        .set(ModelObservation {
            provider_id: "p".into(),
            requested_model: "m".into(),
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            returned_model: Some("m".into()),
            applied: Applied::NOT_CAPTURED,
            reasoning_tokens: None,
        })
        .is_ok());
    assert!(installed.has_model_observation_slot());
    assert!(!installed.captures_model_observation());
}

/// A pin the driver refuses because it equals the credential it holds is refused behind the real
/// budget guard before anything is reserved, although the pin is a known model with a price: the
/// driver's typed refusal, no attempt row, no transport call and no admission consumed (the
/// epoch's one admission still serves the sendable control).
#[test]
fn kimi_refused_usage_a_pin_equal_to_the_credential_is_refused_before_a_reservation() {
    let policy = json!({
        "version": 1, "delta_ms": 1000, "max_admissions": 1, "max_outstanding": 1,
        "max_attempt_micro_usd": 50_000,
        "prices": [{"provider":"local","model":"kimi-k3.1-pro","in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000,"default":true},
                   {"provider":"local","model":"kimi-k3.2-pro","in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000}],
        "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 100_000}],
    })
    .to_string();
    let wire = Arc::new(Wire {
        posts: AtomicUsize::new(0),
        reply: StdMutex::new(
            serde_json::to_vec(&json!({
                "model": "kimi-k3.1-pro",
                "choices": [{ "message": { "content": null }, "finish_reason": "length" }],
                "usage": { "prompt_tokens": 11, "completion_tokens": 30 },
            }))
            .unwrap(),
        ),
    });
    let transport = Arc::clone(&wire);
    let h = Bud::with_driver(Plane::sso(override_permit(&alice())), &policy, move |_| {
        Arc::new(
            maos_providers::OpenAiProvider::compatible(
                "kimi",
                maos_domain::ports::SecretKey::KimiApiKey,
                maos_domain::outbound::fixture::policed(transport),
                "https://api.moonshot.ai".into(),
                "kimi-k3.1-pro".into(),
                Some(Arc::new(KimiKey("kimi-k3.2-pro"))),
            )
            .unwrap(),
        )
    });
    h.ctl.tick().unwrap();
    let request = |model: Option<&str>| {
        h.port.complete(InferenceRequest::new(
            h.pid,
            h.token.clone(),
            "hello".into(),
            InferenceOptions {
                max_tokens: 64,
                temperature: None,
                model_id: model.map(str::to_owned),
            },
            Some("local".into()),
            vec![],
        ))
    };
    for _ in 0..3 {
        let result = request(Some("kimi-k3.2-pro"));
        assert!(
            matches!(result, Err(InferenceError::ModelPinRefused)),
            "{result:?}"
        );
    }
    assert_eq!(wire.posts.load(Ordering::SeqCst), 0, "no transport call");
    assert_eq!(h.attempts(), vec![], "a refused pin writes no reservation");

    // Control: the one admission is still available for a sendable request.
    let result = request(None);
    assert!(
        matches!(result, Err(InferenceError::MalformedResponse(_))),
        "{result:?}"
    );
    assert_eq!(wire.posts.load(Ordering::SeqCst), 1);
    assert_eq!(h.attempts().len(), 1);
}

#[path = "anthropic_tool_budget_35_6.rs"]
mod anthropic_tool_budget_35_6;

#[path = "system_prompt_budget_36_3.rs"]
mod system_prompt_budget_36_3;

/// The Kimi credential store of [`kimi_refused_usage_is_visible_to_the_host_and_settles_at_its_actual_cost`].
struct KimiKey(&'static str);

impl maos_domain::ports::SecretStore for KimiKey {
    fn get(
        &self,
        _key: maos_domain::ports::SecretKey,
    ) -> Result<Option<String>, maos_domain::ports::SecretStoreError> {
        Ok(Some(self.0.into()))
    }
    fn put(
        &self,
        _key: maos_domain::ports::SecretKey,
        _value: &str,
    ) -> Result<(), maos_domain::ports::SecretStoreError> {
        unimplemented!()
    }
    fn delete(
        &self,
        _key: maos_domain::ports::SecretKey,
    ) -> Result<maos_domain::ports::SecretDeleteStatus, maos_domain::ports::SecretStoreError> {
        unimplemented!()
    }
    fn is_healthy(&self) -> bool {
        true
    }
}

const DAY_NS: u64 = 86_400_000_000_000;

/// R6 — time going backwards across a month is refused at the tick and at admission, and a
/// pending halt of the NEWER window is never closed by the older clock.
#[test]
fn r6_a_backward_month_is_refused_and_never_closes_the_newer_window() {
    let h = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(1000, 2, 2, 1000, 100, 300),
    );
    h.time.set(40 * DAY_NS); // 2023-12
    let halt = h.breach();
    assert!(halt.starts_with(HALT_PREFIX));
    h.time.set(0); // 2023-11 again: a regression
    assert!(h.ctl.tick().is_err(), "the regressed tick is refused");
    assert_eq!(
        h.ctl.pending().unwrap().len(),
        1,
        "the newer halt stays pending"
    );
    let before = h.local.count();
    h.refused_with(h.call(10, &[]), "budget_window_regressed");
    assert_eq!(h.local.count(), before);
    assert!(Bud::mint(&h.p, h.pid).is_err(), "the deny stays");
}

/// R7 — a tick whose deny publication cannot be completed (the pending set is unreadable) fails
/// and renews nothing; it is never reported as a successful tick.
#[test]
fn r7_an_unpublishable_tick_fails_and_renews_nothing() {
    let h = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(100_000, 4, 4, 1000, 100, 300),
    );
    h.p.db()
        .execute_batch(
            "INSERT INTO budget_limit (subject, window, limit_micro, version) \
             VALUES ('ghost', '2023-11', 'x', 1); \
             INSERT INTO budget_episode (halt_id, subject, window, state, limit_micro, spend_num, \
                                         published, created_ns) \
             VALUES ('bh-corrupt', 'ghost', '2023-11', 'pending', 1, 1, 0, 1);",
        )
        .unwrap();
    assert!(h.ctl.tick().is_err(), "the failed publication is reported");
    h.refused_with(h.call(10, &[]), "budget_epoch_closed");
}

/// R8 — an override whose re-evaluation cannot be completed stays FENCED: the approval is
/// reported committed with enforcement pending (not an ordinary completion), the deny is not
/// published away and admission stays refused until a reconciliation succeeds.
#[test]
fn r8_a_committed_override_stays_fenced_until_reevaluation_succeeds() {
    let h = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(1000, 2, 2, 1000, 100, 300),
    );
    let halt = h.breach();
    h.p.db()
        .execute(
            "INSERT INTO budget_attempt (attempt_id, subject, window, pid, boot_id, reserved_num, \
                                         state) VALUES ('at-corrupt', ?1, '2023-11', 1, 1, 'x', 'reserved')",
            [SPIRIT],
        )
        .unwrap();
    let run = h.p.ctl(
        Some(&h.p.t.alice),
        &[
            "budget",
            "override",
            SPIRIT,
            "--halt",
            &halt,
            "--limit",
            "100000",
            "--expected-version",
            "1",
            "--intent",
            "raise",
        ],
    );
    run.exit(1);
    assert!(
        run.stderr.contains("budget_enforcement_pending"),
        "{}",
        run.text()
    );
    assert_eq!(h.limit_row(), (100_000, 2), "the approval IS committed");
    assert!(h.ctl.pending().unwrap().is_empty());
    assert!(
        Bud::mint(&h.p, h.pid).is_err(),
        "the deny was not published away"
    );
    let before = h.local.count();
    h.refused_with(h.call(10, &[]), "budget_halted");
    assert_eq!(h.local.count(), before);
    // Repair the read; the next reconciliation releases the fence.
    h.p.db()
        .execute(
            "DELETE FROM budget_attempt WHERE attempt_id = 'at-corrupt'",
            [],
        )
        .unwrap();
    h.ctl.tick().unwrap();
    assert!(Bud::mint(&h.p, h.pid).is_ok());
    h.call(10, &[])
        .expect("headroom after the successful reconciliation");
}

/// R9a — a present-but-EMPTY policy variable is a boot refusal; only an unset one disables.
#[test]
fn r9_an_empty_policy_variable_is_refused_and_unset_is_disabled() {
    assert!(BudgetPolicy::from_var(None).unwrap().is_none());
    assert!(BudgetPolicy::from_var(Some("".into())).is_err());
}

/// R9b — the policy file is read through the protected reader: a group-writable file and a
/// symlink are refused; a protected file loads.
#[test]
fn r9_the_policy_file_must_be_protected() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let file = dir.path().join("budget.json");
    std::fs::write(&file, policy_json(1000, 2, 2, 1000, 100, 300)).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(BudgetPolicy::from_var(Some(file.clone().into()))
        .unwrap()
        .is_some());
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o660)).unwrap();
    assert!(
        BudgetPolicy::from_var(Some(file.clone().into())).is_err(),
        "group-writable"
    );
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    let link = dir.path().join("link.json");
    symlink(&file, &link).unwrap();
    assert!(
        BudgetPolicy::from_var(Some(link.into())).is_err(),
        "symlink"
    );
}

/// R10 — the price book is pinned with the durable window: a controller over the same ledger
/// with a different book refuses at the tick and at admission for that window.
#[test]
fn r10_a_changed_price_book_cannot_reprice_the_active_window() {
    let h = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(100_000, 4, 4, 1000, 100, 300),
    );
    h.ctl.tick().unwrap();
    let repriced = Arc::new(BudgetPolicy::parse(&policy_json(100_000, 4, 4, 1000, 1, 1)).unwrap());
    let ctl = BudgetControl::open(
        repriced,
        Arc::clone(&h.p.world.transparency_log),
        h.time.clone(),
        BOOT + 1,
        Arc::clone(&h.p.world.policy),
        Arc::new(DenyPublisher::default()),
    )
    .unwrap();
    Bud::bind(&ctl, &h.p);
    assert!(ctl.tick().is_err(), "the repriced tick is refused");
    assert_eq!(
        code_of(ctl.admit("local", &probe_request(&h))),
        "budget_price_book"
    );
    h.call(10, &[]).expect("the pinned book still admits");
}

/// R11 — admission and completion rows carry a fingerprint of an unverified budget subject; the
/// subject text appears only in the ledger-vouched decision row.
#[test]
fn r11_unverified_budget_targets_are_fingerprinted() {
    let h = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(1000, 2, 2, 1000, 100, 300),
    );
    let subject = "attacker.chosen-subject";
    let denied = h.p.ctl(
        Some(&h.p.t.bob),
        &[
            "budget",
            "override",
            subject,
            "--halt",
            "bh-00000000000000000000000000000000",
            "--limit",
            "5",
            "--expected-version",
            "1",
            "--intent",
            "x",
        ],
    );
    denied.exit(77);
    let rows: Vec<_> =
        h.p.decisions()
            .into_iter()
            .filter(|r| r.action == "budget.override")
            .collect();
    assert!(!rows.is_empty());
    for row in &rows {
        assert!(row.target.starts_with("budget:fp-"), "{}", row.target);
    }
    assert!(
        !h.p.everything().contains(subject),
        "the subject text was persisted"
    );
}

/// R12 — the operator's rationale is never persisted: an opaque short token in it appears in no
/// row; the approval row carries only the digest/length reference.
#[test]
fn r12_the_rationale_is_persisted_as_a_reference_only() {
    let h = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(1000, 2, 2, 1000, 100, 300),
    );
    let halt = h.breach();
    let secret = "opaqueBearerValue0123456789";
    h.ctl
        .override_limit("operator:test", SPIRIT, &halt, 5000, 1, secret)
        .unwrap();
    let rows = h.approvals();
    assert_eq!(rows[0].intent, rationale_ref(secret));
    assert!(!h.p.everything().contains(secret));
}

/// An effort level the Anthropic driver has no wire encoding for is refused under `Refuse` before
/// anything is reserved, through the real driver and through a recording wrapped around it: no
/// POST, no ledger record, no admission consumed. The ceiling is far above any reservation, so the
/// refusal observed is the driver's own, and the exact message names the degradation that could
/// not be honored. A request that degrades instead is dispatched and charged once.
#[test]
fn anthropic_effort_truth_a_level_the_wire_cannot_carry_is_refused_before_a_reservation() {
    use maos_bin::cassette_replay::{CassetteRecordProvider, CassetteRecorder};
    use maos_domain::ports::inference::{Effort, ReasoningIntent, Unsatisfiable};
    let policy = json!({
        "version": 1, "delta_ms": 1000, "max_admissions": 1, "max_outstanding": 4,
        "max_attempt_micro_usd": 50_000,
        "prices": [{"provider":"local","model":"claude-haiku-4-5","in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000,"default":true},
                   {"provider":"local","model":"claude-sonnet-5-5","in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000}],
        "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 1_000_000}],
    })
    .to_string();
    // The first model cannot think on a request this driver builds; the second thinks by default.
    let pins = [
        ("claude-haiku-4-5", "thinking_on_unavailable"),
        ("claude-sonnet-5-5", "effort_not_carried"),
    ];
    let levels = [
        Effort::Minimal,
        Effort::Low,
        Effort::Medium,
        Effort::High,
        Effort::XHigh,
        Effort::Max,
    ];
    for recording in [false, true] {
        let wire = Arc::new(Wire {
            posts: AtomicUsize::new(0),
            reply: StdMutex::new(b"not json".to_vec()),
        });
        let transport = Arc::clone(&wire);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recording.json");
        let h = Bud::with_driver(Plane::sso(override_permit(&alice())), &policy, move |_| {
            let inner = Arc::new(
                maos_providers::AnthropicProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(transport),
                    "https://api.anthropic.com".into(),
                    "claude-haiku-4-5".into(),
                    "fake-key".into(),
                )
                .unwrap(),
            );
            if recording {
                let recorder = Arc::new(CassetteRecorder::new(path, "spirit".into(), "s".into()));
                Arc::new(CassetteRecordProvider::new(inner, recorder)) as Arc<dyn Provider>
            } else {
                inner as Arc<dyn Provider>
            }
        });
        h.ctl.tick().unwrap();
        let request = |model: &str, effort: Effort, if_unsatisfiable: Unsatisfiable| {
            h.port.complete(
                InferenceRequest::new(
                    h.pid,
                    h.token.clone(),
                    "hello".into(),
                    InferenceOptions {
                        max_tokens: 10,
                        model_id: Some(model.to_owned()),
                        ..Default::default()
                    },
                    Some("local".into()),
                    vec![],
                )
                .with_reasoning(ReasoningIntent {
                    effort: Some(effort),
                    if_unsatisfiable,
                }),
            )
        };
        for (model, degradation) in pins {
            for effort in levels {
                match request(model, effort, Unsatisfiable::Refuse) {
                    Err(InferenceError::MalformedResponse(message)) => assert_eq!(
                        message,
                        format!("reasoning intent unsatisfiable: {degradation}"),
                        "{model} {effort:?} recording={recording}"
                    ),
                    other => {
                        panic!("{model} {effort:?}: expected the driver's refusal, got {other:?}")
                    }
                }
            }
        }
        assert_eq!(wire.posts.load(Ordering::SeqCst), 0, "no transport call");
        assert_eq!(h.attempts(), vec![], "no reservation was written");
        // The epoch's one admission survived: the degrading control is dispatched and charged.
        assert!(request(
            "claude-sonnet-5-5",
            Effort::High,
            Unsatisfiable::DegradeAndRecord
        )
        .is_err());
        assert_eq!(wire.posts.load(Ordering::SeqCst), 1);
        assert_eq!(h.attempts().len(), 1);
    }
}

/// A cassette replay that already knows a request drifted from its recording refuses it at the
/// guard's preflight, before anything is reserved: no ledger row, no charge, and the epoch's one
/// admission and the replay's cursor are still there for the request the recording holds.
#[test]
fn anthropic_effort_truth_a_drifted_replay_request_is_refused_before_a_reservation() {
    use maos_bin::cassette_replay::{
        CassetteRecordProvider, CassetteRecorder, CassetteReplayProvider,
    };
    use maos_domain::ports::inference::{Effort, ReasoningIntent, Unsatisfiable};
    let model = "claude-sonnet-5-5";
    let policy = json!({
        "version": 1, "delta_ms": 1000, "max_admissions": 1, "max_outstanding": 4,
        "max_attempt_micro_usd": 50_000,
        "prices": [{"provider":"local","model":model,"in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000,"default":true}],
        "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 1_000_000}],
    })
    .to_string();
    let wire = Arc::new(Wire {
        posts: AtomicUsize::new(0),
        reply: StdMutex::new(
            serde_json::to_vec(&json!({
                "model": model,
                "content": [{ "type": "text", "text": "ok" }],
                "stop_reason": "end_turn",
                "usage": { "input_tokens": 3, "output_tokens": 2 }
            }))
            .unwrap(),
        ),
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recording.json");
    let recorded = |pid: u32, token: CapabilityToken, effort: Effort| {
        InferenceRequest::new(
            pid,
            token,
            "hello".into(),
            InferenceOptions {
                max_tokens: 10,
                model_id: Some(model.to_owned()),
                ..Default::default()
            },
            Some("local".into()),
            vec![],
        )
        .with_reasoning(ReasoningIntent {
            effort: Some(effort),
            if_unsatisfiable: Unsatisfiable::DegradeAndRecord,
        })
    };
    // The recording is made through the real driver, off the guard.
    {
        let driver = maos_providers::AnthropicProvider::with_api_key(
            maos_domain::outbound::fixture::policed(
                Arc::clone(&wire) as Arc<dyn maos_domain::ports::IoSubsystemPort>
            ),
            "https://api.anthropic.com".into(),
            model.into(),
            "fake-key".into(),
        )
        .unwrap();
        let recorder = Arc::new(CassetteRecorder::new(
            path.clone(),
            "spirit".into(),
            "s".into(),
        ));
        let token = CapabilityToken::new(maos_domain::invariants::i1::TokenId::ZERO, 9, 0, [0; 64]);
        CassetteRecordProvider::new(Arc::new(driver), Arc::clone(&recorder))
            .complete(&recorded(9, token, Effort::Medium))
            .unwrap();
        recorder.flush().unwrap();
    }
    let replay = Arc::new(CassetteReplayProvider::from_file(&path, true).unwrap());
    let h = Bud::with_driver(Plane::sso(override_permit(&alice())), &policy, {
        let replay = Arc::clone(&replay);
        move |_| replay as Arc<dyn Provider>
    });
    h.ctl.tick().unwrap();
    let spend = || {
        h.p.world
            .transparency_log
            .budget_spend(SPIRIT, "2023-11")
            .unwrap()
    };
    let spent = spend();
    for effort in [Effort::Minimal, Effort::High, Effort::Max] {
        match h.port.complete(recorded(h.pid, h.token.clone(), effort)) {
            Err(InferenceError::MalformedResponse(message)) => {
                assert!(
                    message.contains("plan drift at seq 0"),
                    "{effort:?}: {message}"
                )
            }
            other => panic!("{effort:?}: expected the replay's drift refusal, got {other:?}"),
        }
        assert_eq!(
            h.attempts(),
            vec![],
            "{effort:?}: a reservation was written"
        );
        assert_eq!(spend(), spent, "{effort:?}: the refusal was charged");
    }
    assert_eq!(replay.served_plan_coverage().recorded, 0);
    // The one admission and the cursor survived: the recorded request is served and charged once.
    let served = h
        .port
        .complete(recorded(h.pid, h.token.clone(), Effort::Medium))
        .expect("the matching request is served");
    assert_eq!(served.text, "ok");
    assert_eq!(h.attempts().len(), 1);
    assert_eq!(replay.served_plan_coverage().recorded, 1);
}

/// A single-entry metered replay with two matching requests in flight: each preflight sees the
/// one entry still unserved, so both pass and both reserve; the first completion consumes it and
/// the second finds the replay exhausted. This pins the ledger exactly as it stands: the served
/// attempt settles at its usage, the other keeps its full reservation with no settlement. A
/// replay has no vendor transport, so nothing is spent anywhere and the retained charge is
/// virtual; it is a known limit, not a refusal before reservation.
#[test]
fn anthropic_effort_truth_replay_two_matching_requests_on_one_entry_both_reserve_and_the_loser_keeps_its_reservation(
) {
    use maos_bin::cassette_replay::{
        CassetteRecordProvider, CassetteRecorder, CassetteReplayProvider,
    };
    use std::sync::Barrier;

    /// Holds each request after its replay preflight until both have passed it.
    struct Interleave {
        inner: Arc<CassetteReplayProvider>,
        gate: Barrier,
    }
    impl Provider for Interleave {
        fn complete(
            &self,
            req: &InferenceRequest,
        ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
            self.inner.complete(req)
        }
        fn check_intent(
            &self,
            req: &InferenceRequest,
        ) -> Result<(), maos_providers::provider::ProviderError> {
            self.inner.check_intent(req)?;
            self.gate.wait();
            Ok(())
        }
        fn credential_fingerprint(&self) -> u64 {
            self.inner.credential_fingerprint()
        }
    }

    let model = "claude-sonnet-5-5";
    let policy = json!({
        "version": 1, "delta_ms": 1000, "max_admissions": 2, "max_outstanding": 4,
        "max_attempt_micro_usd": 50_000,
        "prices": [{"provider":"local","model":model,"in_micro_per_1k":100,
                    "out_micro_per_1k":300,"max_input_tokens":1000,"default":true}],
        "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 1_000_000}],
    })
    .to_string();
    let wire = Arc::new(Wire {
        posts: AtomicUsize::new(0),
        reply: StdMutex::new(
            serde_json::to_vec(&json!({
                "model": model,
                "content": [{ "type": "text", "text": "ok" }],
                "stop_reason": "end_turn",
                "usage": { "input_tokens": 3, "output_tokens": 2 }
            }))
            .unwrap(),
        ),
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recording.json");
    let make = |pid: u32, token: CapabilityToken| {
        InferenceRequest::new(
            pid,
            token,
            "hello".into(),
            InferenceOptions {
                max_tokens: 10,
                model_id: Some(model.to_owned()),
                ..Default::default()
            },
            Some("local".into()),
            vec![],
        )
    };
    {
        let driver = maos_providers::AnthropicProvider::with_api_key(
            maos_domain::outbound::fixture::policed(
                Arc::clone(&wire) as Arc<dyn maos_domain::ports::IoSubsystemPort>
            ),
            "https://api.anthropic.com".into(),
            model.into(),
            "fake-key".into(),
        )
        .unwrap();
        let recorder = Arc::new(CassetteRecorder::new(
            path.clone(),
            "spirit".into(),
            "s".into(),
        ));
        let token = CapabilityToken::new(maos_domain::invariants::i1::TokenId::ZERO, 9, 0, [0; 64]);
        CassetteRecordProvider::new(Arc::new(driver), Arc::clone(&recorder))
            .complete(&make(9, token))
            .unwrap();
        recorder.flush().unwrap();
    }
    let replay = Arc::new(CassetteReplayProvider::from_file(&path, true).unwrap());
    let provider = Arc::new(Interleave {
        inner: Arc::clone(&replay),
        gate: Barrier::new(2),
    });
    let h = Bud::with_driver(Plane::sso(override_permit(&alice())), &policy, {
        move |_| provider as Arc<dyn Provider>
    });
    h.ctl.tick().unwrap();
    let results = std::thread::scope(|scope| {
        let a = scope.spawn(|| h.port.complete(make(h.pid, h.token.clone())));
        let b = scope.spawn(|| h.port.complete(make(h.pid, h.token.clone())));
        [a.join().unwrap(), b.join().unwrap()]
    });
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|r| matches!(r, Err(InferenceError::MalformedResponse(m)) if m.contains("exhausted")))
            .count(),
        1,
        "{results:?}"
    );
    let mut attempts: Vec<(i64, Option<i64>)> =
        h.attempts().into_iter().map(|(_, r, s)| (r, s)).collect();
    attempts.sort();
    assert_eq!(attempts, vec![(103_000, None), (103_000, Some(900))]);
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// Story 35.4 — the router guard follows `budget_refusal`; a zero limit is a budget
// ═════════════════════════════════════════════════════════════════════════════════════════════

fn limit_rows(h: &Bud) -> i64 {
    h.p.db()
        .query_row("SELECT COUNT(*) FROM budget_limit", [], |row| row.get(0))
        .unwrap()
}

/// A policy with the rig's price book and a budget for `spirit` only.
fn policy_for(spirit: &str, limit: u64) -> Arc<BudgetPolicy> {
    let mut value: serde_json::Value =
        serde_json::from_str(&policy_json(limit, 2, 2, 1000, 100, 300)).unwrap();
    value["budgets"][0]["spirit"] = spirit.into();
    Arc::new(BudgetPolicy::parse(&value.to_string()).unwrap())
}

/// A second controller over the rig's ledger and clock, as a restart with an edited policy.
fn reopened(h: &Bud, policy: Arc<BudgetPolicy>, refusal: RefusalMode) -> Arc<BudgetControl> {
    let ctl = BudgetControl::open_with_refusal(
        policy,
        Arc::clone(&h.p.world.transparency_log),
        h.time.clone(),
        BOOT + 1,
        Arc::clone(&h.p.world.policy),
        Arc::new(DenyPublisher::default()),
        refusal,
    )
    .unwrap();
    Bud::bind(&ctl, &h.p);
    ctl.tick().unwrap();
    ctl
}

/// AC16 — a running Spirit with no policy entry: `refuse` refuses its router attempt
/// `budget_absent` before anything is reserved; `warn` forwards it unmetered, as before.
#[test]
fn the_router_guard_follows_the_budget_refusal_switch_for_a_spirit_with_no_entry() {
    let h = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(1000, 2, 2, 1000, 100, 300),
    );
    let others = policy_for("someone-else", 1000);
    let refusing = reopened(&h, Arc::clone(&others), RefusalMode::Refuse);
    assert_eq!(
        code_of(refusing.admit("local", &probe_request(&h))),
        "budget_absent"
    );
    let warning = reopened(&h, others, RefusalMode::Warn);
    assert!(
        warning
            .admit("local", &probe_request(&h))
            .unwrap()
            .is_none(),
        "under warn the attempt is forwarded unmetered"
    );
    assert!(h.attempts().is_empty(), "nothing was reserved either way");
}

/// AC18 and AC19 — a zero limit refuses every router attempt `budget_zero` on the configured
/// figure: no window row, no reservation, no halt episode, and neither the tick nor an override
/// seeds one.
#[test]
fn a_zero_budget_refuses_every_attempt_before_the_ledger_and_is_never_seeded_or_ticked() {
    let h = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(0, 2, 2, 1000, 100, 300),
    );
    h.ctl.tick().unwrap();
    h.refused_with(h.call(10, &[]), "budget_zero");
    h.refused_with(h.call(10, &[]), "budget_zero");
    assert_eq!(h.local.count(), 0, "the driver is never reached");
    assert!(
        h.attempts().is_empty(),
        "no budget_reserve or budget_attempt row"
    );
    assert_eq!(limit_rows(&h), 0, "no budget_limit window row");
    h.ctl.tick().unwrap();
    assert!(h.ctl.pending().unwrap().is_empty(), "no halt episode");
    assert!(h
        .ctl
        .override_limit("alice", SPIRIT, "bh-none", 5, 1, "raise a zero budget")
        .is_err());
    assert_eq!(limit_rows(&h), 0, "an override never seeds a zero subject");
}

/// AC20 — a limit edit takes effect at the next boot under the window's recorded limit: positive
/// then zero refuses despite the seeded window; zero then positive admits; positive, zero, then a
/// different positive resumes under the first recorded limit and its spend.
#[test]
fn limit_edits_apply_at_the_next_boot_and_a_seeded_window_keeps_its_limit_and_spend() {
    let h = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(1000, 2, 2, 1000, 100, 300),
    );
    h.ctl.tick().unwrap();
    h.call(10, &[]).expect("the budgeted attempt is admitted");
    assert_eq!(h.limit_row().0, 1000);
    let spent = h.attempts().len();

    let zero = reopened(&h, policy_for(SPIRIT, 0), RefusalMode::Warn);
    assert_eq!(
        code_of(zero.admit("local", &probe_request(&h))),
        "budget_zero",
        "a seeded window does not keep a zeroed subject admitted"
    );
    let raised = reopened(&h, policy_for(SPIRIT, 7777), RefusalMode::Warn);
    assert!(raised.admit("local", &probe_request(&h)).unwrap().is_some());
    assert_eq!(h.limit_row().0, 1000, "the first recorded limit stands");
    assert_eq!(h.attempts().len(), spent + 1, "spend resumes, not resets");

    let fresh = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(0, 2, 2, 1000, 100, 300),
    );
    fresh.ctl.tick().unwrap();
    let positive = reopened(&fresh, policy_for(SPIRIT, 1000), RefusalMode::Warn);
    assert!(positive
        .admit("local", &probe_request(&fresh))
        .unwrap()
        .is_some());
    assert_eq!(
        fresh.limit_row().0,
        1000,
        "zero then positive seeds the new limit"
    );
}

/// AC19/AC20 — a subject halted under a positive limit whose policy limit is now zero (an edit and
/// a restart) cannot be overridden: the override is refused before the ledger, so the pending
/// episode stays pending, the recorded limit is not raised and no approval is written.
#[test]
fn an_override_for_a_subject_whose_limit_is_now_zero_is_refused_before_the_ledger() {
    let h = Bud::new(
        Plane::sso(override_permit(&alice())),
        &policy_json(1000, 2, 2, 1000, 100, 300),
    );
    let halt = h.breach();
    let zero = reopened(&h, policy_for(SPIRIT, 0), RefusalMode::Warn);
    assert!(zero
        .override_limit("alice", SPIRIT, &halt, 5000, 1, "raise a zeroed budget")
        .is_err());
    assert_eq!(
        h.ctl.pending().unwrap().len(),
        1,
        "the episode is still pending"
    );
    assert_eq!(h.limit_row(), (1000, 1), "the recorded limit is not raised");
    assert!(h.approvals().is_empty(), "no approval row");
}
