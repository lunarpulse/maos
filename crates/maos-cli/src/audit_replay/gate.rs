//! The head, before any entry (`replay.input_kinds.evidence_bundle.head_checked_first`): the
//! index signature, the inventory digests, the checkpoint note's grammar, origin and signature
//! policy, and that the note is the head the index states.
//!
//! The rows are the next stage (`rows`): the head root recomputed from them. This module shares
//! the signature code with the Host (`maos_audit`); replay is not the audit, and the standalone
//! verifier remains the only independent check.

use std::collections::BTreeMap;

use maos_audit::note::{verify_head, HeadVerifyError};
use maos_audit::signature::{verify_detached, Purpose, SignaturePolicy};
use maos_audit::trust_file::TrustFile;
use maos_tlog::bundle::INDEX_SCHEMA;
use serde::Deserialize;

use super::container::Container;
use super::rows::hex;
use super::{Code, Failure, Stop};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    path: String,
    sha256: String,
    bytes: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWitness {
    note: String,
    status: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBackfill {
    leaf_count_at_backfill: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawIndex {
    schema: String,
    origin: String,
    head_size: u64,
    head_root: String,
    #[allow(dead_code)]
    head_signed_at_ns: i64,
    files: Vec<RawFile>,
    checkpoint_required: bool,
    witness: Vec<RawWitness>,
    backfill: RawBackfill,
    #[allow(dead_code)]
    created_at: String,
    #[allow(dead_code)]
    producer_version: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSignature {
    key_id: String,
    signature: String,
}

/// A bundle whose head replay has checked.
#[derive(Debug)]
pub(super) struct Checked {
    /// The 32 lowercase hex characters of the log id (the trust file's origin).
    pub log_id: String,
    pub head_size: u64,
    pub head_root: [u8; 32],
    /// `leaf_count_at_backfill` of the signed index.
    pub boundary: u64,
}

const ENVELOPE: [&str; 2] = ["evidence.json", "evidence.json.sig"];
const NAMED: [&str; 7] = [
    "checkpoint.note",
    "rows.jsonl",
    "receipts.jsonl",
    "unreceipted.jsonl",
    "earlier.note",
    "consistency.json",
    "audit-bundle.v1.json",
];

fn failed(code: Code, detail: impl Into<String>) -> Stop {
    Stop::Failed(Failure::new(code, detail.into()))
}

/// The member the allow-list names (`verifier.allow_list`).
fn allowed(path: &str) -> bool {
    NAMED.contains(&path)
        || path
            .strip_prefix("manifests/")
            .and_then(|rest| rest.strip_suffix(".manifest.json"))
            .is_some_and(|seq| seq.len() == 10 && seq.bytes().all(|b| b.is_ascii_digit()))
}

/// The code for a member the signed inventory lists and the container lacks.
fn missing(path: &str) -> Code {
    match path {
        "checkpoint.note" => Code::EvidenceCheckpointMissing,
        "rows.jsonl" => Code::EvidenceRowMissing,
        _ => Code::EvidenceIndexUnreadable,
    }
}

fn lower_hex(text: &str, digits: usize) -> bool {
    text.len() == digits
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Check the head of the bundle in `container` under `trust`.
///
/// # Errors
/// A typed [`Failure`]: the index or its signature missing or unreadable
/// ([`Code::EvidenceIndexUnreadable`]), a required member missing, the signature, an inventory
/// digest or the head's signature policy failing ([`Code::EvidenceSignatureFailed`]).
pub(super) fn check(container: &Container, trust: &TrustFile) -> Result<Checked, Stop> {
    let inventory = container.inventory()?;
    let read = |name: &str| -> Result<Vec<u8>, Stop> {
        container.read(name)?.ok_or_else(|| {
            failed(
                Code::EvidenceIndexUnreadable,
                format!("{name} is absent from the bundle"),
            )
        })
    };
    let index_bytes = read("evidence.json")?;
    let signature_bytes = read("evidence.json.sig")?;
    container
        .limits()
        .check_json(&index_bytes, "evidence.json")?;
    container
        .limits()
        .check_json(&signature_bytes, "evidence.json.sig")?;
    let unreadable = |what: &str, why: serde_json::Error| {
        failed(
            Code::EvidenceIndexUnreadable,
            format!("{what} is not the document the contract describes: {why}"),
        )
    };
    let index: RawIndex =
        serde_json::from_slice(&index_bytes).map_err(|e| unreadable("evidence.json", e))?;
    let signature: RawSignature =
        serde_json::from_slice(&signature_bytes).map_err(|e| unreadable("evidence.json.sig", e))?;
    if index.schema != INDEX_SCHEMA
        || !index.checkpoint_required
        || !lower_hex(&signature.key_id, 32)
        || !lower_hex(&signature.signature, 128)
        || !lower_hex(&index.head_root, 64)
    {
        return Err(failed(
            Code::EvidenceIndexUnreadable,
            "evidence.json does not have the shape of maos.evidence-bundle.v1",
        ));
    }
    if index.origin != trust.origin {
        return Err(failed(
            Code::EvidenceSignatureFailed,
            "origin_mismatch: the index origin is not the trust file's origin",
        ));
    }
    verify_detached(
        &Purpose::Index,
        &index_bytes,
        &signature.key_id,
        &signature.signature,
        &trust.keys,
        &trust.accept_algorithms,
        Some(index.head_size),
    )
    .map_err(|e| {
        failed(
            Code::EvidenceSignatureFailed,
            format!("the index signature does not verify: {e}"),
        )
    })?;

    // The inventory: well formed, complete, and every digest as signed.
    let mut listed: BTreeMap<&str, &RawFile> = BTreeMap::new();
    let mut previous: Option<&str> = None;
    for file in &index.files {
        let sorted = previous.is_none_or(|p| p.as_bytes() < file.path.as_bytes());
        if !sorted
            || !allowed(&file.path)
            || ENVELOPE.contains(&file.path.as_str())
            || !lower_hex(&file.sha256, 64)
        {
            return Err(failed(
                Code::EvidenceIndexUnreadable,
                format!("the signed inventory is malformed at {}", file.path),
            ));
        }
        previous = Some(&file.path);
        listed.insert(&file.path, file);
    }
    if let Some(extra) = inventory
        .keys()
        .find(|name| !ENVELOPE.contains(&name.as_str()) && !listed.contains_key(name.as_str()))
    {
        return Err(failed(
            Code::EvidenceIndexUnreadable,
            format!("member {extra} is not in the signed inventory"),
        ));
    }
    for required in ["checkpoint.note", "rows.jsonl", "receipts.jsonl"] {
        if !listed.contains_key(required) {
            return Err(failed(
                missing(required),
                format!("{required} is not listed in the signed index"),
            ));
        }
    }
    for (path, file) in &listed {
        let Some(member) = inventory.get(*path) else {
            return Err(failed(
                missing(path),
                format!("{path} is listed in the signed index and absent from the bundle"),
            ));
        };
        if hex(&member.digest) != file.sha256 || member.bytes != file.bytes {
            return Err(failed(
                Code::EvidenceSignatureFailed,
                format!("{path} differs from the signed inventory"),
            ));
        }
    }
    let notes: Vec<&str> = ["checkpoint.note", "earlier.note"]
        .into_iter()
        .filter(|note| listed.contains_key(note))
        .collect();
    if index.witness.len() != notes.len()
        || index
            .witness
            .iter()
            .zip(&notes)
            .any(|(w, note)| w.note != *note || w.status != maos_tlog::bundle::NOT_WITNESSED)
    {
        return Err(failed(
            Code::EvidenceIndexUnreadable,
            "the witness list is not the list of notes in the bundle",
        ));
    }

    // The head: the note, under the trust file's policy, and the head the index states.
    let note = read("checkpoint.note").map_err(|stop| match stop {
        Stop::Failed(f) => failed(Code::EvidenceCheckpointMissing, f.detail),
        other => other,
    })?;
    let policy = SignaturePolicy {
        accept_algorithms: trust.accept_algorithms.clone(),
        required_signatures: u8::try_from(trust.required_signatures).unwrap_or(u8::MAX),
    };
    let verified = verify_head(&note, trust, &policy).map_err(|e| match e {
        HeadVerifyError::Note(error) => failed(
            Code::EvidenceCheckpointMissing,
            format!("checkpoint.note is unreadable: {error}"),
        ),
        HeadVerifyError::OriginMismatch => failed(
            Code::EvidenceSignatureFailed,
            "origin_mismatch: the checkpoint note's origin is not the trust file's origin",
        ),
        HeadVerifyError::Head(error) => failed(
            Code::EvidenceSignatureFailed,
            format!("the head does not meet the signature policy: {error}"),
        ),
    })?;
    let head_root: [u8; 32] = hex_32(&index.head_root).ok_or_else(|| {
        failed(
            Code::EvidenceIndexUnreadable,
            "head_root is not 64 lowercase hex",
        )
    })?;
    if verified.size != index.head_size || verified.root != head_root {
        return Err(failed(
            Code::EvidenceIndexUnreadable,
            "the index states a head other than checkpoint.note",
        ));
    }
    let log_id = trust
        .origin
        .strip_prefix(maos_tlog::note::ORIGIN_PREFIX)
        .unwrap_or_default()
        .to_owned();
    Ok(Checked {
        log_id,
        head_size: index.head_size,
        head_root,
        boundary: index.backfill.leaf_count_at_backfill,
    })
}

fn hex_32(text: &str) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}
