//! Typed, variant-discriminated capture wire shapes. Anything not listed here is refused;
//! arbitrary tool argument values need separate operator approval.
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::sync::Mutex;

#[derive(Clone, Copy)]
pub(crate) enum Direction {
    Request,
    Response,
}

impl Direction {
    fn name(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::Response => "response",
        }
    }
}

/// Wire type of one field. Nullable variants accept JSON `null` as well.
#[derive(Clone, Copy)]
enum Ty {
    /// Free prose or a JSON-encoded string.
    Text,
    NText,
    /// Short token: vendor identifier, model, role, enumerated value or tool name.
    Id,
    NId,
    Uint,
    NUint,
    Int,
    Float,
    Bool,
    Null,
    /// Object classified by its own path.
    Obj,
    NObj,
    /// Array of objects classified by path `*`.
    Objs,
    /// Array of free strings.
    Strs,
    TextOrObjs,
    NTextOrObjs,
    IdOrObj,
    /// Opaque string whose opacity is decided by the artifact policy, never by prose.
    Artifact,
    /// Object whose content is a tool schema or an operator-approved tool argument.
    Opaque,
}

use Ty::{
    Artifact, Bool, Float, Id, IdOrObj, Int, NId, NObj, NText, NTextOrObjs, NUint, Null, Obj, Objs,
    Opaque, Strs, Text, TextOrObjs, Uint,
};

type Fields = &'static [(&'static str, Ty)];

const OAI_MESSAGE: Fields = &[
    ("type", Id),
    ("role", Id),
    ("content", TextOrObjs),
    ("id", Id),
    ("status", Id),
];
const OAI_REASONING: Fields = &[
    ("type", Id),
    ("id", Id),
    ("status", Id),
    ("summary", Objs),
    ("encrypted_content", Artifact),
];
const OAI_CALL: Fields = &[
    ("type", Id),
    ("id", Id),
    ("status", Id),
    ("call_id", Id),
    ("name", Id),
    ("arguments", Text),
];
const OAI_CALL_OUTPUT: Fields = &[
    ("type", Id),
    ("id", Id),
    ("status", Id),
    ("call_id", Id),
    ("output", Text),
];
const TEXT_PART: Fields = &[("type", Id), ("text", Text), ("annotations", Objs)];
const TYPED_TEXT: Fields = &[("type", Id), ("text", Text)];

const ANT_THINKING: Fields = &[("type", Id), ("thinking", Text), ("signature", Artifact)];
const ANT_REDACTED: Fields = &[("type", Id), ("data", Artifact)];
const ANT_TOOL_USE: Fields = &[("type", Id), ("id", Id), ("name", Id), ("input", Opaque)];
const ANT_TOOL_RESULT: Fields = &[
    ("type", Id),
    ("tool_use_id", Id),
    ("content", TextOrObjs),
    ("is_error", Bool),
];

const GEM_REQUEST_PART: Fields = &[
    ("text", Text),
    ("thought", Bool),
    ("thoughtSignature", Artifact),
    ("functionCall", Obj),
    ("functionResponse", Obj),
];
const GEM_RESPONSE_PART: Fields = &[
    ("text", Text),
    ("thought", Bool),
    ("thoughtSignature", Artifact),
    ("functionCall", Obj),
];
const GEM_DETAILS: Fields = &[("modality", Id), ("tokenCount", Uint)];

const KIMI_USER: Fields = &[("role", Id), ("content", TextOrObjs), ("name", Id)];
const KIMI_ASSISTANT: Fields = &[
    ("role", Id),
    ("content", NTextOrObjs),
    ("name", Id),
    ("reasoning_content", NText),
    ("tool_calls", Objs),
];
const KIMI_TOOL: Fields = &[
    ("role", Id),
    ("tool_call_id", Id),
    ("content", TextOrObjs),
    ("name", Id),
];

fn openai(direction: Direction, path: &[&str], kind: Option<&str>) -> Option<Fields> {
    use Direction::{Request as Q, Response as R};
    Some(match (direction, path) {
        (Q, []) => &[
            ("model", Id),
            ("max_output_tokens", Uint),
            ("input", TextOrObjs),
            ("tools", Objs),
            ("tool_choice", IdOrObj),
            ("include", Strs),
            ("reasoning", Obj),
            ("store", Bool),
            ("temperature", Float),
            ("parallel_tool_calls", Bool),
        ],
        (Q, ["input", "*"]) => match kind {
            None | Some("message") => OAI_MESSAGE,
            Some("reasoning") => OAI_REASONING,
            Some("function_call") => OAI_CALL,
            Some("function_call_output") => OAI_CALL_OUTPUT,
            _ => return None,
        },
        (R, ["output", "*"]) => match kind {
            Some("message") => OAI_MESSAGE,
            Some("reasoning") => OAI_REASONING,
            Some("function_call") => OAI_CALL,
            _ => return None,
        },
        (Q, ["input", "*", "content", "*"] | ["input", "*", "summary", "*"])
        | (R, ["output", "*", "content", "*"] | ["output", "*", "summary", "*"]) => TEXT_PART,
        (Q, ["reasoning"]) => &[("effort", Id), ("summary", Id)],
        (Q, ["tools", "*"]) => &[
            ("type", Id),
            ("name", Id),
            ("description", Text),
            ("parameters", Opaque),
            ("strict", Bool),
        ],
        (Q, ["tool_choice"]) => &[("type", Id), ("name", Id)],
        (R, []) => &[
            ("id", Id),
            ("object", Id),
            ("created_at", Uint),
            ("status", Id),
            ("model", Id),
            ("output", Objs),
            ("usage", Obj),
            ("incomplete_details", NObj),
            ("error", Null),
        ],
        (R, ["incomplete_details"]) => &[("reason", Id)],
        (R, ["usage"]) => &[
            ("input_tokens", Uint),
            ("output_tokens", Uint),
            ("total_tokens", Uint),
            ("input_tokens_details", Obj),
            ("output_tokens_details", Obj),
        ],
        (R, ["usage", "input_tokens_details"]) => &[("cached_tokens", Uint)],
        (R, ["usage", "output_tokens_details"]) => &[("reasoning_tokens", Uint)],
        _ => return None,
    })
}

fn anthropic(direction: Direction, path: &[&str], kind: Option<&str>) -> Option<Fields> {
    use Direction::{Request as Q, Response as R};
    Some(match (direction, path) {
        (Q, []) => &[
            ("model", Id),
            ("max_tokens", Uint),
            ("messages", Objs),
            ("tools", Objs),
            ("tool_choice", Obj),
            ("thinking", Obj),
            ("system", TextOrObjs),
            ("temperature", Float),
        ],
        (Q, ["messages", "*"]) => &[("role", Id), ("content", TextOrObjs)],
        (Q, ["messages", "*", "content", "*"]) => match kind {
            Some("text") => TYPED_TEXT,
            Some("thinking") => ANT_THINKING,
            Some("redacted_thinking") => ANT_REDACTED,
            Some("tool_use") => ANT_TOOL_USE,
            Some("tool_result") => ANT_TOOL_RESULT,
            _ => return None,
        },
        (Q, ["messages", "*", "content", "*", "content", "*"] | ["system", "*"]) => TYPED_TEXT,
        (Q, ["tools", "*"]) => &[
            ("name", Id),
            ("description", Text),
            ("input_schema", Opaque),
        ],
        (Q, ["tool_choice"]) => &[
            ("type", Id),
            ("name", Id),
            ("disable_parallel_tool_use", Bool),
        ],
        (Q, ["thinking"]) => &[("type", Id), ("budget_tokens", Uint), ("display", Id)],
        (R, []) => &[
            ("id", Id),
            ("type", Id),
            ("role", Id),
            ("model", Id),
            ("content", Objs),
            ("stop_reason", NId),
            ("stop_sequence", NText),
            ("usage", Obj),
        ],
        (R, ["content", "*"]) => match kind {
            Some("text") => TYPED_TEXT,
            Some("thinking") => ANT_THINKING,
            Some("redacted_thinking") => ANT_REDACTED,
            Some("tool_use") => ANT_TOOL_USE,
            _ => return None,
        },
        (R, ["usage"]) => &[
            ("input_tokens", Uint),
            ("output_tokens", Uint),
            ("cache_creation_input_tokens", NUint),
            ("cache_read_input_tokens", NUint),
            ("output_tokens_details", NObj),
        ],
        (R, ["usage", "output_tokens_details"]) => &[("thinking_tokens", Uint)],
        _ => return None,
    })
}

fn gemini(direction: Direction, path: &[&str]) -> Option<Fields> {
    use Direction::{Request as Q, Response as R};
    Some(match (direction, path) {
        (Q, []) => &[
            ("contents", Objs),
            ("generationConfig", Obj),
            ("tools", Objs),
            ("toolConfig", Obj),
            ("systemInstruction", Obj),
        ],
        (Q, ["contents", "*"] | ["systemInstruction"]) | (R, ["candidates", "*", "content"]) => {
            &[("role", Id), ("parts", Objs)]
        }
        (Q, ["contents", "*", "parts", "*"] | ["systemInstruction", "parts", "*"]) => {
            GEM_REQUEST_PART
        }
        (R, ["candidates", "*", "content", "parts", "*"]) => GEM_RESPONSE_PART,
        (Q, ["generationConfig"]) => &[
            ("maxOutputTokens", Uint),
            ("temperature", Float),
            ("topP", Float),
            ("topK", Uint),
            ("stopSequences", Strs),
            ("thinkingConfig", Obj),
        ],
        (Q, ["generationConfig", "thinkingConfig"]) => &[
            ("thinkingBudget", Int),
            ("includeThoughts", Bool),
            ("thinkingLevel", Id),
        ],
        (Q, ["tools", "*"]) => &[("functionDeclarations", Objs)],
        (Q, ["tools", "*", "functionDeclarations", "*"]) => {
            &[("name", Id), ("description", Text), ("parameters", Opaque)]
        }
        (Q, ["toolConfig"]) => &[("functionCallingConfig", Obj)],
        (Q, ["toolConfig", "functionCallingConfig"]) => {
            &[("mode", Id), ("allowedFunctionNames", Strs)]
        }
        (_, [.., "functionCall"]) => &[("name", Id), ("id", Id), ("args", Opaque)],
        (Q, [.., "functionResponse"]) => &[("name", Id), ("id", Id), ("response", Opaque)],
        (R, []) => &[
            ("candidates", Objs),
            ("usageMetadata", Obj),
            ("modelVersion", Id),
            ("responseId", Id),
            ("promptFeedback", Obj),
        ],
        (R, ["candidates", "*"]) => &[("content", Obj), ("finishReason", Id), ("index", Uint)],
        (R, ["promptFeedback"]) => &[("blockReason", Id)],
        (R, ["usageMetadata"]) => &[
            ("promptTokenCount", Uint),
            ("candidatesTokenCount", Uint),
            ("thoughtsTokenCount", Uint),
            ("totalTokenCount", Uint),
            ("cachedContentTokenCount", Uint),
            ("toolUsePromptTokenCount", Uint),
            ("promptTokensDetails", Objs),
            ("candidatesTokensDetails", Objs),
            ("cacheTokensDetails", Objs),
            ("toolUsePromptTokensDetails", Objs),
        ],
        (
            R,
            ["usageMetadata", "promptTokensDetails"
            | "candidatesTokensDetails"
            | "cacheTokensDetails"
            | "toolUsePromptTokensDetails", "*"],
        ) => GEM_DETAILS,
        _ => return None,
    })
}

fn kimi(direction: Direction, path: &[&str], role: Option<&str>) -> Option<Fields> {
    use Direction::{Request as Q, Response as R};
    Some(match (direction, path) {
        (Q, []) => &[
            ("model", Id),
            ("max_tokens", Uint),
            ("max_completion_tokens", Uint),
            ("messages", Objs),
            ("tools", Objs),
            ("tool_choice", IdOrObj),
            ("temperature", Float),
            ("reasoning_effort", Id),
        ],
        (Q, ["messages", "*"]) => match role {
            Some("user" | "system") => KIMI_USER,
            Some("assistant") => KIMI_ASSISTANT,
            Some("tool") => KIMI_TOOL,
            _ => return None,
        },
        (Q, ["messages", "*", "content", "*"]) => TYPED_TEXT,
        (Q, ["tools", "*"]) => &[("type", Id), ("function", Obj)],
        (Q, ["tools", "*", "function"]) => &[
            ("name", Id),
            ("description", Text),
            ("parameters", Opaque),
            ("strict", Bool),
        ],
        (Q, ["tool_choice"]) => &[("type", Id), ("function", Obj)],
        (Q, ["tool_choice", "function"]) => &[("name", Id)],
        (R, []) => &[
            ("id", Id),
            ("object", Id),
            ("created", Uint),
            ("model", Id),
            ("choices", Objs),
            ("usage", Obj),
        ],
        (R, ["choices", "*"]) => &[("index", Uint), ("finish_reason", NId), ("message", Obj)],
        (R, ["choices", "*", "message"]) => KIMI_ASSISTANT,
        (R, ["choices", "*", "message", "content", "*"]) => TYPED_TEXT,
        (R, ["usage"]) => &[
            ("prompt_tokens", Uint),
            ("completion_tokens", Uint),
            ("total_tokens", Uint),
            ("completion_tokens_details", Obj),
            ("prompt_tokens_details", Obj),
        ],
        (R, ["usage", "completion_tokens_details"]) => &[("reasoning_tokens", Uint)],
        (R, ["usage", "prompt_tokens_details"]) => {
            &[("cached_tokens", Uint), ("cache_write_tokens", Uint)]
        }
        (_, [.., "tool_calls", "*"]) => &[("id", Id), ("type", Id), ("function", Obj)],
        (_, [.., "tool_calls", "*", "function"]) => &[("name", Id), ("arguments", Text)],
        _ => return None,
    })
}

fn fields(
    vendor: &str,
    direction: Direction,
    path: &[&str],
    map: &Map<String, Value>,
) -> Option<Fields> {
    let kind = map.get("type").and_then(Value::as_str);
    match vendor {
        "openai" => openai(direction, path, kind),
        "anthropic" => anthropic(direction, path, kind),
        "gemini" => gemini(direction, path),
        "kimi" => kimi(direction, path, map.get("role").and_then(Value::as_str)),
        _ => None,
    }
}

/// Paths holding an operator-approved tool argument object; its bytes are compared against the
/// approved list and the privacy gate rather than classified field by field.
fn approved_opaque_path(vendor: &str, direction: Direction, path: &[&str]) -> bool {
    matches!(
        (vendor, direction, path),
        ("anthropic", Direction::Response, ["content", "*", "input"])
            | (
                "anthropic",
                Direction::Request,
                ["messages", "*", "content", "*", "input"]
            )
            | (
                "gemini",
                Direction::Response,
                [
                    "candidates",
                    "*",
                    "content",
                    "parts",
                    "*",
                    "functionCall",
                    "args"
                ]
            )
            | (
                "gemini",
                Direction::Request,
                ["contents", "*", "parts", "*", "functionCall", "args"]
            )
            | (
                "gemini",
                Direction::Request,
                [
                    "contents",
                    "*",
                    "parts",
                    "*",
                    "functionResponse",
                    "response"
                ]
            )
    )
}

fn has_placeholder(value: &Value) -> bool {
    match value {
        Value::Object(map) => map.contains_key("$previous") || map.values().any(has_placeholder),
        Value::Array(values) => values.iter().any(has_placeholder),
        _ => false,
    }
}

fn schema_definition_path(path: &[&str]) -> bool {
    matches!(path.last(), Some(&"parameters" | &"input_schema"))
}

fn token(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 256
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
}

fn validate_definition(value: &Value, depth: usize) -> Result<(), &'static str> {
    if depth > 32 {
        return Err("tool schema too deep");
    }
    let map = value.as_object().ok_or("invalid tool schema")?;
    for (key, child) in map {
        let valid = match key.as_str() {
            "type" => {
                child.as_str().is_some_and(token)
                    || child.as_array().is_some_and(|kinds| {
                        kinds.iter().all(|kind| kind.as_str().is_some_and(token))
                    })
            }
            "description" | "title" | "format" | "pattern" => child.is_string(),
            "minimum" | "maximum" => child.is_number(),
            "minLength" | "maxLength" | "minItems" | "maxItems" => child.is_u64(),
            "required" => child
                .as_array()
                .is_some_and(|names| names.iter().all(Value::is_string)),
            "enum" => child.as_array().is_some_and(|values| {
                values
                    .iter()
                    .all(|v| v.is_string() || v.is_number() || v.is_boolean())
            }),
            "properties" => {
                for property in child.as_object().ok_or("invalid tool properties")?.values() {
                    validate_definition(property, depth + 1)?;
                }
                true
            }
            "items" => {
                validate_definition(child, depth + 1)?;
                true
            }
            "additionalProperties" => {
                if child.is_object() {
                    validate_definition(child, depth + 1)?;
                }
                child.is_object() || child.is_boolean()
            }
            "const" | "default" | "examples" => return Err("unclassified tool schema value"),
            _ => return Err("unclassified tool schema field"),
        };
        if !valid {
            return Err("invalid tool schema field type");
        }
    }
    Ok(())
}

/// Refusals name the direction and a parent path made only of schema-known field names, never
/// an arbitrary key or value. The message domain is finite, so interning keeps leaks bounded.
fn refuse(direction: Direction, reason: &str, path: &[&str]) -> &'static str {
    static INTERNED: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let location = if path.is_empty() {
        "(top level)".to_owned()
    } else {
        path.join("/")
    };
    let message = format!(
        "{} schema refused: {reason} at {location}",
        direction.name()
    );
    let mut interned = INTERNED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = interned.get(message.as_str()) {
        return *existing;
    }
    let leaked: &'static str = Box::leak(message.into_boxed_str());
    interned.insert(leaked);
    leaked
}

struct Ctx<'a> {
    vendor: &'a str,
    direction: Direction,
    template: bool,
}

fn is_placeholder(map: &Map<String, Value>) -> bool {
    map.len() == 1 && map.get("$previous").is_some_and(Value::is_string)
}

fn type_ok(ty: Ty, value: &Value) -> bool {
    match ty {
        Text => value.is_string(),
        NText => value.is_string() || value.is_null(),
        Id => value.as_str().is_some_and(token),
        NId => value.is_null() || value.as_str().is_some_and(token),
        Uint => value.is_u64(),
        NUint => value.is_u64() || value.is_null(),
        Int => value.is_i64() || value.is_u64(),
        Float => value.is_number(),
        Bool => value.is_boolean(),
        Null => value.is_null(),
        Obj | Opaque => value.is_object(),
        NObj => value.is_object() || value.is_null(),
        Objs => value.is_array(),
        Strs => value
            .as_array()
            .is_some_and(|items| items.iter().all(Value::is_string)),
        TextOrObjs => value.is_string() || value.is_array(),
        NTextOrObjs => value.is_string() || value.is_array() || value.is_null(),
        IdOrObj => value.as_str().is_some_and(token) || value.is_object(),
        Artifact => value.is_string(),
    }
}

fn walk(
    ctx: &Ctx<'_>,
    value: &Value,
    ty: Ty,
    path: &mut Vec<&'static str>,
) -> Result<(), &'static str> {
    let direction = ctx.direction;
    if ctx.template {
        if let Some(map) = value.as_object() {
            if is_placeholder(map) {
                return Ok(());
            }
        }
    }
    if !type_ok(ty, value) {
        return Err(refuse(direction, "wrong field type", path));
    }
    if schema_definition_path(path) {
        if has_placeholder(value) {
            return Err(refuse(direction, "dynamic tool schema", path));
        }
        return validate_definition(value, 0).map_err(|reason| refuse(direction, reason, path));
    }
    if approved_opaque_path(ctx.vendor, direction, path) {
        if ctx.template && has_placeholder(value) {
            return Err(refuse(direction, "dynamic tool input", path));
        }
        // Tool-call arguments are independently checked against operator-approved JSON values.
        return Ok(());
    }
    match (ty, value) {
        (Obj | NObj | Opaque | IdOrObj, Value::Object(map)) => {
            let table = fields(ctx.vendor, direction, path, map)
                .ok_or_else(|| refuse(direction, "unclassified object", path))?;
            if ctx.vendor == "gemini"
                && path.len() >= 2
                && path[path.len() - 2] == "parts"
                && ["text", "functionCall", "functionResponse"]
                    .iter()
                    .filter(|key| map.contains_key(**key))
                    .count()
                    > 1
            {
                return Err(refuse(direction, "ambiguous part", path));
            }
            for (key, child) in map {
                let Some(&(name, child_ty)) = table.iter().find(|(name, _)| *name == key.as_str())
                else {
                    return Err(refuse(direction, "unclassified field", path));
                };
                path.push(name);
                walk(ctx, child, child_ty, path)?;
                path.pop();
            }
        }
        (Objs | TextOrObjs | NTextOrObjs, Value::Array(items)) => {
            path.push("*");
            for item in items {
                if !item.is_object() {
                    return Err(refuse(direction, "wrong item type", path));
                }
                walk(ctx, item, Obj, path)?;
            }
            path.pop();
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn validate(
    vendor: &str,
    direction: Direction,
    value: &Value,
    template: bool,
) -> Result<(), &'static str> {
    let ctx = Ctx {
        vendor,
        direction,
        template,
    };
    walk(&ctx, value, Ty::Obj, &mut Vec::new())
}
