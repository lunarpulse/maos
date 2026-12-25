#![forbid(unsafe_code)]

//! Story 36.2-B2: what the verifier needs after an expiry is all there. A real store (the adapter,
//! the real sealer, a real Ed25519 evidence key, a real cycle) holds three stretches of the log: two
//! rows kept by a legal hold, a segment that expires, and live rows. The bundle is built by this
//! test from the store (no exporter exists before story 36.3) with the receipt, nodes, archived
//! manifest and a consistency proof that all come from what the expiry stored, and
//! `tools/verify-evidence/verify.py` checks it, including a head the auditor saved from INSIDE the
//! expired range.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use maos_audit::evidence_key::EvidenceKey;
use maos_audit::segment::expected_pubkey;
use maos_audit::signature::{KeyUse, PinnedKey, Purpose as AuditPurpose, SignaturePolicy};
use maos_audit::trust_file::TrustFile;
use maos_cli::audit_rotation::DaemonSealer;
use maos_domain::invariants::i3::FrameOrigin;
use maos_iac::adapter::transparency_log::{FrameKind, TransparencyLogAdapter};
use maos_tlog::expiry::decode_nodes;
use maos_tlog::receipt::{hex, key_id, receipt_line};
use maos_tlog::testkit::ManualClock;
use maos_tlog::{
    consistency_proof, create_tables, insert_state, mark_backfill_done, open_log_connection,
    origin_of, verify_consistency, ClearColumns, CommittedColumns, CycleError, CycleHost, Cycler,
    ExpiredNodes, Hash, KeySignature, LeafSource, LogRole, OsSalts, Purpose, RawRow, RawWindow,
    SignedHead, Signer, Value,
};
use rusqlite::Connection;
use sha2::{Digest, Sha256};

const SEED: [u8; 32] = [0x36; 32];
const LOG_ID: [u8; 16] = [0x42; 16];
const PRINCIPAL: &str = "principal-b2@example.org";
const DAY_NS: u64 = 86_400_000_000_000;

struct HostKey(EvidenceKey);

impl Signer for HostKey {
    fn sign(&self, purpose: Purpose<'_>, message: &[u8]) -> Result<Vec<KeySignature>, String> {
        let purpose = match purpose {
            Purpose::Note { origin } => AuditPurpose::Note { origin },
            Purpose::Receipt { kind } => AuditPurpose::Receipt { kind },
            Purpose::Index => AuditPurpose::Index,
        };
        let list = self.0.sign(&purpose, message).map_err(|e| e.to_string())?;
        let entry = list.entries().first().ok_or("no signature")?;
        Ok(vec![KeySignature {
            public_key: self.0.public_key(),
            signature: hex::decode(&entry.signature)
                .map_err(|e| e.to_string())?
                .try_into()
                .map_err(|_| "signature length".to_string())?,
        }])
    }

    fn persist_state(&self, _head: &SignedHead<'_>) -> Result<(), String> {
        Ok(())
    }
}

fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos() as u64
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex(Sha256::digest(bytes).as_ref())
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let word = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, b)| acc | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(word >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

const ROW_COLUMNS: &str = "rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, kind, origin, \
    from_spirit_id, to_spirit_id, capability_token, intent, correlation_id, payload_redacted";

fn encode(row: &rusqlite::Row<'_>) -> Result<RawRow, CycleError> {
    let value = |i: usize| row.get_ref(i).map(Value::from);
    let clear = ClearColumns {
        frame_id: value(1)?,
        timestamp_ns: value(2)?,
        spirit_pid: value(3)?,
        boot_nonce: value(4)?,
        kind: value(5)?,
        origin: value(6)?,
    };
    let committed = CommittedColumns {
        from_spirit_id: value(7)?,
        to_spirit_id: value(8)?,
        capability_token: value(9)?,
        intent: value(10)?,
        correlation_id: value(11)?,
        payload_redacted: value(12)?,
    };
    Ok(RawRow::encode(row.get(0)?, &clear, &committed)?)
}

struct Store {
    dir: tempfile::TempDir,
    db: PathBuf,
    tl: Arc<TransparencyLogAdapter>,
    key: Arc<HostKey>,
}

struct AdapterHost<'a> {
    store: &'a Store,
    reader: Connection,
    writer: Connection,
}

impl CycleHost for AdapterHost<'_> {
    fn target_id(&mut self) -> Result<i64, CycleError> {
        Ok(self
            .reader
            .query_row(
                "SELECT max(coalesce((SELECT max(rowid) FROM transparency_log), 0))",
                [],
                |r| r.get::<_, i64>(0),
            )?
            .max(
                self.store
                    .tl
                    .segment_registry()
                    .map_err(|e| CycleError::Host(e.to_string()))?
                    .iter()
                    .map(|s| s.last_rowid)
                    .max()
                    .unwrap_or(0),
            ))
    }

    fn read_window(
        &mut self,
        after_id: i64,
        target_id: i64,
        max_rows: usize,
    ) -> Result<RawWindow, CycleError> {
        let mut rows: Vec<RawRow> = Vec::new();
        let dir = self.store.tl.segments_dir().map(Path::to_path_buf);
        for segment in self
            .store
            .tl
            .segment_registry()
            .map_err(|e| CycleError::Host(e.to_string()))?
            .into_iter()
            .filter(|s| s.expired_at_ns.is_none())
        {
            let file = dir.as_ref().expect("segments").join(segment.file_name());
            let conn = open_log_connection(&file, LogRole::ReadOnly)?;
            let mut statement = conn.prepare(&format!(
                "SELECT {ROW_COLUMNS} FROM transparency_log WHERE rowid > ?1 AND rowid <= ?2 ORDER BY rowid"
            ))?;
            let mut found = statement.query(rusqlite::params![after_id, target_id])?;
            while let Some(row) = found.next()? {
                rows.push(encode(row)?);
            }
        }
        {
            let mut statement = self.reader.prepare(&format!(
                "SELECT {ROW_COLUMNS} FROM transparency_log WHERE rowid > ?1 AND rowid <= ?2 ORDER BY rowid"
            ))?;
            let mut found = statement.query(rusqlite::params![after_id, target_id])?;
            while let Some(row) = found.next()? {
                rows.push(encode(row)?);
            }
        }
        rows.sort_by_key(RawRow::insertion_id);
        rows.truncate(max_rows);
        let last_id = rows.last().map_or(after_id, RawRow::insertion_id);
        Ok(RawWindow {
            rows,
            expired: Vec::new(),
            last_id,
        })
    }

    fn read(
        &mut self,
        f: &mut dyn FnMut(&Connection) -> Result<(), CycleError>,
    ) -> Result<(), CycleError> {
        f(&self.reader)
    }

    fn write(
        &mut self,
        f: &mut dyn FnMut(&mut Connection) -> Result<(), CycleError>,
    ) -> Result<(), CycleError> {
        f(&mut self.writer)
    }
}

impl Store {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let audit = dir.path().join("audit");
        std::fs::create_dir_all(&audit).expect("audit dir");
        let db = audit.join("transparency.sqlite");
        let tl = Arc::new(
            TransparencyLogAdapter::open_with_global_legal_holds(&db, &db, 0x36).expect("open"),
        );
        tl.install_segment_sealer(Arc::new(DaemonSealer::new(SEED, None, None)))
            .expect("sealer");
        let key = Arc::new(HostKey(EvidenceKey::for_host(&SEED, None).expect("key")));
        tl.install_evidence_signer(key.clone()).expect("signer");
        let control = open_log_connection(&db, LogRole::Segment).expect("control");
        create_tables(&control).expect("tables");
        insert_state(&control, &LOG_ID, 0).expect("state");
        mark_backfill_done(&control).expect("backfill");
        Self { dir, db, tl, key }
    }

    fn append(&self, count: usize, naming_principal: bool) {
        for _ in 0..count {
            let n = self.rows() + 1;
            let payload = if naming_principal {
                format!("row {n} names {PRINCIPAL}")
            } else {
                format!("row {n}")
            };
            let _ = self.tl.insert_frame_event(
                FrameKind::TelemetryEvent,
                7,
                None,
                "test.row",
                payload.as_bytes(),
                FrameOrigin::Kernel,
            );
        }
    }

    fn rows(&self) -> i64 {
        self.reader()
            .query_row(
                "SELECT coalesce(max(rowid), 0) FROM transparency_log",
                [],
                |r| r.get::<_, i64>(0),
            )
            .expect("max id")
            .max(
                self.tl
                    .segment_registry()
                    .expect("registry")
                    .iter()
                    .map(|s| s.last_rowid)
                    .max()
                    .unwrap_or(0),
            )
    }

    fn reader(&self) -> Connection {
        open_log_connection(&self.db, LogRole::ReadOnly).expect("reader")
    }

    fn cycle(&self) {
        let mut host = AdapterHost {
            store: self,
            reader: self.reader(),
            writer: open_log_connection(&self.db, LogRole::Segment).expect("writer"),
        };
        let clock = ManualClock::new();
        Cycler::new()
            .run(&mut host, &*self.key, &*clock, &mut OsSalts)
            .expect("cycle");
    }

    /// Seal the rows up to `through`; rotation never seals the newest row, so a later row exists.
    fn seal(&self, through: i64) {
        self.tl.rotate_through(through, i64::MAX).expect("rotation");
    }

    fn head(&self, size: i64) -> (Vec<u8>, String, i64) {
        self.reader()
            .query_row(
                "SELECT root, note, signed_at_ns FROM tlog_checkpoint WHERE size = ?1",
                [size],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .expect("a stored head")
    }

    /// The row with insertion id `id` from whichever file holds it, as the cycle encodes it, with
    /// its leaf and its salt, and the JSON record of the bundle.
    fn row_record(&self, index: u64, id: i64) -> (String, Hash) {
        let file = self
            .tl
            .segment_registry()
            .expect("registry")
            .into_iter()
            .find(|s| s.expired_at_ns.is_none() && id > s.after_rowid && id <= s.last_rowid)
            .map_or(self.db.clone(), |s| {
                self.tl.segments_dir().expect("dir").join(s.file_name())
            });
        let conn = open_log_connection(&file, LogRole::ReadOnly).expect("file");
        let json = |v: rusqlite::types::ValueRef<'_>, payload: bool| -> String {
            use rusqlite::types::ValueRef::*;
            match v {
                Null => "null".into(),
                Integer(n) => n.to_string(),
                Real(_) => panic!("a real column"),
                Text(t) => match std::str::from_utf8(t) {
                    Ok(s) if !payload => serde_json::to_string(s).expect("json"),
                    _ => format!("{{\"text_hex\":\"{}\"}}", hex(t)),
                },
                Blob(b) if payload => format!("\"{}\"", base64(b)),
                Blob(b) => format!("{{\"hex\":\"{}\"}}", hex(b)),
            }
        };
        let (raw, fields) = conn
            .query_row(
                &format!("SELECT {ROW_COLUMNS} FROM transparency_log WHERE rowid = ?1"),
                [id],
                |row| {
                    let fields: Vec<String> = (1..13)
                        .map(|i| json(row.get_ref(i).expect("column"), i == 12))
                        .collect();
                    Ok((encode(row).expect("encode"), fields))
                },
            )
            .expect("the row");
        let salt: Vec<u8> = self
            .reader()
            .query_row(
                "SELECT salt FROM tlog_salt WHERE insertion_id = ?1",
                [id],
                |r| r.get(0),
            )
            .expect("a salt");
        let leaf = raw.leaf(&raw.commitment(&salt.as_slice().try_into().expect("16 bytes")));
        let names = [
            "frame_id",
            "timestamp_ns",
            "spirit_pid",
            "boot_nonce",
            "kind",
            "origin",
            "from_spirit_id",
            "to_spirit_id",
            "capability_token",
            "intent",
            "correlation_id",
            "payload",
        ];
        let body: String = names
            .iter()
            .zip(&fields)
            .map(|(name, value)| format!(",\"{name}\":{value}"))
            .collect();
        (
            format!(
                "{{\"t\":\"row\",\"index\":{index},\"id\":{id}{body},\"leaf\":\"{}\",\"salt\":\"{}\"}}",
                hex(&leaf),
                hex(&salt)
            ),
            leaf,
        )
    }
}

/// The leaves of rows that still exist; asked for a position inside the expired range it fails.
struct Survivors<'a> {
    store: &'a Store,
    expired: std::ops::Range<u64>,
}

impl LeafSource for Survivors<'_> {
    fn leaf_hashes(&self, start: u64, len: u64) -> Result<Vec<Hash>, CycleError> {
        (start..start + len)
            .map(|position| {
                assert!(
                    !self.expired.contains(&position),
                    "position {position} is inside the expired range"
                );
                Ok(self.store.row_record(position, position as i64 + 1).1)
            })
            .collect()
    }
}

fn write_all(dir: &Path, files: &[(&str, Vec<u8>)]) {
    for (name, bytes) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        std::fs::write(path, bytes).expect("write");
    }
}

fn verify(trust: &Path, earlier: &Path, bundle: &Path) -> (i32, serde_json::Value, String) {
    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/verify-evidence/verify.py");
    let out = Command::new("python3")
        .arg(script)
        .arg("--trust")
        .arg(trust)
        .arg("--consistent-with")
        .arg(earlier)
        .arg("--json")
        .arg(bundle)
        .output()
        .expect("python3 runs");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let verdict = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
    (out.status.code().expect("an exit status"), verdict, text)
}

#[test]
fn a_retained_expired_retained_bundle_built_from_a_real_store_verifies() {
    let store = Store::new();
    // Retained: two rows a legal hold keeps in segment 1.
    store.append(2, true);
    store.cycle();
    // Expired: ids 3 to 10, with heads of size 5 and 10 inside it.
    store.append(3, false);
    store.seal(2);
    store.cycle();
    store.append(5, false);
    store.cycle();
    // Retained: live rows, the first of them the newest row that keeps segment 2 from being the
    // last one sealed.
    store.append(1, false);
    store.seal(10);
    store.append(3, false);
    store.cycle();
    store
        .tl
        .place_legal_hold(PRINCIPAL, "litigation", None, 1)
        .expect("hold");
    let far = now_ns() + 400 * DAY_NS;
    assert_eq!(
        store.tl.expire_segments(184, far).expect("expiry"),
        vec![2],
        "the held segment stays, the other expires"
    );
    // The log goes on: the journal row of the expiry and two more rows join the tree.
    store.append(2, false);
    store.cycle();
    assert_eq!(
        store.rows(),
        17,
        "14 rows, the journal row of the expiry, 2 rows"
    );
    let head_size = 17_i64;
    let (root, note, signed_at_ns) = store.head(head_size);
    let (_, earlier_note, _) = store.head(5);

    // The range as the expiry stored it.
    let reader = store.reader();
    let (leaf_index, leaf_count, first_id, last_id, nodes, receipt): (i64, i64, i64, i64, Vec<u8>, Vec<u8>) =
        reader
            .query_row(
                "SELECT leaf_index, leaf_count, first_id, last_id, nodes, receipt FROM tlog_expired WHERE seq = 2",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .expect("the expiry row");
    assert_eq!((leaf_index, leaf_count, first_id, last_id), (2, 8, 3, 10));
    let nodes = decode_nodes(&nodes).expect("nodes");

    // rows.jsonl: rows, the range, rows.
    let mut rows_jsonl = String::new();
    for index in 0..head_size as u64 {
        if (2..10).contains(&index) {
            if index == 2 {
                let shape: Vec<String> = nodes
                    .iter()
                    .map(|n| format!("{{\"size\":{},\"hash\":\"{}\"}}", n.size, hex(&n.hash)))
                    .collect();
                rows_jsonl.push_str(&format!(
                    "{{\"t\":\"range\",\"index\":2,\"count\":8,\"first_id\":3,\"last_id\":10,\"nodes\":[{}]}}\n",
                    shape.join(",")
                ));
            }
            continue;
        }
        rows_jsonl.push_str(&store.row_record(index, index as i64 + 1).0);
        rows_jsonl.push('\n');
    }

    // receipts.jsonl: the one backfill receipt of a fresh Host and the expiry receipt as stored.
    let backfill = format!(
        "maos.receipt.backfill.v1\nlog_id={}\nleaf_count_at_backfill=0\ngaps_sha256={}\nsigned_at_size=0\n",
        hex(&LOG_ID),
        sha256_hex(b"")
    );
    let signed = store
        .key
        .sign(Purpose::Receipt { kind: "backfill" }, backfill.as_bytes())
        .expect("sign");
    let receipts = format!(
        "{}\n{}\n",
        receipt_line(
            "backfill",
            &backfill,
            &key_id(&signed[0].public_key),
            &signed[0].signature
        ),
        String::from_utf8(receipt).expect("receipt text")
    );

    // The archived manifest and the proof from the size-5 head, built from stored data alone.
    let manifest = std::fs::read(
        store
            .tl
            .segments_dir()
            .expect("dir")
            .join("expired")
            .join("0000000002.manifest.json"),
    )
    .expect("the archived manifest");
    let source = ExpiredNodes::load(
        &reader,
        Survivors {
            store: &store,
            expired: 2..10,
        },
    )
    .expect("source");
    let root32: Hash = root.as_slice().try_into().expect("32 bytes");
    let earlier_root: Vec<u8> = reader
        .query_row("SELECT root FROM tlog_checkpoint WHERE size = 5", [], |r| {
            r.get(0)
        })
        .expect("root");
    let earlier_root: Hash = earlier_root.as_slice().try_into().expect("32 bytes");
    let proof = consistency_proof(&source, 5, head_size as u64).expect("proof");
    assert!(verify_consistency(
        5,
        head_size as u64,
        &earlier_root,
        &root32,
        &proof
    ));
    let consistency = format!(
        "{{\"earlier_size\":5,\"head_size\":{head_size},\"proof\":[{}]}}\n",
        proof
            .iter()
            .map(|h| format!("\"{}\"", hex(h)))
            .collect::<Vec<_>>()
            .join(",")
    );

    // The signed index, the trust file and the auditor's saved head.
    let origin = origin_of(&LOG_ID);
    let members: Vec<(&str, Vec<u8>)> = vec![
        ("checkpoint.note", note.clone().into_bytes()),
        ("consistency.json", consistency.into_bytes()),
        ("manifests/0000000002.manifest.json", manifest),
        ("receipts.jsonl", receipts.into_bytes()),
        ("rows.jsonl", rows_jsonl.into_bytes()),
    ];
    let build = |bundle: &Path, members: &[(&str, Vec<u8>)]| {
        let files: Vec<String> = members
            .iter()
            .map(|(name, bytes)| {
                format!(
                    "{{\"path\":\"{name}\",\"sha256\":\"{}\",\"bytes\":{}}}",
                    sha256_hex(bytes),
                    bytes.len()
                )
            })
            .collect();
        let index = format!(
            "{{\"schema\":\"maos.evidence-bundle.v1\",\"origin\":\"{origin}\",\"head_size\":{head_size},\
             \"head_root\":\"{}\",\"head_signed_at_ns\":{signed_at_ns},\"files\":[{}],\
             \"checkpoint_required\":true,\"witness\":[{{\"note\":\"checkpoint.note\",\
             \"status\":\"not externally witnessed\"}}],\"backfill\":{{\"leaf_count_at_backfill\":0}},\
             \"created_at\":\"2026-12-25T00:00:00Z\",\"producer_version\":\"36.2-b2-test\"}}\n",
            hex(&root32),
            files.join(",")
        );
        let list = store
            .key
            .0
            .sign(&AuditPurpose::Index, index.as_bytes())
            .expect("index signature");
        let entry = &list.entries()[0];
        let sig = format!(
            "{{\"key_id\":\"{}\",\"signature\":\"{}\"}}\n",
            entry.key_id, entry.signature
        );
        write_all(bundle, members);
        write_all(
            bundle,
            &[
                ("evidence.json", index.into_bytes()),
                ("evidence.json.sig", sig.into_bytes()),
            ],
        );
    };
    let manifest_key = PinnedKey::new(
        "manifest",
        expected_pubkey(&SEED, None).expect("manifest key"),
        vec![KeyUse::Manifest],
    )
    .expect("pin");
    let trust = TrustFile::for_host(
        &origin,
        vec![store.key.0.pinned(&origin).expect("pin"), manifest_key],
        &SignaturePolicy::default(),
    )
    .expect("trust file")
    .render()
    .expect("render");
    let outside = store.dir.path().join("auditor");
    std::fs::create_dir_all(&outside).expect("auditor dir");
    std::fs::write(outside.join("trust.json"), trust).expect("trust");
    std::fs::write(outside.join("head-5.note"), earlier_note).expect("note");

    let good = store.dir.path().join("bundle");
    build(&good, &members);
    let (exit, verdict, text) = verify(
        &outside.join("trust.json"),
        &outside.join("head-5.note"),
        &good,
    );
    assert_eq!(exit, 0, "the verifier refused the bundle: {text}");
    assert_eq!(verdict["classes"], serde_json::json!([]), "{text}");
    assert_eq!(verdict["counts"]["expired"], 8, "{text}");
    assert_eq!(verdict["counts"]["verified"], 9, "{text}");
    assert_eq!(verdict["counts"]["failed"], 0, "{text}");

    // Without the archived manifest the same bundle fails: the archive is what the verifier needs.
    let bare = store.dir.path().join("bare");
    let without: Vec<(&str, Vec<u8>)> = members
        .iter()
        .filter(|(name, _)| !name.starts_with("manifests/"))
        .cloned()
        .collect();
    build(&bare, &without);
    let (exit, verdict, text) = verify(
        &outside.join("trust.json"),
        &outside.join("head-5.note"),
        &bare,
    );
    assert_ne!(exit, 0, "{text}");
    assert!(
        verdict["classes"]
            .as_array()
            .expect("classes")
            .iter()
            .any(|c| c == "expiry_unrecorded"),
        "{text}"
    );
}
