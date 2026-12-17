#![forbid(unsafe_code)]

//! `butler` — MAOS Butler v0.3, the first cognitive reference Spirit (Story 8.1).
//!
//! Butler is an **anticipatory single-Spirit** (architecture §6.1). It fires
//! `on_idle`, reasons over a calendar/comms world-state (the "scenario
//! input"), and surfaces two things:
//!
//! 1. **Anticipatory reasoning** — calendar-conflict detection + comms triage,
//!    producing an *uncertainty proxy* (`belief_variance`) and a
//!    *preference-drift proxy* (`user_preference_drift`). The Spirit computes
//!    the proxies; the **kernel** does the universal-arithmetic comparison
//!    against the manifest `[epistemic_policy]` and fires the halt (Story 4.2 /
//!    4.1). Butler never decides a halt itself — see [`Assessment::primary_scalar`].
//! 2. **Morning digest** (FR17, Spirit-side) — composed from the Story 3.4
//!    `ranged_recall` log-composition primitive over the last-24h window, with
//!    every claimed completion citing a `source_log_ref` (the 16-byte frame id
//!    obtained via [`maos_audit::query`], which `ranged_recall` does not
//!    expose). Persisted through the Story 4.4 distillation port (`DistillationPort`)
//!    so the kernel-enforced I11 audit chain (`EDigestAuditChainMissing`) is
//!    never bypassed Spirit-side.
//!
//! ## Zero kernel KLOC (Story 0.2 invariant)
//! This crate depends only on the Spirit SDK/ABI, the `maos-audit` read free-fns,
//! and the pure `maos-domain` distillation/notification types. It NEVER reaches
//! into `maos-kernel-core`. The halt + I11 chain are PROVEN against the real
//! kernel adapters in `tests/`, which carry kernel crates as dev-dependencies
//! only (dev-deps do not enter the kernel-API surface the boundary gate guards).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use std::time::{Duration, Instant};

use maos_audit::log_composition::{ranged_recall, ComposedPayload, LogRange, LogSource};
use maos_audit::{query, AuditError, AuditFilter};
use maos_domain::distillation::{DigestPayload, DistillationError, DistillationRequest};
use maos_domain::halt::HaltReceipt;
use maos_domain::invariants::i1::CapabilityToken;
use maos_domain::notification::NotificationEvent;
use maos_domain::ports::context_budget::{ContextBudgetPort, ContextLevel, ContextStatus};
use maos_domain::ports::inference::{
    InferenceError, InferenceOptions, InferenceRequest, ReplyOutcome,
};
use maos_domain::ports::mcp::{McpCallResponse, McpError, NotDispatchedReason, UnknownDetail};
use maos_domain::ports::{EpistemicScalarPort, InferencePort};
use maos_spirit_sdk::clock::{local_day, Clock, SystemClock};
use maos_spirit_sdk::principal::PrincipalMemoryPort;
use maos_spirit_sdk::{spirit, Ctx, Spirit};
use serde::{Deserialize, Serialize};

pub mod acceptance;
pub use acceptance::{
    parse_option, AcceptanceFixture, AcceptanceLedger, AcceptanceRecord, AcceptanceWindow,
    FixtureDay, OptionAction, Response, Scene, ACCEPTANCE_INTENT,
};

// ───────────────────────────────────────────────────────────────────────────
// Story 8.14b — ButlerMcpPort (FORK 1) + option-pick dispatch (FORK 2).
// ───────────────────────────────────────────────────────────────────────────

/// MCP error variants specific to Butler's domain port layer (FORK 1).
/// Distinct from `ButlerError` (the digest path); this covers the MCP call
/// + option-pick flow.
#[derive(Debug, thiserror::Error)]
pub enum ButlerMcpError {
    /// An MCP tool call failed (transport, decode, or server error).
    #[error("MCP call failed: {server}/{tool}: {cause}")]
    CallFailed {
        server: String,
        tool: String,
        cause: McpError,
    },
    /// Token issuance for the MCP call was denied by the capability registry.
    #[error("token issuance failed for MCP call")]
    TokenIssuanceFailed,
    /// Story 18-5 (ADR-016) — refused: Butler's self-reported context
    /// exceeds its window (at issuance or at use).
    #[error("MCP call refused: context exhausted")]
    ContextExhausted,
    /// The MCP call was denied because the Spirit's manifest does not declare
    /// the requested server/tool scope.
    #[error("unauthorized MCP call: capability scope mismatch")]
    Unauthorized,
    /// `handle_option_pick` was called but no notification is pending.
    #[error("no pending notification to pick from")]
    NoPendingNotification,
    /// Story 18-4 — the pick names no option of the pending notification;
    /// nothing is consumed.
    #[error("pick {pick} is out of range: the notification offers {options} option(s)")]
    PickOutOfRange { pick: usize, options: usize },
    /// Story 18-4 (D-18-4-03 A) — the picked option declares no known action.
    #[error("the picked option declares no known action: {0}")]
    UndeclaredAction(String),
    /// Story 23.9 (D-23-9-44) — the pending notification was replaced between
    /// `inspect_pick` and `commit_pick`; nothing was consumed.
    #[error("the pending notification changed since it was inspected; nothing was consumed")]
    NotificationChanged,
    /// Story 23.9 (H3) — the pick's admitted firing is no longer current
    /// (cancelled, replaced, unloaded, past its wall) at the publication
    /// gate; nothing was consumed, recorded or attested.
    #[error("the pick's firing is no longer current; nothing was consumed")]
    FiringNotCurrent,
    /// Story 18-4 (D-18-4-02 A) — the decision could not be recorded in the
    /// principal namespace or attested in the TL; its effect did not run.
    #[error("acceptance record: {0}")]
    Ledger(String),
}

/// Story 23.9 — the firing a pass runs under, as Butler sees it. Butler never
/// names a kernel type: the host implements this over its scope. Every method
/// is lock-free by contract (`is_current` is read inside the publication
/// gate).
pub trait FiringHandle: Send + Sync {
    /// The pid the firing was admitted at.
    fn pid(&self) -> u32;
    /// The wall of the firing.
    fn deadline(&self) -> Instant;
    /// `false` once the firing was cancelled, replaced or unloaded.
    fn is_current(&self) -> bool;
}

/// A firing that is always current: the unscoped `on_idle` (no wall, no
/// cancellation) and hosts or tests that need no scope. The pid names the
/// firing's admitted pid.
#[derive(Debug, Clone, Copy)]
pub struct UnscopedFiring {
    pid: u32,
    deadline: Instant,
}

impl UnscopedFiring {
    pub fn new(pid: u32) -> Self {
        let now = Instant::now();
        Self {
            pid,
            deadline: now
                .checked_add(Duration::from_secs(365 * 24 * 3600))
                .unwrap_or(now),
        }
    }
}

impl FiringHandle for UnscopedFiring {
    fn pid(&self) -> u32 {
        self.pid
    }
    fn deadline(&self) -> Instant {
        self.deadline
    }
    fn is_current(&self) -> bool {
        true
    }
}

/// Story 23.9 (D-23-9-26/27 A) — the publication gate of one Spirit id: a
/// firing's publication set runs under this mutex, and the firing's liveness
/// is evaluated INSIDE it, so a stale firing never lands after a newer one's
/// publication. No kernel lock is held and none is taken for write.
#[derive(Debug, Default)]
pub struct PublicationGate {
    lock: parking_lot::Mutex<()>,
}

impl PublicationGate {
    /// Take the gate, evaluate `firing.is_current()` inside it, and run
    /// `effects` only if the firing is current. `None` ⇒ nothing ran. Once
    /// admitted, `effects` finishes even if the firing is cancelled after the
    /// check (D-23-9-09 `finish`).
    pub fn publish<R>(&self, firing: &dyn FiringHandle, effects: impl FnOnce() -> R) -> Option<R> {
        let _held = self.lock.lock();
        firing.is_current().then(effects)
    }

    /// Run `read` serialized with every publication, without a liveness
    /// check (the `--once` root's reader).
    pub fn serialized<R>(&self, read: impl FnOnce() -> R) -> R {
        let _held = self.lock.lock();
        read()
    }

    /// Whether some thread holds the gate now (test seam: a liveness check
    /// asserts it runs inside the gate).
    #[doc(hidden)]
    pub fn is_held(&self) -> bool {
        self.lock.is_locked()
    }
}

/// The seam's gates, keyed by the exact manifest Spirit id (the upgrade
/// successor of a Spirit shares its predecessor's gate). Holds no Butler.
pub type GateRegistry = Arc<std::sync::Mutex<BTreeMap<String, Arc<PublicationGate>>>>;

/// The two reads of one pass, submitted together by the host.
pub struct PairedRead {
    pub calendar: Result<Vec<CalendarEvent>, ButlerMcpError>,
    pub comms: Result<Vec<CommsMessage>, ButlerMcpError>,
}

/// Story 8.14b FORK 1; Story 23.9 — the MCP domain port Butler's scoped
/// `on_idle` calls to fetch real calendar/comms data. The Linear write is not
/// on the port: it is the host's governed write job, fed by
/// [`Butler::commit_pick`] and mapped back by [`Butler::finish_pick`].
///
/// `async-trait` in butler, no `spawn_blocking`, no tokio in `[dependencies]`.
#[async_trait::async_trait]
pub trait ButlerMcpPort: Send + Sync {
    /// Fetch the Calendar and Slack reads of one pass. Synchronous: the host
    /// submits both to their lanes before waiting for either.
    fn paired_read(&self, firing: &dyn FiringHandle) -> PairedRead;
    /// Fetch a Figma file summary (design context for future reasoning).
    async fn fetch_figma_summary(
        &self,
        firing: &dyn FiringHandle,
    ) -> Result<serde_json::Value, ButlerMcpError>;
}

/// The owned arguments of the Linear write a `LinearNote` pick commits to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinearWriteArgs {
    pub title: String,
    pub content: String,
}

/// What an answered, accepted Linear write reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinearNoteWritten {
    /// The issue reference (`identifier`, else `id`) when the answer named one.
    pub reference: Option<String>,
}

/// The Linear answer carries no usable content, or the tool reported an error:
/// the host records the write as outcome-unknown, never as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinearExtractError;

/// The pure extractor the host passes to the governed write: `response.content` is the
/// tool's whole result object, and an answered response with `is_error == false` is a
/// written note ONLY if that object carries real content: a `content` array with a `text`
/// block whose text is non-empty, or a non-empty `structuredContent` object. Anything else
/// (no content, empty or null text, unknown block types only, a bare object or string) is
/// rejected. The issue reference is the `identifier`, else `id`, string of the result, of
/// `structuredContent`, or of a text block that parses as a JSON object. A tool error is
/// rejected, never read as written.
pub fn parse_linear_note_response(
    response: &McpCallResponse,
) -> Result<LinearNoteWritten, LinearExtractError> {
    use serde_json::Value;
    if response.is_error {
        return Err(LinearExtractError);
    }
    let result = &response.content;
    // Every present block is validated: a malformed one rejects the whole result.
    let mut texts: Vec<&str> = Vec::new();
    if let Some(blocks) = result.get("content") {
        for block in blocks.as_array().ok_or(LinearExtractError)? {
            let kind = block
                .get("type")
                .and_then(Value::as_str)
                .ok_or(LinearExtractError)?;
            if kind == "text" {
                let text = block
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or(LinearExtractError)?;
                if !text.trim().is_empty() {
                    texts.push(text);
                }
            }
        }
    }
    let structured = match result.get("structuredContent") {
        None => None,
        Some(Value::Object(fields)) => (!fields.is_empty()).then(|| &result["structuredContent"]),
        Some(_) => return Err(LinearExtractError),
    };
    if texts.is_empty() && structured.is_none() {
        return Err(LinearExtractError);
    }
    let reference_in = |value: &Value| {
        ["identifier", "id"]
            .into_iter()
            .find_map(|key| value.get(key).and_then(Value::as_str).map(str::to_owned))
    };
    let reference = reference_in(result)
        .or_else(|| structured.and_then(reference_in))
        .or_else(|| {
            texts.iter().find_map(|text| {
                serde_json::from_str::<Value>(text)
                    .ok()
                    .and_then(|parsed| reference_in(&parsed))
            })
        });
    Ok(LinearNoteWritten { reference })
}

/// The notification payload Butler stores from its last `on_idle` pass, so
/// `handle_option_pick` can dispatch the selected option. FORK 2 state.
///
/// Story 18-1 (D-18-1-03 A): carries `options`, the manifest's fourth
/// `[output_shape]` field — the model's options when the Inference Port is
/// bound, the three `handle_option_pick` picks on the deterministic path.
#[derive(Debug, Clone, Serialize)]
pub struct NotificationPayload {
    /// The pattern Butler detected (e.g. "calendar-conflict").
    pub pattern: String,
    /// Confidence in the detection [0.0, 1.0].
    pub confidence: f32,
    /// Human-readable evidence string.
    pub evidence: String,
    /// The director's options for this notification.
    pub options: Vec<String>,
    /// The conflict summary used as content for a Linear note (option a).
    pub conflict_summary: String,
    /// Monotonic sequence of the publication that stored this notification
    /// (never serialized): `commit_pick` consumes only the notification
    /// `inspect_pick` saw.
    #[serde(skip)]
    pub seq: u64,
}

/// Story 18-1 (D-18-1-03 A) — the deterministic path's options. Story 18-4
/// (D-18-4-03 A): each names its action, `"<action>: <text>"`, and
/// [`Butler::handle_option_pick`] runs the action the picked option names.
pub const DETERMINISTIC_OPTIONS: [&str; 3] = [
    "linear_note: Create a Linear issue to track the conflict resolution",
    "reminder: Send a Slack reminder to reschedule",
    "snooze: Snooze and revisit later",
];

/// Story 18-1 (D-18-1-03 A) — the completion contract: ONE JSON object.
/// Every field is required; a missing or ill-typed field is a typed
/// [`ButlerError::Proposal`], never a default.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ButlerProposal {
    pub pattern: String,
    pub confidence: f32,
    pub evidence: String,
    pub options: Vec<String>,
    pub user_preference_drift: f32,
}

/// Parse a completion into a [`ButlerProposal`]. Typed refusal on a missing
/// or ill-typed field, a unit-interval value outside `[0, 1]`, no option, or
/// (review EC-6) a blank `pattern`, `evidence` or option; Story 18-4
/// (D-18-4-03 A): an option with an unknown, missing or duplicate action.
pub fn parse_proposal(text: &str) -> Result<ButlerProposal, ButlerError> {
    let proposal: ButlerProposal = serde_json::from_str(text.trim())
        .map_err(|e| ButlerError::Proposal(format!("completion is not a Butler proposal: {e}")))?;
    for (field, value) in [
        ("confidence", proposal.confidence),
        ("user_preference_drift", proposal.user_preference_drift),
    ] {
        if !(0.0..=1.0).contains(&value) {
            return Err(ButlerError::Proposal(format!(
                "field `{field}` must be in [0, 1], got {value}"
            )));
        }
    }
    if proposal.options.is_empty() {
        return Err(ButlerError::Proposal(
            "field `options` must name at least one option".into(),
        ));
    }
    for (field, value) in [
        ("pattern", proposal.pattern.as_str()),
        ("evidence", proposal.evidence.as_str()),
    ]
    .into_iter()
    .chain(proposal.options.iter().map(|o| ("options", o.as_str())))
    {
        if value.trim().is_empty() {
            return Err(ButlerError::Proposal(format!(
                "field `{field}` must not be blank"
            )));
        }
    }
    acceptance::check_options(&proposal.options).map_err(ButlerError::Proposal)?;
    Ok(proposal)
}

/// Story 28-2 (D-28-2-02 A) — the version of Butler's proposal prompt. A prompt
/// edit bumps this and the SHA-256 pinned by `tests/halt_prompt_28_2.rs`.
pub const PROPOSAL_PROMPT_VERSION: &str = "butler-proposal/v1";

/// Story 28-2 — the prompt's fixed sections (ROLE, OBJECTIVE, DEFINITIONS,
/// DECISION PROCEDURE, OUTPUT SCHEMA, EXAMPLES, INPUT) as a file. The INPUT
/// section carries the two markers [`proposal_prompt`] fills.
pub const PROPOSAL_PROMPT_TEMPLATE: &str = include_str!("../prompts/proposal-v1.txt");

const CONFLICTS_MARKER: &str = "{{conflicts}}";
const SCENARIO_MARKER: &str = "{{scenario}}";

/// Story 18-1 (AC1) — the prompt, built from the scenario (calendar, comms)
/// and the arithmetic conflict set. Story 28-2: rendered from
/// [`PROPOSAL_PROMPT_TEMPLATE`] in one pass (the scenario text is never
/// re-scanned for markers), so the output is byte-identical for identical
/// input and a recorded cassette's prompt hash is stable.
pub fn proposal_prompt(
    scenario: &ScenarioInput,
    assessment: &Assessment,
) -> Result<String, ButlerError> {
    let scenario_json = serde_json::to_string(scenario)
        .map_err(|e| ButlerError::Internal(format!("scenario encode: {e}")))?;
    let conflicts = assessment
        .conflicts
        .iter()
        .map(|c| format!("{}~{}", c.a, c.b))
        .collect::<Vec<_>>()
        .join(",");
    let missing = |marker: &str| {
        ButlerError::Internal(format!(
            "prompt {PROPOSAL_PROMPT_VERSION} has no `{marker}` marker"
        ))
    };
    let (head, rest) = PROPOSAL_PROMPT_TEMPLATE
        .split_once(CONFLICTS_MARKER)
        .ok_or_else(|| missing(CONFLICTS_MARKER))?;
    let (middle, tail) = rest
        .split_once(SCENARIO_MARKER)
        .ok_or_else(|| missing(SCENARIO_MARKER))?;
    let mut prompt = String::with_capacity(
        head.len() + conflicts.len() + middle.len() + scenario_json.len() + tail.len(),
    );
    prompt.push_str(head);
    prompt.push_str(&conflicts);
    prompt.push_str(middle);
    prompt.push_str(&scenario_json);
    prompt.push_str(tail);
    Ok(prompt)
}

/// Story 18-1 (D-18-1-05 A) — mints a fresh `ProviderInfer` token and the
/// admitted pid for ONE `on_idle` pass (the composition root's audited,
/// policy-checked issuance; 60 s TTL per mint).
pub type InferenceMint = Arc<dyn Fn() -> Result<(CapabilityToken, u32), String> + Send + Sync>;

/// Story 18-1 (D-18-1-02 A) — the binding the composition root backfills
/// after admission: the provider Butler's token names (its first declared
/// `ProviderInfer`), the model its manifest pins for it (S1; `None` is
/// provider-only) and the per-pass mint. The request names the same ids.
#[derive(Clone)]
pub struct ButlerInferenceBinding {
    pub provider_id: String,
    pub model_id: Option<String>,
    pub mint: InferenceMint,
}

/// The bound Inference Port and its deferred binding.
#[derive(Clone)]
struct ButlerInference {
    port: Arc<dyn InferencePort + Send + Sync>,
    binding: Arc<std::sync::Mutex<Option<ButlerInferenceBinding>>>,
}

/// Story 18-1 — a host's audited `ProviderInfer` issuance for `(pid,
/// provider)`. The `maos run` root's mint captures its capability registry
/// weakly: the seam outlives the root's audit-drain points.
pub type ProviderMint = Arc<dyn Fn(u32, &str) -> Result<CapabilityToken, String> + Send + Sync>;

/// Story 18-1 — a Spirit's admitted pid once the scheduler assigned it.
pub type PidSource = Arc<dyn Fn() -> Option<u32> + Send + Sync>;

/// Story 18-1 — builds a bound Inference Port over the host's router; `None`
/// once the host's kernel objects are gone.
pub type PortBuilder = Arc<dyn Fn() -> Option<Arc<dyn InferencePort + Send + Sync>> + Send + Sync>;

/// Story 18-4 (D-18-4-02 A; review TIA-1/BH-2) — the principal port the
/// HOST fused to the pid its own resolver yields; the Spirit names no pid.
pub type PrincipalPortFor =
    Arc<dyn Fn() -> Result<Arc<dyn PrincipalMemoryPort>, String> + Send + Sync>;

/// Story 18-4 (D-18-4-02 A; review TIA-1/BH-2) — the host's TL write of one
/// decision's non-personal attestation at the pid its own resolver yields;
/// an error refuses the effect.
pub type AttestationSink = Arc<dyn Fn(&[u8]) -> Result<(), String> + Send + Sync>;

/// Story 18-5 (CR-3) — the host's context binder: a reporter fused to the
/// pid the host's resolver yields and to that pid's admitted window. A
/// Butler only ever holds the bound port.
pub type ContextBinder = Arc<dyn Fn(PidSource) -> Arc<dyn ContextBudgetPort> + Send + Sync>;

/// Story 18-4 (CR-4) — one Butler's acceptance record: the director's
/// principal id (the scene fixture's header, D-18-4-05 A, or a serving
/// root's `MAOS_BUTLER_PRINCIPAL`, D-19-2-08 A), the pid-fused port and the
/// attestation sink, both resolved by the host.
#[derive(Clone)]
pub struct AcceptanceSeam {
    pub principal: String,
    pub port_for: PrincipalPortFor,
    pub attest: AttestationSink,
}

/// Story 18-4 (review TIA-1/BH-2) — the host's binder: fuses an
/// [`AcceptanceSeam`] to the resolver the host hands [`ButlerSeam::attach`]
/// (`maos_bin::butler_root::acceptance_binder`). A Butler only ever holds the
/// bound, pid-free closures.
pub type AcceptanceBinder = Arc<dyn Fn(PidSource) -> AcceptanceSeam + Send + Sync>;

/// A Butler's bound acceptance record; `restored` once its first read ran.
struct AcceptanceBinding {
    seam: AcceptanceSeam,
    restored: std::sync::Mutex<bool>,
}

/// Story 18-1 (D-16-1-W; review ruling D-18-1-R1) — what a host attaches to
/// EVERY Butler it builds (the `maos run` boot arm, the operator door's
/// `load`, the hot-swap successor), so a successor is as bound as its
/// predecessor — never the arithmetic fallback D-18-1-04 A forbids.
#[derive(Clone)]
pub struct ButlerSeam {
    /// `--live` / explicit mode: the port builder and the host router's
    /// registered provider ids. `None` ⇒ deterministic (ADR-064).
    pub inference: Option<(PortBuilder, Vec<String>)>,
    /// The host's mint (the `maos run` root also mints the Researcher's
    /// token with it).
    pub mint: ProviderMint,
    /// The FR17 digest renderer.
    pub digest: Arc<MorningDigestRenderer>,
    /// A serving host also checks the day after every pass; `--once` renders
    /// after its pass instead.
    pub rollover: bool,
    /// Story 18-4 (CR-1) — the host's clock (the wall clock at
    /// `MAOS_UTC_OFFSET`, or the scene's scenario clock); the renderer reads
    /// the same one.
    pub clock: Arc<dyn Clock>,
    /// Story 18-4 (D-18-4-02/05 A; review TIA-1/BH-2) — `Some` only when a
    /// principal is known (the scene fixture's header, or — Story 19-2,
    /// D-19-2-08 A — the serving root's boot-configured
    /// `MAOS_BUTLER_PRINCIPAL`): the host's binder. `None` ⇒ a director's
    /// pick is refused at the door (`principal_unbound`).
    pub acceptance: Option<AcceptanceBinder>,
    /// Story 18-4 (review ruling D-18-4-R3); Story 19-2 (D-19-2-07 A) — the
    /// live Butler: the last one attached WITH an acceptance binder (the boot
    /// arm, a door load or the hot-swap successor; an unbound Butler is never
    /// retained — it would hold `audit_tx` past a root's drain). The scene
    /// driver and the door's `maosctl spirit pick` ([`Self::live_butler`])
    /// read it; the host clears it before its audit drain.
    pub scene_butler: Arc<std::sync::Mutex<Option<Butler>>>,
    /// Story 18-5 (CR-3) — the host's context binder; every Butler and
    /// Researcher this host builds is bound through it.
    pub context: Option<ContextBinder>,
    /// Story 23.9 (D-23-9-26) — the publication gates by exact Spirit id,
    /// shared by every Butler of that id (the seam keeps no Butler here).
    pub gates: GateRegistry,
}

impl ButlerSeam {
    /// Review ruling D-18-4-R3 — the Butler a scene drives now.
    pub fn scene_butler(&self) -> Option<Butler> {
        self.scene_butler
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Story 19-2 (D-19-2-07 A, CR-1) — the live Butler iff its own pid
    /// source resolves to `pid` (the pid the host's scheduler resolves for
    /// the routed Spirit id): a non-Butler, an unloaded or a replaced Butler
    /// is `None` — a stale handle is never called.
    pub fn live_butler(&self, pid: u32) -> Option<Butler> {
        self.scene_butler()
            .filter(|butler| butler.pid_of.as_ref().and_then(|pid_of| pid_of()) == Some(pid))
    }

    /// The publication gate of `spirit_id`, created on first use.
    pub fn gate_for(&self, spirit_id: &str) -> Arc<PublicationGate> {
        Arc::clone(
            self.gates
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .entry(spirit_id.to_owned())
                .or_default(),
        )
    }

    /// Bind `butler` (D-18-1-02/05 A): its token names its first declared
    /// `ProviderInfer` (`declared`: provider and the model its manifest pins
    /// for it, S1) and the request names the same ids; the
    /// mint runs per pass at the pid `pid_of` resolves. Review ruling
    /// D-18-1-R2: a declared provider the router does not register is
    /// refused here — at boot or load — never pass by pass.
    ///
    /// Story 18-4 (CR-4): the clock and the acceptance record bind here too,
    /// so the boot arm, the door load and the hot-swap successor read one
    /// clock and read the record from the principal namespace at the pid the
    /// HOST's binder resolves through `pid_of` (review TIA-1/BH-2).
    pub fn attach(
        &self,
        spirit_id: &str,
        mut butler: Butler,
        declared: impl FnOnce() -> Option<(String, Option<String>)>,
        pid_of: PidSource,
    ) -> Result<Butler, String> {
        butler.gate = self.gate_for(spirit_id);
        butler = butler.with_clock(Arc::clone(&self.clock));
        butler.pid_of = Some(Arc::clone(&pid_of));
        butler.context = self.context.as_ref().map(|bind| bind(Arc::clone(&pid_of)));
        if let Some(bind) = &self.acceptance {
            butler.acceptance = Some(Arc::new(AcceptanceBinding {
                seam: bind(Arc::clone(&pid_of)),
                restored: std::sync::Mutex::new(false),
            }));
        }
        if let Some((build_port, registered)) = self.inference.clone() {
            let (provider, model_id) =
                declared().ok_or("butler inference: the Spirit declares no provider")?;
            if !registered.contains(&provider) {
                return Err(format!(
                    "butler inference: no inference provider is configured for its declared \
                     provider `{provider}`"
                ));
            }
            let port = build_port().ok_or("butler inference: the host is shutting down")?;
            eprintln!("butler inference seam wired (provider `{provider}`)");
            if let Some(model) = &model_id {
                eprintln!("butler inference model pinned by its manifest: `{model}`");
            }
            let (mint, pid) = (Arc::clone(&self.mint), Arc::clone(&pid_of));
            let binding = ButlerInferenceBinding {
                provider_id: provider.clone(),
                model_id,
                mint: Arc::new(move || {
                    let pid = pid().ok_or("the Spirit has no admitted pid yet")?;
                    mint(pid, &provider).map(|token| (token, pid))
                }),
            };
            butler = butler
                .with_deferred_inference_port(port, Arc::new(std::sync::Mutex::new(Some(binding))));
        }
        if self.rollover {
            let digest = Arc::clone(&self.digest);
            butler = butler.with_post_pass_hook(Arc::new(move |pid| {
                digest.render_logged(pid);
            }));
        }
        if self.acceptance.is_some() {
            *self.scene_butler.lock().unwrap_or_else(|e| e.into_inner()) = Some(butler.clone());
        }
        Ok(butler)
    }
}

/// Story 18-1 — the TL intent of the rendered morning digest's frame.
pub const MORNING_DIGEST_INTENT: &str = "butler:morning_digest";

/// Story 18-1 (D-18-1-08 A, AC3) — the FR17 morning digest on the production
/// path, over the host's own Transparency Log and lifecycle journal, once per
/// local day (Story 18-4, D-18-4-06 A: the day of the injected [`Clock`] at
/// its fixed offset): `{"event":"morning_digest"}` on stdout plus a
/// [`MORNING_DIGEST_INTENT`] TL frame the host's `frame_sink` writes
/// (review AA-2).
pub struct MorningDigestRenderer {
    audit_db: std::path::PathBuf,
    journal_path: std::path::PathBuf,
    frame_sink: Arc<dyn Fn(u32, &[u8]) + Send + Sync>,
    clock: Arc<dyn Clock>,
    rendered_day: std::sync::Mutex<Option<u64>>,
    /// Review ruling D-18-4-R5 — a scene's digest reads this boot's frames
    /// written since the previous scene digest: `(boot_nonce, since_ns)`.
    scene: std::sync::Mutex<Option<(u64, u64)>>,
}

impl MorningDigestRenderer {
    pub fn new(
        audit_db: std::path::PathBuf,
        journal_path: std::path::PathBuf,
        frame_sink: Arc<dyn Fn(u32, &[u8]) + Send + Sync>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            audit_db,
            journal_path,
            frame_sink,
            clock,
            rendered_day: std::sync::Mutex::new(None),
            scene: std::sync::Mutex::new(None),
        }
    }

    /// Review ruling D-18-4-R5 (BH-1) — a compressed scene's day: the
    /// scenario clock names the day, but the TL stamps frames in wall time,
    /// so each scene digest selects the frames of boot `boot_nonce` written
    /// since the previous one (that day's pass) for (a)–(d), never a time
    /// window around the scenario instant.
    pub fn render_scene_day(&self, pid: u32, boot_nonce: u64) -> Result<(), String> {
        self.scene
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get_or_insert((boot_nonce, 0));
        self.render_if_new_day(pid)
    }

    /// Render now (the clock's instant) unless today's digest was already
    /// rendered.
    pub fn render_if_new_day(&self, pid: u32) -> Result<(), String> {
        self.render_at(self.clock.now_ns(), pid).map(drop)
    }

    /// [`Self::render_if_new_day`] for a serving host: a failure is logged.
    pub fn render_logged(&self, pid: u32) {
        if let Err(error) = self.render_if_new_day(pid) {
            eprintln!("maos run: {error}");
        }
    }

    /// Render at `now_ns` unless a digest was already rendered for that local
    /// day or a later one (a clock stepped back across midnight never
    /// renders a duplicate; review EC-7). Returns the event when it rendered.
    pub fn render_at(&self, now_ns: u64, pid: u32) -> Result<Option<serde_json::Value>, String> {
        let offset = self.clock.utc_offset_secs();
        let day = local_day(now_ns, offset);
        let mut rendered_day = self
            .rendered_day
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if rendered_day.is_some_and(|d| day <= d) {
            return Ok(None);
        }
        let scene = *self.scene.lock().unwrap_or_else(|error| error.into_inner());
        let (digest, read_until) = Butler::new()
            .digest_value(&self.audit_db, &self.journal_path, now_ns, offset, scene)
            .map_err(|error| format!("butler morning digest: {error}"))?;
        if let (Some((boot_nonce, _)), Some(until)) = (scene, read_until) {
            *self.scene.lock().unwrap_or_else(|error| error.into_inner()) =
                Some((boot_nonce, until + 1));
        }
        let event = serde_json::json!({
            "event": "morning_digest",
            "now_ns": now_ns,
            "digest": digest,
        });
        let line = event.to_string();
        (self.frame_sink)(pid, line.as_bytes());
        println!("{line}");
        *rendered_day = Some(day);
        Ok(Some(event))
    }
}

/// Outcome of a director option pick (FORK 2; Story 18-4 D-18-4-03/04 A:
/// the picked option's declared action, and what its effect was).
#[derive(Debug, Clone, Serialize)]
pub struct OptionPickOutcome {
    /// The action the picked option declared (`linear_note` / `reminder` /
    /// `snooze`).
    pub action: OptionAction,
    /// A pick whose action is not `snooze` (D-18-4-01 A).
    pub accepted: bool,
    /// What the effect was, typed: never `written` for an effect that did not
    /// run, and never text for a not-dispatched or outcome-unknown write.
    pub effect: PickEffect,
    /// true if a Linear note was written.
    pub linear_note_written: bool,
    /// true if a Slack reminder was queued (stub until v0.4).
    pub reminder_set: bool,
    /// true if the notification was snoozed.
    pub snoozed: bool,
    /// The clock instant a snooze re-checks at (clock + 15 min).
    pub snooze_until_ns: Option<u64>,
    /// Human-readable message for the shell to render.
    pub message: String,
}

/// The typed effect of a director's pick (Story 23.9, D-23-9-44/46, O5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickEffect {
    /// The Linear write was answered and accepted.
    LinearNoteWritten,
    /// No MCP port is configured; nothing was sent.
    Refused,
    /// The Slack reminder stub (live send v0.4).
    ReminderStub,
    /// The notification was snoozed.
    Snoozed,
    /// The Linear write provably sent no mutating byte; the decision is
    /// recorded and the option consumed.
    NotDispatched(NotDispatchedReason),
    /// The Linear write may have reached the server; never resent.
    RemoteOutcomeUnknown(UnknownDetail),
    /// Any other typed failure of the write (the error's stable text).
    Failed(String),
}

impl PickEffect {
    /// The stable label scene lines and replies carry.
    pub fn label(&self) -> String {
        match self {
            Self::LinearNoteWritten => "written".into(),
            Self::Refused => "refused (mcp unconfigured)".into(),
            Self::ReminderStub => "stub (live send v0.4)".into(),
            Self::Snoozed => "snoozed".into(),
            Self::NotDispatched(reason) => format!("not_dispatched:{}", reason.code()),
            Self::RemoteOutcomeUnknown(detail) => {
                format!("remote_outcome_unknown:{}", detail.audit.code())
            }
            Self::Failed(_) => "failed".into(),
        }
    }
}

impl Serialize for PickEffect {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.label())
    }
}

impl OptionPickOutcome {
    fn new(action: OptionAction, effect: PickEffect, message: String) -> Self {
        Self {
            action,
            accepted: action != OptionAction::Snooze,
            linear_note_written: effect == PickEffect::LinearNoteWritten,
            reminder_set: effect == PickEffect::ReminderStub,
            snoozed: effect == PickEffect::Snoozed,
            snooze_until_ns: None,
            effect,
            message,
        }
    }
}

/// `inspect_pick`'s plan: what the pick would do, bound to the exact
/// notification it saw. Consumes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickPlan {
    /// The action the picked option declares.
    pub action: OptionAction,
    /// The 1-based pick.
    pub pick: usize,
    /// The `seq` of the inspected notification.
    pub notification_seq: u64,
}

/// `commit_pick`'s result: the decision is recorded and the inspected
/// notification consumed; nothing was sent.
#[derive(Debug)]
pub struct PickCommit {
    action: OptionAction,
    kind: CommitKind,
}

#[derive(Debug)]
enum CommitKind {
    /// Reminder and Snooze: the local effect ran; the outcome is final.
    Done(OptionPickOutcome),
    /// `LinearNote`: the governed write is the host's.
    Linear { args: LinearWriteArgs },
}

impl PickCommit {
    pub fn action(&self) -> OptionAction {
        self.action
    }

    /// The owned Linear write arguments, for a `LinearNote` commit.
    pub fn linear_write(&self) -> Option<LinearWriteArgs> {
        match &self.kind {
            CommitKind::Linear { args } => Some(args.clone()),
            CommitKind::Done(_) => None,
        }
    }

    /// The finished outcome of a Reminder or Snooze commit.
    pub fn finished(&self) -> Option<&OptionPickOutcome> {
        match &self.kind {
            CommitKind::Done(outcome) => Some(outcome),
            CommitKind::Linear { .. } => None,
        }
    }
}

/// Butler's own Spirit id — the `spirit_id` it writes scalars under and the id
/// every digest cite / halt frame is attributed to.
pub const BUTLER_SPIRIT_ID: &str = "butler";

/// Butler's spirit_pid at v0.3-β. The daemon is single-Spirit (consistent with
/// the rest of the composition root, which uses pid 0); Story 8.11 threads the
/// real per-Spirit pid through the production port.
pub const BUTLER_SPIRIT_PID: u32 = 0;

/// Story 8.11 AC5(f) — the scalar **tag** Butler writes for a calendar-conflict
/// epistemic halt. This is the canary constant shared between the production
/// daemon (`maos-bin`) and the JB-3 journey harness (`maos-journey-test`): JB-3
/// references THIS constant, not a string literal, so any drift (the sketch's
/// erroneous `self.belief_variance` → production `belief_variance`) is a COMPILE
/// error, not a silent body edit (Story 8.11 corrected the sketch mismatch).
pub const SCALAR_TAG_BELIEF_VARIANCE: &str = "belief_variance";

/// Story 8.11 AC5(f) — the rendered halt screen-string the `maos run` daemon
/// prints to stdout when an epistemic halt fires (`"halted on <tag>"`). The JB-3
/// PTY screen assertion binds to THIS function output, so the production halt
/// render-string and the harness assertion can never drift apart.
pub fn halt_screen_line(tag: &str) -> String {
    format!("halted on {tag}")
}

// ───────────────────────────────────────────────────────────────────────────
// Scenario world-state (the non-scored `input` object of each corpus row).
// ───────────────────────────────────────────────────────────────────────────

/// Lifecycle status of a calendar event. Only `Confirmed` events participate
/// in an *unresolved* conflict — a `Tentative`/`Cancelled` overlap is
/// auto-resolvable and does NOT warrant a halt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventStatus {
    Confirmed,
    Tentative,
    Cancelled,
}

/// A calendar event in the scenario world-state. Times are minutes-of-day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalendarEvent {
    pub id: String,
    pub title: String,
    pub start_min: u32,
    pub end_min: u32,
    pub status: EventStatus,
}

/// A comms message (e.g. a Slack thread) in the scenario world-state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommsMessage {
    pub id: String,
    pub from: String,
    /// 0..=3 — higher is more urgent.
    pub urgency: u8,
    pub awaiting_reply: bool,
}

/// The world-state Butler's `on_idle` reasons over. In production these come
/// from real Calendar/Slack MCP drivers; at v0.3 they are served by the
/// fixture-replay MCP provider seeded per corpus scenario (Decision B).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ScenarioInput {
    #[serde(default)]
    pub calendar: Vec<CalendarEvent>,
    #[serde(default)]
    pub comms: Vec<CommsMessage>,
    /// Director-preference alignment in [0.0, 1.0]; `None` ⇒ fully aligned
    /// (1.0). A low value is the comms-triage *drift* signal.
    #[serde(default)]
    pub preference_alignment: Option<f32>,
}

// ───────────────────────────────────────────────────────────────────────────
// Anticipatory reasoning output.
// ───────────────────────────────────────────────────────────────────────────

/// A detected overlap between two confirmed calendar events.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConflictPair {
    pub a: String,
    pub b: String,
}

/// A single comms-triage outcome (highest-urgency awaiting-reply first).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TriagedComms {
    pub id: String,
    pub urgency: u8,
    pub needs_attention: bool,
}

/// The result of Butler's anticipatory pass over a scenario.
///
/// `belief_variance` / `user_preference_drift` are *proxies* — the kernel
/// compares them against the manifest `[epistemic_policy]` thresholds.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Assessment {
    pub conflicts: Vec<ConflictPair>,
    pub triage: Vec<TriagedComms>,
    pub belief_variance: f32,
    pub user_preference_drift: f32,
    /// Story 18-4 (D-18-4-01 A) — the rolling acceptance window, `Some` only
    /// when it informed `belief_variance` (a conflict and ≥ 5 decided offers,
    /// review ruling D-18-4-R2); its per-work-mode rates are the halt's
    /// diagnostic.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<AcceptanceWindow>,
}

impl Assessment {
    /// The single scalar Butler writes for this scenario — the most salient
    /// concern. The kernel decides whether it crosses the `[epistemic_policy]`
    /// threshold; Butler does NOT hardcode the thresholds.
    ///
    /// Returns `(tag, value, derived_from)`. Story 18-4 (review EC-2): a
    /// ledger-informed `belief_variance` replaces the conflict proxy only —
    /// a conflict-free pass keeps the drift scalar first.
    pub fn primary_scalar(&self) -> (&'static str, f64, String) {
        if !self.conflicts.is_empty() {
            let derived_from = match &self.acceptance {
                Some(window) => format!("acceptance-window:{}/{}", window.accepted, window.offers),
                None => format!(
                    "calendar-conflict:{}",
                    self.conflicts
                        .iter()
                        .map(|c| format!("{}~{}", c.a, c.b))
                        .collect::<Vec<_>>()
                        .join(",")
                ),
            };
            (
                SCALAR_TAG_BELIEF_VARIANCE,
                self.belief_variance as f64,
                derived_from,
            )
        } else if self.user_preference_drift < 1.0 {
            (
                "user_preference_drift",
                self.user_preference_drift as f64,
                "comms-preference-drift".to_string(),
            )
        } else {
            (
                SCALAR_TAG_BELIEF_VARIANCE,
                self.belief_variance as f64,
                "no-conflict".to_string(),
            )
        }
    }
}

// ───────────────────────────────────────────────────────────────────────────
// Morning digest (FR17, Spirit-side).
// ───────────────────────────────────────────────────────────────────────────

/// A task completed in the last-24h window, with its citeable audit ref.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CompletedTask {
    pub intent: String,
    pub outcome: String,
    /// 32-char hex of the 16-byte Transparency-Log frame id (the cite).
    pub source_log_ref: String,
}

/// An open halt requiring director resolution.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OpenHalt {
    pub intent: String,
    pub source_log_ref: String,
}

/// Story 19-4 (D-19-4-07 A) — a halt the director resolved inside the
/// window: its `epistemic.halt` frame joined to the `halt.resolve` approval
/// decision (`reasoning` = `halt=<id>: …`) that answered it. FR17(b) lists
/// only OPEN halts; a resolved one is reported here, never there.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResolvedHalt {
    pub intent: String,
    pub halt_id: String,
    /// The resolution kind label: `provided_context`, `accepted_halt` or
    /// `authorized_override`.
    pub resolution: String,
    /// 32-char hex of the halt's Transparency-Log frame id (the cite).
    pub source_log_ref: String,
}

/// A flagged anomaly that cleared the confidence floor.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AnomalyItem {
    pub observer: String,
    pub subject: String,
    pub summary: String,
    pub confidence: f32,
    /// Story 18-4 (D-18-4-07 A) — the `anomaly.flagged:` TL frame it was read
    /// from, on the production path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_log_ref: Option<String>,
}

/// The composed FR17 morning digest.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MorningDigest {
    /// (a) tasks completed in the last 24h with outcome tags.
    pub completed: Vec<CompletedTask>,
    /// (b) open halts requiring resolution.
    pub open_halts: Vec<OpenHalt>,
    /// Story 19-4 (D-19-4-07 A) — halts the window also resolved.
    pub resolved_halts: Vec<ResolvedHalt>,
    /// (c) flagged anomalies with confidence ≥ the floor.
    pub anomalies: Vec<AnomalyItem>,
    /// (d) trust bar reflecting yesterday's predicate-fire rate (1.0 = full trust).
    pub trust_bar: f32,
}

/// Anomaly confidence floor for digest item (c) — architecture §6.1 / AC5.
pub const ANOMALY_CONFIDENCE_FLOOR: f32 = 0.6;

// ── Frame kind constants (avoid stringly-typed matching) ────────────────────
const FRAME_KIND_TASK_COMPLETE: &str = "task.complete";
const FRAME_KIND_EPISTEMIC_HALT: &str = "epistemic.halt";
const FRAME_KIND_TELEMETRY_EVENT: &str = "telemetry.event";
/// Story 19-4 (D-19-4-07 A) — the approval-decision capability a halt
/// resolution is journaled under (`journal_halt_resolution`).
const CAPABILITY_HALT_RESOLVE: &str = "halt.resolve";

/// Nanoseconds in a day (the digest's day is the [`Clock`]'s local day).
pub const NANOS_PER_DAY: u64 = maos_spirit_sdk::clock::NANOS_PER_DAY;

/// Story 18-1 (review ruling D-18-1-R3) — the Transparency Log intent prefix
/// of ONE predicate evaluation. The composition root writes a
/// `telemetry.event` frame `epistemic.evaluated:<tag>` for every scalar write
/// it evaluates against `[epistemic_policy]`: the TL records no pass or hook
/// fire (measured: an `on_idle` pass writes no frame of its own, and the
/// deterministic path writes no inference frame), so this frame is the
/// fire rate's denominator.
pub const INTENT_PREDICATE_EVALUATED: &str = "epistemic.evaluated:";

/// Story 18-4 (D-18-4-07 A) — the TL intent prefix of a surfaced anomaly:
/// `anomaly.flagged:<source>`, a `telemetry.event` frame whose payload is the
/// `NotificationEvent::AnomalyFlagged` fields.
pub const INTENT_ANOMALY_FLAGGED: &str = "anomaly.flagged:";

/// Story 18-4 (D-18-4-07 A) — which anomaly producers journal
/// [`INTENT_ANOMALY_FLAGGED`] frames, and which do not yet (the Observer's
/// structural anomalies): an empty `(c)` reads against this basis.
pub const ANOMALY_SOURCES_WIRED: [&str; 1] = ["escape-detector"];
pub const ANOMALY_SOURCES_UNWIRED: [&str; 1] = ["observer"];

/// FR17 (d)'s input: yesterday's predicate fires over predicate evaluations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PredicateFireRate {
    /// The local day (days since the epoch at the clock's offset) the rate
    /// covers.
    pub local_day: u64,
    /// `epistemic.halt` frames whose intent is an evaluated tag.
    pub fires: usize,
    /// `epistemic.evaluated:<tag>` frames.
    pub evaluations: usize,
}

impl PredicateFireRate {
    /// Fires over evaluations, in `[0, 1]`; 0.0 when nothing was evaluated
    /// (no predicate could fire).
    pub fn rate(&self) -> f32 {
        if self.evaluations == 0 {
            0.0
        } else {
            (self.fires as f32 / self.evaluations as f32).min(1.0)
        }
    }
}

/// Story 18-1 (review ruling D-18-1-R3) — FR17 (d)'s source: over the local
/// day before `now_ns` (Story 18-4, D-18-4-06 A: at `utc_offset_secs`), the
/// `epistemic.halt` frames whose intent is a tag with an
/// `epistemic.evaluated:<tag>` frame (a predicate fire; planned-unload
/// receipts and halts of tags never evaluated are not fires), over those
/// evaluation frames.
pub fn yesterday_predicate_fire_rate(
    audit_db: &Path,
    now_ns: u64,
    utc_offset_secs: i32,
) -> Result<PredicateFireRate, ButlerError> {
    use maos_spirit_sdk::clock::local_day_start_ns;
    let today = local_day(now_ns, utc_offset_secs);
    let yesterday = today.saturating_sub(1);
    let entries = query(
        audit_db,
        AuditFilter {
            since_ns: Some(local_day_start_ns(yesterday, utc_offset_secs)),
            until_ns: Some(local_day_start_ns(today, utc_offset_secs).saturating_sub(1)),
            ..Default::default()
        },
    )
    .map_err(ButlerError::Audit)?;
    Ok(fire_rate(&entries, yesterday))
}

/// FR17 (d)'s count over `entries`, labelled `local_day`.
fn fire_rate(entries: &[maos_audit::AuditEntry], local_day: u64) -> PredicateFireRate {
    let evaluated: Vec<&str> = entries
        .iter()
        .filter(|e| e.kind == FRAME_KIND_TELEMETRY_EVENT)
        .filter_map(|e| e.intent.strip_prefix(INTENT_PREDICATE_EVALUATED))
        .collect();
    let fires = entries
        .iter()
        .filter(|e| e.kind == FRAME_KIND_EPISTEMIC_HALT && evaluated.contains(&e.intent.as_str()))
        .count();
    PredicateFireRate {
        local_day,
        fires,
        evaluations: evaluated.len(),
    }
}

/// Errors Butler's digest and (Story 18-1) inference paths can surface.
#[derive(Debug)]
pub enum ButlerError {
    /// The audit read (`ranged_recall` / `query`) failed.
    Audit(AuditError),
    /// A digest item cited a malformed `source_log_ref` hex.
    BadFrameIdHex(String),
    /// Building the distillation request violated I11.
    Distillation(DistillationError),
    /// Internal consistency check failed (e.g. composed vs query views disagree).
    Internal(String),
    /// Story 18-1 — the bound Inference Port has no binding yet, or the
    /// per-pass token mint was refused.
    Unbound(String),
    /// Story 18-1 — `InferencePort::complete` failed (provider error,
    /// capability denial, cassette exhaustion or strict drift).
    Inference(InferenceError),
    /// Story 18-1 (D-18-1-03 A) — the completion is not a valid proposal.
    Proposal(String),
    /// Story 32.1 — the completion carried no text (`incomplete`: the token
    /// cap was spent before any text, for example on thinking). Raised after
    /// the usage report, distinct from a malformed [`ButlerError::Proposal`].
    EmptyReply { incomplete: bool },
    /// Story 18-8 AC5 (review ruling D-18-8-R4, D-18-1-04 A) — bound, and
    /// BOTH MCP fetches failed with something other than `Unconfigured`:
    /// the pass is refused before `complete` (no model call).
    McpUnavailable {
        calendar: ButlerMcpError,
        comms: ButlerMcpError,
    },
    /// Story 18-4 (D-18-4-02 A) — the acceptance record could not be
    /// restored from (or written to) the principal namespace.
    Ledger(String),
    /// Story 23.9 — the unscoped `on_idle` of a Butler with a live MCP port:
    /// no network call is made; the host must fire it scoped.
    ScopedFiringRequired,
    /// Story 23.9 — the scalar write was refused: the firing's admitted pid is
    /// not the pid the scalar port is bound to (`bound` is `None` while the
    /// host resolves none).
    ScalarPidMismatch { firing: u32, bound: Option<u32> },
}

impl std::fmt::Display for ButlerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ButlerError::Audit(e) => write!(f, "audit read error: {e}"),
            ButlerError::BadFrameIdHex(s) => write!(f, "malformed source_log_ref hex: {s}"),
            ButlerError::Distillation(e) => write!(f, "distillation error: {e}"),
            ButlerError::Internal(s) => write!(f, "internal consistency error: {s}"),
            ButlerError::Unbound(s) => write!(f, "inference unavailable: {s}"),
            ButlerError::Inference(e) => write!(f, "inference failed: {e}"),
            ButlerError::Proposal(s) => write!(f, "malformed proposal: {s}"),
            ButlerError::EmptyReply { incomplete: true } => {
                write!(
                    f,
                    "the completion was empty: the token cap was spent before any text"
                )
            }
            ButlerError::EmptyReply { incomplete: false } => write!(f, "the completion was empty"),
            ButlerError::McpUnavailable { calendar, comms } => {
                write!(
                    f,
                    "MCP data unavailable: calendar: {calendar}; comms: {comms}"
                )
            }
            ButlerError::Ledger(s) => write!(f, "acceptance record: {s}"),
            ButlerError::ScopedFiringRequired => write!(f, "scoped firing required"),
            ButlerError::ScalarPidMismatch { firing, bound } => write!(
                f,
                "scalar write refused: firing pid {firing} is not the scalar port's bound pid \
                 {bound:?}"
            ),
        }
    }
}
impl std::error::Error for ButlerError {}

// ───────────────────────────────────────────────────────────────────────────
// The Butler Spirit.
// ───────────────────────────────────────────────────────────────────────────

/// Butler reference Spirit. Optionally holds the scenario its `on_idle` pass
/// reasons over (the kernel/fixture-replay seeds this in production).
#[derive(Clone)]
pub struct Butler {
    pending: Option<ScenarioInput>,
    /// The assessment from the most recent `on_idle` firing. Persists so the
    /// computation is observable (not silently discarded) and testable.
    /// Thread-safe (`Arc<Mutex<..>>`) so Butler remains `Sync` as required
    /// by the `#[spirit]` macro.
    last_assessment: Arc<std::sync::Mutex<Option<Assessment>>>,
    /// Story 8.10 AC1 — the epistemic-scalar **write** port. When `Some`,
    /// `on_idle` drives the assessed scalar through the kernel policy path so
    /// the `[epistemic_policy]` halt can fire. `None` (the test/daemon default
    /// pre-8.11) is store-only — the `None`-footgun closed by construction in
    /// Story 8.11 (production port non-`Option` or boot-loud).
    scalar_port: Option<Arc<dyn EpistemicScalarPort>>,
    /// The `Option<HaltReceipt>` from the most recent `on_idle` scalar write, so
    /// the firing is OBSERVABLE (not silently discarded). `None` when no port is
    /// wired or no halt fired.
    last_halt_receipt: Arc<std::sync::Mutex<Option<HaltReceipt>>>,
    /// Story 8.14b FORK 1 — the MCP domain port for fetching real calendar/comms
    /// data and writing Linear notes. When `Some`, `on_idle` calls it to build
    /// the `ScenarioInput` from real data instead of using `self.pending`.
    /// Story 19-2 (D-19-2-07 A) — shared across clones, so a port installed
    /// after `attach` is the live handle's own port too.
    mcp_port: Arc<parking_lot::Mutex<Option<Arc<dyn ButlerMcpPort>>>>,
    /// Story 8.14b FORK 2 — the pending notification from the last `on_idle`,
    /// so `handle_option_pick` can dispatch the selected option.
    /// `parking_lot::Mutex` — Butler is `Send + Sync` behind `Arc`; `parking_lot`
    /// preferred over `std::sync::Mutex` for non-poisoning behavior.
    last_notification: Arc<parking_lot::Mutex<Option<NotificationPayload>>>,
    /// JB-5 — shared output channel for daemon-level output_shape validation.
    /// The daemon sets this before loading the Spirit; Butler serializes its
    /// notification to JSON here during `on_idle`. After `fire_on_idle` returns,
    /// the daemon reads from this channel and validates against the manifest's
    /// `OutputShapePredicate`.
    output_channel: Option<Arc<std::sync::Mutex<Option<serde_json::Value>>>>,
    /// Story 18-1 (AC1) — the bound Inference Port. `None` ⇒ the deterministic
    /// path (ADR-064: unset mode never touches the router).
    inference: Option<ButlerInference>,
    /// Story 18-1 (D-18-1-04 A) — the typed refusal of the most recent pass,
    /// taken by the composition root (`--once` exits non-zero on it).
    pass_error: Arc<std::sync::Mutex<Option<ButlerError>>>,
    /// Story 18-1 (D-18-1-08 A) — run after every `on_idle` pass; the
    /// composition root renders the morning digest from it on a day rollover.
    post_pass_hook: Option<Arc<dyn Fn(u32) + Send + Sync>>,
    /// Story 18-4 (CR-1) — the clock the renderer, the snooze and the
    /// acceptance window read (the wall clock in UTC unless a host binds one).
    clock: Arc<dyn Clock>,
    /// Story 18-4 (D-18-4-01 A) — the director's decisions, one per local day.
    ledger: Arc<std::sync::Mutex<AcceptanceLedger>>,
    /// Story 18-4 (D-18-4-02 A) — the principal-namespace binding of the
    /// record (`None` ⇒ in-memory only: no principal is known).
    acceptance: Option<Arc<AcceptanceBinding>>,
    /// Story 19-2 (D-19-2-07 A) — the pid source the host attached this
    /// Butler with (`None` until [`ButlerSeam::attach`]).
    pid_of: Option<PidSource>,
    /// Story 18-5 (AC2.3) — the host-bound context reporter and the status
    /// of Butler's most recent report.
    context: Option<Arc<dyn ContextBudgetPort>>,
    last_context: Arc<std::sync::Mutex<Option<ContextStatus>>>,
    /// Story 23.9 (D-23-9-26) — the publication gate. A host's
    /// [`ButlerSeam::attach`] installs the gate of the Spirit id; a bare
    /// Butler owns its own.
    gate: Arc<PublicationGate>,
    /// Story 23.9 (D-23-9-44) — the sequence the next stored notification takes.
    notification_seq: Arc<AtomicU64>,
}

impl std::fmt::Debug for Butler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Butler")
            .field("pending", &self.pending)
            .field("has_scalar_port", &self.scalar_port.is_some())
            .field("has_mcp_port", &self.mcp_port.lock().is_some())
            .field("has_inference", &self.inference.is_some())
            .finish()
    }
}

#[spirit]
impl Butler {
    /// Anticipatory idle pass. Cancellation-aware; bounded (it does a single
    /// linear pass over the pending scenario, well within `time_cap_seconds`).
    ///
    /// Story 8.14b: when `mcp_port` is `Some`, fetches real calendar/comms
    /// data via the MCP domain port and builds a live `ScenarioInput`. Falls
    /// back to `self.pending` when `mcp_port` is `None` (backwards-compat
    /// preserved — existing smoke tests unchanged).
    ///
    /// Story 18-1: the post-pass hook (the composition root's morning-digest
    /// rollover check) runs after every pass, refused or not.
    fn on_idle(&self, ctx: &mut Ctx) {
        if ctx.cancellation().is_cancelled() {
            return;
        }
        self.idle_pass_unscoped();
    }
}

impl Butler {
    /// Story 23.9 — the scoped `on_idle` body the host's scoped-idle hook
    /// runs: cancellation-aware, then [`Self::idle_pass_scoped`].
    pub fn on_idle_scoped(&self, ctx: &mut Ctx, firing: &dyn FiringHandle) {
        if ctx.cancellation().is_cancelled() {
            return;
        }
        self.idle_pass_scoped(firing);
    }

    /// The runtime-owned handle the scoped-idle hooks return: a clone (every
    /// piece of state is `Arc`-shared) the door downcasts back with
    /// [`Self::from_runtime_handle`]. The seam keeps no Butler.
    pub fn runtime_handle(&self) -> Arc<dyn std::any::Any + Send + Sync> {
        Arc::new(self.clone())
    }

    /// The Butler a [`Self::runtime_handle`] carries.
    pub fn from_runtime_handle(handle: &(dyn std::any::Any + Send + Sync)) -> Option<&Butler> {
        handle.downcast_ref::<Butler>()
    }

    /// The publication gate this Butler publishes under (the `--once` root's
    /// reader takes it before reading the output channel and `pass_error`).
    pub fn gate(&self) -> &Arc<PublicationGate> {
        &self.gate
    }
}

impl Default for Butler {
    fn default() -> Self {
        Self {
            pending: None,
            last_assessment: Arc::new(std::sync::Mutex::new(None)),
            scalar_port: None,
            last_halt_receipt: Arc::new(std::sync::Mutex::new(None)),
            mcp_port: Arc::default(),
            last_notification: Arc::new(parking_lot::Mutex::new(None)),
            output_channel: None,
            inference: None,
            pass_error: Arc::new(std::sync::Mutex::new(None)),
            post_pass_hook: None,
            clock: Arc::new(SystemClock::UTC),
            ledger: Arc::default(),
            acceptance: None,
            pid_of: None,
            context: None,
            last_context: Arc::default(),
            gate: Arc::default(),
            notification_seq: Arc::default(),
        }
    }
}

impl Butler {
    /// The body of [`Butler::on_idle`]: no scope. A Butler with a live MCP
    /// port makes NO network call here (`pass_error` = `scoped firing
    /// required`); the built-in scenario path is unchanged.
    fn idle_pass_unscoped(&self) {
        let pid = self
            .pid_of
            .as_ref()
            .and_then(|pid_of| pid_of())
            .unwrap_or(0);
        self.pass(&UnscopedFiring::new(pid), false);
    }

    /// Story 23.9 — one idle pass under `firing`: the MCP reads take the
    /// firing, the inference runs only while it is current, and the whole
    /// publication set runs under the gate with the liveness check inside it.
    /// The post-pass hook then runs outside the gate with the firing's
    /// admitted pid, once the firing's publication (or refusal) committed.
    pub fn idle_pass_scoped(&self, firing: &dyn FiringHandle) {
        self.pass(firing, true);
    }

    fn pass(&self, firing: &dyn FiringHandle, scoped: bool) {
        if self.run_pass(firing, scoped) {
            if let Some(hook) = &self.post_pass_hook {
                hook(firing.pid());
            }
        }
    }

    /// Returns whether the pass's publication or refusal committed.
    fn run_pass(&self, firing: &dyn FiringHandle, scoped: bool) -> bool {
        if !firing.is_current() {
            return false;
        }
        let mcp = self.mcp_port();
        if mcp.is_some() && !scoped {
            return self.refuse(firing, ButlerError::ScopedFiringRequired);
        }
        // Story 18-4 (D-18-4-02 A; review EC-1/AA-1) — every pass reads the
        // record the principal namespace holds now before the window; a failed
        // read refuses the pass typed.
        if let Err(error) = self.refresh_record() {
            return self.refuse(firing, error);
        }
        // Story 8.14b — build the scenario from real MCP data when the port
        // is wired (--live), otherwise fall back to the injected pending
        // scenario (fixture-replay / smoke tests).
        let scenario = if let Some(mcp) = mcp {
            let PairedRead { calendar, comms } = mcp.paired_read(firing);
            match (calendar, comms) {
                // Story 18-8 AC5 (review ruling D-18-8-R4): bound, and BOTH
                // fetches failed with something other than `Unconfigured` —
                // the model would reason over nothing, so the pass is refused
                // before `complete`. One unconfigured server plus one failed
                // fetch (or any partial data) is not "both": it proceeds. A
                // lane-busy refusal on both is such a failure: a live firing
                // refuses and clears the pending option (L8).
                (Err(calendar), Err(comms))
                    if self.inference.is_some()
                        && !is_unconfigured(&calendar)
                        && !is_unconfigured(&comms) =>
                {
                    return self.refuse(firing, ButlerError::McpUnavailable { calendar, comms });
                }
                (calendar, comms) => Some(ScenarioInput {
                    calendar: fetched("calendar", calendar),
                    comms: fetched("comms", comms),
                    preference_alignment: None,
                }),
            }
        } else {
            self.pending.clone()
        };

        let Some(scenario) = &scenario else {
            return firing.is_current();
        };
        // Run the anticipatory reasoning (local, unpublished).
        let mut assessment = self.assess(scenario);
        let conflict_summary = assessment
            .conflicts
            .iter()
            .map(|c| format!("{} ↔ {}", c.a, c.b))
            .collect::<Vec<_>>()
            .join("; ");

        let notification = match &self.inference {
            // Story 18-1 (D-18-1-03/04 A) — bound: the proposal and
            // `user_preference_drift` are the model's. A failed or
            // malformed completion refuses the pass typed: no
            // notification, no scalar write, never the arithmetic one.
            // Review ruling D-18-1-R6: the model is called every pass
            // (the drift scalar is its), but a notification is stored and
            // emitted only when conflicts exist, as on the deterministic
            // path. Story 23.9: a firing that is no longer current never
            // reaches the model (a cancel between this check and the call
            // can waste one inference but cannot publish).
            Some(live) => {
                if !firing.is_current() {
                    return false;
                }
                match self.infer_proposal(live, scenario, &assessment) {
                    Ok(proposal) => {
                        assessment.user_preference_drift = proposal.user_preference_drift;
                        (!assessment.conflicts.is_empty()).then(|| NotificationPayload {
                            pattern: proposal.pattern,
                            confidence: proposal.confidence,
                            evidence: proposal.evidence,
                            options: proposal.options,
                            conflict_summary,
                            seq: 0,
                        })
                    }
                    Err(error) => return self.refuse(firing, error),
                }
            }
            // Story 8.14b FORK 2 — if there are conflicts, store a
            // notification payload so handle_option_pick can dispatch.
            None if !assessment.conflicts.is_empty() => Some(NotificationPayload {
                pattern: "calendar-conflict".into(),
                confidence: assessment.belief_variance,
                evidence: format!(
                    "{} unresolved calendar conflict(s)",
                    assessment.conflicts.len()
                ),
                options: DETERMINISTIC_OPTIONS
                    .iter()
                    .map(|o| (*o).to_owned())
                    .collect(),
                conflict_summary,
                seq: 0,
            }),
            None => None,
        };
        self.publish_pass(firing, notification, assessment)
    }

    /// The publication set of one firing, all-or-none under the gate with the
    /// liveness check inside it: `last_notification`, the output channel, the
    /// scalar write with `last_halt_receipt`, `last_assessment`. Returns
    /// whether it committed.
    fn publish_pass(
        &self,
        firing: &dyn FiringHandle,
        notification: Option<NotificationPayload>,
        assessment: Assessment,
    ) -> bool {
        let committed = self.gate.publish(firing, || {
            // The scalar port writes at the pid the host binds it to; a
            // firing admitted at another pid is refused before any effect.
            if self.scalar_port.is_some() {
                if let Some(pid_of) = &self.pid_of {
                    let bound = pid_of();
                    if bound != Some(firing.pid()) {
                        let error = ButlerError::ScalarPidMismatch {
                            firing: firing.pid(),
                            bound,
                        };
                        eprintln!("butler: on_idle pass refused: {error}");
                        *self.pass_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(error);
                        return false;
                    }
                }
            }
            if let Some(mut notification) = notification {
                notification.seq = self
                    .notification_seq
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                    + 1;
                *self.last_notification.lock() = Some(notification);
            }

            // JB-5 — serialize the notification to the output channel so the
            // daemon can validate it against the manifest's OutputShapePredicate.
            if let Some(ch) = &self.output_channel {
                let guard = self.last_notification.lock();
                if let Some(notification) = &*guard {
                    let json = serde_json::to_value(notification).unwrap_or_default();
                    *ch.lock().unwrap() = Some(json);
                }
            }

            // Story 8.10 AC1 — when the epistemic-scalar port is wired, drive
            // the assessed scalar through the kernel policy path so the
            // `[epistemic_policy]` halt fires.
            if let Some(port) = &self.scalar_port {
                let (tag, value, derived_from) = assessment.primary_scalar();
                let result = port.write_scalar(
                    BUTLER_SPIRIT_PID,
                    BUTLER_SPIRIT_ID,
                    tag,
                    value,
                    &derived_from,
                );
                let mut guard = self
                    .last_halt_receipt
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                match result {
                    Ok(receipt) => *guard = receipt,
                    Err(_) => *guard = None,
                }
            }

            *self.last_assessment.lock().unwrap() = Some(assessment);
            true
        });
        committed == Some(true)
    }

    /// Story 18-1 (AC1) — one `InferencePort::complete` per pass: mint the
    /// pass's token, name the bound provider, parse the completion.
    fn infer_proposal(
        &self,
        live: &ButlerInference,
        scenario: &ScenarioInput,
        assessment: &Assessment,
    ) -> Result<ButlerProposal, ButlerError> {
        let binding = live
            .binding
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| ButlerError::Unbound("the inference binding is not ready".into()))?;
        let (token, spirit_pid) = (binding.mint)().map_err(ButlerError::Unbound)?;
        let req = InferenceRequest::new(
            spirit_pid,
            token,
            proposal_prompt(scenario, assessment)?,
            InferenceOptions {
                max_tokens: 512,
                temperature: Some(0.0),
                model_id: binding.model_id,
                ..Default::default()
            },
            Some(binding.provider_id),
            Vec::new(),
        );
        let response = live.port.complete(req).map_err(ButlerError::Inference)?;
        // Story 18-5 (AC2.3) — Butler reports its own count; the kernel never
        // estimates it.
        if let Some(port) = &self.context {
            let usage = &response.usage;
            let status = port
                .report_context_used(usage.input_tokens.saturating_add(usage.output_tokens))
                .map_err(|e| ButlerError::Unbound(e.to_string()))?;
            *self.last_context.lock().unwrap_or_else(|e| e.into_inner()) = Some(status);
        }
        match response.outcome() {
            ReplyOutcome::Empty => return Err(ButlerError::EmptyReply { incomplete: false }),
            ReplyOutcome::EmptyIncomplete => {
                return Err(ButlerError::EmptyReply { incomplete: true })
            }
            ReplyOutcome::Text | ReplyOutcome::PartialIncomplete => {}
        }
        parse_proposal(&response.text)
    }

    /// A Butler with no pending scenario (digest-only / production default).
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with_scenario(scenario: ScenarioInput) -> Self {
        Self {
            pending: Some(scenario),
            ..Self::default()
        }
    }

    /// Story 18-4 (CR-1) — read `clock` instead of the wall clock: the
    /// renderer's day, the snooze time and the acceptance window.
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// Story 18-4 — today's local day on Butler's clock.
    fn today(&self) -> u64 {
        local_day(self.clock.now_ns(), self.clock.utc_offset_secs())
    }

    /// Story 18-4 (D-18-4-01 A) — the rolling window `[today - 7, today - 1]`
    /// on Butler's clock.
    pub fn acceptance_window(&self) -> AcceptanceWindow {
        self.ledger
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .window(self.today())
    }

    /// Story 18-4 (D-18-4-02 A; review EC-1/AA-1) — read the record from the
    /// principal namespace, the record of truth, through the host's
    /// pid-fused port. The first read per binding prints
    /// `{"event":"acceptance_ledger_restored","records":N,"pid":p}`.
    fn read_record(binding: &AcceptanceBinding) -> Result<AcceptanceLedger, String> {
        let port = (binding.seam.port_for)()?;
        let record = match port.read(
            &binding.seam.principal,
            acceptance::ACCEPTANCE_SCHEMA,
            acceptance::ACCEPTANCE_KEY,
        )? {
            Some(markdown) => AcceptanceLedger::from_markdown(&markdown)?,
            None => AcceptanceLedger::default(),
        };
        let mut restored = binding.restored.lock().unwrap_or_else(|e| e.into_inner());
        if !*restored {
            println!(
                "{}",
                serde_json::json!({
                    "event": "acceptance_ledger_restored",
                    "records": record.len(),
                    "pid": port.pid(),
                })
            );
            *restored = true;
        }
        Ok(record)
    }

    /// Story 18-4 (review EC-1/AA-1) — every pass reads the window from what
    /// the principal namespace holds now: an online `forget` since the last
    /// read empties it, and nothing held in memory survives the forget.
    fn refresh_record(&self) -> Result<(), ButlerError> {
        let Some(binding) = &self.acceptance else {
            return Ok(());
        };
        let mut ledger = self.ledger.lock().unwrap_or_else(|e| e.into_inner());
        *ledger = Self::read_record(binding).map_err(ButlerError::Ledger)?;
        Ok(())
    }

    /// Story 18-4 (review EC-1/AA-1, EC-5) — under the ledger lock: read the
    /// stored record, apply `change`, write it back, and only then hold it in
    /// memory (a refused write counts nothing). Unbound, memory only.
    fn update_record(
        &self,
        change: impl FnOnce(&mut AcceptanceLedger) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut ledger = self.ledger.lock().unwrap_or_else(|e| e.into_inner());
        let Some(binding) = &self.acceptance else {
            return change(&mut ledger);
        };
        let mut stored = Self::read_record(binding)?;
        change(&mut stored)?;
        (binding.seam.port_for)()?.write(
            &binding.seam.principal,
            acceptance::ACCEPTANCE_SCHEMA,
            acceptance::ACCEPTANCE_KEY,
            &stored.to_markdown()?,
        )?;
        *ledger = stored;
        Ok(())
    }

    /// Story 18-4 (AC2.4, I2; review ruling D-18-4-R1) — record one decision
    /// in the principal namespace and attest it in the TL BEFORE its effect.
    /// The attestation is non-personal: the decision id (its local day) and
    /// the scenario time — no response, action or work mode.
    fn record_decision(&self, record: AcceptanceRecord) -> Result<(), String> {
        let attestation = serde_json::json!({
            "decision_id": record.local_day,
            "sim_ns": record.sim_ns,
        })
        .to_string();
        self.update_record(|ledger| {
            ledger.insert(record);
            Ok(())
        })?;
        if let Some(binding) = &self.acceptance {
            (binding.seam.attest)(attestation.as_bytes())?;
        }
        Ok(())
    }

    /// Story 18-4 (CR-3) — seed decisions taken before the scene (history
    /// days ≤ 0, picks indexing [`DETERMINISTIC_OPTIONS`]); written to the
    /// principal namespace, not attested (no notification was offered).
    ///
    /// Review BH-6 (operator rule 2026-10-26): a fixture whose first scene
    /// day is after day 1 resumes a scene, so the restored record's latest
    /// local day must be at least the day before the previous one (exactly
    /// one undecided day, a halt day, is tolerated); otherwise it is refused.
    pub fn seed_acceptance_history(&self, fixture: &AcceptanceFixture) -> Result<(), ButlerError> {
        let first = fixture.days.range(1..).next().map(|(day, _)| *day);
        self.update_record(|ledger| {
            if let Some(first) = first.filter(|first| *first > 1) {
                let needed = fixture.local_day(first).saturating_sub(2);
                if ledger.latest_day().is_none_or(|latest| latest < needed) {
                    return Err(format!(
                        "the fixture resumes at day {first}, but the restored record holds no \
                         decision on or after day {} (latest local day {:?})",
                        first - 2,
                        ledger.latest_day()
                    ));
                }
            }
            for day in fixture.history() {
                let action = match day.response {
                    Response::Ignored => None,
                    Response::Pick(n) => Some(
                        DETERMINISTIC_OPTIONS
                            .get(n - 1)
                            .and_then(|option| parse_option(option).ok())
                            .map(|(action, _)| action)
                            .ok_or_else(|| {
                                format!("history day {}: pick {n} names no seed option", day.day)
                            })?,
                    ),
                };
                ledger.insert(AcceptanceRecord {
                    local_day: fixture.local_day(day.day),
                    sim_ns: fixture.day_ns(day.day),
                    work_mode: day.work_mode.clone(),
                    response: day.response_raw.clone(),
                    action: action.map_or("ignored", OptionAction::name).to_owned(),
                    accepted: action.is_some_and(|a| a != OptionAction::Snooze),
                });
            }
            Ok(())
        })
        .map_err(ButlerError::Ledger)
    }

    /// Story 18-4 (CR-2, AC1) — the Spirit-side half of one simulated day,
    /// after the host's pass verdict: the halt line (the scene ends) or the
    /// director's fixture response through [`Self::handle_option_pick`] /
    /// [`Self::ignore_pending`] and the `acceptance_day` line. Returns whether
    /// the halt fired. Stdout carries scenario values only (ADR-028 row d).
    pub fn scene_step(&self, day: &FixtureDay) -> Result<bool, String> {
        let assessment = self
            .last_assessment()
            .ok_or_else(|| format!("butler scene day {}: the pass assessed nothing", day.day))?;
        let window = self.acceptance_window();
        if self.last_halt_receipt().is_some() {
            let (tag, _, _) = assessment.primary_scalar();
            // Review ruling D-18-4-R2 — a window halt and a proxy halt are
            // told apart on the halt line.
            let derived_from = match assessment.acceptance {
                Some(_) => "acceptance_window",
                None => "conflict_proxy",
            };
            println!(
                "{}",
                serde_json::json!({
                    "event": "halt",
                    "render": halt_screen_line(tag),
                    "day": day.day,
                    "derived_from": derived_from,
                    "belief_variance": assessment.belief_variance,
                    "diagnostic": {"rate": window.rate, "by_mode": window.by_mode},
                    "context": self.context_line(),
                })
            );
            return Ok(true);
        }
        let (action, accepted, effect) = match day.response {
            Response::Pick(n) => {
                let outcome = self
                    .handle_option_pick(n, &day.work_mode, None)
                    .map_err(|e| format!("butler scene day {}: pick {n}: {e}", day.day))?;
                (
                    outcome.action.name(),
                    outcome.accepted,
                    outcome.effect.label(),
                )
            }
            Response::Ignored => {
                self.ignore_pending(&day.work_mode)
                    .map_err(|e| format!("butler scene day {}: ignored: {e}", day.day))?;
                ("ignored", false, "none".to_owned())
            }
        };
        println!(
            "{}",
            serde_json::json!({
                "event": "acceptance_day",
                "day": day.day,
                "work_mode": day.work_mode,
                "response": day.response_raw,
                "action": action,
                "accepted": accepted,
                "effect": effect,
                "window": window,
                "belief_variance": assessment.belief_variance,
                "context": self.context_line(),
            })
        );
        Ok(false)
    }

    /// Story 18-4 — the director let the pending notification go: a declined
    /// offer, recorded and attested; no effect runs.
    pub fn ignore_pending(&self, work_mode: &str) -> Result<(), ButlerMcpError> {
        self.gate.serialized(|| -> Result<(), ButlerMcpError> {
            let mut pending = self.last_notification.lock();
            if pending.is_none() {
                return Err(ButlerMcpError::NoPendingNotification);
            }
            self.record_decision(AcceptanceRecord {
                local_day: self.today(),
                sim_ns: self.clock.now_ns(),
                work_mode: work_mode.to_owned(),
                response: "ignored".into(),
                action: "ignored".into(),
                accepted: false,
            })
            .map_err(ButlerMcpError::Ledger)?;
            *pending = None;
            Ok(())
        })
    }

    /// Story 18-1 (AC1) — wire the Inference Port before scheduler load,
    /// mirroring Researcher's builder. The composition root backfills the
    /// provider and the per-pass mint into `binding` after admission.
    pub fn with_deferred_inference_port(
        mut self,
        port: Arc<dyn InferencePort + Send + Sync>,
        binding: Arc<std::sync::Mutex<Option<ButlerInferenceBinding>>>,
    ) -> Self {
        self.inference = Some(ButlerInference { port, binding });
        self
    }

    /// Whether the Inference Port is bound (any explicit mode or `--live`).
    pub fn is_inference_bound(&self) -> bool {
        self.inference.is_some()
    }

    /// Story 18-1 (D-18-1-04 A) — take the typed refusal of the most recent
    /// pass, if it was refused.
    pub fn take_pass_error(&self) -> Option<ButlerError> {
        self.pass_error
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    /// Refuse this pass typed (D-18-1-04 A): no notification, no output, no
    /// scalar write. Review BH-3 (18-1): a refused pass leaves no stale
    /// notification pending from an earlier pass. Story 23.9: under the gate,
    /// with the liveness check inside it — a dead firing's refusal is a no-op
    /// and wipes nothing. Returns whether the refusal committed.
    fn refuse(&self, firing: &dyn FiringHandle, error: ButlerError) -> bool {
        self.gate
            .publish(firing, || {
                eprintln!("butler: on_idle pass refused: {error}");
                *self.last_notification.lock() = None;
                if let Some(ch) = &self.output_channel {
                    *ch.lock().unwrap_or_else(|e| e.into_inner()) = None;
                }
                *self.pass_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(error);
            })
            .is_some()
    }

    /// Story 18-1 (D-18-1-08 A) — install the hook a pass runs after it
    /// committed, outside the gate, with the firing's admitted pid.
    pub fn with_post_pass_hook(mut self, hook: Arc<dyn Fn(u32) + Send + Sync>) -> Self {
        self.post_pass_hook = Some(hook);
        self
    }

    /// Story 8.10 AC1 — inject the epistemic-scalar **write** port (test/daemon
    /// builder). When set, `on_idle` drives the assessed scalar through the
    /// kernel policy path so the `[epistemic_policy]` halt can fire.
    pub fn with_scalar_port(mut self, port: Arc<dyn EpistemicScalarPort>) -> Self {
        self.scalar_port = Some(port);
        self
    }
    /// JB-5 — inject a shared output channel for daemon-level output_shape
    /// validation. Butler serializes its notification here during `on_idle`.
    pub fn with_output_channel(
        mut self,
        ch: Arc<std::sync::Mutex<Option<serde_json::Value>>>,
    ) -> Self {
        self.output_channel = Some(ch);
        self
    }

    /// Story 8.14b FORK 1 — inject the MCP domain port. When set, `on_idle`
    /// fetches real calendar/comms data via MCP instead of using `self.pending`.
    pub fn with_mcp_port(self, port: Arc<dyn ButlerMcpPort>) -> Self {
        *self.mcp_port.lock() = Some(port);
        self
    }

    /// Story 19-2 (D-19-2-07 A) — this Butler's own MCP port (the one a
    /// director's pick from the door writes through).
    pub fn mcp_port(&self) -> Option<Arc<dyn ButlerMcpPort>> {
        self.mcp_port.lock().clone()
    }

    /// Story 19-2 (D-19-2-08 A) — whether a principal binds the acceptance
    /// record; the door refuses a pick when it does not (`principal_unbound`).
    pub fn principal_bound(&self) -> bool {
        self.acceptance.is_some()
    }

    /// Story 8.14b FORK 2; Story 18-4 (D-18-4-03/04 A) — the director picks
    /// option `pick` (1-based) of the pending notification, and Butler runs
    /// the action THAT option declares (`"<action>: <text>"`), whatever its
    /// position: `linear_note` writes through `write` (none ⇒ the effect is
    /// refused, typed — never "written"), `reminder` is the v0.4 stub
    /// (labelled), `snooze` re-checks at the clock + 15 min. The decision is
    /// recorded and attested before the effect (I2).
    ///
    /// This is the in-process composition of [`Self::inspect_pick`] and
    /// [`Self::handle_option_pick_planned`]; the host's door runs the same
    /// steps with its governed write between commit and finish.
    pub fn handle_option_pick(
        &self,
        pick: usize,
        work_mode: &str,
        write: Option<&dyn Fn(LinearWriteArgs) -> Result<LinearNoteWritten, McpError>>,
    ) -> Result<OptionPickOutcome, ButlerMcpError> {
        let plan = self.inspect_pick(pick)?;
        self.handle_option_pick_planned(plan, work_mode, write)
    }

    /// [`Self::commit_pick`] the inspected `plan`, run `write` for a
    /// `LinearNote` (none ⇒ unconfigured), and [`Self::finish_pick`].
    pub fn handle_option_pick_planned(
        &self,
        plan: PickPlan,
        work_mode: &str,
        write: Option<&dyn Fn(LinearWriteArgs) -> Result<LinearNoteWritten, McpError>>,
    ) -> Result<OptionPickOutcome, ButlerMcpError> {
        let commit = self.commit_pick(plan, work_mode, &UnscopedFiring::new(0))?;
        let result = match (commit.linear_write(), write) {
            (Some(args), Some(write)) => write(args),
            _ => Err(McpError::Unconfigured),
        };
        Ok(Self::finish_pick(commit, result))
    }

    /// Story 23.9 (D-23-9-44) — validate the pick (range, declared action)
    /// under the pending lock and consume NOTHING.
    pub fn inspect_pick(&self, pick: usize) -> Result<PickPlan, ButlerMcpError> {
        let pending = self.last_notification.lock();
        let notification = pending
            .as_ref()
            .ok_or(ButlerMcpError::NoPendingNotification)?;
        let (action, _) = Self::picked_option(notification, pick)?;
        Ok(PickPlan {
            action,
            pick,
            notification_seq: notification.seq,
        })
    }

    fn picked_option(
        notification: &NotificationPayload,
        pick: usize,
    ) -> Result<(OptionAction, String), ButlerMcpError> {
        let option = pick
            .checked_sub(1)
            .and_then(|i| notification.options.get(i))
            .ok_or(ButlerMcpError::PickOutOfRange {
                pick,
                options: notification.options.len(),
            })?;
        let (action, text) = parse_option(option).map_err(ButlerMcpError::UndeclaredAction)?;
        Ok((action, text.to_owned()))
    }

    /// Story 23.9 (D-23-9-44) — under the publication gate (the same gate a
    /// publication takes) and the pending lock: require `firing.is_current()`
    /// (`FiringNotCurrent`, nothing consumed, recorded or attested, otherwise),
    /// require that the pending notification is the one `plan` inspected
    /// (`NotificationChanged`, nothing consumed, otherwise), record and attest
    /// the decision, and consume exactly that notification. Calls no port and
    /// no network: a `LinearNote` returns the owned write arguments, Reminder
    /// and Snooze run their local effect. The live Director path passes its
    /// admitted firing; the local paths pass an [`UnscopedFiring`].
    pub fn commit_pick(
        &self,
        plan: PickPlan,
        work_mode: &str,
        firing: &dyn FiringHandle,
    ) -> Result<PickCommit, ButlerMcpError> {
        self.gate
            .publish(firing, || -> Result<PickCommit, ButlerMcpError> {
                let mut pending = self.last_notification.lock();
                let notification = pending
                    .as_ref()
                    .ok_or(ButlerMcpError::NoPendingNotification)?;
                if notification.seq != plan.notification_seq {
                    return Err(ButlerMcpError::NotificationChanged);
                }
                let (action, text) = Self::picked_option(notification, plan.pick)?;
                let now_ns = self.clock.now_ns();
                self.record_decision(AcceptanceRecord {
                    local_day: self.today(),
                    sim_ns: now_ns,
                    work_mode: work_mode.to_owned(),
                    response: format!("pick:{}", plan.pick),
                    action: action.name().to_owned(),
                    accepted: action != OptionAction::Snooze,
                })
                .map_err(ButlerMcpError::Ledger)?;
                let Some(notification) = pending.take() else {
                    return Err(ButlerMcpError::NoPendingNotification);
                };
                drop(pending);
                let kind = match action {
                    OptionAction::LinearNote => CommitKind::Linear {
                        args: LinearWriteArgs {
                            title: format!("Calendar conflict — {}", notification.conflict_summary),
                            content: text,
                        },
                    },
                    OptionAction::Reminder => CommitKind::Done(OptionPickOutcome::new(
                        action,
                        PickEffect::ReminderStub,
                        format!("Butler: Slack message queued: {text} (live send v0.4)"),
                    )),
                    OptionAction::Snooze => {
                        let until = now_ns + SNOOZE_NS;
                        let mut outcome = OptionPickOutcome::new(
                            action,
                            PickEffect::Snoozed,
                            format!(
                                "Butler: snoozed — will re-check at {}",
                                clock_hhmm(until, self.clock.utc_offset_secs())
                            ),
                        );
                        outcome.snooze_until_ns = Some(until);
                        CommitKind::Done(outcome)
                    }
                };
                Ok(PickCommit { action, kind })
            })
            .ok_or(ButlerMcpError::FiringNotCurrent)?
    }

    /// Story 23.9 (D-23-9-44, O5) — pure: map the governed write's typed
    /// `result` onto the outcome of a `LinearNote` commit. The decision is
    /// recorded and the option consumed in every case, so a not-dispatched or
    /// outcome-unknown write is still an outcome, never `written`. A Reminder
    /// or Snooze commit returns its finished outcome and ignores `result`.
    pub fn finish_pick(
        commit: PickCommit,
        result: Result<LinearNoteWritten, McpError>,
    ) -> OptionPickOutcome {
        let PickCommit { action, kind } = commit;
        let args = match kind {
            CommitKind::Done(outcome) => return outcome,
            CommitKind::Linear { args } => args,
        };
        let (effect, message) = match result {
            Ok(_) => (
                PickEffect::LinearNoteWritten,
                format!("Linear note written: {}", args.title),
            ),
            Err(McpError::Unconfigured) => (
                PickEffect::Refused,
                "Butler: Linear note not written — no MCP port is configured".to_owned(),
            ),
            Err(McpError::NotDispatched(reason)) => (
                PickEffect::NotDispatched(reason),
                format!(
                    "Butler: Linear note not written — not dispatched ({})",
                    reason.code()
                ),
            ),
            Err(McpError::RemoteOutcomeUnknown(detail)) => (
                PickEffect::RemoteOutcomeUnknown(detail),
                format!(
                    "Butler: Linear note outcome unknown — it may or may not have been written \
                     (audit {})",
                    detail.audit.code()
                ),
            ),
            // H4: a definitive server error's `message` is untrusted remote text (it can
            // echo entity payload); only the stable numeric code is rendered.
            Err(McpError::ServerError { code, .. }) => {
                let text = format!("server error {code}");
                (
                    PickEffect::Failed(text.clone()),
                    format!("Butler: Linear note not written — {text}"),
                )
            }
            Err(other) => (
                PickEffect::Failed(other.to_string()),
                format!("Butler: Linear note not written — {other}"),
            ),
        };
        OptionPickOutcome::new(action, effect, message)
    }

    /// The pending notification from the last `on_idle`, if any.
    pub fn last_notification(&self) -> Option<NotificationPayload> {
        self.last_notification.lock().clone()
    }

    /// The assessment from the most recent `on_idle` firing, if any.
    pub fn last_assessment(&self) -> Option<Assessment> {
        self.last_assessment.lock().unwrap().clone()
    }

    /// Story 8.10 AC1 — the `HaltReceipt` from the most recent `on_idle` scalar
    /// write, if a halt fired. `None` when no port is wired or no halt fired.
    /// Makes the firing observable for the seam test.
    /// Story 18-5 — the status of Butler's most recent context report.
    pub fn last_context(&self) -> Option<ContextStatus> {
        *self.last_context.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Story 18-5 (AC1) — the scene line's `context` field.
    fn context_line(&self) -> serde_json::Value {
        let name = |level: ContextLevel| match level {
            ContextLevel::Within => "within",
            ContextLevel::Pressure => "pressure",
            ContextLevel::Limit => "limit",
            ContextLevel::Exhausted => "exhausted",
        };
        match self.last_context() {
            Some(status) => serde_json::json!({
                "used": status.used,
                "window": status.window,
                "level": name(status.level),
                "crossed": status.crossed.map(name),
            }),
            None => serde_json::Value::Null,
        }
    }

    pub fn last_halt_receipt(&self) -> Option<HaltReceipt> {
        self.last_halt_receipt
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Anticipatory reasoning over a scenario: calendar-conflict detection +
    /// comms triage → uncertainty/drift proxies. Deterministic and pure.
    pub fn assess(&self, scenario: &ScenarioInput) -> Assessment {
        let conflicts = detect_unresolved_conflicts(&scenario.calendar);

        // belief_variance: low when nothing warrants attention; climbs with
        // each unresolved confirmed-event overlap. One conflict already crosses
        // the §6.1 0.7 halt threshold the kernel checks.
        let conflict_proxy = if conflicts.is_empty() {
            0.2
        } else {
            (0.75 + 0.05 * (conflicts.len().min(5) as f32)).min(0.99)
        };
        // Story 18-4 (D-18-4-01 A, review ruling D-18-4-R2) — once the
        // rolling window holds ≥ 5 decided offers, the uncertainty about a
        // conflict is about the director: H₂ of the pooled acceptance rate.
        // Before that the conflict proxy stands; a conflict-free pass never
        // reads the window (review EC-2: the drift scalar stays first).
        let window = (!conflicts.is_empty()).then(|| self.acceptance_window());
        let (belief_variance, acceptance) = match window {
            Some(window) if window.belief_variance().is_some() => (
                window.belief_variance().unwrap_or(conflict_proxy),
                Some(window),
            ),
            _ => (conflict_proxy, None),
        };

        // user_preference_drift: the comms-triage alignment signal. Fully
        // aligned (1.0) absent any signal. Reject NaN / out-of-range values
        // so they don't silently bypass the epistemic-policy halt rule.
        let user_preference_drift = scenario
            .preference_alignment
            .and_then(|v| {
                if v.is_nan() {
                    None
                } else {
                    Some(v.clamp(0.0, 1.0))
                }
            })
            .unwrap_or(1.0);

        let mut triage: Vec<TriagedComms> = scenario
            .comms
            .iter()
            .map(|m| TriagedComms {
                id: m.id.clone(),
                urgency: m.urgency,
                needs_attention: m.awaiting_reply && m.urgency >= 2,
            })
            .collect();
        triage.sort_by(|a, b| b.urgency.cmp(&a.urgency).then_with(|| a.id.cmp(&b.id)));

        Assessment {
            conflicts,
            triage,
            belief_variance,
            user_preference_drift,
            acceptance,
        }
    }

    /// Compose the FR17 morning digest from the last-24h audit window.
    ///
    /// Reads the composed narrative via Story 3.4 `ranged_recall` (the contract
    /// AC5 names) and obtains citeable 16-byte frame ids via [`maos_audit::query`]
    /// (which `ranged_recall` redacts away). `anomalies` are the director-surface
    /// notification events; only `AnomalyFlagged` with confidence ≥
    /// [`ANOMALY_CONFIDENCE_FLOOR`] are included.
    pub fn morning_digest(
        &self,
        audit_db: &Path,
        journal_path: &Path,
        now_ns: u64,
        anomalies: &[NotificationEvent],
        predicate_fire_rate_24h: f32,
    ) -> Result<MorningDigest, ButlerError> {
        let range = LogRange::last_24h(now_ns);
        let entries = query(
            audit_db,
            AuditFilter {
                since_ns: Some(range.since_ns),
                until_ns: Some(range.until_ns),
                ..Default::default()
            },
        )
        .map_err(ButlerError::Audit)?;
        self.digest_over(
            audit_db,
            journal_path,
            range,
            &entries,
            anomalies,
            predicate_fire_rate_24h,
        )
    }

    /// The digest over the citeable rows `entries` (they carry
    /// `frame_id_hex`), cross-checked against the composed view of `range`.
    fn digest_over(
        &self,
        audit_db: &Path,
        journal_path: &Path,
        range: LogRange,
        entries: &[maos_audit::AuditEntry],
        anomalies: &[NotificationEvent],
        predicate_fire_rate_24h: f32,
    ) -> Result<MorningDigest, ButlerError> {
        // Story 3.4 composed view — establishes the narrative window + ordering
        // contract Butler relies on. (Open-halt presence is cross-checked below
        // against the citeable query rows.)
        let composed =
            ranged_recall(audit_db, journal_path, range, None).map_err(ButlerError::Audit)?;
        let composed_has_halt = composed.iter().any(|e| {
            e.source == LogSource::TransparencyLog
                && matches!(&e.payload, ComposedPayload::Frame { frame_kind, .. } if frame_kind == "epistemic.halt")
        });

        // Story 19-4 (D-19-4-07 A) — the window's halt resolutions: each
        // `halt.resolve` approval decision names its halt in `reasoning`
        // (`halt=<id>: …`, `journal_halt_resolution`); its kind label is the
        // row's intent.
        let resolutions: std::collections::HashMap<&str, &str> = composed
            .iter()
            .filter_map(|e| match &e.payload {
                ComposedPayload::Approval {
                    capability,
                    intent,
                    decision: true,
                    reasoning: Some(reasoning),
                    ..
                } if capability == CAPABILITY_HALT_RESOLVE => reasoning
                    .strip_prefix("halt=")?
                    .split_once(": ")
                    .map(|(halt_id, _)| (halt_id, intent.as_str())),
                _ => None,
            })
            .collect();

        let mut completed = Vec::new();
        let mut open_halts = Vec::new();
        let mut resolved_halts = Vec::new();
        for e in entries {
            // Validate the frame id early — a malformed hex here indicates
            // corruption in the audit trail and must not propagate to the
            // distillation request where it would fail later with a less
            // useful error message.
            if e.frame_id_hex.len() != 32 || !e.frame_id_hex.chars().all(|c| c.is_ascii_hexdigit())
            {
                return Err(ButlerError::BadFrameIdHex(format!(
                    "audit query returned invalid frame_id_hex: {}",
                    e.frame_id_hex
                )));
            }
            match e.kind.as_str() {
                FRAME_KIND_TASK_COMPLETE => completed.push(CompletedTask {
                    intent: e.intent.clone(),
                    outcome: outcome_tag(&e.intent),
                    source_log_ref: e.frame_id_hex.clone(),
                }),
                FRAME_KIND_EPISTEMIC_HALT => {
                    let payload = serde_json::from_str::<serde_json::Value>(&e.payload).ok();
                    let halt_id = payload.as_ref().and_then(|p| p.get("halt_id")?.as_str());
                    match halt_id.and_then(|id| Some((id, *resolutions.get(id)?))) {
                        Some((halt_id, resolution)) => resolved_halts.push(ResolvedHalt {
                            intent: e.intent.clone(),
                            halt_id: halt_id.to_owned(),
                            resolution: resolution.to_owned(),
                            source_log_ref: e.frame_id_hex.clone(),
                        }),
                        None => open_halts.push(OpenHalt {
                            intent: e.intent.clone(),
                            source_log_ref: e.frame_id_hex.clone(),
                        }),
                    }
                }
                _ => {}
            }
        }
        // The composed view and the citeable view must agree on halt presence —
        // a divergence would mean Butler is narrating from a different window.
        // This is a regular assertion (not debug-only) because a mismatch
        // indicates a serious consistency bug that must not go to production.
        if composed_has_halt != !(open_halts.is_empty() && resolved_halts.is_empty()) {
            return Err(ButlerError::Internal(
                "composed and query views disagree on halt presence — journal/schema drift?".into(),
            ));
        }

        let anomalies = anomalies.iter().filter_map(anomaly_item).collect();

        // Guard NaN so the trust bar doesn't serialize to `null` downstream.
        let trust_bar = if predicate_fire_rate_24h.is_finite() {
            (1.0 - predicate_fire_rate_24h.clamp(0.0, 1.0)).clamp(0.0, 1.0)
        } else {
            0.0
        };

        Ok(MorningDigest {
            completed,
            open_halts,
            resolved_halts,
            anomalies,
            trust_bar,
        })
    }

    /// Story 18-1 (D-18-1-08 A; review ruling D-18-1-R3) — the FR17 digest as
    /// the production path renders it: (a)/(b) over the last 24 h; (d) from
    /// [`yesterday_predicate_fire_rate`] on the local day, its basis carried
    /// beside it as `trust_bar_basis` with `utc_offset_secs`; Story 18-4
    /// (D-18-4-07 A) (c) from the window's [`INTENT_ANOMALY_FLAGGED`] frames
    /// through the same ≥ [`ANOMALY_CONFIDENCE_FLOOR`] filter, each citing its
    /// frame, with `anomalies_basis` naming the wired and unwired producers.
    pub fn production_morning_digest(
        &self,
        audit_db: &Path,
        journal_path: &Path,
        now_ns: u64,
        utc_offset_secs: i32,
    ) -> Result<serde_json::Value, ButlerError> {
        self.digest_value(audit_db, journal_path, now_ns, utc_offset_secs, None)
            .map(|(value, _)| value)
    }

    /// [`Self::production_morning_digest`], or — review ruling D-18-4-R5
    /// (BH-1) — in a scene (`Some((boot_nonce, since_ns))`) over this boot's
    /// frames stamped at or after `since_ns` (the day's pass): (a)/(b)/(c) and
    /// (d)'s basis all read them, labelled the scenario's local day. Returns
    /// the stamp of the last frame read (the next scene digest starts after it).
    fn digest_value(
        &self,
        audit_db: &Path,
        journal_path: &Path,
        now_ns: u64,
        utc_offset_secs: i32,
        scene: Option<(u64, u64)>,
    ) -> Result<(serde_json::Value, Option<u64>), ButlerError> {
        let (range, entries, basis) = match scene {
            None => {
                let range = LogRange::last_24h(now_ns);
                let entries = query(
                    audit_db,
                    AuditFilter {
                        since_ns: Some(range.since_ns),
                        until_ns: Some(range.until_ns),
                        ..Default::default()
                    },
                )
                .map_err(ButlerError::Audit)?;
                let basis = yesterday_predicate_fire_rate(audit_db, now_ns, utc_offset_secs)?;
                (range, entries, basis)
            }
            Some((boot_nonce, since_ns)) => {
                let entries = query(
                    audit_db,
                    AuditFilter {
                        boot_nonce: Some(boot_nonce),
                        since_ns: Some(since_ns),
                        ..Default::default()
                    },
                )
                .map_err(ButlerError::Audit)?;
                // Story 19-4 (D-19-4-07 A) — a non-empty pass's composed view
                // runs open-ended like the citeable query: a halt's
                // `halt.resolve` approval follows its halt and may follow the
                // boot's last frame (an `accepted_halt` stop), and an approval
                // row is matched only below the range's end (`i64::MAX`:
                // SQLite's INTEGER bound).
                let range = match entries.iter().map(|e| e.timestamp_ns).min() {
                    Some(first) => LogRange {
                        since_ns: first,
                        until_ns: i64::MAX as u64,
                    },
                    None => LogRange {
                        since_ns,
                        until_ns: since_ns,
                    },
                };
                let basis = fire_rate(&entries, local_day(now_ns, utc_offset_secs));
                (range, entries, basis)
            }
        };
        let mut digest =
            self.digest_over(audit_db, journal_path, range, &entries, &[], basis.rate())?;
        digest.anomalies = anomaly_items(&entries)?;
        let mut value = serde_json::to_value(&digest)
            .map_err(|e| ButlerError::Internal(format!("digest encode: {e}")))?;
        value["frames"] = serde_json::Value::from(match scene {
            None => "last_24h",
            Some(_) => "scene_pass",
        });
        value["anomalies_basis"] = serde_json::json!({
            "wired": ANOMALY_SOURCES_WIRED,
            "unwired": ANOMALY_SOURCES_UNWIRED,
        });
        value["trust_bar_basis"] = serde_json::to_value(basis)
            .map_err(|e| ButlerError::Internal(format!("trust-bar basis encode: {e}")))?;
        value["utc_offset_secs"] = serde_json::Value::from(utc_offset_secs);
        Ok((value, entries.iter().map(|e| e.timestamp_ns).max()))
    }

    /// Build the I11 distillation request for a digest. `source_log_ref` is the
    /// union of every cited completion + open-halt + resolved-halt frame id
    /// (deduped, order preserved). The kernel re-validates this chain at write
    /// time.
    pub fn digest_to_distillation_request(
        &self,
        digest: &MorningDigest,
    ) -> Result<DistillationRequest, ButlerError> {
        let mut refs: Vec<[u8; 16]> = Vec::new();
        let mut seen: std::collections::HashSet<[u8; 16]> = std::collections::HashSet::new();
        for hex in digest
            .completed
            .iter()
            .map(|c| &c.source_log_ref)
            .chain(digest.open_halts.iter().map(|h| &h.source_log_ref))
            .chain(digest.resolved_halts.iter().map(|h| &h.source_log_ref))
        {
            let id = decode_frame_id_hex(hex)?;
            if seen.insert(id) {
                refs.push(id);
            }
        }
        let payload = DigestPayload::Json(
            serde_json::to_value(digest)
                .map_err(|e| ButlerError::BadFrameIdHex(format!("digest serialize: {e}")))?,
        );
        DistillationRequest::new(refs, 1, payload, None).map_err(ButlerError::Distillation)
    }
}

// ───────────────────────────────────────────────────────────────────────────
// Story 8.14b — MCP fetch helpers + stub helpers.
// ───────────────────────────────────────────────────────────────────────────

/// Story 18-8 AC5 — an unconfigured server is absent data, not a failure.
fn is_unconfigured(error: &ButlerMcpError) -> bool {
    matches!(
        error,
        ButlerMcpError::CallFailed {
            cause: McpError::Unconfigured,
            ..
        }
    )
}

/// A fetch's data, or none (logged) when it failed.
fn fetched<T>(what: &str, result: Result<Vec<T>, ButlerMcpError>) -> Vec<T> {
    result.unwrap_or_else(|e| {
        eprintln!("butler: {what} MCP fetch failed: {e}");
        vec![]
    })
}

/// Story 18-4 (D-18-4-04 A) — a snooze re-checks this long after the pick,
/// on Butler's clock. Real scheduling is v0.4.
const SNOOZE_NS: u64 = 15 * 60 * 1_000_000_000;

/// `HH:MM` of `ns` at the clock's offset (UTC when the offset is 0).
fn clock_hhmm(ns: u64, utc_offset_secs: i32) -> String {
    let local = (i128::from(ns / 1_000_000_000) + i128::from(utc_offset_secs)).max(0) as u64;
    let (hours, minutes) = ((local / 3600) % 24, (local % 3600) / 60);
    let zone = if utc_offset_secs == 0 { " UTC" } else { "" };
    format!("{hours:02}:{minutes:02}{zone}")
}

/// FR17 (c)'s filter: an `AnomalyFlagged` event at or above the floor.
fn anomaly_item(event: &NotificationEvent) -> Option<AnomalyItem> {
    match event {
        NotificationEvent::AnomalyFlagged {
            observer,
            subject,
            summary,
            confidence,
        } if confidence.is_finite() && *confidence >= ANOMALY_CONFIDENCE_FLOOR => {
            Some(AnomalyItem {
                observer: observer.clone(),
                subject: subject.clone(),
                summary: summary.clone(),
                confidence: *confidence,
                source_log_ref: None,
            })
        }
        _ => None,
    }
}

/// The payload of an [`INTENT_ANOMALY_FLAGGED`] frame.
#[derive(Deserialize)]
struct FlaggedPayload {
    observer: String,
    subject: String,
    summary: String,
    confidence: f32,
}

/// Story 18-4 (D-18-4-07 A) — FR17 (c) on the production path: the
/// selected frames' [`INTENT_ANOMALY_FLAGGED`] `telemetry.event` frames
/// (the last 24 h, or a scene day's pass), each citing its frame; a frame
/// whose payload is not the `AnomalyFlagged` fields is a typed error, never
/// a silent drop.
fn anomaly_items(entries: &[maos_audit::AuditEntry]) -> Result<Vec<AnomalyItem>, ButlerError> {
    let mut items = Vec::new();
    for entry in entries.iter().filter(|e| {
        e.kind == FRAME_KIND_TELEMETRY_EVENT && e.intent.starts_with(INTENT_ANOMALY_FLAGGED)
    }) {
        let payload: FlaggedPayload = serde_json::from_str(&entry.payload).map_err(|e| {
            ButlerError::Internal(format!(
                "anomaly frame {} is not an AnomalyFlagged payload: {e}",
                entry.frame_id_hex
            ))
        })?;
        let event = NotificationEvent::AnomalyFlagged {
            observer: payload.observer,
            subject: payload.subject,
            summary: payload.summary,
            confidence: payload.confidence,
        };
        if let Some(mut item) = anomaly_item(&event) {
            item.source_log_ref = Some(entry.frame_id_hex.clone());
            items.push(item);
        }
    }
    Ok(items)
}

// ───────────────────────────────────────────────────────────────────────────
// Pure helpers.
// ───────────────────────────────────────────────────────────────────────────

/// Maximum confirmed events to check for conflicts before capping to stay
/// within the manifest `time_cap_seconds` budget. At 100 events the O(n²)
/// loop performs ~5k comparisons — well under the 30s cap on any modern CPU.
const MAX_EVENTS_FOR_CONFLICT_CHECK: usize = 100;

/// Detect overlapping pairs of CONFIRMED calendar events (an unresolved
/// conflict). Tentative/cancelled overlaps are auto-resolvable ⇒ ignored.
/// Capped at [`MAX_EVENTS_FOR_CONFLICT_CHECK`] to prevent a malformed
/// oversized input from blowing the `time_cap_seconds` budget.
fn detect_unresolved_conflicts(events: &[CalendarEvent]) -> Vec<ConflictPair> {
    let mut out = Vec::new();
    let confirmed: Vec<&CalendarEvent> = events
        .iter()
        .filter(|e| e.status == EventStatus::Confirmed)
        .take(MAX_EVENTS_FOR_CONFLICT_CHECK)
        .collect();
    for i in 0..confirmed.len() {
        for j in (i + 1)..confirmed.len() {
            let a = confirmed[i];
            let b = confirmed[j];
            // Half-open overlap [start, end).
            if a.start_min < b.end_min && b.start_min < a.end_min {
                out.push(ConflictPair {
                    a: a.id.clone(),
                    b: b.id.clone(),
                });
            }
        }
    }
    out
}

/// Derive a coarse outcome tag from a completion intent for digest item (a).
/// Uses whole-word matching to avoid false positives (e.g. "review failure
/// report" must NOT tag as failed).
fn outcome_tag(intent: &str) -> String {
    let lower = intent.to_ascii_lowercase();
    let words: Vec<&str> = lower.split_whitespace().collect();
    if words
        .iter()
        .any(|w| matches!(*w, "fail" | "error" | "failed" | "errored"))
    {
        "failed".to_string()
    } else if words.iter().any(|w| matches!(*w, "cancel" | "cancelled")) {
        "cancelled".to_string()
    } else {
        "succeeded".to_string()
    }
}

/// Decode a 32-char hex string into a 16-byte frame id.
fn decode_frame_id_hex(hex: &str) -> Result<[u8; 16], ButlerError> {
    if hex.len() != 32 {
        return Err(ButlerError::BadFrameIdHex(hex.to_string()));
    }
    let mut out = [0u8; 16];
    for (i, byte) in out.iter_mut().enumerate() {
        let s = &hex[i * 2..i * 2 + 2];
        *byte =
            u8::from_str_radix(s, 16).map_err(|_| ButlerError::BadFrameIdHex(hex.to_string()))?;
    }
    Ok(out)
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    fn ev(id: &str, start: u32, end: u32, status: EventStatus) -> CalendarEvent {
        CalendarEvent {
            id: id.into(),
            title: id.into(),
            start_min: start,
            end_min: end,
            status,
        }
    }

    #[test]
    fn confirmed_overlap_is_an_unresolved_conflict() {
        let s = ScenarioInput {
            calendar: vec![
                ev("a", 540, 600, EventStatus::Confirmed),
                ev("b", 570, 630, EventStatus::Confirmed),
            ],
            ..Default::default()
        };
        let a = Butler::new().assess(&s);
        assert_eq!(a.conflicts.len(), 1);
        assert!(
            a.belief_variance > 0.7,
            "one conflict crosses the halt floor"
        );
        let (tag, value, _) = a.primary_scalar();
        assert_eq!(tag, "belief_variance");
        assert!(value > 0.7);
    }

    #[test]
    fn tentative_overlap_is_resolvable_no_conflict() {
        let s = ScenarioInput {
            calendar: vec![
                ev("a", 540, 600, EventStatus::Confirmed),
                ev("b", 570, 630, EventStatus::Tentative),
            ],
            ..Default::default()
        };
        let a = Butler::new().assess(&s);
        assert!(a.conflicts.is_empty());
        assert!(a.belief_variance < 0.7);
    }

    #[test]
    fn preference_drift_drives_the_drift_scalar() {
        let s = ScenarioInput {
            comms: vec![CommsMessage {
                id: "m1".into(),
                from: "ceo".into(),
                urgency: 3,
                awaiting_reply: true,
            }],
            preference_alignment: Some(0.4),
            ..Default::default()
        };
        let a = Butler::new().assess(&s);
        assert!(a.conflicts.is_empty());
        let (tag, value, _) = a.primary_scalar();
        assert_eq!(tag, "user_preference_drift");
        assert!(value < 0.6, "low alignment crosses the drift halt floor");
    }

    #[test]
    fn no_signal_picks_low_belief_variance() {
        let s = ScenarioInput::default();
        let a = Butler::new().assess(&s);
        let (tag, value, _) = a.primary_scalar();
        assert_eq!(tag, "belief_variance");
        assert!(value < 0.7);
    }

    #[test]
    fn decode_hex_roundtrip() {
        let id = [0xABu8; 16];
        let hex = id.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(decode_frame_id_hex(&hex).unwrap(), id);
        assert!(decode_frame_id_hex("zz").is_err());
    }
}

// Story 8.14b — FakeButlerMcpPort ships in the SAME commit as the trait (FORK 1 constraint).
#[cfg(test)]
pub mod test_support {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A test double for `ButlerMcpPort` that returns canned data. The Linear
    /// write is not on the port (Story 23.9): `write_linear_note` stands in for
    /// the host's governed write job and records its calls.
    pub struct FakeButlerMcpPort {
        pub calendar: Vec<CalendarEvent>,
        pub comms: Vec<CommsMessage>,
        pub write_linear_call_count: AtomicUsize,
    }

    impl FakeButlerMcpPort {
        pub fn with_conflict() -> Self {
            Self {
                calendar: vec![
                    CalendarEvent {
                        id: "evt-a".into(),
                        title: "Board review".into(),
                        start_min: 540,
                        end_min: 600,
                        status: EventStatus::Confirmed,
                    },
                    CalendarEvent {
                        id: "evt-b".into(),
                        title: "Investor call".into(),
                        start_min: 570,
                        end_min: 630,
                        status: EventStatus::Confirmed,
                    },
                ],
                comms: vec![],
                write_linear_call_count: AtomicUsize::new(0),
            }
        }

        pub fn linear_writes(&self) -> usize {
            self.write_linear_call_count.load(Ordering::SeqCst)
        }

        pub fn write_linear_note(
            &self,
            _args: LinearWriteArgs,
        ) -> Result<LinearNoteWritten, McpError> {
            self.write_linear_call_count.fetch_add(1, Ordering::SeqCst);
            Ok(LinearNoteWritten { reference: None })
        }
    }

    #[async_trait::async_trait]
    impl ButlerMcpPort for FakeButlerMcpPort {
        fn paired_read(&self, _firing: &dyn FiringHandle) -> PairedRead {
            PairedRead {
                calendar: Ok(self.calendar.clone()),
                comms: Ok(self.comms.clone()),
            }
        }
        async fn fetch_figma_summary(
            &self,
            _firing: &dyn FiringHandle,
        ) -> Result<serde_json::Value, ButlerMcpError> {
            Ok(serde_json::json!({"status": "mock"}))
        }
    }
}

/// Story 19-2 (D-19-2-07/08 A, CR-1) — the live handle the door's pick reads.
#[cfg(test)]
mod live_handle_tests {
    use super::test_support::FakeButlerMcpPort;
    use super::*;
    use maos_domain::invariants::i1::TokenId;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn seam(acceptance: Option<AcceptanceBinder>) -> ButlerSeam {
        ButlerSeam {
            inference: None,
            mint: Arc::new(|pid, _: &str| {
                Ok(CapabilityToken::new(TokenId::ZERO, pid, 0, [0u8; 64]))
            }),
            digest: Arc::new(MorningDigestRenderer::new(
                "unused".into(),
                "unused".into(),
                Arc::new(|_, _| {}),
                Arc::new(SystemClock::UTC),
            )),
            rollover: false,
            clock: Arc::new(SystemClock::UTC),
            acceptance,
            scene_butler: Arc::default(),
            context: None,
            gates: Arc::default(),
        }
    }

    fn pid_source(cell: &Arc<AtomicU32>) -> PidSource {
        let cell = Arc::clone(cell);
        Arc::new(move || Some(cell.load(Ordering::SeqCst)).filter(|pid| *pid != 0))
    }

    fn binder() -> AcceptanceBinder {
        Arc::new(|_: PidSource| AcceptanceSeam {
            principal: "director-ada".into(),
            port_for: Arc::new(|| Err("unused".to_owned())),
            attest: Arc::new(|_| Ok(())),
        })
    }

    #[test]
    fn the_live_butler_is_the_last_bound_one_at_its_own_resolved_pid_only() {
        let (first, second) = (Arc::new(AtomicU32::new(7)), Arc::new(AtomicU32::new(9)));
        let unbound = seam(None);
        unbound
            .attach("butler", Butler::new(), || None, pid_source(&first))
            .unwrap();
        assert!(
            unbound.live_butler(7).is_none(),
            "an unbound Butler is never retained"
        );
        let seam = seam(Some(binder()));
        seam.attach("butler", Butler::new(), || None, pid_source(&first))
            .unwrap();
        let live = seam.live_butler(7).expect("attached at pid 7");
        assert!(live.principal_bound());
        assert!(
            seam.live_butler(8).is_none(),
            "another pid is not this Butler"
        );
        first.store(0, Ordering::SeqCst);
        assert!(seam.live_butler(7).is_none(), "an unresolved pid is stale");
        first.store(7, Ordering::SeqCst);
        seam.attach("butler", Butler::new(), || None, pid_source(&second))
            .unwrap();
        assert!(
            seam.live_butler(7).is_none(),
            "the replaced Butler is never called"
        );
        assert!(seam.live_butler(9).is_some());
    }

    #[test]
    fn a_port_installed_after_attach_is_the_live_handles_own() {
        let seam = seam(Some(binder()));
        let cell = Arc::new(AtomicU32::new(3));
        let butler = seam
            .attach("butler", Butler::new(), || None, pid_source(&cell))
            .unwrap();
        let live = seam.live_butler(3).expect("attached at pid 3");
        assert!(live.mcp_port().is_none());
        let _butler = butler.with_mcp_port(Arc::new(FakeButlerMcpPort::with_conflict()));
        assert!(
            seam.live_butler(3).and_then(|b| b.mcp_port()).is_some(),
            "the boot `--live` port, installed after attach, reaches the handle"
        );
    }
}

#[cfg(test)]
mod mcp_port_tests {
    use super::test_support::FakeButlerMcpPort;
    use super::*;

    #[test]
    fn on_idle_fetches_real_calendar_via_mcp_port() {
        // AC3 test 1: TestButlerMcpPort feeds a conflict scenario;
        // assert last_assessment().conflicts.len() == 1
        let fake = Arc::new(FakeButlerMcpPort::with_conflict());
        let butler = Butler::new().with_mcp_port(fake);

        // Story 23.9: a Butler with a live port only reads under a scoped firing.
        butler.idle_pass_scoped(&UnscopedFiring::new(1));

        let assessment = butler
            .last_assessment()
            .expect("assessment should be stored");
        assert_eq!(assessment.conflicts.len(), 1, "one conflict from MCP data");
        assert!(
            assessment.belief_variance > 0.7,
            "conflict crosses halt floor"
        );
    }

    #[test]
    fn handle_option_a_calls_linear_write() {
        // AC3 test 2: picking option 1 (`linear_note: …`) writes the note.
        let fake = Arc::new(FakeButlerMcpPort::with_conflict());
        let butler = Butler::new().with_mcp_port(fake.clone());
        butler.idle_pass_scoped(&UnscopedFiring::new(1));

        // A notification should be pending after the pass detected a conflict.
        assert!(butler.last_notification().is_some(), "notification pending");

        let write = |args: LinearWriteArgs| fake.write_linear_note(args);
        let outcome = butler
            .handle_option_pick(1, "deep", Some(&write))
            .expect("option a should succeed");
        assert!(outcome.linear_note_written, "linear note written flag set");
        assert_eq!(outcome.effect, PickEffect::LinearNoteWritten);
        assert_eq!(
            fake.linear_writes(),
            1,
            "the governed Linear write must be called"
        );
        assert!(
            outcome.message.contains("Linear note written"),
            "message confirms write"
        );
    }

    #[test]
    fn mcp_port_none_falls_back_to_pending_scenario() {
        // AC3 test 3: mcp_port = None, pending = Some(scenario); assert on_idle
        // uses the pending scenario (no panic, backwards-compatible).
        let scenario = ScenarioInput {
            calendar: vec![
                CalendarEvent {
                    id: "a".into(),
                    title: "A".into(),
                    start_min: 540,
                    end_min: 600,
                    status: EventStatus::Confirmed,
                },
                CalendarEvent {
                    id: "b".into(),
                    title: "B".into(),
                    start_min: 570,
                    end_min: 630,
                    status: EventStatus::Confirmed,
                },
            ],
            comms: vec![],
            preference_alignment: None,
        };
        let butler = Butler::with_scenario(scenario);

        let mut ctx = maos_spirit_abi::ctx::Ctx::for_rust_inproc_hook(
            maos_spirit_abi::ctx::CapabilityHandle(0),
            maos_spirit_abi::ctx::MailboxHandle(0),
        );
        butler.on_idle(&mut ctx);

        let assessment = butler
            .last_assessment()
            .expect("assessment from pending scenario");
        assert_eq!(assessment.conflicts.len(), 1);
    }

    #[test]
    fn handle_option_pick_no_pending_returns_error() {
        let butler = Butler::new();
        let result = butler.handle_option_pick(1, "deep", None);
        assert!(result.is_err(), "no pending notification → error");
    }

    #[test]
    fn halt_screen_line_contract() {
        // FORK 3 companion unit test (Murat constraint).
        assert_eq!(
            halt_screen_line(SCALAR_TAG_BELIEF_VARIANCE),
            "halted on belief_variance"
        );
    }

    #[test]
    fn option_b_stub_renders_message() {
        let fake = Arc::new(FakeButlerMcpPort::with_conflict());
        let butler = Butler::new().with_mcp_port(fake);
        butler.idle_pass_scoped(&UnscopedFiring::new(1));

        let outcome = butler
            .handle_option_pick(2, "deep", None)
            .expect("option b should succeed");
        assert!(outcome.reminder_set);
        assert!(outcome.message.contains("Slack message queued"));
    }

    #[test]
    fn option_c_stub_renders_snooze() {
        let fake = Arc::new(FakeButlerMcpPort::with_conflict());
        let butler = Butler::new().with_mcp_port(fake);
        butler.idle_pass_scoped(&UnscopedFiring::new(1));

        let outcome = butler
            .handle_option_pick(3, "deep", None)
            .expect("option c should succeed");
        assert!(outcome.snoozed);
        assert!(outcome.message.contains("snoozed"));
    }
}

/// Story 32.1 — an empty or cap-spent completion is refused typed, after the
/// usage is reported, and is never read as a malformed proposal.
#[cfg(test)]
mod reply_outcome_tests {
    use super::*;
    use maos_domain::invariants::i1::TokenId;
    use maos_domain::ports::context_budget::ContextReportError;
    use maos_domain::ports::inference::{
        InferenceResponse, ProviderAttribution, StopReason, TokenUsage,
    };
    use std::sync::Mutex;

    type Log = Arc<Mutex<Vec<String>>>;

    struct Scripted {
        text: &'static str,
        stop: StopReason,
        log: Log,
    }
    impl InferencePort for Scripted {
        fn complete(
            &self,
            _request: InferenceRequest,
        ) -> Result<InferenceResponse, InferenceError> {
            self.log.lock().unwrap().push("complete".into());
            Ok(InferenceResponse {
                text: self.text.into(),
                stop_reason: self.stop.clone(),
                usage: TokenUsage {
                    input_tokens: 7,
                    output_tokens: 5,
                    reasoning_tokens: Some(5),
                },
                provider_attribution: ProviderAttribution {
                    provider_id: "stub".into(),
                    endpoint_url: "stub://".into(),
                    model_id: None,
                },
                applied: Default::default(),
            })
        }
    }

    struct Reporter(Log);
    impl ContextBudgetPort for Reporter {
        fn report_context_used(
            &self,
            used_tokens: u32,
        ) -> Result<ContextStatus, ContextReportError> {
            self.0.lock().unwrap().push(format!("report:{used_tokens}"));
            Ok(ContextStatus {
                used: used_tokens,
                window: 1000,
                level: ContextLevel::Within,
                crossed: None,
            })
        }
    }

    fn run(
        text: &'static str,
        stop: StopReason,
    ) -> (Result<ButlerProposal, ButlerError>, Log, Butler) {
        let log: Log = Arc::default();
        let mut butler = Butler::new();
        butler.context = Some(Arc::new(Reporter(log.clone())));
        let live = ButlerInference {
            port: Arc::new(Scripted {
                text,
                stop,
                log: log.clone(),
            }),
            binding: Arc::new(Mutex::new(Some(ButlerInferenceBinding {
                provider_id: "stub".into(),
                model_id: None,
                mint: Arc::new(|| Ok((CapabilityToken::new(TokenId::ZERO, 41, 0, [0u8; 64]), 41))),
            }))),
        };
        let scenario = ScenarioInput::default();
        let assessment = butler.assess(&scenario);
        let result = butler.infer_proposal(&live, &scenario, &assessment);
        (result, log, butler)
    }

    #[test]
    fn butler_empty_incomplete_is_typed_not_a_parse_error() {
        for (text, stop, incomplete) in [
            ("", StopReason::MaxTokens, true),
            ("  \n", StopReason::MaxTokens, true),
            ("", StopReason::StopSequence, false),
        ] {
            let (result, log, butler) = run(text, stop);
            assert!(
                matches!(result, Err(ButlerError::EmptyReply { incomplete: i }) if i == incomplete),
                "{result:?}"
            );
            // Usage (7 + 5) is reported before the refusal, and nothing was produced.
            assert_eq!(*log.lock().unwrap(), ["complete", "report:12"]);
            assert_eq!(butler.last_context().map(|s| s.used), Some(12));
        }
    }

    #[test]
    fn text_and_partial_incomplete_replies_keep_the_parser_in_charge() {
        let good = r#"{"pattern":"p","confidence":0.5,"evidence":"e","options":["snooze: later"],"user_preference_drift":0.1}"#;
        let (ok, log, _) = run(good, StopReason::StopSequence);
        assert_eq!(ok.expect("text parses").pattern, "p");
        assert_eq!(log.lock().unwrap().len(), 2);
        let (partial, _, _) = run("{\"pattern\":\"p\"", StopReason::MaxTokens);
        assert!(
            matches!(partial, Err(ButlerError::Proposal(_))),
            "{partial:?}"
        );
    }
}
