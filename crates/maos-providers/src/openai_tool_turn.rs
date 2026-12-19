//! The OpenAI Responses client-tool turn.
//!
//! A reply to a tool-using request keeps its `output` items (reasoning with its
//! encrypted content when returned, function calls, messages) as one opaque
//! artifact: the reply's own bytes for that array, located in the body without
//! re-encoding. The next request is stateless (`store:false`, no response id):
//! the original input item, the artifact's items unchanged and in order, then
//! one `function_call_output` per call, matched by `call_id` in call order.
//! No item is required: a reply with no reasoning item is as valid as one
//! with it; a present one needs its `id` and a `summary` array (which may be
//! empty), and `encrypted_content` stays optional. Every refusal precedes the
//! transport and carries fixed text only.
//!
//! Reviewed facts (note `openai-responses-continuation-2026-12-18.md`; vendor
//! guides at developers.openai.com/api/docs/guides/{function-calling,reasoning,
//! conversation-state}): row 1 the function tool shape and `auto` choice, with
//! only documented schema keys admitted; row 2 the item kinds and the optional
//! encrypted content (`include` is documented as accepted); row 3 replay of
//! the original input and every output item in order, results matched by
//! `call_id`; row 4 `store:false` and no response id; row 6 parallel calls,
//! kept in call order; row 7 no vendor item limit is documented, so the limits
//! here are local. The tool schema is sent as declared with `strict` omitted:
//! the note's strict-schema detail documents normalization on omission and a
//! possible non-strict fallback, not equivalence to strict mode, so only the
//! documented JSON Schema subset is admitted and no strictness is claimed.
//! Generic initial slots (O-01/O-02) do not establish tool-turn continuation
//! validity; O-06/O-09/O-12/O-18 remain unknown. Refuse system prompts.

use std::collections::HashSet;

use maos_domain::ports::continuation::{
    ContinuationKind, ContinuationOutcome, ContinuationRefusal, ContinuationRequest, ToolCall,
    MAX_TURN_BLOCKS,
};
use maos_domain::ports::inference::{
    InferenceResponse, ProviderAttribution, StopReason, TokenUsage,
};
use serde_json::{json, Value};

use crate::provider::ProviderError;
use crate::tool_turn::{
    call_arguments, hold, json_schema_ok, raw_inner, raw_is, raw_member, write_json, Calls, Staged,
    Surface, Vetted, MAX_CONTENT_BYTES,
};

const KIND: ContinuationKind = ContinuationKind::OpenAiOutputItems;
/// The wire this turn is bound to: REST Responses, version one.
const API_VERSION: &str = "responses/v1";

fn schema_ok(schema: &Value) -> bool {
    json_schema_ok(schema, &["additionalProperties"])
}

pub(crate) fn surface<'a>(model: &'a str, thinking: &'a str, setting: &'a str) -> Surface<'a> {
    Surface {
        kind: KIND,
        provider: "openai",
        model,
        thinking,
        setting,
        api_version: API_VERSION,
        carries_system: false,
        schema_ok,
    }
}

/// What a reply's `output` holds, once every item is known and supported.
struct Reply {
    text: String,
    calls: Vec<ToolCall>,
}

/// Read `output`: only `reasoning`, `function_call` and assistant `message`
/// items of the documented shapes, with distinct call ids, within the per-turn
/// limits. The whole reply is refused on any breach, before any operation
/// could run.
fn read_items(items: &[Value]) -> Result<Reply, ContinuationRefusal> {
    if items.is_empty() || items.len() > MAX_TURN_BLOCKS {
        return Err(ContinuationRefusal::Malformed);
    }
    let mut text = String::new();
    let mut calls = Calls::default();
    let mut reasoning_ids = HashSet::new();
    for item in items {
        let str_of = |key: &str| item.get(key).and_then(Value::as_str);
        match str_of("type") {
            Some("reasoning") => {
                let id = str_of("id").ok_or(ContinuationRefusal::Malformed)?;
                if !reasoning_ids.insert(id) || !item.get("summary").is_some_and(Value::is_array) {
                    return Err(ContinuationRefusal::Malformed);
                }
                if item
                    .get("encrypted_content")
                    .is_some_and(|c| !c.is_string() && !c.is_null())
                {
                    return Err(ContinuationRefusal::Malformed);
                }
            }
            Some("function_call") => {
                let (Some(call_id), Some(name), Some(arguments)) =
                    (str_of("call_id"), str_of("name"), str_of("arguments"))
                else {
                    return Err(ContinuationRefusal::Malformed);
                };
                calls.push(call_id, name, &call_arguments(arguments)?)?;
            }
            Some("message") => {
                if str_of("role") != Some("assistant") {
                    return Err(ContinuationRefusal::Malformed);
                }
                let parts = item
                    .get("content")
                    .and_then(Value::as_array)
                    .ok_or(ContinuationRefusal::Malformed)?;
                for part in parts {
                    if part.get("type").and_then(Value::as_str) != Some("output_text") {
                        return Err(ContinuationRefusal::Malformed);
                    }
                    text.push_str(
                        part.get("text")
                            .and_then(Value::as_str)
                            .ok_or(ContinuationRefusal::Malformed)?,
                    );
                }
            }
            _ => return Err(ContinuationRefusal::Malformed),
        }
    }
    Ok(Reply {
        text,
        calls: calls.into_vec(),
    })
}

/// The calls of the held `output` array.
pub(crate) fn held_calls(bytes: &[u8]) -> Result<Vec<ToolCall>, ContinuationRefusal> {
    let items: Vec<Value> =
        serde_json::from_slice(bytes).map_err(|_| ContinuationRefusal::Malformed)?;
    read_items(&items).map(|reply| reply.calls)
}

/// Add the tool turn to the request `body`: the tools with `auto` choice, the
/// request for encrypted reasoning, and the `input` list: the user item, and
/// for a resumed turn the matched results after it. The artifact's items sit
/// between them; [`encode`] writes them from the artifact's own bytes.
pub(crate) fn project(body: &mut Value, ctx: &ContinuationRequest, vetted: &Vetted, prompt: &str) {
    body["tools"] = Value::Array(
        ctx.tools()
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.input_schema,
                })
            })
            .collect(),
    );
    body["tool_choice"] = json!("auto");
    body["include"] = json!(["reasoning.encrypted_content"]);
    let mut input = vec![json!({ "role": "user", "content": prompt })];
    if vetted.resumed {
        input.extend(ctx.results().iter().map(|result| {
            json!({
                "type": "function_call_output",
                "call_id": result.tool_use_id,
                "output": result.content,
            })
        }));
    }
    body["input"] = Value::Array(input);
}

/// The request body as sent. A resumed turn's held items are written between
/// the user item and the results from the artifact's own bytes, never
/// re-encoded; everything else is the member-by-member serialization of
/// `body`.
pub(crate) fn encode(
    body: &Value,
    ctx: &ContinuationRequest,
    vetted: &Vetted,
) -> Result<Vec<u8>, ProviderError> {
    let unencodable = || ProviderError::Serde("request body could not be serialized".into());
    let (true, Some(held), Value::Object(members)) = (vetted.resumed, ctx.held(), body) else {
        return serde_json::to_vec(body).map_err(|_| unencodable());
    };
    let inner = raw_inner(held.bytes()).ok_or_else(unencodable)?;
    let mut out = Vec::with_capacity(held.bytes().len() + 1024);
    out.push(b'{');
    for (index, (key, value)) in members.iter().enumerate() {
        if index > 0 {
            out.push(b',');
        }
        write_json(&mut out, &Value::String(key.clone()))?;
        out.push(b':');
        if key != "input" {
            write_json(&mut out, value)?;
            continue;
        }
        let items = value.as_array().ok_or_else(unencodable)?;
        let (question, results) = items.split_first().ok_or_else(unencodable)?;
        out.push(b'[');
        write_json(&mut out, question)?;
        out.push(b',');
        out.extend_from_slice(inner);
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
/// as received and `json` its parse: the held artifact is the `output` slice of
/// `body` itself.
pub(crate) fn read_reply(
    body: &[u8],
    json: &Value,
    endpoint_url: &str,
    provider_id: &str,
    vetted: &Vetted,
) -> Result<Staged, ProviderError> {
    let usage = json.get("usage");
    let input_tokens = crate::provider::usage_count(usage, "input_tokens")?;
    let output_tokens = crate::provider::usage_count(usage, "output_tokens")?;
    let served = crate::provider::returned_model(json.get("model"));
    let response = |text: String, stop_reason| InferenceResponse {
        text,
        stop_reason,
        usage: TokenUsage {
            input_tokens,
            output_tokens,
        },
        provider_attribution: ProviderAttribution {
            provider_id: provider_id.into(),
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
    let items = json.get("output").and_then(Value::as_array);
    match json.get("status").and_then(Value::as_str) {
        Some("incomplete") => {
            let capped = json
                .get("incomplete_details")
                .and_then(|d| d.get("reason"))
                .and_then(Value::as_str)
                == Some("max_output_tokens");
            if !capped {
                return Err(malformed());
            }
            // A cut-off reply keeps its usage; what it says is read leniently,
            // since its last item may be unfinished.
            let text: String = items
                .into_iter()
                .flatten()
                .filter(|item| item.get("type").and_then(Value::as_str) == Some("message"))
                .filter_map(|item| item.get("content").and_then(Value::as_array))
                .flatten()
                .filter(|part| part.get("type").and_then(Value::as_str) == Some("output_text"))
                .filter_map(|part| part.get("text").and_then(Value::as_str))
                .collect();
            Ok(Staged::new(
                response(text, StopReason::MaxTokens),
                ContinuationOutcome::Refused(ContinuationRefusal::OutputCapped),
            ))
        }
        Some("completed") => {
            let items = items.ok_or_else(malformed)?;
            let raw = raw_member(body, "output")
                .filter(|raw| raw.len() <= MAX_CONTENT_BYTES)
                .ok_or_else(malformed)?;
            let reply = read_items(items)?;
            if reply.calls.is_empty() {
                if reply.text.is_empty() {
                    return Err(malformed());
                }
                return Ok(Staged::new(
                    response(reply.text, StopReason::StopSequence),
                    ContinuationOutcome::Completed,
                ));
            }
            let stop = StopReason::ProviderStop("tool_use".into());
            if vetted.resumed {
                return Ok(Staged::new(
                    response(reply.text, stop),
                    ContinuationOutcome::Refused(ContinuationRefusal::ToolLoop),
                ));
            }
            // The slice is what the parse above read; anything else is refused.
            if !raw_is(raw, json.get("output")) {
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
