#![forbid(unsafe_code)]

//! Story 16-1 (D-16-1-N) — the operator door's port implementation over the
//! daemon's REAL kernel objects.
//!
//! This is a LIB module, not a `mod` in `main.rs`, on purpose: the in-process
//! proofs (`crates/maos-bin/tests/operator_door_16_1.rs`) must drive the real
//! port — a private item of the binary crate cannot be named from `tests/`,
//! and an in-`src` test module is budget-charged and CI-invisible (the 14-2b
//! doctrine that moved `worker_spawn` out).
//!
//! Three measured invariants shape every handler:
//!
//! - **Kernel transition FIRST, rows only on success (D-16-1-L).** The HEAD
//!   one-shot arms wrote the Lifecycle Journal + approval-log rows FIRST and
//!   never called the scheduler — `maosctl pause butler` journaled a pause the
//!   running daemon never performed (§4 of the story). Every handler here
//!   runs the scheduler transition, and only on `Ok` writes the rows.
//! - **A command that STARTS runs to completion and writes its rows, never
//!   cancelled (D-16-1-E/F).** [`OperatorCommandPort::submit`] mints the
//!   `operation_id`, CASes the shared state `QUEUED → STARTED` only when the
//!   work is committed, and the spawned future delivers exactly one
//!   [`OperatorOutcome`]. A 503 `handler_still_running` id is therefore always
//!   findable: the completion TL row is written even when the outcome arrives
//!   after the server gave up.
//! - **Per-Spirit serialization (D-16-1-R).** Mutating commands on one Spirit
//!   are serialized behind a per-id async mutex so two operators cannot
//!   interleave journal and approval-log rows. The wait happens INSIDE the
//!   command's route budget: if the lock is not held by `deadline - 250 ms`,
//!   the future exits leaving the state at `QUEUED` — the server's CAS then
//!   wins and answers `spirit_busy` with no id, and the command never runs.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use maos_control::{
    Admission, AdmissionRefusal, AdmittedCommand, AuthnFailure, CommandAdmission, OperatorCommand,
    OperatorCommandPort, OperatorOutcome, OperatorSubmission, SubmitOutcome, UpgradePolicyRequest,
    COMMAND_QUEUED, COMMAND_STARTED,
};
use maos_domain::ports::{
    BearerAdmission, DecisionStage, OperatorDecisionRecord, OperatorPrincipal,
};

/// Story 22-5 (D-22-5-03 A) — the form each admitted pid runs as: a non-durable map written by
/// the admission path, read by `GET /v1/agents`. A pid no site recorded reads `unknown`.
static SPIRIT_FORMS: Mutex<BTreeMap<u32, &'static str>> = Mutex::new(BTreeMap::new());

/// Record `pid`'s form (`in-process`, `wasm`, `native` or `worker`).
pub fn record_form(pid: u32, form: &'static str) {
    SPIRIT_FORMS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(pid, form);
}

/// The form a manifest's `[class].forms` list admits as.
pub fn form_label(forms: &[String]) -> &'static str {
    match forms {
        [only] if only == "wasm-component" => "wasm",
        [only] if only == "subprocess" => "native",
        _ => "in-process",
    }
}

fn form_of(pid: u32) -> &'static str {
    SPIRIT_FORMS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(&pid)
        .copied()
        .unwrap_or("unknown")
}

/// Explicit package evidence resolved before a manifest becomes a temp snapshot.
#[derive(Clone, Copy, Default)]
pub struct UpgradeVetting<'a> {
    pub package: Option<&'a maos_domain::ports::registry::SignedPackage>,
    pub source_manifest: Option<&'a Path>,
    pub attestation: Option<&'a str>,
    pub vetter_keyring: Option<&'a str>,
}

/// What the door observed around the unload it ran before the cascade
/// (story 20-11 AC3/AC4): the SCB's `[[schedule]]` ids and the pending halts
/// of the pid before the unload and still in the registry after it.
#[derive(Clone, Debug, Default)]
pub struct DoorUninstall {
    pub pid: u32,
    pub schedule_ids: Vec<String>,
    pub halts_before: Vec<String>,
    pub halts_after: Vec<String>,
    /// Schedules whose watchdog stamp survived `forget_spirit` (set by the private ops).
    pub watchdog_residue: Vec<String>,
}

/// Bin-private composition-root operations the LIB-side port cannot reach.
///
/// D-16-1-N: `run_uninstall_cascade`, `append_lifecycle_journal`,
/// `enforce_vetted_upgrade_precondition` and
/// `migration_plan::upgrade_with_plan_guard` drag bin-only wiring (the erasure
/// cascade, the daemon-held journal, the vetting preconditions, the successor
/// factory) that would widen the library surface if made `pub`. They enter
/// here instead, implemented in `main.rs`.
#[async_trait]
pub trait BinPrivateOps: Send + Sync + 'static {
    /// Append one Lifecycle Journal transition through the daemon-held
    /// journal, stamping `monotonic_now_ns`. The one-shot arms opened a FRESH
    /// adapter per write — the cross-process overwrite hazard routed to 16-5;
    /// the daemon path reuses the one open handle.
    async fn append_lifecycle_journal(
        &self,
        event: maos_domain::invariants::i10::LifecycleEvent,
        spirit_id: &str,
    ) -> Result<PathBuf, String>;

    /// The real erasure cascade (proof bundle, principal teardown, token
    /// revocation), after the door already unloaded the SCB. The terminal
    /// carries the preserved one-shot exit contract: 0/3/4/5.
    async fn run_uninstall_cascade(&self, spirit_id: &str, door: DoorUninstall)
        -> UninstallOutcome;

    /// Vetted-target upgrade precondition. `attestation`/`vetter_keyring` are
    /// PARAMETERS (D-16-1-W(4)) — never re-read from the daemon's
    /// environment, where `MAOS_UPGRADE_TO_ATTESTATION`/`MAOS_VETTER_KEYRING`
    /// are absent and one daemon serves many targets.
    async fn enforce_vetted_upgrade_precondition(
        &self,
        spirit_id: &str,
        target_manifest: &Path,
        evidence: UpgradeVetting<'_>,
    ) -> Result<(), String>;

    /// `migration_plan::upgrade_with_plan_guard` over the daemon's real
    /// `UpgradeOrchestrator`.
    async fn upgrade_with_plan_guard(
        &self,
        spirit_id: &str,
        target_manifest: &Path,
        original_target: &Path,
        policy: maos_kernel_core::lifecycle::UpgradePolicy,
        evidence: UpgradeVetting<'_>,
    ) -> Result<serde_json::Value, UpgradeFailure>;

    /// `migration_plan::create_plan` — resolve, validate, hash and persist a
    /// multi-hop migration plan.
    ///
    /// The creation half of `maosctl spirit upgrade --plan`. It travels over
    /// the door because the EXECUTION half already does: the guard above
    /// reads whatever plan is persisted for this Spirit, so dropping creation
    /// would leave a guard nothing could arm and a shipped operator flag with
    /// no implementation.
    async fn create_migration_plan(
        &self,
        spirit_id: &str,
        from_version: &str,
        target_manifest: &Path,
        candidates: &[String],
    ) -> Result<serde_json::Value, String>;

    /// Story 16-6 — the `load → admit → start` triple over the daemon's real
    /// kernel composites.
    ///
    /// It enters through this seam for the reason every other method does:
    /// `DoorInner` holds neither `security` (the `SecurityManagerAdapter`
    /// that applies every gate that matters) nor `pid_by_spirit_id` (the map
    /// every id-resolving surface reads) nor the class-construction switch,
    /// and widening the library surface to reach them would put the
    /// composition root inside the door.
    ///
    /// ⚠ NOT `SpiritSchedulerAdapter::load`. The daemon constructs its
    /// scheduler with `security_manager: None`, so the kernel's own internal
    /// `admit_spirit` never runs here — calling it directly would admit the
    /// Spirit not at a lower sandbox tier but with no admission at all.
    ///
    /// ⚠ `#[cfg(feature = "network")]`: `crate::admission` is network-gated
    /// because Gate 8 (model provenance) calls
    /// `maos_registry::admission::validate_model_provenance`
    /// (`admission.rs:608`). That coupling is CORRECT — dropping the gate in an
    /// air-gap build would silently remove an admission check — so the door's
    /// load path is gated instead. Story 16-6 gated the module and not its
    /// consumers, which broke `cargo build -p maos-bin --no-default-features`
    /// and reddened the `check-exit-commands` JOB while its GATE stayed green
    /// (Epic-16 retrospective, 2026-09-21).
    #[cfg(feature = "network")]
    async fn load_spirit(
        &self,
        manifest: &Path,
        pread: Option<Arc<String>>,
    ) -> Result<crate::admission::Admitted, crate::admission::AdmissionRefusal>;

    /// Withdraw any I13 recipient policy after a successful unload.
    fn forget_promotion_set(&self, _spirit_id: &str, _pid: u32) {}

    /// Recovery uses precisely the same structural gate and constructor as load.
    #[cfg(feature = "network")]
    fn prepare_spirit(
        &self,
        _manifest: &Path,
        _text: &str,
    ) -> Result<
        (
            crate::admission::GatedManifest,
            Arc<dyn maos_kernel_core::scheduler::control_block::AnySpiritObj>,
        ),
        crate::admission::AdmissionRefusal,
    > {
        Err(crate::admission::AdmissionRefusal::ClassBuild {
            detail: "door recovery preparation unavailable".into(),
        })
    }

    /// Story 20-9 (D-12 A) — the spawned admission path a cold swap re-admits a component
    /// through (`prepare_spawned` → `load_admit_start` → the spawned session), at a new pid.
    /// `origin` is the directory the manifest's relative `artifact` resolves against: the
    /// door passes a private snapshot of the manifest bytes. `held` is the component the door
    /// acquired in its preflight ([`Self::acquire_spawned_artifact`]); the launch uses exactly
    /// that file and never reopens a pathname. `maosctl load` of a component stays refused:
    /// only a cold swap reaches this.
    #[cfg(feature = "network")]
    async fn load_spawned(
        &self,
        _manifest: &Path,
        _origin: &Path,
        _held: HeldLaunch,
    ) -> Result<crate::admission::Admitted, crate::admission::AdmissionRefusal> {
        Err(
            crate::admission::AdmissionRefusal::SpawnedSurfaceUnsupported {
                surface: "operator door",
            },
        )
    }

    /// Acquire, once and before any unload, the component `manifest` declares under `origin`.
    /// `source` is the original path the manifest was read from (never its private snapshot):
    /// a signed package there is verified and its component handed off open; an unsigned
    /// source falls to a plain local acquire. `pin` is the digest the bytes must have. The door
    /// carries the result through the matching [`Self::load_spawned`]; dropping it closes the
    /// file.
    #[cfg(feature = "network")]
    fn acquire_spawned_artifact(
        &self,
        _manifest: &Path,
        _text: &str,
        _origin: &Path,
        _source: Option<&Path>,
        _pin: Option<[u8; 32]>,
    ) -> Result<HeldLaunch, crate::admission::AdmissionRefusal> {
        Err(
            crate::admission::AdmissionRefusal::SpawnedSurfaceUnsupported {
                surface: "operator door",
            },
        )
    }

    /// SHA-256 of the component bytes the live spawned session of `spirit_id` was launched
    /// with: what a restore must reacquire.
    #[cfg(feature = "network")]
    fn spawned_artifact_sha256(&self, _spirit_id: &str) -> Option<[u8; 32]> {
        None
    }

    /// The publisher key verified when the live spawned session of `spirit_id` was launched
    /// from a signed package (`SwapContext.verified_publisher`); `None` for a local source.
    /// A restore carries it so the predecessor re-admits under its publisher-bound storage
    /// identity, never the bare id namespace.
    #[cfg(feature = "network")]
    fn spawned_publisher(&self, _spirit_id: &str) -> Option<[u8; 32]> {
        None
    }

    /// Reacquire a spawned predecessor for restore: exactly the bytes whose digest is `pin`
    /// (mandatory), opened locally under `origin`, carrying the previously verified
    /// `publisher` unchanged. Never discovers provenance from the staged filename.
    #[cfg(feature = "network")]
    fn acquire_spawned_restore(
        &self,
        _manifest: &Path,
        _text: &str,
        _origin: &Path,
        _pin: [u8; 32],
        _publisher: Option<[u8; 32]>,
    ) -> Result<HeldLaunch, crate::admission::AdmissionRefusal> {
        Err(
            crate::admission::AdmissionRefusal::SpawnedSurfaceUnsupported {
                surface: "operator door",
            },
        )
    }

    /// A spawned predecessor's retained manifest passes the same structural gates, so this
    /// root's runner can launch it.
    #[cfg(feature = "network")]
    fn prepare_spawned_restore(
        &self,
        _manifest: &Path,
        _text: &str,
        _origin: &Path,
    ) -> Result<crate::admission::GatedManifest, crate::admission::AdmissionRefusal> {
        Err(
            crate::admission::AdmissionRefusal::SpawnedSurfaceUnsupported {
                surface: "operator door",
            },
        )
    }

    /// Where the live spawned session of `spirit_id` was launched from (see
    /// [`Self::load_spawned`]); `None` when it has no session.
    #[cfg(feature = "network")]
    fn spawned_origin(&self, _spirit_id: &str) -> Option<PathBuf> {
        None
    }

    /// Keeps the root alive while a cold swap replaces the one session it hosts.
    #[cfg(feature = "network")]
    fn hold_hosted_sessions(&self) -> Option<Box<dyn std::any::Any + Send>> {
        None
    }

    /// Story 19-5 — immutable text of the last admitted/committed incarnation.
    /// `None` refuses a cold swap before unload; the original path is not a
    /// restore source because an operator may overwrite or remove it.
    #[cfg(feature = "network")]
    fn admitted_manifest(&self, spirit_id: &str) -> Option<Arc<String>>;

    /// Record EACH committed hot-swap/migrator hop, before the next hop runs.
    /// `text` is the accepted target, not a fresh read of its mutable pathname.
    #[cfg(feature = "network")]
    fn record_upgraded_manifest(&self, spirit_id: &str, text: &str);

    /// Story 19-5 (CR-1) — a persisted migration plan exists for this Spirit.
    /// Plans are hot-swap/migrator hops, so a cold swap refuses on `true`.
    #[cfg(feature = "network")]
    fn migration_plan_pending(&self, spirit_id: &str) -> bool;

    /// A cold-swap successor `text` that would drop or widen the promotion set registered for
    /// `spirit_id`: a swap may only keep or narrow authority.
    #[cfg(feature = "network")]
    fn widens_promotion(&self, _spirit_id: &str, _text: &str) -> bool {
        false
    }

    /// Story 19-2 (D-19-2-08 A) — the principal bound at boot for a serving
    /// Butler (`MAOS_BUTLER_PRINCIPAL` or the scene header). `None` ⇒ a pick
    /// is 409 `principal_unbound` before anything is written. A root that
    /// hosts no Butler keeps this default.
    fn butler_principal(&self) -> Option<String> {
        None
    }

    /// Story 19-2 (CR-1) — whether `pid` is the live Butler, resolved before
    /// the principal check and the intent row: a non-Butler is 404
    /// `butler_not_found` with nothing written. A root that hosts no Butler
    /// keeps this default.
    fn is_live_butler(&self, _pid: u32) -> bool {
        false
    }

    /// Story 19-2 (D-19-2-07 A) — run a 1-based pick on the live,
    /// principal-bound Butler at `pid` off the runtime with its own MCP
    /// port, and map the result to the route's typed outcome.
    async fn option_pick(
        &self,
        spirit_id: &str,
        _pid: u32,
        _pick: usize,
        _work_mode: &str,
    ) -> OperatorOutcome {
        DoorInner::not_found("butler_not_found", format!("no live Butler '{spirit_id}'"))
    }
}

/// A guard failure preserves the door's typed ABI response even mid-plan.
#[derive(Debug)]
pub struct UpgradeFailure {
    pub code: &'static str,
    pub detail: String,
    pub invalid: bool,
    /// A state conflict (409): the request was valid and the kernel refused it.
    pub conflict: bool,
}

impl UpgradeFailure {
    pub fn into_outcome(self) -> OperatorOutcome {
        if self.invalid {
            OperatorOutcome::Invalid {
                code: self.code.into(),
                detail: self.detail,
            }
        } else if self.conflict {
            OperatorOutcome::Conflict {
                code: self.code.into(),
                detail: self.detail,
            }
        } else {
            OperatorOutcome::Failed {
                code: self.code.into(),
                detail: self.detail,
            }
        }
    }
}

impl From<String> for UpgradeFailure {
    fn from(detail: String) -> Self {
        Self {
            code: "upgrade_failed",
            detail,
            invalid: false,
            conflict: false,
        }
    }
}

impl std::fmt::Display for UpgradeFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.detail)
    }
}

/// D-19-5-09: schema-window refusals must precede the validated class parser,
/// which otherwise rejects them as syntax errors. Valid schemas still use the
/// shared kernel ABI helper (including its substrate comparator).
pub fn check_upgrade_abi(
    spirit_id: &str,
    target: &[u8],
) -> Result<maos_manifest::ClassSection, UpgradeFailure> {
    let invalid = |code, detail| UpgradeFailure {
        code,
        detail,
        invalid: true,
        conflict: false,
    };
    let text = std::str::from_utf8(target)
        .map_err(|error| invalid("target_manifest_unparseable", error.to_string()))?;
    let root: toml::Value = toml::from_str(text)
        .map_err(|error| invalid("target_manifest_unparseable", error.to_string()))?;
    if let Some(schema) = root
        .get("class")
        .and_then(|class| class.get("manifest_schema_version"))
        .and_then(toml::Value::as_integer)
        .and_then(|schema| u32::try_from(schema).ok())
    {
        let min = maos_spirit_abi::MIN_SUPPORTED_MANIFEST_SCHEMA_VERSION;
        let max = maos_spirit_abi::MAX_SUPPORTED_MANIFEST_SCHEMA_VERSION;
        if schema < min {
            return Err(invalid(
                "abi_too_old",
                format!("manifest schema {schema} is below {min}"),
            ));
        }
        if schema > max {
            return Err(invalid(
                "abi_too_new",
                format!("manifest schema {schema} is above {max}"),
            ));
        }
    }
    let class = root.get("class").ok_or_else(|| {
        invalid(
            "target_manifest_unparseable",
            "upgrade target lacks [class]".into(),
        )
    })?;
    let class_text = toml::to_string(class)
        .map_err(|error| invalid("target_manifest_unparseable", error.to_string()))?;
    let class = maos_manifest::ClassSection::from_toml_str(&class_text)
        .map_err(|error| invalid("target_manifest_unparseable", error.to_string()))?;
    maos_kernel_core::security::check_abi_triple(spirit_id, &class).map_err(|error| {
        use maos_kernel_core::security::SecurityError as Abi;
        let code = match &error {
            Abi::ESubstrateTooOld { .. } => "substrate_too_old",
            Abi::EAbiTooOld { .. } => "abi_too_old",
            Abi::EAbiTooNew { .. } => "abi_too_new",
            _ => "abi_check_failed",
        };
        invalid(code, error.to_string())
    })?;
    Ok(class)
}

pub struct ManifestSnapshot(pub PathBuf);

impl ManifestSnapshot {
    pub fn new(bytes: &[u8]) -> std::io::Result<Self> {
        use std::io::Write;
        let path = std::env::temp_dir().join(format!("maos-restore-{}.toml", ulid::Ulid::new()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path)?;
        let guard = Self(path);
        file.write_all(bytes)?;
        Ok(guard)
    }
}

impl Drop for ManifestSnapshot {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Bounded debug-only checkpoint shared by door and planned-hop race proofs.
#[cfg(debug_assertions)]
pub async fn upgrade_test_checkpoint(marker: &Path) -> Result<(), String> {
    std::fs::write(marker, b"prechecked").map_err(|error| error.to_string())?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while marker.exists() {
        if tokio::time::Instant::now() >= deadline {
            return Err("upgrade test handshake timed out".into());
        }
        tokio::task::yield_now().await;
    }
    Ok(())
}

/// The uninstall terminal as the door renders it: the serialized
/// `UninstallCascadeTerminal` (serde tag `outcome`) plus the preserved
/// one-shot terminal code the client exits with.
#[derive(Debug, Clone)]
pub struct UninstallOutcome {
    pub body: serde_json::Value,
    pub terminal_code: i32,
}

/// Story 19-2 (D-19-2-14 A) — the root's blocking Worker freeze/thaw:
/// `(pid, frozen)`. `None` ⇒ the pid is no supervised Worker; `Some(Err(code))`
/// ⇒ 409 with `code` (`worker_freeze_failed`, or `worker_pause_unsupported`
/// under the D-19-2-14 C fallback).
pub type WorkerFreezeHook =
    Arc<dyn Fn(u32, bool) -> Option<Result<(), &'static str>> + Send + Sync>;
/// Story 38.9 — stop the foreign run of an unloaded pid: `None` when it had none, else whether its container is
/// confirmed gone.
pub type ForeignStop = Arc<dyn Fn(u32) -> Option<bool> + Send + Sync>;
/// Story 19-2 (D-19-2-16 A leg 3) — stop the Worker whose binding recorded
/// this spawn token; returns its spirit id, `None` when none did.
pub type WorkerRevokeStopHook =
    Arc<dyn Fn(maos_domain::invariants::i1::TokenId) -> Option<String> + Send + Sync>;

/// Where the upgrade successor factory finds the target manifest path.
///
/// The kernel factory signature (`SuccessorSpiritFactory::create`) receives
/// only the PARSED bundle, which carries no source path — but the butler arm
/// must re-parse `[epistemic_policy]` from the target manifest to build a FAITHFUL
/// successor (a bare `Butler::new()` completes the swap and silently loses the
/// halt — the AC4 root-E falsifier). The door stages the path here just before
/// invoking the upgrade and clears it after; the in-process factory reads that
/// staged file ONCE and builds from the same text it pin-checked.
#[derive(Clone, Default)]
pub struct SuccessorManifestSlot {
    path: Arc<Mutex<Option<PathBuf>>>,
    /// Story 20-9 — where a staged component's relative `artifact` resolves (the door stages
    /// manifest bytes in a private file; the artifact stays in the operator's directory).
    origin: Arc<Mutex<Option<PathBuf>>>,
    /// The component the exact hop staged here was verified against, held open: one-shot,
    /// consumed by the successor factory, dropped (closed) by the next `stage`/`take`.
    artifact: Arc<Mutex<Option<HeldLaunch>>>,
}

/// A held, one-shot component file in transit (a `spirit_session::LaunchArtifact`), typed
/// opaquely so the door compiles without the WASM host.
pub type HeldLaunch = Box<dyn std::any::Any + Send>;

const POISONED: &str =
    "successor manifest slot: poisoned — a prior panic left upgrade staging inconsistent";

impl SuccessorManifestSlot {
    pub fn stage(&self, path: PathBuf) {
        *self.path.lock().expect(POISONED) = Some(path);
        *self.origin.lock().expect(POISONED) = None;
        *self.artifact.lock().expect(POISONED) = None;
    }

    /// Stage `path` whose relative `artifact` resolves against `origin`; `held` is the
    /// component acquired for exactly this hop (none for an in-process successor).
    pub fn stage_at(&self, path: PathBuf, origin: PathBuf, held: Option<HeldLaunch>) {
        *self.path.lock().expect(POISONED) = Some(path);
        *self.origin.lock().expect(POISONED) = Some(origin);
        *self.artifact.lock().expect(POISONED) = held;
    }

    pub fn take(&self) -> Option<PathBuf> {
        self.origin.lock().expect(POISONED).take();
        self.artifact.lock().expect(POISONED).take();
        self.path.lock().expect(POISONED).take()
    }

    /// The staged hop's held component, once: a second call (or a later hop that staged none)
    /// finds nothing, so a launch can never reuse a file that was not verified for it.
    pub fn take_artifact(&self) -> Option<HeldLaunch> {
        self.artifact.lock().expect(POISONED).take()
    }

    /// Read WITHOUT clearing: the factory may be consulted per hop while the
    /// door owns the slot's lifecycle (it clears with [`Self::take`]).
    pub fn peek(&self) -> Option<PathBuf> {
        self.path.lock().expect(POISONED).clone()
    }

    pub fn peek_origin(&self) -> Option<PathBuf> {
        self.origin.lock().expect(POISONED).clone()
    }
}

/// Production per-Spirit lock registry used by [`OperatorDoor`].
///
/// Public only so the integration proof can exercise the exact lock registry
/// without constructing unrelated kernel adapters.
#[doc(hidden)]
#[derive(Default)]
pub struct SpiritCommandLocks {
    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl SpiritCommandLocks {
    pub fn spirit_lock(&self, spirit_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self
            .locks
            .lock()
            .expect("spirit lock map: poisoned — a prior panic left serialization inconsistent");
        Arc::clone(locks.entry(spirit_id.to_string()).or_default())
    }
}

/// The door's kernel handles. One `Arc` around all of them so `submit` moves a
/// single clone into the spawned kernel future.
struct DoorInner {
    scheduler: Arc<maos_kernel_core::scheduler::SpiritSchedulerAdapter>,
    policy: Arc<maos_kernel_core::capability::cap_policy::PolicyTable>,
    halt_registry: Arc<maos_kernel_core::halt::HaltRegistry>,
    orchestrator_registry: Arc<maos_orchestrator_buffer::OrchestratorBufferRegistry>,
    output_markers: Arc<maos_kernel_core::halt::OutputMarkerRegistry>,
    revocation_applier: Arc<maos_kernel_core::revocation::RevocationApplier>,
    hot_swap_coordinator: Arc<maos_kernel_core::hot_swap::HotSwapCoordinator>,
    capability: Arc<maos_kernel_core::api::CapabilityRegistryAdapter>,
    memory: Arc<maos_kernel_core::memory::MemoryManagerAdapter>,
    orchestrator:
        Arc<maos_kernel_core::capability::working_memory::orchestrator::WorkingMemoryOrchestrator>,
    mailbox: Arc<maos_kernel_core::iac::Mailbox>,
    notification_dispatcher: Arc<maos_director_surface::notification::NotificationDispatcher>,
    transparency_log: Arc<maos_kernel_core::iac::TransparencyLogAdapter>,
    crypto_provider: Arc<dyn maos_domain::ports::crypto::CryptoProvider>,
    /// Cloned at boot BEFORE the anchor moves into `LocalFileRegistryClient`
    /// (D-16-1-X): re-reading `MAOS_CRL_TRUST_ANCHOR_PUB_HEX` per request would
    /// let the anchor change under a running daemon.
    crl_trust_anchor: Option<Vec<u8>>,
    /// Per-CRL (matched, revoked) counts of CRLs applied THROUGH this door.
    /// `RevocationApplier::list_applied` retains only ids, but the operator
    /// read route must report real occupancy, not zeros.
    crl_reports: Mutex<BTreeMap<[u8; 32], (usize, usize)>>,
    daemon_pid: u32,
    boot_nonce: u64,
    runtime: tokio::runtime::Handle,
    private_ops: Arc<dyn BinPrivateOps>,
    successor_manifest_slot: SuccessorManifestSlot,
    upgrade_lock: tokio::sync::Mutex<()>,
    spirit_locks: SpiritCommandLocks,
    command_tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
    post_unload_stop: Mutex<Option<Arc<dyn Fn(u32) + Send + Sync>>>,
    /// Stops the foreign run of an unloaded pid: `None` when it had none, else whether its container is gone.
    foreign_stop: std::sync::OnceLock<ForeignStop>,
    worker_freeze: Mutex<Option<WorkerFreezeHook>>,
    worker_revoke_stop: Mutex<Option<WorkerRevokeStopHook>>,
    forget_pump: Mutex<Option<std::sync::Weak<crate::hook_pump::HookPump>>>,
    /// Story 19-7 — the set-once re-pin control. Empty (every route 404) in
    /// every root but `cohort-a2a-daemon`, which installs its live pin store.
    repin: Arc<crate::repin_door::RepinControl>,
    /// FR13 — the durable quarantine holds; set once by the composition root (absent in tests
    /// that do not exercise them).
    quarantine: Mutex<Option<Arc<crate::quarantine::QuarantineGate>>>,
    /// Story 22-2 (D-22-2-02 A) — the live Transparency Log file the writability probe opens
    /// its own connection to. Set once by the composition root; unset reads as not writable.
    audit_store_path: std::sync::OnceLock<std::path::PathBuf>,
    /// Story 22-4 — the Host's directed tasks; set once by the composition root.
    directed_tasks: Mutex<Option<Arc<crate::directed_task::DirectedTasks>>>,
    /// Story 24.3 — the interactive approval hold; unset, a decision is `approval_hold_unavailable`.
    approval_hold: std::sync::OnceLock<Arc<crate::approval_hold::ApprovalHold>>,
    /// Story 24.6 — the budget controller; unset, an override is `budget_unavailable`.
    budget: std::sync::OnceLock<Arc<crate::budget_control::BudgetControl>>,
    /// Story 24.2 — where the inbox reads the skill queue; unset, the canonical MAOS home.
    skill_queue_path: std::sync::OnceLock<PathBuf>,
    /// Story 24.2 — where the inbox discovers skills and looks for a legacy queue (search roots,
    /// legacy queue file); unset, the conventional search path and the old data-home queue.
    skill_scan: std::sync::OnceLock<(Vec<PathBuf>, PathBuf)>,
    /// Story 23-5 (D-23-5-25 A) — the outbound A2A peers; set once by the composition root.
    a2a_outbound: Mutex<Option<Arc<dyn A2aOutboundPort>>>,
    /// Story 24.5 — the Host's collective digest producer; set once by the cohort daemon root.
    collective_digest:
        Mutex<Option<Arc<dyn crate::collective_read_port::CollectiveDigestReadPort>>>,
    /// Story 24.4 — operation id -> the incarnation (PID, boot nonce, runtime publication) a
    /// policy command was admitted for; checked under the Spirit's lock at execution.
    policy_bindings: Mutex<HashMap<String, PolicyBinding>>,
    /// Story 24.4 — the runtime publication each `(pid, boot nonce)` was last seen with: the
    /// weak handle keeps the object's address from being reused while the identity is held, and
    /// a fresh number is issued whenever a different object is published (a hot swap).
    publications: Mutex<
        HashMap<
            (u32, u64),
            (
                std::sync::Weak<dyn maos_kernel_core::scheduler::control_block::AnySpiritObj>,
                u64,
            ),
        >,
    >,
    publication_counter: std::sync::atomic::AtomicU64,
    /// Story 24.1 — the set-once operator admission (credentials, policy, replay). Unset, every
    /// request is refused `operator_unavailable`: the door fails closed.
    admission: std::sync::OnceLock<Arc<crate::operator_wiring::OperatorAdmission>>,
    /// Story 24.1 — the diagnostic seam of the four admission/receipt boundaries (no production
    /// root installs one).
    probe: Mutex<Option<Arc<dyn DoorProbe>>>,
    /// Story 24.1 — the typed outcome the server-side boundary reached for each admitted
    /// operation, newest last, bounded to [`OBSERVED_OUTCOMES`].
    observed: Mutex<VecDeque<(String, SubmitOutcome)>>,
    /// Story 24.1 — operation ids of keyed asks whose completion receipt is still being written:
    /// a retry that meets one is not a missing receipt. Bounded by the commands in flight; an
    /// entry leaves with its command, panic included.
    ask_receipts_pending: Mutex<std::collections::HashSet<String>>,
}

/// Longest the writability probe waits for the audit store's write lock. Well under the
/// door's 10 s route budget, so a held lock reads as "not writable" rather than a timeout.
const AUDIT_PROBE_BUSY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

/// Story 22-2 (D-22-2-02 A) — can the store at `path` take a write lock right now? Opens a
/// fresh connection (never the adapter's, whose mutex the writer holds), runs
/// `BEGIN IMMEDIATE`, a same-value `user_version` write and `ROLLBACK`; it writes no row.
fn audit_store_accepts_write_lock(path: &std::path::Path) -> bool {
    let Ok(connection) = maos_iac::adapter::transparency_log::open_log_connection(
        path,
        maos_iac::adapter::transparency_log::LogRole::Segment,
    ) else {
        return false;
    };
    // `BEGIN IMMEDIATE` alone succeeds on a WAL store whose main file is read-only (a read-only
    // remount, a revoked write permission): SQLite opened it read-only and defers the refusal
    // to the first page write. So the transaction rewrites `user_version` to its current value,
    // which dirties the header page, then rolls back: no row, no change.
    if connection.busy_timeout(AUDIT_PROBE_BUSY_TIMEOUT).is_err() {
        return false;
    }
    let Ok(version) =
        connection.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
    else {
        return false;
    };
    connection
        .execute_batch(&format!(
            "BEGIN IMMEDIATE; PRAGMA user_version = {version}; ROLLBACK;"
        ))
        .is_ok()
}

/// How many server-side outcomes [`OperatorDoor::observed_outcomes`] keeps.
const OBSERVED_OUTCOMES: usize = 1024;

/// Diagnostic seam at the four boundaries Story 24.1 makes load-bearing. No production root
/// installs one; every method defaults to "proceed".
pub trait DoorProbe: Send + Sync + 'static {
    /// Immediately before the mandatory admission decision row is appended, on the request
    /// thread. `Err` makes that append fail: nothing is written and nothing is submitted.
    fn decision_append(&self, _record: &OperatorDecisionRecord) -> Result<(), String> {
        Ok(())
    }

    /// In the worker, with the per-Spirit lock held and BEFORE the `QUEUED → STARTED` CAS.
    fn before_start(&self, _operation_id: &str) {}

    /// In the worker, immediately AFTER the CAS won and before the handler runs.
    fn after_start(&self, _operation_id: &str) {}

    /// Immediately before the completion row is appended, after the effect. `Err` makes that
    /// append fail.
    fn completion_append(&self, _operation_id: &str) -> Result<(), String> {
        Ok(())
    }
}

/// Marks an operation's keyed ask as still writing its completion receipt; leaves on drop.
struct PendingAskReceipt<'a> {
    pending: &'a Mutex<std::collections::HashSet<String>>,
    operation_id: String,
}

impl<'a> PendingAskReceipt<'a> {
    fn enter(pending: &'a Mutex<std::collections::HashSet<String>>, operation_id: &str) -> Self {
        pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(operation_id.to_owned());
        Self {
            pending,
            operation_id: operation_id.to_owned(),
        }
    }
}

impl Drop for PendingAskReceipt<'_> {
    fn drop(&mut self) {
        self.pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&self.operation_id);
    }
}

/// The correlation of an outbound `a2a-send` completion row that returned `task_id` for `peer`:
/// the durable `(peer, task id) → admitted actor` binding a later poll consults.
fn a2a_owner_key(peer: &str, task_id: &str) -> String {
    use sha2::{Digest as _, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"maos.operator.a2a.owner.v1");
    for part in [peer, task_id] {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part.as_bytes());
    }
    format!("operator.a2a.owner:{:x}", hash.finalize())
}

/// Story 24.4 — the incarnation a policy command was admitted for.
struct PolicyBinding {
    spirit_id: String,
    pid: u32,
    boot_nonce: u64,
    generation: u64,
    no_upward_posture: bool,
}

/// What the door decided about a policy-bound command under the Spirit's lock.
struct PolicyGate {
    refusal: Option<OperatorOutcome>,
    no_upward_posture: bool,
}

/// The immutable identity of one admitted command, carried from admission through the queue and
/// the handler to its receipt. Built once from the admission; never re-derived from the request.
struct CommandCtx {
    principal: OperatorPrincipal,
    /// The principal's tagged key: the `actor` column of every row this command writes.
    actor: String,
    /// The admission's correlation: the join key of this command's decision row and receipt.
    operation_id: String,
    /// Story 24.4 — set only for a policy command bound at admission: a posture command must not
    /// raise the Spirit's posture above the one it has when the command runs.
    no_upward_posture: bool,
}

/// The `maos_control::OperatorCommandPort` over the daemon's live kernel.
///
/// Always constructed behind an `Arc` (the server takes
/// `Arc<dyn OperatorCommandPort>`); the inner `Arc` makes `submit`'s hand-off
/// to the spawned future a single clone.
pub struct OperatorDoor(Arc<DoorInner>);

impl OperatorDoor {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        scheduler: Arc<maos_kernel_core::scheduler::SpiritSchedulerAdapter>,
        policy: Arc<maos_kernel_core::capability::cap_policy::PolicyTable>,
        halt_registry: Arc<maos_kernel_core::halt::HaltRegistry>,
        output_markers: Arc<maos_kernel_core::halt::OutputMarkerRegistry>,
        orchestrator_registry: Arc<maos_orchestrator_buffer::OrchestratorBufferRegistry>,
        revocation_applier: Arc<maos_kernel_core::revocation::RevocationApplier>,
        hot_swap_coordinator: Arc<maos_kernel_core::hot_swap::HotSwapCoordinator>,
        capability: Arc<maos_kernel_core::api::CapabilityRegistryAdapter>,
        memory: Arc<maos_kernel_core::memory::MemoryManagerAdapter>,
        orchestrator: Arc<
            maos_kernel_core::capability::working_memory::orchestrator::WorkingMemoryOrchestrator,
        >,
        mailbox: Arc<maos_kernel_core::iac::Mailbox>,
        notification_dispatcher: Arc<maos_director_surface::notification::NotificationDispatcher>,
        transparency_log: Arc<maos_kernel_core::iac::TransparencyLogAdapter>,
        crypto_provider: Arc<dyn maos_domain::ports::crypto::CryptoProvider>,
        crl_trust_anchor: Option<Vec<u8>>,
        boot_nonce: u64,
        runtime: tokio::runtime::Handle,
        private_ops: Arc<dyn BinPrivateOps>,
        successor_manifest_slot: SuccessorManifestSlot,
    ) -> Self {
        Self(Arc::new(DoorInner {
            scheduler,
            policy,
            halt_registry,
            orchestrator_registry,
            revocation_applier,
            hot_swap_coordinator,
            capability,
            memory,
            orchestrator,
            mailbox,
            notification_dispatcher,
            transparency_log,
            crypto_provider,
            crl_trust_anchor,
            crl_reports: Mutex::new(BTreeMap::new()),
            daemon_pid: std::process::id(),
            boot_nonce,
            runtime,
            private_ops,
            successor_manifest_slot,
            upgrade_lock: tokio::sync::Mutex::new(()),
            output_markers,
            spirit_locks: SpiritCommandLocks::default(),
            command_tasks: Mutex::new(Vec::new()),
            post_unload_stop: Mutex::new(None),
            foreign_stop: std::sync::OnceLock::new(),
            worker_freeze: Mutex::new(None),
            worker_revoke_stop: Mutex::new(None),
            forget_pump: Mutex::default(),
            repin: Arc::new(crate::repin_door::RepinControl::new()),
            quarantine: Mutex::default(),
            audit_store_path: std::sync::OnceLock::new(),
            directed_tasks: Mutex::default(),
            approval_hold: std::sync::OnceLock::new(),
            budget: std::sync::OnceLock::new(),
            skill_queue_path: std::sync::OnceLock::new(),
            skill_scan: std::sync::OnceLock::new(),
            a2a_outbound: Mutex::default(),
            collective_digest: Mutex::default(),
            policy_bindings: Mutex::default(),
            publications: Mutex::default(),
            publication_counter: std::sync::atomic::AtomicU64::new(0),
            admission: std::sync::OnceLock::new(),
            probe: Mutex::default(),
            observed: Mutex::default(),
            ask_receipts_pending: Mutex::default(),
        }))
    }

    /// Story 22-2 — name the live audit store for the `/v1/daemon` writability probe.
    pub fn set_audit_store_path(&self, path: std::path::PathBuf) {
        let _ = self.0.audit_store_path.set(path);
    }

    /// Story 22-4 — install the Host's directed-task registry (the `ask` verb and
    /// `GET /v1/tasks/{id}`). Uninstalled, every ask is a typed `spirit_not_directable`.
    pub fn set_directed_tasks(&self, tasks: Arc<crate::directed_task::DirectedTasks>) {
        *self
            .0
            .directed_tasks
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(tasks);
    }

    /// Story 24.2 — name the skill queue file the inbox reads (set once; default: the MAOS home).
    pub fn set_skill_queue_path(&self, path: PathBuf) {
        let _ = self.0.skill_queue_path.set(path);
    }

    /// Story 24.2 — name the skill search roots and the legacy queue file the inbox inspects
    /// (set once; default: the conventional search path and the old shared data-home queue).
    pub fn set_skill_scan(&self, roots: Vec<PathBuf>, legacy_queue: PathBuf) {
        let _ = self.0.skill_scan.set((roots, legacy_queue));
    }

    /// Story 24.6 — install the budget controller (set once).
    pub fn set_budget_control(&self, control: Arc<crate::budget_control::BudgetControl>) {
        let _ = self.0.budget.set(control);
    }

    /// Story 24.3 — install the interactive approval hold (set once). The same hold must be
    /// bound to the capability issuer as its approval gate; the door only resolves generations.
    pub fn set_approval_hold(&self, hold: Arc<crate::approval_hold::ApprovalHold>) {
        let _ = self.0.approval_hold.set(hold);
    }

    /// The installed approval hold, for the faces that tell a caller a Spirit waits for one (Story 39.2).
    pub fn approval_hold(&self) -> Option<Arc<crate::approval_hold::ApprovalHold>> {
        self.0.approval_hold.get().cloned()
    }

    /// Story 24.1 — install the daemon's operator admission (set once). Without it the door
    /// answers every request `operator_unavailable`.
    pub fn set_operator_admission(
        &self,
        admission: Arc<crate::operator_wiring::OperatorAdmission>,
    ) {
        let _ = self.0.admission.set(admission);
    }

    /// Story 43.13 — the one Transparency Log row of a boot that says which operator policy it
    /// serves (source, policy digest, matrix digest, analyser version), so a restored or replaced
    /// snapshot leaves a trace. It carries digests and codes, never policy text.
    pub fn record_policy_boot(&self, row: &serde_json::Value) {
        let _ = self.0.transparency_log.insert_frame_event(
            maos_kernel_core::iac::transparency_log::FrameKind::CapabilityInvocation,
            self.0.daemon_pid,
            None,
            "operator.policy_boot",
            row.to_string().as_bytes(),
            maos_domain::invariants::i3::FrameOrigin::Kernel,
        );
    }

    /// Story 24.1 — the installed operator admission, for the daemon's own surfaces (the shell
    /// authenticates its caller through it). `None` until installed.
    pub fn operator_admission(&self) -> Option<Arc<crate::operator_wiring::OperatorAdmission>> {
        self.0.admission.get().map(Arc::clone)
    }

    /// Story 24.1 — install the diagnostic probe.
    pub fn set_probe(&self, probe: Arc<dyn DoorProbe>) {
        *self
            .0
            .probe
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(probe);
    }

    /// Story 24.1 — the server-side outcomes recorded at the submit-and-withdraw boundary, as
    /// `(operation_id, outcome)`, oldest first (bounded). A withdrawn queued command appears as
    /// `SpiritBusy`, a started one that outlived its budget as `HandlerStillRunning`, whether or
    /// not the client was still connected.
    pub fn observed_outcomes(&self) -> Vec<(String, SubmitOutcome)> {
        self.0
            .observed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .cloned()
            .collect()
    }

    pub fn set_forget_pump(&self, pump: &Arc<crate::hook_pump::HookPump>) {
        *self.0.forget_pump.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::downgrade(pump));
    }

    /// FR13 — install the daemon's quarantine gate (the release verb and the swap refusal).
    pub fn set_quarantine(&self, gate: Arc<crate::quarantine::QuarantineGate>) {
        *self.0.quarantine.lock().unwrap_or_else(|e| e.into_inner()) = Some(gate);
    }

    /// The per-Spirit serialization lock (D-16-1-R). Exposed so the in-process
    /// proof can hold one Spirit busy past a second command's deadline and
    /// observe the never-runs contract against the REAL port.
    pub fn spirit_lock(&self, spirit_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.0.spirit_lock(spirit_id)
    }

    /// Await every command that reached the runtime. Call only after the HTTP
    /// server has stopped accepting and joined its connection workers.
    pub async fn drain_started_tasks(&self) {
        let tasks = {
            let mut tasks = self
                .0
                .command_tasks
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::take(&mut *tasks)
        };
        for task in tasks {
            if let Err(error) = task.await {
                eprintln!("maos: operator command task failed during drain: {error}");
            }
        }
    }

    /// Daemon-lifetime output markers emitted by authorized halt overrides.
    pub fn output_markers(&self) -> Arc<maos_kernel_core::halt::OutputMarkerRegistry> {
        Arc::clone(&self.0.output_markers)
    }
    /// Install what stops the foreign run of an unloaded Spirit (Story 38.9): the unload answers after it.
    pub fn set_foreign_stop(&self, stop: ForeignStop) {
        let _ = self.0.foreign_stop.set(stop);
    }
    /// Install the root's idempotent post-unload binding stop.
    pub fn set_post_unload_stop(&self, stop: Arc<dyn Fn(u32) + Send + Sync>) {
        *self
            .0
            .post_unload_stop
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(stop);
    }

    /// Story 19-2 — install the root's Worker freeze/thaw (AC7) and
    /// revoke-stop (AC8) hooks. Uninstalled ⇒ no Worker is frozen or stopped.
    pub fn set_worker_freeze(&self, hook: WorkerFreezeHook) {
        *self
            .0
            .worker_freeze
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(hook);
    }
    pub fn set_worker_revoke_stop(&self, hook: WorkerRevokeStopHook) {
        *self
            .0
            .worker_revoke_stop
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(hook);
    }

    /// Story 19-7 — the door's re-pin control, for `run_cohort_a2a_daemon` to
    /// install the live transport's pin store into after bind.
    pub fn repin_control(&self) -> Arc<crate::repin_door::RepinControl> {
        Arc::clone(&self.0.repin)
    }
}

#[path = "inbox_door.rs"]
mod inbox_door;

impl DoorInner {
    fn spirit_lock(&self, spirit_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.spirit_locks.spirit_lock(spirit_id)
    }
    /// AC4.6: stop the unloaded Worker's binding through the root registry,
    /// whatever the hook did. The bounded CID teardown is blocking runtime I/O,
    /// so it runs off the async worker and completes before the response.
    /// `false`: a foreign run of the Spirit is stopped but its container is not confirmed gone.
    async fn stop_worker_after_unload(&self, pid: u32) -> bool {
        let stop = self
            .post_unload_stop
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if let Some(stop) = stop {
            let _ = tokio::task::spawn_blocking(move || stop(pid)).await;
        }
        match self.foreign_stop.get().cloned() {
            Some(stop) => tokio::task::spawn_blocking(move || stop(pid))
                .await
                .is_ok_and(|gone| gone != Some(false)),
            None => true,
        }
    }

    fn foreign_unconfirmed(spirit_id: &str) -> OperatorOutcome {
        OperatorOutcome::Failed {
            code: "foreign_container_unconfirmed".into(),
            detail: format!(
                "spirit '{spirit_id}' is unloaded and may send nothing, but its container is not confirmed gone"
            ),
        }
    }
    /// Story 19-2 (D-19-2-14 A) — the root's Worker freeze/thaw, off the
    /// async worker (a bounded runtime verb). A panicked hook is a failure.
    async fn worker_freeze(&self, pid: u32, frozen: bool) -> Option<Result<(), &'static str>> {
        let hook = installed(&self.worker_freeze)?;
        tokio::task::spawn_blocking(move || hook(pid, frozen))
            .await
            .unwrap_or(Some(Err("worker_freeze_failed")))
    }

    /// One Approval-Decision row attributed to the authenticated `actor` (its tagged key); a
    /// failed write is 500 `approval_log_failed`.
    fn approval_row(
        &self,
        actor: &str,
        target: &str,
        capability: &str,
        intent: &str,
        reasoning: String,
    ) -> Result<(), OperatorOutcome> {
        self.transparency_log
            .insert_approval_decision(maos_domain::invariants::i4::ApprovalDecision {
                actor: actor.into(),
                target: target.into(),
                capability: capability.into(),
                intent: intent.into(),
                decision: true,
                reasoning: Some(reasoning),
            })
            .map_err(|error| OperatorOutcome::Failed {
                code: "approval_log_failed".into(),
                detail: error.to_string(),
            })
    }

    /// Story 24.3 — resolve one pending approval generation as the authenticated `actor`. The
    /// store commits the state change and the Approval Decision Log row in ONE transaction;
    /// nothing here mints, and no outcome is ever "replay the action".
    fn approval_decision_command(
        &self,
        approval_id: &str,
        approve: bool,
        intent: &str,
        actor: &str,
    ) -> OperatorOutcome {
        use maos_domain::approval_hold::{ApprovalVerdict, HoldRefusal};
        let Some(hold) = self.approval_hold.get() else {
            return OperatorOutcome::Failed {
                code: "approval_hold_unavailable".into(),
                detail: "this daemon holds no approval hold".into(),
            };
        };
        let verdict = if approve {
            ApprovalVerdict::Approve
        } else {
            ApprovalVerdict::Deny
        };
        match tokio::task::block_in_place(|| hold.decide(approval_id, verdict, actor, intent)) {
            Ok(receipt) => OperatorOutcome::Completed(serde_json::json!({
                "approval_id": receipt.id,
                "verdict": receipt.verdict.as_str(),
                "target": receipt.target,
                "capability": receipt.capability,
            })),
            Err(HoldRefusal::NotFound) => Self::not_found(
                "approval_not_found",
                "no live pending approval has this id".into(),
            ),
            Err(HoldRefusal::Expired) => Self::conflict(
                "approval_expired",
                "the approval window closed; nothing was granted",
            ),
            Err(HoldRefusal::Resolved(state)) => Self::conflict(
                "approval_already_resolved",
                format!("the approval is already {state}"),
            ),
            Err(HoldRefusal::Storage) => OperatorOutcome::Failed {
                code: "approval_log_failed".into(),
                detail: "the decision was not recorded; no grant exists".into(),
            },
            Err(HoldRefusal::Uncertain) => OperatorOutcome::Failed {
                code: "approval_uncertain".into(),
                detail:
                    "the commit outcome is unknown; read the pending list before deciding again"
                        .into(),
            },
        }
    }

    /// Story 24.6 — raise a budget for the window of a pending budget halt as `actor`. The
    /// controller commits the limit, the resolution and the approval row in ONE transaction;
    /// nothing is released before it, and no outcome is ever "retry blindly".
    fn budget_override_command(
        &self,
        spirit_id: &str,
        halt_id: &str,
        new_limit: u64,
        expected_version: u64,
        intent: &str,
        actor: &str,
    ) -> OperatorOutcome {
        use maos_domain::budget::BudgetRefusal;
        // maos-control: budget_spend_guard
        let Some(control) = self.budget.get() else {
            return OperatorOutcome::Failed {
                code: "budget_unavailable".into(),
                detail: "this daemon enforces no budgets".into(),
            };
        };
        match tokio::task::block_in_place(|| {
            control.override_limit(
                actor,
                spirit_id,
                halt_id,
                new_limit,
                expected_version,
                intent,
            )
        }) {
            Ok(outcome) if !outcome.enforced => OperatorOutcome::Failed {
                code: "budget_enforcement_pending".into(),
                detail: format!(
                    "the override IS committed (limit version {}); the subject stays denied \
                     until a reconciliation re-evaluates it; do not repeat the override",
                    outcome.receipt.version
                ),
            },
            Ok(outcome) => OperatorOutcome::Completed(serde_json::json!({
                "halt_id": outcome.receipt.halt_id,
                "spirit_id": outcome.receipt.spirit_id,
                "old_limit_micro_usd": outcome.receipt.old_limit_micro_usd,
                "new_limit_micro_usd": outcome.receipt.new_limit_micro_usd,
                "version": outcome.receipt.version,
            })),
            Err(BudgetRefusal::NotFound) => Self::not_found(
                "budget_halt_not_found",
                "no pending budget halt has this id".into(),
            ),
            Err(BudgetRefusal::Resolved) => Self::conflict(
                "budget_halt_resolved",
                "the budget halt is already resolved",
            ),
            Err(BudgetRefusal::StaleVersion) => Self::conflict(
                "budget_version_stale",
                "the limit changed; read the halt again before deciding",
            ),
            Err(BudgetRefusal::NotARaise) => OperatorOutcome::Invalid {
                code: "budget_not_a_raise".into(),
                detail: "the new limit must be above the current one".into(),
            },
            Err(BudgetRefusal::Storage) => OperatorOutcome::Failed {
                code: "approval_log_failed".into(),
                detail: "the override was not recorded; the limit is unchanged".into(),
            },
            Err(BudgetRefusal::Uncertain) => OperatorOutcome::Failed {
                code: "budget_uncertain".into(),
                detail:
                    "the commit outcome is unknown; read the budget halts before deciding again"
                        .into(),
            },
        }
    }

    fn not_found(code: &str, detail: String) -> OperatorOutcome {
        OperatorOutcome::NotFound {
            code: code.to_string(),
            detail,
        }
    }

    fn conflict(code: &str, detail: impl Into<String>) -> OperatorOutcome {
        OperatorOutcome::Conflict {
            code: code.into(),
            detail: detail.into(),
        }
    }

    #[cfg(feature = "network")]
    fn unrestorable(detail: impl Into<String>) -> OperatorOutcome {
        Self::conflict("cold_swap_unrestorable", detail)
    }

    fn spirit_not_loaded(spirit_id: &str) -> OperatorOutcome {
        Self::not_found(
            "spirit_not_loaded",
            format!("spirit '{spirit_id}' is not loaded in this daemon"),
        )
    }

    fn target_unparseable(detail: String) -> OperatorOutcome {
        OperatorOutcome::Invalid {
            code: "target_manifest_unparseable".into(),
            detail,
        }
    }

    /// Dispatch one STARTED command to its handler. Called only after the
    /// per-Spirit lock is held and the `QUEUED → STARTED` CAS won.
    async fn dispatch(
        &self,
        command: OperatorCommand,
        pread: Option<Arc<String>>,
        ctx: &CommandCtx,
    ) -> OperatorOutcome {
        let actor = ctx.actor.as_str();
        match command {
            OperatorCommand::Start { spirit_id } => {
                self.lifecycle_command(
                    "start",
                    maos_domain::invariants::i10::LifecycleEvent::Start,
                    &spirit_id,
                    actor,
                )
                .await
            }
            OperatorCommand::Pause { spirit_id } => {
                self.lifecycle_command(
                    "pause",
                    maos_domain::invariants::i10::LifecycleEvent::Pause,
                    &spirit_id,
                    actor,
                )
                .await
            }
            OperatorCommand::Resume { spirit_id } => {
                self.lifecycle_command(
                    "resume",
                    maos_domain::invariants::i10::LifecycleEvent::Resume,
                    &spirit_id,
                    actor,
                )
                .await
            }
            OperatorCommand::Unload { spirit_id } => {
                self.lifecycle_command(
                    "unload",
                    maos_domain::invariants::i10::LifecycleEvent::Unload,
                    &spirit_id,
                    actor,
                )
                .await
            }
            OperatorCommand::QuarantineRelease { spirit_id } => {
                self.quarantine_release_command(&spirit_id, actor).await
            }
            OperatorCommand::Posture { spirit_id, posture } => {
                self.posture_command(&spirit_id, &posture, actor, ctx.no_upward_posture)
                    .await
            }
            OperatorCommand::Upgrade {
                spirit_id,
                target_manifest,
                policy,
                attestation,
                vetter_keyring,
                from_version,
                candidates,
                create_plan,
            } => {
                self.upgrade_command(
                    &spirit_id,
                    &target_manifest,
                    policy,
                    attestation.as_deref(),
                    vetter_keyring.as_deref(),
                    from_version.as_deref(),
                    &candidates,
                    create_plan,
                )
                .await
            }
            OperatorCommand::HotSwapPrecheck {
                spirit_id,
                target_manifest,
            } => {
                self.precheck_command(&spirit_id, target_manifest.as_deref())
                    .await
            }
            OperatorCommand::Uninstall { spirit_id } => self.uninstall_command(&spirit_id).await,
            OperatorCommand::ResolveHalt {
                spirit_id,
                halt_id,
                resolution,
                rationale,
            } => {
                self.resolve_halt_command(
                    &spirit_id,
                    &halt_id,
                    &resolution,
                    rationale.as_deref(),
                    ctx,
                )
                .await
            }
            OperatorCommand::OrchestratorEnqueue { spirit_id, text } => {
                self.orchestrator_enqueue_command(&spirit_id, &text, actor)
                    .await
            }
            OperatorCommand::OrchestratorRecall { spirit_id } => {
                self.orchestrator_recall_command(&spirit_id, actor).await
            }
            OperatorCommand::OptionPick {
                spirit_id,
                pick,
                work_mode,
            } => {
                self.option_pick_command(&spirit_id, pick, &work_mode, actor)
                    .await
            }
            OperatorCommand::Ask {
                spirit_id,
                text,
                idempotency_key,
                assertion,
            } => {
                self.ask_command(
                    &spirit_id,
                    &text,
                    idempotency_key.as_deref(),
                    assertion.as_ref(),
                    &ctx.principal,
                    &ctx.operation_id,
                )
                .await
            }
            OperatorCommand::RevokeToken { token_id } => {
                self.revoke_token_command(&token_id, actor).await
            }
            OperatorCommand::ImportRevocations { crl } => {
                self.import_revocations_command(&crl).await
            }
            OperatorCommand::ForgetMemory { principal, reason } => {
                self.forget_command(&principal, reason.as_deref()).await
            }
            OperatorCommand::ReleaseLegalHold { principal } => {
                self.release_legal_hold_command(&principal).await
            }
            OperatorCommand::AuditRotate => tokio::task::block_in_place(|| {
                crate::audit_rotation::rotate_now(&self.transparency_log)
            }),
            OperatorCommand::AuditExportEvidence {
                out,
                audit_bundle,
                since,
            } => tokio::task::block_in_place(|| {
                crate::evidence_cycle::export_now(
                    &self.transparency_log,
                    &out,
                    audit_bundle.as_deref(),
                    since.as_deref(),
                )
            }),
            OperatorCommand::AuditInclusionProof {
                frame_id,
                insertion_id,
            } => tokio::task::block_in_place(|| {
                crate::evidence_cycle::prove_row(
                    &self.transparency_log,
                    frame_id.as_deref(),
                    insertion_id,
                )
            }),
            OperatorCommand::AdmitGovernanceSchema { schema } => {
                self.admit_governance_schema_command(schema).await
            }
            // The wire's caller-chosen `actor` is never consulted: the row actor is the
            // authenticated principal (Story 24.1, D-24-1-01).
            OperatorCommand::SkillDecision {
                entry,
                approve,
                actor: _,
            } => skill_operation(
                &self.transparency_log,
                Some(&entry),
                Some((approve, actor)),
                &[],
            ),
            OperatorCommand::RepinDecision {
                peer,
                boot_nonce,
                approve,
                actor: _,
            } => {
                self.repin
                    .decide(&peer, boot_nonce, approve, actor, |row| {
                        self.transparency_log
                            .insert_approval_decision(row)
                            .map_err(|error| error.to_string())
                    })
                    .await
            }
            OperatorCommand::A2aSend { peer, text } => self.a2a_send_command(peer, text).await,
            OperatorCommand::ApprovalDecision {
                approval_id,
                approve,
                intent,
            } => self.approval_decision_command(&approval_id, approve, &intent, actor),
            OperatorCommand::BudgetOverride {
                spirit_id,
                halt_id,
                new_limit_micro_usd,
                expected_version,
                intent,
            } => self.budget_override_command(
                &spirit_id,
                &halt_id,
                new_limit_micro_usd,
                expected_version,
                &intent,
                actor,
            ),
            OperatorCommand::CollectiveDigestRead { target, spirit } => {
                self.collective_digest_read_command(&target, &spirit, &ctx.principal)
                    .await
            }
            #[cfg(feature = "network")]
            OperatorCommand::Load { manifest } => self.load_command(&manifest, pread, actor).await,
            // Air-gap build: the load verb needs the provenance gate, and the
            // gate needs maos-registry. Refuse LOUDLY rather than admit a
            // Spirit with one fewer check than the operator was promised.
            #[cfg(not(feature = "network"))]
            OperatorCommand::Load { .. } => OperatorOutcome::Conflict {
                code: "load_unavailable".into(),
                detail: "this binary was built without the `network` feature, so the model-\
                         provenance admission gate (maos-registry) is absent; loading a Spirit \
                         here would skip a check the operator was promised"
                    .into(),
            },
        }
    }

    // ── handlers ─────────────────────────────────────────────────────────

    /// `start`/`pause`/`resume`/`unload` (D-16-1-L): scheduler transition
    /// FIRST; journal + approval rows only on success. `pause` on a Paused
    /// SCB is `InvalidStateTransition` — mapped honestly to `Conflict`,
    /// never retried (Trap 4: the state is committed before a failing
    /// `on_pause` hook returns, so a retry cannot un-see it).
    async fn lifecycle_command(
        &self,
        verb: &str,
        event: maos_domain::invariants::i10::LifecycleEvent,
        spirit_id: &str,
        actor: &str,
    ) -> OperatorOutcome {
        use maos_domain::lifecycle::LifecycleError;
        use maos_kernel_core::scheduler::control_block::ScbLifecycleState as Scb;

        let Some(pid) = self.scheduler.resolve_pid(spirit_id) else {
            return Self::spirit_not_loaded(spirit_id);
        };
        // ⚠ D-16-1-J — `start` is `Loaded → Running` and NOTHING else, and the
        // kernel's table alone does not give that: `is_transition_allowed`
        // keys on the TARGET state, so it also permits `Paused → Running`.
        // Measured against a live butler: `maosctl start butler` on a PAUSED
        // Spirit returned 200 `Running` and journaled a `Start` row — the same
        // class of lie as the retired `stop` verb journaling a `Halt`. An
        // operator who paused a Spirit and then "started" it must be told
        // which verb actually resumes it.
        if verb == "start" {
            let current = self.scb_state(spirit_id);
            if current
                != Some(maos_kernel_core::scheduler::control_block::ScbLifecycleState::Loaded)
            {
                return OperatorOutcome::Conflict {
                    code: "invalid_state_transition".into(),
                    detail: match current {
                        Some(
                            maos_kernel_core::scheduler::control_block::ScbLifecycleState::Paused,
                        ) => format!(
                            "spirit '{spirit_id}' is Paused, not Loaded — use `maosctl resume` \
                             to return it to Running"
                        ),
                        Some(state) => format!(
                            "spirit '{spirit_id}' is in state {state:?}; start only moves a \
                             Loaded Spirit to Running"
                        ),
                        None => format!("spirit '{spirit_id}' has no control block"),
                    },
                };
            }
        }
        // Story 19-2 (AC7.2, D-19-2-14 A) — a Worker is frozen BEFORE its SCB
        // pauses and thawed BEFORE it resumes: a refused freeze/thaw leaves
        // the SCB untouched (never `Paused` over a running container), and a
        // transition that did not land undoes it.
        let freeze = match (verb, self.scb_state(spirit_id)) {
            ("pause", Some(Scb::Running)) => Some(true),
            ("resume", Some(Scb::Paused)) => Some(false),
            _ => None,
        };
        let mut frozen = None;
        if let Some(target) = freeze {
            match self.worker_freeze(pid, target).await {
                Some(Err(code)) => {
                    return OperatorOutcome::Conflict {
                        code: code.into(),
                        detail: format!("Worker '{spirit_id}' not frozen/thawed; {verb} not run"),
                    }
                }
                done => frozen = done.map(|_| target),
            }
        }
        let transitioned = match verb {
            "start" => self.scheduler.start(pid).await,
            "pause" => self.scheduler.pause(pid).await,
            "resume" => self.scheduler.resume(pid).await,
            "unload" => self.scheduler.unload(pid).await,
            _ => unreachable!("lifecycle_command is only called with the four scheduler verbs"),
        };
        if let (Err(_), Some(target)) = (&transitioned, frozen) {
            let landed = if target { Scb::Paused } else { Scb::Running };
            if self.scb_state(spirit_id) != Some(landed) {
                if let Some(Err(code)) = self.worker_freeze(pid, !target).await {
                    eprintln!("maos: {verb} '{spirit_id}' failed; freeze undo: {code}");
                }
            }
        }
        let mut foreign_gone = true;
        if verb == "unload" {
            foreign_gone = self.stop_worker_after_unload(pid).await;
        }
        if let Err(error) = transitioned {
            return match &error {
                LifecycleError::InvalidStateTransition { current, verb, .. } => {
                    OperatorOutcome::Conflict {
                        code: "invalid_state_transition".into(),
                        detail: format!(
                            "spirit '{spirit_id}' is in state {current:?}, cannot execute verb {verb:?}"
                        ),
                    }
                }
                LifecycleError::NotLoaded { .. } => Self::spirit_not_loaded(spirit_id),
                LifecycleError::HookBudgetExceeded { hook_name, .. } => OperatorOutcome::Failed {
                    code: "hook_budget_exceeded".into(),
                    detail: format!("spirit '{spirit_id}': hook {hook_name} exceeded its budget"),
                },
                other => OperatorOutcome::Failed {
                    code: "lifecycle_failed".into(),
                    detail: other.to_string(),
                },
            };
        }
        if verb == "unload" {
            self.private_ops.forget_promotion_set(spirit_id, pid);
        }
        if verb == "unload" {
            // Story 22-4 (AC4) — an unloaded Spirit's queued tasks end `failed/spirit_unloaded`.
            if let Some(tasks) = installed(&self.directed_tasks) {
                tasks.spirit_unloaded(spirit_id);
            }
        }

        if let Err(error) = self
            .private_ops
            .append_lifecycle_journal(event, spirit_id)
            .await
        {
            return OperatorOutcome::Failed {
                code: "journal_failed".into(),
                detail: error,
            };
        }
        if let Err(error) = maos_orchestrator_buffer::journal_director_lifecycle_action(
            &self.transparency_log,
            actor,
            spirit_id,
            verb,
        ) {
            return OperatorOutcome::Failed {
                code: "approval_log_failed".into(),
                detail: error.to_string(),
            };
        }

        if !foreign_gone {
            return Self::foreign_unconfirmed(spirit_id);
        }

        let lifecycle_state = self
            .scb_state(spirit_id)
            .map(|state| format!("{state:?}"))
            .unwrap_or_else(|| "Unloaded".into());
        let mut body = serde_json::json!({
            "spirit_id": spirit_id,
            "verb": verb,
            "lifecycle_state": lifecycle_state,
        });
        if matches!(verb, "pause" | "resume") {
            // AC7.4 — the capability fence, read back rather than assumed.
            body["fenced"] = self.capability.is_paused(pid).into();
            body["quarantined"] = self.capability.is_quarantined(pid).into();
            body["director_paused"] = self.capability.is_director_paused(pid).into();
        }
        if let Some(frozen) = frozen {
            body["frozen"] = frozen.into();
        }
        OperatorOutcome::Completed(body)
    }
    /// Story 16-6 — `POST /v1/spirits`: admit a Spirit into the running
    /// daemon and leave it in `Loaded`.
    ///
    /// It does NOT start the Spirit. `load` and `start` are two of FR9's five
    /// verbs, and collapsing them would leave `maosctl start` with no
    /// operator-creatable subject — which is the state it has been in since
    /// 16-1 shipped it, because every root loads, admits and starts in one
    /// unbroken run before the serving loop this door answers from.
    ///
    /// Serialization: the per-Spirit lock for this id was taken by
    /// `run_command` BEFORE the `QUEUED → STARTED` CAS, using the id peeked
    /// out of the manifest — so a contended pair behaves exactly like every
    /// other verb (the loser is withdrawn as `spirit_busy` within
    /// `lock_wait`), and the kernel's own non-atomic `AlreadyLoaded` guard
    /// (a `resolve_pid` read and an `insert` in separate acquisitions, with
    /// the whole of `admit_spirit` between them) cannot be raced through this
    /// door.
    #[cfg(feature = "network")]
    async fn load_command(
        &self,
        manifest: &str,
        pread: Option<Arc<String>>,
        actor: &str,
    ) -> OperatorOutcome {
        use crate::admission::AdmissionRefusal;

        let path = Path::new(manifest);
        // D-16-1-X — the client canonicalises; the daemon refuses to guess.
        // A relative path here would resolve in the DAEMON's working
        // directory, which is not the operator's.
        if !path.is_absolute() {
            return OperatorOutcome::Invalid {
                code: "manifest_not_canonical".into(),
                detail: format!(
                    "manifest path '{manifest}' is not absolute; the client canonicalises \
                     before sending because the daemon's working directory is not yours"
                ),
            };
        }

        let admitted = match self.private_ops.load_spirit(path, pread).await {
            Ok(admitted) => admitted,
            Err(refusal) => {
                let code = refusal.code().to_owned();
                let detail = refusal.to_string();
                // An id already in the scheduler is a STATE conflict (409);
                // every other refusal is a bad request (400). A load that is
                // refused has left nothing behind either way — the triple
                // rolls back its own partial admission.
                return if refusal.is_already_loaded() {
                    OperatorOutcome::Conflict { code, detail }
                } else {
                    match refusal {
                        AdmissionRefusal::Start { .. } => OperatorOutcome::Failed { code, detail },
                        _ => OperatorOutcome::Invalid { code, detail },
                    }
                };
            }
        };

        let mut payload = serde_json::json!({
            "spirit_id": admitted.spirit_id,
            "verb": "load",
            "pid": admitted.pid,
            "lifecycle_state": self
                .scb_state(&admitted.spirit_id)
                .map(|state| format!("{state:?}"))
                .unwrap_or_else(|| "Unloaded".into()),
            "effective_sandbox_tier": format!("{:?}", admitted.sandbox.tier),
            "requested_posture_ceiling": format!("{:?}", admitted.requested_posture_ceiling),
            "effective_posture_ceiling": format!("{:?}", admitted.effective_posture_ceiling),
        });
        if let Err(error) = self
            .private_ops
            .append_lifecycle_journal(
                maos_domain::invariants::i10::LifecycleEvent::Load,
                &admitted.spirit_id,
            )
            .await
        {
            eprintln!(
                "maos: WARNING — load for '{}' admitted but lifecycle journal failed: {error}",
                admitted.spirit_id
            );
            payload["journal_error"] = serde_json::Value::String(error);
        }
        if let Err(error) = maos_orchestrator_buffer::journal_director_lifecycle_action(
            &self.transparency_log,
            actor,
            &admitted.spirit_id,
            "load",
        ) {
            eprintln!(
                "maos: WARNING — load for '{}' admitted but approval log failed: {error}",
                admitted.spirit_id
            );
            payload["approval_log_error"] = serde_json::Value::String(error.to_string());
        }
        OperatorOutcome::Completed(payload)
    }

    /// Posture shift (D-16-1-L): resolve → `policy.shift_posture` → journal
    /// `PostureShift` → approval row. The `from` value is read from the SAME
    /// `PolicyTable` snapshot `evaluate_with_posture` reads — never a journal
    /// row and never a manifest re-parse (the HEAD arm re-admitted pid 0 from
    /// a CWD-relative manifest, which touched nothing the daemon runs).
    async fn posture_command(
        &self,
        spirit_id: &str,
        posture: &str,
        actor: &str,
        no_upward_posture: bool,
    ) -> OperatorOutcome {
        let Some(pid) = self.scheduler.resolve_pid(spirit_id) else {
            return Self::spirit_not_loaded(spirit_id);
        };
        let new_posture = match posture {
            "cautious" => maos_kernel_core::security::manifest::Posture::Cautious,
            "assistive" => maos_kernel_core::security::manifest::Posture::Assistive,
            "autonomous-with-halt" => {
                maos_kernel_core::security::manifest::Posture::AutonomousWithHalt
            }
            // Fixed text: the decoded request value is never echoed.
            _ => {
                return OperatorOutcome::Invalid {
                    code: "unknown_posture".into(),
                    detail: "unknown posture — expected cautious|assistive|autonomous-with-halt"
                        .into(),
                }
            }
        };
        let previous = self
            .policy
            .inner()
            .load_full()
            .spirit_postures
            .get(&pid)
            .map(|state| state.current);
        if no_upward_posture && !previous.is_some_and(|current| new_posture <= current) {
            // Story 24.4 — a containment command may only hold or lower the posture the Spirit
            // has NOW (read under the Spirit's lock, immediately before the shift): a human who
            // lowered it after the rule observed it is not overridden upward. An unreadable
            // posture proves nothing, so it refuses too.
            return OperatorOutcome::Conflict {
                code: "posture_upward".into(),
                detail: "a policy command may not raise the Spirit's posture; nothing changed"
                    .into(),
            };
        }
        match self.policy.shift_posture(pid, new_posture) {
            Err(maos_kernel_core::security::posture::PostureError::UnknownSpirit(_)) => {
                Self::spirit_not_loaded(spirit_id)
            }
            Err(maos_kernel_core::security::posture::PostureError::AboveCeiling {
                allowed,
                ..
            }) => OperatorOutcome::Conflict {
                code: "above_posture_ceiling".into(),
                detail: format!(
                    "spirit '{spirit_id}' ceiling is {allowed:?}; the requested posture exceeds it"
                ),
            },
            Err(error) => OperatorOutcome::Conflict {
                code: "posture_shift_failed".into(),
                detail: error.to_string(),
            },
            Ok(hash) => {
                if let Err(error) = self
                    .private_ops
                    .append_lifecycle_journal(
                        maos_domain::invariants::i10::LifecycleEvent::PostureShift,
                        spirit_id,
                    )
                    .await
                {
                    return OperatorOutcome::Failed {
                        code: "journal_failed".into(),
                        detail: error,
                    };
                }
                if let Err(error) = maos_kernel_core::security::posture::journal_posture_shift(
                    &self.transparency_log,
                    actor,
                    spirit_id,
                    previous.unwrap_or(maos_kernel_core::security::manifest::Posture::Assistive),
                    new_posture,
                ) {
                    return OperatorOutcome::Failed {
                        code: "approval_log_failed".into(),
                        detail: error.to_string(),
                    };
                }
                OperatorOutcome::Completed(serde_json::json!({
                    "spirit_id": spirit_id,
                    "previous_posture": previous.map(|p| format!("{p:?}")),
                    "posture": format!("{new_posture:?}"),
                    "posture_hash": hex::encode(hash),
                }))
            }
        }
    }

    /// Upgrade over the door (D-16-1-W, Story 19-5): forward only, every FR49
    /// policy. Hot swap and migrator run the kernel orchestrator at the SAME
    /// pid with a faithful successor; cold swap is composed here from the
    /// admission triple at a new pid ([`Self::cold_swap`]). Every target is
    /// pre-checked — shape, identity, forward-only, vetting, ABI triple —
    /// before anything is unloaded or swapped. Attestation/keyring arrive as
    /// command PARAMETERS.
    #[allow(clippy::too_many_arguments)]
    async fn upgrade_command(
        &self,
        spirit_id: &str,
        target_manifest: &str,
        policy: UpgradePolicyRequest,
        attestation: Option<&str>,
        vetter_keyring: Option<&str>,
        from_version: Option<&str>,
        candidates: &[String],
        create_plan: bool,
    ) -> OperatorOutcome {
        let target_path = PathBuf::from(target_manifest);
        let target = match std::fs::read(&target_path) {
            Ok(bytes) => bytes,
            Err(_) => {
                return OperatorOutcome::Invalid {
                    code: "target_manifest_unreadable".into(),
                    // Fixed text: neither the caller's path nor the I/O error is echoed.
                    detail: "the upgrade target manifest could not be read".into(),
                };
            }
        };
        let root = match std::str::from_utf8(&target)
            .map_err(|_| "upgrade target manifest is not UTF-8".to_string())
            .and_then(|text| {
                toml::from_str::<toml::Table>(text)
                    .map_err(|_| "upgrade target manifest is not valid TOML".to_string())
            }) {
            Ok(root) => root,
            Err(detail) => return Self::target_unparseable(detail),
        };
        // D-19-5-10 C — ADR-060: `[cli_wrapper]` is a third manifest shape, not
        // a Spirit form; the spawned-form swap is routed to 20-9.
        if root.contains_key("cli_wrapper") {
            return OperatorOutcome::Conflict {
                code: "cli_wrapper_is_not_a_spirit_form".into(),
                detail: "a `[cli_wrapper]` Worker is spawned per task; a manifest change takes \
                         effect at its next spawn (ADR-060)"
                    .into(),
            };
        }
        let target_identity = match manifest_class_identity(&root) {
            Ok(identity) => identity,
            Err(detail) => return Self::target_unparseable(detail),
        };
        let (target_name, target_version) = target_identity;
        if target_name != spirit_id {
            return OperatorOutcome::Invalid {
                code: "target_manifest_mismatch".into(),
                detail: format!(
                    "upgrade target manifest names a different Spirit than '{spirit_id}'"
                ),
            };
        }
        let Some(pid) = self.scheduler.resolve_pid(spirit_id) else {
            return Self::spirit_not_loaded(spirit_id);
        };
        // D-LRQC-08 A: a quarantined Spirit is not swapped (hot, cold or migrator) until the
        // operator releases it; a swap never lifts the hold.
        let held =
            installed(&self.quarantine).is_some_and(|gate| !gate.holds_for(spirit_id).is_empty());
        if held || self.capability.is_quarantined(pid) {
            return OperatorOutcome::Conflict {
                code: "quarantined_swap_refused".into(),
                detail: format!(
                    "spirit '{spirit_id}' is quarantined; run `maosctl quarantine-release \
                     {spirit_id}` before upgrading it"
                ),
            };
        }
        // Forward-only comparison uses SemVer, including prerelease ordering.
        let target_semver = match semver::Version::parse(&target_version) {
            Ok(version) => version,
            Err(_) => {
                return OperatorOutcome::Invalid {
                    code: "target_version_invalid".into(),
                    detail: "the successor version is not SemVer".into(),
                }
            }
        };
        if let Some(loaded) = self.loaded_version(spirit_id) {
            let loaded_semver = match semver::Version::parse(&loaded) {
                Ok(version) => version,
                Err(error) => {
                    return OperatorOutcome::Failed {
                        code: "loaded_version_invalid".into(),
                        detail: format!("loaded version {loaded:?} is not SemVer: {error}"),
                    }
                }
            };
            if target_semver <= loaded_semver {
                return OperatorOutcome::Conflict {
                    code: "version_not_increasing".into(),
                    detail: format!(
                        "successor version {target_version} does not increase the loaded {loaded}"
                    ),
                };
            }
        }
        #[cfg(feature = "network")]
        let package = match maos_manifest::parse_manifest_trust_tier(&target) {
            Ok(maos_domain::ports::registry::TrustTier::PublicVetted) => {
                match maos_registry::install::installed_upgrade_target(spirit_id, &target_path) {
                    Ok(package) => Some(package),
                    Err(error) => {
                        return OperatorOutcome::Invalid {
                            code: "vetting_precondition_failed".into(),
                            detail: error.to_string(),
                        }
                    }
                }
            }
            Ok(_) => None,
            Err(error) => return Self::target_unparseable(error.to_string()),
        };
        #[cfg(not(feature = "network"))]
        let package: Option<maos_domain::ports::registry::SignedPackage> = None;
        let snapshot = match ManifestSnapshot::new(&target) {
            Ok(snapshot) => snapshot,
            Err(error) => return Self::target_unparseable(error.to_string()),
        };
        let evidence = UpgradeVetting {
            package: package.as_ref(),
            source_manifest: Some(&target_path),
            attestation,
            vetter_keyring,
        };
        if let Err(rejection) = self
            .private_ops
            .enforce_vetted_upgrade_precondition(spirit_id, &snapshot.0, evidence)
            .await
        {
            return OperatorOutcome::Invalid {
                code: "vetting_precondition_failed".into(),
                detail: rejection,
            };
        }
        // D-19-5-09 A — the same helper checks direct AND intermediate targets.
        if let Err(error) = check_upgrade_abi(spirit_id, &target) {
            return error.into_outcome();
        }
        // Plan creation is a plan-only operation. The persisted plan is
        // consumed by a later upgrade command's guard.
        if create_plan {
            let from = from_version
                .map(str::to_owned)
                .or_else(|| self.loaded_version(spirit_id));
            let Some(from) = from else {
                return OperatorOutcome::Invalid {
                    code: "from_version_required".into(),
                    detail: "the loaded manifest declares no [class] version, so a \
                             migration plan needs an explicit from_version"
                        .into(),
                };
            };
            return match self
                .private_ops
                .create_migration_plan(spirit_id, &from, &target_path, candidates)
                .await
            {
                Ok(plan) => OperatorOutcome::Completed(serde_json::json!({
                    "spirit_id": spirit_id,
                    "outcome": "planned",
                    "migration_plan": plan,
                })),
                Err(detail) => OperatorOutcome::Invalid {
                    code: "migration_plan_rejected".into(),
                    detail,
                },
            };
        }
        // D-19-5-08 A — refused typed before any swap (the kernel arm keeps
        // its own `MigratorNotDeclared` as defense in depth).
        if policy == UpgradePolicyRequest::Migrator && !root.contains_key("migrates_from") {
            return OperatorOutcome::Conflict {
                code: "migrator_not_declared".into(),
                detail: "--policy migrator needs a successor that declares [migrates_from]".into(),
            };
        }
        // Deterministic pathname-replacement regression seam; inert in normal boots.
        #[cfg(debug_assertions)]
        if let Some(marker) = std::env::var_os("MAOS_TEST_ONLY_UPGRADE_PRECHECKED") {
            if let Err(error) = upgrade_test_checkpoint(Path::new(&marker)).await {
                return Self::target_unparseable(error);
            }
        }
        // The successor factory reads one process-wide slot, so upgrades of
        // different Spirits must not overlap this stage/use/clear sequence; a
        // cold swap holds it too, so its unload → admit window never
        // interleaves another upgrade.
        let _upgrade_guard = self.upgrade_lock.lock().await;
        let kernel_policy = match policy {
            UpgradePolicyRequest::HotSwap => maos_kernel_core::lifecycle::UpgradePolicy::HotSwap,
            UpgradePolicyRequest::Migrator => maos_kernel_core::lifecycle::UpgradePolicy::Migrator,
            #[cfg(feature = "network")]
            UpgradePolicyRequest::ColdSwap => {
                return self
                    .cold_swap(
                        spirit_id,
                        &snapshot.0,
                        &target_path,
                        &target_version,
                        package.as_ref().map(|package| {
                            <[u8; 32]>::from(<sha2::Sha256 as sha2::Digest>::digest(
                                &package.artifact_bytes,
                            ))
                        }),
                    )
                    .await
            }
            #[cfg(not(feature = "network"))]
            UpgradePolicyRequest::ColdSwap => {
                return OperatorOutcome::Conflict {
                    code: "cold_swap_unavailable".into(),
                    detail: "this binary was built without the `network` feature, so the \
                             admission path a cold swap re-admits through is absent"
                        .into(),
                }
            }
        };
        self.successor_manifest_slot.stage(snapshot.0.clone());
        let guarded = self
            .private_ops
            .upgrade_with_plan_guard(
                spirit_id,
                &snapshot.0,
                &target_path,
                kernel_policy,
                evidence,
            )
            .await;
        self.successor_manifest_slot.take();
        match guarded {
            Err(error) => error.into_outcome(),
            Ok(reports) => OperatorOutcome::Completed(serde_json::json!({
                "spirit_id": spirit_id,
                "policy": kernel_policy.as_str(),
                "reports": reports,
            })),
        }
    }

    /// FR49 cold swap with re-init (Story 19-5, D-19-5-01 A / 02 A): unload
    /// the predecessor, then admit the successor through the SAME `load →
    /// admit → start` triple `maosctl load` uses, at a new pid — its tokens
    /// are revoked by the unload and working memory is not carried. A refused
    /// successor restores the predecessor from the manifest it was admitted
    /// from (`reverted`); a refused restore leaves the Spirit absent
    /// (`cold_swap_failed`, naming both refusals). Never a raw spirits-map
    /// write: the kernel's unadmitted cold-swap arm is deleted.
    /// Recovery preflight refuses `cold_swap_unrestorable` (409) before unload
    /// for incomplete, runtime-desynchronized, or door-unconstructible sources.
    #[cfg(feature = "network")]
    async fn cold_swap(
        &self,
        spirit_id: &str,
        target: &Path,
        target_source: &Path,
        successor_version: &str,
        artifact_pin: Option<[u8; 32]>,
    ) -> OperatorOutcome {
        use maos_domain::invariants::i10::LifecycleEvent;

        let target_origin = target_source.parent().unwrap_or(Path::new("."));
        let started_ns = maos_kernel_core::capability::cap_tokens::monotonic_now_ns();
        let Some(pid) = self.scheduler.resolve_pid(spirit_id) else {
            return Self::spirit_not_loaded(spirit_id);
        };
        // CR-1 — everything that can refuse runs BEFORE the unload.
        let Some(predecessor_manifest) = self.private_ops.admitted_manifest(spirit_id) else {
            return OperatorOutcome::Conflict {
                code: "cold_swap_predecessor_unknown".into(),
                detail: format!(
                    "no admitted manifest is recorded for '{spirit_id}'; cold swap refused \
                     before unload"
                ),
            };
        };
        if self.private_ops.migration_plan_pending(spirit_id) {
            return OperatorOutcome::Conflict {
                code: "cold_swap_plan_pending".into(),
                detail: format!(
                    "a persisted migration plan exists for '{spirit_id}'; plans are \
                     hot-swap/migrator hops, so cold swap is refused before unload"
                ),
            };
        }
        // The in-process constructors build from gated TEXT, but the spawned restore and the
        // registry-sidecar lookup still locate the manifest by path. Materialize the retained
        // bytes, never the old mutable admission pathname.
        let restore_manifest = match ManifestSnapshot::new(predecessor_manifest.as_bytes()) {
            Ok(manifest) => manifest,
            Err(error) => {
                return OperatorOutcome::Failed {
                    code: "cold_swap_restore_unavailable".into(),
                    detail: error.to_string(),
                }
            }
        };
        let predecessor_version = self
            .loaded_version(spirit_id)
            .unwrap_or_else(|| "unknown".into());
        let spawned = crate::admission::is_spawned_form(&predecessor_manifest);
        // A cold swap keeps the form (the successor of a component is a component): the
        // restore must go back through the path the predecessor came in by.
        let target_text = std::fs::read_to_string(target).unwrap_or_default();
        let target_spawned = crate::admission::is_spawned_form(&target_text);
        if target_spawned != spawned {
            let form = |spawned: bool| {
                if spawned {
                    "a component"
                } else {
                    "an in-process Spirit"
                }
            };
            return OperatorOutcome::Conflict {
                code: "swap_form_mismatch".into(),
                detail: format!(
                    "'{spirit_id}' is {} and the target is {}; refused before unload",
                    form(spawned),
                    form(target_spawned)
                ),
            };
        }
        // Story 20-8 (AC8): the coordinator's swap-invariant rule holds for a cold swap
        // too, refused before the unload so a successor cannot sever the chain.
        if let Some(invariant) =
            crate::admission::dropped_swap_invariant(&predecessor_manifest, &target_text)
        {
            return OperatorOutcome::Conflict {
                code: "swap_invariant_dropped".into(),
                detail: format!(
                    "the successor does not declare swap invariant {invariant}, which '{spirit_id}' \
                     declared; refused before unload"
                ),
            };
        }
        if self.private_ops.widens_promotion(spirit_id, &target_text) {
            return Self::conflict(
                "swap_promotion_widened",
                format!(
                    "the successor's intent_promotion_set is absent or wider than the one \
                     '{spirit_id}' holds; refused before unload"
                ),
            );
        }
        // Story 21-7: a swap keeps or narrows consent; it never widens it or drops it.
        if let Some(change) = crate::admission::widened_consent(&predecessor_manifest, &target_text)
        {
            return OperatorOutcome::Conflict {
                code: "swap_consent_widened".into(),
                detail: format!("the successor {change} of '{spirit_id}'; refused before unload"),
            };
        }
        let restore_origin = spawned
            .then(|| self.private_ops.spawned_origin(spirit_id))
            .flatten();
        let restorable = match (spawned, restore_origin.as_deref()) {
            (true, Some(origin)) => self.private_ops.prepare_spawned_restore(
                &restore_manifest.0,
                &predecessor_manifest,
                origin,
            ),
            (true, None) => Err(crate::admission::AdmissionRefusal::ClassBuild {
                detail: "the live component session records no launch directory".into(),
            }),
            (false, _) => self
                .private_ops
                .prepare_spirit(&restore_manifest.0, &predecessor_manifest)
                .map(|(gated, _)| gated),
        }
        .map_err(|error| format!("{}: {error}", error.code()))
        .and_then(|gated| {
            if gated.spirit_id == spirit_id && gated.class_section.version == predecessor_version {
                Ok(())
            } else {
                Err("retained manifest identity/version differs from live SCB".into())
            }
        });
        if let Err(detail) = restorable {
            return Self::unrestorable(detail);
        }
        // Spawned: take custody of both components now, before the unload. The predecessor is
        // reacquired against the digest of the bytes it actually launched with, so a restore
        // is that exact source even if its pathname is replaced or removed meanwhile; the
        // target is held from here through its launch, not reopened after the unload.
        let (mut restore_held, mut target_held) = (None, None);
        if let Some(origin) = restore_origin.as_deref() {
            // The predecessor is restored only from the exact bytes it launched with.
            let Some(restore_pin) = self.private_ops.spawned_artifact_sha256(spirit_id) else {
                return Self::unrestorable("the live component session records no launch digest");
            };
            restore_held = match self.private_ops.acquire_spawned_restore(
                &restore_manifest.0,
                &predecessor_manifest,
                origin,
                restore_pin,
                self.private_ops.spawned_publisher(spirit_id),
            ) {
                Ok(held) => Some(held),
                Err(error) => return Self::unrestorable(format!("{}: {error}", error.code())),
            };
            // The target is acquired from its own original source: a signed package there is
            // verified and its component handed off held, never a verify-then-reopen.
            target_held = match self.private_ops.acquire_spawned_artifact(
                target,
                &target_text,
                target_origin,
                Some(target_source),
                artifact_pin,
            ) {
                Ok(held) => Some(held),
                Err(error) => {
                    let code = match error.code() {
                        code @ "wasm_transport_unsupported" => code,
                        _ => "cold_swap_target_artifact_refused",
                    };
                    return Self::conflict(
                        code,
                        format!("{}: {error}; refused before unload", error.code()),
                    );
                }
            };
        }
        // A spawned predecessor's session ends with its unload; the root stays up across the
        // swap so the successor's session, started below, has a root to run under.
        let _hold = spawned
            .then(|| self.private_ops.hold_hosted_sessions())
            .flatten();
        let unloaded = self.scheduler.unload(pid).await;
        let foreign_gone = self.stop_worker_after_unload(pid).await;
        if let Err(error) = unloaded {
            return OperatorOutcome::Failed {
                code: "unload_failed".into(),
                detail: error.to_string(),
            };
        }
        self.private_ops.forget_promotion_set(spirit_id, pid);
        if !foreign_gone {
            return Self::foreign_unconfirmed(spirit_id);
        }
        let target_origin = spawned.then_some(target_origin);
        let (outcome, journal, result) = match self
            .admit_and_start(
                spirit_id,
                target,
                target_origin.map(|o| (o, target_held.take())),
            )
            .await
        {
            Ok(new_pid) => ("completed", Some(LifecycleEvent::Upgrade), Ok(new_pid)),
            Err(refused) => match self
                .admit_and_start(
                    spirit_id,
                    &restore_manifest.0,
                    restore_origin.as_deref().map(|o| (o, restore_held.take())),
                )
                .await
            {
                Ok(restored) => (
                    "reverted",
                    None,
                    Err(OperatorOutcome::Conflict {
                        code: "cold_swap_reverted".into(),
                        detail: format!(
                            "successor refused: {refused}; predecessor {predecessor_version} \
                             restored at pid {restored}"
                        ),
                    }),
                ),
                Err(restore) => (
                    "failed",
                    Some(LifecycleEvent::Unload),
                    Err(OperatorOutcome::Failed {
                        code: "cold_swap_failed".into(),
                        detail: format!(
                            "successor refused: {refused}; restore refused: {restore}; spirit \
                             '{spirit_id}' is not loaded"
                        ),
                    }),
                ),
            },
        };
        // The row the kernel orchestrator writes for hot swap, same shape.
        let payload = serde_json::json!({
            "spirit_id": spirit_id,
            "predecessor_version": predecessor_version,
            "successor_version": successor_version,
            "policy": "cold-swap",
            "outcome": outcome,
            "latency_ns": maos_kernel_core::capability::cap_tokens::monotonic_now_ns()
                .saturating_sub(started_ns),
            "halt_receipts_produced": 0,
        });
        let _ = self.transparency_log.insert_frame_event(
            maos_kernel_core::iac::transparency_log::FrameKind::CapabilityInvocation,
            pid,
            None,
            "spirit.upgrade",
            payload.to_string().as_bytes(),
            maos_domain::invariants::i3::FrameOrigin::Kernel,
        );
        if let Some(event) = journal {
            if let Err(error) = self
                .private_ops
                .append_lifecycle_journal(event, spirit_id)
                .await
            {
                eprintln!(
                    "maos: WARNING — cold swap of '{spirit_id}' {outcome} but lifecycle journal \
                     failed: {error}"
                );
            }
        }
        match result {
            Ok(new_pid) => OperatorOutcome::Completed(serde_json::json!({
                "spirit_id": spirit_id,
                "policy": "cold-swap",
                "outcome": outcome,
                "pid": new_pid,
                "predecessor_pid": pid,
                "reports": [payload],
            })),
            Err(refusal) => refusal,
        }
    }

    /// The cold swap's half of `maosctl load` + `maosctl start`: the admission
    /// triple leaves `Loaded`, so the Spirit is started explicitly. A start
    /// failure is a refusal like any other, unwound by `unload` (as the
    /// triple's own rollback does) so the restore can re-admit the id.
    #[cfg(feature = "network")]
    async fn admit_and_start(
        &self,
        spirit_id: &str,
        manifest: &Path,
        component: Option<(&Path, Option<HeldLaunch>)>,
    ) -> Result<u32, String> {
        // Story 20-9 (D-12 A) — a component is admitted, and started, through the spawned
        // admission path (its session is the Spirit's start), relative to its own directory,
        // from the file the preflight acquired.
        let component_origin = component.as_ref().map(|(origin, _)| *origin);
        let admitted = match component {
            Some((origin, Some(held))) => {
                self.private_ops.load_spawned(manifest, origin, held).await
            }
            Some((_, None)) => {
                return Err("held_component_missing: no acquired component for this launch".into())
            }
            None => self.private_ops.load_spirit(manifest, None).await,
        }
        .map_err(|refusal| format!("{}: {refusal}", refusal.code()))?;
        if admitted.spirit_id != spirit_id {
            let unwound = self.scheduler.unload(admitted.pid).await;
            if unwound.is_ok() {
                self.private_ops
                    .forget_promotion_set(&admitted.spirit_id, admitted.pid);
            }
            return Err(format!(
                "target_manifest_mismatch: admitted {}; unwind: {unwound:?}",
                admitted.spirit_id
            ));
        }
        if component_origin.is_some() {
            // `admit_spawned` started it: the session is the start.
            return Ok(admitted.pid);
        }
        if let Err(error) = self.scheduler.start(admitted.pid).await {
            let unwound = self.scheduler.unload(admitted.pid).await;
            if unwound.is_ok() {
                self.private_ops
                    .forget_promotion_set(&admitted.spirit_id, admitted.pid);
            }
            return Err(match unwound {
                Ok(_) => format!("start_failed: {error}"),
                Err(unwind) => format!("start_failed: {error}; unwind unload failed: {unwind}"),
            });
        }
        Ok(admitted.pid)
    }

    /// Precheck the LOADED SCB through the daemon's real coordinator. Writes
    /// NO `lifecycle.load`/`lifecycle.admit` row — the HEAD arm loaded a
    /// placeholder Spirit into a fresh scheduler, appending phantom rows to
    /// the SHARED TL.
    async fn precheck_command(
        &self,
        spirit_id: &str,
        target_manifest: Option<&str>,
    ) -> OperatorOutcome {
        let Some(_pid) = self.scheduler.resolve_pid(spirit_id) else {
            return Self::spirit_not_loaded(spirit_id);
        };
        let Some(target_manifest) = target_manifest else {
            return OperatorOutcome::Invalid {
                code: "target_manifest_required".into(),
                detail: "hot-swap precheck needs a candidate successor manifest".into(),
            };
        };
        let target_path = PathBuf::from(target_manifest);
        if let Err(rejection) = self
            .private_ops
            .enforce_vetted_upgrade_precondition(spirit_id, &target_path, UpgradeVetting::default())
            .await
        {
            // The one-shot printed the verdict and exited 2; over the door the
            // verdict is the 200 body and the client maps the terminal code.
            return OperatorOutcome::Completed(serde_json::json!({
                "spirit_id": spirit_id,
                "target_manifest": target_manifest,
                "verdict": { "verdict": "VettingPreconditionFailed", "cause": rejection },
                "safe": false,
                "terminal_code": 2,
            }));
        }
        let from_version = self
            .loaded_version(spirit_id)
            .unwrap_or_else(|| "0.0.0".into());
        // The kernel's own parser takes the successor first: a malformed section is
        // `precheck_failed`, never read below as "declares nothing".
        let verdict =
            match self
                .hot_swap_coordinator
                .precheck(spirit_id, target_manifest, &from_version)
            {
                Ok(verdict) => verdict,
                Err(error) => {
                    return OperatorOutcome::Invalid {
                        code: "precheck_failed".into(),
                        detail: error.to_string(),
                    }
                }
            };
        // The real swap refuses a successor that drops a swap invariant the LIVE SCB
        // declares (`swap_invariant_dropped`); the dry run reads that same declaration, not
        // retained text (an installed component records none; a revert leaves it stale).
        #[cfg(feature = "network")]
        {
            let scbs = self.scheduler.scbs();
            let live = scbs
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .values()
                .find(|scb| scb.spirit_id == spirit_id)
                .and_then(|scb| scb.runtime_snapshot().manifest.swap_invariants)
                .map(|section| section.preserve)
                .unwrap_or_default();
            let successor = std::fs::read_to_string(&target_path).unwrap_or_default();
            if let Some(invariant) =
                crate::admission::first_unkept_swap_invariant(&live, &successor)
            {
                return OperatorOutcome::Completed(serde_json::json!({
                    "spirit_id": spirit_id,
                    "target_manifest": target_manifest,
                    "verdict": { "verdict": "SwapInvariantDropped", "cause": invariant },
                    "safe": false,
                    "terminal_code": 2,
                }));
            }
        }
        let safe = matches!(
            verdict.verdict,
            maos_domain::hot_swap::PrecheckOutcome::SafeDrained
                | maos_domain::hot_swap::PrecheckOutcome::SafeMigrated
        );
        OperatorOutcome::Completed(serde_json::json!({
            "spirit_id": spirit_id,
            "target_manifest": target_manifest,
            "verdict": verdict,
            "safe": safe,
            "terminal_code": if safe { 0 } else { 2 },
        }))
    }

    /// Uninstall over the door (D-16-1-L): unload the SCB FIRST (revoking
    /// live tokens, draining halts, planned-unload receipts), then the real
    /// erasure cascade. The 0/3/4/5 terminal contract is preserved in the
    /// body's `terminal_code`.
    async fn uninstall_command(&self, spirit_id: &str) -> OperatorOutcome {
        let Some(pid) = self.scheduler.resolve_pid(spirit_id) else {
            return Self::spirit_not_loaded(spirit_id);
        };
        let schedule_ids = self
            .scheduler
            .scbs()
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&pid)
            .map(|scb| {
                scb.runtime_snapshot()
                    .manifest
                    .schedules
                    .entries
                    .iter()
                    .map(|entry| entry.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        let halts_before = self
            .halt_registry
            .drain_for_spirit_dry_run(pid)
            .into_iter()
            .filter(|(_, state)| matches!(state, maos_domain::halt::HaltState::PendingResolution))
            .map(|(id, _)| id.as_str().to_owned())
            .collect();
        let transitioned = self.scheduler.unload(pid).await;
        let foreign_gone = self.stop_worker_after_unload(pid).await;
        if let Err(error) = transitioned {
            return OperatorOutcome::Failed {
                code: "unload_failed".into(),
                detail: error.to_string(),
            };
        }
        self.private_ops.forget_promotion_set(spirit_id, pid);
        if !foreign_gone {
            return Self::foreign_unconfirmed(spirit_id);
        }
        let halts_after = self
            .halt_registry
            .halt_metadata_for_spirit(pid, 0)
            .into_iter()
            .map(|(id, _)| id.as_str().to_owned())
            .collect();
        let outcome = self
            .private_ops
            .run_uninstall_cascade(
                spirit_id,
                DoorUninstall {
                    pid,
                    schedule_ids,
                    halts_before,
                    halts_after,
                    ..Default::default()
                },
            )
            .await;
        OperatorOutcome::Completed(outcome.body)
    }

    /// Halt resolution through the daemon's real `HaltRegistry` +
    /// `KernelHaltResolver` + `HaltFlow::submit_resolution`. The HEAD arm's
    /// fabricated pending halt — tag `"test"`, value `0.5`, policy
    /// `"test-policy"`, seeded so the arm could resolve it — is DELETED, not
    /// moved: a halt id that is not pending is a typed 404 and NO resolution
    /// row (`submit_resolution` is fail-closed: resolver before journal).
    async fn resolve_halt_command(
        &self,
        spirit_id: &str,
        halt_id: &str,
        resolution: &str,
        rationale: Option<&str>,
        ctx: &CommandCtx,
    ) -> OperatorOutcome {
        use maos_director_surface::halt_ui::{HaltFlow, HaltUiError};
        use maos_domain::halt::ResolveError;
        use maos_kernel_core::halt::KernelHaltResolver;

        let Some(_pid) = self.scheduler.resolve_pid(spirit_id) else {
            return Self::spirit_not_loaded(spirit_id);
        };
        let Ok(halt_id) = maos_domain::halt::HaltId::new(halt_id.to_string()) else {
            return OperatorOutcome::Invalid {
                code: "invalid_halt_id".into(),
                detail: "the halt id is not valid".into(),
            };
        };
        if let Some(pending) = self.halt_registry.lookup_pending_metadata(&halt_id) {
            if pending.spirit_id != spirit_id {
                return OperatorOutcome::Conflict {
                    code: "halt_spirit_mismatch".into(),
                    detail: format!(
                        "halt '{}' belongs to spirit '{}', not '{}'",
                        halt_id.as_str(),
                        pending.spirit_id,
                        spirit_id
                    ),
                };
            }
        }
        let parsed = match resolution {
            "provided_context" => {
                let Some(text) = rationale else {
                    return OperatorOutcome::Invalid {
                        code: "rationale_required".into(),
                        detail: "provided_context requires a rationale carrying the context text"
                            .into(),
                    };
                };
                maos_domain::halt::Resolution::provided_context(text)
            }
            "accepted_halt" => Ok(maos_domain::halt::Resolution::AcceptedHalt),
            "authorized_override" => {
                let Some(policy_ref) = rationale else {
                    return OperatorOutcome::Invalid {
                        code: "rationale_required".into(),
                        detail:
                            "authorized_override requires a rationale naming the operator policy"
                                .into(),
                    };
                };
                maos_domain::halt::Resolution::authorized_override(policy_ref)
            }
            // Fixed text: the decoded request value is never echoed.
            _ => {
                return OperatorOutcome::Invalid {
                    code: "unknown_resolution".into(),
                    detail: "unknown halt resolution — expected \
                             provided_context|accepted_halt|authorized_override"
                        .into(),
                }
            }
        };
        let resolution = match parsed {
            Ok(value) => value,
            Err(error) => {
                return OperatorOutcome::Invalid {
                    code: "invalid_resolution".into(),
                    detail: error.to_string(),
                }
            }
        };

        let kernel_resolver = Arc::new(KernelHaltResolver::new(
            Arc::clone(&self.halt_registry),
            Arc::clone(&self.transparency_log),
            Arc::clone(&self.output_markers),
            Arc::clone(&self.mailbox),
            self.boot_nonce,
            Arc::clone(&self.memory),
            Arc::clone(&self.orchestrator),
        ));
        let rollback_metadata = self.halt_registry.lookup_pending_metadata(&halt_id);
        let halt_flow = HaltFlow::new(
            Arc::clone(&kernel_resolver),
            Arc::clone(&self.notification_dispatcher),
            Arc::clone(&self.transparency_log) as Arc<dyn maos_domain::halt::HaltJournal>,
        );
        // The resolution row names the authenticated actor and this command's operation id, never
        // the literal `director`: the resume gate reads that row as the decision's evidence.
        let resolution_result = halt_flow.submit_resolution_attributed(
            halt_id.clone(),
            resolution.clone(),
            spirit_id,
            &ctx.actor,
            &ctx.operation_id,
        );
        if matches!(&resolution_result, Err(HaltUiError::Audit(_))) {
            self.halt_registry
                .rollback_resolution(&halt_id, rollback_metadata);
        }
        match resolution_result {
            Err(HaltUiError::Resolver(ResolveError::UnknownHalt(_))) => {
                Self::not_found("halt_not_pending", "no pending halt has that id".into())
            }
            Err(HaltUiError::Resolver(ResolveError::AlreadyResolved(_))) => {
                OperatorOutcome::Conflict {
                    code: "halt_already_resolved".into(),
                    detail: "that halt is already resolved".into(),
                }
            }
            Err(HaltUiError::Resolver(ResolveError::InvalidResolution(error))) => {
                OperatorOutcome::Invalid {
                    code: "invalid_resolution".into(),
                    detail: error.to_string(),
                }
            }
            Err(HaltUiError::InvalidResolution(error)) => OperatorOutcome::Invalid {
                code: "invalid_resolution".into(),
                detail: error.to_string(),
            },
            Err(HaltUiError::Resolver(ResolveError::Internal(error))) => OperatorOutcome::Failed {
                code: "halt_resolution_internal".into(),
                detail: error,
            },
            Err(error) => OperatorOutcome::Failed {
                code: "halt_resolution_failed".into(),
                detail: error.to_string(),
            },
            Ok(()) => {
                self.annotate_halted_tasks(halt_id.as_str(), &resolution);
                OperatorOutcome::Completed(serde_json::json!({
                    "spirit_id": spirit_id,
                    "halt_id": halt_id.as_str(),
                    "resolution": resolution.kind_label(),
                }))
            }
        }
    }

    /// Story 43.6 — annotate the tasks the resolved halt ended. The decision row is already durable; a failure here
    /// only leaves the annotation missing and never changes the answer of `halt.resolve`.
    fn annotate_halted_tasks(&self, halt_id: &str, resolution: &maos_domain::halt::Resolution) {
        use maos_domain::halt::Resolution;
        let Some(tasks) = installed(&self.directed_tasks) else {
            return;
        };
        let code = match resolution {
            Resolution::ProvidedContext { .. } => "resumed",
            Resolution::AcceptedHalt => "terminated",
            Resolution::AuthorizedOverride { .. } => "overridden",
        };
        if let Err(error) = tasks.record_halt_resolution(halt_id, code) {
            eprintln!("maos: the resolution of a halted task was not recorded ({error})");
        }
    }

    /// Enqueue onto the daemon's REAL per-Spirit Orchestrator buffer — the
    /// same registry the scheduler's resume arm recalls from, so status
    /// reports real occupancy and not a fresh `0/32`. Log before act
    /// (I2/FR42): the row carrying the text lands BEFORE the instruction can
    /// reach a safe point, so a failed row enqueues nothing; a refused
    /// enqueue after it writes a `queue-refused` row naming the id.
    async fn orchestrator_enqueue_command(
        &self,
        spirit_id: &str,
        text: &str,
        actor: &str,
    ) -> OperatorOutcome {
        use maos_spirit_abi::identity::SpiritId;

        let Some(_pid) = self.scheduler.resolve_pid(spirit_id) else {
            return Self::spirit_not_loaded(spirit_id);
        };
        static INSTRUCTION_COUNTER: std::sync::atomic::AtomicU64 =
            std::sync::atomic::AtomicU64::new(1);
        let id = maos_domain::orchestrator::OrchestratorInstructionId(
            INSTRUCTION_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        );
        let instruction = match maos_domain::orchestrator::OrchestratorInstruction::new(
            id,
            text,
            maos_kernel_core::capability::cap_tokens::monotonic_now_ns(),
        ) {
            Ok(value) => value,
            Err(error) => {
                return OperatorOutcome::Invalid {
                    code: "invalid_instruction".into(),
                    detail: error.to_string(),
                }
            }
        };
        if let Err(error) = maos_orchestrator_buffer::journal_orchestrator_queue(
            &self.transparency_log,
            actor,
            spirit_id,
            &instruction,
        ) {
            return OperatorOutcome::Failed {
                code: "approval_log_failed".into(),
                detail: format!("{error}; nothing was enqueued"),
            };
        }
        let buffer = self
            .orchestrator_registry
            .get_or_create(&SpiritId::from(spirit_id));
        let id = instruction.id.0;
        if let Err(error) = buffer.enqueue(instruction) {
            let reasoning = format!("id={id}: {error}");
            if let Err(outcome) = self.approval_row(
                actor,
                spirit_id,
                "orchestrator.queue",
                "queue-refused",
                reasoning,
            ) {
                eprintln!("maos: orchestrator queue '{spirit_id}' id={id}: {outcome:?}");
            }
            return OperatorOutcome::Conflict {
                code: "orchestrator_buffer_full".into(),
                detail: error.to_string(),
            };
        }
        OperatorOutcome::Completed(serde_json::json!({
            "spirit_id": spirit_id,
            "instruction_id": id,
            "pending": buffer.pending_count(),
            "capacity": buffer.capacity(),
        }))
    }

    /// Story 19-2 (AC3, D-19-2-05/06 A, FR51(c)) — recall EVERY pending
    /// instruction. Log before act: the intent row precedes the drain, then
    /// one row per recalled instruction. A failed per-instruction row is a
    /// 500 naming the recalled set; nothing is re-enqueued.
    async fn orchestrator_recall_command(&self, spirit_id: &str, actor: &str) -> OperatorOutcome {
        use maos_spirit_abi::identity::SpiritId;

        if self.scheduler.resolve_pid(spirit_id).is_none() {
            return Self::spirit_not_loaded(spirit_id);
        }
        let buffer = self
            .orchestrator_registry
            .get_or_create(&SpiritId::from(spirit_id));
        let pending = format!("pending={}", buffer.pending_count());
        let row = |intent: &str, reasoning: String| {
            self.approval_row(actor, spirit_id, "orchestrator.recall", intent, reasoning)
        };
        if let Err(outcome) = row("recall-requested", pending) {
            return outcome;
        }
        let (mut recalled, mut failed) = (Vec::new(), false);
        for instruction in buffer.recall_all_pending() {
            let (id, text) = (instruction.id.0, instruction.goal);
            if let Err(outcome) = row("recall", format!("id={id}: {text}")) {
                eprintln!("maos: orchestrator recall '{spirit_id}' id={id}: {outcome:?}");
                failed = true;
            }
            recalled.push(serde_json::json!({ "instruction_id": id, "text": text }));
        }
        let body = serde_json::json!({
            "spirit_id": spirit_id,
            "recalled": recalled,
            "pending": buffer.pending_count(),
        });
        if failed {
            return OperatorOutcome::Failed {
                code: "approval_log_failed".into(),
                detail: format!("recalled (not re-enqueued), a recall row failed: {body}"),
            };
        }
        OperatorOutcome::Completed(body)
    }

    /// Story 19-2 (AC4, D-19-2-07/08 A, CR-1) — a director's option pick
    /// reaches the running Butler. A non-Butler is 404 `butler_not_found` and
    /// no boot principal is 409, both before anything is written; the intent
    /// row precedes the call; the root runs the pick off the runtime on the
    /// live Butler (id + pid checked) with its own MCP port.
    async fn option_pick_command(
        &self,
        spirit_id: &str,
        pick: usize,
        work_mode: &str,
        actor: &str,
    ) -> OperatorOutcome {
        let Some(pid) = self.scheduler.resolve_pid(spirit_id) else {
            return Self::spirit_not_loaded(spirit_id);
        };
        if !self.private_ops.is_live_butler(pid) {
            return Self::not_found(
                "butler_not_found",
                format!("'{spirit_id}' is not a running Butler; nothing was recorded"),
            );
        }
        let Some(principal) = self.private_ops.butler_principal() else {
            return OperatorOutcome::Conflict {
                code: "principal_unbound".into(),
                detail: "this daemon was booted with no Butler principal \
                         (MAOS_BUTLER_PRINCIPAL); nothing was recorded"
                    .into(),
            };
        };
        let reasoning = format!("pick={pick} work_mode={work_mode} principal={principal}");
        if let Err(outcome) =
            self.approval_row(actor, spirit_id, "butler.pick", "pick-requested", reasoning)
        {
            return outcome;
        }
        self.private_ops
            .option_pick(spirit_id, pid, pick, work_mode)
            .await
    }

    /// Token revocation through the canonical adapter path. D-16-1-V: an
    /// already-revoked token with `RevokeReason::Operator` is
    /// `Err(CapError::Revoked)` with NO second audit event — mapped to
    /// `Conflict{code:"revoked"}`.
    async fn revoke_token_command(&self, token_id: &str, actor: &str) -> OperatorOutcome {
        use maos_domain::ports::CapabilityRegistryPort;

        let token_bytes = match parse_token_id_hex(token_id) {
            Ok(bytes) => bytes,
            Err(_) => {
                return OperatorOutcome::Invalid {
                    code: "invalid_token_id".into(),
                    detail: "token_id must be 32 lowercase hexadecimal characters".into(),
                }
            }
        };
        match self
            .capability
            .revoke(maos_domain::invariants::i1::TokenId(token_bytes))
        {
            Err(maos_domain::ports::capability::CapError::UnknownToken) => Self::not_found(
                "unknown_token",
                format!("token {token_id} was never issued in this daemon"),
            ),
            Err(maos_domain::ports::capability::CapError::Revoked) => OperatorOutcome::Conflict {
                code: "revoked".into(),
                detail: format!("token {token_id} is already revoked"),
            },
            Err(error) => OperatorOutcome::Failed {
                code: "revoke_failed".into(),
                detail: error.to_string(),
            },
            Ok(()) => {
                let journaled = maos_orchestrator_buffer::journal_token_revocation(
                    &self.transparency_log,
                    actor,
                    token_id,
                    None,
                );
                // Story 19-2 (AC8 leg 3, D-19-2-16 A) — a Worker spawned under
                // this grant is stopped (bounded by the root) even when the row
                // failed: a revoked grant must not keep acting.
                let worker_stopped = match installed(&self.worker_revoke_stop) {
                    Some(stop) => {
                        let token = maos_domain::invariants::i1::TokenId(token_bytes);
                        tokio::task::spawn_blocking(move || stop(token))
                            .await
                            .unwrap_or_else(|error| {
                                eprintln!("maos: revoke-token Worker stop: {error}");
                                None
                            })
                    }
                    None => None,
                };
                if let Err(error) = journaled {
                    return OperatorOutcome::Failed {
                        code: "approval_log_failed".into(),
                        detail: format!("{error} (worker_stopped: {worker_stopped:?})"),
                    };
                }
                OperatorOutcome::Completed(serde_json::json!({
                    "token_id": token_id,
                    "revoked": true,
                    "worker_stopped": worker_stopped,
                }))
            }
        }
    }

    /// CRL import (D-16-1-X): the BYTES arrive in the command; the trust
    /// anchor was cloned at boot, never re-read from the environment.
    async fn import_revocations_command(&self, crl: &[u8]) -> OperatorOutcome {
        // A daemon booted without `MAOS_CRL_TRUST_ANCHOR_PUB_HEX` has no way
        // to tell a signed CRL from an attacker's. Refusing typed is the only
        // honest answer: verifying against an empty anchor would accept
        // anything, and accepting unverified revocations would let one POST
        // unload every Spirit on the host.
        let Some(anchor) = self.crl_trust_anchor.as_deref() else {
            return OperatorOutcome::Conflict {
                code: "crl_trust_anchor_unconfigured".into(),
                detail: "this daemon booted without MAOS_CRL_TRUST_ANCHOR_PUB_HEX, so it \
                         cannot verify a CRL signature"
                    .into(),
            };
        };
        let crl = match maos_kernel_core::revocation::parser::parse_signed_crl(
            crl,
            anchor,
            &*self.crypto_provider,
        ) {
            Ok(value) => value,
            Err(error) => {
                return OperatorOutcome::Invalid {
                    code: "crl_rejected".into(),
                    detail: format!("CRL parse/verify failed: {error}"),
                }
            }
        };
        let crl_id = crl.id;
        match self.revocation_applier.apply_crl(crl).await {
            Err(maos_domain::revocation::RevocationError::AlreadyApplied { .. }) => {
                OperatorOutcome::Conflict {
                    code: "crl_already_applied".into(),
                    detail: format!("CRL {} is already applied", hex::encode(crl_id.0)),
                }
            }
            Err(error) => OperatorOutcome::Failed {
                code: "crl_apply_failed".into(),
                detail: error.to_string(),
            },
            Ok(report) => {
                if let Ok(mut reports) = self.crl_reports.lock() {
                    reports.insert(crl_id.0, (report.matched_count, report.revoked_count));
                }
                OperatorOutcome::Completed(serde_json::json!({
                    "crl_id": hex::encode(crl_id.0),
                    "matched_count": report.matched_count,
                    "revoked_count": report.revoked_count,
                    "halt_receipts_produced": report.halt_receipts_produced,
                    "tokens_revoked_total": report.tokens_revoked_total,
                }))
            }
        }
    }

    /// The key an erasure completion row is found by. HMAC-SHA-256 under the secret in the live
    /// database (story 36.6-B, operator ruling 2026-12-25); `None` when the secret cannot be
    /// read or created, in which case the forget still runs and simply has no replay key.
    fn forget_replay_key(&self, principal: &str, reason: Option<&str>) -> Option<String> {
        self.transparency_log
            .forget_replay_key(principal, reason)
            .ok()
    }

    /// The key written before the HMAC form: an unsalted SHA-256. Read only, so that a forget
    /// completed by an older Host still replays.
    fn forget_replay_key_legacy(principal: &str, reason: Option<&str>) -> String {
        use sha2::{Digest as _, Sha256};
        let mut key = Sha256::new();
        key.update(b"maos.operator.forget.v1");
        key.update((principal.len() as u64).to_le_bytes());
        key.update(principal.as_bytes());
        key.update([u8::from(reason.is_some())]);
        if let Some(reason) = reason {
            key.update(reason.as_bytes());
        }
        format!("operator.forget.replay:{:x}", key.finalize())
    }

    /// A historical completed report, not a new erasure certification.
    /// The indexed lookup and finite tail check stay inside the route budget.
    fn completed_forget(
        &self,
        principal: &str,
        reason: Option<&str>,
    ) -> Result<Option<serde_json::Value>, String> {
        use maos_kernel_core::iac::transparency_log::{FrameFilter, FrameKind};
        let log = &self.transparency_log;
        // Both forms are read: the HMAC form first, then the one an older Host wrote.
        let mut found = None;
        for key in [
            self.forget_replay_key(principal, reason),
            Some(Self::forget_replay_key_legacy(principal, reason)),
        ]
        .into_iter()
        .flatten()
        {
            found = log
                .query_frames(FrameFilter {
                    correlation_id: Some(key),
                    descending: true,
                    limit: Some(1),
                    ..Default::default()
                })
                .map_err(|error| error.to_string())?
                .pop();
            if found.is_some() {
                break;
            }
        }
        let Some(row) = found else {
            return Ok(None);
        };
        #[derive(serde::Deserialize)]
        struct CompletedReport {
            operation_id: String,
            outcome: String,
            completed_report: Vec<u8>,
        }
        let saved: CompletedReport = serde_json::from_slice(&row.payload_redacted)
            .map_err(|error| format!("invalid durable forget report: {error}"))?;
        let mut report: serde_json::Value = serde_json::from_slice(&saved.completed_report)
            .map_err(|error| format!("invalid completed forget snapshot: {error}"))?;
        restore_forget_identity(&mut report, principal);
        if row.origin != maos_domain::invariants::i3::FrameOrigin::Kernel
            || row.kind != FrameKind::TelemetryEvent
            || row.intent != format!("operator.forget.{}:completed", saved.operation_id)
            || saved.outcome != "completed"
            || report["operation_id"] != saved.operation_id
            || report["outcome"] != "erased"
            || report["terminal_code"] != 0
            || report["frame_sweep_status"] != "complete"
        {
            return Err("durable forget report is not a completed kernel receipt".into());
        }
        let mut marker_id = [0_u8; 16];
        let frame = report["frame_sweep_completion"]["frame_id"]
            .as_str()
            .ok_or("completed forget has no frame marker")?;
        hex::decode_to_slice(frame, &mut marker_id)
            .map_err(|error| format!("invalid completed forget marker: {error}"))?;
        let through = report["frame_sweep_completion"]["through_rowid"]
            .as_u64()
            .and_then(|rowid| i64::try_from(rowid).ok())
            .ok_or("completed forget has no valid high-water")?;
        let certified = log
            .query_frame_by_id(marker_id)
            .map_err(|error| error.to_string())?
            .ok_or("completed forget marker is missing")?;
        let boundary: serde_json::Value = serde_json::from_slice(&certified.payload_redacted)
            .map_err(|error| format!("invalid forget completion boundary: {error}"))?;
        if certified.origin != maos_domain::invariants::i3::FrameOrigin::Kernel
            || certified.kind != FrameKind::Decision
            || certified.intent != "principal.uninstall.frame_sweep_complete"
            || certified.insertion_id <= through
            || row.insertion_id <= certified.insertion_id
            || boundary["through_rowid"] != through
            || boundary["completion_boundary"] != "durable_transactional_marker"
        {
            return Err("durable forget report does not match its certified marker".into());
        }
        // A later open intent (a forget interrupted after this report) must be recovered.
        if log
            .is_under_legal_hold(principal)
            .map_err(|error| error.to_string())?
            || !log
                .outstanding_forget_intents(Some(principal))
                .map_err(|error| error.to_string())?
                .is_empty()
        {
            return Ok(None);
        }
        let tail = log
            .query_frames(FrameFilter {
                cursor_insertion_id: Some(through),
                order_by_insertion: true,
                limit: Some(4096),
                ..Default::default()
            })
            .map_err(|error| error.to_string())?;
        if tail.len() == 4096
            || tail.iter().any(|frame| {
                // These are retained control receipts, not application bodies.
                let retained = frame.origin == maos_domain::invariants::i3::FrameOrigin::Kernel
                    && (frame.intent.starts_with("operator.forget.")
                        || frame.intent.starts_with("principal.uninstall.")
                        || matches!(
                            frame.intent.as_str(),
                            "principal.forget"
                                | "principal.forget.held"
                                | "principal.forget.intent"
                                | "distillate.redacted"
                        ));
                !retained
                    && (frame.kind == FrameKind::Distillate
                        || maos_kernel_core::iac::TransparencyLogAdapter::subject_in_frame(
                            frame.kind as i64,
                            &frame.payload_redacted,
                            principal,
                        ))
            })
        {
            return Ok(None);
        }
        report["replayed"] = serde_json::json!(true);
        Ok(Some(report))
    }

    /// The offline-forget cascade, reached over the door while the daemon
    /// holds the stores: the in-memory private values and live tokens the
    /// one-shot child could not see are the reason this route exists.
    async fn forget_command(&self, principal: &str, reason: Option<&str>) -> OperatorOutcome {
        if principal.trim().is_empty() {
            return OperatorOutcome::Invalid {
                code: "invalid_principal".into(),
                detail: "principal must not be empty".into(),
            };
        }
        let fail = |detail: String| OperatorOutcome::Failed {
            code: "forget_failed".into(),
            detail,
        };
        match tokio::task::block_in_place(|| self.completed_forget(principal, reason)) {
            // The memory side is done; tasks submitted since are erased by the same request.
            Ok(Some(mut report)) => {
                self.erase_tasks_of(principal, &mut report);
                return OperatorOutcome::Completed(report);
            }
            Ok(None) => {}
            Err(detail) => return fail(detail),
        }
        // The scrub runs on this thread inside `forget_with_reason`; what it has to tell the
        // operator (unreceipted frames, a pending WAL truncate) is read here, once.
        let (forgotten, scrub_report) = tokio::task::block_in_place(|| {
            let forgotten = self.memory.forget_with_reason(principal, reason);
            (
                forgotten,
                maos_iac::adapter::transparency_log::take_scrub_report(),
            )
        });
        match forgotten {
            Err(error) => fail(error.to_string()),
            Ok(outcome @ maos_domain::memory::ForgetOutcome::Erased { .. }) => {
                let pump = self
                    .forget_pump
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_ref()
                    .and_then(std::sync::Weak::upgrade);
                let mut body = crate::hook_pump::HookPump::finish_forget(
                    &self.transparency_log,
                    &outcome,
                    pump.as_deref(),
                )
                .await;
                body["principal_id"] = serde_json::json!(principal);
                merge_scrub_report(&mut body, scrub_report.as_ref());
                let complete = body["frame_sweep_status"] == "complete";
                body["outcome"] = serde_json::json!(if complete { "erased" } else { "pending" });
                if complete {
                    body["forget"] = serde_json::json!(outcome);
                } else {
                    body["committed_component_receipt"] =
                        serde_json::json!(outcome)["receipt"].take();
                }
                body["terminal_code"] = serde_json::json!(if complete { 0 } else { 5 });
                self.erase_tasks_of(principal, &mut body);
                OperatorOutcome::Completed(body)
            }
            // P29-cli: a legal-hold suspension is NOT a success — the
            // preserved terminal code 3 rides in the body.
            Ok(outcome @ maos_domain::memory::ForgetOutcome::Suspended { .. }) => {
                OperatorOutcome::Completed(serde_json::json!({
                    "principal_id": principal,
                    "outcome": "held",
                    "forget": outcome,
                    "terminal_code": 3,
                }))
            }
        }
    }

    /// Story 43.10 — erase what the directed tasks `principal` submitted hold, and report it. An erasure that could
    /// not be verified complete turns the whole answer `pending`; a Host with no task store says nothing.
    fn erase_tasks_of(&self, principal: &str, body: &mut serde_json::Value) {
        let Some(tasks) = installed(&self.directed_tasks) else {
            return;
        };
        // A hold placed since an earlier forget completed keeps the tasks: a repeated request reaches here without
        // the memory cascade asking.
        match self.transparency_log.is_under_legal_hold(principal.trim()) {
            Ok(false) => {}
            Ok(true) => {
                body["tasks"] = serde_json::json!({ "held": true });
                return;
            }
            Err(error) => {
                body["tasks"] = serde_json::json!({ "error": error.to_string() });
                body["outcome"] = serde_json::json!("pending");
                body["terminal_code"] = serde_json::json!(5);
                return;
            }
        }
        let (summary, pending) =
            match tokio::task::block_in_place(|| tasks.erase_actor(principal.trim())) {
                Ok(report) => (
                    serde_json::json!({
                        "erased": report.erased.len(), "pending": report.pending.len()
                    }),
                    !report.pending.is_empty(),
                ),
                Err(error) => (serde_json::json!({ "error": error.to_string() }), true),
            };
        body["tasks"] = summary;
        if pending {
            body["outcome"] = serde_json::json!("pending");
            body["terminal_code"] = serde_json::json!(5);
        }
    }

    async fn release_legal_hold_command(&self, principal: &str) -> OperatorOutcome {
        if principal.trim().is_empty() {
            return OperatorOutcome::Invalid {
                code: "invalid_principal".into(),
                detail: "principal must not be empty".into(),
            };
        }
        match tokio::task::block_in_place(|| self.memory.release_legal_hold(principal.trim())) {
            Err(error) => OperatorOutcome::Failed {
                code: "legal_hold_release_failed".into(),
                detail: error.to_string(),
            },
            Ok(released) => OperatorOutcome::Completed(serde_json::json!({
                "principal_id": principal.trim(),
                "released": released,
                "auto_erased": false,
            })),
        }
    }

    async fn admit_governance_schema_command(&self, schema: serde_json::Value) -> OperatorOutcome {
        let missing = |name: &str| OperatorOutcome::Invalid {
            code: "invalid_schema_admission".into(),
            detail: format!("schema admission is missing '{name}'"),
        };
        let schema_id = match schema.get("schema_id").and_then(|v| v.as_str()) {
            Some(value) => value.to_string(),
            None => return missing("schema_id"),
        };
        let version = match schema.get("version").and_then(|v| v.as_u64()) {
            Some(value) => match u32::try_from(value) {
                Ok(version) => version,
                Err(_) => {
                    return OperatorOutcome::Invalid {
                        code: "invalid_schema_admission".into(),
                        detail: format!("schema version {value} exceeds u32::MAX"),
                    }
                }
            },
            None => return missing("version"),
        };
        let content_hash = match schema.get("content_hash").and_then(|v| v.as_str()) {
            Some(value) => value.to_string(),
            None => return missing("content_hash"),
        };
        let ratified_by = match schema.get("ratified_by").and_then(|v| v.as_str()) {
            Some(value) => value.to_string(),
            None => return missing("ratified_by"),
        };
        let effective_at_ns = match schema.get("effective_at_ns").and_then(|v| v.as_u64()) {
            Some(value) => value,
            None => return missing("effective_at_ns"),
        };
        let supersedes_hash = schema
            .get("supersedes")
            .and_then(|value| value.as_str())
            .map(str::to_string);
        let recorded_at_ns = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
        let entry = maos_domain::governance::SchemaRegistryEntry {
            schema_id: schema_id.clone(),
            version,
            effective_at_ns,
            supersedes_hash: supersedes_hash.clone(),
            ratified_by: ratified_by.clone(),
            recorded_at_ns,
            schema_content_hash: content_hash,
        };
        if let Err(error) = self.transparency_log.register_schema_lifecycle(&entry) {
            return OperatorOutcome::Failed {
                code: "governance_admit_failed".into(),
                detail: error.to_string(),
            };
        }
        OperatorOutcome::Completed(serde_json::json!({
            "schema_id": schema_id,
            "version": version,
            "ratified_by": ratified_by,
            "effective_at_ns": effective_at_ns,
            "supersedes_hash": supersedes_hash,
            "admitted": true,
        }))
    }

    /// Story 23-5 (D-23-5-25 A) — one card fetch, one verified `SendMessage`. The transport is
    /// blocking, so it runs on the blocking pool, never on a runtime worker.
    async fn a2a_send_command(&self, peer: String, text: String) -> OperatorOutcome {
        let Some(port) = installed(&self.a2a_outbound) else {
            return OperatorOutcome::NotFound {
                code: "a2a_outbound_unconfigured".into(),
                detail: "this Host configures no outbound A2A peers".into(),
            };
        };
        match tokio::task::spawn_blocking(move || port.send(&peer, &text)).await {
            Ok(outcome) => outcome,
            Err(_) => OperatorOutcome::Failed {
                code: "a2a_send_failed".into(),
                detail: "the outbound send did not finish".into(),
            },
        }
    }

    /// Story 24.4 — the Spirit's live incarnation: PID, boot nonce and the publication of its
    /// runtime object. A hot swap keeps the first two and changes the third.
    fn live_incarnation(&self, spirit_id: &str) -> Option<(u32, u64, u64)> {
        let pid = self.scheduler.resolve_pid(spirit_id)?;
        let (boot, object) = {
            let scbs = self.scheduler.scbs();
            let guard = scbs.read().unwrap_or_else(|error| error.into_inner());
            let scb = guard.get(&pid)?;
            (scb.boot_nonce, scb.runtime_snapshot().spirit_obj)
        };
        let mut table = self
            .publications
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let held = Arc::downgrade(&object);
        if let Some((known, generation)) = table.get(&(pid, boot)) {
            if std::ptr::addr_eq(
                std::sync::Weak::as_ptr(known),
                std::sync::Weak::as_ptr(&held),
            ) {
                return Some((pid, boot, *generation));
            }
        }
        if table.len() >= 256 {
            table.retain(|_, (known, _)| known.strong_count() > 0);
        }
        let generation = self
            .publication_counter
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1);
        table.insert((pid, boot), (held, generation));
        Some((pid, boot, generation))
    }

    /// Story 24.4 — consume the binding of a policy command and decide, under the Spirit's lock,
    /// whether its target is still the incarnation it was admitted for (PID, boot nonce AND the
    /// runtime publication, so a hot swap that keeps the first two is refused too).
    fn policy_binding_gate(&self, operation_id: &str) -> PolicyGate {
        let Some(binding) = self
            .policy_bindings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(operation_id)
        else {
            return PolicyGate {
                refusal: None,
                no_upward_posture: false,
            };
        };
        let live = self.live_incarnation(&binding.spirit_id);
        PolicyGate {
            refusal: (live != Some((binding.pid, binding.boot_nonce, binding.generation))).then(
                || {
                    Self::conflict(
                        "policy_target_replaced",
                        "the Spirit is no longer the incarnation this policy command was admitted for",
                    )
                },
            ),
            no_upward_posture: binding.no_upward_posture,
        }
    }

    /// Story 24.5 — `POST /v1/collective/digest-read`: the named Spirit must be live, Running
    /// and not quarantined; the Host's producer then attests it and the authenticated operator
    /// to `target`. Every refusal is typed and ships nothing.
    async fn collective_digest_read_command(
        &self,
        target: &str,
        spirit_id: &str,
        operator: &OperatorPrincipal,
    ) -> OperatorOutcome {
        let Some(port) = installed(&self.collective_digest) else {
            return OperatorOutcome::NotFound {
                code: "collective_digest_unconfigured".into(),
                detail: "this Host serves no collective digest reads".into(),
            };
        };
        let Some(pid) = self.scheduler.resolve_pid(spirit_id) else {
            return Self::spirit_not_loaded(spirit_id);
        };
        use maos_kernel_core::scheduler::control_block::ScbLifecycleState as Scb;
        // Resolved ONCE: the same PID's control block and quarantine state decide, and the
        // command runs under the Spirit's lock, so no replacement can interleave.
        let running = {
            let scbs = self.scheduler.scbs();
            let guard = scbs.read().unwrap_or_else(|error| error.into_inner());
            guard.get(&pid).map(|scb| scb.current_state()) == Some(Scb::Running)
        };
        if self.capability.is_quarantined(pid) || !running {
            return Self::conflict(
                "spirit_not_running",
                format!("spirit '{spirit_id}' is not a running admitted Spirit"),
            );
        }
        port.request(spirit_id, pid, target, operator).await
    }

    /// Story 22-4 (D-22-4-05 A) — `POST /v1/spirits/{id}/ask`: accept one task for a running,
    /// directable Spirit into its bounded queue and return its id. Every refusal is typed and
    /// mints nothing; the answer is read later through `GET /v1/tasks/{id}`.
    async fn ask_command(
        &self,
        spirit_id: &str,
        text: &str,
        idempotency_key: Option<&str>,
        assertion: Option<&maos_control::Assertion>,
        actor: &OperatorPrincipal,
        operation_id: &str,
    ) -> OperatorOutcome {
        // An identical retry is answered from the store before the Spirit is looked up or its state is read: a
        // client that lost its acknowledgement gets its committed task back even when the Spirit is now paused,
        // quarantined or unloaded (the key's scope is the actor, the Spirit's name and the key: no loaded Spirit is
        // needed to form it). Only this actor's own key for this Spirit can match.
        if let (Some(_), Some(tasks), false) = (
            idempotency_key,
            installed(&self.directed_tasks),
            text.trim().is_empty(),
        ) {
            let replay = {
                let (tasks, spirit_id, text, key, assertion, actor) = (
                    Arc::clone(&tasks),
                    spirit_id.to_owned(),
                    text.to_owned(),
                    idempotency_key.map(str::to_owned),
                    assertion.cloned(),
                    actor.clone(),
                );
                tokio::task::spawn_blocking(move || {
                    tasks.replay_admitted(
                        &actor,
                        &spirit_id,
                        &text,
                        key.as_deref(),
                        assertion.as_ref(),
                    )
                })
                .await
            };
            match replay {
                Ok(Ok(Some(accepted))) => return self.replayed_ask(spirit_id, &accepted),
                Ok(Ok(None)) => {}
                Ok(Err(error)) => return Self::ask_refusal(spirit_id, error),
                Err(error) => {
                    return OperatorOutcome::Failed {
                        code: "task_accept_failed".into(),
                        detail: error.to_string(),
                    }
                }
            }
        }
        let Some(pid) = self.scheduler.resolve_pid(spirit_id) else {
            return Self::spirit_not_loaded(spirit_id);
        };
        if text.trim().is_empty() {
            return OperatorOutcome::Invalid {
                code: "invalid_task".into(),
                detail: "task text must not be empty".into(),
            };
        }
        let Some(tasks) = installed(&self.directed_tasks) else {
            return Self::not_directable(spirit_id, "this daemon serves no directed tasks");
        };
        use maos_kernel_core::scheduler::control_block::ScbLifecycleState as Scb;
        if self.capability.is_quarantined(pid) {
            return Self::conflict(
                "spirit_not_running",
                format!("spirit '{spirit_id}' is Quarantined; release it before directing a task"),
            );
        }
        match self.scb_state(spirit_id) {
            Some(Scb::Running) => {}
            other => {
                return Self::conflict(
                    "spirit_not_running",
                    match other {
                        Some(state) => {
                            format!("spirit '{spirit_id}' is {state:?}, not Running")
                        }
                        None => format!("spirit '{spirit_id}' has no control block"),
                    },
                )
            }
        }
        if !tasks.is_directable(spirit_id) {
            // `spawned_artifact_sha256` exists only in `network` builds (the spawned component
            // session is a network-build form); a default build has no such session.
            #[cfg(feature = "network")]
            let single_session = self
                .private_ops
                .spawned_artifact_sha256(spirit_id)
                .is_some();
            #[cfg(not(feature = "network"))]
            let single_session = false;
            let form = if single_session {
                "a single-session component (`maos run`), not an installed cast member"
            } else if spirit_id.starts_with("worker-") {
                "a cli_wrapper Worker"
            } else {
                "a native class"
            };
            return Self::not_directable(spirit_id, form);
        }
        let accepted = {
            let (tasks, spirit_id, text, key, assertion, actor, operation_id) = (
                Arc::clone(&tasks),
                spirit_id.to_owned(),
                text.to_owned(),
                idempotency_key.map(str::to_owned),
                assertion.cloned(),
                actor.clone(),
                operation_id.to_owned(),
            );
            // The accept row and the key lookup read and write the Transparency Log; a carried
            // assertion is verified here too, which may wait on the identity provider.
            match tokio::task::spawn_blocking(move || {
                tasks.accept_admitted(
                    &actor,
                    &spirit_id,
                    &text,
                    key.as_deref(),
                    assertion.as_ref(),
                    &operation_id,
                )
            })
            .await
            {
                Ok(accepted) => accepted,
                Err(error) => {
                    return OperatorOutcome::Failed {
                        code: "task_accept_failed".into(),
                        detail: error.to_string(),
                    }
                }
            }
        };
        match accepted {
            Ok(accepted) if accepted.replayed => self.replayed_ask(spirit_id, &accepted),
            Ok(accepted) => OperatorOutcome::Completed(serde_json::json!({
                "task_id": accepted.task_id,
                "spirit_id": spirit_id,
                "state": accepted.state.as_str(),
                "replayed": false,
                "operation_id": accepted.operation_id,
            })),
            Err(error) => Self::ask_refusal(spirit_id, error),
        }
    }

    /// The typed answer of an `ask` the registry refused; none of them queued a task.
    fn ask_refusal(spirit_id: &str, error: crate::directed_task::AcceptError) -> OperatorOutcome {
        match error {
            crate::directed_task::AcceptError::NotDirectable => {
                Self::not_directable(spirit_id, "no task pump serves it")
            }
            crate::directed_task::AcceptError::QueueFull { scope, limit } => Self::conflict(
                "task_queue_full",
                format!("the {scope} task queue holds {limit} queued tasks; retry later"),
            ),
            crate::directed_task::AcceptError::ShuttingDown => Self::conflict(
                "host_stopping",
                "the Host is stopping and accepts no new task; retry on its successor",
            ),
            crate::directed_task::AcceptError::Log(error) => OperatorOutcome::Failed {
                code: "task_log_failed".into(),
                detail: format!("{error}; the task was not delivered"),
            },
            // Typed, and no echo of the assertion or of why it failed (Story 23-2 AC3).
            crate::directed_task::AcceptError::AssertionInvalid => OperatorOutcome::Invalid {
                code: "sso_assertion_invalid".into(),
                detail: "the carried assertion was refused; nothing was queued".into(),
            },
            // The key names a different request (Story 43.3): never answered from a replay.
            crate::directed_task::AcceptError::Conflict => Self::conflict(
                "key_conflict",
                "this idempotency key already names a different request; nothing was queued",
            ),
            // The store's own typed code: fenced, unavailable, full, no usable key, an erased key.
            crate::directed_task::AcceptError::Store { code } => OperatorOutcome::Failed {
                code: code.into(),
                // A fence raised after the commit (the durability check) can leave the task committed
                // though this answer is a refusal: a retry with the same key finds it once the fence is cleared.
                detail: "the task store refused this ask; nothing was acknowledged, and a task whose commit \
                         could not be confirmed (task_store_fenced) may exist: retry with the same key \
                         once the fence is cleared"
                    .into(),
            },
        }
    }

    fn not_directable(spirit_id: &str, form: &str) -> OperatorOutcome {
        Self::conflict(
            "spirit_not_directable",
            format!(
                "spirit '{spirit_id}' is {form}, which takes no directed task: a task goes to an \
                 installed component of the cast or to mira"
            ),
        )
    }

    // ── shared helpers ───────────────────────────────────────────────────

    fn scb_state(
        &self,
        spirit_id: &str,
    ) -> Option<maos_kernel_core::scheduler::control_block::ScbLifecycleState> {
        let pid = self.scheduler.resolve_pid(spirit_id)?;
        let scbs = self.scheduler.scbs();
        let guard = scbs.read().unwrap_or_else(|error| error.into_inner());
        guard.get(&pid).map(|scb| scb.current_state())
    }

    /// FR13 (D-LRQC-03 A) — door-only release: refused while an applied CRL still matches the
    /// identity; journals the approval row, then clears the fences and the durable holds. A
    /// director pause is not lifted.
    async fn quarantine_release_command(&self, spirit_id: &str, actor: &str) -> OperatorOutcome {
        let Some(gate) = installed(&self.quarantine) else {
            return OperatorOutcome::Failed {
                code: "quarantine_unavailable".into(),
                detail: "this daemon has no quarantine store".into(),
            };
        };
        let pid = self.scheduler.resolve_pid(spirit_id);
        let holds = gate.holds_for(spirit_id);
        let fenced = pid.is_some_and(|pid| self.capability.is_quarantined(pid));
        if holds.is_empty() && !fenced {
            let detail = format!("spirit '{spirit_id}' is not quarantined");
            return match pid {
                Some(_) => OperatorOutcome::Conflict {
                    code: "spirit_not_quarantined".into(),
                    detail,
                },
                None => Self::not_found("spirit_not_quarantined", detail),
            };
        }
        // A hold names its class identity; a loaded Worker's instance id (`worker-2`) is not its
        // declared class name, so the loaded SCB's own `(class.name, class.version)` is checked.
        let mut identities: Vec<(String, String)> = holds
            .into_iter()
            .map(|hold| (hold.spirit_id, hold.version))
            .collect();
        let loaded = pid.and_then(|pid| {
            let scbs = self.scheduler.scbs();
            let guard = scbs.read().unwrap_or_else(|error| error.into_inner());
            let scb = guard.get(&pid)?;
            let class = scb.runtime_snapshot().manifest.class.clone();
            class.map(|class| (class.name, class.version))
        });
        identities.extend(loaded);
        let crls: Vec<String> = identities
            .iter()
            .flat_map(|(name, version)| self.revocation_applier.matching_crls(name, version))
            .map(|id| hex::encode(id.0))
            .collect();
        if !crls.is_empty() {
            return OperatorOutcome::Conflict {
                code: "quarantine_crl_applies".into(),
                detail: format!(
                    "applied CRL(s) {} still match '{spirit_id}'; forget them before releasing",
                    crls.join(",")
                ),
            };
        }
        if let Err(outcome) = self.approval_row(
            actor,
            spirit_id,
            "quarantine-release",
            "release",
            format!("operator released the FR13 quarantine of '{spirit_id}'"),
        ) {
            return outcome;
        }
        let removed = match gate.release(spirit_id, pid) {
            Ok(removed) => removed,
            Err(error) => {
                return OperatorOutcome::Failed {
                    code: "quarantine_release_failed".into(),
                    detail: error.to_string(),
                }
            }
        };
        OperatorOutcome::Completed(serde_json::json!({
            "spirit_id": spirit_id,
            "released": true,
            "holds_removed": removed,
            "quarantined": pid.is_some_and(|pid| self.capability.is_quarantined(pid)),
            "director_paused": pid.is_some_and(|pid| self.capability.is_director_paused(pid)),
        }))
    }

    /// The loaded `[class]` version from the SCB's runtime snapshot — the
    /// version the daemon actually RUNS, not a manifest on disk.
    fn loaded_version(&self, spirit_id: &str) -> Option<String> {
        let pid = self.scheduler.resolve_pid(spirit_id)?;
        let scbs = self.scheduler.scbs();
        let guard = scbs.read().unwrap_or_else(|error| error.into_inner());
        let scb = guard.get(&pid)?;
        scb.runtime_snapshot()
            .manifest
            .class
            .as_ref()
            .map(|class| class.version.clone())
    }

    /// Run `hook` on a blocking thread when a [`DoorProbe`] is installed (a probe may park it).
    async fn probe_hook(&self, hook: impl FnOnce(&dyn DoorProbe) + Send + 'static) {
        if let Some(probe) = installed(&self.probe) {
            let _ = tokio::task::spawn_blocking(move || hook(probe.as_ref())).await;
        }
    }

    /// Append one admission decision row (Cedar admission, attributed to `principal`), joined on
    /// `join`. Required BEFORE any effect: an `Err` means nothing may be submitted.
    fn write_decision(
        &self,
        principal: &OperatorPrincipal,
        action: maos_control::OperatorAction,
        target: &maos_control::OperatorTarget,
        join: &str,
        allowed: bool,
    ) -> Result<(), String> {
        let record = OperatorDecisionRecord::new(
            principal,
            action.key(),
            &crate::operator_wiring::durable_target(target),
            &format!("operator.{}", action.key()),
            DecisionStage::PolicyAdmission,
            allowed,
            join,
        )
        .map_err(|error| error.to_string())?;
        if let Some(probe) = installed(&self.probe) {
            probe.decision_append(&record)?;
        }
        self.transparency_log
            .insert_approval_decision(record.to_approval_decision())
            .map_err(|error| error.to_string())
    }

    /// Whether the completion row of an outbound `a2a-send` that returned `task_id` for `peer`
    /// names `actor_key` as its admitted actor. A failed read is "not the owner" (a refusal),
    /// never a grant.
    fn a2a_task_owned_by(&self, peer: &str, task_id: &str, actor_key: &str) -> bool {
        use maos_kernel_core::iac::transparency_log::{FrameFilter, FrameKind};
        let Ok(rows) = self.transparency_log.query_frames(FrameFilter {
            correlation_id: Some(a2a_owner_key(peer, task_id)),
            kind: Some(FrameKind::TelemetryEvent),
            order_by_insertion: true,
            ..Default::default()
        }) else {
            return false;
        };
        rows.into_iter()
            .find(|row| {
                row.origin == maos_domain::invariants::i3::FrameOrigin::Kernel
                    && row.intent.starts_with("operator.a2a-send.")
            })
            .and_then(|row| serde_json::from_slice::<serde_json::Value>(&row.payload_redacted).ok())
            .is_some_and(|row| row["verb"] == "a2a-send" && row["actor"] == actor_key)
    }

    /// The answer to a keyed ask the store recognised as an identical retry: the original task, the
    /// ORIGINAL operation id and the task's state and replay window, all from the store. The receipt
    /// is reconciled by the original operation id: while that operation is still appending its
    /// completion row (`ask_receipts_pending` holds it from before its accept until its row is
    /// appended or failed) the answer is the retryable `ask_receipt_pending`. Once nothing is
    /// appending, the original either wrote its row or never will (the daemon died, or the row
    /// write failed): either way this retry succeeds, and its own completion row, written by the
    /// command runner, names the original operation. `ReceiptMissing` remains only for the retry's
    /// own failed row write.
    fn replayed_ask(
        &self,
        spirit_id: &str,
        accepted: &crate::directed_task::Accepted,
    ) -> OperatorOutcome {
        let original = &accepted.operation_id;
        let writing = self
            .ask_receipts_pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .contains(original);
        if writing {
            return Self::conflict(
                "ask_receipt_pending",
                format!(
                    "operation {original} accepted this ask and is still writing its receipt; retry"
                ),
            );
        }
        let mut report = serde_json::json!({
            "task_id": accepted.task_id,
            "spirit_id": spirit_id,
            "state": accepted.state.as_str(),
            "replayed": true,
            "operation_id": original,
        });
        if let Some(until) = accepted.replay_until_ns {
            report["replay_until_ns"] = until.into();
        }
        if accepted.fingerprint_unchecked {
            report["fingerprint_unchecked"] = true.into();
        }
        OperatorOutcome::Completed(report)
    }

    /// Story 24.1 (D-24-1-03/04/05, D-24-1-07) — authorize `command` for `principal` BEFORE any
    /// lookup or state probe, and make the decision durable BEFORE anything is submitted.
    ///
    /// - `Permit`: the decision row is appended (a failure is `AuditFailed`, nothing submitted);
    ///   an idempotent ask the same actor already ran is answered from its original result;
    /// - `Deny`: the denial row is appended, then the typed 403 (a failure is `AuditFailed`);
    /// - no policy / engine failure: `Unavailable`; an underivable target: `Malformed`.
    ///
    /// Nothing here reads the scheduler, the Butler lane or any registry, so a refusal reveals
    /// neither existence nor lane state.
    fn admit(&self, principal: &OperatorPrincipal, command: &OperatorCommand) -> CommandAdmission {
        let Some(admission) = self.admission.get() else {
            return CommandAdmission::Refused(AdmissionRefusal::Unavailable);
        };
        let decision = admission.authorize(principal, command);
        match &decision {
            Admission::Permit {
                action,
                target,
                correlation,
            } => {
                if self
                    .write_decision(principal, *action, target, correlation, true)
                    .is_err()
                {
                    return CommandAdmission::Refused(AdmissionRefusal::AuditFailed {
                        operation_id: correlation.clone(),
                    });
                }
                // An ask looks up no replay here: the store checks the scoped key and the request
                // fingerprint inside its accept transaction (Story 43.3), so a changed request is
                // never answered from an earlier one.
                match AdmittedCommand::new(principal.clone(), decision.clone()) {
                    Some(admitted) => CommandAdmission::Admitted(admitted),
                    None => CommandAdmission::Refused(AdmissionRefusal::Unavailable),
                }
            }
            Admission::Deny {
                reason,
                action,
                target,
            } => {
                let journal_id = admission.denial_id();
                match self.write_decision(principal, *action, target, &journal_id, false) {
                    Ok(()) => CommandAdmission::Refused(AdmissionRefusal::Forbidden {
                        code: reason.code(),
                    }),
                    Err(_) => CommandAdmission::Refused(AdmissionRefusal::AuditFailed {
                        operation_id: journal_id,
                    }),
                }
            }
            Admission::Unavailable => CommandAdmission::Refused(AdmissionRefusal::Unavailable),
            Admission::Malformed(_) => CommandAdmission::Refused(AdmissionRefusal::Malformed),
        }
    }

    /// Append the completion row of a started command: the receipt the operator is owed. `Err`
    /// is the typed incomplete-receipt failure, never a retry.
    async fn append_completion(
        &self,
        operation_id: &str,
        spirit_pid: u32,
        correlation: Option<String>,
        intent: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        if let Some(probe) = installed(&self.probe) {
            let id = operation_id.to_owned();
            tokio::task::spawn_blocking(move || probe.completion_append(&id))
                .await
                .map_err(|error| error.to_string())??;
        }
        let origin = maos_domain::invariants::i3::FrameOrigin::Kernel;
        // The kind is spelled at each writer call (not bound to a variable) so the FR4 writer
        // doorbell sees a `TelemetryEvent` row, a kind that is never an external call.
        // The Transparency Log's row writer is the kernel's I2 writer: on a write failure it
        // PANICS (log-before-deliver) rather than returning. That is exactly the "receipt is not
        // durable" condition here, so it is converted to the typed error at this boundary; the
        // panic would otherwise kill the command task and leave the client an untyped `internal`.
        let appended =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match correlation {
                Some(key) => self.transparency_log.insert_frame_event_with_correlation(
                    maos_kernel_core::iac::transparency_log::FrameKind::TelemetryEvent,
                    spirit_pid,
                    None,
                    &key,
                    intent,
                    bytes,
                    origin,
                ),
                None => self.transparency_log.insert_frame_event(
                    maos_kernel_core::iac::transparency_log::FrameKind::TelemetryEvent,
                    spirit_pid,
                    None,
                    intent,
                    bytes,
                    origin,
                ),
            }));
        appended
            .map(|_| ())
            .map_err(|_| "transparency log write failed".to_owned())
    }

    /// The ONE body of a submitted command: wait for the Spirit's lock inside
    /// the route budget, CAS to STARTED, run, write the completion row,
    /// deliver the outcome.
    async fn run_command(
        self: Arc<Self>,
        operation_id: String,
        command: OperatorCommand,
        deadline: Duration,
        expires_at: tokio::time::Instant,
        state: Arc<AtomicU8>,
        completion_tx: std::sync::mpsc::Sender<OperatorOutcome>,
        admitted: AdmittedCommand,
    ) {
        // Fixed when the command was submitted, not when this task first got a worker.
        let withdrawal_deadline = expires_at;
        // A command which finds its Spirit lock held has not started. Leave
        // the shared submit-and-withdraw protocol to classify it as
        // `spirit_busy`, rather than waiting until the first command finishes
        // and misreporting a duplicate-load conflict.
        // ⚠ The `Arc` is bound BEFORE the guard so it outlives it. Taking it
        // inside the `if let` made the guard borrow a temporary that dropped
        // at the end of the block, one line before the guard itself.
        //
        // Story 16-6 (D-16-6-D, §17 R12) — `Load` has no direct
        // `spirit_key`, but it still needs the per-Spirit critical section.
        // Read its bounded regular manifest on a blocking worker, then use
        // that same text both for the serialization key and admission.
        let pread = match &command {
            #[cfg(feature = "network")]
            OperatorCommand::Load { manifest } => {
                let path = PathBuf::from(manifest);
                tokio::task::spawn_blocking(move || crate::admission::read_manifest(&path))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .map(Arc::new)
            }
            _ => None,
        };
        let lock_key = match (&command, &pread) {
            #[cfg(feature = "network")]
            (OperatorCommand::Load { .. }, Some(text)) => {
                crate::admission::peek_spirit_id_from_str(text)
            }
            (OperatorCommand::Load { .. }, None) => None,
            (other, _) => other.spirit_key().map(str::to_owned),
        };
        // D-16-6-D as ratified (§17 R12): the wait for the Spirit's lock is
        // the route budget minus a 250 ms margin, so a loser still inside
        // `lock_wait` keeps the sender alive and answers `spirit_busy`, and
        // a winner at the edge can still finish inside the budget.
        let lock_wait = deadline.saturating_sub(Duration::from_millis(250));
        let spirit_lock = lock_key.as_deref().map(|key| self.spirit_lock(key));
        let _permit = match spirit_lock.as_ref() {
            Some(lock) => match tokio::time::timeout(lock_wait, lock.lock()).await {
                Ok(guard) => Some(guard),
                Err(_elapsed) => {
                    // Keep the sender alive until the server's route-budget
                    // CAS withdraws this still-QUEUED command as spirit_busy.
                    tokio::time::sleep_until(withdrawal_deadline + Duration::from_millis(50)).await;
                    return;
                }
            },
            None => None,
        };
        let before = operation_id.clone();
        self.probe_hook(move |probe| probe.before_start(&before))
            .await;
        // Expired work never starts: a queued command whose absolute deadline has passed
        // (a hook, the lock wait or a loaded runtime ate the budget) is left for the
        // submitter's withdraw, exactly as the busy path. A later `DeadlineMissed` row
        // cannot undo a pause or an unload that already ran.
        if tokio::time::Instant::now() >= withdrawal_deadline {
            tokio::time::sleep_until(withdrawal_deadline + Duration::from_millis(50)).await;
            return;
        }
        // Exactly one of the port (here) and the server (at budget expiry)
        // wins this CAS. Losing means the server withdrew BEFORE the command
        // committed — the command must never run, so exit silently.
        if state
            .compare_exchange(
                COMMAND_QUEUED,
                COMMAND_STARTED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
        {
            return;
        }
        let started = operation_id.clone();
        self.probe_hook(move |probe| probe.after_start(&started))
            .await;
        let verb = command_verb(&command);
        let spirit_id = command
            .spirit_key()
            .map(str::to_string)
            .or_else(|| lock_key.clone())
            .unwrap_or_default();
        let spirit_pid = self.scheduler.resolve_pid(&spirit_id).unwrap_or(0);
        // The actor is the one admission authenticated and authorized; it rides with the command
        // to its rows and receipt and is never re-derived from the request.
        let policy_gate = self.policy_binding_gate(&operation_id);
        let ctx = CommandCtx {
            principal: admitted.principal().clone(),
            actor: admitted.principal().key(),
            operation_id: operation_id.clone(),
            no_upward_posture: policy_gate.no_upward_posture,
        };
        let replay_key = match &command {
            OperatorCommand::ForgetMemory { principal, reason } => {
                self.forget_replay_key(principal, reason.as_deref())
            }
            _ => None,
        };
        let a2a_send_peer = match &command {
            OperatorCommand::A2aSend { peer, .. } => Some(peer.clone()),
            _ => None,
        };
        // From before the key row is journaled until the completion row is appended (or fails).
        let receipt_pending = match &command {
            OperatorCommand::Ask {
                idempotency_key: Some(_),
                ..
            } => Some(PendingAskReceipt::enter(
                &self.ask_receipts_pending,
                &operation_id,
            )),
            _ => None,
        };
        let mut outcome = match policy_gate.refusal {
            Some(refusal) => refusal,
            None => self.dispatch(command, pread, &ctx).await,
        };
        // ONE completion TL row per started mutating command, `intent`
        // carrying the `operation_id` so
        // `maosctl audit query --intent-contains <id>` finds it. Written
        // BEFORE the outcome is delivered, so a client that saw the answer
        // can always find the row.
        //
        // Story 16-2 / D-16-1-E as ratified (§15 R5): kind
        // `telemetry.event` — a tokenless `capability.invocation` row at a
        // Spirit's pid is precisely what FR4's view exists to refuse — and
        // the intent carries the OUTCOME (`operator.<verb>.<op>:<outcome>`),
        // prefix-compatible with 16-1's lookups (`starts_with
        // ("operator.pause.")`, the length check, `--intent-contains
        // <operation_id>`), so the row SAYS whether it resolved. `Completed`
        // maps to the literal `completed` (it carries no code); every other
        // variant maps to its typed code (all `[a-z_]`, none contain `:`).
        let outcome_label = match &outcome {
            OperatorOutcome::Completed(_) => "completed".to_string(),
            OperatorOutcome::NotFound { code, .. }
            | OperatorOutcome::Conflict { code, .. }
            | OperatorOutcome::Invalid { code, .. }
            | OperatorOutcome::Failed { code, .. } => code.clone(),
            // A handler never produces this; the receipt step below does.
            OperatorOutcome::ReceiptMissing { .. } => "operator_audit_failed".to_string(),
        };
        let ask_receipt = match (&outcome, verb) {
            (OperatorOutcome::Completed(report), "ask") => Some((
                report["task_id"].as_str().map(str::to_owned),
                report["replayed"] == true,
            )),
            _ => None,
        };
        let mut completed_report = None;
        let mut replayed_operation_id = None;
        // Story 43.3 — a retried ask names the ORIGINAL operation in its own completion row, so a client
        // that saw the answer finds a row even when the original never wrote its own. No row of an ask
        // carries the idempotency key's hash as correlation any more.
        let replayed_ask_operation: Option<String> = match (&outcome, &ask_receipt) {
            (OperatorOutcome::Completed(report), Some((Some(_), true))) => {
                report["operation_id"].as_str().map(str::to_owned)
            }
            _ => None,
        };
        let correlation = match (replay_key, &mut outcome) {
            // Story 24.1 (R2 F9) — the outbound task's owner is the completion row of its send,
            // found again by `(peer, task id)`: it survives a restart and any number of later
            // sends, and a poll by another operator finds nothing.
            (None, OperatorOutcome::Completed(report)) if a2a_send_peer.is_some() => {
                match (a2a_send_peer.as_deref(), report["task_id"].as_str()) {
                    (Some(peer), Some(task_id)) => Some(a2a_owner_key(peer, task_id)),
                    _ => None,
                }
            }
            (Some(key), OperatorOutcome::Completed(report))
                if report["outcome"] == "erased" && report["frame_sweep_status"] == "complete" =>
            {
                if report["replayed"] == true {
                    replayed_operation_id = report["operation_id"].as_str();
                    None
                } else {
                    report["operation_id"] = serde_json::json!(operation_id);
                    report["replayed"] = serde_json::json!(false);
                    // Receipt metadata only; byte serialization preserves real
                    // frame references through the TL's credential redactor.
                    // The stored copy names no principal (operator ruling 2026-12-25, 36.6-B):
                    // a replay fills it from the caller's own request.
                    let mut stored = report.clone();
                    strip_forget_identity(&mut stored);
                    completed_report = Some(stored.to_string().into_bytes());
                    Some(key)
                }
            }
            // Story 22-4 (D-22-4-07 A) — a first accept writes the key as the row's
            // correlation; a replay writes none, so the key keeps naming the first task.
            _ => None,
        };
        let intent = format!("operator.{verb}.{operation_id}:{outcome_label}");
        #[derive(serde::Serialize)]
        struct CompletionReceipt<'a> {
            operation_id: &'a str,
            verb: &'a str,
            spirit_id: &'a str,
            outcome: &'a str,
            /// Story 24.1 — the immutable admitted actor (tagged issuer+subject / local id), the
            /// canonical action and target. Never an assertion, bearer or claim bag.
            actor: &'a str,
            action: &'a str,
            target: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            completed_report: Option<&'a [u8]>,
            #[serde(skip_serializing_if = "Option::is_none")]
            replayed_operation_id: Option<&'a str>,
            /// Story 22-4 — the task an `ask` accepted (or, replayed, the earlier one).
            #[serde(skip_serializing_if = "Option::is_none")]
            task_id: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            replayed: Option<bool>,
        }
        let action_key = admitted.action().key();
        let target_key = crate::operator_wiring::durable_target(admitted.target());
        // Stream the byte slice; do not allocate a JSON Value for every byte.
        let bytes = match serde_json::to_vec(&CompletionReceipt {
            operation_id: &operation_id,
            verb,
            spirit_id: &spirit_id,
            outcome: &outcome_label,
            actor: &ctx.actor,
            action: action_key,
            target: &target_key,
            completed_report: completed_report.as_deref(),
            replayed_operation_id: replayed_operation_id.or(replayed_ask_operation.as_deref()),
            task_id: ask_receipt.as_ref().and_then(|(id, _)| id.as_deref()),
            replayed: ask_receipt.as_ref().map(|(_, replayed)| *replayed),
        }) {
            Ok(bytes) => bytes,
            Err(error) => panic!("MAOS I2 operator completion serialization failed: {error}"),
        };
        // Story 24.1 (D-24-1-05 A) — the receipt is REQUIRED. Its failure is no longer
        // discarded: the effect already happened and the admission row stands, so the answer is
        // the typed incomplete-receipt failure carrying this very operation id — never a
        // success, never a rollback, never a retry.
        let appended = self
            .append_completion(&operation_id, spirit_pid, correlation, &intent, &bytes)
            .await;
        // A same-actor retry replays from the audit trail (the key row journaled at acceptance
        // and this completion row), so nothing is cached for it here.
        drop(receipt_pending);
        // The caller is told of the task only when the receipt stands (the ordering trace's `acknowledge`).
        let receipt_durable = appended.is_ok();
        if let Err(error) = appended {
            eprintln!("maos: operator completion receipt {operation_id} is not durable: {error}");
            outcome = OperatorOutcome::ReceiptMissing {
                operation_id: operation_id.clone(),
                handler_outcome: outcome_label,
            };
        }
        // A receiver that already timed out may be gone; the rows are
        // written either way.
        let _ = completion_tx.send(outcome);
        // A first accept is queued only now, after its answer was handed over (Story 43.3): a kill
        // between the two leaves an acknowledged task no turn has started, which the boot rule runs
        // once. A retry (replayed) queued nothing and releases nothing; it is acknowledged all the same.
        if let (Some((Some(task_id), replayed)), Some(tasks)) =
            (ask_receipt, installed(&self.directed_tasks))
        {
            let _ = tokio::task::spawn_blocking(move || {
                if receipt_durable {
                    tasks.acknowledged(&task_id);
                }
                if replayed {
                    return;
                }
                #[cfg(feature = "crash-points")]
                crate::crash_points::kill_point(crate::crash_points::ACCEPT_AFTER_RESPONSE);
                tasks.release(&task_id);
            })
            .await;
        }
    }
}

#[async_trait]
impl OperatorCommandPort for OperatorDoor {
    fn authenticate(
        &self,
        bearer: BearerAdmission,
        assertion: Option<&maos_control::Assertion>,
    ) -> Result<OperatorPrincipal, AuthnFailure> {
        match self.0.admission.get() {
            Some(admission) => admission.authenticate(bearer, assertion),
            None => Err(AuthnFailure::Unavailable),
        }
    }

    // maos-control: remote_operator_door
    fn authenticate_remote(
        &self,
        assertion: &maos_control::Assertion,
    ) -> Result<OperatorPrincipal, AuthnFailure> {
        match self.0.admission.get() {
            Some(admission) => admission.authenticate_remote(assertion),
            None => Err(AuthnFailure::Unavailable),
        }
    }

    fn admit(&self, principal: &OperatorPrincipal, command: &OperatorCommand) -> CommandAdmission {
        self.0.admit(principal, command)
    }

    fn submit(
        &self,
        admitted: AdmittedCommand,
        command: OperatorCommand,
        deadline: Duration,
    ) -> OperatorSubmission {
        // The admission's correlation IS the operation id: the decision row, the completion row
        // and the reply all join on it, and it is unique across restarts (boot-unique prefix).
        let operation_id = admitted.correlation().to_owned();
        let state = Arc::new(AtomicU8::new(COMMAND_QUEUED));
        let (completion_tx, completion_rx) = std::sync::mpsc::channel();
        let door = Arc::clone(&self.0);
        let expires_at = tokio::time::Instant::now() + deadline;
        let submitted_state = Arc::clone(&state);
        let submitted_id = operation_id.clone();
        // Spawned on the captured runtime and NEVER cancelled (D-16-1-E): a
        // `handler_still_running` id must find its completion row later.
        let task = self.0.runtime.spawn(async move {
            door.run_command(
                submitted_id,
                command,
                deadline,
                expires_at,
                submitted_state,
                completion_tx,
                admitted,
            )
            .await;
        });
        self.0
            .command_tasks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(task);
        OperatorSubmission {
            operation_id,
            state,
            completion: completion_rx,
        }
    }

    fn finished(&self, operation_id: &str, outcome: &SubmitOutcome) {
        let mut observed = self
            .0
            .observed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if observed.len() >= OBSERVED_OUTCOMES {
            observed.pop_front();
        }
        observed.push_back((operation_id.to_owned(), outcome.clone()));
    }

    fn pending_approvals(
        &self,
        principal: &OperatorPrincipal,
    ) -> Option<Result<Vec<maos_control::PendingApprovalRow>, String>> {
        let hold = self.0.approval_hold.get()?;
        let admission = self.0.admission.get()?;
        // `Err` when policy cannot be consulted: an undecidable row is never listed.
        let can = |id: &str, approve: bool| {
            let command = OperatorCommand::ApprovalDecision {
                approval_id: id.to_owned(),
                approve,
                intent: "list".into(),
            };
            match admission.authorize(principal, &command) {
                Admission::Permit { .. } => Ok(true),
                Admission::Deny { .. } => Ok(false),
                Admission::Unavailable | Admission::Malformed(_) => Err(()),
            }
        };
        // Policy availability is decided FIRST and independently of the row count, so an empty
        // store and a populated one answer an unusable policy identically.
        if can("ap-00000000000000000000000000000000", true).is_err() {
            return Some(Err("operator policy cannot be consulted".to_owned()));
        }
        let listed = hold
            .pending()
            .map_err(|error| error.to_string())
            .and_then(|rows| {
                let mut out = Vec::new();
                for approval in rows {
                    let (can_approve, can_deny) =
                        (can(&approval.id, true), can(&approval.id, false));
                    match (can_approve, can_deny) {
                        (Ok(a), Ok(d)) if a || d => out.push(maos_control::PendingApprovalRow {
                            can_approve: a,
                            can_deny: d,
                            approval,
                        }),
                        (Ok(_), Ok(_)) => {}
                        _ => return Err("operator policy cannot be consulted".to_owned()),
                    }
                }
                Ok(out)
            });
        Some(listed)
    }

    fn inbox(
        &self,
        principal: &OperatorPrincipal,
    ) -> Option<Result<maos_control::InboxSnapshot, ()>> {
        Some(self.0.inbox_for(principal))
    }

    fn pending_budget_halts(
        &self,
        principal: &OperatorPrincipal,
    ) -> Option<Result<Vec<maos_domain::budget::BudgetHaltRow>, String>> {
        let control = self.0.budget.get()?;
        let admission = self.0.admission.get()?;
        let can = |spirit: &str| {
            let command = OperatorCommand::BudgetOverride {
                spirit_id: spirit.to_owned(),
                halt_id: "bh-00000000000000000000000000000000".into(),
                new_limit_micro_usd: 1,
                expected_version: 1,
                intent: "list".into(),
            };
            match admission.authorize(principal, &command) {
                Admission::Permit { .. } => Ok(true),
                Admission::Deny { .. } => Ok(false),
                Admission::Unavailable | Admission::Malformed(_) => Err(()),
            }
        };
        // Availability first, independent of the row count; then only rows this principal may
        // override are listed.
        if can("probe").is_err() {
            return Some(Err("operator policy cannot be consulted".to_owned()));
        }
        Some(
            control
                .pending()
                .map_err(|e| e.to_string())
                .and_then(|rows| {
                    let mut out = Vec::new();
                    for row in rows {
                        match can(&row.spirit_id) {
                            Ok(true) => out.push(row),
                            Ok(false) => {}
                            Err(()) => return Err("operator policy cannot be consulted".to_owned()),
                        }
                    }
                    Ok(out)
                }),
        )
    }

    fn spirit_status(&self, spirit_id: &str) -> Option<maos_control::SpiritStatusRow> {
        let pid = self.0.scheduler.resolve_pid(spirit_id)?;
        let scbs = self.0.scheduler.scbs();
        let guard = scbs.read().unwrap_or_else(|error| error.into_inner());
        let scb = guard.get(&pid)?;
        let postures = self.0.policy.inner().load_full();
        let state = postures.spirit_postures.get(&pid);
        let posture = state
            .map(|state| format!("{:?}", state.current))
            .unwrap_or_else(|| "Unknown".into());
        // Story 16-6 (R23(i)) — the EFFECTIVE ceiling, read from the same
        // `PolicyTable` snapshot as `posture`, so a clamped admission is
        // distinguishable from an unclamped one on a real surface.
        let posture_ceiling = state
            .map(|state| format!("{:?}", state.allowed_max))
            .unwrap_or_else(|| "Unknown".into());
        Some(maos_control::SpiritStatusRow {
            spirit_id: spirit_id.to_string(),
            pid,
            boot_nonce: scb.boot_nonce.to_string(),
            lifecycle_state: format!("{:?}", scb.current_state()),
            posture,
            posture_ceiling,
        })
    }

    fn daemon_status(&self) -> maos_control::DaemonStatusRow {
        let scbs = self.0.scheduler.scbs();
        let guard = scbs.read().unwrap_or_else(|error| error.into_inner());
        // Story 16-6 (R2/R18) — ids and states are built from ONE sorted
        // pass so the two arrays are positionally aligned. Sorting the ids
        // separately and reading states afterwards would silently mismatch
        // them the moment two Spirits share a prefix ordering.
        let mut rows: Vec<(String, String)> = guard
            .values()
            .map(|scb| (scb.spirit_id.clone(), format!("{:?}", scb.current_state())))
            .collect();
        rows.sort();
        let (spirit_ids, lifecycle_states): (Vec<String>, Vec<String>) = rows.into_iter().unzip();
        let audit_health = maos_kernel_core::capability::cap_audit::audit_health_snapshot();
        maos_control::DaemonStatusRow {
            pid: self.0.daemon_pid,
            boot_nonce: self.0.boot_nonce.to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            spirit_ids,
            lifecycle_states,
            audit_degraded: audit_health.degraded,
            audit_drop_count: audit_health.total_drops,
            audit_store_writable: !audit_health.degraded
                && self
                    .0
                    .audit_store_path
                    .get()
                    .is_some_and(|path| audit_store_accepts_write_lock(path)),
        }
    }

    fn orchestrator_status(&self, spirit_id: &str) -> Option<maos_control::OrchestratorStatusRow> {
        use maos_spirit_abi::identity::SpiritId;

        // Unknown Spirit ⇒ None (404), never a fake `0/32` that reads as an
        // empty buffer for a Spirit this daemon does not run (D-16-1-K). A
        // loaded Spirit with no buffer yet genuinely has `0/32`.
        self.0.scheduler.resolve_pid(spirit_id)?;
        let (pending, capacity) = match self.0.orchestrator_registry.get(&SpiritId::from(spirit_id))
        {
            Some(buffer) => (buffer.pending_count(), buffer.capacity()),
            None => (0, 32),
        };
        Some(maos_control::OrchestratorStatusRow {
            spirit_id: spirit_id.to_string(),
            pending,
            capacity,
        })
    }

    fn skills_status(&self, entry: Option<&str>, roots: &[String]) -> OperatorOutcome {
        skill_operation(&self.0.transparency_log, entry, None, roots)
    }

    fn audit_status(&self) -> Option<Result<serde_json::Value, String>> {
        Some(Ok(crate::audit_status::door_status(
            &self.0.transparency_log,
        )))
    }

    fn pending_repins(&self) -> Option<Vec<maos_control::RepinRequestRow>> {
        self.0.repin.pending()
    }

    fn peer_pins(&self) -> Option<maos_control::PeerPinStatus> {
        self.0.repin.peer_pins()
    }

    /// Only the operator that accepted the task reads it; another operator's task, a peer's task,
    /// an unattributed legacy task and an unknown id are the same `None`. A store that cannot be
    /// read is the store's typed code, which the route answers 503: never "no such task".
    fn task_status(
        &self,
        principal: &OperatorPrincipal,
        task_id: &str,
    ) -> Result<Option<maos_control::TaskStatusRow>, String> {
        let actor_key = principal.key();
        let Some(tasks) = installed(&self.0.directed_tasks) else {
            return Ok(None);
        };
        let record = tasks.get(task_id).map_err(|error| {
            eprintln!("maos: GET task {task_id}: the task store could not be read ({error})");
            error.code().to_owned()
        })?;
        Ok(record
            .filter(|record| {
                record.origin == crate::directed_task::ORIGIN_DOOR && record.actor == actor_key
            })
            .map(|record| record.to_row()))
    }

    /// Story 23-5 — poll runs on the connection's own thread; the transport bounds it.
    fn a2a_poll(
        &self,
        principal: &OperatorPrincipal,
        peer: &str,
        task_id: &str,
    ) -> Option<OperatorOutcome> {
        let actor_key = principal.key();
        if !self.0.a2a_task_owned_by(peer, task_id, &actor_key) {
            return None;
        }
        Some(installed(&self.0.a2a_outbound)?.poll(peer, task_id))
    }

    /// Story 22-5 (AC1) — rows from ONE `scbs()` pass, each ledger cloned under its own lock;
    /// both guards are gone before the journal is read.
    fn agents(&self) -> Option<Vec<serde_json::Value>> {
        let mut rows: Vec<serde_json::Value> = {
            let scbs = self.0.scheduler.scbs();
            let guard = scbs.read().unwrap_or_else(|error| error.into_inner());
            guard
                .values()
                .map(|scb| {
                    let ledger = scb
                        .task_assignments_in_flight
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .clone();
                    serde_json::json!({
                        "id": scb.spirit_id,
                        "pid": scb.pid,
                        "state": format!("{:?}", scb.current_state()),
                        "form": form_of(scb.pid),
                        "originator": ledger.first().map(|t| &t.originator_spirit_id),
                        "task": ledger.first().map(|t| &t.task_id),
                        "more_tasks": ledger.len().saturating_sub(1),
                        "age_secs": null,
                        "spend": null,
                    })
                })
                .collect()
        };
        rows.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        let pids: Vec<u32> = rows
            .iter()
            .filter_map(|r| r["pid"].as_u64())
            .map(|p| p as u32)
            .collect();
        let vitals = self
            .0
            .audit_store_path
            .get()
            .map(|path| maos_audit::session::agent_vitals(path, self.0.boot_nonce, &pids));
        if let Some(Ok(vitals)) = vitals {
            let now_ns = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos() as u64);
            for (row, vital) in rows.iter_mut().zip(vitals) {
                row["age_secs"] = vital
                    .first_row_ns
                    .map(|ns| now_ns.saturating_sub(ns) / 1_000_000_000)
                    .into();
                row["spend"] = serde_json::json!({"in": vital.tokens_in, "out": vital.tokens_out});
            }
        }
        Some(rows)
    }

    /// Story 22-5 (AC2) — header-only rows of the Spirit's current boot, read through a
    /// fresh read-only connection; never the Transparency Log adapter, never a write.
    fn session(
        &self,
        spirit_id: &str,
        query: &maos_control::SessionQuery,
    ) -> Option<Result<serde_json::Value, String>> {
        let pid = self.0.scheduler.resolve_pid(spirit_id)?;
        let boot = self.0.scheduler.scbs().read().ok()?.get(&pid)?.boot_nonce;
        let Some(path) = self.0.audit_store_path.get() else {
            return Some(Err("the daemon names no audit store".into()));
        };
        let cursor = maos_audit::session::SessionCursor {
            after_rowid: query.after_rowid,
            after_decision: query.after_decision,
        };
        let classify = &maos_cli::subcommands::classify_halt_record;
        let rows = maos_audit::session::session_rows(
            path,
            boot,
            pid,
            spirit_id,
            cursor,
            query.limit,
            classify,
        );
        Some(rows.map_err(|error| error.to_string()).map(|rows| {
            serde_json::json!({
                "spirit_id": spirit_id,
                "pid": pid,
                "boot_nonce": boot.to_string(),
                "rows": rows,
            })
        }))
    }

    fn applied_revocations(&self) -> Vec<maos_control::RevocationRow> {
        let reports =
            self.0.crl_reports.lock().expect(
                "CRL report map: poisoned — a prior panic left import accounting inconsistent",
            );
        self.0
            .revocation_applier
            .list_applied()
            .into_iter()
            .map(|id| {
                let (matched_count, revoked_count) = reports.get(&id.0).copied().unwrap_or((0, 0));
                maos_control::RevocationRow {
                    // Hex, never the 32-integer array serde yields for a
                    // `CrlId` (D-16-1-X).
                    crl_id: hex::encode(id.0),
                    matched_count,
                    revoked_count,
                }
            })
            .collect()
    }
}

/// A root-installed hook, if any (poison-tolerant).
fn installed<T: Clone>(slot: &Mutex<Option<T>>) -> Option<T> {
    slot.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Story 23-5 (D-23-5-25 A) — the outbound A2A client as the door sees it. The implementation
/// (`a2a_outbound::A2aOutbound`, `online-adapters`) does the blocking card fetch,
/// verification and JSON-RPC call; it answers with the door's typed outcome.
pub trait A2aOutboundPort: Send + Sync + 'static {
    /// Fetch and verify the configured peer's card, then `SendMessage`.
    fn send(&self, peer: &str, text: &str) -> OperatorOutcome;
    /// Fetch and verify the card again, then `GetTask`.
    fn poll(&self, peer: &str, task_id: &str) -> OperatorOutcome;
}

/// One outbound card fetch's verdict (D-23-5-24 A: one row per fetch).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct A2aCardVerdict {
    pub peer: String,
    /// The thumbprint of the key that verified; `None` when no signature verified.
    pub kid: Option<String>,
    /// A stable `[a-z0-9_]` code (`verified`, `card_signature_invalid`, ...).
    pub verdict: &'static str,
}

/// One row of an outbound card fetch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum A2aCardRow {
    /// A verified card that is not the last one seen and did not raise the floor, by its digest.
    Change {
        peer: String,
        kid: String,
        card_sha256: String,
    },
    Verdict(A2aCardVerdict),
}

/// Where the outbound client writes its rows: one verdict per card fetch, and a change before it. `false` when the
/// row could not be written.
pub type A2aVerdictSink = Arc<dyn Fn(&A2aCardRow) -> bool + Send + Sync>;

impl OperatorDoor {
    /// Story 23-5 — install the outbound A2A client (the `a2a/send` verb and its poll).
    /// Uninstalled, send is a typed `a2a_outbound_unconfigured` and poll answers 404.
    pub fn set_a2a_outbound(&self, port: Arc<dyn A2aOutboundPort>) {
        *self
            .0
            .a2a_outbound
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(port);
    }

    /// Story 24.4 — bind an ADMITTED policy command to the incarnation its signal was attributed
    /// to. At execution (under the Spirit's lock) a changed PID, boot nonce or runtime
    /// publication refuses the command as `policy_target_replaced`; nothing runs against a
    /// successor. `no_upward_posture` additionally forbids a posture command from raising the
    /// posture the Spirit has when it runs.
    pub fn bind_policy_incarnation(
        &self,
        operation_id: &str,
        spirit_id: &str,
        incarnation: (u32, u64, u64),
        no_upward_posture: bool,
    ) {
        self.0
            .policy_bindings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(
                operation_id.to_owned(),
                PolicyBinding {
                    spirit_id: spirit_id.to_owned(),
                    pid: incarnation.0,
                    boot_nonce: incarnation.1,
                    generation: incarnation.2,
                    no_upward_posture,
                },
            );
    }

    /// Story 24.4 — drop the binding of a command withdrawn while still queued: it never ran, so
    /// nothing else would consume it.
    pub fn release_policy_binding(&self, operation_id: &str) {
        self.0
            .policy_bindings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(operation_id);
    }

    /// Story 24.4 — the Spirit's live `(pid, boot nonce, runtime publication)`.
    #[must_use]
    pub fn live_incarnation(&self, spirit_id: &str) -> Option<(u32, u64, u64)> {
        self.0.live_incarnation(spirit_id)
    }

    /// Story 24.4 — one typed containment row (`telemetry.event`, kernel origin) at the
    /// subject's PID: the intent names the outcome code and the receipt is typed JSON of ids and
    /// counters only. `Err` is a write failure; the caller keeps the outcome in its ledger.
    ///
    /// # Errors
    /// The Transparency Log write failed.
    pub fn journal_containment(
        &self,
        spirit_pid: u32,
        intent: &str,
        receipt: &[u8],
    ) -> Result<(), String> {
        let origin = maos_domain::invariants::i3::FrameOrigin::Kernel;
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.0.transparency_log.insert_frame_event(
                maos_kernel_core::iac::transparency_log::FrameKind::TelemetryEvent,
                spirit_pid,
                None,
                intent,
                receipt,
                origin,
            )
        }))
        .map(|_| ())
        .map_err(|_| "transparency log write failed".to_owned())
    }

    /// Story 24.5 — install the Host's collective digest producer. Uninstalled, the verb is a
    /// typed `collective_digest_unconfigured`.
    pub fn set_collective_digest(
        &self,
        port: Arc<dyn crate::collective_read_port::CollectiveDigestReadPort>,
    ) {
        *self
            .0
            .collective_digest
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(port);
    }

    /// Story 23-5 — the sink that journals one `telemetry.event` row per outbound card fetch:
    /// intent `a2a.card.<peer>:<verdict>`, receipt `{peer, kid, verdict}`. Peer names and
    /// verdict codes are operator-configured or fixed; no card byte is journaled.
    pub fn a2a_verdict_sink(&self) -> A2aVerdictSink {
        let log = Arc::clone(&self.0.transparency_log);
        Arc::new(move |row: &A2aCardRow| {
            let verdict = match row {
                A2aCardRow::Change {
                    peer,
                    kid,
                    card_sha256,
                } => {
                    let change = serde_json::json!({
                        "peer": peer, "kid": kid, "card_sha256": card_sha256,
                    });
                    return log
                        .try_append_telemetry_event(
                            "a2a.card_change",
                            None,
                            change.to_string().as_bytes(),
                        )
                        .is_ok();
                }
                A2aCardRow::Verdict(verdict) => verdict,
            };
            #[derive(serde::Serialize)]
            struct Receipt<'a> {
                peer: &'a str,
                kid: Option<&'a str>,
                verdict: &'a str,
            }
            let receipt = serde_json::to_vec(&Receipt {
                peer: &verdict.peer,
                kid: verdict.kid.as_deref(),
                verdict: verdict.verdict,
            })
            .unwrap_or_default();
            let intent = format!("a2a.card.{}:{}", verdict.peer, verdict.verdict);
            log.try_append_telemetry_event(&intent, None, &receipt)
                .is_ok()
        })
    }
}

/// A stable machine label per command for the completion row's intent.
fn command_verb(command: &OperatorCommand) -> &'static str {
    match command {
        OperatorCommand::Start { .. } => "start",
        OperatorCommand::Pause { .. } => "pause",
        OperatorCommand::Resume { .. } => "resume",
        OperatorCommand::Unload { .. } => "unload",
        OperatorCommand::QuarantineRelease { .. } => "quarantine-release",
        OperatorCommand::Posture { .. } => "posture",
        OperatorCommand::Upgrade { .. } => "upgrade",
        OperatorCommand::HotSwapPrecheck { .. } => "hot-swap-precheck",
        OperatorCommand::Uninstall { .. } => "uninstall",
        OperatorCommand::ResolveHalt { .. } => "halt-resolve",
        OperatorCommand::OrchestratorEnqueue { .. } => "orchestrator",
        // Story 19-2 — `operator.orchestrator-recall.<op>:<outcome>` and
        // `operator.spirit-pick.<op>:<outcome>`.
        OperatorCommand::OrchestratorRecall { .. } => "orchestrator-recall",
        OperatorCommand::OptionPick { .. } => "spirit-pick",
        // Story 22-4 — `operator.ask.<operation_id>:<outcome>`; the receipt names the task.
        OperatorCommand::Ask { .. } => "ask",
        OperatorCommand::RevokeToken { .. } => "revoke-token",
        OperatorCommand::ImportRevocations { .. } => "revocations-import",
        OperatorCommand::ForgetMemory { .. } => "forget",
        OperatorCommand::ReleaseLegalHold { .. } => "legal-hold-release",
        OperatorCommand::AuditRotate => "audit-rotate",
        OperatorCommand::AuditExportEvidence { .. } => "audit-export-evidence",
        OperatorCommand::AuditInclusionProof { .. } => "audit-inclusion-proof",
        OperatorCommand::AdmitGovernanceSchema { .. } => "governance-admit",
        OperatorCommand::SkillDecision { .. } => "skill-decision",
        // Story 19-7 — the completion row reads
        // `operator.a2a-repin.<operation_id>:<outcome>`.
        OperatorCommand::RepinDecision { .. } => "a2a-repin",
        OperatorCommand::A2aSend { .. } => "a2a-send",
        OperatorCommand::ApprovalDecision { .. } => "approval-decision",
        OperatorCommand::BudgetOverride { .. } => "budget-override",
        OperatorCommand::CollectiveDigestRead { .. } => "collective-digest-read",
        // ⚠ Not cosmetic. This is the machine label written into the
        // completion TL row's intent as
        // `operator.{verb}.{operation_id}:{outcome}` — it is what the audit
        // record says the operator did. The compiler proves the arm exists;
        // nothing proves the label is right, so AC4 asserts the row reads
        // `operator.load.<operation_id>:completed`.
        OperatorCommand::Load { .. } => "load",
    }
}

pub fn skill_serialization() -> Arc<Mutex<()>> {
    static LOCK: std::sync::LazyLock<Arc<Mutex<()>>> =
        std::sync::LazyLock::new(|| Arc::new(Mutex::new(())));
    Arc::clone(&LOCK)
}

/// Shared door list/show/decide path, serialized against live Spirit submissions.
pub fn skill_operation(
    log: &maos_iac::adapter::transparency_log::TransparencyLogAdapter,
    entry: Option<&str>,
    decision: Option<(bool, &str)>,
    roots: &[String],
) -> OperatorOutcome {
    use maos_cli::subcommands::{apply_skill_decision, skill_entries, SkillDecisionError};
    use maos_skill::SkillQueueStore;
    let serialization = skill_serialization();
    let _guard = match serialization.lock() {
        Ok(guard) => guard,
        Err(error) => {
            return OperatorOutcome::Failed {
                code: "skill_serialization".into(),
                detail: error.to_string(),
            }
        }
    };
    let result = (|| -> Result<serde_json::Value, SkillDecisionError> {
        let store = maos_skill::LocalFsSkillQueueStore::new()?;
        // The one-time legacy migration writes an approval row and moves the queue: it runs
        // only under a decision (admitted through the policy), never for a read.
        if decision.is_some() {
            store.migrate_legacy(|row| {
                log.insert_approval_decision(row).map_err(|e| e.to_string())
            })?;
        }
        let roots = if roots.is_empty() {
            maos_skill::default_search_path()
        } else {
            roots.iter().map(PathBuf::from).collect()
        };
        let discovered = maos_skill::discover_skills_detailed(&roots);
        let approvals = log
            .query_approvals(None)
            .map_err(|e| SkillDecisionError::Journal(e.to_string()))?;
        let mut queue = skill_entries(&discovered.discovered, store.load()?, &approvals)?;
        if let Some((approve, actor)) = decision {
            let directory = std::env::var_os("HOME")
                .filter(|h| !h.is_empty())
                .map(|h| PathBuf::from(h).join(".maos/skills"));
            apply_skill_decision(
                &mut queue,
                &store,
                entry.unwrap_or(""),
                approve,
                actor,
                directory.as_deref(),
                |row| log.insert_approval_decision(row).map_err(|e| e.to_string()),
            )?;
        }
        let value = match entry {
            Some(id) => maos_cli::subcommands::skill_json(queue.show(id)?),
            None => maos_cli::subcommands::skill_json(queue.entries()),
        };
        value.map_err(|e| SkillDecisionError::Store(e.into()))
    })();
    match result {
        Ok(value) => OperatorOutcome::Completed(value),
        Err(SkillDecisionError::Queue(maos_skill::ESkillQueue::EntryNotFound)) => {
            OperatorOutcome::NotFound {
                code: "skill_entry_not_found".into(),
                detail: "unknown skill entry".into(),
            }
        }
        Err(SkillDecisionError::Queue(error)) => OperatorOutcome::Conflict {
            code: "skill_queue_refused".into(),
            detail: error.to_string(),
        },
        Err(error) => OperatorOutcome::Failed {
            code: "skill_decision_failed".into(),
            detail: error.to_string(),
        },
    }
}

/// 32-char hex → `[u8; 16]` (`TokenId`). Lowercase hex only — SQLite `hex()`
/// is uppercase and the client accepts lowercase only, so the door rejects
/// mixed case rather than silently accepting what the client cannot send.
fn parse_token_id_hex(s: &str) -> Result<[u8; 16], String> {
    if s.len() != 32 {
        return Err(format!("expected 32 hex chars, got {}", s.len()));
    }
    if !s
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("expected lowercase hex".into());
    }
    let mut out = [0u8; 16];
    for (index, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&s[index * 2..index * 2 + 2], 16)
            .map_err(|error| format!("invalid hex at byte {index}: {error}"))?;
    }
    Ok(out)
}

/// Extract `[class] name/version` (or legacy `[spirit]`) from a target
/// manifest, mirroring `enforce_vetted_upgrade_precondition`'s extraction.
fn manifest_class_identity(root: &toml::Table) -> Result<(String, String), String> {
    let section = root
        .get("class")
        .or_else(|| root.get("spirit"))
        .ok_or_else(|| "upgrade target manifest lacks [class] or [spirit]".to_string())?;
    let name = section
        .get("name")
        .and_then(toml::Value::as_str)
        .ok_or_else(|| "upgrade target manifest lacks string name".to_string())?;
    let version = section
        .get("version")
        .and_then(toml::Value::as_str)
        .ok_or_else(|| "upgrade target manifest lacks string version".to_string())?;
    Ok((name.to_string(), version.to_string()))
}

// ─────────────────────────────────────────────────────────────────────────────
// D-16-1-D — the store lock set.
//
// `flock` on the store DIRECTORIES' own handles. No lock file is ever created:
// a `.lock` file inside a store directory would change the file counts
// `erasure_uninstall_13_5b` asserts, and a shared parent (`/tmp` named through
// `MAOS_AUDIT_DB`) would yield a foreign-owned lock file. The set is taken
// before ANY store is opened, all-or-nothing, deduplicated by `(dev, ino)`
// (canonical paths miss bind-mount aliases, and a second `LOCK_EX` on the same
// inode from a second handle fails against the process's own first lock).
// ─────────────────────────────────────────────────────────────────────────────

/// Which flavor of boot is acquiring the set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreLockRole {
    /// A root that keeps the stores open (`maos run`, `maos shell`,
    /// `MAOS_ONE_SHOT=cohort-a2a-daemon` and every other composition-root
    /// boot): `LOCK_SH`.
    RootShared,
    /// An offline durable one-shot child (`forget`, `uninstall`,
    /// `legal-hold-release`, `governance-admit`): `LOCK_EX`. It must be the
    /// ONLY process touching the stores, because it erases.
    OfflineExclusive,
}

#[derive(Debug)]
pub enum StoreLockError {
    /// `flock` failed for any reason other than `EWOULDBLOCK` — NFS `EBADF`
    /// (a `LOCK_EX` needs a writable handle a directory cannot have),
    /// `EACCES`, a `mkdir` failure. Typed 78; network filesystems are
    /// unsupported for the offline arm and roots refuse to boot unlocked.
    LockUnavailable {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The exclusive child found the set held after its 500 ms retry: typed
    /// 69 `StoreInUse`. A neutral name on purpose — `flock` cannot tell a
    /// door-less daemon from a second offline child.
    StoreInUse { path: PathBuf },
    /// A root found `LOCK_EX` held after its 500 ms retry: typed 69
    /// `OfflineOperationInProgress`.
    OfflineOperationInProgress { path: PathBuf },
}

/// The acquired set. `Drop` unlocks and closes, so the handles are released on
/// process exit AND on the SIGTERM teardown path, and `std::fs::File::open`
/// opened them with `O_CLOEXEC` so no spawned child ever inherits one.
pub struct StoreLockSet {
    entries: Vec<(PathBuf, std::fs::File)>,
}

impl StoreLockSet {
    /// The locked directories, sorted — the list the offline child prints.
    pub fn locked_paths(&self) -> Vec<PathBuf> {
        self.entries.iter().map(|(path, _)| path.clone()).collect()
    }

    /// The lock set's OWN open handle for the store directory `dir` names, matched by the
    /// `(device, inode)` the handle itself reports (never by comparing path text). `None` when
    /// `dir` is not a directory this set holds: the directory was replaced or is not a store
    /// the process locked, so a caller must refuse rather than reopen a pathname.
    #[cfg(unix)]
    pub fn held_dir(&self, dir: &Path) -> Option<&std::fs::File> {
        use std::os::unix::fs::MetadataExt;
        let wanted = std::fs::metadata(dir).ok()?;
        if !wanted.is_dir() {
            return None;
        }
        self.entries.iter().map(|(_, file)| file).find(|file| {
            file.metadata()
                .is_ok_and(|held| held.dev() == wanted.dev() && held.ino() == wanted.ino())
        })
    }

    /// Non-unix twin: the set cannot be acquired there, so no handle is ever held.
    #[cfg(not(unix))]
    pub fn held_dir(&self, _dir: &Path) -> Option<&std::fs::File> {
        None
    }
}

#[cfg(unix)]
impl Drop for StoreLockSet {
    fn drop(&mut self) {
        use rustix::fs::FlockOperation;
        for (_, file) in self.entries.iter() {
            let _ = rustix::fs::flock(file, FlockOperation::Unlock);
        }
    }
}

#[cfg(not(unix))]
impl Drop for StoreLockSet {
    fn drop(&mut self) {}
}

/// Resolve and acquire the store lock set, all-or-nothing.
///
/// `audit_db_path` is the TENANT-resolved Transparency Log path
/// (`resolved_transparency_log_path()` — it reads env and validates, it opens
/// no store). Every other member is resolved by its existing `maos_audit`
/// resolver; none are re-implemented here.
pub fn acquire_store_lock_set(
    audit_db_path: &Path,
    role: StoreLockRole,
) -> Result<StoreLockSet, StoreLockError> {
    acquire_store_lock_set_with(audit_db_path, role, true)
}

/// [`acquire_store_lock_set`] that creates NOTHING: a store directory that does not exist is
/// skipped rather than made. For the direct one-shot children, which authenticate before they
/// change the filesystem.
pub fn acquire_existing_store_lock_set(
    audit_db_path: &Path,
    role: StoreLockRole,
) -> Result<StoreLockSet, StoreLockError> {
    acquire_store_lock_set_with(audit_db_path, role, false)
}

fn acquire_store_lock_set_with(
    audit_db_path: &Path,
    role: StoreLockRole,
    create_missing: bool,
) -> Result<StoreLockSet, StoreLockError> {
    #[cfg(not(unix))]
    {
        let _ = (audit_db_path, role, create_missing);
        return Err(StoreLockError::LockUnavailable {
            path: PathBuf::from("/"),
            source: std::io::Error::other("store locking requires a unix platform"),
        });
    }

    #[cfg(unix)]
    {
        use rustix::fs::FlockOperation;
        use std::os::unix::fs::DirBuilderExt;

        let store_dir = |path: &Path| -> PathBuf {
            let resolved = if path.exists() {
                std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
            } else {
                path.to_path_buf()
            };
            match resolved.parent() {
                Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
                // A bare file name resolves against the cwd, so the store's
                // directory IS the cwd.
                _ => PathBuf::from("."),
            }
        };

        // 1. Resolve candidates by the EXISTING resolvers.
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(home) = maos_domain::operator_door::maos_home().map_err(|error| {
            StoreLockError::LockUnavailable {
                path: PathBuf::from("MAOS_HOME"),
                source: std::io::Error::new(std::io::ErrorKind::InvalidInput, error),
            }
        })? {
            candidates.push(home);
        }
        candidates.push(store_dir(audit_db_path));
        candidates.push(store_dir(&maos_audit::default_transparency_log_path()));
        candidates.push(maos_audit::default_memory_root());
        candidates.push(store_dir(&maos_audit::default_journal_path()));
        candidates.push(maos_audit::default_erasure_proofs_dir());
        candidates.push(maos_audit::default_archive_dir());

        // 2. A path that exists as a NON-directory locks its parent
        //    (`erasure_uninstall_13_5b` plants such a file to force exit 5,
        //    which must survive), then create what is missing — mode 0700 for
        //    every component (boot's default `create_dir_all` is 0755, and
        //    any uid that can open a store directory can hold a lock on it).
        //    The proofs dir is created here ahead of its lazy first use.
        let mut resolved: Vec<PathBuf> = Vec::with_capacity(candidates.len());
        for candidate in candidates {
            // `metadata` follows a directory symlink; canonicalization below
            // then locks the target inode rather than the alias's parent.
            let target = match std::fs::metadata(&candidate) {
                Ok(meta) if !meta.is_dir() => candidate
                    .parent()
                    .map(|parent| parent.to_path_buf())
                    .unwrap_or_else(|| PathBuf::from(".")),
                _ => candidate,
            };
            // A non-creating acquisition (the direct one-shot children, which must not change
            // the filesystem before the operator is admitted) locks what exists and skips the
            // rest: a store directory that does not exist cannot be a registered authority.
            if !create_missing && !target.is_dir() {
                continue;
            }
            if let Err(error) = std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&target)
            {
                if error.kind() != std::io::ErrorKind::AlreadyExists {
                    return Err(StoreLockError::LockUnavailable {
                        path: target,
                        source: error,
                    });
                }
            }
            let canonical = std::fs::canonicalize(&target).map_err(|error| {
                StoreLockError::LockUnavailable {
                    path: target,
                    source: error,
                }
            })?;
            resolved.push(canonical);
        }
        // Lock up to two ancestor levels as stable guards. Purge removes store
        // directories while it runs; their flock handles then refer to
        // unlinked inodes. Every root boot takes these same shared guards, so
        // the exclusive purge remains authoritative until process exit even
        // after a store path has been removed. Never lock the process-wide
        // temporary directory itself: independent homes created beneath it
        // must not serialize or report false StoreInUse contention.
        let temp_root = std::fs::canonicalize(std::env::temp_dir()).ok();
        let mut guards = Vec::new();
        for path in &resolved {
            let mut ancestor = path.parent();
            for _ in 0..2 {
                let Some(path) = ancestor.filter(|path| {
                    path != &Path::new("/") && temp_root.as_deref().is_none_or(|temp| path != &temp)
                }) else {
                    break;
                };
                guards.push(path.to_path_buf());
                ancestor = path.parent();
            }
        }
        resolved.extend(guards);
        resolved.sort();
        resolved.dedup();

        // Retry window: absorbs maosctl's momentary home probe and the boot
        // window of a concurrently starting root.
        let deadline = std::time::Instant::now() + Duration::from_millis(500);
        loop {
            // 3. Open every handle read-only (`O_CLOEXEC`), dedup by
            //    `(st_dev, st_ino)` of the OPEN HANDLE — canonical paths miss
            //    bind-mount aliases, and flocking the same inode twice from
            //    one process fails against itself.
            // `st_dev` is `dev_t` — u64 on Linux, i32 on macOS — so the key
            // uses the platform type, never a hard-coded u64.
            let mut opened: Vec<(PathBuf, std::fs::File, rustix::fs::Dev, u64)> = Vec::new();
            let mut identity: std::collections::BTreeSet<(rustix::fs::Dev, u64)> =
                std::collections::BTreeSet::new();
            for path in &resolved {
                let file =
                    std::fs::File::open(path).map_err(|error| StoreLockError::LockUnavailable {
                        path: path.clone(),
                        source: error,
                    })?;
                let stat =
                    rustix::fs::fstat(&file).map_err(|errno| StoreLockError::LockUnavailable {
                        path: path.clone(),
                        source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
                    })?;
                let key = (stat.st_dev, stat.st_ino);
                if identity.insert(key) {
                    opened.push((path.clone(), file, stat.st_dev, stat.st_ino));
                }
            }

            // 4. Lock in sorted-path order, all-or-nothing.
            let mut locked: Vec<(PathBuf, std::fs::File)> = Vec::new();
            let mut stale = false;
            let mut busy_path: Option<PathBuf> = None;
            let mut failure: Option<StoreLockError> = None;
            for (path, file, dev, ino) in opened {
                let operation = match role {
                    StoreLockRole::RootShared => FlockOperation::NonBlockingLockShared,
                    StoreLockRole::OfflineExclusive => FlockOperation::NonBlockingLockExclusive,
                };
                match rustix::fs::flock(&file, operation) {
                    Ok(()) => {
                        // `maos purge` may have unlinked and re-created the
                        // directory between open and lock: a stale handle
                        // must not be trusted. fstat(handle) must equal
                        // stat(path).
                        match rustix::fs::stat(&path) {
                            Ok(stat) if stat.st_dev == dev && stat.st_ino == ino => {
                                locked.push((path, file));
                            }
                            _ => {
                                stale = true;
                                break;
                            }
                        }
                    }
                    Err(errno) if errno == rustix::io::Errno::WOULDBLOCK => {
                        busy_path = Some(path);
                        break;
                    }
                    Err(errno) => {
                        failure = Some(StoreLockError::LockUnavailable {
                            path,
                            source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
                        });
                        break;
                    }
                }
            }
            if failure.is_none() && busy_path.is_none() && !stale {
                return Ok(StoreLockSet { entries: locked });
            }
            for (_, file) in locked.iter() {
                let _ = rustix::fs::flock(file, FlockOperation::Unlock);
            }
            if let Some(error) = failure {
                return Err(error);
            }
            if std::time::Instant::now() >= deadline {
                let path =
                    busy_path.unwrap_or_else(|| resolved.first().cloned().unwrap_or_default());
                return Err(match role {
                    StoreLockRole::RootShared => {
                        StoreLockError::OfflineOperationInProgress { path }
                    }
                    StoreLockRole::OfflineExclusive => StoreLockError::StoreInUse { path },
                });
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

/// Put what the scrubs said into the forget outcome an operator sees: frames scrubbed with no
/// evidence key (`scrub_unreceipted`, OD-13 A: the erasure happened and its receipt is missing),
/// a WAL truncate a reader still blocks (`scrub_wal_pending`), and the claim the erasure makes.
fn merge_scrub_report(
    body: &mut serde_json::Value,
    report: Option<&maos_iac::adapter::transparency_log::ScrubReport>,
) {
    let mut unreceipted: Vec<String> = body["scrub_unreceipted"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_str().map(str::to_owned))
        .collect();
    let mut pending = body["scrub_wal_pending"] == true;
    if let Some(report) = report {
        unreceipted.extend(report.scrub_unreceipted.iter().cloned());
        pending |= report.scrub_wal_pending;
    }
    unreceipted.sort_unstable();
    unreceipted.dedup();
    body["scrub_unreceipted"] = serde_json::json!(unreceipted);
    body["scrub_wal_pending"] = serde_json::json!(pending);
    // The cleanup of dead exporters' partial bundles ran where the scrub completed.
    if let Some(report) = report {
        body["export_partials_removed"] = serde_json::json!(report.export_partials_removed);
        if let Some(failed) = &report.export_partials_cleanup_failed {
            body["export_partials_cleanup_failed"] = serde_json::json!(failed);
        }
    }
    body["erasure_claim"] = serde_json::json!(maos_iac::adapter::transparency_log::ERASURE_CLAIM);
}

/// The report of a completed forget as it is stored: without the principal's id, at the top
/// level and in the receipt. A stored report keeps no way back to the person.
/// The stored copy of a forget report names no person (see the callers).
pub fn strip_forget_identity(report: &mut serde_json::Value) {
    // The objects keep their key order (`remove` would swap the last key into the hole). A replay
    // puts the id back into the slots it had; it is NOT the first answer byte for byte: the door
    // adds `principal_id` after the pump's body while the restore puts it after
    // `frame_sweep_status`, and `held_principal_ids` (other people the sweep met) is never
    // restored. The replay says what was done and whom it was done to, not the first body.
    fn without(object: &mut serde_json::Map<String, serde_json::Value>, drop: &[&str]) {
        let kept: Vec<_> = std::mem::take(object)
            .into_iter()
            .filter(|(key, _)| !drop.contains(&key.as_str()))
            .collect();
        object.extend(kept);
    }
    if let Some(object) = report.as_object_mut() {
        // Other people the sweep met: a principal under legal hold is not the one forgotten, and
        // the stored report names no one.
        without(object, &["principal_id", "held_principal_ids"]);
    }
    if let Some(receipt) = report
        .get_mut("forget")
        .and_then(|forget| forget.get_mut("receipt"))
        .and_then(serde_json::Value::as_object_mut)
    {
        without(receipt, &["principal_id"]);
    }
}

/// The inverse of [`strip_forget_identity`] for a replay: the caller's own id goes back into the
/// slots that the first answer had it in. A report stored in the old form already has it, and the
/// same value is written again.
fn restore_forget_identity(report: &mut serde_json::Value, principal: &str) {
    let id = serde_json::json!(principal);
    // The first answer keeps the id where the door put it: after the sweep status at the top
    // level, first in the receipt. The object keeps its order, so a replay is the same bytes.
    if let Some(object) = report.as_object_mut() {
        if !object.contains_key("principal_id") {
            let mut rebuilt = serde_json::Map::new();
            let mut placed = false;
            for (key, value) in std::mem::take(object) {
                let after = key == "frame_sweep_status";
                rebuilt.insert(key, value);
                if after {
                    rebuilt.insert("principal_id".into(), id.clone());
                    placed = true;
                }
            }
            if !placed {
                rebuilt.insert("principal_id".into(), id.clone());
            }
            *object = rebuilt;
        }
    }
    if let Some(receipt) = report
        .get_mut("forget")
        .and_then(|forget| forget.get_mut("receipt"))
        .and_then(serde_json::Value::as_object_mut)
    {
        if !receipt.contains_key("principal_id") {
            let mut rebuilt = serde_json::Map::new();
            rebuilt.insert("principal_id".into(), id);
            for (key, value) in std::mem::take(receipt) {
                rebuilt.insert(key, value);
            }
            *receipt = rebuilt;
        }
    }
}

#[cfg(test)]
mod forget_report_identity_tests {
    use super::{restore_forget_identity, strip_forget_identity};

    const WHO: &str = "user:dora";

    fn first_answer() -> serde_json::Value {
        serde_json::json!({
            "operation_id": "op-1", "replayed": false, "outcome": "erased", "terminal_code": 0,
            "frame_sweep_status": "complete", "principal_id": WHO,
            "forget": {"outcome": "Erased", "redacted_distillate_frame_ids": ["aa"],
                "receipt": {"principal_id": WHO, "deleted_entries": 2, "deleted_index_rows": 2,
                    "timestamp_ns": 7, "frame_id": [1,2,3]}},
        })
    }

    /// What the stored copy no longer says, and what a replay says again.
    #[test]
    fn a_stored_report_names_no_one_and_its_replay_equals_the_first_answer() {
        let first = first_answer();
        let mut stored = first.clone();
        strip_forget_identity(&mut stored);
        assert!(!stored.to_string().contains("dora"), "{stored}");
        let mut replay = stored;
        restore_forget_identity(&mut replay, WHO);
        assert_eq!(replay.to_string(), first.to_string(), "byte for byte");
    }

    /// A row written before the change holds the id; its replay is the same bytes as before.
    #[test]
    fn a_report_stored_in_the_old_form_replays_unchanged() {
        let old = first_answer();
        let mut replay = old.clone();
        restore_forget_identity(&mut replay, WHO);
        assert_eq!(replay.to_string(), old.to_string(), "byte for byte");
    }
}

#[cfg(test)]
mod scrub_report_tests {
    use super::merge_scrub_report;
    use maos_iac::adapter::transparency_log::ScrubReport;

    #[test]
    fn the_forget_outcome_carries_what_the_scrub_left_unsaid() {
        let mut body = serde_json::json!({"scrub_unreceipted":["bb"],"scrub_wal_pending":false});
        let report = ScrubReport {
            scrub_unreceipted: vec!["aa".into(), "bb".into()],
            scrub_wal_pending: true,
            export_partials_removed: 2,
            export_partials_cleanup_failed: Some("denied".into()),
        };
        merge_scrub_report(&mut body, Some(&report));
        assert_eq!(body["export_partials_removed"], 2);
        assert_eq!(body["export_partials_cleanup_failed"], "denied");
        assert_eq!(body["scrub_unreceipted"], serde_json::json!(["aa", "bb"]));
        assert_eq!(body["scrub_wal_pending"], true);
        assert!(body["erasure_claim"]
            .as_str()
            .is_some_and(|c| c.to_lowercase().contains("not claimed")));
        let mut clean = serde_json::json!({});
        merge_scrub_report(&mut clean, None);
        assert_eq!(clean["scrub_unreceipted"], serde_json::json!([]));
        assert_eq!(clean["scrub_wal_pending"], false);
    }
}
