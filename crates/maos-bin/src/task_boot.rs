#![forbid(unsafe_code)]

//! Story 43.3 — the one point in boot that opens the task store, before any door, installed
//! manifest or native runner is considered, so every site that registers a runner only registers.
//!
//! In order: pick the key custody; open the store (WAL, `synchronous=FULL`, mode 0600, lifetime
//! lock); import what an older binary left in the log (legacy tasks and their keys, once, then
//! every boot from the stored position, which also finds a task an old binary accepted after the
//! cutover); report. The interim boot rule (requeue accepted, fail running) runs afterwards, in
//! [`crate::directed_task::DirectedTasks::recover_interim`], because it needs the registry.
//!
//! A store that cannot open is not a crash: the Host boots with [`TaskStoreState::Refused`] and every ask
//! answers the typed code (`task_store_fenced`, `task_store_unavailable`) and queues nothing.
//!
//! **Key custody** (contract `sealing.key_custody`): a configured enterprise KMS is used whenever one is
//! configured, healthy or not (a store sealed under one custody cannot be opened under another; an unhealthy
//! KMS refuses accept, it never falls back to a local key). With none configured, the master key is the local
//! file `<MAOS home>/secrets/task-store-master.key`, created at first use and never regenerated for an existing
//! store. The store itself lives in `<MAOS home>/tasks`.

use std::path::Path;
use std::sync::Arc;

use maos_domain::ports::{CryptoProvider, KeyManagementPort};
use maos_task_store::{
    local_custody, Imported, LegacyTask, SealKeys, StoreError, StoredState, SystemClock, TaskStore,
};

use crate::directed_task::{closed_reason, TaskLog, TaskState, TaskStoreState};
use crate::host_tasks::TasksSettings;

/// Directory of the store under the MAOS home.
pub const STORE_DIR: &str = "tasks";
/// Directory of the local master key under the MAOS home (beside the encrypted-file secret store's `secrets`).
pub const KEY_DIR: &str = "secrets";

/// What the legacy import did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Tasks imported from before the cutover.
    pub imported: Vec<String>,
    /// Tasks an older binary accepted after the cutover: imported by their surviving outcome (else
    /// `failed` `legacy_interrupted`) and reported as `legacy_writer_detected`.
    pub legacy_writer_detected: Vec<String>,
}

/// The enterprise KMS port and its kind line (`ConfiguredKms::port` and `ConfiguredKms::kind`).
pub struct ConfiguredPort {
    pub port: Arc<dyn KeyManagementPort>,
    pub kind: &'static str,
}

/// What boot hands the registry.
pub struct TaskStoreBoot {
    pub state: TaskStoreState,
    pub import: ImportReport,
    /// Which custody sealed the store: `kms:<kind>`, `local:<digest prefix>` or `none`.
    pub custody: String,
}

/// A build with the crash points records the ordering trace (`maos.task-trace.v1`) beside the store, for
/// `cargo xtask check-trace`; a shipped build records none.
#[cfg(feature = "crash-points")]
fn traced(store: TaskStore, dir: &Path) -> TaskStore {
    match maos_task_store::trace::JsonLinesTrace::append(&dir.join("task-trace.jsonl")) {
        Ok(sink) => store.with_trace(Arc::new(sink)),
        Err(error) => {
            eprintln!("maos: the ordering trace cannot be written: {error}");
            store
        }
    }
}

#[cfg(not(feature = "crash-points"))]
fn traced(store: TaskStore, _dir: &Path) -> TaskStore {
    store
}

/// Open the store of `home` and import the legacy tasks the log holds.
///
/// `home` is the resolved MAOS home (`None` when neither `MAOS_HOME` nor `HOME` is set: no store can be placed).
pub fn open_and_import(
    home: Option<&Path>,
    settings: &TasksSettings,
    kms: Option<ConfiguredPort>,
    crypto: Arc<dyn CryptoProvider>,
    log: Option<&TaskLog>,
) -> TaskStoreBoot {
    let refused = |error: StoreError, custody: String| {
        eprintln!(
            "maos: the task store is not available ({}): {error}; every ask is refused until it is",
            error.code()
        );
        TaskStoreBoot {
            state: TaskStoreState::Refused(error),
            import: ImportReport::default(),
            custody,
        }
    };
    let Some(home) = home else {
        return refused(
            StoreError::Unavailable(
                "neither MAOS_HOME nor HOME is set, so the task store has no place".to_owned(),
            ),
            "none".to_owned(),
        );
    };
    let store_dir = home.join(STORE_DIR);
    let (keys, custody) = match kms {
        Some(ConfiguredPort { port, kind }) => {
            let id = format!("kms:{kind}");
            (Some(SealKeys::new(port, crypto, id.clone())), id)
        }
        None => match local_custody(&home.join(KEY_DIR), !TaskStore::exists(&store_dir)) {
            Ok(local) => {
                let id = local.key_id.clone();
                (
                    Some(SealKeys::new(Arc::new(local.kms), crypto, id.clone())),
                    id,
                )
            }
            Err(error) => {
                // The store opens without keys so its plain columns stay readable; accept refuses.
                eprintln!(
                    "maos: the task store has no usable key ({}): {error}",
                    error.code()
                );
                (None, "none".to_owned())
            }
        },
    };
    let store = match TaskStore::open(
        settings.store_config(&store_dir),
        keys,
        Arc::new(SystemClock),
    ) {
        Ok(store) => Arc::new(traced(store, &store_dir)),
        Err(error) => return refused(error, custody),
    };
    let import = match log.map(|log| import_legacy(&store, log)) {
        None => Ok(ImportReport::default()),
        Some(result) => result,
    };
    match import {
        Ok(import) => {
            for id in &import.legacy_writer_detected {
                eprintln!("maos: legacy_writer_detected: task {id} was accepted by an older binary after the cutover");
            }
            TaskStoreBoot {
                state: TaskStoreState::Open(store),
                import,
                custody,
            }
        }
        Err(error) => refused(error, custody),
    }
}

/// Import every `task.<id>:accepted` row after the stored log position whose task the store does not hold,
/// then move the position. One transaction per task keyed by task id, so a kill between two imports leaves
/// the first imported and a repeat writes nothing twice; the position moves only after the last.
///
/// # Errors
/// The log cannot be read (the import must not guess), or the store refuses.
pub fn import_legacy(store: &TaskStore, log: &TaskLog) -> Result<ImportReport, StoreError> {
    let cutover = store.cutover_ns()?;
    let scan = log.legacy_scan(store.log_high_water()?).map_err(|why| {
        StoreError::Unavailable(format!(
            "the log could not be read for the legacy import: {why}"
        ))
    })?;
    let mut report = ImportReport::default();
    for task_id in &scan.accepted {
        if store.task(task_id)?.is_some() {
            continue;
        }
        let Some(record) = log.read_back(task_id) else {
            continue;
        };
        let (state, reason) = match record.state {
            TaskState::Completed => (StoredState::Completed, None),
            TaskState::Halted => (StoredState::Halted, None),
            // A reason outside the store's closed set (an older binary wrote free text) is imported as
            // `legacy_interrupted`: the old text is not kept.
            TaskState::Failed => (
                StoredState::Failed,
                Some(
                    record
                        .reason
                        .as_deref()
                        .map_or("legacy_interrupted", |reason| {
                            closed_reason(reason, "legacy_interrupted")
                        })
                        .to_owned(),
                ),
            ),
            TaskState::Orphaned => (StoredState::Orphaned, Some("session_ended".to_owned())),
            // Accepted, never finished, never re-run: the old binary read this `interrupted`.
            TaskState::Queued | TaskState::Running | TaskState::Interrupted => {
                (StoredState::Failed, Some("legacy_interrupted".to_owned()))
            }
        };
        let digests = scan.keys.get(task_id).cloned().unwrap_or_default();
        let digest_slices: Vec<&[u8]> = digests.iter().map(Vec::as_slice).collect();
        let accepted_ns = i64::try_from(record.accepted_ns).unwrap_or(i64::MAX);
        let task = LegacyTask {
            task_id,
            spirit_id: &record.spirit_id,
            origin: &record.origin,
            actor: &record.actor,
            state,
            reason: reason.as_deref(),
            halt: record
                .halt
                .as_ref()
                .map(|halt| (halt.halt_id.as_str(), halt.state.as_str())),
            accepted_ns,
            ended_ns: record.ended_ns.and_then(|ns| i64::try_from(ns).ok()),
            result: record.result.as_deref(),
            operation_id: scan.operations.get(task_id).map(String::as_str),
            class_id: "legacy.import",
            legacy_keys: &digest_slices,
        };
        if store.import_legacy(&task)? == Imported::New {
            if accepted_ns >= cutover {
                report.legacy_writer_detected.push(task_id.clone());
            } else {
                report.imported.push(task_id.clone());
            }
            #[cfg(feature = "crash-points")]
            if report.imported.len() + report.legacy_writer_detected.len() == 1 {
                crate::crash_points::kill_point(crate::crash_points::MIGRATE_MID_IMPORT);
            }
        }
    }
    store.set_log_high_water(scan.high_water)?;
    Ok(report)
}
