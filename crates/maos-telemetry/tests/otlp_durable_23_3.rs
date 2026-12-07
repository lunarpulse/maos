//! Story 23-3 AC7 (D-23-3-15 A) — the durable reader, cursor and ack reducer.
//!
//! The pure section runs over an in-memory [`AuditSource`] and a cursor on a real temporary
//! disk directory; the `iac-reader` section runs the same contract over a real SQLite
//! Transparency Log file.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use maos_telemetry::durable_projection::{
    ulid_from_string, AuditSource, CursorState, CursorStore, DurableError, ExpiredRange,
    FloorDecision, JournalEvent, Limits, Loaded, LoadedState, Position, Projector, ResetReason,
    RowFact, SourceError, SourceRow,
};
use maos_telemetry::{ulid_string, CostFacts, RowBody};

// ---------------------------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------------------------

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "maos-otlp-durable-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fid(n: i64) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[0] = 0xA0;
    b[8..].copy_from_slice(&n.to_be_bytes());
    b
}

fn tid(n: u8) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[0] = 0x01;
    b[15] = n;
    b
}

fn row(id: i64, pid: u32, ts: u64, fact: RowFact) -> SourceRow {
    SourceRow {
        insertion_id: id,
        frame_id: fid(id),
        timestamp_ns: ts,
        spirit_pid: pid,
        boot_nonce: 1,
        fact,
    }
}

/// The same row as written by another incarnation of the Spirit.
fn with_boot(mut row: SourceRow, boot_nonce: u64) -> SourceRow {
    row.boot_nonce = boot_nonce;
    row
}

fn accept(id: i64, pid: u32, ts: u64, task: u8) -> SourceRow {
    row(
        id,
        pid,
        ts,
        RowFact::TaskAccepted {
            task_id: tid(task),
            spirit_name: format!("spirit-{pid}"),
        },
    )
}

fn end(id: i64, pid: u32, ts: u64, task: u8) -> SourceRow {
    row(id, pid, ts, RowFact::TaskEnded { task_id: tid(task) })
}

fn infer(id: i64, pid: u32, ts: u64) -> SourceRow {
    row(
        id,
        pid,
        ts,
        RowFact::Genai(RowBody::InferenceCall {
            intent: "infer:default->openai:gpt-test".into(),
        }),
    )
}

fn cost(id: i64, pid: u32, ts: u64) -> SourceRow {
    row(
        id,
        pid,
        ts,
        RowFact::Genai(RowBody::CostAttribution(CostFacts {
            provider: "openai".into(),
            model: "gpt-test".into(),
            tokens_in: Some(10),
            tokens_out: Some(5),
        })),
    )
}

#[derive(Default)]
struct Memory {
    rows: Mutex<Vec<SourceRow>>,
    expired: Mutex<Vec<ExpiredRange>>,
}

impl Memory {
    fn with(rows: Vec<SourceRow>) -> Self {
        Self {
            rows: Mutex::new(rows),
            expired: Mutex::default(),
        }
    }
    fn push(&self, rows: Vec<SourceRow>) {
        self.rows.lock().unwrap().extend(rows);
    }
}

impl AuditSource for Memory {
    fn high_water(&self) -> Result<i64, SourceError> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.insertion_id)
            .max()
            .unwrap_or(0))
    }
    fn frame_at(&self, id: i64) -> Result<Option<[u8; 16]>, SourceError> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .iter()
            .find(|r| r.insertion_id == id)
            .map(|r| r.frame_id))
    }
    fn expired_ranges(&self) -> Result<Vec<ExpiredRange>, SourceError> {
        Ok(self.expired.lock().unwrap().clone())
    }
    fn read_after(&self, after: i64, limit: usize) -> Result<Vec<SourceRow>, SourceError> {
        let mut rows: Vec<SourceRow> = self
            .rows
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.insertion_id > after)
            .cloned()
            .collect();
        rows.sort_by_key(|r| r.insertion_id);
        rows.truncate(limit);
        Ok(rows)
    }
}

#[derive(Default)]
struct Journaled(RefCell<Vec<JournalEvent>>);

impl Journaled {
    fn intents(&self) -> Vec<&'static str> {
        self.0.borrow().iter().map(|e| e.intent).collect()
    }
}

fn store(dir: &Path) -> CursorStore {
    CursorStore::at(dir.join("cursor"), "https://collector.example:4318")
}

fn open(
    dir: &Path,
    source: &dyn AuditSource,
    limits: Limits,
    journal: &Journaled,
) -> Result<Projector, DurableError> {
    let sink = |event: &JournalEvent| -> Result<(), String> {
        journal.0.borrow_mut().push(event.clone());
        Ok(())
    };
    Projector::open(store(dir), source, limits, &sink, 1)
}

fn poll(
    p: &mut Projector,
    source: &dyn AuditSource,
    journal: &Journaled,
    now: u64,
) -> Vec<std::sync::Arc<maos_telemetry::durable_projection::Batch>> {
    let sink = |event: &JournalEvent| -> Result<(), String> {
        journal.0.borrow_mut().push(event.clone());
        Ok(())
    };
    p.poll(source, &sink, now).unwrap().batches
}

fn one_task() -> Vec<SourceRow> {
    vec![
        accept(1, 7, 100, 1),
        infer(2, 7, 110),
        cost(3, 7, 111),
        end(4, 7, 120, 1),
    ]
}

// ---------------------------------------------------------------------------------------------
// AC7: the cursor moves only after the 2xx
// ---------------------------------------------------------------------------------------------

#[test]
fn cursor_does_not_exist_until_the_batch_is_acknowledged_then_restart_resends_nothing() {
    let dir = TempDir::new("ack");
    let source = Memory::with(one_task());
    let journal = Journaled::default();
    let mut p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    let batches = poll(&mut p, &source, &journal, 200);
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].rows.len(), 2);
    let projection = batches[0].project().unwrap();
    assert_eq!(projection.traces.len(), 1);
    assert!(projection.traces[0].usage_reconciled());
    // Proven red: a reducer that advanced before the 2xx would leave a file or move committed.
    assert_eq!(store(dir.path()).load(), Loaded::Absent);
    assert_eq!(p.committed(), Position::START);

    assert!(p.acknowledge(batches[0].seq).unwrap());
    assert!(!p.acknowledge(batches[0].seq).unwrap(), "idempotent");
    assert_eq!(p.committed().insertion_id, 4);
    assert_eq!(p.committed().frame_id, Some(fid(4)));
    assert_eq!(
        store(dir.path()).load(),
        Loaded::Valid(Position {
            insertion_id: 4,
            frame_id: Some(fid(4))
        })
    );

    // Restart: acknowledged spans are not re-sent.
    let mut again = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    assert!(poll(&mut again, &source, &journal, 300).is_empty());
    assert!(journal.intents().is_empty());
}

#[test]
fn a_batch_in_flight_at_the_kill_is_resent_with_the_same_span_ids() {
    let dir = TempDir::new("kill");
    let source = Memory::with(one_task());
    let journal = Journaled::default();
    let mut p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    let first = poll(&mut p, &source, &journal, 200);
    let first_spans = first[0].project().unwrap().traces[0].spans.clone();
    drop(p); // killed before the 2xx

    let mut q = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    let second = poll(&mut q, &source, &journal, 300);
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].project().unwrap().traces[0].spans, first_spans);
}

#[test]
fn a_failed_cursor_write_keeps_the_old_cursor_and_the_ack_is_retried() {
    let dir = TempDir::new("failsave");
    let source = Memory::with(one_task());

    let failing = CursorStore::at(dir.path().join("cursor"), "https://collector.example:4318")
        .with_rename(std::sync::Arc::new(|_, _| {
            Err(std::io::Error::other("injected rename failure"))
        }));
    let sink = |_: &JournalEvent| -> Result<(), String> { Ok(()) };
    let mut p = Projector::open(failing, &source, Limits::default(), &sink, 1).unwrap();
    let batches = p.poll(&source, &sink, 200).unwrap().batches;
    let error = p.acknowledge(batches[0].seq).unwrap_err();
    assert!(matches!(error, DurableError::Cursor(_)));
    assert_eq!(p.committed(), Position::START);
    assert_eq!(store(dir.path()).load(), Loaded::Absent);
    let leftovers: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
    assert!(leftovers.is_empty(), "the temporary was removed");
}

// ---------------------------------------------------------------------------------------------
// Ordered pages, complete tasks, hang
// ---------------------------------------------------------------------------------------------

#[test]
fn a_hung_earlier_task_pins_the_cursor_and_a_later_complete_task_is_still_exported() {
    let dir = TempDir::new("hang");
    // Task 1 (pid 1) accepted and never ended; task 2 (pid 2) complete behind it.
    let source = Memory::with(vec![
        accept(1, 1, 100, 1),
        accept(2, 2, 101, 2),
        infer(3, 2, 102),
        end(4, 2, 103, 2),
        infer(5, 1, 104),
    ]);
    let journal = Journaled::default();
    let mut p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    let batches = poll(&mut p, &source, &journal, 200);
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].window.task_id, tid(2));
    assert_eq!(p.open_tasks(), 1);
    p.acknowledge(batches[0].seq).unwrap();
    // The cursor cannot pass the earlier, still-open batch; the file records the ack above it.
    assert_eq!(p.committed(), Position::START);
    assert_eq!(
        store(dir.path()).load(),
        Loaded::Valid(Position::START),
        "the acknowledgement is persisted without moving the cursor"
    );

    // The hung task ends: its batch carries the row recorded while it was open.
    source.push(vec![end(6, 1, 105, 1)]);
    let batches = poll(&mut p, &source, &journal, 201);
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].window.task_id, tid(1));
    assert_eq!(batches[0].rows.len(), 1);
    p.acknowledge(batches[0].seq).unwrap();
    assert_eq!(p.committed().insertion_id, 6);
}

#[test]
fn restart_after_a_later_task_acked_rereads_the_earlier_hung_task_not_the_acked_one() {
    let dir = TempDir::new("hang-restart");
    let source = Memory::with(vec![
        accept(1, 1, 100, 1),
        accept(2, 2, 101, 2),
        end(3, 2, 103, 2),
    ]);
    let journal = Journaled::default();
    let mut p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    let b = poll(&mut p, &source, &journal, 200);
    p.acknowledge(b[0].seq).unwrap();
    drop(p);
    source.push(vec![end(4, 1, 110, 1)]);
    let mut q = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    let ids: Vec<[u8; 16]> = poll(&mut q, &source, &journal, 300)
        .iter()
        .map(|b| b.window.task_id)
        .collect();
    assert_eq!(
        ids,
        [tid(1)],
        "the hung task is read again, the acknowledged later one is not"
    );
    assert_eq!(q.counters().skipped_acknowledged_tasks, 1);
}

#[test]
fn acknowledged_tasks_above_a_pinned_cursor_are_not_resent_after_a_restart() {
    let dir = TempDir::new("acked-above");
    let source = Memory::with(vec![
        accept(1, 1, 100, 1),
        accept(2, 2, 101, 2),
        end(3, 2, 103, 2),
        accept(4, 3, 104, 3),
        end(5, 3, 105, 3),
    ]);
    let journal = Journaled::default();
    let mut p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    let batches = poll(&mut p, &source, &journal, 200);
    assert_eq!(batches.len(), 2);
    for batch in &batches {
        p.acknowledge(batch.seq).unwrap();
    }
    assert_eq!(
        p.committed(),
        Position::START,
        "task 1 still pins the cursor"
    );
    let LoadedState::Valid(state) = store(dir.path()).load_state() else {
        panic!("the cursor file must exist");
    };
    assert_eq!(state.position, Position::START);
    let recorded: Vec<([u8; 16], i64)> = state
        .acked
        .iter()
        .map(|entry| (entry.task_id, entry.end_insertion_id))
        .collect();
    assert_eq!(recorded, [(tid(2), 3), (tid(3), 5)]);
    drop(p);

    source.push(vec![end(6, 1, 110, 1)]);
    let mut q = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    let ids: Vec<[u8; 16]> = poll(&mut q, &source, &journal, 300)
        .iter()
        .map(|b| b.window.task_id)
        .collect();
    assert_eq!(ids, [tid(1)], "only the earlier hung task is sent again");
    assert_eq!(q.counters().skipped_acknowledged_tasks, 2);
    assert!(journal.intents().is_empty(), "a skip journals nothing");
    let seq = q.acknowledge(1).unwrap();
    assert!(seq);
    assert_eq!(q.committed().insertion_id, 6);
    drop(q);
    let mut r = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    assert!(poll(&mut r, &source, &journal, 400).is_empty());
    let LoadedState::Valid(state) = store(dir.path()).load_state() else {
        panic!("the cursor file must exist");
    };
    assert!(
        state.acked.is_empty(),
        "entries the cursor passed are dropped"
    );

    // The set is bounded: the oldest entry is evicted, counted, and sent again.
    let dir = TempDir::new("acked-evict");
    let source = Memory::with(vec![
        accept(1, 1, 100, 1),
        accept(2, 2, 101, 2),
        end(3, 2, 103, 2),
        accept(4, 3, 104, 3),
        end(5, 3, 105, 3),
    ]);
    let limits = Limits {
        max_acked_tasks: 1,
        ..Limits::default()
    };
    let mut p = open(dir.path(), &source, limits, &journal).unwrap();
    for batch in poll(&mut p, &source, &journal, 200) {
        p.acknowledge(batch.seq).unwrap();
    }
    assert_eq!(p.counters().acked_evictions, 1);
    drop(p);
    let mut q = open(dir.path(), &source, limits, &journal).unwrap();
    let ids: Vec<[u8; 16]> = poll(&mut q, &source, &journal, 300)
        .iter()
        .map(|b| b.window.task_id)
        .collect();
    assert_eq!(ids, [tid(2)], "the evicted entry's task is sent again");
    assert_eq!(q.counters().skipped_acknowledged_tasks, 1);

    // An old cursor file (position only) loads as an empty set; the identity checks still refuse
    // a cursor from another collector or another log, with the new sections present.
    let dir = TempDir::new("acked-identity");
    let at = Position {
        insertion_id: 2,
        frame_id: Some(fid(2)),
    };
    store(dir.path()).save(&at).unwrap();
    assert_eq!(
        store(dir.path()).load_state(),
        LoadedState::Valid(CursorState {
            position: at,
            acked: Vec::new(),
            floor_since: None,
            floor_lapsed: false,
        })
    );
    let source = Memory::with(one_task());
    let with_acked = |position: Position| CursorState {
        position,
        acked: vec![maos_telemetry::durable_projection::AckedTask {
            task_id: tid(1),
            end_insertion_id: 4,
        }],
        floor_since: Some(5),
        floor_lapsed: false,
    };
    store(dir.path()).save_state(&with_acked(at)).unwrap();
    let journal = Journaled::default();
    let sink = |event: &JournalEvent| -> Result<(), String> {
        journal.0.borrow_mut().push(event.clone());
        Ok(())
    };
    let other = CursorStore::at(dir.path().join("cursor"), "https://other.example");
    Projector::open(other, &source, Limits::default(), &sink, 1).unwrap();
    assert_eq!(journal.intents(), ["otel.cursor.reset"]);
    assert!(journal.0.borrow()[0]
        .fields
        .contains(&("reason", ResetReason::SinkChanged.code().to_owned())));
    store(dir.path())
        .save_state(&with_acked(Position {
            insertion_id: 2,
            frame_id: Some(fid(99)),
        }))
        .unwrap();
    let journal = Journaled::default();
    let p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    assert_eq!(p.committed(), Position::START);
    assert!(journal.0.borrow()[0]
        .fields
        .contains(&("reason", ResetReason::AnchorMismatch.code().to_owned())));
}

/// The 16 KiB bound was held by arithmetic only. A cursor with the most acknowledged entries
/// (`MAX_ACKED_TASKS`), 19-digit end insertion ids, a 19-digit position and a lapsed timer
/// with the widest value must still be written under `MAX_CURSOR_BYTES` and load back whole.
/// Fails for the bug: a record grown past the bound, which `load_state` would reject as
/// `Unreadable`, resetting a healthy cursor and re-sending everything.
#[test]
fn a_maximum_size_cursor_stays_under_its_bound_and_round_trips() {
    use maos_telemetry::durable_projection::{AckedTask, MAX_ACKED_TASKS, MAX_CURSOR_BYTES};
    let dir = TempDir::new("max-cursor");
    let state = CursorState {
        position: Position {
            insertion_id: 9_000_000_000_000_000_000,
            frame_id: Some(fid(i64::MAX)),
        },
        acked: (0..MAX_ACKED_TASKS)
            .map(|i| {
                let mut task_id = tid(0);
                task_id[1..9].copy_from_slice(&(i as u64).to_be_bytes());
                AckedTask {
                    task_id,
                    end_insertion_id: i64::MAX - (MAX_ACKED_TASKS as i64 - 1) + i as i64,
                }
            })
            .collect(),
        floor_since: Some(u64::MAX),
        floor_lapsed: true,
    };
    assert_eq!(state.acked.len(), MAX_ACKED_TASKS);
    assert!(state
        .acked
        .iter()
        .all(|entry| entry.end_insertion_id.to_string().len() == 19));
    let cursor = store(dir.path());
    cursor.save_state(&state).unwrap();
    let size = std::fs::metadata(cursor.path()).unwrap().len();
    assert!(
        size < MAX_CURSOR_BYTES,
        "{size} bytes is not under {MAX_CURSOR_BYTES}"
    );
    assert_eq!(cursor.load_state(), LoadedState::Valid(state));
}

#[test]
fn rows_of_another_boot_with_the_same_pid_do_not_join_a_window() {
    let dir = TempDir::new("boot-key");
    // Two incarnations of the Spirit reuse pid 7; each task owns only its own boot's rows.
    let source = Memory::with(vec![
        accept(1, 7, 100, 1),
        with_boot(accept(2, 7, 101, 2), 2),
        infer(3, 7, 102),
        with_boot(infer(4, 7, 103), 2),
        end(5, 7, 104, 1),
        with_boot(end(6, 7, 105, 2), 2),
    ]);
    let journal = Journaled::default();
    let mut p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    let batches = poll(&mut p, &source, &journal, 200);
    assert_eq!(batches.len(), 2);
    assert_eq!(batches[0].window.task_id, tid(1));
    assert_eq!(
        batches[0]
            .rows
            .iter()
            .map(|r| r.insertion_id)
            .collect::<Vec<_>>(),
        [3]
    );
    assert_eq!(batches[1].window.task_id, tid(2));
    assert_eq!(
        batches[1]
            .rows
            .iter()
            .map(|r| r.insertion_id)
            .collect::<Vec<_>>(),
        [4]
    );
    assert_eq!(p.counters().lapsed_tasks, 0, "no cross-boot supersede");
    assert_eq!(p.counters().unattributed_rows, 0);

    // A row of a boot with no open window is unattributed, not joined to the other boot's.
    let dir = TempDir::new("boot-key-orphan");
    let source = Memory::with(vec![
        accept(1, 7, 100, 1),
        with_boot(infer(2, 7, 101), 2),
        end(3, 7, 102, 1),
    ]);
    let mut p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    let batches = poll(&mut p, &source, &journal, 200);
    assert_eq!(batches.len(), 1);
    assert!(batches[0].rows.is_empty());
    assert_eq!(p.counters().unattributed_rows, 1);
}

#[test]
fn nack_releases_the_batch_for_resend_and_blocks_the_cursor() {
    let dir = TempDir::new("nack");
    let source = Memory::with(one_task());
    let journal = Journaled::default();
    let mut p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    let b = poll(&mut p, &source, &journal, 200);
    assert!(
        poll(&mut p, &source, &journal, 201).is_empty(),
        "in flight is not re-handed"
    );
    p.nack(b[0].seq);
    let again = poll(&mut p, &source, &journal, 202);
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].seq, b[0].seq);
    assert_eq!(p.committed(), Position::START);
}

#[test]
fn a_task_spanning_several_pages_completes_and_pages_are_bounded() {
    let dir = TempDir::new("pages");
    let mut rows = vec![accept(1, 7, 100, 1)];
    for n in 2..=9 {
        rows.push(infer(n, 7, 100 + n as u64));
    }
    rows.push(end(10, 7, 200, 1));
    let source = Memory::with(rows);
    let journal = Journaled::default();
    let limits = Limits {
        page_rows: 3,
        ..Limits::default()
    };
    let mut p = open(dir.path(), &source, limits, &journal).unwrap();
    let mut batches = Vec::new();
    let mut calls = 0;
    loop {
        calls += 1;
        assert!(calls < 20);
        let sink = |_: &JournalEvent| -> Result<(), String> { Ok(()) };
        let poll = p.poll(&source, &sink, 10_000_000_000_000).unwrap();
        assert!(p.counters().scanned_rows <= 3 * calls);
        batches.extend(poll.batches);
        if poll.caught_up {
            break;
        }
    }
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].rows.len(), 8);
}

#[test]
fn backpressure_pauses_the_scan_at_the_unacked_bound() {
    let dir = TempDir::new("pressure");
    let mut rows = one_task();
    rows.extend([accept(5, 8, 130, 2), end(6, 8, 131, 2)]);
    let source = Memory::with(rows);
    let journal = Journaled::default();
    let limits = Limits {
        page_rows: 64,
        max_unacked_batches: 1,
        ..Limits::default()
    };
    let mut p = open(dir.path(), &source, limits, &journal).unwrap();
    let first = poll(&mut p, &source, &journal, 200);
    assert_eq!(first.len(), 1);
    assert!(
        poll(&mut p, &source, &journal, 201).is_empty(),
        "scan paused"
    );
    assert_eq!(p.unacked(), 1);
    p.acknowledge(first[0].seq).unwrap();
    let second = poll(&mut p, &source, &journal, 202);
    assert_eq!(second[0].window.task_id, tid(2));
}

#[test]
fn rows_outside_any_task_are_counted_not_exported_and_dont_pin() {
    let dir = TempDir::new("unattr");
    let source = Memory::with(vec![infer(1, 9, 100), cost(2, 9, 101)]);
    let journal = Journaled::default();
    let mut p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    assert!(poll(&mut p, &source, &journal, 200).is_empty());
    assert_eq!(p.counters().unattributed_rows, 2);
    assert_eq!(p.committed().insertion_id, 2);
}

// ---------------------------------------------------------------------------------------------
// Lapse, floor, gap
// ---------------------------------------------------------------------------------------------

#[test]
fn an_open_task_past_its_bound_lapses_journaled_and_releases_the_cursor() {
    let dir = TempDir::new("lapse");
    let source = Memory::with(vec![accept(1, 1, 100, 1), infer(2, 1, 101)]);
    let journal = Journaled::default();
    let limits = Limits {
        open_task_lapse_ns: 1_000,
        ..Limits::default()
    };
    let mut p = open(dir.path(), &source, limits, &journal).unwrap();
    assert!(poll(&mut p, &source, &journal, 500).is_empty());
    assert_eq!(p.committed(), Position::START, "still pinned");
    assert!(poll(&mut p, &source, &journal, 5_000).is_empty());
    assert_eq!(journal.intents(), ["otel.task.lapsed"]);
    assert_eq!(p.counters().lapsed_tasks, 1);
    assert_eq!(p.committed().insertion_id, 2);
    // The late terminal row is counted, never exported.
    source.push(vec![end(3, 1, 6_000, 1)]);
    assert!(poll(&mut p, &source, &journal, 6_001).is_empty());
    assert_eq!(p.counters().unmatched_terminals, 1);
}

#[test]
fn a_task_over_the_row_limit_lapses_visibly_instead_of_exporting_a_complete_trace() {
    let dir = TempDir::new("row-limit");
    let cap = Limits::default().max_rows_per_task;
    let mut rows = vec![accept(1, 7, 100, 1)];
    for n in 0..cap {
        rows.push(infer(2 + n as i64, 7, 101 + n as u64));
    }
    // The first call past the cap, then the terminal row.
    rows.push(infer(2 + cap as i64, 7, 9_000));
    let last = 3 + cap as i64;
    rows.push(end(last, 7, 9_100, 1));
    let source = Memory::with(rows);
    let journal = Journaled::default();
    let limits = Limits {
        page_rows: 100,
        ..Limits::default()
    };
    let mut p = open(dir.path(), &source, limits, &journal).unwrap();
    let sink = |event: &JournalEvent| -> Result<(), String> {
        journal.0.borrow_mut().push(event.clone());
        Ok(())
    };
    let mut batches = Vec::new();
    for _ in 0..100 {
        let poll = p.poll(&source, &sink, 10_000).unwrap();
        batches.extend(poll.batches);
        if poll.caught_up {
            break;
        }
    }
    assert!(
        batches.is_empty(),
        "a window missing calls is never handed out"
    );
    assert_eq!(journal.intents(), ["otel.task.lapsed"]);
    let reason = {
        let events = journal.0.borrow();
        events[0]
            .fields
            .iter()
            .find(|(key, _)| *key == "reason")
            .map(|(_, value)| value.clone())
    };
    assert_eq!(reason.as_deref(), Some("row_limit"));
    let counters = p.counters();
    assert_eq!(
        (
            counters.lapsed_tasks,
            counters.truncated_rows,
            counters.unmatched_terminals
        ),
        (1, 1, 1)
    );
    assert_eq!(
        p.committed().insertion_id,
        last,
        "nothing of it stays pinned"
    );
}

#[test]
fn a_second_accept_of_one_spirit_supersedes_the_first_visibly() {
    let dir = TempDir::new("supersede");
    let source = Memory::with(vec![
        accept(1, 1, 100, 1),
        accept(2, 1, 110, 2),
        end(3, 1, 120, 2),
    ]);
    let journal = Journaled::default();
    let mut p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    let b = poll(&mut p, &source, &journal, 200);
    assert_eq!(b.len(), 1);
    assert_eq!(journal.intents(), ["otel.task.lapsed"]);
}

#[test]
fn rotation_floor_holds_at_the_cursor_then_lapses_once_after_the_bound() {
    let dir = TempDir::new("floor");
    let source = Memory::with(vec![infer(1, 9, 1), infer(2, 9, 2)]);
    let journal = Journaled::default();
    let limits = Limits {
        floor_lapse_ns: 1_000,
        ..Limits::default()
    };
    let mut p = open(dir.path(), &source, limits, &journal).unwrap();
    let sink = |event: &JournalEvent| -> Result<(), String> {
        journal.0.borrow_mut().push(event.clone());
        Ok(())
    };
    // Rows are owed (nothing scanned yet): held at the cursor (0).
    assert_eq!(
        p.rotation_floor(&source, &sink, 10).unwrap(),
        FloorDecision::Hold { through: 0 }
    );
    assert_eq!(
        p.rotation_floor(&source, &sink, 500)
            .unwrap()
            .external_floor(),
        0
    );
    let lapsed = p.rotation_floor(&source, &sink, 1_500).unwrap();
    assert!(matches!(lapsed, FloorDecision::Lapsed { .. }));
    assert_eq!(lapsed.external_floor(), i64::MAX);
    p.rotation_floor(&source, &sink, 1_600).unwrap();
    assert_eq!(journal.intents(), ["otel.floor.lapsed"], "journaled once");
    // The cursor moves: the floor holds again at the new cursor.
    poll(&mut p, &source, &journal, 1_700);
    assert_eq!(p.committed().insertion_id, 2);
    assert_eq!(
        p.rotation_floor(&source, &sink, 1_800).unwrap(),
        FloorDecision::Hold { through: 2 }
    );
}

#[test]
fn the_floor_timer_survives_a_restart_and_the_lapse_is_journaled_once() {
    let dir = TempDir::new("floor-restart");
    let source = Memory::with(vec![infer(1, 9, 1)]);
    let journal = Journaled::default();
    let limits = Limits {
        floor_lapse_ns: 1_000,
        ..Limits::default()
    };
    let sink = |event: &JournalEvent| -> Result<(), String> {
        journal.0.borrow_mut().push(event.clone());
        Ok(())
    };
    let mut p = open(dir.path(), &source, limits, &journal).unwrap();
    assert_eq!(
        p.rotation_floor(&source, &sink, 10).unwrap(),
        FloorDecision::Hold { through: 0 }
    );
    drop(p);

    // The restart does not start the timer over: the bound has passed since the first hold.
    let mut q = open(dir.path(), &source, limits, &journal).unwrap();
    let lapsed = q.rotation_floor(&source, &sink, 2_000).unwrap();
    assert_eq!(lapsed, FloorDecision::Lapsed { held_for_ns: 1_990 });
    assert_eq!(journal.intents(), ["otel.floor.lapsed"]);
    q.rotation_floor(&source, &sink, 2_100).unwrap();
    assert_eq!(journal.intents(), ["otel.floor.lapsed"], "journaled once");
    drop(q);

    // A restart after the lapse does not journal it a second time.
    let mut r = open(dir.path(), &source, limits, &journal).unwrap();
    assert!(matches!(
        r.rotation_floor(&source, &sink, 3_000).unwrap(),
        FloorDecision::Lapsed { .. }
    ));
    assert_eq!(journal.intents(), ["otel.floor.lapsed"]);
}

#[test]
fn rows_removed_by_an_expired_segment_journal_a_gap_and_park_the_cursor() {
    let dir = TempDir::new("gap");
    // Rows 1..2 exportable, 3..5 expired (absent), row 6 exportable.
    let source = Memory::with(vec![infer(1, 9, 1), infer(2, 9, 2), infer(6, 9, 6)]);
    source.expired.lock().unwrap().push(ExpiredRange {
        seq: 4,
        first_rowid: 3,
        last_rowid: 5,
    });
    let journal = Journaled::default();
    let mut p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    for now in 0..4 {
        poll(&mut p, &source, &journal, 100 + now);
    }
    assert_eq!(journal.intents(), ["otel.gap"]);
    let event = journal.0.borrow()[0].clone();
    assert!(event.fields.contains(&("from", "3".to_owned())));
    assert!(event.fields.contains(&("to", "5".to_owned())));
    assert!(event.fields.contains(&("segment_seq", "4".to_owned())));
    assert_eq!(p.counters().gaps, 1);
    assert_eq!(p.committed().insertion_id, 6);
}

#[test]
fn a_window_crossing_an_expired_segment_is_not_exported_as_a_complete_trace() {
    let dir = TempDir::new("partial-window");
    let source = Memory::with(vec![accept(1, 7, 1, 1), end(4, 7, 4, 1)]);
    source.expired.lock().unwrap().push(ExpiredRange {
        seq: 1,
        first_rowid: 2,
        last_rowid: 3,
    });
    let journal = Journaled::default();
    let mut projector = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    for now in 1..=4 {
        assert!(poll(&mut projector, &source, &journal, now).is_empty());
    }
    assert_eq!(journal.intents(), ["otel.task.lapsed", "otel.gap"]);
    assert_eq!(projector.committed().insertion_id, 4);
}

#[test]
fn a_cursor_parked_after_a_gap_needs_the_expired_segment_as_evidence() {
    let dir = TempDir::new("gap-evidence");
    let s = store(dir.path());
    s.save(&Position {
        insertion_id: 5,
        frame_id: None,
    })
    .unwrap();
    let source = Memory::with(vec![infer(6, 9, 6)]);
    source.expired.lock().unwrap().push(ExpiredRange {
        seq: 4,
        first_rowid: 3,
        last_rowid: 5,
    });
    let journal = Journaled::default();
    let p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    assert_eq!(p.committed().insertion_id, 5);
    assert!(journal.intents().is_empty());

    // The registry was restored: no expired segment ends at 5 any more.
    source.expired.lock().unwrap().clear();
    let journal = Journaled::default();
    let p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    assert_eq!(p.committed(), Position::START);
    assert_eq!(journal.intents(), ["otel.cursor.reset"]);
    assert!(journal.0.borrow()[0]
        .fields
        .contains(&("reason", ResetReason::GapEvidenceLost.code().to_owned())));
}

// ---------------------------------------------------------------------------------------------
// F13: an expiry that commits between the registry snapshot and the row read
// ---------------------------------------------------------------------------------------------

/// A source whose segment expires while a scan is under way. Reads are counted: from read
/// `omit_from_read` on, the rows of `range` are absent (the real read skips an expired
/// segment), and the registry reports `range` once `report_from_read` reads have happened. A
/// scan that snapshots the registry BEFORE its row read sees `[]` and then a page that
/// silently lacks the range; a scan that snapshots AFTER the read sees the range.
struct Expiring {
    rows: Vec<SourceRow>,
    range: ExpiredRange,
    omit_from_read: usize,
    report_from_read: usize,
    reads: Mutex<usize>,
}

impl Expiring {
    fn new(
        rows: Vec<SourceRow>,
        range: ExpiredRange,
        omit_from_read: usize,
        report_from_read: usize,
    ) -> Self {
        Self {
            rows,
            range,
            omit_from_read,
            report_from_read,
            reads: Mutex::new(0),
        }
    }
}

impl AuditSource for Expiring {
    fn high_water(&self) -> Result<i64, SourceError> {
        Ok(self.rows.iter().map(|r| r.insertion_id).max().unwrap_or(0))
    }
    fn frame_at(&self, id: i64) -> Result<Option<[u8; 16]>, SourceError> {
        Ok(self
            .rows
            .iter()
            .find(|r| r.insertion_id == id)
            .map(|r| r.frame_id))
    }
    fn expired_ranges(&self) -> Result<Vec<ExpiredRange>, SourceError> {
        let reads = *self.reads.lock().unwrap();
        Ok(if reads >= self.report_from_read {
            vec![self.range]
        } else {
            Vec::new()
        })
    }
    fn read_after(&self, after: i64, limit: usize) -> Result<Vec<SourceRow>, SourceError> {
        let read = {
            let mut reads = self.reads.lock().unwrap();
            *reads += 1;
            *reads
        };
        let omitted = read >= self.omit_from_read;
        let mut rows: Vec<SourceRow> = self
            .rows
            .iter()
            .filter(|r| r.insertion_id > after)
            .filter(|r| {
                !(omitted
                    && (self.range.first_rowid..=self.range.last_rowid).contains(&r.insertion_id))
            })
            .cloned()
            .collect();
        rows.sort_by_key(|r| r.insertion_id);
        rows.truncate(limit);
        Ok(rows)
    }
}

fn expiring_range(seq: u64, first_rowid: i64, last_rowid: i64) -> ExpiredRange {
    ExpiredRange {
        seq,
        first_rowid,
        last_rowid,
    }
}

#[test]
fn a_segment_that_expires_after_the_page_was_planned_is_a_gap_journaled_before_any_row_beyond_it() {
    let dir = TempDir::new("gap-race");
    // Rows 2..3 expire between the registry snapshot of an old-order scan and its read.
    let source = Expiring::new(
        vec![
            infer(1, 9, 1),
            infer(2, 9, 2),
            infer(3, 9, 3),
            infer(4, 9, 4),
        ],
        expiring_range(5, 2, 3),
        1,
        1,
    );
    let journal = Journaled::default();
    let mut p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    poll(&mut p, &source, &journal, 100);
    // Proven red under the registry-first order: the snapshot was empty, the page [1, 4] was
    // applied whole, no `otel.gap` was journaled and `scanned_rows` was 2.
    assert_eq!(journal.intents(), ["otel.gap"]);
    let event = journal.0.borrow()[0].clone();
    assert!(event.fields.contains(&("from", "2".to_owned())));
    assert!(event.fields.contains(&("to", "3".to_owned())));
    assert!(event.fields.contains(&("segment_seq", "5".to_owned())));
    assert_eq!(
        p.counters().scanned_rows,
        1,
        "only the row before the gap: row 4 beyond it is not applied by this scan"
    );
    assert_eq!(
        p.head().insertion_id,
        3,
        "the cursor lands on the range's last row"
    );
    assert_eq!(p.committed().insertion_id, 3);
    assert_eq!(p.counters().gaps, 1);

    // The rows beyond the gap are read again by the next scan.
    poll(&mut p, &source, &journal, 101);
    assert_eq!(p.counters().scanned_rows, 2);
    assert_eq!(p.committed().insertion_id, 4);
    assert_eq!(journal.intents(), ["otel.gap"], "the gap is journaled once");
}

#[test]
fn an_open_window_that_crossed_a_racing_expiry_is_lapsed_never_exported_as_complete() {
    let dir = TempDir::new("gap-race-window");
    let source = Expiring::new(
        vec![
            accept(1, 7, 1, 1),
            infer(2, 7, 2),
            infer(3, 7, 3),
            end(4, 7, 4, 1),
        ],
        expiring_range(5, 2, 3),
        1,
        1,
    );
    let journal = Journaled::default();
    let mut p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    for now in 1..=4 {
        // Proven red under the registry-first order: the page [1, 4] is applied whole and the
        // task is exported as a complete batch with its middle rows missing.
        assert!(poll(&mut p, &source, &journal, now).is_empty());
    }
    assert_eq!(journal.intents(), ["otel.task.lapsed", "otel.gap"]);
    assert_eq!(p.counters().lapsed_tasks, 1);
    assert_eq!(p.unacked(), 0);
    assert_eq!(p.open_tasks(), 0);
    assert_eq!(p.committed().insertion_id, 4);
}

#[test]
fn a_range_the_page_read_while_it_was_live_journals_no_gap_and_the_page_is_applied() {
    let dir = TempDir::new("gap-race-live");
    // The segment expires right after the read: the page holds rows inside the range.
    let source = Expiring::new(
        vec![
            accept(1, 7, 1, 1),
            infer(2, 7, 2),
            cost(3, 7, 3),
            end(4, 7, 4, 1),
        ],
        expiring_range(5, 2, 3),
        usize::MAX,
        1,
    );
    let journal = Journaled::default();
    let mut p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    let batches = poll(&mut p, &source, &journal, 100);
    assert_eq!(batches.len(), 1);
    assert_eq!(
        batches[0].rows.len(),
        2,
        "the rows inside the range were read live"
    );
    assert!(journal.intents().is_empty());
    assert_eq!(p.counters().gaps, 0);
}

#[test]
fn a_page_cut_inside_a_range_that_then_expires_journals_the_gap_from_after_plus_one() {
    let dir = TempDir::new("gap-race-cut");
    // Page of 3: rows 1..3 (3 is inside the range 3..5, read live). The segment then expires
    // and the next read skips rows 3..5.
    let source = Expiring::new(
        (1..=6).map(|id| infer(id, 9, id as u64)).collect(),
        expiring_range(8, 3, 5),
        2,
        2,
    );
    let journal = Journaled::default();
    let limits = Limits {
        page_rows: 3,
        ..Limits::default()
    };
    let mut p = open(dir.path(), &source, limits, &journal).unwrap();
    poll(&mut p, &source, &journal, 100);
    assert!(journal.intents().is_empty());
    assert_eq!(p.head().insertion_id, 3);

    // Proven red under the registry-first order: the snapshot taken before this read is
    // empty, the page [6] is applied and no gap is journaled for rows 4..5.
    poll(&mut p, &source, &journal, 101);
    assert_eq!(journal.intents(), ["otel.gap"]);
    let event = journal.0.borrow()[0].clone();
    assert!(event.fields.contains(&("from", "4".to_owned())));
    assert!(event.fields.contains(&("to", "5".to_owned())));
    assert!(event.fields.contains(&("segment_seq", "8".to_owned())));
    assert_eq!(p.head().insertion_id, 5);

    poll(&mut p, &source, &journal, 102);
    assert_eq!(p.committed().insertion_id, 6);
    assert_eq!(journal.intents(), ["otel.gap"]);
}

// ---------------------------------------------------------------------------------------------
// Cursor identity
// ---------------------------------------------------------------------------------------------

fn corrupt_files(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".corrupt-")
        })
        .count()
}

#[test]
fn a_cursor_from_another_log_or_collector_is_journaled_moved_aside_and_replayed() {
    // Anchor mismatch (restored/replaced log).
    let dir = TempDir::new("identity");
    store(dir.path())
        .save(&Position {
            insertion_id: 2,
            frame_id: Some(fid(99)),
        })
        .unwrap();
    let source = Memory::with(one_task());
    let journal = Journaled::default();
    let p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    assert_eq!(p.committed(), Position::START);
    assert_eq!(journal.intents(), ["otel.cursor.reset"]);
    assert_eq!(corrupt_files(dir.path()), 1);
    assert_eq!(store(dir.path()).load(), Loaded::Absent);

    // Ahead of the log.
    store(dir.path())
        .save(&Position {
            insertion_id: 50,
            frame_id: Some(fid(50)),
        })
        .unwrap();
    let journal = Journaled::default();
    open(dir.path(), &source, Limits::default(), &journal).unwrap();
    assert!(journal.0.borrow()[0]
        .fields
        .contains(&("reason", ResetReason::AheadOfLog.code().to_owned())));

    // Another collector identity.
    store(dir.path())
        .save(&Position {
            insertion_id: 2,
            frame_id: Some(fid(2)),
        })
        .unwrap();
    let journal = Journaled::default();
    let sink = |event: &JournalEvent| -> Result<(), String> {
        journal.0.borrow_mut().push(event.clone());
        Ok(())
    };
    let other = CursorStore::at(dir.path().join("cursor"), "https://other.example");
    Projector::open(other, &source, Limits::default(), &sink, 1).unwrap();
    assert!(journal.0.borrow()[0]
        .fields
        .contains(&("reason", ResetReason::SinkChanged.code().to_owned())));

    // A torn or foreign file.
    let s = store(dir.path());
    std::fs::write(s.path(), b"not a cursor").unwrap();
    assert_eq!(s.load(), Loaded::Rejected(ResetReason::Unreadable));
    std::fs::write(s.path(), vec![b'x'; 4096]).unwrap();
    assert_eq!(s.load(), Loaded::Rejected(ResetReason::Unreadable));
}

#[test]
fn equal_timestamps_do_not_overwrite_earlier_reset_evidence() {
    let dir = TempDir::new("evidence");
    let source = Memory::with(one_task());
    let journal = Journaled::default();
    let s = store(dir.path());
    std::fs::write(s.path(), b"first torn cursor").unwrap();
    open(dir.path(), &source, Limits::default(), &journal).unwrap();
    std::fs::write(s.path(), b"second torn cursor").unwrap();
    open(dir.path(), &source, Limits::default(), &journal).unwrap();
    assert_eq!(corrupt_files(dir.path()), 2, "both resets used now_ns = 1");
    let mut kept: Vec<Vec<u8>> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap())
        .filter(|e| e.file_name().to_string_lossy().contains(".corrupt-"))
        .map(|e| std::fs::read(e.path()).unwrap())
        .collect();
    kept.sort();
    assert_eq!(
        kept,
        [
            b"first torn cursor".to_vec(),
            b"second torn cursor".to_vec()
        ]
    );
}

#[test]
fn a_stray_temporary_is_never_read_and_one_cursor_file_is_not_another() {
    let dir = TempDir::new("tmp");
    let s = store(dir.path());
    let mut tmp = s.path().as_os_str().to_owned();
    tmp.push(".tmp-1-1-1");
    std::fs::write(&tmp, b"maos.otel-cursor.v1\n").unwrap();
    assert_eq!(s.load(), Loaded::Absent);

    // Cursor of database A is not the cursor of database B.
    let a = CursorStore::at(dir.path().join("a.cursor"), "sink");
    let b = CursorStore::at(dir.path().join("b.cursor"), "sink");
    assert_ne!(a.path(), b.path());
}

#[test]
fn an_audit_database_parked_at_the_cursor_name_is_never_read_or_moved() {
    let dir = TempDir::new("sqlite-at-cursor");
    let s = store(dir.path());
    let mut header = b"SQLite format 3\0".to_vec();
    header.extend_from_slice(&[0; 64]);
    std::fs::write(s.path(), &header).unwrap();
    assert!(matches!(s.load(), Loaded::Io(_)));
    assert!(s.move_aside(1).is_err());
    assert_eq!(std::fs::read(s.path()).unwrap(), header);
}

#[test]
fn ulid_text_round_trips() {
    for n in [0u8, 1, 200] {
        let id = tid(n);
        assert_eq!(ulid_from_string(&ulid_string(&id)), Some(id));
    }
    assert_eq!(ulid_from_string("short"), None);
    assert_eq!(ulid_from_string("ZZZZZZZZZZZZZZZZZZZZZZZZZZ"), None);
}

// ---------------------------------------------------------------------------------------------
// Real SQLite Transparency Log
// ---------------------------------------------------------------------------------------------

#[cfg(feature = "iac-reader")]
mod real_sqlite {
    use super::*;
    use std::sync::Arc;

    use maos_domain::cost::{
        AttributionConfidence, AttributionSource, CostAttributionPayload, CostDimension,
        PrincipalRef,
    };
    use maos_domain::invariants::i3::FrameOrigin;
    use maos_iac::{FrameKind, TransparencyLogAdapter};
    use maos_telemetry::durable_projection::iac_source::IacAuditSource;

    fn insert(
        log: &TransparencyLogAdapter,
        kind: FrameKind,
        pid: u32,
        corr: &str,
        intent: &str,
        payload: &[u8],
    ) {
        let _ = log.insert_frame_event_with_correlation(
            kind,
            pid,
            None,
            corr,
            intent,
            payload,
            FrameOrigin::Kernel,
        );
    }

    fn cost_payload(pid: u32) -> Vec<u8> {
        let mut dimensions = std::collections::BTreeMap::new();
        dimensions.insert(CostDimension::TokensIn, 12);
        dimensions.insert(CostDimension::TokensOut, 3);
        serde_json::to_vec(&CostAttributionPayload {
            schema_version: 1,
            timestamp_ns: 1,
            spirit_pid: pid,
            provider: "openai".into(),
            model: "gpt-test".into(),
            principal: PrincipalRef::Unattributed,
            attribution_source: AttributionSource::SessionPrincipal,
            attribution_confidence: AttributionConfidence::Exact,
            dimensions,
        })
        .unwrap()
    }

    fn accept_row(log: &TransparencyLogAdapter, pid: u32, task: u8) {
        let id = ulid_string(&tid(task));
        insert(
            log,
            FrameKind::TelemetryEvent,
            pid,
            &format!("maos.task/{id}"),
            &format!("task.{id}:accepted"),
            br#"{"spirit_id":"spirit-a"}"#,
        );
    }

    fn terminal_row(log: &TransparencyLogAdapter, pid: u32, task: u8) {
        let id = ulid_string(&tid(task));
        insert(
            log,
            FrameKind::TelemetryEvent,
            pid,
            &format!("maos.task/{id}"),
            &format!("task.{id}:failed"),
            br#"{"state":"failed"}"#,
        );
    }

    fn real_task(log: &TransparencyLogAdapter, pid: u32, task: u8) {
        accept_row(log, pid, task);
        insert(
            log,
            FrameKind::InferenceCall,
            pid,
            "c",
            "infer:default->openai:gpt-test",
            b"PROMPT-SECRET",
        );
        insert(
            log,
            FrameKind::CostAttribution,
            pid,
            "c",
            "cost",
            &cost_payload(pid),
        );
        insert(
            log,
            FrameKind::McpInvocation,
            pid,
            "c",
            "mcp:files/read",
            b"ARGS-SECRET",
        );
        terminal_row(log, pid, task);
    }

    fn now() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos() as u64
    }

    fn resolver() -> Arc<dyn Fn(&str) -> Option<u32> + Send + Sync> {
        Arc::new(|_| None)
    }

    #[test]
    fn real_log_ack_restart_and_replaced_log_identity() {
        let dir = TempDir::new("real");
        let db = dir.path().join("audit.sqlite");
        let log = Arc::new(TransparencyLogAdapter::open(&db, 1).unwrap());
        real_task(&log, 7, 1);
        let source = IacAuditSource::new(Arc::clone(&log), resolver());
        assert_eq!(source.high_water().unwrap(), 5);

        let journal: RefCell<Vec<JournalEvent>> = RefCell::default();
        let sink = |event: &JournalEvent| -> Result<(), String> {
            journal.borrow_mut().push(event.clone());
            Ok(())
        };
        let store = CursorStore::at(db.with_file_name("cursor"), "https://collector.example");
        let mut p = Projector::open(store.clone(), &source, Limits::default(), &sink, 1).unwrap();
        let poll = p.poll(&source, &sink, now()).unwrap();
        assert_eq!(poll.batches.len(), 1);
        let batch = &poll.batches[0];
        assert_eq!(batch.window.spirit_name, "spirit-a");
        assert_eq!(batch.rows.len(), 3);
        let projection = batch.project().unwrap();
        assert_eq!(projection.traces.len(), 1);
        assert_eq!(projection.traces[0].spans.len(), 3);
        assert!(projection.traces[0].usage_reconciled());
        // Not acknowledged: no cursor file on the real disk.
        assert!(!store.path().exists());

        p.acknowledge(batch.seq).unwrap();
        let live_last = source.high_water().unwrap();
        assert_eq!(p.committed().insertion_id, live_last);
        assert!(store.path().exists());
        drop(p);

        // Restart over the same log: no re-send; new work after the cursor is read.
        let mut q = Projector::open(store.clone(), &source, Limits::default(), &sink, 1).unwrap();
        assert!(q.poll(&source, &sink, now()).unwrap().batches.is_empty());
        real_task(&log, 8, 2);
        let next = q.poll(&source, &sink, now()).unwrap();
        assert_eq!(next.batches.len(), 1);
        assert_eq!(next.batches[0].window.task_id, tid(2));
        assert!(journal.borrow().is_empty());
        drop(q);

        // A replaced log at the same path (different frame ids) is detected and replayed.
        drop(source);
        drop(log);
        for suffix in ["", "-wal", "-shm"] {
            let mut name = db.clone().into_os_string();
            name.push(suffix);
            let _ = std::fs::remove_file(name);
        }
        let fresh = Arc::new(TransparencyLogAdapter::open(&db, 2).unwrap());
        real_task(&fresh, 7, 1);
        real_task(&fresh, 7, 3);
        let source = IacAuditSource::new(Arc::clone(&fresh), resolver());
        let mut r = Projector::open(store, &source, Limits::default(), &sink, 2).unwrap();
        assert_eq!(r.committed(), Position::START);
        assert_eq!(
            journal
                .borrow()
                .iter()
                .map(|e| e.intent)
                .collect::<Vec<_>>(),
            ["otel.cursor.reset"]
        );
        assert_eq!(r.poll(&source, &sink, now()).unwrap().batches.len(), 2);
    }

    #[test]
    fn real_log_pages_and_hang_do_not_skip_an_earlier_task() {
        let dir = TempDir::new("real-hang");
        let db = dir.path().join("audit.sqlite");
        let log = Arc::new(TransparencyLogAdapter::open(&db, 1).unwrap());
        accept_row(&log, 1, 1); // hangs
        real_task(&log, 2, 2);
        let source = IacAuditSource::new(Arc::clone(&log), resolver());
        let sink = |_: &JournalEvent| -> Result<(), String> { Ok(()) };
        let store = CursorStore::at(db.with_file_name("cursor"), "https://collector.example");
        let limits = Limits {
            page_rows: 2,
            ..Limits::default()
        };
        let mut p = Projector::open(store.clone(), &source, limits, &sink, 1).unwrap();
        let mut batches = Vec::new();
        for _ in 0..10 {
            let poll = p.poll(&source, &sink, now()).unwrap();
            batches.extend(poll.batches);
            if poll.caught_up {
                break;
            }
        }
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].window.task_id, tid(2));
        let acked_end = batches[0].end_insertion_id;
        p.acknowledge(batches[0].seq).unwrap();
        assert_eq!(p.committed(), Position::START);
        let LoadedState::Valid(state) = store.load_state() else {
            panic!("the acknowledged task above the pinned cursor must be persisted");
        };
        assert_eq!(
            state.position,
            Position::START,
            "task 1 still pins the cursor"
        );
        let recorded: Vec<([u8; 16], i64)> = state
            .acked
            .iter()
            .map(|entry| (entry.task_id, entry.end_insertion_id))
            .collect();
        assert_eq!(recorded, [(tid(2), acked_end)]);
        terminal_row(&log, 1, 1);
        let poll = p.poll(&source, &sink, now()).unwrap();
        assert_eq!(poll.batches[0].window.task_id, tid(1));
        p.acknowledge(poll.batches[0].seq).unwrap();
        assert_eq!(p.committed().insertion_id, source.high_water().unwrap());
    }

    use maos_telemetry::durable_projection::HaltFacts;

    fn raise_payload(halt_id: &str, threshold: Option<f64>) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "halt_id": halt_id,
            "tag": "claim.vulnerability",
            "value": 0.75,
            "threshold": threshold,
            "policy_id": "on_value_above",
            "derived_from": "wm.scalar.lineage-marker"
        }))
        .unwrap()
    }

    fn halt_row(
        log: &TransparencyLogAdapter,
        pid: u32,
        (from, to): (&str, &str),
        intent: &str,
        payload: &[u8],
    ) {
        let _ = log.insert_frame_event_with_sender(
            FrameKind::EpistemicHalt,
            pid,
            from,
            to,
            None,
            intent,
            payload,
            FrameOrigin::Kernel,
        );
    }

    #[test]
    fn only_a_kernel_halt_raise_is_a_halt_fact_and_every_other_kind_three_row_is_not() {
        let dir = TempDir::new("halt-reader");
        let db = dir.path().join("audit.sqlite");
        let log = Arc::new(TransparencyLogAdapter::open(&db, 1).unwrap());
        let none = ("", "");
        // 1, 2: raises, with and without a threshold.
        halt_row(
            &log,
            7,
            none,
            "claim.vulnerability",
            &raise_payload("h1", Some(0.5)),
        );
        halt_row(
            &log,
            7,
            none,
            "claim.vulnerability",
            &raise_payload("h2", None),
        );
        // 3: a receipt (`terminal_state`); 4: a termination marker (empty payload).
        halt_row(
            &log,
            7,
            none,
            "accepted-halt",
            br#"{"halt_id":"h1","terminal_state":"Terminated","resolution_kind":"x"}"#,
        );
        halt_row(&log, 7, none, "accepted-halt", b"");
        // 5: the carry row repeats the raise plus the carry fields.
        let mut carried: serde_json::Value =
            serde_json::from_slice(&raise_payload("h1", Some(0.5))).unwrap();
        carried["spirit_id"] = "spirit-a".into();
        carried["from_boot"] = 1.into();
        // A real carry row is journaled with a correlation id and origin `Kernel`.
        let _ = log.insert_frame_event_with_correlation(
            FrameKind::EpistemicHalt,
            8,
            None,
            "halt-carry:h1",
            "halt.carried",
            carried.to_string().as_bytes(),
            FrameOrigin::Kernel,
        );
        // 6: a frame a Spirit routed carries a sender and an addressee.
        halt_row(
            &log,
            7,
            ("spirit-a", "spirit-b"),
            "routed",
            &raise_payload("h6", Some(0.5)),
        );
        // 7..9: kernel rows that cannot be read as a raise; 10: no `halt_id` at all.
        halt_row(&log, 7, none, "x", b"not json");
        halt_row(&log, 7, none, "x", br#"{"halt_id":""}"#);
        halt_row(&log, 7, none, "x", br#"{"halt_id":"h9","value":"loud"}"#);
        halt_row(&log, 7, none, "x", br#"{"note":"no halt id"}"#);

        let source = IacAuditSource::new(Arc::clone(&log), resolver());
        let facts: Vec<RowFact> = source
            .read_after(0, 100)
            .unwrap()
            .into_iter()
            .map(|row| row.fact)
            .collect();
        let raise = |halt_id: &str, threshold| {
            RowFact::Halt(HaltFacts {
                halt_id: halt_id.into(),
                tag: "claim.vulnerability".into(),
                policy_id: "on_value_above".into(),
                value: 0.75,
                threshold,
            })
        };
        assert_eq!(
            facts,
            vec![
                raise("h1", Some(0.5)),
                raise("h2", None),
                RowFact::Other,
                RowFact::Other,
                RowFact::Other,
                RowFact::Other,
                RowFact::Malformed,
                RowFact::Malformed,
                RowFact::Malformed,
                RowFact::Other,
            ]
        );
    }

    /// The raise's intent is the tag the Spirit supplied, so a raise tagged `halt.carried` is
    /// still a raise. Fails for the bug: the carry row recognised by its intent, which hides a
    /// Spirit's own halt from the projection. The carry row (correlation id) is still not one.
    #[test]
    fn a_raise_tagged_halt_carried_is_projected_and_the_carry_row_is_not() {
        let dir = TempDir::new("halt-tag");
        let db = dir.path().join("audit.sqlite");
        let log = Arc::new(TransparencyLogAdapter::open(&db, 1).unwrap());
        let _ = log.insert_frame_event_with_sender(
            FrameKind::EpistemicHalt,
            7,
            "",
            "",
            None,
            "halt.carried",
            &raise_payload("h1", Some(0.5)),
            FrameOrigin::SpiritAuto,
        );
        let _ = log.insert_frame_event_with_correlation(
            FrameKind::EpistemicHalt,
            8,
            None,
            "halt-carry:h1",
            "halt.carried",
            &raise_payload("h1", Some(0.5)),
            FrameOrigin::Kernel,
        );
        let source = IacAuditSource::new(Arc::clone(&log), resolver());
        let facts: Vec<RowFact> = source
            .read_after(0, 100)
            .unwrap()
            .into_iter()
            .map(|row| row.fact)
            .collect();
        assert_eq!(
            facts,
            vec![
                RowFact::Halt(HaltFacts {
                    halt_id: "h1".into(),
                    tag: "claim.vulnerability".into(),
                    policy_id: "on_value_above".into(),
                    value: 0.75,
                    threshold: Some(0.5),
                }),
                RowFact::Other,
            ]
        );
    }

    #[test]
    fn a_halt_raise_joins_the_batch_of_its_task_and_an_unreadable_kind_three_row_is_counted() {
        let dir = TempDir::new("halt-batch");
        let db = dir.path().join("audit.sqlite");
        let log = Arc::new(TransparencyLogAdapter::open(&db, 1).unwrap());
        accept_row(&log, 7, 1);
        halt_row(
            &log,
            7,
            ("", ""),
            "claim.vulnerability",
            &raise_payload("h1", Some(0.5)),
        );
        halt_row(&log, 7, ("", ""), "x", b"not json");
        halt_row(
            &log,
            7,
            ("", ""),
            "accepted-halt",
            br#"{"halt_id":"h1","terminal_state":"Terminated"}"#,
        );
        terminal_row(&log, 7, 1);

        let source = IacAuditSource::new(Arc::clone(&log), resolver());
        let journal: RefCell<Vec<JournalEvent>> = RefCell::default();
        let sink = |event: &JournalEvent| -> Result<(), String> {
            journal.borrow_mut().push(event.clone());
            Ok(())
        };
        let store = CursorStore::at(db.with_file_name("cursor"), "https://collector.example");
        let mut p = Projector::open(store, &source, Limits::default(), &sink, 1).unwrap();
        let poll = p.poll(&source, &sink, now()).unwrap();
        assert_eq!(poll.batches.len(), 1);
        let batch = &poll.batches[0];
        assert_eq!(
            batch.rows.len(),
            1,
            "the receipt and the unreadable row are not rows"
        );
        assert!(matches!(batch.rows[0].body, RowBody::Halt(_)));
        assert_eq!(p.counters().malformed_rows, 1);
        assert!(journal.borrow().is_empty());

        let projection = batch.project().unwrap();
        let names: Vec<_> = projection.traces[0]
            .spans
            .iter()
            .map(|span| span.name.as_str())
            .collect();
        assert_eq!(names, ["invoke_agent spirit-a", "maos.halt"]);
        let halt = &projection.traces[0].spans[1];
        assert_eq!(halt.trace_id, batch.rows[0].frame_id);
    }
}

#[test]
fn a_non_retryable_refusal_parks_one_batch_visibly_without_growing_pending_state() {
    let dir = TempDir::new("park");
    let source = Memory::with(one_task());
    let journal = Journaled::default();
    let mut p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    let b = poll(&mut p, &source, &journal, 200);
    assert_eq!(p.unacked(), 1);
    let sink = |event: &JournalEvent| -> Result<(), String> {
        journal.0.borrow_mut().push(event.clone());
        Ok(())
    };
    assert!(p.park(b[0].seq, &sink, "http_400").unwrap());
    assert_eq!(p.unacked(), 0);
    assert_eq!(p.counters().parked_batches, 1);
    assert_eq!(journal.intents(), ["otel.batch.parked"]);
    assert_eq!(
        p.committed().insertion_id,
        4,
        "released only after the journal row"
    );

    // A failing journal releases nothing.
    let source = Memory::with(one_task());
    let dir = TempDir::new("park-fail");
    let mut p = open(
        dir.path(),
        &source,
        Limits::default(),
        &Journaled::default(),
    )
    .unwrap();
    let b = poll(&mut p, &source, &Journaled::default(), 200);
    let failing = |_: &JournalEvent| -> Result<(), String> { Err("journal down".into()) };
    assert!(p.park(b[0].seq, &failing, "http_400").is_err());
    assert_eq!(
        p.pending_parks(),
        1,
        "the park is remembered, not forgotten"
    );
    assert_eq!(p.unacked(), 1);
    assert_eq!(p.committed(), Position::START);
}

// ---------------------------------------------------------------------------------------------
// A failed park is retried (M1), the floor decides without the cursor file (L4), a clock step
// drops no attached row (L5)
// ---------------------------------------------------------------------------------------------

fn reason_of(event: &JournalEvent) -> Option<&str> {
    event
        .fields
        .iter()
        .find(|(key, _)| *key == "reason")
        .map(|(_, value)| value.as_str())
}

/// Bug guarded: a park whose journal write failed left the unit in flight for the life of
/// the process (nothing nacked it, `poll` offers only ready units), so the cursor never
/// passed it. Now the next poll journals the row, releases the batch and does NOT offer it for
/// export again (a `partial_rejection` must never be re-sent).
#[test]
fn a_park_whose_journal_failed_once_is_retried_by_the_next_poll_and_journaled_once() {
    let dir = TempDir::new("park-retry");
    let source = Memory::with(one_task());
    let journal = Journaled::default();
    let mut p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    let b = poll(&mut p, &source, &journal, 200);
    assert_eq!(b.len(), 1);

    let failures = std::cell::Cell::new(1_u32);
    let sink = |event: &JournalEvent| -> Result<(), String> {
        if failures.get() > 0 {
            failures.set(failures.get() - 1);
            return Err("journal down".into());
        }
        journal.0.borrow_mut().push(event.clone());
        Ok(())
    };
    assert!(p.park(b[0].seq, &sink, "partial_rejection").is_err());
    assert_eq!(p.pending_parks(), 1);
    assert_eq!(p.unacked(), 1);
    assert_eq!(p.counters().parked_batches, 0);
    assert_eq!(p.committed(), Position::START);
    assert!(journal.intents().is_empty());

    // A nack (a caller that does not know) must not make the batch exportable again.
    p.nack(b[0].seq);

    let next = p.poll(&source, &sink, 300).unwrap();
    assert!(next.batches.is_empty(), "the batch is never offered again");
    assert_eq!(p.pending_parks(), 0);
    assert_eq!(p.unacked(), 0);
    assert_eq!(p.counters().parked_batches, 1);
    assert_eq!(p.committed().insertion_id, 4, "the cursor passes it");
    assert_eq!(journal.intents(), ["otel.batch.parked"]);
    assert_eq!(reason_of(&journal.0.borrow()[0]), Some("partial_rejection"));

    // Later polls neither re-journal nor re-offer it.
    assert!(p.poll(&source, &sink, 400).unwrap().batches.is_empty());
    assert_eq!(journal.intents().len(), 1);
    assert_eq!(p.counters().parked_batches, 1);
}

/// A journal that keeps failing: the entry stays (bounded by the unacknowledged batches), the
/// cursor does not pass the parked batch, and a task behind it still exports.
#[test]
fn a_park_that_keeps_failing_stays_pending_and_other_tasks_still_export() {
    let dir = TempDir::new("park-stuck");
    let source = Memory::with(vec![
        accept(1, 7, 100, 1),
        end(2, 7, 110, 1),
        accept(3, 8, 120, 2),
        end(4, 8, 130, 2),
    ]);
    let journal = Journaled::default();
    let mut p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    let b = poll(&mut p, &source, &journal, 200);
    assert_eq!(b.len(), 2);
    let failing = |_: &JournalEvent| -> Result<(), String> { Err("journal down".into()) };

    assert!(p.park(b[0].seq, &failing, "http_400").is_err());
    // The second task is acknowledged normally while the first park is pending.
    assert!(p.acknowledge(b[1].seq).unwrap());

    for now in [300, 400, 500] {
        let next = p.poll(&source, &failing, now).unwrap();
        assert!(
            next.batches.is_empty(),
            "the parked batch is not re-offered"
        );
        assert_eq!(p.pending_parks(), 1, "the entry stays");
        assert_eq!(p.unacked(), 1);
        assert_eq!(p.committed().insertion_id, 0, "the cursor does not pass it");
        assert_eq!(p.counters().parked_batches, 0);
    }

    // A new task behind it is still read and handed out.
    source.push(vec![accept(5, 9, 140, 3), end(6, 9, 150, 3)]);
    let next = p.poll(&source, &failing, 600).unwrap();
    assert_eq!(next.batches.len(), 1);
    assert_eq!(next.batches[0].window.task_id, tid(3));

    // The journal comes back: the park completes and the cursor passes the whole range.
    let ok = |event: &JournalEvent| -> Result<(), String> {
        journal.0.borrow_mut().push(event.clone());
        Ok(())
    };
    assert!(p.acknowledge(next.batches[0].seq).unwrap());
    p.poll(&source, &ok, 700).unwrap();
    assert_eq!(p.pending_parks(), 0);
    assert_eq!(journal.intents(), ["otel.batch.parked"]);
    assert_eq!(p.committed().insertion_id, 6);
}

/// Bug guarded (L4): the floor decision waited for the timer to be written to the cursor
/// file, so with an unwritable cursor the floor never lapsed and audit rotation was held for
/// as long as the file stayed unwritable. The decision comes from the in-memory timer.
#[test]
fn the_floor_lapses_while_the_cursor_file_cannot_be_written() {
    let dir = TempDir::new("floor-unwritable");
    let source = Memory::with(vec![infer(1, 9, 1), infer(2, 9, 2)]);
    let journal = Journaled::default();
    let sink = |event: &JournalEvent| -> Result<(), String> {
        journal.0.borrow_mut().push(event.clone());
        Ok(())
    };
    let limits = Limits {
        floor_lapse_ns: 1_000,
        ..Limits::default()
    };
    let failing = CursorStore::at(dir.path().join("cursor"), "https://collector.example:4318")
        .with_rename(std::sync::Arc::new(|_, _| {
            Err(std::io::Error::other("injected rename failure"))
        }));
    let mut p = Projector::open(failing, &source, limits, &sink, 1).unwrap();

    assert_eq!(
        p.rotation_floor(&source, &sink, 10).unwrap(),
        FloorDecision::Hold { through: 0 }
    );
    assert_eq!(
        p.rotation_floor(&source, &sink, 500).unwrap(),
        FloorDecision::Hold { through: 0 }
    );
    let lapsed = p.rotation_floor(&source, &sink, 1_500).unwrap();
    assert!(matches!(lapsed, FloorDecision::Lapsed { .. }), "{lapsed:?}");
    assert_eq!(lapsed.external_floor(), i64::MAX);
    assert_eq!(journal.intents(), ["otel.floor.lapsed"]);
    assert_eq!(p.counters().floor_lapses, 1);
    p.rotation_floor(&source, &sink, 1_600).unwrap();
    assert_eq!(journal.intents(), ["otel.floor.lapsed"], "journaled once");
    assert!(
        p.counters().floor_timer_write_failures >= 1,
        "the refused writes are counted, not hidden"
    );
    assert_eq!(
        store(dir.path()).load(),
        Loaded::Absent,
        "nothing was written"
    );
}

/// Bug guarded (L5): a backwards clock step during a task made a row's timestamp precede the
/// accept row's; the projection re-checked `start <= ts <= end` and silently dropped the
/// attached row, removing its span and breaking the token equality. Membership is the
/// batch's (insertion order), whatever the timestamps say.
#[test]
fn a_backwards_clock_step_drops_no_attached_row_and_the_token_sums_still_match() {
    let dir = TempDir::new("clock-step");
    // Accept at 1_000; the clock then steps back: call at 900, cost at 901; end at 1_100.
    let source = Memory::with(vec![
        accept(1, 7, 1_000, 1),
        infer(2, 7, 900),
        cost(3, 7, 901),
        infer(4, 7, 902),
        cost(5, 7, 903),
        end(6, 7, 1_100, 1),
    ]);
    let journal = Journaled::default();
    let mut p = open(dir.path(), &source, Limits::default(), &journal).unwrap();
    let b = poll(&mut p, &source, &journal, 2_000);
    assert_eq!(b.len(), 1);
    assert_eq!(b[0].rows.len(), 4);

    let projection = b[0].project().unwrap();
    assert_eq!(
        projection.unattributed_rows, 0,
        "no attached row is counted unattributed"
    );
    let trace = &projection.traces[0];
    let chats = trace
        .spans
        .iter()
        .filter(|span| span.name.starts_with("chat"))
        .count();
    assert_eq!(chats, 2, "both calls keep their span");
    assert_eq!(trace.cost_frame_totals.input, 20);
    assert_eq!(trace.cost_frame_totals.output, 10);
    assert!(
        trace.usage_reconciled(),
        "span usage equals the cost frames"
    );
}
