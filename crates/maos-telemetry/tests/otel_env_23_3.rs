#![forbid(unsafe_code)]

//! Story 23.3 AC6 — the live sink reads no `OTEL_*` variable.
//!
//! Own integration-test binary so no other test shares this process
//! environment. The variables are set before the provider is built.

use maos_domain::ports::trace_sink::{IacFrameSpanAttrs, TraceSink};
use maos_telemetry::{OtelTraceSink, OtelTraceSinkConfig};
use opentelemetry_sdk::trace::InMemorySpanExporter;

const OTEL_VARS: &[&str] = &[
    "OTEL_TRACES_SAMPLER",
    "OTEL_TRACES_SAMPLER_ARG",
    "OTEL_SERVICE_NAME",
    "OTEL_RESOURCE_ATTRIBUTES",
    "OTEL_SPAN_ATTRIBUTE_COUNT_LIMIT",
    "OTEL_SPAN_EVENT_COUNT_LIMIT",
    "OTEL_SPAN_LINK_COUNT_LIMIT",
];

#[test]
fn live_sink_ignores_otel_environment() {
    std::env::set_var("OTEL_TRACES_SAMPLER", "always_off");
    std::env::set_var("OTEL_TRACES_SAMPLER_ARG", "0.0");
    std::env::set_var("OTEL_SERVICE_NAME", "env-service");
    std::env::set_var("OTEL_RESOURCE_ATTRIBUTES", "deployment.environment=env");
    std::env::set_var("OTEL_SPAN_ATTRIBUTE_COUNT_LIMIT", "1");
    std::env::set_var("OTEL_SPAN_EVENT_COUNT_LIMIT", "1");
    std::env::set_var("OTEL_SPAN_LINK_COUNT_LIMIT", "1");

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("runtime");

    let outcome = runtime.block_on(async {
        let exporter = InMemorySpanExporter::default();
        let sink = OtelTraceSink::new(
            exporter.clone(),
            OtelTraceSinkConfig {
                service_name: "maos".into(),
                service_instance_id: "env-test-instance".into(),
            },
        );
        let guard = sink.iac_frame_span(IacFrameSpanAttrs {
            frame_id: [7u8; 16],
            kind: "task_assign",
            intent: "standard",
        });
        let context_empty = guard.context().is_empty();
        drop(guard);
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            sink.probe().wait_until_exported(1),
        )
        .await
        .expect("the frame span must reach the exporter despite OTEL_* variables");
        let spans = exporter.get_finished_spans().expect("exporter failed");
        (context_empty, spans)
    });

    for var in OTEL_VARS {
        std::env::remove_var(var);
    }

    let (context_empty, spans) = outcome;
    assert!(
        !context_empty,
        "OTEL_TRACES_SAMPLER=always_off must not silence the live frame span"
    );
    assert_eq!(spans.len(), 1, "the frame span must reach the exporter");
    assert_eq!(spans[0].name.as_ref(), "maos.iac_frame");
    // OTEL_SPAN_ATTRIBUTE_COUNT_LIMIT=1 must not truncate the attribute set.
    assert!(
        spans[0].attributes.len() >= 7,
        "env span limits must not apply; got {} attributes",
        spans[0].attributes.len()
    );
}
