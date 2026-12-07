//! Story 23-4 (D-23-4-06 A, D-23-4-07 A) — the insertion-id reader the SIEM cursor resumes from.
//!
//! The insertion id is the SQLite rowid of the Transparency Log: ADR-072 keeps it through a
//! rotation (a sealed segment carries its rows' original ids) and `VACUUM INTO` copies it, so
//! it orders the merged view (sealed segments, then the live file) where a timestamp does
//! not. Rows come out through the same redaction mapper as
//! [`crate::query_with_redaction`]. Like it, [`LogView::open`] refuses a database with an
//! active WAL (ADR-028 D6), so a caller passes a quiesced copy or snapshot. Every source is then
//! opened `immutable=1`, so reading never creates a `-wal`/`-shm` sidecar that would make the
//! original database look un-quiesced to the next reader.

#[cfg(all(feature = "siem-fault-inject", not(debug_assertions)))]
compile_error!("siem-fault-inject is dev/CI-only and MUST NOT ship in release builds");

use std::convert::Infallible;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use rusqlite::{Connection, OptionalExtension};

use crate::{segment, AuditEntry, AuditError};

/// One row with its insertion id.
#[derive(Debug, Clone)]
pub struct InsertionRow {
    pub insertion_id: i64,
    pub entry: AuditEntry,
}

/// What the merged view holds at one insertion id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    /// `frame_id` (hex) of the row at the id, `None` when no readable source holds it.
    pub frame_id_hex: Option<String>,
    /// The highest insertion id the log has ever assigned that this view can see.
    pub high_water: i64,
}

/// An expired sealed segment: its rows left the view, its registry row stayed (ADR-072 §5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpiredRange {
    pub seq: i64,
    pub first_rowid: i64,
    pub last_rowid: i64,
}

/// Fixed per-row allowance added to a row's stored bytes when planning a batch against a byte
/// bound (the RFC 5424/CEF envelope around the payload).
const ROW_OVERHEAD_BYTES: usize = 600;

/// Every readable source of one Transparency Log: the live file (opened up front) and the
/// unexpired sealed segments, which are opened lazily, a bounded number at a time, and
/// re-validated against the identities recorded when the view was opened.
pub struct LogView {
    /// The live file (the registry lives in it); inside a read transaction for a live view.
    live: Connection,
    /// The sealed segments: no handle until one is needed, at most
    /// [`segment::MAX_OPEN_SEALED`] at once.
    sealed: segment::SealedSet,
    peak_lookahead: AtomicUsize,
    generation: Option<segment::SealedGeneration>,
    /// Forget-fence state captured BEFORE the sources were opened (live views only).
    fence: Option<maos_domain::forget_fence::Capture>,
}

/// What survives [`LogView::validate_for_dispatch`]: no SQLite handle, only the right to ask
/// the forget fence whether the validated batch may still be handed to a sink.
#[derive(Debug, Clone)]
pub struct DispatchTicket {
    fence: Option<maos_domain::forget_fence::Capture>,
}

impl DispatchTicket {
    /// A non-linearising early look: `false` when a forget completed since the view opened.
    #[must_use]
    pub fn is_current(&self) -> bool {
        self.fence.as_ref().is_none_or(|fence| fence.is_current())
    }

    /// Linearise the ownership handoff of the validated batch against forget completion.
    /// `take` runs under the fence mutex only when no forget overlapped the view: it MUST be
    /// bounded and nonblocking (no I/O, no lock, no copy). A quiesced-copy view carries no
    /// fence (the copy never changes) and always hands off.
    ///
    /// # Errors
    /// A forget began, ended or was running since the view was opened; `take` did not run.
    pub fn handoff<T>(&self, take: impl FnOnce() -> T) -> Result<T, AuditError> {
        match &self.fence {
            None => Ok(take()),
            Some(fence) => fence
                .handoff(take)
                .map_err(|stale| AuditError::Row(stale.to_string())),
        }
    }
}

struct Meta {
    id: i64,
    frame: Vec<u8>,
    bytes: usize,
    source: usize,
}

impl Drop for LogView {
    fn drop(&mut self) {
        if self.generation.is_some() {
            let _ = self.live.execute_batch("COMMIT");
        }
    }
}

/// The ordered merge's lookahead slots: one per source (sealed sources by sequence, the live
/// file last), each filled only when the source is ACTIVATED. A source is activated once its
/// registered first id is at or below the smallest loaded head (or nothing is loaded), so a
/// source that cannot yet contribute is never opened.
struct Heads<H> {
    slots: Vec<Option<H>>,
    /// `(first id, source)` of the sources not yet activated, the next one last.
    pending: Vec<(i64, usize)>,
}

impl<H> Heads<H> {
    fn new(view: &LogView, after: i64, through: i64) -> Self {
        let live = view.sealed.len();
        let mut pending: Vec<(i64, usize)> = (0..live)
            .filter_map(|source| {
                let (first, last) = view.sealed.bounds(source);
                (last > after && first <= through).then_some((first, source))
            })
            .collect();
        pending.push((i64::MIN, live));
        pending.sort_unstable_by_key(|entry| std::cmp::Reverse(*entry));
        let mut slots = Vec::new();
        slots.resize_with(live + 1, || None);
        Self { slots, pending }
    }

    /// The smallest loaded id after activating every source that could hold a smaller one.
    /// `fetch` may break (a cancellation): the break is returned at once and no further source
    /// is activated. A fetch that cannot break uses `Infallible`, which compiles the check away.
    fn min_id<B>(
        &mut self,
        after: i64,
        id_of: impl Fn(&H) -> i64,
        fetch: &mut impl FnMut(usize, i64) -> Result<ControlFlow<B, Option<H>>, AuditError>,
    ) -> Result<ControlFlow<B, Option<i64>>, AuditError> {
        loop {
            let min = self.slots.iter().flatten().map(&id_of).min();
            match self.pending.last() {
                Some(&(first, source)) if min.is_none_or(|min| first <= min) => {
                    self.pending.pop();
                    match fetch(source, after)? {
                        ControlFlow::Continue(head) => self.slots[source] = head,
                        ControlFlow::Break(stop) => return Ok(ControlFlow::Break(stop)),
                    }
                }
                _ => return Ok(ControlFlow::Continue(min)),
            }
        }
    }
}

impl LogView {
    /// Run `read` on one source: sealed sources by index (opened lazily, bounded), the live
    /// file at index `sealed.len()`.
    fn with_source<T>(
        &self,
        source: usize,
        read: impl FnOnce(&Connection) -> Result<T, AuditError>,
    ) -> Result<T, AuditError> {
        if source == self.sealed.len() {
            read(&self.live)
        } else {
            self.sealed.with(source, read)
        }
    }

    /// The sources that can hold an id above `after`: the sealed ones whose registered range
    /// ends beyond it, then the live file.
    fn relevant_sources(&self, after: i64) -> impl Iterator<Item = usize> + '_ {
        (0..self.sealed.len())
            .filter(move |&source| self.sealed.bounds(source).1 > after)
            .chain(std::iter::once(self.sealed.len()))
    }

    /// A sealed source's rows must lie inside its registered range, or the lazy merge's
    /// ordering assumption would not hold.
    fn check_range(&self, source: usize, id: i64) -> Result<(), AuditError> {
        if source < self.sealed.len() {
            let (first, last) = self.sealed.bounds(source);
            if id < first || id > last {
                return Err(AuditError::Row(format!(
                    "sealed segment row {id} lies outside its registered range {first}..={last}"
                )));
            }
        }
        Ok(())
    }
}

impl LogView {
    /// The next entry of `source` in `(after, through]`: one indexed lookup, no window.
    fn next_meta(
        &self,
        source: usize,
        after: i64,
        through: i64,
    ) -> Result<Option<Meta>, AuditError> {
        let meta = self.with_source(source, |conn| {
            let mut statement = conn
                .prepare_cached(
                    "SELECT rowid, frame_id, \
                     length(payload_redacted) + length(CAST(intent AS BLOB)) \
                     FROM transparency_log WHERE rowid > ?1 AND rowid <= ?2 \
                     ORDER BY rowid LIMIT 1",
                )
                .map_err(AuditError::Read)?;
            statement
                .query_row([after, through], |row| {
                    Ok(Meta {
                        id: row.get(0)?,
                        frame: row.get(1)?,
                        bytes: usize::try_from(row.get::<_, i64>(2)?).unwrap_or(usize::MAX),
                        source,
                    })
                })
                .optional()
                .map_err(AuditError::Read)
        })?;
        if let Some(meta) = &meta {
            self.check_range(source, meta.id)?;
        }
        Ok(meta)
    }

    /// The most lookahead entries the planner has held at once since this view opened (a
    /// memory proxy for tests: it is bounded by the number of sources).
    #[doc(hidden)]
    #[must_use]
    pub fn peak_lookahead(&self) -> usize {
        self.peak_lookahead.load(Ordering::Relaxed)
    }

    /// The most sealed-segment handles this view has held open at once (a descriptor proxy
    /// for tests: it never exceeds [`segment::MAX_OPEN_SEALED`]).
    #[doc(hidden)]
    #[must_use]
    pub fn peak_open_sealed(&self) -> usize {
        self.sealed.peak_open()
    }

    /// Open the view of `db_path`.
    ///
    /// # Errors
    /// A live file with an active WAL, or an unreadable source (a registered segment that is
    /// missing is an error: never a silently shorter log).
    pub fn open(db_path: &Path) -> Result<Self, AuditError> {
        crate::refuse_active_wal(db_path)?;
        let (live, sealed) = segment::open_log_view_immutable(db_path)?;
        Ok(Self {
            live,
            sealed,
            peak_lookahead: AtomicUsize::new(0),
            generation: None,
            fence: None,
        })
    }

    /// Open the view of a log a daemon is WRITING (Story 23-4 review round 3): the live file
    /// through a normal read-only connection and one read transaction, plus immutable sealed
    /// sources whose registered id ranges were validated against their files before that
    /// transaction began. The caller reads one bounded batch and consumes the view with
    /// [`Self::validate_for_dispatch`] before sink I/O, with no WAL read mark held over TLS.
    ///
    /// # Errors
    /// An unreadable source (a registered segment that is missing is an error), or a sealed
    /// file that does not hold its registered range.
    pub fn open_live(db_path: &Path) -> Result<Self, AuditError> {
        Self::open_live_paused(db_path, &|| {}, &|| {})
    }

    /// As [`LogView::open_live`], polling `cancel` before each sealed file is validated:
    /// `Ok(None)` when it answered `true` (nothing is held then).
    ///
    /// # Errors
    /// As [`LogView::open_live`].
    pub fn open_live_cancellable(
        db_path: &Path,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Option<Self>, AuditError> {
        Self::open_live_sources(db_path, cancel, &|| {}, &|| {})
    }

    /// As [`LogView::open_live`], with test seams: `after_list` runs after the segment list is
    /// read and before any segment is touched, `after_open` after the sealed ranges were
    /// validated and while NO read transaction is held yet.
    ///
    /// # Errors
    /// An unreadable source, or a registry that kept changing under the read.
    #[doc(hidden)]
    pub fn open_live_paused(
        db_path: &Path,
        after_list: &dyn Fn(),
        after_open: &dyn Fn(),
    ) -> Result<Self, AuditError> {
        Ok(
            Self::open_live_sources(db_path, &|| false, after_list, after_open)?
                .expect("an open that is never cancelled completes"),
        )
    }

    fn open_live_sources(
        db_path: &Path,
        cancel: &dyn Fn() -> bool,
        after_list: &dyn Fn(),
        after_open: &dyn Fn(),
    ) -> Result<Option<Self>, AuditError> {
        // BEFORE any source is opened: a forget completing after this point is detected at
        // handoff, one completing before it is already in the snapshot.
        let fence = maos_domain::forget_fence::for_log(db_path).capture();
        let Some(live) =
            segment::open_log_sources_live_with(db_path, cancel, after_list, after_open)?
        else {
            return Ok(None);
        };
        Ok(Some(Self {
            live: live.live,
            sealed: live.sealed,
            peak_lookahead: AtomicUsize::new(0),
            generation: Some(live.generation),
            fence: Some(fence),
        }))
    }

    /// End the WAL read transaction and check the dimensions of sealed-source identity
    /// again, after the batch was materialized. Consumes the view so no SQLite read mark
    /// or handle stays open across dispatch. The returned ticket then decides the handoff
    /// against forget completion, which also covers a live-only scrub the sealed identity
    /// cannot see.
    ///
    /// # Errors
    /// A read error, or a generation that changed since the snapshot opened.
    pub fn validate_for_dispatch(mut self, db_path: &Path) -> Result<DispatchTicket, AuditError> {
        if let Some(generation) = self.generation.take() {
            let live = &self.live;
            live.execute_batch("COMMIT").map_err(AuditError::Read)?;
            if !generation.matches(db_path, live)? {
                return Err(AuditError::Row(
                    "sealed segment generation changed before SIEM dispatch; retry later".into(),
                ));
            }
        }
        Ok(DispatchTicket {
            fence: self.fence.take(),
        })
    }

    /// The highest insertion id in the LIVE file (`None` when it holds no row): one indexed
    /// lookup through a normal read-only connection that holds nothing afterwards. The cheap
    /// idle probe of an export tick.
    ///
    /// # Errors
    /// The file cannot be opened or read.
    pub fn live_high_water(db_path: &Path) -> Result<Option<i64>, AuditError> {
        let conn = segment::open_ro_live(db_path).map_err(AuditError::Open)?;
        conn.query_row("SELECT max(rowid) FROM transparency_log", [], |row| {
            row.get(0)
        })
        .map_err(AuditError::Read)
    }

    /// The newest row of the LIVE file as `(insertion id, frame id hex)`: ONE indexed lookup,
    /// so the idle probe compares the id AND the frame the cursor names (a restored log that
    /// ends at the same id has another frame).
    ///
    /// # Errors
    /// The file cannot be opened or read.
    pub fn live_latest(db_path: &Path) -> Result<Option<(i64, String)>, AuditError> {
        let conn = segment::open_ro_live(db_path).map_err(AuditError::Open)?;
        let found: Option<(i64, Vec<u8>)> = conn
            .query_row(
                "SELECT rowid, frame_id FROM transparency_log ORDER BY rowid DESC LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(AuditError::Read)?;
        Ok(found.map(|(id, frame)| (id, crate::hex_encode(&frame))))
    }

    /// The sanctioned, redaction-applying read: rows with `insertion_id > after`, in
    /// insertion-id order across every source, at most `max_rows` of them and, once the first
    /// row is taken, no more than about `max_bytes` of stored payload (each row also counts a
    /// fixed envelope allowance). A single row larger than `max_bytes` is returned alone: a
    /// log row cannot be split. Only the chosen rows are materialised, so memory is bounded by
    /// the batch, never by the number of sources or the size of the backlog.
    ///
    /// # Errors
    /// A read failure of any source, or two sources holding the same insertion id under
    /// different `frame_id`s (a corrupt or tampered set of segments).
    pub fn read_after(
        &self,
        after: i64,
        max_rows: usize,
        max_bytes: usize,
    ) -> Result<Vec<InsertionRow>, AuditError> {
        self.read_window(after, i64::MAX, max_rows, max_bytes, false)
            .map(|(rows, _)| rows)
    }

    /// Plan an export batch up to `through`. If the first candidate's stored fields
    /// already exceed the frame limit, return an empty batch and `true` without
    /// allocating its body. CEF escaping and the syslog envelope only add bytes.
    ///
    /// # Errors
    /// As [`Self::read_after`].
    pub fn read_export_batch(
        &self,
        after: i64,
        through: i64,
        max_rows: usize,
        max_bytes: usize,
    ) -> Result<(Vec<InsertionRow>, bool), AuditError> {
        self.read_window(after, through, max_rows, max_bytes, true)
    }

    fn read_window(
        &self,
        after: i64,
        through: i64,
        max_rows: usize,
        max_bytes: usize,
        hard_limit: bool,
    ) -> Result<(Vec<InsertionRow>, bool), AuditError> {
        if max_rows == 0 {
            return Ok((Vec::new(), false));
        }
        // Pass 1: a bounded ordered k-way merge over the sources. Each ACTIVATED source holds
        // ONE lookahead entry (ids, frame id and size only), so the planner's memory is the
        // number of activated sources plus the chosen rows, never the backlog or a per-source
        // row window. A sealed source is activated (opened) only once its registered first id
        // can precede the next candidate, and not at all when it ends at or before `after`, so
        // the open handles stay bounded however many segments the cursor skips.
        let mut fetch = |source: usize, from: i64| {
            self.next_meta(source, from, through)
                .map(ControlFlow::<Infallible, _>::Continue)
        };
        let mut heads: Heads<Meta> = Heads::new(self, after, through);
        let mut chosen: Vec<Meta> = Vec::new();
        let mut planned = 0_usize;
        loop {
            let id = match heads.min_id(after, |meta| meta.id, &mut fetch)? {
                ControlFlow::Continue(Some(id)) => id,
                ControlFlow::Continue(None) => break,
                ControlFlow::Break(never) => match never {},
            };
            self.peak_lookahead
                .fetch_max(heads.slots.iter().flatten().count(), Ordering::Relaxed);
            // Every source holding `id` must hold the same frame; the first one is kept.
            let mut taken: Option<Meta> = None;
            for source in 0..heads.slots.len() {
                if heads.slots[source]
                    .as_ref()
                    .is_some_and(|meta| meta.id == id)
                {
                    let meta = heads.slots[source].take().expect("checked");
                    heads.slots[source] = match fetch(source, id)? {
                        ControlFlow::Continue(head) => head,
                        ControlFlow::Break(never) => match never {},
                    };
                    match &taken {
                        Some(first) if first.frame != meta.frame => {
                            return Err(AuditError::Row(format!(
                                "insertion id {id} is held by two different frames"
                            )));
                        }
                        Some(_) => {}
                        None => taken = Some(meta),
                    }
                }
            }
            let meta = taken.expect("a head held the minimum id");
            if hard_limit && meta.bytes > max_bytes {
                if chosen.is_empty() {
                    return Ok((Vec::new(), true));
                }
                break;
            }
            let cost = meta.bytes.saturating_add(ROW_OVERHEAD_BYTES);
            if !chosen.is_empty() && planned.saturating_add(cost) > max_bytes {
                break;
            }
            planned = planned.saturating_add(cost);
            chosen.push(meta);
            if chosen.len() >= max_rows {
                break;
            }
        }
        // Pass 2: only the chosen rows, in full.
        let mut rows = Vec::with_capacity(chosen.len());
        for meta in chosen {
            let row = self.with_source(meta.source, |conn| {
                let mut statement = conn
                    .prepare_cached(
                        "SELECT frame_id, timestamp_ns, spirit_pid, boot_nonce, capability_token, \
                         kind, intent, payload_redacted, rowid FROM transparency_log \
                         WHERE rowid = ?1",
                    )
                    .map_err(AuditError::Read)?;
                statement
                    .query_row([meta.id], |row| {
                        Ok(InsertionRow {
                            entry: sanctioned_entry(row)?,
                            insertion_id: row.get(8)?,
                        })
                    })
                    .map_err(AuditError::Read)
            })?;
            rows.push(row);
        }
        Ok((rows, false))
    }

    /// How many DELIVERABLE identities lie after `after` (what a down sink leaves buffered in
    /// the log itself): an insertion id held by several sources counts once, exactly as the
    /// export merge delivers it.
    ///
    /// # Errors
    /// A read failure of any source, or two sources holding one insertion id under different
    /// frames: delivery refuses that set, so the count is unknown, never a number.
    pub fn count_after(&self, after: i64) -> Result<u64, AuditError> {
        Ok(self
            .count_after_cancellable(after, &|| false)?
            .expect("a count that is never stopped completes"))
    }

    /// As [`Self::count_after`], polling `stop` between bounded steps so a long count can end
    /// on shutdown: `Ok(None)` when `stop` answered `true` before the count completed.
    ///
    /// Sources whose remaining id ranges are pairwise disjoint (the normal rotated layout)
    /// are counted in bounded id-ordered chunks with no per-row state. Overlapping ranges
    /// fall back to the delivery merge with one lookahead identity per source.
    ///
    /// # Errors
    /// As [`Self::count_after`].
    pub fn count_after_cancellable(
        &self,
        after: i64,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<u64>, AuditError> {
        let mut spans: Vec<(i64, i64)> = Vec::new();
        for source in self.relevant_sources(after) {
            if stop() {
                return Ok(None);
            }
            // Two separate indexed endpoint lookups: one `min(rowid), max(rowid)` query scans
            // the whole range above `after` before `stop` can be polled. A sealed source's
            // range was validated against its file at open, so a source that begins above
            // `after` needs no read and one that straddles it needs only its low endpoint.
            let sealed_bounds = (source < self.sealed.len()).then(|| self.sealed.bounds(source));
            let low: Option<i64> = match sealed_bounds {
                Some((first, _)) if first > after => Some(first),
                _ => self.with_source(source, |conn| {
                    conn.prepare_cached(
                        "SELECT rowid FROM transparency_log WHERE rowid > ?1 \
                         ORDER BY rowid ASC LIMIT 1",
                    )
                    .and_then(|mut statement| {
                        statement.query_row([after], |row| row.get(0)).optional()
                    })
                    .map_err(AuditError::Read)
                })?,
            };
            if stop() {
                return Ok(None);
            }
            let high: Option<i64> = match (low, sealed_bounds) {
                (None, _) => None,
                (Some(_), Some((_, last))) => Some(last),
                (Some(_), None) => self.with_source(source, |conn| {
                    conn.prepare_cached(
                        "SELECT rowid FROM transparency_log ORDER BY rowid DESC LIMIT 1",
                    )
                    .and_then(|mut statement| statement.query_row([], |row| row.get(0)).optional())
                    .map_err(AuditError::Read)
                })?,
            };
            if let (Some(low), Some(high)) = (low, high) {
                spans.push((low, high));
            }
        }
        spans.sort_unstable();
        if spans.windows(2).all(|pair| pair[0].1 < pair[1].0) {
            self.count_disjoint(after, stop)
        } else {
            self.count_merged(after, stop)
        }
    }

    /// Sum of the per-source counts, each taken in id-ordered chunks of bounded work.
    fn count_disjoint(
        &self,
        after: i64,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<u64>, AuditError> {
        const CHUNK: i64 = 8192;
        let mut total: u64 = 0;
        for source in self.relevant_sources(after) {
            let mut from = after;
            loop {
                if stop() {
                    return Ok(None);
                }
                let (count, last): (i64, Option<i64>) = self.with_source(source, |conn| {
                    conn.prepare_cached(
                        "SELECT count(*), max(rowid) FROM (SELECT rowid FROM transparency_log \
                         WHERE rowid > ?1 ORDER BY rowid LIMIT ?2)",
                    )
                    .and_then(|mut statement| {
                        statement.query_row([from, CHUNK], |row| Ok((row.get(0)?, row.get(1)?)))
                    })
                    .map_err(AuditError::Read)
                })?;
                total = total.saturating_add(count.max(0) as u64);
                match last {
                    Some(last) if count >= CHUNK => from = last,
                    _ => break,
                }
            }
        }
        Ok(Some(total))
    }

    /// The delivery merge without materialising rows: one lookahead identity per ACTIVATED
    /// source (a sealed source is read only once its registered range can hold the next id).
    fn count_merged(&self, after: i64, stop: &dyn Fn() -> bool) -> Result<Option<u64>, AuditError> {
        // `stop` is polled before EVERY source read (an activation or a duplicate refill) and a
        // stop breaks out of the merge at once, so it never waits behind opening further sealed
        // files. Identities already loaded are still compared (memory only), so a conflict
        // that was observed is reported rather than hidden by the stop.
        let mut fetch = |source: usize,
                         after: i64|
         -> Result<ControlFlow<(), Option<(i64, Vec<u8>)>>, AuditError> {
            if stop() {
                return Ok(ControlFlow::Break(()));
            }
            let head: Option<(i64, Vec<u8>)> = self.with_source(source, |conn| {
                conn.prepare_cached(
                    "SELECT rowid, frame_id FROM transparency_log WHERE rowid > ?1 \
                     ORDER BY rowid LIMIT 1",
                )
                .and_then(|mut statement| {
                    statement
                        .query_row([after], |row| Ok((row.get(0)?, row.get(1)?)))
                        .optional()
                })
                .map_err(AuditError::Read)
            })?;
            if let Some((id, _)) = &head {
                self.check_range(source, *id)?;
            }
            Ok(ControlFlow::Continue(head))
        };
        let mut heads: Heads<(i64, Vec<u8>)> = Heads::new(self, after, i64::MAX);
        let mut total: u64 = 0;
        loop {
            if stop() {
                return Ok(None);
            }
            let id = match heads.min_id(after, |head| head.0, &mut fetch)? {
                ControlFlow::Break(()) => return Ok(None),
                ControlFlow::Continue(None) => return Ok(Some(total)),
                ControlFlow::Continue(Some(id)) => id,
            };
            let mut first: Option<Vec<u8>> = None;
            for source in 0..heads.slots.len() {
                if heads.slots[source]
                    .as_ref()
                    .is_some_and(|held| held.0 == id)
                {
                    let (_, frame) = heads.slots[source].take().expect("checked");
                    match &first {
                        Some(kept) if *kept != frame => {
                            return Err(AuditError::Row(format!(
                                "insertion id {id} is held by two different frames"
                            )));
                        }
                        Some(_) => {}
                        None => first = Some(frame),
                    }
                    match fetch(source, id)? {
                        ControlFlow::Continue(head) => heads.slots[source] = head,
                        ControlFlow::Break(()) => return Ok(None),
                    }
                }
            }
            total = total.saturating_add(1);
        }
    }

    /// The row at `insertion_id`, if any readable source holds it, and the view's high water.
    ///
    /// # Errors
    /// A read failure of any source.
    pub fn probe_anchor(&self, insertion_id: i64) -> Result<Anchor, AuditError> {
        let mut frame_id_hex = None;
        let mut high_water = 0_i64;
        // A sealed segment is consulted only when its registered range covers the id; its
        // contribution to the high water is the registry's `last_rowid` (read below), so the
        // probe never opens a segment it does not need.
        for source in 0..=self.sealed.len() {
            if source < self.sealed.len() {
                let (first, last) = self.sealed.bounds(source);
                if insertion_id < first || insertion_id > last {
                    continue;
                }
            }
            let found: Option<Vec<u8>> = self.with_source(source, |conn| {
                match conn.query_row(
                    "SELECT frame_id FROM transparency_log WHERE rowid = ?1",
                    [insertion_id],
                    |row| row.get(0),
                ) {
                    Ok(blob) => Ok(Some(blob)),
                    Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
                    Err(error) => Err(AuditError::Read(error)),
                }
            })?;
            if let Some(blob) = found {
                frame_id_hex = Some(crate::hex_encode(&blob));
            }
        }
        let max: Option<i64> = self
            .live
            .query_row("SELECT max(rowid) FROM transparency_log", [], |row| {
                row.get(0)
            })
            .map_err(AuditError::Read)?;
        high_water = high_water.max(max.unwrap_or(0));
        for range in self.registry(false)? {
            high_water = high_water.max(range.last_rowid);
        }
        Ok(Anchor {
            frame_id_hex,
            high_water,
        })
    }

    /// Expired segments whose ids reach beyond `after`, in insertion order (D-23-4-06 A: the
    /// rows are gone, so the exporter journals a gap rather than pretending they were
    /// delivered). Expiry need not remove a prefix: a legal hold can keep an older segment.
    ///
    /// # Errors
    /// A read failure of the live file's registry.
    pub fn expired_ranges_after(&self, after: i64) -> Result<Vec<ExpiredRange>, AuditError> {
        let mut ranges: Vec<ExpiredRange> = self
            .registry(true)?
            .into_iter()
            .filter(|range| range.last_rowid > after)
            .collect();
        ranges.sort_by_key(|range| (range.first_rowid, range.seq));
        Ok(ranges)
    }

    /// Whether some CURRENTLY expired segment ends exactly at `insertion_id` (the evidence
    /// behind a cursor the exporter parked after a gap).
    ///
    /// # Errors
    /// A read failure of the live file's registry.
    pub fn expired_segment_ends_at(&self, insertion_id: i64) -> Result<bool, AuditError> {
        Ok(self
            .registry(true)?
            .iter()
            .any(|range| range.last_rowid == insertion_id))
    }

    /// The segment registry lives in the live file, the last source.
    fn registry(&self, expired_only: bool) -> Result<Vec<ExpiredRange>, AuditError> {
        let live = &self.live;
        let registered: bool = live
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' \
                 AND name='transparency_log_segments')",
                [],
                |row| row.get(0),
            )
            .map_err(AuditError::Read)?;
        if !registered {
            return Ok(Vec::new());
        }
        let sql = if expired_only {
            "SELECT seq, first_rowid, last_rowid FROM transparency_log_segments \
             WHERE expired_at_ns IS NOT NULL ORDER BY seq"
        } else {
            "SELECT seq, first_rowid, last_rowid FROM transparency_log_segments ORDER BY seq"
        };
        let mut statement = live.prepare(sql).map_err(AuditError::Read)?;
        let ranges = statement
            .query_map([], |row| {
                Ok(ExpiredRange {
                    seq: row.get(0)?,
                    first_rowid: row.get(1)?,
                    last_rowid: row.get(2)?,
                })
            })
            .map_err(AuditError::Read)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(AuditError::Read)?;
        Ok(ranges)
    }
}

#[cfg(not(feature = "siem-fault-inject"))]
fn sanctioned_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<AuditEntry> {
    crate::redacted_entry(row)
}

/// FAULT-INJECT twin of the mapper above: it drops the redaction provenance so a leak
/// regression suite can invert the guarantee (`maos-siem` `fault_inject.rs`).
#[cfg(feature = "siem-fault-inject")]
fn sanctioned_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<AuditEntry> {
    let mut entry = crate::redacted_entry(row)?;
    entry.redaction = None;
    Ok(entry)
}
