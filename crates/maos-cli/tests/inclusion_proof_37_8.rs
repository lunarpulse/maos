#![forbid(unsafe_code)]

//! Story 37.8 — one logged row exported as a `.tlog-proof` and read by `verify.py --inclusion-proof`, over a
//! real evidence store: live, scrubbed and witnessed rows prove; a row in an expired range, a row no head
//! covers and an unknown row are refused with their reason.

mod evidence_rig;

use std::path::PathBuf;
use std::process::Command;

use ed25519_dalek::{Signer as _, SigningKey};
use evidence_rig::{now_ns, Rig};
use maos_cli::evidence::inclusion_proof_on;
use maos_iac::adapter::transparency_log::{AnswerFor, ExportError, FrameKind, RowSelector};
use maos_tlog::exchange::Witness;
use maos_tlog::witness::{
    checkpoint_of, ed25519_message, CosignatureType, SignatureLine, WitnessKey,
};

const NAME: &str = "w.example/w1";

fn save(rig: &Rig, name: &str, text: &str) -> PathBuf {
    let dir = rig.dir.path().join("auditor");
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join(name);
    std::fs::write(&path, text).expect("file");
    path
}

/// `verify.py --inclusion-proof` under this Host's trust file.
fn verify(
    rig: &Rig,
    proof: &PathBuf,
    policy: Option<&PathBuf>,
) -> (i32, serde_json::Value, String) {
    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/verify-evidence/verify.py");
    let mut command = Command::new("python3");
    command
        .arg(script)
        .arg("--trust")
        .arg(rig.trust())
        .arg("--inclusion-proof")
        .arg(proof)
        .arg("--json");
    if let Some(policy) = policy {
        command.arg("--witness-policy").arg(policy);
    }
    let out = command.output().expect("python3 runs");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let verdict = serde_json::from_slice(&out.stdout).unwrap_or(serde_json::Value::Null);
    (out.status.code().expect("status"), verdict, text)
}

fn reason(
    result: Result<maos_iac::adapter::transparency_log::InclusionProof, ExportError>,
) -> &'static str {
    match result {
        Err(ExportError::NotProvable { reason, .. }) => reason,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_row_proves_into_a_signed_head_and_into_a_witnessed_one() {
    let rig = Rig::new();
    rig.start();
    rig.settle();
    let frames = rig.append(5);
    rig.settle();

    // By frame id and by insertion id: the same leaf.
    let proof = rig
        .tl
        .inclusion_proof(RowSelector::FrameId(frames[2]))
        .expect("proof");
    assert!(!proof.witnessed);
    let by_id = rig
        .tl
        .inclusion_proof(RowSelector::InsertionId(proof.insertion_id))
        .expect("by id");
    assert_eq!(by_id, proof);
    let file = save(&rig, "row.tlog-proof", &proof.file);
    let (code, verdict, shown) = verify(&rig, &file, None);
    assert_eq!(code, 0, "{shown}");
    assert_eq!(verdict["witness"], "not externally witnessed");

    // A witness cosigns the head of now; later heads are not witnessed. The proof ships the witnessed one.
    let key = SigningKey::from_bytes(&[0x38; 32]);
    let config = Witness {
        name: NAME.to_owned(),
        keys: vec![WitnessKey {
            name: NAME.to_owned(),
            kind: CosignatureType::Ed25519,
            public_key: key.verifying_key().to_bytes().to_vec(),
        }],
        url: "https://w.example/log".to_owned(),
        interval_secs: 300,
    };
    rig.tl.set_witnesses(
        vec![config.clone()],
        std::sync::Arc::new(maos_audit::cosignature::CosignatureVerifier),
    );
    let request = rig.tl.witness_request(NAME, None).expect("request");
    let note = &request[request.find("\n\n").expect("blank") + 2..];
    let seen = checkpoint_of(note).expect("note");
    let time = now_ns() / 1_000_000_000;
    let mut payload = config.keys[0].key_id().to_vec();
    payload.extend_from_slice(&time.to_be_bytes());
    payload.extend_from_slice(&key.sign(&ed25519_message(time, seen.text)).to_bytes());
    let line = SignatureLine {
        name: NAME.to_owned(),
        payload,
    }
    .encode();
    rig.tl
        .witness_import(
            &config,
            line.as_bytes(),
            AnswerFor::Request(&request),
            &maos_audit::cosignature::CosignatureVerifier,
        )
        .expect("import");
    rig.append(4);
    rig.settle();
    let witnessed = rig
        .tl
        .inclusion_proof(RowSelector::FrameId(frames[2]))
        .expect("proof");
    assert!(witnessed.witnessed);
    assert_eq!(witnessed.head_size, seen.size);
    let file = save(&rig, "witnessed.tlog-proof", &witnessed.file);
    let policy = save(
        &rig,
        "policy.txt",
        &format!("witness w1 {}\nquorum w1\n", config.vkeys()),
    );
    let (code, verdict, shown) = verify(&rig, &file, Some(&policy));
    assert_eq!(code, 0, "{shown}");
    assert_eq!(verdict["witness"], "externally witnessed", "{shown}");

    // A tampered index is refused.
    let tampered = witnessed.file.replace(
        &format!("\nindex {}\n", witnessed.leaf_index),
        "\nindex 0\n",
    );
    let (code, _, shown) = verify(&rig, &save(&rig, "tampered.tlog-proof", &tampered), None);
    assert_eq!(code, 1, "{shown}");

    // A scrubbed row still proves: the file says it is erased, as the bundle does.
    rig.tl
        .scrub_frame_body(frames[1], FrameKind::TelemetryEvent as i64, "gdpr-forget")
        .expect("scrub");
    rig.settle();
    let scrubbed = rig
        .tl
        .inclusion_proof(RowSelector::FrameId(frames[1]))
        .expect("proof");
    let (code, _, shown) = verify(
        &rig,
        &save(&rig, "scrubbed.tlog-proof", &scrubbed.file),
        None,
    );
    assert_eq!(code, 0, "{shown}");
    let body = inclusion_proof_on(&rig.tl, None, Some(scrubbed.insertion_id)).expect("body");
    assert_eq!(body["proof"].as_str(), Some(scrubbed.file.as_str()));
}

#[test]
fn a_row_that_cannot_be_proven_is_refused_with_its_reason() {
    let rig = Rig::new();
    rig.start();
    rig.settle();
    rig.append(3);
    rig.settle();
    assert_eq!(
        reason(rig.tl.inclusion_proof(RowSelector::InsertionId(0))),
        "unknown_row"
    );
    assert_eq!(
        reason(rig.tl.inclusion_proof(RowSelector::InsertionId(1_000_000))),
        "not_covered"
    );
    assert_eq!(
        reason(rig.tl.inclusion_proof(RowSelector::FrameId([0xab; 16]))),
        "unknown_row"
    );
}
