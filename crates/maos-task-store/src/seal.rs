//! Sealing of request text and results.
//!
//! One data key per task. The key port (the enterprise KMS when configured and healthy, else the local master key)
//! wraps it; the wrapped key is the task's `task_key` row. Each sealed column is `seal_at_rest_bound` under that data
//! key, with the task id, the kind of the column and the schema version as associated data, so a ciphertext copied
//! to another task or to the other column of its own task fails to open. Deleting the `task_key` row destroys the
//! only copy of the data key (erasure, story 43.10).
//!
//! The optional variants that pass plaintext through (`seal_at_rest_opt` with `None`, `seal_row_at_rest` with the KMS
//! off) are never called. With no key port, an unhealthy port or an unreadable key the store refuses to accept.

// maos-control: task_seal

use std::sync::Arc;

use maos_domain::ports::{CryptoProvider, KeyManagementPort, KmsError};
use maos_secrets::{open_at_rest_bound, seal_at_rest_bound, LocalMasterKeyKms};
use zeroize::Zeroizing;

use crate::error::StoreError;

/// Version of the sealing layout; bound into the associated data and stored in `task.seal_version`.
pub const SEAL_VERSION: u32 = 1;
const DATA_KEY_LEN: usize = 32;

/// Which column a ciphertext belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Request,
    Result,
}

impl Kind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::Result => "result",
        }
    }
}

/// The associated data of one sealed column: the task id, the column kind and the schema version.
fn associated_data(task_id: &str, kind: Kind, version: u32) -> Vec<u8> {
    let mut aad = Vec::with_capacity(64);
    aad.extend_from_slice(b"maos.task-store.seal.v1");
    for part in [task_id.as_bytes(), kind.as_str().as_bytes()] {
        aad.extend_from_slice(&(part.len() as u64).to_le_bytes());
        aad.extend_from_slice(part);
    }
    aad.extend_from_slice(&version.to_be_bytes());
    aad
}

/// The key port and crypto provider the store seals with, and the identifier of the key custody they stand for.
#[derive(Clone)]
pub struct SealKeys {
    port: Arc<dyn KeyManagementPort>,
    crypto: Arc<dyn CryptoProvider>,
    key_id: String,
}

impl SealKeys {
    /// `key_id` names the custody (for example `local:<digest prefix>` or the KMS key id); it is stored in
    /// `meta.seal_key_id` and in each task row and is never secret.
    pub fn new(
        port: Arc<dyn KeyManagementPort>,
        crypto: Arc<dyn CryptoProvider>,
        key_id: impl Into<String>,
    ) -> Self {
        Self {
            port,
            crypto,
            key_id: key_id.into(),
        }
    }

    pub(crate) fn key_id(&self) -> &str {
        &self.key_id
    }

    /// Refuse unless the port reports healthy.
    pub(crate) fn require_healthy(&self) -> Result<(), StoreError> {
        if self.port.is_healthy() {
            Ok(())
        } else {
            Err(StoreError::SealUnavailable(
                "the key port is unhealthy".to_owned(),
            ))
        }
    }

    /// A fresh data key for one task and its wrapped form (the `task_key` row).
    pub(crate) fn new_task_key(&self) -> Result<(TaskKey, Vec<u8>), StoreError> {
        self.require_healthy()?;
        let mut data_key = Zeroizing::new([0u8; DATA_KEY_LEN]);
        getrandom::fill(data_key.as_mut_slice())
            .map_err(|error| StoreError::SealUnavailable(format!("no random bytes: {error}")))?;
        let wrapped = self
            .port
            .wrap_data_key(data_key.as_slice())
            .map_err(unavailable)?;
        Ok((
            TaskKey::from_data_key(data_key.as_slice(), Arc::clone(&self.crypto))?,
            wrapped,
        ))
    }

    /// The data key of a stored `task_key` row.
    pub(crate) fn task_key(&self, wrapped: &[u8]) -> Result<TaskKey, StoreError> {
        self.require_healthy()?;
        let data_key = Zeroizing::new(self.port.unwrap_data_key(wrapped).map_err(unavailable)?);
        TaskKey::from_data_key(data_key.as_slice(), Arc::clone(&self.crypto))
    }

    /// A fresh 32-byte secret and its wrapped form, for the store's keyed digests (`meta.wrapped_idem_key`).
    pub(crate) fn new_idem_secret(&self) -> Result<(Zeroizing<Vec<u8>>, Vec<u8>), StoreError> {
        self.require_healthy()?;
        let mut secret = Zeroizing::new(vec![0u8; DATA_KEY_LEN]);
        getrandom::fill(secret.as_mut_slice())
            .map_err(|error| StoreError::SealUnavailable(format!("no random bytes: {error}")))?;
        let wrapped = self
            .port
            .wrap_data_key(secret.as_slice())
            .map_err(unavailable)?;
        Ok((secret, wrapped))
    }

    pub(crate) fn unwrap_idem_secret(
        &self,
        wrapped: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        self.require_healthy()?;
        self.port
            .unwrap_data_key(wrapped)
            .map(Zeroizing::new)
            .map_err(unavailable)
    }
}

fn unavailable(error: KmsError) -> StoreError {
    StoreError::SealUnavailable(error.to_string())
}

/// One task's data key, as a key port of its own: it wraps the per-column envelope keys of that task only.
pub(crate) struct TaskKey {
    port: LocalMasterKeyKms,
    crypto: Arc<dyn CryptoProvider>,
}

impl TaskKey {
    fn from_data_key(data_key: &[u8], crypto: Arc<dyn CryptoProvider>) -> Result<Self, StoreError> {
        let port = LocalMasterKeyKms::from_master_key(data_key).map_err(unavailable)?;
        Ok(Self { port, crypto })
    }

    pub(crate) fn seal(
        &self,
        task_id: &str,
        kind: Kind,
        plaintext: &[u8],
    ) -> Result<Vec<u8>, StoreError> {
        seal_at_rest_bound(
            &self.port,
            self.crypto.as_ref(),
            &associated_data(task_id, kind, SEAL_VERSION),
            plaintext,
        )
        .map_err(unavailable)
    }

    pub(crate) fn open(
        &self,
        task_id: &str,
        kind: Kind,
        version: u32,
        sealed: &[u8],
    ) -> Result<Vec<u8>, StoreError> {
        open_at_rest_bound(&self.port, &associated_data(task_id, kind, version), sealed)
            .map_err(|error| StoreError::SealInvalid(error.to_string()))
    }
}
