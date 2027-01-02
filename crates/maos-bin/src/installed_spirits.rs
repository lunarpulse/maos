//! Installed component boot admission and shell name routing (20-1a AC4).
use crate::admission::{AdmissionDeps, AdmissionRefusal};
use crate::launch_preflight::{
    evaluate, CompileCheck, Deps, Disposition, Evaluation, GateFailure, GateHolds, Launch,
    LogYanks, Member, Outcome, RevocationReader,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// What the shell host needs of the installed Spirits: one admitted shell turn.
pub trait InstalledTurns: Send + Sync {
    /// See [`InstalledSpirits::dispatch`].
    fn dispatch(
        &self,
        name: &str,
        message: &str,
        iac: &maos_iac::adapter::IacBusAdapter,
        assertion: Option<&maos_control::Assertion>,
    ) -> Option<Result<String, String>>;
}

impl InstalledTurns for InstalledSpirits {
    fn dispatch(
        &self,
        name: &str,
        message: &str,
        iac: &maos_iac::adapter::IacBusAdapter,
        assertion: Option<&maos_control::Assertion>,
    ) -> Option<Result<String, String>> {
        Self::dispatch(self, name, message, iac, assertion)
    }
}

/// What boot decided about one installed member (story 35.7, D-35.7-08): the list's outcome, code
/// and warnings, or the refusal a later boot step added. Ids and codes only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberOutcome {
    pub outcome: Outcome,
    pub code: Option<&'static str>,
    pub warnings: Vec<&'static str>,
}

/// Why an admitted foreign member is not loaded.
const CODE_FOREIGN_LAUNCH: &str = "foreign_launch_unavailable";

impl MemberOutcome {
    fn of(disposition: &Disposition) -> Self {
        Self {
            outcome: disposition.outcome,
            code: disposition.code,
            warnings: disposition.warnings.clone(),
        }
    }
}

#[derive(Default)]
pub struct InstalledSpirits {
    /// The stable code of each refused member.
    refusals: BTreeMap<String, &'static str>,
    outcomes: BTreeMap<String, MemberOutcome>,
    loaded: BTreeSet<String>,
    #[cfg(feature = "wasm-host")]
    sessions: Vec<tokio::task::JoinHandle<()>>,
    /// Each loaded Spirit's session-owned shell port: readiness, turn binding and turn end.
    #[cfg(feature = "wasm-host")]
    ports: BTreeMap<String, std::sync::Arc<crate::spirit_session::ShellPort>>,
    /// The running foreign members.
    #[cfg(all(feature = "network", unix))]
    foreign: Vec<std::sync::Arc<crate::foreign::boot::ForeignRunner>>,
}
impl InstalledSpirits {
    /// Boot installed roots; a `shell` boot, or a boot under a door that serves directed tasks
    /// (`directed`, Story 22-4), gives each loaded root its turn port and shell-session wrapper.
    ///
    /// Story 35.7 (AD-23, D-35.7-01 A) — each member runs the launch gate list once, in cast
    /// order (`launch_preflight::evaluate`, the list `maos preflight` also runs). A refused member
    /// is journaled by its first refusal and not loaded; an accepted or held member loads through
    /// `admit_launched`, which journals what the list returned as data and skips the gates the
    /// list already ran. Every member's outcome is kept (`dispositions`) and written as one
    /// `launch.<name>:<outcome>` row.
    pub async fn boot(
        manifests: Vec<(String, PathBuf)>,
        deps: &AdmissionDeps<'_>,
        pins: &dyn maos_domain::publisher_trust::PublisherTrustPort,
        crypto: &crate::crypto_provider::SelectedCrypto,
        boot_nonce: u64,
        shell: bool,
        directed: Option<&std::sync::Arc<crate::directed_task::DirectedTasks>>,
        revocations: &dyn RevocationReader,
        compile: &dyn CompileCheck,
        foreign: Option<&crate::foreign::gate::ForeignDeps<'_>>,
        #[cfg(all(feature = "network", unix))] foreign_host: Option<
            &crate::foreign::boot::ForeignHost,
        >,
        #[cfg(feature = "wasm-host")] host: Option<&dyn maos_host::SpiritHostPort>,
        #[cfg(feature = "wasm-host")] session_deps: Option<crate::spirit_session::SessionDeps>,
    ) -> Self {
        #[cfg(not(feature = "wasm-host"))]
        let _ = (shell, directed);
        let mut result = Self::default();
        let no_grants = crate::foreign::config::ForeignGrants::default();
        #[cfg(feature = "wasm-host")]
        let grants = session_deps
            .as_ref()
            .and_then(|deps| deps.imports.as_ref())
            .map_or(&no_grants, |imports| &imports.grants);
        #[cfg(not(feature = "wasm-host"))]
        let grants = &no_grants;
        let archive_root = maos_audit::default_archive_dir();
        let holds = GateHolds(deps.quarantine);
        let yanks = LogYanks::read(deps.transparency_log);
        // Boot's own recipient rule, evaluated at this point in boot order.
        let known = |id: &str| {
            crate::admission::host_knows(id, &|loaded| deps.scheduler.resolve_pid(loaded).is_some())
        };
        let launch_deps = Deps {
            crypto,
            pins,
            providers: deps.providers,
            log: deps.transparency_log,
            known_recipient: &known,
            promotion_bus: deps.iac.is_some(),
            #[cfg(feature = "wasm-host")]
            wasm_engine: host.is_some(),
            #[cfg(not(feature = "wasm-host"))]
            wasm_engine: false,
            archive_root: &archive_root,
            budget: deps.budget,
            holds: &holds,
            yanks: &yanks,
            revocations,
            compile,
            foreign,
            grants,
        };
        for (name, path) in manifests {
            let member = Member {
                name: name.clone(),
                manifest: path.clone(),
            };
            let evaluation = evaluate(&member, &launch_deps);
            if let Some(first) = evaluation.disposition.failures.first() {
                journal_first_refusal(deps, &name, &evaluation, first);
                eprintln!(
                    "maos: installed spirit '{name}' refused at boot: {} ({})",
                    first.code, first.detail
                );
                result.settle(deps, &name, MemberOutcome::of(&evaluation.disposition));
                result.refusals.insert(name, first.code);
                continue;
            }
            // Only a foreign member passes the list without a `launch`: accepted, or held by the operator. An
            // accepted ACP member starts when this Host can run it and serves directed tasks (38.5, 38.11).
            #[cfg(all(feature = "network", unix))]
            if let (Some(host), Some(directed), Some(artifact)) =
                (foreign_host, directed, evaluation.foreign.as_deref())
            {
                if artifact.form == crate::foreign::gate::ForeignForm::AcpWorker {
                    let disposition = &evaluation.disposition;
                    match start_foreign(deps, host, artifact.clone(), boot_nonce).await {
                        Ok(runner) => {
                            directed.register(&name, runner.clone());
                            result.foreign.push(runner);
                            result.settle(deps, &name, MemberOutcome::of(disposition));
                            result.loaded.insert(name);
                        }
                        Err((code, detail)) => {
                            eprintln!(
                                "maos: installed spirit '{name}' refused at boot: {code} ({detail})"
                            );
                            let mut outcome = MemberOutcome::of(disposition);
                            outcome.outcome = crate::launch_preflight::Outcome::Refused;
                            outcome.code = Some(code);
                            result.settle(deps, &name, outcome);
                            result.refusals.insert(name, code);
                        }
                    }
                    continue;
                }
            }
            if evaluation.launch.is_none() {
                let code = evaluation.disposition.code.unwrap_or(CODE_FOREIGN_LAUNCH);
                eprintln!(
                    "maos: installed spirit '{name}' not started: {code} (this build launches no foreign agent)"
                );
                result.settle(deps, &name, MemberOutcome::of(&evaluation.disposition));
                result.refusals.insert(name, code);
                continue;
            }
            let Evaluation {
                disposition,
                launch,
                ..
            } = evaluation;
            let launch = launch.expect("a member no gate refused carries its verified launch");
            let Launch {
                gated,
                manifest_toml: text,
                artifact,
            } = launch;
            let admission = async {
                #[cfg(not(feature = "wasm-host"))]
                {
                    let _ = (&gated, boot_nonce, &artifact, &disposition);
                    Err::<(), _>(AdmissionRefusal::WasmEngineOff)
                }
                #[cfg(feature = "wasm-host")]
                {
                    let session_deps = session_deps.as_ref().ok_or(
                        AdmissionRefusal::SpawnedSurfaceUnsupported {
                            surface: "installed component host",
                        },
                    )?;
                    let host = host.ok_or(AdmissionRefusal::WasmEngineOff)?;
                    // The component the verifier compared against the signed bytes travels
                    // open, with its signed digest, through admission into the runner: the
                    // install pathname is never reopened.
                    let artifact = artifact.ok_or_else(|| AdmissionRefusal::ClassBuild {
                        detail: "installed component has no verified held artifact".into(),
                    })?;
                    let launch = crate::spirit_session::manifest_launch_held(
                        host,
                        &gated,
                        &path,
                        path.parent().unwrap_or(std::path::Path::new(".")),
                        false,
                        artifact,
                    )
                    .map_err(|e| AdmissionRefusal::ClassBuild {
                        detail: e.to_string(),
                    })?;
                    let (core, obj) = session_deps
                        .supervisor
                        .prepare_spawned(&name, &gated.bundle())
                        .map_err(|e| AdmissionRefusal::ClassBuild {
                            detail: e.to_string(),
                        })?;
                    let admitted = crate::admission::admit_launched(
                        deps,
                        &gated,
                        obj,
                        boot_nonce,
                        crate::admission::StartPolicy::StartNow,
                        &mut |pid| core.bind_scheduler_pid(pid),
                        &disposition,
                    )
                    .await?;
                    let session_deps = session_deps.clone();
                    let id = name.clone();
                    let port = (shell || directed.is_some())
                        .then(|| crate::spirit_session::ShellPort::new(launch.turn_budget));
                    if let Some(port) = &port {
                        result
                            .ports
                            .insert(name.clone(), std::sync::Arc::clone(port));
                        // Story 22-4 — the door's directed tasks share the shell's one port.
                        if let Some(directed) = directed {
                            directed.register(
                                &name,
                                std::sync::Arc::new(PortRunner {
                                    port: std::sync::Arc::clone(port),
                                    name: name.clone(),
                                    iac: std::sync::Arc::clone(&session_deps.iac),
                                    runtime: tokio::runtime::Handle::current(),
                                }),
                            );
                        }
                    }
                    result.sessions.push(tokio::spawn(async move {
                        let ran = match port {
                            Some(port) => {
                                crate::spirit_session::run_admitted_shell_session(
                                    session_deps,
                                    admitted,
                                    core,
                                    launch,
                                    port,
                                )
                                .await
                            }
                            None => {
                                crate::spirit_session::run_admitted_session(
                                    session_deps,
                                    admitted,
                                    core,
                                    launch,
                                )
                                .await
                            }
                        };
                        if let Err(error) = ran {
                            let end = session_end(&error);
                            eprintln!("maos: installed spirit '{id}' session {end}: {error}");
                        }
                    }));
                    Ok(())
                }
            }
            .await;
            match admission {
                Ok(()) => {
                    result.settle(deps, &name, MemberOutcome::of(&disposition));
                    result.loaded.insert(name);
                }
                Err(refusal) => {
                    crate::admission::emit_structural_rejection(
                        deps.transparency_log,
                        &text,
                        &refusal,
                    );
                    eprintln!(
                        "maos: installed spirit '{name}' refused at boot: {} ({refusal})",
                        refusal.code()
                    );
                    // The list accepted it; boot's own steps after the list refused it.
                    result.settle(
                        deps,
                        &name,
                        MemberOutcome {
                            outcome: Outcome::Refused,
                            code: Some(refusal.code()),
                            warnings: disposition.warnings.clone(),
                        },
                    );
                    result.refusals.insert(name, refusal.code());
                }
            }
        }
        result
    }
    /// Keep a member's outcome and write its `launch.<name>:<outcome>` row (ids and codes only).
    fn settle(&mut self, deps: &AdmissionDeps<'_>, name: &str, outcome: MemberOutcome) {
        let payload = serde_json::json!({
            "member": name,
            "outcome": outcome.outcome.as_str(),
            "code": outcome.code,
            "warnings": outcome.warnings,
        });
        let _ = deps.transparency_log.insert_frame_event(
            maos_kernel_core::iac::transparency_log::FrameKind::TelemetryEvent,
            0,
            None,
            &format!("launch.{name}:{}", outcome.outcome.as_str()),
            payload.to_string().as_bytes(),
            maos_domain::invariants::i3::FrameOrigin::Kernel,
        );
        self.outcomes.insert(name.to_owned(), outcome);
    }
    /// The stable code that refused `name` at this boot, if it was refused.
    pub fn refusal_code(&self, name: &str) -> Option<&'static str> {
        self.refusals.get(name).copied()
    }
    /// Each member's outcome at this boot, by name: what the list judged, or the refusal a later
    /// boot step added.
    pub fn dispositions(&self) -> &BTreeMap<String, MemberOutcome> {
        &self.outcomes
    }
    /// `None` alone means the name was neither loaded nor refused at this boot. A dispatched
    /// turn returns the Spirit's own answer, or the typed reason it produced none.
    ///
    /// `assertion` is the verified assertion of the operator whose shell turn this is: it rides
    /// with the turn exactly as the door's ask carries its header assertion.
    pub fn dispatch(
        &self,
        name: &str,
        message: &str,
        iac: &maos_iac::adapter::IacBusAdapter,
        assertion: Option<&maos_control::Assertion>,
    ) -> Option<Result<String, String>> {
        if let Some(refusal) = self.refusals.get(name) {
            return Some(Err(format!(
                "maos: spirit '{name}' refused at boot: {refusal}"
            )));
        }
        if !self.loaded.contains(name) {
            return None;
        }
        #[cfg(feature = "wasm-host")]
        {
            Some(match self.ports.get(name) {
                Some(port) => Self::ask(port, name, message, iac, assertion),
                None => Err(format!("maos: spirit '{name}' has no shell turn port")),
            })
        }
        #[cfg(not(feature = "wasm-host"))]
        {
            let _ = (message, iac, assertion);
            Some(Err(format!(
                "maos: spirit '{name}' refused at boot: {}",
                AdmissionRefusal::WasmEngineOff.code()
            )))
        }
    }
    /// One shell turn: wait for the session's own readiness, queue the request, deliver its
    /// `TaskAssign`, and hold the routed answer until the matching clean turn completion.
    /// One absolute deadline, set once startup is done, bounds queueing through the reply.
    #[cfg(feature = "wasm-host")]
    fn ask(
        port: &std::sync::Arc<crate::spirit_session::ShellPort>,
        name: &str,
        message: &str,
        iac: &maos_iac::adapter::IacBusAdapter,
        assertion: Option<&maos_control::Assertion>,
    ) -> Result<String, String> {
        let runtime = tokio::runtime::Handle::current();
        tokio::task::block_in_place(|| {
            run_turn(
                port,
                name,
                ulid::Ulid::new().to_bytes(),
                message,
                None,
                crate::spirit_session::TurnAuthor::Human,
                iac,
                &runtime,
                assertion,
            )
        })
        .map_err(|failure| match failure {
            TurnFailure::Turn(error) => format!("spirit '{name}': {error}"),
            TurnFailure::DispatchRefused(error) => {
                format!("spirit '{name}' dispatch refused: {error}")
            }
        })
    }
    /// Stop every foreign run, so that a task waiting on one ends. The root calls it before it closes the egress
    /// the runs send through; calling it again does nothing.
    pub async fn stop_foreign(&self) {
        #[cfg(all(feature = "network", unix))]
        {
            // Fence all first: no run keeps sending while another is being torn down.
            for runner in &self.foreign {
                runner.fence();
            }
            let stops: Vec<_> = self
                .foreign
                .iter()
                .map(|runner| {
                    let runner = std::sync::Arc::clone(runner);
                    tokio::task::spawn_blocking(move || runner.stop())
                })
                .collect();
            for stop in stops {
                let _ = stop.await;
            }
        }
    }
    pub async fn join(self) {
        self.stop_foreign().await;
        #[cfg(feature = "wasm-host")]
        for session in self.sessions {
            let _ = session.await;
        }
    }
}

/// One accepted ACP member: a pid, then its run. A refused start leaves neither.
#[cfg(all(feature = "network", unix))]
async fn start_foreign(
    deps: &AdmissionDeps<'_>,
    host: &crate::foreign::boot::ForeignHost,
    artifact: crate::foreign::gate::ForeignLaunchArtifact,
    boot_nonce: u64,
) -> Result<std::sync::Arc<crate::foreign::boot::ForeignRunner>, (&'static str, String)> {
    let spirit = artifact.spirit_id.clone();
    // Every provider the run may reach must be one the Host can authenticate to.
    let unkeyed = host
        .unkeyed
        .iter()
        .find(|endpoint| artifact.egress.contains(endpoint));
    if let Some(endpoint) = unkeyed {
        return Err((
            CODE_FOREIGN_LAUNCH,
            format!("the Host holds no key for the declared provider {endpoint}"),
        ));
    }
    let tie = std::sync::Arc::<crate::foreign::stop::SpiritTie>::default();
    // From before there is a pid to unload until the start is over: an unload meanwhile waits for the outcome.
    let runs = std::sync::Arc::clone(&host.runs);
    let guard = runs.begin(std::sync::Arc::clone(&tie));
    let pid = crate::admission::admit_foreign(
        deps,
        &spirit,
        &artifact.version,
        boot_nonce,
        std::sync::Arc::clone(&tie),
    )
    .await
    .map_err(|refusal| {
        guard.settle(true);
        (refusal.code(), refusal.to_string())
    })?;
    guard.admitted(pid);
    // A budgeted member is booked under its own name. No grant binds a model to a foreign run, so its provider
    // calls are refused `budget_model_unbound` until one can.
    let metering = crate::egress::Metering {
        task_ref: None,
        models: Vec::new(),
        subject: (artifact.budget == crate::budget_gate::Standing::Budgeted)
            .then(|| spirit.clone()),
    };
    let host = host.clone();
    let started = tokio::task::spawn_blocking({
        let tie = std::sync::Arc::clone(&tie);
        move || {
            let runner = crate::foreign::boot::start(&host, artifact, pid, tie.clone(), metering)?;
            if tie.is_unloaded() {
                // The unload won: what had started is taken back and nothing is published.
                let gone = runner.control().stop("spirit_unloaded");
                runner.stop();
                return Err(crate::foreign::launch::taken_back(
                    gone,
                    crate::foreign::launch::unloaded(),
                ));
            }
            Ok(runner)
        }
    })
    .await;
    let withdrawal = crate::admission::withdrawal(deps, pid, &spirit);
    let refused = match started {
        Ok(Ok(runner)) => {
            guard.settle(true);
            // A run that ends by itself takes its pid along: what looks loaded can take a task.
            if let Some(ended) = runner.ended() {
                tokio::spawn(async move {
                    if ended.await.is_ok() {
                        withdrawal.await;
                    }
                });
            }
            return Ok(runner);
        }
        Ok(Err(refusal)) => {
            guard.settle(refusal.code != crate::foreign::launch::CODE_RESIDUE);
            (refusal.code, refusal.detail)
        }
        Err(error) => (CODE_FOREIGN_LAUNCH, error.to_string()),
    };
    withdrawal.await;
    Err(refused)
}

/// Journal the first refusal of a member the list refused, as boot journaled it before the list
/// existed: a failed verification and a failed pin write the vetter-key row naming the member
/// (the manifest is not yet trusted), every later gate writes the structural rejection of the
/// manifest, and a code the list added (no admission variant) writes the vetter-key row with the
/// manifest's version.
fn journal_first_refusal(
    deps: &AdmissionDeps<'_>,
    name: &str,
    evaluation: &Evaluation,
    first: &GateFailure,
) {
    use crate::launch_preflight::Gate;
    let tl = deps.transparency_log;
    match (first.gate, &first.refusal) {
        (Gate::VerifyInstalledLaunch, Some(refusal)) => {
            let detail = match refusal {
                AdmissionRefusal::Admission { detail }
                | AdmissionRefusal::WasmTransportUnsupported { detail } => detail.clone(),
                other => other.to_string(),
            };
            crate::admission::emit_vetter_key_event(
                tl,
                name,
                "unknown",
                false,
                "N/A",
                &format!("installed_package_invalid: {detail}"),
            );
        }
        (Gate::PublisherPin, Some(refusal)) => {
            crate::admission::emit_vetter_key_event(
                tl,
                name,
                "unknown",
                false,
                "N/A",
                &refusal.to_string(),
            );
        }
        (_, Some(refusal)) => {
            if let Some(text) = evaluation.manifest_toml() {
                crate::admission::emit_structural_rejection(tl, text, refusal);
            }
        }
        (_, None) => {
            let version = evaluation.launch.as_ref().map_or("unknown", |launch| {
                launch.gated.class_section.version.as_str()
            });
            crate::admission::emit_vetter_key_event(
                tl,
                name,
                version,
                false,
                "N/A",
                &format!("admission rejected: {}: {}", first.code, first.detail),
            );
        }
    }
}

/// Story 35.6 (AD-22, C-6) — the anchored publisher check, the one rule installed boot and the
/// `claim.hole4.publisher_pin` leg share: the verified package's publisher must be a key the
/// operator's pins file anchors for this Spirit. No entry refuses `installed_publisher_unanchored`,
/// a key outside the entry `installed_publisher_mismatch`. The registry-root ledger
/// (`installed-pins.json`) is not read: it sits beside the packages it would vouch for.
/// Journals nothing; boot writes the row from the list's first refusal (`journal_first_refusal`).
// maos-control: installed_publisher_pin
pub fn anchored_pin(
    name: &str,
    publisher: &[u8; 32],
    pins: &dyn maos_domain::publisher_trust::PublisherTrustPort,
) -> Result<(), AdmissionRefusal> {
    use maos_domain::publisher_trust::PinRefusal;
    crate::publisher_trust::check_publisher(name, publisher, pins).map_err(|why| match why {
        PinRefusal::Unanchored => AdmissionRefusal::InstalledPublisherUnanchored {
            detail: "no publisher key is anchored for this Spirit in the publisher pins file: add \
                     an entry for it to the file publisher_pins_file (MAOS_PUBLISHER_PINS_FILE) \
                     names, or set it if it is unset"
                .into(),
        },
        PinRefusal::Mismatch => AdmissionRefusal::InstalledPublisherMismatch {
            detail: "the package publisher is not among the keys anchored for this Spirit".into(),
        },
    })
}

/// An orderly supervisor stop (the shell left) is an end, not a refusal.
#[cfg(feature = "wasm-host")]
fn session_end(error: &crate::spirit_session::SessionError) -> &'static str {
    use crate::spirit_session::SessionError::Stopped;
    if matches!(error, Stopped) {
        "ended"
    } else {
        "refused"
    }
}

/// Why one turn produced no answer (Story 22-4): the typed port error, or the bus refusing the
/// request frame.
#[cfg(feature = "wasm-host")]
pub enum TurnFailure {
    Turn(crate::spirit_session::TurnError),
    DispatchRefused(String),
}

#[cfg(feature = "wasm-host")]
impl TurnFailure {
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Turn(error) => error.reason(),
            Self::DispatchRefused(_) => "dispatch_refused",
        }
    }
}

/// The one turn: wait for the session's readiness, queue `message` under the host-minted
/// `frame_id`, deliver its `TaskAssign` from the host pseudo-address (`HumanAuthored` for the
/// operator, `SpiritAuto` with the consented intent lineage for a peer, per `author`), and hold
/// the routed answer until the matching clean turn completion. Blocks; call it off the async
/// workers. The port's `serialize()` makes the shell REPL and the door take turns. `task_id` is the directed task this
/// turn serves (its reply route and its metadata-only audit rows follow from it); `None` is a shell turn.
#[cfg(feature = "wasm-host")]
pub fn run_turn(
    port: &std::sync::Arc<crate::spirit_session::ShellPort>,
    name: &str,
    frame_id: [u8; 16],
    message: &str,
    task_id: Option<&str>,
    author: crate::spirit_session::TurnAuthor,
    iac: &maos_iac::adapter::IacBusAdapter,
    runtime: &tokio::runtime::Handle,
    assertion: Option<&maos_control::Assertion>,
) -> Result<String, TurnFailure> {
    use crate::spirit_session::{TurnAuthor, TurnError};
    let _serial = port.serialize();
    let (pid, generation) = port.await_ready().map_err(TurnFailure::Turn)?;
    // The task's assertion governs the mints for this pid for exactly this turn's export
    // (Story 23-2, D-23-2-04 A), but it is the SESSION that gives it force: it is queued with
    // the request, takes effect when the session claims this exact frame and ends when that
    // export ends or aborts. Nothing here scopes it, so a turn already running or queued ahead
    // of this frame never sees it, and this caller's deadline cannot strip it from a guest that
    // is still working (`ShellPort::claim`, the session loop).
    let deadline = std::time::Instant::now() + port.turn_budget();
    let label = match task_id {
        Some(_) => maos_iac::adapter::mailbox::ReplyLabel::Task,
        None => maos_iac::adapter::mailbox::ReplyLabel::Shell,
    };
    let turn = port
        .arm_labelled(
            label, author, frame_id, name, pid, generation, deadline, assertion,
        )
        .map_err(TurnFailure::Turn)?;
    let frame = maos_domain::frame::IacFrame {
        frame_id,
        timestamp_ns: maos_kernel_core::capability::cap_tokens::monotonic_now_ns(),
        logical_clock: 0,
        from: maos_domain::frame::FrameAddress {
            spirit_id: maos_iac::adapter::mailbox::SHELL_REPLY_DESTINATION.into(),
            host_id: None,
            role: None,
        },
        to: smallvec::smallvec![maos_domain::frame::FrameAddress {
            spirit_id: name.into(),
            host_id: None,
            role: None
        }],
        kind: maos_spirit_abi::identity::FrameKind::TaskAssign,
        intent: maos_domain::invariants::i1::IntentClass::Standard,
        payload: maos_domain::frame::FramePayload::TaskAssign(
            maos_domain::frame::TaskAssignPayload {
                goal: message.to_owned(),
                scope: Vec::new(),
                success_criteria: match author {
                    TurnAuthor::Human => "Answer the operator's shell message",
                    TurnAuthor::Peer { .. } => "Answer the A2A peer's task",
                }
                .into(),
                posture_preferences: Default::default(),
                prior_distillate_ref: None,
            },
        ),
        auto_marker: author.origin(),
        consent_envelope: None,
        intent_lineage: author.lineage(),
    };
    let remaining = turn
        .deadline()
        .saturating_duration_since(std::time::Instant::now());
    // The timer is built inside the future: a pump thread has no ambient runtime until `block_on`.
    let delivery = task_id.map(|task_id| maos_iac::adapter::DirectedTaskDelivery {
        task_id: task_id.to_owned(),
        attempt_id: frame_id,
    });
    let delivered = runtime.block_on(async {
        tokio::time::timeout(remaining, async {
            match &delivery {
                Some(delivery) => iac.deliver_directed_task(frame, delivery).await,
                None => iac.deliver_typed(frame, 0, None).await,
            }
        })
        .await
    });
    let written = match delivered {
        Ok(Ok(logged)) => {
            logged.into_inner() == maos_iac::adapter::transparency_log::FrameRowWrite::Written
        }
        Ok(Err(error)) => return Err(TurnFailure::DispatchRefused(error.to_string())),
        Err(_) => return Err(TurnFailure::Turn(TurnError::DeadlineExceeded)),
    };
    let traced = delivery.as_ref().filter(|_| written).map(|delivery| {
        (
            delivery.task_id.as_str(),
            ulid::Ulid::from_bytes(delivery.attempt_id).to_string(),
        )
    });
    if let Some((task, attempt)) = &traced {
        maos_task_store::trace::global_task_event("assignment_row", task, attempt);
        maos_task_store::trace::global_task_event("mailbox_delivery", task, attempt);
    }
    // The assignment is delivered and the Spirit is working: the point of `runner.mid_turn`, and of the kill the
    // harness follows by expiring the segment that holds the assignment row.
    #[cfg(feature = "crash-points")]
    {
        crate::crash_points::kill_point(crate::crash_points::DISPATCH_AFTER_MARKER_THEN_EXPIRY);
        crate::crash_points::kill_point(crate::crash_points::RUNNER_MID_TURN);
    }
    let answer = turn.wait().map_err(TurnFailure::Turn)?;
    if let Some((task, attempt)) = &traced {
        maos_task_store::trace::global_task_event("reply_produced", task, attempt);
    }
    Ok(answer)
}

/// A loaded installed Spirit's door-task runner: one directed task is one [`run_turn`].
#[cfg(feature = "wasm-host")]
struct PortRunner {
    port: std::sync::Arc<crate::spirit_session::ShellPort>,
    name: String,
    iac: std::sync::Arc<maos_iac::adapter::IacBusAdapter>,
    runtime: tokio::runtime::Handle,
}

#[cfg(feature = "wasm-host")]
impl PortRunner {
    /// One directed task's turn, operator- or peer-authored. A peer's turn is a `SpiritAuto` `TaskAssign` with the
    /// literal consented intent as its lineage, from the Host pseudo-address; no assertion rides it, so its mints
    /// resolve the Host's own principal (Story 23-5, D-23-5-11 A).
    fn turn(
        &self,
        task_id: &str,
        frame_id: [u8; 16],
        text: &str,
        author: crate::spirit_session::TurnAuthor,
        assertion: Option<&maos_control::Assertion>,
    ) -> Result<String, crate::directed_task::RunFailure> {
        run_turn(
            &self.port,
            &self.name,
            frame_id,
            text,
            Some(task_id),
            author,
            &self.iac,
            &self.runtime,
            assertion,
        )
        .map_err(|failure| crate::directed_task::RunFailure {
            reason: failure.reason(),
            detail: match failure {
                TurnFailure::Turn(error) => error.to_string(),
                TurnFailure::DispatchRefused(error) => error,
            },
        })
    }
}

#[cfg(feature = "wasm-host")]
impl crate::directed_task::TaskRunner for PortRunner {
    /// A dispatch whose attempt id is the task id (the registry always calls [`Self::run_attempt`]).
    fn run(
        &self,
        task_id: [u8; 16],
        text: &str,
        assertion: Option<&maos_control::Assertion>,
    ) -> Result<String, crate::directed_task::RunFailure> {
        self.turn(
            &ulid::Ulid::from_bytes(task_id).to_string(),
            task_id,
            text,
            crate::spirit_session::TurnAuthor::Human,
            assertion,
        )
    }

    fn run_peer(
        &self,
        task_id: [u8; 16],
        text: &str,
        peer: &crate::directed_task::PeerTask<'_>,
    ) -> Result<String, crate::directed_task::RunFailure> {
        self.turn(
            &ulid::Ulid::from_bytes(task_id).to_string(),
            task_id,
            text,
            crate::spirit_session::TurnAuthor::Peer {
                intent: peer.intent,
            },
            None,
        )
    }

    fn run_attempt(
        &self,
        attempt: &crate::task_attempt::AttemptContext<'_>,
        text: &str,
        assertion: Option<&maos_control::Assertion>,
    ) -> Result<String, crate::directed_task::RunFailure> {
        self.turn(
            attempt.task_id,
            attempt.attempt_id,
            text,
            crate::spirit_session::TurnAuthor::Human,
            assertion,
        )
    }

    fn run_peer_attempt(
        &self,
        attempt: &crate::task_attempt::AttemptContext<'_>,
        text: &str,
        peer: &crate::directed_task::PeerTask<'_>,
    ) -> Result<String, crate::directed_task::RunFailure> {
        self.turn(
            attempt.task_id,
            attempt.attempt_id,
            text,
            crate::spirit_session::TurnAuthor::Peer {
                intent: peer.intent,
            },
            None,
        )
    }
}

#[cfg(all(test, feature = "wasm-host"))]
mod session_end_tests {
    use super::session_end;
    use crate::spirit_session::SessionError;

    #[test]
    fn only_a_supervisor_stop_is_not_a_refusal() {
        assert_eq!(session_end(&SessionError::Stopped), "ended");
        assert_eq!(session_end(&SessionError::UnexpectedEof), "refused");
        assert_eq!(session_end(&SessionError::Deadline("delivery")), "refused");
    }
}
