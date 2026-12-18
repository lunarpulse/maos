//! The Anthropic client-tool turn: vetting a request's continuation state,
//! projecting it onto the Messages wire and reading the reply back.
//!
//! A reply to a tool-using request keeps its `content` blocks (signed
//! thinking, redacted thinking, text, tool use) as one opaque artifact. The
//! next request sends them back unchanged and in order, immediately followed by
//! one `tool_result` per tool call, with the same tools. The artifact is
//! bound to everything it was produced under; any difference discards it and
//! refuses the dependent turn. Every refusal here precedes the transport and
//! carries fixed text only.

use maos_domain::ports::continuation::{
    ContinuationEvidence, ContinuationKind, ContinuationOutcome, ContinuationRefusal,
    ContinuationRequest, CredentialGeneration, HeldContinuation, ToolCall,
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
    resume: Option<Resumed>,
}

struct Resumed {
    content: Vec<Value>,
}

/// The fixed refusal every continuation failure becomes at the driver edge,
/// published with its reason for the host that installed the state.
pub(crate) fn refuse(ctx: &ContinuationRequest, why: ContinuationRefusal) -> ProviderError {
    ctx.publish(match why {
        ContinuationRefusal::BindingMismatch | ContinuationRefusal::ReplayOnly => {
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
/// blocks of the documented shapes, with distinct tool-use ids.
fn read_blocks(content: &[Value]) -> Result<Reply, ContinuationRefusal> {
    if content.is_empty() {
        return Err(ContinuationRefusal::Malformed);
    }
    let mut text = String::new();
    let mut calls: Vec<ToolCall> = Vec::new();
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
                if calls.iter().any(|call| call.id == id) {
                    return Err(ContinuationRefusal::Malformed);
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
    let owner = ctx
        .owner()
        .filter(|owner| owner.is_bearer_of(&req.capability_token))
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
            resume: None,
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
    Ok(Vetted {
        context,
        resume: Some(Resumed { content }),
    })
}

/// Add the tool turn to the request `body`: the system prompt, the tools with
/// `auto` choice and, for a resumed turn, the held content unchanged followed
/// by one result per call.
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
    if let Some(resumed) = &vetted.resume {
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
        messages.push(json!({ "role": "assistant", "content": resumed.content }));
        messages.push(json!({ "role": "user", "content": results }));
    }
}

/// Read a reply to a continuation request, publish what became of the
/// continuation and return the response. A malformed reply is a typed error; a
/// reply that stopped at the output cap, or asked for another tool round after
/// its results were sent, is returned with its usage and published as refused.
pub(crate) fn read_reply(
    json: &Value,
    endpoint_url: &str,
    ctx: &ContinuationRequest,
    vetted: &Vetted,
) -> Result<InferenceResponse, ProviderError> {
    let content = json
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| ProviderError::Serde("missing content array".into()))?;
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
    match stop {
        Some("max_tokens") => {
            ctx.publish(ContinuationOutcome::Refused(
                ContinuationRefusal::OutputCapped,
            ));
            Ok(response(StopReason::MaxTokens))
        }
        Some("tool_use") if reply.calls.is_empty() => {
            Err(refuse(ctx, ContinuationRefusal::Malformed))
        }
        Some("tool_use") if vetted.resume.is_some() => {
            ctx.publish(ContinuationOutcome::Refused(ContinuationRefusal::ToolLoop));
            Ok(response(StopReason::ProviderStop("tool_use".into())))
        }
        Some("tool_use") => {
            let bytes = serde_json::to_vec(content)
                .map_err(|_| refuse(ctx, ContinuationRefusal::Malformed))?;
            let evidence = ContinuationEvidence::of(KIND, &bytes);
            let held = HeldContinuation::new(KIND, bytes, binding(&vetted.context, &evidence));
            ctx.publish(ContinuationOutcome::ToolUse {
                calls: reply.calls.clone(),
                held,
            });
            Ok(response(StopReason::ProviderStop("tool_use".into())))
        }
        Some("end_turn" | "stop_sequence") if reply.calls.is_empty() => {
            ctx.publish(ContinuationOutcome::Completed);
            Ok(response(StopReason::StopSequence))
        }
        _ => Err(refuse(ctx, ContinuationRefusal::Malformed)),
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
}
