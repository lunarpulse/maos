//! Story 36.3 — the private artifacts of an export and their removal (`writer_interlock.
//! private_artifacts`).
//!
//! An exporter writes `<out>.partial` (and, for a tar form, a work directory beside it) before it
//! publishes. Those paths are chosen by the operator, so the Host cannot find them from its own
//! files. Each exporter therefore keeps a marker file `<audit dir>/exports/<unique>.marker` that
//! lists its artifacts and holds an exclusive flock on it for as long as the exporter lives. A
//! killed exporter releases the flock with its process; [`remove_stale`] (run by every export and
//! by every Host start) takes the flock of each marker without waiting, and a marker it can take
//! belongs to a dead exporter: its artifacts and the marker are removed. A live exporter's marker
//! is left alone.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rustix::fs::{flock, FlockOperation};

/// The directory of the markers, inside the audit directory.
pub const EXPORTS_DIR: &str = "exports";
const MARKER_SUFFIX: &str = ".marker";
/// An artifact the registry removes must carry this in its file name: a marker that names anything
/// else is not an exporter's marker and its entry is ignored.
const ARTIFACT_NAME: &str = ".partial";

fn errno(error: rustix::io::Errno) -> io::Error {
    io::Error::from_raw_os_error(error.raw_os_error())
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A live exporter's registration. Dropping it releases the flock and removes the marker; the
/// artifacts are the exporter's own to remove (or to rename into place).
#[derive(Debug)]
pub struct Registration {
    marker: PathBuf,
    // Held for its flock.
    _file: File,
}

impl Registration {
    /// Record `artifacts` (absolute paths) under a new marker in `audit_dir` and take its flock.
    /// Call it BEFORE creating the artifacts.
    ///
    /// # Errors
    /// The exports directory or the marker cannot be created or written.
    pub fn register(audit_dir: &Path, artifacts: &[PathBuf]) -> io::Result<Self> {
        let dir = audit_dir.join(EXPORTS_DIR);
        match std::fs::create_dir(&dir) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        loop {
            let unique = format!(
                "{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos()),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            );
            let marker = dir.join(format!("{unique}{MARKER_SUFFIX}"));
            let mut file = OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&marker)?;
            flock(&file, FlockOperation::LockExclusive).map_err(errno)?;
            // A cleaner may have taken the lock between the create and ours and removed the
            // marker: then this file is no longer the one at the path, and the lock protects
            // nothing. Start again.
            let same = std::fs::metadata(&marker)
                .map(|on_disk| {
                    file.metadata().is_ok_and(|held| {
                        held.dev() == on_disk.dev() && held.ino() == on_disk.ino()
                    })
                })
                .unwrap_or(false);
            if !same {
                continue;
            }
            let mut text = String::new();
            for path in artifacts {
                text.push_str(&path.to_string_lossy());
                text.push('\n');
            }
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            return Ok(Self {
                marker,
                _file: file,
            });
        }
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        // The flock goes with the file handle; a marker that cannot be removed is found by the
        // next cleaner, which owns its flock then.
        let _ = std::fs::remove_file(&self.marker);
    }
}

/// Rename `from` to `to` and fail with `AlreadyExists` when `to` exists (`renameat2` with
/// `RENAME_NOREPLACE`): the file system decides, so nothing is replaced between a check and the
/// rename.
///
/// # Errors
/// `AlreadyExists` when `to` exists; any other rename error.
pub fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    rustix::fs::renameat_with(
        rustix::fs::CWD,
        from,
        rustix::fs::CWD,
        to,
        rustix::fs::RenameFlags::NOREPLACE,
    )
    .map_err(errno)
}

/// The one export of this audit directory that runs at a time: an exclusive, non-blocking flock
/// on `<audit>/exports/export.lock`, held for the life of the value (and released by the kernel
/// when the holder dies).
#[derive(Debug)]
pub struct ExportLock {
    _file: File,
}

impl ExportLock {
    /// Take the lock, or `Ok(None)` when another export holds it.
    ///
    /// # Errors
    /// The exports directory or the lock file cannot be created.
    pub fn try_acquire(audit_dir: &Path) -> io::Result<Option<Self>> {
        let dir = audit_dir.join(EXPORTS_DIR);
        match std::fs::create_dir(&dir) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(dir.join("export.lock"))?;
        match flock(&file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => Ok(Some(Self { _file: file })),
            Err(rustix::io::Errno::WOULDBLOCK) => Ok(None),
            Err(other) => Err(errno(other)),
        }
    }
}

/// The bytes an unprivileged writer can still use on the file system that holds `path`.
///
/// # Errors
/// `path` does not exist or the file system cannot be queried.
pub fn available_bytes(path: &Path) -> io::Result<u64> {
    let stat = rustix::fs::statvfs(path).map_err(errno)?;
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

/// Open `path` for reading only when it is a regular file that is not a symbolic link: the open
/// never blocks on a FIFO and never follows a link, and the opened handle itself is checked
/// (`fstat`), so a swap after a path check changes nothing.
///
/// # Errors
/// The path is a link, a FIFO, a device or a directory (`InvalidInput`), or cannot be opened.
pub fn open_regular_file(path: &Path) -> io::Result<File> {
    use rustix::fs::{fstat, openat, FileType, Mode, OFlags, CWD};
    let fd = openat(
        CWD,
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(errno)?;
    let stat = fstat(&fd).map_err(errno)?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("`{}` is not a regular file", path.display()),
        ));
    }
    Ok(File::from(fd))
}

fn remove_artifact(path: &Path) -> io::Result<()> {
    let named = path
        .file_name()
        .is_some_and(|name| name.to_string_lossy().contains(ARTIFACT_NAME));
    if !named {
        return Ok(());
    }
    let result = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(error) => Err(error),
    };
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Act on one marker the caller opened: take its flock without waiting, check that the open file is
/// still the one at `path` (another cleaner may have removed it, and its exporter's names may be a
/// live exporter's by now), and remove the artifacts it lists and then the marker. `Ok(true)` when
/// the marker was cleaned; `Ok(false)` when it is a live exporter's or no longer ours.
pub(crate) fn clean_marker(
    path: &Path,
    mut file: File,
    failed: &mut Option<io::Error>,
) -> io::Result<bool> {
    match flock(&file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => {}
        Err(rustix::io::Errno::WOULDBLOCK) => return Ok(false),
        Err(other) => return Err(errno(other)),
    }
    // The lock on an unlinked inode protects nothing: only the file still at the path is ours.
    let same = std::fs::metadata(path).is_ok_and(|on_disk| {
        file.metadata()
            .is_ok_and(|held| held.dev() == on_disk.dev() && held.ino() == on_disk.ino())
    });
    if !same {
        return Ok(false);
    }
    let mut text = String::new();
    if file.read_to_string(&mut text).is_err() {
        return Ok(false);
    }
    let mut complete = true;
    for line in text.lines().filter(|line| !line.is_empty()) {
        if let Err(error) = remove_artifact(Path::new(line)) {
            complete = false;
            failed.get_or_insert(error);
        }
    }
    if complete {
        // Removed while the flock is still ours.
        let _ = std::fs::remove_file(path);
    }
    Ok(complete)
}

/// Remove the artifacts of every dead exporter of `audit_dir` and their markers. Returns how many
/// exporters it cleaned up. A marker whose flock another process holds belongs to a live exporter
/// and is left alone.
///
/// # Errors
/// The exports directory cannot be read (a missing one is no error), or an artifact of a dead
/// exporter could not be removed (the first such error, after every exporter was tried; its marker
/// stays, so the next cleaner tries again).
pub fn remove_stale(audit_dir: &Path) -> io::Result<usize> {
    let dir = audit_dir.join(EXPORTS_DIR);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error),
    };
    let mut cleaned = 0;
    let mut failed: Option<io::Error> = None;
    for entry in entries {
        let path = entry?.path();
        if !path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().ends_with(MARKER_SUFFIX))
        {
            continue;
        }
        let Ok(file) = OpenOptions::new().read(true).open(&path) else {
            continue;
        };
        if clean_marker(&path, file, &mut failed)? {
            cleaned += 1;
        }
    }
    match failed {
        Some(error) => Err(error),
        None => Ok(cleaned),
    }
}
