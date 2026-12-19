//! Fail-closed checks for known sensitive material across retained fields.
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const MAX_DEPTH: usize = 128;
/// Decoding rounds and distinct decoded forms per input; running out refuses.
const MAX_ROUNDS: usize = 4;
const MAX_FORMS: usize = 256;
/// Total bytes of decoded forms examined per call; running out refuses.
const MAX_FORM_BYTES: usize = 64 * 1024 * 1024;

/// Response headers whose values carry no account, credential or session material.
/// Every other header value is treated as sensitive. Request IDs are vetted separately.
const SAFE_HEADERS: &[&str] = &[
    "content-type",
    "content-length",
    "content-encoding",
    "date",
    "connection",
    "cache-control",
    "server",
    "transfer-encoding",
    "vary",
    "keep-alive",
    "anthropic-version",
    "openai-version",
    "x-request-id",
    "request-id",
];

const IDENTITY_NAME_PARTS: &[&str] = &[
    "account",
    "org",
    "project",
    "user",
    "tenant",
    "workspace",
    "customer",
    "cookie",
    "authorization",
    "api-key",
    "apikey",
    "token",
    "secret",
    "session",
    "principal",
];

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

const STD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn b64_encode(data: &[u8], alphabet: &[u8; 64]) -> String {
    let mut out = String::with_capacity(data.len() * 4 / 3 + 4);
    for chunk in data.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        let chars = chunk.len() + 1;
        for i in 0..chars {
            out.push(alphabet[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

/// Accepts either alphabet, with or without padding.
fn b64_decode(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    if text.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for b in text.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Base64 substrings fully determined by `needle` at each of the three byte alignments.
fn b64_embedded(needle: &[u8], alphabet: &[u8; 64]) -> Vec<String> {
    (0..3usize)
        .filter_map(|pad| {
            let mut data = vec![0u8; pad];
            data.extend_from_slice(needle);
            let encoded = b64_encode(&data, alphabet);
            let skip = (pad * 8).div_ceil(6);
            let full = data.len() * 8 / 6;
            (full > skip).then(|| encoded[skip..full].to_owned())
        })
        .collect()
}

fn printable_decoded(bytes: Vec<u8>) -> Option<String> {
    let text = String::from_utf8(bytes).ok()?;
    (!text.is_empty() && !text.chars().any(char::is_control)).then_some(text)
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

fn derived(input: &str) -> Vec<String> {
    let mut next = vec![percent_decode(input)];
    if let Ok(nested) = serde_json::from_str::<Value>(input) {
        let mut strings = Vec::new();
        let _ = collect(&nested, &mut strings, 0, true, false);
        next.extend(strings);
    }
    let quoted = format!("\"{}\"", input.replace('"', "\\\""));
    if let Ok(decoded) = serde_json::from_str::<String>(&quoted) {
        next.push(decoded);
    }
    if input.len() >= 16 {
        if let Some(text) = b64_decode(input).and_then(printable_decoded) {
            next.push(text);
        }
        if let Some(text) = hex_decode(input).and_then(printable_decoded) {
            next.push(text);
        }
    }
    next
}

/// Every decoded form of `input`, or `None` when decoding does not settle in bounds.
fn expand(input: &str) -> Option<Vec<String>> {
    let mut seen: BTreeSet<String> = BTreeSet::from([input.to_owned()]);
    let mut frontier = vec![input.to_owned()];
    let mut bytes = input.len();
    for _ in 0..MAX_ROUNDS {
        let mut fresh = Vec::new();
        for value in &frontier {
            for candidate in derived(value) {
                if seen.contains(&candidate) {
                    continue;
                }
                bytes = bytes.checked_add(candidate.len())?;
                if seen.len() >= MAX_FORMS || bytes > MAX_FORM_BYTES {
                    return None;
                }
                seen.insert(candidate.clone());
                fresh.push(candidate);
            }
        }
        if fresh.is_empty() {
            return Some(seen.into_iter().collect());
        }
        frontier = fresh;
    }
    None
}

/// Returns false when the value is nested too deeply to examine.
fn collect(
    value: &Value,
    strings: &mut Vec<String>,
    depth: usize,
    with_keys: bool,
    skip_structural: bool,
) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                if with_keys {
                    strings.push(key.clone());
                }
                if !skip_structural || !matches!(key.as_str(), "type" | "role" | "object") {
                    if !collect(value, strings, depth + 1, with_keys, skip_structural) {
                        return false;
                    }
                }
            }
        }
        Value::Array(values) => {
            for value in values {
                if !collect(value, strings, depth + 1, with_keys, skip_structural) {
                    return false;
                }
            }
        }
        Value::String(value) => strings.push(value.clone()),
        Value::Number(value) => strings.push(value.to_string()),
        _ => {}
    }
    true
}

/// Nested JSON text keeps its private-field context: apply the field rule before flattening.
fn private_json(form: &str) -> bool {
    if !form.starts_with(['{', '[']) {
        return false;
    }
    serde_json::from_str::<Value>(form)
        .is_ok_and(|mut nested| crate::vendor_capture::scrub(&mut nested, "\0").unwrap_or(true))
}

pub fn safe_header(name: &str) -> bool {
    SAFE_HEADERS.contains(&name.to_ascii_lowercase().as_str())
}

fn meaningful(needle: &str, identity_named: bool) -> bool {
    if needle.is_empty() {
        return false;
    }
    identity_named || needle.len() >= 4
}

/// Counters and timings from known operational headers; never account identifiers.
fn benign_numeric(name: &str, value: &str) -> bool {
    let name = name.to_ascii_lowercase().replace('_', "-");
    // Identity-bearing names take precedence over every numeric exemption.
    if IDENTITY_NAME_PARTS.iter().any(|part| name.contains(part))
        || name
            .split('-')
            .any(|segment| matches!(segment, "id" | "ids" | "number" | "no"))
    {
        return false;
    }
    let counter = |prefix: &str| {
        ["limit", "remaining", "reset"]
            .iter()
            .any(|kind| name.starts_with(&format!("{prefix}{kind}-")))
    };
    let known = matches!(
        name.as_str(),
        "retry-after" | "age" | "openai-processing-ms" | "x-envoy-upstream-service-time"
    ) || counter("x-ratelimit-")
        || counter("ratelimit-")
        || counter("anthropic-ratelimit-");
    let digits = value
        .trim()
        .trim_end_matches("ms")
        .trim_end_matches(['s', 'm', 'h']);
    known && !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit() || b == b'.')
}

/// Every value, scheme-stripped value and cookie value of each header not on the allow-list.
pub fn sensitive_headers(headers: &BTreeMap<String, String>) -> Vec<String> {
    let mut sensitive = BTreeSet::new();
    for (name, value) in headers {
        if safe_header(name) || benign_numeric(name, value) {
            continue;
        }
        let lowered = name.to_ascii_lowercase().replace('_', "-");
        let identity = IDENTITY_NAME_PARTS
            .iter()
            .any(|part| lowered.contains(part));
        let mut pieces = vec![value.trim().to_owned()];
        for item in value.split(';') {
            let item = item.trim();
            pieces.push(item.to_owned());
            if let Some((_, part)) = item.split_once('=') {
                pieces.push(part.trim().to_owned());
            }
        }
        if let Some((_, part)) = value.split_once(' ') {
            pieces.push(part.trim().to_owned());
        }
        for piece in pieces {
            if meaningful(&piece, identity) {
                sensitive.insert(piece);
            }
        }
    }
    sensitive.into_iter().collect()
}

fn percent_encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn json_escape_all(text: &str) -> String {
    text.encode_utf16().map(|u| format!("\\u{u:04x}")).collect()
}

/// A needle plus every encoding in which it could be embedded in a retained string.
fn needle_forms(needle: &str) -> Vec<String> {
    let mut forms = vec![needle.to_owned()];
    if needle.len() >= 6 {
        let bytes = needle.as_bytes();
        forms.push(hex::encode(bytes));
        forms.push(hex::encode_upper(bytes));
        forms.push(percent_encode(needle));
        forms.push(json_escape_all(needle));
        forms.extend(b64_embedded(bytes, STD));
        forms.extend(b64_embedded(bytes, URL));
    }
    forms
}

/// Examines every field, decoded forms and concatenated adjacent values. Anything that cannot be
/// fully examined within bounds, or that looks like a credential once decoded, counts as sensitive.
/// `key` is compared in full and by its first eight bytes; `headers` are compared in full.
pub fn contains_sensitive(value: &Value, key: &str, headers: &[String]) -> bool {
    let mut leaves = Vec::new();
    let mut joined = Vec::new();
    let mut structural_free = Vec::new();
    if !collect(value, &mut leaves, 0, true, false)
        || !collect(value, &mut joined, 0, false, false)
        || !collect(value, &mut structural_free, 0, false, true)
    {
        return true;
    }
    let mut needles: Vec<String> = Vec::new();
    for raw in std::iter::once(key)
        .chain(key.get(..8).filter(|_| key.len() > 8))
        .chain(headers.iter().map(String::as_str))
        .filter(|n| !n.is_empty())
    {
        needles.extend(needle_forms(raw));
    }
    let lowered: Vec<String> = needles.iter().map(|n| n.to_ascii_lowercase()).collect();
    let hit = |form: &str| {
        let form_lower = form.to_ascii_lowercase();
        needles.iter().any(|n| form.contains(n.as_str()))
            || lowered.iter().any(|n| form_lower.contains(n.as_str()))
    };
    for leaf in &leaves {
        let Some(forms) = expand(leaf) else {
            return true;
        };
        if forms.iter().any(|form| {
            crate::vendor_capture::credential_shaped(form) || hit(form) || private_json(form)
        }) {
            return true;
        }
    }
    for stream in [joined.join(""), structural_free.join("")] {
        let Some(forms) = expand(&stream) else {
            return true;
        };
        if forms.iter().any(|form| hit(form)) {
            return true;
        }
    }
    false
}
