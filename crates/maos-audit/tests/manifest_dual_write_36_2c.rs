#![forbid(unsafe_code)]

//! Story 36.2-C (E36-REQ-62, -111; contract `signature_list.segment_manifest`) — a manifest is
//! dual-written: the schema v1 `signature_block` and the `signatures` list over the same digest.
//! An older reader still verifies it; a stripped list never raises a count; an empty list is no
//! valid signature; an algorithm outside the accepted list is refused.

use std::path::{Path, PathBuf};

use ed25519_dalek::{Signature, VerifyingKey};
use maos_audit::sealed_export::{canonicalize_value, derive_pubkey, SignatureBlock};
use maos_audit::segment::{
    manifest_digest, parse_manifest, sign_manifest, verify_manifest_signature,
    verify_manifest_signature_accepting, SegmentError, SegmentManifest, SEGMENT_SCHEMA,
};
use maos_audit::signature::{key_id, Algorithm, SignatureEntry, SignatureList};
use serde_json::Value;
use sha2::{Digest, Sha256};

const SEED: [u8; 32] = [0x33; 32];

fn fixture(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../maos-eval/fixtures/evidence-core-v1")
        .join(relative)
}

fn audit_seed() -> [u8; 32] {
    Sha256::digest(b"maos-golden-evidence-core-v1/seed/audit-base").into()
}

fn sample() -> SegmentManifest {
    SegmentManifest {
        schema_version: SEGMENT_SCHEMA.to_string(),
        seq: 4,
        file: "0000000004.sqlite".into(),
        after_rowid: 10,
        first_rowid: 11,
        last_rowid: 20,
        row_count: 10,
        min_timestamp_ns: 1,
        max_timestamp_ns: 2,
        file_sha256: "a".repeat(64),
        content_digest: "b".repeat(64),
        merkle_root: "c".repeat(64),
        prev_manifest_sha256: Some("d".repeat(64)),
        supersedes: Vec::new(),
        scrubbed_frame_ids: Vec::new(),
        region: None,
        host: Some("host-a".into()),
        signature_block: None,
        signatures: None,
    }
}

fn pubkey() -> [u8; 32] {
    derive_pubkey(&SEED)
}

fn dual_written() -> SegmentManifest {
    let mut manifest = sample();
    sign_manifest(&mut manifest, &SEED).expect("sign");
    manifest
}

/// The manifest struct of every Host before this story: no `signatures` field. Its digest and
/// verification are the old reader's, written out independently of `maos_audit::segment`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct OldManifest {
    schema_version: String,
    seq: u64,
    file: String,
    after_rowid: i64,
    first_rowid: i64,
    last_rowid: i64,
    row_count: u64,
    min_timestamp_ns: i64,
    max_timestamp_ns: i64,
    file_sha256: String,
    content_digest: String,
    merkle_root: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prev_manifest_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    supersedes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    scrubbed_frame_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    region: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    signature_block: Option<SignatureBlock>,
}

/// What a reader built before this story does with manifest text and the key the operator gave.
fn old_reader_accepts(text: &[u8], pubkey: &[u8; 32]) -> bool {
    use ed25519_dalek::Verifier;
    let Ok(mut manifest) = serde_json::from_slice::<OldManifest>(text) else {
        return false;
    };
    let Some(block) = manifest.signature_block.take() else {
        return false;
    };
    let Ok(canonical) = canonicalize_value(&manifest) else {
        return false;
    };
    let digest = Sha256::digest(canonical);
    let Ok(signature) = hex::decode(&block.signature)
        .map_err(|_| ())
        .and_then(|bytes| <[u8; 64]>::try_from(bytes).map_err(|_| ()))
    else {
        return false;
    };
    let Ok(key) = VerifyingKey::from_bytes(pubkey) else {
        return false;
    };
    key.verify(&digest, &Signature::from_bytes(&signature))
        .is_ok()
}

// ── dual-written manifests verify under an old reader ───────────────────────

#[test]
fn a_dual_written_manifest_carries_both_forms_over_one_digest() {
    let manifest = dual_written();
    let block = manifest.signature_block.as_ref().expect("signature_block");
    let list = manifest.signatures.as_ref().expect("signatures");
    assert_eq!(list.entries().len(), 1);
    let entry = &list.entries()[0];
    assert_eq!(entry.algorithm, "Ed25519");
    assert_eq!(entry.key_id, key_id(Algorithm::Ed25519, &pubkey()));
    assert_eq!(block.attester_pubkey, hex::encode(pubkey()));
    assert_eq!(
        entry.signature, block.signature,
        "Ed25519 is deterministic: one signature, twice"
    );
}

#[test]
fn an_old_reader_verifies_a_dual_written_manifest() {
    let manifest = dual_written();
    let text = serde_json::to_vec_pretty(&manifest).expect("JSON");
    let value: Value = serde_json::from_slice(&text).expect("JSON");
    assert!(value.get("signatures").is_some(), "the new list is on disk");
    assert!(
        old_reader_accepts(&text, &pubkey()),
        "the schema v1 reader drops `signatures` and still verifies the block"
    );
    assert!(
        !old_reader_accepts(&text, &derive_pubkey(&[0x44; 32])),
        "and refuses another key"
    );
    // The digest the old reader signs over is byte-identical to the new one.
    let mut old: OldManifest = serde_json::from_slice(&text).expect("old struct");
    old.signature_block = None;
    let old_digest: [u8; 32] = Sha256::digest(canonicalize_value(&old).expect("canonical")).into();
    assert_eq!(manifest_digest(&manifest).expect("digest"), old_digest);
    // The new reader accepts the same text.
    let reparsed = parse_manifest(&text).expect("parse");
    verify_manifest_signature(&reparsed, &pubkey()).expect("the new reader verifies it");
}

#[test]
fn tampering_a_signed_field_breaks_both_readers() {
    let mut manifest = dual_written();
    manifest.row_count += 1;
    let text = serde_json::to_vec_pretty(&manifest).expect("JSON");
    assert!(!old_reader_accepts(&text, &pubkey()));
    assert!(matches!(
        verify_manifest_signature(&manifest, &pubkey()),
        Err(SegmentError::Signature)
    ));
}

// ── stripping and emptying the list ─────────────────────────────────────────

/// The guarantee is about honestly dual-written manifests. A block-only document is what a
/// legacy (schema v1) manifest looks like, so stripping the list of a dual-written manifest
/// leaves that legacy form: the same one signature, never a second. Stripping both fields
/// leaves none.
#[test]
fn stripping_the_list_of_a_dual_written_manifest_leaves_the_same_one_signature() {
    let manifest = dual_written();
    verify_manifest_signature(&manifest, &pubkey()).expect("dual-written verifies");
    let mut stripped = manifest.clone();
    stripped.signatures = None;
    verify_manifest_signature(&stripped, &pubkey()).expect("the legacy block is the one signature");
    // The signature behind it is the list's: nothing was added.
    assert_eq!(
        stripped
            .signature_block
            .as_ref()
            .map(|b| b.signature.clone()),
        manifest
            .signatures
            .as_ref()
            .map(|l| l.0[0].signature.clone())
    );
    stripped.signature_block = None;
    assert!(matches!(
        verify_manifest_signature(&stripped, &pubkey()),
        Err(SegmentError::NoValidSignature(_))
    ));
}

#[test]
fn a_list_with_an_invalid_signature_decides_over_a_valid_block() {
    let mut bad_list = dual_written();
    if let Some(list) = bad_list.signatures.as_mut() {
        list.0[0].signature = "0".repeat(128);
    }
    assert!(matches!(
        verify_manifest_signature(&bad_list, &pubkey()),
        Err(SegmentError::Signature)
    ));
}

/// JSON `null` is not a list: it is refused at parse, never read as "absent" with a fallback to a
/// valid block.
#[test]
fn a_null_signatures_field_is_refused_and_a_missing_one_is_legacy() {
    let manifest = dual_written();
    let mut doc: Value = serde_json::to_value(&manifest).expect("JSON");
    doc["signatures"] = Value::Null;
    let text = serde_json::to_vec(&doc).expect("JSON");
    assert!(matches!(parse_manifest(&text), Err(SegmentError::Parse(_))));
    doc.as_object_mut().expect("object").remove("signatures");
    let text = serde_json::to_vec(&doc).expect("JSON");
    let legacy = parse_manifest(&text).expect("a missing list is a legacy manifest");
    assert!(legacy.signatures.is_none());
    verify_manifest_signature(&legacy, &pubkey()).expect("block-only verifies");
}

/// The block path binds the artifact's attester to the pin and reads only canonical hex.
#[test]
fn a_block_only_manifest_must_name_the_pinned_attester_in_canonical_hex() {
    let mut legacy = dual_written();
    legacy.signatures = None;
    verify_manifest_signature(&legacy, &pubkey()).expect("untouched");

    let mut other_attester = legacy.clone();
    if let Some(block) = other_attester.signature_block.as_mut() {
        block.attester_pubkey = hex::encode(derive_pubkey(&[0x44; 32]));
    }
    assert!(matches!(
        verify_manifest_signature(&other_attester, &pubkey()),
        Err(SegmentError::NoValidSignature(_))
    ));

    let mut upper_signature = legacy.clone();
    if let Some(block) = upper_signature.signature_block.as_mut() {
        block.signature = block.signature.to_uppercase();
    }
    assert!(matches!(
        verify_manifest_signature(&upper_signature, &pubkey()),
        Err(SegmentError::NoValidSignature(_))
    ));

    let mut upper_attester = legacy;
    if let Some(block) = upper_attester.signature_block.as_mut() {
        block.attester_pubkey = block.attester_pubkey.to_uppercase();
    }
    assert!(matches!(
        verify_manifest_signature(&upper_attester, &pubkey()),
        Err(SegmentError::NoValidSignature(_))
    ));
}

/// REQ-62 at the verb boundary: the declared block algorithm is gated even when the list has a
/// valid entry, while the evidence verifier keeps its one-valid-entry rule.
#[test]
fn the_declared_block_algorithm_is_gated_beside_a_valid_list() {
    let mut manifest = dual_written();
    if let Some(block) = manifest.signature_block.as_mut() {
        block.algorithm = "RSA-PSS".into();
    }
    verify_manifest_signature(&manifest, &pubkey()).expect("the list decides the signature");
    assert!(matches!(
        maos_audit::segment::check_declared_algorithms(&manifest, &[Algorithm::Ed25519]),
        Err(SegmentError::AlgorithmNotAccepted(name)) if name == "RSA-PSS"
    ));
    assert!(
        maos_audit::segment::check_declared_algorithms(&dual_written(), &[Algorithm::Ed25519])
            .is_ok()
    );
}

#[test]
fn an_empty_list_is_no_valid_signature_even_with_a_valid_block() {
    let mut manifest = dual_written();
    manifest.signatures = Some(SignatureList::default());
    assert!(manifest.signature_block.is_some());
    let outcome = verify_manifest_signature(&manifest, &pubkey());
    match outcome {
        Err(SegmentError::NoValidSignature(why)) => assert!(why.contains("empty"), "{why}"),
        other => panic!("{other:?}"),
    }
    // The empty list is on disk as `[]`, so a reader sees it as present.
    let text = serde_json::to_string(&manifest).expect("JSON");
    assert!(text.contains("\"signatures\":[]"), "{text}");
    let reparsed = parse_manifest(text.as_bytes()).expect("parse");
    assert!(reparsed
        .signatures
        .as_ref()
        .is_some_and(SignatureList::is_empty));
    assert!(verify_manifest_signature(&reparsed, &pubkey()).is_err());
}

#[test]
fn a_manifest_without_either_signature_field_has_no_valid_signature() {
    let mut manifest = sample();
    assert!(matches!(
        verify_manifest_signature(&manifest, &pubkey()),
        Err(SegmentError::NoValidSignature(_))
    ));
    manifest = dual_written();
    manifest.signature_block = None;
    manifest.signatures = None;
    assert!(verify_manifest_signature(&manifest, &pubkey()).is_err());
}

#[test]
fn a_list_entry_by_another_key_is_no_valid_signature() {
    let mut manifest = dual_written();
    let other = derive_pubkey(&[0x44; 32]);
    assert!(matches!(
        verify_manifest_signature(&manifest, &other),
        Err(SegmentError::NoValidSignature(_))
    ));
    // The legacy block names an attester that is not the key the operator pinned.
    manifest.signatures = None;
    assert!(matches!(
        verify_manifest_signature(&manifest, &other),
        Err(SegmentError::NoValidSignature(_))
    ));
}

// ── E36-REQ-62: an algorithm outside the accepted list ──────────────────────

#[test]
fn an_algorithm_outside_the_accepted_list_is_refused_in_the_list_and_in_the_block() {
    // In the list (the only entry names another algorithm).
    let mut manifest = dual_written();
    if let Some(list) = manifest.signatures.as_mut() {
        list.0[0].algorithm = "Ed448".into();
    }
    assert!(matches!(
        verify_manifest_signature(&manifest, &pubkey()),
        Err(SegmentError::AlgorithmNotAccepted(name)) if name == "Ed448"
    ));
    // In the legacy block of a manifest that carries no list.
    let mut block_only = dual_written();
    block_only.signatures = None;
    if let Some(block) = block_only.signature_block.as_mut() {
        block.algorithm = "RSA-PSS".into();
    }
    assert!(matches!(
        verify_manifest_signature(&block_only, &pubkey()),
        Err(SegmentError::AlgorithmNotAccepted(name)) if name == "RSA-PSS"
    ));
    // An accepted list that is empty refuses a good Ed25519 signature, in both forms.
    let good = dual_written();
    assert!(matches!(
        verify_manifest_signature_accepting(&good, &pubkey(), &[]),
        Err(SegmentError::AlgorithmNotAccepted(_))
    ));
    let mut block_only = good;
    block_only.signatures = None;
    assert!(matches!(
        verify_manifest_signature_accepting(&block_only, &pubkey(), &[]),
        Err(SegmentError::AlgorithmNotAccepted(_))
    ));
    // One accepted entry beside a foreign one is enough.
    let mut mixed = dual_written();
    if let Some(list) = mixed.signatures.as_mut() {
        list.0.insert(
            0,
            SignatureEntry {
                algorithm: "Ed448".into(),
                key_id: "0".repeat(32),
                signature: "0".repeat(228),
            },
        );
    }
    verify_manifest_signature(&mixed, &pubkey()).expect("the Ed25519 entry decides");
}

// ── the golden fixture's manifests ──────────────────────────────────────────

fn fixture_manifest(case: &str) -> (Vec<u8>, SegmentManifest) {
    let path = fixture(&format!(
        "inputs/cases/{case}/bundle/manifests/0000000001.manifest.json"
    ));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let manifest = parse_manifest(&bytes).unwrap_or_else(|e| panic!("{case}: {e}"));
    (bytes, manifest)
}

#[test]
fn the_fixture_manifests_get_the_verdict_the_contract_gives() {
    let key = derive_pubkey(&audit_seed());
    for case in [
        "retained_expired_retained",
        "manifest_signature_block_only",
        "manifest_signatures_list_only",
        "manifest_with_unknown_field",
    ] {
        let (bytes, manifest) = fixture_manifest(case);
        verify_manifest_signature(&manifest, &key).unwrap_or_else(|e| panic!("{case}: {e}"));
        // A reader before this story reads the block only: it agrees where a block exists.
        if manifest.signature_block.is_some() {
            assert!(old_reader_accepts(&bytes, &key), "{case}: old reader");
        }
    }
    for (case, want_no_valid) in [
        ("manifest_signatures_empty_list_with_block", true),
        ("signatures_stripped_from_manifest", true),
        ("manifest_signatures_invalid_with_block", false),
    ] {
        let (_, manifest) = fixture_manifest(case);
        let outcome = verify_manifest_signature(&manifest, &key);
        match (want_no_valid, outcome) {
            (true, Err(SegmentError::NoValidSignature(_))) => {}
            (false, Err(SegmentError::Signature)) => {}
            (_, other) => panic!("{case}: {other:?}"),
        }
    }
}

#[test]
fn the_manifest_projection_vectors_agree_with_the_signed_digest() {
    let path = fixture("inputs/vectors/manifest-projection.json");
    let file: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("vector file")).expect("JSON");
    let mut projections = 0;
    for vector in file["vectors"].as_array().expect("vectors") {
        let id = vector["id"].as_str().expect("id");
        match vector["kind"].as_str().expect("kind") {
            "projection" => {
                let manifest =
                    parse_manifest(vector["manifest"].as_str().expect("manifest").as_bytes())
                        .unwrap_or_else(|e| panic!("{id}: {e}"));
                assert_eq!(
                    hex::encode(manifest_digest(&manifest).expect("digest")),
                    vector["digest"].as_str().expect("digest"),
                    "{id}"
                );
                projections += 1;
            }
            "not_a_manifest" => {
                assert!(
                    parse_manifest(vector["manifest"].as_str().expect("manifest").as_bytes())
                        .is_err(),
                    "{id}: {}",
                    vector["reason"]
                );
            }
            "wrong_projection" => {
                let key: [u8; 32] = hex::decode(vector["public_key"].as_str().expect("key"))
                    .expect("hex")
                    .try_into()
                    .expect("32 bytes");
                let signature: [u8; 64] = hex::decode(vector["signature"].as_str().expect("sig"))
                    .expect("hex")
                    .try_into()
                    .expect("64 bytes");
                let wrong =
                    hex::decode(vector["wrong_digest"].as_str().expect("digest")).expect("hex");
                assert!(
                    maos_audit::signature::verify_ed25519(&key, &wrong, &signature).is_err(),
                    "{id}: the signature must not verify over the wrong projection"
                );
            }
            "signature_message" => {
                let key: [u8; 32] = hex::decode(vector["public_key"].as_str().expect("key"))
                    .expect("hex")
                    .try_into()
                    .expect("32 bytes");
                let digest = hex::decode(vector["digest"].as_str().expect("digest")).expect("hex");
                let over_digest: [u8; 64] =
                    hex::decode(vector["signature_over_digest"].as_str().expect("sig"))
                        .expect("hex")
                        .try_into()
                        .expect("64 bytes");
                let over_preimage: [u8; 64] =
                    hex::decode(vector["signature_over_preimage"].as_str().expect("sig"))
                        .expect("hex")
                        .try_into()
                        .expect("64 bytes");
                assert!(maos_audit::signature::verify_ed25519(&key, &digest, &over_digest).is_ok());
                assert!(
                    maos_audit::signature::verify_ed25519(&key, &digest, &over_preimage).is_err()
                );
            }
            other => panic!("{id}: unknown vector kind {other}"),
        }
    }
    assert!(
        projections >= 3,
        "the vector file holds the projection vectors"
    );
}

/// A list entry is a JSON object. One that is not (a positional array, a number, an entry
/// without a string `key_id`) is skipped when the list is read: one valid entry is enough, and
/// a malformed neighbour must not kill it. If nothing valid is left there is no valid signature.
#[test]
fn a_malformed_list_entry_is_skipped_and_never_verifies() {
    let manifest = dual_written();
    let mut doc: Value = serde_json::to_value(&manifest).expect("JSON");
    let entry = doc["signatures"][0].clone();
    let positional = serde_json::json!([entry["algorithm"], entry["key_id"], entry["signature"]]);
    let mut integer_key_id = entry.clone();
    integer_key_id["key_id"] = serde_json::json!(7);
    let mut no_algorithm = entry.clone();
    no_algorithm
        .as_object_mut()
        .expect("object")
        .remove("algorithm");

    // Only malformed entries: the list is present, holds nothing valid, and the block is not used.
    doc["signatures"] = serde_json::json!([positional, 42, integer_key_id, no_algorithm]);
    let text = serde_json::to_vec(&doc).expect("JSON");
    let parsed = parse_manifest(&text).expect("a list with bad entries still parses");
    assert!(parsed
        .signatures
        .as_ref()
        .is_some_and(SignatureList::is_empty));
    assert!(matches!(
        verify_manifest_signature(&parsed, &pubkey()),
        Err(SegmentError::NoValidSignature(_))
    ));

    // A valid entry after them decides.
    doc["signatures"] = serde_json::json!([positional, 42, entry]);
    let text = serde_json::to_vec(&doc).expect("JSON");
    let parsed = parse_manifest(&text).expect("parse");
    assert_eq!(
        parsed.signatures.as_ref().map(|l| l.entries().len()),
        Some(1)
    );
    verify_manifest_signature(&parsed, &pubkey()).expect("the valid entry is enough");

    // A value that is not a list at all is still refused.
    doc["signatures"] = serde_json::json!({"algorithm": "Ed25519"});
    assert!(parse_manifest(&serde_json::to_vec(&doc).expect("JSON")).is_err());
}

/// The manifest and its signature block are JSON objects: a positional array is neither.
#[test]
fn a_manifest_or_block_written_as_an_array_is_refused() {
    let manifest = dual_written();
    let doc: Value = serde_json::to_value(&manifest).expect("JSON");
    // The whole manifest as a 19-element array in declaration order.
    let fields = [
        "schema_version",
        "seq",
        "file",
        "after_rowid",
        "first_rowid",
        "last_rowid",
        "row_count",
        "min_timestamp_ns",
        "max_timestamp_ns",
        "file_sha256",
        "content_digest",
        "merkle_root",
        "prev_manifest_sha256",
        "supersedes",
        "scrubbed_frame_ids",
        "region",
        "host",
        "signature_block",
        "signatures",
    ];
    let array: Vec<Value> = fields
        .iter()
        .map(|name| doc.get(*name).cloned().unwrap_or(Value::Null))
        .collect();
    assert!(matches!(
        parse_manifest(&serde_json::to_vec(&array).expect("JSON")),
        Err(SegmentError::Parse(_))
    ));
    // The block as ["Ed25519", attester, signature] on a block-only manifest.
    let mut legacy = doc.clone();
    legacy.as_object_mut().expect("object").remove("signatures");
    let block = legacy["signature_block"].clone();
    legacy["signature_block"] = serde_json::json!([
        block["algorithm"],
        block["attester_pubkey"],
        block["signature"]
    ]);
    assert!(matches!(
        parse_manifest(&serde_json::to_vec(&legacy).expect("JSON")),
        Err(SegmentError::Parse(_))
    ));
}
