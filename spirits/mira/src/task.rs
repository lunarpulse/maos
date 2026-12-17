//! Story 22-8 — Mira's **directed task**: the native leg of `maosctl ask mira "<incident>"`.
//!
//! The host hands [`Mira::handle_task`] one incident text. Mira turns it into an
//! [`AnomalySignal`] (the JSON itself, or — only for other text — one `provider.complete`
//! call through the host-bound [`InferencePort`]), diagnoses it **deterministically**
//! ([`Mira::diagnose`], unchanged: NFR-Testability-1), keeps one Markdown record per diagnosed
//! subject through the host-bound [`DiagnosisMemory`], raises her diagnostic-confidence scalar at
//! her halt boundary, hands the read-only advisory to the host-bound [`AdvisoryRoute`], and
//! answers one JSON document ([`TaskAnswer`]).
//!
//! Everything kernel-side (the pid-bound memory port, the minted inference token, the A2A
//! router and its consent) is a port the host binds: this crate stays free of kernel and A2A
//! crates (Story 0.2).

use crate::{AnomalySignal, DiagnosticAdvisory, Mira, DIAGNOSTIC_CONFIDENCE_TAG};
use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{
    InferenceOptions, InferencePort, InferenceRequest, ReplyOutcome,
};
use serde::{Deserialize, Serialize};

/// Prefix of the Private-tier key one diagnosed subject's record lives under
/// (`mira.diagnosis.<subject>`, the subject percent-encoded to a legal memory key).
pub const MEMORY_KEY_PREFIX: &str = "mira.diagnosis.";

/// The longest encoded subject a memory key carries (the store caps a whole key).
const MAX_ENCODED_SUBJECT: usize = 120;

/// The production instruction prefix of the one completion Mira asks for free text
/// (`prompts/signal-v2.txt`).
pub const SIGNAL_PROMPT: &str = include_str!("../prompts/signal-v2.txt");

/// The version of [`SIGNAL_PROMPT`].
pub const SIGNAL_PROMPT_VERSION: &str = "signal-v2";

/// The superseded `signal-v1` instruction prefix. Historical: retained so archives recorded
/// under it still replay; never the production default.
pub const SIGNAL_PROMPT_V1: &str = include_str!("../prompts/signal-v1.txt");

/// The version of [`SIGNAL_PROMPT_V1`].
pub const SIGNAL_PROMPT_V1_VERSION: &str = "signal-v1";

/// Durable per-subject memory, pid-bound by the host (the Private tier, Markdown).
pub trait DiagnosisMemory: Send + Sync {
    fn read(&self, key: &str) -> Result<Option<String>, String>;
    fn write(&self, key: &str, markdown: &str) -> Result<(), String>;
}

/// Where Mira's read-only advisory goes. The host decides the recipient and the consent intent;
/// `Err(code)` is the typed denial Mira reports as `denied:<code>`.
pub trait AdvisoryRoute: Send + Sync {
    fn deliver(&self, advisory: &DiagnosticAdvisory) -> Result<(), String>;
}

/// Why a task gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskError {
    /// The text is not an `AnomalySignal` JSON and no signal could be made of it.
    Signal(String),
    /// The inference port refused or returned nothing usable.
    Inference(String),
    /// The memory port refused the read or the write.
    Memory(String),
    /// The diagnostic-confidence scalar could not be raised at the halt boundary.
    Halt(String),
    /// The extractor made no signal of the text and named why: the typed reason and the one
    /// field. `detail` is the host-facing sentence (built by [`TaskError::abstained`]).
    Abstained {
        reason: AbstentionReason,
        field: SignalField,
        detail: String,
    },
    /// The completion carried no text: it stopped on its own (`incomplete == false`) or the
    /// token cap was spent first, for example on thinking (`incomplete == true`).
    EmptyReply { incomplete: bool },
}

impl TaskError {
    /// The typed abstention of `reason` on `field`, with its host-facing detail.
    pub fn abstained(reason: AbstentionReason, field: SignalField) -> Self {
        Self::Abstained {
            reason,
            field,
            detail: format!("the incident gives no signal: {reason} on {field}"),
        }
    }

    /// A stable, typed reason for the host's task record.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Signal(_) => "invalid_task",
            Self::Inference(_) => "inference_refused",
            Self::Memory(_) => "memory_refused",
            Self::Halt(_) => "halt_refused",
            Self::Abstained { .. } => "extraction_abstained",
            Self::EmptyReply { incomplete: false } => "inference_empty",
            Self::EmptyReply { incomplete: true } => "inference_empty_incomplete",
        }
    }

    pub fn detail(&self) -> &str {
        match self {
            Self::Signal(detail)
            | Self::Inference(detail)
            | Self::Memory(detail)
            | Self::Halt(detail)
            | Self::Abstained { detail, .. } => detail,
            Self::EmptyReply { incomplete: false } => "the completion was empty",
            Self::EmptyReply { incomplete: true } => {
                "the completion was empty: the token cap was spent before any text"
            }
        }
    }
}

impl std::fmt::Display for TaskError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code(), self.detail())
    }
}

impl std::error::Error for TaskError {}

/// Mira's answer to one directed task (the JSON `task show` returns as `result`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskAnswer {
    pub subject: String,
    pub finding: String,
    pub severity: f64,
    pub confidence: f64,
    /// `delivered`, `denied:<code>` or `not_routed` (the Host declares no A2A peers).
    pub advisory: String,
    /// How many diagnoses of this subject Mira had recorded before this one.
    pub prior_diagnoses: u64,
}

impl TaskAnswer {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a TaskAnswer is plain data")
    }
}

/// The legal memory key of `subject`'s record.
pub fn memory_key(subject: &str) -> String {
    let mut encoded = String::with_capacity(subject.len());
    for byte in subject.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-' => encoded.push(byte as char),
            other => encoded.push_str(&format!("%{other:02X}")),
        }
    }
    if encoded.len() > MAX_ENCODED_SUBJECT {
        // FNV-1a over the whole subject keeps two long subjects apart.
        let hash = subject
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            });
        encoded.truncate(MAX_ENCODED_SUBJECT);
        encoded.push_str(&format!("~{hash:016x}"));
    }
    format!("{MEMORY_KEY_PREFIX}{encoded}")
}

fn parse_prior(record: &str) -> u64 {
    record
        .lines()
        .find_map(|line| line.strip_prefix("diagnoses: "))
        .and_then(|count| count.trim().parse().ok())
        .unwrap_or(0)
}

fn render_record(
    subject: &str,
    count: u64,
    finding: &str,
    severity: f64,
    confidence: f64,
) -> String {
    format!(
        "# mira.diagnosis — {subject}\n\ndiagnoses: {count}\nlast_severity: {severity:.3}\n\
         last_confidence: {confidence:.3}\nlast_finding: {finding}\n"
    )
}

/// Why the extractor refused to make a signal of a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbstentionReason {
    /// The incident does not state the field.
    Missing,
    /// The incident states conflicting values for the field.
    Conflict,
}

impl std::fmt::Display for AbstentionReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Missing => "missing",
            Self::Conflict => "conflict",
        })
    }
}

/// The one signal field an abstention is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalField {
    Subject,
    Metric,
    Observed,
    Baseline,
    Detail,
    SourceLogRef,
}

impl std::fmt::Display for SignalField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Subject => "subject",
            Self::Metric => "metric",
            Self::Observed => "observed",
            Self::Baseline => "baseline",
            Self::Detail => "detail",
            Self::SourceLogRef => "source_log_ref",
        })
    }
}

/// What the extractor made of one incident text.
#[derive(Debug, Clone, PartialEq)]
pub enum Extraction {
    Signal(AnomalySignal),
    Abstain {
        reason: AbstentionReason,
        field: SignalField,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AbstainBody {
    reason: AbstentionReason,
    field: SignalField,
}

/// The seven admissible reply keys; serde rejects any other key without allocating it.
#[derive(Deserialize)]
#[serde(field_identifier, rename_all = "snake_case")]
enum ReplyKey {
    Subject,
    Metric,
    Observed,
    Baseline,
    Detail,
    SourceLogRef,
    Abstain,
}

/// One strict model reply: exactly the six signal keys, each once, or exactly one abstention.
struct ModelReply(Extraction);

impl<'de> Deserialize<'de> for ModelReply {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ReplyVisitor;

        impl<'de> serde::de::Visitor<'de> for ReplyVisitor {
            type Value = Extraction;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a signal object with exactly six fields or an abstain object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Extraction, A::Error> {
                use serde::de::Error;
                let mut subject = None;
                let mut metric = None;
                let mut observed = None;
                let mut baseline = None;
                let mut detail = None;
                let mut source_log_ref = None;
                let mut abstain: Option<AbstainBody> = None;
                while let Some(key) = map.next_key::<ReplyKey>()? {
                    macro_rules! once {
                        ($slot:ident, $name:literal) => {{
                            if $slot.is_some() {
                                return Err(A::Error::duplicate_field($name));
                            }
                            $slot = Some(map.next_value()?);
                        }};
                    }
                    match key {
                        ReplyKey::Subject => once!(subject, "subject"),
                        ReplyKey::Metric => once!(metric, "metric"),
                        ReplyKey::Observed => once!(observed, "observed"),
                        ReplyKey::Baseline => once!(baseline, "baseline"),
                        ReplyKey::Detail => once!(detail, "detail"),
                        ReplyKey::SourceLogRef => once!(source_log_ref, "source_log_ref"),
                        ReplyKey::Abstain => once!(abstain, "abstain"),
                    }
                }
                let any_signal_field = subject.is_some()
                    || metric.is_some()
                    || observed.is_some()
                    || baseline.is_some()
                    || detail.is_some()
                    || source_log_ref.is_some();
                if let Some(body) = abstain {
                    if any_signal_field {
                        return Err(A::Error::custom("an abstention carries no signal field"));
                    }
                    return Ok(Extraction::Abstain {
                        reason: body.reason,
                        field: body.field,
                    });
                }
                Ok(Extraction::Signal(AnomalySignal {
                    subject: subject.ok_or_else(|| A::Error::missing_field("subject"))?,
                    metric: metric.ok_or_else(|| A::Error::missing_field("metric"))?,
                    observed: observed.ok_or_else(|| A::Error::missing_field("observed"))?,
                    baseline: baseline.ok_or_else(|| A::Error::missing_field("baseline"))?,
                    detail: detail.ok_or_else(|| A::Error::missing_field("detail"))?,
                    source_log_ref: source_log_ref
                        .ok_or_else(|| A::Error::missing_field("source_log_ref"))?,
                }))
            }
        }

        deserializer.deserialize_map(ReplyVisitor).map(Self)
    }
}

/// What a task text stands for: the `AnomalySignal` JSON itself (its optional fields may be
/// omitted; no completion), else one completion whose reply must be a strict six-field signal
/// object or a typed abstention. No fence, wrapper, unknown, duplicate or mistyped field.
pub fn extract_signal(
    text: &str,
    inference: Option<&dyn InferencePort>,
) -> Result<Extraction, TaskError> {
    extract_signal_with_prompt(SIGNAL_PROMPT, text, inference)
}

/// [`extract_signal`] with an explicit instruction prefix. Production callers use
/// [`extract_signal`] (always [`SIGNAL_PROMPT`]); this exists so the evaluation can replay a
/// historical prefix such as [`SIGNAL_PROMPT_V1`] through the same code path.
pub fn extract_signal_with_prompt(
    prompt: &str,
    text: &str,
    inference: Option<&dyn InferencePort>,
) -> Result<Extraction, TaskError> {
    if let Ok(signal) = serde_json::from_str::<AnomalySignal>(text.trim()) {
        return check_signal(signal).map(Extraction::Signal);
    }
    let Some(port) = inference else {
        return Err(TaskError::Signal(
            "the task is not an AnomalySignal JSON and this Host binds no inference provider \
             (set inference_mode, or send the signal as JSON)"
                .into(),
        ));
    };
    // The host re-binds the request's pid, token and provider; Mira holds none of them.
    let request = InferenceRequest::new(
        0,
        CapabilityToken::new(TokenId([0; 16]), 0, 0, [0; 64]),
        format!("{prompt}{text}"),
        InferenceOptions {
            max_tokens: 400,
            temperature: Some(0.0),
            model_id: None,
            ..Default::default()
        },
        None,
        Vec::new(),
    );
    let response = port
        .complete(request)
        .map_err(|error| TaskError::Inference(error.to_string()))?;
    // A blank reply is refused with its own reason (usage is the kernel's, already accounted by
    // the port): not a signal-format error and never an empty extraction.
    match response.outcome() {
        ReplyOutcome::Empty => return Err(TaskError::EmptyReply { incomplete: false }),
        ReplyOutcome::EmptyIncomplete => return Err(TaskError::EmptyReply { incomplete: true }),
        ReplyOutcome::Text | ReplyOutcome::PartialIncomplete => {}
    }
    // The Serde diagnostic echoes the completion; only a fixed code leaves this function.
    let ModelReply(extraction) = serde_json::from_str::<ModelReply>(response.text.trim())
        .map_err(|_| TaskError::Inference("signal_format_error".into()))?;
    match extraction {
        Extraction::Signal(signal) => check_signal(signal).map(Extraction::Signal),
        abstain @ Extraction::Abstain { .. } => Ok(abstain),
    }
}

fn check_signal(signal: AnomalySignal) -> Result<AnomalySignal, TaskError> {
    if signal.subject.trim().is_empty() || signal.metric.trim().is_empty() {
        return Err(TaskError::Signal(
            "a signal names a subject and a metric".into(),
        ));
    }
    if !signal.observed.is_finite() || !signal.baseline.is_finite() {
        return Err(TaskError::Signal(
            "a signal's values are finite numbers".into(),
        ));
    }
    Ok(signal)
}

impl Mira {
    /// Answer one directed task. `inference` is `None` under the Deterministic mode (ADR-064);
    /// `route` is `None` when the Host declares no A2A peers.
    pub fn handle_task(
        &self,
        text: &str,
        inference: Option<&dyn InferencePort>,
        memory: &dyn DiagnosisMemory,
        route: Option<&dyn AdvisoryRoute>,
    ) -> Result<TaskAnswer, TaskError> {
        let signal = match extract_signal(text, inference)? {
            Extraction::Signal(signal) => signal,
            Extraction::Abstain { reason, field } => {
                return Err(TaskError::abstained(reason, field))
            }
        };
        let diagnosis = self.diagnose(&signal);
        let key = memory_key(&diagnosis.subject);
        let prior = memory
            .read(&key)
            .map_err(TaskError::Memory)?
            .map_or(0, |record| parse_prior(&record));
        memory
            .write(
                &key,
                &render_record(
                    &diagnosis.subject,
                    prior + 1,
                    &diagnosis.finding,
                    diagnosis.severity,
                    diagnosis.confidence,
                ),
            )
            .map_err(TaskError::Memory)?;
        if diagnosis.requires_halt {
            if let Some(port) = self.scalar_port.as_ref() {
                let derived_from = if diagnosis.source_log_ref.is_empty() {
                    format!("mira:diagnose:{}", diagnosis.subject)
                } else {
                    diagnosis.source_log_ref.clone()
                };
                port.write_scalar(
                    0,
                    self.spirit_id(),
                    DIAGNOSTIC_CONFIDENCE_TAG,
                    diagnosis.confidence,
                    &derived_from,
                )
                .map_err(|error| TaskError::Halt(error.to_string()))?;
            }
        }
        let advisory = match route {
            None => "not_routed".to_owned(),
            Some(route) => match route.deliver(&self.advisory(&diagnosis)) {
                Ok(()) => "delivered".to_owned(),
                Err(code) => format!("denied:{code}"),
            },
        };
        Ok(TaskAnswer {
            subject: diagnosis.subject,
            finding: diagnosis.finding,
            severity: diagnosis.severity,
            confidence: diagnosis.confidence,
            advisory,
            prior_diagnoses: prior,
        })
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use maos_domain::ports::inference::{
        InferenceError, InferenceResponse, ProviderAttribution, StopReason, TokenUsage,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Answers one fixed reply with usage and counts the completions it served.
    struct Scripted {
        text: &'static str,
        stop: StopReason,
        calls: AtomicUsize,
    }

    impl Scripted {
        fn new(text: &'static str, stop: StopReason) -> Self {
            Self {
                text,
                stop,
                calls: AtomicUsize::new(0),
            }
        }
    }

    impl InferencePort for Scripted {
        fn complete(&self, _req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(InferenceResponse {
                text: self.text.into(),
                stop_reason: self.stop.clone(),
                usage: TokenUsage {
                    input_tokens: 10,
                    output_tokens: 400,
                    reasoning_tokens: None,
                },
                provider_attribution: ProviderAttribution {
                    provider_id: "scripted".into(),
                    endpoint_url: "scripted://".into(),
                    model_id: None,
                },
                applied: Default::default(),
            })
        }
    }

    const REPLY: &str = r#"{"subject":"checkout-api","metric":"error_rate","observed":0.42,"baseline":0.3,"detail":"spike","source_log_ref":""}"#;

    fn extract(text: &'static str, stop: StopReason) -> (Result<Extraction, TaskError>, usize) {
        let port = Scripted::new(text, stop);
        let result = extract_signal("checkout is slow after the deploy", Some(&port));
        (result, port.calls.load(Ordering::SeqCst))
    }

    #[test]
    fn mira_empty_incomplete_is_typed_after_accounting() {
        for (text, stop, incomplete, code) in [
            (
                "",
                StopReason::MaxTokens,
                true,
                "inference_empty_incomplete",
            ),
            (
                " \n",
                StopReason::MaxTokens,
                true,
                "inference_empty_incomplete",
            ),
            ("", StopReason::StopSequence, false, "inference_empty"),
        ] {
            let (result, calls) = extract(text, stop);
            let error = result.unwrap_err();
            assert_eq!(error, TaskError::EmptyReply { incomplete });
            assert_eq!(error.code(), code);
            assert_ne!(error, TaskError::Inference("signal_format_error".into()));
            assert_eq!(calls, 1, "one completion, no retry");
        }
        // Partial text and text keep today's behavior: the strict parser decides.
        let (partial, _) = extract(r#"{"subject":"checkout"#, StopReason::MaxTokens);
        assert_eq!(
            partial.unwrap_err(),
            TaskError::Inference("signal_format_error".into())
        );
        let (ok, _) = extract(REPLY, StopReason::StopSequence);
        assert!(matches!(ok, Ok(Extraction::Signal(_))));
    }
}
