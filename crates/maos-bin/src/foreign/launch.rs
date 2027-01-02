//! Story 38.5 — starting a foreign agent: its proxy and gate, the shim, the T3 container and the handshake. What
//! is launched is the admitted [`ForeignLaunchArtifact`] and nothing read again. The run has no host workspace: the
//! only host paths in the container are the shim and the proxy socket.
// maos-control: foreign_launch

use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use maos_domain::host_grant::EgressDestination;
use maos_domain::invariants::i1::Scope;
use maos_domain::invariants::i9::SandboxTier;
use maos_egress::{Credential, ForeignProfile, FrameRoute, OperationGate};
use maos_foreign_shim::wire::{Ack, Wire};
use maos_kernel_core::capability::cap_policy::decision::TrustTier;
use maos_kernel_core::capability::cap_policy::{ManifestCapabilityScope, PolicyTable};
use maos_kernel_core::halt::HaltRegistry;
use maos_kernel_core::iac::transparency_log::{FrameKind, TransparencyLogAdapter};
use maos_kernel_core::lifecycle::cli_wrapper::ContainerLaunchCustody;
use maos_kernel_core::security::sandbox::t3::child::{ContainerTerminal, SandboxedContainerChild};
use maos_kernel_core::security::sandbox::t3::image_lock::VerifiedImageAttestation;
use maos_kernel_core::security::sandbox::t3::runtime_detect::ContainerRuntime;
use maos_kernel_core::security::sandbox::t3::spawn::{self, T3SpawnContext};
use maos_kernel_core::security::sandbox::{SandboxSpec, SpawnError};
use sha2::{Digest, Sha256};

use super::gate::{
    check_image_config, refuse, ForeignForm, ForeignLaunchArtifact, ForeignRefusal,
    CODE_IMAGE_DIGEST, CODE_IMAGE_UNSTAGED, CODE_RUNTIME,
};
use super::operation_gate::{HostGate, RunAuthority};
use super::session::Session;
use super::stop::{RunControl, CUSTODY_BUDGET};
use crate::egress::{EgressHandle, Metering, WorkerEgress};
use crate::egress_usage::ProviderKind;

pub const CODE_WORKSPACE: &str = "workspace_requested";
pub const CODE_SHIM_DIGEST: &str = "shim_digest_mismatch";
pub const CODE_HANDSHAKE: &str = "handshake_failed";
pub const CODE_EXECUTABLE: &str = "executable_missing";
pub const CODE_UNROOTLESS: &str = "unrootless_runtime";
pub const CODE_LAUNCH: &str = "foreign_launch_failed";

/// How often a start that waits for its container looks whether the Spirit is still loaded.
const UNLOAD_POLL: Duration = Duration::from_millis(50);

/// The longest the shim may take from `start` to a running agent.
pub const START_DEADLINE: Duration = Duration::from_secs(60);
/// How long a run's bearer is good for without a renewal. The run's thread renews it for as long as the run lives, and
/// stopping the run revokes it.
pub const BEARER_LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);

/// One provider endpoint of this Host: where it is, how it is metered, and the Host's credential for it.
#[derive(Clone)]
pub struct Provider {
    pub destination: EgressDestination,
    pub kind: ProviderKind,
    /// The Host's key, sent in the header this family reads it from.
    pub key: String,
}

/// Where things are inside the run's container.
#[derive(Debug, Clone)]
pub struct Placement {
    /// Where the shim's forwarder listens for the agent.
    pub listen: String,
    /// Where the granted root names become empty directories.
    pub roots_base: String,
}

impl Placement {
    #[must_use]
    pub fn container() -> Self {
        Self {
            listen: "127.0.0.1:18080".into(),
            roots_base: "/tmp/roots".into(),
        }
    }
}

/// What the running Host gives one launch.
pub struct LaunchDeps<'a> {
    /// Whom the run works for from its first moment; its runner gives it to each task in turn.
    pub task: super::operation_gate::TaskCell,
    pub egress: &'a EgressHandle,
    pub log: Arc<TransparencyLogAdapter>,
    pub policy: Arc<PolicyTable>,
    pub halts: Arc<HaltRegistry>,
    pub approvals: Option<Arc<crate::approval_hold::ApprovalHold>>,
    /// `foreign_approval_hold_ms`.
    pub hold: Duration,
    /// Declared loopback witnesses told the operation id (`foreign_operation_id_header`).
    pub witnesses: Vec<EgressDestination>,
    /// The container runtime the image is judged with.
    pub runtime: ContainerRuntime,
    /// The run's process identity in the Host.
    pub spirit_pid: u32,
    /// The Spirit the run stands behind: unloaded, the start goes no further.
    pub tie: Arc<super::stop::SpiritTie>,
    pub providers: Vec<Provider>,
    /// Who the provider spend is booked on.
    pub metering: Metering,
    /// A private directory of this Host for container state.
    pub state_root: &'a Path,
    pub placement: Placement,
    /// A host directory asked for as a workspace. A foreign run has none: any is refused.
    pub workspace: Option<&'a Path>,
    pub start_deadline: Duration,
    /// [`BEARER_LIFETIME`]; a test shortens it.
    pub bearer_lifetime: Duration,
}

/// What is read from the runtime client, counted and never journaled.
#[derive(Debug, Default)]
pub struct ClientOutput {
    bytes: AtomicU64,
}

impl ClientOutput {
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Acquire)
    }
}

/// A running foreign agent. Dropping it stops it.
pub struct ForeignRun {
    pub run_id: String,
    pub session: Session,
    pub live: Arc<AtomicBool>,
    /// Moved on when a turn ends or is cancelled.
    pub turn: Arc<AtomicU64>,
    pub client_output: Arc<ClientOutput>,
    control: Arc<RunControl>,
    /// The task whose session is running; every operation row of the run reads it.
    pub task: super::operation_gate::TaskCell,
    /// Numbers the run's operations, the gate's and the file host's.
    pub(super) sequence: Arc<AtomicU64>,
    child: Option<SandboxedContainerChild>,
    lease: WorkerEgress,
    log: Arc<TransparencyLogAdapter>,
    directory: PathBuf,
    /// Held while this process owns the run: a later Host finds the directory unowned and clears up after it.
    _owner: std::fs::File,
    bearer_lifetime: Duration,
}

impl ForeignRun {
    pub(super) fn log(&self) -> Arc<TransparencyLogAdapter> {
        Arc::clone(&self.log)
    }

    pub(super) fn spirit_pid(&self) -> u32 {
        self.control.spirit_pid
    }

    /// What stops this run, to register with whoever may.
    #[must_use]
    pub fn control(&self) -> Arc<RunControl> {
        Arc::clone(&self.control)
    }

    /// The container's custody: what confirms an exit, and what kills.
    #[must_use]
    pub fn terminal(&self) -> Option<&Arc<ContainerTerminal>> {
        self.child.as_ref().map(SandboxedContainerChild::terminal)
    }

    /// The agent answered `initialize`.
    pub(super) fn record_ready(&self) -> Result<(), ForeignRefusal> {
        row(
            &self.log,
            self.spirit_pid(),
            &self.run_id,
            "ready",
            serde_json::json!({}),
        )
        .then_some(())
        .ok_or_else(|| refuse(CODE_LAUNCH, "the start could not be recorded"))
    }

    /// Keep the run's bearer good for its lifetime from now, and for `task` more.
    /// `false`: it had run out or was revoked, and the agent can reach nothing any more.
    #[must_use]
    pub(super) fn renew(&self, task: Duration) -> bool {
        self.lease.renew(self.bearer_lifetime.saturating_add(task))
    }

    /// How long a renewed bearer may go without another.
    pub(super) fn bearer_lifetime(&self) -> Duration {
        self.bearer_lifetime
    }

    /// Stop the run: nothing more is sent for it, the container is removed and its lease released. Returns whether
    /// the container's termination was confirmed.
    pub fn stop(mut self) -> bool {
        self.end()
    }

    fn end(&mut self) -> bool {
        let Some(child) = self.child.take() else {
            return true;
        };
        let confirmed = self.control.stop("run_ended");
        self.session.cut();
        // The child's drop joins the teardown's verdict.
        drop(child);
        let released = if confirmed {
            self.lease.finish(true)
        } else {
            self.lease.retain(&container_name(&self.run_id))
        };
        if let Err(error) = released {
            eprintln!(
                "maos: foreign run {}: proxy cleanup failed: {error}",
                self.run_id
            );
        }
        // What may still have a container keeps the directory that names it.
        if confirmed {
            remove(&self.directory);
        }
        confirmed
    }
}

impl Drop for ForeignRun {
    fn drop(&mut self) {
        self.end();
    }
}

fn row(
    log: &TransparencyLogAdapter,
    spirit_pid: u32,
    run_id: &str,
    state: &str,
    mut fields: serde_json::Value,
) -> bool {
    fields["run_id"] = run_id.into();
    log.try_insert_kernel_event_returning_id(
        spirit_pid,
        FrameKind::TelemetryEvent,
        None,
        &format!("foreign.{run_id}:{state}"),
        fields.to_string().as_bytes(),
    )
    .is_ok()
}

/// Remove a run's own directory: the shim copy and the state directory the container custody has emptied.
fn remove(directory: &Path) {
    let _ = std::fs::remove_file(directory.join("shim"));
    let _ = std::fs::remove_file(directory.join(OWNER));
    let _ = std::fs::remove_dir(directory.join("state"));
    let _ = std::fs::remove_dir(directory);
}

/// The file of a run's directory that names its container, locked by the Host process that owns the run.
const OWNER: &str = "owner";
const CONTAINER_PREFIX: &str = "maos-foreign-run-";
/// `refusal` of a start, or what matters more: that its container is not confirmed gone.
pub(crate) fn taken_back(container_gone: bool, refusal: ForeignRefusal) -> ForeignRefusal {
    if container_gone {
        return refusal;
    }
    refuse(
        CODE_RESIDUE,
        format!(
            "{}: {}; its container is not confirmed gone",
            refusal.code, refusal.detail
        ),
    )
}

/// The refusal of a start whose Spirit was unloaded meanwhile.
pub(crate) fn unloaded() -> ForeignRefusal {
    refuse(CODE_LAUNCH, "the Spirit was unloaded while it started")
}

fn container_name(run_id: &str) -> String {
    format!("maos-foreign-{run_id}")
}

pub const CODE_RESIDUE: &str = "foreign_container_residue";

fn own(directory: &Path, container: &str) -> std::io::Result<std::fs::File> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(directory.join(OWNER))?;
    file.try_lock().map_err(std::io::Error::other)?;
    file.write_all(container.as_bytes())?;
    file.sync_all()?;
    Ok(file)
}

fn start_lock(state_root: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(state_root.join("starting"))
}

/// Hold `state_root` for one start, among the runs of this process and of any other.
fn one_start(state_root: &Path) -> Result<std::fs::File, ForeignRefusal> {
    start_lock(state_root)
        .and_then(|file| file.lock().map(|()| file))
        .map_err(|error| refuse(CODE_LAUNCH, format!("the start lock: {}", error.kind())))
}

/// Look again for the container of the ended run `run_id` and remove it; whether the runtime says that it is gone. Its
/// lease then goes too, whoever removed it. Never waits for a start in progress: that one looks itself.
pub(super) fn clear_residue(
    run_id: &str,
    state_root: &Path,
    runtime: &ContainerRuntime,
    egress: &EgressHandle,
) -> bool {
    if let Ok(starting) = start_lock(state_root) {
        if starting.try_lock().is_ok() {
            let _ = reconcile(state_root, runtime, egress);
        }
    }
    let name = container_name(run_id);
    let gone = absent(runtime, &name);
    if gone {
        egress.release_residue(&name);
    }
    gone
}

/// Whether the runtime says that there is no container `name`. No answer is not that.
fn absent(runtime: &ContainerRuntime, name: &str) -> bool {
    use maos_kernel_core::security::sandbox::t3::spawn::{
        invoke_bounded, Invocation, CLIENT_DEADLINE,
    };
    matches!(
        invoke_bounded(
            &runtime.path,
            &["container", "exists", name],
            &[],
            Instant::now() + CLIENT_DEADLINE,
        ),
        Invocation::Exited { status, .. } if status.code() == Some(1)
    )
}

/// Remove the containers that runs of an ended Host process left in `state_root`, and their directories. The name was
/// written before the container could exist, so a directory without one never had a container.
///
/// # Errors
/// [`CODE_RESIDUE`]: a container is not confirmed gone. Its directory stays, so the next start looks again.
pub fn reconcile(
    state_root: &Path,
    runtime: &ContainerRuntime,
    egress: &EgressHandle,
) -> Result<(), ForeignRefusal> {
    use maos_kernel_core::security::sandbox::t3::spawn::{invoke_bounded, CLIENT_DEADLINE};
    let unreadable = |error: std::io::Error| {
        refuse(
            CODE_RESIDUE,
            format!("{}: {}", state_root.display(), error.kind()),
        )
    };
    for entry in std::fs::read_dir(state_root).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        if !entry.file_type().map_err(unreadable)?.is_dir() {
            continue;
        }
        let directory = entry.path();
        let owner = match std::fs::File::open(directory.join(OWNER)) {
            Ok(owner) => owner,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                remove(&directory);
                continue;
            }
            Err(error) => return Err(unreadable(error)),
        };
        match owner.try_lock() {
            Ok(()) => {}
            // A run of this process, or of another Host that is alive.
            Err(std::fs::TryLockError::WouldBlock) => continue,
            Err(std::fs::TryLockError::Error(error)) => return Err(unreadable(error)),
        }
        let mut name = String::new();
        (&owner)
            .take(128)
            .read_to_string(&mut name)
            .map_err(unreadable)?;
        if name.is_empty() {
            remove(&directory);
            continue;
        }
        let ours = name
            .strip_prefix(CONTAINER_PREFIX)
            .is_some_and(|id| id.len() == 16 && id.bytes().all(|byte| byte.is_ascii_hexdigit()));
        if !ours {
            return Err(refuse(
                CODE_RESIDUE,
                format!("{}: not a run of this Host", directory.display()),
            ));
        }
        if !absent(runtime, &name) {
            let _ = invoke_bounded(
                &runtime.path,
                &["rm", "--force", "--volumes", &name],
                &[],
                Instant::now() + CLIENT_DEADLINE,
            );
            if !absent(runtime, &name) {
                return Err(refuse(
                    CODE_RESIDUE,
                    format!("container {name} of an earlier Host is not confirmed gone"),
                ));
            }
        }
        std::fs::remove_dir_all(&directory).map_err(unreadable)?;
        egress.release_residue(&name);
    }
    Ok(())
}

fn random<const N: usize>() -> Result<String, ForeignRefusal> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| refuse(CODE_LAUNCH, "no entropy"))?;
    Ok(hex::encode(bytes))
}

/// Write the shim the container mounts into a private directory, and compare what is on disk with the admitted
/// digest.
fn stage_shim(
    artifact: &ForeignLaunchArtifact,
    state_root: &Path,
) -> Result<PathBuf, ForeignRefusal> {
    use std::io::Write;
    let failed = |what: &str, error: std::io::Error| {
        refuse(CODE_LAUNCH, format!("{what}: {}", error.kind()))
    };
    let directory = crate::egress::create_worker_state_dir(state_root)
        .map_err(|error| failed("the run directory", error))?;
    let staged = (|| {
        crate::egress::create_worker_state_dir_named(&directory, "state")
            .map_err(|error| failed("the state directory", error))?;
        let shim = directory.join("shim");
        // The container's user is not the Host's: readable and executable by all, writable by none.
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o700)
            .open(&shim)
            .and_then(|mut file| {
                file.write_all(artifact.shim)?;
                file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o555))
            })
            .map_err(|error| failed("the shim", error))?;
        let written = std::fs::read(&shim).map_err(|error| failed("the shim", error))?;
        if <[u8; 32]>::from(Sha256::digest(&written)) != artifact.shim_sha256 {
            return Err(refuse(
                CODE_SHIM_DIGEST,
                "the shim to be mounted is not the admitted one",
            ));
        }
        Ok(())
    })();
    match staged {
        Ok(()) => Ok(directory),
        Err(refusal) => {
            remove(&directory);
            Err(refusal)
        }
    }
}

fn refused_spawn(error: SpawnError) -> ForeignRefusal {
    let (code, detail) = match error {
        SpawnError::SandboxImageMismatch { .. } => (
            CODE_IMAGE_DIGEST,
            "the staged image is not the locked digest".to_owned(),
        ),
        SpawnError::T3ImageInspect { reason } => (CODE_IMAGE_UNSTAGED, reason),
        SpawnError::T3RuntimeUnavailable { reason } if reason.contains("rootless") => {
            (CODE_UNROOTLESS, reason)
        }
        SpawnError::T3RuntimeUnavailable { reason } => (CODE_RUNTIME, reason),
        other => (CODE_LAUNCH, other.to_string()),
    };
    refuse(code, detail)
}

/// Drain one of the runtime client's pipes, counting and keeping nothing.
fn drain(pipe: Option<impl Read + Send + 'static>, output: &Arc<ClientOutput>) {
    let Some(mut pipe) = pipe else { return };
    let output = Arc::clone(output);
    let _ = std::thread::Builder::new()
        .name("maos-foreign-client".into())
        .spawn(move || {
            let mut chunk = [0; 4096];
            while let Ok(read @ 1..) = pipe.read(&mut chunk) {
                output.bytes.fetch_add(read as u64, Ordering::AcqRel);
            }
        });
}

/// Start `artifact` with T3. Every refusal leaves no container, lease or file.
///
/// # Errors
/// One typed refusal.
pub fn launch(
    artifact: &ForeignLaunchArtifact,
    deps: LaunchDeps<'_>,
) -> Result<ForeignRun, ForeignRefusal> {
    launch_with(artifact, deps, |spec, image, command, context| {
        spawn::spawn_t3(spec, image, command, context)
    })
}

/// [`launch`] with the container spawn given: a test drives a stub runtime through the kernel's own lifecycle.
///
/// # Errors
/// As [`launch`].
#[doc(hidden)]
pub fn launch_with(
    artifact: &ForeignLaunchArtifact,
    deps: LaunchDeps<'_>,
    spawn: impl FnOnce(
        &SandboxSpec,
        &VerifiedImageAttestation,
        &[String],
        T3SpawnContext<'_>,
    ) -> Result<SandboxedContainerChild, SpawnError>,
) -> Result<ForeignRun, ForeignRefusal> {
    if deps.workspace.is_some() {
        return Err(refuse(
            CODE_WORKSPACE,
            "a foreign run has no host workspace",
        ));
    }
    let run_id = format!("run-{}", random::<8>()?);
    let secret = random::<32>()?;
    let nonce = random::<16>()?;
    let pid = deps.spirit_pid;
    // Judged again just before create: the argv overrides neither a volume nor a health check.
    check_image_config(&deps.runtime, &artifact.image_reference)?;
    // Before anything of this run exists: what an ended Host left behind may still be running.
    // One start at a time: the directory of a run that has no owner yet is not taken for one left behind.
    let starting = one_start(deps.state_root)?;
    reconcile(deps.state_root, &deps.runtime, deps.egress)?;
    let directory = stage_shim(artifact, deps.state_root)?;
    let container_name = container_name(&run_id);
    let owner = match own(&directory, &container_name) {
        Ok(owner) => owner,
        Err(error) => {
            remove(&directory);
            return Err(refuse(
                CODE_LAUNCH,
                format!("the run's owner file: {}", error.kind()),
            ));
        }
    };
    drop(starting);

    let providers: Vec<&Provider> = deps
        .providers
        .iter()
        .filter(|provider| artifact.egress.contains(&provider.destination))
        .collect();
    let live = Arc::new(AtomicBool::new(true));
    let turn = Arc::new(AtomicU64::new(0));
    let scopes: Vec<Scope> = artifact
        .egress
        .iter()
        .map(|destination| Scope::NetHttps {
            domain: destination.host.clone(),
        })
        .collect();
    let task = deps.task;
    let sequence = Arc::<AtomicU64>::default();
    let host_gate = Arc::new(HostGate::new(RunAuthority {
        task: Arc::clone(&task),
        run_id: run_id.clone(),
        spirit_pid: pid,
        log: Arc::clone(&deps.log),
        policy: Arc::clone(&deps.policy),
        halts: deps.halts,
        live: Arc::clone(&live),
        turn: Arc::clone(&turn),
        approvals: deps.approvals,
        hold: deps.hold,
        scope: artifact.egress.clone(),
        witnesses: deps.witnesses,
        sequence: Arc::clone(&sequence),
    }));
    let gate: Arc<dyn OperationGate> = Arc::clone(&host_gate) as _;
    let (route, stream) = FrameRoute::new(&secret, nonce.clone());
    let credentials = providers
        .iter()
        .map(|p| {
            let key = p.key.clone();
            let credential = match p.kind {
                ProviderKind::OpenAi => Credential::Bearer(key),
                ProviderKind::Anthropic => Credential::ApiKey(key),
            };
            (p.destination.clone(), credential)
        })
        .collect();
    deps.policy.mutate(|next| {
        next.manifest_scopes.insert(
            pid,
            ManifestCapabilityScope {
                scopes: scopes.clone(),
                declared_tier: SandboxTier::T3,
                trust_tier: TrustTier::Verified,
            },
        );
    });
    let withdraw = || {
        deps.policy.mutate(|next| {
            next.manifest_scopes.remove(&pid);
        });
    };
    let mut lease = match deps.egress.spawn_foreign(
        pid,
        &artifact.spirit_id,
        &artifact.egress,
        ForeignProfile::new(gate, credentials).with_frames(route),
        deps.bearer_lifetime,
        deps.metering,
    ) {
        Ok(lease) => lease,
        Err(error) => {
            withdraw();
            remove(&directory);
            return Err(refuse(CODE_LAUNCH, format!("the run's proxy: {error}")));
        }
    };
    let state = directory.join("state");
    // What the runtime was asked to create is known to the custody from before the request, so a create that may
    // have happened without a receipt is not taken for one that did not.
    let custody = ContainerLaunchCustody::new(state.clone(), |_| {});
    // Every later refusal ends here: the lease is released only once custody says that no container is left. An
    // unconfirmed one keeps its lease with the egress root, and its directory for `reconcile`.
    let abandon = |lease: &mut WorkerEgress, mut refusal: ForeignRefusal| {
        let gone = custody
            .cancel_and_teardown(Instant::now() + CUSTODY_BUDGET)
            .is_ok();
        withdraw();
        if gone {
            let _ = lease.finish(true);
            remove(&directory);
        } else {
            let _ = lease.retain(&container_name);
            refusal = taken_back(false, refusal);
        }
        refusal
    };

    if deps.tie.is_unloaded() {
        return Err(abandon(&mut lease, unloaded()));
    }
    let mut spec = SandboxSpec::new_for_test(SandboxTier::T3);
    spec.spirit_id.clone_from(&artifact.spirit_id);
    spec.declared_scopes.clone_from(&scopes);
    let shim = directory.join("shim");
    let environment = [(maos_foreign_shim::wire::SECRET_ENV.to_owned(), secret)];
    let boot_nonce = maos_kernel_core::capability::cap_tokens::monotonic_now_ns();
    let socket = lease.socket_path().to_owned();
    let spawned = spawn(
        &spec,
        &artifact.image,
        &[],
        T3SpawnContext {
            spirit_binary_path: &shim,
            boot_nonce,
            container_name: container_name.clone(),
            egress_socket: Some(&socket),
            state_dir: &state,
            payload_pidfd: true,
            launch_custody: Some(&custody),
            env: &environment,
            workspace: None,
        },
    );
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => return Err(abandon(&mut lease, refused_spawn(error))),
    };
    let client_output = Arc::new(ClientOutput::default());
    if let Some(client) = child.child.as_mut() {
        drain(client.stdout.take(), &client_output);
        drain(client.stderr.take(), &client_output);
    }

    let terminal = Arc::clone(child.terminal());
    let started = (|| {
        let by = Instant::now() + deps.start_deadline;
        let stream = loop {
            let left = by.saturating_duration_since(Instant::now());
            match stream.recv_timeout(left.min(UNLOAD_POLL)) {
                _ if deps.tie.is_unloaded() => return Err(unloaded()),
                Ok(stream) => break stream,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) if Instant::now() < by => {}
                Err(_) => return Err(refuse(CODE_HANDSHAKE, "the shim opened no frame stream")),
            }
        };
        let provider = providers.first();
        let mut env: Vec<(String, String)> = artifact
            .env
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        env.push(("HOME".into(), "/tmp".into()));
        if let Some(provider) = provider {
            let base = format!("http://{}", deps.placement.listen);
            env.push(match provider.kind {
                ProviderKind::OpenAi => ("OPENAI_BASE_URL".into(), format!("{base}/v1")),
                ProviderKind::Anthropic => ("ANTHROPIC_BASE_URL".into(), base),
            });
        }
        let mut command = vec![format!("/{}", artifact.executable)];
        command.extend(artifact.argv.iter().cloned());
        let ack = Ack {
            bearer: lease.bearer().to_owned(),
            provider: provider.map_or_else(String::new, |p| p.destination.to_string()),
            listen: deps.placement.listen.clone(),
            roots_base: deps.placement.roots_base.clone(),
            roots: artifact
                .fs_roots
                .iter()
                .map(|root| root.name.clone())
                .collect(),
            env,
            command,
            wire: match artifact.form {
                ForeignForm::Container => Wire::ContentLength,
                ForeignForm::AcpWorker => Wire::Lines,
            },
        };
        let (live, terminal) = (Arc::clone(&live), Arc::clone(&terminal));
        deps.tie.waits_on(&stream);
        let latch = lease.latch();
        // A lost stream stops the run: no request is decided or sent afterwards and the container is killed.
        Session::open(stream, &nonce, &ack, by, move || {
            live.store(false, Ordering::Release);
            latch();
            terminal.kill(Instant::now() + Duration::from_secs(10));
        })
    })();
    deps.tie.answered();
    let session = match started {
        Ok(session) => session,
        Err(refusal) => {
            drop(child);
            return Err(abandon(&mut lease, refusal));
        }
    };
    let control = Arc::new(RunControl::new(
        run_id.clone(),
        pid,
        Arc::clone(&deps.log),
        Arc::clone(&live),
        Arc::clone(&turn),
        host_gate,
        deps.policy,
        lease.revoker(),
        lease.latch(),
        lease.stopper(),
        Arc::clone(&terminal),
    ));
    // From here on an unload finds the run; one that came before is found here.
    deps.tie.bind(Arc::clone(&control));
    let run = ForeignRun {
        run_id,
        session,
        live,
        turn,
        client_output,
        control,
        task,
        sequence,
        child: Some(child),
        lease,
        log: deps.log,
        directory,
        _owner: owner,
        bearer_lifetime: deps.bearer_lifetime,
    };
    if artifact.budget == crate::budget_gate::Standing::Unbudgeted {
        crate::budget_gate::warn_unbudgeted(&run.log, &artifact.spirit_id);
    }
    if !row(
        &run.log,
        pid,
        &run.run_id,
        "started",
        serde_json::json!({
            "spirit": artifact.spirit_id,
            "image_sha256": hex::encode(artifact.image_sha256),
            "shim_sha256": hex::encode(artifact.shim_sha256),
        }),
    ) {
        let gone = run.stop();
        return Err(taken_back(
            gone,
            refuse(CODE_LAUNCH, "the start could not be recorded"),
        ));
    }
    Ok(run)
}
