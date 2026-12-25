//! Tests of story 36.2-B2: expiry that verifies against a signed root before it deletes. The
//! fixtures build an adapter over real files, a tree store activated through `maos_tlog`, a real
//! Ed25519 evidence key and a real cycle over the adapter's rows, so every claim is checked against
//! leaves the cycle computed and not against a mock. A kill is a hook that stops the pass at a named
//! step with nothing cleaned up; the next adapter on the same files is what a restarted Host sees.

use super::expiry::{set_hook, Step};
use super::*;
use maos_tlog::testkit::{ManualClock, LOG_ID};
use maos_tlog::{
    create_tables, insert_state, mark_backfill_done, read_state, ClearColumns, CommittedColumns,
    CycleError, CycleHost, Cycler, Hash, KeySignature, OsSalts, Purpose, RawRow, RawWindow,
    SignedHead, Signer, Value,
};
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

mod child;
mod machine;
mod proof;
mod review;
mod since;
/// Far enough past the rows (November 2023) that every segment is older than `KEEP`.
pub(super) const NOW: u64 = 1_800_000_000_000_000_000;
pub(super) const KEEP: u64 = 184;
pub(super) const PRINCIPAL: &str = "principal-9b4c@example.org";

/// An Ed25519 evidence key that can be taken away.
pub(super) struct TestSigner {
    pair: Ed25519KeyPair,
    pub available: AtomicBool,
    /// Sign with a signature that does not verify.
    pub garbage: AtomicBool,
}

impl TestSigner {
    pub fn new(seed: u8) -> Arc<Self> {
        Arc::new(Self {
            pair: Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).expect("seed"),
            available: AtomicBool::new(true),
            garbage: AtomicBool::new(false),
        })
    }

    pub fn public(&self) -> [u8; 32] {
        self.pair
            .public_key()
            .as_ref()
            .try_into()
            .expect("32 bytes")
    }
}

impl Signer for TestSigner {
    fn sign(&self, _purpose: Purpose<'_>, message: &[u8]) -> Result<Vec<KeySignature>, String> {
        if !self.available.load(Ordering::SeqCst) {
            return Err("the evidence key was removed".into());
        }
        let mut signature: [u8; 64] = self
            .pair
            .sign(message)
            .as_ref()
            .try_into()
            .expect("64 bytes");
        if self.garbage.load(Ordering::SeqCst) {
            signature[0] ^= 1;
        }
        Ok(vec![KeySignature {
            public_key: self.public(),
            signature,
        }])
    }

    fn persist_state(&self, _head: &SignedHead<'_>) -> Result<(), String> {
        Ok(())
    }
}

/// A sealer whose manifests carry a marker its `verify_manifest` looks for: a manifest whose
/// signature does not verify is one without the marker.
#[derive(Debug)]
pub(super) struct TestSealer {
    pub reject: AtomicBool,
    /// Seal manifests that name another first id than the registry does.
    pub misname: AtomicBool,
}

impl TestSealer {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            reject: AtomicBool::new(false),
            misname: AtomicBool::new(false),
        })
    }
}

impl SegmentSealer for TestSealer {
    fn seal(&self, request: &SegmentSealRequest) -> Result<SealedSegment, String> {
        let file = std::fs::read(&request.segment_path).map_err(|e| e.to_string())?;
        let manifest = serde_json::to_vec(&serde_json::json!({
            "schema_version": "maos.audit-segment.v1",
            "seq": request.seq,
            "file": request.file_name,
            "file_sha256": sha256_hex(&file),
            "after_rowid": request.after_rowid,
            "first_rowid": request.first_rowid + i64::from(self.misname.load(Ordering::SeqCst)),
            "last_rowid": request.last_rowid,
            "row_count": request.row_count,
            "test_signature": "valid",
        }))
        .map_err(|e| e.to_string())?;
        let manifest_sha256 = sha256_hex(&manifest);
        Ok(SealedSegment {
            manifest,
            manifest_sha256,
        })
    }

    fn verify_manifest(&self, manifest: &[u8]) -> Result<(), String> {
        let value: serde_json::Value =
            serde_json::from_slice(manifest).map_err(|e| e.to_string())?;
        if self.reject.load(Ordering::SeqCst) || value["test_signature"] != "valid" {
            return Err("the manifest signature does not verify".into());
        }
        Ok(())
    }
}

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    maos_tlog::receipt::hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

pub(super) fn open_adapter(db: &Path, global: Option<&Path>) -> TransparencyLogAdapter {
    TransparencyLogAdapter::open_with_global_legal_holds(db, global.unwrap_or(db), 7).expect("open")
}

/// Clears the thread's hook when a test ends, even by a failed assertion.
pub(super) struct HookGuard;

impl HookGuard {
    /// Stop the pass at `step`, as a kill would.
    pub fn stop_at(step: Step) -> Self {
        set_hook(Some(Box::new(move |_, at| at == step)));
        Self
    }

    pub fn on(hook: impl FnMut(&TransparencyLogAdapter, Step) -> bool + 'static) -> Self {
        set_hook(Some(Box::new(hook)));
        Self
    }
}

impl Drop for HookGuard {
    fn drop(&mut self) {
        set_hook(None);
    }
}

pub(super) struct Fx {
    pub dir: tempfile::TempDir,
    pub db: std::path::PathBuf,
    pub log: TransparencyLogAdapter,
    pub signer: Arc<TestSigner>,
    pub sealer: Arc<TestSealer>,
    pub next: std::cell::Cell<u32>,
    /// The global hold store when the holds live in a file of their own.
    pub global: Option<std::path::PathBuf>,
}

impl Fx {
    /// A file-backed log with a sealer, no tree store and no evidence key.
    pub fn dormant() -> Self {
        Self::build(false)
    }

    /// As [`Self::dormant`], with the legal holds in an attached global store.
    pub fn build(with_global: bool) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = dir.path().join("transparency.sqlite");
        let global = with_global.then(|| dir.path().join("global.sqlite"));
        let log = open_adapter(&db, global.as_deref());
        let sealer = TestSealer::new();
        log.install_segment_sealer(sealer.clone()).expect("sealer");
        Self {
            dir,
            db,
            log,
            signer: TestSigner::new(5),
            sealer,
            next: std::cell::Cell::new(1),
            global,
        }
    }

    /// An activated tree store (backfill done) and the evidence key installed.
    pub fn active() -> Self {
        Self::active_with(false)
    }

    pub fn active_with(with_global: bool) -> Self {
        let fx = Self::build(with_global);
        fx.activate();
        fx.log
            .install_evidence_signer(fx.signer.clone())
            .expect("signer");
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

    /// Append `count` rows, each with its own frame id and a payload that names `PRINCIPAL` when
    /// `with_principal` holds for its number.
    pub fn put(&self, count: u32, with_principal: impl Fn(u32) -> bool) {
        let mut inner = self.log.inner.lock();
        let tx = inner.conn.transaction().expect("transaction");
        for _ in 0..count {
            let n = self.next.get();
            self.next.set(n + 1);
            let mut frame_id = [0xEE; 16];
            frame_id[12..].copy_from_slice(&n.to_be_bytes());
            let payload = if with_principal(n) {
                format!("row {n} names {PRINCIPAL}")
            } else {
                format!("row {n}")
            };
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
                    frame_id.as_slice(),
                    1_700_000_000_000_000_000_i64 + at,
                    7_i64,
                    format!("from-{n}"),
                    format!("to-{n}"),
                    42_i64,
                    Some(vec![n as u8; 32]),
                    3_i64,
                    format!("intent.{n}"),
                    Some(format!("correlation-{n}")),
                    payload.into_bytes(),
                    1_i64,
                ],
            )
            .expect("insert row");
        }
        tx.commit().expect("commit");
    }

    pub fn plain(&self, count: u32) {
        self.put(count, |_| false);
    }

    pub fn reader(&self) -> Connection {
        open_log_connection(&self.db, LogRole::ReadOnly).expect("reader")
    }

    pub fn count(&self, sql: &str) -> i64 {
        self.reader()
            .query_row(sql, [], |r| r.get(0))
            .expect("count")
    }

    /// Seal every live row up to `through` into a segment.
    pub fn rotate(&self, through: i64) {
        match self.log.rotate_through(through, i64::MAX).expect("rotate") {
            RotationOutcome::Sealed(_) => {}
            other => panic!("expected a sealed segment, got {other:?}"),
        }
    }

    /// One cycle over every row: leaf them and sign a head.
    pub fn cycle(&self) {
        let mut host = AdapterHost::new(self);
        let clock = ManualClock::new();
        Cycler::new()
            .run(&mut host, &*self.signer, &*clock, &mut OsSalts)
            .expect("cycle");
    }

    pub fn expire(&self) -> Result<Vec<u64>, RotationError> {
        self.log.expire_segments(KEEP, NOW)
    }

    pub fn report(&self) -> ExpiryReport {
        self.log
            .expire_segments_report(KEEP, NOW)
            .expect("an expiry pass")
    }

    pub fn segments_dir(&self) -> std::path::PathBuf {
        self.log.segments_dir.clone().expect("segments dir")
    }

    pub fn segment_file_exists(&self, seq: u64) -> bool {
        self.segments_dir()
            .join(format!("{seq:010}.sqlite"))
            .exists()
    }

    pub fn source_manifest(&self, seq: u64) -> std::path::PathBuf {
        self.segments_dir().join(format!("{seq:010}.manifest.json"))
    }

    pub fn archive(&self, seq: u64) -> std::path::PathBuf {
        self.segments_dir()
            .join("expired")
            .join(format!("{seq:010}.manifest.json"))
    }

    pub fn state_of(&self, seq: i64) -> Option<String> {
        self.reader()
            .query_row(
                "SELECT state FROM tlog_expired WHERE seq = ?1",
                [seq],
                |r| r.get(0),
            )
            .ok()
    }

    pub fn journal_rows(&self) -> i64 {
        self.count("SELECT count(*) FROM transparency_log WHERE intent = 'audit.segment.expired'")
    }

    /// The same files under a restarted Host: a new adapter, the sealer and the key installed.
    pub fn restart(self) -> Self {
        let Fx {
            dir,
            db,
            log,
            signer,
            sealer,
            next,
            global,
        } = self;
        drop(log);
        let log = open_adapter(&db, global.as_deref());
        log.install_segment_sealer(sealer.clone()).expect("sealer");
        log.install_evidence_signer(signer.clone()).expect("signer");
        Self {
            dir,
            db,
            log,
            signer,
            sealer,
            next,
            global,
        }
    }

    /// Every leaf of the tree as the rows and salts stand NOW, in leaf order (call it before an
    /// expiry deletes any salt).
    pub fn all_leaves(&self) -> Vec<Hash> {
        let conn = self.reader();
        let mut host = AdapterHost::new(self);
        let rows = host
            .read_window(0, i64::MAX, usize::MAX / 2)
            .expect("read")
            .rows;
        rows.iter()
            .map(|row| {
                let salt: Vec<u8> = conn
                    .query_row(
                        "SELECT salt FROM tlog_salt WHERE insertion_id = ?1",
                        [row.insertion_id()],
                        |r| r.get(0),
                    )
                    .expect("a salt");
                row.leaf(&row.commitment(&salt.as_slice().try_into().expect("16 bytes")))
            })
            .collect()
    }

    /// A kill test's invariant: every row of segment `seq` is still readable, or a receipt, nodes
    /// and the archived manifest stand for it.
    pub fn assert_range_unbroken(&self, seq: u64) {
        if self.segment_file_exists(seq) {
            return;
        }
        let reader = self.reader();
        let (state, has_nodes): (String, bool) = reader
            .query_row(
                "SELECT state, nodes IS NOT NULL AND receipt IS NOT NULL FROM tlog_expired WHERE seq = ?1",
                [seq as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("the segment file is gone, so an expiry row must say why");
        assert!(
            has_nodes,
            "the file is gone in state {state} without nodes and a receipt"
        );
        assert!(
            self.archive(seq).exists(),
            "the file is gone in state {state} without the archived manifest"
        );
    }
}

/// The cycle's host over the adapter's own files: sealed segments and the live log.
pub(super) struct AdapterHost<'a> {
    fx: &'a Fx,
    reader: Connection,
    writer: Connection,
}

impl<'a> AdapterHost<'a> {
    pub fn new(fx: &'a Fx) -> Self {
        Self {
            fx,
            reader: open_log_connection(&fx.db, LogRole::ReadOnly).expect("reader"),
            writer: open_log_connection(&fx.db, LogRole::Segment).expect("writer"),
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
        let dir = self.fx.segments_dir();
        for segment in self
            .fx
            .log
            .segment_registry()
            .map_err(|e| CycleError::Host(e.to_string()))?
            .into_iter()
            .filter(|s| s.expired_at_ns.is_none())
        {
            let conn = open_log_connection(&dir.join(segment.file_name()), LogRole::ReadOnly)?;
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

/// Eleven rows: segment 1 holds ids 1 to 10, a head of size 3 lies inside it and a head of size 11
/// covers it. Most tests need a covering head, not a block.
pub(super) fn small() -> Fx {
    let fx = Fx::active();
    fx.plain(3);
    fx.cycle();
    fx.plain(8);
    fx.rotate(10);
    fx.cycle();
    fx
}

/// An aligned block of 1,024 rows with heads of size 3 and 1,024, sealed into segment 1, and 76
/// live rows with a head of 1,100 above it.
pub(super) fn one_block() -> Fx {
    let fx = Fx::active();
    fx.plain(3);
    fx.cycle();
    fx.plain(1021);
    fx.cycle();
    // Rotation never seals the newest row, so the rows after the block exist before it is sealed.
    fx.plain(76);
    fx.rotate(1024);
    fx.cycle();
    fx
}

pub(super) fn tree_state(fx: &Fx) -> maos_tlog::TreeState {
    read_state(&fx.reader()).expect("state").expect("active")
}
