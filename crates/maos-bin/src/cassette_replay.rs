use crate::inference_plan::{applied_json, plan_sha256};
use maos_domain::ports::continuation::{ContinuationOutcome, ContinuationRefusal};
use maos_domain::ports::inference::{
    Applied, AppliedParams, Degradation, Effort, InferenceError, InferencePort, InferenceRequest,
    InferenceResponse, ProviderAttribution, StopReason, ThinkingApplied, TokenUsage, UnrecordedWhy,
};
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};

const SCHEMA_V1: &str = "maos.journey.cassette/v1";
const SCHEMA_V2: &str = "maos.journey.cassette/v2";
const ZERO_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";
/// The largest cassette file read, the cap the distill evaluator applies too.
pub const MAX_CASSETTE_BYTES: u64 = 64 * 1024 * 1024;
/// The largest `applied` record an entry may carry, in compact JSON bytes.
const MAX_APPLIED_BYTES: usize = 4096;
/// The fixed refusal for a reply whose observation the reader could not reopen.
const INCONSISTENT_OBSERVATION: &str = "cassette record refused: inconsistent observation";

/// A cassette file's bytes, refused past [`MAX_CASSETTE_BYTES`].
pub fn read_cassette_bytes(path: &std::path::Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_CASSETTE_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("cassette read: {path:?}: {e}"))?;
    if bytes.len() as u64 > MAX_CASSETTE_BYTES {
        return Err(format!(
            "cassette read: {path:?}: larger than {MAX_CASSETTE_BYTES} bytes"
        ));
    }
    Ok(bytes)
}

/// A cassette keeps neither the bytes nor the binding of a continuation, so a
/// request that carries one is refused before anything is recorded, and is never
/// answered from a recording as if it began a fresh turn.
fn refuse_continuation(req: &InferenceRequest, why: ContinuationRefusal) -> Result<(), String> {
    let Some(ctx) = req.continuation() else {
        return Ok(());
    };
    // A presented artifact is discarded, not merely left unused.
    ctx.publish(if ctx.held().is_some() {
        ContinuationOutcome::Dropped(why)
    } else {
        ContinuationOutcome::Refused(why)
    });
    Err(format!("cassette refused: continuation {}", why.as_str()))
}

/// A recorded hash as it may be shown: only a well-formed one, never a supplied string.
fn shown_hash(hash: &str) -> &str {
    if hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        hash
    } else {
        "<malformed>"
    }
}

/// Whether an entry's plan is compared on replay. A v1 entry never recorded one,
/// so only a v1 entry skips the comparison, and the label says which kind it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlanLabel {
    Recorded,
    UnrecordedV1,
    Seed,
}

/// The plan a v2 entry recorded, exactly as read.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedPlan {
    /// Digest of the request's plan (see [`crate::inference_plan::plan_sha256`]); compared on replay.
    pub plan_sha256: String,
    /// What the driver reported applying, as recorded: an object or `"unrecorded:<why>"`.
    /// Never compared and never republished to a replayed request.
    pub applied: serde_json::Value,
    /// The reasoning tokens inside the output count; `None` when the reply did not say.
    pub reasoning_tokens: Option<u32>,
}

/// How many entries of a loaded cassette recorded their plan, and how many skip the comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PlanCoverage {
    pub recorded: usize,
    pub unrecorded_v1: usize,
    pub seed: usize,
}

impl std::ops::Add for PlanCoverage {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            recorded: self.recorded + other.recorded,
            unrecorded_v1: self.unrecorded_v1 + other.unrecorded_v1,
            seed: self.seed + other.seed,
        }
    }
}

impl std::fmt::Display for PlanCoverage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "maos: cassette plan coverage: recorded={} unrecorded-v1={} seed={}",
            self.recorded, self.unrecorded_v1, self.seed
        )
    }
}

fn cassette_fingerprint(path: &std::path::Path) -> u64 {
    let digest = Sha256::digest(path.as_os_str().as_encoded_bytes());
    u64::from_be_bytes(
        digest[..8]
            .try_into()
            .expect("SHA-256 digest always contains eight bytes"),
    )
}

pub struct CassetteReplayPort {
    entries: Vec<CassetteEntry>,
    cursor: Mutex<usize>,
    strict: bool,
}

struct CassetteEntry {
    prompt_sha256: String,
    prompt_len: usize,
    response: InferenceResponse,
    label: PlanLabel,
    plan: Option<RecordedPlan>,
}

/// The v2 plan keys of one entry, every one required: a missing key is not "unrecorded".
/// A refusal names the entry and the key, never the value.
fn read_recorded_plan(
    i: usize,
    entry: &serde_json::Value,
    output_tokens: u32,
) -> Result<RecordedPlan, String> {
    let plan_sha256 = entry
        .get("plan_sha256")
        .and_then(|v| v.as_str())
        .filter(|h| {
            h.len() == 64
                && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                && *h != ZERO_HASH
        })
        .ok_or_else(|| {
            format!("cassette entry {i}: v2 requires plan_sha256 as 64 lowercase hex, not all zero")
        })?
        .to_string();
    let applied = match entry.get("applied") {
        Some(object) if object.is_object() && object.to_string().len() <= MAX_APPLIED_BYTES => {
            object.clone()
        }
        Some(serde_json::Value::String(why))
            if why.len() <= MAX_APPLIED_BYTES
                && why.strip_prefix("unrecorded:").is_some_and(|why| {
                    !why.is_empty()
                        && why
                            .bytes()
                            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'))
                }) =>
        {
            serde_json::Value::String(why.clone())
        }
        _ => {
            return Err(format!(
                "cassette entry {i}: v2 requires applied as an object or \"unrecorded:<why>\" within {MAX_APPLIED_BYTES} bytes"
            ));
        }
    };
    let reasoning_tokens = match entry.get("reasoning_tokens") {
        Some(serde_json::Value::Null) => None,
        Some(count) => Some(
            count
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n <= output_tokens)
                .ok_or_else(|| {
                    format!(
                        "cassette entry {i}: v2 requires reasoning_tokens as null or a count within the output tokens"
                    )
                })?,
        ),
        None => {
            return Err(format!(
                "cassette entry {i}: v2 requires reasoning_tokens (null when the reply did not say)"
            ));
        }
    };
    Ok(RecordedPlan {
        plan_sha256,
        applied,
        reasoning_tokens,
    })
}

/// The inverse of [`applied_json`] for the shapes the recorder writes.
fn applied_from_json(value: &serde_json::Value) -> Applied {
    let unrecorded = |why| Applied::Unrecorded { why };
    match value {
        serde_json::Value::String(label) => unrecorded(match label.as_str() {
            "unrecorded:pre_s6_replay" => UnrecordedWhy::PreS6Replay,
            _ => UnrecordedWhy::NotCaptured,
        }),
        serde_json::Value::Object(_) => {
            const EFFORTS: [Effort; 7] = [
                Effort::Off,
                Effort::Minimal,
                Effort::Low,
                Effort::Medium,
                Effort::High,
                Effort::XHigh,
                Effort::Max,
            ];
            const DEGRADATIONS: [Degradation; 4] = [
                Degradation::ThinkingOffUnavailable,
                Degradation::ThinkingOnUnavailable,
                Degradation::EffortNotCarried,
                Degradation::SamplingNotSent,
            ];
            let parsed = (|| {
                let text = |key: &str| value.get(key)?.as_str();
                let effort = match value.get("effort")? {
                    serde_json::Value::Null => None,
                    name => Some(*EFFORTS.iter().find(|e| Some(e.as_str()) == name.as_str())?),
                };
                let thinking = [
                    ThinkingApplied::Unknown,
                    ThinkingApplied::On,
                    ThinkingApplied::Off,
                ]
                .into_iter()
                .find(|t| Some(t.as_str()) == text("thinking"))?;
                let degradations = value
                    .get("degradations")?
                    .as_array()?
                    .iter()
                    .map(|name| {
                        DEGRADATIONS
                            .iter()
                            .find(|d| Some(d.as_str()) == name.as_str())
                            .copied()
                    })
                    .collect::<Option<Vec<_>>>()?;
                Some(AppliedParams {
                    model: text("model")?.to_owned(),
                    effort,
                    thinking,
                    greedy_applied: value.get("greedy_applied")?.as_bool()?,
                    wire_output_cap: u32::try_from(value.get("wire_output_cap")?.as_u64()?).ok()?,
                    degradations,
                    profile_source: text("profile_source")?.to_owned(),
                    profile_verified: match value.get("profile_verified")? {
                        serde_json::Value::Null => None,
                        date => Some(date.as_str()?.to_owned()),
                    },
                })
            })();
            parsed.map_or(Applied::NOT_CAPTURED, Applied::Recorded)
        }
        _ => Applied::NOT_CAPTURED,
    }
}

impl CassetteReplayPort {
    pub fn from_file(path: &std::path::Path, strict: bool) -> Result<Self, String> {
        let bytes = read_cassette_bytes(path)?;
        let data = std::str::from_utf8(&bytes)
            .map_err(|e| format!("cassette read: {path:?}: invalid UTF-8: {e}"))?;
        Self::parse(data, strict, false)
    }

    /// How many entries recorded their plan and how many skip the plan comparison.
    pub fn plan_coverage(&self) -> PlanCoverage {
        let mut coverage = PlanCoverage::default();
        for entry in &self.entries {
            match entry.label {
                PlanLabel::Recorded => coverage.recorded += 1,
                PlanLabel::UnrecordedV1 => coverage.unrecorded_v1 += 1,
                PlanLabel::Seed => coverage.seed += 1,
            }
        }
        coverage
    }

    /// Like [`Self::plan_coverage`], over the entries replay has served so far.
    pub fn served_plan_coverage(&self) -> PlanCoverage {
        let served = *self.cursor.lock().unwrap_or_else(|e| e.into_inner());
        let mut coverage = PlanCoverage::default();
        for entry in &self.entries[..served] {
            match entry.label {
                PlanLabel::Recorded => coverage.recorded += 1,
                PlanLabel::UnrecordedV1 => coverage.unrecorded_v1 += 1,
                PlanLabel::Seed => coverage.seed += 1,
            }
        }
        coverage
    }

    /// What each entry recorded as applied, in recording order. An entry that
    /// recorded no plan (v1, seed) is `PreS6Replay`; a recorded one is read back
    /// exactly as written, and a record that does not read back as one of the
    /// shapes the recorder writes is not captured.
    pub fn recorded_applied(&self) -> Vec<Applied> {
        self.entries
            .iter()
            .map(|entry| match &entry.plan {
                Some(plan) => applied_from_json(&plan.applied),
                None => Applied::Unrecorded {
                    why: UnrecordedWhy::PreS6Replay,
                },
            })
            .collect()
    }

    /// The plan entry `index` recorded; `None` for a v1 entry or an index past the end.
    pub fn recorded_plan(&self, index: usize) -> Option<&RecordedPlan> {
        self.entries.get(index)?.plan.as_ref()
    }

    fn parse(data: &str, strict: bool, exact: bool) -> Result<Self, String> {
        let root: serde_json::Value =
            serde_json::from_str(data).map_err(|e| format!("cassette parse: {e}"))?;

        let schema = root
            .get("schema_version")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let v2 = match schema {
            SCHEMA_V1 => false,
            SCHEMA_V2 => true,
            _ => {
                return Err(format!(
                    "cassette: unsupported schema_version (expected {SCHEMA_V1} or {SCHEMA_V2})"
                ));
            }
        };
        let mut seed = false;
        if let Some(provenance) = root.get("provenance") {
            match provenance.as_str() {
                Some("seed") => seed = true,
                Some("live-record") => {}
                _ => {
                    return Err(
                        "cassette: illegal provenance (expected seed or live-record)".into(),
                    );
                }
            }
        }

        let entries_arr = root
            .get("entries")
            .and_then(|v| v.as_array())
            .ok_or("cassette: missing 'entries' array")?;

        let mut entries = Vec::with_capacity(entries_arr.len());
        for (i, e) in entries_arr.iter().enumerate() {
            let prompt_sha256 = e
                .get("prompt_sha256")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if exact
                && (prompt_sha256.len() != 64
                    || !prompt_sha256
                        .bytes()
                        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                    || prompt_sha256.bytes().all(|b| b == b'0'))
            {
                return Err(format!(
                    "cassette entry {i}: workflow replay requires an exact prompt hash"
                ));
            }
            let prompt_len = if exact {
                e.get("prompt_len")
                    .and_then(|v| v.as_u64())
                    .filter(|n| *n > 0)
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or_else(|| {
                        format!(
                            "cassette entry {i}: workflow replay requires a positive integral prompt length"
                        )
                    })?
            } else {
                e.get("prompt_len").and_then(|v| v.as_u64()).unwrap_or(0) as usize
            };
            let resp = e
                .get("response")
                .ok_or_else(|| format!("cassette entry {i}: missing 'response'"))?;
            let text = resp
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let stop_reason = match resp
                .get("stop_reason")
                .and_then(|v| v.as_str())
                .unwrap_or("stop_sequence")
            {
                "max_tokens" => StopReason::MaxTokens,
                "stop_sequence" => StopReason::StopSequence,
                other => StopReason::ProviderStop(other.to_string()),
            };
            let usage_obj = resp.get("usage");
            let usage = TokenUsage {
                input_tokens: usage_obj
                    .and_then(|u| u.get("input_tokens"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as u32,
                output_tokens: usage_obj
                    .and_then(|u| u.get("output_tokens"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as u32,
            };
            let attr_obj = resp.get("provider_attribution");
            let provider_attribution = ProviderAttribution {
                provider_id: attr_obj
                    .and_then(|a| a.get("provider_id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("replay")
                    .to_string(),
                endpoint_url: attr_obj
                    .and_then(|a| a.get("endpoint_url"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("cassette://replay")
                    .to_string(),
                model_id: attr_obj
                    .and_then(|a| a.get("model_id"))
                    .and_then(|v| v.as_str())
                    .map(String::from),
            };
            let (label, plan) = if v2 {
                (
                    PlanLabel::Recorded,
                    Some(read_recorded_plan(i, e, usage.output_tokens)?),
                )
            } else {
                if ["plan_sha256", "applied", "reasoning_tokens"]
                    .iter()
                    .any(|key| e.get(key).is_some())
                {
                    return Err(format!("cassette entry {i}: v1 entries carry no plan keys"));
                }
                let label = if seed {
                    PlanLabel::Seed
                } else {
                    PlanLabel::UnrecordedV1
                };
                (label, None)
            };
            entries.push(CassetteEntry {
                prompt_sha256,
                prompt_len,
                response: InferenceResponse {
                    text,
                    stop_reason,
                    usage,
                    provider_attribution,
                },
                label,
                plan,
            });
        }

        Ok(Self {
            entries,
            cursor: Mutex::new(0),
            strict,
        })
    }

    /// Judge `req` against the entry at `idx` without moving the cursor. Returns the entry and
    /// the drift warnings a non-strict replay serves through; strict drift is an error.
    fn judge(
        &self,
        req: &InferenceRequest,
        idx: usize,
    ) -> Result<(&CassetteEntry, Vec<String>), String> {
        refuse_continuation(req, ContinuationRefusal::ProviderUnsupported)?;
        let Some(entry) = self.entries.get(idx) else {
            return Err(format!(
                "cassette replay: exhausted ({} entries consumed, no more available)",
                self.entries.len()
            ));
        };
        let mut warnings = Vec::new();

        let mut hasher = Sha256::new();
        hasher.update(req.prompt.as_bytes());
        let actual_hash = hex::encode(hasher.finalize());
        let actual_len = req.prompt.len();

        if entry.prompt_sha256 != ZERO_HASH
            && (entry.prompt_sha256 != actual_hash || entry.prompt_len != actual_len)
        {
            let message = format!(
                "cassette drift at seq {idx}: expected sha256={} len={}, got sha256={actual_hash} len={actual_len}",
                shown_hash(&entry.prompt_sha256),
                entry.prompt_len
            );
            if self.strict {
                return Err(message);
            }
            warnings.push(message);
        }

        // A v1 entry recorded no plan, so there is nothing to compare.
        if let Some(plan) = &entry.plan {
            let actual_plan = plan_sha256(req)?;
            if plan.plan_sha256 != actual_plan {
                let message = format!(
                    "cassette plan drift at seq {idx}: expected plan_sha256={}, got plan_sha256={actual_plan}",
                    plan.plan_sha256
                );
                if self.strict {
                    return Err(message);
                }
                warnings.push(message);
            }
        }
        Ok((entry, warnings))
    }

    /// Refuse what the next `complete_ref` would refuse, leaving the cursor and the output
    /// untouched, so a caller that reserves spend can refuse before it does.
    ///
    /// The cursor is released afterwards, so two in-flight requests that match one remaining
    /// entry can both pass; the one served second finds the replay exhausted and its guard keeps
    /// the reservation. A replay has no vendor transport, so that charge is virtual.
    fn preflight(&self, req: &InferenceRequest) -> Result<(), String> {
        let cursor = self.cursor.lock().unwrap_or_else(|e| e.into_inner());
        self.judge(req, *cursor).map(drop)
    }

    fn complete_ref(&self, req: &InferenceRequest) -> Result<InferenceResponse, String> {
        let mut cursor = self.cursor.lock().unwrap_or_else(|e| e.into_inner());
        let idx = *cursor;
        let (entry, warnings) = self.judge(req, idx).inspect_err(|message| {
            if message.starts_with("cassette replay: exhausted") {
                eprintln!("maos: CASSETTE EXHAUSTED — {message}");
            }
        })?;
        for message in warnings {
            eprintln!("maos: CASSETTE DRIFT WARNING — {message}");
        }
        *cursor = idx + 1;
        Ok(entry.response.clone())
    }
}

impl InferencePort for CassetteReplayPort {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        self.complete_ref(&req)
            .map_err(InferenceError::ProviderTransport)
    }
}

/// Provider-level replay adapter used by the shared multi-provider router.
pub struct CassetteReplayProvider {
    replay: CassetteReplayPort,
    credential_fingerprint: u64,
}

impl CassetteReplayProvider {
    pub fn from_file(path: &std::path::Path, strict: bool) -> Result<Self, String> {
        CassetteReplayPort::from_file(path, strict).map(|replay| Self {
            replay,
            credential_fingerprint: cassette_fingerprint(path),
        })
    }

    pub fn for_workflow(path: &std::path::Path) -> Result<(Self, String), String> {
        let bytes = read_cassette_bytes(path)?;
        Self::for_workflow_bytes(path, &bytes)
    }

    /// Build a strict workflow replay provider from an already-bounded local
    /// byte snapshot; returns the provider and the SHA-256 of the bytes.
    pub fn for_workflow_bytes(
        path: &std::path::Path,
        bytes: &[u8],
    ) -> Result<(Self, String), String> {
        let data = std::str::from_utf8(bytes)
            .map_err(|e| format!("cassette read: {path:?}: invalid UTF-8: {e}"))?;
        let replay = Self {
            replay: CassetteReplayPort::parse(data, true, true)?,
            credential_fingerprint: cassette_fingerprint(path),
        };
        Ok((replay, hex::encode(Sha256::digest(bytes))))
    }

    /// How many entries recorded their plan and how many skip the plan comparison.
    pub fn plan_coverage(&self) -> PlanCoverage {
        self.replay.plan_coverage()
    }

    /// Like [`Self::plan_coverage`], over the entries replay has served so far.
    pub fn served_plan_coverage(&self) -> PlanCoverage {
        self.replay.served_plan_coverage()
    }
}

impl maos_providers::Provider for CassetteReplayProvider {
    fn complete(
        &self,
        req: &InferenceRequest,
    ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
        // Review D2 (15-6 §A6): exhaustion and strict drift must surface as
        // `ProviderError::Serde` → `InferenceError::MalformedResponse`. The
        // former `Transport` mapping let `maos-spirit-hello`'s fallback arm
        // convert a failed explicit replay into a canned "provider
        // unreachable" success with exit 0; `MalformedResponse` propagates.
        self.replay
            .complete_ref(req)
            .map_err(maos_providers::provider::ProviderError::Serde)
    }

    fn check_intent(
        &self,
        req: &InferenceRequest,
    ) -> Result<(), maos_providers::provider::ProviderError> {
        // Known drift and exhaustion are refused here, before a guard reserves anything for a
        // request that `complete` would refuse without usage.
        self.replay
            .preflight(req)
            .map_err(maos_providers::provider::ProviderError::Serde)
    }

    fn credential_fingerprint(&self) -> u64 {
        self.credential_fingerprint
    }

    fn recorded_applied(&self) -> Option<Vec<Applied>> {
        Some(self.replay.recorded_applied())
    }
}

/// One replay installed under one provider key. Every key shares the one cassette and its
/// cursor; the key is what says which route a new request would take, so only here is the
/// route's output-cap range applied: before the cursor moves and before a guard reserves.
/// The continuation refusal is published first, so its typed outcome is never replaced by a
/// cap error. Recorded entries are never judged against the current profile.
pub struct RoutedReplay {
    replay: Arc<CassetteReplayProvider>,
    provider: String,
}

impl RoutedReplay {
    #[must_use]
    pub fn new(replay: Arc<CassetteReplayProvider>, provider: &str) -> Self {
        Self {
            replay,
            provider: provider.to_owned(),
        }
    }

    fn incoming(
        &self,
        req: &InferenceRequest,
    ) -> Result<(), maos_providers::provider::ProviderError> {
        refuse_continuation(req, ContinuationRefusal::ProviderUnsupported)
            .map_err(maos_providers::provider::ProviderError::Serde)?;
        match req.options.model_id.as_deref() {
            Some(model)
                if !maos_providers::request_plan::cap_served(
                    &self.provider,
                    model,
                    req.options.max_tokens,
                ) =>
            {
                Err(maos_providers::provider::ProviderError::Serde(
                    "request refused: the output cap is outside the range its route serves".into(),
                ))
            }
            _ => Ok(()),
        }
    }
}

impl maos_providers::Provider for RoutedReplay {
    fn complete(
        &self,
        req: &InferenceRequest,
    ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
        self.incoming(req)?;
        self.replay.complete(req)
    }

    fn check_intent(
        &self,
        req: &InferenceRequest,
    ) -> Result<(), maos_providers::provider::ProviderError> {
        self.incoming(req)?;
        self.replay.check_intent(req)
    }

    fn credential_fingerprint(&self) -> u64 {
        self.replay.credential_fingerprint()
    }

    fn recorded_applied(&self) -> Option<Vec<Applied>> {
        self.replay.recorded_applied()
    }
}

/// Shared record sink for every provider key in a router.
pub struct CassetteRecorder {
    path: std::path::PathBuf,
    state: Mutex<RecorderState>,
    spirit_id: String,
    session: String,
}

struct RecorderState {
    entries: Vec<serde_json::Value>,
    flushed_entries: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlushOutcome {
    Written { entries: usize },
    AlreadyFlushed { entries: usize },
}

impl CassetteRecorder {
    pub fn new(path: std::path::PathBuf, spirit_id: String, session: String) -> Self {
        Self {
            path,
            state: Mutex::new(RecorderState {
                entries: Vec::new(),
                flushed_entries: 0,
            }),
            spirit_id,
            session,
        }
    }

    /// Append one successful exchange, or refuse it: an entry the reader would
    /// reject is never kept, so every recording reopens as written.
    fn record(
        &self,
        req: &InferenceRequest,
        plan: String,
        response: &InferenceResponse,
    ) -> Result<(), &'static str> {
        let mut hasher = Sha256::new();
        hasher.update(req.prompt.as_bytes());
        let prompt_sha256 = hex::encode(hasher.finalize());
        // What the driver published for this exchange, or the truthful absence of it.
        let (applied, reasoning_tokens) = match req.model_observation() {
            Some(seen) => (applied_json(&seen.applied), seen.reasoning_tokens),
            None => (applied_json(&Applied::NOT_CAPTURED), None),
        };
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let sequence = state.entries.len();
        let entry = serde_json::json!({
            "sequence": sequence,
            "prompt_sha256": prompt_sha256,
            "prompt_len": req.prompt.len(),
            "plan_sha256": plan,
            "applied": applied,
            "reasoning_tokens": reasoning_tokens,
            "response": {
                "text": response.text,
                "stop_reason": match &response.stop_reason {
                    StopReason::MaxTokens => "max_tokens",
                    StopReason::StopSequence => "stop_sequence",
                    StopReason::ProviderStop(reason) => reason,
                },
                "usage": {
                    "input_tokens": response.usage.input_tokens,
                    "output_tokens": response.usage.output_tokens,
                },
                "provider_attribution": {
                    "provider_id": response.provider_attribution.provider_id,
                    "endpoint_url": response.provider_attribution.endpoint_url,
                    "model_id": response.provider_attribution.model_id,
                },
            },
        });
        read_recorded_plan(sequence, &entry, response.usage.output_tokens)
            .map_err(|_| INCONSISTENT_OBSERVATION)?;
        state.entries.push(entry);
        Ok(())
    }

    pub fn flush(&self) -> Result<FlushOutcome, String> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.entries.is_empty() {
            return Err(
                "cassette record flush refused: zero successful inference responses".into(),
            );
        }
        if state.flushed_entries == state.entries.len() {
            return Ok(FlushOutcome::AlreadyFlushed {
                entries: state.entries.len(),
            });
        }
        // AC4 / review P4: the top-level `model_id` is the real model the
        // first recorded response attributed itself to — never a placeholder.
        let model_id = state
            .entries
            .first()
            .and_then(|entry| entry.get("response"))
            .and_then(|response| response.get("provider_attribution"))
            .and_then(|attribution| attribution.get("model_id"))
            .and_then(|value| value.as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| "unattributed".into());
        let cassette = serde_json::json!({
            "schema_version": SCHEMA_V2,
            "provenance": "live-record",
            "recorded_at": chrono_stub(),
            "model_id": model_id,
            "spirit_id": self.spirit_id,
            "session": self.session,
            "entries": &state.entries,
        });
        let serialized = serde_json::to_string_pretty(&cassette)
            .map_err(|error| format!("cassette serialization failed: {error}"))?;
        write_replacing(&self.path, &serialized)
            .map_err(|error| format!("cassette record write failed: {error}"))?;
        state.flushed_entries = state.entries.len();
        Ok(FlushOutcome::Written {
            entries: state.entries.len(),
        })
    }
}

/// Write `bytes` to `path` through a fresh temp file and a rename: the rename
/// replaces whatever sits at `path` — a symlink included, dangling or not —
/// instead of following it, so a link planted after the destination was checked
/// cannot redirect (or truncate) another file.
fn write_replacing(path: &std::path::Path, bytes: &str) -> std::io::Result<()> {
    use std::io::Write;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    file.write_all(bytes.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&temp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })
}

impl Drop for CassetteRecorder {
    fn drop(&mut self) {
        if let Err(error) = self.flush() {
            eprintln!("maos: cassette recorder drop backstop: {error}");
        }
    }
}

/// Legacy port-level recorder retained for the unset compatibility path.
pub struct CassetteRecordPort {
    inner: Box<dyn InferencePort + Send + Sync>,
    recorder: Arc<CassetteRecorder>,
}

/// Whether a successful reply may be recorded. A published observation decides
/// (its returned model must be the requested one). A slot the driver left empty
/// carries no attribution of its own, so the reply's own attribution must name
/// the model the request pinned; a request without a slot is not held to it.
fn attributed_to_pin(req: &InferenceRequest, response: &InferenceResponse) -> bool {
    match req.model_observation() {
        Some(seen) => seen.matches(),
        None if req.captures_model_observation() => {
            let pinned = req.options.model_id.as_deref();
            pinned.is_some() && response.provider_attribution.model_id.as_deref() == pinned
        }
        None => true,
    }
}

impl CassetteRecordPort {
    pub fn new(
        inner: Box<dyn InferencePort + Send + Sync>,
        path: std::path::PathBuf,
        spirit_id: String,
        session: String,
    ) -> Self {
        Self {
            inner,
            recorder: Arc::new(CassetteRecorder::new(path, spirit_id, session)),
        }
    }
}

impl Drop for CassetteRecordPort {
    fn drop(&mut self) {
        if let Err(error) = self.recorder.flush() {
            eprintln!("maos: {error}");
        }
    }
}

impl InferencePort for CassetteRecordPort {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        refuse_continuation(&req, ContinuationRefusal::RecordingUnsupported)
            .map_err(InferenceError::MalformedResponse)?;
        // A plan that cannot be written exactly is refused before any call is spent.
        let plan = plan_sha256(&req).map_err(|m| InferenceError::MalformedResponse(m.into()))?;
        let response = self.inner.complete(req.clone())?;
        if attributed_to_pin(&req, &response) {
            self.recorder
                .record(&req, plan, &response)
                .map_err(|m| InferenceError::MalformedResponse(m.into()))?;
        }
        Ok(response)
    }
}

/// Provider-level recording adapter used by every existing router key.
pub struct CassetteRecordProvider {
    inner: Arc<dyn maos_providers::Provider>,
    recorder: Arc<CassetteRecorder>,
    credential_fingerprint: u64,
}

impl CassetteRecordProvider {
    pub fn new(inner: Arc<dyn maos_providers::Provider>, recorder: Arc<CassetteRecorder>) -> Self {
        let credential_fingerprint = cassette_fingerprint(&recorder.path);
        Self {
            inner,
            recorder,
            credential_fingerprint,
        }
    }
}

impl maos_providers::Provider for CassetteRecordProvider {
    fn complete(
        &self,
        req: &InferenceRequest,
    ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
        refuse_continuation(req, ContinuationRefusal::RecordingUnsupported)
            .map_err(maos_providers::provider::ProviderError::Serde)?;
        // A plan that cannot be written exactly is refused before any call is spent.
        let plan = plan_sha256(req)
            .map_err(|m| maos_providers::provider::ProviderError::Serde(m.into()))?;
        let response = self.inner.complete(req)?;
        // A captured pair that does not match is a refused reply, never a recorded success.
        if attributed_to_pin(req, &response) {
            self.recorder
                .record(req, plan, &response)
                .map_err(|m| maos_providers::provider::ProviderError::Serde(m.into()))?;
        }
        Ok(response)
    }

    fn check_intent(
        &self,
        req: &InferenceRequest,
    ) -> Result<(), maos_providers::provider::ProviderError> {
        refuse_continuation(req, ContinuationRefusal::RecordingUnsupported)
            .map_err(maos_providers::provider::ProviderError::Serde)?;
        plan_sha256(req).map_err(|m| maos_providers::provider::ProviderError::Serde(m.into()))?;
        // What the recorded driver would refuse before its transport is refused here too,
        // so a caller that reserves spend can decline first.
        self.inner.check_intent(req)
    }

    fn credential_fingerprint(&self) -> u64 {
        self.credential_fingerprint
    }
}

fn chrono_stub() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // Convert unix timestamp to YYYY-MM-DD using civil calendar arithmetic.
    // Algorithm adapted from Howard Hinnant's public-domain `civil_from_days`.
    let days = secs / 86400;
    let (y, m, d) = civil_from_days(days as i64);
    format!("{y:04}-{m:02}-{d:02}T00:00:00Z")
}

/// Convert day-number since Unix epoch (1970-01-01 = day 0) to (year, month, day).
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let noe = z - era * 146097;
    let yoe = (noe - noe / 1460 + noe / 36524 - noe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = noe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use maos_domain::invariants::i1::CapabilityToken;
    use maos_domain::ports::inference::InferenceOptions;

    fn test_token() -> CapabilityToken {
        use maos_domain::invariants::i1::TokenId;
        CapabilityToken::new(TokenId([0u8; 16]), 0, u64::MAX, [0u8; 64])
    }

    fn test_cassette() -> std::path::PathBuf {
        static NEXT_CASSETTE_TEST_ID: std::sync::atomic::AtomicU64 =
            std::sync::atomic::AtomicU64::new(0);
        let id = NEXT_CASSETTE_TEST_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("maos-cassette-test-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.json");
        let data = serde_json::json!({
            "schema_version": "maos.journey.cassette/v1",
            "recorded_at": "2026-06-11T00:00:00Z",
            "model_id": "test",
            "spirit_id": "test",
            "session": "test",
            "entries": [
                {
                    "sequence": 0,
                    "prompt_sha256": "0000000000000000000000000000000000000000000000000000000000000000",
                    "prompt_len": 0,
                    "response": {
                        "text": "test response",
                        "stop_reason": "stop_sequence",
                        "usage": {"input_tokens": 10, "output_tokens": 5},
                        "provider_attribution": {
                            "provider_id": "replay",
                            "endpoint_url": "cassette://test",
                            "model_id": "test"
                        }
                    }
                }
            ]
        });
        std::fs::write(&path, serde_json::to_string(&data).unwrap()).unwrap();
        path
    }

    fn make_req(prompt: &str) -> InferenceRequest {
        InferenceRequest::new(
            0,
            test_token(),
            prompt.to_string(),
            InferenceOptions::default(),
            None,
            vec![],
        )
    }

    fn write_cassette(cassette: &serde_json::Value) -> std::path::PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("maos-cassette-v2-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cassette.json");
        std::fs::write(&path, serde_json::to_vec(cassette).unwrap()).unwrap();
        path
    }

    fn prompt_sha(prompt: &str) -> String {
        hex::encode(Sha256::digest(prompt.as_bytes()))
    }

    /// A v1 entry bound to `prompt`; `v2` adds the plan keys for `plan_of`.
    fn entry(prompt: &str, plan_of: Option<&InferenceRequest>) -> serde_json::Value {
        let mut entry = serde_json::json!({
            "sequence": 0,
            "prompt_sha256": prompt_sha(prompt),
            "prompt_len": prompt.len(),
            "response": {
                "text": "answer",
                "stop_reason": "max_tokens",
                "usage": {"input_tokens": 5, "output_tokens": 8},
                "provider_attribution": {
                    "provider_id": "replay",
                    "endpoint_url": "cassette://test",
                    "model_id": "m"
                }
            }
        });
        if let Some(req) = plan_of {
            entry["plan_sha256"] = plan_sha256(req).unwrap().into();
            entry["applied"] = "unrecorded:not_captured".into();
            entry["reasoning_tokens"] = serde_json::Value::Null;
        }
        entry
    }

    fn cassette_of(
        schema: &str,
        provenance: Option<&str>,
        entries: Vec<serde_json::Value>,
    ) -> serde_json::Value {
        let mut cassette = serde_json::json!({"schema_version": schema, "entries": entries});
        if let Some(provenance) = provenance {
            cassette["provenance"] = provenance.into();
        }
        cassette
    }

    fn warm(prompt: &str, temperature: f32) -> InferenceRequest {
        let mut req = make_req(prompt);
        req.options.temperature = Some(temperature);
        req
    }

    #[test]
    fn cassette_v2_reader_requires_every_plan_key_and_names_the_entry() {
        let req = make_req("p");
        let good = entry("p", Some(&req));
        let build = |edit: &dyn Fn(&mut serde_json::Value)| {
            let mut bad = good.clone();
            edit(&mut bad);
            CassetteReplayPort::from_file(
                &write_cassette(&cassette_of(
                    SCHEMA_V2,
                    Some("live-record"),
                    vec![good.clone(), bad],
                )),
                true,
            )
            .err()
        };
        assert!(CassetteReplayPort::from_file(
            &write_cassette(&cassette_of(
                SCHEMA_V2,
                Some("live-record"),
                vec![good.clone()]
            )),
            true
        )
        .is_ok());
        let secret = "secret-value-never-echoed";
        type Edit = Box<dyn Fn(&mut serde_json::Value)>;
        let cases: Vec<(&str, Edit)> = vec![
            (
                "plan_sha256",
                Box::new(|e| {
                    e.as_object_mut().unwrap().remove("plan_sha256");
                }),
            ),
            (
                "plan_sha256",
                Box::new(|e| e["plan_sha256"] = "0".repeat(64).into()),
            ),
            (
                "plan_sha256",
                Box::new(|e| e["plan_sha256"] = "A".repeat(64).into()),
            ),
            (
                "plan_sha256",
                Box::new(move |e| e["plan_sha256"] = secret.into()),
            ),
            (
                "applied",
                Box::new(|e| {
                    e.as_object_mut().unwrap().remove("applied");
                }),
            ),
            ("applied", Box::new(move |e| e["applied"] = secret.into())),
            ("applied", Box::new(|e| e["applied"] = "unrecorded:".into())),
            ("applied", Box::new(|e| e["applied"] = 3.into())),
            (
                "reasoning_tokens",
                Box::new(|e| {
                    e.as_object_mut().unwrap().remove("reasoning_tokens");
                }),
            ),
            (
                "reasoning_tokens",
                Box::new(|e| e["reasoning_tokens"] = 9.into()),
            ),
            (
                "reasoning_tokens",
                Box::new(|e| e["reasoning_tokens"] = (-1).into()),
            ),
            (
                "reasoning_tokens",
                Box::new(|e| e["reasoning_tokens"] = (u64::from(u32::MAX) + 1).into()),
            ),
            (
                "reasoning_tokens",
                Box::new(move |e| e["reasoning_tokens"] = secret.into()),
            ),
        ];
        for (key, edit) in &cases {
            let error = build(edit.as_ref()).expect("a malformed v2 entry is refused");
            assert!(
                error.contains("entry 1") && error.contains(key),
                "{key}: {error}"
            );
            assert!(!error.contains(secret), "{error}");
        }
        // The boundary values are accepted: zero and exactly the output count.
        for count in [0, 8] {
            let mut ok = good.clone();
            ok["reasoning_tokens"] = count.into();
            let port = CassetteReplayPort::from_file(
                &write_cassette(&cassette_of(SCHEMA_V2, None, vec![ok])),
                true,
            )
            .unwrap();
            assert_eq!(port.recorded_plan(0).unwrap().reasoning_tokens, Some(count));
        }
    }

    #[test]
    fn cassette_v2_reader_refuses_plan_keys_on_a_v1_entry_and_unknown_schemas() {
        let req = make_req("p");
        for key in ["plan_sha256", "applied", "reasoning_tokens"] {
            let e = entry("p", Some(&req));
            let keep = e[key].clone();
            let mut v1 = entry("p", None);
            v1[key] = keep;
            let error = CassetteReplayPort::from_file(
                &write_cassette(&cassette_of(SCHEMA_V1, Some("seed"), vec![v1])),
                true,
            )
            .err()
            .expect("a v1 entry with a plan key is refused");
            assert!(error.contains("entry 0") && error.contains("v1"), "{error}");
        }
        for schema in ["maos.journey.cassette/v3", "maos.journey.cassette/v0", ""] {
            let error = CassetteReplayPort::from_file(
                &write_cassette(&cassette_of(schema, None, vec![])),
                true,
            )
            .err()
            .unwrap();
            assert!(error.contains("unsupported schema_version"), "{error}");
        }
    }

    #[test]
    fn cassette_v2_reader_keeps_the_recorded_plan_and_applies_the_prompt_checks() {
        let req = make_req("p");
        let mut e = entry("p", Some(&req));
        e["applied"] = serde_json::json!({"model": "m", "greedy_applied": true});
        e["reasoning_tokens"] = 3.into();
        let path = write_cassette(&cassette_of(
            SCHEMA_V2,
            Some("live-record"),
            vec![e.clone()],
        ));
        let port = CassetteReplayPort::from_file(&path, true).unwrap();
        let plan = port.recorded_plan(0).unwrap();
        assert_eq!(plan.plan_sha256, plan_sha256(&req).unwrap());
        assert_eq!(plan.applied, e["applied"]);
        assert_eq!(plan.reasoning_tokens, Some(3));
        assert!(port.recorded_plan(1).is_none());
        // Replay serves the response and never republishes the recorded applied record.
        let slot = Arc::new(std::sync::OnceLock::new());
        let observed = req.clone().with_model_observation(Arc::clone(&slot));
        assert_eq!(port.complete(observed).unwrap().text, "answer");
        assert!(slot.get().is_none());
        // The workflow reader keeps its exact-prompt rule for v2 entries.
        let mut wildcard = e;
        wildcard["prompt_sha256"] = "0".repeat(64).into();
        let bytes =
            serde_json::to_vec(&cassette_of(SCHEMA_V2, Some("live-record"), vec![wildcard]))
                .unwrap();
        let error = CassetteReplayProvider::for_workflow_bytes(std::path::Path::new("x"), &bytes)
            .err()
            .unwrap();
        assert!(error.contains("exact prompt hash"), "{error}");
    }

    #[test]
    fn cassette_v2_plan_drift_is_refused_strictly_without_advancing() {
        let recorded = warm("p", 0.0);
        let path = write_cassette(&cassette_of(
            SCHEMA_V2,
            Some("live-record"),
            vec![entry("p", Some(&recorded))],
        ));
        let strict = CassetteReplayPort::from_file(&path, true).unwrap();
        let error = strict.complete(warm("p", 0.5)).unwrap_err().to_string();
        assert!(error.contains("plan drift at seq 0"), "{error}");
        assert!(error.contains(&plan_sha256(&recorded).unwrap()), "{error}");
        assert!(
            error.contains(&plan_sha256(&warm("p", 0.5)).unwrap()),
            "{error}"
        );
        // The refusal left the cursor at the entry.
        assert_eq!(strict.complete(recorded.clone()).unwrap().text, "answer");
        // Non-strict serves a drifted plan, as it does a drifted prompt.
        let lenient = CassetteReplayPort::from_file(&path, false).unwrap();
        assert_eq!(lenient.complete(warm("p", 0.5)).unwrap().text, "answer");
    }

    #[test]
    fn cassette_replay_intent_refuses_known_drift_and_exhaustion_without_moving_the_cursor() {
        use maos_providers::Provider as _;
        let recorded = warm("p", 0.0);
        let path = write_cassette(&cassette_of(
            SCHEMA_V2,
            Some("live-record"),
            vec![entry("p", Some(&recorded))],
        ));
        let strict = CassetteReplayProvider::from_file(&path, true).unwrap();
        for drifted in [warm("p", 0.5), warm("other", 0.0)] {
            let error = strict.check_intent(&drifted).unwrap_err().to_string();
            assert!(error.contains("drift at seq 0"), "{error}");
        }
        // Judging the intent any number of times serves nothing.
        for _ in 0..3 {
            strict.check_intent(&recorded).unwrap();
        }
        assert_eq!(strict.served_plan_coverage(), PlanCoverage::default());
        assert_eq!(strict.complete(&recorded).unwrap().text, "answer");
        let error = strict.check_intent(&recorded).unwrap_err().to_string();
        assert!(error.contains("exhausted"), "{error}");
        // Non-strict replay serves a drifted plan, so its intent is not refused for it.
        let lenient = CassetteReplayProvider::from_file(&path, false).unwrap();
        lenient.check_intent(&warm("p", 0.5)).unwrap();
        assert_eq!(lenient.complete(&warm("p", 0.5)).unwrap().text, "answer");
    }

    #[test]
    fn cassette_v2_unrecorded_history_skips_only_the_plan_comparison() {
        for (provenance, label) in [
            (Some("seed"), "seed"),
            (Some("live-record"), "unrecorded-v1"),
            (None, "unrecorded-v1"),
        ] {
            let path = write_cassette(&cassette_of(SCHEMA_V1, provenance, vec![entry("p", None)]));
            let port = CassetteReplayPort::from_file(&path, true).unwrap();
            let coverage = port.plan_coverage();
            match label {
                "seed" => assert_eq!(
                    coverage,
                    PlanCoverage {
                        recorded: 0,
                        unrecorded_v1: 0,
                        seed: 1
                    }
                ),
                _ => assert_eq!(
                    coverage,
                    PlanCoverage {
                        recorded: 0,
                        unrecorded_v1: 1,
                        seed: 0
                    }
                ),
            }
            assert!(port.recorded_plan(0).is_none());
            // A changed temperature is served; a changed prompt is still refused.
            let changed_prompt = port.complete(make_req("other")).unwrap_err().to_string();
            assert!(
                changed_prompt.contains("cassette drift at seq 0"),
                "{changed_prompt}"
            );
            assert_eq!(port.complete(warm("p", 0.9)).unwrap().text, "answer");
        }
    }

    #[test]
    fn cassette_v2_plan_coverage_counts_each_label_and_sums_to_the_entries() {
        let req = make_req("p");
        let three = |entries: &dyn Fn() -> serde_json::Value| vec![entries(), entries(), entries()];
        let v2 = three(&|| entry("p", Some(&req)));
        let v1 = three(&|| entry("p", None));
        let coverage = |schema, provenance, entries: Vec<serde_json::Value>| {
            CassetteReplayPort::from_file(
                &write_cassette(&cassette_of(schema, provenance, entries)),
                true,
            )
            .unwrap()
            .plan_coverage()
        };
        let recorded = coverage(SCHEMA_V2, Some("live-record"), v2);
        let unrecorded = coverage(SCHEMA_V1, Some("live-record"), v1.clone());
        let seeded = coverage(SCHEMA_V1, Some("seed"), v1);
        let total = |c: PlanCoverage| c.recorded + c.unrecorded_v1 + c.seed;
        assert_eq!((recorded.recorded, total(recorded)), (3, 3));
        assert_eq!((unrecorded.unrecorded_v1, total(unrecorded)), (3, 3));
        assert_eq!((seeded.seed, total(seeded)), (3, 3));
        assert_eq!(
            seeded.to_string(),
            "maos: cassette plan coverage: recorded=0 unrecorded-v1=0 seed=3"
        );
    }

    /// A driver that answers every request with a cut-off, empty reply (usage 5/8) and, when
    /// `publishes`, reports what it applied and 3 reasoning tokens through the request's slot.
    struct CutOffProvider {
        publishes: bool,
    }

    const CUT_OFF_PARAMS: fn() -> maos_domain::ports::inference::AppliedParams =
        || maos_domain::ports::inference::AppliedParams {
            model: "m".into(),
            effort: Some(maos_domain::ports::inference::Effort::Low),
            thinking: maos_domain::ports::inference::ThinkingApplied::Off,
            greedy_applied: true,
            wire_output_cap: 64,
            degradations: vec![maos_domain::ports::inference::Degradation::SamplingNotSent],
            profile_source: "none".into(),
            profile_verified: None,
        };

    impl maos_providers::Provider for CutOffProvider {
        fn complete(
            &self,
            req: &InferenceRequest,
        ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
            let usage = TokenUsage {
                input_tokens: 5,
                output_tokens: 8,
            };
            if self.publishes {
                req.publish_model_observation(maos_domain::ports::inference::ModelObservation {
                    provider_id: "anthropic".into(),
                    requested_model: "m".into(),
                    returned_model: Some("m".into()),
                    usage,
                    applied: Applied::Recorded(CUT_OFF_PARAMS()),
                    reasoning_tokens: Some(3),
                });
            }
            Ok(InferenceResponse {
                text: String::new(),
                stop_reason: StopReason::MaxTokens,
                usage,
                provider_attribution: ProviderAttribution {
                    provider_id: "anthropic".into(),
                    endpoint_url: "stub://local".into(),
                    model_id: Some("m".into()),
                },
            })
        }

        fn credential_fingerprint(&self) -> u64 {
            0
        }
    }

    /// A request asking for `m` at `temperature` and `max_tokens`, with the host's slot installed.
    fn slotted(prompt: &str, temperature: f32, max_tokens: u32) -> InferenceRequest {
        let mut req = make_req(prompt).with_model_observation(Arc::default());
        req.options.model_id = Some("m".into());
        req.options.temperature = Some(temperature);
        req.options.max_tokens = max_tokens;
        req
    }

    fn recorded_file(
        provider: CutOffProvider,
        requests: &[InferenceRequest],
    ) -> std::path::PathBuf {
        let path = write_cassette(&serde_json::json!({}));
        let recorder = Arc::new(CassetteRecorder::new(path.clone(), "s".into(), "t".into()));
        let provider = CassetteRecordProvider::new(Arc::new(provider), Arc::clone(&recorder));
        for req in requests {
            maos_providers::Provider::complete(&provider, req).unwrap();
        }
        recorder.flush().unwrap();
        path
    }

    #[test]
    fn cassette_v2_records_applied_and_incomplete_stop() {
        let published = slotted("one", 0.0, 64);
        let unpublished = slotted("three", 0.0, 64);
        let path = recorded_file(
            CutOffProvider { publishes: true },
            std::slice::from_ref(&published),
        );
        let written: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(written["schema_version"], SCHEMA_V2);
        assert_eq!(written["provenance"], "live-record");
        let first = &written["entries"][0];
        assert_eq!(first["plan_sha256"], plan_sha256(&published).unwrap());
        assert_eq!(
            first["applied"],
            serde_json::json!({
                "model": "m",
                "effort": "low",
                "thinking": "off",
                "greedy_applied": true,
                "wire_output_cap": 64,
                "degradations": ["sampling_not_sent"],
                "profile_source": "none",
                "profile_verified": null,
            })
        );
        assert_eq!(first["reasoning_tokens"], 3);
        // The cut-off answer is recorded as it came: empty text, its stop and its usage.
        assert_eq!(first["response"]["text"], "");
        assert_eq!(first["response"]["stop_reason"], "max_tokens");
        assert_eq!(first["response"]["usage"]["input_tokens"], 5);
        assert_eq!(first["response"]["usage"]["output_tokens"], 8);

        // No slot, and a slot the driver never filled, are both written as not captured.
        let path = recorded_file(
            CutOffProvider { publishes: false },
            &[make_req("two"), unpublished.clone()],
        );
        let written: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        for (i, entry) in written["entries"].as_array().unwrap().iter().enumerate() {
            assert_eq!(entry["applied"], "unrecorded:not_captured", "entry {i}");
            assert_eq!(
                entry["reasoning_tokens"],
                serde_json::Value::Null,
                "entry {i}"
            );
        }
        assert_eq!(
            written["entries"][1]["plan_sha256"],
            plan_sha256(&unpublished).unwrap()
        );
    }

    #[test]
    fn cassette_v2_a_mismatched_observation_is_not_recorded() {
        struct Mismatched;
        impl maos_providers::Provider for Mismatched {
            fn complete(
                &self,
                req: &InferenceRequest,
            ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
                req.publish_model_observation(maos_domain::ports::inference::ModelObservation {
                    provider_id: "anthropic".into(),
                    requested_model: "m".into(),
                    returned_model: Some("other".into()),
                    usage: TokenUsage {
                        input_tokens: 0,
                        output_tokens: 0,
                    },
                    applied: Applied::NOT_CAPTURED,
                    reasoning_tokens: None,
                });
                CutOffProvider { publishes: false }.complete(req)
            }
            fn credential_fingerprint(&self) -> u64 {
                0
            }
        }
        let recorder = Arc::new(CassetteRecorder::new(
            write_cassette(&serde_json::json!({})),
            "s".into(),
            "t".into(),
        ));
        let provider = CassetteRecordProvider::new(Arc::new(Mismatched), Arc::clone(&recorder));
        maos_providers::Provider::complete(&provider, &slotted("x", 0.0, 64)).unwrap();
        assert!(recorder.flush().is_err(), "nothing was recorded");
    }

    #[test]
    fn cassette_v2_round_trip_and_plan_drift() {
        let asked = slotted("one", 0.0, 64);
        let path = recorded_file(
            CutOffProvider { publishes: true },
            std::slice::from_ref(&asked),
        );
        let port = CassetteReplayPort::from_file(&path, true).unwrap();
        assert_eq!(
            port.plan_coverage(),
            PlanCoverage {
                recorded: 1,
                unrecorded_v1: 0,
                seed: 0
            }
        );
        let plan = port.recorded_plan(0).unwrap();
        assert_eq!(plan.reasoning_tokens, Some(3));
        assert_eq!(
            plan.applied,
            applied_json(&Applied::Recorded(CUT_OFF_PARAMS()))
        );

        // Each change to what was asked is refused in strict mode, and the entry stays next.
        let mut drifted = vec![slotted("one", 0.5, 64), slotted("one", 0.0, 65)];
        let mut model = asked.clone();
        model.options.model_id = Some("n".into());
        drifted.push(model);
        drifted.push(asked.clone().with_reasoning(
            maos_domain::ports::inference::ReasoningIntent {
                effort: Some(maos_domain::ports::inference::Effort::High),
                ..Default::default()
            },
        ));
        for req in drifted {
            let error = port.complete(req).unwrap_err().to_string();
            assert!(error.contains("plan drift at seq 0"), "{error}");
        }
        // The unchanged request is served, identically to the original answer.
        let replayed = port.complete(asked).unwrap();
        assert_eq!(replayed.text, "");
        assert_eq!(replayed.stop_reason, StopReason::MaxTokens);
        assert_eq!(
            replayed.usage,
            TokenUsage {
                input_tokens: 5,
                output_tokens: 8
            }
        );
        assert_eq!(
            replayed.provider_attribution,
            ProviderAttribution {
                provider_id: "anthropic".into(),
                endpoint_url: "stub://local".into(),
                model_id: Some("m".into()),
            }
        );
    }

    #[test]
    fn replay_serves_sequenced_entries() {
        let path = test_cassette();
        let port = CassetteReplayPort::from_file(&path, false).unwrap();
        let resp = port.complete(make_req("anything")).unwrap();
        assert_eq!(resp.text, "test response");
    }

    #[test]
    fn replay_exhausted_returns_error() {
        let path = test_cassette();
        let port = CassetteReplayPort::from_file(&path, false).unwrap();
        port.complete(make_req("a")).unwrap();
        let err = port.complete(make_req("b")).unwrap_err();
        assert!(matches!(err, InferenceError::ProviderTransport(_)));
    }

    #[test]
    fn strict_mode_rejects_hash_mismatch() {
        let dir = std::env::temp_dir().join("maos-cassette-strict");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("strict.json");
        let data = serde_json::json!({
            "schema_version": "maos.journey.cassette/v1",
            "recorded_at": "2026-06-11T00:00:00Z",
            "model_id": "test",
            "spirit_id": "test",
            "session": "test",
            "entries": [{
                "sequence": 0,
                "prompt_sha256": "aaaa000000000000000000000000000000000000000000000000000000000000",
                "prompt_len": 999,
                "response": {
                    "text": "resp",
                    "stop_reason": "stop_sequence",
                    "usage": {"input_tokens": 1, "output_tokens": 1},
                    "provider_attribution": {
                        "provider_id": "replay",
                        "endpoint_url": "cassette://test"
                    }
                }
            }]
        });
        std::fs::write(&path, serde_json::to_string(&data).unwrap()).unwrap();
        let port = CassetteReplayPort::from_file(&path, true).unwrap();
        let err = port.complete(make_req("wrong prompt")).unwrap_err();
        assert!(matches!(err, InferenceError::ProviderTransport(_)));
    }

    #[test]
    fn cassette_v2_reads_back_every_unrecorded_reason_the_writer_renders() {
        use maos_domain::ports::inference::UnrecordedWhy;
        let req = make_req("p");
        for why in [UnrecordedWhy::NotCaptured, UnrecordedWhy::PreS6Replay] {
            let applied = applied_json(&Applied::Unrecorded { why });
            let mut e = entry("p", Some(&req));
            e["applied"] = applied.clone();
            let port = CassetteReplayPort::from_file(
                &write_cassette(&cassette_of(SCHEMA_V2, None, vec![e])),
                true,
            )
            .unwrap_or_else(|error| panic!("{applied}: {error}"));
            assert_eq!(port.recorded_plan(0).unwrap().applied, applied);
        }
        for refused in [
            "unrecorded:Not_captured",
            "unrecorded:pre-s6",
            "unrecorded:a b",
        ] {
            let mut e = entry("p", Some(&req));
            e["applied"] = refused.into();
            let error = CassetteReplayPort::from_file(
                &write_cassette(&cassette_of(SCHEMA_V2, None, vec![e])),
                true,
            )
            .err()
            .expect("a reason outside lowercase, digits and underscore is refused");
            assert!(error.contains("applied"), "{error}");
        }
    }

    #[test]
    fn cassette_v2_bounds_the_applied_record_and_keeps_diagnostics_fixed() {
        let req = make_req("p");
        let big = "x".repeat(MAX_APPLIED_BYTES);
        for applied in [
            serde_json::json!({ "model": big }),
            serde_json::Value::String(format!("unrecorded:{big}")),
        ] {
            let mut e = entry("p", Some(&req));
            e["applied"] = applied;
            let error = CassetteReplayPort::from_file(
                &write_cassette(&cassette_of(SCHEMA_V2, None, vec![e])),
                true,
            )
            .err()
            .expect("an oversized applied record is refused");
            assert!(
                error.contains("entry 0") && error.contains("applied"),
                "{error}"
            );
            assert!(error.len() < 200, "the value is never echoed");
        }
        let mut within = entry("p", Some(&req));
        within["applied"] = serde_json::json!({ "model": "x".repeat(MAX_APPLIED_BYTES - 64) });
        assert!(CassetteReplayPort::from_file(
            &write_cassette(&cassette_of(SCHEMA_V2, None, vec![within])),
            true
        )
        .is_ok());

        // A malformed supplied prompt hash is never printed back in a drift.
        let secret = "secret-value-never-echoed";
        let mut v1 = entry("p", None);
        v1["prompt_sha256"] = secret.into();
        let strict = CassetteReplayPort::from_file(
            &write_cassette(&cassette_of(SCHEMA_V1, None, vec![v1])),
            true,
        )
        .unwrap();
        let error = strict.complete(make_req("p")).unwrap_err().to_string();
        assert!(error.contains("cassette drift at seq 0"), "{error}");
        assert!(!error.contains(secret), "{error}");
    }

    #[test]
    fn cassette_reader_refuses_a_file_over_the_size_cap() {
        let path = write_cassette(&cassette_of(SCHEMA_V1, None, vec![]));
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(MAX_CASSETTE_BYTES + 1).unwrap();
        for error in [
            CassetteReplayPort::from_file(&path, true).err().unwrap(),
            CassetteReplayProvider::for_workflow(&path).err().unwrap(),
        ] {
            assert!(error.contains("larger than"), "{error}");
        }
        file.set_len(MAX_CASSETTE_BYTES).unwrap();
        let error = CassetteReplayPort::from_file(&path, true).err().unwrap();
        assert!(!error.contains("larger than"), "{error}");
    }

    #[test]
    fn cassette_v2_refuses_a_non_finite_temperature_when_recording_and_comparing() {
        struct Counting(std::sync::atomic::AtomicUsize);
        impl maos_providers::Provider for Counting {
            fn complete(
                &self,
                _: &InferenceRequest,
            ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Err(maos_providers::provider::ProviderError::Serde(
                    "unused".into(),
                ))
            }

            fn credential_fingerprint(&self) -> u64 {
                0
            }
        }
        let dir = std::env::temp_dir().join(format!("maos-cassette-nan-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let recorder = Arc::new(CassetteRecorder::new(
            dir.join("nan.json"),
            "s".into(),
            "s".into(),
        ));
        let inner = Arc::new(Counting(std::sync::atomic::AtomicUsize::new(0)));
        let provider = CassetteRecordProvider::new(inner.clone(), recorder);
        let path = write_cassette(&cassette_of(
            SCHEMA_V2,
            None,
            vec![entry("p", Some(&warm("p", 0.5)))],
        ));
        let replay = CassetteReplayPort::from_file(&path, true).unwrap();
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let error = maos_providers::Provider::complete(&provider, &warm("p", bad))
                .unwrap_err()
                .to_string();
            assert!(error.contains(crate::inference_plan::NON_FINITE_TEMPERATURE));
            let error = replay.complete(warm("p", bad)).unwrap_err().to_string();
            assert!(error.contains(crate::inference_plan::NON_FINITE_TEMPERATURE));
        }
        assert_eq!(inner.0.load(std::sync::atomic::Ordering::SeqCst), 0);
        // The refusal left the cursor in place.
        assert_eq!(replay.complete(warm("p", 0.5)).unwrap().text, "answer");
    }

    #[test]
    fn cassette_served_plan_coverage_counts_only_what_replay_served() {
        let req = make_req("p");
        let port = CassetteReplayPort::from_file(
            &write_cassette(&cassette_of(
                SCHEMA_V2,
                None,
                vec![entry("p", Some(&req)), entry("p", Some(&req))],
            )),
            true,
        )
        .unwrap();
        assert_eq!(port.served_plan_coverage(), PlanCoverage::default());
        port.complete(req.clone()).unwrap();
        assert_eq!(
            port.served_plan_coverage(),
            PlanCoverage {
                recorded: 1,
                ..PlanCoverage::default()
            }
        );
        assert_eq!(port.plan_coverage().recorded, 2);
    }

    /// A driver that answers every request with the same 8-token reply and publishes the
    /// given reasoning count and profile source through the request's slot.
    struct Observing {
        reasoning: Option<u32>,
        profile_source: String,
        refuses_intent: bool,
        calls: std::sync::atomic::AtomicUsize,
    }

    impl Observing {
        fn new(reasoning: Option<u32>) -> Self {
            Self {
                reasoning,
                profile_source: "none".into(),
                refuses_intent: false,
                calls: std::sync::atomic::AtomicUsize::new(0),
            }
        }

        fn calls(&self) -> usize {
            self.calls.load(std::sync::atomic::Ordering::SeqCst)
        }

        fn reply(&self, req: &InferenceRequest) -> InferenceResponse {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let usage = TokenUsage {
                input_tokens: 5,
                output_tokens: 8,
            };
            let mut applied = CUT_OFF_PARAMS();
            applied.profile_source = self.profile_source.clone();
            req.publish_model_observation(maos_domain::ports::inference::ModelObservation {
                provider_id: "anthropic".into(),
                requested_model: "m".into(),
                returned_model: Some("m".into()),
                usage,
                applied: Applied::Recorded(applied),
                reasoning_tokens: self.reasoning,
            });
            InferenceResponse {
                text: "answer".into(),
                stop_reason: StopReason::StopSequence,
                usage,
                provider_attribution: ProviderAttribution {
                    provider_id: "anthropic".into(),
                    endpoint_url: "stub://local".into(),
                    model_id: Some("m".into()),
                },
            }
        }
    }

    impl maos_providers::Provider for Observing {
        fn complete(
            &self,
            req: &InferenceRequest,
        ) -> Result<InferenceResponse, maos_providers::provider::ProviderError> {
            Ok(self.reply(req))
        }

        fn check_intent(
            &self,
            _: &InferenceRequest,
        ) -> Result<(), maos_providers::provider::ProviderError> {
            if self.refuses_intent {
                return Err(maos_providers::provider::ProviderError::Serde(
                    "driver refused".into(),
                ));
            }
            Ok(())
        }

        fn credential_fingerprint(&self) -> u64 {
            7
        }
    }

    impl InferencePort for Observing {
        fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
            Ok(self.reply(&req))
        }
    }

    fn recorder_at(path: &std::path::Path) -> Arc<CassetteRecorder> {
        Arc::new(CassetteRecorder::new(
            path.to_path_buf(),
            "s".into(),
            "t".into(),
        ))
    }

    #[test]
    fn cassette_inconsistent_observation_round_trips_each_valid_count() {
        // The reply bills 8 output tokens.
        for count in [None, Some(0), Some(3), Some(8)] {
            let path = write_cassette(&serde_json::json!({}));
            let recorder = recorder_at(&path);
            let provider =
                CassetteRecordProvider::new(Arc::new(Observing::new(count)), Arc::clone(&recorder));
            maos_providers::Provider::complete(&provider, &slotted("one", 0.0, 64)).unwrap();
            recorder.flush().unwrap();
            let port = CassetteReplayPort::from_file(&path, true).unwrap();
            let plan = port.recorded_plan(0).unwrap();
            assert_eq!(plan.reasoning_tokens, count);
            assert_eq!(
                port.complete(slotted("one", 0.0, 64)).unwrap().text,
                "answer"
            );
        }
    }

    #[test]
    fn cassette_inconsistent_observation_is_refused_without_touching_the_recording() {
        let secret = "reasoning-secret-marker";
        let mut oversize = Observing::new(Some(3));
        oversize.profile_source = secret.repeat(400);
        let drivers: Vec<(&str, Observing)> = vec![
            ("reasoning above output", Observing::new(Some(9))),
            ("applied above its bound", oversize),
        ];
        for (label, bad) in drivers {
            let path = write_cassette(&serde_json::json!({}));
            let recorder = recorder_at(&path);
            let good = CassetteRecordProvider::new(
                Arc::new(Observing::new(Some(8))),
                Arc::clone(&recorder),
            );
            maos_providers::Provider::complete(&good, &slotted("one", 0.0, 64)).unwrap();
            assert_eq!(
                recorder.flush().unwrap(),
                FlushOutcome::Written { entries: 1 }
            );
            let kept = std::fs::read(&path).unwrap();

            let provider = CassetteRecordProvider::new(Arc::new(bad), Arc::clone(&recorder));
            let error = maos_providers::Provider::complete(&provider, &slotted("two", 0.0, 64))
                .unwrap_err()
                .to_string();
            assert_eq!(
                error,
                format!("serde: {INCONSISTENT_OBSERVATION}"),
                "{label}"
            );
            assert!(!error.contains(secret), "{label}");
            // Nothing was appended, so there is nothing new to write and the file is intact.
            assert_eq!(
                recorder.flush().unwrap(),
                FlushOutcome::AlreadyFlushed { entries: 1 },
                "{label}"
            );
            assert_eq!(std::fs::read(&path).unwrap(), kept, "{label}");
            // The reader serves the one recorded entry, then reports exhaustion.
            let port = CassetteReplayPort::from_file(&path, true).unwrap();
            assert_eq!(
                port.complete(slotted("one", 0.0, 64)).unwrap().text,
                "answer"
            );
            assert!(port
                .complete(slotted("two", 0.0, 64))
                .unwrap_err()
                .to_string()
                .contains("exhausted"));
        }
    }

    #[test]
    fn cassette_inconsistent_observation_is_refused_on_the_port_path_too() {
        let path = write_cassette(&serde_json::json!({}));
        let recorder = recorder_at(&path);
        let port = CassetteRecordPort {
            inner: Box::new(Observing::new(Some(9))),
            recorder: Arc::clone(&recorder),
        };
        let error = port.complete(slotted("one", 0.0, 64)).unwrap_err();
        assert!(
            matches!(&error, InferenceError::MalformedResponse(m) if m == INCONSISTENT_OBSERVATION),
            "{error:?}"
        );
        assert!(recorder.flush().is_err(), "nothing was recorded");
    }

    #[test]
    fn cassette_inconsistent_observation_recording_refuses_intent_before_the_driver() {
        let path = write_cassette(&serde_json::json!({}));
        let recorder = recorder_at(&path);
        let mut refusing = Observing::new(None);
        refusing.refuses_intent = true;
        let refusing = Arc::new(refusing);
        let accepting = Arc::new(Observing::new(None));
        let (a, b) = (
            CassetteRecordProvider::new(refusing.clone(), Arc::clone(&recorder)),
            CassetteRecordProvider::new(accepting.clone(), Arc::clone(&recorder)),
        );
        // Providers recording to one file share a fingerprint, which grants no authority.
        assert_eq!(
            maos_providers::Provider::credential_fingerprint(&a),
            maos_providers::Provider::credential_fingerprint(&b)
        );
        let req = slotted("one", 0.0, 64);
        let error = maos_providers::Provider::check_intent(&a, &req)
            .unwrap_err()
            .to_string();
        assert_eq!(error, "serde: driver refused");
        assert!(maos_providers::Provider::check_intent(&b, &req).is_ok());
        // A plan that cannot be written exactly is refused here, before the driver is asked.
        let mut non_finite = slotted("one", 0.0, 64);
        non_finite.options.temperature = Some(f32::NAN);
        let error = maos_providers::Provider::check_intent(&b, &non_finite)
            .unwrap_err()
            .to_string();
        assert!(error.contains(crate::inference_plan::NON_FINITE_TEMPERATURE));
        // A driver that cannot record a request is never asked to complete it.
        for provider in [&a, &b] {
            assert!(maos_providers::Provider::check_recording(provider, &req).is_err());
            assert!(maos_providers::Provider::complete_recorded(provider, &req).is_err());
        }
        assert_eq!((refusing.calls(), accepting.calls()), (0, 0));
        assert!(recorder.flush().is_err(), "nothing was recorded");
    }
}
