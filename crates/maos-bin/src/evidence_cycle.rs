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

use maos_iac::adapter::transparency_log::{
    parse_checkpoint_interval, CheckpointInterval, TransparencyLogAdapter,
    DEFAULT_CHECKPOINT_INTERVAL, ENV_CHECKPOINT_INTERVAL_SECS,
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
    let dir = tl
        .segments_dir()
        .and_then(Path::parent)
        .map(Path::to_path_buf)?;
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
    spawn_with(tl, &policy, interval, signer)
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
