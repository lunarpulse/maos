//! Worker egress usage metering (Story 26.3, ADR-046 26.3 amendment).
//!
//! One [`WorkerMeter`] is created with each Worker's proxy and carries that Worker's PID, task
//! binding and the daemon's provider endpoints; the reply can only supply token counts. Each
//! dispatched inference attempt to a configured provider endpoint produces exactly one cost frame:
//! the validated usage, or a typed unknown. Retained state is two counts and flags, never reply
//! text: the provider and model of a row are daemon constants, never read from the reply.

use maos_domain::{
    cost::{
        AttributionConfidence, AttributionSource, CostAttributionPayload, CostDimension,
        CostFrameBody, PrincipalRef, UsageFrame, UsageUnknownReason,
    },
    host_grant::EgressDestination,
    invariants::i3::FrameOrigin,
};
use maos_egress::{Attempt, StreamEnd, UsageObserver, UsageSink};
use maos_kernel_core::iac::transparency_log::{FrameKind, TransparencyLogAdapter};
use serde::{de, Deserialize, Deserializer};
use serde_json::Number;
use std::{collections::BTreeMap, fmt, io, sync::Arc};

/// The bound on one buffered JSON document, one SSE line, or the whitespace before either. A
/// larger reply is unknown, not partial.
pub const MAX_BUFFERED: usize = 4 * 1024 * 1024;

/// The model of every metered row. The reply's own `model` text is provider-controlled and is
/// never persisted; no daemon-configured model is bound to a Worker's proxy.
pub const UNAVAILABLE_MODEL: &str = "unavailable";

/// A provider API family a configured endpoint speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    /// Anthropic: `/v1/messages` and its OpenAI-compatible `/v1/chat/completions`.
    Anthropic,
    /// OpenAI: `/v1/chat/completions` and `/v1/responses`.
    OpenAi,
}

/// The inference route a request addresses, which fixes the schema its usage is read in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    Messages,
    Chat,
    Responses,
}

impl ProviderKind {
    fn name(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
        }
    }

    /// The route only if this provider serves it for inference; token counting and the rest are
    /// not inference attempts.
    fn route(self, path: &str) -> Option<Route> {
        match (self, path) {
            (Self::Anthropic, "/v1/messages") => Some(Route::Messages),
            // Anthropic's OpenAI-compatible endpoint is paid Anthropic spend read in the Chat
            // schema.
            (Self::Anthropic, "/v1/chat/completions") => Some(Route::Chat),
            (Self::OpenAi, "/v1/chat/completions") => Some(Route::Chat),
            (Self::OpenAi, "/v1/responses") => Some(Route::Responses),
            _ => None,
        }
    }
}

/// The public endpoints a daemon meters unless told otherwise.
pub fn default_providers() -> Vec<(EgressDestination, ProviderKind)> {
    [
        ("api.anthropic.com:443", ProviderKind::Anthropic),
        ("api.openai.com:443", ProviderKind::OpenAi),
    ]
    .into_iter()
    .filter_map(|(authority, kind)| Some((authority.to_owned().try_into().ok()?, kind)))
    .collect()
}

/// A Worker's usage meter, bound at proxy creation. Holds no mutable state of its own.
pub struct WorkerMeter {
    log: Arc<TransparencyLogAdapter>,
    pid: u32,
    task_ref: Option<String>,
    providers: Vec<(EgressDestination, ProviderKind)>,
}

impl WorkerMeter {
    pub fn new(
        log: Arc<TransparencyLogAdapter>,
        pid: u32,
        task_ref: Option<String>,
        providers: Vec<(EgressDestination, ProviderKind)>,
    ) -> Self {
        Self {
            log,
            pid,
            task_ref,
            providers,
        }
    }

    fn record(
        &self,
        provider: &str,
        outcome: Result<(u32, u32), UsageUnknownReason>,
    ) -> io::Result<()> {
        let mut dimensions = BTreeMap::new();
        let mut unpriced = false;
        let usage_unknown = match outcome {
            Ok((input, output)) => {
                dimensions.insert(CostDimension::TokensIn, i64::from(input));
                dimensions.insert(CostDimension::TokensOut, i64::from(output));
                // No model is bound to the Worker, so no price applies: known tokens that are
                // positive are explicitly unpriced, never a zero cost.
                unpriced = input > 0 || output > 0;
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
                    model: UNAVAILABLE_MODEL.to_owned(),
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
            unpriced,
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
        if attempt.method != "POST" {
            return None;
        }
        // Only the daemon's provider endpoints, and only the routes that provider serves: a
        // granted destination that merely answers on an inference path is not provider spend.
        let kind = self.providers.iter().find_map(|(destination, kind)| {
            (destination == attempt.destination).then_some(*kind)
        })?;
        let meter = || WorkerMeter {
            log: Arc::clone(&self.log),
            pid: self.pid,
            task_ref: self.task_ref.clone(),
            providers: Vec::new(),
        };
        let Some(route) = kind.route(attempt.route) else {
            // Token counting is not an inference attempt; any other POST to a bound provider
            // could be paid and unreadable: attributed as unknown, never silently unmetered.
            if attempt.route == "/v1/messages/count_tokens" {
                return None;
            }
            return Some(Box::new(Unmetered {
                meter: meter(),
                provider: kind.name(),
            }));
        };
        Some(Box::new(Reader {
            meter: meter(),
            provider: kind.name(),
            route,
            mode: Mode::Undecided,
            buffer: Vec::new(),
            skipped: 0,
            input: None,
            output: None,
            counted: false,
            stage: Stage::Idle,
            event: Kind::Other,
            done: false,
            completed: false,
            invalid: false,
            oversize: false,
        }))
    }
}

/// A bound-provider POST on a route outside the meter's list: one typed unknown row.
struct Unmetered {
    meter: WorkerMeter,
    provider: &'static str,
}

impl UsageObserver for Unmetered {
    fn chunk(&mut self, _bytes: &[u8]) {}

    fn finish(self: Box<Self>, _end: StreamEnd) -> io::Result<()> {
        self.meter
            .record(self.provider, Err(UsageUnknownReason::RouteUnmetered))
    }
}

#[derive(Clone, Copy, PartialEq)]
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
    provider: &'static str,
    route: Route,
    mode: Mode,
    buffer: Vec<u8>,
    /// Whitespace dropped before the first value; it counts toward the size limit.
    skipped: usize,
    input: Option<u32>,
    output: Option<u32>,
    /// Both counts of the route's schema arrived together in one usage object.
    counted: bool,
    /// Anthropic stream position; events are only valid in order.
    stage: Stage,
    /// The `event:` name of the SSE event being read; cleared at its boundary.
    event: Kind,
    /// OpenAI chat stream terminator, and the Responses `response.completed` event.
    done: bool,
    completed: bool,
    invalid: bool,
    oversize: bool,
}

/// Anthropic stream order: `message_start`, then `message_delta`s, then `message_stop`.
#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Idle,
    Started,
    Delta,
    Stopped,
}

impl Kind {
    fn named(value: &str) -> Self {
        match value {
            "message_start" => Self::MessageStart,
            "message_delta" => Self::MessageDelta,
            "message_stop" => Self::MessageStop,
            "response.completed" => Self::ResponseCompleted,
            "error" | "response.failed" | "response.incomplete" => Self::Failure,
            _ => Self::Other,
        }
    }
}

/// The event or object `type`, reduced to the values the readers act on. A longer string is never
/// retained.
#[derive(Default, Clone, Copy, PartialEq)]
enum Kind {
    #[default]
    Other,
    MessageStart,
    MessageDelta,
    MessageStop,
    ResponseCompleted,
    /// A provider error or a response that did not complete.
    Failure,
}

impl<'de> Deserialize<'de> for Kind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl de::Visitor<'_> for Visitor {
            type Value = Kind;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a type string")
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<Kind, E> {
                Ok(Kind::named(value))
            }
        }
        deserializer.deserialize_str(Visitor)
    }
}

/// The only keys read: every other field of the reply is skipped by the parser without being
/// built, so a reply's size cannot grow the parse state (and serde_json bounds nesting depth).
#[derive(Deserialize)]
struct Usage {
    input_tokens: Option<Number>,
    output_tokens: Option<Number>,
    prompt_tokens: Option<Number>,
    completion_tokens: Option<Number>,
}

#[derive(Deserialize)]
struct Inner {
    usage: Option<Usage>,
}

#[derive(Deserialize)]
struct Doc {
    #[serde(default, rename = "type")]
    kind: Kind,
    usage: Option<Usage>,
    message: Option<Inner>,
    response: Option<Inner>,
}

/// A count that is a non-negative integer within `u32`, or `Err` for any other present value.
fn count(value: &Option<Number>) -> Result<Option<u32>, ()> {
    match value {
        None => Ok(None),
        Some(number) => number
            .as_u64()
            .and_then(|count| u32::try_from(count).ok())
            .map(Some)
            .ok_or(()),
    }
}

impl Usage {
    /// `(input, output)` under the route's own key names; the other family's keys are not read.
    fn pair(&self, route: Route) -> Result<(Option<u32>, Option<u32>), ()> {
        let (input, output) = match route {
            Route::Chat => (&self.prompt_tokens, &self.completion_tokens),
            Route::Messages | Route::Responses => (&self.input_tokens, &self.output_tokens),
        };
        Ok((count(input)?, count(output)?))
    }
}

impl Reader {
    /// Both counts of one usage object, or nothing: a count never completes another object's.
    fn whole(&mut self, usage: &Usage) {
        match usage.pair(self.route) {
            // A second complete usage object contradicts the first.
            Ok((Some(_), Some(_))) if self.counted => self.invalid = true,
            Ok((Some(input), Some(output))) => {
                self.input = Some(input);
                self.output = Some(output);
                self.counted = true;
            }
            Ok(_) => {}
            Err(()) => self.invalid = true,
        }
    }

    fn parse(&mut self, bytes: &[u8], sse: bool) {
        let doc = match serde_json::from_slice::<Doc>(bytes) {
            Ok(doc) if doc.kind != Kind::Failure => doc,
            _ => {
                self.invalid = true;
                return;
            }
        };
        if !sse {
            if let Some(usage) = &doc.usage {
                self.whole(usage);
            }
            return;
        }
        // The event name and its data describe one event: a recognized name must agree with the
        // data's own type.
        if self.event != Kind::Other && self.event != doc.kind {
            self.invalid = true;
            return;
        }
        // After the terminator nothing else is evidence.
        if self.done || self.completed || self.stage == Stage::Stopped {
            if doc.usage.is_some() || doc.response.is_some() || doc.kind != Kind::Other {
                self.invalid = true;
            }
            return;
        }
        match (self.route, doc.kind) {
            // Anthropic restates cumulative counts across events: the latest wins, never a sum.
            (Route::Messages, Kind::MessageStart) => {
                if self.stage != Stage::Idle {
                    self.invalid = true;
                    return;
                }
                self.stage = Stage::Started;
                if let Some(usage) = doc.message.and_then(|message| message.usage) {
                    match usage.pair(self.route) {
                        // The start's output is a placeholder; only a delta supplies the final.
                        Ok((input, _)) => self.input = input,
                        Err(()) => self.invalid = true,
                    }
                }
            }
            (Route::Messages, Kind::MessageDelta) => {
                if self.stage == Stage::Idle {
                    self.invalid = true;
                    return;
                }
                self.stage = Stage::Delta;
                if let Some(usage) = &doc.usage {
                    match usage.pair(self.route) {
                        Ok((input, output)) => {
                            self.input = input.or(self.input);
                            self.output = output.or(self.output);
                        }
                        Err(()) => self.invalid = true,
                    }
                }
            }
            (Route::Messages, Kind::MessageStop) => {
                if self.stage == Stage::Delta {
                    self.stage = Stage::Stopped;
                } else {
                    self.invalid = true;
                }
            }
            (Route::Chat, _) => {
                if let Some(usage) = &doc.usage {
                    self.whole(usage);
                }
            }
            (Route::Responses, Kind::ResponseCompleted) => {
                if let Some(usage) = doc.response.and_then(|response| response.usage) {
                    self.whole(&usage);
                    self.completed = true;
                } else {
                    self.invalid = true;
                }
            }
            _ => {}
        }
    }

    fn sse_line(&mut self) {
        let line = std::mem::take(&mut self.buffer);
        let line = line.strip_suffix(b"\r").unwrap_or(&line);
        if line.is_empty() {
            // The event boundary.
            self.event = Kind::Other;
        } else if let Some(name) = line.strip_prefix(b"event:") {
            let name = name.strip_prefix(b" ").unwrap_or(name);
            // A failure event invalidates the exchange at once, whatever its data says.
            self.event = std::str::from_utf8(name).map_or(Kind::Other, Kind::named);
            if self.event == Kind::Failure {
                self.invalid = true;
            }
        } else if let Some(data) = line.strip_prefix(b"data:") {
            let data = data.strip_prefix(b" ").unwrap_or(data);
            if data == b"[DONE]" {
                if self.done {
                    self.invalid = true;
                }
                self.done = true;
            } else {
                self.parse(data, true);
            }
        }
    }

    fn too_big(&mut self) {
        self.oversize = true;
        self.mode = Mode::Unsupported;
        self.buffer = Vec::new();
    }

    /// Whether the reply carries the route's own completion evidence.
    fn complete(&self) -> bool {
        match (self.mode, self.route) {
            (Mode::Json, _) => self.counted,
            (Mode::Sse, Route::Messages) => {
                self.stage == Stage::Stopped && self.input.is_some() && self.output.is_some()
            }
            (Mode::Sse, Route::Chat) => self.done && self.counted,
            (Mode::Sse, Route::Responses) => self.completed && self.counted,
            _ => false,
        }
    }
}

impl UsageObserver for Reader {
    fn chunk(&mut self, bytes: &[u8]) {
        let mut bytes = bytes;
        if self.mode == Mode::Undecided {
            let lead = bytes
                .iter()
                .position(|b| !b.is_ascii_whitespace())
                .unwrap_or(bytes.len());
            self.skipped = self.skipped.saturating_add(lead);
            if self.skipped > MAX_BUFFERED {
                self.too_big();
                return;
            }
            bytes = &bytes[lead..];
            let Some(first) = bytes.first() else {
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
                if self.skipped + self.buffer.len() + bytes.len() > MAX_BUFFERED {
                    self.too_big();
                } else {
                    self.buffer.extend_from_slice(bytes);
                }
            }
            Mode::Sse => {
                for &byte in bytes {
                    if byte == b'\n' {
                        self.sse_line();
                    } else if self.buffer.len() >= MAX_BUFFERED {
                        self.too_big();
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
                        self.parse(&document, false);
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
                } else if let (true, Some(input), Some(output)) =
                    (self.complete(), self.input, self.output)
                {
                    Ok((input, output))
                } else {
                    Err(UsageUnknownReason::Missing)
                }
            }
        };
        self.meter.record(self.provider, outcome)
    }
}
