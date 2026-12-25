//! A sealed task store in a directory the test owns, for tests that build a `DirectedTasks` registry.
#![allow(dead_code)]

use std::path::Path;
use std::sync::Arc;

use maos_bin::directed_task::TaskStoreState;

/// Open a store under `dir/tasks` with a fixed local master key.
pub(crate) fn task_store_state(dir: &Path) -> TaskStoreState {
    let kms = maos_secrets::LocalMasterKeyKms::from_master_key(&[9u8; 32]).expect("master key");
    let keys = maos_task_store::SealKeys::new(
        Arc::new(kms),
        Arc::new(maos_kernel_core::security::RingCryptoProvider),
        "test:kit",
    );
    let store = maos_task_store::TaskStore::open(
        maos_task_store::StoreConfig::new(dir.join("tasks")),
        Some(keys),
        Arc::new(maos_task_store::SystemClock),
    )
    .expect("open the task store");
    TaskStoreState::Open(Arc::new(store))
}
