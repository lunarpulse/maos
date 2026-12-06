//! Story 23-4 (D-23-4-03, D-23-4-07, D-23-4-08) — the durable SIEM cursor.
//!
//! The cursor is the insertion id of the last row the sink acknowledged plus that row's
//! `frame_id` (the anchor that catches a replaced or restored log), stored beside the audit
//! store as `maos.siem-cursor.v1` JSON together with a hash of the sink's identity (so a
//! changed endpoint or file path restarts from the oldest retained row instead of resuming
//! another collector's position). It is written to a fresh exclusive sibling, `fsync`,
//! `rename`, directory `fsync`.
//!
//! ## Namespace
//!
//! The cursor belongs to ONE audit database. Its name, generated family and refusal rule are
//! defined once in [`maos_audit::siem_cursor`] (always built, shared with purge): the canonical
//! database keeps `siem-cursor.json`; every other database owns
//! `siem-cursor.json.<sha256 of its file name>`, a constant-length name however long the
//! database name is, so the temporary and recovery names stay within file-name limits. A
//! database whose own file name contains `siem-cursor.json` is refused
//! ([`maos_audit::siem_cursor::cursor_path_for`] returns `None`): such a store neither reads,
//! moves nor writes anything.
//!
//! Bounded history replay: a cursor written by an earlier build beside a NON-canonical
//! database is not adopted (its owner is ambiguous when several databases share a directory);
//! that export restarts from the oldest retained row — at-least-once, never a skip — and the
//! old file is left untouched.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use maos_audit::siem_cursor::{cursor_path_for, CURSOR_FILE};
use sha2::{Digest, Sha256};

/// Schema tag written into, and required of, the file.
pub const CURSOR_VERSION: &str = "maos.siem-cursor.v1";
/// A genuine cursor file is a few hundred bytes; anything larger is not one.
pub const MAX_CURSOR_BYTES: u64 = 4096;
/// A fingerprint hashes the length and at most this many leading bytes.
const MAX_FINGERPRINT_BYTES: u64 = 64 * 1024;
/// The first 16 bytes of every SQLite (hence audit) database; a cursor is JSON and never has them.
const SQLITE_HEADER: &[u8; 16] = b"SQLite format 3\0";

/// Where an export resumes: after `insertion_id`, whose row carried `frame_id` (`None` after
/// the cursor moved past an expired segment, which has no row to name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub insertion_id: i64,
    pub frame_id: Option<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct CursorFile {
    version: String,
    sink: String,
    insertion_id: i64,
    frame_id: Option<String>,
}

/// Why a cursor file cannot be resumed from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetReason {
    /// The file cannot be parsed (or is larger than any cursor file).
    Unreadable,
    /// The file names another schema version.
    WrongVersion,
    /// The file belongs to another sink (endpoint or file path changed).
    SinkChanged,
    /// The row at the cursor's insertion id carries another `frame_id` (a restored or replaced log).
    AnchorMismatch,
    /// The cursor is beyond every insertion id the log has (a restored or replaced log).
    AheadOfLog,
    /// The cursor was parked after a gap (no `frame_id`) but no currently expired segment ends
    /// at it: the registry was restored, so the evidence for the gap no longer holds.
    GapEvidenceLost,
}

impl ResetReason {
    /// The code journaled in `siem.cursor.reset` and printed on the typed line.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Unreadable => "siem_cursor_unreadable",
            Self::WrongVersion => "siem_cursor_version",
            Self::SinkChanged => "siem_cursor_sink_changed",
            Self::AnchorMismatch => "siem_cursor_mismatch",
            Self::AheadOfLog => "siem_cursor_ahead_of_log",
            Self::GapEvidenceLost => "siem_cursor_gap_evidence_lost",
        }
    }
}

/// What the cursor file held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loaded {
    /// No file: first enable (export from the oldest retained row, nothing to journal).
    Absent,
    Valid(Cursor),
    Rejected(ResetReason),
    /// The file exists but could not be read for a reason that is not its content (also the
    /// answer of a store whose database name could alias a cursor family).
    Io(std::io::ErrorKind),
}

/// Makes the directory entry of the given file durable (`fsync` of its directory).
#[doc(hidden)]
pub type DirSync = Arc<dyn Fn(&Path) -> std::io::Result<()> + Send + Sync>;

/// Renames the first path onto the second (`std::fs::rename` by default). A test seam: a
/// failure injected here fails a save or a move-aside exactly at its rename.
#[doc(hidden)]
pub type CursorRename = Arc<dyn Fn(&Path, &Path) -> std::io::Result<()> + Send + Sync>;

/// Uniquifies temporaries within a process.
static TMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// The cursor file of one sink.
#[derive(Clone)]
pub struct CursorStore {
    path: PathBuf,
    sink_hash: String,
    /// The database name could alias a cursor family: nothing is read, moved or written.
    refused: bool,
    /// A directory sync is owed (shared by clones: one file, one barrier).
    owed: Arc<AtomicBool>,
    dir_sync: DirSync,
    /// `None` is the production `std::fs::rename`.
    rename: Option<CursorRename>,
}

impl std::fmt::Debug for CursorStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CursorStore")
            .field("path", &self.path)
            .field("refused", &self.refused)
            .field("owed", &self.owed.load(Ordering::SeqCst))
            .finish_non_exhaustive()
    }
}

impl CursorStore {
    /// The store scoped to `audit_db` (see [`cursor_path_for`]), for the sink named
    /// `sink_identity` (`tls://host:port`, `file:<path>`). A database whose name could alias a
    /// cursor family yields a refusing store: `load` answers [`Loaded::Io`], `save` and
    /// `move_aside` fail with `InvalidInput`, and no file is touched.
    #[must_use]
    pub fn beside(audit_db: &Path, sink_identity: &str) -> Self {
        match cursor_path_for(audit_db) {
            Some(path) => Self::at(path, sink_identity),
            None => {
                let mut store = Self::at(audit_db.with_file_name(CURSOR_FILE), sink_identity);
                store.refused = true;
                store
            }
        }
    }

    #[must_use]
    pub fn at(path: PathBuf, sink_identity: &str) -> Self {
        let mut hash = Sha256::new();
        hash.update(b"maos.siem-sink.v1\0");
        hash.update(sink_identity.as_bytes());
        Self {
            path,
            sink_hash: hex::encode(hash.finalize()),
            refused: false,
            // A new process has not made the directory entry durable yet.
            owed: Arc::new(AtomicBool::new(true)),
            dir_sync: Arc::new(sync_directory),
            rename: None,
        }
    }

    /// Replace the directory sync (a test seam for injected sync failures).
    #[doc(hidden)]
    #[must_use]
    pub fn with_dir_sync(mut self, dir_sync: DirSync) -> Self {
        self.dir_sync = dir_sync;
        self
    }

    /// Replace the rename (a test seam for an injected rename failure; production leaves the
    /// default `std::fs::rename`).
    #[doc(hidden)]
    #[must_use]
    pub fn with_rename(mut self, rename: CursorRename) -> Self {
        self.rename = Some(rename);
        self
    }

    fn rename_file(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        match &self.rename {
            Some(rename) => rename(from, to),
            None => std::fs::rename(from, to),
        }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The sink-identity hash stored in the file.
    #[must_use]
    pub fn sink_hash(&self) -> &str {
        &self.sink_hash
    }

    fn guard(&self) -> std::io::Result<()> {
        if self.refused {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "audit database name could alias a SIEM cursor file",
            ));
        }
        Ok(())
    }

    /// Short stable fingerprint of the cursor file's current bytes (`"none"` when it cannot
    /// be read, `"irregular"` when it is not a regular file): the identity of a bad cursor, so
    /// a reset is journaled once per bad file. Streams at most 64 KiB plus the length; it never
    /// holds the file in memory.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        if self.refused {
            return "none".to_owned();
        }
        // (judged on the opened file below)
        let file = match self.probe() {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::InvalidInput => {
                return "irregular".to_owned();
            }
            Err(_) => return "none".to_owned(),
        };
        let Ok(meta) = file.metadata() else {
            return "none".to_owned();
        };
        let mut hasher = Sha256::new();
        hasher.update(meta.len().to_le_bytes());
        let mut limited = file.take(MAX_FINGERPRINT_BYTES);
        let mut buffer = [0_u8; 8192];
        loop {
            match limited.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => hasher.update(&buffer[..read]),
                Err(_) => return "none".to_owned(),
            }
        }
        hex::encode(&hasher.finalize()[..8])
    }

    /// Read the file. A stray temporary is never read. A directory-entry sync still owed (a
    /// previous rename whose sync failed, or this process's first look) is retried FIRST and,
    /// while it fails, the cursor is not trusted: the result is [`Loaded::Io`], so no batch is
    /// sent on a cursor a power loss could still roll back, and an idle tick cannot report
    /// recovery. A path that is not a regular file is [`Loaded::Io`] without being read; a
    /// regular file larger than [`MAX_CURSOR_BYTES`] is rejected as unreadable without being
    /// read in full.
    #[must_use]
    pub fn load(&self) -> Loaded {
        if let Err(error) = self.guard() {
            return Loaded::Io(error.kind());
        }
        if let Err(error) = self.settle() {
            return Loaded::Io(error.kind());
        }
        let file = match self.probe() {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Loaded::Absent,
            // A transient or environmental failure (EMFILE, EIO, a permission change) says
            // nothing about the cursor's content: keep it, fail the tick. A foreign
            // destination (directory, link, device, audit database) is never followed, read
            // or moved; the tick fails until the operator clears it.
            Err(error) => return Loaded::Io(error.kind()),
        };
        let Ok(meta) = file.metadata() else {
            return Loaded::Io(std::io::ErrorKind::Other);
        };
        if meta.len() > MAX_CURSOR_BYTES {
            return Loaded::Rejected(ResetReason::Unreadable);
        }
        let mut bytes = Vec::new();
        if let Err(error) = file.take(MAX_CURSOR_BYTES + 1).read_to_end(&mut bytes) {
            return Loaded::Io(error.kind());
        }
        if bytes.len() as u64 > MAX_CURSOR_BYTES {
            return Loaded::Rejected(ResetReason::Unreadable);
        }
        let Ok(file) = serde_json::from_slice::<CursorFile>(&bytes) else {
            return Loaded::Rejected(ResetReason::Unreadable);
        };
        if file.version != CURSOR_VERSION {
            return Loaded::Rejected(ResetReason::WrongVersion);
        }
        if file.sink != self.sink_hash {
            return Loaded::Rejected(ResetReason::SinkChanged);
        }
        if file.insertion_id < 0 {
            return Loaded::Rejected(ResetReason::Unreadable);
        }
        Loaded::Valid(Cursor {
            insertion_id: file.insertion_id,
            frame_id: file.frame_id,
        })
    }

    /// Persist `cursor` durably: exclusive fresh sibling, `fsync`, `rename`, directory `fsync`.
    ///
    /// A rename that succeeded leaves the new cursor VISIBLE whether or not the directory sync
    /// then did: the store remembers that the barrier is owed, and neither [`CursorStore::load`]
    /// nor the next `save` trusts the visible cursor until the sync has succeeded.
    ///
    /// # Errors
    /// Any I/O failure. A failure before the rename leaves the previous cursor file in place
    /// (and removes the temporary this call created); a failure of the directory sync leaves
    /// the new one visible with the barrier owed ([`CursorStore::barrier_owed`]).
    pub fn save(&self, cursor: &Cursor) -> std::io::Result<()> {
        self.guard()?;
        self.settle()?;
        self.probe_destination()?;
        let body = serde_json::to_vec(&CursorFile {
            version: CURSOR_VERSION.to_owned(),
            sink: self.sink_hash.clone(),
            insertion_id: cursor.insertion_id,
            frame_id: cursor.frame_id.clone(),
        })
        .map_err(std::io::Error::other)?;
        let (tmp, mut file) = self.create_tmp()?;
        let written = file
            .write_all(&body)
            .and_then(|()| file.sync_all())
            .and_then(|()| {
                drop(file);
                self.probe_destination()?;
                self.rename_file(&tmp, &self.path)
            });
        if let Err(error) = written {
            // Only the exclusive file this call created.
            let _ = std::fs::remove_file(&tmp);
            return Err(error);
        }
        // The new entry is visible from here on; durable only after the sync.
        self.owed.store(true, Ordering::SeqCst);
        self.settle()
    }

    /// Move the file aside as `<name>.corrupt-<now_ns>` (kept as evidence; purge removes it).
    /// Anything that is not a regular non-database file (an audit database, a directory, a
    /// link, a device) is refused with `InvalidInput` and never renamed.
    ///
    /// # Errors
    /// Any I/O failure other than the file being absent. A failed directory sync after a
    /// successful rename leaves the barrier owed ([`CursorStore::barrier_owed`]).
    pub fn move_aside(&self, now_ns: u64) -> std::io::Result<()> {
        self.guard()?;
        self.settle()?;
        match self.probe() {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        }
        let mut aside = self.path.clone().into_os_string();
        aside.push(format!(".corrupt-{now_ns}"));
        match self.rename_file(&self.path, &PathBuf::from(aside)) {
            Ok(()) => {
                self.owed.store(true, Ordering::SeqCst);
                self.settle()
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Open the cursor path and judge the OPENED file, not the pathname alone: it must be a
    /// regular file (same device/inode as the path's own entry on unix, so a swap between the
    /// check and the open is caught) that does not begin with the SQLite header, i.e. is not
    /// an audit database parked at the cursor name. `NotFound` when absent, `InvalidInput`
    /// when the destination is foreign. Reads at most the 16 header bytes.
    fn probe(&self) -> std::io::Result<std::fs::File> {
        let foreign =
            |what: &'static str| std::io::Error::new(std::io::ErrorKind::InvalidInput, what);
        let meta = std::fs::symlink_metadata(&self.path)?;
        if !meta.file_type().is_file() {
            return Err(foreign("SIEM cursor path is not a regular file"));
        }
        let mut file = std::fs::File::open(&self.path)?;
        let opened = file.metadata()?;
        if !opened.file_type().is_file() {
            return Err(foreign("SIEM cursor path is not a regular file"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if opened.dev() != meta.dev() || opened.ino() != meta.ino() {
                return Err(foreign("SIEM cursor path changed while it was opened"));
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
            return Err(foreign("SIEM cursor path holds an audit database"));
        }
        std::io::Seek::rewind(&mut file)?;
        Ok(file)
    }

    /// [`CursorStore::probe`] for a destination that may legitimately not exist yet.
    fn probe_destination(&self) -> std::io::Result<()> {
        match self.probe() {
            Ok(_) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// `true` while a directory sync is owed: after a rename whose sync failed, and in a new
    /// process until the first sync has succeeded.
    #[must_use]
    pub fn barrier_owed(&self) -> bool {
        self.owed.load(Ordering::SeqCst)
    }

    /// Retry the owed directory sync. Nothing is trusted (read or written) until it succeeded.
    /// A directory that does not exist holds no cursor and owes nothing.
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

    /// A fresh sibling `<cursor>.tmp-<pid>-<ns>-<seq>`, created exclusively (never truncating
    /// or following an existing entry); a name already taken is retried with the next sequence.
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

/// Makes the directory entry of `file` durable (the injectable default of [`DirSync`]).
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
