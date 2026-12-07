//! Story 23-4 — one cursor-driven export tick (D-23-4-03, -04, -06, -07, -08).
//!
//! A tick reads after the durable cursor from a live or quiesced audit log, hands one bounded
//! batch at a time to a [`BatchSink`] and persists the cursor after acknowledgement. The log
//! itself is the spool; a sink failure leaves the cursor at the last persisted batch.
//!
//! Journaled events carry deterministic payloads. The gap key commits with its row and
//! survives sealing; only durable cursor progress can retire it.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use maos_audit::insertion::{DispatchTicket, LogView};

use crate::cursor::{Cursor, CursorStore, Loaded, ResetReason};
use crate::{describe_backlog, Tick, SIEM_GAP_RETIRE_INTENT};

/// At most this many frames per batch (and so per TLS connection).
pub const MAX_BATCH_FRAMES: usize = 512;
/// At most this many bytes of projected syslog messages per batch. The RFC 5425 length
/// prefixes are transport framing. A message above this ceiling cannot be sent or split.
pub const MAX_BATCH_BYTES: usize = 1 << 20;
/// The typed code of a handoff the forget fence refused (a forget overlapped the batch).
pub const FENCED_CODE: &str = "siem_forget_fenced";
/// The typed code of a sink that stopped because shutdown was requested.
const CANCELLED_CODE: &str = "siem_export_cancelled";

/// The refusal of a stale batch: a source error, so the cursor stays and the next tick reads
/// the scrubbed log.
fn fenced() -> ExportError {
    ExportError::Source(maos_audit::AuditError::Row(
        "a forget completed after the batch was materialised; retry later".into(),
    ))
}

/// One row ready to leave the host over the network sink: the redacted projection as an
/// RFC 5424 syslog message that additionally carries the receiver's dedupe key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub insertion_id: i64,
    /// Hex `frame_id`: the receiver's dedupe key (CEF `externalId`).
    pub frame_id_hex: String,
    /// The RFC 5424 syslog message.
    pub syslog: String,
}

/// Why a sink did not acknowledge a batch. `code` is the typed, value-free reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinkFailure {
    pub code: &'static str,
}

impl SinkFailure {
    #[must_use]
    pub const fn new(code: &'static str) -> Self {
        Self { code }
    }
}

impl std::fmt::Display for SinkFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code)
    }
}

/// Somewhere a batch of frames goes.
pub trait BatchSink {
    /// What identifies the sink in the cursor (`tls://host:port`).
    fn identity(&self) -> String;
    /// Deliver `frames` and return only once the sink acknowledged all of them.
    ///
    /// # Errors
    /// Why the batch is not acknowledged; the caller re-sends it next tick.
    fn deliver(&mut self, frames: &[Frame]) -> Result<(), SinkFailure>;
    /// As [`Self::deliver`], except ownership of the batch must be handed off through
    /// `ticket` before it can be dispatched. The default hands off the frame slice;
    /// a sink with slow preparation can instead hand off its prepared buffer.
    /// No network I/O, copies or blocking queue operations are allowed in the handoff.
    ///
    /// # Errors
    /// As [`Self::deliver`], or [`FENCED_CODE`] when the handoff was refused.
    fn deliver_fenced(
        &mut self,
        frames: &[Frame],
        ticket: &DispatchTicket,
    ) -> Result<(), SinkFailure> {
        let accepted = ticket
            .handoff(|| frames)
            .map_err(|_| SinkFailure::new(FENCED_CODE))?;
        self.deliver(accepted)
    }
    /// Hand the sink the shutdown flag, so a wait inside `deliver` can end promptly.
    fn set_cancel(&mut self, _cancel: Arc<AtomicBool>) {}
}

/// Why the current step stopped; an earlier step may already have persisted the cursor.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    /// The log could not be read (never a gap: a registered segment that is missing is this).
    #[error("siem_source_unavailable: {0}")]
    Source(#[from] maos_audit::AuditError),
    /// The sink did not acknowledge a batch; `buffered` is the exact count of retained
    /// rows after the cursor, or `None` if the source could not be counted.
    #[error("{failure}; {} record(s) remain after the cursor", describe_backlog(*buffered))]
    Sink {
        failure: SinkFailure,
        buffered: Option<u64>,
    },
    /// The next projected syslog frame exceeds the singleton ceiling; the cursor stays.
    /// `buffered` is the exact count of deliverable rows after the cursor (the refused one
    /// included), or `None` when the log could not be counted (unknown, never 0).
    #[error("siem_frame_too_large: next syslog message exceeds 1 MiB; {} record(s) remain after the cursor", describe_backlog(*buffered))]
    FrameTooLarge { buffered: Option<u64> },
    /// A gap/reset row or the retirement of a durably covered gap key failed.
    #[error("siem_journal_failed: {0}")]
    Journal(String),
    /// The cursor file could not be written or moved aside.
    #[error("siem_cursor_io: {0}")]
    Cursor(#[source] std::io::Error),
    /// The cursor file could not be read (not a content problem: nothing is reset).
    #[error("siem_cursor_io: cursor file unreadable ({0:?})")]
    CursorRead(std::io::ErrorKind),
    /// The shutdown flag was raised.
    #[error("siem_export_cancelled")]
    Cancelled,
}

impl ExportError {
    /// The typed, value-free reason (one line per distinct reason in the consumer).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Source(_) => "siem_source_unavailable",
            Self::Sink { failure, .. } => failure.code,
            Self::FrameTooLarge { .. } => "siem_frame_too_large",
            Self::Journal(_) => "siem_journal_failed",
            Self::Cursor(_) | Self::CursorRead(_) => "siem_cursor_io",
            Self::Cancelled => "siem_export_cancelled",
        }
    }

    /// Rows left after the cursor when the sink refused: `None` when that count could not be
    /// read (unknown, never 0), and for every other reason.
    #[must_use]
    pub fn buffered(&self) -> Option<u64> {
        match self {
            Self::Sink { buffered, .. } | Self::FrameTooLarge { buffered } => *buffered,
            _ => None,
        }
    }
}

/// A tick that stopped on an error, with everything it completed before that: the typed
/// lines of a gap or reset journaled earlier in the tick are not lost to the failure.
#[derive(Debug)]
pub struct TickFailure {
    pub error: ExportError,
    pub tick: Tick,
}

impl TickFailure {
    #[must_use]
    pub fn code(&self) -> &'static str {
        self.error.code()
    }

    #[must_use]
    pub fn buffered(&self) -> Option<u64> {
        self.error.buffered()
    }
}

impl std::fmt::Display for TickFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.error.fmt(f)
    }
}

impl std::error::Error for TickFailure {}

/// Journals `siem.gap` or `siem.cursor.reset`, or retires gap keys on
/// [`SIEM_GAP_RETIRE_INTENT`]. The audit payloads are deterministic for deduplication.
pub type Journal<'a> = &'a dyn Fn(&str, serde_json::Value) -> Result<(), String>;

/// [`run_tick_cancellable`] with a flag that is never raised.
///
/// # Errors
/// [`TickFailure`]; the cursor stays at the last acknowledged batch.
pub fn run_tick(
    source: &Path,
    store: &CursorStore,
    sink: &mut dyn BatchSink,
    journal: Journal<'_>,
) -> Result<Tick, TickFailure> {
    run_tick_cancellable(source, store, sink, journal, &AtomicBool::new(false))
}

/// Run one tick against `source` (a quiesced copy of the log: see `maos-audit`'s
/// `insertion` module) until the log is exhausted, a batch is not acknowledged, or `cancel`
/// is raised (checked before every batch).
///
/// # Errors
/// [`TickFailure`]; the cursor stays at the last acknowledged batch.
pub fn run_tick_cancellable(
    source: &Path,
    store: &CursorStore,
    sink: &mut dyn BatchSink,
    journal: Journal<'_>,
    cancel: &AtomicBool,
) -> Result<Tick, TickFailure> {
    run_with(source, false, None, store, sink, journal, cancel)
}

/// Run one tick against the LIVE log a daemon is writing (Story 23-4 review round 3): no
/// snapshot copy. Each batch's live read transaction ends and the sealed generation is
/// rechecked before sink I/O. A cheap idle tick probes just the newest live row.
///
/// # Errors
/// [`TickFailure`]; the cursor stays at the last acknowledged batch.
pub fn run_tick_live(
    db: &Path,
    store: &CursorStore,
    sink: &mut dyn BatchSink,
    journal: Journal<'_>,
    cancel: &AtomicBool,
    idle: &IdleGuard,
) -> Result<Tick, TickFailure> {
    run_with(db, true, Some(idle), store, sink, journal, cancel)
}

/// Every this-many-th consecutive idle tick runs the FULL path (all sources opened, anchor
/// and registry checked) instead of the one-row probe.
pub const FULL_CHECK_EVERY_IDLE_TICKS: u32 = 60;

/// Counts idle ticks so the cheap probe cannot hide a diagnostic forever, and latches a
/// failing full path: while the last FULL check failed, every tick takes the full path (the
/// cheap probe verifies nothing, so it must not report recovery).
#[derive(Debug, Default)]
pub struct IdleGuard {
    ticks: std::sync::atomic::AtomicU32,
    failing: AtomicBool,
    last_cheap: AtomicBool,
    /// The current daemon run has already retired keys through its initial durable cursor.
    gap_recovery_checked: AtomicBool,
}

impl IdleGuard {
    /// `true` when this idle tick may take the cheap path: not while a full check is failing,
    /// and never on every [`FULL_CHECK_EVERY_IDLE_TICKS`]-th one.
    fn may_skip(&self) -> bool {
        !self.failing.load(Ordering::Relaxed)
            && self.ticks.fetch_add(1, Ordering::Relaxed) % FULL_CHECK_EVERY_IDLE_TICKS
                != FULL_CHECK_EVERY_IDLE_TICKS - 1
    }
}

fn run_with(
    source: &Path,
    live: bool,
    idle: Option<&IdleGuard>,
    store: &CursorStore,
    sink: &mut dyn BatchSink,
    journal: Journal<'_>,
    cancel: &AtomicBool,
) -> Result<Tick, TickFailure> {
    let mut tick = Tick::default();
    let outcome = drive(
        source,
        live,
        idle,
        store,
        sink,
        journal,
        cancel,
        &mut tick,
        || {},
    );
    if let (true, Some(idle)) = (live, idle) {
        // A cheap idle tick verified nothing: it neither clears nor sets the latch. Only a
        // FULL path success clears a failure only the full path could have found.
        let cheap = idle.last_cheap.swap(false, Ordering::Relaxed);
        match &outcome {
            Ok(()) if !cheap => idle.failing.store(false, Ordering::Relaxed),
            Ok(()) => {}
            Err(_) => idle.failing.store(true, Ordering::Relaxed),
        }
    }
    match outcome {
        Ok(()) => Ok(tick),
        Err(error) => Err(TickFailure { error, tick }),
    }
}

fn open_view(source: &Path, live: bool, cancel: &AtomicBool) -> Result<LogView, ExportError> {
    let stop = || cancel.load(Ordering::SeqCst);
    if stop() {
        return Err(ExportError::Cancelled);
    }
    if live {
        LogView::open_live_cancellable(source, &stop)?.ok_or(ExportError::Cancelled)
    } else {
        Ok(LogView::open(source)?)
    }
}

#[allow(clippy::too_many_arguments)]
fn drive(
    source: &Path,
    live: bool,
    idle: Option<&IdleGuard>,
    store: &CursorStore,
    sink: &mut dyn BatchSink,
    journal: Journal<'_>,
    cancel: &AtomicBool,
    tick: &mut Tick,
    before_dispatch: impl Fn(),
) -> Result<(), ExportError> {
    let loaded = store.load();
    // The idle probe: the newest live row IS the row the cursor names (same insertion id AND
    // same frame id), so there is nothing after the cursor. No view, no segment is opened and
    // no file is created. A different frame id at that id (a restored log) falls through to
    // the full path, which resets and journals; and every `FULL_CHECK_EVERY_IDLE_TICKS`-th
    // idle tick takes the full path anyway, so a missing segment or a registry change is
    // diagnosed within a bounded number of ticks.
    if let (true, Some(idle)) = (live, idle) {
        if let Loaded::Valid(cursor) = &loaded {
            if let (Some(frame), Some((id, latest))) =
                (&cursor.frame_id, LogView::live_latest(source)?)
            {
                if id == cursor.insertion_id && &latest == frame && idle.may_skip() {
                    idle.last_cheap.store(true, Ordering::Relaxed);
                    return Ok(());
                }
            }
        }
    }
    let mut pending = Some(loaded);
    let mut after = 0_i64;
    let sink_tag = store.sink_hash();
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(ExportError::Cancelled);
        }
        // One view per batch: for a live log it holds ONE read transaction until it is
        // dropped below, before the sink is touched.
        let view = open_view(source, live, cancel)?;
        if let Some(loaded) = pending.take() {
            after = match loaded {
                Loaded::Absent => {
                    if let Some(idle) = idle {
                        idle.gap_recovery_checked.store(true, Ordering::Relaxed);
                    }
                    0
                }
                Loaded::Io(kind) => return Err(ExportError::CursorRead(kind)),
                Loaded::Valid(cursor) => match check_anchor(&view, &cursor)? {
                    None => {
                        if cursor.frame_id.is_none()
                            || idle.is_some_and(|i| !i.gap_recovery_checked.load(Ordering::Relaxed))
                        {
                            // A prior rename may have needed a later directory barrier;
                            // load settled it, and check_anchor validated this log.
                            after = cursor.insertion_id;
                            drop(view);
                            retire_gaps(journal, sink_tag, after)?;
                            if let Some(idle) = idle {
                                idle.gap_recovery_checked.store(true, Ordering::Relaxed);
                            }
                            continue;
                        }
                        cursor.insertion_id
                    }
                    Some(reason) => {
                        // Decided: release the read transaction, THEN journal and move the
                        // cursor aside, and start over from the oldest retained row.
                        drop(view);
                        reset(store, journal, reason, tick)?;
                        after = 0;
                        continue;
                    }
                },
                Loaded::Rejected(reason) => {
                    drop(view);
                    reset(store, journal, reason, tick)?;
                    after = 0;
                    continue;
                }
            };
        }
        // Expired ranges in insertion order, re-read for every batch (a segment may expire
        // mid-tick). Expiry need not remove a prefix (a legal hold can keep an older
        // segment), so retained rows below a range are delivered BEFORE the cursor may pass
        // the range; each range is journaled only when the next row to send lies beyond it.
        let ranges = view.expired_ranges_after(after)?;
        let gap = ranges.iter().find(|range| range.last_rowid > after);
        let through = gap.map_or(i64::MAX, |range| range.first_rowid.saturating_sub(1));
        let (rows, mut oversize) =
            view.read_export_batch(after, through, MAX_BATCH_FRAMES, MAX_BATCH_BYTES)?;
        if let Some(range) = gap {
            if rows.is_empty() && !oversize {
                let from = range.first_rowid.max(after.saturating_add(1));
                // The transition is DECIDED: end the read transaction BEFORE executing it
                // (the journal write, the cursor file and its directory sync), so no WAL
                // reader is held while a writer or a rotation checkpoint is waited for.
                let (to, seq) = (range.last_rowid, range.seq);
                drop(view);
                journal(
                    "siem.gap",
                    serde_json::json!({
                        "from": from,
                        "to": to,
                        "segment_seq": seq,
                        "sink": sink_tag,
                    }),
                )
                .map_err(ExportError::Journal)?;
                after = to;
                // The typed line is queued BEFORE the cursor is persisted: a rename that
                // succeeds and a directory sync that then fails must not swallow it (the next
                // tick loads the moved cursor and would never emit it).
                tick.notes.push(format!(
                    "siem_gap: ids {from}..={to} of expired segment {seq} were not covered by the durable cursor"
                ));
                store
                    .save(&Cursor {
                        insertion_id: after,
                        frame_id: None,
                    })
                    .map_err(ExportError::Cursor)?;
                retire_gaps(journal, sink_tag, after)?;
                continue;
            }
        }
        // Project within the actual syslog byte budget, including any escaping expansion.
        let mut frames = Vec::with_capacity(rows.len());
        let mut bytes = 0_usize;
        for row in rows {
            let Some(syslog) = crate::project_network_syslog(&row.entry, MAX_BATCH_BYTES - bytes)
            else {
                oversize = frames.is_empty();
                break;
            };
            bytes += syslog.len();
            frames.push(Frame {
                insertion_id: row.insertion_id,
                frame_id_hex: row.entry.frame_id_hex,
                syslog,
            });
        }
        // The immutable sealed handles can outlive a forget/expiry rename, and a live-only
        // scrub leaves the sealed identity unchanged. Validate (which ends the read
        // transaction and drops every handle) and keep only the fence ticket. The ticket is
        // then compared with forget completion at the sink's linearised handoff, under a
        // short mutex and never over TLS or a blocking queue.
        before_dispatch();
        // An oversize refusal counts on the SAME view that detected it, then validates that
        // view's generation, so a concurrent expiry cannot make the report describe another
        // backlog than the one the refusal saw.
        let oversize_backlog = if oversize {
            Some(count(&view, after, cancel)?)
        } else {
            None
        };
        let ticket = view.validate_for_dispatch(source)?;
        if let Some(buffered) = oversize_backlog {
            // Nothing was sent and the cursor did not move.
            return Err(ExportError::FrameTooLarge { buffered });
        }
        let Some(last) = frames.last() else {
            return Ok(());
        };
        if !ticket.is_current() {
            return Err(fenced());
        }
        if let Err(failure) = sink.deliver_fenced(&frames, &ticket) {
            if failure.code == FENCED_CODE {
                return Err(fenced());
            }
            // A stopping worker reports the cancellation alone: no diagnostics, no backlog scan.
            if failure.code == CANCELLED_CODE || cancel.load(Ordering::SeqCst) {
                return Err(ExportError::Cancelled);
            }
            // Count from a fresh view after the failed delivery, never while TLS is in flight.
            // The count is cancellable; a conflict or missing source is unknown, not zero.
            let buffered = backlog(source, live, after, cancel)?;
            return Err(ExportError::Sink { failure, buffered });
        }
        // An acknowledgement that raced a stop is not committed: the cursor is the only
        // authority, it stays, and the next run resends this batch (at-least-once).
        if cancel.load(Ordering::SeqCst) {
            return Err(ExportError::Cancelled);
        }
        after = last.insertion_id;
        store
            .save(&Cursor {
                insertion_id: last.insertion_id,
                frame_id: Some(last.frame_id_hex.clone()),
            })
            .map_err(ExportError::Cursor)?;
        tick.delivered += frames.len();
        tick.batches += 1;
    }
}

/// The exact count of deliverable rows after `after` on `view`: `None` when the log holds
/// conflicting identities or cannot be read (unknown, never 0). A raised `cancel` ends the
/// count as [`ExportError::Cancelled`].
fn count(view: &LogView, after: i64, cancel: &AtomicBool) -> Result<Option<u64>, ExportError> {
    let stop = || cancel.load(Ordering::SeqCst);
    match view.count_after_cancellable(after, &stop) {
        Ok(Some(count)) => Ok(Some(count)),
        Ok(None) => Err(ExportError::Cancelled),
        Err(_) => Ok(None),
    }
}

/// The backlog after `after` from a fresh view, whose generation is validated after the
/// count: a source replaced during the count reports unknown, never a stale number.
fn backlog(
    source: &Path,
    live: bool,
    after: i64,
    cancel: &AtomicBool,
) -> Result<Option<u64>, ExportError> {
    let view = match open_view(source, live, cancel) {
        Ok(view) => view,
        Err(ExportError::Cancelled) => return Err(ExportError::Cancelled),
        Err(_) => return Ok(None),
    };
    let counted = count(&view, after, cancel)?;
    Ok(view.validate_for_dispatch(source).ok().and(counted))
}

fn retire_gaps(journal: Journal<'_>, sink: &str, through: i64) -> Result<(), ExportError> {
    journal(
        SIEM_GAP_RETIRE_INTENT,
        serde_json::json!({ "sink": sink, "through": through }),
    )
    .map_err(ExportError::Journal)
}

/// `Some(reason)` when the log is not the one this cursor was taken from (D-23-4-07 A).
fn check_anchor(view: &LogView, cursor: &Cursor) -> Result<Option<ResetReason>, ExportError> {
    let anchor = view.probe_anchor(cursor.insertion_id)?;
    if cursor.insertion_id > anchor.high_water {
        return Ok(Some(ResetReason::AheadOfLog));
    }
    match (&cursor.frame_id, &anchor.frame_id_hex) {
        (Some(expected), Some(found)) if expected != found => Ok(Some(ResetReason::AnchorMismatch)),
        // A cursor parked after a gap names no row: it is only valid while an expired segment
        // still ends at it. A restored registry shows that segment unexpired again, and the
        // rows it held would be readable and never sent.
        (None, _)
            if cursor.insertion_id != 0
                && !view.expired_segment_ends_at(cursor.insertion_id)? =>
        {
            Ok(Some(ResetReason::GapEvidenceLost))
        }
        _ => Ok(None),
    }
}

/// D-23-4-08 A: journal, print, move the bad file aside and start from the oldest retained row.
fn reset(
    store: &CursorStore,
    journal: Journal<'_>,
    reason: ResetReason,
    tick: &mut Tick,
) -> Result<(), ExportError> {
    journal(
        "siem.cursor.reset",
        serde_json::json!({
            "reason": reason.code(),
            "sink": &store.sink_hash()[..16],
            "cursor": store.fingerprint(),
        }),
    )
    .map_err(ExportError::Journal)?;
    let code = reason.code();
    tick.notes.push(format!(
        "{code}: SIEM cursor reset journaled; moving the cursor aside"
    ));
    let now_ns = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    match store.move_aside(u64::try_from(now_ns).unwrap_or(u64::MAX)) {
        Ok(()) => tick.notes.push(format!(
            "{code}: the SIEM cursor was moved aside; every retained row is re-sent"
        )),
        Err(error) => {
            tick.notes.push(if store.barrier_owed() {
                format!(
                    "{code}: the SIEM cursor was moved aside; its directory sync is still owed (retried before the next tick trusts anything)"
                )
            } else {
                format!("{code}: moving the cursor aside FAILED (rename)")
            });
            return Err(ExportError::Cursor(error));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn a_completed_reseal_after_materialization_cannot_disclose_the_old_frame() {
        const SCHEMA: &str = "CREATE TABLE transparency_log (\
            frame_id BLOB NOT NULL PRIMARY KEY, timestamp_ns INTEGER NOT NULL, \
            spirit_pid INTEGER NOT NULL, boot_nonce INTEGER NOT NULL, capability_token BLOB, \
            kind INTEGER NOT NULL, intent TEXT NOT NULL, payload_redacted BLOB NOT NULL, \
            origin INTEGER NOT NULL);";

        fn write_segment(path: &Path, body: &[u8]) {
            let db = Connection::open(path).unwrap();
            db.execute_batch(SCHEMA).unwrap();
            db.execute(
                "INSERT INTO transparency_log VALUES (zeroblob(16), 1, 1, 1, NULL, 4, 'test', ?1, 0)",
                [body],
            )
            .unwrap();
        }

        #[derive(Default)]
        struct Recording(Vec<String>);
        impl BatchSink for Recording {
            fn identity(&self) -> String {
                "test:reseal".to_owned()
            }

            fn deliver(&mut self, frames: &[Frame]) -> Result<(), SinkFailure> {
                self.0
                    .extend(frames.iter().map(|frame| frame.syslog.clone()));
                Ok(())
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.sqlite");
        let segments = dir.path().join("segments");
        std::fs::create_dir(&segments).unwrap();
        let segment = segments.join("0000000001.sqlite");
        write_segment(&segment, b"PRESCRUB");
        let staged = segments.join("resealed");
        write_segment(&staged, b"SCRUBBED");
        let db = Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL;").unwrap();
        db.execute_batch(SCHEMA).unwrap();
        db.execute_batch(
            "CREATE TABLE transparency_log_segments (seq INTEGER, manifest_sha256 TEXT, \
             first_rowid INTEGER, last_rowid INTEGER, expired_at_ns INTEGER); \
             INSERT INTO transparency_log_segments VALUES (1, 'before', 1, 1, NULL);",
        )
        .unwrap();
        let mut sink = Recording::default();
        let store = CursorStore::beside(&path, &sink.identity());
        let journal = |_: &str, _: serde_json::Value| -> Result<(), String> {
            panic!("no transition should be journaled")
        };
        let cancel = AtomicBool::new(false);
        let error = drive(
            &path,
            true,
            None,
            &store,
            &mut sink,
            &journal,
            &cancel,
            &mut Tick::default(),
            || {
                std::fs::rename(&staged, &segment).unwrap();
                db.execute(
                    "UPDATE transparency_log_segments SET manifest_sha256 = 'after'",
                    [],
                )
                .unwrap();
            },
        )
        .expect_err("materialized pre-scrub bytes must be refused before dispatch");
        assert_eq!(error.code(), "siem_source_unavailable");
        assert!(sink.0.is_empty(), "no stale bytes reached the sink");
        assert!(!store.path().exists(), "the cursor did not move");

        let tick = run_tick_live(
            &path,
            &store,
            &mut sink,
            &journal,
            &cancel,
            &IdleGuard::default(),
        )
        .unwrap();
        assert_eq!(tick.delivered, 1);
        assert_eq!(sink.0.len(), 1);
        assert!(sink.0[0].contains("SCRUBBED"));
        assert!(!sink.0[0].contains("PRESCRUB"));
    }
}

#[cfg(test)]
mod forget_fence_tests {
    use super::*;
    use rusqlite::Connection;

    const SCHEMA: &str = "CREATE TABLE transparency_log (\
        frame_id BLOB NOT NULL PRIMARY KEY, timestamp_ns INTEGER NOT NULL, \
        spirit_pid INTEGER NOT NULL, boot_nonce INTEGER NOT NULL, capability_token BLOB, \
        kind INTEGER NOT NULL, intent TEXT NOT NULL, payload_redacted BLOB NOT NULL, \
        origin INTEGER NOT NULL);";

    /// Records what reached the wire. `before_handoff` runs just before the fence is asked,
    /// where a forget can complete after validation or after an accepted handoff.
    struct Fenced<'a> {
        wire: Vec<String>,
        before_handoff: Box<dyn FnMut() + 'a>,
        after_handoff: Box<dyn FnMut() + 'a>,
    }

    impl BatchSink for Fenced<'_> {
        fn identity(&self) -> String {
            "test:fence".to_owned()
        }

        fn deliver(&mut self, frames: &[Frame]) -> Result<(), SinkFailure> {
            self.wire
                .extend(frames.iter().map(|frame| frame.syslog.clone()));
            Ok(())
        }

        fn deliver_fenced(
            &mut self,
            frames: &[Frame],
            ticket: &DispatchTicket,
        ) -> Result<(), SinkFailure> {
            (self.before_handoff)();
            let accepted = ticket
                .handoff(|| frames)
                .map_err(|_| SinkFailure::new(FENCED_CODE))?;
            (self.after_handoff)();
            self.deliver(accepted)
        }
    }

    fn live_log(dir: &Path, body: &[u8]) -> (std::path::PathBuf, Connection) {
        let path = dir.join("audit.sqlite");
        let db = Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL;").unwrap();
        db.execute_batch(SCHEMA).unwrap();
        db.execute(
            "INSERT INTO transparency_log VALUES (zeroblob(16), 1, 1, 1, NULL, 4, 'test', ?1, 0)",
            [body],
        )
        .unwrap();
        (path, db)
    }

    #[test]
    fn a_live_only_scrub_after_validation_sends_nothing_and_retry_sends_the_scrubbed_form() {
        let dir = tempfile::tempdir().unwrap();
        let (path, db) = live_log(dir.path(), b"PRESCRUB");
        let fence = maos_domain::forget_fence::for_log(&path);
        let store = CursorStore::beside(&path, "test:fence");
        let journal = |_: &str, _: serde_json::Value| -> Result<(), String> {
            panic!("no transition should be journaled")
        };
        let cancel = AtomicBool::new(false);
        let mut sink = Fenced {
            wire: Vec::new(),
            before_handoff: Box::new(|| {
                let scrub = fence.begin_scrub();
                db.execute(
                    "UPDATE transparency_log SET payload_redacted = ?1",
                    [b"SCRUBBED".as_slice()],
                )
                .unwrap();
                drop(scrub);
            }),
            after_handoff: Box::new(|| {}),
        };
        let error = run_tick_live(
            &path,
            &store,
            &mut sink,
            &journal,
            &cancel,
            &IdleGuard::default(),
        )
        .expect_err("the overlapped batch is refused");
        assert_eq!(error.error.code(), "siem_source_unavailable");
        assert!(sink.wire.is_empty(), "no pre-forget bytes reached the sink");
        assert!(!store.path().exists(), "the cursor did not move");

        sink.before_handoff = Box::new(|| {});
        let tick = run_tick_live(
            &path,
            &store,
            &mut sink,
            &journal,
            &cancel,
            &IdleGuard::default(),
        )
        .unwrap();
        assert_eq!(tick.delivered, 1);
        assert!(sink.wire[0].contains("SCRUBBED") && !sink.wire[0].contains("PRESCRUB"));
    }

    #[test]
    fn a_forget_completing_after_the_handoff_does_not_unsend_the_batch() {
        let dir = tempfile::tempdir().unwrap();
        let (path, db) = live_log(dir.path(), b"PRESCRUB");
        let fence = maos_domain::forget_fence::for_log(&path);
        let store = CursorStore::beside(&path, "test:fence");
        let journal = |_: &str, _: serde_json::Value| -> Result<(), String> {
            panic!("no transition should be journaled")
        };
        let cancel = AtomicBool::new(false);
        let mut sink = Fenced {
            wire: Vec::new(),
            before_handoff: Box::new(|| {}),
            after_handoff: Box::new(|| {
                let scrub = fence.begin_scrub();
                db.execute(
                    "UPDATE transparency_log SET payload_redacted = ?1",
                    [b"SCRUBBED".as_slice()],
                )
                .unwrap();
                drop(scrub);
            }),
        };
        let tick = run_tick_live(
            &path,
            &store,
            &mut sink,
            &journal,
            &cancel,
            &IdleGuard::default(),
        )
        .unwrap();
        assert_eq!(tick.delivered, 1);
        assert!(
            sink.wire[0].contains("PRESCRUB"),
            "no remote retraction is claimed"
        );
        assert!(store.path().exists(), "the acknowledged cursor advanced");
    }
}
