//! Custody of the local master key: where it lives on a Host with no enterprise KMS and what that protects.
//!
//! The key is 32 random bytes created at first use and kept as 64 hex characters in `task-store-master.key`, in a
//! directory that is mode 0700 and **separate from the store directory** (the Host passes `<MAOS home>/secrets`;
//! the store lives in `<MAOS home>/tasks`). The file is mode 0600, created with `O_EXCL`-style no-clobber linking,
//! fsynced, and refused when it is a symbolic link, is readable by group or other, or does not hold exactly 32 bytes.
//!
//! Why a file and not the Host's secret store: the default Host has no KMS and its secret store is the OS keyring
//! with the process environment as fallback. A headless Linux Host has no keyring, and the environment fallback is
//! process memory, which would lose the key at restart and make every sealed task unreadable. The Host's audit
//! signing seed follows the same custody class (an owner-only file, `~/.config/maos/audit-signing.key`, never
//! created silently by the Host), so this key adds no new kind of trust.
//!
//! What it protects against: a copy of the store file, its WAL or a `maos backup` of the log database (none of which
//! carries the key file), another local user (modes 0600 and 0700), and a leaked database dump or support bundle. What
//! it does not protect against: a process or administrator that can read the Host user's files (it reads the key
//! beside the store's owner), a backup or disk image of the whole MAOS home, and memory disclosure of the running Host.
//! An operator who needs more configures the enterprise KMS (`MAOS_KMS_*`), which the Host prefers when it is healthy.
//!
//! The key is never regenerated for an existing store: a missing key file with a store present is refused
//! (`task_seal_unavailable`), because a new key would make every sealed row unreadable and the failure would look like
//! data loss.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use maos_secrets::LocalMasterKeyKms;
use ring::digest;
use zeroize::Zeroizing;

use crate::error::StoreError;

/// File name of the master key inside the custody directory.
pub const MASTER_KEY_FILE: &str = "task-store-master.key";
const KEY_LEN: usize = 32;

/// The local key port and the identifier recorded with every sealed row.
pub struct LocalCustody {
    pub kms: LocalMasterKeyKms,
    /// `local:<first 8 bytes of SHA-256 over a label and the key, hex>`: names the key, reveals nothing usable.
    pub key_id: String,
}

/// Load the master key from `dir`; create it when `may_create` and it is absent.
///
/// Pass `may_create = !TaskStore::exists(store_dir)`: a key is created only before the store it will seal exists.
///
/// # Errors
/// [`StoreError::SealUnavailable`] when the key is absent and may not be created, unreadable, malformed, or its
/// file or directory is accessible to group or other.
pub fn local_custody(dir: &Path, may_create: bool) -> Result<LocalCustody, StoreError> {
    crate::fs::private_dir(dir).map_err(|error| unreadable(dir, &error))?;
    let path = dir.join(MASTER_KEY_FILE);
    let key = match read_key(&path) {
        Ok(Some(key)) => key,
        Ok(None) if !may_create => {
            return Err(StoreError::SealUnavailable(
                "the master key file is missing and the task store already exists; a new key would make every sealed task unreadable"
                    .to_owned(),
            ));
        }
        Ok(None) => {
            create_key(dir, &path).map_err(|error| unreadable(&path, &error))?;
            read_key(&path)
                .map_err(|error| unreadable(&path, &error))?
                .ok_or_else(|| {
                    StoreError::SealUnavailable(
                        "the master key vanished after it was created".to_owned(),
                    )
                })?
        }
        Err(error) => return Err(unreadable(&path, &error)),
    };
    let kms = LocalMasterKeyKms::from_master_key(key.as_slice())
        .map_err(|error| StoreError::SealUnavailable(error.to_string()))?;
    let mut input = Zeroizing::new(Vec::with_capacity(key.len() + 24));
    input.extend_from_slice(b"maos.task-store.key-id.v1");
    input.extend_from_slice(key.as_slice());
    let id = digest::digest(&digest::SHA256, input.as_slice());
    Ok(LocalCustody {
        kms,
        key_id: format!("local:{}", hex::encode(&id.as_ref()[..8])),
    })
}

fn unreadable(path: &Path, error: &std::io::Error) -> StoreError {
    StoreError::SealUnavailable(format!(
        "the master key at {} is unusable: {error}",
        path.display()
    ))
}

fn read_key(path: &Path) -> std::io::Result<Option<Zeroizing<Vec<u8>>>> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    crate::fs::check_private_file(path)?;
    let text = Zeroizing::new(std::fs::read_to_string(path)?);
    let bytes = hex::decode(text.trim()).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "the key file is not 64 hex characters",
        )
    })?;
    if bytes.len() != KEY_LEN {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "the key file does not hold exactly 32 bytes",
        ));
    }
    Ok(Some(Zeroizing::new(bytes)))
}

/// Write a new key beside the final name, flush it, then link it into place without replacing a key another
/// opener created first.
fn create_key(dir: &Path, path: &Path) -> std::io::Result<()> {
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    getrandom::fill(key.as_mut_slice())
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    let temporary: PathBuf = dir.join(format!(".{MASTER_KEY_FILE}.{}.tmp", std::process::id()));
    let encoded = Zeroizing::new(format!("{}\n", hex::encode(key.as_slice())));
    // A leftover from a crashed creation holds a key nobody linked into place; it is replaced.
    let _ = std::fs::remove_file(&temporary);
    let written = (|| {
        let mut file = crate::fs::private_options()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(encoded.as_bytes())?;
        file.sync_all()?;
        match std::fs::hard_link(&temporary, path) {
            Ok(()) => Ok(()),
            // Another opener created the key first: its key stands.
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(error),
        }
    })();
    let removed = std::fs::remove_file(&temporary);
    written?;
    removed?;
    crate::fs::sync_dir(dir)
}
