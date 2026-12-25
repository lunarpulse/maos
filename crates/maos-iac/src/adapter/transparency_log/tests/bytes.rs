//! Raw bytes after a scrub: the database, its WAL and the segment files hold neither the payload,
//! the salt nor the five original column values, on a log made after the upgrade; a log made
//! before it keeps what it already held. And the bounded WAL truncate.

use super::sealed::with_segment;
use super::*;
use std::time::Duration;

/// Every byte of the log database, its WAL and every segment file.
fn raw_files(fx: &Fx) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for suffix in ["", "-wal"] {
        let mut path = fx.db.as_os_str().to_owned();
        path.push(suffix);
        out.push((
            format!("transparency.sqlite{suffix}"),
            std::fs::read(&path).unwrap_or_default(),
        ));
    }
    out.extend(fx.segment_files());
    out
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

/// The sentinels of row `n`: its body, its four text columns, its token and its token as text.
fn sentinels(n: u8) -> Vec<Vec<u8>> {
    vec![
        format!("{PAYLOAD}-{n}").into_bytes(),
        format!("{FROM}-{n}").into_bytes(),
        format!("{TO}-{n}").into_bytes(),
        [TOKEN, &[n]].concat(),
        format!("{INTENT}.{n}").into_bytes(),
        format!("{CORRELATION}-{n}").into_bytes(),
    ]
}

fn found(fx: &Fx, needles: &[Vec<u8>]) -> Vec<String> {
    let mut hits = Vec::new();
    for (name, bytes) in raw_files(fx) {
        for needle in needles {
            if contains(&bytes, needle) {
                hits.push(format!("{name}: {}", String::from_utf8_lossy(needle)));
            }
        }
    }
    hits
}

#[test]
fn a_live_scrub_leaves_no_original_byte_in_the_database_or_its_wal() {
    let fx = Fx::active();
    for n in 1..=2 {
        fx.put(&Row::sentinel(n));
    }
    fx.cycle();
    let salt: Vec<u8> = fx
        .reader()
        .query_row(
            "SELECT salt FROM tlog_salt WHERE insertion_id = 1",
            [],
            |r| r.get(0),
        )
        .expect("salt");
    // Before the scrub the scan finds them: the scan can see what it looks for.
    assert!(!found(&fx, &sentinels(1)).is_empty());
    assert!(raw_files(&fx).iter().any(|(_, b)| contains(b, &salt)));
    scrub(&fx, &Row::sentinel(1).frame_id, 3);
    assert_eq!(found(&fx, &sentinels(1)), Vec::<String>::new());
    assert!(
        !raw_files(&fx).iter().any(|(_, b)| contains(b, &salt)),
        "the salt is gone"
    );
    assert!(
        !found(&fx, &sentinels(2)).is_empty(),
        "the row that was not scrubbed keeps its values"
    );
    assert!(!fx.log.erasure_state().expect("state").scrub_wal_pending);
}

#[test]
fn a_sealed_scrub_leaves_no_original_byte_in_any_segment_or_the_database() {
    let s = with_segment(true);
    let salts: Vec<Vec<u8>> = (1..=2)
        .map(|id| {
            s.fx.reader()
                .query_row(
                    "SELECT salt FROM tlog_salt WHERE insertion_id = ?1",
                    [id],
                    |r| r.get(0),
                )
                .expect("salt")
        })
        .collect();
    assert!(!found(&s.fx, &sentinels(1)).is_empty());
    s.fx.log.scrub_forget_frames(PRINCIPAL).expect("forget");
    let hits = found(
        &s.fx,
        &[
            sentinels(1),
            sentinels(2),
            vec![PRINCIPAL.as_bytes().to_vec()],
        ]
        .concat(),
    );
    assert_eq!(hits, Vec::<String>::new());
    for salt in &salts {
        assert!(!raw_files(&s.fx).iter().any(|(_, b)| contains(b, salt)));
    }
    assert!(
        !found(&s.fx, &sentinels(3)).is_empty(),
        "an untouched row keeps its bytes"
    );
}

/// A log written by a build that never turned `secure_delete` on keeps what it deleted: the
/// documented negative case. The claim covers data deleted after the upgrade only.
#[test]
fn a_log_from_before_the_upgrade_keeps_the_bytes_it_deleted_then() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = dir.path().join("transparency.sqlite");
    {
        let adapter = open_adapter(&db);
        drop(adapter);
        let old = Connection::open(&db).expect("a connection that never set secure_delete");
        old.execute_batch("PRAGMA journal_mode = DELETE")
            .expect("mode");
        let before: i64 = old
            .query_row("PRAGMA secure_delete", [], |r| r.get(0))
            .expect("pragma");
        assert_eq!(before, 0, "the old build's connection has it off");
        // Long enough to sit in overflow pages, which a later write does not reuse.
        let mut row = Row::sentinel(9);
        row.payload = [
            vec![b'x'; 5000],
            format!("{PAYLOAD}-9").into_bytes(),
            vec![b'y'; 500],
        ]
        .concat();
        old.execute(
            FRAME_ROW_INSERT_SQL,
            rusqlite::params![
                row.frame_id.as_slice(),
                1_i64,
                7_i64,
                row.from,
                row.to,
                42_i64,
                row.token.as_deref(),
                row.kind,
                row.intent,
                row.correlation,
                row.payload,
                1_i64
            ],
        )
        .expect("insert");
        old.execute("DELETE FROM transparency_log", [])
            .expect("delete");
    }
    let bytes = std::fs::read(&db).expect("file");
    assert!(
        sentinels(9).iter().any(|s| contains(&bytes, s)),
        "the old delete left its bytes"
    );
    // The new build opens it, scrubs another row, and cannot reach what was deleted before.
    let adapter = open_adapter(&db);
    adapter
        .inner
        .lock()
        .conn
        .execute(
            FRAME_ROW_INSERT_SQL,
            rusqlite::params![
                [1u8; 16].as_slice(),
                2_i64,
                7_i64,
                "a",
                "b",
                42_i64,
                None::<Vec<u8>>,
                3_i64,
                "x",
                None::<String>,
                format!("names {PRINCIPAL}").into_bytes(),
                1_i64
            ],
        )
        .expect("insert");
    adapter
        .scrub_frame_body([1; 16], 3, "gdpr-forget")
        .expect("scrub");
    drop(adapter);
    let bytes = std::fs::read(&db).expect("file");
    assert!(
        sentinels(9).iter().any(|s| contains(&bytes, s)),
        "no overwrite pass is built: the earlier delete stays in the file"
    );
    assert!(
        ERASURE_CLAIM.contains("deleted after the upgrade")
            && ERASURE_CLAIM.to_lowercase().contains("not claimed"),
        "the claim says what it does not cover"
    );
}

pub(super) struct StepClock(Mutex<Duration>);

impl StepClock {
    pub fn new() -> Self {
        Self(Mutex::new(Duration::ZERO))
    }
}

impl ScrubClock for StepClock {
    fn now(&self) -> Duration {
        *self.0.lock().unwrap()
    }
    fn sleep(&self, duration: Duration) {
        *self.0.lock().unwrap() += duration;
    }
}

/// A reader pinned on the WAL keeps the truncate from finishing; the erasure still completes, says
/// so, and the next policy tick truncates once the reader is gone.
#[test]
fn a_foreign_reader_leaves_the_erasure_complete_with_the_truncate_pending() {
    let fx = Fx::active();
    for n in 1..=2 {
        fx.put(&Row::sentinel(n));
    }
    fx.cycle();
    fx.log.set_scrub_truncate_wait(Duration::from_secs(1));
    let clock = Arc::new(StepClock::new());
    fx.log.set_scrub_clock(clock.clone());
    let pinned = open_log_connection(&fx.db, LogRole::ReadOnly).expect("reader");
    pinned.execute_batch("BEGIN").expect("begin");
    pinned
        .query_row("SELECT count(*) FROM transparency_log", [], |r| {
            r.get::<_, i64>(0)
        })
        .expect("pin the snapshot");

    scrub(&fx, &Row::sentinel(1).frame_id, 3);
    assert_scrubbed_row(&fx);
    let state = fx.log.erasure_state().expect("state");
    assert!(state.scrub_wal_pending, "scrub_wal_pending");
    assert!(
        *clock.0.lock().unwrap() >= Duration::from_secs(1),
        "it waited the configured time on the injected clock, and then stopped"
    );
    let wal = std::fs::read(format!("{}-wal", fx.db.display())).expect("wal");
    assert!(
        sentinels(1).iter().any(|s| contains(&wal, s)),
        "the WAL still holds the old frames"
    );

    pinned.execute_batch("COMMIT").expect("release");
    drop(pinned);
    // The policy tick retries.
    fx.log.rotation_due(None, None, 0).expect("tick");
    assert!(!fx.log.erasure_state().expect("state").scrub_wal_pending);
    assert_eq!(found(&fx, &sentinels(1)), Vec::<String>::new());
}

/// Finding 2: a truncate a scrub left pending is retried after an unclean restart.
#[test]
fn a_pending_wal_truncate_is_retried_after_a_restart() {
    let fx = Fx::active();
    for n in 1..=2 {
        fx.put(&Row::sentinel(n));
    }
    fx.cycle();
    fx.log.set_scrub_truncate_wait(Duration::from_secs(1));
    fx.log
        .set_scrub_clock(Arc::new(super::bytes::StepClock::new()));
    let pinned = open_log_connection(&fx.db, LogRole::ReadOnly).expect("reader");
    pinned.execute_batch("BEGIN").expect("begin");
    pinned
        .query_row("SELECT count(*) FROM transparency_log", [], |r| {
            r.get::<_, i64>(0)
        })
        .expect("pin");
    scrub(&fx, &Row::sentinel(1).frame_id, 3);
    assert!(fx.log.erasure_state().expect("state").scrub_wal_pending);
    // The Host is killed while the reader still holds the database open, so the WAL stays on disk
    // as a killed process leaves it; the new adapter has no memory of the debt.
    let fx = fx.restart();
    pinned.execute_batch("COMMIT").expect("release");
    drop(pinned);
    fx.log.rotation_due(None, None, 0).expect("tick");
    assert_eq!(found(&fx, &sentinels(1)), Vec::<String>::new());
}

fn assert_scrubbed_row(fx: &Fx) {
    super::live::assert_scrubbed(&fx.stored(&Row::sentinel(1).frame_id));
}
