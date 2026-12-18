//! Digest-only replay of a tool turn.
//!
//! A recording of a continuation keeps what a journal may keep of it: the
//! artifact's kind, digest and byte length, never its bytes, a credential or a
//! handle a live driver would accept. Replay hands the tracer a stand-in made
//! from that evidence alone ([`HeldContinuation::replay_only`]); no live driver
//! carries it, so it cannot reach a transport.
//!
//! Each recorded exchange is compared strictly with the request that consumes
//! it: the prompt, the plan digest the cassette format already uses
//! ([`crate::inference_plan::plan_sha256`]), the digest of the tools, system
//! prompt and results, and the evidence of the artifact sent back. A request
//! that differs in any of them fails without advancing the cursor. This
//! harness is in memory: it neither reads nor writes a cassette file.

use std::sync::{Arc, Mutex};

use maos_domain::ports::continuation::{
    ContinuationEvidence, ContinuationOutcome, ContinuationRefusal, ContinuationRequest,
    HeldContinuation, ToolCall,
};
use maos_domain::ports::inference::{
    InferenceError, InferencePort, InferenceRequest, InferenceResponse,
};
use sha2::{Digest, Sha256};

use crate::inference_plan::plan_sha256;

/// The most exchanges a record holds: the two requests of one tool round.
const MAX_ENTRIES: usize = 2;
/// The most bytes of response text and call arguments one entry retains.
const MAX_ENTRY_BYTES: usize = 256 * 1024;

/// What a recorded exchange did with the continuation.
#[derive(Debug, Clone, PartialEq)]
enum Recorded {
    ToolUse {
        calls: Vec<ToolCall>,
        held: ContinuationEvidence,
    },
    Completed,
    /// A billable reply the driver refused as a turn (cut off, a second tool round).
    Refused(ContinuationRefusal),
}

/// One recorded exchange: digests and evidence, never artifact bytes.
#[derive(Clone)]
pub struct ReplayEntry {
    prompt_sha256: String,
    plan_sha256: String,
    context_sha256: String,
    owner_sha256: String,
    sent: Option<ContinuationEvidence>,
    outcome: Recorded,
    response: InferenceResponse,
}

impl std::fmt::Debug for ReplayEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ReplayEntry({})", self.evidence_json())
    }
}

impl ReplayEntry {
    /// The entry as evidence JSON: digests, kind and length only.
    pub fn evidence_json(&self) -> serde_json::Value {
        let held = |evidence: &ContinuationEvidence| {
            serde_json::json!({
                "kind": evidence.kind.as_str(),
                "sha256": evidence.digest_hex(),
                "len": evidence.len,
            })
        };
        let (outcome, produced, refusal) = match &self.outcome {
            Recorded::ToolUse { held: evidence, .. } => ("tool_use", Some(held(evidence)), None),
            Recorded::Completed => ("completed", None, None),
            Recorded::Refused(why) => ("refused", None, Some(why.as_str())),
        };
        serde_json::json!({
            "schema": "maos.continuation.replay/v1",
            "prompt_sha256": self.prompt_sha256,
            "plan_sha256": self.plan_sha256,
            "context_sha256": self.context_sha256,
            "owner_sha256": self.owner_sha256,
            "sent": self.sent.as_ref().map(held),
            "outcome": outcome,
            "refusal": refusal,
            "produced": produced,
        })
    }
}

fn hex_sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// The digest of what a request's continuation sends besides the artifact:
/// the system prompt, the tools and the results. The owner and the artifact
/// are not in it.
fn context_sha256(ctx: &ContinuationRequest) -> String {
    let canonical = serde_json::json!({
        "system": ctx.system(),
        "tools": ctx.tools().iter().map(|tool| serde_json::json!({
            "name": tool.name,
            "description": tool.description,
            "input_schema": tool.input_schema,
        })).collect::<Vec<_>>(),
        "results": ctx.results().iter().map(|result| serde_json::json!({
            "tool_use_id": result.tool_use_id,
            "content": result.content,
            "is_error": result.is_error,
        })).collect::<Vec<_>>(),
    });
    hex_sha256(canonical.to_string().as_bytes())
}

/// The digest of who an exchange belongs to: the provider the request names, the pid and the
/// authenticated principal and task of its owner. `None` for a request with no owner.
fn owner_sha256(req: &InferenceRequest, ctx: &ContinuationRequest) -> Option<String> {
    let owner = ctx.owner()?;
    let mut hasher = Sha256::new();
    for part in [
        req.provider_id.as_deref().unwrap_or("").as_bytes(),
        &req.spirit_pid.to_be_bytes(),
        owner.principal().as_bytes(),
        owner.task().as_bytes(),
    ] {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part);
    }
    Some(hex::encode(hasher.finalize()))
}

/// The bytes an entry retains beyond digests: the response text and the call arguments.
fn retained_bytes(calls: &[ToolCall], response: &InferenceResponse) -> usize {
    calls.iter().fold(response.text.len(), |total, call| {
        total
            .saturating_add(call.id.len())
            .saturating_add(call.name.len())
            .saturating_add(call.input.to_string().len())
    })
}

/// The entry of one exchange, or `None` when it cannot be kept whole: no owner, no outcome, an
/// outcome this harness does not know, or more retained text than an entry may hold.
fn entry_of(sent: &InferenceRequest, response: &InferenceResponse) -> Option<ReplayEntry> {
    let ctx = sent.continuation()?;
    let outcome = match ctx.outcome()? {
        ContinuationOutcome::ToolUse { calls, held } => Recorded::ToolUse {
            calls: calls.clone(),
            held: held.evidence(),
        },
        ContinuationOutcome::Completed => Recorded::Completed,
        ContinuationOutcome::Refused(why) => Recorded::Refused(*why),
        _ => return None,
    };
    let retained = match &outcome {
        Recorded::ToolUse { calls, .. } => retained_bytes(calls, response),
        _ => retained_bytes(&[], response),
    };
    if retained > MAX_ENTRY_BYTES {
        return None;
    }
    Some(ReplayEntry {
        prompt_sha256: hex_sha256(sent.prompt.as_bytes()),
        plan_sha256: plan_sha256(sent).ok()?,
        context_sha256: context_sha256(ctx),
        owner_sha256: owner_sha256(sent, ctx)?,
        sent: ctx.held().map(HeldContinuation::evidence),
        outcome,
        response: response.clone(),
    })
}

#[derive(Default)]
struct Record {
    entries: Vec<ReplayEntry>,
    /// An exchange went through that the record could not keep whole.
    incomplete: bool,
}

/// The record is not the whole turn: an exchange it could not keep went through, so replaying it
/// would drift from the live turn.
#[derive(Debug, PartialEq, Eq)]
pub struct RecordIncomplete;

/// Records the exchanges that pass through `inner`, as evidence only.
pub struct ContinuationRecorder {
    inner: Arc<dyn InferencePort + Send + Sync>,
    record: Mutex<Record>,
}

impl ContinuationRecorder {
    pub fn new(inner: Arc<dyn InferencePort + Send + Sync>) -> Self {
        Self {
            inner,
            record: Mutex::new(Record::default()),
        }
    }

    /// Hand over the recorded exchanges, oldest first, and start an empty record.
    ///
    /// # Errors
    /// [`RecordIncomplete`] when an exchange went through that could not be kept.
    pub fn finish(&self) -> Result<Vec<ReplayEntry>, RecordIncomplete> {
        let record = std::mem::take(&mut *self.record.lock().unwrap_or_else(|e| e.into_inner()));
        if record.incomplete {
            Err(RecordIncomplete)
        } else {
            Ok(record.entries)
        }
    }
}

impl InferencePort for ContinuationRecorder {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        // A full record refuses before the exchange is spent.
        if self
            .record
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .len()
            >= MAX_ENTRIES
        {
            return Err(InferenceError::MalformedResponse(
                "continuation recorder: full".into(),
            ));
        }
        let sent = req.clone();
        let response = self.inner.complete(req)?;
        let entry = entry_of(&sent, &response);
        let mut record = self.record.lock().unwrap_or_else(|e| e.into_inner());
        match entry {
            Some(entry) => record.entries.push(entry),
            // Billable, returned, and not kept: the record says so instead of going quiet.
            None => record.incomplete = true,
        }
        Ok(response)
    }
}

/// Serves recorded exchanges in order, strictly.
pub struct ContinuationReplayPort {
    entries: Vec<ReplayEntry>,
    cursor: Mutex<usize>,
}

impl ContinuationReplayPort {
    pub fn new(entries: Vec<ReplayEntry>) -> Self {
        Self {
            entries,
            cursor: Mutex::new(0),
        }
    }

    /// How many recorded exchanges have been served.
    pub fn served(&self) -> usize {
        *self.cursor.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn drift(seq: usize, what: &str) -> InferenceError {
    InferenceError::MalformedResponse(format!("continuation replay drift at seq {seq}: {what}"))
}

impl InferencePort for ContinuationReplayPort {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        let Some(ctx) = req.continuation() else {
            return Err(InferenceError::MalformedResponse(
                "continuation replay: the request carries no continuation".into(),
            ));
        };
        let mut cursor = self.cursor.lock().unwrap_or_else(|e| e.into_inner());
        let seq = *cursor;
        let Some(entry) = self.entries.get(seq) else {
            return Err(InferenceError::MalformedResponse(
                "continuation replay: exhausted".into(),
            ));
        };
        if entry.prompt_sha256 != hex_sha256(req.prompt.as_bytes()) {
            return Err(drift(seq, "prompt"));
        }
        let plan = plan_sha256(&req)
            .map_err(|refusal| InferenceError::MalformedResponse(refusal.into()))?;
        if entry.plan_sha256 != plan {
            return Err(drift(seq, "plan"));
        }
        if entry.context_sha256 != context_sha256(ctx) {
            return Err(drift(seq, "context"));
        }
        if entry.sent != ctx.held().map(HeldContinuation::evidence) {
            return Err(drift(seq, "continuation evidence"));
        }
        if owner_sha256(&req, ctx).as_deref() != Some(entry.owner_sha256.as_str()) {
            return Err(drift(seq, "owner"));
        }
        let published = ctx.publish(match &entry.outcome {
            Recorded::ToolUse { calls, held } => ContinuationOutcome::ToolUse {
                calls: calls.clone(),
                held: HeldContinuation::replay_only(*held),
            },
            Recorded::Completed => ContinuationOutcome::Completed,
            Recorded::Refused(why) => ContinuationOutcome::Refused(*why),
        });
        // A context answers once: an already-answered one is neither served nor advanced.
        if !published {
            return Err(drift(seq, "context already answered"));
        }
        *cursor = seq + 1;
        Ok(entry.response.clone())
    }
}
