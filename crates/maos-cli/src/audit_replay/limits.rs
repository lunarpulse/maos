//! The input limits of a replay (`verifier.limits`): the verifier's eight, with its defaults. A
//! bundle over a limit is not read, and replay stops with `input_limit` and exit 2 before any
//! entry. They bound what a hostile bundle can make replay allocate or recurse into.

use std::collections::HashSet;

use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};

use super::Early;

/// The verifier's limits (`tar_members`, `member_bytes`, `total_bytes`, `line_bytes`, `json_depth`,
/// `integer_digits`, `receipts`, `document_bytes`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Members of a tar or tar.gz.
    pub tar_members: u64,
    /// The largest member.
    pub member_bytes: u64,
    /// All members together.
    pub total_bytes: u64,
    /// One line of a JSON-lines member.
    pub line_bytes: usize,
    /// Nesting of JSON arrays and objects.
    pub json_depth: usize,
    /// Digits of one JSON integer.
    pub integer_digits: usize,
    /// Lines of `receipts.jsonl`.
    pub receipts: u64,
    /// The largest member or file read whole.
    pub document_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            tar_members: 4096,
            member_bytes: 64 << 30,
            total_bytes: 128 << 30,
            line_bytes: 16 << 20,
            json_depth: 16,
            integer_digits: 20,
            receipts: 10_000_000,
            document_bytes: 64 << 20,
        }
    }
}

/// The refusal for a limit: exit 2, typed `input_limit`.
pub(super) fn over(what: impl std::fmt::Display) -> Early {
    Early::new(2, format!("input_limit: {what}"))
}

impl Limits {
    /// Refuse a JSON text nested deeper than `json_depth` or holding an integer of more than
    /// `integer_digits` digits. One pass, no allocation.
    pub(super) fn check_json(&self, bytes: &[u8], what: &str) -> Result<(), Early> {
        let (mut depth, mut digits) = (0usize, 0usize);
        let (mut in_string, mut escaped) = (false, false);
        for &byte in bytes {
            if in_string {
                match (escaped, byte) {
                    (true, _) => escaped = false,
                    (false, b'\\') => escaped = true,
                    (false, b'"') => in_string = false,
                    _ => {}
                }
                continue;
            }
            if byte.is_ascii_digit() {
                digits += 1;
                if digits > self.integer_digits {
                    return Err(over(format!(
                        "{what} holds an integer of more than {} digits",
                        self.integer_digits
                    )));
                }
                continue;
            }
            digits = 0;
            match byte {
                b'"' => in_string = true,
                b'{' | b'[' => {
                    depth += 1;
                    if depth > self.json_depth {
                        return Err(over(format!(
                            "{what} is nested deeper than {} levels",
                            self.json_depth
                        )));
                    }
                }
                b'}' | b']' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        Ok(())
    }

    /// The strict JSON the verifier reads (`Strict.loads`): no byte order mark, no number with a
    /// fraction or exponent, no `-0`, no repeated key. A bundle the verifier refuses is never
    /// called verified by replay.
    pub(super) fn check_strict(&self, bytes: &[u8], what: &str) -> Result<(), Early> {
        let unreadable = |why: &str| Early::new(2, format!("{what}: {why}"));
        if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            return Err(unreadable("byte order mark"));
        }
        let (mut in_string, mut escaped, mut token_start) = (false, false, None::<usize>);
        for (at, &byte) in bytes.iter().enumerate() {
            if in_string {
                match (escaped, byte) {
                    (true, _) => escaped = false,
                    (false, b'\\') => escaped = true,
                    (false, b'"') => in_string = false,
                    _ => {}
                }
                continue;
            }
            // A number starts with a digit or a minus sign; `e` begins nothing (`true`, `false`).
            let number_byte = if token_start.is_some() {
                byte.is_ascii_digit() || matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E')
            } else {
                byte.is_ascii_digit() || byte == b'-'
            };
            match (number_byte, token_start) {
                (true, None) => token_start = Some(at),
                (false, Some(start)) => {
                    check_number(&bytes[start..at]).map_err(&unreadable)?;
                    token_start = None;
                }
                _ => {}
            }
            if byte == b'"' {
                in_string = true;
            }
        }
        if let Some(start) = token_start {
            check_number(&bytes[start..]).map_err(&unreadable)?;
        }
        let mut deserializer = serde_json::Deserializer::from_slice(bytes);
        NoDuplicates
            .deserialize(&mut deserializer)
            .and_then(|()| deserializer.end())
            .map_err(|e| unreadable(&format!("not strict JSON: {e}")))
    }
}

fn check_number(token: &[u8]) -> Result<(), &'static str> {
    if token.iter().any(|b| matches!(b, b'.' | b'e' | b'E')) {
        return Err("a number with a fraction or exponent");
    }
    if token == b"-0" {
        return Err("minus zero");
    }
    Ok(())
}

/// Walks one JSON value and refuses a repeated object key anywhere in it. It keeps nothing.
struct NoDuplicates;

impl<'de> DeserializeSeed<'de> for NoDuplicates {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(NoDuplicatesVisitor)
    }
}

struct NoDuplicatesVisitor;

impl<'de> Visitor<'de> for NoDuplicatesVisitor {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        Ok(())
    }
    fn visit_str<E>(self, _: &str) -> Result<(), E> {
        Ok(())
    }
    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while seq.next_element_seed(NoDuplicates)?.is_some() {}
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let mut seen = HashSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !seen.insert(key) {
                return Err(serde::de::Error::custom("a repeated object key"));
            }
            map.next_value_seed(NoDuplicates)?;
        }
        Ok(())
    }
}
