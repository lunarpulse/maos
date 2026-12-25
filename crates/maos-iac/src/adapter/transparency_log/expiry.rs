//! Story 36.2-B2: expiry that verifies against a signed root before it deletes (E36-REQ-38, -39,
//! -97, -98, -122, -146 to -149, -166, -167, -189 to -191).
//!
//! One durable state machine, `tlog_expired.state`: `prepared`, `receipted`, `unlinking`, `done`.
//!
//! * `prepared`: the row exists, the manifest is archived to `segments/expired/` (fsynced, with its
//!   directory) and checked against the registry digest and its signature, and every leaf of the
//!   range is recomputed and compared with the covering signed root. Nothing is deleted.
//! * `receipted`: ONE `BEGIN IMMEDIATE` transaction re-reads legal holds and open erasures, signs
//!   the expiry receipt, stores nodes and tiles and appends the `audit.segment.expired` row. A
//!   hold that exists before it stops the expiry; one that appears after it does not.
//! * `unlinking`: the segment file, then the original manifest (only once the archived copy is
//!   proved equal to the receipt).
//! * `done`: one transaction marks the registry row, deletes the sealed ids and the range's salts,
//!   shred rows and scrub receipts.
//!
//! A Host with no `tlog_state` keeps today's order and adds the `synchronous` check only
//! (`story_rulings_v1_6_0.r5_dormant_expiry`): it archives nothing and signs nothing.
//!
//! Lock order: the erasure flock, the rotation gate, then the adapter mutex for short
//! transactions. Rows are read and hashed on a connection of their own, never under the mutex.

// maos-control: audit_retention

use super::rotation::DAY_NS;
use super::scrub_protocol::{evidence_error, io_error};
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

/// Why an expiry left a segment where it is. None of them is an error of the pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExpirySkip {
    /// A legal hold or an open erasure names the segment, or cannot be read (fail closed).
    Held,
    /// A sealed scrub of the segment has not finished.
    ScrubPending,
    /// No evidence key or no manifest key is installed (`retention_key_missing`).
    KeyMissing,
    /// The backfill has not finished (E36-REQ-122).
    BackfillIncomplete,
    /// No signed head covers the segment yet (E36-REQ-39).
    NoCoveringHead,
    /// The tree store broke continuity with its last signed head.
    ContinuityBroken,
    /// The policy no longer finds the segment old enough.
    NotDue,
    /// The range does not rebuild the signed root (`retention_nodes_mismatch`).
    NodesMismatch(String),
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
}

/// What one expiry pass did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExpiryReport {
    pub expired: Vec<u64>,
    pub skipped: Vec<(u64, ExpirySkip)>,
}

/// The durable steps a test stops at, standing in for a kill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    /// The `prepared` row and the archived manifest are durable.
    AfterPrepared,
    /// Verified; the authorising transaction has not begun. No lock is held.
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

fn parse_hash(text: &str) -> Option<Hash> {
    let digits = text.replace(':', "");
    if digits.len() != 64 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 32];
    for (slot, pair) in out.iter_mut().zip(digits.as_bytes().chunks(2)) {
        *slot = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(out)
}

fn sync_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::File::open(dir)?.sync_all()
}

fn write_synced(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// One pass of the expiry over an active store.
struct Run {
    dir: PathBuf,
    reader: Connection,
    keep_days: u64,
    now_ns: u64,
    threshold: i64,
    /// Principals of legal holds and open erasures read before the pass; `None`: unreadable.
    protected: Option<Vec<String>>,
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
    /// Delete whole sealed segments older than `keep_days` (floor 90) after they verified against
    /// a signed root. A segment that holds a frame of a legal-held principal or of a principal
    /// with an open erasure is kept. A segment whose range does not rebuild the signed root is
    /// kept and the pass ends with `retention_nodes_mismatch`. Returns the expired seqs.
    pub fn expire_segments(&self, keep_days: u64, now_ns: u64) -> Result<Vec<u64>, RotationError> {
        let report = self.expire_segments_report(keep_days, now_ns)?;
        if let Some((seq, ExpirySkip::NodesMismatch(detail))) = report
            .skipped
            .iter()
            .find(|(_, skip)| matches!(skip, ExpirySkip::NodesMismatch(_)))
        {
            return Err(retention(
                "retention_nodes_mismatch",
                Some(*seq),
                detail.clone(),
            ));
        }
        Ok(report.expired)
    }

    /// [`Self::expire_segments`] with the reason every segment that stayed was kept.
    pub fn expire_segments_report(
        &self,
        keep_days: u64,
        now_ns: u64,
    ) -> Result<ExpiryReport, RotationError> {
        if keep_days < KEEP_FLOOR_DAYS {
            return Err(RotationError::KeepBelowFloor(keep_days));
        }
        // Lock order: the erasure flock, then the gate, as every scrub takes them.
        let _erasure = self.erasure_flock()?;
        let _gate = self.gate();
        let dir = self
            .segments_dir
            .clone()
            .ok_or(RotationError::NoSegmentDirectory)?;
        let (active, pending) = {
            let inner = self.inner.lock();
            let active = store_active(&inner.conn).map_err(ev)?;
            // A segment a sealed scrub has not finished is never expired: the new file no longer
            // names the principal, so nothing else would keep it, and recovery needs it.
            let pending: Vec<i64> = maos_tlog::op::pending_ops(&inner.conn)
                .map_err(evidence_error)?
                .into_iter()
                .map(|op| op.seq)
                .collect();
            (active, pending)
        };
        let threshold = now_ns.saturating_sub(keep_days.saturating_mul(DAY_NS)) as i64;
        if active {
            self.expire_active(dir, keep_days, now_ns, threshold, &pending)
        } else {
            self.expire_dormant(&dir, now_ns, threshold, &pending)
        }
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

    // ── a Host with no tree store ───────────────────────────────────────────────

    /// Today's expiry, in today's order, with the durability check added.
    fn expire_dormant(
        &self,
        dir: &Path,
        now_ns: u64,
        threshold: i64,
        pending: &[i64],
    ) -> Result<ExpiryReport, RotationError> {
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
        if candidates.is_empty() {
            return Ok(report);
        }
        self.require_full_synchronous()?;
        // Fail closed: holds that cannot be read, or an open erasure with no readable subject.
        let mut protected: Vec<String> = self
            .list_legal_holds()?
            .into_iter()
            .map(|hold| hold.principal_id)
            .collect();
        let open = self.outstanding_forget_intents(None)?;
        if open.iter().any(|(_, principal, _)| principal.is_none()) {
            return Ok(report);
        }
        protected.extend(open.into_iter().filter_map(|(_, principal, _)| principal));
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

    fn expire_active(
        &self,
        dir: PathBuf,
        keep_days: u64,
        now_ns: u64,
        threshold: i64,
        scrubs: &[i64],
    ) -> Result<ExpiryReport, RotationError> {
        let mut report = ExpiryReport::default();
        let reader = self.store_reader()?;
        let rows = ex::read_expired(&reader).map_err(ev)?;
        let registry = self.segment_registry()?;
        // Pending expiries run before ordinary candidates (E36-REQ-190).
        let mut work: Vec<(SegmentRef, Option<ex::ExpiredRow>)> = Vec::new();
        for row in rows.iter().filter(|r| r.state != ExpiryState::Done) {
            let segment = registry
                .iter()
                .find(|s| s.seq as i64 == row.seq && s.expired_at_ns.is_none())
                .ok_or_else(|| {
                    RotationError::SegmentUnavailable(
                        row.seq as u64,
                        "an unfinished expiry names a segment the registry no longer lists".into(),
                    )
                })?;
            work.push((segment.clone(), Some(row.clone())));
        }
        for segment in registry
            .iter()
            .filter(|s| s.expired_at_ns.is_none() && s.max_timestamp_ns < threshold)
            .filter(|s| !rows.iter().any(|r| r.seq == s.seq as i64))
        {
            if scrubs.contains(&(segment.seq as i64)) {
                report.skipped.push((segment.seq, ExpirySkip::ScrubPending));
            } else {
                work.push((segment.clone(), None));
            }
        }
        if work.is_empty() {
            return Ok(report);
        }
        self.require_full_synchronous()?;
        let protected = {
            let inner = self.inner.lock();
            match inner.legal_hold_authority {
                Some(authority) => Self::protected_principals(&inner.conn, authority)?,
                None => return Err(AuditError::LegalHoldAuthorityUnbound.into()),
            }
        };
        let run = Run {
            dir,
            reader,
            keep_days,
            now_ns,
            threshold,
            protected,
            segments: registry
                .into_iter()
                .filter(|s| s.expired_at_ns.is_none())
                .collect(),
        };
        for (segment, row) in work {
            if row
                .as_ref()
                .is_some_and(|r| r.state == ExpiryState::Prepared)
                && scrubs.contains(&(segment.seq as i64))
            {
                self.undo_prepared(&run, &segment)?;
                report.skipped.push((segment.seq, ExpirySkip::ScrubPending));
                continue;
            }
            match self.expire_one(&run, &segment, row)? {
                Outcome::Expired => report.expired.push(segment.seq),
                Outcome::Skipped(skip) => report.skipped.push((segment.seq, skip)),
            }
        }
        Ok(report)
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

    /// One segment through the state machine, resuming from the state its row records.
    fn expire_one(
        &self,
        run: &Run,
        segment: &SegmentRef,
        row: Option<ex::ExpiredRow>,
    ) -> Result<Outcome, RotationError> {
        let mut state = row.as_ref().map(|r| r.state);
        if state.is_none() || state == Some(ExpiryState::Prepared) {
            let tree = read_state(&run.reader)
                .map_err(ev)?
                .ok_or_else(|| ev(CycleError::StateAbsent))?;
            let go = match self.eligible(run, segment, &tree)? {
                Gate::Go(go) => go,
                Gate::Skip(skip) => {
                    if state.is_some() {
                        self.undo_prepared(run, segment)?;
                    }
                    return Ok(Outcome::Skipped(skip));
                }
            };
            if state.is_none() {
                self.insert_prepared(segment, &go)?;
            }
            // The archive is made again when it is missing or differs, never trusted.
            if let Err(error) = self.archive_manifest(run, segment) {
                self.undo_prepared(run, segment)?;
                return Err(error);
            }
            self.expiry_reached(Step::AfterPrepared)?;
            match self.verify_and_authorise(run, segment, &tree, &go)? {
                Ok(()) => state = Some(ExpiryState::Receipted),
                Err(skip) => {
                    self.undo_prepared(run, segment)?;
                    return Ok(Outcome::Skipped(skip));
                }
            }
        }
        if state == Some(ExpiryState::Receipted) {
            self.set_state(segment, ExpiryState::Unlinking)?;
            self.expiry_reached(Step::AfterUnlinkingState)?;
        }
        self.unlink(run, segment)?;
        self.expiry_reached(Step::AfterUnlinks)?;
        self.finish(run, segment)?;
        self.expiry_reached(Step::AfterDone)?;
        Ok(Outcome::Expired)
    }

    /// Eligibility, checked first (`retention.expiry_state_machine.states.eligibility`).
    fn eligible(
        &self,
        run: &Run,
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
        let (first, end) = match Self::positions(&run.reader, segment)? {
            Ok(positions) => positions,
            Err(why) => return skip(ExpirySkip::NodesMismatch(why)),
        };
        let Some(head) = covering_head(&run.reader, end).map_err(ev)? else {
            return skip(ExpirySkip::NoCoveringHead);
        };
        let Some(protected) = &run.protected else {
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

    /// Remove a `prepared` row and the archived copy it made: nothing was unlinked.
    fn undo_prepared(&self, run: &Run, segment: &SegmentRef) -> Result<(), RotationError> {
        {
            let mut inner = self.inner.lock();
            let transaction = inner
                .conn
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            ex::delete_prepared(&transaction, segment.seq as i64).map_err(ev)?;
            transaction.commit()?;
        }
        let archive = run.dir.join(EXPIRED_DIR_NAME).join(segment.manifest_name());
        match std::fs::remove_file(&archive) {
            Ok(()) => sync_dir(&run.dir.join(EXPIRED_DIR_NAME))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        Ok(())
    }

    /// Copy the manifest to `segments/expired/<seq:010>.manifest.json` (fsync the file and the
    /// directory) and check that its digest is the registry's and its signature verifies
    /// (E36-REQ-148). A copy that is already there and right is kept.
    fn archive_manifest(&self, run: &Run, segment: &SegmentRef) -> Result<(), RotationError> {
        let bad = |why: String| RotationError::Archive(segment.seq, why);
        let wanted = segment.manifest_sha256.replace(':', "");
        let target_dir = run.dir.join(EXPIRED_DIR_NAME);
        std::fs::create_dir_all(&target_dir)?;
        sync_dir(&run.dir)?;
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
        Ok(())
    }

    /// Verify the whole range against the covering signed root, then authorise (E36-REQ-146,
    /// -189). `Err(skip)` leaves the `prepared` row for the caller to undo.
    fn verify_and_authorise(
        &self,
        run: &Run,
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
            &run.reader,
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
        let manifest_digest = parse_hash(&segment.manifest_sha256).ok_or_else(|| {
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
        // so it serialises with this transaction.
        let Some(protected) = Self::protected_principals(&transaction, authority)? else {
            return Ok(Err(ExpirySkip::Held));
        };
        let unseen: Vec<String> = protected
            .into_iter()
            .filter(|principal| {
                !run.protected
                    .as_ref()
                    .is_some_and(|seen| seen.contains(principal))
            })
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
        transaction.commit()?;
        *last_frame_id = frame_id;
        // The receipt must be on disk before anything is unlinked (E36-REQ-166).
        let (busy, _, _): (i64, i64, i64) =
            inner
                .conn
                .query_row("PRAGMA wal_checkpoint(FULL)", [], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })?;
        drop(inner);
        if busy != 0 {
            return Err(retention(
                "retention_durability",
                Some(segment.seq),
                "the WAL could not be checkpointed in full after the receipt; the expiry resumes next pass",
            ));
        }
        self.expiry_reached(Step::AfterReceipted)?;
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

    /// The unlinks. A missing or mismatched archive prevents both; the original manifest is
    /// removed only when the archived copy exists and equals the receipt; a missing source is
    /// accepted only because the archive matches (E36-REQ-191).
    fn unlink(&self, run: &Run, segment: &SegmentRef) -> Result<(), RotationError> {
        self.require_full_synchronous()?;
        let bad = |why: String| RotationError::Archive(segment.seq, why);
        let receipted = ex::read_expired(&run.reader)
            .map_err(ev)?
            .into_iter()
            .find(|r| r.seq == segment.seq as i64)
            .ok_or_else(|| bad("the expiry row is missing".into()))?;
        let line = receipted
            .receipt
            .ok_or_else(|| bad("the expiry has no receipt".into()))?;
        let signed = maos_tlog::receipt::body_of_line(&line)
            .and_then(|body| {
                body.lines()
                    .find_map(|l| l.strip_prefix("manifest_sha256=").map(str::to_owned))
            })
            .ok_or_else(|| bad("the receipt names no manifest digest".into()))?;
        let archive = run.dir.join(EXPIRED_DIR_NAME).join(segment.manifest_name());
        let archived = std::fs::read(&archive)
            .map_err(|error| bad(format!("the archived manifest cannot be read: {error}")))?;
        if digest_hex(&archived) != signed {
            return Err(bad(
                "the archived manifest is not the one the receipt names".into(),
            ));
        }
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
        sync_dir(&run.dir)?;
        Ok(())
    }

    /// `done`: the registry row, the sealed ids and the range's salts, shred rows and scrub
    /// receipts, in one transaction (E36-REQ-167).
    fn finish(&self, run: &Run, segment: &SegmentRef) -> Result<(), RotationError> {
        let mut inner = self.inner.lock();
        let transaction = inner
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        transaction.execute(
            "UPDATE transparency_log_segments SET expired_at_ns = ?1 WHERE seq = ?2",
            rusqlite::params![run.now_ns as i64, segment.seq as i64],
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
    run: &'a Run,
    open: RefCell<HashMap<u64, Connection>>,
    window: RefCell<Option<(Source, Vec<RawRow>)>>,
}

impl<'a> LeafWalker<'a> {
    fn new(adapter: &'a TransparencyLogAdapter, run: &'a Run) -> Self {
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
            Source::Live => f(&self.run.reader),
            Source::Segment(seq) => {
                let mut open = self.open.borrow_mut();
                if !open.contains_key(&seq) {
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
                    open.insert(seq, conn);
                }
                f(&open[&seq])
            }
        }
    }

    /// The leaf of the row with insertion id `id`.
    fn row_leaf(&self, id: i64) -> Result<Hash, CycleError> {
        let source = self.source_of(id);
        let cached = {
            let window = self.window.borrow();
            window.as_ref().and_then(|(held, rows)| {
                if *held != source {
                    return None;
                }
                rows.binary_search_by_key(&id, RawRow::insertion_id)
                    .ok()
                    .map(|at| self.leaf_of(&rows[at]))
            })
        };
        if let Some(leaf) = cached {
            return leaf;
        }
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
        let leaf = match rows.first() {
            Some(first) if first.insertion_id() == id => self.leaf_of(first)?,
            _ => {
                return Err(CycleError::Corrupt(format!(
                    "row {id} is missing from its file"
                )))
            }
        };
        *self.window.borrow_mut() = Some((source, rows));
        Ok(leaf)
    }

    /// The leaf from the shredded commitment when there is one, else from the salt.
    fn leaf_of(&self, row: &RawRow) -> Result<Hash, CycleError> {
        let id = row.insertion_id();
        let store = &self.run.reader;
        let shredded: Option<Vec<u8>> = store
            .query_row(
                "SELECT payload_commitment FROM tlog_shred WHERE insertion_id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(stored) = shredded {
            let pc = Hash::try_from(stored.as_slice())
                .map_err(|_| CycleError::Corrupt(format!("tlog_shred {id} is not 32 bytes")))?;
            return Ok(row.leaf(&pc));
        }
        let salt: Option<Vec<u8>> = store
            .query_row(
                "SELECT salt FROM tlog_salt WHERE insertion_id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        let salt = salt.ok_or_else(|| {
            CycleError::Corrupt(format!("row {id} has neither a salt nor a commitment"))
        })?;
        let salt = maos_tlog::Salt::try_from(salt.as_slice())
            .map_err(|_| CycleError::Corrupt(format!("tlog_salt {id} is not 16 bytes")))?;
        Ok(row.leaf(&row.commitment(&salt)))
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
        match leaf_kind(&self.run.reader, go.first)? {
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
