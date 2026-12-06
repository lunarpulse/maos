#![forbid(unsafe_code)]

//! Story 23-4 (D-23-4-06 A, D-23-4-07 A) — the insertion-id reader the SIEM cursor resumes
//! from, and the `VACUUM INTO` claim its snapshot reads depend on (AC3).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use maos_audit::insertion::{ExpiredRange, LogView};
use maos_domain::invariants::i3::FrameOrigin;
use maos_kernel_core::iac::transparency_log::{FrameKind, TransparencyLogAdapter};
use tempfile::TempDir;

fn raw(db: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open(db).expect("raw connection")
}

fn rows(db: &Path) -> Vec<(i64, String)> {
    let connection = raw(db);
    let mut statement = connection
        .prepare("SELECT rowid, hex(frame_id) FROM transparency_log ORDER BY rowid")
        .unwrap();
    let mapped = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap();
    mapped.map(Result::unwrap).collect()
}

fn seeded(count: usize) -> (TempDir, PathBuf, Arc<TransparencyLogAdapter>) {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("transparency.sqlite");
    let tl = Arc::new(TransparencyLogAdapter::open(&db, 1).unwrap());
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
    (dir, db, tl)
}

/// AC3: `VACUUM INTO` keeps the rowid of every row of a log whose prefix was rotated away
/// (ADR-072 deletes the sealed prefix, so the live rowids start above 1). The snapshot is
/// taken the way the daemon takes it: from a second connection while the adapter holds the
/// live WAL. SQLite 3.45.0 (`sqlite3.c:135136-135140`) copies source rowids for `VACUUM INTO`.
#[test]
fn vacuum_into_keeps_the_insertion_ids_of_a_rotated_log() {
    let (dir, db, tl) = seeded(10);
    raw(&db)
        .execute("DELETE FROM transparency_log WHERE rowid <= 5", [])
        .unwrap();
    let live = rows(&db);
    assert_eq!(
        live.first().map(|row| row.0),
        Some(6),
        "the live ids start above 1"
    );
    assert!(
        db.with_extension("sqlite-wal").exists(),
        "the adapter still holds the WAL"
    );

    let snapshot = dir.path().join("transparency.siem-snapshot-1-0.sqlite");
    raw(&db)
        .execute("VACUUM INTO ?1", [snapshot.to_string_lossy().as_ref()])
        .unwrap();
    assert_eq!(
        rows(&snapshot),
        live,
        "VACUUM INTO preserves rowids and rows"
    );

    // The sanctioned reader sees the same insertion ids through the snapshot.
    let read = LogView::open(&snapshot)
        .unwrap()
        .read_after(0, 100, usize::MAX)
        .unwrap();
    assert_eq!(
        read.iter().map(|row| row.insertion_id).collect::<Vec<_>>(),
        live.iter().map(|row| row.0).collect::<Vec<_>>()
    );
    drop(tl);
}

#[test]
fn the_reader_resumes_after_an_insertion_id_in_order_through_the_redaction_mapper() {
    let (_dir, db, tl) = seeded(6);
    drop(tl);
    let view = LogView::open(&db).unwrap();
    let all = view.read_after(0, 100, usize::MAX).unwrap();
    assert_eq!(all.len(), 6);
    assert!(all
        .windows(2)
        .all(|pair| pair[0].insertion_id < pair[1].insertion_id));

    let tail = view
        .read_after(all[2].insertion_id, 100, usize::MAX)
        .unwrap();
    assert_eq!(
        tail.iter()
            .map(|row| &row.entry.frame_id_hex)
            .collect::<Vec<_>>(),
        all[3..]
            .iter()
            .map(|row| &row.entry.frame_id_hex)
            .collect::<Vec<_>>()
    );
    assert_eq!(view.read_after(0, 2, usize::MAX).unwrap().len(), 2, "limit");
    assert_eq!(view.count_after(all[2].insertion_id).unwrap(), 3);

    // The sanctioned mapper populates the redaction provenance; the fault twin drops it.
    #[cfg(not(feature = "siem-fault-inject"))]
    assert!(all.iter().all(|row| row.entry.redaction.is_some()));
    #[cfg(feature = "siem-fault-inject")]
    assert!(all.iter().all(|row| row.entry.redaction.is_none()));

    let anchor = view.probe_anchor(all[3].insertion_id).unwrap();
    assert_eq!(
        anchor.frame_id_hex.as_deref(),
        Some(all[3].entry.frame_id_hex.as_str())
    );
    assert_eq!(anchor.high_water, all[5].insertion_id);
    assert_eq!(view.probe_anchor(999).unwrap().frame_id_hex, None);
}

#[test]
fn a_live_wal_is_refused_like_every_other_export_read() {
    let (_dir, db, _tl) = seeded(2);
    assert!(db.with_extension("sqlite-wal").exists());
    assert!(LogView::open(&db).is_err());
}

#[test]
fn a_registered_segment_whose_file_is_missing_is_an_open_error_never_a_shorter_log() {
    let (_dir, db, tl) = seeded(3);
    drop(tl);
    raw(&db)
        .execute_batch("INSERT INTO transparency_log_segments VALUES (2, 40, 41, 80, 40, 1, 2, 'b', 'a', 3, NULL);")
        .unwrap();
    assert!(LogView::open(&db).is_err());
}

#[test]
fn an_expired_segment_is_reported_as_a_range_beyond_the_cursor() {
    let (_dir, db, tl) = seeded(3);
    drop(tl);
    // The adapter's schema already carries the registry; segment 1 expired, its rows are gone.
    raw(&db)
        .execute_batch("INSERT INTO transparency_log_segments VALUES (1, 0, 1, 40, 40, 1, 2, 'a', NULL, 3, 9);")
        .unwrap();
    let view = LogView::open(&db).unwrap();
    let expired = ExpiredRange {
        seq: 1,
        first_rowid: 1,
        last_rowid: 40,
    };
    assert_eq!(view.expired_ranges_after(0).unwrap(), vec![expired]);
    assert!(
        view.expired_ranges_after(40).unwrap().is_empty(),
        "a cursor at the end of the range has nothing left to lose"
    );
    // The registry's ids count toward the high water: a cursor inside them is not "ahead".
    assert_eq!(view.probe_anchor(30).unwrap().high_water, 40);
}

// ── review round 1 ───────────────────────────────────────────────────────────

fn sidecars(db: &Path) -> Vec<String> {
    std::fs::read_dir(db.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with("-wal") || name.ends_with("-shm"))
        .collect()
}

/// Reading a checkpointed WAL-mode database creates no `-wal`/`-shm`, so the same database
/// can be opened again (a stray sidecar would make `LogView::open` and replay refuse it).
#[test]
fn reading_leaves_no_sidecar_and_the_database_stays_readable() {
    let (_dir, db, tl) = seeded(4);
    drop(tl);
    assert!(
        sidecars(&db).is_empty(),
        "the checkpointed file has none to begin with"
    );
    for _ in 0..3 {
        let view = LogView::open(&db).expect("open again");
        assert_eq!(view.read_after(0, 10, usize::MAX).unwrap().len(), 4);
    }
    assert!(sidecars(&db).is_empty(), "{:?}", sidecars(&db));
    assert!(maos_audit::query_with_redaction(&db, maos_audit::AuditFilter::default()).is_ok());
}

/// The reader plans a batch from sizes first and materialises only the chosen rows.
#[test]
fn the_reader_honours_the_byte_bound_and_returns_an_oversized_row_alone() {
    let (_dir, db, tl) = seeded(1);
    drop(tl);
    let big = vec![b'a'; 150_000];
    let connection = raw(&db);
    for n in 0..6 {
        connection
            .execute(
                "INSERT INTO transparency_log (frame_id, timestamp_ns, spirit_pid, boot_nonce, \
                 kind, intent, payload_redacted, origin) VALUES (randomblob(16), ?1, 1, 1, 4, 'big', ?2, 0)",
                rusqlite::params![n, big],
            )
            .unwrap();
    }
    drop(connection);
    let view = LogView::open(&db).unwrap();
    let batch = view.read_after(0, 512, 400_000).unwrap();
    assert!(
        batch.len() <= 3,
        "about 400 kB of 150 kB rows: {}",
        batch.len()
    );
    assert!(batch.len() >= 2);
    let single = view.read_after(0, 512, 10).unwrap();
    assert_eq!(single.len(), 1, "a row larger than the bound goes alone");
}

/// Two sources holding one insertion id under different frame ids is corruption, not a
/// duplicate to merge silently.
#[test]
fn the_same_insertion_id_under_two_frame_ids_is_an_error() {
    let (dir, db, tl) = seeded(3);
    drop(tl);
    let segments = dir.path().join("segments");
    std::fs::create_dir_all(&segments).unwrap();
    let segment = segments.join("0000000001.sqlite");
    {
        let seg = rusqlite::Connection::open(&segment).unwrap();
        seg.execute_batch(
            "CREATE TABLE transparency_log (frame_id BLOB NOT NULL PRIMARY KEY, timestamp_ns \
             INTEGER NOT NULL, spirit_pid INTEGER NOT NULL, boot_nonce INTEGER NOT NULL, \
             capability_token BLOB, kind INTEGER NOT NULL, intent TEXT NOT NULL, \
             payload_redacted BLOB NOT NULL, origin INTEGER NOT NULL); \
             INSERT INTO transparency_log (rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, \
             kind, intent, payload_redacted, origin) VALUES (2, randomblob(16), 1, 1, 1, 4, 'x', X'', 0);",
        )
        .unwrap();
    }
    raw(&db)
        .execute_batch("INSERT INTO transparency_log_segments VALUES (1, 0, 2, 2, 1, 1, 2, 'a', NULL, 3, NULL);")
        .unwrap();
    let view = LogView::open(&db).unwrap();
    assert!(view.read_after(0, 10, usize::MAX).is_err());
}

// ── review round 2 ───────────────────────────────────────────────────────────

/// R2-7: with many sealed segments the planner holds one lookahead entry per source, never a
/// per-source window of the backlog (the old planner collected up to 512 entries per source
/// and copied them into a second vector). `peak_lookahead` is the memory proxy.
#[test]
fn the_planner_holds_one_lookahead_per_source_however_large_the_backlog() {
    const SEGMENTS: i64 = 40;
    const PER_SEGMENT: i64 = 10;
    let (dir, db, tl) = seeded(1);
    drop(tl);
    let segments = dir.path().join("segments");
    std::fs::create_dir_all(&segments).unwrap();
    let registry = raw(&db);
    for seq in 1..=SEGMENTS {
        let first = 100 + (seq - 1) * PER_SEGMENT;
        let last = first + PER_SEGMENT - 1;
        let seg = rusqlite::Connection::open(segments.join(format!("{seq:010}.sqlite"))).unwrap();
        seg.execute_batch(
            "CREATE TABLE transparency_log (frame_id BLOB NOT NULL PRIMARY KEY, timestamp_ns \
             INTEGER NOT NULL, spirit_pid INTEGER NOT NULL, boot_nonce INTEGER NOT NULL, \
             capability_token BLOB, kind INTEGER NOT NULL, intent TEXT NOT NULL, \
             payload_redacted BLOB NOT NULL, origin INTEGER NOT NULL);",
        )
        .unwrap();
        for id in first..=last {
            seg.execute(
                "INSERT INTO transparency_log (rowid, frame_id, timestamp_ns, spirit_pid, \
                 boot_nonce, kind, intent, payload_redacted, origin) \
                 VALUES (?1, randomblob(16), 1, 1, 1, 4, 'x', X'', 0)",
                [id],
            )
            .unwrap();
        }
        registry
            .execute(
                "INSERT INTO transparency_log_segments VALUES (?1, 0, ?2, ?3, ?4, 1, 2, 'a', NULL, 3, NULL)",
                rusqlite::params![seq, first, last, PER_SEGMENT],
            )
            .unwrap();
    }
    drop(registry);
    let view = LogView::open(&db).unwrap();
    let total = (SEGMENTS * PER_SEGMENT + 1) as usize;
    let all = view.read_after(0, 512, usize::MAX).unwrap();
    assert_eq!(all.len(), total.min(512));
    let ids: Vec<i64> = all.iter().map(|row| row.insertion_id).collect();
    assert!(
        ids.windows(2).all(|pair| pair[0] < pair[1]),
        "ordered across sources"
    );
    assert_eq!(
        ids[0], 1,
        "the live row first (lowest id), then the segments"
    );
    assert!(
        view.peak_lookahead() <= (SEGMENTS as usize) + 1,
        "one lookahead per source: {}",
        view.peak_lookahead()
    );
    // A small batch resumes where the big one would have: boundaries differ, order never does.
    let small = view.read_after(0, 25, usize::MAX).unwrap();
    assert_eq!(
        small.iter().map(|row| row.insertion_id).collect::<Vec<_>>(),
        ids[..25]
    );
}

// ── review round 3 ───────────────────────────────────────────────────────────

/// R3-9: a zero row limit returns an empty batch (the old SQL `LIMIT 0` did), however many
/// rows lie after the cursor.
#[test]
fn a_zero_row_limit_returns_an_empty_batch() {
    let (_dir, db, tl) = seeded(5);
    drop(tl);
    let view = LogView::open(&db).unwrap();
    assert!(view.read_after(0, 0, usize::MAX).unwrap().is_empty());
    assert_eq!(view.read_after(0, 1, usize::MAX).unwrap().len(), 1);
}

/// Story 23-4 review round 3: the live view reads a database whose WAL is ACTIVE (a daemon
/// owns it), where `LogView::open` refuses; it holds one read transaction until dropped, after
/// which a TRUNCATE checkpoint is not blocked, and `live_high_water` probes the newest id
/// without holding anything.
#[test]
fn the_live_view_reads_an_active_wal_and_releases_its_read_mark_when_dropped() {
    let (_dir, db, tl) = seeded(4);
    assert!(
        LogView::open(&db).is_err(),
        "the quiesced reader refuses a live WAL"
    );
    assert_eq!(LogView::live_high_water(&db).unwrap(), Some(4));
    let view = LogView::open_live(&db).unwrap();
    assert_eq!(view.read_after(2, 10, usize::MAX).unwrap().len(), 2);
    tl.insert_frame_event(
        FrameKind::CapabilityInvocation,
        1,
        None,
        "test.capability.invoke",
        b"after the view opened",
        FrameOrigin::Kernel,
    );
    assert_eq!(
        view.read_after(0, 10, usize::MAX).unwrap().len(),
        4,
        "one consistent snapshot: a row inserted after the view opened is not in it"
    );
    let checkpoint = |db: &Path| -> i64 {
        raw(db)
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
            .unwrap()
    };
    assert_eq!(checkpoint(&db), 1, "the open view pins a read mark");
    drop(view);
    assert_eq!(checkpoint(&db), 0, "dropping it releases the mark");
    assert_eq!(LogView::live_high_water(&db).unwrap(), Some(5));
}

// ── review round 4 ───────────────────────────────────────────────────────────

/// The exact count includes every retained row after the cursor, not its high-water id.
#[test]
fn the_backlog_count_is_exact_and_excludes_deleted_rows() {
    let (_dir, db, tl) = seeded(10);
    drop(tl);
    raw(&db)
        .execute("DELETE FROM transparency_log WHERE rowid = 5", [])
        .unwrap();
    let view = LogView::open(&db).unwrap();
    assert_eq!(view.count_after(0).unwrap(), 9);
    assert_eq!(view.count_after(4).unwrap(), 5);
    assert_eq!(view.count_after(8).unwrap(), 2);
}

/// Registers a one-row sealed segment at `rowid` whose frame id is `frame_hex`.
fn segment_with_frame_at(dir: &TempDir, db: &Path, seq: i64, rowid: i64, frame_hex: &str) {
    let segments = dir.path().join("segments");
    std::fs::create_dir_all(&segments).unwrap();
    let seg = rusqlite::Connection::open(segments.join(format!("{seq:010}.sqlite"))).unwrap();
    seg.execute_batch(SEGMENT_SCHEMA).unwrap();
    seg.execute(
        "INSERT INTO transparency_log (rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, \
         kind, intent, payload_redacted, origin) VALUES (?1, unhex(?2), 1, 1, 1, 4, 'x', X'', 0)",
        rusqlite::params![rowid, frame_hex],
    )
    .unwrap();
    raw(db)
        .execute_batch(&format!(
            "INSERT INTO transparency_log_segments VALUES ({seq}, 0, {rowid}, {rowid}, 1, 1, 2, 'a', NULL, 3, NULL);"
        ))
        .unwrap();
}

fn segment_with_frame(dir: &TempDir, db: &Path, rowid: i64, frame_hex: &str) {
    segment_with_frame_at(dir, db, 1, rowid, frame_hex);
}

/// F11 control: sources with disjoint id ranges (the normal rotated layout) sum exactly, and a
/// cursor past the segment sees only the live rows.
#[test]
fn the_count_over_disjoint_segments_is_the_sum_of_their_rows() {
    let (_dir, db, tl, _segment) = log_with_one_segment();
    drop(tl);
    let view = LogView::open(&db).unwrap();
    assert_eq!(view.count_after(0).unwrap(), 4);
    assert_eq!(view.count_after(3).unwrap(), 1);
    assert_eq!(view.count_after(100).unwrap(), 0);
}

/// F11: one identity held by two sources with the same frame is delivered once, so it is
/// counted once; the count agrees with what the delivery merge returns.
#[test]
fn an_identity_held_by_two_sources_with_one_frame_is_counted_once() {
    let (dir, db, tl) = seeded(3);
    drop(tl);
    let frame_hex = rows(&db)[1].1.clone();
    segment_with_frame(&dir, &db, 2, &frame_hex);
    let view = LogView::open(&db).unwrap();
    assert_eq!(view.count_after(0).unwrap(), 3);
    assert_eq!(view.count_after(1).unwrap(), 2);
    assert_eq!(view.count_after(2).unwrap(), 1);
    assert_eq!(
        view.count_after(0).unwrap() as usize,
        view.read_after(0, 100, usize::MAX).unwrap().len()
    );
}

/// F11: delivery refuses one id under two different frames, so its backlog is unknown (an
/// error, never a number); a cursor already past the conflict is still countable.
#[test]
fn a_conflicting_identity_makes_the_count_unknown_not_a_number() {
    let (dir, db, tl) = seeded(3);
    drop(tl);
    segment_with_frame(&dir, &db, 2, "0102030405060708090A0B0C0D0E0F10");
    let view = LogView::open(&db).unwrap();
    assert!(view.count_after(0).is_err());
    assert!(view.count_after(1).is_err());
    assert_eq!(view.count_after(2).unwrap(), 1);
}

/// F09: a count crossing several chunks is exact, and a raised stop flag ends it without a
/// number on both the disjoint and the overlapping path.
#[test]
fn a_long_count_is_exact_across_chunks_and_stops_when_cancelled() {
    let (dir, db, tl) = seeded(3);
    drop(tl);
    raw(&db)
        .execute_batch(
            "WITH RECURSIVE n(i) AS (SELECT 4 UNION ALL SELECT i + 1 FROM n WHERE i < 20000) \
             INSERT INTO transparency_log (rowid, frame_id, timestamp_ns, spirit_pid, \
             boot_nonce, kind, intent, payload_redacted, origin) \
             SELECT i, randomblob(16), 1, 1, 1, 4, 'x', X'', 0 FROM n;",
        )
        .unwrap();
    let view = LogView::open(&db).unwrap();
    assert_eq!(view.count_after(0).unwrap(), 20_000);
    assert_eq!(view.count_after(8192).unwrap(), 20_000 - 8192);
    assert_eq!(view.count_after_cancellable(0, &|| true).unwrap(), None);
    let polls = std::cell::Cell::new(0_u32);
    let stop_after_two = || {
        polls.set(polls.get() + 1);
        polls.get() > 2
    };
    assert_eq!(
        view.count_after_cancellable(0, &stop_after_two).unwrap(),
        None,
        "the chunked scan polls between chunks"
    );
    drop(view);

    let frame_hex = rows(&db)[1].1.clone();
    segment_with_frame(&dir, &db, 2, &frame_hex);
    let view = LogView::open(&db).unwrap();
    assert_eq!(view.count_after_cancellable(0, &|| true).unwrap(), None);
    assert_eq!(view.count_after(0).unwrap(), 20_000);
}

/// Two sealed files can contribute to one insertion identity. Once the first has been
/// read, stopping must avoid the second file and must never return a partial backlog.
#[test]
fn stopping_between_overlapping_sources_does_not_open_the_next_file() {
    let (dir, db, tl) = seeded(3);
    drop(tl);
    let frame_hex = &rows(&db)[1].1;
    segment_with_frame_at(&dir, &db, 1, 2, frame_hex);
    segment_with_frame_at(&dir, &db, 2, 2, frame_hex);
    let control = LogView::open(&db).unwrap();
    let stopped = LogView::open(&db).unwrap();
    std::fs::remove_file(dir.path().join("segments/0000000002.sqlite")).unwrap();

    assert!(
        control.count_after(1).is_err(),
        "the next source is missing"
    );
    assert_eq!(
        stopped
            .count_after_cancellable(1, &|| stopped.peak_open_sealed() != 0)
            .unwrap(),
        None,
        "a stop observed after reading the first source ends the count"
    );
    assert_eq!(stopped.peak_open_sealed(), 1);
}

/// The merge never reports a numeric backlog when it is cancelled or a conflict is found.
#[test]
fn a_stop_never_turns_a_conflicting_overlap_into_a_count() {
    let (dir, db, tl) = seeded(3);
    drop(tl);
    segment_with_frame(&dir, &db, 2, "0102030405060708090A0B0C0D0E0F10");
    let view = LogView::open(&db).unwrap();
    for stop_at in 1..=12_u32 {
        let polls = std::cell::Cell::new(0_u32);
        let outcome = view.count_after_cancellable(0, &|| {
            polls.set(polls.get() + 1);
            polls.get() >= stop_at
        });
        assert!(
            matches!(outcome, Err(_) | Ok(None)),
            "stop at poll {stop_at} produced {outcome:?}"
        );
    }
}

/// R4-2: the idle probe reads the newest live row WITH its frame id.
#[test]
fn the_live_probe_returns_the_newest_row_and_its_frame_id() {
    let (_dir, db, tl) = seeded(3);
    let (id, frame) = LogView::live_latest(&db).unwrap().expect("a row");
    assert_eq!(id, 3);
    let stored: Vec<u8> = raw(&db)
        .query_row(
            "SELECT frame_id FROM transparency_log WHERE rowid = 3",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        frame,
        stored
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    drop(tl);
}

// ── review round 6 ───────────────────────────────────────────────────────────

/// R6-1: the source I/O of a live export read (the registry read, the sealed-segment opens)
/// happens with NO WAL read mark held. A rotation's `wal_checkpoint(TRUNCATE)` runs under the
/// audit writer mutex; if it had to wait for the exporter here, audit inserts would queue
/// behind it. The `paused` seam is that exact point: the checkpoint run from inside it must
/// not be busy, and the view then reads the segment and the live rows consistently.
#[test]
fn no_read_mark_is_held_while_the_live_sources_are_opened() {
    let (dir, db, tl) = seeded(3);
    let segments = dir.path().join("segments");
    std::fs::create_dir_all(&segments).unwrap();
    {
        let seg = rusqlite::Connection::open(segments.join("0000000001.sqlite")).unwrap();
        seg.execute_batch(
            "CREATE TABLE transparency_log (frame_id BLOB NOT NULL PRIMARY KEY, timestamp_ns \
             INTEGER NOT NULL, spirit_pid INTEGER NOT NULL, boot_nonce INTEGER NOT NULL, \
             capability_token BLOB, kind INTEGER NOT NULL, intent TEXT NOT NULL, \
             payload_redacted BLOB NOT NULL, origin INTEGER NOT NULL); \
             INSERT INTO transparency_log (rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, \
             kind, intent, payload_redacted, origin) VALUES (100, randomblob(16), 1, 1, 1, 4, 'x', X'', 0);",
        )
        .unwrap();
    }
    raw(&db)
        .execute_batch("INSERT INTO transparency_log_segments VALUES (1, 0, 100, 100, 1, 1, 2, 'a', NULL, 3, NULL);")
        .unwrap();
    let observed = std::cell::Cell::new(None);
    let view = LogView::open_live_paused(&db, &|| {}, &|| {
        let busy: i64 = raw(&db)
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
            .unwrap();
        observed.set(Some(busy));
    })
    .unwrap();
    assert_eq!(
        observed.get(),
        Some(0),
        "a read mark was held while the sealed sources were opened"
    );
    let rows = view.read_after(0, 100, usize::MAX).unwrap();
    assert_eq!(rows.len(), 4, "the live rows and the sealed one");
    drop(view);
    drop(tl);
}

// ── review round 8 (Y1, Y2, Y5) ──────────────────────────────────────────────

use maos_kernel_core::iac::transparency_log::{
    RotationOutcome, SealedSegment, SegmentSealRequest, SegmentSealer,
};
use std::cell::Cell;
use std::time::Duration;

/// Bound on every wait of the tests below. It decides nothing about speed: a fixture that does
/// not finish within it FAILS the test.
const OUTER: Duration = Duration::from_secs(30);

#[derive(Debug)]
struct FixedSealer;

impl SegmentSealer for FixedSealer {
    fn seal(&self, request: &SegmentSealRequest) -> Result<SealedSegment, String> {
        Ok(SealedSegment {
            manifest: b"{}".to_vec(),
            manifest_sha256: format!("{:064x}", request.seq),
        })
    }
}

/// Y1: the exporter's live read transaction (begun, registry read: a WAL snapshot is pinned) is
/// still open while a rotation seals and checkpoints. The checkpoint runs under the audit writer
/// mutex; a WAITING checkpoint would queue every audit insert behind the exporter for the whole
/// busy timeout (120 s here), so rotation could not finish and the insert could not start.
/// Both are awaited through channels bounded by [`OUTER`]; the view is released only afterwards.
#[test]
fn a_pinned_export_snapshot_never_stalls_the_rotation_checkpoint_or_audit_inserts() {
    let dir = TempDir::new().unwrap();
    let db = dir.path().join("transparency.sqlite");
    let tl = Arc::new(TransparencyLogAdapter::open_with_busy_timeout(&db, 1, 120_000).unwrap());
    tl.install_segment_sealer(Arc::new(FixedSealer))
        .expect("one sealer");
    let put = |tl: &TransparencyLogAdapter, n: usize| {
        tl.insert_frame_event(
            FrameKind::CapabilityInvocation,
            1,
            None,
            "test.capability.invoke",
            format!("row {n}").as_bytes(),
            FrameOrigin::Kernel,
        );
    };
    for n in 0..6 {
        put(&tl, n);
    }
    // The exporter's read: the live read transaction is open and the registry has been read.
    let view = LogView::open_live(&db).unwrap();

    let (rotated_tx, rotated_rx) = std::sync::mpsc::channel();
    let rotation = {
        let tl = Arc::clone(&tl);
        std::thread::spawn(move || {
            let outcome = tl.rotate_through(i64::MAX, i64::MAX);
            let _ = rotated_tx.send(matches!(outcome, Ok(RotationOutcome::Sealed(_))));
        })
    };
    let sealed = rotated_rx.recv_timeout(OUTER);
    let (inserted_tx, inserted_rx) = std::sync::mpsc::channel();
    let insert = {
        let tl = Arc::clone(&tl);
        std::thread::spawn(move || {
            tl.insert_frame_event(
                FrameKind::CapabilityInvocation,
                1,
                None,
                "test.capability.invoke",
                b"after rotation",
                FrameOrigin::Kernel,
            );
            let _ = inserted_tx.send(());
        })
    };
    let inserted = inserted_rx.recv_timeout(OUTER);
    // Release the reader before any assertion so a failure never leaves a thread waiting.
    drop(view);
    rotation.join().unwrap();
    insert.join().unwrap();
    assert_eq!(
        sealed,
        Ok(true),
        "rotation sealed while the export snapshot was pinned (its checkpoint must not wait)"
    );
    assert_eq!(
        inserted,
        Ok(()),
        "an audit insert completed while the export snapshot was pinned"
    );
    let wal = maos_audit::wal_sidecar(&db);
    assert!(
        std::fs::metadata(&wal).unwrap().len() > 0,
        "the pinned checkpoint left WAL truncation outstanding"
    );
    assert_eq!(tl.rotation_due(None, None, 0).unwrap(), None);
    assert_eq!(
        std::fs::metadata(&wal).unwrap().len(),
        0,
        "a policy check with nothing to seal must still retry the truncate"
    );
}

const SEGMENT_SCHEMA: &str = "CREATE TABLE transparency_log (frame_id BLOB NOT NULL PRIMARY KEY, \
     timestamp_ns INTEGER NOT NULL, spirit_pid INTEGER NOT NULL, boot_nonce INTEGER NOT NULL, \
     capability_token BLOB, kind INTEGER NOT NULL, intent TEXT NOT NULL, \
     payload_redacted BLOB NOT NULL, origin INTEGER NOT NULL);";

fn write_segment(path: &Path, rowid: i64, payload: &[u8]) {
    let seg = rusqlite::Connection::open(path).unwrap();
    seg.execute_batch(SEGMENT_SCHEMA).unwrap();
    seg.execute(
        "INSERT INTO transparency_log (rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, \
         kind, intent, payload_redacted, origin) VALUES (?1, X'0102030405060708090A0B0C0D0E0F10', \
         1, 1, 1, 4, 'x', ?2, 0)",
        rusqlite::params![rowid, payload],
    )
    .unwrap();
}

/// A log with live rows and ONE registered sealed segment (seq 1, rowid 100, digest `a`) whose
/// body is `PRESCRUB`. Returns the segment file's path too.
fn log_with_one_segment() -> (TempDir, PathBuf, Arc<TransparencyLogAdapter>, PathBuf) {
    let (dir, db, tl) = seeded(3);
    let segments = dir.path().join("segments");
    std::fs::create_dir_all(&segments).unwrap();
    let segment = segments.join("0000000001.sqlite");
    write_segment(&segment, 100, b"PRESCRUB");
    raw(&db)
        .execute_batch("INSERT INTO transparency_log_segments VALUES (1, 0, 100, 100, 1, 1, 2, 'a', NULL, 3, NULL);")
        .unwrap();
    (dir, db, tl, segment)
}

/// What a forget re-seal does to the file: stage a scrubbed copy, swap it in by rename.
fn replace_segment_file(segment: &Path) {
    let staged = segment.with_extension("sqlite.resealing");
    write_segment(&staged, 100, b"SCRUBBED");
    std::fs::rename(&staged, segment).unwrap();
}

fn move_digest(db: &Path, to: &str) {
    raw(db)
        .execute(
            "UPDATE transparency_log_segments SET manifest_sha256 = ?1 WHERE seq = 1",
            [to],
        )
        .unwrap();
}

fn sealed_payloads(view: &LogView) -> Vec<String> {
    view.read_after(0, 100, usize::MAX)
        .unwrap()
        .into_iter()
        .filter(|row| row.insertion_id == 100)
        .map(|row| row.entry.payload)
        .collect()
}

/// Y2: the exporter opened the sealed segment, then a forget re-seal COMPLETED (file replaced,
/// registry digest moved) before the exporter's live snapshot began. The sequence set is
/// unchanged, so only the digest/identity check can refuse the old handle: the pre-scrub body
/// must never be returned, and the open is retried against the new file.
#[test]
fn a_sealed_view_that_predates_a_completed_reseal_is_refused_and_retried() {
    let (_dir, db, tl, segment) = log_with_one_segment();
    let opens = Cell::new(0_usize);
    let view = LogView::open_live_paused(&db, &|| {}, &|| {
        opens.set(opens.get() + 1);
        if opens.get() == 1 {
            replace_segment_file(&segment);
            move_digest(&db, "b");
        }
    })
    .unwrap();
    assert_eq!(
        opens.get(),
        2,
        "the stale first open was refused and redone"
    );
    assert_eq!(sealed_payloads(&view), vec!["SCRUBBED".to_owned()]);
    drop(view);
    drop(tl);
}

/// Y2, registry half: only the registry digest moved (the file untouched).
#[test]
fn a_moved_manifest_digest_alone_refuses_the_opened_view() {
    let (_dir, db, tl, _segment) = log_with_one_segment();
    let opens = Cell::new(0_usize);
    let view = LogView::open_live_paused(&db, &|| {}, &|| {
        opens.set(opens.get() + 1);
        if opens.get() == 1 {
            move_digest(&db, "b");
        }
    })
    .unwrap();
    assert_eq!(opens.get(), 2, "one digest change, one retry, then success");
    drop(view);
    drop(tl);
}

/// Y2, file half: a re-seal that has swapped the file but not yet moved the registry digest
/// (the re-seal writes the file first): the opened handle is the old file.
#[test]
fn a_replaced_segment_file_alone_refuses_the_opened_view() {
    let (_dir, db, tl, segment) = log_with_one_segment();
    let opens = Cell::new(0_usize);
    let view = LogView::open_live_paused(&db, &|| {}, &|| {
        opens.set(opens.get() + 1);
        if opens.get() == 1 {
            replace_segment_file(&segment);
        }
    })
    .unwrap();
    assert_eq!(opens.get(), 2, "one file swap, one retry, then success");
    assert_eq!(sealed_payloads(&view), vec!["SCRUBBED".to_owned()]);
    drop(view);
    drop(tl);
}

/// Y5: a registry that changes under EVERY attempt is bounded and named; the next open (the
/// next tick) starts a fresh count and succeeds once the registry settles.
#[test]
fn a_registry_that_never_settles_fails_after_the_bound_and_the_next_open_recovers() {
    let (_dir, db, tl, _segment) = log_with_one_segment();
    let opens = Cell::new(0_usize);
    let failure = LogView::open_live_paused(&db, &|| {}, &|| {
        opens.set(opens.get() + 1);
        move_digest(&db, &format!("churn-{}", opens.get()));
    })
    .err()
    .expect("a registry that changes on every attempt");
    assert_eq!(opens.get(), maos_audit::segment::LIVE_OPEN_ATTEMPTS);
    let text = failure.to_string();
    assert!(
        text.contains(&format!(
            "{} attempts",
            maos_audit::segment::LIVE_OPEN_ATTEMPTS
        )) && text.contains("retry later"),
        "the failure names the bound: {text}"
    );

    let settled = Cell::new(0_usize);
    let view = LogView::open_live_paused(&db, &|| {}, &|| settled.set(settled.get() + 1))
        .expect("the registry settled: the next tick's open succeeds");
    assert_eq!(settled.get(), 1, "a fresh attempt count: one open sufficed");
    drop(view);
    drop(tl);
}

/// Y5: a segment that expired (file unlinked, registry row marked expired) between the list
/// read and the open is not a failure: the open is retried against the new registry.
#[test]
fn a_segment_that_expires_between_the_list_and_the_open_is_retried() {
    let (_dir, db, tl, segment) = log_with_one_segment();
    let listed = Cell::new(0_usize);
    let view = LogView::open_live_paused(
        &db,
        &|| {
            listed.set(listed.get() + 1);
            if listed.get() == 1 {
                std::fs::remove_file(&segment).unwrap();
                raw(&db)
                    .execute(
                        "UPDATE transparency_log_segments SET expired_at_ns = 9 WHERE seq = 1",
                        [],
                    )
                    .unwrap();
            }
        },
        &|| {},
    )
    .expect("the expiry is a registry change, not a missing source");
    assert_eq!(listed.get(), 2);
    assert!(
        sealed_payloads(&view).is_empty(),
        "the expired segment is not read"
    );
    drop(view);
    drop(tl);
}

/// Y5, control: a file missing while the registry STILL lists it stays the typed refusal (AC4).
#[test]
fn a_missing_file_that_the_registry_still_lists_is_refused_not_retried() {
    let (_dir, db, tl, segment) = log_with_one_segment();
    let listed = Cell::new(0_usize);
    let failure = LogView::open_live_paused(
        &db,
        &|| {
            listed.set(listed.get() + 1);
            std::fs::remove_file(&segment).ok();
        },
        &|| {},
    )
    .err()
    .expect("a listed segment without its file");
    assert_eq!(listed.get(), 1, "refused at once, not retried");
    assert!(failure.to_string().contains("unavailable"), "{failure}");
    drop(tl);
}

// ── review round 9 (F03): bounded sealed handles ─────────────────────────────

const MANY_SEGMENTS: i64 = 40;
const PER_MANY_SEGMENT: i64 = 10;

/// One live row (id 1) and `MANY_SEGMENTS` registered sealed segments of ids 100.. (ten each).
fn log_with_many_segments() -> (TempDir, PathBuf, Arc<TransparencyLogAdapter>) {
    let (dir, db, tl) = seeded(1);
    let segments = dir.path().join("segments");
    std::fs::create_dir_all(&segments).unwrap();
    let registry = raw(&db);
    for seq in 1..=MANY_SEGMENTS {
        let first = 100 + (seq - 1) * PER_MANY_SEGMENT;
        let last = first + PER_MANY_SEGMENT - 1;
        let seg = rusqlite::Connection::open(segments.join(format!("{seq:010}.sqlite"))).unwrap();
        seg.execute_batch(SEGMENT_SCHEMA).unwrap();
        for id in first..=last {
            seg.execute(
                "INSERT INTO transparency_log (rowid, frame_id, timestamp_ns, spirit_pid, \
                 boot_nonce, kind, intent, payload_redacted, origin) \
                 VALUES (?1, randomblob(16), 1, 1, 1, 4, 'x', X'', 0)",
                [id],
            )
            .unwrap();
        }
        registry
            .execute(
                "INSERT INTO transparency_log_segments VALUES (?1, 0, ?2, ?3, ?4, 1, 2, 'a', NULL, 3, NULL)",
                rusqlite::params![seq, first, last, PER_MANY_SEGMENT],
            )
            .unwrap();
    }
    (dir, db, tl)
}

/// F03: every segment's rows are delivered and counted while the view never holds more than
/// the bounded number of sealed handles open.
#[test]
fn many_sealed_segments_are_delivered_and_counted_within_a_bounded_handle_count() {
    let (_dir, db, tl) = log_with_many_segments();
    drop(tl);
    let total = (MANY_SEGMENTS * PER_MANY_SEGMENT + 1) as usize;
    let view = LogView::open(&db).unwrap();
    assert_eq!(view.read_after(0, 4096, usize::MAX).unwrap().len(), total);
    assert_eq!(view.count_after(0).unwrap(), total as u64);
    assert!(
        (1..=maos_audit::segment::MAX_OPEN_SEALED).contains(&view.peak_open_sealed()),
        "open sealed handles stayed bounded: {}",
        view.peak_open_sealed()
    );
    assert!(
        view.peak_open_sealed() < MANY_SEGMENTS as usize,
        "not one handle per segment"
    );
}

/// F03: the live (pinned-snapshot) view obeys the same bound, and its dispatch validation
/// still passes: a sealed file that was never replaced is the generation it opened against.
#[test]
fn the_live_view_over_many_segments_stays_bounded_and_validates() {
    let (_dir, db, _tl) = log_with_many_segments();
    let view = LogView::open_live(&db).unwrap();
    let total = (MANY_SEGMENTS * PER_MANY_SEGMENT + 1) as usize;
    assert_eq!(view.read_after(0, 4096, usize::MAX).unwrap().len(), total);
    assert!(view.peak_open_sealed() <= maos_audit::segment::MAX_OPEN_SEALED);
    view.validate_for_dispatch(&db)
        .expect("nothing was replaced since the view opened");
}

/// F03: a cursor past many older archives never reads them for its batch: their files can
/// vanish after the view is built (each was validated once, one at a time, and closed) and
/// the batch past the cursor is still delivered.
#[test]
fn a_cursor_that_skips_many_older_segments_never_opens_them() {
    let (dir, db, tl) = log_with_many_segments();
    drop(tl);
    let view = LogView::open(&db).unwrap();
    let skipped = 35;
    for seq in 1..=skipped {
        std::fs::remove_file(dir.path().join(format!("segments/{seq:010}.sqlite"))).unwrap();
    }
    let after = 100 + skipped * PER_MANY_SEGMENT - 1;
    let rows = view.read_after(after, 4096, usize::MAX).unwrap();
    assert_eq!(
        rows.len() as i64,
        (MANY_SEGMENTS - skipped) * PER_MANY_SEGMENT
    );
    assert_eq!(rows[0].insertion_id, after + 1);
    assert_eq!(
        view.count_after(after).unwrap() as i64,
        (MANY_SEGMENTS - skipped) * PER_MANY_SEGMENT
    );
    assert!(view.peak_open_sealed() <= maos_audit::segment::MAX_OPEN_SEALED);
}

/// F03: a lazily opened segment is validated against the identity recorded when the view was
/// built: a replaced file is refused, never read as a different generation.
#[test]
fn a_segment_replaced_after_the_view_opened_is_refused_when_it_is_first_read() {
    let (_dir, db, tl, segment) = log_with_one_segment();
    drop(tl);
    let view = LogView::open(&db).unwrap();
    replace_segment_file(&segment);
    let failure = view
        .read_after(0, 100, usize::MAX)
        .expect_err("the replaced file is another generation");
    assert!(failure.to_string().contains("replaced"), "{failure}");
}

/// F03: a registered segment that disappears after the view opened is the typed refusal,
/// never a silently shorter log.
#[test]
fn a_segment_that_vanishes_after_the_view_opened_is_refused_not_skipped() {
    let (_dir, db, tl, segment) = log_with_one_segment();
    drop(tl);
    let view = LogView::open(&db).unwrap();
    std::fs::remove_file(&segment).unwrap();
    let failure = view
        .read_after(0, 100, usize::MAX)
        .expect_err("a registered segment is missing");
    assert!(failure.to_string().contains("unavailable"), "{failure}");
    assert!(view.count_after(0).is_err());
}

// ── review round 10 (F03/F09/F11): registered ranges are validated, not trusted ──────────

/// A registry range that is not what the file holds (wider, narrower or disjoint) could prune
/// the file's rows out of the merge before any range assertion ran: both opens refuse it.
#[test]
fn a_registered_range_that_the_file_does_not_hold_is_refused_at_open() {
    for (first, last) in [(150, 150), (90, 100), (100, 120), (101, 101)] {
        let (_dir, db, tl, _segment) = log_with_one_segment();
        raw(&db)
            .execute(
                "UPDATE transparency_log_segments SET first_rowid = ?1, last_rowid = ?2",
                [first, last],
            )
            .unwrap();
        let live = LogView::open_live(&db)
            .err()
            .unwrap_or_else(|| panic!("live open trusted {first}..={last}"));
        assert!(live.to_string().contains("registers"), "{live}");
        drop(tl);
        let quiesced = LogView::open(&db)
            .err()
            .unwrap_or_else(|| panic!("quiesced open trusted {first}..={last}"));
        assert!(quiesced.to_string().contains("registers"), "{quiesced}");
    }
}

/// The sealed files are validated one connection at a time OUTSIDE the live read transaction:
/// a checkpoint attempted from the validation's own cancellation poll is never busy.
#[test]
fn sealed_validation_holds_no_live_read_mark() {
    let (_dir, db, tl) = log_with_many_segments();
    let busy_seen = Cell::new(0_i64);
    let polls = Cell::new(0_usize);
    let view = LogView::open_live_cancellable(&db, &|| {
        polls.set(polls.get() + 1);
        let busy: i64 = raw(&db)
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
            .unwrap();
        busy_seen.set(busy_seen.get().max(busy));
        false
    })
    .unwrap()
    .expect("never cancelled");
    assert_eq!(
        polls.get(),
        MANY_SEGMENTS as usize,
        "one poll per sealed file"
    );
    assert_eq!(busy_seen.get(), 0, "a read mark was held during validation");
    assert!(view.peak_open_sealed() <= maos_audit::segment::MAX_OPEN_SEALED);
    drop(view);
    drop(tl);
}

/// The preflight is cancellable between sealed files: a stop ends it without a view and
/// without validating the remainder.
#[test]
fn the_sealed_preflight_stops_between_files_when_cancelled() {
    let (_dir, db, tl) = log_with_many_segments();
    let polls = Cell::new(0_usize);
    let outcome = LogView::open_live_cancellable(&db, &|| {
        polls.set(polls.get() + 1);
        polls.get() > 3
    })
    .unwrap();
    assert!(outcome.is_none(), "cancelled before a view exists");
    assert_eq!(
        polls.get(),
        4,
        "stopped at the first poll that answered true"
    );
    drop(tl);
}

/// A count whose cursor sits inside one sealed segment and inside the live file is exact and
/// stops promptly; its endpoint lookups are separate indexed reads.
#[test]
fn a_count_that_straddles_a_sealed_segment_is_exact_and_cancellable() {
    let (_dir, db, tl) = log_with_many_segments();
    drop(tl);
    let view = LogView::open(&db).unwrap();
    // Segment 1 holds ids 100..=109; the cursor is mid-segment.
    let expected = (MANY_SEGMENTS * PER_MANY_SEGMENT) - 5;
    assert_eq!(view.count_after(104).unwrap() as i64, expected);
    assert_eq!(view.count_after_cancellable(104, &|| true).unwrap(), None);
}
