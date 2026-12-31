//! Story 43.10 — forgetting what an actor's tasks hold.
//!
//! The store's erase protocol ([`maos_task_store::erase`]) run over every task of one actor: the intent, which ends a
//! task still waiting or running so nothing more is delivered or stored for it; the content and key; the
//! idempotency rows and their tombstones; the write-ahead log; the log's record of how far the store has come, so
//! the store put back to before the erasure does not start; and only then the record that it is complete. A step
//! that fails leaves the erasure pending: the next `forget`, sweep or boot finishes it.

// maos-control: task_erasure
use std::path::Path;

use maos_task_store::{StoreError, TaskStore};

use super::{DirectedTasks, TaskLog};

/// What an erasure did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ErasureReport {
    /// Tasks whose erasure is recorded complete.
    pub erased: Vec<String>,
    /// Tasks whose erasure could not be verified complete; it is not reported as done.
    pub pending: Vec<String>,
}

impl DirectedTasks {
    /// Erase the sealed content, key and index rows of every task `actor` submitted. A turn already running cannot
    /// be recalled: its task ends `failed` `erased` now and its late result is refused.
    ///
    /// # Errors
    /// The store cannot take the intent: nothing was erased.
    pub fn erase_actor(&self, actor: &str) -> Result<ErasureReport, StoreError> {
        let store = self.store()?;
        let intent = store.begin_erasure(actor)?;
        if intent.tasks.is_empty() {
            // Tasks a retention sweep already removed may still have pages in the log.
            store.truncate_wal()?;
            return Ok(ErasureReport::default());
        }
        #[cfg(feature = "crash-points")]
        crate::crash_points::kill_point(crate::crash_points::ERASE_AFTER_INTENT);
        {
            let mut inner = self.lock();
            for task_id in &intent.ended_live {
                inner.assertions.remove(task_id);
            }
        }
        self.wake.notify_all();
        Ok(self.finish_erasures(store, &intent.tasks))
    }

    /// Finish every erasure whose intent is committed: before intake opens, and again on the idle sweep.
    pub(super) fn finish_pending_erasures(&self, store: &TaskStore) -> ErasureReport {
        match store.pending_erasures() {
            Ok(tasks) if !tasks.is_empty() => self.finish_erasures(store, &tasks),
            Ok(_) => ErasureReport::default(),
            Err(error) => {
                eprintln!("maos: the pending erasures could not be read ({error})");
                ErasureReport::default()
            }
        }
    }

    fn finish_erasures(&self, store: &TaskStore, tasks: &[String]) -> ErasureReport {
        let report = run_erasure(store, tasks, &|| self.record_generation(store));
        for task_id in &report.erased {
            // A task the intent ended gets its terminal row and wakes whoever waits on it.
            self.publish(task_id);
        }
        report
    }
}

/// Run the steps after the intent over `tasks`. Every step is idempotent, so this is also how an interrupted erasure
/// is finished.
fn run_erasure(
    store: &TaskStore,
    tasks: &[String],
    record_generation: &dyn Fn() -> Result<(), StoreError>,
) -> ErasureReport {
    let mut report = ErasureReport::default();
    let mut taken: Vec<&String> = tasks.iter().collect();
    let step = |taken: &mut Vec<&String>,
                report: &mut ErasureReport,
                what: &str,
                run: &dyn Fn(&str) -> Result<(), StoreError>| {
        taken.retain(|task_id| match run(task_id) {
            Ok(()) => true,
            Err(error) => {
                eprintln!("maos: the {what} of task {task_id} was not erased ({error})");
                report.pending.push((*task_id).clone());
                false
            }
        });
    };
    step(&mut taken, &mut report, "content", &|id| {
        store.erase_content(id)
    });
    #[cfg(feature = "crash-points")]
    crate::crash_points::kill_point(crate::crash_points::ERASE_AFTER_CONTENT_DELETE);
    step(&mut taken, &mut report, "mapping", &|id| {
        store.erase_mapping(id)
    });
    #[cfg(feature = "crash-points")]
    {
        crate::crash_points::kill_point(
            crate::crash_points::ERASE_AFTER_MAPPING_DELETE_AND_TOMBSTONE,
        );
        crate::crash_points::kill_point(crate::crash_points::ERASE_BEFORE_WAL_TRUNCATE);
    }
    if let Err(error) = store.truncate_wal().and_then(|()| record_generation()) {
        eprintln!("maos: an erasure is not complete ({error})");
        report.pending.extend(taken.into_iter().cloned());
        return report;
    }
    for task_id in taken {
        match store.complete_erasure(task_id) {
            Ok(true) => report.erased.push(task_id.clone()),
            Ok(false) => report.pending.push(task_id.clone()),
            Err(error) => {
                eprintln!("maos: the erasure of task {task_id} was not recorded ({error})");
                report.pending.push(task_id.clone());
            }
        }
    }
    #[cfg(feature = "crash-points")]
    if !report.erased.is_empty() {
        crate::crash_points::kill_point(crate::crash_points::ERASE_AFTER_COMPLETE);
    }
    report
}

/// The offline `forget`: erase what `actor`'s tasks hold in the store under `home`, with no Host running. No key
/// is needed to delete. A home that never had a store has nothing to erase; one whose store is missing is refused. The terminal row of a task this ends is written by
/// the next boot. `log` is this home's Transparency Log.
///
/// # Errors
/// The store cannot be opened (another root holds it, or it is unreadable) or cannot take the intent.
pub fn erase_offline(home: &Path, actor: &str, log: &TaskLog) -> Result<ErasureReport, StoreError> {
    let dir = home.join(maos_task_store::STORE_DIR);
    if !TaskStore::exists(&dir) {
        return match log.lost_store(&dir)? {
            Some(why) => Err(StoreError::OutOfStep(why)),
            None => Ok(ErasureReport::default()),
        };
    }
    // Deleting never needs the Host's size limit, and a smaller default must not refuse the tombstones.
    let mut config = maos_task_store::StoreConfig::new(dir);
    config.max_store_bytes = 1 << 40;
    let store = TaskStore::open(
        config,
        None,
        std::sync::Arc::new(maos_task_store::SystemClock),
    )?;
    // Asked before anything is written: the erasure is a commit, and an older store would catch up with the log by it.
    if let Some(why) = log.out_of_step(&store)? {
        return Err(StoreError::OutOfStep(why));
    }
    let intent = store.begin_erasure(actor)?;
    Ok(run_erasure(&store, &intent.tasks, &|| {
        log.raise_store_generation(store.store_id(), store.commit_seq()?)
            .map_err(|error| StoreError::Unavailable(error.to_string()))
    }))
}
