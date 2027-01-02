#![cfg(feature = "network")]

//! Story 16-6 — the ONE admission path.
//!
//! Before this module, `maos run` carried the `load → admit → start` triple
//! twice over (the standalone arm and the topology loop) and the operator door
//! carried it nowhere: `maosctl` had no `load` verb at all. Adding one by
//! calling `SpiritSchedulerAdapter::load` from the door was never an option —
//! the daemon constructs its scheduler with `security_manager: None`, so the
//! kernel's own internal `admit_spirit` **never runs in the daemon** and a
//! door-side load would have admitted the Spirit not at a lower tier but not
//! at all. Every gate that matters lives in `maos-bin`. So it lives here,
//! once, and all three callers reach it.
//!
//! ## Order
//!
//! `provenance → load → admit → start`, which is the STANDALONE arm's order,
//! not the topology arm's. Topology ran model-provenance *after* admission, so
//! a provenance-refused Spirit had already been admitted at a real pid; it
//! also emitted `emit_vetter_key_event` on grant only, leaving an admission
//! rejection with no audit row at all. Both are resolved by re-pointing it
//! here.
//!
//! Admission runs **after** load and not before, on every path, because
//! capability mediation is keyed by pid and the pid does not exist until
//! `allocate_pid()` inside `load`. Admitting a placeholder pid would make
//! every live port fail closed.
//!
//! ## Rollback
//!
//! Because admission follows the load, a refusal leaves a Spirit loaded in the
//! scheduler and unadmitted. At HEAD `maos run` simply returned the error out
//! of `main` and the process exited, so nobody noticed; over a door the daemon
//! keeps serving and the leak is permanent. Every failure after the load is
//! therefore unwound through `scheduler.unload`, which is only possible at all
//! because this story added the kernel's `(Loaded, Unloaded)` arm. **The
//! partial-admission leak and the missing transition are the same defect seen
//! from two ends.**
//!
//! ## What this module must never touch
//!
//! The manifest-derived policy-scope table. `admission.rs` is enrolled in
//! the `SCANNED_SOURCE_FILES` roster that feeds the negative in
//! `tests/cohort_daemon_smoke_13_5c.rs`, and it is NOT whitelisted the way
//! `enterprise_pdp_runtime.rs` is — so that negative fails on the mere
//! mention of the table's name anywhere in this file, comments included.
//! Seeding or consuming it is `admit_spirit`'s job, not the caller's.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use maos_kernel_core::scheduler::control_block::{AnySpiritObj, SpiritManifestBundle};
use maos_kernel_core::scheduler::scheduler_loop::SpiritSchedulerAdapter;
use maos_kernel_core::security::manifest::{
    Budget, CapabilitiesRequired, ClassSection, EpistemicPolicySection,
    HaltProtocolCompatibilitySection, HotSwapManifestSection, LifecycleSection,
    MigratesFromSection, OnCrashSection, OnRevocationSection, OutputShape, Posture, PostureSection,
    ResourceCaps, SandboxConfig, SchedulesSection, SchedulingSection, SupervisionSection,
};
use maos_kernel_core::security::SecurityManagerAdapter;

/// Emit a `FrameKind::GovernanceEvent` with a `VetterKeyPayload` to the
/// Transparency Log. Consolidates the formerly copy-pasted emission blocks
/// (Story 9.3b review — VetterKey emission coverage).
///
/// Called on every admission, rejection, and rotation decision point so the
/// audit trail records the full trust-tier decision history.
pub fn emit_vetter_key_event(
    tl: &maos_kernel_core::iac::TransparencyLogAdapter,
    spirit_id: &str,
    version: &str,
    admitted: bool,
    effective_tier: &str,
    journal_note: &str,
) {
    // Fallback to epoch-zero when the system clock is before UNIX_EPOCH
    // (e.g. pre-epoch embedded / VM clocks). A zero timestamp is
    // preferable to a panic in a production governance-emission path
    // (Story 9.3b patch 2).
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or(std::time::Duration::ZERO)
        .as_nanos() as u64;
    let gov_payload = maos_domain::governance::GovernanceEventPayload {
        recorded_at_ns: now,
        effective_at_ns: now,
        event: maos_domain::governance::GovernanceEventKind::VetterKey(
            maos_domain::governance::VetterKeyPayload {
                spirit_id: spirit_id.to_owned(),
                version: version.to_owned(),
                admitted,
                effective_tier: effective_tier.to_owned(),
                journal_note: journal_note.to_owned(),
            },
        ),
    };
    let gov_bytes = match serde_json::to_vec(&gov_payload) {
        Ok(b) => b,
        // Near-infallible (serializing an internally-constructed governance
        // payload). On the impossible failure path, skip the TL write rather
        // than panic — this helper is best-effort governance logging.
        Err(_) => return,
    };
    let _token = tl.insert_frame_event(
        maos_kernel_core::iac::transparency_log::FrameKind::GovernanceEvent,
        0,
        None,
        if admitted {
            "governance:vetter-key-admission"
        } else {
            "governance:vetter-key-rejection"
        },
        &gov_bytes,
        maos_domain::invariants::i3::FrameOrigin::Kernel,
    );
}

/// Record the declaration before issuing a pid. This is not an admission grant.
pub fn emit_manifest_declaration_event(
    tl: &maos_kernel_core::iac::TransparencyLogAdapter,
    gated: &GatedManifest,
) -> Result<String, String> {
    use sha2::Digest;
    let attempt_id = ulid::Ulid::new().to_string();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or(std::time::Duration::ZERO)
        .as_nanos() as u64;
    let declared = [
        ("skills", gated.skills.is_some()),
        ("explanation_shape", gated.explanation_shape.is_some()),
        ("intent_promotion_set", gated.intent_promotion_set.is_some()),
        ("swap_invariants", gated.swap_invariants.is_some()),
    ];
    let payload = maos_domain::governance::GovernanceEventPayload {
        recorded_at_ns: now,
        effective_at_ns: now,
        event: maos_domain::governance::GovernanceEventKind::ManifestDeclaration(
            maos_domain::governance::ManifestDeclarationPayload {
                spirit_id: gated.spirit_id.clone(),
                attempt_id: attempt_id.clone(),
                outcome: "declared".into(),
                version: gated.class_section.version.clone(),
                manifest_sha256: maos_domain::governance::encode_declaration_bytes(
                    &sha2::Sha256::digest(gated.manifest_toml.as_bytes()).into(),
                ),
                publisher: gated
                    .publisher
                    .as_ref()
                    .map(maos_domain::governance::encode_declaration_bytes),
                declared: declared
                    .iter()
                    .filter(|(_, present)| *present)
                    .map(|(name, _)| (*name).to_owned())
                    .collect(),
                skill_ids: gated
                    .skills
                    .as_ref()
                    .map_or_else(Vec::new, |s| s.uses.clone()),
            },
        ),
    };
    let bytes = serde_json::to_vec(&payload).map_err(|error| error.to_string())?;
    tl.insert_frame_event(
        maos_kernel_core::iac::transparency_log::FrameKind::GovernanceEvent,
        0,
        None,
        "governance:manifest-declaration",
        &bytes,
        maos_domain::invariants::i3::FrameOrigin::Kernel,
    );
    Ok(attempt_id)
}

pub fn emit_manifest_declaration_outcome(
    tl: &maos_kernel_core::iac::TransparencyLogAdapter,
    attempt_id: &str,
    outcome: &str,
) {
    let payload = serde_json::json!({ "attempt_id": attempt_id, "outcome": outcome });
    tl.insert_frame_event(
        maos_kernel_core::iac::transparency_log::FrameKind::TelemetryEvent,
        0,
        None,
        "governance:manifest-declaration-outcome",
        payload.to_string().as_bytes(),
        maos_domain::invariants::i3::FrameOrigin::Kernel,
    );
}

/// Story 20-3c (FR62(b), D-20-3c-05 B) — journal an ABI-extension proposal or a
/// status change as a `GovernanceEvent` (kind 28), carrying `recorded_at` (now)
/// and the operator's `effective_at`. `maos_audit::load_ratification_frames`
/// reads the `Ratified` ones back; `maos audit query --kind governance` lists
/// them all.
pub fn emit_abi_extension_event(
    tl: &maos_kernel_core::iac::TransparencyLogAdapter,
    proposal: maos_domain::governance::AbiExtensionProposal,
    effective_at_ns: u64,
) -> Result<(), String> {
    let recorded_at_ns = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or(std::time::Duration::ZERO)
        .as_nanos() as u64;
    let bytes = serde_json::to_vec(&maos_domain::governance::GovernanceEventPayload {
        recorded_at_ns,
        effective_at_ns,
        event: maos_domain::governance::GovernanceEventKind::AbiExtension(proposal),
    })
    .map_err(|error| format!("abi-extension governance serialization failed: {error}"))?;
    let _token = tl.insert_frame_event(
        maos_kernel_core::iac::transparency_log::FrameKind::GovernanceEvent,
        0,
        None,
        "governance:abi-extension",
        &bytes,
        maos_domain::invariants::i3::FrameOrigin::Kernel,
    );
    Ok(())
}

/// Story 9.4b AC-6/D7 — the deploy-time accountable operator identity stamped on
/// every model-provenance governance event. Resolved from
/// `MAOS_DEPLOYMENT_OPERATOR_ID`, defaulting to a stable single-operator
/// sentinel for v1.0 deployments (the ONLY persisted-record tenancy reservation).
fn deployment_operator_id() -> String {
    std::env::var("MAOS_DEPLOYMENT_OPERATOR_ID")
        .unwrap_or_else(|_| "maos.deployment.operator.default".to_string())
}

/// Story 9.4b AC-6 — resolve the model-provenance admission policy from the
/// operator environment. Defaults are AC-11 safe (provenance optional, no
/// staleness window) so pre-v3 / non-covered manifests stay admissible.
pub fn resolve_model_provenance_policy() -> maos_registry::admission::ModelProvenancePolicy {
    let require = std::env::var("MAOS_REQUIRE_MODEL_PROVENANCE")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    let max_age_secs = std::env::var("MAOS_MODEL_PROVENANCE_MAX_AGE_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok());
    let now_unix_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    maos_registry::admission::ModelProvenancePolicy {
        require,
        max_age_secs,
        now_unix_secs,
    }
}

/// Story 9.4b AC-6 (D6/D7) — emit a `FrameKind::GovernanceEvent` carrying a
/// `ModelProvenancePayload` to the Transparency Log. Records the provenance
/// triple bound to schema-identity + content-hash with the constant
/// `deployment_operator_id` — SCHEMA identity only, zero claim-instance ids, so
/// it stays out of the GDPR forget cascade (D5). Queryable via
/// `maosctl audit query --kind governance`.
pub fn emit_model_provenance_event(
    tl: &maos_kernel_core::iac::TransparencyLogAdapter,
    rec: &maos_registry::admission::ModelProvenanceRecord,
) -> Result<(), String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or(std::time::Duration::ZERO)
        .as_nanos() as u64;
    let gov_payload = maos_domain::governance::GovernanceEventPayload {
        recorded_at_ns: now,
        effective_at_ns: now,
        event: maos_domain::governance::GovernanceEventKind::ModelProvenance(
            maos_domain::governance::ModelProvenancePayload {
                schema_id: maos_domain::governance::MODEL_PROVENANCE_SCHEMA_ID.to_string(),
                schema_content_hash: rec.content_hash.clone(),
                deployment_operator_id: deployment_operator_id(),
                covered_model_id: rec.covered_model_id.clone(),
                training_data_lineage: rec.training_data_lineage.clone(),
                last_eval_timestamp: rec.last_eval_timestamp.clone(),
                version: 1,
            },
        ),
    };
    let gov_bytes = serde_json::to_vec(&gov_payload).map_err(|e| {
        format!("model-provenance governance serialization failed (fail-closed): {e}")
    })?;
    let _token = tl.insert_frame_event(
        maos_kernel_core::iac::transparency_log::FrameKind::GovernanceEvent,
        0,
        None,
        "governance:model-provenance-admission",
        &gov_bytes,
        maos_domain::invariants::i3::FrameOrigin::Kernel,
    );
    Ok(())
}

/// Why a load was refused, as a typed outcome rather than a bare non-zero —
/// one variant per gate `maos run` applies (§2b), so "one refusal vector per
/// gate" is discharged by exhaustiveness.
///
/// The manifest's `[sandbox] tier` never SELECTS the effective tier (admission
/// admits at `SandboxTier::DEFAULT_FLOOR`), but it must honestly name the
/// form's boundary: `rust-inproc` declares `T0`; `wasm-component` declares
/// `T2`. The latter is parsed through every remaining section before a
/// compile-time engine refusal. The default build launches a supported component
/// through the T2 runner; an explicitly engine-free build refuses it.
#[derive(Debug, Clone)]
pub enum AdmissionRefusal {
    /// Gate 1 — the manifest file could not be read.
    ManifestUnreadable { detail: String },
    /// Gate 2 — the manifest is not well-formed TOML.
    ManifestParse { detail: String },
    /// Gate 3 — `[cli_wrapper]` and `[class]` are mutually exclusive
    /// (architecture §6.7, `EManifestSchemaConflict`).
    CliWrapperClassConflict,
    /// Gate 3b — a `[cli_wrapper]` manifest has no class to load. Worker
    /// manifests are `maos run`'s business, not the door's.
    CliWrapperUnsupported,
    /// Gate 4 — `[class]` is absent or does not parse.
    ClassSection { detail: String },
    /// Gate 5 — a non-WASM class name is not one of the nine compiled into
    /// this binary. `rust-inproc` means first-party compiled-in (ADR-060).
    UnknownClass { name: String },
    /// Gate 6 — `rust-inproc` is compiled into this process and declares T0.
    RustInprocRequiresT0 {
        tier: maos_domain::invariants::i9::SandboxTier,
    },
    /// Gate 6 — a WASM component runs through the T2 process boundary.
    WasmComponentRequiresT2 {
        tier: maos_domain::invariants::i9::SandboxTier,
    },
    /// Story 38.1 — a valid `container` package: this Host cannot launch a foreign agent yet.
    ContainerUnsupported,
    /// Last gate — the published default build omits the WASM engine.
    WasmEngineOff,
    /// A WASM-capable build on a platform with no held-artifact handoff to the sandboxed runner.
    /// Distinct from [`Self::WasmEngineOff`]: the engine is compiled in, the transport is absent.
    WasmTransportUnsupported { detail: String },
    /// The selected composition surface has no spawned-session implementation.
    SpawnedSurfaceUnsupported { surface: &'static str },
    /// Gates 6 and 7 — a declared section did not parse.
    SectionParse {
        section: &'static str,
        detail: String,
    },
    /// Gate 8 — model-provenance admission (FR62).
    ModelProvenance { detail: String },
    /// Story 35.4 (AD-19) — `budget_refusal = "refuse"` and the policy has no entry for this
    /// subject (a Spirit id).
    BudgetAbsent { subject: String },
    /// Story 38.8 — a WASM guest declares a tool this Host cannot offer it.
    GuestTool { tool: String, code: &'static str },
    /// The scheduler already holds this `spirit_id`; this is a state conflict,
    /// not a generic loader failure.
    AlreadyLoaded { spirit_id: String },
    /// The class-specific constructor could not build the requested Spirit.
    ClassBuild { detail: String },
    /// Mira and Researcher require their synchronous epistemic halt port.
    EpistemicPortRequired { detail: String },
    /// The scheduler refused the load for a reason other than duplicate id.
    Load { detail: String },
    /// Gate 11 — `SecurityManagerAdapter::admit_spirit` refused. Carries the
    /// ABI-window refusals (`EAbiTooOld` / `EAbiTooNew`, the NFR-Maint-9
    /// surface), `EClassRequired` and `ESubstrateTooOld`.
    Admission { detail: String },
    /// `on_start` failed, or the Spirit could not be started.
    Start { detail: String },
    /// Story 19-5 (D-19-5-05 A) — ADR-020 / FR11 `EMigratorMissing`: an
    /// archived predecessor of this `spirit_id` is cross-major to the
    /// successor and `[migrates_from]` names none of it. Refused by the
    /// daemon's admission chokepoint (`load_admit_start`), not by
    /// `maos-kernel-core`, before a pid is allocated.
    MigratorMissing {
        spirit_id: String,
        archived_version: String,
        successor_version: String,
    },
    /// The selected provider is undeclared, unregistered, or its model assertion differs.
    ProviderUnavailable { provider: String },
    /// The root's exact configured base URL does not satisfy the manifest.
    EndpointPinMismatch { provider: String },
    /// S1 (Q6) — a manifest pins a model the root does not admit for that provider.
    ModelNotAdmitted { provider: String, model: String },
    /// Fallback would require authority the primary token does not carry.
    FallbackUnsupported,
    /// Declared skill is not available and operator-admitted.
    SkillUnavailable { skill: String },
    /// A declared skill requires an undeclared action.
    SkillEscalation { skill: String },
    /// `[[schedule]]` declares more entries than the per-manifest cap (AC8.7).
    ScheduleEntryLimit { limit: usize, actual: usize },
    /// `[[schedule]]` payloads decode to more than the per-manifest total cap (AC8.7).
    ScheduleDecodedBytesLimit { limit: usize, actual: usize },
    /// Story 22-9 — `[consent.recall]` names a recipient id the Host does not know.
    ConsentRecipientUnknown { recipient: String },
    /// Story 22-9 — an installed package's publisher is not the durable pin's.
    InstalledPublisherMismatch { detail: String },
    /// Story 35.6 — no operator-anchored publisher key names an installed Spirit.
    InstalledPublisherUnanchored { detail: String },
}

impl AdmissionRefusal {
    /// A registry verification failure: a platform with no held-component handoff is its own
    /// typed refusal, any other failure a plain admission refusal.
    pub fn from_registry_error(error: &(dyn std::error::Error + Send + Sync + 'static)) -> Self {
        let detail = error.to_string();
        if error.is::<maos_registry::install::HeldComponentUnsupported>() {
            Self::WasmTransportUnsupported { detail }
        } else {
            Self::Admission { detail }
        }
    }

    /// The stable machine code the door reports and the operator greps for.
    pub fn code(&self) -> &'static str {
        match self {
            Self::ManifestUnreadable { .. } => "manifest_unreadable",
            Self::ManifestParse { .. } => "manifest_parse_failed",
            Self::CliWrapperClassConflict => "manifest_schema_conflict",
            Self::CliWrapperUnsupported => "cli_wrapper_unsupported",
            Self::ClassSection { .. } => "class_section_invalid",
            Self::UnknownClass { .. } => "unknown_spirit_class",
            Self::RustInprocRequiresT0 { .. } => "rust_inproc_requires_t0",
            Self::WasmComponentRequiresT2 { .. } => "wasm_component_requires_t2",
            Self::ContainerUnsupported => "container_unsupported",
            Self::WasmEngineOff => "wasm_engine_off",
            Self::WasmTransportUnsupported { .. } => "wasm_transport_unsupported",
            Self::SpawnedSurfaceUnsupported { .. } => "spawned_surface_unsupported",
            Self::SectionParse { .. } => "manifest_section_invalid",
            Self::ModelProvenance { .. } => "model_provenance_refused",
            Self::BudgetAbsent { .. } => crate::budget_gate::CODE_ABSENT,
            Self::GuestTool { code, .. } => code,
            Self::AlreadyLoaded { .. } => "already_loaded",
            Self::ClassBuild { .. } => "class_build_failed",
            Self::EpistemicPortRequired { .. } => "epistemic_port_required",
            Self::Load { .. } => "load_refused",
            Self::Admission { .. } => "admission_refused",
            Self::Start { .. } => "start_failed",
            Self::MigratorMissing { .. } => "migrator_missing",
            Self::ProviderUnavailable { .. } => "provider_unavailable",
            Self::EndpointPinMismatch { .. } => "endpoint_pin_mismatch",
            Self::ModelNotAdmitted { .. } => "model_not_admitted",
            Self::FallbackUnsupported => "fallback_unsupported",
            Self::SkillUnavailable { .. } => "skill_unavailable",
            Self::SkillEscalation { .. } => "skill_escalation",
            Self::ScheduleEntryLimit { .. } => "schedule_entry_limit",
            Self::ScheduleDecodedBytesLimit { .. } => "schedule_decoded_bytes_limit",
            Self::ConsentRecipientUnknown { .. } => "consent_recipient_unknown",
            // maos-control: installed_publisher_pin
            Self::InstalledPublisherMismatch { .. } => "installed_publisher_mismatch",
            Self::InstalledPublisherUnanchored { .. } => "installed_publisher_unanchored",
        }
    }

    /// True when the scheduler already holds this `spirit_id`. The door turns
    /// this into a `409`, distinct from every other refusal's `400`.
    pub fn is_already_loaded(&self) -> bool {
        matches!(self, Self::AlreadyLoaded { .. })
    }
}

/// The longest manifest-supplied identifier a refusal message echoes: the cap
/// `provider.complete` entries already carry. `[providers].primary.model_id` is
/// uncapped, so its echo is bounded here.
const ECHOED_ID_LIMIT: usize = 128;

/// A manifest-supplied identifier made safe to print: at most [`ECHOED_ID_LIMIT`]
/// characters (an ellipsis marks a cut) with control characters escaped.
fn echoed(value: &str) -> String {
    let mut out = String::with_capacity(value.len().min(ECHOED_ID_LIMIT + 3));
    for (index, c) in value.chars().enumerate() {
        if index == ECHOED_ID_LIMIT {
            out.push('…');
            break;
        }
        if c.is_control() {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

impl std::fmt::Display for AdmissionRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ManifestUnreadable { detail } => write!(f, "manifest unreadable: {detail}"),
            Self::ManifestParse { detail } => write!(f, "manifest is not valid TOML: {detail}"),
            Self::CliWrapperClassConflict => f.write_str(
                "manifest declares both [cli_wrapper] and [class] — mutually exclusive \
                 (architecture §6.7, EManifestSchemaConflict)",
            ),
            Self::CliWrapperUnsupported => f.write_str(
                "[cli_wrapper] manifests declare no Spirit class and cannot be loaded over \
                 the operator door",
            ),
            Self::ClassSection { detail } => write!(f, "[class] section: {detail}"),
            Self::UnknownClass { name } => write!(
                f,
                "unknown Spirit class '{name}' (known: {}) — `rust-inproc` admits \
                 first-party classes compiled into this binary only (ADR-060)",
                KNOWN_CLASS_NAMES.join(", ")
            ),
            Self::RustInprocRequiresT0 { tier } => {
                write!(f, "rust-inproc requires sandbox tier T0, got {tier}")
            }
            Self::WasmComponentRequiresT2 { tier } => {
                write!(
                    f,
                    "wasm_component_requires_t2: wasm-component requires sandbox tier T2, got {tier}"
                )
            }
            Self::ContainerUnsupported => f.write_str(
                "container_unsupported: this Host cannot launch a container agent yet",
            ),
            Self::WasmEngineOff => f.write_str(
                "wasm_engine_off: this MAOS build omits the WASM engine; \
                 use the default MAOS build on a supported host",
            ),
            Self::WasmTransportUnsupported { detail } => {
                write!(f, "wasm_transport_unsupported: {detail}")
            }
            Self::SpawnedSurfaceUnsupported { surface } => write!(
                f,
                "spawned_surface_unsupported: {surface} supports only rust-inproc Spirits",
            ),
            Self::SectionParse { section, detail } => {
                write!(f, "[{section}] section: {detail}")
            }
            Self::ModelProvenance { detail } => {
                write!(f, "model-provenance admission failed: {detail}")
            }
            Self::BudgetAbsent { subject } => write!(
                f,
                "{}: '{}' has no budget entry and budget_refusal is refuse",
                crate::budget_gate::CODE_ABSENT,
                echoed(subject)
            ),
            Self::GuestTool { tool, code } => write!(
                f,
                "{code}: [host.foreign_tools] does not offer the declared tool '{}'",
                echoed(tool)
            ),
            Self::AlreadyLoaded { spirit_id } => write!(f, "spirit already loaded: {spirit_id}"),
            Self::ClassBuild { detail } => write!(f, "Spirit class construction failed: {detail}"),
            Self::EpistemicPortRequired { detail } => {
                write!(f, "epistemic halt port required: {detail}")
            }
            Self::Load { detail } => write!(f, "scheduler refused the load: {detail}"),
            Self::Admission { detail } => write!(f, "admission rejected: {detail}"),
            Self::Start { detail } => write!(f, "start failed: {detail}"),
            Self::MigratorMissing {
                spirit_id,
                archived_version,
                successor_version,
            } => write!(
                f,
                "migrator_missing: EMigratorMissing — archived predecessor '{spirit_id}' \
                 v{archived_version} is cross-major to v{successor_version} and \
                 [migrates_from] names no pattern matching it (ADR-020 / FR11, refused at \
                 the daemon's admission chokepoint)"
            ),
            Self::ProviderUnavailable { provider } => write!(f, "provider_unavailable: '{provider}' is undeclared, unregistered, or its model assertion differs"),
            Self::EndpointPinMismatch { provider } => write!(f, "endpoint_pin_mismatch: '{provider}' does not match the configured endpoint"),
            Self::ModelNotAdmitted { provider, model } => write!(f, "model_not_admitted: '{}' does not admit the pinned model '{}'", echoed(provider), echoed(model)),
            Self::FallbackUnsupported => f.write_str("fallback_unsupported: a primary token cannot authorise fallback providers"),
            Self::SkillUnavailable { skill } => write!(f, "skill_unavailable: {skill}"),
            Self::SkillEscalation { skill } => write!(f, "skill_escalation: {skill}"),
            Self::ScheduleEntryLimit { limit, actual } => write!(
                f,
                "schedule_entry_limit: {actual} [[schedule]] entries declared, at most {limit} allowed"
            ),
            Self::ScheduleDecodedBytesLimit { limit, actual } => write!(
                f,
                "schedule_decoded_bytes_limit: [[schedule]] payloads decode to {actual} bytes in total, at most {limit} allowed"
            ),
            Self::ConsentRecipientUnknown { recipient } => write!(
                f,
                "consent_recipient_unknown: [consent.recall] names '{recipient}', which this Host does not know (not installed, not in its cast or topology, not loaded)"
            ),
            Self::InstalledPublisherMismatch { detail } => {
                write!(f, "installed_publisher_mismatch: {detail}")
            }
            Self::InstalledPublisherUnanchored { detail } => {
                write!(f, "installed_publisher_unanchored: {detail}")
            }
        }
    }
}

impl std::error::Error for AdmissionRefusal {}

/// Story 22-9 (D-22-9-04 A) — spirit ids the Host declared before any admission (the host
/// file's cast and the topology's members), so install and load order never decide a roster.
static DECLARED_SPIRITS: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

/// Record ids the Host knows by declaration (a poisoned lock is still a usable set).
pub fn declare_known_spirits(ids: impl IntoIterator<Item = String>) {
    DECLARED_SPIRITS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .extend(ids);
}

/// Declare the ids of the manifests a cast or topology will load (an unreadable one declares
/// nothing: its own load refuses it).
pub fn declare_manifest_ids(paths: impl IntoIterator<Item = PathBuf>) {
    declare_known_spirits(
        paths
            .into_iter()
            .filter_map(|path| peek_spirit_id_from_str(&read_manifest(&path).ok()?)),
    );
}

/// Whether the Host knows `id`: loaded now (`loaded`), declared in its cast or topology, or an
/// installed package, whatever order they arrived in.
pub fn host_knows(id: &str, loaded: &dyn Fn(&str) -> bool) -> bool {
    loaded(id)
        || DECLARED_SPIRITS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains(id)
        || maos_registry::storage::LocalFsRegistryStorage::default_installed_manifests()
            .is_ok_and(|held| held.iter().any(|(name, _)| name == id))
}

/// Refuse a `[consent.recall]` recipient the Host does not know (its own id always counts).
pub fn check_consent_recipients(
    gated: &GatedManifest,
    known: &dyn Fn(&str) -> bool,
) -> Result<(), AdmissionRefusal> {
    let unknown = gated
        .consent
        .iter()
        .flat_map(|c| c.recall.keys())
        .find(|id| id.as_str() != gated.spirit_id && !known(id));
    match unknown {
        Some(recipient) => Err(AdmissionRefusal::ConsentRecipientUnknown {
            recipient: recipient.clone(),
        }),
        None => Ok(()),
    }
}

// One declaration generates the enum, its exhaustive enumeration, and the names
// quoted by admission refusals. Adding a class also extends every exhaustive
// construction match in the binary.
macro_rules! compiled_in_classes {
    ($($kind:ident => $name:literal),+ $(,)?) => {
        /// The first-party Spirit classes compiled into this binary.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum LoadedSpiritKind {
            $($kind),+
        }

        /// The compiled-in class names, in enumeration order.
        pub const KNOWN_CLASS_NAMES: [&str; [$(stringify!($kind)),+].len()] = [
            $($name),+
        ];

        impl LoadedSpiritKind {
            /// Every compiled-in class, generated alongside the enum variants.
            pub const ALL: [Self; KNOWN_CLASS_NAMES.len()] = [$(Self::$kind),+];

            pub fn class_name(self) -> &'static str {
                match self {
                    $(Self::$kind => $name),+
                }
            }
        }
    };
}

compiled_in_classes! {
    Butler => "butler",
    Researcher => "researcher",
    Orchestrator => "orchestrator",
    Architect => "architect",
    Reviewer => "reviewer",
    Mira => "mira",
    Nash => "nash",
    Digest => "digest",
    Observer => "observer",
}

/// A declared free tool has no MCP server behind it.
pub const CODE_TOOL_UNSERVED: &str = "tool_unserved";

/// Every manifest section the admission triple needs, parsed and gate-checked.
#[derive(Debug, Clone)]
pub struct GatedManifest {
    pub spirit_id: String,
    pub class_section: ClassSection,
    pub sandbox_cfg: SandboxConfig,
    pub resource_caps: ResourceCaps,
    pub caps_required: CapabilitiesRequired,
    pub output_shape: OutputShape,
    pub posture_section: PostureSection,
    pub epistemic_policy: Option<EpistemicPolicySection>,
    pub scheduling: SchedulingSection,
    pub lifecycle: LifecycleSection,
    pub budget: Option<Budget>,
    /// Story 19-5 (D-19-5-06 A) — the sections the ADR-020 swap decision tree
    /// reads; carried into the SCB so a hot swap sees the real predecessor.
    pub hot_swap: Option<HotSwapManifestSection>,
    pub migrates_from: Option<MigratesFromSection>,
    pub halt_protocol_compatibility: Option<HaltProtocolCompatibilitySection>,
    /// Story 19-5 (ruling r19_x1) — the crash-disposition and supervision
    /// sections a class Spirit declares; `None` keeps the scheduler default.
    pub on_crash: Option<OnCrashSection>,
    pub on_revocation: Option<OnRevocationSection>,
    pub supervision: Option<SupervisionSection>,
    /// Story 20-9 — `[[schedule]]`, carried so the ScheduleWatchdog sees an admitted Spirit's
    /// entries (before, only a hot-swap successor's).
    pub schedules: SchedulesSection,
    pub providers: Option<maos_kernel_core::security::ProvidersSection>,
    pub skills: Option<maos_manifest::SkillsSection>,
    pub explanation_shape: Option<maos_manifest::ExplanationShapeSection>,
    pub intent_promotion_set: Option<maos_manifest::IntentPromotionSetSection>,
    pub swap_invariants: Option<maos_manifest::SwapInvariantsSection>,
    /// Story 21-7 — the `[consent.recall]` grants this Spirit declares to local recipients.
    pub consent: Option<maos_manifest::ConsentSection>,
    pub publisher: Option<[u8; 32]>,
    /// Story 38.8 — the models and tools a WASM guest may ask the Host for.
    pub models: maos_manifest::ModelCapabilities,
    /// The raw text, kept for the model-provenance gate, which parses its own
    /// section out of the whole document, and for the FR11 archive record.
    pub manifest_toml: String,
    /// Local names stay bare; registry subjects include publisher-bound identity.
    pub storage_identity: String,
}

impl GatedManifest {
    /// Story 38.8 — judge what a WASM guest declares it will ask for against the operator's `[host.foreign_tools]`,
    /// and declare the capability scopes those calls are made under: the provider of each model and the MCP tool
    /// behind each tool. A launch that skips this leaves the guest without those scopes, so its calls are denied.
    ///
    /// # Errors
    /// [`AdmissionRefusal::GuestTool`]: a tool that is not classified free, or that no MCP server serves.
    pub fn bind_guest_imports(
        &mut self,
        grants: &crate::foreign::config::ForeignGrants,
    ) -> Result<(), AdmissionRefusal> {
        if self.class_section.forms != ["wasm-component"] {
            return Ok(());
        }
        let refused = |tool: &str, code| AdmissionRefusal::GuestTool {
            tool: tool.to_owned(),
            code,
        };
        for tool in self.models.tool_call.iter().flat_map(|table| &table.tools) {
            if !grants.is_free_tool(tool) {
                return Err(refused(tool, crate::foreign::gate::CODE_TOOL_UNPRICED));
            }
            let route = grants
                .tool_route(tool)
                .ok_or_else(|| refused(tool, CODE_TOOL_UNSERVED))?;
            let entry = maos_manifest::McpCapabilityServerEntry {
                name: route.server.clone(),
                allowed_tools: vec![route.tool.clone()],
            };
            // A caller that already bound these imports binds nothing twice.
            let servers = &mut self.caps_required.mcp.servers;
            if !servers.contains(&entry) {
                servers.push(entry);
            }
        }
        for model in self.models.inference.iter().flat_map(|table| &table.models) {
            let provider = model.split('/').next().unwrap_or(model);
            let complete = &mut self.caps_required.provider.complete;
            let declared = complete
                .iter()
                .any(|entry| maos_manifest::split_provider_pin(entry).0 == provider);
            if !declared {
                complete.push(provider.to_owned());
            }
        }
        Ok(())
    }

    pub fn bind_registry_publisher(&mut self, publisher: &[u8; 32]) {
        self.storage_identity =
            maos_registry::install::publisher_storage_identity(&self.spirit_id, publisher);
        self.publisher = Some(*publisher);
    }

    /// A signed registry/import sidecar opts into publisher-bound storage.
    /// Ordinary local manifests without a package retain their bare identity.
    pub fn bind_registry_package_at(&mut self, manifest: &Path) -> Result<(), AdmissionRefusal> {
        let Some(pkg) = maos_registry::install::signed_package_at(&self.spirit_id, manifest)
            .map_err(|e| AdmissionRefusal::Admission {
                detail: e.to_string(),
            })?
        else {
            return Ok(());
        };
        if pkg.manifest_toml != self.manifest_toml.as_bytes()
            || pkg.version != self.class_section.version
        {
            return Err(AdmissionRefusal::Admission {
                detail: "registry manifest snapshot differs from package".into(),
            });
        }
        self.bind_registry_publisher(&pkg.publisher_pubkey);
        Ok(())
    }

    /// The bundle the scheduler stores in the SCB.
    pub fn bundle(&self) -> SpiritManifestBundle {
        SpiritManifestBundle {
            scheduling: self.scheduling.clone(),
            lifecycle: self.lifecycle.clone(),
            class: Some(self.class_section.clone()),
            budget: self.budget.clone(),
            hot_swap: self.hot_swap.clone(),
            migrates_from: self.migrates_from.clone(),
            halt_protocol_compatibility: self.halt_protocol_compatibility.clone(),
            on_crash: self.on_crash.clone(),
            on_revocation: self.on_revocation.clone(),
            supervision: self.supervision.clone(),
            schedules: self.schedules.clone(),
            swap_invariants: self.swap_invariants.clone(),
            ..Default::default()
        }
    }

    pub fn require_in_process(&self, surface: &'static str) -> Result<(), AdmissionRefusal> {
        if self
            .class_section
            .forms
            .iter()
            .any(|form| form == "rust-inproc")
        {
            Ok(())
        } else {
            Err(AdmissionRefusal::SpawnedSurfaceUnsupported { surface })
        }
    }
}

/// The `spirit_id` a manifest will claim, without gating it.
///
/// The door reads the bounded, regular-file manifest once on a blocking worker,
/// then uses this total and silent parser only to choose its serialization key.
/// A malformed or invalid id deliberately returns `None`: the real gates own
/// the typed refusal.
pub fn peek_spirit_id_from_str(text: &str) -> Option<String> {
    let root: toml::Value = toml::from_str(text).ok()?;
    let spirit_id = root.get("class")?.get("name")?.as_str()?;
    (1..=128)
        .contains(&spirit_id.len())
        .then_some(spirit_id)
        .filter(|id| {
            id.bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
        .map(str::to_owned)
}

/// Gate 1 — read the manifest.
///
/// The path is already canonical: the CLI canonicalises before sending
/// (D-16-1-X — the daemon's working directory is not the operator's), and
/// `maos run` passes an operator-supplied path it resolves in its own CWD.
/// Neither caller canonicalises twice.
pub fn read_manifest(path: &Path) -> Result<String, AdmissionRefusal> {
    let meta = std::fs::metadata(path).map_err(|error| AdmissionRefusal::ManifestUnreadable {
        detail: format!("{}: {error}", path.display()),
    })?;
    if !meta.is_file() {
        return Err(AdmissionRefusal::ManifestUnreadable {
            detail: format!("{}: not a regular file", path.display()),
        });
    }
    if meta.len() > 1024 * 1024 {
        return Err(AdmissionRefusal::ManifestUnreadable {
            detail: "manifest exceeds 1 MiB limit".into(),
        });
    }
    std::fs::read_to_string(path).map_err(|error| AdmissionRefusal::ManifestUnreadable {
        detail: format!("{}: {error}", path.display()),
    })
}

/// Whether the manifest declares a spawned (`wasm-component`) form. An unparseable manifest
/// is not one: the real gates own that refusal.
pub fn is_spawned_form(text: &str) -> bool {
    manifest_identity(text).is_ok_and(|class| class.forms == ["wasm-component"])
}

/// Story 20-8 (AC8) — the `[swap_invariants].preserve` entries `text` declares, read at
/// schema >= 7 as admission and the kernel's successor parser do. A section that cannot
/// be read declares nothing (a malformed successor is refused by its own parser first).
fn declared_swap_invariants(text: &str) -> Option<Vec<String>> {
    let root: toml::Value = toml::from_str(text).ok()?;
    let fr8 = class_identity(&root)
        .is_ok_and(|c| c.manifest_schema_version >= maos_manifest::FR8_DECLARATIONS_SINCE_SCHEMA);
    let section = optional_section(
        &root,
        "swap_invariants",
        maos_manifest::SwapInvariantsSection::from_toml_str,
    );
    section.ok().flatten().filter(|_| fr8).map(|s| s.preserve)
}

/// The first `[swap_invariants].preserve` entry of the retained `predecessor` text that
/// `successor` does not declare (the cold swap's restore source is that text).
pub fn dropped_swap_invariant(predecessor: &str, successor: &str) -> Option<String> {
    first_unkept_swap_invariant(&declared_swap_invariants(predecessor)?, successor)
}

/// Story 21-7 — what the successor's `[consent.recall]` widens over the retained predecessor's
/// (`None`: nothing, or a text the admission gate will refuse itself).
pub fn widened_consent(predecessor: &str, successor: &str) -> Option<String> {
    let declared = |text: &str| {
        let root: toml::Value = toml::from_str(text).ok()?;
        let parse = maos_manifest::ConsentSection::from_toml_str;
        Some(
            optional_section(&root, "consent", parse)
                .ok()?
                .map(|c| c.recall),
        )
    };
    let (old, new) = (declared(predecessor)?, declared(successor)?);
    maos_iac::adapter::ConsentPolicy::widening(old.as_ref(), new.as_ref())
}

/// The first of `preserve` — a predecessor's LIVE declaration, the one the kernel's swap
/// compares — that `successor` does not declare. The caller has already had the kernel's
/// parser accept `successor`, so a parse failure is never read here as "declares nothing".
pub fn first_unkept_swap_invariant(preserve: &[String], successor: &str) -> Option<String> {
    let kept = declared_swap_invariants(successor).unwrap_or_default();
    preserve.iter().find(|name| !kept.contains(name)).cloned()
}

/// Extract the validated class identity without imposing admission-only
/// mediation gates on an already accepted upgrade.
pub fn manifest_identity(text: &str) -> Result<ClassSection, AdmissionRefusal> {
    let root: toml::Value =
        toml::from_str(text).map_err(|error| AdmissionRefusal::ManifestParse {
            detail: crate::toml_reason::position(text, &error).unwrap_or_default(),
        })?;
    class_identity(&root)
}

pub(crate) fn class_identity(root: &toml::Value) -> Result<ClassSection, AdmissionRefusal> {
    let class = root
        .get("class")
        .ok_or_else(|| AdmissionRefusal::ClassSection {
            detail: "section is required and absent".into(),
        })?;
    let body = toml::to_string(class).map_err(|error| AdmissionRefusal::ClassSection {
        detail: error.to_string(),
    })?;
    ClassSection::from_toml_str(&body).map_err(|error| AdmissionRefusal::ClassSection {
        detail: error.to_string(),
    })
}

/// Structural refusals occur before `load_admit_start` can emit its vetter
/// row. Keep the rejected successor identity, without re-running its gates.
pub fn emit_structural_rejection(
    tl: &maos_kernel_core::iac::TransparencyLogAdapter,
    text: &str,
    refusal: &AdmissionRefusal,
) {
    if let Ok(class) = manifest_identity(text) {
        emit_vetter_key_event(
            tl,
            &class.name,
            &class.version,
            false,
            "N/A",
            &format!("admission rejected: {refusal}"),
        );
    }
}

/// Gates 2–7 — parse the document and every section the triple needs.
///
/// `known_class` is the caller's class predicate (`classify_spirit` in
/// `main.rs`, which owns the mapping to concrete Rust types). Passing it keeps
/// gate 5 in this one ordering without duplicating the class table.
pub fn gate_manifest(
    manifest_toml: &str,
    known_class: &dyn Fn(&str) -> bool,
) -> Result<GatedManifest, AdmissionRefusal> {
    let root: toml::Value =
        toml::from_str(manifest_toml).map_err(|error| AdmissionRefusal::ManifestParse {
            detail: crate::toml_reason::position(manifest_toml, &error).unwrap_or_default(),
        })?;

    // Gate 3 — the `[cli_wrapper]` fork, BEFORE `[class]` is extracted.
    if root.get("cli_wrapper").is_some() {
        if root.get("class").is_some() {
            return Err(AdmissionRefusal::CliWrapperClassConflict);
        }
        return Err(AdmissionRefusal::CliWrapperUnsupported);
    }

    // Same shape `maos run`'s `extract`/`opt_section` closures use: the
    // section VALUE is serialized, not a synthetic one-key document.
    let section = |name: &str| -> Option<String> {
        root.get(name).and_then(|value| toml::to_string(value).ok())
    };
    let required = |name: &'static str| -> Result<String, AdmissionRefusal> {
        section(name).ok_or(AdmissionRefusal::SectionParse {
            section: name,
            detail: "section is required and absent".into(),
        })
    };
    let parse_err = |name: &'static str| {
        move |error: String| AdmissionRefusal::SectionParse {
            section: name,
            detail: error,
        }
    };

    // Gate 4 — `[class]` present and parsing.
    let class_section = class_identity(&root)?;

    // Story 38.1 — the new declarations are checked before any class is matched: a `container` package is not yet
    // launchable, and one named like an in-process class must never run as that class.
    let model_tables_refused =
        |error: maos_manifest::ManifestError| parse_err("capabilities.required")(error.to_string());
    maos_manifest::ContainerSection::of(&root, &class_section.forms)
        .map_err(|error| parse_err("container")(error.to_string()))?;
    let models = maos_manifest::ModelCapabilities::of(&root, class_section.manifest_schema_version)
        .map_err(model_tables_refused)?;
    if class_section.forms == ["container"] {
        return Err(AdmissionRefusal::ContainerUnsupported);
    }

    let wasm = class_section.forms == ["wasm-component"];

    // Gate 5 — only first-party in-process classes map into this binary.
    if !wasm && !known_class(&class_section.name) {
        return Err(AdmissionRefusal::UnknownClass {
            name: class_section.name.clone(),
        });
    }

    // Gate 6 — the mediation sections.
    let sandbox_cfg = SandboxConfig::from_toml_str(&required("sandbox")?)
        .map_err(|e| parse_err("sandbox")(e.to_string()))?;
    if wasm && sandbox_cfg.tier != maos_domain::invariants::i9::SandboxTier::T2 {
        return Err(AdmissionRefusal::WasmComponentRequiresT2 {
            tier: sandbox_cfg.tier,
        });
    }
    if !wasm
        && class_section.forms.iter().any(|form| form == "rust-inproc")
        && sandbox_cfg.tier != maos_domain::invariants::i9::SandboxTier::T0
    {
        return Err(AdmissionRefusal::RustInprocRequiresT0 {
            tier: sandbox_cfg.tier,
        });
    }
    let resource_caps = ResourceCaps::from_toml_str(&required("resources")?)
        .map_err(|e| parse_err("resources")(e.to_string()))?;
    let caps_required = caps_required_or_empty(&root)?
        .degrade_for_schema_version(class_section.manifest_schema_version);
    let output_shape = OutputShape::from_toml_str(&required("output_shape")?)
        .map_err(|e| parse_err("output_shape")(e.to_string()))?;
    let posture_section = PostureSection::from_toml_str(&required("posture")?)
        .map_err(|e| parse_err("posture")(e.to_string()))?;

    // Gate 7 — the optional behavioural sections.
    let epistemic_policy = section("epistemic_policy")
        .map(|s| {
            EpistemicPolicySection::from_toml_str(&s)
                .map_err(|e| parse_err("epistemic_policy")(e.to_string()))
        })
        .transpose()?;
    // Optional for the reference cognitive Spirits: they fire `on_idle`, not
    // scheduled hooks, and an empty `enabled_hooks` allows every hook.
    let scheduling = match section("scheduling") {
        Some(s) => SchedulingSection::from_toml_str(&s)
            .map_err(|e| parse_err("scheduling")(e.to_string()))?,
        None => SchedulingSection::default(),
    };
    let budget = section("budget")
        .map(|s| Budget::from_toml_str(&s).map_err(|e| parse_err("budget")(e.to_string())))
        .transpose()?;
    let lifecycle_toml = section("lifecycle");
    let mut lifecycle = match &lifecycle_toml {
        Some(s) => {
            LifecycleSection::from_toml_str(s).map_err(|e| parse_err("lifecycle")(e.to_string()))?
        }
        None => LifecycleSection::default(),
    };
    // D-21-9-02 A — the explicit, version-governed `[lifecycle.telemetry]` declaration, refused
    // here (before any pid, grant or dispatch) when a listing lacks or misstates it.
    lifecycle.telemetry = maos_manifest::validate_telemetry_subscription(
        class_section.manifest_schema_version,
        lifecycle_toml.as_deref(),
        budget.as_ref(),
    )
    .map_err(|e| parse_err("lifecycle")(e.to_string()))?;
    // Story 19-5 (D-19-5-06 A + r19_x1) — parsed here, carried by `bundle()`.
    let hot_swap = optional_section(&root, "hot_swap", HotSwapManifestSection::from_toml_str)?;
    let migrates_from =
        optional_section(&root, "migrates_from", MigratesFromSection::from_toml_str)?;
    let halt_protocol_compatibility = optional_section(
        &root,
        "halt_protocol_compatibility",
        HaltProtocolCompatibilitySection::from_toml_str,
    )?;
    let on_crash = optional_section(&root, "on_crash", OnCrashSection::from_toml_str)?;
    let on_revocation =
        optional_section(&root, "on_revocation", OnRevocationSection::from_toml_str)?;
    let supervision = optional_section(&root, "supervision", SupervisionSection::from_toml_str)?;
    let providers = optional_section(
        &root,
        "providers",
        maos_kernel_core::security::ProvidersSection::from_toml_str,
    )?;
    if let Some(section) = &providers {
        for config in std::iter::once(&section.primary).chain(&section.fallback) {
            let prefix = format!("{}.", config.id);
            if !caps_required
                .provider
                .complete
                .iter()
                .any(|d| *d == config.id || d.starts_with(&prefix))
            {
                return Err(AdmissionRefusal::ProviderUnavailable {
                    provider: config.id.clone(),
                });
            }
        }
        if !section.fallback.is_empty() {
            return Err(AdmissionRefusal::FallbackUnsupported);
        }
    }
    let fr8 = class_section.manifest_schema_version >= maos_manifest::FR8_DECLARATIONS_SINCE_SCHEMA;
    let (skills, explanation_shape, intent_promotion_set, swap_invariants) = if fr8 {
        (
            optional_section(&root, "skills", maos_manifest::SkillsSection::from_toml_str)?,
            optional_section(
                &root,
                "explanation_shape",
                maos_manifest::ExplanationShapeSection::from_toml_str,
            )?,
            optional_section(
                &root,
                "intent_promotion_set",
                maos_manifest::IntentPromotionSetSection::from_toml_str,
            )?,
            optional_section(
                &root,
                "swap_invariants",
                maos_manifest::SwapInvariantsSection::from_toml_str,
            )?,
        )
    } else {
        for name in [
            "skills",
            "explanation_shape",
            "intent_promotion_set",
            "swap_invariants",
        ] {
            if root.get(name).is_some() {
                eprintln!("maos: WARNING — declared section {name} ignored below schema 7");
            }
        }
        (None, None, None, None)
    };
    let consent_schema = class_section.manifest_schema_version;
    let consent = optional_section(&root, "consent", |text| {
        maos_manifest::ConsentSection::from_toml_str_at(consent_schema, text)
    })?;
    // Story 20-9 — the array-of-tables, wrapped as the kernel's successor parser wraps it
    // (`lifecycle/upgrade.rs`), so an admitted Spirit's schedule fires, not only a swapped one's.
    let schedules = match root.get("schedule") {
        Some(value) => {
            let mut wrapper = toml::value::Table::new();
            wrapper.insert("schedule".into(), value.clone());
            toml::to_string(&wrapper)
                .map_err(|error| parse_err("schedule")(error.to_string()))
                .and_then(|text| {
                    SchedulesSection::from_toml_str(&text).map_err(|error| match error {
                        maos_manifest::ManifestError::ScheduleEntryLimit { limit, actual } => {
                            AdmissionRefusal::ScheduleEntryLimit { limit, actual }
                        }
                        maos_manifest::ManifestError::ScheduleDecodedBytesLimit {
                            limit,
                            actual,
                        } => AdmissionRefusal::ScheduleDecodedBytesLimit { limit, actual },
                        other => parse_err("schedule")(other.to_string()),
                    })
                })?
        }
        None => SchedulesSection::default(),
    };
    // The component's manifest has now passed every structural gate. The
    // refusal is feature-selected because a published binary's engine closure
    // is an export-control property, not runtime configuration.
    #[cfg(not(feature = "wasm-host"))]
    if wasm {
        return Err(AdmissionRefusal::WasmEngineOff);
    }
    // The engine is present but the held-artifact handoff exists on Linux only: a typed
    // refusal of its own, after every structural gate, never `wasm_engine_off`.
    #[cfg(all(feature = "wasm-host", not(target_os = "linux")))]
    if wasm {
        return Err(AdmissionRefusal::WasmTransportUnsupported {
            detail: "no held-artifact handoff on this platform".into(),
        });
    }

    Ok(GatedManifest {
        spirit_id: class_section.name.clone(),
        storage_identity: class_section.name.clone(),
        models,
        class_section,
        sandbox_cfg,
        resource_caps,
        caps_required,
        output_shape,
        posture_section,
        epistemic_policy,
        scheduling,
        lifecycle,
        budget,
        hot_swap,
        migrates_from,
        halt_protocol_compatibility,
        on_crash,
        on_revocation,
        supervision,
        providers,
        schedules,
        skills,
        explanation_shape,
        intent_promotion_set,
        swap_invariants,
        consent,
        publisher: None,
        manifest_toml: manifest_toml.to_owned(),
    })
}

/// Immutable boot configuration, captured before replay replaces the drivers.
/// `model` is the reviewed profile default; a provider whose profile declares
/// none stays in the catalog with `None`, so its pins are still checked.
pub struct ConfiguredProvider {
    pub endpoint: String,
    pub model: Option<&'static str>,
    pub registered: bool,
}
pub type ProviderCatalog = BTreeMap<String, ConfiguredProvider>;

/// Story 17-5's offline currency data, compiled in: the models a pin may name.
/// Malformed data is a build defect: [`check_currency_data`] reports it so the
/// composition root fails boot instead of silently dropping the catalog.
static CURRENCY_ALLOWED: std::sync::LazyLock<Result<BTreeMap<String, Vec<String>>, String>> =
    std::sync::LazyLock::new(|| {
        let source = include_str!("../../../xtask/model-currency.toml");
        let table: toml::value::Table =
            toml::from_str(source).map_err(|e| format!("model-currency.toml: {e}"))?;
        let providers = table
            .get("providers")
            .and_then(toml::Value::as_table)
            .ok_or("model-currency.toml: missing [providers] table")?;
        let mut allowed = BTreeMap::new();
        for (id, entry) in providers {
            let ids = entry
                .get("allowed")
                .and_then(toml::Value::as_array)
                .filter(|list| !list.is_empty())
                .and_then(|list| {
                    list.iter()
                        .map(|model| {
                            model
                                .as_str()
                                .filter(|id| !id.trim().is_empty())
                                .map(str::to_owned)
                        })
                        .collect::<Option<Vec<_>>>()
                })
                .ok_or_else(|| {
                    format!("model-currency.toml: providers.{id}.allowed needs non-empty model ids")
                })?;
            allowed.insert(id.clone(), ids);
        }
        Ok(allowed)
    });

/// Boot check for the embedded currency data; call before serving any pin.
pub fn check_currency_data() -> Result<(), String> {
    CURRENCY_ALLOWED.as_ref().map(|_| ()).map_err(Clone::clone)
}

/// S1 (Q6) — every model the root admits for `provider`: its configured
/// `default` (when the reviewed profile declares one) plus the ids
/// `xtask/model-currency.toml` allows for it, so a workflow default, a pinned
/// Spirit and the eval judge coexist on one provider. A missing default never
/// widens or narrows the currency pins. Gemini admits only its default (20-4
/// review F1: the id is a URL path segment, so a Gemini pin must equal the
/// configured model), hence nothing when it has none.
///
/// Panics only if [`check_currency_data`] would have failed; hosts check it at
/// boot.
pub fn admitted_models(provider: &str, default: Option<&str>) -> Vec<String> {
    let mut models: Vec<String> = default.map(str::to_owned).into_iter().collect();
    if provider != "gemini" {
        let allowed = CURRENCY_ALLOWED
            .as_ref()
            .expect("embedded model currency data validated at boot");
        let others = allowed.get(provider).into_iter().flatten();
        models.extend(
            others
                .filter(|model| Some(model.as_str()) != default)
                .cloned(),
        );
    }
    models
}

/// The model a Spirit pins for `provider` (S1, Q6): `[providers].primary`'s
/// `model_id` when that section selects the provider, else the model its
/// `provider.complete` pins for it. `None` is provider-only.
pub fn pin_for(
    providers: Option<&maos_kernel_core::security::ProvidersSection>,
    complete: &[String],
    provider: &str,
) -> Option<String> {
    let primary = providers.map(|section| &section.primary);
    let section_pin = primary
        .filter(|p| p.id == provider)
        .and_then(|p| p.model_id.clone());
    section_pin.or_else(|| maos_manifest::pinned_model(complete, provider))
}

/// A Spirit's binding choices as `provider[.model]` entries: an explicit
/// `[providers].primary` alone, otherwise the `provider.complete` entries in
/// declaration order.
pub fn declared_pins(gated: &GatedManifest) -> Vec<String> {
    let complete = &gated.caps_required.provider.complete;
    let Some(section) = &gated.providers else {
        return complete.clone();
    };
    let id = &section.primary.id;
    let pin = pin_for(Some(section), complete, id);
    vec![pin.map_or_else(|| id.clone(), |model| format!("{id}.{model}"))]
}

/// The first declared binding choice, split into provider and pinned model.
pub fn first_declared_pin(gated: &GatedManifest) -> Option<(String, Option<String>)> {
    let pins = declared_pins(gated);
    let (provider, _) = maos_manifest::split_provider_pin(pins.first()?);
    let model = pin_for(
        gated.providers.as_ref(),
        &gated.caps_required.provider.complete,
        provider,
    );
    Some((provider.to_owned(), model))
}

/// S1 (Q6) — a pinned model must be admitted for any provider present in the
/// boot catalog, whether or not it is registered on this host (a retired pin
/// must not ride through on a keyless host); refused here, before any token or
/// transport call.
pub fn check_declared_pins(
    declared: &[String],
    catalog: Option<&ProviderCatalog>,
) -> Result<(), AdmissionRefusal> {
    for entry in declared {
        let (provider, Some(model)) = maos_manifest::split_provider_pin(entry) else {
            continue;
        };
        let configured = catalog.and_then(|c| c.get(provider));
        if configured.is_some_and(|c| {
            !admitted_models(provider, c.model)
                .iter()
                .any(|m| m == model)
        }) {
            return Err(AdmissionRefusal::ModelNotAdmitted {
                provider: provider.to_owned(),
                model: model.to_owned(),
            });
        }
    }
    Ok(())
}

/// S1 (Q6) — THE model-pin validation. Every path that admits a Spirit manifest
/// (door/`maos run`/topology/shell/one-shot, through [`check_gated_pins`]) or stages a
/// hot-swap successor (the successor factory, through [`check_staged_pins`]) runs
/// exactly this: `[providers]` assertions, then each `provider.complete` pin, both
/// refused before a pid, a token or a successor commit.
fn check_pins(
    providers: Option<&maos_kernel_core::security::ProvidersSection>,
    complete: &[String],
    catalog: Option<&ProviderCatalog>,
) -> Result<(), AdmissionRefusal> {
    if let Some(providers) = providers {
        check_provider_pins(providers, catalog)?;
    }
    check_declared_pins(complete, catalog)
}

/// [`check_pins`] for a manifest that passed [`gate_manifest`].
pub fn check_gated_pins(
    gated: &GatedManifest,
    catalog: Option<&ProviderCatalog>,
) -> Result<(), AdmissionRefusal> {
    check_pins(
        gated.providers.as_ref(),
        &gated.caps_required.provider.complete,
        catalog,
    )
}

/// [`check_pins`] for a staged successor's text. A hot-swap target need not pass the
/// admission-only gates (a minimal successor omits `[sandbox]` and friends), so only
/// the two sections a pin lives in are read.
pub fn check_staged_pins(
    text: &str,
    catalog: Option<&ProviderCatalog>,
) -> Result<(), AdmissionRefusal> {
    let root: toml::Value =
        toml::from_str(text).map_err(|error| AdmissionRefusal::ManifestParse {
            detail: crate::toml_reason::position(text, &error).unwrap_or_default(),
        })?;
    let providers = optional_section(
        &root,
        "providers",
        maos_kernel_core::security::ProvidersSection::from_toml_str,
    )?;
    let caps = caps_required_or_empty(&root)?;
    check_pins(providers.as_ref(), &caps.provider.complete, catalog)
}

/// Check configuration assertions before admission can mint authority.
pub fn check_provider_pins(
    providers: &maos_kernel_core::security::ProvidersSection,
    catalog: Option<&ProviderCatalog>,
) -> Result<(), AdmissionRefusal> {
    use sha2::Digest;
    for config in std::iter::once(&providers.primary).chain(&providers.fallback) {
        let registered = catalog
            .and_then(|c| c.get(&config.id))
            .filter(|p| p.registered)
            .ok_or_else(|| AdmissionRefusal::ProviderUnavailable {
                provider: config.id.clone(),
            })?;
        // S1: the assertion names any admitted model of the provider, not
        // only the configured default.
        if let Some(model) = config.model_id.as_deref().filter(|m| {
            !admitted_models(&config.id, registered.model)
                .iter()
                .any(|admitted| admitted == m)
        }) {
            return Err(AdmissionRefusal::ModelNotAdmitted {
                provider: config.id.clone(),
                model: model.to_owned(),
            });
        }
        let pin_ok = config.provider_endpoint_pin.as_deref().is_none_or(|pin| {
            hex::encode(sha2::Sha256::digest(registered.endpoint.as_bytes()))
                .eq_ignore_ascii_case(pin)
        });
        let url_ok = config
            .endpoint_url
            .as_deref()
            .is_none_or(|url| url == registered.endpoint);
        if !(pin_ok && url_ok) {
            return Err(AdmissionRefusal::EndpointPinMismatch {
                provider: config.id.clone(),
            });
        }
    }
    Ok(())
}

/// An optional `[name]` section, serialized the way `gate_manifest` serializes
/// every section and parsed by its manifest type. Absent ⇒ `None`; present and
/// malformed ⇒ the gate-7 refusal.
fn optional_section<T, E: std::fmt::Display>(
    root: &toml::Value,
    name: &'static str,
    parse: impl Fn(&str) -> Result<T, E>,
) -> Result<Option<T>, AdmissionRefusal> {
    root.get(name)
        .map(|value| {
            let text = toml::to_string(value).map_err(|error| error.to_string())?;
            parse(&text).map_err(|error| error.to_string())
        })
        .transpose()
        .map_err(|detail| AdmissionRefusal::SectionParse {
            section: name,
            detail,
        })
}

/// `[capabilities.required]`, or the empty set. Absent capabilities are a
/// legitimate manifest shape (a Spirit that needs nothing), not a refusal —
/// this mirrors `maos run`'s own `caps_required_or_empty`.
pub(crate) fn caps_required_or_empty(
    root: &toml::Value,
) -> Result<CapabilitiesRequired, AdmissionRefusal> {
    let fail = |error: String| AdmissionRefusal::SectionParse {
        section: "capabilities.required",
        detail: error,
    };
    match root.get("capabilities").and_then(|c| c.get("required")) {
        Some(value) => {
            let text = toml::to_string(value).map_err(|e| fail(e.to_string()))?;
            CapabilitiesRequired::from_toml_str(&text).map_err(|e| fail(e.to_string()))
        }
        None => Ok(CapabilitiesRequired {
            provider: maos_kernel_core::security::ProviderCapabilities {
                complete: Vec::new(),
            },
            mcp: maos_kernel_core::security::McpCapabilities {
                servers: Vec::new(),
            },
            loom: maos_kernel_core::security::manifest::LoomCapabilities::default(),
            iac: maos_kernel_core::security::manifest::IacCapabilities::default(),
            log: maos_manifest::LogCapabilities::default(),
            skill: maos_manifest::SkillCapabilities::default(),
        }),
    }
}

/// The daemon-side composites the triple needs. Deliberately a borrow bundle:
/// the door's `BinPrivateOps` impl and `maos run`'s composition root both
/// already own these, and neither should clone the world to call one function.
pub struct AdmissionDeps<'a> {
    pub scheduler: &'a Arc<SpiritSchedulerAdapter>,
    pub security: &'a Arc<SecurityManagerAdapter>,
    pub transparency_log: &'a Arc<maos_kernel_core::iac::TransparencyLogAdapter>,
    pub journal: &'a Arc<maos_kernel_core::journal::JournalAdapter>,
    pub memory: &'a Arc<maos_kernel_core::memory::MemoryManagerAdapter>,
    pub pid_by_spirit_id: &'a Arc<RwLock<BTreeMap<String, u32>>>,
    /// Story 17-4 — `Some` only where the caller built a compiled-in class
    /// (`classify_spirit` is `Some`); `None` on the WASM arm. A registered pid
    /// receives `on_consolidate`, and `on_telemetry_event` while its live
    /// class is Observer.
    pub hooks: Option<&'a crate::hook_pump::HookPump>,
    pub providers: Option<&'a ProviderCatalog>,
    pub iac: Option<&'a Arc<maos_iac::adapter::IacBusAdapter>>,
    /// FR13 — re-applies an active quarantine hold of this identity before the SCB can run.
    pub quarantine: Option<&'a crate::quarantine::QuarantineGate>,
    /// Story 35.4 (AD-19, D4) — the budget policy and the `budget_refusal` switch of this boot.
    /// Required, so no caller can start a Spirit past the budget gate.
    pub budget: &'a crate::budget_gate::BudgetGate,
}

/// Whether the triple runs its third leg.
///
/// `maos run` boots a Spirit: load, admit, start, in one breath. `maosctl
/// load` deliberately stops at `Loaded`, because FR9 names FIVE verbs and
/// collapsing `load` and `start` into one would leave `maosctl start` with no
/// operator-creatable subject — the state it has been in since 16-1 shipped
/// it. The two callers differ in exactly this one bit; everything else about
/// the path, including the rollback, is shared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartPolicy {
    /// `maos run` — the Spirit is running when the call returns.
    StartNow,
    /// `maosctl load` — the Spirit is `Loaded` and the operator owns the
    /// decision to `start` it or `unload` it.
    LeaveLoaded,
}

/// What the operator learns about a Spirit this call admitted.
#[derive(Debug, Clone)]
pub struct Admitted {
    pub pid: u32,
    pub spirit_id: String,
    pub sandbox: maos_kernel_core::security::sandbox::SandboxSpec,
    /// The `[posture] allowed_max` the manifest asked for.
    pub requested_posture_ceiling: Posture,
    /// The ceiling actually in force after the operator clamp. When the two
    /// differ, the operator's policy lowered it — and AC1 requires that to be
    /// readable, not inferable.
    pub effective_posture_ceiling: Posture,
}

/// Validate discovered skill admission and declared actions before pid issuance.
pub fn check_declared_skills(
    gated: &GatedManifest,
    tl: &maos_kernel_core::iac::TransparencyLogAdapter,
) -> Result<(), AdmissionRefusal> {
    use maos_skill::SkillQueueStore;
    let Some(skills) = &gated.skills else {
        return Ok(());
    };
    let unavailable = |skill: &str| AdmissionRefusal::SkillUnavailable {
        skill: skill.to_owned(),
    };
    let store_error = |error: &dyn std::fmt::Display| AdmissionRefusal::Admission {
        detail: format!("skill store unavailable: {error}"),
    };
    let serialization = crate::operator_door::skill_serialization();
    let _guard = serialization
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let store = maos_skill::LocalFsSkillQueueStore::new().map_err(|e| store_error(&e))?;
    let discovered =
        maos_skill::discover_skills_detailed(&maos_skill::default_search_path()).discovered;
    let entries = store.load().map_err(|e| store_error(&e))?;
    let approvals = tl.query_approvals(None).map_err(|e| store_error(&e))?;
    let queue = maos_cli::subcommands::skill_entries(&discovered, entries, &approvals)
        .map_err(|e| store_error(&e))?;
    let scopes = maos_manifest::capabilities_required_to_scopes(&gated.caps_required);
    for id in &skills.uses {
        let mut found = false;
        for item in discovered
            .iter()
            .filter(|item| item.skill.manifest.id == *id)
        {
            found = true;
            let manifest = &item.skill.manifest;
            if !queue.entries().iter().any(|entry| {
                entry.id.0 == manifest.id
                    && entry.version.0 == manifest.version
                    && entry.entry_path != "revision_proposal"
                    && entry.state == maos_skill::SkillAdmissionState::Admitted
            }) {
                return Err(unavailable(id));
            }
            if manifest.required_capabilities.iter().any(|capability| {
                !scopes
                    .iter()
                    .any(|scope| maos_domain::ports::scope_action_key(scope) == capability.0)
            }) {
                return Err(AdmissionRefusal::SkillEscalation { skill: id.clone() });
            }
        }
        if !found {
            return Err(unavailable(id));
        }
    }
    Ok(())
}

/// [`check_declared_skills`] for a hot-swap target's staged text. A minimal in-process successor
/// omits sections the admission gate requires, so only a manifest that declares `[skills]` is
/// gated in full; one that does not has nothing for the skills gate to judge.
pub fn check_staged_skills(
    manifest_toml: &str,
    known_class: &dyn Fn(&str) -> bool,
    tl: &maos_kernel_core::iac::TransparencyLogAdapter,
) -> Result<(), AdmissionRefusal> {
    let root: toml::Value =
        toml::from_str(manifest_toml).map_err(|error| AdmissionRefusal::ManifestParse {
            detail: crate::toml_reason::position(manifest_toml, &error).unwrap_or_default(),
        })?;
    if root.get("skills").is_none() {
        return Ok(());
    }
    check_declared_skills(&gate_manifest(manifest_toml, known_class)?, tl)
}

/// The in-process successor's gate at a hot swap: an unstaged successor has no text to judge and
/// is refused (as the spawned arm refuses it), and a staged one passes [`check_staged_skills`].
/// The error is the typed `code: detail` reason the successor factory returns.
pub fn gate_inprocess_successor(
    staged: Option<&str>,
    known_class: &dyn Fn(&str) -> bool,
    tl: &maos_kernel_core::iac::TransparencyLogAdapter,
) -> Result<(), String> {
    let text = staged.ok_or("swap_unstaged: the successor manifest is not staged")?;
    check_staged_skills(text, known_class, tl)
        .map_err(|refusal| format!("{}: {refusal}", refusal.code()))
}

/// The whole `provenance → load → admit → start` triple, with rollback.
///
/// `spirit_obj` is already class-dispatched by the caller, which is why the
/// scheduler's type-erased `load_obj` exists: the standalone arm builds
/// Spirits with run-specific wiring (butler's output channel and boot-loud
/// scalar port, researcher's collective and inference bindings, mira's scalar
/// port) that no shared function could reconstruct, while the door and the
/// topology loop build plain ones. Sharing the *triple* is the point; sharing
/// the *constructors* is neither possible nor desirable.
///
/// `on_loaded` runs once the scheduler has assigned the pid and before
/// admission — it is where callers re-point the pid-keyed handles they built
/// at construction time with a placeholder (`LiveButlerMcpPort::spirit_pid`,
/// the scalar-port pid bindings). Safe there: those ports are only reached
/// from `on_idle`, which cannot fire before `start`.
pub async fn load_admit_start(
    deps: &AdmissionDeps<'_>,
    gated: &GatedManifest,
    spirit_obj: Arc<dyn AnySpiritObj>,
    boot_nonce: u64,
    start: StartPolicy,
    on_loaded: &mut (dyn FnMut(u32) + Send),
) -> Result<Admitted, AdmissionRefusal> {
    let archive_root = maos_audit::default_archive_dir();
    admit_inner(
        deps,
        gated,
        spirit_obj,
        boot_nonce,
        start,
        on_loaded,
        &archive_root,
        true,
        None,
    )
    .await
}

/// [`load_admit_start`] for a member the launch gate list (`launch_preflight::evaluate`) already
/// judged `accepted` or `held` (story 35.7, D-35.7-01 A): the gates the list ran (pins, skills,
/// consent recipients, promotion bus, migrator, provenance, budget) are not run a second time.
/// What the list returned as data (`Disposition::effects`: the provenance row, the `unbudgeted`
/// row) is journaled here, in the order the old path journaled it, then the load continues from
/// the manifest declaration on. A refused disposition cannot be passed: the type demands the
/// disposition and the call refuses a `refused` one.
pub async fn admit_launched(
    deps: &AdmissionDeps<'_>,
    gated: &GatedManifest,
    spirit_obj: Arc<dyn AnySpiritObj>,
    boot_nonce: u64,
    start: StartPolicy,
    on_loaded: &mut (dyn FnMut(u32) + Send),
    disposition: &crate::launch_preflight::Disposition,
) -> Result<Admitted, AdmissionRefusal> {
    if disposition.outcome == crate::launch_preflight::Outcome::Refused {
        return Err(AdmissionRefusal::Admission {
            detail: "the launch gate list refused this member".into(),
        });
    }
    let archive_root = maos_audit::default_archive_dir();
    admit_inner(
        deps,
        gated,
        spirit_obj,
        boot_nonce,
        start,
        on_loaded,
        &archive_root,
        true,
        Some(disposition),
    )
    .await
}

/// [`load_admit_start`] without the FR11 archive record (Story 20-9): a spawned component's start
/// completes asynchronously, so the caller writes the record itself, with [`archive_provisional`]
/// before the start (a death inside the window then cannot leave a started version unrecorded) and
/// [`withdraw_provisional`] when it never starts: the restore of the predecessor is then judged
/// against the predecessor's record, not against a version that never ran. The FR11 archive it
/// checks the cross-major gate against is `archive_root`, the caller's (the root's), not the
/// ambient default.
pub async fn load_admit_start_unarchived(
    deps: &AdmissionDeps<'_>,
    gated: &GatedManifest,
    spirit_obj: Arc<dyn AnySpiritObj>,
    boot_nonce: u64,
    start: StartPolicy,
    on_loaded: &mut (dyn FnMut(u32) + Send),
    archive_root: &std::path::Path,
) -> Result<Admitted, AdmissionRefusal> {
    admit_inner(
        deps,
        gated,
        spirit_obj,
        boot_nonce,
        start,
        on_loaded,
        archive_root,
        false,
        None,
    )
    .await
}

/// The budget start gate of one Spirit start: `Ok` when the Spirit is budgeted, or unbudgeted under
/// `warn` (one `budget.<id>:unbudgeted` row and one stderr line); `budget_absent` under `refuse`,
/// with the existing rejection row.
pub fn gate_budget(
    budget: &crate::budget_gate::BudgetGate,
    tl: &maos_kernel_core::iac::TransparencyLogAdapter,
    spirit_id: &str,
    manifest_toml: &str,
) -> Result<(), AdmissionRefusal> {
    use crate::budget_gate::{warn_unbudgeted, Standing};
    match budget.standing(spirit_id) {
        Standing::Budgeted => Ok(()),
        Standing::Unbudgeted => {
            warn_unbudgeted(tl, spirit_id);
            Ok(())
        }
        Standing::Refused => {
            let refusal = AdmissionRefusal::BudgetAbsent {
                subject: spirit_id.to_owned(),
            };
            emit_structural_rejection(tl, manifest_toml, &refusal);
            Err(refusal)
        }
    }
}

/// Gate 8, pure (story 35.7): judge the manifest's model provenance against the Host's policy.
/// `Ok(Some(record))` is a record the caller journals (`emit_model_provenance_event`); this
/// function writes nothing, so the launch gate list can call it and boot journals the result.
pub fn check_model_provenance(
    gated: &GatedManifest,
) -> Result<Option<maos_registry::admission::ModelProvenanceRecord>, AdmissionRefusal> {
    maos_registry::admission::validate_model_provenance(
        gated.manifest_toml.as_bytes(),
        &resolve_model_provenance_policy(),
    )
    .map_err(|error| AdmissionRefusal::ModelProvenance {
        detail: error.to_string(),
    })
}

async fn admit_inner(
    deps: &AdmissionDeps<'_>,
    gated: &GatedManifest,
    spirit_obj: Arc<dyn AnySpiritObj>,
    boot_nonce: u64,
    start: StartPolicy,
    on_loaded: &mut (dyn FnMut(u32) + Send),
    archive_root: &std::path::Path,
    archive_now: bool,
    launched: Option<&crate::launch_preflight::Disposition>,
) -> Result<Admitted, AdmissionRefusal> {
    let spirit_id = gated.spirit_id.clone();
    match launched {
        None => {
            let early_gates = (|| {
                check_gated_pins(gated, deps.providers)?;
                check_declared_skills(gated, deps.transparency_log)?;
                check_consent_recipients(gated, &|id| {
                    host_knows(id, &|loaded| deps.scheduler.resolve_pid(loaded).is_some())
                })?;
                if gated.intent_promotion_set.is_some() && deps.iac.is_none() {
                    return Err(AdmissionRefusal::Admission {
                        detail: "intent promotion bus unavailable".into(),
                    });
                }
                Ok(())
            })();
            if let Err(refusal) = early_gates {
                emit_structural_rejection(deps.transparency_log, &gated.manifest_toml, &refusal);
                return Err(refusal);
            }
            // `archive_root` is the caller's: the FR11 archive of this root, never an ambient
            // global.

            // Story 19-5 (D-19-5-05 A) — FR11, BEFORE a pid is allocated: a
            // cross-major successor of an archived predecessor must declare a
            // migrator for it.
            if let Err(refusal) = refuse_without_migrator(archive_root, gated) {
                emit_structural_rejection(deps.transparency_log, &gated.manifest_toml, &refusal);
                return Err(refusal);
            }

            // Gate 8 — model provenance, BEFORE a pid is allocated. Refusing after
            // the load is what the topology arm did, and it meant a provenance-refused
            // Spirit had already been admitted at a real pid.
            if let Some(record) = check_model_provenance(gated)? {
                emit_model_provenance_event(deps.transparency_log, &record)
                    .map_err(|detail| AdmissionRefusal::ModelProvenance { detail })?;
            }
            // Story 35.4 (AD-19, D3 A) — the budget start gate, after model provenance and
            // before the manifest declaration and the load: a refused Spirit never has a pid.
            gate_budget(
                deps.budget,
                deps.transparency_log,
                &spirit_id,
                &gated.manifest_toml,
            )?;
        }
        Some(disposition) => {
            // Story 35.7 — the list ran these gates; what they would have journaled comes back
            // as data and is written here, in the order the gates above write it.
            for effect in &disposition.effects {
                match effect {
                    crate::launch_preflight::Effect::ModelProvenance(record) => {
                        emit_model_provenance_event(deps.transparency_log, record)
                            .map_err(|detail| AdmissionRefusal::ModelProvenance { detail })?;
                    }
                    crate::launch_preflight::Effect::Unbudgeted { subject } => {
                        crate::budget_gate::warn_unbudgeted(deps.transparency_log, subject);
                    }
                }
            }
        }
    }
    let attempt_id = emit_manifest_declaration_event(deps.transparency_log, gated)
        .map_err(|detail| AdmissionRefusal::Admission { detail })?;

    let pid = match deps
        .scheduler
        .load_obj(&spirit_id, gated.bundle(), spirit_obj, boot_nonce)
        .await
    {
        Ok(pid) => pid,
        Err(maos_domain::lifecycle::LifecycleError::AlreadyLoaded { spirit_id }) => {
            emit_vetter_key_event(
                deps.transparency_log,
                &spirit_id,
                &gated.class_section.version,
                false,
                "N/A",
                "admission rejected: already loaded",
            );
            emit_manifest_declaration_outcome(deps.transparency_log, &attempt_id, "refused");
            return Err(AdmissionRefusal::AlreadyLoaded { spirit_id });
        }
        Err(error) => {
            emit_vetter_key_event(
                deps.transparency_log,
                &spirit_id,
                &gated.class_section.version,
                false,
                "N/A",
                &format!("load rejected: {error}"),
            );
            emit_manifest_declaration_outcome(deps.transparency_log, &attempt_id, "refused");
            if let Some(pid) = deps.scheduler.resolve_pid(&spirit_id) {
                rollback(deps, pid, &spirit_id).await;
            }
            return Err(AdmissionRefusal::Load {
                detail: error.to_string(),
            });
        }
    };

    on_loaded(pid);
    crate::operator_door::record_form(
        pid,
        crate::operator_door::form_label(&gated.class_section.forms),
    );
    if let Some(gate) = deps.quarantine {
        gate.reapply(pid, &spirit_id, &gated.class_section.version);
    }

    // FR31: bind before admission/start; a rejected binding rolls the load back.
    if let Err(error) = deps
        .memory
        .bind_storage_identity(pid, &gated.storage_identity)
    {
        emit_vetter_key_event(
            deps.transparency_log,
            &spirit_id,
            &gated.class_section.version,
            false,
            "N/A",
            &format!("storage identity rejected: {error}"),
        );
        emit_manifest_declaration_outcome(deps.transparency_log, &attempt_id, "refused");
        rollback(deps, pid, &spirit_id).await;
        return Err(AdmissionRefusal::Load {
            detail: error.to_string(),
        });
    }

    // Admission runs at the SCHEDULER-ASSIGNED pid: capability mediation is
    // keyed by pid, so admitting a placeholder would fail every live port
    // closed.
    let spec = match deps.security.admit_spirit(
        pid,
        &spirit_id,
        &gated.sandbox_cfg,
        &gated.resource_caps,
        &gated.caps_required,
        Some(&gated.output_shape),
        deps.journal.as_ref(),
        &gated.posture_section,
        gated.epistemic_policy.as_ref(),
        None,
        None,
        None,
        None,
        gated.providers.as_ref(),
        Some(&gated.class_section),
    ) {
        Ok(spec) => spec,
        Err(error) => {
            // The vetter event fires on REJECTION as well as grant. The
            // topology arm emitted on grant only, so a refused admission left
            // no audit row at all — unauditable, and the reason this arm is
            // shared rather than duplicated.
            emit_vetter_key_event(
                deps.transparency_log,
                &spirit_id,
                &gated.class_section.version,
                false,
                "N/A",
                &format!("admission rejected: {error}"),
            );
            emit_manifest_declaration_outcome(deps.transparency_log, &attempt_id, "refused");
            rollback(deps, pid, &spirit_id).await;
            return Err(AdmissionRefusal::Admission {
                detail: error.to_string(),
            });
        }
    };
    emit_vetter_key_event(
        deps.transparency_log,
        &spirit_id,
        &gated.class_section.version,
        true,
        &format!("{:?}", spec.tier),
        "admission granted",
    );
    emit_manifest_declaration_outcome(deps.transparency_log, &attempt_id, "admitted");
    // Story 19-5 (D-19-5-03 A) — only a GRANTED admission leaves the FR11
    // identity record a later cross-major load is checked against.
    if archive_now {
        archive_admitted(archive_root, gated);
    }

    deps.pid_by_spirit_id
        .write()
        .unwrap_or_else(|error| {
            eprintln!("CRITICAL: pid_by_spirit_id RwLock poisoned (admission insert)");
            error.into_inner()
        })
        .insert(spirit_id.clone(), pid);
    if let Some(iac) = deps.iac {
        iac.register_promotion_set_for_pid(
            &spirit_id,
            pid,
            gated
                .intent_promotion_set
                .as_ref()
                .map(|s| s.to_allowed_set()),
        );
        // Story 21-7 — the incarnation's own declaration, bound to its pid (a swap successor
        // replaces its predecessor's); withdrawn with the promotion set at every removal site.
        let grants = gated.consent.as_ref().map(|c| c.recall.clone());
        iac.consent_policy().register(&spirit_id, pid, grants);
    }

    // Story 17-4 / 20-9 — register only after the granted admission and before `start`. A
    // spawned form registers too: the pump delivers it `consolidate`, and `telemetry` only
    // when its manifest lists `on_telemetry_event`. A failed start withdraws the registration.
    let hooks = deps.hooks;
    if let Some(hooks) = hooks {
        hooks.register(pid, &spirit_id);
    }

    if start == StartPolicy::StartNow {
        if let Err(error) = deps.scheduler.start(pid).await {
            emit_vetter_key_event(
                deps.transparency_log,
                &spirit_id,
                &gated.class_section.version,
                false,
                "N/A",
                &format!("start rejected: {error}"),
            );
            emit_manifest_declaration_outcome(deps.transparency_log, &attempt_id, "refused");
            if let Some(hooks) = hooks {
                hooks.unregister(pid, "start-failed");
            }
            if matches!(
                &error,
                maos_domain::lifecycle::LifecycleError::HookPanicked { .. }
            ) {
                // Story 16-6 review 2026-09-20: `handle_crash` already owns
                // teardown after a panicked hook. A lost race can only lose
                // crash classification, never corrupt scheduler state.
                if let Some(iac) = deps.iac {
                    iac.withdraw_spirit(&spirit_id, pid);
                }
                remove_pid_by_spirit_id(deps.pid_by_spirit_id, &spirit_id, pid);
            } else {
                rollback(deps, pid, &spirit_id).await;
            }
            return Err(AdmissionRefusal::Start {
                detail: error.to_string(),
            });
        }
    }

    // SR-1: authorize this admitted Spirit for principal namespace writes.
    // Unconditional: the Spirit is admitted either way, and a later `start`
    // over the door does not revisit admission.
    deps.memory.authorize_principal_writes(pid);

    let effective_posture_ceiling = deps
        .security
        .policy()
        .inner()
        .load_full()
        .spirit_postures
        .get(&pid)
        .map(|state| state.allowed_max)
        .unwrap_or(gated.posture_section.allowed_max);

    Ok(Admitted {
        pid,
        spirit_id,
        sandbox: spec,
        requested_posture_ceiling: gated.posture_section.allowed_max,
        effective_posture_ceiling,
    })
}

/// A foreign Spirit has no code in this process: its pid is what the Host's grants, halts and approvals name. However
/// it is unloaded (the operator, a revocation list, a shutdown), its run may send nothing more.
#[cfg(unix)]
struct ForeignSpirit(Arc<crate::foreign::stop::SpiritTie>);

#[cfg(unix)]
impl maos_spirit_abi::lifecycle::Spirit for ForeignSpirit {
    fn on_unload(&self, _ctx: &mut maos_spirit_abi::ctx::Ctx) {
        self.0.unloaded();
    }
}

/// Story 38.5 — give an accepted foreign member its pid. The launch gate list already judged it; nothing of its
/// manifest reaches the in-process admission of a Spirit's sections.
///
/// # Errors
/// The scheduler refused the load or the start; nothing stays registered.
#[cfg(unix)]
pub(crate) async fn admit_foreign(
    deps: &AdmissionDeps<'_>,
    spirit_id: &str,
    version: &str,
    boot_nonce: u64,
    tie: Arc<crate::foreign::stop::SpiritTie>,
) -> Result<u32, AdmissionRefusal> {
    let load = |error: maos_domain::lifecycle::LifecycleError| AdmissionRefusal::Load {
        detail: error.to_string(),
    };
    let pid = deps
        .scheduler
        .load(
            spirit_id,
            maos_kernel_core::scheduler::control_block::SpiritManifestBundle::default(),
            ForeignSpirit(tie),
            boot_nonce,
        )
        .await
        .map_err(load)?;
    crate::operator_door::record_form(pid, "container");
    if let Some(gate) = deps.quarantine {
        gate.reapply(pid, spirit_id, version);
    }
    deps.pid_by_spirit_id
        .write()
        .unwrap_or_else(|error| {
            eprintln!("CRITICAL: pid_by_spirit_id RwLock poisoned (admission insert)");
            error.into_inner()
        })
        .insert(spirit_id.to_owned(), pid);
    if let Err(error) = deps.scheduler.start(pid).await {
        rollback(deps, pid, spirit_id).await;
        return Err(load(error));
    }
    emit_vetter_key_event(
        deps.transparency_log,
        spirit_id,
        version,
        true,
        "T3",
        "admission granted",
    );
    Ok(pid)
}

/// Unwind a load whose admission or start failed.
///
/// A refusal must leave NOTHING behind: no SCB, no pid-by-id entry, no live
/// tokens. This is only expressible because the kernel gained
/// `(Loaded, Unloaded)` — before it, `scheduler.unload` on a never-started
/// Spirit returned `InvalidStateTransition` and the SCB leaked permanently,
/// burning the `spirit_id` for the lifetime of the daemon.
async fn rollback(deps: &AdmissionDeps<'_>, pid: u32, spirit_id: &str) {
    withdrawal(deps, pid, spirit_id).await;
}

/// Take the Spirit's pid back: unload it if it still is loaded, and forget what admission bound to it. Owns what it
/// needs, so it can wait for the end of a run.
pub(crate) fn withdrawal(
    deps: &AdmissionDeps<'_>,
    pid: u32,
    spirit_id: &str,
) -> impl std::future::Future<Output = ()> + Send + 'static {
    let scheduler = Arc::clone(deps.scheduler);
    let pids = Arc::clone(deps.pid_by_spirit_id);
    let iac = deps.iac.cloned();
    let spirit_id = spirit_id.to_owned();
    async move {
        if let Err(error) = scheduler.unload(pid).await {
            eprintln!(
                "maos: CRITICAL — rollback of partially admitted Spirit '{spirit_id}' (pid {pid}) \
                 failed: {error}"
            );
        }
        if let Some(iac) = iac {
            iac.withdraw_spirit(&spirit_id, pid);
        }
        remove_pid_by_spirit_id(&pids, &spirit_id, pid);
    }
}

/// Undo an admission whose component never started (Story 20-9): its session has ended, which
/// may already have unloaded the SCB; otherwise the SCB is unloaded here. Either way the id's
/// promotion set and pid binding are released so a restore can re-admit it.
#[cfg(all(feature = "network", feature = "wasm-host"))]
pub(crate) async fn unwind_admitted(deps: &AdmissionDeps<'_>, pid: u32, spirit_id: &str) {
    if let Some(hooks) = deps.hooks {
        hooks.unregister(pid, "spawned-start-failed");
    }
    if deps.scheduler.resolve_pid(spirit_id) == Some(pid) {
        rollback(deps, pid, spirit_id).await;
    } else {
        if let Some(iac) = deps.iac {
            iac.withdraw_spirit(spirit_id, pid);
        }
        remove_pid_by_spirit_id(deps.pid_by_spirit_id, spirit_id, pid);
    }
}

/// Story 19-5 (D-19-5-04/05 A) — ADR-020 / FR11: refuse a load whose archived
/// predecessor is cross-major and undeclared (`EMigratorMissing`).
///
/// This is the daemon's admission chokepoint (`load_admit_start`), not
/// `maos-kernel-core`: `maos run` (standalone and topology) and `maosctl load`
/// all reach it before a pid is allocated. The predecessor is the most
/// recently written record of this `spirit_id` at another version (directory
/// mtime; ties go to the greater version name); cross-major is hot-swap step
/// 7's rule (`detect_compat` on `[hot_swap] state_schema_version`, default 1);
/// declared is `run_migrator`'s rule (a `[migrates_from]` pattern matches the
/// archived version). Fail-closed (CR-1): only "no record" admits — an
/// unreadable directory or record, or an unparseable one, refuses naming it.
pub fn refuse_without_migrator(root: &Path, gated: &GatedManifest) -> Result<(), AdmissionRefusal> {
    let version = &gated.class_section.version;
    if !is_path_component(version) {
        return Err(AdmissionRefusal::ClassSection {
            detail: format!("version '{version}' cannot key an FR11 archive record"),
        });
    }
    let spirit_dir = root.join(&gated.spirit_id);
    let unreadable = |path: &Path, error: std::io::Error| AdmissionRefusal::ManifestUnreadable {
        detail: format!("archived predecessor record {}: {error}", path.display()),
    };
    let entries = match std::fs::read_dir(&spirit_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(unreadable(&spirit_dir, error)),
    };
    let mut latest: Option<(std::time::SystemTime, String, PathBuf)> = None;
    for entry in entries {
        let entry = entry.map_err(|error| unreadable(&spirit_dir, error))?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let meta = entry.metadata().map_err(|error| unreadable(&path, error))?;
        if !meta.is_dir() || name == *version {
            continue;
        }
        let modified = meta.modified().map_err(|error| unreadable(&path, error))?;
        if latest
            .as_ref()
            .is_none_or(|(at, seen, _)| (modified, &name) > (*at, seen))
        {
            latest = Some((modified, name, path));
        }
    }
    let Some((_, archived_version, dir)) = latest else {
        return Ok(());
    };
    let path = dir.join("manifest.toml");
    let text = std::fs::read_to_string(&path).map_err(|error| unreadable(&path, error))?;
    let unparseable = |detail: String| AdmissionRefusal::ManifestParse {
        detail: format!("archived predecessor record {}: {detail}", path.display()),
    };
    let archived: toml::Value = toml::from_str(&text)
        .map_err(|error| unparseable(crate::toml_reason::of(&text, &error)))?;
    class_identity(&archived).map_err(|refusal| unparseable(refusal.to_string()))?;
    let predecessor =
        optional_section(&archived, "hot_swap", HotSwapManifestSection::from_toml_str)
            .map_err(|refusal| unparseable(refusal.to_string()))?
            .map_or(1, |section| section.state_schema_version);
    let successor = gated
        .hot_swap
        .as_ref()
        .map_or(1, |section| section.state_schema_version);
    let cross_major = matches!(
        maos_kernel_core::hot_swap::state_codec::detect_compat(predecessor, successor),
        maos_kernel_core::hot_swap::SchemaCompat::CrossMajor
    );
    let declared = gated.migrates_from.as_ref().is_some_and(|section| {
        section.versions.iter().any(|pattern| {
            maos_kernel_core::hot_swap::matches_version_pattern(pattern, &archived_version)
        })
    });
    if cross_major && !declared {
        return Err(AdmissionRefusal::MigratorMissing {
            spirit_id: gated.spirit_id.clone(),
            archived_version,
            successor_version: version.clone(),
        });
    }
    Ok(())
}

/// Story 19-5 (D-19-5-03 A) — the FR11 record of an admitted (or upgraded-to)
/// version: `<root>/<spirit_id>/<version>/manifest.toml` = the admitted text,
/// `snapshot.cbor` empty. An IDENTITY record, not a state archive — state lives
/// in the Spirit's own stores. Write-if-absent, so a re-admission never
/// rewrites it; a failed write warns and never un-admits the Spirit.
pub fn archive_admitted(root: &Path, gated: &GatedManifest) {
    archive_manifest(root, &gated.class_section, &gated.manifest_toml);
}

/// The FR11 record of a spawned component, written BEFORE it starts (20-9, GLM r3 F3): a daemon
/// death inside the start window then leaves a started cross-major version recorded, never
/// unrecorded (fail-closed, not a fail-open downgrade). Returns whether this call created the
/// record, so only a record it created is withdrawn when the component never starts.
#[cfg(all(feature = "network", feature = "wasm-host"))]
pub fn archive_provisional(root: &Path, gated: &GatedManifest) -> bool {
    let class = &gated.class_section;
    let record = maos_kernel_core::hot_swap::SpiritArchive::new(root.to_path_buf())
        .archive_dir(&class.name, &class.version)
        .join("manifest.toml");
    if !is_path_component(&class.version) || record.exists() {
        return false;
    }
    archive_admitted(root, gated);
    record.exists()
}

/// Withdraw the record [`archive_provisional`] created for a component that never started, so a
/// restore of the predecessor is judged against the predecessor's own record.
#[cfg(all(feature = "network", feature = "wasm-host"))]
pub fn withdraw_provisional(root: &Path, gated: &GatedManifest) {
    let class = &gated.class_section;
    let dir = maos_kernel_core::hot_swap::SpiritArchive::new(root.to_path_buf())
        .archive_dir(&class.name, &class.version);
    if let Err(error) = std::fs::remove_dir_all(&dir) {
        if error.kind() != std::io::ErrorKind::NotFound {
            eprintln!(
                "maos: WARNING — FR11 provisional record {} was not withdrawn: {error}",
                dir.display()
            );
        }
    }
}

/// Write an accepted identity/text without the stricter full admission gate.
pub fn archive_manifest(root: &Path, class: &ClassSection, text: &str) {
    let version = &class.version;
    let archive = maos_kernel_core::hot_swap::SpiritArchive::new(root.to_path_buf());
    let dir = archive.archive_dir(&class.name, version);
    if !is_path_component(version) || dir.join("manifest.toml").exists() {
        return;
    }
    if let Err(error) = archive.write(&class.name, version, text, &[]) {
        eprintln!(
            "maos: WARNING — FR11 archive record {}: {error}",
            dir.display()
        );
    }
}

/// Whether a manifest version can name one archive directory: no separator,
/// no `.`/`..`, so a record can never be written outside its Spirit's root.
fn is_path_component(text: &str) -> bool {
    !matches!(text, "" | "." | "..")
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+' | b'_'))
}

/// Remove the door's lookup only (panic teardown retains scheduler ownership), and only while
/// `spirit_id` is still bound to `pid`, so a delayed cleanup of a predecessor cannot erase a
/// newer admission's binding.
fn remove_pid_by_spirit_id(pids: &RwLock<BTreeMap<String, u32>>, spirit_id: &str, pid: u32) {
    let mut map = pids.write().unwrap_or_else(|error| {
        eprintln!("maos: CRITICAL — pid_by_spirit_id RwLock poisoned (admission removal)");
        error.into_inner()
    });
    if map.get(spirit_id) == Some(&pid) {
        map.remove(spirit_id);
    }
}
