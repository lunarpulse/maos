//! Tests of story 36.2-D at the adapter: the cycle over sealed segments and the live log, the
//! failure episode, the segment-file check, a forced checkpoint, a stop request and the downgrade
//! cases. The fixtures build an adapter over real files with a real Ed25519 key that can be taken
//! away; claims are checked against a root recomputed independently from the files.

use super::*;
use maos_tlog::signer_state::{self, Head, Phase, ReadOutcome};
use maos_tlog::{
    read_state, ClearColumns, CommittedColumns, Frontier, KeySignature, Purpose, RawRow,
    SignedHead, Signer, TreeState, Value,
};
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

mod cycle;
mod downgrade;
mod review;

/// An evidence key that can be taken away, and the signer file writer of the Host's signer.
struct Key {
    pair: Ed25519KeyPair,
    available: AtomicBool,
    dir: PathBuf,
}

impl Signer for Key {
    fn sign(&self, _purpose: Purpose<'_>, message: &[u8]) -> Result<Vec<KeySignature>, String> {
        if !self.available.load(Ordering::SeqCst) {
            return Err("the evidence key was removed".into());
        }
        Ok(vec![KeySignature {
            public_key: self
                .pair
                .public_key()
                .as_ref()
                .try_into()
                .map_err(|_| "key")?,
            signature: self
                .pair
                .sign(message)
                .as_ref()
                .try_into()
                .map_err(|_| "signature")?,
        }])
    }

    fn persist_state(&self, head: &SignedHead<'_>) -> Result<(), String> {
        let ReadOutcome::State(mut state) = signer_state::read(&self.dir) else {
            return Err("no signer state".into());
        };
        state.phase = Phase::Active;
        state.last = Some(Head {
            size: head.size,
            root: *head.root,
            frontier: head.frontier.to_vec(),
        });
        signer_state::write(&self.dir, &state).map_err(|e| e.to_string())
    }
}

/// Signs nothing: the manifest only names the digest of the file it was given, as the scrub
/// fixtures' sealer does.
#[derive(Debug)]
struct Sealer;

impl SegmentSealer for Sealer {
    fn seal(&self, request: &SegmentSealRequest) -> Result<SealedSegment, String> {
        let file = std::fs::read(&request.segment_path).map_err(|e| e.to_string())?;
        let digest =
            maos_tlog::receipt::hex(ring::digest::digest(&ring::digest::SHA256, &file).as_ref());
        let manifest = serde_json::to_vec(&serde_json::json!({
            "schema_version": "maos.audit-segment.v1",
            "seq": request.seq,
            "file": request.file_name,
            "file_sha256": digest,
        }))
        .map_err(|e| e.to_string())?;
        let manifest_sha256 = maos_tlog::receipt::hex(
            ring::digest::digest(&ring::digest::SHA256, &manifest).as_ref(),
        );
        Ok(SealedSegment {
            manifest,
            manifest_sha256,
        })
    }
}

struct Fx {
    _dir: tempfile::TempDir,
    audit: PathBuf,
    db: PathBuf,
    log: TransparencyLogAdapter,
    key: Arc<Key>,
}

impl Fx {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("dir");
        let audit = dir.path().join("audit");
        std::fs::create_dir_all(&audit).expect("audit dir");
        let db = audit.join("transparency.sqlite");
        let log = TransparencyLogAdapter::open(&db, 1).expect("log");
        log.install_segment_sealer(Arc::new(Sealer))
            .expect("sealer");
        let key = Arc::new(Key {
            pair: Ed25519KeyPair::from_seed_unchecked(&[0x36; 32]).expect("seed"),
            available: AtomicBool::new(true),
            dir: audit.clone(),
        });
        Self {
            _dir: dir,
            audit,
            db,
            log,
            key,
        }
    }

    /// `n` rows through the adapter's own append path.
    fn append(&self, n: usize) {
        for i in 0..n {
            let _ = self.log.insert_frame_event(
                FrameKind::TelemetryEvent,
                0,
                None,
                "test.row",
                format!("row {i}").as_bytes(),
                FrameOrigin::Kernel,
            );
        }
    }

    /// `n` rows in one transaction, for a log too big to append one by one.
    fn bulk(&self, n: i64) {
        self.bulk_payload(n, 2);
    }

    /// As [`Self::bulk`], with a payload of `bytes` bytes a row.
    fn bulk_payload(&self, n: i64, bytes: usize) {
        let conn = open_log_connection(&self.db, LogRole::Segment).expect("writer");
        let first: i64 = conn
            .query_row(
                "SELECT coalesce(max(rowid), 0) + 1 FROM transparency_log",
                [],
                |r| r.get(0),
            )
            .expect("next id");
        conn.execute_batch("BEGIN").expect("begin");
        for id in first..first + n {
            conn.execute(
                "INSERT INTO transparency_log (rowid, frame_id, timestamp_ns, spirit_pid,
                     boot_nonce, kind, intent, payload_redacted, origin)
                 VALUES (?1, randomblob(16), ?1, 1, 1, 4, 'test.bulk', zeroblob(?2), 1)",
                rusqlite::params![id, i64::try_from(bytes).expect("size")],
            )
            .expect("row");
        }
        conn.execute_batch("COMMIT").expect("commit");
    }

    fn rotate(&self, through: i64) {
        match self.log.rotate_through(through, i64::MAX).expect("rotate") {
            RotationOutcome::Sealed(_) => {}
            other => panic!("expected a sealed segment, got {other:?}"),
        }
    }

    fn start(&self, mode: EvidenceMode) -> EvidenceStart {
        self.log
            .start_evidence(mode, Arc::clone(&self.key) as _, &|| Ok(()))
            .expect("start")
    }

    fn reader(&self) -> Connection {
        open_log_connection(&self.db, LogRole::ReadOnly).expect("reader")
    }

    fn count(&self, sql: &str) -> i64 {
        self.reader()
            .query_row(sql, [], |r| r.get(0))
            .expect("count")
    }

    fn state(&self) -> TreeState {
        read_state(&self.reader()).expect("state").expect("active")
    }

    fn file(&self) -> signer_state::SignerState {
        match signer_state::read(&self.audit) {
            ReadOutcome::State(state) => state,
            other => panic!("{other:?}"),
        }
    }

    /// The root of the tree over every row of every file up to `leafed_through_id`, from the
    /// salts the store holds: what a verifier recomputes, with no help from the cycle.
    fn independent_root(&self) -> [u8; 32] {
        let through = self.state().leafed_through_id;
        let mut files: Vec<PathBuf> = self
            .log
            .segment_registry()
            .expect("registry")
            .iter()
            .filter(|s| s.expired_at_ns.is_none())
            .map(|s| self.log.segments_dir().expect("dir").join(s.file_name()))
            .collect();
        files.push(self.db.clone());
        let mut rows: Vec<RawRow> = files
            .iter()
            .flat_map(|file| rows_of(&open_log_connection(file, LogRole::ReadOnly).expect("file")))
            .filter(|row| row.insertion_id() <= through)
            .collect();
        rows.sort_by_key(RawRow::insertion_id);
        let reader = self.reader();
        let mut frontier = Frontier::new();
        for row in rows {
            let salt: Vec<u8> = reader
                .query_row(
                    "SELECT salt FROM tlog_salt WHERE insertion_id = ?1",
                    [row.insertion_id()],
                    |r| r.get(0),
                )
                .expect("a salt");
            let salt: [u8; 16] = salt.as_slice().try_into().expect("16 bytes");
            frontier.append_leaf(row.leaf(&row.commitment(&salt)));
        }
        frontier.root()
    }
}

fn rows_of(conn: &Connection) -> Vec<RawRow> {
    let mut statement = conn
        .prepare(
            "SELECT rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, kind, origin,
                    from_spirit_id, to_spirit_id, capability_token, intent, correlation_id,
                    payload_redacted FROM transparency_log ORDER BY rowid",
        )
        .expect("prepare");
    let mut found = statement.query([]).expect("query");
    let mut out = Vec::new();
    while let Some(row) = found.next().expect("next") {
        let value = |i: usize| row.get_ref(i).map(Value::from).expect("column");
        let clear = ClearColumns {
            frame_id: value(1),
            timestamp_ns: value(2),
            spirit_pid: value(3),
            boot_nonce: value(4),
            kind: value(5),
            origin: value(6),
        };
        let committed = CommittedColumns {
            from_spirit_id: value(7),
            to_spirit_id: value(8),
            capability_token: value(9),
            intent: value(10),
            correlation_id: value(11),
            payload_redacted: value(12),
        };
        out.push(RawRow::encode(row.get(0).expect("id"), &clear, &committed).expect("encode"));
    }
    out
}
