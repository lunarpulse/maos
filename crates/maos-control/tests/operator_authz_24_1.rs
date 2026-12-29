//! Story 24.1 (S2, D-24-1-02/04/07) — canonical operator targets, admission and replay.
//!
//! Negatives first. The engine here is an exact-triple table so the matrix proves the
//! authorizer hands the CANONICAL action and target to policy (and nothing else); the real Cedar
//! behaviour over the same strings is covered in `maos-pdp`'s `operator_policy_24_1`.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use maos_control::{
    Admission, DenyReason, HostResource, OperatorAction, OperatorAuthorizer, OperatorCommand,
    OperatorPolicyEngine, OperatorTarget, PolicyOutcome, ReplayIndex, ReplayLookup, TargetFault,
    UpgradePolicyRequest, HUMAN_ONLY_ACTIONS,
};
use maos_domain::ports::{
    AuthenticatedPrincipal, BearerAdmission, OperatorActorKind, OperatorPrincipal,
    TrustedRuleLoader, UtcNumericDate, VerifiedOperatorValidity,
};

// ── fixtures ──

fn human(issuer: &str, subject: &str) -> OperatorPrincipal {
    let validity = VerifiedOperatorValidity::from_verified_claims(
        issuer,
        "maos-door",
        subject,
        None,
        None,
        UtcNumericDate::from_secs(4_000_000_000).unwrap(),
    )
    .unwrap();
    let verified = AuthenticatedPrincipal {
        subject: subject.to_owned(),
        issuer: issuer.to_owned(),
        audience: "maos-door".to_owned(),
        attributes: HashMap::new(),
        validity: Some(validity),
    };
    OperatorPrincipal::human_sso(&verified, &[]).unwrap()
}

fn alice() -> OperatorPrincipal {
    human("https://idp.example", "alice")
}

fn bob() -> OperatorPrincipal {
    human("https://idp.example", "bob")
}

fn bearer() -> OperatorPrincipal {
    OperatorPrincipal::single_bearer(BearerAdmission::after_constant_time_match())
}

fn rule() -> OperatorPrincipal {
    OperatorPrincipal::policy_rule(
        TrustedRuleLoader::installed()
            .admit_rule("nightly")
            .unwrap(),
    )
}

/// Exact `(actor key, action key, target key)` permits, with a call counter.
#[derive(Default)]
struct TableEngine {
    permits: Mutex<HashSet<(String, &'static str, String)>>,
    calls: AtomicUsize,
    outcome_override: Mutex<Option<PolicyOutcome>>,
}

impl TableEngine {
    fn permit(&self, who: &OperatorPrincipal, action: OperatorAction, target: &OperatorTarget) {
        self.permits
            .lock()
            .unwrap()
            .insert((who.key(), action.key(), target.key()));
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl OperatorPolicyEngine for TableEngine {
    fn decide(
        &self,
        principal: &OperatorPrincipal,
        action: OperatorAction,
        target: &OperatorTarget,
    ) -> PolicyOutcome {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(forced) = *self.outcome_override.lock().unwrap() {
            return forced;
        }
        let hit =
            self.permits
                .lock()
                .unwrap()
                .contains(&(principal.key(), action.key(), target.key()));
        if hit {
            PolicyOutcome::Permit
        } else {
            PolicyOutcome::Deny
        }
    }
}

fn authorizer(engine: &Arc<TableEngine>) -> OperatorAuthorizer {
    OperatorAuthorizer::new(engine.clone(), "boot1").unwrap()
}

fn pause(id: &str) -> OperatorCommand {
    OperatorCommand::Pause {
        spirit_id: id.to_owned(),
    }
}

fn is_permit(admission: &Admission) -> bool {
    matches!(admission, Admission::Permit { .. })
}

// ── exhaustive roster: adding an OperatorCommand variant must fail to compile HERE too ──

fn roster_name(command: &OperatorCommand) -> &'static str {
    match command {
        OperatorCommand::Start { .. } => "start",
        OperatorCommand::Pause { .. } => "pause",
        OperatorCommand::Resume { .. } => "resume",
        OperatorCommand::Unload { .. } => "unload",
        OperatorCommand::QuarantineRelease { .. } => "quarantine_release",
        OperatorCommand::Posture { .. } => "posture",
        OperatorCommand::Upgrade { .. } => "upgrade",
        OperatorCommand::HotSwapPrecheck { .. } => "hot_swap_precheck",
        OperatorCommand::Uninstall { .. } => "uninstall",
        OperatorCommand::ResolveHalt { .. } => "resolve_halt",
        OperatorCommand::OrchestratorEnqueue { .. } => "orchestrator_enqueue",
        OperatorCommand::OrchestratorRecall { .. } => "orchestrator_recall",
        OperatorCommand::OptionPick { .. } => "option_pick",
        OperatorCommand::Ask { .. } => "ask",
        OperatorCommand::RevokeToken { .. } => "revoke_token",
        OperatorCommand::ImportRevocations { .. } => "import_revocations",
        OperatorCommand::ForgetMemory { .. } => "forget_memory",
        OperatorCommand::ReleaseLegalHold { .. } => "release_legal_hold",
        OperatorCommand::AuditRotate => "audit_rotate",
        OperatorCommand::AuditExportEvidence { .. } => "audit_export_evidence",
        OperatorCommand::AuditInclusionProof { .. } => "audit_inclusion_proof",
        OperatorCommand::SkillDecision { .. } => "skill_decision",
        OperatorCommand::AdmitGovernanceSchema { .. } => "admit_governance_schema",
        OperatorCommand::Load { .. } => "load",
        OperatorCommand::RepinDecision { .. } => "repin_decision",
        OperatorCommand::A2aSend { .. } => "a2a_send",
        OperatorCommand::ApprovalDecision { .. } => "approval_decision",
        OperatorCommand::BudgetOverride { .. } => "budget_override",
        OperatorCommand::CollectiveDigestRead { .. } => "collective_digest_read",
    }
}

fn upgrade(create_plan: bool) -> OperatorCommand {
    OperatorCommand::Upgrade {
        spirit_id: "s1".into(),
        target_manifest: "/m.toml".into(),
        policy: UpgradePolicyRequest::HotSwap,
        attestation: None,
        vetter_keyring: None,
        from_version: None,
        candidates: Vec::new(),
        create_plan,
    }
}

/// One command per variant (two for the verb-splitting ones) with the exact expected
/// `(action key, target key)`.
fn expected_table() -> Vec<(OperatorCommand, &'static str, &'static str, &'static str)> {
    let s = |id: &str| id.to_owned();
    vec![
        (
            OperatorCommand::Start { spirit_id: s("s1") },
            "start",
            "spirit.start",
            "spirit:s1",
        ),
        (pause("s1"), "pause", "spirit.pause", "spirit:s1"),
        (
            OperatorCommand::Resume { spirit_id: s("s1") },
            "resume",
            "spirit.resume",
            "spirit:s1",
        ),
        (
            OperatorCommand::Unload { spirit_id: s("s1") },
            "unload",
            "spirit.unload",
            "spirit:s1",
        ),
        (
            OperatorCommand::QuarantineRelease { spirit_id: s("s1") },
            "quarantine_release",
            "spirit.quarantine_release",
            "spirit:s1",
        ),
        (
            OperatorCommand::Posture {
                spirit_id: s("s1"),
                posture: s("strict"),
            },
            "posture",
            "spirit.posture",
            "spirit:s1",
        ),
        (upgrade(false), "upgrade", "spirit.upgrade", "spirit:s1"),
        (upgrade(true), "upgrade", "spirit.upgrade_plan", "spirit:s1"),
        (
            OperatorCommand::HotSwapPrecheck {
                spirit_id: s("s1"),
                target_manifest: None,
            },
            "hot_swap_precheck",
            "spirit.hot_swap_precheck",
            "spirit:s1",
        ),
        (
            OperatorCommand::Uninstall { spirit_id: s("s1") },
            "uninstall",
            "spirit.uninstall",
            "spirit:s1",
        ),
        (
            OperatorCommand::ResolveHalt {
                spirit_id: s("s1"),
                halt_id: s("h1"),
                resolution: s("resume"),
                rationale: None,
            },
            "resolve_halt",
            "halt.resolve",
            "halt:(s1,h1)",
        ),
        (
            OperatorCommand::OrchestratorEnqueue {
                spirit_id: s("s1"),
                text: s("x"),
            },
            "orchestrator_enqueue",
            "orchestrator.enqueue",
            "spirit:s1",
        ),
        (
            OperatorCommand::OrchestratorRecall { spirit_id: s("s1") },
            "orchestrator_recall",
            "orchestrator.recall",
            "spirit:s1",
        ),
        (
            OperatorCommand::OptionPick {
                spirit_id: s("butler"),
                pick: 1,
                work_mode: s("m"),
            },
            "option_pick",
            "butler.option_pick",
            "spirit:butler",
        ),
        (
            OperatorCommand::Ask {
                spirit_id: s("s1"),
                text: s("hi"),
                idempotency_key: None,
                assertion: None,
            },
            "ask",
            "task.ask",
            "spirit:s1",
        ),
        (
            OperatorCommand::RevokeToken { token_id: s("t-1") },
            "revoke_token",
            "token.revoke",
            "token:t-1",
        ),
        (
            OperatorCommand::ImportRevocations { crl: vec![1, 2] },
            "import_revocations",
            "revocations.import",
            "host:revocations",
        ),
        (
            OperatorCommand::ForgetMemory {
                principal: s("held@example.org"),
                reason: None,
            },
            "forget_memory",
            "memory.forget",
            "memory:held%40example.org",
        ),
        (
            OperatorCommand::ReleaseLegalHold {
                principal: s("held@example.org"),
            },
            "release_legal_hold",
            "legal_hold.release",
            "legal_hold:held%40example.org",
        ),
        (
            OperatorCommand::AuditRotate,
            "audit_rotate",
            "audit.rotate",
            "host:audit",
        ),
        (
            OperatorCommand::AuditInclusionProof {
                frame_id: None,
                insertion_id: Some(1),
            },
            "audit_inclusion_proof",
            "audit.export_evidence",
            "host:audit",
        ),
        (
            OperatorCommand::AuditExportEvidence {
                out: s("/var/lib/maos/bundle"),
                audit_bundle: None,
                since: None,
            },
            "audit_export_evidence",
            "audit.export_evidence",
            "host:audit",
        ),
        (
            OperatorCommand::SkillDecision {
                entry: s("sk1"),
                approve: true,
                actor: s("x"),
            },
            "skill_decision",
            "skill.approve",
            "skill:sk1",
        ),
        (
            OperatorCommand::SkillDecision {
                entry: s("sk1"),
                approve: false,
                actor: s("x"),
            },
            "skill_decision",
            "skill.reject",
            "skill:sk1",
        ),
        (
            OperatorCommand::AdmitGovernanceSchema {
                schema: serde_json::json!({}),
            },
            "admit_governance_schema",
            "governance_schema.admit",
            "host:governance_schema",
        ),
        (
            OperatorCommand::Load {
                manifest: s("/srv/m/a b.toml"),
            },
            "load",
            "spirit.load",
            "manifest:%2Fsrv%2Fm%2Fa%20b.toml",
        ),
        (
            OperatorCommand::RepinDecision {
                peer: s("peer-a"),
                boot_nonce: 7,
                approve: true,
                actor: s("x"),
            },
            "repin_decision",
            "repin.approve",
            "peer:peer-a",
        ),
        (
            OperatorCommand::RepinDecision {
                peer: s("peer-a"),
                boot_nonce: 7,
                approve: false,
                actor: s("x"),
            },
            "repin_decision",
            "repin.reject",
            "peer:peer-a",
        ),
        (
            OperatorCommand::A2aSend {
                peer: s("peer-a"),
                text: s("t"),
            },
            "a2a_send",
            "a2a.send",
            "peer:peer-a",
        ),
        (
            OperatorCommand::ApprovalDecision {
                approval_id: s("ap-1"),
                approve: true,
                intent: s("why"),
            },
            "approval_decision",
            "approval.approve",
            "approval:ap-1",
        ),
        (
            OperatorCommand::ApprovalDecision {
                approval_id: s("ap-1"),
                approve: false,
                intent: s("why"),
            },
            "approval_decision",
            "approval.deny",
            "approval:ap-1",
        ),
        (
            OperatorCommand::BudgetOverride {
                spirit_id: s("s1"),
                halt_id: s("bh-0"),
                new_limit_micro_usd: 5,
                expected_version: 1,
                intent: s("why"),
            },
            "budget_override",
            "budget.override",
            "budget:s1",
        ),
        (
            OperatorCommand::CollectiveDigestRead {
                target: s("host-a"),
                spirit: s("s1"),
            },
            "collective_digest_read",
            "collective.digest_read",
            "peer:host-a",
        ),
    ]
}

#[test]
fn every_command_maps_to_its_canonical_action_and_target_without_state() {
    let mut seen_variants = HashSet::new();
    for (command, variant, action, target) in expected_table() {
        assert_eq!(roster_name(&command), variant);
        seen_variants.insert(variant);
        let (got_action, got_target) = command.operator_request().unwrap();
        assert_eq!(got_action.key(), action, "{variant}");
        assert_eq!(got_target.key(), target, "{variant}");
        assert!(got_action.accepts(&got_target), "{variant}");
    }
    // Every variant of the enum appears in the table (29 variants).
    assert_eq!(seen_variants.len(), 29);
}

// ── malformed / nested targets are refused before any state-bearing probe or policy call ──

#[test]
fn malformed_and_nested_targets_are_refused_before_policy() {
    let engine = Arc::new(TableEngine::default());
    *engine.outcome_override.lock().unwrap() = Some(PolicyOutcome::Permit);
    let auth = authorizer(&engine);
    let long = "a".repeat(129);
    let bad: Vec<(OperatorCommand, TargetFault)> = vec![
        (pause(""), TargetFault::Empty),
        (pause("a/b"), TargetFault::BadCharacter),
        (pause("a:b"), TargetFault::BadCharacter),
        (pause("a b"), TargetFault::BadCharacter),
        (pause("a%2Fb"), TargetFault::BadCharacter),
        (pause("a\nb"), TargetFault::BadCharacter),
        (pause(".."), TargetFault::DotSegment),
        (pause("."), TargetFault::DotSegment),
        (pause(&long), TargetFault::TooLong),
        (
            OperatorCommand::ResolveHalt {
                spirit_id: "s1".into(),
                halt_id: "h/1".into(),
                resolution: "resume".into(),
                rationale: None,
            },
            TargetFault::BadCharacter,
        ),
        (
            OperatorCommand::RevokeToken {
                token_id: "t/../x".into(),
            },
            TargetFault::BadCharacter,
        ),
        (
            OperatorCommand::Load {
                manifest: "relative/m.toml".into(),
            },
            TargetFault::NotCanonicalPath,
        ),
        (
            OperatorCommand::Load {
                manifest: "/srv/../etc/m.toml".into(),
            },
            TargetFault::NotCanonicalPath,
        ),
        (
            OperatorCommand::Load {
                manifest: "/srv//m.toml".into(),
            },
            TargetFault::NotCanonicalPath,
        ),
        (
            OperatorCommand::Load {
                manifest: "/srv/m\0.toml".into(),
            },
            TargetFault::ControlCharacter,
        ),
        (
            OperatorCommand::ReleaseLegalHold {
                principal: "  ".into(),
            },
            TargetFault::Empty,
        ),
        (
            OperatorCommand::ForgetMemory {
                principal: "a\r\nb".into(),
                reason: None,
            },
            TargetFault::ControlCharacter,
        ),
        (
            OperatorCommand::A2aSend {
                peer: "p/q".into(),
                text: "t".into(),
            },
            TargetFault::BadCharacter,
        ),
    ];
    for (command, fault) in bad {
        assert_eq!(
            auth.authorize(&alice(), &command),
            Admission::Malformed(match command.operator_request() {
                Err(error) => {
                    assert_eq!(error.fault, fault, "{command:?}");
                    error
                }
                Ok(_) => panic!("accepted malformed {command:?}"),
            })
        );
    }
    assert_eq!(
        engine.calls(),
        0,
        "policy must not run for a malformed target"
    );
}

#[test]
fn malformed_target_error_does_not_echo_caller_text() {
    let error = pause("secret-canary/../x").operator_request().unwrap_err();
    let rendered = format!("{error} {error:?}");
    assert!(!rendered.contains("canary"), "{rendered}");
}

#[test]
fn action_must_fit_target_kind_and_host_singleton() {
    let engine = Arc::new(TableEngine::default());
    *engine.outcome_override.lock().unwrap() = Some(PolicyOutcome::Permit);
    let auth = authorizer(&engine);
    // A spirit target under a halt action, an audit target under the revocation import.
    for (action, target) in [
        (
            OperatorAction::HaltResolve,
            OperatorTarget::spirit("s1").unwrap(),
        ),
        (
            OperatorAction::SpiritPause,
            OperatorTarget::token("s1").unwrap(),
        ),
        (
            OperatorAction::RevocationsImport,
            OperatorTarget::Host(HostResource::Audit),
        ),
        (
            OperatorAction::AuditRotate,
            OperatorTarget::Host(HostResource::Revocations),
        ),
        (
            OperatorAction::Approve,
            OperatorTarget::spirit("s1").unwrap(),
        ),
        (
            OperatorAction::BudgetRaise,
            OperatorTarget::approval("a1").unwrap(),
        ),
    ] {
        match auth.authorize_action(&alice(), action, target) {
            Admission::Malformed(error) => {
                assert_eq!(error.fault, TargetFault::ActionTargetMismatch)
            }
            other => panic!("{action:?}: {other:?}"),
        }
    }
    assert_eq!(engine.calls(), 0);
}

// ── delimiter collisions ──

#[test]
fn encoded_targets_never_collide_across_delimiters() {
    let mut keys = HashSet::new();
    let targets = vec![
        OperatorTarget::collective("a,b", "c", "d", "e").unwrap(),
        OperatorTarget::collective("a", "b,c", "d", "e").unwrap(),
        OperatorTarget::collective("a", "b", "c,d", "e").unwrap(),
        OperatorTarget::collective("a%2Cb", "c", "d", "e").unwrap(),
        OperatorTarget::collective("a", "b", "c", "d,e").unwrap(),
        OperatorTarget::collective("(a", "b)", "c", "d").unwrap(),
        OperatorTarget::collective("a:b", "c", "d", "e").unwrap(),
        OperatorTarget::collective("a", "b:c", "d", "e").unwrap(),
        OperatorTarget::legal_hold("a,b").unwrap(),
        OperatorTarget::memory("a,b").unwrap(),
        OperatorTarget::legal_hold("x@y").unwrap(),
        OperatorTarget::legal_hold("x%40y").unwrap(),
        OperatorTarget::halt("a", "b").unwrap(),
        OperatorTarget::spirit("a").unwrap(),
        OperatorTarget::token("a").unwrap(),
        OperatorTarget::peer("a").unwrap(),
        OperatorTarget::skill("a").unwrap(),
        OperatorTarget::budget("a").unwrap(),
        OperatorTarget::approval("a").unwrap(),
        OperatorTarget::manifest("/a").unwrap(),
    ];
    for target in &targets {
        assert!(keys.insert(target.key()), "collision on {}", target.key());
        // Inside the id, only the tuple's own delimiters are unescaped.
        let id = target.id();
        let inner = id
            .strip_prefix('(')
            .and_then(|s| s.strip_suffix(')'))
            .unwrap_or(&id);
        assert!(!inner.contains(['(', ')', ':']), "{id}");
    }
    // Kind never contains the kind/id separator.
    assert!(targets.iter().all(|t| !t.kind().contains(':')));
}

#[test]
fn collective_target_shape() {
    let target = OperatorTarget::collective("t1", "p1", "ns", "k 1").unwrap();
    assert_eq!(target.kind(), "collective");
    assert_eq!(target.id(), "(t1,p1,ns,k%201)");
    assert_eq!(target.key(), "collective:(t1,p1,ns,k%201)");
    assert!(OperatorAction::CollectiveErase.accepts(&target));
}

#[test]
fn caller_supplied_actor_field_never_changes_the_request() {
    let first = OperatorCommand::SkillDecision {
        entry: "sk1".into(),
        approve: true,
        actor: "alice".into(),
    };
    let second = OperatorCommand::SkillDecision {
        entry: "sk1".into(),
        approve: true,
        actor: "mallory".into(),
    };
    assert_eq!(first.operator_request(), second.operator_request());
}

// ── admission: actor / verb / target matrix ──

#[test]
fn only_the_permitted_triple_passes_varying_each_dimension() {
    let engine = Arc::new(TableEngine::default());
    let auth = authorizer(&engine);
    let pause_a = pause("spirit-a");
    let (action, target) = pause_a.operator_request().unwrap();
    engine.permit(&alice(), action, &target);

    assert!(is_permit(&auth.authorize(&alice(), &pause_a)));

    // Actor varies.
    for other in [
        bob(),
        human("https://other.example", "alice"),
        bearer(),
        rule(),
    ] {
        match auth.authorize(&other, &pause_a) {
            Admission::Deny {
                reason,
                action: a,
                target: t,
            } => {
                assert_eq!(reason, DenyReason::NoMatchingPermit);
                assert_eq!(
                    (a, t.key()),
                    (OperatorAction::SpiritPause, "spirit:spirit-a".into())
                );
            }
            other => panic!("{other:?}"),
        }
    }
    // Verb varies (same actor, same spirit).
    for command in [
        OperatorCommand::Resume {
            spirit_id: "spirit-a".into(),
        },
        OperatorCommand::Unload {
            spirit_id: "spirit-a".into(),
        },
        OperatorCommand::Start {
            spirit_id: "spirit-a".into(),
        },
        upgrade_for("spirit-a"),
    ] {
        assert!(
            matches!(auth.authorize(&alice(), &command), Admission::Deny { .. }),
            "{command:?}"
        );
    }
    // Target varies (same actor, same verb).
    for id in ["spirit-b", "spirit-", "spirit-a2", "spirit.a"] {
        assert!(
            matches!(auth.authorize(&alice(), &pause(id)), Admission::Deny { .. }),
            "{id}"
        );
    }
    // The pick on the same id is its own verb; the halt on the same spirit its own target.
    let halt = OperatorCommand::ResolveHalt {
        spirit_id: "spirit-a".into(),
        halt_id: "h".into(),
        resolution: "resume".into(),
        rationale: None,
    };
    assert!(matches!(
        auth.authorize(&alice(), &halt),
        Admission::Deny { .. }
    ));
}

fn upgrade_for(id: &str) -> OperatorCommand {
    match upgrade(false) {
        OperatorCommand::Upgrade {
            target_manifest,
            policy,
            attestation,
            vetter_keyring,
            from_version,
            candidates,
            create_plan,
            ..
        } => OperatorCommand::Upgrade {
            spirit_id: id.into(),
            target_manifest,
            policy,
            attestation,
            vetter_keyring,
            from_version,
            candidates,
            create_plan,
        },
        other => other,
    }
}

#[test]
fn host_singletons_are_not_interchangeable() {
    let engine = Arc::new(TableEngine::default());
    let auth = authorizer(&engine);
    engine.permit(
        &alice(),
        OperatorAction::AuditRotate,
        &OperatorTarget::Host(HostResource::Audit),
    );
    assert!(is_permit(
        &auth.authorize(&alice(), &OperatorCommand::AuditRotate)
    ));
    assert!(matches!(
        auth.authorize(
            &alice(),
            &OperatorCommand::ImportRevocations { crl: vec![] }
        ),
        Admission::Deny { .. }
    ));
    assert!(matches!(
        auth.authorize(
            &alice(),
            &OperatorCommand::AdmitGovernanceSchema {
                schema: serde_json::json!({})
            }
        ),
        Admission::Deny { .. }
    ));
}

#[test]
fn unavailable_policy_is_unavailable_not_deny_or_permit() {
    let engine = Arc::new(TableEngine::default());
    *engine.outcome_override.lock().unwrap() = Some(PolicyOutcome::Unavailable);
    let auth = authorizer(&engine);
    assert_eq!(
        auth.authorize(&alice(), &pause("s1")),
        Admission::Unavailable
    );
    assert_eq!(
        auth.authorize_action(
            &alice(),
            OperatorAction::CollectiveErase,
            OperatorTarget::collective("t", "p", "n", "k").unwrap()
        ),
        Admission::Unavailable
    );
}

// ── human-only actions ──

#[test]
fn human_only_actions_are_exactly_approve_and_budget_raise_override() {
    assert_eq!(
        HUMAN_ONLY_ACTIONS,
        [
            OperatorAction::Approve,
            OperatorAction::CollectiveDigestRead,
            OperatorAction::BudgetRaise,
            OperatorAction::BudgetOverride
        ]
    );
}

fn human_only_target(action: OperatorAction) -> OperatorTarget {
    match action {
        OperatorAction::Approve => OperatorTarget::approval("ap-1").unwrap(),
        OperatorAction::CollectiveDigestRead => OperatorTarget::peer("host-a").unwrap(),
        _ => OperatorTarget::budget("s1").unwrap(),
    }
}

#[test]
fn single_bearer_and_policy_rule_are_denied_human_only_actions_under_an_explicit_permit() {
    let engine = Arc::new(TableEngine::default());
    let auth = authorizer(&engine);
    for action in HUMAN_ONLY_ACTIONS {
        let target = human_only_target(action);
        for actor in [bearer(), rule()] {
            // An explicit permit for exactly this actor/action/target, plus a blanket override.
            engine.permit(&actor, action, &target);
            *engine.outcome_override.lock().unwrap() = Some(PolicyOutcome::Permit);
            let before = engine.calls();
            match auth.authorize_action(&actor, action, target.clone()) {
                Admission::Deny {
                    reason,
                    action: a,
                    target: t,
                } => {
                    assert_eq!(
                        reason,
                        DenyReason::HumanOnlyAction {
                            actor: actor.kind()
                        },
                        "{action:?}"
                    );
                    assert_eq!(reason.code(), "operator_human_only");
                    assert_eq!((a, t), (action, target.clone()));
                }
                other => panic!("{action:?} {:?}: {other:?}", actor.kind()),
            }
            assert_eq!(
                engine.calls(),
                before,
                "eligibility is decided before policy"
            );
            *engine.outcome_override.lock().unwrap() = None;
        }
        // A human with the same explicit permit passes; without it, denied by policy.
        assert!(matches!(
            auth.authorize_action(&alice(), action, target.clone()),
            Admission::Deny {
                reason: DenyReason::NoMatchingPermit,
                ..
            }
        ));
        engine.permit(&alice(), action, &target);
        assert!(is_permit(&auth.authorize_action(&alice(), action, target)));
    }
}

#[test]
fn non_human_only_actions_stay_open_to_the_bearer_under_their_own_permit() {
    let engine = Arc::new(TableEngine::default());
    let auth = authorizer(&engine);
    let (action, target) = pause("s1").operator_request().unwrap();
    engine.permit(&bearer(), action, &target);
    assert_eq!(bearer().kind(), OperatorActorKind::SingleBearer);
    assert!(is_permit(&auth.authorize(&bearer(), &pause("s1"))));
}

// ── correlation and side-effect freedom ──

#[test]
fn permits_carry_distinct_correlations_and_a_deny_consumes_none() {
    let engine = Arc::new(TableEngine::default());
    let auth = authorizer(&engine);
    let (action, target) = pause("s1").operator_request().unwrap();
    engine.permit(&alice(), action, &target);
    let correlation = |a: Admission| match a {
        Admission::Permit { correlation, .. } => correlation,
        other => panic!("{other:?}"),
    };
    let first = correlation(auth.authorize(&alice(), &pause("s1")));
    let _ = auth.authorize(&bob(), &pause("s1"));
    let second = correlation(auth.authorize(&alice(), &pause("s1")));
    assert_ne!(first, second);
    assert!(first.starts_with("boot1-") && second.starts_with("boot1-"));
    assert!(OperatorAuthorizer::new(engine.clone(), "bad/prefix").is_err());
}

// ── actor-scoped replay ──

fn permit_for(
    auth: &OperatorAuthorizer,
    engine: &TableEngine,
    who: &OperatorPrincipal,
    command: &OperatorCommand,
) -> Admission {
    let (action, target) = command.operator_request().unwrap();
    engine.permit(who, action, &target);
    auth.authorize(who, command)
}

fn ask(id: &str) -> OperatorCommand {
    OperatorCommand::Ask {
        spirit_id: id.into(),
        text: "hi".into(),
        idempotency_key: Some("k1".into()),
        assertion: None,
    }
}

#[test]
fn same_actor_replay_references_the_original_and_cross_actor_never_shares() {
    let engine = Arc::new(TableEngine::default());
    let auth = authorizer(&engine);
    let index: ReplayIndex<String> = ReplayIndex::new();
    let command = ask("s1");

    let alice_permit = permit_for(&auth, &engine, &alice(), &command);
    assert_eq!(
        index.lookup(&alice_permit, &alice(), "k1"),
        ReplayLookup::Fresh
    );
    assert_eq!(
        index.record(&alice_permit, &alice(), "k1", "task-A".into()),
        ReplayLookup::Fresh
    );
    // Retry: re-authorized (a new Permit), same actor -> original result.
    let retry = auth.authorize(&alice(), &command);
    assert_eq!(
        index.lookup(&retry, &alice(), "k1"),
        ReplayLookup::Original("task-A".into())
    );
    // A second record is not a second effect: the original still wins.
    assert_eq!(
        index.record(&retry, &alice(), "k1", "task-B".into()),
        ReplayLookup::Original("task-A".into())
    );

    // Another actor with the same key and same target never sees alice's receipt.
    let bob_permit = permit_for(&auth, &engine, &bob(), &command);
    assert_eq!(index.lookup(&bob_permit, &bob(), "k1"), ReplayLookup::Fresh);
    assert_eq!(
        index.record(&bob_permit, &bob(), "k1", "task-C".into()),
        ReplayLookup::Fresh
    );
    assert_eq!(
        index.lookup(&bob_permit, &bob(), "k1"),
        ReplayLookup::Original("task-C".into())
    );
    // The shared bearer is its own actor too.
    let bearer_permit = permit_for(&auth, &engine, &bearer(), &command);
    assert_eq!(
        index.lookup(&bearer_permit, &bearer(), "k1"),
        ReplayLookup::Fresh
    );
}

#[test]
fn replay_requires_a_fresh_permit_and_refuses_key_reuse_across_targets() {
    let engine = Arc::new(TableEngine::default());
    let auth = authorizer(&engine);
    let index: ReplayIndex<String> = ReplayIndex::new();
    let command = ask("s1");
    let permit = permit_for(&auth, &engine, &alice(), &command);
    index.record(&permit, &alice(), "k1", "task-A".into());

    // Denied retry (permit revoked / other target not permitted): no lookup is made.
    let denied = auth.authorize(&alice(), &ask("s2"));
    assert!(matches!(denied, Admission::Deny { .. }));
    assert_eq!(
        index.lookup(&denied, &alice(), "k1"),
        ReplayLookup::NotAdmitted
    );
    assert_eq!(
        index.lookup(&Admission::Unavailable, &alice(), "k1"),
        ReplayLookup::NotAdmitted
    );

    // Same actor, same key, another permitted target: refused, original untouched.
    let other = permit_for(&auth, &engine, &alice(), &ask("s2"));
    assert_eq!(index.lookup(&other, &alice(), "k1"), ReplayLookup::KeyReuse);
    assert_eq!(
        index.lookup(&permit, &alice(), "k1"),
        ReplayLookup::Original("task-A".into())
    );

    // A malformed key is refused, not stored.
    assert!(matches!(
        index.lookup(&permit, &alice(), "a/b"),
        ReplayLookup::InvalidKey(_)
    ));
}

#[test]
fn issuer_qualified_actors_with_one_subject_do_not_share_replays() {
    let engine = Arc::new(TableEngine::default());
    let auth = authorizer(&engine);
    let index: ReplayIndex<String> = ReplayIndex::new();
    let command = ask("s1");
    let one = human("https://one.example", "sam");
    let two = human("https://two.example", "sam");
    let p1 = permit_for(&auth, &engine, &one, &command);
    let p2 = permit_for(&auth, &engine, &two, &command);
    index.record(&p1, &one, "k1", "task-1".into());
    assert_eq!(index.lookup(&p2, &two, "k1"), ReplayLookup::Fresh);
}

/// B1 — the collective digest read serializes on its named Spirit's command lock, so an unload
/// or reload cannot interleave between the liveness check and the attestation.
///
/// **Plant (one site):** `crates/maos-control/src/lib.rs`, `spirit_key`, the
/// `Self::CollectiveDigestRead { spirit: spirit_id, .. } => Some(spirit_id)` arm moved back to
/// `None`.
#[test]
fn collective_digest_read_serializes_on_its_spirit() {
    let command = OperatorCommand::CollectiveDigestRead {
        target: "host-a".into(),
        spirit: "s1".into(),
    };
    assert_eq!(command.spirit_key(), Some("s1"));
}
