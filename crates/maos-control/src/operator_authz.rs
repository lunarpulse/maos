//! Operator action/target canonicalisation and the door's admission API (Story 24.1, S2).
//!
//! Three things live here and nothing else:
//!
//! 1. [`OperatorAction`] / [`OperatorTarget`] — the canonical policy vocabulary, and
//!    [`OperatorCommand::operator_request`], the EXHAUSTIVE (no wildcard arm) mapping from every
//!    command to it. The mapping is a pure function of the command's fields: it performs no
//!    store, registry, Butler or lane lookup, so a malformed or nested id is refused before any
//!    state-bearing probe (D-24-1-04 A) and the same value feeds policy and execution.
//! 2. [`OperatorAuthorizer::authorize`] — the side-effect-free admission API: eligibility (the
//!    human-only action set), then the injected policy engine. It returns a typed
//!    [`Admission`]; the door, not this module, writes the durable decision journal and submits.
//! 3. [`ReplayIndex`] — actor-scoped task idempotency (D-24-1-07 A): the same actor replaying a
//!    key sees the original result, another actor never does, and a replay can only be asked
//!    about by a caller holding a fresh `Permit` (every retry re-authorizes).
//!
//! Components are encoded with percent-escapes for every byte outside `[A-Za-z0-9._-]` and
//! multi-component ids are written `(a,b)`; `%`, `(`, `)`, `,` and `:` are therefore always
//! escaped inside a component, so no two distinct targets share one resource key.

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use maos_domain::ports::{OperatorActorKind, OperatorPrincipal};

use crate::OperatorCommand;

const MAX_ID_BYTES: usize = 128;
const MAX_FREE_BYTES: usize = 256;
const MAX_PATH_BYTES: usize = 4096;

/// Why a target (or key) could not be derived. Carries the component NAME, never its value:
/// the refusal must not echo caller text into logs or journals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetError {
    pub component: &'static str,
    pub fault: TargetFault,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetFault {
    Empty,
    TooLong,
    /// Outside the identifier grammar `[A-Za-z0-9._-]` (this is what refuses a nested id such as
    /// `a/b` or `a:b`).
    BadCharacter,
    /// A control character in a free-text component.
    ControlCharacter,
    /// `.` / `..` made only of dots.
    DotSegment,
    /// A manifest path that is not absolute, or has an empty, `.` or `..` segment.
    NotCanonicalPath,
    /// A principal with leading or trailing whitespace. The release handler acts on the trimmed
    /// spelling, so a policy decision made on the untrimmed one would govern a different
    /// resource than the one released: such a spelling is refused, never normalized.
    SurroundingWhitespace,
    /// The action does not govern this kind of target.
    ActionTargetMismatch,
}

impl fmt::Display for TargetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "operator target component `{}`: {:?}",
            self.component, self.fault
        )
    }
}

impl std::error::Error for TargetError {}

/// One validated, not-yet-encoded target component. Only the validating constructors below can
/// make one, so a target that exists is a target that passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component(String);

impl Component {
    fn id(component: &'static str, raw: &str) -> Result<Self, TargetError> {
        let fail = |fault| Err(TargetError { component, fault });
        if raw.is_empty() {
            return fail(TargetFault::Empty);
        }
        if raw.len() > MAX_ID_BYTES {
            return fail(TargetFault::TooLong);
        }
        if !raw
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        {
            return fail(TargetFault::BadCharacter);
        }
        if raw.bytes().all(|byte| byte == b'.') {
            return fail(TargetFault::DotSegment);
        }
        Ok(Self(raw.to_owned()))
    }

    /// Free text that is still bounded and printable: an email-shaped principal, a tenant, a
    /// namespace. Encoding makes any content delimiter-safe; control characters stay refused.
    fn free(component: &'static str, raw: &str) -> Result<Self, TargetError> {
        let fail = |fault| Err(TargetError { component, fault });
        if raw.trim().is_empty() {
            return fail(TargetFault::Empty);
        }
        if raw.len() > MAX_FREE_BYTES {
            return fail(TargetFault::TooLong);
        }
        if raw.chars().any(char::is_control) {
            return fail(TargetFault::ControlCharacter);
        }
        Ok(Self(raw.to_owned()))
    }

    fn path(component: &'static str, raw: &str) -> Result<Self, TargetError> {
        let fail = |fault| Err(TargetError { component, fault });
        if raw.is_empty() {
            return fail(TargetFault::Empty);
        }
        if raw.len() > MAX_PATH_BYTES {
            return fail(TargetFault::TooLong);
        }
        if raw.chars().any(char::is_control) {
            return fail(TargetFault::ControlCharacter);
        }
        let Some(rest) = raw.strip_prefix('/') else {
            return fail(TargetFault::NotCanonicalPath);
        };
        if rest
            .split('/')
            .any(|segment| matches!(segment, "" | "." | ".."))
        {
            return fail(TargetFault::NotCanonicalPath);
        }
        Ok(Self(raw.to_owned()))
    }

    fn encoded(&self) -> String {
        let mut out = String::with_capacity(self.0.len());
        for byte in self.0.bytes() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-') {
                out.push(char::from(byte));
            } else {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
        out
    }
}

/// A host-wide singleton a command acts on. Each is its own resource: there is no `host:*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostResource {
    Audit,
    Revocations,
    GovernanceSchema,
}

impl HostResource {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Audit => "audit",
            Self::Revocations => "revocations",
            Self::GovernanceSchema => "governance_schema",
        }
    }
}

/// The typed resource of one operator request. Variants are public so policy tooling can match;
/// every component is a validated [`Component`], so none can be built from raw text here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OperatorTarget {
    Spirit {
        spirit_id: Component,
    },
    Halt {
        spirit_id: Component,
        halt_id: Component,
    },
    Token {
        token_id: Component,
    },
    Peer {
        peer: Component,
    },
    Skill {
        entry: Component,
    },
    Manifest {
        path: Component,
    },
    /// An erase of one principal's memory (`memory:principal`).
    Memory {
        principal: Component,
    },
    /// A legal hold on one principal (`legal_hold:principal`).
    LegalHold {
        principal: Component,
    },
    Collective {
        tenant: Component,
        pid: Component,
        namespace: Component,
        key: Component,
    },
    /// A pending approval (24.3).
    Approval {
        approval_id: Component,
    },
    /// A Spirit's budget (24.6).
    Budget {
        spirit_id: Component,
    },
    Host(HostResource),
}

impl OperatorTarget {
    /// # Errors
    /// [`TargetError`] for an id outside `[A-Za-z0-9._-]{1,128}`.
    pub fn spirit(spirit_id: &str) -> Result<Self, TargetError> {
        Ok(Self::Spirit {
            spirit_id: Component::id("spirit_id", spirit_id)?,
        })
    }

    /// # Errors
    /// [`TargetError`] for either id outside `[A-Za-z0-9._-]{1,128}`.
    pub fn halt(spirit_id: &str, halt_id: &str) -> Result<Self, TargetError> {
        Ok(Self::Halt {
            spirit_id: Component::id("spirit_id", spirit_id)?,
            halt_id: Component::id("halt_id", halt_id)?,
        })
    }

    /// # Errors
    /// [`TargetError`] for an id outside `[A-Za-z0-9._-]{1,128}`.
    pub fn token(token_id: &str) -> Result<Self, TargetError> {
        Ok(Self::Token {
            token_id: Component::id("token_id", token_id)?,
        })
    }

    /// # Errors
    /// [`TargetError`] for an id outside `[A-Za-z0-9._-]{1,128}`.
    pub fn peer(peer: &str) -> Result<Self, TargetError> {
        Ok(Self::Peer {
            peer: Component::id("peer", peer)?,
        })
    }

    /// # Errors
    /// [`TargetError`] for an id outside `[A-Za-z0-9._-]{1,128}`.
    pub fn skill(entry: &str) -> Result<Self, TargetError> {
        Ok(Self::Skill {
            entry: Component::id("entry", entry)?,
        })
    }

    /// # Errors
    /// [`TargetError`] for a path that is not absolute and canonical.
    pub fn manifest(path: &str) -> Result<Self, TargetError> {
        Ok(Self::Manifest {
            path: Component::path("manifest", path)?,
        })
    }

    /// # Errors
    /// [`TargetError`] for an empty, oversize or control-bearing principal.
    pub fn memory(principal: &str) -> Result<Self, TargetError> {
        Ok(Self::Memory {
            principal: Component::free("principal", principal)?,
        })
    }

    /// # Errors
    /// [`TargetError`] for an empty, oversize or control-bearing principal, or one with leading
    /// or trailing whitespace (the release acts on exactly the authorized spelling).
    pub fn legal_hold(principal: &str) -> Result<Self, TargetError> {
        if principal.trim().is_empty() {
            return Err(TargetError {
                component: "principal",
                fault: TargetFault::Empty,
            });
        }
        if principal.trim() != principal {
            return Err(TargetError {
                component: "principal",
                fault: TargetFault::SurroundingWhitespace,
            });
        }
        Ok(Self::LegalHold {
            principal: Component::free("principal", principal)?,
        })
    }

    /// # Errors
    /// [`TargetError`] for any empty, oversize or control-bearing component.
    pub fn collective(
        tenant: &str,
        pid: &str,
        namespace: &str,
        key: &str,
    ) -> Result<Self, TargetError> {
        Ok(Self::Collective {
            tenant: Component::free("tenant", tenant)?,
            pid: Component::free("pid", pid)?,
            namespace: Component::free("namespace", namespace)?,
            key: Component::free("key", key)?,
        })
    }

    /// # Errors
    /// [`TargetError`] for an id outside `[A-Za-z0-9._-]{1,128}`.
    pub fn approval(approval_id: &str) -> Result<Self, TargetError> {
        Ok(Self::Approval {
            approval_id: Component::id("approval_id", approval_id)?,
        })
    }

    /// # Errors
    /// [`TargetError`] for an id outside `[A-Za-z0-9._-]{1,128}`.
    pub fn budget(spirit_id: &str) -> Result<Self, TargetError> {
        Ok(Self::Budget {
            spirit_id: Component::id("spirit_id", spirit_id)?,
        })
    }

    /// Target kind, `[a-z_]+`, never containing `:`.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Spirit { .. } => "spirit",
            Self::Halt { .. } => "halt",
            Self::Token { .. } => "token",
            Self::Peer { .. } => "peer",
            Self::Skill { .. } => "skill",
            Self::Manifest { .. } => "manifest",
            Self::Memory { .. } => "memory",
            Self::LegalHold { .. } => "legal_hold",
            Self::Collective { .. } => "collective",
            Self::Approval { .. } => "approval",
            Self::Budget { .. } => "budget",
            Self::Host(_) => "host",
        }
    }

    /// The encoded id within the kind: `a` for one component, `(a,b,..)` for several.
    #[must_use]
    pub fn id(&self) -> String {
        match self {
            Self::Spirit { spirit_id: a }
            | Self::Token { token_id: a }
            | Self::Peer { peer: a }
            | Self::Skill { entry: a }
            | Self::Manifest { path: a }
            | Self::Memory { principal: a }
            | Self::LegalHold { principal: a }
            | Self::Approval { approval_id: a }
            | Self::Budget { spirit_id: a } => a.encoded(),
            Self::Halt { spirit_id, halt_id } => tuple(&[spirit_id, halt_id]),
            Self::Collective {
                tenant,
                pid,
                namespace,
                key,
            } => tuple(&[tenant, pid, namespace, key]),
            Self::Host(resource) => resource.as_str().to_owned(),
        }
    }

    /// `kind:id`, the canonical resource key policy is written against.
    #[must_use]
    pub fn key(&self) -> String {
        format!("{}:{}", self.kind(), self.id())
    }

    /// What an action must see to govern this target: the kind, plus the singleton for a host
    /// resource (an audit rotation never governs the revocation import).
    fn shape(&self) -> String {
        match self {
            Self::Host(resource) => format!("host:{}", resource.as_str()),
            Self::Spirit { .. }
            | Self::Halt { .. }
            | Self::Token { .. }
            | Self::Peer { .. }
            | Self::Skill { .. }
            | Self::Manifest { .. }
            | Self::Memory { .. }
            | Self::LegalHold { .. }
            | Self::Collective { .. }
            | Self::Approval { .. }
            | Self::Budget { .. } => self.kind().to_owned(),
        }
    }
}

fn tuple(parts: &[&Component]) -> String {
    let encoded: Vec<String> = parts.iter().map(|part| part.encoded()).collect();
    format!("({})", encoded.join(","))
}

/// The canonical verb of one operator request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperatorAction {
    SpiritStart,
    SpiritPause,
    SpiritResume,
    SpiritUnload,
    SpiritQuarantineRelease,
    SpiritPosture,
    SpiritUpgrade,
    SpiritUpgradePlan,
    SpiritHotSwapPrecheck,
    SpiritUninstall,
    SpiritLoad,
    HaltResolve,
    OrchestratorEnqueue,
    OrchestratorRecall,
    OptionPick,
    TaskAsk,
    TokenRevoke,
    RevocationsImport,
    MemoryForget,
    LegalHoldRelease,
    CollectiveErase,
    AuditRotate,
    SkillApprove,
    SkillReject,
    GovernanceSchemaAdmit,
    RepinApprove,
    RepinReject,
    A2aSend,
    /// 24.5 — a governed collective digest read for a named admitted Spirit on the operator's
    /// behalf. Human-only: the delegated operator identity must be a verified person.
    CollectiveDigestRead,
    /// 24.3 — a human's approval decision. Human-only.
    Approve,
    /// 24.3 — a denial of a pending approval. Not human-only: a denial grants nothing.
    ApprovalDeny,
    /// 24.6 — raise a budget. Human-only.
    BudgetRaise,
    /// 24.6 — override a budget. Human-only.
    BudgetOverride,
    /// 36.3 — export an evidence bundle: the Host forces a checkpoint and writes a file tree or
    /// archive of the log's rows, salts and receipts. Not human-only (the operator's shared
    /// credential runs `maosctl`), but sensitive: the bundle holds the payloads of unscrubbed rows.
    AuditExportEvidence,
}

/// Actions only an [`OperatorActorKind::HumanSso`] actor may take, even under an explicit
/// policy permit: a shared credential cannot name the deciding person (D-24-1-02 A).
pub const HUMAN_ONLY_ACTIONS: [OperatorAction; 4] = [
    OperatorAction::Approve,
    OperatorAction::CollectiveDigestRead,
    OperatorAction::BudgetRaise,
    OperatorAction::BudgetOverride,
];

impl OperatorAction {
    /// Stable policy key and the shape of target this action governs.
    const fn parts(self) -> (&'static str, &'static str) {
        match self {
            Self::SpiritStart => ("spirit.start", "spirit"),
            Self::SpiritPause => ("spirit.pause", "spirit"),
            Self::SpiritResume => ("spirit.resume", "spirit"),
            Self::SpiritUnload => ("spirit.unload", "spirit"),
            Self::SpiritQuarantineRelease => ("spirit.quarantine_release", "spirit"),
            Self::SpiritPosture => ("spirit.posture", "spirit"),
            Self::SpiritUpgrade => ("spirit.upgrade", "spirit"),
            Self::SpiritUpgradePlan => ("spirit.upgrade_plan", "spirit"),
            Self::SpiritHotSwapPrecheck => ("spirit.hot_swap_precheck", "spirit"),
            Self::SpiritUninstall => ("spirit.uninstall", "spirit"),
            Self::SpiritLoad => ("spirit.load", "manifest"),
            Self::HaltResolve => ("halt.resolve", "halt"),
            Self::OrchestratorEnqueue => ("orchestrator.enqueue", "spirit"),
            Self::OrchestratorRecall => ("orchestrator.recall", "spirit"),
            Self::OptionPick => ("butler.option_pick", "spirit"),
            Self::TaskAsk => ("task.ask", "spirit"),
            Self::TokenRevoke => ("token.revoke", "token"),
            Self::RevocationsImport => ("revocations.import", "host:revocations"),
            Self::MemoryForget => ("memory.forget", "memory"),
            Self::LegalHoldRelease => ("legal_hold.release", "legal_hold"),
            Self::CollectiveErase => ("collective.erase", "collective"),
            Self::AuditRotate => ("audit.rotate", "host:audit"),
            Self::SkillApprove => ("skill.approve", "skill"),
            Self::SkillReject => ("skill.reject", "skill"),
            Self::GovernanceSchemaAdmit => ("governance_schema.admit", "host:governance_schema"),
            Self::RepinApprove => ("repin.approve", "peer"),
            Self::RepinReject => ("repin.reject", "peer"),
            Self::A2aSend => ("a2a.send", "peer"),
            Self::CollectiveDigestRead => ("collective.digest_read", "peer"),
            Self::Approve => ("approval.approve", "approval"),
            Self::ApprovalDeny => ("approval.deny", "approval"),
            Self::BudgetRaise => ("budget.raise", "budget"),
            Self::BudgetOverride => ("budget.override", "budget"),
            Self::AuditExportEvidence => ("audit.export_evidence", "host:audit"),
        }
    }

    /// The stable policy key, e.g. `spirit.pause`.
    #[must_use]
    pub const fn key(self) -> &'static str {
        self.parts().0
    }

    /// Whether this action is in [`HUMAN_ONLY_ACTIONS`].
    #[must_use]
    pub fn human_only(self) -> bool {
        HUMAN_ONLY_ACTIONS.contains(&self)
    }

    /// Actor eligibility, independent of any policy permit.
    #[must_use]
    pub fn eligible(self, actor: OperatorActorKind) -> bool {
        !self.human_only() || actor == OperatorActorKind::HumanSso
    }

    /// Whether `target` is the kind of resource this action governs.
    #[must_use]
    pub fn accepts(self, target: &OperatorTarget) -> bool {
        self.parts().1 == target.shape()
    }
}

impl OperatorCommand {
    /// The canonical `(action, target)` this command asks for, derived from the command's own
    /// fields with NO state lookup, so the policy decision and the execution that follows are
    /// about the same value and a malformed target is refused before any probe.
    ///
    /// The match has no wildcard arm: adding an [`OperatorCommand`] variant fails to compile
    /// here until it is given an action and a target. Caller-supplied `actor` fields on
    /// `SkillDecision`/`RepinDecision` are NOT consulted: the authenticated principal is the
    /// only actor.
    ///
    /// # Errors
    /// [`TargetError`] for an id or path component outside its grammar.
    pub fn operator_request(&self) -> Result<(OperatorAction, OperatorTarget), TargetError> {
        let spirit = |action, spirit_id: &str| Ok((action, OperatorTarget::spirit(spirit_id)?));
        match self {
            Self::Start { spirit_id } => spirit(OperatorAction::SpiritStart, spirit_id),
            Self::Pause { spirit_id } => spirit(OperatorAction::SpiritPause, spirit_id),
            Self::Resume { spirit_id } => spirit(OperatorAction::SpiritResume, spirit_id),
            Self::Unload { spirit_id } => spirit(OperatorAction::SpiritUnload, spirit_id),
            Self::QuarantineRelease { spirit_id } => {
                spirit(OperatorAction::SpiritQuarantineRelease, spirit_id)
            }
            Self::Posture { spirit_id, .. } => spirit(OperatorAction::SpiritPosture, spirit_id),
            Self::Upgrade {
                spirit_id,
                create_plan,
                ..
            } => {
                let action = if *create_plan {
                    OperatorAction::SpiritUpgradePlan
                } else {
                    OperatorAction::SpiritUpgrade
                };
                spirit(action, spirit_id)
            }
            Self::HotSwapPrecheck { spirit_id, .. } => {
                spirit(OperatorAction::SpiritHotSwapPrecheck, spirit_id)
            }
            Self::Uninstall { spirit_id } => spirit(OperatorAction::SpiritUninstall, spirit_id),
            Self::ResolveHalt {
                spirit_id, halt_id, ..
            } => Ok((
                OperatorAction::HaltResolve,
                OperatorTarget::halt(spirit_id, halt_id)?,
            )),
            Self::OrchestratorEnqueue { spirit_id, .. } => {
                spirit(OperatorAction::OrchestratorEnqueue, spirit_id)
            }
            Self::OrchestratorRecall { spirit_id } => {
                spirit(OperatorAction::OrchestratorRecall, spirit_id)
            }
            Self::OptionPick { spirit_id, .. } => spirit(OperatorAction::OptionPick, spirit_id),
            Self::Ask { spirit_id, .. } => spirit(OperatorAction::TaskAsk, spirit_id),
            Self::RevokeToken { token_id } => Ok((
                OperatorAction::TokenRevoke,
                OperatorTarget::token(token_id)?,
            )),
            Self::ImportRevocations { .. } => Ok((
                OperatorAction::RevocationsImport,
                OperatorTarget::Host(HostResource::Revocations),
            )),
            Self::ForgetMemory { principal, .. } => Ok((
                OperatorAction::MemoryForget,
                OperatorTarget::memory(principal)?,
            )),
            Self::ReleaseLegalHold { principal } => Ok((
                OperatorAction::LegalHoldRelease,
                OperatorTarget::legal_hold(principal)?,
            )),
            Self::AuditRotate => Ok((
                OperatorAction::AuditRotate,
                OperatorTarget::Host(HostResource::Audit),
            )),
            // A proof discloses one row of what an evidence export discloses whole, so it asks the same action.
            Self::AuditExportEvidence { .. } | Self::AuditInclusionProof { .. } => Ok((
                OperatorAction::AuditExportEvidence,
                OperatorTarget::Host(HostResource::Audit),
            )),
            Self::SkillDecision { entry, approve, .. } => {
                let action = if *approve {
                    OperatorAction::SkillApprove
                } else {
                    OperatorAction::SkillReject
                };
                Ok((action, OperatorTarget::skill(entry)?))
            }
            Self::AdmitGovernanceSchema { .. } => Ok((
                OperatorAction::GovernanceSchemaAdmit,
                OperatorTarget::Host(HostResource::GovernanceSchema),
            )),
            Self::Load { manifest } => Ok((
                OperatorAction::SpiritLoad,
                OperatorTarget::manifest(manifest)?,
            )),
            Self::RepinDecision { peer, approve, .. } => {
                let action = if *approve {
                    OperatorAction::RepinApprove
                } else {
                    OperatorAction::RepinReject
                };
                Ok((action, OperatorTarget::peer(peer)?))
            }
            Self::A2aSend { peer, .. } => {
                Ok((OperatorAction::A2aSend, OperatorTarget::peer(peer)?))
            }
            Self::ApprovalDecision {
                approval_id,
                approve,
                ..
            } => {
                let action = if *approve {
                    OperatorAction::Approve
                } else {
                    OperatorAction::ApprovalDeny
                };
                Ok((action, OperatorTarget::approval(approval_id)?))
            }
            Self::BudgetOverride { spirit_id, .. } => Ok((
                OperatorAction::BudgetOverride,
                OperatorTarget::budget(spirit_id)?,
            )),
            // The target is the REMOTE Host asked; the originating Spirit rides the command and
            // is checked against the live Spirits by the producer, not by policy.
            Self::CollectiveDigestRead { target, .. } => Ok((
                OperatorAction::CollectiveDigestRead,
                OperatorTarget::peer(target)?,
            )),
        }
    }
}

/// What the policy engine said. `Unavailable` is not a denial: no valid policy, or the engine
/// could not evaluate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyOutcome {
    Permit,
    Deny,
    Unavailable,
}

/// The injected policy engine. `maos-bin` adapts `maos_pdp::OperatorPolicy` to this with a
/// closure (this crate does not depend on the Cedar crate); any `Fn` of this shape is one.
pub trait OperatorPolicyEngine: Send + Sync + 'static {
    fn decide(
        &self,
        principal: &OperatorPrincipal,
        action: OperatorAction,
        target: &OperatorTarget,
    ) -> PolicyOutcome;
}

impl<F> OperatorPolicyEngine for F
where
    F: Fn(&OperatorPrincipal, OperatorAction, &OperatorTarget) -> PolicyOutcome
        + Send
        + Sync
        + 'static,
{
    fn decide(
        &self,
        principal: &OperatorPrincipal,
        action: OperatorAction,
        target: &OperatorTarget,
    ) -> PolicyOutcome {
        self(principal, action, target)
    }
}

/// Why an otherwise well-formed request was denied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DenyReason {
    /// No policy permit matched the (actor, action, target) triple (or a forbid did).
    NoMatchingPermit,
    /// A human-only action asked for by a non-human actor; a policy permit cannot override it.
    HumanOnlyAction { actor: OperatorActorKind },
}

impl DenyReason {
    /// Stable machine code for the journal and the 403 body.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::NoMatchingPermit => "operator_forbidden",
            Self::HumanOnlyAction { .. } => "operator_human_only",
        }
    }
}

/// The admission decision for one operator request. Producing one has no side effect: the door
/// writes the durable decision row before it submits (or answers 403/503).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Admission {
    /// Submit this request; `correlation` joins the decision row to the completion receipt.
    Permit {
        action: OperatorAction,
        target: OperatorTarget,
        correlation: String,
    },
    /// Journal this denial (typed 403), then answer; nothing is submitted.
    Deny {
        reason: DenyReason,
        action: OperatorAction,
        target: OperatorTarget,
    },
    /// No valid policy is provisioned or the engine failed: 503, nothing submitted.
    Unavailable,
    /// The target could not be derived or does not fit the action: 400, refused before any
    /// state-bearing probe, and there is no canonical target to journal.
    Malformed(TargetError),
}

/// Eligibility + policy admission. Holds no per-request state beyond a correlation counter.
pub struct OperatorAuthorizer {
    engine: Arc<dyn OperatorPolicyEngine>,
    correlation_prefix: String,
    next: AtomicU64,
}

impl OperatorAuthorizer {
    /// `correlation_prefix` (`[A-Za-z0-9._-]{1,128}`, e.g. a boot id) keeps correlations unique
    /// across daemon restarts; the counter keeps them unique within one.
    ///
    /// # Errors
    /// [`TargetError`] for a prefix outside the grammar.
    pub fn new(
        engine: Arc<dyn OperatorPolicyEngine>,
        correlation_prefix: &str,
    ) -> Result<Self, TargetError> {
        Component::id("correlation_prefix", correlation_prefix)?;
        Ok(Self {
            engine,
            correlation_prefix: correlation_prefix.to_owned(),
            next: AtomicU64::new(0),
        })
    }

    /// Authorize one command: derive its canonical request without state, then decide.
    #[must_use]
    pub fn authorize(&self, principal: &OperatorPrincipal, command: &OperatorCommand) -> Admission {
        match command.operator_request() {
            Ok((action, target)) => self.authorize_action(principal, action, target),
            Err(error) => Admission::Malformed(error),
        }
    }

    /// The same decision for a request that is not an [`OperatorCommand`] (the raw one-shot
    /// `legal-hold-release` / `collective-erase` arms). Order: action/target fit, actor
    /// eligibility, then policy — eligibility never reaches the engine.
    #[must_use]
    pub fn authorize_action(
        &self,
        principal: &OperatorPrincipal,
        action: OperatorAction,
        target: OperatorTarget,
    ) -> Admission {
        if !action.accepts(&target) {
            return Admission::Malformed(TargetError {
                component: "target",
                fault: TargetFault::ActionTargetMismatch,
            });
        }
        let actor = principal.kind();
        if !action.eligible(actor) {
            return Admission::Deny {
                reason: DenyReason::HumanOnlyAction { actor },
                action,
                target,
            };
        }
        match self.engine.decide(principal, action, &target) {
            PolicyOutcome::Permit => Admission::Permit {
                action,
                target,
                correlation: self.correlation(),
            },
            PolicyOutcome::Deny => Admission::Deny {
                reason: DenyReason::NoMatchingPermit,
                action,
                target,
            },
            PolicyOutcome::Unavailable => Admission::Unavailable,
        }
    }

    fn correlation(&self) -> String {
        let n = self.next.fetch_add(1, Ordering::Relaxed);
        format!("{}-{n:016x}", self.correlation_prefix)
    }
}

/// An idempotency key made unambiguous by its actor: the actor's tagged key length-prefixes the
/// pair, so no (actor, key) pair collides with another and two actors never share a slot.
#[must_use]
fn scoped_key(principal: &OperatorPrincipal, key: &str) -> Result<String, TargetError> {
    Component::id("idempotency_key", key)?;
    let actor = principal.key();
    Ok(format!("{}:{actor}/{key}", actor.len()))
}

/// What a replay lookup or record found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayLookup<T> {
    /// The caller held no `Permit`: no lookup was made (retries re-authorize first).
    NotAdmitted,
    /// The key itself is malformed.
    InvalidKey(TargetError),
    /// This actor has not used the key: run the command (after [`ReplayIndex::record`]).
    Fresh,
    /// This actor already ran this very (action, target) under the key: reference the original
    /// result, run nothing.
    Original(T),
    /// This actor used the key for a different action or target: refuse, never replay.
    KeyReuse,
}

struct ReplayEntry<T> {
    action: OperatorAction,
    target_key: String,
    result: T,
}

/// Actor-scoped task idempotency. A replay is answered only to a caller holding a fresh
/// [`Admission::Permit`] for the same action and target, and only from the same actor's own
/// entry; another actor presenting the same key sees `Fresh` and never another's receipt.
pub struct ReplayIndex<T> {
    entries: Mutex<HashMap<String, ReplayEntry<T>>>,
}

impl<T: Clone> ReplayIndex<T> {
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
        }
    }

    /// Look up `key` for `principal` under a fresh admission.
    #[must_use]
    pub fn lookup(
        &self,
        admission: &Admission,
        principal: &OperatorPrincipal,
        key: &str,
    ) -> ReplayLookup<T> {
        self.step(admission, principal, key, None)
    }

    /// Record `result` for `(principal, key)` unless the actor already has an entry. `Fresh`
    /// means it was stored; `Original`/`KeyReuse` mean an earlier entry won.
    pub fn record(
        &self,
        admission: &Admission,
        principal: &OperatorPrincipal,
        key: &str,
        result: T,
    ) -> ReplayLookup<T> {
        self.step(admission, principal, key, Some(result))
    }

    fn step(
        &self,
        admission: &Admission,
        principal: &OperatorPrincipal,
        key: &str,
        insert: Option<T>,
    ) -> ReplayLookup<T> {
        let Admission::Permit { action, target, .. } = admission else {
            return ReplayLookup::NotAdmitted;
        };
        let scoped = match scoped_key(principal, key) {
            Ok(scoped) => scoped,
            Err(error) => return ReplayLookup::InvalidKey(error),
        };
        let target_key = target.key();
        let Ok(mut entries) = self.entries.lock() else {
            return ReplayLookup::NotAdmitted;
        };
        if let Some(entry) = entries.get(&scoped) {
            return if entry.action == *action && entry.target_key == target_key {
                ReplayLookup::Original(entry.result.clone())
            } else {
                ReplayLookup::KeyReuse
            };
        }
        if let Some(result) = insert {
            entries.insert(
                scoped,
                ReplayEntry {
                    action: *action,
                    target_key,
                    result,
                },
            );
        }
        ReplayLookup::Fresh
    }
}

impl<T: Clone> Default for ReplayIndex<T> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
impl OperatorAction {
    /// Every action, in declaration order. `ordinal` is an exhaustive match, so adding a
    /// variant fails to compile until it is numbered, and `ALL` is then checked against it.
    pub(crate) const ALL: [Self; 34] = [
        Self::SpiritStart,
        Self::SpiritPause,
        Self::SpiritResume,
        Self::SpiritUnload,
        Self::SpiritQuarantineRelease,
        Self::SpiritPosture,
        Self::SpiritUpgrade,
        Self::SpiritUpgradePlan,
        Self::SpiritHotSwapPrecheck,
        Self::SpiritUninstall,
        Self::SpiritLoad,
        Self::HaltResolve,
        Self::OrchestratorEnqueue,
        Self::OrchestratorRecall,
        Self::OptionPick,
        Self::TaskAsk,
        Self::TokenRevoke,
        Self::RevocationsImport,
        Self::MemoryForget,
        Self::LegalHoldRelease,
        Self::CollectiveErase,
        Self::AuditRotate,
        Self::SkillApprove,
        Self::SkillReject,
        Self::GovernanceSchemaAdmit,
        Self::RepinApprove,
        Self::RepinReject,
        Self::A2aSend,
        Self::CollectiveDigestRead,
        Self::Approve,
        Self::ApprovalDeny,
        Self::BudgetRaise,
        Self::BudgetOverride,
        Self::AuditExportEvidence,
    ];

    pub(crate) const fn ordinal(self) -> usize {
        match self {
            Self::SpiritStart => 0,
            Self::SpiritPause => 1,
            Self::SpiritResume => 2,
            Self::SpiritUnload => 3,
            Self::SpiritQuarantineRelease => 4,
            Self::SpiritPosture => 5,
            Self::SpiritUpgrade => 6,
            Self::SpiritUpgradePlan => 7,
            Self::SpiritHotSwapPrecheck => 8,
            Self::SpiritUninstall => 9,
            Self::SpiritLoad => 10,
            Self::HaltResolve => 11,
            Self::OrchestratorEnqueue => 12,
            Self::OrchestratorRecall => 13,
            Self::OptionPick => 14,
            Self::TaskAsk => 15,
            Self::TokenRevoke => 16,
            Self::RevocationsImport => 17,
            Self::MemoryForget => 18,
            Self::LegalHoldRelease => 19,
            Self::CollectiveErase => 20,
            Self::AuditRotate => 21,
            Self::SkillApprove => 22,
            Self::SkillReject => 23,
            Self::GovernanceSchemaAdmit => 24,
            Self::RepinApprove => 25,
            Self::RepinReject => 26,
            Self::A2aSend => 27,
            Self::CollectiveDigestRead => 28,
            Self::Approve => 29,
            Self::ApprovalDeny => 30,
            Self::BudgetRaise => 31,
            Self::BudgetOverride => 32,
            Self::AuditExportEvidence => 33,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_roster_matches_ordinals_and_keys_are_unique() {
        for (index, action) in OperatorAction::ALL.iter().enumerate() {
            assert_eq!(action.ordinal(), index, "{action:?}");
        }
        let mut keys: Vec<&str> = OperatorAction::ALL.iter().map(|a| a.key()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), OperatorAction::ALL.len());
    }

    /// The mapping must stay exhaustive by construction: no wildcard arm inside
    /// `operator_request`. (Compilation already forces an arm per variant; this pins the shape
    /// against a later `_ =>` that would silently absorb a new command.)
    #[test]
    fn human_only_set_is_exactly_the_ruled_actions() {
        for action in OperatorAction::ALL {
            let ruled = matches!(
                action,
                OperatorAction::Approve
                    | OperatorAction::CollectiveDigestRead
                    | OperatorAction::BudgetRaise
                    | OperatorAction::BudgetOverride
            );
            assert_eq!(action.human_only(), ruled, "{action:?}");
            assert_eq!(
                action.eligible(OperatorActorKind::SingleBearer),
                !ruled,
                "{action:?}"
            );
            assert_eq!(
                action.eligible(OperatorActorKind::PolicyRule),
                !ruled,
                "{action:?}"
            );
            assert!(action.eligible(OperatorActorKind::HumanSso), "{action:?}");
        }
    }

    #[test]
    fn operator_request_has_no_wildcard_arm() {
        let source = include_str!("operator_authz.rs");
        let start = source
            .find("pub fn operator_request")
            .expect("mapping present");
        let end = start
            + source[start..]
                .find("/// What the policy engine said.")
                .expect("mapping end marker present");
        let body = &source[start..end];
        assert!(!body.contains("_ =>"), "wildcard arm in operator_request");
        assert!(
            !body.contains("_ if "),
            "wildcard guard in operator_request"
        );
    }
}
