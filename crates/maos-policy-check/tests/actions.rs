//! The operator schema lists every action and resource kind the Host can produce. This holds
//! the lists to `maos-control`'s enums: a new `OperatorAction` variant stops this file from
//! compiling until it is given a key here and in `schema::ACTION_KEYS`.

use maos_control::{HostResource, OperatorAction as A, OperatorTarget};
use maos_policy_check::schema::{ACTION_KEYS, RESOURCE_KINDS};

/// No wildcard arm: the compiler is the drift check for the variant list.
fn key_of(action: A) -> &'static str {
    match action {
        A::SpiritStart => "spirit.start",
        A::SpiritPause => "spirit.pause",
        A::SpiritResume => "spirit.resume",
        A::SpiritUnload => "spirit.unload",
        A::SpiritQuarantineRelease => "spirit.quarantine_release",
        A::SpiritPosture => "spirit.posture",
        A::SpiritUpgrade => "spirit.upgrade",
        A::SpiritUpgradePlan => "spirit.upgrade_plan",
        A::SpiritHotSwapPrecheck => "spirit.hot_swap_precheck",
        A::SpiritUninstall => "spirit.uninstall",
        A::SpiritLoad => "spirit.load",
        A::HaltResolve => "halt.resolve",
        A::OrchestratorEnqueue => "orchestrator.enqueue",
        A::OrchestratorRecall => "orchestrator.recall",
        A::OptionPick => "butler.option_pick",
        A::TaskAsk => "task.ask",
        A::TokenRevoke => "token.revoke",
        A::RevocationsImport => "revocations.import",
        A::MemoryForget => "memory.forget",
        A::LegalHoldRelease => "legal_hold.release",
        A::CollectiveErase => "collective.erase",
        A::AuditRotate => "audit.rotate",
        A::AuditExportEvidence => "audit.export_evidence",
        A::SkillApprove => "skill.approve",
        A::SkillReject => "skill.reject",
        A::GovernanceSchemaAdmit => "governance_schema.admit",
        A::RepinApprove => "repin.approve",
        A::RepinReject => "repin.reject",
        A::A2aSend => "a2a.send",
        A::CollectiveDigestRead => "collective.digest_read",
        A::Approve => "approval.approve",
        A::ApprovalDeny => "approval.deny",
        A::BudgetRaise => "budget.raise",
        A::BudgetOverride => "budget.override",
    }
}

const ALL: [A; 34] = [
    A::SpiritStart,
    A::SpiritPause,
    A::SpiritResume,
    A::SpiritUnload,
    A::SpiritQuarantineRelease,
    A::SpiritPosture,
    A::SpiritUpgrade,
    A::SpiritUpgradePlan,
    A::SpiritHotSwapPrecheck,
    A::SpiritUninstall,
    A::SpiritLoad,
    A::HaltResolve,
    A::OrchestratorEnqueue,
    A::OrchestratorRecall,
    A::OptionPick,
    A::TaskAsk,
    A::TokenRevoke,
    A::RevocationsImport,
    A::MemoryForget,
    A::LegalHoldRelease,
    A::CollectiveErase,
    A::AuditRotate,
    A::AuditExportEvidence,
    A::SkillApprove,
    A::SkillReject,
    A::GovernanceSchemaAdmit,
    A::RepinApprove,
    A::RepinReject,
    A::A2aSend,
    A::CollectiveDigestRead,
    A::Approve,
    A::ApprovalDeny,
    A::BudgetRaise,
    A::BudgetOverride,
];

#[test]
fn the_schema_lists_exactly_the_actions_the_host_produces() {
    let mut from_enum: Vec<&str> = ALL.iter().map(|action| action.key()).collect();
    for action in ALL {
        assert_eq!(action.key(), key_of(action));
    }
    from_enum.sort_unstable();
    let mut from_schema = ACTION_KEYS.to_vec();
    from_schema.sort_unstable();
    assert_eq!(from_enum, from_schema);
}

#[test]
fn the_schema_lists_exactly_the_resource_kinds_the_host_produces() {
    let targets = [
        OperatorTarget::spirit("s").expect("spirit"),
        OperatorTarget::halt("s", "h").expect("halt"),
        OperatorTarget::token("t").expect("token"),
        OperatorTarget::peer("p").expect("peer"),
        OperatorTarget::skill("e").expect("skill"),
        OperatorTarget::manifest("/m/spirit.toml").expect("manifest"),
        OperatorTarget::memory("m").expect("memory"),
        OperatorTarget::legal_hold("l").expect("legal hold"),
        OperatorTarget::collective("t", "p", "n", "k").expect("collective"),
        OperatorTarget::approval("a").expect("approval"),
        OperatorTarget::budget("s").expect("budget"),
        OperatorTarget::Host(HostResource::Audit),
    ];
    let mut kinds: Vec<&str> = targets.iter().map(OperatorTarget::kind).collect();
    kinds.sort_unstable();
    let mut listed = RESOURCE_KINDS.to_vec();
    listed.sort_unstable();
    assert_eq!(kinds, listed);
}
