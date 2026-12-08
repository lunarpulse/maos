//! Story 24.3 (FR72) — the interactive approval hold, on the epic's single hermetic exit.
//!
//! # What is real
//! The production listener over the real door and admission (verified Alice/Bob/shared-bearer
//! principals, Cedar), the shipped `maosctl approve|deny`, the real SQLite Transparency Log /
//! Approval Decision Log, the real `ApprovalHold` bound to the production `CapabilityRegistryAdapter`
//! as its approval gate, and the real mediated mint path the skill-author port calls
//! (`issue_enterprise_governed_capability`; its `KernelPolicyDenied` is what
//! `skill_authoring.rs` maps to the guest's `capability-denied`).
//!
//! # What is scripted
//! The hold's clock only (`HoldTime`): a deterministic monotonic reading, plus a one-shot read
//! script to place a deadline BETWEEN the approved-check and the spend. The WASM guest crossing
//! itself is not driven (its harness `wasm_skill_authoring_20_8` is a known-red, unrelated
//! target); the host mint call is the guest's only way to a token.
//!
//! # Plants (one site each; NOT applied here — run against a green baseline, restore by hash)
//! * **P1 (AC1)** `crates/maos-iac/src/adapter/transparency_log/approval_hold.rs`, in
//!   `hold_decide`, delete the `Self::insert_approval_row(` statement (state publishes without
//!   its row). Red: `ac1_decisions_are_durable_before_any_mint…` (row readback).
//! * **P2 (AC2)** `crates/maos-kernel-core/src/capability/mod.rs`, the `RequireApproval { class }`
//!   arm: replace its body with `return Err(CapError::PolicyDenied);`. Red:
//!   `ac2_an_approved_retry_mints_once…` (the positive retry).
//! * **P3 (AC3)** `approval_hold.rs`, in `hold_consume`, `AND deadline_mono_ns > ?3` →
//!   `AND deadline_mono_ns >= ?3`. Red: `ac3_expiry_is_denial…` (equality at the spend).
//! * **P4 (authorization)** `crates/maos-bin/src/operator_door.rs`, in `dispatch`, the
//!   `ApprovalDecision` arm: `actor,` → `"director",`. Red: AC1 (the row names the operator).
//! * **P5 (single use)** `hold_consume`: `SET state = 'consumed'` → `SET state = 'approved'`. Red:
//!   AC2 (a second retry mints).
//! * **P6 (restart)** `hold_init`: `boot_id != ?1` → `boot_id = ?1`. Red: AC3 (restart case).
//! * **P7 (binding)** `crates/maos-domain/src/approval_hold.rs`, in `binding`, delete the
//!   `&self.ttl_secs.to_le_bytes(),` element. Red: AC2 (another TTL redeems the grant).
//! * **P8 (supplied actor)** `crates/maos-control/src/lib.rs`, in `approval_decision`,
//!   `fields.keys().any(|key| key != "intent")` → `fields.keys().any(|key| false)`. Red: AC1
//!   (the `actor` body is accepted).

use super::*;

use std::collections::VecDeque;
use std::sync::Mutex as StdMutex;

use maos_bin::approval_hold::ApprovalHold;
use maos_bin::worker_spawn::{issue_enterprise_governed_capability, GovernedMintError};
use maos_domain::approval_hold::{HoldClock, HOLD_WINDOW_SECS};
use maos_domain::invariants::i1::{CapabilityToken, IntentClass, Scope};
use maos_domain::invariants::i4::ApprovalDecision;
use maos_domain::invariants::i9::SandboxTier;
use maos_kernel_core::capability::cap_policy::decision::{ApprovalClass, TrustTier};
use maos_kernel_core::capability::cap_policy::{ManifestCapabilityScope, PolicyTableInner};

const WINDOW_NS: u64 = HOLD_WINDOW_SECS * 1_000_000_000;
const WALL_BASE_NS: u64 = 1_700_000_000_000_000_000;
const CAPABILITY: &str = "provider.infer";
const INTENT: &str = "reviewed the diff";
/// A well-formed id the server never issued.
const UNKNOWN_ID: &str = "ap-00000000000000000000000000000000";

// ── the scripted clock ───────────────────────────────────────────────────────────────────────

#[derive(Default)]
struct HoldTime {
    now: AtomicU64,
    /// Consumed one value per `mono_ns` read, before falling back to `now`.
    script: StdMutex<VecDeque<u64>>,
}

impl HoldTime {
    fn set(&self, ns: u64) {
        self.now.store(ns, Ordering::SeqCst);
    }
}

impl HoldClock for HoldTime {
    fn mono_ns(&self) -> u64 {
        if let Some(next) = self.script.lock().unwrap().pop_front() {
            return next;
        }
        self.now.load(Ordering::SeqCst)
    }

    fn wall_ns(&self) -> u64 {
        WALL_BASE_NS + self.now.load(Ordering::SeqCst)
    }
}

// ── the rig ──────────────────────────────────────────────────────────────────────────────────

fn any_approval(actor: &OperatorPrincipal, action: &str) -> String {
    format!(
        "permit(principal == Operator::Actor::\"{}\", action == Operator::Action::\"{action}\", \
         resource) when {{ context.resource_kind == \"approval\" }};\n",
        actor.key()
    )
}

/// Alice may approve and deny; Bob may only deny.
fn approver_policy() -> String {
    [
        any_approval(&alice(), "approval.approve"),
        any_approval(&alice(), "approval.deny"),
        any_approval(&bob(), "approval.deny"),
    ]
    .concat()
}

struct Held {
    p: Plane,
    time: Arc<HoldTime>,
    hold: Option<Arc<ApprovalHold>>,
    pid: u32,
    /// The assertion the reads present (`None`: the shared bearer alone).
    reader: Option<String>,
}

/// `provider.infer` needs an `Interactive` approval for hello-spirit's one declared scope.
fn require_approval(p: &Plane, pid: u32) {
    let mut inner = PolicyTableInner::default();
    inner.manifest_scopes.insert(
        pid,
        ManifestCapabilityScope {
            scopes: vec![Scope::ProviderInfer {
                provider: "anthropic".into(),
            }],
            declared_tier: SandboxTier(0),
            trust_tier: TrustTier::Verified,
        },
    );
    inner
        .operator_policy
        .per_capability_approval
        .insert(CAPABILITY.into(), ApprovalClass::Interactive);
    p.world.policy.update(inner);
}

impl Held {
    fn on(p: Plane, install: bool) -> Self {
        let pid = p.scheduler.resolve_pid(SPIRIT).expect("hello-spirit's pid");
        require_approval(&p, pid);
        let time = Arc::new(HoldTime::default());
        let reader = (p.t.alice != "").then(|| p.t.alice.clone());
        let mut held = Self {
            p,
            time,
            hold: None,
            pid,
            reader,
        };
        if install {
            let hold = held.open_hold(BOOT);
            assert!(held.p.world.capability.install_approval_gate(hold.clone()));
            held.p.door.set_approval_hold(hold.clone());
            held.hold = Some(hold);
        }
        held
    }

    fn open_hold(&self, boot: u64) -> Arc<ApprovalHold> {
        ApprovalHold::open(
            Arc::clone(&self.p.world.transparency_log),
            self.time.clone(),
            boot,
            ApprovalHold::instances(self.p.scheduler.scbs()),
        )
        .expect("open the hold")
    }

    fn sso(policy: String) -> Self {
        Self::on(Plane::sso(policy), true)
    }

    /// The guest's mediated request: the host call the skill-author port makes.
    fn guest(&self, ttl: u32) -> Result<CapabilityToken, GovernedMintError> {
        issue_enterprise_governed_capability(
            &self.p.world.capability,
            None,
            None,
            self.pid,
            Scope::ProviderInfer {
                provider: "anthropic".into(),
            },
            ttl,
            [0; 32],
            IntentClass::Standard,
        )
    }

    fn denied(&self, ttl: u32) {
        match self.guest(ttl) {
            Err(GovernedMintError::KernelPolicyDenied) => {}
            other => panic!("the guest must see the ordinary denial, got {other:?}"),
        }
    }

    fn listing(&self, who: Option<&str>) -> Reply {
        call(&self.p, "GET", "/v1/approvals", who, "")
    }

    fn pending(&self) -> Vec<Value> {
        let reply = self.listing(self.reader.as_deref());
        assert_eq!(reply.status, 200, "{}", reply.body);
        reply.json()["pending"]
            .as_array()
            .expect("pending array")
            .clone()
    }

    fn pending_ids(&self) -> Vec<String> {
        self.pending()
            .iter()
            .map(|row| row["id"].as_str().expect("id").to_owned())
            .collect()
    }

    /// The one id a denied request left pending that was not pending before.
    fn newly_pending(&self, before: &[String]) -> String {
        let after = self.pending_ids();
        let fresh: Vec<_> = after.iter().filter(|id| !before.contains(id)).collect();
        assert_eq!(
            fresh.len(),
            1,
            "one new generation: {before:?} -> {after:?}"
        );
        fresh[0].clone()
    }

    /// A guest request that is denied and opens (or reuses) exactly one new generation.
    fn ask(&self, ttl: u32) -> String {
        let before = self.pending_ids();
        self.denied(ttl);
        self.newly_pending(&before)
    }

    fn rows(&self) -> Vec<ApprovalDecision> {
        self.p
            .approvals()
            .into_iter()
            .filter(|row| row.capability == CAPABILITY)
            .collect()
    }

    fn state_of(&self, id: &str) -> String {
        self.p
            .db()
            .query_row(
                "SELECT state FROM approval_hold WHERE approval_id = ?1",
                [id],
                |row| row.get(0),
            )
            .expect("hold row")
    }

    fn has_token(&self) -> bool {
        self.p.world.capability.has_active_tokens_for_pid(self.pid)
    }

    fn approve(&self, jwt: &str, id: &str) -> Run {
        self.p.ctl(Some(jwt), &["approve", id, "--intent", INTENT])
    }

    fn deny(&self, jwt: &str, id: &str) -> Run {
        self.p
            .ctl(Some(jwt), &["deny", id, "--intent", "not this one"])
    }
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// AC1 — pending with a TTL; authenticated approve/deny; the decision is durable before any mint
// ═════════════════════════════════════════════════════════════════════════════════════════════

/// AC1 — the first denial opens ONE pending generation with the fixed deadline; a repeat does not
/// extend it; Alice approves one id and Bob denies another through the real CLI; the committed
/// rows (read from another connection) name the verified actor, intent, target, capability and
/// verdict; the decisions themselves mint nothing; simultaneous opposite decisions have one
/// winner; a failing decision row leaves the generation pending and unusable; unauthorized,
/// unknown, supplied-actor and malformed requests change nothing.
///
/// **Plants:** P1, P4, P8 (module doc).
#[test]
fn ac1_decisions_are_durable_before_any_mint_and_inputs_are_bounded() {
    let h = Held::sso(approver_policy());
    assert!(!h.has_token(), "baseline: the Spirit holds no token");
    let (alice_jwt, bob_jwt) = (h.p.t.alice.clone(), h.p.t.bob.clone());

    // First denial: the ordinary denial, one pending generation with a finite deadline.
    let first = h.ask(300);
    let rows = h.pending();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["target"], "spirit:hello-spirit");
    assert_eq!(rows[0]["capability"], CAPABILITY);
    assert_eq!(rows[0]["approval_class"], "Interactive");
    assert_eq!(
        rows[0]["expires_at"],
        (WALL_BASE_NS + WINDOW_NS) / 1_000_000_000
    );
    assert!(rows[0]["links"]["approve"]
        .as_str()
        .unwrap()
        .ends_with(&format!("{first}/approve")));
    assert!(rows[0]["links"]["deny"].is_string());
    // Bob is authorized to deny only: his projection carries no approve link.
    let bob_view = h.listing(Some(&bob_jwt)).json();
    assert!(
        bob_view["pending"][0]["links"]["approve"].is_null(),
        "{bob_view}"
    );
    assert!(bob_view["pending"][0]["links"]["deny"].is_string());

    // Repetition (even much later) reuses the id and never extends the deadline.
    h.time.set(WINDOW_NS / 3);
    h.denied(300);
    h.denied(300);
    assert_eq!(
        h.pending(),
        rows,
        "equivalent requests coalesce on one id and deadline"
    );

    // Two more distinct exact requests; decide two ids through the real CLI.
    let second = h.ask(60);
    assert_ne!(first, second);
    let approve = h.approve(&alice_jwt, &first);
    approve.ok();
    assert!(
        approve.stdout.contains(&first) && approve.stdout.contains("approve"),
        "{}",
        approve.text()
    );
    h.deny(&bob_jwt, &second).ok();
    assert!(!h.has_token(), "a decision mints nothing");

    let decided = h.rows();
    assert_eq!(decided.len(), 2, "{decided:?}");
    let (a, b) = (&decided[0], &decided[1]);
    assert_eq!(a.actor, alice().key());
    assert_eq!(a.intent, INTENT);
    assert_eq!(a.target, "spirit:hello-spirit");
    assert!(a.decision);
    assert!(a.reasoning.as_deref().unwrap().contains(&first));
    assert_eq!(b.actor, bob().key());
    assert_eq!(b.intent, "not this one");
    assert!(
        !b.decision,
        "a negative verdict is a recorded denial, never a grant"
    );
    // Row before token: the decision is already durable when the matching retry mints.
    h.guest(300).expect("the approved retry mints");
    assert_eq!(h.rows().len(), 2);
    h.denied(60); // Bob's denial never grants.

    // Simultaneous opposite decisions: one winner, one conflict, one row.
    let racing = h.ask(120);
    let (win_a, win_b) = std::thread::scope(|scope| {
        let a = scope.spawn(|| h.approve(&alice_jwt, &racing));
        let b = scope.spawn(|| h.deny(&bob_jwt, &racing));
        (a.join().unwrap(), b.join().unwrap())
    });
    let codes = [win_a.code, win_b.code];
    assert!(
        codes.contains(&0) && codes.contains(&1),
        "{codes:?}\n{}\n{}",
        win_a.text(),
        win_b.text()
    );
    let loser = if win_a.code == 1 { &win_a } else { &win_b };
    assert!(
        loser.stderr.contains("approval_already_resolved"),
        "{}",
        loser.text()
    );
    assert_eq!(
        h.rows()
            .iter()
            .filter(|r| r.reasoning.as_deref().is_some_and(|t| t.contains(&racing)))
            .count(),
        1,
        "exactly one durable decision row on the winning generation"
    );

    // A failing decision row (a real trigger on the log): nothing is granted, nothing minted.
    let faulty = h.ask(90);
    h.p.db()
        .execute_batch(&format!(
            "CREATE TRIGGER fail_hold_rows BEFORE INSERT ON approval_decision_log \
             WHEN NEW.capability = '{CAPABILITY}' BEGIN SELECT RAISE(ABORT, 'injected'); END;"
        ))
        .unwrap();
    let before = h.p.approvals().len();
    let failed = h.approve(&alice_jwt, &faulty);
    failed.exit(1);
    assert!(
        failed.stderr.contains("approval_log_failed"),
        "{}",
        failed.text()
    );
    assert_eq!(h.state_of(&faulty), "pending");
    h.denied(90);
    assert_eq!(
        h.p.approvals().len(),
        before + 1,
        "only the admission row of the attempt (no hold row, no grant)"
    );
    h.p.db()
        .execute_batch("DROP TRIGGER fail_hold_rows;")
        .unwrap();
    h.approve(&alice_jwt, &faulty).ok();
    h.guest(90)
        .expect("after a committed approval the retry mints");

    // Unauthorized verb and unknown id: the same typed denial (authorization precedes
    // existence); an authorized unknown id is a plain not-found. Nothing changes.
    let target = h.ask(45);
    let denied = h.approve(&bob_jwt, &target);
    denied.exit(77);
    assert!(
        denied.stderr.contains("operator_forbidden"),
        "{}",
        denied.text()
    );
    let unknown = h.approve(&bob_jwt, UNKNOWN_ID);
    unknown.exit(77);
    assert!(
        unknown.stderr.contains("operator_forbidden"),
        "{}",
        unknown.text()
    );
    let missing = h.approve(&alice_jwt, UNKNOWN_ID);
    missing.exit(1);
    assert!(
        missing.stderr.contains("approval_not_found"),
        "{}",
        missing.text()
    );
    assert_eq!(h.state_of(&target), "pending");

    // Supplied actor, wrong/duplicate fields, blank/oversize/control intent: refused before
    // admission, no row, nothing reflected.
    let rows_before = h.p.approvals().len();
    let path = format!("/v1/approvals/{target}/approve");
    let long = "x".repeat(300);
    for body in [
        r#"{"intent":"fine","actor":"operator:single-bearer"}"#.to_owned(),
        r#"{"intent":"a","intent":"b"}"#.to_owned(),
        r#"{"approve":true}"#.to_owned(),
        r#"{"intent":"   "}"#.to_owned(),
        r#"{"intent":7}"#.to_owned(),
        format!(r#"{{"intent":"{long}"}}"#),
        "{\"intent\":\"bad\\u0007bell\"}".to_owned(),
    ] {
        let reply = post_as(&h.p, &path, Some(&alice_jwt), &body);
        assert_eq!(reply.status, 400, "{body}: {}", reply.body);
        assert!(
            !reply.body.contains(&long) && !reply.body.contains("single-bearer"),
            "{}",
            reply.body
        );
    }
    assert_eq!(
        h.p.approvals().len(),
        rows_before,
        "refused inputs write no row"
    );
    assert_eq!(h.state_of(&target), "pending");
    let cli =
        h.p.ctl(Some(&alice_jwt), &["approve", &target, "--intent", "  "]);
    cli.exit(2);

    let runs = [&approve, &failed, &denied, &cli];
    h.p.assert_no_secrets(&runs, &[]);
}

/// AC1 — the projection tells "no hold here" (404) from "none pending" (200, empty) from "cannot
/// be read" (503), and a pending row survives in the store as evidence.
///
/// **Plant:** none beyond AC1's (read-side projection is covered by the one above).
#[test]
fn ac1_the_pending_projection_distinguishes_unavailable_from_empty() {
    let h = Held::on(Plane::sso(approver_policy()), false);
    assert_eq!(
        h.listing(Some(&h.p.t.alice)).status,
        404,
        "no hold installed"
    );

    let mut h = Held::on(Plane::sso(approver_policy()), true);
    let reply = h.listing(Some(&h.p.t.alice));
    assert_eq!((reply.status, reply.json()), (200, json!({"pending": []})));
    h.time.set(1);
    let id = h.ask(300);
    assert_eq!(h.pending_ids(), vec![id]);

    h.p.db().execute_batch("DROP TABLE approval_hold;").unwrap();
    let broken = h.listing(Some(&h.p.t.alice));
    assert_eq!(broken.status, 503, "{}", broken.body);
    assert_eq!(broken.error(), "approvals_unavailable");
    // A dead store is never a grant: the request stays a plain denial.
    h.denied(300);
    h.hold = None;
}

/// AC1/AC2 — shared-bearer eligibility (D-24-1-02 A) on the real CLI and door: a Cedar permit
/// that names the shared bearer does not let it approve; the denial is journaled under the
/// shared actor, the request stays pending, nothing mints; denying is not human-only.
///
/// **Plant:** 24.1's `eligible` plant covers the policy layer; here the wire path is asserted.
#[test]
fn ac1_a_shared_bearer_cannot_approve_but_may_deny_under_its_own_permit() {
    let bearer = bearer_principal();
    let policy = [
        any_approval(&bearer, "approval.approve"),
        any_approval(&bearer, "approval.deny"),
    ]
    .concat();
    let mut h = Held::on(Plane::new(Posture::Off, policy), true);
    h.reader = None;
    let id = h.ask(300);
    let other = h.ask(60);

    let run =
        h.p.ctl_with(None, TOKEN, &["approve", &id, "--intent", INTENT]);
    run.exit(77);
    assert!(run.stderr.contains("operator_human_only"), "{}", run.text());
    assert_eq!(h.state_of(&id), "pending", "the request is still pending");
    h.denied(300);
    assert!(!h.has_token());
    let journal = h.p.decisions();
    let last = journal.last().expect("the denial is journaled");
    assert_eq!(last.actor, bearer.projection());
    assert!(!last.allowed);
    assert_eq!(last.action, "approval.approve");
    assert!(h.rows().is_empty(), "no decision row, no grant");

    h.p.ctl_with(None, TOKEN, &["deny", &other, "--intent", "no"])
        .ok();
    assert_eq!(h.state_of(&other), "denied");
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// AC2 — the existing denial, then a matching successful retry inside the approved window
// ═════════════════════════════════════════════════════════════════════════════════════════════

/// AC2 — the guest sees `capability-denied` (the host's `KernelPolicyDenied`); after Alice
/// approves that exact pending id the same request mints exactly once and the token verifies;
/// another TTL, a denied generation and a spent grant cannot redeem it; concurrent retries mint
/// once; a pause neither mints nor burns the grant. No ABI/WIT file is touched by this story.
///
/// **Plants:** P2, P5, P7 (module doc).
#[test]
fn ac2_an_approved_retry_mints_once_and_nothing_else_redeems_it() {
    let h = Held::sso(approver_policy());
    let (alice_jwt, bob_jwt) = (h.p.t.alice.clone(), h.p.t.bob.clone());

    let id = h.ask(300);
    assert!(!h.has_token(), "the first call mints nothing");
    h.approve(&alice_jwt, &id).ok();
    assert!(!h.has_token(), "the decision itself mints nothing");

    // Another exact request (TTL) cannot borrow the grant; a denied generation never grants.
    let other = h.ask(60);
    assert_ne!(other, id);
    h.deny(&bob_jwt, &other).ok();
    h.denied(60);
    // A conflicting later verdict on the approved id is refused and the grant stays valid.
    let late = h.deny(&bob_jwt, &id);
    late.exit(1);
    assert!(
        late.stderr.contains("approval_already_resolved"),
        "{}",
        late.text()
    );
    assert_eq!(h.state_of(&id), "approved");

    // The positive retry: one mint, a verifiable token for this Spirit.
    let token = h.guest(300).expect("the approved retry mints");
    assert_eq!(token.spirit_pid, h.pid);
    h.p.world
        .capability
        .verify_and_audit(&token, [0; 32], SandboxTier(0))
        .expect("the guest operation under the minted token is admitted");
    assert_eq!(h.state_of(&id), "consumed");
    assert_eq!(h.pending_ids(), Vec::<String>::new());

    // One approval, one mint: the same request again is a NEW pending generation.
    let again = h.ask(300);
    assert_ne!(again, id, "a genuinely new request needs its own decision");

    // Concurrent retries on one approval mint exactly once.
    h.approve(&alice_jwt, &again).ok();
    let barrier = std::sync::Barrier::new(8);
    let minted = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    h.guest(300).is_ok()
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .filter(|ok| *ok)
            .count()
    });
    assert_eq!(minted, 1, "single claim");

    // A pause fences the retry without spending the grant.
    let paused = h.ask(200);
    h.approve(&alice_jwt, &paused).ok();
    h.p.world.capability.set_paused(h.pid, true);
    assert!(h.guest(200).is_err());
    assert_eq!(
        h.state_of(&paused),
        "approved",
        "a fenced retry does not burn the grant"
    );
    h.p.world.capability.set_paused(h.pid, false);
    h.guest(200).expect("after resume the approved retry mints");
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// AC3 — expiry is denial
// ═════════════════════════════════════════════════════════════════════════════════════════════

/// AC3 — at the deadline (equality is expiry): a pending id cannot be resolved; a positively
/// resolved grant cannot be redeemed, also when the clock crosses the deadline between the
/// approved-check and the spend, and after a restart; none renews the old id, each new request
/// is a fresh generation.
///
/// **Plants:** P3, P6 (module doc).
#[test]
fn ac3_expiry_is_denial_at_resolve_at_redeem_at_mint_and_after_restart() {
    let h = Held::sso(approver_policy());
    let alice_jwt = h.p.t.alice.clone();

    // Resolve at the deadline: refused, nothing recorded, the retry opens a fresh generation.
    let old = h.ask(300);
    h.time.set(WINDOW_NS);
    let late = h.approve(&alice_jwt, &old);
    late.exit(1);
    assert!(late.stderr.contains("approval_expired"), "{}", late.text());
    assert!(h.rows().is_empty(), "an expired decision writes no row");
    assert!(h.pending_ids().is_empty(), "equality is expired");
    let fresh = h.ask(300);
    assert_ne!(fresh, old, "a fresh generation, never the revived old id");
    assert_eq!(h.state_of(&old), "expired");

    // Redeem at the deadline of an approved grant: denied, no token, the old id stays dead.
    h.approve(&alice_jwt, &fresh).ok();
    h.time.set(2 * WINDOW_NS);
    h.denied(300);
    assert!(!h.has_token());
    let revived = h.approve(&alice_jwt, &fresh);
    revived.exit(1);
    assert!(
        revived.stderr.contains("approval_expired"),
        "{}",
        revived.text()
    );

    // The deadline lands BETWEEN the approved-check and the spend: observed live, spent late.
    let third = h.pending_ids();
    assert_eq!(third.len(), 1, "the denied retry opened a new generation");
    h.approve(&alice_jwt, &third[0]).ok();
    let deadline = 3 * WINDOW_NS;
    *h.time.script.lock().unwrap() = VecDeque::from([deadline - 1, deadline]);
    h.denied(300);
    assert!(!h.has_token(), "no positive token on a stale admission");
    assert!(
        h.time.script.lock().unwrap().is_empty(),
        "both reads were consumed in order"
    );

    // After a restart: a new boot voids the live generations; the old approval has no authority.
    h.time.set(3 * WINDOW_NS + 1);
    let live = h.ask(300);
    h.approve(&alice_jwt, &live).ok();
    let _restarted = h.open_hold(BOOT + 1);
    assert_eq!(
        h.state_of(&live),
        "expired",
        "evidence survives, authority does not"
    );
    h.denied(300);
    assert!(!h.has_token());
    let ghost = h.approve(&alice_jwt, &live);
    ghost.exit(1);
    assert!(
        ghost.stderr.contains("approval_expired"),
        "{}",
        ghost.text()
    );
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// Review fixes (24.3 independent review): listing scope, publication binding, credentials,
// issued-id shape, poisoned registry.
// ═════════════════════════════════════════════════════════════════════════════════════════════

/// B1 — the listing is filtered by per-target permission BEFORE serialization: a principal
/// denied both verbs sees an empty list (not the ids, Spirits or classes), a deny-only
/// principal sees only its deny link, and an undecidable policy is 503, never rows.
///
/// **Plant (B1):** `operator_door.rs` `pending_approvals`: `(Ok(a), Ok(d)) if a || d` → `(Ok(a), Ok(d))`.
#[test]
fn rev_b1_the_listing_shows_each_principal_only_what_it_may_decide() {
    let policy = [
        any_approval(&alice(), "approval.approve"),
        any_approval(&alice(), "approval.deny"),
        any_approval(&mallory(), "approval.deny"),
    ]
    .concat();
    let h = Held::sso(policy);
    let id = h.ask(300);
    let seen = |jwt: &str| h.listing(Some(jwt));
    let alice_view = seen(&h.p.t.alice).json();
    assert_eq!(alice_view["pending"][0]["id"], id.as_str());
    let mallory_view = seen(&h.p.t.mallory).json();
    assert!(
        mallory_view["pending"][0]["links"]["approve"].is_null(),
        "{mallory_view}"
    );
    assert!(mallory_view["pending"][0]["links"]["deny"].is_string());
    let bob_reply = seen(&h.p.t.bob);
    assert_eq!(bob_reply.status, 200);
    assert_eq!(
        bob_reply.json(),
        json!({"pending": []}),
        "no verb, no row: {}",
        bob_reply.body
    );
    assert!(!bob_reply.body.contains(&id) && !bob_reply.body.contains(CAPABILITY));
}

#[test]
fn rev_b1_an_unprovisioned_policy_makes_the_listing_unavailable_not_empty_links() {
    let idp = Idp::new(IDP_A, "ka");
    let rogue = Idp::new(IDP_A, "ka");
    let other = Idp::new(IDP_B, "kb");
    let t = Tokens::new(&idp, &other, &rogue);
    let verifier = sso_verifier(&[&idp, &other]);
    let rig = rig_with_verifier(
        Setup {
            sso_on: true,
            policy: None,
            admission: true,
        },
        verifier.clone(),
    );
    let p = Plane {
        rig,
        t,
        verifier_in_use: verifier,
        files: tempfile::tempdir().unwrap(),
        n: AtomicUsize::new(0),
    };
    let h = Held::on(p, true);
    // Empty store: the same fixed 503 as with pending rows (availability is independent of count).
    let empty = h.listing(Some(&h.p.t.alice));
    assert_eq!(empty.status, 503, "{}", empty.body);
    assert_eq!(empty.error(), "approvals_unavailable");
    // A pending row exists (the hold itself needs no operator policy).
    h.denied(300);
    let reply = h.listing(Some(&h.p.t.alice));
    assert_eq!(reply.status, 503, "{}", reply.body);
    assert_eq!(reply.error(), "approvals_unavailable");
    assert!(!reply.body.contains(CAPABILITY));
}

/// B2 — a hot swap keeps pid, id and load generation but publishes a new runtime: the approval
/// does not cross it, and the same request is a NEW pending generation.
///
/// **Plant (B2):** `approval_hold.rs` `bind`: drop `#{publication}` from the instance string.
#[test]
fn rev_b2_an_approval_does_not_survive_a_runtime_publication() {
    let h = Held::sso(approver_policy());
    let id = h.ask(300);
    h.approve(&h.p.t.alice.clone(), &id).ok();
    let scbs = h.p.scheduler.scbs();
    let scb = scbs.read().unwrap().get(&h.pid).cloned().expect("scb");
    let before = scb.runtime_generation();
    scb.replace_runtime(scb.runtime_snapshot());
    assert_eq!(
        scb.runtime_generation(),
        before + 1,
        "a publication bumps the generation"
    );
    let again = h.ask(300);
    assert_ne!(again, id, "the swapped runtime needs its own decision");
    assert!(!h.has_token());
    assert_eq!(
        h.state_of(&id),
        "approved",
        "the old grant stays evidence, unspent"
    );
}

/// B5 — a credential-bearing rationale never reaches the stored decision row.
///
/// **Plant (B5):** `approval_hold.rs` (iac) `hold_decide`: use `intent` unredacted.
#[test]
fn rev_b5_a_credential_in_the_rationale_is_redacted_in_the_stored_row() {
    let h = Held::sso(approver_policy());
    let id = h.ask(300);
    let token = format!("ghp_{}", "x9Y8z7W6v5".repeat(4));
    let body = json!({ "intent": format!("rotated {token} already") }).to_string();
    let reply = post_as(
        &h.p,
        &format!("/v1/approvals/{id}/approve"),
        Some(&h.p.t.alice),
        &body,
    );
    assert_eq!(reply.status, 200, "{}", reply.body);
    let rows = h.rows();
    assert_eq!(rows.len(), 1);
    assert!(
        !rows[0].intent.contains(&token) && !rows[0].intent.contains("ghp_"),
        "{}",
        rows[0].intent
    );
    assert!(rows[0].intent.contains("REDACTED"));
    for hay in h.p.durable_haystacks() {
        assert!(
            !hay.windows(token.len()).any(|w| w == token.as_bytes()),
            "token persisted"
        );
    }
}

/// B6 — only a server-issued id shape reaches admission; nothing else is journaled.
///
/// **Plant (B6):** `maos-control/src/lib.rs`: make the `issued` check `true`.
#[test]
fn rev_b6_a_non_issued_id_is_refused_before_admission_and_never_journaled() {
    let h = Held::sso(approver_policy());
    let before = h.p.approvals().len();
    let canary = "CANARY-9f3a";
    for id in [
        format!("ap-{canary}"),
        "ap-short".to_owned(),
        format!("AP-{}", "a".repeat(32)),
        format!("ap-{}", "A".repeat(32)),
        format!("ap-{}", "a".repeat(31)),
        format!("ap-{}", "a".repeat(33)),
        format!("{}", "a".repeat(35)),
    ] {
        for verb in ["approve", "deny"] {
            let reply = post_as(
                &h.p,
                &format!("/v1/approvals/{id}/{verb}"),
                Some(&h.p.t.alice),
                r#"{"intent":"x"}"#,
            );
            assert_eq!(reply.status, 400, "{id}: {}", reply.body);
            assert!(!reply.body.contains(canary), "{}", reply.body);
        }
    }
    assert_eq!(
        h.p.approvals().len(),
        before,
        "no admission row for a non-issued id"
    );
    assert!(!h.p.everything().contains(canary));
}

/// B7 — a poisoned scheduler registry is not authoritative: an approved row cannot be spent.
///
/// **Plant (B7):** `approval_hold.rs` `instances`: `.ok()?` → `.unwrap_or_else(|e| e.into_inner())`.
#[test]
fn rev_b7_a_poisoned_registry_cannot_spend_an_approved_row() {
    let log = Arc::new(maos_iac::adapter::TransparencyLogAdapter::open_in_memory(7));
    let time = Arc::new(HoldTime::default());
    // A registry that resolves the Spirit until poisoned: use the live scheduler's map.
    let live = {
        let p = Plane::sso(approver_policy());
        p.scheduler.scbs()
    };
    let pid = *live.read().unwrap().keys().next().expect("a loaded spirit");
    let hold = ApprovalHold::open(log, time, 7, ApprovalHold::instances(live.clone())).unwrap();
    let scope = Scope::ProviderInfer {
        provider: "anthropic".into(),
    };
    let request = maos_domain::approval_hold::ApprovalRequest {
        spirit_pid: pid,
        scope: &scope,
        ttl_secs: 60,
        posture_hash: [0; 32],
        intent_class: IntentClass::Standard,
        approval_class: "Interactive",
    };
    use maos_domain::approval_hold::{ApprovalGate, ApprovalVerdict};
    assert!(!hold.approved(&request));
    let id = hold.pending().unwrap().remove(0).id;
    hold.decide(&id, ApprovalVerdict::Approve, "operator:x", "ok")
        .unwrap();
    assert!(
        hold.approved(&request),
        "healthy registry: the approval is visible"
    );
    let poisoner = live.clone();
    let _ = std::thread::spawn(move || {
        let _guard = poisoner.write().unwrap();
        panic!("poison the registry");
    })
    .join();
    assert!(live.read().is_err(), "the registry is poisoned");
    assert!(!hold.approved(&request));
    assert!(!hold.consume(&request), "a poisoned read denies");
}

/// (d) A well-shaped id the store never issued is persisted only as a fixed-length fingerprint in
/// denial evidence and receipts.
///
/// **Plant (d):** `operator_wiring.rs` `durable_target`: delete the `"approval" =>` arm.
#[test]
fn rev_d_an_unissued_id_is_fingerprinted_in_denial_evidence() {
    let h = Held::sso(approver_policy());
    let ghost = format!("ap-{}", "c".repeat(32));
    let run = h.p.ctl(
        Some(&h.p.t.bob.clone()),
        &["approve", &ghost, "--intent", INTENT],
    );
    run.exit(77);
    let rows = h.p.approvals();
    assert!(
        rows.iter().any(|r| r.target.starts_with("approval:fp-")),
        "{rows:?}"
    );
    assert!(
        !h.p.everything().contains(&ghost),
        "the raw unissued id was persisted"
    );
}
