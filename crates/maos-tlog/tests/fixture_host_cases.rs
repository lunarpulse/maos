//! The producer against the golden fixture `evidence-core-v1` (E36-REQ-32).
//!
//! Only cases the fixture marks `history: host` are producer oracles: a Host could have written
//! them. For each, every row leaf and gap leaf is recomputed from the record's values, the
//! frontier folds them (and the nodes of expired ranges) into the head's root, and the head's
//! note is written again and compared byte for byte. The fixture is read, never written.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use maos_audit::evidence_key::EvidenceKey;
use maos_audit::signature::Purpose as AuditPurpose;
use maos_tlog::{
    assemble_note, key_hint, note_text, ClearColumns, CommittedColumns, Frontier, Gap, GapReason,
    KeySignature, RawRow, Value,
};
use serde_json::Value as Json;
use sha2::{Digest, Sha256};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../maos-eval/fixtures/evidence-core-v1")
}

enum Owned {
    Null,
    Integer(i64),
    Real(f64),
    Text(Vec<u8>),
    Blob(Vec<u8>),
}

impl Owned {
    fn value(&self) -> Value<'_> {
        match self {
            Self::Null => Value::Null,
            Self::Integer(n) => Value::Integer(*n),
            Self::Real(f) => Value::Real(*f),
            Self::Text(t) => Value::Text(t),
            Self::Blob(b) => Value::Blob(b),
        }
    }
}

/// `encodings.typed_json`; in the payload field a bare string is the base64 of a BLOB.
fn owned(json: &Json, payload: bool) -> Owned {
    match json {
        Json::Null => Owned::Null,
        Json::Number(n) => Owned::Integer(n.as_i64().expect("integer")),
        Json::String(s) if payload => Owned::Blob(STANDARD.decode(s).expect("base64")),
        Json::String(s) => Owned::Text(s.clone().into_bytes()),
        Json::Object(o) => {
            if let Some(bits) = o.get("real_bits") {
                let bits = u64::from_str_radix(bits.as_str().expect("hex"), 16).expect("16 hex");
                Owned::Real(f64::from_bits(bits))
            } else if let Some(text) = o.get("text_hex") {
                Owned::Text(hex::decode(text.as_str().expect("hex")).expect("hex"))
            } else {
                Owned::Blob(hex::decode(o["hex"].as_str().expect("hex")).expect("hex"))
            }
        }
        other => panic!("not a typed value: {other}"),
    }
}

fn hash(json: &Json) -> [u8; 32] {
    hex::decode(json.as_str().expect("hex"))
        .expect("hex")
        .try_into()
        .expect("32 bytes")
}

/// Fold a bundle's records below the head size into a frontier, checking every leaf the record
/// carries. Returns the frontier and the number of rows, gaps and ranges folded.
fn fold(rows_jsonl: &str, head_size: u64) -> (Frontier, [usize; 3]) {
    let mut frontier = Frontier::new();
    let mut counts = [0usize; 3];
    for line in rows_jsonl.lines() {
        let rec: Json = serde_json::from_str(line).expect("json line");
        match rec["t"].as_str().expect("t") {
            "row" => {
                if rec["index"].as_u64().expect("index") >= head_size {
                    continue; // a tail record: counted apart, never part of the head
                }
                assert_eq!(
                    rec["index"].as_u64(),
                    Some(frontier.size()),
                    "no hole in the sequence"
                );
                let cols: Vec<Owned> = [
                    "frame_id",
                    "timestamp_ns",
                    "spirit_pid",
                    "boot_nonce",
                    "kind",
                    "origin",
                ]
                .iter()
                .map(|k| owned(&rec[*k], false))
                .collect();
                let clear = ClearColumns {
                    frame_id: cols[0].value(),
                    timestamp_ns: cols[1].value(),
                    spirit_pid: cols[2].value(),
                    boot_nonce: cols[3].value(),
                    kind: cols[4].value(),
                    origin: cols[5].value(),
                };
                // A salt record carries the committed values; a pc record carries only the
                // commitment, and the leaf never reads the committed bytes.
                let committed_cols: Vec<Owned> = if rec.get("salt").is_some() {
                    [
                        ("from_spirit_id", false),
                        ("to_spirit_id", false),
                        ("capability_token", false),
                        ("intent", false),
                        ("correlation_id", false),
                        ("payload", true),
                    ]
                    .iter()
                    .map(|(k, p)| owned(&rec[*k], *p))
                    .collect()
                } else {
                    (0..6).map(|_| Owned::Null).collect()
                };
                let committed = CommittedColumns {
                    from_spirit_id: committed_cols[0].value(),
                    to_spirit_id: committed_cols[1].value(),
                    capability_token: committed_cols[2].value(),
                    intent: committed_cols[3].value(),
                    correlation_id: committed_cols[4].value(),
                    payload_redacted: committed_cols[5].value(),
                };
                let row = RawRow::encode(rec["id"].as_i64().expect("id"), &clear, &committed)
                    .expect("a fixture row is a valid row");
                let commitment = match (rec.get("salt"), rec.get("pc")) {
                    (Some(salt), None) => {
                        let salt: [u8; 16] = hex::decode(salt.as_str().expect("hex"))
                            .expect("hex")
                            .try_into()
                            .expect("16 bytes");
                        row.commitment(&salt)
                    }
                    (None, Some(pc)) => hash(pc),
                    _ => panic!("a row record has a salt or a pc"),
                };
                assert_eq!(
                    hex::encode(row.leaf(&commitment)),
                    rec["leaf"].as_str().expect("leaf"),
                    "leaf of row {}",
                    rec["id"]
                );
                frontier.append_leaf(row.leaf(&commitment));
                counts[0] += 1;
            }
            "gap" => {
                assert_eq!(rec["index"].as_u64(), Some(frontier.size()));
                let reason = match rec["reason"].as_u64().expect("reason") {
                    1 => GapReason::ExpiredBeforeTree,
                    _ => GapReason::Unexplained,
                };
                let gap = Gap::new(
                    rec["after_id"].as_i64().expect("after"),
                    rec["last_id"].as_i64().expect("last"),
                    reason,
                    hash(&rec["evidence"]),
                )
                .expect("gap");
                frontier.append_leaf(gap.leaf());
                counts[1] += 1;
            }
            "range" => {
                assert_eq!(rec["index"].as_u64(), Some(frontier.size()));
                let mut total = 0;
                for node in rec["nodes"].as_array().expect("nodes") {
                    let size = node["size"].as_u64().expect("size");
                    assert!(size.is_power_of_two());
                    frontier
                        .append_node(size.trailing_zeros(), hash(&node["hash"]))
                        .expect("a canonical node is aligned where it starts");
                    total += size;
                }
                assert_eq!(Some(total), rec["count"].as_u64());
                counts[2] += 1;
            }
            other => panic!("unknown record kind {other}"),
        }
    }
    (frontier, counts)
}

/// The members a bundle holds, from a directory, a tar or a tar.gz (the three container forms).
fn members(input: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    if input.is_dir() {
        for entry in std::fs::read_dir(input).expect("dir") {
            let path = entry.expect("entry").path();
            if path.is_file() {
                let name = path
                    .file_name()
                    .expect("name")
                    .to_string_lossy()
                    .into_owned();
                out.insert(name, std::fs::read(&path).expect("read"));
            }
        }
        return out;
    }
    let raw = std::fs::read(input).expect("container");
    let reader: Box<dyn Read> = if input.to_string_lossy().ends_with(".gz") {
        Box::new(flate2::read::GzDecoder::new(std::io::Cursor::new(raw)))
    } else {
        Box::new(std::io::Cursor::new(raw))
    };
    for entry in tar::Archive::new(reader).entries().expect("tar") {
        let mut entry = entry.expect("entry");
        let name = entry.path().expect("path").to_string_lossy().into_owned();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).expect("member");
        out.insert(name, bytes);
    }
    out
}

fn evidence_key() -> EvidenceKey {
    let audit_seed: [u8; 32] =
        Sha256::digest(b"maos-golden-evidence-core-v1/seed/audit-base").into();
    EvidenceKey::derive(&audit_seed).expect("evidence key")
}

fn signature_of(key: &EvidenceKey, origin: &str, text: &str) -> KeySignature {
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
fn every_host_case_leaf_root_and_note_is_reproduced_byte_for_byte() {
    let root = fixture();
    let manifest: Json =
        serde_json::from_slice(&std::fs::read(root.join("manifest.json")).expect("manifest"))
            .expect("json");
    let key = evidence_key();
    let (mut bundles, mut rows, mut gaps, mut ranges) = (0, 0, 0, 0);
    for case in manifest["cases"].as_array().expect("cases") {
        if case["history"] != "host" {
            continue; // verifier-only: a Host could not have written it
        }
        let id = case["id"].as_str().expect("id");
        let files = members(&root.join(case["inputs"][0].as_str().expect("input")));
        let evidence: Json = serde_json::from_slice(&files["evidence.json"]).expect("json");
        let head_size = evidence["head_size"].as_u64().expect("head_size");
        let origin = evidence["origin"].as_str().expect("origin");
        let rows_jsonl = String::from_utf8(files["rows.jsonl"].clone()).expect("rows");
        let (frontier, counts) = fold(&rows_jsonl, head_size);
        assert_eq!(
            frontier.size(),
            head_size,
            "{id}: head size is the leaf count"
        );
        assert_eq!(
            hex::encode(frontier.root()),
            evidence["head_root"].as_str().expect("root"),
            "{id}: root"
        );
        rows += counts[0];
        gaps += counts[1];
        ranges += counts[2];

        let shipped = files["checkpoint.note"].clone();
        let text = note_text(origin, head_size, &frontier.root());
        let shipped_str = std::str::from_utf8(&shipped).expect("utf8");
        assert!(
            shipped_str.starts_with(&format!("{text}\n")),
            "{id}: the signed message"
        );
        // Every host bundle's head was signed by the Host's evidence key alone: the note is
        // ours byte for byte.
        let line = shipped_str.lines().nth(4).expect("a signature line");
        let payload = STANDARD
            .decode(line.rsplit(' ').next().expect("payload"))
            .expect("base64");
        assert_eq!(shipped_str.lines().count(), 5, "{id}: one signature line");
        assert_eq!(
            payload[..4],
            key_hint(origin, &key.public_key()),
            "{id}: key hint"
        );
        let ours = assemble_note(
            origin,
            head_size,
            &frontier.root(),
            &[signature_of(&key, origin, &text)],
        )
        .expect("note");
        assert_eq!(ours.as_bytes(), &shipped[..], "{id}: note bytes");
        bundles += 1;
    }
    // A silent skip must not pass: the fixture's 35 host cases are 31 directory bundles and 4
    // containers (read as tar and tar.gz), and the 35 bundles hold these records below their head sizes.
    assert_eq!(bundles, 35);
    assert_eq!((rows, gaps, ranges), (248, 3, 4));
}
