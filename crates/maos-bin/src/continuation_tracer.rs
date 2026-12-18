//! The first native consumer of a provider tool turn.
//!
//! The tracer drives one client-tool turn through the Inference Port: it asks
//! a question with a read-only `list_events` tool, runs the operation the model
//! asks for, sends the matched result back through the same port and returns
//! the final answer. The opaque vendor state between the two requests stays in
//! the request's continuation context; the prompt the kernel journals is the
//! question alone.
//!
//! Ownership of the state is authenticated by the host: [`registry_authority`]
//! derives the owner from the capability token the registry verifies and the
//! principal and task the root bound to it at mint, and nothing else.

use std::sync::Arc;

use maos_domain::invariants::i1::CapabilityToken;
use maos_domain::ports::continuation::{
    AuthenticatedScope, ContinuationEvidence, ContinuationOutcome, ContinuationRefusal,
    ContinuationRequest, OwnerAuthority, ToolCall, ToolDefinition, ToolResult,
};
use maos_domain::ports::inference::{
    InferenceError, InferenceOptions, InferencePort, InferenceRequest,
};
use maos_kernel_core::capability::CapabilityRegistryAdapter;

/// The one tool the tracer offers.
pub const LIST_EVENTS: &str = "list_events";

/// A read-only source of calendar events.
pub trait EventSource: Send + Sync {
    /// The events matching `query`, as the JSON the model reads, or the
    /// failure the model is told about.
    ///
    /// # Errors
    /// A fixed failure message, sent back to the model as an error result.
    fn list_events(&self, query: &serde_json::Value) -> Result<serde_json::Value, String>;
}

/// The owner authority backed by the kernel's capability registry: a token the
/// registry verifies, with the session principal and the task the root bound to
/// it. A token without both is unauthenticated; the write-target fallback the
/// cost frame uses is never consulted.
pub fn registry_authority(registry: Arc<CapabilityRegistryAdapter>) -> OwnerAuthority {
    OwnerAuthority::new(move |token: &CapabilityToken| {
        registry.recheck(token).ok()?;
        let scope = registry.cost_scope(&token.token_id)?;
        Some(AuthenticatedScope {
            principal: scope.session_principal?,
            task: scope.task_ref?,
        })
    })
}

/// What one tool turn asks.
#[derive(Debug, Clone)]
pub struct TurnSpec {
    pub system: Option<String>,
    pub prompt: String,
    pub provider_id: Option<String>,
    /// `None` is the provider's configured default model.
    pub model_id: Option<String>,
    pub max_tokens: u32,
}

/// What a completed tool turn produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnReport {
    pub answer: String,
    /// The tool calls the model made, in order.
    pub calls: Vec<String>,
    /// What the held vendor state was, as the journal may know it.
    pub held: ContinuationEvidence,
}

/// Why a tool turn did not complete.
#[derive(Debug)]
pub enum TracerError {
    /// The token carries no authenticated owner; nothing was sent.
    Unauthenticated,
    /// The continuation was refused or dropped; the turn did not complete.
    Refused(ContinuationRefusal),
    /// The port failed.
    Port(InferenceError),
    /// The port answered without saying what became of the continuation.
    NoOutcome,
    /// The model answered without asking for the tool.
    NoToolCall,
    /// The final reply carried no answer text.
    EmptyAnswer,
}

/// The tracer: one port, one authority, one event source.
pub struct Tracer {
    port: Arc<dyn InferencePort + Send + Sync>,
    authority: OwnerAuthority,
    events: Arc<dyn EventSource>,
}

fn list_events_tool() -> ToolDefinition {
    ToolDefinition {
        name: LIST_EVENTS.into(),
        description: "List the calendar events between two times. Read only.".into(),
        input_schema: serde_json::json!({
            "type": "object",
            "properties": {
                "start": { "type": "string", "description": "Inclusive start, RFC 3339." },
                "end": { "type": "string", "description": "Exclusive end, RFC 3339." }
            },
            "required": ["start", "end"]
        }),
    }
}

impl Tracer {
    pub fn new(
        port: Arc<dyn InferencePort + Send + Sync>,
        authority: OwnerAuthority,
        events: Arc<dyn EventSource>,
    ) -> Self {
        Self {
            port,
            authority,
            events,
        }
    }

    /// The first request of `spec` for `token`: its prompt, options and the
    /// continuation context (owner, system prompt, tools).
    pub fn first_request(
        &self,
        spec: &TurnSpec,
        pid: u32,
        token: &CapabilityToken,
    ) -> Result<InferenceRequest, TracerError> {
        let owner = self
            .authority
            .owner_of(token)
            .ok_or(TracerError::Unauthenticated)?;
        let ctx = ContinuationRequest::first_turn(
            Some(owner),
            spec.system.clone(),
            vec![list_events_tool()],
        );
        Ok(self.request(spec, pid, token).with_continuation(ctx))
    }

    fn request(&self, spec: &TurnSpec, pid: u32, token: &CapabilityToken) -> InferenceRequest {
        InferenceRequest::new(
            pid,
            token.clone(),
            spec.prompt.clone(),
            InferenceOptions {
                max_tokens: spec.max_tokens,
                temperature: None,
                model_id: spec.model_id.clone(),
            },
            spec.provider_id.clone(),
            Vec::new(),
        )
    }

    /// Complete one tool turn.
    ///
    /// # Errors
    /// [`TracerError`]: a turn that was refused, dropped, cut off or not
    /// answered never reports success.
    pub fn run(
        &self,
        spec: &TurnSpec,
        pid: u32,
        token: &CapabilityToken,
    ) -> Result<TurnReport, TracerError> {
        let first = self.first_request(spec, pid, token)?;
        let sent = first.clone();
        let result = self.port.complete(first);
        let (calls, held) = match outcome_of(&sent, result)?.0 {
            ContinuationOutcome::ToolUse { calls, held } => (calls, held),
            ContinuationOutcome::Completed => return Err(TracerError::NoToolCall),
            ContinuationOutcome::Dropped(why) | ContinuationOutcome::Refused(why) => {
                return Err(TracerError::Refused(why))
            }
            _ => return Err(TracerError::NoOutcome),
        };
        let results: Vec<ToolResult> = calls.iter().map(|call| self.answer(call)).collect();
        let owner = self.authority.owner_of(token);
        let ctx = ContinuationRequest::resumed(
            owner,
            spec.system.clone(),
            vec![list_events_tool()],
            held.clone(),
            results,
        );
        let second = self.request(spec, pid, token).with_continuation(ctx);
        let sent = second.clone();
        let result = self.port.complete(second);
        let (_, response) = outcome_of(&sent, result)?;
        match sent.continuation().and_then(ContinuationRequest::outcome) {
            Some(ContinuationOutcome::Completed) => {}
            Some(ContinuationOutcome::Dropped(why) | ContinuationOutcome::Refused(why)) => {
                return Err(TracerError::Refused(*why))
            }
            _ => return Err(TracerError::NoOutcome),
        }
        let answer = response.text;
        if answer.trim().is_empty() {
            return Err(TracerError::EmptyAnswer);
        }
        Ok(TurnReport {
            answer,
            calls: calls.into_iter().map(|call| call.name).collect(),
            held: held.evidence(),
        })
    }

    /// Run the operation a call names, or say it is unknown. A failure is the
    /// result the model is told about, not the turn's failure.
    fn answer(&self, call: &ToolCall) -> ToolResult {
        let outcome = if call.name == LIST_EVENTS {
            self.events.list_events(&call.input)
        } else {
            Err("unknown tool".to_owned())
        };
        match outcome {
            Ok(value) => ToolResult {
                tool_use_id: call.id.clone(),
                content: value.to_string(),
                is_error: false,
            },
            Err(message) => ToolResult {
                tool_use_id: call.id.clone(),
                content: message,
                is_error: true,
            },
        }
    }
}

/// The published outcome of `sent` beside the response, or the refusal the
/// driver published when the port failed.
fn outcome_of(
    sent: &InferenceRequest,
    result: Result<maos_domain::ports::inference::InferenceResponse, InferenceError>,
) -> Result<
    (
        ContinuationOutcome,
        maos_domain::ports::inference::InferenceResponse,
    ),
    TracerError,
> {
    let published = sent.continuation().and_then(ContinuationRequest::outcome);
    match result {
        Ok(response) => published
            .cloned()
            .map(|outcome| (outcome, response))
            .ok_or(TracerError::NoOutcome),
        Err(error) => match published {
            Some(ContinuationOutcome::Dropped(why) | ContinuationOutcome::Refused(why)) => {
                Err(TracerError::Refused(*why))
            }
            _ => Err(TracerError::Port(error)),
        },
    }
}
