//! Story 36.2-C (E36-REQ-08; contract `checkpoint_note`, `verifier_trust_file.counting.head_policy`)
//! — the checkpoint note: C2SP tlog-checkpoint v1.1.0 inside signed-note v1.1.0.
//!
//! The signed message is `origin LF size LF base64(root) LF`. After it come one empty line and one
//! signature line per signing key: U+2014, a space, the origin, a space and
//! `base64(id4 || signature)`. The producer writes the lines in ascending order of the public key
//! bytes. The parser is strict about the whole grammar and does not look at keys; which lines
//! count is decided by [`Note::count_valid`].

use std::collections::BTreeSet;

use ed25519_dalek::SigningKey;

use crate::signature::{
    decode_lower_hex, note_key_hint, origin_is_well_formed, verify_ed25519, verify_ml_dsa_44,
    Algorithm, KeyUse, PinnedKey, Purpose, SignatureEntry, SignatureList, SignaturePolicy,
};
use crate::trust_file::{TrustFile, UnimplementedKey};
use maos_tlog::witness::{ml_dsa_44_message, CosignatureType, SignatureLine};

const STD_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
/// U+2014 and the space that follows it: how every signature line starts.
const SIGNATURE_LINE_START: &str = "\u{2014} ";

/// Standard base64 alphabet, with padding.
pub(crate) fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        let word = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        let sextet = |shift: u32| char::from(STD_ALPHABET[((word >> shift) & 0x3f) as usize]);
        out.push(sextet(18));
        out.push(sextet(12));
        out.push(if chunk.len() > 1 { sextet(6) } else { '=' });
        out.push(if chunk.len() > 2 { sextet(0) } else { '=' });
    }
    out
}

/// Canonical standard base64: the text must re-encode to itself, so padding, alphabet and the
/// unused low bits of the last character are all exact.
pub(crate) fn base64_decode_canonical(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for chunk in text.as_bytes().chunks(4) {
        let mut word = 0u32;
        let mut sextets = 0;
        for &byte in chunk {
            if byte == b'=' {
                break;
            }
            let value = STD_ALPHABET.iter().position(|&c| c == byte)?;
            word = (word << 6) | u32::try_from(value).ok()?;
            sextets += 1;
        }
        if sextets < 2 {
            return None;
        }
        word <<= 6 * (4 - sextets);
        let bytes = word.to_be_bytes();
        out.extend_from_slice(&bytes[1..sextets as usize]);
    }
    (base64_encode(&out) == text).then_some(out)
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NoteError {
    /// The text breaks the grammar (the verifier's class `format`).
    #[error("malformed checkpoint note: {0}")]
    Format(String),
    /// Producer input: the origin is not `maos/tlog/v1/<32 hex>`.
    #[error("`{0}` is not a note origin")]
    Origin(String),
    #[error("signing failed: {0}")]
    Signing(String),
}

/// How a head failed its policy: one class for a note (contract `counting.head_policy`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HeadError {
    #[error("no signature line matches a pinned checkpoint key")]
    KeyUnknown,
    #[error("a signature line of a pinned key does not verify")]
    Signature,
    #[error("the accepted algorithms rule out too many signatures")]
    PolicyAlgorithm,
    #[error("a key is retired or does not cover the head size")]
    KeyRetired,
    #[error("fewer valid signatures than required")]
    PolicyThreshold,
    #[error("a required algorithm did not sign this head")]
    PolicyDowngrade,
}

/// One signature line: the name, and the decoded `id4 || signature` bytes (at least 5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteLine {
    pub name: String,
    pub payload: Vec<u8>,
}

/// A parsed checkpoint note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    origin: String,
    size: u64,
    root: [u8; 32],
    /// The signed message: the origin, size and root lines with their LF.
    text: Vec<u8>,
    lines: Vec<NoteLine>,
}

/// Why [`verify_head`] refused a head. The origin is compared before any signature.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HeadVerifyError {
    #[error("the note's origin is not the trust file's origin")]
    OriginMismatch,
    #[error(transparent)]
    Note(#[from] NoteError),
    #[error(transparent)]
    Head(#[from] HeadError),
}

/// A head that passed the policy: what a caller that goes on to use it (`resume`, an export)
/// needs, not only a count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedHead {
    pub origin: String,
    pub size: u64,
    pub root: [u8; 32],
    /// The distinct public keys whose lines counted, in ascending order.
    pub signers: Vec<Vec<u8>>,
}

/// The one head-verification entry point: parse `note_bytes` strictly, require its origin to be
/// the trust file's (class `origin_mismatch`, checked before any signature; a note whose origin
/// is not even a MAOS origin is a mismatch too), then apply the head policy with the policy's
/// accepted algorithms and required count against the file's pins. The file's pins of a type
/// this build cannot verify still make a line a candidate, so they note `policy_algorithm`.
///
/// `policy` is the resolved [`SignaturePolicy`]: `SignaturePolicy::from_env()` for `maosctl`
/// (which reads the policy from its environment), the Host's own resolved value inside the Host.
pub fn verify_head(
    note_bytes: &[u8],
    trust: &TrustFile,
    policy: &SignaturePolicy,
) -> Result<VerifiedHead, HeadVerifyError> {
    let note = Note::parse(note_bytes)?;
    if note.origin != trust.origin {
        return Err(HeadVerifyError::OriginMismatch);
    }
    let signers = note.valid_signers(
        &trust.keys,
        &trust.unimplemented,
        &policy.accept_algorithms,
        usize::from(policy.required_signatures),
    )?;
    // What the auditor's file and the reader's own policy require must each have signed (E37).
    let signed_with = |algorithm: &Algorithm| {
        trust.keys.iter().any(|key| {
            key.algorithm == *algorithm && signers.iter().any(|signer| *signer == key.public_key)
        })
    };
    if !trust
        .required_algorithms
        .iter()
        .chain(&policy.required_algorithms)
        .all(signed_with)
    {
        return Err(HeadError::PolicyDowngrade.into());
    }
    Ok(VerifiedHead {
        origin: note.origin,
        size: note.size,
        root: note.root,
        signers,
    })
}

fn has_no_whitespace(text: &str) -> bool {
    !text.chars().any(char::is_whitespace)
}

impl Note {
    pub fn origin(&self) -> &str {
        &self.origin
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn root(&self) -> &[u8; 32] {
        &self.root
    }

    /// The signed message: the origin, size and root lines with their LF.
    pub fn text(&self) -> &[u8] {
        &self.text
    }

    pub fn lines(&self) -> &[NoteLine] {
        &self.lines
    }

    /// The signed message for a head.
    pub fn message(origin: &str, size: u64, root: &[u8; 32]) -> Vec<u8> {
        format!("{origin}\n{size}\n{}\n", base64_encode(root)).into_bytes()
    }

    /// The bytes of a note signed by `signers`: one line per distinct key, in ascending order of
    /// the public key bytes.
    ///
    /// # Errors
    /// The origin is not `maos/tlog/v1/<32 hex>`, or `signers` is empty.
    pub fn sign(
        origin: &str,
        size: u64,
        root: &[u8; 32],
        signers: &[&SigningKey],
    ) -> Result<Vec<u8>, NoteError> {
        if !origin_is_well_formed(origin) {
            return Err(NoteError::Origin(origin.to_owned()));
        }
        if signers.is_empty() {
            return Err(NoteError::Signing(
                "a note needs at least one signer".into(),
            ));
        }
        let message = Self::message(origin, size, root);
        let mut lines: Vec<([u8; 32], [u8; 4], [u8; 64])> = Vec::new();
        for key in signers {
            let public = key.verifying_key().to_bytes();
            if lines.iter().any(|(held, _, _)| *held == public) {
                continue;
            }
            let entry = SignatureEntry::sign(&Purpose::Note { origin }, &message, key)
                .map_err(|e| NoteError::Signing(e.to_string()))?;
            let signature: [u8; 64] = decode_lower_hex(&entry.signature)
                .ok_or_else(|| NoteError::Signing("signature is not 64 bytes".into()))?;
            lines.push((public, note_key_hint(origin, &public), signature));
        }
        lines.sort_by_key(|(public, _, _)| *public);
        let mut out = message;
        out.push(b'\n');
        for (_, hint, signature) in lines {
            let mut payload = Vec::with_capacity(68);
            payload.extend_from_slice(&hint);
            payload.extend_from_slice(&signature);
            out.extend_from_slice(SIGNATURE_LINE_START.as_bytes());
            out.extend_from_slice(origin.as_bytes());
            out.push(b' ');
            out.extend_from_slice(base64_encode(&payload).as_bytes());
            out.push(b'\n');
        }
        Ok(out)
    }

    /// Parse a note under the whole strict grammar: the origin line; the size line (decimal, no
    /// sign, no leading zero); the root line (canonical base64 of 32 bytes); one empty line; one
    /// or more signature lines; every line ends with LF; no CR, no other white space and no
    /// extension line. Keys are not looked at.
    pub fn parse(bytes: &[u8]) -> Result<Self, NoteError> {
        let bad = |why: &str| NoteError::Format(why.to_owned());
        let text = std::str::from_utf8(bytes).map_err(|_| bad("not UTF-8"))?;
        let body = text
            .strip_suffix('\n')
            .ok_or_else(|| bad("the last line does not end with LF"))?;
        let lines: Vec<&str> = body.split('\n').collect();
        if lines.len() < 5 {
            return Err(bad(
                "a note holds three text lines, an empty line and one signature line at least",
            ));
        }
        let origin = lines[0];
        if origin.is_empty() || !has_no_whitespace(origin) {
            return Err(bad("the origin line is empty or holds white space"));
        }
        let size = lines[1];
        let digits_only = !size.is_empty() && size.bytes().all(|b| b.is_ascii_digit());
        if !digits_only || (size.len() > 1 && size.starts_with('0')) {
            return Err(bad(
                "the size line is not a decimal without sign or leading zero",
            ));
        }
        let size: u64 = size
            .parse()
            .map_err(|_| bad("the size does not fit 64 bits"))?;
        let root: [u8; 32] = base64_decode_canonical(lines[2])
            .and_then(|decoded| decoded.try_into().ok())
            .ok_or_else(|| bad("the root line is not canonical base64 of 32 bytes"))?;
        if !lines[3].is_empty() {
            return Err(bad("the blank line is missing after the root line"));
        }
        let mut parsed = Vec::with_capacity(lines.len() - 4);
        for line in &lines[4..] {
            let rest = line
                .strip_prefix(SIGNATURE_LINE_START)
                .ok_or_else(|| bad("a signature line does not start with U+2014 and a space"))?;
            let (name, encoded) = rest
                .split_once(' ')
                .ok_or_else(|| bad("a signature line has no name and signature"))?;
            if name.is_empty()
                || name.contains('+')
                || !has_no_whitespace(name)
                || !has_no_whitespace(encoded)
            {
                return Err(bad(
                    "a signature line name is empty, holds '+' or white space",
                ));
            }
            let payload = base64_decode_canonical(encoded)
                .filter(|decoded| decoded.len() >= 5)
                .ok_or_else(|| bad("a signature is not canonical base64 of at least 5 bytes"))?;
            parsed.push(NoteLine {
                name: name.to_owned(),
                payload,
            });
        }
        let message_len: usize = lines[..3].iter().map(|line| line.len() + 1).sum();
        Ok(Self {
            origin: origin.to_owned(),
            size,
            root,
            text: bytes[..message_len].to_vec(),
            lines: parsed,
        })
    }

    /// The valid, distinct signing keys of this head under the contract's `head_policy`, or the
    /// one class the head fails with. A line is a candidate when its name and 4-byte hint equal
    /// the name and `id4` of a pinned key whose use includes `checkpoint`; every other line is
    /// ignored (an unknown signer today, a witness cosignature later). A key counts once however
    /// many lines carry it. `required` is the Host's `audit_required_signatures`.
    ///
    /// The note's origin is not compared with the trust origin here: that check (the class
    /// `origin_mismatch`) comes first and belongs to the caller that holds the trust file.
    pub fn count_valid(
        &self,
        keys: &[PinnedKey],
        accept: &[Algorithm],
        required: usize,
    ) -> Result<usize, HeadError> {
        self.valid_signers(keys, &[], accept, required)
            .map(|signers| signers.len())
    }

    /// [`Self::count_valid`] with the trust file's pins of an unsupported key type, and the
    /// distinct signing keys instead of their count. A line of an unsupported pin is a candidate
    /// that counts nothing and notes `policy_algorithm`.
    pub fn valid_signers(
        &self,
        keys: &[PinnedKey],
        unsupported: &[UnimplementedKey],
        accept: &[Algorithm],
        required: usize,
    ) -> Result<Vec<Vec<u8>>, HeadError> {
        let mut counted: BTreeSet<Vec<u8>> = BTreeSet::new();
        let mut any_candidate = false;
        let mut algorithm_noted = false;
        let mut retired_noted = false;
        for line in &self.lines {
            let hint = &line.payload[..4];
            if unsupported.iter().any(|key| {
                key.uses.contains(&KeyUse::Checkpoint) && key.name == line.name && key.id4 == hint
            }) {
                any_candidate = true;
                algorithm_noted = true;
            }
            let matches: Vec<&PinnedKey> = keys
                .iter()
                .filter(|key| {
                    key.uses.contains(&KeyUse::Checkpoint)
                        && key.name == line.name
                        && key.id4 == hint
                })
                .collect();
            if matches.is_empty() {
                continue;
            }
            any_candidate = true;
            let allowed: Vec<&PinnedKey> = matches
                .into_iter()
                .filter(|key| {
                    let ok = accept.contains(&key.algorithm);
                    algorithm_noted |= !ok;
                    ok
                })
                .collect();
            if allowed.is_empty() {
                continue;
            }
            let verified = allowed.iter().find(|key| self.line_is_signed_by(line, key));
            let Some(key) = verified else {
                return Err(HeadError::Signature);
            };
            if key.covers(Some(self.size)).is_err() {
                retired_noted = true;
                continue;
            }
            counted.insert(key.public_key.clone());
        }
        if !any_candidate {
            return Err(HeadError::KeyUnknown);
        }
        if counted.len() >= required {
            return Ok(counted.into_iter().collect());
        }
        if algorithm_noted {
            Err(HeadError::PolicyAlgorithm)
        } else if retired_noted {
            Err(HeadError::KeyRetired)
        } else {
            Err(HeadError::PolicyThreshold)
        }
    }

    /// Whether `line` carries `key`'s signature over this head. An Ed25519 line signs the note text; an
    /// ML-DSA-44 line (type 0x06) carries a time and signs the subtree message under the key's name.
    fn line_is_signed_by(&self, line: &NoteLine, key: &PinnedKey) -> bool {
        match key.algorithm {
            Algorithm::Ed25519 => {
                let (Some(public_key), Ok(signature)) =
                    (key.ed25519(), <[u8; 64]>::try_from(&line.payload[4..]))
                else {
                    return false;
                };
                verify_ed25519(&public_key, &self.text, &signature).is_ok()
            }
            Algorithm::MlDsa44 => {
                let parsed = SignatureLine {
                    name: line.name.clone(),
                    payload: line.payload.clone(),
                };
                let Ok((time, signature)) = parsed.cosignature(CosignatureType::MlDsa44) else {
                    return false;
                };
                ml_dsa_44_message(&key.name, time, &self.origin, self.size, &self.root).is_ok_and(
                    |message| verify_ml_dsa_44(&key.public_key, &message, &[], signature),
                )
            }
        }
    }

    /// The signature lines that match a pinned checkpoint key, as the shared signature list: the
    /// same entry type receipts, manifests and the index use.
    pub fn signature_list(&self, keys: &[PinnedKey]) -> SignatureList {
        let mut entries = Vec::new();
        for line in &self.lines {
            for key in keys {
                if key.uses.contains(&KeyUse::Checkpoint)
                    && key.name == line.name
                    && key.id4 == line.payload[..4]
                    && line.payload.len() == 68
                {
                    entries.push(SignatureEntry {
                        algorithm: key.algorithm.as_str().to_owned(),
                        key_id: key.key_id.clone(),
                        signature: hex::encode(&line.payload[4..]),
                    });
                }
            }
        }
        SignatureList(entries)
    }
}
