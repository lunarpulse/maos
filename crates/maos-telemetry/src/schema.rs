#![forbid(unsafe_code)]

//! Span-schema single source of truth (AC-6 / R2-7).
//!
//! The live sink and the committed-row GenAI projector share this table.

/// One entry in the canonical span-schema table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpanSchemaEntry {
    pub span_name: &'static str,
    pub kind: &'static str,
    pub required_attrs: &'static [&'static str],
    /// Included only if the typed source supplies an admissible value.
    pub conditional_attrs: &'static [&'static str],
    pub status_rule: &'static str,
}

/// Canonical `{span name, kind, required attrs, status rule}` table (R2-7).
///
/// Projected names are the stable operation, optionally followed by a
/// space and the corresponding validated agent, model or tool label.
pub const SPAN_SCHEMA: &[SpanSchemaEntry] = &[
    SpanSchemaEntry {
        span_name: "maos.iac_frame",
        kind: "INTERNAL",
        required_attrs: &[
            "maos.frame_id",
            "maos.frame_kind",
            "maos.intent",
            "service.name",
            "service.instance.id",
            "otel.scope.name",
            "otel.scope.version",
        ],
        conditional_attrs: &[],
        status_rule: "Ok (unset)",
    },
    SpanSchemaEntry {
        span_name: "maos.capability",
        kind: "INTERNAL",
        required_attrs: &[
            "maos.scope_label",
            "maos.spirit_pid",
            "service.name",
            "service.instance.id",
            "otel.scope.name",
            "otel.scope.version",
        ],
        conditional_attrs: &[],
        status_rule: "Ok (unset)",
    },
    SpanSchemaEntry {
        span_name: "maos.halt",
        kind: "INTERNAL",
        required_attrs: &[
            "maos.halt_id",
            "maos.tag",
            "maos.predicate_kind",
            "maos.threshold",
            "maos.value_band",
            "maos.frame_id",
            "service.name",
            "service.instance.id",
            "otel.scope.name",
            "otel.scope.version",
        ],
        // Only the projected halt span (a point at the committed row's timestamp) carries it.
        conditional_attrs: &["maos.timing"],
        status_rule: "Error",
    },
    SpanSchemaEntry {
        span_name: "invoke_agent",
        kind: "INTERNAL",
        required_attrs: &["gen_ai.operation.name", "gen_ai.conversation.id"],
        conditional_attrs: &["gen_ai.agent.name"],
        status_rule: "Unset",
    },
    SpanSchemaEntry {
        span_name: "chat",
        kind: "CLIENT",
        required_attrs: &["gen_ai.operation.name", "maos.frame_id", "maos.timing"],
        conditional_attrs: &[
            "gen_ai.provider.name",
            "gen_ai.request.model",
            "gen_ai.usage.input_tokens",
            "gen_ai.usage.output_tokens",
            "error.type",
        ],
        status_rule: "Error when error.type is present",
    },
    SpanSchemaEntry {
        span_name: "execute_tool",
        kind: "INTERNAL",
        required_attrs: &["gen_ai.operation.name", "maos.frame_id", "maos.timing"],
        conditional_attrs: &["gen_ai.tool.name", "maos.mcp.server"],
        status_rule: "Unset",
    },
];

/// How a live SDK attribute value is admitted onto the OTLP wire (D-23-3-04 A: no content
/// ever leaves through a generic attribute).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveAttrRule {
    /// A string that passes `validated_label` (short closed charset, no credential shape).
    Label,
    /// Exactly 32 lowercase/uppercase hex digits (a frame id).
    FrameIdHex,
    /// A 64-bit integer.
    Int,
}

/// The live span names and, per name, the only attributes the OTLP exporter may send, each
/// with its admission rule. Derived from [`SPAN_SCHEMA`] minus the attributes that travel as
/// OTLP resource/scope fields ([`LIVE_INFRA_ATTRS`]). Everything else (unknown span names,
/// unknown keys, values failing the rule) is dropped and counted, never exported.
pub const LIVE_EXPORT_ALLOW: &[(&str, &[(&str, LiveAttrRule)])] = &[
    (
        "maos.iac_frame",
        &[
            ("maos.frame_id", LiveAttrRule::FrameIdHex),
            ("maos.frame_kind", LiveAttrRule::Label),
            ("maos.intent", LiveAttrRule::Label),
        ],
    ),
    (
        "maos.capability",
        &[
            ("maos.scope_label", LiveAttrRule::Label),
            ("maos.spirit_pid", LiveAttrRule::Int),
        ],
    ),
    (
        "maos.halt",
        &[
            ("maos.halt_id", LiveAttrRule::Label),
            ("maos.tag", LiveAttrRule::Label),
            ("maos.predicate_kind", LiveAttrRule::Label),
            ("maos.threshold", LiveAttrRule::Label),
            ("maos.value_band", LiveAttrRule::Label),
            ("maos.frame_id", LiveAttrRule::FrameIdHex),
        ],
    ),
];

/// Live attributes that duplicate OTLP resource/scope fields; they are neither exported as
/// span attributes nor counted as filtered.
pub const LIVE_INFRA_ATTRS: &[&str] = &[
    "service.name",
    "service.instance.id",
    "otel.scope.name",
    "otel.scope.version",
];
