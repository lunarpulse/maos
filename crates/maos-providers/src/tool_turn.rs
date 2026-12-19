//! What every vendor's client-tool turn shares: the binding of an artifact to
//! its context, vetting of a request's continuation state, publication of a
//! refusal, the location of an artifact inside a reply body, and the staging
//! of an outcome until the served model has been checked.
//!
//! A vendor module owns its wire: which of a reply's bytes are the artifact,
//! how a held artifact is read back, and how the resumed request is written.
//! Everything here precedes the transport and carries fixed text only.

use std::collections::HashSet;

use maos_domain::ports::continuation::{
    ContinuationClaim, ContinuationEvidence, ContinuationKind, ContinuationOutcome,
    ContinuationRefusal, ContinuationRequest, CredentialGeneration, HeldContinuation, ToolCall,
    ToolDefinition, ToolResult, MAX_CALL_INPUT_BYTES, MAX_RESULT_BYTES, MAX_TURN_CALLS,
    MAX_TURN_RESULT_BYTES,
};
use maos_domain::ports::inference::{InferenceRequest, InferenceResponse, StopReason};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::provider::ProviderError;

pub(crate) const MAX_TOOLS: usize = 128;
const MAX_NAME: usize = 64;
const MAX_ID: usize = 128;
/// The most bytes of one reply's artifact the driver keeps and sends back.
pub(crate) const MAX_CONTENT_BYTES: usize = 1024 * 1024;
/// The most bytes of one reply body a tool turn parses: the artifact limit and
/// room for the envelope around it (ids, usage, model).
const MAX_REPLY_BYTES: usize = MAX_CONTENT_BYTES + 64 * 1024;
/// The most JSON values (containers and elements) one reply may hold.
const MAX_REPLY_VALUES: usize = 64 * 1024;
/// The deepest nesting one reply may hold.
const MAX_REPLY_DEPTH: usize = 64;
/// The stop reason of a billable reply the driver refused as a turn.
pub(crate) const REFUSED_STOP: &str = "continuation_refused";

/// Everything an artifact is bound to, apart from its own bytes.
#[derive(Clone, Copy)]
pub(crate) struct BindingParts<'a> {
    pub provider: &'a str,
    pub endpoint: &'a str,
    pub model: &'a str,
    pub thinking: &'a str,
    /// The resolved reasoning switch or level the request carries, or empty.
    pub setting: &'a str,
    pub api_version: &'a str,
    pub generation: &'a [u8; 16],
    pub principal: &'a str,
    pub task: &'a str,
    pub spirit_pid: u32,
    pub prompt: &'a str,
    pub system: Option<&'a str>,
    pub tools: &'a [ToolDefinition],
}

fn field(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u64).to_be_bytes());
    hasher.update(bytes);
}

impl BindingParts<'_> {
    /// The digest of the whole context. Each part is length-prefixed, so no
    /// two contexts that differ in one part share a digest by concatenation.
    pub(crate) fn digest(&self) -> [u8; 32] {
        let mut hasher = Sha256::new();
        field(&mut hasher, b"maos/continuation-context/1");
        for part in [
            self.provider,
            self.endpoint,
            self.model,
            self.thinking,
            self.setting,
            self.api_version,
            self.principal,
            self.task,
            self.prompt,
        ] {
            field(&mut hasher, part.as_bytes());
        }
        field(&mut hasher, self.generation);
        field(&mut hasher, &self.spirit_pid.to_be_bytes());
        match self.system {
            Some(system) => {
                field(&mut hasher, b"system");
                field(&mut hasher, system.as_bytes());
            }
            None => field(&mut hasher, b"no-system"),
        }
        field(&mut hasher, &(self.tools.len() as u64).to_be_bytes());
        for tool in self.tools {
            field(&mut hasher, tool.name.as_bytes());
            field(&mut hasher, tool.description.as_bytes());
            field(&mut hasher, tool.input_schema.to_string().as_bytes());
        }
        hasher.finalize().into()
    }
}

/// The binding of an artifact: its context and its own evidence.
pub(crate) fn binding(context: &[u8; 32], evidence: &ContinuationEvidence) -> [u8; 32] {
    let mut hasher = Sha256::new();
    field(&mut hasher, b"maos/continuation-held/1");
    field(&mut hasher, context);
    field(&mut hasher, evidence.kind.as_str().as_bytes());
    field(&mut hasher, &evidence.digest);
    field(&mut hasher, &(evidence.len as u64).to_be_bytes());
    hasher.finalize().into()
}

/// A request's vetted continuation state.
pub(crate) struct Vetted {
    pub(crate) context: [u8; 32],
    pub(crate) resumed: bool,
    /// The calls of the held reply, in order; empty on a first turn.
    pub(crate) calls: Vec<ToolCall>,
}

/// The fixed refusal every continuation failure becomes at the driver edge,
/// published with its reason for the host that installed the state.
pub(crate) fn refuse(ctx: &ContinuationRequest, why: ContinuationRefusal) -> ProviderError {
    let presented = ctx.held().is_some();
    ctx.publish(match why {
        ContinuationRefusal::BindingMismatch | ContinuationRefusal::ReplayOnly => {
            ContinuationOutcome::Dropped(why)
        }
        // A presented artifact whose owner or driver identity cannot be
        // established, or that reaches a driver that cannot carry it, is
        // discarded, not merely left unused.
        ContinuationRefusal::OwnerMissing
        | ContinuationRefusal::GenerationUnavailable
        | ContinuationRefusal::ProviderUnsupported
            if presented =>
        {
            ContinuationOutcome::Dropped(why)
        }
        _ => ContinuationOutcome::Refused(why),
    });
    ProviderError::Serde(format!("request refused: continuation {}", why.as_str()))
}

/// Publish the existing typed refusal while reporting only fixed evidence facts.
fn refuse_system(ctx: &ContinuationRequest, provider: &str) -> ProviderError {
    let _ = refuse(ctx, ContinuationRefusal::Malformed);
    let evidence = match provider {
        "openai" => concat!(
            "OpenAI O-01/O-02 generic slots only; O-06/O-09/O-12/O-18 unchanged, ",
            "O-07/O-10/O-13 changed and O-08/O-11/O-14 removed are unknown"
        ),
        "gemini" => concat!(
            "Gemini G-01 generic slot only; G-05/G-06 unchanged, ",
            "G-07 changed and G-08 removed are unknown"
        ),
        "kimi" => concat!(
            "Kimi K-13 initial role only; K-05 generic replay, ",
            "K-06 unchanged, K-07 changed and K-08 removed are unknown"
        ),
        _ => "vendor continuation unsupported",
    };
    ProviderError::Serde(format!(
        "request refused: continuation malformed; continuation evidence is insufficient: {evidence}"
    ))
}

/// Refuse a request that carries continuation state to a driver that cannot
/// carry it, rather than sending the prompt alone as a fresh turn.
pub(crate) fn refuse_unsupported(req: &InferenceRequest) -> Result<(), ProviderError> {
    match req.continuation() {
        Some(ctx) => Err(refuse(ctx, ContinuationRefusal::ProviderUnsupported)),
        None => Ok(()),
    }
}

/// Refuse a recording of a continuation, whose binding a recording would lose.
pub(crate) fn refuse_recording(req: &InferenceRequest) -> Result<(), ProviderError> {
    match req.continuation() {
        Some(ctx) => Err(refuse(ctx, ContinuationRefusal::RecordingUnsupported)),
        None => Ok(()),
    }
}

/// Whether `body` is within the continuation envelope: bounded bytes, nesting
/// and number of values. Measured on the raw bytes in one pass without
/// building anything, so a reply cannot expand into more heap than a turn is
/// allowed before it is refused.
pub(crate) fn within_envelope(body: &[u8]) -> bool {
    if body.len() > MAX_REPLY_BYTES {
        return false;
    }
    let (mut depth, mut values, mut i) = (0usize, 0usize, 0usize);
    while let Some(&byte) = body.get(i) {
        match byte {
            b'"' => match skip_string(body, i) {
                Some(end) => {
                    i = end;
                    continue;
                }
                None => return false,
            },
            b'{' | b'[' => {
                depth += 1;
                values += 1;
                if depth > MAX_REPLY_DEPTH {
                    return false;
                }
            }
            b'}' | b']' => depth = depth.saturating_sub(1),
            b',' => values += 1,
            _ => {}
        }
        if values > MAX_REPLY_VALUES {
            return false;
        }
        i += 1;
    }
    true
}

/// Parse the reply body of a tool turn: within the envelope first, then
/// without repeated member names. A reply outside the envelope is refused
/// before any value is built, so no usage is read from it.
pub(crate) fn parse_reply(body: &[u8], ctx: &ContinuationRequest) -> Result<Value, ProviderError> {
    if !within_envelope(body) {
        return Err(refuse(ctx, ContinuationRefusal::Malformed));
    }
    crate::provider::parse_body(body)
}

/// The arguments of one function call a vendor sent as a string: within the
/// per-call limit, one JSON object without repeated member names. The string
/// itself stays the artifact's own bytes for replay; only this reading is
/// what the host executes.
pub(crate) fn call_arguments(arguments: &str) -> Result<Value, ContinuationRefusal> {
    if arguments.len() > MAX_CALL_INPUT_BYTES {
        return Err(ContinuationRefusal::Malformed);
    }
    match crate::provider::parse_body(arguments.as_bytes()) {
        Ok(value) if value.is_object() => Ok(value),
        _ => Err(ContinuationRefusal::Malformed),
    }
}

/// The one exchange of `ctx`, claimed at the moment it is dispatched; a
/// context that was answered or is already being answered is refused.
pub(crate) fn claim(ctx: &ContinuationRequest) -> Result<ContinuationClaim<'_>, ProviderError> {
    ctx.claim().ok_or_else(|| {
        ProviderError::Serde("request refused: continuation already answered".into())
    })
}

/// A resumed turn whose binding cannot be resolved (an unusable model, a
/// reasoning setting the model refuses) discards its artifact and says so with
/// a fixed typed drop, besides the refusal the caller gets.
pub(crate) fn unresolved<T>(
    req: &InferenceRequest,
    result: Result<T, ProviderError>,
) -> Result<T, ProviderError> {
    if result.is_err() {
        if let Some(ctx) = req.continuation().filter(|ctx| ctx.held().is_some()) {
            ctx.publish(ContinuationOutcome::Dropped(
                ContinuationRefusal::BindingMismatch,
            ));
        }
    }
    result
}

pub(crate) fn valid_name(name: &str) -> bool {
    (1..=MAX_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

pub(crate) fn valid_id(id: &str) -> bool {
    (1..=MAX_ID).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// The calls of one reply, admitted one at a time: documented names and ids,
/// an object argument within the byte limit, distinct ids, at most
/// [`MAX_TURN_CALLS`].
#[derive(Default)]
pub(crate) struct Calls {
    calls: Vec<ToolCall>,
    ids: HashSet<String>,
}

impl Calls {
    pub(crate) fn push(
        &mut self,
        id: &str,
        name: &str,
        input: &Value,
    ) -> Result<(), ContinuationRefusal> {
        if !valid_id(id) || !valid_name(name) || !input.is_object() {
            return Err(ContinuationRefusal::Malformed);
        }
        if self.calls.len() >= MAX_TURN_CALLS || !self.ids.insert(id.to_owned()) {
            return Err(ContinuationRefusal::Malformed);
        }
        // Measured while rendering into a sink that stops at the limit: the
        // argument is copied only once it is admitted.
        if serde_json::to_writer(Limit(0), input).is_err() {
            return Err(ContinuationRefusal::Malformed);
        }
        self.calls.push(ToolCall {
            id: id.to_owned(),
            name: name.to_owned(),
            input: input.clone(),
        });
        Ok(())
    }

    pub(crate) fn into_vec(self) -> Vec<ToolCall> {
        self.calls
    }
}

/// A sink that counts what is written and fails past [`MAX_CALL_INPUT_BYTES`].
struct Limit(usize);

impl std::io::Write for Limit {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 += buf.len();
        if self.0 > MAX_CALL_INPUT_BYTES {
            return Err(std::io::ErrorKind::OutOfMemory.into());
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The driver's identity for binding: what a request is compared against.
pub(crate) struct Driver<'a> {
    pub endpoint: &'a str,
    pub generation: Option<CredentialGeneration>,
}

/// What a vendor says about the turn it is vetting.
pub(crate) struct Surface<'a> {
    pub kind: ContinuationKind,
    pub provider: &'a str,
    pub model: &'a str,
    pub thinking: &'a str,
    pub setting: &'a str,
    pub api_version: &'a str,
    /// Whether this tool-turn surface supports a system prompt.
    pub carries_system: bool,
    /// Whether a tool's input schema is a documented form of this wire.
    pub schema_ok: fn(&Value) -> bool,
}

/// Vet the continuation state of `req`: an owner of this very request, usable
/// tools, and, for a resumed turn, an artifact still bound to this exact
/// context whose reply (`held_calls` reads it) is answered by exactly the
/// results, each within the limits.
pub(crate) fn vet(
    req: &InferenceRequest,
    ctx: &ContinuationRequest,
    driver: &Driver<'_>,
    surface: &Surface<'_>,
    held_calls: impl FnOnce(&[u8]) -> Result<Vec<ToolCall>, ContinuationRefusal>,
) -> Result<Vetted, ProviderError> {
    // One exchange per context: a context that was answered is never sent again.
    if ctx.outcome().is_some() {
        return Err(ProviderError::Serde(
            "request refused: continuation already answered".into(),
        ));
    }
    // The owner is the bearer of this request's token, and the pid the request
    // names is that token's.
    let owner = ctx
        .owner()
        .filter(|owner| {
            owner.is_bearer_of(&req.capability_token) && owner.spirit_pid() == req.spirit_pid
        })
        .ok_or_else(|| refuse(ctx, ContinuationRefusal::OwnerMissing))?;
    let generation = driver
        .generation
        .ok_or_else(|| refuse(ctx, ContinuationRefusal::GenerationUnavailable))?;
    let malformed = || refuse(ctx, ContinuationRefusal::Malformed);
    let tools = ctx.tools();
    let usable = !tools.is_empty()
        && tools.len() <= MAX_TOOLS
        && tools.iter().enumerate().all(|(i, tool)| {
            valid_name(&tool.name)
                && (surface.schema_ok)(&tool.input_schema)
                && !tools[..i].iter().any(|earlier| earlier.name == tool.name)
        });
    if !usable {
        // An artifact presented against tools that cannot be resolved is
        // dropped; an invalid declaration on a first turn is malformed.
        return Err(if ctx.held().is_some() {
            refuse(ctx, ContinuationRefusal::BindingMismatch)
        } else {
            malformed()
        });
    }
    let context = BindingParts {
        provider: surface.provider,
        endpoint: driver.endpoint,
        model: surface.model,
        thinking: surface.thinking,
        setting: surface.setting,
        api_version: surface.api_version,
        generation: generation.bound_bytes(),
        principal: owner.principal(),
        task: owner.task(),
        spirit_pid: owner.spirit_pid(),
        prompt: &req.prompt,
        system: ctx.system(),
        tools,
    }
    .digest();
    let Some(held) = ctx.held() else {
        if !ctx.results().is_empty() {
            return Err(refuse(ctx, ContinuationRefusal::ResultMismatch));
        }
        if ctx.system().is_some() && !surface.carries_system {
            return Err(refuse_system(ctx, surface.provider));
        }
        return Ok(Vetted {
            context,
            resumed: false,
            calls: Vec::new(),
        });
    };
    if held.is_replay_only() {
        return Err(refuse(ctx, ContinuationRefusal::ReplayOnly));
    }
    if held.is_completion() {
        return Err(refuse(ctx, ContinuationRefusal::BindingMismatch));
    }
    if held.kind() != surface.kind || held.binding() != &binding(&context, &held.evidence()) {
        return Err(refuse(ctx, ContinuationRefusal::BindingMismatch));
    }
    if ctx.system().is_some() && !surface.carries_system {
        return Err(refuse_system(ctx, surface.provider));
    }
    // The bytes carry the digest the binding was checked against; they are the
    // artifact this driver produced.
    if held.bytes().len() > MAX_CONTENT_BYTES {
        return Err(malformed());
    }
    let calls = held_calls(held.bytes()).map_err(|why| refuse(ctx, why))?;
    let results = ctx.results();
    let answers = results.len() == calls.len()
        && results
            .iter()
            .zip(&calls)
            .all(|(result, call)| result.tool_use_id == call.id);
    if calls.is_empty() || !answers {
        return Err(refuse(ctx, ContinuationRefusal::ResultMismatch));
    }
    if !results_within_limits(results) {
        return Err(malformed());
    }
    Ok(Vetted {
        context,
        resumed: true,
        calls,
    })
}

/// Each result and all results together stay within the local per-turn bounds.
fn results_within_limits(results: &[ToolResult]) -> bool {
    let mut total = 0usize;
    for result in results {
        if result.content.len() > MAX_RESULT_BYTES {
            return false;
        }
        total = total
            .saturating_add(result.content.len())
            .saturating_add(result.tool_use_id.len());
    }
    total <= MAX_TURN_RESULT_BYTES
}

/// The held artifact of a reply whose own bytes are `raw`.
pub(crate) fn hold(kind: ContinuationKind, raw: &[u8], vetted: &Vetted) -> HeldContinuation {
    let evidence = ContinuationEvidence::of(kind, raw);
    HeldContinuation::new(kind, raw.to_vec(), binding(&vetted.context, &evidence))
}

/// A reply read and not yet published: the response and the outcome that
/// becomes visible to the host only once the served model has been checked.
pub(crate) struct Staged {
    response: InferenceResponse,
    outcome: ContinuationOutcome,
    completion: Option<HeldContinuation>,
}

impl Staged {
    pub(crate) fn new(response: InferenceResponse, outcome: ContinuationOutcome) -> Self {
        Self {
            response,
            outcome,
            completion: None,
        }
    }

    /// A reply whose usage was read but whose artifact could not be kept
    /// whole: billable, with no text, no calls and no handle.
    pub(crate) fn refused(mut response: InferenceResponse, why: ContinuationRefusal) -> Self {
        response.text.clear();
        response.stop_reason = StopReason::ProviderStop(REFUSED_STOP.into());
        Self::new(response, ContinuationOutcome::Refused(why))
    }

    /// Keep the artifact of a final reply beside its answer.
    pub(crate) fn with_completion(mut self, held: HeldContinuation) -> Self {
        self.completion = Some(held);
        self
    }

    /// The output tokens the reply reports, for the checks that must pass
    /// before anything is published.
    pub(crate) fn output_tokens(&self) -> u32 {
        self.response.usage.output_tokens
    }

    /// Check the served model against `requested` and publish. Only an exact
    /// match publishes the staged outcome, and with it any live handle; a
    /// missing or different model publishes a fixed refusal instead, with no
    /// handle, and the response keeps its usage but names no model, so the
    /// returned text reaches no frame. A credential echoed as a model is
    /// dropped first.
    pub(crate) fn settle(
        self,
        ctx: &ContinuationRequest,
        requested: &str,
        credential: &str,
    ) -> Result<InferenceResponse, ProviderError> {
        let Self {
            mut response,
            outcome,
            completion,
        } = self;
        crate::provider::redact_model_credential(&mut response, credential);
        let served = response.provider_attribution.model_id.as_deref();
        let published = if served == Some(requested) {
            // The artifact of a final reply is visible before its outcome is.
            if let Some(held) = completion {
                ctx.publish_completion(held);
            }
            ctx.publish(outcome)
        } else {
            let why = if served.is_none() {
                ContinuationRefusal::ReturnedModelMissing
            } else {
                ContinuationRefusal::ReturnedModelMismatch
            };
            response.provider_attribution.model_id = None;
            ctx.publish(ContinuationOutcome::Refused(why))
        };
        // The exchange was claimed for this call alone: an answer that cannot
        // be published is a failure, never a success paired with another's.
        if published {
            Ok(response)
        } else {
            Err(ProviderError::Serde(
                "request refused: continuation already answered".into(),
            ))
        }
    }

    /// Fail an exchange whose reply was read but whose metadata is not valid,
    /// leaving a fixed refusal and no handle for the host.
    pub(crate) fn reject(ctx: &ContinuationRequest, error: ProviderError) -> ProviderError {
        ctx.publish(ContinuationOutcome::Refused(ContinuationRefusal::Malformed));
        error
    }
}

fn skip_whitespace(bytes: &[u8], mut at: usize) -> usize {
    while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    at
}

/// The index after the string that opens at `at`.
fn skip_string(bytes: &[u8], at: usize) -> Option<usize> {
    let mut i = at + 1;
    while let Some(&byte) = bytes.get(i) {
        match byte {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

/// The index after the JSON value that starts at `at`.
fn skip_value(bytes: &[u8], at: usize) -> Option<usize> {
    match *bytes.get(at)? {
        b'"' => skip_string(bytes, at),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut i = at;
            while let Some(&byte) = bytes.get(i) {
                match byte {
                    b'"' => {
                        i = skip_string(bytes, i)?;
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth = depth.checked_sub(1)?;
                        if depth == 0 {
                            return Some(i + 1);
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            None
        }
        _ => {
            let mut i = at;
            while bytes
                .get(i)
                .is_some_and(|b| !matches!(b, b',' | b'}' | b']') && !b.is_ascii_whitespace())
            {
                i += 1;
            }
            (i > at).then_some(i)
        }
    }
}

/// The bytes of the top-level `key` member of the JSON object `body`, exactly
/// as the vendor sent them (whitespace, member order, escapes and numbers
/// untouched). `body` must already be valid JSON without repeated members; a
/// document this scan cannot follow is `None`.
pub(crate) fn raw_member<'a>(body: &'a [u8], key: &str) -> Option<&'a [u8]> {
    let mut i = skip_whitespace(body, 0);
    if *body.get(i)? != b'{' {
        return None;
    }
    i += 1;
    loop {
        i = skip_whitespace(body, i);
        match *body.get(i)? {
            b',' => {
                i += 1;
                continue;
            }
            b'"' => {}
            _ => return None,
        }
        let key_end = skip_string(body, i)?;
        let member: String = serde_json::from_slice(&body[i..key_end]).ok()?;
        i = skip_whitespace(body, key_end);
        if *body.get(i)? != b':' {
            return None;
        }
        i = skip_whitespace(body, i + 1);
        let end = skip_value(body, i)?;
        if member == key {
            return Some(&body[i..end]);
        }
        i = end;
    }
}

/// The bytes of the first element of the JSON array `array`.
pub(crate) fn raw_first(array: &[u8]) -> Option<&[u8]> {
    let mut i = skip_whitespace(array, 0);
    if *array.get(i)? != b'[' {
        return None;
    }
    i = skip_whitespace(array, i + 1);
    let end = skip_value(array, i)?;
    Some(&array[i..end])
}

/// The bytes between the brackets of the JSON array `array`.
pub(crate) fn raw_inner(array: &[u8]) -> Option<&[u8]> {
    let start = skip_whitespace(array, 0);
    if *array.get(start)? != b'[' {
        return None;
    }
    let end = array.iter().rposition(|b| !b.is_ascii_whitespace())?;
    if end <= start || array[end] != b']' {
        return None;
    }
    Some(&array[start + 1..end])
}

/// Whether `raw` parses to exactly `parsed`: the slice the scan found is the
/// value the typed view read.
pub(crate) fn raw_is(raw: &[u8], parsed: Option<&Value>) -> bool {
    parsed.is_some_and(|parsed| serde_json::from_slice::<Value>(raw).ok().as_ref() == Some(parsed))
}

/// Whether `endpoint` is a plain https origin: no path beyond `/`, and a
/// safe, printable endpoint with no userinfo, query or fragment.
pub(crate) fn https_origin(endpoint: &str) -> bool {
    let Some(rest) = endpoint.strip_prefix("https://") else {
        return false;
    };
    let path = rest.split_once('/').map_or("", |(_, path)| path);
    path.is_empty() && crate::provider::validate_receipt_endpoint(endpoint).is_ok()
}

/// Whether `endpoint` is the plain https origin of the vendor host `host`. Any
/// other origin, a port or a path is not the vendor's.
pub(crate) fn vendor_origin(endpoint: &str, host: &str) -> bool {
    https_origin(endpoint)
        && endpoint["https://".len()..]
            .trim_end_matches('/')
            .eq_ignore_ascii_case(host)
}

/// The deepest nesting of a tool's input schema the drivers admit.
const MAX_SCHEMA_DEPTH: usize = 8;
/// The most values one `enum` lists.
const MAX_ENUM_VALUES: usize = 64;

/// Whether `schema` is a documented JSON Schema object form of a function's
/// parameters: `type` one of object, string, number, integer, boolean or
/// array, with only `description`, `properties`, `required`, `items`, `enum`
/// and the wire's `extra` keys, every `required` name a property, bounded
/// depth. Anything else (references, combinators, unknown keys) is refused.
pub(crate) fn json_schema_ok(schema: &Value, extra: &[&str]) -> bool {
    schema.get("type").and_then(Value::as_str) == Some("object") && schema_node_ok(schema, extra, 0)
}

fn schema_node_ok(node: &Value, extra: &[&str], depth: usize) -> bool {
    let Some(map) = node.as_object() else {
        return false;
    };
    if depth > MAX_SCHEMA_DEPTH {
        return false;
    }
    let known = |key: &str| {
        matches!(
            key,
            "type" | "description" | "properties" | "required" | "items" | "enum"
        ) || extra.contains(&key)
    };
    if !map.keys().all(|key| known(key)) {
        return false;
    }
    let kind = map.get("type").and_then(Value::as_str);
    if !matches!(
        kind,
        Some("object" | "string" | "number" | "integer" | "boolean" | "array")
    ) {
        return false;
    }
    if map.get("description").is_some_and(|d| !d.is_string()) {
        return false;
    }
    if let Some(flag) = map.get("additionalProperties") {
        if !flag.is_boolean() {
            return false;
        }
    }
    if let Some(flag) = map.get("nullable") {
        if !flag.is_boolean() {
            return false;
        }
    }
    if map.get("format").is_some_and(|f| !f.is_string()) {
        return false;
    }
    if let Some(values) = map.get("enum") {
        let Some(values) = values.as_array() else {
            return false;
        };
        if values.len() > MAX_ENUM_VALUES
            || !values
                .iter()
                .all(|v| v.is_string() || v.is_number() || v.is_boolean())
        {
            return false;
        }
    }
    let properties = match map.get("properties") {
        None => None,
        Some(Value::Object(properties)) if kind == Some("object") => Some(properties),
        Some(_) => return false,
    };
    if let Some(properties) = properties {
        if !properties
            .values()
            .all(|child| schema_node_ok(child, extra, depth + 1))
        {
            return false;
        }
    }
    match map.get("required") {
        None => {}
        Some(Value::Array(names)) if kind == Some("object") => {
            let all_properties = names.iter().all(|name| {
                name.as_str()
                    .is_some_and(|name| properties.is_some_and(|p| p.contains_key(name)))
            });
            let distinct = names
                .iter()
                .enumerate()
                .all(|(i, name)| !names[..i].contains(name));
            if !all_properties || !distinct {
                return false;
            }
        }
        Some(_) => return false,
    }
    match map.get("items") {
        None => {}
        Some(items) if kind == Some("array") => {
            if !schema_node_ok(items, extra, depth + 1) {
                return false;
            }
        }
        Some(_) => return false,
    }
    true
}

/// Whether no `required` array anywhere in `node` names a property twice: a repeated entry is
/// not a valid JSON Schema, whatever else a wire admits.
pub(crate) fn required_entries_distinct(node: &Value) -> bool {
    match node {
        Value::Object(map) => map.iter().all(|(key, value)| {
            let distinct = match (key.as_str(), value) {
                ("required", Value::Array(names)) => names
                    .iter()
                    .enumerate()
                    .all(|(i, name)| !names[..i].contains(name)),
                _ => true,
            };
            distinct && required_entries_distinct(value)
        }),
        Value::Array(items) => items.iter().all(required_entries_distinct),
        _ => true,
    }
}

/// Write `value` as compact JSON into `out`.
pub(crate) fn write_json(out: &mut Vec<u8>, value: &Value) -> Result<(), ProviderError> {
    serde_json::to_writer(out, value)
        .map_err(|_| ProviderError::Serde("request body could not be serialized".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use maos_domain::ports::continuation::ToolDefinition;
    use serde_json::json;

    fn tool(name: &str) -> ToolDefinition {
        ToolDefinition {
            name: name.into(),
            description: "d".into(),
            input_schema: json!({"type": "object"}),
        }
    }

    #[test]
    fn system_evidence_gate_preserves_binding_precedence() {
        use maos_domain::invariants::i1::{CapabilityToken, TokenId};
        use maos_domain::ports::continuation::{AuthenticatedScope, OwnerAuthority};
        use maos_domain::ports::inference::InferenceOptions;

        let token = CapabilityToken::new(TokenId([1; 16]), 7, 0, [0; 64]);
        let owner = OwnerAuthority::new(|_| {
            Some(AuthenticatedScope {
                principal: "alice".into(),
                task: "task".into(),
            })
        })
        .owner_of(&token);
        let generation = CredentialGeneration::mint().unwrap();
        let driver = Driver {
            endpoint: "https://test.invalid",
            generation: Some(generation),
        };
        let tools = vec![tool("calendar")];
        let surfaces = [
            crate::openai_tool_turn::surface("gpt-6-sol", "", ""),
            crate::gemini_tool_turn::surface("gemini-3.5-flash-lite", ""),
            crate::kimi_tool_turn::surface("kimi-k3.1-pro", "", ""),
        ];
        for surface in surfaces {
            let original = "SYSTEM-ORIGINAL-SENTINEL";
            let changed = "SYSTEM-CHANGED-SENTINEL";
            let bytes = b"ARTIFACT-SENTINEL";
            let context = BindingParts {
                provider: surface.provider,
                endpoint: driver.endpoint,
                model: surface.model,
                thinking: surface.thinking,
                setting: surface.setting,
                api_version: surface.api_version,
                generation: generation.bound_bytes(),
                principal: "alice",
                task: "task",
                spirit_pid: 7,
                prompt: "question",
                system: Some(original),
                tools: &tools,
            }
            .digest();
            let held = hold(
                surface.kind,
                bytes,
                &Vetted {
                    context,
                    resumed: false,
                    calls: Vec::new(),
                },
            );
            for (system, expected) in [
                (Some(original), ContinuationRefusal::Malformed),
                (Some(changed), ContinuationRefusal::BindingMismatch),
                (None, ContinuationRefusal::BindingMismatch),
            ] {
                let ctx = ContinuationRequest::resumed(
                    owner.clone(),
                    system.map(str::to_owned),
                    tools.clone(),
                    held.clone(),
                    vec![],
                );
                let req = InferenceRequest::new(
                    7,
                    token.clone(),
                    "question".into(),
                    InferenceOptions::default(),
                    None,
                    vec![],
                );
                let err = vet(&req, &ctx, &driver, &surface, |_| {
                    panic!("must not read artifact")
                })
                .err()
                .unwrap();
                let text = format!("{err}");
                assert!(
                    !text.contains(original)
                        && !text.contains(changed)
                        && !text.contains("ARTIFACT-SENTINEL")
                );
                if expected == ContinuationRefusal::Malformed {
                    assert!(
                        text.contains("continuation evidence is insufficient"),
                        "{text}"
                    );
                    assert!(matches!(
                        ctx.outcome(),
                        Some(ContinuationOutcome::Refused(ContinuationRefusal::Malformed))
                    ));
                } else {
                    assert!(matches!(
                        ctx.outcome(),
                        Some(ContinuationOutcome::Dropped(
                            ContinuationRefusal::BindingMismatch
                        ))
                    ));
                }
            }
        }
    }

    /// Each component of the context changes the digest on its own.
    #[test]
    fn each_binding_component_alone_changes_the_context_digest() {
        let tools = [tool("a"), tool("b")];
        let swapped = [tool("b"), tool("a")];
        let fewer = [tool("a")];
        let generation = [1u8; 16];
        let other_generation = [2u8; 16];
        let base = BindingParts {
            provider: "anthropic",
            endpoint: "https://e",
            model: "m",
            thinking: "off",
            setting: "disabled",
            api_version: "2026-10-21",
            generation: &generation,
            principal: "p",
            task: "t",
            spirit_pid: 1,
            prompt: "q",
            system: Some("s"),
            tools: &tools,
        };
        let digest = base.digest();
        assert_eq!(digest, base.digest());
        let changed: Vec<(&str, BindingParts)> = vec![
            (
                "provider",
                BindingParts {
                    provider: "other",
                    ..base
                },
            ),
            (
                "endpoint",
                BindingParts {
                    endpoint: "https://f",
                    ..base
                },
            ),
            ("model", BindingParts { model: "n", ..base }),
            (
                "thinking",
                BindingParts {
                    thinking: "on",
                    ..base
                },
            ),
            (
                "setting",
                BindingParts {
                    setting: "",
                    ..base
                },
            ),
            (
                "version",
                BindingParts {
                    api_version: "2023-06-01",
                    ..base
                },
            ),
            (
                "generation",
                BindingParts {
                    generation: &other_generation,
                    ..base
                },
            ),
            (
                "principal",
                BindingParts {
                    principal: "q",
                    ..base
                },
            ),
            ("task", BindingParts { task: "u", ..base }),
            (
                "pid",
                BindingParts {
                    spirit_pid: 2,
                    ..base
                },
            ),
            (
                "prefix",
                BindingParts {
                    prompt: "r",
                    ..base
                },
            ),
            (
                "system",
                BindingParts {
                    system: Some("t"),
                    ..base
                },
            ),
            (
                "system removed",
                BindingParts {
                    system: None,
                    ..base
                },
            ),
            (
                "tool order",
                BindingParts {
                    tools: &swapped,
                    ..base
                },
            ),
            (
                "tool count",
                BindingParts {
                    tools: &fewer,
                    ..base
                },
            ),
        ];
        for (label, parts) in &changed {
            assert_ne!(parts.digest(), digest, "{label}");
        }
        // No two single changes collide with each other either.
        for (i, (a, left)) in changed.iter().enumerate() {
            for (b, right) in &changed[i + 1..] {
                assert_ne!(left.digest(), right.digest(), "{a} vs {b}");
            }
        }
    }

    /// Length prefixes keep a part boundary from moving between fields.
    #[test]
    fn a_boundary_moved_between_two_parts_is_a_different_context() {
        let generation = [1u8; 16];
        let tools = [tool("a")];
        let base = BindingParts {
            provider: "anthropic",
            endpoint: "ab",
            model: "c",
            thinking: "off",
            setting: "",
            api_version: "v",
            generation: &generation,
            principal: "p",
            task: "t",
            spirit_pid: 1,
            prompt: "q",
            system: None,
            tools: &tools,
        };
        let moved = BindingParts {
            endpoint: "a",
            model: "bc",
            ..base
        };
        assert_ne!(base.digest(), moved.digest());
    }

    /// The artifact's kind, bytes and their order are part of its binding.
    #[test]
    fn a_binding_depends_on_the_artifact_kind_bytes_and_their_order() {
        let context = [9u8; 32];
        let kind = ContinuationKind::AnthropicAssistantContent;
        let one = binding(&context, &ContinuationEvidence::of(kind, b"[1,2]"));
        let other = binding(&context, &ContinuationEvidence::of(kind, b"[2,1]"));
        assert_ne!(one, other);
        assert_ne!(
            one,
            binding(&[8u8; 32], &ContinuationEvidence::of(kind, b"[1,2]"))
        );
        assert_ne!(
            one,
            binding(
                &context,
                &ContinuationEvidence::of(ContinuationKind::OpenAiOutputItems, b"[1,2]")
            )
        );
    }

    /// The scan returns the member's own bytes, however the document spells it.
    #[test]
    fn raw_member_is_the_members_bytes_untouched() {
        let cases: [(&str, Option<&str>); 8] = [
            (r#"{"content":[1,2]}"#, Some("[1,2]")),
            (
                " {\n\"id\" : \"a\\\"}[\" ,\"content\" :\t[ 1 , {\"k\":\"]\\\\\"} ] ,\"z\":1}",
                Some("[ 1 , {\"k\":\"]\\\\\"} ]"),
            ),
            (
                r#"{"cont\u0065nt":[18446744073709551617]}"#,
                Some("[18446744073709551617]"),
            ),
            (
                r#"{"meta":{"content":[9]},"content":[1.0e0,"\u00e9"],"after":true}"#,
                Some(r#"[1.0e0,"\u00e9"]"#),
            ),
            (r#"{"a":1,"b":[{"content":[0]}]}"#, None),
            (r#"{"a":"content"}"#, None),
            ("[1]", None),
            (r#"{"content":[1,2"#, None),
        ];
        for (body, expected) in cases {
            assert_eq!(
                raw_member(body.as_bytes(), "content").map(|raw| std::str::from_utf8(raw).unwrap()),
                expected,
                "{body}"
            );
        }
    }

    #[test]
    fn raw_first_and_raw_inner_keep_the_original_spelling() {
        let array = b" [ {\"a\" : \"]\\\"\"} , 2 ] ";
        assert_eq!(raw_first(array), Some(&b"{\"a\" : \"]\\\"\"}"[..]));
        assert_eq!(raw_inner(array), Some(&b" {\"a\" : \"]\\\"\"} , 2 "[..]));
        assert_eq!(raw_first(b"[]"), None);
        assert_eq!(raw_first(b"{}"), None);
        assert_eq!(raw_inner(b"[1"), None);
        assert_eq!(raw_inner(b"1]"), None);
    }

    #[test]
    fn a_schema_is_admitted_only_in_a_documented_object_form() {
        let ok = json!({
            "type": "object",
            "description": "d",
            "properties": {
                "start": { "type": "string", "description": "x" },
                "kind": { "type": "string", "enum": ["a", "b"] },
                "tags": { "type": "array", "items": { "type": "string" } }
            },
            "required": ["start"]
        });
        assert!(json_schema_ok(&ok, &[]));
        assert!(json_schema_ok(&json!({"type": "object"}), &[]));
        let refused = [
            json!({"type": "string"}),
            json!({"type": "object", "$ref": "#/x"}),
            json!({"type": "object", "oneOf": []}),
            json!({"type": "object", "properties": {"a": {"type": "null"}}}),
            json!({"type": "object", "properties": {"a": {"$ref": "#"}}}),
            json!({"type": "object", "required": ["missing"]}),
            json!({"type": "object", "properties": {"a": {"type": "string"}}, "required": ["a", "a"]}),
            json!({"type": "object", "properties": [], }),
            json!({"type": "object", "additionalProperties": false}),
            json!({"type": "object", "properties": {"a": {"type": "array", "items": 3}}}),
            json!([]),
        ];
        for schema in refused {
            assert!(!json_schema_ok(&schema, &[]), "{schema}");
        }
        assert!(json_schema_ok(
            &json!({"type": "object", "additionalProperties": false}),
            &["additionalProperties"]
        ));
        let mut deep = json!({"type": "string"});
        for _ in 0..12 {
            deep = json!({"type": "object", "properties": {"a": deep}});
        }
        assert!(!json_schema_ok(&deep, &[]));
    }

    #[test]
    fn only_the_vendors_own_plain_origin_is_a_vendor_origin() {
        let host = "api.example.com";
        for ok in ["https://api.example.com", "https://API.example.com/"] {
            assert!(vendor_origin(ok, host), "{ok}");
        }
        for refused in [
            "https://test.invalid",
            "https://a.b.invalid",
            "https://api.example.com.invalid",
            "http://api.example.com",
            "https://api.example.com:8443",
            "https://api.example.com/v1",
            "https://api.example.com.evil.net",
            "https://evil.net/api.example.com",
            "https://user@api.example.com",
            "https://other.example.org",
            "https://invalid.example.org",
            "",
        ] {
            assert!(!vendor_origin(refused, host), "{refused}");
        }
    }

    #[test]
    fn a_repeated_required_entry_is_refused_wherever_it_nests() {
        assert!(required_entries_distinct(
            &json!({"type": "object", "required": ["a", "b"]})
        ));
        assert!(!required_entries_distinct(
            &json!({"type": "object", "required": ["a", "a"]})
        ));
        assert!(!required_entries_distinct(
            &json!({"type": "object", "properties": {"p": {"type": "object", "required": ["x", "x"]}}})
        ));
    }

    #[test]
    fn the_reply_envelope_is_measured_on_the_bytes_before_anything_is_built() {
        assert!(within_envelope(br#"{"a":[1,2,{"b":"]]]]"}],"c":"\"[["}"#));
        // Bytes, nesting and cardinality each have a limit of their own.
        assert!(!within_envelope(&vec![b' '; MAX_REPLY_BYTES + 1]));
        let deep = format!(
            "{}0{}",
            "[".repeat(MAX_REPLY_DEPTH + 1),
            "]".repeat(MAX_REPLY_DEPTH + 1)
        );
        assert!(!within_envelope(deep.as_bytes()));
        let shallow = format!(
            "{}0{}",
            "[".repeat(MAX_REPLY_DEPTH),
            "]".repeat(MAX_REPLY_DEPTH)
        );
        assert!(within_envelope(shallow.as_bytes()));
        let many = format!("[{}0]", "[],".repeat(MAX_REPLY_VALUES));
        assert!(!within_envelope(many.as_bytes()));
        // A string that never ends is not a document the scan can follow.
        assert!(!within_envelope(br#"{"a":"unterminated"#));
    }

    #[test]
    fn call_arguments_are_one_object_without_a_repeated_member() {
        assert!(call_arguments(r#"{"a":1,"b":{"c":2}}"#).is_ok());
        for refused in [
            r#"{"a":1,"a":2}"#,
            r#"{"a":{"b":1,"b":2}}"#,
            "[]",
            "3",
            "{",
            r#"{"a":1} {"b":2}"#,
        ] {
            assert!(call_arguments(refused).is_err(), "{refused}");
        }
        assert!(call_arguments(&format!(
            r#"{{"a":"{}"}}"#,
            "x".repeat(MAX_CALL_INPUT_BYTES)
        ))
        .is_err());
    }

    #[test]
    fn calls_refuse_a_duplicate_id_a_ninth_call_and_an_oversized_argument() {
        let mut calls = Calls::default();
        calls.push("a", "list", &json!({})).unwrap();
        assert!(calls.push("a", "list", &json!({})).is_err());
        assert!(calls.push("b", "bad name", &json!({})).is_err());
        assert!(calls.push("b", "list", &json!([])).is_err());
        let big = json!({ "k": "x".repeat(MAX_CALL_INPUT_BYTES) });
        assert!(calls.push("b", "list", &big).is_err());
        for i in 1..MAX_TURN_CALLS {
            calls.push(&format!("c{i}"), "list", &json!({})).unwrap();
        }
        assert!(calls.push("one-more", "list", &json!({})).is_err());
    }

    #[test]
    fn results_over_a_bound_are_not_within_limits() {
        let result = |content: String| ToolResult {
            tool_use_id: "t".into(),
            content,
            is_error: false,
        };
        assert!(results_within_limits(&[result(
            "x".repeat(MAX_RESULT_BYTES)
        )]));
        assert!(!results_within_limits(&[result(
            "x".repeat(MAX_RESULT_BYTES + 1)
        )]));
        let eight: Vec<ToolResult> = (0..MAX_TURN_CALLS)
            .map(|_| result("x".repeat(MAX_RESULT_BYTES)))
            .collect();
        assert!(!results_within_limits(&eight));
    }
}
