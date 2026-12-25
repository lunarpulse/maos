//! The notes this crate writes, read by the strict grammar of story 36.2-C.

use maos_audit::evidence_key::EvidenceKey;
use maos_audit::note::Note;
use maos_audit::signature::{Algorithm, Purpose as AuditPurpose};
use maos_tlog::{assemble_note, note_text, origin_of, KeySignature, NoteError};

const LOG_ID: [u8; 16] = [0x5a; 16];

fn sign(key: &EvidenceKey, origin: &str, text: &str) -> KeySignature {
    let list = key
        .sign(&AuditPurpose::Note { origin }, text.as_bytes())
        .expect("sign");
    KeySignature {
        public_key: key.public_key(),
        signature: hex::decode(&list.entries()[0].signature)
            .expect("hex")
            .try_into()
            .expect("64 bytes"),
    }
}

#[test]
fn the_origin_is_the_log_id_in_lowercase_hex() {
    assert_eq!(
        origin_of(&LOG_ID),
        format!("maos/tlog/v1/{}", "5a".repeat(16))
    );
}

#[test]
fn a_note_is_what_the_verifier_note_producer_writes_and_the_strict_reader_accepts_it() {
    let (a, b) = (
        EvidenceKey::derive(&[1; 32]).expect("key"),
        EvidenceKey::derive(&[2; 32]).expect("key"),
    );
    let origin = origin_of(&LOG_ID);
    let root = [0xcd; 32];
    let text = note_text(&origin, 7, &root);
    // Given in descending order of public key, written in ascending order.
    let mut sigs = vec![sign(&a, &origin, &text), sign(&b, &origin, &text)];
    sigs.sort_by_key(|s| std::cmp::Reverse(s.public_key));
    let ours = assemble_note(&origin, 7, &root, &sigs).expect("note");

    let theirs = Note::sign(&origin, 7, &root, &[a.signing_key(), b.signing_key()]).expect("note");
    assert_eq!(ours.as_bytes(), &theirs[..]);

    let parsed = Note::parse(ours.as_bytes()).expect("strict grammar");
    assert_eq!(
        (parsed.size(), parsed.origin(), parsed.root()),
        (7, origin.as_str(), &root)
    );
    assert_eq!(parsed.text(), text.as_bytes());
    // Lines are matched by name and hint: ours carry the origin as the name, so pin under it.
    let pinned: Vec<_> = [&a, &b]
        .iter()
        .map(|k| k.pinned(&origin).expect("pin"))
        .collect();
    assert_eq!(
        parsed
            .count_valid(&pinned, &[Algorithm::Ed25519], 2)
            .expect("both count"),
        2
    );
}

#[test]
fn a_note_needs_a_signature_one_line_per_key_and_a_well_formed_origin() {
    let key = EvidenceKey::derive(&[3; 32]).expect("key");
    let origin = origin_of(&LOG_ID);
    let sig = sign(&key, &origin, &note_text(&origin, 1, &[0; 32]));
    assert_eq!(
        assemble_note(&origin, 1, &[0; 32], &[]),
        Err(NoteError::NoSignature)
    );
    assert_eq!(
        assemble_note(&origin, 1, &[0; 32], &[sig, sig]),
        Err(NoteError::DuplicateKey)
    );
    let other_version = format!("maos/tlog/v2/{}", "0".repeat(32));
    for bad in ["maos/tlog/v1/ABC", "maos/tlog/v1/", other_version.as_str()] {
        assert!(matches!(
            assemble_note(bad, 1, &[0; 32], &[sig]),
            Err(NoteError::Origin(_))
        ));
    }
}
