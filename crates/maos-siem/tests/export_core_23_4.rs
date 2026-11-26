#![cfg(not(feature = "siem-fault-inject"))]
#![forbid(unsafe_code)]

//! Story 23-4 — the export core under a sink-agnostic recording sink: the durable cursor, the
//! gap rule of D-23-4-06 A, the reset rule, the cursor failure modes and the unknown backlog.
//! Every test drives the runtime entry point (`run_tick_live` over the live log), so the same
//! code the TLS sink runs is exercised without a network. The file sink (`MAOS_SIEM_FILE`) is
//! NOT an export-core client (it keeps the pre-story simple append; the later story
//! `later-siem-file-sink-durability` revisits it).

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use maos_domain::invariants::i3::FrameOrigin;
use maos_kernel_core::iac::transparency_log::{FrameKind, TransparencyLogAdapter};
use maos_siem::cursor::CursorStore;
use maos_siem::export::{
    run_tick_live, BatchSink, Frame, IdleGuard, SinkFailure, Tick, TickFailure,
};
use tempfile::TempDir;

fn seed(db: &Path, count: usize) {
    let tl = TransparencyLogAdapter::open(db, 1).expect("open log");
    for n in 0..count {
        tl.insert_frame_event(
            FrameKind::CapabilityInvocation,
            1,
            None,
            "test.capability.invoke",
            format!("row {n}").as_bytes(),
            FrameOrigin::Kernel,
        );
    }
}

fn raw(db: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open(db).expect("raw connection")
}

/// Acknowledges every batch (recording the insertion ids), or refuses with a fixed code while
/// `refuse` is set.
struct RecordingSink {
    sent: Arc<Mutex<Vec<i64>>>,
    refuse: Arc<Mutex<Option<&'static str>>>,
}

impl BatchSink for RecordingSink {
    fn identity(&self) -> String {
        "test:recording".to_owned()
    }

    fn deliver(&mut self, frames: &[Frame]) -> Result<(), SinkFailure> {
        if let Some(code) = *self.refuse.lock().unwrap() {
            return Err(SinkFailure::new(code));
        }
        self.sent
            .lock()
            .unwrap()
            .extend(frames.iter().map(|frame| frame.insertion_id));
        Ok(())
    }
}

struct Rig {
    _dir: TempDir,
    db: PathBuf,
    sent: Arc<Mutex<Vec<i64>>>,
    refuse: Arc<Mutex<Option<&'static str>>>,
    journal: Mutex<Vec<(String, serde_json::Value)>>,
}

impl Rig {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        Self {
            db: dir.path().join("audit.sqlite"),
            _dir: dir,
            sent: Arc::default(),
            refuse: Arc::default(),
            journal: Mutex::default(),
        }
    }

    fn sink(&self) -> RecordingSink {
        RecordingSink {
            sent: Arc::clone(&self.sent),
            refuse: Arc::clone(&self.refuse),
        }
    }

    fn store(&self) -> CursorStore {
        CursorStore::beside(&self.db, &self.sink().identity())
    }

    fn tick_with(
        &self,
        journal: &dyn Fn(&str, serde_json::Value) -> Result<(), String>,
    ) -> Result<Tick, TickFailure> {
        run_tick_live(
            &self.db,
            &self.store(),
            &mut self.sink(),
            journal,
            &AtomicBool::new(false),
            &IdleGuard::default(),
        )
    }

    fn tick(&self) -> Result<Tick, TickFailure> {
        self.tick_with(&|intent, payload| {
            self.journal
                .lock()
                .unwrap()
                .push((intent.to_owned(), payload));
            Ok(())
        })
    }

    fn sent(&self) -> usize {
        self.sent.lock().unwrap().len()
    }
}

#[test]
fn the_cursor_resumes_after_a_restart_and_every_row_is_sent_once() {
    let rig = Rig::new();
    seed(&rig.db, 3);
    assert_eq!(rig.tick().unwrap().delivered, 3);
    assert_eq!(
        rig.tick().unwrap().delivered,
        0,
        "nothing new: nothing re-sent"
    );
    seed(&rig.db, 2);
    assert_eq!(rig.tick().unwrap().delivered, 2);
    let sent = rig.sent.lock().unwrap().clone();
    let mut unique = sent.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(sent.len(), 5);
    assert_eq!(unique.len(), 5, "every row exactly once: {sent:?}");
    assert!(rig.journal.lock().unwrap().is_empty());
}

#[test]
fn a_refusing_sink_keeps_the_cursor_and_reports_the_rows_after_it() {
    let rig = Rig::new();
    seed(&rig.db, 3);
    assert_eq!(rig.tick().unwrap().delivered, 3);
    seed(&rig.db, 2);
    *rig.refuse.lock().unwrap() = Some("siem_sink_timeout");
    let failure = rig.tick().expect_err("sink down");
    assert_eq!(failure.code(), "siem_sink_timeout");
    assert_eq!(failure.buffered(), Some(2));
    *rig.refuse.lock().unwrap() = None;
    assert_eq!(
        rig.tick().unwrap().delivered,
        2,
        "delivered once the sink returns"
    );
}

// The adapter's schema already carries `transparency_log_segments`; the tests insert registry rows.

#[test]
fn an_expired_segment_that_held_unsent_rows_journals_exactly_one_gap() {
    let rig = Rig::new();
    seed(&rig.db, 5);
    // Rows 1..=2 were rotated into segment 1, and the segment expired before they were sent.
    raw(&rig.db)
        .execute_batch(
            "DELETE FROM transparency_log WHERE rowid <= 2; \
             INSERT INTO transparency_log_segments VALUES (1, 0, 1, 2, 2, 1, 2, 'a', NULL, 3, 9);",
        )
        .unwrap();
    let tick = rig.tick().unwrap();
    assert_eq!(tick.delivered, 3, "the retained rows are delivered");
    let journal = rig.journal.lock().unwrap().clone();
    assert_eq!(journal.len(), 1, "exactly one siem.gap row");
    assert_eq!(journal[0].0, "siem.gap");
    let payload = &journal[0].1;
    assert_eq!(
        (
            payload["from"].as_i64(),
            payload["to"].as_i64(),
            payload["segment_seq"].as_i64()
        ),
        (Some(1), Some(2), Some(1)),
        "ids and segment sequence"
    );
    assert_eq!(
        payload["sink"].as_str().map(str::len),
        Some(64),
        "full sink hash, no row payload"
    );
    assert!(tick.notes.iter().any(|note| note.starts_with("siem_gap")));

    seed(&rig.db, 1);
    assert_eq!(rig.tick().unwrap().delivered, 1);
    assert_eq!(
        rig.journal.lock().unwrap().len(),
        1,
        "the gap is journaled once"
    );
}

#[test]
fn a_registered_segment_missing_at_read_time_is_a_tick_error_never_a_gap() {
    let rig = Rig::new();
    seed(&rig.db, 3);
    raw(&rig.db)
        .execute_batch(
            "INSERT INTO transparency_log_segments VALUES (1, 0, 1, 2, 2, 1, 2, 'a', NULL, 3, NULL);",
        )
        .unwrap();
    let failure = rig.tick().expect_err("the sealed segment file is absent");
    assert_eq!(failure.code(), "siem_source_unavailable");
    assert!(rig.journal.lock().unwrap().is_empty(), "no gap is invented");
    assert_eq!(rig.sent(), 0);
}

/// Expiry need not remove a prefix: a held segment 1 stays while segment 2 expires. The rows
/// of segment 1 are delivered BEFORE the cursor may pass segment 2's gap, and the gap is
/// journaled at that point (not before).
#[test]
fn retained_rows_below_an_expired_range_are_delivered_before_its_gap_is_journaled() {
    let rig = Rig::new();
    seed(&rig.db, 6);
    // Rows 3 and 4 were in segment 2, which expired; 1-2 (held) and 5-6 are still readable.
    raw(&rig.db)
        .execute_batch(
            "DELETE FROM transparency_log WHERE rowid IN (3, 4); \
             INSERT INTO transparency_log_segments VALUES (2, 2, 3, 4, 2, 1, 2, 'b', NULL, 3, 9);",
        )
        .unwrap();
    let at_gap = Mutex::new(Vec::new());
    let tick = rig
        .tick_with(&|intent, payload| {
            at_gap
                .lock()
                .unwrap()
                .push((intent.to_owned(), rig.sent(), payload));
            Ok(())
        })
        .unwrap();
    assert_eq!(tick.delivered, 4, "every retained row is delivered");
    let at = at_gap.lock().unwrap().clone();
    assert_eq!(at.len(), 1);
    assert_eq!(at[0].0, "siem.gap");
    assert_eq!(
        at[0].1, 2,
        "rows 1-2 were already sent when the gap was journaled"
    );
    assert_eq!(
        (at[0].2["from"].as_i64(), at[0].2["to"].as_i64()),
        (Some(3), Some(4))
    );
    assert_eq!(rig.sent(), 4);
}

/// A cursor parked after a gap names no row; it is trusted only while an expired segment still
/// ends at it. A restored registry removes that evidence: reset, resend, never silent.
#[test]
fn a_gap_cursor_whose_expiry_evidence_is_gone_resets() {
    let rig = Rig::new();
    seed(&rig.db, 4);
    raw(&rig.db)
        .execute_batch(
            "DELETE FROM transparency_log WHERE rowid <= 2; \
             INSERT INTO transparency_log_segments VALUES (1, 0, 1, 2, 2, 1, 2, 'a', NULL, 3, 9);",
        )
        .unwrap();
    assert_eq!(rig.tick().unwrap().delivered, 2);
    // Restore: the registry no longer shows segment 1 as expired (and the rows are back).
    raw(&rig.db)
        .execute_batch("DELETE FROM transparency_log_segments;")
        .unwrap();
    let path = rig.store().path().to_path_buf();
    let mut value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    value["insertion_id"] = serde_json::json!(2);
    value["frame_id"] = serde_json::Value::Null;
    std::fs::write(&path, value.to_string()).unwrap();
    let tick = rig.tick().unwrap();
    let journal = rig.journal.lock().unwrap().clone();
    assert_eq!(journal.last().unwrap().0, "siem.cursor.reset");
    assert_eq!(
        journal.last().unwrap().1["reason"],
        "siem_cursor_gap_evidence_lost"
    );
    assert_eq!(tick.delivered, 2, "the retained rows are re-sent");
}

/// A cursor file that cannot be read (here: a directory stands where it should be) is a tick
/// error with the cursor kept, never a reset that re-sends the whole log.
#[test]
fn an_unreadable_cursor_file_is_a_tick_error_not_a_reset() {
    let rig = Rig::new();
    seed(&rig.db, 3);
    std::fs::create_dir(rig.store().path()).unwrap();
    let failure = rig.tick().expect_err("cursor unreadable");
    assert_eq!(failure.code(), "siem_cursor_io");
    assert!(
        rig.journal.lock().unwrap().is_empty(),
        "nothing was reset or journaled"
    );
    assert_eq!(rig.sent(), 0, "nothing was re-sent");
}

/// A blocked cursor temp file fails every tick; the journal payload is identical each time
/// (so the writer's dedupe leaves one row), and no tick delivers anything it could not record.
#[test]
fn a_blocked_cursor_write_journals_the_same_gap_payload_every_attempt() {
    let rig = Rig::new();
    seed(&rig.db, 3);
    raw(&rig.db)
        .execute_batch(
            "DELETE FROM transparency_log WHERE rowid <= 1; \
             INSERT INTO transparency_log_segments VALUES (1, 0, 1, 1, 1, 1, 2, 'a', NULL, 3, 9);",
        )
        .unwrap();
    let mut temp = rig.store().path().as_os_str().to_owned();
    temp.push(".tmp");
    std::fs::create_dir(PathBuf::from(temp)).unwrap();
    for _ in 0..3 {
        let failure = rig.tick().expect_err("cursor write blocked");
        assert_eq!(failure.code(), "siem_cursor_io");
        assert!(
            failure
                .tick
                .notes
                .iter()
                .any(|note| note.starts_with("siem_gap")),
            "the typed gap line travels with the cursor failure: {:?}",
            failure.tick.notes
        );
    }
    let journal = rig.journal.lock().unwrap().clone();
    assert_eq!(journal.len(), 3);
    assert!(
        journal.iter().all(|entry| entry == &journal[0]),
        "{journal:?}"
    );
    assert_eq!(
        rig.sent(),
        0,
        "nothing was delivered past an unrecordable gap"
    );
}

/// When the sink refuses a batch AND the log can no longer be read to count what remains, the
/// backlog is UNKNOWN (`None`), never reported as 0.
#[test]
fn an_unreadable_log_after_a_sink_failure_reports_an_unknown_backlog_not_zero() {
    struct RemovesTheSource(PathBuf);
    impl BatchSink for RemovesTheSource {
        fn identity(&self) -> String {
            "test:removes-the-source".to_owned()
        }
        fn deliver(&mut self, _: &[Frame]) -> Result<(), SinkFailure> {
            // The live log, its WAL and its index files all vanish: nothing can be counted.
            for suffix in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", self.0.display()));
            }
            Err(SinkFailure::new("siem_sink_timeout"))
        }
    }
    let rig = Rig::new();
    seed(&rig.db, 2);
    let mut sink = RemovesTheSource(rig.db.clone());
    let store = CursorStore::beside(&rig.db, &sink.identity());
    let failure = run_tick_live(
        &rig.db,
        &store,
        &mut sink,
        &|_, _| Ok(()),
        &AtomicBool::new(false),
        &IdleGuard::default(),
    )
    .expect_err("the sink refuses");
    assert_eq!(failure.code(), "siem_sink_timeout");
    assert_eq!(failure.buffered(), None, "unknown, not zero");
}

#[test]
fn a_refused_sink_reports_the_exact_backlog_even_above_five_thousand() {
    let rig = Rig::new();
    seed(&rig.db, 0);
    raw(&rig.db)
        .execute_batch(
            "WITH RECURSIVE ids(n) AS (VALUES(1) UNION ALL SELECT n + 1 FROM ids WHERE n < 5201) \
             INSERT INTO transparency_log (frame_id,timestamp_ns,spirit_pid,boot_nonce, \
             kind,intent,payload_redacted,origin) \
             SELECT randomblob(16),n,1,1,4,'backlog.row',X'',0 FROM ids; \
             DELETE FROM transparency_log WHERE rowid = 5;",
        )
        .unwrap();
    *rig.refuse.lock().unwrap() = Some("siem_sink_timeout");
    let failure = rig.tick().expect_err("collector down");
    assert_eq!(failure.buffered(), Some(5_200));
    assert!(!rig.store().path().exists());
}

/// The gap and reset transitions are DECIDED under the read transaction but EXECUTED after it
/// ended. The journal callback (what the daemon runs as an audit write while rotation may be
/// checkpointing) runs `PRAGMA wal_checkpoint(TRUNCATE)` itself: it can only complete
/// (busy = 0) when the exporter holds no WAL reader at that moment. Live adapter, live runtime
/// entry point.
#[test]
fn gap_and_reset_transitions_hold_no_wal_reader_while_they_journal() {
    for case in ["gap", "reset"] {
        let rig = Rig::new();
        let tl = TransparencyLogAdapter::open(&rig.db, 1).expect("live adapter");
        for n in 0..5 {
            tl.insert_frame_event(
                FrameKind::CapabilityInvocation,
                1,
                None,
                "test.capability.invoke",
                format!("row {n}").as_bytes(),
                FrameOrigin::Kernel,
            );
        }
        let store = rig.store();
        if case == "gap" {
            raw(&rig.db)
                .execute_batch(
                    "DELETE FROM transparency_log WHERE rowid <= 2; \
                     INSERT INTO transparency_log_segments VALUES (1, 0, 1, 2, 2, 1, 2, 'a', NULL, 3, 9);",
                )
                .unwrap();
        } else {
            std::fs::write(store.path(), "not a cursor").unwrap();
        }
        let seen = Mutex::new(Vec::new());
        let db = rig.db.clone();
        rig.tick_with(&|intent, _payload| {
            let busy: i64 = raw(&db)
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
                .unwrap();
            seen.lock().unwrap().push((intent.to_owned(), busy));
            Ok(())
        })
        .unwrap_or_else(|failure| panic!("{case}: {failure}"));
        let seen = seen.into_inner().unwrap();
        assert!(!seen.is_empty(), "{case}: the transition journaled");
        assert!(
            seen.iter().all(|(_, busy)| *busy == 0),
            "{case}: a WAL reader was held while journaling: {seen:?}"
        );
        drop(tl);
    }
}
