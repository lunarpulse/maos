#![forbid(unsafe_code)]

//! Story 36.2-C (E36-REQ-162) — the Rust trust-file loader and producer against the golden
//! fixture's trust files and the shared Ed25519 vector file: the loader refuses what the Python
//! verifier refuses, a public key whose y is not below p included.

use std::path::{Path, PathBuf};

use maos_audit::evidence_key::EvidenceKey;
use maos_audit::sealed_export::derive_pubkey;
use maos_audit::signature::{note_key_hint, Algorithm, KeyUse, PinnedKey, SignaturePolicy};
use maos_audit::trust_file::{TrustFile, TrustFileError, MAX_JSON_DEPTH};
use serde_json::Value;
use sha2::{Digest, Sha256};

const ORIGIN: &str = "maos/tlog/v1/00112233445566778899aabbccddeeff";

fn fixture(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../maos-eval/fixtures/evidence-core-v1")
        .join(relative)
}

fn trust_bytes(name: &str) -> Vec<u8> {
    let path = fixture(&format!("inputs/trust/{name}.json"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn audit_seed() -> [u8; 32] {
    Sha256::digest(b"maos-golden-evidence-core-v1/seed/audit-base").into()
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let word = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, b)| acc | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[((word >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The vkey of an arbitrary 32-byte public key under `ORIGIN`, hint derived as the contract says.
fn vkey_of(public_key: &[u8]) -> String {
    let mut material = vec![0x01];
    material.extend_from_slice(public_key);
    format!(
        "{ORIGIN}+{}+{}",
        hex::encode(note_key_hint(ORIGIN, public_key)),
        base64(&material)
    )
}

/// A trust file pinning exactly the given keys (as checkpoint keys), required_signatures 1.
fn trust_with_keys(keys: &[Vec<u8>]) -> Vec<u8> {
    let entries: Vec<Value> = keys
        .iter()
        .map(|key| serde_json::json!({"vkey": vkey_of(key), "use": ["checkpoint"]}))
        .collect();
    serde_json::to_vec_pretty(&serde_json::json!({
        "schema": "maos.verifier-trust.v1",
        "origin": ORIGIN,
        "keys": entries,
        "accept_algorithms": ["Ed25519"],
        "required_signatures": 1
    }))
    .expect("JSON")
}

fn good_key() -> Vec<u8> {
    EvidenceKey::for_host(&audit_seed(), None)
        .expect("key")
        .public_key()
        .to_vec()
}

fn text_of(name: &str) -> String {
    String::from_utf8(trust_bytes(name)).expect("UTF-8")
}

// ── what loads, and what the loader makes of it ─────────────────────────────

#[test]
fn the_standard_trust_file_loads_with_its_keys_uses_and_policy() {
    let file = TrustFile::parse(&trust_bytes("standard")).expect("standard.json loads");
    assert_eq!(file.origin, ORIGIN);
    assert_eq!(file.required_signatures, 1);
    assert_eq!(file.accept_algorithms, vec![Algorithm::Ed25519]);
    assert_eq!(file.keys.len(), 2);
    assert_eq!(file.keys[0].uses, vec![KeyUse::Checkpoint, KeyUse::Receipt]);
    assert_eq!(file.keys[1].uses, vec![KeyUse::Manifest]);
    assert_eq!(
        file.keys[0].public_key.to_vec(),
        good_key(),
        "the first key is the evidence subkey"
    );
    assert_eq!(file.keys[1].public_key, derive_pubkey(&audit_seed()));
    assert!(file.unimplemented.is_empty());
}

#[test]
fn bounds_flags_and_an_empty_accept_list_load_as_written() {
    let bounded = TrustFile::parse(&trust_bytes("receipt-bound-3")).expect("loads");
    let bound = bounded
        .keys
        .iter()
        .find(|key| key.valid_through_size.is_some())
        .expect("a bounded key");
    assert_eq!(bound.valid_through_size, Some(3));
    assert_eq!(bound.uses, vec![KeyUse::Receipt]);

    let retired = TrustFile::parse(&trust_bytes("head-key-retired")).expect("loads");
    assert_eq!(retired.keys[0].retired, Some(true));

    // The list may be empty: the file loads and every signature then fails the policy.
    let none = TrustFile::parse(&trust_bytes("accept-none")).expect("loads");
    assert!(none.accept_algorithms.is_empty());

    // A file whose origin alone differs still loads.
    let other = TrustFile::parse(&trust_bytes("origin-other")).expect("loads");
    assert_eq!(
        other.origin,
        "maos/tlog/v1/ffeeddccbbaa99887766554433221100"
    );
}

#[test]
fn every_fixture_trust_file_that_loads_renders_back_byte_for_byte() {
    for name in [
        "standard",
        "threshold-two",
        "accept-none",
        "head-key-retired",
        "head-key-receipt-only",
        "receipt-bound-3",
        "receipt-bound-8",
        "second-key-checkpoint-only",
    ] {
        let bytes = trust_bytes(name);
        let file = TrustFile::parse(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            file.render().expect("render"),
            bytes,
            "{name}: the producer's form is the fixture's"
        );
    }
}

// ── what is refused ─────────────────────────────────────────────────────────

#[test]
fn the_fixture_files_the_contract_refuses_are_refused() {
    for name in [
        "duplicate-key",
        "key-unknown-field",
        "no-required-signatures",
        "use-empty",
        "vkey-id-not-derived",
        "small-order-key",
    ] {
        let refused = TrustFile::parse(&trust_bytes(name));
        assert!(
            matches!(refused, Err(TrustFileError::Unreadable(_))),
            "{name}: {refused:?}"
        );
    }
}

#[test]
fn strictness_beyond_the_fixture_files() {
    let standard = text_of("standard");
    let key_line_of = |text: &str| {
        let doc: Value = serde_json::from_str(text).expect("JSON");
        doc["keys"][0]["vkey"].as_str().expect("vkey").to_owned()
    };
    let first_vkey = key_line_of(&standard);
    let refused: Vec<(&str, String)> = vec![
        (
            "a duplicate top-level key",
            standard.replacen("\"origin\"", "\"origin\": \"x\", \"origin\"", 1),
        ),
        (
            "a duplicate key inside a key entry",
            standard.replacen("\"use\"", "\"use\": [\"receipt\"], \"use\"", 1),
        ),
        (
            "required_signatures as a float",
            standard.replace("\"required_signatures\": 1", "\"required_signatures\": 1.0"),
        ),
        (
            "required_signatures as a boolean",
            standard.replace(
                "\"required_signatures\": 1",
                "\"required_signatures\": true",
            ),
        ),
        (
            "required_signatures zero",
            standard.replace("\"required_signatures\": 1", "\"required_signatures\": 0"),
        ),
        (
            "required_signatures above the checkpoint keys",
            standard.replace("\"required_signatures\": 1", "\"required_signatures\": 2"),
        ),
        (
            "a wrong schema",
            standard.replace("maos.verifier-trust.v1", "maos.verifier-trust.v2"),
        ),
        (
            "an origin in capitals",
            standard.replacen(
                "00112233445566778899aabbccddeeff",
                "00112233445566778899AABBCCDDEEFF",
                1,
            ),
        ),
        ("an empty origin", standard.replacen(ORIGIN, "", 1)),
        (
            "an unknown algorithm name",
            standard.replace("\"Ed25519\"", "\"Ed448\""),
        ),
        (
            "an unknown use",
            standard.replacen("\"checkpoint\"", "\"witness\"", 1),
        ),
        ("an empty vkey", standard.replacen(&first_vkey, "", 1)),
        (
            "a vkey with no key material",
            standard.replacen(&first_vkey, ORIGIN, 1),
        ),
        (
            "an unknown top-level key",
            standard.replacen("\"keys\"", "\"extra\": 1, \"keys\"", 1),
        ),
        (
            "a retired flag that is not a boolean",
            standard.replacen(
                "\"use\": [\n        \"manifest\"\n      ]",
                "\"use\": [\n        \"manifest\"\n      ],\n      \"retired\": 1",
                1,
            ),
        ),
        ("trailing text after the object", format!("{standard}{{}}")),
        ("a byte order mark", format!("\u{feff}{standard}")),
        ("an empty file", String::new()),
        ("a JSON array", "[]".to_owned()),
    ];
    for (why, text) in refused {
        let outcome = TrustFile::parse(text.as_bytes());
        assert!(
            matches!(outcome, Err(TrustFileError::Unreadable(_))),
            "{why}: {outcome:?}"
        );
    }
}

#[test]
fn a_repeated_public_key_is_refused_even_with_another_use() {
    let key = good_key();
    let refused = TrustFile::parse(&trust_with_keys(&[key.clone(), key]));
    assert!(
        matches!(refused, Err(TrustFileError::Unreadable(_))),
        "{refused:?}"
    );
}

#[test]
fn nesting_beyond_the_limit_is_a_limit_not_unreadable() {
    let depth = MAX_JSON_DEPTH + 4;
    let nested = format!("{}{}", "[".repeat(depth), "]".repeat(depth));
    let text = format!("{{\"schema\": \"maos.verifier-trust.v1\", \"x\": {nested}}}");
    let outcome = TrustFile::parse(text.as_bytes());
    assert!(
        matches!(outcome, Err(TrustFileError::Limit(_))),
        "{outcome:?}"
    );
    // Brackets inside strings do not count.
    let bracket_string = text_of("standard").replacen(
        "\"maos.verifier-trust.v1\"",
        &format!("\"{}\"", "[".repeat(depth)),
        1,
    );
    let outcome = TrustFile::parse(bracket_string.as_bytes());
    assert!(
        matches!(outcome, Err(TrustFileError::Unreadable(_))),
        "a wrong schema, not a limit: {outcome:?}"
    );
}

// ── E36-REQ-162: y not below p ──────────────────────────────────────────────

/// `p = 2^255 - 19`, little-endian.
fn p_le() -> [u8; 32] {
    let mut p = [0xff_u8; 32];
    p[0] = 0xed;
    p[31] = 0x7f;
    p
}

#[test]
fn a_public_key_whose_y_is_not_below_p_is_refused() {
    // y = p, y = p + 1 (the identity written non-canonically), and y = 2^255 - 1.
    let mut y_equals_p = p_le();
    let mut y_p_plus_1 = p_le();
    y_p_plus_1[0] = 0xee;
    let mut y_max = [0xff_u8; 32];
    y_max[31] = 0x7f;
    // The sign bit set on top of a y that is not below p.
    y_equals_p[31] |= 0x80;
    let mut keys = vec![y_equals_p, y_p_plus_1, y_max];
    let mut sign_clear = p_le();
    sign_clear[31] &= 0x7f;
    keys.push(sign_clear);
    for key in keys {
        let outcome = TrustFile::parse(&trust_with_keys(&[key.to_vec()]));
        match outcome {
            Err(TrustFileError::Unreadable(why)) => {
                assert!(!why.is_empty());
            }
            other => panic!("{key:02x?}: {other:?}"),
        }
    }
}

#[test]
fn the_shared_vector_file_gives_the_same_verdict_on_every_public_key() {
    let path = fixture("inputs/crypto/ed25519-vectors.json");
    let vectors: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("vector file")).expect("JSON");
    let mut refused_for_the_key = 0;
    let mut loaded = 0;
    for vector in vectors["vectors"].as_array().expect("vectors") {
        let id = vector["id"].as_str().expect("id");
        let key = hex::decode(vector["public_key"].as_str().expect("public_key")).expect("hex");
        if key.len() != 32 {
            continue;
        }
        let outcome = TrustFile::parse(&trust_with_keys(&[key]));
        if id.starts_with("non-canonical-a") || id.starts_with("small-order-a") {
            assert!(
                outcome.is_err(),
                "{id}: the loader accepted a key the verifier rejects"
            );
            refused_for_the_key += 1;
        }
        if id.starts_with("rfc8032") {
            assert!(outcome.is_ok(), "{id}: {outcome:?}");
            loaded += 1;
        }
    }
    assert!(
        refused_for_the_key > 0,
        "the vector file holds public-key vectors to refuse"
    );
    assert!(loaded > 0, "the vector file holds RFC 8032 keys that load");
}

// ── the producer ────────────────────────────────────────────────────────────

fn host_keys() -> Vec<PinnedKey> {
    let evidence = EvidenceKey::for_host(&audit_seed(), None).expect("key");
    vec![
        evidence.pinned(ORIGIN).expect("pin"),
        PinnedKey::new(ORIGIN, derive_pubkey(&audit_seed()), vec![KeyUse::Manifest]).expect("pin"),
    ]
}

#[test]
fn the_host_trust_file_with_the_default_policy_is_the_fixture_standard_file() {
    let file = TrustFile::for_host(ORIGIN, host_keys(), &SignaturePolicy::default())
        .expect("a Host with no policy writes Ed25519 and one signature");
    assert_eq!(
        file.render().expect("render"),
        trust_bytes("standard"),
        "OD-6 A: absent Host keys mean Ed25519 and one valid signature"
    );
    assert_eq!(file.required_signatures, 1);
    assert_eq!(file.accept_algorithms, vec![Algorithm::Ed25519]);
}

#[test]
fn the_host_trust_file_writes_the_host_policy() {
    let policy = SignaturePolicy {
        accept_algorithms: Vec::new(),
        required_signatures: 1,
        required_algorithms: Vec::new(),
    };
    let file = TrustFile::for_host(ORIGIN, host_keys(), &policy).expect("an empty list loads");
    let bytes = file.render().expect("render");
    assert_eq!(bytes, trust_bytes("accept-none"));
    // More signatures than checkpoint keys cannot be written: the loader would refuse the file.
    let greedy = SignaturePolicy {
        accept_algorithms: vec![Algorithm::Ed25519],
        required_signatures: 2,
        required_algorithms: Vec::new(),
    };
    assert!(matches!(
        TrustFile::for_host(ORIGIN, host_keys(), &greedy),
        Err(TrustFileError::Unreadable(_))
    ));
    assert!(
        TrustFile::for_host("maos/tlog/v1/xyz", host_keys(), &SignaturePolicy::default()).is_err()
    );
}

#[test]
fn a_key_of_a_type_this_build_cannot_verify_loads_and_counts_nothing() {
    // Type 0x02 (a hypothetical algorithm): the hint is still derived from the name and the key.
    let mut material = vec![0x02];
    material.extend_from_slice(&[7u8; 40]);
    let mut hasher = Sha256::new();
    hasher.update(ORIGIN.as_bytes());
    hasher.update([0x0A, 0x02]);
    hasher.update([7u8; 40]);
    let hint = hex::encode(&hasher.finalize()[..4]);
    let standard = text_of("standard");
    let doc: Value = serde_json::from_str(&standard).expect("JSON");
    let mut doc = doc;
    doc["keys"]
        .as_array_mut()
        .expect("keys")
        .push(serde_json::json!({
            "vkey": format!("{ORIGIN}+{hint}+{}", base64(&material)),
            "use": ["checkpoint"]
        }));
    let file = TrustFile::parse(&serde_json::to_vec(&doc).expect("JSON")).expect("loads");
    assert_eq!(file.keys.len(), 2, "the implemented keys");
    assert_eq!(file.unimplemented.len(), 1);
    assert_eq!(file.unimplemented[0].key_type, 0x02);
}

// ── regressions: shapes the struct derive or `Option` would let through ──────

/// A struct reads a positional array too; a trust file and its key entries are objects only.
#[test]
fn positional_arrays_are_not_trust_files_or_key_entries() {
    let standard: Value = serde_json::from_slice(&trust_bytes("standard")).expect("JSON");
    // The five top-level fields in declaration order, as an array.
    let as_array = serde_json::json!([
        standard["schema"],
        standard["origin"],
        standard["keys"],
        standard["accept_algorithms"],
        standard["required_signatures"]
    ]);
    let outcome = TrustFile::parse(&serde_json::to_vec(&as_array).expect("JSON"));
    assert!(
        matches!(outcome, Err(TrustFileError::Unreadable(_))),
        "{outcome:?}"
    );

    // A key entry as [vkey, use].
    let mut doc = standard.clone();
    let first = doc["keys"][0].clone();
    doc["keys"][0] = serde_json::json!([first["vkey"], first["use"]]);
    let outcome = TrustFile::parse(&serde_json::to_vec(&doc).expect("JSON"));
    assert!(
        matches!(outcome, Err(TrustFileError::Unreadable(_))),
        "{outcome:?}"
    );
}

/// The contract permits omission, not `null`: a null bound or flag would read as an unbounded,
/// active pin.
#[test]
fn null_constraints_are_refused() {
    for field in ["valid_through_size", "retired"] {
        let mut doc: Value = serde_json::from_slice(&trust_bytes("standard")).expect("JSON");
        doc["keys"][0][field] = Value::Null;
        let outcome = TrustFile::parse(&serde_json::to_vec(&doc).expect("JSON"));
        assert!(
            matches!(outcome, Err(TrustFileError::Unreadable(_))),
            "{field}: {outcome:?}"
        );
    }
}

fn unsupported_entry(key: &[u8], uses: &[&str]) -> Value {
    let mut material = vec![0x02];
    material.extend_from_slice(key);
    let mut hasher = Sha256::new();
    hasher.update(ORIGIN.as_bytes());
    hasher.update([0x0A, 0x02]);
    hasher.update(key);
    serde_json::json!({
        "vkey": format!("{ORIGIN}+{}+{}", hex::encode(&hasher.finalize()[..4]), base64(&material)),
        "use": uses
    })
}

/// Two identical unsupported checkpoint pins must not stand in for a second key: the file below
/// would otherwise load with `required_signatures` 3 (one key + two copies).
#[test]
fn duplicate_unsupported_pins_are_refused() {
    let mut doc: Value = serde_json::from_slice(&trust_bytes("standard")).expect("JSON");
    let entry = unsupported_entry(&[7u8; 40], &["checkpoint"]);
    let keys = doc["keys"].as_array_mut().expect("keys");
    keys.push(entry.clone());
    keys.push(entry);
    doc["required_signatures"] = serde_json::json!(3);
    let outcome = TrustFile::parse(&serde_json::to_vec(&doc).expect("JSON"));
    assert!(
        matches!(outcome, Err(TrustFileError::Unreadable(_))),
        "{outcome:?}"
    );
}

/// A loaded file renders to a file that loads to the same thing: unsupported pins are kept with
/// their use, bound and flag.
#[test]
fn unsupported_pins_survive_a_render() {
    let mut doc: Value = serde_json::from_slice(&trust_bytes("standard")).expect("JSON");
    let mut entry = unsupported_entry(&[9u8; 40], &["checkpoint"]);
    entry["valid_through_size"] = serde_json::json!(5);
    entry["retired"] = serde_json::json!(false);
    doc["keys"].as_array_mut().expect("keys").push(entry);
    doc["required_signatures"] = serde_json::json!(2);
    let loaded = TrustFile::parse(&serde_json::to_vec(&doc).expect("JSON")).expect("loads");
    assert_eq!(loaded.unimplemented.len(), 1);
    let rendered = loaded.render().expect("render");
    let again = TrustFile::parse(&rendered).expect("the rendered file loads again");
    assert_eq!(again, loaded);
    assert_eq!(again.unimplemented[0].valid_through_size, Some(5));
    assert_eq!(again.required_signatures, 2);
}

/// One public key is one pin, whatever type tag it carries: the same bytes under Ed25519 and an
/// unsupported tag must not count as two checkpoint keys.
#[test]
fn one_key_under_two_type_tags_is_refused() {
    let mut doc: Value = serde_json::from_slice(&trust_bytes("standard")).expect("JSON");
    let key = good_key();
    let mut material = vec![0x02];
    material.extend_from_slice(&key);
    let mut hasher = Sha256::new();
    hasher.update(ORIGIN.as_bytes());
    hasher.update([0x0A, 0x02]);
    hasher.update(&key);
    doc["keys"].as_array_mut().expect("keys").push(serde_json::json!({
        "vkey": format!("{ORIGIN}+{}+{}", hex::encode(&hasher.finalize()[..4]), base64(&material)),
        "use": ["checkpoint"]
    }));
    doc["required_signatures"] = serde_json::json!(2);
    let outcome = TrustFile::parse(&serde_json::to_vec(&doc).expect("JSON"));
    assert!(
        matches!(outcome, Err(TrustFileError::Unreadable(_))),
        "{outcome:?}"
    );
}

/// The same document limit at `load` and at `parse`.
#[test]
fn the_document_limit_is_the_same_at_load_and_parse() {
    use maos_audit::trust_file::MAX_TRUST_BYTES;
    assert_eq!(MAX_TRUST_BYTES, 64 * 1024 * 1024);
    let mut big = trust_bytes("standard");
    big.resize(usize::try_from(MAX_TRUST_BYTES).expect("fits") + 1, b' ');
    assert!(matches!(
        TrustFile::parse(&big),
        Err(TrustFileError::Limit(_))
    ));
    let dir = std::env::temp_dir().join(format!("maos-trust-limit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("big.json");
    std::fs::write(&path, &big).expect("write");
    let loaded = TrustFile::load(&path);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        matches!(loaded, Err(TrustFileError::Limit(_))),
        "{loaded:?}"
    );
}
