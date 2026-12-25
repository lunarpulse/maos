//! Story 36.2-B2: expiry that verifies against a signed root before it deletes (E36-REQ-38, -39,
//! -97, -98, -122, -146 to -149, -166, -167, -189 to -191).
//!
//! One durable state machine, `tlog_expired.state`: `prepared`, `receipted`, `unlinking`, `done`.
//!
//! * `prepared`: the row exists, the manifest is archived to `segments/expired/` (fsynced, with its
//!   directory) and checked against the registry digest, its signature and the ids it names, and
//!   every leaf of the range is recomputed and compared with the covering signed root. Nothing is
//!   deleted.
//! * `receipted`: ONE `BEGIN IMMEDIATE` transaction re-reads legal holds and open erasures, signs
//!   the expiry receipt, stores nodes and tiles and appends the `audit.segment.expired` row. A
//!   hold that exists before it stops the expiry; one that appears after it does not. The WAL is
//!   then forced out in full.
//! * `unlinking`: the segment file, then the original manifest (only once the archived copy is
//!   proved equal to the receipt).
//! * `done`: one transaction marks the registry row, deletes the sealed ids and the range's salts,
//!   shred rows and scrub receipts.
//!
//! A Host with no `tlog_state` keeps today's order and adds the `synchronous` check only
//! (`story_rulings_v1_6_0.r5_dormant_expiry`): it archives nothing and signs nothing.
//!
//! **Locks.** Rows are read and hashed on a connection of their own, never under the adapter
//! mutex. The erasure flock and the rotation gate are taken for ONE segment at a time (the first
//! pass after `audit_keep_days` is set on an old Host has many due), in that order. A pass
//! finishes every unfinished expiry, then starts at most [`NEW_SEGMENTS_PER_PASS`] new ones. A
//! forced checkpoint is made before any lock is taken.
//!
//! **A sealed scrub and an authorised expiry exclude each other.** A segment a pending operation
//! names is never expired, in any state, and a sealed erasure finishes every authorised expiry
//! (under its own flock and gate) before it scrubs ([`Self::finish_authorised_expiries_locked`]).
//!
//! **A full disk** stops an expiry before it frees anything: it must write its archive, nodes,
//! receipt and a journal row first. The error says so; free space and the expiry resumes.

// maos-control: audit_retention

use super::rotation::{write_synced, DAY_NS};
use super::scrub_protocol::{evidence_error, io_error, sync_dir};
use super::*;
use maos_tlog::expiry as ex;
use maos_tlog::{
    covering_head, leaf_kind, locate, read_state, store_active, ClearColumns, CommittedColumns,
    CycleError, ExpiryReceipt, ExpiryState, Gap, GapReason, Hash, LeafKind, LeafSource, Located,
    Purpose, RangeTree, RawRow, Signing, TreeState, Value,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// New segments one pass starts, after it finished the unfinished ones.
pub const NEW_SEGMENTS_PER_PASS: usize = 4;
const CHECKPOINT_TRIES: u32 = 3;
const CHECKPOINT_RETRY: Duration = Duration::from_millis(100);

/// Why an expiry left a segment where it is. None of them is an error of the pass, except the two
/// that [`TransparencyLogAdapter::expire_segments`] turns into one after the pass is done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExpirySkip {
    /// A legal hold or an open erasure names the segment, or cannot be read (fail closed).
    Held,
    /// A sealed scrub of the segment has not finished.
    ScrubPending,
    /// No evidence key or no manifest key is installed (`retention_key_missing`), or the key
    /// produced a receipt that does not verify.
    KeyMissing,
    /// The backfill has not finished (E36-REQ-122).
    BackfillIncomplete,
    /// No signed head covers the segment yet (E36-REQ-39).
    NoCoveringHead,
    /// The tree store broke continuity with its last signed head (`degraded_continuity`).
    ContinuityBroken,
    /// A registered segment file is missing or changed (`degraded_segment_files`).
    SegmentFiles,
    /// A sealed scrub is pending (`degraded_erasure_recovery`).
    ErasureRecovery,
    /// The policy no longer finds the segment old enough.
    NotDue,
    /// The segment is due but has not yet been due on two checks an hour apart.
    NotYetAdmitted,
    /// The range does not rebuild the signed root (`retention_nodes_mismatch`).
    NodesMismatch(String),
    /// The archived manifest is missing, differs, fails its signature or names other ids.
    ArchiveUnusable(String),
}

impl ExpirySkip {
    /// The refusal code of the skip, when it has one.
    pub fn code(&self) -> Option<&'static str> {
        match self {
            Self::KeyMissing => Some("retention_key_missing"),
            Self::NodesMismatch(_) => Some("retention_nodes_mismatch"),
            _ => None,
        }
    }

    /// A skip decided from cheap facts: it does not count against the per-pass limit.
    fn is_cheap(&self) -> bool {
        !matches!(self, Self::NodesMismatch(_) | Self::ArchiveUnusable(_))
    }
}

/// What one expiry pass did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExpiryReport {
    pub expired: Vec<u64>,
    pub skipped: Vec<(u64, ExpirySkip)>,
}

impl ExpiryReport {
    /// The skips a pass turns into an error once every other segment was handled: a range that
    /// does not rebuild its signed root, or an unusable archived manifest.
    pub fn refusal(&self) -> Option<RotationError> {
        self.skipped.iter().find_map(|(seq, skip)| match skip {
            ExpirySkip::NodesMismatch(detail) => Some(retention(
                "retention_nodes_mismatch",
                Some(*seq),
                detail.clone(),
            )),
            ExpirySkip::ArchiveUnusable(why) => Some(RotationError::Archive(*seq, why.clone())),
            _ => None,
        })
    }
}

impl ExpirySkip {
    /// The cause in plain words, for the operator (status, the Host's log, `audit rotate`).
    pub fn describe(&self) -> String {
        match self {
            Self::Held => {
                "a legal hold or an open erasure names it, or the holds cannot be read".into()
            }
            Self::ScrubPending => "a sealed scrub of it has not finished".into(),
            Self::KeyMissing => {
                "no evidence key or no manifest key is installed (retention_key_missing)".into()
            }
            Self::BackfillIncomplete => "the backfill has not finished".into(),
            Self::NoCoveringHead => "no signed head covers it yet".into(),
            Self::ContinuityBroken => "continuity with the last signed head is broken".into(),
            Self::SegmentFiles => "a registered segment file is missing or changed".into(),
            Self::ErasureRecovery => "a sealed scrub is pending recovery".into(),
            Self::NotDue => "it is not old enough".into(),
            Self::NotYetAdmitted => {
                "it is due but waits for a second check an hour later (the wall-clock guard)".into()
            }
            Self::NodesMismatch(why) => format!(
                "its range does not rebuild the signed root (retention_nodes_mismatch): {why}"
            ),
            Self::ArchiveUnusable(why) => format!("its archived manifest is unusable: {why}"),
        }
    }

    /// A stable word for the cause.
    pub fn word(&self) -> &'static str {
        match self {
            Self::Held => "held",
            Self::ScrubPending => "scrub_pending",
            Self::KeyMissing => "key_missing",
            Self::BackfillIncomplete => "backfill_incomplete",
            Self::NoCoveringHead => "no_covering_head",
            Self::ContinuityBroken => "continuity_broken",
            Self::SegmentFiles => "segment_files",
            Self::ErasureRecovery => "erasure_recovery",
            Self::NotDue => "not_due",
            Self::NotYetAdmitted => "not_yet_admitted",
            Self::NodesMismatch(_) => "nodes_mismatch",
            Self::ArchiveUnusable(_) => "archive_unusable",
        }
    }
}

/// The filter of due seqs an [`ExpiryOptions`] carries.
pub type Admit<'a> = dyn Fn(&[u64]) -> Vec<u64> + 'a;

/// How a pass starts new expiries.
pub struct ExpiryOptions<'a> {
    /// At most this many segments are started in a pass (unfinished ones always finish).
    pub max_new: usize,
    /// Given the seqs that are due, the ones that may start. The Host's loop passes a
    /// monotonic-clock gate: a segment must be due on two checks at least an hour apart, so a
    /// step of the wall clock cannot authorise every unheld segment at once.
    pub admit: Option<&'a Admit<'a>>,
}

impl Default for ExpiryOptions<'_> {
    fn default() -> Self {
        Self {
            max_new: NEW_SEGMENTS_PER_PASS,
            admit: None,
        }
    }
}

/// The durable steps a test stops at, standing in for a kill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    /// The `prepared` row and the archived manifest are durable.
    AfterPrepared,
    /// Verified; the authorising transaction has not begun. No adapter lock is held.
    BeforeAuthorising,
    /// Inside the authorising transaction, before the holds are read. The adapter mutex is held.
    InsideAuthorising,
    /// The receipt is committed and forced out of the WAL.
    AfterReceipted,
    /// The state `unlinking` is durable; nothing is unlinked.
    AfterUnlinkingState,
    /// The segment file is gone; the manifest is not.
    BetweenUnlinks,
    /// Both sources are gone; the state is still `unlinking`.
    AfterUnlinks,
    /// The done transaction committed.
    AfterDone,
}

#[cfg(test)]
pub(super) type Hook = Box<dyn FnMut(&TransparencyLogAdapter, Step) -> bool>;

#[cfg(test)]
thread_local! {
    static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
}

/// Install the hook of this thread: it sees every step and returns `true` to stop the pass there,
/// as a killed process would, with nothing cleaned up.
#[cfg(test)]
pub(super) fn set_hook(hook: Option<Hook>) {
    HOOK.with(|slot| *slot.borrow_mut() = hook);
}

/// Where the segments are archived before an unlink.
pub const EXPIRED_DIR_NAME: &str = "expired";

fn ev(error: CycleError) -> RotationError {
    RotationError::Audit(evidence_error(error))
}

fn retention(code: &'static str, seq: Option<u64>, detail: impl Into<String>) -> RotationError {
    RotationError::Retention {
        code,
        seq,
        detail: detail.into(),
    }
}

fn digest_hex(bytes: &[u8]) -> String {
    maos_tlog::receipt::hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

pub(super) fn is_disk_full(error: &RotationError) -> bool {
    let sqlite = |e: &rusqlite::Error| matches!(e, rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::DiskFull);
    let io = |e: &std::io::Error| e.kind() == std::io::ErrorKind::StorageFull;
    match error {
        RotationError::Sqlite(e) => sqlite(e),
        RotationError::Io(e) => io(e),
        RotationError::Audit(AuditError::SqliteWriteFatal(e) | AuditError::SqliteRead(e)) => {
            sqlite(e)
        }
        RotationError::Audit(AuditError::Io(e)) => io(e),
        _ => false,
    }
}

/// Which segments a legal hold or an open erasure keeps, as one reader of the log found them.
#[derive(Debug, Clone)]
pub(super) enum Naming {
    /// The holds or the erasures could not be read: every segment is kept.
    Unreadable,
    Segments(Vec<u64>),
}

impl Naming {
    pub(super) fn keeps(&self, seq: u64) -> bool {
        match self {
            Self::Unreadable => true,
            Self::Segments(seqs) => seqs.contains(&seq),
        }
    }
}

/// What a pass knows once, before it takes a lock.
struct Pass {
    dir: PathBuf,
    reader: Connection,
    keep_days: u64,
    now_ns: u64,
    threshold: i64,
    /// Principals of legal holds and open erasures read once for the pass; `None`: unreadable.
    protected: Option<Vec<String>>,
}

impl Pass {
    /// The pass of a resume: it starts nothing, so it needs no policy and no holds.
    fn resume(dir: PathBuf, reader: Connection) -> Self {
        Self {
            dir,
            reader,
            keep_days: 0,
            now_ns: 0,
            threshold: i64::MIN,
            protected: None,
        }
    }

    /// The pass as one segment sees it, with the registry as it is under that segment's locks.
    fn run(&self, segments: Vec<SegmentRef>) -> Run<'_> {
        Run {
            dir: &self.dir,
            reader: &self.reader,
            keep_days: self.keep_days,
            now_ns: self.now_ns,
            threshold: self.threshold,
            protected: self.protected.as_deref(),
            segments,
        }
    }
}

struct Run<'a> {
    dir: &'a Path,
    reader: &'a Connection,
    keep_days: u64,
    now_ns: u64,
    threshold: i64,
    protected: Option<&'a [String]>,
    /// The registry rows whose files still exist.
    segments: Vec<SegmentRef>,
}

enum Outcome {
    Expired,
    Skipped(ExpirySkip),
}

/// The leaf positions of an eligible segment and its covering head.
struct Go {
    first: u64,
    end: u64,
    head: (u64, Hash),
}

enum Gate {
    Go(Go),
    Skip(ExpirySkip),
}

impl TransparencyLogAdapter {
    /// Delete whole sealed segments older than `keep_days` (floor 184) after they verified against
    /// a signed root. A segment that holds a frame of a legal-held principal or of a principal
    /// with an open erasure is kept. Returns the expired seqs. A segment whose range does not
    /// rebuild the signed root, or whose archived manifest cannot be used, is kept and the pass
    /// ends with `retention_nodes_mismatch` or an archive error once every other segment was
    /// handled.
    pub fn expire_segments(&self, keep_days: u64, now_ns: u64) -> Result<Vec<u64>, RotationError> {
        self.expire_segments_with(keep_days, now_ns, &ExpiryOptions::default())
    }

    /// [`Self::expire_segments`] with the options of a Host's policy loop.
    pub fn expire_segments_with(
        &self,
        keep_days: u64,
        now_ns: u64,
        options: &ExpiryOptions<'_>,
    ) -> Result<Vec<u64>, RotationError> {
        let report = self.expire_segments_report_with(keep_days, now_ns, options)?;
        match report.refusal() {
            Some(error) => Err(error),
            None => Ok(report.expired),
        }
    }

    /// [`Self::expire_segments`] with the reason every segment that stayed was kept.
    pub fn expire_segments_report(
        &self,
        keep_days: u64,
        now_ns: u64,
    ) -> Result<ExpiryReport, RotationError> {
        self.expire_segments_report_with(keep_days, now_ns, &ExpiryOptions::default())
    }

    pub fn expire_segments_report_with(
        &self,
        keep_days: u64,
        now_ns: u64,
        options: &ExpiryOptions<'_>,
    ) -> Result<ExpiryReport, RotationError> {
        let dir = self
            .segments_dir
            .clone()
            .ok_or(RotationError::NoSegmentDirectory)?;
        let active = store_active(&self.inner.lock().conn).map_err(ev)?;
        if active {
            return self.expire_active(dir, keep_days, now_ns, options);
        }
        if keep_days < KEEP_FLOOR_DAYS {
            return Err(RotationError::KeepBelowFloor(keep_days));
        }
        self.expire_dormant(&dir, keep_days, now_ns, options)
    }

    /// Before any destructive step: `PRAGMA synchronous` on the writing connection must be FULL
    /// (E36-REQ-166).
    fn require_full_synchronous(&self) -> Result<(), RotationError> {
        let level: i64 = self
            .inner
            .lock()
            .conn
            .query_row("PRAGMA synchronous", [], |row| row.get(0))?;
        // 2 is FULL, 3 is EXTRA.
        if level < 2 {
            return Err(retention(
                "retention_durability",
                None,
                format!("PRAGMA synchronous is {level}, below FULL (2): nothing was touched"),
            ));
        }
        Ok(())
    }

    /// The principals a segment must not hold a frame of, read on `conn`. `None`: an open erasure
    /// whose subject cannot be read, which keeps every segment.
    fn protected_principals(
        conn: &Connection,
        authority: LegalHoldAuthority,
    ) -> Result<Option<Vec<String>>, AuditError> {
        let mut protected: Vec<String> = Self::read_legal_holds(conn, authority)?
            .into_iter()
            .map(|hold| hold.principal_id)
            .collect();
        let open = Self::outstanding_forget_intents_on(conn, None)?;
        if open.iter().any(|(_, principal, _)| principal.is_none()) {
            return Ok(None);
        }
        protected.extend(open.into_iter().filter_map(|(_, principal, _)| principal));
        Ok(Some(protected))
    }

    fn read_protected(&self) -> Result<Option<Vec<String>>, RotationError> {
        let inner = self.inner.lock();
        let authority = inner
            .legal_hold_authority
            .ok_or(AuditError::LegalHoldAuthorityUnbound)?;
        Ok(Self::protected_principals(&inner.conn, authority)?)
    }

    /// What an expiry pass at `now_ns` under `keep_days` would find, with nothing locked, written
    /// or deleted: the reason every segment that is due by age would stay. A segment that would
    /// expire is not listed. `naming` says which segments a legal hold or an open erasure keeps
    /// (read once by the caller; unreadable keeps every segment, as a pass does). It reads the
    /// same gates as a pass (`eligible`), so the status and the pass cannot disagree on a cause.
    pub(super) fn expiry_outlook(
        &self,
        keep_days: u64,
        now_ns: u64,
        naming: &Naming,
    ) -> Result<Vec<(u64, ExpirySkip)>, RotationError> {
        let mut out = Vec::new();
        let registry = self.segment_registry()?;
        let threshold = now_ns.saturating_sub(keep_days.saturating_mul(DAY_NS)) as i64;
        let due: Vec<SegmentRef> = registry
            .iter()
            .filter(|s| s.expired_at_ns.is_none() && s.max_timestamp_ns < threshold)
            .cloned()
            .collect();
        if due.is_empty() {
            return Ok(out);
        }
        let pending: Vec<i64> = maos_tlog::op::pending_ops(&self.inner.lock().conn)
            .map_err(evidence_error)?
            .into_iter()
            .map(|op| op.seq)
            .collect();
        let active = store_active(&self.inner.lock().conn).map_err(ev)?;
        if !active {
            for segment in &due {
                if pending.contains(&(segment.seq as i64)) {
                    out.push((segment.seq, ExpirySkip::ScrubPending));
                } else if naming.keeps(segment.seq) {
                    out.push((segment.seq, ExpirySkip::Held));
                }
            }
            return Ok(out);
        }
        let dir = self
            .segments_dir
            .clone()
            .ok_or(RotationError::NoSegmentDirectory)?;
        let reader = self.store_reader()?;
        let tree = read_state(&reader)
            .map_err(ev)?
            .ok_or_else(|| ev(CycleError::StateAbsent))?;
        let blocker = self.expiry_blocker()?;
        // The holds are decided from `naming`: the pass's own scan is told there are none.
        let pass = Pass {
            dir,
            reader,
            keep_days,
            now_ns,
            threshold,
            protected: Some(Vec::new()),
        };
        let run = pass.run(
            registry
                .into_iter()
                .filter(|s| s.expired_at_ns.is_none())
                .collect(),
        );
        for segment in &due {
            if pending.contains(&(segment.seq as i64)) {
                out.push((segment.seq, ExpirySkip::ScrubPending));
            } else if let Some(skip) = blocker.clone() {
                out.push((segment.seq, skip));
            } else {
                match self.eligible(&run, segment, &tree)? {
                    Gate::Skip(skip) => out.push((segment.seq, skip)),
                    Gate::Go(_) if naming.keeps(segment.seq) => {
                        out.push((segment.seq, ExpirySkip::Held));
                    }
                    Gate::Go(_) => {}
                }
            }
        }
        Ok(out)
    }

    // ── a Host with no tree store ───────────────────────────────────────────────

    /// Today's expiry, in today's order, with the durability check added.
    fn expire_dormant(
        &self,
        dir: &Path,
        keep_days: u64,
        now_ns: u64,
        options: &ExpiryOptions<'_>,
    ) -> Result<ExpiryReport, RotationError> {
        // Lock order: the erasure flock, then the gate, as every scrub takes them.
        let _erasure = self.erasure_flock()?;
        let _gate = self.gate();
        // A segment a sealed scrub has not finished is never expired: the new file no longer
        // names the principal, so nothing else would keep it, and recovery needs it.
        let pending: Vec<i64> = maos_tlog::op::pending_ops(&self.inner.lock().conn)
            .map_err(evidence_error)?
            .into_iter()
            .map(|op| op.seq)
            .collect();
        let threshold = now_ns.saturating_sub(keep_days.saturating_mul(DAY_NS)) as i64;
        let mut report = ExpiryReport::default();
        let segments = self.segment_registry()?;
        let mut candidates: Vec<&SegmentRef> = Vec::new();
        for segment in segments
            .iter()
            .filter(|s| s.expired_at_ns.is_none() && s.max_timestamp_ns < threshold)
        {
            if pending.contains(&(segment.seq as i64)) {
                report.skipped.push((segment.seq, ExpirySkip::ScrubPending));
            } else {
                candidates.push(segment);
            }
        }
        // The Host loop's guard on the wall clock applies to a dormant Host too: a segment starts
        // its expiry only when it was due on two checks an hour apart by a monotonic clock.
        if let Some(admit) = options.admit {
            let due: Vec<u64> = candidates.iter().map(|segment| segment.seq).collect();
            let admitted = admit(&due);
            candidates.retain(|segment| {
                let go = admitted.contains(&segment.seq);
                if !go {
                    report
                        .skipped
                        .push((segment.seq, ExpirySkip::NotYetAdmitted));
                }
                go
            });
        }
        // At most `max_new` start in one pass, as on a Host with a tree store: a clock that was
        // wrong for longer than the gate expires four segments, not every unheld one.
        candidates.truncate(options.max_new);
        if candidates.is_empty() {
            return Ok(report);
        }
        self.require_full_synchronous()?;
        // Fail closed: holds that cannot be read, or an open erasure with no readable subject.
        let Some(protected) = self.read_protected()? else {
            return Ok(report);
        };
        for segment in candidates {
            let sealed = self.open_segment(segment)?;
            if protected
                .iter()
                .any(|principal| Self::segment_mentions(&sealed, principal).unwrap_or(true))
            {
                report.skipped.push((segment.seq, ExpirySkip::Held));
                continue;
            }
            drop(sealed);
            self.journal(
                SEGMENT_EXPIRED_INTENT,
                serde_json::json!({
                    "seq": segment.seq,
                    "manifest_sha256": group_hex(&segment.manifest_sha256),
                    "first_rowid": segment.first_rowid,
                    "last_rowid": segment.last_rowid,
                    "rows": segment.row_count,
                }),
            );
            for name in [segment.file_name(), segment.manifest_name()] {
                match std::fs::remove_file(dir.join(name)) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
            }
            let mut inner = self.inner.lock();
            let transaction = inner
                .conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            transaction.execute(
                "UPDATE transparency_log_segments SET expired_at_ns = ?1 WHERE seq = ?2",
                rusqlite::params![now_ns as i64, segment.seq as i64],
            )?;
            transaction.execute(
                "DELETE FROM transparency_log_sealed_ids WHERE segment_seq = ?1",
                [segment.seq as i64],
            )?;
            transaction.commit()?;
            report.expired.push(segment.seq);
        }
        Ok(report)
    }

    // ── a Host with a tree store ────────────────────────────────────────────────

    fn store_reader(&self) -> Result<Connection, RotationError> {
        let path = self
            .inner
            .lock()
            .conn
            .path()
            .map(PathBuf::from)
            .filter(|path| !path.as_os_str().is_empty())
            .ok_or(RotationError::NoSegmentDirectory)?;
        Ok(open_log_connection(&path, LogRole::ReadOnly)?)
    }

    /// The typed states a new expiry waits on: `degraded_continuity`, `degraded_segment_files`
    /// and `degraded_erasure_recovery`. Read with no lock held.
    fn expiry_blocker(&self) -> Result<Option<ExpirySkip>, RotationError> {
        let state = self.evidence_state()?;
        Ok(if state.degraded_continuity.is_some() {
            Some(ExpirySkip::ContinuityBroken)
        } else if state.degraded_segment_files.is_some() {
            Some(ExpirySkip::SegmentFiles)
        } else if state.erasure.degraded_erasure_recovery.is_some() {
            Some(ExpirySkip::ErasureRecovery)
        } else {
            None
        })
    }

    fn expire_active(
        &self,
        dir: PathBuf,
        keep_days: u64,
        now_ns: u64,
        options: &ExpiryOptions<'_>,
    ) -> Result<ExpiryReport, RotationError> {
        let mut report = ExpiryReport::default();
        let reader = self.store_reader()?;
        let index = ex::read_expired_index(&reader).map_err(ev)?;
        let registry = self.segment_registry()?;
        let below_floor = keep_days < KEEP_FLOOR_DAYS;
        // Below the floor nothing starts and nothing is authorised: a `prepared` row is undone
        // (no segment is due at `i64::MIN`), and a receipted one, whose authorisation is already
        // durable, is finished. The receipt of a segment never names a keep under the floor.
        let threshold = if below_floor {
            i64::MIN
        } else {
            now_ns.saturating_sub(keep_days.saturating_mul(DAY_NS)) as i64
        };
        let unfinished: Vec<(u64, ExpiryState)> = index
            .iter()
            .filter(|(_, state)| *state != ExpiryState::Done)
            .map(|(seq, state)| (*seq as u64, *state))
            .collect();
        let due: Vec<u64> = if below_floor {
            Vec::new()
        } else {
            registry
                .iter()
                .filter(|s| s.expired_at_ns.is_none() && s.max_timestamp_ns < threshold)
                .filter(|s| !index.iter().any(|(seq, _)| *seq == s.seq as i64))
                .map(|s| s.seq)
                .collect()
        };
        if unfinished.is_empty() && due.is_empty() {
            return if below_floor {
                Err(RotationError::KeepBelowFloor(keep_days))
            } else {
                Ok(report)
            };
        }
        let blocker = self.expiry_blocker()?;
        // A head covering what rotation just sealed: made before any lock is taken. A failed
        // forced head leaves the covering-head wait to decide.
        if !due.is_empty() && blocker.is_none() {
            let _ = self.force_checkpoint();
        }
        self.require_full_synchronous()?;
        let needs_holds = !due.is_empty()
            || unfinished
                .iter()
                .any(|(_, state)| *state == ExpiryState::Prepared);
        let pass = Pass {
            dir,
            reader,
            keep_days: keep_days.max(KEEP_FLOOR_DAYS),
            now_ns,
            threshold,
            protected: if needs_holds {
                self.read_protected()?
            } else {
                None
            },
        };
        // Unfinished expiries first (E36-REQ-190), then at most `max_new` new ones.
        for (seq, _) in unfinished {
            match self.expire_unit(&pass, seq, &blocker)? {
                Outcome::Expired => report.expired.push(seq),
                Outcome::Skipped(skip) => report.skipped.push((seq, skip)),
            }
        }
        if below_floor {
            return Err(RotationError::KeepBelowFloor(keep_days));
        }
        let admitted = match options.admit {
            Some(admit) => admit(&due),
            None => due.clone(),
        };
        let mut started = 0;
        for seq in due {
            if !admitted.contains(&seq) {
                report.skipped.push((seq, ExpirySkip::NotYetAdmitted));
                continue;
            }
            if started >= options.max_new {
                break;
            }
            match self.expire_unit(&pass, seq, &blocker)? {
                Outcome::Expired => {
                    started += 1;
                    report.expired.push(seq);
                }
                Outcome::Skipped(skip) => {
                    if !skip.is_cheap() {
                        started += 1;
                    }
                    report.skipped.push((seq, skip));
                }
            }
        }
        Ok(report)
    }

    /// Finish every expiry whose receipt is committed, whatever the policy says now: what a
    /// kill left must not wait for `audit_keep_days` to be set again (E36-REQ-190). Run at boot
    /// and on every policy tick.
    pub fn resume_pending_expiries(&self) -> Result<ExpiryReport, RotationError> {
        let mut report = ExpiryReport::default();
        let Some(dir) = self.segments_dir.clone() else {
            return Ok(report);
        };
        if !store_active(&self.inner.lock().conn).map_err(ev)? {
            return Ok(report);
        }
        let reader = self.store_reader()?;
        let authorised: Vec<u64> = ex::read_expired_index(&reader)
            .map_err(ev)?
            .into_iter()
            .filter(|(_, state)| matches!(state, ExpiryState::Receipted | ExpiryState::Unlinking))
            .map(|(seq, _)| seq as u64)
            .collect();
        if authorised.is_empty() {
            return Ok(report);
        }
        self.require_full_synchronous()?;
        let pass = Pass::resume(dir, reader);
        for seq in authorised {
            match self.expire_unit(&pass, seq, &None)? {
                Outcome::Expired => report.expired.push(seq),
                Outcome::Skipped(skip) => report.skipped.push((seq, skip)),
            }
        }
        Ok(report)
    }

    /// The sealed erasure's first step under its own flock and gate: every expiry whose receipt
    /// is committed is finished, so a reseal never starts beside an authorised unlink.
    pub(super) fn finish_authorised_expiries_locked(&self) -> Result<(), AuditError> {
        let io = |error: RotationError| AuditError::Io(io_error(error.to_string()));
        let Some(dir) = self.segments_dir.clone() else {
            return Ok(());
        };
        if !store_active(&self.inner.lock().conn).map_err(evidence_error)? {
            return Ok(());
        }
        let reader = self.store_reader().map_err(io)?;
        let index = ex::read_expired_index(&reader).map_err(evidence_error)?;
        let pass = Pass::resume(dir, reader);
        for (seq, state) in index
            .into_iter()
            .filter(|(_, state)| matches!(state, ExpiryState::Receipted | ExpiryState::Unlinking))
        {
            let registry = self.segment_registry()?;
            let Some(segment) = registry
                .iter()
                .find(|s| s.seq as i64 == seq && s.expired_at_ns.is_none())
                .cloned()
            else {
                continue;
            };
            let run = pass.run(
                registry
                    .into_iter()
                    .filter(|s| s.expired_at_ns.is_none())
                    .collect(),
            );
            self.expire_one(&run, &segment, Some(state)).map_err(io)?;
        }
        Ok(())
    }

    /// One segment under its own flock and gate, resuming from the state its row records.
    fn expire_unit(
        &self,
        pass: &Pass,
        seq: u64,
        blocker: &Option<ExpirySkip>,
    ) -> Result<Outcome, RotationError> {
        // Lock order: the erasure flock, then the gate, as every scrub takes them.
        let _erasure = self.erasure_flock()?;
        let _gate = self.gate();
        let registry = self.segment_registry()?;
        let Some(segment) = registry
            .iter()
            .find(|s| s.seq == seq && s.expired_at_ns.is_none())
            .cloned()
        else {
            return Ok(Outcome::Skipped(ExpirySkip::NotDue));
        };
        let scrubs: Vec<i64> = maos_tlog::op::pending_ops(&self.inner.lock().conn)
            .map_err(evidence_error)?
            .into_iter()
            .map(|op| op.seq)
            .collect();
        let state = ex::read_expired_index(&pass.reader)
            .map_err(ev)?
            .into_iter()
            .find(|(s, _)| *s as u64 == seq)
            .map(|(_, state)| state);
        let starting = matches!(state, None | Some(ExpiryState::Prepared));
        // A segment a sealed scrub names is kept, whatever state its expiry is in.
        let waiting = if scrubs.contains(&(seq as i64)) {
            Some(ExpirySkip::ScrubPending)
        } else if starting {
            blocker.clone()
        } else {
            None
        };
        if let Some(skip) = waiting {
            if state == Some(ExpiryState::Prepared) {
                self.undo_prepared(&pass.dir, &segment)?;
            }
            return Ok(Outcome::Skipped(skip));
        }
        let run = pass.run(
            registry
                .into_iter()
                .filter(|s| s.expired_at_ns.is_none())
                .collect(),
        );
        match self.expire_one(&run, &segment, state) {
            Err(RotationError::Archive(_, why)) => {
                Ok(Outcome::Skipped(ExpirySkip::ArchiveUnusable(why)))
            }
            Err(error) if is_disk_full(&error) => Err(RotationError::DiskFull(error.to_string())),
            other => other,
        }
    }

    #[cfg_attr(not(test), allow(unused_variables, clippy::unused_self))]
    fn expiry_reached(&self, step: Step) -> Result<(), RotationError> {
        #[cfg(test)]
        {
            let hook = HOOK.with(|slot| slot.borrow_mut().take());
            if let Some(mut hook) = hook {
                let stop = hook(self, step);
                HOOK.with(|slot| *slot.borrow_mut() = Some(hook));
                if stop {
                    return Err(RotationError::Audit(AuditError::Io(io_error(format!(
                        "expiry stopped at {step:?}"
                    )))));
                }
            }
        }
        Ok(())
    }

    /// One segment through the state machine, from `state`.
    fn expire_one(
        &self,
        run: &Run<'_>,
        segment: &SegmentRef,
        state: Option<ExpiryState>,
    ) -> Result<Outcome, RotationError> {
        let mut state = state;
        if state.is_none() || state == Some(ExpiryState::Prepared) {
            let tree = read_state(run.reader)
                .map_err(ev)?
                .ok_or_else(|| ev(CycleError::StateAbsent))?;
            let go = match self.eligible(run, segment, &tree)? {
                Gate::Go(go) => go,
                Gate::Skip(skip) => {
                    if state.is_some() {
                        self.undo_prepared(run.dir, segment)?;
                    }
                    return Ok(Outcome::Skipped(skip));
                }
            };
            if state.is_none() {
                self.insert_prepared(segment, &go)?;
            }
            // The archive is made again when it is missing or differs, never trusted.
            if let Err(error) = self.archive_manifest(run, segment) {
                self.undo_prepared(run.dir, segment)?;
                return Err(error);
            }
            self.expiry_reached(Step::AfterPrepared)?;
            match self.verify_and_authorise(run, segment, &tree, &go)? {
                Ok(()) => state = Some(ExpiryState::Receipted),
                Err(skip) => {
                    self.undo_prepared(run.dir, segment)?;
                    return Ok(Outcome::Skipped(skip));
                }
            }
        }
        if state == Some(ExpiryState::Receipted) {
            // Forced out of the WAL on every path to the unlink, also on a resume.
            self.checkpoint_after_receipt(segment)?;
            self.expiry_reached(Step::AfterReceipted)?;
            self.set_state(segment, ExpiryState::Unlinking)?;
            self.expiry_reached(Step::AfterUnlinkingState)?;
        }
        self.unlink(run, segment)?;
        self.expiry_reached(Step::AfterUnlinks)?;
        self.finish(run, segment)?;
        self.expiry_reached(Step::AfterDone)?;
        Ok(Outcome::Expired)
    }

    /// `wal_checkpoint(FULL)` after the receipt (E36-REQ-166), retried with the adapter mutex
    /// released between tries; a long reader that never lets it finish stops the unlink.
    fn checkpoint_after_receipt(&self, segment: &SegmentRef) -> Result<(), RotationError> {
        for attempt in 1..=CHECKPOINT_TRIES {
            let busy: i64 =
                self.inner
                    .lock()
                    .conn
                    .query_row("PRAGMA wal_checkpoint(FULL)", [], |row| row.get(0))?;
            if busy == 0 {
                return Ok(());
            }
            if attempt < CHECKPOINT_TRIES {
                std::thread::sleep(CHECKPOINT_RETRY);
            }
        }
        Err(retention(
            "retention_durability",
            Some(segment.seq),
            "the WAL could not be checkpointed in full after the receipt; the expiry resumes next pass",
        ))
    }

    /// Eligibility, checked first (`retention.expiry_state_machine.states.eligibility`).
    fn eligible(
        &self,
        run: &Run<'_>,
        segment: &SegmentRef,
        tree: &TreeState,
    ) -> Result<Gate, RotationError> {
        let skip = |reason| -> Result<Gate, RotationError> { Ok(Gate::Skip(reason)) };
        if segment.max_timestamp_ns >= run.threshold {
            return skip(ExpirySkip::NotDue);
        }
        if !tree.backfill_done {
            return skip(ExpirySkip::BackfillIncomplete);
        }
        // The cycle signs only an extension of the last head: a count below it, or the same count
        // under another root, is a break the expiry must not build on.
        let broken = match (tree.signed_size, tree.signed_root) {
            (Some(size), Some(root)) => {
                size > tree.leaf_count || (size == tree.leaf_count && tree.frontier.root() != root)
            }
            _ => false,
        };
        if broken {
            return skip(ExpirySkip::ContinuityBroken);
        }
        if !matches!(self.live_signing(), Signing::Preferred(_)) || !self.has_segment_sealer() {
            return skip(ExpirySkip::KeyMissing);
        }
        if tree.leafed_through_id < segment.last_rowid {
            return skip(ExpirySkip::NoCoveringHead);
        }
        let (first, end) = match Self::positions(run.reader, segment)? {
            Ok(positions) => positions,
            Err(why) => return skip(ExpirySkip::NodesMismatch(why)),
        };
        let Some(head) = covering_head(run.reader, end).map_err(ev)? else {
            return skip(ExpirySkip::NoCoveringHead);
        };
        let Some(protected) = run.protected else {
            return skip(ExpirySkip::Held);
        };
        if self.names_segment(segment, protected)? {
            return skip(ExpirySkip::Held);
        }
        Ok(Gate::Go(Go { first, end, head }))
    }

    fn names_segment(
        &self,
        segment: &SegmentRef,
        principals: &[String],
    ) -> Result<bool, RotationError> {
        if principals.is_empty() {
            return Ok(false);
        }
        let sealed = self.open_segment(segment)?;
        Ok(principals
            .iter()
            .any(|principal| Self::segment_mentions(&sealed, principal).unwrap_or(true)))
    }

    /// The leaf positions `[first, end)` of the segment's ids; `Err` when the tree does not hold
    /// them as rows.
    fn positions(
        reader: &Connection,
        segment: &SegmentRef,
    ) -> Result<Result<(u64, u64), String>, RotationError> {
        let first = locate(reader, segment.first_rowid).map_err(ev)?;
        let last = locate(reader, segment.last_rowid).map_err(ev)?;
        Ok(match (first, last) {
            (Located::Row { leaf_index: a }, Located::Row { leaf_index: z }) if z >= a => {
                Ok((a, z + 1))
            }
            _ => Err(format!(
                "ids {}..={} of segment {} are not leaves of rows in the tree",
                segment.first_rowid, segment.last_rowid, segment.seq
            )),
        })
    }

    fn insert_prepared(&self, segment: &SegmentRef, go: &Go) -> Result<(), RotationError> {
        let mut inner = self.inner.lock();
        let transaction = inner
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        ex::insert_prepared(
            &transaction,
            segment.seq as i64,
            go.first,
            go.end - go.first,
            (segment.first_rowid, segment.last_rowid, segment.after_rowid),
        )
        .map_err(ev)?;
        transaction.commit()?;
        Ok(())
    }

    /// Remove the archived copy and then the `prepared` row it belongs to: nothing was unlinked.
    /// The copy goes first, so a kill between the two leaves a row the next pass undoes or
    /// resumes, never a file nobody owns in the directory that is kept for ever.
    fn undo_prepared(&self, dir: &Path, segment: &SegmentRef) -> Result<(), RotationError> {
        let archive = dir.join(EXPIRED_DIR_NAME).join(segment.manifest_name());
        match std::fs::remove_file(&archive) {
            Ok(()) => sync_dir(&dir.join(EXPIRED_DIR_NAME))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let mut inner = self.inner.lock();
        let transaction = inner
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        ex::delete_prepared(&transaction, segment.seq as i64).map_err(ev)?;
        transaction.commit()?;
        Ok(())
    }

    /// Copy the manifest to `segments/expired/<seq:010>.manifest.json` (fsync the file and the
    /// directory) and check that its digest is the registry's, its signature verifies and it names
    /// the ids and the row count the receipt will bind (E36-REQ-148; the verifier compares the
    /// same four fields, `expiry_unrecorded`). A copy that is already there and right is kept.
    fn archive_manifest(&self, run: &Run<'_>, segment: &SegmentRef) -> Result<(), RotationError> {
        let bad = |why: String| RotationError::Archive(segment.seq, why);
        let wanted = segment.manifest_sha256.replace(':', "");
        let target_dir = run.dir.join(EXPIRED_DIR_NAME);
        std::fs::create_dir_all(&target_dir)?;
        sync_dir(run.dir)?;
        let target = target_dir.join(segment.manifest_name());
        let existing = std::fs::read(&target).ok();
        let bytes = match existing {
            Some(bytes) if digest_hex(&bytes) == wanted => bytes,
            _ => {
                let source = std::fs::read(run.dir.join(segment.manifest_name()))
                    .map_err(|error| bad(format!("the manifest cannot be read: {error}")))?;
                if digest_hex(&source) != wanted {
                    return Err(bad("the manifest is not the one the registry names".into()));
                }
                let partial = target.with_extension("json.partial");
                write_synced(&partial, &source)?;
                std::fs::rename(&partial, &target)?;
                sync_dir(&target_dir)?;
                source
            }
        };
        let sealer = self
            .sealer
            .get()
            .ok_or_else(|| bad("no segment sealer is installed to check the signature".into()))?;
        sealer.verify_manifest(&bytes).map_err(bad)?;
        let named: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|error| bad(format!("the manifest is not JSON: {error}")))?;
        for (key, want) in [
            ("after_rowid", segment.after_rowid),
            ("first_rowid", segment.first_rowid),
            ("last_rowid", segment.last_rowid),
            ("row_count", segment.row_count as i64),
        ] {
            if named[key].as_i64() != Some(want) {
                return Err(bad(format!(
                    "the manifest's {key} is not the registry's {want}"
                )));
            }
        }
        Ok(())
    }

    /// Verify the whole range against the covering signed root, then authorise (E36-REQ-146,
    /// -189). `Err(skip)` leaves the `prepared` row for the caller to undo.
    fn verify_and_authorise(
        &self,
        run: &Run<'_>,
        segment: &SegmentRef,
        tree: &TreeState,
        go: &Go,
    ) -> Result<Result<(), ExpirySkip>, RotationError> {
        let mismatch = |why: String| -> Result<Result<(), ExpirySkip>, RotationError> {
            Ok(Err(ExpirySkip::NodesMismatch(why)))
        };
        let walker = LeafWalker::new(self, run);
        match walker.range_is_whole(segment, go) {
            Ok(None) => {}
            Ok(Some(why)) => return mismatch(why),
            Err(CycleError::Corrupt(why)) => return mismatch(why),
            Err(other) => return Err(ev(other)),
        }
        let leaves = match walker.leaf_hashes(go.first, go.end - go.first) {
            Ok(leaves) => leaves,
            Err(CycleError::Corrupt(why)) => return mismatch(why),
            Err(other) => return Err(ev(other)),
        };
        let range = RangeTree::new(go.first, leaves);
        let verified = match maos_tlog::verify_range(
            run.reader,
            &range,
            segment.seq as i64,
            tree.leaf_count,
            go.head,
            &walker,
        )
        .map_err(ev)?
        {
            Ok(verified) => verified,
            Err(why) => return mismatch(why),
        };
        drop(walker);
        let nodes_blob = ex::encode_nodes(&verified.nodes);
        let tiles_blob = ex::encode_tiles(&verified.tiles);
        let nodes_digest = maos_tlog::nodes_sha256(&verified.nodes);
        let manifest_digest = maos_tlog::receipt::unhex(&segment.manifest_sha256.replace(':', ""))
            .and_then(|bytes| Hash::try_from(bytes).ok())
            .ok_or_else(|| {
                RotationError::Archive(segment.seq, "the registry digest is not 32 bytes".into())
            })?;
        let Signing::Preferred(signer) = self.live_signing() else {
            return Ok(Err(ExpirySkip::KeyMissing));
        };

        self.expiry_reached(Step::BeforeAuthorising)?;
        let mut inner = self.inner.lock();
        let _rank = maos_tlog::erasure_lock::held(maos_tlog::erasure_lock::Rank::Inner);
        let authority = inner
            .legal_hold_authority
            .ok_or(AuditError::LegalHoldAuthorityUnbound)?;
        let TransparencyLogInner {
            conn,
            next_frame_id_counter,
            boot_nonce,
            last_frame_id,
            ..
        } = &mut *inner;
        let transaction =
            conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        self.expiry_reached(Step::InsideAuthorising)?;
        // The one place holds are read for the decision: inside the write transaction that
        // authorises the unlink (E36-REQ-149, -189). Hold acquisition is a write on this database,
        // so it serialises with this transaction. The pass read them once; only principals it did
        // not see are scanned here.
        let Some(protected) = Self::protected_principals(&transaction, authority)? else {
            return Ok(Err(ExpirySkip::Held));
        };
        let unseen: Vec<String> = protected
            .into_iter()
            .filter(|principal| !run.protected.is_some_and(|seen| seen.contains(principal)))
            .collect();
        if self.names_segment(segment, &unseen)? {
            return Ok(Err(ExpirySkip::Held));
        }
        let current = read_state(&transaction)
            .map_err(ev)?
            .ok_or_else(|| ev(CycleError::StateAbsent))?;
        let body = ExpiryReceipt {
            log_id: &current.log_id,
            seq: segment.seq,
            after_id: segment.after_rowid,
            first_id: segment.first_rowid,
            last_id: segment.last_rowid,
            row_count: segment.row_count,
            leaf_index: go.first,
            leaf_count: go.end - go.first,
            manifest_sha256: &manifest_digest,
            nodes_sha256: &nodes_digest,
            keep_days: run.keep_days,
            now_ns: run.now_ns,
            signed_at_size: current.signed_size.unwrap_or(0),
        }
        .body();
        let Some(signature) = signer
            .sign(Purpose::Receipt { kind: "expiry" }, body.as_bytes())
            .ok()
            .and_then(|signatures| signatures.into_iter().next())
        else {
            return Ok(Err(ExpirySkip::KeyMissing));
        };
        // A receipt that does not verify under the key that signed it is never stored.
        if ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &signature.public_key)
            .verify(body.as_bytes(), &signature.signature)
            .is_err()
        {
            return Ok(Err(ExpirySkip::KeyMissing));
        }
        let line = maos_tlog::receipt::receipt_line(
            "expiry",
            &body,
            &maos_tlog::receipt::key_id(&signature.public_key),
            &signature.signature,
        );
        ex::store_receipt(
            &transaction,
            segment.seq as i64,
            &nodes_blob,
            &tiles_blob,
            &line,
        )
        .map_err(ev)?;
        // The journal row is telemetry; a failed write fails the step (E36-REQ-97).
        let payload_text = serde_json::json!({
            "seq": segment.seq,
            "manifest_sha256": group_hex(&segment.manifest_sha256),
            "first_rowid": segment.first_rowid,
            "last_rowid": segment.last_rowid,
            "rows": segment.row_count,
        })
        .to_string();
        let payload = self.redaction.redact(payload_text.as_bytes());
        let frame_id = Self::next_frame_id(next_frame_id_counter);
        transaction
            .execute(
                FRAME_ROW_INSERT_SQL,
                rusqlite::params![
                    &frame_id[..],
                    wall_clock_now_ns() as i64,
                    0_i64,
                    "",
                    "",
                    *boot_nonce as i64,
                    Option::<&[u8]>::None,
                    FrameKind::TelemetryEvent as i64,
                    SEGMENT_EXPIRED_INTENT,
                    Option::<&str>::None,
                    &payload[..],
                    FrameOrigin::Kernel as i64,
                ],
            )
            .map_err(AuditError::SqliteWriteFatal)?;
        // The receipt is part of what an export ships: an export that read the registry before this
        // commit finds the generation moved at its final check and discards its bundle.
        maos_tlog::bump_registry_generation(&transaction).map_err(ev)?;
        transaction.commit()?;
        *last_frame_id = frame_id;
        Ok(Ok(()))
    }

    fn set_state(&self, segment: &SegmentRef, state: ExpiryState) -> Result<(), RotationError> {
        let mut inner = self.inner.lock();
        let transaction = inner
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        ex::set_state(&transaction, segment.seq as i64, state).map_err(ev)?;
        transaction.commit()?;
        Ok(())
    }

    /// The manifest digest and the time the receipt of an authorised expiry signed.
    fn receipt_fields(
        &self,
        run: &Run<'_>,
        segment: &SegmentRef,
    ) -> Result<(String, u64), RotationError> {
        let bad = |why: &str| RotationError::Archive(segment.seq, why.to_owned());
        let row = ex::read_expired_one(run.reader, segment.seq as i64)
            .map_err(ev)?
            .ok_or_else(|| bad("the expiry row is missing"))?;
        let line = row
            .receipt
            .ok_or_else(|| bad("the expiry has no receipt"))?;
        let body = maos_tlog::receipt::body_of_line(&line)
            .ok_or_else(|| bad("the receipt is unreadable"))?;
        let field = |key: &str| {
            body.lines()
                .find_map(|l| l.strip_prefix(key).map(str::to_owned))
        };
        let digest =
            field("manifest_sha256=").ok_or_else(|| bad("the receipt names no manifest digest"))?;
        let now_ns = field("now_ns=")
            .and_then(|text| text.parse().ok())
            .ok_or_else(|| bad("the receipt names no time"))?;
        Ok((digest, now_ns))
    }

    /// The unlinks. A missing or mismatched archive prevents both; the original manifest is
    /// removed only when the archived copy exists and equals the receipt; a missing source is
    /// accepted only because the archive matches (E36-REQ-191). The archive and its directory are
    /// made durable first: a resume may find an archive a kill left unsynced.
    fn unlink(&self, run: &Run<'_>, segment: &SegmentRef) -> Result<(), RotationError> {
        self.require_full_synchronous()?;
        let bad = |why: String| RotationError::Archive(segment.seq, why);
        let (signed, _) = self.receipt_fields(run, segment)?;
        let archive_dir = run.dir.join(EXPIRED_DIR_NAME);
        let archive = archive_dir.join(segment.manifest_name());
        let archived = std::fs::read(&archive)
            .map_err(|error| bad(format!("the archived manifest cannot be read: {error}")))?;
        if digest_hex(&archived) != signed {
            return Err(bad(
                "the archived manifest is not the one the receipt names".into(),
            ));
        }
        std::fs::File::open(&archive)?.sync_all()?;
        sync_dir(&archive_dir)?;
        match std::fs::remove_file(run.dir.join(segment.file_name())) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        self.expiry_reached(Step::BetweenUnlinks)?;
        match std::fs::remove_file(run.dir.join(segment.manifest_name())) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        sync_dir(run.dir)?;
        Ok(())
    }

    /// `done`: the registry row, the sealed ids and the range's salts, shred rows and scrub
    /// receipts, in one transaction (E36-REQ-167). The registry row carries the time the receipt
    /// signed, also when a resume finishes it.
    fn finish(&self, run: &Run<'_>, segment: &SegmentRef) -> Result<(), RotationError> {
        let (_, now_ns) = self.receipt_fields(run, segment)?;
        let mut inner = self.inner.lock();
        let transaction = inner
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        transaction.execute(
            "UPDATE transparency_log_segments SET expired_at_ns = ?1 WHERE seq = ?2",
            rusqlite::params![now_ns as i64, segment.seq as i64],
        )?;
        transaction.execute(
            "DELETE FROM transparency_log_sealed_ids WHERE segment_seq = ?1",
            [segment.seq as i64],
        )?;
        maos_tlog::bump_registry_generation(&transaction).map_err(ev)?;
        ex::release_range(&transaction, segment.first_rowid, segment.last_rowid).map_err(ev)?;
        ex::set_state(&transaction, segment.seq as i64, ExpiryState::Done).map_err(ev)?;
        transaction.commit()?;
        inner.wal_truncate_owed = true;
        Ok(())
    }
}

// ── rows of the range as leaves ─────────────────────────────────────────────────────────────

const ROW_COLUMNS: &str = "rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, kind, origin, \
    from_spirit_id, to_spirit_id, capability_token, intent, correlation_id, payload_redacted";
const FETCH_ROWS: i64 = 512;

fn encode_row(row: &rusqlite::Row<'_>) -> Result<RawRow, CycleError> {
    let value = |i: usize| row.get_ref(i).map(Value::from);
    let clear = ClearColumns {
        frame_id: value(1)?,
        timestamp_ns: value(2)?,
        spirit_pid: value(3)?,
        boot_nonce: value(4)?,
        kind: value(5)?,
        origin: value(6)?,
    };
    let committed = CommittedColumns {
        from_spirit_id: value(7)?,
        to_spirit_id: value(8)?,
        capability_token: value(9)?,
        intent: value(10)?,
        correlation_id: value(11)?,
        payload_redacted: value(12)?,
    };
    Ok(RawRow::encode(row.get(0)?, &clear, &committed)?)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Live,
    Segment(u64),
}

/// Leaf hashes of positions of the tree, rebuilt from the rows that still exist and the salts or
/// commitments the store keeps for them: the rows of the segment being expired and of every other
/// file. A row with neither a salt nor a commitment cannot be proved and is `Corrupt`.
struct LeafWalker<'a> {
    adapter: &'a TransparencyLogAdapter,
    run: &'a Run<'a>,
    open: RefCell<HashMap<u64, Connection>>,
    window: RefCell<Option<Window>>,
}

/// The salt or the shredded commitment a row's leaf is built from.
enum Commit {
    Salt(maos_tlog::Salt),
    Shredded(Hash),
}

/// One fetch of rows with the salts and commitments of their ids, read in two statements and not
/// two per row.
struct Window {
    rows: Vec<RawRow>,
    commits: HashMap<i64, Commit>,
}

impl<'a> LeafWalker<'a> {
    fn new(adapter: &'a TransparencyLogAdapter, run: &'a Run<'a>) -> Self {
        Self {
            adapter,
            run,
            open: RefCell::new(HashMap::new()),
            window: RefCell::new(None),
        }
    }

    fn source_of(&self, id: i64) -> Source {
        self.run
            .segments
            .iter()
            .find(|s| id > s.after_rowid && id <= s.last_rowid)
            .map_or(Source::Live, |s| Source::Segment(s.seq))
    }

    fn with_source<T>(
        &self,
        source: Source,
        f: impl FnOnce(&Connection) -> Result<T, CycleError>,
    ) -> Result<T, CycleError> {
        match source {
            Source::Live => f(self.run.reader),
            Source::Segment(seq) => {
                let mut open = self.open.borrow_mut();
                let conn = match open.entry(seq) {
                    std::collections::hash_map::Entry::Occupied(held) => held.into_mut(),
                    std::collections::hash_map::Entry::Vacant(slot) => {
                        let segment =
                            self.run
                                .segments
                                .iter()
                                .find(|s| s.seq == seq)
                                .ok_or_else(|| {
                                    CycleError::Corrupt(format!("segment {seq} is not registered"))
                                })?;
                        let conn = self.adapter.open_segment(segment).map_err(|error| {
                            CycleError::Corrupt(format!("segment {seq} cannot be opened: {error}"))
                        })?;
                        slot.insert(conn)
                    }
                };
                f(conn)
            }
        }
    }

    /// The leaf of the row with insertion id `id`.
    fn row_leaf(&self, id: i64) -> Result<Hash, CycleError> {
        // Insertion ids are unique across the files, so a row in the held window is the row.
        let cached = {
            let window = self.window.borrow();
            window.as_ref().and_then(|held| {
                held.rows
                    .binary_search_by_key(&id, RawRow::insertion_id)
                    .ok()
                    .map(|at| Self::leaf_of(&held.rows[at], &held.commits))
            })
        };
        if let Some(leaf) = cached {
            return leaf;
        }
        let source = self.source_of(id);
        let upper = match source {
            Source::Live => i64::MAX,
            Source::Segment(seq) => self
                .run
                .segments
                .iter()
                .find(|s| s.seq == seq)
                .map_or(i64::MAX, |s| s.last_rowid),
        };
        let rows = self.with_source(source, |conn| {
            let mut statement = conn.prepare_cached(&format!(
                "SELECT {ROW_COLUMNS} FROM transparency_log WHERE rowid >= ?1 AND rowid <= ?2 \
                 ORDER BY rowid LIMIT ?3"
            ))?;
            let mut found = statement.query(rusqlite::params![id, upper, FETCH_ROWS])?;
            let mut rows = Vec::new();
            while let Some(row) = found.next()? {
                rows.push(encode_row(row)?);
            }
            Ok(rows)
        })?;
        let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
            return Err(CycleError::Corrupt(format!(
                "row {id} is missing from its file"
            )));
        };
        if first.insertion_id() != id {
            return Err(CycleError::Corrupt(format!(
                "row {id} is missing from its file"
            )));
        }
        let commits = self.commits(id, last.insertion_id())?;
        let leaf = Self::leaf_of(first, &commits)?;
        *self.window.borrow_mut() = Some(Window { rows, commits });
        Ok(leaf)
    }

    /// The salts and the shredded commitments of the ids `first..=last`. A shredded commitment
    /// wins over a salt that should no longer exist.
    fn commits(&self, first: i64, last: i64) -> Result<HashMap<i64, Commit>, CycleError> {
        let store = &self.run.reader;
        let mut out = HashMap::new();
        let mut salts = store.prepare_cached(
            "SELECT insertion_id, salt FROM tlog_salt WHERE insertion_id BETWEEN ?1 AND ?2",
        )?;
        let mut found = salts.query([first, last])?;
        while let Some(row) = found.next()? {
            let id: i64 = row.get(0)?;
            let bytes: Vec<u8> = row.get(1)?;
            let salt = maos_tlog::Salt::try_from(bytes.as_slice())
                .map_err(|_| CycleError::Corrupt(format!("tlog_salt {id} is not 16 bytes")))?;
            out.insert(id, Commit::Salt(salt));
        }
        let mut shreds = store.prepare_cached(
            "SELECT insertion_id, payload_commitment FROM tlog_shred
             WHERE insertion_id BETWEEN ?1 AND ?2",
        )?;
        let mut found = shreds.query([first, last])?;
        while let Some(row) = found.next()? {
            let id: i64 = row.get(0)?;
            let bytes: Vec<u8> = row.get(1)?;
            let pc = Hash::try_from(bytes.as_slice())
                .map_err(|_| CycleError::Corrupt(format!("tlog_shred {id} is not 32 bytes")))?;
            out.insert(id, Commit::Shredded(pc));
        }
        Ok(out)
    }

    fn leaf_of(row: &RawRow, commits: &HashMap<i64, Commit>) -> Result<Hash, CycleError> {
        let id = row.insertion_id();
        match commits.get(&id) {
            Some(Commit::Shredded(pc)) => Ok(row.leaf(pc)),
            Some(Commit::Salt(salt)) => Ok(row.leaf(&row.commitment(salt))),
            None => Err(CycleError::Corrupt(format!(
                "row {id} has neither a salt nor a commitment"
            ))),
        }
    }

    /// The segment holds exactly the rows its registry row says, and the tree holds as many
    /// row leaves in the range.
    fn range_is_whole(&self, segment: &SegmentRef, go: &Go) -> Result<Option<String>, CycleError> {
        let in_file: i64 = self.with_source(Source::Segment(segment.seq), |conn| {
            Ok(conn.query_row("SELECT count(*) FROM transparency_log", [], |r| r.get(0))?)
        })?;
        let gaps: i64 = self.run.reader.query_row(
            "SELECT count(*) FROM tlog_gap WHERE leaf_index >= ?1 AND leaf_index < ?2",
            [go.first as i64, go.end as i64],
            |r| r.get(0),
        )?;
        let rows_in_tree = i64::try_from(go.end - go.first)
            .map_err(|e| CycleError::Corrupt(e.to_string()))?
            - gaps;
        if in_file as u64 != segment.row_count || rows_in_tree as u64 != segment.row_count {
            return Ok(Some(format!(
                "segment {} holds {in_file} rows and the tree {rows_in_tree} row leaves in its range, the registry says {}",
                segment.seq, segment.row_count
            )));
        }
        match leaf_kind(self.run.reader, go.first)? {
            LeafKind::Row { insertion_id } if insertion_id == segment.first_rowid => Ok(None),
            other => Ok(Some(format!(
                "the first leaf of the range is {other:?}, not row {}",
                segment.first_rowid
            ))),
        }
    }
}

impl LeafSource for LeafWalker<'_> {
    fn leaf_hashes(&self, start: u64, len: u64) -> Result<Vec<Hash>, CycleError> {
        let store = &self.run.reader;
        let end = start
            .checked_add(len)
            .ok_or_else(|| CycleError::Corrupt("a leaf range overflows".into()))?;
        let mut gaps: HashMap<u64, Gap> = HashMap::new();
        {
            let mut statement = store.prepare_cached(
                "SELECT leaf_index, after_id, last_id, reason, evidence FROM tlog_gap
                 WHERE leaf_index >= ?1 AND leaf_index < ?2",
            )?;
            let mut found = statement.query([start as i64, end as i64])?;
            while let Some(row) = found.next()? {
                let reason = match row.get::<_, i64>(3)? {
                    1 => GapReason::ExpiredBeforeTree,
                    2 => GapReason::Unexplained,
                    other => return Err(CycleError::Corrupt(format!("a gap has reason {other}"))),
                };
                let evidence: Vec<u8> = row.get(4)?;
                let evidence = Hash::try_from(evidence.as_slice())
                    .map_err(|_| CycleError::Corrupt("a gap has no 32-byte evidence".into()))?;
                let gap = Gap::new(row.get(1)?, row.get(2)?, reason, evidence)?;
                gaps.insert(u64::try_from(row.get::<_, i64>(0)?).unwrap_or(0), gap);
            }
        }
        let mut next_id = match leaf_kind(store, start)? {
            LeafKind::Row { insertion_id } => insertion_id,
            LeafKind::Gap { .. } => 0,
        };
        let mut out = Vec::with_capacity(usize::try_from(len).unwrap_or(0));
        for position in start..end {
            if let Some(gap) = gaps.get(&position) {
                out.push(gap.leaf());
                next_id = gap.last_id + 1;
            } else {
                out.push(self.row_leaf(next_id)?);
                next_id += 1;
            }
        }
        Ok(out)
    }
}
