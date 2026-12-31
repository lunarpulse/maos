//! Story 43.3 — the boot import of tasks an older binary accepted, over a real Transparency Log:
//! outcome precedence, keys imported by their digest, a repeat that imports nothing twice, a
//! key rotated away that does not replay, and a task an old binary accepted after the cutover.

#![forbid(unsafe_code)]

use std::sync::Arc;

use maos_bin::directed_task::{
    ask_replay_key, DirectedTasks, RowError, RowWrite, TaskLimits, TaskLog, TaskRecord, TaskState,
    TaskStoreState,
};
use maos_bin::directed_task::{SpiritRunState, TaskHalt, TaskHost};
use maos_iac::adapter::mailbox::{reply_correlation, ReplyLabel};
use maos_kernel_core::iac::transparency_log::{FrameKind, TransparencyLogAdapter};
use maos_task_store::{SealKeys, StoreConfig, StoredState, SystemClock, TaskStore};

fn operator() -> maos_domain::ports::OperatorPrincipal {
    maos_domain::ports::OperatorPrincipal::single_bearer(
        maos_domain::ports::BearerAdmission::after_constant_time_match(),
    )
}

fn record(id: &str, accepted_ns: u64) -> TaskRecord {
    TaskRecord {
        task_id: id.to_owned(),
        spirit_id: "probe".to_owned(),
        origin: "door".to_owned(),
        actor: operator().key(),
        state: TaskState::Queued,
        result: None,
        halt: None,
        reason: None,
        accepted_ns,
        ended_ns: None,
        operation_id: None,
        replay_until_ns: None,
    }
}

fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
}

fn keys() -> SealKeys {
    let kms = maos_secrets::LocalMasterKeyKms::from_master_key(&[6u8; 32]).expect("master key");
    SealKeys::new(
        Arc::new(kms),
        Arc::new(maos_kernel_core::security::RingCryptoProvider),
        "test:import",
    )
}

/// The accept row the previous binary (v1.1.0) left for one task: the content this Host writes, under a random
/// frame id and with no claim.
fn old_binary_wrote(log: &TransparencyLogAdapter, id: &str, accepted_ns: u64) {
    let record = record(id, accepted_ns);
    let payload = serde_json::json!({
        "task_id": record.task_id,
        "spirit_id": record.spirit_id,
        "origin": record.origin,
        "actor": record.actor,
        "accepted_ns": record.accepted_ns,
    });
    let _ = log.insert_frame_event_with_correlation(
        FrameKind::TelemetryEvent,
        0,
        None,
        &format!("maos.task/{id}"),
        &format!("task.{id}:accepted"),
        payload.to_string().as_bytes(),
        maos_domain::invariants::i3::FrameOrigin::Kernel,
    );
}

fn reply_row(log: &TransparencyLogAdapter, id: &str, answer: &str) {
    let ulid = ulid::Ulid::from_string(id).expect("a ULID task id");
    let payload = serde_json::json!({ "TaskComplete": { "result": answer } });
    let _ = log.insert_frame_event_with_correlation(
        FrameKind::TaskComplete,
        0,
        None,
        &reply_correlation(ReplyLabel::Task, ulid.to_bytes()),
        "task.reply",
        payload.to_string().as_bytes(),
        maos_domain::invariants::i3::FrameOrigin::Kernel,
    );
}

fn key_row(log: &TransparencyLogAdapter, key: &str, id: &str, operation: &str) {
    let hash = ask_replay_key(&operator().key(), "probe", key);
    let _ = log.insert_frame_event_with_correlation(
        FrameKind::TelemetryEvent,
        0,
        None,
        &hash,
        &format!("task.key.{operation}:accepted"),
        serde_json::json!({ "operation_id": operation, "task_id": id, "spirit_id": "probe" })
            .to_string()
            .as_bytes(),
        maos_domain::invariants::i3::FrameOrigin::Kernel,
    );
}

struct Quiet;

impl TaskHost for Quiet {
    fn spirit_state(&self, _: &str) -> SpiritRunState {
        SpiritRunState::Running
    }
    fn now_ns(&self) -> u64 {
        1
    }
    fn write_accepted(&self, _: &TaskRecord) -> Result<RowWrite, RowError> {
        Ok(RowWrite::Written)
    }
    fn write_terminal(&self, _: &TaskRecord) -> Result<RowWrite, RowError> {
        Ok(RowWrite::Written)
    }
    fn write_store_opened(&self, _: &str) -> Result<RowWrite, RowError> {
        Ok(RowWrite::Written)
    }
    fn raise_store_generation(&self, _: &str, _: i64) -> Result<(), RowError> {
        Ok(())
    }
    fn retire_claims(&self, _: &str, _: &str) -> Result<usize, RowError> {
        Ok(0)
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
    fn orphan_row(&self, _: &str) -> bool {
        false
    }
    fn halt_since(&self, _: &str, _: u64) -> Option<TaskHalt> {
        None
    }
}

#[test]
fn legacy_tasks_and_keys_import_once_and_an_old_writer_after_the_cutover_is_detected() {
    let dir = tempfile::tempdir().expect("temp dir");
    let log = Arc::new(TransparencyLogAdapter::open_in_memory(0x43_03));
    let task_log = TaskLog::new(Arc::clone(&log));
    let store = Arc::new(
        TaskStore::open(
            StoreConfig::new(dir.path().join("tasks")),
            Some(keys()),
            Arc::new(SystemClock),
        )
        .expect("open"),
    );
    let before_cutover = now_ns().saturating_sub(60_000_000_000);
    let (l1, l2, l3) = (
        ulid::Ulid::new().to_string(),
        ulid::Ulid::new().to_string(),
        ulid::Ulid::new().to_string(),
    );
    #[allow(non_snake_case)]
    let (L1, L2, L3) = (l1.as_str(), l2.as_str(), l3.as_str());

    // l1: accepted, answered, with a door key. l2: accepted and never finished. A key whose rows rotated away.
    old_binary_wrote(&log, L1, before_cutover);
    reply_row(&log, L1, "the old answer");
    key_row(&log, "K", L1, "op-old");
    old_binary_wrote(&log, L2, before_cutover);

    let first = maos_bin::task_boot::import_legacy(&store, &task_log).expect("import");
    assert_eq!(first.imported, vec![L1.to_owned(), L2.to_owned()]);
    assert!(first.legacy_writer_detected.is_empty());
    let l1 = store.task(L1).unwrap().expect("l1");
    assert_eq!(l1.state, StoredState::Completed);
    assert_eq!(
        store.result_text(L1).unwrap().as_deref(),
        Some("the old answer")
    );
    let l2 = store.task(L2).unwrap().expect("l2");
    assert_eq!(
        (l2.state, l2.reason.as_deref()),
        (StoredState::Failed, Some("legacy_interrupted"))
    );
    assert!(
        store.log_high_water().unwrap() > 0,
        "the scan position moved"
    );

    // A repeat (a boot after a kill mid-import) imports nothing twice.
    let again = maos_bin::task_boot::import_legacy(&store, &task_log).expect("repeat");
    assert!(again.imported.is_empty() && again.legacy_writer_detected.is_empty());
    assert_eq!(store.ledger().unwrap().len(), 2);

    // The legacy key replays its task with the fingerprint unchecked; a key rotated away does not replay.
    let tasks = DirectedTasks::new(
        Arc::new(Quiet),
        TaskStoreState::Open(Arc::clone(&store)),
        TaskLimits::default(),
    );
    tasks.register("probe", Arc::new(Silent));
    let retry = tasks
        .accept(
            &operator(),
            "probe",
            "any text the retry carries",
            Some("K"),
            None,
        )
        .expect("retry under a legacy key");
    assert!(retry.replayed && retry.fingerprint_unchecked);
    assert_eq!(
        (retry.task_id.as_str(), retry.operation_id.as_str()),
        (L1, "op-old")
    );
    let rotated = tasks
        .accept(
            &operator(),
            "probe",
            "a key the log no longer holds",
            Some("gone"),
            None,
        )
        .expect("a rotated-away key is a new request");
    assert!(!rotated.replayed);

    // An older binary accepts a task after the cutover: the next start finds it from the stored position.
    old_binary_wrote(&log, L3, now_ns() + 1_000_000_000);
    let detected = maos_bin::task_boot::import_legacy(&store, &task_log).expect("forward scan");
    assert_eq!(detected.legacy_writer_detected, vec![L3.to_owned()]);
    assert!(detected.imported.is_empty());
    let l3 = store.task(L3).unwrap().expect("l3");
    assert_eq!(
        (l3.state, l3.reason.as_deref()),
        (StoredState::Failed, Some("legacy_interrupted"))
    );
}

/// A log that cannot be read is never read as "no row": a task whose rows fail to read is not imported as interrupted,
/// the import stops with an error and leaves the scan position where it was, and the next boot imports it properly.
#[test]
fn a_failed_log_read_stops_the_import_and_leaves_the_mark_where_it_was() {
    let dir = tempfile::tempdir().expect("temp dir");
    let log_path = dir.path().join("audit.db");
    let log = Arc::new(TransparencyLogAdapter::open(&log_path, 0x43_04).expect("open the log"));
    let task_log = TaskLog::new(Arc::clone(&log));
    let store = Arc::new(
        TaskStore::open(
            StoreConfig::new(dir.path().join("tasks")),
            Some(keys()),
            Arc::new(SystemClock),
        )
        .expect("open"),
    );
    let id = ulid::Ulid::new().to_string();
    old_binary_wrote(&log, &id, now_ns().saturating_sub(60_000_000_000));
    reply_row(&log, &id, "the old answer");

    // A row of the task's own correlation that does not decode: the scan (telemetry rows) never reads it, the
    // task's read-back does.
    let poison = ulid::Ulid::new().to_bytes().to_vec();
    {
        let conn = rusqlite::Connection::open(&log_path).expect("second connection");
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        conn.execute(
            "INSERT INTO transparency_log (frame_id, timestamp_ns, spirit_pid, boot_nonce, kind, intent,
                                           correlation_id, payload_redacted, origin)
             VALUES (?1, 1, 0, 1, 1, 'poison', ?2, x'7b7d', 'not a number')",
            rusqlite::params![poison, format!("maos.task/{id}")],
        )
        .expect("plant the unreadable row");
    }
    let refused = maos_bin::task_boot::import_legacy(&store, &task_log)
        .expect_err("an unreadable log stops the import");
    assert_eq!(refused.code(), "task_store_unavailable");
    assert!(store.task(&id).unwrap().is_none(), "nothing was imported");
    assert_eq!(store.log_high_water().unwrap(), 0, "the mark did not move");

    // Readable again: the same task now imports with its recorded outcome, not as interrupted.
    {
        let conn = rusqlite::Connection::open(&log_path).expect("second connection");
        conn.execute("DELETE FROM transparency_log WHERE intent = 'poison'", [])
            .expect("remove");
    }
    let imported = maos_bin::task_boot::import_legacy(&store, &task_log).expect("import");
    assert_eq!(imported.imported, vec![id.clone()]);
    let task = store.task(&id).unwrap().expect("imported");
    assert_eq!(task.state, StoredState::Completed);
}

/// A Spirit that never runs a turn here: only the import and the retry matter.
struct Silent;

impl maos_bin::directed_task::TaskRunner for Silent {
    fn run(
        &self,
        _: [u8; 16],
        _: &str,
        _: Option<&maos_control::Assertion>,
    ) -> Result<String, maos_bin::directed_task::RunFailure> {
        Err(maos_bin::directed_task::RunFailure {
            reason: "dispatch_refused",
            detail: "not run in this test".into(),
        })
    }
}
