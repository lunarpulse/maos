//! The cycle flock `<audit dir>/tlog.cycle.lock` (`tree_store.cycle.one_writer_per_database`,
//! E36-REQ-165).
//!
//! One checkpoint cycle runs per database. The daemon takes the lock when it starts and keeps it;
//! an offline `maosctl audit checkpoint`, `resume` or `new-origin` takes it itself and a second
//! runner gets [`None`] (`checkpoint_cycle_busy`). The lock belongs to an open file description,
//! so a killed holder releases it at once and two threads that each open the file exclude one
//! another as two processes do.
//!
//! The lock is independent of the lock order of `erasure_lock`: its holder takes the gate, the
//! holds mutex, the adapter mutex and write transactions per window, never the erasure flock, and
//! a scrub never waits for it. The lock is never waited for: an owner that is not the caller
//! answers `checkpoint_cycle_busy` at once.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use rustix::fs::{flock, FlockOperation, OFlags};

/// The lock file's name inside the audit directory.
pub const CYCLE_LOCK_NAME: &str = "tlog.cycle.lock";

/// A held cycle lock. Dropping it (or the process ending) releases it.
#[derive(Debug)]
pub struct CycleLock {
    _file: File,
    path: PathBuf,
}

fn open(dir: &Path) -> io::Result<(File, PathBuf)> {
    let path = dir.join(CYCLE_LOCK_NAME);
    // Never through a link; a flock needs no write access, so a user who may only read the file
    // can still take it. The file is created once, empty and readable by every user of the
    // directory.
    let flags = i32::try_from(OFlags::NOFOLLOW.bits()).unwrap_or(0);
    match OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(&path)
    {
        Ok(file) => Ok((file, path)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let created = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o644)
                .custom_flags(flags)
                .open(&path)?;
            Ok((created, path))
        }
        Err(error) => Err(error),
    }
}

/// Take the lock of `dir` without waiting; `Ok(None)` when another runner holds it.
pub fn try_acquire(dir: &Path) -> io::Result<Option<CycleLock>> {
    let (file, path) = open(dir)?;
    match flock(&file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(Some(CycleLock { _file: file, path })),
        Err(rustix::io::Errno::WOULDBLOCK) => Ok(None),
        Err(other) => Err(io::Error::from_raw_os_error(other.raw_os_error())),
    }
}

impl CycleLock {
    pub fn path(&self) -> &Path {
        &self.path
    }
}
