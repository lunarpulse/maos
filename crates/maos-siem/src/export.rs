//! Story 23-4 — one cursor-driven export tick (D-23-4-03, -04, -06, -07, -08).
//!
//! A tick reads the quiesced log after the durable cursor, hands one bounded batch at a time
//! to a [`BatchSink`] and moves the cursor only after the sink acknowledged that batch. The
//! log itself is the spool: nothing is buffered beyond one batch, and a sink that stays down
//! leaves the cursor where it was.
//!
//! Journaled events (`siem.gap`, `siem.cursor.reset`) carry a deterministic payload (the sink
//! hash, the range or the bad cursor's fingerprint); the journal writer skips an insert whose
//! identical payload is already in the log. The guarantee is therefore: at most one row per
//! cursor transition, however many ticks fail on the cursor file in between or crash between
//! the journal write and the cursor write.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use maos_audit::insertion::LogView;

use crate::cursor::{Cursor, CursorStore, Loaded, ResetReason};

/// At most this many frames per batch (and so per TLS connection).
pub const MAX_BATCH_FRAMES: usize = 512;
/// At most this many bytes of frames per batch. A single row larger than this cannot be split
/// (RFC 5425 frames are whole log lines), so it goes alone: the one exception to the bound.
pub const MAX_BATCH_BYTES: usize = 1 << 20;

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
    /// Hand the sink the shutdown flag, so a wait inside `deliver` can end promptly.
    fn set_cancel(&mut self, _cancel: Arc<AtomicBool>) {}
}

/// The operator wording of a backlog count: exact, a lower bound, or unknown (never 0).
#[must_use]
pub fn describe_backlog(buffered: Option<u64>, at_least: bool) -> String {
    match (buffered, at_least) {
        (Some(count), true) => format!("at least {count}"),
        (Some(count), false) => count.to_string(),
        (None, _) => "an unknown number of".to_owned(),
    }
}

/// Why a tick stopped. None of these moves the cursor.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    /// The log could not be read (never a gap: a registered segment that is missing is this).
    #[error("siem_source_unavailable: {0}")]
    Source(#[from] maos_audit::AuditError),
    /// The sink did not acknowledge a batch; `buffered` rows lie after the cursor (at least
    /// that many when `at_least`; unknown when `None`).
    #[error("{failure}; {} record(s) remain after the cursor", describe_backlog(*buffered, *at_least))]
    Sink {
        failure: SinkFailure,
        buffered: Option<u64>,
        at_least: bool,
    },
    /// A `siem.gap` or `siem.cursor.reset` row could not be journaled.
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
            Self::Sink { buffered, .. } => *buffered,
            _ => None,
        }
    }

    /// `true` when [`ExportError::buffered`] is only a lower bound (the count was capped).
    #[must_use]
    pub fn buffered_is_lower_bound(&self) -> bool {
        matches!(self, Self::Sink { at_least: true, .. })
    }
}

/// What one tick did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Tick {
    /// Rows acknowledged by the sink.
    pub delivered: usize,
    pub batches: usize,
    /// Typed lines for the operator (gaps, resets), in the order they happened.
    pub notes: Vec<String>,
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

    /// `true` when [`TickFailure::buffered`] is a lower bound only.
    #[must_use]
    pub fn buffered_is_lower_bound(&self) -> bool {
        self.error.buffered_is_lower_bound()
    }
}

impl std::fmt::Display for TickFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.error.fmt(f)
    }
}

impl std::error::Error for TickFailure {}

/// Journals one operator-relevant event (`siem.gap`, `siem.cursor.reset`) into the live log.
/// The payload is deterministic: the writer must not insert a row whose intent and payload
/// already exist.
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
/// snapshot copy. Each batch is read through a fresh bounded read transaction that is
/// released BEFORE the sink is touched, so a stalled collector never pins a WAL read mark;
/// a tick with nothing after the cursor opens nothing but one `max(rowid)` probe.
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

/// At most this many rows are counted for the "records remain" figure of a sink failure.
pub const BACKLOG_COUNT_CAP: u64 = 5_000;

/// Counts idle ticks so the cheap probe cannot hide a diagnostic forever, and latches a
/// failing full path: while the last FULL check failed, every tick takes the full path (the
/// cheap probe verifies nothing, so it must not report recovery).
#[derive(Debug, Default)]
pub struct IdleGuard {
    ticks: std::sync::atomic::AtomicU32,
    failing: AtomicBool,
    last_cheap: AtomicBool,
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
    let outcome = drive(source, live, idle, store, sink, journal, cancel, &mut tick);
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

fn open_view(source: &Path, live: bool) -> Result<LogView, maos_audit::AuditError> {
    if live {
        LogView::open_live(source)
    } else {
        LogView::open(source)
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
    let sink_tag = &store.sink_hash()[..16];
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(ExportError::Cancelled);
        }
        // One view per batch: for a live log it holds ONE read transaction until it is
        // dropped below, before the sink is touched.
        let view = open_view(source, live)?;
        if let Some(loaded) = pending.take() {
            after = match loaded {
                Loaded::Absent => 0,
                Loaded::Io(kind) => return Err(ExportError::CursorRead(kind)),
                Loaded::Valid(cursor) => match check_anchor(&view, &cursor)? {
                    None => cursor.insertion_id,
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
        let mut rows = view.read_after(after, MAX_BATCH_FRAMES, MAX_BATCH_BYTES)?;
        if let Some(range) = gap {
            let from = range.first_rowid.max(after.saturating_add(1));
            rows.retain(|row| row.insertion_id < from);
            if rows.is_empty() {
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
                    "siem_gap: ids {from}..={to} of expired segment {seq} were never delivered"
                ));
                store
                    .save(&Cursor {
                        insertion_id: after,
                        frame_id: None,
                    })
                    .map_err(ExportError::Cursor)?;
                continue;
            }
        }
        // The read transaction ends here: rows are plain values from now on.
        drop(view);
        let mut frames = Vec::with_capacity(rows.len());
        let mut bytes = 0_usize;
        for row in rows {
            let syslog = crate::project_network_syslog(&row.entry);
            if !frames.is_empty() && bytes + syslog.len() > MAX_BATCH_BYTES {
                break;
            }
            bytes += syslog.len();
            frames.push(Frame {
                insertion_id: row.insertion_id,
                frame_id_hex: row.entry.frame_id_hex,
                syslog,
            });
        }
        let Some(last) = frames.last() else {
            return Ok(());
        };
        if let Err(failure) = sink.deliver(&frames) {
            // The backlog is counted through a fresh short view, bounded (a scan of a huge
            // backlog must not hold a read transaction); when the log cannot be read the
            // count is UNKNOWN, never zero.
            let counted = open_view(source, live)
                .and_then(|view| view.count_after_capped(after, BACKLOG_COUNT_CAP))
                .ok();
            let (buffered, at_least) = match counted {
                Some((count, capped)) => (Some(count), capped),
                None => (None, false),
            };
            return Err(ExportError::Sink {
                failure,
                buffered,
                at_least,
            });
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
