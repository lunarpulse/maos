//! Story 36.2-D — the Host side of the checkpoint cycle: activation of the evidence store and the
//! cycle task, in `maos serve` only (`story_rulings_v1_6_0.r14_serve_only`).
//!
//! The one-shot `maos run` appends through the same opener (so the writer-interlock function is
//! registered) and never activates: it cannot finish a backfill that takes hours.
//!
//! The task runs [`TransparencyLogAdapter::run_checkpoint_loop`] on a thread of its own: it
//! activates the store once boot recovery has finished every sealed scrub, backfills at the
//! committed pace, then signs a head at the configured interval. Appends never wait for it.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use maos_control::OperatorOutcome;
use maos_iac::adapter::transparency_log::{
    parse_checkpoint_interval, CheckpointInterval, EvidenceError, EvidenceMode, EvidenceStart,
    ExportError, TransparencyLogAdapter, DEFAULT_CHECKPOINT_INTERVAL, ENV_CHECKPOINT_INTERVAL_SECS,
};

/// The interval the environment (and so the Host file's `audit_checkpoint_interval_secs`) sets.
///
/// # Errors
/// A value outside 10 to 86,400 seconds that is not `none`.
pub fn interval_from_env() -> Result<CheckpointInterval, String> {
    match std::env::var(ENV_CHECKPOINT_INTERVAL_SECS) {
        Ok(value) if !value.is_empty() => parse_checkpoint_interval(&value)
            .map_err(|why| format!("{ENV_CHECKPOINT_INTERVAL_SECS}: {why}")),
        _ => Ok(CheckpointInterval::Every(DEFAULT_CHECKPOINT_INTERVAL)),
    }
}

/// How long the door verb waits for the evidence store to start and a backfill to end before it
/// refuses (`checkpoint_backfill_incomplete`, naming the progress). It stays below the route's
/// own budget, so the refusal reaches the operator instead of a `handler_still_running`.
const EXPORT_DOOR_WAIT: Duration = Duration::from_secs(10);

/// The `audit export-evidence` door verb: export a bundle through the adapter this Host serves,
/// whose cycle task owns the cycle lock. The refusals the contract names are `Conflict` (the
/// operator can act on them); a store that cannot be read, a store that does not reproduce its
/// head and a write that failed are `Failed`.
pub fn export_now(
    tl: &TransparencyLogAdapter,
    out: &str,
    audit_bundle: Option<&str>,
    since: Option<&str>,
) -> OperatorOutcome {
    let Some(dir) = tl.segments_dir().and_then(Path::parent) else {
        return OperatorOutcome::Conflict {
            code: EvidenceError::NotActive.code().into(),
            detail: "this Transparency Log is not a file with an audit directory".into(),
        };
    };
    match maos_cli::evidence::export_evidence_on(
        tl,
        dir,
        Path::new(out),
        audit_bundle.map(Path::new),
        since.map(Path::new),
        EXPORT_DOOR_WAIT,
    ) {
        Ok(outcome) => OperatorOutcome::Completed(maos_cli::evidence::export_report(&outcome)),
        Err(error) => {
            let (code, detail) = (error.code().to_owned(), error.to_string());
            match error {
                ExportError::StoreUnreadable(_)
                | ExportError::StoreDiverged(_)
                | ExportError::Io(_) => OperatorOutcome::Failed { code, detail },
                _ => OperatorOutcome::Conflict { code, detail },
            }
        }
    }
}

/// The `audit inclusion-proof` door verb (story 37.8): the `.tlog-proof` of one row and what it was built on.
pub fn prove_row(
    tl: &TransparencyLogAdapter,
    frame_id: Option<&str>,
    insertion_id: Option<i64>,
) -> OperatorOutcome {
    match maos_cli::evidence::inclusion_proof_on(tl, frame_id, insertion_id) {
        Ok(body) => OperatorOutcome::Completed(body),
        Err(error) => {
            let (code, detail) = (error.code().to_owned(), error.to_string());
            match error {
                ExportError::StoreUnreadable(_) | ExportError::StoreDiverged(_) => {
                    OperatorOutcome::Failed { code, detail }
                }
                _ => OperatorOutcome::Conflict { code, detail },
            }
        }
    }
}

/// Activate the evidence store of a Host whose log has no row yet, BEFORE this boot appends its
/// first one (story 36.3, `E36-REQ-24`). The verifier exits 0 only when `leaf_count_at_backfill` is
/// 0, so a fresh Host must activate over an empty log; the cycle task activates later and would find
/// the boot's own rows (the crypto-provider journal row, for one) and backfill them. A log that
/// holds a row, a segment or a pending operation, a Host that does not serve, an interval of `none`
/// and any activation step that cannot be taken yet are left to the cycle task, which activates as
/// it always did (and the bundle then says, truthfully, that history was backfilled).
pub fn activate_before_first_row(tl: &Arc<TransparencyLogAdapter>, serve: bool) {
    if !serve {
        return;
    }
    let Some(dir) = tl
        .segments_dir()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
    else {
        return;
    };
    if !matches!(interval_from_env(), Ok(CheckpointInterval::Every(_))) {
        return;
    }
    let Ok(policy) = maos_audit::signature::SignaturePolicy::from_env() else {
        return;
    };
    if policy.check_signers().is_err() {
        return;
    }
    let Ok(signer) = maos_cli::evidence::host_evidence_signer(&dir) else {
        return;
    };
    activate_empty_log_with(tl, Arc::new(signer));
}

/// The activation step of [`activate_before_first_row`], with the signer given. Does nothing when the
/// log already holds a row or a segment. The store itself refuses an activation while a scrub is
/// pending or a recovery is open (`check_activation_allowed`); that refusal, like any other failure,
/// is printed and left to the cycle task: it never stops the Host. Returns whether the store runs.
pub fn activate_empty_log_with(
    tl: &Arc<TransparencyLogAdapter>,
    signer: Arc<maos_audit::host_signer::HostEvidenceSigner>,
) -> bool {
    let empty = tl.max_insertion_id().is_ok_and(|id| id == 0)
        && tl
            .segment_registry()
            .is_ok_and(|registry| registry.is_empty());
    if !empty {
        return false;
    }
    let recorder = Arc::clone(&signer);
    match tl.start_evidence(EvidenceMode::Activate, signer, &move || {
        recorder.record_keys()
    }) {
        Ok(EvidenceStart::Running { .. }) => true,
        Ok(other) => {
            eprintln!("maos: audit checkpoint: activation is left to the cycle: {other:?}");
            false
        }
        Err(error) => {
            eprintln!("maos: audit checkpoint: activation is left to the cycle: {error}");
            false
        }
    }
}

/// A one-shot that scrubs (`maos forget`, `maos uninstall`) runs with no cycle task, but on an
/// active evidence store its scrubs must still be receipted: the evidence signer is installed from
/// the operator key, as the Host installs it. With no key the scrub proceeds unreceipted and is
/// reported so (OD-13 A); nothing is installed and nothing is refused here.
pub fn install_oneshot_signer(tl: &TransparencyLogAdapter) {
    let Some(dir) = tl
        .segments_dir()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
    else {
        return;
    };
    if let Ok(signer) = maos_cli::evidence::host_evidence_signer(&dir) {
        let _ = tl.install_evidence_signer(Arc::new(signer) as _);
    }
}

/// The running cycle task. Dropping it asks the task to stop within one window.
pub struct EvidenceTask {
    shutdown: Arc<AtomicBool>,
    log: Arc<TransparencyLogAdapter>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl EvidenceTask {
    /// Stop the task and wait for it (a test).
    pub fn stop(mut self) {
        self.signal();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    fn signal(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.log.request_checkpoint_stop();
    }
}

impl Drop for EvidenceTask {
    fn drop(&mut self) {
        self.signal();
    }
}

/// Install the evidence signer on `tl` and start the cycle task, for `maos serve` (`serve` is
/// false for `maos run`, which does neither). `None` when the cycle is off (`none`) or the log is
/// not a file. The signer is installed whenever the Host serves, so a scrub of an active store is
/// receipted and a sealed scrub is not refused.
pub fn spawn_evidence_cycle(tl: Arc<TransparencyLogAdapter>, serve: bool) -> Option<EvidenceTask> {
    if !serve {
        return None;
    }
    let task = resolve_and_spawn(&tl);
    if task.is_none() {
        guard_existing_store(&tl);
    }
    task
}

/// A Host that serves holds `tlog.cycle.lock` whenever the evidence store exists, also when the
/// cycle is off or could not start (a bad interval, a policy the Host cannot meet, no key): an
/// offline `resume` or `new-origin` must find the lock held, or it would rewrite the store under a
/// running Host.
fn guard_existing_store(tl: &TransparencyLogAdapter) {
    if let Err(error) = tl.hold_lock_for_existing_store() {
        eprintln!("maos: the evidence store cannot be guarded: {error}");
    }
}

fn resolve_and_spawn(tl: &Arc<TransparencyLogAdapter>) -> Option<EvidenceTask> {
    let tl = Arc::clone(tl);
    let dir = tl
        .segments_dir()
        .and_then(Path::parent)
        .map(Path::to_path_buf)?;
    // A killed export leaves its `.partial`: every start removes the artifacts of dead exporters.
    // A failure leaves them for the next export, which removes them first.
    let _ = tl.remove_stale_export_partials();
    let interval = match interval_from_env() {
        Ok(interval) => interval,
        Err(why) => {
            eprintln!("maos: {why}; no checkpoint cycle runs");
            return None;
        }
    };
    let policy = match maos_audit::signature::SignaturePolicy::from_env() {
        Ok(policy) => policy,
        Err(why) => {
            eprintln!("maos: {why}; the evidence store is not activated");
            return None;
        }
    };
    let signer = match maos_cli::evidence::host_evidence_signer(&dir) {
        Ok(signer) => Arc::new(signer),
        Err(why) => {
            eprintln!("maos: the evidence signer is unavailable: {why}; no checkpoint cycle runs");
            return None;
        }
    };
    start_task(&tl, &policy, interval, signer)
}

/// [`spawn_evidence_cycle`] with its inputs resolved. Activation checks the signature policy
/// first and refuses one the Host can never meet (more required signatures than keys it signs
/// with): no signer file, no table, no trigger, no head (E36-REQ-133).
pub fn spawn_with(
    tl: Arc<TransparencyLogAdapter>,
    policy: &maos_audit::signature::SignaturePolicy,
    interval: CheckpointInterval,
    signer: Arc<maos_audit::host_signer::HostEvidenceSigner>,
) -> Option<EvidenceTask> {
    let task = start_task(&tl, policy, interval, signer);
    if task.is_none() {
        guard_existing_store(&tl);
    }
    task
}

fn start_task(
    tl: &Arc<TransparencyLogAdapter>,
    policy: &maos_audit::signature::SignaturePolicy,
    interval: CheckpointInterval,
    signer: Arc<maos_audit::host_signer::HostEvidenceSigner>,
) -> Option<EvidenceTask> {
    let tl = Arc::clone(tl);
    if let Err(why) = policy.check_signers() {
        eprintln!("maos: {why}; the evidence store is not activated");
        return None;
    }
    let _ = tl.install_evidence_signer(Arc::clone(&signer) as _);
    if interval == CheckpointInterval::Off {
        return None;
    }
    let shutdown = Arc::new(AtomicBool::new(false));
    let thread = {
        let (tl, shutdown, signer) = (Arc::clone(&tl), Arc::clone(&shutdown), signer);
        std::thread::Builder::new()
            .name("evidence-cycle".into())
            .spawn(move || {
                let recorder = Arc::clone(&signer);
                tl.run_checkpoint_loop(
                    interval,
                    signer,
                    &move || recorder.record_keys(),
                    &shutdown,
                    &|line| eprintln!("maos: audit checkpoint: {line}"),
                );
            })
    };
    match thread {
        Ok(thread) => Some(EvidenceTask {
            shutdown,
            log: tl,
            thread: Some(thread),
        }),
        Err(error) => {
            eprintln!("maos: cannot start the checkpoint cycle: {error}");
            None
        }
    }
}
