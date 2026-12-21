//! Story 24.1 (D-24-1-06 A, AC4) — operator admission for the two direct one-shots
//! (`legal-hold-release`, `collective-erase`).
//!
//! A one-shot launched from a shell has no daemon to ask, so it admits itself. BEFORE its first
//! effect (release, `register_spirit`, origin lookup, remote reconciliation, erase) it:
//!
//! 1. identifies the ACTUAL opened store directory ([`StoreIdentity::from_open_dir`]) and
//!    resolves the installer-pinned [`TrustRecord`] for it. A typed [`TrustRefusal`] (including a
//!    reserved override variable present in the launching environment) refuses with its code;
//!    nothing the caller supplied is consulted for trust;
//! 2. reads the caller's CREDENTIALS only (the door bearer from `MAOS_OPERATOR_BEARER_TOKEN` or
//!    the home `control.json`; the identity assertion from the protected file named by
//!    `MAOS_OPERATOR_ASSERTION_FILE`, the CLI's channel) and authenticates them against the
//!    pinned verifier: the bearer by [`TrustRecord::bearer_matches`], an SSO assertion by the
//!    verifier [`TrustRecord::build_sso_identity`] builds, producing an [`OperatorPrincipal`].
//!    Explicit SSO off yields the labelled `single-bearer` and rejects an unexpected assertion;
//! 3. asks [`OperatorAuthorizer::authorize_action`] with the pinned policy (the operator
//!    namespace, [`OperatorPolicy`]); no matching permit denies, no loadable policy is
//!    unavailable;
//! 4. makes the decision durable (`OperatorDecisionRecord` -> approval log) BEFORE any effect.
//!    A failed write is a typed audit failure and the effect never runs; a denial journals its
//!    denial row first.
//!
//! Operator allow is necessary, not sufficient: the caller keeps the placement, team and hold
//! guards that follow admission. The refused child exits with a distinct code per class
//! ([`EXIT_TRUST`], [`EXIT_UNAUTHENTICATED`], [`EXIT_FORBIDDEN`], [`EXIT_UNAVAILABLE`],
//! [`EXIT_AUDIT`], [`EXIT_MALFORMED`]) and prints only the stable code, never a credential.

use maos_control::{OperatorAction, OperatorTarget, TargetError};

/// The installed trust could not be resolved or was caller-selected (`operator_trust_*`).
pub const EXIT_TRUST: i32 = 78;
/// No / invalid / unexpected operator credentials (`operator_credentials_missing`,
/// `operator_bearer_invalid`, `operator_assertion_*`).
pub const EXIT_UNAUTHENTICATED: i32 = 76;
/// Authenticated but denied by the installed policy (`operator_forbidden`,
/// `operator_human_only`).
pub const EXIT_FORBIDDEN: i32 = 77;
/// The pinned verifier or policy cannot answer (`operator_verifier_unavailable`,
/// `operator_policy_unavailable`).
pub const EXIT_UNAVAILABLE: i32 = 75;
/// The decision row could not be made durable (`operator_audit_failed`); no effect ran.
pub const EXIT_AUDIT: i32 = 74;
/// The request has no canonical target (`operator_target_malformed`).
pub const EXIT_MALFORMED: i32 = 65;
/// The effect ran and its result is known, but the attributed completion row could not be made
/// durable (`operator_completion_receipt_missing`). Distinct from every pre-effect refusal above:
/// the operation DID happen and the decision row stands.
pub const EXIT_RECEIPT_MISSING: i32 = 73;
/// A governed one-shot combined with another execution mode (`maos run`, a Host file):
/// `operator_invocation_incompatible`.
pub const EXIT_INVOCATION: i32 = 64;

/// A typed refusal: stable machine code plus the child's exit code. Carries no credential, path
/// or claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    code: String,
    exit: i32,
}

impl Refusal {
    fn new(code: impl Into<String>, exit: i32) -> Self {
        Self {
            code: code.into(),
            exit,
        }
    }

    /// The stable machine code (`operator_forbidden`, `operator_trust_registry_missing`, ...).
    #[must_use]
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The exit code of the refused child.
    #[must_use]
    pub fn exit_code(&self) -> i32 {
        self.exit
    }

    /// Print the typed refusal (stderr line + one JSON line on stdout) and exit the process.
    pub fn emit_and_exit(&self) -> ! {
        eprintln!("maos: {}", self.code);
        println!(
            "{}",
            serde_json::json!({ "admission": "refused", "code": self.code })
        );
        let _ = std::io::Write::flush(&mut std::io::stdout());
        std::process::exit(self.exit)
    }

    /// The effect RAN (`effect` is its receipt) but its attributed completion row is not
    /// durable: print the typed failure carrying the operation id and exit with the distinct
    /// [`EXIT_RECEIPT_MISSING`] code. Never a success, never a retry.
    pub fn emit_receipt_missing_and_exit(
        &self,
        operation_id: &str,
        effect: serde_json::Value,
    ) -> ! {
        eprintln!("maos: {} operation_id={operation_id}", self.code);
        println!(
            "{}",
            serde_json::json!({
                "admission": "completed_receipt_missing",
                "code": self.code,
                "operation_id": operation_id,
                "effect": effect,
            })
        );
        let _ = std::io::Write::flush(&mut std::io::stdout());
        std::process::exit(self.exit)
    }
}

/// The store handed to admission is not a directory the boot holds (replaced, or never locked):
/// an identity that cannot be established is a trust refusal, never a guess.
#[must_use]
pub fn store_unidentifiable() -> Refusal {
    Refusal::new("operator_trust_store_unidentifiable", EXIT_TRUST)
}

/// The request carries no canonical target (a missing, unparsable or unsupported argument, or a
/// target the policy language cannot name). Carries none of the offending text.
#[must_use]
pub fn malformed_target() -> Refusal {
    Refusal::new("operator_target_malformed", EXIT_MALFORMED)
}

/// A governed one-shot was invoked together with another execution mode (`maos run`, a Host
/// file): refused before any decision row or stateful boot.
#[must_use]
pub fn invocation_incompatible() -> Refusal {
    Refusal::new("operator_invocation_incompatible", EXIT_INVOCATION)
}

/// The attributed completion (or a required audit frame) of an effect that ran could not be
/// made durable.
#[must_use]
pub fn receipt_missing() -> Refusal {
    Refusal::new("operator_completion_receipt_missing", EXIT_RECEIPT_MISSING)
}

/// What the one-shot is about to do. Its canonical `(action, target)` is derived from these
/// fields alone (no state lookup), the same value the policy decides on and the effect uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OneShotRequest {
    LegalHoldRelease {
        principal: String,
    },
    CollectiveErase {
        tenant: String,
        pid: u32,
        namespace: String,
        key: String,
    },
}

impl OneShotRequest {
    /// Whether the request names a canonical target: a pure check on the request fields, run
    /// before any state is consulted.
    ///
    /// # Errors
    /// `operator_target_malformed` (exit 65), carrying none of the request's text.
    pub fn validate(&self) -> Result<(), Refusal> {
        self.request().map(|_| ()).map_err(|_| malformed_target())
    }

    fn request(&self) -> Result<(OperatorAction, OperatorTarget), TargetError> {
        match self {
            Self::LegalHoldRelease { principal } => Ok((
                OperatorAction::LegalHoldRelease,
                OperatorTarget::legal_hold(principal)?,
            )),
            Self::CollectiveErase {
                tenant,
                pid,
                namespace,
                key,
            } => Ok((
                OperatorAction::CollectiveErase,
                OperatorTarget::collective(tenant, &pid.to_string(), namespace, key)?,
            )),
        }
    }

    fn intent(&self) -> &'static str {
        match self {
            Self::LegalHoldRelease { .. } => "one-shot legal-hold-release",
            Self::CollectiveErase { .. } => "one-shot collective-erase",
        }
    }

    fn verb(&self) -> &'static str {
        match self {
            Self::LegalHoldRelease { .. } => "legal-hold-release",
            Self::CollectiveErase { .. } => "collective-erase",
        }
    }
}

/// What a one-shot proceeds with once admitted: the authenticated actor and the join key of its
/// durable decision row (the operation id the completion row carries).
#[derive(Debug)]
pub struct Admitted {
    pub principal: maos_domain::ports::OperatorPrincipal,
    pub correlation: String,
}

/// Write the required `collective.operator.erase` audit frame of an ADMITTED erase that already
/// ran, through the FALLIBLE writer: a failed append is the typed incomplete-evidence refusal
/// ([`EXIT_RECEIPT_MISSING`]) the caller answers with its operation id and effect result, never
/// an unwind past that answer.
///
/// # Errors
/// `operator_completion_receipt_missing` when the frame could not be appended.
pub fn record_erase_audit(
    log: &maos_kernel_core::iac::TransparencyLogAdapter,
    spirit_pid: u32,
    payload: &[u8],
) -> Result<[u8; 16], Refusal> {
    log.try_insert_kernel_event_returning_id(
        spirit_pid,
        maos_kernel_core::iac::transparency_log::FrameKind::Decision,
        None,
        "collective.operator.erase",
        payload,
    )
    .map_err(|_| receipt_missing())
}

/// Write the attributed completion row of an ADMITTED one-shot, joined to its decision row by
/// the operation id (`operator.oneshot.<verb>.<operation_id>:<outcome>`). The target is the
/// same durable projection the door writes ([`crate::operator_wiring::durable_target`]), so a
/// legal-hold principal never reaches a row. The log's row writer panics on a write failure
/// (log-before-deliver); that is the "receipt is not durable" condition here and is converted to
/// the typed [`EXIT_RECEIPT_MISSING`] refusal at this boundary.
///
/// # Errors
/// `operator_completion_receipt_missing` when the row could not be appended, or
/// `operator_target_malformed` for a request with no canonical target.
pub fn record_completion(
    log: &maos_kernel_core::iac::TransparencyLogAdapter,
    admitted: &Admitted,
    request: &OneShotRequest,
    spirit_pid: u32,
    outcome: &str,
) -> Result<(), Refusal> {
    let (action, target) = request
        .request()
        .map_err(|_| Refusal::new("operator_target_malformed", EXIT_MALFORMED))?;
    let receipt = serde_json::json!({
        "operation_id": admitted.correlation,
        "verb": request.verb(),
        "outcome": outcome,
        "actor": admitted.principal.key(),
        "action": action.key(),
        "target": crate::operator_wiring::durable_target(&target),
    });
    let bytes = serde_json::to_vec(&receipt)
        .map_err(|_| Refusal::new("operator_completion_receipt_missing", EXIT_RECEIPT_MISSING))?;
    let intent = format!(
        "operator.oneshot.{}.{}:{outcome}",
        request.verb(),
        admitted.correlation
    );
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        log.insert_frame_event(
            maos_kernel_core::iac::transparency_log::FrameKind::TelemetryEvent,
            spirit_pid,
            None,
            &intent,
            &bytes,
            maos_domain::invariants::i3::FrameOrigin::Kernel,
        )
    }))
    .map(|_| ())
    .map_err(|_| Refusal::new("operator_completion_receipt_missing", EXIT_RECEIPT_MISSING))
}

#[cfg(all(feature = "network", unix))]
pub use real::{
    admit, admit_installed, open_verified_log, open_verified_log_with_hook, verify_assertion,
    Authority, Credentials,
};

#[cfg(all(feature = "network", unix))]
mod real {
    use std::fs::File;
    use std::sync::Arc;

    use maos_control::{Admission, OperatorAuthorizer, OperatorPolicyEngine, PolicyOutcome};
    use maos_domain::invariants::i4::ApprovalDecision;
    use maos_domain::ports::{
        BearerAdmission, DecisionStage, OperatorDecisionRecord, OperatorPrincipal,
    };
    use maos_pdp::{OperatorPolicy, OperatorPolicyQuery, OperatorVerdict};

    use super::{
        Admitted, OneShotRequest, Refusal, EXIT_AUDIT, EXIT_FORBIDDEN, EXIT_MALFORMED, EXIT_TRUST,
        EXIT_UNAUTHENTICATED, EXIT_UNAVAILABLE,
    };
    use crate::enterprise_identity::{
        DiscoveryWiring, EnterpriseConfig, EnterpriseRuntime, OperatorVerifyFailure,
    };
    use crate::operator_trust::{
        OperatorTrust, SsoTrust, StoreIdentity, TrustRecord, TrustRefusal,
    };

    #[cfg(feature = "online-adapters")]
    fn discovery_wiring() -> Result<DiscoveryWiring, crate::enterprise_identity::SsoDownReason> {
        let declarations = crate::outbound_io::declarations_from_env().map_err(|_| {
            crate::enterprise_identity::SsoDownReason::Outbound(
                "sso_discovery_declarations_invalid",
            )
        })?;
        Ok(DiscoveryWiring::production(&declarations))
    }

    #[cfg(not(feature = "online-adapters"))]
    fn discovery_wiring() -> Result<DiscoveryWiring, crate::enterprise_identity::SsoDownReason> {
        Err(crate::enterprise_identity::SsoDownReason::DiscoveryUnsupportedBuild)
    }

    /// The caller-supplied proof. Credentials only: nothing here selects trust. `Debug` is
    /// redacted.
    #[derive(Clone, Default)]
    pub struct Credentials {
        /// The door bearer.
        pub bearer: Option<String>,
        /// One compact-JWT identity assertion.
        pub assertion: Option<String>,
    }

    impl std::fmt::Debug for Credentials {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("Credentials(<redacted>)")
        }
    }

    impl Credentials {
        /// The CLI's credential channels: the bearer from `MAOS_OPERATOR_BEARER_TOKEN` (else the
        /// home `control.json` token) and the assertion from the protected file named by
        /// `MAOS_OPERATOR_ASSERTION_FILE`.
        ///
        /// # Errors
        /// `operator_bearer_invalid` for a non-UTF-8 bearer and `operator_assertion_invalid`
        /// for an unreadable/ambiguous assertion file. Neither carries the value.
        pub fn from_environment() -> Result<Self, Refusal> {
            use maos_cli::door_client::{resolve_assertion, ENV_TOKEN};
            let bearer = match std::env::var_os(ENV_TOKEN) {
                Some(value) if !value.is_empty() => {
                    Some(value.into_string().map_err(|_| {
                        Refusal::new("operator_bearer_invalid", EXIT_UNAUTHENTICATED)
                    })?)
                }
                _ => match maos_domain::operator_door::maos_home() {
                    Ok(Some(home)) => maos_domain::operator_door::ControlFile::load(
                        &maos_domain::operator_door::control_file_path(&home),
                    )
                    .ok()
                    .map(|control| control.token),
                    _ => None,
                },
            };
            let assertion = resolve_assertion(None)
                .map_err(|_| Refusal::new("operator_assertion_invalid", EXIT_UNAUTHENTICATED))?
                .map(|assertion| assertion.expose().to_owned());
            Ok(Self { bearer, assertion })
        }
    }

    fn trust_refusal(refusal: &TrustRefusal) -> Refusal {
        Refusal::new(refusal.code(), EXIT_TRUST)
    }

    /// Authenticate `credentials` against the PINNED verifier.
    fn authenticate(
        record: &TrustRecord,
        credentials: &Credentials,
    ) -> Result<OperatorPrincipal, Refusal> {
        let unauthenticated = |code: &str| Refusal::new(code, EXIT_UNAUTHENTICATED);
        let bearer = credentials
            .bearer
            .as_deref()
            .ok_or_else(|| unauthenticated("operator_credentials_missing"))?;
        if !record.bearer_matches(bearer.as_bytes()) {
            return Err(unauthenticated("operator_bearer_invalid"));
        }
        match record.sso() {
            SsoTrust::Off => {
                if credentials.assertion.is_some() {
                    return Err(unauthenticated("operator_assertion_unexpected"));
                }
                Ok(OperatorPrincipal::single_bearer(
                    BearerAdmission::after_constant_time_match(),
                ))
            }
            SsoTrust::On(_) => {
                let assertion = credentials
                    .assertion
                    .as_deref()
                    .ok_or_else(|| unauthenticated("operator_assertion_required"))?;
                let port = record
                    .build_sso_identity(&discovery_wiring)
                    .map_err(|_| Refusal::new("operator_verifier_unavailable", EXIT_UNAVAILABLE))?
                    .ok_or_else(|| {
                        Refusal::new("operator_verifier_unavailable", EXIT_UNAVAILABLE)
                    })?;
                verify_assertion(port, assertion)
            }
        }
    }

    /// Verify one assertion on `port` and map the TYPED verdict: a verifier that cannot be
    /// consulted (down, unhealthy, key material or clock unavailable, including after a passing
    /// start-up check) is `operator_verifier_unavailable` (exit 75); every other refusal is
    /// `operator_assertion_invalid` (exit 76). The class comes from the verifier's error
    /// variants, never from message wording.
    ///
    /// # Errors
    /// A typed [`Refusal`].
    pub fn verify_assertion(
        port: Arc<dyn maos_domain::ports::IdentityAssertionPort>,
        assertion: &str,
    ) -> Result<OperatorPrincipal, Refusal> {
        let runtime = EnterpriseRuntime::from_ports(
            EnterpriseConfig::empty().with_sso_available(),
            Some(port),
            None,
            None,
            None,
            None,
            None,
            0,
        );
        match runtime.verify_operator_assertion(assertion, &[]) {
            Ok(Some(principal)) => Ok(principal),
            Ok(None) | Err(OperatorVerifyFailure::Unavailable) => Err(Refusal::new(
                "operator_verifier_unavailable",
                EXIT_UNAVAILABLE,
            )),
            Err(OperatorVerifyFailure::Invalid) => Err(Refusal::new(
                "operator_assertion_invalid",
                EXIT_UNAUTHENTICATED,
            )),
        }
    }

    /// The store whose authority one-shot uses: the directory handle the process actually
    /// opened, the database artifact inside it, and (an erase only) the configured collective
    /// backend connection string. None of it is trust: the installed record pins all of it.
    pub struct Authority<'a> {
        pub dir: &'a File,
        pub database: &'a std::ffi::OsStr,
        pub backend_uri: Option<&'a str>,
    }

    /// Admit one one-shot request. `authority.dir` is the directory handle the process actually
    /// opened; `resolve` maps it (and its artifact) to its installer-pinned trust (production:
    /// the installed registry); an erase's backend is compared with the pin before any
    /// credential is read; `credentials` is read only after trust resolves; `journal` makes one
    /// decision row durable.
    ///
    /// # Errors
    /// A typed [`Refusal`]; the caller must exit with it before any effect.
    pub fn admit(
        authority: &Authority<'_>,
        resolve: &dyn Fn(&StoreIdentity) -> Result<TrustRecord, TrustRefusal>,
        credentials: &dyn Fn() -> Result<Credentials, Refusal>,
        request: &OneShotRequest,
        correlation_prefix: &str,
        journal: &dyn Fn(ApprovalDecision) -> Result<(), String>,
    ) -> Result<Admitted, Refusal> {
        let identity = StoreIdentity::from_open_dir(authority.dir)
            .map_err(|r| trust_refusal(&r))?
            .with_database(std::path::Path::new(authority.database));
        let record = resolve(&identity).map_err(|r| trust_refusal(&r))?;
        if let (OneShotRequest::CollectiveErase { .. }, Some(backend)) =
            (request, authority.backend_uri)
        {
            record
                .verify_backend(backend)
                .map_err(|r| trust_refusal(&r))?;
        }
        let principal = authenticate(&record, &credentials()?)?;

        let policy = OperatorPolicy::with_policy(record.policy_text())
            .map(Arc::new)
            .map_err(|_| Refusal::new("operator_policy_unavailable", EXIT_UNAVAILABLE))?;
        let engine: Arc<dyn OperatorPolicyEngine> = Arc::new(
            move |principal: &OperatorPrincipal,
                  action: maos_control::OperatorAction,
                  target: &maos_control::OperatorTarget| {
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
            },
        );
        let authorizer = OperatorAuthorizer::new(engine, correlation_prefix)
            .map_err(|_| Refusal::new("operator_target_malformed", EXIT_MALFORMED))?;
        let (action, target) = request
            .request()
            .map_err(|_| Refusal::new("operator_target_malformed", EXIT_MALFORMED))?;

        let record_row = |allowed: bool, join: &str, target_key: &str, action_key: &str| {
            let row = OperatorDecisionRecord::new(
                &principal,
                action_key,
                target_key,
                request.intent(),
                DecisionStage::PolicyAdmission,
                allowed,
                join,
            )
            .map_err(|_| Refusal::new("operator_audit_failed", EXIT_AUDIT))?;
            journal(row.to_approval_decision())
                .map_err(|_| Refusal::new("operator_audit_failed", EXIT_AUDIT))
        };

        match authorizer.authorize_action(&principal, action, target) {
            Admission::Permit {
                action,
                target,
                correlation,
            } => {
                record_row(
                    true,
                    &correlation,
                    &crate::operator_wiring::durable_target(&target),
                    action.key(),
                )?;
                Ok(Admitted {
                    principal,
                    correlation,
                })
            }
            Admission::Deny {
                reason,
                action,
                target,
            } => {
                let join = format!("{correlation_prefix}-denied");
                record_row(
                    false,
                    &join,
                    &crate::operator_wiring::durable_target(&target),
                    action.key(),
                )?;
                Err(Refusal::new(reason.code(), EXIT_FORBIDDEN))
            }
            Admission::Unavailable => Err(Refusal::new(
                "operator_policy_unavailable",
                EXIT_UNAVAILABLE,
            )),
            Admission::Malformed(_) => {
                Err(Refusal::new("operator_target_malformed", EXIT_MALFORMED))
            }
        }
    }

    /// [`admit`] on the production sources: `store_dir` is the directory handle the process
    /// ACTUALLY holds for the store whose authority the effect uses (the boot's lock-set handle,
    /// never a reopened pathname), `database` names the artifact the effect uses inside it,
    /// `backend_uri` is the configured collective backend (an erase only), trust is
    /// [`OperatorTrust::resolve`] (the installed registry, no override) and credentials are
    /// [`Credentials::from_environment`].
    ///
    /// # Errors
    /// A typed [`Refusal`].
    pub fn admit_installed(
        store_dir: &File,
        database: &std::ffi::OsStr,
        backend_uri: Option<&str>,
        request: &OneShotRequest,
        boot_nonce: u64,
        journal: &dyn Fn(ApprovalDecision) -> Result<(), String>,
    ) -> Result<Admitted, Refusal> {
        admit(
            &Authority {
                dir: store_dir,
                database,
                backend_uri,
            },
            &OperatorTrust::resolve,
            &Credentials::from_environment,
            request,
            &format!("oneshot.{boot_nonce:x}"),
            journal,
        )
    }

    /// Open the artifact relative to the held directory without following a final symlink.
    /// Keep the descriptor alive across the SQLite open so its inode cannot be recycled.
    fn artifact_identity(
        dir: &File,
        name: &std::ffi::OsStr,
    ) -> Result<(File, (u64, u64)), Refusal> {
        use rustix::fs::{fstat, openat, FileType, Mode, OFlags};
        let replaced = || Refusal::new("operator_trust_artifact_replaced", EXIT_TRUST);
        let mut parts = std::path::Path::new(name).components();
        if !matches!(
            (parts.next(), parts.next()),
            (Some(std::path::Component::Normal(_)), None)
        ) {
            return Err(replaced());
        }
        let fd = openat(
            dir,
            name,
            OFlags::RDWR | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::from_raw_mode(0o666),
        )
        .map_err(|_| replaced())?;
        let stat = fstat(&fd).map_err(|_| replaced())?;
        if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
            return Err(replaced());
        }
        #[allow(clippy::unnecessary_cast)]
        Ok((fd.into(), (stat.st_dev as u64, stat.st_ino as u64)))
    }

    type Snapshot = std::collections::HashSet<(i32, u64, u64)>;

    #[derive(Clone, Copy)]
    struct Artifact<'a> {
        dir: &'a File,
        name: &'a std::ffi::OsStr,
        identity: (u64, u64),
    }

    struct StageSequence {
        next: Option<maos_iac::adapter::transparency_log::OpenStage>,
        same: bool,
    }

    impl StageSequence {
        fn new(same: bool) -> Self {
            Self {
                next: Some(maos_iac::adapter::transparency_log::OpenStage::BeforeMainOpen),
                same,
            }
        }

        fn advance(
            &mut self,
            stage: maos_iac::adapter::transparency_log::OpenStage,
        ) -> Result<(), Refusal> {
            use maos_iac::adapter::transparency_log::OpenStage::*;
            if self.next != Some(stage) {
                return Err(Refusal::new("operator_trust_artifact_replaced", EXIT_TRUST));
            }
            self.next = match stage {
                BeforeMainOpen => Some(AfterMainOpen),
                AfterMainOpen if self.same => Some(AfterInit),
                AfterMainOpen => Some(BeforeGlobalAttach),
                BeforeGlobalAttach => Some(AfterGlobalAttach),
                AfterGlobalAttach => Some(AfterInit),
                AfterInit => None,
            };
            Ok(())
        }
    }

    fn snapshot_at(proc_dir: &std::path::Path) -> Result<Snapshot, Refusal> {
        use std::os::unix::fs::MetadataExt;
        let replaced = || Refusal::new("operator_trust_artifact_replaced", EXIT_TRUST);
        let mut found = Snapshot::new();
        for entry in std::fs::read_dir(proc_dir).map_err(|_| replaced())? {
            let entry = entry.map_err(|_| replaced())?;
            let fd = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<i32>().ok())
                .filter(|n| *n >= 0)
                .ok_or_else(replaced)?;
            match std::fs::metadata(entry.path()) {
                Ok(meta) => {
                    found.insert((fd, meta.dev(), meta.ino()));
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err(replaced()),
            }
        }
        Ok(found)
    }

    fn attribute(
        before: &Snapshot,
        artifact: Artifact<'_>,
        other: Artifact<'_>,
    ) -> Result<(), Refusal> {
        use std::os::unix::fs::MetadataExt;
        let replaced = || Refusal::new("operator_trust_artifact_replaced", EXIT_TRUST);
        let artifacts = [artifact, other];
        let directories = [
            artifact.dir.metadata().map_err(|_| replaced())?,
            other.dir.metadata().map_err(|_| replaced())?,
        ];
        let mut main_found = false;
        for entry in std::fs::read_dir("/proc/self/fd").map_err(|_| replaced())? {
            let entry = entry.map_err(|_| replaced())?;
            let fd = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<i32>().ok())
                .filter(|n| *n >= 0)
                .ok_or_else(replaced)?;
            let meta = match std::fs::metadata(entry.path()) {
                Ok(meta) => meta,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => return Err(replaced()),
            };
            if before.contains(&(fd, meta.dev(), meta.ino())) || !meta.is_file() {
                continue;
            }
            let target = match std::fs::read_link(entry.path()) {
                Ok(target) => target,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => return Err(replaced()),
            };
            let basename = target.file_name().ok_or_else(replaced)?;
            let file_id = (meta.dev(), meta.ino());
            let sidecar = |name: &std::ffi::OsStr| {
                ["-wal", "-shm", "-journal"].iter().any(|suffix| {
                    let mut candidate = name.to_os_string();
                    candidate.push(suffix);
                    basename == candidate
                })
            };
            if !artifacts
                .iter()
                .any(|a| a.identity == file_id || sidecar(a.name))
            {
                return Err(replaced());
            }
            let parent =
                std::fs::metadata(target.parent().ok_or_else(replaced)?).map_err(|_| replaced())?;
            let parent_id = (parent.dev(), parent.ino());
            let mut allowed = false;
            for (index, candidate) in artifacts.iter().enumerate() {
                let dir = &directories[index];
                if parent_id != (dir.dev(), dir.ino()) {
                    continue;
                }
                let exact = basename == candidate.name;
                if (exact && file_id == candidate.identity)
                    || (!exact && (file_id == candidate.identity || sidecar(candidate.name)))
                {
                    allowed = true;
                    if index == 0 && exact {
                        main_found = true;
                    }
                }
            }
            if !allowed {
                return Err(replaced());
            }
        }
        if !main_found {
            return Err(replaced());
        }
        Ok(())
    }

    /// Check both the held directory's artifact and the directory reached by SQLite's path.
    fn verify_artifact_path(
        dir: &File,
        path: &std::path::Path,
        name: &std::ffi::OsStr,
        identity: (u64, u64),
    ) -> Result<(), Refusal> {
        use rustix::fs::{statat, AtFlags, FileType};
        use std::os::unix::fs::MetadataExt;
        let replaced = || Refusal::new("operator_trust_artifact_replaced", EXIT_TRUST);
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(std::path::Path::new("."));
        let held_parent = dir.metadata().map_err(|_| replaced())?;
        let path_parent = std::fs::metadata(parent).map_err(|_| replaced())?;
        if (held_parent.dev(), held_parent.ino()) != (path_parent.dev(), path_parent.ino()) {
            return Err(replaced());
        }
        let stat = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).map_err(|_| replaced())?;
        #[allow(clippy::unnecessary_cast)]
        if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile
            || (stat.st_dev as u64, stat.st_ino as u64) != identity
        {
            return Err(replaced());
        }
        Ok(())
    }

    /// Bind new descriptors on the artifact basenames to the held files and directories before
    /// application initialization writes. SQLite recovery during open or attach may itself write
    /// the file found at that name before verification. A directory writer can plant a hot
    /// journal, replace sidecars, or coordinate directory renames between SQLite's open and the
    /// parent-identity read. The latter is detected only if visible at the check, not eliminated.
    /// A directory writer may also rename an impostor under a recognized sidecar name in a held
    /// directory. A new unrelated regular-file descriptor during the check causes a retryable
    /// trust refusal; pre-existing descriptors and newly opened non-regular descriptors do not.
    /// These are directory-writer trust boundaries (ADR-055, ADR-062). This is not attribution to
    /// SQLite: a hostile thread inside this process can manipulate descriptors and is outside
    /// this boundary.
    ///
    /// # Errors
    /// A typed [`Refusal`]: `operator_trust_artifact_replaced`, or `operator_audit_failed` when
    /// the log itself cannot be opened.
    pub fn open_verified_log(
        audit_dir: &File,
        audit_path: &std::path::Path,
        global_dir: &File,
        global_path: &std::path::Path,
        boot_nonce: u64,
        between: &dyn Fn(),
    ) -> Result<maos_kernel_core::iac::TransparencyLogAdapter, Refusal> {
        open_verified_log_with_hook(
            audit_dir,
            audit_path,
            global_dir,
            global_path,
            boot_nonce,
            between,
            &mut |_| {},
        )
    }

    /// Test seam for the binding stages.
    #[doc(hidden)]
    pub fn open_verified_log_with_hook(
        audit_dir: &File,
        audit_path: &std::path::Path,
        global_dir: &File,
        global_path: &std::path::Path,
        boot_nonce: u64,
        between: &dyn Fn(),
        hook: &mut dyn FnMut(maos_iac::adapter::transparency_log::OpenStage),
    ) -> Result<maos_kernel_core::iac::TransparencyLogAdapter, Refusal> {
        use maos_iac::adapter::transparency_log::{AuditError, OpenStage};
        let replaced = || Refusal::new("operator_trust_artifact_replaced", EXIT_TRUST);
        let name_of = |path: &std::path::Path| {
            path.file_name()
                .map(std::ffi::OsStr::to_owned)
                .ok_or_else(replaced)
        };
        let audit_name = name_of(audit_path)?;
        let global_name = name_of(global_path)?;
        let (_audit_fd, audit_id) = artifact_identity(audit_dir, &audit_name)?;
        let (_global_fd, global_id) = artifact_identity(global_dir, &global_name)?;
        between();
        verify_artifact_path(audit_dir, audit_path, &audit_name, audit_id)?;
        verify_artifact_path(global_dir, global_path, &global_name, global_id)?;
        let mut audit_before = Snapshot::new();
        let mut global_before = Snapshot::new();
        let audit_artifact = Artifact {
            dir: audit_dir,
            name: &audit_name,
            identity: audit_id,
        };
        let global_artifact = Artifact {
            dir: global_dir,
            name: &global_name,
            identity: global_id,
        };
        let same = audit_id == global_id;
        let mut sequence = StageSequence::new(same);
        let mut bind = |stage| -> Result<(), String> {
            sequence
                .advance(stage)
                .map_err(|_| "artifact binding refused".to_owned())?;
            if !matches!(
                stage,
                OpenStage::BeforeMainOpen | OpenStage::BeforeGlobalAttach
            ) {
                hook(stage);
            }
            let result = match stage {
                OpenStage::BeforeMainOpen => {
                    snapshot_at(std::path::Path::new("/proc/self/fd")).map(|s| audit_before = s)
                }
                OpenStage::AfterMainOpen => {
                    attribute(&audit_before, audit_artifact, global_artifact)
                }
                OpenStage::BeforeGlobalAttach => {
                    snapshot_at(std::path::Path::new("/proc/self/fd")).map(|s| global_before = s)
                }
                OpenStage::AfterGlobalAttach => {
                    attribute(&global_before, global_artifact, audit_artifact)
                }
                OpenStage::AfterInit => attribute(&audit_before, audit_artifact, global_artifact)
                    .and_then(|()| {
                        if same {
                            Ok(())
                        } else {
                            attribute(&global_before, global_artifact, audit_artifact)
                        }
                    }),
            };
            result.map_err(|_| "artifact binding refused".to_owned())?;
            if stage == OpenStage::BeforeGlobalAttach {
                verify_artifact_path(global_dir, global_path, &global_name, global_id)
                    .map_err(|_| "artifact binding refused".to_owned())?;
            }
            if matches!(
                stage,
                OpenStage::BeforeMainOpen | OpenStage::BeforeGlobalAttach
            ) {
                hook(stage);
            }
            Ok(())
        };
        let result =
            maos_kernel_core::iac::TransparencyLogAdapter::open_with_global_legal_holds_bound(
                audit_path,
                global_path,
                same,
                boot_nonce,
                &mut bind,
            );
        drop(bind);
        if result.is_ok() && sequence.next.is_some() {
            return Err(replaced());
        }
        if matches!(&result, Err(AuditError::SqliteWriteFatal(_)))
            && sequence.next == Some(OpenStage::AfterGlobalAttach)
            && verify_artifact_path(global_dir, global_path, &global_name, global_id).is_err()
        {
            return Err(replaced());
        }
        result.map_err(|error| match error {
            AuditError::ArtifactBinding(_) => replaced(),
            _ => Refusal::new("operator_audit_failed", EXIT_AUDIT),
        })
    }

    #[cfg(test)]
    #[test]
    fn snapshot_refuses_unavailable_or_non_numeric_entries() {
        let dir = tempfile::tempdir().unwrap();
        assert!(snapshot_at(&dir.path().join("missing")).is_err());
        std::fs::write(dir.path().join("not-a-fd"), b"").unwrap();
        assert!(snapshot_at(dir.path()).is_err());
    }

    #[cfg(test)]
    #[test]
    fn binding_stage_sequence_rejects_missing_repeated_and_unexpected_stages() {
        use maos_iac::adapter::transparency_log::OpenStage::*;
        let mut distinct = StageSequence::new(false);
        assert!(distinct.advance(BeforeMainOpen).is_ok());
        assert!(distinct.advance(AfterMainOpen).is_ok());
        assert!(distinct.advance(AfterInit).is_err());
        assert!(distinct.advance(BeforeGlobalAttach).is_ok());
        assert!(distinct.advance(BeforeGlobalAttach).is_err());
        assert!(distinct.advance(AfterGlobalAttach).is_ok());
        assert!(distinct.advance(AfterInit).is_ok());
        assert!(distinct.advance(AfterInit).is_err());
        let mut same = StageSequence::new(true);
        assert!(same.advance(BeforeMainOpen).is_ok());
        assert!(same.advance(AfterMainOpen).is_ok());
        assert!(same.advance(BeforeGlobalAttach).is_err());
        assert!(same.advance(AfterInit).is_ok());
    }
}

/// Builds without the installed-trust machinery (`network` + unix) cannot authenticate an
/// operator, so they refuse the one-shots outright rather than run them unadmitted.
#[cfg(not(all(feature = "network", unix)))]
pub fn admit_installed(
    _store_dir: &std::fs::File,
    _database: &std::ffi::OsStr,
    _backend_uri: Option<&str>,
    _request: &OneShotRequest,
    _boot_nonce: u64,
    _journal: &dyn Fn(maos_domain::invariants::i4::ApprovalDecision) -> Result<(), String>,
) -> Result<Admitted, Refusal> {
    Err(Refusal::new("operator_trust_unavailable_build", EXIT_TRUST))
}

/// See the `network` + unix implementation: unavailable builds refuse.
#[cfg(not(all(feature = "network", unix)))]
pub fn open_verified_log(
    _audit_dir: &std::fs::File,
    _audit_path: &std::path::Path,
    _global_dir: &std::fs::File,
    _global_path: &std::path::Path,
    _boot_nonce: u64,
    _between: &dyn Fn(),
) -> Result<maos_kernel_core::iac::TransparencyLogAdapter, Refusal> {
    Err(Refusal::new("operator_trust_unavailable_build", EXIT_TRUST))
}
