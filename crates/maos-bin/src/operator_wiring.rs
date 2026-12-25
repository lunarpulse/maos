#![forbid(unsafe_code)]

//! Story 24.1 (S3b) — the daemon's operator admission, composed once.
//!
//! One [`OperatorAdmission`] is built at the composition root and installed on the door
//! ([`crate::operator_door::OperatorDoor::set_operator_admission`]). It holds:
//!
//! - the credential check: [`OperatorAdmission::authenticate`] turns the (already constant-time
//!   bearer-checked) request plus its one assertion header into an `OperatorPrincipal`, through an
//!   [`OperatorVerifier`] (the real `EnterpriseRuntime::verify_operator_principal`, or a scripted
//!   verifier);
//! - the authorizer: `maos_control::OperatorAuthorizer` over the PROVISIONED
//!   `maos_pdp::OperatorPolicy` (no policy loaded is `Unavailable`, never a permit), with a
//!   boot-unique correlation prefix so an operation id is unique across restarts;
//!
//! An idempotent ask is answered by the task store (`DirectedTasks::accept_admitted`), which checks the
//! scoped key and the request fingerprint inside its accept transaction; this admission holds no replay
//! cache and looks up no replay.
//!
//! Provisioning is explicit: `MAOS_OPERATOR_POLICY_FILE` names a Cedar policy file the operator
//! namespace is evaluated against. Absent, the daemon still serves reads but every command is
//! refused 503 `operator_unavailable`; present but unreadable or invalid, the boot is refused.
//!
//! Story 43.13: once `maos policy approve` has recorded an approved snapshot, boot serves the
//! snapshot and treats the configured file as a candidate ([`crate::policy_gate`]); a Host with a
//! configured file and no snapshot boots from the file as before and reports `policy_unapproved`.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use maos_control::{
    Admission, Assertion, AuthnFailure, OperatorAction, OperatorAuthorizer, OperatorCommand,
    OperatorTarget, PolicyOutcome, TargetError,
};
use maos_domain::ports::{BearerAdmission, OperatorActorKind, OperatorPrincipal};
use maos_pdp::{OperatorPolicy, OperatorPolicyQuery, OperatorVerdict};

/// The environment variable that provisions the daemon's operator policy.
pub const POLICY_FILE_ENV: &str = "MAOS_OPERATOR_POLICY_FILE";
/// The installer-named rule the daemon's own shell is when SSO is explicitly off.
pub const SHELL_RULE: &str = "shell";

/// Why an assertion could not be verified. Carries no identity and no assertion bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifierFailure {
    /// The assertion is not valid (bad signature, issuer, audience, expired, not yet valid, ...).
    Invalid,
    /// The verifier cannot be consulted (configured-down SSO, identity provider unavailable).
    Unavailable,
}

/// The request-time assertion verifier, as the door consumes it.
pub trait OperatorVerifier: Send + Sync + 'static {
    /// Whether SSO is configured (healthy or not). `false` only when SSO is explicitly off.
    fn sso_configured(&self) -> bool;

    /// Verify one assertion. `Ok(None)` only when SSO is explicitly off.
    ///
    /// # Errors
    /// [`VerifierFailure`] for every refusal.
    fn verify(
        &self,
        assertion: &str,
        allowed_attributes: &[&str],
    ) -> Result<Option<OperatorPrincipal>, VerifierFailure>;
}

/// SSO explicitly off: no assertion can be verified, and any presented one is refused upstream.
#[derive(Debug, Clone, Copy, Default)]
pub struct SsoOff;

impl OperatorVerifier for SsoOff {
    fn sso_configured(&self) -> bool {
        false
    }

    fn verify(
        &self,
        _assertion: &str,
        _allowed_attributes: &[&str],
    ) -> Result<Option<OperatorPrincipal>, VerifierFailure> {
        Ok(None)
    }
}

/// The production verifier: the daemon's `EnterpriseRuntime`.
#[cfg(feature = "network")]
pub struct RuntimeVerifier(pub Arc<crate::enterprise_identity::EnterpriseRuntime>);

#[cfg(feature = "network")]
impl OperatorVerifier for RuntimeVerifier {
    fn sso_configured(&self) -> bool {
        self.0.sso_configured()
    }

    fn verify(
        &self,
        assertion: &str,
        allowed_attributes: &[&str],
    ) -> Result<Option<OperatorPrincipal>, VerifierFailure> {
        use crate::enterprise_identity::OperatorVerifyFailure;
        // The runtime's own typed verdict: nothing here reads the wording of a message.
        self.0
            .verify_operator_assertion(assertion, allowed_attributes)
            .map_err(|failure| match failure {
                OperatorVerifyFailure::Invalid => VerifierFailure::Invalid,
                OperatorVerifyFailure::Unavailable => VerifierFailure::Unavailable,
            })
    }
}

/// Credential check and policy of one daemon boot.
pub struct OperatorAdmission {
    verifier: Arc<dyn OperatorVerifier>,
    allowed_attributes: Vec<String>,
    authorizer: OperatorAuthorizer,
    prefix: String,
    denials: AtomicU64,
    boot: Option<crate::policy_gate::BootPolicy>,
}

impl OperatorAdmission {
    /// Compose admission over `verifier` and the provisioned `policy`. `allowed_attributes`
    /// selects the verified SSO claims policy may see (empty: none, and validity is unaffected).
    ///
    /// # Errors
    /// [`TargetError`] only if the generated correlation prefix leaves its grammar.
    pub fn new(
        verifier: Arc<dyn OperatorVerifier>,
        policy: Arc<OperatorPolicy>,
        allowed_attributes: Vec<String>,
    ) -> Result<Self, TargetError> {
        // 96 bits from the OS CSPRNG: an operation id is a lookup key and guessing one must not
        // let an operator forge another's trail. The counter after it keeps ids unique in a boot.
        let mut entropy = [0u8; 12];
        getrandom::fill(&mut entropy).expect("operation id entropy unavailable");
        let prefix = format!("op-{}", hex::encode(entropy));
        let engine = move |principal: &OperatorPrincipal,
                           action: OperatorAction,
                           target: &OperatorTarget| {
            let id = target.id();
            let query = OperatorPolicyQuery {
                action: action.key(),
                resource_kind: target.kind(),
                resource_id: &id,
            };
            match policy.evaluate(principal, &query) {
                OperatorVerdict::Permit => PolicyOutcome::Permit,
                OperatorVerdict::Deny => PolicyOutcome::Deny,
                OperatorVerdict::Unavailable => PolicyOutcome::Unavailable,
            }
        };
        Ok(Self {
            verifier,
            allowed_attributes,
            authorizer: OperatorAuthorizer::new(Arc::new(engine), &prefix)?,
            prefix,
            denials: AtomicU64::new(0),
            boot: None,
        })
    }

    /// Compose admission over what boot decided ([`crate::policy_gate::resolve_boot`]): the
    /// approved snapshot, the configured file nobody has approved yet, or nothing.
    ///
    /// # Errors
    /// A typed message (never the policy text) when the chosen text is not a valid Cedar policy set.
    pub fn from_boot(
        verifier: Arc<dyn OperatorVerifier>,
        boot: crate::policy_gate::BootPolicy,
    ) -> Result<Self, String> {
        let policy = Arc::new(OperatorPolicy::new());
        if let Some(text) = &boot.text {
            policy.load_policy(text).map_err(|_| match boot.source {
                crate::policy_gate::PolicySource::Snapshot => format!(
                    "{}: the approved operator policy no longer loads (run `maos policy approve` to replace it)",
                    crate::policy_gate::CODE_SNAPSHOT_INVALID
                ),
                _ => format!(
                    "{POLICY_FILE_ENV}: the operator policy is not a valid Cedar policy set"
                ),
            })?;
        }
        let mut admission = Self::compose(verifier, policy)?;
        admission.boot = Some(boot);
        Ok(admission)
    }

    /// What boot decided and warned about; `None` for an admission composed from a file directly.
    #[must_use]
    pub const fn boot_policy(&self) -> Option<&crate::policy_gate::BootPolicy> {
        self.boot.as_ref()
    }

    /// Compose admission over the policy provisioned by [`POLICY_FILE_ENV`] and the approved
    /// snapshot of the MAOS home. Unset, with no snapshot, leaves the policy unprovisioned: every
    /// command is refused `operator_unavailable`.
    ///
    /// # Errors
    /// A typed message (never the policy text) when the snapshot is invalid, or when no snapshot
    /// exists and the named file is unreadable, too large or not a valid Cedar policy set.
    pub fn from_env(verifier: Arc<dyn OperatorVerifier>) -> Result<Self, String> {
        let path = std::env::var_os(POLICY_FILE_ENV).filter(|value| !value.is_empty());
        let home = maos_domain::operator_door::maos_home().map_err(|error| error.to_string())?;
        let analyser = crate::policy_gate::Analyser::from_environment(
            crate::policy_gate::BOOT_ANALYSIS_TIMEOUT,
        );
        let boot = crate::policy_gate::resolve_boot(&crate::policy_gate::BootInputs {
            home: home.as_deref(),
            configured: path.as_deref().map(Path::new),
            analyser: &analyser,
        })?;
        for notice in &boot.notices {
            eprintln!("maos: warning: {}: {}", notice.code, notice.detail);
        }
        Self::from_boot(verifier, boot)
    }

    /// Compose admission over the Cedar policy file at `path`; `None` leaves the policy
    /// unprovisioned (every command is refused `operator_unavailable`).
    ///
    /// # Errors
    /// As [`Self::from_env`].
    pub fn from_policy_file(
        verifier: Arc<dyn OperatorVerifier>,
        path: Option<&Path>,
    ) -> Result<Self, String> {
        let policy = Arc::new(OperatorPolicy::new());
        if let Some(path) = path {
            load_policy_file(&policy, path)?;
        }
        Self::compose(verifier, policy)
    }

    fn compose(
        verifier: Arc<dyn OperatorVerifier>,
        policy: Arc<OperatorPolicy>,
    ) -> Result<Self, String> {
        Self::new(verifier, policy, Vec::new()).map_err(|error| error.to_string())
    }

    /// The credentials of one request. `_bearer` is the witness that the shared bearer matched
    /// in constant time; without it this cannot be called.
    ///
    /// - assertion present: it must verify; "SSO explicitly off" and every verifier refusal are
    ///   refused (a present assertion is never ignored, and never falls back to the bearer);
    /// - assertion absent: only SSO explicitly off yields the shared-bearer principal.
    ///
    /// # Errors
    /// [`AuthnFailure::Invalid`] (401) or [`AuthnFailure::Unavailable`] (503).
    pub fn authenticate(
        &self,
        bearer: BearerAdmission,
        assertion: Option<&Assertion>,
    ) -> Result<OperatorPrincipal, AuthnFailure> {
        let allowed: Vec<&str> = self.allowed_attributes.iter().map(String::as_str).collect();
        match assertion {
            Some(assertion) => match self.verifier.verify(assertion.expose(), &allowed) {
                Ok(Some(principal)) => Ok(principal),
                Ok(None) | Err(VerifierFailure::Invalid) => Err(AuthnFailure::Invalid),
                Err(VerifierFailure::Unavailable) => Err(AuthnFailure::Unavailable),
            },
            None if self.verifier.sso_configured() => Err(AuthnFailure::Invalid),
            None => Ok(OperatorPrincipal::single_bearer(bearer)),
        }
    }

    /// Story 35.9 (D-35.9-04 A) — the credential of one REMOTE request: the assertion, and nothing
    /// else. There is no [`BearerAdmission`] parameter, so no remote request can yield
    /// `single_bearer`; SSO is required, so "SSO explicitly off" is not a way in.
    ///
    /// - `Ok(Some(principal))` of any kind but a verified SSO human: refused (a scripted or
    ///   future verifier cannot widen the face);
    /// - `Ok(None)` (SSO off at request time) and every verifier refusal: [`AuthnFailure::Invalid`];
    /// - the verifier cannot be consulted: [`AuthnFailure::Unavailable`].
    ///
    /// # Errors
    /// [`AuthnFailure::Invalid`] (401) or [`AuthnFailure::Unavailable`] (503).
    // maos-control: remote_operator_door
    pub fn authenticate_remote(
        &self,
        assertion: &Assertion,
    ) -> Result<OperatorPrincipal, AuthnFailure> {
        let allowed: Vec<&str> = self.allowed_attributes.iter().map(String::as_str).collect();
        match self.verifier.verify(assertion.expose(), &allowed) {
            Ok(Some(principal)) if principal.kind() == OperatorActorKind::HumanSso => Ok(principal),
            Ok(Some(_) | None) | Err(VerifierFailure::Invalid) => Err(AuthnFailure::Invalid),
            Err(VerifierFailure::Unavailable) => Err(AuthnFailure::Unavailable),
        }
    }

    /// The caller of the daemon's own interactive shell. The REPL has no HTTP request, so no
    /// bearer exists to witness; the caller proves itself the way the request surface does:
    ///
    /// - credential present: it must verify against the same verifier, and the principal is the
    ///   verified one (never the shell's own rule);
    /// - no credential and SSO configured (healthy or not): refused. The shell never falls back
    ///   to a rule identity on a host that has SSO;
    /// - no credential and SSO explicitly off: the installer-named rule `shell`
    ///   (`policy:shell`), admitted through the trusted rule loader; policy must permit it.
    ///
    /// # Errors
    /// [`AuthnFailure::Invalid`] or [`AuthnFailure::Unavailable`].
    pub fn authenticate_shell(
        &self,
        assertion: Option<&Assertion>,
    ) -> Result<OperatorPrincipal, AuthnFailure> {
        let allowed: Vec<&str> = self.allowed_attributes.iter().map(String::as_str).collect();
        match assertion {
            Some(assertion) => match self.verifier.verify(assertion.expose(), &allowed) {
                Ok(Some(principal)) => Ok(principal),
                Ok(None) | Err(VerifierFailure::Invalid) => Err(AuthnFailure::Invalid),
                Err(VerifierFailure::Unavailable) => Err(AuthnFailure::Unavailable),
            },
            None if self.verifier.sso_configured() => Err(AuthnFailure::Invalid),
            None => {
                let rule = maos_domain::ports::TrustedRuleLoader::installed()
                    .admit_rule(SHELL_RULE)
                    .map_err(|_| AuthnFailure::Unavailable)?;
                Ok(OperatorPrincipal::policy_rule(rule))
            }
        }
    }

    /// Authorize one command without side effect: derive its canonical request from its own
    /// fields, then eligibility and policy.
    #[must_use]
    pub fn authorize(&self, principal: &OperatorPrincipal, command: &OperatorCommand) -> Admission {
        self.authorizer.authorize(principal, command)
    }

    /// The journal id of one denial (a denial submits no operation, so it has no correlation).
    #[must_use]
    pub fn denial_id(&self) -> String {
        let n = self.denials.fetch_add(1, Ordering::Relaxed);
        format!("{}-deny-{n:016x}", self.prefix)
    }
}

fn load_policy_file(policy: &OperatorPolicy, path: &Path) -> Result<(), String> {
    let text = crate::policy_gate::read_configured(path)?;
    policy.load_policy(&text).map_err(|_| {
        format!("{POLICY_FILE_ENV}: the operator policy is not a valid Cedar policy set")
    })
}

/// The composition root's one call: build the admission for this boot (the daemon's
/// `EnterpriseRuntime` verifies assertions when SSO is configured; no runtime means SSO is
/// explicitly off) over the provisioned policy, and install it on `door`.
///
/// # Errors
/// The typed message from [`OperatorAdmission::from_env`]: the boot must be refused.
#[cfg(feature = "network")]
pub fn install(
    door: &crate::operator_door::OperatorDoor,
    enterprise: Option<&Arc<crate::enterprise_identity::EnterpriseRuntime>>,
) -> Result<(), String> {
    let verifier: Arc<dyn OperatorVerifier> = match enterprise {
        Some(runtime) => Arc::new(RuntimeVerifier(Arc::clone(runtime))),
        None => Arc::new(SsoOff),
    };
    door.set_operator_admission(Arc::new(OperatorAdmission::from_env(verifier)?));
    Ok(())
}

/// The target as persisted in a decision row or a receipt. Policy is evaluated on the full
/// canonical target; the durable record of a principal-bearing one (`memory`, `legal_hold`) never
/// names the principal: an erasure must leave that principal in NO row, and the join key (the
/// operation id), not the target text, is what ties a decision to its receipt.
#[must_use]
pub fn durable_target(target: &OperatorTarget) -> String {
    match target.kind() {
        "memory" | "legal_hold" => format!("{}:redacted", target.kind()),
        // An approval id in a denial/receipt is caller-chosen until the store vouches for it:
        // only a fixed-length fingerprint is persisted (the hold's own row names the real id).
        "approval" => {
            use sha2::{Digest as _, Sha256};
            let digest = Sha256::digest(target.id().as_bytes());
            format!("approval:fp-{}", hex::encode(&digest[..8]))
        }
        // A budget subject in an admission or completion row is caller-chosen until the
        // ledger vouches for it: only the fingerprint is persisted (the ledger-vouched decision
        // row alone carries the canonical subject).
        "budget" => {
            use sha2::{Digest as _, Sha256};
            let digest = Sha256::digest(target.id().as_bytes());
            format!("budget:fp-{}", hex::encode(&digest[..8]))
        }
        _ => target.key(),
    }
}
