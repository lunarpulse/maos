//! Story 38.5 / 38.11 — an admitted ACP member at boot: its run, its one protocol client and the task runner the
//! directed-task registry serialises its tasks through. One thread owns the run for as long as it lives. A task is
//! one fresh ACP session on it, and the run that dies is not started again: its later tasks end `session_ended`.
// maos-control: foreign_task_runner

use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, sync_channel, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use maos_acp::client::{AcpHost, Client, Policy, Stop, Turn};
use maos_domain::host_grant::EgressDestination;
use maos_kernel_core::capability::cap_policy::PolicyTable;
use maos_kernel_core::halt::HaltRegistry;
use maos_kernel_core::iac::transparency_log::TransparencyLogAdapter;
use maos_kernel_core::security::sandbox::t3::child::SandboxedContainerChild;
use maos_kernel_core::security::sandbox::t3::image_lock::VerifiedImageAttestation;
use maos_kernel_core::security::sandbox::t3::runtime_detect::ContainerRuntime;
use maos_kernel_core::security::sandbox::t3::spawn::{self, T3SpawnContext};
use maos_kernel_core::security::sandbox::{SandboxSpec, SpawnError};

use super::acp::{client, RunHost, RunTransport};
use super::files::Roots;
use super::gate::{refuse, ForeignForm, ForeignLaunchArtifact, ForeignRefusal};
use super::launch::{
    clear_residue, launch_with, taken_back, unloaded, ForeignRun, LaunchDeps, Placement, Provider,
    CODE_LAUNCH, START_DEADLINE,
};
use super::operation_gate::{hand_to, Owner, TaskRef};
use super::session::UNREAD;
use super::stop::{ForeignRuns, RunControl, SpiritTie};
use crate::approval_hold::ApprovalHold;
use crate::directed_task::{RunFailure, TaskRunner};
use crate::egress::{EgressHandle, Metering};
use crate::egress_usage::ProviderKind;
use crate::task_attempt::{AttemptContext, ClassDecl, CLASS_FOREIGN_PREFIX};

/// The Host asks the run for its stop with this word.
const HOST_STOP: &str = "host_stop";

/// How the container of a run is created and started.
pub type Spawn = Arc<
    dyn Fn(
            &SandboxSpec,
            &VerifiedImageAttestation,
            &[String],
            T3SpawnContext<'_>,
        ) -> Result<SandboxedContainerChild, SpawnError>
        + Send
        + Sync,
>;

/// The kernel's own T3 spawn.
#[must_use]
pub fn spawn_container() -> Spawn {
    Arc::new(|spec, image, command, context| spawn::spawn_t3(spec, image, command, context))
}

/// What the running Host gives every foreign member.
#[derive(Clone)]
pub struct ForeignHost {
    pub egress: EgressHandle,
    pub log: Arc<TransparencyLogAdapter>,
    pub policy: Arc<PolicyTable>,
    pub halts: Arc<HaltRegistry>,
    pub approvals: Option<Arc<ApprovalHold>>,
    /// `foreign_approval_hold_ms`.
    pub hold: Duration,
    /// `foreign_acp_permission`.
    pub permission: Policy,
    /// `foreign_operation_id_header`.
    pub operation_id_header: bool,
    pub runtime: ContainerRuntime,
    /// A private directory of this Host for container state.
    pub state_root: PathBuf,
    /// The declared provider endpoints whose key the Host holds.
    pub providers: Vec<Provider>,
    /// The declared provider endpoints whose key is not set: a member that may reach one does not start.
    pub unkeyed: Vec<EgressDestination>,
    /// What no granted root may reach, checked again when the root is opened.
    pub protected: Vec<PathBuf>,
    pub placement: Placement,
    /// [`super::launch::BEARER_LIFETIME`].
    pub bearer_lifetime: Duration,
    /// The runs an operator or a shared stop can name.
    pub runs: Arc<ForeignRuns>,
    pub spawn: Spawn,
}

impl ForeignHost {
    /// This Host with its private state directory and the providers its file declares: each is metered by the
    /// egress root and holds the Host's key for its family, when that key is set.
    ///
    /// # Errors
    /// There is no data root, or no private directory can be made in it.
    pub fn configured(
        mut self,
        declared: &[(EgressDestination, ProviderKind)],
    ) -> Result<Self, String> {
        let home = maos_domain::operator_door::maos_home()
            .ok()
            .flatten()
            .ok_or("no MAOS home directory")?;
        self.state_root = home.join("foreign");
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.state_root)
            .and_then(|()| {
                // A directory that was already there is made private again; a link in its place is refused.
                if !std::fs::symlink_metadata(&self.state_root)?.is_dir() {
                    return Err(std::io::ErrorKind::NotADirectory.into());
                }
                std::fs::set_permissions(&self.state_root, std::fs::Permissions::from_mode(0o700))
            })
            .map_err(|error| format!("{}: {error}", self.state_root.display()))?;
        for (endpoint, kind) in declared {
            let name = match kind {
                ProviderKind::OpenAi => "MAOS_OPENAI_API_KEY",
                ProviderKind::Anthropic => "MAOS_ANTHROPIC_API_KEY",
            };
            self.egress.bind_provider(endpoint.clone(), *kind);
            match std::env::var(name).ok().filter(|key| !key.is_empty()) {
                Some(key) => self.providers.push(Provider {
                    destination: endpoint.clone(),
                    kind: *kind,
                    key,
                }),
                None => self.unkeyed.push(endpoint.clone()),
            }
        }
        Ok(self)
    }
}

struct Job {
    task: Option<TaskRef>,
    text: String,
    answer: SyncSender<Result<String, RunFailure>>,
}

/// The task runner of one foreign Spirit.
pub struct ForeignRunner {
    spirit: String,
    jobs: Mutex<Option<Sender<Job>>>,
    control: Arc<RunControl>,
    thread: Mutex<Option<JoinHandle<()>>>,
    ended: Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
}

impl ForeignRunner {
    #[must_use]
    pub fn run_id(&self) -> &str {
        &self.control.run_id
    }

    /// What stops this run.
    #[must_use]
    pub fn control(&self) -> Arc<RunControl> {
        Arc::clone(&self.control)
    }

    /// Resolves when the run ends other than by the Host's own stop. Taken once.
    #[must_use]
    pub fn ended(&self) -> Option<tokio::sync::oneshot::Receiver<()>> {
        self.ended
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Nothing more of this run is sent from here on; [`Self::stop`] ends it.
    pub fn fence(&self) {
        self.control.intend(HOST_STOP);
        self.control.fence_gate();
    }

    /// Stop the run and wait for its thread: a task in progress ends `session_ended`.
    pub fn stop(&self) {
        self.control.stop(HOST_STOP);
        drop(
            self.jobs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
        let thread = self
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(thread) = thread {
            if thread.join().is_err() {
                eprintln!(
                    "maos: foreign spirit '{}': its run thread panicked",
                    self.spirit
                );
            }
        }
    }

    fn submit(&self, task: Option<TaskRef>, text: &str) -> Result<String, RunFailure> {
        let (answer, outcome) = sync_channel(1);
        let sent = self
            .jobs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|jobs| {
                jobs.send(Job {
                    task,
                    text: text.to_owned(),
                    answer,
                })
                .is_ok()
            });
        if !sent {
            return Err(ended("the Spirit's run is over"));
        }
        outcome
            .recv()
            .unwrap_or_else(|_| Err(ended("the Spirit's run is over")))
    }

    fn attempt(&self, context: &AttemptContext<'_>, text: &str) -> Result<String, RunFailure> {
        // No row of a task may go unnamed, so an id the rows cannot carry starts nothing.
        let task_id = ulid::Ulid::from_string(context.task_id)
            .map_err(|_| failure("dispatch_refused", "the task id is not a ULID"))?;
        self.submit(
            Some(TaskRef {
                task_id,
                attempt_id: ulid::Ulid::from_bytes(context.attempt_id),
            }),
            text,
        )
    }
}

impl TaskRunner for ForeignRunner {
    fn run(
        &self,
        _task_id: [u8; 16],
        text: &str,
        _assertion: Option<&maos_control::Assertion>,
    ) -> Result<String, RunFailure> {
        self.submit(None, text)
    }

    fn class_for(&self, spirit_id: &str, _peer: bool, _input: &str) -> ClassDecl {
        // What a foreign agent does cannot be keyed, so it is never run again.
        ClassDecl::unknown(format!("{CLASS_FOREIGN_PREFIX}{spirit_id}"))
    }

    fn run_attempt(
        &self,
        attempt: &AttemptContext<'_>,
        text: &str,
        _assertion: Option<&maos_control::Assertion>,
    ) -> Result<String, RunFailure> {
        self.attempt(attempt, text)
    }
    // `run_peer` is the trait's refusal: a foreign agent's session carries no peer lineage.
}

fn failure(reason: &'static str, detail: &str) -> RunFailure {
    RunFailure {
        reason,
        detail: detail.to_owned(),
    }
}

fn ended(detail: &str) -> RunFailure {
    failure("session_ended", detail)
}

fn late() -> RunFailure {
    failure("deadline_exceeded", "the turn budget elapsed")
}

/// The closed table of how a turn ends a task. The elapsed budget wins over whatever the agent then said.
fn judge(turn: Turn) -> Result<String, RunFailure> {
    if turn.deadline_passed {
        return Err(late());
    }
    if turn.host_stopped {
        return Err(ended("the Host stopped the task"));
    }
    match turn.stop {
        Some(Stop::EndTurn) => Ok(turn.answer),
        Some(Stop::Refusal) => Err(failure("inference_refused", "the agent refused")),
        Some(Stop::Cancelled) => Err(ended("the agent cancelled the turn")),
        Some(Stop::MaxTokens | Stop::MaxTurnRequests | Stop::Unknown) => {
            Err(failure("no_answer", "the turn ended without an answer"))
        }
        // A JSON-RPC error: its code is dropped.
        None => Err(failure(
            "no_answer",
            "the agent answered the prompt with an error",
        )),
    }
}

/// One task on the run: a session of its own, opened and closed. `over` is called as its turn ends, before the agent
/// is asked for anything more. `true`: the run can take another.
fn task(
    client: &mut Client<RunTransport<'_>, RunHost>,
    text: &str,
    budget: Duration,
    over: impl FnOnce(),
) -> (Result<String, RunFailure>, bool) {
    let session = match client.new_session() {
        Ok(session) => session,
        Err(end) => return (Err(ended(end.0)), false),
    };
    let began = Instant::now();
    let prompted = client.prompt(&session, text, budget);
    // The task's turn is over, however it ended: what it still holds is never sent, and what the agent asks for
    // while its session closes is no task's.
    over();
    client.host.invalidate_holds();
    match prompted {
        Ok(turn) => {
            let open = client.close(session).is_ok();
            (judge(turn), open)
        }
        // An agent that ignored the cancel of a spent budget still ends the task on the budget.
        Err(_) if began.elapsed() >= budget => (Err(late()), false),
        Err(end) => (Err(ended(end.0)), false),
    }
}

/// Start the run of `artifact` under `spirit_pid` and initialize its protocol client. Blocks until the agent
/// answered or the start was refused.
///
/// # Errors
/// One typed refusal; nothing of the run is left.
pub fn start(
    host: &ForeignHost,
    artifact: ForeignLaunchArtifact,
    spirit_pid: u32,
    tie: Arc<SpiritTie>,
    metering: Metering,
) -> Result<Arc<ForeignRunner>, ForeignRefusal> {
    if artifact.form != ForeignForm::AcpWorker {
        return Err(refuse(
            CODE_LAUNCH,
            "this build speaks no protocol with the container form",
        ));
    }
    let host = host.clone();
    let spirit = artifact.spirit_id.clone();
    let (jobs, queue) = channel();
    let (ready, started) = sync_channel(1);
    let (over, ended) = tokio::sync::oneshot::channel();
    let runtime = tokio::runtime::Handle::try_current().ok();
    let thread = std::thread::Builder::new()
        .name(format!("maos-foreign-{spirit}"))
        .spawn(move || {
            let _runtime = runtime.as_ref().map(tokio::runtime::Handle::enter);
            serve(
                &host,
                &artifact,
                (spirit_pid, tie),
                metering,
                (&ready, over),
                &queue,
            );
        })
        .map_err(|_| refuse(CODE_LAUNCH, "no thread for the run"))?;
    match started.recv() {
        Ok(Ok(control)) => Ok(Arc::new(ForeignRunner {
            spirit,
            jobs: Mutex::new(Some(jobs)),
            control,
            thread: Mutex::new(Some(thread)),
            ended: Mutex::new(Some(ended)),
        })),
        Ok(Err(refusal)) => {
            let _ = thread.join();
            Err(refusal)
        }
        Err(_) => {
            let _ = thread.join();
            Err(refuse(
                CODE_LAUNCH,
                "the run's thread ended during the start",
            ))
        }
    }
}

/// The run's thread: launch, initialize, then one task at a time until the runner is dropped.
fn serve(
    host: &ForeignHost,
    artifact: &ForeignLaunchArtifact,
    (spirit_pid, tie): (u32, Arc<SpiritTie>),
    metering: Metering,
    (ready, over): (
        &SyncSender<Result<Arc<RunControl>, ForeignRefusal>>,
        tokio::sync::oneshot::Sender<()>,
    ),
    queue: &Receiver<Job>,
) {
    let roots = match Roots::open(&artifact.fs_roots, host.protected.clone()) {
        Ok(roots) => Arc::new(roots),
        Err(code) => {
            let _ = ready.send(Err(refuse(code, "a granted root cannot be opened")));
            return;
        }
    };
    let deps = LaunchDeps {
        // An agent that asks for anything before its first task asks for nobody.
        task: Arc::new(parking_lot::Mutex::new(Owner::Nobody)),
        egress: &host.egress,
        log: Arc::clone(&host.log),
        policy: Arc::clone(&host.policy),
        halts: Arc::clone(&host.halts),
        approvals: host.approvals.clone(),
        hold: host.hold,
        // The gate tells a loopback one of them only.
        witnesses: if host.operation_id_header {
            artifact.egress.clone()
        } else {
            Vec::new()
        },
        runtime: host.runtime.clone(),
        spirit_pid,
        tie: Arc::clone(&tie),
        providers: host.providers.clone(),
        metering,
        state_root: &host.state_root,
        placement: host.placement.clone(),
        workspace: None,
        start_deadline: START_DEADLINE,
        bearer_lifetime: host.bearer_lifetime,
    };
    let spawn = Arc::clone(&host.spawn);
    let run = match launch_with(artifact, deps, move |spec, image, command, context| {
        spawn(spec, image, command, context)
    }) {
        Ok(run) => run,
        Err(refusal) => {
            let _ = ready.send(Err(refusal));
            return;
        }
    };
    // Before the agent is spoken to: an unload that comes meanwhile stops this run, and the wait below ends with it.
    host.runs.register(run.control());
    let refused = |refusal| {
        let gone = run.control().stop("start_refused");
        host.runs.stop_foreign_run(&run.run_id, "start_refused");
        let _ = ready.send(Err(taken_back(gone, refusal)));
    };
    let ended_early = || {
        if tie.is_unloaded() {
            unloaded()
        } else {
            refuse(CODE_LAUNCH, "the run ended while it started")
        }
    };
    if !run.live.load(Ordering::Acquire) {
        refused(ended_early());
        return;
    }
    let mut client = client(
        &run,
        host.permission,
        host.approvals.clone(),
        Arc::clone(&host.halts),
        roots,
        host.hold,
    );
    let reads = !artifact.fs_roots.is_empty();
    let writes = artifact.fs_roots.iter().any(|root| root.write);
    if let Err(end) = client.initialize(reads, writes) {
        refused(refuse(end.0, "the agent did not initialize"));
        return;
    }
    if !run.live.load(Ordering::Acquire) {
        refused(ended_early());
        return;
    }
    // `started` says that the container runs; only this row says that its agent takes tasks.
    if let Err(refusal) = run.record_ready() {
        refused(refusal);
        return;
    }
    if ready.send(Ok(run.control())).is_err() {
        return;
    }
    let ended_by = serve_tasks(&run, &mut client, artifact.turn_budget, queue);
    drop(client);
    // The container, the lease and the run's files go now, not when the Host does.
    let control = run.control();
    host.runs.stop_foreign_run(&run.run_id, ended_by);
    run.stop();
    // The Host's own stop unloads every Spirit itself.
    if control.reason() != HOST_STOP {
        eprintln!(
            "maos: foreign spirit '{}' is over ({}); it takes no task until the Host is started again",
            artifact.spirit_id,
            control.reason()
        );
        let _ = over.send(());
    }
    // Until nobody can ask any more: a task gets its answer, and what the stop could not confirm or the log refused is
    // tried again.
    let mut retry = Instant::now() + STOP_RETRY;
    loop {
        // Before the next task, or a queue that is never empty would put it off.
        if Instant::now() >= retry {
            if !control.is_stopped() {
                // Custody gives one verdict only. What it could not confirm, the runtime may say now.
                if !control.is_gone()
                    && clear_residue(
                        &control.run_id,
                        &host.state_root,
                        &host.runtime,
                        &host.egress,
                    )
                {
                    control.confirmed_gone();
                }
                control.stop(ended_by);
                // The registry lets go of what is done.
                host.runs.stop_foreign_run(&control.run_id, ended_by);
            }
            retry = Instant::now() + STOP_RETRY;
        }
        match queue.recv_timeout(retry.saturating_duration_since(Instant::now())) {
            Ok(job) => {
                let _ = job.answer.send(Err(ended("the Spirit's run is over")));
            }
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// How often a stop that left something open is tried again.
const STOP_RETRY: Duration = Duration::from_secs(2);

/// How often an idle run is looked at: its stream, its agent's stray messages and its bearer.
const IDLE: Duration = Duration::from_millis(100);

/// Take tasks one at a time until the run is over or nobody can ask for one; the word its stop is recorded with.
fn serve_tasks(
    run: &ForeignRun,
    client: &mut Client<RunTransport<'_>, RunHost>,
    budget: Duration,
    queue: &Receiver<Job>,
) -> &'static str {
    let give = |owner| hand_to(&run.task, &run.turn, owner);
    give(Owner::Nobody);
    let mut renewed = Instant::now();
    loop {
        if !run.live.load(Ordering::Acquire) {
            return "run_ended";
        }
        let job = match queue.recv_timeout(IDLE) {
            Ok(job) => job,
            Err(RecvTimeoutError::Disconnected) => return HOST_STOP,
            Err(RecvTimeoutError::Timeout) => {
                // Only what had arrived: an agent that never stops talking does not keep a task waiting.
                for _ in 0..UNREAD {
                    match client.idle() {
                        Ok(true) => {}
                        Ok(false) => break,
                        Err(_) => return "protocol_ended",
                    }
                }
                if renewed.elapsed() >= run.bearer_lifetime() / 2 {
                    if !run.renew(Duration::ZERO) {
                        return "bearer_lost";
                    }
                    renewed = Instant::now();
                }
                continue;
            }
        };
        // Longer by the turn: no renewal happens while it is served.
        if !run.renew(budget) {
            let _ = job.answer.send(Err(ended("the Spirit's run is over")));
            return "bearer_lost";
        }
        renewed = Instant::now();
        give(job.task.map_or(Owner::Untracked, Owner::Task));
        let (outcome, open) = task(client, &job.text, budget, || give(Owner::Nobody));
        if !open {
            // A run whose client gave up is not kept.
            run.control().stop("protocol_ended");
        }
        give(Owner::Nobody);
        let _ = job.answer.send(outcome);
        if !open {
            return "protocol_ended";
        }
    }
}
