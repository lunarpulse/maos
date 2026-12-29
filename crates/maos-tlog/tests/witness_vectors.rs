//! Story 37.1 — the witness codec against the frozen set `evidence-anchor-v1`.
//!
//! **Plants (`src/witness.rs`):** swap the `time` and origin lines in `ed25519_message`; write the name
//! length of `ml_dsa_44_message` as two bytes; drop the type byte from `key_hint`. Each fails a vector.

use std::collections::HashSet;
use std::path::PathBuf;

use ed25519_dalek::{Signature, Verifier as _, VerifyingKey};
use maos_tlog::proof::verify_consistency;
use maos_tlog::tree::Hash;
use maos_tlog::witness::{
    checkpoint_of, ed25519_message, key_hint, ml_dsa_44_message, parse_answer, parse_size,
    request_body, verify_cosignature, Answer, CosignatureType, SignatureLine, SignatureVerifier,
    WitnessError, WitnessKey, MAX_PROOF_LINES,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../maos-eval/fixtures/evidence-anchor-v1")
}

fn read(path: &str) -> Vec<u8> {
    std::fs::read(fixture().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn json(path: &str) -> Value {
    serde_json::from_slice(&read(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn vectors(case: &str) -> (Vec<Value>, Vec<Value>) {
    let list = |value: Value| value["vectors"].as_array().expect("vectors").clone();
    (
        list(json(&format!("inputs/cases/{case}/vectors.json"))),
        list(json(&format!("expected/{case}.json"))),
    )
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("no {key} in {value}"))
}

fn hash(base64: &str) -> Hash {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(base64)
        .expect("base64")
        .try_into()
        .expect("32 bytes")
}

fn kind_of(byte: u64) -> CosignatureType {
    match byte {
        4 => CosignatureType::Ed25519,
        6 => CosignatureType::MlDsa44,
        other => panic!("type {other}"),
    }
}

/// The key of a `name+hint+base64(type || public key)` verifier string.
fn witness_key(vkey: &str) -> WitnessKey {
    use base64::Engine as _;
    let mut parts = vkey.splitn(3, '+');
    let (name, hint, encoded) = (
        parts.next().unwrap(),
        parts.next().unwrap(),
        parts.next().unwrap(),
    );
    let raw = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .expect("key base64");
    let key = WitnessKey {
        name: name.to_owned(),
        kind: kind_of(u64::from(raw[0])),
        public_key: raw[1..].to_vec(),
    };
    assert_eq!(
        hex::encode(key.key_id()),
        hint,
        "{name}: the hint of its own vkey"
    );
    key
}

/// Ed25519 is checked for real. ML-DSA-44 arrives with story 37.2: until then only the exact
/// (key, message, signature) triples torchwood's library signed pass, so a message built differently fails.
struct Stub {
    ml_dsa: HashSet<(String, String, String)>,
}

impl Stub {
    fn new() -> Self {
        let captured = json("inputs/crypto/mldsa-captured.json");
        let ml_dsa = captured["signatures"]
            .as_array()
            .expect("signatures")
            .iter()
            .map(|s| {
                (
                    text(s, "public_key_hex").to_owned(),
                    text(s, "message_sha256").to_owned(),
                    text(s, "signature_hex").to_owned(),
                )
            })
            .collect();
        Self { ml_dsa }
    }
}

impl SignatureVerifier for Stub {
    fn verify(
        &self,
        kind: CosignatureType,
        public_key: &[u8],
        message: &[u8],
        signature: &[u8],
    ) -> bool {
        match kind {
            CosignatureType::Ed25519 => {
                let key = VerifyingKey::from_bytes(public_key.try_into().expect("32-byte key"))
                    .expect("a key");
                let signature = Signature::from_slice(signature).expect("64 bytes");
                key.verify(message, &signature).is_ok()
            }
            CosignatureType::MlDsa44 => self.ml_dsa.contains(&(
                hex::encode(public_key),
                hex::encode(Sha256::digest(message)),
                hex::encode(signature),
            )),
        }
    }
}

#[test]
fn messages_equal_the_frozen_bytes_for_both_types() {
    let (inputs, expected) = vectors("cosignature_messages");
    assert!(!inputs.is_empty());
    for (input, want) in inputs.iter().zip(&expected) {
        let name = text(input, "name");
        let time = input["timestamp"].as_u64().expect("timestamp");
        let size = input["size"].as_u64().expect("size");
        let origin = text(input, "origin");
        let root = hash(text(input, "root_base64"));
        let note_text = format!("{origin}\n{size}\n{}\n", text(input, "root_base64"));
        assert_eq!(
            hex::encode(ed25519_message(time, &note_text)),
            text(want, "type_0x04_message_hex"),
            "{name}: cosignature/v1"
        );
        let ml = ml_dsa_44_message(text(input, "cosigner_name"), time, origin, size, &root)
            .expect("message");
        assert_eq!(
            hex::encode(ml),
            text(want, "type_0x06_message_hex"),
            "{name}: subtree/v1"
        );
    }
}

#[test]
fn key_hints_equal_the_frozen_ids_for_both_types() {
    let (inputs, expected) = vectors("key_id_vectors_type_0x04_0x06");
    for (input, want) in inputs.iter().zip(&expected) {
        let kind = kind_of(input["signature_type"].as_u64().expect("type"));
        let public_key = hex::decode(text(input, "public_key_hex")).expect("hex");
        assert_eq!(public_key.len(), kind.public_key_bytes());
        assert_eq!(
            hex::encode(key_hint(text(input, "key_name"), kind, &public_key)),
            text(want, "id4_hex"),
            "{}",
            text(input, "name")
        );
    }
}

#[test]
fn cosignature_lines_parse_reencode_and_judge_as_frozen() {
    let stub = Stub::new();
    for case in [
        "ed25519_cosignature_vectors",
        "ml_dsa_44_torchwood_captured_lines",
    ] {
        let (inputs, expected) = vectors(case);
        for (input, want) in inputs.iter().zip(&expected) {
            let name = text(input, "name");
            let key = witness_key(text(input, "vkey"));
            let raw = text(input, "line");
            let line = SignatureLine::parse(raw.strip_suffix('\n').expect("LF")).expect(name);
            assert_eq!(line.encode(), raw, "{case}/{name}: re-encoded");
            let mut note = text(input, "note").to_owned();
            if !note.contains("\n\n") {
                note.push('\n');
            }
            let note = checkpoint_of(&note).expect("note");
            let got = if !key.claims(&line) {
                "unknown_key"
            } else {
                match verify_cosignature(&stub, &key, &line, &note) {
                    Ok(Some(_)) => "valid",
                    Ok(None) => "signature_invalid",
                    Err(WitnessError::PayloadLength { .. }) => "bad_payload_length",
                    Err(other) => panic!("{case}/{name}: {other}"),
                }
            };
            assert_eq!(got, text(want, "verdict"), "{case}/{name}");
        }
    }
}

/// Every scenario of a case file, variants included, beside its expected document.
fn scenarios() -> Vec<(String, Value, Value)> {
    let manifest = json("manifest.json");
    let mut out = Vec::new();
    for case in manifest["cases"].as_array().expect("cases") {
        let id = text(case, "id");
        for input in case["inputs"].as_array().expect("inputs") {
            let path = input.as_str().expect("path");
            if !path.ends_with("/scenario.json") {
                continue;
            }
            let scenario = json(path);
            let expected = json(text(case, "expected"));
            match scenario["variants"].as_array() {
                Some(variants) => {
                    for (s, e) in variants
                        .iter()
                        .zip(expected["variants"].as_array().expect("expected variants"))
                    {
                        out.push((id.to_owned(), s.clone(), e.clone()));
                    }
                }
                None => out.push((id.to_owned(), scenario, expected)),
            }
        }
    }
    out
}

#[test]
fn every_frozen_request_body_is_built_byte_for_byte() {
    let mut built = 0;
    for (id, _, expected) in scenarios() {
        let Some(posts) = expected["posts"].as_array() else {
            continue;
        };
        for post in posts {
            let Some(body) = post["body"].as_str() else {
                continue;
            };
            let (head, note) = body.split_once("\n\n").expect("an empty line");
            let mut lines = head.split('\n');
            let old = parse_size(lines.next().unwrap().strip_prefix("old ").expect("old"))
                .expect("a canonical size");
            let proof: Vec<Hash> = lines.map(hash).collect();
            assert_eq!(
                request_body(old, &proof, note).expect(&id),
                body,
                "{id}: request body"
            );
            built += 1;
        }
    }
    assert!(built > 20, "only {built} request bodies in the set");
}

#[test]
fn the_frozen_proof_from_5_to_13_is_a_consistency_proof_of_the_frozen_tree() {
    let leaf = |i: u64| -> Hash {
        let mut data = vec![0u8];
        data.extend_from_slice(format!("maos-golden-evidence-anchor-v1/main/leaf/{i}").as_bytes());
        Sha256::digest(data).into()
    };
    let root = |n: u64| maos_tlog::proof::mth(&(0..n).map(leaf).collect::<Vec<_>>());
    let (_, _, expected) = scenarios()
        .into_iter()
        .find(|(id, ..)| id == "request_with_proof")
        .expect("the case");
    let body = text(&expected["posts"][0], "body");
    let (head, note) = body.split_once("\n\n").unwrap();
    let proof: Vec<Hash> = head.split('\n').skip(1).map(hash).collect();
    let checkpoint = checkpoint_of(note).expect("note");
    assert_eq!((checkpoint.size, checkpoint.root), (13, root(13)));
    assert!(verify_consistency(5, 13, &root(5), &root(13), &proof));
}

#[test]
fn answers_are_named_and_two_conflicts_stay_two() {
    let mut seen = HashSet::new();
    for (id, scenario, _) in scenarios() {
        let Some(script) = scenario["witness_script"].as_object() else {
            continue;
        };
        for answers in script.values().filter_map(Value::as_array) {
            for answer in answers {
                let (Some(status), Some(body)) =
                    (answer["status"].as_u64(), answer["body"].as_str())
                else {
                    continue;
                };
                let status = u16::try_from(status).expect("status");
                let parsed = parse_answer(status, body.as_bytes());
                match (id.as_str(), status, &parsed) {
                    ("response_noncanonical_base64", 200, Err(WitnessError::Line))
                    | ("response_oversize", 200, _)
                    | (_, 200, Ok(Answer::Cosigned(_)))
                    | (_, 409, Ok(Answer::Conflict { .. }))
                    | (_, 422, Ok(Answer::Unprocessable))
                    | (_, 403, Ok(Answer::Forbidden))
                    | (_, 404, Ok(Answer::UnknownOrigin))
                    | (_, 429, Ok(Answer::RateLimited))
                    | (_, 400, Ok(Answer::Refused(400)))
                    | (_, 300..=399, Ok(Answer::Redirect(_)))
                    | (_, 500..=599, Ok(Answer::Unavailable(_))) => {
                        seen.insert(status);
                    }
                    other => panic!("{id}: {other:?}"),
                }
            }
        }
    }
    for status in [200, 409, 422, 403, 404, 429, 400] {
        assert!(seen.contains(&status), "no scripted {status} in the set");
    }
    assert_eq!(
        parse_answer(409, b"5\n"),
        Ok(Answer::Conflict { claimed_size: 5 })
    );
}

#[test]
fn the_response_cap_is_exact() {
    let read_case = |name: &str| read(&format!("inputs/cases/response_oversize/{name}"));
    assert!(matches!(
        parse_answer(200, &read_case("response-65536.txt")),
        Ok(Answer::Cosigned(_))
    ));
    assert_eq!(
        parse_answer(200, &read_case("response-65537.txt")),
        Err(WitnessError::ResponseTooLarge(65537))
    );
}

#[test]
fn hostile_bytes_are_refused_by_name() {
    let note = "maos/tlog/v1/00112233445566778899aabbccddeeff\n100\n\
                C5Jf3d1Wx7ru1+Un/I7145kwTpQITIZ7+KFFbzIWbHU=\n\n";
    assert_eq!(
        request_body(1, &vec![[0; 32]; MAX_PROOF_LINES + 1], note),
        Err(WitnessError::ProofTooLong(64))
    );
    assert!(request_body(1, &vec![[0; 32]; MAX_PROOF_LINES], note).is_ok());
    assert_eq!(
        request_body(0, &[[0; 32]], note),
        Err(WitnessError::OldSize)
    );
    assert_eq!(request_body(101, &[], note), Err(WitnessError::OldSize));
    for size in ["007", "", "-1", "1 ", "18446744073709551616"] {
        assert_eq!(parse_size(size), Err(WitnessError::Size), "{size:?}");
    }
    assert_eq!(
        parse_answer(409, b"007\n"),
        Err(WitnessError::Size),
        "a leading zero"
    );
    assert_eq!(parse_answer(409, b"5"), Err(WitnessError::Response));
    assert_eq!(parse_answer(200, b""), Err(WitnessError::Response));
    assert_eq!(
        SignatureLine::parse("\u{2014} a+b AAAAAAAA"),
        Err(WitnessError::Name)
    );
    // Padding missing, and non-zero trailing bits.
    for encoded in ["AAAAAAA", "AAAAAAB="] {
        assert_eq!(
            SignatureLine::parse(&format!("\u{2014} w {encoded}")),
            Err(WitnessError::Line),
            "{encoded}"
        );
    }
}
