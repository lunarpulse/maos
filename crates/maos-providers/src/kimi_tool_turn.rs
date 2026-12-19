//! The Kimi client-tool turn on non-streaming Chat Completions.
//!
//! A reply to a tool-using request keeps its assistant `message` (nullable or
//! absent `reasoning_content`, nullable `content`, every tool call) as one
//! opaque artifact: the reply's own bytes for that object, located in the body
//! without re-encoding. The next request sends the user message, the artifact
//! unchanged, then one `role:tool` message per call with the matching
//! `tool_call_id`, in call order. Neither reasoning nor empty content is ever
//! assumed. Every refusal precedes the transport and carries fixed text only.
//!
//! Reviewed facts (note `kimi-assistant-message-continuation-2026-12-18.md`;
//! vendor guides at platform.kimi.ai/docs): row 1 the function tool shape and
//! `auto` choice; row 2 the message fields and finish reasons; row 3 the
//! complete assistant message first, then one tool message per call, matched
//! by `tool_call_id`; row 4 `length` is a capped reply; row 6 the documented
//! isolation is of the context cache only, so no account claim is made.
//! K-13 documents the initial role only; K-05 is generic replay and K-06
//! leaves the composite continuation unknown. System prompts remain refused.

use maos_domain::ports::continuation::{
    ContinuationKind, ContinuationOutcome, ContinuationRefusal, ContinuationRequest, ToolCall,
};
use maos_domain::ports::inference::{
    InferenceResponse, ProviderAttribution, StopReason, TokenUsage,
};
use serde_json::{json, Value};

use crate::provider::ProviderError;
use crate::tool_turn::{
    call_arguments, hold, json_schema_ok, raw_first, raw_is, raw_member, write_json, Calls, Staged,
    Surface, Vetted, MAX_CONTENT_BYTES,
};

const KIND: ContinuationKind = ContinuationKind::KimiAssistantMessage;
/// The wire this turn is bound to: Chat Completions, version one.
const API_VERSION: &str = "chat-completions/v1";

fn schema_ok(schema: &Value) -> bool {
    json_schema_ok(schema, &["additionalProperties"])
}

pub(crate) fn surface<'a>(model: &'a str, thinking: &'a str, setting: &'a str) -> Surface<'a> {
    Surface {
        kind: KIND,
        provider: "kimi",
        model,
        thinking,
        setting,
        api_version: API_VERSION,
        carries_system: false,
        schema_ok,
    }
}

/// What an assistant message holds, once it is known and supported.
struct Reply {
    text: String,
    calls: Vec<ToolCall>,
}

/// Read one assistant message: `content` and `reasoning_content` nullable or
/// absent strings, `tool_calls` function calls of the documented shape with
/// distinct ids within the per-turn limits.
fn read_message(message: &Value) -> Result<Reply, ContinuationRefusal> {
    if message.get("role").and_then(Value::as_str) != Some("assistant") {
        return Err(ContinuationRefusal::Malformed);
    }
    let nullable_text = |key: &str| match message.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.as_str())),
        Some(_) => Err(ContinuationRefusal::Malformed),
    };
    let text = nullable_text("content")?.unwrap_or("").to_owned();
    nullable_text("reasoning_content")?;
    let mut calls = Calls::default();
    match message.get("tool_calls") {
        None | Some(Value::Null) => {}
        Some(Value::Array(entries)) => {
            for entry in entries {
                let function = entry.get("function");
                fn str_of<'v>(value: Option<&'v Value>, key: &str) -> Option<&'v str> {
                    value.and_then(|v| v.get(key)).and_then(Value::as_str)
                }
                if entry.get("type").and_then(Value::as_str) != Some("function") {
                    return Err(ContinuationRefusal::Malformed);
                }
                let (Some(id), Some(name), Some(arguments)) = (
                    str_of(Some(entry), "id"),
                    str_of(function, "name"),
                    str_of(function, "arguments"),
                ) else {
                    return Err(ContinuationRefusal::Malformed);
                };
                calls.push(id, name, &call_arguments(arguments)?)?;
            }
        }
        Some(_) => return Err(ContinuationRefusal::Malformed),
    }
    Ok(Reply {
        text,
        calls: calls.into_vec(),
    })
}

/// The calls of the held assistant message.
pub(crate) fn held_calls(bytes: &[u8]) -> Result<Vec<ToolCall>, ContinuationRefusal> {
    let message: Value =
        serde_json::from_slice(bytes).map_err(|_| ContinuationRefusal::Malformed)?;
    read_message(&message).map(|reply| reply.calls)
}

/// Add the tool turn to the request `body`: the tools with `auto` choice and
/// the `messages` list: the user message, and for a resumed turn the matched
/// tool messages after it. The artifact sits between them; [`encode`] writes
/// it from its own bytes.
pub(crate) fn project(body: &mut Value, ctx: &ContinuationRequest, vetted: &Vetted, prompt: &str) {
    body["tools"] = Value::Array(
        ctx.tools()
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.name,
                        "description": tool.description,
                        "parameters": tool.input_schema,
                    },
                })
            })
            .collect(),
    );
    body["tool_choice"] = json!("auto");
    let mut messages = vec![json!({ "role": "user", "content": prompt })];
    if vetted.resumed {
        messages.extend(ctx.results().iter().map(|result| {
            json!({
                "role": "tool",
                "tool_call_id": result.tool_use_id,
                "content": result.content,
            })
        }));
    }
    body["messages"] = Value::Array(messages);
}

/// The request body as sent. A resumed turn's assistant message is written
/// between the user message and the tool messages from the artifact's own
/// bytes, never re-encoded; everything else is the member-by-member
/// serialization of `body`.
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
        write_json(&mut out, &Value::String(key.clone()))?;
        out.push(b':');
        if key != "messages" {
            write_json(&mut out, value)?;
            continue;
        }
        let items = value.as_array().ok_or_else(unencodable)?;
        let (question, results) = items.split_first().ok_or_else(unencodable)?;
        out.push(b'[');
        write_json(&mut out, question)?;
        out.push(b',');
        out.extend_from_slice(held.bytes());
        for result in results {
            out.push(b',');
            write_json(&mut out, result)?;
        }
        out.push(b']');
    }
    out.push(b'}');
    Ok(out)
}

/// Read a reply to a continuation request and stage what became of the
/// continuation. A malformed reply is a typed error; a reply cut off at the
/// output cap, or one that asks for another tool round after its results were
/// sent, is returned with its usage and staged as refused. `body` is the reply
/// as received and `json` its parse: the held artifact is the first choice's
/// `message` slice of `body` itself.
pub(crate) fn read_reply(
    body: &[u8],
    json: &Value,
    endpoint_url: &str,
    vetted: &Vetted,
) -> Result<Staged, ProviderError> {
    let usage = json.get("usage");
    let input_tokens = crate::provider::usage_count(usage, "prompt_tokens")?;
    let output_tokens = crate::provider::usage_count(usage, "completion_tokens")?;
    let served = crate::provider::returned_model(json.get("model"));
    let response = |text: String, stop_reason| InferenceResponse {
        text,
        stop_reason,
        usage: TokenUsage {
            input_tokens,
            output_tokens,
        },
        provider_attribution: ProviderAttribution {
            provider_id: "kimi".into(),
            endpoint_url: endpoint_url.into(),
            model_id: served.clone(),
        },
    };
    // Usage is read; whatever the artifact turns out to be, the exchange is
    // billable and a refusal keeps that usage.
    let refused = |why| Staged::refused(response(String::new(), StopReason::MaxTokens), why);
    staged(body, json, vetted, &response).or_else(|why| Ok(refused(why)))
}

fn staged(
    body: &[u8],
    json: &Value,
    vetted: &Vetted,
    response: &dyn Fn(String, StopReason) -> InferenceResponse,
) -> Result<Staged, ContinuationRefusal> {
    let malformed = || ContinuationRefusal::Malformed;
    let choices = json
        .get("choices")
        .and_then(Value::as_array)
        .filter(|choices| choices.len() == 1)
        .ok_or_else(malformed)?;
    let choice = &choices[0];
    let message = choice.get("message").ok_or_else(malformed)?;
    match choice.get("finish_reason").and_then(Value::as_str) {
        Some("length") => {
            // A cut-off reply keeps its usage; the message may be unfinished.
            let text = message
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            Ok(Staged::new(
                response(text, StopReason::MaxTokens),
                ContinuationOutcome::Refused(ContinuationRefusal::OutputCapped),
            ))
        }
        Some("stop") => {
            let reply = read_message(message)?;
            if !reply.calls.is_empty() {
                return Err(malformed());
            }
            Ok(Staged::new(
                response(reply.text, StopReason::StopSequence),
                ContinuationOutcome::Completed,
            ))
        }
        Some("tool_calls") => {
            // The message is measured on its raw bytes before it is read.
            let raw = raw_member(body, "choices")
                .and_then(raw_first)
                .and_then(|choice| raw_member(choice, "message"))
                .filter(|raw| raw.len() <= MAX_CONTENT_BYTES)
                .ok_or_else(malformed)?;
            let reply = read_message(message)?;
            if reply.calls.is_empty() {
                return Err(malformed());
            }
            let stop = StopReason::ProviderStop("tool_use".into());
            if vetted.resumed {
                return Ok(Staged::new(
                    response(reply.text, stop),
                    ContinuationOutcome::Refused(ContinuationRefusal::ToolLoop),
                ));
            }
            // The slice is what the parse above read; anything else is refused.
            if !raw_is(raw, Some(message)) {
                return Err(malformed());
            }
            Ok(Staged::new(
                response(reply.text, stop),
                ContinuationOutcome::ToolUse {
                    calls: reply.calls,
                    held: hold(KIND, raw, vetted),
                },
            ))
        }
        _ => Err(malformed()),
    }
}
