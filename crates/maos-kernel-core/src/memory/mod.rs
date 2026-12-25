#![forbid(unsafe_code)]

//! Memory Manager — supervised service per §4.2.
//!
//! Provides three named memory tiers (`private`, `shared`, `collective`)
//! and enforces I5 namespace scopes. Story 4.3 lands the three-tier
//! mechanics with Principal Namespace (ADR-026) and Self-Telemetry (FR56).
//!
//! ## Architecture references
//! - §4.2 (Memory Manager — three tiers + I5 enforcement)
//! - §4.0.7 (kernel does NOT interpret memory contents)
//! - ADR-026 (Principal Memory Namespace, binding-v0.5)
//! - §9.2 (memory.md universal-cohort convention)

pub mod for_spirit;
pub mod principal;
pub mod private;
pub mod read_entry_point;
pub mod self_telemetry;
pub mod shared;
#[cfg(any(test, debug_assertions))]
pub mod spill_test_faults;
pub mod write_entry_point; // Story 9.4b AC-5/AC-9 — region-enforcement chokepoint // Story 9.4b R1-COND / AC-9 — region-enforcement chokepoint (read side)

pub use maos_domain::ports::MemoryManagerPort;

pub use principal::PrincipalNamespaceIndex;
pub use private::PrivateMemoryStore;
pub use self_telemetry::SelfTelemetryAggregator;
pub use shared::SharedMemoryStore;

/// Per-identity memory-tier quota (Story 21.6, FR28). The kernel only refuses:
/// it never compacts, evicts or truncates. Usage per Spirit identity is logical
/// bytes (`key.len()` + `MemoryValue::approximate_len`) and logical entries;
/// limits are inclusive and come from operator configuration
/// (`security::operator_config::MemoryQuotaSection`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TierLimit {
    #[doc = "Maximum key + value bytes."]
    pub bytes: u64,
    #[doc = "Maximum logical entries."]
    pub entries: u64,
}

/// Operator-policy defaults (not workload measurements) — the single default source.
pub const DEFAULT_PRIVATE_LIMIT: TierLimit = TierLimit {
    bytes: 64 << 20,
    entries: 16_384,
};
/// See [`DEFAULT_PRIVATE_LIMIT`].
pub const DEFAULT_SHARED_LIMIT: TierLimit = TierLimit {
    bytes: 16 << 20,
    entries: 4_096,
};

/// Logical usage of one identity in one tier (visible to the tier stores).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Usage {
    bytes: u64,
    entries: u64,
}

impl Usage {
    /// Account one committed write: `old` is the prior charge of the same key.
    fn charge(&mut self, old: Option<u64>, new: u64) {
        self.bytes = self
            .bytes
            .saturating_sub(old.unwrap_or(0))
            .saturating_add(new);
        self.entries = self.entries.saturating_add(u64::from(old.is_none()));
    }

    fn credit(&mut self, bytes: u64, entries: u64) {
        debug_assert!(
            bytes <= self.bytes && entries <= self.entries,
            "credit exceeds charge"
        );
        self.bytes = self.bytes.saturating_sub(bytes);
        self.entries = self.entries.saturating_sub(entries);
    }
}

/// Charge for one logical entry.
fn entry_len(key: &str, value_len: u64) -> u64 {
    (key.len() as u64).saturating_add(value_len)
}

/// Refuse a write that grows either resource while a resulting total exceeds
/// its limit, so an identity pushed over one limit by a kernel-authored write
/// (the halt context) cannot grow through the other. A replacement that adds
/// no entry and no bytes always passes. Totals use checked arithmetic.
fn check(
    tier: MemoryTier,
    limit: TierLimit,
    used: Usage,
    old: Option<u64>,
    new: u64,
) -> Result<(), MemoryError> {
    let (entry, grow) = (
        u64::from(old.is_none()),
        new.saturating_sub(old.unwrap_or(0)),
    );
    let refuse = |resource, used, requested, limit| {
        Err(MemoryError::QuotaExceeded {
            tier,
            resource,
            used,
            requested,
            limit,
        })
    };
    if entry == 0 && grow == 0 {
        return Ok(());
    }
    if used
        .entries
        .checked_add(entry)
        .is_none_or(|n| n > limit.entries)
    {
        return refuse(QuotaResource::Entries, used.entries, entry, limit.entries);
    }
    if used.bytes.checked_add(grow).is_none_or(|n| n > limit.bytes) {
        return refuse(QuotaResource::Bytes, used.bytes, grow, limit.bytes);
    }
    Ok(())
}

/// Both tier stores carrying the operator-resolved quota (FR28).
pub fn open_stores(
    root: std::path::PathBuf,
    inline_threshold: usize,
    db: &std::path::Path,
) -> Result<(Arc<PrivateMemoryStore>, Arc<SharedMemoryStore>), MemoryError> {
    let quota = crate::security::operator_config::MemoryQuotaSection::resolve_from_env_and_disk();
    let private = PrivateMemoryStore::new(root, inline_threshold).with_quota(quota.private);
    let shared = SharedMemoryStore::open(db)?.with_quota(quota.shared);
    Ok((Arc::new(private), Arc::new(shared)))
}

/// Decision F — the registered set of storage backends the GDPR forget cascade
/// must account for.  This is the single source of truth shared with the
/// multi-backend erasure test: adding a backend here WITHOUT partitioning it
/// (proved-erased / proved-principal-empty) in that test FAILS the test, so a
/// new backend can never slip through unaudited.
pub const REGISTERED_ERASURE_BACKENDS: &[&str] = &["private", "principal_index", "shared", "loom"];

/// AC6 / R12 — the full set of erasure-class lineage ids the forget cascade
/// must stamp in the `ForgetReceipt`.  Mirrors the governance test
/// `erasure_class_lineage_ids` in `maos_domain::governance`.
pub const ERASURE_CLASS_LINEAGE_IDS: &[&str] = &[
    "compliance.claim.gdpr-erasure",
    "compliance.claim.legal-hold",
    "compliance.claim.retention-expiry",
];

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

#[cfg(feature = "spirit_test")]
use maos_spirit_sdk::spirit_test::{AttemptResult, IsolationHookPoint, ObservationResult};
#[cfg(feature = "spirit_test")]
use parking_lot::Mutex;

use crate::capability::cap_audit::VerifyOutcome;
use crate::capability::CapabilityRegistryAdapter;
use crate::iac::transparency_log::TransparencyLogAdapter;
use maos_domain::invariants::i1::CapabilityToken;
use maos_domain::memory::{
    CollectiveErrorKind, ExportEntry, ExportPayload, ForgetOutcome, ForgetReceipt, LegalHoldRecord,
    MemoryEntry, MemoryError, MemoryNamespace, MemoryTier, MemoryValue, PrincipalIndexRow,
    QuotaResource,
};
use maos_iac::adapter::transparency_log::AuditError;

// Re-exports above make PrivateMemoryStore, SharedMemoryStore,
// PrincipalNamespaceIndex available in this module scope.

#[allow(unused_imports)]
use maos_domain::invariants::i5::{MemoryScope, NamespaceKey};

/// Production Memory Manager adapter — implements `MemoryManagerPort`
/// with three-tier memory, Principal Namespace index, and I5 enforcement.
#[maos_attrs::i9_exempt(
    reason = "memory manager three-tier substrate — bounded by the per-identity tier quota (bytes + entries, operator [memory_quota], refused with MemoryError::QuotaExceeded; FR28) and the principal forget-cascade; per-Spirit-keyed map / per-Spirit-namespaced filesystem / sqlite table for ADR-026 principal namespace + I5 isolation; the forget serializer is bounded synchronization state that makes legal-hold check-and-act atomic, not pattern-learning"
)]
pub struct MemoryManagerAdapter {
    private: Arc<PrivateMemoryStore>,
    shared: Arc<SharedMemoryStore>,
    principal_index: Arc<PrincipalNamespaceIndex>,
    transparency_log: Arc<TransparencyLogAdapter>,
    next_frame_counter: AtomicU64,
    /// Serializes each legal-hold check with its complete per-principal
    /// forget action. The scope is one principal operation, not a whole
    /// multi-principal uninstall cascade.
    forget_serialization: std::sync::Mutex<()>,
    #[cfg(test)]
    forget_after_hold_check_hook: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Story 9.4b AC-5 — configured home jurisdiction; `None` disables region
    /// pinning (legacy / default-region semantics).  Every store write routes
    /// through `write_entry_point::enforce_region` against this value.
    home_region: Option<maos_domain::region::Region>,
    /// Principal write enforcement (sec-redteam SR-1 de-stub).  When `Some`,
    /// only spirit pids in the set may write to `MemoryNamespace::Principal`
    /// namespaces — all others receive `PrincipalWriteUnauthorized`.  When
    /// `None` (v0.3-β default / test scaffolding), all pids are allowed.
    /// The daemon composition root calls `.with_principal_write_enforcement()`
    /// then `authorize_principal_writes(pid)` per admitted spirit.
    principal_write_enforcement: Option<std::sync::RwLock<HashSet<u32>>>,
    /// Story 10.4a — injected collective memory port (Loom-lite, user-space).
    /// When `Some`, collective-tier operations delegate to this port.
    /// When `None`, they return `MemoryError::CollectiveNotYetAvailable`.
    collective_port: Option<Arc<dyn maos_domain::ports::CollectiveMemoryPort>>,
    /// Story 10.4a — injected capability registry for I1 mediation of
    /// collective-tier ops.  When `Some`, the cap-gated `collective_*`
    /// methods verify+audit the Spirit's token (I2) and scope-check before
    /// the port call.  When `None`, the mediated path is unavailable.
    capabilities: Option<Arc<crate::capability::CapabilityRegistryAdapter>>,
    /// Story 4.3 — cross-Spirit isolation hook (Story 4.5 corpus).
    /// Feature-gated so production builds carry zero runtime cost.
    #[cfg(feature = "spirit_test")]
    isolation_hook: Option<Arc<Mutex<dyn IsolationHookPoint + Send>>>,
}

impl MemoryManagerAdapter {
    pub fn new(
        private: Arc<PrivateMemoryStore>,
        shared: Arc<SharedMemoryStore>,
        principal_index: Arc<PrincipalNamespaceIndex>,
        transparency_log: Arc<TransparencyLogAdapter>,
    ) -> Self {
        Self {
            private,
            shared,
            principal_index,
            collective_port: None,
            capabilities: None,
            transparency_log,
            next_frame_counter: AtomicU64::new(0),
            forget_serialization: std::sync::Mutex::new(()),
            #[cfg(test)]
            forget_after_hold_check_hook: None,
            home_region: None,
            principal_write_enforcement: None,
            #[cfg(feature = "spirit_test")]
            isolation_hook: None,
        }
    }

    /// Discover durable rows by stable admitted identity, not a recycled audit pid.
    pub fn principal_ids_for_spirit(&self, identity: &str) -> Result<Vec<String>, MemoryError> {
        self.principal_index
            .principal_ids_for_owner(&format!("id-{}", hex::encode(identity)))
    }

    /// Story 9.4b AC-5 — pin this memory manager to a home jurisdiction.  Set at
    /// the composition root from `RegionSection::resolve_from_env_and_disk`.
    /// When unset (default), region pinning is disabled.
    pub fn with_home_region(mut self, home_region: Option<maos_domain::region::Region>) -> Self {
        self.home_region = home_region;
        self
    }

    /// Enable principal namespace write enforcement (sec-redteam SR-1).
    /// Once enabled, only spirit pids registered via
    /// [`authorize_principal_writes`] may write to `Principal` namespaces.
    pub fn with_principal_write_enforcement(mut self) -> Self {
        self.principal_write_enforcement = Some(std::sync::RwLock::new(HashSet::new()));
        self
    }

    /// Story 10.4a — inject the collective memory port (Loom-lite adapter).
    /// Set at the daemon composition root.  When `None` (default), collective
    /// operations return `MemoryError::CollectiveNotYetAvailable`.
    pub fn with_collective_port(
        mut self,
        port: Option<Arc<dyn maos_domain::ports::CollectiveMemoryPort>>,
    ) -> Self {
        self.collective_port = port;
        self
    }

    /// Story 10.4a — inject the capability registry for I1/I2 mediation of
    /// collective-tier ops.  Set at the daemon composition root alongside
    /// [`with_collective_port`].  The cap-gated `collective_*` methods require
    /// this to enforce I1 (capability check before the port call) and I2
    /// (verify_and_audit journals the TL frame).
    pub fn with_capabilities(
        mut self,
        capabilities: Option<Arc<crate::capability::CapabilityRegistryAdapter>>,
    ) -> Self {
        self.capabilities = capabilities;
        self
    }

    /// The unfenced store write for kernel- and operator-originated callers (the operator's
    /// halt context). Spirit-facing paths go through [`MemoryManagerPort::write`], which fences.
    pub(crate) fn write_kernel_origin(
        &self,
        spirit_pid: u32,
        tier: MemoryTier,
        namespace: &MemoryNamespace,
        key: &str,
        value: MemoryValue,
        enforce: bool,
    ) -> Result<(), MemoryError> {
        #[cfg(feature = "spirit_test")]
        let case_id = format!(
            "memory.write:{spirit_pid}:{:?}:{key}",
            namespace.kind_label()
        );
        #[cfg(feature = "spirit_test")]
        self.fire_isolation_hooks(&case_id, true);

        // AC-5/AC-9: every store write routes through the single region
        // chokepoint.  DirectWrite is home-by-construction (passes when pinning
        // matches or is disabled); future replay/restore paths MUST construct a
        // `WriteEntryPoint` carrying source-region provenance and will fail
        // closed here on a cross-region write.
        write_entry_point::enforce_region(
            &write_entry_point::WriteEntryPoint::DirectWrite,
            self.home_region.as_ref(),
        )
        .map_err(|e| MemoryError::Storage(e.to_string()))?;

        // Sec-redteam SR-1: principal namespace writes require explicit
        // authorization when enforcement is enabled.
        if let MemoryNamespace::Principal { .. } = namespace {
            if let Some(ref lock) = self.principal_write_enforcement {
                let authorized = lock
                    .read()
                    .expect("principal_write_enforcement RwLock poisoned");
                if !authorized.contains(&spirit_pid) {
                    return Err(MemoryError::PrincipalWriteUnauthorized { spirit_pid });
                }
            }
        }

        Self::reject_principal_outside_private(tier, namespace)?;
        match tier {
            MemoryTier::Private => {
                // Commit discoverable intent before the durable spill.
                if let MemoryNamespace::Principal {
                    principal_id,
                    schema,
                } = namespace
                {
                    return self.principal_index.record_write(
                        principal_id,
                        spirit_pid,
                        &self.private.owner_dirname(spirit_pid),
                        schema,
                        key,
                        Self::now_ns(),
                        || {
                            self.private
                                .write(spirit_pid, namespace, key, value, enforce)
                        },
                    );
                }
                self.private
                    .write(spirit_pid, namespace, key, value, enforce)
            }
            MemoryTier::Shared => self.shared.write(
                spirit_pid,
                &self.private.owner_dirname(spirit_pid),
                namespace,
                key,
                value,
                enforce,
            ),
            MemoryTier::Collective => {
                // P1 — I1/I2 fail-closed.  The trait path carries NO token /
                // posture_hash / sandbox (the `MemoryManagerPort` ABI cannot
                // change), so it CANNOT perform capability mediation.  When
                // I1/I2 mediation is wired (`self.capabilities` is `Some`, i.e.
                // the production composition root), the unmediated path is
                // DENIED — callers MUST use the cap-gated `collective_write`
                // (which verifies+audits the LoomWrite token before the port
                // call).  Only the legacy/test path (no capabilities injected)
                // falls through to the direct port delegation.
                if self.capabilities.is_some() {
                    return Err(MemoryError::Collective {
                        kind: CollectiveErrorKind::CapabilityDenied,
                        reason:
                            "unmediated collective write via the trait path denied while I1/I2 \
                                 capability mediation is wired; use the cap-gated collective_write \
                                 (carries the LoomWrite token + posture)"
                                .into(),
                    });
                }
                match &self.collective_port {
                    Some(port) => port
                        .write(spirit_pid, namespace, key, value)
                        .map_err(Self::collective_port_error),
                    None => Err(MemoryError::CollectiveNotYetAvailable {
                        ship_target: "v1.5",
                        landing_story: "E10 Story 10.4",
                    }),
                }
            }
        }
    }

    /// Reject `Principal` namespace outside the private tier (Decision D).
    /// ONLY the private tier has a forget cascade and a `principal_index`; the
    /// shared and collective tiers hold cross-Spirit data with no erase path,
    /// so admitting subject-scoped PII there opens a GDPR Art.15/17 hole.
    /// Stated as a negation of the allowlist so a FUTURE tier is
    /// principal-rejecting by default.  Partitioned by construction.
    fn reject_principal_outside_private(
        tier: MemoryTier,
        namespace: &MemoryNamespace,
    ) -> Result<(), MemoryError> {
        if !matches!(tier, MemoryTier::Private)
            && matches!(namespace, MemoryNamespace::Principal { .. })
        {
            return Err(MemoryError::NamespaceViolation(format!(
                "Principal namespace is partitioned out of the {tier:?} tier \
                 (GDPR Art.15/17 — non-private tiers hold cross-Spirit data, not \
                 subject-scoped PII, and have no erase path)"
            )));
        }
        Ok(())
    }

    /// Map a backing-store `CollectivePortError` into the typed
    /// `MemoryError::Collective` discriminant (P12), preserving the error
    /// category (Unreachable/Timeout/Transport/Other) instead of flattening to
    /// a bare string.  Shared by the cap-gated `collective_*` methods and the
    /// three `MemoryTier::Collective` trait arms.
    fn collective_port_error(e: maos_domain::ports::CollectivePortError) -> MemoryError {
        let kind = match &e {
            maos_domain::ports::CollectivePortError::Unreachable { .. } => {
                CollectiveErrorKind::Unreachable
            }
            maos_domain::ports::CollectivePortError::Timeout { .. } => CollectiveErrorKind::Timeout,
            maos_domain::ports::CollectivePortError::Transport(_) => CollectiveErrorKind::Transport,
            maos_domain::ports::CollectivePortError::Memory(_) => CollectiveErrorKind::Other,
        };
        MemoryError::Collective {
            kind,
            reason: e.to_string(),
        }
    }

    /// Refuse and audit a caller/token pid mismatch before the port.
    /// The refusal is audited under the token owner's pid and reaches no port.
    /// This guard must precede tenant registration's first production caller.
    fn reject_spirit_pid(
        caps: &CapabilityRegistryAdapter,
        spirit_pid: u32,
        token: &CapabilityToken,
    ) -> Result<(), MemoryError> {
        let token_pid = token.spirit_pid;
        if spirit_pid == token_pid {
            return Ok(());
        }
        caps.record_verification(token, VerifyOutcome::SpiritIdMismatch);
        Err(MemoryError::Collective {
            kind: CollectiveErrorKind::CapabilityDenied,
            reason: format!("SpiritIdMismatch: caller={spirit_pid} token={token_pid}"),
        })
    }

    /// Story 10.4a — Spirit-facing collective-tier WRITE, I1/I2 mediated.
    ///
    /// I1: `verify_and_audit` checks the token (and I2: journals the
    /// `CapabilityInvocation` TL frame) BEFORE the port call.  The scope must
    /// be `LoomWrite` (high-privilege pattern write; TTL ≤ 60s per AC1).
    /// Principal namespace is rejected (Decision D).
    pub fn collective_write(
        &self,
        spirit_pid: u32,
        namespace: &MemoryNamespace,
        key: &str,
        value: MemoryValue,
        token: &maos_domain::invariants::i1::CapabilityToken,
        posture_hash: [u8; 32],
        sandbox: maos_domain::invariants::i9::SandboxTier,
    ) -> Result<(), MemoryError> {
        Self::reject_principal_outside_private(MemoryTier::Collective, namespace)?;
        let caps =
            self.capabilities
                .as_ref()
                .ok_or_else(|| MemoryError::CollectiveNotYetAvailable {
                    ship_target: "v1.5",
                    landing_story: "E10 Story 10.4",
                })?;
        let port = self.collective_port.as_ref().ok_or_else(|| {
            MemoryError::CollectiveNotYetAvailable {
                ship_target: "v1.5",
                landing_story: "E10 Story 10.4",
            }
        })?;
        caps.verify_and_audit(token, posture_hash, sandbox)
            .map_err(|e| MemoryError::Collective {
                kind: CollectiveErrorKind::CapabilityDenied,
                reason: format!("capability denied: {e}"),
            })?;
        Self::reject_spirit_pid(caps, spirit_pid, token)?;
        match caps.get_token_scope(&token.token_id) {
            Some(maos_domain::invariants::i1::Scope::LoomWrite) => {}
            other => {
                return Err(MemoryError::Collective {
                    kind: CollectiveErrorKind::CapabilityDenied,
                    reason: format!("expected LoomWrite scope, got {other:?}"),
                })
            }
        }
        // P8 — LoomWrite TTL ≤ 60s enforcement (AC1: high-privilege pattern-write
        // tokens are capped at 60s).  The token carries an absolute `expiry_ns`;
        // the gap to `monotonic_now_ns()` is the live remaining TTL.  Token
        // issuance (`cap_tokens::issue`) already caps HighPrivilege TTL at 60s —
        // this is the runtime belt-and-braces re-check so a registry bug or a
        // forged/long-lived LoomWrite can never reach the port call.
        // TODO(issuance-side): assert the registry refuses to issue a LoomWrite
        // token with ttl_secs > 60 at the `issue_with_mediation` entry point.
        let now_ns = crate::capability::cap_tokens::monotonic_now_ns();
        if token.expiry_ns > now_ns {
            let remaining_secs = (token.expiry_ns - now_ns) / 1_000_000_000;
            if remaining_secs > 60 {
                return Err(MemoryError::Collective {
                    kind: CollectiveErrorKind::CapabilityDenied,
                    reason: format!(
                        "LoomWrite token remaining TTL {remaining_secs}s exceeds the 60s cap (AC1)"
                    ),
                });
            }
        }
        port.write(spirit_pid, namespace, key, value)
            .map_err(Self::collective_port_error)
    }

    /// Story 10.4a — Spirit-facing collective-tier READ, I1/I2 mediated.
    /// Scope must be `LoomRead`.
    pub fn collective_read(
        &self,
        spirit_pid: u32,
        namespace: &MemoryNamespace,
        key: &str,
        token: &maos_domain::invariants::i1::CapabilityToken,
        posture_hash: [u8; 32],
        sandbox: maos_domain::invariants::i9::SandboxTier,
    ) -> Result<Option<MemoryValue>, MemoryError> {
        Self::reject_principal_outside_private(MemoryTier::Collective, namespace)?;
        let caps =
            self.capabilities
                .as_ref()
                .ok_or_else(|| MemoryError::CollectiveNotYetAvailable {
                    ship_target: "v1.5",
                    landing_story: "E10 Story 10.4",
                })?;
        let port = self.collective_port.as_ref().ok_or_else(|| {
            MemoryError::CollectiveNotYetAvailable {
                ship_target: "v1.5",
                landing_story: "E10 Story 10.4",
            }
        })?;
        caps.verify_and_audit(token, posture_hash, sandbox)
            .map_err(|e| MemoryError::Collective {
                kind: CollectiveErrorKind::CapabilityDenied,
                reason: format!("capability denied: {e}"),
            })?;
        Self::reject_spirit_pid(caps, spirit_pid, token)?;
        match caps.get_token_scope(&token.token_id) {
            Some(maos_domain::invariants::i1::Scope::LoomRead) => {}
            other => {
                return Err(MemoryError::Collective {
                    kind: CollectiveErrorKind::CapabilityDenied,
                    reason: format!("expected LoomRead scope, got {other:?}"),
                })
            }
        }
        port.read(spirit_pid, namespace, key)
            .map_err(Self::collective_port_error)
    }

    /// Story 10.4a — Spirit-facing collective-tier SCAN, I1/I2 mediated.
    /// Scope must be `LoomScan`.
    pub fn collective_scan(
        &self,
        spirit_pid: u32,
        namespace: &MemoryNamespace,
        prefix: &str,
        limit: usize,
        token: &maos_domain::invariants::i1::CapabilityToken,
        posture_hash: [u8; 32],
        sandbox: maos_domain::invariants::i9::SandboxTier,
    ) -> Result<Vec<MemoryEntry>, MemoryError> {
        Self::reject_principal_outside_private(MemoryTier::Collective, namespace)?;
        let caps =
            self.capabilities
                .as_ref()
                .ok_or_else(|| MemoryError::CollectiveNotYetAvailable {
                    ship_target: "v1.5",
                    landing_story: "E10 Story 10.4",
                })?;
        let port = self.collective_port.as_ref().ok_or_else(|| {
            MemoryError::CollectiveNotYetAvailable {
                ship_target: "v1.5",
                landing_story: "E10 Story 10.4",
            }
        })?;
        caps.verify_and_audit(token, posture_hash, sandbox)
            .map_err(|e| MemoryError::Collective {
                kind: CollectiveErrorKind::CapabilityDenied,
                reason: format!("capability denied: {e}"),
            })?;
        Self::reject_spirit_pid(caps, spirit_pid, token)?;
        match caps.get_token_scope(&token.token_id) {
            Some(maos_domain::invariants::i1::Scope::LoomScan) => {}
            other => {
                return Err(MemoryError::Collective {
                    kind: CollectiveErrorKind::CapabilityDenied,
                    reason: format!("expected LoomScan scope, got {other:?}"),
                })
            }
        }
        port.scan(spirit_pid, namespace, prefix, limit)
            .map_err(Self::collective_port_error)
    }

    /// Grant a spirit pid permission to write to `Principal` namespaces.
    /// No-op when enforcement is disabled (the v0.3-β / test default).
    pub fn authorize_principal_writes(&self, pid: u32) {
        if let Some(ref lock) = self.principal_write_enforcement {
            lock.write()
                .expect("principal_write_enforcement RwLock poisoned")
                .insert(pid);
        }
    }

    /// Withdraw a spirit pid's `Principal` write grant. Called only by the
    /// terminal release owners (scheduler unload, crash handler) once the
    /// pid's SCB is gone; never by predecessor child retirement. Idempotent;
    /// no-op when enforcement is disabled. Does not erase stored data.
    pub fn deauthorize_principal_writes(&self, pid: u32) {
        if let Some(ref lock) = self.principal_write_enforcement {
            lock.write()
                .expect("principal_write_enforcement RwLock poisoned")
                .remove(&pid);
        }
    }

    /// Bind the admitted stable identity before any Spirit memory access (FR31).
    pub fn bind_storage_identity(&self, pid: u32, identity: &str) -> Result<(), MemoryError> {
        self.private.bind_storage_identity(pid, identity)
    }

    /// Create a pid-fused memory view for a Spirit.  This is the I5
    /// enforcement substrate — the `spirit_pid` is fused at construction
    /// and cannot be re-supplied.
    pub fn for_spirit(&self, spirit_pid: u32) -> for_spirit::SpiritMemoryView<'_> {
        for_spirit::SpiritMemoryView::new(self, spirit_pid)
    }

    /// Story 4.3 — attach an isolation hook for the `spirit_test` feature.
    /// Only available when the `spirit_test` feature is enabled.
    #[cfg(feature = "spirit_test")]
    pub fn with_isolation_hook(mut self, hook: Arc<Mutex<dyn IsolationHookPoint + Send>>) -> Self {
        self.isolation_hook = Some(hook);
        self
    }
    #[cfg(test)]
    fn with_forget_after_hold_check_hook(mut self, hook: Arc<dyn Fn() + Send + Sync>) -> Self {
        self.forget_after_hold_check_hook = Some(hook);
        self
    }

    /// Story 9.2 — GDPR Art.17 forget cascade with optional legal-hold.
    ///
    /// * `reason` starting with `legal-hold` (case-insensitive) places a
    ///   **durable** per-principal-global hold (P29) and suspends erasure.
    /// * A principal already under a durable hold is suspended even without an
    ///   explicit reason — a second command cannot bypass a hold.
    /// * Otherwise the cascade runs and distillate bodies that reference the
    ///   principal are scrubbed + redaction-marker frames appended.
    pub fn forget_with_reason(
        &self,
        principal_id: &str,
        reason: Option<&str>,
    ) -> Result<ForgetOutcome, MemoryError> {
        if principal_id.is_empty() {
            return Err(MemoryError::Storage("empty principal id".into()));
        }
        let _forget_guard = self
            .forget_serialization
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // P2: case-insensitive legal-hold detection.  Both the bare form and
        // the `legal-hold:<ref>` form must match regardless of capitalization.
        let is_legal_hold = reason
            .map(|r| {
                let lower = r.trim().to_ascii_lowercase();
                lower == "legal-hold" || lower.starts_with("legal-hold:")
            })
            .unwrap_or(false);
        // 21-12: finish interrupted forgets first. A hold request completes its own
        // principal's earlier erasure (any batch) and records nothing if that fails;
        // a forget leaves its own open intent to its live run, which reuses it.
        // 36.6-B: `unfinished` names intents, never the principal.
        let (_, unfinished) = self.complete_locked(principal_id, is_legal_hold)?;
        if is_legal_hold && !unfinished.is_empty() {
            return Err(MemoryError::Storage(format!(
                "hold not recorded, erasure unfinished: {}",
                unfinished.join("; ")
            )));
        }

        if is_legal_hold {
            // Review 2026-09-17: a hold requested over a principal a
            // concurrent forget already erased must never claim the data is
            // preserved. The durable hold is still recorded (P29 consults
            // every later forget/uninstall); the returned record says what
            // is actually true about the data.
            let principal_present = !self.principal_index.lookup(principal_id)?.is_empty();
            // P29: place a DURABLE hold consulted by every later forget/uninstall.
            let requested_at_ns = Self::now_ns();
            let reason_str = reason.unwrap_or("legal-hold").to_string();
            let lower = reason_str.trim().to_ascii_lowercase();
            let case_ref = lower
                .strip_prefix("legal-hold:")
                .map(|s| s.trim().to_string());
            self.transparency_log
                .place_legal_hold(
                    principal_id,
                    &reason_str,
                    case_ref.as_deref(),
                    requested_at_ns,
                )
                .map_err(|e| MemoryError::Storage(e.to_string()))?;
            let payload = serde_json::json!({
                "scope": "principal",
                "reason": reason_str,
                "case_ref": case_ref,
                "status": "suspended",
            });
            // P7: journal atomically; the row names the hold, never the principal.
            self.transparency_log
                .journal_forget_held(principal_id, payload)
                .map_err(|e| MemoryError::Storage(e.to_string()))?;
            let hold = LegalHoldRecord {
                principal_id: principal_id.to_string(),
                scope: "principal".to_string(),
                reason: reason_str,
                case_ref,
                requested_at_ns,
                status: if principal_present {
                    "NOT ERASED — SUSPENDED UNDER LEGAL HOLD".to_string()
                } else {
                    "PRINCIPAL NOT PRESENT — NOTHING TO ERASE; HOLD RECORDED".to_string()
                },
            };
            return Ok(ForgetOutcome::Suspended { hold });
        }

        // P29: a prior durable hold blocks erasure even without an explicit
        // reason on THIS invocation.  This is the cross-command protection the
        // uninstall path relies on (run_uninstall_cascade calls with reason=None).
        if self
            .transparency_log
            .is_under_legal_hold(principal_id)
            .map_err(|e| MemoryError::Storage(e.to_string()))?
        {
            let requested_at_ns = Self::now_ns();
            let payload = serde_json::json!({
                "scope": "principal",
                "status": "suspended-by-prior-hold",
            });
            self.transparency_log
                .journal_forget_held(principal_id, payload)
                .map_err(|e| MemoryError::Storage(e.to_string()))?;
            let hold = LegalHoldRecord {
                principal_id: principal_id.to_string(),
                scope: "principal".to_string(),
                reason: "blocked by prior durable legal hold".to_string(),
                case_ref: None,
                requested_at_ns,
                status: "NOT ERASED — SUSPENDED UNDER PRIOR LEGAL HOLD".to_string(),
            };
            return Ok(ForgetOutcome::Suspended { hold });
        }
        #[cfg(test)]
        if let Some(hook) = &self.forget_after_hold_check_hook {
            hook();
        }

        let open = self
            .transparency_log
            .outstanding_forget_intents(Some(principal_id))
            .map_err(|e| MemoryError::Storage(e.to_string()))?;
        let (intent, old) = match open.into_iter().next() {
            Some((id, _, old)) => (id, old),
            // 36.6-B: the row names no one. The principal goes to the log's `forget_open` table in
            // the same transaction; the completion row deletes it.
            None => (
                self.transparency_log
                    .begin_forget_intent(principal_id, reason)
                    .map_err(|e| MemoryError::Storage(e.to_string()))?,
                None,
            ),
        };
        self.erase_principal(principal_id, reason.or(old.as_deref()), intent)?
            .ok_or_else(|| MemoryError::Storage(AuditError::ErasurePending.to_string()))
    }

    /// Scrub → private delete → index delete → `principal.forget` journal. Every
    /// step is re-runnable; `intent` names the interrupted forget being completed,
    /// and the counts are only what this run deleted. `None`: the scrub is still
    /// `ErasurePending`, nothing was deleted.
    fn erase_principal(
        &self,
        principal_id: &str,
        reason: Option<&str>,
        intent: [u8; 16],
    ) -> Result<Option<ForgetOutcome>, MemoryError> {
        #[cfg(any(test, debug_assertions))]
        spill_test_faults::fail_if_armed(spill_test_faults::FailurePoint::ForgetAfterIntent)?;
        let (
            redacted_distillate_frame_ids,
            redacted_principal_frame_ids,
            redistill,
            held,
            malformed,
        ) = match self.transparency_log.scrub_forget_frames(principal_id) {
            Ok(swept) => swept,
            Err(AuditError::ErasurePending) => return Ok(None),
            Err(e) => return Err(MemoryError::Storage(e.to_string())),
        };

        // 3. Delete private-tier entries + principal_index rows (existing cascade).
        let deleted_entries = self.private.forget_principal(principal_id)?;
        #[cfg(any(test, debug_assertions))]
        spill_test_faults::fail_if_armed(
            spill_test_faults::FailurePoint::ForgetAfterPrivateDelete,
        )?;
        let deleted_index_rows = self.principal_index.forget(principal_id)?;
        #[cfg(any(test, debug_assertions))]
        spill_test_faults::fail_if_armed(
            spill_test_faults::FailurePoint::ForgetAfterIndexDelete,
        )?;

        // 4. Journal the cascade with the redaction set and reason.  P7: the
        //    frame_id is captured atomically with the insert.
        // 36.6-B: no principal id. The row names its intent; the intent's `forget_open` row is
        // deleted in the same transaction as this row is written.
        let payload = serde_json::json!({
            "deleted_entries": deleted_entries,
            "deleted_index_rows": deleted_index_rows,
            "redacted_distillate_frame_ids": redacted_distillate_frame_ids,
            "redacted_principal_frame_ids": redacted_principal_frame_ids,
            "reason": reason,
            "completed_from_intent": TransparencyLogAdapter::grouped_hex(&intent),
        });
        let frame_id = self
            .transparency_log
            .complete_forget_intent(&intent, payload.to_string().as_bytes())
            .map_err(|e| MemoryError::Storage(e.to_string()))?;
        let timestamp_ns = Self::now_ns();
        let mut receipt = ForgetReceipt::new(
            principal_id,
            deleted_entries,
            deleted_index_rows,
            timestamp_ns,
            frame_id,
        )
        .map_err(|e| MemoryError::Storage(e.to_string()))?;
        receipt.held_frame_ids = held;
        receipt.malformed_distillate_frame_ids = malformed;

        // Story 9.3b (AC6 / R12) — stamp the schema version in force at
        // erasure-execution time, read from the R10 schema-lifecycle registry.
        // Look up the full erasure-class set (R12), not just gdpr-erasure.
        for lineage_id in ERASURE_CLASS_LINEAGE_IDS {
            if let Ok(Some(entry)) = self.transparency_log.current_schema_version(lineage_id) {
                receipt.schema_id = Some(entry.schema_id);
                receipt.schema_version = Some(entry.version);
                break;
            }
        }
        Ok(Some(ForgetOutcome::Erased {
            receipt,
            redacted_distillate_frame_ids,
            redacted_principal_frame_ids,
            redistill,
        }))
    }

    /// 21-12: complete every forget that journaled an intent but no outcome.
    /// Returns `(completed, unfinished)`; an intent whose scrub is `ErasurePending`, whose
    /// completion fails, or that is malformed stays open, is described (id and cause
    /// only) and does not block the others. Not retried within one call.
    pub fn complete_outstanding_forgets(&self) -> Result<(usize, Vec<String>), MemoryError> {
        let _forget_guard = self
            .forget_serialization
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.complete_locked("", false)
    }

    /// `hold`: only `who`'s intents. Otherwise all but `who`'s own (its live run reuses it).
    fn complete_locked(&self, who: &str, hold: bool) -> Result<(usize, Vec<String>), MemoryError> {
        let (mut done, mut unfinished) = (0, Vec::new());
        let open = self
            .transparency_log
            .outstanding_forget_intents(hold.then_some(who))
            .map_err(|e| MemoryError::Storage(e.to_string()))?;
        for (intent, principal, reason) in open {
            let id = TransparencyLogAdapter::grouped_hex(&intent);
            let Some(p) = principal else {
                unfinished.push(format!("malformed intent {id}"));
                continue;
            };
            if !hold && p == who {
                continue;
            }
            // 36.6-B: an intent is described by its id, never by its principal.
            match self.erase_principal(&p, reason.as_deref(), intent) {
                Ok(Some(_)) => done += 1,
                Ok(None) => unfinished.push(format!("intent {id}: erasure pending")),
                Err(e) => unfinished.push(format!("intent {id}: {e}")),
            }
        }
        Ok((done, unfinished))
    }

    /// Story 9.2 (P29) — release a durable legal hold so the principal may be
    /// erased again.  Returns whether a hold was actually removed.
    ///
    /// Review 2026-09-17: release takes the same per-principal serializer as
    /// [`Self::forget_with_reason`], so a release can never interleave with a
    /// hold being placed — a stale release that lands after a fresh
    /// `place_legal_hold` commits would delete the new hold and expose the
    /// principal to the next erase while litigation believed it held.
    pub fn release_legal_hold(&self, principal_id: &str) -> Result<bool, MemoryError> {
        let _forget_guard = self
            .forget_serialization
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.transparency_log
            .release_legal_hold(principal_id)
            .map_err(|e| MemoryError::Storage(e.to_string()))
    }

    #[cfg(feature = "spirit_test")]
    fn fire_isolation_hooks(&self, case_id: &str, attempt_ok: bool) {
        if let Some(hook) = &self.isolation_hook {
            let mut h = hook.lock();
            let _ = h.before_spirit_a_attempt(case_id);
            let attempt = AttemptResult {
                hooks_fired_during_attempt: vec![case_id.into()],
                frames_emitted: if attempt_ok { 1 } else { 0 },
            };
            let _ = h.after_spirit_a_attempt(case_id, &attempt);
            let _ = h.before_spirit_b_observe(case_id);
            let observation = ObservationResult {
                hooks_fired_during_observation: vec![case_id.into()],
                frames_emitted: 0,
                leaked_bytes: None,
            };
            let _ = h.after_spirit_b_observe(case_id, &observation);
        }
    }

    fn now_ns() -> u64 {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64
    }

    fn mint_frame_id(&self) -> [u8; 16] {
        // Use the same monotonic-ULID mechanism as the Transparency Log:
        // increment a process-local counter and embed it in the low bits
        // of a ULID-based byte array.  This preserves uniqueness within
        // the process and monotonicity across calls.
        let counter = self.next_frame_counter.fetch_add(1, Ordering::Relaxed);
        let ulid = ulid::Ulid::new();
        let mut bytes = ulid.to_bytes();
        let cb = counter.to_le_bytes();
        // Overwrite the low 4 bytes (counter) — this is a deliberate,
        // documented trade-off: we sacrifice raw ULID randomness for
        // guaranteed process-local monotonicity.  The high 10 bytes
        // retain the ULID timestamp + randomness entropy.
        bytes[12] = cb[0];
        bytes[13] = cb[1];
        bytes[14] = cb[2];
        bytes[15] = cb[3];
        bytes
    }
}

impl MemoryManagerAdapter {
    /// The single write path. `enforce = false` charges without refusing: used
    /// for kernel-authored writes (the operator's halt context, D-21-6-06),
    /// after which the Spirit's next usage-growing write is refused.
    pub(crate) fn write_inner(
        &self,
        spirit_pid: u32,
        tier: MemoryTier,
        namespace: &MemoryNamespace,
        key: &str,
        value: MemoryValue,
        enforce: bool,
    ) -> Result<(), MemoryError> {
        // FR13 (D-LRQC-06 B): a quarantined pid's own write never reaches a tier.
        if self
            .capabilities
            .as_ref()
            .is_some_and(|caps| caps.is_quarantined(spirit_pid))
        {
            return Err(MemoryError::Quarantined { spirit_pid });
        }
        self.write_kernel_origin(spirit_pid, tier, namespace, key, value, enforce)
    }
}

impl MemoryManagerPort for MemoryManagerAdapter {
    fn validate_namespace_read(&self, key: &NamespaceKey<MemoryScope>) -> bool {
        // v0.3-β: all namespace reads are permitted at the port level;
        // real enforcement lives in the `for_spirit` reborrow + per-pid keying.
        let _ = key;
        true
    }

    fn validate_namespace_write(&self, key: &NamespaceKey<MemoryScope>) -> bool {
        let k = key.as_str();
        !k.is_empty() && !k.contains('\0')
    }

    fn write(
        &self,
        spirit_pid: u32,
        tier: MemoryTier,
        namespace: &MemoryNamespace,
        key: &str,
        value: MemoryValue,
    ) -> Result<(), MemoryError> {
        self.write_inner(spirit_pid, tier, namespace, key, value, true)
    }

    fn delete(
        &self,
        spirit_pid: u32,
        tier: MemoryTier,
        namespace: &MemoryNamespace,
        key: &str,
    ) -> Result<bool, MemoryError> {
        Self::reject_principal_outside_private(tier, namespace)?;
        match tier {
            MemoryTier::Private => self.private.delete(spirit_pid, namespace, key),
            MemoryTier::Shared => {
                let owner = self.private.owner_dirname(spirit_pid);
                self.shared.delete(&owner, namespace, key)
            }
            // The collective port has no delete.
            MemoryTier::Collective => Err(MemoryError::CollectiveNotYetAvailable {
                ship_target: "v1.5",
                landing_story: "E10 Story 10.4",
            }),
        }
    }

    fn read(
        &self,
        spirit_pid: u32,
        tier: MemoryTier,
        namespace: &MemoryNamespace,
        key: &str,
    ) -> Result<Option<MemoryValue>, MemoryError> {
        #[cfg(feature = "spirit_test")]
        let case_id = format!(
            "memory.read:{spirit_pid}:{:?}:{key}",
            namespace.kind_label()
        );
        #[cfg(feature = "spirit_test")]
        self.fire_isolation_hooks(&case_id, true);

        // R1-COND / AC-9: every store read routes through the single region
        // chokepoint.  DirectRead is home-by-construction.
        read_entry_point::enforce_region(
            &read_entry_point::ReadEntryPoint::DirectRead,
            self.home_region.as_ref(),
        )
        .map_err(|e| MemoryError::Storage(e.to_string()))?;

        Self::reject_principal_outside_private(tier, namespace)?;
        match tier {
            MemoryTier::Private => self.private.read(spirit_pid, namespace, key),
            MemoryTier::Shared => self.shared.read(spirit_pid, namespace, key),
            MemoryTier::Collective => {
                // P1 — I1/I2 fail-closed (see the write arm for the rationale):
                // the trait path cannot carry the LoomRead token, so when
                // capability mediation is wired the unmediated read is DENIED.
                if self.capabilities.is_some() {
                    return Err(MemoryError::Collective {
                        kind: CollectiveErrorKind::CapabilityDenied,
                        reason: "unmediated collective read via the trait path denied while I1/I2 \
                                 capability mediation is wired; use the cap-gated collective_read \
                                 (carries the LoomRead token + posture)"
                            .into(),
                    });
                }
                match &self.collective_port {
                    Some(port) => port
                        .read(spirit_pid, namespace, key)
                        .map_err(Self::collective_port_error),
                    None => Err(MemoryError::CollectiveNotYetAvailable {
                        ship_target: "v1.5",
                        landing_story: "E10 Story 10.4",
                    }),
                }
            }
        }
    }

    fn scan(
        &self,
        spirit_pid: u32,
        tier: MemoryTier,
        namespace: &MemoryNamespace,
        prefix: &str,
        limit: usize,
    ) -> Result<Vec<MemoryEntry>, MemoryError> {
        #[cfg(feature = "spirit_test")]
        let case_id = format!(
            "memory.scan:{spirit_pid}:{:?}:{prefix}",
            namespace.kind_label()
        );
        #[cfg(feature = "spirit_test")]
        self.fire_isolation_hooks(&case_id, true);

        // R1-COND / AC-9: every store scan routes through the single region
        // chokepoint.  DirectRead is home-by-construction.
        read_entry_point::enforce_region(
            &read_entry_point::ReadEntryPoint::DirectRead,
            self.home_region.as_ref(),
        )
        .map_err(|e| MemoryError::Storage(e.to_string()))?;

        Self::reject_principal_outside_private(tier, namespace)?;
        match tier {
            MemoryTier::Private => self.private.scan(spirit_pid, namespace, prefix, limit),
            MemoryTier::Shared => self.shared.scan(spirit_pid, namespace, prefix, limit),
            MemoryTier::Collective => {
                // P1 — I1/I2 fail-closed (see the write arm for the rationale):
                // the trait path cannot carry the LoomScan token, so when
                // capability mediation is wired the unmediated scan is DENIED.
                if self.capabilities.is_some() {
                    return Err(MemoryError::Collective {
                        kind: CollectiveErrorKind::CapabilityDenied,
                        reason: "unmediated collective scan via the trait path denied while I1/I2 \
                                 capability mediation is wired; use the cap-gated collective_scan \
                                 (carries the LoomScan token + posture)"
                            .into(),
                    });
                }
                match &self.collective_port {
                    Some(port) => port
                        .scan(spirit_pid, namespace, prefix, limit)
                        .map_err(Self::collective_port_error),
                    None => Err(MemoryError::CollectiveNotYetAvailable {
                        ship_target: "v1.5",
                        landing_story: "E10 Story 10.4",
                    }),
                }
            }
        }
    }

    fn subject_access(&self, principal_id: &str) -> Result<Vec<PrincipalIndexRow>, MemoryError> {
        // R1-COND / AC-9: subject-access lookup routes through the read
        // chokepoint.  DirectRead is home-by-construction.
        read_entry_point::enforce_region(
            &read_entry_point::ReadEntryPoint::DirectRead,
            self.home_region.as_ref(),
        )
        .map_err(|e| MemoryError::Storage(e.to_string()))?;
        self.principal_index.lookup(principal_id)
    }

    fn forget(&self, principal_id: &str) -> Result<ForgetReceipt, MemoryError> {
        match self.forget_with_reason(principal_id, None)? {
            ForgetOutcome::Erased { receipt, .. } => Ok(receipt),
            ForgetOutcome::Suspended { .. } => {
                // Trait-level `forget` is legacy no-reason path; a durable hold can suspend it,
                // so callers must use `forget_with_reason` to observe the `held` distinction.
                Err(MemoryError::Storage(
                    "forget unexpectedly returned legal-hold without reason".to_string(),
                ))
            }
        }
    }

    fn export_redactable(
        &self,
        principal_id: &str,
        include_principal: bool,
    ) -> Result<Vec<ExportEntry>, MemoryError> {
        let rows = self.principal_index.lookup(principal_id)?;
        let mut entries = Vec::with_capacity(rows.len());

        for row in &rows {
            let ns = MemoryNamespace::principal(&row.principal_id, &row.schema)
                .map_err(|e| MemoryError::Storage(e.to_string()))?;
            let val_opt = self.private.read_owner(&row.writer_owner, &ns, &row.key)?;

            let payload = if include_principal {
                match val_opt {
                    Some(v) => ExportPayload::Raw(v),
                    None => ExportPayload::Redacted {
                        content_type: "unknown".into(),
                        principal_id: row.principal_id.clone(),
                        schema: row.schema.clone(),
                    },
                }
            } else {
                ExportPayload::Redacted {
                    content_type: "principal-namespace".into(),
                    principal_id: row.principal_id.clone(),
                    schema: row.schema.clone(),
                }
            };

            entries.push(ExportEntry {
                namespace: ns,
                key: row.key.clone(),
                payload,
            });
        }

        Ok(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn quota_check_evaluates_both_totals_and_refuses_overflow() {
        let limit = TierLimit {
            bytes: 100,
            entries: 2,
        };
        let over_entries = Usage {
            bytes: 10,
            entries: 3,
        };
        let tier = MemoryTier::Private;
        // Growing bytes while the entry total is over its limit is refused...
        let grown = check(tier, limit, over_entries, Some(5), 6);
        assert!(matches!(
            grown,
            Err(MemoryError::QuotaExceeded {
                resource: QuotaResource::Entries,
                used: 3,
                requested: 0,
                limit: 2,
                ..
            })
        ));
        // ...a replacement that grows nothing is not.
        assert!(check(tier, limit, over_entries, Some(5), 5).is_ok());
        assert!(check(tier, limit, over_entries, Some(5), 1).is_ok());
        // Totals that would overflow u64 are refused, never wrapped or clamped.
        let max = Usage {
            bytes: u64::MAX,
            entries: 0,
        };
        let wide = TierLimit {
            bytes: u64::MAX,
            entries: 1,
        };
        assert!(check(tier, wide, max, Some(0), 1).is_err());
    }

    fn make_adapter_with_hook(
        hook: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> (Arc<MemoryManagerAdapter>, TempDir) {
        let tmp = TempDir::new().unwrap();
        let memory_root = tmp.path().join("memory");
        let db_path = tmp.path().join("audit.db");

        let private = Arc::new(PrivateMemoryStore::new(memory_root, 4 * 1024));
        let shared = Arc::new(SharedMemoryStore::open(&db_path).unwrap());
        let principal_index = Arc::new(PrincipalNamespaceIndex::open(&db_path).unwrap());
        static TEST_NONCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let boot_nonce = TEST_NONCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tl = Arc::new(TransparencyLogAdapter::open_in_memory(boot_nonce));
        let mut adapter = MemoryManagerAdapter::new(private, shared, principal_index, tl);
        if let Some(hook) = hook {
            adapter = adapter.with_forget_after_hold_check_hook(hook);
        }
        (Arc::new(adapter), tmp)
    }

    fn make_adapter() -> (Arc<MemoryManagerAdapter>, TempDir) {
        make_adapter_with_hook(None)
    }

    #[test]
    fn deauthorize_principal_writes_is_pid_scoped_and_idempotent() {
        let tmp = TempDir::new().unwrap();
        let db_path = tmp.path().join("audit.db");
        let adapter = MemoryManagerAdapter::new(
            Arc::new(PrivateMemoryStore::new(tmp.path().join("memory"), 4 * 1024)),
            Arc::new(SharedMemoryStore::open(&db_path).unwrap()),
            Arc::new(PrincipalNamespaceIndex::open(&db_path).unwrap()),
            Arc::new(TransparencyLogAdapter::open_in_memory(1)),
        )
        .with_principal_write_enforcement();
        let ns = MemoryNamespace::Principal {
            principal_id: "p".into(),
            schema: "s".into(),
        };
        let write = |pid: u32| {
            adapter.write(
                pid,
                MemoryTier::Private,
                &ns,
                "k",
                MemoryValue::Text("v".into()),
            )
        };
        adapter.authorize_principal_writes(1);
        adapter.authorize_principal_writes(2);
        write(1).unwrap();
        adapter.deauthorize_principal_writes(1);
        adapter.deauthorize_principal_writes(1);
        assert!(matches!(
            write(1),
            Err(MemoryError::PrincipalWriteUnauthorized { spirit_pid: 1 })
        ));
        write(2).expect("other pid's grant is untouched");
    }

    #[test]
    fn write_read_private() {
        let (adapter, _tmp) = make_adapter();
        let val = MemoryValue::Text("hello".into());
        adapter
            .write(
                1,
                MemoryTier::Private,
                &MemoryNamespace::Default,
                "k",
                val.clone(),
            )
            .unwrap();
        let got = adapter
            .read(1, MemoryTier::Private, &MemoryNamespace::Default, "k")
            .unwrap();
        assert_eq!(got, Some(val));
    }

    #[test]
    fn write_read_shared() {
        let (adapter, _tmp) = make_adapter();
        let val = MemoryValue::Text("shared!".into());
        adapter
            .write(
                2,
                MemoryTier::Shared,
                &MemoryNamespace::Coordination,
                "s",
                val.clone(),
            )
            .unwrap();
        let got = adapter
            .read(2, MemoryTier::Shared, &MemoryNamespace::Coordination, "s")
            .unwrap();
        assert_eq!(got, Some(val));
    }

    #[test]
    fn collective_returns_typed_error() {
        let (adapter, _tmp) = make_adapter();
        let err = adapter
            .write(
                1,
                MemoryTier::Collective,
                &MemoryNamespace::Default,
                "k",
                MemoryValue::Text("x".into()),
            )
            .unwrap_err();
        match err {
            MemoryError::CollectiveNotYetAvailable {
                ship_target,
                landing_story,
            } => {
                assert_eq!(ship_target, "v1.5");
                assert_eq!(landing_story, "E10 Story 10.4");
            }
            _ => panic!("expected CollectiveNotYetAvailable"),
        }
    }

    #[test]
    fn scan_private() {
        let (adapter, _tmp) = make_adapter();
        adapter
            .write(
                1,
                MemoryTier::Private,
                &MemoryNamespace::Default,
                "a-1",
                MemoryValue::Text("a".into()),
            )
            .unwrap();
        adapter
            .write(
                1,
                MemoryTier::Private,
                &MemoryNamespace::Default,
                "a-2",
                MemoryValue::Text("b".into()),
            )
            .unwrap();
        let results = adapter
            .scan(1, MemoryTier::Private, &MemoryNamespace::Default, "a-", 10)
            .unwrap();
        assert_eq!(results.len(), 2);
    }

    #[test]
    fn spirit_view_fuses_pid() {
        let (adapter, _tmp) = make_adapter();
        let view = adapter.for_spirit(7);
        let val = MemoryValue::Text("pid-7".into());
        view.write(
            MemoryTier::Private,
            &MemoryNamespace::Default,
            "k",
            val.clone(),
        )
        .unwrap();
        let got = view
            .read(MemoryTier::Private, &MemoryNamespace::Default, "k")
            .unwrap();
        assert_eq!(got, Some(val));
    }
    #[test]
    fn legal_hold_cannot_commit_inside_an_in_progress_forget() {
        use std::sync::{mpsc, Barrier};
        use std::time::Duration;

        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let hook = {
            let entered = Arc::clone(&entered);
            let release = Arc::clone(&release);
            Arc::new(move || {
                entered.wait();
                release.wait();
            }) as Arc<dyn Fn() + Send + Sync>
        };
        let (adapter, _tmp) = make_adapter_with_hook(Some(hook));
        let namespace =
            MemoryNamespace::principal("alice".to_string(), "profile".to_string()).unwrap();
        adapter
            .write(
                7,
                MemoryTier::Private,
                &namespace,
                "record",
                MemoryValue::Text("private".into()),
            )
            .unwrap();

        let erase_adapter = Arc::clone(&adapter);
        let erase = std::thread::spawn(move || erase_adapter.forget_with_reason("alice", None));
        entered.wait();

        let (done_tx, done_rx) = mpsc::channel();
        let hold_adapter = Arc::clone(&adapter);
        let hold = std::thread::spawn(move || {
            let outcome = hold_adapter.forget_with_reason("alice", Some("legal-hold:case-16-5"));
            done_tx.send(()).unwrap();
            outcome
        });
        assert!(
            done_rx.recv_timeout(Duration::from_millis(50)).is_err(),
            "the hold must wait for the in-progress principal forget"
        );

        release.wait();
        assert!(matches!(
            erase.join().unwrap().unwrap(),
            ForgetOutcome::Erased { .. }
        ));
        assert!(matches!(
            hold.join().unwrap().unwrap(),
            ForgetOutcome::Suspended { .. }
        ));
    }

    #[test]
    fn i5_isolation_different_pids_dont_overlap() {
        let (adapter, _tmp) = make_adapter();
        adapter
            .write(
                1,
                MemoryTier::Private,
                &MemoryNamespace::Default,
                "secret",
                MemoryValue::Text("spirit-1".into()),
            )
            .unwrap();
        // Spirit 2 reads Spirit 1's key — should return None.
        let got = adapter
            .read(2, MemoryTier::Private, &MemoryNamespace::Default, "secret")
            .unwrap();
        assert!(got.is_none());
    }
}
