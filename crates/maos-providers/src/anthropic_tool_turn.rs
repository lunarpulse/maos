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

/// What a reply that read cleanly came to: its text and stop, and the outcome
/// for the continuation.
struct Turn {
    text: String,
    stop: StopReason,
    outcome: ContinuationOutcome,
}

/// Read a reply to a continuation request and stage what became of the
/// continuation. A reply that stopped at the output cap, or asked for another
/// tool round after its results were sent, is returned with its usage and
/// staged as refused. A reply whose content cannot be kept whole is billable
/// too when its usage is valid: it is returned with that usage, no text, no
/// calls and no handle, staged as refused; without valid usage it is a typed
/// error. `body` is the reply as received and `json` its parse: the held
/// artifact is the `content` slice of `body` itself.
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
    let usage = json.get("usage");
    let counts = crate::provider::usage_count(usage, "input_tokens").and_then(|input_tokens| {
        crate::provider::usage_count(usage, "output_tokens").map(|output_tokens| TokenUsage {
            input_tokens,
            output_tokens,
        })
    });
    let served = crate::provider::returned_model(json.get("model"))
        .filter(|model| crate::anthropic::is_model_token(model));
    let response = |usage, text, stop_reason| InferenceResponse {
        text,
        stop_reason,
        usage,
        provider_attribution: ProviderAttribution {
            provider_id: "anthropic".into(),
            endpoint_url: endpoint_url.into(),
            model_id: served.clone(),
        },
    };
    match (stage(body, json, content, vetted), counts) {
        (Ok(turn), Ok(usage)) => Ok(Staged::new(
            response(usage, turn.text, turn.stop),
            turn.outcome,
        )),
        (Ok(_), Err(unbilled)) => Err(Staged::reject(ctx, unbilled)),
        // Usage is read: whatever the artifact turns out to be, the exchange is
        // billable and a refusal keeps that usage.
        (Err(why), Ok(usage)) => Ok(Staged::refused(
            response(usage, String::new(), StopReason::MaxTokens),
            why,
        )),
        (Err(why), Err(_)) => Err(refuse(ctx, why)),
    }
}

/// The reply's content, stop and calls read into what became of the turn, or
/// the reason it cannot be kept whole.
fn stage(
    body: &[u8],
    json: &Value,
    content: &[Value],
    vetted: &Vetted,
) -> Result<Turn, ContinuationRefusal> {
    let malformed = || ContinuationRefusal::Malformed;
    let raw = raw_member(body, "content")
        .filter(|raw| raw.len() <= crate::tool_turn::MAX_CONTENT_BYTES)
        .ok_or_else(malformed)?;
    let reply = read_blocks(content)?;
    let turn = |text, stop, outcome| Turn {
        text,
        stop,
        outcome,
    };
    match json.get("stop_reason").and_then(Value::as_str) {
        Some("max_tokens") => Ok(turn(
            reply.text,
            StopReason::MaxTokens,
            ContinuationOutcome::Refused(ContinuationRefusal::OutputCapped),
        )),
        Some("tool_use") if reply.calls.is_empty() => Err(malformed()),
        Some("tool_use") if vetted.resumed => Ok(turn(
            reply.text,
            StopReason::ProviderStop("tool_use".into()),
            ContinuationOutcome::Refused(ContinuationRefusal::ToolLoop),
        )),
        Some("tool_use") => {
            // The slice is what the parse above read; anything else is refused.
            if !raw_is(raw, json.get("content")) {
                return Err(malformed());
            }
            Ok(turn(
                reply.text,
                StopReason::ProviderStop("tool_use".into()),
                ContinuationOutcome::ToolUse {
                    calls: reply.calls,
                    held: hold(KIND, raw, vetted),
                },
            ))
        }
        Some("end_turn" | "stop_sequence") if reply.calls.is_empty() => Ok(turn(
            reply.text,
            StopReason::StopSequence,
            ContinuationOutcome::Completed,
        )),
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

    /// Documented-shape synthetic replies, never captures: a malformed tool
    /// reply that was still billed, driven through the real driver and the
    /// host side of accounting.
    mod anthropic_malformed_usage {
        use super::*;
        use crate::anthropic::AnthropicProvider;
        use crate::provider::test_support::{captured, request, Canned};
        use crate::provider::Provider;
        use crate::tool_turn::REFUSED_STOP;
        use maos_domain::ports::continuation::{
            AuthenticatedScope, OwnerAuthority, ToolResult, MAX_TURN_CALLS,
        };
        use maos_domain::ports::inference::{
            Effort, InferenceOptions, InferenceRequest, ModelObservation, ReasoningIntent,
            Unsatisfiable,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Mutex};

        const KEY: &str = "sk-ant-api03-LIB-TEST-KEY-0123456789";
        const ENDPOINT: &str = "https://api.anthropic.com";
        const MODEL: &str = "claude-haiku-5-5";
        const MARKER: &str = "REPLY-MARKER-4c1e";

        fn driver_at(wire: &Arc<Canned>, endpoint: &str, key: &str) -> AnthropicProvider {
            AnthropicProvider::with_api_key(wire.clone(), endpoint.into(), MODEL.into(), key.into())
                .unwrap()
        }

        fn driver(wire: &Arc<Canned>) -> AnthropicProvider {
            driver_at(wire, ENDPOINT, KEY)
        }

        fn options(max_tokens: u32, pin: Option<&str>) -> InferenceOptions {
            InferenceOptions {
                max_tokens,
                temperature: None,
                model_id: pin.map(str::to_owned),
            }
        }

        /// A first tool turn owned by the bearer of the request's own token.
        fn turn_of(base: InferenceRequest) -> InferenceRequest {
            let owner = OwnerAuthority::new(|_| {
                Some(AuthenticatedScope {
                    principal: "alice".into(),
                    task: "task-1".into(),
                })
            })
            .owner_of(&base.capability_token);
            base.with_continuation(ContinuationRequest::first_turn(
                owner,
                None,
                vec![tool("list_events")],
            ))
        }

        fn first() -> InferenceRequest {
            turn_of(request(options(1024, None)))
        }

        fn call(n: usize) -> Value {
            json!({"type": "tool_use", "id": format!("toolu_{n}"), "name": "list_events",
                   "input": {"start": "a", "end": "b"}})
        }

        fn reply() -> Value {
            json!({
                "id": "msg_1", "model": MODEL,
                "content": [
                    {"type": "text", "text": MARKER},
                    call(1),
                ],
                "stop_reason": "tool_use",
                "usage": {"input_tokens": 120, "output_tokens": 64},
            })
        }

        fn edited(edit: impl FnOnce(&mut Value)) -> Value {
            let mut value = reply();
            edit(&mut value);
            value
        }

        /// The host side of one exchange: a fresh capture slot per call, and the
        /// usage of whatever the driver published accounted once.
        #[derive(Default)]
        struct CountingHost {
            accounted: Mutex<Vec<(u32, u32)>>,
        }

        impl CountingHost {
            fn complete(
                &self,
                provider: &dyn Provider,
                req: InferenceRequest,
            ) -> (
                Result<InferenceResponse, ProviderError>,
                Option<ModelObservation>,
                InferenceRequest,
            ) {
                let (req, slot) = captured(req);
                let result = provider.complete(&req);
                let observation = slot.get().cloned();
                if let Some(seen) = &observation {
                    self.accounted
                        .lock()
                        .unwrap()
                        .push((seen.usage.input_tokens, seen.usage.output_tokens));
                }
                (result, observation, req)
            }

            fn accounted(&self) -> Vec<(u32, u32)> {
                self.accounted.lock().unwrap().clone()
            }
        }

        fn published(req: &InferenceRequest) -> Option<&ContinuationOutcome> {
            req.continuation().and_then(ContinuationRequest::outcome)
        }

        fn shown(
            result: &Result<InferenceResponse, ProviderError>,
            observation: &Option<ModelObservation>,
            req: &InferenceRequest,
        ) -> String {
            format!("{result:?} {observation:?} {:?}", published(req))
        }

        /// A malformed reply that still carries valid usage and the exact model.
        fn malformed() -> Vec<(&'static str, Value)> {
            let pad = "x".repeat(crate::tool_turn::MAX_CONTENT_BYTES);
            vec![
                (
                    "unknown block",
                    edited(|r| r["content"][0]["type"] = json!("server_tool_use")),
                ),
                (
                    "thinking without a signature",
                    edited(|r| {
                        r["content"] = json!([{"type": "thinking", "thinking": "t"}, call(1)])
                    }),
                ),
                (
                    "redacted without data",
                    edited(|r| r["content"] = json!([{"type": "redacted_thinking"}, call(1)])),
                ),
                (
                    "duplicate tool id",
                    edited(|r| r["content"].as_array_mut().unwrap().push(call(1))),
                ),
                (
                    "tool use stop without a call",
                    edited(|r| r["content"] = json!([{"type": "text", "text": MARKER}])),
                ),
                (
                    "call with end_turn",
                    edited(|r| r["stop_reason"] = json!("end_turn")),
                ),
                (
                    "call without input",
                    edited(|r| {
                        r["content"][1].as_object_mut().unwrap().remove("input");
                    }),
                ),
                ("empty content", edited(|r| r["content"] = json!([]))),
                (
                    "too many calls",
                    edited(|r| {
                        r["content"] = Value::Array((0..=MAX_TURN_CALLS).map(call).collect())
                    }),
                ),
                (
                    "too many blocks",
                    edited(|r| {
                        r["content"] = Value::Array(
                            (0..MAX_TURN_BLOCKS)
                                .map(|_| json!({"type": "text", "text": "x"}))
                                .chain([call(1)])
                                .collect(),
                        )
                    }),
                ),
                (
                    "content over the artifact limit",
                    edited(|r| r["content"][0]["text"] = json!(pad)),
                ),
                (
                    "stop reason absent",
                    edited(|r| drop(r.as_object_mut().unwrap().remove("stop_reason"))),
                ),
                (
                    "stop reason unknown",
                    edited(|r| r["stop_reason"] = json!("refusal")),
                ),
            ]
        }

        #[test]
        fn anthropic_malformed_usage_is_accounted_once_with_no_handle_calls_or_text() {
            for (label, reply) in malformed() {
                let wire = Canned::new(&reply);
                let host = CountingHost::default();
                let (result, observation, req) = host.complete(&driver(&wire), first());
                let seen = shown(&result, &observation, &req);
                let response = result.unwrap_or_else(|_| panic!("{label}: not billable"));
                assert_eq!(response.usage.input_tokens, 120, "{label}");
                assert_eq!(response.usage.output_tokens, 64, "{label}");
                assert!(response.text.is_empty(), "{label}");
                assert_eq!(
                    response.stop_reason,
                    StopReason::ProviderStop(REFUSED_STOP.into()),
                    "{label}"
                );
                let observation = observation.unwrap_or_else(|| panic!("{label}: no usage"));
                assert!(observation.matches(), "{label}");
                assert_eq!(
                    (
                        observation.usage.input_tokens,
                        observation.usage.output_tokens
                    ),
                    (120, 64),
                    "{label}"
                );
                assert_eq!(host.accounted(), vec![(120, 64)], "{label}");
                assert!(
                    matches!(
                        published(&req),
                        Some(ContinuationOutcome::Refused(ContinuationRefusal::Malformed))
                    ),
                    "{label}: {:?}",
                    published(&req)
                );
                assert_eq!(wire.calls(), 1, "{label}");
                assert!(!seen.contains(MARKER), "{label}: {seen}");
                assert!(!seen.contains(KEY), "{label}");
            }
        }

        #[test]
        fn anthropic_malformed_usage_is_refused_without_a_slot_and_keeps_its_usage() {
            let wire = Canned::new(&edited(|r| r["content"] = json!([])));
            let req = first();
            let response = driver(&wire).complete(&req).expect("a billable reply");
            assert_eq!(
                (response.usage.input_tokens, response.usage.output_tokens),
                (120, 64)
            );
            assert!(response.text.is_empty());
            assert!(matches!(
                published(&req),
                Some(ContinuationOutcome::Refused(ContinuationRefusal::Malformed))
            ));
        }

        #[test]
        fn anthropic_malformed_usage_bills_nothing_without_trustworthy_usage() {
            let cases: Vec<(&str, Value)> = vec![
                (
                    "usage absent",
                    edited(|r| drop(r.as_object_mut().unwrap().remove("usage"))),
                ),
                (
                    "input tokens absent",
                    edited(|r| drop(r["usage"].as_object_mut().unwrap().remove("input_tokens"))),
                ),
                (
                    "output tokens absent",
                    edited(|r| drop(r["usage"].as_object_mut().unwrap().remove("output_tokens"))),
                ),
                (
                    "output tokens negative",
                    edited(|r| r["usage"]["output_tokens"] = json!(-1)),
                ),
                (
                    "input tokens past u32",
                    edited(|r| r["usage"]["input_tokens"] = json!(u64::from(u32::MAX) + 1)),
                ),
                (
                    "usage not an object",
                    edited(|r| r["usage"] = json!("many")),
                ),
            ];
            for (label, base) in cases {
                for (shape, edit) in [("malformed content", true), ("well-formed content", false)] {
                    let reply = if edit {
                        let mut reply = base.clone();
                        reply["content"] = json!([]);
                        reply
                    } else {
                        base.clone()
                    };
                    let wire = Canned::new(&reply);
                    let host = CountingHost::default();
                    let (result, observation, req) = host.complete(&driver(&wire), first());
                    let name = format!("{label} / {shape}");
                    assert!(matches!(result, Err(ProviderError::Serde(_))), "{name}");
                    assert!(observation.is_none(), "{name}");
                    assert_eq!(host.accounted(), vec![], "{name}");
                    assert!(
                        matches!(
                            published(&req),
                            Some(ContinuationOutcome::Refused(ContinuationRefusal::Malformed))
                        ),
                        "{name}: {:?}",
                        published(&req)
                    );
                    assert_eq!(wire.calls(), 1, "{name}");
                }
            }
        }

        /// Answers every POST with the given bytes, which need not be JSON.
        struct Raw(Vec<u8>, AtomicUsize);

        impl maos_domain::ports::IoSubsystemPort for Raw {
            fn http_get(
                &self,
                _url: &str,
            ) -> Result<Vec<u8>, maos_domain::ports::io_subsystem::IoError> {
                unimplemented!()
            }

            fn http_post(
                &self,
                _url: &str,
                _body: &[u8],
                _headers: &[(&str, &str)],
            ) -> Result<Vec<u8>, maos_domain::ports::io_subsystem::IoError> {
                self.1.fetch_add(1, Ordering::SeqCst);
                Ok(self.0.clone())
            }
        }

        #[test]
        fn anthropic_malformed_usage_has_no_bill_for_an_unreadable_reply() {
            let cases: Vec<(&str, Vec<u8>)> = vec![
                ("not json", b"not json".to_vec()),
                (
                    "no content array",
                    serde_json::to_vec(&edited(|r| {
                        r.as_object_mut().unwrap().remove("content");
                    }))
                    .unwrap(),
                ),
                (
                    "content not an array",
                    serde_json::to_vec(&edited(|r| r["content"] = json!("text"))).unwrap(),
                ),
            ];
            for (label, bytes) in cases {
                let wire = Arc::new(Raw(bytes, AtomicUsize::new(0)));
                let provider = AnthropicProvider::with_api_key(
                    wire.clone(),
                    ENDPOINT.into(),
                    MODEL.into(),
                    KEY.into(),
                )
                .unwrap();
                let host = CountingHost::default();
                let (result, observation, req) = host.complete(&provider, first());
                assert!(result.is_err(), "{label}");
                assert!(observation.is_none(), "{label}");
                assert_eq!(host.accounted(), vec![], "{label}");
                assert!(
                    !matches!(published(&req), Some(ContinuationOutcome::ToolUse { .. })),
                    "{label}"
                );
                assert_eq!(wire.1.load(Ordering::SeqCst), 1, "{label}");
            }
        }

        #[test]
        fn anthropic_malformed_usage_with_another_model_names_no_model_and_no_handle() {
            let cases = [
                (
                    "another model",
                    Some("claude-sonnet-5-5"),
                    ContinuationRefusal::ReturnedModelMismatch,
                ),
                (
                    "echoed credential",
                    Some(KEY),
                    ContinuationRefusal::ReturnedModelMissing,
                ),
                ("no model", None, ContinuationRefusal::ReturnedModelMissing),
            ];
            for (label, model, expected) in cases {
                let reply = edited(|r| {
                    r["content"] = json!([]);
                    match model {
                        Some(model) => r["model"] = json!(model),
                        None => drop(r.as_object_mut().unwrap().remove("model")),
                    }
                });
                let wire = Canned::new(&reply);
                let host = CountingHost::default();
                let (result, observation, req) = host.complete(&driver(&wire), first());
                let seen = shown(&result, &observation, &req);
                let response = result.expect("accounted reply");
                assert!(response.text.is_empty(), "{label}");
                assert_eq!(response.provider_attribution.model_id, None, "{label}");
                let observation = observation.expect("observation");
                assert!(!observation.matches(), "{label}");
                assert_eq!(observation.returned_model, None, "{label}");
                assert!(
                    matches!(published(&req), Some(ContinuationOutcome::Refused(why)) if *why == expected),
                    "{label}: {:?}",
                    published(&req)
                );
                assert!(!seen.contains(KEY) && !seen.contains(MARKER), "{label}");
            }
        }

        #[test]
        fn anthropic_malformed_usage_leaves_valid_turns_and_capped_replies_unchanged() {
            let host = CountingHost::default();
            let wire = Canned::new(&reply());
            let (result, _, req) = host.complete(&driver(&wire), first());
            let response = result.expect("a valid tool turn");
            assert_eq!(response.text, MARKER);
            assert_eq!(
                response.stop_reason,
                StopReason::ProviderStop("tool_use".into())
            );
            match published(&req) {
                Some(ContinuationOutcome::ToolUse { calls, held }) => {
                    assert_eq!(calls.len(), 1);
                    let raw = serde_json::to_vec(&reply()["content"]).unwrap();
                    assert_eq!(held.bytes(), raw.as_slice());
                }
                other => panic!("expected a tool use, got {other:?}"),
            }

            let capped = edited(|r| r["stop_reason"] = json!("max_tokens"));
            let (result, _, req) = host.complete(&driver(&Canned::new(&capped)), first());
            let response = result.expect("a capped reply is billable");
            assert_eq!(response.stop_reason, StopReason::MaxTokens);
            assert!(matches!(
                published(&req),
                Some(ContinuationOutcome::Refused(
                    ContinuationRefusal::OutputCapped
                ))
            ));

            let done = edited(|r| {
                r["content"] = json!([{"type": "text", "text": "done"}]);
                r["stop_reason"] = json!("end_turn");
            });
            let (result, _, req) = host.complete(&driver(&Canned::new(&done)), first());
            assert_eq!(result.expect("a final answer").text, "done");
            assert!(matches!(
                published(&req),
                Some(ContinuationOutcome::Completed)
            ));
            assert_eq!(host.accounted(), vec![(120, 64); 3]);
        }

        #[test]
        fn anthropic_malformed_usage_a_second_tool_round_is_billable_and_not_a_new_round() {
            let wire = Canned::new(&reply());
            let provider = driver(&wire);
            let turn_one = first();
            provider.complete(&turn_one).expect("first turn");
            let Some(ContinuationOutcome::ToolUse { calls, held }) = published(&turn_one) else {
                panic!("expected a tool use");
            };
            let results = calls
                .iter()
                .map(|call| ToolResult {
                    tool_use_id: call.id.clone(),
                    content: "ok".into(),
                    is_error: false,
                })
                .collect();
            let base = request(options(1024, None));
            let owner = OwnerAuthority::new(|_| {
                Some(AuthenticatedScope {
                    principal: "alice".into(),
                    task: "task-1".into(),
                })
            })
            .owner_of(&base.capability_token);
            let second = base.with_continuation(ContinuationRequest::resumed(
                owner,
                None,
                vec![tool("list_events")],
                held.clone(),
                results,
            ));
            let host = CountingHost::default();
            let (result, _, second) = host.complete(&provider, second);
            result.expect("a billable reply");
            assert!(matches!(
                published(&second),
                Some(ContinuationOutcome::Refused(ContinuationRefusal::ToolLoop))
            ));
            assert_eq!(host.accounted(), vec![(120, 64)]);
        }

        /// The guard of a budget: intent judged by the driver, then a reservation,
        /// then the exchange. The reservation count is the spy; there is no
        /// ceiling, so only the driver's own refusal can stop a request.
        struct GuardSpy<'a> {
            inner: &'a dyn Provider,
            reserved: AtomicUsize,
        }

        impl GuardSpy<'_> {
            fn complete(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
                self.inner.check_intent(req)?;
                self.reserved.fetch_add(1, Ordering::SeqCst);
                self.inner.complete(req).map(drop)
            }

            fn complete_recorded(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
                self.inner.check_recording(req)?;
                self.reserved.fetch_add(1, Ordering::SeqCst);
                self.inner.complete_recorded(req).map(drop)
            }

            fn reserved(&self) -> usize {
                self.reserved.load(Ordering::SeqCst)
            }
        }

        fn refusing(
            max_tokens: u32,
            temperature: Option<f32>,
            effort: Option<Effort>,
            pin: Option<&str>,
        ) -> InferenceRequest {
            turn_of(
                request(InferenceOptions {
                    max_tokens,
                    temperature,
                    model_id: pin.map(str::to_owned),
                })
                .with_reasoning(ReasoningIntent {
                    effort,
                    if_unsatisfiable: Unsatisfiable::Refuse,
                }),
            )
        }

        #[test]
        fn anthropic_malformed_usage_intent_refusals_precede_reservation_and_transport() {
            let embedded = format!("{MODEL}-{KEY}");
            let refused: Vec<(&str, InferenceRequest)> = vec![
                ("sampling fixed", refusing(1024, Some(0.5), None, None)),
                ("cap below the range", refusing(0, None, None, None)),
                ("cap above the range", refusing(u32::MAX, None, None, None)),
                (
                    "credential echoed as pin",
                    refusing(1024, None, None, Some(KEY)),
                ),
                (
                    "credential embedded in pin",
                    refusing(1024, None, None, Some(&embedded)),
                ),
            ];
            for (name, req) in &refused {
                let wire = Canned::new(&reply());
                let provider = driver(&wire);
                let spy = GuardSpy {
                    inner: &provider,
                    reserved: AtomicUsize::new(0),
                };
                assert!(spy.complete(req).is_err(), "{name}: complete");
                assert!(
                    spy.complete_recorded(req).is_err(),
                    "{name}: complete_recorded"
                );
                assert!(provider.check_intent(req).is_err(), "{name}: check_intent");
                assert!(provider.complete(req).is_err(), "{name}: direct complete");
                assert_eq!(spy.reserved(), 0, "{name}");
                assert_eq!(wire.calls(), 0, "{name}: no transport call");
            }

            // A tool turn presented to an origin that is not the vendor's.
            let wire = Canned::new(&reply());
            let foreign = driver_at(&wire, "https://llm.example.test", KEY);
            let spy = GuardSpy {
                inner: &foreign,
                reserved: AtomicUsize::new(0),
            };
            assert!(spy.complete(&first()).is_err());
            assert_eq!(spy.reserved(), 0);
            assert_eq!(wire.calls(), 0);

            // A held artifact presented to a driver that loaded the same
            // credential (the same rate-bucket fingerprint) but is another
            // instance: refused at intent, before any reservation or POST.
            let wire = Canned::new(&reply());
            let issuer = driver(&wire);
            let issued = first();
            issuer.complete(&issued).expect("first turn");
            let Some(ContinuationOutcome::ToolUse { calls, held }) = published(&issued) else {
                panic!("expected a tool use");
            };
            let reloaded = driver(&wire);
            assert_eq!(
                reloaded.credential_fingerprint(),
                issuer.credential_fingerprint()
            );
            let resumed = || {
                let base = request(options(1024, None));
                let owner = OwnerAuthority::new(|_| {
                    Some(AuthenticatedScope {
                        principal: "alice".into(),
                        task: "task-1".into(),
                    })
                })
                .owner_of(&base.capability_token);
                base.with_continuation(ContinuationRequest::resumed(
                    owner,
                    None,
                    vec![tool("list_events")],
                    held.clone(),
                    calls
                        .iter()
                        .map(|call| ToolResult {
                            tool_use_id: call.id.clone(),
                            content: "ok".into(),
                            is_error: false,
                        })
                        .collect(),
                ))
            };
            let spy = GuardSpy {
                inner: &reloaded,
                reserved: AtomicUsize::new(0),
            };
            let req = resumed();
            assert!(spy.complete(&req).is_err());
            assert_eq!(spy.reserved(), 0);
            assert_eq!(wire.calls(), 1, "only the issuing exchange was sent");
            assert!(matches!(
                published(&req),
                Some(ContinuationOutcome::Dropped(
                    ContinuationRefusal::BindingMismatch
                ))
            ));

            // Controls: the issuing driver accepts the same turn, and a
            // sendable request is reserved and sent, so the spy does reach the
            // driver's own exchange.
            let spy = GuardSpy {
                inner: &issuer,
                reserved: AtomicUsize::new(0),
            };
            spy.complete(&resumed()).expect("the issuer accepts it");
            assert_eq!((spy.reserved(), wire.calls()), (1, 2));
            let wire = Canned::new(&reply());
            let provider = driver(&wire);
            let spy = GuardSpy {
                inner: &provider,
                reserved: AtomicUsize::new(0),
            };
            spy.complete(&first()).expect("a sendable turn");
            assert_eq!((spy.reserved(), wire.calls()), (1, 1));
        }

        #[test]
        fn anthropic_malformed_usage_replay_stand_ins_refuse_a_tool_turn_before_reservation() {
            use crate::fixture_replay::FixtureReplayProvider;
            let provider = FixtureReplayProvider::new(Vec::new());
            let spy = GuardSpy {
                inner: &provider,
                reserved: AtomicUsize::new(0),
            };
            let req = first();
            assert!(spy.complete(&req).is_err());
            assert!(spy.complete_recorded(&first()).is_err());
            assert_eq!(spy.reserved(), 0);
            assert!(matches!(
                published(&req),
                Some(ContinuationOutcome::Refused(
                    ContinuationRefusal::ProviderUnsupported
                ))
            ));
        }
    }
}
