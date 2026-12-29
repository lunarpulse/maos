//! The bytes of the C2SP witness protocol (story 37.1; `witness_protocol`, `cosignature_formats`): the
//! `add-checkpoint` request body, the answers, the two cosigned messages, key hints and signature lines.
//!
//! tlog-witness v1.1.0 and tlog-cosignature v1.1.0. Pure: nothing here signs, verifies a signature itself
//! (a [`SignatureVerifier`] is injected), opens a socket or reads a clock. The frozen bytes are
//! `crates/maos-eval/fixtures/evidence-anchor-v1`.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use sha2::{Digest, Sha256};

use crate::tree::Hash;

/// A request holds at most this many proof lines.
pub const MAX_PROOF_LINES: usize = 63;
/// A larger answer is refused whole.
pub const MAX_RESPONSE_BYTES: usize = 65536;
/// Appended to a witness's submission prefix.
pub const ADD_CHECKPOINT: &str = "/add-checkpoint";

const EM_DASH_SPACE: &str = "\u{2014} ";
const SUBTREE_LABEL: &[u8] = b"subtree/v1\n\0";

/// Why bytes of the protocol are refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WitnessError {
    /// More than [`MAX_PROOF_LINES`] proof lines.
    ProofTooLong(usize),
    /// A proof beside old size 0, or an old size above the note's.
    OldSize,
    /// Not a checkpoint note: origin, size and root lines, an empty line.
    Note,
    /// A key name is empty, holds a plus or white space, or is longer than the message can carry.
    Name,
    /// A signature line is not `U+2014 SP name SP base64 LF` with canonical base64 and a hint.
    Line,
    /// A payload is not the length of its signature type.
    PayloadLength { expected: usize, found: usize },
    /// A decimal with a leading zero, a sign or another character, or one above `u64`.
    Size,
    /// An answer longer than [`MAX_RESPONSE_BYTES`].
    ResponseTooLarge(usize),
    /// A 200 or 409 body that does not follow its grammar.
    Response,
}

impl std::fmt::Display for WitnessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ProofTooLong(n) => write!(f, "{n} proof lines, at most {MAX_PROOF_LINES}"),
            Self::OldSize => f.write_str("the old size does not fit the note or the proof"),
            Self::Note => f.write_str("not a checkpoint note"),
            Self::Name => f.write_str("not a key name"),
            Self::Line => f.write_str("not a signature line"),
            Self::PayloadLength { expected, found } => {
                write!(f, "a payload of {found} bytes, expected {expected}")
            }
            Self::Size => f.write_str("not a canonical decimal size"),
            Self::ResponseTooLarge(n) => write!(f, "an answer of {n} bytes"),
            Self::Response => f.write_str("an answer outside its grammar"),
        }
    }
}

impl std::error::Error for WitnessError {}

/// The cosignature type of a witness key (signed-note v1.1.0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CosignatureType {
    Ed25519,
    MlDsa44,
}

impl CosignatureType {
    #[must_use]
    pub const fn type_byte(self) -> u8 {
        match self {
            Self::Ed25519 => 0x04,
            Self::MlDsa44 => 0x06,
        }
    }

    #[must_use]
    pub const fn public_key_bytes(self) -> usize {
        match self {
            Self::Ed25519 => 32,
            Self::MlDsa44 => 1312,
        }
    }

    #[must_use]
    pub const fn signature_bytes(self) -> usize {
        match self {
            Self::Ed25519 => 64,
            Self::MlDsa44 => 2420,
        }
    }

    /// Hint, 8-byte time, signature.
    #[must_use]
    pub const fn payload_bytes(self) -> usize {
        12 + self.signature_bytes()
    }
}

fn name_is_valid(name: &str) -> bool {
    !name.is_empty() && !name.contains('+') && !name.chars().any(char::is_whitespace)
}

/// `SHA-256(name || 0x0A || type || public_key)[..4]`. A hint, never an identity.
#[must_use]
pub fn key_hint(name: &str, kind: CosignatureType, public_key: &[u8]) -> [u8; 4] {
    let digest = Sha256::new()
        .chain_update(name.as_bytes())
        .chain_update([0x0A, kind.type_byte()])
        .chain_update(public_key)
        .finalize();
    [digest[0], digest[1], digest[2], digest[3]]
}

/// A decimal as the protocol writes it: digits only, no leading zero.
pub fn parse_size(text: &str) -> Result<u64, WitnessError> {
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if !digits || (text.len() > 1 && text.starts_with('0')) {
        return Err(WitnessError::Size);
    }
    text.parse().map_err(|_| WitnessError::Size)
}

/// The signed part of a checkpoint note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkpoint<'a> {
    /// The origin, size and root lines, each ending in LF: what cosignatures sign.
    pub text: &'a str,
    pub origin: &'a str,
    pub size: u64,
    pub root: Hash,
}

/// Reads the head of a note (no extension lines: a MAOS note carries none).
pub fn checkpoint_of(note: &str) -> Result<Checkpoint<'_>, WitnessError> {
    let end = note.find("\n\n").ok_or(WitnessError::Note)?;
    let text = &note[..=end];
    let mut lines = text.split_terminator('\n');
    let (Some(origin), Some(size), Some(root), None) =
        (lines.next(), lines.next(), lines.next(), lines.next())
    else {
        return Err(WitnessError::Note);
    };
    let root: Hash = STANDARD
        .decode(root)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(WitnessError::Note)?;
    if origin.is_empty() {
        return Err(WitnessError::Note);
    }
    Ok(Checkpoint {
        text,
        origin,
        size: parse_size(size).map_err(|_| WitnessError::Note)?,
        root,
    })
}

/// `old <N>`, the consistency proof from N to the note's size, an empty line, the note as stored.
pub fn request_body(old: u64, proof: &[Hash], note: &str) -> Result<String, WitnessError> {
    if proof.len() > MAX_PROOF_LINES {
        return Err(WitnessError::ProofTooLong(proof.len()));
    }
    if old > checkpoint_of(note)?.size || (old == 0 && !proof.is_empty()) {
        return Err(WitnessError::OldSize);
    }
    let mut body = format!("old {old}\n");
    for hash in proof {
        STANDARD.encode_string(hash, &mut body);
        body.push('\n');
    }
    body.push('\n');
    body.push_str(note);
    Ok(body)
}

/// The `cosignature/v1` message of an Ed25519 cosignature over a note's signed text.
#[must_use]
pub fn ed25519_message(time: u64, text: &str) -> Vec<u8> {
    format!("cosignature/v1\ntime {time}\n{text}").into_bytes()
}

/// The `CosignedSubtree` message of an ML-DSA-44 cosignature: the whole tree, start 0.
pub fn ml_dsa_44_message(
    name: &str,
    time: u64,
    origin: &str,
    size: u64,
    root: &Hash,
) -> Result<Vec<u8>, WitnessError> {
    let name_len = u8::try_from(name.len()).map_err(|_| WitnessError::Name)?;
    let origin_len = u8::try_from(origin.len()).map_err(|_| WitnessError::Name)?;
    let mut message = SUBTREE_LABEL.to_vec();
    message.push(name_len);
    message.extend_from_slice(name.as_bytes());
    message.extend_from_slice(&time.to_be_bytes());
    message.push(origin_len);
    message.extend_from_slice(origin.as_bytes());
    message.extend_from_slice(&0u64.to_be_bytes());
    message.extend_from_slice(&size.to_be_bytes());
    message.extend_from_slice(root);
    Ok(message)
}

/// One signature line of any type: a name and a payload that starts with a 4-byte hint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureLine {
    pub name: String,
    pub payload: Vec<u8>,
}

impl SignatureLine {
    #[must_use]
    pub fn key_id(&self) -> [u8; 4] {
        [
            self.payload[0],
            self.payload[1],
            self.payload[2],
            self.payload[3],
        ]
    }

    /// Parses one line without its LF.
    pub fn parse(line: &str) -> Result<Self, WitnessError> {
        let rest = line.strip_prefix(EM_DASH_SPACE).ok_or(WitnessError::Line)?;
        let (name, encoded) = rest.split_once(' ').ok_or(WitnessError::Line)?;
        if !name_is_valid(name) {
            return Err(WitnessError::Name);
        }
        // The engine refuses missing padding and non-zero trailing bits.
        let payload = STANDARD.decode(encoded).map_err(|_| WitnessError::Line)?;
        if payload.len() < 5 {
            return Err(WitnessError::Line);
        }
        Ok(Self {
            name: name.to_owned(),
            payload,
        })
    }

    /// The line with its LF.
    #[must_use]
    pub fn encode(&self) -> String {
        let mut line = format!("{EM_DASH_SPACE}{} ", self.name);
        STANDARD.encode_string(&self.payload, &mut line);
        line.push('\n');
        line
    }

    /// The time and signature of a cosignature line of `kind`.
    pub fn cosignature(&self, kind: CosignatureType) -> Result<(u64, &[u8]), WitnessError> {
        let expected = kind.payload_bytes();
        if self.payload.len() != expected {
            return Err(WitnessError::PayloadLength {
                expected,
                found: self.payload.len(),
            });
        }
        let mut time = [0u8; 8];
        time.copy_from_slice(&self.payload[4..12]);
        Ok((u64::from_be_bytes(time), &self.payload[12..]))
    }
}

/// A witness key the Host is configured with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WitnessKey {
    pub name: String,
    pub kind: CosignatureType,
    pub public_key: Vec<u8>,
}

impl WitnessKey {
    #[must_use]
    pub fn key_id(&self) -> [u8; 4] {
        key_hint(&self.name, self.kind, &self.public_key)
    }

    /// Whether `line` claims to be by this key: same name and hint.
    #[must_use]
    pub fn claims(&self, line: &SignatureLine) -> bool {
        line.name == self.name && line.key_id() == self.key_id()
    }
}

/// Checks one signature; the crate that owns the algorithms implements it.
pub trait SignatureVerifier {
    fn verify(
        &self,
        kind: CosignatureType,
        public_key: &[u8],
        message: &[u8],
        signature: &[u8],
    ) -> bool;
}

/// The time of `line` when it is `key`'s cosignature over `note`; `None` when its signature fails.
pub fn verify_cosignature(
    verifier: &dyn SignatureVerifier,
    key: &WitnessKey,
    line: &SignatureLine,
    note: &Checkpoint<'_>,
) -> Result<Option<u64>, WitnessError> {
    let (time, signature) = line.cosignature(key.kind)?;
    let message = match key.kind {
        CosignatureType::Ed25519 => ed25519_message(time, note.text),
        CosignatureType::MlDsa44 => {
            ml_dsa_44_message(&key.name, time, note.origin, note.size, &note.root)?
        }
    };
    Ok(verifier
        .verify(key.kind, &key.public_key, &message, signature)
        .then_some(time))
}

/// What a witness answered. Nothing in it is verified: the lines still need their signatures checked
/// and a 409 size is only the witness's claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// 200.
    Cosigned(Vec<SignatureLine>),
    /// 409: the size the witness says it holds.
    Conflict { claimed_size: u64 },
    /// 422.
    Unprocessable,
    /// 403.
    Forbidden,
    /// 404.
    UnknownOrigin,
    /// 429.
    RateLimited,
    /// 3xx; a redirect is not followed.
    Redirect(u16),
    /// Any other status: 400 and the like.
    Refused(u16),
    /// 5xx: the witness cannot serve now.
    Unavailable(u16),
}

/// Reads one answer. A 200 or 409 body outside its grammar is an error, never a partial answer.
pub fn parse_answer(status: u16, body: &[u8]) -> Result<Answer, WitnessError> {
    if body.len() > MAX_RESPONSE_BYTES {
        return Err(WitnessError::ResponseTooLarge(body.len()));
    }
    let text = || std::str::from_utf8(body).map_err(|_| WitnessError::Response);
    let lines = |text: &str| {
        text.strip_suffix('\n')
            .ok_or(WitnessError::Response)?
            .split('\n')
            .map(SignatureLine::parse)
            .collect::<Result<Vec<_>, _>>()
    };
    Ok(match status {
        200 => Answer::Cosigned(lines(text()?)?),
        409 => Answer::Conflict {
            claimed_size: parse_size(text()?.strip_suffix('\n').ok_or(WitnessError::Response)?)?,
        },
        422 => Answer::Unprocessable,
        403 => Answer::Forbidden,
        404 => Answer::UnknownOrigin,
        429 => Answer::RateLimited,
        300..=399 => Answer::Redirect(status),
        500..=599 => Answer::Unavailable(status),
        _ => Answer::Refused(status),
    })
}

/// A `c2sp.org/tlog-proof@v1` file: the application's extra data, the leaf index, the audit path, an empty
/// line and the checkpoint note as stored.
#[must_use]
pub fn tlog_proof(extra: &[u8], index: u64, path: &[Hash], note: &str) -> String {
    let mut file = format!(
        "c2sp.org/tlog-proof@v1\nextra {}\nindex {index}\n",
        STANDARD.encode(extra)
    );
    for hash in path {
        STANDARD.encode_string(hash, &mut file);
        file.push('\n');
    }
    file.push('\n');
    file.push_str(note);
    file
}
