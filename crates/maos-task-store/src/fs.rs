//! Small filesystem rules the store and its key custody share: private modes, symlinks refused, durable directory
//! entries.

use std::fs::{File, OpenOptions};
use std::path::Path;

/// `OpenOptions` for a file created mode 0600 that never follows a symlink at the final component.
pub(crate) fn private_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
        options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    options
}

/// Create `dir` (and missing parents) mode 0700, or accept the existing directory if no group or other bit is set.
/// The parent of every directory this call created is synced, outermost first, so no new entry of the chain is lost
/// to a power cut.
pub(crate) fn private_dir(dir: &Path) -> std::io::Result<()> {
    private_dir_syncing(dir, &mut sync_dir)
}

/// [`private_dir`] with the directory sync passed in, so a test can see which directories were synced.
pub(crate) fn private_dir_syncing(
    dir: &Path,
    sync: &mut dyn FnMut(&Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
        // The directories that do not exist yet, innermost first.
        let mut missing: Vec<&Path> = Vec::new();
        let mut at = Some(dir);
        while let Some(path) = at.filter(|p| !p.as_os_str().is_empty()) {
            if std::fs::symlink_metadata(path).is_ok() {
                break;
            }
            missing.push(path);
            at = path.parent();
        }
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        let meta = std::fs::symlink_metadata(dir)?;
        if !meta.is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "the path is not a directory (a symbolic link is refused)",
            ));
        }
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "the directory is accessible to group or other",
            ));
        }
        // The entry of each directory this call made must survive a power cut, or the files in it are lost.
        for created in missing.iter().rev() {
            if let Some(parent) = created.parent().filter(|p| !p.as_os_str().is_empty()) {
                sync(parent)?;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = sync;
        std::fs::create_dir_all(dir)?;
    }
    Ok(())
}

/// Refuse a file that is not a regular file or is readable by group or other.
pub(crate) fn check_private_file(path: &Path) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the path is not a regular file (a symbolic link is refused)",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "the file is accessible to group or other",
            ));
        }
    }
    Ok(())
}

/// fsync a directory so a created or removed entry survives a power cut.
pub(crate) fn sync_dir(dir: &Path) -> std::io::Result<()> {
    File::open(dir)?.sync_all()
}
