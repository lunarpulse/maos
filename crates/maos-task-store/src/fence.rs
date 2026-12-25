//! The fence: a durable file that makes every later open refuse (`task_store_fenced`) until an operator clears it.
//!
//! It is raised when what reached the disk is not known: a failed `COMMIT`, a failed `synchronous` check, a failed
//! directory sync or a sidecar marker that names another store. The handle that raised it also refuses for the rest
//! of its life, even if the file could not be written, so nothing is accepted after the doubt.
//!
//! The file is created with the store, a fixed [`SLOT`] bytes, and only ever overwritten in place and synced with
//! `fdatasync`: raising a fence allocates nothing and creates no directory entry, so it still works when the file
//! system is out of space or out of descriptors for new files. Clearing is the same overwrite.

use std::os::unix::fs::FileExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::clock::Clock;
use crate::error::StoreError;

pub(crate) const FENCE_FILE: &str = "task-store.fence";
const FENCE_HEADER: &str = "maos.task-store.fence.v1";
/// The fixed size of the fence file; the record is padded with NUL bytes.
const SLOT: usize = 512;

pub(crate) struct Fence {
    dir: PathBuf,
    raised: AtomicBool,
}

impl Fence {
    pub(crate) fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            raised: AtomicBool::new(false),
        }
    }

    /// Create the clear fence file if the store has none (a new store, or one an older build made).
    pub(crate) fn ensure_file(&self) -> std::io::Result<()> {
        let path = self.dir.join(FENCE_FILE);
        match crate::fs::private_options()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => {
                file.write_all_at(&record_clear(), 0)?;
                file.sync_all()?;
                crate::fs::sync_dir(&self.dir)
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Refuse while a fence is raised in this handle or stands on disk.
    pub(crate) fn check(&self) -> Result<(), StoreError> {
        if self.raised.load(Ordering::SeqCst) {
            return Err(StoreError::Fenced {
                reason: "this handle raised a fence".to_owned(),
            });
        }
        match read_fence_reason(&self.dir) {
            Ok(None) => Ok(()),
            Ok(Some(reason)) => Err(StoreError::Fenced { reason }),
            Err(error) => Err(StoreError::Unavailable(format!(
                "cannot read the fence file: {error}"
            ))),
        }
    }

    /// Raise the fence: refuse from now on in this handle, then overwrite the file durably. Always returns
    /// [`StoreError::Fenced`]; if the file could not be written the reason says so.
    pub(crate) fn raise(&self, reason: &str, clock: &dyn Clock) -> StoreError {
        self.raised.store(true, Ordering::SeqCst);
        raise_at(&self.dir, reason, clock)
    }
}

/// Overwrite the fence file of `dir` with a raised record and return the error to hand the caller.
pub(crate) fn raise_at(dir: &Path, reason: &str, clock: &dyn Clock) -> StoreError {
    let reason = one_line(reason);
    match overwrite(dir, &record_raised(&reason, clock.now_ns())) {
        Ok(()) => StoreError::Fenced { reason },
        Err(error) => StoreError::Fenced {
            reason: format!("{reason} (the fence file could not be written: {error})"),
        },
    }
}

fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn record_clear() -> [u8; SLOT] {
    pad(&format!("{FENCE_HEADER}\nstate=clear\n"))
}

fn record_raised(reason: &str, at_ns: i64) -> [u8; SLOT] {
    let mut text = format!("{FENCE_HEADER}\nstate=raised\nat_ns={at_ns}\nreason=");
    let room = SLOT.saturating_sub(text.len() + 1);
    let mut end = reason.len().min(room);
    while !reason.is_char_boundary(end) {
        end -= 1;
    }
    text.push_str(&reason[..end]);
    text.push('\n');
    pad(&text)
}

fn pad(text: &str) -> [u8; SLOT] {
    let mut slot = [0u8; SLOT];
    let bytes = text.as_bytes();
    let n = bytes.len().min(SLOT);
    slot[..n].copy_from_slice(&bytes[..n]);
    slot
}

/// Overwrite the existing fence file in place; never creates it, never truncates it.
fn overwrite(dir: &Path, record: &[u8; SLOT]) -> std::io::Result<()> {
    let file = crate::fs::private_options()
        .write(true)
        .open(dir.join(FENCE_FILE))?;
    file.write_all_at(record, 0)?;
    file.sync_data()
}

/// The reason of a raised fence in `dir`, or `None` when the file says clear or does not exist.
///
/// # Errors
/// The file exists and cannot be read.
pub fn read_fence_reason(dir: &Path) -> std::io::Result<Option<String>> {
    let bytes = match std::fs::read(dir.join(FENCE_FILE)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim_end_matches('\0');
    if text.lines().any(|line| line == "state=clear") {
        return Ok(None);
    }
    Ok(Some(
        text.lines()
            .find_map(|line| line.strip_prefix("reason="))
            .unwrap_or("a fence file stands without a reason")
            .to_owned(),
    ))
}

/// The operator's act: overwrite the fence file of `dir` with the clear record, durably. `Ok(false)` when no fence
/// stood. The handle that raised the fence keeps refusing; open the store again (after the process that holds it has
/// exited).
///
/// # Errors
/// The file could not be changed.
pub fn clear_fence(dir: &Path) -> std::io::Result<bool> {
    if read_fence_reason(dir)?.is_none() {
        return Ok(false);
    }
    overwrite(dir, &record_clear())?;
    Ok(true)
}
