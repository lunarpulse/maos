//! Story 24.2 (FR71) — the needs-you inbox, on the epic's single hermetic exit.
//!
//! # What is real
//! The production listener, door, admission and the shipped `maosctl inbox [--watch]`, `approve`
//! and `budget override`; the REAL producers behind the inbox: the kernel `HaltRegistry`, a real
//! skill queue file, a real `InMemoryTofuPinStore` installed on the door's `RepinControl`, 24.3's
//! `ApprovalHold` fed by a real mediated denial, and 24.6's `BudgetControl` over its real ledger
//! (a breach found by its own tick). No fabricated pending records, no test-only port.
//!
//! # What is scripted
//! The approval hold's clock (a fixed monotonic reading); a counting wrapper around the command
//! port (inbox reads); the watch cadence is the production 1 s with bounded waits.
//!
//! # Plants (one site each; NOT applied here — run against a green baseline, restore by hash)
//! * **P1 (AC1)** `inbox_door.rs`: delete the `// budget` source's `push("budget", …)` call
//!   (omit budget rows). Red: `ac1_the_inbox_lists_…`.
//! * **P2 (AC1)** `inbox_door.rs`: `None => sources.push(("repin", InboxSource::Unavailable("not_installed")))`
//!   → `None => sources.push(("repin", InboxSource::Available))`. Red: `ac1_a_missing_…`.
//! * **P3 (AC1)** `inbox_door.rs`: `.map(|e| e.entry_id.clone())` → `.map(|e| e.id.0.clone())`.
//!   Red: `ac1_the_inbox_lists_…` (revision selectors collapse).
//! * **P4 (AC1)** `inbox_door.rs`, `allowed`: `if permit(admission, who, &command)? {` → `if true {`.
//!   Red: `ac1_each_operator_sees_only_…`.
//! * **P5 (AC1)** `inbox_door.rs`, the budget row: `vec![(verb("override", …), command)]` gains a
//!   generic `resolve` candidate. Red: `ac1_each_operator_sees_only_…`.
//! * **P7/P8** (round 1; `maos-cli/tests/inbox_watch_24_2.rs`) `inbox.rs`: `source_state` always
//!   true / `refusal_diagnostic` appends the daemon `detail`.
//! * **P9/P10/P11** (round 1) see the `round1_*` tests below.
//! * **P6 (AC2)** `maos-cli/src/inbox.rs`, `dispatch`: the watch poll replays the first response
//!   instead of fetching. Red: `ac2_watch_…`.

use super::*;

use std::io::{BufRead, BufReader};
use std::process::Stdio;
use std::time::{Duration, Instant};

use maos_a2a_core::tofu::{InMemoryTofuPinStore, TofuPinStore};
use maos_a2a_core::{PeerCertFingerprint, PeerId};
use maos_bin::approval_hold::ApprovalHold;
use maos_bin::budget_control::{BudgetControl, Resolver};
use maos_bin::budget_deny::DenyPublisher;
use maos_bin::budget_policy::BudgetPolicy;
use maos_bin::worker_spawn::issue_enterprise_governed_capability;
use maos_domain::approval_hold::HoldClock;
use maos_domain::frame::EpistemicHaltPayload;
use maos_domain::halt::{HaltId, HaltState};
use maos_domain::invariants::i1::{IntentClass, Scope};
use maos_domain::invariants::i9::SandboxTier;
use maos_kernel_core::capability::cap_policy::decision::{ApprovalClass, TrustTier};
use maos_kernel_core::capability::cap_policy::{ManifestCapabilityScope, PolicyTableInner};
use maos_kernel_core::halt::PendingHaltMetadata;
use maos_skill::{
    AuthorIdentity, LocalFsSkillQueueStore, SkillAdmissionQueue, SkillQueueStore, SubmissionContext,
};

struct Fixed;
impl HoldClock for Fixed {
    fn mono_ns(&self) -> u64 {
        1
    }
    fn wall_ns(&self) -> u64 {
        1_700_000_000_000_000_000
    }
}

fn kind_permit(who: &OperatorPrincipal, action: &str, kind: &str) -> String {
    format!(
        "permit(principal == Operator::Actor::\"{}\", action == Operator::Action::\"{action}\", \
         resource) when {{ context.resource_kind == \"{kind}\" }};\n",
        who.key()
    )
}

/// Every verb of every class.
fn full(who: &OperatorPrincipal) -> String {
    [
        kind_permit(who, "halt.resolve", "halt"),
        kind_permit(who, "skill.approve", "skill"),
        kind_permit(who, "skill.reject", "skill"),
        kind_permit(who, "repin.approve", "peer"),
        kind_permit(who, "repin.reject", "peer"),
        kind_permit(who, "approval.approve", "approval"),
        kind_permit(who, "approval.deny", "approval"),
        kind_permit(who, "budget.override", "budget"),
    ]
    .concat()
}

const PEER: &str = "founder-loop-host";
const POLICY: &str = r#"{"version":1,"delta_ms":1000,"max_admissions":2,"max_outstanding":1,
  "max_attempt_micro_usd":1000,"prices":[{"provider":"local","model":"m","in_micro_per_1k":100,
  "out_micro_per_1k":300,"max_input_tokens":1000,"default":true}],"budgets":[{"spirit":"hello-spirit","limit_micro_usd":1000}]}"#;

fn fingerprint() -> PeerCertFingerprint {
    PeerCertFingerprint::parse(&format!("sha256:{}", "ab".repeat(32))).expect("fingerprint")
}

/// Which producers a rig attaches.
#[derive(Clone, Copy, Default)]
struct Attach {
    halt: bool,
    skills: bool,
    repin: bool,
    approval: bool,
    budget: bool,
}

const ALL: Attach = Attach {
    halt: true,
    skills: true,
    repin: true,
    approval: true,
    budget: true,
};

struct Seeds {
    halt: Option<String>,
    skills: Vec<String>,
    approval: Option<String>,
    budget: Option<String>,
}

struct Rig24 {
    p: Plane,
    pid: u32,
    queue: std::path::PathBuf,
    seeds: Seeds,
    hold: Option<Arc<ApprovalHold>>,
    ctl: Option<Arc<BudgetControl>>,
}

fn enqueue(queue: &mut SkillAdmissionQueue, name: &str, version: &str) -> String {
    let author = AuthorIdentity {
        class: "researcher".into(),
        pid: 7,
        boot_nonce: "boot".into(),
    };
    let actions = std::collections::BTreeSet::new();
    let context = SubmissionContext {
        author: &author,
        declared_actions: &actions,
        principal_ids: &[],
    };
    let document = format!(
        "---\nid='researcher.{name}'\nversion='{version}'\nname='Skill'\ndescription='d'\n---\nBody {name} {version}\n"
    );
    let (entry, _) = queue.prepare_author(document, &context, &[]).unwrap();
    let id = entry.entry_id.clone();
    queue.commit_prepared(entry).unwrap();
    id
}

impl Rig24 {
    fn new(p: Plane, attach: Attach) -> Self {
        let pid = p.scheduler.resolve_pid(SPIRIT).expect("pid");
        let queue = p.files.path().join("skills-queue.json");
        let mut seeds = Seeds {
            halt: None,
            skills: vec![],
            approval: None,
            budget: None,
        };
        let (mut hold, mut ctl) = (None, None);
        // The scheduler's pid also declares the approval-gated scope and the local provider.
        p.world.policy.mutate(|inner| {
            let _ = inner;
        });
        if attach.halt {
            let id = HaltId::new("halt-needs-you-1").unwrap();
            p.world
                .halt_registry
                .insert_pending_with_metadata(
                    id.clone(),
                    HaltState::PendingResolution,
                    PendingHaltMetadata {
                        spirit_pid: pid,
                        spirit_id: SPIRIT.into(),
                        payload: EpistemicHaltPayload::new(
                            "halt-needs-you-1".into(),
                            "claim.ambiguity".into(),
                            0.9,
                            Some(0.8),
                            "policy:clarify".into(),
                            "frame:origin".into(),
                        )
                        .unwrap(),
                        fired_ns: 1_700_000_000_000,
                    },
                )
                .unwrap();
            seeds.halt = Some(id.as_str().to_owned());
        }
        if attach.skills {
            let mut q = SkillAdmissionQueue::new();
            // Two pending entries: their selectors are the exact entry ids, never skill names.
            seeds.skills.push(enqueue(&mut q, "alpha", "1.0.0"));
            seeds.skills.push(enqueue(&mut q, "beta", "1.0.0"));
            LocalFsSkillQueueStore::at_path(queue.clone())
                .save(q.entries())
                .unwrap();
            p.door.set_skill_queue_path(queue.clone());
        }
        if attach.repin {
            let store = Arc::new(InMemoryTofuPinStore::new());
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async {
                let peer = PeerId::new(PEER);
                store
                    .pin_first_contact(&peer, &fingerprint(), &fingerprint(), 0x19_7A)
                    .await
                    .expect("first pin");
                store
                    .invalidate_if_boot_nonce_differs(&peer, 0x19_7B)
                    .await
                    .expect("restart detected");
            });
            assert!(p.door.repin_control().install(store));
        }
        if attach.approval {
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
                .insert("provider.infer".into(), ApprovalClass::Interactive);
            p.world.policy.update(inner);
            let h = ApprovalHold::open(
                Arc::clone(&p.world.transparency_log),
                Arc::new(Fixed),
                BOOT,
                ApprovalHold::instances(p.scheduler.scbs()),
            )
            .unwrap();
            assert!(p.world.capability.install_approval_gate(h.clone()));
            p.door.set_approval_hold(h.clone());
            let denied = issue_enterprise_governed_capability(
                &p.world.capability,
                None,
                None,
                pid,
                Scope::ProviderInfer {
                    provider: "anthropic".into(),
                },
                60,
                [0; 32],
                IntentClass::Standard,
            );
            assert!(
                denied.is_err(),
                "the mediated request is denied and opens a pending approval"
            );
            seeds.approval = Some(h.pending().unwrap().remove(0).id);
            hold = Some(h);
        }
        if attach.budget {
            let policy = Arc::new(BudgetPolicy::parse(POLICY).unwrap());
            let c = BudgetControl::open(
                policy,
                Arc::clone(&p.world.transparency_log),
                Arc::new(Fixed),
                BOOT,
                Arc::clone(&p.world.policy),
                Arc::new(DenyPublisher::default()),
            )
            .unwrap();
            let (scbs, sched) = (p.scheduler.scbs(), Arc::clone(&p.scheduler));
            c.set_resolver(Resolver {
                instance_of: Box::new(move |pid| {
                    scbs.read()
                        .ok()?
                        .get(&pid)
                        .map(|s| (s.spirit_id.clone(), s.boot_nonce))
                }),
                pid_of: Box::new(move |spirit| sched.resolve_pid(spirit)),
            });
            p.door.set_budget_control(c.clone());
            // Priced spend above the limit, found by the controller's own tick.
            let log = &p.world.transparency_log;
            let window = maos_bin::budget_policy::window_of(1_700_000_000_000_000_000 + 1);
            log.budget_limit(SPIRIT, &window, 1000).unwrap();
            log.budget_reserve("at-needs-you", SPIRIT, &window, pid, BOOT, 1_500_000)
                .unwrap();
            log.budget_settle("at-needs-you", Some(1_500_000)).unwrap();
            c.tick().unwrap();
            seeds.budget = Some(c.pending().unwrap().remove(0).halt_id);
            ctl = Some(c);
        }
        Self {
            p,
            pid,
            queue,
            seeds,
            hold,
            ctl,
        }
    }

    fn all(policy: String) -> Self {
        Self::new(Plane::sso(policy), ALL)
    }

    fn get(&self, jwt: &str) -> Reply {
        call(&self.p, "GET", "/v1/inbox", Some(jwt), "")
    }

    /// `(class, selector "k=v k=v", verbs "verb(args)")` of every row, in wire order.
    fn rows(reply: &Reply) -> Vec<(String, String, String)> {
        assert_eq!(reply.status, 200, "{}", reply.body);
        reply.json()["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| {
                let selector: Vec<String> = item["selector"]
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(k, v)| format!("{k}={}", v.as_str().unwrap()))
                    .collect();
                let verbs: Vec<String> = item["verbs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| {
                        let args: Vec<&str> = v["args"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|a| a.as_str().unwrap())
                            .collect();
                        format!("{}({})", v["verb"].as_str().unwrap(), args.join(","))
                    })
                    .collect();
                (
                    item["class"].as_str().unwrap().to_owned(),
                    selector.join(" "),
                    verbs.join(" "),
                )
            })
            .collect()
    }

    fn sources(reply: &Reply) -> Value {
        reply.json()["sources"].clone()
    }
}

fn row(class: &str, selector: &str, verbs: &str) -> (String, String, String) {
    (class.to_owned(), selector.to_owned(), verbs.to_owned())
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// AC1 — `maosctl inbox` lists all five pending classes with their decision verbs
// ═════════════════════════════════════════════════════════════════════════════════════════════

/// AC1 — a fully authorized operator reads, through the real CLI and the raw door, EXACTLY the
/// five classes' pending decisions: the registry halt (not the budget's generic-registry twin),
/// both pending skills by entry id, the re-pin with its observed nonce, 24.3's
/// request, 24.6's breach; sorted by class then selector. Reads change no source state or
/// journal. The advertised approval and budget paths then work through their producers and the
/// rows disappear on the next read.
///
/// **Plants:** P1, P3.
#[test]
fn ac1_the_inbox_lists_all_five_classes_with_exact_selectors_and_verbs() {
    let h = Rig24::all(full(&bob()));
    let bob_jwt = h.p.t.bob.clone();
    // The budget breach is ALSO present in the generic registry; it must not be a sixth row.
    let budget = h.seeds.budget.clone().unwrap();
    h.p.world
        .halt_registry
        .insert_pending_with_metadata(
            HaltId::new(budget.clone()).unwrap(),
            HaltState::PendingResolution,
            PendingHaltMetadata {
                spirit_pid: h.pid,
                spirit_id: SPIRIT.into(),
                payload: EpistemicHaltPayload::new(
                    budget.clone(),
                    "budget".into(),
                    1.0,
                    None,
                    "p".into(),
                    "f".into(),
                )
                .unwrap(),
                fired_ns: 1,
            },
        )
        .unwrap();

    let approvals_before = h.p.approvals().len();
    let queue_before = std::fs::read(&h.queue).unwrap();
    let pending_before = h.hold.as_ref().unwrap().pending().unwrap();
    let reply = h.get(&bob_jwt);
    let rows = Rig24::rows(&reply);
    let mut skills = h.seeds.skills.clone();
    skills.sort();
    let mut expected = vec![
        row(
            "halt",
            &format!("halt={} spirit={SPIRIT}", h.seeds.halt.as_ref().unwrap()),
            "resolve(resolution)",
        ),
        row(
            "skill",
            &format!("entry={}", skills[0]),
            "approve() reject()",
        ),
        row(
            "skill",
            &format!("entry={}", skills[1]),
            "approve() reject()",
        ),
        row(
            "repin",
            &format!("boot_nonce={} peer={PEER}", 0x19_7Bu64),
            "approve(boot_nonce) reject(boot_nonce)",
        ),
        row(
            "approval",
            &format!("approval={}", h.seeds.approval.as_ref().unwrap()),
            "approve(intent) deny(intent)",
        ),
        row(
            "budget",
            &format!("halt={budget} spirit={SPIRIT} version=1"),
            "override(limit,expected_version,intent)",
        ),
    ];
    // Selector fields are emitted in key order by the JSON object; compare as sorted field sets.
    let norm = |rows: &[(String, String, String)]| {
        let mut out: Vec<(String, Vec<String>, String)> = rows
            .iter()
            .map(|(c, s, v)| {
                let mut fields: Vec<String> = s.split(' ').map(str::to_owned).collect();
                fields.sort();
                (c.clone(), fields, v.clone())
            })
            .collect();
        out.sort();
        out
    };
    expected.sort();
    assert_eq!(
        norm(&rows),
        norm(&expected),
        "exact (class, selector, verbs) set"
    );
    assert_eq!(reply.json()["count"], 6);
    assert_eq!(reply.json()["complete"], true);
    // Class order is the wire order.
    let classes: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(
        classes,
        ["halt", "skill", "skill", "repin", "approval", "budget"]
    );

    // The real CLI shows the same rows and exits 0 (complete).
    let cli = h.p.ctl(Some(&bob_jwt), &["inbox"]);
    cli.ok();
    for (class, _, _) in &expected {
        assert!(
            cli.stdout.contains(&format!("\n{class}\t")),
            "{}",
            cli.text()
        );
    }
    assert!(cli.stdout.starts_with("inbox: 6 item(s)"), "{}", cli.stdout);
    assert!(
        !cli.stdout.contains("resolve")
            || !cli
                .stdout
                .lines()
                .any(|l| l.starts_with("budget") && l.contains("resolve"))
    );

    // Reads left every source and journal unchanged.
    assert_eq!(h.p.approvals().len(), approvals_before);
    assert_eq!(std::fs::read(&h.queue).unwrap(), queue_before);
    assert_eq!(h.hold.as_ref().unwrap().pending().unwrap(), pending_before);
    assert_eq!(h.ctl.as_ref().unwrap().pending().unwrap().len(), 1);

    // The advertised decision paths work at their producers; the rows vanish on the next read.
    let id = h.seeds.approval.clone().unwrap();
    h.p.ctl(
        Some(&bob_jwt),
        &["approve", &id, "--intent", "from the inbox"],
    )
    .ok();
    h.p.ctl(
        Some(&bob_jwt),
        &[
            "budget",
            "override",
            SPIRIT,
            "--halt",
            &budget,
            "--limit",
            "5000",
            "--expected-version",
            "1",
            "--intent",
            "from the inbox",
        ],
    )
    .ok();
    let after = Rig24::rows(&h.get(&bob_jwt));
    let classes: Vec<&str> = after.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(
        classes,
        ["halt", "skill", "skill", "repin"],
        "decided work is gone: {after:?}"
    );
}

/// AC1 (D-24-2-05 A) — two operators with disjoint grants. Alice may resolve ordinary halts but
/// not raise budgets; Mallory may override budgets but not resolve halts. With both decisions
/// pending (the budget halt also present in the generic registry), checked BEFORE either submits:
/// Alice's payload and CLI show count 1 = the halt with `resolve` only and no budget selector;
/// Mallory's show count 1 = the budget row with `override` only and no generic resolve or halt
/// selector. Removing the halt leaves Alice 0 and Mallory 1. An unusable policy is the same fixed
/// 503 for an empty and a populated inbox, disclosing nothing.
///
/// **Plants:** P4, P5.
#[test]
fn ac1_each_operator_sees_only_what_it_may_decide_and_unusable_policy_is_503() {
    let policy = [
        kind_permit(&alice(), "halt.resolve", "halt"),
        kind_permit(&mallory(), "budget.override", "budget"),
    ]
    .concat();
    let h = Rig24::new(
        Plane::sso(policy),
        Attach {
            halt: true,
            budget: true,
            ..Attach::default()
        },
    );
    let budget = h.seeds.budget.clone().unwrap();
    h.p.world
        .halt_registry
        .insert_pending_with_metadata(
            HaltId::new(budget.clone()).unwrap(),
            HaltState::PendingResolution,
            PendingHaltMetadata {
                spirit_pid: h.pid,
                spirit_id: SPIRIT.into(),
                payload: EpistemicHaltPayload::new(
                    budget.clone(),
                    "budget".into(),
                    1.0,
                    None,
                    "p".into(),
                    "f".into(),
                )
                .unwrap(),
                fired_ns: 1,
            },
        )
        .unwrap();
    let halt = h.seeds.halt.clone().unwrap();
    let (alice_jwt, mallory_jwt, bob_jwt) = (
        h.p.t.alice.clone(),
        h.p.t.mallory.clone(),
        h.p.t.bob.clone(),
    );

    let a = h.get(&alice_jwt);
    let a_rows = Rig24::rows(&a);
    assert_eq!(a.json()["count"], 1);
    assert_eq!(a_rows.len(), 1);
    assert_eq!(
        (a_rows[0].0.as_str(), a_rows[0].2.as_str()),
        ("halt", "resolve(resolution)")
    );
    assert!(a_rows[0].1.contains(&halt));
    assert!(
        !a.body.contains(&budget),
        "no budget selector for the halt-only operator: {}",
        a.body
    );
    let m = h.get(&mallory_jwt);
    let m_rows = Rig24::rows(&m);
    assert_eq!(m.json()["count"], 1);
    assert_eq!(
        (m_rows[0].0.as_str(), m_rows[0].2.as_str()),
        ("budget", "override(limit,expected_version,intent)")
    );
    assert!(m_rows[0].1.contains(&budget));
    assert!(
        !m.body.contains(&halt) && !m.body.contains("resolve"),
        "{}",
        m.body
    );
    // Bob holds neither grant: an empty, healthy-looking-but-filtered inbox with no counts of others.
    let b = h.get(&bob_jwt);
    assert_eq!(
        (b.json()["count"].as_u64(), Rig24::rows(&b).len()),
        (Some(0), 0)
    );
    // The CLI agrees for each.
    let cli_a = h.p.ctl(Some(&alice_jwt), &["inbox"]);
    assert!(
        cli_a.stdout.contains("halt\t") && !cli_a.stdout.contains("budget\t"),
        "{}",
        cli_a.text()
    );
    let cli_m = h.p.ctl(Some(&mallory_jwt), &["inbox"]);
    assert!(
        cli_m.stdout.contains("budget\t") && !cli_m.stdout.contains("halt\t"),
        "{}",
        cli_m.text()
    );

    // Remove the ordinary halt: Alice 0, Mallory 1.
    h.p.world
        .halt_registry
        .resolve(&HaltId::new(halt).unwrap(), HaltState::Resumed)
        .unwrap();
    assert_eq!(h.get(&alice_jwt).json()["count"], 0);
    assert_eq!(h.get(&mallory_jwt).json()["count"], 1);

    // An unusable policy: the same fixed 503 for an inbox with rows and for an empty one.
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
    let unprovisioned = Plane {
        rig,
        t,
        verifier_in_use: verifier,
        files: tempfile::tempdir().unwrap(),
        n: AtomicUsize::new(0),
    };
    let empty = call(
        &unprovisioned,
        "GET",
        "/v1/inbox",
        Some(&unprovisioned.t.alice),
        "",
    );
    assert_eq!(
        (empty.status, empty.error()),
        (503, "inbox_unavailable".to_owned())
    );
    let populated = Rig24::new(
        unprovisioned,
        Attach {
            halt: true,
            ..Attach::default()
        },
    );
    let with_rows = populated.get(&populated.p.t.alice.clone());
    assert_eq!(
        (with_rows.status, with_rows.body.as_str()),
        (503, empty.body.as_str()),
        "identical fixed body"
    );
    let cli = populated
        .p
        .ctl(Some(&populated.p.t.alice.clone()), &["inbox"]);
    assert_ne!(cli.code, 0, "{}", cli.text());
}

/// AC1 — a missing producer is `unavailable`, never a healthy empty list; an installed empty
/// store is healthy; an unreadable skill queue is unavailable while the other sources' rows
/// stay; the incomplete one-shot exits 75.
///
/// **Plants:** P2.
#[test]
fn ac1_a_missing_or_unreadable_source_is_unavailable_never_an_empty_list() {
    let h = Rig24::new(
        Plane::sso(full(&bob())),
        Attach {
            halt: true,
            skills: true,
            ..Attach::default()
        },
    );
    let jwt = h.p.t.bob.clone();
    let first = h.get(&jwt);
    let sources = Rig24::sources(&first);
    assert_eq!(sources["halt"], "ok");
    assert_eq!(sources["skill"], "ok");
    for missing in ["repin", "approval", "budget"] {
        assert_eq!(sources[missing], "unavailable:not_installed", "{missing}");
    }
    assert_eq!(first.json()["complete"], false);
    let cli = h.p.ctl(Some(&jwt), &["inbox"]);
    cli.exit(75);
    assert!(
        cli.stdout.contains("halt\t") && cli.stdout.contains("skill\t"),
        "healthy rows still shown: {}",
        cli.text()
    );
    assert!(cli.stderr.contains("incomplete"), "{}", cli.text());

    // An installed EMPTY re-pin store is healthy and distinguishable from not installed.
    assert!(h
        .p
        .door
        .repin_control()
        .install(Arc::new(InMemoryTofuPinStore::new())));
    let installed = h.get(&jwt);
    assert_eq!(Rig24::sources(&installed)["repin"], "ok");
    assert!(Rig24::rows(&installed).iter().all(|r| r.0 != "repin"));

    // An unreadable skill queue: that source alone is unavailable; no old rows are shown.
    std::fs::write(&h.queue, b"{ not json").unwrap();
    let broken = h.get(&jwt);
    assert_eq!(Rig24::sources(&broken)["skill"], "unavailable:unreadable");
    let rows = Rig24::rows(&broken);
    assert!(
        rows.iter().all(|r| r.0 != "skill") && rows.iter().any(|r| r.0 == "halt"),
        "{rows:?}"
    );
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// Round 1 — source-health faithfulness (discovery, legacy queue, re-pin store)
// ═════════════════════════════════════════════════════════════════════════════════════════════

/// A skills rig whose discovery roots and legacy queue file are hermetic: `(rig, root_a, root_b,
/// legacy)`; `root_a` exists, `root_b` is absent until a test makes it something.
fn scan_rig() -> (
    Rig24,
    std::path::PathBuf,
    std::path::PathBuf,
    std::path::PathBuf,
) {
    let h = Rig24::new(
        Plane::sso(full(&bob())),
        Attach {
            skills: true,
            ..Attach::default()
        },
    );
    let base = h.p.files.path().to_path_buf();
    let (a, b, legacy) = (
        base.join("scan-a"),
        base.join("scan-b"),
        base.join("legacy-queue.json"),
    );
    std::fs::create_dir_all(&a).unwrap();
    h.p.door
        .set_skill_scan(vec![a.clone(), b.clone()], legacy.clone());
    (h, a, b, legacy)
}

fn skill_rows(reply: &Reply) -> usize {
    Rig24::rows(reply).iter().filter(|r| r.0 == "skill").count()
}

/// Round 1 (3)+(4) — a failed discovery is `unavailable:discovery_failed`, never `skill=ok`
/// with zero rows: an unreadable search root and an unreadable skill file both fail it, an
/// ABSENT root does not, and a merely MALFORMED skill is skipped by design.
///
/// **Plant P9:** `inbox_door.rs`: `if !discovered.faults.is_empty() {` → `if false {`.
#[test]
fn round1_a_failed_skill_discovery_is_unavailable_never_ok_with_zero_rows() {
    let (h, a, b, _) = scan_rig();
    let jwt = h.p.t.bob.clone();
    std::fs::write(a.join("broken.md"), "---\nid = 'x'\n---\n").unwrap();
    let healthy = h.get(&jwt);
    assert_eq!(Rig24::sources(&healthy)["skill"], "ok");
    assert_eq!(
        skill_rows(&healthy),
        2,
        "the absent root and the malformed file are not faults"
    );

    // The second root exists but cannot be listed (a regular file).
    std::fs::write(&b, b"not a directory").unwrap();
    let blocked = h.get(&jwt);
    assert_eq!(
        Rig24::sources(&blocked)["skill"],
        "unavailable:discovery_failed"
    );
    assert_eq!(skill_rows(&blocked), 0);
    std::fs::remove_file(&b).unwrap();

    // A skill file that cannot be read (not UTF-8).
    std::fs::create_dir_all(&b).unwrap();
    std::fs::write(b.join("unreadable.md"), [0xff, 0xfe, 0x00]).unwrap();
    let unreadable = h.get(&jwt);
    assert_eq!(
        Rig24::sources(&unreadable)["skill"],
        "unavailable:discovery_failed"
    );
    assert_eq!(skill_rows(&unreadable), 0);
    std::fs::remove_dir_all(&b).unwrap();
    assert_eq!(Rig24::sources(&h.get(&jwt))["skill"], "ok");
}

/// Round 1 (5) — a legacy-only queue (the old shared file waiting; the decision path would
/// migrate it) is `unavailable:migration_required` on read; reading moves nothing, journals
/// nothing.
///
/// **Plant P10:** `inbox_door.rs`: `if legacy_waiting.map_err(|_| "unreadable")? {` → `if false {`.
#[test]
fn round1_a_legacy_queue_waiting_for_migration_is_unavailable_and_untouched() {
    let (h, _, _, legacy) = scan_rig();
    let jwt = h.p.t.bob.clone();
    assert_eq!(Rig24::sources(&h.get(&jwt))["skill"], "ok");
    std::fs::write(
        &legacy,
        b"{\"schema_version\":\"maos.skill-queue.v1\",\"pending\":[]}",
    )
    .unwrap();
    let (legacy_before, queue_before, approvals_before) = (
        std::fs::read(&legacy).unwrap(),
        std::fs::read(&h.queue).unwrap(),
        h.p.approvals().len(),
    );
    let waiting = h.get(&jwt);
    assert_eq!(
        Rig24::sources(&waiting)["skill"],
        "unavailable:migration_required"
    );
    assert_eq!(skill_rows(&waiting), 0);
    assert_eq!(
        std::fs::read(&legacy).unwrap(),
        legacy_before,
        "the legacy queue is not moved"
    );
    assert_eq!(std::fs::read(&h.queue).unwrap(), queue_before);
    assert_eq!(
        h.p.approvals().len(),
        approvals_before,
        "nothing is journaled on read"
    );
}

/// A scripted pin-file port: writes succeed until `fail` is set.
#[derive(Default)]
struct FlakyPins {
    fail: std::sync::atomic::AtomicBool,
}

impl maos_a2a_core::tofu::PinPersistence for FlakyPins {
    fn load(&self) -> Vec<maos_a2a_core::tofu::PinRecord> {
        Vec::new()
    }
    fn store(&self, _: &[maos_a2a_core::tofu::PinRecord]) -> Result<(), String> {
        if self.fail.load(std::sync::atomic::Ordering::SeqCst) {
            Err("disk full".into())
        } else {
            Ok(())
        }
    }
    fn fence(&self) -> Result<(), String> {
        Ok(())
    }
}

/// Round 1 (6) — after a failed pin-file write the re-pin source is `unavailable:degraded` and
/// lists no rows (the in-memory list is ahead of the durable file); a later successful write
/// restores it.
///
/// **Plant P11:** `maos-a2a-core/src/tofu.rs`, `healthy_pending_repins`: the guard
/// `(!self.is_degraded() && !self.write_uncertain()).then(|| self.pending_repins())` →
/// `Some(self.pending_repins())`.
#[test]
fn round1_a_degraded_repin_store_is_unavailable_not_its_in_memory_rows() {
    let h = Rig24::new(Plane::sso(full(&bob())), Attach::default());
    let jwt = h.p.t.bob.clone();
    let port = Arc::new(FlakyPins::default());
    let store = Arc::new(InMemoryTofuPinStore::new().with_persistence(port.clone()));
    assert!(h.p.door.repin_control().install(Arc::clone(&store)));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let pin = |name: &str, nonce: u64| {
        let seed = name.bytes().last().unwrap_or(0);
        let distinct = PeerCertFingerprint::from_cert_der(&[seed; 8]);
        rt.block_on(async {
            store
                .pin_first_contact(&PeerId::new(name), &distinct, &distinct, nonce)
                .await
                .expect("pin");
        })
    };
    let restart = |name: &str, nonce: u64| {
        rt.block_on(async {
            store
                .invalidate_if_boot_nonce_differs(&PeerId::new(name), nonce)
                .await
                .expect("restart");
        })
    };
    pin("peer-a", 1);
    restart("peer-a", 2);
    let healthy = h.get(&jwt);
    assert_eq!(Rig24::sources(&healthy)["repin"], "ok");
    assert_eq!(
        Rig24::rows(&healthy)
            .iter()
            .filter(|r| r.0 == "repin")
            .count(),
        1
    );

    pin("peer-b", 1);
    port.fail.store(true, std::sync::atomic::Ordering::SeqCst);
    restart("peer-b", 2);
    assert!(
        store.is_degraded(),
        "the failed narrowing write degrades the store"
    );
    assert_eq!(
        store.pending_repins().len(),
        2,
        "the in-memory list is ahead of the file"
    );
    let degraded = h.get(&jwt);
    assert_eq!(Rig24::sources(&degraded)["repin"], "unavailable:degraded");
    assert!(Rig24::rows(&degraded).iter().all(|r| r.0 != "repin"));

    port.fail.store(false, std::sync::atomic::Ordering::SeqCst);
    pin("peer-c", 1);
    let recovered = h.get(&jwt);
    assert_eq!(Rig24::sources(&recovered)["repin"], "ok");
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// AC2 — `maosctl inbox --watch` polls
// ═════════════════════════════════════════════════════════════════════════════════════════════

fn spawn_watch(h: &Rig24, jwt: &str) -> (std::process::Child, std::sync::mpsc::Receiver<String>) {
    let home = h.p.files.path().join("home-watch");
    std::fs::create_dir_all(&home).unwrap();
    let assertion = h.p.assertion_file(jwt);
    let mut child = std::process::Command::new(maosctl())
        .env_clear()
        .env("HOME", &home)
        .env("MAOS_HOME", &home)
        .env("XDG_DATA_HOME", home.join("xdg"))
        .env(
            "MAOS_OPERATOR_HTTP_ENDPOINT",
            format!("tcp://{}", h.p.rig.addr()),
        )
        .env("MAOS_OPERATOR_BEARER_TOKEN", TOKEN)
        .env("MAOS_OPERATOR_ASSERTION_FILE", assertion)
        .args(["inbox", "--watch"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn maosctl inbox --watch");
    let (tx, rx) = std::sync::mpsc::channel();
    let stdout = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        let mut block = String::new();
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if line.is_empty() {
                let _ = tx.send(std::mem::take(&mut block));
            } else {
                block.push_str(&line);
                block.push('\n');
            }
        }
    });
    (child, rx)
}

fn next_block(rx: &std::sync::mpsc::Receiver<String>, until: impl Fn(&str) -> bool) -> String {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let block = rx.recv_timeout(left).expect("a snapshot arrives in time");
        if until(&block) {
            return block;
        }
    }
}

/// AC2 — ONE invocation issues distinct authenticated reads: the first snapshot, then a snapshot
/// WITHOUT the decided approval, then a failed source (that class alone unavailable, no stale
/// rows presented as current), then fresh recovery; after cancellation no further request
/// reaches the port and nothing is written. A refused read (an expired assertion) ends the watch
/// with the auth code and prints no rows and no credential.
///
/// **Plant:** P6.
#[test]
fn ac2_watch_polls_afresh_reports_a_failed_source_recovers_and_stops_on_cancel() {
    let h = Rig24::new(
        Plane::sso(full(&bob())),
        Attach {
            halt: true,
            skills: true,
            approval: true,
            ..Attach::default()
        },
    );
    let jwt = h.p.t.bob.clone();
    let (mut child, rx) = spawn_watch(&h, &jwt);
    let first = next_block(&rx, |_| true);
    assert!(first.contains("approval\t"), "{first}");
    let reads_after_first = h.p.port.inbox_reads.load(Ordering::SeqCst);
    assert!(reads_after_first >= 1);

    // A live decision changes the next snapshot.
    let id = h.seeds.approval.clone().unwrap();
    h.p.ctl(Some(&jwt), &["approve", &id, "--intent", "watch it"])
        .ok();
    let changed = next_block(&rx, |b| !b.contains("approval\t"));
    assert!(changed.contains("halt\t"), "{changed}");

    // One source fails for a poll, then is restored.
    let good = std::fs::read(&h.queue).unwrap();
    std::fs::write(&h.queue, b"{ not json").unwrap();
    let failed = next_block(&rx, |b| b.contains("skill=unavailable:unreadable"));
    assert!(!failed.contains("skill\t"), "no stale skill rows: {failed}");
    assert!(failed.contains("halt\t"), "healthy rows remain: {failed}");
    std::fs::write(&h.queue, good).unwrap();
    let recovered = next_block(&rx, |b| b.contains("skill=ok"));
    assert!(recovered.matches("skill\t").count() == 2, "{recovered}");

    // Distinct authenticated reads from the same invocation.
    assert!(h.p.port.inbox_reads.load(Ordering::SeqCst) >= reads_after_first + 3);

    // Cancel: no further request, no write.
    let rows_before = h.p.approvals().len();
    child.kill().unwrap();
    child.wait().unwrap();
    let settled = h.p.port.inbox_reads.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(
        h.p.port.inbox_reads.load(Ordering::SeqCst),
        settled,
        "a cancelled watch issues no request"
    );
    assert_eq!(h.p.approvals().len(), rows_before, "and writes nothing");

    // A refused subsequent read ends a watch: no rows, no credential in any output.
    let expired = h.p.t.expired.clone();
    let output = {
        let (mut child, _rx) = spawn_watch(&h, &expired);
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                let out = child.wait_with_output().unwrap();
                assert_eq!(status.code(), Some(77));
                break out;
            }
            assert!(
                Instant::now() < deadline,
                "the watch must end on a refused read"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !text.contains("halt\t") && !text.contains(&expired) && !text.contains(TOKEN),
        "{text}"
    );
}
