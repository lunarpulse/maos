#![forbid(unsafe_code)]

//! Story 36.2-C (E36-REQ-08, -62, -70, -111) — the shared signature list, the evidence subkey
//! and the purpose binding, checked against the golden fixture `evidence-core-v1`, whose
//! generator holds its own RFC 8032 and HKDF code and imports nothing from MAOS.

use std::path::{Path, PathBuf};

use ed25519_dalek::SigningKey;
use maos_audit::evidence_key::{evidence_seed, EvidenceKey};
use maos_audit::note::Note;
use maos_audit::sealed_export::derive_pubkey;
use maos_audit::signature::{
    key_id, Algorithm, KeyUse, PinnedKey, Purpose, SignatureEntry, SignatureError, SignatureList,
    SignaturePolicy, DEFAULT_ACCEPT,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

const ORIGIN: &str = "maos/tlog/v1/00112233445566778899aabbccddeeff";

fn fixture(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../maos-eval/fixtures/evidence-core-v1")
        .join(relative)
}

fn read(relative: &str) -> Vec<u8> {
    let path = fixture(relative);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn read_json(relative: &str) -> Value {
    serde_json::from_slice(&read(relative)).expect("fixture JSON")
}

/// The golden Host's audit seed: `SHA-256("maos-golden-evidence-core-v1/seed/audit-base")`.
fn audit_seed() -> [u8; 32] {
    Sha256::digest(b"maos-golden-evidence-core-v1/seed/audit-base").into()
}

fn evidence() -> EvidenceKey {
    EvidenceKey::for_host(&audit_seed(), None).expect("evidence key")
}

fn base_pinned() -> PinnedKey {
    PinnedKey::new(ORIGIN, derive_pubkey(&audit_seed()), vec![KeyUse::Manifest]).expect("base key")
}

fn hex_of_key_id(public_key: &[u8; 32]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"maos.key-id.v1\nEd25519\n");
    hasher.update(public_key);
    hex::encode(&hasher.finalize()[..16])
}

// ── E36-REQ-111: the evidence subkey, exactly as frozen ──────────────────────

#[test]
fn the_evidence_and_base_keys_are_the_ones_the_fixture_pins() {
    let trust = read_json("inputs/trust/standard.json");
    let keys = trust["keys"].as_array().expect("keys");
    assert_eq!(
        evidence().pinned(ORIGIN).expect("pin").vkey(),
        keys[0]["vkey"].as_str().expect("vkey"),
        "HKDF-SHA-256(seed, no salt, info maos.evidence.v1) differs from the fixture's evidence key"
    );
    assert_eq!(
        base_pinned().vkey(),
        keys[1]["vkey"].as_str().expect("vkey"),
        "the base key signs manifests"
    );
    assert_ne!(
        evidence().public_key(),
        derive_pubkey(&audit_seed()),
        "the evidence key is not the base key"
    );
}

#[test]
fn the_evidence_seed_is_rfc_5869_hkdf_with_the_frozen_info_and_no_salt() {
    use hkdf::Hkdf;
    // Independent derivation: the RFC 5869 default salt is HashLen zero bytes.
    let zero_salt = [0u8; 32];
    let hkdf = Hkdf::<Sha256>::new(Some(&zero_salt[..]), &audit_seed());
    let mut expected = [0u8; 32];
    hkdf.expand(b"maos.evidence.v1", &mut expected)
        .expect("32 bytes");
    assert_eq!(evidence_seed(&audit_seed()).expect("seed"), expected);
    // A different input seed gives a different key; the region derivation feeds the same rule.
    assert_ne!(
        evidence_seed(&[7u8; 32]).expect("seed"),
        evidence_seed(&audit_seed()).expect("seed")
    );
    let regional = EvidenceKey::for_host(&audit_seed(), Some("eu-west")).expect("regional key");
    assert_ne!(regional.public_key(), evidence().public_key());
}

#[test]
fn the_evidence_key_signs_notes_receipts_and_the_index_and_never_a_manifest() {
    let key = evidence();
    let manifest = key.sign(&Purpose::Manifest, &[0u8; 32]);
    assert!(
        matches!(manifest, Err(SignatureError::Purpose(_))),
        "{manifest:?}"
    );
    let note = Note::message(ORIGIN, 3, &[9u8; 32]);
    assert!(key.sign(&Purpose::Note { origin: ORIGIN }, &note).is_ok());
    assert!(key
        .sign(
            &Purpose::Receipt { kind: "backfill" },
            b"maos.receipt.backfill.v1\n"
        )
        .is_ok());
    assert!(key.sign(&Purpose::Index, b"{}\n").is_ok());
}

/// Notes, receipts and the index verify under the evidence key and never under the manifest
/// key; manifests verify under the base key. The fixture's own artifacts carry the proof.
#[test]
fn fixture_receipts_and_index_verify_under_the_evidence_key_only() {
    let evidence = evidence().pinned(ORIGIN).expect("pin");
    let base = base_pinned();
    // A hostile pin: the base key claimed for every use. Its key id is still not the signer's.
    let base_every_use = PinnedKey::new(
        ORIGIN,
        derive_pubkey(&audit_seed()),
        vec![KeyUse::Checkpoint, KeyUse::Receipt, KeyUse::Manifest],
    )
    .expect("pin");

    let case = "inputs/cases/retained_expired_retained/bundle";
    let index = read(&format!("{case}/evidence.json"));
    let head_size = serde_json::from_slice::<Value>(&index).expect("index")["head_size"]
        .as_u64()
        .expect("head_size");
    let sig: Value = serde_json::from_slice(&read(&format!("{case}/evidence.json.sig")))
        .expect("index signature");
    let list = SignatureList(vec![SignatureEntry {
        algorithm: "Ed25519".into(),
        key_id: sig["key_id"].as_str().expect("key_id").into(),
        signature: sig["signature"].as_str().expect("signature").into(),
    }]);
    list.verify_one(
        &Purpose::Index,
        &index,
        &[evidence.clone(), base.clone()],
        &DEFAULT_ACCEPT,
        Some(head_size),
    )
    .expect("the index verifies under the evidence key");
    for keys in [vec![base.clone()], vec![base_every_use.clone()]] {
        let refused = list.verify_one(
            &Purpose::Index,
            &index,
            &keys,
            &DEFAULT_ACCEPT,
            Some(head_size),
        );
        assert!(
            matches!(refused, Err(SignatureError::KeyUnknown(_))),
            "the index never verifies under the manifest key: {refused:?}"
        );
    }

    let receipts = String::from_utf8(read(&format!("{case}/receipts.jsonl"))).expect("UTF-8");
    let mut checked = 0;
    for line in receipts.lines() {
        let receipt: Value = serde_json::from_str(line).expect("receipt line");
        let kind = receipt["type"].as_str().expect("type");
        let list = SignatureList(vec![SignatureEntry {
            algorithm: "Ed25519".into(),
            key_id: receipt["key_id"].as_str().expect("key_id").into(),
            signature: receipt["signature"].as_str().expect("signature").into(),
        }]);
        let body = receipt["body"].as_str().expect("body").as_bytes();
        let purpose = Purpose::Receipt { kind };
        list.verify_one(
            &purpose,
            body,
            std::slice::from_ref(&evidence),
            &DEFAULT_ACCEPT,
            None,
        )
        .unwrap_or_else(|e| panic!("{kind} receipt: {e}"));
        let refused = list.verify_one(
            &purpose,
            body,
            std::slice::from_ref(&base_every_use),
            &DEFAULT_ACCEPT,
            None,
        );
        assert!(
            matches!(refused, Err(SignatureError::KeyUnknown(_))),
            "{refused:?}"
        );
        checked += 1;
    }
    assert!(checked > 0, "the fixture case ships receipts");

    // The note of the same bundle is signed by the evidence key too, as use `checkpoint`.
    let note = Note::parse(&read(&format!("{case}/checkpoint.note"))).expect("note");
    let keys = [evidence.clone(), base.clone()];
    assert_eq!(note.count_valid(&keys, &DEFAULT_ACCEPT, 1), Ok(1));
    assert_eq!(
        note.count_valid(&[base_every_use], &DEFAULT_ACCEPT, 1),
        Err(maos_audit::note::HeadError::KeyUnknown),
        "a note never verifies under the manifest key"
    );
}

#[test]
fn a_key_pinned_for_one_use_does_not_verify_another() {
    let key = evidence();
    let receipt_only =
        PinnedKey::new(ORIGIN, key.public_key(), vec![KeyUse::Receipt]).expect("pin");
    let body = b"maos.receipt.resume.v1\nlog_id=x\n";
    let list = key
        .sign(&Purpose::Receipt { kind: "resume" }, body)
        .expect("sign");
    assert!(list
        .verify_one(
            &Purpose::Receipt { kind: "resume" },
            body,
            std::slice::from_ref(&receipt_only),
            &DEFAULT_ACCEPT,
            None
        )
        .is_ok());
    // The same entry offered as a manifest signature (the digest here is an arbitrary 32 bytes).
    let as_manifest = list.verify_one(
        &Purpose::Manifest,
        &[1u8; 32],
        &[receipt_only],
        &DEFAULT_ACCEPT,
        None,
    );
    assert!(
        matches!(as_manifest, Err(SignatureError::KeyUnknown(_))),
        "{as_manifest:?}"
    );
}

#[test]
fn a_purpose_rejects_a_payload_without_its_domain_prefix() {
    let receipt_body = b"maos.receipt.scrub.v1\nlog_id=ab\n";
    // A receipt body is not a note, an expiry body is not a scrub body, and a manifest digest is
    // exactly 32 bytes: the prefixes are what keep one use from standing for another.
    assert!(matches!(
        Purpose::Note { origin: ORIGIN }.signed_message(receipt_body),
        Err(SignatureError::Purpose(_))
    ));
    assert!(matches!(
        Purpose::Receipt { kind: "expiry" }.signed_message(receipt_body),
        Err(SignatureError::Purpose(_))
    ));
    assert!(matches!(
        Purpose::Receipt { kind: "bogus" }.signed_message(b"maos.receipt.bogus.v1\n"),
        Err(SignatureError::Purpose(_))
    ));
    assert!(matches!(
        Purpose::Manifest.signed_message(&[0u8; 31]),
        Err(SignatureError::Purpose(_))
    ));
    assert!(matches!(
        Purpose::Note {
            origin: "maos/tlog/v1/NOT-HEX"
        }
        .signed_message(b"x\n"),
        Err(SignatureError::Purpose(_))
    ));
    let index = Purpose::Index
        .signed_message(b"{}\n")
        .expect("index message");
    assert_eq!(index.len(), 55, "22 prefix bytes, LF, 32 raw digest bytes");
    assert!(index.starts_with(b"maos.evidence-index.v1\n"));
    assert_eq!(&index[23..], Sha256::digest(b"{}\n").as_slice());
}

// ── E36-REQ-08: one Ed25519 line, key id as frozen ──────────────────────────

#[test]
fn a_host_signed_note_is_one_ed25519_entry_with_the_derived_key_id() {
    let key = evidence();
    let text = Note::message(ORIGIN, 10, &[0x5a; 32]);
    let list = SignatureList::signed(&Purpose::Note { origin: ORIGIN }, &text, key.signing_key())
        .expect("sign");
    assert_eq!(list.entries().len(), 1);
    let entry = &list.entries()[0];
    assert_eq!(entry.algorithm, "Ed25519");
    assert_eq!(entry.key_id, hex_of_key_id(&key.public_key()));
    assert_eq!(entry.key_id, key_id(Algorithm::Ed25519, &key.public_key()));
    assert_eq!(entry.key_id, key.key_id());
    assert!(
        entry.key_id.len() == 32
            && entry
                .key_id
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    assert_eq!(entry.signature.len(), 128);
    let json = serde_json::to_value(&list).expect("JSON");
    let object = json[0].as_object().expect("entry object");
    let mut names: Vec<&str> = object.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(names, ["algorithm", "key_id", "signature"]);

    // The same entry, rendered as the note's signature line, is the fixture's form.
    let note_bytes = Note::sign(ORIGIN, 10, &[0x5a; 32], &[key.signing_key()]).expect("note");
    let parsed = Note::parse(&note_bytes).expect("parse");
    let pinned = key.pinned(ORIGIN).expect("pin");
    let from_note = parsed.signature_list(&[pinned]);
    assert_eq!(
        from_note, list,
        "the note line and the list entry are one signature"
    );
}

#[test]
fn the_key_id_carries_no_name_and_depends_on_the_algorithm_and_key_only() {
    let a = evidence().public_key();
    let b = derive_pubkey(&audit_seed());
    assert_ne!(
        key_id(Algorithm::Ed25519, &a),
        key_id(Algorithm::Ed25519, &b)
    );
    // The note key hint is derived from the name; the key id is not.
    let one = PinnedKey::new("name-one", a, vec![KeyUse::Checkpoint]).expect("pin");
    let two = PinnedKey::new("name-two", a, vec![KeyUse::Checkpoint]).expect("pin");
    assert_eq!(one.key_id, two.key_id);
    assert_ne!(one.id4, two.id4);
}

// ── E36-REQ-62 / -70: algorithms, bounds, empty list ────────────────────────

#[test]
fn an_entry_naming_an_algorithm_outside_the_accepted_list_is_refused() {
    let key = evidence();
    let pinned = key.pinned(ORIGIN).expect("pin");
    let body = b"maos.receipt.resume.v1\n";
    let mut list = key
        .sign(&Purpose::Receipt { kind: "resume" }, body)
        .expect("sign");
    let purpose = Purpose::Receipt { kind: "resume" };
    assert!(list
        .verify_one(
            &purpose,
            body,
            std::slice::from_ref(&pinned),
            &DEFAULT_ACCEPT,
            None
        )
        .is_ok());

    // The accepted list excludes the algorithm of a perfectly good signature.
    let none = list.verify_one(&purpose, body, std::slice::from_ref(&pinned), &[], None);
    assert_eq!(
        none,
        Err(SignatureError::AlgorithmNotAccepted("Ed25519".into()))
    );

    // An entry naming an algorithm this build does not implement.
    list.0[0].algorithm = "Ed448".into();
    let refused = list.verify_one(&purpose, body, &[pinned], &DEFAULT_ACCEPT, None);
    assert_eq!(
        refused,
        Err(SignatureError::AlgorithmNotAccepted("Ed448".into()))
    );
}

#[test]
fn an_empty_list_and_a_malformed_entry_never_verify() {
    let key = evidence();
    let pinned = key.pinned(ORIGIN).expect("pin");
    let purpose = Purpose::Receipt { kind: "resume" };
    let body = b"maos.receipt.resume.v1\n";
    let empty = SignatureList::default();
    assert_eq!(
        empty.verify_one(
            &purpose,
            body,
            std::slice::from_ref(&pinned),
            &DEFAULT_ACCEPT,
            None
        ),
        Err(SignatureError::EmptyList)
    );
    let mut list = key.sign(&purpose, body).expect("sign");
    list.0[0].signature = list.0[0].signature.to_uppercase();
    assert!(matches!(
        list.verify_one(
            &purpose,
            body,
            std::slice::from_ref(&pinned),
            &DEFAULT_ACCEPT,
            None
        ),
        Err(SignatureError::Format(_))
    ));
    let mut list = key.sign(&purpose, body).expect("sign");
    list.0[0].key_id = "short".into();
    assert!(matches!(
        list.verify_one(
            &purpose,
            body,
            std::slice::from_ref(&pinned),
            &DEFAULT_ACCEPT,
            None
        ),
        Err(SignatureError::Format(_))
    ));
    let mut list = key.sign(&purpose, body).expect("sign");
    let flipped: String = list.0[0]
        .signature
        .chars()
        .enumerate()
        .map(|(i, c)| {
            if i == 0 {
                if c == '0' {
                    '1'
                } else {
                    '0'
                }
            } else {
                c
            }
        })
        .collect();
    list.0[0].signature = flipped;
    assert_eq!(
        list.verify_one(&purpose, body, &[pinned], &DEFAULT_ACCEPT, None),
        Err(SignatureError::BadSignature)
    );
}

#[test]
fn a_retired_key_or_one_past_its_bound_covers_nothing_but_a_manifest_ignores_the_size() {
    let key = evidence();
    let purpose = Purpose::Receipt { kind: "resume" };
    let body = b"maos.receipt.resume.v1\n";
    let list = key.sign(&purpose, body).expect("sign");
    let mut pinned = key.pinned(ORIGIN).expect("pin");
    pinned.valid_through_size = Some(3);
    let at = |size: u64, pinned: &PinnedKey| {
        list.verify_one(
            &purpose,
            body,
            std::slice::from_ref(pinned),
            &DEFAULT_ACCEPT,
            Some(size),
        )
    };
    assert!(
        at(3, &pinned).is_ok(),
        "the boundary is inclusive as a count"
    );
    assert_eq!(at(4, &pinned), Err(SignatureError::KeyRetired));
    pinned.retired = Some(true);
    assert_eq!(
        at(1, &pinned),
        Err(SignatureError::KeyRetired),
        "retired covers no position"
    );

    // A manifest key has no size bound (contract: retired flag only).
    let base_key = SigningKey::from_bytes(&audit_seed());
    let digest = [3u8; 32];
    let manifest_list =
        SignatureList::signed(&Purpose::Manifest, &digest, &base_key).expect("sign");
    let mut base = base_pinned();
    base.valid_through_size = Some(0);
    assert!(manifest_list
        .verify_one(
            &Purpose::Manifest,
            &digest,
            &[base.clone()],
            &DEFAULT_ACCEPT,
            None
        )
        .is_ok());
    base.retired = Some(true);
    assert_eq!(
        manifest_list.verify_one(&Purpose::Manifest, &digest, &[base], &DEFAULT_ACCEPT, None),
        Err(SignatureError::KeyRetired)
    );
}

#[test]
fn a_list_is_valid_with_one_good_entry_beside_entries_that_are_not() {
    let key = evidence();
    let pinned = key.pinned(ORIGIN).expect("pin");
    let purpose = Purpose::Receipt { kind: "resume" };
    let body = b"maos.receipt.resume.v1\n";
    let good = key.sign(&purpose, body).expect("sign").0.remove(0);
    let foreign = SignatureEntry {
        algorithm: "Ed448".into(),
        key_id: "0".repeat(32),
        signature: "0".repeat(228),
    };
    let list = SignatureList(vec![foreign, good]);
    assert!(list
        .verify_one(&purpose, body, &[pinned], &DEFAULT_ACCEPT, None)
        .is_ok());
}

// ── E36-REQ-70: the Host policy values ──────────────────────────────────────

#[test]
fn absent_policy_keys_mean_ed25519_and_one_valid_signature() {
    let policy = SignaturePolicy::from_lookup(&|_| None).expect("defaults");
    assert_eq!(policy.accept_algorithms, vec![Algorithm::Ed25519]);
    assert_eq!(policy.required_signatures, 1);
    assert_eq!(policy, SignaturePolicy::default());
}

/// A name that is held but empty is an override that fails the grammar. Read as "absent" it
/// would turn a file threshold of 2 into the default 1 (the Host overlay skips a key whenever the
/// variable exists, empty or not).
#[test]
fn an_empty_override_is_refused_and_never_read_as_absent() {
    for name in [
        "MAOS_AUDIT_ACCEPT_ALGORITHMS",
        "MAOS_AUDIT_REQUIRED_SIGNATURES",
    ] {
        let lookup = |asked: &str| (asked == name).then(String::new);
        let refused = SignaturePolicy::from_lookup(&lookup).expect_err(name);
        assert!(refused.contains(name), "{refused}");
    }
}

#[test]
fn set_policy_keys_are_read_and_a_bad_value_is_refused_naming_its_variable() {
    let set = |name: &str| match name {
        "MAOS_AUDIT_ACCEPT_ALGORITHMS" => Some("Ed25519".to_owned()),
        "MAOS_AUDIT_REQUIRED_SIGNATURES" => Some("2".to_owned()),
        _ => None,
    };
    let policy = SignaturePolicy::from_lookup(&set).expect("policy");
    assert_eq!(policy.required_signatures, 2);
    assert_eq!(policy.accept_algorithms, vec![Algorithm::Ed25519]);

    for (name, value) in [
        ("MAOS_AUDIT_ACCEPT_ALGORITHMS", "Ed448"),
        ("MAOS_AUDIT_ACCEPT_ALGORITHMS", "Ed25519,Ed25519"),
        ("MAOS_AUDIT_ACCEPT_ALGORITHMS", "Ed25519,"),
        ("MAOS_AUDIT_ACCEPT_ALGORITHMS", "ed25519"),
        ("MAOS_AUDIT_REQUIRED_SIGNATURES", "0"),
        ("MAOS_AUDIT_REQUIRED_SIGNATURES", "17"),
        ("MAOS_AUDIT_REQUIRED_SIGNATURES", "-1"),
        ("MAOS_AUDIT_REQUIRED_SIGNATURES", "two"),
    ] {
        let lookup = |asked: &str| (asked == name).then(|| value.to_owned());
        let refused = SignaturePolicy::from_lookup(&lookup).expect_err(value);
        assert!(refused.contains(name), "{refused}");
    }
    assert_eq!(SignaturePolicy::parse_required("16"), Ok(16));
    assert_eq!(SignaturePolicy::parse_required("1"), Ok(1));
}

/// Receipts and the index carry a key id and a signature and no algorithm: the algorithm is the
/// pin's. The fixture's own lines verify through the detached form, and not under the manifest key.
#[test]
fn fixture_receipts_and_index_verify_detached_with_the_algorithm_from_the_pin() {
    use maos_audit::signature::verify_detached;
    let evidence = evidence().pinned(ORIGIN).expect("pin");
    let base = base_pinned();
    let case = "inputs/cases/retained_expired_retained/bundle";
    let index = read(&format!("{case}/evidence.json"));
    let sig: Value =
        serde_json::from_slice(&read(&format!("{case}/evidence.json.sig"))).expect("JSON");
    let key = sig["key_id"].as_str().expect("key_id");
    let signature = sig["signature"].as_str().expect("signature");
    verify_detached(
        &Purpose::Index,
        &index,
        key,
        signature,
        std::slice::from_ref(&evidence),
        &DEFAULT_ACCEPT,
        Some(1),
    )
    .expect("the index verifies detached");
    assert!(matches!(
        verify_detached(
            &Purpose::Index,
            &index,
            key,
            signature,
            std::slice::from_ref(&base),
            &DEFAULT_ACCEPT,
            Some(1)
        ),
        Err(SignatureError::KeyUnknown(_))
    ));
    assert_eq!(
        verify_detached(
            &Purpose::Index,
            &index,
            key,
            signature,
            std::slice::from_ref(&evidence),
            &[],
            Some(1)
        ),
        Err(SignatureError::AlgorithmNotAccepted("Ed25519".into())),
        "the pin's algorithm is checked against the accepted list"
    );
    let receipts = String::from_utf8(read(&format!("{case}/receipts.jsonl"))).expect("UTF-8");
    for line in receipts.lines() {
        let receipt: Value = serde_json::from_str(line).expect("line");
        verify_detached(
            &Purpose::Receipt {
                kind: receipt["type"].as_str().expect("type"),
            },
            receipt["body"].as_str().expect("body").as_bytes(),
            receipt["key_id"].as_str().expect("key_id"),
            receipt["signature"].as_str().expect("signature"),
            std::slice::from_ref(&evidence),
            &DEFAULT_ACCEPT,
            None,
        )
        .expect("a receipt verifies detached");
    }
}

/// An entry that names an algorithm other than its key's is refused, not trusted.
#[test]
fn an_entry_naming_another_algorithm_than_its_pin_is_refused() {
    let key = evidence();
    let pinned = key.pinned(ORIGIN).expect("pin");
    let purpose = Purpose::Receipt { kind: "resume" };
    let body = b"maos.receipt.resume.v1\n";
    let mut list = key.sign(&purpose, body).expect("sign");
    list.0[0].algorithm = "ed25519".into();
    assert!(matches!(
        list.verify_one(
            &purpose,
            body,
            std::slice::from_ref(&pinned),
            &DEFAULT_ACCEPT,
            None
        ),
        Err(SignatureError::AlgorithmNotAccepted(_))
    ));
}

#[test]
fn a_leaf_index_is_covered_below_the_bound_without_adding_one() {
    let mut pinned = evidence().pinned(ORIGIN).expect("pin");
    pinned.valid_through_size = Some(3);
    assert!(pinned.covers_leaf_index(2).is_ok());
    assert_eq!(pinned.covers_leaf_index(3), Err(SignatureError::KeyRetired));
    assert_eq!(
        pinned.covers_leaf_index(u64::MAX),
        Err(SignatureError::KeyRetired)
    );
    pinned.valid_through_size = None;
    assert!(pinned.covers_leaf_index(u64::MAX).is_ok());
}

#[test]
fn the_evidence_key_gives_a_sign_adapter_the_raw_signature_and_the_hint() {
    let key = evidence();
    let text = Note::message(ORIGIN, 10, &[0x5a; 32]);
    let raw = key
        .sign_raw(&Purpose::Note { origin: ORIGIN }, &text)
        .expect("raw");
    let list = key
        .sign(&Purpose::Note { origin: ORIGIN }, &text)
        .expect("list");
    assert_eq!(hex::encode(raw), list.entries()[0].signature);
    assert_eq!(
        key.id4(ORIGIN),
        maos_audit::signature::note_key_hint(ORIGIN, &key.public_key())
    );
    assert!(key.sign_raw(&Purpose::Manifest, &[0u8; 32]).is_err());
}
