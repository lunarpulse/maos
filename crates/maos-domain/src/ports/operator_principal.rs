//! Operator principal, verifier-owned validity and the audit projection (Story 24.1, S1).
//!
//! An [`OperatorPrincipal`] is an immutable **request** value built from an admission RESULT (a
//! verified SSO assertion, a passed shared-bearer check, or a trusted policy-rule load), never
//! from a deserialized actor claim: the type has no `Deserialize` and no public variant
//! constructor that accepts a bare name. The Butler's boot-bound principal is deliberately NOT a
//! variant here and nothing in this module falls back to it.
//!
//! Validity ([`VerifiedOperatorValidity`]) is not a policy attribute. Only the assertion verifier
//! builds it, from claims it verified; `attributes` never carries it and is never read back into
//! it. [`verify_delegated_validity`] is the receiver-side, pure, locally-trusted-time check a
//! delegation target runs before any governed effect.
//!
//! The audit projection ([`OperatorDecisionRecord`]) carries identity coordinates only — actor
//! kind, issuer+subject (SSO) or local/rule id, action, target, intent, decision and a join key —
//! and never an assertion, bearer bytes or a claim bag. It rides in the existing approval-log
//! row shape ([`OperatorDecisionRecord::to_approval_decision`]); rows written before this story
//! read back as [`ActorProjection::Legacy`] and are never given an invented identity.

use std::collections::HashMap;

use crate::invariants::i4::ApprovalDecision;
use crate::ports::identity_assertion::AuthenticatedPrincipal;

/// Stable local identity of the shared door bearer: one credential, no claim to tell people apart.
pub const SINGLE_BEARER_IDENTITY: &str = "single-bearer";

/// Claim names an attribute allowlist can never carry: identity and time claims live in typed
/// fields, so a policy attribute cannot stand in for them.
const RESERVED_ATTRIBUTES: [&str; 6] = ["sub", "iss", "aud", "exp", "nbf", "iat"];

/// Largest representable NumericDate: 9999-12-31T23:59:59Z.
const MAX_NUMERIC_DATE_SECS: u64 = 253_402_300_799;

const KEY_PREFIX: &str = "operator:";
const REASONING_PREFIX: &str = "operator-decision/v1 ";

/// Why a principal, validity or projection could not be built or admitted. No variant carries
/// caller-supplied text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum OperatorPrincipalError {
    #[error("verified assertion carries no verifier-owned validity")]
    MissingValidity,
    #[error("verified validity disagrees with the verified principal")]
    ValidityMismatch,
    #[error("principal component is empty or malformed")]
    MalformedComponent,
    #[error("numeric date is outside the representable UTC range")]
    DateOutOfRange,
    #[error("validity window is inconsistent")]
    InconsistentWindow,
}

/// Why a receiver refused a delegated operator authority. Deliberately free of identity data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DelegatedValidityError {
    #[error("delegation is addressed to a different recipient")]
    WrongRecipient,
    #[error("delegation carries no expiry")]
    MissingExpiry,
    #[error("authority is not valid yet")]
    NotYetValid,
    #[error("authority was issued in the future")]
    IssuedInFuture,
    #[error("authority expired")]
    Expired,
    #[error("delegation expired")]
    DelegationExpired,
    #[error("principal kind cannot carry delegated human authority")]
    NoDelegatedAuthority,
}

/// A checked UTC NumericDate (RFC 7519 §2): whole seconds since the Unix epoch, never past
/// 9999-12-31T23:59:59Z. Not a string and not a free `u64`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UtcNumericDate(u64);

impl UtcNumericDate {
    /// # Errors
    /// [`OperatorPrincipalError::DateOutOfRange`] past year 9999.
    pub fn from_secs(secs: u64) -> Result<Self, OperatorPrincipalError> {
        if secs > MAX_NUMERIC_DATE_SECS {
            return Err(OperatorPrincipalError::DateOutOfRange);
        }
        Ok(Self(secs))
    }

    #[must_use]
    pub fn secs(self) -> u64 {
        self.0
    }
}

/// What an assertion verifier proved about one assertion's validity. Fields are read-only; the
/// only constructor is [`Self::from_verified_claims`], called by the verifier after every signature,
/// issuer, audience and time check passed. Never reconstruct one from attributes, request JSON or
/// an allowlist default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedOperatorValidity {
    issuer: String,
    audience: String,
    subject: String,
    issued_at: Option<UtcNumericDate>,
    not_before: Option<UtcNumericDate>,
    expires_at: UtcNumericDate,
}

impl VerifiedOperatorValidity {
    /// Verifier-only: `audience` is the configured audience the verifier actually matched, not
    /// the first `aud` entry; `expires_at` is required.
    ///
    /// # Errors
    /// Empty `issuer`/`audience`/`subject`, or `nbf` not before `exp`.
    pub fn from_verified_claims(
        issuer: &str,
        audience: &str,
        subject: &str,
        issued_at: Option<UtcNumericDate>,
        not_before: Option<UtcNumericDate>,
        expires_at: UtcNumericDate,
    ) -> Result<Self, OperatorPrincipalError> {
        if issuer.is_empty() || audience.is_empty() || subject.is_empty() {
            return Err(OperatorPrincipalError::MalformedComponent);
        }
        if not_before.is_some_and(|nbf| nbf >= expires_at) {
            return Err(OperatorPrincipalError::InconsistentWindow);
        }
        Ok(Self {
            issuer: issuer.to_owned(),
            audience: audience.to_owned(),
            subject: subject.to_owned(),
            issued_at,
            not_before,
            expires_at,
        })
    }

    #[must_use]
    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    /// The configured audience the verifier matched (the original, intended recipient).
    #[must_use]
    pub fn audience(&self) -> &str {
        &self.audience
    }

    #[must_use]
    pub fn subject(&self) -> &str {
        &self.subject
    }

    #[must_use]
    pub fn issued_at(&self) -> Option<UtcNumericDate> {
        self.issued_at
    }

    #[must_use]
    pub fn not_before(&self) -> Option<UtcNumericDate> {
        self.not_before
    }

    #[must_use]
    pub fn expires_at(&self) -> UtcNumericDate {
        self.expires_at
    }
}

/// Witness that the door's constant-time shared-bearer comparison passed. Made only by the code
/// that ran that comparison; carries no bytes of the bearer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BearerAdmission(());

impl BearerAdmission {
    /// Call only immediately after a successful constant-time bearer comparison.
    #[must_use]
    pub fn after_constant_time_match() -> Self {
        Self(())
    }
}

/// Handle of the trusted policy-rule loader (installer-provisioned rules). A request path never
/// holds one; only the composition root that loads the rule set does.
#[derive(Debug)]
pub struct TrustedRuleLoader(());

impl TrustedRuleLoader {
    /// Composition root only: the caller asserts it is loading installer-provisioned rules.
    #[must_use]
    pub fn installed() -> Self {
        Self(())
    }

    /// Admit one rule identifier (`[A-Za-z0-9._-]`, 1..=128 bytes).
    ///
    /// # Errors
    /// [`OperatorPrincipalError::MalformedComponent`] for any other identifier.
    pub fn admit_rule(&self, rule_id: &str) -> Result<RuleAdmission, OperatorPrincipalError> {
        if !is_token(rule_id) {
            return Err(OperatorPrincipalError::MalformedComponent);
        }
        Ok(RuleAdmission {
            rule_id: rule_id.to_owned(),
        })
    }
}

/// A rule identifier admitted by the [`TrustedRuleLoader`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleAdmission {
    rule_id: String,
}

/// Kind of operator actor; the unit of eligibility checks (e.g. human-only verbs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperatorActorKind {
    HumanSso,
    SingleBearer,
    PolicyRule,
}

impl OperatorActorKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::HumanSso => "human_sso",
            Self::SingleBearer => "single_bearer",
            Self::PolicyRule => "policy_rule",
        }
    }
}

/// The authenticated actor of one operator request. Immutable and opaque: the representation is
/// private, so the only ways to obtain one are the admission-result constructors below.
/// Intentionally neither `Deserialize` nor `Serialize`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperatorPrincipal(Repr);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Repr {
    /// A person authenticated by a verified SSO assertion.
    HumanSso {
        issuer: String,
        subject: String,
        /// The configured audience actually matched.
        audience: String,
        validity: VerifiedOperatorValidity,
        /// Allowlisted verified attributes, available to policy; never validity, never audit.
        attributes: HashMap<String, String>,
    },
    /// The shared door bearer: stable local identity [`SINGLE_BEARER_IDENTITY`].
    SingleBearer,
    /// A bounded, installer-provisioned policy rule acting for itself.
    PolicyRule { rule_id: String },
}

impl OperatorPrincipal {
    /// Build the `HumanSso` actor from a verifier result. `allowed_attributes` selects which
    /// verified string claims survive as policy attributes; identity and time claim names are
    /// never copied, and an empty allowlist still yields the full typed validity.
    ///
    /// # Errors
    /// [`OperatorPrincipalError::MissingValidity`] when the verifier produced none (a fake or
    /// legacy port) and [`OperatorPrincipalError::ValidityMismatch`] when it disagrees with the
    /// verified identity.
    pub fn human_sso(
        verified: &AuthenticatedPrincipal,
        allowed_attributes: &[&str],
    ) -> Result<Self, OperatorPrincipalError> {
        let validity = verified
            .validity
            .clone()
            .ok_or(OperatorPrincipalError::MissingValidity)?;
        if verified.issuer.is_empty()
            || verified.subject.is_empty()
            || validity.issuer != verified.issuer
            || validity.subject != verified.subject
            || validity.audience != verified.audience
        {
            return Err(OperatorPrincipalError::ValidityMismatch);
        }
        let attributes = verified
            .attributes
            .iter()
            .filter(|(key, _)| {
                allowed_attributes.contains(&key.as_str())
                    && !RESERVED_ATTRIBUTES.contains(&key.as_str())
            })
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        Ok(Self(Repr::HumanSso {
            issuer: verified.issuer.clone(),
            subject: verified.subject.clone(),
            audience: verified.audience.clone(),
            validity,
            attributes,
        }))
    }

    /// The shared-bearer actor, from a passed constant-time bearer check.
    #[must_use]
    pub fn single_bearer(_admitted: BearerAdmission) -> Self {
        Self(Repr::SingleBearer)
    }

    /// The policy-rule actor, from a rule the trusted loader admitted.
    #[must_use]
    pub fn policy_rule(admitted: RuleAdmission) -> Self {
        Self(Repr::PolicyRule {
            rule_id: admitted.rule_id,
        })
    }

    #[must_use]
    pub fn kind(&self) -> OperatorActorKind {
        match &self.0 {
            Repr::HumanSso { .. } => OperatorActorKind::HumanSso,
            Repr::SingleBearer => OperatorActorKind::SingleBearer,
            Repr::PolicyRule { .. } => OperatorActorKind::PolicyRule,
        }
    }

    /// Verified issuer (SSO only).
    #[must_use]
    pub fn issuer(&self) -> Option<&str> {
        match &self.0 {
            Repr::HumanSso { issuer, .. } => Some(issuer),
            Repr::SingleBearer | Repr::PolicyRule { .. } => None,
        }
    }

    /// Verified subject (SSO only).
    #[must_use]
    pub fn subject(&self) -> Option<&str> {
        match &self.0 {
            Repr::HumanSso { subject, .. } => Some(subject),
            Repr::SingleBearer | Repr::PolicyRule { .. } => None,
        }
    }

    /// The configured audience the verifier matched (SSO only).
    #[must_use]
    pub fn audience(&self) -> Option<&str> {
        match &self.0 {
            Repr::HumanSso { audience, .. } => Some(audience),
            Repr::SingleBearer | Repr::PolicyRule { .. } => None,
        }
    }

    /// The verifier-owned validity; `None` for every non-SSO actor (never synthesized).
    #[must_use]
    pub fn validity(&self) -> Option<&VerifiedOperatorValidity> {
        match &self.0 {
            Repr::HumanSso { validity, .. } => Some(validity),
            Repr::SingleBearer | Repr::PolicyRule { .. } => None,
        }
    }

    /// Allowlisted verified attributes (empty for non-SSO actors).
    #[must_use]
    pub fn attributes(&self) -> Option<&HashMap<String, String>> {
        match &self.0 {
            Repr::HumanSso { attributes, .. } => Some(attributes),
            Repr::SingleBearer | Repr::PolicyRule { .. } => None,
        }
    }

    /// Human-readable label: `single-bearer`, `policy:<rule>` or `issuer subject` for SSO.
    /// Display only — never a key and never parsed.
    #[must_use]
    pub fn display(&self) -> String {
        match &self.0 {
            Repr::HumanSso {
                issuer, subject, ..
            } => format!("{subject} ({issuer})"),
            Repr::SingleBearer => SINGLE_BEARER_IDENTITY.to_owned(),
            Repr::PolicyRule { rule_id } => format!("policy:{rule_id}"),
        }
    }

    /// Tagged, unambiguous key. SSO is length-prefixed on the issuer, so no `(issuer, subject)`
    /// pair collides with another, and a subject spelled `policy:x` stays SSO.
    #[must_use]
    pub fn key(&self) -> String {
        self.projection().key()
    }

    /// The identity-only audit projection of this actor (no attributes, no validity).
    #[must_use]
    pub fn projection(&self) -> ActorProjection {
        match &self.0 {
            Repr::HumanSso {
                issuer, subject, ..
            } => ActorProjection::HumanSso {
                issuer: issuer.clone(),
                subject: subject.clone(),
            },
            Repr::SingleBearer => ActorProjection::SingleBearer,
            Repr::PolicyRule { rule_id } => ActorProjection::PolicyRule {
                rule_id: rule_id.clone(),
            },
        }
    }
}

/// Identity coordinates of the actor behind one recorded decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActorProjection {
    HumanSso {
        issuer: String,
        subject: String,
    },
    SingleBearer,
    PolicyRule {
        rule_id: String,
    },
    /// A row written before operator attribution existed (or any row whose actor text is not a
    /// tagged key). Never given an invented identity.
    Legacy,
}

impl ActorProjection {
    #[must_use]
    pub fn kind(&self) -> Option<OperatorActorKind> {
        match self {
            Self::HumanSso { .. } => Some(OperatorActorKind::HumanSso),
            Self::SingleBearer => Some(OperatorActorKind::SingleBearer),
            Self::PolicyRule { .. } => Some(OperatorActorKind::PolicyRule),
            Self::Legacy => None,
        }
    }

    /// The tagged key stored in the approval row's actor column; `Legacy` has none and is
    /// rendered as the bare marker `legacy-unattributed` (which parses back to `Legacy`).
    #[must_use]
    pub fn key(&self) -> String {
        match self {
            Self::HumanSso { issuer, subject } => {
                format!("{KEY_PREFIX}sso:{}:{issuer}:{subject}", issuer.len())
            }
            Self::SingleBearer => format!("{KEY_PREFIX}{SINGLE_BEARER_IDENTITY}"),
            Self::PolicyRule { rule_id } => format!("{KEY_PREFIX}policy:{rule_id}"),
            Self::Legacy => "legacy-unattributed".to_owned(),
        }
    }

    /// Parse a stored actor column strictly. Anything that is not exactly a tagged key from
    /// [`Self::key`] is [`Self::Legacy`].
    #[must_use]
    pub fn from_actor_column(text: &str) -> Self {
        let Some(rest) = text.strip_prefix(KEY_PREFIX) else {
            return Self::Legacy;
        };
        if rest == SINGLE_BEARER_IDENTITY {
            return Self::SingleBearer;
        }
        if let Some(rule_id) = rest.strip_prefix("policy:") {
            return if is_token(rule_id) {
                Self::PolicyRule {
                    rule_id: rule_id.to_owned(),
                }
            } else {
                Self::Legacy
            };
        }
        let Some(rest) = rest.strip_prefix("sso:") else {
            return Self::Legacy;
        };
        let Some((len, rest)) = rest.split_once(':') else {
            return Self::Legacy;
        };
        let Ok(len) = len.parse::<usize>() else {
            return Self::Legacy;
        };
        if len == 0 || !rest.is_char_boundary(len) || rest.as_bytes().get(len) != Some(&b':') {
            return Self::Legacy;
        }
        let (issuer, subject) = (&rest[..len], &rest[len + 1..]);
        if subject.is_empty() {
            return Self::Legacy;
        }
        Self::HumanSso {
            issuer: issuer.to_owned(),
            subject: subject.to_owned(),
        }
    }
}

/// Which decision this row records. A Cedar admission is not a human approval and neither is a
/// Butler consumption.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecisionStage {
    PolicyAdmission,
    HumanApproval,
    ButlerConsumption,
}

impl DecisionStage {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PolicyAdmission => "policy_admission",
            Self::HumanApproval => "human_approval",
            Self::ButlerConsumption => "butler_consumption",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [
            Self::PolicyAdmission,
            Self::HumanApproval,
            Self::ButlerConsumption,
        ]
        .into_iter()
        .find(|stage| stage.as_str() == text)
    }
}

/// The persisted audit projection of one operator decision. Carries no assertion, bearer bytes
/// or claim bag; `join_key` is the `operation_id`/correlation that ties the row to the
/// completion receipt (a denial may carry a journal id and no operation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperatorDecisionRecord {
    pub actor: ActorProjection,
    pub action: String,
    pub target: String,
    pub intent: String,
    pub stage: DecisionStage,
    /// `true` = admitted/approved/consumed; `false` = denied.
    pub allowed: bool,
    pub join_key: String,
}

impl OperatorDecisionRecord {
    /// # Errors
    /// [`OperatorPrincipalError::MalformedComponent`] for an empty `action`/`target`/`intent`
    /// or a `join_key` outside `[A-Za-z0-9._-]` (1..=128 bytes), which keeps the persisted
    /// reasoning text unambiguous.
    pub fn new(
        actor: &OperatorPrincipal,
        action: &str,
        target: &str,
        intent: &str,
        stage: DecisionStage,
        allowed: bool,
        join_key: &str,
    ) -> Result<Self, OperatorPrincipalError> {
        if [action, target, intent].iter().any(|f| f.trim().is_empty()) || !is_token(join_key) {
            return Err(OperatorPrincipalError::MalformedComponent);
        }
        Ok(Self {
            actor: actor.projection(),
            action: action.to_owned(),
            target: target.to_owned(),
            intent: intent.to_owned(),
            stage,
            allowed,
            join_key: join_key.to_owned(),
        })
    }

    /// The existing approval-log row shape: `actor` = tagged key, `capability` = action, and the
    /// stage and join key in `reasoning`.
    #[must_use]
    pub fn to_approval_decision(&self) -> ApprovalDecision {
        ApprovalDecision {
            actor: self.actor.key(),
            target: self.target.clone(),
            capability: self.action.clone(),
            intent: self.intent.clone(),
            decision: self.allowed,
            reasoning: Some(format!(
                "{REASONING_PREFIX}stage={} join={}",
                self.stage.as_str(),
                self.join_key
            )),
        }
    }

    /// Read an approval row back. `None` for any row that is not a well-formed operator decision
    /// (every historical row); such a row's actor reads as [`ActorProjection::Legacy`] through
    /// [`ApprovalDecision::actor_projection`].
    #[must_use]
    pub fn from_approval_decision(row: &ApprovalDecision) -> Option<Self> {
        let actor = ActorProjection::from_actor_column(&row.actor);
        if actor == ActorProjection::Legacy {
            return None;
        }
        let body = row.reasoning.as_deref()?.strip_prefix(REASONING_PREFIX)?;
        let (stage, join) = body.split_once(" join=")?;
        let stage = DecisionStage::parse(stage.strip_prefix("stage=")?)?;
        if !is_token(join) {
            return None;
        }
        Some(Self {
            actor,
            action: row.capability.clone(),
            target: row.target.clone(),
            intent: row.intent.clone(),
            stage,
            allowed: row.decision,
            join_key: join.to_owned(),
        })
    }
}

/// The delegation a receiver was handed: who it is addressed to and its own deadline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegationBinding {
    /// Exact receiving service/peer, distinct from the original assertion's audience.
    pub recipient: String,
    /// The authenticated delegation's own deadline; `None` is refused.
    pub expires_at: Option<UtcNumericDate>,
}

/// The delegation deadline a sender may bind: the earlier of the assertion's `expires_at` and
/// the delegation's own proposed deadline. A signed subject alone never extends authority.
#[must_use]
pub fn capped_delegation_deadline(
    validity: &VerifiedOperatorValidity,
    proposed: UtcNumericDate,
) -> UtcNumericDate {
    validity.expires_at.min(proposed)
}

/// Receiver admission, run at a locally trusted time `now` before any governed effect.
/// Pure: refuses a wrong recipient, a missing delegation expiry, a time before `not_before`, an
/// `iat` in the future, `now` at or after either deadline, and any actor that has no
/// verifier-owned validity (`SingleBearer`, `PolicyRule`) — no synthetic validity, no promotion.
///
/// # Errors
/// The first failing [`DelegatedValidityError`], in the order recipient, actor kind, expiry
/// presence, not-before, issued-at, assertion deadline, delegation deadline.
pub fn verify_delegated_validity(
    principal: &OperatorPrincipal,
    delegation: &DelegationBinding,
    local_recipient: &str,
    now: UtcNumericDate,
) -> Result<(), DelegatedValidityError> {
    if local_recipient.is_empty() || delegation.recipient != local_recipient {
        return Err(DelegatedValidityError::WrongRecipient);
    }
    let validity = principal
        .validity()
        .ok_or(DelegatedValidityError::NoDelegatedAuthority)?;
    let delegation_deadline = delegation
        .expires_at
        .ok_or(DelegatedValidityError::MissingExpiry)?;
    if validity.not_before.is_some_and(|nbf| now < nbf) {
        return Err(DelegatedValidityError::NotYetValid);
    }
    if validity.issued_at.is_some_and(|iat| now < iat) {
        return Err(DelegatedValidityError::IssuedInFuture);
    }
    if now >= validity.expires_at {
        return Err(DelegatedValidityError::Expired);
    }
    if now >= delegation_deadline {
        return Err(DelegatedValidityError::DelegationExpired);
    }
    Ok(())
}

fn is_token(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 128
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(secs: u64) -> UtcNumericDate {
        UtcNumericDate::from_secs(secs).unwrap()
    }

    fn validity(
        iat: Option<u64>,
        nbf: Option<u64>,
        exp: u64,
    ) -> Result<VerifiedOperatorValidity, OperatorPrincipalError> {
        VerifiedOperatorValidity::from_verified_claims(
            "https://idp.example",
            "maos-door",
            "alice",
            iat.map(date),
            nbf.map(date),
            date(exp),
        )
    }

    fn verified(
        subject: &str,
        validity: Option<VerifiedOperatorValidity>,
    ) -> AuthenticatedPrincipal {
        let mut attributes = HashMap::new();
        attributes.insert("email".to_owned(), "a@example".to_owned());
        attributes.insert("exp".to_owned(), "1".to_owned());
        attributes.insert("role".to_owned(), "ops".to_owned());
        AuthenticatedPrincipal {
            subject: subject.to_owned(),
            issuer: "https://idp.example".to_owned(),
            audience: "maos-door".to_owned(),
            attributes,
            validity,
        }
    }

    fn human(iat: Option<u64>, nbf: Option<u64>, exp: u64) -> OperatorPrincipal {
        OperatorPrincipal::human_sso(
            &verified("alice", Some(validity(iat, nbf, exp).unwrap())),
            &["email"],
        )
        .unwrap()
    }

    fn binding(expires_at: Option<u64>) -> DelegationBinding {
        DelegationBinding {
            recipient: "peer-b".to_owned(),
            expires_at: expires_at.map(date),
        }
    }

    // ── negatives first ──

    #[test]
    fn human_sso_refused_without_verifier_validity() {
        let p = verified("alice", None);
        assert_eq!(
            OperatorPrincipal::human_sso(&p, &["email"]),
            Err(OperatorPrincipalError::MissingValidity)
        );
    }

    #[test]
    fn human_sso_refused_when_validity_disagrees_with_identity() {
        let mut p = verified("alice", Some(validity(None, None, 100).unwrap()));
        p.subject = "mallory".to_owned();
        assert_eq!(
            OperatorPrincipal::human_sso(&p, &[]),
            Err(OperatorPrincipalError::ValidityMismatch)
        );
        let mut p = verified("alice", Some(validity(None, None, 100).unwrap()));
        p.audience = "other".to_owned();
        assert_eq!(
            OperatorPrincipal::human_sso(&p, &[]),
            Err(OperatorPrincipalError::ValidityMismatch)
        );
    }

    #[test]
    fn validity_is_not_reconstructed_from_attributes() {
        let mut p = verified("alice", None);
        p.attributes
            .insert("exp".to_owned(), "4102444800".to_owned());
        p.attributes.insert("iat".to_owned(), "1".to_owned());
        assert_eq!(
            OperatorPrincipal::human_sso(&p, &["exp", "iat"]),
            Err(OperatorPrincipalError::MissingValidity)
        );
    }

    #[test]
    fn reserved_claim_names_never_survive_as_attributes() {
        let p = OperatorPrincipal::human_sso(
            &verified("alice", Some(validity(None, None, 100).unwrap())),
            &["exp", "sub", "aud", "email"],
        )
        .unwrap();
        let attrs = p.attributes().unwrap();
        assert_eq!(attrs.len(), 1);
        assert_eq!(attrs.get("email").map(String::as_str), Some("a@example"));
    }

    #[test]
    fn empty_allowlist_still_yields_full_validity() {
        let p = OperatorPrincipal::human_sso(
            &verified("alice", Some(validity(Some(5), Some(6), 100).unwrap())),
            &[],
        )
        .unwrap();
        assert!(p.attributes().unwrap().is_empty());
        let v = p.validity().unwrap();
        assert_eq!(v.expires_at(), date(100));
        assert_eq!(v.not_before(), Some(date(6)));
        assert_eq!(v.issued_at(), Some(date(5)));
    }

    #[test]
    fn numeric_dates_and_windows_are_checked() {
        assert_eq!(
            UtcNumericDate::from_secs(MAX_NUMERIC_DATE_SECS + 1),
            Err(OperatorPrincipalError::DateOutOfRange)
        );
        assert!(UtcNumericDate::from_secs(MAX_NUMERIC_DATE_SECS).is_ok());
        assert_eq!(
            validity(None, Some(100), 100),
            Err(OperatorPrincipalError::InconsistentWindow)
        );
        assert_eq!(
            VerifiedOperatorValidity::from_verified_claims("", "a", "s", None, None, date(1)),
            Err(OperatorPrincipalError::MalformedComponent)
        );
    }

    #[test]
    fn tagged_keys_never_collide() {
        let sso_policy_subject = OperatorPrincipal::human_sso(
            &verified(
                "policy:x",
                Some(
                    VerifiedOperatorValidity::from_verified_claims(
                        "https://idp.example",
                        "maos-door",
                        "policy:x",
                        None,
                        None,
                        date(100),
                    )
                    .unwrap(),
                ),
            ),
            &[],
        )
        .unwrap();
        let rule =
            OperatorPrincipal::policy_rule(TrustedRuleLoader::installed().admit_rule("x").unwrap());
        assert_ne!(sso_policy_subject.key(), rule.key());
        assert_eq!(sso_policy_subject.kind(), OperatorActorKind::HumanSso);
        assert_eq!(rule.display(), "policy:x");
        assert_eq!(
            OperatorPrincipal::single_bearer(BearerAdmission::after_constant_time_match())
                .display(),
            "single-bearer"
        );
        // Delimiter games across (issuer, subject) stay distinct.
        let a = ActorProjection::HumanSso {
            issuer: "a:b".into(),
            subject: "c".into(),
        };
        let b = ActorProjection::HumanSso {
            issuer: "a".into(),
            subject: "b:c".into(),
        };
        assert_ne!(a.key(), b.key());
        assert_eq!(ActorProjection::from_actor_column(&a.key()), a);
        assert_eq!(ActorProjection::from_actor_column(&b.key()), b);
        // Same subject at two issuers stays distinct.
        let c = ActorProjection::HumanSso {
            issuer: "i1".into(),
            subject: "s".into(),
        };
        let d = ActorProjection::HumanSso {
            issuer: "i2".into(),
            subject: "s".into(),
        };
        assert_ne!(c.key(), d.key());
    }

    #[test]
    fn rule_identifiers_are_validated() {
        let loader = TrustedRuleLoader::installed();
        for bad in ["", "a b", "a:b", "ä", &"x".repeat(129)] {
            assert_eq!(
                loader.admit_rule(bad),
                Err(OperatorPrincipalError::MalformedComponent),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn malformed_stored_actor_text_reads_as_legacy() {
        for text in [
            "director",
            "user-1",
            "single-bearer",
            "operator:",
            "operator:sso:",
            "operator:sso:0::s",
            "operator:sso:3:ab:s",
            "operator:sso:99:ab:s",
            "operator:sso:2:ab:",
            "operator:sso:x:ab:s",
            "operator:policy:",
            "operator:policy:a b",
            "operator:unknown",
        ] {
            assert_eq!(
                ActorProjection::from_actor_column(text),
                ActorProjection::Legacy,
                "{text:?}"
            );
        }
    }

    // ── receiver admission ──

    #[test]
    fn receiver_refuses_single_bearer_and_policy_rule_at_any_time() {
        let bearer = OperatorPrincipal::single_bearer(BearerAdmission::after_constant_time_match());
        let rule =
            OperatorPrincipal::policy_rule(TrustedRuleLoader::installed().admit_rule("r").unwrap());
        for p in [&bearer, &rule] {
            for now in [0, 50, u32::MAX.into()] {
                assert_eq!(
                    verify_delegated_validity(p, &binding(Some(1_000)), "peer-b", date(now)),
                    Err(DelegatedValidityError::NoDelegatedAuthority)
                );
            }
        }
    }

    #[test]
    fn receiver_refuses_wrong_recipient_before_anything_else() {
        let p = human(None, None, 100);
        assert_eq!(
            verify_delegated_validity(&p, &binding(Some(100)), "peer-c", date(10)),
            Err(DelegatedValidityError::WrongRecipient)
        );
        // The original assertion audience is not the delegation recipient.
        let mut b = binding(Some(100));
        b.recipient = "maos-door".to_owned();
        assert_eq!(
            verify_delegated_validity(&p, &b, "peer-b", date(10)),
            Err(DelegatedValidityError::WrongRecipient)
        );
        assert_eq!(
            verify_delegated_validity(&p, &b, "", date(10)),
            Err(DelegatedValidityError::WrongRecipient)
        );
    }

    #[test]
    fn receiver_refuses_missing_delegation_expiry() {
        assert_eq!(
            verify_delegated_validity(&human(None, None, 100), &binding(None), "peer-b", date(10)),
            Err(DelegatedValidityError::MissingExpiry)
        );
    }

    #[test]
    fn receiver_not_before_and_future_iat() {
        let p = human(Some(20), Some(30), 100);
        assert_eq!(
            verify_delegated_validity(&p, &binding(Some(100)), "peer-b", date(29)),
            Err(DelegatedValidityError::NotYetValid)
        );
        assert!(verify_delegated_validity(&p, &binding(Some(100)), "peer-b", date(30)).is_ok());
        let p = human(Some(20), None, 100);
        assert_eq!(
            verify_delegated_validity(&p, &binding(Some(100)), "peer-b", date(19)),
            Err(DelegatedValidityError::IssuedInFuture)
        );
        assert!(verify_delegated_validity(&p, &binding(Some(100)), "peer-b", date(20)).is_ok());
    }

    #[test]
    fn receiver_expiry_boundary_is_exclusive_for_either_deadline() {
        let p = human(None, None, 100);
        // Assertion deadline earlier than the delegation's.
        assert!(verify_delegated_validity(&p, &binding(Some(500)), "peer-b", date(99)).is_ok());
        assert_eq!(
            verify_delegated_validity(&p, &binding(Some(500)), "peer-b", date(100)),
            Err(DelegatedValidityError::Expired)
        );
        assert_eq!(
            verify_delegated_validity(&p, &binding(Some(500)), "peer-b", date(101)),
            Err(DelegatedValidityError::Expired)
        );
        // Delegation deadline earlier than the assertion's.
        assert!(verify_delegated_validity(&p, &binding(Some(50)), "peer-b", date(49)).is_ok());
        assert_eq!(
            verify_delegated_validity(&p, &binding(Some(50)), "peer-b", date(50)),
            Err(DelegatedValidityError::DelegationExpired)
        );
    }

    #[test]
    fn delegation_deadline_is_capped_at_the_earlier() {
        let v = validity(None, None, 100).unwrap();
        assert_eq!(capped_delegation_deadline(&v, date(500)), date(100));
        assert_eq!(capped_delegation_deadline(&v, date(40)), date(40));
    }

    // ── audit projection ──

    #[test]
    fn projection_roundtrips_through_the_approval_row_shape() {
        let alice = human(None, None, 100);
        let rec = OperatorDecisionRecord::new(
            &alice,
            "hold.release",
            "hold:principal",
            "incident-42",
            DecisionStage::PolicyAdmission,
            false,
            "op-0001",
        )
        .unwrap();
        let row = rec.to_approval_decision();
        assert!(!row.decision);
        assert_eq!(row.capability, "hold.release");
        assert_eq!(
            OperatorDecisionRecord::from_approval_decision(&row),
            Some(rec.clone())
        );
        assert_eq!(
            row.actor_projection(),
            ActorProjection::HumanSso {
                issuer: "https://idp.example".into(),
                subject: "alice".into()
            }
        );
        // Stage is distinguishable.
        let mut approval = rec;
        approval.stage = DecisionStage::HumanApproval;
        assert_ne!(approval.to_approval_decision().reasoning, row.reasoning);
    }

    #[test]
    fn projection_never_contains_secrets_or_claim_bags() {
        let mut p = verified("alice", Some(validity(None, None, 100).unwrap()));
        p.attributes
            .insert("access_token".to_owned(), "SECRET-CANARY-TOKEN".to_owned());
        let principal = OperatorPrincipal::human_sso(&p, &["email"]).unwrap();
        let rec = OperatorDecisionRecord::new(
            &principal,
            "task.submit",
            "spirit:researcher",
            "nightly",
            DecisionStage::PolicyAdmission,
            true,
            "op-7",
        )
        .unwrap();
        let row = rec.to_approval_decision();
        let text = format!("{rec:?}{row:?}");
        assert!(!text.contains("SECRET-CANARY-TOKEN"));
        assert!(!text.contains("a@example"), "attribute values stay out");
        assert!(!text.contains("maos-door"), "audience is not persisted");
    }

    #[test]
    fn projection_refuses_unsafe_join_keys_and_blank_fields() {
        let p = OperatorPrincipal::single_bearer(BearerAdmission::after_constant_time_match());
        for join in ["", "a b", "a=b", "x\ny", &"j".repeat(129)] {
            assert!(OperatorDecisionRecord::new(
                &p,
                "a",
                "t",
                "i",
                DecisionStage::PolicyAdmission,
                true,
                join
            )
            .is_err());
        }
        assert!(OperatorDecisionRecord::new(
            &p,
            " ",
            "t",
            "i",
            DecisionStage::PolicyAdmission,
            true,
            "j"
        )
        .is_err());
    }

    #[test]
    fn legacy_rows_read_as_unattributed() {
        for (actor, reasoning) in [
            ("director", None),
            ("user-1", Some("Patient data requires update".to_owned())),
            ("single-bearer", None),
            // A tagged actor with foreign reasoning is still not an operator decision row.
            ("operator:single-bearer", Some("free text".to_owned())),
        ] {
            let row = ApprovalDecision {
                actor: actor.to_owned(),
                target: "t".into(),
                capability: "c".into(),
                intent: "i".into(),
                decision: true,
                reasoning,
            };
            assert_eq!(OperatorDecisionRecord::from_approval_decision(&row), None);
        }
        let legacy = ApprovalDecision {
            actor: "director".into(),
            target: "t".into(),
            capability: "c".into(),
            intent: "i".into(),
            decision: true,
            reasoning: None,
        };
        assert_eq!(legacy.actor_projection(), ActorProjection::Legacy);
        assert_eq!(legacy.actor_projection().kind(), None);
    }

    #[test]
    fn single_bearer_and_rule_projection_are_local_identities() {
        let b = OperatorPrincipal::single_bearer(BearerAdmission::after_constant_time_match());
        assert_eq!(b.kind(), OperatorActorKind::SingleBearer);
        assert_eq!(b.key(), "operator:single-bearer");
        assert!(b.validity().is_none());
        let r = OperatorPrincipal::policy_rule(
            TrustedRuleLoader::installed()
                .admit_rule("nightly-release")
                .unwrap(),
        );
        assert_eq!(r.key(), "operator:policy:nightly-release");
        assert_eq!(
            ActorProjection::from_actor_column(&r.key()),
            ActorProjection::PolicyRule {
                rule_id: "nightly-release".into()
            }
        );
    }
}
