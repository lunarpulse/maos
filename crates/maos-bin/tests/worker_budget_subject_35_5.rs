#![cfg(all(unix, feature = "network"))]
#![forbid(unsafe_code)]

//! Story 35.5 (AD-19, AD-20) — a Worker's budget subject is bound by the daemon at spawn, never by
//! the request: the class name reaches `EgressHandle::spawn`, the controller is bound once per
//! root, and a budgeted Worker with no controller never starts. Driven through the production
//! `EgressHandle` over a durable ledger with a loopback provider; what is asserted is what a
//! consumer can see (the `budget_attempt` subject, the spawn error, the rows).
//!
//! The live Worker start (story 35.4's deferred AC8) is the T3-gated last test of this file; it
//! prints `SKIP:` where the substrate is absent and fails closed where CI declares it.

use maos_bin::{
    budget_control::{BudgetControl, Resolver},
    budget_deny::DenyPublisher,
    budget_policy::BudgetPolicy,
    egress::{worker_outbound_over, EgressHandle},
    egress_usage::ProviderKind,
};
use maos_domain::{approval_hold::HoldClock, host_grant::EgressDestination};
use maos_egress::Credential;
use maos_kernel_core::{
    capability::cap_policy::PolicyTable, iac::transparency_log::TransparencyLogAdapter,
};
use std::{
    io::{Read, Write},
    net::TcpListener,
    os::unix::net::UnixStream,
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

const WALL_BASE_NS: u64 = 1_700_000_000_000_000_000;
const VENDOR_KEY: &str = "SYNTHETIC-VENDOR-KEY";
const MODEL: &str = "claude-x";

struct Clock(AtomicU64);

impl HoldClock for Clock {
    fn mono_ns(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
    fn wall_ns(&self) -> u64 {
        WALL_BASE_NS + self.0.load(Ordering::SeqCst)
    }
}

fn policy_json() -> String {
    serde_json::json!({
        "version": 1, "delta_ms": 1_000_000, "max_admissions": 1_000,
        "max_outstanding": 1_000, "max_attempt_micro_usd": 1_000_000,
        "prices": [{
            "provider": "anthropic", "model": MODEL, "in_micro_per_1k": 2,
            "out_micro_per_1k": 3, "max_input_tokens": 10_000, "default": true,
        }],
        "budgets": [
            {"spirit": "reviewer-cli", "limit_micro_usd": 1_000_000},
            {"spirit": "auditor-cli", "limit_micro_usd": 1_000_000},
        ],
    })
    .to_string()
}

/// A loopback provider that counts connections and answers every request with a usage reply.
struct Upstream {
    authority: String,
    accepts: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Upstream {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let authority = listener.local_addr().unwrap().to_string();
        let accepts = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (count, halt) = (Arc::clone(&accepts), Arc::clone(&stop));
        let thread = thread::spawn(move || {
            while !halt.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((socket, _)) => {
                        count.fetch_add(1, Ordering::SeqCst);
                        thread::spawn(move || serve(socket));
                    }
                    Err(_) => thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Self {
            authority,
            accepts,
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for Upstream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn serve(mut socket: std::net::TcpStream) {
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        if socket.read_exact(&mut byte).is_err() {
            return;
        }
        head.push(byte[0]);
    }
    let length: usize = String::from_utf8_lossy(&head)
        .to_ascii_lowercase()
        .lines()
        .find_map(|line| line.strip_prefix("content-length: ").map(str::to_owned))
        .map_or(0, |value| value.trim().parse().unwrap());
    let mut body = vec![0; length];
    if socket.read_exact(&mut body).is_err() {
        return;
    }
    let reply = "{\"type\":\"message\",\"usage\":{\"input_tokens\":1000,\"output_tokens\":500}}";
    let _ = write!(
        socket,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
        reply.len()
    );
    let _ = socket.flush();
}

struct World {
    _home: tempfile::TempDir,
    db: std::path::PathBuf,
    control: Arc<BudgetControl>,
    handle: EgressHandle,
    cancel: CancellationToken,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
    upstream: Upstream,
}

impl World {
    async fn start() -> Self {
        let home = tempfile::tempdir().unwrap();
        let db = home.path().join("xdg/maos/audit/transparency.sqlite");
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        let log = Arc::new(TransparencyLogAdapter::open(&db, 0x3556).unwrap());
        let control = BudgetControl::open(
            Arc::new(BudgetPolicy::parse(&policy_json()).unwrap()),
            Arc::clone(&log),
            Arc::new(Clock(AtomicU64::new(0))) as Arc<dyn HoldClock>,
            0x3556,
            Arc::new(PolicyTable::new()),
            Arc::new(DenyPublisher::default()),
        )
        .unwrap();
        control.set_resolver(Resolver {
            instance_of: Box::new(|_| None),
            pid_of: Box::new(|_| None),
        });
        control.tick().unwrap();
        let cancel = CancellationToken::new();
        let (handle, task) = EgressHandle::start(
            home.path().join("run"),
            Arc::clone(&log),
            cancel.clone(),
            worker_outbound_over(
                maos_domain::outbound::OutboundPolicy::strict().allow_loopback_http(),
                &maos_domain::outbound_declaration::Declarations::default(),
            ),
        )
        .unwrap();
        let upstream = Upstream::start();
        handle.bind_provider(
            upstream.authority.clone().try_into().unwrap(),
            ProviderKind::Anthropic,
        );
        Self {
            _home: home,
            db,
            control,
            handle,
            cancel,
            task,
            upstream,
        }
    }

    async fn stop(self) {
        self.cancel.cancel();
        self.task.await.unwrap().unwrap();
    }

    fn destination(&self) -> EgressDestination {
        self.upstream.authority.clone().try_into().unwrap()
    }

    fn spawn(
        &self,
        pid: u32,
        subject: Option<&str>,
    ) -> std::io::Result<maos_bin::egress::WorkerEgress> {
        let granted = [self.destination()];
        self.handle.spawn(
            pid,
            &format!("worker-{pid}"),
            &granted,
            &granted,
            Credential::Bearer(VENDOR_KEY.into()),
            Duration::from_secs(60),
            Some(format!("topology:{pid}")),
            vec![(ProviderKind::Anthropic, MODEL.to_owned())],
            subject.map(str::to_owned),
        )
    }

    /// `(attempt_id, subject, pid)` of every `budget_attempt` row.
    fn attempts(&self) -> Vec<(String, String, i64)> {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        let mut statement = conn
            .prepare("SELECT attempt_id, subject, pid FROM budget_attempt ORDER BY pid")
            .unwrap();
        let rows = statement
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        rows
    }
}

fn call(socket_path: &Path, bearer: &str, authority: &str) -> u16 {
    let body = format!("{{\"model\":\"{MODEL}\",\"max_tokens\":100,\"messages\":[]}}");
    let mut socket = UnixStream::connect(socket_path).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    write!(
        socket,
        "POST /{authority}/v1/messages HTTP/1.1\r\nHost: localhost\r\n\
         Authorization: Bearer {bearer}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut out = Vec::new();
    let _ = socket.read_to_end(&mut out);
    String::from_utf8_lossy(&out)
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0)
}

// -- AC2: the subject needs a controller -----------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_budgeted_worker_with_no_controller_bound_is_refused_at_spawn_and_mints_nothing() {
    let world = World::start().await;
    let refused = world.spawn(51, Some("reviewer-cli"));
    let error = refused
        .err()
        .expect("an unenforceable subject never starts");
    assert!(
        error.to_string().contains("no budget controller"),
        "{error}"
    );
    // Nothing was minted or bound for the pid: once the controller is bound the same pid spawns.
    world.handle.bind_budget(Arc::clone(&world.control));
    let lease = world
        .spawn(51, Some("reviewer-cli"))
        .expect("the same pid spawns once a controller is bound");
    drop(lease);
    // An unbudgeted Worker never needs a controller.
    let fresh = World::start().await;
    fresh
        .spawn(52, None)
        .expect("an unbudgeted Worker needs no controller");
    fresh.stop().await;
    world.stop().await;
}

// -- AC2, AC22: a Worker with no subject holds no reservation ---------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_worker_spawned_with_no_subject_is_metered_but_holds_no_reservation() {
    let world = World::start().await;
    world.handle.bind_budget(Arc::clone(&world.control));
    let lease = world.spawn(53, None).unwrap();
    let status = call(
        lease.socket_path(),
        lease.bearer(),
        &world.upstream.authority,
    );
    assert_eq!(status, 200);
    assert!(world.attempts().is_empty(), "no budget_attempt row");
    let conn = rusqlite::Connection::open(&world.db).unwrap();
    let pending: i64 = conn
        .query_row("SELECT COUNT(*) FROM egress_attempt_pending", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(pending, 0, "settled, nothing left pending");
    drop(lease);
    world.stop().await;
}

// -- AC3: two class names, either order -------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_budgeted_workers_charge_their_own_class_name_in_either_launch_order() {
    for order in [
        [("reviewer-cli", 61_u32), ("auditor-cli", 62)],
        [("auditor-cli", 62), ("reviewer-cli", 61)],
    ] {
        let world = World::start().await;
        world.handle.bind_budget(Arc::clone(&world.control));
        let leases: Vec<_> = order
            .iter()
            .map(|(subject, pid)| (*subject, *pid, world.spawn(*pid, Some(subject)).unwrap()))
            .collect();
        for (_, _, lease) in &leases {
            assert_eq!(
                call(
                    lease.socket_path(),
                    lease.bearer(),
                    &world.upstream.authority
                ),
                200
            );
        }
        let attempts = world.attempts();
        assert_eq!(attempts.len(), 2, "{order:?}");
        for (subject, pid, _) in &leases {
            let row = attempts
                .iter()
                .find(|(_, _, row_pid)| *row_pid == i64::from(*pid))
                .unwrap_or_else(|| panic!("{subject} charged nothing: {attempts:?}"));
            assert_eq!(
                row.1, *subject,
                "{order:?}: pid {pid} charged the wrong subject"
            );
        }
        drop(leases);
        world.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_bind_budget_does_not_replace_the_first_controller() {
    let first = World::start().await;
    let second = World::start().await;
    first.handle.bind_budget(Arc::clone(&first.control));
    first.handle.bind_budget(Arc::clone(&second.control));
    let lease = first.spawn(54, Some("reviewer-cli")).unwrap();
    assert_eq!(
        call(
            lease.socket_path(),
            lease.bearer(),
            &first.upstream.authority
        ),
        200
    );
    assert_eq!(first.attempts().len(), 1, "charged in the first ledger");
    assert!(second.attempts().is_empty(), "never in the second");
    drop(lease);
    second.stop().await;
    first.stop().await;
}

// -- Story 35.4's deferred AC8 (D-35.5-09 B): a live Worker start ----------------------------------------
//
// T3-gated: needs the signed test substrate (`worker-cli-fixture`, a delegated cgroup), so it
// prints `SKIP:` where that is absent and fails closed where CI declares it. Until it has run green
// once, `_bmad-output/initiative-maos/deferred-work.md` keeps the item open.

#[cfg(target_os = "linux")]
#[path = "../../../tests/harness/fixtures.rs"]
mod fixtures;
#[cfg(target_os = "linux")]
#[path = "../../../tests/harness/t3_substrate.rs"]
mod t3_substrate;

#[cfg(target_os = "linux")]
mod live {
    use super::*;
    use maos_bin::budget_gate::{BudgetGate, RefusalMode};
    use maos_bin::supervision::{WorkerSupervisor, WorkerTask};
    use maos_bin::worker_spawn::{resolve_cli_binary, run_cli_wrapper_manifest, RunArgs};
    use maos_domain::invariants::{i1::Scope, i9::SandboxTier};
    use maos_kernel_core::capability::{
        cap_audit,
        cap_policy::{decision::TrustTier, ManifestCapabilityScope},
        cap_quota::CapQuotaTracker,
        cap_tokens::Ed25519SigningKey,
        CapabilityRegistryAdapter, WorkingMemoryStore,
    };
    use std::process::Command;

    use super::{fixtures, t3_substrate};

    const CHILD: &str = "MAOS_35_5_LIVE_WORKER_CHILD";
    const NONCE: u64 = 0x35_05_1;
    const MARKER: &str = "WORKER-BUDGET-35-5 live budgeted Worker start";

    /// Run one case in a fresh process (allocation of Worker pids is global) when the substrate
    /// exists; `require_t3` prints the one `SKIP:` line when it does not.
    fn in_fresh_child(name: &str) -> bool {
        if !t3_substrate::require_t3(name) {
            return false;
        }
        if let Some(child) = std::env::var_os(CHILD) {
            assert_eq!(child, name, "fresh child must execute its selected case");
            return true;
        }
        let dir = tempfile::tempdir().expect("isolated child home");
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).expect("create child home");
        let mut command = Command::new(std::env::current_exe().expect("current test executable"));
        command
            .args(["--exact", name, "--nocapture", "--test-threads=1"])
            .env(CHILD, name)
            .env("HOME", t3_substrate::isolated_runtime_home(&home))
            .env("MAOS_HOME", &home)
            .env("XDG_DATA_HOME", &home)
            .env_remove("MAOS_LIVE_AGENT");
        t3_substrate::configure_workspace(&mut command, &home);
        let output = command.output().expect("run isolated live Worker case");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "fresh child failed: {stderr}");
        assert!(
            stdout.contains("test result: ok. 1 passed;") && stdout.contains(MARKER),
            "fresh child must execute exactly this test: {stdout}"
        );
        false
    }

    fn manifest(class_name: &str) -> toml::Value {
        toml::from_str(&format!(
            "[cli_wrapper]\nmanifest_schema_version = 2\nclass_name = \"{class_name}\"\n\
             class_version = \"1.0.0\"\ncommand = \"worker-cli-fixture\"\n\
             argv_prefix = [\"--maos-worker\"]\noutput_shape_version = \"1.0.0\"\n\
             skill_bundle = [\"maos-bridge\"]\nrecovery_policy = \"respawn_fresh\"\n\
             [cli_wrapper.posture]\nstdio_shape = \"ndjson_over_stdio\"\n\
             control_channel = \"signals\"\nshutdown_signal = \"SIGTERM\"\n\
             [sandbox]\ntier = \"T3\"\n[author]\nname = \"MAOS Project\"\n"
        ))
        .expect("a schema-2 T3 Worker manifest")
    }

    /// The kernel world of one live launch, over the ledger of `world`.
    struct Kernel {
        log: Arc<TransparencyLogAdapter>,
        capability: Arc<CapabilityRegistryAdapter>,
        policy: Arc<PolicyTable>,
        supervisor: WorkerSupervisor,
    }

    fn kernel(dir: &Path, log: Arc<TransparencyLogAdapter>) -> Kernel {
        fixtures::profile_binary_beside_test("worker-cli-fixture");
        maos_kernel_core::capability::cap_tokens::init_monotonic_base();
        let policy = Arc::new(PolicyTable::new());
        let capability = Arc::new(CapabilityRegistryAdapter::new(
            Arc::new(maos_kernel_core::api::RingCryptoProvider),
            Ed25519SigningKey::new([0x35; 32]),
            NONCE,
            Arc::clone(&policy),
            cap_audit::channel().0,
            CapQuotaTracker::new(),
            Arc::new(WorkingMemoryStore::new()),
            Arc::new(maos_kernel_core::telemetry::TelemetryStreamAdapter::new(10)),
        ));
        let memory_db = dir.join("memory.sqlite");
        let memory = Arc::new(maos_kernel_core::memory::MemoryManagerAdapter::new(
            Arc::new(maos_kernel_core::memory::private::PrivateMemoryStore::new(
                dir.join("private"),
                4,
            )),
            Arc::new(
                maos_kernel_core::memory::shared::SharedMemoryStore::open(&memory_db).unwrap(),
            ),
            Arc::new(
                maos_kernel_core::memory::principal::PrincipalNamespaceIndex::open(&memory_db)
                    .unwrap(),
            ),
            Arc::clone(&log),
        ));
        let metrics = Arc::new(maos_kernel_core::telemetry::iac_rt::IacRtMetrics::new());
        let iac = Arc::new(maos_kernel_core::iac::IacBusAdapter::new(
            Arc::new(maos_kernel_core::iac::mailbox::Mailbox::new(Arc::clone(
                &metrics,
            ))),
            Arc::clone(&log),
        ));
        let halt = Arc::new(maos_kernel_core::halt::HaltRegistry::new());
        let mut scheduler = Arc::new(maos_kernel_core::scheduler::SpiritSchedulerAdapter::new(
            Arc::clone(&log),
            Arc::clone(&capability),
            memory,
            Arc::clone(&iac),
            Arc::clone(&halt),
            Arc::clone(&metrics),
            None,
            None,
            None,
            None,
            None,
            None,
        ));
        let journal = Arc::new(
            maos_kernel_core::journal::JournalAdapter::open(&dir.join("lifecycle.ndjson")).unwrap(),
        );
        let detector = Arc::new(maos_kernel_core::supervision::CrashDetector::new(
            scheduler.scbs(),
            Arc::clone(&log),
            Arc::clone(&halt),
            Arc::clone(&capability),
            Arc::clone(&iac),
            metrics,
            Arc::clone(&journal),
        ));
        Arc::get_mut(&mut scheduler)
            .expect("scheduler has no clones before detector installation")
            .set_crash_detector(Arc::clone(&detector));
        let supervisor = WorkerSupervisor::new(
            scheduler,
            detector,
            Arc::clone(&log),
            journal,
            halt,
            iac,
            tokio::runtime::Handle::current(),
            NONCE,
            CancellationToken::new(),
        );
        Kernel {
            log,
            capability,
            policy,
            supervisor,
        }
    }

    fn launch(
        kernel: &Kernel,
        gate: &BudgetGate,
        egress: &EgressHandle,
        class_name: &str,
    ) -> Result<maos_bin::worker_cli::WorkerCompletion, String> {
        tokio::task::block_in_place(|| {
            run_cli_wrapper_manifest(
                &manifest(class_name),
                &RunArgs {
                    manifest_path: "worker-budget-35-5.toml".into(),
                    live: false,
                    once: true,
                    scene: None,
                    epic: None,
                    parallel: 1,
                },
                Arc::clone(&kernel.log),
                Arc::clone(&kernel.capability),
                Arc::clone(&kernel.policy),
                None,
                None,
                None,
                None,
                false,
                &kernel.supervisor,
                WorkerTask::Standalone,
                &maos_kernel_core::security::crypto::RingCryptoProvider,
                gate,
                Some(egress),
            )
            .map(|run| run.completion)
            .map_err(|error| error.to_string())
        })
    }

    /// The class name reaches the egress spawn of a live launch: a budgeted Worker (an entry for
    /// its class name, `budget_refusal = refuse`) is refused at spawn while no controller is bound
    /// and starts and completes once one is, in both launch orders; the class name without an
    /// entry never reaches the budget. It does NOT see a ledger subject: the fixture CLI makes no
    /// provider call, so the charge of a live provider call to its class name is proven in process
    /// only (`two_budgeted_workers_charge_their_own_class_name_in_either_launch_order`).
    async fn case(order: [&str; 2]) {
        let dir = tempfile::tempdir().expect("isolated kernel world");
        let log = Arc::new(TransparencyLogAdapter::open_in_memory(NONCE));
        let kernel = kernel(dir.path(), Arc::clone(&log));
        let program = resolve_cli_binary("worker-cli-fixture")
            .expect("build worker-cli-fixture into CARGO_TARGET_DIR before running this suite");
        // Each launch binds the next Worker pid; grant the fixture's spawn scope to the first eight.
        let scope = Scope::CliSubprocessSpawn {
            cli_binary_path: program.clone(),
            argv_prefix_hash: maos_kernel_core::lifecycle::cli_wrapper::argv_prefix_hash(&[
                "--maos-worker".to_owned(),
            ]),
            output_shape_version: "1.0.0".to_owned(),
        };
        kernel.policy.inner().rcu(|old| {
            let mut next = (**old).clone();
            for pid in 1..=8 {
                next.manifest_scopes.insert(
                    pid,
                    ManifestCapabilityScope {
                        scopes: vec![scope.clone()],
                        declared_tier: SandboxTier::T3,
                        trust_tier: TrustTier::Verified,
                    },
                );
            }
            Arc::new(next)
        });
        let policy = Arc::new(BudgetPolicy::parse(&policy_json()).unwrap());
        let gate = BudgetGate::new(Some(Arc::clone(&policy)), RefusalMode::Refuse);
        let control = BudgetControl::open(
            policy,
            Arc::clone(&log),
            Arc::new(Clock(AtomicU64::new(0))) as Arc<dyn HoldClock>,
            NONCE,
            Arc::new(PolicyTable::new()),
            Arc::new(DenyPublisher::default()),
        )
        .unwrap();
        let cancel = CancellationToken::new();
        let (egress, task) = EgressHandle::start(
            dir.path().join("run"),
            Arc::clone(&log),
            cancel.clone(),
            worker_outbound_over(
                maos_domain::outbound::OutboundPolicy::strict().allow_loopback_http(),
                &maos_domain::outbound_declaration::Declarations::default(),
            ),
        )
        .unwrap();

        // No controller bound: the budgeted class name is refused at the egress spawn.
        for class_name in order {
            let error = launch(&kernel, &gate, &egress, class_name)
                .expect_err("a budgeted Worker with no controller does not start");
            assert!(error.contains("no budget controller bound"), "{error}");
        }
        // A controller bound: both start and run to completion, whichever order they launch in.
        egress.bind_budget(Arc::clone(&control));
        for class_name in order {
            let completion = launch(&kernel, &gate, &egress, class_name)
                .unwrap_or_else(|error| panic!("{class_name} must start: {error}"));
            assert!(completion.is_completed(), "{class_name}: {completion:?}");
        }
        cancel.cancel();
        task.await.unwrap().unwrap();
        println!("{MARKER}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_budgeted_worker_starts_in_launch_order_reviewer_then_auditor() {
        if in_fresh_child("live::a_budgeted_worker_starts_in_launch_order_reviewer_then_auditor") {
            case(["reviewer-cli", "auditor-cli"]).await;
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_budgeted_worker_starts_in_launch_order_auditor_then_reviewer() {
        if in_fresh_child("live::a_budgeted_worker_starts_in_launch_order_auditor_then_reviewer") {
            case(["auditor-cli", "reviewer-cli"]).await;
        }
    }
}
