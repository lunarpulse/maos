#![forbid(unsafe_code)]

//! Pure GenAI span projection (Story 23-3 AC2–AC4; D-23-3-11…14).
//!
//! The projection takes **typed, already-sanitized** committed-row facts plus directed-task
//! windows and returns plain span data. It performs no I/O, owns no cursor, endpoint or
//! transport, and decodes no payload:
//!
//! - [`RowBody`] has no payload field for kind 9 (the prompt) or kind 18 (the tool arguments),
//!   so a caller cannot hand the projector content. Only the `intent` string is read, and only
//!   through [`validated_label`].
//! - Kind 29 enters as [`CostFacts`] (provider, model, the two token dimensions). `principal`,
//!   `attribution_*` and `task_ref` have no field here, so they cannot be exported.
//! - Kind 3 enters as [`HaltFacts`], and only for a halt **raise**: halt id, tag, policy id,
//!   the raw value and the threshold. The value becomes a coarse band; `derived_from` and the
//!   carry fields have no field here. A raise projects to one `maos.halt` point span that is
//!   its own trace (trace id = the row's frame id bytes) and is carried in the batch of the
//!   task window holding its Spirit. Kind 7 (`maos.capability`) is deliberately not projected:
//!   no kind-7 row carries a capability scope label.
//! - Every emitted attribute key of a GenAI span is in [`ALLOWED_ATTRIBUTE_KEYS`]; no Opt-In
//!   content attribute of the pinned convention exists in that list (D-23-3-04 A). The keys of
//!   the `maos.halt` span are the ones `SPAN_SCHEMA` lists for it.
//!
//! # Interface for the reader
//!
//! The durable reader ([`crate::durable_projection`]) turns each committed row into a
//! [`CommittedRow`]:
//! `insertion_id` the row's immutable database insertion id,
//! `frame_id` via [`frame_id_from_hex`], the row's `timestamp_ns` as is, kind 9 / 18 → the
//! `intent` only, kind 29 → [`CostFacts::from_payload`], kind 23 → the `provider_id` of its
//! typed payload and the **invoking Spirit's pid** (the kernel journals kind 23 with the pid
//! column `0` and the invoking id in the sender field; a row left at pid 0 joins no window and
//! is counted as unattributed). Windows come from the accept row and the terminal or reply
//! row of each directed task. [`project_genai`] joins rows to windows by pid and timestamp;
//! the reader's batches use the reader's own insertion-order attribution instead (a row
//! between a task's accept and terminal rows belongs to it, whatever its timestamp).

use std::collections::{BTreeMap, BTreeSet};

use maos_domain::cost::{CostAttributionPayload, CostDimension};
use maos_domain::ports::trace_sink::HaltSpanAttrs;

/// Pinned GenAI convention version (D-23-3-10 A); stated as `maos.semconv.genai` on the scope.
pub const GENAI_SEMCONV_VERSION: &str = "0.1.0";
/// Attribute key carrying [`GENAI_SEMCONV_VERSION`].
pub const GENAI_SEMCONV_ATTR: &str = "maos.semconv.genai";

/// `error.type` of a provider 429 / kind-23 row (D-23-3-12 A).
pub const ERROR_RATE_LIMITED: &str = "rate_limited";
/// `error.type` of a failed inference call whose cause the row does not record.
pub const ERROR_OTHER: &str = "_OTHER";

/// `maos.timing` value of every point span (D-23-3-13 A).
pub const TIMING_ROW_COMMIT: &str = "row_commit";
/// Name of the halt span (a `SPAN_SCHEMA` entry; status Error).
pub(crate) const HALT_SPAN_NAME: &str = "maos.halt";

/// The closed allow-list of exported span attribute keys (AC4). Content attributes
/// (`gen_ai.input.messages`, `gen_ai.output.messages`, `gen_ai.system_instructions`,
/// `gen_ai.tool.call.arguments`, `gen_ai.tool.call.result`, `gen_ai.tool.definitions`,
/// `gen_ai.prompt.variables`) and any principal/task-ref key are absent by design.
pub const ALLOWED_ATTRIBUTE_KEYS: &[&str] = &[
    "gen_ai.operation.name",
    "gen_ai.agent.name",
    "gen_ai.conversation.id",
    "gen_ai.provider.name",
    "gen_ai.request.model",
    "gen_ai.usage.input_tokens",
    "gen_ai.usage.output_tokens",
    "gen_ai.tool.name",
    "error.type",
    "maos.mcp.server",
    "maos.frame_id",
    "maos.timing",
];

const MAX_LABEL_LEN: usize = 128;

/// One directed-task window (D-23-3-11 A): the accept row to the terminal or reply row of one
/// Spirit. Both ends are inclusive and are committed-row `timestamp_ns` values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskWindow {
    /// The `TaskAssign` ULID bytes; they are the trace id.
    pub task_id: [u8; 16],
    pub spirit_pid: u32,
    /// The Spirit's name (becomes `gen_ai.agent.name` when it validates).
    pub spirit_name: String,
    pub start_ns: u64,
    pub end_ns: u64,
}

/// The cost-frame facts the projector may read (AC4: provider, model, the two token
/// dimensions). A negative or absent dimension is `None`/rejected, never exported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CostFacts {
    pub provider: String,
    pub model: String,
    pub tokens_in: Option<i64>,
    pub tokens_out: Option<i64>,
}

impl CostFacts {
    /// Read only the allowed fields of a decoded kind-29 payload.
    pub fn from_payload(payload: &CostAttributionPayload) -> Self {
        Self {
            provider: payload.provider.clone(),
            model: payload.model.clone(),
            tokens_in: payload.dimensions.get(&CostDimension::TokensIn).copied(),
            tokens_out: payload.dimensions.get(&CostDimension::TokensOut).copied(),
        }
    }
}

/// The facts of one kind-3 halt raise the projection may read. `derived_from` and every carry
/// field of the row have no field here, so they cannot be exported; the raw `value` only ever
/// becomes the coarse band of [`HaltSpanAttrs::bucket_value`]. Floats compare bitwise.
#[derive(Debug, Clone)]
pub struct HaltFacts {
    pub halt_id: String,
    pub tag: String,
    pub policy_id: String,
    pub value: f32,
    pub threshold: Option<f32>,
}

impl PartialEq for HaltFacts {
    fn eq(&self, other: &Self) -> bool {
        self.halt_id == other.halt_id
            && self.tag == other.tag
            && self.policy_id == other.policy_id
            && self.value.to_bits() == other.value.to_bits()
            && self.threshold.map(f32::to_bits) == other.threshold.map(f32::to_bits)
    }
}

impl Eq for HaltFacts {}

/// What a committed row contributes. There is deliberately no payload field on kinds 9 and 18.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowBody {
    /// Kind 9; intent `infer:{requested}->{actual}:{model}`.
    InferenceCall { intent: String },
    /// Kind 18; intent `mcp:{server}/{tool}`.
    McpInvocation { intent: String },
    /// Kind 23 (`rate_limited` chat span, D-23-3-12 A).
    RateLimited { provider_id: String },
    /// Kind 29.
    CostAttribution(CostFacts),
    /// Kind 3, a halt **raise** (never a receipt, termination marker or carry row).
    Halt(HaltFacts),
}

/// A committed Transparency-Log row reduced to the typed facts the projection may use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedRow {
    /// The row's immutable database insertion order (the log's autoincrement id). It alone
    /// orders call/cost pairing; timestamps and presentation order never do.
    pub insertion_id: i64,
    pub frame_id: [u8; 16],
    pub timestamp_ns: u64,
    pub spirit_pid: u32,
    pub body: RowBody,
}

/// Decode a 32-char hex frame id (`AuditEntry::frame_id_hex`).
pub fn frame_id_from_hex(hex: &str) -> Option<[u8; 16]> {
    if hex.len() != 32 || !hex.is_ascii() {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpanKind {
    Internal,
    Client,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttrValue {
    Str(String),
    Int(i64),
}

/// A projected span, ready for a later exporter conversion. Ids are deterministic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectedSpan {
    pub trace_id: [u8; 16],
    pub span_id: [u8; 8],
    pub parent_span_id: Option<[u8; 8]>,
    pub name: String,
    pub kind: SpanKind,
    pub start_ns: u64,
    pub end_ns: u64,
    /// Keys are all in [`ALLOWED_ATTRIBUTE_KEYS`], except on `maos.halt` (the schema's halt keys);
    /// order is fixed per span type.
    pub attributes: Vec<(&'static str, AttrValue)>,
}

impl ProjectedSpan {
    /// The `error.type` value, when the span records a failure.
    pub fn error_type(&self) -> Option<&str> {
        self.attributes.iter().find_map(|(k, v)| match (*k, v) {
            ("error.type", AttrValue::Str(s)) => Some(s.as_str()),
            _ => None,
        })
    }

    /// Whether the span's status is Error: a failed call (`error.type`) or a raised halt
    /// (`maos.halt`, status rule `Error` in the span schema).
    pub fn is_error(&self) -> bool {
        self.error_type().is_some() || self.name == HALT_SPAN_NAME
    }

    fn int_attr(&self, key: &str) -> Option<i64> {
        self.attributes
            .iter()
            .find_map(|(k, v)| match (*k == key, v) {
                (true, AttrValue::Int(n)) => Some(*n),
                _ => None,
            })
    }
}

/// Exact token sums (no float, no saturation).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TokenTotals {
    pub input: u128,
    pub output: u128,
}

/// One task's trace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectedTrace {
    pub trace_id: [u8; 16],
    /// `invoke_agent` first, then the point spans in `(timestamp_ns, frame_id)` order.
    pub spans: Vec<ProjectedSpan>,
    /// Sum of the valid `TokensIn`/`TokensOut` over the window's cost frames.
    pub cost_frame_totals: TokenTotals,
    /// Sum of `gen_ai.usage.*` over the trace's `chat` spans.
    pub span_usage_totals: TokenTotals,
}

impl ProjectedTrace {
    /// AC3: the span usage equals the cost frames of the window.
    pub fn usage_reconciled(&self) -> bool {
        self.cost_frame_totals == self.span_usage_totals
    }
}

/// The projection result plus the counters the story names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GenAiProjection {
    /// Ordered by `(window start, task id)`.
    pub traces: Vec<ProjectedTrace>,
    /// Kind 9/18/23 rows (D-23-3-11 A) and cost rows outside every window.
    pub unattributed_rows: u64,
    /// Cost rows with no inference call to pair with.
    pub unpaired_cost_rows: u64,
    /// Successful inference calls with no cost row.
    pub unpaired_calls: u64,
    /// Cost rows with a negative token dimension (not exported, not summed).
    pub invalid_cost_rows: u64,
    /// Labels (model, tool, server, provider, agent) refused by [`validated_label`].
    pub rejected_labels: u64,
    /// Rows whose intent did not have the expected shape.
    pub malformed_intents: u64,
    /// Repeated `frame_id`s dropped (at-least-once re-read).
    pub duplicate_rows: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectionError {
    /// A window with `end_ns < start_ns`.
    InvertedWindow { task_id: [u8; 16] },
    /// Two windows of one Spirit intersect (D-22-4-09 A: one running task per Spirit).
    OverlappingWindows { spirit_pid: u32 },
    /// Two windows share a task id.
    DuplicateTask { task_id: [u8; 16] },
}

impl std::fmt::Display for ProjectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvertedWindow { .. } => f.write_str("task window ends before it starts"),
            Self::OverlappingWindows { spirit_pid } => {
                write!(f, "overlapping task windows for spirit pid {spirit_pid}")
            }
            Self::DuplicateTask { .. } => f.write_str("two windows share one task id"),
        }
    }
}

impl std::error::Error for ProjectionError {}

// ---------------------------------------------------------------------------------------------
// Label validation
// ---------------------------------------------------------------------------------------------

const CREDENTIAL_PREFIXES: &[&str] = &[
    "sk-", "ghp_", "gho_", "ghs_", "ghu_", "ghc_", "ghr_", "AKIA", "ASIA", "AIza", "ya29.", "xox",
    "eyJ",
];

/// A model, tool, server, provider or agent label that is safe to export: 1–128 ASCII
/// characters from `[A-Za-z0-9._:/+-]`, no run of 32 or more hex digits, and no credential
/// prefix at a token boundary. Anything else (an e-mail address, a sentence, a secret-shaped
/// string) is refused, never repaired.
pub fn validated_label(text: &str) -> Option<&str> {
    if text.is_empty() || text.len() > MAX_LABEL_LEN {
        return None;
    }
    if !text
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'/' | b'+' | b'-'))
    {
        return None;
    }
    if text
        .split(|c: char| !c.is_ascii_hexdigit())
        .any(|run| run.len() >= 32)
    {
        return None;
    }
    let bytes = text.as_bytes();
    for prefix in CREDENTIAL_PREFIXES {
        let mut from = 0;
        while let Some(pos) = text[from..].find(prefix) {
            let at = from + pos;
            if at == 0 || !bytes[at - 1].is_ascii_alphanumeric() {
                return None;
            }
            from = at + 1;
        }
    }
    Some(text)
}

/// Map a provider id to the well-known `gen_ai.provider.name` value where one exists; any other
/// validated id is kept as written.
fn provider_name(id: &str) -> Option<String> {
    let id = validated_label(id)?;
    Some(
        match id {
            "anthropic" => "anthropic",
            "openai" => "openai",
            "gemini" | "google" => "gcp.gemini",
            "vertex" | "vertex_ai" => "gcp.vertex_ai",
            "azure-openai" | "azure_openai" => "azure.ai.openai",
            "bedrock" => "aws.bedrock",
            "mistral" => "mistral_ai",
            other => other,
        }
        .to_string(),
    )
}

/// `infer:{requested}->{actual}:{model}`; `actual` is `unknown` when the call failed and the
/// model is `default` when none was named. The model may itself contain `:`.
struct InferIntent<'a> {
    requested: &'a str,
    actual: &'a str,
    model: &'a str,
}

fn parse_infer_intent(intent: &str) -> Option<InferIntent<'_>> {
    let rest = intent.strip_prefix("infer:")?;
    let (requested, tail) = rest.split_once("->")?;
    let (actual, model) = tail.split_once(':')?;
    Some(InferIntent {
        requested,
        actual,
        model,
    })
}

/// `mcp:{server}/{tool}`.
fn parse_mcp_intent(intent: &str) -> Option<(&str, &str)> {
    intent.strip_prefix("mcp:")?.split_once('/')
}

// ---------------------------------------------------------------------------------------------
// Deterministic identifiers
// ---------------------------------------------------------------------------------------------

/// FNV-1a 64 with a final avalanche. Deterministic and dependency-free; an identifier, not a
/// security primitive. Never returns the invalid all-zero span id.
fn span_id(domain: &[u8], frame_id: &[u8; 16]) -> [u8; 8] {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in domain.iter().chain(frame_id.iter()) {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    if h == 0 {
        h = 1;
    }
    h.to_be_bytes()
}

/// Crockford base32 ULID text of 16 bytes (`gen_ai.conversation.id`).
pub fn ulid_string(id: &[u8; 16]) -> String {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let v = u128::from_be_bytes(*id);
    (0..26)
        .map(|i| ALPHABET[((v >> (5 * (25 - i))) & 31) as usize] as char)
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// ---------------------------------------------------------------------------------------------
// Projection
// ---------------------------------------------------------------------------------------------

struct Call {
    frame_id: [u8; 16],
    timestamp_ns: u64,
    window: Option<usize>,
    span: PendingSpan,
    usage: Option<(Option<i64>, Option<i64>)>,
}

enum PendingSpan {
    Chat {
        provider: Option<String>,
        model: Option<String>,
        error: Option<&'static str>,
    },
    Tool {
        server: Option<String>,
        tool: Option<String>,
    },
    Halt {
        halt_id: Option<String>,
        tag: Option<String>,
        predicate_kind: Option<String>,
        threshold: String,
        value_band: &'static str,
    },
}

/// Project committed rows into one trace per directed task.
///
/// The task window of every row is determined first. Call/cost pairing then runs per task
/// window, in `insertion_id` order (never by timestamp), so nothing carries across two tasks of
/// one PID and unattributed rows never pair. Span emission order is `(timestamp_ns, frame_id)`.
/// The output depends only on the *set* of windows and rows: input order is irrelevant.
pub fn project_genai(
    windows: &[TaskWindow],
    rows: &[CommittedRow],
) -> Result<GenAiProjection, ProjectionError> {
    project_with(windows, rows, Membership::ByTimestamp)
}

/// How a row is assigned to a window.
#[derive(Clone, Copy)]
enum Membership {
    /// By Spirit pid and `start_ns <= timestamp_ns <= end_ns` (rows of unknown provenance).
    ByTimestamp,
    /// Every row belongs to the one window given: the caller built the set by insertion
    /// order between the task's accept and terminal rows.
    Attached,
}

/// Project the rows a caller attached to ONE task window (the durable reader's batch):
/// membership is the caller's, so no timestamp can drop a row. Everything else is as
/// [`project_genai`].
pub(crate) fn project_attached(
    window: &TaskWindow,
    rows: &[CommittedRow],
) -> Result<GenAiProjection, ProjectionError> {
    project_with(std::slice::from_ref(window), rows, Membership::Attached)
}

fn project_with(
    windows: &[TaskWindow],
    rows: &[CommittedRow],
    membership: Membership,
) -> Result<GenAiProjection, ProjectionError> {
    let mut out = GenAiProjection::default();

    // Windows: validate, order, reject ambiguity.
    let mut windows: Vec<&TaskWindow> = windows.iter().collect();
    windows.sort_by_key(|w| (w.start_ns, w.task_id));
    let mut seen_tasks = BTreeSet::new();
    for w in &windows {
        if w.end_ns < w.start_ns {
            return Err(ProjectionError::InvertedWindow { task_id: w.task_id });
        }
        if !seen_tasks.insert(w.task_id) {
            return Err(ProjectionError::DuplicateTask { task_id: w.task_id });
        }
    }
    let mut last_end: BTreeMap<u32, u64> = BTreeMap::new();
    for w in &windows {
        if let Some(prev_end) = last_end.get(&w.spirit_pid) {
            if w.start_ns <= *prev_end {
                return Err(ProjectionError::OverlappingWindows {
                    spirit_pid: w.spirit_pid,
                });
            }
        }
        last_end.insert(w.spirit_pid, w.end_ns);
    }

    // Rows: order and de-duplicate by frame id.
    let mut ordered: Vec<&CommittedRow> = rows.iter().collect();
    ordered.sort_by_key(|r| (r.insertion_id, r.frame_id));
    let mut seen_frames = BTreeSet::new();
    ordered.retain(|r| {
        let fresh = seen_frames.insert(r.frame_id);
        if !fresh {
            out.duplicate_rows += 1;
        }
        fresh
    });

    // Task window first (windows of one pid are disjoint, so the match is unique). Rows a
    // caller already attributed to the one window belong to it whatever their timestamp: a
    // clock step back during a task must not remove spans or break the token equality.
    let find_window = |pid: u32, ts: u64| match membership {
        Membership::Attached => (!windows.is_empty()).then_some(0),
        Membership::ByTimestamp => windows
            .iter()
            .position(|w| w.spirit_pid == pid && w.start_ns <= ts && ts <= w.end_ns),
    };

    // Phase 1: build call/tool rows, pair successful inference calls with cost rows inside one
    // task window by insertion order (the cost frame is journaled right after its call row).
    let mut calls: Vec<Call> = Vec::new();
    type PendingCall = (usize, String, Option<String>);
    let mut pending: BTreeMap<usize, Vec<PendingCall>> = BTreeMap::new();
    // Cost rows kept with their window for the totals.
    let mut cost_rows: Vec<(Option<usize>, Option<i64>, Option<i64>)> = Vec::new();

    for row in &ordered {
        let row_window = find_window(row.spirit_pid, row.timestamp_ns);
        match &row.body {
            RowBody::InferenceCall { intent } => {
                let Some(parsed) = parse_infer_intent(intent) else {
                    out.malformed_intents += 1;
                    calls.push(Call {
                        frame_id: row.frame_id,
                        timestamp_ns: row.timestamp_ns,
                        window: row_window,
                        span: PendingSpan::Chat {
                            provider: None,
                            model: None,
                            error: Some(ERROR_OTHER),
                        },
                        usage: None,
                    });
                    continue;
                };
                let failed = parsed.actual == "unknown";
                let provider_src = if failed {
                    parsed.requested
                } else {
                    parsed.actual
                };
                let provider = label_or_count(provider_name(provider_src), &mut out);
                let model_checked = (parsed.model != "default").then_some(parsed.model);
                let model = model_checked
                    .and_then(|m| label_or_count(validated_label(m).map(str::to_string), &mut out));
                let idx = calls.len();
                calls.push(Call {
                    frame_id: row.frame_id,
                    timestamp_ns: row.timestamp_ns,
                    window: row_window,
                    span: PendingSpan::Chat {
                        provider,
                        model,
                        error: failed.then_some(ERROR_OTHER),
                    },
                    usage: None,
                });
                if !failed {
                    if let Some(w) = row_window {
                        pending.entry(w).or_default().push((
                            idx,
                            provider_src.to_string(),
                            model_checked.map(str::to_string),
                        ));
                    }
                }
            }
            RowBody::McpInvocation { intent } => {
                let (server, tool) = match parse_mcp_intent(intent) {
                    Some((s, t)) => (
                        label_or_count(validated_label(s).map(str::to_string), &mut out),
                        label_or_count(validated_label(t).map(str::to_string), &mut out),
                    ),
                    None => {
                        out.malformed_intents += 1;
                        (None, None)
                    }
                };
                calls.push(Call {
                    frame_id: row.frame_id,
                    timestamp_ns: row.timestamp_ns,
                    window: row_window,
                    span: PendingSpan::Tool { server, tool },
                    usage: None,
                });
            }
            RowBody::RateLimited { provider_id } => {
                let provider = label_or_count(provider_name(provider_id), &mut out);
                calls.push(Call {
                    frame_id: row.frame_id,
                    timestamp_ns: row.timestamp_ns,
                    window: row_window,
                    span: PendingSpan::Chat {
                        provider,
                        model: None,
                        error: Some(ERROR_RATE_LIMITED),
                    },
                    usage: None,
                });
            }
            RowBody::Halt(halt) => {
                let halt_id =
                    label_or_count(validated_label(&halt.halt_id).map(str::to_string), &mut out);
                let tag = label_or_count(validated_label(&halt.tag).map(str::to_string), &mut out);
                // `predicate_kind` is the policy id, as in `HaltTelemetryEntry` (the one
                // builder of the live halt span's attributes).
                let predicate_kind = label_or_count(
                    validated_label(&halt.policy_id).map(str::to_string),
                    &mut out,
                );
                calls.push(Call {
                    frame_id: row.frame_id,
                    timestamp_ns: row.timestamp_ns,
                    window: row_window,
                    span: PendingSpan::Halt {
                        halt_id,
                        tag,
                        predicate_kind,
                        // As the live sink formats it: the number as text, `none` when absent.
                        threshold: halt
                            .threshold
                            .map_or_else(|| "none".to_string(), |t| t.to_string()),
                        value_band: HaltSpanAttrs::bucket_value(halt.value, halt.threshold),
                    },
                    usage: None,
                });
            }
            RowBody::CostAttribution(cost) => {
                let valid =
                    cost.tokens_in.is_none_or(|n| n >= 0) && cost.tokens_out.is_none_or(|n| n >= 0);
                if !valid {
                    out.invalid_cost_rows += 1;
                    continue;
                }
                cost_rows.push((row_window, cost.tokens_in, cost.tokens_out));
                let Some(w) = row_window else {
                    continue; // counted as unattributed with the totals below
                };
                let wanted = (!cost.model.is_empty()).then_some(cost.model.as_str());
                let matched = pending.get_mut(&w).and_then(|queue| {
                    // Exact provider/model first (earliest by insertion order).
                    let exact = queue
                        .iter()
                        .position(|(_, p, m)| p == &cost.provider && m.as_deref() == wanted);
                    let pos = match exact {
                        Some(pos) => pos,
                        None => {
                            // Model-less fallback only when exactly one candidate remains.
                            let mut cands = queue.iter().enumerate().filter(|(_, (_, p, m))| {
                                p == &cost.provider && (m.is_none() || wanted.is_none())
                            });
                            let first = cands.next()?.0;
                            if cands.next().is_some() {
                                return None;
                            }
                            first
                        }
                    };
                    Some(queue.remove(pos))
                });
                match matched {
                    Some((idx, _, _)) => calls[idx].usage = Some((cost.tokens_in, cost.tokens_out)),
                    None => out.unpaired_cost_rows += 1,
                }
            }
        }
    }
    out.unpaired_calls = pending.values().map(|q| q.len() as u64).sum();

    // Phase 2: attribute by window.

    let mut traces: Vec<ProjectedTrace> = windows
        .iter()
        .map(|w| {
            let name_attr = validated_label(&w.spirit_name);
            if name_attr.is_none() {
                out.rejected_labels += 1;
            }
            let mut attributes = vec![(
                "gen_ai.operation.name",
                AttrValue::Str("invoke_agent".into()),
            )];
            let name = match name_attr {
                Some(n) => {
                    attributes.push(("gen_ai.agent.name", AttrValue::Str(n.to_string())));
                    format!("invoke_agent {n}")
                }
                None => "invoke_agent".to_string(),
            };
            attributes.push((
                "gen_ai.conversation.id",
                AttrValue::Str(ulid_string(&w.task_id)),
            ));
            ProjectedTrace {
                trace_id: w.task_id,
                spans: vec![ProjectedSpan {
                    trace_id: w.task_id,
                    span_id: span_id(b"invoke_agent", &w.task_id),
                    parent_span_id: None,
                    name,
                    kind: SpanKind::Internal,
                    start_ns: w.start_ns,
                    end_ns: w.end_ns,
                    attributes,
                }],
                cost_frame_totals: TokenTotals::default(),
                span_usage_totals: TokenTotals::default(),
            }
        })
        .collect();

    let mut emit: Vec<&Call> = calls.iter().collect();
    emit.sort_by_key(|c| (c.timestamp_ns, c.frame_id));
    for call in emit {
        let Some(w) = call.window else {
            out.unattributed_rows += 1;
            continue;
        };
        let trace = &mut traces[w];
        let parent = trace.spans[0].span_id;
        let mut attributes: Vec<(&'static str, AttrValue)> = Vec::new();
        let (name, kind, domain): (String, SpanKind, &[u8]) = match &call.span {
            PendingSpan::Chat {
                provider,
                model,
                error,
            } => {
                attributes.push(("gen_ai.operation.name", AttrValue::Str("chat".into())));
                if let Some(p) = provider {
                    attributes.push(("gen_ai.provider.name", AttrValue::Str(p.clone())));
                }
                if let Some(m) = model {
                    attributes.push(("gen_ai.request.model", AttrValue::Str(m.clone())));
                }
                if let Some((tin, tout)) = call.usage {
                    if let Some(n) = tin {
                        attributes.push(("gen_ai.usage.input_tokens", AttrValue::Int(n)));
                    }
                    if let Some(n) = tout {
                        attributes.push(("gen_ai.usage.output_tokens", AttrValue::Int(n)));
                    }
                }
                if let Some(e) = error {
                    attributes.push(("error.type", AttrValue::Str((*e).to_string())));
                }
                let name = model
                    .as_ref()
                    .map_or_else(|| "chat".to_string(), |m| format!("chat {m}"));
                (name, SpanKind::Client, &b"chat"[..])
            }
            PendingSpan::Tool { server, tool } => {
                attributes.push((
                    "gen_ai.operation.name",
                    AttrValue::Str("execute_tool".into()),
                ));
                if let Some(t) = tool {
                    attributes.push(("gen_ai.tool.name", AttrValue::Str(t.clone())));
                }
                if let Some(s) = server {
                    attributes.push(("maos.mcp.server", AttrValue::Str(s.clone())));
                }
                let name = tool.as_ref().map_or_else(
                    || "execute_tool".to_string(),
                    |t| format!("execute_tool {t}"),
                );
                (name, SpanKind::Internal, &b"tool"[..])
            }
            PendingSpan::Halt {
                halt_id,
                tag,
                predicate_kind,
                threshold,
                value_band,
            } => {
                // A raised halt is its own trace: the trace id is the row's frame id and the
                // span has no parent. The span still travels in the batch of the task window
                // that holds its Spirit, so it is acknowledged (and re-sent) with that batch.
                let mut halt_attrs: Vec<(&'static str, AttrValue)> = Vec::with_capacity(7);
                if let Some(v) = halt_id {
                    halt_attrs.push(("maos.halt_id", AttrValue::Str(v.clone())));
                }
                if let Some(v) = tag {
                    halt_attrs.push(("maos.tag", AttrValue::Str(v.clone())));
                }
                if let Some(v) = predicate_kind {
                    halt_attrs.push(("maos.predicate_kind", AttrValue::Str(v.clone())));
                }
                halt_attrs.push(("maos.threshold", AttrValue::Str(threshold.clone())));
                halt_attrs.push(("maos.value_band", AttrValue::Str((*value_band).to_string())));
                halt_attrs.push(("maos.frame_id", AttrValue::Str(hex(&call.frame_id))));
                halt_attrs.push(("maos.timing", AttrValue::Str(TIMING_ROW_COMMIT.into())));
                trace.spans.push(ProjectedSpan {
                    trace_id: call.frame_id,
                    span_id: span_id(b"halt", &call.frame_id),
                    parent_span_id: None,
                    name: HALT_SPAN_NAME.to_string(),
                    kind: SpanKind::Internal,
                    start_ns: call.timestamp_ns,
                    end_ns: call.timestamp_ns,
                    attributes: halt_attrs,
                });
                continue;
            }
        };
        attributes.push(("maos.frame_id", AttrValue::Str(hex(&call.frame_id))));
        attributes.push(("maos.timing", AttrValue::Str(TIMING_ROW_COMMIT.into())));
        let span = ProjectedSpan {
            trace_id: trace.trace_id,
            span_id: span_id(domain, &call.frame_id),
            parent_span_id: Some(parent),
            name,
            kind,
            start_ns: call.timestamp_ns,
            end_ns: call.timestamp_ns,
            attributes,
        };
        trace.span_usage_totals.input += span
            .int_attr("gen_ai.usage.input_tokens")
            .map_or(0, |n| n as u128);
        trace.span_usage_totals.output += span
            .int_attr("gen_ai.usage.output_tokens")
            .map_or(0, |n| n as u128);
        trace.spans.push(span);
    }

    for (window, tin, tout) in cost_rows {
        match window {
            Some(w) => {
                traces[w].cost_frame_totals.input += tin.map_or(0, |n| n as u128);
                traces[w].cost_frame_totals.output += tout.map_or(0, |n| n as u128);
            }
            None => out.unattributed_rows += 1,
        }
    }

    out.traces = traces;
    Ok(out)
}

fn label_or_count(label: Option<String>, out: &mut GenAiProjection) -> Option<String> {
    if label.is_none() {
        out.rejected_labels += 1;
    }
    label
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allow_list_has_no_content_keys() {
        for key in ALLOWED_ATTRIBUTE_KEYS {
            assert!(!key.contains("messages") && !key.contains("arguments"));
        }
    }
}
