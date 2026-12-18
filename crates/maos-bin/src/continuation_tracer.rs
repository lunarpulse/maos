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
//! principal and task the root bound to it at mint, and nothing else. The pid
//! of both requests is the token's, and the owner is checked again before every
//! operation the model asks for, so a token revoked while the model was
//! answering runs nothing.

use std::sync::Arc;

use maos_domain::invariants::i1::CapabilityToken;
use maos_domain::ports::continuation::{
    AuthenticatedScope, ContinuationEvidence, ContinuationOutcome, ContinuationOwner,
    ContinuationRefusal, ContinuationRequest, HeldContinuation, OwnerAuthority, ToolCall,
    ToolDefinition, ToolResult, MAX_RESULT_BYTES,
};
use maos_domain::ports::inference::{
    InferenceError, InferenceOptions, InferencePort, InferenceRequest,
};
use maos_kernel_core::capability::CapabilityRegistryAdapter;

/// The one tool the tracer offers.
pub const LIST_EVENTS: &str = "list_events";

/// A read-only source of calendar events.
///
/// Every source decides, at the read itself, whether the authenticated owner may see what it
/// holds: there is no owner-agnostic entry point. A source with a single owner checks its
/// configured owner; it never ignores the argument.
///
/// The one required method is the only entry point, so a source that implements nothing, or
/// only an owner-agnostic read, does not compile:
///
/// ```compile_fail
/// use maos_bin::continuation_tracer::EventSource;
///
/// struct Silent;
/// impl EventSource for Silent {}
/// ```
///
/// ```compile_fail
/// use maos_bin::continuation_tracer::EventSource;
///
/// struct Legacy;
/// impl EventSource for Legacy {
///     fn list_events(
///         &self,
///         _query: &serde_json::Value,
///     ) -> Result<serde_json::Value, String> {
///         Ok(serde_json::json!({ "events": [] }))
///     }
/// }
/// ```
///
/// The first snippet fails only for the missing method. The second also declares a method the
/// trait does not have, so it fails for that too. A source that implements the one required
/// method compiles:
///
/// ```
/// use maos_bin::continuation_tracer::{EventSource, EventSourceError};
/// use maos_domain::ports::continuation::ContinuationOwner;
///
/// struct Refusing;
/// impl EventSource for Refusing {
///     fn list_events_as(
///         &self,
///         _owner: &ContinuationOwner,
///         _query: &serde_json::Value,
///     ) -> Result<serde_json::Value, EventSourceError> {
///         Err(EventSourceError::NotAuthorized)
///     }
/// }
/// ```
pub trait EventSource: Send + Sync {
    /// The events matching `query` that `owner` is authorized to read, as the JSON the model
    /// reads, or the failure the model is told about. The tracer has just authenticated
    /// `owner`; the source still makes its own decision and refuses an owner it does not
    /// recognize before it reads anything.
    ///
    /// # Errors
    /// One [`EventSourceError`] kind. The tracer tells the model the kind's fixed message; a
    /// source cannot put the owner, the query or anything it holds into the next request.
    fn list_events_as(
        &self,
        owner: &ContinuationOwner,
        query: &serde_json::Value,
    ) -> Result<serde_json::Value, EventSourceError>;
}

/// Why an [`EventSource`] could not answer. The kinds are closed and carry no data: the text
/// the model is told is chosen by the tracer from the kind alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventSourceError {
    /// The owner may not read what the source holds.
    NotAuthorized,
    /// The source could not be read.
    Unavailable,
    /// The query lacks what the source needs to answer.
    InvalidQuery,
}

impl EventSourceError {
    /// The fixed text the model is told for this kind.
    #[must_use]
    pub const fn wire_text(self) -> &'static str {
        match self {
            Self::NotAuthorized => "not authorized",
            Self::Unavailable => "calendar unavailable",
            Self::InvalidQuery => "start and end are required",
        }
    }
}

/// What the model is told for a call that names an operation the host does not offer.
const UNKNOWN_TOOL: &str = "unknown tool";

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
#[derive(Clone)]
pub struct TurnSpec {
    pub system: Option<String>,
    pub prompt: String,
    pub provider_id: Option<String>,
    /// `None` is the provider's configured default model.
    pub model_id: Option<String>,
    pub max_tokens: u32,
}

impl std::fmt::Debug for TurnSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TurnSpec(..)")
    }
}

/// What a completed tool turn produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnReport {
    pub answer: String,
    /// The operations the calls ran, in order: [`LIST_EVENTS`], or `unknown` for a call that
    /// named anything else and ran nothing. Never a name the model chose.
    pub calls: Vec<String>,
    /// What the held vendor state was, as the journal may know it.
    pub held: ContinuationEvidence,
    /// The state the vendor returned beside the final answer, when it returned any (a signed
    /// final reply): as the journal may know it. It is never sent back.
    pub completion: Option<ContinuationEvidence>,
}

/// Why a tool turn did not complete.
#[derive(Debug)]
pub enum TracerError {
    /// The token carries no authenticated owner; nothing was sent.
    Unauthenticated,
    /// The owner was no longer the authenticated owner of the token when an operation was about
    /// to run; no further operation ran and no result was sent.
    Revoked,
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
    /// continuation context (owner, system prompt, tools). The request's pid is the token's.
    pub fn first_request(
        &self,
        spec: &TurnSpec,
        token: &CapabilityToken,
    ) -> Result<InferenceRequest, TracerError> {
        let owner = self
            .authority
            .owner_of(token)
            .ok_or(TracerError::Unauthenticated)?;
        Ok(self.first_owned(spec, token, owner))
    }

    fn first_owned(
        &self,
        spec: &TurnSpec,
        token: &CapabilityToken,
        owner: ContinuationOwner,
    ) -> InferenceRequest {
        let ctx = ContinuationRequest::first_turn(
            Some(owner),
            spec.system.clone(),
            vec![list_events_tool()],
        );
        self.request(spec, token).with_continuation(ctx)
    }

    fn request(&self, spec: &TurnSpec, token: &CapabilityToken) -> InferenceRequest {
        InferenceRequest::new(
            token.spirit_pid,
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
    pub fn run(&self, spec: &TurnSpec, token: &CapabilityToken) -> Result<TurnReport, TracerError> {
        let owner = self
            .authority
            .owner_of(token)
            .ok_or(TracerError::Unauthenticated)?;
        let first = self.first_owned(spec, token, owner.clone());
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
        // The driver has refused a reply with more calls than a turn may carry, so every
        // call here is within the limits; the owner is re-authenticated before each one.
        let mut results = Vec::with_capacity(calls.len());
        for call in &calls {
            results.push(self.answer(token, &owner, call)?);
        }
        if self.authority.owner_of(token).as_ref() != Some(&owner) {
            return Err(TracerError::Revoked);
        }
        let ctx = ContinuationRequest::resumed(
            Some(owner),
            spec.system.clone(),
            vec![list_events_tool()],
            held.clone(),
            results,
        );
        let second = self.request(spec, token).with_continuation(ctx);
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
            calls: calls.iter().map(operation_label).collect(),
            held: held.evidence(),
            completion: sent
                .continuation()
                .and_then(ContinuationRequest::completion)
                .map(HeldContinuation::evidence),
        })
    }

    /// Run the operation a call names, or say it is unknown. The owner is authenticated again
    /// immediately before the source is read. A failure is the result the model is told about,
    /// not the turn's failure; a result over the per-result limit is told as a failure, never
    /// sent.
    ///
    /// # Errors
    /// [`TracerError::Revoked`] when `owner` is no longer the token's authenticated owner.
    fn answer(
        &self,
        token: &CapabilityToken,
        owner: &ContinuationOwner,
        call: &ToolCall,
    ) -> Result<ToolResult, TracerError> {
        if self.authority.owner_of(token).as_ref() != Some(owner) {
            return Err(TracerError::Revoked);
        }
        let outcome = if call.name == LIST_EVENTS {
            self.events
                .list_events_as(owner, &call.input)
                .map(|value| value.to_string())
                .map_err(EventSourceError::wire_text)
        } else {
            Err(UNKNOWN_TOOL)
        };
        Ok(match outcome {
            Ok(content) if content.len() <= MAX_RESULT_BYTES => ToolResult {
                tool_use_id: call.id.clone(),
                content,
                is_error: false,
            },
            Ok(_) => ToolResult {
                tool_use_id: call.id.clone(),
                content: "result too large".to_owned(),
                is_error: true,
            },
            Err(message) => ToolResult {
                tool_use_id: call.id.clone(),
                content: message.to_owned(),
                is_error: true,
            },
        })
    }
}

/// The label a call is reported under: the host's own operation name, or `unknown`.
fn operation_label(call: &ToolCall) -> String {
    if call.name == LIST_EVENTS {
        LIST_EVENTS.to_owned()
    } else {
        "unknown".to_owned()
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
