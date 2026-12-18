//! The Anthropic client-tool turn: vetting a request's continuation state,
//! projecting it onto the Messages wire and reading the reply back.
//!
//! A reply to a tool-using request keeps its `content` blocks (signed
//! thinking, redacted thinking, text, tool use) as one opaque artifact. The
//! next request sends them back unchanged and in order, immediately followed by
//! one `tool_result` per tool call, with the same tools. The artifact is the
//! reply's own bytes for that array, located in the body without re-encoding;
//! the parsed view serves dispatch only. It is bound to everything it was
//! produced under; any difference discards it and refuses the dependent turn.
//! The outcome of an exchange is staged and published only once the served
//! model has been checked. Every refusal here precedes the transport and
//! carries fixed text only.

use std::collections::HashSet;

use maos_domain::ports::continuation::{
    ContinuationEvidence, ContinuationKind, ContinuationOutcome, ContinuationRefusal,
    ContinuationRequest, CredentialGeneration, HeldContinuation, ToolCall, MAX_CALL_INPUT_BYTES,
    MAX_TURN_BLOCKS, MAX_TURN_CALLS, MAX_TURN_RESULT_BYTES,
};
use maos_domain::ports::inference::{
    InferenceRequest, InferenceResponse, ProviderAttribution, StopReason, ThinkingApplied,
    TokenUsage,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::provider::ProviderError;

const KIND: ContinuationKind = ContinuationKind::AnthropicAssistantContent;
const MAX_TOOLS: usize = 128;
const MAX_NAME: usize = 64;
const MAX_ID: usize = 128;
/// The most bytes of one reply's `content` array the driver keeps and sends back.
const MAX_CONTENT_BYTES: usize = 1024 * 1024;

/// Everything an artifact is bound to, apart from its own bytes.
#[derive(Clone, Copy)]
pub(crate) struct BindingParts<'a> {
    pub provider: &'a str,
    pub endpoint: &'a str,
    pub model: &'a str,
    pub thinking: ThinkingApplied,
    pub off_switch: Option<&'a str>,
    pub api_version: &'a str,
    pub generation: &'a [u8; 16],
    pub principal: &'a str,
    pub task: &'a str,
    pub spirit_pid: u32,
    pub prompt: &'a str,
    pub system: Option<&'a str>,
    pub tools: &'a [maos_domain::ports::continuation::ToolDefinition],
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
            self.thinking.as_str(),
            self.off_switch.unwrap_or(""),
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
fn binding(context: &[u8; 32], evidence: &ContinuationEvidence) -> [u8; 32] {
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
    context: [u8; 32],
    resumed: bool,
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
        // established is discarded, not merely left unused.
        ContinuationRefusal::OwnerMissing | ContinuationRefusal::GenerationUnavailable
            if presented =>
        {
            ContinuationOutcome::Dropped(why)
        }
        _ => ContinuationOutcome::Refused(why),
    });
    ProviderError::Serde(format!("request refused: continuation {}", why.as_str()))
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

fn valid_name(name: &str) -> bool {
    (1..=MAX_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn valid_id(id: &str) -> bool {
    (1..=MAX_ID).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// What a reply's `content` holds, once every block is known and supported.
struct Reply {
    text: String,
    calls: Vec<ToolCall>,
}

/// Read `content`: only `text`, `thinking`, `redacted_thinking` and `tool_use`
/// blocks of the documented shapes, with distinct tool-use ids, within the
/// per-turn limits on blocks, calls and argument bytes. The whole reply is
/// refused on any breach, before any operation could run.
fn read_blocks(content: &[Value]) -> Result<Reply, ContinuationRefusal> {
    if content.is_empty() || content.len() > MAX_TURN_BLOCKS {
        return Err(ContinuationRefusal::Malformed);
    }
    let mut text = String::new();
    let mut calls: Vec<ToolCall> = Vec::new();
    let mut ids: HashSet<&str> = HashSet::new();
    for block in content {
        let str_of = |key: &str| block.get(key).and_then(Value::as_str);
        match str_of("type") {
            Some("text") => text.push_str(str_of("text").ok_or(ContinuationRefusal::Malformed)?),
            Some("thinking") => {
                str_of("thinking").ok_or(ContinuationRefusal::Malformed)?;
                str_of("signature").ok_or(ContinuationRefusal::Malformed)?;
            }
            Some("redacted_thinking") => {
                str_of("data").ok_or(ContinuationRefusal::Malformed)?;
            }
            Some("tool_use") => {
                let (Some(id), Some(name), Some(input)) =
                    (str_of("id"), str_of("name"), block.get("input"))
                else {
                    return Err(ContinuationRefusal::Malformed);
                };
                if !valid_id(id) || !valid_name(name) || !input.is_object() {
                    return Err(ContinuationRefusal::Malformed);
                }
                if calls.len() >= MAX_TURN_CALLS || !ids.insert(id) {
                    return Err(ContinuationRefusal::Malformed);
                }
                match serde_json::to_vec(input) {
                    Ok(rendered) if rendered.len() <= MAX_CALL_INPUT_BYTES => {}
                    _ => return Err(ContinuationRefusal::Malformed),
                }
                calls.push(ToolCall {
                    id: id.to_owned(),
                    name: name.to_owned(),
                    input: input.clone(),
                });
            }
            _ => return Err(ContinuationRefusal::Malformed),
        }
    }
    Ok(Reply { text, calls })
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

/// The bytes of the top-level `content` member of the JSON object `body`,
/// exactly as the vendor sent them (whitespace, member order, escapes and
/// numbers untouched). `body` must already be valid JSON without repeated
/// members; a document this scan cannot follow is `None`.
fn raw_content(body: &[u8]) -> Option<&[u8]> {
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
        let key: String = serde_json::from_slice(&body[i..key_end]).ok()?;
        i = skip_whitespace(body, key_end);
        if *body.get(i)? != b':' {
            return None;
        }
        i = skip_whitespace(body, i + 1);
        let end = skip_value(body, i)?;
        if key == "content" {
            return Some(&body[i..end]);
        }
        i = end;
    }
}

/// The driver's identity for binding: what a request is compared against.
pub(crate) struct Driver<'a> {
    pub endpoint: &'a str,
    pub generation: Option<CredentialGeneration>,
}

/// Vet the continuation state of `req` for `model`: an owner of this very
/// request, usable tools, and, for a resumed turn, an artifact still bound to
/// this exact context and results that answer exactly its tool calls.
pub(crate) fn vet(
    req: &InferenceRequest,
    ctx: &ContinuationRequest,
    driver: &Driver<'_>,
    model: &str,
    thinking: ThinkingApplied,
    off_switch: Option<&str>,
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
    if tools.is_empty() || tools.len() > MAX_TOOLS {
        return Err(malformed());
    }
    for (i, tool) in tools.iter().enumerate() {
        if !valid_name(&tool.name)
            || !tool.input_schema.is_object()
            || tools[..i].iter().any(|earlier| earlier.name == tool.name)
        {
            return Err(malformed());
        }
    }
    let context = BindingParts {
        provider: "anthropic",
        endpoint: driver.endpoint,
        model,
        thinking,
        off_switch,
        api_version: crate::request_plan::API_VERSION,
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
        return Ok(Vetted {
            context,
            resumed: false,
        });
    };
    if held.is_replay_only() {
        return Err(refuse(ctx, ContinuationRefusal::ReplayOnly));
    }
    if held.kind() != KIND || held.binding() != &binding(&context, &held.evidence()) {
        return Err(refuse(ctx, ContinuationRefusal::BindingMismatch));
    }
    // The bytes carry the digest the binding was checked against; they are the
    // content this driver produced.
    if held.bytes().len() > MAX_CONTENT_BYTES {
        return Err(malformed());
    }
    let content: Vec<Value> = serde_json::from_slice(held.bytes()).map_err(|_| malformed())?;
    let reply = read_blocks(&content).map_err(|why| refuse(ctx, why))?;
    let results = ctx.results();
    let answers = results.len() == reply.calls.len()
        && results
            .iter()
            .zip(&reply.calls)
            .all(|(result, call)| result.tool_use_id == call.id);
    if reply.calls.is_empty() || !answers {
        return Err(refuse(ctx, ContinuationRefusal::ResultMismatch));
    }
    let result_bytes = results.iter().fold(0usize, |total, result| {
        total
            .saturating_add(result.content.len())
            .saturating_add(result.tool_use_id.len())
    });
    if result_bytes > MAX_TURN_RESULT_BYTES {
        return Err(malformed());
    }
    Ok(Vetted {
        context,
        resumed: true,
    })
}

/// Add the tool turn to the request `body`: the system prompt, the tools with
/// `auto` choice and, for a resumed turn, the one user message of results. The
/// held assistant message that precedes it is written by [`encode`], from the
/// artifact's own bytes.
pub(crate) fn project(body: &mut Value, ctx: &ContinuationRequest, vetted: &Vetted) {
    if let Some(system) = ctx.system() {
        body["system"] = Value::from(system);
    }
    body["tools"] = Value::Array(
        ctx.tools()
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "input_schema": tool.input_schema,
                })
            })
            .collect(),
    );
    body["tool_choice"] = json!({ "type": "auto" });
    if vetted.resumed {
        let results: Vec<Value> = ctx
            .results()
            .iter()
            .map(|result| {
                let mut block = json!({
                    "type": "tool_result",
                    "tool_use_id": result.tool_use_id,
                    "content": result.content,
                });
                if result.is_error {
                    block["is_error"] = Value::Bool(true);
                }
                block
            })
            .collect();
        let messages = body["messages"]
            .as_array_mut()
            .expect("the request body carries its messages");
        messages.push(json!({ "role": "user", "content": results }));
    }
}

/// The request body as sent. A resumed turn's held content is written between
/// the question and the results from the artifact's own bytes, never re-encoded;
/// everything else is the member-by-member serialization of `body`.
pub(crate) fn encode(
    body: &Value,
    ctx: &ContinuationRequest,
    vetted: &Vetted,
) -> Result<Vec<u8>, ProviderError> {
    let unencodable = || ProviderError::Serde("request body could not be serialized".into());
    let (true, Some(held), Value::Object(members)) = (vetted.resumed, ctx.held(), body) else {
        return serde_json::to_vec(body).map_err(|_| unencodable());
    };
    let mut out = Vec::with_capacity(held.bytes().len() + 1024);
    out.push(b'{');
    for (index, (key, value)) in members.iter().enumerate() {
        if index > 0 {
            out.push(b',');
        }
        serde_json::to_writer(&mut out, key).map_err(|_| unencodable())?;
        out.push(b':');
        if key != "messages" {
            serde_json::to_writer(&mut out, value).map_err(|_| unencodable())?;
            continue;
        }
        let [question, results] = value
            .as_array()
            .map(Vec::as_slice)
            .ok_or_else(unencodable)?
        else {
            return Err(unencodable());
        };
        out.push(b'[');
        serde_json::to_writer(&mut out, question).map_err(|_| unencodable())?;
        out.extend_from_slice(b",{\"content\":");
        out.extend_from_slice(held.bytes());
        out.extend_from_slice(b",\"role\":\"assistant\"},");
        serde_json::to_writer(&mut out, results).map_err(|_| unencodable())?;
        out.push(b']');
    }
    out.push(b'}');
    Ok(out)
}

/// A reply read and not yet published: the response and the outcome that
/// becomes visible to the host only once the served model has been checked.
pub(crate) struct Staged {
    response: InferenceResponse,
    outcome: ContinuationOutcome,
}

impl Staged {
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
    ) -> InferenceResponse {
        let Self {
            mut response,
            outcome,
        } = self;
        crate::provider::redact_model_credential(&mut response, credential);
        let served = response.provider_attribution.model_id.as_deref();
        if served == Some(requested) {
            ctx.publish(outcome);
        } else {
            let why = if served.is_none() {
                ContinuationRefusal::ReturnedModelMissing
            } else {
                ContinuationRefusal::ReturnedModelMismatch
            };
            response.provider_attribution.model_id = None;
            ctx.publish(ContinuationOutcome::Refused(why));
        }
        response
    }
}

/// Read a reply to a continuation request and stage what became of the
/// continuation. A malformed reply is a typed error; a reply that stopped at
/// the output cap, or asked for another tool round after its results were
/// sent, is returned with its usage and staged as refused. `body` is the reply
/// as received and `json` its parse: the held artifact is the `content` slice
/// of `body` itself.
pub(crate) fn read_reply(
    body: &[u8],
    json: &Value,
    endpoint_url: &str,
    ctx: &ContinuationRequest,
    vetted: &Vetted,
) -> Result<Staged, ProviderError> {
    let content = json
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| ProviderError::Serde("missing content array".into()))?;
    let malformed = || refuse(ctx, ContinuationRefusal::Malformed);
    let raw = raw_content(body)
        .filter(|raw| raw.len() <= MAX_CONTENT_BYTES)
        .ok_or_else(malformed)?;
    let reply = read_blocks(content).map_err(|why| refuse(ctx, why))?;
    let stop = json.get("stop_reason").and_then(Value::as_str);
    let usage = json.get("usage");
    let input_tokens = crate::provider::usage_count(usage, "input_tokens")?;
    let output_tokens = crate::provider::usage_count(usage, "output_tokens")?;
    let served = crate::provider::returned_model(json.get("model"))
        .filter(|model| crate::anthropic::is_model_token(model));
    let response = |stop_reason| InferenceResponse {
        text: reply.text.clone(),
        stop_reason,
        usage: TokenUsage {
            input_tokens,
            output_tokens,
        },
        provider_attribution: ProviderAttribution {
            provider_id: "anthropic".into(),
            endpoint_url: endpoint_url.into(),
            model_id: served.clone(),
        },
    };
    let staged = |response, outcome| Ok(Staged { response, outcome });
    match stop {
        Some("max_tokens") => staged(
            response(StopReason::MaxTokens),
            ContinuationOutcome::Refused(ContinuationRefusal::OutputCapped),
        ),
        Some("tool_use") if reply.calls.is_empty() => Err(malformed()),
        Some("tool_use") if vetted.resumed => staged(
            response(StopReason::ProviderStop("tool_use".into())),
            ContinuationOutcome::Refused(ContinuationRefusal::ToolLoop),
        ),
        Some("tool_use") => {
            // The slice is what the parse above read; anything else is refused.
            if serde_json::from_slice::<Value>(raw).ok().as_ref() != json.get("content") {
                return Err(malformed());
            }
            let evidence = ContinuationEvidence::of(KIND, raw);
            let held =
                HeldContinuation::new(KIND, raw.to_vec(), binding(&vetted.context, &evidence));
            staged(
                response(StopReason::ProviderStop("tool_use".into())),
                ContinuationOutcome::ToolUse {
                    calls: reply.calls.clone(),
                    held,
                },
            )
        }
        Some("end_turn" | "stop_sequence") if reply.calls.is_empty() => staged(
            response(StopReason::StopSequence),
            ContinuationOutcome::Completed,
        ),
        _ => Err(malformed()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maos_domain::ports::continuation::ToolDefinition;

    fn tool(name: &str) -> ToolDefinition {
        ToolDefinition {
            name: name.into(),
            description: "d".into(),
            input_schema: json!({"type": "object"}),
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
            thinking: ThinkingApplied::Off,
            off_switch: Some("disabled"),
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
                    thinking: ThinkingApplied::On,
                    ..base
                },
            ),
            (
                "off switch",
                BindingParts {
                    off_switch: None,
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
            thinking: ThinkingApplied::Off,
            off_switch: None,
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

    #[test]
    fn a_binding_depends_on_the_artifact_bytes_and_their_order() {
        let context = [9u8; 32];
        let kind = ContinuationKind::AnthropicAssistantContent;
        let one = binding(&context, &ContinuationEvidence::of(kind, b"[1,2]"));
        let other = binding(&context, &ContinuationEvidence::of(kind, b"[2,1]"));
        assert_ne!(one, other);
        assert_ne!(
            one,
            binding(&[8u8; 32], &ContinuationEvidence::of(kind, b"[1,2]"))
        );
    }
    /// The scan returns the member's own bytes, however the document spells it.
    #[test]
    fn raw_content_is_the_members_bytes_untouched() {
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
                raw_content(body.as_bytes()).map(|raw| std::str::from_utf8(raw).unwrap()),
                expected,
                "{body}"
            );
        }
    }

    /// The assistant message is written from the held bytes, in the position and
    /// key order the serializer gives it, and nothing else moves.
    #[test]
    fn encode_splices_the_held_bytes_where_the_serializer_puts_the_message() {
        let raw = br#"[ {"type" :"text","text":"a\u0062"} ]"#.to_vec();
        let held = HeldContinuation::new(KIND, raw.clone(), [0; 32]);
        let results = vec![maos_domain::ports::continuation::ToolResult {
            tool_use_id: "t1".into(),
            content: "ok".into(),
            is_error: false,
        }];
        let ctx = ContinuationRequest::resumed(None, None, vec![tool("a")], held, results);
        let vetted = Vetted {
            context: [0; 32],
            resumed: true,
        };
        let mut body = json!({"model": "m", "max_tokens": 1,
            "messages": [{"role": "user", "content": "q"}]});
        project(&mut body, &ctx, &vetted);
        let sent = encode(&body, &ctx, &vetted).unwrap();
        let sent = String::from_utf8(sent).unwrap();
        assert!(sent
            .contains(r#"{"content":[ {"type" :"text","text":"a\u0062"} ],"role":"assistant"}"#));
        // Replacing the held bytes by their parse gives exactly the serializer's output.
        let parsed: Value = serde_json::from_slice(&raw).unwrap();
        let mut reference = body.clone();
        let messages = reference["messages"].as_array_mut().unwrap();
        messages.insert(1, json!({"role": "assistant", "content": parsed}));
        let canonical = String::from_utf8(serde_json::to_vec(&reference).unwrap()).unwrap();
        let raw_text = String::from_utf8(raw).unwrap();
        let compact = serde_json::to_string(&parsed).unwrap();
        assert_eq!(sent.replace(&raw_text, &compact), canonical);
        // A first turn is the plain serialization.
        let first = ContinuationRequest::first_turn(None, None, vec![tool("a")]);
        let plain = Vetted {
            context: [0; 32],
            resumed: false,
        };
        assert_eq!(
            encode(&body, &first, &plain).unwrap(),
            serde_json::to_vec(&body).unwrap()
        );
    }
}
