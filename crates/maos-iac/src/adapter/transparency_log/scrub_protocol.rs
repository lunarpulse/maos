//! The mutation protocol of a scrub (E36 C-10, AD-35, story 36.2-B).
//!
//! A live scrub is one write transaction (`write_erasure_body`). A sealed scrub rewrites a file
//! the evidence tree already covers, so it is a protocol with a durable record:
//!
//! 1. Refuse up front without the sealer or, on an active store, the evidence key.
//! 2. First transaction: the redistill requests, the shred rows, the receipts, the epoch bump
//!    and a `tlog_op` row (`phase = shredded`) with the forget intent id, the exact replacement
//!    bodies and the staged names.
//! 3. Stage: copy the segment, `UPDATE` the copy with `secure_delete` on, `VACUUM INTO` a new
//!    file, fsync, check the rowid-to-frame-id mapping and the row count against the old file,
//!    remove the intermediates (`phase = staged`, with the file digest).
//! 4. Sign the manifest and stage it (`phase = manifest_staged`, with its digest).
//! 5. Rename the file, rename the manifest (`phase = renamed`).
//! 6. Final transaction: the registry update, `registry_generation`, the markers and the
//!    deletion of the `tlog_op` row.
//!
//! A kill at any point is undone or completed by [`TransparencyLogAdapter::recover_interrupted_scrubs`]
//! at boot, from the row alone: it checks every replacement against its receipt, never recomputes
//! one from a principal, and redoes the renames by digest. Everything here runs under the erasure
//! flock and the rotation gate, taken in that order by the caller.

use super::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use maos_tlog::erasure_lock::{self, Rank};
use maos_tlog::op::{self, Op, Phase};
use maos_tlog::scrub::{record_scrub, replacement_digest, store_active, ScrubEvidence, Signing};
use maos_tlog::{CycleError, RawRow, Signer};

use rotation::{read_registry, write_synced, SegmentRef};

/// One full-body scrub: the body, the five committed columns and the intent change together. A kind 7
/// `lifecycle.load` row without a capability token (the kernel's own admission row) keeps its intent, a
/// closed string with no personal data: the admission owner map finds its rows by it (contract v1.6.1). A
/// row with a token is not one, and losing its token here must not turn it into one.
/// (`leaf_and_tree.scrub.rewrites.one_statement`).
pub(super) const FULL_BODY_UPDATE_SQL: &str = "UPDATE transparency_log SET payload_redacted=?1, \
     from_spirit_id='', to_spirit_id='', capability_token=NULL, correlation_id=NULL, \
     intent = CASE WHEN kind = 7 AND intent = 'lifecycle.load' AND capability_token IS NULL THEN intent ELSE 'frame.scrubbed' END \
     WHERE frame_id=?2 AND kind=?3";
/// A dimensional scrub (kinds 28 and 29) leaves the five columns as they are.
pub(super) const DIMENSIONAL_UPDATE_SQL: &str =
    "UPDATE transparency_log SET payload_redacted=?1 WHERE frame_id=?2 AND kind=?3";

/// The dimensional kinds: the body keeps the record with one principal's values removed.
pub(super) const fn is_dimensional(kind: i64) -> bool {
    matches!(kind, 28 | 29)
}

/// Rows that are never scrub targets: the forget's own records and the uninstall trail
/// (`leaf_and_tree.scrub.never_scrub_targets`).
pub(super) fn is_protected_intent(intent: &str) -> bool {
    matches!(
        intent,
        "principal.forget"
            | "principal.forget.held"
            | "principal.forget.intent"
            | "distillate.redacted"
    ) || intent.starts_with("principal.uninstall.")
}

pub(super) fn io_error(error: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::other(error.to_string())
}

/// A tree-store failure as the adapter's error: a SQLite failure stays one, the rest is I/O.
pub(super) fn evidence_error(error: CycleError) -> AuditError {
    match error {
        CycleError::Sqlite(error) => AuditError::SqliteWriteFatal(error),
        other => AuditError::Io(io_error(format!("evidence store: {other}"))),
    }
}

/// Time for the bounded WAL truncate, injectable so a test needs no real wait.
pub trait ScrubClock: Send + Sync {
    /// A monotonic reading.
    fn now(&self) -> Duration;
    fn sleep(&self, duration: Duration);
}

#[derive(Debug)]
struct SystemScrubClock(std::time::Instant);

impl ScrubClock for SystemScrubClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// What an erasure report may claim (`writer_interlock.claim_wording`, E36-REQ-127): only data
/// deleted after the upgrade, and nothing about the places a scrub cannot reach.
pub const ERASURE_CLAIM: &str = "For data deleted after the upgrade, the payload, the salt and, \
after a full-body scrub, the original values of the five committed columns of the scrubbed row are \
not recoverable through SQLite, the evidence bundle or the Host's files. Not claimed: data deleted \
before the upgrade (no overwrite pass is built), raw media, filesystem snapshots, SSD wear \
levelling, backups, SIEM sinks, bundles exported before the scrub, and WAL frames until the \
truncate completes (`scrub_wal_pending`).";

/// The environment name of the Host key `audit_scrub_truncate_wait_secs`.
pub const ENV_SCRUB_TRUNCATE_WAIT_SECS: &str = "MAOS_AUDIT_SCRUB_TRUNCATE_WAIT_SECS";

/// One value of `audit_scrub_truncate_wait_secs`: whole seconds, 1 to 3600.
pub fn parse_scrub_truncate_wait(value: &str) -> Result<Duration, String> {
    match value.trim().parse::<u64>() {
        Ok(secs) if (1..=3600).contains(&secs) => Ok(Duration::from_secs(secs)),
        _ => Err(format!(
            "{ENV_SCRUB_TRUNCATE_WAIT_SECS} = {value:?}: must be a whole number of seconds from 1 to 3600"
        )),
    }
}

/// `audit_scrub_truncate_wait_secs` when the Host does not set it.
pub const DEFAULT_SCRUB_TRUNCATE_WAIT: Duration = Duration::from_secs(30);
const TRUNCATE_POLL: Duration = Duration::from_millis(100);

/// A step a test stops the protocol after. The production build never stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub(super) enum Step {
    /// Inside the first transaction, before it commits.
    InsideFirstTransaction,
    /// The segment is copied for the work file; nothing is updated or staged yet.
    AfterWorkCopy,
    /// The first transaction committed: `phase = shredded`.
    AfterFirstTransaction,
    /// The staged file is complete and checked, `phase` not yet recorded.
    AfterFileStaged,
    /// `phase = staged` recorded.
    AfterStagedPhase,
    /// The staged manifest is written, `phase` not yet recorded.
    AfterManifestWritten,
    /// `phase = manifest_staged` recorded.
    AfterManifestStagedPhase,
    /// The file is renamed, the manifest is not.
    BetweenRenames,
    /// Both renames are done, `phase` not yet recorded.
    AfterRenames,
    /// `phase = renamed` recorded.
    AfterRenamedPhase,
    /// Everything is done but the final transaction.
    BeforeFinalTransaction,
}

/// The adapter's scrub state that is not a lock or a connection.
pub(super) struct ScrubRuntime {
    signer: std::sync::OnceLock<Arc<dyn Signer + Send + Sync>>,
    wait: Mutex<Duration>,
    clock: Mutex<Arc<dyn ScrubClock>>,
    /// The last reason a pending operation could not finish, for the status.
    stalled: Mutex<Option<String>>,
    #[cfg(test)]
    fault: Mutex<Option<Step>>,
    /// A test process that is killed from outside waits here, at a step, after writing a flag file.
    #[cfg(test)]
    pause: Mutex<Option<(Step, std::path::PathBuf)>>,
}

impl Default for ScrubRuntime {
    fn default() -> Self {
        Self {
            signer: std::sync::OnceLock::new(),
            wait: Mutex::new(DEFAULT_SCRUB_TRUNCATE_WAIT),
            clock: Mutex::new(Arc::new(SystemScrubClock(std::time::Instant::now()))),
            stalled: Mutex::new(None),
            #[cfg(test)]
            fault: Mutex::new(None),
            #[cfg(test)]
            pause: Mutex::new(None),
        }
    }
}

impl std::fmt::Debug for ScrubRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScrubRuntime")
            .field("signer", &self.signer.get().is_some())
            .finish()
    }
}

/// An evidence signer is already installed on this adapter.
#[derive(Debug, thiserror::Error)]
#[error("an evidence signer is already installed")]
pub struct SignerAlreadyInstalled;

/// A pending sealed scrub, as the status shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingScrub {
    pub op_id: i64,
    /// The segment's `seq`.
    pub seq: u64,
    pub first_id: i64,
    pub last_id: i64,
    pub phase: &'static str,
    /// Why recovery could not finish it, once recovery has tried.
    pub stalled: Option<String>,
}

/// The erasure part of the audit status. Story 36.5 composes these into `maosctl audit status`;
/// until then the adapter returns them as typed values (`story_rulings_v1_6_0.r7_no_status_command`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ErasureState {
    /// Scrubbed rows with no receipt (`scrub_unreceipted`, OD-13 A).
    pub scrub_unreceipted: u64,
    /// The WAL truncate did not finish within its wait (`scrub_wal_pending`).
    pub scrub_wal_pending: bool,
    /// A sealed scrub that has not finished (`degraded_erasure_recovery`): export refuses and the
    /// windows that overlap its id range wait.
    pub degraded_erasure_recovery: Option<PendingScrub>,
}

/// What a forget's scrubs left that an operator must be told (E36-REQ-127, -151, -157).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScrubReport {
    /// Frames scrubbed while the store was active and no evidence key signed: `scrub_unreceipted`.
    pub scrub_unreceipted: Vec<String>,
    /// The WAL truncate did not finish in its wait: `scrub_wal_pending`.
    pub scrub_wal_pending: bool,
    /// Dead exporters' private `.partial` bundles removed when the scrub completed (a killed export
    /// leaves one, and it may hold what this scrub erased).
    pub export_partials_removed: usize,
    /// The first failure to remove one: the file may still hold a scrubbed payload.
    pub export_partials_cleanup_failed: Option<String>,
}

/// What the partial-bundle cleanup of the scrubs completed on this thread since the last reset did.
#[derive(Default)]
struct Cleanup {
    removed: usize,
    failed: Option<String>,
}

thread_local! {
    static LAST_REPORT: std::cell::RefCell<Option<ScrubReport>> = const { std::cell::RefCell::new(None) };
    static CLEANUP: std::cell::RefCell<Cleanup> = std::cell::RefCell::new(Cleanup::default());
}

pub(super) fn reset_cleanup() {
    CLEANUP.with(|cleanup| *cleanup.borrow_mut() = Cleanup::default());
}

/// What the cleanups since the last reset removed, and the first one that failed.
pub(super) fn take_cleanup() -> (usize, Option<String>) {
    CLEANUP.with(|cleanup| {
        let done = std::mem::take(&mut *cleanup.borrow_mut());
        (done.removed, done.failed)
    })
}

pub(super) fn set_scrub_report(report: Option<ScrubReport>) {
    LAST_REPORT.with(|last| *last.borrow_mut() = report);
}

/// The report of the last [`TransparencyLogAdapter::scrub_forget_frames`] run on THIS thread, once.
/// The kernel's forget keeps its five-part return value; the operator door, which calls it on one
/// thread, reads what the scrub has to say here and puts it in the outcome the operator sees.
pub fn take_scrub_report() -> Option<ScrubReport> {
    LAST_REPORT.with(|last| last.borrow_mut().take())
}

/// What boot recovery did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecoveryReport {
    /// Operations that were completed.
    pub completed: Vec<i64>,
    /// Operations that could not be completed, with the reason; they stay pending.
    pub stalled: Vec<(i64, String)>,
    /// The rows the completed operations scrubbed: `(forget intent id, kind, frame id as 32 plain hex)`.
    pub rows: Vec<(Option<[u8; 16]>, i64, String)>,
    /// What recovery did for each completed operation, in order: `stage_file`, `stage_manifest`,
    /// `renames`, `final_transaction`, and `restage_after_damage` or `resign_manifest` where a
    /// staged artifact failed its digest.
    pub steps: Vec<(i64, Vec<&'static str>)>,
}

/// What one run of the protocol did.
pub(super) struct Advanced {
    pub rows: Vec<PlannedRow>,
    pub steps: Vec<&'static str>,
}

/// One row of a sealed scrub as the `tlog_op` record keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PlannedRow {
    pub frame_id: [u8; 16],
    pub insertion_id: i64,
    pub kind: i64,
    /// The replacement body exactly as it will be stored.
    pub body: Vec<u8>,
    /// The marker payload appended in the final transaction.
    pub marker: Vec<u8>,
}

const BLOB_MAGIC: &[u8; 6] = b"MSCRB1";

/// `magic || u32be count || per row: frame_id(16) || i64be insertion_id || i64be kind ||
/// sha256(body)(32) || u32be len || body || u32be len || marker`. The digest lets recovery tell a
/// damaged record from an intact one before it looks at a receipt.
pub(super) fn encode_plan(rows: &[PlannedRow]) -> Result<Vec<u8>, AuditError> {
    let too_long = || AuditError::Serialization("a replacement body is longer than 4 GiB".into());
    let mut out = Vec::with_capacity(
        BLOB_MAGIC.len()
            + 4
            + rows
                .iter()
                .map(|r| 80 + r.body.len() + r.marker.len())
                .sum::<usize>(),
    );
    out.extend_from_slice(BLOB_MAGIC);
    out.extend_from_slice(
        &u32::try_from(rows.len())
            .map_err(|_| too_long())?
            .to_be_bytes(),
    );
    for row in rows {
        out.extend_from_slice(&row.frame_id);
        out.extend_from_slice(&row.insertion_id.to_be_bytes());
        out.extend_from_slice(&row.kind.to_be_bytes());
        out.extend_from_slice(&replacement_digest(&row.body));
        out.extend_from_slice(
            &u32::try_from(row.body.len())
                .map_err(|_| too_long())?
                .to_be_bytes(),
        );
        out.extend_from_slice(&row.body);
        out.extend_from_slice(
            &u32::try_from(row.marker.len())
                .map_err(|_| too_long())?
                .to_be_bytes(),
        );
        out.extend_from_slice(&row.marker);
    }
    Ok(out)
}

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], AuditError> {
        if self.0.len() < n {
            return Err(AuditError::Serialization(
                "the tlog_op record is truncated".into(),
            ));
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], AuditError> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }
    fn len(&mut self) -> Result<usize, AuditError> {
        usize::try_from(u32::from_be_bytes(self.array()?))
            .map_err(|_| AuditError::Serialization("the tlog_op record is malformed".into()))
    }
}

/// The inverse of [`encode_plan`]. A body whose digest is not the one stored beside it is an error.
pub(super) fn decode_plan(blob: &[u8]) -> Result<Vec<PlannedRow>, AuditError> {
    let mut cursor = Cursor(blob);
    if cursor.take(BLOB_MAGIC.len())? != BLOB_MAGIC {
        return Err(AuditError::Serialization(
            "the tlog_op record has an unknown form".into(),
        ));
    }
    let count = cursor.len()?;
    let mut rows = Vec::new();
    for _ in 0..count {
        let frame_id = cursor.array::<16>()?;
        let insertion_id = i64::from_be_bytes(cursor.array()?);
        let kind = i64::from_be_bytes(cursor.array()?);
        let stored_digest = cursor.array::<32>()?;
        let body_len = cursor.len()?;
        let body = cursor.take(body_len)?.to_vec();
        let marker_len = cursor.len()?;
        let marker = cursor.take(marker_len)?.to_vec();
        if replacement_digest(&body) != stored_digest {
            return Err(AuditError::Serialization(format!(
                "the stored replacement of frame {} does not match its recorded digest",
                format_frame_id_hex(&frame_id)
            )));
        }
        rows.push(PlannedRow {
            frame_id,
            insertion_id,
            kind,
            body,
            marker,
        });
    }
    if !cursor.0.is_empty() {
        return Err(AuditError::Serialization(
            "the tlog_op record has trailing bytes".into(),
        ));
    }
    Ok(rows)
}

/// The three names a sealed scrub stages, recorded in the first transaction.
struct Names {
    staged: PathBuf,
    work: PathBuf,
    staged_manifest: PathBuf,
}

impl Names {
    fn text(segment: &SegmentRef) -> String {
        let file = segment.file_name();
        format!(
            "{file}.resealing\n{file}.resealing.work\n{}.resealing",
            segment.manifest_name()
        )
    }

    /// A tampered record must not make recovery write outside the segment directory.
    fn parse(dir: &Path, text: &str) -> Result<Self, AuditError> {
        let mut lines = text.lines();
        let mut next = || -> Result<PathBuf, AuditError> {
            let name = lines
                .next()
                .filter(|name| {
                    !name.is_empty()
                        && Path::new(name)
                            .file_name()
                            .is_some_and(|f| f == std::ffi::OsStr::new(name))
                })
                .ok_or_else(|| {
                    AuditError::Serialization("the staged names are malformed".into())
                })?;
            Ok(dir.join(name))
        };
        Ok(Self {
            staged: next()?,
            work: next()?,
            staged_manifest: next()?,
        })
    }
}

#[cfg(test)]
thread_local! {
    /// Whole-file digest passes this thread made (a test counts them on the straight path).
    pub(super) static HASH_PASSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn sha256_file(path: &Path) -> std::io::Result<[u8; 32]> {
    use std::io::Read;
    #[cfg(test)]
    HASH_PASSES.with(|n| n.set(n.get() + 1));
    let mut file = std::fs::File::open(path)?;
    let mut context = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        context.update(&buffer[..read]);
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(context.finish().as_ref());
    Ok(out)
}

fn hex_of(bytes: &[u8]) -> String {
    maos_tlog::receipt::hex(bytes)
}

fn remove_if_present(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// A SQLite file and its sidecars.
fn remove_database(path: &Path) -> std::io::Result<()> {
    for suffix in ["", "-journal", "-wal", "-shm"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        remove_if_present(Path::new(&name))?;
    }
    Ok(())
}

pub(super) fn sync_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::File::open(dir)?.sync_all()
}

/// What the sealed scrub of one segment needs.
pub(super) struct SealedPlan {
    pub segment: SegmentRef,
    pub rows: Vec<PlannedRow>,
    /// Each row as the segment stores it, in the order of `rows`.
    pub raws: Vec<RawRow>,
    /// The redistill request payloads, already redacted, written in the first transaction.
    pub requests: Vec<Vec<u8>>,
    pub intent: Option<[u8; 16]>,
}

impl TransparencyLogAdapter {
    /// `<audit dir>`: where the erasure flock lives. `None` for an in-memory log.
    pub(super) fn audit_dir(&self) -> Option<&Path> {
        self.segments_dir.as_deref().and_then(Path::parent)
    }

    /// Lock order (1): the erasure flock, taken exclusively and waited for. The caller holds
    /// nothing that ranks after it.
    pub(super) fn erasure_flock(&self) -> Result<Option<erasure_lock::ErasureLock>, AuditError> {
        self.audit_dir()
            .map(|dir| erasure_lock::acquire(dir, erasure_lock::Mode::Exclusive))
            .transpose()
            .map_err(AuditError::Io)
    }

    /// Install the evidence signer: the Host's evidence subkey behind [`Signer`]. Until one is
    /// installed an active store records every live scrub as unreceipted and refuses a sealed one.
    pub fn install_evidence_signer(
        &self,
        signer: Arc<dyn Signer + Send + Sync>,
    ) -> Result<(), SignerAlreadyInstalled> {
        self.scrub_rt
            .signer
            .set(signer)
            .map_err(|_| SignerAlreadyInstalled)
    }

    /// `audit_scrub_truncate_wait_secs`: how long scrub completion waits for the WAL truncate.
    pub fn set_scrub_truncate_wait(&self, wait: Duration) {
        *self.scrub_rt.wait.lock().unwrap_or_else(|e| e.into_inner()) = wait;
    }

    /// Replace the clock the bounded truncate wait reads (tests).
    #[doc(hidden)]
    pub fn set_scrub_clock(&self, clock: Arc<dyn ScrubClock>) {
        *self
            .scrub_rt
            .clock
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = clock;
    }

    pub(super) fn live_signing(&self) -> Signing<'_> {
        match self.scrub_rt.signer.get() {
            Some(signer) => Signing::Preferred(&**signer),
            None => Signing::Absent,
        }
    }

    fn required_signing(&self) -> Signing<'_> {
        match self.scrub_rt.signer.get() {
            Some(signer) => Signing::Required(&**signer),
            None => Signing::Absent,
        }
    }

    #[cfg(test)]
    pub(super) fn stop_after(&self, step: Step) {
        *self
            .scrub_rt
            .fault
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(step);
    }

    /// A child process of a kill test waits at `step` after writing `flag`; its parent kills it.
    #[cfg(test)]
    pub(super) fn pause_at(&self, step: Step, flag: std::path::PathBuf) {
        *self
            .scrub_rt
            .pause
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some((step, flag));
    }

    /// Where a test stops the protocol, standing in for a kill: the call fails, nothing is cleaned
    /// up, and the next adapter on the same files finds exactly what a dead process left.
    #[cfg_attr(not(test), allow(unused_variables, clippy::unused_self))]
    fn reached(&self, step: Step) -> Result<(), AuditError> {
        #[cfg(test)]
        {
            let paused = self
                .scrub_rt
                .pause
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some((at, flag)) = paused {
                if at == step {
                    let _ = std::fs::write(&flag, "paused");
                    std::thread::sleep(Duration::from_secs(300));
                }
            }
            let mut armed = self
                .scrub_rt
                .fault
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if *armed == Some(step) {
                *armed = None;
                return Err(AuditError::Io(io_error(format!("stopped after {step:?}"))));
            }
        }
        Ok(())
    }

    /// The first statement of a sealed scrub: no sealer, or no evidence key on an active store, and
    /// nothing is changed (E36-REQ-150, OD-13 A).
    pub(super) fn refuse_sealed_scrub_without_keys(
        &self,
        segment: &SegmentRef,
    ) -> Result<Arc<dyn SegmentSealer>, AuditError> {
        let refuse = |why: &str| {
            AuditError::Io(io_error(format!(
                "re-sealing segment {} failed: {why}",
                segment.seq
            )))
        };
        let sealer = self.sealer.get().ok_or_else(|| {
            refuse(&RotationError::Unsealed("no audit signing key was loaded".into()).to_string())
        })?;
        let active = {
            let inner = self.inner.lock();
            store_active(&inner.conn).map_err(evidence_error)?
        };
        if active && self.scrub_rt.signer.get().is_none() {
            return Err(refuse(
                "the evidence key is unavailable, so the scrub cannot be receipted",
            ));
        }
        Ok(Arc::clone(sealer))
    }

    /// One no-wait attempt at a truncate a scrub left pending, for a caller whose policy tick does not
    /// run (the policy is unreadable): the pending state must not wait for the policy.
    pub fn retry_scrub_wal_truncate(&self) {
        self.inner.lock().retry_wal_truncate();
    }

    /// The typed erasure state (`scrub_unreceipted`, `scrub_wal_pending`, `degraded_erasure_recovery`).
    pub fn erasure_state(&self) -> Result<ErasureState, AuditError> {
        let stalled = self
            .scrub_rt
            .stalled
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let inner = self.inner.lock();
        let unreceipted = if store_active(&inner.conn).map_err(evidence_error)? {
            let count: i64 = inner
                .conn
                .query_row("SELECT count(*) FROM tlog_unreceipted", [], |row| {
                    row.get(0)
                })
                .map_err(AuditError::SqliteRead)?;
            u64::try_from(count).unwrap_or(0)
        } else {
            0
        };
        let pending = op::pending_ops(&inner.conn)
            .map_err(evidence_error)?
            .into_iter()
            .next()
            .map(|op| PendingScrub {
                op_id: op.op_id,
                seq: u64::try_from(op.seq).unwrap_or(0),
                first_id: op.first_id,
                last_id: op.last_id,
                phase: op.phase.as_str(),
                stalled,
            });
        Ok(ErasureState {
            scrub_unreceipted: unreceipted,
            scrub_wal_pending: inner.scrub_truncate_pending,
            degraded_erasure_recovery: pending,
        })
    }

    /// Scrub completion: request `wal_checkpoint(TRUNCATE)` and retry for the configured wait
    /// without holding the adapter mutex between attempts (appends keep going). A foreign reader
    /// that still blocks it does not keep the erasure open: the erasure completes, `scrub_wal_pending`
    /// is set, and every policy tick retries (`rotation_due`). Returns whether the truncate is
    /// still pending.
    pub(super) fn complete_scrub_truncate(&self) -> bool {
        let pending = self.truncate_until_done();
        self.clean_export_partials_after_scrub();
        pending
    }

    /// A killed export leaves a private `.partial` that may hold a payload a scrub has just erased.
    /// Every scrub of this adapter ends in [`Self::complete_scrub_truncate`], so every erasure verb
    /// (the door's forget, the offline one-shot, uninstall, a collective erase, a sweep) removes the
    /// files of dead exporters here. A failure is printed and kept for the scrub's report.
    fn clean_export_partials_after_scrub(&self) {
        let result = self.remove_stale_export_partials();
        CLEANUP.with(|cleanup| {
            let mut cleanup = cleanup.borrow_mut();
            match result {
                Ok(removed) => cleanup.removed += removed,
                Err(error) => {
                    eprintln!(
                        "maos: a scrub completed but a dead export's partial bundle could not be removed: {error}"
                    );
                    cleanup.failed.get_or_insert_with(|| error.to_string());
                }
            }
        });
    }

    fn truncate_until_done(&self) -> bool {
        let wait = *self.scrub_rt.wait.lock().unwrap_or_else(|e| e.into_inner());
        let clock = Arc::clone(
            &self
                .scrub_rt
                .clock
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
        );
        let deadline = clock.now().saturating_add(wait);
        loop {
            {
                let mut inner = self.inner.lock();
                inner.wal_truncate_owed = true;
                if inner.truncate_once() {
                    inner.wal_truncate_owed = false;
                    inner.scrub_truncate_pending = false;
                    return false;
                }
                if clock.now() >= deadline {
                    inner.scrub_truncate_pending = true;
                    return true;
                }
            }
            clock.sleep(TRUNCATE_POLL);
        }
    }

    // ── the first transaction ────────────────────────────────────────────────

    /// Steps 1 and 2 of the protocol in one transaction. Returns the pending operation.
    pub(super) fn begin_reseal(&self, plan: &SealedPlan) -> Result<Op, AuditError> {
        let signing = self.required_signing();
        let blob = encode_plan(&plan.rows)?;
        let names = Names::text(&plan.segment);
        let started_ns = wall_clock_now_ns() as i64;
        let mut inner = self.inner.lock();
        let _rank = erasure_lock::held(Rank::Inner);
        let TransparencyLogInner {
            conn,
            next_frame_id_counter,
            boot_nonce,
            last_frame_id,
            ..
        } = &mut *inner;
        let transaction = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(AuditError::SqliteWriteFatal)?;
        let mut last_request = None;
        for payload in &plan.requests {
            last_request = Some(Self::append_erasure_row(
                &transaction,
                next_frame_id_counter,
                *boot_nonce,
                FrameKind::TaskComplete,
                "distillate.redistill.requested",
                payload,
            )?);
        }
        for (row, raw) in plan.rows.iter().zip(&plan.raws) {
            record_scrub(
                &transaction,
                raw,
                &row.frame_id,
                &row.body,
                signing,
                started_ns,
            )
            .map_err(evidence_error)?;
        }
        let op_id = op::insert_op(
            &transaction,
            &op::NewOp {
                seq: plan.segment.seq as i64,
                first_id: plan.segment.first_rowid,
                last_id: plan.segment.last_rowid,
                intent_id: plan.intent.as_ref(),
                replacements: &blob,
                staged_names: &names,
                started_ns,
            },
        )
        .map_err(evidence_error)?;
        self.reached(Step::InsideFirstTransaction)?;
        transaction.commit().map_err(AuditError::SqliteWriteFatal)?;
        if let Some(id) = last_request {
            *last_frame_id = id;
        }
        inner.wal_truncate_owed = true;
        drop(inner);
        let pending = op::pending_ops(&self.inner.lock().conn)
            .map_err(evidence_error)?
            .into_iter()
            .find(|pending| pending.op_id == op_id)
            .ok_or_else(|| AuditError::Io(io_error("the tlog_op row vanished after its commit")))?;
        self.reached(Step::AfterFirstTransaction)?;
        Ok(pending)
    }

    // ── recovery ─────────────────────────────────────────────────────────────

    /// Boot recovery (E36-REQ-154, -195, -199): take the erasure flock exclusively before any
    /// `tlog_op` row is read, then complete or redo every pending sealed scrub by phase. An
    /// operation that cannot finish stays pending and is reported; the windows that overlap it wait.
    pub fn recover_interrupted_scrubs(&self) -> Result<RecoveryReport, AuditError> {
        let _erasure = self.erasure_flock()?;
        let _gate = self.gate();
        self.recover_pending_locked()
    }

    /// The same, for a caller that holds the flock and the gate already.
    pub(super) fn recover_pending_locked(&self) -> Result<RecoveryReport, AuditError> {
        let pending = {
            let inner = self.inner.lock();
            op::pending_ops(&inner.conn).map_err(evidence_error)?
        };
        let mut report = RecoveryReport::default();
        for op in pending {
            let op_id = op.op_id;
            let intent = op.intent_id;
            match self.advance_reseal(op) {
                Ok(Advanced { rows, steps }) => {
                    report.completed.push(op_id);
                    report.steps.push((op_id, steps));
                    report.rows.extend(rows.into_iter().map(|row| {
                        (
                            intent,
                            row.kind,
                            format!("{:032x}", u128::from_be_bytes(row.frame_id)),
                        )
                    }));
                }
                Err(error) => {
                    let reason = error.to_string();
                    *self
                        .scrub_rt
                        .stalled
                        .lock()
                        .unwrap_or_else(|e| e.into_inner()) = Some(reason.clone());
                    report.stalled.push((op_id, reason));
                }
            }
        }
        if report.stalled.is_empty() {
            *self
                .scrub_rt
                .stalled
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = None;
        }
        Ok(report)
    }

    /// Run `op` from its phase to the final transaction. The caller holds the erasure flock and the
    /// gate. Each step records its phase before the next begins, so a kill anywhere resumes here.
    pub(super) fn advance_reseal(&self, mut op: Op) -> Result<Advanced, AuditError> {
        let mut steps: Vec<&'static str> = Vec::new();
        if op.kind != op::KIND_RESEAL {
            return Err(AuditError::Serialization(format!(
                "tlog_op {} has the unknown kind `{}`",
                op.op_id, op.kind
            )));
        }
        let rows = decode_plan(&op.replacements)?;
        self.check_replacements_against_receipts(&rows)?;
        let dir = self.segments_dir.clone().ok_or_else(|| {
            AuditError::Io(io_error("this Transparency Log has no segment directory"))
        })?;
        let segment = {
            let inner = self.inner.lock();
            read_registry(&inner.conn)?
        }
        .into_iter()
        .find(|segment| i64::try_from(segment.seq).is_ok_and(|seq| seq == op.seq))
        .ok_or_else(|| {
            AuditError::Io(io_error(format!(
                "segment {} is not in the registry",
                op.seq
            )))
        })?;
        let names = Names::parse(&dir, &op.staged_names)?;
        let current = dir.join(segment.file_name());
        let manifest = dir.join(segment.manifest_name());
        // What this very run wrote and fsynced it also hashed as it wrote it: on the straight
        // path the same bytes are not read back to be hashed again. After a restart nothing is
        // assumed, and every artifact is checked by digest.
        let (mut fresh_file, mut fresh_manifest, mut renamed_here) = (false, false, false);
        loop {
            match op.phase {
                Phase::Shredded => {
                    steps.push("stage_file");
                    let digest = self.stage_file(&segment, &rows, &names, &current)?;
                    (fresh_file, fresh_manifest) = (true, false);
                    self.reached(Step::AfterFileStaged)?;
                    self.record_phase(&mut op, Phase::Staged, Some(digest), None)?;
                    self.reached(Step::AfterStagedPhase)?;
                }
                Phase::Staged => {
                    let Some(file) = op.new_file_sha256 else {
                        return Err(AuditError::Serialization(
                            "a staged operation has no file digest".into(),
                        ));
                    };
                    if !fresh_file && !digest_is(&names.staged, &file) {
                        // The old file is still the live one in this phase: build again from it.
                        steps.push("restage_after_damage");
                        self.record_phase(&mut op, Phase::Shredded, None, None)?;
                        continue;
                    }
                    steps.push("stage_manifest");
                    let digest =
                        self.stage_manifest(&segment, &rows, &names, &names.staged, &manifest)?;
                    fresh_manifest = true;
                    self.reached(Step::AfterManifestWritten)?;
                    self.record_phase(&mut op, Phase::ManifestStaged, None, Some(digest))?;
                    self.reached(Step::AfterManifestStagedPhase)?;
                }
                Phase::ManifestStaged => {
                    let (Some(file), Some(sealed_manifest)) =
                        (op.new_file_sha256, op.new_manifest_sha256)
                    else {
                        return Err(AuditError::Serialization(
                            "a manifest_staged operation lacks a digest".into(),
                        ));
                    };
                    let straight = fresh_file && fresh_manifest;
                    let file_renamed = !straight && digest_is(&current, &file);
                    let file_staged = straight || digest_is(&names.staged, &file);
                    let manifest_renamed = !straight && digest_is(&manifest, &sealed_manifest);
                    let manifest_staged =
                        straight || digest_is(&names.staged_manifest, &sealed_manifest);
                    if !(file_renamed || file_staged) {
                        // The staged file is gone or damaged and the old one is still the live
                        // file: stage everything again from it.
                        steps.push("restage_after_damage");
                        self.record_phase(&mut op, Phase::Shredded, None, None)?;
                        continue;
                    }
                    if !(manifest_renamed || manifest_staged) {
                        if file_renamed {
                            // The new file is already live: sign its manifest from it.
                            steps.push("resign_manifest");
                            let digest =
                                self.stage_manifest(&segment, &rows, &names, &current, &manifest)?;
                            if digest != sealed_manifest {
                                // Signing again gave other bytes: take them, they match the file.
                                self.record_phase(
                                    &mut op,
                                    Phase::ManifestStaged,
                                    None,
                                    Some(digest),
                                )?;
                            }
                            continue;
                        }
                        steps.push("resign_manifest");
                        self.record_phase(&mut op, Phase::Staged, None, None)?;
                        continue;
                    }
                    steps.push("renames");
                    if file_staged {
                        std::fs::rename(&names.staged, &current).map_err(AuditError::Io)?;
                    }
                    self.reached(Step::BetweenRenames)?;
                    if manifest_staged && !manifest_renamed {
                        std::fs::rename(&names.staged_manifest, &manifest)
                            .map_err(AuditError::Io)?;
                    }
                    sync_dir(&dir).map_err(AuditError::Io)?;
                    renamed_here = true;
                    self.reached(Step::AfterRenames)?;
                    self.record_phase(&mut op, Phase::Renamed, None, None)?;
                    self.reached(Step::AfterRenamedPhase)?;
                }
                Phase::Renamed => {
                    let (Some(file), Some(sealed_manifest)) =
                        (op.new_file_sha256, op.new_manifest_sha256)
                    else {
                        return Err(AuditError::Serialization(
                            "a renamed operation lacks a digest".into(),
                        ));
                    };
                    let straight = fresh_file && fresh_manifest && renamed_here;
                    if !straight
                        && (!digest_is(&current, &file) || !digest_is(&manifest, &sealed_manifest))
                    {
                        return Err(AuditError::Io(io_error(format!(
                            "segment {} is not the file and manifest this operation recorded",
                            segment.seq
                        ))));
                    }
                    // Journaled before the final transaction, so a kill after it cannot lose the
                    // record; a kill before it journals again at recovery (at least once).
                    self.journal(
                        SEGMENT_RESEALED_INTENT,
                        serde_json::json!({
                            "seq": segment.seq,
                            "superseded_manifest_sha256": group_hex(&segment.manifest_sha256),
                            "manifest_sha256": group_hex(&hex_of(&sealed_manifest)),
                            "scrubbed_frames": rows.len(),
                        }),
                    );
                    self.reached(Step::BeforeFinalTransaction)?;
                    steps.push("final_transaction");
                    self.finish_reseal(&op, &rows, &sealed_manifest)?;
                    for leftover in [&names.work, &names.staged, &names.staged_manifest] {
                        let _ = remove_database(leftover);
                    }
                    return Ok(Advanced { rows, steps });
                }
            }
        }
    }

    fn record_phase(
        &self,
        op: &mut Op,
        phase: Phase,
        file: Option<[u8; 32]>,
        manifest: Option<[u8; 32]>,
    ) -> Result<(), AuditError> {
        {
            let inner = self.inner.lock();
            op::set_phase(
                &inner.conn,
                op.op_id,
                phase,
                file.as_ref(),
                manifest.as_ref(),
            )
            .map_err(evidence_error)?;
        }
        op.phase = phase;
        if let Some(file) = file {
            op.new_file_sha256 = Some(file);
        }
        if let Some(manifest) = manifest {
            op.new_manifest_sha256 = Some(manifest);
        }
        Ok(())
    }

    /// E36-REQ-199: every stored replacement is the one its receipt names. Without a receipt (a
    /// dormant store) the digest stored beside the body, checked by [`decode_plan`], is all there is.
    fn check_replacements_against_receipts(&self, rows: &[PlannedRow]) -> Result<(), AuditError> {
        let inner = self.inner.lock();
        if !store_active(&inner.conn).map_err(evidence_error)? {
            return Ok(());
        }
        for row in rows {
            let receipt = maos_tlog::scrub::latest_scrub_receipt(&inner.conn, row.insertion_id)
                .map_err(evidence_error)?;
            let named =
                receipt.and_then(|(_, line)| maos_tlog::receipt::replacement_of_line(&line));
            if named != Some(replacement_digest(&row.body)) {
                return Err(AuditError::Serialization(format!(
                    "the stored replacement of frame {} is not the one its receipt names",
                    format_frame_id_hex(&row.frame_id)
                )));
            }
        }
        Ok(())
    }

    // ── staging ──────────────────────────────────────────────────────────────

    /// The segment file against the digest its own manifest signs, when the manifest names one.
    fn verify_segment_file(&self, segment: &SegmentRef, current: &Path) -> Result<(), AuditError> {
        let Some(dir) = current.parent() else {
            return Ok(());
        };
        let manifest = std::fs::read(dir.join(segment.manifest_name())).map_err(AuditError::Io)?;
        let named = serde_json::from_slice::<serde_json::Value>(&manifest)
            .ok()
            .and_then(|value| value.get("file_sha256")?.as_str().map(str::to_owned));
        if let Some(named) = named {
            if named != hex_of(&sha256_file(current).map_err(AuditError::Io)?) {
                return Err(AuditError::Io(io_error(format!(
                    "segment {} does not match the digest its manifest signs",
                    segment.seq
                ))));
            }
        }
        Ok(())
    }

    /// Steps of E36 C-10 item 3: copy, `UPDATE` with `secure_delete` on, `VACUUM INTO` a new
    /// file, fsync, check the mapping and the row count, remove the intermediates.
    fn stage_file(
        &self,
        segment: &SegmentRef,
        rows: &[PlannedRow],
        names: &Names,
        current: &Path,
    ) -> Result<[u8; 32], AuditError> {
        self.verify_segment_file(segment, current)?;
        remove_database(&names.staged).map_err(AuditError::Io)?;
        remove_database(&names.work).map_err(AuditError::Io)?;
        std::fs::copy(current, &names.work).map_err(AuditError::Io)?;
        self.reached(Step::AfterWorkCopy)?;
        {
            let work = open_log_connection(&names.work, LogRole::Segment)
                .map_err(AuditError::SqliteWriteFatal)?;
            let transaction = work
                .unchecked_transaction()
                .map_err(AuditError::SqliteWriteFatal)?;
            for row in rows {
                let sql = if is_dimensional(row.kind) {
                    DIMENSIONAL_UPDATE_SQL
                } else {
                    FULL_BODY_UPDATE_SQL
                };
                let changed = transaction
                    .execute(
                        sql,
                        rusqlite::params![row.body, row.frame_id.as_slice(), row.kind],
                    )
                    .map_err(AuditError::SqliteWriteFatal)?;
                if changed != 1 {
                    return Err(AuditError::Io(io_error(format!(
                        "a scrub target is missing from segment {}",
                        segment.seq
                    ))));
                }
            }
            transaction.commit().map_err(AuditError::SqliteWriteFatal)?;
            work.execute("VACUUM INTO ?1", [names.staged.to_string_lossy().as_ref()])
                .map_err(AuditError::SqliteWriteFatal)?;
        }
        std::fs::File::open(&names.staged)
            .and_then(|file| file.sync_all())
            .map_err(AuditError::Io)?;
        if let Some(dir) = names.staged.parent() {
            sync_dir(dir).map_err(AuditError::Io)?;
        }
        check_staged_file(segment, rows, current, &names.staged)?;
        remove_database(&names.work).map_err(AuditError::Io)?;
        sha256_file(&names.staged).map_err(AuditError::Io)
    }

    /// Sign the manifest of the new file at `file` and write it under its staged name. Returns the
    /// digest of the manifest bytes.
    fn stage_manifest(
        &self,
        segment: &SegmentRef,
        rows: &[PlannedRow],
        names: &Names,
        file: &Path,
        old_manifest: &Path,
    ) -> Result<[u8; 32], AuditError> {
        let sealer = self.sealer.get().ok_or_else(|| {
            AuditError::Io(io_error(
                RotationError::Unsealed("no audit signing key was loaded".into()).to_string(),
            ))
        })?;
        let sealed = sealer
            .seal(&SegmentSealRequest {
                seq: segment.seq,
                segment_path: file.to_path_buf(),
                file_name: segment.file_name(),
                after_rowid: segment.after_rowid,
                first_rowid: segment.first_rowid,
                last_rowid: segment.last_rowid,
                row_count: segment.row_count,
                min_timestamp_ns: segment.min_timestamp_ns,
                max_timestamp_ns: segment.max_timestamp_ns,
                prev_manifest_sha256: segment.prev_manifest_sha256.clone(),
                replaces_manifest: Some(old_manifest.to_path_buf()),
                scrubbed_frame_ids: rows
                    .iter()
                    .map(|row| format!("{:032x}", u128::from_be_bytes(row.frame_id)))
                    .collect(),
            })
            .map_err(|error| AuditError::Io(io_error(RotationError::Sealer(error).to_string())))?;
        remove_if_present(&names.staged_manifest).map_err(AuditError::Io)?;
        write_synced(&names.staged_manifest, &sealed.manifest).map_err(AuditError::Io)?;
        Ok(replacement_digest(&sealed.manifest))
    }

    // ── the final transaction ────────────────────────────────────────────────

    /// Step 6: the registry update, `registry_generation`, the markers and the deletion of the
    /// row, in one transaction. A kill before it leaves the row and no marker; after it, the
    /// markers and no row.
    fn finish_reseal(
        &self,
        op: &Op,
        rows: &[PlannedRow],
        manifest_sha256: &[u8; 32],
    ) -> Result<(), AuditError> {
        let mut inner = self.inner.lock();
        let _rank = erasure_lock::held(Rank::Inner);
        let TransparencyLogInner {
            conn,
            next_frame_id_counter,
            boot_nonce,
            last_frame_id,
            ..
        } = &mut *inner;
        let transaction = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(AuditError::SqliteWriteFatal)?;
        transaction
            .execute(
                "UPDATE transparency_log_segments SET manifest_sha256 = ?1 WHERE seq = ?2",
                rusqlite::params![hex_of(manifest_sha256), op.seq],
            )
            .map_err(AuditError::SqliteWriteFatal)?;
        if store_active(&transaction).map_err(evidence_error)? {
            maos_tlog::bump_registry_generation(&transaction).map_err(evidence_error)?;
            // The end of a sealed replacement moves the epoch as its start did.
            maos_tlog::bump_mutation_epoch(&transaction).map_err(evidence_error)?;
        }
        let mut last = None;
        for row in rows {
            last = Some(Self::append_erasure_row(
                &transaction,
                next_frame_id_counter,
                *boot_nonce,
                FrameKind::TaskComplete,
                if row.kind == FrameKind::Distillate as i64 {
                    "distillate.redacted"
                } else {
                    "frame.redacted"
                },
                &row.marker,
            )?);
        }
        if !op::delete_op(&transaction, op.op_id).map_err(evidence_error)? {
            return Err(AuditError::Io(io_error("the tlog_op row was already gone")));
        }
        transaction.commit().map_err(AuditError::SqliteWriteFatal)?;
        if let Some(id) = last {
            *last_frame_id = id;
        }
        inner.wal_truncate_owed = true;
        Ok(())
    }
}

fn digest_is(path: &Path, expected: &[u8; 32]) -> bool {
    sha256_file(path).is_ok_and(|actual| &actual == expected)
}

/// The staged file is the old file with exactly the targets replaced. Two cursors walk the old and
/// the staged log in rowid order and the four side tables in key order, one row at a time (no
/// vector of the segment is held): every untouched row and side row is equal in every column; a
/// target keeps its rowid, frame id, time, pid, nonce, kind and origin and holds exactly its
/// replacement body (and the scrub constants on a full-body one).
fn check_staged_file(
    segment: &SegmentRef,
    rows: &[PlannedRow],
    current: &Path,
    staged: &Path,
) -> Result<(), AuditError> {
    use rusqlite::types::Value as Sql;
    let bad = |what: String| {
        AuditError::Io(io_error(format!(
            "the staged file of segment {} {what}",
            segment.seq
        )))
    };
    let old = open_log_connection(current, LogRole::ReadOnly).map_err(AuditError::SqliteRead)?;
    let new = open_log_connection(staged, LogRole::ReadOnly).map_err(AuditError::SqliteRead)?;
    let targets: std::collections::HashMap<&[u8], &PlannedRow> = rows
        .iter()
        .map(|row| (row.frame_id.as_slice(), row))
        .collect();
    // Columns: 0 rowid, 1 frame_id, 2 timestamp_ns, 3 spirit_pid, 4 boot_nonce, 5 kind, 6 origin,
    // then the five committed columns and the body.
    const COLUMNS: &str = "rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, kind, origin, \
        from_spirit_id, to_spirit_id, capability_token, intent, correlation_id, payload_redacted";
    let sql = format!("SELECT {COLUMNS} FROM transparency_log ORDER BY rowid");
    let mut old_statement = old.prepare(&sql).map_err(AuditError::SqliteRead)?;
    let mut new_statement = new.prepare(&sql).map_err(AuditError::SqliteRead)?;
    let mut old_rows = old_statement.query([]).map_err(AuditError::SqliteRead)?;
    let mut new_rows = new_statement.query([]).map_err(AuditError::SqliteRead)?;
    let (mut count, mut replaced) = (0u64, 0usize);
    loop {
        let pair = (
            old_rows.next().map_err(AuditError::SqliteRead)?,
            new_rows.next().map_err(AuditError::SqliteRead)?,
        );
        let (a, b) = match pair {
            (None, None) => break,
            (Some(a), Some(b)) => (a, b),
            _ => return Err(bad("has another number of rows than the segment".into())),
        };
        count += 1;
        let get = |row: &rusqlite::Row<'_>, i: usize| {
            row.get::<_, Sql>(i).map_err(AuditError::SqliteRead)
        };
        let frame: Vec<u8> = a.get(1).map_err(AuditError::SqliteRead)?;
        let unchanged = if let Some(target) = targets.get(frame.as_slice()) {
            replaced += 1;
            // The seven clear fields stay.
            for i in 0..=6 {
                if get(a, i)? != get(b, i)? {
                    return Err(bad(format!(
                        "changed a clear field of frame {}",
                        format_frame_id_hex(&target.frame_id)
                    )));
                }
            }
            let body: Vec<u8> = b.get(12).map_err(AuditError::SqliteRead)?;
            let intent: String = b.get(10).map_err(AuditError::SqliteRead)?;
            let kept_load =
                target.kind == 7 && intent == "lifecycle.load" && get(a, 9)? == Sql::Null;
            let constants = is_dimensional(target.kind)
                || (get(b, 7)? == Sql::Text(String::new())
                    && get(b, 8)? == Sql::Text(String::new())
                    && get(b, 9)? == Sql::Null
                    && get(b, 11)? == Sql::Null
                    && (intent == "frame.scrubbed" || kept_load));
            if body != target.body || !constants {
                return Err(bad(format!(
                    "does not hold the replacement of frame {}",
                    format_frame_id_hex(&target.frame_id)
                )));
            }
            if is_dimensional(target.kind) {
                (7..=11).all(|i| get(a, i).ok() == get(b, i).ok())
            } else {
                true
            }
        } else {
            (0..=12).all(|i| get(a, i).ok() == get(b, i).ok())
        };
        if !unchanged {
            return Err(bad(format!(
                "differs from the segment in a row that was not scrubbed (rowid {})",
                a.get::<_, i64>(0).map_err(AuditError::SqliteRead)?
            )));
        }
    }
    if replaced != rows.len() || Some(count) != Some(segment.row_count) {
        return Err(bad(
            "does not hold every target or the segment's row count".into()
        ));
    }
    drop((old_rows, new_rows));
    drop((old_statement, new_statement));
    for (table, columns, _) in rotation::SIDE_TABLES {
        let sql = format!("SELECT {columns} FROM {table} ORDER BY {columns}");
        let mut a_statement = old.prepare(&sql).map_err(AuditError::SqliteRead)?;
        let mut b_statement = new.prepare(&sql).map_err(AuditError::SqliteRead)?;
        let width = a_statement.column_count();
        let mut a_rows = a_statement.query([]).map_err(AuditError::SqliteRead)?;
        let mut b_rows = b_statement.query([]).map_err(AuditError::SqliteRead)?;
        loop {
            match (
                a_rows.next().map_err(AuditError::SqliteRead)?,
                b_rows.next().map_err(AuditError::SqliteRead)?,
            ) {
                (None, None) => break,
                (Some(a), Some(b)) => {
                    for i in 0..width {
                        let (x, y) = (a.get::<_, Sql>(i), b.get::<_, Sql>(i));
                        if x.is_err() || x.ok() != y.ok() {
                            return Err(bad(format!("differs in the side table {table}")));
                        }
                    }
                }
                _ => return Err(bad(format!("has another number of rows in {table}"))),
            }
        }
    }
    Ok(())
}

impl TransparencyLogInner {
    /// One `wal_checkpoint(TRUNCATE)` that does not wait for a reader. `true` when it finished.
    pub(super) fn truncate_once(&mut self) -> bool {
        let Ok(wait_ms) = self
            .conn
            .query_row("PRAGMA busy_timeout", [], |row| row.get::<_, i64>(0))
        else {
            return false;
        };
        if self.conn.busy_timeout(Duration::ZERO).is_err() {
            return false;
        }
        let checkpoint = self
            .conn
            .query_row("PRAGMA main.wal_checkpoint(TRUNCATE)", [], |row| {
                row.get::<_, i64>(0)
            });
        let _ = self
            .conn
            .busy_timeout(Duration::from_millis(u64::try_from(wait_ms).unwrap_or(0)));
        matches!(checkpoint, Ok(0))
    }
}

/// What a live scrub found when it read the row it is about to rewrite.
pub(super) struct StoredTarget {
    pub intent: String,
    /// The row as the tree commits to it; read only when the store is active.
    pub raw: Option<RawRow>,
}

impl TransparencyLogAdapter {
    /// The row a scrub will rewrite, read in the scrub's own transaction BEFORE the rewrite so the
    /// commitment is computed from the values the leaf covers.
    pub(super) fn read_scrub_target(
        conn: &Connection,
        frame_id: &[u8; 16],
        kind: i64,
        active: bool,
    ) -> Result<Option<StoredTarget>, AuditError> {
        let intent: Option<String> = conn
            .query_row(
                "SELECT intent FROM transparency_log WHERE frame_id=?1 AND kind=?2",
                rusqlite::params![frame_id.as_slice(), kind],
                |row| row.get(0),
            )
            .optional()
            .map_err(AuditError::SqliteRead)?;
        let Some(intent) = intent else {
            return Ok(None);
        };
        let raw = if active {
            Some(Self::read_raw_row(conn, frame_id)?)
        } else {
            None
        };
        Ok(Some(StoredTarget { intent, raw }))
    }

    /// A row of the live file or of a segment, encoded as the cycle encodes it.
    pub(super) fn read_raw_row(
        conn: &Connection,
        frame_id: &[u8; 16],
    ) -> Result<RawRow, AuditError> {
        use maos_tlog::{ClearColumns, CommittedColumns, Value};
        let mut statement = conn
            .prepare_cached(
                "SELECT rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, kind, origin,
                        from_spirit_id, to_spirit_id, capability_token, intent, correlation_id,
                        payload_redacted FROM transparency_log WHERE frame_id = ?1",
            )
            .map_err(AuditError::SqliteRead)?;
        let mut rows = statement
            .query([frame_id.as_slice()])
            .map_err(AuditError::SqliteRead)?;
        let row = rows
            .next()
            .map_err(AuditError::SqliteRead)?
            .ok_or_else(|| AuditError::Io(io_error("a scrub target is missing from its file")))?;
        let value = |i: usize| {
            row.get_ref(i)
                .map(Value::from)
                .map_err(AuditError::SqliteRead)
        };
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
        RawRow::encode(
            row.get(0).map_err(AuditError::SqliteRead)?,
            &clear,
            &committed,
        )
        .map_err(|error| {
            AuditError::Io(io_error(format!(
                "a scrub target cannot be leafed: {error}"
            )))
        })
    }

    /// The marker row of one scrub, as `(intent, payload)`: the live and the sealed path write the
    /// same shapes. A kind 11 scrub for one principal names the forget intent, never the principal
    /// (OD-14 A); without an intent it writes the generic shape.
    pub(super) fn scrub_marker(
        kind: i64,
        frame_id: &[u8; 16],
        principals: &[String],
        spirit: Option<&str>,
        intent: Option<&[u8; 16]>,
    ) -> Result<(&'static str, Vec<u8>), AuditError> {
        let id = format_frame_id_hex(frame_id);
        let marker = match (kind, spirit, intent) {
            (11, Some(spirit), _) => {
                serde_json::json!({"spirit_id":spirit,"redacted_distillate_frame_id":id})
            }
            (11, None, Some(intent)) if principals.len() == 1 => {
                serde_json::json!({"forget_intent_id":format_frame_id_hex(intent),"redacted_distillate_frame_id":id})
            }
            _ => serde_json::json!({"redacted_frame_id":id,"original_kind":kind}),
        };
        let payload = serde_json::to_vec(&marker)
            .map_err(|error| AuditError::Serialization(error.to_string()))?;
        Ok((
            if kind == 11 {
                "distillate.redacted"
            } else {
                "frame.redacted"
            },
            payload,
        ))
    }

    /// The open `principal.forget.intent` of the one principal a forget names, if there is one.
    pub(super) fn forget_intent_of(
        &self,
        subjects: &[String],
    ) -> Result<Option<[u8; 16]>, AuditError> {
        match subjects {
            [principal] => Ok(self
                .outstanding_forget_intents(Some(principal))?
                .into_iter()
                .next()
                .map(|(id, _, _)| id)),
            _ => Ok(None),
        }
    }

    /// Whether `evidence` left the row without a receipt.
    pub(super) fn is_unreceipted(evidence: &ScrubEvidence) -> bool {
        matches!(evidence, ScrubEvidence::Unreceipted { .. })
    }
}

#[cfg(test)]
pub(super) fn check_staged_file_for_test(
    segment: &SegmentRef,
    rows: &[PlannedRow],
    current: &Path,
    staged: &Path,
) -> Result<(), AuditError> {
    check_staged_file(segment, rows, current, staged)
}
