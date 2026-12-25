//! The targeted cycle (`tree_store.cycle`).
//!
//! Capture a target, read a window of up to 1,024 rows through the host's raw reader, hash it
//! with no lock and no transaction held, then install it in one immediate write transaction that
//! first re-reads what the window depended on. A window installs only if `leafed_through_id`, the
//! leaf count, `mutation_epoch` and `registry_generation` are what the reader saw and no pending
//! `tlog_op` overlaps its ids; otherwise the attempt is discarded and redone (three attempts a
//! tick). A window an operation blocks is never skipped: later windows wait for it.
//!
//! Heads are signed outside every lock too, at the frontier's leaf count, then stored in one
//! transaction that also sets `tlog_state.signed_*`. The signer file is written after it.
//!
//! Nothing in the workspace calls this before story 36.2-D.

use std::collections::BTreeMap;

use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use sha2::{Digest, Sha256};

use crate::error::CycleError;
use crate::leaf::Salt;
use crate::note::{assemble_note, note_text, origin_of};
use crate::pace::{
    pace_for, Clock, Mode, Pacer, ATTEMPTS_PER_TICK, BACKFILL_HEAD_EVERY_WINDOWS, WINDOW_ROWS,
};
use crate::receipt::{key_id, receipt_line, BackfillReceipt};
use crate::schema::{
    CHECKPOINT_ROW_BYTES, GAP_ROW_BYTES, NODE_ROW_BYTES, ROW_OVERHEAD_BYTES, SALT_ROW_BYTES,
};
use crate::signer::{Purpose, SignedHead, Signer};
use crate::state::{read_state, TreeState};
use crate::tree::{CompletedNode, Frontier, Hash};
use crate::window::{plan, RawWindow, Step};

/// What the cycle needs from the Host's log adapter. The adapter owns the connections, its fair
/// mutex and the raw reader (which opens sealed segment files under the adapter's gate); this
/// crate owns the SQL against the tree-store tables.
pub trait CycleHost {
    /// The highest committed insertion id across sealed segments, expired ranges and the live
    /// log. Used by a steady cycle; a backfill ends at `tlog_state.backfill_target_id`.
    fn target_id(&mut self) -> Result<i64, CycleError>;

    /// Read up to `max_rows` rows with insertion id above `after_id`, in insertion order across
    /// sealed segments and the live log, none above `target_id`, with the expired registry rows
    /// among them. The registry and the rows come from ONE snapshot. The cycle has already read
    /// `mutation_epoch` and `registry_generation` before it calls this, and compares them at
    /// commit: a host that read its rows first and the counters after would let a scrub that
    /// committed in between pass the guard. Must not hold the adapter's write mutex after it
    /// returns.
    fn read_window(
        &mut self,
        after_id: i64,
        target_id: i64,
        max_rows: usize,
    ) -> Result<RawWindow, CycleError>;

    /// Run `f` on a read connection. No write lock may be held across it.
    fn read(
        &mut self,
        f: &mut dyn FnMut(&Connection) -> Result<(), CycleError>,
    ) -> Result<(), CycleError>;

    /// Run `f` on the writer connection while holding the adapter's fair mutex, the way every
    /// append does. `f` only runs SQL: the cycle never hashes or signs inside it.
    fn write(
        &mut self,
        f: &mut dyn FnMut(&mut Connection) -> Result<(), CycleError>,
    ) -> Result<(), CycleError>;
}

/// Where fresh row salts come from.
pub trait SaltSource {
    fn fill(&mut self, salt: &mut Salt) -> Result<(), String>;
}

/// Salts from the operating system's CSPRNG.
pub struct OsSalts;

impl SaltSource for OsSalts {
    fn fill(&mut self, salt: &mut Salt) -> Result<(), String> {
        getrandom::fill(salt).map_err(|e| e.to_string())
    }
}

/// A head the store accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedHead {
    pub size: u64,
    pub root: Hash,
}

/// Why a cycle stopped installing windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// The tree reaches the target.
    CaughtUp,
    /// The host's reader returned nothing below the target: no head is signed for it.
    Empty,
    /// The stop callback asked the tick to end between two windows.
    Interrupted,
    /// A pending `tlog_op` overlaps the next window: it waits, status `degraded_erasure_recovery`.
    Stalled,
    /// Three attempts in a row were discarded: the cycle resumes at the next tick.
    AttemptsExhausted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CycleReport {
    pub mode: Mode,
    pub target_id: i64,
    /// Windows installed.
    pub windows: u32,
    /// Attempts discarded because the state moved under them.
    pub discarded: u32,
    /// Leaves added: rows and gaps.
    pub leaves: u64,
    /// Heads stored by this cycle, in order.
    pub heads: Vec<PublishedHead>,
    pub stop: Stop,
    /// This tick signed the one backfill receipt and set `backfill_done`.
    pub backfill_receipt: bool,
    /// Gap leaves of reason 2 signed by this cycle: ids that were in no row and no registry entry
    /// (`gap_unexplained` to an auditor). Zero on a healthy log.
    pub unexplained_gaps: u64,
}

/// The state a cycle keeps between ticks: the pace and the count of windows since the last head.
#[derive(Debug)]
pub struct Cycler {
    pacer: Pacer,
    windows_since_head: u32,
    window_rows: usize,
}

impl Default for Cycler {
    fn default() -> Self {
        Self::new()
    }
}

enum Stored {
    Salt(Salt),
    Shredded(Hash),
}

struct Computed {
    leaf_count: u64,
    frontier: Frontier,
    /// Fresh salts only: a stored salt or a shred row is reused and never written again.
    salts: Vec<(i64, Salt)>,
    nodes: Vec<CompletedNode>,
    gaps: Vec<(u64, crate::leaf::Gap)>,
}

enum Attempt {
    /// The state after the window, and how many gap leaves of reason 2 (an id with no row and no
    /// registry entry) it signed.
    Installed(Box<TreeState>, u64),
    Discarded,
    Blocked,
    Empty,
}

fn current_state(host: &mut dyn CycleHost) -> Result<TreeState, CycleError> {
    let mut found = None;
    host.read(&mut |conn| {
        found = read_state(conn)?;
        Ok(())
    })?;
    found.ok_or(CycleError::StateAbsent)
}

impl Cycler {
    pub fn new() -> Self {
        Self {
            pacer: Pacer::default(),
            windows_since_head: 0,
            window_rows: WINDOW_ROWS,
        }
    }

    /// Fewer rows a window, so a test reaches 100 windows without 100,000 rows. The gaps are
    /// constants and cannot be changed.
    #[cfg(test)]
    pub(crate) fn with_window_rows(window_rows: usize) -> Self {
        Self {
            window_rows,
            ..Self::new()
        }
    }

    #[cfg(test)]
    pub(crate) fn window_rows(&self) -> usize {
        self.window_rows
    }

    /// One tick of the cycle: leaf rows up to the target in windows, then sign a head at the
    /// leaf count if it grew.
    ///
    /// Before `backfill_done` the target is `tlog_state.backfill_target_id`, windows keep the
    /// backfill gap and an intermediate head follows every 100 installed windows. Afterwards the
    /// target is the highest committed id when the tick starts and windows keep the steady gap.
    pub fn run(
        &mut self,
        host: &mut dyn CycleHost,
        signer: &dyn Signer,
        clock: &dyn Clock,
        salts: &mut dyn SaltSource,
    ) -> Result<CycleReport, CycleError> {
        self.run_until(host, signer, clock, salts, &|| false)
    }

    /// [`Self::run`] with a stop callback checked before every window (and before each redo), so
    /// a backfill of tens of thousands of windows yields to a forced checkpoint, a scrub
    /// completion or a shutdown. A stopped tick ends with [`Stop::Interrupted`].
    pub fn run_until(
        &mut self,
        host: &mut dyn CycleHost,
        signer: &dyn Signer,
        clock: &dyn Clock,
        salts: &mut dyn SaltSource,
        should_stop: &dyn Fn() -> bool,
    ) -> Result<CycleReport, CycleError> {
        let mut state = current_state(host)?;
        let mode = if state.backfill_done {
            Mode::Steady
        } else {
            Mode::Backfill
        };
        let target_id = match mode {
            Mode::Backfill => state.backfill_target_id,
            Mode::Steady => host.target_id()?,
        };
        let mut report = CycleReport {
            mode,
            target_id,
            windows: 0,
            discarded: 0,
            leaves: 0,
            heads: Vec::new(),
            stop: Stop::CaughtUp,
            backfill_receipt: false,
            unexplained_gaps: 0,
        };
        'windows: while state.leafed_through_id < target_id {
            let mut attempts = 0;
            let next = loop {
                if should_stop() {
                    report.stop = Stop::Interrupted;
                    break 'windows;
                }
                if attempts == ATTEMPTS_PER_TICK {
                    report.stop = Stop::AttemptsExhausted;
                    break 'windows;
                }
                attempts += 1;
                // The gap rule is evaluated per window: a steady cycle with a backlog of more
                // than 16 windows keeps the backfill gap until the backlog is down to 16.
                let pace = pace_for(
                    mode,
                    target_id.saturating_sub(state.leafed_through_id),
                    self.window_rows,
                );
                self.pacer.wait(clock, pace);
                self.pacer.started(clock.now());
                let outcome = self.attempt(host, salts, &state, target_id);
                self.pacer.ended(clock.now());
                match outcome? {
                    Attempt::Installed(next, unexplained) => {
                        report.unexplained_gaps += unexplained;
                        break *next;
                    }
                    Attempt::Discarded => {
                        report.discarded += 1;
                        state = current_state(host)?;
                        if state.leafed_through_id >= target_id {
                            break 'windows;
                        }
                    }
                    Attempt::Blocked => {
                        report.stop = Stop::Stalled;
                        break 'windows;
                    }
                    Attempt::Empty => {
                        report.stop = Stop::Empty;
                        break 'windows;
                    }
                }
            };
            report.windows += 1;
            report.leaves += next.leaf_count - state.leaf_count;
            state = next;
            self.windows_since_head += 1;
            if self.windows_since_head >= BACKFILL_HEAD_EVERY_WINDOWS {
                report.heads.extend(self.publish_head(host, signer, clock)?);
            }
        }
        // The backfill ends when the tree reaches its target: one receipt, signed with no lock
        // held, stored in the transaction that sets `backfill_done` (E36-REQ-121).
        if mode == Mode::Backfill
            && report.stop == Stop::CaughtUp
            && state.leafed_through_id >= target_id
        {
            self.finish_backfill(host, signer)?;
            report.backfill_receipt = true;
        }
        // A head covers a contiguous prefix and is signed at the leaf count only when that count
        // covers the target, or up to a stalled or interrupted window. A tick that gave up on
        // discarded windows or found nothing to read signs nothing; a size-0 head is signed only
        // for a target of 0 (a fresh Host).
        let head_allowed = match report.stop {
            Stop::CaughtUp => true,
            Stop::Stalled | Stop::Interrupted => state.leaf_count > 0,
            Stop::AttemptsExhausted | Stop::Empty => false,
        };
        if head_allowed {
            report.heads.extend(self.publish_head(host, signer, clock)?);
        }
        Ok(report)
    }

    /// Sign the one backfill receipt and end the backfill in the same transaction that stores it.
    /// The digest covers every reason-1 gap leaf in leaf order. Nothing here reads a row.
    fn finish_backfill(
        &mut self,
        host: &mut dyn CycleHost,
        signer: &dyn Signer,
    ) -> Result<(), CycleError> {
        let state = current_state(host)?;
        if state.backfill_done {
            return Ok(());
        }
        let mut digest = Sha256::new();
        host.read(&mut |conn| {
            digest = Sha256::new();
            let mut gaps = conn.prepare_cached(
                "SELECT leaf_index, after_id, last_id, reason, evidence FROM tlog_gap
                 WHERE reason = 1 ORDER BY leaf_index",
            )?;
            let mut rows = gaps.query([])?;
            while let Some(row) = rows.next()? {
                let (leaf_index, after_id, last_id, reason): (i64, i64, i64, i64) =
                    (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?);
                let evidence: Vec<u8> = row.get(4)?;
                digest.update((leaf_index as u64).to_be_bytes());
                digest.update((after_id as u64).to_be_bytes());
                digest.update((last_id as u64).to_be_bytes());
                digest.update([reason as u8]);
                digest.update(&evidence);
            }
            Ok(())
        })?;
        let gaps_sha256: Hash = digest.finalize().into();
        let body = BackfillReceipt {
            log_id: &state.log_id,
            leaf_count_at_backfill: state.leaf_count,
            gaps_sha256: &gaps_sha256,
            signed_at_size: state.leaf_count,
        }
        .body();
        let signature = signer
            .sign(Purpose::Receipt { kind: "backfill" }, body.as_bytes())
            .map_err(CycleError::Signer)?
            .into_iter()
            .next()
            .ok_or_else(|| CycleError::Signer("no key signed the backfill receipt".into()))?;
        let line = receipt_line(
            "backfill",
            &body,
            &key_id(&signature.public_key),
            &signature.signature,
        );
        host.write(&mut |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let (count, through, done): (i64, i64, i64) = tx
                .query_row(
                    "SELECT leaf_count, leafed_through_id, backfill_done FROM tlog_state
                     WHERE id = 1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?
                .ok_or(CycleError::StateAbsent)?;
            if done != 0
                || u64::try_from(count).ok() != Some(state.leaf_count)
                || through != state.leafed_through_id
            {
                return Err(CycleError::Continuity(
                    "the tree store moved while the backfill receipt was being signed".into(),
                ));
            }
            tx.execute(
                "INSERT INTO tlog_receipt (kind, key, seq, body) VALUES ('backfill', 0, 1, ?1)",
                [&line],
            )?;
            // kind, key, seq and the line, as the other receipts are charged.
            crate::store::charge_row(&tx, 8 + 8 + 8 + line.len() as i64)?;
            crate::state::mark_backfill_done(&tx)?;
            tx.commit()?;
            Ok(())
        })
    }

    /// Sign and store a head at the frontier's current leaf count if it is above the last signed
    /// size (or no head exists yet). Adds no window and no gap: this is a forced checkpoint
    /// during a backfill. Returns `None` when nothing new was leafed.
    pub fn publish_head(
        &mut self,
        host: &mut dyn CycleHost,
        signer: &dyn Signer,
        clock: &dyn Clock,
    ) -> Result<Option<PublishedHead>, CycleError> {
        let state = current_state(host)?;
        if let (Some(signed), Some(signed_root)) = (state.signed_size, state.signed_root) {
            // signer_state.rule_sign_only_an_extension: a head is stored only if it extends the
            // last signed one. A count below it is a rewound or restored store; the same count
            // under another root is a fork. Equal size and root is the idempotent re-sign.
            if state.leaf_count < signed {
                return Err(CycleError::Continuity(format!(
                    "the tree holds {} leaves but a head of size {signed} was signed",
                    state.leaf_count
                )));
            }
            if state.leaf_count == signed {
                if state.frontier.root() != signed_root {
                    return Err(CycleError::Continuity(format!(
                        "the tree of size {signed} has another root than the signed head"
                    )));
                }
                return Ok(None);
            }
        }
        let size = state.leaf_count;
        let root = state.frontier.root();
        let origin = origin_of(&state.log_id);
        let text = note_text(&origin, size, &root);
        // Signing is slow and outside every lock.
        let signatures = signer
            .sign(Purpose::Note { origin: &origin }, text.as_bytes())
            .map_err(CycleError::Signer)?;
        let note = assemble_note(&origin, size, &root, &signatures)?;
        let frontier = state.frontier.to_bytes();
        let signed_at_ns = clock.unix_nanos();
        let stored_bytes = CHECKPOINT_ROW_BYTES + note.len() as i64 + ROW_OVERHEAD_BYTES;
        host.write(&mut |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let (count, signed): (i64, Option<i64>) = tx
                .query_row(
                    "SELECT leaf_count, signed_size FROM tlog_state WHERE id = 1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?
                .ok_or(CycleError::StateAbsent)?;
            // Only the cycle moves these; a change means a resume or a second runner.
            if u64::try_from(count).ok() != Some(size)
                || signed.map(u64::try_from).transpose().ok().flatten() != state.signed_size
            {
                return Err(CycleError::Continuity(
                    "the tree store moved while the head was being signed".into(),
                ));
            }
            tx.execute(
                "INSERT INTO tlog_checkpoint (size, root, note, signed_at_ns)
                 VALUES (?1, ?2, ?3, ?4)",
                params![size as i64, &root[..], note, signed_at_ns],
            )?;
            tx.execute(
                "UPDATE tlog_state SET signed_size = ?1, signed_root = ?2, signed_frontier = ?3,
                     store_bytes = store_bytes + ?4 WHERE id = 1",
                params![size as i64, &root[..], &frontier[..], stored_bytes],
            )?;
            tx.commit()?;
            Ok(())
        })?;
        signer
            .persist_state(&SignedHead {
                log_id: &state.log_id,
                size,
                root: &root,
                frontier: &frontier,
            })
            .map_err(|message| CycleError::SignerStatePending {
                head: PublishedHead { size, root },
                message,
            })?;
        self.windows_since_head = 0;
        Ok(Some(PublishedHead { size, root }))
    }

    fn attempt(
        &self,
        host: &mut dyn CycleHost,
        salts: &mut dyn SaltSource,
        state: &TreeState,
        target_id: i64,
    ) -> Result<Attempt, CycleError> {
        let after_id = state.leafed_through_id;
        // Counters first, in a snapshot of their own that ends before the rows are read:
        // anything that changes either afterwards makes the commit guard discard. A rotation
        // moving rows between the registry and the live log holds the gate for the whole read and
        // bumps `registry_generation`, so a hole in a window is never transient.
        let counters = read_counters(host)?;
        let window = host.read_window(after_id, target_id, self.window_rows)?;
        if window.rows.is_empty() && window.expired.is_empty() && window.last_id == after_id {
            return Ok(Attempt::Empty);
        }
        if window.last_id > target_id {
            return Err(CycleError::Window(format!(
                "the window ends at id {} above the target {target_id}",
                window.last_id
            )));
        }
        let stored = load_stored(host, after_id + 1, window.last_id)?;
        let unexplained = u64::try_from(
            plan(after_id, &window)?
                .iter()
                .filter(|step| {
                    matches!(step, Step::Gap(gap) if gap.reason == crate::leaf::GapReason::Unexplained)
                })
                .count(),
        )
        .unwrap_or(u64::MAX);
        // Hashing: no lock, no transaction.
        let computed = compute(state, &window, &stored, salts)?;
        match install(host, state, &window, counters, &computed)? {
            Install::Done(added) => {
                let mut next = state.clone();
                next.leafed_through_id = window.last_id;
                next.leaf_count = computed.leaf_count;
                next.frontier = computed.frontier;
                next.mutation_epoch = counters.0;
                next.registry_generation = counters.1;
                next.store_bytes += added;
                Ok(Attempt::Installed(Box::new(next), unexplained))
            }
            Install::Discarded => Ok(Attempt::Discarded),
            Install::Blocked => Ok(Attempt::Blocked),
        }
    }
}

/// `(mutation_epoch, registry_generation)`.
fn read_counters(host: &mut dyn CycleHost) -> Result<(i64, i64), CycleError> {
    let mut found = None;
    host.read(&mut |conn| {
        found = conn
            .query_row(
                "SELECT mutation_epoch, registry_generation FROM tlog_state WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        Ok(())
    })?;
    found.ok_or(CycleError::StateAbsent)
}

/// Salts and shredded commitments already stored for the ids of a window. A row leafed before
/// (and not yet signed, or rewound) keeps its leaf: it is never given a fresh salt.
fn load_stored(
    host: &mut dyn CycleHost,
    first_id: i64,
    last_id: i64,
) -> Result<BTreeMap<i64, Stored>, CycleError> {
    let mut stored = BTreeMap::new();
    host.read(&mut |conn| {
        stored.clear();
        let mut salts = conn.prepare_cached(
            "SELECT insertion_id, salt FROM tlog_salt WHERE insertion_id BETWEEN ?1 AND ?2",
        )?;
        let mut rows = salts.query(params![first_id, last_id])?;
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            let bytes: Vec<u8> = row.get(1)?;
            let salt = Salt::try_from(bytes.as_slice())
                .map_err(|_| CycleError::Corrupt(format!("tlog_salt {id} is not 16 bytes")))?;
            stored.insert(id, Stored::Salt(salt));
        }
        // A shredded commitment is final: it wins over a salt that should no longer exist.
        let mut shreds = conn.prepare_cached(
            "SELECT insertion_id, payload_commitment FROM tlog_shred
             WHERE insertion_id BETWEEN ?1 AND ?2",
        )?;
        let mut rows = shreds.query(params![first_id, last_id])?;
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            let bytes: Vec<u8> = row.get(1)?;
            let pc = Hash::try_from(bytes.as_slice())
                .map_err(|_| CycleError::Corrupt(format!("tlog_shred {id} is not 32 bytes")))?;
            stored.insert(id, Stored::Shredded(pc));
        }
        Ok(())
    })?;
    Ok(stored)
}

fn compute(
    state: &TreeState,
    window: &RawWindow,
    stored: &BTreeMap<i64, Stored>,
    salts: &mut dyn SaltSource,
) -> Result<Computed, CycleError> {
    let steps = plan(state.leafed_through_id, window)?;
    let mut frontier = state.frontier.clone();
    let mut index = state.leaf_count;
    let mut computed = Computed {
        leaf_count: index,
        frontier: Frontier::new(),
        salts: Vec::new(),
        nodes: Vec::new(),
        gaps: Vec::new(),
    };
    for step in steps {
        let leaf = match step {
            Step::Gap(gap) => {
                computed.gaps.push((index, gap));
                gap.leaf()
            }
            Step::Row(row) => {
                let id = row.insertion_id();
                let commitment = match stored.get(&id) {
                    Some(Stored::Salt(salt)) => row.commitment(salt),
                    Some(Stored::Shredded(pc)) => *pc,
                    None => {
                        let mut salt = [0u8; 16];
                        salts
                            .fill(&mut salt)
                            .map_err(|e| CycleError::Host(format!("salt source: {e}")))?;
                        computed.salts.push((id, salt));
                        row.commitment(&salt)
                    }
                };
                row.leaf(&commitment)
            }
        };
        if let Some(node) = frontier.append_leaf(leaf) {
            computed.nodes.push(node);
        }
        index += 1;
    }
    computed.leaf_count = index;
    computed.frontier = frontier;
    Ok(computed)
}

enum Install {
    /// Installed; the bytes the evidence counter grew by.
    Done(i64),
    Discarded,
    Blocked,
}

/// The window transaction, under the adapter's mutex: re-read, compare, write, commit.
fn install(
    host: &mut dyn CycleHost,
    state: &TreeState,
    window: &RawWindow,
    counters: (i64, i64),
    computed: &Computed,
) -> Result<Install, CycleError> {
    let first_id = state.leafed_through_id + 1;
    let last_id = window.last_id;
    let added = computed.salts.len() as i64 * (SALT_ROW_BYTES + ROW_OVERHEAD_BYTES)
        + computed.nodes.len() as i64 * (NODE_ROW_BYTES + ROW_OVERHEAD_BYTES)
        + computed.gaps.len() as i64 * (GAP_ROW_BYTES + ROW_OVERHEAD_BYTES);
    let frontier = computed.frontier.to_bytes();
    let mut outcome = Install::Discarded;
    host.write(&mut |conn| {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (through, count, epoch, generation): (i64, i64, i64, i64) = tx
            .query_row(
                "SELECT leafed_through_id, leaf_count, mutation_epoch, registry_generation
                 FROM tlog_state WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?
            .ok_or(CycleError::StateAbsent)?;
        let blocked: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM tlog_op WHERE first_id <= ?2 AND last_id >= ?1)",
            params![first_id, last_id],
            |row| row.get(0),
        )?;
        // A moved store is discarded before a blocking operation is reported: the operation
        // may be a stale view of a store that has changed since.
        if through != state.leafed_through_id
            || u64::try_from(count).ok() != Some(state.leaf_count)
            || epoch != counters.0
            || generation != counters.1
        {
            outcome = Install::Discarded;
            return Ok(());
        }
        if blocked {
            outcome = Install::Blocked;
            return Ok(());
        }
        {
            let mut salt =
                tx.prepare_cached("INSERT INTO tlog_salt (insertion_id, salt) VALUES (?1, ?2)")?;
            for (id, bytes) in &computed.salts {
                salt.execute(params![id, &bytes[..]])?;
            }
            let mut node =
                tx.prepare_cached("INSERT INTO tlog_node (node_index, hash) VALUES (?1, ?2)")?;
            for done in &computed.nodes {
                node.execute(params![done.node_index as i64, &done.hash[..]])?;
            }
            let mut gap = tx.prepare_cached(
                "INSERT INTO tlog_gap (leaf_index, after_id, last_id, reason, evidence)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for (leaf_index, g) in &computed.gaps {
                gap.execute(params![
                    *leaf_index as i64,
                    g.after_id,
                    g.last_id,
                    g.reason as i64,
                    &g.evidence[..]
                ])?;
            }
        }
        tx.execute(
            "UPDATE tlog_state SET leafed_through_id = ?1, leaf_count = ?2, frontier = ?3,
                 store_bytes = store_bytes + ?4 WHERE id = 1",
            params![last_id, computed.leaf_count as i64, &frontier[..], added],
        )?;
        tx.commit()?;
        outcome = Install::Done(added);
        Ok(())
    })?;
    Ok(outcome)
}
