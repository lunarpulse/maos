#![cfg(all(feature = "network", unix))]
#![forbid(unsafe_code)]

//! Story 35.4 (AD-19) — a Spirit or CLI Worker starts only with a budget entry, or with one logged
//! warning while `budget_refusal` is `warn`. Driven through the production admission path
//! (`load_admit_start`) and the Worker entry (`run_cli_wrapper_manifest`) against real kernel
//! objects; what is asserted is what a consumer can see: the refusal code, whether a pid or a
//! control block exists, and the rows in the Transparency Log.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

use maos_bin::admission::{
    gate_budget, gate_manifest, load_admit_start, AdmissionDeps, AdmissionRefusal, StartPolicy,
};
use maos_bin::budget_gate::{BudgetGate, RefusalMode, UNCONFIGURED};
use maos_bin::budget_policy::BudgetPolicy;
use maos_bin::supervision::{
    BindingCore, WorkerBinding, WorkerSupervision, WorkerSupervisionError, WorkerTask,
};
use maos_bin::worker_spawn::{run_cli_wrapper_manifest, RunArgs, WorkerFailureReason};
use maos_kernel_core::capability::{
    cap_audit, cap_policy::PolicyTable, cap_quota::CapQuotaTracker, cap_tokens::Ed25519SigningKey,
    CapabilityRegistryAdapter, WorkingMemoryStore,
};
use maos_kernel_core::iac::transparency_log::{FrameFilter, TransparencyLogAdapter};
use maos_kernel_core::iac::{IacBusAdapter, Mailbox};
use maos_kernel_core::memory::{
    MemoryManagerAdapter, PrincipalNamespaceIndex, PrivateMemoryStore, SharedMemoryStore,
};
use maos_kernel_core::scheduler::{control_block::SpiritManifestBundle, SpiritSchedulerAdapter};
use maos_kernel_core::security::RingCryptoProvider;
use maos_kernel_core::telemetry::{iac_rt::IacRtMetrics, TelemetryStreamAdapter};

struct Spirit;
impl maos_spirit_abi::lifecycle::Spirit for Spirit {}

struct World {
    scheduler: Arc<SpiritSchedulerAdapter>,
    security: Arc<maos_kernel_core::security::SecurityManagerAdapter>,
    capability: Arc<CapabilityRegistryAdapter>,
    policy: Arc<PolicyTable>,
    tl: Arc<TransparencyLogAdapter>,
    memory: Arc<MemoryManagerAdapter>,
    journal: Arc<maos_kernel_core::journal::JournalAdapter>,
    pids: Arc<RwLock<std::collections::BTreeMap<String, u32>>>,
    _dir: tempfile::TempDir,
}

fn world() -> World {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let dir = tempfile::tempdir().unwrap();
    let tl = Arc::new(TransparencyLogAdapter::open_in_memory(0x3504));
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
        0x3504,
        policy.clone(),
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
    let halt = Arc::new(maos_kernel_core::halt::HaltRegistry::new());
    let scheduler = Arc::new(SpiritSchedulerAdapter::new(
        tl.clone(),
        capability.clone(),
        memory.clone(),
        iac,
        halt,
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
        policy,
        tl,
        memory,
        journal,
        pids: Arc::default(),
        _dir: dir,
    }
}

impl World {
    async fn start(&self, budget: &BudgetGate, manifest: &str) -> Result<u32, AdmissionRefusal> {
        let gated = gate_manifest(manifest, &|_| true).expect("a valid manifest");
        load_admit_start(
            &AdmissionDeps {
                budget,
                scheduler: &self.scheduler,
                security: &self.security,
                transparency_log: &self.tl,
                journal: &self.journal,
                memory: &self.memory,
                pid_by_spirit_id: &self.pids,
                hooks: None,
                providers: None,
                iac: None,
                quarantine: None,
            },
            &gated,
            maos_kernel_core::scheduler::make_spirit_obj(Spirit),
            0x3504,
            StartPolicy::LeaveLoaded,
            &mut |_| {},
        )
        .await
        .map(|admitted| admitted.pid)
    }

    fn rows(&self, intent: &str) -> usize {
        self.tl
            .query_frames(FrameFilter::default())
            .expect("read the log")
            .iter()
            .filter(|row| row.intent == intent)
            .count()
    }
}

fn manifest(name: &str) -> String {
    format!(
        r#"[class]
name = "{name}"
version = "0.1.0"
abi = "1.0"
manifest_schema_version = 9
min_substrate_version = "0.1.0"
forms = ["rust-inproc"]
trust_tier = "local"
description = "start gate witness"
[resources]
cpu_max_pct = 10
memory_max_mb = 64
[output_shape]
required_fields = ["result"]
[posture]
default = "assistive"
allowed_max = "assistive"
[sandbox]
tier = "T0"
[budget]
context_window_size = 4096
time_cap_seconds = 60
"#
    )
}

fn policy(entries: &[(&str, u64)]) -> Arc<BudgetPolicy> {
    let budgets: Vec<String> = entries
        .iter()
        .map(|(spirit, limit)| format!(r#"{{"spirit":"{spirit}","limit_micro_usd":{limit}}}"#))
        .collect();
    Arc::new(
        BudgetPolicy::parse(&format!(
            r#"{{"version":1,"delta_ms":1000,"max_admissions":1,"max_outstanding":1,
                "max_attempt_micro_usd":1,"prices":[],"budgets":[{}]}}"#,
            budgets.join(",")
        ))
        .unwrap(),
    )
}

fn gate(entries: &[(&str, u64)], mode: RefusalMode) -> BudgetGate {
    BudgetGate::new(Some(policy(entries)), mode)
}

/// AC4, AC5, AC10, AC13, AC14, AC15 — under `refuse` a Spirit with no policy entry (even with a
/// manifest `[budget]` section, which is not a money budget) is refused `budget_absent` before a
/// pid exists, with the rejection row; under `warn` it starts with exactly one
/// `budget.<id>:unbudgeted` row, with no policy file at all just the same. A Spirit with an entry,
/// a zero limit included, starts under either switch with no warning row.
#[tokio::test(flavor = "multi_thread")]
async fn refuse_refuses_an_unbudgeted_spirit_before_a_pid_and_warn_starts_it_with_one_row() {
    let refuse = gate(&[("budgeted", 5), ("zero", 0)], RefusalMode::Refuse);
    let w = world();
    let refusal = w
        .start(&refuse, &manifest("plain"))
        .await
        .expect_err("no entry under refuse");
    assert_eq!(refusal.code(), "budget_absent", "{refusal}");
    assert!(
        w.scheduler.resolve_pid("plain").is_none(),
        "refused before a pid was allocated"
    );
    assert_eq!(
        w.rows("governance:vetter-key-rejection"),
        1,
        "the rejection row"
    );
    assert_eq!(w.rows("budget.plain:unbudgeted"), 0);
    for id in ["budgeted", "zero"] {
        w.start(&refuse, &manifest(id))
            .await
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        assert!(w.scheduler.resolve_pid(id).is_some());
        assert_eq!(
            w.rows(&format!("budget.{id}:unbudgeted")),
            0,
            "{id}: no warning"
        );
    }

    for warn in [
        gate(&[("budgeted", 5)], RefusalMode::Warn),
        UNCONFIGURED.clone(),
    ] {
        let w = world();
        w.start(&warn, &manifest("plain"))
            .await
            .expect("an unbudgeted Spirit starts under warn");
        assert!(w.scheduler.resolve_pid("plain").is_some());
        assert_eq!(
            w.rows("budget.plain:unbudgeted"),
            1,
            "exactly one warning row"
        );
        let rows = w.tl.query_frames(FrameFilter::default()).unwrap();
        let row = rows
            .iter()
            .find(|row| row.intent == "budget.plain:unbudgeted")
            .unwrap();
        assert_eq!(
            row.kind,
            maos_kernel_core::iac::transparency_log::FrameKind::TelemetryEvent
        );
        let payload: serde_json::Value = serde_json::from_slice(&row.payload_redacted).unwrap();
        assert_eq!(
            payload,
            serde_json::json!({"subject": "plain", "switch": "budget_refusal"}),
            "ids only"
        );
    }
}

/// AC11 — `maos shell` loads `hello-spirit` outside `admit_inner`; it calls the same gate
/// function with its embedded manifest and is refused `budget_absent` before any load.
#[test]
fn the_shell_spirit_passes_the_same_gate() {
    let w = world();
    let refused = gate_budget(
        &gate(&[("someone-else", 5)], RefusalMode::Refuse),
        &w.tl,
        "hello-spirit",
        maos_spirit_hello::MANIFEST_TOML,
    )
    .expect_err("no entry for hello-spirit under refuse");
    assert_eq!(refused.code(), "budget_absent");
    assert!(w.scheduler.resolve_pid("hello-spirit").is_none());
    gate_budget(
        &gate(&[("hello-spirit", 0)], RefusalMode::Refuse),
        &w.tl,
        "hello-spirit",
        maos_spirit_hello::MANIFEST_TOML,
    )
    .expect("an entry, a zero limit included, passes");
    assert_eq!(w.rows("budget.hello-spirit:unbudgeted"), 0);
}

// ── CLI Workers ──────────────────────────────────────────────────────────────────────────────

/// A supervision port that counts `bind`: a Worker refused by the budget gate must never reach it.
#[derive(Default)]
struct CountingBind(AtomicUsize);

impl WorkerSupervision for CountingBind {
    fn create_t3_state_dir(&self) -> Result<PathBuf, String> {
        Err("a refused Worker never reaches a state directory".into())
    }
    fn bind(
        &self,
        _task: &WorkerTask,
        _bundle: SpiritManifestBundle,
    ) -> Result<WorkerBinding, WorkerSupervisionError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(WorkerSupervisionError::WorkerStopping)
    }
    fn watch(&self, _core: &Arc<BindingCore>, _child_pid: u32) {}
    fn commit_container_spawn(
        &self,
        _core: &Arc<BindingCore>,
        _child: &maos_kernel_core::security::sandbox::t3::child::SandboxedContainerChild,
        _image: &maos_kernel_core::security::sandbox::t3::image_lock::VerifiedImageAttestation,
    ) -> Result<(), WorkerSupervisionError> {
        Ok(())
    }
    fn bind_token(
        &self,
        _core: &Arc<BindingCore>,
        _token_id: maos_domain::invariants::i1::TokenId,
        _ttl_deadline_ns: u64,
    ) {
    }
    fn is_stopping(&self) -> bool {
        false
    }
}

fn worker_manifest(identity: Option<&str>) -> toml::Value {
    let identity = identity.map_or_else(String::new, |name| {
        format!("manifest_schema_version = 2\nclass_name = \"{name}\"\nclass_version = \"1.0.0\"\n")
    });
    toml::from_str(&format!(
        "[cli_wrapper]\n{identity}command = \"no-such-cli-35-4\"\n\
         argv_prefix = [\"--maos-worker\"]\noutput_shape_version = \"1.0.0\"\n\
         skill_bundle = [\"maos-bridge\"]\nrecovery_policy = \"respawn_fresh\"\n\
         [cli_wrapper.posture]\nstdio_shape = \"ndjson_over_stdio\"\n\
         control_channel = \"signals\"\nshutdown_signal = \"SIGTERM\"\n\
         [sandbox]\ntier = \"T3\"\n[author]\nname = \"MAOS Project\"\n"
    ))
    .expect("a Worker manifest")
}

struct Outcome {
    error: String,
    reason: WorkerFailureReason,
}

/// Start one Worker. The CLI does not exist, so a Worker that passes the gate stops later, at its
/// own binary lookup, with some other error: what the budget gate decided is what the error, the
/// rows and `bind` show.
fn start_worker(
    w: &World,
    supervision: &CountingBind,
    budget: &BudgetGate,
    name: Option<&str>,
) -> Outcome {
    let error = match run_cli_wrapper_manifest(
        &worker_manifest(name),
        &RunArgs {
            manifest_path: "worker-35-4.toml".into(),
            live: false,
            once: true,
            scene: None,
            epic: None,
            parallel: 1,
        },
        Arc::clone(&w.tl),
        Arc::clone(&w.capability),
        Arc::clone(&w.policy),
        None,
        None,
        None,
        None,
        false,
        supervision,
        WorkerTask::Standalone,
        &RingCryptoProvider,
        budget,
        None,
    ) {
        Err(error) => error,
        Ok(_) => panic!("the fixture CLI does not exist"),
    };
    Outcome {
        reason: WorkerFailureReason::from_error(error.as_ref()),
        error: error.to_string(),
    }
}

/// NOTE: the launch is not run to a live child. A real Worker needs the T3 substrate
/// (`worker-cli-fixture`, a delegated cgroup), which this sandbox lacks, so the budgeted Worker is
/// asserted up to its CLI lookup, the last step before exec, in both orders; AC8 is not proven by
/// a successful start here.
///
/// AC7, AC8, AC13 — a Worker's subject is its `class_name`, not its launch order: with only
/// `alpha-worker` budgeted, in either order `alpha-worker` passes the gate silently and
/// `beta-worker` is refused `budget_absent` before `bind`, with a rejection row keyed by its class
/// name, no control block and no `lifecycle.load` row; under `warn` the unbudgeted one starts with
/// exactly one warning row.
#[test]
fn a_worker_is_budgeted_by_class_name_in_either_launch_order() {
    for order in [
        ["alpha-worker", "beta-worker"],
        ["beta-worker", "alpha-worker"],
    ] {
        let w = world();
        let supervision = CountingBind::default();
        let refuse = gate(&[("alpha-worker", 5)], RefusalMode::Refuse);
        for name in order {
            let outcome = start_worker(&w, &supervision, &refuse, Some(name));
            if name == "beta-worker" {
                assert_eq!(
                    outcome.reason,
                    WorkerFailureReason::BudgetAbsent,
                    "{order:?}"
                );
                assert!(outcome.error.contains("budget_absent"), "{}", outcome.error);
            } else {
                assert_ne!(
                    outcome.reason,
                    WorkerFailureReason::BudgetAbsent,
                    "{order:?}"
                );
                assert!(
                    !outcome.error.contains("budget_absent"),
                    "{}",
                    outcome.error
                );
                // The last observable step before exec: the budgeted Worker passed the gate and
                // every later admission step and stopped only at its own CLI lookup.
                assert!(
                    outcome.error.contains("no-such-cli-35-4"),
                    "the budgeted Worker must reach its CLI lookup: {}",
                    outcome.error
                );
            }
        }
        assert_eq!(supervision.0.load(Ordering::SeqCst), 0, "nothing was bound");
        assert_eq!(w.rows("lifecycle.load"), 0, "no control block was loaded");
        assert_eq!(w.rows("governance:vetter-key-rejection"), 1, "{order:?}");
        assert_eq!(
            w.rows("budget.alpha-worker:unbudgeted") + w.rows("budget.beta-worker:unbudgeted"),
            0,
            "a refusal and an entry write no warning"
        );
    }

    let w = world();
    let supervision = CountingBind::default();
    let warn = gate(&[("alpha-worker", 5)], RefusalMode::Warn);
    let outcome = start_worker(&w, &supervision, &warn, Some("beta-worker"));
    assert_ne!(outcome.reason, WorkerFailureReason::BudgetAbsent);
    assert_eq!(
        w.rows("budget.beta-worker:unbudgeted"),
        1,
        "one warning row"
    );
    assert_eq!(w.rows("governance:vetter-key-rejection"), 0);
    start_worker(&w, &supervision, &warn, Some("alpha-worker"));
    assert_eq!(w.rows("budget.alpha-worker:unbudgeted"), 0);
}

/// AC9 — a schema-1 Worker has no class name, so it is unbudgeted: refused `budget_absent` under
/// `refuse`, started with one warning row under `warn`, named `cli_wrapper.schema1`, even when the
/// policy holds an entry spelled `cli_wrapper.schema1` (a schema-1 Worker never consults the policy).
#[test]
fn a_schema_1_worker_is_unbudgeted_under_both_switch_values() {
    let w = world();
    let supervision = CountingBind::default();
    let refused = start_worker(
        &w,
        &supervision,
        &gate(&[("alpha-worker", 5)], RefusalMode::Refuse),
        None,
    );
    assert_eq!(refused.reason, WorkerFailureReason::BudgetAbsent);
    assert_eq!(w.rows("budget.cli_wrapper.schema1:unbudgeted"), 0);
    let spelled = start_worker(
        &world(),
        &supervision,
        &gate(&[("cli_wrapper.schema1", 5)], RefusalMode::Refuse),
        None,
    );
    assert_eq!(
        spelled.reason,
        WorkerFailureReason::BudgetAbsent,
        "an entry named like the schema-1 subject does not budget it"
    );

    let w = world();
    let started = start_worker(&w, &supervision, &UNCONFIGURED.clone(), None);
    assert_ne!(started.reason, WorkerFailureReason::BudgetAbsent);
    assert_eq!(w.rows("budget.cli_wrapper.schema1:unbudgeted"), 1);
    assert_eq!(supervision.0.load(Ordering::SeqCst), 0);
}
