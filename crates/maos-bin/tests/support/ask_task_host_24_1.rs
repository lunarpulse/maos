//! Story 24.1 review R1 — a directed-task registry over the REAL Transparency Log, so an ask's
//! idempotency key, accept row and completion receipt are the durable rows the daemon writes
//! (not an in-memory fake). Included with `#[path]` after `operator_plane_support_24`.
#![allow(dead_code, unused_imports)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use maos_bin::directed_task::{
    DirectedTasks, RowError, RowWrite, RunFailure, SpiritRunState, TaskHalt, TaskHost, TaskLimits,
    TaskLog, TaskRecord, TaskRunner, TaskStoreState,
};

use crate::operator_plane_support_24::{Rig, SPIRIT};

/// The task store of a rig: one per rig for the rig's whole life, so a second `install_*` models a daemon
/// restart over the same committed tasks (the earlier registry is shut down; the store handle is shared
/// because its lifetime lock admits one opener at a time).
pub(crate) fn store_for(rig: &Rig) -> TaskStoreState {
    store_for_log(&rig.world.transparency_log)
}

/// [`store_for`] keyed by the Transparency Log the rig (or plane) was built over.
pub(crate) fn store_for_log(
    log: &Arc<maos_kernel_core::iac::TransparencyLogAdapter>,
) -> TaskStoreState {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static STORES: OnceLock<
        Mutex<HashMap<usize, (tempfile::TempDir, Arc<maos_task_store::TaskStore>)>>,
    > = OnceLock::new();
    let key = Arc::as_ptr(log) as usize;
    let mut stores = STORES
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let (_, store) = stores.entry(key).or_insert_with(|| {
        let dir = tempfile::tempdir().expect("a temporary directory for the task store");
        let kms = maos_secrets::LocalMasterKeyKms::from_master_key(&[3u8; 32]).expect("master key");
        let keys = maos_task_store::SealKeys::new(
            Arc::new(kms),
            Arc::new(maos_kernel_core::security::RingCryptoProvider),
            "test:rig",
        );
        let store = maos_task_store::TaskStore::open(
            maos_task_store::StoreConfig::new(dir.path().join("tasks")),
            Some(keys),
            Arc::new(maos_task_store::SystemClock),
        )
        .expect("open the rig's task store");
        (dir, Arc::new(store))
    });
    TaskStoreState::Open(Arc::clone(store))
}

/// The registry's host over the rig's real Transparency Log.
pub(crate) struct LogHost {
    pub(crate) log: TaskLog,
}

impl TaskHost for LogHost {
    fn spirit_state(&self, _spirit_id: &str) -> SpiritRunState {
        SpiritRunState::Running
    }
    fn now_ns(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64
    }
    fn write_accepted(&self, record: &TaskRecord) -> Result<RowWrite, RowError> {
        self.log.write_accepted(record, 0)
    }
    fn write_terminal(&self, record: &TaskRecord) -> Result<RowWrite, RowError> {
        self.log.write_terminal(record, 0)
    }
    fn write_store_opened(&self, store_id: &str) -> Result<RowWrite, RowError> {
        self.log.write_store_opened(store_id)
    }
    fn raise_store_generation(&self, store_id: &str, commit_seq: i64) -> Result<(), RowError> {
        self.log.raise_store_generation(store_id, commit_seq)
    }
    fn retire_claims(&self, task_id: &str, _spirit_id: &str) -> Result<usize, RowError> {
        self.log.retire_claims(task_id, 0)
    }
    fn write_halt_resolved(
        &self,
        _task_id: &str,
        _spirit_id: &str,
        _resolution: &str,
        _: bool,
    ) -> Result<RowWrite, RowError> {
        Ok(RowWrite::Written)
    }
    fn orphan_row(&self, task_id: &str) -> bool {
        self.log.orphan_row(task_id)
    }
    fn halt_since(&self, _spirit_id: &str, _since_ns: u64) -> Option<TaskHalt> {
        None
    }
}

/// A Spirit whose turn answers at once; counts the turns it ran.
#[derive(Default)]
pub(crate) struct Turns {
    pub(crate) runs: AtomicUsize,
}

impl TaskRunner for Turns {
    fn run(
        &self,
        _task_id: [u8; 16],
        _text: &str,
        _assertion: Option<&maos_control::Assertion>,
    ) -> Result<String, RunFailure> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        Ok("the answer".into())
    }
}

/// Install a fresh registry on the rig's door over its real Transparency Log. Calling it again
/// models a daemon restart: the earlier registry is shut down and the new one has no memory of
/// any task, only the rows the first left behind.
pub(crate) fn install_log_tasks(rig: &Rig) -> (Arc<DirectedTasks>, Arc<Turns>) {
    let host = Arc::new(LogHost {
        log: TaskLog::new(Arc::clone(&rig.world.transparency_log)),
    });
    let tasks = DirectedTasks::new(host, store_for(rig), TaskLimits::default());
    let turns = Arc::new(Turns::default());
    tasks.register(SPIRIT, turns.clone());
    rig.door.set_directed_tasks(Arc::clone(&tasks));
    (tasks, turns)
}

pub(crate) fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
/// Faults and barriers of a [`GatedHost`].
#[derive(Default)]
pub(crate) struct HostFaults {
    /// Parks the accept-row write while armed (see `Gate`).
    pub(crate) accept: crate::operator_plane_support_24::Gate,
    /// The accept-row write fails (after the barrier).
    pub(crate) fail_accept: std::sync::atomic::AtomicBool,
    /// Reading the idempotency-key rows fails: the journal cannot be read.
    pub(crate) fail_key_read: std::sync::atomic::AtomicBool,
}

/// [`LogHost`] with a barrier and a failure at the accept-row write and a failing key read.
pub(crate) struct GatedHost {
    pub(crate) inner: LogHost,
    pub(crate) faults: Arc<HostFaults>,
}

impl TaskHost for GatedHost {
    fn spirit_state(&self, spirit_id: &str) -> SpiritRunState {
        self.inner.spirit_state(spirit_id)
    }
    fn now_ns(&self) -> u64 {
        self.inner.now_ns()
    }
    fn write_accepted(&self, record: &TaskRecord) -> Result<RowWrite, RowError> {
        self.faults.accept.pass();
        if self.faults.fail_accept.load(Ordering::SeqCst) {
            return Err(RowError::Unavailable("injected accept row failure".into()));
        }
        self.inner.write_accepted(record)
    }
    fn write_terminal(&self, record: &TaskRecord) -> Result<RowWrite, RowError> {
        self.inner.write_terminal(record)
    }
    fn write_store_opened(&self, store_id: &str) -> Result<RowWrite, RowError> {
        self.inner.write_store_opened(store_id)
    }
    fn raise_store_generation(&self, store_id: &str, commit_seq: i64) -> Result<(), RowError> {
        self.inner.raise_store_generation(store_id, commit_seq)
    }
    fn retire_claims(&self, task_id: &str, spirit_id: &str) -> Result<usize, RowError> {
        self.inner.retire_claims(task_id, spirit_id)
    }
    fn write_halt_resolved(
        &self,
        _task_id: &str,
        _spirit_id: &str,
        _resolution: &str,
        _: bool,
    ) -> Result<RowWrite, RowError> {
        Ok(RowWrite::Written)
    }
    fn orphan_row(&self, attempt_id: &str) -> bool {
        self.inner.orphan_row(attempt_id)
    }
    fn halt_since(&self, spirit_id: &str, since_ns: u64) -> Option<TaskHalt> {
        self.inner.halt_since(spirit_id, since_ns)
    }
}

/// [`install_log_tasks`] over a [`GatedHost`]; calling it again models a daemon restart.
pub(crate) fn install_gated_tasks(rig: &Rig) -> (Arc<DirectedTasks>, Arc<Turns>, Arc<HostFaults>) {
    let faults = Arc::new(HostFaults::default());
    let host = Arc::new(GatedHost {
        inner: LogHost {
            log: TaskLog::new(Arc::clone(&rig.world.transparency_log)),
        },
        faults: Arc::clone(&faults),
    });
    let tasks = DirectedTasks::new(host, store_for(rig), TaskLimits::default());
    let turns = Arc::new(Turns::default());
    tasks.register(SPIRIT, turns.clone());
    rig.door.set_directed_tasks(Arc::clone(&tasks));
    (tasks, turns, faults)
}
