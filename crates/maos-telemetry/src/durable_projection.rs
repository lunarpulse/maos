//! Durable, bounded read side of the GenAI projection (Story 23-3 AC7; D-23-3-15 A).
//!
//! This module owns **no transport and no dependency**: it reads committed audit rows through
//! the [`AuditSource`] trait, groups them into complete directed-task [`Batch`]es, hands the
//! batches out for export, and moves a durable cursor **only** when the batches that pin it have
//! been [`Projector::acknowledge`]d (the collector answered 2xx). A narrow adapter over the real
//! `maos-iac` Transparency Log lives behind the `iac-reader` feature ([`iac_source`]).
//!
//! # Cursor
//!
//! One [`CursorStore`] file per audit database and per collector identity, written beside the
//! database (never the SIEM checkpoint): `otel-cursor.v1.<fnv(db file name)>`. It names the last
//! acknowledged position `(insertion_id, frame_id)` plus a non-cryptographic tag of the sink
//! identity, the bounded set of batches acknowledged *above* that position (task id and end
//! insertion id, at most [`Limits::max_acked_tasks`], oldest evicted and counted
//! `acked_evictions`) and, while the rotation floor is held, when its lapse timer started and
//! whether it already lapsed. The sections after `frame_id` are optional: a file without them
//! loads as an empty set and no timer. The file is written to a fresh exclusive sibling,
//! `fsync`ed, renamed over the
//! cursor and the directory is `fsync`ed, so a crash leaves the old or the new cursor, never a
//! torn one. On open the cursor is **validated against the live/exportable stream**: a cursor
//! ahead of the log, naming a different `frame_id` than the row at its insertion id, written for
//! another sink, unreadable, or parked after a gap with no expired segment ending at it is
//! journaled (`otel.cursor.reset`), moved aside and replaced by a replay from the oldest
//! retained row (at-least-once, never a skip).
//!
//! # Ordered pages, complete tasks, no skipped batch
//!
//! Rows are read in insertion order in pages of at most [`Limits::page_rows`]. A task becomes a
//! batch when its terminal row has been seen; rows of the Spirit between the accept and the
//! terminal row belong to it (D-23-3-11 A), every other row is counted `unattributed_rows`.
//! Each open task and each unacknowledged batch **pins** the cursor at the position just before
//! its accept row. The durable cursor is therefore the position before the earliest pinned accept
//! row, or the scan head when nothing is pinned: a later complete task may be exported while an
//! earlier one hangs, but the cursor never passes the earlier one. The batches acknowledged (or
//! parked) above the pinned cursor are recorded with it, so after a restart the hung task is
//! read again while a task whose end row is in the recorded set is skipped (counted
//! `skipped_acknowledged_tasks`, nothing journaled, nothing exported). Only a batch evicted from
//! the bounded set, or the batch in flight at the kill, can be sent again, with the same
//! deterministic span ids. Open windows and the pid index are keyed by
//! `(boot_nonce, spirit_pid)`: a row of another boot's Spirit with the same pid never joins a
//! window. A task open longer than [`Limits::open_task_lapse_ns`], superseded
//! by a second accept of its Spirit, or beyond [`Limits::max_open_tasks`] **lapses**: it is
//! journaled (`otel.task.lapsed`), counted and released, never silently dropped.
//!
//! # Floor and gap
//!
//! [`Projector::rotation_floor`] is the value for `rotate_through`'s `external_floor`: the
//! committed cursor while rows beyond it are still owed, lapsing to `i64::MAX` (and journaling
//! `otel.floor.lapsed` once) after [`Limits::floor_lapse_ns`] without the cursor moving. The
//! timer's start and the lapse are written to the cursor file, so a restart continues the
//! elapsed time instead of starting over. Rows an
//! expired segment removed past the cursor are never invented: the scan journals `otel.gap`
//! (`from`, `to`, `segment_seq`) and parks the cursor after the range. The scan reads its page
//! first and takes the registry snapshot after it ([`AuditSource`]'s order contract), so a
//! segment that expires between the two is still a journaled gap. There is no 2xx
//! pretence: a gap is reported as a gap.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

pub use crate::genai_projection::HaltFacts;
use crate::genai_projection::{
    project_attached, CommittedRow, GenAiProjection, ProjectionError, RowBody, TaskWindow,
};

#[cfg(feature = "iac-reader")]
pub mod iac_source;

// ---------------------------------------------------------------------------------------------
// Positions and the cursor file
// ---------------------------------------------------------------------------------------------

/// Schema tag written into, and required of, the cursor file.
pub const CURSOR_VERSION: &str = "maos.otel-cursor.v1";
/// A genuine cursor is under 16 KiB (header plus at most [`MAX_ACKED_TASKS`] acknowledged
/// entries); anything larger is not one.
pub const MAX_CURSOR_BYTES: u64 = 16 * 1024;
/// Hard bound of acknowledged-above-the-cursor entries one cursor file can carry.
pub const MAX_ACKED_TASKS: usize = 256;

const SQLITE_HEADER: &[u8; 16] = b"SQLite format 3\0";

/// A place in the audit stream: the row at `insertion_id` carried `frame_id`. `frame_id` is
/// `None` only before the first row (`insertion_id == 0`) and after a gap (no row to name).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub insertion_id: i64,
    pub frame_id: Option<[u8; 16]>,
}

impl Position {
    /// Before the oldest retained row.
    pub const START: Self = Self {
        insertion_id: 0,
        frame_id: None,
    };
}

/// Why a cursor file cannot be resumed from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetReason {
    Unreadable,
    WrongVersion,
    /// Written for another collector identity.
    SinkChanged,
    /// The row at the cursor's insertion id carries another `frame_id` (restored/replaced log).
    AnchorMismatch,
    /// The cursor is beyond every insertion id the log has.
    AheadOfLog,
    /// Parked after a gap, but no currently expired segment ends at it.
    GapEvidenceLost,
}

impl ResetReason {
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Unreadable => "otel_cursor_unreadable",
            Self::WrongVersion => "otel_cursor_version",
            Self::SinkChanged => "otel_cursor_sink_changed",
            Self::AnchorMismatch => "otel_cursor_mismatch",
            Self::AheadOfLog => "otel_cursor_ahead_of_log",
            Self::GapEvidenceLost => "otel_cursor_gap_evidence_lost",
        }
    }
}

/// What the cursor file held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loaded {
    /// No file: first enable.
    Absent,
    Valid(Position),
    Rejected(ResetReason),
    /// The file could not be read for a reason that is not its content.
    Io(std::io::ErrorKind),
}

/// A batch acknowledged (or parked) above the durable cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AckedTask {
    pub task_id: [u8; 16],
    /// Insertion id of the task's terminal row.
    pub end_insertion_id: i64,
}

/// Everything the cursor file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorState {
    pub position: Position,
    /// Batches acknowledged above `position`, ascending by end insertion id.
    pub acked: Vec<AckedTask>,
    /// When the rotation floor's lapse timer started, if it runs for `position`.
    pub floor_since: Option<u64>,
    /// The floor already lapsed (and `otel.floor.lapsed` was journaled).
    pub floor_lapsed: bool,
}

/// What the cursor file held, in full.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadedState {
    Absent,
    Valid(CursorState),
    Rejected(ResetReason),
    Io(std::io::ErrorKind),
}

/// Makes the directory entry of the given file durable.
#[doc(hidden)]
pub type DirSync = Arc<dyn Fn(&Path) -> std::io::Result<()> + Send + Sync>;
/// Renames the first path onto the second (test seam; production is `std::fs::rename`).
#[doc(hidden)]
pub type CursorRename = Arc<dyn Fn(&Path, &Path) -> std::io::Result<()> + Send + Sync>;

static TMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Two independent FNV-1a 64 passes: an equality tag, not a security primitive. It keeps the
/// collector endpoint (which may carry credentials in its URL) off disk.
fn tag128(domain: &str, text: &str) -> String {
    let mut a: u64 = 0xcbf2_9ce4_8422_2325;
    let mut b: u64 = 0x8422_2325_cbf2_9ce4 ^ 0x9e37_79b9_7f4a_7c15;
    for byte in domain.bytes().chain([0]).chain(text.bytes()) {
        a = (a ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        b = (b ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        b = b.rotate_left(29);
    }
    format!("{a:016x}{b:016x}")
}

fn hex16(id: &[u8; 16]) -> String {
    id.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex16(text: &str) -> Option<[u8; 16]> {
    crate::genai_projection::frame_id_from_hex(text)
}

/// The cursor file of one collector over one audit database.
#[derive(Clone)]
pub struct CursorStore {
    path: PathBuf,
    sink_tag: String,
    refused: bool,
    owed: Arc<AtomicBool>,
    dir_sync: DirSync,
    rename: Option<CursorRename>,
}

impl std::fmt::Debug for CursorStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CursorStore")
            .field("path", &self.path)
            .field("refused", &self.refused)
            .finish_non_exhaustive()
    }
}

impl CursorStore {
    /// The store over the cursor file `path` for the collector named `sink_identity` (for
    /// example the endpoint without its credentials).
    #[must_use]
    pub fn at(path: PathBuf, sink_identity: &str) -> Self {
        Self {
            path,
            sink_tag: tag128("maos.otel-sink.v1", sink_identity),
            refused: false,
            owed: Arc::new(AtomicBool::new(true)),
            dir_sync: Arc::new(sync_directory),
            rename: None,
        }
    }

    /// A store over `path` that refuses every operation: nothing is read, moved or written.
    /// For a path that is an audit database and so must never be treated as a cursor.
    #[must_use]
    pub fn refused_at(path: PathBuf, sink_identity: &str) -> Self {
        let mut store = Self::at(path, sink_identity);
        store.refused = true;
        store
    }

    #[doc(hidden)]
    #[must_use]
    pub fn with_dir_sync(mut self, dir_sync: DirSync) -> Self {
        self.dir_sync = dir_sync;
        self
    }

    #[doc(hidden)]
    #[must_use]
    pub fn with_rename(mut self, rename: CursorRename) -> Self {
        self.rename = Some(rename);
        self
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `true` while a directory sync is owed (the visible cursor is not yet trusted).
    #[must_use]
    pub fn barrier_owed(&self) -> bool {
        self.owed.load(Ordering::SeqCst)
    }

    fn rename_file(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        match &self.rename {
            Some(rename) => rename(from, to),
            None => std::fs::rename(from, to),
        }
    }

    fn guard(&self) -> std::io::Result<()> {
        if self.refused {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "audit database name could alias an OTLP cursor file",
            ));
        }
        Ok(())
    }

    fn settle(&self) -> std::io::Result<()> {
        if !self.owed.load(Ordering::SeqCst) {
            return Ok(());
        }
        match (self.dir_sync)(&self.path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        self.owed.store(false, Ordering::SeqCst);
        Ok(())
    }

    /// Open the cursor path and judge the opened file: regular, same inode as the path entry,
    /// not an SQLite database parked at the cursor name.
    fn probe(&self) -> std::io::Result<std::fs::File> {
        let foreign =
            |what: &'static str| std::io::Error::new(std::io::ErrorKind::InvalidInput, what);
        let meta = std::fs::symlink_metadata(&self.path)?;
        if !meta.file_type().is_file() {
            return Err(foreign("OTLP cursor path is not a regular file"));
        }
        let mut file = std::fs::File::open(&self.path)?;
        let opened = file.metadata()?;
        if !opened.file_type().is_file() {
            return Err(foreign("OTLP cursor path is not a regular file"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if opened.dev() != meta.dev() || opened.ino() != meta.ino() {
                return Err(foreign("OTLP cursor path changed while it was opened"));
            }
        }
        let mut header = [0_u8; SQLITE_HEADER.len()];
        let mut filled = 0;
        while filled < header.len() {
            match file.read(&mut header[filled..])? {
                0 => break,
                read => filled += read,
            }
        }
        if filled == header.len() && header == *SQLITE_HEADER {
            return Err(foreign("OTLP cursor path holds an audit database"));
        }
        std::io::Seek::rewind(&mut file)?;
        Ok(file)
    }

    fn probe_destination(&self) -> std::io::Result<()> {
        match self.probe() {
            Ok(_) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Read the cursor position. See [`CursorStore::load_state`].
    #[must_use]
    pub fn load(&self) -> Loaded {
        match self.load_state() {
            LoadedState::Absent => Loaded::Absent,
            LoadedState::Valid(state) => Loaded::Valid(state.position),
            LoadedState::Rejected(reason) => Loaded::Rejected(reason),
            LoadedState::Io(kind) => Loaded::Io(kind),
        }
    }

    /// Read the whole cursor file. A stray temporary is never read; an owed directory sync is
    /// retried first and, while it fails, the cursor is not trusted ([`LoadedState::Io`]). A
    /// file without the optional sections loads as an empty acknowledged set and no timer.
    #[must_use]
    pub fn load_state(&self) -> LoadedState {
        if let Err(error) = self.guard() {
            return LoadedState::Io(error.kind());
        }
        if let Err(error) = self.settle() {
            return LoadedState::Io(error.kind());
        }
        let file = match self.probe() {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return LoadedState::Absent
            }
            Err(error) => return LoadedState::Io(error.kind()),
        };
        let mut bytes = Vec::new();
        if let Err(error) = file.take(MAX_CURSOR_BYTES + 1).read_to_end(&mut bytes) {
            return LoadedState::Io(error.kind());
        }
        if bytes.len() as u64 > MAX_CURSOR_BYTES {
            return LoadedState::Rejected(ResetReason::Unreadable);
        }
        let Ok(text) = std::str::from_utf8(&bytes) else {
            return LoadedState::Rejected(ResetReason::Unreadable);
        };
        let mut lines = text.lines();
        let version = lines.next();
        let sink = lines.next().and_then(|line| line.strip_prefix("sink="));
        let id = lines
            .next()
            .and_then(|line| line.strip_prefix("insertion_id="))
            .and_then(|value| value.parse::<i64>().ok());
        let frame = lines.next().and_then(|line| line.strip_prefix("frame_id="));
        let (Some(version), Some(sink), Some(id), Some(frame)) = (version, sink, id, frame) else {
            return LoadedState::Rejected(ResetReason::Unreadable);
        };
        if id < 0 {
            return LoadedState::Rejected(ResetReason::Unreadable);
        }
        let mut floor_since: Option<u64> = None;
        let mut floor_lapsed = false;
        let mut acked: Vec<AckedTask> = Vec::new();
        for line in lines {
            let parsed = if let Some(value) = line.strip_prefix("floor_since=") {
                match value.parse::<u64>() {
                    Ok(since) if floor_since.is_none() => {
                        floor_since = Some(since);
                        true
                    }
                    _ => false,
                }
            } else if line == "floor_lapsed=1" {
                floor_lapsed = true;
                true
            } else if let Some(value) = line.strip_prefix("acked=") {
                let entry = value.split_once(':').and_then(|(task, end)| {
                    Some(AckedTask {
                        task_id: unhex16(task)?,
                        end_insertion_id: end.parse::<i64>().ok().filter(|end| *end > 0)?,
                    })
                });
                match entry {
                    Some(entry) if acked.len() < MAX_ACKED_TASKS => {
                        acked.push(entry);
                        true
                    }
                    _ => false,
                }
            } else {
                false
            };
            if !parsed {
                return LoadedState::Rejected(ResetReason::Unreadable);
            }
        }
        if floor_lapsed && floor_since.is_none() {
            return LoadedState::Rejected(ResetReason::Unreadable);
        }
        if version != CURSOR_VERSION {
            return LoadedState::Rejected(ResetReason::WrongVersion);
        }
        if sink != self.sink_tag {
            return LoadedState::Rejected(ResetReason::SinkChanged);
        }
        let frame_id = match frame {
            "-" => None,
            other => match unhex16(other) {
                Some(frame_id) => Some(frame_id),
                None => return LoadedState::Rejected(ResetReason::Unreadable),
            },
        };
        acked.sort_by_key(|entry| entry.end_insertion_id);
        LoadedState::Valid(CursorState {
            position: Position {
                insertion_id: id,
                frame_id,
            },
            acked,
            floor_since,
            floor_lapsed,
        })
    }

    /// Persist `position` durably, with no acknowledged set and no timer. See
    /// [`CursorStore::save_state`].
    ///
    /// # Errors
    /// As [`CursorStore::save_state`].
    pub fn save(&self, position: &Position) -> std::io::Result<()> {
        self.save_state(&CursorState {
            position: *position,
            acked: Vec::new(),
            floor_since: None,
            floor_lapsed: false,
        })
    }

    /// Persist `state` durably: exclusive fresh sibling, `fsync`, `rename`, directory
    /// `fsync`. A failure before the rename leaves the previous cursor in place. At most
    /// [`MAX_ACKED_TASKS`] acknowledged entries (the newest) are written.
    ///
    /// # Errors
    /// Any I/O failure; a failed directory sync after a successful rename leaves the new
    /// cursor visible with the barrier owed ([`CursorStore::barrier_owed`]).
    pub fn save_state(&self, state: &CursorState) -> std::io::Result<()> {
        self.guard()?;
        self.settle()?;
        self.probe_destination()?;
        let mut body = format!(
            "{CURSOR_VERSION}\nsink={}\ninsertion_id={}\nframe_id={}\n",
            self.sink_tag,
            state.position.insertion_id,
            state
                .position
                .frame_id
                .as_ref()
                .map_or_else(|| "-".to_owned(), hex16),
        );
        if let Some(since) = state.floor_since {
            body.push_str(&format!("floor_since={since}\n"));
            if state.floor_lapsed {
                body.push_str("floor_lapsed=1\n");
            }
        }
        let skip = state.acked.len().saturating_sub(MAX_ACKED_TASKS);
        for entry in &state.acked[skip..] {
            body.push_str(&format!(
                "acked={}:{}\n",
                hex16(&entry.task_id),
                entry.end_insertion_id
            ));
        }
        let (tmp, mut file) = self.create_tmp()?;
        let written = file
            .write_all(body.as_bytes())
            .and_then(|()| file.sync_all())
            .and_then(|()| {
                drop(file);
                self.probe_destination()?;
                self.rename_file(&tmp, &self.path)
            });
        if let Err(error) = written {
            let _ = std::fs::remove_file(&tmp);
            return Err(error);
        }
        self.owed.store(true, Ordering::SeqCst);
        self.settle()
    }

    /// Move the file aside as `<name>.corrupt-<now_ns>` (evidence); when that name is taken
    /// (an equal `now_ns`), `<name>.corrupt-<now_ns>-<n>` with the first free `n`, so earlier
    /// evidence is never replaced. Anything that is not a regular non-database file is
    /// refused with `InvalidInput`.
    ///
    /// # Errors
    /// Any I/O failure other than the file being absent.
    pub fn move_aside(&self, now_ns: u64) -> std::io::Result<()> {
        self.guard()?;
        self.settle()?;
        match self.probe() {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        }
        let mut aside = None;
        for attempt in 0_u32..=1024 {
            let mut name = self.path.clone().into_os_string();
            if attempt == 0 {
                name.push(format!(".corrupt-{now_ns}"));
            } else {
                name.push(format!(".corrupt-{now_ns}-{attempt}"));
            }
            let candidate = PathBuf::from(name);
            match std::fs::symlink_metadata(&candidate) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    aside = Some(candidate);
                    break;
                }
                Err(error) => return Err(error),
                Ok(_) => {}
            }
        }
        let Some(aside) = aside else {
            return Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists));
        };
        match self.rename_file(&self.path, &aside) {
            Ok(()) => {
                self.owed.store(true, Ordering::SeqCst);
                self.settle()
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn create_tmp(&self) -> std::io::Result<(PathBuf, std::fs::File)> {
        let mut last = None;
        for _ in 0..8 {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos());
            let sequence = TMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let mut name = self.path.clone().into_os_string();
            name.push(format!(".tmp-{}-{nanos}-{sequence}", std::process::id()));
            let tmp = PathBuf::from(name);
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)
            {
                Ok(file) => return Ok((tmp, file)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    last = Some(error);
                }
                Err(error) => return Err(error),
            }
        }
        Err(last.unwrap_or_else(|| std::io::Error::from(std::io::ErrorKind::AlreadyExists)))
    }
}

fn sync_directory(file: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let dir = file.parent().filter(|dir| !dir.as_os_str().is_empty());
        std::fs::File::open(dir.unwrap_or_else(|| Path::new(".")))?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// The audit source
// ---------------------------------------------------------------------------------------------

/// What one committed row contributes to the projector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowFact {
    /// Advances the scan only.
    Other,
    /// A kind 9/18/23/29 row, already reduced to typed facts.
    Genai(RowBody),
    /// The accept row `task.<ulid>:accepted`; the row's `spirit_pid` is the Spirit's pid.
    TaskAccepted {
        task_id: [u8; 16],
        spirit_name: String,
    },
    /// The terminal, reply or orphan row of a task.
    TaskEnded { task_id: [u8; 16] },
    /// A kind-3 halt **raise**, reduced to the typed facts of its span. Receipts, termination
    /// markers, the carry row and frames a Spirit routed are [`RowFact::Other`].
    Halt(HaltFacts),
    /// A row of a projected kind whose typed facts could not be read; counted, never guessed.
    Malformed,
}

/// One committed row of the exportable stream, in insertion order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRow {
    pub insertion_id: i64,
    pub frame_id: [u8; 16],
    pub timestamp_ns: u64,
    pub spirit_pid: u32,
    /// Incarnation of the Spirit that wrote the row; a window never joins another's rows.
    pub boot_nonce: u64,
    pub fact: RowFact,
}

/// A range of insertion ids an expired segment removed from the stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpiredRange {
    pub seq: u64,
    pub first_rowid: i64,
    pub last_rowid: i64,
}

/// The source could not answer; carries a short, payload-free reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceError(pub String);

impl std::fmt::Display for SourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "audit source: {}", self.0)
    }
}

impl std::error::Error for SourceError {}

/// Read access to the live and exportable audit stream.
///
/// # Order contract
///
/// A scan takes its registry snapshot ([`AuditSource::expired_ranges`]) AFTER its row read
/// ([`AuditSource::read_after`]), never before. The real source consults the segment registry
/// again inside the read and skips an expired segment, and an expiry commits (one transaction)
/// before any read that skips it. A snapshot taken after the read is therefore never older
/// than the one the read used, so every segment the read skipped is in it; a snapshot taken
/// before the read can miss a segment that expired in between, and the scan would then pass
/// the gap without journaling it.
pub trait AuditSource {
    /// The highest insertion id the live stream holds (0 when empty).
    fn high_water(&self) -> Result<i64, SourceError>;
    /// The `frame_id` of the exportable row at exactly `insertion_id`, if there is one.
    fn frame_at(&self, insertion_id: i64) -> Result<Option<[u8; 16]>, SourceError>;
    /// Every expired range, any order.
    fn expired_ranges(&self) -> Result<Vec<ExpiredRange>, SourceError>;
    /// Up to `limit` rows with `insertion_id > after`, ascending. The segments the read finds
    /// expired are skipped without a trace: their rows are simply absent.
    fn read_after(&self, after: i64, limit: usize) -> Result<Vec<SourceRow>, SourceError>;
}

// ---------------------------------------------------------------------------------------------
// Journal, limits, errors
// ---------------------------------------------------------------------------------------------

/// A row the projector asks the host to journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalEvent {
    /// `otel.gap`, `otel.cursor.reset`, `otel.task.lapsed` or `otel.floor.lapsed`.
    pub intent: &'static str,
    pub fields: Vec<(&'static str, String)>,
}

/// Journals one event; `Err` aborts the transition before it is applied.
pub type Journal<'a> = &'a dyn Fn(&JournalEvent) -> Result<(), String>;

/// Every bound of the reader (all finite).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Rows read per [`Projector::poll`].
    pub page_rows: usize,
    /// Open (accepted, not yet ended) tasks held in memory.
    pub max_open_tasks: usize,
    /// Projected rows kept per task; one more row lapses the task (journaled `row_limit`,
    /// counted `truncated_rows` and `lapsed_tasks`) instead of exporting a partial trace.
    pub max_rows_per_task: usize,
    /// Unacknowledged batches; at this count the scan pauses (backpressure).
    pub max_unacked_batches: usize,
    /// An open task older than this (against `now_ns`) lapses.
    pub open_task_lapse_ns: u64,
    /// The rotation floor lapses after the cursor stood still this long with rows owed.
    pub floor_lapse_ns: u64,
    /// Batches acknowledged above a pinned cursor that the cursor file remembers (the oldest
    /// is evicted past it, counted `acked_evictions`); never above [`MAX_ACKED_TASKS`].
    pub max_acked_tasks: usize,
}

impl Default for Limits {
    fn default() -> Self {
        const MINUTE: u64 = 60 * 1_000_000_000;
        Self {
            page_rows: 512,
            max_open_tasks: 64,
            max_rows_per_task: 4096,
            max_unacked_batches: 32,
            open_task_lapse_ns: 30 * MINUTE,
            floor_lapse_ns: 60 * MINUTE,
            max_acked_tasks: 128,
        }
    }
}

#[derive(Debug)]
pub enum DurableError {
    Source(SourceError),
    /// The cursor could not be saved or moved aside; the in-memory state is unchanged.
    Cursor(std::io::Error),
    /// The cursor file could not be read for a reason that is not its content.
    CursorRead(std::io::ErrorKind),
    Journal(String),
    Projection(ProjectionError),
}

impl std::fmt::Display for DurableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Source(error) => error.fmt(f),
            Self::Cursor(error) => write!(f, "otel cursor: {error}"),
            Self::CursorRead(kind) => write!(f, "otel cursor unreadable: {kind}"),
            Self::Journal(reason) => write!(f, "otel journal: {reason}"),
            Self::Projection(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for DurableError {}

impl From<SourceError> for DurableError {
    fn from(error: SourceError) -> Self {
        Self::Source(error)
    }
}

// ---------------------------------------------------------------------------------------------
// Batches and counters
// ---------------------------------------------------------------------------------------------

/// One complete directed task, ready to project and export.
#[derive(Debug, PartialEq, Eq)]
pub struct Batch {
    /// Monotonic within one [`Projector`]; the handle for acknowledge/nack.
    pub seq: u64,
    pub window: TaskWindow,
    pub rows: Vec<CommittedRow>,
    /// Insertion id of the accept row (the batch pins the cursor just before it).
    pub accept_insertion_id: i64,
    /// Insertion id of the terminal row.
    pub end_insertion_id: i64,
}

impl Batch {
    /// The single mapper over this task's window and rows.
    ///
    /// # Errors
    /// [`ProjectionError`] only for an inconsistent window (cannot occur for a planned batch).
    pub fn project(&self) -> Result<GenAiProjection, ProjectionError> {
        project_attached(&self.window, &self.rows)
    }
}

/// Counters the story names; none ever decrease.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Counters {
    pub scanned_rows: u64,
    pub unattributed_rows: u64,
    pub malformed_rows: u64,
    pub truncated_rows: u64,
    pub unmatched_terminals: u64,
    pub duplicate_accepts: u64,
    pub lapsed_tasks: u64,
    pub inverted_windows: u64,
    pub gaps: u64,
    pub cursor_resets: u64,
    pub floor_lapses: u64,
    pub parked_batches: u64,
    /// Acknowledged-above-the-cursor entries evicted past [`Limits::max_acked_tasks`]; their
    /// tasks may be sent again after a restart.
    pub acked_evictions: u64,
    /// Tasks skipped after a restart because the cursor file recorded them acknowledged.
    pub skipped_acknowledged_tasks: u64,
    /// Floor timer writes the cursor file refused; the floor decision never waits for them.
    pub floor_timer_write_failures: u64,
}

/// What one [`Projector::poll`] produced.
#[derive(Debug)]
pub struct Poll {
    /// Batches to export now, ascending `seq` (new ones and ones a `nack` released).
    pub batches: Vec<Arc<Batch>>,
    /// `true` when the scan reached the end of the stream (or paused on backpressure with
    /// nothing left to read this call): the caller may sleep before polling again.
    pub caught_up: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Ready,
    InFlight,
}

struct Unit {
    batch: Arc<Batch>,
    state: State,
}

struct OpenTask {
    boot: u64,
    pid: u32,
    name: String,
    start_ns: u64,
    accept_id: i64,
    rows: Vec<CommittedRow>,
}

/// The rotation decision for `rotate_through`'s `external_floor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloorDecision {
    /// Rotation may seal at most through this insertion id.
    Hold { through: i64 },
    /// The floor lapsed; rotation is unbounded by this reader.
    Lapsed { held_for_ns: u64 },
}

impl FloorDecision {
    /// The `external_floor` argument of `rotate_through`.
    #[must_use]
    pub fn external_floor(self) -> i64 {
        match self {
            Self::Hold { through } => through,
            Self::Lapsed { .. } => i64::MAX,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The projector
// ---------------------------------------------------------------------------------------------

/// The bounded reader plus ack reducer. Single owner; no interior locking.
pub struct Projector {
    store: CursorStore,
    limits: Limits,
    /// The last position durably written (or loaded and validated).
    committed: Position,
    /// The last row scanned.
    head: Position,
    open: BTreeMap<[u8; 16], OpenTask>,
    /// `(boot_nonce, spirit_pid)` → the open task of that Spirit incarnation.
    by_pid: BTreeMap<(u64, u32), [u8; 16]>,
    /// accept insertion id → the position just before that accept row.
    pins: BTreeMap<i64, Position>,
    units: BTreeMap<u64, Unit>,
    next_seq: u64,
    counters: Counters,
    floor_since: Option<(i64, u64)>,
    floor_lapsed: bool,
    /// Batches acknowledged or parked above the cursor, by end insertion id.
    acked: BTreeMap<i64, [u8; 16]>,
    /// The acknowledged set changed since the last cursor write.
    acked_dirty: bool,
    /// The timer the cursor file holds for the committed position: `(since, lapsed)`.
    floor_file: Option<(u64, bool)>,
    /// Batch seq → reason of a park whose journal row could not be written yet.
    park_pending: BTreeMap<u64, String>,
}

fn journal_event(
    journal: Journal<'_>,
    intent: &'static str,
    fields: Vec<(&'static str, String)>,
) -> Result<(), DurableError> {
    journal(&JournalEvent { intent, fields }).map_err(DurableError::Journal)
}

impl Projector {
    /// Load the cursor, validate it against the live/exportable stream and start scanning
    /// after it. An invalid cursor is journaled, moved aside and the scan restarts from the
    /// oldest retained row.
    ///
    /// # Errors
    /// The source, the journal or the cursor file failed; nothing was exported.
    pub fn open(
        store: CursorStore,
        source: &dyn AuditSource,
        limits: Limits,
        journal: Journal<'_>,
        now_ns: u64,
    ) -> Result<Self, DurableError> {
        let mut counters = Counters::default();
        let state = match store.load_state() {
            LoadedState::Absent => None,
            LoadedState::Io(kind) => return Err(DurableError::CursorRead(kind)),
            LoadedState::Valid(state) => match validate(source, &state.position)? {
                None => Some(state),
                Some(reason) => {
                    reset(&store, journal, reason, now_ns)?;
                    counters.cursor_resets += 1;
                    None
                }
            },
            LoadedState::Rejected(reason) => {
                reset(&store, journal, reason, now_ns)?;
                counters.cursor_resets += 1;
                None
            }
        };
        let start = state
            .as_ref()
            .map_or(Position::START, |state| state.position);
        let acked: BTreeMap<i64, [u8; 16]> = state
            .as_ref()
            .map(|state| {
                state
                    .acked
                    .iter()
                    .filter(|entry| entry.end_insertion_id > start.insertion_id)
                    .map(|entry| (entry.end_insertion_id, entry.task_id))
                    .collect()
            })
            .unwrap_or_default();
        let floor_since = state.as_ref().and_then(|state| state.floor_since);
        let floor_lapsed = state.as_ref().is_some_and(|state| state.floor_lapsed);
        Ok(Self {
            store,
            limits,
            committed: start,
            head: start,
            open: BTreeMap::new(),
            by_pid: BTreeMap::new(),
            pins: BTreeMap::new(),
            units: BTreeMap::new(),
            next_seq: 1,
            counters,
            floor_since: floor_since.map(|since| (start.insertion_id, since)),
            floor_lapsed,
            acked,
            acked_dirty: false,
            floor_file: floor_since.map(|since| (since, floor_lapsed)),
            park_pending: BTreeMap::new(),
        })
    }

    #[must_use]
    pub fn counters(&self) -> &Counters {
        &self.counters
    }

    /// The last position durably written.
    #[must_use]
    pub fn committed(&self) -> Position {
        self.committed
    }

    /// The last row scanned (never behind [`Projector::committed`]).
    #[must_use]
    pub fn head(&self) -> Position {
        self.head
    }

    /// Open tasks held in memory.
    #[must_use]
    pub fn open_tasks(&self) -> usize {
        self.open.len()
    }

    /// Batches handed out or waiting, not yet acknowledged.
    #[must_use]
    pub fn unacked(&self) -> usize {
        self.units.len()
    }

    /// The position the durable cursor may take: just before the earliest pinned accept row,
    /// else the scan head.
    fn reducible(&self) -> Position {
        self.pins.values().next().copied().unwrap_or(self.head)
    }

    /// Write the cursor when the reducer moved it or the acknowledged set changed. Never moves
    /// backwards.
    fn persist(&mut self) -> Result<(), DurableError> {
        let target = self.reducible();
        if target.insertion_id > self.committed.insertion_id {
            return self.write_state(target, None);
        }
        if self.acked_dirty {
            return self.write_state(self.committed, self.floor_file);
        }
        Ok(())
    }

    /// One cursor write: `position`, the acknowledged entries above it and the floor timer.
    fn write_state(
        &mut self,
        position: Position,
        floor: Option<(u64, bool)>,
    ) -> Result<(), DurableError> {
        let first = position.insertion_id.saturating_add(1);
        let state = CursorState {
            position,
            acked: self
                .acked
                .range(first..)
                .map(|(end, task)| AckedTask {
                    task_id: *task,
                    end_insertion_id: *end,
                })
                .collect(),
            floor_since: floor.map(|(since, _)| since),
            floor_lapsed: floor.is_some_and(|(_, lapsed)| lapsed),
        };
        self.store
            .save_state(&state)
            .map_err(DurableError::Cursor)?;
        self.committed = position;
        self.floor_file = floor;
        self.acked_dirty = false;
        self.acked = self.acked.split_off(&first);
        Ok(())
    }

    /// Record a released batch above the cursor; entries the cursor will pass are dropped and
    /// the bound evicts the oldest, counted.
    fn remember_released(&mut self, batch: &Batch) {
        self.acked
            .insert(batch.end_insertion_id, batch.window.task_id);
        self.acked_dirty = true;
        let first = self.reducible().insertion_id.saturating_add(1);
        self.acked = self.acked.split_off(&first);
        let bound = self.limits.max_acked_tasks.min(MAX_ACKED_TASKS);
        while self.acked.len() > bound {
            self.acked.pop_first();
            self.counters.acked_evictions += 1;
        }
    }

    fn lapse(
        &mut self,
        journal: Journal<'_>,
        task_id: [u8; 16],
        reason: &'static str,
    ) -> Result<(), DurableError> {
        let Some(task) = self.open.get(&task_id) else {
            return Ok(());
        };
        journal_event(
            journal,
            "otel.task.lapsed",
            vec![
                ("task_id", hex16(&task_id)),
                ("from", task.accept_id.to_string()),
                ("reason", reason.to_owned()),
            ],
        )?;
        if let Some(task) = self.open.remove(&task_id) {
            self.by_pid.remove(&(task.boot, task.pid));
            self.pins.remove(&task.accept_id);
            self.counters.lapsed_tasks += 1;
        }
        Ok(())
    }

    /// Read at most one page, plan complete tasks and hand out every batch that is ready.
    ///
    /// # Errors
    /// Source, journal or cursor failure. A cursor-write failure leaves the planned batches
    /// in memory (returned by the next poll) and the durable cursor unchanged.
    pub fn poll(
        &mut self,
        source: &dyn AuditSource,
        journal: Journal<'_>,
        now_ns: u64,
    ) -> Result<Poll, DurableError> {
        self.retry_pending_parks(journal);
        let caught_up = if self.units.len() < self.limits.max_unacked_batches {
            let caught_up = self.scan_page(source, journal)?;
            if caught_up && self.units.len() < self.limits.max_unacked_batches {
                // Lapse only at the scan tail. A historical accept might have a
                // terminal in the next page even though its timestamp is old.
                let stale: Vec<_> = self
                    .open
                    .iter()
                    .filter(|(_, task)| {
                        now_ns.saturating_sub(task.start_ns) > self.limits.open_task_lapse_ns
                    })
                    .map(|(id, _)| *id)
                    .collect();
                for task_id in stale {
                    self.lapse(journal, task_id, "open_too_long")?;
                }
            }
            caught_up
        } else {
            true
        };
        self.persist()?;

        let mut batches = Vec::new();
        for unit in self.units.values_mut() {
            if unit.state == State::Ready {
                unit.state = State::InFlight;
                batches.push(Arc::clone(&unit.batch));
            }
        }
        Ok(Poll { batches, caught_up })
    }

    /// One page. Returns `true` when the stream end was reached.
    ///
    /// The page is read FIRST and the registry snapshot of expired segments is taken AFTER it
    /// (the [`AuditSource`] order contract). The read skips a segment that has expired (its
    /// rows are absent), and an expiry commits before a read that skips it, so a snapshot
    /// taken after the read names every segment the read skipped. A range with no row inside
    /// it and a row beyond it was therefore skipped: the rows before it are applied, the gap
    /// is journaled and the head moves to its end before any row beyond it is applied (those
    /// rows are read again by the next scan). A range the page holds a row of was read live
    /// and is ignored once the head passes it.
    fn scan_page(
        &mut self,
        source: &dyn AuditSource,
        journal: Journal<'_>,
    ) -> Result<bool, DurableError> {
        let after = self.head.insertion_id;
        let rows = source.read_after(after, self.limits.page_rows)?;
        let ranges = source.expired_ranges()?;
        let skipped = ranges
            .iter()
            .filter(|range| range.last_rowid > after)
            .filter(|range| {
                rows.is_empty()
                    || (!rows.iter().any(|row| {
                        (range.first_rowid..=range.last_rowid).contains(&row.insertion_id)
                    }) && rows.iter().any(|row| row.insertion_id > range.last_rowid))
            })
            .min_by_key(|range| range.first_rowid)
            .copied();
        let Some(range) = skipped else {
            let full = rows.len() >= self.limits.page_rows;
            for row in rows {
                self.apply(row, journal)?;
                if self.units.len() == self.limits.max_unacked_batches {
                    // Discard the unread suffix of the page, not its position:
                    // after an acknowledgement the next scan reads it again.
                    return Ok(true);
                }
            }
            return Ok(!full
                && !ranges
                    .iter()
                    .any(|range| range.last_rowid > self.head.insertion_id));
        };
        for row in rows
            .into_iter()
            .take_while(|row| row.insertion_id < range.first_rowid)
        {
            self.apply(row, journal)?;
            if self.units.len() == self.limits.max_unacked_batches {
                return Ok(true);
            }
        }
        let from = range
            .first_rowid
            .max(self.head.insertion_id.saturating_add(1));
        // An open window could have lost model or tool rows in this range. Never export it as
        // if the trace were complete.
        while let Some(&task) = self.open.keys().next() {
            self.lapse(journal, task, "audit_gap")?;
        }
        journal_event(
            journal,
            "otel.gap",
            vec![
                ("from", from.to_string()),
                ("to", range.last_rowid.to_string()),
                ("segment_seq", range.seq.to_string()),
            ],
        )?;
        self.counters.gaps += 1;
        self.head = Position {
            insertion_id: range.last_rowid,
            frame_id: None,
        };
        // More rows (or more gaps) may follow the range.
        Ok(false)
    }

    fn apply(&mut self, row: SourceRow, journal: Journal<'_>) -> Result<(), DurableError> {
        if row.insertion_id <= self.head.insertion_id {
            // A source that repeats or reorders rows must not move the scan backwards.
            return Ok(());
        }
        self.counters.scanned_rows += 1;
        let before = self.head;
        let boot_nonce = row.boot_nonce;
        let committed = |body| CommittedRow {
            insertion_id: row.insertion_id,
            frame_id: row.frame_id,
            timestamp_ns: row.timestamp_ns,
            spirit_pid: row.spirit_pid,
            body,
        };
        match row.fact {
            RowFact::Other => {}
            RowFact::Malformed => self.counters.malformed_rows += 1,
            RowFact::TaskAccepted {
                task_id,
                spirit_name,
            } => {
                if self.open.contains_key(&task_id) {
                    self.counters.duplicate_accepts += 1;
                } else {
                    // Pid 0 is a row the Host repaired at boot before any Spirit had a pid (story 43.4): several
                    // such tasks are open together and none supersedes another.
                    if row.spirit_pid != 0 {
                        if let Some(previous) =
                            self.by_pid.get(&(row.boot_nonce, row.spirit_pid)).copied()
                        {
                            self.lapse(journal, previous, "superseded")?;
                        }
                    }
                    while self.open.len() >= self.limits.max_open_tasks {
                        let oldest = self
                            .open
                            .iter()
                            .min_by_key(|(_, task)| task.accept_id)
                            .map(|(id, _)| *id);
                        match oldest {
                            Some(id) => self.lapse(journal, id, "open_task_limit")?,
                            None => break,
                        }
                    }
                    self.pins.insert(row.insertion_id, before);
                    if row.spirit_pid != 0 {
                        self.by_pid
                            .insert((row.boot_nonce, row.spirit_pid), task_id);
                    }
                    self.open.insert(
                        task_id,
                        OpenTask {
                            boot: row.boot_nonce,
                            pid: row.spirit_pid,
                            name: spirit_name,
                            start_ns: row.timestamp_ns,
                            accept_id: row.insertion_id,
                            rows: Vec::new(),
                        },
                    );
                }
            }
            RowFact::TaskEnded { task_id } => match self.open.remove(&task_id) {
                None => self.counters.unmatched_terminals += 1,
                Some(task) => {
                    self.by_pid.remove(&(task.boot, task.pid));
                    if self.acked.get(&row.insertion_id) == Some(&task_id) {
                        // The cursor file recorded this task acknowledged before the restart.
                        self.pins.remove(&task.accept_id);
                        self.counters.skipped_acknowledged_tasks += 1;
                    } else {
                        let end_ns = if row.timestamp_ns < task.start_ns {
                            self.counters.inverted_windows += 1;
                            task.start_ns
                        } else {
                            row.timestamp_ns
                        };
                        let seq = self.next_seq;
                        self.next_seq += 1;
                        let batch = Arc::new(Batch {
                            seq,
                            window: TaskWindow {
                                task_id,
                                spirit_pid: task.pid,
                                spirit_name: task.name,
                                start_ns: task.start_ns,
                                end_ns,
                            },
                            rows: task.rows,
                            accept_insertion_id: task.accept_id,
                            end_insertion_id: row.insertion_id,
                        });
                        // The pin stays until the batch is acknowledged.
                        self.units.insert(
                            seq,
                            Unit {
                                batch,
                                state: State::Ready,
                            },
                        );
                    }
                }
            },
            RowFact::Genai(body) => self.attach(boot_nonce, committed(body), journal)?,
            // A halt raise joins a task window exactly like a model or tool row.
            RowFact::Halt(halt) => {
                self.attach(boot_nonce, committed(RowBody::Halt(halt)), journal)?;
            }
        }
        self.head = Position {
            insertion_id: row.insertion_id,
            frame_id: Some(row.frame_id),
        };
        Ok(())
    }

    /// Attribute one projected row to the open task of its Spirit incarnation (D-23-3-11 A);
    /// a row of no open window is counted `unattributed_rows`.
    fn attach(
        &mut self,
        boot_nonce: u64,
        row: CommittedRow,
        journal: Journal<'_>,
    ) -> Result<(), DurableError> {
        let by_pid = self.by_pid.get(&(boot_nonce, row.spirit_pid)).copied();
        let full = by_pid
            .and_then(|task_id| self.open.get(&task_id))
            .is_some_and(|task| task.rows.len() >= self.limits.max_rows_per_task);
        match by_pid.zip(Some(full)) {
            None => self.counters.unattributed_rows += 1,
            // A window missing calls is never exported as a complete trace: the task
            // lapses, journaled, and its later rows count as unattributed.
            Some((task_id, true)) => {
                self.counters.truncated_rows += 1;
                self.lapse(journal, task_id, "row_limit")?;
            }
            Some((task_id, false)) => {
                if let Some(task) = self.open.get_mut(&task_id) {
                    task.rows.push(row);
                }
            }
        }
        Ok(())
    }

    /// The collector acknowledged batch `seq` with a 2xx. Releases its pin and writes the
    /// cursor when that moved it. Returns `false` for an unknown (already acknowledged) batch.
    ///
    /// # Errors
    /// The cursor could not be written; the acknowledgement stays applied in memory and the
    /// next [`Projector::poll`] or acknowledgement retries the write.
    pub fn acknowledge(&mut self, seq: u64) -> Result<bool, DurableError> {
        let Some(unit) = self.units.remove(&seq) else {
            return Ok(false);
        };
        self.park_pending.remove(&seq);
        self.pins.remove(&unit.batch.accept_insertion_id);
        self.remember_released(&unit.batch);
        self.persist()?;
        Ok(true)
    }

    /// The export of batch `seq` failed or timed out: it becomes ready again, the cursor
    /// stays, and later batches may still be acknowledged. A batch whose park is pending is
    /// never made ready: it must not be exported again.
    pub fn nack(&mut self, seq: u64) {
        if self.park_pending.contains_key(&seq) {
            return;
        }
        if let Some(unit) = self.units.get_mut(&seq) {
            unit.state = State::Ready;
        }
    }

    /// The collector refused batch `seq` for a reason a resend cannot cure
    /// ([`OtlpExportError::park_reason`](crate::OtlpExportError::park_reason)), or nothing can
    /// deliver it. The batch is released **visibly**: `otel.batch.parked` is journaled first
    /// (task id, insertion range, reason code), then its pin and memory are dropped and the
    /// cursor may pass it. Like an acknowledged batch it is recorded in the cursor file when an
    /// earlier pin holds the cursor back, so a restart does not read it again. Pending state
    /// never grows with poisoned batches; the loss is a journaled, counted outcome, never a
    /// silent skip.
    ///
    /// # Errors
    /// The journal or the cursor write failed. On a journal failure nothing was released, but
    /// the park is remembered ([`Projector::pending_parks`]): the batch stays in flight (it is
    /// not offered for export again, which a `partial_rejection` must never be) and the next
    /// [`Projector::poll`] journals the row again.
    pub fn park(
        &mut self,
        seq: u64,
        journal: Journal<'_>,
        reason: &str,
    ) -> Result<bool, DurableError> {
        let Some(unit) = self.units.get_mut(&seq) else {
            self.park_pending.remove(&seq);
            return Ok(false);
        };
        let journaled = journal_event(
            journal,
            "otel.batch.parked",
            vec![
                ("task_id", hex16(&unit.batch.window.task_id)),
                ("from", unit.batch.accept_insertion_id.to_string()),
                ("to", unit.batch.end_insertion_id.to_string()),
                ("reason", reason.to_owned()),
            ],
        );
        if let Err(error) = journaled {
            unit.state = State::InFlight;
            self.park_pending
                .entry(seq)
                .or_insert_with(|| reason.to_owned());
            return Err(error);
        }
        self.park_pending.remove(&seq);
        if let Some(unit) = self.units.remove(&seq) {
            self.pins.remove(&unit.batch.accept_insertion_id);
            self.remember_released(&unit.batch);
        }
        self.counters.parked_batches += 1;
        self.persist()?;
        Ok(true)
    }

    /// The value for `rotate_through`'s `external_floor`. The committed cursor holds rotation
    /// while rows beyond it are owed; after [`Limits::floor_lapse_ns`] without cursor movement
    /// it lapses (journaled once as `otel.floor.lapsed`) and rotation proceeds.
    ///
    /// The decision comes from the in-memory timer alone. The timer is also written to the
    /// cursor file, once when it starts and once when it lapses, so a restart continues the
    /// elapsed time and does not journal the lapse a second time; that write is best effort
    /// (a failed one is counted in [`Counters::floor_timer_write_failures`] and tried again on
    /// the next call) and never holds the floor: an unwritable cursor file must not hold audit
    /// rotation for as long as it lasts.
    ///
    /// # Errors
    /// The source or the journal failed.
    pub fn rotation_floor(
        &mut self,
        source: &dyn AuditSource,
        journal: Journal<'_>,
        now_ns: u64,
    ) -> Result<FloorDecision, DurableError> {
        let id = self.committed.insertion_id;
        let owed = source.high_water()? > id;
        let since = match self.floor_since {
            Some((tracked, since)) if tracked == id && owed => since,
            _ => {
                self.floor_since = Some((id, now_ns));
                self.floor_lapsed = false;
                now_ns
            }
        };
        if !owed {
            return Ok(FloorDecision::Hold { through: id });
        }
        let held = now_ns.saturating_sub(since);
        let lapsing = held >= self.limits.floor_lapse_ns;
        if lapsing && !self.floor_lapsed {
            journal_event(
                journal,
                "otel.floor.lapsed",
                vec![("cursor", id.to_string()), ("held_ns", held.to_string())],
            )?;
            self.floor_lapsed = true;
            self.counters.floor_lapses += 1;
        }
        let timer = Some((since, self.floor_lapsed));
        if self.floor_file != timer && self.write_state(self.committed, timer).is_err() {
            self.counters.floor_timer_write_failures += 1;
        }
        Ok(if lapsing {
            FloorDecision::Lapsed { held_for_ns: held }
        } else {
            FloorDecision::Hold { through: id }
        })
    }

    /// Batches whose `otel.batch.parked` row could not be journaled yet; each is retried by
    /// every [`Projector::poll`] and is never offered for export again.
    #[must_use]
    pub fn pending_parks(&self) -> usize {
        self.park_pending.len()
    }

    /// Retry every park whose journal write failed. A park that fails again stays pending.
    fn retry_pending_parks(&mut self, journal: Journal<'_>) {
        let pending: Vec<(u64, String)> = self
            .park_pending
            .iter()
            .map(|(seq, reason)| (*seq, reason.clone()))
            .collect();
        for (seq, reason) in pending {
            // A journal failure leaves the entry; a cursor failure after the release is
            // retried by the `persist` of the poll that called this.
            let _ = self.park(seq, journal, &reason);
        }
    }
}

/// `Some(reason)` when the log is not the one this cursor was taken from.
fn validate(
    source: &dyn AuditSource,
    cursor: &Position,
) -> Result<Option<ResetReason>, DurableError> {
    if cursor.insertion_id == 0 {
        return Ok(None);
    }
    if cursor.insertion_id > source.high_water()? {
        return Ok(Some(ResetReason::AheadOfLog));
    }
    match (&cursor.frame_id, source.frame_at(cursor.insertion_id)?) {
        (Some(expected), Some(found)) if *expected != found => {
            Ok(Some(ResetReason::AnchorMismatch))
        }
        (None, _) => {
            let evidence = source
                .expired_ranges()?
                .iter()
                .any(|range| range.last_rowid == cursor.insertion_id);
            Ok((!evidence).then_some(ResetReason::GapEvidenceLost))
        }
        _ => Ok(None),
    }
}

fn reset(
    store: &CursorStore,
    journal: Journal<'_>,
    reason: ResetReason,
    now_ns: u64,
) -> Result<(), DurableError> {
    journal_event(
        journal,
        "otel.cursor.reset",
        vec![("reason", reason.code().to_owned())],
    )?;
    store.move_aside(now_ns).map_err(DurableError::Cursor)
}

/// Decode a 26-character Crockford base32 ULID into its 16 bytes.
#[must_use]
pub fn ulid_from_string(text: &str) -> Option<[u8; 16]> {
    const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    if text.len() != 26 || !text.is_ascii() {
        return None;
    }
    let mut value: u128 = 0;
    for (index, byte) in text.bytes().enumerate() {
        let digit = ALPHABET
            .iter()
            .position(|candidate| *candidate == byte.to_ascii_uppercase())?
            as u128;
        // The first character carries only 3 bits (128 = 3 + 25 * 5).
        if index == 0 && digit > 7 {
            return None;
        }
        value = (value << 5) | digit;
    }
    Some(value.to_be_bytes())
}
