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
        // The Host's audit key, where a stopped Host leaves it: a witness keyed with it is refused.
        .env("MAOS_AUDIT_KEY", rig.dir.path().join("audit-signing.key"))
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

/// Every table of the database with its rows, as text. Any error fails the test: a table that cannot be read
/// is not an empty one.
fn snapshot(rig: &Rig) -> Vec<String> {
    let conn = rig.writer();
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .expect("table list")
        .query_map([], |r| r.get(0))
        .expect("tables")
        .collect::<Result<_, _>>()
        .expect("table names");
    assert!(tables.iter().any(|t| t == "tlog_checkpoint"), "{tables:?}");
    let mut out = Vec::new();
    for table in tables {
        out.push(format!("table {table}"));
        let mut statement = conn
            .prepare(&format!("SELECT * FROM \"{table}\""))
            .expect("table");
        let columns = statement.column_count();
        let rows = statement
            .query_map([], |r| {
                (0..columns)
                    .map(|i| {
                        r.get::<_, rusqlite::types::Value>(i)
                            .map(|v| format!("{v:?}"))
                    })
                    .collect::<Result<Vec<_>, _>>()
            })
            .expect("rows");
        for row in rows {
            out.push(format!("{table}: {}", row.expect("row").join("|")));
        }
    }
    out
}

#[test]
fn a_witness_named_like_the_origin_is_refused_by_every_verb() {
    let rig = Rig::new();
    rig.start();
    rig.settle();
    rig.append(5);
    rig.settle();
    let (key, _, _) = witness();
    let origin = rig.origin();
    let config = Witness {
        name: origin.clone(),
        keys: vec![WitnessKey {
            name: origin.clone(),
            kind: CosignatureType::Ed25519,
            public_key: key.verifying_key().to_bytes().to_vec(),
        }],
        url: "https://w.example/log".to_owned(),
        interval_secs: 300,
    };
    let entry = format!("{origin} {} {}", config.vkeys(), config.url);
    let entry = Some(entry.as_str());
    std::fs::write(rig.dir.path().join("answer.txt"), "— x AAAA\n").expect("file");
    let before = snapshot(&rig);
    for args in [
        vec!["export-request", "--witness", origin.as_str()],
        vec![
            "import",
            "--witness",
            origin.as_str(),
            "--response",
            "answer.txt",
            "--size",
            "5",
        ],
        vec!["status"],
    ] {
        let out = maosctl(&rig, entry, &args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", text(&out));
        assert!(text(&out).contains("own origin"), "{}", text(&out));
    }
    assert_eq!(snapshot(&rig), before, "nothing was written");
}

#[test]
fn an_answer_imported_twice_adds_nothing_the_second_time_and_a_smaller_head_is_stale() {
    let rig = Rig::new();
    rig.start();
    rig.settle();
    rig.append(5);
    rig.settle();
    let (key, config, entry) = witness();
    let entry = Some(entry.as_str());
    let import = |response: &str, size: &str| {
        maosctl(
            &rig,
            entry,
            &[
                "import",
                "--witness",
                NAME,
                "--response",
                response,
                "--size",
                size,
            ],
        )
    };
    let big = |time: i64| {
        // The answer of the head of size 8, dated `time`.
        let request = maosctl(
            &rig,
            entry,
            &["export-request", "--witness", NAME, "--old", "0"],
        );
        let request = String::from_utf8(request.stdout).expect("text");
        let note = &request[request.find("\n\n").expect("blank") + 2..];
        let text = checkpoint_of(note).expect("a note").text;
        let mut payload = config.keys[0].key_id().to_vec();
        payload.extend_from_slice(&time.to_be_bytes());
        payload.extend_from_slice(
            &key.sign(&ed25519_message(u64::try_from(time).expect("time"), text))
                .to_bytes(),
        );
        SignatureLine {
            name: NAME.to_owned(),
            payload,
        }
        .encode()
    };
    let now = i64::try_from(now_ns() / 1_000_000_000).expect("clock");
    // The head of size 5 is answered, then the head of size 8 is.
    let small = big(now);
    std::fs::write(rig.dir.path().join("small.txt"), &small).expect("file");
    let out = import("small.txt", "5");
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    assert!(text(&out).contains("\"lines_added\":1"), "{}", text(&out));
    let out = import("small.txt", "5");
    assert!(text(&out).contains("\"lines_added\":0"), "{}", text(&out));
    assert_eq!(rig.head_note(5).0.matches("— w.example/w1").count(), 1);

    rig.append(3);
    rig.settle();
    let large = big(now + 1);
    std::fs::write(rig.dir.path().join("large.txt"), &large).expect("file");
    let out = import("large.txt", "8");
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    // The witness now holds 8: the answer for 5 is stale and writes nothing.
    let before = snapshot(&rig);
    let out = import("small.txt", "5");
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(
        text(&out).contains("witness_import_stale"),
        "{}",
        text(&out)
    );
    assert_eq!(snapshot(&rig), before);
}

#[test]
fn a_witness_keyed_with_the_host_key_is_refused_by_export_request_and_import() {
    use std::os::unix::fs::PermissionsExt as _;
    let rig = Rig::new();
    rig.start();
    rig.settle();
    rig.append(5);
    rig.settle();
    let seed_hex: String = evidence_rig::SEED
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let key_file = rig.dir.path().join("audit-signing.key");
    std::fs::write(&key_file, seed_hex).expect("key");
    std::fs::set_permissions(&key_file, std::fs::Permissions::from_mode(0o600)).expect("mode");
    let host_keys = rig.signer.current_keys().expect("keys");
    assert!(!host_keys.is_empty());
    // Once with the audit seed at hand, once with the seed gone: the signer state still names the Host's keys.
    let before = snapshot(&rig);
    for with_seed in [true, false] {
        if !with_seed {
            std::fs::remove_file(&key_file).expect("no seed");
        }
        std::fs::write(rig.dir.path().join("answer.txt"), "— x AAAA\n").expect("file");
        for host in &host_keys {
            let config = Witness {
                name: NAME.to_owned(),
                keys: vec![WitnessKey {
                    name: NAME.to_owned(),
                    kind: CosignatureType::Ed25519,
                    public_key: host.public_key.to_vec(),
                }],
                url: "https://w.example/log".to_owned(),
                interval_secs: 300,
            };
            let entry = format!("{NAME} {} {}", config.vkeys(), config.url);
            let entry = Some(entry.as_str());
            for args in [
                vec!["export-request", "--witness", NAME],
                vec![
                    "import",
                    "--witness",
                    NAME,
                    "--response",
                    "answer.txt",
                    "--size",
                    "5",
                ],
            ] {
                let out = maosctl(&rig, entry, &args);
                assert_eq!(out.status.code(), Some(2), "{args:?}: {}", text(&out));
                assert!(
                    text(&out).contains("cannot witness itself"),
                    "{}",
                    text(&out)
                );
            }
        }
    }
    assert_eq!(snapshot(&rig), before, "nothing was written");
}
