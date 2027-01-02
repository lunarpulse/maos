//! Story 36.2-D — the host adapter of the checkpoint cycle (`tree_store.module`).
//!
//! `maos-tlog` owns the SQL against the tree-store tables, the cycle and the signer-state rules;
//! this module owns what only the adapter can see: the connections, the fair mutex, the rotation
//! gate and the sealed segment files.
//!
//! * [`TransparencyLogAdapter::start_evidence`] activates the evidence store (serve only, contract
//!   `r14_serve_only`) or attaches to an active one (an offline command), takes the cycle lock,
//!   compares the signer file with the database and checks the segment files.
//! * [`TransparencyLogAdapter::run_cycle`] is one tick; [`TransparencyLogAdapter::run_checkpoint_loop`]
//!   is the cycle task the Host and the paired benchmark both run.
//! * The raw reader opens each sealed segment read-only under the rotation gate, only while the
//!   registry is read and the files are opened, and reads rows from the file it opened: a window
//!   read after a rename of the same segment sees the old file, and the commit guard of the cycle
//!   (`registry_generation`, `tlog_op`) discards it. A connection is never kept across windows.
//! * The cycle writes through the adapter's fair mutex, one transaction per window, exactly like
//!   an append; hashing and signing happen in `maos-tlog` with no lock held.
//!
//! A forced checkpoint (`force_checkpoint`) asks a running tick to yield between two windows, so a
//! backfill of hours never makes a scrub, an export or `maosctl audit checkpoint` wait for it.

// maos-control: checkpoint_coverage

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use maos_tlog::activate::{activate, install_triggers, new_origin, random_log_id, NewOrigin};
use maos_tlog::continuity::{inspect, reconcile_ahead, ContinuityBreak, Inspection};
use maos_tlog::cycle_lock::{self, CycleLock};
use maos_tlog::resume::{resume, Abandon, ResumeError, ResumeHead, ResumeOutcome};
use maos_tlog::signer_state;
use maos_tlog::since::{answer, Since};
use maos_tlog::{
    read_state, ClearColumns, CommittedColumns, CycleError, CycleHost, CycleReport, Cycler,
    ExpiredRange, OsSalts, PublishedHead, RawRow, RawWindow, RowsById, Signer, Stop, StoreLeaves,
    SystemClock, Value,
};
use rusqlite::{params, Connection};

use super::rotation::read_registry;
use super::{
    open_log_connection, AuditError, FrameKind, FrameOrigin, LogRole, TransparencyLogAdapter,
};

/// The Host key (`[host] audit_checkpoint_interval_secs`) and its environment name.
pub const ENV_CHECKPOINT_INTERVAL_SECS: &str = "MAOS_AUDIT_CHECKPOINT_INTERVAL_SECS";
/// The interval when the key is absent.
pub const DEFAULT_CHECKPOINT_INTERVAL: Duration = Duration::from_secs(60);
const MIN_INTERVAL_SECS: u64 = 10;
const MAX_INTERVAL_SECS: u64 = 86_400;
/// A window stops taking rows once the payloads it holds add up to this many bytes (at least one
/// row is always taken). The window of 1,024 rows is a contract constant; a log of large payloads
/// gets a shorter one, so the memory of a window is bounded by this figure and one row.
pub const WINDOW_BYTES_CAP: usize = 32 * 1024 * 1024;
/// How often the checkpoint pruning job runs.
const PRUNE_EVERY: Duration = Duration::from_secs(3600);
/// How long the loop sleeps between looks at its shutdown flag.
/// The wait after a tick that gave up on discarded windows.
/// How often a running backfill tells the operator how far it is.
const PROGRESS_EVERY: Duration = Duration::from_secs(60);
const RETRY_AFTER_DISCARDS: Duration = Duration::from_millis(250);
const SLEEP_SLICE: Duration = Duration::from_millis(250);

/// How often the Host signs a head, or `none`: the Host neither activates the evidence store nor
/// runs a cycle (the dormant behaviour).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckpointInterval {
    Every(Duration),
    Off,
}

/// Parse the Host key: whole seconds from 10 to 86,400, or `none`.
pub fn parse_checkpoint_interval(value: &str) -> Result<CheckpointInterval, String> {
    let text = value.trim();
    if text == "none" {
        return Ok(CheckpointInterval::Off);
    }
    let secs: u64 = text
        .parse()
        .map_err(|_| format!("`{value}` is not a whole number of seconds or `none`"))?;
    if !(MIN_INTERVAL_SECS..=MAX_INTERVAL_SECS).contains(&secs) {
        return Err(format!(
            "`{value}` is outside {MIN_INTERVAL_SECS} to {MAX_INTERVAL_SECS} seconds"
        ));
    }
    Ok(CheckpointInterval::Every(Duration::from_secs(secs)))
}

/// Why an evidence operation did not happen.
#[derive(Debug, thiserror::Error)]
pub enum EvidenceError {
    #[error("the Transparency Log is not a file with an audit directory")]
    NotFileBacked,
    #[error("checkpoint_cycle_busy: another process runs the checkpoint cycle of this database")]
    CycleBusy,
    #[error("evidence_not_active: the evidence store was never activated (`maos serve` does it)")]
    NotActive,
    #[error("the evidence store is not started on this adapter")]
    NotStarted,
    #[error("{0}")]
    Continuity(ContinuityBreak),
    #[error("{0}")]
    Cycle(#[from] CycleError),
    #[error("{0}")]
    Resume(#[from] ResumeError),
    #[error("signer state file: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Audit(#[from] AuditError),
}

impl EvidenceError {
    /// The error code an operator sees (`docs/errors/error-catalog.json`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::CycleBusy => "checkpoint_cycle_busy",
            Self::Continuity(_) => "checkpoint_continuity_broken",
            Self::Cycle(CycleError::Signer(_)) => "checkpoint_key_unavailable",
            Self::Resume(ResumeError::WouldAbandon { .. }) => "checkpoint_resume_would_abandon",
            Self::Resume(ResumeError::ForeignOrigin) => "checkpoint_continuity_broken",
            Self::NotActive => "evidence_not_active",
            _ => "checkpoint_store_unreadable",
        }
    }
}

/// How [`TransparencyLogAdapter::start_evidence`] treats a database with no evidence store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceMode {
    /// `maos serve`: activate (or continue an interrupted activation).
    Activate,
    /// An offline command: the store must already be active.
    Attach,
}

/// What a start found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EvidenceStart {
    Running {
        log_id: [u8; 16],
        /// The key list of the signer file could not be updated (the audit key is unavailable).
        key_warning: Option<String>,
    },
    /// Continuity is broken: no head is signed and the state reads `degraded_continuity`.
    Broken(ContinuityBreak),
    /// Activation waits for boot recovery to finish a sealed scrub; try again.
    Waiting(String),
    /// [`EvidenceMode::Attach`] found no active store.
    NotActive,
}

/// A registered unexpired segment whose file is missing or has another size than it records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegmentFault {
    pub seq: u64,
    pub file: String,
    pub problem: String,
}

/// An episode of failed checkpoints (`checkpoint.failed` written once, `checkpoint.recovered`
/// once at its end).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointFailure {
    pub code: &'static str,
    pub message: String,
}

/// The signed root and the root recomputed from the rows at the signed size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recomputed {
    pub size: u64,
    pub signed_root: [u8; 32],
    pub recomputed_root: [u8; 32],
}

/// `backfill_progress` of the status.
#[derive(Debug, Clone, PartialEq)]
pub struct BackfillProgress {
    pub leafed_through_id: i64,
    pub backfill_target_id: i64,
    pub rows_done: i64,
    /// Over the last 100 windows; `None` before two windows were read.
    pub rows_per_second: Option<f64>,
    pub eta_secs: Option<u64>,
}

/// The evidence states of the audit status as typed values (story 36.5 shows them;
/// `story_rulings_v1_6_0.r7_no_status_command`).
#[derive(Debug, Clone, PartialEq)]
pub struct EvidenceState {
    /// The evidence store is started on this adapter.
    pub running: bool,
    pub degraded_continuity: Option<ContinuityBreak>,
    pub degraded_segment_files: Option<Vec<SegmentFault>>,
    pub degraded_backfill: Option<BackfillProgress>,
    pub failing: Option<CheckpointFailure>,
    /// `degraded_erasure_recovery`, `scrub_unreceipted` and `scrub_wal_pending`.
    pub erasure: super::ErasureState,
}

#[derive(Debug, Default)]
struct RuntimeState {
    continuity: Option<ContinuityBreak>,
    segment_faults: Vec<SegmentFault>,
    failure: Option<CheckpointFailure>,
    /// The `checkpoint.failed` row of the open episode is in the log (a full disk can refuse it;
    /// it is then tried again at the next failure and no `checkpoint.recovered` row is written
    /// for an episode that has no start).
    failed_row_written: bool,
    last_prune: Option<Instant>,
    /// `(when, after_id)` of the last 100 window reads.
    samples: VecDeque<(Instant, i64)>,
}

/// The adapter's evidence runtime: its lock, signer, cycle state and status.
#[derive(Default)]
pub(super) struct CheckpointRuntime {
    started: AtomicBool,
    stop: AtomicBool,
    forced: AtomicUsize,
    lock: Mutex<Option<CycleLock>>,
    signer: Mutex<Option<Arc<dyn Signer + Send + Sync>>>,
    cycler: Mutex<Cycler>,
    clock: SystemClock,
    reader: Mutex<Option<Connection>>,
    state: Mutex<RuntimeState>,
    /// `(wait, hold)` in nanoseconds of every window's turn on the adapter mutex.
    write_probe: Mutex<Vec<(u64, u64)>>,
    /// The export-ask queue of each witness worker (story 37.4).
    pub(super) witnesses: Mutex<Vec<super::witness::Mailbox>>,
    /// The witnesses this process is configured with, and the verifier of their lines (story 37.12).
    pub(super) witness_config: Mutex<Option<Arc<super::witness::WitnessConfig>>>,
}

/// What the cycle's writes cost the appenders: for each window's write, how long it waited for
/// the adapter mutex and how long it held it. The hold covers the whole transaction (`BEGIN
/// IMMEDIATE`, the inserts, the commit and its fsync), so it bounds the time the SQLite write
/// lock is held. Measurement only (the paired benchmark reads it).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CycleWriteStats {
    pub writes: u64,
    pub wait_p50_ns: u64,
    pub wait_p99_ns: u64,
    pub wait_max_ns: u64,
    pub hold_p50_ns: u64,
    pub hold_p99_ns: u64,
    pub hold_max_ns: u64,
    pub hold_total_ns: u64,
}

impl std::fmt::Debug for CheckpointRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CheckpointRuntime")
            .field("started", &self.started)
            .finish_non_exhaustive()
    }
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn host_error(error: impl std::fmt::Display) -> CycleError {
    CycleError::Host(error.to_string())
}

pub(super) fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_nanos()).ok())
        .unwrap_or(0)
}

/// Run `f` inside one read transaction, so the registry and the live rows it reads are one
/// snapshot.
fn in_snapshot<T>(
    conn: &Connection,
    f: impl FnOnce() -> Result<T, CycleError>,
) -> Result<T, CycleError> {
    conn.execute_batch("BEGIN")?;
    let out = f();
    // A read transaction has nothing to commit; ending it cannot change the result.
    let _ = conn.execute_batch("COMMIT");
    out
}

/// The highest committed insertion id across sealed segments, expired ranges and the live log.
pub(super) fn high_water_on(conn: &Connection) -> Result<i64, CycleError> {
    let live: i64 = conn.query_row(
        "SELECT coalesce(max(rowid), 0) FROM transparency_log",
        [],
        |row| row.get(0),
    )?;
    let sealed = read_registry(conn)
        .map_err(host_error)?
        .iter()
        .map(|segment| segment.last_rowid)
        .max()
        .unwrap_or(0);
    Ok(live.max(sealed))
}

const ROW_COLUMNS: &str = "rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, kind, origin, \
    from_spirit_id, to_spirit_id, capability_token, intent, correlation_id, payload_redacted";

/// Append up to `limit` rows with ids in `(after_id, upto_id]` of one database to `out`, in id
/// order. Returns whether the window is full (row limit or byte cap reached).
fn select_rows(
    conn: &Connection,
    after_id: i64,
    upto_id: i64,
    limit: usize,
    byte_cap: usize,
    bytes: &mut usize,
    out: &mut Vec<RawRow>,
) -> Result<bool, CycleError> {
    let room = limit.saturating_sub(out.len());
    if room == 0 {
        return Ok(true);
    }
    let mut statement = conn.prepare(&format!(
        "SELECT {ROW_COLUMNS} FROM transparency_log WHERE rowid > ?1 AND rowid <= ?2
         ORDER BY rowid LIMIT ?3"
    ))?;
    let mut found = statement.query(params![
        after_id,
        upto_id,
        i64::try_from(room).unwrap_or(i64::MAX)
    ])?;
    while let Some(row) = found.next()? {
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
        let payload = match committed.payload_redacted {
            Value::Text(b) | Value::Blob(b) => b.len(),
            _ => 0,
        };
        out.push(RawRow::encode(row.get(0)?, &clear, &committed)?);
        *bytes = bytes.saturating_add(payload + 128);
        if *bytes >= byte_cap {
            return Ok(true);
        }
    }
    Ok(out.len() >= limit)
}

fn manifest_digest(hex: &str) -> Result<[u8; 32], CycleError> {
    maos_tlog::receipt::unhex(hex)
        .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
        .ok_or_else(|| CycleError::Corrupt(format!("manifest_sha256 `{hex}` is not 32 bytes")))
}

/// The SQLite header of a segment records its size in pages; a file whose length differs was
/// truncated or appended to. A file in WAL mode, or whose header was not updated by its last
/// commit, records nothing reliable and passes on existence.
fn header_size_problem(path: &Path, len: u64) -> std::io::Result<Option<String>> {
    use std::io::Read;
    let mut head = [0u8; 100];
    let read = std::fs::File::open(path)?.read(&mut head)?;
    if read < head.len() {
        return Ok(Some(format!(
            "the file is {len} bytes, shorter than a database header"
        )));
    }
    let word = |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    let page_size = match u16::from_be_bytes([head[16], head[17]]) {
        1 => 65_536,
        n => u64::from(n),
    };
    let (change, pages, valid_for) = (word(24), word(28), word(92));
    if head[18] == 2 || head[19] == 2 || pages == 0 || valid_for != change {
        return Ok(None);
    }
    let expected = u64::from(pages) * page_size;
    Ok(
        (len != expected)
            .then(|| format!("the file is {len} bytes, its header records {expected}")),
    )
}

/// Raw rows by insertion id for the leaf source of the signer-state comparison and `resume`.
pub(super) struct AdapterRows<'a>(pub(super) &'a TransparencyLogAdapter);

impl RowsById for AdapterRows<'_> {
    fn rows_between(&self, first_id: i64, last_id: i64) -> Result<Vec<RawRow>, CycleError> {
        // A window ends at the end of one sealed file, so the range is read window by window.
        let mut rows = Vec::new();
        let mut after = first_id - 1;
        while after < last_id {
            let window = self
                .0
                .read_range(after, last_id, usize::MAX, usize::MAX, false)?;
            rows.extend(window.rows);
            if window.last_id <= after {
                break;
            }
            after = window.last_id;
        }
        Ok(rows)
    }
}

/// The adapter as the cycle's host.
pub(super) struct AdapterHost<'a>(pub(super) &'a TransparencyLogAdapter);

impl CycleHost for AdapterHost<'_> {
    fn target_id(&mut self) -> Result<i64, CycleError> {
        self.0
            .with_reader(|conn| in_snapshot(conn, || high_water_on(conn)))
    }

    fn read_window(
        &mut self,
        after_id: i64,
        target_id: i64,
        max_rows: usize,
    ) -> Result<RawWindow, CycleError> {
        {
            let mut state = lock(&self.0.checkpoint_rt.state);
            if state.samples.len() == 100 {
                state.samples.pop_front();
            }
            state.samples.push_back((Instant::now(), after_id));
        }
        self.0
            .read_range(after_id, target_id, max_rows, WINDOW_BYTES_CAP, true)
    }

    fn read(
        &mut self,
        f: &mut dyn FnMut(&Connection) -> Result<(), CycleError>,
    ) -> Result<(), CycleError> {
        self.0.with_reader(|conn| f(conn))
    }

    fn write(
        &mut self,
        f: &mut dyn FnMut(&mut Connection) -> Result<(), CycleError>,
    ) -> Result<(), CycleError> {
        let asked = Instant::now();
        let mut inner = self.0.inner.lock();
        let got = Instant::now();
        let _rank = maos_tlog::erasure_lock::held(maos_tlog::erasure_lock::Rank::Inner);
        let out = f(&mut inner.conn);
        drop(inner);
        let (wait, hold) = (got - asked, got.elapsed());
        let mut probe = lock(&self.0.checkpoint_rt.write_probe);
        if probe.len() < 1_000_000 {
            probe.push((wait.as_nanos() as u64, hold.as_nanos() as u64));
        }
        out
    }
}

impl TransparencyLogAdapter {
    pub(super) fn evidence_dir(&self) -> Result<PathBuf, EvidenceError> {
        self.audit_dir()
            .map(Path::to_path_buf)
            .ok_or(EvidenceError::NotFileBacked)
    }

    pub(super) fn live_path(&self) -> Result<PathBuf, CycleError> {
        let inner = self.inner.lock();
        inner
            .conn
            .path()
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| host_error("the Transparency Log is not a file"))
    }

    /// Run `f` on the cycle's read connection, opened on first use. No write lock is held.
    fn with_reader<T>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T, CycleError>,
    ) -> Result<T, CycleError> {
        let mut slot = lock(&self.checkpoint_rt.reader);
        let conn = match slot.take() {
            Some(conn) => conn,
            None => open_log_connection(&self.live_path()?, LogRole::ReadOnly)?,
        };
        let out = f(&conn);
        *slot = Some(conn);
        out
    }

    /// Rows and expired ranges with ids in `(after_id, upto_id]`, in insertion order, from ONE
    /// registry snapshot, at most `max_rows` rows and about `byte_cap` payload bytes (at least one
    /// row). The window ends at the end of the first sealed segment it reaches, or at the live log.
    pub(super) fn read_range(
        &self,
        after_id: i64,
        upto_id: i64,
        max_rows: usize,
        byte_cap: usize,
        with_expired: bool,
    ) -> Result<RawWindow, CycleError> {
        let segments_dir = self
            .segments_dir
            .clone()
            .ok_or_else(|| host_error("this Transparency Log has no segment directory"))?;
        // Lock order: the gate, then nothing of the adapter's (the reader is a connection of its
        // own). The gate is held while the registry is read and the files are opened.
        let gate = self.gate();
        self.with_reader(move |live| {
            in_snapshot(live, || {
                let registry = read_registry(live).map_err(host_error)?;
                let mut sources: Vec<Source> = Vec::new();
                // A window opens at most ONE sealed file: the first unexpired segment that
                // overlaps it, and ends at that segment's last id. Opening every remaining
                // segment for each window held the gate and one descriptor per segment for the
                // whole backfill (more than the process may have open, with many segments).
                let mut clamp: Option<i64> = None;
                for segment in &registry {
                    if segment.last_rowid <= after_id || segment.after_rowid >= upto_id {
                        continue;
                    }
                    match segment.expired_at_ns {
                        Some(_) => {
                            if with_expired
                                && segment.after_rowid >= after_id
                                && segment.last_rowid <= upto_id
                            {
                                sources.push(Source::Expired(ExpiredRange {
                                    first_id: segment.after_rowid + 1,
                                    last_id: segment.last_rowid,
                                    manifest_sha256: manifest_digest(&segment.manifest_sha256)?,
                                }));
                            }
                        }
                        None => {
                            let conn = open_log_connection(
                                &segments_dir.join(segment.file_name()),
                                LogRole::ReadOnly,
                            )
                            .map_err(|error| {
                                host_error(format!(
                                    "sealed segment {} is unavailable: {error}",
                                    segment.seq
                                ))
                            })?;
                            sources.push(Source::Sealed(conn));
                            clamp = Some(segment.last_rowid);
                            break;
                        }
                    }
                }
                drop(gate);
                let upto_id = clamp.map_or(upto_id, |end| end.min(upto_id));
                let mut rows = Vec::new();
                let mut expired = Vec::new();
                let mut bytes = 0usize;
                let mut full = false;
                for source in &sources {
                    if full {
                        break;
                    }
                    match source {
                        Source::Expired(range) => expired.push(*range),
                        Source::Sealed(conn) => {
                            full = select_rows(
                                conn, after_id, upto_id, max_rows, byte_cap, &mut bytes, &mut rows,
                            )?;
                        }
                    }
                }
                if !full && clamp.is_none() {
                    select_rows(
                        live, after_id, upto_id, max_rows, byte_cap, &mut bytes, &mut rows,
                    )?;
                }
                let last_row = rows.last().map_or(after_id, RawRow::insertion_id);
                let last_expired = expired
                    .last()
                    .map_or(after_id, |r: &ExpiredRange| r.last_id);
                // A window that ended at its sealed file covers the file to its last id, rows or no
                // rows, so the next window starts in the next file.
                let covered = if full {
                    after_id
                } else {
                    clamp.map_or(after_id, |_| upto_id)
                };
                Ok(RawWindow {
                    rows,
                    expired,
                    last_id: last_row.max(last_expired).max(covered),
                })
            })
        })
    }

    /// Every registered unexpired segment must exist with the size its header records. A segment
    /// that a pending operation is replacing is left out: boot recovery explains its staged file.
    pub fn check_segment_files(&self) -> Result<Vec<SegmentFault>, AuditError> {
        let Some(dir) = self.segments_dir.clone() else {
            return Ok(Vec::new());
        };
        let (registry, pending, unlinking) = {
            let inner = self.inner.lock();
            let io = |e: CycleError| AuditError::Io(std::io::Error::other(e.to_string()));
            // A segment whose expiry is authorised has its files unlinked by the expiry, which
            // the next pass finishes: its missing file is no fault.
            let unlinking: Vec<i64> = if maos_tlog::store_active(&inner.conn).map_err(io)? {
                maos_tlog::expiry::read_expired_index(&inner.conn)
                    .map_err(io)?
                    .into_iter()
                    .filter(|(_, state)| {
                        matches!(
                            state,
                            maos_tlog::ExpiryState::Receipted | maos_tlog::ExpiryState::Unlinking
                        )
                    })
                    .map(|(seq, _)| seq)
                    .collect()
            } else {
                Vec::new()
            };
            (
                read_registry(&inner.conn)?,
                maos_tlog::op::pending_ops(&inner.conn).map_err(io)?,
                unlinking,
            )
        };
        let mut faults = Vec::new();
        for segment in registry.iter().filter(|s| s.expired_at_ns.is_none()) {
            if pending
                .iter()
                .any(|op| u64::try_from(op.seq) == Ok(segment.seq))
                || unlinking.contains(&(segment.seq as i64))
            {
                continue;
            }
            let path = dir.join(segment.file_name());
            let problem = match std::fs::metadata(&path) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    Some("the file is missing".to_owned())
                }
                Err(error) => Some(format!("the file cannot be read: {error}")),
                Ok(meta) if !meta.is_file() => Some("the path is not a file".to_owned()),
                Ok(meta) => header_size_problem(&path, meta.len())
                    .unwrap_or_else(|error| Some(format!("the file cannot be read: {error}"))),
            };
            if let Some(problem) = problem {
                faults.push(SegmentFault {
                    seq: segment.seq,
                    file: segment.file_name(),
                    problem,
                });
            }
        }
        Ok(faults)
    }

    /// Activate the evidence store, or attach to an active one, and start the cycle owner.
    ///
    /// Takes `tlog.cycle.lock` (`CycleBusy` when another process holds it), compares the signer
    /// file with the database, reconciles a database that is ahead, installs the writer-interlock
    /// triggers, checks the segment files and installs `signer` for scrubs and expiry. A store that
    /// is not active is activated in [`EvidenceMode::Activate`] only, and only once boot recovery has
    /// finished every sealed scrub (`Waiting` otherwise). `record_keys` brings the key list of the
    /// signer file up to date with the seed.
    pub fn start_evidence(
        &self,
        mode: EvidenceMode,
        signer: Arc<dyn Signer + Send + Sync>,
        record_keys: &dyn Fn() -> Result<(), String>,
    ) -> Result<EvidenceStart, EvidenceError> {
        let rt = &self.checkpoint_rt;
        let dir = self.evidence_dir()?;
        self.hold_cycle_lock(&dir)?;
        let inspection = {
            let inner = self.inner.lock();
            inspect(&inner.conn, &dir)?
        };
        // An activation that was interrupted after its store was built (a killed first start, or
        // `new-origin`, which leaves the store built and the first head unsigned) continues from
        // that store: the cycle backfills it. Rebuilding would drop the windows already leafed.
        let store_built = match &inspection {
            Inspection::Interrupted {
                log_id,
                marker_durable: true,
            } => {
                let inner = self.inner.lock();
                read_state(&inner.conn)?.is_some_and(|state| state.log_id == *log_id)
            }
            _ => false,
        };
        match inspection {
            Inspection::Healthy(_) | Inspection::DatabaseAhead { .. } => {}
            Inspection::Interrupted { .. } if store_built => {}
            Inspection::Dormant | Inspection::Interrupted { .. } => {
                if mode == EvidenceMode::Attach {
                    return Ok(EvidenceStart::NotActive);
                }
                let mut inner = self.inner.lock();
                let _rank = maos_tlog::erasure_lock::held(maos_tlog::erasure_lock::Rank::Inner);
                match maos_tlog::op::check_activation_allowed(&inner.conn) {
                    Ok(()) => {}
                    Err(CycleError::Host(why)) => return Ok(EvidenceStart::Waiting(why)),
                    Err(other) => return Err(other.into()),
                }
                // Held for the whole step, so no append lands between the high-water mark and the
                // transaction that records it.
                let high = high_water_on(&inner.conn)?;
                activate(
                    &mut inner.conn,
                    &dir,
                    random_log_id()?,
                    &mut || Ok(high),
                    &mut |_| Ok(()),
                )?;
            }
            Inspection::Broken(broken) => return Ok(self.set_broken(broken)),
        }
        if let Err(broken) = self.settle(&dir)? {
            return Ok(self.set_broken(broken));
        }
        {
            let inner = self.inner.lock();
            install_triggers(&inner.conn).map_err(CycleError::from)?;
        }
        let key_warning = record_keys().err();
        let (log_id, failing) = self.with_reader(|conn| {
            let state = read_state(conn)?.ok_or(CycleError::StateAbsent)?;
            let failing: i64 =
                conn.query_row("SELECT failing FROM tlog_state WHERE id = 1", [], |r| {
                    r.get(0)
                })?;
            Ok((state.log_id, failing != 0))
        })?;
        let faults = self.check_segment_files()?;
        {
            let mut state = lock(&rt.state);
            state.segment_faults = faults;
            if failing && state.failure.is_none() {
                state.failed_row_written = true;
                state.failure = Some(CheckpointFailure {
                    code: "checkpoint_store_unreadable",
                    message: "a failure episode from before the restart is open".to_owned(),
                });
            }
        }
        *lock(&rt.signer) = Some(Arc::clone(&signer));
        // Scrubs and expiry sign through the same object. One is installed once per adapter.
        let _ = self.install_evidence_signer(signer);
        rt.started.store(true, Ordering::SeqCst);
        Ok(EvidenceStart::Running {
            log_id,
            key_warning,
        })
    }

    fn set_broken(&self, broken: ContinuityBreak) -> EvidenceStart {
        lock(&self.checkpoint_rt.state).continuity = Some(broken.clone());
        EvidenceStart::Broken(broken)
    }

    fn hold_cycle_lock(&self, dir: &Path) -> Result<(), EvidenceError> {
        let mut slot = lock(&self.checkpoint_rt.lock);
        if slot.is_none() {
            *slot = Some(cycle_lock::try_acquire(dir)?.ok_or(EvidenceError::CycleBusy)?);
        }
        Ok(())
    }

    /// Compare the signer file with the database and settle a database that is ahead.
    /// `Ok(Err(break))`: continuity is broken.
    fn settle(&self, dir: &Path) -> Result<Result<(), ContinuityBreak>, EvidenceError> {
        match self.with_reader(|conn| inspect(conn, dir))? {
            Inspection::Healthy(_) => Ok(Ok(())),
            Inspection::Broken(broken) => Ok(Err(broken)),
            Inspection::DatabaseAhead { signer, db } => {
                // Its own connection: the leaf source reads through the adapter's reader.
                let reader = open_log_connection(&self.live_path()?, LogRole::ReadOnly)
                    .map_err(CycleError::from)?;
                let leaves = StoreLeaves {
                    conn: &reader,
                    rows: AdapterRows(self),
                };
                match reconcile_ahead(&reader, &signer, &db, &leaves)? {
                    Ok(next) => {
                        signer_state::write(dir, &next)?;
                        Ok(Ok(()))
                    }
                    Err(broken) => Ok(Err(broken)),
                }
            }
            // Activated, no head yet: the marker is durable and the first head is still to come.
            Inspection::Interrupted {
                marker_durable: true,
                ..
            } => Ok(Ok(())),
            Inspection::Interrupted { .. } => Ok(Err(ContinuityBreak {
                case: maos_tlog::continuity::BreakCase::SignerAbsent,
                detail: "the signer state file is missing before the first head".to_owned(),
            })),
            Inspection::Dormant => Err(CycleError::StateAbsent.into()),
        }
    }

    /// Ask a running tick to end within one window (shutdown).
    pub fn request_checkpoint_stop(&self) {
        self.checkpoint_rt.stop.store(true, Ordering::SeqCst);
    }

    /// Whether the evidence store is started on this adapter (the export waits for it).
    pub(super) fn evidence_started(&self) -> bool {
        self.checkpoint_rt.started.load(Ordering::SeqCst)
    }

    pub(super) fn started_signer(&self) -> Result<Arc<dyn Signer + Send + Sync>, EvidenceError> {
        if !self.checkpoint_rt.started.load(Ordering::SeqCst) {
            return Err(EvidenceError::NotStarted);
        }
        lock(&self.checkpoint_rt.signer)
            .clone()
            .ok_or(EvidenceError::NotStarted)
    }

    /// One tick of the cycle: leaf rows up to the target in windows, sign heads, and keep the
    /// failure episode: one `checkpoint.failed` row when a tick fails, one `checkpoint.recovered`
    /// row when a tick signs again (E36-REQ-12). A failed tick never stops appends.
    ///
    /// `should_stop` is polled between windows.
    pub fn run_cycle(&self, should_stop: &dyn Fn() -> bool) -> Result<CycleReport, EvidenceError> {
        let rt = &self.checkpoint_rt;
        let signer = self.started_signer()?;
        if let Some(broken) = lock(&rt.state).continuity.clone() {
            return Err(EvidenceError::Continuity(broken));
        }
        let dir = self.evidence_dir()?;
        let mut cycler = lock(&rt.cycler);
        if let Err(broken) = self.settle(&dir)? {
            lock(&rt.state).continuity = Some(broken.clone());
            return Err(EvidenceError::Continuity(broken));
        }
        let stop = || {
            should_stop() || rt.stop.load(Ordering::SeqCst) || rt.forced.load(Ordering::SeqCst) > 0
        };
        let outcome = cycler.run_until(
            &mut AdapterHost(self),
            &*signer,
            &rt.clock,
            &mut OsSalts,
            &stop,
        );
        drop(cycler);
        match outcome {
            Ok(report) => {
                self.note_success(&report);
                self.prune_if_due();
                Ok(report)
            }
            Err(error) => {
                self.note_failure(&error);
                Err(error.into())
            }
        }
    }

    fn set_failing(&self, failing: bool) {
        let inner = self.inner.lock();
        // The flag is a convenience for the next start; a failed update changes nothing else.
        let _ = inner.conn.execute(
            "UPDATE tlog_state SET failing = ?1 WHERE id = 1",
            [i64::from(failing)],
        );
    }

    fn note_failure(&self, error: &CycleError) {
        let (code, message) = match error {
            CycleError::Signer(why) => ("checkpoint_key_unavailable", why.clone()),
            CycleError::Continuity(why) => {
                lock(&self.checkpoint_rt.state).continuity = Some(ContinuityBreak {
                    case: maos_tlog::continuity::BreakCase::NotAnExtension,
                    detail: why.clone(),
                });
                ("checkpoint_continuity_broken", why.clone())
            }
            other => ("checkpoint_store_unreadable", other.to_string()),
        };
        let first = {
            let mut state = lock(&self.checkpoint_rt.state);
            let first = state.failure.is_none();
            state.failure = Some(CheckpointFailure {
                code,
                message: message.clone(),
            });
            first
        };
        let announced = lock(&self.checkpoint_rt.state).failed_row_written;
        if first || !announced {
            let written = self.try_journal(
                "checkpoint.failed",
                serde_json::json!({ "code": code, "message": message }),
            );
            if written {
                lock(&self.checkpoint_rt.state).failed_row_written = true;
                self.set_failing(true);
            }
        }
    }

    /// Append a journal row and say whether it landed. The append panics when SQLite refuses the
    /// write (kernel policy for frames that must be logged); a telemetry row of the cycle is not
    /// such a frame, and the cycle is exactly what has to go on through a full disk, so the panic
    /// is caught here and the row is tried again at the next failure.
    pub(super) fn try_journal(&self, intent: &str, payload: serde_json::Value) -> bool {
        let text = payload.to_string();
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _logged = self.insert_frame_event(
                FrameKind::TelemetryEvent,
                0,
                None,
                intent,
                text.as_bytes(),
                FrameOrigin::Kernel,
            );
        }))
        .is_ok()
    }

    fn note_success(&self, report: &CycleReport) {
        if report.heads.is_empty() && !report.backfill_receipt {
            return;
        }
        let announced = {
            let mut state = lock(&self.checkpoint_rt.state);
            let was_failing = state.failure.take().is_some();
            let announced = was_failing && state.failed_row_written;
            if was_failing {
                state.failed_row_written = false;
            }
            announced
        };
        if announced {
            self.set_failing(false);
            let size = report.heads.last().map(|h| h.size);
            self.try_journal("checkpoint.recovered", serde_json::json!({ "size": size }));
        }
    }

    fn prune_if_due(&self) {
        {
            let mut state = lock(&self.checkpoint_rt.state);
            if state
                .last_prune
                .is_some_and(|at| at.elapsed() < PRUNE_EVERY)
            {
                return;
            }
            state.last_prune = Some(Instant::now());
        }
        // On a connection of its own, so the adapter mutex is not held while the table is
        // scanned. Pruning is housekeeping: a failure leaves the rows for the next hour.
        if let Ok(path) = self.live_path() {
            if let Ok(mut writer) = open_log_connection(&path, LogRole::Segment) {
                let _ = maos_tlog::prune::prune_checkpoints(&mut writer, now_ns());
            }
        }
    }

    /// A forced checkpoint (at export, at scrub completion, at expiry, `maosctl audit checkpoint`):
    /// a running tick yields between two windows, then a head is signed over everything leafed
    /// (a backfill adds no window and no gap) or, in a steady store, over everything committed.
    /// `Ok(None)` while the evidence store is not started. Call it with no gate, no erasure flock
    /// and no adapter mutex held.
    pub fn force_checkpoint(&self) -> Result<Option<PublishedHead>, EvidenceError> {
        let rt = &self.checkpoint_rt;
        if !rt.started.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let signer = self.started_signer()?;
        rt.forced.fetch_add(1, Ordering::SeqCst);
        let result = (|| {
            if let Some(broken) = lock(&rt.state).continuity.clone() {
                return Err(EvidenceError::Continuity(broken));
            }
            let dir = self.evidence_dir()?;
            let mut cycler = lock(&rt.cycler);
            // The signer file is compared with the database before a head is signed, as in every
            // tick: a forced checkpoint is no way around the comparison.
            if let Err(broken) = self.settle(&dir)? {
                lock(&rt.state).continuity = Some(broken.clone());
                return Err(EvidenceError::Continuity(broken));
            }
            let state =
                self.with_reader(|conn| read_state(conn)?.ok_or(CycleError::StateAbsent))?;
            let shutdown = || rt.stop.load(Ordering::SeqCst);
            let outcome = if state.backfill_done {
                cycler
                    .run_until(
                        &mut AdapterHost(self),
                        &*signer,
                        &rt.clock,
                        &mut OsSalts,
                        &shutdown,
                    )
                    .map(|report| report.heads.last().cloned())
            } else if state.leaf_count == 0 {
                // Nothing is leafed yet: a backfill signs no empty head for a target above 0.
                Ok(None)
            } else {
                cycler.publish_head(&mut AdapterHost(self), &*signer, &rt.clock)
            };
            drop(cycler);
            outcome.map_err(|error| {
                self.note_failure(&error);
                EvidenceError::from(error)
            })
        })();
        rt.forced.fetch_sub(1, Ordering::SeqCst);
        result
    }

    /// The cycle task: start the evidence store, then tick every `interval` (a backfill is one long
    /// tick, a tick that ended after discarded attempts or a yield to a forced checkpoint starts
    /// again at once) until `shutdown` is set. Blocking: the Host runs it on a blocking thread and
    /// the paired benchmark on a thread of its own. Returns when stopped, or at once for
    /// [`CheckpointInterval::Off`]. Each distinct problem is reported once through `report`.
    pub fn run_checkpoint_loop(
        &self,
        interval: CheckpointInterval,
        signer: Arc<dyn Signer + Send + Sync>,
        record_keys: &dyn Fn() -> Result<(), String>,
        shutdown: &AtomicBool,
        report: &dyn Fn(&str),
    ) {
        let CheckpointInterval::Every(period) = interval else {
            return;
        };
        let mut last: Option<String> = None;
        let mut say = |message: Option<String>| {
            if last != message {
                if let Some(text) = &message {
                    report(text);
                }
                last = message;
            }
        };
        let sleep = |total: Duration| {
            let end = Instant::now() + total;
            while !shutdown.load(Ordering::SeqCst) && Instant::now() < end {
                std::thread::sleep(SLEEP_SLICE.min(end.saturating_duration_since(Instant::now())));
            }
        };
        // Between two windows the loop is asked whether to stop; a backfill also uses the call to
        // tell the operator how far it is, once a minute.
        let next_progress = std::cell::Cell::new(Instant::now() + PROGRESS_EVERY);
        let backfilling = std::cell::Cell::new(false);
        let stop = || {
            if backfilling.get() && Instant::now() >= next_progress.get() {
                next_progress.set(Instant::now() + PROGRESS_EVERY);
                if let Ok(EvidenceState {
                    degraded_backfill: Some(p),
                    ..
                }) = self.evidence_state()
                {
                    report(&format!(
                        "backfill: {} of {} rows leafed{}",
                        p.leafed_through_id,
                        p.backfill_target_id,
                        p.eta_secs
                            .map(|eta| format!(", about {} min to go", eta.div_ceil(60)))
                            .unwrap_or_default()
                    ));
                }
            }
            shutdown.load(Ordering::SeqCst)
        };
        while !stop() {
            if !self.checkpoint_rt.started.load(Ordering::SeqCst) {
                match self.start_evidence(EvidenceMode::Activate, Arc::clone(&signer), record_keys)
                {
                    Ok(EvidenceStart::Running { key_warning, .. }) => {
                        say(key_warning
                            .map(|w| format!("the signer key list was not updated: {w}")));
                        // A registered segment that is missing or has another size is stated
                        // once; the cycle goes on, and expiry waits.
                        let faults = lock(&self.checkpoint_rt.state).segment_faults.clone();
                        for fault in faults {
                            report(&format!(
                                "degraded_segment_files: segment {} ({}): {}",
                                fault.seq, fault.file, fault.problem
                            ));
                        }
                    }
                    Ok(EvidenceStart::Waiting(why)) => {
                        say(Some(format!("evidence activation waits: {why}")));
                        sleep(Duration::from_secs(5));
                        continue;
                    }
                    Ok(EvidenceStart::Broken(broken)) => {
                        say(Some(broken.to_string()));
                        sleep(period);
                        continue;
                    }
                    Ok(EvidenceStart::NotActive) => return,
                    Err(error) => {
                        say(Some(format!("{}: {error}", error.code())));
                        sleep(period);
                        continue;
                    }
                }
            }
            let began = Instant::now();
            if !backfilling.get() {
                if let Ok(EvidenceState {
                    degraded_backfill: Some(p),
                    ..
                }) = self.evidence_state()
                {
                    backfilling.set(true);
                    next_progress.set(Instant::now() + PROGRESS_EVERY);
                    report(&format!(
                        "backfill starts: {} rows to leaf under the committed pace",
                        p.backfill_target_id - p.leafed_through_id
                    ));
                }
            }
            match self.run_cycle(&stop) {
                Ok(done) => {
                    say(None);
                    if done.backfill_receipt {
                        backfilling.set(false);
                        report("backfill finished: the backfill receipt is signed");
                    }
                    if done.unexplained_gaps > 0 {
                        report(&format!(
                            "{} id(s) had no row and no registry entry and were signed as gap \
                             leaves of reason 2 (gap_unexplained for an auditor)",
                            done.unexplained_gaps
                        ));
                    }
                    if !stop() {
                        match done.stop {
                            // A forced checkpoint has the cycle: let it finish.
                            Stop::Interrupted => {
                                sleep(SLEEP_SLICE);
                                continue;
                            }
                            // Windows kept being discarded (a bulk scrub): do not hammer the
                            // append mutex with a new attempt at once.
                            Stop::AttemptsExhausted => {
                                sleep(RETRY_AFTER_DISCARDS);
                                continue;
                            }
                            _ => {}
                        }
                    }
                }
                Err(error) => say(Some(format!("{}: {error}", error.code()))),
            }
            sleep(period.saturating_sub(began.elapsed()));
        }
    }

    /// The typed evidence states (`degraded_continuity`, `degraded_segment_files`,
    /// `degraded_backfill`, a failing checkpoint, and the erasure states).
    pub fn evidence_state(&self) -> Result<EvidenceState, AuditError> {
        let rt = &self.checkpoint_rt;
        let running = rt.started.load(Ordering::SeqCst);
        let tree = if running {
            self.with_reader(read_state)
                .map_err(|e| AuditError::Io(std::io::Error::other(e.to_string())))?
        } else {
            None
        };
        let state = lock(&rt.state);
        let backfill = tree.filter(|t| !t.backfill_done).map(|t| {
            let rate = match (state.samples.front(), state.samples.back()) {
                (Some((t0, id0)), Some((t1, id1))) if t1 > t0 => {
                    let secs = t1.duration_since(*t0).as_secs_f64();
                    Some((*id1 - *id0) as f64 / secs)
                }
                _ => None,
            };
            let left = (t.backfill_target_id - t.leafed_through_id).max(0);
            BackfillProgress {
                leafed_through_id: t.leafed_through_id,
                backfill_target_id: t.backfill_target_id,
                rows_done: t.leafed_through_id,
                rows_per_second: rate,
                eta_secs: rate
                    .filter(|r| *r > 0.0)
                    .map(|r| (left as f64 / r).ceil() as u64),
            }
        });
        let out = EvidenceState {
            running,
            degraded_continuity: state.continuity.clone(),
            degraded_segment_files: (!state.segment_faults.is_empty())
                .then(|| state.segment_faults.clone()),
            degraded_backfill: backfill,
            failing: state.failure.clone(),
            erasure: Default::default(),
        };
        drop(state);
        Ok(EvidenceState {
            erasure: self.erasure_state()?,
            ..out
        })
    }

    /// Recompute the tree at the signed size from the rows (sealed segments and live log), their
    /// salts and the stored blocks, and compare it with the signed root: what an export does before
    /// it publishes (`evidence_store_diverged` when they differ, story 36.3). `Ok(None)` before the
    /// first head.
    pub fn recompute_signed_root(&self) -> Result<Option<Recomputed>, EvidenceError> {
        let reader =
            open_log_connection(&self.live_path()?, LogRole::ReadOnly).map_err(CycleError::from)?;
        let Some(state) = read_state(&reader)? else {
            return Err(CycleError::StateAbsent.into());
        };
        let (Some(size), Some(signed_root)) = (state.signed_size, state.signed_root) else {
            return Ok(None);
        };
        let leaves = StoreLeaves {
            conn: &reader,
            rows: AdapterRows(self),
        };
        let recomputed_root =
            maos_tlog::continuity::recompute_frontier(&reader, &leaves, size)?.root();
        Ok(Some(Recomputed {
            size,
            signed_root,
            recomputed_root,
        }))
    }

    /// The store-side answer to a request for proof from an earlier size (36.4 wires `--since`).
    pub fn evidence_since(&self, earlier_size: u64) -> Result<Since, EvidenceError> {
        let reader =
            open_log_connection(&self.live_path()?, LogRole::ReadOnly).map_err(CycleError::from)?;
        let leaves = StoreLeaves {
            conn: &reader,
            rows: AdapterRows(self),
        };
        Ok(answer(&reader, earlier_size, &leaves)?)
    }

    /// `maosctl audit resume`, offline: takes the cycle lock itself (`CycleBusy` while a Host
    /// runs), checks the head against the database and rewinds to it.
    pub fn resume_evidence(
        &self,
        head: &ResumeHead<'_>,
        abandon: Abandon,
        signer: &dyn Signer,
    ) -> Result<ResumeOutcome, EvidenceError> {
        let dir = self.evidence_dir()?;
        self.hold_cycle_lock(&dir)?;
        let path = self.live_path()?;
        let mut writer = open_log_connection(&path, LogRole::Segment).map_err(CycleError::from)?;
        let reader = open_log_connection(&path, LogRole::ReadOnly).map_err(CycleError::from)?;
        let leaves = StoreLeaves {
            conn: &reader,
            rows: AdapterRows(self),
        };
        Ok(resume(
            &mut writer,
            &dir,
            head,
            abandon,
            &leaves,
            signer,
            now_ns(),
        )?)
    }

    /// `maosctl audit new-origin`, offline: retires the old signer state, mints a new `log_id` and
    /// rebuilds the tree store under it (the backfill follows from the cycle).
    pub fn new_origin_evidence(&self) -> Result<NewOrigin, EvidenceError> {
        let dir = self.evidence_dir()?;
        self.hold_cycle_lock(&dir)?;
        let mut writer =
            open_log_connection(&self.live_path()?, LogRole::Segment).map_err(CycleError::from)?;
        let high = high_water_on(&writer)?;
        Ok(new_origin(
            &mut writer,
            &dir,
            random_log_id()?,
            &mut || Ok(high),
            &mut |_| Ok(()),
        )?)
    }

    /// Take the cycle lock when the evidence store exists, whether or not this Host runs the
    /// cycle: an offline `resume` or `new-origin` must find a live Host's lock held, also when the
    /// cycle is off or could not start. `Ok(false)` for a log with no store.
    pub fn hold_lock_for_existing_store(&self) -> Result<bool, EvidenceError> {
        let dir = self.evidence_dir()?;
        let exists = {
            let inner = self.inner.lock();
            read_state(&inner.conn)?.is_some()
        };
        if exists {
            self.hold_cycle_lock(&dir)?;
        }
        Ok(exists)
    }

    /// The checkpoint a finished scrub asks for (`forced_at: scrub_completion`). Call it after the
    /// erasure flock and every other lock were released. A failure is the cycle's own failure
    /// episode; it never fails the scrub.
    ///
    /// With a backlog of more than the steady limit (a catch-up of minutes) the head covers what
    /// is leafed and the loop reads the rest: the erasure caller, which may hold the forget fence,
    /// does not run the catch-up on its own thread.
    pub(super) fn force_after_scrub(&self) {
        let rt = &self.checkpoint_rt;
        if !rt.started.load(Ordering::SeqCst) {
            return;
        }
        let behind = self.with_reader(|conn| {
            in_snapshot(conn, || {
                let state = read_state(conn)?.ok_or(CycleError::StateAbsent)?;
                Ok(high_water_on(conn)? - state.leafed_through_id)
            })
        });
        let limit = maos_tlog::pace::STEADY_BACKLOG_WINDOWS * maos_tlog::pace::WINDOW_ROWS as i64;
        if matches!(behind, Ok(rows) if rows > limit) {
            let _ = self.force_leafed_head();
        } else {
            let _ = self.force_checkpoint();
        }
    }

    /// A head over what is leafed, with no window read: a running tick yields between two windows
    /// (the forced counter) and the head is signed on the caller's thread.
    fn force_leafed_head(&self) -> Result<Option<PublishedHead>, EvidenceError> {
        let rt = &self.checkpoint_rt;
        let signer = self.started_signer()?;
        rt.forced.fetch_add(1, Ordering::SeqCst);
        let result = (|| {
            if let Some(broken) = lock(&rt.state).continuity.clone() {
                return Err(EvidenceError::Continuity(broken));
            }
            let dir = self.evidence_dir()?;
            let mut cycler = lock(&rt.cycler);
            if let Err(broken) = self.settle(&dir)? {
                lock(&rt.state).continuity = Some(broken.clone());
                return Err(EvidenceError::Continuity(broken));
            }
            let leafed = self
                .with_reader(|conn| read_state(conn)?.ok_or(CycleError::StateAbsent))?
                .leaf_count;
            if leafed == 0 {
                return Ok(None);
            }
            cycler
                .publish_head(&mut AdapterHost(self), &*signer, &rt.clock)
                .map_err(|error| {
                    self.note_failure(&error);
                    EvidenceError::from(error)
                })
        })();
        rt.forced.fetch_sub(1, Ordering::SeqCst);
        result
    }

    /// The wait and hold of every cycle write so far (see [`CycleWriteStats`]).
    pub fn cycle_write_stats(&self) -> CycleWriteStats {
        let probe = lock(&self.checkpoint_rt.write_probe);
        let pick = |index: usize| {
            let mut all: Vec<u64> = probe
                .iter()
                .map(|pair| if index == 0 { pair.0 } else { pair.1 })
                .collect();
            all.sort_unstable();
            let at = |q: f64| {
                if all.is_empty() {
                    0
                } else {
                    all[((q * all.len() as f64).ceil() as usize).clamp(1, all.len()) - 1]
                }
            };
            (
                at(0.5),
                at(0.99),
                all.last().copied().unwrap_or(0),
                all.iter().sum::<u64>(),
            )
        };
        let (wait, hold) = (pick(0), pick(1));
        CycleWriteStats {
            writes: probe.len() as u64,
            wait_p50_ns: wait.0,
            wait_p99_ns: wait.1,
            wait_max_ns: wait.2,
            hold_p50_ns: hold.0,
            hold_p99_ns: hold.1,
            hold_max_ns: hold.2,
            hold_total_ns: hold.3,
        }
    }

    /// Release the cycle lock this adapter holds (a test, or a command that is done).
    pub fn release_cycle_lock(&self) {
        *lock(&self.checkpoint_rt.lock) = None;
        self.checkpoint_rt.started.store(false, Ordering::SeqCst);
    }
}

enum Source {
    Expired(ExpiredRange),
    Sealed(Connection),
}
