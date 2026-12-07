//! RFC 8785 JSON Canonicalization for the card's value space: strings,
//! booleans, null, arrays, objects and safe integers. Floats are refused
//! (D-23-5-03 A), keys are sorted explicitly by UTF-16 code units and never
//! by the map's own iteration order (`preserve_order` may be unified on).

use serde_json::Value;

/// Largest integer magnitude exactly representable as an IEEE 754 double.
pub const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JcsError {
    /// A number that is not an integer within ±(2^53 − 1).
    Number,
    Parse,
    TooDeep,
}

impl std::fmt::Display for JcsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Number => "number outside the supported integer space",
            Self::Parse => "invalid JSON",
            Self::TooDeep => "nesting too deep",
        })
    }
}

impl std::error::Error for JcsError {}

/// Canonicalize an already parsed value.
pub fn canonicalize(value: &Value) -> Result<Vec<u8>, JcsError> {
    let mut out = Vec::with_capacity(256);
    write_value(value, &mut out, 0)?;
    Ok(out)
}

/// Parse strict JSON text and canonicalize it. Invalid Unicode and duplicate keys
/// are both rejected before the canonical form is built.
pub fn canonicalize_str(text: &str) -> Result<Vec<u8>, JcsError> {
    let value = crate::strict::parse(text.as_bytes()).map_err(|_| JcsError::Parse)?;
    canonicalize(&value)
}

fn write_value(value: &Value, out: &mut Vec<u8>, depth: usize) -> Result<(), JcsError> {
    if depth > MAX_DEPTH {
        return Err(JcsError::TooDeep);
    }
    match value {
        Value::Null => out.extend_from_slice(b"null"),
        Value::Bool(true) => out.extend_from_slice(b"true"),
        Value::Bool(false) => out.extend_from_slice(b"false"),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                if i.unsigned_abs() > MAX_SAFE_INTEGER {
                    return Err(JcsError::Number);
                }
                out.extend_from_slice(i.to_string().as_bytes());
            } else if let Some(u) = n.as_u64() {
                if u > MAX_SAFE_INTEGER {
                    return Err(JcsError::Number);
                }
                out.extend_from_slice(u.to_string().as_bytes());
            } else {
                return Err(JcsError::Number);
            }
        }
        Value::String(s) => write_string(s, out),
        Value::Array(items) => {
            out.push(b'[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write_value(item, out, depth + 1)?;
            }
            out.push(b']');
        }
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
            out.push(b'{');
            for (i, (k, v)) in entries.into_iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write_string(k, out);
                out.push(b':');
                write_value(v, out, depth + 1)?;
            }
            out.push(b'}');
        }
    }
    Ok(())
}

/// RFC 8785 §3.2.2.2: short escapes for `\b \t \n \f \r " \`, lowercase
/// `\u00xx` for other C0 controls, everything else literal UTF-8.
fn write_string(s: &str, out: &mut Vec<u8>) {
    out.push(b'"');
    for ch in s.chars() {
        match ch {
            '"' => out.extend_from_slice(b"\\\""),
            '\\' => out.extend_from_slice(b"\\\\"),
            '\u{08}' => out.extend_from_slice(b"\\b"),
            '\t' => out.extend_from_slice(b"\\t"),
            '\n' => out.extend_from_slice(b"\\n"),
            '\u{0c}' => out.extend_from_slice(b"\\f"),
            '\r' => out.extend_from_slice(b"\\r"),
            c if (c as u32) < 0x20 => {
                out.extend_from_slice(format!("\\u{:04x}", c as u32).as_bytes());
            }
            c => {
                let mut buf = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
    out.push(b'"');
}
