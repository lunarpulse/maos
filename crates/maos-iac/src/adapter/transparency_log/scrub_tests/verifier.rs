//! The receipts of a scrub, checked by the standalone verifier an auditor would run.
//!
//! The test writes the smallest evidence bundle a scrubbed store can export (the head note the
//! cycle stored, one record per row, the receipts the scrub stored, the unreceipted hint) and runs
//! `tools/verify-evidence/verify.py` on it. CI has `python3`; where it is missing the test says so
//! and returns, and CI fails it (`CI` set).

use super::*;
use std::path::PathBuf;
use std::process::Command;

fn b64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn line(value: &serde_json::Value) -> Vec<u8> {
    let mut bytes = serde_json::to_vec(value).expect("json");
    bytes.push(b'\n');
    bytes
}

fn typed(value: rusqlite::types::ValueRef<'_>) -> serde_json::Value {
    use rusqlite::types::ValueRef::*;
    match value {
        Null => serde_json::Value::Null,
        Integer(n) => n.into(),
        Text(t) => String::from_utf8_lossy(t).into_owned().into(),
        Blob(b) => serde_json::json!({ "hex": maos_tlog::receipt::hex(b) }),
        Real(_) => unreachable!("the log holds no REAL"),
    }
}

/// Write the bundle and the trust file of `fx` as it stands; returns `(bundle, trust)`.
fn export(fx: &Fx, root: &Path) -> (PathBuf, PathBuf) {
    let bundle = root.join("bundle");
    std::fs::create_dir_all(&bundle).expect("dir");
    let state = fx.state();
    let origin = maos_tlog::origin_of(&state.log_id);
    let conn = fx.reader();

    let note: String = conn
        .query_row(
            "SELECT note FROM tlog_checkpoint ORDER BY size DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .expect("a stored head");
    let signed_at_ns: i64 = conn
        .query_row(
            "SELECT signed_at_ns FROM tlog_checkpoint ORDER BY size DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .expect("time");

    let mut rows = Vec::new();
    let mut statement = conn
        .prepare(
            "SELECT rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, kind, origin, from_spirit_id,
                    to_spirit_id, capability_token, intent, correlation_id, payload_redacted
             FROM transparency_log WHERE rowid <= ?1 ORDER BY rowid",
        )
        .expect("prepare");
    let mut found = statement.query([state.leafed_through_id]).expect("query");
    let all = fx.all_rows();
    while let Some(row) = found.next().expect("row") {
        let id: i64 = row.get(0).expect("id");
        let raw = all.iter().find(|r| r.insertion_id() == id).expect("raw");
        let salt: Option<Vec<u8>> = conn
            .query_row(
                "SELECT salt FROM tlog_salt WHERE insertion_id = ?1",
                [id],
                |r| r.get(0),
            )
            .ok();
        let mut record = serde_json::Map::new();
        record.insert("t".into(), "row".into());
        record.insert("index".into(), (id - 1).into());
        record.insert("id".into(), id.into());
        for (name, at) in [
            ("frame_id", 1),
            ("timestamp_ns", 2),
            ("spirit_pid", 3),
            ("boot_nonce", 4),
            ("kind", 5),
            ("origin", 6),
        ] {
            record.insert(name.into(), typed(row.get_ref(at).expect("column")));
        }
        let payload: Vec<u8> = row.get(12).expect("payload");
        match salt {
            Some(salt) => {
                for (name, at) in [
                    ("from_spirit_id", 7),
                    ("to_spirit_id", 8),
                    ("capability_token", 9),
                    ("intent", 10),
                    ("correlation_id", 11),
                ] {
                    record.insert(name.into(), typed(row.get_ref(at).expect("column")));
                }
                record.insert("payload".into(), b64(&payload).into());
                let pc = raw.commitment(&salt.as_slice().try_into().expect("16 bytes"));
                record.insert(
                    "leaf".into(),
                    maos_tlog::receipt::hex(&raw.leaf(&pc)).into(),
                );
                record.insert("salt".into(), maos_tlog::receipt::hex(&salt).into());
            }
            None => {
                let pc: Vec<u8> = conn
                    .query_row(
                        "SELECT payload_commitment FROM tlog_shred WHERE insertion_id = ?1",
                        [id],
                        |r| r.get(0),
                    )
                    .expect("a scrubbed row has a commitment");
                record.insert("payload".into(), b64(&payload).into());
                let pc32: [u8; 32] = pc.as_slice().try_into().expect("32 bytes");
                record.insert(
                    "leaf".into(),
                    maos_tlog::receipt::hex(&raw.leaf(&pc32)).into(),
                );
                record.insert("pc".into(), maos_tlog::receipt::hex(&pc).into());
            }
        }
        rows.extend(line(&serde_json::Value::Object(record)));
    }
    drop(found);
    drop(statement);

    let sign_receipt = |kind: &str, body: String| {
        let signature = fx.signer.sign_bytes(body.as_bytes());
        let key_id = maos_tlog::receipt::key_id(&fx.signer.public());
        maos_tlog::receipt::receipt_line(kind, &body, &key_id, &signature)
    };
    let mut receipts = sign_receipt(
        "backfill",
        format!(
            "maos.receipt.backfill.v1\nlog_id={}\nleaf_count_at_backfill=0\n\
             gaps_sha256=e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\nsigned_at_size=0\n",
            maos_tlog::receipt::hex(&state.log_id)
        ),
    )
    .into_bytes();
    receipts.push(b'\n');
    let mut statement = conn
        .prepare("SELECT body FROM tlog_receipt WHERE kind = 'scrub' ORDER BY key, seq")
        .expect("prepare");
    for stored in statement
        .query_map([], |r| r.get::<_, String>(0))
        .expect("query")
    {
        receipts.extend(stored.expect("line").into_bytes());
        receipts.push(b'\n');
    }
    let unreceipted: Vec<i64> = conn
        .prepare("SELECT insertion_id FROM tlog_unreceipted ORDER BY insertion_id")
        .expect("prepare")
        .query_map([], |r| r.get(0))
        .expect("query")
        .map(|r| r.expect("id"))
        .collect();

    let mut members: Vec<(&str, Vec<u8>)> = vec![
        ("checkpoint.note", note.into_bytes()),
        ("receipts.jsonl", receipts),
        ("rows.jsonl", rows),
    ];
    if !unreceipted.is_empty() {
        let hint: Vec<u8> = unreceipted
            .iter()
            .flat_map(|id| line(&serde_json::json!({ "id": id })))
            .collect();
        members.push(("unreceipted.jsonl", hint));
    }
    members.sort_by_key(|(name, _)| name.as_bytes().to_vec());
    for (name, bytes) in &members {
        std::fs::write(bundle.join(name), bytes).expect("member");
    }
    let inventory: Vec<serde_json::Value> = members
        .iter()
        .map(|(name, bytes)| serde_json::json!({ "path": name, "sha256": sha256_hex(bytes), "bytes": bytes.len() }))
        .collect();
    let index = line(&serde_json::json!({
        "schema": "maos.evidence-bundle.v1",
        "origin": origin,
        "head_size": state.signed_size,
        "head_root": maos_tlog::receipt::hex(&state.signed_root.expect("root")),
        "head_signed_at_ns": signed_at_ns,
        "files": inventory,
        "checkpoint_required": true,
        "witness": [{ "note": "checkpoint.note", "status": "not externally witnessed" }],
        "backfill": { "leaf_count_at_backfill": 0 },
        "created_at": "2023-11-14T22:14:20Z",
        "producer_version": "scrub-test-1",
    }));
    let digest: Vec<u8> = ring::digest::digest(&ring::digest::SHA256, &index)
        .as_ref()
        .to_vec();
    let signature = fx
        .signer
        .sign_bytes(&[b"maos.evidence-index.v1\n".as_slice(), &digest].concat());
    std::fs::write(bundle.join("evidence.json"), &index).expect("index");
    std::fs::write(
        bundle.join("evidence.json.sig"),
        line(&serde_json::json!({
            "key_id": maos_tlog::receipt::key_id(&fx.signer.public()),
            "signature": maos_tlog::receipt::hex(&signature),
        })),
    )
    .expect("signature");

    let hint = maos_tlog::key_hint(&origin, &fx.signer.public());
    let vkey = format!(
        "{origin}+{}+{}",
        maos_tlog::receipt::hex(&hint),
        b64(&[&[1u8][..], &fx.signer.public()[..]].concat())
    );
    let trust = root.join("trust.json");
    std::fs::write(
        &trust,
        serde_json::to_vec_pretty(&serde_json::json!({
            "schema": "maos.verifier-trust.v1",
            "origin": origin,
            "keys": [{ "vkey": vkey, "use": ["checkpoint", "receipt"] }],
            "accept_algorithms": ["Ed25519"],
            "required_signatures": 1,
        }))
        .expect("json"),
    )
    .expect("trust");
    (bundle, trust)
}

/// `None` when `python3` is absent (and the build is not CI).
fn verify(bundle: &Path, trust: &Path) -> Option<(i32, String)> {
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/verify-evidence/verify.py");
    match Command::new("python3")
        .arg(&script)
        .arg("--trust")
        .arg(trust)
        .arg(bundle)
        .output()
    {
        Ok(out) => Some((
            out.status.code().unwrap_or(-1),
            format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ),
        )),
        Err(error) => {
            assert!(
                std::env::var_os("CI").is_none(),
                "python3 is required in CI to run the standalone verifier: {error}"
            );
            eprintln!("skipped locally: python3 is absent ({error})");
            None
        }
    }
}

#[test]
fn the_standalone_verifier_accepts_the_receipts_of_a_scrubbed_store() {
    let fx = Fx::active();
    for n in 1..=3 {
        fx.put(&Row::sentinel(n));
    }
    fx.cycle();
    scrub(&fx, &Row::sentinel(2).frame_id, 3);
    scrub(&fx, &Row::sentinel(2).frame_id, 3);
    let out = tempfile::tempdir().expect("tempdir");
    let (bundle, trust) = export(&fx, out.path());
    let Some((code, text)) = verify(&bundle, &trust) else {
        return;
    };
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("PASS"), "{text}");
    assert!(
        text.contains("scrubbed 1"),
        "one row is scrubbed and verified by its latest receipt: {text}"
    );
    assert!(text.contains("failed 0"), "{text}");

    // The check looks at the receipt: a bundle whose receipt names another replacement fails.
    let receipts = std::fs::read_to_string(bundle.join("receipts.jsonl")).expect("receipts");
    let json_line = receipts.lines().last().expect("last").to_owned();
    let (key, original) = (
        "replacement_sha256=",
        fx.receipts(2)[1].1["replacement_sha256"].clone(),
    );
    let forged = json_line.replace(
        &format!("{key}{original}"),
        &format!("{key}{}", "0".repeat(64)),
    );
    assert_ne!(forged, json_line);
    std::fs::write(
        bundle.join("receipts.jsonl"),
        receipts.replace(&json_line, &forged),
    )
    .expect("forge");
    let (code, text) = verify(&bundle, &trust).expect("python3 ran once already");
    assert_ne!(
        code, 0,
        "a receipt that differs from what was signed must not verify: {text}"
    );
}

#[test]
fn a_keyless_live_scrub_reads_scrub_unreceipted_in_the_standalone_verifier() {
    let fx = Fx::keyless_active();
    for n in 1..=2 {
        fx.put(&Row::sentinel(n));
    }
    fx.cycle();
    scrub(&fx, &Row::sentinel(1).frame_id, 3);
    let out = tempfile::tempdir().expect("tempdir");
    let (bundle, trust) = export(&fx, out.path());
    let Some((code, text)) = verify(&bundle, &trust) else {
        return;
    };
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("scrub_unreceipted"), "{text}");
}
