//! The text of a scrub receipt and the line that stores it (`receipts`, `encodings.json_lines`).
//!
//! The signed bytes are the UTF-8 bytes of the body, nothing added or removed:
//!
//! ```text
//! maos.receipt.scrub.v1 LF
//! log_id=<hex32> LF insertion_id=<n> LF frame_id=<hex32> LF scrub_seq=<n> LF
//! pc=<hex64|none> LF replacement_sha256=<hex64> LF prev_replacement_sha256=<hex64|none> LF
//! signed_at_size=<n> LF
//! ```
//!
//! `tlog_receipt.body` keeps the whole `receipts.jsonl` line (`type`, `body`, `key_id`,
//! `signature`, in that order, no LF), so an exporter copies it and never re-signs. The body
//! holds only lowercase hex, digits, `=`, `_`, `.`, letters and LF, so the one character the
//! line has to escape is LF.

use sha2::{Digest, Sha256};

use crate::tree::Hash;

/// Domain prefix of a scrub receipt (`evidence_subkey.domain_prefixes.receipt`).
pub const SCRUB_PREFIX: &str = "maos.receipt.scrub.v1\n";

/// Lowercase hex of `bytes`.
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// `signature_list.key_id`: the first 16 bytes of `SHA-256("maos.key-id.v1" 0x0A "Ed25519" 0x0A
/// public_key)`, as 32 lowercase hex characters.
pub fn key_id(public_key: &[u8; 32]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"maos.key-id.v1\n");
    hasher.update(b"Ed25519\n");
    hasher.update(public_key);
    let digest: Hash = hasher.finalize().into();
    hex(&digest[..16])
}

/// What a scrub receipt binds (E36-REQ-94, -139, -186).
#[derive(Debug, Clone, Copy)]
pub struct ScrubReceipt<'a> {
    pub log_id: &'a [u8; 16],
    pub insertion_id: i64,
    pub frame_id: &'a [u8; 16],
    pub scrub_seq: u64,
    /// `None` while the row was never leafed: written as the word `none`.
    pub pc: Option<&'a Hash>,
    pub replacement_sha256: &'a Hash,
    /// `None` for `scrub_seq` 1.
    pub prev_replacement_sha256: Option<&'a Hash>,
    pub signed_at_size: u64,
}

impl ScrubReceipt<'_> {
    /// The exact message text that is signed.
    pub fn body(&self) -> String {
        let word = |hash: Option<&Hash>| hash.map_or_else(|| "none".to_owned(), |h| hex(h));
        format!(
            "{SCRUB_PREFIX}log_id={}\ninsertion_id={}\nframe_id={}\nscrub_seq={}\npc={}\n\
             replacement_sha256={}\nprev_replacement_sha256={}\nsigned_at_size={}\n",
            hex(self.log_id),
            self.insertion_id,
            hex(self.frame_id),
            self.scrub_seq,
            word(self.pc),
            hex(self.replacement_sha256),
            word(self.prev_replacement_sha256),
            self.signed_at_size,
        )
    }
}

/// Domain prefix of the backfill receipt.
pub const BACKFILL_PREFIX: &str = "maos.receipt.backfill.v1\n";
/// Domain prefix of the resume receipt.
pub const RESUME_PREFIX: &str = "maos.receipt.resume.v1\n";

/// What the one backfill receipt binds: the leaf count when the backfill reached its target and
/// the digest of every reason-1 gap (E36-REQ-121, `receipts.digests.gaps_sha256`).
#[derive(Debug, Clone, Copy)]
pub struct BackfillReceipt<'a> {
    pub log_id: &'a [u8; 16],
    pub leaf_count_at_backfill: u64,
    pub gaps_sha256: &'a Hash,
    pub signed_at_size: u64,
}

impl BackfillReceipt<'_> {
    pub fn body(&self) -> String {
        format!(
            "{BACKFILL_PREFIX}log_id={}\nleaf_count_at_backfill={}\ngaps_sha256={}\n\
             signed_at_size={}\n",
            hex(self.log_id),
            self.leaf_count_at_backfill,
            hex(self.gaps_sha256),
            self.signed_at_size,
        )
    }
}

/// What a resume receipt binds (E36-REQ-209): the resumed head, the last abandoned one (`unknown`
/// when the database holds none) and, as `signed_at_size`, the resumed size.
#[derive(Debug, Clone, Copy)]
pub struct ResumeReceipt<'a> {
    pub log_id: &'a [u8; 16],
    pub resumed_size: u64,
    pub resumed_root: &'a Hash,
    pub abandoned: Option<(u64, &'a Hash)>,
}

impl ResumeReceipt<'_> {
    pub fn body(&self) -> String {
        let (size, root) = match self.abandoned {
            Some((size, root)) => (size.to_string(), hex(root)),
            None => ("unknown".to_owned(), "unknown".to_owned()),
        };
        format!(
            "{RESUME_PREFIX}log_id={}\nresumed_size={}\nresumed_root={}\nabandoned_size={size}\n\
             abandoned_root={root}\nsigned_at_size={}\n",
            hex(self.log_id),
            self.resumed_size,
            hex(self.resumed_root),
            self.resumed_size,
        )
    }
}

/// Lowercase hex to bytes, for the stores that keep a key or a digest as text.
pub fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    text.as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}

/// The canonical `receipts.jsonl` line of a signed receipt, without its LF.
pub fn receipt_line(kind: &str, body: &str, key_id: &str, signature: &[u8; 64]) -> String {
    format!(
        "{{\"type\":\"{kind}\",\"body\":\"{}\",\"key_id\":\"{key_id}\",\"signature\":\"{}\"}}",
        body.replace('\n', "\\n"),
        hex(signature)
    )
}

/// The body text of a line written by [`receipt_line`].
pub fn body_of_line(line: &str) -> Option<String> {
    let start = line.find("\"body\":\"")? + "\"body\":\"".len();
    let end = line[start..].find("\",\"key_id\":\"")? + start;
    Some(line[start..end].replace("\\n", "\n"))
}

/// The value of `key=` in a receipt body, when it is a 64-character hex digest.
fn digest_field(body: &str, key: &str) -> Option<Hash> {
    let value = body
        .lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))?;
    if value.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (slot, pair) in out.iter_mut().zip(value.as_bytes().chunks(2)) {
        *slot = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(out)
}

/// `replacement_sha256` of the receipt a stored line holds.
pub fn replacement_of_line(line: &str) -> Option<Hash> {
    digest_field(&body_of_line(line)?, "replacement_sha256")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest(text: &str) -> Hash {
        digest_field(&format!("x={text}\n"), "x").expect("64 hex")
    }

    /// `leaf_and_tree.check_vector.scrub_receipt_body_json_string` (331 signed bytes).
    #[test]
    fn the_body_is_the_contract_check_vector() {
        let log_id = [
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff,
        ];
        let frame_id: [u8; 16] = std::array::from_fn(|i| i as u8);
        let pc = digest("0800d6a51704c3236b4e5bffedb12282fe90c7635c4bfec6a5cbc654dc25d12f");
        let replacement =
            digest("5b7076e2eb054e162c9dbe130bf76cd0579bf10e48948befe1e6d84797ff5424");
        let body = ScrubReceipt {
            log_id: &log_id,
            insertion_id: 101,
            frame_id: &frame_id,
            scrub_seq: 1,
            pc: Some(&pc),
            replacement_sha256: &replacement,
            prev_replacement_sha256: None,
            signed_at_size: 2,
        }
        .body();
        assert_eq!(
            body,
            "maos.receipt.scrub.v1\nlog_id=00112233445566778899aabbccddeeff\ninsertion_id=101\n\
             frame_id=000102030405060708090a0b0c0d0e0f\nscrub_seq=1\n\
             pc=0800d6a51704c3236b4e5bffedb12282fe90c7635c4bfec6a5cbc654dc25d12f\n\
             replacement_sha256=5b7076e2eb054e162c9dbe130bf76cd0579bf10e48948befe1e6d84797ff5424\n\
             prev_replacement_sha256=none\nsigned_at_size=2\n"
        );
        assert_eq!(body.len(), 331);
    }

    #[test]
    fn a_stored_line_gives_back_its_body_and_the_digest_of_the_replacement_not_of_the_previous_one()
    {
        let log_id = [7u8; 16];
        let frame_id = [9u8; 16];
        let replacement = [1u8; 32];
        let prev = [2u8; 32];
        let body = ScrubReceipt {
            log_id: &log_id,
            insertion_id: 5,
            frame_id: &frame_id,
            scrub_seq: 2,
            pc: None,
            replacement_sha256: &replacement,
            prev_replacement_sha256: Some(&prev),
            signed_at_size: 0,
        }
        .body();
        let line = receipt_line("scrub", &body, &"ab".repeat(16), &[3u8; 64]);
        assert!(line.starts_with("{\"type\":\"scrub\",\"body\":\"maos.receipt.scrub.v1\\nlog_id="));
        assert_eq!(body_of_line(&line).as_deref(), Some(body.as_str()));
        assert_eq!(replacement_of_line(&line), Some(replacement));
    }

    /// The id a receipt names must be the one the verifier derives for the pinned key.
    #[test]
    fn the_key_id_is_the_one_the_verifier_derives() {
        for key in [[0u8; 32], [1u8; 32], [0xa5; 32]] {
            assert_eq!(
                key_id(&key),
                maos_audit::signature::key_id(maos_audit::signature::Algorithm::Ed25519, &key)
            );
        }
    }
}
