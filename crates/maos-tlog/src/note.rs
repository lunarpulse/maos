//! The checkpoint note (`checkpoint_note`): C2SP tlog-checkpoint v1.1.0 inside signed-note v1.1.0.
//!
//! ```text
//! maos/tlog/v1/<log_id, 32 lowercase hex> LF
//! <size, decimal, the leaf count> LF
//! <root, base64 of 32 bytes, padded> LF
//! LF
//! U+2014 SP <origin> SP base64(id4 || signature64) LF      one line per signing key
//! ```
//!
//! The first three lines are the signed message. The strict reader of this grammar is
//! `maos_audit::note`; the tests of this crate parse every note it writes with that reader.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use sha2::{Digest, Sha256};

use crate::signer::KeySignature;
use crate::tree::Hash;

pub const ORIGIN_PREFIX: &str = "maos/tlog/v1/";
/// Signature type byte of Ed25519 in a note key hint.
const SIGNATURE_TYPE_ED25519: u8 = 0x01;

/// Why a note cannot be assembled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteError {
    /// The origin is not `maos/tlog/v1/` and 32 lowercase hex characters.
    Origin(String),
    /// A note carries at least one signature line.
    NoSignature,
    /// One line per key: the same public key appeared twice.
    DuplicateKey,
}

impl std::fmt::Display for NoteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Origin(o) => write!(f, "`{o}` is not a log origin"),
            Self::NoSignature => f.write_str("a note needs at least one signature"),
            Self::DuplicateKey => f.write_str("a key signed the note twice"),
        }
    }
}

impl std::error::Error for NoteError {}

fn hex_lower(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// `maos/tlog/v1/<log_id as 32 lowercase hex>`.
pub fn origin_of(log_id: &[u8; 16]) -> String {
    format!("{ORIGIN_PREFIX}{}", hex_lower(log_id))
}

fn origin_is_well_formed(origin: &str) -> bool {
    origin.strip_prefix(ORIGIN_PREFIX).is_some_and(|id| {
        id.len() == 32
            && id
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// The signed message: the origin, size and root lines, each ending in LF.
pub fn note_text(origin: &str, size: u64, root: &Hash) -> String {
    format!("{origin}\n{size}\n{}\n", STANDARD.encode(root))
}

/// The 4-byte lookup hint: `SHA-256(origin || 0x0A || 0x01 || public_key)[..4]`. A hint, never
/// an identity.
pub fn key_hint(origin: &str, public_key: &[u8; 32]) -> [u8; 4] {
    let mut hasher = Sha256::new();
    hasher.update(origin.as_bytes());
    hasher.update([0x0A, SIGNATURE_TYPE_ED25519]);
    hasher.update(public_key);
    let digest = hasher.finalize();
    [digest[0], digest[1], digest[2], digest[3]]
}

/// The note bytes for a head: the signed message, one empty line, then one signature line per
/// key in ascending order of the public key bytes.
pub fn assemble_note(
    origin: &str,
    size: u64,
    root: &Hash,
    signatures: &[KeySignature],
) -> Result<String, NoteError> {
    if !origin_is_well_formed(origin) {
        return Err(NoteError::Origin(origin.to_owned()));
    }
    if signatures.is_empty() {
        return Err(NoteError::NoSignature);
    }
    let mut ordered: Vec<&KeySignature> = signatures.iter().collect();
    ordered.sort_by_key(|s| s.public_key);
    if ordered
        .windows(2)
        .any(|w| w[0].public_key == w[1].public_key)
    {
        return Err(NoteError::DuplicateKey);
    }
    let mut note = note_text(origin, size, root);
    note.push('\n');
    for signature in ordered {
        let mut payload = [0u8; 68];
        payload[..4].copy_from_slice(&key_hint(origin, &signature.public_key));
        payload[4..].copy_from_slice(&signature.signature);
        note.push_str("\u{2014} ");
        note.push_str(origin);
        note.push(' ');
        note.push_str(&STANDARD.encode(payload));
        note.push('\n');
    }
    Ok(note)
}
