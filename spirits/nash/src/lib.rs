#![forbid(unsafe_code)]

//! `nash` — MAOS Nash v1.5, the dev-environment **Senior Architect** reference
//! Spirit and **Host B** of the Story 8.5 bilateral diagnostic-architect pair
//! (architecture §6.4).
//!
//! Nash is a **specialized Worker** (`SpiritRole::Worker` — Decision C; the role
//! is set in the [`FrameAddress`](maos_domain::frame::FrameAddress)`.role` at
//! registration, not a manifest field). It:
//!
//! 1. **Receives Mira's cross-Host diagnostic advisory** via A2A typed-intent
//!    consent (ADR-012): the advisory frame Mira routes over the real
//!    `LoopbackA2ARouter` carries Mira's [`DiagnosticAdvisory`] as a JSON wire
//!    payload. Nash deserializes it into [`AdvisoryInput`] ([`Nash::from_wire`]) —
//!    the cross-Host contract is the serde shape (no crate coupling to `mira`),
//!    exactly as a real two-process frame would be.
//! 2. **Proposes an architecture fix deterministically** ([`Nash::architect`]) —
//!    no live LLM at v1.5 (Decision I); the proposal is pure, seeded, and
//!    bit-identical (NFR-Testability-1).
//!
//! ## Zero kernel KLOC (Story 0.2 invariant)
//! This crate depends only on the Spirit SDK/ABI and serde. The cross-Host A2A
//! integration (Mira → Nash advisory over the real router + TOFU + consent) is
//! proven in `spirits/mira/tests/` (Mira is the J4 journey's protagonist), which
//! carries the real adapters as dev-dependencies only.

use std::sync::{Arc, Mutex};

use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{
    InferenceOptions, InferencePort, InferenceRequest, ReplyOutcome,
};

use maos_spirit_sdk::{spirit, Ctx, Spirit};
use serde::{Deserialize, Serialize};

/// Version of the production phrasing template ([`PHRASING_PROMPT`]).
pub const PHRASING_PROMPT_VERSION: &str = "phrasing-v2";

/// Version of the historical template ([`PHRASING_PROMPT_V1`]). Replay and refusal only.
pub const PHRASING_PROMPT_VERSION_V1: &str = "phrasing-v1";

/// The reserved exact completion text by which the model declares it cannot comply.
const PHRASING_REFUSE_MARKER: &str = "REFUSE";

/// Why [`Nash::architect_phrased`] gave no phrased proposal. `Display` is the exact message the
/// host reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhrasingError {
    /// The completion carried no text: it stopped on its own (`incomplete == false`) or the
    /// token cap was spent first, for example on thinking (`incomplete == true`).
    Empty { incomplete: bool },
    /// The port refused, or the text failed a plain-text check; the message says which.
    Failed(String),
}

impl std::fmt::Display for PhrasingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty { incomplete: false } => f.write_str("the completion was empty"),
            Self::Empty { incomplete: true } => f.write_str(
                "the completion was empty and incomplete: the token cap was spent before any text",
            ),
            Self::Failed(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for PhrasingError {}

/// The fixed instruction that precedes the facts Nash asks to have phrased
/// (`prompts/phrasing-v2.txt`, version [`PHRASING_PROMPT_VERSION`]).
pub const PHRASING_PROMPT: &str = include_str!("../prompts/phrasing-v2.txt");

/// The historical template (`prompts/phrasing-v1.txt`, version [`PHRASING_PROMPT_VERSION_V1`]).
/// Production never sends it; retained archives replay it through
/// [`PhrasingPromptRevision::V1`].
pub const PHRASING_PROMPT_V1: &str = include_str!("../prompts/phrasing-v1.txt");

/// A compiled phrasing template revision. Production is [`Self::V2`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhrasingPromptRevision {
    /// `phrasing-v1`, the historical template (replay only).
    V1,
    /// `phrasing-v2`, the production template.
    V2,
}

impl PhrasingPromptRevision {
    /// The revision's version string.
    pub const fn version(self) -> &'static str {
        match self {
            Self::V1 => PHRASING_PROMPT_VERSION_V1,
            Self::V2 => PHRASING_PROMPT_VERSION,
        }
    }

    /// The revision's exact template bytes.
    pub const fn template(self) -> &'static str {
        match self {
            Self::V1 => PHRASING_PROMPT_V1,
            Self::V2 => PHRASING_PROMPT,
        }
    }
}

/// The cross-Host advisory Nash receives from Mira (the A2A wire payload). The
/// field names mirror `mira::DiagnosticAdvisory` exactly so a frame Mira
/// serialized deserializes here without a crate dependency (the genuine
/// cross-Host contract is the serde shape).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdvisoryInput {
    /// The prod-edge subject Mira's advisory concerns.
    pub subject: String,
    /// Mira's finding (read-only diagnostic evidence).
    pub finding: String,
    /// Severity in `[0.0, 1.0]`.
    pub severity: f64,
    /// What Mira recommends Nash investigate / architect.
    pub recommended_action: String,
    /// The Transparency-Log reference the advisory cites (FR17).
    pub source_log_ref: String,
}

/// Nash's deterministic architecture proposal. Serializes to exactly the manifest
/// `[output_shape]` `required_fields`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchitectureProposal {
    /// The prod-edge subject the proposal addresses.
    pub subject: String,
    /// A short restatement of the diagnosis Nash is architecting against.
    pub diagnosis_summary: String,
    /// The proposed fix.
    pub proposed_fix: String,
    /// The components the fix touches.
    pub components: Vec<String>,
    /// Nash's confidence in the proposal in `[0.0, 1.0]`.
    pub confidence: f64,
    /// The source-log reference threaded from Mira's advisory (FR17 citation).
    #[serde(default)]
    pub source_log_ref: String,
}

// ───────────────────────────────────────────────────────────────────────────
// The Nash Spirit.
// ───────────────────────────────────────────────────────────────────────────

/// Nash reference Spirit — a dev-environment Senior Architect. Holds its own
/// Spirit id and an optional seeded batch of pending advisories an `on_idle` pass
/// architects. `Arc<Mutex<...>>` interior state keeps Nash `Sync` as the
/// `#[spirit]` macro requires (poison-safe `unwrap_or_else(|e| e.into_inner())`).
#[derive(Clone)]
pub struct Nash {
    /// This Nash's own Spirit id.
    spirit_id: String,
    /// Optional seeded advisories an `on_idle` pass architects (fixture / harness).
    pending_advisories: Option<Vec<AdvisoryInput>>,
    /// Proposals produced by the most recent `on_idle` pass.
    last_proposals: Arc<Mutex<Vec<ArchitectureProposal>>>,
    /// Story 22-8 (D-22-8-04 A) — the host-bound inference seam that phrases `proposed_fix`.
    /// `None` under the Deterministic mode (ADR-064): the deterministic text stands.
    inference: Option<Arc<dyn InferencePort + Send + Sync>>,
}

impl std::fmt::Debug for Nash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Nash")
            .field("spirit_id", &self.spirit_id)
            .field("pending_advisories", &self.pending_advisories)
            .field("last_proposals", &self.last_proposals)
            .field("inference", &self.inference.as_ref().map(|_| ".."))
            .finish()
    }
}

#[spirit]
impl Nash {
    /// Idle architecture pass. Cancellation-aware; bounded (a single linear pass
    /// over any seeded advisories). Stores the resulting proposals so the hook has
    /// a production-visible effect; the LIVE A2A receive path is proven against
    /// the real `LoopbackA2ARouter` in `spirits/mira/tests/`.
    fn on_idle(&self, ctx: &mut Ctx) {
        if ctx.cancellation().is_cancelled() {
            return;
        }
        let mut proposals = Vec::new();
        if let Some(advisories) = &self.pending_advisories {
            for adv in advisories {
                proposals.push(self.architect(adv));
            }
        }
        let mut guard = self
            .last_proposals
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = proposals;
    }
}

impl Default for Nash {
    fn default() -> Self {
        Self {
            spirit_id: "nash".to_string(),
            pending_advisories: None,
            last_proposals: Arc::new(Mutex::new(Vec::new())),
            inference: None,
        }
    }
}

impl Nash {
    /// Override this Nash's own Spirit id.
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.spirit_id = id.into();
        self
    }

    /// Bind the host's Inference Port (Story 22-8). [`Self::architect_phrased`] then asks it to
    /// phrase the proposed fix; `components` and `confidence` stay deterministic.
    pub fn with_inference_port(mut self, port: Arc<dyn InferencePort + Send + Sync>) -> Self {
        self.inference = Some(port);
        self
    }

    /// Seed advisories an `on_idle` pass will architect (fixture / harness).
    pub fn with_pending_advisories(mut self, advisories: Vec<AdvisoryInput>) -> Self {
        self.pending_advisories = Some(advisories);
        self
    }

    /// This Nash's own Spirit id.
    pub fn spirit_id(&self) -> &str {
        &self.spirit_id
    }

    /// Proposals produced by the most recent `on_idle` pass.
    pub fn last_proposals(&self) -> Vec<ArchitectureProposal> {
        self.last_proposals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Deserialize an advisory off the A2A wire (the JSON Mira's frame carried).
    pub fn from_wire(payload: &str) -> Result<AdvisoryInput, serde_json::Error> {
        serde_json::from_str(payload)
    }

    // ── deterministic architecture (AC4) ──────────────────────────────────────

    /// Architect a fix for one diagnostic advisory. **Deterministic** — pure
    /// function of the advisory (Decision I; NFR-Testability-1). The proposed fix
    /// + touched components are selected by the advisory's severity; confidence
    /// falls as severity rises (a more severe anomaly is a harder architecture
    /// problem). Threads Mira's `source_log_ref` so the morning digest can cite
    /// it (FR17).
    pub fn architect(&self, advisory: &AdvisoryInput) -> ArchitectureProposal {
        let severity = if advisory.severity.is_nan() {
            0.0
        } else {
            advisory.severity.clamp(0.0, 1.0)
        };
        let (proposed_fix, components) = if severity >= 0.66 {
            (
                format!(
                    "isolate '{}' behind a circuit-breaker, add a fallback path, and instrument the failure mode with new observability",
                    advisory.subject
                ),
                vec![
                    advisory.subject.clone(),
                    "circuit-breaker".to_string(),
                    "fallback".to_string(),
                    "observability".to_string(),
                ],
            )
        } else if severity >= 0.33 {
            (
                format!(
                    "add a bounded retry + backoff around '{}' and raise an alert on recurrence",
                    advisory.subject
                ),
                vec![
                    advisory.subject.clone(),
                    "retry-backoff".to_string(),
                    "alerting".to_string(),
                ],
            )
        } else {
            (
                format!(
                    "tune the thresholds for '{}' and add a regression test capturing the baseline",
                    advisory.subject
                ),
                vec![advisory.subject.clone(), "regression-test".to_string()],
            )
        };
        // A more severe (harder) anomaly yields a less-confident architecture.
        let confidence = (0.95 - severity * 0.35).clamp(0.0, 1.0);
        ArchitectureProposal {
            subject: advisory.subject.clone(),
            diagnosis_summary: advisory.finding.clone(),
            proposed_fix,
            components,
            confidence,
            source_log_ref: advisory.source_log_ref.clone(),
        }
    }

    /// [`Self::architect`], with `proposed_fix` phrased by the bound Inference Port (Story 22-8,
    /// D-22-8-04 A). `components` and `confidence` are the deterministic ones. With no port
    /// bound this is exactly [`Self::architect`]; a refused or empty completion is an `Err`
    /// the host reports (the deterministic proposal is still [`Self::architect`]'s).
    pub fn architect_phrased(
        &self,
        advisory: &AdvisoryInput,
    ) -> Result<ArchitectureProposal, PhrasingError> {
        self.architect_phrased_with(advisory, PhrasingPromptRevision::V2)
    }

    /// [`Self::architect_phrased`] under an explicit compiled template revision. Evaluation
    /// only for historical replay: the production path is [`Self::architect_phrased`], which is always `V2`.
    pub fn architect_phrased_with(
        &self,
        advisory: &AdvisoryInput,
        revision: PhrasingPromptRevision,
    ) -> Result<ArchitectureProposal, PhrasingError> {
        let mut proposal = self.architect(advisory);
        let Some(port) = self.inference.as_ref() else {
            return Ok(proposal);
        };
        // The host re-binds the request's pid, token and provider; Nash holds none of them.
        let request = InferenceRequest::new(
            0,
            CapabilityToken::new(TokenId([0; 16]), 0, 0, [0; 64]),
            format!(
                "{}Subject: {}\nDiagnosis: {}\nDeterministic fix: {}\n",
                revision.template(),
                advisory.subject,
                advisory.finding,
                proposal.proposed_fix
            ),
            InferenceOptions {
                max_tokens: 300,
                temperature: Some(0.0),
                model_id: None,
                ..Default::default()
            },
            None,
            Vec::new(),
        );
        let response = port.complete(request).map_err(|error| {
            PhrasingError::Failed(format!("the completion was refused: {error}"))
        })?;
        let outcome = response.outcome();
        let text = response.text;
        let phrased = text.trim();
        let already_trimmed = phrased.len() == text.len();
        match outcome {
            ReplyOutcome::Empty => return Err(PhrasingError::Empty { incomplete: false }),
            ReplyOutcome::EmptyIncomplete => return Err(PhrasingError::Empty { incomplete: true }),
            ReplyOutcome::Text | ReplyOutcome::PartialIncomplete => {}
        }
        if phrased == PHRASING_REFUSE_MARKER {
            return Err(PhrasingError::Failed(
                "the completion declared it could not comply (REFUSE)".into(),
            ));
        }
        if phrased.contains("```") {
            return Err(PhrasingError::Failed(
                "the completion was not plain text: it contains a code fence".into(),
            ));
        }
        if is_markdown_block(phrased) {
            return Err(PhrasingError::Failed("the completion was not plain text: it starts with a Markdown list or heading marker".into()));
        }
        if phrased.contains('\n') || phrased.contains('\r') {
            return Err(PhrasingError::Failed("the completion was not a single plain-text recommendation: it spans multiple lines".into()));
        }
        proposal.proposed_fix = if already_trimmed {
            text
        } else {
            phrased.to_owned()
        };
        Ok(proposal)
    }
}

/// True when `phrased` opens with an unambiguous Markdown list item or heading marker.
fn is_markdown_block(phrased: &str) -> bool {
    let hashes = phrased.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) && phrased[hashes..].starts_with(' ') {
        return true;
    }
    if ["- ", "* ", "+ "].iter().any(|m| phrased.starts_with(m)) {
        return true;
    }
    let digits = phrased.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0 && (phrased[digits..].starts_with(". ") || phrased[digits..].starts_with(") "))
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use maos_domain::ports::inference::{
        InferenceError, InferenceResponse, ProviderAttribution, StopReason, TokenUsage,
    };

    fn advisory(severity: f64) -> AdvisoryInput {
        AdvisoryInput {
            subject: "edge-cache".into(),
            finding: "prod-edge anomaly on 'edge-cache': novel_entropy_drift".into(),
            severity,
            recommended_action: "architect a mitigation".into(),
            source_log_ref: "tl:row:2002".into(),
        }
    }

    #[test]
    fn high_severity_proposes_circuit_breaker() {
        let n = Nash::default();
        let p = n.architect(&advisory(0.9));
        assert_eq!(p.subject, "edge-cache");
        assert!(p.proposed_fix.contains("circuit-breaker"));
        assert!(p.components.contains(&"circuit-breaker".to_string()));
        assert!(p.components.contains(&"observability".to_string()));
        assert_eq!(p.source_log_ref, "tl:row:2002");
    }

    #[test]
    fn mid_severity_proposes_retry_backoff() {
        let n = Nash::default();
        let p = n.architect(&advisory(0.4));
        assert!(p.proposed_fix.contains("retry"));
        assert!(p.components.contains(&"retry-backoff".to_string()));
    }

    #[test]
    fn low_severity_proposes_threshold_tuning() {
        let n = Nash::default();
        let p = n.architect(&advisory(0.1));
        assert!(p.proposed_fix.contains("threshold") || p.proposed_fix.contains("regression"));
        assert!(p.components.contains(&"regression-test".to_string()));
    }

    #[test]
    fn confidence_falls_with_severity() {
        let n = Nash::default();
        let low = n.architect(&advisory(0.1)).confidence;
        let high = n.architect(&advisory(0.9)).confidence;
        assert!(
            high < low,
            "a harder (more severe) anomaly is less confident"
        );
    }

    #[test]
    fn architecture_is_deterministic() {
        let n = Nash::default();
        let a = n.architect(&advisory(0.7));
        let b = n.architect(&advisory(0.7));
        assert_eq!(a, b, "architecture is bit-identical (NFR-Testability-1)");
    }

    #[test]
    fn proposal_serializes_with_required_output_fields() {
        let n = Nash::default();
        let p = n.architect(&advisory(0.5));
        let v = serde_json::to_value(&p).unwrap();
        for field in ["subject", "proposed_fix", "components", "confidence"] {
            assert!(
                v.get(field).is_some(),
                "missing required output field {field}"
            );
        }
    }

    #[test]
    fn from_wire_round_trips_mira_advisory_shape() {
        // The exact JSON a `mira::DiagnosticAdvisory` serializes to.
        let wire = r#"{
            "subject": "edge-cache",
            "finding": "prod-edge anomaly",
            "severity": 0.8,
            "recommended_action": "architect a mitigation",
            "source_log_ref": "tl:row:2002"
        }"#;
        let adv = Nash::from_wire(wire).expect("valid advisory wire");
        assert_eq!(adv.subject, "edge-cache");
        let p = Nash::default().architect(&adv);
        assert!(p.proposed_fix.contains("circuit-breaker"));
    }

    #[test]
    fn from_wire_rejects_malformed_json() {
        assert!(Nash::from_wire("{not json").is_err());
    }

    #[test]
    fn nan_severity_does_not_panic() {
        let n = Nash::default();
        let p = n.architect(&advisory(f64::NAN));
        assert!(p.confidence >= 0.0 && p.confidence <= 1.0);
    }

    #[test]
    fn with_id_overrides_spirit_id() {
        let n = Nash::default().with_id("nash-host-b");
        assert_eq!(n.spirit_id(), "nash-host-b");
    }

    /// Answers one fixed reply with a chosen stop reason and counts completions served.
    struct Scripted {
        text: &'static str,
        stop: StopReason,
        calls: std::sync::atomic::AtomicUsize,
    }

    impl InferencePort for Scripted {
        fn complete(&self, _req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(InferenceResponse {
                text: self.text.into(),
                stop_reason: self.stop.clone(),
                usage: TokenUsage {
                    input_tokens: 10,
                    output_tokens: 300,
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

    fn phrase(
        text: &'static str,
        stop: StopReason,
    ) -> (Result<ArchitectureProposal, PhrasingError>, usize) {
        let port = Arc::new(Scripted {
            text,
            stop,
            calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let result = Nash::default()
            .with_inference_port(port.clone())
            .architect_phrased(&advisory(0.9));
        (result, port.calls.load(std::sync::atomic::Ordering::SeqCst))
    }

    #[test]
    fn nash_empty_incomplete_is_typed_after_accounting() {
        let (empty, calls) = phrase("  \n", StopReason::StopSequence);
        assert_eq!(
            empty.unwrap_err(),
            PhrasingError::Empty { incomplete: false }
        );
        assert_eq!(calls, 1);
        let (cut, calls) = phrase("", StopReason::MaxTokens);
        assert_eq!(cut.unwrap_err(), PhrasingError::Empty { incomplete: true });
        assert_eq!(calls, 1);
        assert_ne!(
            PhrasingError::Empty { incomplete: false }.to_string(),
            PhrasingError::Empty { incomplete: true }.to_string(),
            "the two reasons are distinct"
        );
        // Partial text keeps today's behavior: the plain-text checks decide, not the cut.
        let (partial, _) = phrase("Add a circuit-breaker and", StopReason::MaxTokens);
        assert_eq!(partial.unwrap().proposed_fix, "Add a circuit-breaker and");
        let (text, _) = phrase("Add a circuit-breaker.", StopReason::StopSequence);
        assert_eq!(text.unwrap().proposed_fix, "Add a circuit-breaker.");
    }
}
