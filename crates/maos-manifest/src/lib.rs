#![forbid(unsafe_code)]

//! MAOS spirit manifest parsing and validation.
//!
//! Extracted from `maos-kernel-core` in Story 6.5 (Epic 6, AC2).
//! All manifest section parsers — `[sandbox]`, `[resources]`, `[class]`,
//! `[capabilities.required]`, `[posture]`, `[output_shape]`, `[budget]`,
//! `[author]`, `[epistemic_policy]`, `[scheduling]`, `[lifecycle]`,
//! `[on_crash]`, `[on_revocation]`, `[schedules]`, `[supervision]`,
//! `[providers]`, `[mcp]` — live here.

pub mod foreign;
pub mod manifest;

// Re-export the most commonly used types at crate root for ergonomic access.
pub use foreign::{
    is_root_name, is_tool_name, AcpFs, AcpSection, ContainerSection, ContainerWire,
    InferenceCapability, ModelCapabilities, ToolCallCapability, ACP_SINCE_WRAPPER_SCHEMA,
    CONTAINER_SINCE_SCHEMA,
};
pub use manifest::{
    capabilities_required_to_scopes, parse_manifest_trust_tier, parse_rfc3339_utc_secs,
    pinned_model, resolve_caps, split_provider_pin, validate_telemetry_subscription,
    warn_n_minus_1_degradations, Author, Budget, CapabilitiesRequired, ClassSection,
    CliWrapperConfig, CliWrapperControlChannel, CliWrapperPosture, CliWrapperRecoveryPolicy,
    CliWrapperStdioShape, ConsentSection, EpistemicAction, EpistemicPolicyRule,
    EpistemicPolicySection, ExplanationShapeSection, GatewayEntry, GatewayType, GatewaysSection,
    HaltProtocolCompatibilitySection, HotSwapManifestSection, IacCapabilities,
    IntentPromotionSetSection, LifecycleSection, LogCapabilities, LoomCapabilities,
    ManifestDocument, ManifestError, McpCapabilities, McpCapabilityServerEntry, McpSection,
    McpServerEntry, MigratesFromSection, ModelProvenanceSection, OnCrashSection, OnInboundHook,
    OnRevocationSection, OutputShape, OutputShapePredicate, OutputShapeViolation, Posture,
    PostureSection, ProviderCapabilities, ProviderConfig, ProvidersSection, ResolvedCaps,
    ResourceCaps, SandboxConfig, ScalarPredicate, ScheduleEntry, SchedulesSection,
    SchedulingSection, SkillCapabilities, SkillsSection, SupervisionSection, SwapInvariantsSection,
    TelemetrySubscription, CONSENT_SINCE_SCHEMA, DEFAULT_OVERALL_TIME_CAP_SECONDS,
    FR8_DECLARATIONS_SINCE_SCHEMA, TELEMETRY_SUBSCRIPTION_SCOPE,
    TELEMETRY_SUBSCRIPTION_SINCE_SCHEMA, TELEMETRY_TIME_CAP_MAX_SECONDS,
};
