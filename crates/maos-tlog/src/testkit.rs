//! Test support: a host over a temporary SQLite file: a live `transparency_log`, a `sealed_log` standing for
//! the rows of sealed segments, an injected clock and hooks to interleave a writer.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

use crate::{
    create_tables, insert_state, ClearColumns, Clock, CommittedColumns, CycleError, CycleHost,
    ExpiredRange, Hash, KeySignature, Purpose, RawRow, RawWindow, Salt, SaltSource, SignedHead,
    Signer, Value,
};

pub const LOG_ID: [u8; 16] = [
    0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff,
];

const LOG_TABLE: &str = "(
    frame_id BLOB NOT NULL PRIMARY KEY, timestamp_ns INTEGER NOT NULL, spirit_pid INTEGER NOT NULL,
    from_spirit_id TEXT NOT NULL DEFAULT '', to_spirit_id TEXT NOT NULL DEFAULT '',
    boot_nonce INTEGER NOT NULL, capability_token BLOB, kind INTEGER NOT NULL,
    intent TEXT NOT NULL, correlation_id TEXT, payload_redacted BLOB NOT NULL,
    origin INTEGER NOT NULL)";

/// Whether a value deleted through `conn` leaves no copy in the bytes of `file`, the database
/// `schema` of the connection lives in. This is the behaviour `secure_delete` buys and the way the
/// workspace tests a connection for it: it writes a probe value to a scratch table, shows the value
/// in the file, deletes it, truncates the WAL and scans the file again. Panics when the probe never
/// reached the file (then the answer would mean nothing).
pub fn delete_leaves_no_remnant(conn: &Connection, schema: &str, file: &std::path::Path) -> bool {
    const PROBE: &[u8] = b"SECURE-DELETE-PROBE-0123456789-abcdefghijklmnopqrstuvwxyz-ABCDEFGHIJ";
    let has = |bytes: &[u8]| bytes.windows(PROBE.len()).any(|w| w == PROBE);
    let checkpoint = format!("PRAGMA {schema}.wal_checkpoint(TRUNCATE);");
    conn.execute_batch(&format!(
        "CREATE TABLE {schema}.maos_delete_probe(id INTEGER PRIMARY KEY, body BLOB);"
    ))
    .expect("create the probe table");
    conn.execute(
        &format!("INSERT INTO {schema}.maos_delete_probe(body) VALUES (?1)"),
        [PROBE],
    )
    .expect("insert the probe");
    conn.execute_batch(&checkpoint).expect("checkpoint");
    assert!(
        has(&std::fs::read(file).expect("read the database file")),
        "the probe never reached {}",
        file.display()
    );
    conn.execute_batch(&format!("DELETE FROM {schema}.maos_delete_probe;"))
        .expect("delete the probe");
    conn.execute_batch(&checkpoint).expect("checkpoint");
    let gone = !has(&std::fs::read(file).expect("read the database file"));
    conn.execute_batch(&format!("DROP TABLE {schema}.maos_delete_probe;"))
        .expect("drop the probe table");
    gone
}

pub struct ManualClock {
    now: Cell<Duration>,
    pub sleeps: RefCell<Vec<Duration>>,
}

impl ManualClock {
    pub fn new() -> Rc<Self> {
        Rc::new(Self {
            now: Cell::new(Duration::from_secs(1000)),
            sleeps: RefCell::new(Vec::new()),
        })
    }

    pub fn advance(&self, by: Duration) {
        self.now.set(self.now.get() + by);
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Duration {
        self.now.get()
    }

    fn sleep(&self, duration: Duration) {
        self.sleeps.borrow_mut().push(duration);
        self.advance(duration);
    }

    fn unix_nanos(&self) -> i64 {
        1_700_000_000_000_000_000 + i64::try_from(self.now.get().as_nanos()).unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// A window read began.
    ReadStart(Duration),
    /// A write returned (a window transaction or a head).
    WriteEnd(Duration),
}

pub type Hook = Box<dyn FnMut(&Connection)>;

pub struct TestHost {
    pub dir: TempDir,
    pub writer: Connection,
    pub reader: Connection,
    pub clock: Rc<ManualClock>,
    pub read_cost: Duration,
    pub write_cost: Duration,
    pub expired: Vec<ExpiredRange>,
    pub events: Vec<Event>,
    /// The `after_id` of every window read, in order.
    pub reads: Vec<i64>,
    /// Fail (as a killed process would) every read after this many.
    pub fail_reads_after: Option<usize>,
    /// Runs on the writer connection after a window was read and before it is installed.
    pub after_read: Option<Hook>,
    /// True while the adapter's mutex and a write transaction would be held.
    pub in_write: Rc<Cell<bool>>,
}

fn open(path: &PathBuf) -> Connection {
    let conn = Connection::open(path).expect("open");
    conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get::<_, String>(0))
        .expect("wal");
    conn.busy_timeout(Duration::from_secs(5)).expect("busy");
    conn
}

impl TestHost {
    /// A dormant database: the log tables only.
    pub fn dormant() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("log.sqlite");
        let writer = open(&path);
        writer
            .execute_batch(&format!(
                "CREATE TABLE transparency_log {LOG_TABLE}; CREATE TABLE sealed_log {LOG_TABLE};"
            ))
            .expect("log tables");
        let reader = open(&path);
        Self {
            dir,
            writer,
            reader,
            clock: ManualClock::new(),
            read_cost: Duration::ZERO,
            write_cost: Duration::ZERO,
            expired: Vec::new(),
            events: Vec::new(),
            reads: Vec::new(),
            fail_reads_after: None,
            after_read: None,
            in_write: Rc::new(Cell::new(false)),
        }
    }

    /// An activated database with rows `1..=rows` and the given backfill target.
    pub fn active(rows: i64, backfill_target_id: i64) -> Self {
        let host = Self::dormant();
        host.insert_rows("transparency_log", 1..=rows);
        host.activate(backfill_target_id);
        host
    }

    pub fn path(&self) -> PathBuf {
        self.dir.path().join("log.sqlite")
    }

    pub fn activate(&self, backfill_target_id: i64) {
        create_tables(&self.writer).expect("tables");
        insert_state(&self.writer, &LOG_ID, backfill_target_id).expect("state");
    }

    pub fn insert_rows(&self, table: &str, ids: impl Iterator<Item = i64>) {
        self.writer.execute_batch("BEGIN").expect("begin");
        for id in ids {
            self.insert_row(table, id, &format!("payload {id}"));
        }
        self.writer.execute_batch("COMMIT").expect("commit");
    }

    pub fn insert_row(&self, table: &str, id: i64, payload: &str) {
        let mut frame_id = [0u8; 16];
        frame_id[8..].copy_from_slice(&id.to_be_bytes());
        self.writer
            .execute(
                &format!(
                    "INSERT INTO {table} (rowid, frame_id, timestamp_ns, spirit_pid, from_spirit_id,
                         to_spirit_id, boot_nonce, capability_token, kind, intent, correlation_id,
                         payload_redacted, origin)
                     VALUES (?1, ?2, ?3, 7, 'alpha', 'beta', 42, NULL, 3, 'task.run', NULL, ?4, 1)"
                ),
                params![
                    id,
                    &frame_id[..],
                    1_700_000_000_000_000_000_i64 + id,
                    payload.as_bytes()
                ],
            )
            .expect("insert row");
    }

    pub fn state(&self) -> crate::TreeState {
        crate::read_state(&self.writer)
            .expect("read")
            .expect("state row")
    }

    pub fn checkpoint_sizes(&self) -> Vec<i64> {
        let mut stmt = self
            .writer
            .prepare("SELECT size FROM tlog_checkpoint ORDER BY size")
            .expect("prepare");
        stmt.query_map([], |r| r.get(0))
            .expect("query")
            .map(|r| r.expect("row"))
            .collect()
    }

    pub fn count(&self, table: &str) -> i64 {
        self.writer
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .expect("count")
    }

    /// Every row of both log tables as the cycle encodes it, in id order, with the salt the store
    /// holds for it (if any).
    pub fn rows_with_salts(&self) -> Vec<(RawRow, Option<Salt>)> {
        let mut out = Vec::new();
        let mut stmt = self
            .writer
            .prepare(
                "SELECT rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, kind, origin,
                        from_spirit_id, to_spirit_id, capability_token, intent, correlation_id,
                        payload_redacted FROM sealed_log
                 UNION ALL
                 SELECT rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, kind, origin,
                        from_spirit_id, to_spirit_id, capability_token, intent, correlation_id,
                        payload_redacted FROM transparency_log ORDER BY 1",
            )
            .expect("prepare");
        let mut rows = stmt.query([]).expect("query");
        while let Some(row) = rows.next().expect("next") {
            let raw = encode(row).expect("encode");
            let salt: Option<Vec<u8>> = self
                .writer
                .query_row(
                    "SELECT salt FROM tlog_salt WHERE insertion_id = ?1",
                    [raw.insertion_id()],
                    |r| r.get(0),
                )
                .ok();
            out.push((
                raw,
                salt.map(|s| Salt::try_from(s.as_slice()).expect("16 bytes")),
            ));
        }
        out
    }
}

fn val<'a>(row: &'a rusqlite::Row<'_>, i: usize) -> Result<Value<'a>, rusqlite::Error> {
    Ok(row.get_ref(i)?.into())
}

fn encode(row: &rusqlite::Row<'_>) -> Result<RawRow, CycleError> {
    let value = |i: usize| val(row, i);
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

impl CycleHost for TestHost {
    fn target_id(&mut self) -> Result<i64, CycleError> {
        let live: i64 = self.reader.query_row(
            "SELECT max(coalesce((SELECT max(rowid) FROM transparency_log), 0),
                        coalesce((SELECT max(rowid) FROM sealed_log), 0))",
            [],
            |r| r.get(0),
        )?;
        Ok(self.expired.iter().map(|r| r.last_id).fold(live, i64::max))
    }

    fn read_window(
        &mut self,
        after_id: i64,
        target_id: i64,
        max_rows: usize,
    ) -> Result<RawWindow, CycleError> {
        if self.fail_reads_after.is_some_and(|n| self.reads.len() >= n) {
            return Err(CycleError::Host("killed".into()));
        }
        self.reads.push(after_id);
        self.events.push(Event::ReadStart(self.clock.now()));
        let mut rows = Vec::new();
        {
            let mut stmt = self.reader.prepare(
                "SELECT rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, kind, origin,
                        from_spirit_id, to_spirit_id, capability_token, intent, correlation_id,
                        payload_redacted FROM sealed_log WHERE rowid > ?1 AND rowid <= ?2
                 UNION ALL
                 SELECT rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, kind, origin,
                        from_spirit_id, to_spirit_id, capability_token, intent, correlation_id,
                        payload_redacted FROM transparency_log WHERE rowid > ?1 AND rowid <= ?2
                 ORDER BY 1 LIMIT ?3",
            )?;
            let mut found = stmt.query(params![after_id, target_id, max_rows as i64])?;
            while let Some(row) = found.next()? {
                rows.push(encode(row)?);
            }
        }
        let last_row = rows.last().map_or(after_id, RawRow::insertion_id);
        let bound = if rows.len() == max_rows {
            last_row
        } else {
            target_id
        };
        let expired: Vec<ExpiredRange> = self
            .expired
            .iter()
            .filter(|r| r.first_id > after_id && r.last_id <= bound)
            .copied()
            .collect();
        let last_id = expired.iter().map(|r| r.last_id).fold(last_row, i64::max);
        self.clock.advance(self.read_cost);
        if let Some(hook) = self.after_read.as_mut() {
            hook(&self.writer);
        }
        Ok(RawWindow {
            rows,
            expired,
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
        self.in_write.set(true);
        let result = f(&mut self.writer);
        self.in_write.set(false);
        self.clock.advance(self.write_cost);
        self.events.push(Event::WriteEnd(self.clock.now()));
        result
    }
}

/// The rows of both log tables by insertion id: the row reader of a [`crate::StoreLeaves`] over a
/// [`TestHost`]. Takes a connection (the host's `reader`), so a test can borrow the writer too.
pub struct HostRows<'a>(pub &'a Connection);

impl crate::RowsById for HostRows<'_> {
    fn rows_between(&self, first_id: i64, last_id: i64) -> Result<Vec<RawRow>, CycleError> {
        let mut stmt = self.0.prepare(
            "SELECT rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, kind, origin,
                    from_spirit_id, to_spirit_id, capability_token, intent, correlation_id,
                    payload_redacted FROM sealed_log WHERE rowid BETWEEN ?1 AND ?2
             UNION ALL
             SELECT rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, kind, origin,
                    from_spirit_id, to_spirit_id, capability_token, intent, correlation_id,
                    payload_redacted FROM transparency_log WHERE rowid BETWEEN ?1 AND ?2
             ORDER BY 1",
        )?;
        let mut found = stmt.query(params![first_id, last_id])?;
        let mut rows = Vec::new();
        while let Some(row) = found.next()? {
            rows.push(encode(row)?);
        }
        Ok(rows)
    }
}

/// Salts that count up, so a salt reused from the store is told from a fresh one.
pub struct SeqSalts {
    pub next: u64,
    pub in_write: Rc<Cell<bool>>,
    pub violations: Rc<Cell<u32>>,
}

impl SeqSalts {
    pub fn new(start: u64, host: &TestHost) -> Self {
        Self {
            next: start,
            in_write: host.in_write.clone(),
            violations: Rc::new(Cell::new(0)),
        }
    }
}

impl SaltSource for SeqSalts {
    fn fill(&mut self, salt: &mut Salt) -> Result<(), String> {
        if self.in_write.get() {
            self.violations.set(self.violations.get() + 1);
        }
        salt[..8].copy_from_slice(&self.next.to_be_bytes());
        salt[8..].copy_from_slice(&(!self.next).to_be_bytes());
        self.next += 1;
        Ok(())
    }
}

/// A signer that answers with a digest of the message and records what it was asked.
pub struct FakeSigner {
    pub db: PathBuf,
    pub in_write: Rc<Cell<bool>>,
    /// The text of every NOTE it was asked to sign.
    pub messages: RefCell<Vec<String>>,
    /// The body of every receipt it was asked to sign (the backfill receipt of a cycle).
    pub receipts: RefCell<Vec<String>>,
    pub persisted: RefCell<Vec<(u64, Hash)>>,
    pub violations: Cell<u32>,
}

impl FakeSigner {
    pub fn new(host: &TestHost) -> Self {
        Self {
            db: host.path(),
            in_write: host.in_write.clone(),
            messages: RefCell::new(Vec::new()),
            receipts: RefCell::new(Vec::new()),
            persisted: RefCell::new(Vec::new()),
            violations: Cell::new(0),
        }
    }
}

impl Signer for FakeSigner {
    fn sign(&self, purpose: Purpose<'_>, message: &[u8]) -> Result<Vec<KeySignature>, String> {
        let is_note = matches!(purpose, Purpose::Note { .. });
        let allowed = is_note || matches!(purpose, Purpose::Receipt { kind: "backfill" });
        if self.in_write.get() || !allowed {
            self.violations.set(self.violations.get() + 1);
        }
        let text = String::from_utf8_lossy(message).into_owned();
        if is_note {
            self.messages.borrow_mut().push(text);
        } else {
            self.receipts.borrow_mut().push(text);
        }
        let digest: Hash = Sha256::digest(message).into();
        let mut signature = [0u8; 64];
        signature[..32].copy_from_slice(&digest);
        signature[32..].copy_from_slice(&digest);
        Ok(vec![KeySignature {
            public_key: [9; 32],
            signature,
        }])
    }

    fn persist_state(&self, head: &SignedHead<'_>) -> Result<(), String> {
        // The head is already committed when the signer file is written.
        let conn = Connection::open(&self.db).map_err(|e| e.to_string())?;
        let stored: i64 = conn
            .query_row(
                "SELECT count(*) FROM tlog_checkpoint WHERE size = ?1",
                [i64::try_from(head.size).map_err(|e| e.to_string())?],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if stored != 1 || self.in_write.get() {
            self.violations.set(self.violations.get() + 1);
        }
        self.persisted.borrow_mut().push((head.size, *head.root));
        Ok(())
    }
}

/// The root an independent frontier computes over every row in the database (no gaps), with the
/// salts the store holds: the check that what was stored is what was hashed.
pub fn expected_root(host: &TestHost) -> Hash {
    let mut frontier = crate::Frontier::new();
    for (row, salt) in host.rows_with_salts() {
        let salt = salt.expect("a leafed row has a salt");
        frontier.append_leaf(row.leaf(&row.commitment(&salt)));
    }
    frontier.root()
}
