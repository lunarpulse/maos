//! Tests of story 36.2-B: what a scrub leaves in the tree store and how a sealed scrub survives a
//! kill. The fixtures here build an adapter over real files, a tree store activated through
//! `maos_tlog`, a real Ed25519 evidence key and a real cycle over the adapter's rows, so every
//! claim is checked against the leaves the cycle computes and not against a mock.

use super::*;
use maos_tlog::testkit::{ManualClock, LOG_ID};
use maos_tlog::{
    create_tables, insert_state, mark_backfill_done, read_state, ClearColumns, CommittedColumns,
    CycleError, CycleHost, CycleReport, Cycler, Frontier, KeySignature, OsSalts, Purpose, RawRow,
    RawWindow, SignedHead, Signer, TreeState, Value,
};
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

mod bytes;
mod claims;
mod crash;
mod live;
mod locks;
mod readers;
mod review;
mod sealed;
mod verifier;

pub(super) const FROM: &str = "sentinel-from-7c1d";
pub(super) const TO: &str = "sentinel-to-52e9";
pub(super) const TOKEN: &[u8] = b"sentinel-token-a83b-0123456789ab";
pub(super) const INTENT: &str = "sentinel.intent.0f4e";
pub(super) const CORRELATION: &str = "sentinel-correlation-e1b6";
pub(super) const PAYLOAD: &str = "sentinel-payload-3d27";
pub(super) const PRINCIPAL: &str = "principal-9b4c@example.org";

/// An Ed25519 evidence key that can be taken away, and that can look at the database from a second
/// connection at the moment it is asked to sign a receipt.
pub(super) struct TestSigner {
    pair: Ed25519KeyPair,
    pub available: AtomicBool,
    /// Called inside `sign` for a receipt: where a test looks at what a second connection sees
    /// while the scrub transaction is still open.
    #[allow(clippy::type_complexity)]
    pub probe: Mutex<Option<Box<dyn Fn() + Send>>>,
}

impl TestSigner {
    pub fn new(seed: u8) -> Arc<Self> {
        Arc::new(Self {
            pair: Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).expect("seed"),
            available: AtomicBool::new(true),
            probe: Mutex::new(None),
        })
    }

    pub fn public(&self) -> [u8; 32] {
        self.pair
            .public_key()
            .as_ref()
            .try_into()
            .expect("32 bytes")
    }

    pub fn sign_bytes(&self, message: &[u8]) -> [u8; 64] {
        self.pair
            .sign(message)
            .as_ref()
            .try_into()
            .expect("64 bytes")
    }
}

impl Signer for TestSigner {
    fn sign(&self, purpose: Purpose<'_>, message: &[u8]) -> Result<Vec<KeySignature>, String> {
        if !self.available.load(Ordering::SeqCst) {
            return Err("the evidence key was removed".into());
        }
        if let Purpose::Receipt { kind } = purpose {
            assert!(message.starts_with(format!("maos.receipt.{kind}.v1\n").as_bytes()));
            if let Some(probe) = self.probe.lock().unwrap().as_ref() {
                probe();
            }
        }
        Ok(vec![KeySignature {
            public_key: self.public(),
            signature: self.sign_bytes(message),
        }])
    }

    fn persist_state(&self, _head: &SignedHead<'_>) -> Result<(), String> {
        Ok(())
    }
}

/// A sealer that signs nothing and writes a manifest naming the digest of the file it was handed,
/// as the real one does, so recovery's checks run against a manifest that means something.
#[derive(Debug)]
pub(super) struct TestSealer {
    pub fail: AtomicBool,
}

impl TestSealer {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            fail: AtomicBool::new(false),
        })
    }
}

impl SegmentSealer for TestSealer {
    fn seal(&self, request: &SegmentSealRequest) -> Result<SealedSegment, String> {
        if self.fail.load(Ordering::SeqCst) {
            return Err("the audit key was removed".into());
        }
        let file = std::fs::read(&request.segment_path).map_err(|e| e.to_string())?;
        let digest =
            maos_tlog::receipt::hex(ring::digest::digest(&ring::digest::SHA256, &file).as_ref());
        let manifest = serde_json::to_vec(&serde_json::json!({
            "schema_version": "maos.audit-segment.v1",
            "seq": request.seq,
            "file": request.file_name,
            "file_sha256": digest,
            "scrubbed_frame_ids": request.scrubbed_frame_ids,
            "supersedes": request.replaces_manifest.is_some(),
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

/// One row with a sentinel in every column a scrub rewrites.
#[derive(Clone)]
pub(super) struct Row {
    pub kind: i64,
    pub from: String,
    pub to: String,
    pub token: Option<Vec<u8>>,
    pub intent: String,
    pub correlation: Option<String>,
    pub payload: Vec<u8>,
    pub frame_id: [u8; 16],
    pub origin: i64,
}

impl Row {
    /// Row number `n` with every committed column set to a sentinel.
    pub fn sentinel(n: u8) -> Self {
        Self {
            kind: 3,
            from: format!("{FROM}-{n}"),
            to: format!("{TO}-{n}"),
            token: Some([TOKEN, &[n]].concat()),
            intent: format!("{INTENT}.{n}"),
            correlation: Some(format!("{CORRELATION}-{n}")),
            payload: format!("{PAYLOAD}-{n} names {PRINCIPAL}").into_bytes(),
            frame_id: [n; 16],
            origin: 1,
        }
    }

    /// A plain row with a frame id made from `n` and no principal in it, for bulk fixtures.
    pub fn numbered(n: u32) -> Self {
        let mut frame_id = [0xEE; 16];
        frame_id[12..].copy_from_slice(&n.to_be_bytes());
        Self {
            frame_id,
            payload: format!("filler {n}").into_bytes(),
            ..Self::sentinel(1)
        }
    }

    /// Written by the kernel, as the forget's own records are.
    pub fn kernel(mut self) -> Self {
        self.origin = FrameOrigin::Kernel as i64;
        self
    }

    pub fn kind(mut self, kind: i64) -> Self {
        self.kind = kind;
        self
    }

    pub fn payload(mut self, payload: &str) -> Self {
        self.payload = payload.as_bytes().to_vec();
        self
    }

    pub fn intent(mut self, intent: &str) -> Self {
        self.intent = intent.into();
        self
    }
}

/// What the five committed columns and the body hold now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stored {
    pub from: String,
    pub to: String,
    pub token: Option<Vec<u8>>,
    pub intent: String,
    pub correlation: Option<String>,
    pub payload: Vec<u8>,
}

pub(super) struct Fx {
    pub dir: tempfile::TempDir,
    pub db: std::path::PathBuf,
    pub log: TransparencyLogAdapter,
    /// The key the adapter was given. A test removes it with `available`.
    pub signer: Arc<TestSigner>,
    /// The same key for the cycle, which a test never takes away: it must leaf rows even while
    /// the adapter has no key.
    pub cycle_key: Arc<TestSigner>,
    pub sealer: Arc<TestSealer>,
}

pub(super) fn open_adapter(db: &Path) -> TransparencyLogAdapter {
    TransparencyLogAdapter::open_with_global_legal_holds(db, db, 7).expect("open")
}

impl Fx {
    /// A file-backed log with a sealer, no tree store and no evidence key installed.
    pub fn dormant() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = dir.path().join("transparency.sqlite");
        let log = open_adapter(&db);
        let sealer = TestSealer::new();
        log.install_segment_sealer(sealer.clone()).expect("sealer");
        Self {
            dir,
            db,
            log,
            signer: TestSigner::new(5),
            cycle_key: TestSigner::new(5),
            sealer,
        }
    }

    /// A log with an activated tree store and the evidence key installed.
    pub fn active() -> Self {
        let fx = Self::keyless_active();
        fx.log
            .install_evidence_signer(fx.signer.clone())
            .expect("signer");
        fx
    }

    /// An activated tree store and no evidence key.
    pub fn keyless_active() -> Self {
        let fx = Self::dormant();
        fx.activate();
        fx
    }

    pub fn activate(&self) {
        let inner = self.log.inner.lock();
        create_tables(&inner.conn).expect("tables");
        let high: i64 = inner
            .conn
            .query_row(
                "SELECT coalesce(max(rowid), 0) FROM transparency_log",
                [],
                |r| r.get(0),
            )
            .expect("high water");
        insert_state(&inner.conn, &LOG_ID, high).expect("state");
        mark_backfill_done(&inner.conn).expect("backfill");
    }

    /// Insert `row` as the append path would, with its columns exactly as given.
    pub fn put(&self, row: &Row) -> i64 {
        let inner = self.log.inner.lock();
        let at = inner
            .conn
            .query_row(
                "SELECT coalesce(max(rowid), 0) + 1 FROM transparency_log",
                [],
                |r| r.get::<_, i64>(0),
            )
            .expect("next id");
        inner
            .conn
            .execute(
                FRAME_ROW_INSERT_SQL,
                rusqlite::params![
                    row.frame_id.as_slice(),
                    1_700_000_000_000_000_000_i64 + at,
                    7_i64,
                    row.from,
                    row.to,
                    42_i64,
                    row.token.as_deref(),
                    row.kind,
                    row.intent,
                    row.correlation,
                    row.payload,
                    row.origin,
                ],
            )
            .expect("insert row");
        inner.conn.last_insert_rowid()
    }

    /// Many rows in one transaction.
    pub fn put_many(&self, rows: impl Iterator<Item = Row>) {
        let mut inner = self.log.inner.lock();
        let tx = inner.conn.transaction().expect("transaction");
        for row in rows {
            let at: i64 = tx
                .query_row(
                    "SELECT coalesce(max(rowid), 0) + 1 FROM transparency_log",
                    [],
                    |r| r.get(0),
                )
                .expect("next id");
            tx.execute(
                FRAME_ROW_INSERT_SQL,
                rusqlite::params![
                    row.frame_id.as_slice(),
                    1_700_000_000_000_000_000_i64 + at,
                    7_i64,
                    row.from,
                    row.to,
                    42_i64,
                    row.token.as_deref(),
                    row.kind,
                    row.intent,
                    row.correlation,
                    row.payload,
                    row.origin,
                ],
            )
            .expect("insert row");
        }
        tx.commit().expect("commit");
    }

    pub fn state(&self) -> TreeState {
        let inner = self.log.inner.lock();
        read_state(&inner.conn).expect("state").expect("active")
    }

    /// A second connection to the live file, for reading what a scrub left.
    pub fn reader(&self) -> Connection {
        open_log_connection(&self.db, LogRole::ReadOnly).expect("reader")
    }

    pub fn count(&self, sql: &str) -> i64 {
        self.reader()
            .query_row(sql, [], |r| r.get(0))
            .expect("count")
    }

    /// The row with `frame_id` in the live file or in any segment.
    pub fn stored(&self, frame_id: &[u8; 16]) -> Stored {
        let mut files = vec![self.db.clone()];
        if let Some(dir) = self.log.segments_dir.as_ref() {
            for segment in self.log.segment_registry().expect("registry") {
                files.push(dir.join(segment.file_name()));
            }
        }
        for file in files {
            let conn = open_log_connection(&file, LogRole::ReadOnly).expect("open");
            let found = conn.query_row(
                "SELECT from_spirit_id, to_spirit_id, capability_token, intent, correlation_id,
                        payload_redacted FROM transparency_log WHERE frame_id = ?1",
                [frame_id.as_slice()],
                |r| {
                    Ok(Stored {
                        from: r.get(0)?,
                        to: r.get(1)?,
                        token: r.get(2)?,
                        intent: r.get(3)?,
                        correlation: r.get(4)?,
                        payload: r.get(5)?,
                    })
                },
            );
            if let Ok(stored) = found {
                return stored;
            }
        }
        panic!("frame {frame_id:?} is in no file");
    }

    /// Seal every live row up to `through` into a segment.
    pub fn rotate(&self, through: i64) {
        match self.log.rotate_through(through, i64::MAX).expect("rotate") {
            RotationOutcome::Sealed(_) => {}
            other => panic!("expected a sealed segment, got {other:?}"),
        }
    }

    /// One cycle over every row: leaf them and sign a head.
    pub fn cycle(&self) -> CycleReport {
        self.cycle_with(|_| {})
    }

    /// A cycle whose host calls `after_read` between `read_window` and the install transaction.
    pub fn cycle_with(&self, after_read: impl FnMut(&Fx) + 'static) -> CycleReport {
        let mut host = AdapterHost::new(self, Box::new(after_read));
        let clock = ManualClock::new();
        Cycler::new()
            .run(&mut host, &*self.cycle_key, &*clock, &mut OsSalts)
            .expect("cycle")
    }

    /// The root of the tree recomputed from the rows as they are now: every leaf from the clear
    /// fields and the commitment (the salt while it exists, the shredded commitment after).
    pub fn recomputed_root(&self) -> [u8; 32] {
        let conn = self.reader();
        let mut frontier = Frontier::new();
        // Rows the cycle has not leafed yet (the markers a scrub appends) are not in the tree.
        let through = self.state().leafed_through_id;
        for raw in self
            .all_rows()
            .into_iter()
            .filter(|r| r.insertion_id() <= through)
        {
            let id = raw.insertion_id();
            let salt: Option<Vec<u8>> = conn
                .query_row(
                    "SELECT salt FROM tlog_salt WHERE insertion_id = ?1",
                    [id],
                    |r| r.get(0),
                )
                .ok();
            let pc: Vec<u8> = match salt {
                Some(salt) => raw
                    .commitment(&salt.as_slice().try_into().expect("16 bytes"))
                    .to_vec(),
                None => conn
                    .query_row(
                        "SELECT payload_commitment FROM tlog_shred WHERE insertion_id = ?1",
                        [id],
                        |r| r.get(0),
                    )
                    .expect("a leafed row has a salt or a commitment"),
            };
            frontier.append_leaf(raw.leaf(&pc.as_slice().try_into().expect("32 bytes")));
        }
        frontier.root()
    }

    /// Every row of the segments and the live file, in id order, as the cycle encodes it.
    pub fn all_rows(&self) -> Vec<RawRow> {
        let mut host = AdapterHost::new(self, Box::new(|_| {}));
        host.read_window(0, i64::MAX, usize::MAX / 2)
            .expect("read")
            .rows
    }

    /// The segment files and manifests, name and bytes.
    pub fn segment_files(&self) -> Vec<(String, Vec<u8>)> {
        let dir = self.log.segments_dir.clone().expect("segments dir");
        let mut out = Vec::new();
        if let Ok(read) = std::fs::read_dir(dir) {
            for entry in read.flatten() {
                out.push((
                    entry.file_name().to_string_lossy().into_owned(),
                    std::fs::read(entry.path()).expect("read"),
                ));
            }
        }
        out.sort();
        out
    }

    /// Every row of the live file with all its columns, for a byte-for-byte comparison.
    pub fn live_dump(&self) -> Vec<String> {
        let conn = self.reader();
        let mut statement = conn
            .prepare(
                "SELECT rowid, hex(frame_id), timestamp_ns, spirit_pid, from_spirit_id, to_spirit_id,
                        boot_nonce, hex(capability_token), kind, intent, correlation_id,
                        hex(payload_redacted), origin FROM transparency_log ORDER BY rowid",
            )
            .expect("prepare");
        let columns = statement.column_count();
        statement
            .query_map([], |row| {
                Ok((0..columns)
                    .map(|i| format!("{:?}", row.get_ref(i).expect("column")))
                    .collect::<Vec<_>>()
                    .join("|"))
            })
            .expect("query")
            .map(|r| r.expect("row"))
            .collect()
    }

    /// Reopen the files as a restarted Host: a new adapter, the sealer and the key installed again.
    pub fn restart(self) -> Self {
        self.restart_as(true, true)
    }

    /// As [`Self::restart`], with the sealer and the evidence key installed or not.
    pub fn restart_as(self, with_sealer: bool, with_signer: bool) -> Self {
        let Fx {
            dir,
            db,
            log,
            signer,
            cycle_key,
            sealer,
        } = self;
        drop(log);
        let log = open_adapter(&db);
        if with_sealer {
            log.install_segment_sealer(sealer.clone()).expect("sealer");
        }
        if with_signer {
            log.install_evidence_signer(signer.clone()).expect("signer");
        }
        Self {
            dir,
            db,
            log,
            signer,
            cycle_key,
            sealer,
        }
    }

    /// The scrub receipts of `insertion_id` as the store keeps them, oldest first: the whole
    /// `receipts.jsonl` line and its parsed body fields.
    pub fn receipts(
        &self,
        insertion_id: i64,
    ) -> Vec<(String, std::collections::BTreeMap<String, String>)> {
        let conn = self.reader();
        let mut statement = conn
            .prepare("SELECT body FROM tlog_receipt WHERE kind = 'scrub' AND key = ?1 ORDER BY seq")
            .expect("prepare");
        statement
            .query_map([insertion_id], |r| r.get::<_, String>(0))
            .expect("query")
            .map(|line| {
                let line = line.expect("line");
                let body = maos_tlog::receipt::body_of_line(&line).expect("body");
                let fields = body
                    .lines()
                    .skip(1)
                    .filter_map(|l| l.split_once('='))
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .collect();
                (line, fields)
            })
            .collect()
    }
}

/// The cycle's host over the adapter's own files: sealed segments and the live log, one
/// connection to read and one to write, never the adapter's mutex.
pub(super) struct AdapterHost<'a> {
    fx: &'a Fx,
    reader: Connection,
    writer: Connection,
    after_read: Box<dyn FnMut(&Fx)>,
}

impl<'a> AdapterHost<'a> {
    pub fn new(fx: &'a Fx, after_read: Box<dyn FnMut(&Fx)>) -> Self {
        Self {
            fx,
            reader: open_log_connection(&fx.db, LogRole::ReadOnly).expect("reader"),
            writer: open_log_connection(&fx.db, LogRole::Segment).expect("writer"),
            after_read,
        }
    }
}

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

const ROW_COLUMNS: &str = "rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, kind, origin,
    from_spirit_id, to_spirit_id, capability_token, intent, correlation_id, payload_redacted";

impl CycleHost for AdapterHost<'_> {
    fn target_id(&mut self) -> Result<i64, CycleError> {
        let live: i64 = self.reader.query_row(
            "SELECT coalesce(max(rowid), 0) FROM transparency_log",
            [],
            |r| r.get(0),
        )?;
        let sealed = self
            .fx
            .log
            .segment_registry()
            .map_err(|e| CycleError::Host(e.to_string()))?
            .iter()
            .map(|s| s.last_rowid)
            .max()
            .unwrap_or(0);
        Ok(live.max(sealed))
    }

    fn read_window(
        &mut self,
        after_id: i64,
        target_id: i64,
        max_rows: usize,
    ) -> Result<RawWindow, CycleError> {
        let mut rows: Vec<RawRow> = Vec::new();
        let mut files = Vec::new();
        if let Some(dir) = self.fx.log.segments_dir.as_ref() {
            for segment in self
                .fx
                .log
                .segment_registry()
                .map_err(|e| CycleError::Host(e.to_string()))?
            {
                files.push(dir.join(segment.file_name()));
            }
        }
        for file in files {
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
        (self.after_read)(self.fx);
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

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    maos_tlog::receipt::hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

/// The scrub of `frame_id` through the one public entry a hook uses.
pub(super) fn scrub(fx: &Fx, frame_id: &[u8; 16], kind: i64) {
    fx.log
        .scrub_frame_body(*frame_id, kind, "gdpr-forget")
        .expect("scrub");
}
