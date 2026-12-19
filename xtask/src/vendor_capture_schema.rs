//! Closed capture wire shapes; arbitrary tool argument values need separate approval.
use serde_json::Value;

#[derive(Clone, Copy)]
pub(crate) enum Direction {
    Request,
    Response,
}

fn allowed(vendor: &str, direction: Direction, path: &[&str]) -> Option<&'static [&'static str]> {
    use Direction::{Request as Q, Response as R};
    match (vendor, direction, path) {
        ("openai", Q, []) => Some(&[
            "model",
            "max_output_tokens",
            "input",
            "tools",
            "tool_choice",
            "include",
            "reasoning",
            "store",
            "temperature",
            "parallel_tool_calls",
        ]),
        ("openai", Q, ["input", "*"]) => Some(&[
            "type",
            "role",
            "content",
            "encrypted_content",
            "summary",
            "id",
            "status",
            "name",
            "call_id",
            "arguments",
            "output",
        ]),
        ("openai", Q, ["input", "*", "content", "*"] | ["input", "*", "summary", "*"]) => {
            Some(&["type", "text", "annotations"])
        }
        ("openai", Q, ["reasoning"]) => Some(&["effort", "summary"]),
        ("openai", Q, ["tools", "*"]) => {
            Some(&["type", "name", "description", "parameters", "strict"])
        }
        ("openai", Q, ["tool_choice"]) => Some(&["type", "name"]),
        ("openai", R, []) => Some(&[
            "id",
            "object",
            "created_at",
            "status",
            "model",
            "output",
            "usage",
            "incomplete_details",
            "error",
        ]),
        ("openai", R, ["output", "*"]) => Some(&[
            "id",
            "type",
            "status",
            "role",
            "content",
            "summary",
            "encrypted_content",
            "call_id",
            "name",
            "arguments",
        ]),
        ("openai", R, ["output", "*", "content", "*"] | ["output", "*", "summary", "*"]) => {
            Some(&["type", "text", "annotations"])
        }
        ("openai", R, ["incomplete_details"]) => Some(&["reason"]),
        ("openai", R, ["usage"]) => Some(&[
            "input_tokens",
            "output_tokens",
            "total_tokens",
            "input_tokens_details",
            "output_tokens_details",
        ]),
        ("openai", R, ["usage", "input_tokens_details"]) => Some(&["cached_tokens"]),
        ("openai", R, ["usage", "output_tokens_details"]) => Some(&["reasoning_tokens"]),
        ("anthropic", Q, []) => Some(&[
            "model",
            "max_tokens",
            "messages",
            "tools",
            "tool_choice",
            "thinking",
            "system",
            "temperature",
        ]),
        ("anthropic", Q, ["messages", "*"]) => Some(&["role", "content"]),
        ("anthropic", Q, ["messages", "*", "content", "*"]) => Some(&[
            "type",
            "thinking",
            "signature",
            "data",
            "text",
            "id",
            "name",
            "input",
            "tool_use_id",
            "content",
            "is_error",
        ]),
        ("anthropic", Q, ["tools", "*"]) => Some(&["name", "description", "input_schema"]),
        ("anthropic", Q, ["tool_choice"]) => Some(&["type", "name", "disable_parallel_tool_use"]),
        ("anthropic", Q, ["thinking"]) => Some(&["type", "budget_tokens"]),
        ("anthropic", R, []) => Some(&[
            "id",
            "type",
            "role",
            "model",
            "content",
            "stop_reason",
            "stop_sequence",
            "usage",
        ]),
        ("anthropic", R, ["content", "*"]) => Some(&[
            "type",
            "thinking",
            "signature",
            "data",
            "text",
            "id",
            "name",
            "input",
        ]),
        ("anthropic", R, ["usage"]) => Some(&[
            "input_tokens",
            "output_tokens",
            "cache_creation_input_tokens",
            "cache_read_input_tokens",
        ]),
        ("gemini", Q, []) => Some(&[
            "contents",
            "generationConfig",
            "tools",
            "toolConfig",
            "systemInstruction",
        ]),
        ("gemini", Q, ["contents", "*"] | ["systemInstruction"]) => Some(&["role", "parts"]),
        ("gemini", Q, ["contents", "*", "parts", "*"] | ["systemInstruction", "parts", "*"]) => {
            Some(&[
                "text",
                "thought",
                "thoughtSignature",
                "functionCall",
                "functionResponse",
            ])
        }
        ("gemini", Q, ["generationConfig"]) => Some(&[
            "maxOutputTokens",
            "temperature",
            "topP",
            "topK",
            "stopSequences",
            "thinkingConfig",
        ]),
        ("gemini", Q, ["generationConfig", "thinkingConfig"]) => {
            Some(&["thinkingBudget", "includeThoughts"])
        }
        ("gemini", Q, ["tools", "*"]) => Some(&["functionDeclarations"]),
        ("gemini", Q, ["tools", "*", "functionDeclarations", "*"]) => {
            Some(&["name", "description", "parameters"])
        }
        ("gemini", Q, ["toolConfig"]) => Some(&["functionCallingConfig"]),
        ("gemini", Q, ["toolConfig", "functionCallingConfig"]) => {
            Some(&["mode", "allowedFunctionNames"])
        }
        ("gemini", R, []) => Some(&[
            "candidates",
            "usageMetadata",
            "modelVersion",
            "responseId",
            "promptFeedback",
        ]),
        ("gemini", R, ["candidates", "*"]) => Some(&["content", "finishReason", "index"]),
        ("gemini", R, ["candidates", "*", "content"]) => Some(&["role", "parts"]),
        ("gemini", R, ["candidates", "*", "content", "parts", "*"]) => {
            Some(&["text", "thought", "thoughtSignature", "functionCall"])
        }
        ("gemini", R, ["usageMetadata"]) => Some(&[
            "promptTokenCount",
            "candidatesTokenCount",
            "thoughtsTokenCount",
            "totalTokenCount",
            "cachedContentTokenCount",
            "toolUsePromptTokenCount",
        ]),
        ("kimi", Q, []) => Some(&[
            "model",
            "max_tokens",
            "max_completion_tokens",
            "messages",
            "tools",
            "tool_choice",
            "temperature",
        ]),
        ("kimi", Q, ["messages", "*"]) => Some(&[
            "role",
            "content",
            "reasoning_content",
            "tool_calls",
            "tool_call_id",
            "name",
        ]),
        ("kimi", Q, ["tools", "*"]) => Some(&["type", "function"]),
        ("kimi", Q, ["tools", "*", "function"]) => {
            Some(&["name", "description", "parameters", "strict"])
        }
        ("kimi", R, []) => Some(&["id", "object", "created", "model", "choices", "usage"]),
        ("kimi", R, ["choices", "*"]) => Some(&["index", "finish_reason", "message"]),
        ("kimi", R, ["choices", "*", "message"]) => {
            Some(&["role", "content", "reasoning_content", "tool_calls"])
        }
        ("kimi", R, ["usage"]) => Some(&[
            "prompt_tokens",
            "completion_tokens",
            "total_tokens",
            "completion_tokens_details",
            "prompt_tokens_details",
        ]),
        ("kimi", R, ["usage", "completion_tokens_details"]) => Some(&["reasoning_tokens"]),
        ("kimi", R, ["usage", "prompt_tokens_details"]) => Some(&["cached_tokens"]),
        ("kimi", _, [.., "tool_calls", "*"]) => Some(&["id", "type", "function"]),
        ("kimi", _, [.., "tool_calls", "*", "function"]) => Some(&["name", "arguments"]),
        ("gemini", _, [.., "functionCall"]) => Some(&["name", "id", "args"]),
        ("gemini", Q, [.., "functionResponse"]) => Some(&["name", "id", "response"]),
        _ => None,
    }
}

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

fn validate_definition(value: &Value) -> Result<(), &'static str> {
    let map = value.as_object().ok_or("invalid tool schema")?;
    for (key, child) in map {
        match key.as_str() {
            "type" | "description" | "title" | "format" | "minimum" | "maximum" | "minLength"
            | "maxLength" | "minItems" | "maxItems" | "pattern" | "required" | "enum" => {}
            "const" | "default" | "examples" => return Err("unclassified tool schema value"),
            "properties" => {
                for property in child.as_object().ok_or("invalid tool properties")?.values() {
                    validate_definition(property)?;
                }
            }
            "items" => validate_definition(child)?,
            "additionalProperties" => {
                if child.is_object() {
                    validate_definition(child)?;
                } else if !child.is_boolean() {
                    return Err("invalid additional properties");
                }
            }
            _ => return Err("unclassified tool schema field"),
        }
    }
    Ok(())
}

fn walk(
    vendor: &str,
    direction: Direction,
    value: &Value,
    path: &mut Vec<String>,
    template: bool,
) -> Result<(), &'static str> {
    let components: Vec<&str> = path.iter().map(String::as_str).collect();
    if schema_definition_path(&components) {
        if has_placeholder(value) {
            return Err("dynamic tool schema refused");
        }
        return validate_definition(value);
    }
    if approved_opaque_path(vendor, direction, &components) {
        if !value.is_object() {
            return Err("invalid tool input");
        }
        if template && has_placeholder(value) {
            return Err("dynamic tool input refused");
        }
        // Tool-call arguments are independently checked against operator-approved JSON values.
        return Ok(());
    }
    match value {
        Value::Object(map) => {
            if template && map.len() == 1 && map.get("$previous").and_then(Value::as_str).is_some()
            {
                return Ok(());
            }
            let keys =
                allowed(vendor, direction, &components).ok_or("unclassified vendor object")?;
            let openai_item = vendor == "openai"
                && matches!(components.as_slice(), ["input", "*"] | ["output", "*"]);
            for (key, child) in map {
                if !keys.contains(&key.as_str()) {
                    return Err("unclassified vendor field");
                }
                if openai_item
                    && key == "arguments"
                    && map.get("type").and_then(Value::as_str) != Some("function_call")
                {
                    return Err("arguments outside function call");
                }
                if vendor == "anthropic"
                    && key == "input"
                    && map.get("type").and_then(Value::as_str) != Some("tool_use")
                {
                    return Err("input outside tool use");
                }
                path.push(key.clone());
                walk(vendor, direction, child, path, template)?;
                path.pop();
            }
        }
        Value::Array(values) => {
            path.push("*".into());
            for value in values {
                walk(vendor, direction, value, path, template)?;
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
    walk(vendor, direction, value, &mut Vec::new(), template)
}
