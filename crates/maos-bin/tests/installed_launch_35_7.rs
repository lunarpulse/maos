#![cfg(all(target_os = "linux", feature = "network", feature = "wasm-host", unix))]
#![forbid(unsafe_code)]

//! Story 35.7 slice 5 (AD-23, D-35.7-01 A, D-35.7-08 C) — installed boot runs the launch gate
//! list once per member, in cast order, and journals the first refusal as it always did. What a
//! consumer can see: the refusal code, whether a pid exists, and the rows in the Transparency Log
//! (one `launch.<name>:<outcome>` row per member, ids and codes only).
//!
//! `InstalledSpirits::boot` runs over real kernel objects and a real `maos-wasm-runner` compile
//! child. The Host has no session supervisor here, so a member the list accepts meets boot's own
//! last refusal (`spawned_surface_unsupported`) — which is itself what the "accepted by the list,
//! refused by a later boot step" case asserts. The accepted boot that runs is the shell suites'
//! (`installed_spirit_dispatch_20_1`, `wasm_form_residuals_22_9`, `directed_task_22_4`).

#[path = "../../../tests/harness/fixtures.rs"]
mod fixtures;
#[path = "support/foreign_38_2.rs"]
mod foreign;
#[path = "support/launch_host_35_7.rs"]
mod host;

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use host::{echo, pins, signed_crl, Host};
use maos_bin::admission::AdmissionDeps;
use maos_bin::budget_gate::{BudgetGate, RefusalMode};
use maos_bin::crypto_provider::SelectedCrypto;
use maos_bin::foreign::config::ForeignGrants;
use maos_bin::foreign::gate::ForeignDeps;
use maos_bin::installed_spirits::InstalledSpirits;
use maos_bin::launch_compile::RunnerCompile;
use maos_bin::launch_preflight::Member;
use maos_bin::launch_preflight::{CrlFile, Outcome, RevocationReader};
use maos_bin::publisher_trust::PublisherPins;
use maos_bin::quarantine::QuarantineGate;
use maos_kernel_core::capability::{
    cap_audit, cap_policy::PolicyTable, cap_quota::CapQuotaTracker, cap_tokens::Ed25519SigningKey,
    CapabilityRegistryAdapter, WorkingMemoryStore,
};
use maos_kernel_core::iac::transparency_log::{FrameFilter, TransparencyLogAdapter};
use maos_kernel_core::iac::{IacBusAdapter, Mailbox};
use maos_kernel_core::memory::{
    MemoryManagerAdapter, PrincipalNamespaceIndex, PrivateMemoryStore, SharedMemoryStore,
};
use maos_kernel_core::scheduler::SpiritSchedulerAdapter;
use maos_kernel_core::security::RingCryptoProvider;
use maos_kernel_core::telemetry::{iac_rt::IacRtMetrics, TelemetryStreamAdapter};

const SHARED_MEMORY: &[u8] = br#"(component (core module (memory 1 1 shared)))"#;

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

struct Boot<'a> {
    pins: PublisherPins,
    revocations: &'a dyn RevocationReader,
    quarantine: Option<&'a QuarantineGate>,
    budget: BudgetGate,
    foreign: Option<&'a ForeignDeps<'a>>,
}

impl World {
    async fn boot(&self, members: &[(&str, PathBuf)], case: &Boot<'_>) -> InstalledSpirits {
        let crypto = SelectedCrypto {
            name: "ring",
            version: "test",
            defaulted: false,
            provider: Arc::new(RingCryptoProvider),
        };
        let adapter = maos_wasm_host::WasmHostAdapter::new(Arc::new(
            maos_wasm_host::config::WasmHostConfig::new(
                fixtures::fixture("maos-wasm-runner"),
                10_000_000,
            ),
        ));
        let compile = RunnerCompile::new(fixtures::fixture("maos-wasm-runner"));
        InstalledSpirits::boot(
            members
                .iter()
                .map(|(name, manifest)| ((*name).to_owned(), manifest.clone()))
                .collect(),
            &AdmissionDeps {
                scheduler: &self.scheduler,
                security: &self.security,
                transparency_log: &self.tl,
                journal: &self.journal,
                memory: &self.memory,
                pid_by_spirit_id: &self.pids,
                hooks: None,
                providers: None,
                iac: Some(&self.iac),
                quarantine: case.quarantine,
                budget: &case.budget,
            },
            &case.pins,
            &crypto,
            0x3507,
            false,
            None,
            case.revocations,
            &compile,
            case.foreign,
            Some(&adapter as &dyn maos_host::SpiritHostPort),
            None,
        )
        .await
    }

    /// The `launch.*` rows in log order: `(intent, payload)`.
    fn launch_rows(&self) -> Vec<(String, serde_json::Value)> {
        self.tl
            .query_frames(FrameFilter::default())
            .expect("read the log")
            .into_iter()
            .filter(|row| row.intent.starts_with("launch."))
            .map(|row| {
                (
                    row.intent,
                    serde_json::from_slice(&row.payload_redacted).unwrap(),
                )
            })
            .collect()
    }

    fn mentions(&self, needle: &str) -> bool {
        self.tl
            .query_frames(FrameFilter::default())
            .expect("read the log")
            .iter()
            .any(|row| {
                row.intent.contains(needle)
                    || String::from_utf8_lossy(&row.payload_redacted).contains(needle)
            })
    }
}

struct NoCrl;
impl RevocationReader for NoCrl {
    fn revoked(&self, _: &str, _: &str) -> Result<bool, String> {
        Ok(false)
    }
}

fn case<'a>(pins: PublisherPins, revocations: &'a dyn RevocationReader) -> Boot<'a> {
    Boot {
        pins,
        revocations,
        quarantine: None,
        budget: BudgetGate::new(None, RefusalMode::Warn),
        foreign: None,
    }
}

/// AC5 / AC9 / AC10 — a component that parses and does not compile is refused before a pid, with
/// the code the list gives, one row for the member, and no admission granted for it.
#[tokio::test(flavor = "multi_thread")]
async fn an_uncompilable_component_is_refused_before_a_pid_and_journaled_once() {
    let w = world();
    let host = Host::new();
    let (bad, key) = host.install("badbuild", 0x71, "", SHARED_MEMORY);
    let spirits = w
        .boot(
            &[("badbuild", bad.manifest.clone())],
            &case(pins(&[("badbuild", &key)]), &NoCrl),
        )
        .await;
    assert_eq!(
        spirits.refusal_code("badbuild"),
        Some("launch_compile_failed")
    );
    assert_eq!(
        w.scheduler.resolve_pid("badbuild"),
        None,
        "no pid was allocated"
    );
    let outcome = &spirits.dispositions()["badbuild"];
    assert_eq!(
        (outcome.outcome, outcome.code, outcome.warnings.as_slice()),
        (
            Outcome::Refused,
            Some("launch_compile_failed"),
            &["unbudgeted"][..]
        )
    );
    let rows = w.launch_rows();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].0, "launch.badbuild:refused");
    assert_eq!(rows[0].1["code"], "launch_compile_failed");
    assert!(!w.mentions("admission granted"), "no admission was granted");
    assert!(
        !w.mentions("budget.badbuild:unbudgeted"),
        "a refused member journals no effect"
    );
}

/// AC9 — each member is evaluated once, in the order boot was given; a refused member is journaled
/// as the gate that refused it always journaled it, and the next member is still evaluated.
#[tokio::test(flavor = "multi_thread")]
async fn members_are_judged_in_cast_order_and_the_first_refusal_is_journaled_as_before() {
    let w = world();
    let host = Host::new();
    let (unanchored, _) = host.install("unanchored", 0x72, "", &echo());
    let (bad, key) = host.install("badbuild", 0x73, "", SHARED_MEMORY);
    let spirits = w
        .boot(
            &[
                ("unanchored", unanchored.manifest.clone()),
                ("badbuild", bad.manifest.clone()),
            ],
            &case(pins(&[("badbuild", &key)]), &NoCrl),
        )
        .await;
    assert_eq!(
        spirits.refusal_code("unanchored"),
        Some("installed_publisher_unanchored")
    );
    assert_eq!(
        spirits.refusal_code("badbuild"),
        Some("launch_compile_failed")
    );
    let order: Vec<String> = w
        .launch_rows()
        .into_iter()
        .map(|(intent, _)| intent)
        .collect();
    assert_eq!(
        order,
        ["launch.unanchored:refused", "launch.badbuild:refused"]
    );
    // The pin refusal is journaled by the vetter-key row naming the refusal, as before.
    assert!(
        w.mentions("no publisher key is anchored"),
        "the pin's own row"
    );
    assert!(
        w.mentions("publisher_pins_file"),
        "the pin's row names the key to set"
    );
}

/// AC8 — a signed list in the CRL directory that names a member refuses it before a pid; a list
/// that is present and does not verify refuses every member (the behaviour change of D-35.7-04 A).
#[tokio::test(flavor = "multi_thread")]
async fn a_revocation_list_refuses_before_a_pid_and_an_unverifiable_one_refuses_every_member() {
    let host = Host::new();
    let (hit, hit_key) = host.install("revoked-one", 0x74, "", &echo());
    let (fine, fine_key) = host.install("fine-one", 0x75, "", &echo());
    let (list, anchor) = signed_crl("revoked-one", ">=1.0.0,<2.0.0");
    std::fs::write(host.path("crl/latest.signed.json"), list).unwrap();
    let anchored = hex::decode(&anchor).unwrap();
    let members = |hit: &Member, fine: &Member| {
        [
            ("revoked-one", hit.manifest.clone()),
            ("fine-one", fine.manifest.clone()),
        ]
    };
    let pin_both = || pins(&[("revoked-one", &hit_key), ("fine-one", &fine_key)]);

    let verified = CrlFile::read(&host.path("crl"), Some(&anchored), &RingCryptoProvider);
    let w = world();
    let spirits = w
        .boot(&members(&hit, &fine), &case(pin_both(), &verified))
        .await;
    assert_eq!(spirits.refusal_code("revoked-one"), Some("launch_revoked"));
    assert_ne!(
        spirits.refusal_code("fine-one"),
        Some("launch_revoked"),
        "a member the list does not name is not revoked"
    );
    assert_eq!(w.scheduler.resolve_pid("revoked-one"), None);

    let wrong_anchor = CrlFile::read(&host.path("crl"), Some(&[9u8; 32]), &RingCryptoProvider);
    let w = world();
    let spirits = w
        .boot(&members(&hit, &fine), &case(pin_both(), &wrong_anchor))
        .await;
    for name in ["revoked-one", "fine-one"] {
        assert_eq!(
            spirits.refusal_code(name),
            Some("launch_gate_unavailable"),
            "{name}"
        );
    }
}

/// AC9 — a member the list accepts still meets boot's own steps: this Host has no session
/// supervisor, so boot refuses it `spawned_surface_unsupported` — after the list, with the list's
/// warning kept and none of the effects journaled.
#[tokio::test(flavor = "multi_thread")]
async fn a_member_the_list_accepts_is_refused_by_a_later_boot_step_with_its_warnings_kept() {
    let w = world();
    let host = Host::new();
    let (fine, key) = host.install("fine-one", 0x76, "", &echo());
    let spirits = w
        .boot(
            &[("fine-one", fine.manifest.clone())],
            &case(pins(&[("fine-one", &key)]), &NoCrl),
        )
        .await;
    assert_eq!(
        spirits.refusal_code("fine-one"),
        Some("spawned_surface_unsupported")
    );
    let outcome = &spirits.dispositions()["fine-one"];
    assert_eq!(outcome.outcome, Outcome::Refused);
    assert_eq!(outcome.warnings, ["unbudgeted"]);
    assert!(
        !w.mentions("budget.fine-one:unbudgeted"),
        "the list's effects are journaled only by the admission that follows it"
    );
}

/// AC6 — a held member whose component does not compile is refused, not held.
#[tokio::test(flavor = "multi_thread")]
async fn a_held_member_that_does_not_compile_is_refused() {
    let w = world();
    let host = Host::new();
    let (bad, key) = host.install("held-bad", 0x77, "", SHARED_MEMORY);
    let holds = host.path("holds.json");
    std::fs::write(
        &holds,
        serde_json::json!({"schema_version": 1, "holds": [{
            "spirit_id": "held-bad", "version": "1.0.0", "origin": "test",
            "cause": "hold", "publisher": null
        }]})
        .to_string(),
    )
    .unwrap();
    let gate = QuarantineGate::open(
        Some(holds),
        Arc::clone(&w.capability),
        Arc::clone(&w.iac),
        Arc::clone(&w.tl),
    )
    .unwrap();
    let mut boot = case(pins(&[("held-bad", &key)]), &NoCrl);
    boot.quarantine = Some(&gate);
    let spirits = w.boot(&[("held-bad", bad.manifest.clone())], &boot).await;
    assert_eq!(
        spirits.refusal_code("held-bad"),
        Some("launch_compile_failed")
    );
    assert_eq!(spirits.dispositions()["held-bad"].outcome, Outcome::Refused);
}

/// Story 38.2 — installed boot runs the foreign gates `maos preflight` runs. A refused package is journaled by its
/// code; an admitted one is accepted by the list and not started, since no launch path exists yet.
#[tokio::test(flavor = "multi_thread")]
async fn a_foreign_package_meets_the_same_gates_at_boot_and_is_never_started() {
    let dir = tempfile::tempdir().unwrap();
    foreign::stub_runtime(dir.path(), &foreign::Answers::default());
    foreign::write_lock(dir.path(), false);
    std::fs::write(dir.path().join("shim"), b"shim").unwrap();
    let grants = ForeignGrants::default();
    let declarations = maos_domain::outbound_declaration::Declarations::default();
    let on = ForeignDeps {
        grants: &grants,
        protected: Vec::new(),
        declarations: &declarations,
        runtime: Some(foreign::stub(dir.path())),
        lock: Some(dir.path().join("image.lock")),
        anchor: Some(foreign::anchor()),
        shim: dir.path().join("shim"),
    };
    for (index, manifest) in [
        foreign::container(foreign::PIN, "", ""),
        foreign::acp(foreign::PIN, ""),
    ]
    .iter()
    .enumerate()
    {
        let package = foreign::sign(&dir.path().join(format!("work-{index}")), 0x38, manifest);
        let member = foreign::install(&dir.path().join(format!("installed-{index}")), &package);
        let pins = foreign::pins_json(&package);
        for (switch, code) in [
            (None, "foreign_agents_off"),
            (Some(&on), "foreign_launch_unavailable"),
        ] {
            let w = world();
            let spirits = w
                .boot(
                    &[("agent", member.manifest.clone())],
                    &Boot {
                        foreign: switch,
                        ..case(PublisherPins::parse(pins.as_bytes()).unwrap(), &NoCrl)
                    },
                )
                .await;
            assert_eq!(spirits.refusal_code("agent"), Some(code), "{manifest}");
            assert_eq!(
                w.scheduler.resolve_pid("agent"),
                None,
                "no pid was allocated"
            );
            let outcome = &spirits.dispositions()["agent"];
            let accepted = switch.is_some();
            assert_eq!(
                outcome.outcome,
                if accepted {
                    Outcome::Accepted
                } else {
                    Outcome::Refused
                }
            );
            let rows = w.launch_rows();
            assert_eq!(rows.len(), 1, "{rows:?}");
            assert_eq!(
                rows[0].0,
                if accepted {
                    "launch.agent:accepted"
                } else {
                    "launch.agent:refused"
                }
            );
        }
    }
}
