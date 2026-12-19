//! Fail-closed checks for known sensitive material across retained fields.
use serde_json::Value;
use std::collections::BTreeMap;

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let digits = &bytes[i + 1..i + 3];
            if let Ok(digits) = std::str::from_utf8(digits) {
                if let Ok(value) = u8::from_str_radix(digits, 16) {
                    out.push(value);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn variants(input: &str) -> Vec<String> {
    let mut values = vec![input.to_owned()];
    for _ in 0..3 {
        let originals = values.clone();
        let mut next = Vec::new();
        for value in originals {
            next.push(percent_decode(&value));
            if let Ok(nested) = serde_json::from_str::<Value>(&value) {
                collect(&nested, &mut next, 0);
            }
            let quoted = format!("\"{}\"", value.replace('"', "\\\""));
            if let Ok(decoded) = serde_json::from_str::<String>(&quoted) {
                next.push(decoded);
            }
        }
        let mut changed = false;
        for candidate in next {
            if !values.contains(&candidate) {
                values.push(candidate);
                changed = true;
                if values.len() >= 64 {
                    return values;
                }
            }
        }
        if !changed {
            break;
        }
    }
    values
}

fn collect_values(value: &Value, strings: &mut Vec<String>, depth: usize, skip_structural: bool) {
    if depth > 128 {
        return;
    }
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                if !skip_structural || !matches!(key.as_str(), "type" | "role" | "object") {
                    collect_values(value, strings, depth + 1, skip_structural);
                }
            }
        }
        Value::Array(values) => {
            for value in values {
                collect_values(value, strings, depth + 1, skip_structural);
            }
        }
        Value::String(value) => strings.push(value.clone()),
        Value::Number(value) => strings.push(value.to_string()),
        _ => {}
    }
}

fn collect(value: &Value, strings: &mut Vec<String>, depth: usize) {
    if depth > 128 {
        return;
    }
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                strings.push(key.clone());
                collect(value, strings, depth + 1);
            }
        }
        Value::Array(values) => {
            for value in values {
                collect(value, strings, depth + 1);
            }
        }
        Value::String(value) => strings.push(value.clone()),
        Value::Number(value) => strings.push(value.to_string()),
        _ => {}
    }
}

pub fn sensitive_headers(headers: &BTreeMap<String, String>) -> Vec<String> {
    let mut sensitive = Vec::new();
    for (name, value) in headers {
        let name = name.to_ascii_lowercase().replace('_', "-");
        if [
            "account",
            "org",
            "project",
            "user",
            "tenant",
            "workspace",
            "cookie",
            "authorization",
            "api-key",
            "apikey",
            "token",
            "secret",
        ]
        .iter()
        .any(|part| name.contains(part))
        {
            if !value.is_empty() {
                sensitive.push(value.clone());
            }
            if name.contains("cookie") {
                for item in value.split(';') {
                    if let Some((_, part)) = item.trim().split_once('=') {
                        if !part.is_empty() {
                            sensitive.push(part.to_owned());
                        }
                    }
                }
            }
            if let Some((_, part)) = value.split_once(' ') {
                if !part.is_empty() {
                    sensitive.push(part.to_owned());
                }
            }
        }
    }
    sensitive
}

/// Examines all fields, decoded forms and concatenated adjacent values.
pub fn contains_sensitive(value: &Value, key: &str, headers: &[String]) -> bool {
    let mut leaves = Vec::new();
    collect(value, &mut leaves, 0);
    let mut values = Vec::new();
    collect_values(value, &mut values, 0, false);
    let mut forms = variants(&values.join(""));
    values.clear();
    collect_values(value, &mut values, 0, true);
    forms.extend(variants(&values.join("")));
    for leaf in &leaves {
        forms.extend(variants(leaf));
    }
    let key_prefix = key.get(..8).unwrap_or(key);
    let needles: Vec<String> = headers.iter().flat_map(|header| variants(header)).collect();
    forms.iter().any(|form| {
        (!key_prefix.is_empty() && form.contains(key_prefix))
            || needles
                .iter()
                .any(|header| !header.is_empty() && form.contains(header))
    })
}
