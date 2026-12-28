//! Regression tests for the independent review of story 43.2: one per finding, each red against the defect it names.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use maos_domain::ports::{KeyManagementPort, KmsError};

use super::kit::{
    count, door_key, keys_over, request, BeginLogged, Fixture, SwitchKms, TestCrypto,
};
use crate::crash::{arm_fault_on_this_thread, COMMIT_SYNC_FAULT};
use crate::model::{is_failure_reason, FAILURE_REASONS};
use crate::trace::{JsonLinesTrace, TraceSink};
use crate::{
    clear_fence, read_fence_reason, AcceptRequest, Proposal, SealKeys, StoreConfig, StoreError,
    StoredState, TaskStore,
};

/// Finding 1: A caller that waited for the store's lock must see a fence the holder of the lock raised.
#[test]
fn a_fence_raised_while_a_caller_waits_for_the_lock_refuses_that_caller() {
    let fixture = Fixture::new();
    let store = Arc::new(fixture.open());
    let held = store.lock();
    // Two callers wait for the lock at the same moment, so each must have passed any check made before it.
    let accepting = {
        let store = Arc::clone(&store);
        std::thread::spawn(move || store.accept(&request("late", None)).map(|_| ()))
    };
    let starting = {
        let store = Arc::clone(&store);
        std::thread::spawn(move || store.begin_logged("01WAITING").map(|_| ()))
    };
    // The waiters reach the lock and park there; only then does the holder raise the fence.
    std::thread::sleep(Duration::from_millis(300));
    let _ = store
        .fence
        .raise("planted by the test", store.clock.as_ref());
    drop(held);
    let accepted = accepting.join().expect("the accepting waiter");
    let started = starting.join().expect("the starting waiter");
    assert!(
        matches!(accepted, Err(StoreError::Fenced { .. })),
        "{accepted:?}"
    );
    assert!(
        matches!(started, Err(StoreError::Fenced { .. })),
        "{started:?}"
    );
    assert_eq!(
        count(&store, "task"),
        0,
        "nothing was accepted after the doubt"
    );
}

/// Finding 2: A directory that holds no store is never given an empty one by a keyless open, so no store exists that can
/// never be sealed into.
#[test]
fn a_keyless_open_creates_no_store_and_a_later_open_with_keys_works() {
    let fixture = Fixture::new();
    let refused = fixture.try_open(fixture.config(), None);
    assert!(
        matches!(refused, Err(StoreError::SealUnavailable(_))),
        "{:?}",
        refused.err()
    );
    assert!(!TaskStore::exists(&fixture.dir()));
    let store = fixture.open();
    store
        .accept(&request("sealed", Some(door_key("K"))))
        .expect("a store opened with keys after a refused keyless open accepts");
}

/// Finding 3: The cap measures what rows occupy, not the high-water mark of the file: pages that retention freed are reused.
#[test]
fn pages_freed_by_retention_let_accept_resume() {
    let fixture = Fixture::new();
    let config = StoreConfig {
        max_store_bytes: 256 * 1024,
        ..fixture.config()
    };
    let store = fixture
        .try_open(config, Some(keys_over(&fixture.kms)))
        .expect("open");
    let filler = "x".repeat(2_000);
    let mut ids = Vec::new();
    while let Ok(done) = store.accept(&request(&format!("{filler}{}", ids.len()), None)) {
        ids.push(done.task_id);
        assert!(ids.len() < 1_000, "the cap never bit");
    }
    let pages: i64 = store
        .lock()
        .query_row("PRAGMA page_count", [], |r| r.get(0))
        .expect("pages");
    // Retention removes the rows of old tasks: their pages go to the freelist, and the file keeps its size.
    for id in ids.iter().take(20) {
        let conn = store.lock();
        for table in ["task_key", "ledger", "task"] {
            conn.execute(&format!("DELETE FROM {table} WHERE task_id = ?1"), [id])
                .expect("delete");
        }
    }
    store
        .accept(&request("fits in the freed pages", None))
        .expect("accept resumes once retention freed whole pages");
    let after: i64 = store
        .lock()
        .query_row("PRAGMA page_count", [], |r| r.get(0))
        .expect("pages");
    assert_eq!(
        after, pages,
        "the file did not grow: the freed pages were reused"
    );
}

/// Finding 4: Accept refuses at the cap, but a task already accepted can still end and keep its answer: terminal commits
/// have a reserve above the cap, and the file never grows past cap plus reserve.
#[test]
fn a_terminal_commit_fits_above_the_accept_cap() {
    let fixture = Fixture::new();
    let config = StoreConfig {
        max_store_bytes: 256 * 1024,
        reserve_bytes: 512 * 1024,
        ..fixture.config()
    };
    let store = fixture
        .try_open(config, Some(keys_over(&fixture.kms)))
        .expect("open");
    let filler = "x".repeat(2_000);
    let mut last = String::new();
    while let Ok(done) = store.accept(&request(&format!("{filler}{last}"), None)) {
        last = done.task_id;
    }
    assert!(store.begin_logged(&last).expect("begin").is_some());
    let answer = "a".repeat(60 * 1024);
    let ended = store
        .terminalize(
            &last,
            &store.attempt_of(&last),
            &Proposal {
                state: StoredState::Completed,
                reason: None,
                halt: None,
                result: Some(answer.clone()),
            },
        )
        .expect("the terminal commit fits in the reserve");
    assert!(matches!(ended, crate::Ended::Won(_)), "{ended:?}");
    assert_eq!(
        store.result_text(&last).expect("read").as_deref(),
        Some(answer.as_str())
    );
    let (pages, size): (i64, i64) = {
        let conn = store.lock();
        (
            conn.query_row("PRAGMA page_count", [], |r| r.get(0))
                .expect("pages"),
            conn.query_row("PRAGMA page_size", [], |r| r.get(0))
                .expect("size"),
        )
    };
    assert!(
        pages * size <= (256 + 512) * 1024,
        "the file stays inside cap plus reserve"
    );
}

/// Finding 5: A commit that fails because the disk is full is `task_store_full` and fences nothing; any other failed commit
/// fences.
#[test]
fn a_commit_that_fails_for_a_full_disk_is_full_and_does_not_fence() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let full =
        rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_FULL), None);
    let refused =
        crate::accept::commit_failure(&store.fence, store.clock.as_ref(), &full, "a commit");
    assert_eq!(refused, StoreError::Full);
    assert_eq!(refused.code(), "task_store_full");
    assert!(store.task("01").is_ok(), "no fence was raised");
    assert!(read_fence_reason(&fixture.dir()).expect("read").is_none());

    let io = rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_IOERR),
        None,
    );
    let fenced = crate::accept::commit_failure(&store.fence, store.clock.as_ref(), &io, "a commit");
    assert!(matches!(fenced, StoreError::Fenced { .. }), "{fenced:?}");
    assert!(read_fence_reason(&fixture.dir()).expect("read").is_some());
}

/// Finding 6: A committed accept is never answered `fenced` because a file could not be opened afterwards: the durability
/// check opens nothing by path.
#[test]
fn the_durability_check_opens_no_file_by_path() {
    use std::os::unix::fs::PermissionsExt as _;
    let fixture = Fixture::new();
    let store = fixture.open();
    store.accept(&request("first", None)).expect("first");
    let wal = fixture.dir().join("task-store.sqlite3-wal");
    std::fs::set_permissions(&wal, std::fs::Permissions::from_mode(0o000)).expect("chmod");
    let second = store.accept(&request("second", None));
    std::fs::set_permissions(&wal, std::fs::Permissions::from_mode(0o600)).expect("restore");
    second.expect("an unreadable WAL path does not turn a committed accept into a fence");
}

/// A key port that reports whether the store's writer was free during each wrap and unwrap.
struct ProbeKms {
    inner: Arc<SwitchKms>,
    store: Mutex<Option<Arc<TaskStore>>>,
    held_during_call: AtomicBool,
    calls: std::sync::atomic::AtomicUsize,
}

impl ProbeKms {
    fn probe(&self) {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(store) = self.store.lock().expect("probe").as_ref() {
            if store.conn.try_lock().is_err() {
                self.held_during_call.store(true, Ordering::SeqCst);
            }
        }
    }
}

impl KeyManagementPort for ProbeKms {
    fn wrap_data_key(&self, data_key: &[u8]) -> Result<Vec<u8>, KmsError> {
        self.probe();
        self.inner.wrap_data_key(data_key)
    }
    fn unwrap_data_key(&self, wrapped: &[u8]) -> Result<Vec<u8>, KmsError> {
        self.probe();
        self.inner.unwrap_data_key(wrapped)
    }
    fn is_healthy(&self) -> bool {
        self.inner.is_healthy()
    }
}

/// Finding 7: The key port (a network call with a real KMS) is never called while the store's writer is held, on accept,
/// on a terminal commit or on an import.
#[test]
fn no_key_port_call_runs_while_the_writer_is_held() {
    let fixture = Fixture::new();
    let kms = Arc::new(ProbeKms {
        inner: SwitchKms::new(&super::kit::MASTER_KEY),
        store: Mutex::new(None),
        held_during_call: AtomicBool::new(false),
        calls: std::sync::atomic::AtomicUsize::new(0),
    });
    let keys = SealKeys::new(
        Arc::clone(&kms) as Arc<dyn KeyManagementPort>,
        Arc::new(TestCrypto),
        "test:key",
    );
    let store = Arc::new(
        fixture
            .try_open(fixture.config(), Some(keys))
            .expect("open"),
    );
    *kms.store.lock().expect("probe") = Some(Arc::clone(&store));
    let before = kms.calls.load(Ordering::SeqCst);

    let accepted = store
        .accept(&request("text", Some(door_key("K"))))
        .expect("accept");
    assert!(store
        .begin_logged(&accepted.task_id)
        .expect("begin")
        .is_some());
    store
        .terminalize(
            &accepted.task_id,
            &store.attempt_of(&accepted.task_id),
            &Proposal {
                state: StoredState::Completed,
                reason: None,
                halt: None,
                result: Some("answer".to_owned()),
            },
        )
        .expect("terminalize");
    store
        .import_legacy(&crate::LegacyTask {
            task_id: "01LEGACYIMPORT0000000000000",
            spirit_id: "worker",
            origin: "door",
            actor: "op:alice",
            state: StoredState::Completed,
            reason: None,
            halt: None,
            accepted_ns: 1,
            ended_ns: Some(2),
            result: Some("old answer"),
            operation_id: None,
            class_id: "installed.worker",
            legacy_keys: &[],
        })
        .expect("import");
    assert!(
        kms.calls.load(Ordering::SeqCst) >= before + 3,
        "the probe saw the calls"
    );
    assert!(
        !kms.held_during_call.load(Ordering::SeqCst),
        "a key port call ran under the writer"
    );
    // Break the cycle the probe made so the store can drop.
    *kms.store.lock().expect("probe") = None;
}

/// Finding 8: The unkeyed SHA-256 of a new door key is never stored; only an import binds one.
#[test]
fn a_new_request_stores_no_legacy_digest() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let mut key = door_key("K");
    let legacy = [5u8; 32];
    key.legacy_digest = Some(&legacy[..]);
    store.accept(&request("text", Some(key))).expect("accept");
    let stored: Option<Vec<u8>> = store
        .lock()
        .query_row("SELECT legacy_digest FROM idem", [], |row| row.get(0))
        .expect("row");
    assert_eq!(stored, None);
}

/// Finding 9: The fence file exists from the creation of the store and raising it creates nothing: it is an overwrite in
/// place, so it needs no new directory entry.
#[test]
fn the_fence_file_exists_from_creation_and_raising_it_adds_no_entry() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let entries = |dir: &std::path::Path| {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .expect("dir")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        names.sort();
        names
    };
    assert!(fixture.dir().join("task-store.fence").exists());
    assert!(read_fence_reason(&fixture.dir()).expect("read").is_none());
    let before = entries(&fixture.dir());
    let _ = store.fence.raise("planted", store.clock.as_ref());
    assert_eq!(entries(&fixture.dir()), before);
    assert_eq!(
        read_fence_reason(&fixture.dir()).expect("read").as_deref(),
        Some("planted")
    );
    assert!(clear_fence(&fixture.dir()).expect("clear"));
    assert!(read_fence_reason(&fixture.dir()).expect("read").is_none());
}

/// Finding 11: A store opened under another custody is refused with both custodies named.
#[test]
fn a_store_opened_under_another_custody_names_both() {
    let fixture = Fixture::new();
    drop(fixture.open());
    let other = SealKeys::new(
        Arc::clone(&fixture.kms) as Arc<dyn KeyManagementPort>,
        Arc::new(TestCrypto),
        "kms:other",
    );
    let refused = fixture.try_open(fixture.config(), Some(other));
    let Err(StoreError::SealUnavailable(why)) = refused else {
        panic!("{:?}", refused.err());
    };
    assert!(
        why.contains("test:key") && why.contains("kms:other"),
        "{why}"
    );
}

/// Finding 12a: A marker that names another store raises a fence file the operator can clear.
#[test]
fn a_marker_mismatch_leaves_a_fence_the_operator_can_clear() {
    let fixture = Fixture::new();
    drop(fixture.open());
    std::fs::write(
        fixture.dir().join("task-store.marker"),
        "maos.task-store.marker.v1\nstore_id=01OTHERSTORE\n",
    )
    .expect("marker of another store");
    let refused = fixture.try_open(fixture.config(), Some(keys_over(&fixture.kms)));
    assert!(
        matches!(refused, Err(StoreError::Fenced { .. })),
        "{:?}",
        refused.err()
    );
    assert!(read_fence_reason(&fixture.dir()).expect("read").is_some());
    assert!(clear_fence(&fixture.dir()).expect("clear"));
}

/// Finding 12b: `reason` is a closed set: anything else is refused and the task is left as it was.
#[test]
fn a_failure_reason_outside_the_closed_set_is_refused() {
    let fixture = Fixture::new();
    let store = fixture.open();
    let accepted = store.accept(&request("text", None)).expect("accept");
    let refused = store.fail_unstarted(&accepted.task_id, "free text that is not a code");
    assert!(
        matches!(refused, Err(StoreError::Unavailable(_))),
        "{refused:?}"
    );
    assert_eq!(
        store
            .task(&accepted.task_id)
            .expect("read")
            .expect("task")
            .state,
        StoredState::Accepted
    );
    for reason in FAILURE_REASONS {
        assert!(is_failure_reason(reason));
    }
    assert!(is_failure_reason("deadline_exceeded"));
    assert!(!is_failure_reason("free text from an older binary"));
    assert!(matches!(
        store.fail_unstarted(&accepted.task_id, "spirit_unloaded"),
        Ok(crate::Ended::Won(_))
    ));
}

/// Finding 12c: Task text and key bytes never reach a `Debug` rendering.
#[test]
fn debug_output_carries_no_task_text_and_no_key_bytes() {
    let secret = "a sentinel the log must never see";
    let rendered = format!("{:?}", request(secret, None));
    assert!(!rendered.contains(secret), "{rendered}");
    let proposal = Proposal {
        state: StoredState::Completed,
        reason: None,
        halt: None,
        result: Some(secret.to_owned()),
    };
    assert!(!format!("{proposal:?}").contains(secret));
    let kms = maos_secrets::LocalMasterKeyKms::from_master_key(&[0xAB; 32]).expect("key");
    let rendered = format!("{kms:?}");
    assert!(
        !rendered.contains("171") && !rendered.contains("ab"),
        "{rendered}"
    );
    let _ = AcceptRequest {
        text: "",
        ..request("", None)
    };
}

/// A sink that keeps the events in order.
#[derive(Default)]
struct Events(Mutex<Vec<String>>);

impl TraceSink for Events {
    fn event(&self, event: &'static str, task: Option<&str>, _attempt: Option<&str>) {
        self.0
            .lock()
            .expect("events")
            .push(format!("{event}:{}", task.unwrap_or("")));
    }
}

/// Trace: `store_commit` follows an accepted task and nothing else; an identical retry emits `replay` of the original
/// task; a conflict, a refusal and a fence emit none; `fail_unstarted` follows the commit that ended a task before it
/// started.
#[test]
fn the_store_emits_store_commit_replay_and_fail_unstarted_and_a_fence_emits_nothing() {
    let fixture = Fixture::new();
    let events = Arc::new(Events::default());
    let store = fixture
        .open()
        .with_trace(Arc::clone(&events) as Arc<dyn TraceSink>);
    let first = store
        .accept(&request("text", Some(door_key("K"))))
        .expect("accept");
    assert!(
        store
            .accept(&request("text", Some(door_key("K"))))
            .expect("replay")
            .replayed
    );
    assert!(store
        .accept(&request("other", Some(door_key("K"))))
        .is_err());
    store
        .fail_unstarted(&first.task_id, "spirit_unloaded")
        .expect("end");
    let fault = arm_fault_on_this_thread(COMMIT_SYNC_FAULT);
    assert!(matches!(
        store.accept(&request("fenced", None)),
        Err(StoreError::Fenced { .. })
    ));
    drop(fault);
    assert_eq!(
        *events.0.lock().expect("events"),
        vec![
            format!("store_commit:{}", first.task_id),
            format!("replay:{}", first.task_id),
            format!("fail_unstarted:{}", first.task_id)
        ]
    );
}

/// An imported task is committed to the store like an accepted one: its `store_commit` is in the trace before a retry
/// replays it, and a repeat of the import adds none.
#[test]
fn an_imported_task_is_traced_as_committed_once() {
    let fixture = Fixture::new();
    let events = Arc::new(Events::default());
    let store = fixture
        .open()
        .with_trace(Arc::clone(&events) as Arc<dyn TraceSink>);
    let task = crate::LegacyTask {
        task_id: "01LEGACYTRACED",
        spirit_id: "worker",
        origin: "door",
        actor: "op:alice",
        state: crate::StoredState::Failed,
        reason: Some("legacy_interrupted"),
        halt: None,
        accepted_ns: 10,
        ended_ns: Some(20),
        result: None,
        operation_id: None,
        class_id: "installed.worker",
        legacy_keys: &[],
    };
    assert_eq!(
        store.import_legacy(&task).expect("first"),
        crate::Imported::New
    );
    assert_eq!(
        store.import_legacy(&task).expect("repeat"),
        crate::Imported::Present
    );
    assert_eq!(
        *events.0.lock().expect("events"),
        vec!["store_commit:01LEGACYTRACED".to_owned()]
    );
}

/// The read-only retry answer emits `replay` of the original task; a miss and an unkeyed request emit nothing.
#[test]
fn a_replay_read_emits_replay_and_a_miss_emits_nothing() {
    let fixture = Fixture::new();
    let events = Arc::new(Events::default());
    let store = fixture
        .open()
        .with_trace(Arc::clone(&events) as Arc<dyn TraceSink>);
    let first = store
        .accept(&request("text", Some(door_key("K"))))
        .expect("accept");
    let found = store
        .replay_of(&request("text", Some(door_key("K"))))
        .expect("replay_of")
        .expect("the key names the task");
    assert!(found.replayed && found.task_id == first.task_id);
    assert!(store
        .replay_of(&request("text", Some(door_key("unused"))))
        .expect("miss")
        .is_none());
    assert!(store
        .replay_of(&request("text", None))
        .expect("unkeyed")
        .is_none());
    assert!(store
        .replay_of(&request("other text", Some(door_key("K"))))
        .is_err());
    assert_eq!(
        *events.0.lock().expect("events"),
        vec![
            format!("store_commit:{}", first.task_id),
            format!("replay:{}", first.task_id)
        ]
    );
}

/// The run the CI gate checks: an accept, an identical retry and the end of a second task, written through the file sink.
/// With `TASK_STORE_TRACE_OUT` set the file is left at that path for `cargo xtask check-trace`.
#[test]
fn a_store_run_writes_the_trace_the_gate_checks() {
    let dir = tempfile::tempdir().expect("dir");
    let path = std::env::var_os("TASK_STORE_TRACE_OUT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| dir.path().join("store-run.jsonl"));
    let _ = std::fs::remove_file(&path);
    let fixture = Fixture::new();
    let sink = Arc::new(JsonLinesTrace::append(&path).expect("sink"));
    let store = fixture.open().with_trace(sink);
    store.trace_event("client_request", None);
    let first = store
        .accept(&request("text", Some(door_key("K"))))
        .expect("accept");
    store.trace_event("client_request", None);
    let again = store
        .accept(&request("text", Some(door_key("K"))))
        .expect("replay");
    assert!(again.replayed && again.task_id == first.task_id);
    store.trace_event("client_request", None);
    let second = store.accept(&request("second", None)).expect("second");
    store
        .fail_unstarted(&second.task_id, "spirit_unloaded")
        .expect("end");
    // The sink writes `"event":"<name>"` and `"task":"<id>"` as plain strings: no JSON parser is needed.
    let field = |line: &str, name: &str| {
        let marker = format!("\"{name}\":\"");
        let start = line.find(&marker)? + marker.len();
        Some(line[start..start + line[start..].find('"')?].to_owned())
    };
    let events: Vec<(String, Option<String>)> = std::fs::read_to_string(&path)
        .expect("read")
        .lines()
        .map(|line| {
            assert_eq!(field(line, "schema").as_deref(), Some("maos.task-trace.v1"));
            (field(line, "event").expect("event"), field(line, "task"))
        })
        .collect();
    let named = |event: &str, task: &str| (event.to_owned(), Some(task.to_owned()));
    assert_eq!(
        events,
        vec![
            ("client_request".to_owned(), None),
            named("store_commit", &first.task_id),
            ("client_request".to_owned(), None),
            named("replay", &first.task_id),
            ("client_request".to_owned(), None),
            named("store_commit", &second.task_id),
            named("fail_unstarted", &second.task_id),
        ]
    );
}

/// The file sink writes `maos.task-trace.v1` lines and `seq` continues after the lines a file already holds.
#[test]
fn the_file_sink_writes_trace_lines_and_continues_the_sequence() {
    let dir = tempfile::tempdir().expect("dir");
    let path = std::env::var_os("TASK_STORE_TRACE_SAMPLE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| dir.path().join("trace.jsonl"));
    let _ = std::fs::remove_file(&path);
    let fixture = Fixture::new();
    for _ in 0..2 {
        let sink = Arc::new(JsonLinesTrace::append(&path).expect("sink"));
        sink.event("client_request", None, None);
        let store = fixture.open().with_trace(sink);
        store.accept(&request("text", None)).expect("accept");
        drop(store);
    }
    let lines: Vec<String> = std::fs::read_to_string(&path)
        .expect("read")
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(lines.len(), 4);
    assert!(
        lines[0].starts_with(
            "{\"schema\":\"maos.task-trace.v1\",\"seq\":1,\"event\":\"client_request\"}"
        ),
        "{}",
        lines[0]
    );
    assert!(
        lines[1].contains("\"seq\":2")
            && lines[1].contains("\"event\":\"store_commit\"")
            && lines[1].contains("\"task\":\"")
    );
    assert!(lines[2].contains("\"seq\":3") && lines[3].contains("\"seq\":4"));
}

/// The task, its data key, its key mapping and its ledger row commit together: a mapping the store cannot write leaves
/// no task behind (a mapping written in a second transaction would leave a task no retry can find).
#[test]
fn a_key_mapping_that_cannot_be_written_leaves_no_task() {
    let fixture = Fixture::new();
    let store = fixture.open();
    store
        .lock()
        .execute_batch(
            "CREATE TRIGGER planted_no_idem BEFORE INSERT ON idem BEGIN SELECT RAISE(ABORT, 'planted'); END;",
        )
        .expect("plant the trigger");
    let refused = store.accept(&request("keyed", Some(door_key("K"))));
    assert!(refused.is_err(), "{refused:?}");
    for table in ["task", "task_key", "idem", "ledger"] {
        assert_eq!(
            count(&store, table),
            0,
            "{table} holds a row of an accept that failed"
        );
    }
    assert!(
        read_fence_reason(&fixture.dir()).expect("read").is_none(),
        "a failure before COMMIT is a known state and fences nothing"
    );
}

/// Story 43.8 — the closed list of failure reasons is the contract's, in both directions.
#[test]
fn the_failure_reasons_are_exactly_the_contracts() {
    let contract = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../../_bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/\
         arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml",
    ))
    .expect("the epic's contract");
    let list = contract
        .lines()
        .find_map(|line| line.trim().strip_prefix("failure_reasons: ["))
        .and_then(|rest| rest.strip_suffix(']'))
        .expect("the failure_reasons list");
    let mut wanted: Vec<&str> = list.split(',').map(str::trim).collect();
    let mut built = FAILURE_REASONS.to_vec();
    wanted.sort_unstable();
    built.sort_unstable();
    assert_eq!(built, wanted);
}
