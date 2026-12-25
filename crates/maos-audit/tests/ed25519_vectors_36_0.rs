//! Story 36.0 (E36-REQ-115, E36-REQ-116) — the shared Ed25519 vector file.
//!
//! `ed25519-vectors.json` is the ONE vector file also consumed by the stdlib-only Python
//! verifier. This test applies the Rust verifier rule to every vector and asserts the
//! recorded verdict:
//!
//! 1. the public key is 32 bytes and the signature 64 bytes;
//! 2. the public key encoding is canonical (`y < p`, a valid point, no sign bit when
//!    `x = 0`) — `ed25519-dalek` alone does NOT enforce this;
//! 3. `VerifyingKey::from_bytes`, then `verify_strict` (rejects `s >= L`, non-canonical or
//!    invalid `R`, small-order `A` or `R`, and uses the cofactorless equation).

use std::path::PathBuf;

use ed25519_dalek::{Signature, VerifyingKey};
use serde_json::Value;

/// Every category the file must cover; the category is the id prefix before `/`.
const REQUIRED_CATEGORIES: &[&str] = &[
    "rfc8032",
    "non-canonical-r",
    "non-canonical-a",
    "s-ge-l",
    "small-order-a",
    "small-order-r",
    "cofactored-only",
    "flip-message",
    "flip-r",
    "flip-s",
    "bad-key-length",
    "bad-signature-length",
];

/// `p = 2^255 - 19`, little-endian.
const P_LE: [u8; 32] = {
    let mut p = [0xff_u8; 32];
    p[0] = 0xed;
    p[31] = 0x7f;
    p
};

fn vector_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../maos-eval/fixtures/evidence-core-v1/inputs/crypto/ed25519-vectors.json")
}

/// `true` iff `y` (the key with the sign bit cleared, little-endian) is `< p`.
fn y_below_p(y_le: &[u8; 32]) -> bool {
    for i in (0..32).rev() {
        if y_le[i] != P_LE[i] {
            return y_le[i] < P_LE[i];
        }
    }
    false
}

/// Canonical-encoding check for a public key: `y < p` and no sign bit when `x = 0`.
/// "Is a valid point" is checked by `VerifyingKey::from_bytes` afterwards.
///
/// Test-local on purpose: story 36.2-C puts the same rule in the Rust trust-file loader;
/// this copy pins the rule against the shared vectors until then.
fn key_encoding_is_canonical(key: &[u8; 32]) -> bool {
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

/// The Rust verifier rule; `Ok(())` means accept, `Err` carries the rejecting step.
fn rust_verify(public_key: &[u8], message: &[u8], signature: &[u8]) -> Result<(), &'static str> {
    let key: &[u8; 32] = public_key.try_into().map_err(|_| "public key length")?;
    let sig: &[u8; 64] = signature.try_into().map_err(|_| "signature length")?;
    if !key_encoding_is_canonical(key) {
        return Err("non-canonical public key");
    }
    let verifying_key = VerifyingKey::from_bytes(key).map_err(|_| "public key not a point")?;
    verifying_key
        .verify_strict(message, &Signature::from_bytes(sig))
        .map_err(|_| "verify_strict")
}

fn lower_hex(vector: &Value, field: &str) -> Vec<u8> {
    let id = vector["id"].as_str().unwrap_or("<no id>");
    let text = vector[field]
        .as_str()
        .unwrap_or_else(|| panic!("vector {id}: field {field} is not a string"));
    assert!(
        text.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "vector {id}: field {field} is not lowercase hex"
    );
    hex::decode(text).unwrap_or_else(|e| panic!("vector {id}: field {field}: {e}"))
}

#[test]
fn ed25519_vectors_match_rust_verifier() {
    let path = vector_path();
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    let file: Value = serde_json::from_str(&text).expect("vector file is JSON");
    let vectors = file["vectors"].as_array().expect("`vectors` is an array");

    let mut categories = std::collections::BTreeSet::new();
    let (mut accepts, mut rejects) = (0_usize, 0_usize);
    let mut ids = std::collections::BTreeSet::new();
    let mut failures = Vec::new();

    for vector in vectors {
        let id = vector["id"].as_str().expect("vector id is a string");
        assert!(ids.insert(id), "duplicate vector id {id}");
        for field in ["source", "reason"] {
            assert!(
                vector[field].as_str().is_some_and(|s| !s.is_empty()),
                "vector {id}: empty {field}"
            );
        }
        categories.insert(id.split('/').next().unwrap_or(id).to_owned());

        let public_key = lower_hex(vector, "public_key");
        let message = lower_hex(vector, "message");
        let signature = lower_hex(vector, "signature");
        let expected = vector["expected"].as_str().expect("expected is a string");
        let verdict = rust_verify(&public_key, &message, &signature);
        match (expected, verdict) {
            ("accept", Ok(())) => accepts += 1,
            ("reject", Err(_)) => rejects += 1,
            ("accept", Err(step)) => {
                failures.push(format!("{id}: expected accept, Rust rejected at {step}"));
            }
            ("reject", Ok(())) => failures.push(format!("{id}: expected reject, Rust accepted")),
            (other, _) => failures.push(format!("{id}: unknown expected value {other:?}")),
        }
    }

    assert!(
        failures.is_empty(),
        "Rust verifier disagrees with the shared vectors:\n{}",
        failures.join("\n")
    );
    for required in REQUIRED_CATEGORIES {
        assert!(
            categories.contains(*required),
            "vector file has no `{required}` vector"
        );
    }
    assert!(accepts > 0, "vector file holds no accept vector");
    assert!(rejects > 0, "vector file holds no reject vector");
}
