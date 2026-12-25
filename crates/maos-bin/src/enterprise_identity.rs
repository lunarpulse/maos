//! Enterprise identity / at-rest / SIEM composition-root runtime (Story 11.4c).
//!
//! REAL adapter wiring (not a posture stub). When an enterprise integration is
//! configured AND healthy, the runtime routes through the real out-of-kernel
//! adapters:
//! - **SSO** — `maos_sso::OidcVerifier` (real JWKS signature verify + claim
//!   enforcement). A verified assertion is REQUIRED before issuance under the
//!   SSO posture, and an out-of-kernel `identity.asserted` (kind 30) provenance
//!   row is persisted to the Transparency Log.
//! - **KMS** — `maos_secrets` envelope AEAD via `seal_at_rest_opt`. Sealed rows
//!   are real ciphertext (not passthrough plaintext). The `identity.asserted`
//!   row above is plain JSON and is NOT sealed by Story 23-8:
//!   `EnterpriseRuntime::seal_row_at_rest` has no production caller.
//! - **SIEM** — the legacy local-file append or syslog over TLS; both project
//!   redacted audit rows. The network sink advances a durable cursor.
//!
//! Zero config preserves the v1.5 byte-identical posture (no SSO gate, Option-A
//! plaintext rows, no SIEM forwarding). A configured-but-unavailable subsystem
//! is detected at construction (env present but adapter unbuildable / unhealthy)
//! AND re-checked at call time (`is_healthy`), failing closed per subsystem
//! instead of silently falling open (D10 / Grumbal).
//!
//! This module is `network`-gated and stays OUT of `api.rs` — it is a
//! composition-root concern, not a kernel-core adapter (keeps
//! `check-composition-root-completeness` green). It touches no kernel-core
//! surface (L1): the principal never welds into the frozen `CapabilityToken`,
//! and `identity.asserted` is written through the composition-root
//! [`append_identity_asserted`] helper below — a raw kind-30 row, not a kernel
//! `FrameKind` variant. The helper lives HERE (the writer side), not in the
//! read-only `maos-audit` crate (Story 9.2 Decision A.2 / `maos-audit-read-only`
//! gate).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use maos_audit::AuditError;
pub use maos_audit::AuditFilter;
use maos_domain::outbound::ResolveHost;
#[cfg(feature = "online-adapters")]
use maos_domain::outbound::{Allowance, OutboundPolicy};
use maos_domain::outbound_declaration::{Declarations, OutboundClass};
use maos_domain::ports::identity_assertion::KeyFreshness;
#[cfg(feature = "online-adapters")]
use maos_domain::ports::KmsError;
use maos_domain::ports::{
    AuthenticatedPrincipal, CryptoProvider, IdentityAssertionPort, KeyManagementPort,
    SiemProjectionPort,
};
use maos_iac::adapter::transparency_log::{open_log_connection, LogRole};
use maos_loom_lite::seal::AtRestSeal;
use maos_secrets::{seal_at_rest_opt, LocalMasterKeyKms};
#[cfg(feature = "online-adapters")]
use maos_siem::cursor::{CursorRename, CursorStore};
#[cfg(feature = "online-adapters")]
use maos_siem::export::{run_tick_live, BatchSink, IdleGuard};
use maos_siem::{
    export_report_from_tl, forward_to_file_with_port, SiemExporter, Tick, SIEM_GAP_RETIRE_INTENT,
};
use maos_sso::{OidcAlgorithm, OidcVerifier};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubsystemState {
    Disabled,
    Available,
    ConfiguredDown,
}

impl SubsystemState {
    fn configured(self) -> bool {
        !matches!(self, Self::Disabled)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnterpriseConfig {
    sso: SubsystemState,
    kms: SubsystemState,
    siem: SubsystemState,
}

impl EnterpriseConfig {
    pub fn empty() -> Self {
        Self {
            sso: SubsystemState::Disabled,
            kms: SubsystemState::Disabled,
            siem: SubsystemState::Disabled,
        }
    }

    /// Coarse env-presence probe. `EnterpriseRuntime::from_env` performs the
    /// REAL adapter construction + health check and may demote a probed
    /// `Available` to `ConfiguredDown`.
    pub fn from_env() -> Self {
        let mut config = Self::empty();
        if any_env_with_prefix("MAOS_SSO_") {
            config.sso = SubsystemState::Available;
        }
        if any_env_with_prefix("MAOS_KMS_") {
            config.kms = SubsystemState::Available;
        }
        if any_env_with_prefix("MAOS_SIEM_") {
            config.siem = SubsystemState::Available;
        }
        config
    }

    pub fn with_sso_down(mut self) -> Self {
        self.sso = SubsystemState::ConfiguredDown;
        self
    }

    pub fn with_kms_down(mut self) -> Self {
        self.kms = SubsystemState::ConfiguredDown;
        self
    }

    pub fn with_siem_down(mut self) -> Self {
        self.siem = SubsystemState::ConfiguredDown;
        self
    }

    /// Story 13.5a — declare a subsystem `Available` without probing process
    /// env. `from_env` is the production prober; the composition-root daemon
    /// proof needs "Available + this exact injected port" without mutating a
    /// shared test binary's environment.
    pub fn with_sso_available(mut self) -> Self {
        self.sso = SubsystemState::Available;
        self
    }

    /// Story 13.5a — see [`Self::with_sso_available`].
    pub fn with_kms_available(mut self) -> Self {
        self.kms = SubsystemState::Available;
        self
    }

    /// Story 13.5a — see [`Self::with_sso_available`].
    pub fn with_siem_available(mut self) -> Self {
        self.siem = SubsystemState::Available;
        self
    }

    pub fn sso_configured(&self) -> bool {
        self.sso.configured()
    }

    pub fn kms_configured(&self) -> bool {
        self.kms.configured()
    }

    pub fn siem_configured(&self) -> bool {
        self.siem.configured()
    }
}

pub struct EnterpriseRuntime {
    config: EnterpriseConfig,
    identity_port: Option<Arc<dyn IdentityAssertionPort>>,
    kms_port: Option<Arc<dyn KeyManagementPort>>,
    siem_port: Option<Arc<dyn SiemProjectionPort>>,
    /// Injected crypto provider (the same `Arc<dyn CryptoProvider>` the daemon
    /// holds for sealed-export). `None` on the test/posture `from_config` path.
    crypto: Option<Arc<dyn CryptoProvider>>,
    audit_db_path: Option<PathBuf>,
    siem_sink_path: Option<PathBuf>,
    /// Story 23-4 — the syslog-over-TLS sink `MAOS_SIEM_ENDPOINT` selected (its client
    /// key may still be pending).
    #[cfg(feature = "online-adapters")]
    siem_network: Option<Arc<NetworkSiem>>,
    /// One export tick at a time (the consumer is the only production caller, but a second
    /// concurrent tick would race the cursor), and the process-local watermark of the
    /// pre-23-4 file branch (`MAOS_SIEM_FILE`).
    siem_watermark: std::sync::Mutex<Option<u64>>,
    /// Idle ticks since the last full check (the cheap probe is bounded).
    #[cfg(feature = "online-adapters")]
    siem_idle: IdleGuard,
    /// Test-only cursor rename injection (`with_cursor_rename`); `None` in production.
    #[cfg(feature = "online-adapters")]
    cursor_rename: Option<CursorRename>,
    /// Raised at shutdown: the running export stops at its next step.
    siem_cancel: Arc<std::sync::atomic::AtomicBool>,
    /// Acknowledged batches so far (D-23-4-09 A).
    siem_delivery: tokio::sync::watch::Sender<u64>,
    boot_nonce: u64,
    /// Probe of the external KMS endpoint (`None` for a local master key).
    kms_probe: Option<KmsProbeFn>,
    /// Why SSO was demoted to `ConfiguredDown` at build time (Story 23-2), so
    /// a denial can say which rule refused the configuration.
    sso_down_reason: Option<SsoDownReason>,
    /// The typed reason discovery last failed, named in an issuance denial while the verifier
    /// is unhealthy (Story 23-2 round 2, C8).
    sso_diagnostic: Option<SsoDiagnostic>,
}

impl EnterpriseRuntime {
    /// Test/posture constructor: no real adapters. Use ONLY for the
    /// zero-config / configured-but-down state-machine tests. The `Available`
    /// arms require [`Self::from_env`], which populates the real ports.
    pub fn from_config(config: &EnterpriseConfig) -> Result<Self, EnterpriseFailure> {
        Ok(Self {
            config: config.clone(),
            identity_port: None,
            kms_port: None,
            siem_port: None,
            crypto: None,
            audit_db_path: None,
            siem_sink_path: None,
            #[cfg(feature = "online-adapters")]
            siem_network: None,
            siem_watermark: std::sync::Mutex::new(None),
            #[cfg(feature = "online-adapters")]
            siem_idle: IdleGuard::default(),
            siem_cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            siem_delivery: tokio::sync::watch::channel(0).0,
            boot_nonce: 0,
            #[cfg(feature = "online-adapters")]
            cursor_rename: None,
            kms_probe: None,
            sso_down_reason: None,
            sso_diagnostic: None,
        })
    }

    /// Production constructor: builds the REAL adapters from env and demotes any
    /// subsystem that cannot be built or is unhealthy to `ConfiguredDown`
    /// (runtime-detected, not just a test fixture). The KMS is the one
    /// `configure_kms_from_env` selected at boot (Story 23-8, D-23-8-08 A).
    pub fn from_env(
        crypto: Arc<dyn CryptoProvider>,
        audit_db_path: PathBuf,
        boot_nonce: u64,
        kms: Option<&ConfiguredKms>,
        siem: Option<&ConfiguredSiem>,
        declarations: &maos_domain::outbound_declaration::Declarations,
    ) -> Result<Self, EnterpriseFailure> {
        #[cfg(feature = "online-adapters")]
        let discovery = || Ok(DiscoveryWiring::production(declarations));
        #[cfg(not(feature = "online-adapters"))]
        let discovery = || -> Result<DiscoveryWiring, SsoDownReason> {
            let _ = declarations;
            Err(SsoDownReason::DiscoveryUnsupportedBuild)
        };
        Self::from_env_with(
            &SsoEnv::from_process(),
            &discovery,
            crypto,
            audit_db_path,
            boot_nonce,
            kms,
            siem,
        )
    }

    /// [`Self::from_env`] with the `MAOS_SSO_*` values and the discovery
    /// wiring injected (Story 23-2), so tests drive the real constructor
    /// without mutating the process environment. `discovery` is called only
    /// when a discovery issuer is configured.
    pub fn from_env_with(
        sso_env: &SsoEnv,
        discovery: &dyn Fn() -> Result<DiscoveryWiring, SsoDownReason>,
        crypto: Arc<dyn CryptoProvider>,
        audit_db_path: PathBuf,
        boot_nonce: u64,
        kms: Option<&ConfiguredKms>,
        siem: Option<&ConfiguredSiem>,
    ) -> Result<Self, EnterpriseFailure> {
        let mut config = EnterpriseConfig::from_env();
        if sso_env.any() {
            config = config.with_sso_available();
        }
        let mut identity_port: Option<Arc<dyn IdentityAssertionPort>> = None;
        let mut sso_down_reason: Option<SsoDownReason> = None;
        let mut sso_diagnostic: Option<SsoDiagnostic> = None;
        let mut kms_port: Option<Arc<dyn KeyManagementPort>> = None;
        let mut siem_port: Option<Arc<dyn SiemProjectionPort>> = None;

        if config.sso_configured() {
            match build_sso_wired(sso_env, discovery) {
                Ok((port, diagnostic)) => {
                    identity_port = Some(port);
                    sso_diagnostic = diagnostic;
                }
                Err(reason) => {
                    eprintln!("maos: SSO is configured but down: {reason}");
                    sso_down_reason = Some(reason);
                    config = config.with_sso_down();
                }
            }
        }

        // The KMS is selected and validated at boot (`configure_kms_from_env`);
        // a configured KMS with no adapter here is a latched ConfiguredDown. An
        // endpoint that is unhealthy is NOT demoted: health is per call.
        if config.kms_configured() {
            match kms {
                Some(kms) => kms_port = Some(kms.port()),
                None => config = config.with_kms_down(),
            }
        }

        if config.siem_configured() {
            // The sink is the one `configure_siem_from_env` selected at boot (Story 23-4,
            // D-23-4-12 A); with none selected (`MAOS_SIEM_HOSTNAME` alone) the posture
            // is a latched ConfiguredDown.
            if siem.is_some() {
                siem_port = Some(Arc::new(SiemExporter));
            } else {
                config = config.with_siem_down();
            }
        }

        let mut runtime = Self::from_ports(
            config,
            identity_port,
            kms_port,
            siem_port,
            Some(crypto),
            Some(audit_db_path),
            None,
            boot_nonce,
        );
        runtime.sso_down_reason = sso_down_reason;
        runtime.sso_diagnostic = sso_diagnostic;
        if let Some(siem) = siem.filter(|_| runtime.siem_port.is_some()) {
            runtime = runtime.with_configured_siem(siem);
        }
        Ok(match kms.and_then(ConfiguredKms::probe) {
            Some(probe) => runtime.with_kms_probe(probe),
            None => runtime,
        })
    }

    /// Route the SIEM export to the sink `configure_siem_from_env` selected (Story 23-4).
    #[must_use]
    pub fn with_configured_siem(mut self, siem: &ConfiguredSiem) -> Self {
        self.siem_sink_path = siem.file_path();
        #[cfg(feature = "online-adapters")]
        {
            self.siem_network = siem.network();
        }
        self
    }

    /// Test seam: route the production cursor store's rename through `rename`, so a
    /// pre-rename failure can be injected and later cleared. Production never sets it.
    #[cfg(feature = "online-adapters")]
    #[doc(hidden)]
    #[must_use]
    pub fn with_cursor_rename(mut self, rename: CursorRename) -> Self {
        self.cursor_rename = Some(rename);
        self
    }

    /// Ask a running export to stop at its next step (a bounded read slice, a batch boundary):
    /// shutdown cannot interrupt a blocking thread, so the export looks for this flag itself.
    pub fn cancel_siem_export(&self) {
        self.siem_cancel
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Story 13.5a — port-injection constructor. The production `from_env`
    /// above builds the real adapters and then lands here, so this is not a
    /// zero-caller test seam; the `cohort-a2a-daemon` lifecycle proof reuses it
    /// to drive the SAME governance chain against recording ports with no
    /// external SSO/KMS/SIEM substrate and no process-env mutation.
    #[allow(clippy::too_many_arguments)]
    pub fn from_ports(
        config: EnterpriseConfig,
        identity_port: Option<Arc<dyn IdentityAssertionPort>>,
        kms_port: Option<Arc<dyn KeyManagementPort>>,
        siem_port: Option<Arc<dyn SiemProjectionPort>>,
        crypto: Option<Arc<dyn CryptoProvider>>,
        audit_db_path: Option<PathBuf>,
        siem_sink_path: Option<PathBuf>,
        boot_nonce: u64,
    ) -> Self {
        Self {
            config,
            identity_port,
            kms_port,
            siem_port,
            crypto,
            audit_db_path,
            siem_sink_path,
            #[cfg(feature = "online-adapters")]
            siem_network: None,
            siem_watermark: std::sync::Mutex::new(None),
            #[cfg(feature = "online-adapters")]
            siem_idle: IdleGuard::default(),
            siem_cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            siem_delivery: tokio::sync::watch::channel(0).0,
            boot_nonce,
            #[cfg(feature = "online-adapters")]
            cursor_rename: None,
            kms_probe: None,
            sso_down_reason: None,
            sso_diagnostic: None,
        }
    }

    /// Why SSO is `ConfiguredDown` when the build refused its configuration.
    #[must_use]
    pub fn sso_down_reason(&self) -> Option<&SsoDownReason> {
        self.sso_down_reason.as_ref()
    }

    /// Record why SSO is down (a posture constructor that refused SSO).
    #[must_use]
    pub fn with_sso_down_reason(mut self, reason: SsoDownReason) -> Self {
        self.sso_down_reason = Some(reason);
        self
    }

    /// Story 23-2 (D-23-2-04 A) — verify an assertion a door request carries, at accept. `Ok`
    /// only when SSO is configured, healthy, and the assertion verifies; a Host without SSO
    /// refuses it (nothing could ever use it). Carries no reason: the door never echoes one.
    ///
    /// # Errors
    /// [`crate::directed_task::AssertionRefused`] for every refusal.
    pub fn check_carried_assertion(
        &self,
        assertion: &str,
    ) -> Result<(), crate::directed_task::AssertionRefused> {
        match self.verify_principal_for_issuance(0, assertion) {
            Ok(Some(_)) => Ok(()),
            _ => Err(crate::directed_task::AssertionRefused),
        }
    }

    pub fn is_noop(&self) -> bool {
        !self.config.sso_configured()
            && !self.config.kms_configured()
            && !self.config.siem_configured()
            && self.identity_port.is_none()
            && self.kms_port.is_none()
            && self.siem_port.is_none()
    }

    pub fn sso_configured(&self) -> bool {
        self.config.sso_configured()
    }

    pub fn kms_configured(&self) -> bool {
        self.config.kms_configured()
    }

    pub fn siem_configured(&self) -> bool {
        self.config.siem_configured()
    }

    /// The legacy file forward waits for the first interval or a cohort nudge.
    pub fn uses_legacy_siem_file(&self) -> bool {
        self.siem_sink_path.is_some()
    }

    /// Seal a store row at rest. `Disabled` (no KMS) → byte-identical Option-A
    /// plaintext. `Available` + healthy KMS → real AEAD ciphertext.
    /// `ConfiguredDown` or unhealthy → sealed write REFUSED (never silent
    /// plaintext under an encryption posture — Vex's #1 at-rest defeat).
    pub fn seal_row_at_rest(&self, plaintext: &[u8]) -> Result<Vec<u8>, EnterpriseFailure> {
        match self.config.kms {
            SubsystemState::Disabled => Ok(plaintext.to_vec()),
            SubsystemState::Available => {
                let (kms, crypto) = match (&self.kms_port, &self.crypto) {
                    (Some(k), Some(c)) if k.is_healthy() => (k, c),
                    _ => {
                        return Err(EnterpriseFailure::KmsSealedWriteRefused {
                            reason: "MAOS_KMS_* configured but KMS is unavailable".to_string(),
                        })
                    }
                };
                seal_at_rest_opt(Some(kms.as_ref()), crypto.as_ref(), plaintext).map_err(|e| {
                    EnterpriseFailure::KmsSealedWriteRefused {
                        reason: e.to_string(),
                    }
                })
            }
            SubsystemState::ConfiguredDown => Err(EnterpriseFailure::KmsSealedWriteRefused {
                reason: "MAOS_KMS_* configured but KMS is unavailable".to_string(),
            }),
        }
    }

    /// Verify the SSO assertion for a capability issuance and return the
    /// authenticated principal to the composition root. `Disabled` means no SSO
    /// gate is active and returns `Ok(None)` (byte-identical default). Available
    /// SSO verifies the assertion and returns `Some(principal)`. Configured-down
    /// or verification failure denies issuance fail-closed.
    pub fn verify_principal_for_issuance(
        &self,
        spirit_pid: u32,
        assertion: &str,
    ) -> Result<Option<AuthenticatedPrincipal>, EnterpriseFailure> {
        self.verify_principal(spirit_pid, assertion, true)
            .map(|verified| verified.map(|(principal, _)| principal))
    }

    /// Story 23-2 — [`Self::verify_principal_for_issuance`] for a caller inside a critical
    /// section: the same verdicts, answered from the keys already held and NEVER waiting on
    /// discovery. An unknown `kid` or a stale key set is a denial (the same generic text) and
    /// fires the verifier's non-blocking refresh nudge, so a retry can succeed.
    pub fn verify_principal_for_issuance_no_wait(
        &self,
        spirit_pid: u32,
        assertion: &str,
    ) -> Result<Option<AuthenticatedPrincipal>, EnterpriseFailure> {
        self.verify_principal(spirit_pid, assertion, false)
            .map(|verified| verified.map(|(principal, _)| principal))
    }

    /// Story 23-2 (round 4) — [`Self::verify_principal_for_issuance`] (`wait`) or its no-wait
    /// form, and the [`KeyFreshness`] the verdict rests on (`None` for a static key set, which
    /// never expires or rotates). The caller hands the proof to [`Self::ensure_key_fresh`]
    /// right before it mints.
    pub fn verify_principal_with_freshness(
        &self,
        spirit_pid: u32,
        assertion: &str,
        wait: bool,
    ) -> Result<Option<(AuthenticatedPrincipal, Option<KeyFreshness>)>, EnterpriseFailure> {
        self.verify_principal(spirit_pid, assertion, wait)
    }

    /// Story 24.1 — verify an operator request's assertion and build its [`OperatorPrincipal`]
    /// from the verifier's result alone (never from a deserialized actor claim). `Ok(None)`
    /// only when SSO is explicitly `Disabled` (the caller then decides whether the single
    /// shared bearer applies); configured-but-down SSO and every verification failure are
    /// refusals, never a downgrade. A verifier result without verifier-owned validity is
    /// refused. `allowed_attributes` selects the policy-visible claims; an empty list still
    /// yields full validity. Denial text carries no identity and no assertion bytes.
    ///
    /// # Errors
    /// [`EnterpriseFailure::SsoIssuanceDenied`] for every refusal.
    pub fn verify_operator_principal(
        &self,
        assertion: &str,
        allowed_attributes: &[&str],
        wait: bool,
    ) -> Result<Option<maos_domain::ports::OperatorPrincipal>, EnterpriseFailure> {
        let Some((verified, _freshness)) = self.verify_principal(0, assertion, wait)? else {
            return Ok(None);
        };
        maos_domain::ports::OperatorPrincipal::human_sso(&verified, allowed_attributes)
            .map(Some)
            .map_err(|_| EnterpriseFailure::SsoIssuanceDenied {
                spirit_pid: 0,
                reason: "operator assertion carries no verified validity".to_string(),
            })
    }

    /// Story 24.1 — [`Self::verify_operator_principal`] with a TYPED verdict, always waiting for
    /// the key set. A verifier that cannot be consulted (configured-down SSO, no verifier, an
    /// unhealthy key set, key material that is unavailable or a clock that cannot be read) is
    /// [`OperatorVerifyFailure::Unavailable`]; every other refusal of the assertion is
    /// [`OperatorVerifyFailure::Invalid`]. The class comes from the verifier's own error
    /// variants, never from the wording of a message.
    ///
    /// # Errors
    /// [`OperatorVerifyFailure`] for every refusal.
    pub fn verify_operator_assertion(
        &self,
        assertion: &str,
        allowed_attributes: &[&str],
    ) -> Result<Option<maos_domain::ports::OperatorPrincipal>, OperatorVerifyFailure> {
        use maos_domain::ports::identity_assertion::IdentityError;
        let port = match self.config.sso {
            SubsystemState::Disabled => return Ok(None),
            SubsystemState::ConfiguredDown => return Err(OperatorVerifyFailure::Unavailable),
            SubsystemState::Available => match &self.identity_port {
                Some(port) if port.is_healthy() => port,
                _ => return Err(OperatorVerifyFailure::Unavailable),
            },
        };
        let (verified, _freshness) =
            port.verify_with_freshness(assertion, true)
                .map_err(|error| match error {
                    IdentityError::JwksUnavailable | IdentityError::ClockUnavailable => {
                        OperatorVerifyFailure::Unavailable
                    }
                    _ => OperatorVerifyFailure::Invalid,
                })?;
        maos_domain::ports::OperatorPrincipal::human_sso(&verified, allowed_attributes)
            .map(Some)
            .map_err(|_| OperatorVerifyFailure::Invalid)
    }

    /// Story 23-2 (round 5) — the issuance-point recheck: the key a verification used must still
    /// be published and unexpired. Never waits and holds no discovery lock afterwards; a key set
    /// that expired, or a `kid` retired or replaced since, is a denial with the same generic
    /// text as an unavailable identity provider. A proof the runtime's port cannot validate (no
    /// port, or a port that never issued one such as a static key set) is a bug and is refused
    /// too: a supplied proof fails closed. Residual (item I, accepted by the operator 2026-11-26 as a documented limit): a key retired after
    /// this check and before the token is inserted in the kernel registry is not detected; that
    /// window is the duration of `issue_with_mediation`, not a fixed small time.
    ///
    /// # Errors
    /// [`EnterpriseFailure::SsoIssuanceDenied`] when the proof no longer holds or cannot be
    /// validated.
    pub fn ensure_key_fresh(
        &self,
        spirit_pid: u32,
        proof: &KeyFreshness,
    ) -> Result<(), EnterpriseFailure> {
        match &self.identity_port {
            Some(port) if port.key_still_fresh(proof) => Ok(()),
            _ => Err(self.idp_unavailable(spirit_pid)),
        }
    }

    fn idp_unavailable(&self, spirit_pid: u32) -> EnterpriseFailure {
        let typed = self.sso_diagnostic.as_ref().and_then(|last| last());
        EnterpriseFailure::SsoIssuanceDenied {
            spirit_pid,
            reason: match typed {
                Some(code) => {
                    format!("MAOS_SSO_* configured but identity provider is unavailable: {code}")
                }
                None => "MAOS_SSO_* configured but identity provider is unavailable".to_string(),
            },
        }
    }

    fn verify_principal(
        &self,
        spirit_pid: u32,
        assertion: &str,
        wait: bool,
    ) -> Result<Option<(AuthenticatedPrincipal, Option<KeyFreshness>)>, EnterpriseFailure> {
        let unavailable = || self.idp_unavailable(spirit_pid);
        let denied = |reason: String| EnterpriseFailure::SsoIssuanceDenied { spirit_pid, reason };
        match self.config.sso {
            SubsystemState::Disabled => Ok(None),
            SubsystemState::Available => {
                let Some(port) = &self.identity_port else {
                    return Err(unavailable());
                };
                if wait {
                    if !port.is_healthy() {
                        return Err(unavailable());
                    }
                    return port
                        .verify_with_freshness(assertion, true)
                        .map(Some)
                        .map_err(|e| denied(e.to_string()));
                }
                // No wait: ask the keys held (this also nudges the refresher on a key refusal),
                // and say "unavailable" rather than the bare verdict when the set is unhealthy.
                port.verify_with_freshness(assertion, false)
                    .map(Some)
                    .map_err(|e| {
                        if port.is_healthy() {
                            denied(e.to_string())
                        } else {
                            unavailable()
                        }
                    })
            }
            SubsystemState::ConfiguredDown => Err(EnterpriseFailure::SsoIssuanceDenied {
                spirit_pid,
                reason: match &self.sso_down_reason {
                    Some(why) => {
                        format!("MAOS_SSO_* configured but identity provider is unavailable: {why}")
                    }
                    None => {
                        "MAOS_SSO_* configured but identity provider is unavailable".to_string()
                    }
                },
            }),
        }
    }

    /// Persist the out-of-kernel `identity.asserted` row after the composition
    /// root has allowed the issuance. No-op when audit DB is absent (test/posture
    /// constructor). This deliberately stays outside kernel-core: no token field,
    /// no kernel `FrameKind` mutation.
    pub fn persist_identity_asserted(
        &self,
        spirit_pid: u32,
        principal: &AuthenticatedPrincipal,
        capability_key: &str,
    ) -> Result<(), EnterpriseFailure> {
        let decision_time_ns = now_ns().map_err(|e| EnterpriseFailure::SsoIssuanceDenied {
            spirit_pid,
            reason: format!("system clock unavailable for identity.asserted: {e}"),
        })?;
        if let Some(db) = &self.audit_db_path {
            append_identity_asserted(
                db,
                spirit_pid,
                self.boot_nonce,
                &principal.subject,
                &principal.issuer,
                capability_key,
                decision_time_ns,
            )
            .map_err(|e| EnterpriseFailure::SsoIssuanceDenied {
                spirit_pid,
                reason: format!("identity.asserted persist failed: {e}"),
            })?;
        }
        Ok(())
    }

    /// Backward-compatible convenience for tests and posture probes: verify then
    /// persist without a PDP check. Live capability issuance uses the
    /// composition-root governed wrapper so principal attributes can feed the
    /// PDP before the token is minted.
    pub fn issue_under_principal(
        &self,
        spirit_pid: u32,
        assertion: &str,
        capability_key: &str,
    ) -> Result<(), EnterpriseFailure> {
        if let Some(principal) = self.verify_principal_for_issuance(spirit_pid, assertion)? {
            self.persist_identity_asserted(spirit_pid, &principal, capability_key)?;
        }
        Ok(())
    }

    /// One export tick to the configured SIEM sink.
    ///
    /// `Disabled` → nothing. `Available` with the syslog-over-TLS sink (Story 23-4) →
    /// `maos_siem::export::run_tick_live`: the redacted log is read after the durable cursor
    /// (insertion-id order, the sanctioned reader) and sent in bounded batches; the cursor
    /// moves only after the sink acknowledged a batch. `Available` with the local file sink
    /// (`MAOS_SIEM_FILE`) → the pre-23-4 simple append with its process-local watermark (a
    /// restart re-sends the retained tail; the durable file sink is the later story
    /// `later-siem-file-sink-durability`). Any other outcome, and `ConfiguredDown`, is
    /// `SiemSinkDown` with the reason code and the rows left.
    /// Blocking: callers run it on a blocking thread, never on an async worker.
    pub fn forward_audit_to_siem(&self) -> Result<Tick, EnterpriseFailure> {
        let down = |reason: &'static str| EnterpriseFailure::SiemSinkDown {
            buffered: None,
            reason,
            notes: Vec::new(),
        };
        match self.config.siem {
            SubsystemState::Disabled => Ok(Tick::default()),
            SubsystemState::Available => {
                // One export tick at a time (also the home of the file branch's watermark).
                let mut watermark = self
                    .siem_watermark
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let port = self
                    .siem_port
                    .as_ref()
                    .filter(|port| port.is_healthy())
                    .ok_or(down("siem_sink_unconfigured"))?;
                let db = self
                    .audit_db_path
                    .as_ref()
                    .ok_or(down("siem_sink_unconfigured"))?;
                let tick = match self.export_network(db)? {
                    Some(tick) => tick,
                    None => {
                        let sink = self
                            .siem_sink_path
                            .as_ref()
                            .ok_or(down("siem_sink_unconfigured"))?;
                        forward_file_legacy(db, sink, port.as_ref(), &mut watermark)?
                    }
                };
                if tick.batches > 0 || tick.delivered > 0 {
                    self.siem_delivery
                        .send_modify(|events| *events += tick.batches.max(1) as u64);
                }
                Ok(tick)
            }
            SubsystemState::ConfiguredDown => Err(down("siem_sink_unconfigured")),
        }
    }

    /// The network branch when `MAOS_SIEM_ENDPOINT` selected a sink (refused until its client
    /// key is settled); `None` when the sink is the file sink or the build has no TLS sink.
    fn export_network(&self, db: &Path) -> Result<Option<Tick>, EnterpriseFailure> {
        #[cfg(feature = "online-adapters")]
        if let Some(network) = &self.siem_network {
            let mut sink = network.sink().ok_or(EnterpriseFailure::SiemSinkDown {
                buffered: None,
                reason: "siem_client_key_pending",
                notes: Vec::new(),
            })?;
            return self.run_network_tick(db, &mut sink).map(Some);
        }
        let _ = db;
        Ok(None)
    }

    /// The network branch: a cursor-driven tick over the LIVE log.
    ///
    /// The exporter reads each bounded batch from a live snapshot, releases the WAL
    /// read mark and rechecks the sealed generation before handing the batch to TLS.
    /// No copy is made; SQLite rowids keep insertion order through rotation (ADR-072).
    #[cfg(feature = "online-adapters")]
    fn run_network_tick(
        &self,
        db: &Path,
        sink: &mut dyn BatchSink,
    ) -> Result<Tick, EnterpriseFailure> {
        let store = CursorStore::beside(db, &sink.identity());
        let store = match &self.cursor_rename {
            Some(rename) => store.with_rename(Arc::clone(rename)),
            None => store,
        };
        let boot_nonce = self.boot_nonce;
        sink.set_cancel(Arc::clone(&self.siem_cancel));
        run_tick_live(
            db,
            &store,
            sink,
            &|intent, payload| {
                append_siem_event(db, boot_nonce, intent, &payload)
                    .map_err(|error| error.to_string())
            },
            &self.siem_cancel,
            &self.siem_idle,
        )
        // The tick's completed work (a gap or reset it journaled before the sink failed)
        // travels with the error, so its typed line always prints.
        .map_err(|failure| {
            // Batches acknowledged before the failure are delivered rows too: wake the waiters.
            if failure.tick.batches > 0 {
                self.siem_delivery
                    .send_modify(|events| *events += failure.tick.batches as u64);
            }
            EnterpriseFailure::SiemSinkDown {
                buffered: failure.buffered(),
                reason: failure.code(),
                notes: failure.tick.notes,
            }
        })
    }

    /// Acknowledged batches so far (Story 23-4, D-23-4-09 A): the event the lifecycle proof
    /// waits on instead of sleeping. The file branch counts one event per tick that forwarded.
    #[must_use]
    pub fn siem_delivery_events(&self) -> tokio::sync::watch::Receiver<u64> {
        self.siem_delivery.subscribe()
    }

    /// Build the loom-lite at-rest seal hook from the configured KMS + crypto.
    ///
    /// `None` only when KMS is not configured (loom-lite then writes
    /// byte-identical Option-A plaintext). Whenever KMS IS configured the hook
    /// exists (Story 23-8, D-23-8-07 A): `Available` returns a closure that
    /// seals and fails closed on every write, including when the KMS is down
    /// or unhealthy (`seal_at_rest` checks `is_healthy` per call), and
    /// `ConfiguredDown` (or a missing port) returns a closure that always
    /// refuses. A configured posture therefore never falls back to plaintext.
    pub fn at_rest_seal_hook(&self) -> Option<AtRestSeal> {
        match self.config.kms {
            SubsystemState::Disabled => None,
            SubsystemState::ConfiguredDown => Some(refusing_seal()),
            SubsystemState::Available => match (self.kms_port.clone(), self.crypto.clone()) {
                (Some(kms), Some(crypto)) => Some(Arc::new(move |plaintext: &[u8]| {
                    seal_at_rest_opt(Some(kms.as_ref()), crypto.as_ref(), plaintext)
                        .map_err(|e| e.to_string())
                })),
                _ => Some(refusing_seal()),
            },
        }
    }

    /// KMS is configured but has no usable adapter or crypto provider (a
    /// latched `ConfiguredDown`, or `Available` with nothing behind it). The
    /// cohort daemon refuses to start in this state. An external endpoint that
    /// is merely unhealthy is not this: it recovers by probe.
    pub fn kms_unbuilt(&self) -> bool {
        match self.config.kms {
            SubsystemState::Disabled => false,
            SubsystemState::ConfiguredDown => true,
            SubsystemState::Available => self.kms_port.is_none() || self.crypto.is_none(),
        }
    }

    /// The probe of the external KMS endpoint, when there is one.
    pub fn kms_probe(&self) -> Option<KmsProbeFn> {
        self.kms_probe.clone()
    }

    /// Attach the endpoint probe (`ConfiguredKms::probe`).
    #[must_use]
    pub fn with_kms_probe(mut self, probe: KmsProbeFn) -> Self {
        self.kms_probe = Some(probe);
        self
    }

    /// Spawn the periodic endpoint probe (every [`KMS_PROBE_INTERVAL`]), if the
    /// KMS is an external endpoint. Stopped by `cancel`.
    pub fn spawn_kms_probe_task(
        &self,
        cancel: CancellationToken,
    ) -> Option<tokio::task::JoinHandle<()>> {
        self.kms_probe()
            .map(|probe| spawn_kms_probe(probe, KMS_PROBE_INTERVAL, cancel))
    }
}

/// Story 23-2 — the verifier [`crate::directed_task::DirectedTasks`] checks a door-carried
/// assertion with at accept: this Host's own SSO verifier.
struct RuntimeAssertionCheck(Arc<EnterpriseRuntime>);

impl crate::directed_task::AssertionCheck for RuntimeAssertionCheck {
    fn check(
        &self,
        assertion: &maos_control::Assertion,
    ) -> Result<(), crate::directed_task::AssertionRefused> {
        self.0.check_carried_assertion(assertion.expose())
    }
}

/// Install the carried-assertion check on `tasks`. Without an enterprise runtime nothing is
/// installed, so a task that carries an assertion is refused (`AssertionInvalid`).
pub fn install_assertion_check(
    tasks: &crate::directed_task::DirectedTasks,
    enterprise: Option<&Arc<EnterpriseRuntime>>,
) {
    if let Some(runtime) = enterprise {
        tasks.set_assertion_check(Arc::new(RuntimeAssertionCheck(Arc::clone(runtime))));
    }
}

fn refusing_seal() -> AtRestSeal {
    Arc::new(|_: &[u8]| Err("MAOS_KMS_* configured but KMS is unavailable".to_string()))
}

/// Why an operator's assertion produced no principal ([`EnterpriseRuntime::verify_operator_assertion`]).
/// Carries no identity and no assertion bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperatorVerifyFailure {
    /// The assertion was refused: signature, algorithm, issuer, audience, expiry, malformed.
    Invalid,
    /// The verifier could not be consulted (down, unhealthy, key material or clock missing).
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EnterpriseFailure {
    #[error("SSO issuance denied for spirit_pid {spirit_pid}: {reason}")]
    SsoIssuanceDenied { spirit_pid: u32, reason: String },
    #[error("KMS sealed write refused: {reason}")]
    KmsSealedWriteRefused { reason: String },
    #[error("SIEM sink down ({reason}); {} record(s) buffered", maos_siem::describe_backlog(*buffered))]
    SiemSinkDown {
        /// Rows after the cursor; `None` when the log could not be counted (unknown, not 0).
        buffered: Option<u64>,
        reason: &'static str,
        /// Typed lines (gap, reset) the failed tick completed before it stopped.
        notes: Vec<String>,
    },
}

/// The operator lines of the SIEM export consumer (Story 23-4, AC5): the gap and reset notes
/// of every tick, one line per DISTINCT failure reason (a collector that stays down prints
/// once, not once a minute), one line when the sink answers again, and a summary line per
/// tick that delivered rows. Pure, so the dedupe is testable without a clock or a stderr.
#[derive(Debug, Default)]
pub struct SiemReport {
    last_failure: Option<&'static str>,
}

impl SiemReport {
    /// The lines to print for one tick's `outcome`.
    pub fn lines(&mut self, outcome: &Result<Tick, EnterpriseFailure>) -> Vec<String> {
        let mut lines = Vec::new();
        match outcome {
            Ok(tick) => {
                if self.last_failure.take().is_some() {
                    lines.push("maos: SIEM export is acknowledged again".to_owned());
                }
                lines.extend(tick.notes.iter().map(|note| format!("maos: {note}")));
                if tick.delivered > 0 && tick.batches == 0 {
                    // The pre-23-4 file append: one forward per tick, no acknowledgement.
                    lines.push(format!(
                        "maos: SIEM export forwarded {} record(s) to the localhost sink (Story 11.4c)",
                        tick.delivered
                    ));
                } else if tick.delivered > 0 {
                    lines.push(format!(
                        "maos: SIEM export delivered {} record(s) in {} acknowledged batch(es) (Story 23-4)",
                        tick.delivered, tick.batches
                    ));
                }
            }
            Err(EnterpriseFailure::SiemSinkDown {
                buffered,
                reason,
                notes,
            }) => {
                lines.extend(notes.iter().map(|note| format!("maos: {note}")));
                if self.last_failure != Some(reason) {
                    self.last_failure = Some(reason);
                    lines.push(format!(
                        "maos: SIEM export not acknowledged ({reason}) — {} record(s) \
                         remain in the Transparency Log; operator action may be required",
                        maos_siem::describe_backlog(*buffered)
                    ));
                }
            }
            Err(other) => lines.push(format!("maos: SIEM export failed: {other}")),
        }
        lines
    }
}

/// The pre-23-4 `MAOS_SIEM_FILE` forward: append a live-log snapshot through
/// `forward_to_file_with_port`, filtering by a process-local timestamp watermark.
/// A restart replays the retained tail. Rows stamped at or below the last successful
/// cutoff can be missed if inserted late; a failed partial append can be replayed.
fn forward_file_legacy(
    db: &Path,
    sink: &Path,
    port: &dyn SiemProjectionPort,
    watermark: &mut Option<u64>,
) -> Result<Tick, EnterpriseFailure> {
    let down = |buffered: Option<u64>| EnterpriseFailure::SiemSinkDown {
        buffered,
        reason: "siem_sink_file_io",
        notes: Vec::new(),
    };
    // Sample the legacy epoch-anchored Instant before taking the snapshot. Sampling
    // wall time each tick can skip rows or replay them across a wall-clock step.
    let now_ns = maos_kernel_core::capability::cap_tokens::monotonic_now_ns();
    let mut filter = AuditFilter::default();
    if let Some(since) = *watermark {
        filter.since_ns = Some(since.saturating_add(1));
    }

    // `maos-audit` deliberately accepts only a quiesced database for deterministic
    // redaction/export. A running daemon necessarily owns a live WAL, so take a
    // transactionally consistent SQLite snapshot and export that snapshot within this same
    // daemon lifecycle instead of silently buffering every live record.
    static SNAPSHOT_SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let wal_path = maos_audit::wal_sidecar(db);
    let mut snapshot = None;
    let source_db = if wal_path.exists() {
        let sequence = SNAPSHOT_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = maos_audit::siem_cursor::snapshot_path_for(db, std::process::id(), sequence)
            .ok_or_else(|| down(None))?;
        let path_text = path.to_str().ok_or_else(|| down(None))?;
        let _ = std::fs::remove_file(&path);
        let connection = open_log_connection(db, LogRole::Live).map_err(|_| down(None))?;
        if connection.execute("VACUUM INTO ?1", [path_text]).is_err() {
            let _ = std::fs::remove_file(&path);
            return Err(down(None));
        }
        snapshot = Some(path.clone());
        path
    } else {
        db.to_path_buf()
    };

    let outcome = match forward_to_file_with_port(&source_db, filter.clone(), sink, port) {
        Ok(delivered) => {
            *watermark = Some(now_ns);
            Ok(Tick {
                delivered,
                batches: 0,
                notes: Vec::new(),
            })
        }
        Err(_) => {
            // On sink-down, surface how many records the consistent source snapshot holds.
            let buffered = export_report_from_tl(&source_db, filter)
                .ok()
                .and_then(|report| report.forwarded_count)
                .map(|count| count as u64);
            Err(down(buffered))
        }
    };
    if let Some(path) = snapshot {
        let _ = std::fs::remove_file(path);
    }
    outcome
}

fn any_env_with_prefix(prefix: &str) -> bool {
    std::env::vars_os().any(|(name, _)| name.to_string_lossy().starts_with(prefix))
}

// ── SIEM sink selection (Story 23-4, D-23-4-12 A) ───────────────────────────────────────

/// Why the SIEM configuration is refused at boot (exit 78). Each variant names the variables
/// involved and never a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiemBootRefusal {
    /// Both `MAOS_SIEM_ENDPOINT` and `MAOS_SIEM_FILE` are set: one sink per Host.
    Conflict,
    /// `MAOS_SIEM_ENDPOINT` is set in a build without `online-adapters`.
    UnsupportedBuild,
    /// The endpoint is not `host:port`, or failed the outbound policy (the code names which).
    EndpointRefused(&'static str),
    /// `MAOS_SIEM_ENDPOINT` is set without `MAOS_SIEM_CA_FILE`.
    CaMissing,
    /// The CA file is unreadable or holds no certificate.
    CaInvalid,
    /// `MAOS_SIEM_CLIENT_KEY` is set without `MAOS_SIEM_CLIENT_CERT_FILE`.
    ClientIncomplete,
    /// The client certificate file is unreadable or holds no certificate.
    ClientCertInvalid,
    /// `MAOS_SIEM_CLIENT_CERT_FILE` is set and the key is missing, unparsable, or not its key.
    ClientKeyInvalid,
}

impl SiemBootRefusal {
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Conflict => "siem_config_conflict",
            Self::UnsupportedBuild => "siem_endpoint_unsupported_build",
            Self::EndpointRefused(_) => "siem_endpoint_refused",
            Self::CaMissing => "siem_ca_missing",
            Self::CaInvalid => "siem_ca_invalid",
            Self::ClientIncomplete => "siem_client_incomplete",
            Self::ClientCertInvalid => "siem_client_cert_invalid",
            Self::ClientKeyInvalid => "siem_client_key_invalid",
        }
    }
}

impl std::fmt::Display for SiemBootRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let code = self.code();
        match self {
            Self::Conflict => write!(
                f,
                "{code}: MAOS_SIEM_ENDPOINT and MAOS_SIEM_FILE are both set; set exactly one"
            ),
            Self::UnsupportedBuild => write!(
                f,
                "{code}: MAOS_SIEM_ENDPOINT is set but this build has no online adapters"
            ),
            Self::EndpointRefused(detail) => {
                write!(f, "{code}: MAOS_SIEM_ENDPOINT refused ({detail})")
            }
            Self::CaMissing => write!(
                f,
                "{code}: MAOS_SIEM_ENDPOINT needs MAOS_SIEM_CA_FILE (no system roots are trusted)"
            ),
            Self::CaInvalid => write!(
                f,
                "{code}: MAOS_SIEM_CA_FILE is not a UTF-8 path, is unreadable, or holds no PEM certificate"
            ),
            Self::ClientIncomplete => write!(
                f,
                "{code}: MAOS_SIEM_CLIENT_KEY is set but MAOS_SIEM_CLIENT_CERT_FILE is not"
            ),
            Self::ClientCertInvalid => write!(
                f,
                "{code}: MAOS_SIEM_CLIENT_CERT_FILE is not a UTF-8 path, is unreadable, or holds no PEM certificate"
            ),
            Self::ClientKeyInvalid => write!(
                f,
                "{code}: MAOS_SIEM_CLIENT_CERT_FILE is set but MAOS_SIEM_CLIENT_KEY is missing, \
                 not a PEM private key, or not the key of that certificate"
            ),
        }
    }
}

impl std::error::Error for SiemBootRefusal {}

/// The SIEM-related environment, read once (so tests drive selection without mutating the
/// process environment).
#[derive(Debug, Clone, Copy, Default)]
pub struct SiemEnv<'a> {
    pub endpoint: Option<&'a str>,
    pub file: Option<&'a str>,
    pub ca_file: Option<&'a str>,
    pub client_cert_file: Option<&'a str>,
    /// `MAOS_SIEM_CLIENT_KEY` is set in the environment (a key held only in the OS keyring is
    /// checked when the credential store is read).
    pub client_key_in_env: bool,
    /// `MAOS_SIEM_ALLOW_PRIVATE`: admit RFC 1918 / fc00::/7 and loopback endpoints.
    pub allow_private: bool,
    /// The `siem=tls://host:port` declarations of `MAOS_OUTBOUND_PRIVATE` (Story 35.3): each
    /// admits private and loopback answers for exactly that collector host and port.
    pub declared: &'a [maos_domain::outbound_declaration::Endpoint],
}

/// The SIEM sink the composition root selected (one per Host): built once at boot and handed
/// to the enterprise runtime, so there is one sink and one cursor.
pub struct ConfiguredSiem {
    kind: SiemKind,
}

enum SiemKind {
    File(PathBuf),
    #[cfg(feature = "online-adapters")]
    Network(Arc<NetworkSiem>),
}

impl std::fmt::Debug for ConfiguredSiem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfiguredSiem")
            .field("kind", &self.kind_name())
            .finish_non_exhaustive()
    }
}

impl ConfiguredSiem {
    /// `"syslog over TLS"` or `"local file"`.
    #[must_use]
    pub fn kind_name(&self) -> &'static str {
        match self.kind {
            SiemKind::File(_) => "local file",
            #[cfg(feature = "online-adapters")]
            SiemKind::Network(_) => "syslog over TLS",
        }
    }

    #[must_use]
    pub fn file_path(&self) -> Option<PathBuf> {
        match &self.kind {
            SiemKind::File(path) => Some(path.clone()),
            #[cfg(feature = "online-adapters")]
            SiemKind::Network(_) => None,
        }
    }

    #[cfg(feature = "online-adapters")]
    #[must_use]
    pub fn network(&self) -> Option<Arc<NetworkSiem>> {
        match &self.kind {
            SiemKind::Network(network) => Some(Arc::clone(network)),
            SiemKind::File(_) => None,
        }
    }

    /// Whether the credential store must be consulted for the client key: every network sink
    /// (with a certificate the key is required; without one any stored key is an orphan and
    /// refused, so the both-or-neither pairing holds on every secret backend).
    #[must_use]
    pub fn needs_client_key(&self) -> bool {
        match &self.kind {
            SiemKind::File(_) => false,
            #[cfg(feature = "online-adapters")]
            SiemKind::Network(_) => true,
        }
    }

    /// Whether a client certificate is configured (its key is then mandatory).
    #[must_use]
    pub fn has_client_certificate(&self) -> bool {
        match &self.kind {
            SiemKind::File(_) => false,
            #[cfg(feature = "online-adapters")]
            SiemKind::Network(network) => network.has_client_certificate(),
        }
    }

    /// Settle the client key (`None` = the credential store holds none). With a client
    /// certificate configured a missing, unparsable or foreign key is a refusal; without
    /// one a non-empty key is [`SiemBootRefusal::ClientIncomplete`] (never silent
    /// server-only TLS). A file sink ignores it. Until it runs a network sink with a
    /// certificate sends nothing.
    ///
    /// # Errors
    /// [`SiemBootRefusal::ClientKeyInvalid`], [`SiemBootRefusal::ClientIncomplete`] (or the
    /// certificate / CA refusal).
    pub fn provision_client_key(&self, key: Option<&str>) -> Result<(), SiemBootRefusal> {
        match &self.kind {
            SiemKind::File(_) => Ok(()),
            #[cfg(feature = "online-adapters")]
            SiemKind::Network(network) => network.provision_client_key(key),
        }
    }
}

/// Select the SIEM sink (D-23-4-12 A). `Ok(None)` when neither `MAOS_SIEM_ENDPOINT` nor
/// `MAOS_SIEM_FILE` is set (a lone `MAOS_SIEM_HOSTNAME` keeps its configured-down posture).
/// An invalid configuration is a refusal, never a silent downgrade. The endpoint is
/// operator configuration: its host class is vetted here, once (a name that does not resolve
/// yet is not a refusal: the sink is simply down until it does), and again for every batch
/// connection.
///
/// # Errors
/// The [`SiemBootRefusal`] of the first check that fails.
pub fn configure_siem(
    env: &SiemEnv<'_>,
    resolver: Arc<dyn ResolveHost>,
) -> Result<Option<ConfiguredSiem>, SiemBootRefusal> {
    let endpoint = env
        .endpoint
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let file = env.file.filter(|value| !value.is_empty());
    match (endpoint, file) {
        (Some(_), Some(_)) => Err(SiemBootRefusal::Conflict),
        (Some(endpoint), None) => network_siem(env, endpoint, resolver).map(Some),
        (None, Some(path)) => Ok(Some(ConfiguredSiem {
            kind: SiemKind::File(PathBuf::from(path)),
        })),
        (None, None) => Ok(None),
    }
}

/// [`configure_siem`] over the process environment.
///
/// # Errors
/// As [`configure_siem`].
pub fn configure_siem_from_env(
    declarations: &maos_domain::outbound_declaration::Declarations,
) -> Result<Option<ConfiguredSiem>, SiemBootRefusal> {
    let declared = declarations.for_class(OutboundClass::Siem);
    configure_siem_from_lookup(
        |name| std::env::var_os(name),
        &declared,
        Arc::new(crate::bounded_resolver::system()),
    )
}

fn configure_siem_from_lookup(
    get: impl Fn(&str) -> Option<std::ffi::OsString>,
    declared: &[maos_domain::outbound_declaration::Endpoint],
    resolver: Arc<dyn ResolveHost>,
) -> Result<Option<ConfiguredSiem>, SiemBootRefusal> {
    let endpoint = get("MAOS_SIEM_ENDPOINT")
        .map(std::ffi::OsString::into_string)
        .transpose()
        .map_err(|_| SiemBootRefusal::EndpointRefused("siem_env_not_unicode"))?;
    let file = get("MAOS_SIEM_FILE");
    // Legacy file selection never opens or rewrites a non-Unicode path. Its variable is
    // still present, so EnterpriseRuntime keeps the configured-down posture.
    let Some(endpoint) = endpoint.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        return configure_siem(
            &SiemEnv {
                file: file.as_deref().and_then(std::ffi::OsStr::to_str),
                declared,
                ..SiemEnv::default()
            },
            resolver,
        );
    };
    if file.as_ref().is_some_and(|path| !path.is_empty()) {
        return Err(SiemBootRefusal::Conflict);
    }
    if !cfg!(feature = "online-adapters") {
        return Err(SiemBootRefusal::UnsupportedBuild);
    }
    let text = |name, refusal| {
        get(name)
            .map(std::ffi::OsString::into_string)
            .transpose()
            .map_err(|_| refusal)
    };
    let ca_file = text("MAOS_SIEM_CA_FILE", SiemBootRefusal::CaInvalid)?;
    let client_cert_file = text(
        "MAOS_SIEM_CLIENT_CERT_FILE",
        SiemBootRefusal::ClientCertInvalid,
    )?;
    let allow_private = get("MAOS_SIEM_ALLOW_PRIVATE").is_some_and(|value| {
        value
            .to_str()
            .is_some_and(crate::outbound_io::allow_private_flag)
    });
    let client_key_in_env = get("MAOS_SIEM_CLIENT_KEY")
        .is_some_and(|value| value.to_str().is_none_or(|value| !value.trim().is_empty()));
    network_siem(
        &SiemEnv {
            endpoint: Some(endpoint),
            file: None,
            ca_file: ca_file.as_deref(),
            client_cert_file: client_cert_file.as_deref(),
            client_key_in_env,
            allow_private,
            declared,
        },
        endpoint,
        resolver,
    )
    .map(Some)
}

#[cfg(not(feature = "online-adapters"))]
fn network_siem(
    _env: &SiemEnv<'_>,
    _endpoint: &str,
    _resolver: Arc<dyn ResolveHost>,
) -> Result<ConfiguredSiem, SiemBootRefusal> {
    Err(SiemBootRefusal::UnsupportedBuild)
}

#[cfg(feature = "online-adapters")]
fn network_siem(
    env: &SiemEnv<'_>,
    endpoint: &str,
    resolver: Arc<dyn ResolveHost>,
) -> Result<ConfiguredSiem, SiemBootRefusal> {
    use maos_domain::outbound::OutboundRefusal;
    use maos_domain::outbound_declaration::Scheme;

    let (host, port) = parse_siem_endpoint(endpoint)?;
    let ca_path = env
        .ca_file
        .filter(|value| !value.is_empty())
        .ok_or(SiemBootRefusal::CaMissing)?;
    let mut policy = OutboundPolicy::strict();
    if env.allow_private {
        policy = policy.allow_private();
    }
    // The boot vet and every send use this one allowance: the flag plus the declarations.
    let allowance = Allowance::new(policy, Arc::from(env.declared));
    match allowance.vet_host_port(Scheme::Tls, &host, port, resolver.as_ref()) {
        Ok(_) | Err(OutboundRefusal::Unresolved) => {}
        Err(refusal) => return Err(SiemBootRefusal::EndpointRefused(refusal.code())),
    }
    let ca_pem = std::fs::read(ca_path).map_err(|_| SiemBootRefusal::CaInvalid)?;
    let client_cert = match env.client_cert_file.filter(|value| !value.is_empty()) {
        Some(path) => Some(std::fs::read(path).map_err(|_| SiemBootRefusal::ClientCertInvalid)?),
        None => None,
    };
    if client_cert.is_none() && env.client_key_in_env {
        return Err(SiemBootRefusal::ClientIncomplete);
    }
    let network = NetworkSiem::new(host, port, allowance, ca_pem, client_cert, resolver)?;
    Ok(ConfiguredSiem {
        kind: SiemKind::Network(Arc::new(network)),
    })
}

/// `host:port`, an IPv6 literal in brackets, port default 6514 (RFC 5425 §4.1). The one parser
/// boot reads `MAOS_SIEM_ENDPOINT` with; the upgrade report judges the setting through it.
#[cfg(feature = "network")]
pub(crate) fn parse_siem_endpoint(raw: &str) -> Result<(String, u16), SiemBootRefusal> {
    const INVALID: SiemBootRefusal = SiemBootRefusal::EndpointRefused("endpoint_invalid");
    const DEFAULT_PORT: u16 = 6514;
    let raw = raw.trim();
    let (host, port_text) = if let Some(inner) = raw.strip_prefix('[') {
        let (host, rest) = inner.split_once(']').ok_or(INVALID)?;
        host.parse::<std::net::Ipv6Addr>().map_err(|_| INVALID)?;
        let port_text = if rest.is_empty() {
            ""
        } else {
            rest.strip_prefix(':').ok_or(INVALID)?
        };
        (host, port_text)
    } else {
        match raw.matches(':').count() {
            0 => (raw, ""),
            1 => raw.split_once(':').ok_or(INVALID)?,
            _ => return Err(INVALID),
        }
    };
    let host_chars_ok = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'));
    if !host_chars_ok {
        return Err(INVALID);
    }
    let port = if port_text.is_empty() {
        DEFAULT_PORT
    } else {
        port_text
            .parse::<u16>()
            .ok()
            .filter(|port| *port != 0)
            .ok_or(INVALID)?
    };
    Ok((host.to_owned(), port))
}

/// The syslog-over-TLS sink `MAOS_SIEM_ENDPOINT` selected (Story 23-4). Holds the CA bundle
/// and the client certificate (public); the client private key is settled once, after the
/// credential store exists, and lives only inside the TLS configuration (`Debug` shows
/// the endpoint only).
#[cfg(feature = "online-adapters")]
pub struct NetworkSiem {
    host: String,
    port: u16,
    allowance: Allowance,
    resolver: Arc<dyn ResolveHost>,
    ca_pem: Vec<u8>,
    client_cert: Option<Vec<u8>>,
    tls: std::sync::OnceLock<maos_siem::tls_sink::ClientConfigHandle>,
}

#[cfg(feature = "online-adapters")]
impl std::fmt::Debug for NetworkSiem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NetworkSiem")
            .field("host", &self.host)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

#[cfg(feature = "online-adapters")]
impl NetworkSiem {
    fn new(
        host: String,
        port: u16,
        allowance: Allowance,
        ca_pem: Vec<u8>,
        client_cert: Option<Vec<u8>>,
        resolver: Arc<dyn ResolveHost>,
    ) -> Result<Self, SiemBootRefusal> {
        // The CA bundle is validated now, with or without a client certificate.
        let server_only = maos_siem::tls_sink::client_config(&ca_pem, None)
            .map_err(|_| SiemBootRefusal::CaInvalid)?;
        let tls = std::sync::OnceLock::new();
        if client_cert.is_none() {
            let _ = tls.set(server_only);
        }
        Ok(Self {
            host,
            port,
            allowance,
            resolver,
            ca_pem,
            client_cert,
            tls,
        })
    }

    /// `host:port` for operator lines (never a credential).
    #[must_use]
    pub fn endpoint(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    #[must_use]
    pub fn has_client_certificate(&self) -> bool {
        self.client_cert.is_some()
    }

    fn provision_client_key(&self, key: Option<&str>) -> Result<(), SiemBootRefusal> {
        let key = key.map(str::trim).filter(|value| !value.is_empty());
        let Some(cert) = &self.client_cert else {
            return if key.is_some() {
                Err(SiemBootRefusal::ClientIncomplete)
            } else {
                Ok(())
            };
        };
        let key = key.ok_or(SiemBootRefusal::ClientKeyInvalid)?;
        let config = maos_siem::tls_sink::client_config(&self.ca_pem, Some((cert, key.as_bytes())))
            .map_err(|error| match error {
                maos_siem::tls_sink::SetupError::CaInvalid => SiemBootRefusal::CaInvalid,
                maos_siem::tls_sink::SetupError::ClientCertInvalid => {
                    SiemBootRefusal::ClientCertInvalid
                }
                maos_siem::tls_sink::SetupError::ClientKeyInvalid => {
                    SiemBootRefusal::ClientKeyInvalid
                }
            })?;
        let _ = self.tls.set(config);
        Ok(())
    }

    /// A sink for one tick; `None` until the client key is settled.
    fn sink(&self) -> Option<maos_siem::tls_sink::TlsSink> {
        Some(maos_siem::tls_sink::TlsSink::new(
            &self.host,
            self.port,
            self.tls.get()?.clone(),
            self.allowance.clone(),
            Arc::clone(&self.resolver),
            maos_siem::tls_sink::Timeouts::default(),
        ))
    }
}

/// What one probe of the external KMS endpoint found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KmsProbeOutcome {
    /// `GET /health` failed or did not answer healthy.
    Unreachable,
    /// The endpoint answers, but no call can be sent yet: the bearer has not
    /// been provisioned from the secret store.
    ReachableBearerPending,
    /// The endpoint answers, but the bearer could not be read: every wrap and
    /// unwrap is refused until restart.
    ReachableBearerUnreadable,
    /// The endpoint answers, but the last wrap or unwrap was refused or failed.
    ReachableCallsFailing,
    /// The endpoint answers and calls are being sent and accepted.
    Ready,
}

impl KmsProbeOutcome {
    /// Whether `GET /health` answered.
    #[must_use]
    pub fn reachable(self) -> bool {
        !matches!(self, Self::Unreachable)
    }

    /// The log line for this outcome (never carries a value). `boot` is the
    /// first probe, which runs before the bearer is read from the secret store.
    #[must_use]
    pub fn line(self, boot: bool) -> &'static str {
        match (self, boot) {
            (Self::Unreachable, true) => {
                "maos: external KMS endpoint UNREACHABLE at boot; sealed writes are refused until a probe succeeds"
            }
            (Self::Unreachable, false) => {
                "maos: external KMS endpoint is now UNREACHABLE; sealed writes are refused until a probe succeeds"
            }
            (Self::ReachableBearerPending, true) => {
                "maos: external KMS endpoint reachable at boot; sealed writes stay refused until the bearer is read from the secret store"
            }
            (Self::ReachableBearerPending, false) => {
                "maos: external KMS endpoint is reachable, but the bearer is not provisioned; sealed writes stay refused"
            }
            (Self::ReachableBearerUnreadable, _) => {
                "maos: external KMS endpoint is reachable, but the bearer could not be read; every wrap and unwrap is refused until restart (check MAOS_KMS_BEARER and the secret store)"
            }
            (Self::ReachableCallsFailing, _) => {
                "maos: external KMS endpoint is reachable, but its wrap/unwrap calls are failing (see the earlier 'external KMS answered' line); sealed writes may be refused"
            }
            (Self::Ready, true) => "maos: external KMS endpoint reachable at boot",
            (Self::Ready, false) => {
                "maos: external KMS endpoint is now reachable; sealed writes resume"
            }
        }
    }
}

/// A probe of the external KMS endpoint.
pub type KmsProbeFn = Arc<dyn Fn() -> KmsProbeOutcome + Send + Sync>;

/// How often the composition root probes an external KMS endpoint (D-23-8-03 A).
pub const KMS_PROBE_INTERVAL: Duration = Duration::from_secs(10);

/// Why the KMS configuration is refused at boot (exit 78, Story 23-8). Each
/// variant names the variables involved and never a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KmsBootRefusal {
    /// Both `MAOS_KMS_ENDPOINT` and `MAOS_KMS_MASTER_KEY` are set (D-23-8-04 A).
    Conflict,
    /// `MAOS_KMS_ENDPOINT` is set in a build without `online-adapters` (D-23-8-09 A).
    UnsupportedBuild,
    /// The endpoint failed the outbound policy or is not a plain base URL: what refused it, with
    /// the endpoint named as shown (scheme, host and port; never userinfo, path or query) and what
    /// `outbound_private` can do about it.
    EndpointRefused(String),
    /// `MAOS_KMS_MASTER_KEY` is not 64 hex characters, or is all zero.
    MasterKeyInvalid,
    /// Some `MAOS_KMS_*` variable is set but no key source is (D-23-8-07 A).
    Incomplete,
}

impl KmsBootRefusal {
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Conflict => "kms_config_conflict",
            Self::UnsupportedBuild => "kms_endpoint_unsupported_build",
            Self::EndpointRefused(_) => "kms_endpoint_refused",
            Self::MasterKeyInvalid => "kms_master_key_invalid",
            Self::Incomplete => "kms_config_incomplete",
        }
    }
}

impl std::fmt::Display for KmsBootRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let code = self.code();
        match self {
            Self::Conflict => write!(
                f,
                "{code}: MAOS_KMS_ENDPOINT and MAOS_KMS_MASTER_KEY are both set; set exactly one"
            ),
            Self::UnsupportedBuild => write!(
                f,
                "{code}: MAOS_KMS_ENDPOINT is set but this build has no online adapters"
            ),
            Self::EndpointRefused(detail) => {
                write!(f, "{code}: MAOS_KMS_ENDPOINT refused ({detail})")
            }
            Self::MasterKeyInvalid => write!(
                f,
                "{code}: MAOS_KMS_MASTER_KEY must be 64 hex characters (32 bytes) and not all zero"
            ),
            Self::Incomplete => write!(
                f,
                "{code}: a MAOS_KMS_* variable is set but neither MAOS_KMS_ENDPOINT nor \
                 MAOS_KMS_MASTER_KEY is"
            ),
        }
    }
}

impl std::error::Error for KmsBootRefusal {}

/// The KMS the composition root selected (Story 23-8, D-23-8-08 A): built once
/// at boot and handed to both the enterprise runtime and the secret store, so
/// there is one adapter and one health state.
pub struct ConfiguredKms {
    port: Arc<dyn KeyManagementPort>,
    probe: Option<KmsProbeFn>,
    #[cfg(feature = "online-adapters")]
    http: Option<Arc<maos_secrets::http_kms::HttpKms>>,
}

impl std::fmt::Debug for ConfiguredKms {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfiguredKms")
            .field("kind", &self.kind())
            .finish_non_exhaustive()
    }
}

impl ConfiguredKms {
    /// The port every seal and open goes through.
    #[must_use]
    pub fn port(&self) -> Arc<dyn KeyManagementPort> {
        Arc::clone(&self.port)
    }

    /// `Some` for an external endpoint: one `GET /health`.
    #[must_use]
    pub fn probe(&self) -> Option<KmsProbeFn> {
        self.probe.clone()
    }

    /// `"external endpoint"` or `"local master key"`.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        if self.probe.is_some() {
            "external endpoint"
        } else {
            "local master key"
        }
    }

    /// Settle the endpoint bearer (`None` = no bearer). The adapter refuses
    /// every call until this runs, so no request leaves without the operator's
    /// bearer decision. A local master key has no bearer: no-op.
    pub fn provision_bearer(&self, bearer: Option<String>) {
        #[cfg(feature = "online-adapters")]
        if let Some(http) = &self.http {
            http.provision_bearer(bearer);
        }
        #[cfg(not(feature = "online-adapters"))]
        let _ = bearer;
    }

    /// Record that the bearer could not be read: the adapter keeps refusing
    /// every call and the probe line says so. A local master key: no-op.
    pub fn bearer_unreadable(&self) {
        #[cfg(feature = "online-adapters")]
        if let Some(http) = &self.http {
            http.bearer_unreadable();
        }
    }
}

/// The KMS-related environment, read once (so tests drive selection without
/// mutating the process environment).
#[derive(Debug, Clone, Copy, Default)]
pub struct KmsEnv<'a> {
    pub endpoint: Option<&'a str>,
    pub master_key: Option<&'a str>,
    /// `MAOS_KMS_ALLOW_PRIVATE`: admit RFC 1918 / fc00::/7 endpoints.
    pub allow_private: bool,
    /// Whether any `MAOS_KMS_*` variable is set.
    pub any_kms_variable: bool,
}

/// Select the KMS (D-23-8-04 A, D-23-8-07 A). `Ok(None)` only when no
/// `MAOS_KMS_*` variable is set (the byte-identical Option-A plaintext
/// default). An invalid configuration is a refusal, never a silent downgrade:
/// this is the Story 23-8 fix for the serve path that used to boot with an
/// unusable local key and write plaintext Collective rows. An endpoint that is
/// merely unreachable is not a refusal; its health recovers by probe.
///
/// The endpoint is operator configuration, never a value read from a peer. The
/// outbound policy vets it here once, for the boot refusal, and the adapter's port is the
/// factory's class-`kms` port (story 35.2), so every later request is vetted again and a host
/// name is bound to the addresses it was vetted against. Plain `http` to a literal loopback
/// address needs `MAOS_KMS_ALLOW_PRIVATE` or a `kms=` declaration in `MAOS_OUTBOUND_PRIVATE`.
///
/// # Errors
/// The [`KmsBootRefusal`] of the first check that fails.
pub fn configure_kms(
    env: &KmsEnv<'_>,
    declarations: &Declarations,
    resolver: impl ResolveHost + 'static,
) -> Result<Option<ConfiguredKms>, KmsBootRefusal> {
    match (env.endpoint, env.master_key) {
        (Some(_), Some(_)) => Err(KmsBootRefusal::Conflict),
        (Some(endpoint), None) => {
            external_kms(endpoint, env.allow_private, declarations, resolver).map(Some)
        }
        (None, Some(key)) => local_kms(key).map(Some),
        (None, None) if env.any_kms_variable => Err(KmsBootRefusal::Incomplete),
        (None, None) => Ok(None),
    }
}

/// [`configure_kms`] over the process environment.
///
/// # Errors
/// As [`configure_kms`].
pub fn configure_kms_from_env(
    declarations: &Declarations,
) -> Result<Option<ConfiguredKms>, KmsBootRefusal> {
    let var = |name: &str| std::env::var_os(name).map(|value| value.to_string_lossy().into_owned());
    let endpoint = var("MAOS_KMS_ENDPOINT");
    let master_key = var("MAOS_KMS_MASTER_KEY");
    let allow_private = var("MAOS_KMS_ALLOW_PRIVATE")
        .is_some_and(|value| crate::outbound_io::allow_private_flag(&value));
    configure_kms(
        &KmsEnv {
            endpoint: endpoint.as_deref(),
            master_key: master_key.as_deref(),
            allow_private,
            any_kms_variable: any_env_with_prefix("MAOS_KMS_"),
        },
        declarations,
        crate::bounded_resolver::system(),
    )
}

/// Story 23-6 (D-23-6-09 A) — each online adapter the umbrella `online-adapters` gates, with the one
/// variable that points it at a network endpoint. Each later adapter story adds its row here.
const ONLINE_ADAPTERS: &[(&str, &[&str])] = &[
    ("kms-endpoint", &["MAOS_KMS_ENDPOINT"]),
    ("oidc-discovery", &["MAOS_SSO_DISCOVERY_ISSUER"]),
    // Epic 23 integration: the adapters 23-1, 23-3 (OTLP: the label avoids the word the 23-3 witnesses forbid when no exporter is installed) and 23-4 added to the umbrella. An MCP server is
    // OAuth-configured by its `_OAUTH_ISSUER`; A2A is configured by the host file, not a variable.
    ("otel-collector", &["MAOS_OTLP_ENDPOINT"]),
    ("siem-endpoint", &["MAOS_SIEM_ENDPOINT"]),
    (
        "mcp-oauth",
        &[
            "MAOS_MCP_CALENDAR_OAUTH_ISSUER",
            "MAOS_MCP_SLACK_OAUTH_ISSUER",
            "MAOS_MCP_LINEAR_OAUTH_ISSUER",
            "MAOS_MCP_FIGMA_OAUTH_ISSUER",
            "MAOS_MCP_WEB_OAUTH_ISSUER",
            "MAOS_MCP_ARXIV_OAUTH_ISSUER",
            "MAOS_MCP_GITHUB_OAUTH_ISSUER",
            "MAOS_MCP_CITATION_GRAPH_OAUTH_ISSUER",
        ],
    ),
];

/// The posture line printed by every boot that reaches the composition root (including one that then refuses its configuration): which online adapters this binary has, and
/// which of their variables are set (present, whatever the value: a value is never read here).
/// `is_set` answers for one variable name; the boot passes the process environment.
#[must_use]
pub fn online_adapters_line(is_set: impl Fn(&str) -> bool) -> String {
    fn list(names: Vec<&str>) -> String {
        if names.is_empty() {
            "none".to_owned()
        } else {
            names.join(", ")
        }
    }
    let compiled = if cfg!(feature = "online-adapters") {
        list(ONLINE_ADAPTERS.iter().map(|(name, _)| *name).collect())
    } else {
        list(Vec::new())
    };
    let configured = list(
        ONLINE_ADAPTERS
            .iter()
            .filter(|(_, variables)| variables.iter().fold(false, |any, v| is_set(v) || any))
            .map(|(name, _)| *name)
            .collect(),
    );
    format!("maos: online adapters compiled: {compiled}; configured: {configured}")
}

/// [`online_adapters_line`] over the process environment.
#[must_use]
pub fn online_adapters_line_from_env() -> String {
    online_adapters_line(|name| std::env::var_os(name).is_some())
}

fn local_kms(raw: &str) -> Result<ConfiguredKms, KmsBootRefusal> {
    let bytes = hex::decode(raw.trim()).map_err(|_| KmsBootRefusal::MasterKeyInvalid)?;
    let kms =
        LocalMasterKeyKms::from_master_key(&bytes).map_err(|_| KmsBootRefusal::MasterKeyInvalid)?;
    if !kms.is_healthy() {
        return Err(KmsBootRefusal::MasterKeyInvalid);
    }
    Ok(ConfiguredKms {
        port: Arc::new(kms),
        probe: None,
        #[cfg(feature = "online-adapters")]
        http: None,
    })
}

#[cfg(feature = "online-adapters")]
fn external_kms(
    endpoint: &str,
    allow_private: bool,
    declarations: &Declarations,
    resolver: impl ResolveHost + 'static,
) -> Result<ConfiguredKms, KmsBootRefusal> {
    use crate::outbound_io::{for_class, Inner};
    use maos_secrets::http_kms::{HttpKms, MonotonicClock, Timeouts};

    // Strict unless `MAOS_KMS_ALLOW_PRIVATE`, which admits what it always did (private and
    // loopback answers, plain `http` to a literal loopback address). Without it, plain `http` and
    // private or loopback answers need a `kms=` declaration (D-35.2-07 A).
    let flags = crate::outbound_io::flag_policy(allow_private);
    let vetted = Allowance::new(flags, declarations.for_class(OutboundClass::Kms))
        .vet_url(endpoint.trim(), &resolver)
        .map_err(|refusal| {
            KmsBootRefusal::EndpointRefused(crate::outbound_io::refusal_text(
                OutboundClass::Kms,
                endpoint,
                refusal,
            ))
        })?;
    let port = for_class(
        OutboundClass::Kms,
        declarations,
        resolver,
        flags,
        Inner::TimedHttp(Timeouts::default()),
    );
    let kms = HttpKms::pending_bearer(port, vetted.as_str(), Arc::new(MonotonicClock::new()))
        .map_err(|error| match error {
            KmsError::MalformedKey(detail) => KmsBootRefusal::EndpointRefused(format!(
                "{}: {detail}",
                crate::outbound_io::shown_endpoint(endpoint)
            )),
            _ => KmsBootRefusal::EndpointRefused(format!(
                "{}: endpoint unusable",
                crate::outbound_io::shown_endpoint(endpoint)
            )),
        })?;
    let kms = Arc::new(kms);
    let probe_target = Arc::clone(&kms);
    Ok(ConfiguredKms {
        port: Arc::clone(&kms) as Arc<dyn KeyManagementPort>,
        probe: Some(Arc::new(move || {
            probe_outcome(
                probe_target.probe_checked(),
                probe_target.bearer_status(),
                probe_target.is_healthy(),
                probe_target.calls_failing(),
            )
        })),
        http: Some(kms),
    })
}

/// The probe outcome from what the probe did to the *applied* health state:
/// a healthy answer that was discarded (a call failed while it was in flight)
/// or that left the adapter unhealthy is never `Ready`.
#[cfg(feature = "online-adapters")]
#[must_use]
pub fn probe_outcome(
    result: maos_secrets::http_kms::ProbeResult,
    bearer: maos_secrets::http_kms::BearerStatus,
    healthy: bool,
    calls_failing: bool,
) -> KmsProbeOutcome {
    use maos_secrets::http_kms::{BearerStatus, ProbeResult};
    match (result, bearer) {
        (ProbeResult::Unreachable, _) => KmsProbeOutcome::Unreachable,
        (ProbeResult::Discarded, _) => KmsProbeOutcome::ReachableCallsFailing,
        (ProbeResult::Applied, BearerStatus::Pending) => KmsProbeOutcome::ReachableBearerPending,
        (ProbeResult::Applied, BearerStatus::Unreadable) => {
            KmsProbeOutcome::ReachableBearerUnreadable
        }
        (ProbeResult::Applied, BearerStatus::Settled) if calls_failing || !healthy => {
            KmsProbeOutcome::ReachableCallsFailing
        }
        (ProbeResult::Applied, BearerStatus::Settled) => KmsProbeOutcome::Ready,
    }
}

#[cfg(not(feature = "online-adapters"))]
fn external_kms(
    _endpoint: &str,
    _allow_private: bool,
    _declarations: &Declarations,
    _resolver: impl ResolveHost + 'static,
) -> Result<ConfiguredKms, KmsBootRefusal> {
    Err(KmsBootRefusal::UnsupportedBuild)
}

/// Run `probe` on a blocking thread every `interval` until `cancel` fires
/// (Story 23-8 AC5). The boot path has already probed once, so the first tick
/// is skipped. A change of answer is logged; nothing else is.
pub fn spawn_kms_probe(
    probe: KmsProbeFn,
    interval: Duration,
    cancel: CancellationToken,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        ticker.tick().await;
        let mut last: Option<KmsProbeOutcome> = None;
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = ticker.tick() => {
                    let probe = Arc::clone(&probe);
                    let outcome = tokio::task::spawn_blocking(move || probe())
                        .await
                        .unwrap_or(KmsProbeOutcome::Unreachable);
                    if last != Some(outcome) {
                        last = Some(outcome);
                        eprintln!("{}", outcome.line(false));
                    }
                }
            }
        }
    })
}

/// The `MAOS_SSO_*` configuration values (not the per-request assertion), read
/// once so tests drive the build without touching the process environment.
#[derive(Debug, Clone, Default)]
pub struct SsoEnv {
    pub jwks: Option<String>,
    pub issuers: Option<String>,
    pub audience: Option<String>,
    pub algs: Option<String>,
    /// Story 23-2 (D-23-2-06 A).
    pub discovery_issuer: Option<String>,
    pub jwks_ttl_secs: Option<String>,
    pub jwks_min_refresh_secs: Option<String>,
    /// The first `MAOS_SSO_*` variable that is PRESENT but not valid UTF-8 (Story 23-2 F13). Such
    /// a variable is configuration the operator meant: it is never read as absent (that would
    /// silently turn SSO off, or drop a tuning knob), so it makes the SSO configuration down.
    /// Only the variable's name is kept, never its value.
    pub invalid: Option<&'static str>,
}

impl SsoEnv {
    #[must_use]
    pub fn from_process() -> Self {
        Self::from_lookup(|name| std::env::var_os(name))
    }

    /// [`Self::from_process`] over any lookup (a test drives it without the process environment).
    #[must_use]
    pub fn from_lookup(get: impl Fn(&str) -> Option<std::ffi::OsString>) -> Self {
        let mut invalid = None;
        let mut var = |name: &'static str| match get(name)?.into_string() {
            Ok(value) => Some(value),
            Err(_) => {
                invalid.get_or_insert(name);
                None
            }
        };
        let jwks = var("MAOS_SSO_JWKS");
        let issuers = var("MAOS_SSO_ISSUERS");
        let audience = var("MAOS_SSO_AUDIENCE");
        let algs = var("MAOS_SSO_ALGS");
        let discovery_issuer = var("MAOS_SSO_DISCOVERY_ISSUER");
        let jwks_ttl_secs = var("MAOS_SSO_JWKS_TTL_SECS");
        let jwks_min_refresh_secs = var("MAOS_SSO_JWKS_MIN_REFRESH_SECS");
        Self {
            jwks,
            issuers,
            audience,
            algs,
            discovery_issuer,
            jwks_ttl_secs,
            jwks_min_refresh_secs,
            invalid,
        }
    }

    /// Whether any configuration value is present (a present but invalid one counts).
    #[must_use]
    pub fn any(&self) -> bool {
        self.jwks.is_some()
            || self.issuers.is_some()
            || self.audience.is_some()
            || self.algs.is_some()
            || self.discovery_issuer.is_some()
            || self.invalid.is_some()
            || self.tuning_set()
    }

    fn tuning_set(&self) -> bool {
        self.jwks_ttl_secs.is_some() || self.jwks_min_refresh_secs.is_some()
    }
}

/// Why the SSO configuration was refused. Carries no URL, key or assertion.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SsoDownReason {
    #[error("{0} absent")]
    Missing(&'static str),
    #[error("MAOS_SSO_ALGS resolved to no supported algorithms")]
    NoAlgorithms,
    #[error("{0}")]
    StaticVerifier(String),
    #[error("static verifier holds no usable key")]
    Unhealthy,
    /// `MAOS_SSO_JWKS` and `MAOS_SSO_DISCOVERY_ISSUER` are exclusive.
    #[error("sso_key_sources_exclusive")]
    KeySourcesConflict,
    /// A tuning knob without `MAOS_SSO_DISCOVERY_ISSUER`.
    #[error("sso_tuning_without_discovery")]
    TuningWithoutDiscovery,
    #[error("sso_tuning_invalid: {0}")]
    TuningInvalid(&'static str),
    #[error("sso_discovery_needs_online_adapters")]
    DiscoveryUnsupportedBuild,
    /// The outbound policy could not be armed (the port does not declare no-follow).
    #[error("sso_discovery_outbound_unavailable: {0}")]
    Outbound(&'static str),
    /// A `MAOS_SSO_*` variable is set to bytes that are not valid UTF-8. Names the variable
    /// only, never the value.
    #[error("sso_env_not_unicode: {0}")]
    EnvNotUnicode(&'static str),
    #[cfg(feature = "online-adapters")]
    #[error("{0}")]
    Discovery(maos_sso::discovery::DiscoveryError),
}

/// What discovery fetches through and reads time from. The production value
/// is [`Self::production`]; tests inject a scripted fetcher and a manual clock.
pub struct DiscoveryWiring {
    #[cfg(feature = "online-adapters")]
    fetcher: Arc<dyn maos_sso::discovery::Fetcher>,
    #[cfg(feature = "online-adapters")]
    clock: Arc<dyn maos_sso::discovery::Clock>,
}

#[cfg(feature = "online-adapters")]
impl DiscoveryWiring {
    #[must_use]
    pub fn new(
        fetcher: Arc<dyn maos_sso::discovery::Fetcher>,
        clock: Arc<dyn maos_sso::discovery::Clock>,
    ) -> Self {
        Self { fetcher, clock }
    }

    /// The kernel HTTP adapter behind the shared outbound policy (strict: public https only, no
    /// redirect, host names bound to the vetted addresses) and the bounded resolver, built by the
    /// one factory in class `oidc`: an `oidc=` declaration admits exactly its endpoint on top.
    ///
    /// The door keeps the kernel adapter (D-35.2-08 A).
    #[must_use]
    pub fn production(declarations: &maos_domain::outbound_declaration::Declarations) -> Self {
        let port = crate::outbound_io::for_class(
            maos_domain::outbound_declaration::OutboundClass::Oidc,
            declarations,
            crate::bounded_resolver::system(),
            OutboundPolicy::strict(),
            crate::outbound_io::Inner::Kernel,
        );
        Self::new(
            Arc::new(maos_sso::discovery::IoFetcher::new(port)),
            Arc::new(maos_sso::discovery::MonotonicClock::new()),
        )
    }
}

/// Build the SSO verifier from `MAOS_SSO_*` (D-23-2-06 A): the static
/// `MAOS_SSO_JWKS` path, or discovery of `MAOS_SSO_DISCOVERY_ISSUER`. Both
/// together, a tuning knob without discovery, and a discovery issuer missing
/// from `MAOS_SSO_ISSUERS` are refusals. A discovering verifier is returned
/// even though it holds no key yet (D-23-2-08 A): it reports unhealthy until
/// the first fetch succeeds, and issuance is denied meanwhile.
///
/// # Errors
/// The [`SsoDownReason`] of the first rule that fails.
pub fn build_sso_identity(
    env: &SsoEnv,
    discovery: &dyn Fn() -> Result<DiscoveryWiring, SsoDownReason>,
) -> Result<Arc<dyn IdentityAssertionPort>, SsoDownReason> {
    build_sso_wired(env, discovery).map(|(port, _)| port)
}

/// The typed reason discovery last failed (`sso_discovery_*`), when there is one. Fixed codes
/// only: no URL, userinfo or body.
pub type SsoDiagnostic = Arc<dyn Fn() -> Option<String> + Send + Sync>;

type SsoWired = (Arc<dyn IdentityAssertionPort>, Option<SsoDiagnostic>);

/// [`build_sso_identity`] plus the discovery diagnostic the runtime names in its denials.
fn build_sso_wired(
    env: &SsoEnv,
    discovery: &dyn Fn() -> Result<DiscoveryWiring, SsoDownReason>,
) -> Result<SsoWired, SsoDownReason> {
    if let Some(name) = env.invalid {
        return Err(SsoDownReason::EnvNotUnicode(name));
    }
    if env.jwks.is_some() && env.discovery_issuer.is_some() {
        return Err(SsoDownReason::KeySourcesConflict);
    }
    if env.discovery_issuer.is_none() && env.tuning_set() {
        return Err(SsoDownReason::TuningWithoutDiscovery);
    }
    let jwks = match env.discovery_issuer {
        Some(_) => None,
        None => Some(
            env.jwks
                .as_deref()
                .ok_or(SsoDownReason::Missing("MAOS_SSO_JWKS"))?,
        ),
    };
    let issuers_raw = env
        .issuers
        .as_deref()
        .ok_or(SsoDownReason::Missing("MAOS_SSO_ISSUERS"))?;
    let audience = env
        .audience
        .as_deref()
        .ok_or(SsoDownReason::Missing("MAOS_SSO_AUDIENCE"))?;
    let algs: Vec<OidcAlgorithm> = env
        .algs
        .as_deref()
        .unwrap_or("RS256,ES256")
        .split(',')
        .filter_map(|s| match s.trim() {
            "RS256" => Some(OidcAlgorithm::Rs256),
            "ES256" => Some(OidcAlgorithm::Es256),
            _ => None,
        })
        .collect();
    if algs.is_empty() {
        return Err(SsoDownReason::NoAlgorithms);
    }
    let issuers: Vec<&str> = issuers_raw
        .split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    match (jwks, env.discovery_issuer.as_deref()) {
        (Some(jwks), _) => {
            let verifier = OidcVerifier::from_static_jwks(jwks, &algs, &issuers, audience)
                .map_err(|e| SsoDownReason::StaticVerifier(e.to_string()))?;
            if !verifier.is_healthy() {
                return Err(SsoDownReason::Unhealthy);
            }
            let port: Arc<dyn IdentityAssertionPort> = Arc::new(verifier);
            Ok((port, None))
        }
        (None, Some(issuer)) => {
            start_discovering(env, issuer, &algs, &issuers, audience, discovery)
        }
        (None, None) => Err(SsoDownReason::Missing("MAOS_SSO_JWKS")),
    }
}

#[cfg(feature = "online-adapters")]
fn start_discovering(
    env: &SsoEnv,
    issuer: &str,
    algs: &[OidcAlgorithm],
    issuers: &[&str],
    audience: &str,
    discovery: &dyn Fn() -> Result<DiscoveryWiring, SsoDownReason>,
) -> Result<SsoWired, SsoDownReason> {
    use maos_sso::discovery::{DiscoveringVerifier, DiscoveryConfig};

    let seconds = |raw: &str, name: &'static str| {
        raw.trim()
            .parse::<u64>()
            .map_err(|_| SsoDownReason::TuningInvalid(name))
    };
    let mut config = DiscoveryConfig::new(issuer);
    if let Some(raw) = env.jwks_ttl_secs.as_deref() {
        config = config.with_ttl_secs(seconds(raw, "MAOS_SSO_JWKS_TTL_SECS")?);
    }
    if let Some(raw) = env.jwks_min_refresh_secs.as_deref() {
        config = config.with_min_refresh_secs(seconds(raw, "MAOS_SSO_JWKS_MIN_REFRESH_SECS")?);
    }
    let wiring = discovery()?;
    let verifier = DiscoveringVerifier::start(
        config,
        algs,
        issuers,
        audience,
        wiring.fetcher,
        wiring.clock,
    )
    .map_err(SsoDownReason::Discovery)?;
    let verifier = Arc::new(verifier);
    let probe = Arc::clone(&verifier);
    let port: Arc<dyn IdentityAssertionPort> = verifier;
    let diagnostic: SsoDiagnostic = Arc::new(move || probe.last_error().map(|e| e.to_string()));
    Ok((port, Some(diagnostic)))
}

#[cfg(not(feature = "online-adapters"))]
fn start_discovering(
    _env: &SsoEnv,
    _issuer: &str,
    _algs: &[OidcAlgorithm],
    _issuers: &[&str],
    _audience: &str,
    _discovery: &dyn Fn() -> Result<DiscoveryWiring, SsoDownReason>,
) -> Result<SsoWired, SsoDownReason> {
    Err(SsoDownReason::DiscoveryUnsupportedBuild)
}

fn now_ns() -> Result<u64, std::time::SystemTimeError> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos().min(u128::from(u64::MAX)) as u64)
}

/// Append ONE out-of-kernel `identity.asserted` (kind = 30) row to the
/// Transparency Log (Story 11.4c AC2).
///
/// This write helper lives in `maos-bin` — the composition root / writer side —
/// NOT in `maos-audit`, which is read-only by design (Story 9.2 Decision A.2,
/// enforced by the `maos-audit-read-only` gate). Every OTHER Transparency-Log
/// row is written by the kernel's `TransparencyLogAdapter::insert_frame_event`,
/// which takes the kernel-core `FrameKind` enum; `IdentityAsserted` is
/// deliberately NOT a kernel-core `FrameKind` (adding it would be an L1
/// kernel-core delta — FORBIDDEN), so the `maos-sso` verified-principal flow
/// persists this provenance row directly from the composition root.
///
/// # Row shape
///
/// - `frame_id`         — 16 cryptographically-random bytes (`getrandom`); a PK
///                        collision (vanishing at 128 bits) surfaces as
///                        `AuditError::Query`, NEVER swallowed.
/// - `timestamp_ns`     — `decision_time_ns` (the IdP's assertion instant).
/// - `spirit_pid` /
///   `boot_nonce`       — the kernel context the assertion is bound to.
/// - `capability_token` — `NULL` (no capability mediates an identity assertion).
/// - `kind`             — `30` (renders as `"identity.asserted"` on read).
/// - `intent`           — `"identity.asserted"`.
/// - `payload_redacted` — compact JSON
///   `{"subject","issuer","capability_key","decision_time_ns"}`.
/// - `origin`           — `FrameOrigin::HumanAuthored = 0`: a NON-kernel origin.
///                        Reuses the domain enum so the discriminator cannot
///                        drift from `i3`.
///
/// Fail-closed: any SQLite, serialization, or entropy error returns
/// `AuditError` — no silent `INSERT OR IGNORE`. The `transparency_log` table is
/// created by the kernel; this helper does NOT create it and returns an error
/// if it is absent (single-sourced schema, no drift).
pub fn append_identity_asserted(
    db_path: &Path,
    spirit_pid: u32,
    boot_nonce: u64,
    subject: &str,
    issuer: &str,
    capability_key: &str,
    decision_time_ns: u64,
) -> Result<(), AuditError> {
    let payload = serde_json::json!({
        "subject": subject,
        "issuer": issuer,
        "capability_key": capability_key,
        "decision_time_ns": decision_time_ns,
    });
    append_raw_row(
        db_path,
        spirit_pid,
        boot_nonce,
        decision_time_ns,
        30, // kind — identity.asserted
        "identity.asserted",
        &serde_json::to_vec(&payload)?,
        None,
    )
}

/// Most newly pending gap keys one log may hold across sinks. Historical keys imported from
/// the old schema are excluded; retire them only when that sink has durable progress.
/// A full pending set refuses new transitions rather than evicting an unresolved gap.
pub const MAX_PENDING_GAP_KEYS: i64 = 4096;

/// Domain separation and version of the gap-transition digest. A change of the canonical
/// encoding MUST bump both this tag and [`GAP_KEY_VERSION`].
const GAP_DOMAIN_V1: &[u8] = b"maos.siem.gap.transition.v1\0";
const GAP_KEY_VERSION: i64 = 1;

const GAP_KEYS_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS siem_gap_keys (\
         digest BLOB NOT NULL PRIMARY KEY, \
         version INTEGER NOT NULL, \
         sink TEXT NOT NULL, \
         through INTEGER NOT NULL, \
         legacy INTEGER NOT NULL DEFAULT 0\
     ) WITHOUT ROWID; \
     CREATE INDEX IF NOT EXISTS siem_gap_keys_by_sink ON siem_gap_keys(sink, through)";

fn prepare_gap_keys(conn: &rusqlite::Connection) -> Result<(), AuditError> {
    conn.execute_batch(GAP_KEYS_SCHEMA)
        .map_err(AuditError::Query)?;
    migrate_legacy_gap_keys(conn)
}

fn invalid_siem_payload(what: &'static str) -> AuditError {
    AuditError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, what))
}

/// The typed gap transition a `siem.gap` payload names.
#[derive(serde::Deserialize)]
struct GapTransition<'a> {
    sink: &'a str,
    from: i64,
    to: i64,
    segment_seq: i64,
}

fn valid_siem_sink_hash(sink: &str) -> bool {
    sink.len() == 64
        && sink
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

impl<'a> GapTransition<'a> {
    fn parse(payload: &'a [u8]) -> Option<Self> {
        let gap: Self = serde_json::from_slice(payload).ok()?;
        (valid_siem_sink_hash(gap.sink)
            && gap.from >= 0
            && gap.from <= gap.to
            && gap.segment_seq >= 0)
            .then_some(gap)
    }

    /// `SHA-256(domain || len(sink) || sink || from || to || segment_seq)`, integers big-endian.
    /// The digest is not a MAC: it keeps the gap text out of the store and keeps sinks and
    /// transitions distinct, nothing more.
    fn digest(&self) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(GAP_DOMAIN_V1);
        hash.update(
            u64::try_from(self.sink.len())
                .unwrap_or(u64::MAX)
                .to_be_bytes(),
        );
        hash.update(self.sink.as_bytes());
        hash.update(self.from.to_be_bytes());
        hash.update(self.to.to_be_bytes());
        hash.update(self.segment_seq.to_be_bytes());
        hash.finalize().into()
    }
}

/// Convert legacy raw-JSON keys in the caller's transaction, then drop the old table.
/// Unparseable keys cannot match a valid transition; they are not retained.
fn migrate_legacy_gap_keys(conn: &rusqlite::Connection) -> Result<(), AuditError> {
    let legacy: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' \
             AND name = 'siem_journaled_gaps')",
            [],
            |row| row.get(0),
        )
        .map_err(AuditError::Read)?;
    if !legacy {
        return Ok(());
    }
    {
        let mut read = conn
            .prepare("SELECT transition FROM siem_journaled_gaps")
            .map_err(AuditError::Read)?;
        let mut write = conn
            .prepare(
                "INSERT INTO siem_gap_keys(digest, version, sink, through, legacy) \
                 VALUES (?1, ?2, ?3, ?4, 1) \
                 ON CONFLICT(digest) DO NOTHING",
            )
            .map_err(AuditError::Query)?;
        let mut rows = read.query([]).map_err(AuditError::Read)?;
        while let Some(row) = rows.next().map_err(AuditError::Read)? {
            let bytes: Vec<u8> = row.get(0).map_err(AuditError::Read)?;
            if let Some(gap) = GapTransition::parse(&bytes) {
                write
                    .execute(rusqlite::params![
                        gap.digest().as_slice(),
                        GAP_KEY_VERSION,
                        gap.sink,
                        gap.to
                    ])
                    .map_err(AuditError::Query)?;
            }
        }
    }
    conn.execute("DROP TABLE siem_journaled_gaps", [])
        .map_err(AuditError::Query)?;
    Ok(())
}

enum GapKey<'c> {
    /// The transition already has a committed key: nothing to journal.
    Duplicate,
    /// The key is inserted in this open transaction; committing it commits the journal row too.
    Fresh(rusqlite::Transaction<'c>),
}

fn reserve_gap_key<'c>(
    conn: &'c rusqlite::Connection,
    payload: &[u8],
) -> Result<GapKey<'c>, AuditError> {
    let gap =
        GapTransition::parse(payload).ok_or_else(|| invalid_siem_payload("siem.gap payload"))?;
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)
        .map_err(AuditError::Query)?;
    prepare_gap_keys(&tx)?;
    let digest = gap.digest();
    let known: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM siem_gap_keys WHERE digest = ?1)",
            [&digest[..]],
            |row| row.get(0),
        )
        .map_err(AuditError::Read)?;
    if known {
        // Commit the migration (and nothing else) so a converted legacy table is not redone.
        tx.commit().map_err(AuditError::Query)?;
        return Ok(GapKey::Duplicate);
    }
    // Only keys born pending count against the bound: keys migrated from the raw-JSON table
    // are fixed historical state (possibly of another sink configuration) and never admit-block.
    let pending: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM siem_gap_keys WHERE legacy = 0",
            [],
            |row| row.get(0),
        )
        .map_err(AuditError::Read)?;
    if pending >= MAX_PENDING_GAP_KEYS {
        return Err(invalid_siem_payload("siem gap key bound reached"));
    }
    tx.execute(
        "INSERT INTO siem_gap_keys(digest, version, sink, through) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![&digest[..], GAP_KEY_VERSION, &gap.sink, gap.to],
    )
    .map_err(AuditError::Query)?;
    Ok(GapKey::Fresh(tx))
}

/// Delete the gap keys of `sink` that the durable cursor has passed (`through` = its
/// insertion id). A reset retires nothing: it rewinds the cursor, replay revisits the gaps
/// and the surviving keys dedupe them; progress past them retires them later.
fn retire_gap_keys(db_path: &Path, sink: &str, through: i64) -> Result<(), AuditError> {
    let conn = open_siem_connection(db_path)?;
    let tx = rusqlite::Transaction::new_unchecked(&conn, rusqlite::TransactionBehavior::Immediate)
        .map_err(AuditError::Query)?;
    prepare_gap_keys(&tx)?;
    tx.execute(
        "DELETE FROM siem_gap_keys WHERE sink = ?1 AND through <= ?2",
        rusqlite::params![sink, through],
    )
    .map_err(AuditError::Query)?;
    tx.commit().map_err(AuditError::Query)
}

/// The SIEM journal's connection: it waits for the kernel adapter's lock rather than lose a
/// gap/reset row or a retirement to `SQLITE_BUSY`, and commits with a full sync so a cursor
/// persisted after the commit never outlives the gap row and its key.
fn open_siem_connection(db_path: &Path) -> Result<rusqlite::Connection, AuditError> {
    let resolved = maos_iac::adapter::transparency_log::canonical_log_path(db_path)
        .unwrap_or_else(|_| db_path.to_path_buf());
    let conn = open_log_connection(&resolved, LogRole::Segment).map_err(AuditError::Open)?;
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(AuditError::Open)?;
    conn.pragma_update(None, "synchronous", "FULL")
        .map_err(AuditError::Open)?;
    Ok(conn)
}

/// Journal one `siem.gap` or `siem.cursor.reset` row (Story 23-4, D-23-4-06 A / -08 A) into
/// the LIVE Transparency Log: a raw kind-4 `telemetry.event` row (no kernel `FrameKind`
/// variant, no payload beyond the ids or reason code), written like `identity.asserted`.
///
/// The intent [`SIEM_GAP_RETIRE_INTENT`] is not a row: it retires dedupe keys (see there).
///
/// # Errors
/// Any SQLite, serialization or clock error; the exporter then moves nothing and retries.
pub fn append_siem_event(
    db_path: &Path,
    boot_nonce: u64,
    intent: &str,
    payload: &serde_json::Value,
) -> Result<(), AuditError> {
    if intent == SIEM_GAP_RETIRE_INTENT {
        let sink = payload
            .get("sink")
            .and_then(serde_json::Value::as_str)
            .filter(|sink| valid_siem_sink_hash(sink))
            .ok_or_else(|| invalid_siem_payload("siem.gap.retire sink"))?;
        let through = payload
            .get("through")
            .and_then(serde_json::Value::as_i64)
            .filter(|through| *through >= 0)
            .ok_or_else(|| invalid_siem_payload("siem.gap.retire through"))?;
        return retire_gap_keys(db_path, sink, through);
    }
    let now = now_ns().map_err(|error| AuditError::Io(std::io::Error::other(error)))?;
    append_raw_row(
        db_path,
        0,
        boot_nonce,
        now,
        4, // kind — telemetry.event
        intent,
        &serde_json::to_vec(payload)?,
        Some(Duration::from_secs(5)),
    )
}

#[allow(clippy::too_many_arguments)]
fn append_raw_row(
    db_path: &Path,
    spirit_pid: u32,
    boot_nonce: u64,
    timestamp_ns: u64,
    kind: i64,
    intent: &str,
    payload: &[u8],
    busy_wait: Option<Duration>,
) -> Result<(), AuditError> {
    let mut frame_id = [0u8; 16];
    getrandom::fill(&mut frame_id)
        .map_err(|e| AuditError::Io(std::io::Error::new(std::io::ErrorKind::Other, e)))?;

    let spirit_pid_i = i64::try_from(spirit_pid).map_err(|_| AuditError::ValueOverflow {
        field: "spirit_pid",
        value: spirit_pid.into(),
    })?;
    let boot_nonce_i = i64::try_from(boot_nonce).map_err(|_| AuditError::ValueOverflow {
        field: "boot_nonce",
        value: boot_nonce,
    })?;
    let timestamp_ns_i = i64::try_from(timestamp_ns).map_err(|_| AuditError::ValueOverflow {
        field: "timestamp_ns",
        value: timestamp_ns,
    })?;

    let conn = if busy_wait.is_some() {
        open_siem_connection(db_path)?
    } else {
        // `identity.asserted` keeps its original no-wait behaviour.
        // No wait: a busy log fails at once, as before the opener (it sets 5 s by default).
        maos_iac::adapter::transparency_log::open_log_connection_with_busy_timeout(
            db_path,
            LogRole::Segment,
            0,
        )
        .map_err(AuditError::Open)?
    };

    // Plain INSERT (NOT `INSERT OR IGNORE`): a frame_id PK collision surfaces as
    // SQLITE_CONSTRAINT_PRIMARYKEY → AuditError::Query rather than being silently
    // swallowed (Story 11.4c "fail closed" requirement).
    // A gap's idempotency key is a digest of its typed transition in the same database; it
    // commits atomically with the journal row, but is not a row that rotation or expiry can
    // remove. It is retired only after the cursor moves durably past it (`siem.gap.retire`).
    // Neither a failed cursor rename nor a crash between the SQLite commit and cursor
    // persistence can cause a second row for the same transition.
    let gap = if busy_wait.is_some() && intent == "siem.gap" {
        match reserve_gap_key(&conn, payload)? {
            GapKey::Duplicate => return Ok(()),
            GapKey::Fresh(tx) => Some(tx),
        }
    } else {
        None
    };
    // Preserve the live-row idempotency check for cursor resets.
    if busy_wait.is_some() && gap.is_none() {
        let present: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM transparency_log WHERE intent = ?1 \
                 AND payload_redacted = ?2)",
                rusqlite::params![intent, payload],
                |row| row.get(0),
            )
            .map_err(AuditError::Read)?;
        if present {
            return Ok(());
        }
    }
    conn.execute(
        "INSERT INTO transparency_log \
         (frame_id, timestamp_ns, spirit_pid, boot_nonce, capability_token, \
          kind, intent, payload_redacted, origin) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        rusqlite::params![
            &frame_id[..],                                                  // frame_id
            timestamp_ns_i,                                                 // timestamp_ns
            spirit_pid_i,                                                   // spirit_pid
            boot_nonce_i,                                                   // boot_nonce
            Option::<&[u8]>::None, // capability_token = NULL
            kind,                  // kind
            intent,                // intent
            payload,               // payload_redacted (compact JSON)
            maos_domain::invariants::i3::FrameOrigin::HumanAuthored as i64, // origin = 0 (non-kernel)
        ],
    )
    .map_err(AuditError::Query)?;
    if let Some(tx) = gap {
        tx.commit().map_err(AuditError::Query)?;
    }

    Ok(())
}

#[cfg(test)]
mod available_arm_tests {
    //! Prove the `Available` arms route through the REAL adapters (not the stub).
    //! These are the falsifiers for the composition-root integration: a stub
    //! returns Ok-without-verifying / plaintext / Ok-without-forwarding; the
    //! real arms deny a forged assertion, emit ciphertext, and forward records.
    //!
    //! The offline RS256 OIDC fixtures are pulled byte-exact from
    //! `crates/maos-sso/tests/fixtures.rs` via `include_str!` + a tiny extractor,
    //! so this test can never drift from the trusted token material.
    use super::*;
    use maos_audit::{query, AuditEntry};
    use maos_kernel_core::security::RingCryptoProvider;
    use maos_secrets::LocalMasterKeyKms;
    use maos_siem::SiemExporter;
    use maos_sso::{OidcAlgorithm, OidcVerifier};
    use rusqlite::Connection;
    use tempfile::TempDir;

    const SSO_FIXTURES_SRC: &str = include_str!("../../maos-sso/tests/fixtures.rs");
    const ISS_GOOD: &str = "https://idp.maos.example";
    const AUD_EXPECTED: &str = "maos-deploy-alpha";

    /// Extract `pub const <NAME>: &str = "<value>";` byte-exact from the
    /// maos-sso fixture source (no hand-transcription of long base64 tokens).
    fn fixture(const_name: &str) -> String {
        let needle = format!("pub const {const_name}: &str = \"");
        let start = SSO_FIXTURES_SRC
            .find(&needle)
            .unwrap_or_else(|| panic!("fixture const {const_name} not found"))
            + needle.len();
        // Scan the Rust string literal, unescaping `\"` → `"` and `\\` → `\`,
        // stopping at the closing unescaped quote. (The JWKS constant embeds
        // escaped quotes; the base64 token constants have none.)
        let bytes = SSO_FIXTURES_SRC.as_bytes();
        let mut i = start;
        let mut out = String::new();
        while i < bytes.len() {
            match bytes[i] {
                b'\\' if i + 1 < bytes.len() => {
                    out.push(bytes[i + 1] as char);
                    i += 2;
                }
                b'"' => break,
                c => {
                    out.push(c as char);
                    i += 1;
                }
            }
        }
        out
    }

    const SCHEMA_SQL: &str = "CREATE TABLE IF NOT EXISTS transparency_log (
        frame_id BLOB NOT NULL PRIMARY KEY,
        timestamp_ns INTEGER NOT NULL,
        spirit_pid INTEGER NOT NULL,
        boot_nonce INTEGER NOT NULL,
        capability_token BLOB,
        kind INTEGER NOT NULL,
        intent TEXT NOT NULL,
        payload_redacted BLOB NOT NULL,
        origin INTEGER NOT NULL
    );";

    fn temp_tl() -> (TempDir, std::path::PathBuf) {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("tl.sqlite");
        let conn = Connection::open(&path).expect("open");
        conn.execute_batch(SCHEMA_SQL).expect("schema");
        (dir, path)
    }

    /// `identity.asserted` keeps its no-wait behaviour: a log another writer holds fails at once
    /// and does not wait the opener's default 5 s.
    #[test]
    fn identity_asserted_does_not_wait_for_a_busy_log() {
        let (_dir, path) = temp_tl();
        let holder = Connection::open(&path).expect("holder");
        holder.execute_batch("BEGIN IMMEDIATE").expect("hold");
        let started = std::time::Instant::now();
        let result = append_identity_asserted(&path, 1, 1, "s", "i", "k", 1);
        assert!(result.is_err(), "the log is held");
        assert!(
            started.elapsed() < Duration::from_millis(1500),
            "{:?}",
            started.elapsed()
        );
    }

    fn verifier() -> Arc<dyn IdentityAssertionPort> {
        let jwks = fixture("JWKS_KEY_A");
        Arc::new(
            OidcVerifier::from_static_jwks(
                &jwks,
                &[OidcAlgorithm::Rs256],
                &[ISS_GOOD],
                AUD_EXPECTED,
            )
            .expect("verifier from fixture JWKS"),
        )
    }

    #[allow(clippy::type_complexity)]
    fn build_runtime(
        sso: SubsystemState,
        kms: SubsystemState,
        siem: SubsystemState,
        identity_port: Option<Arc<dyn IdentityAssertionPort>>,
        kms_port: Option<Arc<dyn KeyManagementPort>>,
        siem_port: Option<Arc<dyn SiemProjectionPort>>,
        crypto: Option<Arc<dyn CryptoProvider>>,
        audit_db_path: Option<PathBuf>,
        siem_sink_path: Option<PathBuf>,
    ) -> EnterpriseRuntime {
        EnterpriseRuntime {
            config: EnterpriseConfig { sso, kms, siem },
            identity_port,
            kms_port,
            siem_port,
            crypto,
            audit_db_path,
            siem_sink_path,
            #[cfg(feature = "online-adapters")]
            siem_network: None,
            siem_watermark: std::sync::Mutex::new(None),
            #[cfg(feature = "online-adapters")]
            siem_idle: IdleGuard::default(),
            #[cfg(feature = "online-adapters")]
            cursor_rename: None,
            siem_cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            siem_delivery: tokio::sync::watch::channel(0).0,
            boot_nonce: 7,
            kms_probe: None,
            sso_down_reason: None,
            sso_diagnostic: None,
        }
    }

    #[cfg(not(feature = "kms-fault-inject"))]
    #[test]
    fn kms_available_seals_to_real_ciphertext() {
        let kms = LocalMasterKeyKms::from_master_key(&[0x42u8; 32]).expect("master key");
        let crypto: Arc<dyn CryptoProvider> = Arc::new(RingCryptoProvider);
        let rt = build_runtime(
            SubsystemState::Disabled,
            SubsystemState::Available,
            SubsystemState::Disabled,
            None,
            Some(Arc::new(kms)),
            None,
            Some(crypto),
            None,
            None,
        );
        let plaintext: &[u8] = b"collective-row-option-a-plaintext";
        let sealed = rt
            .seal_row_at_rest(plaintext)
            .expect("Available + healthy KMS MUST seal (real AEAD)");
        assert_ne!(
            sealed.as_slice(),
            plaintext,
            "sealed output MUST differ from plaintext (real AEAD, not the stub passthrough)"
        );
        assert!(
            sealed.len() > plaintext.len(),
            "sealed output MUST carry AEAD overhead (wrapped DEK + nonce + tag)"
        );
    }

    #[cfg(not(feature = "sso-fault-inject"))]
    #[test]
    fn sso_available_denies_forged_assertions() {
        let rt = build_runtime(
            SubsystemState::Available,
            SubsystemState::Disabled,
            SubsystemState::Disabled,
            Some(verifier()),
            None,
            None,
            None,
            None,
            None,
        );
        // A stub would return Ok(()) for ANY assertion. The real Available arm
        // invokes OidcVerifier::verify and DENIES wrong-key / expired tokens.
        for forged in [fixture("TOKEN_WRONG_KEY"), fixture("TOKEN_EXPIRED")] {
            match rt.issue_under_principal(42, &forged, "cap-test") {
                Err(EnterpriseFailure::SsoIssuanceDenied { .. }) => {}
                other => panic!(
                    "Available SSO MUST deny a forged/expired assertion via real verify; got {other:?}"
                ),
            }
        }
    }

    #[test]
    fn sso_available_persists_identity_asserted_on_valid_assertion() {
        let (_dir, tl) = temp_tl();
        let rt = build_runtime(
            SubsystemState::Available,
            SubsystemState::Disabled,
            SubsystemState::Disabled,
            Some(verifier()),
            None,
            None,
            None,
            Some(tl.clone()),
            None,
        );
        let good = fixture("TOKEN_GOOD_RS256");
        rt.issue_under_principal(42, &good, "cap-test")
            .expect("a validly-signed, in-claim-window assertion MUST verify + issue");
        let rows = query(&tl, AuditFilter::default()).expect("read TL");
        let asserted: Vec<&AuditEntry> = rows
            .iter()
            .filter(|r| r.kind == "identity.asserted")
            .collect();
        assert_eq!(
            asserted.len(),
            1,
            "exactly one out-of-kernel identity.asserted row MUST be persisted on a verified issuance"
        );
        assert_eq!(asserted[0].spirit_pid, 42);
    }

    #[test]
    fn identity_asserted_does_not_mint_an_unvalidated_audit_shard() {
        let dir = TempDir::new().expect("dir");
        let unvalidated = dir.path().join("teams/security/transparency.sqlite");
        std::fs::create_dir_all(unvalidated.parent().unwrap()).expect("team directory");

        assert!(append_identity_asserted(
            &unvalidated,
            7,
            11,
            "subject",
            "issuer",
            "capability",
            1,
        )
        .is_err());
        assert!(
            !unvalidated.exists(),
            "the raw kind-30 writer must not create an unvalidated team shard"
        );
    }

    #[test]
    fn siem_available_forwards_redacted_records_to_file() {
        maos_kernel_core::capability::cap_tokens::init_monotonic_base();
        let (_dir, tl) = temp_tl();
        append_identity_asserted(&tl, 7, 0, "subj", "iss", "cap", 1)
            .expect("seed identity.asserted row");
        let sink_dir = TempDir::new().expect("sink dir");
        let sink = sink_dir.path().join("siem.log");
        let rt = build_runtime(
            SubsystemState::Disabled,
            SubsystemState::Disabled,
            SubsystemState::Available,
            None,
            None,
            Some(Arc::new(SiemExporter)),
            None,
            Some(tl.clone()),
            Some(sink.clone()),
        );
        let tick = rt
            .forward_audit_to_siem()
            .expect("Available SIEM MUST forward to the file sink");
        assert!(
            tick.delivered >= 1,
            "forwarded count MUST reflect the seeded record"
        );
        // The process-local watermark holds: a second tick re-sends nothing.
        assert_eq!(
            rt.forward_audit_to_siem().expect("second tick").delivered,
            0
        );
        let cutoff = rt.siem_watermark.lock().unwrap().unwrap();
        append_identity_asserted(&tl, 7, 0, "late", "iss", "cap", cutoff).unwrap();
        append_identity_asserted(&tl, 7, 0, "new", "iss", "cap", cutoff + 1).unwrap();
        assert_eq!(
            rt.forward_audit_to_siem().expect("third tick").delivered,
            1,
            "the cutoff is exclusive, even for a newly inserted row at that timestamp"
        );
        let contents = std::fs::read_to_string(&sink).expect("sink readable");
        assert!(
            !contents.is_empty(),
            "the localhost file sink MUST contain the forwarded frame(s)"
        );
    }

    #[test]
    fn siem_sink_down_buffers_and_reports_a_real_count() {
        maos_kernel_core::capability::cap_tokens::init_monotonic_base();
        let dir = TempDir::new().expect("dir");
        let tl = dir.path().join("tl.sqlite");
        let conn = Connection::open(&tl).expect("open");
        conn.execute_batch(SCHEMA_SQL).expect("schema");
        append_identity_asserted(&tl, 1, 0, "a", "b", "c", 1).expect("seed row 1");
        append_identity_asserted(&tl, 2, 0, "d", "e", "f", 2).expect("seed row 2");
        // A directory is not openable as an append-file → forward_to_file I/O error.
        let unwritable_sink = dir.path().join("unwritable-dir-sink");
        std::fs::create_dir_all(&unwritable_sink).expect("dir sink");
        let rt = build_runtime(
            SubsystemState::Disabled,
            SubsystemState::Disabled,
            SubsystemState::Available,
            None,
            None,
            Some(Arc::new(SiemExporter)),
            None,
            Some(tl.clone()),
            Some(unwritable_sink),
        );
        match rt.forward_audit_to_siem() {
            Err(EnterpriseFailure::SiemSinkDown {
                buffered, reason, ..
            }) => {
                assert_eq!(reason, "siem_sink_file_io");
                assert_eq!(
                    buffered,
                    Some(2),
                    "buffered MUST equal the 2 records the TL holds matching the filter (never silently dropped)"
                );
            }
            other => panic!(
                "sink-down MUST surface SiemSinkDown with the real buffered count; got {other:?}"
            ),
        }
    }

    #[cfg(unix)]
    #[test]
    fn non_unicode_siem_paths_never_select_a_lossy_replacement() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;

        let select = |key: &str, endpoint: bool| {
            configure_siem_from_lookup(
                |name| {
                    if name == key {
                        Some(OsString::from_vec(b"invalid-\xff".to_vec()))
                    } else if endpoint && name == "MAOS_SIEM_ENDPOINT" {
                        Some(OsString::from("192.0.2.1:6514"))
                    } else {
                        None
                    }
                },
                &[],
                Arc::new(crate::bounded_resolver::system()),
            )
        };
        assert!(select("MAOS_SIEM_FILE", false).unwrap().is_none());
        assert_eq!(
            select("MAOS_SIEM_FILE", true).unwrap_err(),
            SiemBootRefusal::Conflict
        );
        #[cfg(feature = "online-adapters")]
        {
            assert_eq!(
                select("MAOS_SIEM_CA_FILE", true).unwrap_err(),
                SiemBootRefusal::CaInvalid
            );
            assert_eq!(
                select("MAOS_SIEM_CLIENT_CERT_FILE", true).unwrap_err(),
                SiemBootRefusal::ClientCertInvalid
            );
        }
        #[cfg(not(feature = "online-adapters"))]
        assert_eq!(
            select("MAOS_SIEM_CA_FILE", true).unwrap_err(),
            SiemBootRefusal::UnsupportedBuild
        );
    }
}

/// Story 23-2 round 2 (C8): a denial while discovery is down names the typed reason the
/// verifier recorded, and nothing of the issuer URL.
#[cfg(all(test, feature = "online-adapters"))]
mod discovery_denial_tests {
    use super::*;
    use maos_kernel_core::security::RingCryptoProvider;
    use maos_sso::discovery::{Clock, FetchError, Fetcher};
    use std::time::Instant;

    struct Down;
    impl Fetcher for Down {
        fn get(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
            Err(FetchError::Unavailable)
        }
    }
    struct Still;
    impl Clock for Still {
        fn now_millis(&self) -> u64 {
            0
        }
    }

    #[test]
    fn a_denial_while_discovery_is_down_names_the_typed_reason_and_no_url() {
        const ISSUER: &str = "https://idp-canary.example";
        let env = SsoEnv {
            issuers: Some(ISSUER.to_owned()),
            audience: Some("aud".to_owned()),
            discovery_issuer: Some(ISSUER.to_owned()),
            ..SsoEnv::default()
        };
        let crypto: Arc<dyn CryptoProvider> = Arc::new(RingCryptoProvider);
        let runtime = EnterpriseRuntime::from_env_with(
            &env,
            &|| Ok(DiscoveryWiring::new(Arc::new(Down), Arc::new(Still))),
            crypto,
            std::env::temp_dir().join("maos-23-2-denial-never-written.sqlite"),
            1,
            None,
            None,
        )
        .expect("a runtime builds");
        // The first refresh runs on the refresher thread: wait for the observable, fail at the
        // deadline.
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            let Err(EnterpriseFailure::SsoIssuanceDenied { reason, .. }) =
                runtime.verify_principal_for_issuance(42, "a.b.c")
            else {
                panic!("an unhealthy discovery verifier must deny");
            };
            if reason.contains("sso_discovery_document_fetch_failed") {
                assert!(!reason.contains("idp-canary"), "{reason}");
                return;
            }
            assert!(
                Instant::now() < until,
                "the typed reason never surfaced: {reason}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
mod operator_principal_24_1_tests {
    //! Story 24.1 (S1) — the operator principal is built from the verifier's RESULT only, SSO
    //! `Disabled` is the single case that yields no principal, and nothing downgrades.
    use super::*;
    use maos_domain::ports::{
        IdentityError, OperatorActorKind, UtcNumericDate, VerifiedOperatorValidity,
    };

    struct Port {
        with_validity: bool,
        accept: bool,
    }

    impl IdentityAssertionPort for Port {
        fn verify(&self, _assertion: &str) -> Result<AuthenticatedPrincipal, IdentityError> {
            if !self.accept {
                return Err(IdentityError::SignatureInvalid);
            }
            let validity = self.with_validity.then(|| {
                VerifiedOperatorValidity::from_verified_claims(
                    "https://idp.example",
                    "maos-door",
                    "alice",
                    None,
                    None,
                    UtcNumericDate::from_secs(4_000_000_000).unwrap(),
                )
                .unwrap()
            });
            Ok(AuthenticatedPrincipal {
                subject: "alice".to_string(),
                issuer: "https://idp.example".to_string(),
                audience: "maos-door".to_string(),
                attributes: std::collections::HashMap::from([(
                    "role".to_string(),
                    "ops".to_string(),
                )]),
                validity,
            })
        }

        fn is_healthy(&self) -> bool {
            true
        }
    }

    fn runtime(sso: SubsystemState, port: Option<Port>) -> EnterpriseRuntime {
        let mut config = EnterpriseConfig::empty();
        config.sso = sso;
        EnterpriseRuntime::from_ports(
            config,
            port.map(|p| Arc::new(p) as Arc<dyn IdentityAssertionPort>),
            None,
            None,
            None,
            None,
            None,
            7,
        )
    }

    #[test]
    fn configured_down_sso_never_downgrades() {
        let rt = runtime(SubsystemState::ConfiguredDown, None);
        assert!(rt.verify_operator_principal("a.b.c", &[], true).is_err());
    }

    #[test]
    fn invalid_assertion_is_refused_not_none() {
        let rt = runtime(
            SubsystemState::Available,
            Some(Port {
                with_validity: true,
                accept: false,
            }),
        );
        assert!(rt.verify_operator_principal("a.b.c", &[], true).is_err());
        assert!(rt.verify_operator_principal("a.b.c", &[], false).is_err());
    }

    #[test]
    fn verifier_result_without_validity_is_refused() {
        let rt = runtime(
            SubsystemState::Available,
            Some(Port {
                with_validity: false,
                accept: true,
            }),
        );
        assert!(matches!(
            rt.verify_operator_principal("a.b.c", &["role"], true),
            Err(EnterpriseFailure::SsoIssuanceDenied { .. })
        ));
    }

    #[test]
    fn disabled_sso_yields_no_principal() {
        let rt = runtime(SubsystemState::Disabled, None);
        assert_eq!(rt.verify_operator_principal("a.b.c", &[], true), Ok(None));
    }

    #[test]
    fn verified_assertion_yields_tagged_human_with_full_validity_even_with_empty_allowlist() {
        let rt = runtime(
            SubsystemState::Available,
            Some(Port {
                with_validity: true,
                accept: true,
            }),
        );
        let principal = rt
            .verify_operator_principal("a.b.c", &[], true)
            .expect("verified")
            .expect("principal");
        assert_eq!(principal.kind(), OperatorActorKind::HumanSso);
        assert!(principal.attributes().unwrap().is_empty());
        assert_eq!(principal.validity().unwrap().audience(), "maos-door");
        assert_eq!(
            principal.validity().unwrap().expires_at().secs(),
            4_000_000_000
        );
        assert_eq!(principal.key(), "operator:sso:19:https://idp.example:alice");
    }
}

#[cfg(test)]
mod issuer_key_binding_24_1_tests {
    //! Story 24.1 (R1) — one static `MAOS_SSO_JWKS` pools every key, so it cannot say which
    //! issuer owns which `kid`: a multi-issuer static configuration is refused.
    use super::*;

    const JWKS: &str = "{\"keys\":[{\"kty\":\"EC\",\"crv\":\"P-256\",\"alg\":\"ES256\",\"use\":\"sig\",\"kid\":\"k\",\"x\":\"OSKeJYTcqnaZipMtwVxmdcVqu8dODY9X27QTr7OxOsU\",\"y\":\"vBKwFBmCMOOIbEvXEVk5oQOrc4tfb6XWpEuElmziM5A\"}]}";

    fn env(issuers: &str) -> SsoEnv {
        SsoEnv {
            jwks: Some(JWKS.to_owned()),
            issuers: Some(issuers.to_owned()),
            audience: Some("aud".to_owned()),
            algs: Some("ES256".to_owned()),
            ..SsoEnv::default()
        }
    }

    fn build(issuers: &str) -> Result<Arc<dyn IdentityAssertionPort>, SsoDownReason> {
        build_sso_identity(&env(issuers), &|| {
            Err(SsoDownReason::DiscoveryUnsupportedBuild)
        })
    }

    /// **Plant (one site):** `crates/maos-sso/src/lib.rs`, in `from_static_jwks`, the anchor
    /// `        if rules.trusted_issuers.len() > 1 {` → `if false {`. Red: this test.
    #[test]
    fn a_static_key_set_with_two_issuers_is_refused_and_one_issuer_still_builds() {
        let refused = build("https://idp-a.example,https://idp-b.example");
        assert!(
            matches!(&refused, Err(SsoDownReason::StaticVerifier(why)) if why.contains("exactly one issuer")),
            "{:?}",
            refused.err()
        );
        assert!(build("https://idp-a.example").is_ok());
        assert!(build("https://idp-a.example, https://idp-a.example").is_ok());
    }

    /// Story 24.1 R2 finding 12 - through the runtime's typed verdict: a `kid`-less or
    /// unknown-`kid` JWT at a healthy static verifier is `Invalid` (401); only key material the
    /// verifier cannot use is `Unavailable` (503). The signature is junk: the key lookup is first.
    ///
    /// **Plant (one site):** `crates/maos-sso/src/lib.rs`, `verify_real`, anchor
    /// `                    .ok_or(IdentityError::SignatureInvalid)` → `.ok_or(IdentityError::JwksUnavailable)`.
    /// Red: this test (and `maos-sso` `kid_class_24_1_r2`).
    #[test]
    fn a_missing_or_unknown_kid_is_invalid_and_only_unusable_key_material_is_unavailable() {
        const NO_KID: &str = "eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCJ9.eyJpc3MiOiJodHRwczovL2lkcC1hLmV4YW1wbGUiLCJhdWQiOiJhdWQiLCJzdWIiOiJhbGljZSIsImV4cCI6OTk5OTk5OTk5OX0.c2ln";
        const UNKNOWN_KID: &str = "eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCIsImtpZCI6Im5vLXN1Y2gta2V5In0.eyJpc3MiOiJodHRwczovL2lkcC5leGFtcGxlIiwiYXVkIjoiYXVkIiwic3ViIjoiYWxpY2UiLCJleHAiOjk5OTk5OTk5OTl9.c2ln";
        let port = build("https://idp.example").expect("healthy static verifier");
        let mut config = EnterpriseConfig::empty();
        config.sso = SubsystemState::Available;
        let rt = EnterpriseRuntime::from_ports(config, Some(port), None, None, None, None, None, 7);
        for token in [NO_KID, UNKNOWN_KID] {
            assert_eq!(
                rt.verify_operator_assertion(token, &[]),
                Err(OperatorVerifyFailure::Invalid),
                "{token}"
            );
        }
    }
}

/// E36-REQ-155: the SIEM journal's write connection erases what it deletes (a delete through it leaves
/// no copy of the value in the file). The probe is the behaviour; the source is not read.
#[cfg(test)]
mod siem_connection_secure_delete {
    use super::*;

    #[test]
    fn the_siem_journal_connection_erases_what_it_deletes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("transparency.sqlite");
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE seed(x);")
            .unwrap();
        let conn = open_siem_connection(&path).unwrap();
        assert!(maos_tlog::testkit::delete_leaves_no_remnant(
            &conn, "main", &path
        ));
    }
}
