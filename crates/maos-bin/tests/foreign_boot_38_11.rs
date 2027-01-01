#![cfg(all(target_os = "linux", feature = "network"))]

//! Story 38.5 / 38.11 — installed boot starts an accepted ACP member: a pid, its run, its task runner. A directed
//! task reaches the agent as one session and ends in the task store; a run that cannot start leaves no pid. The
//! container runtime is a stub whose `start` runs the real shim.

#[path = "support/foreign_38_2.rs"]
mod foreign;
#[path = "support/foreign_host_38.rs"]
mod rig;

use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use maos_bin::admission::AdmissionDeps;
use maos_bin::budget_gate::{BudgetGate, RefusalMode};
use maos_bin::crypto_provider::SelectedCrypto;
use maos_bin::directed_task::{
    DirectedTasks, RowError, RowWrite, SpiritRunState, TaskHalt, TaskHost, TaskLimits, TaskRecord,
    TaskState,
};
use maos_bin::egress::{worker_outbound_over, EgressHandle};
use maos_bin::foreign::acp::Policy;
use maos_bin::foreign::boot::{ForeignHost, Spawn};
use maos_bin::foreign::config::ForeignGrants;
use maos_bin::foreign::gate::{ForeignDeps, SHIM};
use maos_bin::foreign::launch::Placement;
use maos_bin::installed_spirits::InstalledSpirits;
use maos_bin::launch_preflight::{CrlFile, NoRunner, Outcome};
use maos_bin::publisher_trust::PublisherPins;
use maos_domain::outbound::OutboundPolicy;
use maos_domain::outbound_declaration::Declarations;
use maos_kernel_core::capability::{
    cap_audit, cap_policy::PolicyTable, cap_quota::CapQuotaTracker, cap_tokens::Ed25519SigningKey,
    CapabilityRegistryAdapter, WorkingMemoryStore,
};
use maos_kernel_core::halt::HaltRegistry;
use maos_kernel_core::iac::transparency_log::TransparencyLogAdapter;
use maos_kernel_core::iac::{IacBusAdapter, Mailbox};
use maos_kernel_core::memory::{
    MemoryManagerAdapter, PrincipalNamespaceIndex, PrivateMemoryStore, SharedMemoryStore,
};
use maos_kernel_core::scheduler::SpiritSchedulerAdapter;
use maos_kernel_core::security::sandbox::t3::spawn::launch_t3;
use maos_kernel_core::security::sandbox::SpawnError;
use maos_kernel_core::security::RingCryptoProvider;
use maos_kernel_core::telemetry::{iac_rt::IacRtMetrics, TelemetryStreamAdapter};
use tokio_util::sync::CancellationToken;

use foreign::{acp, PIN};
use rig::{launch_runtime, Host};

/// An ACP agent whose turn does what the prompt asks for.
const TASK_AGENT: &str = r#"s=0
while read -r line; do
[[ $line =~ \"id\":([0-9]+) ]] && id=${BASH_REMATCH[1]}
r() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$1" "$2"; }
say() { printf '{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"%s"}}}}\n' "$1"; }
case $line in
*'"method":"initialize"'*) r $id '{"protocolVersion":1}' ;;
*'"method":"session/new"'*) s=$((s+1)); r $id "{\"sessionId\":\"s$s\"}" ;;
*'"method":"session/close"'*) r $id '{}' ;;
*'"method":"session/cancel"'*) r $turn '{"stopReason":"cancelled"}' ;;
*'"method":"session/prompt"'*) turn=$id
case $line in
*want-post*) p=${OPENAI_BASE_URL#http://127.0.0.1:}; p=${p%/v1}
exec 3<>/dev/tcp/127.0.0.1/$p
B='{"model":"m","max_tokens":1}'
printf 'POST /v1/chat/completions HTTP/1.1\r\nHost: x\r\nContent-Length: %s\r\n\r\n%s' ${#B} "$B" >&3
head -n 1 <&3 >/dev/null; exec 3>&-
say "COMPLETED in s$s"; r $id '{"stopReason":"end_turn"}' ;;
*want-refusal*) r $id '{"stopReason":"refusal"}' ;;
*want-tokens*) r $id '{"stopReason":"max_tokens"}' ;;
*want-requests*) r $id '{"stopReason":"max_turn_requests"}' ;;
*want-novel*) r $id '{"stopReason":"something_new"}' ;;
*want-cancel*) r $id '{"stopReason":"cancelled"}' ;;
*want-error*) printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32603,"message":"secret detail"}}\n' $id ;;
*want-slow*) ;;
*want-exit*) exit 0 ;;
*) say "INPUT_REQUIRED FAILED in s$s"; r $id '{"stopReason":"end_turn"}' ;;
esac ;;
esac
done"#;

struct World {
    scheduler: Arc<SpiritSchedulerAdapter>,
    security: Arc<maos_kernel_core::security::SecurityManagerAdapter>,
    capability: Arc<CapabilityRegistryAdapter>,
    iac: Arc<IacBusAdapter>,
    tl: Arc<TransparencyLogAdapter>,
    memory: Arc<MemoryManagerAdapter>,
    journal: Arc<maos_kernel_core::journal::JournalAdapter>,
    pids: Arc<RwLock<std::collections::BTreeMap<String, u32>>>,
    _dir: tempfile::TempDir,
}

fn world() -> World {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let dir = tempfile::tempdir().unwrap();
    let tl = Arc::new(TransparencyLogAdapter::open_in_memory(0x3507));
    let telemetry = Arc::new(IacRtMetrics::new());
    let (tx, mut rx) = cap_audit::channel();
    std::thread::spawn(move || while rx.blocking_recv().is_some() {});
    let policy = Arc::new(PolicyTable::new());
    let security = Arc::new(maos_kernel_core::security::SecurityManagerAdapter::new(
        policy.clone(),
        Arc::new(RingCryptoProvider),
    ));
    let capability = Arc::new(CapabilityRegistryAdapter::new(
        Arc::new(RingCryptoProvider),
        Ed25519SigningKey::new([0x35; 32]),
        0x3507,
        policy,
        tx,
        CapQuotaTracker::new(),
        Arc::new(WorkingMemoryStore::new()),
        Arc::new(TelemetryStreamAdapter::default()),
    ));
    let memory = Arc::new(MemoryManagerAdapter::new(
        Arc::new(PrivateMemoryStore::new(dir.path().join("private"), 4)),
        Arc::new(SharedMemoryStore::open(&dir.path().join("memory.db")).unwrap()),
        Arc::new(PrincipalNamespaceIndex::open(&dir.path().join("memory.db")).unwrap()),
        tl.clone(),
    ));
    let iac = Arc::new(IacBusAdapter::new(
        Arc::new(Mailbox::new(telemetry.clone())),
        tl.clone(),
    ));
    let scheduler = Arc::new(SpiritSchedulerAdapter::new(
        tl.clone(),
        capability.clone(),
        memory.clone(),
        iac.clone(),
        Arc::new(maos_kernel_core::halt::HaltRegistry::new()),
        telemetry,
        None,
        None,
        None,
        None,
        None,
        None,
    ));
    let journal = Arc::new(
        maos_kernel_core::journal::JournalAdapter::open(&dir.path().join("journal.ndjson"))
            .unwrap(),
    );
    World {
        scheduler,
        security,
        capability,
        iac,
        tl,
        memory,
        journal,
        pids: Arc::default(),
        _dir: dir,
    }
}

/// The kernel stand-in: it keeps every row it is asked to write, as text, so a test can search the
/// "log" for a credential.
#[derive(Default)]
struct Journal {
    rows: Mutex<Vec<String>>,
}

impl TaskHost for Journal {
    fn spirit_state(&self, _spirit_id: &str) -> SpiritRunState {
        SpiritRunState::Running
    }
    fn now_ns(&self) -> u64 {
        1
    }
    fn write_accepted(&self, record: &TaskRecord) -> Result<RowWrite, RowError> {
        self.rows
            .lock()
            .unwrap()
            .push(format!("accepted {record:?} {:?}", record.to_row()));
        Ok(RowWrite::Written)
    }
    fn write_terminal(&self, record: &TaskRecord) -> Result<RowWrite, RowError> {
        self.rows
            .lock()
            .unwrap()
            .push(format!("terminal {record:?} {:?}", record.to_row()));
        Ok(RowWrite::Written)
    }
    fn write_store_opened(&self, _store_id: &str) -> Result<RowWrite, RowError> {
        Ok(RowWrite::Written)
    }
    fn raise_store_generation(&self, _: &str, _: i64) -> Result<(), RowError> {
        Ok(())
    }
    fn retire_claims(&self, _task_id: &str, _spirit_id: &str) -> Result<usize, RowError> {
        Ok(0)
    }
    fn write_halt_resolved(
        &self,
        _task_id: &str,
        _spirit_id: &str,
        _resolution: &str,
        _: bool,
    ) -> Result<RowWrite, RowError> {
        Ok(RowWrite::Written)
    }
    fn orphan_row(&self, _task_id: &str) -> bool {
        false
    }
    fn halt_since(&self, _spirit_id: &str, _since_ns: u64) -> Option<TaskHalt> {
        None
    }
}

/// A fresh sealed task store in a temporary directory (kept alive by the returned guard).
fn task_store() -> (tempfile::TempDir, maos_bin::directed_task::TaskStoreState) {
    let dir = tempfile::tempdir().expect("a temporary directory for the task store");
    let kms = maos_secrets::LocalMasterKeyKms::from_master_key(&[4u8; 32]).expect("master key");
    let keys = maos_task_store::SealKeys::new(
        Arc::new(kms),
        Arc::new(maos_kernel_core::security::RingCryptoProvider),
        "test:assertions",
    );
    let store = maos_task_store::TaskStore::open(
        maos_task_store::StoreConfig::new(dir.path().join("tasks")),
        Some(keys),
        Arc::new(maos_task_store::SystemClock),
    )
    .expect("open the task store");
    (
        dir,
        maos_bin::directed_task::TaskStoreState::Open(Arc::new(store)),
    )
}

fn operator_actor() -> maos_domain::ports::OperatorPrincipal {
    maos_domain::ports::OperatorPrincipal::single_bearer(
        maos_domain::ports::BearerAdmission::after_constant_time_match(),
    )
}

/// The installed root of one boot: the stub runtimes, the agent's package and everything the Host hands over.
struct Root {
    world: World,
    rig: Host,
    member: std::path::PathBuf,
    log: Arc<TransparencyLogAdapter>,
    egress: EgressHandle,
    state_root: tempfile::TempDir,
    _cancel: CancellationToken,
}

impl Root {
    fn new() -> Self {
        let world = world();
        let mut rig = Host::new();
        let script = rig.path("agent.sh");
        std::fs::write(&script, TASK_AGENT).unwrap();
        let manifest = acp(PIN, "")
            .replace("command = \"bin/docker-agent\"", "command = \"bin/bash\"")
            .replace(
                "argv_prefix = [\"serve\", \"acp\", \"agent.yaml\"]",
                &format!("argv_prefix = [{:?}]", script.display().to_string()),
            );
        let package = rig.package(1, &manifest, true);
        let member = rig.installed(&package).manifest;
        let log = Arc::clone(&world.tl);
        let cancel = CancellationToken::new();
        let (egress, _task) = EgressHandle::start(
            rig.path("home/.maos"),
            Arc::clone(&log),
            cancel.clone(),
            worker_outbound_over(OutboundPolicy::strict(), &Declarations::default()),
        )
        .unwrap();
        let state_root = tempfile::tempdir().unwrap();
        std::fs::set_permissions(
            state_root.path(),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        Self {
            world,
            rig,
            member,
            log,
            egress,
            state_root,
            _cancel: cancel,
        }
    }

    fn host(&self, spawn: Spawn) -> ForeignHost {
        let mut runtime = self.rig.stub();
        runtime.path = launch_runtime(&self.rig.path(""));
        let policy = Arc::new(PolicyTable::new());
        ForeignHost {
            egress: self.egress.clone(),
            log: Arc::clone(&self.log),
            policy,
            halts: Arc::new(HaltRegistry::new()),
            approvals: None,
            hold: Duration::from_millis(100),
            permission: Policy::Reject,
            runtime,
            state_root: self.state_root.path().to_path_buf(),
            providers: Vec::new(),
            unkeyed: Vec::new(),
            protected: Vec::new(),
            placement: Placement {
                listen: "127.0.0.1:0".into(),
                roots_base: self.rig.path("roots").display().to_string(),
            },
            runs: Arc::default(),
            spawn,
        }
    }

    async fn boot(&self, host: &ForeignHost, tasks: &Arc<DirectedTasks>) -> InstalledSpirits {
        let grants = ForeignGrants::default();
        let declarations = Declarations::default();
        let deps = ForeignDeps {
            grants: &grants,
            protected: Vec::new(),
            declarations: &declarations,
            runtime: Some(self.rig.stub()),
            lock: Some(self.rig.path("image.lock")),
            anchor: Some(foreign::anchor()),
            shim: SHIM,
        };
        let crypto = SelectedCrypto {
            name: "ring",
            version: "test",
            defaulted: false,
            provider: Arc::new(RingCryptoProvider),
        };
        let crl = CrlFile::read(&self.rig.path("crl"), None, &RingCryptoProvider);
        InstalledSpirits::boot(
            vec![("agent".to_owned(), self.member.clone())],
            &AdmissionDeps {
                scheduler: &self.world.scheduler,
                security: &self.world.security,
                transparency_log: &self.world.tl,
                journal: &self.world.journal,
                memory: &self.world.memory,
                pid_by_spirit_id: &self.world.pids,
                hooks: None,
                providers: None,
                iac: Some(&self.world.iac),
                quarantine: None,
                budget: &BudgetGate::new(None, RefusalMode::Warn),
            },
            &PublisherPins::parse(self.rig.pins.as_bytes()).unwrap(),
            &crypto,
            0x3811,
            false,
            Some(tasks),
            &crl,
            &NoRunner,
            Some(&deps),
            Some(host),
            None,
            None,
        )
        .await
    }
}

fn stub_spawn(dir: &std::path::Path) -> Spawn {
    let mut runtime = foreign::stub(dir);
    runtime.path = dir.join("container/podman");
    Arc::new(move |spec, image, command, mut context| {
        context.payload_pidfd = false;
        launch_t3(runtime.clone(), spec, image, command, context)
    })
}

fn finished(tasks: &Arc<DirectedTasks>, id: &str) -> TaskRecord {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let record = tasks.get(id).unwrap();
        if let Some(record) =
            record.filter(|record| !matches!(record.state, TaskState::Queued | TaskState::Running))
        {
            return record;
        }
        assert!(Instant::now() < until, "the task did not end");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn boot_starts_an_accepted_agent_and_a_directed_task_completes_on_it() {
    let root = Root::new();
    let host = root.host(stub_spawn(&root.rig.path("")));
    let (_store, store) = task_store();
    let tasks = DirectedTasks::new(Arc::new(Journal::default()), store, TaskLimits::default());
    let spirits = root.boot(&host, &tasks).await;

    assert_eq!(spirits.refusal_code("agent"), None);
    assert_eq!(spirits.dispositions()["agent"].outcome, Outcome::Accepted);
    let pid = root.world.scheduler.resolve_pid("agent").expect("a pid");
    assert_eq!(root.world.pids.read().unwrap().get("agent"), Some(&pid));
    assert!(tasks.is_directable("agent"));

    let registry = Arc::clone(&tasks);
    let record = tokio::task::spawn_blocking(move || {
        let accepted = registry
            .accept(&operator_actor(), "agent", "say it", None, None)
            .unwrap();
        finished(&registry, &accepted.task_id)
    })
    .await
    .unwrap();
    assert_eq!(record.state, TaskState::Completed, "{record:?}");

    spirits.join().await;
    let calls = std::fs::read_to_string(root.rig.path("container/calls")).unwrap();
    assert!(
        calls.contains("rm "),
        "the run's container is removed:\n{calls}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_that_cannot_start_refuses_the_member_and_leaves_no_pid() {
    let root = Root::new();
    let host = root.host(Arc::new(|_, _, _, _| {
        Err(SpawnError::SandboxSetup("the runtime refused".into()))
    }));
    let (_store, store) = task_store();
    let tasks = DirectedTasks::new(Arc::new(Journal::default()), store, TaskLimits::default());
    let spirits = root.boot(&host, &tasks).await;

    assert!(spirits.refusal_code("agent").is_some());
    assert_eq!(spirits.dispositions()["agent"].outcome, Outcome::Refused);
    assert_eq!(root.world.scheduler.resolve_pid("agent"), None);
    assert!(root.world.pids.read().unwrap().is_empty());
    assert!(!tasks.is_directable("agent"));
    spirits.join().await;
}
