#![forbid(unsafe_code)]

//! MAOS OpenTelemetry SLO-class adapter (Story 9.5b / NFR-Obs-2).
//!
//! Implements [`TraceSink`] over the OpenTelemetry SDK.  Ships as a
//! **separate non-kernel-core crate** (W1) so `opentelemetry` is
//! structurally absent from the kernel-core dependency tree.
//!
//! # Design invariants
//!
//! - **Off by default** — the composition root must explicitly install a
//!   `TraceSink` for spans to be emitted (AC-2).
//! - **No default endpoint** — absent an explicit collector config, the
//!   adapter does NOT initiate outbound connections (M3 / AC-4).
//! - **Bounded emit pipeline** — a bounded `mpsc` channel with `try_send`;
//!   on full → increment drop counter, return immediately (AC-3).
//! - **Zero principal nexus** in any span attribute (AC-5 / R2-5).
//!
//! # Terminology
//!
//! **"SLO-class" = trace tier** (architecture §4.4).  The metric SLO
//! substrate is the `iac_rt_duration_us` histogram anchored on the
//! 1500µs SLO with PromQL alerts (arch §4.7.1 / §13.1, Epic 1b /
//! Telemetry Stream).  This crate is the complementary **trace path**:
//! structured trace IDs and span linkage per IAC frame, per capability
//! invocation, per halt event.
//!
//! # Export and SIEM
//!
//! The SIEM network sink is Story 23.4's, not this crate's. OTLP export is configured by the
//! operator through `MAOS_OTLP_ENDPOINT` (unset: no socket is opened). The transport is OTLP over
//! HTTP with JSON encoding behind the feature `otlp-http`; the durable reader of committed audit
//! rows (`durable_projection`'s Transparency Log adapter) is behind the feature `iac-reader`.
//! The span and attribute set, its pinned convention version and its export boundaries are in
//! `docs/reference/otel-genai-v0.1.0.md`.
//!
//! Spans reach the collector two ways. The live spans (`maos.iac_frame`, `maos.capability`,
//! `maos.halt`) are emitted by [`OtelTraceSink`] when a kernel site calls it; today only
//! `maos.iac_frame` has a production call site. The projected spans come from committed audit
//! rows through the durable reader: `invoke_agent`, `chat` and `execute_tool` for a directed
//! task (kinds 9, 18, 23, 29) and `maos.halt` for a kind-3 halt raise. `maos.capability` is
//! **not** projected: no kind-7 row carries a capability scope label. Projected spans are
//! at-least-once through the cursor.
//!
//! # Deferred / out-of-scope
//!
//! - **Real-collector backpressure under production load** — NOT
//!   CI-covered.  The bounded-queue test (`gate:otel-degradation`) is
//!   the structural guarantee that protects the kernel regardless.
//!   Document as a known limitation.
//! - **Periodic criterion bench** — absent-sink overhead ceiling is
//!   periodic/non-blocking; per-commit timing gates are
//!   flaky/tautological.

pub mod durable_projection;
mod genai_projection;
mod otel_sink;
#[cfg(feature = "otlp-http")]
mod otlp_http;
mod schema;

pub use genai_projection::{
    frame_id_from_hex, project_genai, ulid_string, validated_label, AttrValue, CommittedRow,
    CostFacts, GenAiProjection, ProjectedSpan, ProjectedTrace, ProjectionError, RowBody, SpanKind,
    TaskWindow, TokenTotals, ALLOWED_ATTRIBUTE_KEYS, ERROR_OTHER, ERROR_RATE_LIMITED,
    GENAI_SEMCONV_ATTR, GENAI_SEMCONV_VERSION, TIMING_ROW_COMMIT,
};
pub use otel_sink::{BoundedExportProbe, OtelTraceSink, OtelTraceSinkConfig};
#[cfg(feature = "otlp-http")]
pub use otlp_http::{
    OtlpConfigError, OtlpExportError, OtlpExportStats, OtlpHttpConfig, OtlpHttpSpanExporter,
    OTLP_TRACES_PATH,
};
pub use schema::SPAN_SCHEMA;
