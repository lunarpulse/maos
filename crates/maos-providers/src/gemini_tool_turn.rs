//! The Gemini Developer API client-tool turn on `generateContent`.
//!
//! A reply to a tool-using request keeps the first candidate's model `content`
//! (ordered parts, every `thoughtSignature` among them) as one opaque
//! artifact: the reply's own bytes for that object, located in the body
//! without re-encoding, and never decoded. The next request sends the user
//! content, the artifact unchanged, then one user content of
//! `functionResponse` parts matching each call's id and name in call order.
//! The first function-call part must carry a signature; parallel calls are
//! contiguous; a call needs its documented `args` object. A final signature is
//! kept when returned, as an owner-bound completion artifact no driver resumes,
//! and never required. Every refusal precedes the transport and carries fixed
//! text only.
//!
//! Reviewed facts (note `gemini-signed-parts-2026-12-18.md`; vendor guides at
//! aistudio.google.com/docs/{function-calling,thought-signatures,thinking}):
//! row 1 the declaration shape and `AUTO` mode; row 2 ordered parts, call ids
//! and the opaque `thoughtSignature`; row 3 the whole model content returned,
//! the first call's signature required, calls before results, results in a
//! `user` content with the call's id and name; row 4 the thinking level is not
//! sent. Rows 5 and 7 describe Vertex only and are not applied to the
//! Developer API, which is why a Vertex endpoint is refused. The generic
//! initial slot G-01 does not establish signed-turn validity; G-05/G-06
//! remain unknown, so system prompts are refused.

use maos_domain::ports::continuation::{
    ContinuationEvidence, ContinuationKind, ContinuationOutcome, ContinuationRefusal,
    ContinuationRequest, HeldContinuation, ToolCall, MAX_TURN_BLOCKS,
};
use maos_domain::ports::inference::{
    InferenceResponse, ProviderAttribution, StopReason, TokenUsage,
};
use serde_json::{json, Value};

use crate::provider::ProviderError;
use crate::tool_turn::{
    binding, hold, json_schema_ok, raw_first, raw_is, raw_member, write_json, Calls, Staged,
    Surface, Vetted, MAX_CONTENT_BYTES,
};

const KIND: ContinuationKind = ContinuationKind::GeminiModelContent;
/// The wire this turn is bound to: the Developer API's `v1beta`.
const API_VERSION: &str = "developer/v1beta";

fn schema_ok(schema: &Value) -> bool {
    json_schema_ok(schema, &["format", "nullable"])
}

pub(crate) fn surface<'a>(model: &'a str, thinking: &'a str) -> Surface<'a> {
    Surface {
        kind: KIND,
        provider: "gemini",
        model,
        thinking,
        setting: "",
        api_version: API_VERSION,
        carries_system: false,
        schema_ok,
    }
}

/// Whether `endpoint` is the Developer API's own plain https origin: no Vertex
/// host, no other compatible endpoint.
pub(crate) fn developer_endpoint(endpoint: &str) -> bool {
    crate::tool_turn::vendor_origin(endpoint, "generativelanguage.googleapis.com")
}

/// What a model content holds, once every part is known and supported.
struct Reply {
    text: String,
    calls: Vec<ToolCall>,
    /// Whether any part carries a thought signature.
    signed: bool,
}

/// Read the model `content`: parts that are text (optionally a thought
/// summary) or a function call, each optionally with a signature; the first
/// call carries a non-empty signature; calls are contiguous. The whole reply is
/// refused on any breach, before any operation could run.
fn read_content(content: &Value) -> Result<Reply, ContinuationRefusal> {
    if content.get("role").and_then(Value::as_str) != Some("model") {
        return Err(ContinuationRefusal::Malformed);
    }
    let parts = content
        .get("parts")
        .and_then(Value::as_array)
        .filter(|parts| (1..=MAX_TURN_BLOCKS).contains(&parts.len()))
        .ok_or(ContinuationRefusal::Malformed)?;
    let mut text = String::new();
    let mut calls = Calls::default();
    let mut seen_call = false;
    let mut call_run_ended = false;
    let mut signed = false;
    for part in parts {
        let map = part.as_object().ok_or(ContinuationRefusal::Malformed)?;
        if !map.keys().all(|key| {
            matches!(
                key.as_str(),
                "text" | "thought" | "thoughtSignature" | "functionCall"
            )
        }) {
            return Err(ContinuationRefusal::Malformed);
        }
        let signature = match map.get("thoughtSignature") {
            None => None,
            Some(Value::String(signature)) if !signature.is_empty() => Some(signature),
            Some(_) => return Err(ContinuationRefusal::Malformed),
        };
        signed |= signature.is_some();
        let thought = match map.get("thought") {
            None => false,
            Some(Value::Bool(flag)) => *flag,
            Some(_) => return Err(ContinuationRefusal::Malformed),
        };
        match (map.get("functionCall"), map.get("text")) {
            (Some(call), None) => {
                if thought || call_run_ended {
                    return Err(ContinuationRefusal::Malformed);
                }
                if !seen_call && signature.is_none() {
                    return Err(ContinuationRefusal::Malformed);
                }
                seen_call = true;
                let str_of = |key: &str| call.get(key).and_then(Value::as_str);
                let (Some(id), Some(name)) = (str_of("id"), str_of("name")) else {
                    return Err(ContinuationRefusal::Malformed);
                };
                let args = call.get("args").ok_or(ContinuationRefusal::Malformed)?;
                calls.push(id, name, args)?;
            }
            (None, Some(Value::String(chunk))) => {
                if seen_call {
                    call_run_ended = true;
                }
                if !thought {
                    text.push_str(chunk);
                }
            }
            _ => return Err(ContinuationRefusal::Malformed),
        }
    }
    Ok(Reply {
        text,
        calls: calls.into_vec(),
        signed,
    })
}

/// The calls of the held model content.
pub(crate) fn held_calls(bytes: &[u8]) -> Result<Vec<ToolCall>, ContinuationRefusal> {
    let content: Value =
        serde_json::from_slice(bytes).map_err(|_| ContinuationRefusal::Malformed)?;
    read_content(&content).map(|reply| reply.calls)
}

/// Add the tool turn to the request `body`: the function declarations, the
/// `AUTO` choice and the `contents` list: the user content, and for a resumed
/// turn the one user content of results after it. The model content sits
/// between them; [`encode`] writes it from its own bytes.
pub(crate) fn project(body: &mut Value, ctx: &ContinuationRequest, vetted: &Vetted, prompt: &str) {
    body["tools"] = json!([{
        "functionDeclarations": ctx.tools().iter().map(|tool| json!({
            "name": tool.name,
            "description": tool.description,
            "parameters": tool.input_schema,
        })).collect::<Vec<_>>(),
    }]);
    body["toolConfig"] = json!({ "functionCallingConfig": { "mode": "AUTO" } });
    let mut contents = vec![json!({ "role": "user", "parts": [{ "text": prompt }] })];
    if vetted.resumed {
        let responses: Vec<Value> = ctx
            .results()
            .iter()
            .zip(&vetted.calls)
            .map(|(result, call)| {
                let key = if result.is_error { "error" } else { "result" };
                json!({
                    "functionResponse": {
                        "name": call.name,
                        "id": call.id,
                        "response": { key: result.content },
                    }
                })
            })
            .collect();
        contents.push(json!({ "role": "user", "parts": responses }));
    }
    body["contents"] = Value::Array(contents);
}

/// The request body as sent. A resumed turn's model content is written between
/// the user content and the results from the artifact's own bytes, never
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
    let mut out = Vec::with_capacity(held.bytes().len() + 1024);
    out.push(b'{');
    for (index, (key, value)) in members.iter().enumerate() {
        if index > 0 {
            out.push(b',');
        }
        write_json(&mut out, &Value::String(key.clone()))?;
        out.push(b':');
        if key != "contents" {
            write_json(&mut out, value)?;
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
        write_json(&mut out, question)?;
        out.push(b',');
        out.extend_from_slice(held.bytes());
        out.push(b',');
        write_json(&mut out, results)?;
        out.push(b']');
    }
    out.push(b'}');
    Ok(out)
}

/// Read a reply to a continuation request and stage what became of the
/// continuation. A malformed reply is a typed error; a reply cut off at the
/// output cap, or one that asks for another tool round after its results were
/// sent, is returned with its usage and staged as refused. `body` is the reply
/// as received and `json` its parse: the held artifact is the first
/// candidate's `content` slice of `body` itself.
pub(crate) fn read_reply(
    body: &[u8],
    json: &Value,
    endpoint_url: &str,
    vetted: &Vetted,
) -> Result<Staged, ProviderError> {
    let usage = json.get("usageMetadata");
    let input_tokens = crate::provider::usage_count(usage, "promptTokenCount")?;
    let output_tokens = crate::gemini::billed_output_tokens(usage)?;
    let served = crate::provider::returned_model(json.get("modelVersion"));
    let response = |text: String, stop_reason| InferenceResponse {
        text,
        stop_reason,
        usage: TokenUsage {
            input_tokens,
            output_tokens,
        },
        provider_attribution: ProviderAttribution {
            provider_id: "gemini".into(),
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
    let candidate = json
        .get("candidates")
        .and_then(Value::as_array)
        .and_then(|candidates| candidates.first())
        .ok_or_else(malformed)?;
    let content_slice = || {
        raw_member(body, "candidates")
            .and_then(raw_first)
            .and_then(|candidate| raw_member(candidate, "content"))
            .filter(|raw| raw.len() <= MAX_CONTENT_BYTES)
            .ok_or_else(malformed)
    };
    match candidate.get("finishReason").and_then(Value::as_str) {
        Some("MAX_TOKENS") => {
            // A cut-off reply keeps its usage; its content may be unfinished.
            let text: String = candidate
                .get("content")
                .and_then(|content| content.get("parts"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|part| part.get("thought").and_then(Value::as_bool) != Some(true))
                .filter_map(|part| part.get("text").and_then(Value::as_str))
                .collect();
            Ok(Staged::new(
                response(text, StopReason::MaxTokens),
                ContinuationOutcome::Refused(ContinuationRefusal::OutputCapped),
            ))
        }
        Some("STOP") => {
            let content = candidate.get("content").ok_or_else(malformed)?;
            // The content is measured on its raw bytes before it is read.
            let raw = content_slice()?;
            let reply = read_content(content)?;
            if reply.calls.is_empty() {
                let staged = Staged::new(
                    response(reply.text, StopReason::StopSequence),
                    ContinuationOutcome::Completed,
                );
                if !reply.signed {
                    return Ok(staged);
                }
                // A final signature is kept beside the answer, never resumable.
                if !raw_is(raw, Some(content)) {
                    return Err(malformed());
                }
                let evidence = ContinuationEvidence::of(KIND, raw);
                return Ok(staged.with_completion(HeldContinuation::completion(
                    KIND,
                    raw.to_vec(),
                    binding(&vetted.context, &evidence),
                )));
            }
            let stop = StopReason::ProviderStop("tool_use".into());
            if vetted.resumed {
                return Ok(Staged::new(
                    response(reply.text, stop),
                    ContinuationOutcome::Refused(ContinuationRefusal::ToolLoop),
                ));
            }
            // The slice is what the parse above read; anything else is refused.
            if !raw_is(raw, Some(content)) {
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
