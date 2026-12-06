#![cfg(not(feature = "siem-fault-inject"))]
#![forbid(unsafe_code)]

//! Story 23-4 — the export core under a sink-agnostic recording sink: the durable cursor, the
//! gap rule of D-23-4-06 A, the reset rule, the cursor failure modes and the unknown backlog.
//! Every test drives the runtime entry point (`run_tick_live` over the live log), so the same
//! code the TLS sink runs is exercised without a network. The file sink (`MAOS_SIEM_FILE`) is
//! NOT an export-core client (it keeps the pre-story simple append; the later story
//! `later-siem-file-sink-durability` revisits it).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use maos_domain::invariants::i3::FrameOrigin;
use maos_kernel_core::iac::transparency_log::{FrameKind, TransparencyLogAdapter};
use maos_siem::cursor::CursorStore;
use maos_siem::export::{
    run_tick, run_tick_live, BatchSink, Frame, IdleGuard, SinkFailure, TickFailure,
};
use maos_siem::{Tick, SIEM_GAP_RETIRE_INTENT};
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
    /// While set, the cursor store's rename fails before the cursor lands.
    rename_fails: Arc<AtomicBool>,
}

impl Rig {
    fn new() -> Self {
        Self::named("audit.sqlite")
    }

    fn named(db_name: &str) -> Self {
        let dir = TempDir::new().unwrap();
        Self {
            db: dir.path().join(db_name),
            _dir: dir,
            sent: Arc::default(),
            refuse: Arc::default(),
            journal: Mutex::default(),
            rename_fails: Arc::default(),
        }
    }

    fn sink(&self) -> RecordingSink {
        RecordingSink {
            sent: Arc::clone(&self.sent),
            refuse: Arc::clone(&self.refuse),
        }
    }

    fn store(&self) -> CursorStore {
        let fails = Arc::clone(&self.rename_fails);
        CursorStore::beside(&self.db, &self.sink().identity()).with_rename(Arc::new(
            move |from, to| {
                if fails.load(Ordering::SeqCst) {
                    Err(std::io::Error::other("test rename refused"))
                } else {
                    std::fs::rename(from, to)
                }
            },
        ))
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
            if intent != SIEM_GAP_RETIRE_INTENT {
                self.journal
                    .lock()
                    .unwrap()
                    .push((intent.to_owned(), payload));
            }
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
    assert_eq!(at.len(), 2, "the gap row and its retirement");
    assert_eq!(at[0].0, "siem.gap");
    assert_eq!(
        at[0].1, 2,
        "rows 1-2 were already sent when the gap was journaled"
    );
    assert_eq!(
        (at[0].2["from"].as_i64(), at[0].2["to"].as_i64()),
        (Some(3), Some(4))
    );
    assert_eq!(at[1].0, SIEM_GAP_RETIRE_INTENT);
    assert_eq!(at[1].1, 2, "the gap was covered before later rows left");
    assert_eq!(at[1].2["through"], 4);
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

/// A cursor whose rename fails before it lands fails every tick; the journal payload is
/// identical each time (so the writer's dedupe leaves one row), no tick delivers anything it
/// could not record, and the cursor never advances. Once the failure clears, the next tick (a
/// restart: each tick builds a fresh store) recovers with the very same gap payload.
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
    rig.rename_fails.store(true, Ordering::SeqCst);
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
        assert!(!rig.store().path().exists(), "the cursor did not advance");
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

    rig.rename_fails.store(false, Ordering::SeqCst);
    let tick = rig.tick().expect("the failure cleared");
    assert_eq!(tick.delivered, 2, "the retained rows leave after the gap");
    let journal = rig.journal.lock().unwrap().clone();
    assert_eq!(journal.len(), 4);
    assert!(
        journal.iter().all(|entry| entry == &journal[0]),
        "the recovered gap keeps its stable payload: {journal:?}"
    );
    assert!(rig.store().path().exists());
}

#[test]
fn a_gap_key_is_retired_only_after_the_directory_barrier_even_after_restart() {
    assert_gap_barrier_recovery(true);
    assert_gap_barrier_recovery(false);
}

fn assert_gap_barrier_recovery(live: bool) {
    let rig = Rig::new();
    seed(&rig.db, 3);
    raw(&rig.db)
        .execute_batch(
            "DELETE FROM transparency_log WHERE rowid = 1; \
             INSERT INTO transparency_log_segments VALUES (1, 0, 1, 1, 1, 1, 2, 'a', NULL, 3, 9);",
        )
        .unwrap();
    let calls = AtomicUsize::new(0);
    let blocked = rig.store().with_dir_sync(Arc::new(move |_| {
        if calls.fetch_add(1, Ordering::Relaxed) == 0 {
            Ok(())
        } else {
            Err(std::io::Error::other("test directory barrier"))
        }
    }));
    let operations = Mutex::new(Vec::new());
    let journal = |intent: &str, payload: serde_json::Value| {
        operations
            .lock()
            .unwrap()
            .push((intent.to_owned(), payload));
        Ok(())
    };
    let cancel = AtomicBool::new(false);
    let tick = |store: &CursorStore| {
        if live {
            run_tick_live(
                &rig.db,
                store,
                &mut rig.sink(),
                &journal,
                &cancel,
                &IdleGuard::default(),
            )
        } else {
            run_tick(&rig.db, store, &mut rig.sink(), &journal)
        }
    };
    let failed =
        tick(&blocked).expect_err("save renamed the gap cursor but did not sync the directory");
    assert_eq!(failed.code(), "siem_cursor_io");
    assert!(blocked.barrier_owed());
    assert_eq!(rig.sent(), 0);
    assert_eq!(
        operations.lock().unwrap().len(),
        1,
        "only the gap was written"
    );

    tick(&rig.store()).expect("a fresh store settles the barrier before retiring the existing gap");
    let operations = operations.into_inner().unwrap();
    assert_eq!(
        operations.len(),
        2,
        "the recovered transition was not journaled again"
    );
    assert_eq!(operations[0].0, "siem.gap");
    assert_eq!(operations[1].0, SIEM_GAP_RETIRE_INTENT);
    assert_eq!(operations[1].1["through"], 1);
    assert_eq!(operations[0].1["sink"], operations[1].1["sink"]);
    assert_eq!(rig.sent(), 2);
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

/// Reader-side ceiling: a row whose STORED fields alone exceed the 1 MiB batch ceiling (no
/// CEF escaping involved) stops the export at that row with the exact backlog. It is never
/// skipped and never dropped: the rows before it are delivered and committed, the row and
/// everything behind it stay in the backlog, and nothing behind it is sent.
///
/// Named bug: a reader that skips such a row instead of stopping. In
/// `crates/maos-audit/src/insertion.rs`, `read_window`, the branch
/// `if hard_limit && meta.bytes > max_bytes { if chosen.is_empty() { return Ok((Vec::new(), true)); } break; }`
/// replaced by a skip of that row makes the batch contain the small row behind it, so this test
/// sees a different `sent` list and backlog and fails (alone case: the empty batch would end
/// the export as success with `buffered` never reported).
#[test]
fn a_stored_row_above_the_batch_ceiling_stops_the_cursor_with_an_exact_backlog() {
    use maos_siem::cursor::Loaded;

    let insert = |db: &Path, id: i64, payload: &[u8]| {
        raw(db)
            .execute(
                "INSERT INTO transparency_log (rowid, frame_id, timestamp_ns, spirit_pid, \
                 boot_nonce, kind, intent, payload_redacted, origin) \
                 VALUES (?1, randomblob(16), ?1, 1, 1, 4, 'ceiling.row', ?2, 0)",
                rusqlite::params![id, payload],
            )
            .expect("insert row");
    };
    let oversize = vec![0_u8; maos_siem::export::MAX_BATCH_BYTES + 1];

    // The oversize row alone: nothing is sent, the cursor is never written, one row is owed.
    let alone = Rig::new();
    seed(&alone.db, 0);
    insert(&alone.db, 1, &oversize);
    for attempt in 0..2 {
        let failure = alone.tick().expect_err("the row cannot be sent or split");
        assert_eq!(failure.code(), "siem_frame_too_large", "attempt {attempt}");
        assert_eq!(failure.buffered(), Some(1), "attempt {attempt}");
        assert_eq!(failure.tick.delivered, 0);
    }
    assert_eq!(alone.sent(), 0);
    assert!(!alone.store().path().exists());

    // Behind two small rows and in front of one: the small rows go out and commit, then the
    // export stops AT the oversize row with the row and the one behind it still owed.
    let behind = Rig::new();
    seed(&behind.db, 0);
    insert(&behind.db, 1, b"{}");
    insert(&behind.db, 2, b"{}");
    insert(&behind.db, 3, &oversize);
    insert(&behind.db, 4, b"{}");
    for attempt in 0..2 {
        let failure = behind.tick().expect_err("stopped at the oversize row");
        assert_eq!(failure.code(), "siem_frame_too_large", "attempt {attempt}");
        assert_eq!(failure.buffered(), Some(2), "attempt {attempt}");
        assert_eq!(failure.tick.delivered, if attempt == 0 { 2 } else { 0 });
        assert_eq!(
            *behind.sent.lock().unwrap(),
            vec![1, 2],
            "only the rows before the oversize row are ever sent (attempt {attempt})"
        );
        match behind.store().load() {
            Loaded::Valid(cursor) => assert_eq!(cursor.insertion_id, 2, "attempt {attempt}"),
            other => panic!("expected the cursor at the last small row, got {other:?}"),
        }
    }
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

// ---- Cursor custody: per-database namespace, exclusive temporaries, bounded reads. ----

fn cursor_at(value: i64) -> maos_siem::cursor::Cursor {
    maos_siem::cursor::Cursor {
        insertion_id: value,
        frame_id: Some("frame".to_owned()),
    }
}

/// The canonical log keeps the acknowledged name; any other database owns a fixed-width name
/// derived from its exact file name (a domain-separated digest), so two databases in one
/// directory never share a cursor and no old `<name>.siem-cursor.json` alias exists.
#[test]
fn each_database_owns_its_own_cursor_and_the_canonical_one_keeps_its_name() {
    use maos_audit::siem_cursor::{cursor_path_for, CURSOR_FILE, CURSOR_NAME_DOMAIN};
    use sha2::{Digest, Sha256};
    let dir = Path::new("/state");
    assert_eq!(
        cursor_path_for(&dir.join("transparency.sqlite")),
        Some(dir.join(CURSOR_FILE))
    );
    let first = cursor_path_for(&dir.join("audit.sqlite")).unwrap();
    let second = cursor_path_for(&dir.join("audit.db")).unwrap();
    let mut hasher = Sha256::new();
    hasher.update(CURSOR_NAME_DOMAIN);
    hasher.update(b"audit.sqlite");
    let digest: String = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(first, dir.join(format!("{CURSOR_FILE}.{digest}")));
    assert_eq!(first, cursor_path_for(&dir.join("audit.sqlite")).unwrap());
    assert_ne!(first, second);
    assert_ne!(first, dir.join(CURSOR_FILE));
    assert_ne!(first, dir.join("audit.sqlite.siem-cursor.json"));
    // The same file name in another directory derives the same cursor name.
    assert_eq!(
        cursor_path_for(Path::new("/elsewhere/audit.sqlite"))
            .unwrap()
            .file_name(),
        first.file_name()
    );
}

/// A database whose own name could alias a cursor family is refused: nothing is read, moved
/// or written, and the database bytes are untouched.
#[test]
fn a_database_named_like_a_cursor_is_refused_without_touching_it() {
    use maos_audit::siem_cursor::CURSOR_FILE;
    use maos_siem::cursor::Loaded;
    let dir = TempDir::new().unwrap();
    for name in [
        CURSOR_FILE,
        "x.siem-cursor.json",
        "siem-cursor.json.corrupt-1",
    ] {
        let db = dir.path().join(name);
        std::fs::write(&db, b"operator database bytes").unwrap();
        let store = CursorStore::beside(&db, "test:refused");
        assert!(matches!(store.load(), Loaded::Io(_)), "{name}");
        assert!(store.save(&cursor_at(1)).is_err(), "{name}");
        assert!(store.move_aside(1).is_err(), "{name}");
        assert_eq!(std::fs::read(&db).unwrap(), b"operator database bytes");
    }
    let leftovers: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().collect();
    assert_eq!(leftovers.len(), 3, "no temporary or aside file appeared");
}

/// Saving never truncates or reuses a pre-existing sibling, and leaves no temporary behind.
#[test]
fn save_uses_a_fresh_exclusive_temporary_and_leaves_no_residue() {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("audit.sqlite");
    let store = CursorStore::beside(&db, "test:save");
    let legacy_tmp = PathBuf::from(format!("{}.tmp", store.path().display()));
    std::fs::write(&legacy_tmp, b"unrelated bytes").unwrap();
    store.save(&cursor_at(7)).unwrap();
    store.save(&cursor_at(8)).unwrap();
    assert_eq!(std::fs::read(&legacy_tmp).unwrap(), b"unrelated bytes");
    let mut names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut expected = vec![
        store
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        legacy_tmp
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
    ];
    expected.sort();
    assert_eq!(names, expected);
    assert_eq!(store.load(), maos_siem::cursor::Loaded::Valid(cursor_at(8)));
}

/// An otherwise supported long ordinary audit name saves independently: the cursor name comes
/// from the canonical naming helper at a constant width, so neither it nor its temporary or
/// recovery names depend on the length of the database name.
#[test]
fn a_long_ordinary_audit_name_saves_through_the_canonical_helper() {
    use maos_audit::siem_cursor::{cursor_path_for, is_generated_name};
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("d".repeat(240));
    let expected = cursor_path_for(&db).expect("an ordinary name has a cursor");
    let store = CursorStore::beside(&db, "test:long");
    assert_eq!(store.path(), expected);
    let name = expected.file_name().unwrap();
    assert!(name.len() < 100, "constant width, not name-derived");
    assert!(is_generated_name(&db, name));
    store.save(&cursor_at(11)).unwrap();
    assert_eq!(
        store.load(),
        maos_siem::cursor::Loaded::Valid(cursor_at(11))
    );
    store.move_aside(3).unwrap();
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name())
        .collect();
    assert_eq!(names.len(), 1, "{names:?}");
    assert!(is_generated_name(&db, &names[0]), "{names:?}");
}

/// A cursor file larger than any genuine one is rejected without being read in full, and its
/// fingerprint is stable and bounded.
#[test]
fn an_oversized_cursor_file_is_rejected_and_fingerprinted_without_being_held() {
    use maos_siem::cursor::{Loaded, ResetReason, MAX_CURSOR_BYTES};
    let dir = TempDir::new().unwrap();
    let store = CursorStore::beside(&dir.path().join("audit.sqlite"), "test:big");
    let big = vec![b'x'; usize::try_from(MAX_CURSOR_BYTES).unwrap() + 1];
    std::fs::write(store.path(), &big).unwrap();
    assert_eq!(store.load(), Loaded::Rejected(ResetReason::Unreadable));
    let first = store.fingerprint();
    assert_eq!(first, store.fingerprint());
    assert_ne!(first, "none");
    store.move_aside(5).unwrap();
    assert_eq!(store.load(), Loaded::Absent);
}

/// Purge and the writer share one definition of the generated family: exact suffix shapes
/// only, including a name that is not UTF-8.
#[test]
fn the_generated_family_is_the_exact_cursor_suffix_set() {
    use maos_audit::siem_cursor::{cursor_path_for, is_generated_name, CURSOR_FILE};
    use std::ffi::OsStr;
    let db = Path::new("/state/audit.sqlite");
    let base = cursor_path_for(db)
        .unwrap()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let other = cursor_path_for(Path::new("/state/audit.db"))
        .unwrap()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    for name in [
        base.clone(),
        format!("{base}.tmp"),
        format!("{base}.tmp-12-345-6"),
        format!("{base}.corrupt-99"),
    ] {
        assert!(is_generated_name(db, OsStr::new(&name)), "{name}");
    }
    for name in [
        CURSOR_FILE.to_owned(),
        other,
        "audit.sqlite.siem-cursor.json".to_owned(),
        format!("{base}.bak"),
        format!("{base}.tmp-12-345"),
        format!("{base}.tmp-a-b-c"),
        format!("{base}.corrupt-"),
        format!("{base}.corrupt-9x"),
        format!("x{base}"),
    ] {
        assert!(!is_generated_name(db, OsStr::new(&name)), "{name}");
    }
    // The canonical database keeps the acknowledged fixed name.
    let canonical = Path::new("/state/transparency.sqlite");
    assert!(is_generated_name(canonical, OsStr::new(CURSOR_FILE)));
    assert!(is_generated_name(
        canonical,
        OsStr::new(&format!("{CURSOR_FILE}.corrupt-4"))
    ));
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let mut odd = base.as_bytes().to_vec();
        odd.extend_from_slice(b".corrupt-1\xff");
        assert!(!is_generated_name(db, OsStr::from_bytes(&odd)));
        let odd_db = Path::new(OsStr::from_bytes(b"/state/a\xffb.sqlite"));
        let mut name = cursor_path_for(odd_db)
            .unwrap()
            .file_name()
            .unwrap()
            .as_bytes()
            .to_vec();
        assert!(is_generated_name(odd_db, OsStr::from_bytes(&name)));
        name.extend_from_slice(b".corrupt-7");
        assert!(is_generated_name(odd_db, OsStr::from_bytes(&name)));
    }
}

/// An audit database parked at the cursor name (a real one, or a sentinel with its header) is
/// never read, overwritten or moved aside by any cursor operation; a genuinely malformed
/// cursor still follows the ordinary reject-and-move-aside path.
#[test]
fn an_audit_database_at_the_cursor_path_is_refused_by_every_operation() {
    use maos_siem::cursor::{Loaded, ResetReason};
    let dir = TempDir::new().unwrap();
    let real = dir.path().join("prior.sqlite");
    seed(&real, 2);
    let mut sentinel = b"SQLite format 3\0".to_vec();
    sentinel.extend_from_slice(b"ordinary sentinel payload");
    for (name, content) in [
        ("real", std::fs::read(&real).unwrap()),
        ("sentinel", sentinel),
    ] {
        let path = dir.path().join(format!("cursor-{name}"));
        std::fs::write(&path, &content).unwrap();
        let store = CursorStore::at(path.clone(), "sink");
        let before = std::fs::read_dir(dir.path()).unwrap().count();
        assert!(matches!(store.load(), Loaded::Io(_)), "{name}: load");
        assert_eq!(store.fingerprint(), "irregular", "{name}: fingerprint");
        assert!(store.save(&cursor_at(1)).is_err(), "{name}: save");
        assert!(store.move_aside(5).is_err(), "{name}: move_aside");
        assert_eq!(std::fs::read(&path).unwrap(), content, "{name}: untouched");
        let siblings = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(
            siblings, before,
            "{name}: no temporary or aside file remains"
        );
        std::fs::remove_file(&path).unwrap();
    }
    let path = dir.path().join("cursor-bad");
    std::fs::write(&path, "not a cursor").unwrap();
    let store = CursorStore::at(path.clone(), "sink");
    assert_eq!(store.load(), Loaded::Rejected(ResetReason::Unreadable));
    store.move_aside(9).expect("a malformed cursor moves aside");
    assert!(!path.exists());
}
