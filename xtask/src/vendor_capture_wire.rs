//! Lossless JSON subtree selection and continuation rendering.
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fmt;

struct UniqueJson;

impl<'de> Deserialize<'de> for UniqueJson {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct UniqueVisitor;
        impl<'de> Visitor<'de> for UniqueVisitor {
            type Value = UniqueJson;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("JSON without duplicate fields")
            }
            fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<Self::Value, E> {
                Ok(UniqueJson)
            }
            fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<Self::Value, E> {
                Ok(UniqueJson)
            }
            fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<Self::Value, E> {
                Ok(UniqueJson)
            }
            fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<Self::Value, E> {
                Ok(UniqueJson)
            }
            fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<Self::Value, E> {
                Ok(UniqueJson)
            }
            fn visit_string<E: serde::de::Error>(self, _: String) -> Result<Self::Value, E> {
                Ok(UniqueJson)
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(UniqueJson)
            }
            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(UniqueJson)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                while seq.next_element::<UniqueJson>()?.is_some() {}
                Ok(UniqueJson)
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut names = BTreeSet::new();
                while let Some(name) = map.next_key::<String>()? {
                    if !names.insert(name) {
                        return Err(serde::de::Error::custom("duplicate JSON field"));
                    }
                    map.next_value::<UniqueJson>()?;
                }
                Ok(UniqueJson)
            }
        }
        deserializer.deserialize_any(UniqueVisitor)
    }
}

/// Reject duplicate field names before an ordinary JSON parser can overwrite them.
pub fn validate(raw: &str) -> Result<(), &'static str> {
    let _: UniqueJson = serde_json::from_str(raw).map_err(|_| "invalid or ambiguous JSON")?;
    Ok(())
}

fn whitespace(data: &[u8], mut at: usize) -> usize {
    while data
        .get(at)
        .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
    {
        at += 1;
    }
    at
}

fn string_end(data: &[u8], mut at: usize) -> Result<usize, &'static str> {
    if data.get(at) != Some(&b'"') {
        return Err("invalid JSON string");
    }
    at += 1;
    while let Some(&b) = data.get(at) {
        match b {
            b'"' => return Ok(at + 1),
            b'\\' => {
                at += 2;
            }
            _ => at += 1,
        }
    }
    Err("invalid JSON string")
}

fn value_end(data: &[u8], at: usize) -> Result<usize, &'static str> {
    let at = whitespace(data, at);
    match data.get(at) {
        Some(b'"') => string_end(data, at),
        Some(b'{') | Some(b'[') => {
            let mut depth = 0usize;
            let mut i = at;
            while let Some(&b) = data.get(i) {
                match b {
                    b'"' => {
                        i = string_end(data, i)?;
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth = depth.checked_sub(1).ok_or("invalid JSON")?;
                        if depth == 0 {
                            return Ok(i + 1);
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            Err("invalid JSON")
        }
        Some(_) => {
            let mut i = at;
            while data
                .get(i)
                .is_some_and(|b| !matches!(b, b',' | b']' | b'}' | b' ' | b'\t' | b'\r' | b'\n'))
            {
                i += 1;
            }
            if i == at {
                Err("invalid JSON")
            } else {
                Ok(i)
            }
        }
        None => Err("invalid JSON"),
    }
}

/// Return the original UTF-8 bytes for the selected JSON value, never a re-encoding.
pub fn raw_pointer<'a>(raw: &'a str, pointer: &str) -> Result<&'a str, &'static str> {
    validate(raw)?;
    let data = raw.as_bytes();
    let mut start = whitespace(data, 0);
    let mut end = value_end(data, start)?;
    if pointer.is_empty() {
        return Ok(&raw[start..end]);
    }
    if !pointer.starts_with('/') {
        return Err("invalid continuation pointer");
    }
    for token in pointer[1..].split('/') {
        let mut key = String::new();
        let mut chars = token.chars();
        while let Some(c) = chars.next() {
            if c == '~' {
                match chars.next() {
                    Some('0') => key.push('~'),
                    Some('1') => key.push('/'),
                    _ => return Err("invalid continuation pointer"),
                }
            } else {
                key.push(c);
            }
        }
        start = whitespace(data, start);
        let mut found: Option<(usize, usize)> = None;
        match data.get(start) {
            Some(b'{') => {
                let mut pos = whitespace(data, start + 1);
                while pos < end && data.get(pos) != Some(&b'}') {
                    let key_end = string_end(data, pos)?;
                    let name: String = serde_json::from_slice(&data[pos..key_end])
                        .map_err(|_| "invalid JSON key")?;
                    pos = whitespace(data, key_end);
                    if data.get(pos) != Some(&b':') {
                        return Err("invalid JSON object");
                    }
                    let value_start = whitespace(data, pos + 1);
                    let value_finish = value_end(data, value_start)?;
                    if name == key {
                        if found.is_some() {
                            return Err("ambiguous JSON key");
                        }
                        found = Some((value_start, value_finish));
                    }
                    pos = whitespace(data, value_finish);
                    if data.get(pos) == Some(&b',') {
                        pos = whitespace(data, pos + 1);
                    } else {
                        break;
                    }
                }
            }
            Some(b'[') => {
                let index: usize = key.parse().map_err(|_| "invalid array index")?;
                if key != index.to_string() {
                    return Err("invalid array index");
                }
                let mut pos = whitespace(data, start + 1);
                let mut current = 0usize;
                while pos < end && data.get(pos) != Some(&b']') {
                    let finish = value_end(data, pos)?;
                    if current == index {
                        found = Some((pos, finish));
                        break;
                    }
                    pos = whitespace(data, finish);
                    if data.get(pos) != Some(&b',') {
                        break;
                    }
                    pos = whitespace(data, pos + 1);
                    current += 1;
                }
            }
            _ => return Err("continuation unavailable"),
        }
        (start, end) = found.ok_or("continuation unavailable")?;
    }
    Ok(&raw[start..end])
}

fn render_value(
    out: &mut String,
    value: &Value,
    previous: Option<&str>,
) -> Result<(), &'static str> {
    match value {
        Value::Object(map) if map.len() == 1 && map.contains_key("$previous") => {
            let pointer = map
                .get("$previous")
                .and_then(Value::as_str)
                .ok_or("invalid continuation pointer")?;
            out.push_str(raw_pointer(
                previous.ok_or("continuation unavailable")?,
                pointer,
            )?);
        }
        Value::Object(map) => {
            out.push('{');
            for (i, (key, value)) in map.iter().enumerate() {
                if i != 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).map_err(|_| "invalid request")?);
                out.push(':');
                render_value(out, value, previous)?;
            }
            out.push('}');
        }
        Value::Array(array) => {
            out.push('[');
            for (i, value) in array.iter().enumerate() {
                if i != 0 {
                    out.push(',');
                }
                render_value(out, value, previous)?;
            }
            out.push(']');
        }
        _ => out.push_str(&serde_json::to_string(value).map_err(|_| "invalid request")?),
    }
    Ok(())
}

pub fn render(value: &Value, previous: Option<&str>) -> Result<String, &'static str> {
    let mut out = String::new();
    render_value(&mut out, value, previous)?;
    Ok(out)
}
