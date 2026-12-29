//! Story 36.2-C (E36-REQ-162; contract `verifier_trust_file`) — the Rust trust-file loader and
//! producer.
//!
//! A trust file `maos.verifier-trust.v1` is delivered outside the bundle. The loader is strict
//! so its verdicts match the Python verifier on the shared vector set: strict JSON (a duplicate
//! key, a float or a boolean where an integer belongs is refused), exactly the contract's
//! fields, an origin of the form `maos/tlog/v1/<32 lowercase hex>`, a non-empty known `use`, a
//! vkey whose id is derived, and a public key that is canonical (`y` below `p`), a point, and not
//! of small order. A repeated public key is refused.

use std::path::Path;

use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};

use crate::note::base64_decode_canonical;
use crate::signature::{
    checked_verifying_key, note_key_hint, origin_is_well_formed, Algorithm, KeyUse, PinnedKey,
    SignaturePolicy,
};

/// The schema of a file that pins Ed25519 keys only: what a Host writes.
pub const TRUST_SCHEMA: &str = "maos.verifier-trust.v1";
/// The schema that may pin ML-DSA-44 keys and names the algorithms a head must carry (E37, read only).
pub const TRUST_SCHEMA_V2: &str = "maos.verifier-trust.v2";
/// Deepest JSON nesting accepted: the top-level value counts as 1.
pub const MAX_JSON_DEPTH: usize = 16;
/// Largest trust file read.
pub const MAX_TRUST_BYTES: u64 = 64 * 1024 * 1024;

/// Why a trust file was refused. Both are "could not run" (exit 2) in the verifiers: the
/// contract's classes `input_unreadable` and `input_limit`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TrustFileError {
    #[error("{0}")]
    Unreadable(String),
    #[error("{0}")]
    Limit(String),
}

fn unreadable(why: impl Into<String>) -> TrustFileError {
    TrustFileError::Unreadable(why.into())
}

/// A key of a type this build cannot verify (anything but Ed25519, type byte 0x01): it loads,
/// never verifies and counts nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnimplementedKey {
    pub name: String,
    pub id4: [u8; 4],
    pub key_type: u8,
    pub key_bytes: Vec<u8>,
    pub uses: Vec<KeyUse>,
    pub valid_through_size: Option<u64>,
    pub retired: Option<bool>,
}

impl UnimplementedKey {
    /// The vkey text this key was loaded from.
    pub fn vkey(&self) -> String {
        let mut material = Vec::with_capacity(1 + self.key_bytes.len());
        material.push(self.key_type);
        material.extend_from_slice(&self.key_bytes);
        format!(
            "{}+{}+{}",
            self.name,
            hex::encode(self.id4),
            crate::note::base64_encode(&material)
        )
    }
}

/// A loaded trust file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustFile {
    pub origin: String,
    pub keys: Vec<PinnedKey>,
    pub unimplemented: Vec<UnimplementedKey>,
    pub accept_algorithms: Vec<Algorithm>,
    pub required_signatures: usize,
    /// Whether the file is `maos.verifier-trust.v2`.
    pub v2: bool,
    /// Each must appear among the signatures of a head; empty for a v1 file.
    pub required_algorithms: Vec<Algorithm>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTrust {
    schema: String,
    origin: String,
    keys: Vec<RawKey>,
    accept_algorithms: Vec<String>,
    required_signatures: u64,
    #[serde(default, deserialize_with = "present")]
    required_algorithms: Option<Vec<String>>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawKey {
    vkey: String,
    #[serde(rename = "use")]
    uses: Vec<String>,
    #[serde(default, deserialize_with = "present")]
    valid_through_size: Option<u64>,
    #[serde(default, deserialize_with = "present")]
    retired: Option<bool>,
}

/// An optional field that may be left out but never be `null`: the contract permits omission,
/// and a `null` read as "absent" would turn a bounded or retired pin into an unbounded, active one.
fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[derive(serde::Serialize)]
struct OutTrust<'a> {
    schema: &'static str,
    origin: &'a str,
    keys: Vec<OutKey>,
    accept_algorithms: Vec<&'static str>,
    required_signatures: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    required_algorithms: Option<Vec<&'static str>>,
}

#[derive(serde::Serialize)]
struct OutKey {
    vkey: String,
    #[serde(rename = "use")]
    uses: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    valid_through_size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retired: Option<bool>,
}

/// Walks one JSON value and refuses a duplicate object key anywhere in it. It keeps nothing.
struct NoDuplicates;

impl<'de> DeserializeSeed<'de> for NoDuplicates {
    type Value = ();

    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(NoDuplicatesVisitor)
    }
}

struct NoDuplicatesVisitor;

impl<'de> Visitor<'de> for NoDuplicatesVisitor {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a JSON value without a float")
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }

    fn visit_str<E: de::Error>(self, _: &str) -> Result<(), E> {
        Ok(())
    }

    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while seq.next_element_seed(NoDuplicates)?.is_some() {}
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let mut seen = std::collections::HashSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !seen.insert(key.clone()) {
                return Err(de::Error::custom(format!("duplicate key `{key}`")));
            }
            map.next_value_seed(NoDuplicates)?;
        }
        Ok(())
    }
}

/// The deepest nesting of arrays and objects in `bytes`, the top-level value counting as 1. A
/// scan, so a hostile file is stopped before any parser recurses into it.
fn json_depth(bytes: &[u8]) -> usize {
    let (mut depth, mut deepest) = (0usize, 0usize);
    let (mut in_string, mut escaped) = (false, false);
    for &byte in bytes {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' | b'[' => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            b'}' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    deepest
}

fn parse_use(name: &str) -> Result<KeyUse, TrustFileError> {
    KeyUse::parse(name).ok_or_else(|| {
        unreadable(format!(
            "unknown use `{name}` (known: checkpoint, receipt, manifest)"
        ))
    })
}

/// `<name>+<8 lowercase hex>+<base64 of type || key>`: the name holds no `+` and no white space,
/// so the first two `+` split the three parts.
fn parse_vkey(vkey: &str) -> Result<(String, [u8; 4], u8, Vec<u8>), TrustFileError> {
    let bad = |why: &str| unreadable(format!("vkey `{vkey}`: {why}"));
    let (name, rest) = vkey.split_once('+').ok_or_else(|| bad("no key hint"))?;
    let (hint_hex, encoded) = rest.split_once('+').ok_or_else(|| bad("no key material"))?;
    if name.is_empty() || name.chars().any(|c| c.is_whitespace()) {
        return Err(bad("the name is empty or holds white space"));
    }
    let hint = crate::signature::decode_lower_hex::<4>(hint_hex)
        .ok_or_else(|| bad("the hint is not 8 lowercase hex characters"))?;
    let material = base64_decode_canonical(encoded)
        .filter(|decoded| decoded.len() >= 2)
        .ok_or_else(|| bad("the key material is not canonical base64 of a type and a key"))?;
    Ok((name.to_owned(), hint, material[0], material[1..].to_vec()))
}

impl TrustFile {
    /// Read and load a trust file. A file above [`MAX_TRUST_BYTES`] is a limit, not unreadable.
    pub fn load(path: &Path) -> Result<Self, TrustFileError> {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .and_then(|file| file.take(MAX_TRUST_BYTES + 1).read_to_end(&mut bytes))
            .map_err(|e| unreadable(format!("{}: {e}", path.display())))?;
        if bytes.len() as u64 > MAX_TRUST_BYTES {
            return Err(TrustFileError::Limit(format!(
                "{}: larger than {MAX_TRUST_BYTES} bytes",
                path.display()
            )));
        }
        Self::parse(&bytes)
    }

    /// Load a trust file from its bytes under every rule of the contract's `verifier_trust_file`.
    pub fn parse(bytes: &[u8]) -> Result<Self, TrustFileError> {
        if bytes.len() as u64 > MAX_TRUST_BYTES {
            return Err(TrustFileError::Limit(format!(
                "larger than {MAX_TRUST_BYTES} bytes"
            )));
        }
        if json_depth(bytes) > MAX_JSON_DEPTH {
            return Err(TrustFileError::Limit(format!(
                "JSON nesting deeper than {MAX_JSON_DEPTH}"
            )));
        }
        let mut probe = serde_json::Deserializer::from_slice(bytes);
        NoDuplicates
            .deserialize(&mut probe)
            .and_then(|()| probe.end())
            .map_err(|e| unreadable(format!("not strict JSON: {e}")))?;
        // Only JSON objects: a struct reads a positional array too, which no trust file is.
        let value: serde_json::Value = serde_json::from_slice(bytes)
            .map_err(|e| unreadable(format!("not a {TRUST_SCHEMA} file: {e}")))?;
        let objects_only = value.as_object().is_some_and(|root| {
            root.get("keys")
                .and_then(serde_json::Value::as_array)
                .is_none_or(|keys| keys.iter().all(serde_json::Value::is_object))
        });
        if !objects_only {
            return Err(unreadable(
                "the trust file and every key entry must be JSON objects",
            ));
        }
        let raw: RawTrust = serde_json::from_value(value)
            .map_err(|e| unreadable(format!("not a {TRUST_SCHEMA} file: {e}")))?;
        let v2 = match raw.schema.as_str() {
            TRUST_SCHEMA => false,
            TRUST_SCHEMA_V2 => true,
            other => {
                return Err(unreadable(format!(
                    "schema `{other}` is not `{TRUST_SCHEMA}` or `{TRUST_SCHEMA_V2}`"
                )))
            }
        };
        if raw.required_algorithms.is_some() != v2 {
            return Err(unreadable(format!(
                "`required_algorithms` belongs to a {TRUST_SCHEMA_V2} file, and each one has it"
            )));
        }
        if !origin_is_well_formed(&raw.origin) {
            return Err(unreadable(format!(
                "origin `{}` is not maos/tlog/v1/<32 lowercase hex>",
                raw.origin
            )));
        }
        let mut keys: Vec<PinnedKey> = Vec::new();
        let mut unimplemented: Vec<UnimplementedKey> = Vec::new();
        let mut seen_raw: Vec<Vec<u8>> = Vec::new();
        let mut checkpoint_keys = 0usize;
        for raw_key in &raw.keys {
            if raw_key.uses.is_empty() {
                return Err(unreadable(format!(
                    "vkey `{}`: `use` must not be empty",
                    raw_key.vkey
                )));
            }
            let uses = raw_key
                .uses
                .iter()
                .map(|name| parse_use(name))
                .collect::<Result<Vec<_>, _>>()?;
            if uses.contains(&KeyUse::Checkpoint) {
                checkpoint_keys += 1;
            }
            let (name, hint, key_type, key_bytes) = parse_vkey(&raw_key.vkey)?;
            let derived = note_key_hint_for_type(&name, key_type, &key_bytes);
            if derived != hint {
                return Err(unreadable(format!(
                    "vkey `{}`: the key hint is not derived from the name and key",
                    raw_key.vkey
                )));
            }
            // One key is one pin, whatever type tag it carries.
            if seen_raw.contains(&key_bytes) {
                return Err(unreadable(format!(
                    "vkey `{}`: the public key is pinned twice",
                    raw_key.vkey
                )));
            }
            seen_raw.push(key_bytes.clone());
            if v2 && key_type == 0x06 {
                let mut pinned = PinnedKey::new_ml_dsa_44(&name, key_bytes, uses)
                    .map_err(|e| unreadable(format!("vkey `{}`: {e}", raw_key.vkey)))?;
                pinned.valid_through_size = raw_key.valid_through_size;
                pinned.retired = raw_key.retired;
                keys.push(pinned);
                continue;
            }
            if key_type != 0x01 {
                unimplemented.push(UnimplementedKey {
                    name,
                    id4: hint,
                    key_type,
                    key_bytes,
                    uses,
                    valid_through_size: raw_key.valid_through_size,
                    retired: raw_key.retired,
                });
                continue;
            }
            let public_key: [u8; 32] = key_bytes.try_into().map_err(|_| {
                unreadable(format!(
                    "vkey `{}`: an Ed25519 key is 32 bytes",
                    raw_key.vkey
                ))
            })?;
            checked_verifying_key(&public_key)
                .map_err(|e| unreadable(format!("vkey `{}`: {e}", raw_key.vkey)))?;
            if keys.iter().any(|held| held.public_key == public_key) {
                return Err(unreadable(format!(
                    "vkey `{}`: the public key is pinned twice",
                    raw_key.vkey
                )));
            }
            let mut pinned = PinnedKey::new(&name, public_key, uses)
                .map_err(|e| unreadable(format!("vkey `{}`: {e}", raw_key.vkey)))?;
            pinned.valid_through_size = raw_key.valid_through_size;
            pinned.retired = raw_key.retired;
            keys.push(pinned);
        }
        let algorithms = |field: &str, names: &[String]| {
            let mut list: Vec<Algorithm> = Vec::new();
            for name in names {
                // A v1 file knows Ed25519 only.
                let algorithm = Algorithm::parse(name)
                    .ok()
                    .filter(|algorithm| v2 || *algorithm == Algorithm::Ed25519)
                    .ok_or_else(|| unreadable(format!("{field}: unknown algorithm `{name}`")))?;
                if !list.contains(&algorithm) {
                    list.push(algorithm);
                }
            }
            Ok::<_, TrustFileError>(list)
        };
        let accept_algorithms = algorithms("accept_algorithms", &raw.accept_algorithms)?;
        let required_algorithms = algorithms(
            "required_algorithms",
            raw.required_algorithms.as_deref().unwrap_or_default(),
        )?;
        let required = usize::try_from(raw.required_signatures)
            .ok()
            .filter(|required| (1..=checkpoint_keys).contains(required))
            .ok_or_else(|| {
                unreadable(format!(
                    "required_signatures {} is outside 1 to {checkpoint_keys}, the number of checkpoint keys",
                    raw.required_signatures
                ))
            })?;
        Ok(Self {
            origin: raw.origin,
            keys,
            unimplemented,
            accept_algorithms,
            required_signatures: required,
            v2,
            required_algorithms,
        })
    }

    /// The public keys pinned here for use `manifest` and not retired, in file order.
    pub fn manifest_pins(&self) -> Vec<[u8; 32]> {
        self.keys
            .iter()
            .filter(|key| key.is_eligible(KeyUse::Manifest))
            .filter_map(PinnedKey::ed25519)
            .collect()
    }

    /// Whether `public_key` is pinned here for use `manifest` and not retired. A manifest key has
    /// no size bound (contract: the retired flag only).
    pub fn pins_manifest_key(&self, public_key: &[u8; 32]) -> bool {
        self.keys
            .iter()
            .any(|key| key.public_key == *public_key && key.is_eligible(KeyUse::Manifest))
    }

    /// The trust file a Host writes: `keys` pinned under `origin` with the Host's policy. Absent
    /// Host keys give the policy's default, Ed25519 and one valid signature (OD-6 A).
    ///
    /// # Errors
    /// The origin is malformed, or the policy requires more signatures than there are
    /// checkpoint keys.
    pub fn for_host(
        origin: &str,
        keys: Vec<PinnedKey>,
        policy: &SignaturePolicy,
    ) -> Result<Self, TrustFileError> {
        let file = Self {
            origin: origin.to_owned(),
            keys,
            unimplemented: Vec::new(),
            accept_algorithms: policy.accept_algorithms.clone(),
            required_signatures: usize::from(policy.required_signatures),
            v2: false,
            required_algorithms: Vec::new(),
        };
        // The file a Host writes must be one the loader accepts.
        Self::parse(&file.render()?)?;
        Ok(file)
    }

    /// The file as the producer writes it: indented JSON in the contract's field order, with one
    /// LF at the end.
    pub fn render(&self) -> Result<Vec<u8>, TrustFileError> {
        let out = OutTrust {
            schema: if self.v2 {
                TRUST_SCHEMA_V2
            } else {
                TRUST_SCHEMA
            },
            origin: &self.origin,
            keys: self
                .keys
                .iter()
                .map(|key| OutKey {
                    vkey: key.vkey(),
                    uses: key.uses.iter().map(|u| u.as_str()).collect(),
                    valid_through_size: key.valid_through_size,
                    retired: key.retired,
                })
                .chain(self.unimplemented.iter().map(|key| OutKey {
                    vkey: key.vkey(),
                    uses: key.uses.iter().map(|u| u.as_str()).collect(),
                    valid_through_size: key.valid_through_size,
                    retired: key.retired,
                }))
                .collect(),
            accept_algorithms: self.accept_algorithms.iter().map(|a| a.as_str()).collect(),
            required_signatures: self.required_signatures,
            required_algorithms: self.v2.then(|| {
                self.required_algorithms
                    .iter()
                    .map(|a| a.as_str())
                    .collect()
            }),
        };
        let mut bytes = serde_json::to_vec_pretty(&out)
            .map_err(|e| unreadable(format!("cannot render the trust file: {e}")))?;
        bytes.push(b'\n');
        Ok(bytes)
    }
}

/// `SHA-256(name || 0x0A || type || key)[:4]` for any key type: Ed25519 (type 0x01) is
/// [`note_key_hint`].
fn note_key_hint_for_type(name: &str, key_type: u8, key_bytes: &[u8]) -> [u8; 4] {
    use sha2::{Digest, Sha256};
    if key_type == 0x01 {
        return note_key_hint(name, key_bytes);
    }
    let mut hasher = Sha256::new();
    hasher.update(name.as_bytes());
    hasher.update([0x0A, key_type]);
    hasher.update(key_bytes);
    let digest = hasher.finalize();
    [digest[0], digest[1], digest[2], digest[3]]
}
