//! Story 22-6 (ADR-072) — sealed audit segments: the `maos.audit-segment.v1` manifest, its
//! signature, its digests, the segment chain and the merged read over segments ∪ live.
//!
//! A segment is a SQLite file holding a prefix of the Transparency Log with its original
//! insertion ids, plus a signed JSON manifest naming the file's sha256, a content digest over
//! every row and side row, the Merkle root over the frame ids, the predecessor manifest's
//! sha256 and (when the Host has one) the region. Signing reuses the sealed-export primitives:
//! canonical JSON, sha256, Ed25519, and the region-derived key. The verifier never reads the
//! `attester_pubkey` the manifest carries (R-RG1).
//!
//! Boundary (RELEASE-HOLDS, "bounded audit store"): a signature proves that the holder of the
//! operator audit key sealed these bytes. It does not prove the rows are complete or that they
//! were written at their stated times, and the chain detects a missing, reordered or forked
//! segment only between segments that are present.

use crate::sealed_export::{
    canonicalize_value, derive_pubkey, derive_region_signing_seed, SignatureBlock,
};
use crate::signature::{
    self, Algorithm, KeyUse, PinnedKey, Purpose, SignatureEntry, SignatureError, SignatureList,
    DEFAULT_ACCEPT,
};
use ed25519_dalek::SigningKey;
use maos_domain::region::Region;
use rusqlite::types::Value;
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// The manifest schema id `maosctl audit verify-bundle` dispatches on.
pub const SEGMENT_SCHEMA: &str = "maos.audit-segment.v1";
/// Read, never written here (E37 OD-4a): a manifest that is its signature list only, ML-DSA-44 entries allowed.
pub const SEGMENT_SCHEMA_V2: &str = "maos.audit-segment.v2";
/// Intent of the live-log row journaled before an expired segment is unlinked.
pub const SEGMENT_EXPIRED_INTENT: &str = "audit.segment.expired";
const CONTENT_DOMAIN: &[u8] = b"maos.audit-segment.content.v1\n";

const LOG_COLUMNS: &str =
    "rowid, frame_id, timestamp_ns, spirit_pid, from_spirit_id, to_spirit_id, \
    boot_nonce, capability_token, kind, intent, correlation_id, payload_redacted, origin";
/// `(table, columns, order by)` — the side tables that move with their frames.
const SIDE_TABLES: [(&str, &str, &str); 4] = [
    (
        "transparency_log_retractions",
        "original_frame_id, retract_frame_id, retracted_at_ns",
        "original_frame_id",
    ),
    (
        "transparency_log_recipients",
        "frame_id, recipient_pid, recipient_spirit_id, recipient_role",
        "frame_id, recipient_pid",
    ),
    (
        "transparency_log_consent",
        "frame_id, consent_id, granter_spirit_id, granter_host_id, granter_role, \
         granted_at_key, intent_class, valid_until_key, recall_policy",
        "frame_id",
    ),
    (
        "transparency_log_consent_ruptures",
        "rupture_frame_id, recipient_pid, granter_spirit_id, granter_host_id, intent_class",
        "rupture_frame_id, recipient_pid",
    ),
];

#[derive(Debug, thiserror::Error)]
pub enum SegmentError {
    #[error("i/o: {0}")]
    Io(String),
    #[error("manifest is not valid JSON of the segment schema: {0}")]
    Parse(String),
    #[error("manifest schema_version is `{0}`, not `{SEGMENT_SCHEMA}`")]
    Schema(String),
    #[error("invalid key or signature material: {0}")]
    Key(String),
    #[error("signature verification failed")]
    Signature,
    #[error("algorithm `{0}` is not in the accepted list")]
    AlgorithmNotAccepted(String),
    #[error("no valid signature: {0}")]
    NoValidSignature(String),
    #[error("segment file `{0}` is missing beside its manifest")]
    MissingFile(String),
    #[error("segment file digest mismatch (manifest {manifest}, file {actual})")]
    FileDigest { manifest: String, actual: String },
    #[error("segment content digest mismatch (manifest {manifest}, recomputed {actual})")]
    ContentDigest { manifest: String, actual: String },
    #[error("segment Merkle root mismatch (manifest {manifest}, recomputed {actual})")]
    MerkleRoot { manifest: String, actual: String },
    #[error("segment shape mismatch: {0}")]
    Shape(String),
    #[error("sqlite: {0}")]
    Sqlite(String),
}

impl From<rusqlite::Error> for SegmentError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error.to_string())
    }
}

/// The signed manifest. `signature_block` and `signatures` are absent while signing and
/// verifying (the digest covers every other field, so a tamper of any of them, the region
/// included, breaks it). A manifest is dual-written: `signature_block` is the schema v1 block an
/// older reader checks, `signatures` the shared signature list beside it. The signed digest is
/// the one schema v1 has always had: an older reader drops `signatures` when it parses.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SegmentManifest {
    pub schema_version: String,
    pub seq: u64,
    /// The sibling file name, `<seq:010>.sqlite`.
    pub file: String,
    /// Exclusive lower bound of the insertion ids the segment holds.
    pub after_rowid: i64,
    pub first_rowid: i64,
    pub last_rowid: i64,
    pub row_count: u64,
    pub min_timestamp_ns: i64,
    pub max_timestamp_ns: i64,
    pub file_sha256: String,
    pub content_digest: String,
    pub merkle_root: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prev_manifest_sha256: Option<String>,
    /// Digests of every earlier manifest of this segment a re-seal replaced, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub supersedes: Vec<String>,
    /// Frame ids (hex) a forget scrubbed in this segment, across all re-seals.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scrubbed_frame_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_block: Option<SignatureBlock>,
    /// The signature list (contract `signature_list.segment_manifest`). When present and not
    /// empty it decides; an empty list holds no valid signature and never falls back to
    /// `signature_block`; absent, the block decides.
    #[serde(
        default,
        deserialize_with = "present_signature_list",
        skip_serializing_if = "Option::is_none"
    )]
    pub signatures: Option<SignatureList>,
}

/// A missing `signatures` field is `None`; a present one must be a list. JSON `null` is not a
/// list, so it is refused here instead of reading as "absent" and falling back to the block.
fn present_signature_list<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<SignatureList>, D::Error> {
    <SignatureList as serde::Deserialize>::deserialize(deserializer).map(Some)
}

/// What `seal_segment` needs beyond the file itself.
#[derive(Debug, Clone)]
pub struct SealParams {
    pub seq: u64,
    pub file_name: String,
    pub after_rowid: i64,
    pub first_rowid: i64,
    pub last_rowid: i64,
    pub row_count: u64,
    pub min_timestamp_ns: i64,
    pub max_timestamp_ns: i64,
    pub prev_manifest_sha256: Option<String>,
    /// The manifest file this seal replaces (a re-seal after a forget).
    pub replaces_manifest: Option<PathBuf>,
    pub scrubbed_frame_ids: Vec<String>,
    pub region: Option<Region>,
    pub host: Option<String>,
}

fn feed(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u64).to_be_bytes());
    hasher.update(bytes);
}

fn feed_value(hasher: &mut Sha256, value: &Value) {
    match value {
        Value::Null => hasher.update([0u8]),
        Value::Integer(n) => {
            hasher.update([1u8]);
            hasher.update(n.to_be_bytes());
        }
        Value::Real(f) => {
            hasher.update([2u8]);
            hasher.update(f.to_bits().to_be_bytes());
        }
        Value::Text(text) => {
            hasher.update([3u8]);
            feed(hasher, text.as_bytes());
        }
        Value::Blob(blob) => {
            hasher.update([4u8]);
            feed(hasher, blob);
        }
    }
}

/// sha256 of a file (hex).
pub fn file_sha256(path: &Path) -> Result<String, SegmentError> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)
        .map_err(|e| SegmentError::Io(format!("{}: {e}", path.display())))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|e| SegmentError::Io(e.to_string()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn open_segment_readonly(path: &Path) -> Result<Connection, SegmentError> {
    Ok(maos_tlog::open_log_connection(
        path,
        maos_tlog::LogRole::ReadOnly,
    )?)
}

/// The digest over every column of every row (insertion order) and every side row (key order).
pub fn content_digest(conn: &Connection) -> Result<String, SegmentError> {
    let mut hasher = Sha256::new();
    hasher.update(CONTENT_DOMAIN);
    let mut feed_table = |name: &str, columns: &str, order: &str| -> Result<(), SegmentError> {
        feed(&mut hasher, name.as_bytes());
        let mut statement =
            conn.prepare(&format!("SELECT {columns} FROM {name} ORDER BY {order}"))?;
        let width = statement.column_count();
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            for index in 0..width {
                feed_value(&mut hasher, &row.get::<_, Value>(index)?);
            }
        }
        Ok(())
    };
    feed_table("transparency_log", LOG_COLUMNS, "rowid")?;
    for (table, columns, order) in SIDE_TABLES {
        feed_table(table, columns, order)?;
    }
    Ok(hex::encode(hasher.finalize()))
}

/// The Merkle root over the segment's frame ids (all-zero for an empty segment).
pub fn merkle_root(conn: &Connection) -> Result<String, SegmentError> {
    let mut statement = conn.prepare("SELECT frame_id FROM transparency_log ORDER BY frame_id")?;
    let ids = statement
        .query_map([], |row| {
            let blob: Vec<u8> = row.get(0)?;
            <[u8; 16]>::try_from(blob.as_slice()).map_err(|_| {
                rusqlite::Error::InvalidParameterName(format!(
                    "frame_id must be 16 bytes, got {}",
                    blob.len()
                ))
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if ids.is_empty() {
        return Ok(hex::encode([0u8; 32]));
    }
    Ok(hex::encode(
        crate::erasure::merkle::build_tree_from_frame_ids(&ids).root,
    ))
}

/// The seed that signs manifests (and, through the evidence subkey derivation, notes, receipts and
/// the index): the base seed, or the region-derived seed when the Host has a region.
pub(crate) fn signing_seed(
    seed: &[u8; 32],
    region: Option<&str>,
) -> Result<[u8; 32], SegmentError> {
    match region {
        Some(tag) => {
            let region = Region::canonicalize(tag)
                .map_err(|e| SegmentError::Key(format!("invalid region tag: {e}")))?;
            Ok(derive_region_signing_seed(seed, &region))
        }
        None => Ok(*seed),
    }
}

/// The key that must have signed a manifest claiming `region`, from the operator base seed.
pub fn expected_pubkey(seed: &[u8; 32], region: Option<&str>) -> Result<[u8; 32], SegmentError> {
    Ok(derive_pubkey(&signing_seed(seed, region)?))
}

fn signed_bytes(manifest: &SegmentManifest) -> Result<[u8; 32], SegmentError> {
    let mut unsigned = manifest.clone();
    unsigned.signature_block = None;
    unsigned.signatures = None;
    let canonical =
        canonicalize_value(&unsigned).map_err(|e| SegmentError::Parse(e.to_string()))?;
    Ok(Sha256::digest(canonical).into())
}

/// Digest the finished segment file, sign the manifest, and return its bytes and sha256.
pub fn seal_segment(
    segment_path: &Path,
    params: &SealParams,
    seed: &[u8; 32],
) -> Result<(Vec<u8>, String), SegmentError> {
    let conn = open_segment_readonly(segment_path)?;
    let mut supersedes = Vec::new();
    let mut scrubbed: std::collections::BTreeSet<String> =
        params.scrubbed_frame_ids.iter().cloned().collect();
    if let Some(old_path) = &params.replaces_manifest {
        let old_bytes = std::fs::read(old_path)
            .map_err(|e| SegmentError::Io(format!("{}: {e}", old_path.display())))?;
        let old: SegmentManifest =
            serde_json::from_slice(&old_bytes).map_err(|e| SegmentError::Parse(e.to_string()))?;
        supersedes = old.supersedes;
        supersedes.push(sha256_hex(&old_bytes));
        scrubbed.extend(old.scrubbed_frame_ids);
    }
    let mut manifest = SegmentManifest {
        schema_version: SEGMENT_SCHEMA.to_string(),
        seq: params.seq,
        file: params.file_name.clone(),
        after_rowid: params.after_rowid,
        first_rowid: params.first_rowid,
        last_rowid: params.last_rowid,
        row_count: params.row_count,
        min_timestamp_ns: params.min_timestamp_ns,
        max_timestamp_ns: params.max_timestamp_ns,
        file_sha256: file_sha256(segment_path)?,
        content_digest: content_digest(&conn)?,
        merkle_root: merkle_root(&conn)?,
        prev_manifest_sha256: params.prev_manifest_sha256.clone(),
        supersedes,
        scrubbed_frame_ids: scrubbed.into_iter().collect(),
        region: params.region.as_ref().map(|r| r.as_str().to_string()),
        host: params.host.clone(),
        signature_block: None,
        signatures: None,
    };
    sign_manifest(&mut manifest, seed)?;
    let bytes =
        serde_json::to_vec_pretty(&manifest).map_err(|e| SegmentError::Parse(e.to_string()))?;
    let sha = sha256_hex(&bytes);
    Ok((bytes, sha))
}

/// Sign `manifest` over every field but the signatures, with the base `seed` (the key is
/// region-derived when the manifest claims a region). Both forms are written: the schema v1
/// `signature_block` and the `signatures` list, over the same digest. Ed25519 is deterministic,
/// so the two carry the same signature bytes.
pub fn sign_manifest(manifest: &mut SegmentManifest, seed: &[u8; 32]) -> Result<(), SegmentError> {
    let digest = signed_bytes(manifest)?;
    let key = SigningKey::from_bytes(&signing_seed(seed, manifest.region.as_deref())?);
    let entry = SignatureEntry::sign(&Purpose::Manifest, &digest, &key)
        .map_err(|e| SegmentError::Key(e.to_string()))?;
    manifest.signature_block = Some(SignatureBlock {
        algorithm: Algorithm::Ed25519.as_str().to_string(),
        attester_pubkey: hex::encode(key.verifying_key().to_bytes()),
        signature: entry.signature.clone(),
    });
    manifest.signatures = Some(SignatureList(vec![entry]));
    Ok(())
}

/// Parse a manifest, refusing any other schema.
pub fn parse_manifest(bytes: &[u8]) -> Result<SegmentManifest, SegmentError> {
    // A derived struct also reads a positional array, which no manifest is: the file and its
    // signature block must be JSON objects.
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| SegmentError::Parse(e.to_string()))?;
    let block_ok = value
        .get("signature_block")
        .is_none_or(|block| block.is_null() || block.is_object());
    if !value.is_object() || !block_ok {
        return Err(SegmentError::Parse(
            "the manifest and its signature_block must be JSON objects".into(),
        ));
    }
    let manifest: SegmentManifest =
        serde_json::from_value(value).map_err(|e| SegmentError::Parse(e.to_string()))?;
    match manifest.schema_version.as_str() {
        SEGMENT_SCHEMA => Ok(manifest),
        SEGMENT_SCHEMA_V2
            if manifest.signature_block.is_none()
                && manifest.signatures.as_ref().is_some_and(|l| !l.is_empty()) =>
        {
            Ok(manifest)
        }
        SEGMENT_SCHEMA_V2 => Err(SegmentError::Parse(
            "a v2 manifest has a non-empty signature list and no signature_block".into(),
        )),
        _ => Err(SegmentError::Schema(manifest.schema_version)),
    }
}

/// The 32 bytes a manifest signature covers: SHA-256 of the canonical JSON (sorted keys, compact)
/// of the manifest struct without `signature_block` and `signatures`. It is the digest schema v1
/// has always signed, so every manifest issued before the signature list still verifies.
pub fn manifest_digest(manifest: &SegmentManifest) -> Result<[u8; 32], SegmentError> {
    signed_bytes(manifest)
}

fn signature_failure(error: SignatureError) -> SegmentError {
    match error {
        SignatureError::BadSignature => SegmentError::Signature,
        SignatureError::AlgorithmNotAccepted(name) => SegmentError::AlgorithmNotAccepted(name),
        SignatureError::Key(why) => SegmentError::Key(why),
        other => SegmentError::NoValidSignature(other.to_string()),
    }
}

/// The signature check alone: `pubkey` must be the key that signs for the manifest's claimed
/// region. Only Ed25519 is accepted; see [`verify_manifest_signature_accepting`].
pub fn verify_manifest_signature(
    manifest: &SegmentManifest,
    pubkey: &[u8; 32],
) -> Result<(), SegmentError> {
    verify_manifest_signature_accepting(manifest, pubkey, &DEFAULT_ACCEPT)
}

/// The signature check under an accepted-algorithm list (E36-REQ-62). One valid signature from
/// `pubkey`, pinned for use `manifest`, is enough:
/// - `signatures` present and not empty: an entry is valid when its key id selects `pubkey`, its
///   algorithm is accepted and its signature verifies over the manifest digest;
/// - `signatures` present and empty: no valid signature, whatever `signature_block` holds;
/// - `signatures` absent: `signature_block` is the one signature; the algorithm it names must be
///   accepted.
///
/// A manifest with neither field has no valid signature, so stripping them never passes.
pub fn verify_manifest_signature_accepting(
    manifest: &SegmentManifest,
    pubkey: &[u8; 32],
    accept: &[Algorithm],
) -> Result<(), SegmentError> {
    let digest = signed_bytes(manifest)?;
    if let Some(list) = &manifest.signatures {
        let pinned = PinnedKey::new("manifest", *pubkey, vec![KeyUse::Manifest])
            .map_err(|e| SegmentError::Key(e.to_string()))?;
        return list
            .verify_one(&Purpose::Manifest, &digest, &[pinned], accept, None)
            .map_err(signature_failure);
    }
    // A block-only document is what a legacy (schema v1) manifest looks like. That is why the
    // block path exists: it is the one signature of a manifest issued before the list. The
    // "stripping cannot raise a count" guarantee therefore holds for dual-written manifests:
    // removing their list leaves the same one signature (never a second), and removing both
    // fields leaves none.
    let block = manifest.signature_block.as_ref().ok_or_else(|| {
        SegmentError::NoValidSignature(
            "the manifest carries neither signatures nor signature_block".into(),
        )
    })?;
    check_declared_algorithm(block, accept)?;
    let attester: [u8; 32] =
        signature::decode_lower_hex(&block.attester_pubkey).ok_or_else(|| {
            SegmentError::NoValidSignature(
                "attester_pubkey is not 64 lowercase hex characters".into(),
            )
        })?;
    if attester != *pubkey {
        return Err(SegmentError::NoValidSignature(
            "attester_pubkey is not the pinned key".into(),
        ));
    }
    let signature: [u8; 64] = signature::decode_lower_hex(&block.signature).ok_or_else(|| {
        SegmentError::NoValidSignature("signature is not 128 lowercase hex characters".into())
    })?;
    signature::verify_ed25519(pubkey, &digest, &signature).map_err(signature_failure)
}

/// A manifest against an auditor's pinned keys of either algorithm (E37): one valid entry, and a valid
/// entry of every algorithm in `required`. A schema v1 manifest without a list is its Ed25519 block.
pub fn verify_manifest_pinned(
    manifest: &SegmentManifest,
    keys: &[PinnedKey],
    accept: &[Algorithm],
    required: &[Algorithm],
) -> Result<(), SegmentError> {
    let manifest_keys: Vec<PinnedKey> = keys
        .iter()
        .filter(|key| key.is_eligible(KeyUse::Manifest))
        .cloned()
        .collect();
    let Some(list) = &manifest.signatures else {
        if let Some(missing) = required.iter().find(|a| **a != Algorithm::Ed25519) {
            return Err(SegmentError::NoValidSignature(format!(
                "no valid {} signature",
                missing.as_str()
            )));
        }
        return manifest_keys
            .iter()
            .filter_map(PinnedKey::ed25519)
            .map(|key| verify_manifest_signature_accepting(manifest, &key, accept))
            .find(Result::is_ok)
            .unwrap_or_else(|| {
                Err(SegmentError::NoValidSignature(
                    "no pinned manifest key signed".into(),
                ))
            });
    };
    let digest = signed_bytes(manifest)?;
    list.verify_one(&Purpose::Manifest, &digest, &manifest_keys, accept, None)
        .map_err(signature_failure)?;
    for algorithm in required {
        let of_algorithm: Vec<PinnedKey> = manifest_keys
            .iter()
            .filter(|key| key.algorithm == *algorithm)
            .cloned()
            .collect();
        if list
            .verify_one(&Purpose::Manifest, &digest, &of_algorithm, accept, None)
            .is_err()
        {
            return Err(SegmentError::NoValidSignature(format!(
                "no valid {} signature",
                algorithm.as_str()
            )));
        }
    }
    Ok(())
}

fn check_declared_algorithm(
    block: &SignatureBlock,
    accept: &[Algorithm],
) -> Result<(), SegmentError> {
    if Algorithm::parse(&block.algorithm).is_ok_and(|named| accept.contains(&named)) {
        Ok(())
    } else {
        Err(SegmentError::AlgorithmNotAccepted(block.algorithm.clone()))
    }
}

/// E36-REQ-62 at the verb boundary: a `signature_block` naming an algorithm outside `accept` is
/// refused even when the `signatures` list carries a valid entry. This is a gate on what the
/// document declares; which signature decides is still [`verify_manifest_signature_accepting`].
pub fn check_declared_algorithms(
    manifest: &SegmentManifest,
    accept: &[Algorithm],
) -> Result<(), SegmentError> {
    match &manifest.signature_block {
        Some(block) => check_declared_algorithm(block, accept),
        None => Ok(()),
    }
}

/// Verify one segment from its manifest and sibling file: the signature, then the file digest,
/// the content digest, the Merkle root and the claimed shape recomputed from the file.
pub fn verify_segment(
    manifest_path: &Path,
    pubkey: &[u8; 32],
) -> Result<SegmentManifest, SegmentError> {
    verify_segment_accepting(manifest_path, pubkey, &DEFAULT_ACCEPT)
}

/// [`verify_segment`] under an accepted-algorithm list.
pub fn verify_segment_accepting(
    manifest_path: &Path,
    pubkey: &[u8; 32],
    accept: &[Algorithm],
) -> Result<SegmentManifest, SegmentError> {
    let bytes = std::fs::read(manifest_path)
        .map_err(|e| SegmentError::Io(format!("{}: {e}", manifest_path.display())))?;
    let manifest = parse_manifest(&bytes)?;
    check_declared_algorithms(&manifest, accept)?;
    verify_manifest_signature_accepting(&manifest, pubkey, accept)?;
    verify_segment_file(manifest_path, &manifest)?;
    Ok(manifest)
}

/// Everything except the signature (also the structural check `verify-segments` runs when it has
/// no key, before it reports that signatures were not checked).
pub fn verify_segment_file(
    manifest_path: &Path,
    manifest: &SegmentManifest,
) -> Result<(), SegmentError> {
    let dir = manifest_path.parent().unwrap_or_else(|| Path::new("."));
    if manifest.file.contains('/') || manifest.file.contains('\\') || manifest.file.contains("..") {
        return Err(SegmentError::Shape(format!(
            "file name `{}` is not a sibling",
            manifest.file
        )));
    }
    let file = dir.join(&manifest.file);
    if !file.is_file() {
        return Err(SegmentError::MissingFile(manifest.file.clone()));
    }
    let actual = file_sha256(&file)?;
    if actual != manifest.file_sha256 {
        return Err(SegmentError::FileDigest {
            manifest: manifest.file_sha256.clone(),
            actual,
        });
    }
    let conn = open_segment_readonly(&file)?;
    let content = content_digest(&conn)?;
    if content != manifest.content_digest {
        return Err(SegmentError::ContentDigest {
            manifest: manifest.content_digest.clone(),
            actual: content,
        });
    }
    let root = merkle_root(&conn)?;
    if root != manifest.merkle_root {
        return Err(SegmentError::MerkleRoot {
            manifest: manifest.merkle_root.clone(),
            actual: root,
        });
    }
    let (rows, first, last, min_ts, max_ts): (i64, i64, i64, i64, i64) = conn.query_row(
        "SELECT count(*), coalesce(min(rowid),0), coalesce(max(rowid),0), \
         coalesce(min(timestamp_ns),0), coalesce(max(timestamp_ns),0) FROM transparency_log",
        [],
        |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        },
    )?;
    if rows as u64 != manifest.row_count
        || first != manifest.first_rowid
        || last != manifest.last_rowid
        || min_ts != manifest.min_timestamp_ns
        || max_ts != manifest.max_timestamp_ns
        || first <= manifest.after_rowid
    {
        return Err(SegmentError::Shape(format!(
            "file holds {rows} rows over ids {first}..={last}; manifest claims {} rows over {}..={} after {}",
            manifest.row_count, manifest.first_rowid, manifest.last_rowid, manifest.after_rowid
        )));
    }
    Ok(())
}

// ── the chain ───────────────────────────────────────────────────────────────

/// One `audit.segment.expired` row of the live log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpiredSegment {
    pub seq: u64,
    pub manifest_sha256: String,
}

/// The expiry rows a Transparency Log journaled (they explain a gap in the chain).
pub fn expired_segments(db_path: &Path) -> Result<Vec<ExpiredSegment>, crate::AuditError> {
    // Lenient on purpose: this reader exists to explain a chain with holes, so a registered
    // segment that is missing must not stop it from reading the rows that do exist.
    let mut found = Vec::new();
    for conn in open_sources(db_path, false)? {
        let mut statement = conn
            .prepare("SELECT payload_redacted FROM transparency_log WHERE intent = ?1")
            .map_err(crate::AuditError::Read)?;
        let payloads = statement
            .query_map([SEGMENT_EXPIRED_INTENT], |row| row.get::<_, Vec<u8>>(0))
            .map_err(crate::AuditError::Read)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(crate::AuditError::Read)?;
        found.extend(payloads.iter().filter_map(|payload| {
            let payload: serde_json::Value = serde_json::from_slice(payload).ok()?;
            Some(ExpiredSegment {
                seq: payload.get("seq")?.as_u64()?,
                manifest_sha256: payload.get("manifest_sha256")?.as_str()?.replace(':', ""),
            })
        }));
    }
    Ok(found)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainReport {
    /// Manifests found in the directory.
    pub segments: usize,
    /// Expired segments the live log explains.
    pub explained_gaps: usize,
    pub problems: Vec<String>,
}

/// Check the chain of `<seq>.manifest.json` files in `dir`: each file digest, contiguous insertion
/// ranges, each manifest naming its predecessor (directly or through `supersedes`), no fork, no
/// reorder. A gap (including a missing head) is explained only by an `expired` row. When
/// `key_for` yields a key for a manifest its signature and digests are verified too.
pub fn verify_chain(
    dir: &Path,
    expired: &[ExpiredSegment],
    key_for: &dyn Fn(&SegmentManifest) -> Option<[u8; 32]>,
) -> ChainReport {
    verify_chain_accepting(dir, expired, key_for, &DEFAULT_ACCEPT)
}

/// [`verify_chain`] under an accepted-algorithm list.
pub fn verify_chain_accepting(
    dir: &Path,
    expired: &[ExpiredSegment],
    key_for: &dyn Fn(&SegmentManifest) -> Option<[u8; 32]>,
    accept: &[Algorithm],
) -> ChainReport {
    let mut problems = Vec::new();
    let mut found: Vec<(PathBuf, Vec<u8>, SegmentManifest)> = Vec::new();
    match std::fs::read_dir(dir) {
        Ok(entries) => {
            let mut paths: Vec<PathBuf> = entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.ends_with(".manifest.json"))
                })
                .collect();
            paths.sort();
            for path in paths {
                let name = path.display().to_string();
                match std::fs::read(&path) {
                    Ok(bytes) => match parse_manifest(&bytes) {
                        Ok(manifest) => found.push((path, bytes, manifest)),
                        Err(error) => problems.push(format!("{name}: {error}")),
                    },
                    Err(error) => problems.push(format!("{name}: {error}")),
                }
            }
        }
        Err(error) => problems.push(format!("{}: {error}", dir.display())),
    }
    found.sort_by_key(|(_, _, manifest)| manifest.seq);
    let expired_seqs: std::collections::BTreeMap<u64, &str> = expired
        .iter()
        .map(|e| (e.seq, e.manifest_sha256.as_str()))
        .collect();
    let mut explained = 0usize;
    for (path, _, manifest) in &found {
        let seq = manifest.seq;
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_none_or(|n| n != format!("{seq:010}.manifest.json"))
        {
            problems.push(format!(
                "{}: manifest names seq {seq}, not its file name",
                path.display()
            ));
        }
        if let Err(error) = check_declared_algorithms(manifest, accept) {
            problems.push(format!("segment {seq}: {error}"));
        }
        match key_for(manifest) {
            Some(key) => {
                if let Err(error) = verify_manifest_signature_accepting(manifest, &key, accept)
                    .and_then(|()| verify_segment_file(path, manifest))
                {
                    problems.push(format!("segment {seq}: {error}"));
                }
            }
            None => {
                if let Err(error) = verify_segment_file(path, manifest) {
                    problems.push(format!("segment {seq}: {error}"));
                }
            }
        }
    }
    let mut previous: Option<&(PathBuf, Vec<u8>, SegmentManifest)> = None;
    let mut missing = |from: u64,
                       to: u64,
                       successor_prev: Option<&str>,
                       problems: &mut Vec<String>| {
        // Segments `from..to` are absent: each needs an expiry row, and the last one's digest
        // must be what the successor names as its predecessor.
        for seq in from..to {
            match expired_seqs.get(&seq) {
                Some(digest) => {
                    explained += 1;
                    if seq + 1 == to && successor_prev.is_some_and(|prev| prev != *digest) {
                        problems.push(format!(
                            "segment {seq}: the expiry row names a manifest the successor does not chain to"
                        ));
                    }
                }
                None => problems.push(format!(
                    "segment {seq} is missing and no audit.segment.expired row explains it"
                )),
            }
        }
    };
    for entry in &found {
        let manifest = &entry.2;
        match previous {
            None => {
                if manifest.seq > 1 {
                    missing(
                        1,
                        manifest.seq,
                        manifest.prev_manifest_sha256.as_deref(),
                        &mut problems,
                    );
                } else if manifest.prev_manifest_sha256.is_some() {
                    problems.push(format!(
                        "segment {}: the first segment names a predecessor",
                        manifest.seq
                    ));
                }
            }
            Some(before) => {
                let earlier = &before.2;
                if manifest.seq == earlier.seq {
                    problems.push(format!(
                        "segment {}: two manifests claim this sequence (fork)",
                        manifest.seq
                    ));
                } else {
                    if manifest.seq > earlier.seq + 1 {
                        missing(
                            earlier.seq + 1,
                            manifest.seq,
                            manifest.prev_manifest_sha256.as_deref(),
                            &mut problems,
                        );
                    } else {
                        let digest = sha256_hex(&before.1);
                        let chained = manifest.prev_manifest_sha256.as_deref()
                            == Some(digest.as_str())
                            || manifest
                                .prev_manifest_sha256
                                .as_ref()
                                .is_some_and(|prev| earlier.supersedes.contains(prev));
                        if !chained {
                            problems.push(format!(
                                "segment {}: does not chain to segment {} (forked or reordered)",
                                manifest.seq, earlier.seq
                            ));
                        }
                    }
                    if manifest.after_rowid != earlier.last_rowid && manifest.seq == earlier.seq + 1
                    {
                        problems.push(format!(
                            "segment {}: insertion ids are not contiguous with segment {} ({} != {})",
                            manifest.seq, earlier.seq, manifest.after_rowid, earlier.last_rowid
                        ));
                    }
                    if manifest.after_rowid < earlier.last_rowid {
                        problems.push(format!(
                            "segment {}: insertion ids overlap segment {}",
                            manifest.seq, earlier.seq
                        ));
                    }
                }
            }
        }
        previous = Some(entry);
    }
    ChainReport {
        segments: found.len(),
        explained_gaps: explained,
        problems,
    }
}

// ── merged reads ────────────────────────────────────────────────────────────

/// Every readable source of one Transparency Log, oldest first: the registered, unexpired sealed
/// segments (named by the live file's registry), then the live file. A registered segment that
/// is missing is an error, never a silently shorter log.
pub fn open_log_sources(db_path: &Path) -> Result<Vec<Connection>, crate::AuditError> {
    open_sources(db_path, true)
}

/// As [`open_log_sources`], but every source is opened `immutable=1`: SQLite never touches a
/// `-wal`/`-shm` sidecar, so a read leaves nothing beside a quiesced or snapshot database.
/// Only valid when nothing writes the files while they are read (a checkpointed snapshot).
pub fn open_log_sources_immutable(db_path: &Path) -> Result<Vec<Connection>, crate::AuditError> {
    open_sources_with(db_path, true, true)
}

fn open_sources(db_path: &Path, strict: bool) -> Result<Vec<Connection>, crate::AuditError> {
    open_sources_with(db_path, strict, false)
}

/// A normal (never `immutable=1`) read-only connection to a live file.
pub fn open_ro_live(path: &Path) -> rusqlite::Result<Connection> {
    open_ro(path, false)
}

fn open_ro(path: &Path, immutable: bool) -> rusqlite::Result<Connection> {
    let role = if immutable {
        maos_tlog::LogRole::ReadOnlyImmutable
    } else {
        maos_tlog::LogRole::ReadOnly
    };
    maos_tlog::open_log_connection(path, role)
}

fn registered_seqs(live: &Connection) -> Result<Vec<i64>, crate::AuditError> {
    Ok(registered_segments(live)?
        .into_iter()
        .map(|(seq, _)| seq)
        .collect())
}

fn open_segments(
    db_path: &Path,
    seqs: &[i64],
    strict: bool,
    immutable: bool,
) -> Result<Vec<Connection>, crate::AuditError> {
    let dir = db_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("segments");
    let mut sources = Vec::new();
    for seq in seqs {
        let path = dir.join(format!("{seq:010}.sqlite"));
        match open_ro(&path, immutable) {
            Ok(conn) => sources.push(conn),
            Err(_) if !strict => {}
            Err(error) => {
                return Err(crate::AuditError::Row(format!(
                    "sealed segment {seq} is unavailable at {}: {error}",
                    path.display()
                )))
            }
        }
    }
    Ok(sources)
}

fn open_sources_with(
    db_path: &Path,
    strict: bool,
    immutable: bool,
) -> Result<Vec<Connection>, crate::AuditError> {
    let live = open_ro(db_path, immutable).map_err(crate::AuditError::Open)?;
    let seqs = registered_seqs(&live)?;
    let mut sources = open_segments(db_path, &seqs, strict, immutable)?;
    sources.push(live);
    Ok(sources)
}

/// How many times [`open_log_sources_live_with`] re-reads a registry that rotation changed
/// under it before it gives up (the tick then fails with a typed error naming this bound and
/// is retried by the next tick, which starts the count again: nothing blocks the writer).
pub const LIVE_OPEN_ATTEMPTS: usize = 5;

/// What the registry says about one live (unexpired) segment: its sequence AND the digest of
/// the manifest that seals the file's current content. A re-seal (a forget scrub) replaces the
/// file and moves the digest while the sequence stays the same, so the sequence set alone
/// cannot tell a pre-scrub view from a current one.
type Registered = Vec<(i64, String)>;

fn registered_segments(live: &Connection) -> Result<Registered, crate::AuditError> {
    let registered: bool = live
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' \
             AND name='transparency_log_segments')",
            [],
            |row| row.get(0),
        )
        .map_err(crate::AuditError::Read)?;
    if !registered {
        return Ok(Vec::new());
    }
    let mut statement = live
        .prepare(
            "SELECT seq, manifest_sha256 FROM transparency_log_segments \
             WHERE expired_at_ns IS NULL ORDER BY seq",
        )
        .map_err(crate::AuditError::Read)?;
    let segments = statement
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(crate::AuditError::Read)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(crate::AuditError::Read)?;
    Ok(segments)
}

/// Which file a segment path names right now. A re-seal swaps the file by rename, so the
/// replacement is a different file (inode on Unix; length and modification time elsewhere).
type FileIdentity = (u64, u64);

fn file_identity(path: &Path) -> std::io::Result<FileIdentity> {
    let metadata = std::fs::metadata(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok((metadata.dev(), metadata.ino()))
    }
    #[cfg(not(unix))]
    {
        let modified = metadata
            .modified()?
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| {
                u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX)
            });
        Ok((metadata.len(), modified))
    }
}

fn segment_identities(
    db_path: &Path,
    seqs: &[i64],
) -> Result<Vec<FileIdentity>, crate::AuditError> {
    let dir = db_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("segments");
    seqs.iter()
        .map(|seq| {
            let path = dir.join(format!("{seq:010}.sqlite"));
            file_identity(&path).map_err(|error| {
                crate::AuditError::Row(format!(
                    "sealed segment {seq} is unavailable at {}: {error}",
                    path.display()
                ))
            })
        })
        .collect()
}

/// The most sealed-segment handles one lazy view keeps open at once. Descriptors stay bounded
/// however many segments are registered and however far the cursor skips.
pub const MAX_OPEN_SEALED: usize = 4;

/// One registered, unexpired sealed segment of a lazy view: its registered id range and the
/// file identity the view was validated against. No handle is held for it.
struct SealedSource {
    seq: i64,
    first_rowid: i64,
    last_rowid: i64,
    path: PathBuf,
    identity: FileIdentity,
}

/// The sealed sources of a view, opened lazily and re-validated at every open. At most
/// [`MAX_OPEN_SEALED`] handles exist at once (least recently used evicted first). A segment
/// file is immutable apart from a generation-changing replacement, so each open compares the
/// file's identity with the one recorded when the view's registry snapshot was taken, before
/// AND after the open; a replaced or missing file is an error, never a silently different or
/// shorter log. The ranges it reports have been checked against the files themselves (see
/// [`SealedSet::validated`]), so pruning on them cannot hide a row.
pub(crate) struct SealedSet {
    sources: Vec<SealedSource>,
    /// Most recently used last.
    open: std::cell::RefCell<Vec<(usize, Connection)>>,
    peak_open: std::sync::atomic::AtomicUsize,
}

impl SealedSource {
    fn unavailable(&self, error: &dyn std::fmt::Display) -> crate::AuditError {
        crate::AuditError::Row(format!(
            "sealed segment {} is unavailable at {}: {error}",
            self.seq,
            self.path.display()
        ))
    }

    fn check_identity(&self) -> Result<(), crate::AuditError> {
        match file_identity(&self.path) {
            Ok(now) if now == self.identity => Ok(()),
            Ok(_) => Err(crate::AuditError::Row(format!(
                "sealed segment {} was replaced since the view opened; retry later",
                self.seq
            ))),
            Err(error) => Err(self.unavailable(&error)),
        }
    }

    /// A read-only handle, opened between two identity checks.
    fn connect(&self) -> Result<Connection, crate::AuditError> {
        self.check_identity()?;
        let conn = open_ro(&self.path, true).map_err(|error| self.unavailable(&error))?;
        self.check_identity()?;
        Ok(conn)
    }

    /// The file's first and last id by two indexed endpoint lookups (no range scan), which
    /// must be exactly the registered range.
    fn validate_bounds(&self) -> Result<(), crate::AuditError> {
        let kind =
            std::fs::symlink_metadata(&self.path).map_err(|error| self.unavailable(&error))?;
        if !kind.file_type().is_file() {
            return Err(self.unavailable(&"not a regular file"));
        }
        use rusqlite::OptionalExtension;
        let conn = self.connect()?;
        let endpoint = |sql: &str| -> Result<Option<i64>, crate::AuditError> {
            conn.query_row(sql, [], |row| row.get(0))
                .optional()
                .map_err(crate::AuditError::Read)
        };
        let first = endpoint("SELECT rowid FROM transparency_log ORDER BY rowid ASC LIMIT 1")?;
        let last = endpoint("SELECT rowid FROM transparency_log ORDER BY rowid DESC LIMIT 1")?;
        if first != Some(self.first_rowid) || last != Some(self.last_rowid) {
            return Err(crate::AuditError::Row(format!(
                "sealed segment {} holds ids {first:?}..={last:?} but the registry registers {}..={}",
                self.seq, self.first_rowid, self.last_rowid
            )));
        }
        // The file must not be swapped while it was being read.
        self.check_identity()
    }
}

impl SealedSet {
    /// The sources, once every registered range has been checked against its file: one
    /// connection at a time, each closed before the next, `cancel` polled before each file
    /// (`Ok(None)` when it answered `true`). A registered range is a claim until then; no
    /// set exists whose ranges were not checked.
    ///
    /// # Errors
    /// A missing, replaced or unreadable file, or one whose first or last id differs from
    /// the registered range.
    fn validated(
        db_path: &Path,
        bounds: &[(i64, i64, i64)],
        identities: &[FileIdentity],
        cancel: &dyn Fn() -> bool,
    ) -> Result<Option<Self>, crate::AuditError> {
        let dir = db_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("segments");
        let sources: Vec<SealedSource> = bounds
            .iter()
            .zip(identities)
            .map(
                |(&(seq, first_rowid, last_rowid), &identity)| SealedSource {
                    seq,
                    first_rowid,
                    last_rowid,
                    path: dir.join(format!("{seq:010}.sqlite")),
                    identity,
                },
            )
            .collect();
        for source in &sources {
            if cancel() {
                return Ok(None);
            }
            source.validate_bounds()?;
        }
        Ok(Some(Self {
            sources,
            open: std::cell::RefCell::new(Vec::new()),
            peak_open: std::sync::atomic::AtomicUsize::new(0),
        }))
    }

    pub(crate) fn len(&self) -> usize {
        self.sources.len()
    }

    /// The `(first_rowid, last_rowid)` of sealed source `index`, validated against the file.
    pub(crate) fn bounds(&self, index: usize) -> (i64, i64) {
        let source = &self.sources[index];
        (source.first_rowid, source.last_rowid)
    }

    /// The most sealed handles open at once since the view was built.
    pub(crate) fn peak_open(&self) -> usize {
        self.peak_open.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Run `read` on sealed source `index`, opening (and validating) it if no handle is held.
    pub(crate) fn with<T>(
        &self,
        index: usize,
        read: impl FnOnce(&Connection) -> Result<T, crate::AuditError>,
    ) -> Result<T, crate::AuditError> {
        let mut open = self.open.borrow_mut();
        if let Some(position) = open.iter().position(|(held, _)| *held == index) {
            let entry = open.remove(position);
            open.push(entry);
        } else {
            let source = &self.sources[index];
            source.check_identity()?;
            if open.len() >= MAX_OPEN_SEALED {
                open.remove(0);
            }
            let conn = source.connect()?;
            open.push((index, conn));
            self.peak_open
                .fetch_max(open.len(), std::sync::atomic::Ordering::Relaxed);
        }
        read(&open.last().expect("just pushed or moved").1)
    }
}

fn has_registry(live: &Connection) -> Result<bool, crate::AuditError> {
    live.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' \
         AND name='transparency_log_segments')",
        [],
        |row| row.get(0),
    )
    .map_err(crate::AuditError::Read)
}

/// `(seq, first_rowid, last_rowid)` of every unexpired registered segment, by sequence.
fn registered_bounds(live: &Connection) -> Result<Vec<(i64, i64, i64)>, crate::AuditError> {
    if !has_registry(live)? {
        return Ok(Vec::new());
    }
    let mut statement = live
        .prepare(
            "SELECT seq, first_rowid, last_rowid FROM transparency_log_segments \
             WHERE expired_at_ns IS NULL ORDER BY seq",
        )
        .map_err(crate::AuditError::Read)?;
    let bounds = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .map_err(crate::AuditError::Read)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(crate::AuditError::Read)?;
    Ok(bounds)
}

/// The lazy view of a quiesced log: the live file (opened `immutable=1`) and its sealed
/// segments, each validated (one connection at a time) against its registered id range and
/// then closed. Every registered file must exist now (a missing one is an error, never a
/// shorter log).
pub(crate) fn open_log_view_immutable(
    db_path: &Path,
) -> Result<(Connection, SealedSet), crate::AuditError> {
    let live = open_ro(db_path, true).map_err(crate::AuditError::Open)?;
    let seqs = registered_seqs(&live)?;
    let identities = segment_identities(db_path, &seqs)?;
    let bounds = registered_bounds(&live)?;
    if bounds
        .iter()
        .map(|(seq, _, _)| *seq)
        .ne(seqs.iter().copied())
    {
        return Err(crate::AuditError::Row(
            "the segment registry is inconsistent".into(),
        ));
    }
    let sealed = SealedSet::validated(db_path, &bounds, &identities, &|| false)?
        .expect("a validation that is never cancelled completes");
    Ok((live, sealed))
}

pub(crate) struct LiveSources {
    /// The live file, inside the pinned read transaction.
    pub(crate) live: Connection,
    pub(crate) sealed: SealedSet,
    pub(crate) generation: SealedGeneration,
}

/// The registered manifest digests and the path identities of the opened files.
pub(crate) struct SealedGeneration {
    registered: Registered,
    identities: Vec<FileIdentity>,
}

impl SealedGeneration {
    pub(crate) fn matches(
        &self,
        db_path: &Path,
        live: &Connection,
    ) -> Result<bool, crate::AuditError> {
        if registered_segments(live)? != self.registered {
            return Ok(false);
        }
        let dir = db_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("segments");
        Ok(self
            .registered
            .iter()
            .zip(&self.identities)
            .all(|((seq, _), id)| {
                file_identity(&dir.join(format!("{seq:010}.sqlite"))).is_ok_and(|now| now == *id)
            }))
    }
}

/// A pinned live snapshot over validated sealed sources. The callbacks are test seams:
/// `after_list` runs after listing, `after_open` after the sealed ranges were validated and
/// before the live transaction starts.
///
/// The registered id ranges are only CLAIMS until the files agree: before the live
/// transaction begins, every listed file (one connection at a time, under the identity
/// captured with the list) must hold exactly its registered first and last id, found by two
/// indexed endpoint lookups. `cancel` is polled before each file, so a stop request never
/// waits behind the whole set; `Ok(None)` is that cancellation.
///
/// The first statement in the live snapshot then checks the registry and every file's
/// identity and re-reads the ranges, which must equal the validated ones. This prevents
/// mixing a pre-scrub file with a post-scrub registry. Before dispatch, the exporter must
/// check again OUTSIDE that snapshot: the sealed file can be replaced after this first
/// check, without changing what its old handle reads.
///
/// KNOWN LIMIT: the validation I/O is outside the read mark, but the batch itself is read
/// lazily INSIDE the pinned snapshot, so opening a sealed file for a row still happens
/// while the live read mark is held. That is safe only because the rotation checkpoint
/// never waits for a read mark (proved by the pinned-snapshot rotation test); a source-I/O
/// free pinned slice would need the batch materialised before the snapshot begins, which
/// the view contract (rows read after `open_live`) does not allow.
///
/// A segment that expired (its file unlinked) between the list read and the open is not a
/// failure if the registry no longer lists it: the open is retried against the new registry.
///
/// # Errors
/// An unreadable source, a file whose rows do not span its registered range, or a registry
/// that kept changing for [`LIVE_OPEN_ATTEMPTS`] attempts.
pub(crate) fn open_log_sources_live_with(
    db_path: &Path,
    cancel: &dyn Fn() -> bool,
    after_list: &dyn Fn(),
    after_open: &dyn Fn(),
) -> Result<Option<LiveSources>, crate::AuditError> {
    for _ in 0..LIVE_OPEN_ATTEMPTS {
        // 1. The segment list and its id ranges from one short read transaction (ended
        //    before anything slow), and the identity of every listed file. Handles are
        //    opened one at a time, validated against these identities, so the descriptor
        //    count is bounded by [`MAX_OPEN_SEALED`].
        let (listed, bounds) = {
            let probe = open_ro(db_path, false).map_err(crate::AuditError::Open)?;
            probe
                .execute_batch("BEGIN")
                .map_err(crate::AuditError::Read)?;
            let listed = registered_segments(&probe)?;
            let bounds = registered_bounds(&probe)?;
            (listed, bounds)
        };
        if bounds
            .iter()
            .map(|(seq, _, _)| *seq)
            .ne(listed.iter().map(|(seq, _)| *seq))
        {
            return Err(crate::AuditError::Row(
                "the segment registry is inconsistent".into(),
            ));
        }
        after_list();
        let seqs: Vec<i64> = listed.iter().map(|(seq, _)| *seq).collect();
        let identities = match segment_identities(db_path, &seqs) {
            Ok(identities) => identities,
            Err(error) => {
                // A segment may have expired (unlinked) since the list was read: only a
                // registry that STILL lists the missing file is a refusal.
                let probe = open_ro(db_path, false).map_err(crate::AuditError::Open)?;
                if registered_segments(&probe)? == listed {
                    return Err(error);
                }
                continue;
            }
        };
        // 2. The registered ranges are claims: check them against the files, outside any
        //    live transaction.
        let sealed = match SealedSet::validated(db_path, &bounds, &identities, cancel) {
            Ok(Some(sealed)) => sealed,
            Ok(None) => return Ok(None),
            Err(error) => {
                // A rotation, expiry or re-seal may have swapped a file under the validation:
                // only a registry that is STILL the listed one makes the failure real.
                let probe = open_ro(db_path, false).map_err(crate::AuditError::Open)?;
                if registered_segments(&probe)? == listed {
                    return Err(error);
                }
                continue;
            }
        };
        after_open();
        // 3. The read transaction, short: begun, the registry re-read as its first statement.
        let live = open_ro(db_path, false).map_err(crate::AuditError::Open)?;
        live.execute_batch("BEGIN")
            .map_err(crate::AuditError::Read)?;
        let generation = SealedGeneration {
            registered: listed,
            identities,
        };
        if generation.matches(db_path, &live)? {
            // Same snapshot as the digests just matched: the ranges must be the validated ones.
            if registered_bounds(&live)? != bounds {
                continue;
            }
            return Ok(Some(LiveSources {
                live,
                sealed,
                generation,
            }));
        }
        // A rotation, an expiry or a re-seal landed in between: drop everything (ending the
        // transaction) and start over.
    }
    Err(crate::AuditError::Row(format!(
        "the segment registry kept changing under the export read ({LIVE_OPEN_ATTEMPTS} attempts; retry later)"
    )))
}

/// Count and bytes of the sealed segments a log directory holds (`maos purge --keep-log`).
pub fn segment_footprint(db_path: &Path) -> (u64, u64) {
    let dir = db_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("segments");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut count = 0;
    let mut bytes = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".sqlite") {
            count += 1;
        }
        if name.ends_with(".sqlite") || name.ends_with(".manifest.json") {
            bytes += entry.metadata().map_or(0, |m| m.len());
        }
    }
    (count, bytes)
}
