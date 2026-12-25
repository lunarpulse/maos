//! The solver the tool runs: the bytes that were hashed are the bytes that are executed.
//!
//! The path must be absolute (a bare name would be searched for on a path the hash never saw).
//! The file is opened once and read from that descriptor; the digest is taken over those bytes; the
//! same bytes are then written to a private `0700` directory and that copy is what runs. A change
//! to the original after the read cannot reach the child. (A `/proc/self/fd` exec would avoid the
//! copy but cannot run a script, which the test stand-ins are.)

use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use crate::pins::sha256_hex;

/// A verified private copy of the solver. Removed when dropped.
#[derive(Debug)]
pub struct StagedSolver {
    dir: PathBuf,
    exe: PathBuf,
}

impl StagedSolver {
    /// # Errors
    /// The path is not absolute, the file is missing or unreadable, its digest differs from
    /// `expected_sha256`, or the private copy cannot be written. The message names the path and
    /// both digests, never any file content.
    pub fn stage(path: &Path, expected_sha256: &str) -> Result<Self, String> {
        if !path.is_absolute() {
            return Err(format!("solver path {} must be absolute", path.display()));
        }
        let mut file = std::fs::File::open(path)
            .map_err(|error| format!("solver {} is not readable: {error}", path.display()))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|error| format!("solver {} is not readable: {error}", path.display()))?;
        let actual = sha256_hex(&bytes);
        if !actual.eq_ignore_ascii_case(expected_sha256) {
            return Err(format!(
                "solver {} has sha256 {actual}, not the pinned {expected_sha256}",
                path.display()
            ));
        }
        let dir = private_dir()?;
        let exe = dir.join("solver");
        let staged = Self { dir, exe };
        let mut copy = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o700)
            .open(&staged.exe)
            .map_err(|error| format!("cannot stage the solver: {error}"))?;
        copy.write_all(&bytes)
            .map_err(|error| format!("cannot stage the solver: {error}"))?;
        copy.flush()
            .map_err(|error| format!("cannot stage the solver: {error}"))?;
        Ok(staged)
    }

    /// The path of the verified copy.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.exe
    }
}

impl Drop for StagedSolver {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn private_dir() -> Result<PathBuf, String> {
    let base = std::env::temp_dir();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    for attempt in 0_u32..32 {
        let dir = base.join(format!(
            "policy-check-{}-{nanos:x}-{attempt}",
            std::process::id()
        ));
        match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return Ok(dir),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(format!("cannot create a private directory: {error}")),
        }
    }
    Err("cannot create a private directory".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staging_refuses_a_relative_path_a_missing_file_and_a_changed_byte() {
        assert!(StagedSolver::stage(Path::new("cvc5"), &sha256_hex(b"x"))
            .expect_err("relative")
            .contains("absolute"));
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("solver");
        assert!(StagedSolver::stage(&path, &sha256_hex(b"solver")).is_err());

        std::fs::write(&path, b"solver").expect("write");
        let pin = sha256_hex(b"solver");
        let staged = StagedSolver::stage(&path, &pin).expect("matches");
        // The copy is what runs, and it is the verified bytes even if the original changes.
        std::fs::write(&path, b"other!").expect("write");
        assert_eq!(std::fs::read(staged.path()).expect("read"), b"solver");
        let copy = staged.path().to_owned();
        drop(staged);
        assert!(!copy.exists(), "the private copy outlived the run");

        let error = StagedSolver::stage(&path, &pin).expect_err("one changed file must be refused");
        assert!(error.contains("not the pinned"), "{error}");
    }
}
