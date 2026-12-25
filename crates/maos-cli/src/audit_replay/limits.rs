//! The input limits of a replay (`verifier.limits`): the verifier's eight, with its defaults. A
//! bundle over a limit is not read, and replay stops with `input_limit` and exit 2 before any
//! entry. They bound what a hostile bundle can make replay allocate or recurse into.

use super::Stop;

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
pub(super) fn over(what: impl std::fmt::Display) -> Stop {
    Stop::Unusable(format!("input_limit: {what}"))
}

impl Limits {
    /// Refuse a JSON text nested deeper than `json_depth` or holding an integer of more than
    /// `integer_digits` digits. One pass, no allocation.
    pub(super) fn check_json(&self, bytes: &[u8], what: &str) -> Result<(), Stop> {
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
}
