//! The Anthropic client-tool turn: projecting a request's continuation state
//! onto the Messages wire and reading the reply back.
//!
//! A reply to a tool-using request keeps its `content` blocks (signed
//! thinking, redacted thinking, text, tool use) as one opaque artifact. The
//! next request sends them back unchanged and in order, immediately followed by
//! one `tool_result` per tool call, with the same tools. The artifact is the
//! reply's own bytes for that array, located in the body without re-encoding;
//! the parsed view serves dispatch only. Binding, vetting and staging are the
//! ones every vendor shares ([`crate::tool_turn`]).

use maos_domain::ports::continuation::{
    ContinuationKind, ContinuationOutcome, ContinuationRefusal, ContinuationRequest, ToolCall,
    MAX_TURN_BLOCKS,
};
use maos_domain::ports::inference::{
    InferenceResponse, ProviderAttribution, StopReason, ThinkingApplied, TokenUsage,
};
use serde_json::{json, Value};

use crate::provider::ProviderError;
use crate::tool_turn::{hold, raw_is, raw_member, refuse, Calls, Staged, Surface, Vetted};

const KIND: ContinuationKind = ContinuationKind::AnthropicAssistantContent;

fn schema_ok(schema: &Value) -> bool {
    schema.is_object() && crate::tool_turn::required_entries_distinct(schema)
}

pub(crate) fn surface<'a>(
    model: &'a str,
    thinking: ThinkingApplied,
    off_switch: Option<&'a str>,
) -> Surface<'a> {
    Surface {
        kind: KIND,
        provider: "anthropic",
        model,
        thinking: thinking.as_str(),
        setting: off_switch.unwrap_or(""),
        api_version: crate::request_plan::API_VERSION,
        carries_system: true,
        schema_ok,
    }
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
    let mut calls = Calls::default();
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
                calls.push(id, name, input)?;
            }
            _ => return Err(ContinuationRefusal::Malformed),
        }
    }
    Ok(Reply {
        text,
        calls: calls.into_vec(),
    })
}

/// The calls of the held `content` array.
pub(crate) fn held_calls(bytes: &[u8]) -> Result<Vec<ToolCall>, ContinuationRefusal> {
    let content: Vec<Value> =
        serde_json::from_slice(bytes).map_err(|_| ContinuationRefusal::Malformed)?;
    read_blocks(&content).map(|reply| reply.calls)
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
    let raw = raw_member(body, "content")
        .filter(|raw| raw.len() <= crate::tool_turn::MAX_CONTENT_BYTES)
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
    let staged = |response, outcome| Ok(Staged::new(response, outcome));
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
            if !raw_is(raw, json.get("content")) {
                return Err(malformed());
            }
            staged(
                response(StopReason::ProviderStop("tool_use".into())),
                ContinuationOutcome::ToolUse {
                    calls: reply.calls.clone(),
                    held: hold(KIND, raw, vetted),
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
    use maos_domain::ports::continuation::{HeldContinuation, ToolDefinition};

    fn tool(name: &str) -> ToolDefinition {
        ToolDefinition {
            name: name.into(),
            description: "d".into(),
            input_schema: json!({"type": "object"}),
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
            calls: Vec::new(),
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
            calls: Vec::new(),
        };
        assert_eq!(
            encode(&body, &first, &plain).unwrap(),
            serde_json::to_vec(&body).unwrap()
        );
    }
}
