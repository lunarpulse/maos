//! [`AuditSource`] over the real `maos-iac` Transparency Log (live table plus unexpired sealed
//! segments, in insertion order). Enabled by the `iac-reader` feature.
//!
//! Only typed facts leave this module (D-23-3-04 A): kind 9 and 18 rows give their `intent`
//! and nothing of the payload (the read never selects those payload bytes); kind 29 gives
//! provider, model and the two token dimensions;
//! kind 23 gives the `provider_id`; the task rows give only the task id, the Spirit's name and
//! the fact that the task ended; kind 3 gives, for a halt raise only, the halt id, tag, policy
//! id, value and threshold (`halt_fact` states which rows are raises).

use std::sync::Arc;

use maos_domain::cost::CostAttributionPayload;
use maos_iac::adapter::mailbox::{reply_correlation, ReplyLabel};
use maos_iac::{AuditError, FrameFilter, FrameKind, TransparencyLogAdapter, TransparencyLogEntry};

use super::{ulid_from_string, AuditSource, ExpiredRange, RowFact, SourceError, SourceRow};
use crate::genai_projection::{frame_id_from_hex, CostFacts, HaltFacts, RowBody};

/// Resolves the invoking Spirit id of a kind-23 row (its sender field) to the Spirit's pid.
/// The kernel journals kind 23 with pid column 0; an unresolved id leaves the row unattributed.
pub type PidResolver = Arc<dyn Fn(&str) -> Option<u32> + Send + Sync>;

/// The Transparency Log as an [`AuditSource`].
pub struct IacAuditSource {
    log: Arc<TransparencyLogAdapter>,
    resolve_pid: PidResolver,
    task_reply_prefix: String,
}

impl IacAuditSource {
    #[must_use]
    pub fn new(log: Arc<TransparencyLogAdapter>, resolve_pid: PidResolver) -> Self {
        let mut prefix = reply_correlation(ReplyLabel::Task, [0; 16]);
        prefix.truncate(prefix.len() - 32);
        Self {
            log,
            resolve_pid,
            task_reply_prefix: prefix,
        }
    }

    fn classify(&self, entry: &TransparencyLogEntry) -> (u32, RowFact) {
        let pid = entry.spirit_pid;
        match entry.kind {
            FrameKind::InferenceCall => (
                pid,
                RowFact::Genai(RowBody::InferenceCall {
                    intent: entry.intent.clone(),
                }),
            ),
            FrameKind::McpInvocation => (
                pid,
                RowFact::Genai(RowBody::McpInvocation {
                    intent: entry.intent.clone(),
                }),
            ),
            FrameKind::RateLimited => {
                let provider = payload_field(&entry.payload_redacted, "RateLimited", "provider_id");
                let invoking = (self.resolve_pid)(&entry.from_spirit_id).unwrap_or(0);
                match provider {
                    Some(provider_id) => (
                        invoking,
                        RowFact::Genai(RowBody::RateLimited { provider_id }),
                    ),
                    None => (invoking, RowFact::Malformed),
                }
            }
            FrameKind::CostAttribution => {
                match serde_json::from_slice::<CostAttributionPayload>(&entry.payload_redacted) {
                    Ok(payload) => (
                        pid,
                        RowFact::Genai(RowBody::CostAttribution(CostFacts::from_payload(&payload))),
                    ),
                    Err(_) => (pid, RowFact::Malformed),
                }
            }
            FrameKind::TelemetryEvent => (pid, task_event(&entry.intent)),
            FrameKind::TaskComplete => {
                if let Some(hex) = entry
                    .correlation_id
                    .as_deref()
                    .and_then(|c| c.strip_prefix(self.task_reply_prefix.as_str()))
                {
                    return match frame_id_from_hex(hex) {
                        Some(task_id) => (pid, RowFact::TaskEnded { task_id }),
                        None => (pid, RowFact::Malformed),
                    };
                }
                if entry.intent == "task.orphaned" {
                    let task = payload_field(&entry.payload_redacted, "", "task_id")
                        .and_then(|turn| turn.strip_prefix("turn:").and_then(ulid_from_string));
                    return match task {
                        Some(task_id) => (pid, RowFact::TaskEnded { task_id }),
                        None => (pid, RowFact::Malformed),
                    };
                }
                (pid, RowFact::Other)
            }
            FrameKind::EpistemicHalt => (pid, halt_fact(entry)),
            _ => (pid, RowFact::Other),
        }
    }
}

/// `task.<ULID>:accepted` is the accept row; `task.<ULID>:<state>` any other state is terminal.
fn task_event(intent: &str) -> RowFact {
    let Some(rest) = intent.strip_prefix("task.") else {
        return RowFact::Other;
    };
    let Some((id, state)) = rest.split_once(':') else {
        return RowFact::Other;
    };
    let Some(task_id) = ulid_from_string(id) else {
        return RowFact::Other;
    };
    if state == "accepted" {
        RowFact::TaskAccepted {
            task_id,
            spirit_name: String::new(),
        }
    } else if state.is_empty() {
        RowFact::Other
    } else {
        RowFact::TaskEnded { task_id }
    }
}

/// The only fields of a halt raise this module ever reads (D-23-3-14 A). `derived_from`, the
/// carry fields and anything else in the payload are never copied out.
struct HaltFields {
    halt_id: String,
    tag: String,
    policy_id: String,
    value: f32,
    threshold: Option<f32>,
}

/// Classify one kind-3 row: a halt **raise** becomes [`RowFact::Halt`]; every other kind-3 row
/// is [`RowFact::Other`]. The rule is the one the audit readers already apply
/// (`maos-audit` `halts::unresolved_halts`, `maos-bin` `orphaned_halts`) and the writers
/// dictate:
///
/// - a termination marker is written with an empty payload (`halt/termination.rs` `marker`);
/// - a receipt carries `terminal_state` (`HaltReceipt`), and its serialization-failure fallback
///   carries `error`; a raise (`EpistemicHaltPayload`) has neither field;
/// - a raise is a kernel-writer row, no sender and no addressee: a frame a Spirit routed
///   through the bus is not an invocation;
/// - the carry row (`halt_carry.rs`) repeats the original raise's payload plus the carry
///   fields and is the only kind-3 row with a correlation id; the raise itself is the row
///   exported, so the carry row is not a second raise (a raise whose Spirit-supplied tag
///   happens to read `halt.carried` is still a raise);
/// - a row with no `halt_id` is no raise (the audit readers skip it the same way).
///
/// A row that passes those rules and still cannot be read as a raise (not a JSON object, an
/// empty or non-text `halt_id`, a badly typed `tag`, `policy_id`, `value` or `threshold`) is
/// [`RowFact::Malformed`]: counted, never guessed.
fn halt_fact(entry: &TransparencyLogEntry) -> RowFact {
    if entry.payload_redacted.is_empty()
        || !entry.from_spirit_id.is_empty()
        || !entry.to_spirit_id.is_empty()
        || entry.correlation_id.is_some()
    {
        return RowFact::Other;
    }
    let Ok(serde_json::Value::Object(object)) =
        serde_json::from_slice::<serde_json::Value>(&entry.payload_redacted)
    else {
        return RowFact::Malformed;
    };
    if object.contains_key("terminal_state") || object.contains_key("error") {
        return RowFact::Other;
    }
    if object.get("halt_id").is_none_or(serde_json::Value::is_null) {
        return RowFact::Other;
    }
    match halt_fields(&object) {
        Some(fields) => RowFact::Halt(HaltFacts {
            halt_id: fields.halt_id,
            tag: fields.tag,
            policy_id: fields.policy_id,
            value: fields.value,
            threshold: fields.threshold,
        }),
        None => RowFact::Malformed,
    }
}

/// The typed halt fields of a payload object; a missing `tag`, `policy_id` or `value` takes
/// the typed payload's default (pre-3.3 payloads), a wrongly typed or non-finite one fails.
fn halt_fields(object: &serde_json::Map<String, serde_json::Value>) -> Option<HaltFields> {
    let text = |key: &str| match object.get(key) {
        None => Some(String::new()),
        Some(serde_json::Value::String(text)) => Some(text.clone()),
        Some(_) => None,
    };
    let number = |value: &serde_json::Value| {
        let number = value.as_f64()? as f32;
        number.is_finite().then_some(number)
    };
    let halt_id = text("halt_id").filter(|id| !id.is_empty())?;
    let value = match object.get("value") {
        None => 0.0,
        Some(value) => number(value)?,
    };
    let threshold = match object.get("threshold") {
        None | Some(serde_json::Value::Null) => None,
        Some(threshold) => Some(number(threshold)?),
    };
    Some(HaltFields {
        halt_id,
        tag: text("tag")?,
        policy_id: text("policy_id")?,
        value,
        threshold,
    })
}

/// A top-level string field, or the same field under a one-key wrapper object.
fn payload_field(bytes: &[u8], wrapper: &str, key: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let direct = value.get(key).and_then(serde_json::Value::as_str);
    let wrapped = || {
        value
            .get(wrapper)
            .and_then(|inner| inner.get(key))
            .and_then(serde_json::Value::as_str)
    };
    direct.or_else(wrapped).map(str::to_owned)
}

fn source_error(error: &AuditError) -> SourceError {
    SourceError(error.to_string())
}

/// Pause after every page read from the log. Every request-path audit write takes the log's
/// connection mutex; the projector reads one page per call with no other pacing, so this short
/// sleep (a few milliseconds, negligible against the export interval) keeps back-to-back
/// pages from starving those writers.
const PAGE_PAUSE: std::time::Duration = std::time::Duration::from_millis(5);

impl AuditSource for IacAuditSource {
    fn high_water(&self) -> Result<i64, SourceError> {
        self.log.max_insertion_id().map_err(|e| source_error(&e))
    }

    fn frame_at(&self, insertion_id: i64) -> Result<Option<[u8; 16]>, SourceError> {
        let rows = self
            .log
            .query_frames_unpayloaded(FrameFilter {
                order_by_insertion: true,
                cursor_insertion_id: Some(insertion_id.saturating_sub(1)),
                limit: Some(1),
                ..FrameFilter::default()
            })
            .map_err(|e| source_error(&e))?;
        Ok(rows
            .first()
            .filter(|row| row.insertion_id == insertion_id)
            .map(|row| row.frame_id))
    }

    fn expired_ranges(&self) -> Result<Vec<ExpiredRange>, SourceError> {
        Ok(self
            .log
            .segment_registry()
            .map_err(|e| source_error(&e))?
            .into_iter()
            .filter(|segment| segment.expired_at_ns.is_some())
            .map(|segment| ExpiredRange {
                seq: segment.seq,
                first_rowid: segment.first_rowid,
                last_rowid: segment.last_rowid,
            })
            .collect())
    }

    fn read_after(&self, after: i64, limit: usize) -> Result<Vec<SourceRow>, SourceError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let entries = self
            .log
            .query_frames_unpayloaded(FrameFilter {
                order_by_insertion: true,
                cursor_insertion_id: Some(after),
                limit: Some(limit),
                ..FrameFilter::default()
            })
            .map_err(|e| source_error(&e))?;
        // The log's connection lock is already released; give request-path audit writers the
        // window to take it before the next page's read starts.
        if !entries.is_empty() {
            std::thread::sleep(PAGE_PAUSE);
        }
        let mut rows = Vec::with_capacity(entries.len());
        for entry in entries {
            let (pid, mut fact) = self.classify(&entry);
            if let RowFact::TaskAccepted { spirit_name, .. } = &mut fact {
                *spirit_name =
                    payload_field(&entry.payload_redacted, "", "spirit_id").unwrap_or_default();
            }
            rows.push(SourceRow {
                insertion_id: entry.insertion_id,
                frame_id: entry.frame_id,
                timestamp_ns: entry.timestamp_ns,
                spirit_pid: pid,
                boot_nonce: entry.boot_nonce,
                fact,
            });
        }
        Ok(rows)
    }
}
