//! Story 36.2-C (E36-REQ-08, -62, -70, -111, -162; contract `signature_list`, `evidence_subkey`,
//! `verifier_trust_file`) — the one signature object.
//!
//! A [`SignatureList`] is the list type that checkpoint notes, receipts, segment manifests and the
//! bundle index share: each [`SignatureEntry`] names an algorithm, the key id of the signing key
//! and the signature (hex). A signature is bound to a [`Purpose`]: the purpose fixes which key use
//! may sign, and which bytes are signed (a domain prefix for notes, receipts and the index; the
//! raw 32-byte digest for a manifest). A key pinned for one use never verifies another use.
//!
//! The key id carries no name: `hex(SHA-256("maos.key-id.v1" || 0x0A || algorithm || 0x0A ||
//! public_key)[:16])`. Verification follows the contract's `single_signature` order for one key:
//! the key id selects a pinned key of the needed use (else [`SignatureError::KeyUnknown`]), the
//! algorithm must be accepted ([`SignatureError::AlgorithmNotAccepted`]), the signature must
//! verify under the strict Ed25519 rules ([`SignatureError::BadSignature`]) and the key must not
//! be retired or too young for the checked position ([`SignatureError::KeyRetired`]).

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};

/// Domain of the key id hash.
const KEY_ID_DOMAIN: &[u8] = b"maos.key-id.v1\n";
/// Domain prefix of the bundle index signature (22 ASCII bytes and one LF).
pub const INDEX_PREFIX: &str = "maos.evidence-index.v1\n";
/// Every note origin starts with this text and ends with the log id as 32 lowercase hex characters.
pub const ORIGIN_PREFIX: &str = "maos/tlog/v1/";
/// The receipt types the contract freezes.
pub const RECEIPT_TYPES: [&str; 4] = ["scrub", "expiry", "backfill", "resume"];

/// Host key `audit_accept_algorithms` as an environment name (contract `signature_list.host_keys`).
pub const ENV_ACCEPT_ALGORITHMS: &str = "MAOS_AUDIT_ACCEPT_ALGORITHMS";
/// Host key `audit_required_signatures` as an environment name.
pub const ENV_REQUIRED_SIGNATURES: &str = "MAOS_AUDIT_REQUIRED_SIGNATURES";
/// How many distinct checkpoint keys this Host signs with (the evidence key). A Host cannot meet
/// a policy that asks for more valid signatures than that, so boot refuses one.
pub const HOST_CHECKPOINT_KEYS: u8 = 1;
/// The most valid signatures a head may be required to carry.
pub const MAX_REQUIRED_SIGNATURES: u64 = 16;

/// The FIPS 204 context of an ML-DSA-44 manifest signature. A C2SP note or cosignature uses the empty context.
pub const MANIFEST_CONTEXT: &[u8] = b"maos.audit-signature.v2";
/// Raw public key and signature lengths of ML-DSA-44 (FIPS 204).
pub const ML_DSA_44_PUBLIC_KEY_BYTES: usize = 1312;
pub const ML_DSA_44_SIGNATURE_BYTES: usize = 2420;

/// A signature algorithm this build verifies. It signs with Ed25519 only (E37 OD-4b).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Algorithm {
    Ed25519,
    MlDsa44,
}

impl Algorithm {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ed25519 => "Ed25519",
            Self::MlDsa44 => "ML-DSA-44",
        }
    }

    /// The algorithm a name denotes; every name outside the enum is refused.
    pub fn parse(name: &str) -> Result<Self, SignatureError> {
        match name {
            "Ed25519" => Ok(Self::Ed25519),
            "ML-DSA-44" => Ok(Self::MlDsa44),
            other => Err(SignatureError::AlgorithmNotAccepted(other.to_owned())),
        }
    }
}

/// The accepted list when nothing sets one (OD-6 A): Ed25519 only.
pub const DEFAULT_ACCEPT: [Algorithm; 1] = [Algorithm::Ed25519];

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SignatureError {
    #[error("malformed signature: {0}")]
    Format(String),
    #[error("the signature list is empty")]
    EmptyList,
    #[error("no pinned key with key id {0} and the needed use")]
    KeyUnknown(String),
    #[error("algorithm `{0}` is not in the accepted list")]
    AlgorithmNotAccepted(String),
    #[error("signature verification failed")]
    BadSignature,
    #[error("the signing key is retired or does not cover the checked position")]
    KeyRetired,
    #[error("invalid public key: {0}")]
    Key(String),
    #[error("{0}")]
    Purpose(String),
}

/// What a pinned key may sign: the trust file's `use` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyUse {
    Checkpoint,
    Receipt,
    Manifest,
}

impl KeyUse {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Checkpoint => "checkpoint",
            Self::Receipt => "receipt",
            Self::Manifest => "manifest",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "checkpoint" => Some(Self::Checkpoint),
            "receipt" => Some(Self::Receipt),
            "manifest" => Some(Self::Manifest),
            _ => None,
        }
    }
}

/// What one signature is for. It selects the key use and builds the signed bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose<'a> {
    /// A checkpoint note. The payload is the note text (origin, size and root lines, each ending
    /// in LF); its first line is the domain prefix `maos/tlog/v1/<log_id>`.
    Note { origin: &'a str },
    /// A receipt. The payload is the receipt body; its first line is `maos.receipt.<kind>.v1`.
    Receipt { kind: &'a str },
    /// The bundle index. The payload is the index file as shipped; the signed bytes are
    /// `maos.evidence-index.v1`, LF and the 32 raw bytes of its SHA-256.
    Index,
    /// A segment manifest. The payload is the 32 raw digest bytes of the manifest projection.
    Manifest,
}

impl Purpose<'_> {
    /// The key use that may sign this purpose.
    pub const fn key_use(&self) -> KeyUse {
        match self {
            Self::Note { .. } => KeyUse::Checkpoint,
            Self::Receipt { .. } | Self::Index => KeyUse::Receipt,
            Self::Manifest => KeyUse::Manifest,
        }
    }

    /// The bytes that are signed for `payload`.
    ///
    /// # Errors
    /// The payload does not begin with this purpose's domain prefix, the origin or receipt kind
    /// is not one the contract names, or a manifest payload is not 32 bytes.
    pub fn signed_message(&self, payload: &[u8]) -> Result<Vec<u8>, SignatureError> {
        let bad = |why: String| SignatureError::Purpose(why);
        match self {
            Self::Note { origin } => {
                if !origin_is_well_formed(origin) {
                    return Err(bad(format!("`{origin}` is not a note origin")));
                }
                let prefix = format!("{origin}\n");
                if !payload.starts_with(prefix.as_bytes()) {
                    return Err(bad(
                        "the note text does not begin with its origin line".into()
                    ));
                }
                Ok(payload.to_vec())
            }
            Self::Receipt { kind } => {
                if !RECEIPT_TYPES.contains(kind) {
                    return Err(bad(format!("`{kind}` is not a receipt type")));
                }
                let prefix = format!("maos.receipt.{kind}.v1\n");
                if !payload.starts_with(prefix.as_bytes()) {
                    return Err(bad(format!(
                        "the receipt body does not begin with `{}`",
                        prefix.trim_end()
                    )));
                }
                Ok(payload.to_vec())
            }
            Self::Index => {
                let mut message = Vec::with_capacity(INDEX_PREFIX.len() + 32);
                message.extend_from_slice(INDEX_PREFIX.as_bytes());
                message.extend_from_slice(&Sha256::digest(payload));
                Ok(message)
            }
            Self::Manifest => {
                if payload.len() != 32 {
                    return Err(bad(format!(
                        "a manifest digest is 32 bytes, got {}",
                        payload.len()
                    )));
                }
                Ok(payload.to_vec())
            }
        }
    }
}

/// `maos/tlog/v1/` followed by 32 lowercase hex characters.
pub fn origin_is_well_formed(origin: &str) -> bool {
    origin.strip_prefix(ORIGIN_PREFIX).is_some_and(|log_id| {
        log_id.len() == 32
            && log_id
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// The origin of the log `log_id`.
pub fn origin_of(log_id: &[u8; 16]) -> String {
    format!("{ORIGIN_PREFIX}{}", hex::encode(log_id))
}

/// `hex(SHA-256('maos.key-id.v1' || 0x0A || algorithm || 0x0A || public_key)[:16])`.
pub fn key_id(algorithm: Algorithm, public_key: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(KEY_ID_DOMAIN);
    hasher.update(algorithm.as_str().as_bytes());
    hasher.update(b"\n");
    hasher.update(public_key);
    hex::encode(&hasher.finalize()[..16])
}

/// Lowercase hex of exactly `N` bytes; uppercase, a wrong length or a stray character is `None`.
pub(crate) fn decode_lower_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != 2 * N
        || !text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let mut out = [0u8; N];
    hex::decode_to_slice(text, &mut out).ok()?;
    Some(out)
}

/// `p = 2^255 - 19`, little-endian.
const P_LE: [u8; 32] = {
    let mut p = [0xff_u8; 32];
    p[0] = 0xed;
    p[31] = 0x7f;
    p
};

fn y_below_p(y_le: &[u8; 32]) -> bool {
    for i in (0..32).rev() {
        if y_le[i] != P_LE[i] {
            return y_le[i] < P_LE[i];
        }
    }
    false
}

/// Canonical-encoding rule for a public key: `y < p`, and no sign bit when `x = 0`. That a point
/// exists and is not of small order is checked by [`checked_verifying_key`]; `ed25519-dalek`
/// alone enforces none of the canonical rules.
pub fn public_key_encoding_is_canonical(key: &[u8; 32]) -> bool {
    let sign = key[31] >> 7 == 1;
    let mut y = *key;
    y[31] &= 0x7f;
    if !y_below_p(&y) {
        return false;
    }
    // x = 0 exactly when y = 1 or y = p - 1 (y^2 = 1); the sign bit must then be clear.
    let mut one = [0_u8; 32];
    one[0] = 1;
    let mut p_minus_1 = P_LE;
    p_minus_1[0] -= 1;
    !(sign && (y == one || y == p_minus_1))
}

/// The verifying key for `key` under the loader rules (E36-REQ-162): canonical encoding, a valid
/// point, not of small order.
pub fn checked_verifying_key(key: &[u8; 32]) -> Result<VerifyingKey, SignatureError> {
    if !public_key_encoding_is_canonical(key) {
        return Err(SignatureError::Key(
            "non-canonical encoding (y is not below p, or the sign bit is set with x = 0)".into(),
        ));
    }
    let verifying = VerifyingKey::from_bytes(key)
        .map_err(|e| SignatureError::Key(format!("not a curve point: {e}")))?;
    if verifying.is_weak() {
        return Err(SignatureError::Key("small-order public key".into()));
    }
    Ok(verifying)
}

/// The verifier rule of the contract's `verifier.ed25519`: a loadable key and `verify_strict`
/// (`s < L`, canonical `R`, cofactorless equation, small-order `A` and `R` refused).
pub fn verify_ed25519(
    public_key: &[u8; 32],
    message: &[u8],
    signature: &[u8; 64],
) -> Result<(), SignatureError> {
    checked_verifying_key(public_key)?
        .verify_strict(message, &Signature::from_bytes(signature))
        .map_err(|_| SignatureError::BadSignature)
}

/// A key the verifier has pinned: the trust file's key entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedKey {
    /// The C2SP key name: the part of the vkey before the first `+`.
    pub name: String,
    /// The 4-byte hint `SHA-256(name || 0x0A || 0x01 || public_key)[:4]`: a lookup hint, never an
    /// identity.
    pub id4: [u8; 4],
    pub algorithm: Algorithm,
    /// The raw key: 32 bytes for Ed25519, 1312 for ML-DSA-44.
    pub public_key: Vec<u8>,
    pub key_id: String,
    pub uses: Vec<KeyUse>,
    /// A leaf count: positions `0 .. valid_through_size - 1` are covered.
    pub valid_through_size: Option<u64>,
    /// Present only when the trust file wrote it, so a loaded file renders back byte for byte.
    pub retired: Option<bool>,
}

/// The note key hint of an Ed25519 `public_key` under `name`.
pub fn note_key_hint(name: &str, public_key: &[u8]) -> [u8; 4] {
    typed_key_hint(name, 0x01, public_key)
}

/// The note key hint of a key of signed-note type `key_type`.
pub(crate) fn typed_key_hint(name: &str, key_type: u8, public_key: &[u8]) -> [u8; 4] {
    let mut hasher = Sha256::new();
    hasher.update(name.as_bytes());
    hasher.update([0x0A, key_type]);
    hasher.update(public_key);
    let digest = hasher.finalize();
    [digest[0], digest[1], digest[2], digest[3]]
}

impl PinnedKey {
    /// A pinned Ed25519 key under the loader rules.
    ///
    /// # Errors
    /// The key is non-canonical, not a point, or of small order, or `uses` is empty.
    pub fn new(
        name: &str,
        public_key: [u8; 32],
        uses: Vec<KeyUse>,
    ) -> Result<Self, SignatureError> {
        checked_verifying_key(&public_key)?;
        if uses.is_empty() {
            return Err(SignatureError::Key("a key needs at least one use".into()));
        }
        Ok(Self {
            name: name.to_owned(),
            id4: note_key_hint(name, &public_key),
            algorithm: Algorithm::Ed25519,
            key_id: key_id(Algorithm::Ed25519, &public_key),
            public_key: public_key.to_vec(),
            uses,
            valid_through_size: None,
            retired: None,
        })
    }

    /// A pinned ML-DSA-44 key, as a `maos.verifier-trust.v2` file pins it.
    ///
    /// # Errors
    /// The key is not 1312 bytes, or `uses` is empty.
    pub fn new_ml_dsa_44(
        name: &str,
        public_key: Vec<u8>,
        uses: Vec<KeyUse>,
    ) -> Result<Self, SignatureError> {
        if public_key.len() != ML_DSA_44_PUBLIC_KEY_BYTES {
            return Err(SignatureError::Key("an ML-DSA-44 key is 1312 bytes".into()));
        }
        if uses.is_empty() {
            return Err(SignatureError::Key("a key needs at least one use".into()));
        }
        Ok(Self {
            name: name.to_owned(),
            id4: typed_key_hint(name, 0x06, &public_key),
            algorithm: Algorithm::MlDsa44,
            key_id: key_id(Algorithm::MlDsa44, &public_key),
            public_key,
            uses,
            valid_through_size: None,
            retired: None,
        })
    }

    /// The signed-note type byte of this key.
    pub const fn key_type(&self) -> u8 {
        match self.algorithm {
            Algorithm::Ed25519 => 0x01,
            Algorithm::MlDsa44 => 0x06,
        }
    }

    /// The raw key when it is an Ed25519 one.
    pub fn ed25519(&self) -> Option<[u8; 32]> {
        match self.algorithm {
            Algorithm::Ed25519 => self.public_key.as_slice().try_into().ok(),
            Algorithm::MlDsa44 => None,
        }
    }

    /// The C2SP vkey text: `<name>+<8 lowercase hex of id4>+<base64 of type || public_key>`.
    pub fn vkey(&self) -> String {
        let mut material = Vec::with_capacity(1 + self.public_key.len());
        material.push(self.key_type());
        material.extend_from_slice(&self.public_key);
        format!(
            "{}+{}+{}",
            self.name,
            hex::encode(self.id4),
            crate::note::base64_encode(&material)
        )
    }

    /// Whether this key is an eligible pin for `needed`: it has the use and is not retired.
    pub fn is_eligible(&self, needed: KeyUse) -> bool {
        self.uses.contains(&needed) && self.retired != Some(true)
    }

    /// Whether this key covers the leaf at `index` (a leaf index is covered iff it is below the
    /// bound; no `index + 1` that could overflow).
    pub fn covers_leaf_index(&self, index: u64) -> Result<(), SignatureError> {
        if self.retired == Some(true) || self.valid_through_size.is_some_and(|bound| index >= bound)
        {
            return Err(SignatureError::KeyRetired);
        }
        Ok(())
    }

    /// Whether this key may sign at `covered_size` leaves (`None`: no position is checked, as for
    /// a manifest). A retired key covers nothing; `valid_through_size` bounds the rest.
    pub fn covers(&self, covered_size: Option<u64>) -> Result<(), SignatureError> {
        if self.retired == Some(true) {
            return Err(SignatureError::KeyRetired);
        }
        if let (Some(size), Some(bound)) = (covered_size, self.valid_through_size) {
            if size > bound {
                return Err(SignatureError::KeyRetired);
            }
        }
        Ok(())
    }
}

/// One signature: the shape of `signature_list.entry`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "serde_json::Value")]
pub struct SignatureEntry {
    pub algorithm: String,
    /// 32 lowercase hex characters.
    pub key_id: String,
    /// Lowercase hex: 128 characters for Ed25519, 4840 for ML-DSA-44.
    pub signature: String,
}

#[derive(serde::Deserialize)]
struct RawSignatureEntry {
    algorithm: String,
    key_id: String,
    signature: String,
}

/// An entry is a JSON object: a derived struct would also read a positional array.
impl TryFrom<serde_json::Value> for SignatureEntry {
    type Error = String;

    fn try_from(value: serde_json::Value) -> Result<Self, String> {
        if !value.is_object() {
            return Err("a signature entry must be a JSON object".into());
        }
        let raw: RawSignatureEntry = serde_json::from_value(value).map_err(|e| e.to_string())?;
        Ok(Self {
            algorithm: raw.algorithm,
            key_id: raw.key_id,
            signature: raw.signature,
        })
    }
}

impl SignatureEntry {
    /// Sign `payload` for `purpose`. Callers that hold the evidence key go through
    /// [`crate::evidence_key::EvidenceKey`], which refuses a manifest purpose.
    pub fn sign(
        purpose: &Purpose<'_>,
        payload: &[u8],
        key: &SigningKey,
    ) -> Result<Self, SignatureError> {
        let message = purpose.signed_message(payload)?;
        let public_key = key.verifying_key().to_bytes();
        Ok(Self {
            algorithm: Algorithm::Ed25519.as_str().to_owned(),
            key_id: key_id(Algorithm::Ed25519, &public_key),
            signature: hex::encode(key.sign(&message).to_bytes()),
        })
    }

    /// The contract's `single_signature` for one entry over already-built `message` bytes.
    fn verify_message(
        &self,
        message: &[u8],
        needed: KeyUse,
        keys: &[PinnedKey],
        accept: &[Algorithm],
        covered_size: Option<u64>,
    ) -> Result<(), SignatureError> {
        if decode_lower_hex::<16>(&self.key_id).is_none() {
            return Err(SignatureError::Format(
                "key_id must be 32 lowercase hex characters".into(),
            ));
        }
        let key = keys
            .iter()
            .find(|key| key.key_id == self.key_id && key.uses.contains(&needed))
            .ok_or_else(|| SignatureError::KeyUnknown(self.key_id.clone()))?;
        let named = Algorithm::parse(&self.algorithm)?;
        // The entry names the pinned key's own algorithm; naming another is no signature of that key.
        if named != key.algorithm || !accept.contains(&named) {
            return Err(SignatureError::AlgorithmNotAccepted(self.algorithm.clone()));
        }
        match key.algorithm {
            Algorithm::Ed25519 => {
                let signature: [u8; 64] = decode_lower_hex(&self.signature).ok_or_else(|| {
                    SignatureError::Format("signature must be 128 lowercase hex characters".into())
                })?;
                let public_key = key
                    .ed25519()
                    .ok_or_else(|| SignatureError::Key("an Ed25519 key is 32 bytes".into()))?;
                verify_ed25519(&public_key, message, &signature)?;
            }
            Algorithm::MlDsa44 => {
                let signature: [u8; ML_DSA_44_SIGNATURE_BYTES] = decode_lower_hex(&self.signature)
                    .ok_or_else(|| {
                        SignatureError::Format(
                            "signature must be 4840 lowercase hex characters".into(),
                        )
                    })?;
                let context = match needed {
                    KeyUse::Manifest => MANIFEST_CONTEXT,
                    KeyUse::Checkpoint | KeyUse::Receipt => &[],
                };
                if !verify_ml_dsa_44(&key.public_key, message, context, &signature) {
                    return Err(SignatureError::BadSignature);
                }
            }
        }
        key.covers(covered_size)
    }
}

/// The list type shared by notes, receipts, manifests and the bundle index.
///
/// On the wire it is a JSON list. An element that is not a well-formed entry is skipped when the
/// list is read: one valid entry is enough, so a malformed neighbour must not kill it. A value
/// that is not a list is still refused.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(from = "Vec<serde_json::Value>", into = "Vec<SignatureEntry>")]
pub struct SignatureList(pub Vec<SignatureEntry>);

impl From<Vec<serde_json::Value>> for SignatureList {
    fn from(values: Vec<serde_json::Value>) -> Self {
        Self(
            values
                .into_iter()
                .filter_map(|value| SignatureEntry::try_from(value).ok())
                .collect(),
        )
    }
}

impl From<SignatureList> for Vec<SignatureEntry> {
    fn from(list: SignatureList) -> Self {
        list.0
    }
}

/// FIPS 204 `ML-DSA.Verify` (pure) with ML-DSA-44. Verification only: a wrong length or a malformed key or
/// signature is simply not a valid signature.
#[must_use]
pub fn verify_ml_dsa_44(
    public_key: &[u8],
    message: &[u8],
    context: &[u8],
    signature: &[u8],
) -> bool {
    use ml_dsa::{EncodedSignature, EncodedVerifyingKey, MlDsa44, Signature, VerifyingKey};
    let (Ok(key), Ok(signature)) = (
        EncodedVerifyingKey::<MlDsa44>::try_from(public_key),
        EncodedSignature::<MlDsa44>::try_from(signature),
    ) else {
        return false;
    };
    Signature::<MlDsa44>::decode(&signature).is_some_and(|signature| {
        VerifyingKey::<MlDsa44>::decode(&key).verify_with_context(message, context, &signature)
    })
}

/// A signature as receipts and the bundle index carry it: a key id and a signature, no algorithm
/// (the contract takes the algorithm from the pinned key, never from the artifact).
pub fn verify_detached(
    purpose: &Purpose<'_>,
    payload: &[u8],
    key_id: &str,
    signature_hex: &str,
    keys: &[PinnedKey],
    accept: &[Algorithm],
    covered_size: Option<u64>,
) -> Result<(), SignatureError> {
    let message = purpose.signed_message(payload)?;
    let needed = purpose.key_use();
    let key = keys
        .iter()
        .find(|key| key.key_id == key_id && key.uses.contains(&needed))
        .ok_or_else(|| SignatureError::KeyUnknown(key_id.to_owned()))?;
    SignatureEntry {
        algorithm: key.algorithm.as_str().to_owned(),
        key_id: key_id.to_owned(),
        signature: signature_hex.to_owned(),
    }
    .verify_message(&message, needed, keys, accept, covered_size)
}

impl SignatureList {
    /// A list of the one signature `key` makes over `payload`.
    pub fn signed(
        purpose: &Purpose<'_>,
        payload: &[u8],
        key: &SigningKey,
    ) -> Result<Self, SignatureError> {
        Ok(Self(vec![SignatureEntry::sign(purpose, payload, key)?]))
    }

    pub fn entries(&self) -> &[SignatureEntry] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// One valid entry is enough. An entry is valid when it passes the contract's
    /// `single_signature` against `keys`: the key id selects a pinned key whose use is the
    /// purpose's, the algorithm is accepted, the signature verifies, and the key covers
    /// `covered_size` (a leaf count; `None` for a manifest). An empty list never verifies; when no
    /// entry is valid the error is the first entry's.
    pub fn verify_one(
        &self,
        purpose: &Purpose<'_>,
        payload: &[u8],
        keys: &[PinnedKey],
        accept: &[Algorithm],
        covered_size: Option<u64>,
    ) -> Result<(), SignatureError> {
        if self.0.is_empty() {
            return Err(SignatureError::EmptyList);
        }
        let message = purpose.signed_message(payload)?;
        let needed = purpose.key_use();
        let mut first_error = None;
        for entry in &self.0 {
            match entry.verify_message(&message, needed, keys, accept, covered_size) {
                Ok(()) => return Ok(()),
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        Err(first_error.unwrap_or(SignatureError::EmptyList))
    }
}

/// The Host's signature policy: the accepted algorithms and the number of valid signatures a head
/// needs (`audit_accept_algorithms`, `audit_required_signatures`). Absent keys mean Ed25519 and
/// one valid signature (OD-6 A).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignaturePolicy {
    pub accept_algorithms: Vec<Algorithm>,
    pub required_signatures: u8,
    /// Each of these must appear among the counted signatures of a head (E37 `downgrade_refusal`).
    pub required_algorithms: Vec<Algorithm>,
}

impl Default for SignaturePolicy {
    fn default() -> Self {
        Self {
            accept_algorithms: DEFAULT_ACCEPT.to_vec(),
            required_signatures: 1,
            required_algorithms: Vec::new(),
        }
    }
}

impl SignaturePolicy {
    /// A comma-separated list of algorithm names (the Host file joins an array with `,`): every
    /// element must name an implemented algorithm, once.
    pub fn parse_accept(value: &str) -> Result<Vec<Algorithm>, String> {
        let mut accepted: Vec<Algorithm> = Vec::new();
        for element in value.split(',') {
            let name = element.trim();
            if name.is_empty() {
                return Err("an element must not be empty".into());
            }
            let algorithm = Algorithm::parse(name)
                .map_err(|_| format!("unknown algorithm `{name}` (known: Ed25519, ML-DSA-44)"))?;
            if accepted.contains(&algorithm) {
                return Err(format!("algorithm `{name}` is listed twice"));
            }
            accepted.push(algorithm);
        }
        Ok(accepted)
    }

    /// A whole number from 1 to [`MAX_REQUIRED_SIGNATURES`].
    pub fn parse_required(value: &str) -> Result<u8, String> {
        let parsed: u64 = value
            .trim()
            .parse()
            .map_err(|_| format!("`{value}` is not a whole number"))?;
        if !(1..=MAX_REQUIRED_SIGNATURES).contains(&parsed) {
            return Err(format!(
                "`{value}` is outside 1 to {MAX_REQUIRED_SIGNATURES}"
            ));
        }
        u8::try_from(parsed)
            .map_err(|_| format!("`{value}` is outside 1 to {MAX_REQUIRED_SIGNATURES}"))
    }

    /// The policy the two names give; a name the lookup does not hold keeps its default. A name
    /// that is held but empty is refused, never read as unset: the Host file's overlay treats a
    /// set variable as an override, so reading an empty one as "absent" would silently replace a
    /// file threshold with the default.
    ///
    /// # Errors
    /// A held value the grammar refuses; the text names the environment name.
    pub fn from_lookup(get: &dyn Fn(&str) -> Option<String>) -> Result<Self, String> {
        let mut policy = Self::default();
        if let Some(value) = get(ENV_ACCEPT_ALGORITHMS) {
            policy.accept_algorithms = Self::parse_accept(&value)
                .map_err(|why| format!("{ENV_ACCEPT_ALGORITHMS}: {why}"))?;
        }
        if let Some(value) = get(ENV_REQUIRED_SIGNATURES) {
            policy.required_signatures = Self::parse_required(&value)
                .map_err(|why| format!("{ENV_REQUIRED_SIGNATURES}: {why}"))?;
        }
        Ok(policy)
    }

    /// Refuse a policy this Host can never meet: more required signatures than checkpoint keys
    /// it signs with ([`HOST_CHECKPOINT_KEYS`]).
    pub fn check_signers(&self) -> Result<(), String> {
        if self.required_signatures > HOST_CHECKPOINT_KEYS {
            return Err(format!(
                "audit_required_signatures {} exceeds the {HOST_CHECKPOINT_KEYS} checkpoint key(s) this Host signs with",
                self.required_signatures
            ));
        }
        Ok(())
    }

    /// The policy of the process environment. A variable that is set but not Unicode is refused.
    pub fn from_env() -> Result<Self, String> {
        for name in [ENV_ACCEPT_ALGORITHMS, ENV_REQUIRED_SIGNATURES] {
            if std::env::var_os(name).is_some_and(|value| value.to_str().is_none()) {
                return Err(format!("{name}: the value is not Unicode"));
            }
        }
        Self::from_lookup(&|name| std::env::var_os(name).and_then(|v| v.into_string().ok()))
    }
}
