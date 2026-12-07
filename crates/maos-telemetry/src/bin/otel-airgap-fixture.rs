#![forbid(unsafe_code)]

use maos_domain::ports::trace_sink::{IacFrameSpanAttrs, TraceSink};
use maos_telemetry::{OtelTraceSink, OtelTraceSinkConfig};
use opentelemetry_sdk::error::OTelSdkResult;
use opentelemetry_sdk::trace::{SpanData, SpanExporter};

/// Keeps nothing: the witness needs a live sink with no endpoint, and the SDK's in-memory
/// exporter is linked by tests only.
#[derive(Debug)]
struct NoEndpoint;

impl SpanExporter for NoEndpoint {
    async fn export(&self, _batch: Vec<SpanData>) -> OTelSdkResult {
        Ok(())
    }
}

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "off".to_string());
    match mode.as_str() {
        "off" => {}
        "on" => {
            let sink = OtelTraceSink::new(NoEndpoint, OtelTraceSinkConfig::default());
            let guard = sink.iac_frame_span(IacFrameSpanAttrs {
                frame_id: [0u8; 16],
                kind: "task_assign",
                intent: "standard",
            });
            drop(guard);
        }
        other => panic!("unknown fixture mode: {other}"),
    }
}
