//! Shared fixtures: a crypto provider over ring, a key port whose health a test can flip, a manual clock.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Arc;

use maos_domain::ports::crypto::CryptoError;
use maos_domain::ports::{CryptoProvider, KeyManagementPort, KmsError};
use maos_secrets::LocalMasterKeyKms;
use ring::aead;

use crate::{
    AcceptRequest, Clock, Limits, Scope, ScopedKey, SealKeys, StoreConfig, StoreError, TaskStore,
};

pub(super) const DAY_NS: i64 = 86_400_000_000_000;
pub(super) const MASTER_KEY: [u8; 32] = [7; 32];

/// AES-256-GCM through ring: what `RingCryptoProvider` does, without a dependency on the kernel crate.
pub(super) struct TestCrypto;

impl CryptoProvider for TestCrypto {
    fn verify_signature(&self, _: &[u8], _: &[u8], _: &[u8]) -> Result<(), CryptoError> {
        Err(CryptoError::SignatureInvalid)
    }

    fn seal_for_export(
        &self,
        key: &[u8],
        nonce: &[u8],
        aad: &[u8],
        plaintext: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        let key = aead::LessSafeKey::new(
            aead::UnboundKey::new(&aead::AES_256_GCM, key)
                .map_err(|_| CryptoError::MalformedKey("key"))?,
        );
        let nonce = aead::Nonce::try_assume_unique_for_key(nonce)
            .map_err(|_| CryptoError::OperationFailed("nonce"))?;
        let mut buffer = plaintext.to_vec();
        key.seal_in_place_append_tag(nonce, aead::Aad::from(aad), &mut buffer)
            .map_err(|_| CryptoError::OperationFailed("seal"))?;
        Ok(buffer)
    }

    fn sign_capability_token(&self, _: &[u8], _: &[u8]) -> Result<Vec<u8>, CryptoError> {
        Err(CryptoError::MalformedKey("unused"))
    }
}

/// A key port over a local master key whose health a test flips.
pub(super) struct SwitchKms {
    inner: LocalMasterKeyKms,
    healthy: AtomicBool,
}

impl SwitchKms {
    pub(super) fn new(master: &[u8]) -> Arc<Self> {
        Arc::new(Self {
            inner: LocalMasterKeyKms::from_master_key(master).expect("32 bytes"),
            healthy: AtomicBool::new(true),
        })
    }

    pub(super) fn set_healthy(&self, healthy: bool) {
        self.healthy.store(healthy, Ordering::SeqCst);
    }
}

impl KeyManagementPort for SwitchKms {
    fn wrap_data_key(&self, data_key: &[u8]) -> Result<Vec<u8>, KmsError> {
        self.inner.wrap_data_key(data_key)
    }
    fn unwrap_data_key(&self, wrapped: &[u8]) -> Result<Vec<u8>, KmsError> {
        self.inner.unwrap_data_key(wrapped)
    }
    fn is_healthy(&self) -> bool {
        self.healthy.load(Ordering::SeqCst) && self.inner.is_healthy()
    }
}

pub(super) struct ManualClock(AtomicI64);

impl ManualClock {
    pub(super) fn new(start_ns: i64) -> Arc<Self> {
        Arc::new(Self(AtomicI64::new(start_ns)))
    }
    pub(super) fn advance(&self, ns: i64) {
        self.0.fetch_add(ns, Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn now_ns(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

pub(super) fn keys_over(kms: &Arc<SwitchKms>) -> SealKeys {
    SealKeys::new(
        Arc::clone(kms) as Arc<dyn KeyManagementPort>,
        Arc::new(TestCrypto),
        "test:key",
    )
}

/// A temporary directory with a store directory inside it, a switchable key port and a manual clock.
pub(super) struct Fixture {
    pub root: tempfile::TempDir,
    pub kms: Arc<SwitchKms>,
    pub clock: Arc<ManualClock>,
}

impl Fixture {
    pub(super) fn new() -> Self {
        Self {
            root: tempfile::tempdir().expect("temp dir"),
            kms: SwitchKms::new(&MASTER_KEY),
            clock: ManualClock::new(1_000 * DAY_NS),
        }
    }

    pub(super) fn dir(&self) -> PathBuf {
        self.root.path().join("tasks")
    }

    pub(super) fn config(&self) -> StoreConfig {
        StoreConfig::new(self.dir())
    }

    pub(super) fn try_open(
        &self,
        config: StoreConfig,
        keys: Option<SealKeys>,
    ) -> Result<TaskStore, StoreError> {
        TaskStore::open(config, keys, Arc::clone(&self.clock) as Arc<dyn Clock>)
    }

    pub(super) fn open(&self) -> TaskStore {
        self.try_open(self.config(), Some(keys_over(&self.kms)))
            .expect("open the store")
    }
}

pub(super) fn door_key(key: &str) -> ScopedKey<'_> {
    ScopedKey {
        scope: Scope::Door,
        principal: "op:alice",
        key,
        legacy_digest: None,
    }
}

pub(super) fn request<'a>(text: &'a str, key: Option<ScopedKey<'a>>) -> AcceptRequest<'a> {
    AcceptRequest {
        origin: "door",
        actor: "op:alice",
        spirit_id: "worker",
        text,
        requires_assertion: false,
        class_id: "installed.worker",
        operation_id: "op-1",
        key,
        limits: Limits::default(),
    }
}

/// Count rows of a table through the store's own connection.
pub(super) fn count(store: &TaskStore, table: &str) -> i64 {
    store
        .lock()
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .expect("count")
}

/// End a task by hand, as the terminal commit of a later story will: state, end time and the replay window.
pub(super) fn end_task(
    store: &TaskStore,
    task_id: &str,
    state: &str,
    ended_ns: i64,
    window_ns: i64,
) {
    store
        .lock()
        .execute(
            "UPDATE task SET state = ?2, ended_ns = ?3, replay_until_ns = ?4, sealed_request = NULL WHERE task_id = ?1",
            rusqlite::params![task_id, state, ended_ns, ended_ns + window_ns],
        )
        .expect("end the task");
}

impl ManualClock {
    pub(super) fn now(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// Begin an attempt on a task whose acceptance row the test treats as logged: the store starts only tasks that carry
/// the marker, so the tests that are not about the marker set it first.
pub(super) trait BeginLogged {
    fn begin_logged(&self, task_id: &str) -> Result<Option<crate::Attempt>, StoreError>;
}

impl BeginLogged for TaskStore {
    fn begin_logged(&self, task_id: &str) -> Result<Option<crate::Attempt>, StoreError> {
        self.mark_acceptance_logged(task_id)?;
        self.begin_attempt(task_id)
    }
}

impl TaskStore {
    /// The attempt a terminal proposal for `task_id` names: the current one, or an id no attempt has.
    pub(crate) fn attempt_of(&self, task_id: &str) -> String {
        self.task(task_id)
            .expect("read the task")
            .and_then(|task| task.current_attempt)
            .unwrap_or_else(|| "no-attempt".to_owned())
    }
}
