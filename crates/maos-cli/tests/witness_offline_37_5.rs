#![forbid(unsafe_code)]

//! Story 37.5 — `maosctl audit witness` over a real evidence store: the request is written to a file, a witness
//! answers it elsewhere, and only an answer that verifies is imported. The exchange's refusals are held to the
//! frozen scenarios in `maos-tlog`; this runs the commands an operator types.

mod evidence_rig;

use std::process::{Command, Output};

use ed25519_dalek::{Signer as _, SigningKey};
use evidence_rig::{now_ns, Rig};
use maos_tlog::exchange::Witness;
use maos_tlog::witness::{
    checkpoint_of, ed25519_message, CosignatureType, SignatureLine, WitnessKey,
};

const NAME: &str = "w.example/w1";

fn witness() -> (SigningKey, Witness, String) {
    let key = SigningKey::from_bytes(&[0x37; 32]);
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
    let entry = format!("{NAME} {} {}", config.vkeys(), config.url);
    (key, config, entry)
}

/// The body of a 200: the witness's cosignature over the note of `request`.
fn answer(key: &SigningKey, config: &Witness, request: &str) -> Vec<u8> {
    let note = &request[request.find("\n\n").expect("the blank line") + 2..];
    let time = now_ns() / 1_000_000_000;
    let text = checkpoint_of(note).expect("a note").text;
    let mut payload = config.keys[0].key_id().to_vec();
    payload.extend_from_slice(&time.to_be_bytes());
    payload.extend_from_slice(&key.sign(&ed25519_message(time, text)).to_bytes());
    SignatureLine {
        name: NAME.to_owned(),
        payload,
    }
    .encode()
    .into_bytes()
}

fn maosctl(rig: &Rig, witnesses: Option<&str>, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_maosctl"));
    command
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", rig.dir.path())
        .env("MAOS_AUDIT_DB", &rig.db)
        .args(["audit", "witness"])
        .args(args)
        .current_dir(rig.dir.path());
    if let Some(list) = witnesses {
        command.env("MAOS_AUDIT_WITNESSES", list);
    }
    command.output().expect("maosctl runs")
}

fn text(out: &Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn a_request_is_carried_out_and_only_a_verifying_answer_is_imported() {
    let rig = Rig::new();
    rig.start();
    rig.settle();
    rig.append(5);
    rig.settle();
    let (key, config, entry) = witness();
    let entry = Some(entry.as_str());

    let out = maosctl(
        &rig,
        entry,
        &["export-request", "--witness", NAME, "--out", "request.txt"],
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    assert!(text(&out).contains("https://w.example/log/add-checkpoint"));
    let request = std::fs::read_to_string(rig.dir.path().join("request.txt")).expect("request");
    let (note, _) = rig.head_note(5);
    assert_eq!(request, format!("old 0\n\n{note}"));
    let import = |file: &str| {
        maosctl(
            &rig,
            entry,
            &[
                "import",
                "--witness",
                NAME,
                "--response",
                file,
                "--request",
                "request.txt",
            ],
        )
    };

    // One flipped bit: refused, and the stored note is as it was.
    let good = answer(&key, &config, &request);
    let mut flipped = good.clone();
    let at = flipped.len() - 10;
    flipped[at] = if flipped[at] == b'A' { b'B' } else { b'A' };
    std::fs::write(rig.dir.path().join("flipped.txt"), &flipped).expect("file");
    let out = import("flipped.txt");
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(
        text(&out).contains("witness_import_no_valid_line"),
        "{}",
        text(&out)
    );
    assert_eq!(rig.head_note(5).0, note);

    std::fs::write(rig.dir.path().join("answer.txt"), &good).expect("file");
    let out = import("answer.txt");
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    assert!(text(&out).contains("\"lines_added\":1"), "{}", text(&out));
    assert_eq!(
        rig.head_note(5).0,
        format!("{note}{}", String::from_utf8_lossy(&good))
    );

    let out = maosctl(&rig, entry, &["status"]);
    let status: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(
        status["witness_status"],
        "externally witnessed",
        "{}",
        text(&out)
    );
    assert_eq!(status["witnesses"][0]["cosigned_size"], 5);

    // The next request starts from the size the witness now holds, and the E36 verifier accepts the bundle.
    rig.append(3);
    rig.settle();
    let out = maosctl(&rig, entry, &["export-request", "--witness", NAME]);
    assert!(
        String::from_utf8_lossy(&out.stdout).starts_with("old 5\n"),
        "{}",
        text(&out)
    );
    let (bundle, _) = rig.export_with("bundle", None, None).expect("export");
    let (code, _, shown) = rig.verify(&bundle, None, false);
    assert_eq!(code, 0, "{shown}");
}

#[test]
fn a_host_with_no_witness_reports_none_configured() {
    let rig = Rig::new();
    rig.start();
    rig.settle();
    let out = maosctl(&rig, None, &["status"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    let status: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(status["witness_status"], "none_configured");
    let out = maosctl(&rig, None, &["export-request", "--witness", NAME]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
}
