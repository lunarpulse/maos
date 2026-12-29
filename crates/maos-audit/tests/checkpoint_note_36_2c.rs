#![forbid(unsafe_code)]

//! Story 36.2-C (E36-REQ-08, -70) — the checkpoint note text and the head policy, against the
//! notes and trust files of the golden fixture `evidence-core-v1`.

use std::path::{Path, PathBuf};

use maos_audit::evidence_key::EvidenceKey;
use maos_audit::note::{HeadError, Note, NoteError};
use maos_audit::signature::DEFAULT_ACCEPT;
use maos_audit::trust_file::TrustFile;
use sha2::{Digest, Sha256};

const ORIGIN: &str = "maos/tlog/v1/00112233445566778899aabbccddeeff";

fn fixture(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../maos-eval/fixtures/evidence-core-v1")
        .join(relative)
}

fn note_of(case: &str) -> Vec<u8> {
    let path = fixture(&format!("inputs/cases/{case}/bundle/checkpoint.note"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn trust(name: &str) -> TrustFile {
    TrustFile::load(&fixture(&format!("inputs/trust/{name}.json")))
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn head(case: &str, trust_name: &str) -> Result<usize, HeadError> {
    let trust = trust(trust_name);
    Note::parse(&note_of(case))
        .unwrap_or_else(|e| panic!("{case}: {e}"))
        .count_valid(
            &trust.keys,
            &trust.accept_algorithms,
            trust.required_signatures,
        )
}

fn audit_seed() -> [u8; 32] {
    Sha256::digest(b"maos-golden-evidence-core-v1/seed/audit-base").into()
}

// ── the fixture's heads, each with the class the contract gives ─────────────

#[test]
fn the_fixture_heads_get_the_class_the_head_policy_gives() {
    // (case, trust file, expected outcome)
    let cases: [(&str, &str, Result<usize, HeadError>); 11] = [
        ("retained_expired_retained", "standard", Ok(1)),
        // A line of a signer the trust file does not know is ignored.
        ("note_unknown_signer_line_ignored", "standard", Ok(1)),
        // A key counts once however many lines carry it.
        (
            "note_duplicate_signature_line",
            "threshold-two",
            Err(HeadError::PolicyThreshold),
        ),
        ("threshold_two_with_two_keys", "threshold-two", Ok(2)),
        (
            "threshold_two_with_one_key",
            "threshold-two",
            Err(HeadError::PolicyThreshold),
        ),
        ("wrong_key", "standard", Err(HeadError::Signature)),
        (
            "failed_head_reports_no_row_class",
            "standard",
            Err(HeadError::Signature),
        ),
        (
            "retired_key",
            "head-key-retired",
            Err(HeadError::KeyRetired),
        ),
        (
            "algorithm_not_accepted",
            "accept-none",
            Err(HeadError::PolicyAlgorithm),
        ),
        (
            "head_signed_by_receipt_only_key",
            "head-key-receipt-only",
            Err(HeadError::KeyUnknown),
        ),
        // The trust file's origin differs from the note's; the key names did not change, so the
        // lines still match and the origin comparison (class origin_mismatch) is the caller's.
        ("retained_expired_retained", "origin-other", Ok(1)),
    ];
    for (case, trust_name, expected) in cases {
        assert_eq!(
            head(case, trust_name),
            expected,
            "{case} under {trust_name}"
        );
    }
}

#[test]
fn the_strict_grammar_refuses_each_malformed_fixture_note() {
    for case in [
        "note_size_leading_zero",
        "note_missing_blank_line",
        "note_malformed_signature_line",
    ] {
        let parsed = Note::parse(&note_of(case));
        assert!(
            matches!(parsed, Err(NoteError::Format(_))),
            "{case}: {parsed:?}"
        );
    }
}

// ── the producer reproduces the fixture byte for byte ───────────────────────

#[test]
fn the_producer_writes_the_fixture_note_byte_for_byte() {
    let key = EvidenceKey::for_host(&audit_seed(), None).expect("key");
    let bytes = note_of("retained_expired_retained");
    let note = Note::parse(&bytes).expect("fixture note");
    assert_eq!(note.origin(), ORIGIN);
    assert_eq!(note.size(), 10);
    let again = Note::sign(
        note.origin(),
        note.size(),
        note.root(),
        &[key.signing_key()],
    )
    .expect("sign");
    assert_eq!(
        again, bytes,
        "origin, size, root, blank line and the one id4 || signature line"
    );
    // The signed message is the first three lines with their LF.
    assert_eq!(note.text(), Note::message(ORIGIN, 10, note.root()));
    assert!(bytes.ends_with(b"\n") && !bytes.ends_with(b"\n\n"));
}

#[test]
fn signature_lines_are_written_in_ascending_public_key_order_once_per_key() {
    let host = EvidenceKey::for_host(&audit_seed(), None).expect("key");
    let other = ed25519_dalek::SigningKey::from_bytes(&[0x42; 32]);
    let root = [0x11; 32];
    let forward = Note::sign(ORIGIN, 5, &root, &[host.signing_key(), &other]).expect("note");
    let backward = Note::sign(ORIGIN, 5, &root, &[&other, host.signing_key()]).expect("note");
    assert_eq!(
        forward, backward,
        "the order of the signers does not matter"
    );
    let repeated = Note::sign(
        ORIGIN,
        5,
        &root,
        &[host.signing_key(), &other, host.signing_key()],
    )
    .expect("note");
    assert_eq!(forward, repeated, "one line per key");
    let parsed = Note::parse(&forward).expect("parse");
    assert_eq!(parsed.lines().len(), 2);
    // Ascending order of the public key bytes.
    let mut public = [host.public_key(), other.verifying_key().to_bytes()];
    public.sort_unstable();
    let hint = |key: &[u8; 32]| maos_audit::signature::note_key_hint(ORIGIN, key);
    assert_eq!(parsed.lines()[0].payload[..4], hint(&public[0]));
    assert_eq!(parsed.lines()[1].payload[..4], hint(&public[1]));
    assert!(parsed.lines().iter().all(|line| line.payload.len() == 68));
}

#[test]
fn a_repeated_line_never_raises_the_count_and_an_unknown_line_never_lowers_it() {
    let trust = trust("threshold-two");
    let one_key = String::from_utf8(note_of("threshold_two_with_one_key")).expect("UTF-8");
    let signature_line = one_key.lines().last().expect("signature line").to_owned();
    let tripled = format!("{one_key}{signature_line}\n{signature_line}\n");
    let note = Note::parse(tripled.as_bytes()).expect("a repeated line is well formed");
    assert_eq!(note.lines().len(), 3);
    assert_eq!(
        note.count_valid(&trust.keys, &DEFAULT_ACCEPT, trust.required_signatures),
        Err(HeadError::PolicyThreshold)
    );
    let with_witness = format!(
        "{one_key}\u{2014} witness.example/w1 {}\n",
        "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8gISIjJCUmJygpKissLS4vMDEyMzQ1Njc4OTo7PD0+P0BBQkNERUZHSElKSw=="
    );
    let note = Note::parse(with_witness.as_bytes()).expect("well formed");
    assert_eq!(note.count_valid(&trust.keys, &DEFAULT_ACCEPT, 1), Ok(1));
}

// ── the grammar, line by line ───────────────────────────────────────────────

fn good_note() -> String {
    String::from_utf8(note_of("retained_expired_retained")).expect("UTF-8")
}

#[test]
fn every_breach_of_the_note_grammar_is_a_format_error() {
    let good = good_note();
    let lines: Vec<&str> = good.split('\n').collect();
    let (origin, size, root, blank, signature) = (lines[0], lines[1], lines[2], lines[3], lines[4]);
    assert_eq!(blank, "");
    let breaches: Vec<(&str, String)> = vec![
        ("no final LF", good.trim_end_matches('\n').to_owned()),
        ("extra trailing blank line", format!("{good}\n")),
        ("CR line ends", good.replace('\n', "\r\n")),
        (
            "extension line",
            format!("{origin}\n{size}\n{root}\nextra\n\n{signature}\n"),
        ),
        ("no signature line", format!("{origin}\n{size}\n{root}\n\n")),
        (
            "size with a sign",
            format!("{origin}\n+{size}\n{root}\n\n{signature}\n"),
        ),
        (
            "size with a space",
            format!("{origin}\n{size} \n{root}\n\n{signature}\n"),
        ),
        ("empty size", format!("{origin}\n\n{root}\n\n{signature}\n")),
        (
            "size above 64 bits",
            format!("{origin}\n99999999999999999999999\n{root}\n\n{signature}\n"),
        ),
        (
            "root not 32 bytes",
            format!("{origin}\n{size}\nAAAA\n\n{signature}\n"),
        ),
        (
            "root not canonical base64",
            format!(
                "{origin}\n{size}\n{}\n\n{signature}\n",
                root.replace('=', "")
            ),
        ),
        ("empty origin", format!("\n{size}\n{root}\n\n{signature}\n")),
        (
            "origin with a space",
            format!("maos tlog\n{size}\n{root}\n\n{signature}\n"),
        ),
        (
            "dash is not U+2014",
            format!("{origin}\n{size}\n{root}\n\n- {}\n", &signature[4..]),
        ),
        (
            "name holds a plus",
            format!("{origin}\n{size}\n{root}\n\n\u{2014} a+b AAAAAAAA\n"),
        ),
        (
            "signature under 5 bytes",
            format!("{origin}\n{size}\n{root}\n\n\u{2014} {origin} AAAAAA==\n"),
        ),
        (
            "signature not base64",
            format!("{origin}\n{size}\n{root}\n\n\u{2014} {origin} !!!!\n"),
        ),
        (
            "tab inside a signature line",
            format!("{origin}\n{size}\n{root}\n\n\u{2014} {origin}\tAAAAAAAA\n"),
        ),
        (
            "two spaces",
            format!("{origin}\n{size}\n{root}\n\n\u{2014}  {origin} AAAAAAAA\n"),
        ),
    ];
    for (why, text) in breaches {
        let parsed = Note::parse(text.as_bytes());
        assert!(
            matches!(parsed, Err(NoteError::Format(_))),
            "{why}: {parsed:?}"
        );
    }
    assert!(Note::parse(&[0xff, 0xfe, b'\n']).is_err(), "not UTF-8");
    // Size 0 is a number without a leading zero; the grammar does not look at keys.
    let line_of_unknown_length = format!("{origin}\n0\n{root}\n\n\u{2014} who AAAAAAAAAAAA\n");
    let note = Note::parse(line_of_unknown_length.as_bytes())
        .expect("a short line of any signer is well formed");
    assert_eq!(note.size(), 0);
    assert_eq!(note.lines()[0].payload.len(), 9);
}

#[test]
fn a_line_of_a_pinned_key_that_is_not_68_bytes_rejects_the_note() {
    let trust = trust("standard");
    let key = trust
        .keys
        .iter()
        .find(|k| k.uses.contains(&maos_audit::signature::KeyUse::Checkpoint))
        .expect("key");
    // id4 of the pinned key followed by only 3 signature bytes.
    let mut payload = key.id4.to_vec();
    payload.extend_from_slice(&[1, 2, 3]);
    let text = format!(
        "{ORIGIN}\n1\n{}\n\n\u{2014} {ORIGIN} {}\n",
        base64(&[0u8; 32]),
        base64(&payload)
    );
    let note = Note::parse(text.as_bytes()).expect("well formed");
    assert_eq!(
        note.count_valid(&trust.keys, &DEFAULT_ACCEPT, 1),
        Err(HeadError::Signature)
    );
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

#[test]
fn a_producer_refuses_a_bad_origin_and_an_empty_signer_list() {
    let key = EvidenceKey::for_host(&audit_seed(), None).expect("key");
    assert!(matches!(
        Note::sign("maos/tlog/v1/xyz", 1, &[0; 32], &[key.signing_key()]),
        Err(NoteError::Origin(_))
    ));
    assert!(matches!(
        Note::sign(ORIGIN, 1, &[0; 32], &[]),
        Err(NoteError::Signing(_))
    ));
}

#[test]
fn the_head_policy_applies_the_required_count_and_the_accepted_algorithms() {
    let trust = trust("threshold-two");
    let note = Note::parse(&note_of("threshold_two_with_two_keys")).expect("note");
    assert_eq!(note.count_valid(&trust.keys, &DEFAULT_ACCEPT, 2), Ok(2));
    assert_eq!(
        note.count_valid(&trust.keys, &DEFAULT_ACCEPT, 3),
        Err(HeadError::PolicyThreshold)
    );
    assert_eq!(
        note.count_valid(&trust.keys, &[], 1),
        Err(HeadError::PolicyAlgorithm)
    );
    // The same lines, seen through the shared list type: one entry per matched line.
    assert_eq!(note.signature_list(&trust.keys).entries().len(), 2);
}

/// A note with another origin line is well formed (the grammar does not look at keys or
/// origins); the verdict is `origin_mismatch`, never `format`.
#[test]
fn a_foreign_origin_is_an_origin_mismatch_not_a_format_error() {
    use maos_audit::note::{verify_head, HeadVerifyError};
    let good = good_note();
    let renamed = good.replacen(ORIGIN, "example.com/log", 1);
    assert!(Note::parse(renamed.as_bytes()).is_ok());
    let trust = trust("standard");
    assert_eq!(
        verify_head(renamed.as_bytes(), &trust, &SignaturePolicy::default()),
        Err(HeadVerifyError::OriginMismatch)
    );
}

/// An unknown signer line whose name holds a control character (not white space) is still
/// ignored, as the contract's grammar says: no space and no plus sign is all it asks.
#[test]
fn a_control_character_in_a_signature_line_name_is_not_a_format_error() {
    let good = good_note();
    let with_line = format!("{good}\u{2014} wit\u{1}ness AAECAwQFBgc=\n");
    let note = Note::parse(with_line.as_bytes()).expect("well formed");
    let trust = trust("standard");
    assert_eq!(note.count_valid(&trust.keys, &DEFAULT_ACCEPT, 1), Ok(1));
}

use maos_audit::signature::SignaturePolicy;

fn policy(required: u8) -> SignaturePolicy {
    SignaturePolicy {
        accept_algorithms: vec![maos_audit::signature::Algorithm::Ed25519],
        required_signatures: required,
        required_algorithms: Vec::new(),
    }
}

/// The one head-verification entry point: origin first, then the policy's accepted algorithms
/// and required count, and a result a caller can use.
#[test]
fn verify_head_checks_the_origin_before_the_signatures_and_then_applies_the_policy() {
    use maos_audit::note::{verify_head, HeadVerifyError};
    let trust = trust("threshold-two");
    let two = note_of("threshold_two_with_two_keys");
    let one = note_of("threshold_two_with_one_key");
    let head = verify_head(&two, &trust, &policy(2)).expect("two valid keys");
    assert_eq!(head.signers.len(), 2);
    assert_eq!(head.origin, ORIGIN);
    assert_eq!(head.size, Note::parse(&two).expect("note").size());
    assert_eq!(&head.root, Note::parse(&two).expect("note").root());
    assert!(head.signers[0] < head.signers[1], "ascending");
    assert_eq!(
        verify_head(&one, &trust, &policy(2)),
        Err(HeadVerifyError::Head(HeadError::PolicyThreshold))
    );
    assert_eq!(
        verify_head(&one, &trust, &policy(1)).map(|h| h.signers.len()),
        Ok(1)
    );
    // Another origin is refused first, even though the signatures would be valid.
    let other = self::trust("origin-other");
    assert_eq!(
        verify_head(&two, &other, &policy(1)),
        Err(HeadVerifyError::OriginMismatch)
    );
    assert!(matches!(
        verify_head(b"junk", &trust, &policy(1)),
        Err(HeadVerifyError::Note(_))
    ));
}

/// A pin of a type this build cannot verify still makes its line a candidate: the head fails
/// `policy_algorithm`, not `policy_threshold` or `key_unknown`.
#[test]
fn a_pinned_key_of_an_unsupported_type_notes_policy_algorithm() {
    use maos_audit::note::{verify_head, HeadVerifyError};
    let key_bytes = [0x5a_u8; 40];
    let mut material = vec![0x04];
    material.extend_from_slice(&key_bytes);
    let mut hasher = Sha256::new();
    hasher.update(ORIGIN.as_bytes());
    hasher.update([0x0A, 0x04]);
    hasher.update(key_bytes);
    let hint = hasher.finalize()[..4].to_vec();
    let vkey = format!("{ORIGIN}+{}+{}", hex::encode(&hint), base64(&material));

    // The unsupported key's line, appended to the standard note.
    let mut payload = hint.clone();
    payload.extend_from_slice(&[0x11; 64]);
    let extra = format!("\u{2014} {ORIGIN} {}\n", base64(&payload));
    let two_lines = format!("{}{extra}", good_note());

    let standard: serde_json::Value = serde_json::from_slice(
        &std::fs::read(fixture("inputs/trust/standard.json")).expect("read"),
    )
    .expect("JSON");
    // Evidence key + the unsupported key, two signatures required.
    let mut both = standard.clone();
    both["keys"]
        .as_array_mut()
        .expect("keys")
        .push(serde_json::json!({"vkey": vkey, "use": ["checkpoint"]}));
    both["required_signatures"] = serde_json::json!(2);
    let both = TrustFile::parse(&serde_json::to_vec(&both).expect("JSON")).expect("loads");
    assert_eq!(
        verify_head(two_lines.as_bytes(), &both, &policy(2)),
        Err(HeadVerifyError::Head(HeadError::PolicyAlgorithm))
    );

    // Only the unsupported key pinned for checkpoints.
    let mut only = standard;
    only["keys"] = serde_json::json!([{"vkey": vkey, "use": ["checkpoint"]}]);
    let only = TrustFile::parse(&serde_json::to_vec(&only).expect("JSON")).expect("loads");
    assert_eq!(
        verify_head(two_lines.as_bytes(), &only, &policy(1)),
        Err(HeadVerifyError::Head(HeadError::PolicyAlgorithm))
    );
}
