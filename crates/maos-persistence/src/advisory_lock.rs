//! An advisory file lock: one `flock` on a named lock file, released when the guard drops
//! (E36 C-10, AD-35).
//!
//! The Transparency Log's writers are ordered by file locks beside the log: `tlog.erasure.lock`
//! (a scrub holds it exclusively and waits for it; an exporter holds it shared) and
//! `tlog.cycle.lock` (the checkpoint cycle holds it exclusively and never waits). This is the one
//! helper they share, so each lock opens its file the same way: created `0600` when missing, a
//! symlink at the path refused, a non-regular file refused.
//!
//! The lock belongs to the open file description, so two guards on one path conflict even inside one
//! process, and a crash releases it. It guards cooperating processes only: it does not stop a writer
//! that never asks. **Dormant:** nothing takes these locks yet; story 36.2-B takes the erasure lock
//! and story 36.2-D the cycle lock.
//!
//! Unix only. Elsewhere every call fails with `Unsupported`, as the pin-file lock does.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

/// Whether a holder excludes every other holder or only the exclusive ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockMode {
    /// Any number of shared holders; excludes exclusive holders.
    Shared,
    /// One holder; excludes shared and exclusive holders.
    Exclusive,
}

/// A held lock. Dropping it closes the file, which releases the lock.
#[derive(Debug)]
pub struct AdvisoryLock {
    _file: File,
    path: PathBuf,
}

impl AdvisoryLock {
    /// Takes the lock without waiting. `Ok(None)` means another holder has it.
    pub fn try_acquire(path: &Path, mode: LockMode) -> io::Result<Option<Self>> {
        let file = open_lock_file(path)?;
        if flock(&file, mode, false)? {
            Ok(Some(Self {
                _file: file,
                path: path.to_path_buf(),
            }))
        } else {
            Ok(None)
        }
    }

    /// Takes the lock, waiting as long as another holder has it. Callers must hold no other lock
    /// they could deadlock on while they wait (the design's lock order puts this one first).
    pub fn acquire(path: &Path, mode: LockMode) -> io::Result<Self> {
        let file = open_lock_file(path)?;
        flock(&file, mode, true)?;
        Ok(Self {
            _file: file,
            path: path.to_path_buf(),
        })
    }

    /// The lock file's path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn open_lock_file(path: &Path) -> io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
        // Never follow a planted symlink to the lock.
        options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a lock path must be a regular file",
        ));
    }
    Ok(file)
}

/// `Ok(true)` when the lock is held; `Ok(false)` only for a non-blocking request another holder
/// has. A blocking request retries when a signal interrupts the wait.
#[cfg(unix)]
fn flock(file: &File, mode: LockMode, wait: bool) -> io::Result<bool> {
    use rustix::fs::FlockOperation;
    let operation = match (mode, wait) {
        (LockMode::Shared, true) => FlockOperation::LockShared,
        (LockMode::Exclusive, true) => FlockOperation::LockExclusive,
        (LockMode::Shared, false) => FlockOperation::NonBlockingLockShared,
        (LockMode::Exclusive, false) => FlockOperation::NonBlockingLockExclusive,
    };
    loop {
        match rustix::fs::flock(file, operation) {
            Ok(()) => return Ok(true),
            Err(rustix::io::Errno::INTR) => {}
            Err(rustix::io::Errno::WOULDBLOCK) if !wait => return Ok(false),
            Err(errno) => return Err(errno.into()),
        }
    }
}

#[cfg(not(unix))]
fn flock(_file: &File, _mode: LockMode, _wait: bool) -> io::Result<bool> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn an_exclusive_holder_excludes_every_other_holder_until_it_drops() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tlog.cycle.lock");
        let first = AdvisoryLock::try_acquire(&path, LockMode::Exclusive)
            .unwrap()
            .unwrap();
        assert_eq!(first.path(), path);
        assert!(AdvisoryLock::try_acquire(&path, LockMode::Exclusive)
            .unwrap()
            .is_none());
        assert!(AdvisoryLock::try_acquire(&path, LockMode::Shared)
            .unwrap()
            .is_none());
        drop(first);
        assert!(AdvisoryLock::try_acquire(&path, LockMode::Exclusive)
            .unwrap()
            .is_some());
    }

    #[test]
    fn shared_holders_coexist_and_keep_an_exclusive_one_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tlog.erasure.lock");
        let a = AdvisoryLock::try_acquire(&path, LockMode::Shared)
            .unwrap()
            .unwrap();
        let b = AdvisoryLock::acquire(&path, LockMode::Shared).unwrap();
        assert!(AdvisoryLock::try_acquire(&path, LockMode::Exclusive)
            .unwrap()
            .is_none());
        drop(a);
        assert!(AdvisoryLock::try_acquire(&path, LockMode::Exclusive)
            .unwrap()
            .is_none());
        drop(b);
        assert!(AdvisoryLock::try_acquire(&path, LockMode::Exclusive)
            .unwrap()
            .is_some());
    }

    #[test]
    fn a_blocking_acquire_waits_for_the_holder_and_then_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wait.lock");
        let holder = AdvisoryLock::acquire(&path, LockMode::Exclusive).unwrap();
        let waiter_path = path.clone();
        let waiter = std::thread::spawn(move || {
            AdvisoryLock::acquire(&waiter_path, LockMode::Exclusive).map(|_| ())
        });
        // The waiter cannot finish while the holder lives; releasing lets it through.
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(!waiter.is_finished());
        drop(holder);
        waiter.join().unwrap().unwrap();
    }

    #[test]
    fn the_lock_file_is_private_and_a_symlink_or_directory_at_the_path_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("private.lock");
        let _held = AdvisoryLock::acquire(&path, LockMode::Exclusive).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);

        let link = dir.path().join("link.lock");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(AdvisoryLock::try_acquire(&link, LockMode::Shared).is_err());
        assert!(AdvisoryLock::try_acquire(dir.path(), LockMode::Shared).is_err());
    }
}
