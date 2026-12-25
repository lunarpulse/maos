//! The erasure flock `<audit dir>/tlog.erasure.lock`: lock 1 of the one lock order
//! (`writer_interlock.lock_order`).
//!
//! Order: (1) this flock, (2) the rotation gate, (3) `erasure_holds`, (4) the adapter mutex,
//! (5) a SQLite write transaction. A scrub, live or sealed, takes (1) first and blocks for it
//! before it holds anything else; boot recovery takes it first; an exporter takes it shared only
//! after it released every adapter lock. No code waits for this flock while it holds (2) to (5):
//! [`acquire`] panics in a debug or test build when the calling thread has registered one of
//! them with [`held`], so an inverted order fails its test at once instead of deadlocking a Host.
//!
//! A flock belongs to an open file description, so two threads of one process that each open the
//! file exclude one another as two processes do, and a killed holder releases it.

use std::cell::Cell;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use rustix::fs::{flock, FlockOperation, OFlags};

/// The lock file's name inside the audit directory.
pub const ERASURE_LOCK_NAME: &str = "tlog.erasure.lock";

/// The locks of the order that rank after the flock (`writer_interlock.lock_order`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    /// The rotation gate.
    Gate = 2,
    /// The `erasure_holds` mutex.
    Holds = 3,
    /// The adapter mutex.
    Inner = 4,
}

thread_local! {
    /// How many locks of each rank (2 to 4) this thread holds: a count, so a nested guard of the
    /// same rank does not clear the mark of the outer one when it drops.
    static HELD: [Cell<u32>; 5] = const { [const { Cell::new(0) }; 5] };
}

/// Register that this thread holds the lock of `rank` until the guard drops. The adapter calls
/// it where it takes a lock of the order.
#[must_use]
pub fn held(rank: Rank) -> HeldRank {
    let at = rank as usize;
    HELD.with(|held| held[at].set(held[at].get() + 1));
    HeldRank(at)
}

/// Unregisters the rank on drop.
#[derive(Debug)]
pub struct HeldRank(usize);

impl Drop for HeldRank {
    fn drop(&mut self) {
        HELD.with(|held| held[self.0].set(held[self.0].get().saturating_sub(1)));
    }
}

/// Whether this thread holds a lock that ranks after the flock.
pub fn holds_later_lock() -> bool {
    HELD.with(|held| held.iter().any(|count| count.get() != 0))
}

/// How a holder takes the flock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// A scrub and boot recovery.
    Exclusive,
    /// An exporter's final check.
    Shared,
}

/// A held erasure flock. Dropping it (or the process ending) releases it.
#[derive(Debug)]
pub struct ErasureLock {
    file: File,
    path: PathBuf,
}

fn open(dir: &Path) -> io::Result<(File, PathBuf)> {
    let path = dir.join(ERASURE_LOCK_NAME);
    // Never through a link: the file is a lock, not a place to put data. A flock needs no write
    // access, so a user who may only read the file (the lock was made by the Host's user) can
    // still take it; the file is created once, empty and readable by every user of the directory.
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

fn errno(error: rustix::io::Errno) -> io::Error {
    io::Error::from_raw_os_error(error.raw_os_error())
}

/// Take the flock of `dir`, waiting for it. A thread that already holds a later lock of the order
/// must not call this.
pub fn acquire(dir: &Path, mode: Mode) -> io::Result<ErasureLock> {
    debug_assert!(
        !holds_later_lock(),
        "lock order: the erasure flock is taken before the gate, erasure_holds and the adapter mutex"
    );
    let (file, path) = open(dir)?;
    let operation = match mode {
        Mode::Exclusive => FlockOperation::LockExclusive,
        Mode::Shared => FlockOperation::LockShared,
    };
    flock(&file, operation).map_err(errno)?;
    Ok(ErasureLock { file, path })
}

/// Take the flock without waiting; `Ok(None)` when another holder has it.
pub fn try_acquire(dir: &Path, mode: Mode) -> io::Result<Option<ErasureLock>> {
    let (file, path) = open(dir)?;
    let operation = match mode {
        Mode::Exclusive => FlockOperation::NonBlockingLockExclusive,
        Mode::Shared => FlockOperation::NonBlockingLockShared,
    };
    match flock(&file, operation) {
        Ok(()) => Ok(Some(ErasureLock { file, path })),
        Err(rustix::io::Errno::WOULDBLOCK) => Ok(None),
        Err(other) => Err(errno(other)),
    }
}

impl ErasureLock {
    /// The lock file.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ErasureLock {
    fn drop(&mut self) {
        // Closing the file releases the lock; the explicit unlock only makes the order of events
        // plain. A failure here leaves nothing to do: the close that follows releases it.
        let _ = flock(&self.file, FlockOperation::Unlock);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_file_is_readable_by_every_user_of_the_directory() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        drop(acquire(dir.path(), Mode::Exclusive).unwrap());
        let mode = std::fs::metadata(dir.path().join(ERASURE_LOCK_NAME))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode & 0o044, 0o044, "{mode:o}");
        // A reader who cannot write it still takes the lock.
        std::fs::set_permissions(
            dir.path().join(ERASURE_LOCK_NAME),
            std::fs::Permissions::from_mode(0o444),
        )
        .unwrap();
        drop(acquire(dir.path(), Mode::Exclusive).unwrap());
    }

    #[test]
    fn a_second_exclusive_holder_waits_for_the_first_and_a_dropped_lock_frees_it() {
        let dir = tempfile::tempdir().unwrap();
        let first = acquire(dir.path(), Mode::Exclusive).unwrap();
        assert!(try_acquire(dir.path(), Mode::Exclusive).unwrap().is_none());
        assert!(try_acquire(dir.path(), Mode::Shared).unwrap().is_none());
        drop(first);
        assert!(try_acquire(dir.path(), Mode::Exclusive).unwrap().is_some());
    }

    #[test]
    fn shared_holders_coexist_and_keep_an_exclusive_one_out() {
        let dir = tempfile::tempdir().unwrap();
        let a = acquire(dir.path(), Mode::Shared).unwrap();
        let b = try_acquire(dir.path(), Mode::Shared).unwrap().unwrap();
        assert!(try_acquire(dir.path(), Mode::Exclusive).unwrap().is_none());
        drop((a, b));
    }

    #[test]
    #[should_panic(expected = "lock order")]
    fn taking_the_flock_while_holding_the_gate_is_caught() {
        let dir = tempfile::tempdir().unwrap();
        let _gate = held(Rank::Gate);
        let _ = acquire(dir.path(), Mode::Exclusive);
    }

    #[test]
    fn a_nested_guard_of_the_same_rank_leaves_the_outer_one_marked() {
        let outer = held(Rank::Inner);
        {
            let _inner = held(Rank::Inner);
        }
        assert!(holds_later_lock(), "the outer guard still holds its rank");
        drop(outer);
        assert!(!holds_later_lock());
    }

    #[test]
    fn the_rank_is_released_with_its_guard() {
        {
            let _inner = held(Rank::Inner);
            assert!(holds_later_lock());
        }
        assert!(!holds_later_lock());
    }
}
