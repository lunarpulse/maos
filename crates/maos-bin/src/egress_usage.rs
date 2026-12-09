//! Worker egress usage metering (Story 26.3, ADR-046 26.3 amendment).
//!
//! One [`WorkerMeter`] is created with each Worker's proxy and carries that Worker's PID and
//! task binding; the reply can only supply token counts. Each dispatched inference attempt
//! produces exactly one cost frame: the validated usage, or a typed unknown. Retained state is
//! two counts, a charset-checked model id and flags, never reply text.

use maos_domain::{
    cost::{
        AttributionConfidence, AttributionSource, CostAttributionPayload, CostDimension,
        CostFrameBody, PrincipalRef, UsageFrame, UsageUnknownReason, CREDENTIAL_PREFIXES,
    },
    invariants::i3::FrameOrigin,
};
use maos_egress::{Attempt, StreamEnd, UsageObserver, UsageSink};
use maos_kernel_core::iac::transparency_log::{FrameKind, TransparencyLogAdapter};
use serde_json::Value;
use std::{collections::BTreeMap, io, sync::Arc};

/// The bound on one buffered JSON document or SSE line. A larger reply is unknown, not partial.
pub const MAX_BUFFERED: usize = 4 * 1024 * 1024;

/// Routes whose successful replies carry provider usage (Anthropic Messages, OpenAI chat and
/// Responses). Anything else, such as token counting, is not an inference attempt.
const INFERENCE_ROUTES: [&str; 3] = ["/v1/messages", "/v1/chat/completions", "/v1/responses"];

/// A Worker's usage meter, bound at proxy creation. Holds no mutable state of its own.
pub struct WorkerMeter {
    log: Arc<TransparencyLogAdapter>,
    pid: u32,
    task_ref: Option<String>,
}

impl WorkerMeter {
    pub fn new(log: Arc<TransparencyLogAdapter>, pid: u32, task_ref: Option<String>) -> Self {
        Self { log, pid, task_ref }
    }

    fn record(
        &self,
        provider: &str,
        model: &str,
        outcome: Result<(u32, u32), UsageUnknownReason>,
    ) -> io::Result<()> {
        let mut dimensions = BTreeMap::new();
        let usage_unknown = match outcome {
            Ok((input, output)) => {
                dimensions.insert(CostDimension::TokensIn, i64::from(input));
                dimensions.insert(CostDimension::TokensOut, i64::from(output));
                None
            }
            Err(reason) => Some(reason),
        };
        let frame = UsageFrame {
            body: CostFrameBody {
                payload: CostAttributionPayload {
                    schema_version: 2,
                    timestamp_ns: std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos() as u64,
                    spirit_pid: self.pid,
                    provider: provider.to_owned(),
                    model: model.to_owned(),
                    // The Worker's principal is not bound at proxy creation: unavailable, never
                    // the orchestrator's.
                    principal: PrincipalRef::Unattributed,
                    attribution_source: AttributionSource::WriteTargetProxy,
                    attribution_confidence: AttributionConfidence::Unknown,
                    dimensions,
                },
                task_ref: self.task_ref.clone(),
            },
            usage_unknown,
        };
        let bytes = serde_json::to_vec(&frame).map_err(io::Error::other)?;
        // The log panics on a failed write (I2). Never format the payload: keep a typed error.
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _confirmed = self.log.insert_frame_event(
                FrameKind::CostAttribution,
                self.pid,
                None,
                "cost:worker-egress",
                &bytes,
                FrameOrigin::Kernel,
            );
        }))
        .map_err(|_| io::Error::other("cost frame write failed"))
    }
}

impl UsageSink for WorkerMeter {
    fn begin(&self, attempt: &Attempt<'_>) -> Option<Box<dyn UsageObserver>> {
        if attempt.method != "POST" || !INFERENCE_ROUTES.contains(&attempt.route) {
            return None;
        }
        let provider = match attempt.destination.host.as_str() {
            "api.anthropic.com" => "anthropic",
            "api.openai.com" => "openai",
            other => other,
        };
        Some(Box::new(Reader {
            meter: WorkerMeter {
                log: Arc::clone(&self.log),
                pid: self.pid,
                task_ref: self.task_ref.clone(),
            },
            provider: provider.to_owned(),
            mode: Mode::Undecided,
            buffer: Vec::new(),
            input: None,
            output: None,
            model: String::new(),
            invalid: false,
            oversize: false,
        }))
    }
}

#[derive(PartialEq)]
enum Mode {
    Undecided,
    /// One JSON document (a non-streaming reply).
    Json,
    /// Server-sent events, one `data:` line at a time.
    Sse,
    Unsupported,
}

struct Reader {
    meter: WorkerMeter,
    provider: String,
    mode: Mode,
    buffer: Vec<u8>,
    input: Option<u32>,
    output: Option<u32>,
    model: String,
    invalid: bool,
    oversize: bool,
}

/// `(key, is_input)` for the count names the supported providers use.
const COUNTS: [(&str, bool); 4] = [
    ("input_tokens", true),
    ("prompt_tokens", true),
    ("output_tokens", false),
    ("completion_tokens", false),
];

impl Reader {
    /// Latest value wins: Anthropic's stream restates cumulative counts, so the final event is
    /// the figure, never an addition.
    fn absorb(&mut self, value: &Value) {
        let nested = |key: &str| value.get(key).filter(|inner| inner.is_object());
        for scope in [Some(value), nested("message"), nested("response")]
            .into_iter()
            .flatten()
        {
            if let Some(model) = scope.get("model").and_then(Value::as_str) {
                if plain_model(model) {
                    self.model = model.to_owned();
                }
            }
            let Some(usage) = scope.get("usage").filter(|usage| usage.is_object()) else {
                continue;
            };
            for (key, is_input) in COUNTS {
                if usage.get(key).is_none_or(Value::is_null) {
                    continue;
                }
                match maos_providers::provider::usage_count(Some(usage), key) {
                    Ok(count) if is_input => self.input = Some(count),
                    Ok(count) => self.output = Some(count),
                    Err(_) => self.invalid = true,
                }
            }
        }
    }

    fn parse(&mut self, bytes: &[u8]) {
        match serde_json::from_slice::<Value>(bytes) {
            Ok(value) => self.absorb(&value),
            Err(_) => self.invalid = true,
        }
    }

    fn sse_line(&mut self) {
        let line = std::mem::take(&mut self.buffer);
        let line = line.strip_suffix(b"\r").unwrap_or(&line);
        if let Some(data) = line.strip_prefix(b"data:") {
            let data = data.strip_prefix(b" ").unwrap_or(data);
            if data != b"[DONE]" {
                self.parse(data);
            }
        }
    }
}

/// A model id the row may carry: short, plain characters, no credential-shaped prefix.
fn plain_model(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= 64
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b':'))
        && !CREDENTIAL_PREFIXES
            .split(' ')
            .any(|prefix| model.contains(prefix))
}

impl UsageObserver for Reader {
    fn chunk(&mut self, bytes: &[u8]) {
        if self.mode == Mode::Undecided {
            let Some(first) = bytes.iter().find(|b| !b.is_ascii_whitespace()) else {
                return;
            };
            self.mode = match first {
                b'{' => Mode::Json,
                b'd' | b'e' | b':' | b'i' | b'r' => Mode::Sse,
                _ => Mode::Unsupported,
            };
        }
        match self.mode {
            Mode::Json => {
                if self.buffer.len() + bytes.len() > MAX_BUFFERED {
                    self.oversize = true;
                    self.mode = Mode::Unsupported;
                    self.buffer = Vec::new();
                } else {
                    self.buffer.extend_from_slice(bytes);
                }
            }
            Mode::Sse => {
                for &byte in bytes {
                    if byte == b'\n' {
                        self.sse_line();
                    } else if self.buffer.len() >= MAX_BUFFERED {
                        self.oversize = true;
                        self.mode = Mode::Unsupported;
                        self.buffer = Vec::new();
                        return;
                    } else {
                        self.buffer.push(byte);
                    }
                }
            }
            Mode::Undecided | Mode::Unsupported => {}
        }
    }

    fn finish(mut self: Box<Self>, end: StreamEnd) -> io::Result<()> {
        let outcome = match end {
            StreamEnd::Interrupted => Err(UsageUnknownReason::Interrupted),
            StreamEnd::ClientGone => Err(UsageUnknownReason::ClientGone),
            StreamEnd::NotDelivered => Err(UsageUnknownReason::NotDelivered),
            StreamEnd::Encoded => Err(UsageUnknownReason::Unsupported),
            StreamEnd::Complete => {
                match self.mode {
                    Mode::Json => {
                        let document = std::mem::take(&mut self.buffer);
                        self.parse(&document);
                    }
                    Mode::Sse if !self.buffer.is_empty() => self.sse_line(),
                    _ => {}
                }
                if self.oversize {
                    Err(UsageUnknownReason::Oversize)
                } else if self.mode == Mode::Unsupported {
                    Err(UsageUnknownReason::Unsupported)
                } else if self.invalid {
                    Err(UsageUnknownReason::Invalid)
                } else {
                    self.input
                        .zip(self.output)
                        .ok_or(UsageUnknownReason::Missing)
                }
            }
        };
        self.meter.record(&self.provider, &self.model, outcome)
    }
}
