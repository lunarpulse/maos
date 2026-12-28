#![forbid(unsafe_code)]

//! Story 43.9 — the `claim.hole6.door_idempotency` and `claim.hole7.a2a_message_id` legs of
//! `maos verify --offline`.
//!
//! Each leg builds its own scratch kernel, log and task store and drives the production accept path:
//! hole 6 through the operator door ([`OperatorDoor`], admission included), hole 7 through the A2A
//! authority. A restart is the Host's objects dropped and built again over the same store and log. The
//! kills at every boundary are graded by the frozen task-crash suite on a `crash-points` build; the
//! shipped binary has no hooks.
//!
//! Evidence comes from the store's ledger (one row per committed task) and from the log, never from
//! the answer alone.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Condvar, Mutex};
use std::time::{Duration, Instant};

use maos_domain::invariants::Violation;
use maos_kernel_core::iac::transparency_log::FrameFilter;
use maos_task_store::{Clock, StoreConfig, TaskStore};

use crate::directed_task::{
    DirectedTasks, KernelTaskHost, PeerTask, RunFailure, TaskLimits, TaskRunner, TaskStoreState,
};
use crate::effective_settings::EffectiveSettings;
use crate::verify_exercises::{multi_thread, scratch, Harness, Measured, Produced, Unavailable};

const DOOR_SPIRIT: &str = "claim-intake";
const DAY_NS: i64 = 24 * 60 * 60 * 1_000_000_000;
const CONCURRENT: usize = 6;
const WAIT: Duration = Duration::from_secs(20);
/// The whole of one leg: a witness that deadlocks is reported, never waited for.
const LEG_DEADLINE: Duration = Duration::from_secs(120);

fn step<T, E: std::fmt::Display>(result: Result<T, E>, what: &str) -> Result<T, Unavailable> {
    result.map_err(|error| Unavailable(format!("{what}: {error}")))
}

/// The claim that did not hold ends the leg.
enum Stop {
    Broken(&'static str),
    Unmeasured(Unavailable),
}

impl From<Unavailable> for Stop {
    fn from(unavailable: Unavailable) -> Self {
        Self::Unmeasured(unavailable)
    }
}

fn holds(condition: bool, rule: &'static str) -> Result<(), Stop> {
    condition.then_some(()).ok_or(Stop::Broken(rule))
}

/// Run `witness` on a thread of its own, within [`LEG_DEADLINE`].
fn bounded(
    invariant: &'static str,
    base: &Path,
    witness: fn(&Path) -> Result<String, Stop>,
) -> Produced {
    let (done, outcome) = std::sync::mpsc::channel();
    let base = base.to_path_buf();
    std::thread::spawn(move || done.send(witness(&base)));
    let Ok(outcome) = outcome.recv_timeout(LEG_DEADLINE) else {
        return Err(Unavailable("the witness did not finish".to_owned()));
    };
    match outcome {
        Ok(evidence) => Ok(Measured {
            judged: Ok(()),
            evidence,
        }),
        Err(Stop::Broken(rule)) => Ok(Measured {
            judged: Err(Violation { invariant, rule }),
            evidence: rule.to_owned(),
        }),
        Err(Stop::Unmeasured(unavailable)) => Err(unavailable),
    }
}

/// The store's clock, moved by the leg to pass the replay window.
struct LegClock(AtomicI64);

impl Clock for LegClock {
    fn now_ns(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// Answers at once. While it holds its turns it waits to be let go (it answers) or cut off (the turn ends with no
/// answer, as a stopping Host's does).
#[derive(Default)]
struct Echo {
    holding: AtomicBool,
    cut_off: AtomicBool,
    runs: AtomicUsize,
    gate: Mutex<()>,
    wake: Condvar,
}

impl Echo {
    fn answer(&self) -> Result<String, RunFailure> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        let until = Instant::now() + WAIT;
        let mut gate = self.gate.lock().unwrap_or_else(|error| error.into_inner());
        while self.holding.load(Ordering::SeqCst) && Instant::now() < until {
            gate = self
                .wake
                .wait_timeout(gate, Duration::from_millis(100))
                .unwrap_or_else(|error| error.into_inner())
                .0;
        }
        if self.cut_off.load(Ordering::SeqCst) {
            return Err(RunFailure {
                reason: "session_ended",
                detail: "the witness Host stopped".to_owned(),
            });
        }
        Ok("answered".to_owned())
    }

    fn let_go(&self) {
        let _gate = self.gate.lock().unwrap_or_else(|error| error.into_inner());
        self.holding.store(false, Ordering::SeqCst);
        self.wake.notify_all();
    }
}

impl TaskRunner for Echo {
    fn run(
        &self,
        _task_id: [u8; 16],
        _text: &str,
        _assertion: Option<&maos_control::Assertion>,
    ) -> Result<String, RunFailure> {
        self.answer()
    }

    fn run_peer(
        &self,
        _task_id: [u8; 16],
        _text: &str,
        _peer: &PeerTask<'_>,
    ) -> Result<String, RunFailure> {
        self.answer()
    }
}

/// What outlives a restart: the kernel with its log, the clock, and the store's directory.
struct Bench {
    kernel: Harness,
    clock: Arc<LegClock>,
    runtime: tokio::runtime::Runtime,
    dir: PathBuf,
}

/// One life of the Host's task objects.
struct Life {
    store: Arc<TaskStore>,
    tasks: Arc<DirectedTasks>,
    runner: Arc<Echo>,
}

impl Drop for Life {
    /// A leg that ends early leaves no turn held and no pump waiting for work.
    fn drop(&mut self) {
        self.tasks.shutdown();
        self.runner.let_go();
    }
}

impl Bench {
    fn new(base: &Path, name: &str) -> Result<Self, Unavailable> {
        let dir = scratch(base, name)?;
        Ok(Self {
            kernel: Harness::new(dir.join("kernel"))?,
            clock: Arc::new(LegClock(AtomicI64::new(1_000 * DAY_NS))),
            runtime: multi_thread()?,
            dir,
        })
    }

    fn store_at(&self, dir: &Path) -> Result<TaskStore, maos_task_store::StoreError> {
        let kms = maos_secrets::LocalMasterKeyKms::from_master_key(&[0x43; 32])
            .map_err(|error| maos_task_store::StoreError::SealUnavailable(error.to_string()))?;
        TaskStore::open(
            StoreConfig::new(dir),
            Some(maos_task_store::SealKeys::new(
                Arc::new(kms),
                crate::crypto_provider::ring_provider(),
                "verify:scratch",
            )),
            Arc::clone(&self.clock) as Arc<dyn Clock>,
        )
    }

    fn registry(&self, state: TaskStoreState) -> Arc<DirectedTasks> {
        DirectedTasks::new(
            KernelTaskHost::new(
                Arc::clone(&self.kernel.scheduler),
                Arc::clone(&self.kernel.capability),
                Arc::clone(&self.kernel.halt_registry),
                Arc::clone(&self.kernel.transparency_log),
            ),
            state,
            TaskLimits {
                orphan_grace: Duration::ZERO,
                ..TaskLimits::default()
            },
        )
    }

    /// Load and start the witness Spirit `name`: a task for a Spirit that is not loaded never runs.
    fn start_spirit(&self, name: &str) -> Result<(), Unavailable> {
        self.runtime.block_on(async {
            let pid = step(
                self.kernel
                    .scheduler
                    .load(
                        name,
                        Default::default(),
                        crate::verify_exercises::WitnessSpirit,
                        0x4309,
                    )
                    .await,
                "load the witness Spirit",
            )?;
            step(
                self.kernel.scheduler.start(pid).await,
                "start the witness Spirit",
            )
        })
    }

    /// Start a life as a boot does: open, recover, register the runners.
    fn boot(&self, spirits: &[&str]) -> Result<Life, Unavailable> {
        let store = Arc::new(step(
            self.store_at(&self.dir.join("tasks")),
            "open the store",
        )?);
        let tasks = self.registry(TaskStoreState::Open(Arc::clone(&store)));
        step(tasks.recover(&Default::default(), true), "recover")?;
        let runner = Arc::new(Echo::default());
        for spirit in spirits {
            tasks.register(spirit, Arc::clone(&runner) as Arc<dyn TaskRunner>);
        }
        tasks.boot_complete(false);
        Ok(Life {
            store,
            tasks,
            runner,
        })
    }

    /// Stop a life and wait until nothing holds its store: a door command may still be finishing after its answer
    /// was delivered, and the next life must be able to open the store.
    fn end(&self, life: Life) -> Result<(), Unavailable> {
        life.runner.let_go();
        self.runtime.block_on(Arc::clone(&life.tasks).stop());
        let store = Arc::clone(&life.store);
        drop(life);
        let until = Instant::now() + WAIT;
        while Arc::strong_count(&store) > 1 {
            if Instant::now() >= until {
                return Err(Unavailable(
                    "a stopped witness Host still holds its store".to_owned(),
                ));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }

    /// Stop a life while it holds a turn: the task stays unfinished in the store, as after a killed Host.
    fn cut(&self, life: Life) -> Result<(), Unavailable> {
        life.tasks.shutdown();
        life.runner.cut_off.store(true, Ordering::SeqCst);
        self.end(life)
    }

    /// Wait until the held runner has taken a turn.
    fn turn_taken(&self, life: &Life, runs: usize) -> Result<(), Unavailable> {
        let until = Instant::now() + WAIT;
        while life.runner.runs.load(Ordering::SeqCst) < runs {
            if Instant::now() >= until {
                return Err(Unavailable("a witness turn never started".to_owned()));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }

    /// The acceptance rows of every task.
    fn all_accepted_rows(&self) -> Result<usize, Unavailable> {
        self.rows(|intent, _| intent.starts_with("task.") && intent.ends_with(":accepted"))
    }

    /// How many tasks the store ever committed.
    fn committed(&self, life: &Life) -> Result<usize, Unavailable> {
        let pruned = step(life.store.pruned_ledger_rows(), "read the ledger summary")?;
        Ok(step(life.store.ledger(), "read the ledger")?.len()
            + usize::try_from(pruned).unwrap_or(usize::MAX))
    }

    /// The `task.*` acceptance rows of the log, and the rows that name `operation` in a door receipt.
    fn rows(&self, wanted: impl Fn(&str, &[u8]) -> bool) -> Result<usize, Unavailable> {
        let rows = step(
            self.kernel
                .transparency_log
                .query_frames(FrameFilter::default()),
            "read the log",
        )?;
        Ok(rows
            .iter()
            .filter(|row| wanted(&row.intent, &row.payload_redacted))
            .count())
    }

    fn accepted_rows(&self, task_id: &str) -> Result<usize, Unavailable> {
        let intent = format!("task.{task_id}:accepted");
        self.rows(|found, _| found == intent)
    }

    /// Wait until the task the store holds has run to completion and its end is logged.
    fn ended(&self, life: &Life, task_id: &str) -> Result<(), Unavailable> {
        let until = Instant::now() + WAIT;
        loop {
            let view = step(life.store.task(task_id), "read the task")?;
            if let Some(view) = view.filter(|view| view.state.is_terminal() && view.terminal_logged)
            {
                return if view.state == maos_task_store::StoredState::Completed {
                    Ok(())
                } else {
                    Err(Unavailable(format!(
                        "a witness task ended {}, not completed",
                        view.state.as_str()
                    )))
                };
            }
            if Instant::now() >= until {
                return Err(Unavailable("a witness task did not end".to_owned()));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

// ─── hole 6: the operator door ─────────────────────────────────────────────────────────────────

mod door {
    use super::*;
    use crate::operator_door::{
        BinPrivateOps, DoorProbe, DoorUninstall, OperatorDoor, UninstallOutcome, UpgradeFailure,
        UpgradeVetting,
    };
    use maos_control::{OperatorCommand, OperatorOutcome, SubmitOutcome};
    use maos_domain::ports::{BearerAdmission, OperatorPrincipal};

    const UNREACHED: &str = "the hole 6 witness asks only";

    /// The leg submits `ask` and nothing else: every private operation refuses.
    struct NoBinOps;

    #[async_trait::async_trait]
    impl BinPrivateOps for NoBinOps {
        async fn append_lifecycle_journal(
            &self,
            _event: maos_domain::invariants::i10::LifecycleEvent,
            _spirit_id: &str,
        ) -> Result<PathBuf, String> {
            Err(UNREACHED.to_owned())
        }

        async fn run_uninstall_cascade(&self, _: &str, _: DoorUninstall) -> UninstallOutcome {
            UninstallOutcome {
                body: serde_json::Value::Null,
                terminal_code: 1,
            }
        }

        async fn enforce_vetted_upgrade_precondition(
            &self,
            _: &str,
            _: &Path,
            _: UpgradeVetting<'_>,
        ) -> Result<(), String> {
            Err(UNREACHED.to_owned())
        }

        async fn upgrade_with_plan_guard(
            &self,
            _: &str,
            _: &Path,
            _: &Path,
            _: maos_kernel_core::lifecycle::UpgradePolicy,
            _: UpgradeVetting<'_>,
        ) -> Result<serde_json::Value, UpgradeFailure> {
            Err(UpgradeFailure {
                code: "upgrade_unavailable",
                detail: UNREACHED.to_owned(),
                invalid: false,
                conflict: true,
            })
        }

        async fn create_migration_plan(
            &self,
            _: &str,
            _: &str,
            _: &Path,
            _: &[String],
        ) -> Result<serde_json::Value, String> {
            Err(UNREACHED.to_owned())
        }

        #[cfg(feature = "network")]
        async fn load_spirit(
            &self,
            _: &Path,
            _: Option<Arc<String>>,
        ) -> Result<crate::admission::Admitted, crate::admission::AdmissionRefusal> {
            Err(crate::admission::AdmissionRefusal::ClassBuild {
                detail: UNREACHED.into(),
            })
        }

        #[cfg(feature = "network")]
        fn admitted_manifest(&self, _: &str) -> Option<Arc<String>> {
            None
        }

        #[cfg(feature = "network")]
        fn record_upgraded_manifest(&self, _: &str, _: &str) {}

        #[cfg(feature = "network")]
        fn migration_plan_pending(&self, _: &str) -> bool {
            false
        }
    }

    /// The completion row of the next operation cannot be written.
    #[derive(Default)]
    struct LoseReceipt(AtomicBool);

    impl DoorProbe for LoseReceipt {
        fn completion_append(&self, _operation_id: &str) -> Result<(), String> {
            if self.0.swap(false, Ordering::SeqCst) {
                return Err("the witness loses this receipt".to_owned());
            }
            Ok(())
        }
    }

    struct Door {
        door: Arc<OperatorDoor>,
        lose: Arc<LoseReceipt>,
    }

    fn open_door(bench: &Bench, life: &Life) -> Result<Door, Unavailable> {
        let kernel = &bench.kernel;
        let telemetry = Arc::new(maos_kernel_core::telemetry::iac_rt::IacRtMetrics::new());
        let mailbox = Arc::new(maos_kernel_core::iac::Mailbox::new(Arc::clone(&telemetry)));
        let door = Arc::new(OperatorDoor::new(
            Arc::clone(&kernel.scheduler),
            Arc::clone(&kernel.policy),
            Arc::clone(&kernel.halt_registry),
            Arc::new(maos_kernel_core::halt::OutputMarkerRegistry::new()),
            Arc::new(maos_orchestrator_buffer::OrchestratorBufferRegistry::new()),
            Arc::new(maos_kernel_core::revocation::RevocationApplier::new(
                kernel.scheduler.scbs(),
                Arc::clone(&kernel.capability),
                Arc::clone(&kernel.scheduler),
                Arc::clone(&kernel.iac),
                Arc::clone(&kernel.halt_registry),
                Arc::clone(&kernel.transparency_log),
                Arc::clone(&kernel.journal),
                Arc::clone(&telemetry),
            )),
            Arc::new(maos_kernel_core::hot_swap::HotSwapCoordinator::new(
                kernel.scheduler.scbs(),
                Arc::clone(&kernel.journal),
                Arc::clone(&kernel.transparency_log),
                Arc::clone(&kernel.halt_registry),
                Arc::clone(&kernel.capability),
                Arc::clone(&kernel.iac),
                Arc::new(
                    maos_kernel_core::scheduler::hook_dispatch::HookDispatcher::new(
                        Arc::clone(&kernel.transparency_log),
                        Arc::clone(&telemetry),
                    ),
                ),
                telemetry,
                bench.dir.join("door-archive"),
            )),
            Arc::clone(&kernel.capability),
            Arc::clone(&kernel.memory),
            Arc::new(
                maos_kernel_core::capability::working_memory::orchestrator::WorkingMemoryOrchestrator::new(
                    Arc::clone(&kernel.capability),
                    Arc::clone(&kernel.halt_registry),
                ),
            ),
            mailbox,
            Arc::new(maos_director_surface::notification::NotificationDispatcher::new()),
            Arc::clone(&kernel.transparency_log),
            crate::crypto_provider::ring_provider(),
            None,
            0x43_09,
            bench.runtime.handle().clone(),
            Arc::new(NoBinOps),
            crate::operator_door::SuccessorManifestSlot::default(),
        ));
        let policy = Arc::new(maos_pdp::OperatorPolicy::new());
        step(
            policy.load_policy("permit(principal, action, resource);"),
            "operator policy",
        )?;
        door.set_operator_admission(Arc::new(step(
            crate::operator_wiring::OperatorAdmission::new(
                Arc::new(crate::operator_wiring::SsoOff),
                policy,
                Vec::new(),
            ),
            "operator admission",
        )?));
        door.set_directed_tasks(Arc::clone(&life.tasks));
        let lose = Arc::new(LoseReceipt::default());
        door.set_probe(Arc::clone(&lose) as Arc<dyn DoorProbe>);
        Ok(Door { door, lose })
    }

    /// What an ask was answered: the body, or the typed code.
    fn ask(door: &Door, text: &str, key: &str) -> Result<serde_json::Value, String> {
        let principal =
            OperatorPrincipal::single_bearer(BearerAdmission::after_constant_time_match());
        let command = OperatorCommand::Ask {
            spirit_id: DOOR_SPIRIT.to_owned(),
            text: text.to_owned(),
            idempotency_key: Some(key.to_owned()),
            assertion: None,
        };
        match maos_control::submit_and_wait(door.door.as_ref(), &principal, command) {
            SubmitOutcome::Completed(OperatorOutcome::Completed(body)) => Ok(body),
            SubmitOutcome::Completed(
                OperatorOutcome::Conflict { code, .. }
                | OperatorOutcome::Failed { code, .. }
                | OperatorOutcome::Invalid { code, .. }
                | OperatorOutcome::NotFound { code, .. },
            ) => Err(code),
            other => Err(format!("{other:?}")),
        }
    }

    /// An ask repeated while another request of the same key is still writing its receipt.
    fn ask_settled(door: &Door, text: &str, key: &str) -> Result<serde_json::Value, String> {
        let until = Instant::now() + WAIT;
        loop {
            match ask(door, text, key) {
                Err(code) if code == "ask_receipt_pending" && Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                answer => return answer,
            }
        }
    }

    fn field<'a>(body: &'a serde_json::Value, name: &str) -> &'a str {
        body[name].as_str().unwrap_or_default()
    }

    fn witness(base: &Path) -> Result<String, Stop> {
        let bench = Bench::new(base, "hole6")?;
        bench.start_spirit(DOOR_SPIRIT)?;

        // Concurrent identical asks: one task, one operation.
        let life = bench.boot(&[DOOR_SPIRIT])?;
        let door = open_door(&bench, &life)?;
        let together = Barrier::new(CONCURRENT);
        let answers: Vec<_> = std::thread::scope(|scope| {
            let asking: Vec<_> = (0..CONCURRENT)
                .map(|_| {
                    scope.spawn(|| {
                        together.wait();
                        ask_settled(&door, "one", "concurrent")
                    })
                })
                .collect();
            asking
                .into_iter()
                .filter_map(|thread| thread.join().ok())
                .collect()
        });
        let answers: Vec<_> = answers
            .into_iter()
            .collect::<Result<_, _>>()
            .map_err(|_| Stop::Broken("a concurrent identical ask was refused"))?;
        holds(
            bench.committed(&life)? == 1,
            "concurrent identical asks committed more than one task",
        )?;
        let first = answers
            .iter()
            .find(|body| body["replayed"] == false)
            .ok_or(Stop::Broken("no ask of the key was the first"))?
            .clone();
        let task_id = field(&first, "task_id").to_owned();
        let operation = field(&first, "operation_id").to_owned();
        holds(
            answers.len() == CONCURRENT
                && !operation.is_empty()
                && answers.iter().all(|body| {
                    field(body, "task_id") == task_id && field(body, "operation_id") == operation
                }),
            "concurrent identical asks were not answered with one task and one operation",
        )?;
        holds(
            bench.accepted_rows(&task_id)? == 1,
            "the task does not have exactly one acceptance row",
        )?;

        // A changed request under the key is a conflict, never a replay.
        holds(
            ask(&door, "two", "concurrent") == Err("key_conflict".to_owned()),
            "a changed request under a known key was not refused as a conflict",
        )?;
        holds(
            bench.committed(&life)? == 1,
            "a changed request committed a task",
        )?;

        // After a restart the key still names its task.
        bench.ended(&life, &task_id)?;
        drop(door);
        bench.end(life)?;
        let life = bench.boot(&[DOOR_SPIRIT])?;
        let door = open_door(&bench, &life)?;
        let after = ask(&door, "one", "concurrent")
            .map_err(|_| Stop::Broken("a retry after a restart was refused"))?;
        holds(
            field(&after, "task_id") == task_id
                && field(&after, "operation_id") == operation
                && bench.committed(&life)? == 1,
            "a retry after a restart did not return the original task",
        )?;
        holds(
            after["replay_until_ns"].as_u64().is_some(),
            "the replay window is not in the answer of an ended task",
        )?;

        // The completion row is lost and the Host restarts before the client retries.
        door.lose.0.store(true, Ordering::SeqCst);
        holds(
            ask(&door, "three", "lost").is_err(),
            "an ask whose receipt could not be written was answered as done",
        )?;
        holds(
            bench.committed(&life)? == 2,
            "the ask with the lost receipt did not commit one task",
        )?;
        let lost = step(life.store.ledger(), "read the ledger")?[1]
            .task_id
            .clone();
        // The operation that committed it, as the store holds it: the retry must name this one.
        let original = step(life.store.task(&lost), "read the task")?
            .map(|view| view.operation_id)
            .unwrap_or_default();
        holds(
            !original.is_empty(),
            "the committed task names no operation",
        )?;
        bench.ended(&life, &lost)?;
        drop(door);
        bench.end(life)?;
        let life = bench.boot(&[DOOR_SPIRIT])?;
        let door = open_door(&bench, &life)?;
        let retried = ask(&door, "three", "lost")
            .map_err(|_| Stop::Broken("the retry of an ask with a lost receipt was refused"))?;
        holds(
            field(&retried, "task_id") == lost
                && field(&retried, "operation_id") == original
                && bench.committed(&life)? == 2,
            "the retry of an ask with a lost receipt did not return the original task",
        )?;
        holds(
            bench.rows(|intent, payload| {
                intent.starts_with("operator.ask.")
                    && std::str::from_utf8(payload).is_ok_and(|text| text.contains(&original))
            })? >= 1,
            "no receipt names the original operation",
        )?;

        // Inside the window the key replays, live or ended; past the post-terminal window it is new.
        life.runner.holding.store(true, Ordering::SeqCst);
        let live = ask(&door, "four", "live").map_err(|_| Stop::Broken("an ask was refused"))?;
        bench.clock.0.fetch_add(30 * DAY_NS, Ordering::SeqCst);
        let still = ask(&door, "four", "live")
            .map_err(|_| Stop::Broken("a retry for a live task was refused"))?;
        holds(
            field(&still, "task_id") == field(&live, "task_id") && bench.committed(&life)? == 3,
            "the key of a live task expired",
        )?;
        life.runner.let_go();
        let live_id = field(&live, "task_id").to_owned();
        bench.ended(&life, &live_id)?;
        let inside = ask(&door, "four", "live")
            .map_err(|_| Stop::Broken("a retry inside the window was refused"))?;
        holds(
            field(&inside, "task_id") == live_id,
            "a retry inside the window did not return the original task",
        )?;
        bench.clock.0.fetch_add(6 * DAY_NS, Ordering::SeqCst);
        let sixth_day = ask(&door, "four", "live")
            .map_err(|_| Stop::Broken("a retry inside the window was refused"))?;
        holds(
            field(&sixth_day, "task_id") == live_id,
            "a key expired before the published window",
        )?;
        bench.clock.0.fetch_add(2 * DAY_NS, Ordering::SeqCst);
        let past = ask(&door, "four", "live")
            .map_err(|_| Stop::Broken("a retry past the window was refused"))?;
        holds(
            field(&past, "task_id") != live_id && past["replayed"] == false,
            "a key past its window was not a new request",
        )?;
        // The Host stops while a turn runs; the key still names that unfinished task afterwards.
        let past_id = field(&past, "task_id").to_owned();
        bench.ended(&life, &past_id)?;
        life.runner.holding.store(true, Ordering::SeqCst);
        let runs = life.runner.runs.load(Ordering::SeqCst);
        let running =
            ask(&door, "six", "running").map_err(|_| Stop::Broken("an ask was refused"))?;
        bench.turn_taken(&life, runs + 1)?;
        let total = bench.committed(&life)?;
        drop(door);
        bench.cut(life)?;
        let life = bench.boot(&[DOOR_SPIRIT])?;
        let door = open_door(&bench, &life)?;
        let again = ask(&door, "six", "running")
            .map_err(|_| Stop::Broken("a retry for a cut-off task was refused"))?;
        holds(
            field(&again, "task_id") == field(&running, "task_id")
                && bench.committed(&life)? == total,
            "a retry after a Host stopped mid turn did not return the original task",
        )?;
        drop(door);
        bench.end(life)?;

        // A store that cannot be read refuses, journals no acceptance and runs nothing. The store is made first, so
        // only its database is unreadable: not a missing file and not the directory's mode.
        let broken = bench.dir.join("unreadable");
        drop(step(bench.store_at(&broken), "make the store to break")?);
        for suffix in ["-wal", "-shm"] {
            let _ =
                std::fs::remove_file(broken.join(format!("{}{suffix}", maos_task_store::DB_FILE)));
        }
        step(
            std::fs::write(broken.join(maos_task_store::DB_FILE), b"not a database"),
            "break the store",
        )?;
        let refusal = bench
            .store_at(&broken)
            .err()
            .ok_or(Stop::Broken("an unreadable store was opened"))?;
        let refused = Life {
            store: Arc::new(step(bench.store_at(&bench.dir.join("tasks")), "reopen")?),
            tasks: bench.registry(TaskStoreState::Refused(refusal)),
            runner: Arc::new(Echo::default()),
        };
        refused.tasks.register(
            DOOR_SPIRIT,
            Arc::clone(&refused.runner) as Arc<dyn TaskRunner>,
        );
        let door = open_door(&bench, &refused)?;
        let accepted_before = bench.all_accepted_rows()?;
        holds(
            ask(&door, "five", "unreadable").is_err_and(|code| code.starts_with("task_")),
            "an ask over an unreadable store was not refused by the store",
        )?;
        std::thread::sleep(Duration::from_millis(100));
        holds(
            bench.all_accepted_rows()? == accepted_before
                && refused.runner.runs.load(Ordering::SeqCst) == 0,
            "an ask over an unreadable store was accepted or run",
        )?;
        drop(door);
        bench.end(refused)?;

        Ok(format!(
            "{CONCURRENT} concurrent asks = 1 task, 1 operation, 1 acceptance row; changed text = key_conflict; \
             after restart = same task; lost receipt + restart = same task, receipt names the original \
             operation; live key held 30 days; ended key held six days, new past the window; restart mid turn = same \
             task; unreadable store refused; {total} tasks committed in all"
        ))
    }

    pub(super) fn hole6(base: &Path) -> Produced {
        bounded("hole 6", base, witness)
    }
}

/// C-2 `claim.hole6.door_idempotency`.
// maos-control: task_idempotency
pub fn hole6(base: &Path, _: &EffectiveSettings) -> Produced {
    door::hole6(base)
}

// ─── hole 7: the A2A authority ─────────────────────────────────────────────────────────────────

#[cfg(feature = "network")]
mod peer {
    use super::*;
    use crate::a2a_authority::A2aAuthority;
    use crate::directed_task::AcceptError;
    use crate::host_a2a::A2aHostConfig;
    use maos_a2a_core::cohort::ConsentRuptureSink;

    const ONE: &str = "claim-peer-one";
    const TWO: &str = "claim-peer-two";
    const SEND: &str = "a2a-task:send";
    const HOST_FILE: &str = r#"
[host.a2a]
bind = "127.0.0.1:7643"
public_url = "https://claim.invalid"
tls_cert = "cert.pem"
tls_key = "key.pem"

[[host.a2a.expose]]
spirit = "claim-peer-one"
alias = "one"

[[host.a2a.expose]]
spirit = "claim-peer-two"
alias = "two"

[[host.a2a.peer]]
name = "acme"
issuer = "https://acme.invalid"
subject = "agent-1"
intents = { one = ["a2a-task:send"], two = ["a2a-task:send"] }

[[host.a2a.peer]]
name = "rival"
issuer = "https://rival.invalid"
subject = "agent-2"
intents = { one = ["a2a-task:send"] }
"#;

    struct Ruptures;

    impl ConsentRuptureSink for Ruptures {
        fn append(&self, _frame: &maos_domain::frame::IacFrame) -> Result<(), String> {
            Ok(())
        }
    }

    struct Front {
        authority: A2aAuthority,
    }

    fn front(bench: &Bench, life: &Life) -> Result<Front, Unavailable> {
        for name in ["cert.pem", "key.pem"] {
            step(std::fs::write(bench.dir.join(name), b"x"), "scratch file")?;
        }
        // The table's own validator, not the whole Host file loader: a build without online adapters refuses a
        // file that opens a listener, and this leg opens none.
        let table = step(toml::from_str::<toml::Value>(HOST_FILE), "scratch table")?
            .get("host")
            .and_then(|host| host.get("a2a"))
            .cloned()
            .ok_or_else(|| Unavailable("the scratch table is missing".to_owned()))?;
        let a2a = A2aHostConfig::admit(table, &bench.dir)
            .map_err(|_| Unavailable("the scratch A2A table was refused".to_owned()))?;
        Ok(Front {
            authority: bench.runtime.block_on(A2aAuthority::new(
                Arc::new(a2a),
                Arc::clone(&life.tasks),
                Arc::new(Ruptures),
            )),
        })
    }

    /// One `SendMessage`: consent, then the accept, then the release the listener performs.
    fn send(
        bench: &Bench,
        life: &Life,
        front: &Front,
        peer: &str,
        alias: &str,
        text: &str,
        message: &str,
    ) -> Result<Result<String, AcceptError>, Stop> {
        let auth = bench
            .runtime
            .block_on(front.authority.authorize(peer, alias, SEND))
            .map_err(|_| Stop::Broken("a granted peer was refused consent"))?;
        let accepted = front
            .authority
            .send_message(&auth, text, Some(message))
            .map_err(|_| Stop::Broken("a granted peer was refused its send"))?;
        Ok(accepted.map(|accepted| {
            life.tasks.release(&accepted.task_id);
            accepted.task_id
        }))
    }

    fn witness(base: &Path) -> Result<String, Stop> {
        let bench = Bench::new(base, "hole7")?;
        bench.start_spirit(ONE)?;
        bench.start_spirit(TWO)?;
        let life = bench.boot(&[ONE, TWO])?;
        let open = front(&bench, &life)?;

        // Concurrent sends of one messageId: one task.
        let together = Barrier::new(CONCURRENT);
        let ids: Vec<_> = std::thread::scope(|scope| {
            let sending: Vec<_> = (0..CONCURRENT)
                .map(|_| {
                    scope.spawn(|| {
                        together.wait();
                        send(&bench, &life, &open, "acme", "one", "one", "m-1")
                    })
                })
                .collect();
            sending
                .into_iter()
                .filter_map(|thread| thread.join().ok())
                .collect()
        });
        holds(ids.len() == CONCURRENT, "a concurrent send did not return")?;
        let mut tasks = Vec::new();
        for answer in ids {
            tasks.push(
                answer?.map_err(|_| Stop::Broken("a concurrent identical send was refused"))?,
            );
        }
        holds(
            bench.committed(&life)? == 1,
            "concurrent sends of one messageId committed more than one task",
        )?;
        let task = tasks[0].clone();
        holds(
            tasks.iter().all(|other| *other == task),
            "concurrent sends of one messageId got different tasks",
        )?;
        holds(
            bench.accepted_rows(&task)? == 1,
            "the task does not have exactly one acceptance row",
        )?;

        // Changed content under a known messageId is the peer's mistake.
        holds(
            send(&bench, &life, &open, "acme", "one", "two", "m-1")? == Err(AcceptError::Conflict),
            "changed content under a known messageId was not a conflict",
        )?;
        #[cfg(feature = "online-adapters")]
        holds(
            matches!(
                crate::a2a_listener::accept_error(&AcceptError::Conflict),
                maos_a2a_http::A2aError::InvalidParams
            ),
            "the conflict is not answered InvalidParams",
        )?;
        holds(
            bench.committed(&life)? == 1,
            "changed content committed a task",
        )?;

        // After a restart the messageId still names its task.
        bench.ended(&life, &task)?;
        drop(open);
        bench.end(life)?;
        let life = bench.boot(&[ONE, TWO])?;
        let open = front(&bench, &life)?;
        holds(
            send(&bench, &life, &open, "acme", "one", "one", "m-1")? == Ok(task.clone())
                && bench.committed(&life)? == 1,
            "a repeated messageId after a restart did not return the original task",
        )?;

        // Another peer, or another Spirit, is another scope.
        let other_peer = send(&bench, &life, &open, "rival", "one", "one", "m-1")?
            .map_err(|_| Stop::Broken("another peer's messageId was refused"))?;
        let other_spirit = send(&bench, &life, &open, "acme", "two", "one", "m-1")?
            .map_err(|_| Stop::Broken("the same messageId to another Spirit was refused"))?;
        holds(
            other_peer != task && other_spirit != task && other_peer != other_spirit,
            "two scopes shared a task",
        )?;
        holds(
            bench.committed(&life)? == 3,
            "three scopes are not three tasks",
        )?;

        // Consent is unchanged, and a peer task carries no assertion.
        holds(
            bench
                .runtime
                .block_on(open.authority.authorize("rival", "two", SEND))
                .is_err(),
            "a peer with no grant on the alias passed consent",
        )?;
        for id in [&task, &other_peer, &other_spirit] {
            let view = step(life.store.task(id), "read the task")?;
            holds(
                view.is_some_and(|view| !view.requires_assertion),
                "a peer task is marked as carrying an assertion",
            )?;
        }

        // Past the post-terminal window the messageId is a new request.
        bench.ended(&life, &task)?;
        bench.clock.0.fetch_add(6 * DAY_NS, Ordering::SeqCst);
        holds(
            send(&bench, &life, &open, "acme", "one", "one", "m-1")? == Ok(task.clone()),
            "a messageId expired before the published window",
        )?;
        bench.clock.0.fetch_add(2 * DAY_NS, Ordering::SeqCst);
        let past = send(&bench, &life, &open, "acme", "one", "one", "m-1")?
            .map_err(|_| Stop::Broken("a messageId past the window was refused"))?;
        holds(
            past != task,
            "a messageId past its window was not a new request",
        )?;
        // The Host stops while a peer's turn runs; its messageId still names that unfinished task.
        bench.ended(&life, &past)?;
        life.runner.holding.store(true, Ordering::SeqCst);
        let runs = life.runner.runs.load(Ordering::SeqCst);
        let running = send(&bench, &life, &open, "acme", "one", "held", "m-2")?
            .map_err(|_| Stop::Broken("a granted peer was refused its send"))?;
        bench.turn_taken(&life, runs + 1)?;
        let total = bench.committed(&life)?;
        drop(open);
        bench.cut(life)?;
        let life = bench.boot(&[ONE, TWO])?;
        let open = front(&bench, &life)?;
        holds(
            send(&bench, &life, &open, "acme", "one", "held", "m-2")? == Ok(running)
                && bench.committed(&life)? == total,
            "a repeated messageId after a Host stopped mid turn did not return the original task",
        )?;
        drop(open);
        bench.end(life)?;

        let mismatch = if cfg!(feature = "online-adapters") {
            "InvalidParams"
        } else {
            "a conflict (this build has no A2A listener to answer it)"
        };
        Ok(format!(
            "{CONCURRENT} concurrent sends of one messageId = 1 task, 1 acceptance row; changed content = \
             {mismatch}; after restart, finished or mid turn = same task; another peer and another Spirit = their own tasks; \
             ungranted peer refused; no assertion on a peer task; new request past the window; {total} tasks \
             committed in all"
        ))
    }

    pub(super) fn hole7(base: &Path) -> Produced {
        bounded("hole 7", base, witness)
    }
}

/// C-2 `claim.hole7.a2a_message_id`.
// maos-control: task_idempotency
#[cfg(feature = "network")]
pub fn hole7(base: &Path, _: &EffectiveSettings) -> Produced {
    peer::hole7(base)
}

/// Without the Host file loader there is no peer table to admit a request with: no evidence.
#[cfg(not(feature = "network"))]
pub fn hole7(_: &Path, _: &EffectiveSettings) -> Produced {
    Err(Unavailable(
        "no evidence: this build has no Host file loader and no A2A authority".to_owned(),
    ))
}
