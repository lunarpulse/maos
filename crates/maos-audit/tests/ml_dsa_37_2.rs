//! Story 37.2 — ML-DSA-44 verification: NIST ACVP, torchwood's lines, and the algorithm cases of the frozen
//! set `evidence-anchor-v1`.
//!
//! **Plants:** in `note::verify_head` drop the required-algorithm check → `the_frozen_heads_…` (the Ed25519-only
//! head passes); in `signature::verify_message` give a manifest the empty context → `the_frozen_manifests_…`;
//! in `segment::verify_manifest_pinned` skip the `required` loop → `the_frozen_manifests_…` (the stripped one).

use std::path::PathBuf;

use maos_audit::cosignature::CosignatureVerifier;
use maos_audit::note::{verify_head, HeadError, HeadVerifyError};
use maos_audit::segment::{parse_manifest, verify_manifest_pinned};
use maos_audit::signature::{
    verify_ml_dsa_44, Algorithm, KeyUse, PinnedKey, Purpose, SignatureEntry, SignatureError,
    SignatureList, SignaturePolicy, DEFAULT_ACCEPT, MANIFEST_CONTEXT,
};
use maos_audit::trust_file::TrustFile;
use maos_tlog::witness::{
    checkpoint_of, verify_cosignature, CosignatureType, SignatureLine, WitnessKey,
};
use serde_json::Value;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../maos-eval/fixtures/evidence-anchor-v1")
}

fn read(path: &str) -> Vec<u8> {
    std::fs::read(fixture().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn json(path: &str) -> Value {
    serde_json::from_slice(&read(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("no {key} in {value}"))
}

fn bytes(value: &Value, key: &str) -> Vec<u8> {
    hex::decode(text(value, key)).expect("hex")
}

#[test]
fn every_acvp_sigver_test_judges_as_nist_says() {
    let set = json("inputs/crypto/acvp-ml-dsa-44-sigver.json");
    let (mut passed, mut failed) = (0, 0);
    for group in set["testGroups"].as_array().expect("groups") {
        for t in group["tests"].as_array().expect("tests") {
            let valid = verify_ml_dsa_44(
                &bytes(t, "pk"),
                &bytes(t, "message"),
                &bytes(t, "context"),
                &bytes(t, "signature"),
            );
            assert_eq!(
                valid,
                t["testPassed"].as_bool().unwrap(),
                "tcId {}",
                t["tcId"]
            );
            if valid {
                passed += 1;
                // The same signature under another context is no signature.
                let mut context = bytes(t, "context");
                context.push(0);
                context.truncate(255);
                if context != bytes(t, "context") {
                    assert!(!verify_ml_dsa_44(
                        &bytes(t, "pk"),
                        &bytes(t, "message"),
                        &context,
                        &bytes(t, "signature")
                    ));
                }
            } else {
                failed += 1;
            }
        }
    }
    assert!(passed >= 3 && failed >= 3, "{passed} valid, {failed} not");
}

#[test]
fn torchwoods_cosignature_lines_verify_and_the_planted_ones_do_not() {
    use base64::Engine as _;
    for case in [
        "ed25519_cosignature_vectors",
        "ml_dsa_44_torchwood_captured_lines",
    ] {
        let inputs = json(&format!("inputs/cases/{case}/vectors.json"));
        let expected = json(&format!("expected/{case}.json"));
        for (input, want) in inputs["vectors"]
            .as_array()
            .unwrap()
            .iter()
            .zip(expected["vectors"].as_array().unwrap())
        {
            let vkey = text(input, "vkey");
            let mut parts = vkey.splitn(3, '+');
            let name = parts.next().unwrap();
            let raw = base64::engine::general_purpose::STANDARD
                .decode(parts.nth(1).unwrap())
                .expect("key base64");
            let key = WitnessKey {
                name: name.to_owned(),
                kind: if raw[0] == 4 {
                    CosignatureType::Ed25519
                } else {
                    CosignatureType::MlDsa44
                },
                public_key: raw[1..].to_vec(),
            };
            let line = SignatureLine::parse(text(input, "line").trim_end_matches('\n')).unwrap();
            let mut note = text(input, "note").to_owned();
            if !note.contains("\n\n") {
                note.push('\n');
            }
            let valid = key.claims(&line)
                && matches!(
                    verify_cosignature(
                        &CosignatureVerifier,
                        &key,
                        &line,
                        &checkpoint_of(&note).unwrap()
                    ),
                    Ok(Some(_))
                );
            assert_eq!(
                valid,
                text(want, "verdict") == "valid",
                "{case}/{}",
                text(input, "name")
            );
        }
    }
}

/// Every algorithm case that has a bundle: its id, expected document, trust file and bundle directory.
fn algorithm_cases() -> Vec<(String, Value, TrustFile, String)> {
    let manifest = json("manifest.json");
    manifest["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|case| text(case, "group") == "algorithms")
        .map(|case| {
            let trust = case["args"][1].as_str().expect("trust");
            let bundle = case["inputs"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .find(|path| path.ends_with("/bundle"))
                .expect("bundle");
            (
                text(case, "id").to_owned(),
                json(text(case, "expected")),
                TrustFile::parse(&read(trust)).unwrap_or_else(|e| panic!("{trust}: {e}")),
                bundle.to_owned(),
            )
        })
        .collect()
}

fn policy_of(trust: &TrustFile) -> SignaturePolicy {
    SignaturePolicy {
        accept_algorithms: trust.accept_algorithms.clone(),
        required_signatures: u8::try_from(trust.required_signatures).unwrap(),
        required_algorithms: Vec::new(),
    }
}

#[test]
fn the_frozen_heads_pass_or_fail_as_their_cases_say() {
    let mut judged = Vec::new();
    for (id, expected, trust, bundle) in algorithm_cases() {
        let classes: Vec<&str> = expected["classes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let note = read(&format!("{bundle}/checkpoint.note"));
        let got = verify_head(&note, &trust, &policy_of(&trust));
        let head_error = match &got {
            Ok(_) => None,
            Err(HeadVerifyError::Head(error)) => Some(*error),
            Err(other) => panic!("{id}: {other}"),
        };
        // `format` (a wrong-length line of a pinned key) is one unverifiable line to this reader.
        let want = if classes.contains(&"signature") || classes.contains(&"format") {
            Some(HeadError::Signature)
        } else if classes.contains(&"policy_downgrade") {
            Some(HeadError::PolicyDowngrade)
        } else {
            None
        };
        assert_eq!(head_error, want, "{id}: {classes:?}");
        judged.push(id);
    }
    assert!(judged.len() >= 12, "{judged:?}");
}

#[test]
fn a_policy_that_requires_ml_dsa_refuses_an_ed25519_only_head() {
    let trust = TrustFile::parse(&read("inputs/trust/standard.json")).unwrap();
    let note = read("inputs/cases/trust_v1_loads_unchanged/bundle/checkpoint.note");
    let mut policy = policy_of(&trust);
    assert!(verify_head(&note, &trust, &policy).is_ok());
    policy.required_algorithms = vec![Algorithm::MlDsa44];
    assert!(matches!(
        verify_head(&note, &trust, &policy),
        Err(HeadVerifyError::Head(HeadError::PolicyDowngrade))
    ));
}

#[test]
fn the_frozen_manifests_verify_under_their_trust_files() {
    let mut seen = 0;
    for (id, expected, trust, bundle) in algorithm_cases() {
        let path = format!("{bundle}/manifests/0000000001.manifest.json");
        if !fixture().join(&path).is_file() {
            continue;
        }
        let manifest = parse_manifest(&read(&path)).unwrap_or_else(|e| panic!("{id}: {e}"));
        let verdict = verify_manifest_pinned(
            &manifest,
            &trust.keys,
            &trust.accept_algorithms,
            &trust.required_algorithms,
        );
        assert_eq!(verdict.is_ok(), expected["exit"] == 0, "{id}: {verdict:?}");
        seen += 1;
    }
    assert_eq!(seen, 3, "the three manifest cases");
}

#[test]
fn a_v1_file_keeps_an_ml_dsa_key_unverifiable_and_knows_no_new_field() {
    let v2 = json("inputs/trust/anchor-v2-both.json");
    let mut as_v1 = v2.clone();
    as_v1["schema"] = "maos.verifier-trust.v1".into();
    // With the v2 field still there the file is refused; without it, ML-DSA stays unknown to v1.
    assert!(TrustFile::parse(&serde_json::to_vec(&as_v1).unwrap()).is_err());
    as_v1.as_object_mut().unwrap().remove("required_algorithms");
    as_v1["accept_algorithms"] = serde_json::json!(["Ed25519"]);
    let loaded = TrustFile::parse(&serde_json::to_vec(&as_v1).unwrap()).unwrap();
    assert!(loaded
        .keys
        .iter()
        .all(|key| key.algorithm == Algorithm::Ed25519));
    assert!(
        !loaded.unimplemented.is_empty(),
        "the 0x06 keys load and count nothing"
    );
    let loaded = TrustFile::parse(&serde_json::to_vec(&v2).unwrap()).unwrap();
    assert!(loaded
        .keys
        .iter()
        .any(|key| key.algorithm == Algorithm::MlDsa44));
    assert_eq!(
        TrustFile::parse(&loaded.render().unwrap()).unwrap(),
        loaded,
        "a v2 file renders back"
    );
}

#[test]
fn an_entry_must_have_its_keys_algorithm_and_length() {
    let trust = TrustFile::parse(&read("inputs/trust/anchor-v2-both-manifest.json")).unwrap();
    let key: &PinnedKey = trust
        .keys
        .iter()
        .find(|key| key.algorithm == Algorithm::MlDsa44 && key.uses.contains(&KeyUse::Manifest))
        .expect("an ML-DSA manifest key");
    let entry = |algorithm: &str, signature: String| {
        SignatureList(vec![SignatureEntry {
            algorithm: algorithm.to_owned(),
            key_id: key.key_id.clone(),
            signature,
        }])
    };
    let check = |list: SignatureList| {
        list.verify_one(
            &Purpose::Manifest,
            &[0u8; 32],
            std::slice::from_ref(key),
            &[Algorithm::Ed25519, Algorithm::MlDsa44],
            None,
        )
    };
    assert!(matches!(
        check(entry("ML-DSA-44", "0".repeat(128))),
        Err(SignatureError::Format(_))
    ));
    assert!(matches!(
        check(entry("Ed25519", "0".repeat(4840))),
        Err(SignatureError::AlgorithmNotAccepted(_))
    ));
    assert!(matches!(
        check(entry("ML-DSA-44", "0".repeat(4840))),
        Err(SignatureError::BadSignature)
    ));
    // Not accepted by default.
    assert!(matches!(
        entry("ML-DSA-44", "0".repeat(4840)).verify_one(
            &Purpose::Manifest,
            &[0u8; 32],
            std::slice::from_ref(key),
            &DEFAULT_ACCEPT,
            None
        ),
        Err(SignatureError::AlgorithmNotAccepted(_))
    ));
    assert_eq!(MANIFEST_CONTEXT, b"maos.audit-signature.v2");
}
