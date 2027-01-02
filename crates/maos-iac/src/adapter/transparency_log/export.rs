//! Story 36.3 — the evidence exporter (`evidence_bundle.export`, C-4 and C-10).
//!
//! [`TransparencyLogAdapter::export_evidence`] turns the store into a bundle a machine that is not
//! the Host can verify. The order is the contract's:
//!
//! 1. refuse while an erasure is open (a forget intent, a pending sealed operation);
//! 2. capture `mutation_epoch`, `registry_generation` and the target id;
//! 3. catch up and force a checkpoint, so the head is signed over every row committed at the start;
//! 4. verify that head with the Host's own check before anything is written;
//! 5. stream the rows, gap and range records, receipts and manifests in windows (a fresh short
//!    read transaction each, never one long snapshot), recomputing the root from what is shipped
//!    and comparing it with the head;
//! 6. write `<out>.partial` (mode 0600, registered so a dead exporter's file is found and removed),
//!    sign the index in private;
//! 7. only then take the erasure flock `tlog.erasure.lock` SHARED, after every adapter lock was
//!    released, re-read eligibility through a read-only connection (never through `inner`), and
//!    rename into the public name. A failed re-check discards the bundle, retries once, and ends
//!    in `evidence_export_raced_erasure`.
//!
//! No public file and no `.partial` remains after a refusal. A row with a `tlog_shred` entry is
//! read WITHOUT its five committed columns and ships as a `pc` record: the statement that reads it
//! does not name them.
//!
//! Memory is one window (at most 1,024 rows and [`WINDOW_BYTES_CAP`] payload bytes) plus the gap
//! and range records of the tree, which grow with the number of expired segments and holes, never
//! with the number of rows.

// maos-control: checkpoint_coverage

use std::collections::{BTreeMap, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use maos_tlog::bundle::{
    created_at, gap_record, pc_record, range_record, render_index, render_index_signature,
    salt_record, unreceipted_line, ustar_header, ustar_padding, Index, IndexMember, UstarError,
    MAX_ARCHIVE_MEMBER_BYTES,
};
use maos_tlog::erasure_lock::{self, Mode};
use maos_tlog::expiry::{decode_nodes, read_expired_index, read_expired_one, ExpiryState};
use maos_tlog::op::pending_ops;
use maos_tlog::partials::Registration;
use maos_tlog::receipt::{body_of_line, key_id, unhex};
use maos_tlog::since::{advertised_head, StoredCheckpoint};
use maos_tlog::witness_state::{witnesses, WitnessRow};

use super::witness::WitnessRefresh;

mod inclusion;
pub use inclusion::{InclusionProof, RowSelector};
use maos_tlog::{
    aligned_decomposition, read_state, ClearColumns, CommittedColumns, CycleError, Frontier, Gap,
    GapReason, Hash, LeafError, Purpose, RawRow, Salt, TreeState, Value,
};
use rusqlite::types::ValueRef;
use rusqlite::{params, Connection, OptionalExtension};

use super::checkpoint::high_water_on;
use super::rotation::read_registry;
use super::{
    open_log_connection, AuditError, EvidenceError, LogRole, SegmentRef, TransparencyLogAdapter,
    WINDOW_BYTES_CAP,
};

/// What the export says to the operator at its end (E36 `evidence_bundle.export.warning`).
pub const EXPORT_WARNING: &str = "a bundle contains the payloads, the salts and the five \
committed columns (from_spirit_id, to_spirit_id, capability_token, intent, correlation_id) of \
every row that has no shred entry, which includes a row that a dimensional scrub changed before a \
head covered it; among them are the forget rows: rows written before this change carry the \
forgotten principal's id (the kernel's principal.forget and principal.forget.held rows readable, \
its intent row as hex), in every later bundle, and rows written after it do not (they name the \
intent or the hold); the forget completion row, whose correlation_id is a keyed digest of the forgotten principal \
and the reason (an unsalted one in rows written before this change, which anyone can confirm \
by guessing) and which, written before this change, also holds the forget's report, with the id, \
as a byte array; and a principal.uninstall.scope row written before \
this change, which names the uninstalled Spirit's principals readable (new ones name the Spirit \
and a scope id). Keep the bundle private; it is written mode 0600 (a directory 0700)";

/// How long an export waits for the evidence store to start and a backfill to finish before it
/// refuses (the door verb's own wait).
pub const DEFAULT_EXPORT_WAIT: Duration = Duration::from_secs(30);

const SPOOL_SUFFIX: &str = ".partial.d";
const PARTIAL_SUFFIX: &str = ".partial";
const INDEX_MEMBER: &str = "evidence.json";
const INDEX_SIGNATURE_MEMBER: &str = "evidence.json.sig";
const BATCH_ROWS: i64 = 1024;
const COVER_TRIES: u32 = 5;
/// How often an export asks a worker again because the head moved under its POST.
const REASKS: u32 = 3;
const POLL: Duration = Duration::from_millis(250);

/// The container the bundle is written as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BundleForm {
    Directory,
    Tar,
    TarGz,
}

impl BundleForm {
    /// `.tar.gz` and `.tgz` name a tar.gz, `.tar` a tar; anything else is a directory.
    pub fn of_path(path: &Path) -> Self {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
            Self::TarGz
        } else if name.ends_with(".tar") {
            Self::Tar
        } else {
            Self::Directory
        }
    }
}

/// Where an export is, for the observer (a test stops the exporter at a stage).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportStage {
    /// An attempt begins, before the first read.
    Begin,
    /// The rows are streamed and the root matched the head.
    Streamed,
    /// `<out>.partial` is complete and signed, still private.
    PartialWritten,
    /// Immediately before the shared erasure flock is requested.
    BeforeSharedLock,
    /// Immediately after the shared flock is held, before the eligibility read.
    AfterSharedLock,
    /// The bundle is under its public name and the flock is released; the directory is not yet synced.
    Renamed,
    /// The bundle is under its public name, durable, and the flock is released.
    Published,
}

/// The Host's check of its own head note (`verify_strict` over the evidence key): the verified
/// size and root. The adapter has no signature code of its own; the caller installs this.
pub type HeadCheck<'a> = &'a dyn Fn(&[u8]) -> Result<(u64, [u8; 32]), String>;

/// What to export and how.
pub struct ExportRequest<'a> {
    /// The public name. It must not exist.
    pub out: PathBuf,
    pub form: BundleForm,
    /// An `audit-bundle.v1.json` to ship as the optional member of that name.
    pub audit_bundle: Option<PathBuf>,
    /// An earlier head the auditor holds (`--since`): the bytes of its signed note. The bundle
    /// then carries `earlier.note` and, when that head is smaller, `consistency.json`.
    pub since: Option<Vec<u8>>,
    /// How long to wait for the store to start and a backfill to end.
    pub wait: Duration,
    /// Bytes that must stay free on the output file system beyond the estimated size of the bundle.
    pub reserve_bytes: u64,
    /// The most bytes a tar or tar.gz member may hold ([`MAX_ARCHIVE_MEMBER_BYTES`]).
    pub archive_member_limit: u64,
    /// Called at each [`ExportStage`] with the attempt number (1, then 2 after a race).
    pub observer: Option<&'a dyn Fn(ExportStage, u32)>,
    pub check_head: HeadCheck<'a>,
}

impl<'a> ExportRequest<'a> {
    /// A request for `out` in the form its name implies, with the default wait and member limit.
    pub fn new(out: PathBuf, check_head: HeadCheck<'a>) -> Self {
        Self {
            form: BundleForm::of_path(&out),
            out,
            audit_bundle: None,
            since: None,
            wait: DEFAULT_EXPORT_WAIT,
            reserve_bytes: 1024 * 1024,
            archive_member_limit: MAX_ARCHIVE_MEMBER_BYTES,
            observer: None,
            check_head,
        }
    }

    fn observe(&self, stage: ExportStage, attempt: u32) {
        if let Some(observer) = self.observer {
            observer(stage, attempt);
        }
    }
}

/// What a finished export wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportOutcome {
    pub path: PathBuf,
    pub form: BundleForm,
    pub head_size: u64,
    pub head_root: [u8; 32],
    /// How many members the signed index inventories (every member except the two envelope files).
    pub members: usize,
    /// 1, or 2 when the first attempt raced an erasure.
    pub attempts: u32,
    /// Every witness this process is configured with: whether the exported head carries a verified line of it.
    pub witnesses: Vec<ExportedWitness>,
}

/// One witness in the export summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportedWitness {
    pub name: String,
    /// The exported head carries a line of this witness, verified when it was stored.
    pub on_head: bool,
    /// What the refresh of this export learned: `cosigned`, a `witness_*` code, `no answer`, or `None` when
    /// no worker was asked (an offline export).
    pub answer: Option<String>,
}

/// The stored head of `size` and `root`, as it is now.
fn stored_head(
    reader: &Connection,
    size: u64,
    root: &[u8; 32],
) -> Result<Option<StoredCheckpoint>, ExportError> {
    let found: Option<(String, i64)> = reader
        .query_row(
            "SELECT note, signed_at_ns FROM tlog_checkpoint WHERE size = ?1 AND root = ?2",
            rusqlite::params![i64::try_from(size).unwrap_or(i64::MAX), &root[..]],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(found.map(|(note, signed_at_ns)| StoredCheckpoint {
        size,
        root: *root,
        note,
        signed_at_ns,
    }))
}

impl TransparencyLogAdapter {
    /// The newest head below `head` that a configured witness cosigned: shipped as `earlier.note` when the
    /// exported head has no verified witness line, so an auditor still has a witnessed point. An old line keeps
    /// its old time. The earlier note counts only if it carries a verified line of that witness.
    fn witnessed_earlier(
        &self,
        reader: &Connection,
        head: &StoredCheckpoint,
        rows: &[WitnessRow],
    ) -> Result<Option<Vec<u8>>, ExportError> {
        if self.is_witnessed(&head.note) {
            return Ok(None);
        }
        let mut newest: Option<(u64, String)> = None;
        for row in rows {
            let Some((size, _)) = row.cosigned.filter(|(size, _)| *size < head.size) else {
                continue;
            };
            if newest.as_ref().is_some_and(|(held, _)| *held >= size) {
                continue;
            }
            let note: Option<String> = reader
                .query_row(
                    "SELECT note FROM tlog_checkpoint WHERE size = ?1",
                    [i64::try_from(size).unwrap_or(i64::MAX)],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(note) = note.filter(|note| self.carries_line_of(note, &row.name)) {
                newest = Some((size, note));
            }
        }
        Ok(newest.map(|(_, note)| note.into_bytes()))
    }
}

/// Why an export refused. Each variant has the code an operator sees ([`ExportError::code`]); no
/// public file and no `.partial` remains for any of them.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("the evidence key is unavailable: {0}")]
    KeyUnavailable(String),
    #[error(
        "the backfill has not finished: leafed through insertion id {leafed_through_id} of \
         {backfill_target_id} after waiting {waited_secs} s"
    )]
    BackfillIncomplete {
        leafed_through_id: i64,
        backfill_target_id: i64,
        waited_secs: u64,
    },
    #[error("no head has been signed yet")]
    NoHead,
    /// Story 37.8: `reason` is `unknown_row`, `gap`, `expired` or `not_covered`.
    #[error("no inclusion proof can be given ({reason}): {detail}")]
    NotProvable {
        reason: &'static str,
        detail: String,
    },
    #[error("the evidence store cannot be read: {0}")]
    StoreUnreadable(String),
    #[error("the store does not reproduce the signed head: {0}")]
    StoreDiverged(String),
    #[error("an erasure is open: {0}")]
    ErasureOpen(String),
    #[error("no proof can be given from the earlier head ({reason}): {detail}")]
    SinceUnavailable {
        /// `abandoned`, `unknown_or_pruned`, `origin_mismatch` or `note_refused`.
        reason: &'static str,
        detail: String,
    },
    #[error("the log changed while the export ran (an erasure, a rotation or an expiry moved `mutation_epoch` or `registry_generation`); the bundle was discarded and one retry raced as well")]
    RacedErasure,
    #[error(
        "{member} holds more than {limit} bytes, the most a tar or tar.gz member can; export to \
         a directory instead (`--out <directory>`)"
    )]
    ArchiveMemberTooLarge { member: String, limit: u64 },
    #[error("another export of this Host is running; export again when it has finished")]
    Busy,
    #[error(
        "the output file system has {available} bytes free and this export may need {needed}; \
         free space or choose another `--out`"
    )]
    NoSpace { needed: u64, available: u64 },
    #[error("{0}")]
    Evidence(#[from] EvidenceError),
    #[error("the bundle cannot be written: {0}")]
    Io(String),
}

impl ExportError {
    /// The error code an operator sees (`docs/maos.dev/run-maos.md`, "Export an evidence bundle").
    pub fn code(&self) -> &'static str {
        match self {
            Self::KeyUnavailable(_) => "checkpoint_key_unavailable",
            Self::BackfillIncomplete { .. } => "checkpoint_backfill_incomplete",
            Self::NoHead => "evidence_export_no_head",
            Self::NotProvable { .. } => "evidence_inclusion_unavailable",
            Self::StoreUnreadable(_) => "checkpoint_store_unreadable",
            Self::StoreDiverged(_) => "evidence_store_diverged",
            Self::ErasureOpen(_) => "evidence_export_erasure_open",
            Self::SinceUnavailable { .. } => "evidence_since_unavailable",
            Self::RacedErasure => "evidence_export_raced_erasure",
            Self::ArchiveMemberTooLarge { .. } => "evidence_export_archive_member_too_large",
            Self::Busy => "evidence_export_busy",
            Self::NoSpace { .. } => "evidence_export_no_space",
            Self::Evidence(error) => error.code(),
            Self::Io(_) => "evidence_export_write_failed",
        }
    }
}

/// The marker an over-long member leaves in the I/O error that stopped its writer.
#[derive(Debug)]
struct MemberTooLarge {
    member: String,
    limit: u64,
}

impl std::fmt::Display for MemberTooLarge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} is above the archive member limit {}",
            self.member, self.limit
        )
    }
}

impl std::error::Error for MemberTooLarge {}

impl From<std::io::Error> for ExportError {
    fn from(error: std::io::Error) -> Self {
        match error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<MemberTooLarge>())
        {
            Some(large) => Self::ArchiveMemberTooLarge {
                member: large.member.clone(),
                limit: large.limit,
            },
            None => Self::Io(error.to_string()),
        }
    }
}

impl From<rusqlite::Error> for ExportError {
    fn from(error: rusqlite::Error) -> Self {
        Self::StoreUnreadable(format!("log database: {error}"))
    }
}

impl From<CycleError> for ExportError {
    fn from(error: CycleError) -> Self {
        match error {
            CycleError::Signer(why) => Self::KeyUnavailable(why),
            other => Self::StoreUnreadable(other.to_string()),
        }
    }
}

impl From<AuditError> for ExportError {
    fn from(error: AuditError) -> Self {
        Self::StoreUnreadable(error.to_string())
    }
}

impl From<LeafError> for ExportError {
    fn from(error: LeafError) -> Self {
        Self::StoreUnreadable(error.to_string())
    }
}

impl From<UstarError> for ExportError {
    fn from(error: UstarError) -> Self {
        Self::Io(error.to_string())
    }
}

// ── values read from a row ────────────────────────────────────────────────────────────────────

/// One column value in the storage class the database holds.
#[derive(Debug, Clone)]
enum Owned {
    Null,
    Integer(i64),
    Real(f64),
    Text(Vec<u8>),
    Blob(Vec<u8>),
}

impl Owned {
    fn from_ref(value: ValueRef<'_>) -> Self {
        match value {
            ValueRef::Null => Self::Null,
            ValueRef::Integer(n) => Self::Integer(n),
            ValueRef::Real(f) => Self::Real(f),
            ValueRef::Text(t) => Self::Text(t.to_vec()),
            ValueRef::Blob(b) => Self::Blob(b.to_vec()),
        }
    }

    fn value(&self) -> Value<'_> {
        match self {
            Self::Null => Value::Null,
            Self::Integer(n) => Value::Integer(*n),
            Self::Real(f) => Value::Real(*f),
            Self::Text(t) => Value::Text(t),
            Self::Blob(b) => Value::Blob(b),
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::Text(b) | Self::Blob(b) => b.len(),
            _ => 8,
        }
    }
}

/// What the commitment of a row is shown as.
enum Body {
    /// Its commitment can still be opened: the five committed columns and the salt.
    Salted { committed: [Owned; 5], salt: Salt },
    /// A `tlog_shred` entry exists: the commitment only. The statement that read this row never
    /// named the committed columns.
    Erased { pc: Hash },
}

struct ExportRow {
    id: i64,
    clear: [Owned; 6],
    payload: Owned,
    body: Body,
}

impl ExportRow {
    fn clear(&self) -> ClearColumns<'_> {
        ClearColumns {
            frame_id: self.clear[0].value(),
            timestamp_ns: self.clear[1].value(),
            spirit_pid: self.clear[2].value(),
            boot_nonce: self.clear[3].value(),
            kind: self.clear[4].value(),
            origin: self.clear[5].value(),
        }
    }

    /// Write the record and return the leaf it hashes to.
    fn record(&self, out: &mut Vec<u8>, index: u64) -> Result<Hash, ExportError> {
        let clear = self.clear();
        match &self.body {
            Body::Salted { committed, salt } => {
                let columns = CommittedColumns {
                    from_spirit_id: committed[0].value(),
                    to_spirit_id: committed[1].value(),
                    capability_token: committed[2].value(),
                    intent: committed[3].value(),
                    correlation_id: committed[4].value(),
                    payload_redacted: self.payload.value(),
                };
                let raw = RawRow::encode(self.id, &clear, &columns)?;
                let leaf = raw.leaf(&raw.commitment(salt));
                salt_record(out, index, self.id, &clear, &columns, &leaf, salt);
                Ok(leaf)
            }
            Body::Erased { pc } => {
                // The committed columns are not read for an erased row; the leaf takes the stored
                // commitment and never looks at them, so any value stands in for them here.
                let columns = CommittedColumns {
                    from_spirit_id: Value::Null,
                    to_spirit_id: Value::Null,
                    capability_token: Value::Null,
                    intent: Value::Null,
                    correlation_id: Value::Null,
                    payload_redacted: self.payload.value(),
                };
                let raw = RawRow::encode(self.id, &clear, &columns)?;
                let leaf = raw.leaf(pc);
                pc_record(
                    out,
                    index,
                    self.id,
                    &clear,
                    &self.payload.value(),
                    &leaf,
                    pc,
                );
                Ok(leaf)
            }
        }
    }
}

// ── the snapshot of the tree tables and the sources of rows ──────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Captured {
    epoch: i64,
    generation: i64,
    /// The highest insertion id committed at the start.
    target: i64,
}

struct RangeInfo {
    seq: i64,
    leaf_index: u64,
    count: u64,
    first_id: i64,
    last_id: i64,
    nodes: Vec<(u64, Hash)>,
    manifest_sha256: Hash,
}

/// One file the rows of ids `after < id <= last` come from. `conn` is `None` for the live log.
struct SourceFile {
    conn: Option<Connection>,
    after: i64,
    last: i64,
}

struct Snapshot {
    gaps: Vec<(u64, Gap)>,
    ranges: Vec<RangeInfo>,
    retained: Vec<SegmentRef>,
    sources: Vec<SourceFile>,
}

fn counters(conn: &Connection) -> Result<(i64, i64), ExportError> {
    Ok(conn.query_row(
        "SELECT mutation_epoch, registry_generation FROM tlog_state WHERE id = 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

fn check_counters(conn: &Connection, captured: &Captured) -> Result<(), ExportError> {
    if counters(conn)? == (captured.epoch, captured.generation) {
        Ok(())
    } else {
        Err(ExportError::RacedErasure)
    }
}

/// Run `f` inside one short read transaction on `conn`.
fn in_read<T>(
    conn: &Connection,
    f: impl FnOnce() -> Result<T, ExportError>,
) -> Result<T, ExportError> {
    conn.execute_batch("BEGIN")?;
    let out = f();
    // A read transaction has nothing to commit; ending it cannot change the result.
    let _ = conn.execute_batch("COMMIT");
    out
}

/// Reads the rows in id order across the sealed files and the live log, window by window.
struct Cursor {
    sources: Vec<SourceFile>,
    at: usize,
    /// The last id handed out.
    after: i64,
    upto: i64,
    queue: VecDeque<ExportRow>,
}

const CLEAR_SQL: &str = "frame_id, timestamp_ns, spirit_pid, boot_nonce, kind, origin";
const COMMITTED_SQL: &str =
    "from_spirit_id, to_spirit_id, capability_token, intent, correlation_id";

impl Cursor {
    fn next(
        &mut self,
        live: &Connection,
        captured: &Captured,
    ) -> Result<Option<ExportRow>, ExportError> {
        loop {
            if let Some(row) = self.queue.pop_front() {
                return Ok(Some(row));
            }
            if self.at >= self.sources.len() {
                return Ok(None);
            }
            if !self.fill(live, captured)? {
                self.at += 1;
            }
        }
    }

    /// Read the next window of the current source. `false`: the source has no more rows.
    fn fill(&mut self, live: &Connection, captured: &Captured) -> Result<bool, ExportError> {
        let source = &self.sources[self.at];
        let from = self.after.max(source.after);
        let to = self.upto.min(source.last);
        if from >= to {
            return Ok(false);
        }
        let file = source.conn.as_ref().unwrap_or(live);
        let rows = in_read(live, || {
            check_counters(live, captured)?;
            let mut ids = Vec::new();
            {
                let mut statement = file.prepare_cached(
                    "SELECT rowid FROM transparency_log WHERE rowid > ?1 AND rowid <= ?2
                     ORDER BY rowid LIMIT ?3",
                )?;
                let mut found = statement.query(params![from, to, BATCH_ROWS])?;
                while let Some(row) = found.next()? {
                    ids.push(row.get::<_, i64>(0)?);
                }
            }
            let (Some(first), Some(last)) = (ids.first().copied(), ids.last().copied()) else {
                return Ok(Vec::new());
            };
            let mut shreds: BTreeMap<i64, Hash> = BTreeMap::new();
            {
                let mut statement = live.prepare_cached(
                    "SELECT insertion_id, payload_commitment FROM tlog_shred
                     WHERE insertion_id BETWEEN ?1 AND ?2",
                )?;
                let mut found = statement.query(params![first, last])?;
                while let Some(row) = found.next()? {
                    let id: i64 = row.get(0)?;
                    let bytes: Vec<u8> = row.get(1)?;
                    shreds.insert(
                        id,
                        Hash::try_from(bytes.as_slice()).map_err(|_| {
                            ExportError::StoreUnreadable(format!("tlog_shred {id} is not 32 bytes"))
                        })?,
                    );
                }
            }
            let mut salts: BTreeMap<i64, Salt> = BTreeMap::new();
            {
                let mut statement = live.prepare_cached(
                    "SELECT insertion_id, salt FROM tlog_salt WHERE insertion_id BETWEEN ?1 AND ?2",
                )?;
                let mut found = statement.query(params![first, last])?;
                while let Some(row) = found.next()? {
                    let id: i64 = row.get(0)?;
                    let bytes: Vec<u8> = row.get(1)?;
                    salts.insert(
                        id,
                        Salt::try_from(bytes.as_slice()).map_err(|_| {
                            ExportError::StoreUnreadable(format!("tlog_salt {id} is not 16 bytes"))
                        })?,
                    );
                }
            }
            let mut full = file.prepare_cached(&format!(
                "SELECT {CLEAR_SQL}, payload_redacted, {COMMITTED_SQL} FROM transparency_log
                 WHERE rowid = ?1"
            ))?;
            // An erased row's statement does not name the five committed columns.
            let mut erased = file.prepare_cached(&format!(
                "SELECT {CLEAR_SQL}, payload_redacted FROM transparency_log WHERE rowid = ?1"
            ))?;
            let mut rows = Vec::with_capacity(ids.len());
            let mut bytes = 0usize;
            for id in ids {
                let read = |row: &rusqlite::Row<'_>, at: usize| -> rusqlite::Result<Owned> {
                    Ok(Owned::from_ref(row.get_ref(at)?))
                };
                let row = if let Some(pc) = shreds.get(&id) {
                    erased.query_row([id], |row| {
                        Ok(ExportRow {
                            id,
                            clear: [
                                read(row, 0)?,
                                read(row, 1)?,
                                read(row, 2)?,
                                read(row, 3)?,
                                read(row, 4)?,
                                read(row, 5)?,
                            ],
                            payload: read(row, 6)?,
                            body: Body::Erased { pc: *pc },
                        })
                    })?
                } else {
                    let salt = *salts.get(&id).ok_or_else(|| {
                        ExportError::StoreUnreadable(format!(
                            "row {id} is covered by the head but has neither a salt nor a stored \
                             commitment"
                        ))
                    })?;
                    full.query_row([id], |row| {
                        Ok(ExportRow {
                            id,
                            clear: [
                                read(row, 0)?,
                                read(row, 1)?,
                                read(row, 2)?,
                                read(row, 3)?,
                                read(row, 4)?,
                                read(row, 5)?,
                            ],
                            payload: read(row, 6)?,
                            body: Body::Salted {
                                committed: [
                                    read(row, 7)?,
                                    read(row, 8)?,
                                    read(row, 9)?,
                                    read(row, 10)?,
                                    read(row, 11)?,
                                ],
                                salt,
                            },
                        })
                    })?
                };
                bytes = bytes.saturating_add(row.payload.len() + 128);
                rows.push(row);
                if bytes >= WINDOW_BYTES_CAP {
                    break;
                }
            }
            Ok(rows)
        })?;
        match rows.last() {
            Some(last) => {
                self.after = last.id;
                self.queue.extend(rows);
                Ok(true)
            }
            None => Ok(false),
        }
    }
}

// ── files of the bundle ──────────────────────────────────────────────────────────────────────

/// One member being written into the spool: hashed and counted as it goes, stopped at the
/// archive limit.
struct Member {
    path: String,
    out: BufWriter<File>,
    hasher: ring::digest::Context,
    bytes: u64,
    limit: Option<u64>,
}

impl Write for Member {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let total = self.bytes.saturating_add(buf.len() as u64);
        if self.limit.is_some_and(|limit| total > limit) {
            return Err(std::io::Error::other(MemberTooLarge {
                member: self.path.clone(),
                limit: self.limit.unwrap_or(0),
            }));
        }
        self.out.write_all(buf)?;
        self.hasher.update(buf);
        self.bytes = total;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

impl Member {
    fn finish(mut self) -> std::io::Result<IndexMember> {
        self.out.flush()?;
        let file = self.out.into_inner().map_err(|e| e.into_error())?;
        file.sync_all()?;
        Ok(IndexMember {
            path: self.path,
            sha256: to_hash(self.hasher.finish().as_ref()),
            bytes: self.bytes,
        })
    }
}

struct Spool {
    root: PathBuf,
    limit: Option<u64>,
    members: Vec<IndexMember>,
}

fn private_file(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

fn private_dir(path: &Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new().mode(0o700).create(path)
}

impl Spool {
    fn member(&self, path: &str) -> Result<Member, ExportError> {
        let full = self.root.join(path);
        if let Some(parent) = full.parent().filter(|p| *p != self.root) {
            match private_dir(parent) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(Member {
            path: path.to_owned(),
            out: BufWriter::with_capacity(256 * 1024, private_file(&full)?),
            hasher: ring::digest::Context::new(&ring::digest::SHA256),
            bytes: 0,
            limit: self.limit,
        })
    }

    fn done(&mut self, member: Member) -> Result<(), ExportError> {
        self.members.push(member.finish()?);
        Ok(())
    }

    fn whole(&mut self, path: &str, bytes: &[u8]) -> Result<(), ExportError> {
        let mut member = self.member(path)?;
        member.write_all(bytes)?;
        self.done(member)
    }

    /// An envelope file: written, synced, and not part of the inventory.
    fn envelope(&self, path: &str, bytes: &[u8]) -> Result<(), ExportError> {
        let mut file = private_file(&self.root.join(path))?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    }
}

/// The artifacts of one attempt. Dropping it removes them unless the bundle was published.
struct Work {
    out: PathBuf,
    partial: PathBuf,
    spool: PathBuf,
    form: BundleForm,
    /// `.partial` is ours: this attempt created it (a name that already existed is never removed).
    own_partial: bool,
    own_spool: bool,
    _registration: Registration,
}

impl Work {
    fn create(audit_dir: &Path, out: &Path, form: BundleForm) -> Result<Self, ExportError> {
        let name = out
            .file_name()
            .ok_or_else(|| ExportError::Io(format!("`{}` names no file", out.display())))?
            .to_string_lossy()
            .into_owned();
        let parent = out.parent().map(Path::to_path_buf).unwrap_or_default();
        let partial = parent.join(format!("{name}{PARTIAL_SUFFIX}"));
        let spool = if form == BundleForm::Directory {
            partial.clone()
        } else {
            parent.join(format!("{name}{SPOOL_SUFFIX}"))
        };
        let absolute =
            |path: &Path| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let mut artifacts = vec![absolute(&partial)];
        if spool != partial {
            artifacts.push(absolute(&spool));
        }
        let registration = Registration::register(audit_dir, &artifacts)?;
        let mut work = Self {
            out: out.to_path_buf(),
            partial,
            spool,
            form,
            // Each flag is set only once that artifact has been created by this attempt: a name
            // that already existed is refused and never removed.
            own_partial: false,
            own_spool: false,
            _registration: registration,
        };
        if work.form == BundleForm::Directory {
            private_dir(&work.spool)?;
            work.own_spool = true;
        } else {
            // The archive file first, so that its name is ours before anything is spooled.
            drop(private_file(&work.partial)?);
            work.own_partial = true;
            private_dir(&work.spool)?;
            work.own_spool = true;
        }
        Ok(work)
    }

    fn remove_all(&self) {
        let owned = [
            (self.own_partial, &self.partial),
            (self.own_spool, &self.spool),
        ];
        for path in owned
            .into_iter()
            .filter_map(|(own, path)| own.then_some(path))
        {
            let result = match std::fs::symlink_metadata(path) {
                Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
                Ok(_) => std::fs::remove_file(path),
                Err(error) => Err(error),
            };
            // Nothing to do about a failure here: the registry removes what is left.
            let _ = result;
        }
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        self.remove_all();
    }
}

fn sync_dir(path: &Path) -> std::io::Result<()> {
    File::open(if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    })?
    .sync_all()
}

// ── helpers over the tree tables ─────────────────────────────────────────────────────────────

fn hash_of(bytes: &[u8], what: &str) -> Result<Hash, ExportError> {
    Hash::try_from(bytes)
        .map_err(|_| ExportError::StoreUnreadable(format!("{what} is not 32 bytes")))
}

fn receipt_field(line: &str, name: &str) -> Option<String> {
    let body = body_of_line(line)?;
    body.lines()
        .find_map(|l| l.strip_prefix(name)?.strip_prefix('='))
        .map(str::to_owned)
}

fn load_gaps(conn: &Connection, head_size: u64) -> Result<Vec<(u64, Gap)>, ExportError> {
    let mut statement = conn.prepare(
        "SELECT leaf_index, after_id, last_id, reason, evidence FROM tlog_gap
         WHERE leaf_index < ?1 ORDER BY leaf_index",
    )?;
    let mut found = statement.query([i64::try_from(head_size).unwrap_or(i64::MAX)])?;
    let mut gaps = Vec::new();
    while let Some(row) = found.next()? {
        let index = u64::try_from(row.get::<_, i64>(0)?)
            .map_err(|_| ExportError::StoreUnreadable("a gap has a negative leaf index".into()))?;
        let reason = match row.get::<_, i64>(3)? {
            1 => GapReason::ExpiredBeforeTree,
            2 => GapReason::Unexplained,
            other => {
                return Err(ExportError::StoreUnreadable(format!(
                    "gap at leaf {index} has reason {other}"
                )))
            }
        };
        let evidence: Vec<u8> = row.get(4)?;
        gaps.push((
            index,
            Gap::new(
                row.get(1)?,
                row.get(2)?,
                reason,
                hash_of(&evidence, "a gap's evidence")?,
            )?,
        ));
    }
    Ok(gaps)
}

/// The expired ranges that carry a receipt, read one row at a time: the tile blob of a row is
/// dropped before the next row is read.
fn load_ranges(conn: &Connection, head_size: u64) -> Result<Vec<RangeInfo>, ExportError> {
    let mut ranges = Vec::new();
    for (seq, state) in read_expired_index(conn)? {
        if state < ExpiryState::Receipted {
            continue;
        }
        let Some(row) = read_expired_one(conn, seq)? else {
            continue;
        };
        let diverged =
            |why: String| ExportError::StoreDiverged(format!("expired range {}: {why}", row.seq));
        let nodes = decode_nodes(row.nodes.as_deref().ok_or_else(|| {
            ExportError::StoreUnreadable(format!("expired range {} has no stored nodes", row.seq))
        })?)?;
        let end = row
            .leaf_index
            .checked_add(row.leaf_count)
            .ok_or_else(|| diverged("its leaf range overflows".into()))?;
        if end > head_size {
            return Err(diverged(format!(
                "it ends at leaf {end}, past the head of size {head_size}"
            )));
        }
        let canonical = aligned_decomposition(row.leaf_index, end);
        if canonical.len() != nodes.len()
            || canonical
                .iter()
                .zip(&nodes)
                .any(|(want, have)| want.start != have.start || want.size != have.size)
        {
            return Err(diverged(
                "its stored nodes are not the canonical aligned nodes".into(),
            ));
        }
        let line = row.receipt.as_deref().ok_or_else(|| {
            ExportError::StoreUnreadable(format!("expired range {} has no receipt", row.seq))
        })?;
        let digest = receipt_field(line, "manifest_sha256")
            .and_then(|hex| unhex(&hex))
            .ok_or_else(|| {
                ExportError::StoreUnreadable(format!(
                    "the receipt of expired range {} names no manifest digest",
                    row.seq
                ))
            })?;
        ranges.push(RangeInfo {
            seq: row.seq,
            leaf_index: row.leaf_index,
            count: row.leaf_count,
            first_id: row.first_id,
            last_id: row.last_id,
            nodes: nodes.iter().map(|n| (n.size, n.hash)).collect(),
            manifest_sha256: hash_of(&digest, "a receipt's manifest_sha256")?,
        });
    }
    ranges.sort_by_key(|r| r.leaf_index);
    Ok(ranges)
}

/// The most an `audit-bundle.v1.json` member may hold: the verifier's own document limit.
const AUDIT_BUNDLE_MAX_BYTES: u64 = 64 * 1024 * 1024;

/// The optional `audit-bundle.v1.json`, read the way a Host must read a path a caller named: an
/// absolute path, a regular file that is not a link (opened without following and without blocking),
/// at most [`AUDIT_BUNDLE_MAX_BYTES`], and a JSON document whose `schema_version` is
/// `maos.audit-bundle.v1`. Anything else is refused and nothing is published.
fn read_audit_bundle(path: &Path) -> Result<Vec<u8>, ExportError> {
    let refuse =
        |why: String| ExportError::Io(format!("--audit-bundle `{}`: {why}", path.display()));
    if !path.is_absolute() {
        return Err(refuse("the path is not absolute".into()));
    }
    let file = maos_tlog::partials::open_regular_file(path).map_err(|e| refuse(e.to_string()))?;
    let mut bytes = Vec::new();
    file.take(AUDIT_BUNDLE_MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| refuse(e.to_string()))?;
    if bytes.len() as u64 > AUDIT_BUNDLE_MAX_BYTES {
        return Err(refuse(format!("more than {AUDIT_BUNDLE_MAX_BYTES} bytes")));
    }
    let document: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| refuse(format!("not JSON: {e}")))?;
    if document
        .get("schema_version")
        .and_then(serde_json::Value::as_str)
        != Some("maos.audit-bundle.v1")
    {
        return Err(refuse("not a `maos.audit-bundle.v1` document".into()));
    }
    Ok(bytes)
}

/// A SHA-256 digest as the 32 bytes the bundle forms take.
fn to_hash(digest: &[u8]) -> Hash {
    let mut out = [0u8; 32];
    for (slot, byte) in out.iter_mut().zip(digest) {
        *slot = *byte;
    }
    out
}

fn sha256_of(path: &Path) -> std::io::Result<(Hash, Vec<u8>)> {
    let mut bytes = Vec::new();
    File::open(path)?.read_to_end(&mut bytes)?;
    Ok((
        to_hash(ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref()),
        bytes,
    ))
}

impl TransparencyLogAdapter {
    /// Export an evidence bundle to `request.out` (see the module documentation for the order).
    /// Takes the cycle lock of nothing: with a Host running this is the door verb's body; offline
    /// the caller has attached the evidence store first (`start_evidence`, which holds the cycle
    /// lock for the life of the adapter).
    ///
    /// # Errors
    /// An [`ExportError`]; nothing is published and no `.partial` remains.
    pub fn export_evidence(
        &self,
        request: &ExportRequest<'_>,
    ) -> Result<ExportOutcome, ExportError> {
        let dir = self.evidence_dir()?;
        let live = self.live_path()?;
        if !request.out.is_absolute() {
            return Err(ExportError::Io(format!(
                "`{}` is not an absolute path; the Host does not resolve names in its own \
                 working directory",
                request.out.display()
            )));
        }
        if std::fs::symlink_metadata(&request.out).is_ok() {
            return Err(ExportError::Io(format!(
                "`{}` exists; an export never replaces a file",
                request.out.display()
            )));
        }
        // One export per Host at a time: the flock is held across the retry.
        let _only = maos_tlog::partials::ExportLock::try_acquire(&dir)
            .map_err(|error| ExportError::Io(format!("the export lock: {error}")))?
            .ok_or(ExportError::Busy)?;
        // Housekeeping: a failure leaves the dead exporters' files for the next export or boot.
        let _ = self.remove_stale_export_partials();
        self.check_free_space(request, &live)?;
        let mut attempt = 1;
        loop {
            match self.export_attempt(request, &dir, &live, attempt) {
                Err(ExportError::RacedErasure) if attempt == 1 => attempt += 1,
                other => return other,
            }
        }
    }

    /// Refuse before writing when the output file system cannot hold the bundle. The estimate is
    /// generous on purpose: twice the bytes of the live log and the retained segments (base64 of
    /// the payloads plus salts, commitments and field names), and twice that again for a tar form,
    /// which holds the spool and the archive at once.
    fn check_free_space(
        &self,
        request: &ExportRequest<'_>,
        live_path: &Path,
    ) -> Result<(), ExportError> {
        let mut source = std::fs::metadata(live_path).map_or(0, |m| m.len());
        if let Some(dir) = &self.segments_dir {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                source += entry.metadata().map_or(0, |m| m.len());
            }
        }
        let copies = if request.form == BundleForm::Directory {
            2
        } else {
            4
        };
        let needed = source
            .saturating_mul(copies)
            .saturating_add(request.reserve_bytes);
        let parent = request.out.parent().filter(|p| !p.as_os_str().is_empty());
        let available =
            maos_tlog::partials::available_bytes(parent.unwrap_or_else(|| Path::new(".")))
                .map_err(|error| ExportError::Io(format!("the output directory: {error}")))?;
        if available < needed {
            return Err(ExportError::NoSpace { needed, available });
        }
        Ok(())
    }

    /// Remove the `.partial` artifacts of dead exporters of this audit directory (a killed export
    /// leaves one). Every export runs this first, and so does every Host start; a live exporter's
    /// artifacts are left alone. Returns how many exporters it cleaned up.
    ///
    /// # Errors
    /// The exports directory cannot be read.
    pub fn remove_stale_export_partials(&self) -> std::io::Result<usize> {
        match self.audit_dir() {
            Some(dir) => maos_tlog::partials::remove_stale(dir),
            None => Ok(0),
        }
    }

    fn export_attempt(
        &self,
        request: &ExportRequest<'_>,
        dir: &Path,
        live_path: &Path,
        attempt: u32,
    ) -> Result<ExportOutcome, ExportError> {
        request.observe(ExportStage::Begin, attempt);
        let reader = open_log_connection(live_path, LogRole::ReadOnly)?;
        // 1. refuse while an erasure is open.
        self.refuse_if_erasure_open(&reader)?;
        // The store must be started and past its backfill (waits up to `request.wait`).
        self.await_ready(&reader, request.wait)?;
        // 2. capture.
        let captured = {
            let (epoch, generation) = counters(&reader)?;
            let target = in_read(&reader, || Ok(high_water_on(&reader)?))?;
            Captured {
                epoch,
                generation,
                target,
            }
        };
        // 3. catch up and force a checkpoint.
        let (head, state, refreshed) = self.cover(&reader, &captured)?;
        // 4. the Host verifies its own head before it writes anything.
        let (size, root) = (request.check_head)(head.note.as_bytes()).map_err(|why| {
            ExportError::KeyUnavailable(format!("the head does not verify: {why}"))
        })?;
        if size != head.size || root != head.root {
            return Err(ExportError::StoreDiverged(
                "the stored note states another size or root than the stored head".into(),
            ));
        }
        let result = self.write_bundle(
            request, dir, live_path, &reader, &captured, &head, &state, &refreshed, attempt,
        );
        match result {
            // An anomaly that appears after an erasure moved the store is that erasure's race, not
            // a damaged store: the retry or the refusal says so.
            Err(ExportError::StoreDiverged(_) | ExportError::StoreUnreadable(_))
                if self.moved_since(live_path, &captured) =>
            {
                Err(ExportError::RacedErasure)
            }
            other => other,
        }
    }

    /// Whether an erasure or a registry change happened since `captured`, read through a fresh
    /// read-only connection. A store that cannot be read is not reported as moved.
    fn moved_since(&self, live_path: &Path, captured: &Captured) -> bool {
        open_log_connection(live_path, LogRole::ReadOnly)
            .ok()
            .is_some_and(|conn| {
                counters(&conn).is_ok_and(|now| now != (captured.epoch, captured.generation))
                    || pending_ops(&conn).is_ok_and(|ops| !ops.is_empty())
            })
    }

    /// Step 1 (and the contract's `final_eligibility` for what can be open).
    fn refuse_if_erasure_open(&self, reader: &Connection) -> Result<(), ExportError> {
        if let Some(op) = pending_ops(reader)?.first() {
            return Err(ExportError::ErasureOpen(format!(
                "sealed operation {} on segment {} is pending (phase {}); it finishes at the \
                 Host's next recovery pass",
                op.op_id,
                op.seq,
                op.phase.as_str()
            )));
        }
        let intents = Self::outstanding_forget_intents_on(reader, None)?;
        if !intents.is_empty() {
            return Err(ExportError::ErasureOpen(format!(
                "{} forget intent(s) are open; export after the forget completes",
                intents.len()
            )));
        }
        Ok(())
    }

    /// Wait for the evidence store to start and its backfill to end, up to `wait`.
    fn await_ready(&self, reader: &Connection, wait: Duration) -> Result<TreeState, ExportError> {
        let deadline = Instant::now() + wait;
        loop {
            let started = self.evidence_started();
            let state = if started { read_state(reader)? } else { None };
            if let Some(ready) = state.as_ref().filter(|s| s.backfill_done) {
                return Ok(ready.clone());
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(match state {
                    None if !started => ExportError::Evidence(EvidenceError::NotActive),
                    None => ExportError::StoreUnreadable("tlog_state is absent".into()),
                    Some(s) if s.signed_size.is_none() => ExportError::NoHead,
                    Some(s) => ExportError::BackfillIncomplete {
                        leafed_through_id: s.leafed_through_id,
                        backfill_target_id: s.backfill_target_id,
                        waited_secs: wait.as_secs(),
                    },
                });
            }
            std::thread::sleep(POLL.min(deadline - now));
        }
    }

    /// Step 3: a head over every row committed at the start. The head and the tree state are read
    /// in one snapshot; the head covers when its size is the leaf count and the tree reaches the
    /// captured target.
    fn cover(
        &self,
        reader: &Connection,
        captured: &Captured,
    ) -> Result<(StoredCheckpoint, TreeState, Vec<WitnessRefresh>), ExportError> {
        let started = Instant::now();
        let mut last = String::from("no attempt");
        let mut refreshed = None;
        for _ in 0..COVER_TRIES {
            self.force_checkpoint().map_err(ExportError::Evidence)?;
            // Once per export, between the forced head and its read: the workers attach their lines to it.
            if refreshed.is_none() {
                refreshed = Some(self.refresh_witnesses());
            }
            let (head, state) = in_read(reader, || {
                let state = read_state(reader)?.ok_or(CycleError::StateAbsent)?;
                Ok((advertised_head(reader)?, state))
            })?;
            let head = head.ok_or(ExportError::NoHead)?;
            if head.size == state.leaf_count && state.leafed_through_id >= captured.target {
                let (head, state, refreshed) = self.reask_for(
                    reader,
                    captured,
                    (head, state),
                    refreshed.unwrap_or_default(),
                    started,
                )?;
                // A line attached by a re-ask is in the stored note, not in the one read before it.
                let head = stored_head(reader, head.size, &head.root)?.unwrap_or(head);
                return Ok((head, state, refreshed));
            }
            last = format!(
                "the head has {} leaves, the tree {} (through id {}), the target is id {}",
                head.size, state.leaf_count, state.leafed_through_id, captured.target
            );
        }
        Err(ExportError::StoreUnreadable(format!(
            "no head covers the rows committed at the start of the export: {last}"
        )))
    }

    /// A worker whose answer is about an earlier head (the head moved while its POST was out) is asked again,
    /// while the export wait that began with the cover lasts, so that the head exported is the head posted.
    /// When the head moved on before the worker took the ask, and the answer is for the newest head, and that
    /// head covers the captured rows too (read together with its tree state), that head is exported instead.
    fn reask_for(
        &self,
        reader: &Connection,
        captured: &Captured,
        mut chosen: (StoredCheckpoint, TreeState),
        mut refreshed: Vec<WitnessRefresh>,
        started: Instant,
    ) -> Result<(StoredCheckpoint, TreeState, Vec<WitnessRefresh>), ExportError> {
        let wait = self.export_wait();
        for _ in 0..REASKS {
            let at = (chosen.0.size, chosen.0.root);
            let behind: Vec<String> = refreshed
                .iter()
                .filter(|r| {
                    r.attempt
                        .as_ref()
                        .is_some_and(|a| a.posted.is_some() && !r.is_for(at))
                })
                .map(|r| r.name.clone())
                .collect();
            let left = wait.saturating_sub(started.elapsed());
            if behind.is_empty() || left.is_zero() {
                break;
            }
            for again in self.refresh_named(&behind, left) {
                if let Some(slot) = refreshed.iter_mut().find(|r| r.name == again.name) {
                    *slot = again;
                }
            }
            let (newest, state) = in_read(reader, || {
                let state = read_state(reader)?.ok_or(CycleError::StateAbsent)?;
                Ok((advertised_head(reader)?, state))
            })?;
            if let Some(newest) = newest.filter(|n| (n.size, n.root) != at) {
                let covers =
                    newest.size == state.leaf_count && state.leafed_through_id >= captured.target;
                let posted = refreshed
                    .iter()
                    .any(|r| r.is_for((newest.size, newest.root)));
                if covers && posted {
                    chosen = (newest, state);
                }
            }
        }
        Ok((chosen.0, chosen.1, refreshed))
    }

    /// The tree tables and the sealed files, read once under the rotation gate in one short
    /// transaction together with the counters.
    fn snapshot(
        &self,
        reader: &Connection,
        captured: &Captured,
        head_size: u64,
    ) -> Result<Snapshot, ExportError> {
        let segments_dir = self.segments_dir.clone().ok_or_else(|| {
            ExportError::StoreUnreadable("the log has no segment directory".into())
        })?;
        // Lock order: the gate only while the registry is read and the files are opened; nothing
        // of the adapter's is held after this function.
        let gate = self.gate();
        let snapshot = in_read(reader, || {
            check_counters(reader, captured)?;
            let registry = read_registry(reader)?;
            let ranges = load_ranges(reader, head_size)?;
            let gaps = load_gaps(reader, head_size)?;
            let in_range = |seq: u64| ranges.iter().any(|r| u64::try_from(r.seq) == Ok(seq));
            let mut retained = Vec::new();
            let mut sources = Vec::new();
            let mut highest = 0i64;
            for segment in &registry {
                highest = highest.max(segment.last_rowid);
                if segment.expired_at_ns.is_some() || in_range(segment.seq) {
                    continue;
                }
                let conn =
                    open_log_connection(&segments_dir.join(segment.file_name()), LogRole::ReadOnly)
                        .map_err(|error| {
                            ExportError::StoreUnreadable(format!(
                                "sealed segment {} is unavailable: {error}",
                                segment.seq
                            ))
                        })?;
                sources.push(SourceFile {
                    conn: Some(conn),
                    after: segment.after_rowid,
                    last: segment.last_rowid,
                });
                retained.push(segment.clone());
            }
            sources.push(SourceFile {
                conn: None,
                after: highest,
                last: i64::MAX,
            });
            Ok(Snapshot {
                gaps,
                ranges,
                retained,
                sources,
            })
        });
        drop(gate);
        snapshot
    }

    #[allow(clippy::too_many_arguments)]
    fn write_bundle(
        &self,
        request: &ExportRequest<'_>,
        dir: &Path,
        live_path: &Path,
        reader: &Connection,
        captured: &Captured,
        head: &StoredCheckpoint,
        state: &TreeState,
        refreshed: &[WitnessRefresh],
        attempt: u32,
    ) -> Result<ExportOutcome, ExportError> {
        let signer = self.started_signer()?;
        let origin = maos_tlog::origin_of(&state.log_id);
        // Before anything is written: an earlier head that cannot be answered leaves no file.
        // Only the witnesses this process is configured with: a removed one is not current.
        let configured = self.configured_witnesses();
        let mut rows = witnesses(reader)?;
        rows.retain(|row| configured.contains(&row.name));
        let since = match &request.since {
            Some(note) => {
                Some(self.since_members(reader, request.check_head, note, &origin, head)?)
            }
            // A witnessed point of our own that cannot be proven any more is left out, not an error.
            None => self
                .witnessed_earlier(reader, head, &rows)?
                .and_then(|note| {
                    self.since_members(reader, request.check_head, &note, &origin, head)
                        .ok()
                }),
        };
        let snapshot = self.snapshot(reader, captured, head.size)?;
        let mut work = Work::create(dir, &request.out, request.form)?;
        let mut spool = Spool {
            root: work.spool.clone(),
            limit: (request.form != BundleForm::Directory).then_some(request.archive_member_limit),
            members: Vec::new(),
        };

        // The head and the manifests first: a manifest that disagrees with the registry is the
        // first sign of a sealed scrub in flight.
        spool.whole("checkpoint.note", head.note.as_bytes())?;
        if let Some(since) = &since {
            spool.whole("earlier.note", &since.note)?;
            if let Some(proof) = &since.consistency {
                spool.whole("consistency.json", proof)?;
            }
        }
        self.write_manifests(&mut spool, &snapshot)?;

        // rows.jsonl
        let mut member = spool.member("rows.jsonl")?;
        let root = self.write_rows(&mut member, reader, captured, head, state, snapshot)?;
        spool.done(member)?;
        if root != head.root {
            return Err(ExportError::StoreDiverged(format!(
                "the root of the {} leaves rebuilt from the rows is not the signed root; a row \
                 the head covers was replaced, removed or moved",
                head.size
            )));
        }
        request.observe(ExportStage::Streamed, attempt);

        // receipts.jsonl and unreceipted.jsonl
        let leaf_count_at_backfill = self.write_receipts(&mut spool, reader, captured)?;

        if let Some(path) = &request.audit_bundle {
            let bytes = read_audit_bundle(path)?;
            spool.whole("audit-bundle.v1.json", &bytes)?;
        }

        // The signed index, in private.
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        let created = created_at(now);
        let producer = format!("maos {}", env!("CARGO_PKG_VERSION"));
        let index = render_index(&Index {
            origin: &origin,
            head_size: head.size,
            head_root: &head.root,
            head_signed_at_ns: head.signed_at_ns,
            files: spool.members.clone(),
            notes: if since.is_some() {
                &["checkpoint.note", "earlier.note"][..]
            } else {
                &["checkpoint.note"][..]
            },
            leaf_count_at_backfill,
            created_at: &created,
            producer_version: &producer,
        });
        let signature = signer
            .sign(Purpose::Index, &index)
            .map_err(ExportError::KeyUnavailable)?
            .into_iter()
            .next()
            .ok_or_else(|| ExportError::KeyUnavailable("no key signed the index".into()))?;
        let signature_file =
            render_index_signature(&key_id(&signature.public_key), &signature.signature);
        spool.envelope(INDEX_MEMBER, &index)?;
        spool.envelope(INDEX_SIGNATURE_MEMBER, &signature_file)?;

        if work.form != BundleForm::Directory {
            self.write_archive(&work, &spool, &index, &signature_file)?;
            std::fs::remove_dir_all(&work.spool)?;
        }
        sync_dir(work.partial.parent().unwrap_or_else(|| Path::new("")))?;
        request.observe(ExportStage::PartialWritten, attempt);

        // 7. publication: the shared flock only now, no adapter lock held, and released right after
        // the rename: the fsync of the operator's directory never holds up a scrub.
        request.observe(ExportStage::BeforeSharedLock, attempt);
        let lock = erasure_lock::acquire(dir, Mode::Shared)?;
        request.observe(ExportStage::AfterSharedLock, attempt);
        if !self.still_eligible(live_path, captured)? {
            drop(lock);
            return Err(ExportError::RacedErasure);
        }
        let renamed = maos_tlog::partials::rename_noreplace(&work.partial, &work.out);
        drop(lock);
        match renamed {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(ExportError::Io(format!(
                    "`{}` appeared while the export ran; an export never replaces a file",
                    work.out.display()
                )));
            }
            Err(error) => return Err(error.into()),
        }
        work.own_partial = false;
        work.own_spool = false;
        request.observe(ExportStage::Renamed, attempt);
        // The bundle is public. A failure to sync the directory is reported, never undone.
        sync_dir(work.out.parent().unwrap_or_else(|| Path::new("")))?;
        request.observe(ExportStage::Published, attempt);
        Ok(ExportOutcome {
            path: work.out.clone(),
            form: work.form,
            head_size: head.size,
            head_root: head.root,
            members: spool.members.len(),
            attempts: attempt,
            witnesses: configured
                .iter()
                .map(|name| ExportedWitness {
                    name: name.clone(),
                    on_head: self.carries_line_of(&head.note, name),
                    answer: refreshed.iter().find(|r| r.name == *name).map(|r| {
                        // The answer is about the head its POST carried. An answer about another head says
                        // nothing of this one.
                        match &r.attempt {
                            None => "no answer".to_owned(),
                            Some(a) if a.posted == Some((head.size, head.root)) => {
                                if a.cosigned {
                                    "cosigned".to_owned()
                                } else {
                                    a.code.unwrap_or("nothing new").to_owned()
                                }
                            }
                            Some(a) if a.posted.is_none() => {
                                a.code.unwrap_or("nothing new").to_owned()
                            }
                            Some(_) => "no answer".to_owned(),
                        }
                    }),
                })
                .collect(),
        })
    }

    /// The contract's `final_eligibility`, read through a read-only connection and never through
    /// `inner`: no erasure intent open, no `tlog_op` pending, `mutation_epoch` and
    /// `registry_generation` as captured.
    fn still_eligible(&self, live_path: &Path, captured: &Captured) -> Result<bool, ExportError> {
        let conn = open_log_connection(live_path, LogRole::ReadOnly)?;
        if !pending_ops(&conn)?.is_empty() {
            return Ok(false);
        }
        if !Self::outstanding_forget_intents_on(&conn, None)?.is_empty() {
            return Ok(false);
        }
        Ok(counters(&conn)? == (captured.epoch, captured.generation))
    }

    fn write_manifests(&self, spool: &mut Spool, snapshot: &Snapshot) -> Result<(), ExportError> {
        let dir = self.segments_dir.clone().ok_or_else(|| {
            ExportError::StoreUnreadable("the log has no segment directory".into())
        })?;
        let mut copy = |from: PathBuf, expected: Hash, seq: u64| -> Result<(), ExportError> {
            let (digest, bytes) = sha256_of(&from).map_err(|error| {
                ExportError::StoreUnreadable(format!(
                    "the manifest of segment {seq} cannot be read from {}: {error}",
                    from.display()
                ))
            })?;
            if digest != expected {
                return Err(ExportError::StoreUnreadable(format!(
                    "the manifest of segment {seq} is not the one its registry row or receipt names"
                )));
            }
            spool.whole(&format!("manifests/{seq:010}.manifest.json"), &bytes)
        };
        for range in &snapshot.ranges {
            let seq = u64::try_from(range.seq)
                .map_err(|_| ExportError::StoreUnreadable("a segment has a negative seq".into()))?;
            copy(
                dir.join(super::expiry::EXPIRED_DIR_NAME)
                    .join(format!("{seq:010}.manifest.json")),
                range.manifest_sha256,
                seq,
            )?;
        }
        for segment in &snapshot.retained {
            let expected = unhex(&segment.manifest_sha256)
                .ok_or_else(|| {
                    ExportError::StoreUnreadable(format!(
                        "the registry digest of segment {} is not hex",
                        segment.seq
                    ))
                })
                .and_then(|bytes| hash_of(&bytes, "a registry manifest digest"))?;
            copy(dir.join(segment.manifest_name()), expected, segment.seq)?;
        }
        Ok(())
    }

    /// Stream every record below the head into `out` and return the root rebuilt from them.
    fn write_rows(
        &self,
        out: &mut Member,
        live: &Connection,
        captured: &Captured,
        head: &StoredCheckpoint,
        state: &TreeState,
        snapshot: Snapshot,
    ) -> Result<Hash, ExportError> {
        let Snapshot {
            gaps,
            ranges,
            sources,
            ..
        } = snapshot;
        let mut gaps = gaps.into_iter().peekable();
        let mut ranges = ranges.into_iter().peekable();
        let mut cursor = Cursor {
            sources,
            at: 0,
            after: 0,
            upto: state.leafed_through_id,
            queue: VecDeque::new(),
        };
        let mut frontier = Frontier::new();
        let mut line = Vec::with_capacity(1024);
        let mut index = 0u64;
        // The next insertion id the tree expects: ids start at 1 and every id is a row, inside a
        // gap, or inside a range.
        let mut expected = 1i64;
        let diverged = |what: String| ExportError::StoreDiverged(what);
        while index < head.size {
            line.clear();
            if let Some((_, gap)) = gaps.next_if(|(at, _)| *at == index) {
                if gap.after_id + 1 != expected {
                    return Err(diverged(format!(
                        "the gap at leaf {index} follows insertion id {} but id {expected} comes next",
                        gap.after_id
                    )));
                }
                gap_record(&mut line, index, &gap);
                let _ = frontier.append_leaf(gap.leaf());
                expected = gap.last_id + 1;
                index += 1;
            } else if let Some(range) = ranges.next_if(|r| r.leaf_index == index) {
                if range.first_id != expected {
                    return Err(diverged(format!(
                        "the range at leaf {index} starts at id {} but id {expected} comes next",
                        range.first_id
                    )));
                }
                range_record(
                    &mut line,
                    index,
                    range.count,
                    range.first_id,
                    range.last_id,
                    &range.nodes,
                );
                for (size, hash) in &range.nodes {
                    frontier
                        .append_node(size.trailing_zeros(), *hash)
                        .map_err(|e| diverged(format!("the range at leaf {index}: {e}")))?;
                }
                expected = range.last_id + 1;
                index += range.count;
            } else {
                let Some(row) = cursor.next(live, captured)? else {
                    return Err(diverged(format!(
                        "the log holds no row for insertion id {expected} (leaf {index}) that \
                         the head covers"
                    )));
                };
                if row.id != expected {
                    return Err(diverged(format!(
                        "leaf {index} should hold insertion id {expected} but the log has id {}",
                        row.id
                    )));
                }
                let leaf = row.record(&mut line, index)?;
                let _ = frontier.append_leaf(leaf);
                expected += 1;
                index += 1;
            }
            out.write_all(&line)?;
        }
        if gaps.peek().is_some() || ranges.peek().is_some() {
            return Err(diverged(
                "a gap or range record is never reached by the walk of the leaves".into(),
            ));
        }
        if frontier.size() != head.size {
            return Err(diverged(format!(
                "the records cover {} leaves, the head {}",
                frontier.size(),
                head.size
            )));
        }
        Ok(frontier.root())
    }

    /// `receipts.jsonl` (and `unreceipted.jsonl` when a keyless scrub left a hint). Returns
    /// `leaf_count_at_backfill`, which the index states beside the one backfill receipt.
    fn write_receipts(
        &self,
        spool: &mut Spool,
        reader: &Connection,
        captured: &Captured,
    ) -> Result<u64, ExportError> {
        let mut member = spool.member("receipts.jsonl")?;
        let mut backfill: Option<u64> = None;
        let mut unreceipted = Vec::new();
        in_read(reader, || {
            check_counters(reader, captured)?;
            let mut statement = reader.prepare(
                "SELECT kind, body FROM tlog_receipt
                 WHERE kind IN ('backfill', 'resume', 'expiry', 'scrub')
                 ORDER BY CASE kind WHEN 'backfill' THEN 0 WHEN 'resume' THEN 1
                                    WHEN 'expiry' THEN 2 ELSE 3 END, key, seq",
            )?;
            let mut found = statement.query([])?;
            while let Some(row) = found.next()? {
                let (kind, line): (String, String) = (row.get(0)?, row.get(1)?);
                if kind == "backfill" {
                    backfill =
                        receipt_field(&line, "leaf_count_at_backfill").and_then(|n| n.parse().ok());
                }
                member.write_all(line.as_bytes())?;
                member.write_all(b"\n")?;
            }
            let mut statement = reader
                .prepare("SELECT insertion_id FROM tlog_unreceipted ORDER BY insertion_id")?;
            let mut found = statement.query([])?;
            while let Some(row) = found.next()? {
                unreceipted.push(row.get::<_, i64>(0)?);
            }
            Ok(())
        })?;
        spool.done(member)?;
        let backfill = backfill.ok_or_else(|| {
            ExportError::StoreUnreadable("the store holds no backfill receipt".into())
        })?;
        if !unreceipted.is_empty() {
            let mut line = Vec::new();
            for id in unreceipted {
                unreceipted_line(&mut line, id);
            }
            spool.whole("unreceipted.jsonl", &line)?;
        }
        Ok(backfill)
    }

    /// The tar (or tar.gz) of the spool, in the order the contract fixes: the index, its
    /// signature, then the inventory by path.
    fn write_archive(
        &self,
        work: &Work,
        spool: &Spool,
        index: &[u8],
        signature: &[u8],
    ) -> Result<(), ExportError> {
        let file = OpenOptions::new().write(true).open(&work.partial)?;
        let mut sink: Box<dyn ArchiveSink> = match work.form {
            BundleForm::TarGz => Box::new(flate2::write::GzEncoder::new(
                BufWriter::new(file),
                flate2::Compression::default(),
            )),
            _ => Box::new(BufWriter::new(file)),
        };
        let limit = spool.limit.unwrap_or(MAX_ARCHIVE_MEMBER_BYTES);
        let mut put = |name: &str, size: u64, from: &mut dyn Read| -> Result<(), ExportError> {
            if size > limit {
                return Err(ExportError::ArchiveMemberTooLarge {
                    member: name.to_owned(),
                    limit,
                });
            }
            sink.write_all(&ustar_header(name, size)?)?;
            let copied = std::io::copy(from, &mut sink)?;
            if copied != size {
                return Err(ExportError::Io(format!(
                    "{name} changed while it was archived ({copied} bytes, {size} expected)"
                )));
            }
            sink.write_all(&vec![0u8; ustar_padding(size)])?;
            Ok(())
        };
        put(INDEX_MEMBER, index.len() as u64, &mut &index[..])?;
        put(
            INDEX_SIGNATURE_MEMBER,
            signature.len() as u64,
            &mut &signature[..],
        )?;
        let mut members: Vec<&IndexMember> = spool.members.iter().collect();
        members.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
        for member in members {
            let mut from = File::open(spool.root.join(&member.path))?;
            put(&member.path, member.bytes, &mut from)?;
        }
        sink.write_all(&[0u8; 1024])?;
        sink.finish()?;
        Ok(())
    }
}

/// A writer that can be finished: flush, and for gzip write the trailer; then sync the file.
trait ArchiveSink: Write {
    fn finish(&mut self) -> std::io::Result<()>;
}

impl ArchiveSink for BufWriter<File> {
    fn finish(&mut self) -> std::io::Result<()> {
        self.flush()?;
        self.get_ref().sync_all()
    }
}

impl ArchiveSink for flate2::write::GzEncoder<BufWriter<File>> {
    fn finish(&mut self) -> std::io::Result<()> {
        self.try_finish()?;
        self.get_mut().flush()?;
        self.get_ref().get_ref().sync_all()
    }
}
